//! Caricamento di file su un pane SSH, dentro la sessione già aperta.
//!
//! I file trascinati da Windows sul pane si mandano alla shell remota come se l'utente li
//! scrivesse: righe di comando (ognuna comincia con uno spazio, così bash con `ignorespace` non
//! le salva nella cronologia) che stampano risposte `OSC 7502` (vedi `entity::term::osc`), poi i
//! dati in base64 su `base64 -d`. Niente da installare sul server, niente seconda autenticazione.
//!
//! Questo modulo è logica pura: quoting POSIX, costruzione dei comandi, codifica a righe,
//! parsing delle risposte e la macchina a stati di un caricamento ([`Upload`]). Il collegamento
//! con pty, finestre e disegno sta in `control::app::ssh_upload`.
//!
//! Protocollo, per ogni file:
//! 1. sonda ([`probe_line`]) → `probe;<cartella>;<percorso di base64>;<exists|vuoto>`;
//! 2. conferma dell'utente;
//! 3. comando di trasferimento ([`transfer_line`]) → `ready`; l'app invia il file in base64 a
//!    righe di 76 caratteri ([`encode_lines`]) e `Ctrl+D`; → `done;<codice>;<sha256>`.
//!
//! Ogni risposta porta un nonce casuale: l'output qualunque non si scambia per una risposta.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as B64;
use std::collections::VecDeque;
use std::path::PathBuf;
use std::time::Duration;

/// Attesa della risposta alla sonda: oltre, la shell non è a un prompt (programma a schermo
/// intero, comando in esecuzione...).
pub const PROBE_TIMEOUT: Duration = Duration::from_secs(2);
/// Attesa di `ready` dopo il comando di trasferimento.
pub const READY_TIMEOUT: Duration = Duration::from_secs(8);
/// Attesa di `done` dopo l'invio dell'ultimo byte (la shell calcola lo sha256).
pub const DONE_TIMEOUT: Duration = Duration::from_secs(60);
/// Attesa della conferma di annullamento.
pub const ABORT_TIMEOUT: Duration = Duration::from_secs(3);

/// Byte di file per riga base64 (57 byte → 76 caratteri).
pub const LINE_BYTES: usize = 57;

/// Racchiude `s` fra apici singoli per una shell POSIX.
pub fn quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

/// Nome di file utilizzabile: niente caratteri di controllo (andrebbero a capo o farebbero da
/// tasto nel terminale) né `/`.
pub fn valid_name(name: &str) -> bool {
    !name.is_empty() && name != "." && name != ".." && !name.chars().any(|c| c.is_control() || c == '/')
}

/// Sonda: cartella corrente, posizione di `base64` e se `name` esiste già.
pub fn probe_line(nonce: &str, name: &str) -> String {
    format!(
        " printf '\\033]7502;{nonce};probe;%s;%s;%s\\a' \"$(pwd)\" \"$(command -v base64)\" \"$([ -e {q} ] && echo exists)\"\r",
        q = quote(name)
    )
}

/// Nome del file temporaneo sul server.
pub fn part_name(name: &str) -> String {
    format!(".{name}.part")
}

/// Comando di trasferimento: disattiva l'eco, annuncia `ready`, scrive il file temporaneo e lo
/// rinomina, poi riattiva l'eco e annuncia `done` con codice e sha256. Senza heredoc: bash lo
/// legge prima di eseguire `stty -echo`.
pub fn transfer_line(nonce: &str, name: &str) -> String {
    let (n, p) = (quote(name), quote(&part_name(name)));
    format!(
        " stty -echo; printf '\\033]7502;{nonce};ready\\a'; base64 -d > {p} && mv -f {p} {n}; r=$?; stty echo; \
         printf '\\033]7502;{nonce};done;%s;%s\\a' \"$r\" \"$(sha256sum {n} 2>/dev/null | cut -d' ' -f1)\"\r"
    )
}

/// Annullamento: `Ctrl+C` ferma il comando (e la sua riga), poi si ripristina l'eco, si toglie
/// il file temporaneo e si annuncia `cancelled`. Il file definitivo non viene mai toccato.
pub fn abort_bytes(nonce: &str, name: &str) -> Vec<u8> {
    let mut v = vec![0x03];
    v.extend_from_slice(
        format!(" stty echo; rm -f {}; printf '\\033]7502;{nonce};cancelled\\a'\r", quote(&part_name(name))).as_bytes(),
    );
    v
}

/// `data` in base64 a righe di 76 caratteri, ognuna terminata da `\r` (il tasto Invio del
/// terminale: il tty remoto lo converte in `\n`). `data` va dato a blocchi multipli di
/// [`LINE_BYTES`], tranne l'ultimo.
pub fn encode_lines(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len() / LINE_BYTES * 77 + 80);
    for chunk in data.chunks(LINE_BYTES) {
        out.extend_from_slice(B64.encode(chunk).as_bytes());
        out.push(b'\r');
    }
    out
}

/// Risposta della shell remota.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reply {
    Probe { cwd: String, has_base64: bool, exists: bool },
    Ready,
    Done { code: i32, sha: String },
    Cancelled,
}

/// Interpreta il payload di un `OSC 7502` (quello che segue `7502;`). `None` se il nonce non
/// è il nostro o la forma non è riconosciuta.
pub fn parse_reply(nonce: &str, payload: &str) -> Option<Reply> {
    let rest = payload.strip_prefix(nonce)?.strip_prefix(';')?;
    if let Some(p) = rest.strip_prefix("probe;") {
        // La cartella può contenere `;`: gli ultimi due campi sono fissi.
        let mut it = p.rsplitn(3, ';');
        let exists = it.next()?;
        let b64 = it.next()?;
        let cwd = it.next()?;
        return Some(Reply::Probe { cwd: cwd.to_string(), has_base64: !b64.trim().is_empty(), exists: exists.trim() == "exists" });
    }
    if rest == "ready" {
        return Some(Reply::Ready);
    }
    if rest == "cancelled" {
        return Some(Reply::Cancelled);
    }
    let d = rest.strip_prefix("done;")?;
    let (code, sha) = d.split_once(';')?;
    Some(Reply::Done { code: code.trim().parse().ok()?, sha: sha.trim().to_ascii_lowercase() })
}

/// Dimensione leggibile (`1,5 MB`).
pub fn human_size(n: u64) -> String {
    const U: [&str; 4] = ["B", "KB", "MB", "GB"];
    let mut v = n as f64;
    let mut i = 0;
    while v >= 1024.0 && i < U.len() - 1 {
        v /= 1024.0;
        i += 1;
    }
    if i == 0 { format!("{n} B") } else { format!("{v:.1} {}", U[i]).replace('.', ",") }
}

/// Un file da caricare.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub path: PathBuf,
    pub name: String,
    pub size: u64,
}

/// A che punto è il file corrente.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    /// Sonda inviata, in attesa della risposta.
    Probing,
    /// Risposta arrivata: l'app chiede conferma all'utente.
    Confirming,
    /// Comando di trasferimento inviato, in attesa di `ready`.
    AwaitReady,
    /// Dati in invio.
    Sending,
    /// Tutti i dati inviati, in attesa di `done`.
    AwaitDone,
    /// Annullato: si aspetta `cancelled` (o il timeout) prima di riprendere lo schermo.
    Aborting,
}

/// Cosa fare dopo una risposta.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    /// Risposta non pertinente alla fase corrente.
    Ignore,
    /// Chiedere conferma: caricare `item` in `dir` (`exists`: sovrascrive).
    Ask { dir: String, exists: bool },
    /// Il server non ha `base64`.
    NoBase64,
    /// `ready`: iniziare a inviare i dati.
    Send,
    /// Il file corrente è concluso.
    Finished(Outcome),
    /// Annullamento confermato dal server.
    Aborted,
}

/// Esito di un file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Caricato e sha256 uguale.
    Verified,
    /// Caricato ma il server non ha `sha256sum`: non verificabile.
    Unverified,
    /// Caricato ma l'sha256 differisce.
    Mismatch,
    /// Il server ha risposto con un errore.
    Failed(i32),
}

/// Caricamento in corso: coda di file, fase del file corrente ed esiti.
#[derive(Debug)]
pub struct Upload {
    pub nonce: String,
    pub queue: VecDeque<Item>,
    pub cur: Option<Item>,
    pub phase: Phase,
    /// Cartella remota (dalla sonda del file corrente).
    pub dir: String,
    /// Nomi caricati e messaggi di errore, per il riepilogo finale.
    pub done: Vec<String>,
    pub errors: Vec<String>,
}

impl Upload {
    pub fn new(nonce: String, items: Vec<Item>) -> Self {
        Self { nonce, queue: items.into(), cur: None, phase: Phase::Probing, dir: String::new(), done: Vec::new(), errors: Vec::new() }
    }

    /// Passa al file successivo e dà la riga di sonda da inviare. `None` se la coda è vuota.
    pub fn next_probe(&mut self) -> Option<String> {
        let item = self.queue.pop_front()?;
        let line = probe_line(&self.nonce, &item.name);
        self.cur = Some(item);
        self.phase = Phase::Probing;
        Some(line)
    }

    /// L'utente ha confermato: riga di trasferimento da inviare.
    pub fn begin_transfer(&mut self) -> Option<String> {
        let name = &self.cur.as_ref()?.name;
        let line = transfer_line(&self.nonce, name);
        self.phase = Phase::AwaitReady;
        Some(line)
    }

    /// I dati sono stati inviati tutti.
    pub fn sent_all(&mut self) {
        if self.phase == Phase::Sending {
            self.phase = Phase::AwaitDone;
        }
    }

    /// Annulla: byte da scrivere al pty (vuoti se la sonda non ha ancora risposto e non c'è nulla
    /// da ripulire sul server) e passa alla fase `Aborting`.
    pub fn abort(&mut self) -> Vec<u8> {
        let bytes = match (&self.cur, self.phase) {
            (Some(i), Phase::AwaitReady | Phase::Sending | Phase::AwaitDone) => abort_bytes(&self.nonce, &i.name),
            _ => Vec::new(),
        };
        self.phase = Phase::Aborting;
        bytes
    }

    /// Registra l'esito del file corrente (`local_sha`: sha256 calcolato qui).
    pub fn record(&mut self, outcome: &Outcome) {
        let name = self.cur.as_ref().map(|i| i.name.clone()).unwrap_or_default();
        match outcome {
            Outcome::Verified | Outcome::Unverified => self.done.push(name),
            Outcome::Mismatch => self.errors.push(format!("{name}: sha256")),
            Outcome::Failed(c) => self.errors.push(format!("{name}: {c}")),
        }
    }

    /// Elabora una risposta della shell.
    pub fn on_reply(&mut self, reply: Reply, local_sha: Option<&str>) -> Step {
        match (self.phase, reply) {
            (Phase::Probing, Reply::Probe { cwd, has_base64, exists }) => {
                if !has_base64 {
                    return Step::NoBase64;
                }
                self.dir = cwd.clone();
                self.phase = Phase::Confirming;
                Step::Ask { dir: cwd, exists }
            }
            (Phase::AwaitReady, Reply::Ready) => {
                self.phase = Phase::Sending;
                Step::Send
            }
            (Phase::Sending | Phase::AwaitDone, Reply::Done { code, sha }) => {
                let outcome = if code != 0 {
                    Outcome::Failed(code)
                } else if sha.is_empty() {
                    Outcome::Unverified
                } else if Some(sha.as_str()) == local_sha {
                    Outcome::Verified
                } else {
                    Outcome::Mismatch
                };
                Step::Finished(outcome)
            }
            // Annullato durante la sonda: la risposta tardiva chiude la faccenda.
            (Phase::Aborting, Reply::Cancelled | Reply::Done { .. } | Reply::Probe { .. }) => Step::Aborted,
            _ => Step::Ignore,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quoting() {
        assert_eq!(quote("a b"), "'a b'");
        assert_eq!(quote("it's"), "'it'\\''s'");
        assert_eq!(quote("$(x) `y`"), "'$(x) `y`'");
        assert!(valid_name("è ok.txt"));
        assert!(!valid_name("a\nb") && !valid_name("a/b") && !valid_name("") && !valid_name(".."));
    }

    #[test]
    fn commands() {
        let p = probe_line("n1", "a b.txt");
        assert!(p.starts_with(" printf '\\033]7502;n1;probe;%s;%s;%s\\a'"), "{p}");
        assert!(p.contains("[ -e 'a b.txt' ] && echo exists") && p.ends_with('\r'));
        let t = transfer_line("n1", "it's");
        assert!(t.starts_with(" stty -echo; printf '\\033]7502;n1;ready\\a'; base64 -d > '.it'\\''s.part' && mv -f '.it'\\''s.part' 'it'\\''s'; r=$?; stty echo;"), "{t}");
        assert!(t.contains("done;%s;%s") && !t.contains("<<"));
        let a = abort_bytes("n1", "x");
        assert_eq!(a[0], 3);
        assert!(String::from_utf8_lossy(&a).contains("rm -f '.x.part'"));
    }

    #[test]
    fn lines_of_76() {
        let data: Vec<u8> = (0..130u32).map(|i| i as u8).collect();
        let out = encode_lines(&data);
        let lines: Vec<&[u8]> = out.split(|&b| b == b'\r').collect();
        assert_eq!(lines.len(), 4); // 3 righe + resto vuoto dopo l'ultimo \r
        assert_eq!(lines[0].len(), 76);
        assert_eq!(lines[1].len(), 76);
        assert_eq!(lines[2].len(), 24); // 16 byte → 24 caratteri con il riempimento
        let joined: Vec<u8> = lines.iter().flat_map(|l| l.iter().copied()).collect();
        assert_eq!(B64.decode(joined).unwrap(), data);
        assert!(encode_lines(&[]).is_empty());
    }

    #[test]
    fn replies() {
        assert_eq!(
            parse_reply("n1", "n1;probe;/home/a;b;c;/usr/bin/base64;exists"),
            Some(Reply::Probe { cwd: "/home/a;b;c".into(), has_base64: true, exists: true })
        );
        assert_eq!(
            parse_reply("n1", "n1;probe;/root;;"),
            Some(Reply::Probe { cwd: "/root".into(), has_base64: false, exists: false })
        );
        assert_eq!(parse_reply("n1", "n1;ready"), Some(Reply::Ready));
        assert_eq!(parse_reply("n1", "n1;done;0;ABCdef"), Some(Reply::Done { code: 0, sha: "abcdef".into() }));
        assert_eq!(parse_reply("n1", "n1;done;2;"), Some(Reply::Done { code: 2, sha: String::new() }));
        assert_eq!(parse_reply("n1", "n1;cancelled"), Some(Reply::Cancelled));
        assert_eq!(parse_reply("n1", "n2;ready"), None);
        assert_eq!(parse_reply("n1", "n1;boh"), None);
        assert_eq!(parse_reply("n1", "n1x;ready"), None);
    }

    #[test]
    fn sizes() {
        assert_eq!(human_size(12), "12 B");
        assert_eq!(human_size(1536), "1,5 KB");
        assert_eq!(human_size(5 << 20), "5,0 MB");
    }

    fn item(n: &str) -> Item {
        Item { path: PathBuf::from(n), name: n.into(), size: 10 }
    }

    #[test]
    fn happy_path() {
        let mut u = Upload::new("n".into(), vec![item("a"), item("b")]);
        assert!(u.next_probe().unwrap().contains("'a'"));
        let r = Reply::Probe { cwd: "/d".into(), has_base64: true, exists: false };
        assert_eq!(u.on_reply(r, None), Step::Ask { dir: "/d".into(), exists: false });
        assert_eq!(u.phase, Phase::Confirming);
        // Risposte fuori fase si ignorano.
        assert_eq!(u.on_reply(Reply::Ready, None), Step::Ignore);
        assert!(u.begin_transfer().unwrap().contains("base64 -d"));
        assert_eq!(u.on_reply(Reply::Ready, None), Step::Send);
        u.sent_all();
        assert_eq!(u.phase, Phase::AwaitDone);
        let ok = Reply::Done { code: 0, sha: "ab".into() };
        assert_eq!(u.on_reply(ok.clone(), Some("ab")), Step::Finished(Outcome::Verified));
        assert_eq!(u.on_reply(ok.clone(), Some("cd")), Step::Finished(Outcome::Mismatch));
        assert_eq!(u.on_reply(Reply::Done { code: 0, sha: String::new() }, Some("cd")), Step::Finished(Outcome::Unverified));
        assert_eq!(u.on_reply(Reply::Done { code: 1, sha: String::new() }, None), Step::Finished(Outcome::Failed(1)));
        u.record(&Outcome::Verified);
        assert_eq!(u.done, ["a"]);
        assert!(u.next_probe().unwrap().contains("'b'"));
        assert!(u.next_probe().is_none());
    }

    #[test]
    fn no_base64_and_abort() {
        let mut u = Upload::new("n".into(), vec![item("a")]);
        u.next_probe();
        let r = Reply::Probe { cwd: "/d".into(), has_base64: false, exists: false };
        assert_eq!(u.on_reply(r, None), Step::NoBase64);
        // Annullare durante la sonda non manda nulla; durante l'invio sì.
        let mut u = Upload::new("n".into(), vec![item("a")]);
        u.next_probe();
        assert!(u.abort().is_empty());
        let mut u = Upload::new("n".into(), vec![item("a")]);
        u.next_probe();
        u.phase = Phase::Sending;
        assert_eq!(u.abort()[0], 3);
        assert_eq!(u.on_reply(Reply::Cancelled, None), Step::Aborted);
    }
}
