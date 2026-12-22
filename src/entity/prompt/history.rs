//! Percorsi citati nel prompt che non esistono più: nome nuovo o commit di cancellazione.
//!
//! La parte git sta nel Boundary (`src/boundary/system/git.rs`): [`HistoryEntry`] è la voce
//! che arriva dalla cronologia, dalla più recente. Qui si cerca il percorso sparito e si
//! compone la nota; senza voci (o senza git) non c'è nota e resta quella di file non trovato.

use crate::entity::i18n;

/// Una modifica rilevante vista dalla cronologia git: una rinomina o una cancellazione.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HistoryEntry {
    /// Percorso prima della modifica (relativo alla radice del repository, con `/`).
    pub from: String,
    /// Nuovo percorso se rinominato; `None` se cancellato.
    pub to: Option<String>,
    /// Commit che ha fatto la modifica (abbreviato).
    pub commit: String,
}

/// Destino di un percorso che non esiste più.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fate {
    /// Rinominato in `to` nel commit `commit`.
    Renamed { to: String, commit: String },
    /// Cancellato nel commit `commit`.
    Deleted { commit: String },
}

impl Fate {
    /// Nota per l'utente sul percorso `from`.
    pub fn note(&self, from: &str) -> String {
        match self {
            Fate::Renamed { to, commit } => {
                i18n::fill("«{}» non esiste più: rinominato in «{}» nel commit {}.", &[from, to, commit])
            }
            Fate::Deleted { commit } => {
                i18n::fill("«{}» non esiste più: cancellato nel commit {}.", &[from, commit])
            }
        }
    }
}

/// Chiave di confronto di un percorso citato o di git: `/`, senza `./`, minuscola.
fn norm(p: &str) -> String {
    let p = p.trim().replace('\\', "/");
    let p = p.strip_prefix("./").unwrap_or(&p);
    p.trim_end_matches('/').to_lowercase()
}

/// Destino del percorso `path` fra le voci della cronologia (dalla più recente).
/// La prima voce che lo nomina come percorso di partenza vince.
pub fn fate_of(path: &str, entries: &[HistoryEntry]) -> Option<Fate> {
    let want = norm(path);
    if want.is_empty() {
        return None;
    }
    entries.iter().find(|e| norm(&e.from) == want).map(|e| match &e.to {
        Some(to) => Fate::Renamed { to: to.clone(), commit: e.commit.clone() },
        None => Fate::Deleted { commit: e.commit.clone() },
    })
}

/// Nota per il percorso sparito `path`, oppure `None` se la cronologia non lo conosce
/// (in quel caso resta la nota di file non trovato).
pub fn note(path: &str, entries: &[HistoryEntry]) -> Option<String> {
    let fate = fate_of(path, entries)?;
    let shown = path.trim().replace('\\', "/");
    Some(fate.note(&shown))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn renamed(from: &str, to: &str, commit: &str) -> HistoryEntry {
        HistoryEntry { from: from.into(), to: Some(to.into()), commit: commit.into() }
    }

    fn deleted(from: &str, commit: &str) -> HistoryEntry {
        HistoryEntry { from: from.into(), to: None, commit: commit.into() }
    }

    #[test]
    fn renamed_path_names_new_file_and_commit() {
        let entries = [renamed("src/vecchio.rs", "src/nuovo.rs", "abc1234")];
        let fate = fate_of("src/vecchio.rs", &entries).unwrap();
        assert_eq!(fate, Fate::Renamed { to: "src/nuovo.rs".into(), commit: "abc1234".into() });
        let note = note("src/vecchio.rs", &entries).unwrap();
        assert!(note.contains("src/vecchio.rs") && note.contains("src/nuovo.rs") && note.contains("abc1234"), "{note}");
    }

    #[test]
    fn deleted_path_names_commit() {
        let entries = [deleted("src/tolto.rs", "def5678")];
        assert_eq!(fate_of("src/tolto.rs", &entries), Some(Fate::Deleted { commit: "def5678".into() }));
        let note = note("src/tolto.rs", &entries).unwrap();
        assert!(note.contains("src/tolto.rs") && note.contains("def5678"), "{note}");
    }

    #[test]
    fn unknown_path_has_no_note() {
        let entries = [renamed("src/vecchio.rs", "src/nuovo.rs", "abc1234"), deleted("src/tolto.rs", "def5678")];
        assert_eq!(fate_of("src/mai-esistito.rs", &entries), None);
        assert_eq!(note("src/mai-esistito.rs", &entries), None);
        assert_eq!(note("src/vecchio.rs", &[]), None);
        assert_eq!(note("", &entries), None);
    }

    #[test]
    fn paths_are_compared_normalized_and_newest_wins() {
        // Lo stesso nome può essere stato rinominato, ricreato e rinominato di nuovo.
        let entries = [
            renamed("src/a.rs", "src/c.rs", "2222222"),
            renamed("src/a.rs", "src/b.rs", "1111111"),
            deleted("src\\X.TXT", "3333333"),
        ];
        assert_eq!(
            fate_of("src/a.rs", &entries),
            Some(Fate::Renamed { to: "src/c.rs".into(), commit: "2222222".into() })
        );
        assert_eq!(
            fate_of("./src\\A.RS", &entries),
            Some(Fate::Renamed { to: "src/c.rs".into(), commit: "2222222".into() })
        );
        assert_eq!(fate_of("SRC/x.txt", &entries), Some(Fate::Deleted { commit: "3333333".into() }));
        let note = note("src\\X.TXT", &entries).unwrap();
        assert!(note.contains("src/X.TXT") && note.contains("3333333"), "{note}");
    }
}

// ---- Storico dei prompt (#170) ----
//
// Il testo dei prompt non si salva: su disco vanno solo le impronte (e i riferimenti per
// rileggere il transcript quando una nota deve mostrare un passaggio). I lettori dei transcript
// stanno nel boundary (`src/boundary/system/prompt_history.rs`); qui restano le regole:
// normalizzazione delle parole, winnowing, passaggi ripetuti in almeno tre prompt, rapporti
// caratteri/token per modello, co-occorrenze parole/file e correzioni.

use super::stats::PromptEntry;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

/// Parole (token) di una finestra di winnowing.
pub const WINNOW_K: usize = 5;
/// Finestre consecutive fra cui si sceglie l'impronta minima.
pub const WINNOW_W: usize = 4;
/// Numero minimo di prompt distinti perché un passaggio diventi una nota.
pub const MIN_REPEAT_PROMPTS: usize = 3;
/// Soglia minima di casi di correzione/interruzione per usare le etichette.
pub const MIN_CORRECTION_CASES: usize = 30;
/// Numero minimo di prompt in cui una coppia parola/file compare.
pub const MIN_COOCCURRENCE: usize = 2;

/// Etichetta di un prompt ricavata dal prompt successivo o dall'interruzione.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum CorrectionLabel {
    #[default]
    None,
    Correction,
    Interruption,
}

/// Un prompt scritto a mano come lo vede lo storico.
///
/// `text` non viene mai serializzato: si rilegge dal transcript quando una nota lo mostra.
/// Se il transcript è stato cancellato `text` resta `None` ma le impronte bastano ancora a
/// riconoscere il passaggio ripetuto.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PromptRecord {
    #[serde(default)]
    pub workspace: String,
    pub session: String,
    pub agent: String,
    pub transcript: String,
    pub line: u32,
    pub first: bool,
    pub chars: u32,
    #[serde(default)]
    pub model: String,
    #[serde(default)]
    pub files: Vec<String>,
    #[serde(default)]
    pub fingerprints: Vec<u64>,
    #[serde(default)]
    pub label: CorrectionLabel,
    /// Momento del prompt in secondi Unix, se il transcript lo riporta.
    #[serde(default)]
    pub at_secs: u64,
    /// Token stimati del testo del prompt per la famiglia del modello.
    #[serde(default)]
    pub tokens: u64,
    /// Costo stimato del prompt in dollari, se il prezzo del modello è noto.
    #[serde(default)]
    pub cost_usd: f64,
    /// Etichette stabili degli errori di lint del prompt (senza il testo).
    #[serde(default)]
    pub lint_errors: Vec<String>,
    #[serde(skip)]
    pub text: Option<String>,
}

/// Impronta selezionata dal winnowing con l'intervallo di byte nel testo originale.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Winnowed {
    pub hash: u64,
    pub start: usize,
    pub end: usize,
}

/// Un passaggio che compare in almeno tre prompt.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RepeatedPassage {
    /// Numero di prompt distinti che lo contengono.
    pub prompts: usize,
    /// Sessioni dei prompt che lo contengono.
    pub sessions: Vec<String>,
    /// Sessioni di cui il transcript non è più disponibile (testo non mostrato).
    pub missing_sessions: Vec<String>,
    /// Testo letto dal transcript, se almeno uno dei transcript lo contiene ancora.
    pub text: Option<String>,
    /// Impronte del passaggio.
    pub hashes: Vec<u64>,
}

/// Un campione caratteri/token attribuito a un modello.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TokenSample {
    pub model: String,
    pub chars: u64,
    pub tokens: u64,
}

/// Rapporto caratteri/token aggregato per modello.
#[derive(Clone, Debug, PartialEq)]
pub struct ModelRatio {
    pub model: String,
    pub samples: usize,
    pub chars: u64,
    pub tokens: u64,
    pub chars_per_token: f64,
}

/// Una coppia parola/file che compare insieme in più prompt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cooccurrence {
    pub word: String,
    pub file: String,
    pub prompts: usize,
}

/// Conteggio delle correzioni e delle interruzioni etichettate.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CorrectionStats {
    pub total: usize,
    pub corrections: usize,
    pub interruptions: usize,
}

/// Tutto quello che lo storico può dire sui prompt di un workspace.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct HistoryReport {
    pub total_prompts: usize,
    pub first_prompts: usize,
    pub repeated: Vec<RepeatedPassage>,
    pub ratios: Vec<ModelRatio>,
    pub cooccurrences: Vec<Cooccurrence>,
    pub corrections: CorrectionStats,
    /// true solo oltre la soglia di casi: sotto non si fanno previsioni.
    pub corrections_enabled: bool,
}

/// Parole minuscole con inizio e fine in byte nel testo originale.
fn tokenize(text: &str) -> Vec<(usize, usize, String)> {
    let mut out = Vec::new();
    let mut start = None;
    let mut buf = String::new();
    for (i, ch) in text.char_indices() {
        if ch.is_alphanumeric() || ch == '_' {
            if start.is_none() {
                start = Some(i);
            }
            for lc in ch.to_lowercase() {
                buf.push(lc);
            }
        } else if let Some(s) = start.take() {
            out.push((s, i, std::mem::take(&mut buf)));
        }
    }
    if let Some(s) = start {
        out.push((s, text.len(), buf));
    }
    out
}

fn hash_tokens(seq: &[(usize, usize, String)]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for (n, (_, _, word)) in seq.iter().enumerate() {
        if n > 0 {
            h ^= 0x1f;
            h = h.wrapping_mul(0x0000_0100_0000_01b3);
        }
        for b in word.bytes() {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
    h
}

/// Winnowing sulle parole normalizzate (minuscole, senza punteggiatura ripetuta).
/// Restituisce le impronte in ordine di testo con l'intervallo di byte originale.
pub fn winnow(text: &str) -> Vec<Winnowed> {
    let tokens = tokenize(text);
    if tokens.len() < WINNOW_K {
        return Vec::new();
    }
    let hashes: Vec<u64> = (0..=tokens.len() - WINNOW_K)
        .map(|i| hash_tokens(&tokens[i..i + WINNOW_K]))
        .collect();
    let m = hashes.len();
    let w = WINNOW_W.min(m);
    let mut out: Vec<Winnowed> = Vec::new();
    for window_start in 0..=m - w {
        let mut best = window_start;
        for j in window_start..window_start + w {
            if hashes[j] <= hashes[best] {
                best = j;
            }
        }
        let hash = hashes[best];
        if out.last().is_none_or(|x| x.hash != hash) {
            out.push(Winnowed { hash, start: tokens[best].0, end: tokens[best + WINNOW_K - 1].1 });
        }
    }
    out
}

/// Impronte ordinate e senza duplicati, da salvare su disco.
pub fn fingerprints(text: &str) -> Vec<u64> {
    let set: BTreeSet<u64> = winnow(text).into_iter().map(|w| w.hash).collect();
    set.into_iter().collect()
}

/// Passaggi ripetuti in almeno [`MIN_REPEAT_PROMPTS`] prompt distinti.
///
/// Il testo viene preso dai record che lo hanno ancora; le sessioni con `text == None`
/// finiscono in `missing_sessions` e restano comunque contate grazie alle impronte.
pub fn repeated_passages(records: &[PromptRecord]) -> Vec<RepeatedPassage> {
    let mut by_hash: HashMap<u64, BTreeSet<usize>> = HashMap::new();
    for (i, r) in records.iter().enumerate() {
        let mut seen = HashSet::new();
        for &h in &r.fingerprints {
            if seen.insert(h) {
                by_hash.entry(h).or_default().insert(i);
            }
        }
    }
    let hot = |h: u64| by_hash.get(&h).is_some_and(|s| s.len() >= MIN_REPEAT_PROMPTS);
    let mut order: Vec<(u64, usize)> = by_hash
        .iter()
        .filter(|(_, s)| s.len() >= MIN_REPEAT_PROMPTS)
        .map(|(&h, s)| (h, s.len()))
        .collect();
    order.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));

    let mut covered: HashSet<u64> = HashSet::new();
    let mut out = Vec::new();
    for (h, _) in order {
        if covered.contains(&h) {
            continue;
        }
        let participants: Vec<usize> = by_hash[&h].iter().copied().collect();
        let mut text: Option<String> = None;
        let mut run_hashes = vec![h];
        for &i in &participants {
            let Some(t) = records[i].text.as_deref() else { continue };
            let w = winnow(t);
            let Some(pos) = w.iter().position(|x| x.hash == h) else { continue };
            let mut a = pos;
            while a > 0 && hot(w[a - 1].hash) {
                a -= 1;
            }
            let mut b = pos;
            while b + 1 < w.len() && hot(w[b + 1].hash) {
                b += 1;
            }
            run_hashes = w[a..=b].iter().map(|x| x.hash).collect();
            text = Some(t[w[a].start..w[b].end].trim().to_string());
            break;
        }
        if text.is_none() {
            // Senza testo si raggruppano le impronte ripetute negli stessi prompt: è un solo
            // passaggio, non una nota per ogni impronta.
            let same = by_hash[&h].clone();
            let mut grouped: Vec<u64> = by_hash
                .iter()
                .filter(|(_, s)| **s == same)
                .map(|(&k, _)| k)
                .collect();
            grouped.sort_unstable();
            run_hashes = grouped;
        }
        covered.insert(h);
        for rh in &run_hashes {
            if hot(*rh) {
                covered.insert(*rh);
            }
        }
        let mut sessions = BTreeSet::new();
        let mut missing = BTreeSet::new();
        for &i in &participants {
            let r = &records[i];
            sessions.insert(r.session.clone());
            if r.text.is_none() {
                missing.insert(r.session.clone());
            }
        }
        out.push(RepeatedPassage {
            prompts: participants.len(),
            sessions: sessions.into_iter().collect(),
            missing_sessions: missing.into_iter().collect(),
            text,
            hashes: run_hashes,
        });
    }
    out.sort_by(|a, b| b.prompts.cmp(&a.prompts).then(a.sessions.cmp(&b.sessions)));
    out
}

/// Etichetta il prompt precedente guardando il prompt successivo o l'interruzione.
pub fn label_previous(next_prompt: Option<&str>, interrupted: bool) -> CorrectionLabel {
    if interrupted {
        return CorrectionLabel::Interruption;
    }
    if next_prompt.is_some_and(is_correction) {
        return CorrectionLabel::Correction;
    }
    CorrectionLabel::None
}

/// Riconosce l'inizio di un prompt di correzione (italiano e inglese).
pub fn is_correction(text: &str) -> bool {
    let lower = text.trim_start().to_lowercase();
    let t = lower.trim_start_matches(|c: char| !c.is_alphanumeric());
    if t.is_empty() {
        return false;
    }
    if matches!(
        t.trim_end_matches(['!', '?', '.', ',']),
        "no" | "basta" | "stop" | "wait" | "annulla" | "fermati" | "wrong" | "actually" | "undo" | "cancel"
    ) {
        return true;
    }
    const PREFIXES: &[&str] = &[
        "no ",
        "no,",
        "no.",
        "no\n",
        "non ",
        "non è",
        "non va",
        "non funziona",
        "non mi",
        "non ho detto",
        "non intendevo",
        "invece",
        "correggi",
        "corregga",
        "sbagliato",
        "hai sbagliato",
        "intendevo",
        "rifai",
        "ritenta",
        "aspetta",
        "ti ho detto",
        "fix ",
        "fix:",
        "wrong ",
        "actually ",
        "i meant",
        "try again",
        "undo ",
    ];
    PREFIXES.iter().any(|p| t.starts_with(p))
}

/// Un prompt interrotto dall'utente nel transcript.
pub fn is_interruption(text: &str) -> bool {
    let t = text.trim().to_lowercase();
    t.starts_with("[request interrupted by user") || t.contains("request interrupted by user")
}

/// Conteggio delle etichette presenti nei record.
pub fn correction_stats(records: &[PromptRecord]) -> CorrectionStats {
    let mut s = CorrectionStats { total: records.len(), ..Default::default() };
    for r in records {
        match r.label {
            CorrectionLabel::Correction => s.corrections += 1,
            CorrectionLabel::Interruption => s.interruptions += 1,
            CorrectionLabel::None => {}
        }
    }
    s
}

/// Le correzioni si usano solo oltre la soglia di casi (almeno `threshold`).
pub fn corrections_usable(stats: &CorrectionStats, threshold: usize) -> bool {
    stats.corrections + stats.interruptions >= threshold
}

/// Aggrega i campioni caratteri/token per modello.
pub fn model_ratios(samples: &[TokenSample]) -> Vec<ModelRatio> {
    let mut agg: BTreeMap<String, (usize, u64, u64)> = BTreeMap::new();
    for s in samples {
        if s.tokens == 0 || s.chars == 0 || s.model.is_empty() {
            continue;
        }
        let e = agg.entry(s.model.clone()).or_insert((0, 0, 0));
        e.0 += 1;
        e.1 += s.chars;
        e.2 += s.tokens;
    }
    agg.into_iter()
        .map(|(model, (n, chars, tokens))| ModelRatio {
            model,
            samples: n,
            chars,
            tokens,
            chars_per_token: chars as f64 / tokens as f64,
        })
        .collect()
}

const STOPWORDS: &[&str] = &[
    "che", "con", "del", "della", "delle", "dei", "degli", "dello", "per", "tra", "fra", "sul",
    "sulla", "sulle", "sui", "sugli", "nel", "nella", "nelle", "nei", "negli", "nello", "gli",
    "una", "uno", "un'", "sono", "come", "anche", "questo", "questa", "questi", "queste", "quello",
    "quella", "quelli", "quelle", "tutto", "tutti", "tutte", "dopo", "prima", "senza", "molto",
    "poco", "più", "meno", "già", "ancora", "quando", "dove", "cosa", "chi", "cui", "non", "ma",
    "poi", "così", "essere", "avere", "fare", "dire", "andare", "vedere", "the", "and", "for",
    "with", "that", "this", "these", "those", "from", "into", "your", "you", "are", "was", "were",
    "have", "has", "had", "not", "but", "can", "will", "all", "any", "one", "two", "use", "using",
    "please", "make", "sure",
];

/// Parole significative di un prompt (minuscole, lunghe almeno 3, senza parole comuni).
pub fn meaningful_words(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for (_, _, w) in tokenize(text) {
        if w.chars().count() < 3 || STOPWORDS.contains(&w.as_str()) || w.chars().all(|c| c.is_ascii_digit()) {
            continue;
        }
        if seen.insert(w.clone()) {
            out.push(w);
        }
    }
    out
}

/// Coppie parola/file che compaiono insieme in almeno [`MIN_COOCCURRENCE`] prompt.
pub fn cooccurrences(records: &[PromptRecord]) -> Vec<Cooccurrence> {
    let mut counts: BTreeMap<(String, String), usize> = BTreeMap::new();
    for r in records {
        let Some(text) = r.text.as_deref() else { continue };
        let words = meaningful_words(text);
        if words.is_empty() || r.files.is_empty() {
            continue;
        }
        let files: BTreeSet<&str> = r.files.iter().map(|s| s.as_str()).collect();
        for w in words {
            for f in &files {
                *counts.entry((w.clone(), (*f).to_string())).or_insert(0) += 1;
            }
        }
    }
    let mut out: Vec<Cooccurrence> = counts
        .into_iter()
        .filter(|(_, n)| *n >= MIN_COOCCURRENCE)
        .map(|((word, file), prompts)| Cooccurrence { word, file, prompts })
        .collect();
    out.sort_by(|a, b| b.prompts.cmp(&a.prompts).then(a.word.cmp(&b.word)).then(a.file.cmp(&b.file)));
    out
}

/// Percorsi di file citati nel testo di un prompt.
///
/// Riconosce i percorsi con separatore (`src/entity/prompt/history.rs`, `docs\kb\README.md`) e i
/// nomi di file con estensione alfabetica (`CLAUDE.md`, `config.toml`). Ignora URL e numeri
/// decimali; i separatori `\` diventano `/` e i doppioni si tolgono.
pub fn file_mentions(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for raw in text.split(|c: char| {
        c.is_whitespace()
            || matches!(c, '"' | '\'' | '`' | '(' | ')' | '[' | ']' | '{' | '}' | '<' | '>' | ',' | ';')
    }) {
        let w = raw.trim_matches(|c: char| matches!(c, ':' | '!' | '?' | '.' | ','));
        if w.len() < 3 || w.len() > 300 {
            continue;
        }
        if w.starts_with("http://") || w.starts_with("https://") {
            continue;
        }
        let norm = w.replace('\\', "/");
        let norm = match norm.split_once(':') {
            Some((head, rest)) if !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit()) => {
                head.to_string()
            }
            _ => norm,
        };
        let has_sep = norm.contains('/');
        let file = norm.rsplit('/').next().unwrap_or("");
        let has_ext = file.rsplit_once('.').is_some_and(|(stem, ext)| {
            stem.chars().count() >= 2
                && (1..=6).contains(&ext.len())
                && ext.chars().all(|c| c.is_ascii_alphabetic())
        });
        if !has_sep && !has_ext {
            continue;
        }
        if has_sep && norm.chars().next().is_some_and(|c| c.is_ascii_digit()) {
            continue;
        }
        if seen.insert(norm.clone()) {
            out.push(norm);
        }
    }
    out
}

/// Converte i record dello storico in ingressi per le statistiche aggregate (#193).
///
/// Le parole si ricavano dal testo (che resta solo in memoria e non viene mai copiato negli
/// aggregati); `text` non entra in [`PromptEntry`].
pub fn stats_entries(records: &[PromptRecord]) -> Vec<PromptEntry> {
    records
        .iter()
        .map(|r| PromptEntry {
            agent: r.agent.clone(),
            model: r.model.clone(),
            at_secs: r.at_secs,
            chars: r.chars,
            tokens: r.tokens,
            cost_usd: r.cost_usd,
            lint_errors: r.lint_errors.clone(),
            words: r.text.as_deref().map(meaningful_words).unwrap_or_default(),
            files: r.files.clone(),
            fingerprints: r.fingerprints.clone(),
        })
        .collect()
}

/// Costruisce il riepilogo dello storico dai record e dai campioni.
pub fn report(records: &[PromptRecord], samples: &[TokenSample]) -> HistoryReport {
    let corrections = correction_stats(records);
    HistoryReport {
        total_prompts: records.len(),
        first_prompts: records.iter().filter(|r| r.first).count(),
        repeated: repeated_passages(records),
        ratios: model_ratios(samples),
        cooccurrences: cooccurrences(records),
        corrections,
        corrections_enabled: corrections_usable(&corrections, MIN_CORRECTION_CASES),
    }
}

#[cfg(test)]
mod history_tests {
    use super::*;

    fn rec(session: &str, text: Option<&str>, files: &[&str]) -> PromptRecord {
        let fingerprints = text.map(fingerprints).unwrap_or_default();
        PromptRecord {
            workspace: "ws".into(),
            session: session.into(),
            agent: "claude".into(),
            transcript: format!("{session}.jsonl"),
            line: 0,
            first: false,
            chars: text.map(|t| t.chars().count() as u32).unwrap_or(0),
            model: String::new(),
            files: files.iter().map(|s| (*s).to_string()).collect(),
            fingerprints,
            label: CorrectionLabel::None,
            at_secs: 0,
            tokens: 0,
            cost_usd: 0.0,
            lint_errors: Vec::new(),
            text: text.map(str::to_string),
        }
    }

    #[test]
    fn winnow_ignores_case_spacing_and_punctuation() {
        let a = fingerprints("Rispondi in italiano, e prima di finire esegui cargo test.");
        let b = fingerprints("rispondi   in ITALIANO e prima di finire esegui cargo test");
        assert!(!a.is_empty());
        assert_eq!(a, b);
        let c = fingerprints("rispondi in italiano e alla fine esegui cargo test");
        assert_ne!(a, c);
    }

    #[test]
    fn short_prompt_has_no_fingerprints() {
        assert!(fingerprints("ciao").is_empty());
        assert!(winnow("due parole").is_empty());
    }

    #[test]
    fn repeated_passage_in_three_prompts() {
        let phrase = "rispondi in italiano e prima di finire esegui cargo test";
        let prompts = [
            rec("s1", Some(&format!("ciao, {phrase} please")), &[]),
            rec("s2", Some(&format!("altra cosa: {phrase}")), &[]),
            rec("s3", Some(&format!("{phrase}!")), &[]),
        ];
        let r = repeated_passages(&prompts);
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].prompts, 3);
        assert_eq!(r[0].sessions, vec!["s1", "s2", "s3"]);
        assert!(r[0].missing_sessions.is_empty());
        let text = r[0].text.as_deref().unwrap();
        assert!(text.contains("rispondi in italiano"));
        assert!(text.contains("cargo test"));
    }

    #[test]
    fn repeated_passage_needs_three_prompts() {
        let phrase = "rispondi in italiano e prima di finire esegui cargo test";
        let prompts = [
            rec("s1", Some(&format!("uno {phrase}")), &[]),
            rec("s2", Some(&format!("due {phrase}")), &[]),
        ];
        assert!(repeated_passages(&prompts).is_empty());
    }

    #[test]
    fn deleted_transcript_keeps_fingerprint_and_reports_missing_session() {
        let phrase = "rispondi in italiano e prima di finire esegui cargo test";
        let mut prompts = vec![
            rec("s1", Some(&format!("uno {phrase}")), &[]),
            rec("s2", Some(&format!("due {phrase}")), &[]),
            rec("s3", Some(&format!("tre {phrase}")), &[]),
        ];
        prompts[0].text = None;
        let r = repeated_passages(&prompts);
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].prompts, 3);
        assert_eq!(r[0].missing_sessions, vec!["s1"]);
        assert!(r[0].text.as_deref().unwrap().contains("cargo test"));
    }

    #[test]
    fn all_transcripts_deleted_still_reports_passage_without_text() {
        let phrase = "rispondi in italiano e prima di finire esegui cargo test";
        let mut prompts = vec![
            rec("s1", Some(&format!("uno {phrase}")), &[]),
            rec("s2", Some(&format!("due {phrase}")), &[]),
            rec("s3", Some(&format!("tre {phrase}")), &[]),
        ];
        for p in &mut prompts {
            p.text = None;
        }
        let r = repeated_passages(&prompts);
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].text, None);
        assert_eq!(r[0].missing_sessions.len(), 3);
    }

    #[test]
    fn record_serialization_never_contains_prompt_text() {
        let phrase = "rispondi in italiano e prima di finire esegui cargo test";
        let r = rec("s1", Some(phrase), &[]);
        let json = serde_json::to_string(&r).unwrap();
        assert!(!json.contains("italiano"));
        assert!(!json.contains("cargo"));
        let back: PromptRecord = serde_json::from_str(&json).unwrap();
        assert_eq!(back.fingerprints, r.fingerprints);
        assert_eq!(back.text, None);
    }

    #[test]
    fn corrections_labeled_from_next_prompt_or_interruption() {
        assert_eq!(label_previous(Some("no, correggi il test"), false), CorrectionLabel::Correction);
        assert_eq!(label_previous(Some("invece usa il modulo nuovo"), false), CorrectionLabel::Correction);
        assert_eq!(label_previous(Some("fix the import"), false), CorrectionLabel::Correction);
        assert_eq!(label_previous(Some("aggiungi un test"), false), CorrectionLabel::None);
        assert_eq!(label_previous(Some("aggiungi un test"), true), CorrectionLabel::Interruption);
        assert!(is_interruption("[Request interrupted by user]"));
        assert!(is_interruption("[Request interrupted by user for tool use]"));
    }

    #[test]
    fn corrections_used_only_above_threshold() {
        let mut records = Vec::new();
        for i in 0..7 {
            let mut r = rec(&format!("s{i}"), Some("prompt con abbastanza parole per contare"), &[]);
            r.label = CorrectionLabel::Correction;
            records.push(r);
        }
        for i in 0..9 {
            let mut r = rec(&format!("t{i}"), Some("altro prompt con abbastanza parole"), &[]);
            r.label = CorrectionLabel::Interruption;
            records.push(r);
        }
        let stats = correction_stats(&records);
        assert_eq!((stats.corrections, stats.interruptions), (7, 9));
        assert!(!corrections_usable(&stats, MIN_CORRECTION_CASES));
        let mut extra = records.clone();
        for i in 0..20 {
            let mut r = rec(&format!("u{i}"), Some("prompt con abbastanza parole"), &[]);
            r.label = CorrectionLabel::Correction;
            extra.push(r);
        }
        assert!(corrections_usable(&correction_stats(&extra), MIN_CORRECTION_CASES));
    }

    #[test]
    fn char_token_ratios_per_model() {
        let samples = vec![
            TokenSample { model: "a".into(), chars: 210, tokens: 100 },
            TokenSample { model: "a".into(), chars: 190, tokens: 100 },
            TokenSample { model: "b".into(), chars: 300, tokens: 100 },
            TokenSample { model: "a".into(), chars: 50, tokens: 0 },
        ];
        let ratios = model_ratios(&samples);
        assert_eq!(ratios.len(), 2);
        assert_eq!(ratios[0].model, "a");
        assert_eq!((ratios[0].samples, ratios[0].chars, ratios[0].tokens), (2, 400, 200));
        assert!((ratios[0].chars_per_token - 2.0).abs() < 1e-9);
        assert!((ratios[1].chars_per_token - 3.0).abs() < 1e-9);
    }

    #[test]
    fn cooccurrences_between_words_and_files() {
        let records = vec![
            rec("s1", Some("sistema il pannello del consumo"), &["src/usage.rs"]),
            rec("s2", Some("il pannello consumo non si aggiorna"), &["src/usage.rs", "src/ui.rs"]),
            rec("s3", Some("pannello una volta sola"), &["src/ui.rs", "src/other.rs"]),
        ];
        let co = cooccurrences(&records);
        assert!(co.iter().any(|c| c.word == "pannello" && c.file == "src/usage.rs" && c.prompts == 2));
        assert!(co.iter().any(|c| c.word == "pannello" && c.file == "src/ui.rs" && c.prompts == 2));
        assert!(!co.iter().any(|c| c.file == "src/other.rs"));
    }

    #[test]
    fn file_mentions_extracts_paths_and_filenames() {
        let text = "Apri `src/entity/prompt/history.rs`, guarda CLAUDE.md e docs\\kb\\README.md.\n\
                    Non contano https://example.com/a/b.rs, e.g. e i decimali 3.14; \
                    due volte src/entity/prompt/history.rs.";
        let files = file_mentions(text);
        assert_eq!(
            files,
            vec![
                "src/entity/prompt/history.rs".to_string(),
                "CLAUDE.md".to_string(),
                "docs/kb/README.md".to_string(),
            ]
        );
    }

    #[test]
    fn stats_entries_carry_metrics_and_never_the_prompt_text() {
        let mut r = rec("s1", Some("sistema il pannello in src/usage.rs"), &["src/usage.rs"]);
        r.agent = "claude".into();
        r.model = "claude-sonnet".into();
        r.at_secs = 1234;
        r.tokens = 42;
        r.cost_usd = 0.01;
        r.lint_errors = vec!["verifica_assente".into()];
        let chars = r.chars;
        let entries = stats_entries(&[r]);
        assert_eq!(entries.len(), 1);
        let e = &entries[0];
        assert_eq!((e.agent.as_str(), e.model.as_str(), e.at_secs), ("claude", "claude-sonnet", 1234));
        assert_eq!((e.chars, e.tokens), (chars, 42));
        assert!((e.cost_usd - 0.01).abs() < 1e-12);
        assert_eq!(e.lint_errors, vec!["verifica_assente".to_string()]);
        assert!(e.words.iter().any(|w| w == "pannello"));
        assert_eq!(e.files, vec!["src/usage.rs".to_string()]);
        assert!(!e.words.iter().any(|w| w == "prompt"));
        // `text` non è un campo di PromptEntry: niente testo del prompt negli aggregati.
        let dump = format!("{e:?}");
        assert!(!dump.contains("sistema il pannello in src/usage.rs"));
    }

    #[test]
    fn report_counts_first_prompts_and_repetitions() {
        let phrase = "rispondi in italiano e prima di finire esegui cargo test";
        let mut a = rec("s1", Some(&format!("uno {phrase}")), &[]);
        a.first = true;
        let b = rec("s2", Some(&format!("due {phrase}")), &[]);
        let c = rec("s3", Some(&format!("tre {phrase}")), &[]);
        let r = report(&[a, b, c], &[]);
        assert_eq!((r.total_prompts, r.first_prompts), (3, 1));
        assert_eq!(r.repeated.len(), 1);
        assert!(!r.corrections_enabled);
    }
}
