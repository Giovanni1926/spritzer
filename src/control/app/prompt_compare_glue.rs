//! Finestra del prompt: confronto del «Dopo» fra destinazioni (#194). Il modello puro sta in
//! `entity::prompt::compare`, il pannello in `boundary/ui/explorer/prompt_compare.rs`.
//!
//! Per ogni destinazione disponibile si punta temporaneamente la finestra su quel pane e si
//! ricalcola l'analisi con lo stesso «Prima», le stesse regole e il contesto, la cache e il costo
//! propri della destinazione; alla fine si riallinea l'analisi alla destinazione di prima. Le
//! destinazioni già non disponibili (agente uscito, dialogo aperto, incolla multiriga non attivo)
//! passano al confronto con il loro motivo e non vengono emesse.

use super::App;
use crate::boundary::ui::explorer::{CompareAction, CompareColumn, CompareShown};
use crate::entity::i18n::{lang, tr};
use crate::entity::layout::PaneId;
use crate::entity::prompt::compare::{
    Availability, Comparison, Destination, Emitted, UnavailableReason, compare,
};
use crate::entity::prompt::destination::agent_label;
use crate::entity::prompt::send::Target;
use crate::boundary::system::usage;

/// Voce «Confronta destinazioni» del menu delle destinazioni, oltre gli indici dei pane.
pub(super) const COMPARE_MENU_ID: u32 = 10_001;

/// Confronto aperto e costi stimati per destinazione.
#[derive(Default)]
pub(super) struct CompareState {
    pub(super) open: Option<Comparison>,
    /// Costo mostrato per destinazione (`(id, testo)`), allineato all'ordine del confronto.
    costs: Vec<(String, Option<String>)>,
    /// Radice del workspace a cui appartiene il confronto: cambiando workspace si chiude.
    root: String,
    /// Vero mentre si stanno ricalcolando le destinazioni, per non riaprire il ciclo da
    /// `prompt_analyze_data`.
    rebuilding: bool,
}

/// Disponibilità di una destinazione dai controlli dell'invio.
fn availability(agent_pane: bool, target: Option<&Target>) -> Availability {
    let Some(t) = target else {
        return Availability::Unavailable(if agent_pane {
            UnavailableReason::AgentExited
        } else {
            UnavailableReason::NotAgentPane
        });
    };
    if !t.agent {
        return Availability::Unavailable(if agent_pane {
            UnavailableReason::AgentExited
        } else {
            UnavailableReason::NotAgentPane
        });
    }
    if !t.bracketed_paste {
        return Availability::Unavailable(UnavailableReason::NoMultilinePaste);
    }
    if t.dialog {
        return Availability::Unavailable(UnavailableReason::DialogOpen);
    }
    Availability::Available
}

fn pane_id_of(dest: &Destination) -> Option<PaneId> {
    dest.id.parse::<u32>().ok().map(PaneId)
}

/// Colonne del pannello dal confronto aperto e dai costi stimati per destinazione.
fn columns_for(cmp: &Comparison, costs: &[(String, Option<String>)]) -> Vec<CompareColumn> {
    cmp.destinations()
        .iter()
        .map(|d| {
            let lines: Vec<String> = d
                .outcome
                .text()
                .map(|t| t.lines().map(str::to_string).collect())
                .unwrap_or_default();
            let changed = (0..lines.len()).map(|i| d.is_line_changed(i)).collect();
            CompareColumn {
                id: d.id().to_string(),
                label: d.destination.label.clone(),
                tokens: d.outcome.tokens(),
                cost: costs
                    .iter()
                    .find(|(id, _)| id == d.id())
                    .and_then(|(_, cost)| cost.clone()),
                lines,
                changed,
                selected: cmp.selected_id() == Some(d.id()),
                available: d.is_available(),
                reason: d.outcome.unavailable_reason().map(|r| r.describe(lang())),
            }
        })
        .collect()
}

fn shown_for(cmp: &Comparison, costs: &[(String, Option<String>)]) -> CompareShown {
    CompareShown {
        columns: columns_for(cmp, costs),
        differences: cmp.has_differences(),
    }
}

impl App {
    /// Pane agente della tab corrente, anche se ora non è disponibile (uscito, dialogo, ...).
    fn prompt_compare_destinations(&self) -> Vec<Destination> {
        let Some(tab) = self.tabs.get(self.active) else { return Vec::new() };
        tab.all_panes()
            .into_iter()
            .filter_map(|id| {
                let p = self.panes.get(&id)?;
                if !self.is_agent_pane(id) {
                    return None;
                }
                let target = self.prompt_target(id);
                let app = match usage::detect(p.app(), &p.vt.title) {
                    Some(usage::Agent::Claude) => Some("claude"),
                    Some(usage::Agent::Codex) => Some("codex"),
                    Some(usage::Agent::OpenCode) => Some("opencode"),
                    Some(usage::Agent::Copilot) => Some("copilot"),
                    None => p.app(),
                };
                Some(Destination {
                    id: id.0.to_string(),
                    label: self.pane_name(id),
                    agent: agent_label(app),
                    availability: availability(true, target.as_ref()),
                })
            })
            .collect()
    }

    /// Vero se nella tab c'è almeno un pane agente da confrontare.
    pub(super) fn prompt_compare_available(&self) -> bool {
        self.tabs.get(self.active).is_some_and(|t| t.all_panes().into_iter().any(|id| self.is_agent_pane(id)))
    }

    /// «Confronta destinazioni» dal menu della destinazione.
    pub(super) fn prompt_compare_open(&mut self) {
        if self.explorer.prompt_snapshot().is_none() {
            return;
        }
        let destinations = self.prompt_compare_destinations();
        if destinations.is_empty() {
            self.status_msg = tr("Nessun agente in questa tab").to_string();
            self.invalidate();
            self.dock_invalidate();
            return;
        }
        self.prompt_multi_cancel();
        self.explorer.close_prompt_library();
        let current = self.prompt.destination.map(|p| p.0.to_string());
        self.prompt_compare_build(destinations, current);
        self.prompt_sync_view_inner(true);
        self.invalidate();
        self.dock_invalidate();
    }

    /// Ricalcola il confronto aperto quando il testo o le destinazioni cambiano.
    pub(super) fn prompt_compare_refresh(&mut self) {
        if self.prompt.compare.rebuilding || self.prompt.compare.open.is_none() {
            return;
        }
        let current = self
            .prompt
            .compare
            .open
            .as_ref()
            .and_then(|c| c.selected_id().map(str::to_string))
            .or_else(|| self.prompt.destination.map(|p| p.0.to_string()));
        let destinations = self.prompt_compare_destinations();
        self.prompt_compare_build(destinations, current);
        self.prompt_sync_view_inner(true);
        self.invalidate();
        self.dock_invalidate();
    }

    fn prompt_compare_build(&mut self, destinations: Vec<Destination>, current: Option<String>) {
        if self.prompt.compare.rebuilding {
            return;
        }
        let Some(snap) = self.explorer.prompt_snapshot() else { return };
        let prima = snap.text;
        let previous = self.prompt.destination;
        let root = self.tabs.get(self.active).map(|t| t.cwd.clone()).unwrap_or_default();
        self.prompt.compare.rebuilding = true;
        // Le analisi per destinazione servono solo al «Dopo»: non toccano le note trattenute.
        let hold = self.prompt.hold.clone();
        let mut costs = Vec::new();
        let cmp = compare(&prima, &destinations, current.as_deref(), |_prima, dest| {
            let Some(pane) = pane_id_of(dest) else {
                return Err(UnavailableReason::Other(tr("destinazione non valida").to_string()));
            };
            self.prompt.destination = Some(pane);
            self.prompt_analyze_data();
            let Some(snap) = self.explorer.prompt_snapshot() else {
                return Err(UnavailableReason::Other(
                    tr("testo non disponibile").to_string(),
                ));
            };
            let tokens = self.prompt.tokens_after;
            let cost = self.prompt.cost_label.clone();
            costs.push((dest.id.clone(), cost));
            Ok(Emitted::with_tokens(snap.after, tokens))
        });
        self.prompt.destination = previous;
        self.prompt.hold = hold;
        // Il confronto si rifà anche per dati arrivati: la vista torna senza rilasciare le note.
        self.prompt_analyze_data();
        self.prompt.compare.rebuilding = false;
        self.prompt.compare.costs = costs;
        self.prompt.compare.root = root;
        self.prompt.compare.open = Some(cmp);
    }

    /// Azione chiesta dal pannello del confronto.
    pub(super) fn prompt_compare_action(&mut self, action: CompareAction) {
        match action {
            CompareAction::Select(id) => {
                let selected = self.prompt.compare.open.as_mut().is_some_and(|c| c.select(&id));
                if selected {
                    if let Some(pane) = id.parse::<u32>().ok().map(PaneId) {
                        self.prompt_apply_destination(pane);
                    }
                    self.prompt_sync_view_inner(true);
                    self.invalidate();
                    self.dock_invalidate();
                }
            }
            CompareAction::Close => self.prompt_compare_close(),
        }
    }

    /// «Chiudi»: torna alla vista singola con la destinazione scelta nel confronto.
    pub(super) fn prompt_compare_close(&mut self) {
        let Some(cmp) = self.prompt.compare.open.take() else { return };
        let choice = cmp.close();
        self.prompt.compare.costs.clear();
        self.explorer.set_prompt_compare(None);
        if let Some(pane) = choice.as_deref().and_then(|id| id.parse::<u32>().ok()).map(PaneId) {
            self.prompt_apply_destination(pane);
        }
        self.prompt_sync_view_inner(true);
        self.invalidate();
        self.dock_invalidate();
    }

    /// Toglie il confronto senza cambiare la destinazione (altra vista o finestra chiusa).
    pub(super) fn prompt_compare_cancel(&mut self) {
        let had = self.prompt.compare.open.take().is_some();
        self.prompt.compare.costs.clear();
        if had {
            self.explorer.set_prompt_compare(None);
        }
    }

    /// Allinea il pannello del confronto alla vista; true se è cambiato.
    pub(super) fn prompt_compare_sync(&mut self) -> bool {
        let root = self.tabs.get(self.active).map(|t| t.cwd.clone()).unwrap_or_default();
        if self.prompt.compare.open.is_some() && self.prompt.compare.root != root {
            self.prompt.compare.open = None;
            self.prompt.compare.costs.clear();
        }
        let shown = self
            .prompt
            .compare
            .open
            .as_ref()
            .map(|cmp| shown_for(cmp, &self.prompt.compare.costs));
        self.explorer.set_prompt_compare(shown)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::prompt::compare::Availability;

    fn target(agent: bool, paste: bool, dialog: bool) -> Target {
        Target { agent, bracketed_paste: paste, dialog, working: false }
    }

    #[test]
    fn availability_maps_send_refusals_to_reasons() {
        assert_eq!(availability(true, Some(&target(true, true, false))), Availability::Available);
        assert_eq!(
            availability(true, Some(&target(true, true, true))),
            Availability::Unavailable(UnavailableReason::DialogOpen)
        );
        assert_eq!(
            availability(true, Some(&target(true, false, false))),
            Availability::Unavailable(UnavailableReason::NoMultilinePaste)
        );
        assert_eq!(
            availability(true, Some(&target(false, true, false))),
            Availability::Unavailable(UnavailableReason::AgentExited)
        );
        assert_eq!(
            availability(true, None),
            Availability::Unavailable(UnavailableReason::AgentExited)
        );
        assert_eq!(
            availability(false, Some(&target(false, true, false))),
            Availability::Unavailable(UnavailableReason::NotAgentPane)
        );
    }

    #[test]
    fn columns_keep_differences_selection_and_unavailable_reason() {
        let destinations = vec![
            Destination::available("1", "claude · spritzer", "claude"),
            Destination::available("2", "codex · spritzer", "codex"),
            Destination::unavailable("3", "opencode · spritzer", "opencode", UnavailableReason::AgentExited),
        ];
        let cmp = compare("prima", &destinations, Some("2"), |_, d| {
            let text = if d.id == "1" {
                "uno\ndue"
            } else {
                "uno\nDUE"
            };
            Ok(Emitted::with_tokens(text, 40))
        });
        let costs = vec![(("1".to_string(), Some("circa 1 $".into()))), ("2".to_string(), None)];
        let shown = shown_for(&cmp, &costs);
        assert!(shown.differences);
        assert_eq!(shown.columns.len(), 3);
        assert_eq!(shown.columns[0].id, "1");
        assert_eq!(shown.columns[0].changed, vec![false, true]);
        assert_eq!(shown.columns[0].lines, vec!["uno", "due"]);
        assert_eq!(shown.columns[0].tokens, Some(40));
        assert_eq!(shown.columns[0].cost.as_deref(), Some("circa 1 $"));
        assert!(shown.columns[1].selected);
        assert!(!shown.columns[0].selected);
        assert_eq!(shown.columns[1].changed, vec![false, true]);
        assert!(!shown.columns[2].available);
        assert!(shown.columns[2].lines.is_empty());
        assert_eq!(shown.columns[2].reason.as_deref(), Some("agente uscito"));
    }
}
