//! Trascinamento dell'intestazione di un terminale su un altro (al centro per scambiarli, vicino a
//! un bordo per metterlo da quel lato) o su una tab in background: stato e regole pure (soglia,
//! condizioni di avvio, destinazione, rilascio). Il collegamento al mouse, a `Esc` e al disegno è
//! in `mouse.rs`, `keys.rs` e `paint.rs`.

use crate::entity::layout::{self, Dir, PaneId, Rect};

/// Spostamento minimo (DIP, su un asse) dalla pressione perché parta il trascinamento: sotto
/// resta un click normale sull'intestazione.
pub(super) const THRESHOLD: f32 = 5.0;

/// Cosa si trova sotto il mouse nella barra delle tab in alto.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct TabHit {
    /// Terminale della tab.
    pub(super) id: PaneId,
    /// True se il terminale è in background (tab fra quelle in alto), false se è nella pagina.
    pub(super) background: bool,
}

/// Dove verrebbe rilasciato il terminale trascinato.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum DropTarget {
    /// Un altro terminale della pagina. Senza lato (centro del riquadro, o la sua tab in alto) i
    /// due si scambiano di posto; con un lato il trascinato si mette lì. Vale anche per il
    /// riquadro dei terminali in background (conta il terminale che mostra, il riquadro segue).
    Pane(PaneId, Option<Dir>),
    /// La tab in alto di un terminale in background: il trascinato va in background al suo posto
    /// e il terminale della tab prende il riquadro del trascinato, col focus.
    Tab(PaneId),
}

impl DropTarget {
    /// Terminale della pagina e lato, se la destinazione è un pane in pagina.
    pub(super) fn pane(self) -> Option<(PaneId, Option<Dir>)> {
        match self {
            DropTarget::Pane(id, side) => Some((id, side)),
            DropTarget::Tab(_) => None,
        }
    }

    /// Tab in background da evidenziare, se la destinazione è una tab in background.
    pub(super) fn tab(self) -> Option<PaneId> {
        match self {
            DropTarget::Tab(id) => Some(id),
            DropTarget::Pane(..) => None,
        }
    }
}

/// Azione da eseguire al rilascio del terminale trascinato.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum DropAction {
    /// Scambia di posto i due terminali della pagina (i riquadri restano).
    SwapPane(PaneId, PaneId),
    /// Mette `dragged` dal lato `side` di `target`.
    MovePane {
        dragged: PaneId,
        target: PaneId,
        side: Dir,
    },
    /// Manda `dragged` in background al posto della tab `tab`, che prende il suo riquadro e il
    /// focus.
    BackgroundTab {
        dragged: PaneId,
        tab: PaneId,
    },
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
    /// [`can_start`]); poi la destinazione segue il mouse fra i riquadri `rects` della pagina e le
    /// tab `tabs` della barra in alto (`fits`: vedi [`drop_target`]). Restituisce true se va
    /// ridisegnato.
    pub(super) fn moved(&mut self, x: f32, y: f32, can_start: bool, rects: &[(PaneId, Rect)], tabs: &[(TabHit, Rect)], fits: &dyn Fn(PaneId, Dir) -> bool) -> bool {
        self.pos = (x, y);
        if !self.active {
            if !can_start || !past_threshold(self.start, self.pos) {
                return false;
            }
            self.active = true;
        }
        self.target = drop_target(self.id, rects, tabs, x, y, fits);
        true
    }

    /// Rilascio: l'azione da eseguire, se il trascinamento era partito e il mouse è su un'altra
    /// destinazione; `None` annulla (rilascio sullo stesso terminale, fuori dalle destinazioni o
    /// click senza trascinamento).
    pub(super) fn release(&self) -> Option<DropAction> {
        match (self.active, self.target) {
            (true, Some(DropTarget::Pane(b, None))) if b != self.id => Some(DropAction::SwapPane(self.id, b)),
            (true, Some(DropTarget::Pane(target, Some(side)))) if target != self.id => Some(DropAction::MovePane { dragged: self.id, target, side }),
            (true, Some(DropTarget::Tab(tab))) if tab != self.id => Some(DropAction::BackgroundTab { dragged: self.id, tab }),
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

/// Tab della barra in alto sotto il punto: la tab del trascinato non è una destinazione (vale
/// come rilasciare sul proprio pane); una tab di un terminale in pagina si scambia con quel pane,
/// una tab in background manda il trascinato in background al suo posto. Le tab dei documenti
/// (file) non fanno parte della barra dei terminali e non sono destinazioni.
pub(super) fn tab_target(dragged: PaneId, tabs: &[(TabHit, Rect)], x: f32, y: f32) -> Option<DropTarget> {
    let (hit, _) = tabs.iter().find(|(_, r)| r.contains(x, y))?;
    if hit.id == dragged {
        return None;
    }
    Some(if hit.background { DropTarget::Tab(hit.id) } else { DropTarget::Pane(hit.id, None) })
}

/// Destinazione sotto il punto: prima la barra delle tab in alto, poi i pane della pagina. Un
/// lato del pane vale solo se `fits` dice che il trascinato ci sta; altrimenti è il centro.
pub(super) fn drop_target(dragged: PaneId, rects: &[(PaneId, Rect)], tabs: &[(TabHit, Rect)], x: f32, y: f32, fits: &dyn Fn(PaneId, Dir) -> bool) -> Option<DropTarget> {
    if let Some(t) = tab_target(dragged, tabs, x, y) {
        return Some(t);
    }
    let (id, r) = *rects.iter().find(|(id, r)| *id != dragged && r.contains(x, y))?;
    Some(DropTarget::Pane(id, layout::drop_side(r, x, y).filter(|side| fits(id, *side))))
}

/// Testo (da tradurre) di ciò che farà il rilascio su un pane.
pub(super) fn zone_label(side: Option<Dir>) -> &'static str {
    match side {
        Some(Dir::Left) => "Sinistra",
        Some(Dir::Right) => "Destra",
        Some(Dir::Up) => "Sopra",
        Some(Dir::Down) => "Sotto",
        None => "Scambia",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rects() -> Vec<(PaneId, Rect)> {
        vec![(PaneId(1), Rect::new(0.0, 30.0, 100.0, 100.0)), (PaneId(2), Rect::new(104.0, 30.0, 100.0, 100.0)), (PaneId(3), Rect::new(0.0, 134.0, 204.0, 100.0))]
    }

    /// Spazio per ogni lato.
    fn any(_: PaneId, _: Dir) -> bool {
        true
    }

    fn tabs() -> Vec<(TabHit, Rect)> {
        vec![
            (TabHit { id: PaneId(1), background: false }, Rect::new(0.0, 4.0, 90.0, 26.0)),
            (TabHit { id: PaneId(2), background: false }, Rect::new(92.0, 4.0, 90.0, 26.0)),
            (TabHit { id: PaneId(4), background: true }, Rect::new(184.0, 4.0, 90.0, 26.0)),
        ]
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
        assert!(!d.moved(53.0, 42.0, true, &rects(), &tabs(), &any));
        assert!(!d.active);
        assert_eq!(d.release(), None);
    }

    #[test]
    fn drag_onto_other_pane_swaps() {
        let mut d = PaneDrag::press(PaneId(1), 50.0, 40.0);
        assert!(d.moved(150.0, 80.0, true, &rects(), &tabs(), &any));
        assert!(d.active);
        assert_eq!(d.target, Some(DropTarget::Pane(PaneId(2), None)));
        assert_eq!(d.release(), Some(DropAction::SwapPane(PaneId(1), PaneId(2))));
        // La destinazione segue il mouse.
        d.moved(100.0, 180.0, true, &rects(), &tabs(), &any);
        assert_eq!(d.release(), Some(DropAction::SwapPane(PaneId(1), PaneId(3))));
    }

    #[test]
    fn release_on_same_pane_or_outside_cancels() {
        let mut d = PaneDrag::press(PaneId(1), 50.0, 40.0);
        d.moved(80.0, 90.0, true, &rects(), &tabs(), &any);
        assert!(d.active);
        assert_eq!(d.target, None);
        assert_eq!(d.release(), None);
        // Fuori dai pane (barra delle tab senza tab, explorer, editor): nessuna destinazione.
        d.moved(150.0, 5.0, true, &rects(), &[], &any);
        assert_eq!(d.release(), None);
        d.moved(-40.0, 80.0, true, &rects(), &tabs(), &any);
        assert_eq!(d.release(), None);
        // Nello spazio fra due pane.
        d.moved(102.0, 80.0, true, &rects(), &tabs(), &any);
        assert_eq!(d.release(), None);
    }

    #[test]
    fn single_pane_or_zoom_never_starts() {
        assert!(!can_start(false, 1));
        assert!(!can_start(true, 3));
        assert!(!can_start(false, 0));
        assert!(can_start(false, 2));
        let mut d = PaneDrag::press(PaneId(1), 50.0, 40.0);
        assert!(!d.moved(150.0, 80.0, can_start(true, 3), &rects(), &tabs(), &any));
        assert!(!d.active);
        assert_eq!(d.release(), None);
    }

    #[test]
    fn started_drag_continues_without_rechecking() {
        let mut d = PaneDrag::press(PaneId(2), 150.0, 40.0);
        assert!(d.moved(150.0, 60.0, true, &rects(), &tabs(), &any));
        assert!(d.moved(50.0, 80.0, false, &rects(), &tabs(), &any));
        assert_eq!(d.release(), Some(DropAction::SwapPane(PaneId(2), PaneId(1))));
    }

    #[test]
    fn deck_pane_is_a_normal_target() {
        // Il riquadro dei terminali in background è una foglia come le altre: il trascinato si
        // scambia con il terminale che vi è mostrato (qui il 3).
        let mut d = PaneDrag::press(PaneId(1), 50.0, 40.0);
        d.moved(100.0, 180.0, true, &rects(), &tabs(), &any);
        assert_eq!(drop_target(PaneId(1), &rects(), &tabs(), 100.0, 180.0, &any), Some(DropTarget::Pane(PaneId(3), None)));
        assert_eq!(d.release(), Some(DropAction::SwapPane(PaneId(1), PaneId(3))));
    }

    #[test]
    fn drop_on_background_tab_parks_dragged_and_highlights_the_tab() {
        let mut d = PaneDrag::press(PaneId(1), 50.0, 40.0);
        assert!(d.moved(220.0, 12.0, true, &rects(), &tabs(), &any));
        assert_eq!(d.target, Some(DropTarget::Tab(PaneId(4))));
        // Evidenziazione: la tab in background sotto il mouse, non un pane in pagina.
        let target = d.target.unwrap();
        assert_eq!(target.tab(), Some(PaneId(4)));
        assert_eq!(target.pane(), None);
        assert_eq!(d.release(), Some(DropAction::BackgroundTab { dragged: PaneId(1), tab: PaneId(4) }));
        // Uscendo dalla tab la destinazione sparisce.
        d.moved(150.0, 80.0, true, &rects(), &tabs(), &any);
        assert_eq!(d.target, Some(DropTarget::Pane(PaneId(2), None)));
        assert_eq!(d.target.and_then(DropTarget::pane), Some((PaneId(2), None)));
        assert_eq!(d.target.and_then(DropTarget::tab), None);
    }

    #[test]
    fn drop_on_tab_of_page_pane_swaps_like_its_pane() {
        let mut d = PaneDrag::press(PaneId(1), 50.0, 40.0);
        assert!(d.moved(130.0, 12.0, true, &rects(), &tabs(), &any));
        assert_eq!(d.target, Some(DropTarget::Pane(PaneId(2), None)));
        assert_eq!(d.release(), Some(DropAction::SwapPane(PaneId(1), PaneId(2))));
    }

    #[test]
    fn own_tab_and_file_tabs_do_nothing() {
        // La tab del trascinato (pane 1) non è una destinazione.
        let mut d = PaneDrag::press(PaneId(1), 50.0, 40.0);
        assert!(d.moved(40.0, 12.0, true, &rects(), &tabs(), &any));
        assert_eq!(d.target, None);
        assert_eq!(d.release(), None);
        // Tab di un documento (file) nell'editor (riga sotto la barra) e punto fuori dalla barra
        // dei terminali: non sono fra le tab dei terminali, nessuna destinazione.
        assert_eq!(tab_target(PaneId(1), &tabs(), 250.0, 55.0), None);
        assert_eq!(drop_target(PaneId(1), &rects(), &tabs(), 250.0, 55.0, &any), None);
        d.moved(250.0, 55.0, true, &rects(), &tabs(), &any);
        assert_eq!(d.target, None);
        assert_eq!(d.release(), None);
        // Rilascio sulla barra senza tab (pulsanti «+»/«▾»): niente.
        assert_eq!(drop_target(PaneId(1), &rects(), &tabs(), 400.0, 12.0, &any), None);
        d.moved(400.0, 12.0, true, &rects(), &tabs(), &any);
        assert_eq!(d.release(), None);
    }

    #[test]
    fn drop_near_an_edge_moves_to_that_side() {
        let mut d = PaneDrag::press(PaneId(1), 50.0, 40.0);
        d.moved(110.0, 80.0, true, &rects(), &tabs(), &any);
        assert_eq!(d.target, Some(DropTarget::Pane(PaneId(2), Some(Dir::Left))));
        assert_eq!(d.release(), Some(DropAction::MovePane { dragged: PaneId(1), target: PaneId(2), side: Dir::Left }));
        // La zona cambia restando sullo stesso pane.
        assert!(d.moved(150.0, 125.0, true, &rects(), &tabs(), &any));
        assert_eq!(d.target, Some(DropTarget::Pane(PaneId(2), Some(Dir::Down))));
        // Senza spazio da quel lato vale il centro.
        d.moved(110.0, 80.0, true, &rects(), &tabs(), &|_, side| side != Dir::Left);
        assert_eq!(d.release(), Some(DropAction::SwapPane(PaneId(1), PaneId(2))));
    }

    #[test]
    fn zone_labels() {
        assert_eq!([None, Some(Dir::Left), Some(Dir::Right), Some(Dir::Up), Some(Dir::Down)].map(zone_label), ["Scambia", "Sinistra", "Destra", "Sopra", "Sotto"]);
    }
}
