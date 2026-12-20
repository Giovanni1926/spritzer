//! Geometria della cornice della finestra che non dipende dallo stato dell'app: pulsante di
//! chiusura del pannello impostazioni. Le tab dei terminali e i controlli della finestra sono
//! nella barra del titolo (`entity::titlebar`).

use crate::entity::geom::Rect;

/// Zona della «✕» in alto a destra del pannello impostazioni `r`.
pub fn settings_close_rect(r: Rect) -> Rect {
    Rect::new(r.x + r.w - 40.0, r.y + 12.0, 30.0, 30.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// La «✕» del pannello impostazioni è un quadrato di 30 DIP in alto a destra.
    #[test]
    fn settings_close_top_right() {
        let c = settings_close_rect(Rect::new(50.0, 40.0, 600.0, 400.0));
        assert_eq!(c, Rect::new(610.0, 52.0, 30.0, 30.0));
    }
}
