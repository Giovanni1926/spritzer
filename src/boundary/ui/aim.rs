//! Disegno della freccia da «Invia» ai terminali di destinazione (geometria in
//! `entity/prompt/aim.rs`).

use crate::boundary::platform::gfx::{Color, Draw, hex};
use crate::entity::geom::Rect;
use crate::entity::prompt::aim::{self, Pt};
use crate::entity::style;
use crate::entity::theme::Theme;

const LINE_W: f32 = 2.5;
const HEAD: f32 = 11.0;
/// Quanto dentro la riga arriva la freccia dal lato lontano: dopo il segno del prompt.
const FAR_IN: f32 = 28.0;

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

/// La curva dal pulsante a un terminale.
pub struct Route {
    pts: Vec<Pt>,
    queued: bool,
}

impl Route {
    /// Da «Invia» in `button` alla riga di `to`, dal lato più vicino. Non sale sopra `top`.
    pub fn new(button: Rect, to: Target, top: f32) -> Self {
        let row = to.row;
        let x = if row.x >= button.cx() { row.x - 2.0 } else { row.x + row.w + 2.0 };
        Self::reach(button, to, x, top)
    }

    /// Come [`Route::new`], ma dentro la riga vicino all'altro capo: serve quando il lato più vicino
    /// è coperto da un'altra finestra.
    pub fn far(button: Rect, to: Target, top: f32) -> Self {
        let row = to.row;
        let inside = FAR_IN.min(row.w / 2.0);
        let x = if row.x >= button.cx() { row.x + row.w - inside } else { row.x + inside };
        Self::reach(button, to, x, top)
    }

    fn reach(button: Rect, to: Target, x: f32, top: f32) -> Self {
        Self { pts: aim::curve((button.cx(), button.y - 2.0), (x, to.row.cy()), top), queued: to.queued }
    }

    pub fn points(&self) -> &[Pt] {
        &self.pts
    }

    /// Dove arriva la punta.
    pub fn arrival(&self) -> Pt {
        self.pts.last().copied().unwrap_or_default()
    }
}

fn color(t: &Theme, queued: bool) -> Color {
    hex(if queued { t.warn } else { t.accent })
}

/// Accende i terminali che riceveranno il prompt e la riga dove arriverà.
pub fn light(d: &mut Draw, t: &Theme, targets: &[Target]) {
    for g in targets {
        let c = color(t, g.queued);
        d.outline_round(g.pane.x, g.pane.y, g.pane.w, g.pane.h, style::RADIUS_PANE, c, 2.0);
        d.fill(g.row.x, g.row.y, g.row.w, g.row.h, c.with_alpha(0.18));
    }
}

/// Disegna le curve spostate di `shift`; `secs` muove il tratteggio.
pub fn arrows(d: &mut Draw, t: &Theme, routes: &[Route], shift: Pt, secs: f32) {
    for route in routes {
        let c = color(t, route.queued);
        let pts: Vec<Pt> = route.pts.iter().map(|p| (p.0 + shift.0, p.1 + shift.1)).collect();
        let Some(&to) = pts.last() else { continue };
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arrow_reaches_the_near_side_or_the_far_one() {
        let row = Rect::new(100.0, 50.0, 400.0, 20.0);
        let to = Target { pane: Rect::new(98.0, 20.0, 404.0, 300.0), row, queued: false };
        let at = |x: f32| Rect::new(x, 500.0, 60.0, 28.0);
        // Pulsante a destra dell'inizio della riga: arriva in fondo; il lato lontano è l'inizio.
        assert_eq!(Route::new(at(700.0), to, 4.0).arrival(), (502.0, 60.0));
        assert_eq!(Route::far(at(700.0), to, 4.0).arrival(), (128.0, 60.0));
        assert_eq!(Route::new(at(0.0), to, 4.0).arrival(), (98.0, 60.0));
        assert_eq!(Route::far(at(0.0), to, 4.0).arrival(), (472.0, 60.0));
    }
}
