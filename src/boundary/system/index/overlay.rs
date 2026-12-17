//! `DirtyOverlay` (piano §4): file cambiati dopo la scrittura del `.spx`, dai cambiamenti di
//! `fswatch` e dalla riconciliazione `(mtime, size)` all'apertura e al ritorno sul workspace.
//! Tiene l'insieme dei file da ignorare nella base e i `FileFacts` ricalcolati in memoria; un file
//! sporco non ancora ricalcolato resta candidato sempre (risultati esatti). Oltre le soglie
//! chiede la compattazione.
//!
//! Ondata 2, agente 2c.

use crate::boundary::system::fswatch::Changes;
use crate::entity::index::{FileEntry, FileFacts, FileId};
use std::collections::{HashMap, HashSet};
use std::path::Path;

/// File sporchi oltre i quali si compatta.
pub const COMPACT_FILES: usize = 64;
/// Secondi di quiete dopo l'ultimo cambiamento prima di compattare.
pub const COMPACT_IDLE_SECS: u64 = 60;

#[derive(Default)]
pub struct DirtyOverlay {
    /// File della base da non usare (cambiati o cancellati).
    pub stale: HashSet<FileId>,
    /// Fatti ricalcolati per percorso relativo (`None` = cancellato).
    pub facts: HashMap<String, Option<FileFacts>>,
    /// Percorsi cambiati ma non ancora ricalcolati (candidati sempre).
    pub pending: HashSet<String>,
}

impl DirtyOverlay {
    /// Confronta l'elenco attuale con la `FileTable` della base e segna i file diversi.
    pub fn reconcile(&mut self, base: &[FileEntry], now: &[FileEntry]) {}

    /// Cambiamenti di `fswatch` (percorsi assoluti sotto `root`; `overflow` = riconcilia tutto).
    pub fn on_changes(&mut self, root: &Path, base: &[FileEntry], changes: &Changes) {}

    /// Ricalcola i file in `pending` (in background); restituisce quanti ne ha fatti.
    pub fn refresh(&mut self, root: &Path, limit: usize) -> usize {
        0
    }

    /// Serve una compattazione.
    pub fn wants_compaction(&self, idle_secs: u64) -> bool {
        false
    }
}
