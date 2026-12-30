//! Ripresa di un delegato fermo (#288). La stessa sessione non può stare in due processi: se quello di
//! prima si sta ancora chiudendo il messaggio aspetta in [`DelegateRun::held`] e il processo nuovo
//! parte al `Wake::Delegate` che segnala la fine. Intanto la delega risulta già al lavoro.

use super::*;
use std::path::Path;

pub(super) const UNTRUSTED_RESUME: &str = "La cartella del progetto non è più fidata in Spritzer: non si può riprendere il delegato.";
pub(super) const NO_SESSION: &str = "La sessione di questo delegato non si può riprendere: avvia una delega nuova con `delegate`.";

/// Perché un delegato fermo non riparte.
pub(super) enum ReopenError {
    Untrusted,
    NoSession,
    Start(ProjectAgent, ChatError),
}

impl DelegateRun {
    /// Il processo di prima si sta ancora chiudendo.
    fn closing(&self) -> bool {
        self.resting.as_ref().is_some_and(|c| c.outcome().is_none())
    }
}

impl DelegateHub {
    /// Riaccende il processo della delega `id`, se non c'è più, riprendendone la sessione. Se quello
    /// di prima si sta ancora chiudendo ci pensa [`Self::resume_rested`].
    pub(super) fn reopen(&mut self, pane: u32, id: &str, trust_file: Option<&Path>, config: &Config, job: Option<&Job>) -> Result<(), ReopenError> {
        let Some(run) = self.run_mut(pane, id).filter(|r| r.session.is_none()) else { return Ok(()) };
        if !run.continuable() {
            return Err(ReopenError::NoSession);
        }
        if !trust::is_trusted(trust_file, &run.cwd) {
            return Err(ReopenError::Untrusted);
        }
        if run.closing() {
            return Ok(());
        }
        run.resting = None;
        let agent = run.agent.clone();
        let options = StartOptions {
            trusted: true,
            command: super::super::chat_glue::command_of(agent.engine, config),
            cwd: run.cwd.clone(),
            resume: run.conversation.session().map(str::to_string),
            model: agent.model.clone().filter(|m| !m.is_empty()),
            effort: agent.effort.clone().filter(|e| !e.is_empty()),
            mode: run.conversation.mode(),
            mcp: None,
            isolated: false,
            env: config.agent_env.resolve(Target::of_engine(agent.engine), &agent_env::process_env),
        };
        let (session, key) = self.open_session(agent.engine, &options, job).map_err(|e| ReopenError::Start(agent, e))?;
        let Some(run) = self.run_mut(pane, id) else { return Ok(()) };
        run.session = Some(session);
        let old = run.key.replace(key);
        if let Some(old) = old {
            self.keys.remove(&old);
        }
        self.keys.insert(key, RunRef { pane, id: id.to_string() });
        Ok(())
    }

    /// Fa ripartire i delegati il cui processo di prima ha finito di chiudersi e che hanno un
    /// messaggio da ricevere. Quelli fermati o chiusi intanto non ne hanno più.
    pub(super) fn resume_rested(
        &mut self,
        config: &Config,
        job: Option<&Job>,
        parents: &mut dyn FnMut(u32) -> Option<ParentView>,
        notices: &mut Vec<Notice>,
    ) {
        let ready = |r: &&DelegateRun| !r.held.is_empty() && !r.closing();
        let ids: Vec<(u32, String)> =
            self.slots.iter().flat_map(|(pane, s)| s.runs.iter().filter(ready).map(|r| (*pane, r.id.clone()))).collect();
        for (pane, id) in ids {
            // La fiducia può essere cambiata mentre si aspettava.
            let trust_file = parents(pane).and_then(|p| p.trust_file);
            let opened = self.reopen(pane, &id, trust_file.as_deref(), config, job);
            let Some(run) = self.run_mut(pane, &id) else { continue };
            let held = std::mem::take(&mut run.held);
            match opened {
                Ok(()) => run.send(held),
                Err(e) => notices.push(Notice { pane, error: not_resumed(run, e) }),
            }
        }
    }
}

/// La ripresa rimandata non è riuscita: chi aspettava lo sa e il turno già aperto si chiude.
/// Restituisce l'errore da mostrare all'utente.
fn not_resumed(run: &mut DelegateRun, why: ReopenError) -> ChatError {
    let (text, cause, notice) = match why {
        ReopenError::Untrusted => {
            let e = ChatError::new(ErrorKind::Untrusted, UNTRUSTED_RESUME);
            (UNTRUSTED_RESUME.to_string(), e.clone(), e)
        }
        ReopenError::NoSession => {
            let e = ChatError::new(ErrorKind::Other, NO_SESSION);
            (NO_SESSION.to_string(), e.clone(), e)
        }
        ReopenError::Start(agent, e) => {
            let (text, notice) = start_failure(&agent, &e, "Impossibile riprendere");
            (text, e, notice)
        }
    };
    let waiters = std::mem::take(&mut run.waiters);
    let told = !waiters.is_empty();
    waiters.into_iter().for_each(|w| reply_done(w, text.clone(), true));
    let now = now_ms();
    let _ = run.conversation.apply(ChatEvent::Error { error: cause.clone() }, now);
    let _ = run.conversation.apply(ChatEvent::TurnEnded { end: TurnEnd::Failed }, now);
    run.last_error = Some(cause);
    let _ = finalize_run(run, TurnEnd::Failed, None);
    // Il delegante ha già avuto l'errore come risposta: non lo si risveglia per ridirglielo.
    run.report_read |= told;
    notice
}
