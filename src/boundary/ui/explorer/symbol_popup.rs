//! Popup del `Ctrl+Click` sui simboli (docs/PIANO-RICERCA-E-INDICE.md §5.C.2), nel tema e sullo
//! schema di `sql_table_popup.rs`: titolo («Definizioni di `X`» o «Usage di `X`»), elenco
//! cliccabile (file, riga, testo della riga con il nome evidenziato, tipo per le definizioni,
//! «non salvato» per i documenti in memoria), «ricerca…» finché arrivano risultati, nota
//! *dumb mode*. Frecce/Invio/doppio click aprono, `Esc` o un click fuori chiudono.
//!
//! Solo disegno e input: i risultati li porta `control/app/symbol_glue.rs`.
//! Ondata 1, agente 1i.

#![allow(dead_code, unused_variables)]

use crate::boundary::platform::gfx::Draw;
use crate::boundary::system::index::{Batch, Found, SymbolQuery};
use crate::entity::layout::Rect;
use crate::entity::theme::Theme;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SymbolPopupEvent {
    None,
    Redraw,
    Open(usize),
    Close,
}

pub struct SymbolPopup {
    name: String,
    what: SymbolQuery,
    /// Punto (DIP) sotto cui si apre: il nome cliccato.
    anchor: (f32, f32),
    found: Vec<Found>,
    status: Batch,
    sel: usize,
    scroll: usize,
}

impl SymbolPopup {
    pub fn new(name: String, what: SymbolQuery, anchor: (f32, f32)) -> Self {
        Self { name, what, anchor, found: Vec::new(), status: Batch::default(), sel: 0, scroll: 0 }
    }

    pub fn push(&mut self, batch: Batch) {}

    pub fn found(&self) -> &[Found] {
        &self.found
    }

    pub fn key(&mut self, vk: u16) -> SymbolPopupEvent {
        SymbolPopupEvent::None
    }

    pub fn rect(&self, bounds: (f32, f32)) -> Rect {
        Rect::default()
    }

    pub fn mouse_move(&mut self, x: f32, y: f32, bounds: (f32, f32)) -> bool {
        false
    }

    pub fn click(&mut self, x: f32, y: f32, bounds: (f32, f32), double: bool) -> SymbolPopupEvent {
        SymbolPopupEvent::None
    }

    pub fn wheel(&mut self, delta: i32) {}

    pub fn draw(&self, d: &mut Draw, t: &Theme, bounds: (f32, f32)) {}
}
