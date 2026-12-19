//! Trascinamento dell'intestazione di un terminale su un altro per scambiarli: stato e regole
//! pure (soglia, condizioni di avvio, destinazione, rilascio). Il collegamento al mouse, a `Esc`
//! e al disegno è in `mouse.rs`, `keys.rs` e `paint.rs`.

use crate::entity::layout::{PaneId, Rect};

/// Spostamento minimo (DIP, su un asse) dalla pressione perché parta il trascinamento: sotto
/// resta un click normale sull'intestazione.
pub(super) const THRESHOLD: f32 = 5.0;

/// Dove verrebbe rilasciato il terminale trascinato.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum DropTarget {
    /// Un altro terminale della pagina: i due si scambiano di posto. Vale anche per il riquadro
    /// dei terminali in background (si scambia con il terminale che mostra, il riquadro segue).
    Pane(PaneId),
    // Le tab dei terminali in background nella barra in alto saranno un'altra variante (#91).
}

/// Trascinamento in corso dell'intestazione di un terminale.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct PaneDrag {
    /// Terminale trascinato.
    pub(super) id: PaneId,
    /// Punto della pressione (DIP).
    start: (f32, f32),
    /// Ultima posizione del mouse (DIP): l'etichetta col nome la segue.
    pub(super) pos: (f32, f32),
    /// Oltre la soglia: etichetta, evidenziazione e cursore di spostamento.
    pub(super) active: bool,
    /// Destinazione sotto il mouse (solo se attivo).
    pub(super) target: Option<DropTarget>,
}

impl PaneDrag {
    /// Pressione sull'intestazione del terminale `id` nel punto (x, y): trascinamento in attesa.
    pub(super) fn press(id: PaneId, x: f32, y: f32) -> Self {
        Self { id, start: (x, y), pos: (x, y), active: false, target: None }
    }

    /// Movimento del mouse. Parte quando si supera la soglia e `can_start` lo permette (vedi
    /// [`can_start`]); poi la destinazione segue il mouse fra i riquadri `rects` della pagina.
    /// Restituisce true se va ridisegnato.
    pub(super) fn moved(&mut self, x: f32, y: f32, can_start: bool, rects: &[(PaneId, Rect)]) -> bool {
        self.pos = (x, y);
        if !self.active {
            if !can_start || !past_threshold(self.start, self.pos) {
                return false;
            }
            self.active = true;
        }
        self.target = drop_target(self.id, rects, x, y);
        true
    }

    /// Rilascio: la coppia da scambiare (trascinato, destinazione), se il trascinamento era
    /// partito e il mouse è su un altro terminale; `None` annulla (rilascio sullo stesso
    /// terminale, fuori dai terminali o click senza trascinamento).
    pub(super) fn release(&self) -> Option<(PaneId, PaneId)> {
        match (self.active, self.target) {
            (true, Some(DropTarget::Pane(b))) if b != self.id => Some((self.id, b)),
            _ => None,
        }
    }
}

/// Il mouse si è spostato dalla pressione oltre la soglia, su almeno un asse.
pub(super) fn past_threshold(start: (f32, f32), pos: (f32, f32)) -> bool {
    (pos.0 - start.0).abs() >= THRESHOLD || (pos.1 - start.1).abs() >= THRESHOLD
}

/// Il trascinamento può partire: almeno due terminali nella pagina e nessuno in zoom (anche lo
/// zoom implicito con il browser aperto, che mostra un solo terminale).
pub(super) fn can_start(zoomed: bool, live_panes: usize) -> bool {
    !zoomed && live_panes >= 2
}

/// Terminale della pagina sotto il punto, diverso da quello trascinato.
pub(super) fn drop_target(dragged: PaneId, rects: &[(PaneId, Rect)], x: f32, y: f32) -> Option<DropTarget> {
    rects.iter().find(|(_, r)| r.contains(x, y)).map(|(id, _)| *id).filter(|id| *id != dragged).map(DropTarget::Pane)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rects() -> Vec<(PaneId, Rect)> {
        vec![(PaneId(1), Rect::new(0.0, 30.0, 100.0, 100.0)), (PaneId(2), Rect::new(104.0, 30.0, 100.0, 100.0)), (PaneId(3), Rect::new(0.0, 134.0, 204.0, 100.0))]
    }

    #[test]
    fn threshold_needs_five_dip_on_one_axis() {
        assert!(!past_threshold((10.0, 10.0), (10.0, 10.0)));
        assert!(!past_threshold((10.0, 10.0), (14.0, 6.5)));
        assert!(past_threshold((10.0, 10.0), (15.0, 10.0)));
        assert!(past_threshold((10.0, 10.0), (10.0, 4.0)));
    }

    #[test]
    fn small_move_stays_a_click() {
        let mut d = PaneDrag::press(PaneId(1), 50.0, 40.0);
        assert!(!d.moved(53.0, 42.0, true, &rects()));
        assert!(!d.active);
        assert_eq!(d.release(), None);
    }

    #[test]
    fn drag_onto_other_pane_swaps() {
        let mut d = PaneDrag::press(PaneId(1), 50.0, 40.0);
        assert!(d.moved(150.0, 80.0, true, &rects()));
        assert!(d.active);
        assert_eq!(d.target, Some(DropTarget::Pane(PaneId(2))));
        assert_eq!(d.release(), Some((PaneId(1), PaneId(2))));
        // La destinazione segue il mouse.
        d.moved(20.0, 200.0, true, &rects());
        assert_eq!(d.release(), Some((PaneId(1), PaneId(3))));
    }

    #[test]
    fn release_on_same_pane_or_outside_cancels() {
        let mut d = PaneDrag::press(PaneId(1), 50.0, 40.0);
        d.moved(80.0, 90.0, true, &rects());
        assert!(d.active);
        assert_eq!(d.target, None);
        assert_eq!(d.release(), None);
        // Fuori dai pane (barra delle tab, explorer, editor): nessuna destinazione.
        d.moved(150.0, 5.0, true, &rects());
        assert_eq!(d.release(), None);
        d.moved(-40.0, 80.0, true, &rects());
        assert_eq!(d.release(), None);
        // Nello spazio fra due pane.
        d.moved(102.0, 80.0, true, &rects());
        assert_eq!(d.release(), None);
    }

    #[test]
    fn single_pane_or_zoom_never_starts() {
        assert!(!can_start(false, 1));
        assert!(!can_start(true, 3));
        assert!(!can_start(false, 0));
        assert!(can_start(false, 2));
        let mut d = PaneDrag::press(PaneId(1), 50.0, 40.0);
        assert!(!d.moved(150.0, 80.0, can_start(true, 3), &rects()));
        assert!(!d.active);
        assert_eq!(d.release(), None);
    }

    #[test]
    fn started_drag_continues_without_rechecking() {
        let mut d = PaneDrag::press(PaneId(2), 150.0, 40.0);
        assert!(d.moved(150.0, 60.0, true, &rects()));
        assert!(d.moved(20.0, 60.0, false, &rects()));
        assert_eq!(d.release(), Some((PaneId(2), PaneId(1))));
    }

    #[test]
    fn deck_pane_is_a_normal_target() {
        // Il riquadro dei terminali in background è una foglia come le altre: il trascinato si
        // scambia con il terminale che vi è mostrato (qui il 3).
        let mut d = PaneDrag::press(PaneId(1), 50.0, 40.0);
        d.moved(100.0, 180.0, true, &rects());
        assert_eq!(drop_target(PaneId(1), &rects(), 100.0, 180.0), Some(DropTarget::Pane(PaneId(3))));
        assert_eq!(d.release(), Some((PaneId(1), PaneId(3))));
    }
}
