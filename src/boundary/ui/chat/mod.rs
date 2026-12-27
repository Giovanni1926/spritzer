//! Conversazione con un agente dentro un pane (#243): disposizione delle sue parti e disegno.
//!
//! Il pane si divide in tre fasce, calcolate solo da [`parts`]: il registro dei messaggi
//! ([`log`], con i blocchi in [`block`]), la riga di stato e il campo per scrivere (tutti e due in
//! [`composer`]). Ogni parte tiene il proprio stato di vista e non conosce l'altra: si parlano attraverso il modello
//! ([`Conversation`]) e chi le possiede (`src/control/app/chat_glue.rs`).
//!
//! A ogni frame prima si dispone ([`View::layout`], che misura il testo con il `Renderer`), poi si
//! disegna ([`View::draw`], che non cambia nulla). Rotella, tasti e finestra dell'IME usano le
//! misure dell'ultima disposizione.

pub mod block;
pub mod composer;
mod file_card;
pub mod log;
mod steps;
mod track;
pub mod usage;

use crate::boundary::platform::gfx::{Draw, Renderer};
use crate::entity::chat::{Conversation, Engine};
use crate::entity::geom::Rect;
use crate::entity::theme::Theme;

/// Larghezza massima della colonna di testo: righe più lunghe si leggono male.
pub const COLUMN_W: f32 = 700.0;
/// Margine ai lati della colonna.
pub const SIDE_PAD: f32 = 20.0;
/// Riga di stato sopra il campo.
pub const STATUS_H: f32 = 28.0;
/// Spazio sotto il campo.
pub const BOTTOM_PAD: f32 = 12.0;
/// Il campo occupa al massimo questa parte del pane.
const COMPOSER_MAX: f32 = 1.0 / 3.0;
/// Sotto questa altezza del registro la riga di stato sparisce: prima si legge, poi si decora.
const LOG_MIN_H: f32 = 60.0;
/// Font dell'interfaccia (nome della famiglia per `Renderer::text_layout`).
const UI_FONT: &str = "Segoe UI";

/// Fasce del pane, dall'alto in basso.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Parts {
    /// Registro dei messaggi: largo quanto il pane, così la rotella e la barra valgono ovunque.
    pub log: Rect,
    /// Riga di stato (altezza 0 se il pane è troppo basso).
    pub status: Rect,
    /// Campo per scrivere.
    pub composer: Rect,
}

/// Colonna di testo dentro `area`: centrata, larga al più [`COLUMN_W`].
pub fn column(area: Rect) -> Rect {
    let pad = SIDE_PAD.min(area.w * 0.05);
    let w = (area.w - 2.0 * pad).clamp(0.0, COLUMN_W);
    Rect::new(area.x + (area.w - w) / 2.0, area.y, w, area.h)
}

/// Divide il corpo del pane; `wanted` è l'altezza che il campo vorrebbe per il suo testo. Tutte le
/// misure restano dentro `body`, anche in un pane minuscolo.
pub fn parts(body: Rect, wanted: f32) -> Parts {
    let col = column(body);
    let bottom = BOTTOM_PAD.min(body.h * 0.1);
    let room = (body.h - bottom).max(0.0);
    let limit = (body.h * COMPOSER_MAX).max(composer::MIN_H).min(room);
    let field = wanted.max(composer::MIN_H).min(limit);
    let above = room - field;
    let status = if above >= STATUS_H + LOG_MIN_H { STATUS_H } else { 0.0 };
    let log_h = above - status;
    Parts {
        log: Rect::new(body.x, body.y, body.w, log_h),
        status: Rect::new(col.x, body.y + log_h, col.w, status),
        composer: Rect::new(col.x, body.y + above, col.w, field),
    }
}

/// Stato di vista di una conversazione aperta in un pane.
#[derive(Default)]
pub struct View {
    pub log: log::Log,
    pub composer: composer::Composer,
    parts: Parts,
}

impl View {
    /// Dispone la conversazione nel corpo `body` del pane. `composing` è il testo in composizione
    /// dall'IME, se la tastiera è qui.
    pub fn layout(&mut self, r: &Renderer, body: Rect, conv: &Conversation, composing: Option<&str>) {
        let wanted = self.composer.layout(r, column(body).w, composing);
        self.parts = parts(body, wanted);
        self.log.layout(r, self.parts.log, conv);
    }

    /// Fasce dell'ultima disposizione.
    pub fn parts(&self) -> Parts {
        self.parts
    }

    pub fn draw(&self, d: &mut Draw, t: &Theme, engine: Engine, conv: &Conversation, focused: bool) {
        let p = &self.parts;
        self.log.draw(d, t, p.log, engine, focused);
        composer::draw_status(d, t, p.status, conv);
        self.composer.draw(d, t, p.composer, engine, conv, focused);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn inside(body: Rect, r: Rect) -> bool {
        let e = 0.01;
        r.w >= 0.0 && r.h >= 0.0 && r.x >= body.x - e && r.y >= body.y - e && r.x + r.w <= body.x + body.w + e && r.y + r.h <= body.y + body.h + e
    }

    #[test]
    fn colonna_centrata_e_fasce_in_ordine() {
        let body = Rect::new(100.0, 50.0, 1100.0, 800.0);
        let p = parts(body, 0.0);
        assert_eq!((p.composer.x, p.composer.w), (300.0, COLUMN_W));
        assert_eq!((p.log.x, p.log.w), (100.0, 1100.0), "la rotella vale su tutto il pane");
        assert_eq!((p.composer.h, p.status.h), (composer::MIN_H, STATUS_H));
        assert_eq!(p.log.y + p.log.h, p.status.y);
        assert_eq!(p.status.y + p.status.h, p.composer.y);
        assert_eq!(p.composer.y + p.composer.h, 850.0 - BOTTOM_PAD);
    }

    #[test]
    fn il_campo_cresce_fino_a_un_terzo() {
        let body = Rect::new(0.0, 0.0, 600.0, 600.0);
        assert_eq!(parts(body, 120.0).composer.h, 120.0);
        assert_eq!(parts(body, 5000.0).composer.h, 200.0);
    }

    #[test]
    fn un_pane_minuscolo_non_esce_dai_bordi() {
        for (w, h) in [(0.0, 0.0), (10.0, 8.0), (40.0, 30.0), (120.0, 90.0), (300.0, 140.0)] {
            let body = Rect::new(7.0, 9.0, w, h);
            let p = parts(body, 400.0);
            assert!(inside(body, p.log) && inside(body, p.status) && inside(body, p.composer), "{w}x{h}: {p:?}");
        }
        assert_eq!(parts(Rect::new(0.0, 0.0, 300.0, 90.0), 0.0).status.h, 0.0);
    }
}
