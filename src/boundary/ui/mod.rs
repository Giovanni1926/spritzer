//! Elementi di interfaccia disegnati dall'app sulla superficie della piattaforma.

pub mod explorer;
pub mod header;
pub mod icons;
pub mod launcher;
pub mod menu;
pub mod subagent_panel;
pub mod usage_panel;

use crate::boundary::platform::gfx::{Draw, hex};
use crate::entity::geom::Color;
use crate::entity::layout::Rect;
use crate::entity::theme::Theme;

/// Colori (testo, testo secondario) di una voce di lista: attenuati se la voce è disabilitata.
pub(crate) fn item_colors(t: &Theme, enabled: bool) -> (Color, Color) {
    if enabled {
        (hex(t.fg), hex(t.muted))
    } else {
        (hex(t.muted).with_alpha(0.6), hex(t.muted).with_alpha(0.6))
    }
}

/// Ombra leggera: un riquadro scuro semitrasparente sfalsato di `off` px.
pub(crate) fn drop_shadow(d: &mut Draw, r: Rect, off: f32) {
    d.fill(r.x + off, r.y + off, r.w, r.h, hex(0x000000).with_alpha(0.25));
}

/// Velo che attenua tutta la finestra dietro un overlay modale.
pub(crate) fn veil(d: &mut Draw, t: &Theme, w: f32, h: f32, alpha: f32) {
    d.fill(0.0, 0.0, w, h, hex(t.base).with_alpha(alpha));
}
