//! Motore dell'indice di ricerca, **uno per workspace** (docs/PIANO-RICERCA-E-INDICE.md §4-ter,
//! §4-quater): scoperta dei file, costruzione e lettura del `.spx` in
//! `%LOCALAPPDATA%\spritzer\index\`, `DirtyOverlay` dai cambiamenti di `fswatch`, ricerca
//! parallela interrompibile con risultati in streaming.
//!
//! Regola d'oro: **il thread della UI non aspetta mai**. Ogni metodo di [`IndexRegistry`] torna
//! in microsecondi: niente I/O, niente lock tenuti dall'indicizzatore. Lo stato leggibile è un
//! `Arc<Snapshot>` scambiato a fine lavoro; i lavori pesanti girano su thread a priorità bassa
//! (`os::set_background_priority`), le ricerche su un pool a priorità normale. Le notifiche
//! arrivano con `Wake::Index` (stato/avanzamento, raggruppate a ≥ 100 ms) e `Wake::Search`
//! (risultati nuovi, a lotti ogni ~25 ms).
//!
//! Proprietari nelle ondate: `mod.rs` e `search.rs` agente 2d; `store.rs` e `discover.rs` 2a;
//! `builder.rs` 2b; `overlay.rs` 2c.

// Scheletro dell'ondata 0: i corpi arrivano nell'ondata 2; si toglie nell'ondata 4.
#![allow(dead_code, unused_variables)]

mod builder;
mod discover;
mod overlay;
mod search;
mod store;

use crate::boundary::system::fswatch::Changes;
use crate::control::input::Waker;
use crate::entity::index::{FileEntry, Hit, IndexState, SearchOpts, SymbolKind, UnsavedDoc};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

/// Fotografia pubblicata dell'indice di un workspace: si clona l'`Arc` e si legge senza lock.
#[derive(Clone, Debug, Default)]
pub struct Snapshot {
    pub root: PathBuf,
    pub state: IndexState,
    /// File del workspace noti finora (in *dumb mode* l'elenco della scoperta, anche parziale),
    /// ordinati per percorso relativo.
    pub files: Arc<Vec<FileEntry>>,
}

/// Richiesta di Cerca nei file.
#[derive(Clone, Debug)]
pub struct SearchRequest {
    /// Cartella del workspace in cui nasce la ricerca.
    pub root: PathBuf,
    pub query: String,
    pub opts: SearchOpts,
    /// Filtro facoltativo sui file: maschere separate da virgola (`*.rs, src/`); vuoto = tutti.
    pub filter: String,
    /// Documenti non salvati del workspace (cercati in memoria, al posto del disco).
    pub unsaved: Vec<UnsavedDoc>,
    /// Tetto ai risultati.
    pub max_hits: usize,
}

/// Cosa cerca il `Ctrl+Click`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SymbolQuery {
    Definitions,
    Usages,
}

/// Richiesta di definizioni o usage di un identificatore.
#[derive(Clone, Debug)]
pub struct SymbolRequest {
    pub root: PathBuf,
    /// Nome com'è scritto.
    pub name: String,
    pub what: SymbolQuery,
    pub unsaved: Vec<UnsavedDoc>,
    pub max_hits: usize,
}

/// Un risultato: occorrenza (Cerca nei file, usage) o definizione (con il suo tipo).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub hit: Hit,
    pub def: Option<SymbolKind>,
}

/// Lotto di risultati preso con [`SearchHandle::take`].
#[derive(Clone, Debug, Default)]
pub struct Batch {
    pub found: Vec<Found>,
    /// Ricerca finita (o annullata, o tetto raggiunto).
    pub done: bool,
    /// File verificati finora / da verificare.
    pub scanned: u32,
    pub total: u32,
    /// La ricerca è andata in scansione diretta perché l'indice non era pronto.
    pub dumb: bool,
    /// Errore della richiesta (regex non valida, cartella sparita).
    pub error: Option<String>,
}

#[derive(Default)]
struct Progress {
    batch: Batch,
}

/// Maniglia di una ricerca in corso. Distrutta o con [`SearchHandle::cancel`] i worker si fermano
/// al file successivo.
pub struct SearchHandle {
    cancel: Arc<AtomicBool>,
    progress: Arc<Mutex<Progress>>,
}

impl SearchHandle {
    /// Risultati arrivati dall'ultima chiamata (con i contatori aggiornati).
    pub fn take(&self) -> Batch {
        let mut p = self.progress.lock().unwrap();
        let found = std::mem::take(&mut p.batch.found);
        Batch { found, ..p.batch.clone() }
    }

    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

impl Drop for SearchHandle {
    fn drop(&mut self) {
        self.cancel();
    }
}

/// Registro degli indici, uno per cartella di workspace.
pub struct IndexRegistry {
    waker: Waker,
}

impl IndexRegistry {
    pub fn new(waker: Waker) -> Self {
        Self { waker }
    }

    /// Workspace aperti (cartelle) e quello attivo. Chiamato spesso dalla UI: se nulla è cambiato
    /// non fa niente; altrimenti apre, chiude e cambia priorità in background.
    pub fn sync(&mut self, roots: &[&Path], active: Option<&Path>) {}

    /// Fotografia dell'indice della cartella (`None` se nessun workspace la usa).
    pub fn snapshot(&self, root: &Path) -> Option<Arc<Snapshot>> {
        None
    }

    /// Stato per l'indicatore della barra di stato.
    pub fn state(&self, root: &Path) -> IndexState {
        IndexState::Absent
    }

    /// File cambiati sul disco nella cartella osservata (quella del workspace attivo).
    pub fn on_fs_changes(&self, root: &Path, changes: &Changes) {}

    /// Avvia Cerca nei file (con indice o in scansione diretta).
    pub fn search(&self, req: SearchRequest) -> SearchHandle {
        Self::empty_handle()
    }

    /// Avvia la ricerca di definizioni o usage per il `Ctrl+Click`.
    pub fn symbols(&self, req: SymbolRequest) -> SearchHandle {
        Self::empty_handle()
    }

    /// Uscita dall'app: annulla tutto senza aspettare i thread.
    pub fn shutdown(&mut self) {}

    fn empty_handle() -> SearchHandle {
        let progress = Progress { batch: Batch { done: true, ..Batch::default() } };
        SearchHandle { cancel: Arc::default(), progress: Arc::new(Mutex::new(progress)) }
    }
}
