//! Dai verdetti ai risultati da mostrare.
//!
//! Gli intervalli sono nel testo di partenza: la frase intera, o la sola proposizione quando la
//! frase ne contiene più di una. Il motivo cita l'altra frase e non usa mai i termini dell'analisi.

use std::ops::Range;

pub use self::vague::{is_vague, vagues};
use super::cards::{canon, find_phrase, words, Card, Claim, Fact, Mode, Policy};
use super::pairs::{Clash, Exception, Kind, Opposed, Verdict};
use super::props::Prop;
use super::{Action, ClauseKind, Finding, FindingKind, Sentence, WordFix};
use crate::entity::i18n::{fill, Lang};
use crate::entity::prompt::review::current_sentence;

mod vague;

/// Punto segnalato da una nota, con la frase in cui sta: la nota vale finché quella non cambia.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    pub range: Range<usize>,
    sentence: String,
}

impl Place {
    /// `None` se `range` è vuoto o fuori da `text`.
    pub fn new(text: &str, range: Range<usize>) -> Option<Self> {
        text.get(range.clone()).filter(|t| !t.is_empty())?;
        Some(Self { sentence: sentence_at(text, &range).to_string(), range })
    }

    /// La frase in cui sta, senza punto finale.
    pub fn sentence(&self) -> &str {
        &self.sentence
    }

    /// Lo stesso punto dopo la modifica del testo da `old` a `new`; `None` se la sua frase è
    /// cambiata o non c'è più.
    pub fn follow(&self, old: &str, new: &str) -> Option<Self> {
        let delta = new.len() as isize - old.len() as isize;
        let head = old.bytes().zip(new.bytes()).take_while(|(a, b)| a == b).count();
        let moved = |by: isize| {
            let range = self.range.start.checked_add_signed(by)?..self.range.end.checked_add_signed(by)?;
            let same = new.get(range.clone())? == old.get(self.range.clone())? && sentence_at(new, &range) == self.sentence;
            same.then(|| Self { range, sentence: self.sentence.clone() })
        };
        // Se la parola nuova comincia come quella che segue, l'inizio della modifica è incerto: conta
        // dove la frase è rimasta uguale.
        let (first, second) = if self.range.end <= head { (0, delta) } else { (delta, 0) };
        moved(first).or_else(|| moved(second)).or_else(|| {
            // Il testo è cambiato in più punti insieme: la frase si cerca dov'è finita. Se le copie
            // non sono più le stesse non si sa quale sia rimasta.
            let (was, is) = (self.copies(old), self.copies(new));
            let nth = was.iter().rposition(|at| *at <= self.range.start)?;
            if was.len() != is.len() {
                return None;
            }
            moved(is[nth] as isize - was[nth] as isize)
        })
    }

    /// Dove comincia ogni copia intera della frase in `text`.
    fn copies(&self, text: &str) -> Vec<usize> {
        let whole = |at: &usize| sentence_at(text, &(*at..at + self.sentence.len())) == self.sentence;
        text.match_indices(self.sentence.as_str()).map(|(at, _)| at).filter(whole).collect()
    }
}

/// Le frasi toccate da `range`, senza spazi e punto finale: finirle non è cambiarle.
fn sentence_at<'a>(text: &'a str, range: &Range<usize>) -> &'a str {
    let start = current_sentence(text, range.start).start;
    let end = current_sentence(text, range.end.saturating_sub(1)).end;
    text.get(start..end.max(start)).unwrap_or_default().trim().trim_end_matches('.').trim_end()
}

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

    /// Tutte le correzioni della proposizione: chi giudica la legge intera.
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
        ("cosa" | "si può", true) => "«{}» lo vieta, qui invece lo chiedi.",
        ("cosa" | "si può", false) => "«{}» lo chiede, qui invece lo vieti.",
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
        // «Rendilo migliore» è già vago: la nota è quella.
        let vague = vague::phrase(&prop.clause);
        for pronoun in prop.orphans.iter().filter(|o| !vague.as_ref().is_some_and(|v| v.start <= o.range.start && o.range.end <= v.end)) {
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

/// Cose che si chiedono per un prodotto anche fra lavori sul codice: testi, disegni, messaggi.
const PRODUCT: &[&str] = &[
    "logo", "icona", "immagine", "foto", "illustrazione", "disegno", "grafico", "mappa", "animazione", "colore", "testo", "titolo", "annuncio",
    "messaggio", "email", "mail", "presentazione", "slide", "riepilogo", "documento", "cliente", "utente", "icon", "image", "picture",
    "photo", "illustration", "drawing", "chart", "map", "animation", "color", "colour", "text", "title", "announcement", "message",
    "presentation", "summary", "document", "customer", "user",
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
    let product = card.targets.iter().any(|t| PRODUCT.contains(&t.key.as_str()));
    if meta || product || find_phrase(&tokens, GREETINGS).is_some() || tokens.iter().any(|w| META.contains(&w.text.as_str())) {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::i18n::t;

    #[test]
    fn every_reason_has_an_english_text() {
        let code = |source: &'static str| source.split("#[cfg(test)]").next().unwrap().lines();
        let texts: Vec<&str> = code(include_str!("findings.rs"))
            .chain(code(include_str!("findings/vague.rs")))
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

    fn place(text: &str, part: &str) -> Place {
        let start = text.find(part).unwrap_or_else(|| panic!("«{part}» non è nel testo"));
        Place::new(text, start..start + part.len()).expect("punto valido")
    }

    /// Dove finisce `part` di `old` nel testo nuovo.
    fn followed<'a>(old: &str, part: &str, new: &'a str) -> Option<&'a str> {
        place(old, part).follow(old, new).map(|p| &new[p.range])
    }

    #[test]
    fn a_place_follows_its_sentence_and_ends_when_it_changes() {
        let old = "Non aggiungere dipendenze. Installa zod";
        let zod = "Installa zod";
        for new in [
            // Prima, dopo, in un'altra frase; anche finire la frase non la cambia.
            "È urgente. Non aggiungere dipendenze. Installa zod",
            "Non aggiungere librerie. Installa zod",
            "Installa zod",
            "Non aggiungere dipendenze. Installa zod.",
            "Non aggiungere dipendenze. Installa zod. Poi scrivi i test",
            "Non aggiungere dipendenze.\n\nInstalla zod\n",
        ] {
            assert_eq!(followed(old, zod, new), Some(zod), "{new}");
        }
        for new in [
            "Non aggiungere dipendenze. Installa zod 3",
            "Non aggiungere dipendenze. Installa zo",
            "Non aggiungere dipendenze. Poi installa zod",
            "Non aggiungere dipendenze. Installa subito zod",
            "Non aggiungere dipendenze. ",
            "",
        ] {
            assert_eq!(followed(old, zod, new), None, "{new}");
        }
        // Di una parola conta tutta la frase in cui sta.
        assert_eq!(followed("Ottimizza la query. Fine.", "Ottimizza", "Ottimizza la query dei clienti. Fine."), None);
        assert_eq!(followed("Ottimizza la query. Fine.", "Ottimizza", "Ottimizza la query. Fine dei lavori."), Some("Ottimizza"));
    }

    #[test]
    fn a_place_survives_changes_in_many_points_at_once() {
        // Ogni copia ritrova la sua, anche se cambiano insieme gli spazi e le altre frasi.
        let old = "Aggiungi i test. Rinomina il campo. Aggiungi i test.";
        let new = "Aggiungi i test.\n\nRinomina la colonna.\n\nAggiungi i test.\n";
        let test = "Aggiungi i test";
        let last = |text: &str| text.rfind(test).unwrap();
        assert_eq!(place(old, test).follow(old, new).map(|p| p.range.start), Some(0));
        let second = Place::new(old, last(old)..last(old) + test.len()).unwrap();
        assert_eq!(second.follow(old, new).map(|p| p.range.start), Some(last(new)));
        assert_eq!(followed(old, "Rinomina il campo", new), None, "questa è cambiata");
        // Di una parola si ritrova la parola, non l'inizio della frase.
        assert_eq!(followed("Fai. Poi sistemalo", "sistemalo", "Fai.\n\nPoi sistemalo\n"), Some("sistemalo"));
        // Una copia in meno: non si sa quale sia rimasta.
        assert!(second.follow(old, "Fai così:\n\nAggiungi i test.\nFine").is_none());
    }

    #[test]
    fn a_new_sentence_that_starts_the_same_does_not_lose_the_old_one() {
        let old = "Aggiungi il campo totale.";
        let new = "Aggiungi il test. Aggiungi il campo totale.";
        let p = place(old, "Aggiungi il campo totale").follow(old, new).expect("la frase c'è ancora");
        assert_eq!((p.range.start, &new[p.range]), (18, "Aggiungi il campo totale"));
        // Un altro passo riparte da qui.
        let p = place(new, "Aggiungi il campo totale").follow(new, old).expect("tolta l'altra");
        assert_eq!(p.range, 0..24);
        assert!(Place::new(old, 4..4).is_none() && Place::new("è", 0..1).is_none() && Place::new(old, 9..99).is_none());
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
