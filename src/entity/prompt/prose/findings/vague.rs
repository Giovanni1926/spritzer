//! Verbi vaghi: richieste che non dicono cosa cambiare, né come si vede che è riuscito.
//!
//! Che cosa manca dipende dal verbo. A chi ripara o pulisce («sistema il lint», «clean up the type
//! hints») basta una cosa concreta; chi migliora («ottimizza la query») deve dire anche un aspetto,
//! una soglia o il modo; «rendi l'app più veloce» non dice né quanto né dove.

use std::ops::Range;

use super::super::cards::{Card, Word, find_phrase, words};
use super::super::props::Prop;
use super::super::{Action, Answer, Clause, ClauseKind, Finding, FindingKind, Judge, clause, lexicon};
use super::Text;
use crate::entity::i18n::{Lang, fill};

/// Verbo preciso al posto di quello vago scritto in `said`, con le stesse maiuscole; `None` se non
/// ce n'è uno sicuro.
pub fn replacement(said: &str) -> Option<String> {
    let lower = said.to_lowercase().replace(['’', '‘'], "'");
    let key = lower.split_whitespace().collect::<Vec<_>>().join(" ");
    precise_verb(&key).map(|verb| match_case(said, verb))
}

fn precise_verb(key: &str) -> Option<&'static str> {
    Some(match key {
        "sistema" => "correggi",
        "sistemare" => "correggere",
        "sistemi" => "correggi",
        "sistemiamo" => "correggiamo",
        "migliora" => "rifinisci",
        "migliorare" => "rifinire",
        "migliori" => "rifinisci",
        "miglioriamo" => "rifiniamo",
        "ottimizza" => "rendi più efficiente",
        "ottimizzare" => "rendere più efficiente",
        "ottimizzi" => "rendi più efficiente",
        "dai un'occhiata" => "esamina",
        "date un'occhiata" => "esaminate",
        "fix" => "correct",
        "improve" => "refine",
        "optimize" | "optimise" => "tune",
        "look at" => "examine",
        "sort out" => "resolve",
        _ => return None,
    })
}

fn match_case(original: &str, replacement: &str) -> String {
    let letters: Vec<char> = original.chars().filter(|c| c.is_alphabetic()).collect();
    if !letters.is_empty() && letters.iter().all(|c| c.is_uppercase()) {
        replacement.chars().flat_map(char::to_uppercase).collect()
    } else if original.chars().next().is_some_and(char::is_uppercase) {
        capitalize_first(replacement)
    } else {
        replacement.to_string()
    }
}

fn capitalize_first(s: &str) -> String {
    let mut chars = s.chars();
    match chars.next() {
        Some(c) => c.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

/// Verbi che da soli non dicono cosa fare.
fn is_vague(verb: &str) -> bool {
    kind_of(verb).is_some()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// `sistema`, `fix`: basta sapere cosa.
    Repair,
    /// `pulisci`, `clean up`: come sopra.
    Clean,
    /// `migliora`, `optimize`: serve un aspetto, una soglia o il modo.
    Improve,
    /// `dai un'occhiata`: serve quello che si vuole sapere.
    Look,
    /// `rendilo più bello`: nessun aspetto, qualunque sia l'oggetto.
    Nicer,
    /// `rendi l'app più veloce`: quanto, o quale parte.
    Faster,
}

fn kind_of(verb: &str) -> Option<Kind> {
    Some(match verb {
        "sistemare" | "aggiustare" | "fix" | "fixare" => Kind::Repair,
        "pulire" | "ripulire" | "clean" | "clean up" | "tidy" | "tidy up" => Kind::Clean,
        "migliorare" | "ottimizzare" | "perfezionare" | "rifinire" | "improve" | "optimize" | "optimise"
        | "enhance" | "polish" | "refine" => Kind::Improve,
        _ => return None,
    })
}

const PHRASES: &[(Kind, &[&str])] = &[
    (Kind::Look, &["dai un occhiata", "date un occhiata", "dare un occhiata", "look at"]),
    (Kind::Repair, &["metti a posto", "mettere a posto", "dai una sistemata", "dare una sistemata", "sort out"]),
    (Kind::Clean, &["dai una pulita", "dai una ripulita", "fai pulizia", "fare pulizia", "clean up", "tidy up"]),
    (Kind::Faster, &["speed up"]),
    (
        Kind::Nicer,
        &[
            "rendilo migliore", "rendila migliore", "rendi migliore", "rendi più bello", "rendilo più bello",
            "rendila più bella", "make it better", "make it nicer", "make it nice", "make this better",
            "make it look better", "make it look nicer",
        ],
    ),
];

/// Verbi che danno una qualità a una cosa.
const MAKES: &[&str] = &["rendere", "make"];

/// Paragoni che non dicono in cosa.
const NICER: &[&str] = &[
    "migliore", "migliori", "bello", "bella", "belli", "belle", "carino", "carina", "gradevole", "better", "nicer",
    "prettier", "cooler",
];

const FASTER: &[&str] = &[
    "veloce", "veloci", "rapido", "rapida", "performante", "performanti", "scattante", "fluido", "fluida",
    "reattivo", "reattiva", "faster", "quicker", "snappier", "performant", "smoother", "snappy",
];

/// Nomi della velocità: «migliora le prestazioni dell'app».
const SPEED: &[&str] = &["performance", "prestazione", "prestazioni", "velocità", "speed", "efficienza", "efficiency"];

const SPEED_UP: &[&str] = &["accelerare"];

/// Cose che comprendono tutto: come oggetto non dicono quale parte.
const BROAD: &[&str] = &[
    "tutto", "tutta", "tutti", "tutte", "resto", "codice", "sorgente", "progetto", "repo", "app", "applicazione",
    "applicativo", "software", "sito", "programma", "sistema", "cosa", "cose", "roba", "backend", "frontend",
    "server", "client", "interfaccia", "grafica", "lavoro", "everything", "all", "rest", "code", "codebase",
    "source", "project", "repository", "application", "site", "website", "program", "system", "thing", "things",
    "stuff", "back-end", "front-end", "ui", "ux", "interface", "work", "mess", "casino",
];

/// Parole che da sole non dicono di quale: valgono se il prompt ne ha già parlato.
const BARE: &[&str] = &[
    "file", "files", "modulo", "module", "funzione", "function", "metodo", "method", "classe", "class",
    "componente", "component", "pagina", "page", "script", "schermata", "screen", "bug", "bugs", "problema",
    "problemi", "problem", "problems", "issue", "issues", "errore", "errori", "error", "errors", "difetto",
    "difetti",
];

/// Parole che non aggiungono niente all'oggetto.
const EMPTY: &[&str] = &[
    "po", "bene", "meglio", "subito", "ora", "adesso", "oggi", "ancora", "anche", "per", "favore", "piacere",
    "cortesia", "grazie", "intero", "intera", "generale", "bit", "little", "please", "now", "today", "properly",
    "well", "whole", "entire", "overall", "general", "quickly", "così", "solo", "veramente", "davvero", "really",
    "just", "quanto", "possibile", "possible", "much", "più", "more", "dove", "serve", "necessario", "where",
    "needed", "necessary", "potresti", "potreste", "puoi", "potete", "riesci", "devi", "dovresti", "dovete", "dovreste",
    "vorrei", "voglio", "bisogna", "occorre", "can", "could", "would", "should", "must", "want", "need", "like",
];

/// Aspetti da migliorare, in italiano e in inglese.
const ASPECTS: &[&str] = &[
    "leggibilità", "leggibile", "leggibili", "manutenibilità", "manutenibile", "performance", "prestazione",
    "prestazioni", "velocità", "veloce", "veloci", "rapido", "rapida", "latenza", "memoria", "ram", "cpu",
    "efficienza", "efficiente", "efficienti", "sicurezza", "sicuro", "sicura", "vulnerabilità", "validazione",
    "robustezza", "robusto", "robusta", "stabilità", "stabile", "affidabilità", "affidabile", "struttura",
    "architettura", "modularità", "modulare", "modulari", "complessità", "duplicazione", "duplicazioni",
    "duplicato", "duplicati", "ridondanza", "pulizia", "pulito", "pulita", "chiarezza", "chiaro", "chiara",
    "chiari", "chiare", "concisione", "conciso", "concisa", "stile", "tono", "grammatica", "formattazione",
    "accessibilità", "accessibile", "scalabilità", "tipizzazione", "gestione", "errore", "errori", "eccezione",
    "eccezioni", "bug", "copertura", "caching", "cache", "indice", "indici", "log", "logging", "costo", "costi",
    "token", "bundle", "dimensione", "dimensioni", "tempo", "tempi", "esecuzione", "throughput", "allocazione",
    "allocazioni", "refactoring", "refactor", "contrasto", "allineamento", "spaziatura", "naming", "crash",
    "warning", "readability", "readable", "maintainability", "maintainable", "speed", "fast", "faster", "latency",
    "memory", "efficiency", "efficient", "security", "secure", "vulnerability", "vulnerabilities", "validation",
    "robustness", "robust", "stability", "stable", "reliability", "reliable", "structure", "architecture",
    "modularity", "modular", "complexity", "duplication", "duplicate", "duplicates", "redundancy", "clarity",
    "clear", "clearer", "concise", "style", "tone", "grammar", "formatting", "accessibility", "accessible",
    "scalability", "typing", "handling", "error", "errors", "exception", "exceptions", "coverage", "index",
    "indexes", "cost", "costs", "size", "time", "allocation", "allocations", "contrast", "alignment", "spacing",
    "regression", "leak", "leaks", "import", "imports", "immagine", "immagini", "image", "images", "asset",
    "assets", "nomi", "names", "lento", "lenta", "lenti", "lente", "lentissimo", "lentissima", "lentissimi",
    "lentissime", "slow", "slower", "slowly",
];

/// Segni di una condizione che si può verificare: soglie, invarianti, prove.
const CHECKS: &[&str] = &[
    "senza cambiare", "senza modificare", "senza alterare", "senza rompere", "senza introdurre", "senza perdere",
    "senza regressioni", "senza breaking", "no breaking", "senza errori", "senza warning", "senza dipendenze", "mantenendo", "garantendo",
    "assicurando", "preservando", "rispettando", "comportamento invariato", "comportamento esterno",
    "retrocompatibile", "retrocompatibili", "nessuna regressione", "zero regressioni", "test unitari",
    "test di integrazione", "test e2e", "test verdi", "i test", "linter", "eslint", "clippy", "type check",
    "typecheck", "type-check", "schema json", "wcag", "criteri di accettazione", "criterio di accettazione",
    "verificabile", "verificabili", "n + 1", "p95", "p99", "dimezzando", "dimezza", "without changing",
    "without modifying", "without altering", "without breaking", "without introducing", "without losing",
    "without regressions", "without errors", "keeping", "ensuring", "preserving", "respecting", "same behavior",
    "same behaviour", "backward compatible", "backwards compatible", "no regressions", "zero regressions",
    "unit tests", "integration tests", "the tests", "tests pass", "acceptance criteria", "verifiable",
    "json schema", "halving",
];

/// I test come oggetto del lavoro.
const TESTS: &[&str] = &["test", "tests"];

/// Uno scopo: «così che regga 1000 utenti», «so that it fits on mobile».
const PURPOSES: &[&str] = &[
    "in modo che", "in modo da", "così che", "affinché", "fino a", "finché", "invece di", "al posto di", "so that",
    "so it", "so we", "such that", "in order to", "until", "instead of", "rather than",
];

/// Frase vaga della proposizione, se c'è (intervallo in [`super::Sentence::text`]).
pub(super) fn phrase(clause: &Clause) -> Option<Range<usize>> {
    let tokens = words(&clause.text);
    let (_, range) = found_phrase(&tokens)?;
    Some(clause.range.start + range.start..clause.range.start + range.end)
}

fn found_phrase(tokens: &[Word]) -> Option<(Kind, Range<usize>)> {
    PHRASES.iter().find_map(|(kind, phrases)| {
        let (start, len) = find_phrase(tokens, phrases)?;
        Some((*kind, tokens[start].range.start..tokens[start + len - 1].range.end))
    })
}

/// Intervallo della frase riportato in `clause.text`.
fn local(clause: &Clause, range: &Range<usize>) -> Range<usize> {
    range.start.saturating_sub(clause.range.start)..range.end.saturating_sub(clause.range.start)
}

/// La parte vaga di una richiesta, con l'intervallo in `clause.text`.
fn vague_part(prop: &Prop, card: &Card, tokens: &[Word]) -> Option<(Kind, Range<usize>)> {
    let clause = &prop.clause;
    if let Some(found) = found_phrase(tokens) {
        return Some(found);
    }
    let verb = card.verb.as_deref()?;
    let at = clause.verb.as_ref().map(|v| local(clause, &v.range))?;
    if MAKES.contains(&verb) {
        let i = tokens.iter().position(|w| NICER.contains(&w.text.as_str()) || FASTER.contains(&w.text.as_str()))?;
        let compared = i > 0 && matches!(tokens[i - 1].text.as_str(), "più" | "more");
        let own = tokens[i].text.ends_with("er") || matches!(tokens[i].text.as_str(), "migliore" | "migliori");
        let kind = if NICER.contains(&tokens[i].text.as_str()) { Kind::Nicer } else { Kind::Faster };
        let start = if compared { tokens[i - 1].range.start } else { tokens[i].range.start };
        return (compared || own).then(|| (kind, start..tokens[i].range.end));
    }
    if SPEED_UP.contains(&verb) {
        return Some((Kind::Faster, at));
    }
    kind_of(verb).map(|kind| (kind, at))
}

/// Richieste vaghe. La nota sparisce se chi giudica dice che la frase è precisa
/// ([`Judge::is_precise`]); il secondo valore dice se la sua risposta manca ancora.
pub fn vagues(text: &Text, material: bool, judge: &dyn Judge) -> (Vec<Finding>, bool) {
    let (mut out, mut pending) = (Vec::new(), false);
    for (at, (prop, card)) in text.props.iter().zip(text.cards).enumerate() {
        let clause = &prop.clause;
        if prop.pending || !card.request || card.ban || clause.negated {
            continue;
        }
        let tokens = words(&clause.text);
        let Some((mut kind, part)) = vague_part(prop, card, &tokens) else { continue };
        let Some(sentence) = text.sentences.get(clause.sentence) else { continue };
        let verb = clause.verb.as_ref().map(|v| local(clause, &v.range));
        let inside = |w: &Word, r: &Range<usize>| r.start < w.range.end && w.range.start < r.end;
        let rest: Vec<Word> = tokens
            .iter()
            .filter(|w| !inside(w, &part) && !verb.as_ref().is_some_and(|v| inside(w, v)))
            .cloned()
            .collect();
        let request = Request { text, at, prop, card, rest: &rest };
        // «Migliora le prestazioni dell'app» è «rendi l'app più veloce».
        if kind == Kind::Improve && rest.iter().any(|w| SPEED.contains(&w.text.as_str())) && !request.is_concrete(SPEED)
        {
            kind = Kind::Faster;
        }
        if request.is_clear(kind, material) {
            continue;
        }
        match judge.is_precise(&prop.resolved) {
            Answer::Ready(true) => continue,
            Answer::Pending => pending = true,
            Answer::Ready(false) | Answer::Missing => {}
        }
        let range = clause.range.start + part.start..clause.range.start + part.end;
        let shown = sentence.text.get(range.clone()).unwrap_or(&clause.text).to_lowercase();
        let target = card.direct().next().filter(|t| !t.text.is_empty());
        let reason = match (kind, target) {
            (Kind::Repair | Kind::Clean, _) => fill("«{}» non dice cosa: scrivi quale parte e cosa non va.", &[&shown]),
            (Kind::Look, _) => fill("«{}» non dice cosa cercare: scrivi cosa vuoi sapere o cosa va cambiato.", &[&shown]),
            (Kind::Faster, _) => {
                fill("«{}» non dice quanto né dove: scrivi una misura («sotto i 200 ms») o quale parte è lenta.", &[&shown])
            }
            (Kind::Improve, Some(target)) => fill(
                "«{}» {}: manca quale aspetto (velocità, leggibilità, sicurezza…) e come si vede che è riuscito.",
                &[&shown, &target.text],
            ),
            _ => fill("«{}» non dice cosa cambiare: manca quale aspetto e come si vede che è riuscito.", &[&shown]),
        };
        out.push(Finding {
            kind: FindingKind::Vague,
            range: sentence.source_range(range.clone()),
            other: None,
            certain: false,
            reason,
            rewrite: None,
            fixes: text.fixes(at, std::slice::from_ref(&range), false),
        });
    }
    (out, pending)
}

/// Parola che da sola non dice niente: articoli, preposizioni, anche elise (`l`, `dell`).
fn is_grammar(word: &str, lang: Lang) -> bool {
    clause::grammar_class(word, lang).is_some() || clause::grammar_class(&format!("{word}'"), lang).is_some()
}

/// Una richiesta vaga con quello che ha intorno.
struct Request<'a> {
    text: &'a Text<'a>,
    at: usize,
    prop: &'a Prop,
    card: &'a Card,
    /// Le parole della proposizione, senza quelle vaghe.
    rest: &'a [Word],
}

impl Request<'_> {
    fn is_clear(&self, kind: Kind, material: bool) -> bool {
        match kind {
            // Con un pronome manca al più il nome, e lo dice la nota sui riferimenti.
            Kind::Repair | Kind::Clean => {
                self.is_concrete(&[])
                    || !self.prop.clause.pronouns.is_empty()
                    || self.is_checked(self.rest, self.card)
                    || self.follows_a_tale(material)
            }
            Kind::Look => {
                self.has_company()
                    || self.after_a_statement()
                    || self.is_precise(self.rest, self.card)
                    || self.near_is_precise()
            }
            Kind::Improve => {
                self.has_orphan()
                    || self.is_precise(self.rest, self.card)
                    || self.near_is_precise()
                    || self.says_how()
                    || self.after_a_symptom()
            }
            Kind::Nicer => self.is_checked(self.rest, self.card) || self.near_is_precise() || self.says_how(),
            Kind::Faster => {
                self.is_concrete(SPEED)
                    || self.is_checked(self.rest, self.card)
                    || self.near_is_checked()
                    || self.says_how()
                    || self.after_a_symptom()
            }
        }
    }

    fn lang(&self) -> Lang {
        self.prop.lang
    }

    /// Nomina qualcosa di preciso: una parola che non è grammatica né un contenitore di tutto.
    fn is_concrete(&self, skip: &[&str]) -> bool {
        let known = |w: &str| self.at > 0 || !BARE.contains(&w);
        let own = self.rest.iter().any(|w| {
            let w = w.text.as_str();
            !EMPTY.contains(&w)
                && !BROAD.contains(&w)
                && !skip.contains(&w)
                && known(w)
                && !is_grammar(w, self.lang())
                && w.chars().any(char::is_alphanumeric)
        });
        let named =
            |t: &str| words(t).iter().any(|w| !BROAD.contains(&w.text.as_str()) && !is_grammar(&w.text, self.lang()));
        own || self.prop.links.iter().any(|l| named(&l.antecedent))
    }

    /// Il difetto sta nel contesto, nel materiale incollato o in quello che si è appena cercato:
    /// «lancia clippy e sistema tutto».
    fn follows_a_tale(&self, material: bool) -> bool {
        material
            || self.text.props.iter().any(|p| p.clause.kind == ClauseKind::Statement)
            || self.at.checked_sub(1).is_some_and(|i| {
                let (prop, card) = (&self.text.props[i], &self.text.cards[i]);
                prop.clause.sentence == self.prop.clause.sentence
                    || matches!(card.action, Action::Run | Action::Inspect)
            })
    }

    fn after_a_statement(&self) -> bool {
        self.text.props[..self.at].iter().any(|p| p.clause.kind == ClauseKind::Statement)
    }

    /// Il fatto raccontato subito prima, o quello a cui si lega, dice cosa non va: «la pagina impiega
    /// 4 secondi. Ottimizzala».
    fn after_a_symptom(&self) -> bool {
        let linked = self.prop.links.iter().map(|l| l.to);
        self.at.checked_sub(1).into_iter().chain(linked).any(|i| {
            let (prop, card) = (&self.text.props[i], &self.text.cards[i]);
            let tokens = words(&prop.clause.text);
            let measured = tokens.iter().any(|w| w.text.starts_with(|c: char| c.is_ascii_digit()));
            prop.clause.kind == ClauseKind::Statement
                && (prop.clause.negated || measured || self.is_precise(&tokens, card))
        })
    }

    /// Un'altra richiesta, o una domanda, dice cosa si vuole: «guarda i log e dimmi cosa non va».
    fn has_company(&self) -> bool {
        let clear = |i: usize| {
            let (prop, card) = (&self.text.props[i], &self.text.cards[i]);
            let asks = card.request || prop.clause.kind == ClauseKind::Question;
            asks && !card.ban
                && vague_part(prop, card, &words(&prop.clause.text)).is_none_or(|(kind, _)| kind == Kind::Repair)
        };
        let total = self.text.props.len();
        (0..total).any(|i| {
            i != self.at
                && (self.text.props[i].clause.sentence == self.prop.clause.sentence || i == self.at + 1)
                && clear(i)
        })
    }

    fn has_orphan(&self) -> bool {
        !self.prop.orphans.is_empty()
    }

    /// Le proposizioni che possono spiegare questa: nella stessa frase, la richiesta dopo, o legate da
    /// un pronome.
    fn near(&self) -> impl Iterator<Item = usize> + '_ {
        (0..self.text.props.len()).filter(|&i| {
            let (prop, card) = (&self.text.props[i], &self.text.cards[i]);
            let same_sentence = prop.clause.sentence == self.prop.clause.sentence;
            let follows = i == self.at + 1 && card.request && !is_vague(card.verb.as_deref().unwrap_or(""));
            // «Migliora il codice. Lancia i test»: il passo dopo non dice cosa migliorare.
            let next_step = card.request && matches!(card.action, Action::Run | Action::Deliver) && card.facts.is_empty();
            i != self.at && !next_step && (same_sentence || follows || prop.links.iter().any(|l| l.to == self.at))
        })
    }

    fn near_is_precise(&self) -> bool {
        self.near().any(|i| self.is_precise(&self.proof_words(i), &self.text.cards[i]))
    }

    fn near_is_checked(&self) -> bool {
        self.near().any(|i| self.is_checked(&self.proof_words(i), &self.text.cards[i]))
    }

    /// Le parole di una proposizione vicina che possono fare da prova. «Aggiungi i test al parser»
    /// è un altro lavoro: lì i test sono quello da fare, non il modo di vedere che è riuscito.
    fn proof_words(&self, i: usize) -> Vec<Word> {
        let (prop, card) = (&self.text.props[i], &self.text.cards[i]);
        let mut tokens = words(&prop.clause.text);
        if card.request && card.action == Action::Add && card.direct().any(|t| TESTS.contains(&t.key.as_str())) {
            tokens.retain(|w| !TESTS.contains(&w.text.as_str()));
        }
        tokens
    }

    /// Dice un aspetto, una soglia, un invariante o una prova.
    fn is_precise(&self, tokens: &[Word], card: &Card) -> bool {
        self.is_checked(tokens, card) || tokens.iter().any(|w| ASPECTS.contains(&w.text.as_str()))
    }

    /// Dice una soglia, un invariante o una prova.
    fn is_checked(&self, tokens: &[Word], card: &Card) -> bool {
        !card.facts.is_empty() || find_phrase(tokens, CHECKS).is_some()
    }

    /// Dice il modo o lo scopo: «con sharp», «aggiungendo un indice», «per gestire i file vuoti»,
    /// «: sposta il titolo in alto».
    fn says_how(&self) -> bool {
        let lang = self.lang();
        let next = |i: usize| self.rest.get(i + 1).map_or("", |w| w.text.as_str());
        let content = |w: &str| !w.is_empty() && !EMPTY.contains(&w) && !is_grammar(w, lang);
        let verb = |w: &str| match lang {
            Lang::It => lexicon::italian_verbs(w).iter().any(|v| v.forms.has(lexicon::Forms::INFINITIVE)),
            Lang::En => lexicon::english_verb(w).is_some_and(|v| v.lemma == w),
        };
        let way = self.rest.iter().enumerate().any(|(i, w)| match w.text.as_str() {
            "con" | "usando" | "with" | "using" | "via" | "tramite" | "by" => {
                content(next(i)) || i + 2 < self.rest.len()
            }
            "per" | "to" => verb(next(i)) && !is_vague(next(i)),
            w => lang == Lang::It && w.len() > 5 && (w.ends_with("ando") || w.ends_with("endo")) && !italian_noun(w),
        });
        way || find_phrase(self.rest, PURPOSES).is_some() || self.opens_a_list()
    }

    /// I due punti aprono quello che c'è da fare, nella frase o nell'elenco che segue.
    fn opens_a_list(&self) -> bool {
        let Some(sentence) = self.text.sentences.get(self.prop.clause.sentence) else { return false };
        let Some((_, after)) = sentence.text.get(self.prop.clause.range.start..).and_then(|t| t.split_once(':')) else {
            return false;
        };
        let more = self.at + 1 < self.text.props.len();
        more && (after.trim().is_empty() || after.starts_with(char::is_whitespace))
    }
}

fn italian_noun(word: &str) -> bool {
    lexicon::noun_agreement(word) != Default::default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vague_verbs_have_a_precise_one_with_the_same_case() {
        for (said, precise) in [
            ("sistema", "correggi"),
            ("Migliora", "Rifinisci"),
            ("OTTIMIZZA", "RENDI PIÙ EFFICIENTE"),
            ("Dai  un’occhiata", "Esamina"),
            ("optimise", "tune"),
            ("Look at", "Examine"),
        ] {
            assert_eq!(replacement(said).as_deref(), Some(precise), "{said}");
        }
        for said in ["", "pulisci", "rinomina"] {
            assert_eq!(replacement(said), None, "{said}");
        }
    }
}
