//! Statistiche aggregate dei prompt scritti a mano.
//!
//! Qui vive solo la logica pura: riceve i prompt già estratti (testo ridotto a parole e file
//! riconosciuti, impronte del winnowing, token, costo, errori di lint) e restituisce dati
//! aggregati per la scheda «Statistiche» della finestra del prompt. Il testo completo di un
//! prompt non entra mai in questo modulo né esce negli aggregati. Le letture dai transcript, lo
//! storico e l'interfaccia stanno fuori (Entity `prompt::history`, Control `prompt_glue`, UI
//! `prompt_view`).

use std::collections::{BTreeMap, BTreeSet};

/// Finestra del filtro per periodo, in secondi.
pub const PERIOD_7_DAYS_SECS: u64 = 7 * 24 * 60 * 60;
/// Finestra di 30 giorni, in secondi.
pub const PERIOD_30_DAYS_SECS: u64 = 30 * 24 * 60 * 60;
/// Numero minimo di prompt distinti perché un'impronta sia un passaggio ripetuto.
pub const MIN_REPEAT_PROMPTS: usize = 3;
/// Numero minimo di prompt in cui una coppia parola/file deve comparire.
pub const MIN_COOCCURRENCE: usize = 2;

/// Periodo del filtro: ultimi 7 giorni, ultimi 30 giorni o tutto lo storico.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Period {
    Days7,
    Days30,
    All,
}

impl Default for Period {
    fn default() -> Self {
        Period::All
    }
}

impl Period {
    /// Età massima in secondi dei prompt inclusi; `None` per tutto lo storico.
    pub fn max_age_secs(self) -> Option<u64> {
        match self {
            Period::Days7 => Some(PERIOD_7_DAYS_SECS),
            Period::Days30 => Some(PERIOD_30_DAYS_SECS),
            Period::All => None,
        }
    }

    /// Un prompt del momento `at_secs` entra nel periodo se non è più vecchio della finestra.
    /// Un orario nel futuro (orologio spostato) risulta recente e entra.
    pub fn includes(self, at_secs: u64, now_secs: u64) -> bool {
        match self.max_age_secs() {
            None => true,
            Some(max) => now_secs.saturating_sub(at_secs) <= max,
        }
    }
}

/// Filtro della scheda: periodo e agente (nessuno = tutti gli agenti).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StatsFilter {
    pub period: Period,
    pub agent: Option<String>,
}

impl StatsFilter {
    /// Il record entra nel filtro? L'agente si confronta senza maiuscole, ignorando gli spazi.
    pub fn matches(&self, entry: &PromptEntry, now_secs: u64) -> bool {
        if !self.period.includes(entry.at_secs, now_secs) {
            return false;
        }
        match self.agent.as_deref().map(str::trim).filter(|a| !a.is_empty()) {
            None => true,
            Some(agent) => entry.agent.trim().eq_ignore_ascii_case(agent),
        }
    }
}

/// Un prompt scritto a mano come lo ricevono le statistiche.
///
/// I campi derivati dal testo (`words`, `files`, `fingerprints`, `chars`, `lint_errors`) li
/// prepara chi legge lo storico (`prompt::history`): qui non si conserva il prompt intero.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PromptEntry {
    /// Agente che ha ricevuto il prompt (es. `claude`, `codex`, `opencode`, `copilot`).
    pub agent: String,
    /// Modello che ha risposto al prompt; vuoto se non si conosce.
    pub model: String,
    /// Momento del prompt in secondi Unix.
    pub at_secs: u64,
    /// Lunghezza del prompt in caratteri.
    pub chars: u32,
    /// Token del prompt per il modello.
    pub tokens: u64,
    /// Costo del prompt in dollari.
    pub cost_usd: f64,
    /// Etichette degli errori di lint del prompt (senza il testo del prompt).
    pub lint_errors: Vec<String>,
    /// Parole significative del prompt, normalizzate (minuscole).
    pub words: Vec<String>,
    /// File citati nel prompt, con `/` come separatore.
    pub files: Vec<String>,
    /// Impronte del winnowing del prompt, come le produce lo storico.
    pub fingerprints: Vec<u64>,
}

/// Numeri della scheda per un agente.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AgentStats {
    pub agent: String,
    pub prompts: usize,
    pub chars: u64,
    pub avg_chars: f64,
    pub tokens: u64,
    pub avg_tokens: f64,
    pub cost_usd: f64,
    pub avg_cost_usd: f64,
}

/// Rapporto caratteri/token aggregato per modello.
#[derive(Clone, Debug, PartialEq)]
pub struct ModelRatio {
    pub model: String,
    pub prompts: usize,
    pub chars: u64,
    pub tokens: u64,
    pub chars_per_token: f64,
}

/// Un passaggio ripetuto in almeno [`MIN_REPEAT_PROMPTS`] prompt, senza il testo.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RepeatedStep {
    /// Impronta più piccola del gruppo: identifica il passaggio senza mostrarne il testo.
    pub key: u64,
    /// Numero di prompt distinti che lo contengono.
    pub prompts: usize,
    /// Quante impronte del winnowing formano il passaggio.
    pub fingerprints: usize,
}

/// Quanti prompt hanno avuto un certo errore di lint.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LintCount {
    pub error: String,
    pub prompts: usize,
}

/// Una coppia parola/file che compare insieme in più prompt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cooccurrence {
    pub word: String,
    pub file: String,
    pub prompts: usize,
}

/// Tutte le statistiche aggregate della scheda.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PromptStats {
    pub prompts: usize,
    pub chars: u64,
    pub avg_chars: f64,
    pub tokens: u64,
    pub cost_usd: f64,
    pub agents: Vec<AgentStats>,
    pub models: Vec<ModelRatio>,
    pub repeated_steps: Vec<RepeatedStep>,
    pub lint_errors: Vec<LintCount>,
    pub cooccurrences: Vec<Cooccurrence>,
}

impl PromptStats {
    /// Vero quando nessun prompt entra nel filtro (storico vuoto o nessun risultato).
    pub fn is_empty(&self) -> bool {
        self.prompts == 0
    }
}

#[derive(Default)]
struct AgentAcc {
    agent: String,
    prompts: usize,
    chars: u64,
    tokens: u64,
    cost_usd: f64,
}

/// Aggrega i prompt che rispettano il filtro; `now_secs` è il momento del calcolo.
///
/// Un elenco vuoto (o nessun prompt nel periodo/agente scelto) dà statistiche vuote, non un
/// errore: la scheda resta vuota.
pub fn aggregate(entries: &[PromptEntry], filter: &StatsFilter, now_secs: u64) -> PromptStats {
    let kept: Vec<&PromptEntry> = entries.iter().filter(|e| filter.matches(e, now_secs)).collect();
    if kept.is_empty() {
        return PromptStats::default();
    }

    let mut total_chars: u64 = 0;
    let mut total_tokens: u64 = 0;
    let mut total_cost: f64 = 0.0;
    let mut agents: BTreeMap<String, AgentAcc> = BTreeMap::new();
    let mut models: BTreeMap<String, (usize, u64, u64)> = BTreeMap::new();
    let mut lint: BTreeMap<String, usize> = BTreeMap::new();
    let mut cooc: BTreeMap<(String, String), usize> = BTreeMap::new();
    let mut by_fingerprint: BTreeMap<u64, BTreeSet<usize>> = BTreeMap::new();

    for (i, e) in kept.iter().enumerate() {
        let chars = u64::from(e.chars);
        let cost = if e.cost_usd.is_finite() && e.cost_usd > 0.0 { e.cost_usd } else { 0.0 };
        total_chars += chars;
        total_tokens += e.tokens;
        total_cost += cost;

        let agent = e.agent.trim();
        let key = agent.to_lowercase();
        let acc = agents.entry(key).or_insert_with(|| AgentAcc {
            agent: agent.to_string(),
            ..Default::default()
        });
        acc.prompts += 1;
        acc.chars += chars;
        acc.tokens += e.tokens;
        acc.cost_usd += cost;

        let model = e.model.trim();
        if !model.is_empty() && e.tokens > 0 && e.chars > 0 {
            let m = models.entry(model.to_string()).or_insert((0, 0, 0));
            m.0 += 1;
            m.1 += chars;
            m.2 += e.tokens;
        }

        let mut seen_lint = BTreeSet::new();
        for label in &e.lint_errors {
            let label = label.trim();
            if !label.is_empty() && seen_lint.insert(label.to_string()) {
                *lint.entry(label.to_string()).or_insert(0) += 1;
            }
        }

        let mut seen_print = BTreeSet::new();
        for fp in &e.fingerprints {
            if seen_print.insert(*fp) {
                by_fingerprint.entry(*fp).or_default().insert(i);
            }
        }

        let words: BTreeSet<String> = e
            .words
            .iter()
            .map(|w| w.trim().to_lowercase())
            .filter(|w| !w.is_empty())
            .collect();
        let files: BTreeSet<String> = e
            .files
            .iter()
            .map(|f| f.trim().replace('\\', "/"))
            .filter(|f| !f.is_empty())
            .collect();
        if !words.is_empty() && !files.is_empty() {
            for w in &words {
                for f in &files {
                    *cooc.entry((w.clone(), f.clone())).or_insert(0) += 1;
                }
            }
        }
    }

    let mut agent_stats: Vec<AgentStats> = agents
        .into_values()
        .map(|a| {
            let n = a.prompts as f64;
            AgentStats {
                agent: a.agent,
                prompts: a.prompts,
                chars: a.chars,
                avg_chars: a.chars as f64 / n,
                tokens: a.tokens,
                avg_tokens: a.tokens as f64 / n,
                cost_usd: a.cost_usd,
                avg_cost_usd: a.cost_usd / n,
            }
        })
        .collect();
    agent_stats.sort_by(|a, b| b.prompts.cmp(&a.prompts).then(a.agent.cmp(&b.agent)));

    let model_ratios: Vec<ModelRatio> = models
        .into_iter()
        .map(|(model, (prompts, chars, tokens))| ModelRatio {
            model,
            prompts,
            chars,
            tokens,
            chars_per_token: chars as f64 / tokens as f64,
        })
        .collect();

    // Un passaggio ripetuto può lasciare più impronte negli stessi prompt: le impronte con lo
    // stesso insieme di prompt si contano come un solo passaggio.
    let mut groups: BTreeMap<Vec<usize>, Vec<u64>> = BTreeMap::new();
    for (fp, prompt_set) in by_fingerprint {
        if prompt_set.len() >= MIN_REPEAT_PROMPTS {
            groups.entry(prompt_set.into_iter().collect()).or_default().push(fp);
        }
    }
    let mut repeated_steps: Vec<RepeatedStep> = groups
        .into_iter()
        .map(|(set, mut fps)| {
            fps.sort_unstable();
            RepeatedStep { key: fps[0], prompts: set.len(), fingerprints: fps.len() }
        })
        .collect();
    repeated_steps.sort_by(|a, b| b.prompts.cmp(&a.prompts).then(a.key.cmp(&b.key)));

    let mut lint_errors: Vec<LintCount> =
        lint.into_iter().map(|(error, prompts)| LintCount { error, prompts }).collect();
    lint_errors.sort_by(|a, b| b.prompts.cmp(&a.prompts).then(a.error.cmp(&b.error)));

    let mut cooccurrences: Vec<Cooccurrence> = cooc
        .into_iter()
        .filter(|(_, n)| *n >= MIN_COOCCURRENCE)
        .map(|((word, file), prompts)| Cooccurrence { word, file, prompts })
        .collect();
    cooccurrences.sort_by(|a, b| {
        b.prompts.cmp(&a.prompts).then(a.word.cmp(&b.word)).then(a.file.cmp(&b.file))
    });

    let n = kept.len() as f64;
    PromptStats {
        prompts: kept.len(),
        chars: total_chars,
        avg_chars: total_chars as f64 / n,
        tokens: total_tokens,
        cost_usd: total_cost,
        agents: agent_stats,
        models: model_ratios,
        repeated_steps,
        lint_errors,
        cooccurrences,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    fn entry(agent: &str, model: &str, at_secs: u64, chars: u32) -> PromptEntry {
        PromptEntry {
            agent: agent.into(),
            model: model.into(),
            at_secs,
            chars,
            ..Default::default()
        }
    }

    #[test]
    fn empty_history_gives_empty_stats() {
        let s = aggregate(&[], &StatsFilter::default(), 1_000_000);
        assert!(s.is_empty());
        assert_eq!(s.prompts, 0);
        assert_eq!(s.chars, 0);
        assert_eq!(s.avg_chars, 0.0);
        assert_eq!(s.tokens, 0);
        assert_eq!(s.cost_usd, 0.0);
        assert!(s.agents.is_empty());
        assert!(s.models.is_empty());
        assert!(s.repeated_steps.is_empty());
        assert!(s.lint_errors.is_empty());
        assert!(s.cooccurrences.is_empty());
    }

    #[test]
    fn filter_with_no_matches_gives_empty_stats() {
        let entries = vec![entry("claude", "sonnet", 100, 10)];
        let filter = StatsFilter { period: Period::Days7, agent: Some("codex".into()) };
        let s = aggregate(&entries, &filter, 100);
        assert!(s.is_empty());
        assert!(s.agents.is_empty());
    }

    #[test]
    fn aggregates_chars_tokens_and_cost_per_agent() {
        let mut a = entry("claude", "claude-sonnet", 10, 100);
        a.tokens = 40;
        a.cost_usd = 0.30;
        let mut b = entry("claude", "claude-sonnet", 20, 300);
        b.tokens = 60;
        b.cost_usd = 0.10;
        let mut c = entry("codex", "gpt-5", 30, 200);
        c.tokens = 50;
        c.cost_usd = 0.25;

        let s = aggregate(&[a, b, c], &StatsFilter::default(), 100);
        assert_eq!(s.prompts, 3);
        assert_eq!(s.chars, 600);
        assert!(approx(s.avg_chars, 200.0));
        assert_eq!(s.tokens, 150);
        assert!(approx(s.cost_usd, 0.65));

        assert_eq!(s.agents.len(), 2);
        assert_eq!(s.agents[0].agent, "claude");
        assert_eq!(s.agents[0].prompts, 2);
        assert_eq!(s.agents[0].chars, 400);
        assert!(approx(s.agents[0].avg_chars, 200.0));
        assert_eq!(s.agents[0].tokens, 100);
        assert!(approx(s.agents[0].avg_tokens, 50.0));
        assert!(approx(s.agents[0].cost_usd, 0.40));
        assert!(approx(s.agents[0].avg_cost_usd, 0.20));

        assert_eq!(s.agents[1].agent, "codex");
        assert_eq!(s.agents[1].prompts, 1);
        assert_eq!(s.agents[1].tokens, 50);
        assert!(approx(s.agents[1].avg_cost_usd, 0.25));
    }

    #[test]
    fn agent_names_match_without_case_and_merge() {
        let a = entry(" Claude ", "m", 10, 10);
        let b = entry("claude", "m", 20, 30);
        let s = aggregate(&[a, b], &StatsFilter::default(), 100);
        assert_eq!(s.agents.len(), 1);
        assert_eq!(s.agents[0].prompts, 2);
        assert_eq!(s.agents[0].chars, 40);
    }

    #[test]
    fn period_filter_7_30_and_all_include_boundaries() {
        let now = 100 * 86_400;
        let mut old30 = entry("claude", "m", now - PERIOD_30_DAYS_SECS, 10);
        old30.tokens = 1;
        let mut old7 = entry("claude", "m", now - PERIOD_7_DAYS_SECS, 20);
        old7.tokens = 2;
        let mut recent = entry("claude", "m", now - 60, 30);
        recent.tokens = 3;
        // Un orario nel futuro si considera recente.
        let future = entry("claude", "m", now + 500, 40);
        let entries = [old30, old7, recent, future];

        let d7 = aggregate(&entries, &StatsFilter { period: Period::Days7, ..Default::default() }, now);
        assert_eq!(d7.prompts, 3); // old7 al limite, recent, future
        assert_eq!(d7.chars, 90);

        let d30 =
            aggregate(&entries, &StatsFilter { period: Period::Days30, ..Default::default() }, now);
        assert_eq!(d30.prompts, 4);
        assert_eq!(d30.chars, 100);

        let all = aggregate(&entries, &StatsFilter { period: Period::All, ..Default::default() }, now);
        assert_eq!(all.prompts, 4);

        assert!(Period::Days7.includes(now - PERIOD_7_DAYS_SECS, now));
        assert!(!Period::Days7.includes(now - PERIOD_7_DAYS_SECS - 1, now));
        assert!(Period::Days30.includes(now - PERIOD_30_DAYS_SECS, now));
        assert!(!Period::Days30.includes(now - PERIOD_30_DAYS_SECS - 1, now));
    }

    #[test]
    fn agent_filter_combines_with_period() {
        let now = 10 * 86_400;
        let recent_claude = entry("claude", "m", now - 10, 10);
        let old_claude = entry("claude", "m", now - PERIOD_30_DAYS_SECS - 10, 20);
        let recent_codex = entry("codex", "g", now - 10, 30);
        let entries = [recent_claude, old_claude, recent_codex];

        let f = StatsFilter { period: Period::Days7, agent: Some("CLAUDE".into()) };
        let s = aggregate(&entries, &f, now);
        assert_eq!(s.prompts, 1);
        assert_eq!(s.chars, 10);

        let all_claude = StatsFilter { period: Period::All, agent: Some("claude".into()) };
        let s = aggregate(&entries, &all_claude, now);
        assert_eq!(s.prompts, 2);

        let empty_agent = StatsFilter { period: Period::All, agent: Some("  ".into()) };
        let s = aggregate(&entries, &empty_agent, now);
        assert_eq!(s.prompts, 3);
    }

    #[test]
    fn model_ratios_aggregate_chars_over_tokens_and_skip_unknown() {
        let mut a = entry("claude", "sonnet", 1, 210);
        a.tokens = 100;
        let mut b = entry("claude", "sonnet", 2, 190);
        b.tokens = 100;
        let mut c = entry("codex", "gpt", 3, 300);
        c.tokens = 100;
        let mut zero_tokens = entry("claude", "sonnet", 4, 50);
        zero_tokens.tokens = 0;
        let mut no_model = entry("claude", "", 5, 50);
        no_model.tokens = 10;

        let s = aggregate(&[a, b, c, zero_tokens, no_model], &StatsFilter::default(), 10);
        assert_eq!(s.prompts, 5);
        assert_eq!(s.models.len(), 2);
        assert_eq!(s.models[0].model, "gpt");
        assert_eq!(s.models[0].prompts, 1);
        assert!(approx(s.models[0].chars_per_token, 3.0));
        assert_eq!(s.models[1].model, "sonnet");
        assert_eq!(s.models[1].prompts, 2);
        assert_eq!((s.models[1].chars, s.models[1].tokens), (400, 200));
        assert!(approx(s.models[1].chars_per_token, 2.0));
    }

    #[test]
    fn repeated_steps_need_three_prompts_and_group_same_prompt_set() {
        let mut a = entry("claude", "m", 1, 10);
        a.fingerprints = vec![7, 7, 9]; // 7 ripetuto due volte nello stesso prompt conta una volta
        let mut b = entry("claude", "m", 2, 10);
        b.fingerprints = vec![7, 9];
        let mut c = entry("claude", "m", 3, 10);
        c.fingerprints = vec![7, 9, 11];
        let mut d = entry("claude", "m", 4, 10);
        d.fingerprints = vec![11];
        let mut e = entry("claude", "m", 5, 10);
        e.fingerprints = vec![11];

        // 7 e 9 compaiono nei prompt 0,1,2 (stesso insieme => un passaggio); 11 nei prompt 2,3,4.
        let s = aggregate(&[a, b, c, d, e], &StatsFilter::default(), 10);
        assert_eq!(s.repeated_steps.len(), 2);
        assert_eq!(s.repeated_steps[0].prompts, 3);
        assert_eq!(s.repeated_steps[0].fingerprints, 2);
        assert_eq!(s.repeated_steps[0].key, 7);
        assert_eq!(s.repeated_steps[1].key, 11);
        assert_eq!(s.repeated_steps[1].fingerprints, 1);
    }

    #[test]
    fn repeated_step_present_in_two_prompts_only_is_ignored() {
        let mut a = entry("claude", "m", 1, 10);
        a.fingerprints = vec![1, 2, 3];
        let mut b = entry("claude", "m", 2, 10);
        b.fingerprints = vec![1, 2, 3];
        let s = aggregate(&[a, b], &StatsFilter::default(), 10);
        assert!(s.repeated_steps.is_empty());
    }

    #[test]
    fn repeated_steps_respect_filters() {
        let mut a = entry("claude", "m", 1, 10);
        a.fingerprints = vec![5];
        let mut b = entry("codex", "m", 2, 10);
        b.fingerprints = vec![5];
        let mut c = entry("claude", "m", 3, 10);
        c.fingerprints = vec![5];
        let entries = [a, b, c];
        let all = aggregate(&entries, &StatsFilter::default(), 10);
        assert_eq!(all.repeated_steps.len(), 1);
        assert_eq!(all.repeated_steps[0].prompts, 3);

        let claude =
            aggregate(&entries, &StatsFilter { agent: Some("claude".into()), ..Default::default() }, 10);
        assert!(claude.repeated_steps.is_empty());
    }

    #[test]
    fn lint_errors_count_prompts_once_sorted_by_count_then_label() {
        let mut a = entry("claude", "m", 1, 10);
        a.lint_errors = vec!["vaghi".into(), "verifica assente".into(), "vaghi".into(), "  ".into()];
        let mut b = entry("claude", "m", 2, 10);
        b.lint_errors = vec!["vaghi".into(), "forma".into()];
        let c = entry("claude", "m", 3, 10);

        let s = aggregate(&[a, b, c], &StatsFilter::default(), 10);
        assert_eq!(s.lint_errors.len(), 3);
        assert_eq!(s.lint_errors[0], LintCount { error: "vaghi".into(), prompts: 2 });
        // A parità di conteggio l'ordine è alfabetico.
        assert_eq!(s.lint_errors[1], LintCount { error: "forma".into(), prompts: 1 });
        assert_eq!(s.lint_errors[2], LintCount { error: "verifica assente".into(), prompts: 1 });
    }

    #[test]
    fn cooccurrences_between_words_and_files_need_two_prompts() {
        let mut a = entry("claude", "m", 1, 10);
        a.words = vec!["pannello".into(), "Pannello".into(), "consumo".into()];
        a.files = vec!["src/usage.rs".into()];
        let mut b = entry("claude", "m", 2, 10);
        b.words = vec!["pannello".into()];
        b.files = vec![r"src\usage.rs".into(), "src/ui.rs".into()];
        let mut c = entry("claude", "m", 3, 10);
        c.words = vec!["consumo".into()];
        c.files = vec!["src/other.rs".into()];

        let s = aggregate(&[a, b, c], &StatsFilter::default(), 10);
        assert!(s
            .cooccurrences
            .iter()
            .any(|c| c.word == "pannello" && c.file == "src/usage.rs" && c.prompts == 2));
        assert!(!s.cooccurrences.iter().any(|c| c.file == "src/ui.rs"));
        assert!(!s.cooccurrences.iter().any(|c| c.file == "src/other.rs"));
        // Le parole si normalizzano in minuscolo e i separatori dei file in `/`.
        assert!(s.cooccurrences.iter().all(|c| c.word == c.word.to_lowercase()));
        assert!(s.cooccurrences.iter().all(|c| !c.file.contains('\\')));
    }

    #[test]
    fn aggregates_never_contain_prompt_text() {
        let hidden = "parola segretissima che non deve comparire";
        let mut a = entry("claude", "sonnet", 1, hidden.chars().count() as u32);
        a.words = hidden.split_whitespace().map(str::to_string).collect();
        // Nessun file: la parola non può finire nelle co-occorrenze né altrove.
        a.lint_errors = vec!["verifica assente".into()];
        a.fingerprints = vec![42, 42, 43];
        let mut b = entry("claude", "sonnet", 2, 10);
        b.fingerprints = vec![42];
        let mut c = entry("claude", "sonnet", 3, 10);
        c.fingerprints = vec![42];

        let s = aggregate(&[a, b, c], &StatsFilter::default(), 10);
        let dump = format!("{s:?}");
        for word in hidden.split_whitespace() {
            assert!(!dump.contains(word), "il testo del prompt è finito negli aggregati: {word}");
        }
        assert!(s.cooccurrences.is_empty());
        assert!(s.repeated_steps.iter().all(|r| r.key == 42));
    }

    #[test]
    fn invalid_costs_are_ignored() {
        let mut a = entry("claude", "m", 1, 10);
        a.cost_usd = f64::NAN;
        let mut b = entry("claude", "m", 2, 10);
        b.cost_usd = -1.0;
        let mut c = entry("claude", "m", 3, 10);
        c.cost_usd = 0.5;
        let s = aggregate(&[a, b, c], &StatsFilter::default(), 10);
        assert!(approx(s.cost_usd, 0.5));
        assert!(approx(s.agents[0].cost_usd, 0.5));
        assert!(s.cost_usd.is_finite());
    }
}
