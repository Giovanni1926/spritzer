//! Fatti della sessione di destinazione (lettura in `src/boundary/system/session_facts`):
//! quali pane osservare. Per la finestra del prompt `session_facts::snapshot` dà i fatti di un pane.

use super::App;
use crate::boundary::system::{session_facts, usage};
use crate::entity::layout::PaneId;

#[derive(Default)]
pub(super) struct FactsState {
    /// Pane con un agente passati a `session_facts::watch`.
    watched: Vec<PaneId>,
}

impl App {
    /// Allinea i pane osservati a quelli in cui gira un agente (Claude Code, Codex, opencode,
    /// GitHub Copilot CLI): chiusi o senza agente → `unwatch`.
    pub(super) fn sync_session_facts(&mut self) {
        let mut now: Vec<PaneId> = Vec::new();
        for (id, p) in &self.panes {
            // Una conversazione riceve questi dati dal suo motore, non dal transcript.
            if p.term().is_none() {
                continue;
            }
            let pid = p.pid();
            // Di Antigravity non si leggono ancora i transcript.
            let found = usage::detect_pane_agent(p.app(), p.title(), pid).filter(|(a, _)| *a != usage::Agent::Antigravity);
            let Some((agent, processes)) = found else { continue };
            let pane_session = crate::boundary::cli::statusline::pane_session_file(&self.win.id().to_string(), &id.0.to_string());
            session_facts::watch(u64::from(id.0), usage::Target { agent, cwd: p.cwd.clone(), pane_session, pid, processes });
            now.push(*id);
        }
        let gone: Vec<PaneId> = self.facts.watched.iter().filter(|id| !now.contains(id)).copied().collect();
        for id in gone {
            session_facts::unwatch(u64::from(id.0));
        }
        self.facts.watched = now;
    }
}
