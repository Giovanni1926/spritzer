//! Copia interna del prompt con i refusi corretti: la leggono le regole e il modello.
//!
//! Il testo dell'utente non cambia: ogni parola corretta resta in [`Sentence::fixes`] e la mappa
//! della frase porta sempre al testo di partenza. Le parole che cambiano il senso (negazioni,
//! modali, condizioni, eccezioni) hanno un elenco proprio: il correttore salta le parole di una o
//! due lettere, e per lui `ont` è una parola inglese. Le altre le corregge [`Spell::correct`].
//!
//! Limite: uno scambio che dà una parola vera (`mia` per `mai`) non si riconosce.

use std::collections::HashMap;
use std::ops::Range;
use std::sync::OnceLock;

use crate::entity::i18n::Lang;
use crate::entity::prompt::spell::{Correction, Lexicon, Spell};
use crate::entity::prompt::spell_lang::{self, Casing};
use crate::entity::prompt::{words_en, words_it, words_tech};

use super::extract::{Token, TokenKind, tokens};
use super::lexicon;
use super::{Sentence, WordFix};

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
    ("must", "msut mst mustt muust umst musst"),
    ("only", "onyl olny onlly noly ony onli onnly"),
    ("when", "wehn whne hwen whn whenn wheen"),
    ("don't", "do'nt donnt dotn"),
    ("doesn't", "does'nt dosen't"),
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

/// Vero se la parola cambia il senso della frase.
fn alters(word: &str) -> bool {
    let short = ["no", "ne", "né", "se", "ma", "e", "o", "if", "or", "and", "but", "can", "may"];
    short.contains(&word) || SENSE_IT.iter().chain(SENSE_EN).any(|(w, _)| *w == word)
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
    for (i, t) in words.iter().enumerate().filter(|(_, t)| t.kind == TokenKind::Word) {
        let raw = &out.text[t.range.clone()];
        let word = t.text.as_str();
        let personal = || spell.custom_words().chain(spell.ignored_words()).any(|w| w == word);
        if word.contains(|c: char| c == '-' || c.is_ascii_digit())
            || (t.upper && !shouted)
            || personal()
            || known_name(raw)
        {
            continue;
        }
        if let Some(right) = sense_word(word, out.lang) {
            edits.push((t.range.clone(), spell_lang::match_case(right, raw)));
            continue;
        }
        // Un nome proprio ha la maiuscola anche a metà frase.
        let starts = i == 0 || words[i - 1].is_punct();
        let named = t.capital && !starts && !shouted;
        if named || word.contains('\'') || !shouted && spell_lang::casing(raw) != Casing::Plain {
            continue;
        }
        // Il lessico di qui basta a dire che una parola esiste, senza aspettare i dizionari; gli
        // accenti dimenticati (`pero`, `sara`) sono parole vere che in un prompt non lo sono.
        if spell_lang::slip(word, out.lang).is_none() && lexicon::knows(word) {
            continue;
        }
        match spell.correct(word, out.lang, lexicon) {
            Correction::Known => {}
            // `nom`, una libreria, non diventa `no`: per queste parole vale solo l'elenco.
            Correction::To(form) if alters(&form) => unsure.push(t.range.clone()),
            Correction::To(form) => edits.push((t.range.clone(), spell_lang::match_case(&form, raw))),
            Correction::Unsure => unsure.push(t.range.clone()),
            Correction::Pending => out.pending = true,
        }
    }
    apply(&mut out, &edits, unsure);
    out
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
        let s = &fixed("Rewrite the parser using nom")[0];
        assert!(s.fixes.is_empty(), "{:?}", s.fixes);
        assert_eq!(&s.text[s.unsure[0].clone()], "nom");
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
