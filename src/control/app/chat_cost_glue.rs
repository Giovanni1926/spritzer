//! Costo stimato dei messaggi della conversazione nella moneta dell'agente (#157, #278) e limiti di
//! costo del workspace (#186).
//!
//! Agente, modello e contesto li dice la conversazione; senza stima non c'è blocco. Con un
//! abbonamento Claude il rapporto fra percentuale del limite di 5 ore e token si ricava subito dai
//! transcript della finestra in corso (letti in un thread) e si affina con le variazioni osservate
//! dal vivo; lo storico resta su disco. Senza stima il riquadro di SmallMonk ne scrive il motivo.

use super::App;
use super::panes::PaneState;
use crate::boundary::platform::window::PromptColors;
use crate::boundary::system::{prompt_quota, usage};
use crate::boundary::ui::chat::usage::snapshot;
use crate::control::input::Wake;
use crate::entity::chat::Engine;
use crate::entity::i18n::{Lang, fill, fill_lang, lang, t, tr};
use crate::entity::layout::PaneId;
use crate::entity::prompt::budget::{BudgetAlert, BudgetLimits, SessionLedger};
use crate::entity::prompt::estimate::{
    ApiRates, Cost, Currency, DEFAULT_CACHE_READ_RATIO, PromptLoad, QuotaSample, Tariff, estimate, opencode_currency,
};
use crate::entity::prompt::window_quota::{NoEstimate, Plan, RatioStore, missing_ratio, window_sample, window_start};
use crate::entity::tokens::{self, ModelFamily, TextKind};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

/// Lettura del limite di 5 ore da cui si misura la prossima variazione.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Reading {
    pane: PaneId,
    percent: f64,
    /// Token della sessione in equivalenti di input.
    weight: f64,
}

/// Finestra letta dai transcript: reset e percentuale consumata (bit di `f64`).
type ScanKey = (i64, u64);

#[derive(Default)]
pub(super) struct CostState {
    last: Option<Reading>,
    /// Storico del rapporto, letto dal disco al primo consumo arrivato.
    store: Option<RatioStore>,
    cache: Arc<Mutex<prompt_quota::Cache>>,
    /// Risultato del thread di lettura.
    scanned: Arc<Mutex<Option<(ScanKey, f64)>>>,
    /// Ultima lettura chiesta, e se è ancora in corso.
    requested: Option<ScanKey>,
    scanning: bool,
    /// Speso stimato per conversazione; riparte con `/new`.
    budgets: HashMap<PaneId, SessionLedger>,
}

/// Agente del consumo di una conversazione; Antigravity non ne ha uno noto.
fn usage_agent(engine: Engine) -> Option<usage::Agent> {
    match engine {
        Engine::Claude => Some(usage::Agent::Claude),
        Engine::Codex => Some(usage::Agent::Codex),
        Engine::Copilot => Some(usage::Agent::Copilot),
        Engine::Opencode => Some(usage::Agent::OpenCode),
        Engine::Antigravity => None,
    }
}

/// Token stimati di un messaggio scritto nella chat, come prosa per la famiglia del modello.
fn message_tokens(text: &str, model: &str) -> u64 {
    tokens::estimate_for(text, TextKind::Prose, ModelFamily::from_model(model))
}

impl App {
    /// Consumo aggiornato: impara il rapporto percentuale/token.
    pub(super) fn chat_cost_usage_changed(&mut self) {
        self.chat_quota_load();
        self.chat_quota_arrived();
        // Il riquadro SmallMonk aperto può mostrare una stima cambiata dallo storico del limite.
        self.chat_monk_cost_refresh_all();
        let Some(target) = self.usage_target() else { return };
        let Some(snap) = self.usage.snapshot() else { return };
        let pane = self.tabs[self.active].layout.focus;
        let plan = match target.agent {
            usage::Agent::Claude => Plan::Claude,
            usage::Agent::Codex => Plan::Codex,
            _ => return,
        };
        let Some(limit) = &snap.primary else { return };
        let now = Reading { pane, percent: limit.used_percent, weight: weight(&snap) };
        if let Some(sample) = observe(&mut self.chat_cost.last, now)
            && let Some(store) = &mut self.chat_cost.store
        {
            store.push_live(plan, sample);
            save(store);
            self.chat_monk_cost_refresh_all();
        }
        if plan == Plan::Claude
            && self.config.claude_plan_effective() != "api"
            && let Some(resets_at) = limit.resets_at
        {
            self.chat_quota_scan(resets_at, limit.used_percent);
        }
    }

    pub(super) fn chat_quota_load(&mut self) {
        if self.chat_cost.store.is_none() {
            self.chat_cost.store = Some(prompt_quota::store_path().map(|p| prompt_quota::load_from(&p)).unwrap_or_default());
        }
    }

    /// Token della finestra arrivati dal thread: diventano il campione di partenza.
    fn chat_quota_arrived(&mut self) {
        let done = self.chat_cost.scanned.lock().unwrap_or_else(|e| e.into_inner()).take();
        let Some(((_, percent), weight)) = done else { return };
        self.chat_cost.scanning = false;
        if let Some(sample) = window_sample(weight, f64::from_bits(percent))
            && let Some(store) = &mut self.chat_cost.store
        {
            store.claude_window = Some(sample);
            save(store);
        }
    }

    /// Legge in un thread i transcript della finestra, una volta per ogni percentuale nuova.
    fn chat_quota_scan(&mut self, resets_at: i64, percent: f64) {
        let key = (resets_at, percent.to_bits());
        if self.chat_cost.scanning || self.chat_cost.requested == Some(key) || percent <= 0.0 {
            return;
        }
        let Some(start) = window_start(resets_at, usage::unix_now()) else { return };
        let Some(projects) = usage::claude_projects_dir() else { return };
        let (cache, out, waker) = (self.chat_cost.cache.clone(), self.chat_cost.scanned.clone(), self.win.waker());
        let spawned = std::thread::Builder::new().name("prompt-quota".into()).spawn(move || {
            let weight = prompt_quota::scan_window(&projects, start, &mut cache.lock().unwrap_or_else(|e| e.into_inner()));
            *out.lock().unwrap_or_else(|e| e.into_inner()) = Some((key, weight));
            waker.wake(Wake::Usage);
        });
        if spawned.is_ok() {
            self.chat_cost.requested = Some(key);
            self.chat_cost.scanning = true;
        }
    }

    /// Costo stimato di un messaggio di `tokens` token inviato dalla chat `dest` (`None` senza
    /// testo o senza stima disponibile).
    pub(super) fn chat_message_cost(&self, dest: PaneId, tokens: u64) -> Option<Cost> {
        (tokens > 0).then(|| self.chat_estimate(dest, tokens)).and_then(Result::ok)
    }

    /// Il controllo dei limiti di ogni messaggio dalla chat (invio, «Invia ora», messaggio in
    /// coda riscritto, testo per un delegato): `text` va nella conversazione `id`, al posto del
    /// messaggio in coda `replacing`. `None` se l'utente rinuncia; altrimenti il costo da passare
    /// a [`Self::chat_budget_record`].
    pub(super) fn chat_budget_gate(&mut self, id: PaneId, text: &str, replacing: Option<&str>) -> Option<Option<Cost>> {
        let approved = replacing.is_some_and(|m| self.chat_cost.budgets.get(&id).is_some_and(|l| l.approved(m, text)));
        if approved {
            return Some(None);
        }
        let cost = self.chat_message_cost(id, self.chat_text_tokens(id, text));
        self.chat_budget_allows(id, cost.as_ref(), replacing).then_some(cost)
    }

    /// Stima per la chat `dest`: token, costo nella moneta dell'agente (compresa la rilettura
    /// del contesto dalla cache), agente, modello e contesto della conversazione; il motivo se
    /// la stima manca. `None` senza testo.
    pub(super) fn chat_cost_label(&self, dest: PaneId, tokens: u64) -> Option<String> {
        if tokens == 0 {
            return None;
        }
        let chat = self.panes.get(&dest).and_then(PaneState::chat)?;
        let conv = &chat.conversation;
        let (agent, model, context) = (chat.engine.name(), conv.model().unwrap_or_default(), conv.usage().context_used.unwrap_or(0));
        let l = lang();
        Some(match self.chat_estimate(dest, tokens) {
            Ok(cost) => {
                let mut s = chat_load_text(tokens, context, l);
                s.push_str(" · ");
                s.push_str(&cost_text(&cost, l));
                if cost.currency == Currency::FiveHourPercent
                    && let Some(used) = snapshot(conv).primary.map(|l| l.used_percent)
                {
                    s.push_str(&fill(" (consumato {}%)", &[&number(used.round(), l)]));
                }
                s.push_str(" · ");
                s.push_str(agent);
                if !model.is_empty() {
                    s.push_str(" · ");
                    s.push_str(model);
                }
                self.append_session_suffix(dest, &mut s);
                s
            }
            Err(why) => tr(why.text()).to_string(),
        })
    }

    /// Token stimati del testo scritto nel campo della conversazione `id`, per la famiglia del
    /// modello scelto.
    pub(super) fn chat_field_tokens(&self, id: PaneId) -> u64 {
        let Some(chat) = self.panes.get(&id).and_then(PaneState::chat) else { return 0 };
        self.chat_text_tokens(id, &chat.view.composer.text())
    }

    /// Token stimati di `text` mandato alla conversazione `id`.
    fn chat_text_tokens(&self, id: PaneId, text: &str) -> u64 {
        let Some(chat) = self.panes.get(&id).and_then(PaneState::chat) else { return 0 };
        message_tokens(text, chat.conversation.model().unwrap_or_default())
    }

    /// Agente, modello e contesto vengono dalla conversazione stessa, anche prima che l'agente abbia
    /// mandato dati di consumo.
    fn chat_estimate(&self, dest: PaneId, tokens: u64) -> Result<Cost, NoEstimate> {
        let (agent, snap) = conversation_usage(&self.panes, dest).ok_or(NoEstimate::UsageNotRead)?;
        let api = || {
            usage::claude_price(&snap.model)
                .map(|p| Tariff::Api { rates: ApiRates::new(p.input, p.cache_read) })
                .ok_or(NoEstimate::UnknownPrice)
        };
        let quota = |plan: Plan| {
            match self.chat_cost.store.as_ref().and_then(|s| s.estimate(plan)) {
                Some(ratio) => Ok(Tariff::Subscription { cache_read_ratio: prompt_quota::cache_ratio(&snap.model), ratio }),
                None => {
                    let limit = snap.primary.as_ref().map(|l| (l.used_percent, l.resets_at));
                    Err(missing_ratio(plan, limit, usage::unix_now(), self.chat_cost.scanning))
                }
            }
        };
        let tariff = match agent {
            usage::Agent::Claude if self.config.claude_plan_effective() == "api" => api(),
            usage::Agent::Claude => quota(Plan::Claude),
            usage::Agent::Codex if self.config.codex_plan == "api" => Err(NoEstimate::ApiKey),
            usage::Agent::Codex => quota(Plan::Codex),
            usage::Agent::Copilot => Ok(Tariff::Premium { multiplier: 1.0 }),
            // Irraggiungibile: per Antigravity non c'è barra consumo (nessun dato).
            usage::Agent::Antigravity => Err(NoEstimate::UnknownPrice),
            usage::Agent::OpenCode => match opencode_currency(&snap.model) {
                Currency::ProviderTokens(provider) => {
                    Ok(Tariff::ProviderTokens { provider, cache_read_ratio: DEFAULT_CACHE_READ_RATIO })
                }
                _ => api(),
            },
        }?;
        estimate(&PromptLoad::new(tokens, snap.context_tokens), &tariff).ok_or(NoEstimate::UnknownPrice)
    }

    /// Aggiunge lo speso della sessione rispetto al limite del workspace, se c'è.
    fn append_session_suffix(&self, dest: PaneId, s: &mut String) {
        let Some(max) = self.tabs.get(self.active).and_then(|t| t.settings.budget.session_limit()) else { return };
        let spent = self.chat_cost.budgets.get(&dest).map_or(0.0, SessionLedger::spent);
        s.push_str(" · ");
        s.push_str(&session_text(spent, max, lang()));
    }

    /// Controllo dei limiti prima dell'invio: sopra un limite chiede «Invia comunque».
    fn chat_budget_allows(&mut self, dest: PaneId, cost: Option<&Cost>, replacing: Option<&str>) -> bool {
        match self.chat_budget_alert(dest, cost, replacing) {
            Some(lines) => self.chat_budget_confirm(&lines),
            None => true,
        }
    }

    /// Le righe dell'avviso, se il messaggio supera un limite del workspace.
    fn chat_budget_alert(&mut self, dest: PaneId, cost: Option<&Cost>, replacing: Option<&str>) -> Option<Vec<String>> {
        let limits = self.tabs.get(self.active).map(|t| t.settings.budget)?;
        let alert = over_budget(&mut self.chat_cost.budgets, dest, limits, cost, replacing)?;
        Some(alert_lines(cost, &alert, lang()))
    }

    fn chat_budget_confirm(&mut self, lines: &[String]) -> bool {
        let t = self.theme;
        let colors = PromptColors { bg: t.mantle, fg: t.fg, muted: t.muted, field: t.surface, accent: t.accent, warn: t.warn, err: t.err };
        self.win.confirm(tr("Limite di costo superato"), &lines.join("\n"), tr("Invia comunque"), colors)
    }

    /// Messaggio partito o in coda: il costo stimato entra nello speso della sessione e, se `text`
    /// aspetta nella coda di una conversazione, resta approvato.
    pub(super) fn chat_budget_record(&mut self, dest: PaneId, cost: Option<&Cost>, replacing: Option<&str>, text: &str) {
        let queued = self
            .panes
            .get(&dest)
            .and_then(PaneState::chat)
            .and_then(|c| queued_id(c.conversation.queue().iter().map(|q| (q.message.id.as_str(), q.message.text.as_str())), replacing, text));
        if let Some(ledger) = self.chat_cost.budgets.get_mut(&dest) {
            ledger.sent(cost.map(|c| c.amount), replacing, queued.as_deref().map(|id| (id, text)));
        }
    }

    /// Un messaggio tolto dalla coda non è più speso.
    pub(super) fn chat_budget_removed(&mut self, dest: PaneId, id: &str) {
        if let Some(ledger) = self.chat_cost.budgets.get_mut(&dest) {
            ledger.removed(id);
        }
    }

    /// Nuova sessione nella conversazione (`/new`): il contatore di spesa riparte da zero.
    pub(super) fn chat_budget_reset(&mut self, dest: PaneId) {
        if let Some(b) = self.chat_cost.budgets.get_mut(&dest) {
            b.reset_session();
        }
    }
}

/// Agente e consumo della conversazione nel pane `dest`: nel pane di un delegato sono quelli della
/// sua delega, anche quando ne lavorano altre insieme.
fn conversation_usage(panes: &HashMap<PaneId, PaneState>, dest: PaneId) -> Option<(usage::Agent, usage::Snapshot)> {
    let chat = panes.get(&dest)?.chat()?;
    Some((usage_agent(chat.engine)?, snapshot(&chat.conversation)))
}

/// Il limite superato da un messaggio di costo `cost`, sul contatore del solo pane `dest`.
fn over_budget(
    budgets: &mut HashMap<PaneId, SessionLedger>,
    dest: PaneId,
    limits: BudgetLimits,
    cost: Option<&Cost>,
    replacing: Option<&str>,
) -> Option<BudgetAlert> {
    let budget = budgets.entry(dest).or_insert_with(|| SessionLedger::new(limits));
    budget.set_limits(limits);
    budget.check(cost.map(|c| c.amount), replacing).alert()
}

/// Id del messaggio in coda in cui è finito `text`: quello riscritto, se è ancora lì, altrimenti
/// l'ultimo con lo stesso testo.
fn queued_id<'a>(queue: impl Iterator<Item = (&'a str, &'a str)>, replacing: Option<&str>, text: &str) -> Option<String> {
    let same: Vec<&str> = queue.filter(|(_, t)| *t == text).map(|(id, _)| id).collect();
    same.iter().find(|id| Some(**id) == replacing).or(same.last()).map(|id| id.to_string())
}

/// Variazione fra la lettura precedente e `now`. Un altro pane, una sessione nuova o il reset del
/// limite fanno ripartire la misura.
fn observe(last: &mut Option<Reading>, now: Reading) -> Option<QuotaSample> {
    let Some(prev) = *last else {
        *last = Some(now);
        return None;
    };
    if prev.pane != now.pane || now.percent < prev.percent || now.weight < prev.weight {
        *last = Some(now);
        return None;
    }
    if now.percent == prev.percent {
        return None;
    }
    *last = Some(now);
    (now.weight > prev.weight).then(|| QuotaSample::new(now.weight - prev.weight, now.percent - prev.percent))
}

/// Token della sessione in equivalenti di input, come quelli letti dai transcript.
fn weight(s: &usage::Snapshot) -> f64 {
    prompt_quota::weight(&s.model, s.input, s.cache_write, 0, s.cache_read, s.output)
}

fn save(store: &RatioStore) {
    if let Some(path) = prompt_quota::store_path() {
        // Senza disco lo storico vale solo per questo avvio.
        let _ = prompt_quota::save_to(&path, store);
    }
}

/// Numero con al massimo tre cifre decimali, senza zeri in coda.
fn number(v: f64, l: Lang) -> String {
    let mut s = format!("{v:.3}");
    s.truncate(s.trim_end_matches('0').trim_end_matches('.').len());
    if l == Lang::En { s } else { s.replace('.', ",") }
}

/// Un importo (speso o limite) senza unità: uno maggiore di zero non appare mai come 0.
fn amount(v: f64, l: Lang) -> String {
    if rounds_to_zero(v, l) { fill_lang(l, "meno di {}", &[&number(0.001, l)]) } else { number(v, l) }
}

/// `v` è maggiore di zero ma [`number`] lo scriverebbe 0.
fn rounds_to_zero(v: f64, l: Lang) -> bool {
    v > 0.0 && number(v, l) == "0"
}

/// Lo speso della sessione rispetto al limite.
fn session_text(spent: f64, max: f64, l: Lang) -> String {
    fill_lang(l, "sessione {} di {}", &[&amount(spent, l), &amount(max, l)])
}

/// Le righe dell'avviso di limite superato.
fn alert_lines(cost: Option<&Cost>, alert: &BudgetAlert, l: Lang) -> Vec<String> {
    let mut lines = vec![fill_lang(l, "Costo stimato: {}.", &[&cost.map(|c| cost_text(c, l)).unwrap_or_default()])];
    if let Some(max) = alert.prompt_limit {
        lines.push(fill_lang(l, "Supera il limite per prompt del workspace ({}).", &[&amount(max, l)]));
    }
    if let Some(max) = alert.session_limit {
        lines.push(fill_lang(l, "Con {} già spesi supera il limite per sessione ({}).", &[&amount(alert.spent, l), &amount(max, l)]));
    }
    lines
}

/// Carico del messaggio: token del testo e contesto riletto dalla cache.
fn chat_load_text(tokens: u64, context: u64, l: Lang) -> String {
    let (tok, ctx) = (usage::fmt_tokens(tokens), usage::fmt_tokens(context));
    crate::entity::i18n::fill_lang(l, "{} token (contesto {} dalla cache)", &[&tok, &ctx])
}

fn cost_text(c: &Cost, l: Lang) -> String {
    match &c.currency {
        Currency::FiveHourPercent => {
            let one = |v: f64| number((v * 10.0).round() / 10.0, l);
            if c.high < 0.1 {
                t(l, "meno dello 0,1% del limite di 5 ore").to_string()
            } else {
                fill_lang(l, "{}-{}% del limite di 5 ore", &[&one(c.low), &one(c.high)])
            }
        }
        Currency::Usd if rounds_to_zero(c.amount, l) => fill_lang(l, "meno di {} $", &[&number(0.001, l)]),
        Currency::Usd => fill_lang(l, "circa {} $", &[&number(c.amount, l)]),
        Currency::PremiumRequests => t(l, "1 richiesta premium per il moltiplicatore del modello").to_string(),
        Currency::ProviderTokens(_) => fill_lang(l, "circa {} token di input", &[&number(c.amount.round(), l)]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(pane: u32, percent: f64, weight: f64) -> Reading {
        Reading { pane: PaneId(pane), percent, weight }
    }

    #[test]
    fn observe_measures_only_within_a_session() {
        let mut last = None;
        assert_eq!(observe(&mut last, at(1, 10.0, 1000.0)), None);
        assert_eq!(observe(&mut last, at(1, 10.0, 3000.0)), None, "percentuale ferma: si accumula");
        assert_eq!(observe(&mut last, at(1, 11.0, 5000.0)), Some(QuotaSample::new(4000.0, 1.0)));
        assert_eq!(observe(&mut last, at(1, 0.0, 6000.0)), None, "reset del limite");
        assert_eq!(observe(&mut last, at(2, 5.0, 9000.0)), None, "altro pane");
        assert_eq!(observe(&mut last, at(2, 6.0, 100.0)), None, "sessione nuova");
        assert_eq!(observe(&mut last, at(2, 8.0, 1100.0)), Some(QuotaSample::new(1000.0, 2.0)));
    }

    /// Due deleghe della stessa conversazione al lavoro insieme: ogni pane ha il costo e il
    /// contatore della sua, trovata per id.
    #[test]
    fn two_delegates_at_work_have_their_own_cost_and_limit() {
        use super::super::chat_delegate_glue::find_delegate_pane;
        use super::super::chat_glue::ChatPane;
        use super::super::panes::PaneBody;
        use crate::control::workspace::Program;
        use crate::entity::chat::{ChatEvent, Conversation, PermissionMode, Usage};

        let parent = PaneId(3);
        let delegate = |run: &str, engine: Engine, model: &str, context: u64| {
            let mut c = Conversation::new(PermissionMode::Ask);
            c.apply(ChatEvent::Selected { model: Some(model.into()), effort: None, mode: None }, 1);
            c.apply(ChatEvent::Usage { usage: Usage { context_used: Some(context), ..Usage::default() } }, 2);
            let chat = ChatPane::open_delegate(engine, c, parent, run.into(), run.into(), "compito".into());
            PaneState::new(PaneBody::Chat(Box::new(chat)), Program::Chat(engine), String::new(), None)
        };
        let panes = HashMap::from([
            (PaneId(7), delegate("d1", Engine::Claude, "claude-haiku-4-5", 10_000)),
            (PaneId(8), delegate("d2", Engine::Codex, "gpt-5", 150_000)),
        ]);
        let (first, last) = (find_delegate_pane(&panes, parent, "d1").unwrap(), find_delegate_pane(&panes, parent, "d2").unwrap());
        let of = |id| conversation_usage(&panes, id).map(|(agent, s)| (agent, s.model, s.context_tokens));
        assert_eq!(of(first), Some((usage::Agent::Claude, "claude-haiku-4-5".into(), 10_000)), "non l'ultima delega");
        assert_eq!(of(last), Some((usage::Agent::Codex, "gpt-5".into(), 150_000)));

        let limits = BudgetLimits { max_prompt: None, max_session: Some(3.0) };
        let cost = Cost { currency: Currency::Usd, low: 2.0, high: 2.0, amount: 2.0 };
        let mut budgets = HashMap::new();
        assert_eq!(over_budget(&mut budgets, first, limits, Some(&cost), None), None);
        budgets.get_mut(&first).unwrap().sent(Some(2.0), None, None);
        // Il secondo messaggio supera il limite nel pane del primo delegato, non in quello del secondo.
        assert_eq!(over_budget(&mut budgets, first, limits, Some(&cost), None).map(|a| a.spent), Some(2.0));
        assert_eq!(over_budget(&mut budgets, last, limits, Some(&cost), None), None);
    }

    #[test]
    fn chat_queued_message_is_found_after_the_send() {
        let queue = [("a", "uno"), ("b", "due"), ("c", "uno")];
        let find = |replacing, text| queued_id(queue.into_iter(), replacing, text);
        assert_eq!(find(None, "uno").as_deref(), Some("c"));
        assert_eq!(find(Some("a"), "uno").as_deref(), Some("a"));
        assert_eq!(find(None, "tre"), None, "partito subito");
    }

    #[test]
    fn numbers_follow_the_language() {
        assert_eq!(number(0.0125, Lang::It), "0,013");
        assert_eq!(number(2.0, Lang::En), "2");
        assert_eq!(number(0.0, Lang::It), "0");
        assert_eq!(number(1500.0, Lang::En), "1500");
    }

    #[test]
    fn a_cost_above_zero_never_reads_as_zero() {
        let usd = |v: f64| Cost { currency: Currency::Usd, low: v, high: v, amount: v };
        assert_eq!(cost_text(&usd(0.0), Lang::It), "circa 0 $");
        assert_eq!(cost_text(&usd(0.000_01), Lang::It), "meno di 0,001 $");
        assert_eq!(cost_text(&usd(0.000_01), Lang::En), "less than $0.001");
        // Il confine dell'arrotondamento a tre decimali.
        assert_eq!(cost_text(&usd(0.000_49), Lang::En), "less than $0.001");
        assert_eq!(cost_text(&usd(0.000_51), Lang::It), "circa 0,001 $");
        assert_eq!(cost_text(&usd(0.000_51), Lang::En), "about $0.001");
    }

    #[test]
    fn spent_and_limits_above_zero_never_read_as_zero() {
        assert_eq!(session_text(0.0, 2.0, Lang::It), "sessione 0 di 2");
        assert_eq!(session_text(0.000_2, 2.0, Lang::It), "sessione meno di 0,001 di 2");
        assert_eq!(session_text(0.000_2, 2.0, Lang::En), "session less than 0.001 of 2");
        assert_eq!(session_text(0.000_51, 2.0, Lang::En), "session 0.001 of 2");
        let cost = Cost { currency: Currency::Usd, low: 0.000_3, high: 0.000_3, amount: 0.000_3 };
        let alert = BudgetAlert { estimate: 0.000_3, prompt_limit: Some(0.000_1), session_limit: Some(0.000_2), spent: 0.000_1 };
        assert_eq!(
            alert_lines(Some(&cost), &alert, Lang::It),
            [
                "Costo stimato: meno di 0,001 $.",
                "Supera il limite per prompt del workspace (meno di 0,001).",
                "Con meno di 0,001 già spesi supera il limite per sessione (meno di 0,001).",
            ]
        );
        assert_eq!(
            alert_lines(Some(&cost), &alert, Lang::En)[..2],
            ["Estimated cost: less than $0.001.", "It exceeds the workspace limit per prompt (less than 0.001)."]
        );
    }

    #[test]
    fn chat_load_shows_prompt_tokens_and_cache_context() {
        assert_eq!(chat_load_text(380, 120_000, Lang::It), "380 token (contesto 120k dalla cache)");
        assert_eq!(chat_load_text(380, 120_000, Lang::En), "380 tokens (120k context from cache)");
    }

    #[test]
    fn agente_del_consumo() {
        assert_eq!(usage_agent(Engine::Antigravity), None);
        assert_eq!(usage_agent(Engine::Opencode), Some(usage::Agent::OpenCode));
    }

    #[test]
    fn token_del_messaggio_stimati_come_prosa() {
        assert_eq!(message_tokens("", "claude-opus-5-5"), 0);
        assert!(message_tokens("ciao a tutti", "claude-opus-5-5") > 0);
        assert_eq!(message_tokens("ciao a tutti", "claude-opus-5-5"), message_tokens("ciao a tutti", "gpt-5"));
    }
}
