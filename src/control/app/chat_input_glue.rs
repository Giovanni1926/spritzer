//! Tastiera del campo per scrivere di una conversazione.
//!
//! Punto di innesto di #247: per ora si scrive in fondo al testo, Invio manda (in coda se
//! l'agente lavora), Shift+Invio va a capo, Esc interrompe. Il testo del campo è in
//! `src/boundary/ui/chat/composer.rs`.

use super::App;
use crate::boundary::ui::blink;
use crate::entity::chat::UserMessage;
use crate::entity::keymap::Chord;
use crate::entity::keys::{VK_ESCAPE, VK_RETURN};
use crate::entity::layout::PaneId;

const VK_BACK: u16 = 0x08;

/// Cosa fa un tasto nel campo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Key {
    Send,
    NewLine,
    Backspace,
    Interrupt,
}

/// Tasti del campo; gli altri arrivano come caratteri.
fn key(c: Chord) -> Option<Key> {
    match (c.vk, c.ctrl, c.alt, c.shift) {
        (VK_RETURN, false, false, false) => Some(Key::Send),
        (VK_RETURN, false, false, true) => Some(Key::NewLine),
        (VK_BACK, false, false, _) => Some(Key::Backspace),
        (VK_ESCAPE, false, false, false) => Some(Key::Interrupt),
        _ => None,
    }
}

impl App {
    /// Tasto per la conversazione con il focus, dopo prefix e scorciatoie. `None` se il pane è un
    /// terminale; `Some(consumato)` altrimenti (i tasti non consumati arrivano come caratteri).
    pub(super) fn chat_key(&mut self, chord: Chord) -> Option<bool> {
        self.focused_chat()?;
        let id = self.tabs[self.active].layout.focus;
        let Some(k) = key(chord) else { return Some(false) };
        self.note_input();
        blink::input();
        match k {
            Key::Send => self.chat_submit(id),
            Key::NewLine => self.chat_insert(id, "\n"),
            Key::Backspace => {
                if let Some(chat) = self.chat_mut(id) {
                    chat.view.composer.backspace();
                }
            }
            Key::Interrupt => {
                self.chat_interrupt(id);
            }
        }
        self.eat_char();
        self.invalidate();
        Some(true)
    }

    /// Testo scritto (tastiera o IME) per il pane con il focus: al campo della conversazione o al
    /// programma del terminale.
    pub(super) fn input_text(&mut self, text: &str) {
        if self.focused_chat().is_none() {
            self.send_input(text.as_bytes());
            return;
        }
        self.note_input();
        self.chat_insert(self.tabs[self.active].layout.focus, text);
    }

    /// Aggiunge testo al campo della conversazione `id` (scritto, incollato, percorsi trascinati,
    /// note del browser).
    pub(super) fn chat_insert(&mut self, id: PaneId, text: &str) {
        let Some(chat) = self.chat_mut(id) else { return };
        chat.view.composer.insert(text);
        blink::input();
        self.invalidate();
    }

    /// Manda ciò che è scritto nel campo. A campo vuoto e agente fermo fa ripartire la coda rimasta
    /// da un turno interrotto, che non parte da sola.
    fn chat_submit(&mut self, id: PaneId) {
        let Some(chat) = self.chat_mut(id) else { return };
        if let Some(text) = chat.view.composer.take() {
            self.chat_send(id, UserMessage::text(text));
        } else if chat.conversation.turn_started().is_none()
            && let Some(next) = chat.conversation.queue().first().map(|q| q.message.id.clone())
        {
            self.chat_act(id, |c, now| c.send_queued_now(&next, now));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tasti_del_campo() {
        let c = |ctrl, alt, shift, vk| key(Chord { ctrl, alt, shift, win: false, vk });
        assert_eq!(c(false, false, false, VK_RETURN), Some(Key::Send));
        assert_eq!(c(false, false, true, VK_RETURN), Some(Key::NewLine));
        assert_eq!(c(true, false, false, VK_RETURN), None);
        assert_eq!(c(false, false, false, VK_ESCAPE), Some(Key::Interrupt));
        assert_eq!(c(false, false, true, VK_BACK), Some(Key::Backspace));
        assert_eq!(c(false, false, false, b'A' as u16), None, "le lettere arrivano come caratteri");
    }
}
