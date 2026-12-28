//! Copia interna del prompt con i refusi corretti: la leggono le regole e chi giudica.
//!
//! Il testo dell'utente non cambia: ogni parola corretta resta in [`Sentence::fixes`] e la mappa
//! della frase porta sempre al testo di partenza. Le parole che cambiano il senso (negazioni,
//! modali, condizioni, eccezioni) hanno un elenco proprio: il correttore salta le parole di una o
//! due lettere, e per lui `ont` è una parola inglese. Le altre le corregge [`Spell::correct`], che dal
//! posto della parola ([`Place`]) sa quali forme ci si aspetta.
//!
//! Limite: un refuso che dà una parola vera (`cam` per `can`) si riconosce solo in pochi posti certi,
//! come `mia` per `mai` davanti a un infinito.

mod familiar;
mod place;

use std::cell::Cell;
use std::collections::HashMap;
use std::ops::Range;
use std::sync::OnceLock;

use crate::entity::i18n::Lang;
use crate::entity::prompt::spell::{Correction, Expected, Lexicon, Spell, Verdict};
use crate::entity::prompt::spell_lang::{self, Casing};
use crate::entity::prompt::spell_rank::{is_near, typing_distance};
use crate::entity::prompt::{words_en, words_it, words_tech};

use super::clause::{self, Class};
use super::extract::{Token, TokenKind, tokens};
use super::lexicon::{self, Forms};
use super::{Action, Gender, Sentence, WordFix};
use place::{Denial, Order, Place};

/// Parole che cambiano il senso di una frase, con i refusi scritti a mano per le più corte: da
/// quattro lettere in giù una lettera sbagliata dà spesso un'altra parola.
const SENSE_IT: &[(&str, &str)] = &[
    ("non", "nn nno onn nonn nnon"),
    ("mai", "maai maii mmai"),
    ("solo", "slo soo sloo soloo ssolo sollo oslo"),
    ("devi", "dvei deiv edvi devvi deevi devii"),
    ("deve", "dvee deev edve devve deeve"),
    ("puoi", "puio puoii pouii pouoi upoi puooi"),
    ("dopo", "dpoo odpo dopoo doppo"),
    ("senza", ""),
    ("sempre", ""),
    ("nessuno", ""),
    ("nessuna", ""),
    ("nessun", ""),
    ("niente", ""),
    ("nulla", ""),
    ("tranne", ""),
    ("eccetto", ""),
    ("quando", ""),
    ("prima", ""),
    ("evita", ""),
    ("evitare", ""),
    ("vietato", ""),
    ("devono", ""),
    ("dovresti", ""),
    ("potresti", ""),
    ("soltanto", ""),
    ("solamente", ""),
    ("esclusivamente", ""),
    ("obbligatorio", ""),
    ("altrimenti", ""),
    ("oppure", ""),
    ("invece", ""),
];

const SENSE_EN: &[(&str, &str)] = &[
    ("not", "nto ont nott noot nnot"),
    ("must", "msut mst mustt muust umst musst mudt"),
    ("only", "onyl olny onlly noly ony onli onnly"),
    ("when", "wehn whne hwen whn whenn wheen"),
    ("don't", "do'nt donnt dotn dn't dnt don'y don'r dom't fon't don'tt"),
    ("doesn't", "does'nt dosen't doens't doesnt't"),
    ("can't", "ca'nt cna't can'y"),
    ("isn't", "is'nt ins't isnt't"),
    ("never", ""),
    ("always", ""),
    ("avoid", ""),
    ("without", ""),
    ("unless", ""),
    ("except", ""),
    ("until", ""),
    ("before", ""),
    ("after", ""),
    ("should", ""),
    ("cannot", ""),
    ("otherwise", ""),
    ("instead", ""),
];

/// Refusi generati che sono parole vere o nomi tecnici, e non si correggono.
const REAL_WORDS: &[&str] = &["avid", "nulls", "sena", "void"];

/// Tasti accanto sulla tastiera, riga per riga.
const ROWS: [&str; 3] = ["qwertyuiop", "asdfghjkl", "zxcvbnm"];

/// Refusi di una lettera delle parole che cambiano il senso, con la parola giusta.
fn sense_slips(lang: Lang) -> &'static HashMap<String, &'static str> {
    static TABLES: OnceLock<[HashMap<String, &'static str>; 2]> = OnceLock::new();
    let tables = TABLES.get_or_init(|| [slips_of(SENSE_IT), slips_of(SENSE_EN)]);
    &tables[usize::from(lang == Lang::En)]
}

fn slips_of(words: &'static [(&'static str, &'static str)]) -> HashMap<String, &'static str> {
    let mut out: HashMap<String, &'static str> = HashMap::new();
    for (word, slips) in words {
        out.extend(slips.split_whitespace().map(|s| (s.to_string(), *word)));
    }
    for (word, _) in words.iter().filter(|(w, _)| w.len() > 4 && !w.contains('\'')) {
        for typo in typos(word) {
            let real = words.iter().any(|(w, _)| *w == typo)
                || [words_it::WORDS, words_en::WORDS, words_tech::WORDS]
                    .iter()
                    .any(|l| l.binary_search(&typo.as_str()).is_ok())
                || REAL_WORDS.contains(&typo.as_str())
                || lexicon::knows(&typo);
            if !real {
                out.entry(typo).or_insert(word);
            }
        }
    }
    out
}

/// Errori di una lettera su una parola senza accenti: due scambiate, una mancante, una doppia, il
/// tasto accanto.
fn typos(word: &str) -> Vec<String> {
    let letters: Vec<char> = word.chars().collect();
    let mut out = Vec::new();
    for i in 0..letters.len() {
        let mut missing = letters.clone();
        missing.remove(i);
        out.push(missing);
        let mut double = letters.clone();
        double.insert(i, letters[i]);
        out.push(double);
        if i + 1 < letters.len() && letters[i] != letters[i + 1] {
            let mut swapped = letters.clone();
            swapped.swap(i, i + 1);
            out.push(swapped);
        }
        for near in neighbours(letters[i]) {
            let mut other = letters.clone();
            other[i] = near;
            out.push(other);
        }
    }
    out.into_iter().map(|l| l.into_iter().collect()).collect()
}

fn neighbours(c: char) -> Vec<char> {
    let mut out = Vec::new();
    for (r, row) in ROWS.iter().enumerate() {
        let Some(p) = row.find(c) else { continue };
        for (other, keys) in ROWS.iter().enumerate().filter(|(o, _)| o.abs_diff(r) <= 1) {
            // Sulla riga sotto i tasti sono spostati di mezzo posto a destra.
            let from = if other > r { p.saturating_sub(1) } else { p };
            let near = if other == r { p.saturating_sub(1)..p + 2 } else { from..from + 2 };
            out.extend(near.filter_map(|k| keys.chars().nth(k)).filter(|k| *k != c));
        }
    }
    out
}

/// Parola che cambia il senso, scritta con un errore: la forma giusta. Vale la lingua della frase;
/// nell'altra solo per le parole da quattro lettere in su (`unles` in una frase italiana).
fn sense_word(word: &str, lang: Lang) -> Option<&'static str> {
    if let Some(right) = sense_slips(lang).get(word) {
        return Some(right);
    }
    let other = if lang == Lang::It { Lang::En } else { Lang::It };
    let contraction = || spell_lang::english_slip(word).filter(|_| word.ends_with("nt"));
    contraction().or_else(|| sense_slips(other).get(word).copied().filter(|_| word.len() > 3))
}

/// Vero se la parola nega o limita: non si mette mai per approssimazione.
fn denies(word: &str) -> bool {
    let class = |lang| clause::grammar_class(word, lang);
    [Lang::It, Lang::En].iter().any(|l| matches!(class(*l), Some(Class::Neg | Class::Never | Class::NoDet)))
        || ["ne", "né", "se", "if", "senza", "without", "tranne", "eccetto", "except", "unless", "salvo"]
            .contains(&word)
}

/// Vantaggio di una parola che un prompt usa di continuo.
const FAMILIAR: f32 = 0.45;
/// Svantaggio di una parola dell'altra lingua.
const FOREIGN: f32 = 0.2;
/// Vantaggio in più delle parole più usate di tutte.
const TOP: f32 = 0.2;
/// Vantaggio di una parola grammaticale dove ce ne vuole una.
const GRAMMAR: f32 = 0.65;
/// Vantaggio di un verbo dove ce ne vuole uno.
const ORDER: f32 = 0.7;
/// Svantaggio di una forma rara: di una parola corta e sconosciuta è più probabile che sia un nome.
const RARE: f32 = 0.35;

/// Correzioni possibili di `word` in questo posto, senza chiedere ai dizionari; con il loro peso, se è il
/// posto a volerle.
fn guesses(word: &str, place: &Place) -> Vec<(String, f32)> {
    let lang = place.lang;
    let other = clause::other(lang);
    let mut out: Vec<(String, f32)> = Vec::new();
    let order = match place.order() {
        Order::Sure | Order::Bound => ORDER,
        Order::Maybe => ORDER - 0.15,
        Order::No => 0.0,
    };
    if order > 0.0 {
        for (l, less) in [(lang, 0.0), (other, 0.3)] {
            let forms = familiar::near_orders(word, l).into_iter();
            // Un verbo che non cambia niente (`mark`) è meno probabile di uno che lo fa.
            let plain = |f: &str| l == Lang::En && lexicon::action_of(f, l) == Action::Other && !familiar::is_top(f, l);
            out.extend(forms.map(|f| (f.to_string(), order - less - if plain(f) { 0.2 } else { 0.0 })));
        }
    }
    let leads = place.leads();
    let named = place.follows_an_article();
    let fits = |class: Class| match class {
        _ if order == ORDER || named => false,
        Class::Det | Class::Demo | Class::Di | Class::Prep | Class::And | Class::Or | Class::Rel | Class::But => leads,
        Class::Ask => leads,
        Class::Subject | Class::Clitic | Class::Possessive => false,
        _ => true,
    };
    let grammar = clause::grammar(lang).filter(|(w, c)| w.len() > 1 && fits(*c) && is_near(word, w));
    // `vanno` dopo `non` o davanti a un participio.
    let auxiliary = if place.takes_an_auxiliary() { GRAMMAR } else { FAMILIAR };
    out.extend(grammar.map(|(w, class)| (w.to_string(), if class == Class::Aux { auxiliary } else { GRAMMAR })));
    out.extend([lang, other].iter().flat_map(|l| familiar::near(word, *l)).map(|w| (w.to_string(), 0.0)));
    out
}

/// Quanto `form` è attesa al posto di `word` (sotto zero se lì non ci sta).
fn weight(word: &str, form: &str, near: &[(String, f32)], place: &Place) -> f32 {
    let here = near.iter().filter(|(f, _)| f == form).map(|(_, w)| *w).fold(0.0, f32::max);
    let tooled = place.takes_a_tool();
    let familiar = match form {
        // `mve` è `move`, non `me`.
        f if [Lang::It, Lang::En].iter().any(|l| clause::grammar_class(f, *l) == Some(Class::Subject)) => 0.1,
        // `yup` è una libreria, ma quasi sempre un refuso di `you`.
        f if lexicon::is_tool(f) && f.len() < 5 && !tooled => FAMILIAR / 2.0,
        f if familiar::is_familiar(f, place.lang) => FAMILIAR,
        f if lexicon::is_tech_name(f) => FAMILIAR,
        f if familiar::is_familiar(f, clause::other(place.lang)) => FAMILIAR - FOREIGN,
        _ => 0.0,
    };
    // All'inizio di una richiesta `spieghi` non ci sta, `spiegami` sì.
    let you = |v: &lexicon::VerbForm| {
        Forms(v.forms.0 & !Forms::SUBJUNCTIVE.0) == Forms::SECOND
            || lexicon::is_state(&v.lemma) && v.forms.has(Forms::SECOND)
    };
    let misfit = here == 0.0 && is_only_verb(form) && lexicon::italian_verbs(form).iter().all(you);
    let mut out = if misfit { 0.0 } else { here.max(familiar) };
    // `migr da npm`: `migra` prima di `migro`.
    if out > 0.0 && here == 0.0 && matches!(place.order(), Order::Sure | Order::Maybe) && is_only_verb(form) {
        out -= 0.1;
    }
    if out == 0.0 {
        out -= if word.chars().count() < 7 { RARE } else { RARE / 2.0 };
    } else if familiar::is_top(form, place.lang) {
        out += TOP;
    } else if here == 0.0 && familiar::is_top(form, clause::other(place.lang)) {
        out += TOP / 2.0;
    }
    if tooled {
        out += if lexicon::is_tool(form) {
            0.15
        } else if denies(form) {
            -0.3
        } else {
            0.0
        };
    }
    out - place.mismatch(form) - place.leaves(form)
}

/// La frase con i refusi corretti. `known_name` dice se una parola è un nome del progetto (indice
/// del workspace), da non toccare.
pub fn normalize(s: Sentence, spell: &Spell, lexicon: &dyn Lexicon, known_name: &dyn Fn(&str) -> bool) -> Sentence {
    let words = tokens(&s.text);
    let plain: Vec<&Token> = words.iter().filter(|t| t.kind == TokenKind::Word).collect();
    // In una frase gridata le maiuscole non dicono che una parola è una sigla.
    let shouted = plain.len() > 1 && plain.iter().all(|t| t.upper || t.text.chars().count() == 1);
    let mut edits: Vec<(Range<usize>, String)> = Vec::new();
    let mut unsure: Vec<Range<usize>> = Vec::new();
    let mut out = s;
    let pending = Cell::new(false);
    let verdict = |w: &str| {
        let found = spell.verdict(w, out.lang, lexicon);
        pending.set(pending.get() || found == Verdict::Pending);
        found
    };
    let mut done = 0;
    for (i, t) in words.iter().enumerate() {
        let place = Place { words: &words, at: i, lang: out.lang };
        // `aFi` sembra un identificatore.
        if t.kind == TokenKind::Code
            && let Some(right) = misplaced_capital(&out.text[t.range.clone()], &place)
        {
            edits.push((t.range.clone(), spell_lang::match_case(right, "Xx")));
        }
        if t.kind != TokenKind::Word {
            continue;
        }
        let raw = &out.text[t.range.clone()];
        let word = t.text.as_str();
        let personal = || spell.custom_words().chain(spell.ignored_words()).any(|w| w == word);
        if i < done
            || word.contains(|c: char| c == '-' || c.is_ascii_digit())
            || (t.upper && !shouted)
            || personal()
            || known_name(raw)
        {
            continue;
        }
        let slip = sense_word(word, out.lang).or_else(|| misplaced_capital(raw, &place));
        if let Some(right) = slip.or_else(|| place.common_slip()) {
            edits.push((t.range.clone(), spell_lang::match_case(right, raw)));
            continue;
        }
        match place.denial(&verdict) {
            Some(Denial::Certain(at, right)) => {
                let raw = if raw.chars().count() > 1 { raw } else { "" };
                edits.push((t.range.start..words[at.end - 1].range.end, spell_lang::match_case(&right, raw)));
                done = at.end;
                continue;
            }
            Some(Denial::Doubt) => {
                unsure.push(t.range.clone());
                continue;
            }
            None => {}
        }
        // Un nome proprio ha la maiuscola anche a metà frase.
        let starts = i == 0 || words[i - 1].is_punct();
        let named = t.capital && !starts && !shouted;
        if let Some(right) = Some(word).filter(|_| named).and_then(|w| tool_slip(w, &verdict)) {
            edits.push((t.range.clone(), spell_lang::match_case(right, raw)));
            continue;
        }
        if named || word.contains('\'') || !shouted && spell_lang::casing(raw) != Casing::Plain {
            continue;
        }
        // Il lessico di qui basta a dire che una parola esiste, senza aspettare i dizionari; gli
        // accenti dimenticati (`pero`, `sara`) sono parole vere che in un prompt non lo sono.
        if spell_lang::slip(word, out.lang).is_none()
            && (lexicon::knows(word) || lexicon::is_tech_name(&lexicon::english_singular(word)))
        {
            continue;
        }
        if spell_lang::slip(word, out.lang).is_none() && verdict(word) != Verdict::Unknown {
            continue;
        }
        let near = guesses(word, &place);
        // È fra le parole di casa, anche se i dizionari non la conoscono.
        if near.iter().any(|(form, _)| form == word) {
            continue;
        }
        let weigh = |form: &str| weight(word, form, &near, &place);
        let wanted = |form: &str| near.iter().any(|(f, weight)| f == form && *weight > 0.0);
        let forms: Vec<String> = near.iter().map(|(f, _)| f.clone()).collect();
        let expected = Expected { forms: &forms, weigh: &weigh, alike: &|a, b| alike(a, b, out.lang) };
        match spell.correct(word, out.lang, lexicon, &expected) {
            Correction::Known => {}
            // Una negazione vale solo se è nell'elenco o se la vuole il posto.
            Correction::To(form) if denies(&form) || !is_clear(word, &form, &place, wanted(&form)) => {
                unsure.push(t.range.clone())
            }
            Correction::To(form) => edits.push((t.range.clone(), spell_lang::match_case(&form, raw))),
            Correction::Unsure => unsure.push(t.range.clone()),
            Correction::Pending => pending.set(true),
        }
    }
    out.pending |= pending.get();
    apply(&mut out, &edits, unsure);
    out
}

/// Verbo italiano che non è anche un nome o un aggettivo.
fn is_only_verb(form: &str) -> bool {
    !lexicon::italian_verbs(form).is_empty()
        && lexicon::italian_nouns(form).is_empty()
        && lexicon::italian_adjective(form).is_none()
        && !lexicon::is_tech_name(form)
}

/// Due forme che si leggono allo stesso modo: la stessa preposizione con un altro articolo, lo stesso
/// nome al singolare e al plurale, lo stesso verbo scritto in due modi (`committa`, `commita`).
fn alike(a: &str, b: &str, lang: Lang) -> bool {
    match (clause::grammar_class(a, lang), clause::grammar_class(b, lang)) {
        (Some(x), Some(y)) => {
            // `sia` e `siano`, ma non `sono` e `stanno`.
            let same = if x == Class::Aux { 2 } else { 1 };
            let kept = matches!(x, Class::Det | Class::Di | Class::Prep | Class::Aux);
            x == y && kept && a.as_bytes().get(..same) == b.as_bytes().get(..same)
        }
        (None, None) => {
            let (x, y) = (lexicon::italian_verbs(a), lexicon::italian_verbs(b));
            let lemma = |w| lexicon::noun_lemma(w, lang, Gender::Unknown);
            x == y && (!x.is_empty() || lemma(a) == lemma(b))
        }
        _ => false,
    }
}

/// Vero se la correzione non può nascondere un nome che nessuno conosce: `gorm` dopo `usa` è una
/// libreria, non `form`. `wanted` se è il posto a volere quella forma.
fn is_clear(word: &str, form: &str, place: &Place, wanted: bool) -> bool {
    let distance = typing_distance(word, form);
    let length = word.chars().count();
    let tooled = place.takes_a_tool();
    if wanted && (!tooled || place.leads()) {
        return distance <= 1.0 || length > 6;
    }
    if tooled && lexicon::is_tool(form) {
        return distance <= 0.9;
    }
    // `preact` non è `react`: la prima lettera si sbaglia di rado, e non se ne aggiunge una. Un nome
    // in `-js` o `-db` è di una libreria.
    let beheaded = word.get(1..) == Some(form) || form.get(1..) == Some(word);
    if beheaded || ["js", "db", "sql", "ql", "kv"].iter().any(|end| word.ends_with(end)) {
        return false;
    }
    let most = match length {
        ..4 if !familiar::is_top(form, place.lang) => return false,
        ..7 if tooled => 0.5,
        ..7 => 0.9,
        _ => f32::MAX,
    };
    distance <= most
}

/// Nome di una tecnologia con un errore solo (`Vitrst`), se nessun dizionario lo conosce.
fn tool_slip(word: &str, verdict: &dyn Fn(&str) -> Verdict) -> Option<&'static str> {
    if word.len() < 4 || !word.is_ascii() || lexicon::knows(word) || verdict(word) != Verdict::Unknown {
        return None;
    }
    // In quattro lettere si riconosce solo uno scambio (`Jset`).
    let most = if word.len() < 5 { 0.6 } else { 0.8 };
    let near = |w: &&str| w.len() > 3 && w[..1] == word[..1] && typing_distance(word, w) <= most;
    let mut found = lexicon::tools().filter(near);
    found.next().filter(|_| found.next().is_none())
}

/// `aGgiungi`, `UUsa`: la maiuscola iniziale scambiata o ripetuta, se così diventa una parola che
/// può cominciare una richiesta.
fn misplaced_capital(raw: &str, place: &Place) -> Option<&'static str> {
    let chars: Vec<char> = raw.chars().collect();
    let [a, b, rest @ ..] = chars.as_slice() else { return None };
    if !b.is_uppercase() || rest.is_empty() || !rest.iter().all(|c| c.is_lowercase()) {
        return None;
    }
    let right: String = match a.is_uppercase() {
        true if a == b => [b].into_iter().chain(rest).collect(),
        true => return None,
        false => [b, a].into_iter().chain(rest).collect(),
    };
    let right = right.to_lowercase();
    let grammar = clause::grammar(place.lang).map(|(w, _)| w).find(|w| *w == right);
    grammar.or_else(|| lexicon::orders(place.lang).iter().map(String::as_str).find(|w| *w == right))
}

/// Scrive le correzioni nella copia della frase: testo, mappa e parole dubbie si spostano insieme.
fn apply(s: &mut Sentence, edits: &[(Range<usize>, String)], unsure: Vec<Range<usize>>) {
    let moved = |at: usize| {
        let delta: isize =
            edits.iter().take_while(|(r, _)| r.end <= at).map(|(r, to)| to.len() as isize - r.len() as isize).sum();
        at.saturating_add_signed(delta)
    };
    let mut text = String::with_capacity(s.text.len() + 8);
    let mut map: Vec<(usize, usize)> = s
        .map
        .iter()
        .filter(|(t, _)| !edits.iter().any(|(r, _)| r.start < *t && *t < r.end))
        .map(|(t, source)| (moved(*t), *source))
        .collect();
    let mut last = 0;
    for (range, to) in edits {
        let source = s.source_range(range.clone());
        let from = s.text[range.clone()].to_string();
        text.push_str(&s.text[last..range.start]);
        map.push((text.len(), source.start));
        text.push_str(to);
        map.push((text.len(), source.end));
        last = range.end;
        s.fixes.push(WordFix { range: source, from, to: to.clone() });
    }
    text.push_str(&s.text[last..]);
    map.sort_unstable();
    map.dedup();
    s.map = map;
    s.text = text;
    s.unsure.extend(unsure.into_iter().map(|r| moved(r.start)..moved(r.end)));
}

#[cfg(test)]
mod tests {
    use super::super::extract::sentences;
    use super::*;
    use crate::entity::prompt::spell::Verdict;
    use std::io::Read;

    /// I dizionari veri dell'applicazione, interrogati subito.
    struct Dictionaries {
        it: spellbook::Dictionary,
        en: spellbook::Dictionary,
    }

    fn dictionaries() -> &'static Dictionaries {
        static ALL: OnceLock<Dictionaries> = OnceLock::new();
        ALL.get_or_init(|| {
            let open = |name: &str| {
                let read = |ext: &str| {
                    let path = format!("{}/assets/spell/{name}.{ext}.gz", env!("CARGO_MANIFEST_DIR"));
                    let mut text = String::new();
                    flate2::read::GzDecoder::new(std::fs::File::open(path).unwrap()).read_to_string(&mut text).unwrap();
                    text
                };
                spellbook::Dictionary::new(&read("aff"), &read("dic")).unwrap()
            };
            Dictionaries { it: open("it"), en: open("en") }
        })
    }

    impl Dictionaries {
        fn of(&self, lang: Lang) -> &spellbook::Dictionary {
            if lang == Lang::It { &self.it } else { &self.en }
        }
    }

    impl Lexicon for Dictionaries {
        fn verdict(&self, word: &str, lang: Lang) -> Verdict {
            let capital = spell_lang::match_case(word, "Xx");
            let d = self.of(lang);
            if d.check(word) || d.check(&capital) { Verdict::Known } else { Verdict::Unknown }
        }

        fn forms(&self, word: &str, lang: Lang) -> Option<Vec<String>> {
            let mut out = Vec::new();
            self.of(lang).suggest(word, &mut out);
            Some(out)
        }
    }

    /// Dizionari che non hanno ancora risposto.
    struct Silent;

    impl Lexicon for Silent {
        fn verdict(&self, _: &str, _: Lang) -> Verdict {
            Verdict::Pending
        }

        fn forms(&self, _: &str, _: Lang) -> Option<Vec<String>> {
            None
        }
    }

    fn spell() -> Spell {
        Spell::new(Lang::It, false, ["pippo".to_string()], ["zzork".to_string()])
    }

    fn fixed(text: &str) -> Vec<Sentence> {
        sentences(text, &[], Lang::It)
            .into_iter()
            .map(|s| normalize(s, &spell(), dictionaries(), &|w| w == "Ordnie"))
            .collect()
    }

    fn read(text: &str) -> String {
        fixed(text).into_iter().map(|s| s.text).collect::<Vec<_>>().join(". ")
    }

    #[test]
    fn words_that_change_the_sense_are_read_right() {
        for (typed, right) in [
            ("Nn aggiungere dipendenze", "Non aggiungere dipendenze"),
            ("nno toccare i test", "non toccare i test"),
            ("onn committare", "non committare"),
            ("Do nto add dependencies", "Do not add dependencies"),
            ("Do ont touch the tests", "Do not touch the tests"),
            ("Dont touch the tests", "Don't touch the tests"),
            ("Usa slo tokio", "Usa solo tokio"),
            ("Usa sempr i tipi", "Usa sempre i tipi"),
            ("Alwyas use the types", "Always use the types"),
            ("Aggiorna tutto trnne i test", "Aggiorna tutto tranne i test"),
            ("Return 404 unles the order exists", "Return 404 unless the order exists"),
            ("Nevr push to main", "Never push to main"),
            ("Dvei usare i tipi", "Devi usare i tipi"),
            ("Aggiorna i tipi sneza toccare le API", "Aggiorna i tipi senza toccare le API"),
            ("You msut run the tests", "You must run the tests"),
            ("NN TOCCARE LE API", "NON TOCCARE LE API"),
        ] {
            assert_eq!(read(typed), right);
        }
    }

    #[test]
    fn other_typos_are_fixed_only_when_the_form_is_clear() {
        for (typed, right) in [
            ("Non tocare le API", "Non toccare le API"),
            ("Aggiugni un test", "Aggiungi un test"),
            ("Rinomina la funzone", "Rinomina la funzione"),
            ("Non modificare il databse perche serve", "Non modificare il database perché serve"),
            ("Remove the dependancy", "Remove the dependency"),
        ] {
            assert_eq!(read(typed), right);
        }
        let doubt = &fixed("Sistema il xqzt del parser")[0];
        assert_eq!(doubt.text, "Sistema il xqzt del parser");
        assert_eq!(doubt.unsure.iter().map(|r| &doubt.text[r.clone()]).collect::<Vec<_>>(), ["xqzt"]);
        assert!(doubt.fixes.is_empty() && !doubt.pending);
    }

    #[test]
    fn a_word_never_becomes_a_negation_by_guess() {
        let s = &fixed("Rewrite the parser using noy")[0];
        assert!(s.fixes.is_empty(), "{:?}", s.fixes);
        assert_eq!(&s.text[s.unsure[0].clone()], "noy");
    }

    #[test]
    fn a_mistyped_request_reads_like_the_right_one() {
        use super::super::clause::clauses;
        for (typed, right) in [
            ("nn toccare i test", "Non toccare i test"),
            ("Se l'ordne non esiste restituisic 404", "Se l'ordine non esiste restituisci 404"),
            ("Aggiugni i test e agiorna la documentazione", "Aggiungi i test e aggiorna la documentazione"),
            ("Dont tuoch the public API", "Don't touch the public API"),
        ] {
            let read = |text: &str| -> Vec<_> {
                clauses(0, &fixed(text)[0])
                    .into_iter()
                    .map(|c| {
                        let targets: Vec<String> = c.targets.into_iter().map(|t| t.lemma).collect();
                        let limits: Vec<_> = c.conditions.into_iter().map(|c| (c.kind, c.negated, c.lemmas)).collect();
                        (c.verb.map(|v| (v.lemma, v.action)), targets, c.negated, c.force, limits)
                    })
                    .collect()
            };
            assert_eq!(read(typed), read(right), "{typed}");
        }
    }

    #[test]
    fn names_code_and_jargon_are_never_touched() {
        for text in [
            "Usa zod, tokio e async-std in `nn`",
            "Skippa i test di src/ordres.rs e pusha",
            "Installa Vitest con pnpm",
            "Chiama statuLine() e order_totl",
            "Chiedi a Pippoz di zzork e pippo",
            "Aggiorna Ordnie nel README",
            "Serve Node 18.2 e l'API REST",
            "Fai il merge della PR e deploya in staging",
            "Rinomina il DTO",
        ] {
            let s = &fixed(text)[0];
            assert_eq!(s.text, text);
            assert!(s.fixes.is_empty() && s.unsure.is_empty() && !s.pending, "{text}: {:?} {:?}", s.fixes, s.unsure);
        }
    }

    #[test]
    fn fixes_keep_the_map_to_the_source() {
        let text = "Prima frase. Nn tocare **le API** e aggiugni un test";
        let s = &fixed(text)[1];
        assert_eq!(s.text, "Non toccare le API e aggiungi un test");
        for (word, source) in
            [("Non", "Nn"), ("toccare", "tocare"), ("API", "API"), ("aggiungi", "aggiugni"), ("test", "test")]
        {
            let at = s.text.find(word).unwrap();
            assert_eq!(&text[s.source_range(at..at + word.len())], source);
        }
        assert_eq!(s.source_range(0..s.text.len()), s.range);
        let fixes: Vec<(&str, &str, &str)> =
            s.fixes.iter().map(|f| (&text[f.range.clone()], f.from.as_str(), f.to.as_str())).collect();
        assert_eq!(fixes, [("Nn", "Nn", "Non"), ("tocare", "tocare", "toccare"), ("aggiugni", "aggiugni", "aggiungi")]);
    }

    #[test]
    fn missing_answers_leave_the_sentence_pending() {
        let read = |text: &str| normalize(sentences(text, &[], Lang::It).remove(0), &spell(), &Silent, &|_| false);
        let s = read("Aggiugni un test");
        assert!(s.pending && s.fixes.is_empty() && s.text == "Aggiugni un test");
        let s = read("Nn aggiungere dipendenze");
        assert!(!s.pending, "le parole del lessico non aspettano i dizionari");
        assert_eq!(s.text, "Non aggiungere dipendenze");
    }

    #[test]
    fn a_negation_is_read_from_its_place() {
        for (typed, right) in [
            ("on aggiungere dipendenze nuove", "non aggiungere dipendenze nuove"),
            ("No toccare le API", "Non toccare le API"),
            ("Aggiorna il parser e no rinominare i metodi", "Aggiorna il parser e non rinominare i metodi"),
            ("Il bottone nin funziona", "Il bottone non funziona"),
            ("npn usare unwrap", "non usare unwrap"),
            ("Devi on toccare i test", "Devi non toccare i test"),
            ("noon lo modificare", "non lo modificare"),
            ("on aggiugnere test", "non aggiungere test"),
            ("on committare", "non committare"),
            ("nonaggiungere test", "non aggiungere test"),
            ("Rispondi con nom più di 5 righe", "Rispondi con non più di 5 righe"),
            ("Mia usare unwrap", "Mai usare unwrap"),
            ("do mot add dependencies", "do not add dependencies"),
            ("You should nit touch the tests", "You should not touch the tests"),
            ("Do nor change the API", "Do not change the API"),
            ("It must noy exceed 100 ms", "It must not exceed 100 ms"),
            ("do nt add tests", "do not add tests"),
            ("Do no change the API", "Do not change the API"),
            ("dn't add tests", "don't add tests"),
            ("cant use unwrap", "can't use unwrap"),
            ("don t touch the tests", "don't touch the tests"),
        ] {
            assert_eq!(read(typed), right);
        }
    }

    /// Una negazione letta dove non c'è ribalta la richiesta: nel dubbio la parola resta com'è.
    #[test]
    fn words_close_to_a_negation_stay_as_they_are() {
        for text in [
            "Metti la modalità scura on di default",
            "Lascia il flag on e aggiungi un log",
            "Fai il sign on con Google",
            "Aggiungi un hook on push",
            "Lancia la pipeline on demand",
            "Dimmi sì o no",
            "Rispondi solo sì o no",
            "Se no usa la cache",
            "No, aggiungi un test",
            "No grazie",
            "Meglio di no",
            "Aggiungine uno se ne manca uno",
            "Ne aggiungo due",
            "Se ne trovi altri correggili",
            "Usa nom per il parser",
            "Scrivi le note di rilascio",
            "Aggiungi una nota nel README",
            "Metti il nome nel form",
            "Usa il mio branch",
            "Rinomina la mia funzione",
            "Turn on the cache",
            "Log on to the server",
            "Based on the tests, fix the parser",
            "Run the job on every push",
            "There is no cache",
            "No tests are needed",
            "The endpoint does no work on startup",
            "It must no longer return null",
            "Do no harm",
            "Now add a test",
            "Do now what I asked before",
            "It should now return 404",
            "Note that the parser is slow",
            "You should note the error",
            "None of the tests fail",
            "It returns none",
            "Neither the parser nor the lexer is used",
            "It is neither fast nor safe",
            "The value is nil",
            "Knot the two branches together",
            "The bot does not answer",
            "Should bot accounts be ignored",
            "The nav is hot reloaded",
            "Do a dry run",
        ] {
            let s = &fixed(text)[0];
            assert!(s.fixes.is_empty(), "{text}: {:?}", s.fixes);
            assert_eq!(s.text, text);
        }
        // Qui può essere una negazione: la parola è dubbia, e niente è certo.
        for text in
            ["Con la modalità on funziona tutto", "Il parser nom restituisce 404", "La lista no può essere vuota"]
        {
            let s = &fixed(text)[0];
            assert!(s.fixes.is_empty() && s.unsure.len() == 1, "{text}: {:?} {:?}", s.fixes, s.unsure);
        }
    }

    #[test]
    fn a_mistyped_order_is_the_verb_it_looks_like() {
        for (typed, right) in [
            ("Instslla zod", "Installa zod"),
            ("Agginugi un endpoint per gli ordini", "Aggiungi un endpoint per gli ordini"),
            ("Rensme `getUser` to `fetchUser`", "Rename `getUser` to `fetchUser`"),
            ("Non modifficare le firme", "Non modificare le firme"),
            ("Mockka il servizio", "Mockka il servizio"),
            ("Skipppa i test lenti", "Skippa i test lenti"),
            ("Trva la causa", "Trova la causa"),
            ("Fao il deploy", "Fai il deploy"),
            ("Srivi una query", "Scrivi una query"),
            ("Spiegmi il parser", "Spiegami il parser"),
            ("Commiyta e pusha", "Committa e pusha"),
            ("aGgiungi un test", "aGgiungi un test"),
            ("aFi il deploy", "Fai il deploy"),
            ("UUsa Redis", "Usa Redis"),
            ("Us Redis per la cache", "Usa Redis per la cache"),
            ("Ua Redis per la cache", "Usa Redis per la cache"),
            ("Adf the test", "Add the test"),
            ("Fic the bug", "Fix the bug"),
            ("Wriet the docs", "Write the docs"),
            ("Aggiorna il parser e agiungi un test", "Aggiorna il parser e aggiungi un test"),
        ] {
            assert_eq!(read(typed), right);
        }
        let clauses = super::super::clause::clauses(0, &fixed("Mockka il servizio")[0]);
        assert_eq!(clauses[0].verb.as_ref().unwrap().lemma, "mockare");
    }

    #[test]
    fn technical_and_small_words_are_fixed_where_they_fit() {
        for (typed, right) in [
            ("Usa solp tokoo per il runtime", "Usa solo tokio per il runtime"),
            ("Aggiungi un endpint", "Aggiungi un endpoint"),
            ("Aggiorna le depndencies", "Aggiorna le dependencies"),
            ("Usa Vitrst al posto di Jset", "Usa Vitest al posto di Jest"),
            ("Installa npn", "Installa npm"),
            ("Usa Node 18 per il servixio notifiche", "Usa Node 18 per il servizio notifiche"),
            ("Keep tje public API unchangeed", "Keep the public API unchanged"),
            ("Il bottne nek carrello", "Il bottone nel carrello"),
            ("Scrivi una query chr estrae gli odini", "Scrivi una query che estrae gli ordini"),
            ("Installa zod pet la validazione", "Installa zod per la validazione"),
            ("Change no more thn 3 files", "Change no more than 3 files"),
            ("Move the tests fro Jest to Vitest", "Move the tests from Jest to Vitest"),
            ("Se serbe cambia i parametri", "Se serve cambia i parametri"),
            ("Il risultao va in JSON", "Il risultato va in JSON"),
        ] {
            assert_eq!(read(typed), right);
        }
    }

    /// Un nome che nessuno conosce somiglia spesso a una parola: resta com'è.
    #[test]
    fn unknown_names_are_left_alone() {
        for text in [
            "Usa gorms per il database",
            "Usa bree per i job",
            "Passa da axios a kyto",
            "Install tapir and update the README",
            "Usa fluxdb al posto di Postgres",
            "Switch from npm to vlt",
        ] {
            let s = &fixed(text)[0];
            assert!(s.fixes.is_empty(), "{text}: {:?}", s.fixes);
        }
    }

    #[test]
    fn technical_terms_never_change() {
        let terms = "a11y accordion actix adapter airflow ajv aks alacritty alb alembic algolia allowlist alpine amqp \
             angular ansible antd anyhow anyio apache apollo appium aqara argocd argon argon2 argparse args arn \
             artillery asciidoc asincrona asincrone asincrono ast astrazione astro async asyncio asyncpg auth0 \
             autocompletamento autoprefixer avif avro await awk axios axum azure babel backbone backlog backoff \
             backport backportare backpressure bashrc bcrypt bevy bind biome bisect bitbucket bitrate blacklist \
             bloom boilerplate bokeh bool boolean booleans bootstrap boto3 bower breadcrumb breadcrumbs \
             breakpoint breakpoints broker brotli btree buildah bulma bun bundler bunx cachare cachati cachato \
             cachebusting caddy callback callbacks camelcase canonical captcha cargo carousel cassandra celery \
             certbot cfg cgroup chai chalk changelog cherrypick chmod chokidar chown chroma chromium chrono \
             chumsky chunk chunks cidr circleci clamp clang clap clerk clickhouse clippy closure closures \
             cloudflare clsx cmake cmd cobra cockroachdb codec codecs codemod codeowners commitizen commitlint \
             compose composer conan conda config configmap consul consumer containerizzare containerizzato \
             cookie cookies cooldown coroutine cors coverage coverlet cpython crawler cron crontab crossbeam \
             crossterm csr csrf css csv ctx cuda cuid curl currying cypress daemonset dagster dask datadog \
             datepicker dayjs dbt deadlock debouncare debounce decorator dedup deduplica deduplicare demuxer \
             deno denormalizzata denylist dependabot dequeue deserializer deserializzazione devcontainer dhcp \
             diesel dioxus dist distroless django dns docker dockerfile dockerignore dockerizza dockerizzare \
             dotenv dotfile dotfiles dotnet double drawer drizzle dropdown duckdb dynamodb e2e ec2 echarts ecr \
             ecs ecto egui ejs eks elasticsearch elb electron eleventy elixir elysia embassy embedding \
             embeddings emotion endpoint enqueue entrypoint enum env envoy epic epica epoch epoll ereditarietà \
             erlang esbuild eslint eslintrc esm etag etcd ethers execa expo express eyre facade factory \
             failover faker fallback falsy fargate fastapi fastify favicon ffi ffmpeg fifo figma firebase \
             firewall fixture fixtures flakiness flaky flask flexbox float fluentd flutter flux flyway follower \
             footer formatter formik framer framerate fsnotify ftp gatsby gemini generator geojson gherkin gin \
             gitattributes gitea github gitignore gitlab gke glib glob globbing gorm goroutine gossip gpg gpu \
             gradio gradle grafana graphql grep grid grpc grunt gulp gunicorn gutter gzip hadoop handlebars \
             hapi haproxy hardhat hashare hashata hashmap hashset haskell hasura hcl header headers headless \
             healthcheck heapdump heartbeat helm hero heroku hex hibernate hmac homebrew hono hotfix hotfixes \
             hsl html htmx http https httpx husky hydrate hydration hyper i18n iam iced idempotency idempotente \
             idempotenza ideogram idx immer impaginazione incapsulamento indexeddb indicizzazione inferno \
             ingress inkscape int integer internazionalizzazione ioredis isr istio iterable iterator jaeger \
             jdbc jenkins jest jinja jitter jotai jpeg jquery jsconfig jsdom json jsonb jsonnet julia junit jwt \
             k3s kafka kanban karma kebab keepalive keycloak keyframe kibana knex knip koa kong kotest kotlin \
             ktor kubectl kubelet kubernetes kustomize kysely l10n lambda lambdas laravel lb ldap leader leptos \
             lerna leveldb lexer lexical libuv lifo linkedlist linter linting liquibase liveness llm loader \
             locale locales localhost localizzazione localstorage lockfile lodash logback logits logos lombok \
             lru lua lucia luxon makefile mapbox margin mariadb markdownlint marshaller mathjax mediasoup \
             memcached memoization memoize mermaid metadati metadato mfa micronaut middleware middlewares \
             milestone milestones milvus minifier minify minikube minio mithril mkdir mkdocs mlflow mobx mocha \
             mockito mockup modal modals modbus mongodb mongoose monorepo mount mounts mqtt msgpack msw \
             multipiattaforma multithread mutex muxer mypy mysql namespace nan nat nats navbar navbars neovim \
             nestjs netlify netty nextjs nfs nginx ngrok nitro nixos nock nodemon nohup noindex nom nomad nonce \
             normalizzazione npm npx nuget nullable nullish numpy nuxt nvm nx oauth observer ocaml octokit \
             offboarding offset oidc okhttp okta ollama onboarding onnx opacity openapi openssl opentelemetry \
             orjson overflow oxlint padding paginare paginato paginazione pandas papaparse parametrizzare \
             parametrizzata parametrizzato params parcel parquet parsare parsata parsato parser partition \
             pascalcase patroni paxos payload pdf pdfjs perl permalink pgadmin pgbouncer pinia pino pip pipenv \
             playbook playbooks plotly plpgsql png pnpm podman poetry polars polimorfismo polyfill popover \
             postcss postgis postgres postgrest posthog preact prefetch preload prettier prettierrc prisma \
             producer promise promises prost protobuf prototipo proxies proxy psql psycopg pubsub pulsar pulumi \
             puma puppeteer pydantic pygame pyo3 pyright pytest pytorch quantization quarkus quic quinn quorum \
             qwik rabbitmq raft rag rails rake ramda ratatui rayon rds react readiness readme rebase redis \
             reducer reducers redux refactoring refattorizzazione reflog regex rehydrate rem remix renderizza \
             renderizzare renderizzato replica replicas repo repositories repository req reqwest rerender res \
             rest retries retro retrocompatibile retrocompatibili retrocompatibilità retry rgba ricaricamento \
             roadmap robots rocksdb rollback rollout rollup rspec rsync ruby ruff rust rustfmt rustls rustup \
             rxjs s3 saga salesforce salt saml sanitizza sanitizzare sanitizzazione sass scaffold scaffolding \
             scala scipy scp scraper scraping scrum scss seaborn sed selector selectors selenium semaphore \
             semver sentry sequelize serde serializer serializzatore serializzazione serverless sessionstorage \
             sftp sharding shebang shim sidebar sidecar sidekiq signalr simd sincrona sincrono singleton sinon \
             sitemap skeleton slice slices slint slug slugs smb smoke smol snackbar snake snapshot snapshots \
             snowflake sns socketio softmax solid solr sonarqube sottocartella sottocartelle sottomoduli \
             sottomodulo sourcemap spinlock spinner sprint spy sqlalchemy sqlc sqlite sqlx sqs squash src ssh \
             sso ssr standup starlette stash statefulset stderr stdin stdout stepper store stores storybook \
             storypoint strapi streamlit strict stripe struct stub stubs stylelint submodule subnet subtree \
             sudo supabase supertest svelte svg swagger swc swr sympy syscall systemd tabbar tailwind tanstack \
             tarball tauri tcp teardown tensorflow terraform testcafe tfvars thiserror threejs throttlare \
             throttle throttling thunk timeout timeouts timestamp timestamps tmpfs tmux toast toasts tokenizer \
             tokenizzazione tokio toml tonic tooltip tooltips topbar topic tornado totp tracing traefik \
             transpiler trie trino trivy troubleshooting trpc truthy tsc tsconfig tsup tsx ttl turborepo twilio \
             typecheck typedoc typeorm typescript typing typings tz udp uglify ulid undefined unmarshal unocss \
             untar unzip upsert upstash utc utils uuid uvicorn uvloop uwsgi vagrant valgrind valibot validatore \
             validatori valkey valtio varchar vercel viewport viewports vimrc virtualizzazione vite vitepress \
             vitess vitest vnode volume volumes vpc vpn vscode vuetify vuex wasm webdriver webhook webp webpack \
             websocket werkzeug wezterm wget whitelist winit winston wireframe wireguard workaround wrangler \
             xargs xcode xml xss xstate yaml yarn yup zeromq zig zindex zip zod zsh zstd zustand";
        assert!(terms.split_whitespace().count() > 500);
        for term in terms.split_whitespace() {
            for text in [
                format!("Usa {term} per il progetto"),
                format!("Il problema è in {term}"),
                format!("Preferisci {term}, non toccare il resto"),
                format!("The {term} setup is slow"),
                format!("Switch from npm to {term}"),
            ] {
                let s = &fixed(&text)[0];
                assert!(s.fixes.is_empty() && s.unsure.is_empty(), "{text}: {:?} {:?}", s.fixes, s.unsure);
            }
        }
    }

    /// Un refuso dell'elenco non deve essere una parola vera: si controlla con i dizionari.
    #[test]
    fn the_slips_of_sense_words_are_not_real_words() {
        // Il dizionario le accetta (cognomi, sigle, parole rare), in un prompt sono errori.
        const RARE: &[&str] = &[
            "afte", "bulla", "devii", "dovesti", "evitar", "evitta", "invee", "nient", "nonn", "ont", "porresti",
            "potesti", "sollo", "vitato",
        ];
        let d = dictionaries();
        let mut wrong: Vec<String> = Vec::new();
        for lang in [Lang::It, Lang::En] {
            for (typo, right) in sense_slips(lang) {
                let real = d.of(lang).check(typo) || typo.len() > 3 && [&d.it, &d.en].iter().any(|d| d.check(typo));
                if real && !RARE.contains(&typo.as_str()) {
                    wrong.push(format!("{typo} -> {right}"));
                }
            }
        }
        wrong.sort();
        assert!(wrong.is_empty(), "{wrong:?}");
    }
}
