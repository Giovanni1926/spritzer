//! Pannello degli errori del browser di debug (console e rete), aperto con `Ctrl+B E` o dal
//! menu dell'intestazione. Elenca gli errori catturati da [`crate::boundary::platform::browser::console_errors`] e
//! permette di inoltrarli all'agente della shell attiva (Invio incolla nel pane). Esc o un click
//! fuori lo chiudono, rotella e frecce lo scorrono.

use crate::entity::layout::Rect;
use crate::boundary::platform::gfx::{Draw, hex};
use crate::entity::theme::Theme;
use std::cell::Cell;

const PANEL_W: f32 = 640.0;
const HEAD_H: f32 = 44.0;
const FOOT_H: f32 = 36.0;
const ROW_H: f32 = 18.0;

/// Pannello degli errori: posseduto dalla UI.
pub struct Panel {
    pub open: bool,
    scroll: f32,
    max_scroll: Cell<f32>,
    page: Cell<f32>,
}

impl Panel {
    pub fn new() -> Self {
        Self { open: false, scroll: 0.0, max_scroll: Cell::new(0.0), page: Cell::new(300.0) }
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn toggle(&mut self) {
        self.open = !self.open;
        if self.open {
            self.scroll = 0.0;
        }
    }

    pub fn close(&mut self) {
        self.open = false;
    }

    fn scroll_by(&mut self, dy: f32) {
        self.scroll = (self.scroll + dy).clamp(0.0, self.max_scroll.get());
    }

    pub fn wheel(&mut self, delta: i32) {
        self.scroll_by(-(delta as f32) / 120.0 * 54.0);
    }

    /// Tasti di scorrimento; Esc e Invio sono gestiti da `App` (chiusura e inoltro).
    pub fn key(&mut self, vk: u16) {
        match vk {
            0x26 => self.scroll_by(-40.0),
            0x28 => self.scroll_by(40.0),
            0x21 => self.scroll_by(-self.page.get()),
            0x22 | 0x20 => self.scroll_by(self.page.get()),
            0x24 => self.scroll = 0.0,
            0x23 => self.scroll = self.max_scroll.get(),
            _ => {}
        }
    }

    /// Click con il pannello aperto: fuori lo chiude, il pulsante ✕ pure.
    pub fn click(&mut self, client_w: f32, client_h: f32, x: f32, y: f32) {
        let r = self.rect(client_w, client_h);
        if !r.contains(x, y) || (y < r.y + HEAD_H && x > r.x + r.w - 40.0) {
            self.close();
        }
    }

    fn rect(&self, client_w: f32, client_h: f32) -> Rect {
        let w = PANEL_W.min(client_w - 40.0).max(0.0);
        let h = 340.0_f32.min(client_h - 40.0);
        Rect::new((client_w - w) / 2.0, ((client_h - h) / 2.0).max(10.0), w, h)
    }

    /// Dati per [`draw`]; `None` se il pannello è chiuso.
    pub fn view(&self, errors: &[String], client_w: f32, client_h: f32) -> Option<View> {
        if !self.open {
            return None;
        }
        let r = self.rect(client_w, client_h);
        let visible = (r.h - HEAD_H - FOOT_H).max(0.0);
        self.max_scroll.set(((errors.len() as f32) * ROW_H + 8.0 - visible).max(0.0));
        self.page.set((visible - 40.0).max(40.0));
        Some(View { rect: r, rows: errors.to_vec(), scroll: self.scroll.min(self.max_scroll.get()) })
    }
}

/// Cosa disegnare: preparato da [`Panel::view`].
pub struct View {
    pub rect: Rect,
    pub rows: Vec<String>,
    pub scroll: f32,
}

pub fn draw(d: &mut Draw, t: &Theme, v: &View, client_w: f32, client_h: f32) {
    let r = v.rect;
    // Modale: velo, raggio 8, `raised` con bordo `borderStrong`, ombra delle modali (#101).
    crate::boundary::ui::widgets::modal(d, t, r, (client_w, client_h));
    d.ui_text("Errori browser", r.x + 20.0, r.y + 12.0, r.w - 80.0, 24.0, hex(t.fg));
    crate::boundary::ui::widgets::close_button(d, t, crate::entity::geom::Rect::new(r.x + r.w - 36.0, r.y + 10.0, 22.0, 22.0), false);
    crate::boundary::ui::widgets::rule(d, t, r.x + 20.0, r.y + HEAD_H - 4.0, r.w - 40.0, 1.0);

    let (top, bottom) = (r.y + HEAD_H, r.y + r.h - FOOT_H);
    d.push_clip(r.x, top, r.w, (bottom - top).max(0.0));
    if v.rows.is_empty() {
        d.ui_text("Nessun errore di console o di rete catturato.", r.x + 20.0, top + 8.0, r.w - 40.0, 18.0, hex(crate::entity::style::secondary(t)));
    } else {
        let mut y = top + 4.0 - v.scroll;
        for e in &v.rows {
            if y + ROW_H >= top && y <= bottom {
                let color = if e.contains("[warn]") { t.warn } else { t.err };
                d.ui_text(e, r.x + 20.0, y, r.w - 40.0, ROW_H, hex(color));
            }
            y += ROW_H;
        }
    }
    d.pop_clip();
    let visible = bottom - top;
    let content = v.rows.len() as f32 * ROW_H + 8.0;
    if content > visible && visible > 0.0 {
        let th = (visible * visible / content).max(20.0);
        let ty = top + (visible - th) * (v.scroll / (content - visible)).clamp(0.0, 1.0);
        d.fill(r.x + r.w - 8.0, ty, 3.0, th, hex(t.muted));
    }
    d.fill(r.x + 20.0, bottom, r.w - 40.0, 1.0, hex(t.surface));
    d.ui_text("↑↓ scorri · Esc chiudi · Invio inoltra all'agente", r.x + 20.0, bottom + 8.0, r.w - 40.0, 18.0, hex(crate::entity::style::secondary(t)));
}
