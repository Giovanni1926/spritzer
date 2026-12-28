//! Foglio delle scorciatoie (`Ctrl+B ?` e `F1`): overlay a tutta finestra con le scorciatoie
//! attive divise per area, campo di ricerca in alto (filtra per nome o tasto) e scorrimento con
//! rotella e PgSu/PgGi. Esc chiude; si apre anche dalla voce del menu Strumenti.

use super::widgets::{self, FieldLook};
use crate::boundary::platform::gfx::{Draw, hex};
use crate::entity::geom::Rect;
use crate::entity::style;
use crate::entity::keymap::{Area, ShortcutRow};
use crate::entity::keys::{VK_DOWN, VK_END, VK_ESCAPE, VK_HOME, VK_NEXT, VK_PRIOR, VK_UP};
use crate::entity::theme::Theme;

const W: f32 = 720.0;
const MARGIN: f32 = 28.0;
// Misure dello stile condiviso (src/entity/style.rs): titolo e piede da 48, contenuto rientrato
// di 24, campo di ricerca da 28.
const PAD_X: f32 = style::PANEL_PAD_CONTENT;
const HEADER_H: f32 = style::PANEL_TITLE_H;
/// Fascia del campo di ricerca sotto il titolo: 12 sopra, il campo, 8 sotto.
const SEARCH_H: f32 = 12.0 + style::INPUT_H + 8.0;
const FOOTER_H: f32 = style::PANEL_FOOTER_H;
const AREA_H: f32 = 32.0;
const ROW_H: f32 = 28.0;
/// Riga con descrizione o conflitto sotto il nome.
const ROW_TALL_H: f32 = 44.0;

fn row_h(row: &ShortcutRow) -> f32 {
    if row.description.is_empty() && row.conflict.is_none() { ROW_H } else { ROW_TALL_H }
}
const CLOSE_W: f32 = 30.0;

/// Esito di un evento sul foglio delle scorciatoie.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShortcutEvent {
    None,
    Close,
}

/// Foglio delle scorciatoie aperto: righe generate dai keybinding attivi, filtro e scorrimento.
pub struct Sheet {
    rows: Vec<ShortcutRow>,
    pub query: String,
    /// Scorrimento verticale in DIP (0 = cima).
    scroll: f32,
}

enum Line<'a> {
    Area(Area),
    Row(&'a ShortcutRow),
}

impl Sheet {
    pub fn new(rows: Vec<ShortcutRow>) -> Self {
        Self { rows, query: String::new(), scroll: 0.0 }
    }

    /// Righe che corrispondono al filtro: cercano nel nome dell'azione e nei tasti attivi.
    pub fn visible(&self) -> Vec<&ShortcutRow> {
        self.rows
            .iter()
            .filter(|r| crate::boundary::ui::launcher::matches(&format!("{} {}", r.label, r.keys.join(" ")), &self.query))
            .collect()
    }

    fn lines<'a>(visible: &[&'a ShortcutRow]) -> Vec<Line<'a>> {
        let mut out = Vec::new();
        for area in Area::ALL {
            let mut first = true;
            for r in visible.iter().filter(|r| r.area == area) {
                if first {
                    out.push(Line::Area(area));
                    first = false;
                }
                out.push(Line::Row(r));
            }
        }
        out
    }

    fn content_h(lines: &[Line]) -> f32 {
        lines
            .iter()
            .map(|l| match l {
                Line::Area(_) => AREA_H,
                Line::Row(r) => row_h(r),
            })
            .sum()
    }

    /// Riquadro del foglio nell'area client `bounds` (DIP): quasi tutta la finestra.
    fn rect(&self, bounds: (f32, f32)) -> Rect {
        let w = W.min((bounds.0 - 2.0 * MARGIN).max(320.0));
        let h = (bounds.1 - 2.0 * MARGIN).max(200.0);
        Rect::new((bounds.0 - w) / 2.0, (bounds.1 - h) / 2.0, w, h)
    }

    fn body(&self, bounds: (f32, f32)) -> Rect {
        let r = self.rect(bounds);
        let top = r.y + HEADER_H + SEARCH_H;
        Rect::new(r.x + PAD_X, top, (r.w - 2.0 * PAD_X).max(0.0), (r.y + r.h - FOOTER_H - top).max(0.0))
    }

    fn max_scroll(&self, bounds: (f32, f32)) -> f32 {
        let vis = self.visible();
        let lines = Self::lines(&vis);
        (Self::content_h(&lines) - self.body(bounds).h).max(0.0)
    }

    fn scroll_to(&mut self, y: f32, bounds: (f32, f32)) {
        self.scroll = y.clamp(0.0, self.max_scroll(bounds));
    }

    fn scroll_by(&mut self, dy: f32, bounds: (f32, f32)) {
        self.scroll_to(self.scroll + dy, bounds);
    }

    /// Carattere digitato nel campo di ricerca (Backspace cancella, Ctrl+U svuota).
    pub fn char(&mut self, c: char) -> bool {
        match c {
            '\u{8}' => {
                if self.query.pop().is_none() {
                    return false;
                }
            }
            '\u{7f}' => self.query.clear(),
            c if c.is_control() => return false,
            c => self.query.push(c),
        }
        self.scroll = 0.0;
        true
    }

    /// Tastiera: Esc chiude; PgSu/PgGi, frecce su/giù, Home e Fine scorrono.
    pub fn key(&mut self, vk: u16, bounds: (f32, f32)) -> ShortcutEvent {
        let page = (self.body(bounds).h - ROW_H).max(ROW_H);
        match vk {
            VK_ESCAPE => return ShortcutEvent::Close,
            VK_PRIOR => self.scroll_by(-page, bounds),
            VK_NEXT => self.scroll_by(page, bounds),
            VK_UP => self.scroll_by(-ROW_H, bounds),
            VK_DOWN => self.scroll_by(ROW_H, bounds),
            VK_HOME => self.scroll_to(0.0, bounds),
            VK_END => {
                let max = self.max_scroll(bounds);
                self.scroll_to(max, bounds);
            }
            _ => {}
        }
        ShortcutEvent::None
    }

    /// Rotella: scorre l'elenco di tre righe.
    pub fn wheel(&mut self, delta: i32, bounds: (f32, f32)) {
        if delta > 0 {
            self.scroll_by(-3.0 * ROW_H, bounds);
        } else {
            self.scroll_by(3.0 * ROW_H, bounds);
        }
    }

    fn close_rect(&self, bounds: (f32, f32)) -> Rect {
        let r = self.rect(bounds);
        Rect::new(r.x + r.w - 10.0 - CLOSE_W, style::center_y(r.y, HEADER_H, CLOSE_W), CLOSE_W, CLOSE_W)
    }

    /// Click: il ✕ o un click fuori dal riquadro chiude; dentro non fa nulla.
    pub fn click(&mut self, x: f32, y: f32, bounds: (f32, f32)) -> ShortcutEvent {
        if self.close_rect(bounds).contains(x, y) || !self.rect(bounds).contains(x, y) {
            return ShortcutEvent::Close;
        }
        ShortcutEvent::None
    }

    pub fn draw(&self, d: &mut Draw, t: &Theme, bounds: (f32, f32)) {
        let r = self.rect(bounds);
        // Modale: velo, raggio 8, `raised` con bordo `borderStrong`, ombra delle modali (#101).
        widgets::modal(d, t, r, bounds);

        // Titolo 14 DIP Semibold con il filo sotto e ✕.
        widgets::panel_title(d, t, r, "Foglio delle scorciatoie", r.w - 2.0 * PAD_X - CLOSE_W);
        widgets::close_button(d, t, self.close_rect(bounds), false);

        // Campo di ricerca: ha sempre la tastiera, quindi bordo e anello `accent`.
        let fx = r.x + PAD_X;
        let fy = r.y + HEADER_H + 12.0;
        let fw = (r.w - 2.0 * PAD_X).max(0.0);
        let fh = style::INPUT_H;
        widgets::field_box(d, t, Rect::new(fx, fy, fw, fh), FieldLook { focused: true, ..FieldLook::default() });
        let tx = fx + 10.0;
        let ty = style::center_y(fy, fh, 18.0);
        if self.query.is_empty() {
            d.ui_text("Cerca per nome o tasto…", tx, ty, fw - 20.0, 20.0, hex(crate::entity::style::secondary(t)));
            if crate::boundary::ui::blink::show(true) { d.fill(tx, fy + 6.0, 1.0, 16.0, hex(t.fg)); }
        } else {
            d.ui_text(&self.query, tx, ty, fw - 20.0, 20.0, hex(t.fg));
            let cw = d.r.ui_text_width(&self.query).min(fw - 22.0);
            if crate::boundary::ui::blink::show(true) { d.fill(tx + cw + 1.0, fy + 6.0, 1.0, 16.0, hex(t.fg)); }
        }

        // Elenco con clip e scorrimento.
        let body = self.body(bounds);
        d.push_clip(body.x, body.y, body.w, body.h);
        let vis = self.visible();
        let lines = Self::lines(&vis);
        if lines.is_empty() {
            d.ui_text("Nessuna scorciatoia", body.x, body.y + 8.0, body.w, ROW_H, hex(crate::entity::style::secondary(t)));
        }
        let mut y = body.y - self.scroll;
        for line in &lines {
            match line {
                Line::Area(area) => {
                    if y + AREA_H >= body.y && y <= body.y + body.h {
                        widgets::section_label(d, area.label(), body.x, y + 10.0, body.w, 18.0, hex(t.accent));
                        widgets::rule(d, t, body.x, y + AREA_H - 2.0, body.w, 1.0);
                    }
                    y += AREA_H;
                }
                Line::Row(row) => {
                    let ty = y + 5.0;
                    if y + row_h(row) >= body.y && y <= body.y + body.h {
                        let keys = row.keys.join(" · ");
                        // La colonna dei tasti può prendersi fino all'80% della riga: le tre
                        // alternative di «Ridimensiona» non vanno troncate.
                        let kw = d.r.ui_text_width(&keys).min(body.w * 0.8);
                        let lw = (body.w - kw - 16.0).max(40.0);
                        d.ui_text(&row.label, body.x, ty, lw, 18.0, hex(t.fg));
                        let kx = body.x + body.w - kw;
                        d.ui_text(&keys, kx, ty, kw + 2.0, 18.0, hex(crate::entity::style::secondary(t)));
                        // Descrizione estesa e, se c'è, il conflitto con editor o terminale.
                        if let Some(conflict) = &row.conflict {
                            let detail = if row.description.is_empty() {
                                conflict.clone()
                            } else {
                                format!("{} · {}", row.description, conflict)
                            };
                            d.ui_text(&detail, body.x, ty + 18.0, body.w, 16.0, hex(t.warn));
                        } else if !row.description.is_empty() {
                            d.ui_text(&row.description, body.x, ty + 18.0, body.w, 16.0, hex(crate::entity::style::secondary(t)));
                        }
                    }
                    y += row_h(row);
                }
            }
        }
        d.pop_clip();

        // Barra di scorrimento.
        // Barra di scorrimento condivisa (src/boundary/ui/scrollbar.rs), nel margine a destra.
        let content = Self::content_h(&lines);
        let track = Rect::new(body.x + body.w + PAD_X - 14.0, body.y, 10.0, body.h);
        if let Some(bar) = super::scrollbar::Bar::new(true, track, body.h, content - body.h, self.scroll) {
            bar.draw(d, t, None);
        }

        // Piè di pagina: filo `border` sopra, testo a 20 DIP dai bordi.
        let by = r.y + r.h - FOOTER_H;
        widgets::panel_footer(d, t, r, FOOTER_H);
        let fpad = style::PANEL_PAD_TITLE;
        d.ui_text("PgSu/PgGi o rotella scorrono · Esc chiudi", r.x + fpad, style::center_y(by, FOOTER_H, 18.0), r.w - 2.0 * fpad, 18.0, hex(crate::entity::style::secondary(t)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::keymap::{Action, Keymap};
    use crate::entity::keys::VK_ESCAPE;

    fn sheet() -> Sheet {
        Sheet::new(Keymap::default().shortcut_rows())
    }

    /// Il filtro cerca nel nome dell'azione e nei tasti, con più parole.
    #[test]
    fn filter_by_name_or_key() {
        let mut s = sheet();
        let total = s.visible().len();
        assert!(total > 10);
        for c in "dividi".chars() {
            s.char(c);
        }
        assert!(s.visible().iter().any(|r| r.action == Action::SplitVertical));
        assert!(s.visible().iter().any(|r| r.action == Action::SplitHorizontal));
        assert!(s.visible().iter().all(|r| r.label.to_lowercase().contains("dividi")));
        s.char('\u{7f}');
        assert_eq!(s.visible().len(), total);

        for c in "F1".chars() {
            s.char(c);
        }
        let vis = s.visible();
        assert!(vis.iter().any(|r| r.action == Action::ShowShortcuts));
        assert!(vis.iter().all(|r| r.keys.iter().any(|k| k.contains("F1")) || r.label.to_lowercase().contains("f1")));

        s.char('\u{7f}');
        for c in "ctrl+b ?".chars() {
            s.char(c);
        }
        assert_eq!(s.visible().iter().map(|r| r.action).collect::<Vec<_>>(), vec![Action::ShowShortcuts]);

        // Le voci della finestra del prompt sono nel foglio e si cercano per nome.
        s.char('\u{7f}');
        for c in "annulla".chars() {
            s.char(c);
        }
        let vis = s.visible();
        assert!(vis.iter().any(|r| r.action == Action::PromptUndo));
        assert!(vis.iter().any(|r| r.area == Area::Prompt));

        s.char('\u{7f}');
        for c in "zzzz".chars() {
            s.char(c);
        }
        assert!(s.visible().is_empty());
        s.char('\u{8}');
        assert_eq!(s.query, "zzz");
    }

    /// Righe divise per area, nell'ordine delle cinque aree.
    #[test]
    fn rows_grouped_by_area() {
        let s = sheet();
        let vis = s.visible();
        let lines = Sheet::lines(&vis);
        let areas: Vec<Area> = lines.iter().filter_map(|l| match l {
            Line::Area(a) => Some(*a),
            Line::Row(_) => None,
        }).collect();
        assert_eq!(areas, Area::ALL.to_vec());
    }

    /// Esc chiude; PgGiù/PgSu, rotella e Home/Fine scorrono e restano nei limiti.
    #[test]
    fn keys_and_wheel_scroll() {
        let b = (1000.0, 400.0);
        let mut s = sheet();
        assert!(s.max_scroll(b) > 0.0, "la finestra bassa deve far scorrere");
        assert_eq!(s.key(VK_ESCAPE, b), ShortcutEvent::Close);
        assert!(s.max_scroll(b) > 0.0);
        s.key(VK_NEXT, b);
        let down = s.scroll;
        assert!(down > 0.0);
        s.key(VK_PRIOR, b);
        assert!(s.scroll < down);
        s.wheel(-120, b);
        assert!(s.scroll > 0.0);
        s.wheel(120, b);
        s.key(VK_END, b);
        assert!((s.scroll - s.max_scroll(b)).abs() < 0.01);
        s.key(VK_HOME, b);
        assert_eq!(s.scroll, 0.0);
        s.key(VK_DOWN, b);
        assert!(s.scroll > 0.0);
        s.key(VK_UP, b);
        assert_eq!(s.scroll, 0.0);
    }

    /// Titolo e piede da 48, ricerca da 28 sotto il titolo, contenuto rientrato di 24, ✕ centrata
    /// nel titolo.
    #[test]
    fn panel_style_geometry() {
        let b = (1000.0, 700.0);
        let s = sheet();
        let (r, body, c) = (s.rect(b), s.body(b), s.close_rect(b));
        assert_eq!(body.y, r.y + style::PANEL_TITLE_H + 12.0 + style::INPUT_H + 8.0);
        assert_eq!(body.y + body.h, r.y + r.h - style::PANEL_FOOTER_H);
        assert_eq!(body.x, r.x + style::PANEL_PAD_CONTENT);
        assert_eq!(c.y + c.h / 2.0, r.y + style::PANEL_TITLE_H / 2.0);
    }

    /// Click sul ✕ o fuori dal riquadro chiude; dentro non fa nulla.
    #[test]
    fn click_close_and_inside() {
        let b = (1000.0, 700.0);
        let mut s = sheet();
        let c = s.close_rect(b);
        assert_eq!(s.click(c.x + 2.0, c.y + 2.0, b), ShortcutEvent::Close);
        assert_eq!(s.click(2.0, 2.0, b), ShortcutEvent::Close);
        let r = s.rect(b);
        assert_eq!(s.click(r.x + r.w / 2.0, r.y + r.h / 2.0, b), ShortcutEvent::None);
    }
}
