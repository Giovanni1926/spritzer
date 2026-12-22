//! Prima stima del rapporto percentuale/token (#157): il consumo della finestra di 5 ore in
//! corso preso dai transcript, lo storico che resta su disco e il motivo quando non c'è stima.
//!
//! Logica pura: la lettura dei transcript e del file sta in `boundary::system::prompt_quota`.

use super::estimate::{QuotaRatio, QuotaSample, estimate_quota};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// Durata della finestra del limite di Claude.
pub const WINDOW_SECS: i64 = 5 * 3600;

/// Variazioni dal vivo tenute nello storico (le più recenti).
pub const MAX_LIVE_SAMPLES: usize = 50;

/// Un messaggio letto da un transcript.
#[derive(Clone, Debug, PartialEq)]
pub struct UsageEntry {
    /// Id del messaggio (o della richiesta): lo stesso messaggio sta su più righe e file.
    pub key: String,
    /// Istante, secondi Unix.
    pub at: i64,
    /// Token in equivalenti di input.
    pub weight: f64,
}

/// Inizio della finestra che si chiude a `resets_at`; `None` se il reset è già passato.
pub fn window_start(resets_at: i64, now: i64) -> Option<i64> {
    (resets_at > now).then(|| resets_at - WINDOW_SECS)
}

/// Token pesati dei messaggi da `start` in poi, ognuno contato una volta: fra le righe ripetute
/// vale la più pesante, quella con i token di uscita definitivi.
pub fn window_weight<'a>(entries: impl IntoIterator<Item = &'a UsageEntry>, start: i64) -> f64 {
    let mut by_key: HashMap<&str, f64> = HashMap::new();
    for e in entries {
        if e.at >= start {
            let w = by_key.entry(e.key.as_str()).or_insert(0.0);
            *w = w.max(e.weight);
        }
    }
    by_key.values().sum()
}

/// Campione dalla finestra in corso; `None` senza consumo o con la percentuale a zero.
pub fn window_sample(weight: f64, percent: f64) -> Option<QuotaSample> {
    (weight.is_finite() && weight > 0.0 && percent.is_finite() && percent > 0.0).then(|| QuotaSample::new(weight, percent))
}

/// Agente di cui si tiene lo storico.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Plan {
    Claude,
    Codex,
}

/// Storico del rapporto, salvato fra un avvio e l'altro.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RatioStore {
    /// Consumo dell'ultima finestra di Claude calcolata dai transcript.
    pub claude_window: Option<QuotaSample>,
    /// Variazioni osservate dal vivo.
    pub claude: Vec<QuotaSample>,
    pub codex: Vec<QuotaSample>,
}

impl RatioStore {
    /// Aggiunge una variazione osservata dal vivo.
    pub fn push_live(&mut self, plan: Plan, sample: QuotaSample) {
        let list = match plan {
            Plan::Claude => &mut self.claude,
            Plan::Codex => &mut self.codex,
        };
        list.push(sample);
        let excess = list.len().saturating_sub(MAX_LIVE_SAMPLES);
        list.drain(..excess);
    }

    /// Rapporto dalla finestra, affinato dalle variazioni dal vivo.
    pub fn estimate(&self, plan: Plan) -> Option<QuotaRatio> {
        let (window, live) = match plan {
            Plan::Claude => (self.claude_window, &self.claude),
            Plan::Codex => (None, &self.codex),
        };
        estimate_quota(&window.into_iter().chain(live.iter().copied()).collect::<Vec<_>>())
    }
}

/// Perché al posto della stima c'è un motivo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoEstimate {
    UsageBarOff,
    NotFocused,
    UnknownAgent,
    UsageNotRead,
    LimitNotRead,
    WindowJustStarted,
    Computing,
    NoUsage,
    NeedsVariation,
    ApiKey,
    UnknownPrice,
}

impl NoEstimate {
    /// Testo italiano, chiave della traduzione.
    pub fn text(self) -> &'static str {
        match self {
            NoEstimate::UsageBarOff => "costo: barra del consumo spenta",
            NoEstimate::NotFocused => "costo: destinazione senza focus",
            NoEstimate::UnknownAgent => "costo: agente non riconosciuto",
            NoEstimate::UsageNotRead => "costo: consumo non ancora letto",
            NoEstimate::LimitNotRead => "costo: limite di 5 ore non letto",
            NoEstimate::WindowJustStarted => "costo: finestra di 5 ore appena iniziata",
            NoEstimate::Computing => "costo: calcolo in corso",
            NoEstimate::NoUsage => "costo: nessun consumo nei transcript",
            NoEstimate::NeedsVariation => "costo: serve una variazione del limite",
            NoEstimate::ApiKey => "costo: non stimato con chiave API",
            NoEstimate::UnknownPrice => "costo: prezzo del modello sconosciuto",
        }
    }
}

/// Ciò che serve prima di stimare: barra accesa, focus sulla destinazione, agente e consumo letti.
pub fn check_source(bar_on: bool, focused: bool, agent: bool, read: bool) -> Result<(), NoEstimate> {
    match (bar_on, focused, agent, read) {
        (false, ..) => Err(NoEstimate::UsageBarOff),
        (_, false, ..) => Err(NoEstimate::NotFocused),
        (_, _, false, _) => Err(NoEstimate::UnknownAgent),
        (_, _, _, false) => Err(NoEstimate::UsageNotRead),
        _ => Ok(()),
    }
}

/// Motivo di un abbonamento senza rapporto. `limit` = percentuale consumata e reset delle 5 ore.
pub fn missing_ratio(plan: Plan, limit: Option<(f64, Option<i64>)>, now: i64, computing: bool) -> NoEstimate {
    let Some((percent, resets_at)) = limit else { return NoEstimate::LimitNotRead };
    if resets_at.is_some_and(|t| t <= now) || (plan == Plan::Claude && resets_at.is_none()) {
        return NoEstimate::LimitNotRead;
    }
    match plan {
        Plan::Codex => NoEstimate::NeedsVariation,
        Plan::Claude if percent <= 0.0 => NoEstimate::WindowJustStarted,
        Plan::Claude if computing => NoEstimate::Computing,
        Plan::Claude => NoEstimate::NoUsage,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(key: &str, at: i64, weight: f64) -> UsageEntry {
        UsageEntry { key: key.into(), at, weight }
    }

    #[test]
    fn window_start_needs_a_future_reset() {
        assert_eq!(window_start(100_000, 90_000), Some(82_000));
        assert_eq!(window_start(90_000, 90_000), None);
        assert_eq!(window_start(80_000, 90_000), None);
    }

    #[test]
    fn window_weight_skips_old_and_counts_messages_once() {
        let e = [entry("a", 100, 10.0), entry("a", 101, 30.0), entry("a", 100, 10.0), entry("b", 200, 5.0), entry("c", 99, 1000.0)];
        assert_eq!(window_weight(&e, 100), 35.0);
    }

    #[test]
    fn window_sample_needs_usage_and_percent() {
        assert_eq!(window_sample(4000.0, 4.0), Some(QuotaSample::new(4000.0, 4.0)));
        assert_eq!(window_sample(4000.0, 0.0), None);
        assert_eq!(window_sample(0.0, 4.0), None);
    }

    #[test]
    fn store_combines_window_and_live_samples() {
        let mut s = RatioStore::default();
        assert_eq!(s.estimate(Plan::Claude), None);
        s.claude_window = window_sample(40_000.0, 40.0);
        assert!((s.estimate(Plan::Claude).unwrap().percent_per_token - 0.001).abs() < 1e-12);
        s.push_live(Plan::Claude, QuotaSample::new(10_000.0, 5.0));
        assert!((s.estimate(Plan::Claude).unwrap().percent_per_token - 45.0 / 50_000.0).abs() < 1e-12);
        assert_eq!(s.estimate(Plan::Codex), None, "la finestra vale solo per Claude");
        for i in 0..(MAX_LIVE_SAMPLES + 5) {
            s.push_live(Plan::Codex, QuotaSample::new(i as f64 + 1.0, 1.0));
        }
        assert_eq!(s.codex.len(), MAX_LIVE_SAMPLES);
        assert_eq!(s.codex[0].tokens, 6.0);
    }

    #[test]
    fn source_reasons() {
        assert_eq!(check_source(false, false, false, false), Err(NoEstimate::UsageBarOff));
        assert_eq!(check_source(true, false, true, true), Err(NoEstimate::NotFocused));
        assert_eq!(check_source(true, true, false, true), Err(NoEstimate::UnknownAgent));
        assert_eq!(check_source(true, true, true, false), Err(NoEstimate::UsageNotRead));
        assert_eq!(check_source(true, true, true, true), Ok(()));
    }

    #[test]
    fn missing_ratio_reasons() {
        let c = |limit, computing| missing_ratio(Plan::Claude, limit, 1000, computing);
        assert_eq!(c(None, false), NoEstimate::LimitNotRead);
        assert_eq!(c(Some((10.0, None)), false), NoEstimate::LimitNotRead);
        assert_eq!(c(Some((10.0, Some(1000))), false), NoEstimate::LimitNotRead, "reset già passato");
        assert_eq!(c(Some((0.0, Some(2000))), true), NoEstimate::WindowJustStarted);
        assert_eq!(c(Some((10.0, Some(2000))), true), NoEstimate::Computing);
        assert_eq!(c(Some((10.0, Some(2000))), false), NoEstimate::NoUsage);
        assert_eq!(missing_ratio(Plan::Codex, Some((10.0, None)), 1000, false), NoEstimate::NeedsVariation);
        assert_eq!(missing_ratio(Plan::Codex, None, 1000, false), NoEstimate::LimitNotRead);
    }
}
