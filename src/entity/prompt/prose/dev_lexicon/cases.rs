//! Coppie di frasi per categoria (`tests/fixtures/prose/casi.txt`), lette dall'analisi intera.

use crate::entity::i18n::Lang;
use crate::entity::prompt::prose::analyze::{Input, analyze};
use crate::entity::prompt::prose::ask::Profile;
use crate::entity::prompt::prose::{Answer, FindingKind, Judge, NoJudge, Opinion};
use crate::entity::prompt::spell::{Lexicon, Spell, Verdict};

const CASES: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/prose/casi.txt"));

/// Un dizionario che conosce tutte le parole: qui non si provano i refusi.
struct Everything;

impl Lexicon for Everything {
    fn verdict(&self, _: &str, _: Lang) -> Verdict {
        Verdict::Known
    }

    fn forms(&self, _: &str, _: Lang) -> Option<Vec<String>> {
        Some(Vec::new())
    }
}

/// Contrasti trovati, con il motivo e se sono certi.
fn contrasts(text: &str) -> Vec<(bool, String)> {
    let spell = Spell::new(Lang::It, true, Vec::new(), Vec::new());
    let input = Input {
        text,
        skip: &[],
        lang: Lang::It,
        spell: &spell,
        words: &Everything,
        known_name: &|_| false,
        judge: &NoJudge,
        profile: &Profile::default(),
    };
    analyze(&input).findings.into_iter().filter(|f| f.kind == FindingKind::Contrast).map(|f| (f.certain, f.reason)).collect()
}

#[test]
fn contrasts_and_near_misses_by_category() {
    let (mut wrong, mut category) = (Vec::new(), "");
    let mut counts: Vec<(&str, usize, usize)> = Vec::new();
    for line in CASES.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
        if let Some(name) = line.strip_prefix('[') {
            category = name.trim_end_matches(']');
            counts.push((category, 0, 0));
            continue;
        }
        let (sign, pair) = line.split_once(' ').expect("segno");
        let found = contrasts(&pair.replace(" || ", " "));
        let last = counts.last_mut().expect("categoria");
        let good = match sign {
            "+" => found.iter().any(|(certain, _)| *certain),
            "?" => !found.is_empty(),
            "-" => found.is_empty(),
            other => panic!("segno {other}"),
        };
        if sign == "-" { last.2 += 1 } else { last.1 += 1 }
        if !good {
            wrong.push(format!("[{category}] {line}\n    {found:?}"));
        }
    }
    assert!(wrong.is_empty(), "{} casi sbagliati:\n{}", wrong.len(), wrong.join("\n"));
    // Gli ambienti e le condizioni servono soprattutto a non segnalare.
    for (name, yes, no) in counts {
        assert!(no >= 6 && (yes >= 6 || name.starts_with("condizioni")), "{name}: {yes} contrasti, {no} no");
    }
}

/// Un analista che vede una ripetizione nelle coppie con tutte e due le parole date.
struct Repeats(&'static str);

impl Judge for Repeats {
    fn compare(&self, a: &str, b: &str) -> Answer<Opinion> {
        let both = a.to_lowercase().contains(self.0) && b.to_lowercase().contains(self.0);
        Answer::Ready(if both { Opinion::Repetition } else { Opinion::Nothing })
    }
}

/// Note di un tipo, con il testo segnato.
fn notes(text: &str, kind: FindingKind, judge: &dyn Judge) -> Vec<String> {
    let spell = Spell::new(Lang::It, true, Vec::new(), Vec::new());
    let input = Input {
        text,
        skip: &[],
        lang: Lang::It,
        spell: &spell,
        words: &Everything,
        known_name: &|_| false,
        judge,
        profile: &Profile::default(),
    };
    analyze(&input).findings.into_iter().filter(|f| f.kind == kind).map(|f| text[f.range].to_string()).collect()
}

#[test]
fn the_same_thing_named_as_a_place_is_still_repeated() {
    for text in [
        "Scrivi i test per il parser. Aggiungi i test al parser.",
        "Scrivi i test del parser. Aggiungi i test al parser.",
        "Aggiungi i test al parser. Scrivi i test per il parser.",
    ] {
        assert_eq!(notes(text, FindingKind::Repetition, &Repeats("test")).len(), 1, "{text}");
    }
    // Il limite è vero: un posto, un ambiente o un caso che l'altra non nomina.
    for text in [
        "Scrivi i test. Scrivi i test in src/api.",
        "Scrivi i test per il parser. Scrivi i test in src/api.",
        "Scrivi i test. Scrivi i test in produzione.",
        "Scrivi i test. Se la build passa scrivi i test.",
    ] {
        assert_eq!(notes(text, FindingKind::Repetition, &Repeats("test")), Vec::<String>::new(), "{text}");
    }
}

#[test]
fn tests_to_write_do_not_prove_an_improvement() {
    for text in [
        "Migliora il codice. Aggiungi i test al parser.",
        "Migliora il codice. Scrivi i test per il parser.",
        "Migliora il codice e aggiungi i test al parser.",
        "Improve the code. Add the tests for the parser.",
        "Improve the code. Write the tests for the parser.",
    ] {
        assert_eq!(notes(text, FindingKind::Vague, &NoJudge).len(), 1, "{text}");
    }
    for text in [
        "Migliora il codice. I test devono restare verdi.",
        "Migliora il codice senza rompere i test.",
        "Migliora il codice: i test devono passare.",
        "Migliora il codice aggiungendo i test.",
        "Improve the code. The tests must keep passing.",
        "Improve the code without breaking the tests.",
        // Correggere il bug dice che cosa migliorare: `bug` è fra gli aspetti.
        "Migliora il codice. Correggi il bug.",
    ] {
        assert_eq!(notes(text, FindingKind::Vague, &NoJudge), Vec::<String>::new(), "{text}");
    }
}

#[test]
fn a_whole_prompt_gets_both_notes() {
    let text = "Scrivi i test per il parser. Migliora il codice. Aggiungi i test al parser. Domani piove.";
    assert_eq!(notes(text, FindingKind::Vague, &Repeats("test")), ["Migliora"]);
    assert_eq!(notes(text, FindingKind::Repetition, &Repeats("test")), ["Aggiungi i test al parser"]);
}
