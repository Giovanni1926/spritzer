//! Elementi di interfaccia disegnati dall'app sulla superficie della piattaforma.

pub mod blink;
pub mod conn_list;
pub mod env_popover;
pub mod explorer;
pub mod file_finder;
pub mod form;
pub mod header;
pub mod index_queue;
pub mod icons;
pub mod launcher;
pub mod menu;
pub mod scrollbar;
pub mod shortcuts;
pub mod structure;
pub mod subagent_panel;
pub mod text_finder;
pub mod titlebar;
pub mod tooltip;
pub mod usage_panel;
pub mod welcome;
pub mod widgets;

use crate::boundary::platform::gfx::{Draw, hex};
use crate::entity::geom::Color;
use crate::entity::layout::Rect;
use crate::entity::theme::Theme;

/// Scala del testo degli explorer (albero, git, agenti, sessioni), in millesimi: unica fonte per
/// disegno e hit test, così le altezze delle righe restano allineate al testo.
static EXPLORER_SCALE_MILLI: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(1000);

pub fn set_explorer_scale(k: f32) {
    let k = if k.is_finite() { k.clamp(0.5, 2.0) } else { 1.0 };
    EXPLORER_SCALE_MILLI.store((k * 1000.0).round() as u32, std::sync::atomic::Ordering::Relaxed);
}

/// Scala corrente del testo degli explorer (1.0 = aspetto di base).
pub fn explorer_scale() -> f32 {
    EXPLORER_SCALE_MILLI.load(std::sync::atomic::Ordering::Relaxed) as f32 / 1000.0
}

/// Misura di base (altezza, margine, larghezza) di un explorer moltiplicata per la scala del testo.
pub fn es(v: f32) -> f32 {
    v * explorer_scale()
}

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
