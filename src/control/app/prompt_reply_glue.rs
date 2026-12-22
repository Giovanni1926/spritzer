//! Finestra del prompt: anteprima dell'ultima risposta dell'agente (#185).
//!
//! La logica pura (estrazione dal transcript, stato «in corso»/«pronta», azioni «Copia» e «Usa
//! come nuovo Prima») sta in `entity::prompt::reply`; i fatti di sessione, già letti in background
//! dal transcript, in `boundary::system::session_facts`. Qui si decide quando mostrare
//! l'anteprima (dopo un invio dalla finestra, finché la finestra resta aperta), si prende lo
//! stato dell'agente di destinazione e si eseguono le due azioni. Niente viene scritto su disco.

use super::App;
use crate::boundary::system::{session_facts, usage};
use crate::boundary::ui::explorer::clipboard_set;
use crate::entity::i18n::tr;
use crate::entity::prompt::reply::{self, ReplyAction, ReplyPreview};

#[derive(Default)]
pub(super) struct ReplyState {
    /// L'anteprima compare dopo un invio riuscito dalla finestra e resta finché è aperta.
    active: bool,
}

impl App {
    /// Dopo un invio riuscito dalla finestra: l'anteprima della risposta è attiva.
    pub(super) fn prompt_reply_activate(&mut self) {
        self.prompt.reply.active = true;
    }

    /// Allinea l'anteprima mostrata alla destinazione e ai fatti di sessione correnti.
    /// Restituisce vero se la vista è cambiata. Chiusa la finestra, l'anteprima si spegne.
    pub(super) fn prompt_reply_sync(&mut self) -> bool {
        if self.prompt.reply.active && !self.explorer.prompt_window_open() {
            self.prompt.reply.active = false;
        }
        let preview = if self.prompt.reply.active { self.prompt_reply_preview() } else { None };
        self.explorer.set_prompt_reply(preview)
    }

    /// Anteprima dell'ultima risposta per il pane di destinazione: niente se l'agente non ha un
    /// lettore del transcript, se il pane non è più un agente o se i fatti mancano.
    fn prompt_reply_preview(&self) -> Option<ReplyPreview> {
        let dest = self.prompt.destination?;
        let pane = self.panes.get(&dest)?;
        if !self.is_agent_pane(dest) || pane.back_to_shell() {
            return None;
        }
        let agent = usage::detect(pane.app(), &pane.vt.title).map(session_facts::reply_agent);
        let facts = session_facts::reply_facts(u64::from(dest.0));
        reply::preview(agent, facts.as_ref())
    }

    /// Azione chiesta dall'anteprima: copia il testo o lo porta nel «Prima» come nuovo prompt.
    pub(super) fn prompt_reply_action(&mut self, action: ReplyAction) {
        let Some(preview) = self.prompt_reply_preview() else { return };
        if !action.enabled(&preview) {
            return;
        }
        match action {
            ReplyAction::Copy => {
                let Some(text) = preview.copy_text() else { return };
                clipboard_set(text);
                self.status_msg = tr("risposta copiata").to_string();
                self.invalidate();
            }
            ReplyAction::UseAsNewDraft => {
                let Some(text) = preview.use_as_new_draft() else { return };
                let Some(snap) = self.explorer.prompt_snapshot() else { return };
                if self.explorer.set_prompt_text(snap.console, &text, false) {
                    self.prompt_analyze_now();
                    self.prompt_sync_view();
                    self.invalidate();
                    self.dock_invalidate();
                }
            }
        }
    }

}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::boundary::system::usage::Agent;
    use crate::entity::prompt::reply::{ReplyFacts, ReplyState as PreviewState};

    #[test]
    fn supported_agent_with_facts_has_preview_others_do_not() {
        let facts = ReplyFacts { text: "Fatto.".into(), state: PreviewState::Ready };
        let preview = reply::preview(Some(session_facts::reply_agent(Agent::Claude)), Some(&facts)).unwrap();
        assert!(preview.is_ready());
        assert_eq!(preview.copy_text(), Some("Fatto."));
        assert_eq!(preview.use_as_new_draft().as_deref(), Some("Fatto."));
        assert!(reply::preview(Some(session_facts::reply_agent(Agent::Codex)), Some(&facts)).is_none());
        assert!(reply::preview(Some(session_facts::reply_agent(Agent::Claude)), None).is_none());
    }
}
