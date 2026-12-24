//! Controllo ortografico e grammaticale del testo della finestra del prompt (Prima).
//!
//! Regole pure, senza UI né motori: se una parola esiste e quali forme le somigliano lo dice un
//! [`Lexicon`] dato da chi chiama (dizionari Hunspell italiano e
//! inglese, in `boundary::system::spell`). Qui si decide cosa controllare, in che lingua e in
//! che ordine proporre le forme.
//!
//! - La lingua si riconosce frase per frase ([`super::spell_lang`]); una parola è buona se esiste
//!   in italiano o in inglese, nel vocabolario tecnico o nel dizionario personale.
//! - Non si segnalano sigle, identificatori (`statusLine`), nomi con la maiuscola a metà frase,
//!   verbi del mestiere coniugati (`committato`), codice fra backtick, percorsi, URL e parole con
//!   cifre o `_`.
//! - Oltre alle parole sconosciute: accenti dimenticati o sbagliati, doppie maiuscole, spazio prima
//!   della punteggiatura e apostrofi errati.
//!
//! Il lessico può non sapere ancora qualcosa ([`Verdict::Pending`]): quella parola non dà note e
//! il controllo si rifà quando la risposta arriva. Le parole ignorate stanno nel workspace
//! ([`WorkspaceSettings::spell_ignored`]), il dizionario personale e l'accensione in
//! `config.toml` (`spell_check`, `spell_dictionary`).

use std::collections::BTreeSet;
use std::ops::Range;

use crate::entity::config::Config;
use crate::entity::i18n::Lang;
use crate::entity::workspace_settings::WorkspaceSettings;

use super::spell_lang::{self as rules, Casing};
use super::spell_rank;
use super::words_en::WORDS as WORDS_EN;
use super::words_it::WORDS as WORDS_IT;
use super::words_tech::WORDS as WORDS_TECH;

/// Numero massimo di suggerimenti restituiti per una parola sconosciuta.
pub const MAX_SUGGESTIONS: usize = 3;
/// Lunghezza minima (in lettere) di una parola controllata: le parole di 1-2 lettere si saltano.
pub const MIN_WORD_CHARS: usize = 3;
/// Costo oltre il quale le forme della lingua della frase non convincono e si guarda anche l'altra.
const FAR_FORM: f32 = 0.9;
/// Svantaggio delle forme dell'altra lingua.
const FOREIGN: f32 = 0.35;

/// Costo massimo di una correzione fatta senza chiedere: un errore di battitura.
const SURE_COST: f32 = 0.95;
/// Distacco minimo dalla seconda forma: sotto, la parola è dubbia.
const SURE_GAP: f32 = 0.14;
/// Costo sotto il quale una forma attesa basta da sola, senza chiedere ai dizionari.
const SURE_HINT: f32 = 0.3;

/// Come leggere una parola nella copia interna dell'analisi della prosa.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Correction {
    /// Va bene com'è.
    Known,
    /// Una forma sola è molto più probabile delle altre.
    To(String),
    /// Sembra sbagliata, ma non si capisce che parola fosse.
    Unsure,
    /// Il lessico non ha ancora risposto.
    Pending,
}

/// Quello che chi chiama [`Spell::correct`] sa del posto della parola.
pub struct Expected<'a> {
    /// Forme vicine che lì ci si aspetta.
    pub forms: &'a [String],
    /// Quanto una forma è attesa (sopra zero) o fuori posto (sotto).
    pub weigh: &'a dyn Fn(&str) -> f32,
    /// Due forme fra cui non serve scegliere: `nel` e `nei`, `riga` e `righe`.
    pub alike: &'a dyn Fn(&str, &str) -> bool,
}

/// Del posto non si sa niente.
impl Default for Expected<'_> {
    fn default() -> Self {
        Expected { forms: &[], weigh: &|_| 0.0, alike: &|_, _| false }
    }
}

/// Cosa dice il lessico di una parola in una lingua.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Known,
    Unknown,
    /// Non ancora saputo: la risposta arriva dopo.
    Pending,
    /// Per questa lingua non c'è un motore.
    Missing,
}

/// Dizionari delle lingue. Le chiamate non devono bloccare: quello che non si sa ancora è
/// `Pending` (o `None`) e chi fornisce il lessico lo cerca in sottofondo.
pub trait Lexicon {
    /// Se la parola, in minuscolo, esiste nella lingua.
    fn verdict(&self, word: &str, lang: Lang) -> Verdict;
    /// Forme vicine alla parola, dalla più probabile per il motore; `None` se non ancora pronte.
    fn forms(&self, word: &str, lang: Lang) -> Option<Vec<String>>;
}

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

/// Controllore ortografico con le parole personalizzate e ignorate di un workspace. `lang` è la
/// lingua delle frasi in cui non se ne riconosce una (di solito quella dell'interfaccia).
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

    /// Controlla `text` e restituisce le segnalazioni ordinate per posizione. `skip` sono gli
    /// intervalli da non guardare (materiale incollato).
    pub fn check(&self, text: &str, skip: &[Range<usize>], lexicon: &dyn Lexicon) -> Vec<Note> {
        if !self.enabled || text.is_empty() {
            return Vec::new();
        }
        let mut exempt = exempt_ranges(text);
        exempt.extend(skip.iter().cloned());
        let mut notes = Vec::new();
        self.scan_words(text, &exempt, lexicon, &mut notes);
        self.scan_punctuation(text, &exempt, &mut notes);
        self.scan_apostrophe_spacing(text, &exempt, &mut notes);
        notes.sort_by_key(|n| (n.start, n.end, note_order(n.kind)));
        notes.dedup_by(|a, b| a.kind == b.kind && a.start == b.start && a.end == b.end);
        notes
    }

    /// Forme proposte per una parola sconosciuta in una frase in `lang`, dalla più probabile, con
    /// le maiuscole di quella scritta. `None` se il lessico non le ha ancora.
    fn suggest(&self, typed: &str, lang: Lang, lexicon: &dyn Lexicon) -> Option<Vec<String>> {
        let mut out: Vec<String> = Vec::new();
        for (_, form) in self.ranked(&normalize_word(typed), lang, lexicon)? {
            let form = rules::match_case(&form, typed);
            if out.len() < MAX_SUGGESTIONS && !out.contains(&form) && !self.ignored.contains(&form) {
                out.push(form);
            }
        }
        Some(out)
    }

    /// Come leggere `word`, scritta in una frase in `lang`, nella copia interna dell'analisi della
    /// prosa ([`super::prose::normalize`]). Corregge solo se la prima forma è a un errore comune di
    /// distanza e stacca la seconda. Vale anche con il controllo ortografico spento.
    ///
    /// Se una forma di `expected` basta, non si aspettano i suggerimenti dei dizionari, che sono lenti.
    pub fn correct(&self, word: &str, lang: Lang, lexicon: &dyn Lexicon, expected: &Expected) -> Correction {
        let lower = normalize_key(word);
        if lower.chars().count() < MIN_WORD_CHARS || self.custom.contains(&lower) || self.ignored.contains(&lower) {
            return Correction::Known;
        }
        if let Some(fix) = rules::slip(&lower, lang) {
            return Correction::To(fix.to_string());
        }
        match self.verdict(&lower, lang, lexicon) {
            Verdict::Known | Verdict::Missing => return Correction::Known,
            Verdict::Pending => return Correction::Pending,
            Verdict::Unknown => {}
        }
        let weigh = expected.weigh;
        let mut found: Vec<(f32, String)> =
            expected.forms.iter().map(|f| (spell_rank::cost(&lower, f) - weigh(f), f.clone())).collect();
        if let Some(form) = clear(&mut found, SURE_HINT, expected.alike) {
            return Correction::To(form);
        }
        let Some(ranked) = self.ranked(&lower, lang, lexicon) else { return Correction::Pending };
        found.extend(ranked.into_iter().map(|(cost, form)| {
            let weight = weigh(&form);
            // Una forma attesa ha il suo peso: non contano né il posto nell'elenco né se è comune.
            (if weight > 0.0 { spell_rank::cost(&lower, &form) } else { cost } - weight, form)
        }));
        clear(&mut found, SURE_COST, expected.alike).map_or(Correction::Unsure, Correction::To)
    }

    /// Forme vicine a una parola in minuscolo con il loro costo, dalla più probabile. `None` se il
    /// lessico non le ha ancora.
    fn ranked(&self, lower: &str, lang: Lang, lexicon: &dyn Lexicon) -> Option<Vec<(f32, String)>> {
        let mut forms = lexicon.forms(lower, lang)?;
        let near = |forms: &mut Vec<String>, more: Vec<String>| {
            for f in more {
                if !forms.contains(&f) {
                    forms.push(f);
                }
            }
        };
        near(&mut forms, spell_rank::near_common(lower, lang));
        near(&mut forms, spell_rank::near(lower, WORDS_TECH));
        near(&mut forms, spell_rank::near(lower, self.custom.iter().map(String::as_str)));
        let mut ranked = spell_rank::rank(lower, &forms);
        if ranked.first().is_none_or(|(cost, _)| *cost > FAR_FORM) {
            // Parola dell'altra lingua dentro la frase (`il brwoser`).
            let other = if lang == Lang::It { Lang::En } else { Lang::It };
            let mut more = lexicon.forms(lower, other)?;
            near(&mut more, spell_rank::near_common(lower, other));
            ranked.extend(spell_rank::rank(lower, &more).into_iter().map(|(cost, f)| (cost + FOREIGN, f)));
            ranked.sort_by(|a, b| a.0.total_cmp(&b.0));
        }
        Some(ranked)
    }

    fn is_in_base(&self, word: &str) -> bool {
        is_listed(word) && rules::known_slip(word).is_none() && rules::wrong_accent(word).is_none()
    }

    /// Parola buona senza chiedere al lessico: personale, ignorata, comune o del mestiere.
    fn is_known_plain(&self, word: &str) -> bool {
        self.custom.contains(word) || self.ignored.contains(word) || is_listed(word) || rules::is_conjugated_jargon(word)
    }

    /// Verdetto su una parola senza apostrofi, in minuscolo: basta che esista in una lingua.
    pub fn verdict(&self, word: &str, lang: Lang, lexicon: &dyn Lexicon) -> Verdict {
        if self.is_known_plain(word) {
            return Verdict::Known;
        }
        let known = |w: &str| {
            let (it, en) = (lexicon.verdict(w, Lang::It), lexicon.verdict(w, Lang::En));
            if it == Verdict::Known || en == Verdict::Known {
                return Verdict::Known;
            }
            if it == Verdict::Pending || en == Verdict::Pending {
                return Verdict::Pending;
            }
            // Senza il motore della lingua della frase non si può dire che la parola è sbagliata.
            if lang == Lang::It { it } else { en }
        };
        match known(word) {
            Verdict::Unknown => match rules::compound_rest(word) {
                Some(rest) if self.is_known_plain(rest) => Verdict::Known,
                Some(rest) => known(rest),
                None => Verdict::Unknown,
            },
            v => v,
        }
    }

    fn scan_words(&self, text: &str, exempt: &[Range<usize>], lexicon: &dyn Lexicon, notes: &mut Vec<Note>) {
        let words = words(text, exempt);
        let mut lang = self.lang;
        let mut from = 0;
        while from < words.len() {
            let mut to = from + 1;
            while to < words.len() && !rules::ends_sentence(&text[words[to - 1].end..words[to].start]) {
                to += 1;
            }
            let weights = words[from..to].iter().flat_map(|w| rules::apostrophe_parts(&text[w.clone()])).map(|(_, part)| {
                let w = part.to_lowercase();
                let known = |l| w.chars().count() >= MIN_WORD_CHARS && lexicon.verdict(&w, l) == Verdict::Known;
                rules::language_weight(&w, known(Lang::It), known(Lang::En))
            });
            lang = rules::sentence_language(weights, lang);
            for i in from..to {
                let starts = i == 0 || rules::allows_capital(&text[words[i - 1].end..words[i].start]);
                self.check_word(&text[words[i].clone()], words[i].start, starts, lang, lexicon, notes);
            }
            from = to;
        }
    }

    /// Controlla una parola (con gli eventuali apostrofi attorno). `starts`: la maiuscola iniziale
    /// è dovuta alla posizione, non a un nome proprio.
    fn check_word(&self, raw: &str, start: usize, starts: bool, lang: Lang, lexicon: &dyn Lexicon, notes: &mut Vec<Note>) {
        let lead = raw.len() - raw.trim_start_matches(is_apostrophe).len();
        let trail = raw.trim_end_matches(is_apostrophe).len();
        if lead >= trail {
            return;
        }
        let token = &raw[lead..trail];
        let lower = normalize_word(raw);
        let key = lower.trim_matches('\'');
        if [lower.as_str(), key].iter().any(|w| self.ignored.contains(*w) || self.custom.contains(*w)) {
            return;
        }
        let mut push = |kind, range: Range<usize>, suggestions| {
            let (s, e) = (range.start, range.end);
            notes.push(Note { kind, start: start + s, end: start + e, text: raw[s..e].to_string(), suggestions });
        };

        // Con l'elisione conta la parola dopo l'apostrofo (`dell'API`).
        let core = rules::apostrophe_parts(token).into_iter().map(|(_, p)| p).max_by_key(|p| p.len()).unwrap_or(token);
        match rules::casing(core) {
            Casing::Acronym | Casing::Identifier => return,
            // `PARola` è un errore, `ConPTY` un nome: dipende da se la parola esiste.
            Casing::DoubleCapital => {
                if !rules::is_technical(key) && self.verdict(key, lang, lexicon) == Verdict::Known {
                    push(NoteKind::DoubleCapital, lead..trail, vec![fix_double_capital(token)]);
                }
                return;
            }
            Casing::Plain => {}
        }

        let italian = lang == Lang::It;
        // Apostrofo errato: forma nota (`qual'è`) o apostrofo in coda al posto dell'accento
        // (`perche'`, `sara'`).
        if italian && lower.contains('\'') {
            if let Some(fix) = it_wrong_apostrophe(&lower) {
                return push(NoteKind::Apostrophe, lead..raw.len(), vec![rules::match_case(fix, token)]);
            }
            let base = lower.trim_end_matches('\'').trim_start_matches('\'');
            // Le virgolette semplici (`'casa'`) non sono accenti.
            if trail < raw.len() && lead == 0 && !base.contains('\'') {
                if let Some(fix) = it_accented_word(base) {
                    return push(NoteKind::Apostrophe, lead..raw.len(), vec![rules::match_case(fix, token)]);
                }
                if let Some(fix) = rules::accent_for_apostrophe(base)
                    && (rules::known_slip(base).is_some()
                        || (self.verdict(base, lang, lexicon) != Verdict::Known
                            && lexicon.verdict(&fix, Lang::It) == Verdict::Known))
                {
                    return push(NoteKind::Apostrophe, lead..raw.len(), vec![rules::match_case(&fix, token)]);
                }
            }
        }
        if let Some(fix) = rules::slip(key, lang) {
            return push(NoteKind::UnknownWord, lead..trail, vec![rules::match_case(fix, token)]);
        }

        // Nome proprio: la sola iniziale maiuscola a metà frase (non una parola gridata).
        let named = |part: &str| {
            let mut chars = part.chars();
            !starts && chars.next().is_some_and(char::is_uppercase) && chars.any(char::is_lowercase)
        };
        let letters = |part: &str| part.chars().filter(|c| c.is_alphabetic()).count();
        let mut parts = rules::apostrophe_parts(token);
        let mut whole: Option<Range<usize>> = None;
        if parts.len() > 1 {
            // Contrazioni e possessivi inglesi (`don't`, `it's`): si controlla solo la base.
            if !is_it_elided(&parts[0].1.to_lowercase()) || !italian {
                if en_contraction_base(key).is_some() || lexicon.verdict(key, Lang::En) == Verdict::Known {
                    return;
                }
                if parts.last().is_some_and(|(_, p)| matches!(p.to_lowercase().as_str(), "s" | "ll" | "re" | "ve" | "d" | "m" | "t")) {
                    parts.pop();
                }
            } else {
                // `un'altro`: tutte e due le parti esistono, insieme no.
                if parts.len() == 2
                    && parts[0].1.eq_ignore_ascii_case("un")
                    && lexicon.verdict(key, Lang::It) == Verdict::Unknown
                    && lexicon.verdict(&parts[1].1.to_lowercase(), Lang::It) == Verdict::Known
                    && lexicon.verdict(&parts[1].1.to_lowercase(), Lang::En) == Verdict::Unknown
                {
                    let split = format!("un {}", parts[1].1);
                    if lexicon.forms(key, Lang::It).is_some_and(|f| f.first().is_some_and(|f| f.eq_ignore_ascii_case(&split))) {
                        push(NoteKind::Apostrophe, lead..trail, vec![rules::match_case(&split, token)]);
                    }
                    return;
                }
                whole = Some(0..parts[0].0.end + 1);
                parts.remove(0);
            }
        }
        for (range, part) in parts {
            if letters(part) < MIN_WORD_CHARS || named(part) {
                continue;
            }
            if self.verdict(&part.to_lowercase(), lang, lexicon) != Verdict::Unknown {
                continue;
            }
            let Some(mut forms) = self.suggest(part, lang, lexicon) else { continue };
            // Con l'elisione la nota copre tutta la parola: `l'acqau` → `l'acqua`.
            let mut at = lead + range.start..lead + range.end;
            if let Some(prefix) = &whole {
                let prefix = token.get(prefix.clone()).unwrap_or_default();
                forms.iter_mut().for_each(|f| f.insert_str(0, prefix));
                at.start = lead;
            }
            return push(NoteKind::UnknownWord, at, forms);
        }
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

/// La forma meno costosa, se costa poco e stacca la seconda che non vuol dire lo stesso.
fn clear(forms: &mut [(f32, String)], most: f32, alike: &dyn Fn(&str, &str) -> bool) -> Option<String> {
    forms.sort_by(|a, b| a.0.total_cmp(&b.0));
    let (cost, form) = forms.first()?;
    let other = |f: &str| !f.eq_ignore_ascii_case(form) && !alike(form, f);
    let second = forms.iter().find(|(_, f)| other(f)).map_or(f32::MAX, |s| s.0);
    (*cost <= most && second - cost >= SURE_GAP).then(|| form.clone())
}

fn note_order(kind: NoteKind) -> u8 {
    match kind {
        NoteKind::DoubleCapital => 0,
        NoteKind::Apostrophe => 1,
        NoteKind::UnknownWord => 2,
        NoteKind::SpaceBeforePunctuation => 3,
    }
}

/// Vero se la parola è fra quelle comuni di una lingua o nel vocabolario tecnico.
fn is_listed(word: &str) -> bool {
    [WORDS_IT, WORDS_EN, WORDS_TECH].iter().any(|list| list.binary_search(&word).is_ok())
}

/// Intervalli delle parole di `text` fuori da `exempt`: lettere e apostrofi.
fn words(text: &str, exempt: &[Range<usize>]) -> Vec<Range<usize>> {
    let mut out: Vec<Range<usize>> = Vec::new();
    let mut open: Option<usize> = None;
    for (i, c) in text.char_indices() {
        let inside = (c.is_alphabetic() || is_apostrophe(c)) && !exempt_at(i, exempt);
        match (inside, open) {
            (true, None) => open = Some(i),
            (false, Some(start)) => {
                out.push(start..i);
                open = None;
            }
            _ => {}
        }
    }
    out.extend(open.map(|start| start..text.len()));
    out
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
            | "quant" | "tant" | "mezz" | "buon" | "ch" | "dov" | "cos" | "com" | "quand" | "neanch" | "nient"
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
        "un'altro" => "un altro",
        "c'e" | "c'e'" => "c'è",
        "cos'e" | "cos'e'" => "cos'è",
        "dov'e" | "dov'e'" => "dov'è",
        "com'e" | "com'e'" => "com'è",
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
        // La punteggiatura in coda (`utils.ts:`) non fa parte del percorso.
        let len = rest.trim_end_matches(|c| !is_path_char(c) || matches!(c, ':' | '.')).len();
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

/// Lessico finto dei test: parole date, risposte immediate.
#[cfg(test)]
pub(crate) mod fake {
    use super::*;

    pub struct Words {
        pub it: Vec<&'static str>,
        pub en: Vec<&'static str>,
        /// Verdetto delle parole che non ci sono (`Unknown`, `Pending`).
        pub otherwise: Verdict,
        /// Senza motore italiano.
        pub no_italian: bool,
    }

    impl Words {
        pub fn new(it: &[&'static str], en: &[&'static str]) -> Self {
            Self { it: it.to_vec(), en: en.to_vec(), otherwise: Verdict::Unknown, no_italian: false }
        }

        fn list(&self, lang: Lang) -> impl Iterator<Item = &'static str> {
            let (own, base) = if lang == Lang::It { (&self.it, WORDS_IT) } else { (&self.en, WORDS_EN) };
            own.iter().copied().chain(base.iter().copied()).collect::<Vec<_>>().into_iter()
        }
    }

    impl Lexicon for Words {
        fn verdict(&self, word: &str, lang: Lang) -> Verdict {
            if lang == Lang::It && self.no_italian {
                Verdict::Missing
            } else if self.list(lang).any(|w| w == word) {
                Verdict::Known
            } else {
                self.otherwise
            }
        }

        fn forms(&self, word: &str, lang: Lang) -> Option<Vec<String>> {
            if self.otherwise == Verdict::Pending {
                return None;
            }
            let near = |w: &&str| spell_rank::typing_distance(word, w) <= 1.3;
            Some(self.list(lang).filter(near).map(str::to_string).collect())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::fake::Words;
    use super::*;

    /// Un controllore con il lessico finto, per scrivere `it().check(testo)`.
    struct With(Spell, Words);

    impl With {
        fn check(&self, text: &str) -> Vec<Note> {
            self.0.check(text, &[], &self.1)
        }

        fn first(&self, text: &str) -> Vec<(String, String)> {
            self.check(text).into_iter().map(|n| (n.text, n.suggestions.into_iter().next().unwrap_or_default())).collect()
        }
    }

    fn lexicon() -> Words {
        Words::new(
            &["carrello", "aggiorna", "mostra", "messaggio", "risposta", "correggi", "sarà", "bontà", "sara", "pero", "rosso", "apri"],
            &["basket", "browser", "received", "message", "wrong", "parser", "update", "don't"],
        )
    }

    fn it() -> With {
        With(Spell::new(Lang::It, true, Vec::new(), Vec::new()), lexicon())
    }

    fn en() -> With {
        With(Spell::new(Lang::En, true, Vec::new(), Vec::new()), lexicon())
    }

    fn pairs(list: &[(&str, &str)]) -> Vec<(String, String)> {
        list.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect()
    }

    fn kinds(notes: &[Note]) -> Vec<NoteKind> {
        notes.iter().map(|n| n.kind).collect()
    }

    #[test]
    fn dictionaries_are_compact_sorted_and_lowercase() {
        for (lang, words) in [(Lang::It, WORDS_IT), (Lang::En, WORDS_EN)] {
            assert!(!words.is_empty());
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
    fn short_and_accented_single_words_do_not_noise() {
        assert_eq!(it().check("e è a un di da"), Vec::new());
        assert_eq!(en().check("a I in on to"), Vec::new());
        assert_eq!(it().check("perché più città così già può è"), Vec::new());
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
        let text = "Controlla `fn main() { let qwzx = 1; }` e ``a `b` c`` in src/entity/prompt/spell.rs, Cargo.toml: qwzx.ts. https://example.com/x e C:\\dev\\x.rs, sha256sum e prompt_view.rs";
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
        assert_eq!(spell.check("qwzx qwzy", &[], &lexicon()), vec![Note {
            kind: NoteKind::UnknownWord,
            start: 5,
            end: 9,
            text: "qwzy".to_string(),
            suggestions: Vec::new(),
        }]);
        let another = Spell::from_config(&config, &WorkspaceSettings::default());
        assert_eq!(another.check("qwzx", &[], &lexicon()).len(), 1, "ignorata solo nel suo workspace");
        // Persistenza del workspace.
        let json = serde_json::to_string(&workspace).unwrap();
        let back: WorkspaceSettings = serde_json::from_str(&json).unwrap();
        assert_eq!(back.spell_ignored, workspace.spell_ignored);
        assert!(json.contains("qwzx"));

        // Aggiungi al dizionario: vale per tutti e finisce in config.toml.
        assert!(spell.add_to_dictionary("Qwzy", &mut config, &mut workspace));
        assert!(!spell.add_to_dictionary("qwzy", &mut config, &mut workspace));
        assert_eq!(config.spell_dictionary, vec!["qwzy".to_string()]);
        assert_eq!(spell.check("qwzx qwzy", &[], &lexicon()), Vec::new());
        let another = Spell::from_config(&config, &WorkspaceSettings::default());
        assert_eq!(another.check("qwzy", &[], &lexicon()), Vec::new());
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
        assert!(!spell.check("qwerty , perche'", &[], &lexicon()).is_empty());

        assert!(spell.set_enabled(false, &mut config));
        assert!(!spell.is_enabled());
        assert_eq!(spell.check("qwerty , perche'", &[], &lexicon()), Vec::new());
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
        assert_eq!(spell.check("qwerty Spritzer", &[], &lexicon()), Vec::new());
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
        let mut spell = it().0;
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

    #[test]
    fn a_mixed_prompt_is_checked_in_both_languages() {
        // La lingua viene dalle parole di ogni frase, non da quella dell'interfaccia.
        for spell in [it(), en()] {
            let text = "Correggi il carello e aggiorna la rispsta. The recieved mesage is wrong.";
            assert_eq!(
                spell.first(text),
                pairs(&[("carello", "carrello"), ("rispsta", "risposta"), ("recieved", "received"), ("mesage", "message")])
            );
        }
        assert_eq!(en().first("the word dosent update"), pairs(&[("dosent", "doesn't")]));
        // Una parola dell'altra lingua è buona; se è sbagliata si propone lo stesso.
        assert_eq!(it().check("apri il browser e mostra il basket"), Vec::new());
        assert_eq!(it().first("apri il brwoser della finestra"), pairs(&[("brwoser", "browser")]));
    }

    #[test]
    fn missing_answers_or_engines_give_no_unknown_words() {
        let mut waiting = it();
        waiting.1.otherwise = Verdict::Pending;
        assert_eq!(waiting.check("la rispsta del server"), Vec::new());
        // Senza motore italiano le frasi italiane tengono solo le regole, quelle inglesi tutto.
        let mut english_only = it();
        english_only.1.no_italian = true;
        assert_eq!(english_only.first("la rispsta e' del server"), pairs(&[("e'", "è")]));
        assert_eq!(english_only.first("the recieved word"), pairs(&[("recieved", "received")]));
    }

    #[test]
    fn names_acronyms_identifiers_and_jargon_are_not_errors() {
        let text = "Apri Zorblax con ConPTY, statusLine, le APIs, dell'IME e il CDN: ho committato il worktree, è multiriga.";
        assert_eq!(kinds(&it().check(text)), Vec::new(), "{:?}", it().check(text));
        // A inizio frase la maiuscola non dice niente: la parola si controlla.
        assert_eq!(it().first("Rispsta del server"), pairs(&[("Rispsta", "Risposta")]));
        assert_eq!(it().first("la RISPSTA del server"), pairs(&[("RISPSTA", "RISPOSTA")]));
    }

    #[test]
    fn forgotten_and_wrong_accents_are_corrected_only_in_italian() {
        assert_eq!(
            it().first("cosi il pulsante sara rosso, perchè un pò di colore si può"),
            pairs(&[("cosi", "così"), ("sara", "sarà"), ("perchè", "perché"), ("pò", "po'")])
        );
        assert_eq!(it().first("la finestra sara' rosso e bonta'"), pairs(&[("sara'", "sarà"), ("bonta'", "bontà")]));
        assert_eq!(en().check("the word sara is not pero"), Vec::new());
    }

    #[test]
    fn elisions_are_checked_on_the_word_after_the_apostrophe() {
        assert_eq!(it().first("mostra l'acqau della casa"), pairs(&[("l'acqau", "l'acqua")]));
        assert_eq!(it().check("mostra l'hover e dell’update della casa"), Vec::new());
        assert_eq!(it().first("un'altro colore"), pairs(&[("un'altro", "un altro")]));
        assert_eq!(en().first("the parser's mesage doesn't update"), pairs(&[("mesage", "message")]));
    }

    #[test]
    fn skipped_ranges_are_left_alone() {
        let text = "la rispsta\nrispsta , fine";
        let found = it().0.check(text, &[11..text.len()], &it().1);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].range(), 3..10);
    }

    #[test]
    fn reading_a_word_corrects_only_sure_typos() {
        let read = |word: &str| it().0.correct(word, Lang::It, &lexicon(), &Expected::default());
        assert_eq!(read("carrello"), Correction::Known);
        assert_eq!(read("carello"), Correction::To("carrello".into()));
        assert_eq!(read("mesaggio"), Correction::To("messaggio".into()));
        assert_eq!(read("perchè"), Correction::To("perché".into()), "accento sempre sbagliato");
        assert_eq!(read("worktree"), Correction::Known, "parola del mestiere");
        assert_eq!(read("xqzwkt"), Correction::Unsure);
        assert_eq!(en().0.correct("recieved", Lang::En, &lexicon(), &Expected::default()), Correction::To("received".into()));
    }

    #[test]
    fn close_forms_leave_the_word_unsure() {
        // `casa` o `cosa`.
        assert_eq!(it().0.correct("chsa", Lang::It, &lexicon(), &Expected::default()), Correction::Unsure);
        // Il posto della parola decide.
        let weigh = |form: &str| if form == "casa" { 0.7 } else { 0.0 };
        let expected = Expected { weigh: &weigh, ..Expected::default() };
        assert_eq!(it().0.correct("chsa", Lang::It, &lexicon(), &expected), Correction::To("casa".into()));
    }

    #[test]
    fn an_expected_form_does_not_wait_for_the_dictionaries() {
        let mut waiting = lexicon();
        waiting.otherwise = Verdict::Unknown;
        let forms = ["non".to_string()];
        let weigh = |form: &str| if form == "non" { 0.7 } else { 0.0 };
        let expected = Expected { forms: &forms, weigh: &weigh, ..Expected::default() };
        assert_eq!(it().0.correct("nnon", Lang::It, &waiting, &expected), Correction::To("non".into()));
    }

    #[test]
    fn reading_a_word_works_with_the_checker_off_and_never_waits() {
        let off = Spell::new(Lang::It, false, vec!["Zorblax".into()], vec!["ordrs".into()]);
        assert_eq!(off.correct("carello", Lang::It, &lexicon(), &Expected::default()), Correction::To("carrello".into()));
        assert_eq!(off.correct("zorblax", Lang::It, &lexicon(), &Expected::default()), Correction::Known, "dizionario personale");
        assert_eq!(off.correct("ordrs", Lang::It, &lexicon(), &Expected::default()), Correction::Known, "ignorata nel workspace");
        let mut waiting = lexicon();
        waiting.otherwise = Verdict::Pending;
        assert_eq!(off.correct("carrozza", Lang::It, &waiting, &Expected::default()), Correction::Pending);
    }
}
