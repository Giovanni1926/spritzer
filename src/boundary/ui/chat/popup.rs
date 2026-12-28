//! Elenco del menu `/` e `@` sopra il campo e, per un comando che funziona solo nel terminale, la
//! proposta di aprirlo là (#248). Chi decide che cosa mostrare è
//! `src/control/app/chat_menu_glue.rs`; qui disposizione, mouse, scorrimento e disegno.

use crate::boundary::platform::gfx::{Draw, hex};
use crate::boundary::ui::widgets::{self, Style};
use crate::entity::geom::Rect;
use crate::entity::i18n::{fill, tr};
use crate::entity::style::{self, RADIUS_CONTROL, Surface, tones};
use crate::entity::theme::Theme;

const ROW_H: f32 = 28.0;
const PAD: f32 = 4.0;
/// Righe visibili al massimo.
const MAX_ROWS: usize = 8;
const WIDTH: f32 = 460.0;
const GAP_Y: f32 = 4.0;
const NOTICE_H: f32 = 40.0;
const BTN_W: f32 = 150.0;
const BTN_H: f32 = 28.0;

/// Voce dell'elenco.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub name: String,
    pub detail: String,
    /// Nota a destra («skill»); vuota se non c'è.
    pub tag: &'static str,
    /// Testo che la voce mette al posto di ciò che si stava scrivendo.
    pub insert: String,
}

/// Elenco aperto.
#[derive(Clone, Debug, Default)]
pub struct Popup {
    pub rows: Vec<Row>,
    /// Mostrato quando non ci sono voci.
    pub hint: &'static str,
    /// Byte prima del cursore sostituiti dalla voce scelta.
    pub replace: usize,
    sel: usize,
    top: usize,
}

impl Popup {
    pub fn new(rows: Vec<Row>, hint: &'static str, replace: usize) -> Self {
        Self { rows, hint, replace, sel: 0, top: 0 }
    }

    pub fn selected(&self) -> Option<&Row> {
        self.rows.get(self.sel)
    }

    /// Frecce: dall'ultima voce si torna alla prima.
    pub fn step(&mut self, up: bool) {
        let n = self.rows.len();
        if n == 0 {
            return;
        }
        self.sel = (self.sel + if up { n - 1 } else { 1 }) % n;
        self.reveal(MAX_ROWS);
    }

    pub fn select(&mut self, i: usize) {
        if i < self.rows.len() {
            self.sel = i;
        }
    }

    fn reveal(&mut self, shown: usize) {
        let shown = shown.max(1);
        self.top = self.top.min(self.sel).max((self.sel + 1).saturating_sub(shown));
        self.top = self.top.min(self.rows.len().saturating_sub(shown));
    }
}

/// Che cosa c'è sotto il punto.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hit {
    Row(usize),
    /// Dentro l'elenco o la proposta, senza azione.
    Panel,
    OpenTerminal,
}

/// Stato del menu di una conversazione.
#[derive(Debug, Default)]
pub struct Menu {
    pub popup: Option<Popup>,
    /// Chiuso con `Esc`: non si riapre finché non si smette di scrivere lì.
    pub dismissed: bool,
    /// Comando solo da terminale scritto a mano.
    pub notice: Option<String>,
    rect: Rect,
    shown: usize,
}

impl Menu {
    /// Elenco nuovo per ciò che si sta scrivendo; la voce scelta resta se le voci sono le stesse.
    pub fn show(&mut self, mut popup: Popup) {
        if let Some(old) = &self.popup
            && old.rows == popup.rows
        {
            (popup.sel, popup.top) = (old.sel, old.top);
        }
        self.popup = Some(popup);
    }

    /// L'elenco o la proposta sono aperti: `Esc`, `Invio` e frecce sono loro.
    pub fn takes_keys(&self) -> bool {
        self.popup.is_some() || self.visible_notice().is_some()
    }

    fn visible_notice(&self) -> Option<&str> {
        self.notice.as_deref().filter(|_| !self.dismissed && self.popup.is_none())
    }

    /// Dispone elenco o proposta sopra `field`, allineati a `x` (il cursore), dentro `body`.
    pub(super) fn layout(&mut self, body: Rect, field: Rect, x: f32) {
        self.shown = 0;
        self.rect = Rect::default();
        let room = (field.y - GAP_Y - body.y).max(0.0);
        let h = if let Some(p) = &mut self.popup {
            let fit = ((room - 2.0 * PAD) / ROW_H).floor().max(0.0) as usize;
            self.shown = p.rows.len().max(1).min(MAX_ROWS).min(fit);
            if self.shown == 0 {
                return;
            }
            p.reveal(self.shown);
            self.shown as f32 * ROW_H + 2.0 * PAD
        } else if self.visible_notice().is_some() && room >= NOTICE_H {
            NOTICE_H
        } else {
            return;
        };
        let w = WIDTH.min((body.w - 8.0).max(0.0));
        let x = (x - 12.0).min(body.x + body.w - w - 4.0).max(body.x + 4.0);
        self.rect = Rect::new(x, field.y - GAP_Y - h, w, h);
    }

    fn row_rect(&self, i: usize) -> Rect {
        Rect::new(self.rect.x + PAD, self.rect.y + PAD + i as f32 * ROW_H, (self.rect.w - 2.0 * PAD).max(0.0), ROW_H)
    }

    fn button_rect(&self) -> Rect {
        let w = BTN_W.min(self.rect.w - 16.0).max(0.0);
        Rect::new(self.rect.x + self.rect.w - 8.0 - w, self.rect.y + (self.rect.h - BTN_H) / 2.0, w, BTN_H)
    }

    pub fn hit(&self, x: f32, y: f32) -> Option<(Hit, Rect)> {
        if !self.rect.contains(x, y) {
            return None;
        }
        if let Some(p) = &self.popup {
            let row = (0..self.shown).find(|&i| self.row_rect(i).contains(x, y)).map(|i| (i, p.top + i));
            return Some(match row {
                Some((slot, i)) if i < p.rows.len() => (Hit::Row(i), self.row_rect(slot)),
                _ => (Hit::Panel, self.rect),
            });
        }
        let b = self.button_rect();
        Some(if b.contains(x, y) { (Hit::OpenTerminal, b) } else { (Hit::Panel, self.rect) })
    }

    /// Rotella; `false` se il punto è fuori.
    pub fn wheel(&mut self, x: f32, y: f32, down: bool) -> bool {
        if !self.rect.contains(x, y) {
            return false;
        }
        if let Some(p) = &mut self.popup {
            let max = p.rows.len().saturating_sub(self.shown);
            p.top = if down { (p.top + 1).min(max) } else { p.top.saturating_sub(1) };
        }
        true
    }

    pub(super) fn draw(&self, d: &mut Draw, t: &Theme, hover: Option<Hit>) {
        let r = self.rect;
        if r.h <= 0.0 {
            return;
        }
        let o = tones(t);
        widgets::surface(d, t, r, Surface::Popup);
        d.push_clip(r.x, r.y, r.w, r.h);
        if let Some(p) = &self.popup {
            if p.rows.is_empty() {
                let row = self.row_rect(0);
                d.ui_text_as(p.hint, row.x + 8.0, row.y + 4.0, row.w - 16.0, ROW_H - 4.0, hex(crate::entity::style::secondary(t)), style::FONT_BODY, false);
            }
            // Colonna dei nomi larga quanto il più lungo, fino a metà dell'elenco.
            let name_w = p.rows.iter().skip(p.top).take(self.shown).map(|row| d.r.ui_text_width(&row.name)).fold(0.0, f32::max);
            let name_w = name_w.min(r.w * 0.6);
            for (slot, (i, row)) in p.rows.iter().enumerate().skip(p.top).take(self.shown).enumerate() {
                let z = self.row_rect(slot);
                if i == p.sel {
                    d.fill_round(z.x, z.y, z.w, z.h, RADIUS_CONTROL, hex(o.selected));
                } else if hover == Some(Hit::Row(i)) {
                    d.fill_round(z.x, z.y, z.w, z.h, RADIUS_CONTROL, hex(o.hover_raised));
                }
                let tag_w = if row.tag.is_empty() { 0.0 } else { d.r.ui_text_width(row.tag) + 8.0 };
                let right = z.x + z.w - 8.0 - tag_w;
                d.ui_text_as(&row.name, z.x + 8.0, z.y + 4.0, name_w.min(right - z.x - 8.0), ROW_H - 4.0, hex(t.fg), style::FONT_BODY, false);
                let dx = z.x + 8.0 + name_w + 16.0;
                if right > dx {
                    d.push_clip(dx, z.y, right - dx, z.h);
                    d.ui_text_as(&row.detail, dx, z.y + 4.0, right - dx, ROW_H - 4.0, hex(crate::entity::style::secondary(t)), style::FONT_BODY, false);
                    d.pop_clip();
                }
                if !row.tag.is_empty() {
                    d.ui_text_as(row.tag, right, z.y + 4.0, tag_w, ROW_H - 4.0, hex(t.accent), style::FONT_BODY, false);
                }
            }
        } else if let Some(name) = self.visible_notice() {
            let b = self.button_rect();
            let text = fill("«/{}» funziona solo nel terminale", &[name]);
            d.ui_text_as(&text, r.x + 12.0, r.y + 11.0, (b.x - r.x - 20.0).max(0.0), 20.0, hex(t.fg), style::FONT_BODY, false);
            widgets::draw_button(d, t, b, tr("Apri nel terminale"), Style::Primary, true, hover == Some(Hit::OpenTerminal), false);
        }
        d.pop_clip();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(n: usize) -> Vec<Row> {
        (0..n).map(|i| Row { name: format!("/c{i}"), detail: String::new(), tag: "", insert: format!("/c{i} ") }).collect()
    }

    #[test]
    fn frecce_scorrimento_e_mouse() {
        let body = Rect::new(0.0, 0.0, 600.0, 600.0);
        let field = Rect::new(50.0, 500.0, 500.0, 80.0);
        let mut m = Menu::default();
        m.show(Popup::new(rows(12), "", 1));
        m.layout(body, field, 60.0);
        assert_eq!((m.shown, m.rect.y + m.rect.h), (MAX_ROWS, 500.0 - GAP_Y));
        let first = m.row_rect(0);
        assert_eq!(m.hit(first.x + 1.0, first.y + 1.0).map(|h| h.0), Some(Hit::Row(0)));
        assert_eq!(m.hit(first.x + 1.0, 520.0), None);
        let p = m.popup.as_mut().unwrap();
        p.step(true);
        assert_eq!((p.selected().unwrap().name.as_str(), p.top), ("/c11", 4));
        p.step(false);
        assert_eq!((p.sel, p.top), (0, 0));
        assert!(m.wheel(first.x, first.y, true) && !m.wheel(0.0, 590.0, true));
        assert_eq!(m.hit(first.x + 1.0, first.y + 1.0).map(|h| h.0), Some(Hit::Row(1)));
        // Le stesse voci non spostano la scelta; voci diverse sì.
        m.popup.as_mut().unwrap().select(3);
        m.show(Popup::new(rows(12), "", 2));
        assert_eq!(m.popup.as_ref().unwrap().sel, 3);
        m.show(Popup::new(rows(2), "", 2));
        assert_eq!(m.popup.as_ref().unwrap().sel, 0);
    }

    #[test]
    fn proposta_del_terminale() {
        let body = Rect::new(0.0, 0.0, 600.0, 600.0);
        let field = Rect::new(50.0, 500.0, 500.0, 80.0);
        let mut m = Menu { notice: Some("login".into()), ..Menu::default() };
        m.layout(body, field, 60.0);
        let b = m.button_rect();
        assert_eq!(m.hit(b.x + 2.0, b.y + 2.0).map(|h| h.0), Some(Hit::OpenTerminal));
        m.dismissed = true;
        m.layout(body, field, 60.0);
        assert_eq!(m.hit(b.x + 2.0, b.y + 2.0), None);
        // Senza spazio sopra il campo non compare niente.
        let mut m = Menu::default();
        m.show(Popup::new(rows(3), "", 1));
        m.layout(body, Rect::new(0.0, 10.0, 500.0, 80.0), 0.0);
        assert_eq!(m.shown, 0);
    }
}
