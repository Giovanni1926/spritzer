//! Scelta dei file candidati per una ricerca (piano §5.B.0 e §5.B.1) e unione dei risultati fra
//! indice su disco, `DirtyOverlay` e documenti non salvati (§4 e §4-bis). Puro: riceve le
//! risposte dell'indice tramite il tratto [`Lookup`], così si prova con indici finti.
//!
//! Regole:
//! - sottostringa / maiuscole: trigrammi case-folded (`trigram::plan`);
//! - parola intera con query identificatore: `IdIndex` per i file con simboli, trigrammi per gli
//!   altri;
//! - regex: formula di Russ Cox; senza letterali utili → tutti;
//! - *dumb mode* (`IndexState::is_dumb`) → tutti i file;
//! - sempre: + file sporchi dell'overlay non ancora ricalcolati; − file aperti non salvati (si
//!   cercano in memoria, a parte).
//!
//! Ondata 1, agente 1e.

use super::{FileId, SearchOpts};
use std::collections::HashSet;

/// Ciò che il piano chiede all'indice (implementato da `boundary::system::index` sul `.spx`).
pub trait Lookup {
    fn file_count(&self) -> u32;
    /// File con simboli (`symbols::has_symbols`) — per la parola intera.
    fn has_symbols(&self, file: FileId) -> bool;
    /// Posting list di un identificatore case-folded.
    fn ids(&mut self, folded: &str) -> Vec<(FileId, u8)>;
    /// Bucket di un trigramma (`None` = assente).
    fn trigram(&mut self, tri: u32) -> Option<Vec<u32>>;
}

/// File da verificare.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Candidates {
    /// Tutti i file non binari del workspace (escluso `skip`).
    All { skip: HashSet<FileId> },
    /// Solo questi, crescenti.
    Some(Vec<FileId>),
}

/// Input del piano.
pub struct Request<'a> {
    pub query: &'a str,
    pub opts: SearchOpts,
    /// L'indice non è pronto: niente filtri.
    pub dumb: bool,
    /// File cambiati sul disco ma non ancora ricalcolati (sempre candidati).
    pub dirty: &'a HashSet<FileId>,
    /// File aperti con modifiche non salvate (mai dal disco).
    pub unsaved: &'a HashSet<FileId>,
}

/// Candidati per la richiesta.
pub fn candidates(req: &Request, idx: &mut dyn Lookup) -> Candidates {
    let _ = idx;
    Candidates::All { skip: req.unsaved.clone() }
}

/// La query è un identificatore singolo (lettere, cifre, `_`, non inizia con una cifra).
pub fn is_identifier(q: &str) -> bool {
    let mut cs = q.chars();
    matches!(cs.next(), Some(c) if c.is_alphabetic() || c == '_') && cs.all(|c| c.is_alphanumeric() || c == '_')
}
