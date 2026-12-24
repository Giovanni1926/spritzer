//! Misura dell'analisi della prosa su un corpus di prompt, con i dizionari e (se c'è) il modello
//! veri. Solo per i test.
//!
//! `cargo test --lib -- prose::eval::report --ignored --nocapture` stampa contrasti trovati,
//! mancati e falsi, con e senza refusi. `SPRITZER_PROSE_CORPUS` indica un altro corpus,
//! `SPRITZER_NLI_DIR` la cartella del modello (senza, valgono le sole regole).

use std::ops::Range;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use super::worker::ProseModel;
use crate::boundary::system::spell::Speller;
use crate::entity::i18n::Lang;
use crate::entity::nli::profile::Profile;
use crate::entity::prompt::prose::analyze::{Input, analyze};
use crate::entity::prompt::prose::{Analysis, FindingKind, Judge, NoJudge};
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
    model: Option<ProseModel>,
}

impl Bench {
    fn new() -> Self {
        let model = std::env::var_os("SPRITZER_NLI_DIR").map(|dir| {
            let mut m = ProseModel::new();
            m.set_source(Some(PathBuf::from(dir)));
            m
        });
        Bench { words: Speller::default(), spell: Spell::new(Lang::It, true, Vec::new(), Vec::new()), model }
    }

    fn once(&self, text: &str) -> Analysis {
        let profile = self.model.as_ref().map_or_else(Profile::default, |m| m.profile());
        let judge: &dyn Judge = self.model.as_ref().map_or(&NoJudge, |m| m);
        analyze(&Input {
            text,
            skip: &[],
            lang: Lang::It,
            spell: &self.spell,
            words: &self.words,
            known_name: &|_| false,
            judge,
            profile: &profile,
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
            if let Some(m) = &mut self.model {
                m.flush(|| {});
            }
            std::thread::sleep(Duration::from_millis(2));
        }
    }
}

fn touch(a: &Range<usize>, b: &Range<usize>) -> bool {
    a.start < b.end && b.start < a.end
}

#[derive(Default)]
struct Score {
    clean: usize,
    planted: usize,
    /// Contrasti piantati trovati, e fra questi quelli sicuri.
    found: usize,
    found_certain: usize,
    /// Contrasti che non ci sono, sui prompt puliti e su quelli con un contrasto piantato.
    false_certain: usize,
    false_advice: usize,
    others: usize,
}

/// Esito per prompt: contrasti trovati e contrasti di troppo, per confrontare due versioni.
type Outcome = (usize, usize);

fn measure(bench: &mut Bench, cases: &[Case], print: bool) -> (Score, Vec<Outcome>) {
    let mut s = Score::default();
    let mut outcomes = Vec::new();
    for case in cases {
        let analysis = bench.settled(&case.text);
        let cut = |r: &Range<usize>| case.text.get(r.clone()).unwrap_or("?").replace('\n', " ⏎ ");
        if case.pairs.is_empty() {
            s.clean += 1;
        }
        let contrasts: Vec<_> = analysis.findings.iter().filter(|f| f.kind == FindingKind::Contrast).collect();
        let hits = |f: &&&crate::entity::prompt::prose::Finding, p: &(Range<usize>, Range<usize>)| {
            f.other.as_ref().is_some_and(|o| touch(o, &p.0) && touch(&f.range, &p.1))
        };
        let mut found = 0;
        for p in &case.pairs {
            s.planted += 1;
            match contrasts.iter().find(|f| hits(f, p)) {
                Some(f) => {
                    found += 1;
                    s.found += 1;
                    s.found_certain += usize::from(f.certain);
                }
                None if print => println!("  {} MANCATO  «{}» / «{}»", case.id, cut(&p.0), cut(&p.1)),
                None => {}
            }
        }
        let mut extra = 0;
        for f in &contrasts {
            if case.pairs.iter().any(|p| hits(&f, p)) {
                continue;
            }
            extra += 1;
            if f.certain { s.false_certain += 1 } else { s.false_advice += 1 }
            if print {
                let other = f.other.as_ref().map(cut).unwrap_or_default();
                let weight = if f.certain { "FALSO CERTO" } else { "falso consiglio" };
                println!("  {} {weight}  «{other}» / «{}» — {}", case.id, cut(&f.range), f.reason);
            }
        }
        for f in analysis.findings.iter().filter(|f| f.kind != FindingKind::Contrast) {
            s.others += 1;
            if print {
                println!("  {} {:?}  «{}» — {}", case.id, f.kind, cut(&f.range), f.reason);
            }
        }
        outcomes.push((found, extra));
    }
    (s, outcomes)
}

impl Score {
    fn line(&self) -> String {
        format!(
            "contrasti trovati {}/{} ({} certi) · falsi certi {} · falsi consigli {} · altre note {} · prompt puliti {}",
            self.found, self.planted, self.found_certain, self.false_certain, self.false_advice, self.others, self.clean
        )
    }
}

#[test]
#[ignore = "misura: usa dizionari e modello veri"]
fn report() {
    let corpus = std::env::var_os("SPRITZER_PROSE_CORPUS").map(|p| std::fs::read_to_string(p).expect("corpus"));
    let cases = parse(corpus.as_deref().unwrap_or(DEV));
    let mut bench = Bench::new();
    println!("modello: {}", bench.model.as_ref().map_or("nessuno".into(), |m| m.profile().name));
    let (plain, base) = measure(&mut bench, &cases, true);
    println!("PULITI   {}", plain.line());
    // Tempo dell'analisi con tutte le risposte in memoria.
    let start = Instant::now();
    for case in &cases {
        std::hint::black_box(bench.once(&case.text));
    }
    println!("tempo medio per prompt: {:.2} ms", start.elapsed().as_secs_f64() * 1000.0 / cases.len() as f64);
    for seed in [1, 2] {
        let wrong: Vec<Case> = cases.iter().enumerate().map(|(i, c)| with_typos(c, seed * 1000 + i as u64)).collect();
        println!("— refusi, giro {seed}");
        let (score, outcomes) = measure(&mut bench, &wrong, false);
        let mut same = 0;
        for ((case, before), after) in wrong.iter().zip(&base).zip(&outcomes) {
            if before == after {
                same += 1;
            } else {
                println!("  {} {before:?} → {after:?}  {}", case.id, case.text.replace('\n', " ⏎ "));
            }
        }
        println!("REFUSI {seed} {} · stesso esito {same}/{}", score.line(), cases.len());
    }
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

/// Prompt normali che restano muti, e prompt a cui manca davvero qualcosa. Con `SPRITZER_NLI_DIR`
/// vale anche con il modello, che può vedere ripetizioni.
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
