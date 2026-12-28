//! Prove delle regole dell'analisi della prosa su un corpus di prompt, con i dizionari veri e senza
//! giudice. Solo per i test.

use std::fmt::Write as _;
use std::ops::Range;
use std::time::{Duration, Instant};

use crate::boundary::system::spell::Speller;
use crate::entity::i18n::Lang;
use crate::entity::prompt::prose::analyze::{Input, analyze};
use crate::entity::prompt::prose::ask::Profile;
use crate::entity::prompt::prose::{Analysis, FindingKind, NoJudge};
use crate::entity::prompt::spell::Spell;
use crate::entity::prompt::spell_lang::is_technical;

const DEV: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/prose/corpus_dev.txt"));

struct Case {
    id: String,
    text: String,
    /// Coppie di frasi in contrasto; nessuna per un prompt pulito.
    pairs: Vec<(Range<usize>, Range<usize>)>,
}

fn parse(corpus: &str) -> Vec<Case> {
    let corpus = corpus.replace("\r\n", "\n");
    let mut out = Vec::new();
    for block in corpus.split("\n---\n") {
        let mut lines = block.lines().skip_while(|l| !l.starts_with("@ "));
        let Some(head) = lines.next() else { continue };
        let (pairs, text): (Vec<&str>, Vec<&str>) = lines.partition(|l| l.starts_with("=> "));
        let text = text.join("\n").trim().to_string();
        let at = |part: &str| {
            let start = text.find(part).unwrap_or_else(|| panic!("«{part}» non è nel prompt {head}"));
            start..start + part.len()
        };
        let pairs = pairs
            .iter()
            .map(|p| {
                let (a, b) = p[3..].split_once(" | ").expect("coppia");
                (at(a.trim()), at(b.trim()))
            })
            .collect();
        let id = head[2..].split_whitespace().next().unwrap_or_default().to_string();
        out.push(Case { id, text, pairs });
    }
    out
}

/// Numeri a caso ripetibili.
struct Dice(u64);

impl Dice {
    fn below(&mut self, n: usize) -> usize {
        self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        ((self.0 >> 33) as usize) % n.max(1)
    }
}

/// Un refuso di battitura: lettere scambiate, mancante, doppia, tasto accanto, accento perso.
fn typo(word: &str, dice: &mut Dice) -> String {
    let mut c: Vec<char> = word.chars().collect();
    if let Some(i) = c.iter().position(|l| "àèéìòù".contains(*l)) {
        c[i] = match c[i] {
            'à' => 'a',
            'è' | 'é' => 'e',
            'ì' => 'i',
            'ò' => 'o',
            _ => 'u',
        };
        return c.into_iter().collect();
    }
    // La prima lettera si sbaglia di rado; nelle parole corte può capitare.
    let first = usize::from(c.len() > 3);
    let at = first + dice.below(c.len() - first);
    match dice.below(4) {
        0 if at + 1 < c.len() && c[at] != c[at + 1] => c.swap(at, at + 1),
        1 => {
            c.remove(at);
        }
        2 => c.insert(at, c[at]),
        _ => {
            const ROWS: [&str; 3] = ["qwertyuiop", "asdfghjkl", "zxcvbnm"];
            let lower = c[at].to_ascii_lowercase();
            if let Some((row, p)) = ROWS.iter().find_map(|r| r.find(lower).map(|p| (r, p))) {
                let near = if p + 1 < row.len() { p + 1 } else { p - 1 };
                c[at] = row.as_bytes()[near] as char;
            }
        }
    }
    c.into_iter().collect()
}

/// Lo stesso prompt con uno o due refusi per frase, fuori da codice e nomi tecnici.
fn with_typos(case: &Case, seed: u64) -> Case {
    let mut dice = Dice(seed);
    let text = &case.text;
    let mut code = false;
    let mut sentences: Vec<Vec<Range<usize>>> = vec![Vec::new()];
    let mut word: Option<usize> = None;
    let mut chars = text.char_indices().chain([(text.len(), '\n')]).peekable();
    while let Some((i, c)) = chars.next() {
        if c.is_alphabetic() {
            word.get_or_insert(i);
            continue;
        }
        if let Some(start) = word.take() {
            let w = &text[start..i];
            let glued = |c: Option<char>| c.is_some_and(|c| "`/\\_-.@#'’0123456789".contains(c));
            let next = text[i..].chars().next().filter(|c| *c != '.' || text[i + 1..].starts_with(char::is_alphanumeric));
            let plain = w.chars().skip(1).all(char::is_lowercase) && !is_technical(&w.to_lowercase());
            if !code && plain && w.chars().count() >= 3 && !glued(text[..start].chars().next_back()) && !glued(next) {
                sentences.last_mut().unwrap().push(start..i);
            }
        }
        if c == '`' {
            code = !code;
        }
        let ends = matches!(c, '.' | '!' | '?' | '\n') && chars.peek().is_none_or(|(_, n)| n.is_whitespace());
        if ends && !sentences.last().unwrap().is_empty() {
            sentences.push(Vec::new());
        }
    }
    let mut edits: Vec<(Range<usize>, String)> = Vec::new();
    for words in &sentences {
        if words.is_empty() {
            continue;
        }
        let mut chosen: Vec<usize> = (0..1 + dice.below(2)).map(|_| dice.below(words.len())).collect();
        chosen.sort_unstable();
        chosen.dedup();
        for k in chosen {
            edits.push((words[k].clone(), typo(&text[words[k].clone()], &mut dice)));
        }
    }
    let moved = |at: usize, end: bool| {
        let shift: isize = edits
            .iter()
            .filter(|(r, _)| if end { r.end <= at } else { r.end <= at && r.start < at })
            .map(|(r, w)| w.len() as isize - r.len() as isize)
            .sum();
        (at as isize + shift) as usize
    };
    let pairs = case.pairs.iter().map(|(a, b)| (moved(a.start, false)..moved(a.end, true), moved(b.start, false)..moved(b.end, true)));
    let pairs = pairs.collect();
    let mut out = text.clone();
    for (r, w) in edits.iter().rev() {
        out.replace_range(r.clone(), w);
    }
    Case { id: case.id.clone(), text: out, pairs }
}

struct Bench {
    words: Speller,
    spell: Spell,
}

impl Bench {
    fn new() -> Self {
        Bench { words: Speller::default(), spell: Spell::new(Lang::It, true, Vec::new(), Vec::new()) }
    }

    fn once(&self, text: &str) -> Analysis {
        analyze(&Input {
            text,
            skip: &[],
            lang: Lang::It,
            spell: &self.spell,
            words: &self.words,
            known_name: &|_| false,
            judge: &NoJudge,
            profile: &Profile::default(),
        })
    }

    /// Analisi con tutte le risposte arrivate.
    fn settled(&mut self, text: &str) -> Analysis {
        let start = Instant::now();
        loop {
            let a = self.once(text);
            if !a.pending {
                return a;
            }
            assert!(start.elapsed() < Duration::from_secs(60), "risposte mai arrivate per: {text}");
            self.words.flush(|| {});
            std::thread::sleep(Duration::from_millis(2));
        }
    }
}

fn touch(a: &Range<usize>, b: &Range<usize>) -> bool {
    a.start < b.end && b.start < a.end
}

#[derive(Default)]
struct Score {
    planted: usize,
    /// Contrasti piantati trovati, e fra questi quelli sicuri.
    found: usize,
    found_certain: usize,
    /// Contrasti che non ci sono, sui prompt puliti e su quelli con un contrasto piantato.
    false_certain: usize,
    false_advice: usize,
}

/// Conta contrasti trovati e di troppo, e scrive in `log` i mancati, i falsi e le altre note.
fn measure(bench: &mut Bench, cases: &[Case], log: &mut String) -> Score {
    let mut s = Score::default();
    for case in cases {
        let analysis = bench.settled(&case.text);
        let cut = |r: &Range<usize>| case.text.get(r.clone()).unwrap_or("?").replace('\n', " ⏎ ");
        let contrasts: Vec<_> = analysis.findings.iter().filter(|f| f.kind == FindingKind::Contrast).collect();
        let hits = |f: &&&crate::entity::prompt::prose::Finding, p: &(Range<usize>, Range<usize>)| {
            f.other.as_ref().is_some_and(|o| touch(o, &p.0) && touch(&f.range, &p.1))
        };
        for p in &case.pairs {
            s.planted += 1;
            match contrasts.iter().find(|f| hits(f, p)) {
                Some(f) => {
                    s.found += 1;
                    s.found_certain += usize::from(f.certain);
                }
                None => {
                    let _ = writeln!(log, "  {} MANCATO  «{}» / «{}»", case.id, cut(&p.0), cut(&p.1));
                }
            }
        }
        for f in &contrasts {
            if case.pairs.iter().any(|p| hits(&f, p)) {
                continue;
            }
            if f.certain { s.false_certain += 1 } else { s.false_advice += 1 }
            let other = f.other.as_ref().map(cut).unwrap_or_default();
            let weight = if f.certain { "FALSO CERTO" } else { "falso consiglio" };
            let _ = writeln!(log, "  {} {weight}  «{other}» / «{}» — {}", case.id, cut(&f.range), f.reason);
        }
        for f in analysis.findings.iter().filter(|f| f.kind != FindingKind::Contrast) {
            let _ = writeln!(log, "  {} {:?}  «{}» — {}", case.id, f.kind, cut(&f.range), f.reason);
        }
    }
    s
}

impl Score {
    fn line(&self) -> String {
        format!(
            "contrasti trovati {}/{} ({} certi) · falsi certi {} · falsi consigli {}",
            self.found, self.planted, self.found_certain, self.false_certain, self.false_advice
        )
    }
}

/// Le sole regole sul corpus di sviluppo: niente contrasti «certi» sui prompt puliti, e quasi tutti
/// quelli piantati.
#[test]
fn rules_alone_find_the_planted_contrasts() {
    let cases = parse(DEV);
    let mut bench = Bench::new();
    let mut log = String::new();
    let score = measure(&mut bench, &cases, &mut log);
    assert_eq!(score.false_certain, 0, "{}\n{log}", score.line());
    assert!(score.false_advice <= 1, "{}\n{log}", score.line());
    assert!(score.found >= 18 && score.found_certain >= 15, "{}\n{log}", score.line());
}

#[test]
fn typos_keep_the_pairs_on_their_sentences() {
    let cases = parse(DEV);
    assert_eq!(cases.len(), 40);
    assert_eq!(cases.iter().filter(|c| c.pairs.is_empty()).count(), 20);
    for (i, case) in cases.iter().enumerate() {
        let wrong = with_typos(case, i as u64);
        assert_ne!(wrong.text, case.text, "{}", case.id);
        for ((a, b), (x, y)) in case.pairs.iter().zip(&wrong.pairs) {
            for (old, new) in [(a, x), (b, y)] {
                let (old, new) = (&case.text[old.clone()], &wrong.text[new.clone()]);
                assert_eq!(old.split_whitespace().count(), new.split_whitespace().count(), "{old} / {new}");
                assert!(old.chars().count().abs_diff(new.chars().count()) <= 2, "{old} / {new}");
            }
        }
    }
}

/// Prompt normali che restano muti, e prompt a cui manca davvero qualcosa.
#[test]
fn secondary_notes_only_where_something_is_missing() {
    let notes = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/prose/note_dev.txt")).replace("\r\n", "\n");
    let mut bench = Bench::new();
    let (mut quiet, mut noted, mut wrong) = (0, 0, Vec::new());
    for block in notes.split("\n---\n") {
        let mut lines = block.lines().skip_while(|l| !l.starts_with("@ "));
        let head = lines.next().expect("intestazione");
        let (expected, text): (Vec<&str>, Vec<&str>) = lines.partition(|l| l.starts_with("=> "));
        let expected: Vec<String> = expected.iter().map(|l| l[3..].to_string()).collect();
        let text = text.join("\n").trim().to_string();
        *(if expected.is_empty() { &mut quiet } else { &mut noted }) += 1;
        let analysis = bench.settled(&text);
        let secondary = analysis.findings.iter().filter(|f| f.kind != FindingKind::Contrast || f.certain);
        let found: Vec<String> = secondary.map(|f| format!("{:?} {}", f.kind, &text[f.range.clone()])).collect();
        if found != expected {
            wrong.push(format!("{head}: {text}\n    attese {expected:?}, trovate {found:?}"));
        }
    }
    assert!(quiet >= 30 && noted >= 15, "{quiet} muti, {noted} con una nota");
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
