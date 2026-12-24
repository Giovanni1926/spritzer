//! Dai verdetti ai risultati da mostrare.
//!
//! Gli intervalli sono nel testo di partenza: la frase intera, o la sola proposizione quando la
//! frase ne contiene più di una. Il motivo cita l'altra frase e non usa mai i termini dell'analisi.

use std::ops::Range;

use super::cards::{canon, find_phrase, words, Card, Claim, Fact, Mode, Policy, Word};
use super::pairs::{Clash, Exception, Kind, Opposed, Verdict};
use super::props::Prop;
use super::{Action, Answer, ClauseKind, Finding, FindingKind, Judge, Sentence, WordFix};
use crate::entity::i18n::{fill, Lang};

/// Un testo analizzato: frasi, proposizioni e schede.
#[derive(Clone, Copy)]
pub struct Text<'a> {
    pub sentences: &'a [Sentence],
    pub props: &'a [Prop],
    pub cards: &'a [Card],
}

impl Text<'_> {
    /// Intervallo da segnare: la proposizione se la frase ne ha altre, altrimenti la frase.
    pub fn mark(&self, prop: usize) -> Range<usize> {
        let clause = &self.props[prop].clause;
        let Some(sentence) = self.sentences.get(clause.sentence) else { return 0..0 };
        let alone = self.props.iter().filter(|p| p.clause.sentence == clause.sentence).count() == 1;
        if alone { sentence.range.clone() } else { sentence.source_range(trimmed(sentence, &clause.range)) }
    }

    /// Correzioni di refusi su cui si regge il risultato: sulle parole indicate o, con `head`,
    /// fra l'inizio della proposizione e il verbo, dove stanno negazioni e permessi.
    fn fixes(&self, prop: usize, spans: &[Range<usize>], head: bool) -> Vec<WordFix> {
        let clause = &self.props[prop].clause;
        let Some(sentence) = self.sentences.get(clause.sentence) else { return Vec::new() };
        let mut parts: Vec<Range<usize>> = spans.iter().filter(|r| !r.is_empty()).map(|r| sentence.source_range(r.clone())).collect();
        if head {
            let end = clause.verb.as_ref().map_or(clause.range.end, |v| v.range.end);
            parts.push(sentence.source_range(clause.range.start..end));
        }
        sentence.fixes.iter().filter(|f| parts.iter().any(|p| f.range.start < p.end && p.start < f.range.end)).cloned().collect()
    }

    /// Tutte le correzioni della proposizione: il modello la legge intera.
    fn all_fixes(&self, prop: usize) -> Vec<WordFix> {
        self.fixes(prop, std::slice::from_ref(&self.props[prop].clause.range), false)
    }
}

/// Toglie spazi e punteggiatura dai bordi di una proposizione.
fn trimmed(sentence: &Sentence, range: &Range<usize>) -> Range<usize> {
    let Some(text) = sentence.text.get(range.clone()) else { return range.clone() };
    let edge = |c: char| c.is_whitespace() || matches!(c, ',' | ';' | ':' | '.');
    let start = range.start + (text.len() - text.trim_start_matches(edge).len());
    let end = range.end - (text.len() - text.trim_end_matches(edge).len());
    if start < end { start..end } else { range.clone() }
}

/// Lunghezza delle citazioni nel motivo.
const QUOTE_CHARS: usize = 70;

fn quote(text: &str) -> String {
    let clean = text.trim().trim_end_matches(['.', ',', ';', ':']);
    if clean.chars().count() <= QUOTE_CHARS {
        return clean.to_string();
    }
    let cut: String = clean.chars().take(QUOTE_CHARS).collect();
    let cut = cut.rsplit_once(' ').map_or(cut.as_str(), |(head, _)| head);
    format!("{}…", cut.trim_end_matches([',', ';', ':', '.']))
}

/// Contrasti e ripetizioni. `first` ha la prima frase di ogni coppia, `second` quella segnata; in
/// un testo solo sono lo stesso. `same_text`: il motivo può dire «prima» e «qui».
pub fn from_verdicts(verdicts: &[Verdict], first: &Text, second: &Text, same_text: bool) -> Vec<Finding> {
    // Per ogni coppia di frasi solo il risultato più forte; una frase scritta tre volte ripete la
    // prima, non anche la seconda.
    let mut best: Vec<((usize, usize), &Verdict)> = Vec::new();
    let mut repeated: Vec<usize> = Vec::new();
    for verdict in verdicts {
        let key = (first.props[verdict.a].clause.sentence, second.props[verdict.b].clause.sentence);
        if verdict.kind == Kind::Repetition {
            if repeated.contains(&verdict.b) {
                continue;
            }
            repeated.push(verdict.b);
        }
        match best.iter_mut().find(|(k, _)| *k == key) {
            Some((_, kept)) if rank(verdict) > rank(kept) => *kept = verdict,
            Some(_) => {}
            None => best.push((key, verdict)),
        }
    }
    let mut out: Vec<Finding> = best.iter().map(|(_, v)| finding(v, first, second, same_text)).collect();
    // Due note sulla stessa frase con lo stesso motivo: si distinguono citando l'altra frase.
    for i in 0..out.len() {
        let twin = out.iter().enumerate().any(|(j, f)| j != i && f.range == out[i].range && f.reason == out[i].reason);
        if twin {
            let other = best[i].1.a;
            let cited = fill("{} (l'altra frase è «{}»)", &[&out[i].reason, &quote(&first.props[other].clause.text)]);
            out[i].reason = cited;
        }
    }
    out
}

fn rank(v: &Verdict) -> u8 {
    let kind = match &v.kind {
        Kind::Contrast(Clash::Values { .. }) => 5,
        Kind::Contrast(Clash::Mode) => 4,
        Kind::Contrast(Clash::Opposed(_)) => 3,
        Kind::Contrast(Clash::Caps { .. }) => 2,
        Kind::Seen => 1,
        Kind::Repetition => 0,
    };
    kind + if v.certain { 10 } else { 0 }
}

fn finding(v: &Verdict, first: &Text, second: &Text, same_text: bool) -> Finding {
    let other = quote(&first.props[v.a].clause.text);
    let (mut fixes_a, mut fixes_b) = (Vec::new(), Vec::new());
    let mut rewrite = None;
    let reason = match &v.kind {
        Kind::Contrast(Clash::Values { a, b }) => {
            fixes_a = first.fixes(v.a, std::slice::from_ref(&a.range), true);
            fixes_b = second.fixes(v.b, std::slice::from_ref(&b.range), true);
            values_reason(a, b, &other, same_text)
        }
        Kind::Contrast(Clash::Caps { a, b }) => {
            fixes_a = first.fixes(v.a, std::slice::from_ref(&a.range), true);
            fixes_b = second.fixes(v.b, std::slice::from_ref(&b.range), true);
            fill("Due limiti diversi per la stessa cosa: «{}» e «{}». Quale vale?", &[&a.shown, &b.shown])
        }
        Kind::Contrast(Clash::Mode) => {
            fixes_a = first.fixes(v.a, &[], true);
            fixes_b = second.fixes(v.b, &[], true);
            if first.cards[v.a].mode == Mode::ReadOnly {
                fill("«{}» chiede di non toccare il codice, qui invece va cambiato.", &[&other])
            } else {
                fill("«{}» chiede di cambiare il codice, qui invece non va toccato.", &[&other])
            }
        }
        Kind::Contrast(Clash::Opposed(o)) => {
            fixes_a = first.fixes(v.a, &o.spans.0, true);
            fixes_b = second.fixes(v.b, &o.spans.1, true);
            // L'eccezione va scritta nel divieto; quello di un altro testo non si tocca.
            if o.ban_first && same_text {
                rewrite = exception(first, v.a, o);
            } else if !o.ban_first {
                rewrite = exception(second, v.b, o);
            }
            opposed_reason(o, &other, rewrite.is_some())
        }
        Kind::Seen => {
            fixes_a = first.all_fixes(v.a);
            fixes_b = second.all_fixes(v.b);
            fill("Sembra in contrasto con «{}»: se valgono tutte e due, scrivi quando vale l'una e quando l'altra.", &[&other])
        }
        Kind::Repetition => fill("Dice la stessa cosa di «{}»: basta scriverla una volta.", &[&other]),
    };
    if !same_text {
        fixes_a.clear();
    }
    fixes_a.extend(fixes_b);
    fixes_a.dedup();
    Finding {
        kind: if v.kind == Kind::Repetition { FindingKind::Repetition } else { FindingKind::Contrast },
        range: second.mark(v.b),
        other: Some(first.mark(v.a)),
        certain: v.certain,
        reason,
        rewrite,
        fixes: fixes_a,
    }
}

fn values_reason(a: &Fact, b: &Fact, other: &str, same_text: bool) -> String {
    if let Some(reason) = yes_no_reason(a, b, other) {
        return reason;
    }
    // Le parole del testo («solo su invio», «mentre scrive») non stanno in piedi dentro «chiedi …».
    let quoted = |f: &Fact| matches!(f.policy, Policy::State | Policy::Listed) || f.policy == Policy::Work && !f.axis.contains(':');
    if quoted(a) || quoted(b) {
        let values = [a.shown.as_str(), b.shown.as_str()];
        return if same_text { fill("Prima «{}», qui «{}»: non possono valere insieme.", &values) } else { fill("La regola dice «{}», qui «{}»: quale vale?", &values) };
    }
    let excludes = |f: &Fact| matches!(f.claim, Claim::Not(_) | Claim::Nothing);
    let spans = matches!((&a.claim, &b.claim), (Claim::Span { .. }, Claim::Span { .. }));
    let values = [a.shown.as_str(), b.shown.as_str()];
    match (excludes(a), excludes(b), same_text) {
        (true, _, true) => fill("Prima escludi {}, qui chiedi {}: quale vale?", &values),
        (_, true, true) => fill("Prima chiedi {}, qui escludi {}: quale vale?", &values),
        (true, _, false) => fill("La regola esclude {}, qui chiedi {}: quale vale?", &values),
        (_, true, false) => fill("La regola chiede {}, qui escludi {}: quale vale?", &values),
        (_, _, true) if spans => fill("Prima «{}», qui «{}»: non possono valere insieme.", &values),
        (_, _, true) => fill("Prima chiedi {}, qui {}: quale vale?", &values),
        (_, _, false) => fill("La regola chiede {}, qui chiedi {}: quale vale?", &values),
    }
}

/// Fatti che dicono solo se una cosa si fa o no: il motivo dice chi la vuole e chi no.
fn yes_no_reason(a: &Fact, b: &Fact, other: &str) -> Option<String> {
    let banned = |f: &Fact| matches!(&f.claim, Claim::One(v) if v == "no");
    let (group, _) = a.axis.split_once(':').unwrap_or((a.axis.as_str(), ""));
    let text = match (group, banned(a)) {
        // Una cosa esclusa e usata: «niente emoji», «chiudi con un'emoji».
        ("cosa", true) if a.shown.to_lowercase() != b.shown.to_lowercase() => return Some(fill("Prima escludi «{}», qui c'è «{}»: quale vale?", &[&a.shown, &b.shown])),
        ("cosa", false) if a.shown.to_lowercase() != b.shown.to_lowercase() => return Some(fill("Prima c'è «{}», qui escludi «{}»: quale vale?", &[&a.shown, &b.shown])),
        ("cosa", true) => "«{}» lo vieta, qui invece lo chiedi.",
        ("cosa", false) => "«{}» lo chiede, qui invece lo vieti.",
        ("cosa fissa" | "resta" | "nomi", true) => "«{}» chiede di lasciarlo com'è, qui invece lo cambi.",
        ("cosa fissa" | "resta" | "nomi", false) => "«{}» lo cambia, qui invece deve restare com'è.",
        ("perimetro", _) if a.axis == "perimetro:file" => return Some(fill("Prima si lavora su {}, qui su {}: su quali file?", &[&a.shown, &b.shown])),
        ("perimetro", true) => "«{}» lascia fuori questa parte del progetto, qui invece la cambi.",
        ("perimetro", false) => "«{}» cambia una parte del progetto che qui lasci fuori.",
        _ => return None,
    };
    Some(fill(text, &[other]))
}

fn opposed_reason(o: &Opposed, other: &str, fixable: bool) -> String {
    let text = match (o.ban_first, o.kept, o.allowed) {
        (true, false, false) => "«{}» lo vieta, qui invece lo chiedi.",
        (true, false, true) => "«{}» lo vieta, qui invece lo permetti.",
        (false, false, false) => "«{}» lo chiede, qui invece lo vieti.",
        (false, false, true) => "«{}» lo permette, qui invece lo vieti.",
        (true, true, _) => "«{}» chiede di lasciarlo com'è, qui invece lo cambi.",
        (false, true, _) => "«{}» lo cambia, qui invece deve restare com'è.",
    };
    let reason = fill(text, &[other]);
    if fixable {
        fill("{} Se è un'eccezione, scrivilo.", &[&reason])
    } else {
        reason
    }
}

/// «, tranne …» da aggiungere in fondo al divieto.
fn exception(text: &Text, prop: usize, o: &Opposed) -> Option<(Range<usize>, String)> {
    let lang = text.props[prop].lang;
    let what = match o.exception.as_ref()? {
        Exception::Text(t) => t.trim().trim_end_matches(['.', ',', ';', ':']).to_string(),
        Exception::Place(p) if p.starts_with('/') => format!("{} {p}", if lang == Lang::It { "per" } else { "for" }),
        Exception::Place(p) => format!("in {p}"),
        Exception::Environment(env) => format!("in {}", environment(env, lang)),
    };
    let mut chars = what.chars();
    let first = chars.next()?;
    // Le condizioni a inizio frase hanno la maiuscola: qui stanno a metà.
    let acronym = chars.clone().next().is_some_and(char::is_uppercase);
    let what = if acronym { what.clone() } else { first.to_lowercase().chain(chars).collect() };
    let at = text.mark(prop).end;
    Some((at..at, format!("{} {what}", if lang == Lang::It { ", tranne" } else { ", except" })))
}

fn environment(env: &'static str, lang: Lang) -> &'static str {
    match (env, lang) {
        ("local", Lang::It) => "locale",
        ("ci", _) => "CI",
        ("test", Lang::It) => "ambiente di test",
        ("test", Lang::En) => "the test environment",
        ("local", Lang::En) => "local development",
        ("production", Lang::It) => "produzione",
        (env, _) => env,
    }
}

/// Pronomi senza niente a cui riferirsi. Con del materiale incollato o allegato (`material`) il
/// riferimento può essere quello.
pub fn orphans(text: &Text, material: bool) -> Vec<Finding> {
    if material {
        return Vec::new();
    }
    let mut out = Vec::new();
    for (at, prop) in text.props.iter().enumerate() {
        // «Questo è un progetto Rust», «it returns 500»: chi racconta può parlare di quello che si
        // vede nella conversazione. Conta solo quello che si chiede di fare.
        if prop.pending || prop.clause.kind != ClauseKind::Request {
            continue;
        }
        let Some(sentence) = text.sentences.get(prop.clause.sentence) else { continue };
        for pronoun in &prop.orphans {
            out.push(Finding {
                kind: FindingKind::Orphan,
                range: sentence.source_range(pronoun.range.clone()),
                other: None,
                certain: false,
                reason: fill("A cosa si riferisce «{}»? Nel prompt non c'è niente che gli corrisponda: scrivi il nome.", &[&pronoun.form]),
                rewrite: None,
                fixes: text.fixes(at, std::slice::from_ref(&pronoun.range), false),
            });
        }
    }
    out
}

/// Richieste sul modo di lavorare o saluti: non sono mai fuori tema.
const META: &[&str] = &[
    "pensare", "ragionare", "ricordare", "ricordarsi", "attendere", "aspettare", "chiedere", "domandare", "confermare", "conferma",
    "prendere", "riflettere", "ricontrollare", "procedere", "iniziare", "cominciare", "continuare", "lavorare", "leggere", "seguire", "rispettare", "evitare", "verificare",
    "controllare", "essere", "avere", "volere", "dire", "avvisare", "proporre", "consigliare", "aiutare", "spiegare", "rispondere",
    "think", "reason", "remember", "wait", "ask", "confirm", "proceed", "start", "begin", "continue", "work", "read", "follow", "be",
    "respect", "avoid", "verify", "check", "tell", "say", "propose", "suggest", "help", "explain", "answer", "take",
];

const GREETINGS: &[&str] = &[
    "ciao", "salve", "buongiorno", "buonasera", "grazie", "scusa", "per favore", "hi", "hello", "hey", "thanks", "thank you",
    "please", "sorry",
];

/// Frasi che non c'entrano col resto. Solo in un prompt chiaramente tecnico (tutte le altre
/// richieste, almeno due, parlano di sviluppo), e solo se la frase non ha una parola che ci si
/// possa legare. Nel dubbio niente nota.
pub fn strays(text: &Text) -> Vec<Finding> {
    let requests: Vec<usize> = (0..text.props.len()).filter(|i| text.cards[*i].request).collect();
    if requests.len() < 3 {
        return Vec::new();
    }
    let known = |c: &Card| !c.concepts.is_empty() || !c.facts.is_empty() || !c.places.is_empty() || c.env.is_some() || c.targets.iter().any(|t| t.technical);
    let foreign: Vec<usize> = requests.iter().copied().filter(|&i| is_foreign(text, i, &known)).collect();
    // Se sono più di una, il prompt parla davvero di altro.
    let [stray] = foreign[..] else { return Vec::new() };
    let sentence = text.props[stray].clause.sentence;
    let rest_is_technical = requests.iter().filter(|&&i| i != stray).all(|&i| known(&text.cards[i]) || !text.props[i].links.is_empty());
    let alone = text.props.iter().filter(|p| p.clause.sentence == sentence).count() == 1;
    if !rest_is_technical || !alone {
        return Vec::new();
    }
    vec![Finding {
        kind: FindingKind::Stray,
        range: text.mark(stray),
        other: None,
        certain: false,
        reason: fill("«{}» non ha niente in comune con le altre richieste: è finita qui per sbaglio?", &[&quote(&text.props[stray].clause.text)]),
        rewrite: None,
        fixes: Vec::new(),
    }]
}

fn is_foreign(text: &Text, at: usize, known: &dyn Fn(&Card) -> bool) -> bool {
    let (prop, card) = (&text.props[at], &text.cards[at]);
    let clause = &prop.clause;
    if prop.pending || !prop.unsure.is_empty() || known(card) || card.limited() || !clause.pronouns.is_empty() {
        return false;
    }
    if card.targets.len() < 2 || clause.text.contains(['`', '/', '_', '@', '#']) {
        return false;
    }
    let tokens = words(&clause.text);
    let meta = card.verb.as_deref().is_none_or(|v| META.contains(&v)) || matches!(card.action, Action::Inspect | Action::Run | Action::Deliver | Action::Skip);
    if meta || find_phrase(&tokens, GREETINGS).is_some() || tokens.iter().any(|w| META.contains(&w.text.as_str())) {
        return false;
    }
    // Una parola in comune con qualunque altra frase, anche di contesto, la lega al resto.
    let mine: Vec<&str> = card.targets.iter().flat_map(|t| t.quals.iter().chain([&t.key])).chain(&card.leftover).map(String::as_str).collect();
    !text.props.iter().enumerate().any(|(i, other)| {
        i != at && {
            let linked = other.links.iter().any(|l| l.to == at);
            let words = words(&other.clause.text);
            let shares = |m: &&str| words.iter().any(|w| canon(&w.text) == *m) || text.cards[i].targets.iter().any(|t| t.key == **m || t.quals.iter().any(|q| q == *m));
            linked || mine.iter().any(shares)
        }
    })
}

/// Verbi che da soli non dicono cosa fare. Comprende quelli della regola «Verbi vaghi» del lint.
pub fn is_vague(verb: &str) -> bool {
    matches!(
        verb,
        "migliorare" | "ottimizzare" | "sistemare" | "pulire" | "ripulire" | "aggiustare" | "perfezionare" | "rifinire" | "improve"
            | "optimize" | "optimise" | "enhance" | "polish" | "tidy" | "clean" | "fix" | "refine"
    )
}

const VAGUE_PHRASES: &[&str] = &[
    "dai un occhiata", "date un occhiata", "dare un occhiata", "rendilo migliore", "rendila migliore", "rendi migliore",
    "rendi più bello", "rendilo più bello", "rendila più bella", "metti a posto", "mettere a posto", "look at", "sort out",
    "clean up", "make it better", "make it nicer", "make it nice", "make this better", "tidy up",
];

/// Verbi che riparano: basta che il difetto sia detto da qualche parte.
fn repairs(verb: &str) -> bool {
    matches!(verb, "sistemare" | "aggiustare" | "fix")
}

/// Aspetti da migliorare, in italiano e in inglese.
const ASPECTS: &[&str] = &[
    "leggibilità", "leggibile", "leggibili", "manutenibilità", "manutenibile", "performance", "prestazione", "prestazioni", "velocità",
    "veloce", "veloci", "rapido", "rapida", "latenza", "memoria", "ram", "cpu", "efficienza", "efficiente", "efficienti", "sicurezza",
    "sicuro", "sicura", "vulnerabilità", "validazione", "robustezza", "robusto", "robusta", "stabilità", "stabile", "affidabilità",
    "affidabile", "struttura", "architettura", "modularità", "modulare", "modulari", "complessità", "duplicazione", "duplicazioni",
    "duplicato", "duplicati", "ridondanza", "pulizia", "pulito", "pulita", "chiarezza", "chiaro", "chiara", "chiari", "chiare",
    "concisione", "conciso", "concisa", "stile", "tono", "grammatica", "formattazione", "accessibilità", "accessibile", "scalabilità",
    "tipizzazione", "gestione", "errore", "errori", "eccezione", "eccezioni", "bug", "copertura", "caching", "cache", "indice", "indici",
    "log", "logging", "costo", "costi", "token", "bundle", "dimensione", "dimensioni", "tempo", "tempi", "esecuzione", "throughput",
    "allocazione", "allocazioni", "refactoring", "refactor", "contrasto", "allineamento", "spaziatura", "naming", "crash", "warning",
    "readability", "readable", "maintainability", "maintainable", "speed", "fast", "faster", "latency", "memory", "efficiency", "efficient",
    "security", "secure", "vulnerability", "vulnerabilities", "validation", "robustness", "robust", "stability", "stable", "reliability",
    "reliable", "structure", "architecture", "modularity", "modular", "complexity", "duplication", "duplicate", "duplicates", "redundancy",
    "clarity", "clear", "clearer", "concise", "style", "tone", "grammar", "formatting", "accessibility", "accessible", "scalability",
    "typing", "handling", "error", "errors", "exception", "exceptions", "coverage", "index", "indexes", "cost", "costs", "size", "time",
    "allocation", "allocations", "contrast", "alignment", "spacing", "regression", "leak", "leaks",
];

/// Segni di una condizione che si può verificare: soglie, invarianti, prove.
const CHECKS: &[&str] = &[
    "senza cambiare", "senza modificare", "senza alterare", "senza rompere", "senza introdurre", "senza perdere", "senza regressioni",
    "senza errori", "senza warning", "senza dipendenze", "mantenendo", "garantendo", "assicurando", "preservando", "rispettando",
    "comportamento invariato", "comportamento esterno", "retrocompatibile", "retrocompatibili", "nessuna regressione", "zero regressioni",
    "test unitari", "test di integrazione", "test e2e", "test verdi", "i test", "linter", "eslint", "clippy", "type check", "typecheck",
    "type-check", "schema json", "wcag", "criteri di accettazione", "criterio di accettazione", "verificabile", "verificabili", "n + 1",
    "p95", "p99", "dimezzando", "dimezza", "without changing", "without modifying", "without altering", "without breaking",
    "without introducing", "without losing", "without regressions", "without errors", "keeping", "ensuring", "preserving", "respecting",
    "same behavior", "same behaviour", "backward compatible", "backwards compatible", "no regressions", "zero regressions", "unit tests",
    "integration tests", "the tests", "tests pass", "acceptance criteria", "verifiable", "json schema", "halving",
];

/// Verbi vaghi senza né un aspetto da migliorare né un modo di verificarlo. Se il modello sa
/// giudicare la frase ([`Judge::quality`]) la nota aspetta la sua conferma; il secondo valore dice
/// se manca ancora.
pub fn vagues(text: &Text, material: bool, judge: &dyn Judge) -> (Vec<Finding>, bool) {
    let (mut out, mut pending) = (Vec::new(), false);
    for (at, (prop, card)) in text.props.iter().zip(text.cards).enumerate() {
        let clause = &prop.clause;
        if prop.pending || !card.request || card.ban || clause.negated {
            continue;
        }
        let tokens = words(&clause.text);
        let phrase = find_phrase(&tokens, VAGUE_PHRASES);
        let verb = card.verb.as_deref().filter(|v| is_vague(v));
        if verb.is_none() && phrase.is_none() {
            continue;
        }
        let Some(sentence) = text.sentences.get(clause.sentence) else { continue };
        let range = match (&clause.verb, phrase) {
            (_, Some((start, len))) => clause.range.start + tokens[start].range.start..clause.range.start + tokens[start + len - 1].range.end,
            (Some(verb), None) => verb.range.clone(),
            (None, None) => continue,
        };
        // Il verbo stesso non è un aspetto («clean»), il resto della proposizione sì.
        let rest: Vec<Word> = tokens
            .iter()
            .filter(|w| !(range.start < clause.range.start + w.range.end && clause.range.start + w.range.start < range.end))
            .cloned()
            .collect();
        let near = |i: usize| {
            let same_sentence = text.props[i].clause.sentence == clause.sentence;
            let follows = i == at + 1 && text.cards[i].request && !is_vague(text.cards[i].verb.as_deref().unwrap_or(""));
            i != at && (same_sentence || follows || text.props[i].links.iter().any(|l| l.to == at))
        };
        let explained = precise(&rest, card)
            || (0..text.props.len()).filter(|i| near(*i)).any(|i| precise(&words(&text.props[i].clause.text), &text.cards[i]));
        // «Sistema parse_date»: il difetto può stare nel contesto o in quello che è incollato.
        let context = verb.is_some_and(repairs)
            && (material || card.targets.iter().any(|t| t.technical) || text.props.iter().any(|p| p.clause.kind == ClauseKind::Statement));
        if explained || context {
            continue;
        }
        match judge.quality(&prop.resolved) {
            Answer::Pending => {
                pending = true;
                continue;
            }
            Answer::Ready(q) if q.specific_aspect >= 0.5 || q.verifiable_condition >= 0.5 => continue,
            _ => {}
        }
        let shown = sentence.text.get(range.clone()).unwrap_or(&clause.text).to_lowercase();
        let reason = match card.direct().next().filter(|t| !t.text.is_empty()) {
            Some(target) => fill(
                "«{}» {}: manca quale aspetto (velocità, leggibilità, sicurezza…) e come si vede che è riuscito.",
                &[&shown, &target.text],
            ),
            None => fill("«{}» non dice cosa cambiare: manca quale aspetto e come si vede che è riuscito.", &[&shown]),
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

/// Dice un aspetto, una soglia, un invariante o una prova.
fn precise(tokens: &[Word], card: &Card) -> bool {
    !card.facts.is_empty()
        || tokens.iter().any(|w| ASPECTS.contains(&w.text.as_str()))
        || find_phrase(tokens, CHECKS).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::i18n::t;

    #[test]
    fn every_reason_has_an_english_text() {
        let source = include_str!("findings.rs");
        let code = &source[..source.find("#[cfg(test)]").unwrap()];
        let texts: Vec<&str> = code
            .lines()
            .filter(|l| !l.trim_start().starts_with("//"))
            .flat_map(|l| l.split('"').skip(1).step_by(2))
            .filter(|s| s.contains("{}") && s.chars().filter(|c| c.is_alphabetic()).count() > 8)
            .collect();
        assert!(texts.len() > 20, "{texts:?}");
        for text in texts {
            let english = t(Lang::En, text);
            assert_ne!(english, text, "manca la traduzione");
            assert_eq!(english.matches("{}").count(), text.matches("{}").count(), "{text}");
        }
    }

    #[test]
    fn every_label_has_an_english_text() {
        for label in super::super::dev_lexicon::work::labels() {
            let english = t(Lang::En, label);
            assert_ne!(english, label, "manca la traduzione");
            assert_eq!(english.matches("{}").count(), label.matches("{}").count(), "{label}");
        }
    }

    #[test]
    fn long_quotes_are_cut_at_a_word() {
        let text = "Non aggiungere dipendenze esterne al progetto senza prima averne parlato con tutto il resto della squadra.";
        let cut = quote(text);
        assert!(cut.chars().count() <= QUOTE_CHARS + 1 && cut.ends_with('…'));
        assert!(text.starts_with(cut.trim_end_matches('…')) && !cut.contains(" …"));
        assert_eq!(quote(" Non toccare le API. "), "Non toccare le API");
    }
}
