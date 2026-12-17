//! Dove vivono gli indici e come si aprono: `%LOCALAPPDATA%\spritzer\index\<hash16>.spx`, con
//! `hash16` = primi 16 caratteri esadecimali dello SHA-256 del percorso canonico della cartella
//! del workspace (minuscolo su Windows). Scrittura atomica (`.spx.tmp` + `rename`), lettura a
//! pagine, pulizia dei file vecchi (`lifecycle::STALE_DAYS`).
//!
//! Ondata 2, agente 2a.

use crate::entity::index::spx::{SpxError, SpxReader};
use std::fs::File;
use std::io::{self, BufReader};
use std::path::{Path, PathBuf};

/// Cartella degli indici (creata se manca); `None` se `%LOCALAPPDATA%` non c'è.
pub fn index_dir() -> Option<PathBuf> {
    None
}

/// File `.spx` di una cartella di workspace.
pub fn spx_path(dir: &Path, root: &Path) -> PathBuf {
    dir.join("0000000000000000.spx")
}

/// Apre l'indice e controlla che sia della stessa cartella (anti-collisione dell'hash).
pub fn open(path: &Path, root: &Path) -> Result<SpxReader<BufReader<File>>, SpxError> {
    Err(SpxError::Io(io::Error::from(io::ErrorKind::NotFound)))
}

/// Scrive con `write` in `<path>.tmp` e lo sostituisce atomicamente a `path`.
pub fn write_atomic(path: &Path, write: &mut dyn FnMut(&mut dyn io::Write) -> io::Result<()>) -> io::Result<()> {
    Err(io::Error::from(io::ErrorKind::Unsupported))
}

/// Cancella i `.spx` (e i `.tmp` rimasti) non usati da `stale_days` o di cartelle sparite.
pub fn cleanup(dir: &Path, stale_days: u64) {}
