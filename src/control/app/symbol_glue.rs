//! `Ctrl+Click` sui simboli nell'editor (docs/studi/PIANO-RICERCA-E-INDICE.md §5.C): con `Ctrl` premuto
//! l'identificatore di codice sotto il mouse si sottolinea (`boundary/ui/explorer/symbol_link.rs`,
//! accanto al link delle tabelle SQL che ha la precedenza); al click su un uso si salta alla
//! definizione (una) o si apre `boundary::ui::explorer::symbol_popup` (più definizioni); sulla
//! definizione, o se non se ne trova nessuna, si apre il popup degli usage. Ricerca con
//! `IndexRegistry::symbols` nel workspace attivo, documenti non salvati inclusi, risultati con
//! `Wake::Search`.
//!
//! I risultati arrivano in streaming e non ordinati: per scegliere fra salto e popup delle
//! definizioni si aspetta la fine della ricerca. Il popup «ricerca…» delle definizioni compare
//! solo se la ricerca dura più di [`SHOW_AFTER`] (di solito finisce prima e si salta senza
//! lampi); quello degli usage subito, perché un popup ci sarà comunque. Gli usage arrivano in
//! coda mentre la ricerca va avanti e a fine ricerca si riordinano.
//!
//! Agganci chiamati da `finder_hooks.rs` (il click arriva qui **prima** dell'explorer). Ondata 3,
//! agente 3d.

use super::App;
use crate::boundary::system::index::{Batch, Found, SearchHandle, SymbolQuery, SymbolRequest};
use crate::boundary::ui::explorer::SymbolClick;
use crate::boundary::ui::explorer::symbol_popup::{SymbolPopup, SymbolPopupEvent};
use crate::control::input::{CursorKind, MouseButton};
use crate::entity::index::{CTX_DEF, Origin, symbols};
use crate::entity::keys::VK_ESCAPE;
use crate::entity::text::syntax::Lang;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// Il popup delle definizioni compare solo se la ricerca dura più di così.
const SHOW_AFTER: Duration = Duration::from_millis(150);
/// Tetti ai risultati.
const MAX_DEFS: usize = 500;
const MAX_USAGES: usize = 5000;

#[derive(Default)]
pub(super) struct SymbolUi {
    pub popup: Option<SymbolPopup>,
    pub handle: Option<SearchHandle>,
    /// Ricerca in corso.
    pending: Option<Pending>,
    /// Cartella del workspace dei risultati nel popup (per i percorsi `Origin::Disk`).
    root: PathBuf,
}

/// Ricerca in corso: il click che l'ha avviata e i risultati arrivati finora.
struct Pending {
    click: SymbolClick,
    what: SymbolQuery,
    found: Vec<Found>,
    since: Instant,
}

// ---------------------------------------------------------------------------------------------
// Logica pura
// ---------------------------------------------------------------------------------------------

/// Percorso per confronti: minuscolo, separatori `\` (Windows non distingue le maiuscole).
fn norm(p: &Path) -> String {
    p.to_string_lossy().replace('/', "\\").to_lowercase()
}

/// Percorso del file di un risultato.
fn origin_path(root: &Path, o: &Origin) -> PathBuf {
    match o {
        Origin::Disk(rel) => root.join(rel.replace('/', "\\")),
        Origin::Unsaved(p) => p.clone(),
    }
}

/// Il nome che inizia al byte `start` della riga `line` del testo è una definizione. Si estrae
/// il documento intero (lineare: va bene al click), perché lo stato del lexer dipende dalle
/// righe prima.
fn is_definition_at(lang: Lang, text: &str, line: usize, start: usize) -> bool {
    symbols::extract(lang, text).iter().any(|t| t.ctx & CTX_DEF != 0 && t.line as usize == line && t.col as usize == start)
}

/// Ordina i risultati: prima quelli nel file `first` (se dato), poi per percorso, riga e colonna.
fn sort_found(root: &Path, found: &mut [Found], first: Option<&Path>) {
    let first = first.map(norm);
    found.sort_by_cached_key(|f| {
        let p = norm(&origin_path(root, &f.hit.origin));
        (first.as_deref() != Some(p.as_str()), p, f.hit.line, f.hit.start)
    });
}

/// Toglie l'occorrenza `(path, line, start)` (la definizione cliccata) dagli usage.
fn without(root: &Path, found: &mut Vec<Found>, path: &Path, line: usize, start: usize) {
    let p = norm(path);
    found.retain(|f| !(f.hit.line as usize == line && f.hit.start as usize == start && norm(&origin_path(root, &f.hit.origin)) == p));
}

/// Cosa fare a fine ricerca delle definizioni.
#[derive(Debug, PartialEq, Eq)]
enum Step {
    /// Una sola: si salta lì.
    Jump(Found),
    /// Più di una: popup con l'elenco ordinato.
    Popup(Vec<Found>),
    /// Nessuna: si cercano gli usage.
    Usages,
}

fn after_definitions(root: &Path, mut found: Vec<Found>, here: &Path) -> Step {
    match found.len() {
        0 => Step::Usages,
        1 => Step::Jump(found.pop().expect("uno")),
        _ => {
            sort_found(root, &mut found, Some(here));
            Step::Popup(found)
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Agganci
// ---------------------------------------------------------------------------------------------

impl App {
    fn sym_close(&mut self) {
        self.sym.popup = None;
        self.sym.handle = None;
        self.sym.pending = None;
    }

    pub(super) fn sym_key_down(&mut self, vk: u16) -> bool {
        let Some(p) = self.sym.popup.as_mut() else {
            // Ricerca delle definizioni ancora senza popup: `Esc` la annulla.
            if vk == VK_ESCAPE && self.sym.pending.is_some() {
                self.sym_close();
                return true;
            }
            return false;
        };
        let ev = if vk == VK_ESCAPE { SymbolPopupEvent::Close } else { p.key(vk) };
        self.sym_popup_event(ev);
        true
    }

    fn sym_popup_event(&mut self, ev: SymbolPopupEvent) {
        match ev {
            SymbolPopupEvent::None => return,
            SymbolPopupEvent::Redraw => {}
            SymbolPopupEvent::Close => self.sym_close(),
            SymbolPopupEvent::Open(i) => {
                let f = self.sym.popup.as_ref().and_then(|p| p.found().get(i).cloned());
                self.sym_close();
                if let Some(f) = f {
                    let root = self.sym.root.clone();
                    self.sym_open(&root, &f);
                }
            }
        }
        self.invalidate();
    }

    /// Apre il file del risultato alla riga e ai byte giusti (mostrando l'explorer se nascosto).
    fn sym_open(&mut self, root: &Path, f: &Found) {
        if !self.explorer.visible {
            self.toggle_explorer();
        }
        let path = origin_path(root, &f.hit.origin);
        self.explorer.open_at(&path, f.hit.line as usize, f.hit.start as usize, f.hit.end as usize);
        self.relayout();
    }

    /// Click (anche `Ctrl+Click` nell'editor, prima che lo riceva l'explorer).
    pub(super) fn sym_mouse_down(&mut self, button: MouseButton, x: f32, y: f32, double: bool) -> bool {
        if self.sym.popup.is_some() {
            let bounds = self.client_dip();
            let ev = match self.sym.popup.as_mut() {
                Some(p) if button == MouseButton::Left => p.click(x, y, bounds, double),
                Some(p) if p.rect(bounds).contains(x, y) => SymbolPopupEvent::None,
                _ => SymbolPopupEvent::Close,
            };
            self.sym_popup_event(ev);
            return true;
        }
        let m = self.mods;
        if button != MouseButton::Left || !m.ctrl || m.shift || m.alt || self.settings.is_some() || self.launcher.is_some() {
            return false;
        }
        let Some(click) = self.explorer.symbol_click(x, y) else { return false };
        // Il secondo click di un doppio click non riparte (la ricerca l'ha avviata il primo).
        if double {
            return true;
        }
        let cwd = self.tabs.get(self.active).map(|t| t.cwd.clone()).unwrap_or_default();
        let root = if cwd.is_empty() { click.path.parent().map(Path::to_path_buf).unwrap_or_default() } else { PathBuf::from(cwd) };
        let what = if is_definition_at(click.lang, &click.text, click.line, click.start) { SymbolQuery::Usages } else { SymbolQuery::Definitions };
        self.sym_query(root, click, what);
        self.invalidate();
        true
    }

    /// Avvia la ricerca (annullando quella di prima).
    fn sym_query(&mut self, root: PathBuf, click: SymbolClick, what: SymbolQuery) {
        let unsaved = self.explorer.unsaved_docs(&root);
        let max_hits = if what == SymbolQuery::Definitions { MAX_DEFS } else { MAX_USAGES };
        let req = SymbolRequest { root: root.clone(), name: click.name.clone(), what, unsaved, max_hits };
        self.sym.handle = Some(self.idx.registry.symbols(req));
        self.sym.popup = (what == SymbolQuery::Usages).then(|| SymbolPopup::new(click.name.clone(), what, click.anchor));
        self.sym.root = root;
        self.sym.pending = Some(Pending { click, what, found: Vec::new(), since: Instant::now() });
    }

    /// Movimento (popup e sottolineatura con `Ctrl`).
    pub(super) fn sym_mouse_move(&mut self, x: f32, y: f32) -> bool {
        if self.sym.popup.is_some() {
            let bounds = self.client_dip();
            if self.sym.popup.as_mut().is_some_and(|p| p.mouse_move(x, y, bounds)) {
                self.invalidate();
            }
            return true;
        }
        let ctrl = self.mods.ctrl && self.settings.is_none() && self.menu.is_none();
        if self.explorer.symbol_link_update(ctrl, Some((x, y))) {
            self.invalidate();
        }
        false
    }

    pub(super) fn sym_wheel(&mut self, delta: i32) -> bool {
        let Some(p) = self.sym.popup.as_mut() else { return false };
        p.wheel(delta);
        self.invalidate();
        true
    }

    pub(super) fn sym_cursor(&self, x: f32, y: f32) -> Option<CursorKind> {
        if self.sym.popup.is_some() {
            return Some(CursorKind::Arrow);
        }
        self.explorer.symbol_link_cursor(x, y).then_some(CursorKind::Hand)
    }

    /// `Ctrl` premuto o rilasciato: `true` se la sottolineatura cambia.
    pub(super) fn sym_ctrl_changed(&mut self) -> bool {
        let ctrl = self.mods.ctrl && self.settings.is_none() && self.menu.is_none();
        self.explorer.symbol_link_update(ctrl, None)
    }

    /// `Wake::Search`: risultati nuovi.
    pub(super) fn sym_search_wake(&mut self) {
        let Some(h) = self.sym.handle.as_ref() else {
            self.sym.pending = None;
            return;
        };
        let mut b = h.take();
        let Some(p) = self.sym.pending.as_mut() else {
            self.sym.handle = None;
            return;
        };
        let root = self.sym.root.clone();
        let mut fresh = std::mem::take(&mut b.found);
        if p.what == SymbolQuery::Usages {
            without(&root, &mut fresh, &p.click.path, p.click.line, p.click.start);
        }
        p.found.extend(fresh.iter().cloned());
        if !b.done {
            match self.sym.popup.as_mut() {
                Some(pop) => pop.push(Batch { found: fresh, ..b }),
                None if p.since.elapsed() >= SHOW_AFTER => {
                    let mut pop = SymbolPopup::new(p.click.name.clone(), p.what, p.click.anchor);
                    pop.push(Batch { found: p.found.clone(), ..b });
                    self.sym.popup = Some(pop);
                }
                None => {}
            }
            return;
        }
        let Some(p) = self.sym.pending.take() else { return };
        self.sym.handle = None;
        let popup = |found: Vec<Found>, b: Batch| {
            let mut pop = SymbolPopup::new(p.click.name.clone(), p.what, p.click.anchor);
            pop.push(Batch { found, ..b });
            Some(pop)
        };
        if p.what == SymbolQuery::Usages || b.error.is_some() {
            // Fine degli usage (o errore): l'elenco completo, ordinato per percorso e riga.
            let mut all = p.found.clone();
            sort_found(&root, &mut all, None);
            self.sym.popup = popup(all, b);
            return;
        }
        match after_definitions(&root, p.found.clone(), &p.click.path) {
            Step::Jump(f) => {
                self.sym.popup = None;
                self.sym_open(&root, &f);
            }
            Step::Popup(v) => self.sym.popup = popup(v, b),
            Step::Usages => self.sym_query(root, p.click, SymbolQuery::Usages),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::index::Hit;

    fn found(origin: Origin, line: u32, start: u32) -> Found {
        let hit = Hit { origin, line, start, end: start + 3, line_text: String::new(), line_offset: 0, block_end: None };
        Found { hit, def: None, cfg_test_line: None }
    }

    fn disk(rel: &str, line: u32, start: u32) -> Found {
        found(Origin::Disk(rel.into()), line, start)
    }

    fn keys(v: &[Found]) -> Vec<(String, u32)> {
        v.iter()
            .map(|f| {
                let o = match &f.hit.origin {
                    Origin::Disk(p) => p.clone(),
                    Origin::Unsaved(p) => p.to_string_lossy().into_owned(),
                };
                (o, f.hit.line)
            })
            .collect()
    }

    #[test]
    fn definizione_al_punto() {
        let src = "fn foo() {}\nfn main() { foo(); }\n";
        assert!(is_definition_at(Lang::Rust, src, 0, 3), "nome dopo `fn`");
        assert!(!is_definition_at(Lang::Rust, src, 1, 12), "chiamata");
        assert!(!is_definition_at(Lang::Rust, src, 0, 0), "parola chiave");
        // Stesso nome definito e usato nella stessa riga: conta la colonna.
        let src = "struct Foo { next: Foo }\n";
        assert!(is_definition_at(Lang::Rust, src, 0, 7));
        assert!(!is_definition_at(Lang::Rust, src, 0, 19));
        // Commento su più righe prima: lo stato del lexer passa da una riga all'altra.
        let src = "/* fn finto\n*/ fn vero() {}\n";
        assert!(is_definition_at(Lang::Rust, src, 1, 6));
        assert!(!is_definition_at(Lang::Rust, src, 0, 6));
        let sql = "CREATE TABLE clienti (id int);\nselect * from clienti;\n";
        assert!(is_definition_at(Lang::Sql, sql, 0, 13));
        assert!(!is_definition_at(Lang::Sql, sql, 1, 14));
    }

    #[test]
    fn salto_popup_o_usage() {
        let root = Path::new(r"C:\ws");
        let here = Path::new(r"C:\ws\src\main.rs");
        assert_eq!(after_definitions(root, Vec::new(), here), Step::Usages);
        let one = disk("src/lib.rs", 4, 3);
        assert_eq!(after_definitions(root, vec![one.clone()], here), Step::Jump(one));
        let v = vec![disk("src/z.rs", 1, 0), disk("src/main.rs", 9, 0), disk("src/a.rs", 2, 0), disk("src/main.rs", 3, 0)];
        let Step::Popup(v) = after_definitions(root, v, here) else { panic!("popup") };
        let want = [("src/main.rs", 3), ("src/main.rs", 9), ("src/a.rs", 2), ("src/z.rs", 1)];
        assert_eq!(keys(&v), want.iter().map(|(p, l)| (p.to_string(), *l)).collect::<Vec<_>>(), "stesso file prima, poi percorso e riga");
    }

    #[test]
    fn ordine_degli_usage_con_non_salvati() {
        let root = Path::new(r"C:\ws");
        let mut v = vec![
            found(Origin::Unsaved(PathBuf::from(r"C:\ws\src\b.rs")), 7, 0),
            disk("src/b.rs", 2, 5),
            disk("src/b.rs", 2, 1),
            disk("src/A.rs", 10, 0),
        ];
        sort_found(root, &mut v, None);
        let got: Vec<(u32, u32)> = v.iter().map(|f| (f.hit.line, f.hit.start)).collect();
        assert_eq!(got, vec![(10, 0), (2, 1), (2, 5), (7, 0)], "maiuscole ignorate, poi riga e colonna");
    }

    #[test]
    fn usage_senza_la_definizione_cliccata() {
        let root = Path::new(r"C:\ws");
        let mut v = vec![disk("src/lib.rs", 0, 3), disk("src/lib.rs", 5, 3), disk("src/main.rs", 0, 3)];
        without(root, &mut v, Path::new(r"c:\WS\src\lib.rs"), 0, 3);
        assert_eq!(keys(&v), vec![("src/lib.rs".to_string(), 5), ("src/main.rs".to_string(), 0)]);
        let mut v = vec![found(Origin::Unsaved(PathBuf::from(r"C:\ws\nuovo.rs")), 1, 2)];
        without(root, &mut v, Path::new(r"C:\ws\nuovo.rs"), 1, 2);
        assert!(v.is_empty(), "anche nei documenti non salvati");
    }
}
