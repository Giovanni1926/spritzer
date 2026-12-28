//! Finestra del prompt: costo stimato dell'invio nella moneta dell'agente (#157) e limiti di costo
//! del workspace (#186).
//!
//! I dati del consumo sono quelli della barra, che segue il pane con il focus: se la destinazione
//! è un altro pane non c'è stima, e senza stima non c'è blocco. Con un abbonamento Claude il
//! rapporto fra percentuale del limite di 5 ore e token si ricava subito dai transcript della
//! finestra in corso (letti in un thread) e si affina con le variazioni osservate dal vivo; lo
//! storico resta su disco. Senza stima la barra ne scrive il motivo.

use super::App;
use super::panes::PaneState;
use crate::boundary::platform::window::PromptColors;
use crate::boundary::system::{prompt_quota, usage};
use crate::control::input::Wake;
use crate::entity::i18n::{Lang, fill, lang, tr};
use crate::entity::layout::PaneId;
use crate::entity::prompt::budget::{BudgetCheck, SessionLedger};
use crate::entity::prompt::estimate::{
    ApiRates, Cost, Currency, DEFAULT_CACHE_READ_RATIO, PromptLoad, QuotaSample, Tariff, estimate, opencode_currency,
};
use crate::entity::prompt::window_quota::{NoEstimate, Plan, RatioStore, check_source, missing_ratio, window_sample, window_start};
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
    /// Speso stimato per pane, con i token della sessione all'ultima lettura (se calano la
    /// sessione è nuova e il contatore riparte).
    budgets: HashMap<PaneId, (SessionLedger, u64)>,
}

impl App {
    /// Consumo aggiornato: impara il rapporto percentuale/token e azzera lo speso a sessione nuova.
    pub(super) fn prompt_usage_changed(&mut self) {
        self.prompt_quota_load();
        self.prompt_quota_arrived();
        // Il riquadro SmallMonk aperto può mostrare una stima cambiata dallo storico del limite.
        self.chat_monk_cost_refresh_all();
        let Some(target) = self.usage_target() else { return };
        let Some(snap) = self.usage.snapshot() else { return };
        let pane = self.tabs[self.active].layout.focus;
        if let Some((budget, total)) = self.prompt.cost.budgets.get_mut(&pane) {
            if snap.total() < *total {
                budget.reset_session();
            }
            *total = snap.total();
        }
        let plan = match target.agent {
            usage::Agent::Claude => Plan::Claude,
            usage::Agent::Codex => Plan::Codex,
            _ => return,
        };
        let Some(limit) = &snap.primary else { return };
        let now = Reading { pane, percent: limit.used_percent, weight: weight(&snap) };
        if let Some(sample) = observe(&mut self.prompt.cost.last, now)
            && let Some(store) = &mut self.prompt.cost.store
        {
            store.push_live(plan, sample);
            save(store);
            self.chat_monk_cost_refresh_all();
        }
        if plan == Plan::Claude
            && self.config.claude_plan_effective() != "api"
            && let Some(resets_at) = limit.resets_at
        {
            self.prompt_quota_scan(resets_at, limit.used_percent);
        }
    }

    pub(super) fn prompt_quota_load(&mut self) {
        if self.prompt.cost.store.is_none() {
            self.prompt.cost.store = Some(prompt_quota::store_path().map(|p| prompt_quota::load_from(&p)).unwrap_or_default());
        }
    }

    /// Token della finestra arrivati dal thread: diventano il campione di partenza.
    fn prompt_quota_arrived(&mut self) {
        let done = self.prompt.cost.scanned.lock().unwrap_or_else(|e| e.into_inner()).take();
        let Some(((_, percent), weight)) = done else { return };
        self.prompt.cost.scanning = false;
        if let Some(sample) = window_sample(weight, f64::from_bits(percent))
            && let Some(store) = &mut self.prompt.cost.store
        {
            store.claude_window = Some(sample);
            save(store);
        }
    }

    /// Legge in un thread i transcript della finestra, una volta per ogni percentuale nuova.
    fn prompt_quota_scan(&mut self, resets_at: i64, percent: f64) {
        let key = (resets_at, percent.to_bits());
        if self.prompt.cost.scanning || self.prompt.cost.requested == Some(key) || percent <= 0.0 {
            return;
        }
        let Some(start) = window_start(resets_at, usage::unix_now()) else { return };
        let Some(projects) = usage::claude_projects_dir() else { return };
        let (cache, out, waker) = (self.prompt.cost.cache.clone(), self.prompt.cost.scanned.clone(), self.win.waker());
        let spawned = std::thread::Builder::new().name("prompt-quota".into()).spawn(move || {
            let weight = prompt_quota::scan_window(&projects, start, &mut cache.lock().unwrap_or_else(|e| e.into_inner()));
            *out.lock().unwrap_or_else(|e| e.into_inner()) = Some((key, weight));
            waker.wake(Wake::Usage);
        });
        if spawned.is_ok() {
            self.prompt.cost.requested = Some(key);
            self.prompt.cost.scanning = true;
        }
    }

    /// Costo di un prompt di `tokens` token verso la destinazione; `None` se non si può stimare.
    pub(super) fn prompt_cost(&self, tokens: u64) -> Option<Cost> {
        self.prompt_estimate(tokens)?.ok()
    }

    /// Stima o motivo per cui manca; `None` senza destinazione o senza testo.
    fn prompt_estimate(&self, tokens: u64) -> Option<Result<Cost, NoEstimate>> {
        let dest = self.prompt.destination?;
        if tokens == 0 {
            return None;
        }
        Some(self.prompt_estimate_for(dest, tokens))
    }

    /// Costo stimato di un messaggio di `tokens` token inviato dalla chat `dest` (`None` senza
    /// testo o senza stima disponibile).
    pub(super) fn chat_message_cost(&self, dest: PaneId, tokens: u64) -> Option<Cost> {
        (tokens > 0).then(|| self.prompt_estimate_for(dest, tokens)).and_then(Result::ok)
    }

    /// Il controllo dei limiti di ogni messaggio dalla chat (invio, «Invia ora», messaggio in
    /// coda riscritto, testo per un delegato): `text` va nella conversazione `id`, al posto del
    /// messaggio in coda `replacing`. `None` se l'utente rinuncia; altrimenti il costo da passare
    /// a [`Self::prompt_budget_record`].
    pub(super) fn chat_budget_gate(&mut self, id: PaneId, text: &str, replacing: Option<&str>) -> Option<Option<Cost>> {
        let approved = replacing.is_some_and(|m| self.prompt.cost.budgets.get(&id).is_some_and(|(l, _)| l.approved(m, text)));
        if approved {
            return Some(None);
        }
        let cost = self.chat_message_cost(id, self.prompt_text_tokens(id, text));
        self.prompt_budget_allows_replacing(id, cost.as_ref(), replacing).then_some(cost)
    }

    /// Stima per la chat `dest`: token, costo nella moneta dell'agente (compresa la rilettura
    /// del contesto dalla cache), agente, modello e contesto della conversazione; il motivo se
    /// la stima manca. `None` senza testo.
    pub(super) fn chat_cost_label(&self, dest: PaneId, tokens: u64) -> Option<String> {
        if tokens == 0 {
            return None;
        }
        let (agent, model, context) = self.prompt_chat_identity(dest)?;
        let l = lang();
        Some(match self.prompt_estimate_for(dest, tokens) {
            Ok(cost) => {
                let mut s = chat_load_text(tokens, context, l);
                s.push_str(" · ");
                s.push_str(&cost_text(&cost, l));
                if cost.currency == Currency::FiveHourPercent
                    && let Some(used) = self
                        .prompt_chat_usage(dest)
                        .and_then(|o| o)
                        .and_then(|(_, snap)| snap.primary.map(|l| l.used_percent))
                {
                    s.push_str(&fill(" (consumato {}%)", &[&number(used.round(), l)]));
                }
                s.push_str(" · ");
                s.push_str(&agent);
                if !model.is_empty() {
                    s.push_str(" · ");
                    s.push_str(&model);
                }
                self.append_session_suffix(dest, &mut s);
                s
            }
            Err(why) => tr(why.text()).to_string(),
        })
    }

    fn prompt_estimate_for(&self, dest: PaneId, tokens: u64) -> Result<Cost, NoEstimate> {
        // Una conversazione dice da sé il suo consumo; di un terminale lo si sa solo con il focus.
        let (agent, snap) = match self.prompt_chat_usage(dest) {
            Some(chat) => chat.ok_or(NoEstimate::UsageNotRead)?,
            None => {
                let focused = self.tabs.get(self.active).is_some_and(|t| t.layout.focus == dest);
                let agent = focused.then(|| self.usage_target()).flatten().map(|t| t.agent);
                let snap = self.usage.snapshot();
                check_source(self.config.usage_bar, focused, agent.is_some(), snap.is_some())?;
                let (Some(agent), Some(snap)) = (agent, snap) else { return Err(NoEstimate::UsageNotRead) };
                (agent, snap)
            }
        };
        let api = || {
            usage::claude_price(&snap.model)
                .map(|p| Tariff::Api { rates: ApiRates::new(p.input, p.cache_read) })
                .ok_or(NoEstimate::UnknownPrice)
        };
        let quota = |plan: Plan| {
            match self.prompt.cost.store.as_ref().and_then(|s| s.estimate(plan)) {
                Some(ratio) => Ok(Tariff::Subscription { cache_read_ratio: prompt_quota::cache_ratio(&snap.model), ratio }),
                None => {
                    let limit = snap.primary.as_ref().map(|l| (l.used_percent, l.resets_at));
                    Err(missing_ratio(plan, limit, usage::unix_now(), self.prompt.cost.scanning))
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

    /// Testo del costo per la barra delle azioni (o il motivo per cui manca), con lo speso della
    /// sessione se c'è un limite.
    pub(super) fn prompt_cost_label(&self, tokens: u64) -> Option<String> {
        let cost = match self.prompt_estimate(tokens)? {
            Ok(cost) => cost,
            Err(why) => return Some(tr(why.text()).to_string()),
        };
        let mut s = cost_text(&cost, lang());
        if cost.currency == Currency::FiveHourPercent
            && let Some(used) = match self.prompt.destination.and_then(|d| self.prompt_chat_usage(d)) {
                Some(chat) => chat.map(|(_, s)| s),
                None => self.usage.snapshot(),
            }
            .and_then(|s| s.primary.map(|l| l.used_percent))
        {
            s.push_str(&fill(" (consumato {}%)", &[&number(used.round(), lang())]));
        }
        if let Some(dest) = self.prompt.destination {
            self.append_session_suffix(dest, &mut s);
        }
        Some(s)
    }

    /// Aggiunge lo speso della sessione rispetto al limite del workspace, se c'è.
    fn append_session_suffix(&self, dest: PaneId, s: &mut String) {
        let Some(max) = self.tabs.get(self.active).and_then(|t| t.settings.budget.session_limit()) else { return };
        let spent = self.prompt.cost.budgets.get(&dest).map_or(0.0, |(b, _)| b.spent());
        s.push_str(" · ");
        s.push_str(&fill("sessione {} di {}", &[&number(spent, lang()), &number(max, lang())]));
    }

    /// Controllo dei limiti prima dell'invio: sopra un limite chiede «Invia comunque».
    pub(super) fn prompt_budget_allows(&mut self, dest: PaneId, cost: Option<&Cost>) -> bool {
        self.prompt_budget_allows_replacing(dest, cost, None)
    }

    fn prompt_budget_allows_replacing(&mut self, dest: PaneId, cost: Option<&Cost>, replacing: Option<&str>) -> bool {
        match self.prompt_budget_alert(dest, cost, replacing) {
            Some(lines) => self.prompt_budget_confirm(&lines),
            None => true,
        }
    }

    /// Più destinazioni (#181): una sola domanda, con ogni destinazione sopra il limite e il
    /// totale stimato dell'invio.
    pub(super) fn prompt_budget_allows_all(&mut self, costs: &[(PaneId, Option<Cost>)]) -> bool {
        let mut lines = Vec::new();
        for (dest, cost) in costs {
            if let Some(alert) = self.prompt_budget_alert(*dest, cost.as_ref(), None) {
                lines.push(format!("«{}»", self.pane_name(*dest)));
                lines.extend(alert);
            }
        }
        if lines.is_empty() {
            return true;
        }
        if let Some(total) = total_cost(costs.iter().filter_map(|(_, c)| c.as_ref())) {
            lines.push(fill("Costo totale stimato: {}.", &[&cost_text(&total, lang())]));
        }
        self.prompt_budget_confirm(&lines)
    }

    /// Le righe dell'avviso, se il prompt supera un limite del workspace.
    fn prompt_budget_alert(&mut self, dest: PaneId, cost: Option<&Cost>, replacing: Option<&str>) -> Option<Vec<String>> {
        let limits = self.tabs.get(self.active).map(|t| t.settings.budget)?;
        // In una conversazione il contatore della sessione riparte solo con `/new`, non quando
        // cambia il totale del consumo del terminale.
        let total = if self.prompt_is_chat(dest) { 0 } else { self.usage.snapshot().map_or(0, |s| s.total()) };
        let (budget, _) = self.prompt.cost.budgets.entry(dest).or_insert_with(|| (SessionLedger::new(limits), total));
        budget.set_limits(limits);
        let BudgetCheck::Block(alert) = budget.check(cost.map(|c| c.amount), replacing) else { return None };
        let l = lang();
        let mut lines = vec![fill("Costo stimato: {}.", &[&cost.map(|c| cost_text(c, l)).unwrap_or_default()])];
        if let Some(max) = alert.prompt_limit {
            lines.push(fill("Supera il limite per prompt del workspace ({}).", &[&number(max, l)]));
        }
        if let Some(max) = alert.session_limit {
            lines.push(fill("Con {} già spesi supera il limite per sessione ({}).", &[&number(alert.spent, l), &number(max, l)]));
        }
        Some(lines)
    }

    fn prompt_budget_confirm(&mut self, lines: &[String]) -> bool {
        let t = self.theme;
        let colors = PromptColors { bg: t.mantle, fg: t.fg, muted: t.muted, field: t.surface, accent: t.accent, warn: t.warn, err: t.err };
        self.win.confirm(tr("Limite di costo superato"), &lines.join("\n"), tr("Invia comunque"), colors)
    }

    /// Messaggio partito o in coda: il costo stimato entra nello speso della sessione e, se `text`
    /// aspetta nella coda di una conversazione, resta approvato.
    pub(super) fn prompt_budget_record(&mut self, dest: PaneId, cost: Option<&Cost>, replacing: Option<&str>, text: &str) {
        let queued = self
            .panes
            .get(&dest)
            .and_then(PaneState::chat)
            .and_then(|c| queued_id(c.conversation.queue().iter().map(|q| (q.message.id.as_str(), q.message.text.as_str())), replacing, text));
        if let Some((ledger, _)) = self.prompt.cost.budgets.get_mut(&dest) {
            ledger.sent(cost.map(|c| c.amount), replacing, queued.as_deref().map(|id| (id, text)));
        }
    }

    /// Un messaggio tolto dalla coda non è più speso.
    pub(super) fn prompt_budget_removed(&mut self, dest: PaneId, id: &str) {
        if let Some((ledger, _)) = self.prompt.cost.budgets.get_mut(&dest) {
            ledger.removed(id);
        }
    }

    /// Nuova sessione nella conversazione (`/new`): il contatore di spesa riparte da zero.
    pub(super) fn prompt_budget_reset(&mut self, dest: PaneId) {
        if let Some((b, _)) = self.prompt.cost.budgets.get_mut(&dest) {
            b.reset_session();
        }
    }
}

/// Id del messaggio in coda in cui è finito `text`: quello riscritto, se è ancora lì, altrimenti
/// l'ultimo con lo stesso testo.
fn queued_id<'a>(queue: impl Iterator<Item = (&'a str, &'a str)>, replacing: Option<&str>, text: &str) -> Option<String> {
    let same: Vec<&str> = queue.filter(|(_, t)| *t == text).map(|(id, _)| id).collect();
    same.iter().find(|id| Some(**id) == replacing).or(same.last()).map(|id| id.to_string())
}

/// Somma delle stime, se sono tutte nella stessa moneta.
fn total_cost<'a>(costs: impl Iterator<Item = &'a Cost>) -> Option<Cost> {
    let mut costs = costs.cloned();
    let mut total = costs.next()?;
    for c in costs {
        if c.currency != total.currency {
            return None;
        }
        total.low += c.low;
        total.high += c.high;
        total.amount += c.amount;
    }
    Some(total)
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
                tr("meno dello 0,1% del limite di 5 ore").to_string()
            } else {
                fill("{}-{}% del limite di 5 ore", &[&one(c.low), &one(c.high)])
            }
        }
        Currency::Usd => fill("circa {} $", &[&number(c.amount, l)]),
        Currency::PremiumRequests => tr("1 richiesta premium per il moltiplicatore del modello").to_string(),
        Currency::ProviderTokens(_) => fill("circa {} token di input", &[&number(c.amount.round(), l)]),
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

    #[test]
    fn chat_queued_message_is_found_after_the_send() {
        let queue = [("a", "uno"), ("b", "due"), ("c", "uno")];
        let find = |replacing, text| queued_id(queue.into_iter(), replacing, text);
        assert_eq!(find(None, "uno").as_deref(), Some("c"));
        assert_eq!(find(Some("a"), "uno").as_deref(), Some("a"));
        assert_eq!(find(None, "tre"), None, "partito subito");
    }

    #[test]
    fn total_adds_only_the_same_currency() {
        let usd = |a: f64| Cost { currency: Currency::Usd, low: a, high: a, amount: a };
        let premium = Cost { currency: Currency::PremiumRequests, low: 1.0, high: 1.0, amount: 1.0 };
        let (a, b) = (usd(1.0), usd(2.0));
        assert_eq!(total_cost([&a, &b].into_iter()), Some(usd(3.0)));
        assert_eq!(total_cost([&a, &premium].into_iter()), None);
        assert_eq!(total_cost([].into_iter()), None);
    }

    #[test]
    fn numbers_follow_the_language() {
        assert_eq!(number(0.0125, Lang::It), "0,013");
        assert_eq!(number(2.0, Lang::En), "2");
        assert_eq!(number(0.0, Lang::It), "0");
        assert_eq!(number(1500.0, Lang::En), "1500");
    }

    #[test]
    fn chat_load_shows_prompt_tokens_and_cache_context() {
        assert_eq!(chat_load_text(380, 120_000, Lang::It), "380 token (contesto 120k dalla cache)");
        assert_eq!(chat_load_text(380, 120_000, Lang::En), "380 tokens (120k context from cache)");
    }
}
