//! Scanner delle sequenze OSC nello stream di output, prima di libghostty-vt.
//!
//! libghostty-vt gestisce titolo e risposte, ma non espone la cartella di Windows Terminal
//! (OSC 9;9) né lo stato degli agenti (OSC 7501). Lo scanner guarda i byte senza
//! modificarli (vanno comunque tutti a `vt_write`) e ricorda le sequenze spezzate tra due
//! letture.
//!
//! Sequenze riconosciute:
//! - `OSC 7 ; file://host/C:/percorso ST`: cartella corrente (percent-encoded).
//! - `OSC 9 ; 9 ; "C:\percorso" ST`: cartella corrente alla Windows Terminal (pwsh, oh-my-posh).
//! - `OSC 7501 ; state=working:app=claude-code ST`: Program Status Protocol, record radice.
//!   Coppie `chiave=valore` separate da `:`; un report senza `state` azzera lo stato; le
//!   interrogazioni (`7501;?...`) e i record con id (`7501;id;...`) sono ignorati.
//! - `OSC 52 ; c ; <base64> ST`: il programma copia negli appunti (Claude Code, vim, tmux con
//!   la selezione fatta da loro). Solo scrittura: la lettura (`52;c;?`) è ignorata, un programma
//!   nel terminale non deve poter leggere gli appunti.
//! - `OSC 7502 ; nonce ; ... ST`: risposte del caricamento file su SSH (src/entity/ssh_upload.rs),
//!   stampate dalla shell remota; il payload dopo `7502;` si passa intero. libghostty-vt le
//!   ignora, quindi non compaiono sullo schermo.
//! - `OSC 133 ; A|B|C|D[;codice] ST`: marcature della shell integration (prompt, input, esecuzione,
//!   fine comando con codice di uscita). libghostty-vt usa A/B/C per marcare le celle; lo scanner
//!   riporta le marcature per registrare il codice di uscita della D.

/// Marcatura OSC 133 (shell integration).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PromptMarker {
    /// `A`: inizio del prompt.
    PromptStart,
    /// `B`: fine del prompt, inizio dell'input dell'utente.
    CommandStart,
    /// `C`: comando accettato, inizia l'output.
    CommandExecuted,
    /// `D[;codice]`: comando terminato, con il codice di uscita se presente.
    CommandFinished(Option<i32>),
}

/// Informazione estratta da una sequenza OSC.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Report {
    Cwd(String),
    Status { state: Option<String>, app: Option<String> },
    /// Testo da mettere negli appunti (OSC 52).
    Clipboard(String),
    /// Risposta del caricamento SSH: tutto ciò che segue `7502;`.
    Upload(String),
    /// Marcatura OSC 133 della shell integration.
    PromptMarker(PromptMarker),
}

/// Oltre questa lunghezza una OSC viene scartata.
const MAX_OSC: usize = 4096;
/// Limite per OSC 52 (testo copiato in base64).
const MAX_OSC52: usize = 8 << 20;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum State {
    #[default]
    Ground,
    Esc,
    Osc,
    OscEsc,
}

#[derive(Default)]
pub struct OscScanner {
    state: State,
    buf: Vec<u8>,
    overflow: bool,
    /// Una OSC è terminata sul byte appena letto.
    just_finished: bool,
    /// Offset (in `data`) subito dopo l'ultima OSC terminata nell'ultima `feed`.
    pub last_end: Option<usize>,
}

impl OscScanner {
    /// Esamina `data` e aggiunge a `out` i report delle OSC terminate in questo blocco.
    pub fn feed(&mut self, data: &[u8], out: &mut Vec<Report>) {
        self.last_end = None;
        for (i, &b) in data.iter().enumerate() {
            self.state = match self.state {
                State::Ground | State::Esc if b == 0x1b => State::Esc,
                State::Ground => State::Ground,
                State::Esc if b == b']' => self.begin(),
                State::Esc => State::Ground,
                State::Osc => match b {
                    0x07 => self.finish(out),
                    0x1b => State::OscEsc,
                    0x18 | 0x1a => State::Ground, // CAN/SUB annullano la sequenza
                    _ => {
                        let max = if self.buf.starts_with(b"52;") { MAX_OSC52 } else { MAX_OSC };
                        if self.buf.len() < max {
                            self.buf.push(b);
                        } else {
                            self.overflow = true;
                        }
                        State::Osc
                    }
                },
                State::OscEsc if b == b'\\' => self.finish(out),
                // ESC dentro una OSC senza `\`: la OSC è interrotta e inizia un'altra sequenza.
                State::OscEsc if b == b']' => self.begin(),
                State::OscEsc if b == 0x1b => State::Esc,
                State::OscEsc => State::Ground,
            };
            if self.just_finished {
                self.just_finished = false;
                self.last_end = Some(i + 1);
            }
        }
    }

    fn begin(&mut self) -> State {
        self.buf.clear();
        self.overflow = false;
        State::Osc
    }

    fn finish(&mut self, out: &mut Vec<Report>) -> State {
        self.just_finished = true;
        if !self.overflow && let Some(r) = parse(&self.buf) {
            out.push(r);
        }
        self.buf.clear();
        State::Ground
    }
}

fn parse(payload: &[u8]) -> Option<Report> {
    let s = std::str::from_utf8(payload).ok()?;
    let (code, rest) = s.split_once(';')?;
    match code {
        "7" => file_uri_to_path(rest).map(Report::Cwd),
        "9" => {
            let path = rest.strip_prefix("9;")?.trim().trim_matches('"');
            (!path.is_empty()).then(|| Report::Cwd(path.to_string()))
        }
        "7501" => parse_status(rest),
        "52" => parse_clipboard(rest),
        "7502" => Some(Report::Upload(rest.to_string())),
        "133" => parse_prompt_marker(rest).map(Report::PromptMarker),
        _ => None,
    }
}

/// `A`, `B`, `C` o `D[;codice][;altri parametri]`.
fn parse_prompt_marker(rest: &str) -> Option<PromptMarker> {
    let mut parts = rest.split(';');
    match parts.next()? {
        "A" => Some(PromptMarker::PromptStart),
        "B" => Some(PromptMarker::CommandStart),
        "C" => Some(PromptMarker::CommandExecuted),
        "D" => {
            let code = parts.next().and_then(|v| v.trim().parse::<i32>().ok());
            Some(PromptMarker::CommandFinished(code))
        }
        _ => None,
    }
}

/// `c;<base64>` (o `p;`, `s;`, vuoto: tutti gli appunti di Windows): testo da copiare.
fn parse_clipboard(rest: &str) -> Option<Report> {
    use base64::Engine;
    let (_targets, data) = rest.split_once(';')?;
    if data == "?" {
        return None;
    }
    let bytes = base64::engine::general_purpose::STANDARD.decode(data.trim()).ok()?;
    let text = String::from_utf8_lossy(&bytes).into_owned();
    (!text.is_empty()).then_some(Report::Clipboard(text))
}

fn parse_status(rest: &str) -> Option<Report> {
    if rest.starts_with('?') || rest.contains(';') {
        return None;
    }
    let mut state = None;
    let mut app = None;
    for pair in rest.split(':') {
        match pair.split_once('=') {
            Some(("state", v)) if !v.is_empty() => state = Some(v.to_string()),
            Some(("app", v)) if !v.is_empty() => app = Some(v.to_string()),
            _ => {}
        }
    }
    Some(Report::Status { state, app })
}

/// `file://host/C:/a%20b` → `C:\a b`. L'host si ignora (è la macchina locale); i percorsi
/// senza lettera di unità (es. WSL) non sono utilizzabili da Windows e vengono scartati.
pub fn file_uri_to_path(uri: &str) -> Option<String> {
    let rest = uri.strip_prefix("file://")?;
    let path = &rest[rest.find('/')?..];
    let decoded = percent_decode(path)?;
    let p = decoded.strip_prefix('/').unwrap_or(&decoded);
    let b = p.as_bytes();
    if b.len() < 2 || !b[0].is_ascii_alphabetic() || b[1] != b':' {
        return None;
    }
    let mut out = p.replace('/', "\\");
    if out.len() == 2 {
        out.push('\\');
    }
    Some(out)
}

fn percent_decode(s: &str) -> Option<String> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = (b[i] == b'%' && i + 2 < b.len())
            .then(|| std::str::from_utf8(&b[i + 1..i + 3]).ok().and_then(|h| u8::from_str_radix(h, 16).ok()))
            .flatten();
        match hex {
            Some(v) => {
                out.push(v);
                i += 3;
            }
            None => {
                out.push(b[i]);
                i += 1;
            }
        }
    }
    String::from_utf8(out).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scan(chunks: &[&[u8]]) -> Vec<Report> {
        let mut s = OscScanner::default();
        let mut out = Vec::new();
        for c in chunks {
            s.feed(c, &mut out);
        }
        out
    }

    #[test]
    fn osc7_with_bel_and_st() {
        assert_eq!(scan(&[b"x\x1b]7;file://PC/C:/Users/me/a%20b\x07y"]), [Report::Cwd("C:\\Users\\me\\a b".into())]);
        assert_eq!(scan(&[b"\x1b]7;file://localhost/D:/\x1b\\"]), [Report::Cwd("D:\\".into())]);
        assert_eq!(scan(&[b"\x1b]7;file://host/home/me\x07"]), []);
    }

    #[test]
    fn osc9_9_windows_terminal_cwd() {
        assert_eq!(scan(&[b"\x1b]9;9;\"C:\\work\\x\"\x1b\\"]), [Report::Cwd("C:\\work\\x".into())]);
        assert_eq!(scan(&[b"\x1b]9;9;C:\\w\x07"]), [Report::Cwd("C:\\w".into())]);
        // OSC 9 semplice (notifica) non è una cartella.
        assert_eq!(scan(&[b"\x1b]9;hello\x07"]), []);
    }

    #[test]
    fn sequences_split_across_reads() {
        let r = scan(&[b"abc\x1b", b"]75", b"01;state=blo", b"cked:app=claude-code\x1b", b"\\done"]);
        assert_eq!(r, [Report::Status { state: Some("blocked".into()), app: Some("claude-code".into()) }]);
        let r = scan(&[b"\x1b]7;file://h/C:/a", b"b\x07"]);
        assert_eq!(r, [Report::Cwd("C:\\ab".into())]);
    }

    #[test]
    fn status_variants() {
        assert_eq!(scan(&[b"\x1b]7501;app=codex\x07"]), [Report::Status { state: None, app: Some("codex".into()) }]);
        assert_eq!(scan(&[b"\x1b]7501;?:states=idle,working\x07"]), []);
        assert_eq!(scan(&[b"\x1b]7501;sub;state=done\x07"]), []);
    }

    #[test]
    fn ignores_other_sequences_and_overflow() {
        assert_eq!(scan(&[b"\x1b]0;title\x07\x1b[31mred\x1b]2;t\x1b\\"]), []);
        // ESC dentro una OSC la interrompe; la OSC seguente viene letta.
        assert_eq!(scan(&[b"\x1b]7;file://h/C:/x\x1b]9;9;C:\\y\x07"]), [Report::Cwd("C:\\y".into())]);
        let mut long = b"\x1b]7;file://h/C:/".to_vec();
        long.extend(std::iter::repeat_n(b'a', MAX_OSC));
        long.extend(b"\x07\x1b]9;9;C:\\ok\x07");
        assert_eq!(scan(&[&long]), [Report::Cwd("C:\\ok".into())]);
    }

    #[test]
    fn osc52_copies_but_never_reads() {
        // "ciao è" in base64.
        assert_eq!(scan(&[b"\x1b]52;c;Y2lhbyDDqA==\x07"]), [Report::Clipboard("ciao è".into())]);
        assert_eq!(scan(&[b"\x1b]52;;aGk=\x1b\\"]), [Report::Clipboard("hi".into())]);
        assert_eq!(scan(&[b"\x1b]52;c;?\x07"]), []);
        assert_eq!(scan(&[b"\x1b]52;c;!!\x07"]), []);
        // Testo lungo (oltre il limite delle altre OSC).
        let long = "x".repeat(10_000);
        use base64::Engine;
        let seq = format!("\x1b]52;c;{}\x07", base64::engine::general_purpose::STANDARD.encode(&long));
        assert_eq!(scan(&[seq.as_bytes()]), [Report::Clipboard(long)]);
    }

    #[test]
    fn upload_replies_and_end_offset() {
        let mut s = OscScanner::default();
        let mut out = Vec::new();
        s.feed(b"junk\x1b]7502;n1;probe;/home/a;b;c\x07tail", &mut out);
        assert_eq!(out, [Report::Upload("n1;probe;/home/a;b;c".into())]);
        let data = b"junk\x1b]7502;n1;ready\x1b\\tail";
        out.clear();
        s.feed(data, &mut out);
        assert_eq!(out, [Report::Upload("n1;ready".into())]);
        assert_eq!(&data[s.last_end.unwrap()..], b"tail");
        // Spezzata fra due letture: l'offset è relativo all'ultimo blocco.
        out.clear();
        s.feed(b"\x1b]7502;n1;do", &mut out);
        assert_eq!(s.last_end, None);
        s.feed(b"ne;0;ab\x07xy", &mut out);
        assert_eq!(out, [Report::Upload("n1;done;0;ab".into())]);
        assert_eq!(s.last_end, Some(8));
    }

    #[test]
    fn percent_decoding() {
        assert_eq!(percent_decode("/C:/a%2Bb%C3%A8").as_deref(), Some("/C:/a+bè"));
        assert_eq!(percent_decode("/x%"), Some("/x%".into()));
        assert_eq!(percent_decode("/x%zz"), Some("/x%zz".into()));
    }

    #[test]
    fn osc133_prompt_markers_and_exit_code() {
        assert_eq!(
            scan(&[b"\x1b]133;A\x07\x1b]133;B\x1b\\\x1b]133;C\x07\x1b]133;D;101\x1b\\"]),
            [
                Report::PromptMarker(PromptMarker::PromptStart),
                Report::PromptMarker(PromptMarker::CommandStart),
                Report::PromptMarker(PromptMarker::CommandExecuted),
                Report::PromptMarker(PromptMarker::CommandFinished(Some(101))),
            ]
        );
        // D senza codice, con parametri in coda o codice non numerico.
        assert_eq!(scan(&[b"\x1b]133;D\x07"]), [Report::PromptMarker(PromptMarker::CommandFinished(None))]);
        assert_eq!(
            scan(&[b"\x1b]133;D;0;aid=abc\x07"]),
            [Report::PromptMarker(PromptMarker::CommandFinished(Some(0)))]
        );
        assert_eq!(scan(&[b"\x1b]133;D;boh\x07"]), [Report::PromptMarker(PromptMarker::CommandFinished(None))]);
        // Marcatura sconosciuta o spezzata fra due letture.
        assert_eq!(scan(&[b"\x1b]133;P;k=1\x07"]), []);
        assert_eq!(
            scan(&[b"\x1b]133;D", b";7\x07"]),
            [Report::PromptMarker(PromptMarker::CommandFinished(Some(7)))]
        );
    }
}
