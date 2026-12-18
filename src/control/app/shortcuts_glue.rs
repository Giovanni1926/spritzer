//! Foglio delle scorciatoie (`Ctrl+B ?`, `F1` e voce del menu Strumenti): apertura, chiusura,
//! tasti, caratteri del filtro, rotella e click (`src/boundary/ui/shortcuts.rs`).

use super::App;
use crate::boundary::ui::shortcuts::{Sheet, ShortcutEvent};

impl App {
    /// Apre il foglio con le scorciatoie dai keybinding attivi.
    pub(super) fn open_shortcuts(&mut self) {
        self.menu = None;
        self.shortcuts = Some(Sheet::new(self.keymap.shortcut_rows()));
        self.invalidate();
    }

    pub(super) fn close_shortcuts(&mut self) {
        self.shortcuts = None;
        self.invalidate();
    }

    /// Tasto con il foglio aperto (nav scorre, Esc chiude): true se il foglio lo consuma.
    pub(super) fn shortcuts_key(&mut self, vk: u16) -> bool {
        if self.shortcuts.is_none() {
            return false;
        }
        let bounds = self.client_dip();
        if let Some(s) = self.shortcuts.as_mut()
            && s.key(vk, bounds) == ShortcutEvent::Close
        {
            self.shortcuts = None;
        }
        self.invalidate();
        true
    }

    /// Carattere digitato nel filtro.
    pub(super) fn shortcuts_char(&mut self, c: char) -> bool {
        let Some(s) = self.shortcuts.as_mut() else { return false };
        let changed = s.char(c);
        if changed {
            self.invalidate();
        }
        changed
    }

    /// Rotella con il foglio aperto: scorre l'elenco.
    pub(super) fn shortcuts_wheel(&mut self, delta: i32) -> bool {
        if self.shortcuts.is_none() {
            return false;
        }
        let bounds = self.client_dip();
        if let Some(s) = self.shortcuts.as_mut() {
            s.wheel(delta, bounds);
        }
        self.invalidate();
        true
    }

    /// Click con il foglio aperto: il foglio lo consuma sempre (✕ o fuori chiude).
    pub(super) fn shortcuts_click(&mut self, x: f32, y: f32) -> bool {
        if self.shortcuts.is_none() {
            return false;
        }
        let bounds = self.client_dip();
        let ev = self.shortcuts.as_mut().map(|s| s.click(x, y, bounds)).unwrap_or(ShortcutEvent::None);
        if ev == ShortcutEvent::Close {
            self.shortcuts = None;
        }
        self.invalidate();
        true
    }
}
