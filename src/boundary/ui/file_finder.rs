//! Popup centrato «Cerca file» (doppio `Shift` o `find-file`, docs/PIANO-RICERCA-E-INDICE.md
//! §5.A.3), sul modello di `launcher.rs`: campo di ricerca, elenco con icona del tipo di file, nome
//! con i caratteri trovati evidenziati, cartella attenuata, etichetta «non salvato» per i
//! documenti senza file o modificati, contatore in basso e nota «indicizzazione…» mentre l'elenco
//! è ancora parziale. `↑`/`↓`/PgSu/PgGiù scelgono, `Invio` o doppio click aprono, `Esc` chiude.
//!
//! Solo disegno e input: i risultati li calcola chi lo usa (`control/app/file_finder_glue.rs`).
//! Ondata 1, agente 1g.

#![allow(dead_code)]

use crate::boundary::platform::gfx::{Draw, hex};
use crate::boundary::ui::icons::{DocGlyph, doc_glyph, doc_glyph_color};
use crate::entity::keys::{VK_DOWN, VK_END, VK_ESCAPE, VK_HOME, VK_NEXT, VK_PRIOR, VK_RETURN, VK_UP};
use crate::entity::layout::Rect;
use crate::entity::theme::Theme;

const VK_BACK: u16 = 0x08;
const MAX_W: f32 = 720.0;
const ROW_H: f32 = 28.0;
const SEARCH_H: f32 = 48.0;
const FOOTER_H: f32 = 30.0;
const MAX_ROWS: usize = 12;
/// Larghezza del pulsante ✕ a destra del campo di ricerca.
const CLOSE_W: f32 = 30.0;

/// Voce dell'elenco.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FinderItem {
    /// Percorso relativo al workspace (`/`), o titolo per i documenti senza file.
    pub label: String,
    /// Documento non salvato (modificato o senza file).
    pub unsaved: bool,
    /// Byte di `label` da evidenziare (crescenti).
    pub positions: Vec<u32>,
}

/// Esito di un evento.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FinderEvent {
    None,
    /// Solo da ridisegnare.
    Redraw,
    /// Testo cambiato: ricalcolare l'elenco (`set_items`).
    QueryChanged,
    /// Aprire la voce con questo indice in `items`.
    Open(usize),
    Close,
}

#[derive(Default)]
pub struct FileFinder {
    query: String,
    items: Vec<FinderItem>,
    /// Voci che corrispondono in tutto (l'elenco ne mostra al più ~100).
    total: usize,
    /// L'elenco dei file è ancora incompleto (*dumb mode*).
    partial: bool,
    sel: usize,
    scroll: usize,
    hover: Option<usize>,
}

/// Divide `name` (che inizia al byte `offset` di `label`) in tratti (testo, evidenziato).
fn runs(name: &str, offset: usize, positions: &[u32]) -> Vec<(String, bool)> {
    let mut out: Vec<(String, bool)> = Vec::new();
    for (i, ch) in name.char_indices() {
        let hit = positions.contains(&((offset + i) as u32));
        match out.last_mut() {
            Some((s, h)) if *h == hit => s.push(ch),
            _ => out.push((ch.to_string(), hit)),
        }
    }
    out
}

/// Segno del tipo di file dall'estensione.
fn glyph_for(name: &str) -> DocGlyph {
    let ext = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    match ext.as_str() {
        "md" | "markdown" => DocGlyph::Markdown,
        "http" | "rest" => DocGlyph::Http,
        "sql" => DocGlyph::Sql,
        "png" | "jpg" | "jpeg" | "gif" | "bmp" | "webp" | "ico" | "svg" => DocGlyph::Image,
        "diff" | "patch" => DocGlyph::Diff,
        _ => DocGlyph::Text,
    }
}

/// Elimina l'ultima parola (e gli spazi che la precedono) di `s`.
fn pop_word(s: &mut String) {
    while s.ends_with(char::is_whitespace) {
        s.pop();
    }
    while s.chars().last().is_some_and(|c| !c.is_whitespace()) {
        s.pop();
    }
}

impl FileFinder {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn query(&self) -> &str {
        &self.query
    }

    /// Nuovo elenco (la scelta torna in cima se l'elenco è cambiato).
    pub fn set_items(&mut self, items: Vec<FinderItem>, total: usize, partial: bool) {
        self.items = items;
        self.total = total;
        self.partial = partial;
        self.sel = 0;
        self.scroll = 0;
        self.hover = None;
    }

    pub fn char(&mut self, c: char) -> FinderEvent {
        if c.is_control() {
            return FinderEvent::None;
        }
        self.query.push(c);
        FinderEvent::QueryChanged
    }

    fn rows(&self) -> usize {
        self.items.len().clamp(1, MAX_ROWS)
    }

    fn scroll_to_sel(&mut self) {
        if self.sel < self.scroll {
            self.scroll = self.sel;
        } else if self.sel >= self.scroll + MAX_ROWS {
            self.scroll = self.sel + 1 - MAX_ROWS;
        }
    }

    /// Tasto (Esc, Invio, frecce, PgSu/PgGiù, Home/Fine, Backspace, Ctrl+Backspace).
    pub fn key(&mut self, vk: u16, ctrl: bool, _shift: bool) -> FinderEvent {
        let n = self.items.len();
        match vk {
            VK_ESCAPE => return FinderEvent::Close,
            VK_RETURN => {
                return if self.sel < n { FinderEvent::Open(self.sel) } else { FinderEvent::None };
            }
            VK_BACK => {
                if self.query.is_empty() {
                    return FinderEvent::None;
                }
                if ctrl {
                    pop_word(&mut self.query);
                } else {
                    self.query.pop();
                }
                return FinderEvent::QueryChanged;
            }
            VK_UP | VK_DOWN | VK_HOME | VK_END | VK_PRIOR | VK_NEXT if n > 0 => {
                self.sel = match vk {
                    VK_HOME => 0,
                    VK_END => n - 1,
                    VK_DOWN => (self.sel + 1) % n,
                    VK_UP => (self.sel + n - 1) % n,
                    VK_NEXT => (self.sel + MAX_ROWS).min(n - 1),
                    _ => self.sel.saturating_sub(MAX_ROWS),
                };
                self.scroll_to_sel();
                return FinderEvent::Redraw;
            }
            _ => {}
        }
        FinderEvent::None
    }

    /// Rettangolo del popup nella finestra `bounds` (DIP).
    pub fn rect(&self, bounds: (f32, f32)) -> Rect {
        let w = MAX_W.min(bounds.0 * 0.8).max(200.0).min(bounds.0);
        let h = SEARCH_H + self.rows() as f32 * ROW_H + 8.0 + FOOTER_H;
        let y = (bounds.1 * 0.15).min((bounds.1 - h).max(0.0)).max(10.0);
        Rect::new((bounds.0 - w) / 2.0, y, w, h)
    }

    fn close_rect(&self, bounds: (f32, f32)) -> Rect {
        let r = self.rect(bounds);
        Rect::new(r.x + r.w - 10.0 - CLOSE_W, r.y + 10.0, CLOSE_W, SEARCH_H - 18.0)
    }

    /// Indice in `items` della riga sotto (x, y).
    fn row_at(&self, x: f32, y: f32, bounds: (f32, f32)) -> Option<usize> {
        let r = self.rect(bounds);
        let top = r.y + SEARCH_H;
        if !r.contains(x, y) || y < top {
            return None;
        }
        let k = ((y - top) / ROW_H) as usize;
        (k < self.rows()).then_some(self.scroll + k).filter(|&i| i < self.items.len())
    }

    pub fn mouse_move(&mut self, x: f32, y: f32, bounds: (f32, f32)) -> bool {
        let h = self.row_at(x, y, bounds);
        if h != self.hover {
            self.hover = h;
            return true;
        }
        false
    }

    /// Click (fuori dal popup = `Close`).
    pub fn click(&mut self, x: f32, y: f32, bounds: (f32, f32), double: bool) -> FinderEvent {
        if !self.rect(bounds).contains(x, y) || self.close_rect(bounds).contains(x, y) {
            return FinderEvent::Close;
        }
        match self.row_at(x, y, bounds) {
            Some(i) if double || i == self.sel => FinderEvent::Open(i),
            Some(i) => {
                self.sel = i;
                FinderEvent::Redraw
            }
            None => FinderEvent::None,
        }
    }

    pub fn wheel(&mut self, delta: i32) {
        let max = self.items.len().saturating_sub(MAX_ROWS);
        self.scroll = if delta > 0 { self.scroll.saturating_sub(3) } else { (self.scroll + 3).min(max) };
        self.hover = None;
    }

    pub fn draw(&self, d: &mut Draw, t: &Theme, bounds: (f32, f32)) {
        super::veil(d, t, bounds.0, bounds.1, 0.5);
        let r = self.rect(bounds);
        super::drop_shadow(d, r, 4.0);
        d.fill(r.x, r.y, r.w, r.h, hex(t.mantle));
        d.outline(r.x, r.y, r.w, r.h, hex(t.surface), 1.0);

        // Campo di ricerca.
        let (fx, fy, fw, fh) = (r.x + 10.0, r.y + 10.0, r.w - 20.0 - CLOSE_W, SEARCH_H - 18.0);
        d.fill(fx, fy, fw, fh, hex(t.surface));
        d.fill(fx, fy + fh - 2.0, fw, 2.0, hex(t.accent));
        let tx = fx + 10.0;
        if self.query.is_empty() {
            d.ui_text("Cerca file…", tx, fy + 6.0, fw - 20.0, fh, hex(t.muted));
            d.fill(tx, fy + 7.0, 1.0, 16.0, hex(t.fg));
        } else {
            d.ui_text(&self.query, tx, fy + 6.0, fw - 20.0, fh, hex(t.fg));
            let cw = d.r.ui_text_width(&self.query).min(fw - 22.0);
            d.fill(tx + cw + 1.0, fy + 7.0, 1.0, 16.0, hex(t.fg));
        }
        let cr = self.close_rect(bounds);
        d.icon("✕", cr.x + 5.0, cr.y + 3.0, 20.0, 24.0, hex(t.muted));

        // Righe.
        let top = r.y + SEARCH_H;
        if self.items.is_empty() {
            d.ui_text("Nessun risultato", r.x + 20.0, top + 5.0, r.w - 40.0, ROW_H, hex(t.muted));
        }
        for (row, i) in (self.scroll..self.items.len()).take(MAX_ROWS).enumerate() {
            let e = &self.items[i];
            let y = top + row as f32 * ROW_H;
            if self.sel == i {
                d.fill(r.x + 6.0, y, r.w - 12.0, ROW_H, hex(t.surface));
                d.fill(r.x + 6.0, y, 3.0, ROW_H, hex(t.accent));
            } else if self.hover == Some(i) {
                d.fill(r.x + 6.0, y, r.w - 12.0, ROW_H, hex(t.surface).with_alpha(0.5));
            }
            let (name_off, dir) = match e.label.rfind('/') {
                Some(p) => (p + 1, &e.label[..p]),
                None => (0, ""),
            };
            let name = &e.label[name_off..];
            let s = 16.0 * d.r.icon_scale();
            doc_glyph(d, glyph_for(name), r.x + 18.0 + (16.0 - s) / 2.0, y + (ROW_H - s) / 2.0, s, hex(doc_glyph_color(glyph_for(name), t)));

            let lx = r.x + 44.0;
            let tag = if e.unsaved { crate::entity::i18n::tr("non salvato") } else { "" };
            let tag_w = if tag.is_empty() { 0.0 } else { d.r.ui_text_width(tag) + 16.0 };
            let right = r.x + r.w - 14.0 - tag_w;
            let mut x = lx;
            for (txt, hit) in runs(name, name_off, &e.positions) {
                let w = d.r.ui_text_width(&txt);
                if x + w > right {
                    d.ui_text(&txt, x, y + 5.0, (right - x).max(0.0), ROW_H, hex(if hit { t.accent } else { t.fg }));
                    x = right;
                    break;
                }
                d.ui_text(&txt, x, y + 5.0, w + 2.0, ROW_H, hex(if hit { t.accent } else { t.fg }));
                x += w;
            }
            if !dir.is_empty() && right - x > 40.0 {
                d.ui_text(dir, x + 10.0, y + 5.0, right - x - 10.0, ROW_H, hex(t.muted));
            }
            if !tag.is_empty() {
                d.ui_text(tag, r.x + r.w - 14.0 - tag_w + 8.0, y + 5.0, tag_w, ROW_H, hex(t.warn));
            }
        }
        if self.items.len() > MAX_ROWS {
            let track = MAX_ROWS as f32 * ROW_H;
            let th = (track * MAX_ROWS as f32 / self.items.len() as f32).max(12.0);
            let ty = top + (track - th) * self.scroll as f32 / (self.items.len() - MAX_ROWS) as f32;
            d.fill(r.x + r.w - 5.0, ty, 2.0, th, hex(t.surface));
        }

        // Piè di pagina: contatore e nota di indicizzazione.
        let fy = r.y + r.h - FOOTER_H;
        d.fill(r.x + 10.0, fy, r.w - 20.0, 1.0, hex(t.surface));
        let shown = if self.items.is_empty() { 0 } else { self.sel + 1 };
        let count = crate::entity::i18n::fill("{} di {}", &[&shown.to_string(), &self.total.max(self.items.len()).to_string()]);
        d.ui_text(&count, r.x + 14.0, fy + 7.0, 140.0, 18.0, hex(t.muted));
        if self.partial {
            d.ui_text(
                "indicizzazione in corso: elenco parziale",
                r.x + 150.0,
                fy + 7.0,
                r.w - 164.0,
                18.0,
                hex(t.warn),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn items(n: usize) -> Vec<FinderItem> {
        (0..n).map(|i| FinderItem { label: format!("src/f{i}.rs"), unsaved: false, positions: vec![4] }).collect()
    }

    fn finder(n: usize) -> FileFinder {
        let mut f = FileFinder::new();
        f.set_items(items(n), n, false);
        f
    }

    #[test]
    fn query_editing() {
        let mut f = FileFinder::new();
        assert_eq!(f.char('a'), FinderEvent::QueryChanged);
        f.char('b');
        f.char(' ');
        f.char('c');
        assert_eq!(f.char('\u{8}'), FinderEvent::None, "i controlli non entrano nella query");
        assert_eq!(f.query(), "ab c");
        assert_eq!(f.key(VK_BACK, false, false), FinderEvent::QueryChanged);
        assert_eq!(f.query(), "ab ");
        f.char('x');
        assert_eq!(f.key(VK_BACK, true, false), FinderEvent::QueryChanged);
        assert_eq!(f.query(), "ab ");
        assert_eq!(f.key(VK_BACK, true, false), FinderEvent::QueryChanged);
        assert_eq!(f.query(), "");
        assert_eq!(f.key(VK_BACK, false, false), FinderEvent::None);
    }

    #[test]
    fn keyboard_selection_and_open() {
        let mut f = finder(30);
        assert_eq!(f.key(VK_RETURN, false, false), FinderEvent::Open(0));
        f.key(VK_DOWN, false, false);
        assert_eq!(f.key(VK_RETURN, false, false), FinderEvent::Open(1));
        f.key(VK_UP, false, false);
        f.key(VK_UP, false, false);
        assert_eq!(f.sel, 29, "giro dall'inizio alla fine");
        assert_eq!(f.scroll, 30 - MAX_ROWS);
        f.key(VK_HOME, false, false);
        assert_eq!((f.sel, f.scroll), (0, 0));
        f.key(VK_NEXT, false, false);
        assert_eq!(f.sel, MAX_ROWS);
        assert_eq!(f.scroll, 1);
        f.key(VK_PRIOR, false, false);
        assert_eq!(f.sel, 0);
        assert_eq!(f.key(VK_ESCAPE, false, false), FinderEvent::Close);
        let mut e = finder(0);
        assert_eq!(e.key(VK_RETURN, false, false), FinderEvent::None);
        assert_eq!(e.key(VK_DOWN, false, false), FinderEvent::None);
    }

    #[test]
    fn wheel_is_clamped() {
        let mut f = finder(30);
        f.wheel(-120);
        assert_eq!(f.scroll, 3);
        for _ in 0..20 {
            f.wheel(-120);
        }
        assert_eq!(f.scroll, 30 - MAX_ROWS);
        f.wheel(120);
        assert_eq!(f.scroll, 30 - MAX_ROWS - 3);
    }

    #[test]
    fn click_hit_testing() {
        let b = (1000.0, 800.0);
        let mut f = finder(5);
        let r = f.rect(b);
        assert_eq!(r.w, 720.0);
        assert_eq!(f.click(5.0, 5.0, b, false), FinderEvent::Close);
        let row = |k: f32| r.y + SEARCH_H + k * ROW_H + 5.0;
        assert_eq!(f.click(r.x + 50.0, row(2.0), b, false), FinderEvent::Redraw);
        assert_eq!(f.sel, 2);
        assert_eq!(f.click(r.x + 50.0, row(2.0), b, false), FinderEvent::Open(2), "riga già selezionata");
        assert_eq!(f.click(r.x + 50.0, row(4.0), b, true), FinderEvent::Open(4), "doppio click");
        assert_eq!(f.click(r.x + 50.0, r.y + 15.0, b, false), FinderEvent::None, "campo di ricerca");
        assert_eq!(f.click(r.x + r.w - 25.0, r.y + 20.0, b, false), FinderEvent::Close, "pulsante x");
        assert!(f.mouse_move(r.x + 50.0, row(1.0), b));
        assert!(!f.mouse_move(r.x + 50.0, row(1.0), b));
    }

    #[test]
    fn narrow_window_and_runs() {
        let f = finder(1);
        let r = f.rect((500.0, 400.0));
        assert_eq!(r.w, 400.0);
        assert!(r.y >= 10.0);
        let v = runs("main.rs", 4, &[4, 5, 9]);
        assert_eq!(v, vec![("ma".to_string(), true), ("in.".to_string(), false), ("r".to_string(), true), ("s".to_string(), false)]);
        assert_eq!(glyph_for("A.MD"), DocGlyph::Markdown);
        assert_eq!(glyph_for("Makefile"), DocGlyph::Text);
    }
}
