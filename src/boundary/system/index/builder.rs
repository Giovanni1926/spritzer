//! Prima indicizzazione e compattazione (piano §4 e §4-quater): legge i file a lotti su più
//! worker a priorità bassa, estrae i `FileFacts` (`entity::index::facts`), costruisce lo
//! `SpxData` e lo scrive con `store::write_atomic`. Interrompibile in ogni momento; avanzamento
//! con `progress(fatti, totali)`.
//!
//! Ondata 2, agente 2b.

use crate::entity::index::spx::SpxData;
use crate::entity::index::{FileEntry, FileFacts, FileId};
use std::path::Path;
use std::sync::atomic::AtomicBool;

/// Costruisce l'indice completo dei `files` (ordinati, da `discover`). `None` se annullato.
pub fn build(root: &Path, files: Vec<FileEntry>, cancel: &AtomicBool, progress: &dyn Fn(u32, u32)) -> Option<SpxData> {
    None
}

/// Fonde un indice esistente con i fatti ricalcolati (`changed`: per percorso, `None` = file
/// cancellato) e con l'elenco aggiornato dei file.
pub fn merge(base: SpxData, files: Vec<FileEntry>, changed: Vec<(String, Option<FileFacts>)>) -> SpxData {
    base
}

/// Aggiunge i fatti di un file allo `SpxData` in costruzione (usato da `build` e `merge`).
pub fn add_facts(data: &mut SpxData, file: FileId, facts: &FileFacts) {}
