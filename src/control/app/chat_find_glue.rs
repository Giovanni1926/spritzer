//! Ricerca, selezione e copia in una conversazione (#246): la barra di `Ctrl+Shift+F` (la stessa
//! dei terminali, `search.rs`), appunti, tasto destro e scorrimento durante una selezione.
//!
//! Occorrenze e selezione stanno nel registro (`src/boundary/ui/chat/log/`), che le trova anche
//! nelle righe mai impaginate; qui si collegano alla barra, al mouse e agli appunti.

use super::panes::PaneState;
use super::{App, search};
use crate::boundary::platform::clipboard;
use crate::entity::i18n::tr;
use crate::entity::layout::PaneId;

/// Scorrimento del registro mentre si seleziona oltre il suo bordo.
pub(super) const CHAT_SEL_TIMER: usize = 0x4345;
const CHAT_SEL_MS: u32 = 30;

impl App {
    // ---------- ricerca ----------

    /// `Ctrl+Shift+F` su una conversazione: `false` se il pane con il focus è un terminale.
    pub(super) fn chat_search_open(&mut self) -> bool {
        if self.focused_chat().is_none() {
            return false;
        }
        self.search = Some(search::Search::in_chat(self.tabs[self.active].layout.focus));
        self.invalidate();
        true
    }

    /// La barra è cambiata (testo o occorrenza): la si riporta sul registro. `false` se la ricerca
    /// è di un terminale.
    pub(super) fn chat_search_apply(&mut self) -> bool {
        let Some((id, query, cur)) = self.search.as_ref().and_then(|s| Some((s.chat()?, s.query().to_string(), s.index()))) else { return false };
        if let Some(chat) = self.chat_mut(id) {
            chat.view.log.find(&query);
            chat.view.log.find_goto(cur);
            self.invalidate();
        }
        true
    }

    /// Dopo la disposizione: il conto della barra segue il registro, anche se arriva altro testo.
    pub(super) fn chat_search_sync(&mut self) {
        let Some(id) = self.search.as_ref().and_then(search::Search::chat) else { return };
        let (count, cur) = self.panes.get(&id).and_then(PaneState::chat).and_then(|c| c.view.log.find_status()).unwrap_or_default();
        if let Some(s) = &mut self.search {
            s.set_count(count, cur);
        }
    }

    pub(super) fn chat_search_close(&mut self) {
        for p in self.panes.values_mut() {
            if let Some(chat) = p.chat_mut() {
                chat.view.log.find_close();
            }
        }
    }

    // ---------- appunti ----------

    /// Testo da copiare della conversazione con il focus: la selezione del campo o del registro.
    pub(super) fn chat_selected_text(&self) -> Option<String> {
        let chat = self.focused_chat()?;
        chat.view.composer.selected().or_else(|| chat.view.log.selected_text(&self.renderer, &chat.conversation))
    }

    /// Mette negli appunti il testo di un pulsante «Copia».
    pub(super) fn chat_copy_text(&mut self, text: &str) {
        let done = clipboard::set_text(text);
        self.status_msg = tr(if done { "Copiato negli appunti." } else { "appunti occupati da un'altra applicazione: copia non riuscita" }).to_string();
        self.invalidate();
    }

    // ---------- mouse ----------

    /// Doppio click nel registro: seleziona la parola.
    pub(super) fn chat_log_word(&mut self, x: f32, y: f32) {
        let Some(id) = self.chat_log_pressed else { return };
        if self.chat_mut(id).is_some_and(|c| c.view.log.select_word(x, y)) {
            self.invalidate();
        }
    }

    /// Tasto destro sul registro, come sui terminali: copia la selezione, se c'è.
    pub(super) fn chat_log_right(&mut self, x: f32, y: f32) -> bool {
        let Some(id) = self.chat_log_at(x, y) else { return false };
        if !self.panes.get(&id).and_then(PaneState::chat).is_some_and(|c| c.view.log.has_selection()) {
            return false;
        }
        self.set_focus(id);
        if self.copy_selection()
            && let Some(chat) = self.chat_mut(id)
        {
            chat.view.log.clear_selection();
        }
        self.invalidate();
        true
    }

    /// Lo scorrimento automatico gira finché si seleziona fuori dal registro `id`.
    pub(super) fn chat_select_autoscroll(&mut self, id: PaneId) {
        if self.chat_mut(id).is_some_and(|c| c.view.log.selecting_outside()) {
            self.win.set_timer(CHAT_SEL_TIMER, CHAT_SEL_MS);
        } else {
            self.win.kill_timer(CHAT_SEL_TIMER);
        }
    }

    pub(super) fn chat_select_tick(&mut self) {
        let Some(id) = self.chat_log_pressed else {
            self.win.kill_timer(CHAT_SEL_TIMER);
            return;
        };
        if self.chat_mut(id).is_some_and(|c| c.view.log.autoscroll()) {
            self.invalidate();
        }
    }
}
