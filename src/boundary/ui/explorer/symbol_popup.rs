//! Popup del `Ctrl+Click` sui simboli (docs/studi/PIANO-RICERCA-E-INDICE.md §5.C.2), nel tema e sullo
//! schema di `sql_table_popup.rs`: titolo («Definizioni di `X`» o «Usage di `X`»), elenco
//! cliccabile (file, riga, testo della riga con il nome evidenziato, tipo per le definizioni,
//! «non salvato» per i documenti in memoria), «ricerca…» finché arrivano risultati, nota
//! *dumb mode*. Frecce/Invio/doppio click aprono, `Esc` o un click fuori chiudono.
//!
//! Solo disegno e input: i risultati li porta `control/app/symbol_glue.rs`. La geometria si
//! ricava dallo stato e dai bordi della finestra (`rect`), senza dipendere dal disegno.
//! Ondata 1, agente 1i.

use crate::boundary::platform::gfx::{Draw, Font, hex};
use crate::boundary::system::index::{Batch, Found, SymbolQuery};
use crate::boundary::ui::icons::{DocGlyph, doc_glyph, doc_glyph_color};
use crate::boundary::ui::widgets;
use crate::entity::i18n::{fill, tr};
use crate::entity::style::{self, Surface};
use crate::entity::index::{Hit, Origin, SymbolKind};
use crate::entity::layout::Rect;
use crate::entity::text::buffer::vcol;
use crate::entity::theme::Theme;
use std::cell::Cell;

/// Intestazione (titolo e ✕).
const TOP_H: f32 = 28.0;
/// Riga dell'elenco: nome file in alto, testo della riga sotto.
const ROW_H: f32 = 40.0;
/// Riga di stato in fondo («ricerca…», dumb mode, nessun risultato, errore).
const FOOT_H: f32 = 24.0;
/// Margine sotto l'ultima riga.
const PAD: f32 = 6.0;
/// Larghezza massima.
const MAX_W: f32 = 720.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SymbolPopupEvent {
    None,
    Redraw,
    Open(usize),
    Close,
}

pub struct SymbolPopup {
    name: String,
    what: SymbolQuery,
    /// Punto (DIP) sotto cui si apre: il nome cliccato.
    anchor: (f32, f32),
    found: Vec<Found>,
    status: Batch,
    sel: usize,
    scroll: usize,
    hover: Option<usize>,
    /// Righe visibili all'ultimo calcolo della geometria (per PgSu/PgGiù e scorrimento).
    visible: Cell<usize>,
}

/// Etichetta breve del tipo di definizione.
fn kind_label(k: SymbolKind) -> &'static str {
    match k {
        SymbolKind::Fn => "fn",
        SymbolKind::Method => "method",
        SymbolKind::Struct => "struct",
        SymbolKind::Enum => "enum",
        SymbolKind::Trait => "trait",
        SymbolKind::Interface => "interface",
        SymbolKind::Class => "class",
        SymbolKind::Type => "type",
        SymbolKind::Const => "const",
        SymbolKind::Static => "static",
        SymbolKind::Var => "var",
        SymbolKind::Module => "mod",
        SymbolKind::Macro => "macro",
        SymbolKind::Sql => "sql",
        SymbolKind::Other => "other",
    }
}

/// Nome del file, cartella e se il documento non è salvato.
fn split_origin(o: &Origin) -> (String, String, bool) {
    match o {
        Origin::Disk(rel) => match rel.rsplit_once('/') {
            Some((dir, name)) => (name.to_string(), dir.to_string(), false),
            None => (rel.clone(), String::new(), false),
        },
        Origin::Unsaved(p) => {
            let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| p.to_string_lossy().into_owned());
            let dir = p.parent().map(|d| d.to_string_lossy().into_owned()).unwrap_or_default();
            (name, dir, true)
        }
    }
}

/// Segno del file dalla sua estensione.
fn glyph_for(name: &str) -> DocGlyph {
    if crate::entity::prompt::file::is_prompt_path(std::path::Path::new(name)) {
        return DocGlyph::Prompt;
    }
    let ext = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    match ext.as_str() {
        "md" | "markdown" => DocGlyph::Markdown,
        "http" | "rest" => DocGlyph::Http,
        "sql" | "pks" | "pkb" | "ddl" => DocGlyph::Sql,
        "png" | "jpg" | "jpeg" | "gif" | "bmp" | "webp" | "ico" | "svg" => DocGlyph::Image,
        "pdf" => DocGlyph::Pdf,
        "diff" | "patch" => DocGlyph::Diff,
        _ => DocGlyph::Text,
    }
}

/// Testo da mostrare (senza rientro iniziale) e intervallo in byte del nome evidenziato.
fn display_line(h: &Hit) -> (&str, Option<(usize, usize)>) {
    let text = h.line_text.as_str();
    let shown = text.trim_start();
    let shift = text.len() - shown.len();
    let off = h.line_offset as usize;
    let (s, e) = (h.start as usize, h.end as usize);
    if s < off || e < s {
        return (shown, None);
    }
    let (s, e) = (s - off, e - off);
    if e > text.len() || s < shift || !text.is_char_boundary(s) || !text.is_char_boundary(e) || s == e {
        return (shown, None);
    }
    (shown, Some((s - shift, e - shift)))
}

impl SymbolPopup {
    pub fn new(name: String, what: SymbolQuery, anchor: (f32, f32)) -> Self {
        Self { name, what, anchor, found: Vec::new(), status: Batch::default(), sel: 0, scroll: 0, hover: None, visible: Cell::new(8) }
    }

    /// Accoda i risultati arrivati e aggiorna lo stato della ricerca.
    pub fn push(&mut self, batch: Batch) {
        let mut b = batch;
        self.found.append(&mut b.found);
        self.status = b;
    }

    pub fn found(&self) -> &[Found] {
        &self.found
    }

    fn title(&self) -> String {
        let n = self.found.len().to_string();
        match self.what {
            SymbolQuery::Definitions | SymbolQuery::Nearest => fill("Definizioni di {} ({})", &[&self.name, &n]),
            SymbolQuery::Usages => fill("Usage di {} ({})", &[&self.name, &n]),
        }
    }

    /// Riga di stato: testo e se è un errore. `None` se non c'è niente da dire.
    fn footer(&self) -> Option<(String, bool)> {
        if let Some(e) = &self.status.error {
            return Some((e.clone(), true));
        }
        let mut parts: Vec<String> = Vec::new();
        if !self.status.done {
            parts.push(tr("ricerca…").to_string());
        }
        if self.status.dumb {
            parts.push(tr("indice in costruzione: ricerca più lenta").to_string());
        }
        if self.status.done && self.found.is_empty() {
            parts.push(tr("nessun risultato").to_string());
        }
        (!parts.is_empty()).then(|| (parts.join(" · "), false))
    }

    fn footer_h(&self) -> f32 {
        if self.footer().is_some() { FOOT_H } else { 0.0 }
    }

    /// Righe visibili al massimo (circa il 60% dell'altezza della finestra).
    fn max_rows(&self, bounds: (f32, f32)) -> usize {
        (((bounds.1 * 0.6 - TOP_H - FOOT_H - PAD) / ROW_H).floor().max(1.0)) as usize
    }

    fn max_scroll(&self) -> usize {
        self.found.len().saturating_sub(self.visible.get().max(1))
    }

    fn ensure_visible(&mut self) {
        let vis = self.visible.get().max(1);
        if self.sel < self.scroll {
            self.scroll = self.sel;
        } else if self.sel >= self.scroll + vis {
            self.scroll = self.sel + 1 - vis;
        }
        self.scroll = self.scroll.min(self.max_scroll());
    }

    fn select(&mut self, i: usize) -> SymbolPopupEvent {
        if self.found.is_empty() {
            return SymbolPopupEvent::None;
        }
        let i = i.min(self.found.len() - 1);
        if i == self.sel {
            return SymbolPopupEvent::None;
        }
        self.sel = i;
        self.ensure_visible();
        SymbolPopupEvent::Redraw
    }

    pub fn key(&mut self, vk: u16) -> SymbolPopupEvent {
        let page = self.visible.get().max(1);
        match vk {
            0x1B => SymbolPopupEvent::Close,
            0x0D => {
                if self.found.is_empty() {
                    SymbolPopupEvent::None
                } else {
                    SymbolPopupEvent::Open(self.sel)
                }
            }
            0x26 => self.select(self.sel.saturating_sub(1)),
            0x28 => self.select(self.sel + 1),
            0x21 => self.select(self.sel.saturating_sub(page)),
            0x22 => self.select(self.sel + page),
            0x24 => self.select(0),
            0x23 => self.select(usize::MAX),
            _ => SymbolPopupEvent::None,
        }
    }

    /// Rettangolo del popup dentro la finestra `bounds` (larghezza, altezza); aggiorna le righe
    /// visibili. Sotto il punto cliccato se c'è posto, altrimenti sopra, sempre dentro i bordi.
    pub fn rect(&self, bounds: (f32, f32)) -> Rect {
        let w = MAX_W.min(bounds.0 * 0.9);
        let vis = self.found.len().min(self.max_rows(bounds)).max(1);
        self.visible.set(vis);
        let rows = self.found.len().min(vis) as f32;
        let h = TOP_H + rows * ROW_H + self.footer_h() + PAD;
        let x = self.anchor.0.min(bounds.0 - w - 8.0).max(8.0f32.min((bounds.0 - w).max(0.0)));
        let below = self.anchor.1 + 20.0;
        let y = if below + h <= bounds.1 - 8.0 {
            below
        } else if self.anchor.1 - h - 4.0 >= 8.0 {
            self.anchor.1 - h - 4.0
        } else {
            (bounds.1 - h - 8.0).max(0.0)
        };
        Rect::new(x, y, w, h)
    }

    /// Pulsante ✕.
    fn close_rect(r: Rect) -> Rect {
        Rect::new(r.x + r.w - 28.0, r.y + 4.0, 24.0, TOP_H - 8.0)
    }

    /// Indice del risultato sotto il punto (solo nel corpo e su una riga esistente).
    fn row_at(&self, x: f32, y: f32, bounds: (f32, f32)) -> Option<usize> {
        let r = self.rect(bounds);
        let top = r.y + TOP_H;
        if !r.contains(x, y) || y < top {
            return None;
        }
        let i = self.scroll + ((y - top) / ROW_H).floor() as usize;
        let shown = self.found.len().min(self.visible.get());
        (i < self.found.len() && i < self.scroll + shown).then_some(i)
    }

    pub fn mouse_move(&mut self, x: f32, y: f32, bounds: (f32, f32)) -> bool {
        let h = self.row_at(x, y, bounds);
        let changed = h != self.hover;
        self.hover = h;
        changed
    }

    pub fn click(&mut self, x: f32, y: f32, bounds: (f32, f32), double: bool) -> SymbolPopupEvent {
        let r = self.rect(bounds);
        if !r.contains(x, y) {
            return SymbolPopupEvent::Close;
        }
        if Self::close_rect(r).contains(x, y) {
            return SymbolPopupEvent::Close;
        }
        match self.row_at(x, y, bounds) {
            Some(i) if double || i == self.sel => {
                self.sel = i;
                SymbolPopupEvent::Open(i)
            }
            Some(i) => {
                self.sel = i;
                self.ensure_visible();
                SymbolPopupEvent::Redraw
            }
            None => SymbolPopupEvent::None,
        }
    }

    /// Rotella: tre righe per scatto (`delta` positivo = su).
    pub fn wheel(&mut self, delta: i32) {
        let step = -(delta as f32) / 120.0 * 3.0;
        let max = self.max_scroll() as f32;
        self.scroll = (self.scroll as f32 + step).round().clamp(0.0, max) as usize;
    }

    pub fn draw(&self, d: &mut Draw, t: &Theme, bounds: (f32, f32)) {
        let r = self.rect(bounds);
        let (x, y, w, h) = (r.x, r.y, r.w, r.h);
        // Popup: raggio 6, `raised` con bordo `borderStrong`, ombra dei popup (#101).
        widgets::surface(d, t, r, Surface::Popup);
        let o = widgets::tones(t);
        // Intestazione.
        let close = Self::close_rect(r);
        widgets::close_button(d, t, close, false);
        d.text(&self.title(), x + 10.0, y + 5.0, (close.x - x - 14.0).max(10.0), TOP_H, hex(t.fg), Font::Ui);
        d.fill(x + 1.0, y + TOP_H - 1.0, w - 2.0, 1.0, hex(o.border));
        // Righe.
        let pt = d.r.font_size();
        let (adv, _) = d.r.mono_metrics_pt(pt);
        let adv = adv.max(1.0);
        let top = y + TOP_H;
        let shown = self.found.len().min(self.visible.get());
        let last = (self.scroll + shown).min(self.found.len());
        for i in self.scroll..last {
            let f = &self.found[i];
            let ry = top + (i - self.scroll) as f32 * ROW_H;
            if i == self.sel || self.hover == Some(i) {
                let b = style::menu_item_box(Rect::new(x, ry, w, ROW_H));
                d.fill_round(b.x, b.y, b.w, b.h, style::RADIUS_CONTROL, hex(if i == self.sel { o.selected } else { o.hover_raised }));
            }
            let (name, dir, unsaved) = split_origin(&f.hit.origin);
            let g = glyph_for(&name);
            doc_glyph(d, g, x + 10.0, ry + 4.0, 14.0, hex(doc_glyph_color(g, t)));
            let label = format!("{}:{}", name, f.hit.line + 1);
            let lw = d.r.ui_text_width(&label);
            let mut cx = x + 30.0;
            let right = x + w - 10.0;
            d.text(&label, cx, ry + 3.0, (right - cx).max(10.0), 20.0, hex(t.fg), Font::Ui);
            cx += lw + 8.0;
            if let Some(k) = f.def {
                let s = kind_label(k);
                let bw = d.r.ui_text_width(s) + 10.0;
                d.fill_round(cx, ry + 5.0, bw, 16.0, 3.0, hex(t.accent).with_alpha(0.22));
                d.text(s, cx + 5.0, ry + 3.0, bw, 20.0, hex(t.accent), Font::Ui);
                cx += bw + 8.0;
            }
            if unsaved {
                let s = tr("non salvato");
                d.text(s, cx, ry + 3.0, (right - cx).max(10.0), 20.0, hex(t.warn), Font::Ui);
                cx += d.r.ui_text_width(s) + 8.0;
            }
            if !dir.is_empty() && right - cx > 20.0 {
                d.text(&dir, cx, ry + 3.0, right - cx, 20.0, hex(crate::entity::style::secondary(t)), Font::Ui);
            }
            // Testo della riga con il nome evidenziato.
            let (text, hl) = display_line(&f.hit);
            let (lx, ly, lw2) = (x + 30.0, ry + 21.0, (right - x - 30.0).max(10.0));
            d.push_clip(lx, ry, lw2, ROW_H);
            match hl {
                Some((s, e)) => {
                    let (x0, x1) = (lx + vcol(text, s) as f32 * adv, lx + vcol(text, e) as f32 * adv);
                    d.fill(x0, ly, x1 - x0, 16.0, hex(t.accent).with_alpha(0.3));
                    d.text_pt(&text[..s], lx, ly, lw2, 16.0, hex(crate::entity::style::secondary(t)), pt, false, false);
                    d.text_pt(&text[s..e], x0, ly, lw2, 16.0, hex(t.fg), pt, true, false);
                    d.text_pt(&text[e..], x1, ly, lw2, 16.0, hex(crate::entity::style::secondary(t)), pt, false, false);
                }
                None => d.text_pt(text, lx, ly, lw2, 16.0, hex(crate::entity::style::secondary(t)), pt, false, false),
            }
            d.pop_clip();
        }
        if self.found.len() > shown && shown > 0 {
            let bh = shown as f32 * ROW_H;
            let th = (bh * shown as f32 / self.found.len() as f32).max(18.0);
            let ty = top + (bh - th) * (self.scroll as f32 / self.max_scroll().max(1) as f32).min(1.0);
            crate::boundary::ui::widgets::thin_thumb(d, t, x + w, ty, th);
        }
        if let Some((msg, err)) = self.footer() {
            let fy = y + h - PAD - FOOT_H + 2.0;
            let c = if err { t.err } else { crate::entity::style::secondary(t) };
            d.text(&msg, x + 10.0, fy, w - 20.0, FOOT_H, hex(c), Font::Ui);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hit(rel: &str, line: u32, text: &str, start: u32, end: u32) -> Found {
        Found {
            hit: Hit { origin: Origin::Disk(rel.into()), line, start, end, line_text: text.into(), line_offset: 0, block_end: None },
            def: Some(SymbolKind::Fn),
            cfg_test_line: None,
        }
    }

    fn popup(n: usize) -> SymbolPopup {
        let mut p = SymbolPopup::new("foo".into(), SymbolQuery::Definitions, (100.0, 100.0));
        let found = (0..n).map(|i| hit("src/a.rs", i as u32, "    fn foo() {}", 7, 10)).collect();
        p.push(Batch { found, done: true, ..Batch::default() });
        p
    }

    const B: (f32, f32) = (1000.0, 800.0);

    #[test]
    fn keys_and_selection() {
        let mut p = popup(30);
        p.rect(B);
        assert_eq!(p.key(0x28), SymbolPopupEvent::Redraw);
        assert_eq!(p.sel, 1);
        assert_eq!(p.key(0x26), SymbolPopupEvent::Redraw);
        assert_eq!(p.key(0x26), SymbolPopupEvent::None);
        assert_eq!(p.key(0x23), SymbolPopupEvent::Redraw);
        assert_eq!(p.sel, 29);
        assert!(p.scroll + p.visible.get() > 29);
        assert_eq!(p.key(0x24), SymbolPopupEvent::Redraw);
        assert_eq!((p.sel, p.scroll), (0, 0));
        assert_eq!(p.key(0x22), SymbolPopupEvent::Redraw);
        assert_eq!(p.sel, p.visible.get());
        assert_eq!(p.key(0x0D), SymbolPopupEvent::Open(p.sel));
        assert_eq!(p.key(0x1B), SymbolPopupEvent::Close);
        assert_eq!(p.key(0x41), SymbolPopupEvent::None);
        assert_eq!(popup(0).key(0x0D), SymbolPopupEvent::None);
    }

    #[test]
    fn wheel_clamps() {
        let mut p = popup(30);
        p.rect(B);
        p.wheel(-120);
        assert_eq!(p.scroll, 3);
        p.wheel(120 * 10);
        assert_eq!(p.scroll, 0);
        p.wheel(-120 * 100);
        assert_eq!(p.scroll, 30 - p.visible.get());
    }

    #[test]
    fn rect_inside_bounds() {
        let mut p = popup(30);
        for anchor in [(100.0, 100.0), (990.0, 790.0), (0.0, 0.0), (500.0, 700.0)] {
            p.anchor = anchor;
            let r = p.rect(B);
            assert!(r.x >= 0.0 && r.y >= 0.0 && r.x + r.w <= B.0 && r.y + r.h <= B.1, "{anchor:?} -> {r:?}");
            assert!(r.w <= MAX_W && r.h <= B.1 * 0.6 + 1.0);
        }
        p.anchor = (100.0, 100.0);
        assert!(p.rect(B).y > 100.0);
        p.anchor = (100.0, 790.0);
        assert!(p.rect(B).y < 790.0);
        let small = p.rect((300.0, 200.0));
        assert!((small.w - 270.0).abs() < 0.01);
    }

    #[test]
    fn clicks() {
        let mut p = popup(5);
        let r = p.rect(B);
        let row = |i: f32| (r.x + 50.0, r.y + TOP_H + i * ROW_H + 5.0);
        let (x, y) = row(2.0);
        assert_eq!(p.click(x, y, B, false), SymbolPopupEvent::Redraw);
        assert_eq!(p.sel, 2);
        assert_eq!(p.click(x, y, B, false), SymbolPopupEvent::Open(2));
        let (x, y) = row(4.0);
        assert_eq!(p.click(x, y, B, true), SymbolPopupEvent::Open(4));
        assert_eq!(p.click(r.x + r.w - 10.0, r.y + 10.0, B, false), SymbolPopupEvent::Close);
        assert_eq!(p.click(r.x + 50.0, r.y + 10.0, B, false), SymbolPopupEvent::None);
        assert_eq!(p.click(r.x - 5.0, r.y, B, false), SymbolPopupEvent::Close);
        assert!(p.mouse_move(x, y, B));
        assert!(!p.mouse_move(x, y, B));
        assert_eq!(p.row_at(r.x + 50.0, r.y + r.h - 3.0, B), None);
    }

    #[test]
    fn status_messages() {
        let mut p = SymbolPopup::new("x".into(), SymbolQuery::Usages, (0.0, 0.0));
        assert_eq!(p.footer().unwrap().0, "ricerca…");
        p.push(Batch { dumb: true, ..Batch::default() });
        assert!(p.footer().unwrap().0.contains("più lenta"));
        p.push(Batch { done: true, ..Batch::default() });
        assert_eq!(p.footer().unwrap().0, "nessun risultato");
        p.push(Batch { done: true, error: Some("boom".into()), ..Batch::default() });
        assert_eq!(p.footer(), Some(("boom".into(), true)));
        assert!(popup(2).footer().is_none());
        assert_eq!(popup(2).title(), "Definizioni di foo (2)");
    }

    #[test]
    fn display_and_origin() {
        let f = hit("a/b/c.rs", 0, "    fn foo() {}", 7, 10);
        let (t, hl) = display_line(&f.hit);
        assert_eq!(t, "fn foo() {}");
        assert_eq!(hl, Some((3, 6)));
        let mut h = f.hit.clone();
        h.line_offset = 100;
        h.start = 107;
        h.end = 110;
        assert_eq!(display_line(&h).1, Some((3, 6)));
        h.start = 5;
        assert_eq!(display_line(&h).1, None);
        assert_eq!(split_origin(&Origin::Disk("a/b/c.rs".into())), ("c.rs".into(), "a/b".into(), false));
        assert_eq!(split_origin(&Origin::Disk("c.rs".into())), ("c.rs".into(), String::new(), false));
        assert!(split_origin(&Origin::Unsaved("x/y.txt".into())).2);
        assert_eq!(glyph_for("q.SQL"), DocGlyph::Sql);
        assert_eq!(glyph_for("Makefile"), DocGlyph::Text);
        assert_eq!(kind_label(SymbolKind::Module), "mod");
    }
}
