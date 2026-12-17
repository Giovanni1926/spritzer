//! Cerca nei file (docs/PIANO-RICERCA-E-INDICE.md §5.B): `find-in-files` apre
//! `boundary::ui::text_finder`; a ogni cambio di query, opzioni o filtro si annulla la ricerca
//! precedente e se ne avvia una nuova con `IndexRegistry::search`, passando l'`UnsavedSet` dei
//! documenti del workspace (`Buffer::snapshot`, piano §4-bis); i lotti arrivano con `Wake::Search`.
//! `Invio` apre il risultato alla riga e colonna (tab già aperta per i non salvati). Le opzioni
//! restano per la sessione.
//!
//! Agganci chiamati da `finder_hooks.rs`. Ondata 3, agente 3c.

#![allow(dead_code, unused_variables)]

use super::App;
use crate::boundary::system::index::SearchHandle;
use crate::control::input::CursorKind;
use crate::boundary::ui::text_finder::TextFinder;
use crate::control::input::MouseButton;
use crate::entity::index::SearchOpts;

#[derive(Default)]
pub(super) struct TextFinderUi {
    pub popup: Option<TextFinder>,
    pub handle: Option<SearchHandle>,
    /// Opzioni ricordate per la sessione.
    pub opts: SearchOpts,
}

impl App {
    pub(super) fn open_text_finder(&mut self) {}

    pub(super) fn tf_key_down(&mut self, vk: u16) -> bool {
        false
    }

    pub(super) fn tf_char(&mut self, c: char) -> bool {
        false
    }

    pub(super) fn tf_mouse_down(&mut self, button: MouseButton, x: f32, y: f32, double: bool) -> bool {
        false
    }

    pub(super) fn tf_mouse_move(&mut self, x: f32, y: f32) -> bool {
        false
    }

    pub(super) fn tf_wheel(&mut self, delta: i32) -> bool {
        false
    }

    pub(super) fn tf_cursor(&self, x: f32, y: f32) -> Option<CursorKind> {
        None
    }

    /// `Wake::Search`: lotti nuovi della ricerca in corso.
    pub(super) fn tf_search_wake(&mut self) {}
}
