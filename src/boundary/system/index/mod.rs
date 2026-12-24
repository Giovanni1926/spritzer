//! Motore dell'indice di ricerca, **uno per workspace** (docs/studi/PIANO-RICERCA-E-INDICE.md §4-ter,
//! §4-quater): scoperta dei file, costruzione e lettura del `.spx` in
//! `%LOCALAPPDATA%\spritzer\index\`, `DirtyOverlay` dai cambiamenti di `fswatch`, ricerca
//! parallela interrompibile con risultati in streaming.
//!
//! Regola d'oro: **il thread della UI non aspetta mai**. Ogni metodo di [`IndexRegistry`] torna
//! in microsecondi: niente I/O, niente lock tenuti dall'indicizzatore. Lo stato leggibile è un
//! `Arc<Snapshot>` scambiato a fine lavoro; i lavori pesanti girano su thread a priorità bassa
//! (`os::set_low_priority`: CPU bassa, I/O normale), le ricerche su un pool a priorità normale. Le notifiche
//! arrivano con `Wake::Index` (stato/avanzamento, raggruppate a ≥ 100 ms) e `Wake::Search`
//! (risultati nuovi, a lotti ogni ~25 ms).
//!
//! Modello dei thread:
//! - **UI**: `sync` confronta con l'ultimo valore e manda comandi al coordinatore solo se cambia;
//!   `state`/`snapshot` clonano un `Arc` sotto un `Mutex` tenuto per nanosecondi; `search` e
//!   `symbols` mandano il lavoro a `index-search-pool`, che avvia il thread, e tornano subito.
//! - **`index-coord`** (priorità bassa): possiede la `lifecycle::Policy`, gli overlay e le basi;
//!   riceve i comandi della UI e i risultati dei lavori, fa un giro ogni secondo (`Tick`,
//!   ricalcolo dei file sporchi, compattazione), pubblica gli `Snapshot` e raggruppa i
//!   `Wake::Index`.
//! - **`index-job`** (priorità bassa, uno per lavoro): caricamento + scoperta, costruzione,
//!   compattazione, riconciliazione. Il risultato torna al coordinatore sul canale; un lavoro
//!   di una cartella chiusa si ferma al primo controllo di `Slot::cancel` e viene ignorato.
//! - **`index-search`** (priorità normale, uno per ricerca, con i suoi worker): vedi
//!   `search.rs`.
//!
//! Proprietari nelle ondate: `mod.rs` e `search.rs` agente 2d; `store.rs` e `discover.rs` 2a;
//! `builder.rs` 2b; `overlay.rs` 2c.

mod builder;
mod describe;
mod discover;
mod overlay;
mod search;
mod store;

pub use describe::{DescribeHandle, DescribeRequest};

use crate::boundary::platform::os::{IoPriority, set_low_priority};
use crate::boundary::system::fswatch::Changes;
use crate::control::input::{Wake, Waker};
use crate::entity::config::IndexSpeed;
use crate::entity::index::lifecycle::{self, Action, Input, Policy, Turn};
use crate::entity::index::{
    spx, symbols as index_symbols, FileEntry, FileFacts, FileId, FileList, Hit, IndexState, ListChange,
    ListTracker, OnDisk, Origin, SearchOpts, SymbolKind, UnsavedDoc, CTX_DEF, MAX_FILE_BYTES,
};
use crate::entity::prompt::claims::{FileLines, Location};
use crate::entity::prompt::resolve::Candidate;
use crate::entity::text::syntax::Lang;
use overlay::DirtyOverlay;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Fotografia pubblicata dell'indice di un workspace: si clona l'`Arc` e si legge senza lock.
#[derive(Clone, Debug, Default)]
pub struct Snapshot {
    pub state: IndexState,
    /// File del workspace noti finora (in *dumb mode* l'elenco della scoperta, anche parziale),
    /// ordinati per percorso relativo. Quasi sempre è lo stesso `Arc` della base del `.spx`.
    pub files: Arc<FileList>,
    /// Indice scaricato dalla RAM in ricarica (decimi di secondo): `files` è vuoto, le ricerche
    /// aspettano e il doppio `Shift` lo tratta come un elenco parziale.
    pub loading: bool,
    /// File creati e cancellati dopo l'ultima scoperta, da applicare a `files`
    /// ([`workspace_files`]).
    pub change: Arc<ListChange>,
}

impl Snapshot {
    /// Segno dell'elenco dei file com'è adesso, per accorgersi quando cambia.
    pub fn files_mark(&self) -> FilesMark {
        FilesMark { files: Arc::downgrade(&self.files), change: Arc::downgrade(&self.change) }
    }
}

/// Vedi [`Snapshot::files_mark`]. Non tiene in memoria l'elenco; due segni sono uguali solo se
/// l'elenco è rimasto lo stesso (anche una rinomina, che non cambia il numero di file, conta).
#[derive(Clone, Debug)]
pub struct FilesMark {
    files: Weak<FileList>,
    change: Weak<ListChange>,
}

impl PartialEq for FilesMark {
    fn eq(&self, other: &Self) -> bool {
        Weak::ptr_eq(&self.files, &other.files) && Weak::ptr_eq(&self.change, &other.change)
    }
}

/// Un indice come lo mostra la coda delle indicizzazioni ([`IndexRegistry::overview`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IndexRow {
    /// Cartella del workspace, com'è arrivata dalla UI.
    pub root: PathBuf,
    pub state: IndexState,
    /// Posto nella coda dei lavori pesanti (`None` = nessun lavoro in vista).
    pub turn: Option<Turn>,
    /// La costruzione in corso è ripartita da un checkpoint.
    pub resumed: bool,
    /// File noti (elenco della scoperta o dell'indice).
    pub files: u32,
}

/// Coda pubblicata dal coordinatore: chiavi delle cartelle nell'ordine di `Policy::order`.
type Queue = Arc<Mutex<Arc<Vec<(String, Turn)>>>>;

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
    /// Definizioni del nome più vicino a quello scritto (refuso); serve l'indice pronto.
    Nearest,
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
    /// Riga 0-based del primo `#[cfg(test)]` del file del risultato, se c'è (solo file Rust).
    pub cfg_test_line: Option<u32>,
}

impl Found {
    /// Candidato per la risoluzione dei riferimenti nel prompt.
    pub fn candidate(&self) -> Candidate {
        Candidate::from_hit(&self.hit, self.def)
    }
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

impl Batch {
    /// I risultati del lotto come candidati per la risoluzione dei riferimenti nel prompt.
    pub fn candidates(&self) -> Vec<Candidate> {
        self.found.iter().map(Found::candidate).collect()
    }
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

// ---------------------------------------------------------------------------------------------
// Stato condiviso per cartella
// ---------------------------------------------------------------------------------------------

/// Vista dell'overlay per le ricerche (copiata dal coordinatore a ogni cambiamento).
#[derive(Debug, Default)]
struct DirtyView {
    /// File della base da non usare.
    stale: HashSet<FileId>,
    /// Percorsi sempre candidati (cambiati o nuovi), ordinati.
    always: Vec<String>,
    /// Percorsi cancellati.
    deleted: HashSet<String>,
}

impl DirtyView {
    fn of(o: &DirtyOverlay) -> DirtyView {
        let mut always: Vec<String> = o.always_candidates().map(str::to_string).collect();
        always.sort_unstable();
        always.dedup();
        let deleted = o.facts.iter().filter(|(_, f)| f.is_none()).map(|(p, _)| p.clone()).collect();
        DirtyView { stale: o.stale.clone(), always, deleted }
    }
}

/// Tutto ciò che la UI e le ricerche leggono di una cartella, scambiato in blocco.
#[derive(Clone, Debug, Default)]
struct Published {
    snap: Arc<Snapshot>,
    /// `FileTable` del `.spx` in uso (`None` = nessun indice usabile).
    base: Option<Arc<FileList>>,
    /// File del `.spx` in uso.
    spx: Option<PathBuf>,
    dirty: Arc<DirtyView>,
    /// `snap.files` è l'elenco completo (scoperta finita).
    complete: bool,
}

/// Una cartella di workspace aperta.
struct Slot {
    /// Chiave lessicale (vedi [`key_of`]).
    key: String,
    /// Percorso com'è arrivato dalla UI.
    root: PathBuf,
    published: Mutex<Arc<Published>>,
    /// Annulla i lavori di questa cartella (chiusura, uscita).
    cancel: AtomicBool,
    /// La costruzione in corso è ripartita da un checkpoint (`builder::build_resumable`).
    resumed: AtomicBool,
}

impl Slot {
    fn new(key: String, root: PathBuf) -> Slot {
        let snap = Arc::new(Snapshot::default());
        let published = Mutex::new(Arc::new(Published { snap, ..Published::default() }));
        Slot { key, root, published, cancel: AtomicBool::new(false), resumed: AtomicBool::new(false) }
    }

    fn get(&self) -> Arc<Published> {
        self.published.lock().unwrap().clone()
    }

    /// Sostituisce lo stato pubblicato: `f` riceve una copia (solo `Arc` e campi piccoli) da
    /// modificare, fuori dal lock. Il lock dura solo il confronto e lo scambio dell'`Arc` (chi
    /// aggiorna gira a priorità bassa: non deve poter tenere ferma la UI); se nel frattempo un
    /// altro thread ha pubblicato, si riapplica `f` alla versione nuova.
    fn update(&self, f: impl Fn(&mut Published, &mut Snapshot)) {
        loop {
            let cur = self.get();
            let mut p = (*cur).clone();
            let mut s = (*p.snap).clone();
            f(&mut p, &mut s);
            p.snap = Arc::new(s);
            let new = Arc::new(p);
            let mut g = self.published.lock().unwrap();
            if Arc::ptr_eq(&g, &cur) {
                let old = std::mem::replace(&mut *g, new);
                drop(g);
                drop(old);
                return;
            }
        }
    }

    fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }
}

/// Chiave di una cartella senza I/O (la UI non può canonicalizzare): minuscolo, separatori `\`,
/// senza prefisso `\\?\` né separatore finale. Due grafie diverse della stessa cartella (link,
/// unità mappate) restano due voci del registro; il `.spx` è comunque lo stesso.
fn key_of(p: &Path) -> String {
    let s = p.to_string_lossy().replace('/', "\\");
    let s = s.strip_prefix("\\\\?\\").unwrap_or(&s);
    let t = s.trim_end_matches('\\');
    let t = if t.len() == 2 && t.ends_with(':') { format!("{t}\\") } else { t.to_string() };
    t.to_lowercase()
}

/// `Wake::Index` raggruppati: al più uno ogni [`Notifier::GAP`]; quelli saltati li recupera il
/// giro del coordinatore.
struct Notifier {
    waker: Waker,
    last: Mutex<Option<Instant>>,
    pending: AtomicBool,
}

impl Notifier {
    const GAP: Duration = Duration::from_millis(100);

    fn poke(&self) {
        self.pending.store(true, Ordering::Relaxed);
        self.flush();
    }

    fn flush(&self) {
        if !self.pending.load(Ordering::Relaxed) {
            return;
        }
        let mut last = self.last.lock().unwrap();
        if last.is_some_and(|t| t.elapsed() < Self::GAP) {
            return;
        }
        *last = Some(Instant::now());
        self.pending.store(false, Ordering::Relaxed);
        drop(last);
        self.waker.wake(Wake::Index);
    }
}

// ---------------------------------------------------------------------------------------------
// Registro (thread UI)
// ---------------------------------------------------------------------------------------------

/// Priorità di I/O per i file letti dall'indice: normale in `fast` (come prima), bassa in
/// `normal`, molto bassa in `gentle` (migliore sforzo: il driver può ignorarla).
pub(super) fn file_io_priority(speed: IndexSpeed) -> Option<IoPriority> {
    match speed {
        IndexSpeed::Fast => None,
        IndexSpeed::Normal => Some(IoPriority::Low),
        IndexSpeed::Gentle => Some(IoPriority::VeryLow),
    }
}

/// Comandi per il coordinatore (dalla UI e dai lavori).
enum Cmd {
    Open(Arc<Slot>),
    Close(String),
    Active(Option<String>),
    /// Cambio della velocità dell'indicizzazione: vale per i lavori successivi.
    Speed(IndexSpeed),
    Fs(String, Changes),
    /// Fine del caricamento: base del `.spx` (se valido) e scoperta (`None` = saltata: workspace
    /// lasciato da poco, vedi `lifecycle::needs_reconcile`).
    Loaded { slot: Arc<Slot>, base: Option<Arc<FileList>>, now: Option<FileList> },
    /// Fine di costruzione o compattazione (`Ok(None)` = senza cartella degli indici: solo
    /// scoperta).
    Built { slot: Arc<Slot>, result: Result<Option<Arc<FileList>>, String>, now: FileList },
    /// Lavoro annullato senza risultato.
    Aborted(Arc<Slot>),
    /// Fine di una riconciliazione avviata con la base `base`.
    Reconciled { slot: Arc<Slot>, base: Option<Arc<FileList>>, now: FileList },
    /// Fine della verifica dei file nuovi: quelli che fanno parte del progetto.
    Known { slot: Arc<Slot>, files: Vec<String> },
}

/// Registro degli indici, uno per cartella di workspace.
pub struct IndexRegistry {
    waker: Waker,
    /// Cartelle aperte con il numero di workspace che le usano.
    slots: HashMap<String, (Arc<Slot>, u32)>,
    tx: Option<Sender<Cmd>>,
    /// Avvio dei thread delle ricerche.
    pool: Option<Sender<search::Job>>,
    last_roots: Vec<PathBuf>,
    last_active: Option<PathBuf>,
    synced: bool,
    stop: Arc<AtomicBool>,
    /// Indicizzazione in pausa (tutte le cartelle): i lavori aspettano fra un file e l'altro.
    paused: Arc<AtomicBool>,
    /// Ordine della coda dei lavori pesanti, pubblicato dal coordinatore.
    queue: Queue,
    /// Velocità dell'indicizzazione (`index_speed` di `config.toml`).
    speed: IndexSpeed,
}

impl IndexRegistry {
    /// `speed`: velocità scelta in `config.toml` (`index_speed`); vale per le indicizzazioni e
    /// le ricerche avviate da qui in poi.
    pub fn new(waker: Waker, speed: IndexSpeed) -> Self {
        Self::start(waker, None, Policy::default(), speed)
    }

    /// Come [`IndexRegistry::new`] con la cartella degli indici scelta (`None` = nessuna: solo
    /// scoperta e *dumb mode*) e la velocità indicata. Per i test, che non scrivono in
    /// `%LOCALAPPDATA%`.
    #[cfg(test)]
    pub fn with_dir(waker: Waker, dir: Option<PathBuf>) -> Self {
        Self::with_dir_speed(waker, dir, IndexSpeed::Fast)
    }

    #[cfg(test)]
    pub fn with_dir_speed(waker: Waker, dir: Option<PathBuf>, speed: IndexSpeed) -> Self {
        Self::start(waker, Some(dir), Policy::default(), speed)
    }

    /// Come [`IndexRegistry::with_dir`] con lo scarico dalla RAM dopo `secs` secondi.
    #[cfg(test)]
    fn with_unload_after(waker: Waker, dir: Option<PathBuf>, secs: u64) -> Self {
        Self::start(waker, Some(dir), Policy::with_unload_after(secs), IndexSpeed::Fast)
    }

    /// `dir`: `None` = cartella predefinita (`store::index_dir`, risolta nel coordinatore).
    fn start(waker: Waker, dir: Option<Option<PathBuf>>, policy: Policy, speed: IndexSpeed) -> Self {
        let (tx, rx) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let paused = Arc::new(AtomicBool::new(false));
        let paused2 = paused.clone();
        let queue: Queue = Arc::default();
        let queue2 = queue.clone();
        let notifier = Arc::new(Notifier { waker: waker.clone(), last: Mutex::new(None), pending: AtomicBool::new(false) });
        let (stop2, tx2) = (stop.clone(), tx.clone());
        let spawned = std::thread::Builder::new()
            .name("index-coord".into())
            .spawn(move || {
                set_low_priority(true);
                let dir = dir.unwrap_or_else(store::index_dir);
                if let Some(d) = &dir {
                    // Compatibilità del formato: si tolgono solo gli indici di un'altra versione
                    // di `.spx` (dopo un update che cambia il formato), non i dati dell'utente.
                    store::purge_incompatible(d);
                    store::cleanup(d, lifecycle::STALE_DAYS);
                }
                Coordinator::new(dir, tx2, notifier, stop2, paused2, queue2, policy, speed).run(rx);
            })
            .is_ok();
        Self {
            waker,
            slots: HashMap::new(),
            tx: spawned.then_some(tx),
            pool: search::dispatcher(),
            last_roots: Vec::new(),
            last_active: None,
            synced: false,
            stop,
            paused,
            queue,
            speed,
        }
    }

    /// Cambia la velocità dell'indicizzazione: le ricerche partono subito col nuovo profilo, le
    /// indicizzazioni al lavoro successivo.
    pub fn set_speed(&mut self, speed: IndexSpeed) {
        if self.speed == speed {
            return;
        }
        self.speed = speed;
        self.send(Cmd::Speed(speed));
    }

    /// Mette in pausa (`true`) o riprende l'indicizzazione di tutte le cartelle. In pausa le
    /// ricerche restano complete (scansione diretta dove l'indice non è pronto). Non si ricorda
    /// fra un avvio e l'altro.
    pub fn set_paused(&self, on: bool) {
        self.paused.store(on, Ordering::Relaxed);
    }

    pub fn paused(&self) -> bool {
        self.paused.load(Ordering::Relaxed)
    }

    fn send(&self, c: Cmd) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(c);
        }
    }

    /// Workspace aperti (cartelle) e quello attivo. Chiamato spesso dalla UI: se nulla è cambiato
    /// non fa niente; altrimenti apre, chiude e cambia priorità in background.
    pub fn sync(&mut self, roots: &[&Path], active: Option<&Path>) {
        let roots_changed =
            self.last_roots.len() != roots.len() || self.last_roots.iter().zip(roots).any(|(a, b)| a.as_path() != *b);
        let same = self.synced && !roots_changed && self.last_active.as_deref() == active;
        if same || self.stop.load(Ordering::Relaxed) {
            return;
        }
        self.synced = true;
        if roots_changed {
            let mut want: HashMap<String, (PathBuf, u32)> = HashMap::new();
            for r in roots {
                want.entry(key_of(r)).or_insert_with(|| (r.to_path_buf(), 0)).1 += 1;
            }
            // Prima le chiusure: una cartella chiusa e riaperta riparte pulita.
            let keys: Vec<String> = self.slots.keys().cloned().collect();
            for k in keys {
                let target = want.get(&k).map(|w| w.1).unwrap_or(0);
                while let Some(e) = self.slots.get_mut(&k).filter(|e| e.1 > target) {
                    e.1 -= 1;
                    if e.1 == 0 {
                        e.0.cancel.store(true, Ordering::Relaxed);
                        self.slots.remove(&k);
                    }
                    self.send(Cmd::Close(k.clone()));
                }
            }
            for (k, (root, n)) in want {
                let e = self.slots.entry(k.clone()).or_insert_with(|| (Arc::new(Slot::new(k, root)), 0));
                let missing = n.saturating_sub(e.1);
                e.1 = n;
                let slot = e.0.clone();
                for _ in 0..missing {
                    self.send(Cmd::Open(slot.clone()));
                }
            }
            self.last_roots = roots.iter().map(|r| r.to_path_buf()).collect();
        }
        self.send(Cmd::Active(active.map(key_of)));
        self.last_active = active.map(Path::to_path_buf);
    }

    fn slot(&self, root: &Path) -> Option<&Arc<Slot>> {
        self.slots.get(&key_of(root)).map(|s| &s.0)
    }

    /// Fotografia dell'indice della cartella (`None` se nessun workspace la usa).
    pub fn snapshot(&self, root: &Path) -> Option<Arc<Snapshot>> {
        self.slot(root).map(|s| s.get().snap.clone())
    }

    /// Stato per l'indicatore della barra di stato.
    pub fn state(&self, root: &Path) -> IndexState {
        self.slot(root).map(|s| s.get().snap.state.clone()).unwrap_or_default()
    }

    /// Tutti gli indici aperti per la coda delle indicizzazioni: prima quelli in coda nell'ordine
    /// in cui lavoreranno (in corso, in coda, in caricamento), poi gli altri per nome. Costa un
    /// lock breve per cartella, come [`IndexRegistry::state`].
    pub fn overview(&self) -> Vec<IndexRow> {
        let queue = self.queue.lock().unwrap().clone();
        let mut rows: Vec<(usize, IndexRow)> = self
            .slots
            .values()
            .map(|(slot, _)| {
                let pos = queue.iter().position(|(k, _)| *k == slot.key);
                let p = slot.get();
                let row = IndexRow {
                    root: slot.root.clone(),
                    state: p.snap.state.clone(),
                    turn: pos.map(|i| queue[i].1),
                    resumed: slot.resumed.load(Ordering::Relaxed),
                    files: p.snap.files.len() as u32,
                };
                (pos.unwrap_or(usize::MAX), row)
            })
            .collect();
        rows.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| key_of(&a.1.root).cmp(&key_of(&b.1.root))));
        rows.into_iter().map(|(_, r)| r).collect()
    }

    /// File cambiati sul disco nella cartella osservata (quella del workspace attivo).
    pub fn on_fs_changes(&self, root: &Path, changes: &Changes) {
        if changes.paths.is_empty() && !changes.overflow {
            return;
        }
        if let Some(s) = self.slot(root) {
            let copy = Changes { paths: changes.paths.clone(), overflow: changes.overflow };
            self.send(Cmd::Fs(s.key.clone(), copy));
        }
    }

    /// Avvia Cerca nei file (con indice o in scansione diretta).
    pub fn search(&self, req: SearchRequest) -> SearchHandle {
        let slot = self.slot(&req.root).cloned();
        search::start_text(req, slot, self.waker.clone(), self.pool.as_ref(), self.speed)
    }

    /// Avvia la ricerca di definizioni o usage per il `Ctrl+Click`.
    pub fn symbols(&self, req: SymbolRequest) -> SearchHandle {
        let slot = self.slot(&req.root).cloned();
        search::start_symbols(req, slot, self.waker.clone(), self.pool.as_ref(), self.speed)
    }

    /// Avvia la ricerca descrittiva dalla descrizione a parole ai file probabili (#147).
    pub fn describe(&self, req: DescribeRequest) -> DescribeHandle {
        let slot = self.slot(&req.root).cloned();
        describe::start(req, slot, self.waker.clone(), self.pool.as_ref(), self.speed)
    }

    /// Uscita dall'app: annulla tutto senza aspettare i thread.
    pub fn shutdown(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        for (s, _) in self.slots.values() {
            s.cancel.store(true, Ordering::Relaxed);
        }
        self.slots.clear();
        self.tx = None;
        self.pool = None;
    }
}

// ---------------------------------------------------------------------------------------------
// Fatti per le affermazioni verificabili del prompt (I-30)
// ---------------------------------------------------------------------------------------------

/// Percorso relativo normalizzato con `/`, senza `./` iniziale.
fn rel_file(p: &str) -> String {
    let p = p.replace('\\', "/");
    let p = p.strip_prefix("./").unwrap_or(&p);
    p.trim_end_matches('/').to_string()
}

/// Percorsi relativi dei file noti allo snapshot dell'indice, per le affermazioni sull'esistenza.
pub fn workspace_files(snap: &Snapshot) -> Vec<String> {
    // I percorsi dell'elenco sono già relativi, con `/` e in ordine.
    snap.change.apply(&snap.files)
}

/// Posizioni dei risultati di una ricerca di simboli (`SymbolQuery::Definitions` o `Usages`).
pub fn locations(found: &[Found]) -> Vec<Location> {
    let mut out: Vec<Location> = found
        .iter()
        .map(|f| Location {
            file: match &f.hit.origin {
                Origin::Disk(rel) => rel_file(rel),
                Origin::Unsaved(path) => rel_file(&path.to_string_lossy()),
            },
            line: f.hit.line,
            col: f.hit.start,
        })
        .collect();
    out.sort();
    out.dedup();
    out
}

/// Definizioni di tutti i simboli di un testo, per delimitare il corpo del chiamante nelle
/// affermazioni sulle relazioni.
pub fn definitions_of_text(file: &str, text: &str) -> Vec<Location> {
    let lang = Lang::from_path(Path::new(file));
    let mut out: Vec<Location> = index_symbols::extract(lang, text)
        .into_iter()
        .filter(|t| t.ctx & CTX_DEF != 0 && t.kind.is_some())
        .map(|t| Location { file: rel_file(file), line: t.line, col: t.col })
        .collect();
    out.sort();
    out.dedup();
    out
}

/// Definizioni di tutti i simboli di un file del workspace, lette dal disco.
pub fn file_definitions(root: &Path, rel: &str) -> Option<Vec<Location>> {
    let bytes = std::fs::read(root.join(rel)).ok()?;
    if bytes.len() as u64 > MAX_FILE_BYTES {
        return None;
    }
    let text = String::from_utf8_lossy(&bytes);
    Some(definitions_of_text(rel, &text))
}

/// Righe di un file del workspace (prima dei test e totali), per le affermazioni sulla quantità.
pub fn file_lines(root: &Path, rel: &str) -> Option<FileLines> {
    let bytes = std::fs::read(root.join(rel)).ok()?;
    if bytes.len() as u64 > MAX_FILE_BYTES {
        return None;
    }
    let text = String::from_utf8_lossy(&bytes);
    Some(FileLines::of_text(&text))
}

impl Drop for IndexRegistry {
    fn drop(&mut self) {
        self.shutdown();
    }
}

// ---------------------------------------------------------------------------------------------
// Coordinatore (thread `index-coord`)
// ---------------------------------------------------------------------------------------------

/// File sporchi ricalcolati a ogni giro.
const REFRESH_PER_TICK: usize = 32;
/// File nuovi verificati uno per uno: con di più conviene rifare la scoperta.
const MAX_CHECKED: usize = 256;
/// Percorsi cambiati ricordati durante una lettura dell'elenco: con di più si rilegge alla fine.
const MAX_RECENT: usize = 2048;

/// Stato del coordinatore per una cartella.
struct Entry {
    slot: Arc<Slot>,
    overlay: DirtyOverlay,
    /// `FileTable` del `.spx` in uso.
    base: Option<Arc<FileList>>,
    /// Scoperta fatta dal caricamento, da usare per la costruzione (lo stesso `Arc` pubblicato).
    discovered: Option<Arc<FileList>>,
    /// Costruzione o compattazione in corso.
    working: bool,
    /// Cambiamenti arrivati durante un lavoro: a fine lavoro si riconcilia.
    reconcile_after: bool,
    /// Riconciliazione in corso.
    reconciling: bool,
    /// Ultima volta in cui l'elenco era allineato al disco: fine di una scoperta o di una
    /// riconciliazione, o uscita dal workspace attivo (finché è attivo lo segue il monitor dei
    /// file). Decide se al ritorno si riconcilia (`lifecycle::needs_reconcile`).
    synced: Option<Instant>,
    /// Allo scarico dalla RAM l'overlay era vuoto: la ricarica può saltare la riconciliazione.
    unloaded_clean: bool,
    /// Caricamento in corso.
    loading: bool,
    /// File creati e cancellati rispetto all'elenco pubblicato.
    list: ListTracker,
    /// Percorsi cambiati mentre un lavoro rilegge l'elenco: può averli mancati.
    recent: BTreeSet<String>,
    /// Durante il caricamento o la riconciliazione è comparsa una cartella o si sono perse
    /// notifiche: alla fine si riconcilia di nuovo.
    rescan: bool,
}

impl Entry {
    fn new(slot: Arc<Slot>) -> Entry {
        Entry {
            slot,
            overlay: DirtyOverlay::default(),
            base: None,
            discovered: None,
            working: false,
            reconcile_after: false,
            reconciling: false,
            synced: None,
            unloaded_clean: false,
            loading: false,
            list: ListTracker::default(),
            recent: BTreeSet::new(),
            rescan: false,
        }
    }

    /// Un lavoro sta rileggendo l'elenco dal disco, o costruirà l'indice da una scoperta già
    /// fatta: i cambiamenti di adesso può non averli visti.
    fn scanning(&self) -> bool {
        self.loading || self.working || self.reconciling || self.discovered.is_some()
    }

    /// Cambiamenti segnalati dal monitor: aggiorna le differenze dall'elenco pubblicato.
    fn note_changes(&mut self, seen: &[(String, OnDisk)]) {
        let published = self.slot.get();
        // Con l'elenco assente o parziale non c'è niente da cui differire: decide la scoperta.
        if published.complete {
            for (rel, disk) in seen {
                self.list.note(&published.snap.files, rel, *disk);
            }
        }
        if self.scanning() {
            self.recent.extend(seen.iter().map(|(rel, _)| rel.clone()));
            if self.recent.len() > MAX_RECENT {
                self.recent.clear();
                self.rescan = true;
            }
        }
        self.rescan |= (self.loading || self.reconciling) && self.overlay.needs_full_reconcile;
    }

    /// Un lavoro ha riletto l'elenco (`files`), o è finito senza (`None`): valgono solo i
    /// cambiamenti arrivati durante la lettura. Da chiamare prima di pubblicare `files`, con il
    /// lavoro già segnato come finito. Restituisce i cambiamenti da pubblicare con l'elenco.
    fn relist(&mut self, files: Option<&FileList>) -> Arc<ListChange> {
        if let Some(files) = files {
            let recent: Vec<(String, OnDisk)> =
                self.recent.iter().map(|rel| (rel.clone(), overlay::on_disk(&self.slot.root.join(rel)))).collect();
            self.list.relist(files, &recent);
        }
        if !self.scanning() {
            self.recent.clear();
        }
        self.list.change().clone()
    }

    /// L'elenco va riletto dal disco tornando sul workspace?
    fn needs_reconcile(&self) -> bool {
        let clean = self.overlay.is_clean() && (self.base.is_some() || self.unloaded_clean);
        lifecycle::needs_reconcile(self.synced.map(|t| t.elapsed().as_secs()), clean)
    }

    /// Lavoro del coordinatore in corso o in vista: l'indice non si scarica.
    fn busy(&self) -> bool {
        self.working || self.reconciling || self.reconcile_after || !self.overlay.is_clean()
    }
}

/// Elenco da pubblicare per `now`: la base stessa se coincide (il caso normale), così in RAM
/// ne resta una copia sola.
fn shared(base: Option<&Arc<FileList>>, now: FileList) -> Arc<FileList> {
    match base {
        Some(b) if **b == now => b.clone(),
        _ => Arc::new(now),
    }
}

struct Coordinator {
    dir: Option<PathBuf>,
    tx: Sender<Cmd>,
    notifier: Arc<Notifier>,
    stop: Arc<AtomicBool>,
    paused: Arc<AtomicBool>,
    policy: Policy,
    entries: HashMap<String, Entry>,
    started: Instant,
    /// Ordine della coda pubblicato per la UI.
    queue: Queue,
    /// Cartella del workspace attivo (chiave).
    active: Option<String>,
    /// Velocità dell'indicizzazione per i prossimi lavori (`Cmd::Speed` la aggiorna).
    speed: IndexSpeed,
}

fn unix_now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

impl Coordinator {
    #[allow(clippy::too_many_arguments)]
    fn new(
        dir: Option<PathBuf>,
        tx: Sender<Cmd>,
        notifier: Arc<Notifier>,
        stop: Arc<AtomicBool>,
        paused: Arc<AtomicBool>,
        queue: Queue,
        policy: Policy,
        speed: IndexSpeed,
    ) -> Self {
        Self { dir, tx, notifier, stop, paused, policy, entries: HashMap::new(), started: Instant::now(), queue, active: None, speed }
    }

    fn run(mut self, rx: Receiver<Cmd>) {
        let tick = Duration::from_secs(1);
        let mut next_tick = Instant::now() + tick;
        loop {
            if self.stop.load(Ordering::Relaxed) {
                for e in self.entries.values() {
                    e.slot.cancel.store(true, Ordering::Relaxed);
                }
                return;
            }
            let wait = if self.notifier.pending.load(Ordering::Relaxed) {
                Notifier::GAP / 2
            } else {
                next_tick.saturating_duration_since(Instant::now())
            };
            match rx.recv_timeout(wait.min(tick)) {
                Ok(cmd) => self.handle(cmd),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
            if Instant::now() >= next_tick {
                next_tick = Instant::now() + tick;
                self.tick();
            }
            self.notifier.flush();
        }
    }

    fn feed(&mut self, input: Input) {
        for a in self.policy.feed(input) {
            self.act(a);
        }
        // Coda per la UI: si sostituisce (e si avvisa) solo se è cambiata.
        let order = self.policy.order();
        let mut q = self.queue.lock().unwrap();
        if **q != order {
            *q = Arc::new(order);
            drop(q);
            self.notifier.poke();
        }
    }

    /// Voce corrente della cartella, se è ancora quella di `slot` (un lavoro di una cartella
    /// chiusa e riaperta non tocca la nuova).
    fn entry_of(&mut self, slot: &Arc<Slot>) -> Option<&mut Entry> {
        self.entries.get_mut(&slot.key).filter(|e| Arc::ptr_eq(&e.slot, slot))
    }

    fn spx_of(&self, root: &Path) -> Option<PathBuf> {
        self.dir.as_deref().map(|d| store::spx_path(d, root))
    }

    fn handle(&mut self, cmd: Cmd) {
        match cmd {
            Cmd::Open(slot) => {
                let key = slot.key.clone();
                if self.entries.get(&key).is_none_or(|e| !Arc::ptr_eq(&e.slot, &slot)) {
                    self.entries.insert(key.clone(), Entry::new(slot));
                }
                self.feed(Input::Open(key));
            }
            Cmd::Close(key) => self.feed(Input::Close(key)),
            Cmd::Speed(speed) => self.speed = speed,
            Cmd::Active(key) => {
                // Il workspace lasciato era seguito dal monitor dei file: allineato fin qui.
                if let Some(old) = self.active.take().filter(|o| key.as_ref() != Some(o))
                    && let Some(e) = self.entries.get_mut(&old)
                    && e.base.is_some()
                    && !e.overlay.needs_full_reconcile
                {
                    e.synced = Some(Instant::now());
                }
                // Ritorno su un workspace in RAM: riconciliazione (era senza monitor), se non
                // lasciato da poco. Se era scaricato decide la ricarica (`Action::Load`).
                if let Some(k) = &key {
                    self.maybe_reconcile(k);
                }
                self.active = key.clone();
                self.feed(Input::Active(key));
            }
            Cmd::Fs(key, changes) => {
                let Some(e) = self.entries.get_mut(&key) else { return };
                let base = e.base.clone().unwrap_or_default();
                let seen = e.overlay.on_changes(&e.slot.root, &base, &changes);
                e.note_changes(&seen);
                if e.working || e.base.is_none() {
                    e.reconcile_after = true;
                }
                self.publish_dirty(&key);
                self.check_new_files(&key);
            }
            Cmd::Known { slot, files } => {
                let Some(e) = self.entry_of(&slot) else { return };
                let list = slot.get().snap.files.clone();
                if e.list.answer(&list, &files) {
                    self.publish_dirty(&slot.key);
                }
                // File arrivati durante la verifica.
                self.check_new_files(&slot.key);
            }
            Cmd::Loaded { slot, base, now } => self.on_loaded(slot, base, now),
            Cmd::Built { slot, result, now } => self.on_built(slot, result, now),
            Cmd::Aborted(slot) => {
                if let Some(e) = self.entry_of(&slot) {
                    e.working = false;
                    e.relist(None);
                    self.feed(Input::JobDone(slot.key.clone()));
                }
            }
            Cmd::Reconciled { slot, base, now } => {
                let Some(e) = self.entry_of(&slot) else { return };
                e.reconciling = false;
                let same_base = match (&e.base, &base) {
                    (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                    (None, None) => true,
                    _ => false,
                };
                let rescan = std::mem::take(&mut e.rescan);
                if !same_base || e.working {
                    e.relist(None);
                    return;
                }
                e.overlay.needs_full_reconcile = rescan;
                match e.base.clone() {
                    Some(b) => e.overlay.reconcile(&b, &now),
                    None => e.overlay.clear(),
                }
                e.synced = Some(Instant::now());
                let files = shared(e.base.as_ref(), now);
                let change = e.relist(Some(&files));
                slot.update(|p, s| {
                    s.files = files.clone();
                    s.change = change.clone();
                    p.complete = true;
                });
                self.publish_dirty(&slot.key);
                self.check_new_files(&slot.key);
            }
        }
    }

    /// Verifica in un thread se i file nuovi fanno parte del progetto (`.gitignore`): la risposta
    /// torna con `Cmd::Known`. Se sono troppi si chiede una riconciliazione.
    fn check_new_files(&mut self, key: &str) {
        let Some(e) = self.entries.get_mut(key) else { return };
        if e.list.waiting() > MAX_CHECKED {
            e.list.drop_waiting();
            e.overlay.needs_full_reconcile = true;
            e.rescan |= e.reconciling;
            return;
        }
        let Some(paths) = e.list.request() else { return };
        let (slot, tx) = (e.slot.clone(), self.tx.clone());
        spawn_job(move || {
            let files = discover::known(&slot.root, &paths);
            let _ = tx.send(Cmd::Known { slot, files });
        });
    }

    fn on_loaded(&mut self, slot: Arc<Slot>, base: Option<Arc<FileList>>, now: Option<FileList>) {
        let no_dir = self.dir.is_none();
        let Some(e) = self.entry_of(&slot) else { return };
        e.unloaded_clean = false;
        e.loading = false;
        let ok = match base {
            Some(b) => {
                // Cambiamenti arrivati durante il caricamento: la scoperta (se c'è) può averli
                // mancati e l'overlay riparte pulito, quindi si riconcilia.
                let missed = std::mem::take(&mut e.rescan) || !e.recent.is_empty();
                e.reconcile_after = false;
                // Senza scoperta (ricarica di un workspace lasciato da poco, overlay vuoto allo
                // scarico) l'elenco pubblicato da `job_load` è già la base.
                if let Some(now) = now {
                    e.overlay.clear();
                    e.overlay.reconcile(&b, &now);
                    e.synced = Some(Instant::now());
                    let files = shared(Some(&b), now);
                    let change = e.relist(Some(&files));
                    slot.update(|p, s| {
                        s.files = files.clone();
                        s.change = change.clone();
                        p.complete = true;
                    });
                } else {
                    let change = e.relist(Some(&b));
                    slot.update(|_, s| s.change = change.clone());
                }
                e.base = Some(b);
                if missed {
                    self.spawn_reconcile(&slot.key);
                }
                self.publish_dirty(&slot.key);
                true
            }
            None => {
                let files = Arc::new(now.unwrap_or_default());
                let n = files.len() as u32;
                // Senza cartella degli indici nessuna costruzione userà la scoperta.
                e.discovered = (!no_dir).then(|| files.clone());
                e.rescan = false;
                let change = e.relist(Some(&files));
                slot.update(|p, s| {
                    s.files = files.clone();
                    s.change = change.clone();
                    s.state = if no_dir { IndexState::Absent } else { IndexState::Building { done: 0, total: n } };
                    p.complete = true;
                });
                e.overlay.clear();
                e.reconcile_after = false;
                e.synced = Some(Instant::now());
                self.notifier.poke();
                // Senza cartella degli indici non c'è niente da costruire.
                no_dir
            }
        };
        self.check_new_files(&slot.key);
        self.feed(Input::Loaded { root: slot.key.clone(), ok });
    }

    fn on_built(&mut self, slot: Arc<Slot>, result: Result<Option<Arc<FileList>>, String>, now: FileList) {
        let spx = self.spx_of(&slot.root);
        let Some(e) = self.entry_of(&slot) else { return };
        e.working = false;
        match result {
            Ok(base) => {
                // La costruzione parte dall'elenco appena scoperto: base e `now` coincidono.
                let files = shared(base.as_ref(), now);
                e.overlay.clear();
                e.base = base.clone();
                e.synced = Some(Instant::now());
                let spx = base.as_ref().and(spx);
                let change = e.relist(Some(&files));
                slot.update(|p, s| {
                    s.files = files.clone();
                    s.change = change.clone();
                    p.base = base.clone();
                    p.spx = spx.clone();
                    p.complete = true;
                });
                if std::mem::take(&mut e.reconcile_after) {
                    self.spawn_reconcile(&slot.key);
                }
                self.publish_dirty(&slot.key);
            }
            Err(msg) => {
                e.reconcile_after = false;
                let files = Arc::new(now);
                let change = e.relist((!files.is_empty()).then_some(&*files));
                slot.update(|p, s| {
                    if !files.is_empty() {
                        s.files = files.clone();
                        s.change = change.clone();
                        p.complete = true;
                    }
                    s.state = IndexState::Error(msg.clone());
                });
                self.notifier.poke();
            }
        }
        self.check_new_files(&slot.key);
        self.feed(Input::JobDone(slot.key.clone()));
    }

    /// Pubblica la vista dell'overlay e, se c'è una base, lo stato `Ready`/`Updating`.
    fn publish_dirty(&mut self, key: &str) {
        let Some(e) = self.entries.get(key) else { return };
        let view = Arc::new(DirtyView::of(&e.overlay));
        let base = e.base.clone();
        let spx = if base.is_some() { self.spx_of(&e.slot.root) } else { None };
        let pending = e.overlay.pending.len() as u32;
        let working = e.working;
        let change = e.list.change().clone();
        e.slot.update(|p, s| {
            p.dirty = view.clone();
            s.change = change.clone();
            if base.is_some() {
                p.base = base.clone();
                p.spx = spx.clone();
                // Durante una compattazione resta l'avanzamento già pubblicato.
                if !working || !s.state.busy() {
                    s.state = if pending > 0 { IndexState::Updating { pending } } else { IndexState::Ready };
                }
            }
        });
        self.notifier.poke();
    }

    /// Ritorno su un workspace in RAM: riconcilia se l'elenco non è allineato da un po'.
    fn maybe_reconcile(&mut self, key: &str) {
        let Some(e) = self.entries.get(key) else { return };
        if e.working || e.reconciling || e.base.is_none() || !e.needs_reconcile() {
            return;
        }
        self.spawn_reconcile(key);
    }

    fn spawn_reconcile(&mut self, key: &str) {
        let Some(e) = self.entries.get_mut(key) else { return };
        e.reconciling = true;
        let slot = e.slot.clone();
        let base = e.base.clone();
        let tx = self.tx.clone();
        spawn_job(move || {
            let now = FileList::from(discover::discover(&slot.root, &slot.cancel, &mut |_| {}));
            if !slot.cancelled() {
                let _ = tx.send(Cmd::Reconciled { slot, base, now });
            }
        });
    }

    fn tick(&mut self) {
        // Prima del giro della politica: un indice con un lavoro del coordinatore non si scarica.
        let busy: Vec<String> = self.entries.iter().filter(|(_, e)| e.busy()).map(|(k, _)| k.clone()).collect();
        for k in busy {
            self.feed(Input::Busy(k));
        }
        let secs = self.started.elapsed().as_secs();
        self.feed(Input::Tick(secs));
        let now = unix_now();
        let has_dir = self.dir.is_some();
        let keys: Vec<String> = self.entries.keys().cloned().collect();
        for k in keys {
            let Some(e) = self.entries.get_mut(&k) else { continue };
            if e.working || (e.base.is_none() && has_dir) {
                continue;
            }
            if e.overlay.needs_full_reconcile {
                if !e.reconciling {
                    self.spawn_reconcile(&k);
                }
                continue;
            }
            let changed =
                e.base.is_some() && !e.overlay.pending.is_empty() && e.overlay.refresh(&e.slot.root, REFRESH_PER_TICK) > 0;
            let wants = e.overlay.wants_compaction(now.saturating_sub(e.overlay.last_change_secs));
            if changed {
                self.publish_dirty(&k);
            }
            if wants {
                self.feed(Input::WantsCompact(k));
            }
        }
    }

    fn act(&mut self, a: Action) {
        match a {
            Action::Load(k) => {
                let Some(e) = self.entries.get_mut(&k) else { return };
                e.loading = true;
                // Alla ricarica di un indice scaricato la scoperta si salta se il workspace è
                // stato lasciato da poco e allineato.
                let rescan = e.needs_reconcile();
                let slot = e.slot.clone();
                slot.update(|_, s| s.loading = true);
                self.notifier.poke();
                let spx = self.spx_of(&slot.root);
                let (tx, notifier) = (self.tx.clone(), self.notifier.clone());
                spawn_job(move || job_load(slot, spx, rescan, tx, notifier));
            }
            Action::Build(ref k) | Action::Compact(ref k) => {
                let compact = matches!(a, Action::Compact(_));
                let Some(slot) = self.entries.get(k).map(|e| e.slot.clone()) else { return };
                let spx = self.spx_of(&slot.root);
                let (tx, notifier, paused) = (self.tx.clone(), self.notifier.clone(), self.paused.clone());
                let speed = self.speed;
                let Some(e) = self.entries.get_mut(k) else { return };
                e.working = true;
                // La costruzione usa la scoperta già fatta: ciò che è cambiato dopo si riconcilia.
                e.reconcile_after = !compact && !e.recent.is_empty();
                match e.base.clone() {
                    Some(base) if compact => {
                        let changed: Vec<(String, Option<FileFacts>)> =
                            e.overlay.facts.iter().map(|(p, f)| (p.clone(), f.clone())).collect();
                        let pending: Vec<String> = e.overlay.pending.iter().cloned().collect();
                        spawn_job(move || job_compact(slot, spx, base, changed, pending, tx, notifier, &paused, speed));
                    }
                    _ => {
                        let files = e.discovered.take();
                        spawn_job(move || job_build(slot, spx, files, tx, notifier, &paused, speed));
                    }
                }
            }
            Action::Unload(k) => {
                let Some(e) = self.entries.get_mut(&k) else { return };
                e.unloaded_clean = e.base.is_some() && e.overlay.is_clean();
                e.base = None;
                e.discovered = None;
                e.overlay.clear();
                e.list.clear();
                e.recent.clear();
                let change = e.list.change().clone();
                e.slot.update(|p, s| {
                    *p = Published::default();
                    s.files = Arc::default();
                    s.change = change.clone();
                    s.state = IndexState::Absent;
                    s.loading = false;
                });
                self.notifier.poke();
            }
            Action::Release(k) => {
                if let Some(e) = self.entries.remove(&k) {
                    e.slot.cancel.store(true, Ordering::Relaxed);
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Lavori (thread `index-job`, priorità bassa)
// ---------------------------------------------------------------------------------------------

fn spawn_job(f: impl FnOnce() + Send + 'static) {
    let _ = std::thread::Builder::new().name("index-job".into()).spawn(move || {
        set_low_priority(true);
        f();
    });
}

/// Elenco compatto ordinato per percorso dei file scoperti finora.
fn sorted_list(acc: &[FileEntry]) -> FileList {
    let mut refs: Vec<&FileEntry> = acc.iter().collect();
    refs.sort_by(|a, b| a.path.as_bytes().cmp(b.path.as_bytes()));
    let mut l = FileList::with_capacity(refs.len(), refs.iter().map(|f| f.path.len()).sum());
    for f in refs {
        l.push(&f.path, f.mtime, f.size, f.lang);
    }
    l
}

/// Scoperta che pubblica l'elenco parziale (stato `Discovering`). Il conteggio si aggiorna a ogni
/// lotto; l'elenco (copiato e ordinato per intero) solo quando raddoppia (2 000, 4 000, 8 000…
/// file): a ogni lotto, su 100 000 file, sarebbero 50 copie ordinate (costo quadratico).
fn discover_live(slot: &Slot, notifier: &Notifier) -> Vec<FileEntry> {
    let mut acc: Vec<FileEntry> = Vec::new();
    let mut next = 0usize;
    discover::discover(&slot.root, &slot.cancel, &mut |batch| {
        acc.extend_from_slice(batch);
        let n = acc.len() as u32;
        let part = (acc.len() >= next).then(|| {
            next = acc.len() * 2;
            Arc::new(sorted_list(&acc))
        });
        slot.update(|p, s| {
            if let Some(part) = &part {
                s.files = part.clone();
            }
            s.state = IndexState::Discovering { found: n };
            p.complete = false;
        });
        notifier.poke();
    })
}

/// Carica la `FileTable` del `.spx` e la pubblica subito; poi, se `rescan`, rilegge l'elenco dal
/// disco per riconciliare. Senza indice valido la scoperta si fa sempre (serve a costruirlo).
fn job_load(slot: Arc<Slot>, spx: Option<PathBuf>, rescan: bool, tx: Sender<Cmd>, notifier: Arc<Notifier>) {
    let base = spx.as_deref().and_then(|p| store::open(p, &slot.root).ok()).map(|r| Arc::new(r.into_files()));
    let now = match &base {
        Some(b) => {
            // Indice valido: si usa subito, la scoperta serve solo a riconciliare.
            let b = b.clone();
            slot.update(|p, s| {
                s.files = b.clone();
                s.state = IndexState::Ready;
                s.loading = false;
                p.base = Some(b.clone());
                p.spx = spx.clone();
                p.complete = true;
            });
            notifier.poke();
            rescan.then(|| FileList::from(discover::discover(&slot.root, &slot.cancel, &mut |_| {})))
        }
        None => {
            slot.update(|_, s| {
                s.state = IndexState::Discovering { found: 0 };
                s.loading = false;
            });
            notifier.poke();
            Some(FileList::from(discover_live(&slot, &notifier)))
        }
    };
    if !slot.cancelled() {
        let _ = tx.send(Cmd::Loaded { slot, base, now });
    }
}

/// Scrive `data` nel `.spx` (atomicamente).
fn write_spx(path: &Path, data: &spx::SpxData) -> Result<(), String> {
    store::write_atomic(path, &mut |w| spx::write(data, &mut &mut *w)).map_err(|e| e.to_string())
}

fn job_build(
    slot: Arc<Slot>,
    spx: Option<PathBuf>,
    files: Option<Arc<FileList>>,
    tx: Sender<Cmd>,
    notifier: Arc<Notifier>,
    paused: &AtomicBool,
    speed: IndexSpeed,
) {
    slot.resumed.store(false, Ordering::Relaxed);
    let files = match files {
        Some(f) => f.to_vec(),
        None => discover_live(&slot, &notifier),
    };
    if slot.cancelled() {
        let _ = tx.send(Cmd::Aborted(slot));
        return;
    }
    let now = FileList::from(files.as_slice());
    let Some(spx) = spx else {
        let _ = tx.send(Cmd::Built { slot, result: Ok(None), now });
        return;
    };
    let total = files.len() as u32;
    slot.update(|p, s| {
        s.state = IndexState::Building { done: 0, total };
        p.complete = true;
    });
    notifier.poke();
    let progress = |done: u32, total: u32| {
        slot.update(|_, s| s.state = IndexState::Building { done, total });
        notifier.poke();
    };
    // Checkpoint della costruzione: se l'app si chiude a metà, alla riapertura si riprende da lì.
    let part = store::part_path(&spx);
    let built =
        builder::build_resumable(&slot.root, files, &slot.cancel, paused, &progress, Some(&part), Some(&slot.resumed), speed)
            .filter(|_| !slot.cancelled());
    let Some(data) = built else {
        let _ = tx.send(Cmd::Aborted(slot));
        return;
    };
    let result = write_spx(&spx, &data).map(|_| Some(Arc::new(FileList::from(data.files))));
    if result.is_ok() {
        let _ = std::fs::remove_file(&part);
    }
    let _ = tx.send(Cmd::Built { slot, result, now });
}

#[allow(clippy::too_many_arguments)]
fn job_compact(
    slot: Arc<Slot>,
    spx: Option<PathBuf>,
    base: Arc<FileList>,
    mut changed: Vec<(String, Option<FileFacts>)>,
    pending: Vec<String>,
    tx: Sender<Cmd>,
    notifier: Arc<Notifier>,
    paused: &AtomicBool,
    speed: IndexSpeed,
) {
    let found = discover::discover(&slot.root, &slot.cancel, &mut |_| {});
    if slot.cancelled() {
        let _ = tx.send(Cmd::Aborted(slot));
        return;
    }
    let now = FileList::from(found.as_slice());
    let Some(spx) = spx else {
        let _ = tx.send(Cmd::Built { slot, result: Ok(None), now });
        return;
    };
    // I file non ancora ricalcolati si leggono qui, non nel coordinatore.
    let mut tmp = DirtyOverlay { pending: pending.into_iter().collect(), ..DirtyOverlay::default() };
    tmp.refresh(&slot.root, usize::MAX);
    changed.extend(tmp.facts);
    // Base diversa da quella attesa (riscritta nel frattempo) o illeggibile: si ricostruisce.
    let data = match store::open(&spx, &slot.root).and_then(|mut r| r.read_all()) {
        Ok(d) if base.same_as(&d.files) => Some(builder::merge(d, found, changed)),
        _ => builder::build(&slot.root, found, &slot.cancel, paused, &|_, _| {}, speed),
    };
    let Some(data) = data.filter(|_| !slot.cancelled()) else {
        let _ = tx.send(Cmd::Aborted(slot));
        return;
    };
    notifier.poke();
    let result = write_spx(&spx, &data).map(|_| Some(Arc::new(FileList::from(data.files))));
    let _ = tx.send(Cmd::Built { slot, result, now });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::boundary::platform::os::private_bytes;

    fn temp_dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("spritzer-idx-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn put(root: &Path, rel: &str, body: &str) {
        let p = root.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, body).unwrap();
    }

    fn corpus(tag: &str) -> PathBuf {
        let d = temp_dir(tag);
        put(&d, "src/main.rs", "fn foo() {}\nfn main() { foo(); }\n");
        put(&d, "src/util.rs", "pub struct Foo;\n");
        put(&d, "docs/note.md", "foo nel testo\n");
        d
    }

    /// Aspetta che la cartella sia pronta, senza lavori né caricamenti in corso.
    /// Fatti per le affermazioni verificabili del prompt: definizioni nel testo, righe del file e
    /// conversione dei risultati di ricerca in posizioni.
    #[test]
    fn fatti_per_affermazioni() {
        let d = temp_dir("claims");
        put(&d, "src/usage.rs", "fn a() {}\nfn b() {}\n#[cfg(test)]\nmod tests {}\n");
        let text = std::fs::read_to_string(d.join("src/usage.rs")).unwrap();
        let defs = definitions_of_text("src/usage.rs", &text);
        assert_eq!(defs.iter().map(|l| l.line).collect::<Vec<_>>(), vec![0, 1, 3]);
        assert_eq!(file_definitions(&d, "src/usage.rs").unwrap(), defs);
        let lines = file_lines(&d, "src/usage.rs").unwrap();
        assert_eq!((lines.before_tests, lines.total), (2, 4));
        let snap = Snapshot {
            files: Arc::new(FileList::from(vec![FileEntry { path: "src/usage.rs".into(), mtime: 0, size: 1, lang: Lang::Rust }])),
            ..Snapshot::default()
        };
        assert_eq!(workspace_files(&snap), ["src/usage.rs"]);
        let f = Found {
            hit: Hit {
                origin: Origin::Disk("src\\usage.rs".into()),
                line: 0,
                start: 3,
                end: 4,
                line_text: "fn a() {}".into(),
                line_offset: 0,
                block_end: None,
            },
            def: Some(SymbolKind::Fn),
            cfg_test_line: None,
        };
        assert_eq!(locations(&[f]), vec![Location { file: "src/usage.rs".into(), line: 0, col: 3 }]);
        let _ = std::fs::remove_dir_all(&d);
    }

    fn wait_settled(reg: &IndexRegistry, root: &Path) -> Arc<Published> {
        let t = Instant::now();
        loop {
            let row = reg.overview().into_iter().find(|r| r.root == root);
            let p = reg.slot(root).unwrap().get();
            if row.is_some_and(|r| r.state == IndexState::Ready && r.turn.is_none()) && !p.snap.loading && p.complete {
                return p;
            }
            assert!(t.elapsed() < Duration::from_secs(60), "mai pronto: {:?}", reg.overview());
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// Aspetta lo scarico dalla RAM.
    fn wait_unloaded(reg: &IndexRegistry, root: &Path) {
        let t = Instant::now();
        loop {
            let p = reg.slot(root).unwrap().get();
            if p.base.is_none() && p.snap.files.is_empty() && p.snap.state == IndexState::Absent {
                return;
            }
            assert!(t.elapsed() < Duration::from_secs(30), "mai scaricato: {:?}", p.snap.state);
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn hits(reg: &IndexRegistry, root: &Path, q: &str) -> Vec<String> {
        let req = SearchRequest { root: root.to_path_buf(), query: q.into(), opts: SearchOpts::default(), filter: String::new(), unsaved: Vec::new(), max_hits: 100 };
        let h = reg.search(req);
        let t = Instant::now();
        let mut out = Vec::new();
        loop {
            let b = h.take();
            out.extend(b.found.into_iter().map(|f| match f.hit.origin {
                crate::entity::index::Origin::Disk(p) => p,
                crate::entity::index::Origin::Unsaved(p) => p.display().to_string(),
            }));
            if b.done {
                assert!(!b.dumb, "con l'indice pronto la ricerca usa l'indice");
                out.sort();
                return out;
            }
            assert!(t.elapsed() < Duration::from_secs(30), "ricerca senza fine");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn velocita_gentile_costruisce_e_cerca() {
        let d = corpus("gentle");
        let idx = temp_dir("gentle-spx");
        let mut reg = IndexRegistry::with_dir_speed(Waker::default(), Some(idx.clone()), IndexSpeed::Gentle);
        reg.sync(&[d.as_path()], Some(d.as_path()));
        let p = wait_settled(&reg, &d);
        assert_eq!(p.snap.files.len(), 3);
        assert_eq!(hits(&reg, &d, "foo"), ["docs/note.md", "src/main.rs", "src/main.rs", "src/util.rs"]);
        // Il cambio di velocità si applica subito alle ricerche e vale per i lavori successivi.
        reg.set_speed(IndexSpeed::Fast);
        assert_eq!(reg.speed, IndexSpeed::Fast);
        assert_eq!(hits(&reg, &d, "foo"), ["docs/note.md", "src/main.rs", "src/main.rs", "src/util.rs"]);
        reg.shutdown();
        let _ = std::fs::remove_dir_all(&d);
        let _ = std::fs::remove_dir_all(&idx);
    }

    #[test]
    fn una_copia_sola_dell_elenco() {
        let d = corpus("shared");
        let idx = temp_dir("shared-spx");
        let mut reg = IndexRegistry::with_dir(Waker::default(), Some(idx.clone()));
        reg.sync(&[d.as_path()], Some(d.as_path()));
        // Prima apertura: costruzione, base e scoperta coincidono.
        let p = wait_settled(&reg, &d);
        assert_eq!(p.snap.files.len(), 3);
        assert!(Arc::ptr_eq(p.base.as_ref().unwrap(), &p.snap.files), "dopo la costruzione");
        drop(p);
        reg.shutdown();
        // Seconda apertura: caricamento dal `.spx` e riconciliazione senza differenze.
        let mut reg = IndexRegistry::with_dir(Waker::default(), Some(idx.clone()));
        reg.sync(&[d.as_path()], Some(d.as_path()));
        let p = wait_settled(&reg, &d);
        assert!(Arc::ptr_eq(p.base.as_ref().unwrap(), &p.snap.files), "dopo il caricamento");
        reg.shutdown();
        let _ = std::fs::remove_dir_all(&d);
        let _ = std::fs::remove_dir_all(&idx);
    }

    /// Aspetta che l'elenco dei file della cartella sia `want` (anche prima e dopo una
    /// compattazione), per pochi secondi: molto meno della riconciliazione periodica.
    fn wait_files(reg: &IndexRegistry, root: &Path, want: &[&str]) {
        let t = Instant::now();
        loop {
            let files = workspace_files(&reg.snapshot(root).unwrap());
            if files == want {
                return;
            }
            assert!(t.elapsed() < Duration::from_secs(20), "elenco {files:?} invece di {want:?}");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn changed(reg: &IndexRegistry, root: &Path, rels: &[&str]) {
        reg.on_fs_changes(root, &Changes { paths: rels.iter().map(|r| root.join(r)).collect(), overflow: false });
    }

    #[test]
    fn elenco_segue_i_cambiamenti_senza_riscoprire() {
        let d = corpus("list");
        // Con git i file ignorati restano fuori; senza git disponibile il resto vale lo stesso.
        let git = std::process::Command::new("git").arg("-C").arg(&d).args(["init", "-q"]).output().is_ok_and(|o| o.status.success());
        put(&d, ".gitignore", "*.log\n");
        let idx = temp_dir("list-spx");
        let mut reg = IndexRegistry::with_dir(Waker::default(), Some(idx.clone()));
        reg.sync(&[d.as_path()], Some(d.as_path()));
        let p = wait_settled(&reg, &d);
        let mark = reg.snapshot(&d).unwrap().files_mark();
        assert!(mark == reg.snapshot(&d).unwrap().files_mark());

        // Creato (e ignorato).
        put(&d, "src/nuovo.rs", "fn nuovo() {}\n");
        let mut want = vec![".gitignore", "docs/note.md", "src/main.rs", "src/nuovo.rs", "src/util.rs"];
        if git {
            put(&d, "a.log", "x");
            changed(&reg, &d, &["src/nuovo.rs", "a.log"]);
        } else {
            changed(&reg, &d, &["src/nuovo.rs"]);
        }
        wait_files(&reg, &d, &want);
        let created = reg.snapshot(&d).unwrap().files_mark();
        assert!(mark != created);
        assert!(Arc::ptr_eq(&p.snap.files, &reg.snapshot(&d).unwrap().files), "l'elenco non è stato rifatto");

        // Rinominato: stesso numero di file, segno diverso.
        std::fs::rename(d.join("src/nuovo.rs"), d.join("src/altro.rs")).unwrap();
        changed(&reg, &d, &["src/nuovo.rs", "src/altro.rs"]);
        want = vec![".gitignore", "docs/note.md", "src/altro.rs", "src/main.rs", "src/util.rs"];
        wait_files(&reg, &d, &want);
        assert!(created != reg.snapshot(&d).unwrap().files_mark());

        // Cancellati: uno dell'indice e uno nuovo.
        std::fs::remove_file(d.join("src/util.rs")).unwrap();
        std::fs::remove_file(d.join("src/altro.rs")).unwrap();
        changed(&reg, &d, &["src/util.rs", "src/altro.rs"]);
        want = vec![".gitignore", "docs/note.md", "src/main.rs"];
        wait_files(&reg, &d, &want);

        // Cartella spostata qui con i suoi file: la visita una riconciliazione.
        put(&d, "lib/x.rs", "fn x() {}\n");
        changed(&reg, &d, &["lib"]);
        want.insert(2, "lib/x.rs");
        wait_files(&reg, &d, &want);
        reg.shutdown();
        let _ = std::fs::remove_dir_all(&d);
        let _ = std::fs::remove_dir_all(&idx);
    }

    #[test]
    fn cambiamenti_durante_la_costruzione_non_si_perdono() {
        let d = corpus("list-build");
        let idx = temp_dir("list-build-spx");
        let mut reg = IndexRegistry::with_dir(Waker::default(), Some(idx.clone()));
        reg.sync(&[d.as_path()], Some(d.as_path()));
        put(&d, "presto.rs", "fn presto() {}\n");
        changed(&reg, &d, &["presto.rs"]);
        wait_settled(&reg, &d);
        wait_files(&reg, &d, &["docs/note.md", "presto.rs", "src/main.rs", "src/util.rs"]);
        reg.shutdown();
        let _ = std::fs::remove_dir_all(&d);
        let _ = std::fs::remove_dir_all(&idx);
    }

    #[test]
    fn scarico_e_ricarica_senza_riconciliazione() {
        let a = corpus("unload-a");
        let b = corpus("unload-b");
        let idx = temp_dir("unload-spx");
        let mut reg = IndexRegistry::with_unload_after(Waker::default(), Some(idx.clone()), 1);
        reg.sync(&[a.as_path(), b.as_path()], Some(a.as_path()));
        wait_settled(&reg, &a);
        assert_eq!(hits(&reg, &a, "foo"), ["docs/note.md", "src/main.rs", "src/main.rs", "src/util.rs"]);
        // A non è più attivo: si scarica dalla RAM (resta il `.spx`).
        reg.sync(&[a.as_path(), b.as_path()], Some(b.as_path()));
        wait_settled(&reg, &b);
        wait_unloaded(&reg, &a);
        assert!(reg.snapshot(&b).is_some_and(|s| s.files.len() == 3), "l'attivo resta in RAM");
        // Un file nuovo mentre A non era seguito dal monitor.
        put(&a, "nuovo.rs", "fn foo2() {}\n");
        // Ritorno su A subito: ricarica dal `.spx` senza rileggere l'elenco dal disco.
        reg.sync(&[a.as_path(), b.as_path()], Some(a.as_path()));
        let p = wait_settled(&reg, &a);
        assert_eq!(p.snap.files.len(), 3, "riconciliazione saltata");
        assert!(Arc::ptr_eq(p.base.as_ref().unwrap(), &p.snap.files));
        assert_eq!(hits(&reg, &a, "foo"), ["docs/note.md", "src/main.rs", "src/main.rs", "src/util.rs"]);
        reg.shutdown();
        for d in [a, b, idx] {
            let _ = std::fs::remove_dir_all(&d);
        }
    }

    #[test]
    fn non_scarica_con_cambiamenti_in_sospeso() {
        let a = corpus("busy-a");
        let b = corpus("busy-b");
        let idx = temp_dir("busy-spx");
        let mut reg = IndexRegistry::with_unload_after(Waker::default(), Some(idx.clone()), 1);
        reg.sync(&[a.as_path(), b.as_path()], Some(a.as_path()));
        wait_settled(&reg, &a);
        // Un file cambiato in A (overlay non vuoto fino alla compattazione, dopo un minuto).
        put(&a, "src/util.rs", "pub struct Bar;\n");
        reg.on_fs_changes(&a, &Changes { paths: vec![a.join("src/util.rs")], overflow: false });
        reg.sync(&[a.as_path(), b.as_path()], Some(b.as_path()));
        std::thread::sleep(Duration::from_secs(4));
        let p = reg.slot(&a).unwrap().get();
        assert!(p.base.is_some() && !p.snap.files.is_empty(), "scaricato con l'overlay sporco");
        reg.shutdown();
        for d in [a, b, idx] {
            let _ = std::fs::remove_dir_all(&d);
        }
    }

    #[test]
    fn ricarica_aspettata_dalle_ricerche() {
        // Durante la ricarica (`loading`) la ricerca aspetta invece di scoprire da sola.
        let slot = Slot::new("k".into(), PathBuf::from("C:\\nessuna"));
        slot.update(|_, s| s.loading = true);
        let cancel = AtomicBool::new(false);
        let s2 = Arc::new(slot);
        let s3 = s2.clone();
        let t = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(100));
            s3.update(|p, s| {
                s.loading = false;
                s.state = IndexState::Ready;
                p.complete = true;
            });
        });
        let t0 = Instant::now();
        let p = search::settle(Some(&s2), &cancel).unwrap();
        assert!(t0.elapsed() >= Duration::from_millis(90) && p.complete);
        t.join().unwrap();
    }

    fn mb(b: usize) -> f64 {
        b as f64 / (1024.0 * 1024.0)
    }

    /// Byte stimati di un `Vec<FileEntry>` (com'era l'elenco): strutture più testo dei percorsi,
    /// senza il costo dell'allocatore.
    fn vec_bytes(v: &[FileEntry]) -> usize {
        std::mem::size_of_val(v) + v.iter().map(|f| f.path.capacity()).sum::<usize>()
    }

    /// Misure del caricamento di un indice vero, in sola lettura (il `.spx` si copia in una
    /// cartella temporanea): `SPRITZER_BENCH_SPX` = file `.spx`, `SPRITZER_BENCH_ROOT` = cartella
    /// del workspace. In build ottimizzata:
    /// `$env:CARGO_PROFILE_DEV_OPT_LEVEL="2"; cargo test misure_caricamento_indice -- --ignored --nocapture --test-threads=1`.
    /// Tempi di `store::open` (lettura della `FileTable`) e della scoperta, memoria di una copia
    /// dell'elenco (stima e memoria privata del processo), copie tenute da un registro caricato,
    /// scarico e ricarica senza riconciliazione.
    #[test]
    #[ignore]
    fn misure_caricamento_indice() {
        let (Some(spx), Some(root)) = (std::env::var_os("SPRITZER_BENCH_SPX"), std::env::var_os("SPRITZER_BENCH_ROOT")) else {
            eprintln!("servono SPRITZER_BENCH_SPX e SPRITZER_BENCH_ROOT");
            return;
        };
        let (spx, root) = (PathBuf::from(spx), PathBuf::from(root));
        let dir = temp_dir("bench-ram");
        let copy = dir.join(spx.file_name().unwrap());
        std::fs::copy(&spx, &copy).unwrap();
        assert_eq!(copy, store::spx_path(&dir, &root), "il .spx non è di questa cartella");

        // Caricamento: il primo a freddo (per il processo), poi a caldo.
        let mut times = Vec::new();
        for _ in 0..6 {
            let t = Instant::now();
            let r = store::open(&copy, &root).unwrap();
            times.push(t.elapsed());
            drop(r);
        }
        let warm: Vec<f64> = times[1..].iter().map(|d| d.as_secs_f64() * 1000.0).collect();
        println!("store::open: freddo {:.1} ms, caldo {warm:.1?} ms", times[0].as_secs_f64() * 1000.0);

        // Memoria di una copia dell'elenco: compatto e come `Vec<FileEntry>`.
        let p0 = private_bytes();
        let r = store::open(&copy, &root).unwrap();
        let p1 = private_bytes();
        let list = r.files().clone();
        let p2 = private_bytes();
        let old = list.to_vec();
        let p3 = private_bytes();
        let n = list.len();
        let avg = list.iter().map(|f| f.path.len()).sum::<usize>() as f64 / n.max(1) as f64;
        println!(
            "elenco: {n} file, percorso medio {avg:.1} byte; compatto: stima {:.1} MB, privata {:.1} MB; Vec<FileEntry>: stima {:.1} MB, privata {:.1} MB; lettore {:.1} MB",
            mb(list.heap_bytes()),
            mb(p2.saturating_sub(p1)),
            mb(vec_bytes(&old)),
            mb(p3.saturating_sub(p2)),
            mb(p1.saturating_sub(p0))
        );
        drop(old);
        drop(list);
        drop(r);

        // Scoperta (riconciliazione).
        let cancel = AtomicBool::new(false);
        let t = Instant::now();
        let now = discover::discover(&root, &cancel, &mut |_| {});
        println!("discover: {:.2} s, {} file", t.elapsed().as_secs_f64(), now.len());
        drop(now);

        // Registro caricato con la cartella attiva: copie dell'elenco tenute. Scarico rapido
        // (5 s qui, `UNLOAD_AFTER_SECS` nell'app) per misurare la ricarica.
        let other = temp_dir("bench-other");
        let p0 = private_bytes();
        let t = Instant::now();
        let mut reg = IndexRegistry::with_unload_after(Waker::default(), Some(dir.clone()), 5);
        reg.sync(&[root.as_path(), other.as_path()], Some(root.as_path()));
        let mut ready_at = None;
        loop {
            let row = reg.overview().into_iter().find(|r| r.root == root).unwrap();
            if row.state == IndexState::Ready && ready_at.is_none() {
                ready_at = Some(t.elapsed());
            }
            if row.state == IndexState::Ready && row.turn.is_none() {
                break;
            }
            assert!(t.elapsed() < Duration::from_secs(600), "mai pronto: {row:?}");
            std::thread::sleep(Duration::from_millis(10));
        }
        let loaded = t.elapsed();
        std::thread::sleep(Duration::from_millis(300));
        let p1 = private_bytes();
        let p = reg.slot(&root).unwrap().get();
        let shared = p.base.as_ref().is_some_and(|b| Arc::ptr_eq(b, &p.snap.files));
        let copies = if shared { 1 } else { 2 };
        println!(
            "registro: indice usabile dopo {:.0} ms, riconciliato dopo {:.2} s; copie dell'elenco: {copies}; privata in più: {:.1} MB",
            ready_at.unwrap_or_default().as_secs_f64() * 1000.0,
            loaded.as_secs_f64(),
            mb(p1.saturating_sub(p0))
        );
        drop(p);

        // Scarico: si passa all'altra cartella.
        reg.sync(&[root.as_path(), other.as_path()], Some(other.as_path()));
        wait_unloaded(&reg, &root);
        std::thread::sleep(Duration::from_millis(300));
        let p2 = private_bytes();
        println!("scarico: privata {:.1} MB in meno", (p1 as f64 - p2 as f64) / (1024.0 * 1024.0));
        // Ricarica tornando subito: senza riconciliazione.
        let t = Instant::now();
        reg.sync(&[root.as_path(), other.as_path()], Some(root.as_path()));
        let p = wait_settled(&reg, &root);
        let reload = t.elapsed();
        let shared = p.base.as_ref().is_some_and(|b| Arc::ptr_eq(b, &p.snap.files));
        drop(p);
        std::thread::sleep(Duration::from_millis(300));
        let p3 = private_bytes();
        println!(
            "ricarica: pronta dopo {:.0} ms (senza riconciliazione), elenco condiviso: {shared}; privata {:.1} MB in più",
            reload.as_secs_f64() * 1000.0,
            (p3 as f64 - p2 as f64) / (1024.0 * 1024.0)
        );
        reg.shutdown();
        drop(reg);
        std::thread::sleep(Duration::from_millis(300));
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&other);
    }
}
