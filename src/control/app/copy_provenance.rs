//! Registro delle copie fatte dentro Spritzer: a ogni copia si annotano l'origine e
//! l'impronta SHA-256 del testo, tenute in memoria con un numero massimo di voci.
//!
//! Serve alla finestra del prompt (I-17): quando un blocco incollato ha la stessa impronta di
//! una copia registrata, il tipo e gli attributi del blocco vengono dal registro invece di
//! essere indovinati dalla forma delle righe. Le origini sono i cinque punti di copia:
//! terminale (pane, comando e uscita quando ci sono), editor (file e righe), griglia SQL
//! (connessione e query), risposta `.http` (richiesta e stato) e browser di debug (pagina).

use crate::entity::prompt::emit::Provenance;
use crate::entity::prompt::known::{Known, KnownKind};
use sha2::{Digest, Sha256};
use std::collections::VecDeque;
use std::ops::Range;
use std::path::Path;
use std::sync::{Mutex, OnceLock};

/// Numero massimo di copie ricordate: le più vecchie escono.
pub const MAX_ENTRIES: usize = 32;

/// Tipo certo del blocco che la finestra ricava dalla provenienza (I-17).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlockKind {
    /// Uscita di un comando nel terminale (caso 1).
    Log,
    /// Codice di un file, con `file:riga-riga` (caso 2).
    Code,
    /// Righe della griglia dei risultati SQL (caso 3).
    Grid,
    /// Risposta di una richiesta `.http` (caso 4).
    Json,
    /// Errore del browser di debug (caso 5).
    Error,
}

/// Da dove viene il testo copiato.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Origin {
    /// Selezione o copy mode di un pane del terminale.
    Terminal {
        /// Nome leggibile del pane (programma o titolo del terminale).
        pane: String,
        /// Comando che ha prodotto l'uscita (dalle marcature OSC 133, se ci sono).
        command: Option<String>,
        /// Codice di uscita del comando (dalle marcature OSC 133, se c'è).
        exit_code: Option<i32>,
    },
    /// Testo copiato dall'editor di un file.
    Editor {
        /// Percorso del file.
        path: String,
        /// Prima riga della selezione (1-based, compresa).
        start_line: usize,
        /// Ultima riga della selezione (1-based, compresa).
        end_line: usize,
    },
    /// Copia dalla griglia dei risultati SQL (griglia, vista record, valore, messaggi, traccia).
    SqlGrid {
        /// Nome della connessione.
        connection: String,
        /// Istruzione SQL che ha prodotto il risultato.
        query: String,
    },
    /// Copia della risposta di una richiesta `.http`.
    HttpResponse {
        /// Metodo e URL della richiesta.
        request: String,
        /// Stato HTTP della risposta (`None` per un errore di rete o di preparazione).
        status: Option<u16>,
    },
    /// Copia di un errore della console o della rete del browser di debug.
    BrowserError {
        /// Indirizzo della pagina.
        page: String,
    },
}

impl Origin {
    /// Tipo certo del blocco corrispondente al punto di copia.
    pub fn block_kind(&self) -> BlockKind {
        match self {
            Origin::Terminal { .. } => BlockKind::Log,
            Origin::Editor { .. } => BlockKind::Code,
            Origin::SqlGrid { .. } => BlockKind::Grid,
            Origin::HttpResponse { .. } => BlockKind::Json,
            Origin::BrowserError { .. } => BlockKind::Error,
        }
    }

    /// Riferimento `file:riga-riga` per il codice copiato dall'editor.
    pub fn reference(&self) -> Option<String> {
        match self {
            Origin::Editor { path, start_line, end_line } => {
                Some(format!("{path}:{start_line}-{end_line}"))
            }
            _ => None,
        }
    }
}

/// Una copia registrata: impronta del testo e origine.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// SHA-256 del testo con i fine riga normalizzati a `\n`.
    pub digest: [u8; 32],
    /// Origine della copia.
    pub origin: Origin,
}

/// Impronta SHA-256 del testo, con `\r\n` e `\r` normalizzati a `\n` e senza gli a capo in testa
/// e in coda (la copia di un editor e l'incolla negli appunti possono avere fine riga diversi).
pub fn fingerprint(text: &str) -> [u8; 32] {
    let normalized = if text.contains('\r') { text.replace("\r\n", "\n").replace('\r', "\n") } else { text.to_string() };
    let digest = Sha256::digest(normalized.trim_matches('\n').as_bytes());
    let mut out = [0u8; 32];
    out.copy_from_slice(&digest);
    out
}

/// Registro in memoria delle ultime copie, dalla più recente alla più vecchia.
pub struct Registry {
    entries: VecDeque<Entry>,
    max: usize,
}

impl Registry {
    /// Registro vuoto con al massimo `max` voci (almeno una).
    pub fn new(max: usize) -> Self {
        Registry { entries: VecDeque::new(), max: max.max(1) }
    }

    /// Annota una copia; se la stessa impronta c'è già, la voce si sposta in cima con la nuova
    /// origine. Oltre il limite si scartano le voci più vecchie.
    pub fn record(&mut self, text: &str, origin: Origin) {
        let digest = fingerprint(text);
        self.entries.retain(|e| e.digest != digest);
        self.entries.push_front(Entry { digest, origin });
        while self.entries.len() > self.max {
            self.entries.pop_back();
        }
    }

    /// Voce la cui impronta coincide con `text`, se c'è.
    pub fn lookup(&self, text: &str) -> Option<&Entry> {
        let digest = fingerprint(text);
        self.entries.iter().find(|e| e.digest == digest)
    }

    /// Numero di copie ricordate.
    #[allow(dead_code)]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    #[allow(dead_code)]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Dimentica tutte le copie.
    pub fn clear(&mut self) {
        self.entries.clear();
    }
}

/// Blocchi di provenienza nota dentro il «Prima»: ogni copia incollata (`copies`, testo e
/// origine) che si ritrova identica, su righe intere, dentro un tratto incollato. Un testo
/// cambiato non si ritrova e si classifica dalla forma. `root` rende relativi i percorsi.
pub fn known_blocks(text: &str, pasted: &[Range<usize>], copies: &[(String, Origin)], root: &Path) -> Vec<Known> {
    // Prima le copie più lunghe: una copia contenuta in un'altra non la spezza. A parità vince
    // l'ultima incollata.
    let mut order: Vec<&(String, Origin)> = copies.iter().rev().collect();
    order.sort_by_key(|(t, _)| std::cmp::Reverse(t.len()));
    let mut out: Vec<Known> = Vec::new();
    for (copy, origin) in order {
        if copy.is_empty() {
            continue;
        }
        for p in pasted {
            let Some(slice) = text.get(p.clone()) else { continue };
            for (at, _) in slice.match_indices(copy.as_str()) {
                let range = p.start + at..p.start + at + copy.len();
                let whole_lines = (range.start == 0 || text[..range.start].ends_with('\n'))
                    && matches!(text[range.end..].chars().next(), None | Some('\n' | '\r'));
                if whole_lines && !out.iter().any(|k| k.range.start < range.end && range.start < k.range.end) {
                    out.push(known(range, origin, root));
                }
            }
        }
    }
    out.sort_by_key(|k| k.range.start);
    out
}

fn known(range: Range<usize>, origin: &Origin, root: &Path) -> Known {
    let mut p = Provenance::default();
    let mut reference = None;
    let kind = match origin.block_kind() {
        BlockKind::Log => KnownKind::Log,
        BlockKind::Code => KnownKind::Code,
        BlockKind::Grid => KnownKind::Grid,
        BlockKind::Json => KnownKind::Json,
        BlockKind::Error => KnownKind::Error,
    };
    match origin {
        Origin::Terminal { pane, command, exit_code } => {
            p.command = command.clone();
            p.exit_code = *exit_code;
            if command.is_none() {
                p.origin = Some(pane.clone());
            }
        }
        Origin::Editor { path, start_line, end_line } => {
            let relative = Path::new(path).strip_prefix(root).map(|r| r.to_string_lossy().into_owned());
            let path = relative.unwrap_or_else(|_| path.clone()).replace('\\', "/");
            reference = Origin::Editor { path, start_line: *start_line, end_line: *end_line }.reference();
            p.origin = reference.clone();
        }
        Origin::SqlGrid { connection, query } => {
            p.extra = vec![("connessione", connection.clone()), ("query", query.trim().to_string())];
            p.extra.retain(|(_, v)| !v.is_empty());
        }
        Origin::HttpResponse { request, status } => {
            p.extra = vec![("richiesta", request.clone())];
            p.extra.extend(status.map(|s| ("stato", s.to_string())));
        }
        Origin::BrowserError { page } => p.extra = vec![("pagina", page.clone())],
    }
    Known::new(range, kind, reference, p)
}

fn global() -> &'static Mutex<Registry> {
    static REGISTRY: OnceLock<Mutex<Registry>> = OnceLock::new();
    REGISTRY.get_or_init(|| Mutex::new(Registry::new(MAX_ENTRIES)))
}

fn lock() -> std::sync::MutexGuard<'static, Registry> {
    global().lock().unwrap_or_else(|e| e.into_inner())
}

/// Annota una copia nel registro condiviso.
pub fn record(text: &str, origin: Origin) {
    lock().record(text, origin);
}

/// Cerca nel registro condiviso la copia con l'impronta di `text`.
pub fn lookup(text: &str) -> Option<Entry> {
    lock().lookup(text).cloned()
}

/// Dimentica tutte le copie del registro condiviso.
#[allow(dead_code)]
pub fn clear() {
    lock().clear();
}

/// Ricorda una copia incollata in un campo: lo stesso testo tiene l'ultima origine e restano solo
/// le ultime [`MAX_ENTRIES`] copie, dalla più vecchia alla più recente.
pub fn remember_copy(copies: &mut Vec<(String, Origin)>, text: String, origin: Origin) {
    copies.retain(|(t, _)| *t != text);
    copies.push((text, origin));
    if copies.len() > MAX_ENTRIES {
        copies.remove(0);
    }
}

/// Cerca nel registro condiviso la copia di `text`: restituisce il testo senza a capo in testa e
/// in coda e la sua origine, se c'è.
pub fn lookup_pasted(text: &str) -> Option<(String, Origin)> {
    let entry = lookup(text)?;
    Some((text.trim_matches(['\n', '\r']).to_string(), entry.origin))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn terminal() -> Origin {
        Origin::Terminal {
            pane: "pwsh".into(),
            command: Some("cargo test sql::".into()),
            exit_code: Some(101),
        }
    }

    fn editor() -> Origin {
        Origin::Editor { path: "src/entity/sql.rs".into(), start_line: 1446, end_line: 1460 }
    }

    fn sql() -> Origin {
        Origin::SqlGrid { connection: "prova".into(), query: "SELECT * FROM ordini".into() }
    }

    fn http() -> Origin {
        Origin::HttpResponse { request: "GET https://api.example.com/ordini".into(), status: Some(200) }
    }

    fn browser() -> Origin {
        Origin::BrowserError { page: "http://localhost:8080/ordini".into() }
    }

    #[test]
    fn record_and_lookup_each_origin() {
        let mut r = Registry::new(MAX_ENTRIES);
        let cases = [
            ("uscita del log", terminal()),
            ("righe del codice", editor()),
            ("celle della griglia", sql()),
            ("risposta json", http()),
            ("[error] errore", browser()),
        ];
        for (text, origin) in &cases {
            r.record(text, origin.clone());
            let found = r.lookup(text).expect("copia registrata");
            assert_eq!(&found.origin, origin);
            assert_eq!(found.digest, fingerprint(text));
        }
        assert_eq!(r.len(), cases.len());
    }

    #[test]
    fn changed_text_does_not_match() {
        let mut r = Registry::new(MAX_ENTRIES);
        r.record("riga 1\nriga 2\n", editor());
        assert!(r.lookup("riga 1\nriga 2 modificata\n").is_none());
    }

    #[test]
    fn line_endings_are_normalized() {
        let mut r = Registry::new(MAX_ENTRIES);
        r.record("prima\nseconda\n", terminal());
        assert!(r.lookup("prima\r\nseconda\r\n").is_some());
        assert!(r.lookup("prima\rseconda\r").is_some());
        assert_eq!(fingerprint("a\r\nb"), fingerprint("a\nb"));
    }

    #[test]
    fn max_entries_evicts_oldest() {
        let mut r = Registry::new(2);
        r.record("vecchia", terminal());
        r.record("media", sql());
        r.record("nuova", http());
        assert_eq!(r.len(), 2);
        assert!(r.lookup("vecchia").is_none());
        assert!(r.lookup("media").is_some());
        assert!(r.lookup("nuova").is_some());
    }

    #[test]
    fn duplicate_digest_updates_origin_and_moves_to_front() {
        let mut r = Registry::new(2);
        r.record("stesso testo", terminal());
        r.record("altro", sql());
        r.record("stesso testo", http());
        assert_eq!(r.len(), 2);
        assert!(r.lookup("altro").is_some());
        assert_eq!(r.lookup("stesso testo").unwrap().origin, http());
    }

    #[test]
    fn remember_copy_keeps_last_origin_and_limit() {
        let mut copies = Vec::new();
        remember_copy(&mut copies, "x".into(), terminal());
        remember_copy(&mut copies, "x".into(), editor());
        assert_eq!(copies, [("x".to_string(), editor())]);
        for i in 0..MAX_ENTRIES + 2 {
            remember_copy(&mut copies, format!("testo {i}"), sql());
        }
        assert_eq!(copies.len(), MAX_ENTRIES);
        assert!(copies.iter().all(|(t, _)| t != "x"));
        assert_eq!(copies.last().unwrap().0, format!("testo {}", MAX_ENTRIES + 1));
    }

    #[test]
    fn clear_empties_registry() {
        let mut r = Registry::new(4);
        r.record("testo", editor());
        r.clear();
        assert!(r.is_empty());
        assert!(r.lookup("testo").is_none());
    }

    #[test]
    fn global_registry_roundtrip() {
        clear();
        record("testo condiviso", terminal());
        assert_eq!(lookup("testo condiviso").unwrap().origin, terminal());
        assert!(lookup("altro testo").is_none());
        clear();
        assert!(lookup("testo condiviso").is_none());
    }

    #[test]
    fn known_blocks_find_the_copy_inside_pasted_text() {
        let copy = "riga uno\nriga due".to_string();
        let text = format!("guarda\n\n{copy}\n\ne basta");
        let copies = [(copy.clone(), terminal())];
        let got = known_blocks(&text, &[8..8 + copy.len()], &copies, Path::new("C:/x"));
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].range, 8..8 + copy.len());
        assert_eq!(got[0].kind, KnownKind::Log);
        assert_eq!(got[0].provenance.command.as_deref(), Some("cargo test sql::"));
        assert_eq!(got[0].provenance.exit_code, Some(101));
    }

    #[test]
    fn known_blocks_ignore_changed_or_written_or_partial_line_text() {
        let copies = [("riga uno".to_string(), terminal())];
        let root = Path::new("C:/x");
        let changed = "riga unx";
        assert!(known_blocks(changed, std::slice::from_ref(&(0..8)), &copies, root).is_empty());
        assert!(known_blocks("riga uno", &[], &copies, root).is_empty());
        let inline = "vedi riga uno qui";
        assert!(known_blocks(inline, std::slice::from_ref(&(5..13)), &copies, root).is_empty());
    }

    #[test]
    fn editor_reference_is_relative_to_the_workspace() {
        let origin = Origin::Editor { path: "C:\\ws\\src\\entity\\sql.rs".into(), start_line: 1446, end_line: 1460 };
        let got = known_blocks("x", std::slice::from_ref(&(0..1)), &[("x".into(), origin)], Path::new("C:\\ws"));
        assert_eq!(got[0].reference.as_deref(), Some("src/entity/sql.rs:1446-1460"));
        assert_eq!(got[0].kind, KnownKind::Code);
    }

    #[test]
    fn sql_and_http_attributes() {
        let root = Path::new("C:/x");
        let k = known(0..1, &sql(), root);
        assert_eq!(k.provenance.extra, [("connessione", "prova".to_string()), ("query", "SELECT * FROM ordini".to_string())]);
        let k = known(0..1, &http(), root);
        assert_eq!(k.provenance.extra[1], ("stato", "200".to_string()));
        assert_eq!(known(0..1, &browser(), root).kind, KnownKind::Error);
    }

    #[test]
    fn leading_and_trailing_newlines_do_not_change_the_fingerprint() {
        assert_eq!(fingerprint("\r\na\r\n"), fingerprint("a"));
    }

    #[test]
    fn block_kinds_and_editor_reference() {
        assert_eq!(terminal().block_kind(), BlockKind::Log);
        assert_eq!(editor().block_kind(), BlockKind::Code);
        assert_eq!(sql().block_kind(), BlockKind::Grid);
        assert_eq!(http().block_kind(), BlockKind::Json);
        assert_eq!(browser().block_kind(), BlockKind::Error);
        assert_eq!(editor().reference().as_deref(), Some("src/entity/sql.rs:1446-1460"));
        assert_eq!(terminal().reference(), None);
    }
}
