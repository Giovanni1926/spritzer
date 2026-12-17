//! Popup centrato «Cerca file» (doppio `Shift` o `find-file`, docs/PIANO-RICERCA-E-INDICE.md
//! §5.A.3), sul modello di `launcher.rs`: campo di ricerca, elenco con icona del tipo di file, nome
//! con i caratteri trovati evidenziati, cartella attenuata, etichetta «non salvato» per i
//! documenti senza file o modificati, contatore in basso e nota «indicizzazione…» mentre l'elenco
//! è ancora parziale. `↑`/`↓`/PgSu/PgGiù scelgono, `Invio` o doppio click aprono, `Esc` chiude.
//!
//! Solo disegno e input: i risultati li calcola chi lo usa (`control/app/file_finder_glue.rs`).
//! Ondata 1, agente 1g.

#![allow(dead_code, unused_variables)]

use crate::boundary::platform::gfx::Draw;
use crate::entity::layout::Rect;
use crate::entity::theme::Theme;

/// Voce dell'elenco.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FinderItem {
    /// Percorso relativo al workspace (`/`), o titolo per i documenti senza file.
    pub label: String,
    /// Documento non salvato (modificato o senza file).
    pub unsaved: bool,
    /// Byte di `label` da evidenziare (crescenti).
    pub positions: Vec<u32>,
}

/// Esito di un evento.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FinderEvent {
    None,
    /// Solo da ridisegnare.
    Redraw,
    /// Testo cambiato: ricalcolare l'elenco (`set_items`).
    QueryChanged,
    /// Aprire la voce con questo indice in `items`.
    Open(usize),
    Close,
}

#[derive(Default)]
pub struct FileFinder {
    query: String,
    items: Vec<FinderItem>,
    /// Voci che corrispondono in tutto (l'elenco ne mostra al più ~100).
    total: usize,
    /// L'elenco dei file è ancora incompleto (*dumb mode*).
    partial: bool,
    sel: usize,
    scroll: usize,
    hover: Option<usize>,
}

impl FileFinder {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn query(&self) -> &str {
        &self.query
    }

    /// Nuovo elenco (la scelta torna in cima se l'elenco è cambiato).
    pub fn set_items(&mut self, items: Vec<FinderItem>, total: usize, partial: bool) {
        self.items = items;
        self.total = total;
        self.partial = partial;
        self.sel = 0;
        self.scroll = 0;
    }

    pub fn char(&mut self, c: char) -> FinderEvent {
        FinderEvent::None
    }

    /// Tasto (Esc, Invio, frecce, PgSu/PgGiù, Home/Fine, Backspace, Ctrl+Backspace).
    pub fn key(&mut self, vk: u16, ctrl: bool, shift: bool) -> FinderEvent {
        FinderEvent::None
    }

    /// Rettangolo del popup nella finestra `bounds` (DIP).
    pub fn rect(&self, bounds: (f32, f32)) -> Rect {
        Rect::default()
    }

    pub fn mouse_move(&mut self, x: f32, y: f32, bounds: (f32, f32)) -> bool {
        false
    }

    /// Click (fuori dal popup = `Close`).
    pub fn click(&mut self, x: f32, y: f32, bounds: (f32, f32), double: bool) -> FinderEvent {
        FinderEvent::None
    }

    pub fn wheel(&mut self, delta: i32) {}

    pub fn draw(&self, d: &mut Draw, t: &Theme, bounds: (f32, f32)) {}
}
