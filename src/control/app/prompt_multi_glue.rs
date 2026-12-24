//! Finestra del prompt: invio a più destinazioni con «Dopo» separati (#181). Modello in
//! `entity::prompt::multi`, pannello in `crate::boundary::ui::explorer` (`prompt_multi.rs`).
//!
//! Il «Dopo» di una destinazione dipende da lei (fatti della sessione, `{{cwd}}`, `{{branch}}`,
//! «l'errore», costo): a ogni turno la destinazione della finestra diventa quel pane, si rifà
//! l'analisi e si passa dagli stessi controlli dell'invio singolo ([`App::prompt_send_to`]). Alla
//! fine torna la destinazione di prima, con la sua analisi.
//!
//! La domanda sul budget si fa una volta sola, prima del primo invio.

use super::App;
use super::prompt_glue::SendStep;
use crate::boundary::ui::explorer::{MultiAction, MultiLine, MultiRow, MultiShown};
use crate::entity::i18n::{fill, lang, tr};
use crate::entity::layout::PaneId;
use crate::entity::prompt::estimate::Cost;
use crate::entity::prompt::multi::{
    Candidate, DestinationState, Selection, SendOutcome, SendReport, WriteResult, send_many,
};
use crate::entity::prompt::send::{Refusal, SendCheck};
use std::cell::RefCell;

/// Voce «Più destinazioni…» del menu delle destinazioni, oltre gli indici dei pane.
pub(super) const MULTI_MENU_ID: u32 = 10_000;

/// Scelta a più destinazioni in `App`.
#[derive(Default)]
pub(super) struct MultiState {
    selection: Selection,
    /// Pane agente della tab, nell'ordine dell'invio.
    candidates: Vec<Candidate>,
    /// Cartella del workspace della scelta: cambiando workspace la scelta si annulla.
    root: String,
    /// Esito dell'ultimo invio, mostrato finché non si chiude.
    report: Vec<MultiLine>,
    /// Invio in corso (anche durante la domanda sul costo): un secondo «Invia» non fa niente.
    busy: bool,
}

impl MultiState {
    /// La finestra sta scegliendo più destinazioni.
    pub(super) fn selecting(&self) -> bool {
        self.selection.is_multi()
    }

    /// Pane scelti finora.
    pub(super) fn selected(&self) -> Vec<PaneId> {
        self.selection.selected()
    }

    /// Quante destinazioni sono spuntate, mentre se ne scelgono più d'una.
    pub(super) fn chosen_count(&self) -> Option<usize> {
        self.selecting().then(|| self.selection.selected().len())
    }
}

/// Elenco aggiornato: i candidati noti tengono il posto (quelli spariti risultano usciti, così
/// l'invio li salta con la loro nota), i nuovi vanno in fondo.
fn merge_candidates(old: &[Candidate], fresh: Vec<Candidate>) -> Vec<Candidate> {
    let mut out: Vec<Candidate> = old
        .iter()
        .map(|o| match fresh.iter().find(|f| f.id == o.id) {
            Some(f) => f.clone(),
            None => Candidate { state: DestinationState::Exited, ..o.clone() },
        })
        .collect();
    out.extend(fresh.into_iter().filter(|f| !old.iter().any(|o| o.id == f.id)));
    out
}

/// Stato della destinazione dal controllo d'invio; `None` se non è più un agente.
fn state_of_check(check: Option<SendCheck>) -> Option<DestinationState> {
    match check? {
        SendCheck::Refused(Refusal::NotAgent) => None,
        SendCheck::Refused(Refusal::DialogOpen) => Some(DestinationState::DialogOpen),
        SendCheck::ConfirmQueued => Some(DestinationState::Working),
        // Il bracketed paste mancante lo spiega l'invio.
        SendCheck::Ready | SendCheck::Refused(Refusal::NoBracketedPaste) => Some(DestinationState::Ready),
    }
}

/// Righe dell'esito, una per destinazione.
fn report_lines(report: &SendReport) -> Vec<MultiLine> {
    report
        .results
        .iter()
        .map(|r| {
            let text = match &r.outcome {
                SendOutcome::Sent { queued: false } => fill("«{}»: inviato", &[&r.name]),
                SendOutcome::Sent { queued: true } => fill("«{}»: in coda", &[&r.name]),
                // Il motivo è già la frase dell'invio singolo.
                SendOutcome::Failed(why) => fill("«{}»: invio non riuscito ({})", &[&r.name, why]),
                _ => r.note(lang()).unwrap_or_default(),
            };
            MultiLine { text, ok: matches!(r.outcome, SendOutcome::Sent { .. }) }
        })
        .collect()
}

impl App {
    /// I pane agente attivi della tab corrente con il loro stato.
    fn prompt_multi_candidates(&self) -> Vec<Candidate> {
        self.tab_panes()
            .into_iter()
            .filter_map(|id| {
                let target = self.prompt_target(id)?;
                if !target.agent {
                    return None;
                }
                let p = self.panes.get(&id)?;
                let state = DestinationState::from_agent(p.state.as_deref(), target.dialog);
                Some(Candidate::new(id, self.pane_name(id), p.app(), state))
            })
            .collect()
    }

    /// Vero se il menu delle destinazioni può offrire la scelta a più destinazioni.
    pub(super) fn prompt_multi_available(&self) -> bool {
        !self.prompt_multi_candidates().is_empty()
    }

    /// «Più destinazioni…» dal menu della destinazione.
    pub(super) fn prompt_multi_open(&mut self) {
        self.prompt_compare_cancel();
        let candidates = self.prompt_multi_candidates();
        let destination = self.prompt.destination;
        let multi = &mut self.prompt.multi;
        if candidates.is_empty() || multi.busy {
            return;
        }
        if !multi.selection.is_multi() {
            multi.selection = Selection::new(destination);
            multi.selection.enter_multi(&candidates);
        }
        multi.candidates = candidates;
        multi.report.clear();
        multi.root = self.tabs.get(self.active).map(|t| t.cwd.clone()).unwrap_or_default();
        self.prompt_multi_read_branches();
        self.prompt_multi_refresh();
    }

    /// Torna alla destinazione singola senza inviare; toglie anche l'esito mostrato.
    pub(super) fn prompt_multi_cancel(&mut self) {
        self.prompt.multi.selection.cancel();
        self.prompt.multi.report.clear();
    }

    /// Azione chiesta dal pannello.
    pub(super) fn prompt_multi_action(&mut self, action: MultiAction) {
        match action {
            MultiAction::Toggle(id) => {
                let multi = &mut self.prompt.multi;
                multi.selection.toggle(id, &multi.candidates);
                self.prompt_multi_read_branches();
            }
            MultiAction::Close => self.prompt_multi_cancel(),
        }
        self.prompt_multi_refresh();
    }

    fn prompt_multi_refresh(&mut self) {
        self.prompt_sync_view();
        self.invalidate();
        self.dock_invalidate();
    }

    /// Con `{{branch}}` nel testo i branch delle destinazioni scelte si leggono subito, così
    /// all'invio ci sono.
    fn prompt_multi_read_branches(&mut self) {
        if !self.explorer.prompt_snapshot().is_some_and(|s| s.text.contains("{{branch}}")) {
            return;
        }
        for id in self.prompt.multi.selection.selected() {
            if let Some(cwd) = self.panes.get(&id).map(|p| p.cwd.clone()).filter(|c| !c.is_empty()) {
                self.prompt_vars_branch(&cwd);
            }
        }
    }

    /// Allinea il pannello della finestra del prompt; true se è cambiato.
    pub(super) fn prompt_multi_sync(&mut self) -> bool {
        if self.prompt.multi.selection.is_multi() && !self.prompt.multi.busy {
            let root = self.tabs.get(self.active).map(|t| t.cwd.as_str()).unwrap_or_default();
            if root != self.prompt.multi.root {
                self.prompt_multi_cancel();
            } else {
                let fresh = self.prompt_multi_candidates();
                self.prompt.multi.candidates = merge_candidates(&self.prompt.multi.candidates, fresh);
            }
        }
        let multi = &self.prompt.multi;
        let shown = if multi.selection.is_multi() {
            let chosen = multi.selection.selected();
            let rows = multi
                .candidates
                .iter()
                .map(|c| MultiRow {
                    id: c.id,
                    name: c.name.clone(),
                    state: c.state.label(lang()).to_string(),
                    valid: c.state.is_valid(),
                    checked: chosen.contains(&c.id),
                })
                .collect();
            Some(MultiShown::Choose(rows))
        } else {
            (!multi.report.is_empty()).then(|| MultiShown::Report(multi.report.clone()))
        };
        self.explorer.set_prompt_multi(shown)
    }

    /// «Invia» con più destinazioni: in sequenza, con esito per ognuna.
    pub(super) fn prompt_multi_send(&mut self) {
        if self.prompt.multi.busy {
            return;
        }
        let chosen = self.prompt.multi.selection.selected();
        if chosen.is_empty() {
            self.status_msg = tr("Nessuna destinazione selezionata").to_string();
            self.invalidate();
            return;
        }
        let Some(snap) = self.explorer.prompt_snapshot() else { return };
        let previous = self.prompt.destination;
        self.prompt.multi.busy = true;
        if !self.prompt_multi_ready(&chosen) {
            self.prompt.multi.busy = false;
            self.prompt_multi_refresh();
            return;
        }
        let mut selection = std::mem::take(&mut self.prompt.multi.selection);
        let candidates = self.prompt.multi.candidates.clone();
        let app = RefCell::new(&mut *self);
        let report = send_many(
            &mut selection,
            &candidates,
            |id| state_of_check(app.borrow().prompt_send_check(id)),
            // Il «Dopo» si calcola nell'invio, con la destinazione della finestra su questo pane.
            |id| app.borrow_mut().prompt.destination = Some(id),
            |id, _| app.borrow_mut().prompt_multi_write(id),
        );
        self.prompt.multi.selection = selection;
        self.prompt.multi.busy = false;
        let Ok(report) = report else { return };
        self.prompt.destination = previous.or(report.first_sent()).filter(|id| self.panes.contains_key(id));
        let sent = report.sent().len();
        if sent > 0 {
            // Con un file collegato le modifiche non salvate restano da recuperare.
            if self.prompt.file.is_none() {
                self.prompt_draft_sent(&snap.text);
            }
            // Prompt nuovo: anche i template usati e le sezioni ripartono da zero (#222/#223).
            self.explorer.clear_prompt_templates(snap.console);
            // Gli agenti stanno per cambiare i file: al prossimo prompt le righe si ricercano.
            self.prompt.refs.forget_results();
            // Nuovo invio: cadono le spunte del prompt corrente, il ricordo del workspace resta.
            self.prompt.checklist.reset_for_new_send();
            self.prompt_impact_forget();
        }
        self.prompt.multi.report = report_lines(&report);
        self.status_msg =
            fill("prompt inviato a {} destinazioni su {}", &[&sent.to_string(), &report.results.len().to_string()]);
        self.prompt_analyze_now();
        self.prompt_multi_refresh();
    }

    /// Prima di inviare: con un dato ancora in lettura non parte niente (la scelta resta), e sopra
    /// un limite di costo si chiede una volta sola per tutte le destinazioni.
    fn prompt_multi_ready(&mut self, chosen: &[PaneId]) -> bool {
        let previous = self.prompt.destination;
        let mut costs: Vec<(PaneId, Option<Cost>)> = Vec::new();
        let mut ready = true;
        for &id in chosen {
            if self.prompt_send_check(id).is_none_or(|c| matches!(c, SendCheck::Refused(_))) {
                continue;
            }
            self.prompt.destination = Some(id);
            self.prompt_analyze_now();
            if self.prompt_vars_block_send() || self.prompt_attach_block_send() {
                ready = false;
                break;
            }
            if self.explorer.prompt_snapshot().is_none_or(|s| s.after.is_empty()) {
                ready = false;
                break;
            }
            costs.push((id, self.prompt_cost(self.prompt.tokens_after)));
        }
        self.prompt.destination = previous;
        self.prompt_analyze_now();
        ready && self.prompt_budget_allows_all(&costs)
    }

    /// Invio a una destinazione dell'elenco; la finestra è già puntata su di lei.
    fn prompt_multi_write(&mut self, id: PaneId) -> WriteResult {
        self.status_msg.clear();
        match self.prompt_send_to(id, true, false) {
            SendStep::Done { sent: true, .. } => WriteResult::Sent,
            _ if self.status_msg.is_empty() => WriteResult::Failed(tr("niente da inviare").to_string()),
            _ => WriteResult::Failed(self.status_msg.clone()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cand(id: u32, state: DestinationState) -> Candidate {
        Candidate::new(PaneId(id), format!("agente {id}"), None, state)
    }

    #[test]
    fn merged_candidates_keep_order_and_mark_the_gone_ones() {
        let old = [cand(1, DestinationState::Ready), cand(2, DestinationState::Ready)];
        let fresh = vec![cand(3, DestinationState::Ready), cand(2, DestinationState::Working)];
        let got = merge_candidates(&old, fresh);
        assert_eq!(
            got,
            vec![
                cand(1, DestinationState::Exited),
                cand(2, DestinationState::Working),
                cand(3, DestinationState::Ready),
            ]
        );
    }

    #[test]
    fn send_check_maps_to_destination_state() {
        assert_eq!(state_of_check(None), None);
        assert_eq!(state_of_check(Some(SendCheck::Refused(Refusal::NotAgent))), None);
        assert_eq!(state_of_check(Some(SendCheck::Refused(Refusal::DialogOpen))), Some(DestinationState::DialogOpen));
        assert_eq!(state_of_check(Some(SendCheck::ConfirmQueued)), Some(DestinationState::Working));
        assert_eq!(state_of_check(Some(SendCheck::Ready)), Some(DestinationState::Ready));
        assert_eq!(
            state_of_check(Some(SendCheck::Refused(Refusal::NoBracketedPaste))),
            Some(DestinationState::Ready)
        );
    }
}
