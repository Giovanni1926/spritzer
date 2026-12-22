//! Finestra del prompt: costo stimato dell'invio nella moneta dell'agente (#157) e limiti di costo
//! del workspace (#186).
//!
//! I dati del consumo sono quelli della barra, che segue il pane con il focus: se la destinazione
//! è un altro pane non c'è stima, e senza stima non c'è blocco. Con un abbonamento il rapporto fra
//! percentuale del limite di 5 ore e token si ricava dalle variazioni osservate mentre Spritzer è
//! aperto, quindi la stima compare dopo la prima variazione.

use super::App;
use crate::boundary::platform::window::PromptColors;
use crate::boundary::system::usage;
use crate::entity::i18n::{Lang, fill, lang, tr};
use crate::entity::layout::PaneId;
use crate::entity::prompt::budget::{BudgetCheck, PromptBudget};
use crate::entity::prompt::estimate::{
    ApiRates, Cost, Currency, DEFAULT_CACHE_READ_RATIO, PromptLoad, QuotaHistory, QuotaSample, Tariff, estimate, opencode_currency,
};
use std::collections::HashMap;

/// Lettura del limite di 5 ore da cui si misura la prossima variazione.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Reading {
    pane: PaneId,
    percent: f64,
    /// Token della sessione in equivalenti di input.
    weight: f64,
}

#[derive(Default)]
pub(super) struct CostState {
    last: Option<Reading>,
    claude: QuotaHistory,
    codex: QuotaHistory,
    /// Speso stimato per pane, con i token della sessione all'ultima lettura (se calano la
    /// sessione è nuova e il contatore riparte).
    budgets: HashMap<PaneId, (PromptBudget, u64)>,
}

impl App {
    /// Consumo aggiornato: impara il rapporto percentuale/token e azzera lo speso a sessione nuova.
    pub(super) fn prompt_usage_changed(&mut self) {
        let Some(target) = self.usage_target() else { return };
        let Some(snap) = self.usage.snapshot() else { return };
        let pane = self.tabs[self.active].layout.focus;
        if let Some((budget, total)) = self.prompt.cost.budgets.get_mut(&pane) {
            if snap.total() < *total {
                budget.reset_session();
            }
            *total = snap.total();
        }
        let history = match target.agent {
            usage::Agent::Claude => &mut self.prompt.cost.claude,
            usage::Agent::Codex => &mut self.prompt.cost.codex,
            _ => return,
        };
        let Some(limit) = &snap.primary else { return };
        let now = Reading { pane, percent: limit.used_percent, weight: weight(&snap) };
        if let Some(sample) = observe(&mut self.prompt.cost.last, now) {
            history.push(sample);
        }
    }

    /// Costo di un prompt di `tokens` token verso la destinazione; `None` se non si può stimare.
    pub(super) fn prompt_cost(&self, tokens: u64) -> Option<Cost> {
        let dest = self.prompt.destination?;
        if self.tabs.get(self.active)?.layout.focus != dest || tokens == 0 {
            return None;
        }
        let agent = self.usage_target()?.agent;
        let snap = self.usage.snapshot()?;
        let api = || usage::claude_price(&snap.model).map(|p| Tariff::Api { rates: ApiRates::new(p.input, p.cache_read) });
        let quota = |h: &QuotaHistory| {
            h.estimate().map(|ratio| Tariff::Subscription { cache_read_ratio: cache_ratio(&snap.model), ratio })
        };
        let tariff = match agent {
            usage::Agent::Claude if self.config.claude_plan_effective() == "api" => api(),
            usage::Agent::Claude => quota(&self.prompt.cost.claude),
            usage::Agent::Codex if self.config.codex_plan == "api" => None,
            usage::Agent::Codex => quota(&self.prompt.cost.codex),
            usage::Agent::Copilot => Some(Tariff::Premium { multiplier: 1.0 }),
            usage::Agent::OpenCode => match opencode_currency(&snap.model) {
                Currency::ProviderTokens(provider) => {
                    Some(Tariff::ProviderTokens { provider, cache_read_ratio: DEFAULT_CACHE_READ_RATIO })
                }
                _ => api(),
            },
        }?;
        estimate(&PromptLoad::new(tokens, snap.context_tokens), &tariff)
    }

    /// Testo del costo per la barra delle azioni, con lo speso della sessione se c'è un limite.
    pub(super) fn prompt_cost_label(&self, tokens: u64) -> Option<String> {
        let cost = self.prompt_cost(tokens)?;
        let mut s = cost_text(&cost, lang());
        if cost.currency == Currency::FiveHourPercent
            && let Some(used) = self.usage.snapshot().and_then(|s| s.primary.map(|l| l.used_percent))
        {
            s.push_str(&fill(" (consumato {}%)", &[&number(used.round(), lang())]));
        }
        let limits = self.tabs.get(self.active)?.settings.budget;
        if let Some(max) = limits.session_limit() {
            let spent = self.prompt.destination.and_then(|d| self.prompt.cost.budgets.get(&d)).map_or(0.0, |(b, _)| b.spent());
            s.push_str(" · ");
            s.push_str(&fill("sessione {} di {}", &[&number(spent, lang()), &number(max, lang())]));
        }
        Some(s)
    }

    /// Controllo dei limiti prima dell'invio: sopra un limite chiede «Invia comunque».
    pub(super) fn prompt_budget_allows(&mut self, dest: PaneId, cost: Option<&Cost>) -> bool {
        let Some(limits) = self.tabs.get(self.active).map(|t| t.settings.budget) else { return true };
        let total = self.usage.snapshot().map_or(0, |s| s.total());
        let (budget, _) = self.prompt.cost.budgets.entry(dest).or_insert_with(|| (PromptBudget::new(limits), total));
        budget.set_limits(limits);
        let BudgetCheck::Block(alert) = budget.check(cost.map(|c| c.amount)) else { return true };
        let l = lang();
        let mut lines = vec![fill("Costo stimato: {}.", &[&cost.map(|c| cost_text(c, l)).unwrap_or_default()])];
        if let Some(max) = alert.prompt_limit {
            lines.push(fill("Supera il limite per prompt del workspace ({}).", &[&number(max, l)]));
        }
        if let Some(max) = alert.session_limit {
            lines.push(fill("Con {} già spesi supera il limite per sessione ({}).", &[&number(alert.spent, l), &number(max, l)]));
        }
        let t = self.theme;
        let colors = PromptColors { bg: t.mantle, fg: t.fg, muted: t.muted, field: t.surface, accent: t.accent, warn: t.warn, err: t.err };
        self.win.confirm(tr("Limite di costo superato"), &lines.join("\n"), tr("Invia comunque"), colors)
    }

    /// Prompt partito (o in coda): il costo stimato entra nello speso della sessione.
    pub(super) fn prompt_budget_record(&mut self, dest: PaneId, cost: Option<&Cost>) {
        if let (Some((b, _)), Some(c)) = (self.prompt.cost.budgets.get_mut(&dest), cost) {
            b.record(c.amount);
        }
    }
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

fn cache_ratio(model: &str) -> f64 {
    usage::claude_price(model).map_or(DEFAULT_CACHE_READ_RATIO, |p| ApiRates::new(p.input, p.cache_read).cache_read_ratio())
}

/// Token della sessione in equivalenti di input, con i rapporti di prezzo del listino.
fn weight(s: &usage::Snapshot) -> f64 {
    let output = usage::claude_price(&s.model).filter(|p| p.input > 0.0).map_or(5.0, |p| p.output / p.input);
    s.input as f64 + s.cache_write as f64 * 1.25 + s.cache_read as f64 * cache_ratio(&s.model) + s.output as f64 * output
}

/// Numero con al massimo tre cifre decimali, senza zeri in coda.
fn number(v: f64, l: Lang) -> String {
    let mut s = format!("{v:.3}");
    s.truncate(s.trim_end_matches('0').trim_end_matches('.').len());
    if l == Lang::En { s } else { s.replace('.', ",") }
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
    fn numbers_follow_the_language() {
        assert_eq!(number(0.0125, Lang::It), "0,013");
        assert_eq!(number(2.0, Lang::En), "2");
        assert_eq!(number(0.0, Lang::It), "0");
        assert_eq!(number(1500.0, Lang::En), "1500");
    }
}
