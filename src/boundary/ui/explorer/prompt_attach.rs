//! Elenco degli allegati della finestra del prompt (#182), sotto il «Prima»: una riga per voce con
//! «×» e le note dei rifiuti. Il modello sta in `entity::prompt::attachments`, lettura dei file e
//! «Dopo» in `control/app/prompt_attach_glue.rs`: qui si disegna e si dice dove si può rilasciare.

use super::Explorer;
use super::editor::{Editor, selection_lines};
use crate::boundary::platform::gfx::{Draw, hex};
use crate::boundary::ui::widgets;
use crate::entity::layout::Rect;
use crate::entity::style::glyph::Zone;
use crate::entity::style::{self, tones};
use crate::entity::theme::Theme;
use std::path::Path;

const PAD: f32 = 12.0;
const ROW_H: f32 = 24.0;
const CLOSE_W: f32 = 24.0;

/// Voci e note mostrate, con lo scorrimento.
#[derive(Default)]
pub(super) struct AttachView {
    rows: Vec<String>,
    notes: Vec<String>,
    scroll: f32,
    rect: Rect,
}

impl AttachView {
    fn set(&mut self, rows: &[String], notes: &[String]) -> bool {
        if self.rows == rows && self.notes == notes {
            return false;
        }
        self.rows = rows.to_vec();
        self.notes = notes.to_vec();
        true
    }

    fn content_height(&self) -> f32 {
        match self.rows.len() + self.notes.len() {
            0 => 0.0,
            n => n as f32 * ROW_H + 8.0,
        }
    }

    /// Altezza presa al «Prima», al più il 45% di `body`.
    pub(super) fn height(&self, body: f32) -> f32 {
        self.content_height().min((body * 0.45).max(0.0))
    }

    pub(super) fn wheel(&mut self, x: f32, y: f32, delta: i32) -> bool {
        if !self.rect.contains(x, y) {
            return false;
        }
        let max = (self.content_height() - self.rect.h).max(0.0);
        self.scroll = (self.scroll - delta as f32 / 120.0 * 2.0 * ROW_H).clamp(0.0, max);
        true
    }

    /// Disegna in `r` e restituisce le «×» a vista: `Some(i)` toglie la voce `i`, `None` le note.
    pub(super) fn draw(&mut self, d: &mut Draw, t: &Theme, r: Rect, hover: Option<(f32, f32)>) -> Vec<(Option<usize>, Rect)> {
        self.rect = r;
        let mut hits = Vec::new();
        if r.h <= 0.0 || r.w <= 0.0 {
            return hits;
        }
        self.scroll = self.scroll.clamp(0.0, (self.content_height() - r.h).max(0.0));
        let o = tones(t);
        d.fill(r.x, r.y, r.w, r.h, hex(o.chrome));
        d.fill(r.x, r.y, r.w, 1.0, hex(o.border));
        d.push_clip(r.x, r.y + 1.0, r.w, (r.h - 1.0).max(0.0));
        let rows = self.rows.iter().enumerate().map(|(i, s)| (s, Some(Some(i)), t.fg));
        // Una sola «×», sulla prima nota, le toglie tutte.
        let notes = self.notes.iter().enumerate().map(|(k, s)| (s, (k == 0).then_some(None), t.warn));
        for (n, (label, close, color)) in rows.chain(notes).enumerate() {
            let y = r.y + 4.0 + n as f32 * ROW_H - self.scroll;
            if y + ROW_H <= r.y || y >= r.y + r.h {
                continue;
            }
            let text_w = (r.w - 2.0 * PAD - CLOSE_W).max(0.0);
            d.push_clip(r.x + PAD, y, text_w, ROW_H);
            d.ui_text(label, r.x + PAD, style::center_y(y, ROW_H, 18.0), text_w + 8.0, 20.0, hex(color));
            d.pop_clip();
            let br = Rect::new(r.x + r.w - PAD - CLOSE_W, y, CLOSE_W, ROW_H);
            if let Some(target) = close
                && y >= r.y
                && y + ROW_H <= r.y + r.h
            {
                let hov = hover.is_some_and(|(x, y)| br.contains(x, y));
                widgets::close_glyph(d, t, br, Zone::Chrome, hov);
                hits.push((target, br));
            }
        }
        d.pop_clip();
        hits
    }
}

impl Explorer {
    /// Voci e note degli allegati nella finestra del prompt; true se è cambiato qualcosa.
    pub fn set_prompt_attachments(&mut self, rows: &[String], notes: &[String]) -> bool {
        let mut changed = false;
        self.each_prompt_editor_mut(|e| {
            if let Some(p) = e.prompt.as_deref_mut() {
                changed |= p.attach.set(rows, notes);
            }
        });
        changed
    }

    /// Il punto (DIP) è sul «Prima» di una finestra del prompt a vista.
    pub fn prompt_drop_zone(&self, x: f32, y: f32) -> bool {
        let takes = |e: &Editor| e.prompt.as_deref().is_some_and(|p| p.takes_drop(x, y));
        (self.visible || self.in_float)
            && (self.editor.as_ref().is_some_and(takes) || self.other.as_ref().and_then(|g| g.editor.as_ref()).is_some_and(takes))
    }

    /// Righe (1-based, estremi inclusi) selezionate nel documento aperto su `path`.
    pub fn document_selection_lines(&self, path: &Path) -> Option<(u32, u32)> {
        let e = self.open_document(path).filter(|e| !e.buf.selected_text().is_empty())?;
        let (start, end) = selection_lines(&e.buf);
        Some((start as u32, end as u32))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn height_is_zero_when_empty_and_bounded_otherwise() {
        let mut v = AttachView::default();
        assert_eq!(v.height(400.0), 0.0);
        assert!(v.set(&["a.rs".into()], &[]));
        assert!(!v.set(&["a.rs".into()], &[]));
        assert_eq!(v.height(400.0), ROW_H + 8.0);
        v.set(&vec!["f".into(); 30], &[]);
        assert_eq!(v.height(400.0), 180.0);
    }

    #[test]
    fn wheel_scrolls_only_inside_and_within_the_content() {
        let mut v = AttachView::default();
        v.set(&vec!["f".into(); 10], &[]);
        v.rect = Rect::new(0.0, 100.0, 300.0, 100.0);
        assert!(!v.wheel(10.0, 10.0, -120));
        assert!(v.wheel(10.0, 150.0, -120_000));
        assert_eq!(v.scroll, v.content_height() - 100.0);
        assert!(v.wheel(10.0, 150.0, 120_000));
        assert_eq!(v.scroll, 0.0);
    }
}
