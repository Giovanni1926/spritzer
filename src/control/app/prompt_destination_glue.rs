//! Finestra del prompt: barra della destinazione e scelta ricordata (#184). Il modello è in
//! `entity::prompt::destination`, il disegno in `boundary/ui/explorer/prompt_destination.rs`.
//!
//! I campi vengono dai dati già in memoria (stato del pane e thread di
//! `boundary::system::session_facts`): qui non si legge nessun file.
//!
//! La scelta fatta a mano vale per le finestre aperte dopo, nello stesso workspace. Si ricorda
//! solo in memoria (dopo un riavvio i pane hanno processi nuovi) e insieme all'agente: se in
//! quel pane l'agente non c'è più o è un altro, non si indovina e la barra chiede di scegliere.

use super::{App, GAP};
use crate::boundary::system::{session_facts, usage};
use crate::boundary::ui::aim::Target;
use crate::boundary::ui::explorer::{BarShown, TargetLook};
use crate::boundary::ui::header;
use crate::boundary::ui::icons::Icon;
use crate::entity::i18n::tr;
use crate::entity::layout::{PaneId, Rect};
use crate::entity::term::pane::Span;
use crate::entity::prompt::aim::{self, MAP_H, MAP_W, PaneMap};
use crate::entity::prompt::destination::{self, Destination, DestinationBar, EMPTY, Field, Notice};

/// Scelta fatta a mano: pane, workspace e agente che c'era.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Remembered {
    pane: PaneId,
    /// Chiave del workspace (`Tab::key`): due workspace possono stare nella stessa cartella.
    workspace: String,
    agent: String,
}

#[derive(Default)]
pub(super) struct DestinationState {
    remembered: Option<Remembered>,
}

/// Cosa resta della scelta ricordata davanti ai pane di adesso.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Recall {
    /// Niente di ricordato per questo workspace.
    Nothing,
    Found(PaneId),
    /// Il pane ricordato non si riconosce più.
    Lost,
}

fn recall(remembered: Option<&Remembered>, workspace: &str, destinations: &[Destination]) -> Recall {
    let Some(r) = remembered.filter(|r| r.workspace == workspace) else { return Recall::Nothing };
    if destinations.iter().any(|d| d.pane == r.pane && d.agent == r.agent) { Recall::Found(r.pane) } else { Recall::Lost }
}

/// Destinazione di una finestra che si apre: la ricordata, altrimenti `preferred` (I-05.8);
/// nessuna se la ricordata non si riconosce.
fn opening_choice(destinations: Vec<Destination>, recall: Recall, preferred: Option<PaneId>) -> Option<PaneId> {
    let remembered = match recall {
        Recall::Lost => return None,
        Recall::Found(pane) => Some(pane),
        Recall::Nothing => None,
    };
    // Il modello ripiega sul primo agente: da «Strumenti» non si sceglie a caso.
    DestinationBar::open(destinations, remembered, preferred)
        .selected_id()
        .filter(|id| Some(*id) == remembered || Some(*id) == preferred)
}

/// I campi noti della destinazione, con lo stato tradotto; lo stato a riposo e i dati mancanti
/// si omettono.
fn known_fields(d: &Destination) -> Vec<(Field, String)> {
    let value = |f: Field| match (f, d.state_label()) {
        (Field::State, Some(label)) => tr(label).to_string(),
        _ => d.field(f),
    };
    Field::ALL.iter().map(|f| (*f, value(*f))).filter(|(_, v)| v != EMPTY).collect()
}

impl App {
    /// Il pane agente `id` con quello che se ne sa adesso.
    fn prompt_destination_of(&self, id: PaneId) -> Option<Destination> {
        if let Some(d) = self.prompt_chat_destination(id) {
            return Some(d);
        }
        if !self.is_agent_pane(id) {
            return None;
        }
        let p = self.panes.get(&id)?;
        let app = match usage::detect(p.app(), p.title()) {
            Some(usage::Agent::Claude) => Some("claude"),
            Some(usage::Agent::Codex) => Some("codex"),
            Some(usage::Agent::OpenCode) => Some("opencode"),
            Some(usage::Agent::Copilot) => Some("copilot"),
            Some(usage::Agent::Antigravity) => Some("antigravity"),
            None => p.app(),
        };
        let key = u64::from(id.0);
        let identity = session_facts::identity(key);
        Some(Destination {
            pane: id,
            agent: destination::agent_label(app),
            state: p.state.clone(),
            model: identity.model,
            session: identity.session,
            cwd: p.cwd.clone(),
            context_tokens: session_facts::context_tokens(key),
        })
    }

    /// Il pane `id` ha un agente aperto: quelli tornati alla shell non sono più una destinazione,
    /// anche se il loro ultimo stato è rimasto.
    fn prompt_agent_open(&self, id: PaneId) -> bool {
        self.is_prompt_target(id) && self.panes.get(&id).is_some_and(|p| !p.back_to_shell())
    }

    /// Pane con un agente aperto nel workspace attivo, in ordine di layout.
    pub(super) fn prompt_destinations(&self) -> Vec<Destination> {
        let Some(tab) = self.tabs.get(self.active) else { return Vec::new() };
        tab.all_panes().into_iter().filter(|id| self.prompt_agent_open(*id)).filter_map(|id| self.prompt_destination_of(id)).collect()
    }

    /// C'è almeno una destinazione da scegliere nel workspace attivo.
    fn prompt_has_agents(&self) -> bool {
        self.tabs.get(self.active).is_some_and(|t| t.all_panes().into_iter().any(|id| self.prompt_agent_open(id)))
    }

    /// Chiave del workspace attivo, per le scelte che valgono solo lì.
    pub(super) fn prompt_workspace(&self) -> String {
        self.tabs.get(self.active).map(|t| t.key.clone()).unwrap_or_default()
    }

    /// Destinazione dell'apertura da «Strumenti» o da un file.
    pub(super) fn prompt_opening_destination(&mut self) -> Option<PaneId> {
        let destinations = self.prompt_destinations();
        let found = recall(self.prompt.bar.remembered.as_ref(), &self.prompt_workspace(), &destinations);
        if found == Recall::Lost {
            // L'avviso si dà una volta: la prossima finestra torna alla scelta normale.
            self.prompt.bar.remembered = None;
        }
        opening_choice(destinations, found, self.tools_prompt_destination())
    }

    /// Scelta a mano dal menu delle destinazioni.
    pub(super) fn prompt_destination_remember(&mut self, pane: PaneId) {
        let Some(d) = self.prompt_destination_of(pane) else { return };
        self.prompt.bar.remembered = Some(Remembered { pane, workspace: self.prompt_workspace(), agent: d.agent });
    }

    /// Logo, stato e piantina della destinazione per il selettore accanto a «Invia». La piantina
    /// serve quando la freccia può non arrivare: finestra del prompt staccata (la principale può essere
    /// coperta o ridotta a icona) o un altro pane ingrandito.
    pub(super) fn prompt_target_look(&self) -> TargetLook {
        let Some(tab) = self.tabs.get(self.active) else { return TargetLook::default() };
        let has_agents = self.prompt_has_agents();
        let Some((id, p)) = self.prompt.destination.and_then(|id| Some((id, self.panes.get(&id)?))) else {
            return TargetLook { has_agents, ..TargetLook::default() };
        };
        let in_sight = self.explorer.prompt_shown() && self.shown().rects(self.pane_area(), GAP).iter().any(|(i, _)| *i == id);
        let map = (!in_sight).then(|| {
            let mut whole = tab.layout.clone();
            whole.zoomed = false;
            pane_map(&whole.rects(Rect::new(0.0, 0.0, MAP_W, MAP_H), 2.0), id)
        });
        TargetLook {
            icon: self.prompt_agent(id).map(Icon::agent),
            state: p.state.clone(),
            map: map.flatten(),
            has_agents,
        }
    }

    /// Terminali a vista che riceveranno il prompt, con la riga dove arriverà.
    pub(super) fn prompt_aim_targets(&self) -> Vec<Target> {
        let chosen = if self.prompt.multi.selecting() { self.prompt.multi.selected() } else { self.prompt.destination.into_iter().collect() };
        if chosen.is_empty() {
            return Vec::new();
        }
        let ch = self.renderer.cell_h;
        let rects = self.shown().rects(self.pane_area(), GAP);
        rects
            .into_iter()
            .filter(|(id, _)| chosen.contains(id))
            .filter_map(|(id, pane)| {
                let p = self.panes.get(&id)?;
                // In una conversazione il testo arriva nel campo.
                if let Some(chat) = p.chat() {
                    let field = chat.view.parts().composer;
                    let row = Rect::new(field.x, field.y, field.w, ch.min(field.h));
                    return Some(Target { pane, row, queued: chat.turn_open() });
                }
                let vt = &p.term()?.vt;
                let rows: Vec<String> = vt.lines.iter().map(|l| row_text(l)).collect();
                let row = aim::prompt_row(rows.iter().map(String::as_str), vt.cursor.map(|c| c.y as usize));
                let b = header::body_rect(pane);
                let y = (b.y + 1.0 + row as f32 * ch).min(b.y + b.h - ch).max(b.y);
                let row = Rect::new(b.x + 2.0, y, (b.w - 4.0).max(0.0), ch);
                Some(Target { pane, row, queued: p.state.as_deref() == Some("working") })
            })
            .collect()
    }

    /// Allinea la barra della finestra; true se è cambiata.
    pub(super) fn prompt_destination_bar_sync(&mut self) -> bool {
        if self.explorer.prompt_snapshot().is_none() {
            return false;
        }
        let chosen = self.prompt.destination.and_then(|id| self.prompt_destination_of(id));
        // Il rapporto del limite, di solito letto con il consumo dei terminali, serve alla stima.
        if self.prompt.destination.is_some_and(|id| self.prompt_chat_destination(id).is_some()) {
            self.prompt_quota_load();
        }
        let shown = bar_shown_for(self.prompt.multi.chosen_count(), chosen.as_ref(), self.prompt_has_agents());
        self.explorer.set_prompt_bar(Some(shown))
    }
}

/// Testo di una riga del terminale, con uno spazio dove fra due tratti ci sono celle vuote.
fn row_text(spans: &[Span]) -> String {
    let mut out = String::new();
    let mut end = 0;
    for s in spans {
        if s.col > end {
            out.push(' ');
        }
        out.push_str(&s.text);
        end = s.col + s.cols;
    }
    out
}

/// Piantina dei pane con quello scelto; `None` con un pane solo o se il pane è in background.
fn pane_map(rects: &[(PaneId, Rect)], chosen: PaneId) -> Option<PaneMap> {
    let chosen = rects.iter().position(|(id, _)| *id == chosen)?;
    (rects.len() > 1).then(|| PaneMap { rects: rects.iter().map(|(_, r)| *r).collect(), chosen })
}

/// Contenuto della barra della destinazione dai dati del control.
fn bar_shown_for(multi_count: Option<usize>, chosen: Option<&Destination>, has_agents: bool) -> BarShown {
    if let Some(n) = multi_count {
        BarShown::Multi(n)
    } else if let Some(d) = chosen {
        BarShown::Destination(known_fields(d))
    } else {
        let notice = if has_agents { Notice::Choose } else { Notice::NoDestinations };
        BarShown::Notice { text: notice.text(), can_choose: has_agents }
    }
}

/// Etichetta di una voce del menu delle destinazioni: nome del pane e stato tradotto,
/// omettendo lo stato a riposo.
pub(super) fn destination_menu_label(name: &str, d: &Destination) -> String {
    let state = d
        .state_label()
        .map(tr)
        .or_else(|| d.state.as_deref().filter(|s| !s.is_empty() && *s != "idle"));
    match state {
        Some(s) => format!("{name} - {s}"),
        None => name.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pane_map_marks_the_chosen_pane() {
        let r = Rect::new(0.0, 0.0, 14.0, 18.0);
        let two = [(PaneId(1), r), (PaneId(2), Rect::new(16.0, 0.0, 14.0, 18.0))];
        assert_eq!(pane_map(&two, PaneId(2)).unwrap().chosen, 1);
        assert_eq!(pane_map(&two, PaneId(9)), None, "in background non ha posto nella piantina");
        assert_eq!(pane_map(&two[..1], PaneId(1)), None);
    }

    fn dest(n: u32, agent: &str) -> Destination {
        Destination {
            pane: PaneId(n),
            agent: agent.into(),
            state: None,
            model: String::new(),
            session: String::new(),
            cwd: String::new(),
            context_tokens: None,
        }
    }

    fn remembered(n: u32, workspace: &str) -> Remembered {
        Remembered { pane: PaneId(n), workspace: workspace.into(), agent: "Codex".into() }
    }

    #[test]
    fn a_pane_is_recognized_only_with_the_same_agent_and_workspace() {
        let panes = [dest(1, "Claude Code"), dest(2, "Codex")];
        assert_eq!(recall(None, "w", &panes), Recall::Nothing);
        assert_eq!(recall(Some(&remembered(2, "w")), "w", &panes), Recall::Found(PaneId(2)));
        assert_eq!(recall(Some(&remembered(2, "altro")), "w", &panes), Recall::Nothing);
        assert_eq!(recall(Some(&remembered(1, "w")), "w", &panes), Recall::Lost);
        assert_eq!(recall(Some(&remembered(9, "w")), "w", &panes), Recall::Lost);
    }

    #[test]
    fn opening_prefers_the_remembered_pane_and_never_guesses() {
        let panes = || vec![dest(1, "Claude Code"), dest(2, "Codex")];
        let focus = Some(PaneId(1));
        assert_eq!(opening_choice(panes(), Recall::Found(PaneId(2)), focus), Some(PaneId(2)));
        assert_eq!(opening_choice(panes(), Recall::Nothing, focus), focus);
        assert_eq!(opening_choice(panes(), Recall::Nothing, None), None);
        assert_eq!(opening_choice(panes(), Recall::Lost, focus), None);
        assert_eq!(opening_choice(Vec::new(), Recall::Nothing, None), None);
    }

    #[test]
    fn unknown_fields_are_left_out() {
        assert_eq!(known_fields(&dest(1, "Codex")), [(Field::Agent, "Codex".to_string())]);
        let mut d = dest(1, "Codex");
        d.state = Some("blocked".into());
        d.context_tokens = Some(950);
        let fields: Vec<Field> = known_fields(&d).into_iter().map(|(f, _)| f).collect();
        assert_eq!(fields, [Field::Agent, Field::State, Field::Context]);
    }

    #[test]
    fn bar_shown_covers_destination_multi_choose_and_empty() {
        let mut d = dest(1, "Claude Code");
        d.state = Some("working".into());
        d.model = "claude-opus-5-5".into();
        d.session = "sess-123".into();
        d.cwd = "C:\\repo".into();
        d.context_tokens = Some(150_000);
        assert_eq!(
            bar_shown_for(None, Some(&d), true),
            BarShown::Destination(vec![
                (Field::Agent, "Claude Code".into()),
                (Field::State, "al lavoro".into()),
                (Field::Model, "claude-opus-5-5".into()),
                (Field::Session, "sess-123".into()),
                (Field::Cwd, "C:\\repo".into()),
                (Field::Context, "150k token".into()),
            ])
        );
        assert_eq!(bar_shown_for(Some(2), Some(&d), true), BarShown::Multi(2));
        assert_eq!(
            bar_shown_for(None, None, true),
            BarShown::Notice { text: Notice::Choose.text(), can_choose: true }
        );
        assert_eq!(
            bar_shown_for(None, None, false),
            BarShown::Notice { text: Notice::NoDestinations.text(), can_choose: false }
        );
    }

    #[test]
    fn menu_labels_reflect_agent_state() {
        let mut d = dest(1, "Claude Code");
        assert_eq!(destination_menu_label("Claude", &d), "Claude");
        d.state = Some("idle".into());
        assert_eq!(destination_menu_label("Claude", &d), "Claude");
        d.state = Some("working".into());
        assert_eq!(destination_menu_label("Claude", &d), "Claude - al lavoro");
        d.state = Some("blocked".into());
        assert_eq!(destination_menu_label("Claude", &d), "Claude - in attesa");
        d.state = Some("done".into());
        assert_eq!(destination_menu_label("Claude", &d), "Claude - finito");
        d.state = Some("error".into());
        assert_eq!(destination_menu_label("Claude", &d), "Claude - errore");
    }
}
