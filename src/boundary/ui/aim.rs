//! Disegno della freccia da «Invia» ai terminali di destinazione (geometria in
//! `entity/prompt/aim.rs`).

use crate::boundary::platform::gfx::{Draw, hex};
use crate::entity::geom::Rect;
use crate::entity::prompt::aim;
use crate::entity::style;
use crate::entity::theme::Theme;

const LINE_W: f32 = 2.5;
const HEAD: f32 = 11.0;

/// Un terminale che riceverà il prompt.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Target {
    /// Il pane intero.
    pub pane: Rect,
    /// La riga dove arriverà il testo.
    pub row: Rect,
    /// L'agente sta lavorando: il prompt andrà in coda.
    pub queued: bool,
}

/// Accende i terminali `targets` e, con il pulsante `from` a vista, disegna la curva verso ognuno.
/// `secs` muove il tratteggio.
pub fn draw(d: &mut Draw, t: &Theme, from: Option<Rect>, targets: &[Target], secs: f32) {
    for g in targets {
        let c = hex(if g.queued { t.warn } else { t.accent });
        d.outline_round(g.pane.x, g.pane.y, g.pane.w, g.pane.h, style::RADIUS_PANE, c, 2.0);
        d.fill(g.row.x, g.row.y, g.row.w, g.row.h, c.with_alpha(0.18));
        let Some(b) = from else { continue };
        let right = g.row.x >= b.cx();
        let to = (if right { g.row.x - 2.0 } else { g.row.x + g.row.w + 2.0 }, g.row.cy());
        let pts = aim::curve((b.cx(), b.y - 2.0), to, 4.0);
        // Il tratto si ferma alla base della punta.
        let end = pts.iter().rposition(|p| (p.0 - to.0).hypot(p.1 - to.1) >= HEAD * 0.8).unwrap_or(0);
        for dash in aim::dashes(&pts[..=end], aim::phase(secs)) {
            d.polyline(&dash, c, Some(LINE_W));
        }
        if let Some(h) = aim::head(&pts, HEAD) {
            d.polyline(&h, c, None);
        }
    }
}
