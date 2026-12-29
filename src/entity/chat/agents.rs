//! Elenco degli agenti richiamati in una conversazione (#290): le deleghe e i subagenti del motore,
//! ricavati dai blocchi salvati, quindi c'è anche alla riapertura. Non sa nulla dell'interfaccia:
//! lo usano la riga sopra il campo e la colonna Agenti.

use super::delegation::{DelegateCard, DelegateStatus};
use super::items::clean_output;
use super::*;
use std::collections::HashMap;

/// Come si riconosce una voce: mai dal nome, lo stesso agente si può richiamare più volte.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AgentId {
    /// Id della delega ([`DelegateCard::id`]).
    Delegate(String),
    /// Id del passo [`StepKind::Task`] che ha avviato il subagente.
    Step(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AgentKind {
    /// Delega a un agente del progetto, con il suo motore.
    Delegate(Engine),
    /// Subagente del motore della conversazione: non si può fermare da solo.
    Subagent,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AgentState {
    /// Aspetta un permesso dall'utente.
    Waiting,
    Working,
    Finished,
    Failed,
    Refused,
    Interrupted,
}

impl AgentState {
    /// Al lavoro, anche se fermo ad aspettare un permesso.
    pub fn busy(self) -> bool {
        matches!(self, Self::Waiting | Self::Working)
    }

    /// Testo italiano, da passare a `tr`.
    pub fn label(self) -> &'static str {
        match self {
            Self::Waiting => "chiede un permesso",
            Self::Working => "al lavoro",
            Self::Finished => "finito",
            Self::Failed => "fallito",
            Self::Refused => "rifiutato",
            Self::Interrupted => "interrotto",
        }
    }
}

/// Che cosa sta facendo un agente al lavoro: l'ultimo passo.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgentActivity {
    pub kind: StepKind,
    /// Su cosa: i nomi dei file o la prima riga del comando.
    pub what: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgentItem {
    pub id: AgentId,
    /// Posto del suo blocco in [`Conversation::entries`].
    pub entry: usize,
    pub kind: AgentKind,
    pub state: AgentState,
    /// Nome dell'agente delegato o descrizione del subagente; può essere vuoto per un subagente.
    pub name: String,
    /// Chi lavora: per un subagente tipo di agente e modello, per una delega il modello.
    pub who: Option<String>,
    /// Prima riga del compito ricevuto.
    pub task: String,
    /// C'è solo mentre lavora e dopo il primo passo.
    pub activity: Option<AgentActivity>,
    /// Inizio, in millisecondi Unix (0 se non si sa).
    pub started: u64,
    /// Fine; `None` mentre lavora.
    pub ended: Option<u64>,
    /// Token consumati, se l'agente li dichiara.
    pub tokens: Option<u64>,
}

impl AgentItem {
    /// Durata in millisecondi: fino alla fine o, se lavora, fino a `now`.
    pub fn duration_ms(&self, now: u64) -> u64 {
        self.ended.unwrap_or(now).saturating_sub(self.started)
    }

    /// Solo le deleghe al lavoro si possono fermare una per una.
    pub fn can_stop(&self) -> bool {
        matches!(self.kind, AgentKind::Delegate(_)) && self.state.busy()
    }
}

/// Quanti agenti e quanti di loro al lavoro.
pub fn counts(list: &[AgentItem]) -> (usize, usize) {
    (list.len(), list.iter().filter(|a| a.state.busy()).count())
}

fn first_line(text: &str) -> String {
    clean_output(text.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or(""))
}

/// Attività dal passo di un subagente.
fn step_activity(s: &StepState) -> AgentActivity {
    let what = if s.step.files.is_empty() {
        first_line(&s.step.title)
    } else {
        s.step.files.iter().map(|f| f.path.rsplit(['/', '\\']).next().unwrap_or(&f.path)).collect::<Vec<_>>().join(", ")
    };
    AgentActivity { kind: s.step.kind, what }
}

fn delegate_item(entry: usize, card: &DelegateCard) -> AgentItem {
    let state = match card.status {
        DelegateStatus::Running => AgentState::Working,
        DelegateStatus::WaitingPermission => AgentState::Waiting,
        DelegateStatus::Finished => AgentState::Finished,
        DelegateStatus::Interrupted => AgentState::Interrupted,
        DelegateStatus::Error => AgentState::Failed,
        DelegateStatus::Rejected => AgentState::Refused,
    };
    let step = state
        .busy()
        .then(|| card.steps.iter().rev().find(|s| s.status == StepStatus::Running).or(card.steps.last()))
        .flatten();
    AgentItem {
        id: AgentId::Delegate(card.id.clone()),
        entry,
        kind: AgentKind::Delegate(card.engine),
        state,
        name: card.agent.clone(),
        who: card.model.as_deref().map(visible),
        task: first_line(&card.task),
        activity: step.map(|s| AgentActivity { kind: s.kind, what: first_line(&s.title) }),
        started: card.started_at,
        ended: (!state.busy()).then(|| card.ended_at.unwrap_or(card.started_at)),
        tokens: card.tokens.filter(|n| *n > 0),
    }
}

/// Quello che si raccoglie di un subagente scorrendo i suoi passi.
struct Task<'a> {
    entry: usize,
    at: u64,
    step: &'a StepState,
    /// Ultimo passo cominciato, suo o di chi ha avviato lui.
    last: Option<&'a StepState>,
    running: bool,
    ended: Option<u64>,
    waiting: bool,
}

impl Task<'_> {
    fn item(&self) -> AgentItem {
        // Uno in secondo piano risponde subito e poi continua: contano anche i suoi passi.
        let running = self.running || self.step.status == StepStatus::Running;
        let state = match self.step.status {
            _ if self.waiting => AgentState::Waiting,
            _ if running => AgentState::Working,
            StepStatus::Failed => AgentState::Failed,
            StepStatus::Denied => AgentState::Refused,
            StepStatus::Interrupted => AgentState::Interrupted,
            StepStatus::Running | StepStatus::Done => AgentState::Finished,
        };
        let s = &self.step.step;
        AgentItem {
            id: AgentId::Step(s.id.clone()),
            entry: self.entry,
            kind: AgentKind::Subagent,
            state,
            name: first_line(&s.title),
            who: s.who(),
            task: s.detail.as_deref().map(first_line).unwrap_or_default(),
            activity: self.last.filter(|_| state.busy()).map(step_activity),
            started: self.at,
            ended: (!state.busy()).then(|| self.ended.max(self.step.ended).unwrap_or(self.at)),
            tokens: None,
        }
    }
}

/// Gli agenti richiamati: prima chi aspetta un permesso, poi chi lavora (nell'ordine in cui sono
/// partiti), poi i finiti dal più recente. I subagenti di un subagente non sono voci a parte: valgono
/// per chi li ha avviati.
pub fn list(conv: &Conversation) -> Vec<AgentItem> {
    let mut found = Vec::new();
    let mut tasks: Vec<Task> = Vec::new();
    // Id di ogni passo di subagente, a tutte le profondità, con la voce di cui fa parte.
    let mut family: HashMap<&str, usize> = HashMap::new();
    // Il permesso chiesto può riguardare il passo di un subagente qualsiasi.
    let mut owner: HashMap<&str, usize> = HashMap::new();
    for (entry, e) in conv.entries().iter().enumerate() {
        match &e.kind {
            EntryKind::Delegate(card) => found.push(delegate_item(entry, card)),
            EntryKind::Step(s) => match s.step.parent.as_deref() {
                None if s.step.kind == StepKind::Task => {
                    family.insert(&s.step.id, tasks.len());
                    owner.insert(&s.step.id, tasks.len());
                    tasks.push(Task { entry, at: e.at, step: s, last: None, running: false, ended: None, waiting: false });
                }
                Some(parent) => {
                    let Some(&i) = family.get(parent) else { continue };
                    if s.step.kind == StepKind::Task {
                        family.insert(&s.step.id, i);
                    }
                    owner.insert(&s.step.id, i);
                    let t = &mut tasks[i];
                    t.last = Some(s);
                    t.running |= s.status == StepStatus::Running;
                    t.ended = t.ended.max(s.ended);
                }
                None => {}
            },
            _ => {}
        }
    }
    for p in conv.pending() {
        if let Pending::Permission(r) = p
            && r.delegate.is_none()
            && let Some(&i) = r.step.as_deref().and_then(|s| owner.get(s))
        {
            tasks[i].waiting = true;
        }
    }
    found.extend(tasks.iter().map(Task::item));
    found.sort_by_key(|a| {
        let group = match a.state {
            AgentState::Waiting => 0,
            AgentState::Working => 1,
            _ => 2,
        };
        // Fra i finiti vince la fine più recente, fra gli altri il posto nella conversazione.
        let order = if group == 2 { (u64::MAX - a.ended.unwrap_or(0), usize::MAX - a.entry) } else { (0, a.entry) };
        (group, order)
    });
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn step(id: &str, kind: StepKind, parent: Option<&str>) -> ChatEvent {
        ChatEvent::Step { step: Step { id: id.into(), kind, title: id.into(), parent: parent.map(Into::into), ..Default::default() } }
    }

    fn done(id: &str, status: StepStatus) -> ChatEvent {
        ChatEvent::StepDone { id: id.into(), status, summary: None, output: None, exit_code: None }
    }

    fn delegate(id: &str, status: DelegateStatus, at: u64, ended: Option<u64>) -> ChatEvent {
        let mut card = DelegateCard::new(id, "documentatore", Engine::Opencode, "Commenta orders.ts\ne basta", at);
        card.status = status;
        card.ended_at = ended;
        ChatEvent::Delegate { card }
    }

    fn chat(events: Vec<ChatEvent>) -> Conversation {
        let mut c = Conversation::default();
        c.send(UserMessage::text("vai"), 1);
        for (i, e) in events.into_iter().enumerate() {
            c.apply(e, 10 + i as u64);
        }
        c
    }

    fn ids(list: &[AgentItem]) -> Vec<&str> {
        list.iter()
            .map(|a| match &a.id {
                AgentId::Delegate(id) | AgentId::Step(id) => id.as_str(),
            })
            .collect()
    }

    #[test]
    fn senza_agenti_non_c_e_niente() {
        assert!(list(&Conversation::default()).is_empty());
        assert!(list(&chat(vec![step("r", StepKind::Read, None)])).is_empty());
        assert_eq!(counts(&[]), (0, 0));
    }

    #[test]
    fn conteggi_e_ordine() {
        let c = chat(vec![
            delegate("d1", DelegateStatus::Finished, 100, Some(200)),
            step("t1", StepKind::Task, None),
            delegate("d2", DelegateStatus::Running, 300, None),
            delegate("d3", DelegateStatus::WaitingPermission, 400, None),
            delegate("d4", DelegateStatus::Error, 100, Some(900)),
            step("t2", StepKind::Task, None),
            done("t2", StepStatus::Failed),
        ]);
        let l = list(&c);
        assert_eq!(counts(&l), (6, 3));
        assert_eq!(ids(&l), ["d3", "t1", "d2", "d4", "d1", "t2"], "permesso, al lavoro, poi i finiti dal più recente");
        assert_eq!(l[0].state, AgentState::Waiting);
        assert_eq!(l[3].state, AgentState::Failed);
        assert_eq!((l[4].duration_ms(10_000), l[2].duration_ms(1_300)), (100, 1_000));
        assert_eq!(l[2].task, "Commenta orders.ts");
        assert_eq!(l[2].kind, AgentKind::Delegate(Engine::Opencode));
        assert!(l[0].can_stop() && l[2].can_stop(), "le deleghe al lavoro, anche in attesa");
        assert!(!l[1].can_stop() && !l[3].can_stop(), "né subagenti né deleghe finite");
    }

    #[test]
    fn lo_stesso_agente_due_volte_sono_due_voci() {
        let c = chat(vec![delegate("d1", DelegateStatus::Running, 100, None), delegate("d2", DelegateStatus::Running, 200, None)]);
        let l = list(&c);
        assert_eq!(ids(&l), ["d1", "d2"]);
        assert_eq!((l[0].name.as_str(), l[1].name.as_str()), ("documentatore", "documentatore"));
    }

    #[test]
    fn un_subagente_annidato_resta_in_quello_che_l_ha_avviato() {
        let c = chat(vec![
            step("t", StepKind::Task, None),
            step("n", StepKind::Task, Some("t")),
            done("t", StepStatus::Done),
            step("b", StepKind::Execute, Some("n")),
        ]);
        let l = list(&c);
        assert_eq!(ids(&l), ["t"]);
        assert_eq!(l[0].state, AgentState::Working, "il passo del nipote conta");
        assert_eq!(l[0].activity, Some(AgentActivity { kind: StepKind::Execute, what: "b".into() }));
    }

    #[test]
    fn un_subagente_in_secondo_piano_continua_dopo_il_turno() {
        let mut c = chat(vec![step("t", StepKind::Task, None), step("a", StepKind::Read, Some("t"))]);
        c.apply(ChatEvent::TurnEnded { end: TurnEnd::Completed }, 20);
        assert_eq!((list(&c)[0].state, list(&c)[0].ended), (AgentState::Working, None));
        c.apply(done("t", StepStatus::Done), 30);
        assert_eq!(list(&c)[0].state, AgentState::Working, "i suoi passi continuano");
        c.apply(done("a", StepStatus::Done), 50);
        let a = list(&c).remove(0);
        assert_eq!((a.state, a.started, a.ended, a.activity), (AgentState::Finished, 10, Some(50), None));
    }

    #[test]
    fn un_permesso_di_un_subagente_lo_mette_in_attesa() {
        let request = PermissionRequest {
            id: "p".into(),
            step: Some("a".into()),
            what: PermissionKind::Command { command: "dir".into() },
            ..Default::default()
        };
        let c = chat(vec![
            step("primo", StepKind::Task, None),
            step("t", StepKind::Task, None),
            step("a", StepKind::Execute, Some("t")),
            ChatEvent::Permission { request },
        ]);
        let l = list(&c);
        assert_eq!(ids(&l), ["t", "primo"]);
        assert_eq!(l[0].state, AgentState::Waiting);
    }

    #[test]
    fn alla_riapertura_l_elenco_torna_con_tutto_fermo() {
        let events = [delegate("d1", DelegateStatus::Running, 100, None), step("t", StepKind::Task, None)];
        let recorded = events.into_iter().enumerate().map(|(i, event)| Recorded { at: 100 + i as u64, event });
        let (c, _) = Conversation::restore(recorded);
        let l = list(&c);
        assert_eq!(counts(&l), (2, 0));
        assert!(l.iter().all(|a| a.state == AgentState::Interrupted && a.ended.is_some()));
    }
}
