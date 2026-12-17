//! Popup «Cerca nei file» (`find-in-files`, docs/PIANO-RICERCA-E-INDICE.md §5.B.3) in stile «Find
//! in Path»: campo di ricerca, levette «Aa» maiuscole/minuscole (`Alt+C`), «ab» parola intera
//! (`Alt+W`), «.*» espressione regolare (`Alt+R`) come la barra `Ctrl+F` dell'editor, campo filtro
//! dei file (`*.rs, src/`, `Tab` per passarci), risultati raggruppati per file (riga, testo con
//! l'occorrenza evidenziata, «non salvato» per i documenti in memoria), riquadro di anteprima in
//! basso, riga di stato (file verificati, «indice in costruzione: ricerca completa ma più lenta»,
//! «regex non valida» in rosso). `Invio` o doppio click aprono il risultato, `Esc` chiude.
//!
//! Solo disegno e input: la ricerca la fa `control/app/text_finder_glue.rs`.
//! Ondata 1, agente 1h.

#![allow(dead_code, unused_variables)]

use crate::boundary::platform::gfx::Draw;
use crate::boundary::system::index::{Batch, Found};
use crate::entity::index::SearchOpts;
use crate::entity::layout::Rect;
use crate::entity::theme::Theme;

/// Esito di un evento.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextFinderEvent {
    None,
    Redraw,
    /// Query, opzioni o filtro cambiati: rilanciare la ricerca.
    Search,
    /// Scelta cambiata: serve l'anteprima del risultato con questo indice (`set_preview`).
    Preview(usize),
    /// Aprire il risultato con questo indice.
    Open(usize),
    Close,
}

#[derive(Default)]
pub struct TextFinder {
    query: String,
    filter: String,
    opts: SearchOpts,
    found: Vec<Found>,
    status: Batch,
    /// Righe dell'anteprima e numero (0-based) della prima.
    preview: (Vec<String>, u32),
    sel: usize,
    scroll: usize,
}

impl TextFinder {
    /// Con le opzioni ricordate nella sessione e, se c'è, il testo selezionato nell'editor.
    pub fn new(opts: SearchOpts, query: String) -> Self {
        Self { opts, query, ..Self::default() }
    }

    pub fn query(&self) -> &str {
        &self.query
    }

    pub fn filter(&self) -> &str {
        &self.filter
    }

    pub fn opts(&self) -> SearchOpts {
        self.opts
    }

    /// Nuova ricerca: toglie i risultati.
    pub fn clear(&mut self) {
        self.found.clear();
        self.status = Batch::default();
        self.sel = 0;
        self.scroll = 0;
    }

    /// Lotto arrivato (risultati da aggiungere e contatori).
    pub fn push(&mut self, batch: Batch) {}

    pub fn found(&self) -> &[Found] {
        &self.found
    }

    pub fn set_preview(&mut self, lines: Vec<String>, first: u32) {
        self.preview = (lines, first);
    }

    pub fn char(&mut self, c: char) -> TextFinderEvent {
        TextFinderEvent::None
    }

    /// Tasto (anche `Alt+C`/`Alt+W`/`Alt+R`, `Tab` fra i campi).
    pub fn key(&mut self, vk: u16, ctrl: bool, alt: bool, shift: bool) -> TextFinderEvent {
        TextFinderEvent::None
    }

    pub fn rect(&self, bounds: (f32, f32)) -> Rect {
        Rect::default()
    }

    pub fn mouse_move(&mut self, x: f32, y: f32, bounds: (f32, f32)) -> bool {
        false
    }

    pub fn click(&mut self, x: f32, y: f32, bounds: (f32, f32), double: bool) -> TextFinderEvent {
        TextFinderEvent::None
    }

    pub fn wheel(&mut self, delta: i32) {}

    pub fn draw(&self, d: &mut Draw, t: &Theme, bounds: (f32, f32)) {}
}
