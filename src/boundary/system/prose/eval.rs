//! Misura dell'analisi della prosa su un corpus di prompt, con i dizionari e (se c'è) il modello
//! veri. Solo per i test.
//!
//! `cargo test --lib -- prose::eval::report --ignored --nocapture` stampa contrasti trovati,
//! mancati e falsi, con e senza refusi. `SPRITZER_PROSE_CORPUS` indica un altro corpus,
//! `SPRITZER_NLI_DIR` la cartella del modello (senza, valgono le sole regole),
//! `SPRITZER_PROSE_CEILING` mette al posto del modello un giudice che vede contrasti ovunque: i
//! trovati sono il massimo a cui può arrivare un modello perfetto (`filtered` o `wide`);
//! `SPRITZER_PROSE_TOTALS` stampa solo i totali (per un corpus da non guardare).

use std::fmt::Write as _;
use std::ops::Range;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use super::worker::ProseModel;
use crate::boundary::system::spell::Speller;
use crate::entity::i18n::Lang;
use crate::entity::nli::profile::{Breadth, Profile};
use crate::entity::nli::{Judgement, Scores};
use crate::entity::prompt::prose::analyze::{Input, analyze};
use crate::entity::prompt::prose::{Analysis, Answer, FindingKind, Judge, NoJudge};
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

/// Giudice che vede un contrasto in ogni coppia: conta le coppie che arrivano al modello.
struct AlwaysContrast;

impl Judge for AlwaysContrast {
    fn compare(&self, _a: &str, _b: &str) -> Answer<Judgement> {
        let sure = Scores { entailment: 0.0, neutral: 0.0, contradiction: 1.0 };
        Answer::Ready(Judgement { forward: sure, backward: sure })
    }
}

struct Bench {
    /// Filtro delle coppie da misurare con [`AlwaysContrast`].
    ceiling: Option<Breadth>,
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
        let ceiling = std::env::var("SPRITZER_PROSE_CEILING").ok().map(|b| if b == "wide" { Breadth::Wide } else { Breadth::Filtered });
        Bench { ceiling, words: Speller::default(), spell: Spell::new(Lang::It, true, Vec::new(), Vec::new()), model }
    }

    fn once(&self, text: &str) -> Analysis {
        let mut profile = self.model.as_ref().map_or_else(Profile::default, |m| m.profile());
        let mut judge: &dyn Judge = self.model.as_ref().map_or(&NoJudge, |m| m);
        if let Some(breadth) = self.ceiling {
            (profile.breadth, profile.max_pairs) = (breadth, 200);
            judge = &AlwaysContrast;
        }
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
    cases: usize,
    clean: usize,
    planted: usize,
    /// Contrasti piantati trovati, e fra questi quelli sicuri.
    found: usize,
    found_certain: usize,
    /// Contrasti che non ci sono, sui prompt puliti e su quelli con un contrasto piantato.
    false_certain: usize,
    false_advice: usize,
    others: usize,
    /// Prompt puliti con almeno un contrasto certo, e con almeno un contrasto qualsiasi.
    clean_certain: usize,
    clean_any: usize,
}

/// Esito per prompt: contrasti trovati e contrasti di troppo, per confrontare due versioni.
type Outcome = (usize, usize);

fn measure(bench: &mut Bench, cases: &[Case], log: &mut String, print: bool) -> (Score, Vec<Outcome>) {
    let mut s = Score { cases: cases.len(), ..Score::default() };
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
        if case.pairs.is_empty() {
            s.clean_any += usize::from(!contrasts.is_empty());
            s.clean_certain += usize::from(contrasts.iter().any(|f| f.certain));
        }
        let mut found = 0;
        for p in &case.pairs {
            s.planted += 1;
            match contrasts.iter().find(|f| hits(f, p)) {
                Some(f) => {
                    found += 1;
                    s.found += 1;
                    s.found_certain += usize::from(f.certain);
                }
                None if print => {
                    let _ = writeln!(log, "  {} MANCATO  «{}» / «{}»", case.id, cut(&p.0), cut(&p.1));
                }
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
                let _ = writeln!(log, "  {} {weight}  «{other}» / «{}» — {}", case.id, cut(&f.range), f.reason);
            }
        }
        for f in analysis.findings.iter().filter(|f| f.kind != FindingKind::Contrast) {
            s.others += 1;
            if print {
                let _ = writeln!(log, "  {} {:?}  «{}» — {}", case.id, f.kind, cut(&f.range), f.reason);
            }
        }
        outcomes.push((found, extra));
    }
    (s, outcomes)
}

impl Score {
    fn add(&mut self, o: &Score) {
        self.cases += o.cases;
        self.clean += o.clean;
        self.planted += o.planted;
        self.found += o.found;
        self.found_certain += o.found_certain;
        self.false_certain += o.false_certain;
        self.false_advice += o.false_advice;
        self.others += o.others;
        self.clean_certain += o.clean_certain;
        self.clean_any += o.clean_any;
    }

    fn line(&self) -> String {
        format!(
            "contrasti trovati {}/{} ({} certi) · falsi certi {} · falsi consigli {} · altre note {} · puliti segnalati {}/{} ({} con un certo)",
            self.found, self.planted, self.found_certain, self.false_certain, self.false_advice, self.others, self.clean_any, self.clean, self.clean_certain
        )
    }
}

/// Giri con i refusi, ognuno con i suoi.
const SEEDS: [u64; 2] = [1, 2];

/// Esito di una parte del corpus.
#[derive(Default)]
struct Part {
    log: String,
    plain: Score,
    time: Duration,
    /// Per ogni giro con i refusi: i conti e i prompt con lo stesso esito della versione pulita.
    typos: [(Score, usize); SEEDS.len()],
}

/// Misura una parte del corpus; `first` è la posizione del suo primo prompt.
fn run(cases: &[Case], first: usize, print: bool) -> Part {
    let mut bench = Bench::new();
    let mut part = Part::default();
    let (plain, base) = measure(&mut bench, cases, &mut part.log, print);
    part.plain = plain;
    // Tempo dell'analisi con tutte le risposte in memoria.
    let start = Instant::now();
    for case in cases {
        std::hint::black_box(bench.once(&case.text));
    }
    part.time = start.elapsed();
    for (k, seed) in SEEDS.into_iter().enumerate() {
        let wrong: Vec<Case> =
            cases.iter().enumerate().map(|(i, c)| with_typos(c, seed * 1000 + (first + i) as u64)).collect();
        let (score, outcomes) = measure(&mut bench, &wrong, &mut part.log, false);
        let mut same = 0;
        for ((case, before), after) in wrong.iter().zip(&base).zip(&outcomes) {
            if before == after {
                same += 1;
            } else if print {
                let text = case.text.replace('\n', " ⏎ ");
                let _ = writeln!(part.log, "  {} refusi {seed}: {before:?} → {after:?}  {text}", case.id);
            }
        }
        part.typos[k] = (score, same);
    }
    part
}

#[test]
#[ignore = "misura: usa dizionari e modello veri"]
fn report() {
    /// Parti misurate insieme: il tempo va quasi tutto nei suggerimenti dei dizionari.
    const PARTS: usize = 3;
    let corpus = std::env::var_os("SPRITZER_PROSE_CORPUS").map(|p| std::fs::read_to_string(p).expect("corpus"));
    let print = std::env::var_os("SPRITZER_PROSE_TOTALS").is_none();
    let cases = parse(corpus.as_deref().unwrap_or(DEV));
    let size = cases.len().div_ceil(PARTS).max(1);
    let parts: Vec<Part> = std::thread::scope(|s| {
        let runs: Vec<_> =
            cases.chunks(size).enumerate().map(|(i, part)| s.spawn(move || run(part, i * size, print))).collect();
        runs.into_iter().map(|r| r.join().expect("parte del corpus")).collect()
    });
    let mut all = Part::default();
    for part in &parts {
        print!("{}", part.log);
        all.plain.add(&part.plain);
        all.time += part.time;
        for (sum, (score, same)) in all.typos.iter_mut().zip(&part.typos) {
            sum.0.add(score);
            sum.1 += same;
        }
    }
    println!("modello: {}", if std::env::var_os("SPRITZER_NLI_DIR").is_some() { "sì" } else { "nessuno" });
    println!("PULITI   {}", all.plain.line());
    println!("tempo medio per prompt: {:.2} ms", all.time.as_secs_f64() * 1000.0 / cases.len().max(1) as f64);
    for (seed, (score, same)) in SEEDS.into_iter().zip(&all.typos) {
        println!("REFUSI {seed} {} · stesso esito {same}/{}", score.line(), score.cases);
    }
}

/// Le proposizioni lette nel corpus, una frase per riga in JSON: serve a confrontarle con un altro
/// analizzatore, fuori dal progetto.
#[test]
#[ignore = "misura: usa dizionari veri"]
fn clauses_as_json() {
    let corpus = std::env::var_os("SPRITZER_PROSE_CORPUS").map(|p| std::fs::read_to_string(p).expect("corpus"));
    let mut bench = Bench { model: None, ..Bench::new() };
    for case in parse(corpus.as_deref().unwrap_or(DEV)) {
        let a = bench.settled(&case.text);
        for (i, s) in a.sentences.iter().enumerate() {
            let clauses: Vec<_> = a
                .clauses
                .iter()
                .filter(|c| c.sentence == i)
                .map(|c| {
                    let names = |t: &[crate::entity::prompt::prose::Term]| t.iter().map(|t| t.text.clone()).collect::<Vec<_>>();
                    serde_json::json!({
                        "kind": format!("{:?}", c.kind),
                        "verb": c.verb.as_ref().map(|v| s.text[v.range.clone()].to_string()),
                        "lemma": c.verb.as_ref().map(|v| v.lemma.clone()),
                        "negated": c.negated,
                        "targets": names(&c.targets),
                        "around": names(&c.around),
                    })
                })
                .collect();
            println!("{}", serde_json::json!({"id": case.id, "lang": format!("{:?}", s.lang), "text": s.text, "clauses": clauses}));
        }
    }
}

/// Le sole regole sul corpus di sviluppo: niente contrasti «certi» sui prompt puliti, e quasi tutti
/// quelli piantati.
#[test]
fn rules_alone_find_the_planted_contrasts() {
    let cases = parse(DEV);
    let mut bench = Bench { model: None, ..Bench::new() };
    let mut log = String::new();
    let (score, _) = measure(&mut bench, &cases, &mut log, true);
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
