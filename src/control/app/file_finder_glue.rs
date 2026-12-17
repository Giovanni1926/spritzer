//! Cerca file (docs/PIANO-RICERCA-E-INDICE.md §5.A): doppio `Shift` (`entity::index::double_shift`)
//! o azione `find-file` aprono `boundary::ui::file_finder`; l'elenco viene dai file dell'indice del
//! workspace attivo (`Snapshot::files`, parziale in *dumb mode*) più i documenti non salvati,
//! ordinato con `entity::index::fuzzy`; `Invio` apre il file nell'editor o attiva la tab.
//!
//! Agganci chiamati da `finder_hooks.rs`. Ondata 3, agente 3b.

#![allow(dead_code, unused_variables)]

use super::App;
use crate::boundary::ui::file_finder::FileFinder;
use crate::control::input::CursorKind;
use crate::control::input::MouseButton;
use crate::entity::index::double_shift::DoubleShift;

#[derive(Default)]
pub(super) struct FileFinderUi {
    pub popup: Option<FileFinder>,
    pub double_shift: DoubleShift,
}

impl App {
    pub(super) fn open_file_finder(&mut self) {}

    pub(super) fn ff_key_down(&mut self, vk: u16) -> bool {
        false
    }

    /// Rilascio di un tasto (per il doppio `Shift`); `true` se ha aperto il popup.
    pub(super) fn ff_key_up(&mut self, vk: u16) -> bool {
        false
    }

    pub(super) fn ff_char(&mut self, c: char) -> bool {
        false
    }

    pub(super) fn ff_mouse_down(&mut self, button: MouseButton, x: f32, y: f32, double: bool) -> bool {
        false
    }

    pub(super) fn ff_mouse_move(&mut self, x: f32, y: f32) -> bool {
        false
    }

    pub(super) fn ff_wheel(&mut self, delta: i32) -> bool {
        false
    }

    pub(super) fn ff_cursor(&self, x: f32, y: f32) -> Option<CursorKind> {
        None
    }

    /// Nuovi file nell'indice (`Wake::Index`): elenco da ricalcolare se il popup è aperto.
    pub(super) fn ff_index_changed(&mut self) {}
}
