//! Subagent di Claude Code nella colonna AGENTI (lettura in `src/boundary/system/subagents.rs`,
//! dati in `src/entity/subagent.rs`): quali pane osservare, ultimo elenco per pane, righe
//! piegabili sotto l'agente e pannello di dettaglio (`src/boundary/ui/subagent_panel.rs`). Sotto le
//! conversazioni le righe vengono invece dall'elenco degli agenti richiamati (`entity::chat::agents`).

use super::App;
use super::chat_glue::ChatLink;
use crate::boundary::system::{subagents, usage};
use crate::boundary::ui::subagent_panel::{self, Click};
use crate::control::workspace::{self, AgentShape, SubRow};
use crate::entity::chat::agents::AgentId;
use crate::entity::layout::PaneId;
use crate::entity::subagent::{SubStatus, Subagent};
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

    /// Subagent ancora attivi (al lavoro o in attesa di un permesso), nell'ordine dell'elenco:
    /// sono gli unici con una riga in colonna Agenti, e il loro indice è quello del click.
    fn active_subagents(&self, id: PaneId) -> Vec<&Subagent> {
        active_subagents(self.sub_list(id))
    }

    /// Righe sotto l'agente `id`: per una conversazione le deleghe e i subagenti attivi che ha
    /// richiamato (#291), per un terminale i subagent attivi di Claude Code. I pane dei delegati e
    /// dei subagenti non ne hanno.
    fn agent_sub_rows(&self, id: PaneId) -> Vec<SubRow> {
        match self.panes.get(&id).and_then(|p| p.chat()) {
            Some(chat) if chat.link == ChatLink::Normal => SubRow::from_conversation(&chat.conversation),
            Some(_) => Vec::new(),
            None => self.active_subagents(id).into_iter().map(SubRow::from_subagent).collect(),
        }
    }

    /// Righe aperte (▾)? Senza una scelta dell'utente lo sono finché un agente lavora o aspetta.
    fn subs_open(&self, id: PaneId, rows: &[SubRow]) -> bool {
        workspace::subs_open(self.subs.fold.get(&id).copied(), rows.iter().map(|r| r.status))
    }

    /// Righe e stato ▸/▾ per [`workspace::AgentRow`].
    pub(super) fn sub_rows(&self, id: PaneId) -> (Vec<SubRow>, bool) {
        let rows = self.agent_sub_rows(id);
        let open = self.subs_open(id, &rows);
        (rows, open)
    }

    /// Geometria degli agenti (per il hit test della colonna), nell'ordine di `entries`.
    pub(super) fn agent_shapes(&self, entries: &[(usize, PaneId)]) -> Vec<AgentShape> {
        entries
            .iter()
            .map(|(_, id)| {
                let (rows, open) = self.sub_rows(*id);
                AgentShape { subs: rows.len(), open }
            })
            .collect()
    }

    /// ▸/▾ sulla riga dell'agente.
    pub(super) fn toggle_subs(&mut self, id: PaneId) {
        let (_, open) = self.sub_rows(id);
        self.subs.fold.insert(id, !open);
    }

    /// Click sulla riga `j` dell'agente `id`: per un agente di una conversazione la sua scheda
    /// nella chat (#291), per un subagent di un terminale il pannello di dettaglio.
    pub(super) fn open_sub_panel(&mut self, id: PaneId, j: usize) {
        match self.agent_sub_rows(id).get(j).and_then(|r| r.agent.clone()) {
            Some(AgentId::Delegate(run)) => self.open_delegate_card(id, &run),
            Some(agent @ AgentId::Step(_)) => {
                let found = self.chat_mut(id).is_some_and(|chat| chat.view.log.reveal_agent(&chat.conversation, &agent));
                if found {
                    self.reveal(id);
                    self.invalidate();
                }
            }
            None => {
                let tu = self.active_subagents(id).get(j).map(|s| s.tool_use_id.clone());
                if let Some(tu) = tu {
                    self.subs.panel.open(key(id), tu);
                }
            }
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

/// I subagent con una riga in colonna Agenti: solo chi lavora o aspetta un permesso. La lista
/// completa resta in `SubState::lists` per il pannello di dettaglio già aperto.
fn active_subagents(list: &[Subagent]) -> Vec<&Subagent> {
    list.iter().filter(|s| matches!(s.status, SubStatus::Running | SubStatus::Waiting)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sub(id: &str, status: SubStatus) -> Subagent {
        Subagent {
            tool_use_id: id.into(),
            agent_id: None,
            kind: "Explore".into(),
            description: id.into(),
            prompt_head: String::new(),
            status,
            last_tool: String::new(),
            tools: 0,
            started: None,
            ended: None,
            file_id: None,
            transcript: None,
        }
    }

    #[test]
    fn righe_e_click_vedono_la_stessa_lista_attiva() {
        let list = vec![
            sub("primo", SubStatus::Done),
            sub("attesa", SubStatus::Waiting),
            sub("lavoro", SubStatus::Running),
            sub("fallito", SubStatus::Failed),
            sub("fermo", SubStatus::Stopped),
        ];
        let ids: Vec<&str> = active_subagents(&list).iter().map(|s| s.tool_use_id.as_str()).collect();
        assert_eq!(ids, ["attesa", "lavoro"]);
        let rows: Vec<SubRow> = active_subagents(&list).into_iter().map(SubRow::from_subagent).collect();
        assert_eq!(rows.len(), 2);
        // L'indice j delle righe cade sullo stesso subagent che apre il pannello al click.
        for (j, expected) in ["attesa", "lavoro"].into_iter().enumerate() {
            assert_eq!(rows[j].title, expected);
            let clicked = active_subagents(&list).get(j).map(|s| s.tool_use_id.clone());
            assert_eq!(clicked.as_deref(), Some(expected));
        }
        assert!(active_subagents(&list).get(2).is_none());
        assert!(active_subagents(&[sub("finito", SubStatus::Done)]).is_empty());
    }
}
