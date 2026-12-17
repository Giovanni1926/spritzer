//! Scoperta dei file del workspace: `git ls-files --cached --others --exclude-standard -z` se la
//! cartella è in un repository git, altrimenti visita ricorsiva che salta le cartelle di
//! `entity::file_tree::HIDDEN`. I file vengono consegnati a lotti, così il doppio `Shift` funziona
//! prima che la scoperta finisca (*dumb mode*, piano §4-quater.5).
//!
//! Ondata 2, agente 2a.

use crate::entity::index::FileEntry;
use std::path::Path;
use std::sync::atomic::AtomicBool;

/// Elenco completo, ordinato per percorso relativo (`/`), con `mtime`, `size` e linguaggio.
/// Chiama `on_batch` ogni ~2000 file trovati. Si ferma (restituendo quello che ha) se `cancel`.
pub fn discover(root: &Path, cancel: &AtomicBool, on_batch: &mut dyn FnMut(&[FileEntry])) -> Vec<FileEntry> {
    Vec::new()
}
