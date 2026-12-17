//! `Ctrl+Click` sui simboli nell'editor (docs/PIANO-RICERCA-E-INDICE.md §5.C): con `Ctrl` premuto
//! l'identificatore di codice sotto il mouse si sottolinea (`entity::index::symbols::ident_at`,
//! accanto al link delle tabelle SQL che resta com'è); al click su un uso si salta alla
//! definizione (una) o si apre `boundary::ui::explorer::symbol_popup` (più definizioni); sulla
//! definizione si apre il popup degli usage. Ricerca con `IndexRegistry::symbols`, documenti non
//! salvati inclusi, risultati con `Wake::Search`.
//!
//! Agganci chiamati da `finder_hooks.rs` (il click arriva qui **prima** dell'explorer); la parte
//! nell'editor va in `boundary/ui/explorer/editor.rs`. Ondata 3, agente 3d.

#![allow(dead_code, unused_variables)]

use super::App;
use crate::boundary::system::index::SearchHandle;
use crate::boundary::ui::explorer::symbol_popup::SymbolPopup;
use crate::control::input::CursorKind;
use crate::control::input::MouseButton;

#[derive(Default)]
pub(super) struct SymbolUi {
    pub popup: Option<SymbolPopup>,
    pub handle: Option<SearchHandle>,
}

impl App {
    pub(super) fn sym_key_down(&mut self, vk: u16) -> bool {
        false
    }

    /// Click (anche `Ctrl+Click` nell'editor, prima che lo riceva l'explorer).
    pub(super) fn sym_mouse_down(&mut self, button: MouseButton, x: f32, y: f32, double: bool) -> bool {
        false
    }

    /// Movimento (popup e sottolineatura con `Ctrl`).
    pub(super) fn sym_mouse_move(&mut self, x: f32, y: f32) -> bool {
        false
    }

    pub(super) fn sym_wheel(&mut self, delta: i32) -> bool {
        false
    }

    pub(super) fn sym_cursor(&self, x: f32, y: f32) -> Option<CursorKind> {
        None
    }

    /// `Ctrl` premuto o rilasciato.
    pub(super) fn sym_ctrl_changed(&mut self) -> bool {
        false
    }

    /// `Wake::Search`: risultati nuovi.
    pub(super) fn sym_search_wake(&mut self) {}
}
