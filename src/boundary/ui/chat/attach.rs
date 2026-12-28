//! Allegati del messaggio che si sta scrivendo (#248): le miniature con la «x» in cima al campo e
//! la graffetta nella riga degli strumenti.

use super::composer::{BUTTON_H, BUTTON_PAD, button_rect};
use crate::boundary::platform::gfx::{Draw, decode_image, hex};
use crate::entity::chat::Attachment;
use crate::entity::geom::{Raster, Rect};
use crate::entity::i18n::tr;
use crate::entity::style::{self, ICON_M, RADIUS_CONTROL, glyph, tones};
use crate::entity::theme::Theme;
use std::sync::Arc;

/// Altezza della fascia delle miniature.
pub const STRIP_H: f32 = 56.0;
const CHIP: f32 = 44.0;
const CHIP_GAP: f32 = 8.0;
const PAD: f32 = 12.0;
const CLOSE: f32 = 16.0;
const ATTACH_W: f32 = 28.0;
/// Immagini più grandi restano allegate, senza miniatura.
const THUMB_MAX_BYTES: u64 = 10 * 1024 * 1024;

struct Chip {
    att: Attachment,
    thumb: Option<Arc<Raster>>,
}

#[derive(Default)]
pub struct Attached {
    chips: Vec<Chip>,
    /// Il modello in uso non accetta immagini.
    pub warn: bool,
}

impl Attached {
    pub fn is_empty(&self) -> bool {
        self.chips.is_empty()
    }

    pub fn len(&self) -> usize {
        self.chips.len()
    }

    /// Aggiunge il file, con la miniatura se si legge; lo stesso percorso una volta sola.
    pub fn add(&mut self, att: Attachment) {
        if self.chips.iter().any(|c| c.att.path == att.path) {
            return;
        }
        let small = std::fs::metadata(&att.path).is_ok_and(|m| m.len() <= THUMB_MAX_BYTES);
        let thumb = small.then(|| std::fs::read(&att.path).ok()).flatten().and_then(|b| decode_image(&b).ok()).map(Arc::new);
        self.chips.push(Chip { att, thumb });
    }

    pub fn remove(&mut self, i: usize) {
        if i < self.chips.len() {
            self.chips.remove(i);
        }
    }

    /// Gli allegati presenti, che restano nel campo (la matita di Prompt Cleaner).
    pub fn list(&self) -> Vec<Attachment> {
        self.chips.iter().map(|c| c.att.clone()).collect()
    }

    /// Gli allegati da mandare; il campo resta senza.
    pub fn take(&mut self) -> Vec<Attachment> {
        self.chips.drain(..).map(|c| c.att).collect()
    }

    /// Miniatura `i` del campo `field`.
    fn chip_rect(field: Rect, i: usize) -> Rect {
        Rect::new(field.x + PAD + i as f32 * (CHIP + CHIP_GAP), field.y + PAD, CHIP, CHIP)
    }

    /// «x» nell'angolo della miniatura.
    fn close_rect(field: Rect, i: usize) -> Rect {
        let c = Self::chip_rect(field, i);
        Rect::new(c.x + c.w - CLOSE + 4.0, c.y - 4.0, CLOSE, CLOSE)
    }

    /// «x» sotto il punto, con la posizione dell'allegato.
    pub fn close_at(&self, field: Rect, x: f32, y: f32) -> Option<(usize, Rect)> {
        (0..self.len()).map(|i| (i, Self::close_rect(field, i))).find(|(_, r)| r.contains(x, y))
    }

    pub(super) fn draw(&self, d: &mut Draw, t: &Theme, field: Rect, hover: Option<usize>) {
        let o = tones(t);
        d.push_clip(field.x, field.y, field.w, field.h.min(STRIP_H + 4.0));
        for (i, chip) in self.chips.iter().enumerate() {
            let r = Self::chip_rect(field, i);
            d.fill_round(r.x, r.y, r.w, r.h, RADIUS_CONTROL, hex(o.selected));
            match &chip.thumb {
                Some(img) if img.w > 0 && img.h > 0 => {
                    let k = (r.w / img.w as f32).min(r.h / img.h as f32);
                    let (w, h) = (img.w as f32 * k, img.h as f32 * k);
                    d.image(img, r.x + (r.w - w) / 2.0, r.y + (r.h - h) / 2.0, w, h, 1.0);
                }
                _ => d.glyph(glyph::ATTACH, r.x, r.y, r.w, r.h, ICON_M, hex(t.muted)),
            }
            d.outline_round(r.x, r.y, r.w, r.h, RADIUS_CONTROL, hex(if self.warn { t.warn } else { o.border_strong }), 1.0);
            let x = Self::close_rect(field, i);
            d.fill_round(x.x, x.y, x.w, x.h, x.w / 2.0, hex(o.raised));
            d.outline_round(x.x, x.y, x.w, x.h, x.w / 2.0, hex(o.border_strong), 1.0);
            d.glyph(glyph::CANCEL, x.x, x.y, x.w, x.h, 8.0, hex(if hover == Some(i) { t.err } else { t.fg }));
        }
        if self.warn && !self.is_empty() {
            let at = Self::chip_rect(field, self.len()).x + 4.0;
            let w = field.x + field.w - at - 8.0;
            if w > 40.0 {
                let text = tr("Il modello non accetta immagini");
                d.ui_text_as(text, at, field.y + PAD + 12.0, w, 20.0, hex(t.warn), style::FONT_BODY, false);
            }
        }
        d.pop_clip();
    }
}

/// Graffetta, a sinistra nella riga degli strumenti; vuota se la riga non c'è.
pub(super) fn attach_rect(tools: Rect) -> Rect {
    let h = BUTTON_H.min(tools.h);
    let x = tools.x + BUTTON_PAD;
    Rect::new(x, tools.y, ATTACH_W.min((button_rect(tools).x - x).max(0.0)), h)
}

pub(super) fn draw_attach(d: &mut Draw, t: &Theme, r: Rect, hover: bool) {
    if r.w <= 0.0 || r.h <= 0.0 {
        return;
    }
    if hover {
        d.fill_round(r.x, r.y, r.w, r.h, r.h / 2.0, hex(tones(t).hover_raised));
    }
    d.glyph(glyph::ATTACH, r.x, r.y, r.w, r.h, ICON_M, hex(if hover { t.fg } else { t.muted }));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn att(path: &str) -> Attachment {
        Attachment { path: path.into(), mime: "image/png".into() }
    }

    #[test]
    fn aggiunta_rimozione_e_invio() {
        let mut a = Attached::default();
        a.add(att("C:\\manca\\a.png"));
        a.add(att("C:\\manca\\b.png"));
        a.add(att("C:\\manca\\a.png"));
        assert_eq!(a.len(), 2, "lo stesso file una volta sola");
        let field = Rect::new(10.0, 20.0, 400.0, 120.0);
        let x = Attached::close_rect(field, 1);
        assert_eq!(a.close_at(field, x.x + 2.0, x.y + 2.0).map(|h| h.0), Some(1));
        assert_eq!(a.close_at(field, 300.0, 100.0), None);
        a.remove(0);
        a.remove(9);
        assert_eq!(a.list(), [att("C:\\manca\\b.png")]);
        assert_eq!(a.len(), 1, "l'elenco non svuota il campo");
        assert_eq!(a.take(), [att("C:\\manca\\b.png")]);
        assert!(a.is_empty());
    }
}
