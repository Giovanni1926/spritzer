//! Formato `.spx` (*Spritzer Packed Index*, piano §3): header fisso da 32 byte, `FileTable`,
//! `SymbolTable`, `IdIndex` e `BucketTrigrams` in pagine DEFLATE indipendenti da ~64 KB, TOC con
//! indice sparso (prima chiave di ogni pagina) e SHA-256 finale dell'intero contenuto.
//!
//! Puro: lavora su `Write` e `Read + Seek` (il file vero lo apre `boundary::system::index`).
//! Il lettore tiene in RAM solo TOC, indici sparsi e `FileTable`; ogni ricerca legge e
//! decomprime una sola pagina.
//!
//! Ondata 1, agente 1a.

use super::{DefLoc, FileEntry, FileId};
use std::io::{self, Read, Seek, Write};

pub const MAGIC: &[u8; 4] = b"SPX1";
/// Dimensione non compressa a cui si taglia una pagina.
pub const PAGE_BYTES: usize = 64 * 1024;

/// Contenuto completo di un indice, pronto per la scrittura. Tutte le liste sono ordinate per
/// chiave (le definizioni per nome esatto, gli identificatori case-folded, i trigrammi per `u24`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SpxData {
    /// Cartella del workspace (verifica anti-collisione dell'hash del nome del file).
    pub root: String,
    /// Ordinati per `path`; l'indice nel vettore è il `FileId`.
    pub files: Vec<FileEntry>,
    pub defs: Vec<(String, Vec<DefLoc>)>,
    pub ids: Vec<(String, Vec<(FileId, u8)>)>,
    /// Trigramma → bucket (`file_id >> BUCKET_SHIFT`) crescenti.
    pub trigrams: Vec<(u32, Vec<u32>)>,
}

#[derive(Debug)]
pub enum SpxError {
    Io(io::Error),
    BadMagic,
    /// Versione del formato diversa da `FORMAT_VERSION`: si ricostruisce.
    Version(u16),
    /// Checksum o struttura non validi.
    Corrupt(&'static str),
}

impl From<io::Error> for SpxError {
    fn from(e: io::Error) -> Self {
        SpxError::Io(e)
    }
}

impl std::fmt::Display for SpxError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SpxError::Io(e) => write!(f, "{e}"),
            SpxError::BadMagic => f.write_str("non è un indice .spx"),
            SpxError::Version(v) => write!(f, "versione del formato {v} non supportata"),
            SpxError::Corrupt(what) => write!(f, "indice danneggiato: {what}"),
        }
    }
}

/// Scrive l'indice completo.
pub fn write(data: &SpxData, out: &mut impl Write) -> io::Result<()> {
    let _ = (data, out);
    Ok(())
}

/// Controlla l'SHA-256 finale di un file `.spx` già letto per intero (usato dai test e dalla
/// verifica facoltativa in background, non all'apertura).
pub fn verify(bytes: &[u8]) -> Result<(), SpxError> {
    let _ = bytes;
    Err(SpxError::Corrupt("non implementato"))
}

/// Lettore a pagine.
pub struct SpxReader<R: Read + Seek> {
    src: R,
    root: String,
    files: Vec<FileEntry>,
}

impl<R: Read + Seek> SpxReader<R> {
    /// Legge header, TOC e `FileTable` (pochi ms anche su progetti grandi).
    pub fn open(src: R) -> Result<Self, SpxError> {
        let _ = src;
        Err(SpxError::Corrupt("non implementato"))
    }

    pub fn root(&self) -> &str {
        &self.root
    }

    /// `FileTable` completa (l'indice nel vettore è il `FileId`).
    pub fn files(&self) -> &[FileEntry] {
        &self.files
    }

    /// Definizioni con questo nome esatto.
    pub fn defs(&mut self, name: &str) -> Result<Vec<DefLoc>, SpxError> {
        let _ = name;
        Ok(Vec::new())
    }

    /// Posting list di un identificatore (già case-folded).
    pub fn ids(&mut self, folded: &str) -> Result<Vec<(FileId, u8)>, SpxError> {
        let _ = folded;
        Ok(Vec::new())
    }

    /// Bucket di un trigramma; `None` se il trigramma non compare in nessun file.
    pub fn trigram(&mut self, tri: u32) -> Result<Option<Vec<u32>>, SpxError> {
        let _ = tri;
        Ok(None)
    }

    /// Tutto il contenuto (per la compattazione base + overlay, in background).
    pub fn read_all(&mut self) -> Result<SpxData, SpxError> {
        Err(SpxError::Corrupt("non implementato"))
    }
}
