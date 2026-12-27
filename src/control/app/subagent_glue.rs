//! Subagent di Claude Code nella colonna AGENTI (lettura in `src/boundary/system/subagents.rs`,
//! dati in `src/entity/subagent.rs`): quali pane osservare, ultimo elenco per pane, righe
//! piegabili sotto l'agente e pannello di dettaglio (`src/boundary/ui/subagent_panel.rs`).

use super::App;
use crate::boundary::system::{subagents, usage};
use crate::boundary::ui::subagent_panel::{self, Click};
use crate::control::workspace::{AgentShape, SubRow};
use crate::entity::chat::delegation::DelegateCard;
use crate::entity::chat::EntryKind;
use crate::entity::layout::PaneId;
use crate::entity::subagent::{SubStatus, Subagent, delegate_sub_status};
use std::collections::HashMap;
use std::path::PathBuf;

/// Stato dei subagent nell'app (un solo campo in `App`).
#[derive(Default)]
pub(super) struct SubState {
    /// Ultimo elenco letto per pane (solo pane con almeno un subagent).
    lists: HashMap<PaneId, Vec<Subagent>>,
    /// Pane con Claude Code passati a `subagents::watch`.
    watched: Vec<PaneId>,
    /// Scelta ▸/▾ dell'utente per pane; senza scelta le righe sono aperte finché uno lavora.
    fold: HashMap<PaneId, bool>,
    pub(super) panel: subagent_panel::Panel,
}

fn key(id: PaneId) -> u64 {
    u64::from(id.0)
}

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

impl App {
    /// Allinea i pane osservati ai pane in cui gira Claude Code (pid della radice e cartella
    /// corrente, come la barra consumo): nuovi → `watch`, chiusi o non più Claude → `unwatch`.
    pub(super) fn sync_subagents(&mut self) {
        let mut now: Vec<PaneId> = Vec::new();
        for (id, p) in &self.panes {
            if !matches!(usage::detect(p.app(), p.title()), Some(usage::Agent::Claude)) {
                continue;
            }
            let Some(pid) = p.pid() else { continue };
            subagents::watch(key(*id), pid, PathBuf::from(&p.cwd));
            now.push(*id);
        }
        let gone: Vec<PaneId> = self.subs.watched.iter().filter(|id| !now.contains(id)).copied().collect();
        for id in gone {
            subagents::unwatch(key(id));
            self.subs.lists.remove(&id);
            self.subs.fold.remove(&id);
        }
        self.subs.watched = now;
        self.close_stale_sub_panel();
    }

    /// Nuovi elenchi dal thread dei subagent (`Wake::Usage`).
    pub(super) fn refresh_subagents(&mut self) {
        for id in &self.subs.watched {
            let list = subagents::snapshot(key(*id));
            if list.is_empty() {
                self.subs.lists.remove(id);
            } else {
                self.subs.lists.insert(*id, list);
            }
        }
        self.close_stale_sub_panel();
    }

    /// Il subagent del pannello è uscito dall'elenco (pane chiuso, finito da tempo): si chiude.
    fn close_stale_sub_panel(&mut self) {
        if self.subs.panel.is_open() && self.panel_sub().is_none() {
            self.subs.panel.close();
        }
    }

    fn sub_list(&self, id: PaneId) -> &[Subagent] {
        self.subs.lists.get(&id).map_or(&[], Vec::as_slice)
    }

    /// Ultima delega della conversazione scritta in questo pane, se ce n'è una.
    fn latest_delegate(&self, id: PaneId) -> Option<DelegateCard> {
        let chat = self.panes.get(&id)?.chat()?;
        chat.conversation.entries().iter().rev().find_map(|e| match &e.kind {
            EntryKind::Delegate(card) => Some(card.clone()),
            _ => None,
        })
    }

    /// Riga in colonna Agenti per un delegato: nome dell'agente, motore e stato (#262).
    fn delegate_row(card: &DelegateCard) -> SubRow {
        SubRow {
            status: delegate_sub_status(card.status),
            title: card.agent.clone(),
            activity: card.engine.name().to_string(),
            delegate: Some(card.id.clone()),
        }
    }

    /// Righe sotto l'agente `id`: i subagent di Claude Code e la delega della conversazione.
    fn agent_sub_rows(&self, id: PaneId) -> Vec<SubRow> {
        let mut rows: Vec<SubRow> = self.sub_list(id).iter().map(SubRow::from_subagent).collect();
        if let Some(card) = self.latest_delegate(id) {
            rows.push(Self::delegate_row(&card));
        }
        rows
    }

    /// Righe dei subagent (e del delegato) dell'agente `id` aperte (▾)?
    fn subs_open(&self, id: PaneId) -> bool {
        let rows = self.agent_sub_rows(id);
        // Il delegato resta visibile sotto chi ha delegato, anche finito, finché l'utente non piega.
        if let Some(choice) = self.subs.fold.get(&id) {
            return *choice;
        }
        rows.iter().any(|r| matches!(r.status, SubStatus::Running | SubStatus::Waiting) || r.delegate.is_some())
    }

    /// Righe e stato ▸/▾ per [`workspace::AgentRow`].
    pub(super) fn sub_rows(&self, id: PaneId) -> (Vec<SubRow>, bool) {
        (self.agent_sub_rows(id), self.subs_open(id))
    }

    /// Geometria degli agenti (per il hit test della colonna), nell'ordine di `entries`.
    pub(super) fn agent_shapes(&self, entries: &[(usize, PaneId)]) -> Vec<AgentShape> {
        entries
            .iter()
            .map(|(_, id)| AgentShape { subs: self.agent_sub_rows(*id).len(), open: self.subs_open(*id) })
            .collect()
    }

    /// ▸/▾ sulla riga dell'agente.
    pub(super) fn toggle_subs(&mut self, id: PaneId) {
        let open = self.subs_open(id);
        self.subs.fold.insert(id, !open);
    }

    /// Click sulla riga `j` dell'agente `id`: per un subagent il pannello di dettaglio, per un
    /// delegato la sua scheda nella chat (#262).
    pub(super) fn open_sub_panel(&mut self, id: PaneId, j: usize) {
        if let Some(del) = self.agent_sub_rows(id).get(j).and_then(|r| r.delegate.clone()) {
            self.open_delegate_card(id, &del);
            return;
        }
        if let Some(s) = self.sub_list(id).get(j) {
            let tu = s.tool_use_id.clone();
            self.subs.panel.open(key(id), tu);
        }
    }

    /// Subagent mostrato nel pannello.
    fn panel_sub(&self) -> Option<&Subagent> {
        let (pane, tu) = self.subs.panel.target()?;
        self.subs.lists.iter().find(|(id, _)| key(**id) == pane)?.1.iter().find(|s| s.tool_use_id == tu)
    }

    pub(super) fn sub_panel_view(&self, client_w: f32, client_h: f32) -> Option<subagent_panel::View> {
        self.panel_sub().map(|s| subagent_panel::view(s, now_ms(), client_w, client_h))
    }

    pub(super) fn sub_panel_click(&mut self, x: f32, y: f32) {
        let (w, h) = self.client_dip();
        match self.subs.panel.click(w, h, x, y) {
            Click::Close => self.subs.panel.close(),
            Click::OpenTranscript => self.open_sub_transcript(),
            Click::None => {}
        }
    }

    /// Tasti con il pannello aperto: Esc chiude, Invio apre il transcript.
    pub(super) fn sub_panel_key(&mut self, vk: u16) {
        match vk {
            0x1B => self.subs.panel.close(),
            0x0D => self.open_sub_transcript(),
            _ => {}
        }
    }

    /// Apre il `.jsonl` del subagent nell'editor dell'explorer (mostrandolo se nascosto).
    fn open_sub_transcript(&mut self) {
        let Some(path) = self.panel_sub().and_then(|s| s.transcript.clone()) else { return };
        self.subs.panel.close();
        if !self.explorer.visible {
            self.toggle_explorer();
        }
        self.explorer.open_file(&path);
        self.relayout();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::chat::delegation::DelegateStatus;

    #[test]
    fn il_delegato_e_una_riga_sotto_chi_ha_delegato() {
        let mut card = DelegateCard::new("d1", "documentatore", crate::entity::chat::Engine::Copilot, "Commenta", 1_000);
        card.status = DelegateStatus::Running;
        let row = App::delegate_row(&card);
        assert_eq!((row.status, row.title.as_str(), row.activity.as_str()), (SubStatus::Running, "documentatore", "GitHub Copilot"));
        assert_eq!(row.delegate.as_deref(), Some("d1"));
        card.status = DelegateStatus::WaitingPermission;
        let row = App::delegate_row(&card);
        assert_eq!(row.status, SubStatus::Waiting, "il permesso chiede attenzione");
        card.status = DelegateStatus::Finished;
        let row = App::delegate_row(&card);
        assert_eq!(row.status, SubStatus::Done);
    }
}
