//! Scrollbar sottile a tema, comune a editor, griglia dei risultati, messaggi, visualizzatore e
//! pannello impostazioni. Una `Bar` descrive una barra (verticale o orizzontale) per un
//! contenuto che scorre: sa disegnarsi, dire se un punto è sul pollice o sulla traccia e
//! convertire lo spostamento del mouse in scorrimento. Non tiene stato di trascinamento: il
//! chiamante conserva lo scarto (`off`) restituito da [`Bar::press`] e lo passa a [`Bar::drag`].

use crate::boundary::platform::gfx::{Draw, hex};
use crate::entity::layout::Rect;
use crate::entity::theme::Theme;

/// Lunghezza minima del pollice.
pub const MIN_THUMB: f32 = 28.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bar {
    pub vertical: bool,
    /// Traccia: lunga quanto l'area visibile lungo l'asse, spessa `BAR`.
    pub track: Rect,
    /// Dimensione visibile del contenuto lungo l'asse.
    pub view: f32,
    /// Scorrimento massimo (0 = niente da scorrere).
    pub max: f32,
    pub scroll: f32,
}

/// Esito di una pressione sulla barra.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Hit {
    /// Sul pollice: `off` è la distanza del punto dall'inizio del pollice.
    Thumb { off: f32 },
    /// Sulla traccia fuori dal pollice: `forward` = oltre il pollice (verso il fondo/destra).
    Track { forward: bool },
}

impl Bar {
    /// `None` se il contenuto non eccede (barra invisibile).
    pub fn new(vertical: bool, track: Rect, view: f32, max: f32, scroll: f32) -> Option<Bar> {
        if max > 0.0 && view > 0.0 {
            Some(Bar { vertical, track, view, max, scroll: scroll.clamp(0.0, max) })
        } else {
            None
        }
    }

    fn start(&self) -> f32 {
        if self.vertical { self.track.y } else { self.track.x }
    }

    fn len(&self) -> f32 {
        if self.vertical { self.track.h } else { self.track.w }
    }

    pub fn thumb_len(&self) -> f32 {
        let len = self.len();
        (len * len / (self.max + self.view)).max(MIN_THUMB).min(len)
    }

    /// Rettangolo (di hit test, spesso quanto la traccia) del pollice.
    pub fn thumb(&self) -> Rect {
        let free = (self.len() - self.thumb_len()).max(0.0);
        let p = self.start() + free * self.scroll / self.max;
        if self.vertical {
            Rect::new(self.track.x, p, self.track.w, self.thumb_len())
        } else {
            Rect::new(p, self.track.y, self.thumb_len(), self.track.h)
        }
    }

    fn along(&self, x: f32, y: f32) -> f32 {
        if self.vertical { y } else { x }
    }

    pub fn on_track(&self, x: f32, y: f32) -> bool {
        self.track.contains(x, y)
    }

    /// Pressione in (x, y): `None` fuori dalla traccia.
    pub fn press(&self, x: f32, y: f32) -> Option<Hit> {
        if !self.on_track(x, y) {
            return None;
        }
        let t = self.thumb();
        if t.contains(x, y) {
            return Some(Hit::Thumb { off: self.along(x, y) - self.along(t.x, t.y) });
        }
        Some(Hit::Track { forward: self.along(x, y) > self.along(t.x, t.y) })
    }

    /// Scorrimento che porta l'inizio del pollice alla coordinata `along` (mouse meno `off`).
    pub fn scroll_for(&self, along: f32) -> f32 {
        let free = (self.len() - self.thumb_len()).max(1.0);
        ((along - self.start()) / free * self.max).clamp(0.0, self.max)
    }

    /// Scorrimento durante il trascinamento: mouse in (x, y), `off` da [`Hit::Thumb`].
    pub fn drag(&self, off: f32, x: f32, y: f32) -> f32 {
        self.scroll_for(self.along(x, y) - off)
    }

    /// Scorrimento dopo un click sulla traccia: una pagina (meno una piccola sovrapposizione).
    pub fn page(&self, forward: bool) -> f32 {
        let step = (self.view * 0.9).max(1.0);
        (if forward { self.scroll + step } else { self.scroll - step }).clamp(0.0, self.max)
    }

    /// Il punto è vicino al pollice (la stessa zona che lo evidenzia al passaggio del mouse).
    pub fn near_thumb(&self, x: f32, y: f32) -> bool {
        let th = self.thumb();
        if self.vertical {
            Rect::new(th.x - 4.0, th.y, th.w + 8.0, th.h).contains(x, y)
        } else {
            Rect::new(th.x, th.y - 4.0, th.w, th.h + 8.0).contains(x, y)
        }
    }

    /// Disegna il pollice sottile (più largo e marcato col mouse sopra) e, sotto il mouse, una
    /// traccia appena visibile.
    pub fn draw(&self, d: &mut Draw, t: &Theme, hover: Option<(f32, f32)>) {
        let th = self.thumb();
        let near = hover.is_some_and(|(x, y)| self.near_thumb(x, y));
        // Pollice arrotondato col tono `borderStrong` (src/entity/style.rs), `muted` col mouse
        // sopra, come la `.scrollbar` dello studio.
        let (w, c) = if near { (6.0, hex(t.muted).with_alpha(0.7)) } else { (4.0, hex(crate::entity::style::tones(t).border_strong)) };
        if self.vertical {
            d.fill_round(self.track.x + self.track.w - w - 3.0, th.y, w, th.h, w / 2.0, c);
        } else {
            d.fill_round(th.x, self.track.y + self.track.h - w - 3.0, th.w, w, w / 2.0, c);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v() -> Bar {
        // Traccia verticale alta 200, contenuto 600 (max 400), scroll a metà.
        Bar::new(true, Rect::new(90.0, 10.0, 10.0, 200.0), 200.0, 400.0, 200.0).unwrap()
    }

    #[test]
    fn nessuna_barra_senza_eccesso() {
        assert!(Bar::new(true, Rect::new(0.0, 0.0, 10.0, 100.0), 100.0, 0.0, 0.0).is_none());
        // Contenuto più piccolo della vista (max negativo, es. finestra allargata): None senza panic.
        assert!(Bar::new(false, Rect::new(0.0, 0.0, 100.0, 10.0), 100.0, -512.0, 0.0).is_none());
    }

    #[test]
    fn dimensione_e_posizione_del_pollice() {
        let b = v();
        // 200*200/600 = 66.67
        assert!((b.thumb_len() - 200.0 * 200.0 / 600.0).abs() < 0.01);
        let t = b.thumb();
        assert!((t.y - (10.0 + (200.0 - t.h) / 2.0)).abs() < 0.01);
        let top = Bar { scroll: 0.0, ..b }.thumb();
        assert_eq!(top.y, 10.0);
        let end = Bar { scroll: 400.0, ..b }.thumb();
        assert!((end.y + end.h - 210.0).abs() < 0.01);
    }

    #[test]
    fn pollice_minimo() {
        let b = Bar::new(true, Rect::new(0.0, 0.0, 10.0, 200.0), 200.0, 100000.0, 0.0).unwrap();
        assert_eq!(b.thumb_len(), MIN_THUMB);
    }

    #[test]
    fn spostamento_in_scorrimento() {
        let b = v();
        let t = b.thumb();
        let Some(Hit::Thumb { off }) = b.press(95.0, t.y + 5.0) else { panic!() };
        assert!((off - 5.0).abs() < 0.01);
        // Mouse sul punto dove sta già: stesso scorrimento.
        assert!((b.drag(off, 95.0, t.y + 5.0) - 200.0).abs() < 0.01);
        // Oltre i limiti: clamp.
        assert_eq!(b.drag(off, 95.0, -500.0), 0.0);
        assert_eq!(b.drag(off, 95.0, 5000.0), 400.0);
        // Spostare il mouse di tutta la corsa libera = scorrimento massimo.
        let free = 200.0 - b.thumb_len();
        assert!((b.drag(off, 95.0, t.y + 5.0 + free / 2.0) - 400.0).abs() < 0.01);
    }

    #[test]
    fn orizzontale() {
        let b = Bar::new(false, Rect::new(0.0, 90.0, 200.0, 10.0), 200.0, 200.0, 0.0).unwrap();
        assert_eq!(b.thumb().x, 0.0);
        assert!((b.drag(0.0, 50.0, 95.0) - 50.0 / (200.0 - b.thumb_len()) * 200.0).abs() < 0.01);
    }

    #[test]
    fn hit_test() {
        let b = v();
        let t = b.thumb();
        assert!(b.press(50.0, 50.0).is_none());
        assert!(matches!(b.press(95.0, t.y + 1.0), Some(Hit::Thumb { .. })));
        assert_eq!(b.press(95.0, 11.0), Some(Hit::Track { forward: false }));
        assert_eq!(b.press(95.0, 209.0), Some(Hit::Track { forward: true }));
        assert!(b.on_track(95.0, 11.0));
    }

    #[test]
    fn pagina() {
        let b = v();
        assert_eq!(b.page(true), 380.0);
        assert_eq!(b.page(false), 20.0);
        let top = Bar { scroll: 0.0, ..b };
        assert_eq!(top.page(false), 0.0);
        let end = Bar { scroll: 400.0, ..b };
        assert_eq!(end.page(true), 400.0);
    }
}
