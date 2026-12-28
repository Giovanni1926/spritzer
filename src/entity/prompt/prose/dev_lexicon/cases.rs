//! Coppie di frasi per categoria (`tests/fixtures/prose/casi.txt`), lette dall'analisi intera.

use crate::entity::i18n::Lang;
use crate::entity::prompt::prose::analyze::{Input, analyze};
use crate::entity::prompt::prose::ask::Profile;
use crate::entity::prompt::prose::{FindingKind, NoJudge};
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
