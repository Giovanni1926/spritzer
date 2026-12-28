//! SmallMonk nella conversazione (#270): il monaco nella riga sotto il testo apre il riquadro
//! grande e i tasti «Pulisci» e «Analizza la prosa». Lo stato puro del riquadro è in
//! `entity::chat::monk`, il disegno in `boundary/ui/chat/monk.rs`, il campo in
//! `chat_input_glue.rs`.
//!
//! I due tasti per ora non hanno azione: le feature figlie di #270 riempiono
//! [`App::chat_monk_clean`] e [`App::chat_monk_analyze`], che ricevono l'id del pane.

use super::App;
use crate::entity::chat::monk::MonkAction;
use crate::entity::layout::PaneId;

impl App {
    /// Un click sul monaco apre o chiude il riquadro. Chiuderlo toglie riepilogo, note e stima del
    /// costo; il testo del campo resta. Mentre si modifica un messaggio in coda il monaco è spento.
    pub(super) fn chat_monk_toggle(&mut self, id: PaneId) {
        let opened = {
            let Some(chat) = self.chat_mut(id) else { return };
            if chat.view.composer.editing().is_some() {
                return;
            }
            let opened = chat.view.monk.toggle();
            if !opened {
                // Chiudere il riquadro toglie anche i segni delle note sul testo.
                chat.view.composer.clear_marks();
            }
            opened
        };
        if opened {
            // Il processo dell'analista parte al primo click sul monaco (#273).
            self.smallmonk_warm();
        }
        self.invalidate();
    }

    /// Un tasto della riga in cima al riquadro.
    pub(super) fn chat_monk_action(&mut self, id: PaneId, action: MonkAction) {
        match action {
            MonkAction::Clean => self.chat_monk_clean(id),
            MonkAction::Analyze => self.chat_monk_analyze(id),
        }
    }

    /// «Pulisci» (#272): sostituisce il testo del campo con quello ripulito e riempie il riepilogo.
    fn chat_monk_clean(&mut self, _id: PaneId) {}

    /// «Analizza la prosa» (#275): riempie note e segni sul testo del campo.
    fn chat_monk_analyze(&mut self, _id: PaneId) {}
}
