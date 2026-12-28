//! Contrasti fra il prompt e le regole dei file di istruzioni (`CLAUDE.md`, `AGENTS.md`, …) per
//! l'analisi della prosa. I file li legge e li tiene `prompt_conflicts_glue.rs`; qui si ricavano le
//! loro proposizioni, in un thread e una volta sola per versione del file.

use std::cell::Cell;
use std::sync::{Arc, Mutex};

use super::prompt_prose_notes::Against;
use crate::entity::i18n::Lang;
use crate::entity::prompt::instruction_conflicts::InstructionFile;
use crate::entity::prompt::prose::ask::Profile;
use crate::entity::prompt::prose::{Answer, Clause, Finding, Judge, Opinion, Sentence, analyze};
use crate::entity::prompt::spell::{Lexicon, Spell, Verdict};

/// Coppie regola-richiesta mandate all'analista, oltre a quelle del prompt, che vengono prima.
const MAX_PAIRS: usize = 20;
/// Proposizioni delle regole confrontate in tutto: il confronto gira a ogni pausa nella scrittura.
const MAX_CLAUSES: usize = 300;

/// Regole di un file, pronte per il confronto.
pub(super) struct RuleFile {
    file: InstructionFile,
    sentences: Vec<Sentence>,
    clauses: Vec<Clause>,
}

/// Le parole delle regole non passano dai dizionari: di un file intero sarebbero migliaia. Gli
/// errori sulle parole che cambiano il senso (`nn`, `sovlo`) si leggono giusti lo stesso.
struct EveryWord;

impl Lexicon for EveryWord {
    fn verdict(&self, _word: &str, _lang: Lang) -> Verdict {
        Verdict::Known
    }

    fn forms(&self, _word: &str, _lang: Lang) -> Option<Vec<String>> {
        Some(Vec::new())
    }
}

impl RuleFile {
    fn read(file: InstructionFile, lang: Lang) -> Self {
        let spell = Spell::new(lang, true, Vec::new(), Vec::new());
        let (sentences, clauses) = analyze::read(&file.text, &[], lang, &spell, &EveryWord, &|_| false);
        Self { file, sentences, clauses }
    }

    /// La regola di un risultato, con il punto del file in cui è scritta.
    fn place(&self, found: Finding) -> Option<Against> {
        let at = found.other?;
        let rule = self.file.text.get(at.clone())?.to_string();
        let above = &self.file.text[..at.start];
        let line = above.matches('\n').count() as u32;
        let col = (at.start - above.rfind('\n').map_or(0, |i| i + 1)) as u32;
        Some(Against { range: found.range, reason: found.reason, rule, file: self.file.name.clone(), line, col })
    }
}

/// Regole già lette e lettura in corso.
#[derive(Default)]
pub(super) struct RulesState {
    files: Vec<Arc<RuleFile>>,
    reading: bool,
    inbox: Arc<Mutex<Option<Vec<RuleFile>>>>,
}

impl RulesState {
    /// Regole dei file `current` già pronte; quelle che mancano si leggono in un thread, che alla
    /// fine chiama `wake`.
    pub(super) fn ready(&mut self, current: &[InstructionFile], lang: Lang, wake: impl Fn() + Send + 'static) -> Vec<Arc<RuleFile>> {
        self.files.retain(|f| current.contains(&f.file));
        let missing: Vec<InstructionFile> = current.iter().filter(|c| !self.files.iter().any(|f| f.file == **c)).cloned().collect();
        if !missing.is_empty() && !self.reading {
            let inbox = self.inbox.clone();
            let job = move || {
                let read = missing.into_iter().map(|f| RuleFile::read(f, lang)).collect();
                *inbox.lock().unwrap_or_else(|e| e.into_inner()) = Some(read);
                wake();
            };
            self.reading = std::thread::Builder::new().name("prose-rules".into()).spawn(job).is_ok();
        }
        // Nell'ordine dei file: prima quelli del workspace.
        current.iter().filter_map(|c| self.files.iter().find(|f| f.file == *c).cloned()).collect()
    }

    /// Il thread sta ancora leggendo.
    pub(super) fn is_reading(&self) -> bool {
        self.reading
    }

    /// Ritira le regole lette dal thread; `true` se ce n'erano.
    pub(super) fn arrived(&mut self) -> bool {
        let Some(read) = self.inbox.lock().unwrap_or_else(|e| e.into_inner()).take() else { return false };
        self.reading = false;
        self.files.extend(read.into_iter().map(Arc::new));
        true
    }
}

/// Giudice con un tetto alle domande: oltre risponde che non c'è.
struct Capped<'a> {
    judge: &'a dyn Judge,
    left: Cell<usize>,
}

impl Judge for Capped<'_> {
    fn compare(&self, a: &str, b: &str) -> Answer<Opinion> {
        match self.left.get() {
            0 => Answer::Missing,
            left => {
                self.left.set(left - 1);
                self.judge.compare(a, b)
            }
        }
    }
}

/// Contrasti fra le regole e il prompt, prima quelli sicuri. Il secondo valore dice se mancano
/// ancora risposte.
pub(super) fn against(rules: &[Arc<RuleFile>], sentences: &[Sentence], clauses: &[Clause], judge: &dyn Judge, profile: &Profile) -> (Vec<Against>, bool) {
    if clauses.is_empty() {
        return (Vec::new(), false);
    }
    let judge = Capped { judge, left: Cell::new(MAX_PAIRS) };
    let (mut room, mut found, mut pending) = (MAX_CLAUSES, Vec::new(), false);
    for file in rules {
        let mine: Vec<Clause> = file.clauses.iter().take(room).cloned().collect();
        room -= mine.len();
        let (findings, waiting) = analyze::between((&file.sentences, mine), (sentences, clauses.to_vec()), &judge, profile);
        pending |= waiting;
        found.extend(findings.into_iter().map(|f| (f.certain, file.place(f))));
    }
    found.sort_by_key(|(certain, _)| !certain);
    (found.into_iter().filter_map(|(_, a)| a).collect(), pending)
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::entity::prompt::prose::analyze::sample::*;
    use std::cell::RefCell;
    use std::sync::mpsc::channel;
    use std::time::Duration;

    /// File di regole dalle proposizioni scritte a mano, una per riga.
    pub fn rule_file(name: &str, parts: &[B]) -> Arc<RuleFile> {
        let (text, sentences, clauses) = doc(parts);
        Arc::new(RuleFile { file: InstructionFile::new(name, text), sentences, clauses })
    }

    /// File di regole letto davvero.
    pub fn read_file(name: &str, text: &str) -> Arc<RuleFile> {
        Arc::new(RuleFile::read(InstructionFile::new(name, text), Lang::It))
    }

    pub fn ban_push() -> B {
        c("Non fare push").verb("fare", Action::Deliver).obj("push", "push", &[], M, S).ban()
    }

    fn ban(text: &str, obj: &str, lemma: &str) -> B {
        c(text).verb("modificare", Action::Mutate).obj(obj, lemma, &[], M, S).ban()
    }

    fn ask(text: &str, obj: &str, lemma: &str) -> B {
        c(text).verb("modificare", Action::Mutate).obj(obj, lemma, &[], M, S)
    }

    /// Giudice finto che conta le domande.
    #[derive(Default)]
    struct Counting(RefCell<Vec<(String, String)>>);

    impl Judge for Counting {
        fn compare(&self, a: &str, b: &str) -> Answer<Opinion> {
            self.0.borrow_mut().push((a.into(), b.into()));
            Answer::Pending
        }
    }

    #[test]
    fn a_rule_against_the_prompt_keeps_its_file_and_line() {
        let file = rule_file("CLAUDE.md", &[ask("Modifica il lexer", "il lexer", "lexer"), ban("Non modificare il parser", "il parser", "parser")]);
        let (text, sentences, clauses) = doc(&[ask("Modifica il parser", "il parser", "parser")]);
        let (found, pending) = against(&[file.clone()], &sentences, &clauses, &crate::entity::prompt::prose::NoJudge, &Profile::default());
        assert!(!pending);
        assert_eq!(found.len(), 1, "{found:?}");
        let a = &found[0];
        assert_eq!((a.file.as_str(), a.line, a.col), ("CLAUDE.md", 1, 2));
        assert_eq!(a.rule, "Non modificare il parser");
        assert_eq!(&text[a.range.clone()], "Modifica il parser");
        // Senza proposizioni nel prompt non c'è niente da confrontare.
        assert!(against(&[file], &sentences, &[], &Counting::default(), &Profile::default()).0.is_empty());
    }

    #[test]
    fn the_judge_gets_at_most_a_few_pairs_with_the_rules() {
        // Stesso bersaglio e verbi diversi: le regole da sole non decidono.
        let names: Vec<String> = (0..12).map(|i| format!("Controlla il parser {i}")).collect();
        let parts: Vec<B> = names.iter().map(|n| c(n).verb("controllare", Action::Inspect).obj("il parser", "parser", &[], M, S)).collect();
        let rules = [rule_file("CLAUDE.md", &parts), rule_file("AGENTS.md", &parts)];
        let (_, sentences, clauses) = doc(&[
            c("Esamina il parser").verb("esaminare", Action::Inspect).obj("il parser", "parser", &[], M, S),
            c("Prova il parser").verb("provare", Action::Run).obj("il parser", "parser", &[], M, S),
        ]);
        let judge = Counting::default();
        let (_, pending) = against(&rules, &sentences, &clauses, &judge, &Profile::default());
        assert!(pending);
        assert_eq!(judge.0.borrow().len(), MAX_PAIRS);
    }

    #[test]
    fn the_cap_does_not_change_the_answers() {
        let judge = Capped { judge: &Counting::default(), left: Cell::new(1) };
        assert_eq!(judge.compare("a", "b"), Answer::Pending);
        assert_eq!(judge.compare("a", "b"), Answer::Missing);
    }

    #[test]
    fn files_are_read_once_and_again_only_when_they_change() {
        let mut state = RulesState::default();
        let files = vec![InstructionFile::new("CLAUDE.md", "Non toccare il parser."), InstructionFile::new("AGENTS.md", "Usa cargo.")];
        let (tx, rx) = channel();
        let wake = |tx: &std::sync::mpsc::Sender<()>| {
            let tx = tx.clone();
            move || tx.send(()).unwrap_or(())
        };
        assert!(state.ready(&files, Lang::It, wake(&tx)).is_empty(), "si leggono in un thread");
        assert!(state.reading);
        // Una seconda analisi nel frattempo non ne avvia un altro.
        assert!(state.ready(&files, Lang::It, wake(&tx)).is_empty());
        rx.recv_timeout(Duration::from_secs(20)).expect("regole lette");
        assert!(state.arrived());
        assert!(!state.arrived());
        let first = state.ready(&files, Lang::It, wake(&tx));
        assert_eq!(first.iter().map(|f| f.file.name.as_str()).collect::<Vec<_>>(), ["CLAUDE.md", "AGENTS.md"]);
        assert!(!state.reading, "niente da rileggere");
        // Cambia un file solo: l'altro resta quello di prima.
        let changed = vec![files[0].clone(), InstructionFile::new("AGENTS.md", "Usa npm.")];
        let kept = state.ready(&changed, Lang::It, wake(&tx));
        assert_eq!(kept.len(), 1);
        assert!(Arc::ptr_eq(&kept[0], &first[0]) && state.reading);
        rx.recv_timeout(Duration::from_secs(20)).expect("file cambiato letto");
        assert!(state.arrived());
        assert_eq!(state.ready(&changed, Lang::It, wake(&tx)).len(), 2);
        assert!(rx.try_recv().is_err());
    }

    /// Quanto costa il confronto con i file di istruzioni di questo progetto:
    /// `cargo test --release --lib -- prompt_prose_rules --ignored --nocapture`
    #[test]
    #[ignore = "misura"]
    fn measure_a_long_prompt_against_the_rules() {
        let rules = |name: &str, text: &str| Arc::new(RuleFile::read(InstructionFile::new(name, text), Lang::It));
        let guide = include_str!("../../../CLAUDE.md");
        let files = [rules("CLAUDE.md", guide), rules("AGENTS.md", &guide.replace("Rust", "Go"))];
        let asks = "Aggiungi il campo totale alla griglia.\nNon modificare le API pubbliche.\nScrivi i test del parser.\nUsa cargo per la build.\nPuoi rinominare i file del modulo.\n";
        for times in [1, 4, 12] {
            let text = asks.repeat(times);
            let spell = Spell::new(Lang::It, true, Vec::new(), Vec::new());
            let start = std::time::Instant::now();
            let (sentences, clauses) = analyze::read(&text, &[], Lang::It, &spell, &EveryWord, &|_| false);
            let read = start.elapsed();
            let judge = Counting::default();
            let start = std::time::Instant::now();
            analyze::from_clauses(sentences.clone(), clauses.clone(), false, &judge, &Profile::default());
            let own = start.elapsed();
            let start = std::time::Instant::now();
            let found = against(&files, &sentences, &clauses, &judge, &Profile::default());
            println!(
                "{} proposizioni contro {}: lettura {read:?}, prompt {own:?}, regole {:?} ({} note)",
                clauses.len(),
                files.iter().map(|f| f.clauses.len()).sum::<usize>(),
                start.elapsed(),
                found.0.len(),
            );
            if times == 1 {
                for a in found.0 {
                    println!("  {} / {}:{} «{}»", a.reason, a.file, a.line + 1, a.rule);
                }
            }
        }
    }
}
