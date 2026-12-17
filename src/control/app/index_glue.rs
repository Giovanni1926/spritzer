//! Collegamento fra i workspace e gli indici di ricerca (docs/PIANO-RICERCA-E-INDICE.md §4-ter,
//! §4-quater): a ogni disegno `index_sync` passa al registro le cartelle dei workspace aperti e
//! quella del workspace attivo (il registro non fa niente se non è cambiato nulla); i file
//! cambiati sul disco arrivano all'indice del workspace attivo; la barra di stato mostra
//! «Indicizzazione *workspace*… N/M» finché c'è lavoro in background.
//!
//! Nota per l'ondata 3: `self.fswatch` osserva la radice dell'**albero** (cartella del pane
//! attivo, che può essere una sottocartella del workspace). L'indice ha bisogno della cartella del
//! workspace: tenere qui un secondo `fswatch::Monitor` sulla radice del workspace attivo (sveglia
//! con `Wake::Fs`, come quello dell'albero; si legge in `index_fs_tick`).
//!
//! Ondata 3, agente 3a.

#![allow(dead_code, unused_variables)]

use super::App;
use crate::boundary::platform::gfx::Draw;
use crate::boundary::system::index::IndexRegistry;
use crate::control::input::Waker;
use crate::entity::layout::Rect;
use crate::entity::theme::Theme;

pub(super) struct IndexUi {
    pub registry: IndexRegistry,
}

impl IndexUi {
    pub fn new(waker: Waker) -> Self {
        Self { registry: IndexRegistry::new(waker) }
    }
}

impl App {
    /// Workspace aperti e attivo → registro (chiamato a ogni disegno: deve costare pochissimo).
    pub(super) fn index_sync(&mut self) {}

    /// `Wake::Index`: stato o avanzamento cambiato.
    pub(super) fn index_wake(&mut self) {}

    /// Timer dei cambiamenti sul disco (`FS_TIMER`): cambiamenti all'indice del workspace attivo.
    pub(super) fn index_fs_tick(&mut self) {}

    /// Indicatore nella barra di stato; `None` se non c'è lavoro in corso.
    pub(super) fn index_badge(&self) -> Option<(Rect, String)> {
        None
    }
}

/// Disegna l'indicatore.
pub(super) fn draw(d: &mut Draw, t: &Theme, badge: &Option<(Rect, String)>) {}
