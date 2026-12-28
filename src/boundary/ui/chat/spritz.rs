//! L'attesa mentre l'agente ragiona (#245), nella coda del registro: l'arancia che diventa spritz
//! (`src/entity/chat/spritz.rs`), un verbo napoletano e da quanto sta ragionando.
//!
//! I fotogrammi li fa scorrere il timer di `src/control/app/anim_glue.rs`: qui il fotogramma si
//! ricava dall'ora, e con le animazioni di Windows spente resta lo spritz pronto.

use crate::boundary::platform::gfx::{Color, Draw, hex};
use crate::boundary::ui::subagent_panel::fmt_duration;
use crate::entity::chat::spritz::{self, SIZE, STILL, Verbs};
use crate::entity::geom::Rect;
use crate::entity::theme::Theme;
use std::cell::RefCell;

/// Lato del disegno in DIP, a zoom 1.
const ART: f32 = 48.0;
const GAP: f32 = 12.0;
const VERB_FONT: f32 = 15.0;
const TIME_FONT: f32 = 13.0;

thread_local! {
    /// Verbi usciti di recente, per tutte le conversazioni (il thread è quello dell'interfaccia).
    static VERBS: RefCell<Verbs> = RefCell::default();
}

/// Un ragionamento in corso, con il suo verbo.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Reasoning {
    /// Inizio, millisecondi Unix.
    since: u64,
    verb: &'static str,
}

impl Reasoning {
    /// Il ragionamento cominciato a `since`: se è lo stesso di `before` tiene il suo verbo,
    /// altrimenti ne esce uno nuovo.
    pub(super) fn follow(before: Option<Self>, since: u64) -> Self {
        before.filter(|r| r.since == since).unwrap_or_else(|| {
            let random = getrandom::u64().unwrap_or(since);
            Self { since, verb: VERBS.with_borrow_mut(|v| v.pick(random)) }
        })
    }
}

/// Lato di una cella in pixel fisici: intero a ogni DPI, così la pixel art resta netta.
fn cell_px(zoom: f32, scale: f32) -> f32 {
    (ART / SIZE as f32 * zoom * scale).round().max(1.0)
}

/// Altezza in DIP che serve nella coda.
pub(super) fn height(zoom: f32, scale: f32) -> f32 {
    (ART * zoom).max(cell_px(zoom, scale) / scale * SIZE as f32)
}

/// `now` in millisecondi Unix; `animated`: «Effetti di animazione» di Windows acceso.
pub(super) fn draw(d: &mut Draw, t: &Theme, r: Rect, zoom: f32, what: Reasoning, now: u64, animated: bool) {
    let elapsed = now.saturating_sub(what.since);
    let grid = spritz::frame(if animated { spritz::frame_at(elapsed) } else { STILL });
    let scale = d.r.dpi / 96.0;
    let cell = cell_px(zoom, scale) / scale;
    let art = cell * SIZE as f32;
    let snap = |v: f32| (v * scale).round() / scale;
    let (ox, oy) = (snap(r.x), snap(r.y + (r.h - art) / 2.0));
    for (x, y, n, c) in spritz::runs(&grid) {
        let Some((rgb, alpha)) = c.paint() else { continue };
        let color: Color = hex(rgb.unwrap_or(t.fg)).with_alpha(alpha);
        d.fill(ox + x as f32 * cell, oy + y as f32 * cell, n as f32 * cell, cell, color);
    }
    let mut x = ox + art + GAP * zoom;
    let verb = format!("{}…", what.verb);
    let time = fmt_duration(elapsed);
    for (text, color, size, semibold) in [(&verb, t.fg, VERB_FONT, true), (&time, crate::entity::style::secondary(t), TIME_FONT, false)] {
        let room = (r.x + r.w - x).max(0.0);
        d.ui_text_sized(text, x, r.y, room, r.h, hex(color), size * zoom, semibold);
        x += d.r.ui_text_width_sized(text, size * zoom, semibold) + GAP * zoom;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cells_are_whole_pixels_at_every_dpi() {
        for (zoom, scale, px) in [(1.0, 1.0, 2.0), (1.0, 1.25, 3.0), (1.0, 1.5, 3.0), (1.0, 2.0, 4.0), (0.7, 1.0, 1.0), (1.5, 1.0, 3.0)] {
            assert_eq!(cell_px(zoom, scale), px, "zoom {zoom}, scala {scale}");
        }
        assert_eq!(height(1.0, 1.0), ART);
        assert!(height(1.0, 1.25) >= 3.0 / 1.25 * SIZE as f32);
    }

    #[test]
    fn a_verb_lasts_as_long_as_its_reasoning() {
        let first = Reasoning::follow(None, 10);
        assert_eq!(Reasoning::follow(Some(first), 10), first);
        let next = Reasoning::follow(Some(first), 20);
        assert_ne!(next.verb, first.verb);
    }
}
