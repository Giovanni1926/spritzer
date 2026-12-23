//! Finestra del prompt: piano a micro-prompt con conferma (#187). Il modello puro sta in
//! `entity::prompt::microplan`, il pannello in `boundary/ui/explorer/prompt_microplan.rs`.
//!
//! «Dividi in passi» parte dal «Dopo» (segreti già oscurati, variabili espanse, allegati in
//! coda): riconosce l'elenco numerato e apre l'anteprima. Il primo passo parte solo dopo la
//! conferma; dopo ogni passo si aspetta la fine del turno dell'agente (stato `done`/`idle`,
//! segnale `done` dell'hook o cambio di stato del pane) o una risposta nuova nei fatti di
//! sessione. Se scade il timeout il pannello mostra «Continua». Annullamento, uscita
//! dell'agente, chiusura del pane ed errori di invio chiudono il piano e disarmano il timer.

use super::App;
use crate::boundary::system::{session_facts, usage};
use crate::boundary::ui::explorer::{MicroAction, MicroPhase, MicroShown};
use crate::entity::i18n::{fill, lang, tr};
use crate::entity::layout::PaneId;
use crate::entity::prompt::microplan::{Action, Error as PlanError, MicroPlan, Phase};
use crate::entity::prompt::send::SendCheck;
use std::time::Instant;

/// Timer del timeout del passo in attesa.
pub(super) const MICROPLAN_TIMER: usize = 0x5181;

/// Stato del piano a passi in `App`.
#[derive(Default)]
pub(super) struct MicroPlanState {
    plan: Option<MicroPlan>,
    /// Pane a cui il piano è stato legato alla conferma.
    dest: Option<PaneId>,
    /// `last_response_at` del pane all'invio del passo in attesa.
    response_mark: Option<i64>,
    /// Secondi Unix dell'invio: una risposta con ora precedente è di un turno già chiuso.
    sent_unix: i64,
    /// Il pane è passato a `working` dopo l'invio di questo passo.
    saw_working: bool,
}

/// Fase dell'entità tradotta in quella mostrata dalla vista.
fn phase_view(phase: &Phase) -> MicroPhase {
    match phase {
        Phase::Preview => MicroPhase::Preview,
        Phase::Confirm => MicroPhase::Confirm,
        Phase::Waiting { step } => MicroPhase::Waiting { step: *step },
        Phase::TimedOut { step } => MicroPhase::TimedOut { step: *step },
        Phase::Done => MicroPhase::Done,
        Phase::Cancelled => MicroPhase::Cancelled,
        Phase::Failed { step, message } => MicroPhase::Failed { step: *step, message: message.clone() },
    }
}

/// Dati da mostrare nel pannello per un piano.
fn shown_of(plan: &MicroPlan, destination: Option<String>) -> MicroShown {
    MicroShown {
        phase: phase_view(plan.phase()),
        context: plan.context().to_string(),
        steps: plan.steps().to_vec(),
        destination,
        completed: plan.completed(),
        timeout_secs: plan.timeout().as_secs(),
    }
}

/// Una risposta nuova nei fatti di sessione: il valore è cambiato rispetto all'invio e non è
/// anteriore all'invio stesso (le date dei fatti sono in secondi interi).
fn fresh_response(mark: Option<i64>, current: Option<i64>, sent_unix: i64) -> bool {
    matches!(current, Some(t) if Some(t) != mark && t > sent_unix)
}

/// Un segnale `done` dell'hook è valido anche se lo stato era già `done`/`idle` solo quando il
/// pane è passato a `working` dopo l'invio: altrimenti è il segnale doppio dello stesso turno.
fn hook_done_allowed(already_idle: bool, saw_working: bool) -> bool {
    !already_idle || saw_working
}

fn plan_error(e: &PlanError) -> String {
    match e {
        PlanError::InvalidStep(i) => fill("passo {} inesistente", &[&(i + 1).to_string()]),
        PlanError::EmptyStep(i) => fill("il testo del passo {} è vuoto", &[&(i + 1).to_string()]),
        PlanError::NotEditing => tr("il piano non è più in anteprima").to_string(),
    }
}

impl App {
    fn prompt_microplan_disarm(&self) {
        self.win.kill_timer(MICROPLAN_TIMER);
    }

    /// Arma il timer sulla scadenza del passo in attesa, o lo ferma se non c'è.
    fn prompt_microplan_arm(&self) {
        match self.prompt.microplan.plan.as_ref().and_then(|p| p.deadline()) {
            Some(deadline) => {
                let wait = deadline.saturating_duration_since(Instant::now());
                let ms = wait.as_millis().clamp(10, u32::MAX as u128) as u32;
                self.win.set_timer(MICROPLAN_TIMER, ms);
            }
            None => self.prompt_microplan_disarm(),
        }
    }

    fn prompt_microplan_refresh(&mut self) {
        self.prompt_sync_view();
        self.invalidate();
        self.dock_invalidate();
    }

    /// Aggiorna la vista del pannello; true se è cambiata. Controlla anche che il pane legato al
    /// piano esista ancora.
    pub(super) fn prompt_microplan_sync(&mut self) -> bool {
        let lost = self.prompt.microplan.dest.is_some_and(|dest| {
            self.prompt.microplan.plan.as_ref().is_some_and(|p| matches!(p.phase(), Phase::Waiting { .. } | Phase::TimedOut { .. }))
                && self.panes.get(&dest).is_none_or(|pane| pane.back_to_shell())
        });
        if lost {
            self.prompt_microplan_fail(tr("l'agente è uscito o il pane è stato chiuso").to_string());
        }
        let shown = self.prompt_microplan_shown();
        self.explorer.set_prompt_microplan(shown)
    }

    fn prompt_microplan_shown(&self) -> Option<MicroShown> {
        let plan = self.prompt.microplan.plan.as_ref()?;
        let destination = match plan.phase() {
            Phase::Preview | Phase::Confirm => self.prompt_destination_label(),
            _ => self.prompt.microplan.dest.filter(|id| self.panes.contains_key(id)).map(|id| self.pane_name(id)),
        };
        Some(shown_of(plan, destination))
    }

    /// Azione chiesta dal pannello del piano a passi.
    pub(super) fn prompt_microplan_action(&mut self, action: MicroAction) {
        match action {
            MicroAction::Split => self.prompt_microplan_split(),
            MicroAction::AskConfirm => {
                if let Some(plan) = self.prompt.microplan.plan.as_mut() {
                    plan.ask_confirm();
                }
                self.prompt_microplan_arm();
            }
            MicroAction::Decline => {
                if let Some(plan) = self.prompt.microplan.plan.as_mut() {
                    plan.decline();
                }
                self.prompt_microplan_arm();
            }
            MicroAction::Confirm => self.prompt_microplan_confirm(),
            MicroAction::EditStep { index, text } => {
                if let Some(plan) = self.prompt.microplan.plan.as_mut()
                    && let Err(e) = plan.edit_step(index, &text)
                {
                    self.status_msg = plan_error(&e);
                }
            }
            MicroAction::EditContext(text) => {
                if let Some(plan) = self.prompt.microplan.plan.as_mut()
                    && let Err(e) = plan.edit_context(&text)
                {
                    self.status_msg = plan_error(&e);
                }
            }
            MicroAction::MoveUp(index) => {
                if let Some(plan) = self.prompt.microplan.plan.as_mut()
                    && let Err(e) = plan.move_up(index)
                {
                    self.status_msg = plan_error(&e);
                }
            }
            MicroAction::MoveDown(index) => {
                if let Some(plan) = self.prompt.microplan.plan.as_mut()
                    && let Err(e) = plan.move_down(index)
                {
                    self.status_msg = plan_error(&e);
                }
            }
            MicroAction::Continue => self.prompt_microplan_continue(),
            MicroAction::Cancel => self.prompt_microplan_cancel(),
            MicroAction::Close => {
                self.prompt_microplan_disarm();
                self.prompt.microplan = MicroPlanState::default();
            }
        }
        self.prompt_microplan_refresh();
    }

    /// «Dividi in passi»: riconosce l'elenco numerato nel «Dopo» corrente.
    fn prompt_microplan_split(&mut self) {
        self.prompt_analyze_now();
        let Some(snap) = self.explorer.prompt_snapshot() else { return };
        let Some(plan) = MicroPlan::from_prompt(&snap.after) else {
            self.status_msg = tr("Nessun elenco numerato da dividere in passi").to_string();
            return;
        };
        self.prompt_microplan_disarm();
        let n = plan.len();
        self.prompt.microplan = MicroPlanState { plan: Some(plan), ..Default::default() };
        self.status_msg = fill("piano a passi: {} passi pronti nell'anteprima", &[&n.to_string()]);
    }

    fn prompt_microplan_confirm(&mut self) {
        let Some(plan) = self.prompt.microplan.plan.as_ref() else { return };
        if !matches!(plan.phase(), Phase::Confirm) {
            return;
        }
        let Some(dest) = self.prompt.destination else {
            self.status_msg = tr("Nessuna destinazione per il piano a passi").to_string();
            return;
        };
        if !self.is_agent_pane(dest) {
            self.status_msg = tr("Nessuna destinazione per il piano a passi").to_string();
            return;
        }
        match self.prompt_send_check(dest) {
            Some(SendCheck::Ready) => {}
            Some(check) => {
                self.status_msg = check.notice(lang(), &self.pane_name(dest)).unwrap_or_default();
                return;
            }
            None => {
                self.status_msg = tr("Nessuna destinazione per il piano a passi").to_string();
                return;
            }
        }
        self.prompt.microplan.dest = Some(dest);
        let now = Instant::now();
        let (action, len) = {
            let Some(plan) = self.prompt.microplan.plan.as_mut() else { return };
            let len = plan.len();
            (plan.confirm(now), len)
        };
        self.prompt_microplan_apply(action, len);
    }

    fn prompt_microplan_continue(&mut self) {
        let now = Instant::now();
        let (action, len) = {
            let Some(plan) = self.prompt.microplan.plan.as_mut() else { return };
            let len = plan.len();
            (plan.continue_after_timeout(now), len)
        };
        self.prompt_microplan_apply(action, len);
    }

    fn prompt_microplan_cancel(&mut self) {
        if self.prompt.microplan.plan.as_mut().is_some_and(|p| p.cancel()) {
            self.prompt_microplan_disarm();
            self.status_msg = tr("piano a passi annullato").to_string();
        }
    }

    fn prompt_microplan_fail(&mut self, message: String) -> bool {
        let failed = self.prompt.microplan.plan.as_mut().is_some_and(|p| p.fail(message.clone()));
        if failed {
            self.prompt_microplan_disarm();
            self.status_msg = fill("piano a passi fermato: {}", &[&message]);
        }
        failed
    }

    /// Esegue l'azione decisa dal piano: scrive il passo nel pane e arma il timeout, oppure chiude.
    fn prompt_microplan_apply(&mut self, action: Action, len: usize) {
        match action {
            Action::None => {
                self.prompt_microplan_arm();
            }
            Action::Send { index, text, .. } => {
                let Some(dest) = self.prompt.microplan.dest else {
                    self.prompt_microplan_fail(tr("Nessuna destinazione per il piano a passi").to_string());
                    return;
                };
                if !self.panes.contains_key(&dest) || !self.is_agent_pane(dest) {
                    self.prompt_microplan_fail(tr("l'agente è uscito o il pane è stato chiuso").to_string());
                    return;
                }
                match self.prompt_send_check(dest) {
                    Some(SendCheck::Ready) => {}
                    Some(check) => {
                        let why = check
                            .notice(lang(), &self.pane_name(dest))
                            .unwrap_or_else(|| tr("destinazione non disponibile").to_string());
                        self.prompt_microplan_fail(why);
                        return;
                    }
                    None => {
                        self.prompt_microplan_fail(tr("l'agente è uscito o il pane è stato chiuso").to_string());
                        return;
                    }
                }
                self.paste_to_pane(dest, &text, true);
                self.prompt.refs.forget_results();
                self.prompt.microplan.response_mark = session_facts::last_response_at(u64::from(dest.0));
                self.prompt.microplan.sent_unix = usage::unix_now();
                self.prompt.microplan.saw_working = false;
                let pane = self.pane_name(dest);
                self.status_msg = fill(
                    "passo {} di {} inviato a «{}»: attendo la fine del turno",
                    &[&(index + 1).to_string(), &len.to_string(), &pane],
                );
                self.prompt_microplan_arm();
                self.invalidate();
            }
            Action::Finished => {
                self.prompt_microplan_disarm();
                let n = self.prompt.microplan.plan.as_ref().map_or(0, |p| p.completed());
                self.status_msg = fill("piano a passi completato: {} passi inviati", &[&n.to_string()]);
                self.invalidate();
            }
        }
    }

    /// Il passo in attesa è finito (fine turno, hook `done` o risposta): il piano decide il
    /// successivo.
    fn prompt_microplan_complete(&mut self, pane: PaneId, response: bool, now: Instant) {
        if self.prompt.microplan.dest != Some(pane) {
            return;
        }
        let Some(plan) = self.prompt.microplan.plan.as_ref() else { return };
        if !matches!(plan.phase(), Phase::Waiting { .. } | Phase::TimedOut { .. }) {
            return;
        }
        let (action, len) = {
            let Some(plan) = self.prompt.microplan.plan.as_mut() else { return };
            let len = plan.len();
            let action = if response { plan.on_response(now) } else { plan.on_done(now) };
            (action, len)
        };
        self.prompt_microplan_apply(action, len);
        self.prompt_microplan_refresh();
    }

    /// Fine del turno dell'agente nel pane (stato `done`/`idle`). Vale solo se il pane è passato
    /// a `working` dopo l'invio del passo: una fine di turno doppia non avanza due passi.
    pub(super) fn prompt_microplan_turn_end(&mut self, pane: PaneId) {
        if !self.prompt.microplan.saw_working {
            return;
        }
        self.prompt_microplan_complete(pane, false, Instant::now());
    }

    /// Segnale `done` dell'hook: se il passaggio di stato non ha già chiuso il turno.
    pub(super) fn prompt_microplan_hook_done(&mut self, pane: PaneId, already_idle: bool) {
        if !hook_done_allowed(already_idle, self.prompt.microplan.saw_working) {
            return;
        }
        self.prompt_microplan_complete(pane, false, Instant::now());
    }

    /// Il pane ha ripreso a lavorare dopo l'invio del passo.
    pub(super) fn prompt_microplan_saw_working(&mut self, pane: PaneId) {
        if self.prompt.microplan.dest == Some(pane)
            && self.prompt.microplan.plan.as_ref().is_some_and(|p| matches!(p.phase(), Phase::Waiting { .. } | Phase::TimedOut { .. }))
        {
            self.prompt.microplan.saw_working = true;
        }
    }

    /// Timer scaduto: se il passo ha superato la scadenza mostra «Continua» nella vista.
    pub(super) fn prompt_microplan_tick(&mut self) {
        self.win.kill_timer(MICROPLAN_TIMER);
        let now = Instant::now();
        let mut changed = false;
        let mut step = None;
        let mut len = 0;
        if let Some(plan) = self.prompt.microplan.plan.as_mut() {
            len = plan.len();
            changed = plan.on_timer(now);
            if changed && let Phase::TimedOut { step: s } = plan.phase() {
                step = Some(*s);
            }
        }
        self.prompt_microplan_arm();
        if changed {
            if let Some(s) = step {
                self.status_msg = fill(
                    "passo {} di {}: tempo scaduto, premi «Continua»",
                    &[&(s + 1).to_string(), &len.to_string()],
                );
            }
            self.prompt_microplan_refresh();
        }
    }

    /// Fatti di sessione cambiati: una risposta nuova del pane legato al piano completa il passo.
    pub(super) fn prompt_microplan_session_changed(&mut self) {
        let Some(dest) = self.prompt.microplan.dest else { return };
        let active = self
            .prompt
            .microplan
            .plan
            .as_ref()
            .is_some_and(|p| matches!(p.phase(), Phase::Waiting { .. } | Phase::TimedOut { .. }));
        if !active {
            return;
        }
        let current = session_facts::last_response_at(u64::from(dest.0));
        if !fresh_response(self.prompt.microplan.response_mark, current, self.prompt.microplan.sent_unix) {
            return;
        }
        self.prompt.microplan.response_mark = current;
        // Lo stato del pane non ha ancora finito il turno: lo farà il passaggio a `done`/`idle`.
        if self.prompt_target(dest).is_some_and(|t| t.working) {
            return;
        }
        self.prompt_microplan_complete(dest, true, Instant::now());
    }

    /// L'agente del pane è uscito o la sessione è finita: il piano si ferma con un errore.
    pub(super) fn prompt_microplan_pane_gone(&mut self, pane: PaneId) {
        if self.prompt.microplan.dest == Some(pane) && self.prompt_microplan_fail(tr("l'agente è uscito o la sessione è finita").to_string()) {
            self.prompt_microplan_refresh();
        }
    }

    /// Terminali chiusi: se contengono il pane del piano, il piano si ferma con un errore.
    pub(super) fn prompt_microplan_on_panes_closed(&mut self, panes: &[PaneId]) {
        let Some(dest) = self.prompt.microplan.dest else { return };
        if panes.contains(&dest) && self.prompt_microplan_fail(tr("il pane di destinazione è stato chiuso").to_string()) {
            self.prompt_microplan_refresh();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::prompt::microplan::DEFAULT_TIMEOUT;
    use std::time::Duration;

    const PROMPT: &str = "Contesto.\n1. Primo\n2. Secondo\n3. Terzo";

    #[test]
    fn phases_are_mirrored_for_the_panel() {
        let t0 = Instant::now();
        let timeout = Duration::from_secs(30);
        let mut p = MicroPlan::from_prompt_with_timeout(PROMPT, timeout).unwrap();
        let s = shown_of(&p, Some("Claude".into()));
        assert_eq!(s.phase, MicroPhase::Preview);
        assert_eq!(s.context, "Contesto.");
        assert_eq!(s.steps, ["Primo", "Secondo", "Terzo"]);
        assert_eq!(s.timeout_secs, 30);
        assert_eq!(s.destination.as_deref(), Some("Claude"));
        assert_eq!(s.completed, 0);

        assert!(p.ask_confirm());
        assert_eq!(shown_of(&p, None).phase, MicroPhase::Confirm);
        let _ = p.confirm(t0);
        assert_eq!(shown_of(&p, Some("Claude".into())).phase, MicroPhase::Waiting { step: 0 });
        assert!(p.on_timer(t0 + timeout));
        assert_eq!(shown_of(&p, Some("Claude".into())).phase, MicroPhase::TimedOut { step: 0 });
        assert_eq!(p.continue_after_timeout(t0 + timeout + Duration::from_secs(1)).clone(), Action::Send {
            index: 1,
            text: "Contesto.\n\nSecondo".into(),
            deadline: t0 + timeout + Duration::from_secs(1) + timeout,
        });
        let _ = p.on_done(t0 + timeout + Duration::from_secs(2));
        let _ = p.on_done(t0 + timeout + Duration::from_secs(3));
        assert_eq!(shown_of(&p, Some("Claude".into())).phase, MicroPhase::Done);
        assert_eq!(shown_of(&p, Some("Claude".into())).completed, 3);

        let mut failed = MicroPlan::from_prompt(PROMPT).unwrap();
        assert!(failed.ask_confirm());
        let _ = failed.confirm(t0);
        assert!(failed.fail("agente uscito"));
        assert_eq!(
            shown_of(&failed, None).phase,
            MicroPhase::Failed { step: Some(0), message: "agente uscito".into() }
        );
        let mut cancelled = MicroPlan::from_prompt(PROMPT).unwrap();
        assert!(cancelled.cancel());
        assert_eq!(shown_of(&cancelled, None).phase, MicroPhase::Cancelled);
        assert_eq!(MicroPlan::from_prompt(PROMPT).unwrap().timeout(), DEFAULT_TIMEOUT);
    }

    #[test]
    fn session_facts_response_must_be_new_and_after_the_send() {
        assert!(fresh_response(None, Some(100), 99));
        assert!(fresh_response(Some(50), Some(100), 99));
        assert!(!fresh_response(None, None, 99));
        assert!(!fresh_response(Some(100), Some(100), 99), "stessa risposta già vista");
        assert!(!fresh_response(None, Some(99), 99), "risposta dello stesso secondo dell'invio");
        assert!(!fresh_response(None, Some(50), 99), "risposta di un turno precedente");
    }

    #[test]
    fn hook_done_is_ignored_for_a_stale_idle_state_without_working() {
        assert!(hook_done_allowed(false, false));
        assert!(hook_done_allowed(true, true));
        assert!(hook_done_allowed(false, true));
        assert!(!hook_done_allowed(true, false));
    }

    #[test]
    fn plan_errors_are_explained() {
        assert!(plan_error(&PlanError::InvalidStep(2)).contains("3"));
        assert!(plan_error(&PlanError::EmptyStep(0)).contains("1"));
        assert!(!plan_error(&PlanError::NotEditing).is_empty());
    }
}
