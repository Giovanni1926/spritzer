//! Motore dell'indice di ricerca, **uno per workspace** (docs/PIANO-RICERCA-E-INDICE.md §4-ter,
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
mod discover;
mod overlay;
mod search;
mod store;

use crate::boundary::platform::os::set_low_priority;
use crate::boundary::system::fswatch::Changes;
use crate::control::input::{Wake, Waker};
use crate::entity::index::lifecycle::{self, Action, Input, Policy, Turn};
use crate::entity::index::{spx, FileEntry, FileFacts, FileId, Hit, IndexState, SearchOpts, SymbolKind, UnsavedDoc};
use overlay::DirtyOverlay;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Fotografia pubblicata dell'indice di un workspace: si clona l'`Arc` e si legge senza lock.
#[derive(Clone, Debug, Default)]
pub struct Snapshot {
    pub state: IndexState,
    /// File del workspace noti finora (in *dumb mode* l'elenco della scoperta, anche parziale),
    /// ordinati per percorso relativo.
    pub files: Arc<Vec<FileEntry>>,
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
    base: Option<Arc<Vec<FileEntry>>>,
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

/// Comandi per il coordinatore (dalla UI e dai lavori).
enum Cmd {
    Open(Arc<Slot>),
    Close(String),
    Active(Option<String>),
    Fs(String, Changes),
    /// Fine del caricamento: base del `.spx` (se valido) e scoperta.
    Loaded { slot: Arc<Slot>, base: Option<Arc<Vec<FileEntry>>>, now: Vec<FileEntry> },
    /// Fine di costruzione o compattazione (`Ok(None)` = senza cartella degli indici: solo
    /// scoperta).
    Built { slot: Arc<Slot>, result: Result<Option<Arc<Vec<FileEntry>>>, String>, now: Vec<FileEntry> },
    /// Lavoro annullato senza risultato.
    Aborted(Arc<Slot>),
    /// Fine di una riconciliazione avviata con la base `base`.
    Reconciled { slot: Arc<Slot>, base: Option<Arc<Vec<FileEntry>>>, now: Vec<FileEntry> },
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
}

impl IndexRegistry {
    pub fn new(waker: Waker) -> Self {
        Self::start(waker, None)
    }

    /// Come [`IndexRegistry::new`] con la cartella degli indici scelta (`None` = nessuna: solo
    /// scoperta e *dumb mode*). Per i test, che non scrivono in `%LOCALAPPDATA%`.
    #[cfg(test)]
    pub fn with_dir(waker: Waker, dir: Option<PathBuf>) -> Self {
        Self::start(waker, Some(dir))
    }

    /// `dir`: `None` = cartella predefinita (`store::index_dir`, risolta nel coordinatore).
    fn start(waker: Waker, dir: Option<Option<PathBuf>>) -> Self {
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
                    store::cleanup(d, lifecycle::STALE_DAYS);
                }
                Coordinator::new(dir, tx2, notifier, stop2, paused2, queue2).run(rx);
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
        }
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
        search::start_text(req, slot, self.waker.clone(), self.pool.as_ref())
    }

    /// Avvia la ricerca di definizioni o usage per il `Ctrl+Click`.
    pub fn symbols(&self, req: SymbolRequest) -> SearchHandle {
        let slot = self.slot(&req.root).cloned();
        search::start_symbols(req, slot, self.waker.clone(), self.pool.as_ref())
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
/// Intervallo minimo fra due riconciliazioni al ritorno su un workspace.
const RECONCILE_GAP: Duration = Duration::from_secs(5);

/// Stato del coordinatore per una cartella.
struct Entry {
    slot: Arc<Slot>,
    overlay: DirtyOverlay,
    /// `FileTable` del `.spx` in uso.
    base: Option<Arc<Vec<FileEntry>>>,
    /// Scoperta fatta dal caricamento, da usare per la costruzione.
    discovered: Option<Vec<FileEntry>>,
    /// Costruzione o compattazione in corso.
    working: bool,
    /// Cambiamenti arrivati durante un lavoro: a fine lavoro si riconcilia.
    reconcile_after: bool,
    /// Riconciliazione in corso.
    reconciling: bool,
    last_reconcile: Option<Instant>,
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
            last_reconcile: None,
        }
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
}

fn unix_now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

impl Coordinator {
    fn new(dir: Option<PathBuf>, tx: Sender<Cmd>, notifier: Arc<Notifier>, stop: Arc<AtomicBool>, paused: Arc<AtomicBool>, queue: Queue) -> Self {
        Self { dir, tx, notifier, stop, paused, policy: Policy::default(), entries: HashMap::new(), started: Instant::now(), queue }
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
            Cmd::Active(key) => {
                // Ritorno su un workspace già pronto: riconciliazione veloce (era senza watcher).
                if let Some(k) = &key {
                    self.maybe_reconcile(k);
                }
                self.feed(Input::Active(key));
            }
            Cmd::Fs(key, changes) => {
                let Some(e) = self.entries.get_mut(&key) else { return };
                let base = e.base.clone();
                e.overlay.on_changes(&e.slot.root, base.as_deref().map(Vec::as_slice).unwrap_or(&[]), &changes);
                if e.working || e.base.is_none() {
                    e.reconcile_after = true;
                }
                self.publish_dirty(&key);
            }
            Cmd::Loaded { slot, base, now } => self.on_loaded(slot, base, now),
            Cmd::Built { slot, result, now } => self.on_built(slot, result, now),
            Cmd::Aborted(slot) => {
                if let Some(e) = self.entry_of(&slot) {
                    e.working = false;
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
                if !same_base || e.working {
                    return;
                }
                e.overlay.needs_full_reconcile = false;
                match e.base.clone() {
                    Some(b) => e.overlay.reconcile(&b, &now),
                    None => e.overlay.clear(),
                }
                let files = Arc::new(now);
                slot.update(|p, s| {
                    s.files = files.clone();
                    p.complete = true;
                });
                self.publish_dirty(&slot.key);
            }
        }
    }

    fn on_loaded(&mut self, slot: Arc<Slot>, base: Option<Arc<Vec<FileEntry>>>, now: Vec<FileEntry>) {
        let no_dir = self.dir.is_none();
        let Some(e) = self.entry_of(&slot) else { return };
        let ok = match base {
            Some(b) => {
                e.overlay.clear();
                e.overlay.reconcile(&b, &now);
                e.base = Some(b);
                let files = Arc::new(now);
                slot.update(|p, s| {
                    s.files = files.clone();
                    p.complete = true;
                });
                self.publish_dirty(&slot.key);
                true
            }
            None => {
                let n = now.len() as u32;
                let files = Arc::new(now.clone());
                slot.update(|p, s| {
                    s.files = files.clone();
                    s.state = if no_dir { IndexState::Absent } else { IndexState::Building { done: 0, total: n } };
                    p.complete = true;
                });
                e.overlay.clear();
                e.discovered = Some(now);
                e.reconcile_after = false;
                self.notifier.poke();
                // Senza cartella degli indici non c'è niente da costruire.
                no_dir
            }
        };
        self.feed(Input::Loaded { root: slot.key.clone(), ok });
    }

    fn on_built(&mut self, slot: Arc<Slot>, result: Result<Option<Arc<Vec<FileEntry>>>, String>, now: Vec<FileEntry>) {
        let spx = self.spx_of(&slot.root);
        let Some(e) = self.entry_of(&slot) else { return };
        e.working = false;
        let files = Arc::new(now);
        match result {
            Ok(base) => {
                e.overlay.clear();
                e.base = base.clone();
                let spx = base.as_ref().and(spx);
                slot.update(|p, s| {
                    s.files = files.clone();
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
                slot.update(|p, s| {
                    if !files.is_empty() {
                        s.files = files.clone();
                        p.complete = true;
                    }
                    s.state = IndexState::Error(msg.clone());
                });
                self.notifier.poke();
            }
        }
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
        e.slot.update(|p, s| {
            p.dirty = view.clone();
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

    fn maybe_reconcile(&mut self, key: &str) {
        let Some(e) = self.entries.get(key) else { return };
        if e.working || e.reconciling || e.base.is_none() || e.last_reconcile.is_some_and(|t| t.elapsed() < RECONCILE_GAP) {
            return;
        }
        self.spawn_reconcile(key);
    }

    fn spawn_reconcile(&mut self, key: &str) {
        let Some(e) = self.entries.get_mut(key) else { return };
        e.reconciling = true;
        e.last_reconcile = Some(Instant::now());
        let slot = e.slot.clone();
        let base = e.base.clone();
        let tx = self.tx.clone();
        spawn_job(move || {
            let now = discover::discover(&slot.root, &slot.cancel, &mut |_| {});
            if !slot.cancelled() {
                let _ = tx.send(Cmd::Reconciled { slot, base, now });
            }
        });
    }

    fn tick(&mut self) {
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
                let Some(slot) = self.entries.get(&k).map(|e| e.slot.clone()) else { return };
                let spx = self.spx_of(&slot.root);
                let (tx, notifier) = (self.tx.clone(), self.notifier.clone());
                spawn_job(move || job_load(slot, spx, tx, notifier));
            }
            Action::Build(ref k) | Action::Compact(ref k) => {
                let compact = matches!(a, Action::Compact(_));
                let Some(slot) = self.entries.get(k).map(|e| e.slot.clone()) else { return };
                let spx = self.spx_of(&slot.root);
                let (tx, notifier, paused) = (self.tx.clone(), self.notifier.clone(), self.paused.clone());
                let Some(e) = self.entries.get_mut(k) else { return };
                e.working = true;
                e.reconcile_after = false;
                match e.base.clone() {
                    Some(base) if compact => {
                        let changed: Vec<(String, Option<FileFacts>)> =
                            e.overlay.facts.iter().map(|(p, f)| (p.clone(), f.clone())).collect();
                        let pending: Vec<String> = e.overlay.pending.iter().cloned().collect();
                        spawn_job(move || job_compact(slot, spx, base, changed, pending, tx, notifier, &paused));
                    }
                    _ => {
                        let files = e.discovered.take();
                        spawn_job(move || job_build(slot, spx, files, tx, notifier, &paused));
                    }
                }
            }
            Action::Unload(k) => {
                let Some(e) = self.entries.get_mut(&k) else { return };
                e.base = None;
                e.discovered = None;
                e.overlay.clear();
                e.slot.update(|p, s| {
                    *p = Published::default();
                    s.files = Arc::default();
                    s.state = IndexState::Absent;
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
            let mut part = acc.clone();
            part.sort_by(|a, b| a.path.as_bytes().cmp(b.path.as_bytes()));
            Arc::new(part)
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

fn job_load(slot: Arc<Slot>, spx: Option<PathBuf>, tx: Sender<Cmd>, notifier: Arc<Notifier>) {
    let base = spx.as_deref().and_then(|p| store::open(p, &slot.root).ok()).map(|r| Arc::new(r.files().to_vec()));
    let now = match &base {
        Some(b) => {
            // Indice valido: si usa subito, la scoperta serve solo a riconciliare.
            let b = b.clone();
            slot.update(|p, s| {
                s.files = b.clone();
                s.state = IndexState::Ready;
                p.base = Some(b.clone());
                p.spx = spx.clone();
                p.complete = true;
            });
            notifier.poke();
            discover::discover(&slot.root, &slot.cancel, &mut |_| {})
        }
        None => {
            slot.update(|_, s| s.state = IndexState::Discovering { found: 0 });
            notifier.poke();
            discover_live(&slot, &notifier)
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

fn job_build(slot: Arc<Slot>, spx: Option<PathBuf>, files: Option<Vec<FileEntry>>, tx: Sender<Cmd>, notifier: Arc<Notifier>, paused: &AtomicBool) {
    slot.resumed.store(false, Ordering::Relaxed);
    let files = files.unwrap_or_else(|| discover_live(&slot, &notifier));
    if slot.cancelled() {
        let _ = tx.send(Cmd::Aborted(slot));
        return;
    }
    let Some(spx) = spx else {
        let _ = tx.send(Cmd::Built { slot, result: Ok(None), now: files });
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
    let built = builder::build_resumable(&slot.root, files.clone(), &slot.cancel, paused, &progress, Some(&part), Some(&slot.resumed))
        .filter(|_| !slot.cancelled());
    let Some(data) = built else {
        let _ = tx.send(Cmd::Aborted(slot));
        return;
    };
    let result = write_spx(&spx, &data).map(|_| Some(Arc::new(data.files)));
    if result.is_ok() {
        let _ = std::fs::remove_file(&part);
    }
    let _ = tx.send(Cmd::Built { slot, result, now: files });
}

#[allow(clippy::too_many_arguments)]
fn job_compact(
    slot: Arc<Slot>,
    spx: Option<PathBuf>,
    base: Arc<Vec<FileEntry>>,
    mut changed: Vec<(String, Option<FileFacts>)>,
    pending: Vec<String>,
    tx: Sender<Cmd>,
    notifier: Arc<Notifier>,
    paused: &AtomicBool,
) {
    let now = discover::discover(&slot.root, &slot.cancel, &mut |_| {});
    if slot.cancelled() {
        let _ = tx.send(Cmd::Aborted(slot));
        return;
    }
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
        Ok(d) if d.files == *base => Some(builder::merge(d, now.clone(), changed)),
        _ => builder::build(&slot.root, now.clone(), &slot.cancel, paused, &|_, _| {}),
    };
    let Some(data) = data.filter(|_| !slot.cancelled()) else {
        let _ = tx.send(Cmd::Aborted(slot));
        return;
    };
    notifier.poke();
    let result = write_spx(&spx, &data).map(|_| Some(Arc::new(data.files)));
    let _ = tx.send(Cmd::Built { slot, result, now });
}
