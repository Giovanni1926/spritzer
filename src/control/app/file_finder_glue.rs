//! Cerca (docs/PIANO-RICERCA-E-INDICE.md §5.A): doppio `Shift` (`entity::index::double_shift`)
//! o azione `find-file` aprono `boundary::ui::file_finder`, una lista in due sezioni:
//! - **file**: dai file dell'indice del workspace attivo (`Snapshot::files`, parziale finché la
//!   scoperta è in corso) più i documenti non salvati, ordinati con `entity::index::fuzzy`;
//! - **testo nei file**: da [`MIN_TEXT`] caratteri parte anche una ricerca nel testo
//!   (`IndexRegistry::search`, sottostringa senza distinguere le maiuscole, file non salvati
//!   compresi) i cui risultati arrivano con `Wake::Search` e si raggruppano per file (occorrenze
//!   e prima riga trovata).
//!
//! `Invio` apre il file nell'editor (o attiva la tab); dal testo, alla prima occorrenza.
//!
//! Agganci chiamati da `finder_hooks.rs`. Ondata 3, agente 3b.

use super::App;
use crate::boundary::system::index::{Found, SearchHandle, SearchRequest};
use crate::boundary::ui::file_finder::{FileFinder, FinderEvent, FinderItem, Pick, TextItem, TextState};
use crate::boundary::ui::text_finder::hit_span;
use crate::control::input::CursorKind;
use crate::control::input::MouseButton;
use crate::entity::index::double_shift::{DoubleShift, Input};
use crate::entity::index::{IndexState, SearchOpts};
use crate::entity::index::fuzzy;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Instant;

/// Voci mostrate al più.
const LIMIT: usize = 100;
/// Caratteri minimi per cercare anche nel testo: con meno non ci sono trigrammi e si
/// leggerebbero tutti i file del workspace.
pub(super) const MIN_TEXT: usize = 3;
/// Tetto alle occorrenze della ricerca nel testo.
const MAX_TEXT_HITS: usize = 2_000;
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
    /// Per ogni voce: file e prima occorrenza (riga, inizio, fine in byte della riga intera).
    pub targets: Vec<(PathBuf, usize, usize, usize)>,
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
                crate::entity::index::Origin::Disk(rel) => (root.join(rel.replace('/', "\\")), rel.clone(), false),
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
            self.targets.push((path, hit.line as usize, hit.start as usize, hit.end as usize));
        }
    }
}

/// Riga senza gli spazi iniziali (mai dentro l'occorrenza `a..b`), con l'occorrenza spostata.
fn trim_line(line: &str, a: usize, b: usize) -> (String, (u32, u32)) {
    let cut = (line.len() - line.trim_start().len()).min(a);
    (line[cut..].to_string(), ((a - cut) as u32, (b.max(a) - cut) as u32))
}

/// Elenco calcolato.
#[derive(Debug, Default)]
pub(super) struct List {
    pub items: Vec<FinderItem>,
    pub origins: Vec<Origin>,
    pub total: usize,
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

/// Scarto veloce come in `fuzzy::rank` (sottosequenza, senza distinguere le maiuscole).
fn passes(token: &str, path: &str) -> bool {
    let mut it = path.chars().flat_map(char::to_lowercase);
    token.chars().flat_map(char::to_lowercase).all(|c| it.any(|p| p == c))
}

/// Costruisce l'elenco: i documenti non salvati prima (con query vuota restano in cima), poi i file
/// dell'indice senza i doppioni dei file modificati (che compaiono marcati `unsaved`). Il totale è
/// il numero di candidati che passano lo scarto veloce per sottosequenza: può superare di poco le
/// voci davvero punteggiate, ma costa meno della classifica stessa.
pub(super) fn build_list(query: &str, disk: &[&str], docs: &[DocRef]) -> List {
    let n_docs = docs.len();
    let mut cands: Vec<&str> = Vec::with_capacity(disk.len() + n_docs);
    cands.extend(docs.iter().map(|d| d.label.as_str()));
    for p in disk {
        if docs.iter().any(|d| d.is_file && d.label.eq_ignore_ascii_case(p)) {
            continue;
        }
        cands.push(p);
    }
    let empty = query.split_whitespace().next().is_none();
    let total = if empty { cands.len() } else { cands.iter().filter(|p| query.split_whitespace().all(|t| passes(t, p))).count() };
    let mut out = List { total, ..List::default() };
    for m in fuzzy::rank(query, cands.iter().copied(), LIMIT) {
        let i = m.index as usize;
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
        // Parziale solo durante la scoperta: durante la costruzione l'elenco dei file è già
        // completo (e ricalcolarlo a ogni avanzamento riporterebbe la scelta in cima).
        let partial = snap.as_ref().is_none_or(|s| matches!(s.state, IndexState::Discovering { .. }));
        let disk: Vec<&str> = snap.as_ref().map(|s| s.files.iter().map(|f| f.path.as_str()).collect()).unwrap_or_default();
        let list = build_list(&query, &disk, &docs);
        self.ff.origins = list.origins;
        self.ff.partial = partial;
        if let Some(p) = self.ff.popup.as_mut() {
            p.set_items(list.items, list.total, partial);
        }
    }

    pub(super) fn open_file_finder(&mut self) {
        if self.menu.is_some() || self.launcher.is_some() || self.settings.is_some() {
            return;
        }
        self.ff.root = PathBuf::from(self.tabs[self.active].cwd.clone());
        self.ff.popup = Some(FileFinder::new());
        self.ff_refresh();
        self.ff_text_search();
        self.invalidate();
    }

    /// Chiude il popup e annulla la ricerca nel testo.
    pub(super) fn ff_close(&mut self) {
        self.ff.popup = None;
        self.ff.handle = None;
        self.ff.texts = TextHits::default();
    }

    /// Annulla la ricerca nel testo in corso e, con almeno [`MIN_TEXT`] caratteri, ne avvia una
    /// nuova sulla query del popup (sottostringa senza distinguere le maiuscole).
    fn ff_text_search(&mut self) {
        self.ff.handle = None;
        self.ff.texts = TextHits::default();
        let Some(query) = self.ff.popup.as_ref().map(|p| p.query().trim().to_string()) else { return };
        let root = self.ff.root.clone();
        let state = if query.chars().count() < MIN_TEXT || root.as_os_str().is_empty() {
            TextState::Off
        } else {
            let unsaved = self.explorer.unsaved_docs(&root);
            self.ff.texts.titles = unsaved.iter().filter(|d| !d.title.is_empty()).map(|d| (d.path.clone(), d.title.clone())).collect();
            let req = SearchRequest { root, query, opts: SearchOpts::default(), filter: String::new(), unsaved, max_hits: MAX_TEXT_HITS };
            self.ff.handle = Some(self.idx.registry.search(req));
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
        let state = match b.error {
            Some(e) => TextState::Error(e),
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
                        Origin::Disk(rel) => self.ff.root.join(rel),
                        Origin::Doc(p) => p,
                    };
                    if !self.explorer.visible {
                        self.toggle_explorer();
                    }
                    self.explorer.open_doc(&path);
                    self.relayout();
                }
                self.invalidate();
            }
            FinderEvent::Open(Pick::Text(i)) => {
                let target = self.ff.texts.targets.get(i).cloned();
                self.ff_close();
                if let Some((path, line, start, end)) = target {
                    if !self.explorer.visible {
                        self.toggle_explorer();
                    }
                    self.explorer.open_at(&path, line, start, end);
                    self.relayout();
                }
                self.invalidate();
            }
        }
    }

    pub(super) fn ff_key_down(&mut self, vk: u16) -> bool {
        let now = self.ff.now_ms();
        let input = if matches!(vk, VK_SHIFT | VK_LSHIFT | VK_RSHIFT) { Input::ShiftDown } else { Input::Other };
        self.ff.double_shift.feed(input, now);
        if self.ff.popup.is_none() {
            return false;
        }
        use crate::entity::keys::{VK_DOWN, VK_END, VK_ESCAPE, VK_HOME, VK_NEXT, VK_PRIOR, VK_RETURN, VK_TAB, VK_UP};
        let (ctrl, shift) = (self.mods.ctrl, self.mods.shift);
        let ev = self.ff.popup.as_mut().map(|p| p.key(vk, ctrl, shift)).unwrap_or(FinderEvent::None);
        if matches!(vk, VK_ESCAPE | VK_RETURN | VK_TAB | VK_UP | VK_DOWN | VK_HOME | VK_END | VK_PRIOR | VK_NEXT) {
            self.eat_char();
        }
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

    pub(super) fn ff_mouse_down(&mut self, _button: MouseButton, x: f32, y: f32, double: bool) -> bool {
        let now = self.ff.now_ms();
        self.ff.double_shift.feed(Input::Other, now);
        if self.ff.popup.is_none() {
            return false;
        }
        let bounds = self.client_dip();
        let ev = self.ff.popup.as_mut().map(|p| p.click(x, y, bounds, double)).unwrap_or(FinderEvent::None);
        self.ff_event(ev);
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

    pub(super) fn ff_cursor(&self, _x: f32, _y: f32) -> Option<CursorKind> {
        self.ff.popup.as_ref().map(|_| CursorKind::Arrow)
    }

    /// Nuovi file nell'indice (`Wake::Index`): elenco da ricalcolare se il popup è aperto.
    pub(super) fn ff_index_changed(&mut self) {
        if self.ff.popup.is_some() && self.ff.partial {
            self.ff_refresh();
            self.invalidate();
        }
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
        let hit = crate::entity::index::Hit { origin, line, start, end: start + 3, line_text: text.into(), line_offset: 0 };
        Found { hit, def: None }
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
        assert_eq!(t.targets[0], (PathBuf::from(r"C:\w\src\a.rs"), 3, 8, 11));
        assert_eq!(t.targets[2].0, console);
    }

    #[test]
    fn trim_never_cuts_the_match() {
        assert_eq!(trim_line("  ab", 1, 3), (" ab".to_string(), (0, 2)));
        assert_eq!(trim_line("abc", 0, 3), ("abc".to_string(), (0, 3)));
        assert_eq!(trim_line("\tx", 1, 2), ("x".to_string(), (0, 1)));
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
}
