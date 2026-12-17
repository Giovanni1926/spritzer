//! Cerca file (docs/PIANO-RICERCA-E-INDICE.md §5.A): doppio `Shift` (`entity::index::double_shift`)
//! o azione `find-file` aprono `boundary::ui::file_finder`; l'elenco viene dai file dell'indice del
//! workspace attivo (`Snapshot::files`, parziale in *dumb mode*) più i documenti non salvati,
//! ordinato con `entity::index::fuzzy`; `Invio` apre il file nell'editor o attiva la tab.
//!
//! Agganci chiamati da `finder_hooks.rs`. Ondata 3, agente 3b.

use super::App;
use crate::boundary::ui::file_finder::{FileFinder, FinderEvent, FinderItem};
use crate::control::input::CursorKind;
use crate::control::input::MouseButton;
use crate::entity::index::double_shift::{DoubleShift, Input};
use crate::entity::index::fuzzy;
use std::path::{Path, PathBuf};
use std::time::Instant;

/// Voci mostrate al più.
const LIMIT: usize = 100;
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
    /// L'ultimo elenco era parziale (indice in *dumb mode*).
    partial: bool,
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
        let partial = snap.as_ref().is_none_or(|s| s.state.is_dumb());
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
        self.invalidate();
    }

    fn ff_event(&mut self, ev: FinderEvent) {
        match ev {
            FinderEvent::None => {}
            FinderEvent::Redraw => self.invalidate(),
            FinderEvent::QueryChanged => {
                self.ff_refresh();
                self.invalidate();
            }
            FinderEvent::Close => {
                self.ff.popup = None;
                self.invalidate();
            }
            FinderEvent::Open(i) => {
                let origin = self.ff.origins.get(i).cloned();
                self.ff.popup = None;
                if let Some(o) = origin {
                    let path = match o {
                        Origin::Disk(rel) => self.ff.root.join(rel),
                        Origin::Doc(p) => p,
                    };
                    if !self.explorer.visible {
                        self.toggle_explorer();
                    }
                    self.explorer.open_file(&path);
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
        use crate::entity::keys::{VK_DOWN, VK_END, VK_ESCAPE, VK_HOME, VK_NEXT, VK_PRIOR, VK_RETURN, VK_UP};
        let (ctrl, shift) = (self.mods.ctrl, self.mods.shift);
        let ev = self.ff.popup.as_mut().map(|p| p.key(vk, ctrl, shift)).unwrap_or(FinderEvent::None);
        if matches!(vk, VK_ESCAPE | VK_RETURN | VK_UP | VK_DOWN | VK_HOME | VK_END | VK_PRIOR | VK_NEXT) {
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
