//! Coda di invio dei prompt per i pane con un agente al lavoro (#180): stato delle code per
//! pane, partenza della voce in testa alla fine del turno, riordino, rimozione e «invia ora»,
//! svuotamento con avviso alla chiusura del pane e fermo quando l'agente esce.
//!
//! La finestra del prompt (#137) e il controllo d'invio (#138) chiamano questi metodi; qui non
//! c'è ancora l'interfaccia del pannello della coda (vedi `prompt_queue`).
//! La scrittura nel pane replica l'incolla con bracketed paste della finestra, seguita da Invio
//! così ogni voce arriva come un solo messaggio.

use super::App;
use crate::entity::layout::PaneId;
use crate::entity::prompt::queue::{self, Queues, Reject, TakeError};
use libghostty_vt::terminal::Mode;

/// Le code dei prompt (una per pane) in `App`.
#[derive(Default)]
pub(super) struct QueueState {
    queues: Queues,
}

// La finestra (#137) e l'invio (#138) chiameranno anche i metodi che qui non hanno ancora chiamanti.
#[allow(dead_code)]
impl App {
    /// Coda del pane, per il pannello della coda (voci nell'ordine, stato).
    pub(super) fn prompt_queue(&self, pane: PaneId) -> Option<&queue::Queue> {
        self.prompt_queues.queues.queue(pane)
    }

    /// Mette `text` in coda nel pane, quando il suo agente sta lavorando. Restituisce l'id
    /// della voce; rifiuta testo vuoto, coda piena o coda ferma.
    pub(super) fn enqueue_prompt(&mut self, pane: PaneId, text: &str) -> Result<u64, Reject> {
        let id = self.prompt_queues.queues.push(pane, text)?;
        self.invalidate();
        Ok(id)
    }

    /// Sposta la voce `id` di una posizione verso l'inizio della coda del pane.
    pub(super) fn prompt_queue_move_up(&mut self, pane: PaneId, id: u64) -> bool {
        let moved = self.prompt_queues.queues.move_up(pane, id);
        if moved {
            self.invalidate();
        }
        moved
    }

    /// Sposta la voce `id` di una posizione verso il fondo della coda del pane.
    pub(super) fn prompt_queue_move_down(&mut self, pane: PaneId, id: u64) -> bool {
        let moved = self.prompt_queues.queues.move_down(pane, id);
        if moved {
            self.invalidate();
        }
        moved
    }

    /// Toglie la voce `id` dalla coda del pane (pannello: «Rimuovi»).
    pub(super) fn prompt_queue_remove(&mut self, pane: PaneId, id: u64) -> Option<queue::Entry> {
        let removed = self.prompt_queues.queues.remove(pane, id);
        if removed.is_some() {
            self.invalidate();
        }
        removed
    }

    /// «Invia ora»: toglie la voce dalla coda e la scrive subito nel pane. Se l'agente è uscito
    /// la coda si ferma e la voce resta al suo posto.
    pub(super) fn prompt_queue_send_now(&mut self, pane: PaneId, id: u64) -> Result<(), TakeError> {
        if !self.panes.contains_key(&pane) {
            return Err(TakeError::Missing);
        }
        if !self.prompt_target_ready(pane) {
            self.prompt_queue_stop(pane);
            return Err(TakeError::Stopped);
        }
        let entry = self.prompt_queues.queues.send_now(pane, id)?;
        self.write_prompt_to_pane(pane, &entry.text);
        self.invalidate();
        Ok(())
    }

    /// Fine del turno dell'agente nel pane: parte la prima voce della coda, se c'è e la
    /// destinazione è ancora un agente pronto a ricevere un prompt. Restituisce chiaro se una
    /// voce è partita. Se l'agente è uscito la coda si ferma.
    pub(super) fn prompt_queue_turn_end(&mut self, pane: PaneId) -> bool {
        let Some(q) = self.prompt_queues.queues.queue(pane) else { return false };
        if q.is_empty() || q.state() == queue::State::Stopped {
            return false;
        }
        if !self.panes.contains_key(&pane) || !self.prompt_target_ready(pane) {
            self.prompt_queue_stop(pane);
            return false;
        }
        let Some(entry) = self.prompt_queues.queues.turn_end(pane) else { return false };
        self.write_prompt_to_pane(pane, &entry.text);
        self.invalidate();
        true
    }

    /// L'agente è uscito: la coda del pane si ferma e le voci restano in attesa (non vanno
    /// scritte nella shell). Avvisa nella barra di stato se c'erano voci da fermare.
    pub(super) fn prompt_queue_stop(&mut self, pane: PaneId) {
        let was_stopped = self
            .prompt_queues
            .queues
            .queue(pane)
            .is_some_and(|q| q.state() == queue::State::Stopped);
        let waiting = self.prompt_queues.queues.stop(pane);
        if !was_stopped && waiting > 0 {
            self.status_msg = crate::entity::i18n::fill(
                "coda del prompt fermata: l'agente è uscito ({} messaggi in attesa)",
                &[&waiting.to_string()],
            );
            self.invalidate();
        }
    }

    /// Un agente è tornato nel pane: la coda ferma riparte.
    pub(super) fn prompt_queue_resume(&mut self, pane: PaneId) -> bool {
        let resumed = self.prompt_queues.queues.resume(pane);
        if resumed {
            self.invalidate();
        }
        resumed
    }

    /// Chiusura del pane: la coda si svuota e, se aveva voci, lo si dice nella barra di stato.
    pub(super) fn prompt_queue_on_pane_closed(&mut self, pane: PaneId) {
        let removed = self.prompt_queues.queues.clear(pane);
        if !removed.is_empty() {
            self.status_msg = crate::entity::i18n::fill(
                "coda del prompt svuotata: {} messaggi non inviati",
                &[&removed.len().to_string()],
            );
            self.invalidate();
        }
    }

    /// Il pane ha ancora un agente pronto a ricevere un prompt: un agente riconosciuto e
    /// l'incolla tra parentesi attivo (stesso requisito del controllo d'invio di #138).
    fn prompt_target_ready(&self, pane: PaneId) -> bool {
        let Some(p) = self.panes.get(&pane) else { return false };
        let agent = p.app().is_some() || p.state.is_some();
        agent && p.vt.terminal().mode(Mode::BRACKETED_PASTE).unwrap_or(false)
    }

    /// Scrive `text` nel pane come un solo messaggio: incolla tra parentesi se il programma lo
    /// richiede, a capo normalizzati a CR, poi Invio. Il pane non deve avere il focus.
    fn write_prompt_to_pane(&mut self, pane: PaneId, text: &str) {
        let Some(p) = self.panes.get_mut(&pane) else { return };
        let text = text.replace("\r\n", "\r").replace('\n', "\r");
        let bracketed = p.vt.terminal().mode(Mode::BRACKETED_PASTE).unwrap_or(false);
        let mut bytes = Vec::with_capacity(text.len() + 16);
        if bracketed {
            bytes.extend_from_slice(b"\x1b[200~");
        }
        bytes.extend_from_slice(text.replace('\x1b', "").as_bytes());
        if bracketed {
            bytes.extend_from_slice(b"\x1b[201~");
        }
        bytes.push(b'\r');
        p.vt.scroll_to_bottom();
        p.vt.clear_selection();
        p.write(&bytes);
        if p.state.as_deref() == Some("blocked") {
            p.infer.on_user_input();
        }
    }
}
