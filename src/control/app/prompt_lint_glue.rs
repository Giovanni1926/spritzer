//! Finestra del prompt: punto della sessione di destinazione per la gravità delle note del lint
//! (#148) e spegnimento di una regola dalla sua nota. Le regole stanno in `entity::prompt::lint`.
//!
//! I fatti vengono dal thread di `boundary::system::session_facts` (qui si legge solo lo stato in
//! memoria). Senza fatti si ripiega sul solo testo; un agente riconosciuto che non ha ancora
//! fatti è al primo prompt. Il testo dell'ultima risposta (per capire se l'agente ha fatto una
//! domanda) si ha solo con Claude Code.

use super::App;
use crate::boundary::system::{session_facts, usage};
use crate::entity::i18n::{Lang, fill, lang};
use crate::entity::prompt::lint::{self, RuleId};
use crate::entity::prompt::session::SessionFacts;

/// Una compattazione resta «recente» finché l'agente non ha lavorato più di così dopo di lei.
const COMPACTION_RECENT_SECS: i64 = 30 * 60;
/// Antecedente di cui si conosce l'esistenza ma non il testo.
const REPLY_WITHOUT_TEXT: &str = "…";

/// Punto della sessione di destinazione, riusabile da chi deve sapere dove arriva il prompt.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct SessionContext {
    /// Agente riconosciuto senza nessuna risposta né compattazione.
    pub first_prompt: bool,
    pub compacted_recently: bool,
    /// Nome dell'agente di destinazione, se noto.
    pub agent: Option<String>,
    /// L'ultima risposta dell'agente è una domanda.
    pub answering_question: bool,
    /// L'agente ha già risposto in questa sessione: i riferimenti hanno un antecedente.
    pub responded: bool,
    /// Testo dell'ultima risposta (solo Claude Code).
    pub last_reply: Option<String>,
}

impl SessionContext {
    /// `tracked`: l'agente è fra quelli di cui si leggono i fatti della sessione.
    pub(super) fn from_facts(facts: Option<&SessionFacts>, agent: Option<&str>, tracked: bool) -> Self {
        let responded = facts.is_some_and(|f| f.last_response_at.is_some());
        let last_reply = facts.and_then(|f| f.last_reply.clone()).filter(|r| !r.trim().is_empty());
        Self {
            first_prompt: tracked && !responded && facts.is_none_or(|f| f.compactions.is_empty() && f.last_reply.is_none()),
            compacted_recently: facts.is_some_and(compacted_recently),
            agent: agent.map(str::to_string),
            answering_question: last_reply.as_deref().is_some_and(asks_question),
            responded,
            last_reply,
        }
    }

    /// Contesto del lint; `disabled` sono le regole spente nel workspace.
    pub(super) fn lint(&self, lang: Lang, disabled: Vec<String>) -> lint::Context<'_> {
        lint::Context {
            first_prompt: self.first_prompt,
            compacted_recently: self.compacted_recently,
            agent: self.agent.as_deref(),
            answering_question: self.answering_question,
            last_reply: self.last_reply.as_deref().or(self.responded.then_some(REPLY_WITHOUT_TEXT)),
            lang,
            disabled,
            template_used: false,
        }
    }
}

fn compacted_recently(facts: &SessionFacts) -> bool {
    let Some(last) = facts.compactions.last() else { return false };
    match (last.at, facts.last_response_at) {
        (Some(at), Some(reply)) => reply - at <= COMPACTION_RECENT_SECS,
        _ => true,
    }
}

/// La risposta finisce chiedendo qualcosa: un punto di domanda nell'ultimo paragrafo, o in
/// quello prima se l'ultimo è l'elenco delle scelte.
fn asks_question(reply: &str) -> bool {
    let text = reply.replace("\r\n", "\n");
    let mut paragraphs = text.trim().rsplit("\n\n");
    let Some(last) = paragraphs.next() else { return false };
    let listed = last.lines().all(|l| {
        let l = l.trim_start();
        l.starts_with(['-', '*']) || l.chars().next().is_some_and(|c| c.is_ascii_digit())
    });
    let asks = |p: &str| p.lines().any(|l| l.trim_end_matches([' ', '*', '_', ')', '"', '»', '”']).ends_with('?'));
    asks(last) || (listed && paragraphs.next().is_some_and(asks))
}

impl App {
    /// Punto della sessione del pane di destinazione.
    pub(super) fn prompt_session_context(&self) -> SessionContext {
        let dest = self.prompt.destination;
        let pane = dest.and_then(|id| self.panes.get(&id));
        let detected = pane.and_then(|p| usage::detect(p.app(), &p.vt.title));
        let agent = match detected {
            Some(usage::Agent::Claude) => Some("claude"),
            Some(usage::Agent::Codex) => Some("codex"),
            Some(usage::Agent::OpenCode) => Some("opencode"),
            Some(usage::Agent::Copilot) => Some("copilot"),
            Some(usage::Agent::Antigravity) => Some("antigravity"),
            None => pane.and_then(|p| p.app()),
        };
        let facts = dest.and_then(|id| session_facts::snapshot(u64::from(id.0)));
        SessionContext::from_facts(facts.as_ref(), agent, detected.is_some())
    }

    /// Regole spente nel workspace attivo.
    pub(super) fn prompt_lint_disabled(&self) -> Vec<String> {
        self.tabs.get(self.active).map(|t| t.settings.prompt_lint_disabled.iter().cloned().collect()).unwrap_or_default()
    }

    /// I fatti della sessione hanno cambiato il punto in cui arriva il prompt: le note vanno
    /// rifatte.
    pub(super) fn prompt_lint_outdated(&self) -> bool {
        self.prompt.lint_context.as_ref().is_some_and(|c| *c != self.prompt_session_context())
    }

    /// «Spegni regola» sulla scheda di una nota: vale per il workspace attivo e si salva.
    pub(super) fn prompt_lint_mute(&mut self, rule: RuleId) {
        let Some(t) = self.tabs.get_mut(self.active) else { return };
        if !t.settings.set_prompt_lint_rule_disabled(rule.id(), true) {
            return;
        }
        self.save();
        self.status_msg = fill("Regola «{}» spenta in questo workspace: si riaccende dalle sue impostazioni", &[rule.title(lang())]);
        self.prompt_analyze_now();
        self.invalidate();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::prompt::session::Compaction;

    fn facts(response: Option<i64>, reply: Option<&str>) -> SessionFacts {
        SessionFacts { last_response_at: response, last_reply: reply.map(str::to_string), ..SessionFacts::default() }
    }

    fn severities(text: &str, ctx: &SessionContext) -> Vec<(RuleId, lint::Severity)> {
        lint::lint(text, &ctx.lint(Lang::It, Vec::new())).into_iter().map(|n| (n.rule, n.severity)).collect()
    }

    #[test]
    fn a_tracked_agent_without_facts_is_at_the_first_prompt() {
        let ctx = SessionContext::from_facts(None, Some("claude"), true);
        assert!(ctx.first_prompt && !ctx.responded && !ctx.compacted_recently);
        assert_eq!(severities("sistemalo", &ctx), [(RuleId::RiferimentiNonRisolti, lint::Severity::High)]);
    }

    #[test]
    fn without_a_tracked_agent_only_the_text_counts() {
        let ctx = SessionContext::from_facts(None, None, false);
        assert_eq!(ctx, SessionContext::default());
        assert_eq!(severities("sistemalo", &ctx), [(RuleId::RiferimentiNonRisolti, lint::Severity::Medium)]);
    }

    #[test]
    fn a_reply_gives_an_antecedent_with_or_without_its_text() {
        for reply in [Some("Il crash avviene in src/main.rs."), None] {
            let ctx = SessionContext::from_facts(Some(&facts(Some(100), reply)), Some("codex"), true);
            assert!(!ctx.first_prompt && !ctx.answering_question);
            assert!(severities("sistemalo", &ctx).is_empty(), "{reply:?}");
        }
    }

    #[test]
    fn a_question_silences_short_answers() {
        let ctx = SessionContext::from_facts(Some(&facts(Some(100), Some("Quale file intendi?"))), Some("claude"), true);
        assert!(ctx.answering_question);
        assert!(severities("no, intendevo l'altro file", &ctx).is_empty());
    }

    #[test]
    fn a_compaction_is_recent_until_the_agent_works_long_after_it() {
        let compacted = |response: Option<i64>| {
            let mut f = facts(response, Some("Fatto."));
            f.record_compaction(Compaction { at: Some(1_000), before_tokens: None, after_tokens: None });
            SessionContext::from_facts(Some(&f), Some("claude"), true)
        };
        for response in [None, Some(900), Some(1_000 + COMPACTION_RECENT_SECS)] {
            let ctx = compacted(response);
            assert!(ctx.compacted_recently && !ctx.first_prompt, "{response:?}");
            assert_eq!(severities("come dicevamo prima", &ctx), [(RuleId::RiferimentiNonRisolti, lint::Severity::Medium)]);
        }
        assert!(!compacted(Some(1_001 + COMPACTION_RECENT_SECS)).compacted_recently);
    }

    #[test]
    fn questions_are_found_at_the_end_of_the_reply() {
        assert!(asks_question("Ho trovato due cause.\n\nQuale correggo?"));
        assert!(asks_question("**Procedo con la migrazione?**"));
        assert!(asks_question("Quale preferisci?\n\n1. la prima\n2. la seconda"));
        assert!(!asks_question("Ti chiedi perché? Il motivo è la cache.\n\nHo corretto il file."));
        assert!(!asks_question(""));
    }
}
