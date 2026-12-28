//! SmallMonk nella conversazione (#270): il monaco nella riga sotto il testo apre il riquadro
//! grande e i tasti «Pulisci» e «Analizza la prosa». Lo stato puro del riquadro è in
//! `entity::chat::monk`, il disegno in `boundary/ui/chat/monk.rs`, il campo in
//! `chat_input_glue.rs`.
//!
//! I due tasti per ora non hanno azione: le feature figlie di #270 riempiono
//! [`App::chat_monk_clean`] e [`App::chat_monk_analyze`], che ricevono l'id del pane.

use super::App;
use super::panes::PaneState;
use crate::entity::chat::monk::MonkAction;
use crate::entity::layout::PaneId;

/// Timer della stima del costo del messaggio nel riquadro SmallMonk (#278): si riarma a ogni
/// modifica del testo, così la stima si aggiorna dopo una pausa nella scrittura.
pub(super) const MONK_COST_TIMER: usize = 0x4347;
const MONK_COST_DELAY_MS: u32 = 400;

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
        self.chat_monk_cost_refresh(id);
        self.invalidate();
    }

    /// Un tasto della riga in cima al riquadro. Dopo l'azione la stima del costo si aggiorna
    /// subito (per esempio dopo «Pulisci», che cambia il testo del campo).
    pub(super) fn chat_monk_action(&mut self, id: PaneId, action: MonkAction) {
        match action {
            MonkAction::Clean => self.chat_monk_clean(id),
            MonkAction::Analyze => self.chat_monk_analyze(id),
        }
        self.chat_monk_cost_refresh(id);
        self.invalidate();
    }

    /// Il testo del campo è cambiato: se un riquadro SmallMonk è aperto, riarma il timer della
    /// stima del costo.
    pub(super) fn chat_monk_cost_later(&mut self) {
        if self.panes.values().any(|p| p.chat().is_some_and(|c| c.view.monk.is_open())) {
            self.win.set_timer(MONK_COST_TIMER, MONK_COST_DELAY_MS);
        }
    }

    /// Pausa nella scrittura finita: aggiorna la stima dei riquadri SmallMonk aperti.
    pub(super) fn chat_monk_cost_tick(&mut self) {
        self.win.kill_timer(MONK_COST_TIMER);
        self.chat_monk_cost_refresh_all();
    }

    /// Ricalcola la stima del costo nel riquadro SmallMonk del pane `id`, se è aperto.
    pub(super) fn chat_monk_cost_refresh(&mut self, id: PaneId) {
        let open = self.panes.get(&id).and_then(PaneState::chat).is_some_and(|c| c.view.monk.is_open());
        if !open {
            return;
        }
        self.prompt_quota_load();
        let tokens = self.prompt_chat_tokens(id);
        let label = self.chat_cost_label(id, tokens);
        let mut changed = false;
        if let Some(chat) = self.panes.get_mut(&id).and_then(PaneState::chat_mut)
            && chat.view.monk.cost() != label.as_deref()
        {
            chat.view.monk.set_cost(label);
            changed = true;
        }
        if changed {
            self.invalidate();
        }
    }

    /// Ricalcola la stima dei riquadri SmallMonk aperti in tutti i pane.
    pub(super) fn chat_monk_cost_refresh_all(&mut self) {
        let ids: Vec<PaneId> = self
            .panes
            .iter()
            .filter_map(|(id, p)| p.chat().filter(|c| c.view.monk.is_open()).map(|_| *id))
            .collect();
        for id in ids {
            self.chat_monk_cost_refresh(id);
        }
    }

    /// «Pulisci» (#272): sostituisce il testo del campo con quello ripulito e riempie il riepilogo.
    fn chat_monk_clean(&mut self, _id: PaneId) {}

    /// «Analizza la prosa» (#275): riempie note e segni sul testo del campo.
    fn chat_monk_analyze(&mut self, _id: PaneId) {}
}
