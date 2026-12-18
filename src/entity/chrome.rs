//! Geometria della cornice della finestra che non dipende dallo stato dell'app: pulsanti di
//! chiusura delle tab e del pannello impostazioni.

use crate::entity::geom::Rect;

/// Larghezza della «×» in fondo a una tab della barra in alto.
pub const TAB_CLOSE_W: f32 = 14.0;

/// Zona della «×» in fondo alla tab `r` della barra in alto.
pub fn tab_close_rect(r: Rect) -> Rect {
    Rect::new(r.x + r.w - TAB_CLOSE_W - 3.0, r.y, TAB_CLOSE_W, r.h)
}

/// Zona della «✕» in alto a destra del pannello impostazioni `r`.
pub fn settings_close_rect(r: Rect) -> Rect {
    Rect::new(r.x + r.w - 40.0, r.y + 12.0, 30.0, 30.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// La «×» sta in fondo alla tab, a 3 DIP dal bordo destro, alta quanto la tab.
    #[test]
    fn tab_close_at_right_end() {
        let c = tab_close_rect(Rect::new(100.0, 0.0, 120.0, 28.0));
        assert_eq!(c, Rect::new(203.0, 0.0, TAB_CLOSE_W, 28.0));
        assert!(c.contains(210.0, 14.0));
        assert!(!c.contains(150.0, 14.0));
    }

    /// La «✕» del pannello impostazioni è un quadrato di 30 DIP in alto a destra.
    #[test]
    fn settings_close_top_right() {
        let c = settings_close_rect(Rect::new(50.0, 40.0, 600.0, 400.0));
        assert_eq!(c, Rect::new(610.0, 52.0, 30.0, 30.0));
    }
}
