//! Controllo ortografico e grammaticale del testo della finestra del prompt (Prima).
//!
//! Regole pure, senza UI: parole sconosciute secondo dizionari compatti italiano/inglese
//! ([`super::words_it`], [`super::words_en`]) con la distanza di modifica per i suggerimenti,
//! più tre regole comuni: doppie maiuscole dentro una parola mista, spazio prima della
//! punteggiatura e apostrofo errato (spaziato, o al posto dell'accento in coda di parola).
//!
//! Sono esenti le note su codice fra backtick (anche blocchi con più backtick) e su percorsi,
//! URL e identificatori con cifre o `_`. Le parole si confrontano in minuscolo; per ogni
//! workspace si possono ignorare parole ([`WorkspaceSettings::spell_ignored`]), il dizionario
//! personale e l'accensione stanno in `config.toml` (`spell_check`, `spell_dictionary`).
//!
//! I dizionari sono di proposito compatti (circa 1000 parole italiane e 800 inglesi): coprono
//! il lessico comune del prompt ma non sono un dizionario completo, quindi una parola rara può
//! essere segnalata e si aggiunge al dizionario o si ignora nel workspace.

use std::collections::BTreeSet;
use std::ops::Range;

use crate::entity::config::Config;
use crate::entity::i18n::Lang;
use crate::entity::workspace_settings::WorkspaceSettings;

use super::words_en::WORDS as WORDS_EN;
use super::words_it::WORDS as WORDS_IT;

/// Numero massimo di suggerimenti restituiti per una parola sconosciuta.
pub const MAX_SUGGESTIONS: usize = 3;
/// Lunghezza minima (in lettere) di una parola controllata: le parole di 1-2 lettere si saltano.
pub const MIN_WORD_CHARS: usize = 3;
/// Limite del dizionario compatto per lingua (test): oltre questa soglia il file non è più compatto.
pub const MAX_DICTIONARY_WORDS: usize = 1200;

/// Tipo di segnalazione su un intervallo del testo.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NoteKind {
    /// Parola non nei dizionari né fra quelle ignorate/aggiunte.
    UnknownWord,
    /// Due maiuscole di fila in una parola mista (es. `PARola`).
    DoubleCapital,
    /// Spazio prima di virgola, punto, punto e virgola, due punti, punto esclamativo o interrogativo.
    SpaceBeforePunctuation,
    /// Apostrofo spaziato (`l' acqua`, `l 'acqua`) o usato al posto dell'accento (`perche'`).
    Apostrophe,
}

/// Segnalazione: tipo, intervallo in byte nel testo di partenza, testo della parola o del segno e
/// suggerimenti (solo per parole sconosciute e per l'apostrofo con una forma corretta nota).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Note {
    pub kind: NoteKind,
    pub start: usize,
    pub end: usize,
    pub text: String,
    pub suggestions: Vec<String>,
}

impl Note {
    pub fn range(&self) -> Range<usize> {
        self.start..self.end
    }
}

/// Controllore ortografico per una lingua e le parole personalizzate/ignorate di un workspace.
#[derive(Clone, Debug)]
pub struct Spell {
    lang: Lang,
    enabled: bool,
    custom: BTreeSet<String>,
    ignored: BTreeSet<String>,
}

impl Spell {
    /// Controllore con dizionario personale e parole ignorate già normalizzati. `enabled` a
    /// `false` spegne tutto il controllo.
    pub fn new(
        lang: Lang,
        enabled: bool,
        custom: impl IntoIterator<Item = String>,
        ignored: impl IntoIterator<Item = String>,
    ) -> Self {
        Self {
            lang,
            enabled,
            custom: normalize_words(custom),
            ignored: normalize_words(ignored),
        }
    }

    /// Costruisce il controllore da `config.toml` (lingua, accensione, dizionario personale) e
    /// dalle impostazioni del workspace (parole ignorate).
    pub fn from_config(config: &Config, workspace: &WorkspaceSettings) -> Self {
        Self::new(
            Lang::from_id(&config.language),
            config.spell_check,
            config.spell_dictionary.iter().cloned(),
            workspace.spell_ignored.iter().cloned(),
        )
    }

    pub fn lang(&self) -> Lang {
        self.lang
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    /// Accende o spegne il controllo, aggiornando anche la chiave `spell_check` di `config`.
    pub fn set_enabled(&mut self, enabled: bool, config: &mut Config) -> bool {
        let changed = config.spell_check != enabled;
        config.spell_check = enabled;
        self.enabled = enabled;
        changed
    }

    /// Parole personalizzate (in minuscolo, ordinate).
    pub fn custom_words(&self) -> impl Iterator<Item = &str> {
        self.custom.iter().map(String::as_str)
    }

    /// Parole ignorate per il workspace (in minuscolo, ordinate).
    pub fn ignored_words(&self) -> impl Iterator<Item = &str> {
        self.ignored.iter().map(String::as_str)
    }

    /// Ignora `word` nel workspace: la salva in [`WorkspaceSettings::spell_ignored`] e la toglie
    /// dalle segnalazioni. `false` se la parola è vuota o è già conosciuta/ignorata.
    pub fn ignore(&mut self, word: &str, workspace: &mut WorkspaceSettings) -> bool {
        let w = normalize_key(word);
        if w.is_empty() || (!has_anomaly(word) && (self.is_in_base(&w) || self.custom.contains(&w))) {
            return false;
        }
        let added = workspace.spell_ignored.insert(w.clone());
        self.ignored.insert(w);
        added
    }

    /// Toglie `word` dalle parole ignorate del workspace. `false` se non c'era.
    pub fn unignore(&mut self, word: &str, workspace: &mut WorkspaceSettings) -> bool {
        let w = normalize_key(word);
        if w.is_empty() {
            return false;
        }
        let removed = workspace.spell_ignored.remove(&w);
        self.ignored.remove(&w);
        removed
    }

    /// Aggiunge `word` al dizionario personale persistente in `config.toml` (`spell_dictionary`),
    /// togliendola dalle parole ignorate del workspace se presente. `false` se la parola è vuota o
    /// è già nel dizionario incorporato o personale.
    pub fn add_to_dictionary(
        &mut self,
        word: &str,
        config: &mut Config,
        workspace: &mut WorkspaceSettings,
    ) -> bool {
        let w = normalize_key(word);
        if w.is_empty() || (!has_anomaly(word) && (self.is_in_base(&w) || self.custom.contains(&w))) {
            return false;
        }
        self.custom.insert(w.clone());
        if config.spell_dictionary.iter().any(|x| normalize_key(x) == w) {
            return false;
        }
        config.spell_dictionary.push(w.clone());
        config.spell_dictionary.sort();
        self.unignore(&w, workspace);
        true
    }

    /// Controlla `text` e restituisce le segnalazioni ordinate per posizione.
    pub fn check(&self, text: &str) -> Vec<Note> {
        if !self.enabled || text.is_empty() {
            return Vec::new();
        }
        let exempt = exempt_ranges(text);
        let mut notes = Vec::new();
        self.scan_words(text, &exempt, &mut notes);
        self.scan_punctuation(text, &exempt, &mut notes);
        self.scan_apostrophe_spacing(text, &exempt, &mut notes);
        notes.sort_by_key(|n| (n.start, n.end, note_order(n.kind)));
        notes.dedup_by(|a, b| a.kind == b.kind && a.start == b.start && a.end == b.end);
        notes
    }

    /// Suggerimenti per una parola sconosciuta: parole del dizionario della lingua e personali
    /// vicine per distanza di modifica (1 per parole fino a 4 lettere, 2 altrimenti).
    pub fn suggest(&self, word: &str) -> Vec<String> {
        let w = normalize_word(word);
        if w.is_empty() || self.is_known_token(&w) {
            return Vec::new();
        }
        let max = if w.chars().count() <= 4 { 1 } else { 2 };
        let mut best: Vec<(usize, &str)> = Vec::new();
        let candidates = dictionary(self.lang)
            .iter()
            .copied()
            .chain(self.custom.iter().map(String::as_str));
        for cand in candidates {
            if cand == w || self.ignored.contains(cand) {
                continue;
            }
            if let Some(d) = edit_distance(&w, cand, max) {
                best.push((d, cand));
            }
        }
        best.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(b.1)));
        best.into_iter().take(MAX_SUGGESTIONS).map(|(_, s)| s.to_string()).collect()
    }

    fn is_in_base(&self, word: &str) -> bool {
        dictionary(self.lang).binary_search(&word).is_ok()
    }

    fn is_known_plain(&self, word: &str) -> bool {
        word.is_empty()
            || self.custom.contains(word)
            || self.ignored.contains(word)
            || self.is_in_base(word)
    }

    fn is_known_token(&self, lower: &str) -> bool {
        if !lower.contains('\'') {
            return self.is_known_plain(lower);
        }
        if self.is_known_plain(lower) {
            return true;
        }
        if self.lang == Lang::En {
            if let Some(base) = en_contraction_base(lower) {
                return base.chars().count() < MIN_WORD_CHARS || self.is_known_plain(base);
            }
        }
        let parts: Vec<&str> = lower.split('\'').filter(|p| !p.is_empty()).collect();
        if parts.is_empty() {
            return true;
        }
        if self.lang == Lang::It && is_it_elided(parts[0]) && parts.len() > 1 {
            return parts[1..]
                .iter()
                .all(|p| p.chars().count() < MIN_WORD_CHARS || self.is_known_plain(p));
        }
        parts.iter().all(|p| p.chars().count() < MIN_WORD_CHARS || self.is_known_plain(p))
    }

    fn scan_words(&self, text: &str, exempt: &[Range<usize>], notes: &mut Vec<Note>) {
        let mut pos = 0;
        while pos < text.len() {
            if let Some(r) = exempt.iter().find(|r| r.start <= pos && pos < r.end) {
                pos = r.end;
                continue;
            }
            let ch = text[pos..].chars().next().unwrap();
            if !(ch.is_alphabetic() || is_apostrophe(ch)) {
                pos += ch.len_utf8();
                continue;
            }
            let start = pos;
            while pos < text.len() {
                if exempt.iter().any(|r| r.start <= pos && pos < r.end) {
                    break;
                }
                let c = text[pos..].chars().next().unwrap();
                if c.is_alphabetic() || is_apostrophe(c) {
                    pos += c.len_utf8();
                } else {
                    break;
                }
            }
            let raw = &text[start..pos];
            self.check_token(text, raw, start, notes);
        }
    }

    fn check_token(&self, _text: &str, raw: &str, start: usize, notes: &mut Vec<Note>) {
        let lead = raw
            .char_indices()
            .find(|(_, c)| !is_apostrophe(*c))
            .map(|(i, _)| i)
            .unwrap_or(raw.len());
        let trail = raw.trim_end_matches(is_apostrophe).len();
        if lead >= trail {
            return;
        }
        let w_start = start + lead;
        let w_end = start + trail;
        let token = &raw[lead..trail];
        let lower = normalize_word(raw);
        let lower_key = lower.trim_matches('\'');
        if self.ignored.contains(&lower)
            || self.ignored.contains(lower_key)
            || self.custom.contains(&lower)
            || self.custom.contains(lower_key)
        {
            return;
        }

        // Doppie maiuscole in una parola mista (le parole tutte maiuscole sono acronimi).
        let letters: Vec<char> = token.chars().filter(|c| c.is_alphabetic()).collect();
        let has_lower = letters.iter().any(|c| c.is_lowercase());
        let has_upper = letters.iter().any(|c| c.is_uppercase());
        let double_cap = has_lower
            && has_upper
            && letters
                .windows(2)
                .any(|w| w[0].is_uppercase() && w[1].is_uppercase());
        if double_cap {
            notes.push(Note {
                kind: NoteKind::DoubleCapital,
                start: w_start,
                end: w_end,
                text: token.to_string(),
                suggestions: vec![fix_double_capital(token)],
            });
        }

        // Apostrofo errato: forma nota (`qual'è`) o apostrofo in coda al posto dell'accento
        // (`perche'`, `piu'`, `e'`). Solo in italiano.
        let mut apostrophe_flagged = false;
        if self.lang == Lang::It && lower.contains('\'') {
            if let Some(fix) = it_wrong_apostrophe(&lower) {
                notes.push(Note {
                    kind: NoteKind::Apostrophe,
                    start: start + lead,
                    end: start + raw.len(),
                    text: raw.to_string(),
                    suggestions: vec![fix.to_string()],
                });
                apostrophe_flagged = true;
            } else if raw.chars().last().is_some_and(is_apostrophe) {
                let base = lower.trim_end_matches('\'');
                if let Some(fix) = it_accented_word(base) {
                    notes.push(Note {
                        kind: NoteKind::Apostrophe,
                        start: start + lead,
                        end: start + raw.len(),
                        text: raw.to_string(),
                        suggestions: vec![fix.to_string()],
                    });
                    apostrophe_flagged = true;
                }
            }
        }

        if double_cap || apostrophe_flagged {
            return;
        }
        let letter_count = token.chars().filter(|c| c.is_alphabetic()).count();
        if letter_count < MIN_WORD_CHARS {
            return;
        }
        if self.ignored.contains(&lower) || self.is_known_token(&lower) {
            return;
        }
        let suggestions = self.suggest(token);
        notes.push(Note {
            kind: NoteKind::UnknownWord,
            start: w_start,
            end: w_end,
            text: token.to_string(),
            suggestions,
        });
    }

    fn scan_punctuation(&self, text: &str, exempt: &[Range<usize>], notes: &mut Vec<Note>) {
        let chars: Vec<(usize, char)> = text.char_indices().collect();
        for (idx, &(pos, ch)) in chars.iter().enumerate() {
            if !matches!(ch, ',' | ';' | ':' | '.' | '!' | '?') {
                continue;
            }
            if exempt_at(pos, exempt) {
                continue;
            }
            if ch == '.' {
                let mut run = 1;
                let mut k = idx;
                while k > 0 && chars[k - 1].1 == '.' {
                    run += 1;
                    k -= 1;
                }
                let mut k2 = idx + 1;
                while k2 < chars.len() && chars[k2].1 == '.' {
                    run += 1;
                    k2 += 1;
                }
                if run >= 3 {
                    continue;
                }
            }
            if idx == 0 {
                continue;
            }
            let prev_immediate = chars[idx - 1].1;
            if !is_horizontal_space(prev_immediate) {
                continue;
            }
            let mut k = idx - 1;
            while k > 0 && is_horizontal_space(chars[k - 1].1) {
                k -= 1;
            }
            if k == 0 {
                continue;
            }
            let prev = chars[k - 1].1;
            if !(prev.is_alphanumeric()
                || matches!(prev, ')' | ']' | '}' | '"' | '\'' | '’' | '»' | '”'))
            {
                continue;
            }
            if exempt_at(chars[idx - 1].0, exempt) {
                continue;
            }
            let space_start = chars[k].0;
            notes.push(Note {
                kind: NoteKind::SpaceBeforePunctuation,
                start: space_start,
                end: pos + ch.len_utf8(),
                text: ch.to_string(),
                suggestions: vec![ch.to_string()],
            });
        }
    }

    fn scan_apostrophe_spacing(&self, text: &str, exempt: &[Range<usize>], notes: &mut Vec<Note>) {
        let chars: Vec<(usize, char)> = text.char_indices().collect();
        for (idx, &(pos, ch)) in chars.iter().enumerate() {
            if !is_apostrophe(ch) || exempt_at(pos, exempt) {
                continue;
            }
            // Spazio fra un prefisso eliso e l'apostrofo (`l 'acqua`), o fra apostrofo e parola
            // (`l' acqua`). L'apostrofo possessivo in coda (`users' files`) non è un errore.
            let prefix_before_space = |last_idx: usize| -> String {
                let mut s = String::new();
                let mut k = last_idx as isize;
                while k >= 0 && chars[k as usize].1.is_alphabetic() {
                    s.insert(0, chars[k as usize].1);
                    k -= 1;
                }
                s.to_lowercase()
            };
            let before_space = idx >= 2
                && is_horizontal_space(chars[idx - 1].1)
                && chars[idx - 2].1.is_alphabetic()
                && is_it_elided(&prefix_before_space(idx - 2));
            let after_space = idx + 2 < chars.len()
                && is_horizontal_space(chars[idx + 1].1)
                && chars[idx + 2].1.is_alphabetic()
                && idx >= 1
                && chars[idx - 1].1.is_alphabetic()
                && is_it_elided(&prefix_before_space(idx - 1));
            if before_space || after_space {
                let mut from = idx;
                let mut to = idx;
                if before_space {
                    while from > 0 && is_horizontal_space(chars[from - 1].1) {
                        from -= 1;
                    }
                }
                if after_space {
                    while to + 1 < chars.len() && is_horizontal_space(chars[to + 1].1) {
                        to += 1;
                    }
                }
                notes.push(Note {
                    kind: NoteKind::Apostrophe,
                    start: chars[from].0,
                    end: chars[to].0 + chars[to].1.len_utf8(),
                    text: ch.to_string(),
                    suggestions: vec![ch.to_string()],
                });
            }
        }
    }
}

fn note_order(kind: NoteKind) -> u8 {
    match kind {
        NoteKind::DoubleCapital => 0,
        NoteKind::Apostrophe => 1,
        NoteKind::UnknownWord => 2,
        NoteKind::SpaceBeforePunctuation => 3,
    }
}

fn dictionary(lang: Lang) -> &'static [&'static str] {
    match lang {
        Lang::It => WORDS_IT,
        Lang::En => WORDS_EN,
    }
}

fn normalize_words(words: impl IntoIterator<Item = String>) -> BTreeSet<String> {
    words.into_iter().map(|w| normalize_key(&w)).filter(|w| !w.is_empty()).collect()
}

/// Parola normalizzata per il confronto: solo lettere e apostrofi, minuscolo, apostrofo dritto,
/// senza apostrofi ai bordi.
pub fn normalize_key(word: &str) -> String {
    normalize_word(word).trim_matches('\'').to_string()
}

fn normalize_word(word: &str) -> String {
    word.chars()
        .filter(|c| c.is_alphabetic() || is_apostrophe(*c))
        .map(|c| if is_apostrophe(c) { '\'' } else { c })
        .collect::<String>()
        .to_lowercase()
}

fn is_apostrophe(c: char) -> bool {
    c == '\'' || c == '’'
}

fn is_horizontal_space(c: char) -> bool {
    c == ' ' || c == '\t' || c == '\u{a0}'
}

/// Parola con doppie maiuscole in una parola mista o con apostrofo: anche se la forma
/// normalizzata è nel dizionario base, si può ignorare o aggiungere al dizionario personale.
fn has_anomaly(word: &str) -> bool {
    let letters: Vec<char> = word.chars().filter(|c| c.is_alphabetic()).collect();
    let mixed = letters.iter().any(|c| c.is_lowercase()) && letters.iter().any(|c| c.is_uppercase());
    let double_cap = mixed && letters.windows(2).any(|w| w[0].is_uppercase() && w[1].is_uppercase());
    double_cap || word.contains('\'') || word.contains('’')
}

/// Correzione delle doppie maiuscole in una parola mista: si tiene la maiuscola o minuscola
/// della prima lettera, il resto va in minuscolo (`PARola` → `Parola`, `pARola` → `parola`).
fn fix_double_capital(token: &str) -> String {
    let mut out = String::with_capacity(token.len());
    let mut first = true;
    for c in token.chars() {
        if c.is_alphabetic() {
            if first {
                if c.is_uppercase() {
                    out.extend(c.to_uppercase());
                } else {
                    out.extend(c.to_lowercase());
                }
                first = false;
            } else {
                out.extend(c.to_lowercase());
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// Applica più sostituzioni al testo in un solo passo, dall'ultima alla prima perché gli
/// intervalli originali restino validi (anche con UTF-8). Scarta intervalli non validi o
/// sovrapposti e i rimpiazzi identici al testo; `None` se non cambia nulla.
pub fn apply_edits(text: &str, mut edits: Vec<(Range<usize>, String)>) -> Option<String> {
    edits.retain(|(r, _)| {
        r.start < r.end
            && r.end <= text.len()
            && text.is_char_boundary(r.start)
            && text.is_char_boundary(r.end)
    });
    edits.sort_by(|a, b| b.0.start.cmp(&a.0.start).then_with(|| b.0.end.cmp(&a.0.end)));
    let mut out = text.to_string();
    let mut floor = usize::MAX;
    let mut changed = false;
    for (range, replacement) in edits {
        if range.end > floor || text.get(range.clone()) == Some(replacement.as_str()) {
            continue;
        }
        out.replace_range(range.clone(), &replacement);
        floor = range.start;
        changed = true;
    }
    changed.then_some(out)
}

/// Applica la prima proposta a ogni segnalazione che ne ha una, in un solo passo di testo.
pub fn apply_first_suggestions(text: &str, notes: &[Note]) -> Option<String> {
    let edits = notes
        .iter()
        .filter_map(|n| n.suggestions.first().map(|s| (n.range(), s.clone())))
        .collect();
    apply_edits(text, edits)
}

/// Prefissi elisi italiani che si attaccano con l'apostrofo (`l'acqua`, `dell'utente`).
fn is_it_elided(prefix: &str) -> bool {
    matches!(
        prefix,
        "l" | "un" | "d" | "c" | "n" | "s" | "m" | "t" | "v"
            | "dell" | "dall" | "nell" | "sull" | "all" | "coll" | "pell"
            | "quest" | "quell" | "bell" | "sant" | "grand" | "anch" | "gl"
            | "senz" | "tutt" | "nessun" | "qualcun" | "alcun" | "ciascun"
            | "quant" | "tant" | "mezz" | "buon" | "ch"
    )
}

/// Forme con apostrofo in coda che in italiano vogliono l'accento.
fn it_accented_word(base: &str) -> Option<&'static str> {
    Some(match base {
        "e" => "è",
        "perche" => "perché",
        "poiche" => "poiché",
        "affinche" => "affinché",
        "piu" => "più",
        "cosi" => "così",
        "gia" => "già",
        "citta" => "città",
        "puo" => "può",
        "cio" => "ciò",
        "percio" => "perciò",
        "li" => "lì",
        "la" => "là",
        "ne" => "né",
        "se" => "sé",
        _ => return None,
    })
}

/// Errori d'apostrofo frequenti in italiano (chiave = forma normalizzata in minuscolo).
fn it_wrong_apostrophe(lower: &str) -> Option<&'static str> {
    Some(match lower {
        "qual'è" | "qual'e" | "qual'e'" => "qual è",
        "qual'era" => "qual era",
        "qual'erano" => "qual erano",
        _ => return None,
    })
}

/// Base di una contrazione inglese con `n't` irregolare (`don't` -> `do`, `won't` -> `will`).
fn en_contraction_base(lower: &str) -> Option<&str> {
    let (stem, suffix) = lower.rsplit_once('\'')?;
    if suffix != "t" || !stem.ends_with('n') {
        return None;
    }
    Some(match stem {
        "don" => "do",
        "doesn" => "does",
        "didn" => "did",
        "isn" => "is",
        "aren" => "are",
        "wasn" => "was",
        "weren" => "were",
        "won" => "will",
        "wouldn" => "would",
        "couldn" => "could",
        "shouldn" => "should",
        "haven" => "have",
        "hasn" => "has",
        "hadn" => "had",
        "can" => "can",
        "mustn" => "must",
        "needn" => "need",
        "shan" => "shall",
        "mightn" => "might",
        "oughtn" => "ought",
        _ => return None,
    })
}

/// Distanza di modifica (Levenshtein con trasposizione di caratteri adiacenti), `None` se
/// supera `max` o se la differenza di lunghezza già la supera.
pub fn edit_distance(a: &str, b: &str, max: usize) -> Option<usize> {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let (m, n) = (a.len(), b.len());
    if m.abs_diff(n) > max {
        return None;
    }
    if m == 0 {
        return (n <= max).then_some(n);
    }
    if n == 0 {
        return (m <= max).then_some(m);
    }
    let width = n + 1;
    let mut dp = vec![0usize; (m + 1) * width];
    for i in 0..=m {
        dp[i * width] = i;
    }
    for j in 0..=n {
        dp[j] = j;
    }
    for i in 1..=m {
        let mut row_min = usize::MAX;
        for j in 1..=n {
            let cost = usize::from(a[i - 1] != b[j - 1]);
            let mut v = (dp[(i - 1) * width + j] + 1)
                .min(dp[i * width + j - 1] + 1)
                .min(dp[(i - 1) * width + j - 1] + cost);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                v = v.min(dp[(i - 2) * width + j - 2] + 1);
            }
            dp[i * width + j] = v;
            row_min = row_min.min(v);
        }
        if row_min > max {
            return None;
        }
    }
    let d = dp[m * width + n];
    (d <= max).then_some(d)
}

/// Intervalli di testo esenti dalle note: codice fra backtick (chiuso o fino a fine testo se
/// ancora da chiudere) e parole/percorsi/URL/identificatori fuori dal testo normale.
fn exempt_ranges(text: &str) -> Vec<Range<usize>> {
    let mut out: Vec<Range<usize>> = Vec::new();
    let bytes = text.as_bytes();

    // Codice fra backtick: run di N backtick chiuso dal successivo run di N backtick.
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'`' {
            let start = i;
            while i < bytes.len() && bytes[i] == b'`' {
                i += 1;
            }
            let ticks = i - start;
            let mut close = None;
            let mut j = i;
            while j < bytes.len() {
                if bytes[j] == b'`' {
                    let run_start = j;
                    while j < bytes.len() && bytes[j] == b'`' {
                        j += 1;
                    }
                    if j - run_start == ticks {
                        close = Some(j);
                        break;
                    }
                } else {
                    j += 1;
                }
            }
            let end = close.unwrap_or(text.len());
            out.push(start..end);
            i = end;
        } else {
            i += 1;
        }
    }

    // Percorsi/URL/identificatori: si guarda ogni parola separata da spazi, fuori dal codice.
    let mut pos = 0;
    while pos < text.len() {
        let ch = text[pos..].chars().next().unwrap();
        if ch.is_whitespace() {
            pos += ch.len_utf8();
            continue;
        }
        let start = pos;
        while pos < text.len() {
            let c = text[pos..].chars().next().unwrap();
            if c.is_whitespace() {
                break;
            }
            pos += c.len_utf8();
        }
        let end = pos;
        if overlaps(&(start..end), &out) {
            continue;
        }
        let chunk = &text[start..end];
        let lead = chunk.len() - chunk.trim_start_matches(|c| !is_path_char(c)).len();
        let rest = &chunk[lead..];
        let len = rest.trim_end_matches(|c| !is_path_char(c)).len();
        if len == 0 {
            continue;
        }
        let cs = start + lead;
        let ce = cs + len;
        if looks_like_path_or_identifier(&text[cs..ce]) {
            out.push(cs..ce);
        }
    }
    out.sort_by_key(|r| r.start);
    out
}

fn is_path_char(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '~' | '.' | '/' | '\\' | '@' | '_' | ':' | '-')
}

fn looks_like_path_or_identifier(core: &str) -> bool {
    if core.contains('/')
        || core.contains('\\')
        || core.contains("://")
        || core.contains('_')
        || core.contains('@')
    {
        return true;
    }
    let bytes = core.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return true;
    }
    if let Some(dot) = core.rfind('.') {
        let (left, right) = (&core[..dot], &core[dot + 1..]);
        if !left.is_empty()
            && !right.is_empty()
            && right.len() <= 8
            && right.chars().all(|c| c.is_ascii_alphanumeric())
            && left.chars().any(|c| c.is_alphanumeric())
        {
            return true;
        }
    }
    core.chars().any(|c| c.is_alphabetic()) && core.chars().any(|c| c.is_ascii_digit())
}

fn overlaps(r: &Range<usize>, spans: &[Range<usize>]) -> bool {
    spans.iter().any(|s| r.start < s.end && s.start < r.end)
}

fn exempt_at(pos: usize, spans: &[Range<usize>]) -> bool {
    spans.iter().any(|s| s.start <= pos && pos < s.end)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn it() -> Spell {
        Spell::new(Lang::It, true, Vec::new(), Vec::new())
    }

    fn en() -> Spell {
        Spell::new(Lang::En, true, Vec::new(), Vec::new())
    }

    fn kinds(notes: &[Note]) -> Vec<NoteKind> {
        notes.iter().map(|n| n.kind).collect()
    }

    #[test]
    fn dictionaries_are_compact_sorted_and_lowercase() {
        for (lang, words) in [(Lang::It, WORDS_IT), (Lang::En, WORDS_EN)] {
            assert!(!words.is_empty());
            assert!(words.len() <= MAX_DICTIONARY_WORDS, "{:?}: {} parole", lang, words.len());
            for w in words {
                assert_eq!(*w, w.to_lowercase(), "parola {:?} non in minuscolo", w);
                assert!(w.chars().all(|c| c.is_alphabetic()), "parola non alfabetica: {:?}", w);
            }
            for pair in words.windows(2) {
                assert!(pair[0] < pair[1], "{:?}: non ordinate/no duplicate: {} >= {}", lang, pair[0], pair[1]);
            }
            for needed in match lang {
                Lang::It => &["casa", "acqua", "perché", "più", "spritzer", "parola", "ciao"][..],
                Lang::En => &["house", "water", "hello", "word", "the", "file"][..],
            } {
                assert!(words.binary_search(needed).is_ok(), "{:?} manca {:?}", lang, needed);
            }
        }
    }

    #[test]
    fn correct_it_and_en_sentences_have_no_notes() {
        let it_text = "Ciao, oggi controllo la finestra del prompt: l'acqua è pronta e l'utente può aggiungere parole al dizionario.";
        assert_eq!(it().check(it_text), Vec::new(), "{:?}", it().check(it_text));
        let en_text = "Hello, I don't think the prompt window needs more words; it's ready and the user can add words to the dictionary.";
        assert_eq!(en().check(en_text), Vec::new(), "{:?}", en().check(en_text));
    }

    #[test]
    fn unknown_words_are_flagged_in_the_right_language() {
        let notes = it().check("Questa qesta frase ha un errore");
        let unknown: Vec<_> = notes.iter().filter(|n| n.kind == NoteKind::UnknownWord).collect();
        assert_eq!(unknown.len(), 1);
        assert_eq!(unknown[0].text, "qesta");
        assert!(!unknown[0].suggestions.is_empty());
        assert!(unknown[0].suggestions.contains(&"questa".to_string()), "{:?}", unknown[0].suggestions);

        // Una parola inglese in un testo italiano è sconosciuta, e viceversa.
        let notes = it().check("the house");
        assert_eq!(kinds(&notes), vec![NoteKind::UnknownWord, NoteKind::UnknownWord]);
        let notes = en().check("casa");
        assert_eq!(kinds(&notes), vec![NoteKind::UnknownWord]);
        assert!(notes[0].suggestions.contains(&"case".to_string()) || !notes[0].suggestions.is_empty());
    }

    #[test]
    fn short_and_accented_single_words_do_not_noise() {
        assert_eq!(it().check("e è a un di da"), Vec::new());
        assert_eq!(en().check("a I in on to"), Vec::new());
        assert_eq!(it().check("perché più città così già può è"), Vec::new());
    }

    #[test]
    fn suggestions_use_edit_distance_and_transposition() {
        assert_eq!(it().suggest("caza").first().map(String::as_str), Some("casa"));
        assert_eq!(it().suggest("acsa").first().map(String::as_str), Some("casa"));
        assert_eq!(en().suggest("helo").first().map(String::as_str), Some("hello"));
        assert_eq!(en().suggest("wrod").first().map(String::as_str), Some("word"));
        assert!(it().suggest("casa").is_empty(), "una parola esatta non si suggerisce");
        assert!(edit_distance("casa", "casa", 0) == Some(0));
        assert_eq!(edit_distance("casa", "casa", 0), Some(0));
        assert_eq!(edit_distance("casa", "caza", 1), Some(1));
        assert_eq!(edit_distance("casa", "acsa", 1), Some(1));
        assert_eq!(edit_distance("casa", "cane", 2), Some(2));
        assert_eq!(edit_distance("casa", "cane", 1), None);
        assert_eq!(edit_distance("casa", "casa!", 1), Some(1));
    }

    #[test]
    fn double_capitals_in_mixed_words_are_flagged() {
        let notes = it().check("PARola pARola CIAO Programma");
        assert_eq!(kinds(&notes), vec![NoteKind::DoubleCapital, NoteKind::DoubleCapital]);
        assert_eq!(notes[0].text, "PARola");
        assert_eq!(notes[1].text, "pARola");
        assert_eq!(notes[0].suggestions, vec!["Parola".to_string()]);
        assert_eq!(notes[1].suggestions, vec!["parola".to_string()]);
        // Acronimi tutti maiuscoli e camelCase normale non sono doppie maiuscole.
        assert!(!it().check("URL API Ciao Mondo").iter().any(|n| n.kind == NoteKind::DoubleCapital));
        assert!(!en().check("OpenCode YouTube WIFI").iter().any(|n| n.kind == NoteKind::DoubleCapital));
    }

    #[test]
    fn space_before_punctuation_is_flagged_once_per_sign() {
        let notes = it().check("Ciao , come va ? Bene ; grazie : fine .");
        assert_eq!(notes.len(), 5);
        assert!(notes.iter().all(|n| n.kind == NoteKind::SpaceBeforePunctuation));
        assert_eq!(notes.iter().map(|n| n.text.as_str()).collect::<Vec<_>>(), vec![",", "?", ";", ":", "."]);
        assert_eq!(it().check("Ciao, come va? Bene; grazie: fine."), Vec::new());
        // Puntini di sospensione, decimali e punteggiatura a inizio riga non si segnalano.
        assert_eq!(it().check("Ciao... 3.14\n  , nota"), Vec::new());
        assert_eq!(it().check("(ciao)."), Vec::new());
    }

    #[test]
    fn apostrophe_spacing_and_accent_errors_are_flagged() {
        let notes = it().check("l' acqua e l 'altra casa");
        assert_eq!(kinds(&notes), vec![NoteKind::Apostrophe, NoteKind::Apostrophe]);
        assert_eq!(it().check("l'acqua e l'altra casa"), Vec::new());

        let notes = it().check("perche' non e' piu' cosi'");
        assert_eq!(notes.len(), 4);
        assert!(notes.iter().all(|n| n.kind == NoteKind::Apostrophe));
        assert_eq!(notes[0].suggestions, vec!["perché".to_string()]);
        assert_eq!(notes[1].suggestions, vec!["è".to_string()]);
        assert_eq!(notes[2].suggestions, vec!["più".to_string()]);
        assert_eq!(notes[3].suggestions, vec!["così".to_string()]);

        let notes = it().check("qual'è il problema");
        assert_eq!(notes.len(), 1);
        assert_eq!(notes[0].kind, NoteKind::Apostrophe);
        assert_eq!(notes[0].suggestions, vec!["qual è".to_string()]);
        // "po'" è corretto, l'apostrofo curvo è gestito.
        assert_eq!(it().check("un po' d'acqua, l’utente"), Vec::new());
        // In inglese l'apostrofo in coda (possessivo) non è un errore d'accento.
        assert_eq!(en().check("the users' files and it's fine"), Vec::new());
    }

    #[test]
    fn code_in_backticks_and_paths_are_exempt() {
        let text = "Controlla `fn main() { let qwzx = 1; }` e ``a `b` c`` in src/entity/prompt/spell.rs, Cargo.toml, https://example.com/x e C:\\dev\\x.rs, sha256sum e prompt_view.rs";
        assert_eq!(it().check(text), Vec::new(), "{:?}", it().check(text));
        assert_eq!(it().check("`qwerty` e `due ``backtick`` qui`"), Vec::new());
        // Codice in backtick non chiuso: esente fino a fine testo.
        assert_eq!(it().check("vedi `qwerty non chiuso"), Vec::new());
        // Parole normali fuori restano controllate.
        let notes = it().check("`qwerty` qwerty");
        assert_eq!(notes.len(), 1);
        assert_eq!(notes[0].text, "qwerty");
        // L'apostrofo dentro il codice non viene segnalato.
        assert_eq!(it().check("`perche' l' acqua`"), Vec::new());
    }

    #[test]
    fn ignore_per_workspace_and_add_to_dictionary_persist() {
        let mut config = Config::default();
        let mut workspace = WorkspaceSettings::default();
        let mut spell = Spell::from_config(&config, &workspace);
        assert!(spell.is_enabled());

        // Ignora una parola solo nel workspace.
        assert!(spell.ignore("Qwzx", &mut workspace));
        assert!(!spell.ignore("qwzx", &mut workspace));
        assert!(workspace.spell_ignored.contains("qwzx"));
        assert_eq!(spell.check("qwzx qwzy"), vec![Note {
            kind: NoteKind::UnknownWord,
            start: 5,
            end: 9,
            text: "qwzy".to_string(),
            suggestions: spell.suggest("qwzy"),
        }]);
        let another = Spell::from_config(&config, &WorkspaceSettings::default());
        assert_eq!(another.check("qwzx").len(), 1, "ignorata solo nel suo workspace");
        // Persistenza del workspace.
        let json = serde_json::to_string(&workspace).unwrap();
        let back: WorkspaceSettings = serde_json::from_str(&json).unwrap();
        assert_eq!(back.spell_ignored, workspace.spell_ignored);
        assert!(json.contains("qwzx"));

        // Aggiungi al dizionario: vale per tutti e finisce in config.toml.
        assert!(spell.add_to_dictionary("Qwzy", &mut config, &mut workspace));
        assert!(!spell.add_to_dictionary("qwzy", &mut config, &mut workspace));
        assert_eq!(config.spell_dictionary, vec!["qwzy".to_string()]);
        assert_eq!(spell.check("qwzx qwzy"), Vec::new());
        let another = Spell::from_config(&config, &WorkspaceSettings::default());
        assert_eq!(another.check("qwzy"), Vec::new());
        // Una parola già nel dizionario incorporato non si aggiunge.
        assert!(!spell.add_to_dictionary("casa", &mut config, &mut workspace));

        let toml = toml::to_string_pretty(&config).unwrap();
        assert!(toml.contains("spell_dictionary"));
        let reparsed: Config = toml::from_str(&toml).unwrap();
        assert_eq!(reparsed.spell_dictionary, vec!["qwzy".to_string()]);

        // Una parola aggiunta al dizionario esce dalle ignorate del workspace.
        assert!(spell.ignore("asdf", &mut workspace));
        assert!(spell.add_to_dictionary("asdf", &mut config, &mut workspace));
        assert!(!workspace.spell_ignored.contains("asdf"));
        assert!(!spell.unignore("asdf", &mut workspace));
    }

    #[test]
    fn disable_switch_stops_all_notes_and_saves_in_config() {
        let mut config = Config::default();
        let workspace = WorkspaceSettings::default();
        assert!(config.spell_check);
        assert!(config.spell_dictionary.is_empty());
        let mut spell = Spell::from_config(&config, &workspace);
        assert!(!spell.check("qwerty , perche'").is_empty());

        assert!(spell.set_enabled(false, &mut config));
        assert!(!spell.is_enabled());
        assert_eq!(spell.check("qwerty , perche'"), Vec::new());
        let toml = toml::to_string_pretty(&config).unwrap();
        assert!(toml.contains("spell_check = false"));
        let back: Config = toml::from_str(&toml).unwrap();
        assert!(!back.spell_check);
        assert!(back.spell_dictionary.is_empty(), "dizionario vuoto non scritto");
        // File senza chiave: controllo attivo di default.
        assert!(toml::from_str::<Config>("").unwrap().spell_check);
        assert!(toml::from_str::<Config>("spell_check = false\n").unwrap().spell_check == false);
        assert!(toml::from_str::<Config>("spell_check = false\n").unwrap().spell_dictionary.is_empty());
    }

    #[test]
    fn custom_dictionary_words_are_known_everywhere() {
        let config = Config { spell_dictionary: vec!["Spritzer".into(), "qwerty".into()], ..Default::default() };
        let spell = Spell::from_config(&config, &WorkspaceSettings::default());
        assert_eq!(spell.check("qwerty Spritzer"), Vec::new());
        assert_eq!(spell.custom_words().collect::<Vec<_>>(), vec!["qwerty", "spritzer"]);
    }

    #[test]
    fn empty_text_and_boundaries() {
        assert_eq!(it().check(""), Vec::new());
        assert_eq!(it().check("   \n\t  "), Vec::new());
        assert_eq!(it().check("123 456 @#"), Vec::new());
        let notes = it().check("qwerty");
        assert_eq!(notes.len(), 1);
        assert_eq!((notes[0].start, notes[0].end), (0, 6));
        // Intervalli UTF-8 validi anche con accenti prima della parola.
        let text = "è qwerty";
        let notes = it().check(text);
        assert_eq!(notes.len(), 1);
        assert_eq!(&text[notes[0].start..notes[0].end], "qwerty");
        // Parola in maiuscolo: si confronta in minuscolo, la segnalazione tiene l'originale.
        let notes = it().check("Qwerty");
        assert_eq!(notes.len(), 1);
        assert_eq!(notes[0].text, "Qwerty");
    }

    #[test]
    fn ignore_of_known_word_is_refused() {
        let mut workspace = WorkspaceSettings::default();
        let mut spell = it();
        assert!(!spell.ignore("casa", &mut workspace));
        assert!(workspace.spell_ignored.is_empty());
        assert!(!spell.ignore("   ", &mut workspace));
        assert!(workspace.spell_ignored.is_empty());
    }

    #[test]
    fn apostrophe_rules_do_not_fire_in_english_accent_map() {
        // Possessivo plurale, contrazione e virgolette in inglese non sono errori.
        assert_eq!(en().check("because' and 'hello"), Vec::new());
        assert_eq!(en().check("the users' files and it's fine"), Vec::new());
        // Lo spazio dopo l'apostrofo si segnala solo se il prefisso è eliso (`l' acqua`).
        assert_eq!(it().check("perche' non c'è"), vec![Note {
            kind: NoteKind::Apostrophe,
            start: 0,
            end: 7,
            text: "perche'".to_string(),
            suggestions: vec!["perché".to_string()],
        }]);
    }

    #[test]
    fn every_spelling_kind_offers_a_correction_and_all_apply_together() {
        let text = "Città: caza e perche' PARola l' acqua , fine";
        let notes = it().check(text);
        for kind in [
            NoteKind::UnknownWord,
            NoteKind::DoubleCapital,
            NoteKind::SpaceBeforePunctuation,
            NoteKind::Apostrophe,
        ] {
            assert!(notes.iter().any(|n| n.kind == kind), "manca {kind:?}: {notes:?}");
        }
        assert!(notes.iter().all(|n| !n.suggestions.is_empty()), "{notes:?}");
        // Gli intervalli delle correzioni restano sui confini UTF-8 e includono gli spazi tolti.
        for n in &notes {
            assert!(text.is_char_boundary(n.start) && text.is_char_boundary(n.end), "{n:?}");
        }
        let fixed = apply_first_suggestions(text, &notes).expect("correzioni");
        assert_eq!(fixed, "Città: casa e perché Parola l'acqua, fine");
    }

    #[test]
    fn repeated_words_and_utf8_offsets_are_all_corrected_in_one_pass() {
        let text = "è caza, caza";
        let notes = it().check(text);
        let caza: Vec<_> = notes.iter().filter(|n| n.text == "caza").collect();
        assert_eq!(caza.len(), 2, "{notes:?}");
        for n in &caza {
            assert_eq!(&text[n.range()], "caza");
            assert_eq!(n.suggestions.first().map(String::as_str), Some("casa"));
        }
        let fixed = apply_first_suggestions(text, &notes).unwrap();
        assert_eq!(fixed, "è casa, casa");
    }

    #[test]
    fn backticks_and_paths_stay_intact_while_text_around_is_corrected() {
        let text = "`caza , perche'` e src/entity/caza.rs, Cargo.toml, caza";
        let notes = it().check(text);
        assert_eq!(notes.len(), 1, "{notes:?}");
        assert_eq!(notes[0].text, "caza");
        let fixed = apply_first_suggestions(text, &notes).unwrap();
        assert_eq!(fixed, "`caza , perche'` e src/entity/caza.rs, Cargo.toml, casa");
    }

    #[test]
    fn english_words_are_corrected_and_words_without_suggestions_stay() {
        let notes = en().check("helo wrod");
        assert_eq!(notes.len(), 2);
        assert_eq!(apply_first_suggestions("helo wrod", &notes).as_deref(), Some("hello word"));
        let notes = en().check("qqqqqq");
        assert_eq!(notes.len(), 1);
        assert!(notes[0].suggestions.is_empty(), "{:?}", notes[0].suggestions);
        assert_eq!(apply_first_suggestions("qqqqqq", &notes), None);
    }

    #[test]
    fn overlapping_or_invalid_edits_are_skipped() {
        let text = "abc";
        assert_eq!(
            apply_edits(text, vec![(0..2, "X".into()), (1..3, "Y".into())]),
            Some("aY".into()),
            "si applica l'intervallo più a destra e si salta quello che si sovrappone"
        );
        assert_eq!(apply_edits(text, vec![(0..9, "X".into())]), None);
        assert_eq!(apply_edits(text, vec![(0..1, "a".into())]), None);
        assert_eq!(apply_edits("è abc", vec![(0..2, "e".into()), (3..4, "d".into())]), Some("e dbc".into()));
    }
}
