//! Elenco degli allegati della finestra del prompt (#182), sotto il «Prima»: una riga per voce con
//! «×» e le note dei rifiuti. Il modello sta in `entity::prompt::attachments`, lettura dei file e
//! «Dopo» in `control/app/prompt_attach_glue.rs`: qui si disegna e si dice dove si può rilasciare.

use super::Explorer;
use super::editor::{Editor, selection_lines};
use crate::boundary::platform::gfx::{Draw, hex};
use crate::boundary::ui::widgets;
use crate::entity::geom::Raster;
use crate::entity::layout::Rect;
use crate::entity::style::glyph::Zone;
use crate::entity::style::{self, tones};
use crate::entity::theme::Theme;
use std::path::Path;
use std::sync::Arc;

const PAD: f32 = 12.0;
const ROW_H: f32 = 24.0;
const CLOSE_W: f32 = 24.0;
/// Miniatura di uno screenshot nell'elenco: spazio massimo e riga che occupa (#183).
const THUMB_MAX_W: f32 = 96.0;
const THUMB_MAX_H: f32 = 60.0;
const THUMB_ROW_H: f32 = 68.0;

/// Riga dell'elenco degli allegati: l'etichetta e, per uno screenshot, la miniatura.
#[derive(Clone, Debug, PartialEq)]
pub struct AttachRow {
    pub label: String,
    pub thumb: Option<Arc<Raster>>,
}

impl AttachRow {
    pub fn text(label: impl Into<String>) -> Self {
        Self { label: label.into(), thumb: None }
    }
}

/// Voci e note mostrate, con lo scorrimento.
#[derive(Default)]
pub(super) struct AttachView {
    rows: Vec<AttachRow>,
    notes: Vec<String>,
    scroll: f32,
    rect: Rect,
}

fn row_height(row: &AttachRow) -> f32 {
    if row.thumb.is_some() { THUMB_ROW_H } else { ROW_H }
}

/// Larghezza e altezza a cui disegnare la miniatura nella riga: proporzioni conservate, mai
/// ingrandita oltre i suoi pixel.
fn thumb_size(thumb: &Raster) -> (f32, f32) {
    let (w, h) = thumb.size_dip();
    if w <= 0.0 || h <= 0.0 {
        return (0.0, 0.0);
    }
    let s = (THUMB_MAX_W / w).min(THUMB_MAX_H / h).min(1.0);
    (w * s, h * s)
}

impl AttachView {
    fn set(&mut self, rows: &[AttachRow], notes: &[String]) -> bool {
        if self.rows == rows && self.notes == notes {
            return false;
        }
        self.rows = rows.to_vec();
        self.notes = notes.to_vec();
        true
    }

    fn content_height(&self) -> f32 {
        let rows: f32 = self.rows.iter().map(row_height).sum();
        match self.rows.len() + self.notes.len() {
            0 => 0.0,
            _ => rows + self.notes.len() as f32 * ROW_H + 8.0,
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
        let mut y = r.y + 4.0 - self.scroll;
        for (i, row) in self.rows.iter().enumerate() {
            let rh = row_height(row);
            if y + rh > r.y && y < r.y + r.h {
                let mut label_x = r.x + PAD;
                if let Some(thumb) = &row.thumb {
                    let (tw, th) = thumb_size(thumb);
                    if tw > 0.0 && th > 0.0 {
                        let tx = r.x + PAD;
                        let ty = y + ((rh - th) / 2.0).max(0.0);
                        d.fill(tx - 1.0, ty - 1.0, tw + 2.0, th + 2.0, hex(o.border));
                        d.image(thumb, tx, ty, tw, th, 1.0);
                        label_x = tx + tw + 8.0;
                    }
                }
                let text_w = (r.x + r.w - PAD - CLOSE_W - label_x).max(0.0);
                d.push_clip(label_x, y, text_w, rh);
                d.ui_text(&row.label, label_x, style::center_y(y, rh, 18.0), text_w + 8.0, 20.0, hex(t.fg));
                d.pop_clip();
                let br = Rect::new(r.x + r.w - PAD - CLOSE_W, y + (rh - ROW_H) / 2.0, CLOSE_W, ROW_H);
                if y >= r.y && y + rh <= r.y + r.h {
                    let hov = hover.is_some_and(|(x, y)| br.contains(x, y));
                    widgets::close_glyph(d, t, br, Zone::Chrome, hov);
                    hits.push((Some(i), br));
                }
            }
            y += rh;
        }
        // Una sola «×», sulla prima nota, le toglie tutte.
        for (k, note) in self.notes.iter().enumerate() {
            if y + ROW_H > r.y && y < r.y + r.h {
                let text_w = (r.w - 2.0 * PAD - CLOSE_W).max(0.0);
                d.push_clip(r.x + PAD, y, text_w, ROW_H);
                d.ui_text(note, r.x + PAD, style::center_y(y, ROW_H, 18.0), text_w + 8.0, 20.0, hex(t.warn));
                d.pop_clip();
                let br = Rect::new(r.x + r.w - PAD - CLOSE_W, y, CLOSE_W, ROW_H);
                if k == 0 && y >= r.y && y + ROW_H <= r.y + r.h {
                    let hov = hover.is_some_and(|(x, y)| br.contains(x, y));
                    widgets::close_glyph(d, t, br, Zone::Chrome, hov);
                    hits.push((None, br));
                }
            }
            y += ROW_H;
        }
        d.pop_clip();
        hits
    }
}

impl Explorer {
    /// Voci e note degli allegati nella finestra del prompt; true se è cambiato qualcosa.
    pub fn set_prompt_attachments(&mut self, rows: &[AttachRow], notes: &[String]) -> bool {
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
        assert!(v.set(&[AttachRow::text("a.rs")], &[]));
        assert!(!v.set(&[AttachRow::text("a.rs")], &[]));
        assert_eq!(v.height(400.0), ROW_H + 8.0);
        v.set(&vec![AttachRow::text("f"); 30], &[]);
        assert_eq!(v.height(400.0), 180.0);
    }

    #[test]
    fn screenshot_row_takes_space_for_the_thumbnail() {
        let mut v = AttachView::default();
        let thumb = Arc::new(Raster { w: 133, h: 100, pixels: vec![0; 133 * 100 * 4], scale: 1.0 });
        v.set(&[AttachRow { label: "Screenshot: `a.png`".into(), thumb: Some(thumb) }], &[]);
        assert_eq!(v.height(400.0), THUMB_ROW_H + 8.0);
        // 133×100 dentro 96×60: restano le proporzioni.
        let (w, h) = thumb_size(v.rows[0].thumb.as_ref().unwrap());
        assert!((h - 60.0).abs() < 0.01 && (w - 79.8).abs() < 0.1, "{w}×{h}");
    }

    #[test]
    fn wheel_scrolls_only_inside_and_within_the_content() {
        let mut v = AttachView::default();
        v.set(&vec![AttachRow::text("f"); 10], &[]);
        v.rect = Rect::new(0.0, 100.0, 300.0, 100.0);
        assert!(!v.wheel(10.0, 10.0, -120));
        assert!(v.wheel(10.0, 150.0, -120_000));
        assert_eq!(v.scroll, v.content_height() - 100.0);
        assert!(v.wheel(10.0, 150.0, 120_000));
        assert_eq!(v.scroll, 0.0);
    }
}
