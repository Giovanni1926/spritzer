//! Costo di un prompt nella moneta dell'agente di destinazione (I-22).
//!
//! Il costo di un prompt non si legge solo in token: con un abbonamento a Claude Code o Codex
//! vale una percentuale del limite di 5 ore, con una chiave API vale dollari, con GitHub Copilot
//! CLI vale richieste premium, con opencode dipende dal provider configurato. Comprende anche la
//! rilettura del contesto della sessione dalla cache, che con un contesto grande pesa più del
//! testo del prompt. Il rapporto fra la variazione della percentuale del limite e i token
//! consumati si stima dallo storico delle osservazioni, con un intervallo di previsione.
//!
//! Tutto è logica pura, indipendente da piattaforma e interfaccia: i boundary leggono i dati
//! (statusLine, rollout, eventi di consumo, database di opencode) e l'interfaccia mostra il
//! risultato.

use std::fmt;

/// Agente che riceve il prompt.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Agent {
    ClaudeCode,
    Codex,
    CopilotCli,
    OpenCode,
}

/// Moneta in cui si legge il costo del prompt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Currency {
    /// Percentuale del limite di 5 ore dell'abbonamento (Claude Code, Codex).
    FiveHourPercent,
    /// Dollari USA (chiave API o provider a consumo).
    Usd,
    /// Richieste premium (GitHub Copilot CLI).
    PremiumRequests,
    /// Token equivalenti del provider (opencode con provider gratuito o locale).
    ProviderTokens(String),
}

impl fmt::Display for Currency {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Currency::FiveHourPercent => write!(f, "%"),
            Currency::Usd => write!(f, "$"),
            Currency::PremiumRequests => write!(f, "premium"),
            Currency::ProviderTokens(p) => write!(f, "token ({p})"),
        }
    }
}

/// Moneta con cui si paga l'agente. `api_key` distingue l'abbonamento dalla chiave API per
/// Claude Code e Codex; per opencode conta il provider del modello (`provider/id`).
pub fn currency(agent: Agent, api_key: bool, model: &str) -> Currency {
    match agent {
        Agent::ClaudeCode | Agent::Codex if api_key => Currency::Usd,
        Agent::ClaudeCode | Agent::Codex => Currency::FiveHourPercent,
        Agent::CopilotCli => Currency::PremiumRequests,
        Agent::OpenCode => opencode_currency(model),
    }
}

/// Moneta di opencode secondo il provider del modello: i provider a consumo e il database
/// locale di opencode (che salva il costo in dollari) pagano in dollari; i provider locali o
/// gratuiti si leggono in token.
pub fn opencode_currency(model: &str) -> Currency {
    let m = model.trim().to_ascii_lowercase();
    let provider = m.split('/').next().unwrap_or("").trim();
    let local = matches!(provider, "local" | "ollama" | "lmstudio" | "llamacpp" | "free");
    if local || provider.contains("free") || m.contains("free") {
        let name = if provider.is_empty() { "opencode" } else { provider };
        Currency::ProviderTokens(name.to_string())
    } else {
        Currency::Usd
    }
}

/// Rapporto di prezzo predefinito della rilettura del contesto dalla cache rispetto all'input
/// (0,1: la cache si paga circa un decimo dell'input).
pub const DEFAULT_CACHE_READ_RATIO: f64 = 0.10;

/// Peso di un prompt: il testo nuovo più il contesto della sessione riletto dalla cache.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PromptLoad {
    /// Token del testo del prompt (input nuovo, a peso pieno).
    pub prompt_tokens: u64,
    /// Token del contesto della sessione riletto dalla cache per inviare il prompt.
    pub cache_read_tokens: u64,
}

impl PromptLoad {
    /// Un prompt di `prompt_tokens` token inviato su un contesto di `context_tokens` token.
    pub const fn new(prompt_tokens: u64, context_tokens: u64) -> Self {
        Self {
            prompt_tokens,
            cache_read_tokens: context_tokens,
        }
    }

    /// Peso in token equivalenti di input: il prompt a peso pieno, la rilettura del contesto
    /// al rapporto di prezzo della cache (limitato fra 0 e 1).
    pub fn input_equivalent(&self, cache_read_ratio: f64) -> f64 {
        let ratio = if cache_read_ratio.is_finite() {
            cache_read_ratio.clamp(0.0, 1.0)
        } else {
            DEFAULT_CACHE_READ_RATIO
        };
        self.prompt_tokens as f64 + self.cache_read_tokens as f64 * ratio
    }
}

/// Tariffe API in dollari USA per milione di token.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ApiRates {
    pub input_usd_per_mtok: f64,
    pub cache_read_usd_per_mtok: f64,
}

impl ApiRates {
    pub const fn new(input_usd_per_mtok: f64, cache_read_usd_per_mtok: f64) -> Self {
        Self {
            input_usd_per_mtok,
            cache_read_usd_per_mtok,
        }
    }

    /// Rapporto di prezzo della rilettura cache rispetto all'input, per pesare la quota.
    pub fn cache_read_ratio(&self) -> f64 {
        if self.input_usd_per_mtok.is_finite()
            && self.input_usd_per_mtok > 0.0
            && self.cache_read_usd_per_mtok.is_finite()
        {
            (self.cache_read_usd_per_mtok / self.input_usd_per_mtok).clamp(0.0, 1.0)
        } else {
            DEFAULT_CACHE_READ_RATIO
        }
    }

    /// Costo in dollari del prompt (solo input e rilettura cache); `None` se le tariffe non sono
    /// valide.
    pub fn cost_usd(&self, load: &PromptLoad) -> Option<f64> {
        let (input, cache) = (self.input_usd_per_mtok, self.cache_read_usd_per_mtok);
        if !input.is_finite() || !cache.is_finite() || input < 0.0 || cache < 0.0 {
            return None;
        }
        let usd = (load.prompt_tokens as f64 * input + load.cache_read_tokens as f64 * cache) / 1_000_000.0;
        usd.is_finite().then_some(usd.max(0.0))
    }
}

/// Una coppia dello storico: token consumati fra due letture della percentuale del limite e
/// variazione della percentuale fra le stesse due letture.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct QuotaSample {
    /// Token consumati (in equivalenti di input) fra due letture del limite.
    pub tokens: f64,
    /// Variazione della percentuale del limite di 5 ore fra le stesse due letture.
    pub delta_percent: f64,
}

impl QuotaSample {
    pub const fn new(tokens: f64, delta_percent: f64) -> Self {
        Self {
            tokens,
            delta_percent,
        }
    }

    /// Campione ricavato da una richiesta appena inviata: `delta_percent` è la variazione
    /// osservata nella statusLine, i token vengono dal carico del prompt.
    pub fn from_load(load: &PromptLoad, cache_read_ratio: f64, delta_percent: f64) -> Self {
        Self {
            tokens: load.input_equivalent(cache_read_ratio),
            delta_percent,
        }
    }

    fn valid(&self) -> bool {
        self.tokens.is_finite()
            && self.tokens > 0.0
            && self.delta_percent.is_finite()
            && self.delta_percent > 0.0
    }
}

/// Rapporto stimato fra percentuale del limite di 5 ore e token consumati.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct QuotaRatio {
    /// Percentuale per token pesato (stima centrale).
    pub percent_per_token: f64,
    /// Estremo inferiore dell'intervallo di previsione.
    pub low: f64,
    /// Estremo superiore dell'intervallo di previsione.
    pub high: f64,
    /// Campioni validi usati per la stima.
    pub samples: usize,
}

/// Margine relativo minimo dell'intervallo di previsione quando lo storico è piccolo.
const MIN_RELATIVE_MARGIN: f64 = 0.15;

/// Stima il rapporto percentuale/token dallo storico: rapporto fra la somma delle variazioni e
/// la somma dei token (media pesata sui token). I campioni non validi (token non positivi,
/// variazioni nulle o negative, valori non finiti) si scartano. L'intervallo è ±2 deviazioni
/// standard pesate delle proporzioni osservate, con un minimo di ±15% della stima.
pub fn estimate_quota(samples: &[QuotaSample]) -> Option<QuotaRatio> {
    let mut valid = Vec::new();
    let mut total_tokens = 0.0;
    let mut total_percent = 0.0;
    for s in samples {
        if s.valid() {
            valid.push(*s);
            total_tokens += s.tokens;
            total_percent += s.delta_percent;
        }
    }
    if valid.is_empty() || !(total_tokens > 0.0) || !total_percent.is_finite() {
        return None;
    }
    let ratio = total_percent / total_tokens;
    if !ratio.is_finite() || ratio <= 0.0 {
        return None;
    }
    let spread = if valid.len() >= 2 {
        let mut var = 0.0;
        for s in &valid {
            let r = s.delta_percent / s.tokens;
            let d = r - ratio;
            var += s.tokens * d * d;
        }
        (var / total_tokens).max(0.0).sqrt()
    } else {
        0.0
    };
    let margin = (2.0 * spread).max(ratio * MIN_RELATIVE_MARGIN);
    Some(QuotaRatio {
        percent_per_token: ratio,
        low: (ratio - margin).max(0.0),
        high: ratio + margin,
        samples: valid.len(),
    })
}

/// Storico delle osservazioni del limite di 5 ore, da cui stimare il rapporto percentuale/token.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct QuotaHistory {
    samples: Vec<QuotaSample>,
}

impl QuotaHistory {
    pub fn new() -> Self {
        Self::default()
    }

    /// Aggiunge un campione valido; quelli non validi si ignorano.
    pub fn push(&mut self, sample: QuotaSample) {
        if sample.valid() {
            self.samples.push(sample);
        }
    }

    pub fn len(&self) -> usize {
        self.samples.len()
    }

    pub fn is_empty(&self) -> bool {
        self.samples.is_empty()
    }

    pub fn samples(&self) -> &[QuotaSample] {
        &self.samples
    }

    pub fn estimate(&self) -> Option<QuotaRatio> {
        estimate_quota(&self.samples)
    }
}

/// Costo stimato di un prompt, con l'intervallo per le percentuali stimate dallo storico.
#[derive(Clone, Debug, PartialEq)]
pub struct Cost {
    /// Stima centrale (per dollari e richieste premium è il valore esatto).
    pub amount: f64,
    /// Estremo inferiore dell'intervallo (uguale ad `amount` se il costo è esatto).
    pub low: f64,
    /// Estremo superiore dell'intervallo.
    pub high: f64,
    pub currency: Currency,
}

impl Cost {
    fn exact(amount: f64, currency: Currency) -> Self {
        Self {
            amount,
            low: amount,
            high: amount,
            currency,
        }
    }
}

/// Costo in percentuale del limite di 5 ore (abbonamento Claude Code o Codex).
pub fn quota_cost(load: &PromptLoad, cache_read_ratio: f64, ratio: &QuotaRatio) -> Cost {
    let tokens = load.input_equivalent(cache_read_ratio);
    let finite = |v: f64| if v.is_finite() { v.max(0.0) } else { 0.0 };
    let point = finite(ratio.percent_per_token);
    let amount = tokens * point;
    let low = (tokens * finite(ratio.low)).min(amount);
    let high = (tokens * finite(ratio.high)).max(amount);
    Cost {
        amount,
        low,
        high,
        currency: Currency::FiveHourPercent,
    }
}

/// Costo in dollari con una chiave API o un provider a consumo.
pub fn usd_cost(load: &PromptLoad, rates: &ApiRates) -> Option<Cost> {
    rates.cost_usd(load).map(|v| Cost::exact(v, Currency::Usd))
}

/// Costo in richieste premium (GitHub Copilot CLI): una richiesta per prompt volte il
/// moltiplicatore del modello.
pub fn premium_cost(multiplier: f64) -> Option<Cost> {
    (multiplier.is_finite() && multiplier >= 0.0)
        .then(|| Cost::exact(multiplier, Currency::PremiumRequests))
}

/// Costo in token equivalenti del provider (opencode con provider gratuito o locale).
pub fn provider_tokens_cost(load: &PromptLoad, cache_read_ratio: f64, provider: &str) -> Cost {
    Cost::exact(
        load.input_equivalent(cache_read_ratio),
        Currency::ProviderTokens(provider.to_string()),
    )
}

/// Come si paga il prompt, già risolto per l'agente di destinazione.
#[derive(Clone, Debug, PartialEq)]
pub enum Tariff {
    /// Abbonamento con limite di 5 ore: percentuale stimata dallo storico.
    Subscription { cache_read_ratio: f64, ratio: QuotaRatio },
    /// Chiave API a consumo: dollari dalle tariffe per milione di token.
    Api { rates: ApiRates },
    /// GitHub Copilot CLI: richieste premium.
    Premium { multiplier: f64 },
    /// opencode con provider gratuito/locale: token equivalenti del provider.
    ProviderTokens { provider: String, cache_read_ratio: f64 },
}

/// Stima il costo di un prompt con la tariffa risolta; `None` se i dati non bastano (per
/// esempio tariffe API non valide).
pub fn estimate(load: &PromptLoad, tariff: &Tariff) -> Option<Cost> {
    match tariff {
        Tariff::Subscription { cache_read_ratio, ratio } => Some(quota_cost(load, *cache_read_ratio, ratio)),
        Tariff::Api { rates } => usd_cost(load, rates),
        Tariff::Premium { multiplier } => premium_cost(*multiplier),
        Tariff::ProviderTokens { provider, cache_read_ratio } => {
            Some(provider_tokens_cost(load, *cache_read_ratio, provider))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn currency_follows_agent_and_billing() {
        assert_eq!(currency(Agent::ClaudeCode, false, "claude-opus-5-5"), Currency::FiveHourPercent);
        assert_eq!(currency(Agent::ClaudeCode, true, "claude-opus-5-5"), Currency::Usd);
        assert_eq!(currency(Agent::Codex, false, "gpt-5-codex"), Currency::FiveHourPercent);
        assert_eq!(currency(Agent::Codex, true, "gpt-5-codex"), Currency::Usd);
        assert_eq!(currency(Agent::CopilotCli, false, "Claude Sonnet 4.5"), Currency::PremiumRequests);
        assert_eq!(currency(Agent::CopilotCli, true, "Claude Sonnet 4.5"), Currency::PremiumRequests);
        assert_eq!(currency(Agent::OpenCode, false, "anthropic/claude-opus-5-5"), Currency::Usd);
        assert_eq!(currency(Agent::OpenCode, false, "ollama/qwen3"), Currency::ProviderTokens("ollama".into()));
        assert_eq!(currency(Agent::OpenCode, false, "opencode/grok-code-free"), Currency::ProviderTokens("opencode".into()));
        assert_eq!(currency(Agent::OpenCode, false, "gpt-5"), Currency::Usd);
        assert_eq!(opencode_currency("local/llama"), Currency::ProviderTokens("local".into()));
        assert_eq!(opencode_currency("lmstudio/qwen"), Currency::ProviderTokens("lmstudio".into()));
    }

    // I-22.1: abbonamento, sessione a 120.000 token, prompt di 380 token.
    #[test]
    fn subscription_cost_includes_cache_reread() {
        let load = PromptLoad::new(380, 120_000);
        let weight = load.input_equivalent(DEFAULT_CACHE_READ_RATIO);
        // 380 + 120.000 * 0,1 = 12.380 equivalenti di input; la cache pesa 12.000 > 380.
        assert_eq!(weight, 12_380.0);
        assert!(load.cache_read_tokens as f64 * DEFAULT_CACHE_READ_RATIO > load.prompt_tokens as f64);
        assert!(weight > load.prompt_tokens as f64);

        // Storico coerente: 0,001% per token equivalente.
        let history = QuotaHistory {
            samples: vec![
                QuotaSample::new(12_000.0, 12.0),
                QuotaSample::new(15_000.0, 15.0),
                QuotaSample::new(10_000.0, 10.0),
            ],
        };
        let ratio = history.estimate().unwrap();
        assert!((ratio.percent_per_token - 0.001).abs() < 1e-12);
        assert_eq!(ratio.samples, 3);
        let cost = quota_cost(&load, DEFAULT_CACHE_READ_RATIO, &ratio);
        assert_eq!(cost.currency, Currency::FiveHourPercent);
        assert!((cost.amount - 12.38).abs() < 1e-9);
        assert!(cost.low < cost.amount && cost.amount < cost.high);
        assert!((cost.low - 12.38 * 0.85).abs() < 1e-9);
        assert!((cost.high - 12.38 * 1.15).abs() < 1e-9);
    }

    // I-22.2: chiave API, dollari; la quota di prezzo della cache viene dalle tariffe.
    #[test]
    fn api_key_cost_in_dollars() {
        // Claude Opus 5.5: input 4 $/Mtoken, cache read 0,20 $/Mtoken.
        let rates = ApiRates::new(4.0, 0.20);
        assert!((rates.cache_read_ratio() - 0.05).abs() < 1e-12);
        let load = PromptLoad::new(380, 120_000);
        let cost = usd_cost(&load, &rates).unwrap();
        assert_eq!(cost.currency, Currency::Usd);
        // (380 * 4 + 120.000 * 0,20) / 1e6 = 0,02552 $
        assert!((cost.amount - 0.02552).abs() < 1e-12);
        assert_eq!((cost.low, cost.high), (cost.amount, cost.amount));
        // La cache pesa più del testo del prompt anche in dollari.
        assert!(120_000.0 * 0.20 > 380.0 * 4.0);
    }

    // I-22.3: GitHub Copilot CLI, richieste premium (una per prompt per il moltiplicatore).
    #[test]
    fn copilot_cost_in_premium_requests() {
        let cost = premium_cost(1.0).unwrap();
        assert_eq!(cost.currency, Currency::PremiumRequests);
        assert_eq!(cost.amount, 1.0);
        assert_eq!(premium_cost(1.5).unwrap().amount, 1.5);
        assert_eq!(premium_cost(0.0).unwrap().amount, 0.0);
        assert!(premium_cost(-1.0).is_none());
        assert!(premium_cost(f64::NAN).is_none());
        assert!(premium_cost(f64::INFINITY).is_none());
    }

    // I-22.4: la variazione osservata dopo l'invio sta nell'intervallo stimato dallo storico.
    #[test]
    fn observed_percent_change_within_estimated_interval() {
        let load = PromptLoad::new(380, 120_000);
        let history = QuotaHistory {
            samples: vec![
                QuotaSample::new(12_000.0, 12.0),
                QuotaSample::new(15_000.0, 14.7),
                QuotaSample::new(10_000.0, 10.4),
                QuotaSample::new(8_000.0, 8.3),
            ],
        };
        let ratio = history.estimate().unwrap();
        let cost = quota_cost(&load, DEFAULT_CACHE_READ_RATIO, &ratio);
        // Dopo l'invio la statusLine segna +12,4%: sta nell'intervallo previsto.
        let observed = 12.4;
        assert!(
            (cost.low..=cost.high).contains(&observed),
            "osservato {observed} fuori da [{}, {}]",
            cost.low,
            cost.high
        );
        // Un salto molto più grande resta fuori dall'intervallo.
        assert!(!(cost.low..=cost.high).contains(&30.0));
    }

    #[test]
    fn quota_history_filters_invalid_samples() {
        let mut h = QuotaHistory::new();
        assert!(h.is_empty());
        assert!(h.estimate().is_none());
        h.push(QuotaSample::new(0.0, 5.0));
        h.push(QuotaSample::new(1000.0, 0.0));
        h.push(QuotaSample::new(1000.0, -1.0));
        h.push(QuotaSample::new(f64::NAN, 1.0));
        h.push(QuotaSample::new(1000.0, f64::NAN));
        assert!(h.is_empty());
        assert!(h.estimate().is_none());
        h.push(QuotaSample::new(1000.0, 1.0));
        h.push(QuotaSample::new(2000.0, 2.0));
        assert_eq!(h.len(), 2);
        let r = h.estimate().unwrap();
        assert!((r.percent_per_token - 0.001).abs() < 1e-12);
        assert_eq!(r.samples, 2);
        assert!(r.low <= r.percent_per_token && r.percent_per_token <= r.high);
        assert_eq!(estimate_quota(&[]), None);
        assert_eq!(estimate_quota(&[QuotaSample::new(10.0, 0.0)]), None);
    }

    #[test]
    fn noisy_history_widens_interval_but_contains_its_ratios() {
        let samples = [
            QuotaSample::new(10_000.0, 8.0),  // 0,0008
            QuotaSample::new(10_000.0, 12.0), // 0,0012
        ];
        let r = estimate_quota(&samples).unwrap();
        assert!((r.percent_per_token - 0.001).abs() < 1e-12);
        assert!(r.low <= 0.0008 && 0.0012 <= r.high, "intervallo [{}, {}]", r.low, r.high);
        // Più ampio del margine minimo del 15% perché i campioni sono rumorosi.
        assert!(r.high - r.low > 0.001 * 0.30);
    }

    #[test]
    fn load_weights_cache_and_clamps_ratio() {
        let load = PromptLoad::new(400, 10_000);
        assert_eq!(load.input_equivalent(0.0), 400.0);
        assert_eq!(load.input_equivalent(-1.0), 400.0);
        assert_eq!(load.input_equivalent(2.0), 10_400.0);
        assert_eq!(load.input_equivalent(f64::NAN), 1_400.0);
        assert_eq!(PromptLoad::default().input_equivalent(0.1), 0.0);
        let sample = QuotaSample::from_load(&load, 0.1, 2.5);
        assert_eq!(sample.tokens, 1_400.0);
        assert_eq!(sample.delta_percent, 2.5);
    }

    #[test]
    fn invalid_rates_yield_none_or_zero() {
        let load = PromptLoad::new(1000, 0);
        assert!(usd_cost(&load, &ApiRates::new(-1.0, 0.0)).is_none());
        assert!(usd_cost(&load, &ApiRates::new(f64::NAN, 0.1)).is_none());
        assert!(usd_cost(&load, &ApiRates::new(f64::INFINITY, 0.1)).is_none());
        assert_eq!(usd_cost(&load, &ApiRates::new(0.0, 0.0)).unwrap().amount, 0.0);
        // Tariffa valida ma carico nullo.
        assert_eq!(usd_cost(&PromptLoad::default(), &ApiRates::new(4.0, 0.2)).unwrap().amount, 0.0);
        // Rapporto cache con input nullo ricade sul predefinito.
        assert_eq!(ApiRates::new(0.0, 1.0).cache_read_ratio(), DEFAULT_CACHE_READ_RATIO);
    }

    #[test]
    fn tariff_dispatch_covers_every_currency() {
        let load = PromptLoad::new(380, 120_000);
        let ratio = QuotaRatio {
            percent_per_token: 0.001,
            low: 0.00085,
            high: 0.00115,
            samples: 3,
        };
        let sub = estimate(
            &load,
            &Tariff::Subscription {
                cache_read_ratio: DEFAULT_CACHE_READ_RATIO,
                ratio,
            },
        )
        .unwrap();
        assert_eq!(sub.currency, Currency::FiveHourPercent);
        let api = estimate(&load, &Tariff::Api { rates: ApiRates::new(4.0, 0.2) }).unwrap();
        assert_eq!(api.currency, Currency::Usd);
        let prem = estimate(&load, &Tariff::Premium { multiplier: 1.0 }).unwrap();
        assert_eq!(prem.currency, Currency::PremiumRequests);
        let tok = estimate(
            &load,
            &Tariff::ProviderTokens {
                provider: "ollama".into(),
                cache_read_ratio: 0.0,
            },
        )
        .unwrap();
        assert_eq!(tok.currency, Currency::ProviderTokens("ollama".into()));
        assert_eq!(tok.amount, 380.0);
        assert!(estimate(&load, &Tariff::Api { rates: ApiRates::new(-1.0, 0.0) }).is_none());
        assert_eq!(Currency::FiveHourPercent.to_string(), "%");
        assert_eq!(Currency::Usd.to_string(), "$");
        assert_eq!(Currency::ProviderTokens("ollama".into()).to_string(), "token (ollama)");
    }

    #[test]
    fn quota_cost_with_zero_load_or_clamped_ratio() {
        let ratio = QuotaRatio {
            percent_per_token: 0.001,
            low: 0.0005,
            high: 0.002,
            samples: 1,
        };
        let zero = quota_cost(&PromptLoad::default(), 0.1, &ratio);
        assert_eq!((zero.amount, zero.low, zero.high), (0.0, 0.0, 0.0));
        // Un rapporto con estremi incoerenti viene comunque ordinato attorno alla stima.
        let bad = QuotaRatio {
            percent_per_token: 0.001,
            low: 0.002,
            high: 0.0005,
            samples: 1,
        };
        let c = quota_cost(&PromptLoad::new(1000, 0), 0.1, &bad);
        assert_eq!(c.amount, 1.0);
        assert!(c.low <= c.amount && c.amount <= c.high);
    }
}
