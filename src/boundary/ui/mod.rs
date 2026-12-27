//! Elementi di interfaccia disegnati dall'app sulla superficie della piattaforma.

pub mod agent_logos;
pub mod aim;
pub mod blink;
pub mod chat;
pub mod conn_list;
pub mod env_popover;
pub mod explorer;
pub mod file_finder;
pub mod form;
pub mod header;
pub mod icons;
pub mod import_picker;
pub mod index_queue;
pub mod launcher;
pub mod menu;
pub mod rich;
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

use crate::boundary::platform::gfx::hex;
use crate::entity::geom::Color;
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

// Ombre, velo e riquadri di popup e modali: `widgets::surface`, `widgets::modal` (#101).
