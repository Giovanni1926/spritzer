//! Cerca (docs/studi/PIANO-RICERCA-E-INDICE.md §5.A): doppio `Shift` (`entity::index::double_shift`)
//! o azione `find-file` aprono `boundary::ui::file_finder`, una lista in due sezioni:
//! - **file**: dai file dell'indice del workspace attivo (`Snapshot::files`, parziale finché la
//!   scoperta è in corso) più i documenti non salvati, ordinati con `entity::index::fuzzy`; oltre
//!   [`SYNC_FILES`] file la classifica si calcola su un thread a parte ([`ListWorker`]): su
//!   100 000 file costa centinaia di ms e sul thread della UI bloccherebbe la digitazione;
//! - **testo nei file**: da [`MIN_TEXT`] caratteri parte anche una ricerca nel testo
//!   (`IndexRegistry::search`, con le opzioni delle levette, file non salvati compresi) i cui
//!   risultati arrivano con `Wake::Search` e si raggruppano per file (occorrenze
//!   e prima riga trovata). La ricerca parte dopo una pausa nella digitazione ([`TEXT_TIMER`]):
//!   finché l'indice non è pronto ognuna legge tutti i file del workspace.
//!
//! Le levette «Aa»/«ab»/«.*» del popup cambiano solo la ricerca nel testo: le opzioni sono
//! quelle di Cerca nei file (`TextFinderUi::opts`), ricordate finché l'app è aperta. Una regex non
//! valida dà «Regex non valida: …» nella sezione del testo; i file restano.
//!
//! `Invio` apre il file nell'editor (o attiva la tab); dal testo, alla prima occorrenza.
//!
//! Snippet su più righe (incollato o scritto con `Maiusc+Invio`, [`is_snippet`]): niente file
//! (il fuzzy sui nomi con un blocco di codice non ha senso: la sezione sparisce) e la ricerca nel
//! testo cerca il blocco intero; la voce del file mostra la prima riga del blocco e `Invio`
//! apre il file con tutto il blocco selezionato.
//!
//! Agganci chiamati da `finder_hooks.rs`. Ondata 3, agente 3b.

use super::App;
use crate::boundary::platform::clipboard;
use crate::boundary::system::index::{Found, SearchHandle, SearchRequest, Snapshot};
use crate::boundary::ui::file_finder::{FileFinder, FinderEvent, FinderItem, Pick, TextItem, TextState, VK_C, VK_V, VK_X};
use crate::boundary::ui::text_finder::hit_span;
use crate::control::input::CursorKind;
use crate::control::input::{MouseButton, Wake, Waker};
use crate::entity::index::double_shift::{DoubleShift, Input};
use crate::entity::i18n::fill;
use crate::entity::index::{IndexState, SearchOpts, UnsavedDoc};
use crate::entity::index::fuzzy;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::time::Instant;

/// Voci mostrate al più.
const LIMIT: usize = 100;
/// Fino a questi file l'elenco si calcola subito, sul thread della UI (pochi ms); oltre, su
/// [`ListWorker`].
const SYNC_FILES: usize = 5_000;
/// Caratteri minimi per cercare anche nel testo: con meno non ci sono trigrammi e si
/// leggerebbero tutti i file del workspace.
pub(super) const MIN_TEXT: usize = 3;
/// Tetto alle occorrenze della ricerca nel testo.
const MAX_TEXT_HITS: usize = 2_000;
/// Timer della ricerca nel testo: parte quando si smette di scrivere.
pub(super) const TEXT_TIMER: usize = 0x5F46;
/// Pausa nella digitazione prima della ricerca nel testo, con l'indice pronto e senza.
const TEXT_DELAY_MS: u32 = 120;
const TEXT_DELAY_DUMB_MS: u32 = 350;
const VK_SHIFT: u16 = 0x10;
const VK_LSHIFT: u16 = 0xA0;
const VK_RSHIFT: u16 = 0xA1;

pub(super) struct FileFinderUi {
    pub popup: Option<FileFinder>,
    pub double_shift: DoubleShift,
    /// Origine dei tempi per il doppio Shift (istanti monotoni).
    start: Instant,
    /// Dove aprire ogni voce di `popup` (stesso ordine di `items`).
    origins: Vec<Origin>,
    /// Radice del workspace a cui si riferisce l'elenco.
    root: PathBuf,
    /// L'ultimo elenco era parziale (scoperta dei file in corso).
    partial: bool,
    /// File dell'indice usati per l'ultimo elenco (per ricalcolarlo solo se crescono).
    listed: usize,
    /// Thread degli elenchi grandi (creato al primo uso).
    worker: Option<ListWorker>,
    /// Generazione dell'ultimo elenco chiesto: i risultati più vecchi si scartano.
    round: u64,
    /// Ricerca nel testo in corso.
    handle: Option<SearchHandle>,
    /// Risultati nel testo raggruppati per file.
    texts: TextHits,
}

impl Default for FileFinderUi {
    fn default() -> Self {
        Self {
            popup: None,
            double_shift: DoubleShift::default(),
            start: Instant::now(),
            origins: Vec::new(),
            root: PathBuf::new(),
            partial: false,
            listed: 0,
            worker: None,
            round: 0,
            handle: None,
            texts: TextHits::default(),
        }
    }
}

impl FileFinderUi {
    fn now_ms(&self) -> u64 {
        self.start.elapsed().as_millis() as u64
    }
}

/// Elenco da calcolare su [`ListWorker`].
pub(super) struct ListReq {
    pub round: u64,
    pub query: String,
    pub snap: Option<Arc<Snapshot>>,
    pub docs: Vec<DocRef>,
}

/// Thread che calcola gli elenchi grandi. Tiene solo l'ultima richiesta: quelle superate da una
/// più nuova si saltano o si interrompono a metà (`latest`). Il risultato si prende con
/// `Wake::Search`.
pub(super) struct ListWorker {
    tx: Sender<ListReq>,
    latest: Arc<AtomicU64>,
    done: Arc<Mutex<Option<(u64, List)>>>,
}

impl ListWorker {
    pub(super) fn new(waker: Waker) -> Option<Self> {
        let (tx, rx) = mpsc::channel::<ListReq>();
        let latest = Arc::new(AtomicU64::new(0));
        let done: Arc<Mutex<Option<(u64, List)>>> = Arc::new(Mutex::new(None));
        let (l, d) = (latest.clone(), done.clone());
        std::thread::Builder::new()
            .name("file-finder".into())
            .spawn(move || {
                while let Ok(mut req) = rx.recv() {
                    while let Ok(newer) = rx.try_recv() {
                        req = newer;
                    }
                    let stale = || l.load(Ordering::Relaxed) != req.round;
                    if stale() {
                        continue;
                    }
                    let disk: Vec<&str> = req.snap.as_ref().map(|s| s.files.iter().map(|f| f.path).collect()).unwrap_or_default();
                    let list = build_list_until(&req.query, &disk, &req.docs, &stale);
                    if stale() {
                        continue;
                    }
                    *d.lock().unwrap_or_else(|e| e.into_inner()) = Some((req.round, list));
                    waker.wake(Wake::Search);
                }
            })
            .ok()?;
        Some(Self { tx, latest, done })
    }

    pub(super) fn ask(&self, req: ListReq) -> bool {
        self.latest.store(req.round, Ordering::Relaxed);
        self.tx.send(req).is_ok()
    }

    pub(super) fn take(&self) -> Option<(u64, List)> {
        self.done.lock().unwrap_or_else(|e| e.into_inner()).take()
    }
}

/// Dove si apre una voce.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Origin {
    /// File dell'indice: percorso relativo al workspace.
    Disk(String),
    /// Documento non salvato: percorso (assoluto o virtuale della console).
    Doc(PathBuf),
}

/// Documento non salvato da mettere nell'elenco.
#[derive(Clone, Debug)]
pub(super) struct DocRef {
    /// Percorso relativo (`/`) per i file, titolo per le console.
    pub label: String,
    pub path: PathBuf,
    pub is_file: bool,
}

/// Risultati della ricerca nel testo: una voce per file, nell'ordine di arrivo, con la prima
/// occorrenza (quella che si apre).
#[derive(Default)]
pub(super) struct TextHits {
    pub items: Vec<TextItem>,
    /// Per ogni voce: file e prima occorrenza (riga e byte d'inizio, riga e byte di fine; la
    /// riga di fine è diversa solo per un blocco su più righe).
    pub targets: Vec<(PathBuf, usize, usize, usize, usize)>,
    /// Voce di ogni file.
    index: HashMap<PathBuf, usize>,
    /// Occorrenze in tutto.
    pub hits: usize,
    /// Titoli dei documenti senza file (console) passati alla ricerca.
    titles: HashMap<PathBuf, String>,
}

impl TextHits {
    /// Aggiunge i risultati di un lotto (`root` = cartella del workspace).
    pub fn add(&mut self, root: &Path, found: &[Found]) {
        for f in found {
            self.hits += 1;
            let hit = &f.hit;
            let (path, label, unsaved) = match &hit.origin {
                crate::entity::index::Origin::Disk(rel) => (disk_path(root, rel), rel.clone(), false),
                crate::entity::index::Origin::Unsaved(p) => {
                    let label = self
                        .titles
                        .get(p)
                        .cloned()
                        .or_else(|| rel_label(root, p))
                        .unwrap_or_else(|| p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
                    (p.clone(), label, true)
                }
            };
            if let Some(&i) = self.index.get(&path) {
                self.items[i].count += 1;
                continue;
            }
            let (a, b) = hit_span(hit);
            let (line_text, span) = trim_line(&hit.line_text, a, b);
            self.index.insert(path.clone(), self.items.len());
            self.items.push(TextItem { label, unsaved, count: 1, line_text, span });
            let (end_line, end) = hit.block_end.unwrap_or((hit.line, hit.end));
            self.targets.push((path, hit.line as usize, hit.start as usize, end_line as usize, end as usize));
        }
    }
}

/// Riga senza gli spazi iniziali (mai dentro l'occorrenza `a..b`), con l'occorrenza spostata.
fn trim_line(line: &str, a: usize, b: usize) -> (String, (u32, u32)) {
    let cut = (line.len() - line.trim_start().len()).min(a);
    (line[cut..].to_string(), ((a - cut) as u32, (b.max(a) - cut) as u32))
}

/// La query è uno snippet su più righe (gli spazi e gli a capo in testa e in coda non contano).
pub(super) fn is_snippet(query: &str) -> bool {
    query.trim().contains('\n')
}

/// Elenco calcolato.
#[derive(Debug, Default)]
pub(super) struct List {
    pub items: Vec<FinderItem>,
    pub origins: Vec<Origin>,
    pub total: usize,
}

/// Percorso assoluto di un file dell'indice: il relativo può avere separatori misti (`/` e `\`).
pub(super) fn disk_path(root: &Path, rel: &str) -> PathBuf {
    let mut p = root.to_path_buf();
    for part in rel.split(['/', '\\']).filter(|s| !s.is_empty()) {
        p.push(part);
    }
    p
}

/// Percorso relativo a `root` con `/` (`None` se `path` è fuori).
pub(super) fn rel_label(root: &Path, path: &Path) -> Option<String> {
    let r = root.to_string_lossy().replace('\\', "/");
    let p = path.to_string_lossy().replace('\\', "/");
    let r = r.trim_end_matches('/');
    if p.len() > r.len() + 1 && p.is_char_boundary(r.len()) && p[..r.len()].eq_ignore_ascii_case(r) && p.as_bytes()[r.len()] == b'/' {
        Some(p[r.len() + 1..].to_string())
    } else {
        None
    }
}

fn fold(c: char) -> char {
    if c.is_ascii() { c.to_ascii_lowercase() } else { c.to_lowercase().next().unwrap_or(c) }
}

/// Scarto veloce come in `fuzzy::rank` (sottosequenza, senza distinguere le maiuscole).
fn passes(token: &str, path: &str) -> bool {
    let mut it = path.chars();
    token.chars().all(|q| {
        let q = fold(q);
        it.any(|c| fold(c) == q)
    })
}

/// Costruisce l'elenco: i documenti non salvati prima (con query vuota restano in cima), poi i file
/// dell'indice senza i doppioni dei file modificati (che compaiono marcati `unsaved`). Il totale è
/// il numero di candidati che passano lo scarto veloce per sottosequenza: può superare di poco le
/// voci davvero punteggiate, ma costa meno della classifica stessa.
pub(super) fn build_list(query: &str, disk: &[&str], docs: &[DocRef]) -> List {
    build_list_until(query, disk, docs, &|| false)
}

/// [`build_list`] interrompibile: se `stop` diventa vero il risultato è incompleto (da scartare).
/// Prima lo scarto veloce (che dà il totale), poi la classifica sui soli candidati rimasti.
fn build_list_until(query: &str, disk: &[&str], docs: &[DocRef], stop: &dyn Fn() -> bool) -> List {
    let n_docs = docs.len();
    let mut cands: Vec<&str> = Vec::with_capacity(disk.len() + n_docs);
    cands.extend(docs.iter().map(|d| d.label.as_str()));
    let files: Vec<&str> = docs.iter().filter(|d| d.is_file).map(|d| d.label.as_str()).collect();
    for p in disk {
        if !files.is_empty() && files.iter().any(|f| f.eq_ignore_ascii_case(p)) {
            continue;
        }
        cands.push(p);
    }
    let empty = query.split_whitespace().next().is_none();
    // Indici (in `cands`) dei candidati che passano lo scarto veloce.
    let kept: Vec<u32> = if empty {
        (0..cands.len() as u32).collect()
    } else {
        let mut kept = Vec::new();
        for (i, p) in cands.iter().enumerate() {
            if i % 4096 == 0 && stop() {
                return List::default();
            }
            if query.split_whitespace().all(|t| passes(t, p)) {
                kept.push(i as u32);
            }
        }
        kept
    };
    let mut out = List { total: kept.len(), ..List::default() };
    for m in fuzzy::rank(query, kept.iter().map(|&i| cands[i as usize]), LIMIT) {
        let i = kept[m.index as usize] as usize;
        let label = cands[i].to_string();
        if i < n_docs {
            out.origins.push(Origin::Doc(docs[i].path.clone()));
            out.items.push(FinderItem { label, unsaved: true, positions: m.positions });
        } else {
            out.origins.push(Origin::Disk(label.clone()));
            out.items.push(FinderItem { label, unsaved: false, positions: m.positions });
        }
    }
    out
}

/// Richiesta della ricerca nel testo del popup, con le opzioni delle levette.
fn text_request(root: PathBuf, query: String, opts: SearchOpts, unsaved: Vec<UnsavedDoc>) -> SearchRequest {
    SearchRequest { root, query, opts, filter: String::new(), unsaved, max_hits: MAX_TEXT_HITS }
}

/// Testo dell'errore della ricerca nel testo: con la regex «Regex non valida: …» e l'ultima riga
/// del messaggio del compilatore (le altre ripetono il modello con un segno sotto).
fn text_error(e: &str, regex: bool) -> String {
    if !regex {
        return e.to_string();
    }
    let detail = e.lines().map(str::trim).rfind(|l| !l.is_empty()).unwrap_or("");
    fill("Regex non valida: {}", &[detail.strip_prefix("error: ").unwrap_or(detail)])
}

impl App {
    /// Ricalcola l'elenco del popup per la sua query.
    fn ff_refresh(&mut self) {
        let Some(query) = self.ff.popup.as_ref().map(|p| p.query().to_string()) else { return };
        let root = self.ff.root.clone();
        let docs: Vec<DocRef> = self
            .explorer
            .unsaved_docs(&root)
            .into_iter()
            .filter_map(|d| {
                if d.title.is_empty() {
                    rel_label(&root, &d.path).map(|label| DocRef { label, path: d.path, is_file: true })
                } else {
                    Some(DocRef { label: d.title, path: d.path, is_file: false })
                }
            })
            .collect();
        let snap = self.idx.registry.snapshot(&root);
        // Parziale solo durante la scoperta o la ricarica di un indice scaricato: durante la
        // costruzione l'elenco dei file è già completo (e ricalcolarlo a ogni avanzamento riporterebbe
        // la scelta in cima).
        let partial = snap.as_ref().is_none_or(|s| s.loading || matches!(s.state, IndexState::Discovering { .. }));
        let n = snap.as_ref().map_or(0, |s| s.files.len());
        self.ff.partial = partial;
        self.ff.listed = n;
        self.ff.round += 1;
        // Snippet su più righe: nessun file (si cerca solo il blocco nel testo).
        if is_snippet(&query) {
            self.ff.partial = false;
            self.ff_apply(List::default());
            return;
        }
        // Con la query vuota non c'è classifica: si prendono i primi file, subito.
        if n > SYNC_FILES && !query.trim().is_empty() {
            if self.ff.worker.is_none() {
                self.ff.worker = ListWorker::new(self.win.waker());
            }
            let req = ListReq { round: self.ff.round, query: query.clone(), snap: snap.clone(), docs: docs.clone() };
            if self.ff.worker.as_ref().is_some_and(|w| w.ask(req)) {
                // L'elenco arriva con `Wake::Search`; intanto resta quello vecchio.
                return;
            }
        }
        let disk: Vec<&str> = snap.as_ref().map(|s| s.files.iter().map(|f| f.path).collect()).unwrap_or_default();
        let list = build_list(&query, &disk, &docs);
        self.ff_apply(list);
    }

    /// Mostra un elenco calcolato.
    fn ff_apply(&mut self, list: List) {
        self.ff.origins = list.origins;
        let partial = self.ff.partial;
        if let Some(p) = self.ff.popup.as_mut() {
            p.set_items(list.items, list.total, partial);
        }
    }

    /// `Wake::Search`: elenco pronto su [`ListWorker`]. Vero se è cambiato.
    pub(super) fn ff_list_wake(&mut self) -> bool {
        let Some((round, list)) = self.ff.worker.as_ref().and_then(ListWorker::take) else { return false };
        if round != self.ff.round || self.ff.popup.is_none() {
            return false;
        }
        self.ff_apply(list);
        true
    }

    pub(super) fn open_file_finder(&mut self) {
        if self.menu.is_some() || self.launcher.is_some() || self.settings.is_some() {
            return;
        }
        self.ff.root = PathBuf::from(self.tabs[self.active].cwd.clone());
        self.ff.popup = Some(FileFinder::with_opts(self.tf.opts));
        self.ff_refresh();
        self.ff_text_search();
        self.invalidate();
    }

    /// Chiude il popup e annulla la ricerca nel testo.
    pub(super) fn ff_close(&mut self) {
        self.ff.popup = None;
        self.ff.handle = None;
        self.ff.texts = TextHits::default();
        self.win.kill_timer(TEXT_TIMER);
    }

    /// La query è cambiata: la ricerca nel testo in corso si ferma e, con almeno [`MIN_TEXT`]
    /// caratteri, la nuova parte dopo una pausa nella digitazione (più lunga finché l'indice non è
    /// pronto, quando ogni ricerca legge tutti i file). Fino ad allora restano i risultati vecchi.
    fn ff_text_schedule(&mut self) {
        self.ff.handle = None;
        if !self.ff_text_wanted() {
            self.ff_text_search();
            return;
        }
        let dumb = self.idx.registry.state(&self.ff.root).is_dumb();
        self.win.set_timer(TEXT_TIMER, if dumb { TEXT_DELAY_DUMB_MS } else { TEXT_DELAY_MS });
    }

    /// [`TEXT_TIMER`]: parte la ricerca nel testo.
    pub(super) fn ff_text_timer(&mut self) {
        self.win.kill_timer(TEXT_TIMER);
        if self.ff.popup.is_some() {
            self.ff_text_search();
            self.invalidate();
        }
    }

    /// La query del popup è abbastanza lunga per cercare nel testo.
    fn ff_text_wanted(&self) -> bool {
        let n = self.ff.popup.as_ref().map_or(0, |p| p.query().trim().chars().count());
        n >= MIN_TEXT && !self.ff.root.as_os_str().is_empty()
    }

    /// Annulla la ricerca nel testo in corso e, con almeno [`MIN_TEXT`] caratteri, ne avvia una
    /// nuova sulla query del popup con le opzioni delle levette.
    fn ff_text_search(&mut self) {
        self.ff.handle = None;
        self.ff.texts = TextHits::default();
        self.win.kill_timer(TEXT_TIMER);
        let Some((query, opts)) = self.ff.popup.as_ref().map(|p| (p.query().trim().to_string(), p.opts())) else { return };
        let root = self.ff.root.clone();
        let state = if !self.ff_text_wanted() {
            TextState::Off
        } else {
            let unsaved = self.explorer.unsaved_docs(&root);
            self.ff.texts.titles = unsaved.iter().filter(|d| !d.title.is_empty()).map(|d| (d.path.clone(), d.title.clone())).collect();
            self.ff.handle = Some(self.idx.registry.search(text_request(root, query, opts, unsaved)));
            TextState::Searching { scanned: 0, total: 0 }
        };
        if let Some(p) = self.ff.popup.as_mut() {
            p.set_texts(Vec::new(), state);
        }
    }

    /// `Wake::Search`: nuovi risultati della ricerca nel testo.
    pub(super) fn ff_search_wake(&mut self) {
        let Some(h) = &self.ff.handle else { return };
        let b = h.take();
        let root = self.ff.root.clone();
        self.ff.texts.add(&root, &b.found);
        let hits = self.ff.texts.hits;
        let regex = self.ff.popup.as_ref().is_some_and(|p| p.opts().regex);
        let state = match b.error {
            Some(e) => {
                // Al posto dei risultati del testo (i file restano).
                self.ff.texts = TextHits::default();
                TextState::Error(text_error(&e, regex))
            }
            None if b.done => TextState::Done { hits, capped: hits >= MAX_TEXT_HITS },
            None => TextState::Searching { scanned: b.scanned, total: b.total },
        };
        if b.done {
            self.ff.handle = None;
        }
        let items = self.ff.texts.items.clone();
        if let Some(p) = self.ff.popup.as_mut() {
            p.set_texts(items, state);
        }
    }

    fn ff_event(&mut self, ev: FinderEvent) {
        match ev {
            FinderEvent::None => {}
            FinderEvent::Redraw => self.invalidate(),
            FinderEvent::QueryChanged => {
                self.ff_refresh();
                self.ff_text_schedule();
                self.invalidate();
            }
            FinderEvent::OptsChanged => {
                // Stesse opzioni di Cerca nei file; la ricerca nel testo riparte subito.
                if let Some(p) = &self.ff.popup {
                    self.tf.opts = p.opts();
                }
                self.ff_text_search();
                self.invalidate();
            }
            FinderEvent::Close => {
                self.ff_close();
                self.invalidate();
            }
            FinderEvent::Open(Pick::File(i)) => {
                let origin = self.ff.origins.get(i).cloned();
                self.ff_close();
                if let Some(o) = origin {
                    let path = match o {
                        Origin::Disk(rel) => disk_path(&self.ff.root, &rel),
                        Origin::Doc(p) => p,
                    };
                    if !self.explorer.visible {
                        self.toggle_explorer();
                    }
                    self.explorer.open_doc(&path);
                    self.explorer.request_prompt_window(&path);
                    self.relayout();
                }
                self.invalidate();
            }
            FinderEvent::Open(Pick::Text(i)) => {
                let target = self.ff.texts.targets.get(i).cloned();
                self.ff_close();
                if let Some((path, line, start, end_line, end)) = target {
                    if !self.explorer.visible {
                        self.toggle_explorer();
                    }
                    self.explorer.open_block(&path, line, start, end_line, end);
                    self.relayout();
                }
                self.invalidate();
            }
        }
    }

    /// Con il popup aperto la tastiera è sua (`true`): nemmeno `Ctrl+C`/`Ctrl+V` arrivano
    /// all'editor o al terminale sotto. Gli appunti si gestiscono qui; i tasti con `Ctrl` (non
    /// AltGr) o `Alt` e quelli della lista si mangiano, gli altri danno il carattere in `ff_char`.
    pub(super) fn ff_key_down(&mut self, vk: u16) -> bool {
        let now = self.ff.now_ms();
        let input = if matches!(vk, VK_SHIFT | VK_LSHIFT | VK_RSHIFT) { Input::ShiftDown } else { Input::Other };
        self.ff.double_shift.feed(input, now);
        if self.ff.popup.is_none() {
            return false;
        }
        use crate::entity::keys::{VK_DOWN, VK_END, VK_ESCAPE, VK_HOME, VK_NEXT, VK_PRIOR, VK_RETURN, VK_TAB, VK_UP};
        let m = self.mods;
        // Il Ctrl di AltGr (Ctrl+Alt) scrive caratteri: non è una scorciatoia.
        let ctrl = m.ctrl && !m.alt;
        if ctrl || m.alt || matches!(vk, VK_ESCAPE | VK_RETURN | VK_TAB | VK_UP | VK_DOWN | VK_HOME | VK_END | VK_PRIOR | VK_NEXT) {
            self.eat_char();
        }
        let Some(p) = self.ff.popup.as_mut() else { return false };
        let ev = match vk {
            VK_V if ctrl => p.paste(&clipboard::get_text().unwrap_or_default()),
            VK_C | VK_X if ctrl => match p.selection() {
                Some(s) => {
                    clipboard::set_text(s);
                    if vk == VK_X { p.cut() } else { FinderEvent::None }
                }
                None => FinderEvent::None,
            },
            _ => p.key(vk, ctrl, m.alt, m.shift),
        };
        self.ff_event(ev);
        true
    }

    /// Rilascio di un tasto (per il doppio `Shift`); `true` se ha aperto il popup.
    pub(super) fn ff_key_up(&mut self, vk: u16) -> bool {
        if !matches!(vk, VK_SHIFT | VK_LSHIFT | VK_RSHIFT) {
            return false;
        }
        let now = self.ff.now_ms();
        if self.ff.double_shift.feed(Input::ShiftUp, now) && self.ff.popup.is_none() {
            self.open_file_finder();
            return self.ff.popup.is_some();
        }
        false
    }

    pub(super) fn ff_char(&mut self, c: char) -> bool {
        let Some(p) = self.ff.popup.as_mut() else { return false };
        let ev = p.char(c);
        self.ff_event(ev);
        true
    }

    /// Click: col tasto destro nel campo incolla, altrimenti come il sinistro.
    pub(super) fn ff_mouse_down(&mut self, button: MouseButton, x: f32, y: f32, double: bool) -> bool {
        let now = self.ff.now_ms();
        self.ff.double_shift.feed(Input::Other, now);
        if self.ff.popup.is_none() {
            return false;
        }
        let bounds = self.client_dip();
        let shift = self.mods.shift;
        let Some(p) = self.ff.popup.as_mut() else { return false };
        let ev = if button == MouseButton::Right && p.field_hit(x, y, bounds) {
            p.paste(&clipboard::get_text().unwrap_or_default())
        } else {
            let ev = p.click(x, y, bounds, double, shift);
            if p.dragging() {
                // Comincia una selezione nel campo: il mouse resta al popup anche fuori finestra.
                self.win.capture_mouse();
            }
            ev
        };
        self.ff_event(ev);
        true
    }

    /// Rilascio del tasto sinistro: fine della selezione col mouse nel campo.
    pub(super) fn ff_mouse_up(&mut self) -> bool {
        let Some(p) = self.ff.popup.as_mut() else { return false };
        if p.mouse_up() {
            self.win.release_mouse();
        }
        true
    }

    pub(super) fn ff_mouse_move(&mut self, x: f32, y: f32) -> bool {
        if self.ff.popup.is_none() {
            return false;
        }
        let bounds = self.client_dip();
        if self.ff.popup.as_mut().is_some_and(|p| p.mouse_move(x, y, bounds)) {
            self.invalidate();
        }
        true
    }

    pub(super) fn ff_wheel(&mut self, delta: i32) -> bool {
        let now = self.ff.now_ms();
        self.ff.double_shift.feed(Input::Other, now);
        let Some(p) = self.ff.popup.as_mut() else { return false };
        p.wheel(delta);
        self.invalidate();
        true
    }

    pub(super) fn ff_cursor(&self, x: f32, y: f32) -> Option<CursorKind> {
        let p = self.ff.popup.as_ref()?;
        Some(if p.field_hit(x, y, self.client_dip()) { CursorKind::IBeam } else { CursorKind::Arrow })
    }

    /// `Wake::Index`: durante la scoperta (o la ricarica) l'elenco si ricalcola quando i file pubblicati crescono
    /// (non a ogni risveglio: su 100 000 file ricalcolarlo costa). Vero se è cambiato.
    pub(super) fn ff_index_changed(&mut self) -> bool {
        if self.ff.popup.is_none() || !self.ff.partial {
            return false;
        }
        let snap = self.idx.registry.snapshot(&self.ff.root);
        let same = snap.is_some_and(|s| (s.loading || matches!(s.state, IndexState::Discovering { .. })) && s.files.len() == self.ff.listed);
        if same {
            return false;
        }
        self.ff_refresh();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc(label: &str, is_file: bool) -> DocRef {
        let path = if is_file { PathBuf::from(format!("C:/w/{label}")) } else { PathBuf::from("C:/w/.console1") };
        DocRef { label: label.into(), path, is_file }
    }

    #[test]
    fn disk_path_normalizes_mixed_separators() {
        let root = Path::new(r"W:\acme-shop");
        let p = disk_path(root, "queries/top-customers.sql");
        assert_eq!(p, PathBuf::from(r"W:\acme-shop\queries\top-customers.sql"));
        assert!(!p.to_string_lossy().contains('/'));
        assert_eq!(disk_path(root, "queries\\report/top.sql"), PathBuf::from(r"W:\acme-shop\queries\report\top.sql"));
        assert_eq!(disk_path(root, "a//b/"), PathBuf::from(r"W:\acme-shop\a\b"));
    }

    #[test]
    fn rel_label_handles_separators_and_case() {
        assert_eq!(rel_label(Path::new("C:\\W"), Path::new("c:\\w\\src\\a.rs")).as_deref(), Some("src/a.rs"));
        assert_eq!(rel_label(Path::new("C:/w/"), Path::new("C:/w/a.rs")).as_deref(), Some("a.rs"));
        assert_eq!(rel_label(Path::new("C:/w"), Path::new("C:/wx/a.rs")), None);
        assert_eq!(rel_label(Path::new("C:/w"), Path::new("C:/w")), None);
    }

    #[test]
    fn empty_query_puts_unsaved_first_without_duplicates() {
        let disk = ["a.rs", "src/b.rs", "c.rs"];
        let docs = [doc("Console SQL 1", false), doc("src/b.rs", true)];
        let l = build_list("", &disk, &docs);
        let labels: Vec<_> = l.items.iter().map(|i| i.label.as_str()).collect();
        assert_eq!(labels, ["Console SQL 1", "src/b.rs", "a.rs", "c.rs"]);
        assert!(l.items[0].unsaved && l.items[1].unsaved && !l.items[2].unsaved);
        assert_eq!(l.total, 4);
        assert_eq!(l.origins[1], Origin::Doc(PathBuf::from("C:/w/src/b.rs")));
        assert_eq!(l.origins[2], Origin::Disk("a.rs".into()));
    }

    #[test]
    fn query_filters_and_counts() {
        let disk = ["src/main.rs", "src/lib.rs", "README.md"];
        let l = build_list("main", &disk, &[doc("new/main_x.rs", true)]);
        assert_eq!(l.total, 2);
        assert_eq!(l.items.len(), 2);
        assert!(l.items.iter().any(|i| i.unsaved && i.label == "new/main_x.rs"));
        assert!(build_list("zzz", &disk, &[]).items.is_empty());
    }

    fn found(origin: crate::entity::index::Origin, line: u32, text: &str, start: u32) -> Found {
        let hit = crate::entity::index::Hit { origin, line, start, end: start + 3, line_text: text.into(), line_offset: 0, block_end: None };
        Found { hit, def: None, cfg_test_line: None }
    }

    #[test]
    fn text_hits_grouped_by_file() {
        use crate::entity::index::Origin as O;
        let root = Path::new(r"C:\w");
        let mut t = TextHits::default();
        let console = PathBuf::from(r"C:\w\.console-1");
        t.titles.insert(console.clone(), "Console SQL 1".into());
        t.add(root, &[found(O::Disk("src/a.rs".into()), 3, "    let foo = 1;", 8), found(O::Disk("src/b.rs".into()), 0, "foo", 0)]);
        t.add(root, &[found(O::Disk("src/a.rs".into()), 9, "foo()", 0), found(O::Unsaved(console.clone()), 1, "select foo", 7)]);
        assert_eq!(t.hits, 4);
        let labels: Vec<_> = t.items.iter().map(|i| (i.label.as_str(), i.count, i.unsaved)).collect();
        assert_eq!(labels, [("src/a.rs", 2, false), ("src/b.rs", 1, false), ("Console SQL 1", 1, true)]);
        // Spazi iniziali tolti, occorrenza spostata; si apre la prima occorrenza.
        assert_eq!((t.items[0].line_text.as_str(), t.items[0].span), ("let foo = 1;", (4, 7)));
        assert_eq!(t.targets[0], (PathBuf::from(r"C:\w\src\a.rs"), 3, 8, 3, 11));
        assert_eq!(t.targets[2].0, console);
    }

    #[test]
    fn snippet_hits_open_the_whole_block() {
        use crate::entity::index::Origin as O;
        let root = Path::new(r"C:\w");
        let mut t = TextHits::default();
        let mut a = found(O::Disk("src/a.rs".into()), 4, "    fn a() {", 4);
        a.hit.end = 12;
        a.hit.block_end = Some((6, 1));
        let mut b = a.clone();
        b.hit.line = 20;
        t.add(root, &[a, b]);
        assert_eq!((t.hits, t.items.len(), t.items[0].count), (2, 1, 2), "una voce per file con le occorrenze");
        assert_eq!((t.items[0].line_text.as_str(), t.items[0].span), ("fn a() {", (0, 8)), "prima riga del blocco");
        assert_eq!(t.targets[0], (PathBuf::from(r"C:\w\src\a.rs"), 4, 4, 6, 1), "si apre tutto il blocco");
    }

    #[test]
    fn snippet_hides_the_files() {
        assert!(is_snippet("fn a() {\n    b();\n}"));
        assert!(!is_snippet("  foo\n"), "a capo solo in coda: una riga");
        assert!(!is_snippet("main"));
    }

    #[test]
    fn trim_never_cuts_the_match() {
        assert_eq!(trim_line("  ab", 1, 3), (" ab".to_string(), (0, 2)));
        assert_eq!(trim_line("abc", 0, 3), ("abc".to_string(), (0, 3)));
        assert_eq!(trim_line("\tx", 1, 2), ("x".to_string(), (0, 1)));
    }

    #[test]
    fn worker_delivers_only_the_latest_list() {
        let (tx, rx) = std::sync::mpsc::channel::<Wake>();
        let tx = Mutex::new(tx);
        let w = ListWorker::new(Waker::new(move |k| {
            let _ = tx.lock().unwrap().send(k);
        }))
        .unwrap();
        let files: Vec<crate::entity::index::FileEntry> = (0..20_000)
            .map(|i| crate::entity::index::FileEntry { path: format!("src/mod{i}/file.rs"), mtime: 0, size: 1, lang: crate::entity::text::syntax::Lang::Rust })
            .collect();
        let snap = Arc::new(Snapshot { files: Arc::new(files.into()), ..Snapshot::default() });
        for (round, q) in [(1, "mod1"), (2, "mod19999")] {
            assert!(w.ask(ListReq { round, query: q.into(), snap: Some(snap.clone()), docs: Vec::new() }));
        }
        // Al più un risveglio per la richiesta superata (se era già finita): si guarda l'ultima.
        let mut got = None;
        while got.as_ref().is_none_or(|(r, _): &(u64, List)| *r != 2) {
            assert_eq!(rx.recv_timeout(std::time::Duration::from_secs(20)).unwrap(), Wake::Search);
            if let Some(d) = w.take() {
                got = Some(d);
            }
        }
        let (_, list) = got.unwrap();
        assert_eq!(list.items[0].label, "src/mod19999/file.rs");
        assert_eq!(list.total, 1);
    }

    #[test]
    fn hundred_thousand_files_stay_fast() {
        let owned: Vec<String> = (0..100_000).map(|i| format!("crates/mod{}/src/file_{i}.rs", i % 500)).collect();
        let disk: Vec<&str> = owned.iter().map(String::as_str).collect();
        let t = Instant::now();
        let l = build_list("mod7 file 99", &disk, &[]);
        let ms = t.elapsed().as_millis();
        assert!(!l.items.is_empty() && l.items.len() <= LIMIT);
        eprintln!("build_list su 100.000 file: {ms} ms");
        assert!(ms < 3000);
    }

    #[test]
    fn text_search_uses_the_toggles() {
        let opts = SearchOpts { case_sensitive: true, whole_word: false, regex: true };
        let req = text_request(PathBuf::from(r"C:\w"), "fo+".into(), opts, Vec::new());
        assert_eq!(req.opts, opts);
        assert_eq!((req.query.as_str(), req.filter.as_str(), req.max_hits), ("fo+", "", MAX_TEXT_HITS));
        // Le opzioni del popup arrivano da quelle di Cerca nei file e tornano indietro.
        let p = FileFinder::with_opts(opts);
        assert_eq!(p.opts(), opts);
    }

    #[test]
    fn invalid_regex_message() {
        let e = "regex parse error:\n    (\n    ^\nerror: unclosed group";
        assert_eq!(text_error(e, true), fill("Regex non valida: {}", &["unclosed group"]));
        assert_eq!(text_error("cartella non trovata", false), "cartella non trovata");
        assert_eq!(text_error("", true), fill("Regex non valida: {}", &[""]));
    }
}
