//! Coda di invio dei prompt per i pane con un agente al lavoro (#180): partenza della voce in testa
//! alla fine del turno, azioni del pannello (riordino, rimozione, «invia ora», «riprendi»),
//! svuotamento con avviso alla chiusura del pane e fermo quando l'agente esce.
//!
//! La fine del turno non scrive subito: Claude Code toglie lo spinner prima che un dialogo sia a
//! schermo e l'hook `Stop` arriva prima che l'agente sia davvero a riposo. Il pane si segna in
//! partenza e dopo [`SETTLE`] si rifanno i controlli dell'invio a mano
//! ([`queue::auto_step`]); con un dialogo aperto si riprova ogni [`RETRY`]. Dopo ogni voce si
//! aspetta un'altra fine di turno.
//!
//! Il testo è il «Dopo» com'era all'accodamento: segreti già oscurati, variabili già espanse. Il
//! pannello è in `crate::boundary::ui::explorer` (`prompt_queue.rs`).

use super::App;
use crate::boundary::ui::explorer::{QueueAction, QueueShown};
use crate::entity::i18n::{fill, lang, tr};
use crate::entity::layout::PaneId;
use crate::entity::prompt::queue::{self, AutoStep, Queues, Reject, State};
use crate::entity::prompt::send::{Refusal, SendCheck, check_send};
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// Timer della partenza automatica.
pub(super) const QUEUE_TIMER: usize = 0x5180;
/// Attesa fra la fine del turno e l'invio.
const SETTLE: Duration = Duration::from_millis(700);
/// Attesa prima di riprovare con un dialogo aperto.
const RETRY: Duration = Duration::from_secs(1);

/// Le code dei prompt (una per pane) in `App`.
#[derive(Default)]
pub(super) struct QueueState {
    queues: Queues,
    /// Agente per cui sono state accodate le voci del pane.
    agents: HashMap<PaneId, Option<String>>,
    /// Pane con una voce in partenza e quando ricontrollarli.
    due: HashMap<PaneId, Instant>,
}

impl App {
    /// Il prompt `text` entra nella coda del pane, il cui agente sta lavorando. Falso se la coda non
    /// lo prende: il motivo va nella barra di stato e il testo resta nella finestra.
    pub(super) fn prompt_queue_accept(&mut self, pane: PaneId, text: &str, verify: Option<&str>) -> bool {
        let app = self.panes.get(&pane).and_then(|p| p.app()).map(str::to_string);
        if self.prompt_queues.queues.queue(pane).is_none_or(|q| q.is_empty()) {
            self.prompt_queues.agents.insert(pane, app);
        } else if !self.prompt_queue_same_agent(pane) {
            self.prompt_queue_stop(pane);
        }
        let pushed = self.prompt_queues.queues.push(pane, text);
        if let Ok(id) = pushed {
            let scope = self.prompt_task_scope().to_vec();
            self.prompt_controls_queue_push(pane, id, &scope, verify);
        }
        self.status_msg = match pushed {
            Ok(_) => tr("prompt in coda: parte alla fine del turno"),
            Err(Reject::Empty) => return false,
            Err(Reject::Full) => tr("coda del prompt piena: il messaggio non è partito"),
            Err(Reject::Stopped) => tr("coda del prompt ferma, il messaggio non è partito: «Riprendi» o togli le voci nel pannello della coda"),
        }
        .to_string();
        self.invalidate();
        pushed.is_ok()
    }

    /// Una voce della coda del pane sta per partire.
    pub(super) fn prompt_queue_leaving(&self, pane: PaneId) -> bool {
        self.prompt_queues.due.contains_key(&pane)
    }

    /// Azione chiesta dal pannello della coda di `pane`.
    pub(super) fn prompt_queue_action(&mut self, pane: PaneId, action: QueueAction) {
        match action {
            QueueAction::Up(id) => {
                self.prompt_queues.queues.move_up(pane, id);
            }
            QueueAction::Down(id) => {
                self.prompt_queues.queues.move_down(pane, id);
            }
            QueueAction::Remove(id) => {
                self.prompt_queues.queues.remove(pane, id);
                self.prompt_controls_queue_drop(pane, id);
            }
            QueueAction::SendNow(id) => self.prompt_queue_send_now(pane, id),
            QueueAction::Resume => self.prompt_queue_resume(pane),
        }
        self.prompt_sync_view();
        self.invalidate();
        self.dock_invalidate();
    }

    /// «Invia ora»: gli stessi controlli dell'invio dalla finestra, ma con l'agente al lavoro la
    /// voce si scrive comunque. Se non può partire resta al suo posto.
    fn prompt_queue_send_now(&mut self, pane: PaneId, id: u64) {
        let Some(check) = self.prompt_target(pane).map(check_send) else { return };
        if check == SendCheck::Refused(Refusal::NotAgent) || !self.prompt_queue_same_agent(pane) {
            self.prompt_queue_stop(pane);
            return;
        }
        if let SendCheck::Refused(_) = check {
            self.status_msg = check.notice(lang(), &self.pane_name(pane)).unwrap_or_default();
            return;
        }
        if let Ok(entry) = self.prompt_queues.queues.send_now(pane, id) {
            self.prompt_queue_write(pane, entry.id, &entry.text);
        }
    }

    /// Scrive una voce già tolta dalla coda. Le altre aspettano la fine del turno che comincia ora.
    fn prompt_queue_write(&mut self, pane: PaneId, id: u64, text: &str) {
        self.prompt_queues.due.remove(&pane);
        let controls = self.prompt_controls_queue_take(pane, id);
        self.prompt_controls_on_send(pane, text, &controls.scope, controls.verify.as_deref());
        self.paste_to_pane(pane, text, true);
        // L'agente sta per cambiare i file: al prossimo prompt le righe si ricercano.
        self.prompt.refs.forget_results();
        let left = self.prompt_queues.queues.queue(pane).map_or(0, |q| q.len());
        self.status_msg = fill("prompt della coda inviato a «{}»: {} in attesa", &[&self.pane_name(pane), &left.to_string()]);
        self.invalidate();
    }

    /// Fine del turno dell'agente nel pane: la prima voce della coda, se c'è, parte fra poco.
    pub(super) fn prompt_queue_turn_end(&mut self, pane: PaneId) {
        if self.prompt_queues.queues.queue(pane).is_some_and(|q| !q.is_empty() && q.state() == State::Queued) {
            self.prompt_queues.due.insert(pane, Instant::now() + SETTLE);
            self.prompt_queue_arm();
        }
    }

    /// Timer: ricontrolla i pane in partenza.
    pub(super) fn prompt_queue_tick(&mut self) {
        let now = Instant::now();
        let ready: Vec<PaneId> = self.prompt_queues.due.iter().filter(|(_, at)| **at <= now).map(|(id, _)| *id).collect();
        for pane in ready {
            self.prompt_queues.due.remove(&pane);
            let Some(check) = self.prompt_target(pane).map(check_send) else { continue };
            let state = self.panes.get(&pane).and_then(|p| p.state.as_deref());
            match queue::auto_step(check, self.prompt_queue_same_agent(pane), state) {
                AutoStep::Send => {
                    if let Some(entry) = self.prompt_queues.queues.turn_end(pane) {
                        self.prompt_queue_write(pane, entry.id, &entry.text);
                    }
                }
                AutoStep::Retry => {
                    if self.prompt_queues.queues.queue(pane).is_some_and(|q| !q.is_empty()) {
                        self.prompt_queues.due.insert(pane, now + RETRY);
                    }
                }
                AutoStep::WaitTurn => {}
                AutoStep::Stop => self.prompt_queue_stop(pane),
            }
        }
        self.prompt_queue_arm();
    }

    /// Programma il timer per il prossimo pane in partenza, o lo ferma.
    fn prompt_queue_arm(&self) {
        match self.prompt_queues.due.values().min() {
            Some(at) => {
                let ms = at.saturating_duration_since(Instant::now()).as_millis().max(10) as u32;
                self.win.set_timer(QUEUE_TIMER, ms);
            }
            None => self.win.kill_timer(QUEUE_TIMER),
        }
    }

    /// Nel pane c'è ancora l'agente per cui sono state accodate le voci.
    fn prompt_queue_same_agent(&self, pane: PaneId) -> bool {
        let then = self.prompt_queues.agents.get(&pane).and_then(|a| a.as_deref());
        queue::same_agent(then, self.panes.get(&pane).and_then(|p| p.app()))
    }

    /// L'agente è uscito: la coda del pane si ferma e le voci restano in attesa (non vanno
    /// scritte nella shell). Avvisa nella barra di stato se c'erano voci da fermare.
    pub(super) fn prompt_queue_stop(&mut self, pane: PaneId) {
        self.prompt_queues.due.remove(&pane);
        let was_stopped = self.prompt_queues.queues.queue(pane).is_some_and(|q| q.state() == State::Stopped);
        let waiting = self.prompt_queues.queues.stop(pane);
        if !was_stopped && waiting > 0 {
            self.status_msg = fill(
                "coda del prompt fermata: l'agente è uscito o la sessione è finita ({} messaggi in attesa)",
                &[&waiting.to_string()],
            );
            self.invalidate();
        }
    }

    /// «Riprendi»: le voci vanno all'agente che c'è adesso nel pane, dalla fine del suo turno o
    /// subito se è a riposo. Lo decide l'utente: un agente nuovo non le riceve da solo.
    fn prompt_queue_resume(&mut self, pane: PaneId) {
        let Some(check) = self.prompt_target(pane).map(check_send) else { return };
        if check == SendCheck::Refused(Refusal::NotAgent) {
            self.status_msg = check.notice(lang(), &self.pane_name(pane)).unwrap_or_default();
            return;
        }
        let app = self.panes.get(&pane).and_then(|p| p.app()).map(str::to_string);
        self.prompt_queues.agents.insert(pane, app);
        if self.prompt_queues.queues.resume(pane) {
            self.status_msg = tr("coda del prompt ripresa").to_string();
            // Se l'agente sta lavorando il controllo rimanda alla fine del turno.
            self.prompt_queue_turn_end(pane);
        }
    }

    /// Terminali chiusi: le loro code si svuotano e, se avevano voci, lo si dice nella barra di stato.
    pub(super) fn prompt_queue_on_panes_closed(&mut self, panes: &[PaneId]) {
        self.prompt_controls_queue_clear(panes);
        let mut lost = 0;
        for pane in panes {
            self.prompt_queues.due.remove(pane);
            self.prompt_queues.agents.remove(pane);
            lost += self.prompt_queues.queues.clear(*pane).len();
        }
        if lost > 0 {
            self.status_msg = fill("coda del prompt svuotata: {} messaggi non inviati", &[&lost.to_string()]);
            self.invalidate();
        }
    }

    /// Allinea il pannello della finestra del prompt; true se è cambiato.
    pub(super) fn prompt_queue_sync(&mut self) -> bool {
        // Agente uscito senza dirlo (nessun hook): il suo ultimo stato resta, ma c'è la shell.
        let running = self.prompt_queues.queues.iter().filter(|(_, q)| !q.is_empty() && q.state() == State::Queued);
        let left: Vec<PaneId> = running.map(|(id, _)| id).filter(|id| self.panes.get(id).is_some_and(|p| p.back_to_shell())).collect();
        for pane in left {
            self.prompt_queue_stop(pane);
        }
        let here = self.tabs.get(self.active).map(|t| t.all_panes()).unwrap_or_default();
        let shown = pick_queue(&self.prompt_queues.queues, self.prompt.destination, &here).and_then(|pane| {
            let q = self.prompt_queues.queues.queue(pane)?;
            let entries = q.entries().iter().map(|e| (e.id, e.text.as_str()));
            QueueShown::new(pane, self.pane_name(pane), q.state() == State::Stopped, entries)
        });
        self.explorer.set_prompt_queue(shown)
    }
}

/// Coda da mostrare: quella della destinazione; se è vuota un'altra con delle voci, prima le ferme,
/// che senza l'utente non ripartono. Contano solo i pane del workspace attivo (`here`).
fn pick_queue(queues: &Queues, destination: Option<PaneId>, here: &[PaneId]) -> Option<PaneId> {
    let full = |pane: &PaneId| here.contains(pane) && queues.queue(*pane).is_some_and(|q| !q.is_empty());
    destination.filter(full).or_else(|| {
        queues.iter().filter(|(pane, _)| full(pane)).min_by_key(|(pane, q)| (q.state() != State::Stopped, pane.0)).map(|(pane, _)| pane)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn panel_shows_the_destination_then_stopped_queues() {
        let (a, b, c) = (PaneId(1), PaneId(2), PaneId(3));
        let here = [a, b, c];
        let mut qs = Queues::default();
        assert_eq!(pick_queue(&qs, Some(a), &here), None);
        qs.push(b, "x").unwrap();
        qs.push(c, "y").unwrap();
        assert_eq!(pick_queue(&qs, Some(c), &here), Some(c));
        assert_eq!(pick_queue(&qs, Some(a), &here), Some(b));
        assert_eq!(pick_queue(&qs, None, &here), Some(b));
        qs.stop(c);
        assert_eq!(pick_queue(&qs, Some(a), &here), Some(c));
        assert_eq!(pick_queue(&qs, Some(b), &here), Some(b));
        // Le code degli altri workspace non si vedono, nemmeno ferme.
        assert_eq!(pick_queue(&qs, Some(a), &[a, b]), Some(b));
        assert_eq!(pick_queue(&qs, Some(c), &[a]), None);
        // Una coda svuotata non conta più.
        qs.turn_end(b);
        qs.clear(c);
        assert_eq!(pick_queue(&qs, Some(b), &here), None);
    }
}
