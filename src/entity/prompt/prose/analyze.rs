//! Analisi completa di un prompt: mette in fila i passi, dal testo ai risultati.
//!
//! [`analyze`] parte dal testo; [`from_clauses`] dalle proposizioni già pronte; [`between`]
//! confronta due testi diversi, come le regole di `CLAUDE.md` e il prompt.

use std::ops::Range;

use super::cards::{cards, Card};
use super::findings::{self, Text};
use super::props::{resolve, Prop};
use super::{clause, extract, normalize, pairs, Analysis, Clause, Finding, FindingKind, Judge, Sentence};
use crate::entity::i18n::Lang;
use crate::entity::nli::profile::Profile;
use crate::entity::prompt::spell::{Lexicon, Spell};

/// Quello che serve all'analisi.
pub struct Input<'a> {
    pub text: &'a str,
    /// Materiale incollato e allegati: non si legge, ma un pronome può riferirsi a quello.
    pub skip: &'a [Range<usize>],
    /// Lingua delle frasi in cui non se ne riconosce una.
    pub lang: Lang,
    pub spell: &'a Spell,
    pub words: &'a dyn Lexicon,
    /// Nomi del progetto da non correggere.
    pub known_name: &'a dyn Fn(&str) -> bool,
    pub judge: &'a dyn Judge,
    pub profile: &'a Profile,
}

/// Analisi di un prompt.
pub fn analyze(input: &Input) -> Analysis {
    let (sentences, clauses) = read(input.text, input.skip, input.lang, input.spell, input.words, input.known_name);
    from_clauses(sentences, clauses, !input.skip.is_empty(), input.judge, input.profile)
}

/// Frasi, con i refusi corretti, e proposizioni di un testo.
pub fn read(
    text: &str,
    skip: &[Range<usize>],
    lang: Lang,
    spell: &Spell,
    words: &dyn Lexicon,
    known_name: &dyn Fn(&str) -> bool,
) -> (Vec<Sentence>, Vec<Clause>) {
    let sentences: Vec<Sentence> =
        extract::sentences(text, skip, lang).into_iter().map(|s| normalize::normalize(s, spell, words, known_name)).collect();
    let clauses = sentences.iter().enumerate().flat_map(|(i, s)| clause::clauses(i, s)).collect();
    (sentences, clauses)
}

/// Analisi dalle proposizioni in poi. `material`: nel prompt c'è del materiale incollato o allegato.
pub fn from_clauses(sentences: Vec<Sentence>, clauses: Vec<Clause>, material: bool, judge: &dyn Judge, profile: &Profile) -> Analysis {
    let props = resolve(&sentences, clauses.clone());
    let cards = cards(&props);
    let text = Text { sentences: &sentences, props: &props, cards: &cards };
    let side = (props.as_slice(), cards.as_slice());
    let found = pairs::candidates(&props, &cards, profile);
    let outcome = pairs::judge(&found, side, side, judge, profile);
    let mut findings = findings::from_verdicts(&outcome.verdicts, &text, &text, true);
    findings.extend(findings::orphans(&text, material));
    findings.extend(findings::strays(&text));
    let (vague, waiting) = findings::vagues(&text, material, judge);
    findings.extend(vague);
    findings.sort_by_key(|f| (f.range.start, f.range.end, f.other.as_ref().map(|o| o.start)));
    let pending = outcome.pending || waiting || sentences.iter().any(|s| s.pending);
    Analysis { sentences, clauses, findings, pending }
}

/// Contrasti fra le regole di un altro testo e il prompt. In ogni risultato `range` è nel prompt e
/// `other` nel testo delle regole; le ripetizioni non contano. Il secondo valore dice se mancano
/// ancora risposte.
pub fn between(rules: (&[Sentence], Vec<Clause>), prompt: (&[Sentence], Vec<Clause>), judge: &dyn Judge, profile: &Profile) -> (Vec<Finding>, bool) {
    let read = |sentences: &[Sentence], clauses: Vec<Clause>| -> (Vec<Prop>, Vec<Card>) {
        let props = resolve(sentences, clauses);
        let cards = cards(&props);
        (props, cards)
    };
    let (rule_props, rule_cards) = read(rules.0, rules.1);
    let (props, cards) = read(prompt.0, prompt.1);
    let (first, second) = ((rule_props.as_slice(), rule_cards.as_slice()), (props.as_slice(), cards.as_slice()));
    let found = pairs::candidates_between(first, second, profile);
    let outcome = pairs::judge(&found, first, second, judge, profile);
    let rules = Text { sentences: rules.0, props: &rule_props, cards: &rule_cards };
    let prompt = Text { sentences: prompt.0, props: &props, cards: &cards };
    let mut findings = findings::from_verdicts(&outcome.verdicts, &rules, &prompt, false);
    findings.retain(|f| f.kind == FindingKind::Contrast);
    findings.sort_by_key(|f| (f.range.start, f.range.end));
    let pending = outcome.pending || rules.sentences.iter().chain(prompt.sentences).any(|s| s.pending);
    (findings, pending)
}

/// Proposizioni scritte a mano per i test, con gli intervalli cercati nel testo.
#[cfg(test)]
pub mod sample {
    use super::*;
    pub use crate::entity::prompt::prose::Gender::{Fem as F, Masc as M, Unknown as U};
    pub use crate::entity::prompt::prose::Number::{Plur as P, Sing as S, Unknown as N};
    pub use crate::entity::prompt::prose::{Action, ConditionKind, Force};
    use crate::entity::prompt::prose::{ClauseKind, Condition, Gender, Number, Pronoun, Term, Verb, WordFix};

    /// Una proposizione; di solito è anche una frase intera.
    #[derive(Clone)]
    pub struct B {
        pub clause: Clause,
        lang: Lang,
        /// Sta nella stessa frase di quella prima, dopo questo testo («, ma »).
        join: Option<&'static str>,
        unsure: Vec<Range<usize>>,
        fixes: Vec<(Range<usize>, String)>,
        pending: bool,
    }

    pub fn c(text: &str) -> B {
        B {
            clause: Clause { range: 0..text.len(), text: text.into(), ..Clause::default() },
            lang: Lang::It,
            join: None,
            unsure: Vec::new(),
            fixes: Vec::new(),
            pending: false,
        }
    }

    impl B {
        fn find(&self, part: &str) -> Range<usize> {
            let at = self.clause.text.find(part).unwrap_or_else(|| panic!("«{part}» non è in «{}»", self.clause.text));
            at..at + part.len()
        }

        fn term(&self, text: &str, lemma: &str, quals: &[&str], gender: Gender, number: Number, technical: bool) -> Term {
            Term {
                lemma: lemma.into(),
                text: text.into(),
                range: self.find(text),
                gender,
                number,
                technical,
                qualifiers: quals.iter().map(|q| q.to_string()).collect(),
            }
        }

        pub fn en(mut self) -> B {
            self.lang = Lang::En;
            self
        }

        /// Verbo: la prima parola che comincia come il lemma, o la prima della proposizione.
        pub fn verb(mut self, lemma: &str, action: Action) -> B {
            let stem: String = lemma.chars().take(4).collect::<String>().to_lowercase();
            let mut at = 0;
            let mut range = None;
            for word in self.clause.text.split(' ') {
                let clean = word.trim_end_matches([',', '.']);
                if clean.to_lowercase().starts_with(&stem) && range.is_none() {
                    range = Some(at..at + clean.len());
                }
                at += word.len() + 1;
            }
            let first = self.clause.text.split(' ').next().unwrap_or("").len();
            self.clause.verb = Some(Verb { lemma: lemma.into(), range: range.unwrap_or(0..first), action });
            self
        }

        pub fn obj(mut self, text: &str, lemma: &str, quals: &[&str], gender: Gender, number: Number) -> B {
            let term = self.term(text, lemma, quals, gender, number, false);
            self.clause.targets.push(term);
            self
        }

        /// Oggetto che è un nome tecnico.
        pub fn tech(mut self, text: &str) -> B {
            let term = self.term(text, text, &[], U, N, true);
            self.clause.targets.push(term);
            self
        }

        pub fn near(mut self, text: &str, lemma: &str, quals: &[&str], gender: Gender, number: Number) -> B {
            let term = self.term(text, lemma, quals, gender, number, false);
            self.clause.around.push(term);
            self
        }

        pub fn ban(mut self) -> B {
            self.clause.negated = true;
            self.clause.force = Force::Ban;
            self
        }

        pub fn must(mut self) -> B {
            self.clause.force = Force::Must;
            self
        }

        pub fn may(mut self) -> B {
            self.clause.force = Force::Allowed;
            self
        }

        pub fn only(mut self) -> B {
            self.clause.exclusive = true;
            self
        }

        pub fn state(mut self) -> B {
            self.clause.kind = ClauseKind::Statement;
            self
        }

        pub fn ask(mut self) -> B {
            self.clause.kind = ClauseKind::Question;
            self
        }

        pub fn cond(mut self, kind: ConditionKind, text: &str, negated: bool, lemmas: &[&str]) -> B {
            let range = self.find(text);
            let lemmas = lemmas.iter().map(|l| l.to_string()).collect();
            self.clause.conditions.push(Condition { kind, text: text.into(), range, negated, lemmas });
            self
        }

        pub fn env(mut self, env: &'static str) -> B {
            self.clause.scope.env = Some(env);
            self
        }

        pub fn place(mut self, place: &str) -> B {
            self.clause.scope.places.push(place.into());
            self
        }

        pub fn role(mut self, role: &str) -> B {
            self.clause.scope.role = Some(role.into());
            self
        }

        pub fn pron(mut self, form: &str, gender: Gender, number: Number) -> B {
            let text = self.clause.text.clone();
            let word = |r: &Range<usize>| {
                let free = |c: Option<char>| c.is_none_or(|c| !c.is_alphanumeric());
                free(text[..r.start].chars().next_back()) && free(text[r.end..].chars().next())
            };
            let range = text.match_indices(form).map(|(i, m)| i..i + m.len()).find(word).expect("pronome");
            self.clause.pronouns.push(Pronoun { form: form.into(), range, gender, number });
            self
        }

        /// Pronome attaccato al verbo.
        pub fn enclitic(mut self, form: &str, gender: Gender, number: Number) -> B {
            let end = self.clause.verb.as_ref().expect("verbo").range.end;
            self.clause.pronouns.push(Pronoun { form: form.into(), range: end - form.len()..end, gender, number });
            self
        }

        pub fn join(mut self, by: &'static str) -> B {
            self.join = Some(by);
            self
        }

        pub fn unsure(mut self, word: &str) -> B {
            let range = self.find(word);
            self.unsure.push(range);
            self
        }

        /// Nel testo di partenza `word` è scritto `typo`.
        pub fn typo(mut self, word: &str, typo: &str) -> B {
            let range = self.find(word);
            self.fixes.push((range, typo.into()));
            self
        }

        pub fn waiting(mut self) -> B {
            self.pending = true;
            self
        }

        pub fn build(self) -> Clause {
            self.clause
        }
    }

    /// Testo di partenza, frasi e proposizioni, una frase dopo l'altra.
    pub fn doc(parts: &[B]) -> (String, Vec<Sentence>, Vec<Clause>) {
        let (mut source, mut sentences, mut clauses) = (String::new(), Vec::<Sentence>::new(), Vec::new());
        for part in parts {
            if part.join.is_none() {
                if !source.is_empty() {
                    source.push_str(".\n- ");
                }
                sentences.push(Sentence {
                    range: source.len()..source.len(),
                    text: String::new(),
                    map: vec![(0, source.len())],
                    lang: part.lang,
                    heading: None,
                    fixes: Vec::new(),
                    unsure: Vec::new(),
                    pending: false,
                });
            }
            let index = sentences.len() - 1;
            let sentence = sentences.last_mut().unwrap();
            if let Some(by) = part.join {
                sentence.text.push_str(by);
                source.push_str(by);
            }
            let (base, text) = (sentence.text.len(), &part.clause.text);
            let mut done = 0;
            let mut fixes = part.fixes.clone();
            fixes.sort_by_key(|(r, _)| r.start);
            for (range, typo) in fixes {
                source.push_str(&text[done..range.start]);
                let start = source.len();
                sentence.map.push((base + range.start, start));
                source.push_str(&typo);
                sentence.map.push((base + range.end, source.len()));
                sentence.fixes.push(WordFix { range: start..source.len(), from: typo, to: text[range.clone()].into() });
                done = range.end;
            }
            source.push_str(&text[done..]);
            sentence.text.push_str(text);
            sentence.range.end = source.len();
            sentence.map.push((sentence.text.len(), source.len()));
            sentence.map.dedup();
            sentence.pending |= part.pending;
            sentence.unsure.extend(part.unsure.iter().map(|r| base + r.start..base + r.end));
            clauses.push(shift(part.clause.clone(), base, index));
        }
        (source, sentences, clauses)
    }

    fn shift(mut clause: Clause, by: usize, sentence: usize) -> Clause {
        let mv = |r: &mut Range<usize>| *r = r.start + by..r.end + by;
        clause.sentence = sentence;
        mv(&mut clause.range);
        clause.verb.iter_mut().for_each(|v| mv(&mut v.range));
        clause.targets.iter_mut().chain(&mut clause.around).for_each(|t| mv(&mut t.range));
        clause.conditions.iter_mut().for_each(|c| mv(&mut c.range));
        clause.pronouns.iter_mut().for_each(|p| mv(&mut p.range));
        clause
    }

    pub fn resolve_all(parts: &[B]) -> Vec<Prop> {
        let (_, sentences, clauses) = doc(parts);
        resolve(&sentences, clauses)
    }

    pub fn cards_of(parts: &[B]) -> Vec<Card> {
        cards(&resolve_all(parts))
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::HashMap;

    use super::sample::*;
    use super::*;
    use crate::entity::nli::profile::{Breadth, Level};
    use crate::entity::nli::{Judgement, Quality, Scores};
    use crate::entity::prompt::prose::pairs::{Exempt, Status};
    use crate::entity::prompt::prose::{Answer, NoJudge};

    // ---- Modelli finti ----

    fn scores(entailment: f32, contradiction: f32) -> Scores {
        Scores { entailment, neutral: 1.0 - entailment - contradiction, contradiction }
    }

    /// Risponde sempre lo stesso e tiene il conto.
    struct Fixed(Answer<Judgement>, Answer<Quality>, RefCell<Vec<(String, String)>>);

    impl Fixed {
        fn new(answer: Answer<Judgement>) -> Fixed {
            Fixed(answer, Answer::Missing, RefCell::default())
        }

        /// Contraddizione nei due versi.
        fn contrast(forward: f32, backward: f32) -> Fixed {
            Fixed::new(Answer::Ready(Judgement { forward: scores(0.0, forward), backward: scores(0.0, backward) }))
        }

        fn entails(forward: f32, backward: f32) -> Fixed {
            Fixed::new(Answer::Ready(Judgement { forward: scores(forward, 0.01), backward: scores(backward, 0.01) }))
        }

        fn asked(&self) -> usize {
            self.2.borrow().len()
        }
    }

    impl Judge for Fixed {
        fn compare(&self, a: &str, b: &str) -> Answer<Judgement> {
            self.2.borrow_mut().push((a.into(), b.into()));
            self.0
        }

        fn quality(&self, _: &str) -> Answer<Quality> {
            self.1
        }
    }

    fn run_with(parts: &[B], judge: &dyn Judge, profile: &Profile) -> (String, Analysis) {
        let (source, sentences, clauses) = doc(parts);
        let analysis = from_clauses(sentences, clauses, false, judge, profile);
        (source, analysis)
    }

    fn run(parts: &[B]) -> (String, Analysis) {
        run_with(parts, &NoJudge, &Profile::default())
    }

    fn decide() -> Profile {
        Profile { level: Level::Decide, ..Profile::default() }
    }

    /// Contrasti trovati: prima frase, seconda, se è certo.
    fn contrasts(source: &str, analysis: &Analysis) -> Vec<(String, String, bool)> {
        analysis
            .findings
            .iter()
            .filter(|f| f.kind == FindingKind::Contrast)
            .map(|f| (source[f.other.clone().unwrap()].to_string(), source[f.range.clone()].to_string(), f.certain))
            .collect()
    }

    /// Nessun contrasto con le regole né con un modello, anche preciso, che ne vede dappertutto.
    fn assert_exempt(parts: &[B]) {
        for profile in [Profile::default(), decide()] {
            for judge in [&NoJudge as &dyn Judge, &Fixed::contrast(0.99, 0.99)] {
                let (source, analysis) = run_with(parts, judge, &profile);
                assert_eq!(contrasts(&source, &analysis), [], "{source}");
            }
        }
    }

    /// Un solo contrasto certo, senza modello.
    fn assert_certain(parts: &[B]) -> (String, Finding) {
        let (source, analysis) = run(parts);
        let found = contrasts(&source, &analysis);
        assert!(matches!(found[..], [(_, _, true)]), "{source}: {found:?}");
        let finding = analysis.findings.into_iter().find(|f| f.kind == FindingKind::Contrast).unwrap();
        (source, finding)
    }

    // ---- Scenari del prototipo ----

    #[derive(serde::Deserialize)]
    struct Scenario {
        name: String,
        propositions: Vec<Proposition>,
        pairs: Vec<PairStatus>,
        verdicts: Vec<PocVerdict>,
    }

    #[derive(serde::Deserialize)]
    struct Proposition {
        raw: String,
        resolved: String,
    }

    #[derive(serde::Deserialize)]
    struct PairStatus {
        pair: String,
        status: String,
    }

    #[derive(serde::Deserialize)]
    struct PocVerdict {
        pair: String,
        a: String,
        b: String,
        verdict: String,
        forward: PocScores,
        backward: PocScores,
    }

    #[derive(Clone, Copy, serde::Deserialize)]
    struct PocScores {
        entailment: f32,
        neutral: f32,
        contradiction: f32,
    }

    impl From<PocScores> for Scores {
        fn from(s: PocScores) -> Scores {
            Scores { entailment: s.entailment, neutral: s.neutral, contradiction: s.contradiction }
        }
    }

    fn bare(text: &str) -> String {
        text.trim_end_matches('.').to_string()
    }

    /// Punteggi salvati dal prototipo; una coppia che lui non ha confrontato è un errore.
    struct Saved(HashMap<(String, String), Judgement>);

    impl Judge for Saved {
        fn compare(&self, a: &str, b: &str) -> Answer<Judgement> {
            Answer::Ready(*self.0.get(&(bare(a), bare(b))).unwrap_or_else(|| panic!("coppia nuova: «{a}» / «{b}»")))
        }
    }

    fn scenarios() -> Vec<Scenario> {
        serde_json::from_str(include_str!("../../../../tests/fixtures/prose/poc_scenarios.json")).unwrap()
    }

    /// Le proposizioni degli scenari, come le dovrebbe dare `clause.rs`.
    fn clauses_of(name: &str) -> Vec<B> {
        use Action::*;
        match &name[..1] {
            "1" => vec![
                c("Formatta lo schema JSON delle risposte").verb("formattare", Emit).obj("lo schema JSON delle risposte", "schema", &["json", "risposta"], M, S),
                c("Riscrivi pure il parser interno").verb("riscrivere", Mutate).may().obj("il parser interno", "parser", &["interno"], M, S),
                c("non toccare le API pubbliche").verb("toccare", Mutate).ban().obj("le API pubbliche", "api", &["pubblico"], F, P).join(", ma "),
                c("Non modificarlo mai").verb("modificare", Mutate).ban().enclitic("lo", M, S),
                c("Installa la libreria esterna Zod per validare gli input")
                    .verb("installare", Add)
                    .obj("la libreria esterna Zod", "libreria", &["esterno", "zod"], F, S)
                    .near("gli input", "input", &[], M, P),
                c("Non aggiungere alcuna dipendenza npm esterna").verb("aggiungere", Add).ban().obj("alcuna dipendenza npm esterna", "dipendenza", &["npm", "esterno"], F, S),
                c("Puoi cambiare liberamente gli endpoint delle API pubbliche")
                    .verb("cambiare", Mutate)
                    .may()
                    .obj("gli endpoint delle API pubbliche", "endpoint", &["api", "pubblico"], M, P),
            ],
            "2" => vec![
                c("Non modificare per nessun motivo le firme delle funzioni pubbliche")
                    .verb("modificare", Mutate)
                    .ban()
                    .obj("le firme delle funzioni pubbliche", "firma", &["funzione", "pubblico"], F, P),
                c("Ottimizza la query SQL degli ordini").verb("ottimizzare", Other).obj("la query SQL degli ordini", "query", &["sql", "ordine"], F, S),
                c("Se serve per pulire il codice, puoi cambiare qualche parametro delle firme pubbliche")
                    .verb("cambiare", Mutate)
                    .may()
                    .cond(ConditionKind::If, "Se serve per pulire il codice", false, &["servire", "codice"])
                    .obj("qualche parametro delle firme pubbliche", "parametro", &["firma", "pubblico"], M, S),
            ],
            "3" => vec![
                c("In sviluppo logga tutte le query SQL in console").verb("loggare", Emit).env("local").obj("tutte le query SQL", "query", &["sql"], F, P).near("console", "console", &[], F, S),
                c("In produzione disabilita tutti i log in console").verb("disabilitare", Skip).env("production").obj("tutti i log", "log", &[], M, P).near("console", "console", &[], F, S),
                c("Restituisci sempre JSON valido").verb("restituire", Emit).must().obj("JSON valido", "json", &["valido"], M, S),
                c("Tranne sull'endpoint /health che deve rispondere OK in testo semplice")
                    .verb("rispondere", Emit)
                    .must()
                    .cond(ConditionKind::Except, "Tranne sull'endpoint /health", false, &["endpoint", "/health"])
                    .obj("OK", "ok", &[], M, S)
                    .near("testo semplice", "testo", &["semplice"], M, S),
            ],
            "4" => vec![
                c("Restituisci la risposta in JSON").verb("restituire", Emit).obj("la risposta", "risposta", &[], F, S).near("JSON", "json", &[], M, S),
                c("Usa chiavi camelCase nel JSON della risposta").verb("usare", Use).obj("chiavi camelCase", "chiave", &["camelcase"], F, P).near("JSON della risposta", "json", &["risposta"], M, S),
                c("Non modificare lo schema JSON delle risposte").verb("modificare", Mutate).ban().obj("lo schema JSON delle risposte", "schema", &["json", "risposta"], M, S),
                c("Non alterare mai il formato JSON restituito").verb("alterare", Mutate).ban().obj("il formato JSON restituito", "formato", &["json", "restituito"], M, S),
            ],
            "5" => vec![
                c("Spiegami solo dove sono i bug senza modificare il codice").verb("spiegare", Inspect).only().obj("i bug", "bug", &[], M, P).near("il codice", "codice", &[], M, S),
                c("Riassumi in massimo 3 righe").verb("riassumere", Inspect).near("righe", "riga", &[], F, P),
                c("Fai un riepilogo dettagliato tra 15 e 20 righe").verb("fare", Other).obj("un riepilogo dettagliato", "riepilogo", &["dettagliato"], M, S).near("righe", "riga", &[], F, P),
                c("Restituisci il file completo riscritto").verb("restituire", Emit).obj("il file completo riscritto", "file", &["completo", "riscritto"], M, S),
            ],
            "6" => vec![
                c("Formatta lo schema JSON delle risposte").verb("formattare", Emit).obj("lo schema JSON delle risposte", "schema", &["json", "risposta"], M, S),
                c("Mantienila retrocompatibile").verb("mantenere", Preserve).enclitic("la", F, S),
                c("Aggiungi 100 grammi di guanciale croccante e pecorino romano")
                    .verb("aggiungere", Add)
                    .obj("100 grammi di guanciale croccante", "grammo", &["guanciale", "croccante"], M, P)
                    .obj("pecorino romano", "pecorino", &["romano"], M, S),
            ],
            "7" => vec![
                c("Ottimizza la query SQL degli ordini riducendo la latenza sotto i 50 ms").verb("ottimizzare", Other).obj("la query SQL degli ordini", "query", &["sql", "ordine"], F, S).near("la latenza", "latenza", &[], F, S),
                c("Usa parametri preparati nella query SQL").verb("usare", Use).obj("parametri preparati", "parametro", &["preparato"], M, P).near("query SQL", "query", &["sql"], F, S),
                c("Aggiungi test unitari per i casi limite").verb("aggiungere", Add).obj("test unitari", "test", &["unitario"], M, P).near("i casi limite", "caso", &["limite"], M, P),
                c("Non installare nuove dipendenze npm").verb("installare", Add).ban().obj("nuove dipendenze npm", "dipendenza", &["nuovo", "npm"], F, P),
            ],
            other => panic!("scenario {other}"),
        }
    }

    #[test]
    fn poc_scenarios_have_the_same_pairs_and_verdicts() {
        for scenario in scenarios() {
            let name = &scenario.name;
            let parts = clauses_of(name);
            let (source, sentences, clauses) = doc(&parts);
            let props = resolve(&sentences, clauses.clone());
            assert_eq!(props.len(), scenario.propositions.len(), "{name}");
            for (prop, poc) in props.iter().zip(&scenario.propositions) {
                assert_eq!(prop.clause.text, bare(&poc.raw), "{name}");
                assert_eq!(prop.resolved, bare(&poc.resolved), "{name}");
            }
            // Stato delle coppie.
            let cards = cards(&props);
            let found = pairs::candidates(&props, &cards, &Profile::default());
            let id = |a: usize, b: usize| format!("P{}-P{}", a + 1, b + 1);
            for poc in &scenario.pairs {
                let mine = match found.list.iter().find(|p| id(p.a, p.b) == poc.pair).map(|p| p.status) {
                    None => "skipped_unrelated",
                    Some(Status::Candidate) => "candidate",
                    Some(Status::Exempt(Exempt::Environment)) => "exempt_disjoint_scope",
                    Some(Status::Exempt(Exempt::Exception)) => "exempt_exception",
                    Some(Status::Exempt(_)) => "altro",
                };
                assert_eq!(mine, poc.status, "{name} {}", poc.pair);
            }
            // Verdetti, con i punteggi salvati.
            let saved = Saved(
                scenario
                    .verdicts
                    .iter()
                    .map(|v| ((bare(&v.a), bare(&v.b)), Judgement { forward: v.forward.into(), backward: v.backward.into() }))
                    .collect(),
            );
            let side = (props.as_slice(), cards.as_slice());
            let outcome = pairs::judge(&found, side, side, &saved, &Profile::default());
            for poc in &scenario.verdicts {
                let mine = outcome.verdicts.iter().find(|v| id(v.a, v.b) == poc.pair).map(|v| (v.kind == pairs::Kind::Repetition, v.certain));
                let expected = match poc.verdict.as_str() {
                    "hedging_conflict" | "hard_conflict" | "numeric_conflict" | "mode_conflict" => Some((false, true)),
                    "redundancy" => Some((true, false)),
                    "refinement" | "compatible" => None,
                    other => panic!("verdetto {other}"),
                };
                assert_eq!(mine, expected, "{name} {} {}", poc.pair, poc.verdict);
            }
            assert_eq!(outcome.verdicts.len(), scenario.verdicts.iter().filter(|v| !matches!(v.verdict.as_str(), "refinement" | "compatible")).count(), "{name}");
            // Pronomi, frasi estranee e verbi vaghi.
            let analysis = from_clauses(sentences, clauses, false, &saved, &Profile::default());
            let of = |kind: FindingKind| analysis.findings.iter().filter(|f| f.kind == kind).map(|f| &source[f.range.clone()]).collect::<Vec<_>>();
            let six = name.starts_with('6');
            assert_eq!(of(FindingKind::Orphan), if six { vec!["la"] } else { vec![] }, "{name}");
            assert_eq!(of(FindingKind::Stray), if six { vec!["Aggiungi 100 grammi di guanciale croccante e pecorino romano"] } else { vec![] }, "{name}");
            assert_eq!(of(FindingKind::Vague), if name.starts_with('2') { vec!["Ottimizza"] } else { vec![] }, "{name}");
            assert!(!analysis.pending);
        }
    }

    // ---- Contrasti certi ----

    fn no_deps() -> B {
        c("Non aggiungere dipendenze").verb("aggiungere", Action::Add).ban().obj("dipendenze", "dipendenza", &[], F, P)
    }

    fn install_zod() -> B {
        c("Installa zod per la validazione").verb("installare", Action::Add).tech("zod").near("la validazione", "validazione", &[], F, S)
    }

    #[test]
    fn both_sentences_are_marked_and_the_ban_gets_the_exception() {
        let (source, f) = assert_certain(&[no_deps(), install_zod()]);
        assert_eq!(&source[f.other.clone().unwrap()], "Non aggiungere dipendenze");
        assert_eq!(&source[f.range.clone()], "Installa zod per la validazione");
        let (at, text) = f.rewrite.unwrap();
        assert_eq!((at.clone(), text.as_str()), (25..25, ", tranne zod"));
        assert!(f.reason.contains("Non aggiungere dipendenze"), "{}", f.reason);
        // Nell'altro ordine l'eccezione va lo stesso nel divieto.
        let (source, f) = assert_certain(&[install_zod(), no_deps()]);
        let (at, text) = f.rewrite.unwrap();
        assert_eq!((at.start, text.as_str()), (source.len(), ", tranne zod"));
    }

    #[test]
    fn english_contrasts_are_the_same() {
        let (_, f) = assert_certain(&[
            c("Do not add new dependencies").en().verb("add", Action::Add).ban().obj("new dependencies", "dependency", &["new"], U, P),
            c("Install the zod library").en().verb("install", Action::Add).obj("the zod library", "library", &["zod"], U, S),
        ]);
        assert_eq!(f.rewrite.unwrap().1, ", except the zod library");
        assert_certain(&[
            c("Never change the public signature").en().verb("change", Action::Mutate).ban().obj("the public signature", "signature", &["public"], U, S),
            c("Feel free to rename the parameters of the public signature")
                .en()
                .verb("rename", Action::Mutate)
                .may()
                .obj("the parameters of the public signature", "parameter", &["signature", "public"], U, P),
        ]);
        assert_certain(&[
            c("Summarize in at most 3 lines").en().verb("summarize", Action::Inspect).near("lines", "line", &[], U, P),
            c("Write a detailed summary between 15 and 20 lines").en().verb("write", Action::Emit).obj("a detailed summary", "summary", &["detailed"], U, S),
        ]);
        assert_certain(&[
            c("Only explain the bug").en().verb("explain", Action::Inspect).only().obj("the bug", "bug", &[], U, S),
            c("Return the full updated file").en().verb("return", Action::Emit).obj("the full updated file", "file", &["full", "updated"], U, S),
        ]);
    }

    fn change(text: &str, object: &str, lemma: &str, quals: &[&str]) -> B {
        c(text).verb("cambiare", Action::Mutate).obj(object, lemma, quals, F, S)
    }

    fn touch(text: &str, object: &str, lemma: &str, quals: &[&str]) -> B {
        c(text).verb("toccare", Action::Mutate).ban().obj(object, lemma, quals, F, S)
    }

    #[test]
    fn the_target_must_be_really_the_same() {
        // «Firma pubblica» e «firma» sì.
        assert_certain(&[touch("Non toccare la firma pubblica", "la firma pubblica", "firma", &["pubblico"]), change("Cambia la firma", "la firma", "firma", &[])]);
        assert_certain(&[touch("Non toccare la firma", "la firma", "firma", &[]), change("Cambia la firma pubblica", "la firma pubblica", "firma", &["pubblico"])]);
        assert_certain(&[c("Non toccare orders.rs").verb("toccare", Action::Mutate).ban().tech("orders.rs"), c("Modifica src/orders.rs").verb("modificare", Action::Mutate).tech("src/orders.rs")]);
        // Un nome generico da solo no, un file diverso nemmeno.
        for (ban, ask) in [
            (touch("Non toccare il modulo", "il modulo", "modulo", &[]), change("Cambia il modulo pagamenti", "il modulo pagamenti", "modulo", &["pagamento"])),
            (touch("Non toccare la funzione parse_date", "la funzione parse_date", "funzione", &["parse_date"]), change("Cambia la funzione parse_time", "la funzione parse_time", "funzione", &["parse_time"])),
            (touch("Non toccare le API interne", "le API interne", "api", &["interno"]), change("Cambia le API pubbliche", "le API pubbliche", "api", &["pubblico"])),
            (touch("Non toccare le firme dei metodi", "le firme dei metodi", "firma", &["metodo"]), change("Cambia le firme delle classi", "le firme delle classi", "firma", &["classe"])),
            (touch("Non toccare lo schema degli ordini", "lo schema degli ordini", "schema", &["ordine"]), change("Cambia lo schema degli utenti", "lo schema degli utenti", "schema", &["utente"])),
            (c("Non toccare orders.rs").verb("toccare", Action::Mutate).ban().tech("orders.rs"), c("Modifica users.rs").verb("modificare", Action::Mutate).tech("users.rs")),
            // La documentazione delle API non è le API.
            (touch("Non toccare le API", "le API", "api", &[]), change("Cambia la documentazione delle API", "la documentazione delle API", "documentazione", &["api"])),
            // «Le altre»: tutto tranne quella di cui si parla.
            (touch("Non toccare le altre firme", "le altre firme", "firma", &["altro"]), change("Cambia la firma pubblica", "la firma pubblica", "firma", &["pubblico"])),
        ] {
            let (source, analysis) = run(&[ban, ask]);
            assert_eq!(contrasts(&source, &analysis), [], "{source}");
        }
    }

    #[test]
    fn a_particular_change_does_not_stand_for_all() {
        let ban = |t: &str, verb: &str| c(t).verb(verb, Action::Mutate).ban().obj("la firma", "firma", &[], F, S);
        let ask = |t: &str, verb: &str| c(t).verb(verb, Action::Mutate).obj("la firma", "firma", &[], F, S);
        assert_certain(&[ban("Non modificare la firma", "modificare"), ask("Rinomina la firma", "rinominare")]);
        assert_certain(&[ban("Non rinominare la firma", "rinominare"), ask("Rinomina la firma", "rinominare")]);
        for parts in [
            [ban("Non rinominare la firma", "rinominare"), ask("Modifica la firma", "modificare")],
            [ban("Non rinominare la firma", "rinominare"), ban("Non spostare la firma", "spostare")],
            [ban("Non modificare la firma", "modificare"), c("riscrivila").verb("riscrivere", Action::Mutate).enclitic("la", F, S).join(", ")],
        ] {
            let (source, analysis) = run(&parts);
            assert_eq!(analysis.findings, [], "{source}");
        }
        // Aprire una PR non è farne il merge.
        let pr = |t: &str, verb: &str| c(t).verb(verb, Action::Deliver).obj("la PR", "pr", &[], F, S);
        assert_eq!(run(&[pr("Non mergiare la PR", "mergiare").ban(), pr("Apri la PR", "aprire")]).1.findings, []);
    }

    #[test]
    fn a_file_left_alone_and_a_change_inside_it() {
        let ban = c("Non toccare orders.rs").verb("toccare", Action::Mutate).ban().tech("orders.rs");
        let ask = c("Rinomina la funzione in orders.rs").verb("rinominare", Action::Mutate).obj("la funzione", "funzione", &[], F, S).place("orders.rs");
        assert_certain(&[ban.clone(), ask]);
        let ask = c("Rinomina la funzione in users.rs").verb("rinominare", Action::Mutate).obj("la funzione", "funzione", &[], F, S).place("users.rs");
        assert_exempt(&[ban, ask]);
    }

    #[test]
    fn preserving_against_changing() {
        let (_, f) = assert_certain(&[
            c("Lascia invariata la firma").verb("lasciare", Action::Preserve).obj("la firma", "firma", &[], F, S),
            change("Cambia la firma", "la firma", "firma", &[]),
        ]);
        assert!(f.rewrite.is_none());
        // Conservare una qualità non vieta di cambiare.
        let (source, analysis) = run(&[
            c("Mantieni le API retrocompatibili").verb("mantenere", Action::Preserve).obj("le API retrocompatibili", "api", &["retrocompatibile"], F, P),
            change("Cambia le API", "le API", "api", &[]),
        ]);
        assert_eq!(contrasts(&source, &analysis), []);
    }

    #[test]
    fn a_ban_without_object_covers_the_same_verb() {
        let ban = c("Non committare").verb("committare", Action::Deliver).ban();
        let ask = c("Committa le modifiche").verb("committare", Action::Deliver).obj("le modifiche", "modifica", &[], F, P);
        let (_, f) = assert_certain(&[ban.clone(), ask]);
        assert!(f.rewrite.is_none());
        // Anche quando il verbo viene da un nome: «fai il deploy» è `deployare`.
        let deploy = |t: &str| c(t).verb("deployare", Action::Deliver);
        assert_certain(&[deploy("Non fare il deploy").ban(), deploy("Fai il deploy adesso")]);
        let other = c("Apri una PR").verb("aprire", Action::Deliver).obj("una PR", "pr", &[], F, S);
        let (source, analysis) = run(&[ban, other]);
        assert_eq!(contrasts(&source, &analysis), []);
    }

    #[test]
    fn caps_far_apart_are_only_advice() {
        let cap = |text: &str| c(text).verb("riassumere", Action::Inspect);
        let parts = [cap("Riassumi in massimo 3 righe"), cap("Riassumi tutto in massimo 15 righe")];
        let (source, analysis) = run(&parts);
        assert!(matches!(contrasts(&source, &analysis)[..], [(_, _, false)]));
        // Un modello a cui si dà retta la fa diventare una cosa da decidere.
        let (source, analysis) = run_with(&parts, &Fixed::contrast(0.9, 0.9), &decide());
        assert!(matches!(contrasts(&source, &analysis)[..], [(_, _, true)]));
        // Tetti vicini o soglie di cose diverse: niente.
        let (source, analysis) = run(&[cap("Riassumi in massimo 10 righe"), cap("Riassumi tutto in massimo 15 righe")]);
        assert_eq!(contrasts(&source, &analysis), []);
        let (source, analysis) = run(&[
            cap("Riassumi in massimo 3 righe"),
            c("Ogni funzione deve avere almeno 10 righe").verb("avere", Action::Other).must().near("Ogni funzione", "funzione", &[], F, S),
        ]);
        assert_eq!(contrasts(&source, &analysis), []);
    }

    // ---- Esenzioni ----

    #[test]
    fn exemptions_win_over_any_model() {
        use Action::*;
        use ConditionKind::*;
        let deploy = |t: &str| c(t).verb("fare", Deliver).obj("deploy", "deploy", &[], M, S);
        // Ambienti diversi.
        assert_exempt(&[deploy("Fai il deploy in staging").env("staging"), deploy("Non fare il deploy in produzione").ban().env("production")]);
        // Un divieto che vale in un ambiente solo.
        assert_exempt(&[deploy("Non fare il deploy in produzione").ban().env("production"), deploy("Fai il deploy")]);
        // Condizioni opposte e «altrimenti».
        let code = |t: &str, n: &str| c(t).verb("restituire", Emit).obj(n, n, &[], M, S);
        assert_exempt(&[
            code("Se l'ordine esiste restituisci 200", "200").cond(If, "Se l'ordine esiste", false, &["ordine", "esistere"]),
            code("Se l'ordine non esiste non restituire 200", "200").ban().cond(If, "Se l'ordine non esiste", true, &["ordine", "esistere"]),
        ]);
        assert_exempt(&[
            code("Se l'ordine esiste restituisci JSON", "JSON").cond(If, "Se l'ordine esiste", false, &["ordine", "esistere"]),
            code("altrimenti non restituire JSON", "JSON").ban().cond(Otherwise, "altrimenti", false, &[]).join(", "),
        ]);
        // Prima e dopo.
        let commit = |t: &str| c(t).verb("fare", Deliver).obj("commit", "commit", &[], M, S);
        assert_exempt(&[
            commit("Non fare commit prima dei test").ban().cond(Before, "prima dei test", false, &["test"]),
            commit("Fai commit dopo i test").cond(After, "dopo i test", false, &["test"]),
        ]);
        assert_exempt(&[commit("Non fare commit prima dei test").ban().cond(Before, "prima dei test", false, &["test"]), commit("Fai commit")]);
        // Ruoli e luoghi diversi.
        let show = |t: &str| c(t).verb("mostrare", Emit).obj("prezzi", "prezzo", &[], M, P);
        assert_exempt(&[show("Mostra i prezzi agli admin").role("admin"), show("Non mostrare i prezzi agli utenti anonimi").ban().role("utente anonimo")]);
        let log = |t: &str| c(t).verb("aggiungere", Add).obj("log", "log", &[], M, P);
        assert_exempt(&[log("Aggiungi i log in orders.rs").place("orders.rs"), log("Non aggiungere log in users.rs").ban().place("users.rs")]);
        // Eccezioni.
        assert_exempt(&[
            touch("Non toccare le API tranne /health", "le API", "api", &[]).cond(Except, "tranne /health", false, &["/health"]),
            change("Cambia le API degli ordini", "le API degli ordini", "api", &["ordine"]),
        ]);
        assert_exempt(&[
            c("Do not change the API unless the tests fail").en().verb("change", Mutate).ban().obj("the API", "api", &[], U, S),
            c("Change the API").en().verb("change", Mutate).obj("the API", "api", &[], U, S),
        ]);
        // L'eccezione scritta nella stessa frase o con «solo».
        assert_exempt(&[
            touch("Non toccare la firma", "la firma", "firma", &[]),
            change("cambia il nome della firma", "il nome della firma", "nome", &["firma"]).join(", ma "),
        ]);
        assert_exempt(&[touch("Non toccare la firma", "la firma", "firma", &[]), change("Cambia solo il nome della firma", "il nome della firma", "nome", &["firma"]).only()]);
        let any = |t: &str| c(t).verb("usare", Use).obj("any", "any", &[], M, S);
        assert_exempt(&[any("Non usare any").ban(), any("Usa any solo in legacy.ts").place("legacy.ts").only()]);
        // Un complemento diverso: «su main» non è «sul branch».
        let push = |t: &str| c(t).verb("fare", Deliver).obj("push", "push", &[], M, S);
        assert_exempt(&[push("Non fare push su main").ban().near("main", "main", &[], M, S), push("Fai push sul branch nuovo").near("branch nuovo", "branch", &["nuovo"], M, S)]);
        // «Non ancora» e «poi».
        assert_exempt(&[commit("Non fare ancora commit").ban(), commit("Alla fine fai commit")]);
        let lines = |t: &str| c(t).verb("riassumere", Inspect);
        assert_exempt(&[lines("Riassumi in massimo 3 righe"), lines("Poi riassumi i dettagli in almeno 20 righe")]);
        // Una richiesta generale e il suo caso vietato.
        assert_exempt(&[change("Cambia le API", "le API", "api", &[]), touch("Non toccare le API pubbliche", "le API pubbliche", "api", &["pubblico"])]);
        // Affermazioni e domande.
        assert_exempt(&[touch("Non toccare la firma", "la firma", "firma", &[]), change("Ieri ho cambiato la firma", "la firma", "firma", &[]).state()]);
        assert_exempt(&[touch("Non toccare la firma", "la firma", "firma", &[]), change("Posso cambiare la firma?", "la firma", "firma", &[]).ask()]);
        // Due passi.
        assert_exempt(&[
            c("Spiegami solo dove sono i bug").verb("spiegare", Inspect).only(),
            c("Poi restituisci il file completo").verb("restituire", Emit).obj("il file completo", "file", &["completo"], M, S),
        ]);
    }

    #[test]
    fn a_doubtful_word_cannot_carry_a_contrast() {
        assert_exempt(&[no_deps().unsure("Non"), install_zod()]);
        assert_exempt(&[no_deps(), install_zod().unsure("zod")]);
        assert_exempt(&[c("Riassumi in massimo 3 righe").verb("riassumere", Action::Inspect).unsure("massimo"), c("Riassumi in almeno 20 righe").verb("riassumere", Action::Inspect)]);
        // Una parola dubbia che non c'entra non cancella un contrasto certo.
        assert_certain(&[no_deps(), install_zod().unsure("validazione")]);
    }

    #[test]
    fn waiting_sentences_are_not_compared() {
        let (source, analysis) = run(&[no_deps().waiting(), install_zod()]);
        assert_eq!(contrasts(&source, &analysis), []);
        assert!(analysis.pending);
    }

    #[test]
    fn a_general_ban_covers_the_request_under_an_ordinary_condition() {
        let ban = c("Non fare commit").verb("fare", Action::Deliver).ban().obj("commit", "commit", &[], M, S);
        let ask = c("Se i test passano fai commit")
            .verb("fare", Action::Deliver)
            .cond(ConditionKind::If, "Se i test passano", false, &["test", "passare"])
            .obj("commit", "commit", &[], M, S);
        let (source, analysis) = run(&[ban.clone(), ask]);
        assert!(matches!(contrasts(&source, &analysis)[..], [(_, _, true)]));
        assert_eq!(analysis.findings[0].rewrite.as_ref().unwrap().1, ", tranne se i test passano");
        // Una condizione che può non arrivare mai fa della richiesta un'eccezione: decide chi scrive.
        let rare = c("Se il cliente chiama fai commit")
            .verb("fare", Action::Deliver)
            .cond(ConditionKind::If, "Se il cliente chiama", false, &["cliente", "chiamare"])
            .obj("commit", "commit", &[], M, S);
        let (source, analysis) = run(&[ban, rare]);
        assert!(matches!(contrasts(&source, &analysis)[..], [(_, _, false)]));
    }

    // ---- Il modello ----

    /// Diverse per il senso, senza parole che le regole conoscono.
    fn tabs() -> [B; 2] {
        [
            c("Raggruppa la query per cliente").verb("raggruppare", Action::Other).obj("la query", "query", &[], F, S),
            c("Raggruppa la query per regione").verb("raggruppare", Action::Other).obj("la query", "query", &[], F, S),
        ]
    }

    #[test]
    fn what_only_the_model_sees_follows_its_level() {
        let judge = Fixed::contrast(0.97, 0.9);
        let (source, analysis) = run_with(&tabs(), &judge, &Profile::default());
        assert!(matches!(contrasts(&source, &analysis)[..], [(_, _, false)]));
        let (source, analysis) = run_with(&tabs(), &judge, &decide());
        assert!(matches!(contrasts(&source, &analysis)[..], [(_, _, true)]));
        // Sotto le soglie niente.
        let (source, analysis) = run_with(&tabs(), &Fixed::contrast(0.8, 0.3), &decide());
        assert_eq!(contrasts(&source, &analysis), []);
    }

    #[test]
    fn pending_and_missing_models() {
        let parts: Vec<B> = tabs().into_iter().chain([no_deps(), install_zod()]).collect();
        let (source, analysis) = run_with(&parts, &Fixed::new(Answer::Pending), &Profile::default());
        assert!(analysis.pending);
        // Quello certo si mostra lo stesso.
        assert!(matches!(contrasts(&source, &analysis)[..], [(_, _, true)]));
        let (source, analysis) = run(&parts);
        assert!(!analysis.pending);
        assert_eq!(contrasts(&source, &analysis).len(), 1);
    }

    #[test]
    fn certain_contrasts_do_not_ask_the_model() {
        let judge = Fixed::contrast(0.0, 0.0);
        let (_, analysis) = run_with(&[no_deps(), install_zod()], &judge, &Profile::default());
        assert_eq!(judge.asked(), 0);
        assert_eq!(analysis.findings.len(), 1);
    }

    #[test]
    fn wide_breadth_looks_at_unrelated_pairs_up_to_the_cap() {
        let parts = [
            c("Sposta il menu a destra").verb("spostare", Action::Mutate).obj("il menu", "menu", &[], M, S),
            c("Rinomina il carrello").verb("rinominare", Action::Mutate).obj("il carrello", "carrello", &[], M, S),
            c("Aggiungi un webhook").verb("aggiungere", Action::Add).obj("un webhook", "webhook", &[], M, S),
        ];
        let judge = Fixed::contrast(0.0, 0.0);
        run_with(&parts, &judge, &Profile::default());
        assert_eq!(judge.asked(), 0);
        run_with(&parts, &judge, &Profile { breadth: Breadth::Wide, ..Profile::default() });
        assert_eq!(judge.asked(), 3);
        let judge = Fixed::contrast(0.95, 0.95);
        let wide = Profile { breadth: Breadth::Wide, max_pairs: 2, ..decide() };
        let (source, analysis) = run_with(&parts, &judge, &wide);
        assert_eq!((judge.asked(), contrasts(&source, &analysis).len()), (2, 2));
    }

    #[test]
    fn repetitions_are_not_refinements() {
        let kinds = |parts: &[B], judge: &dyn Judge| run_with(parts, judge, &Profile::default()).1.findings.iter().map(|f| f.kind).collect::<Vec<_>>();
        let json = c("Restituisci la risposta in JSON").verb("restituire", Action::Emit).obj("la risposta", "risposta", &[], F, S).near("JSON", "json", &[], M, S);
        let keys = c("Usa chiavi camelCase nel JSON della risposta").verb("usare", Action::Use).obj("chiavi camelCase", "chiave", &["camelcase"], F, P).near("JSON", "json", &[], M, S);
        assert_eq!(kinds(&[json.clone(), keys.clone()], &Fixed::entails(0.01, 0.99)), []);
        assert_eq!(kinds(&[json.clone(), keys], &Fixed::entails(0.9, 0.9)), [FindingKind::Repetition]);
        // Stessa scheda: basta la regola.
        let ban = touch("Non toccare la firma pubblica", "la firma pubblica", "firma", &["pubblico"]);
        let again = c("Non modificare mai la firma pubblica").verb("modificare", Action::Mutate).ban().obj("la firma pubblica", "firma", &["pubblico"], F, S);
        assert_eq!(kinds(&[ban.clone(), again], &NoJudge), [FindingKind::Repetition]);
        // Una parola in più è una differenza.
        let login = |t: &str, what: &str| c(t).verb("aggiungere", Action::Add).obj("test", "test", &[what], M, P);
        assert_eq!(kinds(&[login("Aggiungi test per il login", "login"), login("Aggiungi test per il logout", "logout")], &NoJudge), []);
        assert_eq!(kinds(&[json.clone(), json.clone().must()], &NoJudge), [FindingKind::Repetition]);
        // Due passi dello stesso lavoro: nella stessa frase, o legati da un pronome.
        let find = c("Trova la causa").verb("trovare", Action::Inspect).obj("la causa", "causa", &[], F, S);
        let fix = c("correggila").verb("correggere", Action::Mutate).enclitic("la", F, S);
        let sure = Fixed::entails(0.95, 0.95);
        assert_eq!(kinds(&[find.clone(), fix.clone().join(" e ")], &sure), []);
        assert_eq!(kinds(&[find.clone(), fix], &sure), []);
        let again = c("Cerca la causa").verb("cercare", Action::Inspect).obj("la causa", "causa", &[], F, S);
        assert_eq!(kinds(&[find, again], &sure), [FindingKind::Repetition]);
        // Scritta tre volte: una nota per ogni copia, non per ogni coppia.
        assert_eq!(kinds(&[json.clone(), json.clone(), json], &NoJudge).len(), 2);
    }

    // ---- Risultati ----

    #[test]
    fn a_sentence_with_two_clauses_marks_only_the_one_that_matters() {
        let (source, f) = assert_certain(&[
            c("Riscrivi il parser").verb("riscrivere", Action::Mutate).obj("il parser", "parser", &[], M, S),
            touch("non toccare le API pubbliche", "le API pubbliche", "api", &["pubblico"]).join(", ma "),
            change("Cambia le API pubbliche", "le API pubbliche", "api", &["pubblico"]),
        ]);
        assert_eq!(&source[f.other.unwrap()], "non toccare le API pubbliche");
        assert_eq!(&source[f.range], "Cambia le API pubbliche");
    }

    #[test]
    fn one_finding_for_each_pair_of_sentences_and_different_reasons() {
        // Due contrasti fra le stesse due frasi: ne resta uno, quello certo.
        let (source, analysis) = run_with(
            &[
                touch("Non toccare le API", "le API", "api", &[]),
                c("riassumi in massimo 3 righe").verb("riassumere", Action::Inspect).join(" e "),
                change("Cambia le API", "le API", "api", &[]),
                c("riassumi tutto in massimo 9 righe").verb("riassumere", Action::Inspect).join(" e "),
            ],
            &NoJudge,
            &Profile::default(),
        );
        assert_eq!(contrasts(&source, &analysis).len(), 1);
        assert!(analysis.findings[0].certain);
        // Tre frasi: due note sulla terza, con motivi diversi.
        let cap = |t: &str| c(t).verb("riassumere", Action::Inspect);
        let (_, analysis) = run(&[
            cap("Riassumi in massimo 3 righe"),
            cap("Rispondi in massimo 3 righe").must(),
            c("Scrivi un riepilogo di almeno 20 righe").verb("scrivere", Action::Emit).obj("un riepilogo", "riepilogo", &[], M, S),
        ]);
        let reasons: Vec<&str> = analysis.findings.iter().filter(|f| f.certain).map(|f| f.reason.as_str()).collect();
        assert_eq!(reasons.len(), 2);
        assert_ne!(reasons[0], reasons[1]);
        assert!(reasons[0].starts_with("Prima «massimo 3 righe», qui «almeno 20 righe»"), "{}", reasons[0]);
    }

    #[test]
    fn the_typo_that_carries_the_contrast_is_reported() {
        let (source, f) = assert_certain(&[no_deps().typo("Non", "Nn").typo("dipendenze", "dipendenz"), install_zod().typo("validazione", "validazine")]);
        assert_eq!(&source[f.other.unwrap()], "Nn aggiungere dipendenz");
        assert_eq!(&source[f.range], "Installa zod per la validazine");
        let words: Vec<(&str, &str)> = f.fixes.iter().map(|w| (w.from.as_str(), w.to.as_str())).collect();
        assert_eq!(words, [("Nn", "Non"), ("dipendenz", "dipendenze")]);
        assert_eq!(f.rewrite.unwrap().0, 23..23);
    }

    #[test]
    fn scoped_requests_name_the_scope_in_the_exception() {
        let deploy = |t: &str| c(t).verb("fare", Action::Deliver).obj("deploy", "deploy", &[], M, S);
        let (_, f) = assert_certain(&[deploy("Non fare il deploy").ban(), deploy("Fai il deploy in staging").env("staging")]);
        assert_eq!(f.rewrite.unwrap().1, ", tranne in staging");
        let log = |t: &str| c(t).verb("aggiungere", Action::Add).obj("log", "log", &[], M, P);
        let (_, f) = assert_certain(&[log("Non aggiungere log").ban(), log("Aggiungi i log in orders.rs").place("orders.rs")]);
        assert_eq!(f.rewrite.unwrap().1, ", tranne in orders.rs");
    }

    #[test]
    fn orphans_are_forgiven_when_there_is_material_or_in_a_tale() {
        assert_eq!(run(&[c("Questo è un progetto Rust").pron("Questo", M, S).state()]).1.findings, []);
        assert_eq!(run(&[c("Fai questo").verb("fare", Action::Other).pron("questo", M, S), no_deps()]).1.findings, []);
        let parts = [c("Correggilo").verb("correggere", Action::Mutate).enclitic("lo", M, S)];
        let (source, sentences, clauses) = doc(&parts);
        let run = |material| from_clauses(sentences.clone(), clauses.clone(), material, &NoJudge, &Profile::default());
        let found = run(false).findings;
        assert_eq!((found[0].kind, &source[found[0].range.clone()]), (FindingKind::Orphan, "lo"));
        assert_eq!(run(true).findings, []);
    }

    #[test]
    fn strays_only_in_a_clearly_technical_prompt() {
        use Action::*;
        let strays = |parts: &[B]| run(parts).1.findings.iter().filter(|f| f.kind == FindingKind::Stray).count();
        let query = c("Ottimizza la query degli ordini sotto i 50 ms").verb("ottimizzare", Other).obj("la query degli ordini", "query", &["ordine"], F, S);
        let tests = c("Aggiungi i test unitari").verb("aggiungere", Add).obj("i test unitari", "test", &["unitario"], M, P);
        let pasta = c("Aggiungi guanciale croccante e pecorino romano").verb("aggiungere", Add).obj("guanciale croccante", "guanciale", &["croccante"], M, S).obj("pecorino romano", "pecorino", &["romano"], M, S);
        assert_eq!(strays(&[query.clone(), tests.clone(), pasta.clone()]), 1);
        assert_eq!(strays(&[query.clone(), pasta.clone()]), 0);
        // Due frasi di cucina: il prompt parla di quello.
        let oven = c("Scalda il forno con la teglia").verb("scaldare", Other).obj("il forno", "forno", &[], M, S).near("la teglia", "teglia", &[], F, S);
        assert_eq!(strays(&[query.clone(), tests.clone(), pasta.clone(), oven]), 0);
        // Una frase di contesto con la stessa parola la spiega.
        let context = c("Il sito vende guanciale").state().near("guanciale", "guanciale", &[], M, S);
        assert_eq!(strays(&[context, query.clone(), tests.clone(), pasta]), 0);
        for normal in [
            c("Rispondi in italiano con tono amichevole").verb("rispondere", Emit).near("italiano", "italiano", &[], M, S).near("tono amichevole", "tono", &["amichevole"], M, S),
            c("Prenditi il tempo che serve per la riflessione").verb("prendere", Other).obj("il tempo", "tempo", &[], M, S).near("la riflessione", "riflessione", &[], F, S),
            c("Sposta il bottone verde in alto a destra").verb("spostare", Mutate).obj("il bottone verde", "bottone", &["verde"], M, S).near("destra", "destra", &[], F, S),
            c("Ragiona sulle alternative e sui rischi").verb("ragionare", Inspect).near("alternative", "alternativa", &[], F, P).near("rischi", "rischio", &[], M, P),
            c("Aggiungi lo sconto per i clienti premium").verb("aggiungere", Add).obj("lo sconto", "sconto", &[], M, S).near("i clienti premium", "cliente", &["premium"], M, P),
            c("Sposta la colonna `total` a sinistra della tabella").verb("spostare", Mutate).obj("la colonna `total`", "colonna", &["total"], F, S).near("tabella", "tabella", &[], F, S),
        ] {
            assert_eq!(strays(&[query.clone(), tests.clone(), normal.clone()]), 0, "{}", normal.clause.text);
        }
    }

    #[test]
    fn vague_verbs_without_aspect_nor_check() {
        let vague = |parts: &[B]| {
            let (source, analysis) = run(parts);
            analysis.findings.iter().filter(|f| f.kind == FindingKind::Vague).map(|f| source[f.range.clone()].to_string()).collect::<Vec<_>>()
        };
        let it = |t: &str, lemma: &str| c(t).verb(lemma, Action::Other);
        assert_eq!(vague(&[it("Migliora il codice", "migliorare").obj("il codice", "codice", &[], M, S)]), ["Migliora"]);
        assert_eq!(vague(&[it("Dai un'occhiata al parser", "dare")]), ["Dai un'occhiata"]);
        assert_eq!(vague(&[it("Improve the code", "improve").en()]), ["Improve"]);
        assert_eq!(vague(&[it("Clean up the module", "clean").en()]), ["Clean up"]);
        assert_eq!(vague(&[it("Make it better", "make").en()]), ["Make it better"]);
        for (text, lemma) in [
            ("Migliora la leggibilità del codice", "migliorare"),
            ("Migliora la gestione degli errori", "migliorare"),
            ("Ottimizza la query sotto i 50 ms", "ottimizzare"),
            ("Migliora il codice senza cambiare il comportamento", "migliorare"),
            ("Sistema il bug del login", "sistemare"),
            ("Improve the readability of the parser", "improve"),
            ("Optimize the loop without breaking the tests", "optimize"),
            // A chi ripara o pulisce basta una cosa concreta.
            ("Sistema il calcolo dell'IVA nel carrello", "sistemare"),
            ("Sistema il lint", "sistemare"),
            ("Fix the flaky test in `cart.spec.ts`", "fix"),
            ("Clean up the type hints", "clean up"),
            ("Pulisci la cartella `dist`", "pulire"),
            // Il modo e lo scopo.
            ("Migliora il form aggiungendo la conferma", "migliorare"),
            ("Ottimizza le immagini con sharp", "ottimizzare"),
            ("Ottimizza il parser per leggere file vuoti", "ottimizzare"),
            // Più veloce una parte precisa, o con una misura.
            ("Rendi la query degli ordini più veloce", "rendere"),
            ("Rendi l'app più veloce: sotto i 2 secondi", "rendere"),
            ("Rendi il bottone più grande", "rendere"),
        ] {
            assert_eq!(vague(&[it(text, lemma)]), Vec::<String>::new(), "{text}");
        }
        for (text, lemma, part) in [
            ("Sistema tutto", "sistemare", "Sistema"),
            ("Sistema il codice del progetto", "sistemare", "Sistema"),
            ("Pulisci l'app", "pulire", "Pulisci"),
            ("Ottimizza la query degli ordini", "ottimizzare", "Ottimizza"),
            ("Rendi l'app più veloce", "rendere", "più veloce"),
            ("Rendi la pagina più bella", "rendere", "più bella"),
            ("Migliora le prestazioni dell'app", "migliorare", "Migliora"),
        ] {
            assert_eq!(vague(&[it(text, lemma)]), [part], "{text}");
        }
        for (text, lemma, part) in [("Fix everything", "fix", "Fix"), ("Make the app faster", "make", "faster")] {
            assert_eq!(vague(&[it(text, lemma).en()]), [part], "{text}");
        }
        // «Lancia i test» è il passo dopo, non dice cosa migliorare.
        let tests = c("Lancia i test").verb("lanciare", Action::Run).obj("i test", "test", &[], M, P);
        assert_eq!(vague(&[it("Migliora il codice", "migliorare"), tests]), ["Migliora"]);
        // Il fatto di prima dice cosa non va.
        assert_eq!(vague(&[c("La pagina impiega 4 secondi").state(), it("Ottimizza la pagina", "ottimizzare")]), Vec::<String>::new());
        // Lo dice la frase dopo, o il contesto per chi ripara.
        assert_eq!(vague(&[it("Migliora la query", "migliorare"), it("Resta sotto i 50 ms", "restare")]), Vec::<String>::new());
        assert_eq!(vague(&[c("Il login va in crash").state(), it("Sistema il login", "sistemare")]), Vec::<String>::new());
        assert_eq!(vague(&[it("Non ottimizzare la query", "ottimizzare").ban()]), Vec::<String>::new());
    }

    #[test]
    fn the_quality_head_confirms_vague_verbs() {
        let parts = [c("Migliora il codice").verb("migliorare", Action::Other).obj("il codice", "codice", &[], M, S)];
        let run = |quality: Answer<Quality>| run_with(&parts, &Fixed(Answer::Missing, quality, RefCell::default()), &Profile::default()).1;
        assert_eq!(run(Answer::Ready(Quality::default())).findings.len(), 1);
        assert_eq!(run(Answer::Ready(Quality { specific_aspect: 0.9, ..Quality::default() })).findings.len(), 0);
        let waiting = run(Answer::Pending);
        assert!(waiting.pending && waiting.findings.is_empty());
    }

    #[test]
    fn the_lint_and_the_analysis_agree_on_vague_verbs() {
        use crate::entity::prompt::{lint, prose::findings::is_vague};
        let ctx = lint::Context::new();
        for (verb, lemma) in [("sistema", "sistemare"), ("migliora", "migliorare"), ("ottimizza", "ottimizzare"), ("fix", "fix"), ("improve", "improve"), ("optimize", "optimize"), ("optimise", "optimise")] {
            let notes = lint::lint(&format!("{verb} la pagina degli ordini"), &ctx);
            assert!(notes.iter().any(|n| n.rule == lint::RuleId::VerbiVaghi), "{verb}");
            assert!(is_vague(lemma), "{lemma}");
        }
    }

    // ---- Due testi ----

    #[test]
    fn rules_of_another_file_against_the_prompt() {
        let (rules, rule_sentences, rule_clauses) = doc(&[
            no_deps(),
            c("Rispondi in italiano").verb("rispondere", Action::Emit).near("italiano", "italiano", &[], M, S),
            c("Riassumi in massimo 3 righe").verb("riassumere", Action::Inspect),
        ]);
        let (prompt, sentences, clauses) = doc(&[install_zod(), c("Riassumi in almeno 20 righe").verb("riassumere", Action::Inspect), no_deps()]);
        let (found, pending) = between((&rule_sentences, rule_clauses), (&sentences, clauses), &NoJudge, &Profile::default());
        assert!(!pending);
        let pairs: Vec<(&str, &str)> = found.iter().map(|f| (&rules[f.other.clone().unwrap()], &prompt[f.range.clone()])).collect();
        // La ripetizione della regola non è una nota.
        assert_eq!(
            pairs,
            [("Non aggiungere dipendenze", "Installa zod per la validazione"), ("Riassumi in massimo 3 righe", "Riassumi in almeno 20 righe")]
        );
        // Il file delle regole non si riscrive da qui.
        assert!(found.iter().all(|f| f.rewrite.is_none()));
        assert!(found[1].reason.starts_with("La regola chiede"), "{}", found[1].reason);
    }

    // ---- Tempi ----

    #[test]
    fn sixty_clauses_take_a_few_milliseconds() {
        let parts: Vec<B> = (0..20).flat_map(|_| [no_deps(), install_zod(), touch("Non toccare la firma pubblica", "la firma pubblica", "firma", &["pubblico"])]).collect();
        let (_, sentences, clauses) = doc(&parts);
        let start = std::time::Instant::now();
        let analysis = from_clauses(sentences, clauses, false, &Fixed::contrast(0.1, 0.1), &Profile::default());
        let took = start.elapsed();
        println!("60 proposizioni: {took:?}, {} risultati", analysis.findings.len());
        // In release sono pochi millisecondi; il margine è per il debug con la macchina carica.
        assert!(took.as_millis() < 1500, "{took:?}");
    }
}
