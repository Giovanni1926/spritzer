//! Coppie di proposizioni da confrontare e loro verdetto.
//!
//! Prima le regole ([`candidates`], senza modello): scartano le coppie che non parlano della stessa
//! cosa, riconoscono quelle che non possono contrastare (ambienti, condizioni, luoghi diversi,
//! eccezioni) e trovano i contrasti certi. Poi il modello ([`judge`]) guarda quelle rimaste. Le
//! esenzioni valgono sempre, anche per un modello preciso. Nel dubbio non c'è contrasto.

use std::ops::Range;

use super::cards::{self, disagree, inside, is_generic, same_path, Card, Claim, Disagreement, Fact, Limit, Mode, Stance, Target};
use super::props::Prop;
use super::{Action, Answer, Force, Judge};
use crate::entity::nli::profile::{Breadth, Level, Profile};
use crate::entity::nli::Judgement;

/// Perché due proposizioni non possono contrastare.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Exempt {
    /// Affermazione o domanda.
    NotRequest,
    /// Ambienti diversi.
    Environment,
    Role,
    Place,
    /// Condizioni diverse o opposte: `se X`, `se non X`, `altrimenti`.
    Condition,
    /// Momenti diversi: prima e dopo.
    Phase,
    /// `tranne`, `unless`.
    Exception,
    /// Una vale in generale, l'altra è il suo caso particolare.
    Special,
    /// Il contrasto dipende da una parola dubbia.
    Unsure,
    /// La frase aspetta i dizionari.
    Pending,
}

/// Cosa vedono le regole in una coppia.
#[derive(Clone, Debug, PartialEq)]
pub enum Clash {
    /// Valori incompatibili sullo stesso asse.
    Values { a: Fact, b: Fact },
    /// Due tetti diversi per la stessa cosa.
    Caps { a: Fact, b: Fact },
    /// Solo guardare contro codice riscritto per intero.
    Mode,
    /// Una vieta o vuole lasciare com'è quello che l'altra chiede o permette.
    Opposed(Opposed),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Opposed {
    /// Il divieto è la prima delle due.
    pub ban_first: bool,
    /// Il divieto è un «mantieni com'è».
    pub kept: bool,
    /// L'altra permette («puoi…»), non chiede.
    pub allowed: bool,
    /// Cosa resterebbe fuori dal divieto con «tranne …», se l'altra riguarda solo un caso.
    pub exception: Option<Exception>,
    /// Parole su cui si regge (in [`super::Sentence::text`] delle due frasi).
    pub spans: (Vec<Range<usize>>, Vec<Range<usize>>),
}

/// Il caso particolare da scrivere dopo «tranne».
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Exception {
    /// Un nome o una condizione così come sono scritti.
    Text(String),
    Environment(&'static str),
    Place(String),
}

/// Quanto le regole sono sicure di un contrasto.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Strength {
    /// Non basta: serve anche il modello, con soglie più basse.
    Hint,
    /// Si mostra, ma come consiglio.
    Advice,
    Certain,
}

/// Cosa hanno in comune due proposizioni.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Shared {
    Nothing,
    Concept,
    Target,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Exempt(Exempt),
    /// Da confrontare.
    Candidate,
}

/// Coppia che ha qualcosa in comune; `a` viene prima di `b`.
#[derive(Clone, Debug, PartialEq)]
pub struct Pair {
    pub a: usize,
    pub b: usize,
    pub status: Status,
    pub clash: Option<(Clash, Strength)>,
    pub shared: Shared,
    /// Le due schede dicono la stessa cosa.
    pub twin: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pairs {
    /// Coppie con qualcosa in comune, in ordine di testo.
    pub list: Vec<Pair>,
    /// Coppie senza niente in comune che un modello preciso può guardare lo stesso
    /// ([`Breadth::Wide`]).
    pub wide: Vec<(usize, usize)>,
}

/// Coppie da confrontare dentro un solo testo.
pub fn candidates(props: &[Prop], cards: &[Card], profile: &Profile) -> Pairs {
    let mut out = Pairs::default();
    for a in 0..props.len().min(cards.len()) {
        for b in a + 1..props.len().min(cards.len()) {
            consider(&mut out, (a, b), (&props[a], &cards[a]), (&props[b], &cards[b]), profile, true);
        }
    }
    out
}

/// Coppie da confrontare fra due testi: `a` è nel primo (per esempio le regole di un file di
/// istruzioni), `b` nel secondo (il prompt).
pub fn candidates_between(first: (&[Prop], &[Card]), second: (&[Prop], &[Card]), profile: &Profile) -> Pairs {
    let mut out = Pairs::default();
    for (a, first) in first.0.iter().zip(first.1).enumerate() {
        for (b, second) in second.0.iter().zip(second.1).enumerate() {
            consider(&mut out, (a, b), first, second, profile, false);
        }
    }
    out
}

type Side<'a> = (&'a Prop, &'a Card);

fn consider(out: &mut Pairs, at: (usize, usize), a: Side, b: Side, profile: &Profile, same_text: bool) {
    let blocked = exempt(a, b);
    let mut clash = if blocked.is_none() { rule(a, b, same_text) } else { Ok(None) };
    let shared = shared(a.1, b.1);
    if shared == Shared::Nothing && matches!(clash, Ok(None)) {
        if profile.breadth == Breadth::Wide && blocked.is_none() && comparable(a, b) {
            out.wide.push(at);
        }
        return;
    }
    let status = match (&clash, blocked) {
        (_, Some(why)) => Status::Exempt(why),
        (Err(why), None) => Status::Exempt(*why),
        (Ok(_), None) => Status::Candidate,
    };
    let clash = if status == Status::Candidate { std::mem::replace(&mut clash, Ok(None)).ok().flatten() } else { None };
    let twin = status == Status::Candidate && clash.is_none() && twin(a, b);
    out.list.push(Pair { a: at.0, b: at.1, status, clash, shared, twin });
}

// ---- Esenzioni ----

/// Coppie che non possono contrastare, qualunque cosa dicano.
fn exempt((pa, a): Side, (pb, b): Side) -> Option<Exempt> {
    if pa.pending || pb.pending {
        return Some(Exempt::Pending);
    }
    if !a.request || !b.request {
        return Some(Exempt::NotRequest);
    }
    if a.exception || b.exception {
        return Some(Exempt::Exception);
    }
    if a.otherwise || b.otherwise {
        return Some(Exempt::Condition);
    }
    if matches!((a.env, b.env), (Some(x), Some(y)) if x != y) {
        return Some(Exempt::Environment);
    }
    if matches!((&a.role, &b.role), (Some(x), Some(y)) if x != y) {
        return Some(Exempt::Role);
    }
    if !a.places.is_empty() && !b.places.is_empty() && !places_meet(&a.places, &b.places) {
        return Some(Exempt::Place);
    }
    if !a.limits.is_empty() && !b.limits.is_empty() && !same_limits(&a.limits, &b.limits) {
        return Some(if a.timed() || b.timed() { Exempt::Phase } else { Exempt::Condition });
    }
    None
}

fn places_meet(a: &[String], b: &[String]) -> bool {
    a.iter().any(|x| b.iter().any(|y| same_path(x, y) || inside(x, y) || inside(y, x)))
}

fn same_limits(a: &[Limit], b: &[Limit]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| x.kind == y.kind && x.negated == y.negated && x.lemmas == y.lemmas)
}

/// `a` vale solo in certi casi e `b` no.
fn only_first_limited(a: &Card, b: &Card) -> bool {
    (a.env.is_some() && b.env.is_none())
        || (a.role.is_some() && b.role.is_none())
        || (!a.places.is_empty() && b.places.is_empty())
        || (!a.limits.is_empty() && b.limits.is_empty())
}

// ---- Regole ----

type Ruled = Result<Option<(Clash, Strength)>, Exempt>;

fn rule(a: Side, b: Side, same_text: bool) -> Ruled {
    let facts = facts_clash(a, b, same_text)?;
    if let Some((clash, Strength::Certain)) = facts {
        return Ok(Some((clash, Strength::Certain)));
    }
    let modes = (a.1.mode, b.1.mode);
    if matches!(modes, (Mode::ReadOnly, Mode::FullRewrite) | (Mode::FullRewrite, Mode::ReadOnly)) {
        // «Spiegami il bug senza toccare il codice, poi restituisci il file completo»: due passi.
        return if b.1.then && same_text { Err(Exempt::Phase) } else { Ok(Some((Clash::Mode, Strength::Certain))) };
    }
    let found = match opposed(a, b, true, same_text)? {
        Some(found) => Some(found),
        None => opposed(b, a, false, same_text)?,
    };
    let found = found.map(|(o, s)| (Clash::Opposed(o), s));
    if let Some((_, Strength::Certain)) = &found {
        return Ok(found);
    }
    if facts.is_some() {
        return Ok(facts);
    }
    // «Non toccare il codice» e «correggi il bug»: forse due passi, forse no. Decide il modello.
    let changes = |c: &Card| !c.ban && matches!(c.stance, Stance::Wants(Action::Mutate | Action::Add | Action::Remove));
    if found.is_none() && !(b.1.then && same_text) && ((modes.0 == Mode::ReadOnly && changes(b.1)) || (modes.1 == Mode::ReadOnly && changes(a.1))) {
        return Ok(Some((Clash::Mode, Strength::Hint)));
    }
    Ok(found)
}

/// Fatti sullo stesso asse che non vanno d'accordo.
fn facts_clash((pa, a): Side, (pb, b): Side, same_text: bool) -> Ruled {
    let mut caps: Option<(Clash, Strength)> = None;
    let mut seen: Vec<&str> = Vec::new();
    for fact in &a.facts {
        let axis = fact.axis.as_str();
        if seen.contains(&axis) {
            continue;
        }
        seen.push(axis);
        let left: Vec<&Fact> = a.facts.iter().filter(|f| f.axis == axis).collect();
        let right: Vec<&Fact> = b.facts.iter().filter(|f| f.axis == axis).collect();
        if right.is_empty() || (cards::is_measure(axis) && !same_measure(a, b, axis)) {
            continue;
        }
        let Some((fa, fb, how)) = axis_clash(&left, &right) else { continue };
        // Un permesso aggiunge un'alternativa: contrasta solo con chi la esclude.
        let values = matches!((&fa.claim, &fb.claim), (Claim::One(_), Claim::One(_)));
        if values && ((a.force == Force::Allowed && !b.exclusive) || (b.force == Force::Allowed && !a.exclusive)) {
            continue;
        }
        if one_sided(a, b) {
            return Err(Exempt::Special);
        }
        // «Usa Node 18, poi passa a Node 22»: due momenti.
        if b.then && same_text {
            return Err(Exempt::Phase);
        }
        if shaky(pa, std::slice::from_ref(&fa.range), false) || shaky(pb, std::slice::from_ref(&fb.range), false) {
            return Err(Exempt::Unsure);
        }
        let (a, b) = (fa.clone(), fb.clone());
        match how {
            Disagreement::Incompatible => return Ok(Some((Clash::Values { a, b }, Strength::Certain))),
            Disagreement::Caps => caps = caps.or(Some((Clash::Caps { a, b }, Strength::Advice))),
        }
    }
    Ok(caps)
}

/// Più valori sullo stesso asse nella stessa proposizione sono un elenco («Node 18 e Node 22»):
/// contrastano solo se nessuno va bene all'altra.
fn axis_clash<'a>(left: &[&'a Fact], right: &[&'a Fact]) -> Option<(&'a Fact, &'a Fact, Disagreement)> {
    let ones = |facts: &[&'a Fact]| facts.iter().copied().filter(|f| matches!(f.claim, Claim::One(_))).collect::<Vec<_>>();
    let (a, b) = (ones(left), ones(right));
    if !a.is_empty() && !b.is_empty() && a.iter().all(|x| b.iter().all(|y| disagree(&x.claim, &y.claim).is_some())) {
        return Some((a[0], b[0], Disagreement::Incompatible));
    }
    let mut caps = None;
    for x in left {
        for y in right {
            if matches!((&x.claim, &y.claim), (Claim::One(_), Claim::One(_))) {
                continue;
            }
            match disagree(&x.claim, &y.claim) {
                Some(Disagreement::Incompatible) => return Some((x, y, Disagreement::Incompatible)),
                Some(Disagreement::Caps) => caps = caps.or(Some((*x, *y, Disagreement::Caps))),
                None => {}
            }
        }
    }
    caps
}

/// Verbi che chiedono un testo di risposta: la soglia misura quello, non l'oggetto («riassumi
/// l'articolo in 3 righe»).
fn writes_answer(verb: &str) -> bool {
    matches!(
        verb,
        "riassumere" | "spiegare" | "descrivere" | "elencare" | "sintetizzare" | "riepilogare" | "rispondere" | "summarize"
            | "summarise" | "explain" | "describe" | "list" | "answer" | "respond" | "reply"
    )
}

fn is_answer(key: &str) -> bool {
    matches!(key, "risposta" | "riepilogo" | "spiegazione" | "output" | "testo" | "text" | "report" | "elenco" | "lista")
}

/// Grandezze: dicono cosa si misura, non di che cosa.
fn is_aspect(key: &str) -> bool {
    matches!(
        key,
        "latenza" | "latency" | "tempo" | "time" | "durata" | "duration" | "timeout" | "memoria" | "memory" | "ram" | "peso" | "size"
            | "dimensione" | "copertura" | "coverage" | "lunghezza" | "length" | "limite" | "limit" | "soglia" | "massimo" | "minimo"
    )
}

/// Le soglie delle due proposizioni misurano la stessa cosa: «massimo 3 righe» di riepilogo e
/// «massimo 50 righe» per funzione no.
fn same_measure(a: &Card, b: &Card, axis: &str) -> bool {
    let of = |card: &Card| -> (Vec<Target>, Vec<String>) {
        if cards::is_text_measure(axis) && card.verb.as_deref().is_some_and(writes_answer) {
            return (Vec::new(), Vec::new());
        }
        let mut things = Vec::new();
        let mut aspects = Vec::new();
        for t in &card.targets {
            if cards::unit(&t.key).is_some_and(|(u, ..)| u == axis) || t.key.starts_with(|c: char| c.is_ascii_digit()) {
                continue;
            }
            if is_aspect(&t.key) {
                aspects.push(t.key.clone());
            } else if !(cards::is_text_measure(axis) && is_answer(&t.key)) {
                things.push(t.clone());
            }
        }
        (things, aspects)
    };
    let ((ta, aa), (tb, ab)) = (of(a), of(b));
    if !ta.is_empty() && !tb.is_empty() {
        return ta.iter().any(|x| tb.iter().any(|y| same_thing(x, y)));
    }
    if ta.is_empty() && tb.is_empty() {
        return aa.is_empty() || ab.is_empty() || aa.iter().any(|x| ab.contains(x));
    }
    // Una dice di che cosa, l'altra no: basta la stessa grandezza («la latenza»).
    aa.iter().any(|x| ab.contains(x))
}

/// Stesso nome senza precisazioni diverse, anche se generico.
fn same_thing(a: &Target, b: &Target) -> bool {
    let (extra_a, extra_b) = differences(a, b);
    (a.key == b.key || same_path(&a.key, &b.key)) && !a.others && !b.others && (extra_a.is_empty() || extra_b.is_empty()) && !opposite(a, b)
}

/// Una delle due (`c`) vieta quello che l'altra (`r`) chiede. `first`: il divieto viene prima.
fn opposed((pc, c): Side, (pr, r): Side, first: bool, same_text: bool) -> Result<Option<(Opposed, Strength)>, Exempt> {
    let (Stance::Forbids(forbidden), Stance::Wants(wanted)) = (c.stance, r.stance) else { return Ok(None) };
    if !reaches(c, forbidden, r, wanted) {
        return Ok(None);
    }
    let Some(found) = same_object(c, forbidden, r) else { return Ok(None) };
    let narrower = matches!(found.fit, Fit::Part | Fit::Place);
    // Un divieto che vale solo in certi casi è l'eccezione di una richiesta generale.
    if only_first_limited(c, r) || (found.fit == Fit::Wider && !first) || !complements_meet(c, r) {
        return Err(Exempt::Special);
    }
    if c.for_now && !r.for_now {
        return Err(Exempt::Phase);
    }
    // «Non toccare il parser, ma cambia il nome del parser»: l'eccezione è già scritta. «Non
    // modificare il parser, riscrivilo»: una cosa al posto dell'altra.
    let same_sentence = first && pc.clause.sentence == pr.clause.sentence && same_text;
    let special = narrower || only_first_limited(r, c);
    if (special && r.exclusive) || (same_sentence && (narrower || c.verb != r.verb)) {
        return Err(Exempt::Exception);
    }
    let spans = (spans(pc, found.ban), spans(pr, found.request));
    if shaky(pc, &spans.0, true) || shaky(pr, &spans.1, true) {
        return Err(Exempt::Unsure);
    }
    // «Non fare commit. Se i test passano, committa»: può essere voluto.
    let strength = if found.fit == Fit::Near || r.conditional() { Strength::Hint } else { Strength::Certain };
    let exception = r
        .limits
        .iter()
        .map(|l| Exception::Text(l.text.clone()))
        .next()
        .or_else(|| (c.places.is_empty() && !r.places.is_empty()).then(|| Exception::Place(pr.clause.scope.places[0].clone())))
        .or_else(|| (c.env.is_none()).then_some(r.env.map(Exception::Environment)).flatten())
        .or_else(|| narrower.then(|| found.request.map(|t| Exception::Text(t.text.clone()))).flatten());
    let spans = if first { spans } else { (spans.1, spans.0) };
    let kept = c.action == Action::Preserve;
    Ok(Some((Opposed { ban_first: first, kept, allowed: r.force == Force::Allowed, exception, spans }, strength)))
}

/// I complementi del divieto valgono anche per la richiesta: «non fare push su main» non dice
/// niente di «fai push» né di «fai push sul branch nuovo».
fn complements_meet(c: &Card, r: &Card) -> bool {
    let mut others = c.targets.iter().filter(|t| !t.direct && (!is_generic(&t.key) || !t.quals.is_empty())).peekable();
    others.peek().is_none() || others.any(|t| r.targets.iter().any(|x| same_thing(t, x)) || r.places.iter().any(|p| same_path(p, &t.key)))
}

/// Il divieto riguarda anche quel tipo di azione.
fn reaches(c: &Card, forbidden: Action, r: &Card, wanted: Action) -> bool {
    let same_verb = c.verb.is_some() && c.verb == r.verb;
    let writes = |v: &Option<String>| matches!(v.as_deref(), Some("scrivere" | "generare" | "write" | "generate"));
    match forbidden {
        // «Non rinominare la funzione» lascia liberi di modificarla.
        Action::Mutate if c.verb.as_deref().is_some_and(is_specific_change) => same_verb,
        Action::Mutate => matches!(wanted, Action::Mutate | Action::Remove),
        Action::Use => matches!(wanted, Action::Use | Action::Add),
        Action::Add => wanted == Action::Add || (wanted == Action::Emit && writes(&r.verb)),
        Action::Emit => wanted == Action::Emit && (same_verb || same_voice(c.verb.as_deref(), r.verb.as_deref())),
        // «Non fare il merge della PR» e «apri la PR» sono due consegne diverse.
        Action::Inspect | Action::Deliver => same_verb,
        // «Nessun commento», senza verbo: non metterne.
        Action::Other if c.verb.is_none() => matches!(wanted, Action::Add | Action::Use | Action::Emit),
        Action::Other => same_verb,
        other => other == wanted,
    }
}

/// Modi particolari di cambiare una cosa: vietarne uno non vieta gli altri.
fn is_specific_change(verb: &str) -> bool {
    matches!(
        verb,
        "rinominare" | "spostare" | "riscrivere" | "sostituire" | "rifattorizzare" | "refactorizzare" | "refactorare" | "tradurre"
            | "formattare" | "riformattare" | "ordinare" | "riordinare" | "correggere" | "semplificare" | "ottimizzare" | "convertire"
            | "migrare" | "aggiornare" | "estrarre" | "dividere" | "unire" | "migliorare" | "sistemare" | "rename" | "move" | "rewrite"
            | "replace" | "refactor" | "translate" | "format" | "reformat" | "sort" | "reorder" | "fix" | "simplify" | "optimize"
            | "convert" | "migrate" | "update" | "upgrade" | "extract" | "split" | "improve" | "correct"
    )
}

/// Verbi che danno la stessa uscita: rispondere, stampare, scrivere.
fn same_voice(a: Option<&str>, b: Option<&str>) -> bool {
    let voice = |v: &str| match v {
        "restituire" | "rispondere" | "tornare" | "ritornare" | "return" | "respond" | "reply" | "answer" | "output" => 1,
        "stampare" | "mostrare" | "visualizzare" | "print" | "show" | "display" => 2,
        "scrivere" | "generare" | "produrre" | "write" | "generate" | "produce" => 3,
        _ => 0,
    };
    matches!((a.map(voice), b.map(voice)), (Some(x), Some(y)) if x == y && x > 0)
}

/// Come la cosa chiesta sta rispetto a quella vietata.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fit {
    Same,
    /// La richiesta riguarda un caso o una parte di quello che è vietato.
    Part,
    /// La richiesta cambia qualcosa dentro il file vietato.
    Place,
    /// Il divieto riguarda un caso di quello che si chiede.
    Wider,
    /// Si somigliano, ma non è sicuro.
    Near,
}

struct Object<'a> {
    fit: Fit,
    ban: Option<&'a Target>,
    request: Option<&'a Target>,
}

fn same_object<'a>(c: &'a Card, forbidden: Action, r: &'a Card) -> Option<Object<'a>> {
    let same_verb = c.verb.is_some() && c.verb == r.verb;
    // «Non committare» e «committa le modifiche»: il divieto vale per qualunque oggetto.
    if c.targets.is_empty() {
        let support = matches!(c.verb.as_deref(), None | Some("fare" | "essere" | "avere" | "usare" | "potere" | "do" | "be" | "have" | "make" | "use"));
        let bare = same_verb && !support && c.leftover.is_empty() && c.facts.is_empty();
        let fit = if r.targets.is_empty() { Fit::Same } else { Fit::Part };
        // «tranne le modifiche» non aiuta: qui l'eccezione è solo una condizione o un luogo.
        return bare.then_some(Object { fit, ban: None, request: None });
    }
    let mut best: Option<Object> = None;
    let rank = |f: Fit| match f {
        Fit::Same => 0,
        Fit::Part => 1,
        Fit::Place => 2,
        Fit::Wider => 3,
        Fit::Near => 4,
    };
    for ban in c.direct() {
        for request in r.direct() {
            if let Some(fit) = fit(ban, request, same_verb, forbidden == Action::Add) {
                if best.as_ref().is_none_or(|b| rank(fit) < rank(b.fit)) {
                    best = Some(Object { fit, ban: Some(ban), request: Some(request) });
                }
            }
        }
        // «Non toccare orders.rs» e «in orders.rs rinomina la funzione».
        if best.is_none() && forbidden == Action::Mutate && ban.technical && ban.quals.is_empty() {
            let there = r.places.iter().any(|p| same_path(p, &ban.key) || inside(p, &ban.key));
            if there {
                best = Some(Object { fit: Fit::Place, ban: Some(ban), request: r.direct().next() });
            }
        }
    }
    best
}

fn fit(ban: &Target, request: &Target, same_verb: bool, adds: bool) -> Option<Fit> {
    if ban.others || request.others || opposite(ban, request) {
        return None;
    }
    let (extra_ban, extra_request) = differences(ban, request);
    let names = |extra: &[&str]| extra.iter().any(|q| looks_technical(q));
    let common = ban.quals.iter().any(|q| request.quals.contains(q));
    // «Le firme dei metodi» e «le firme delle classi»: ognuna precisa in un altro modo.
    let only = |x: &Target, y: &Target| x.quals.iter().any(|q| !y.quals.contains(q));
    if ban.key == request.key && !common && only(ban, request) && only(request, ban) {
        return None;
    }
    if ban.key == request.key || (ban.technical && request.technical && same_path(&ban.key, &request.key)) {
        if is_generic(&ban.key) {
            return match (ban.quals.is_empty(), request.quals.is_empty()) {
                (true, true) => same_verb.then_some(Fit::Same),
                (false, false) if common && extra_ban.is_empty() && extra_request.is_empty() => Some(Fit::Same),
                (false, false) if common && extra_ban.is_empty() => Some(Fit::Part),
                // «Non creare file» e «crea il file note.md»: il divieto è di tutti, ma «file» da
                // solo può voler dire altro.
                (true, false) if adds || same_verb => Some(Fit::Near),
                _ => None,
            };
        }
        return match (extra_ban.is_empty(), extra_request.is_empty()) {
            (true, true) => Some(Fit::Same),
            (true, false) => Some(Fit::Part),
            (false, true) => Some(Fit::Wider),
            (false, false) => (common && !(names(&extra_ban) && names(&extra_request))).then_some(Fit::Near),
        };
    }
    if ban.technical && inside(&request.key, &ban.key) {
        return Some(Fit::Part);
    }
    // «Le firme pubbliche» e «un parametro delle firme pubbliche»: una parte della cosa vietata.
    if request.quals.contains(&ban.key) && (!is_generic(&ban.key) || (common && extra_ban.is_empty())) {
        return Some(if extra_ban.is_empty() && is_part(&request.key) { Fit::Part } else { Fit::Near });
    }
    None
}

/// Nomi che sono un pezzo di quello che li segue: cambiare il campo di uno schema cambia lo schema.
/// La documentazione o i test di un'API invece non sono l'API.
fn is_part(key: &str) -> bool {
    matches!(
        key,
        "parametro" | "campo" | "nome" | "endpoint" | "colonna" | "chiave" | "tipo" | "valore" | "metodo" | "funzione" | "corpo"
            | "body" | "header" | "struttura" | "formato" | "riga" | "indice" | "costruttore" | "constructor" | "attributo"
            | "attribute" | "opzione" | "option" | "contenuto" | "content" | "sezione" | "firma" | "comportamento" | "proprietà"
            | "property" | "output" | "input" | "path" | "url" | "ordine" | "variabile"
    )
}

/// Precisazioni che ha solo una delle due, senza le parole generiche e il nome dell'altra.
fn differences<'a>(a: &'a Target, b: &'a Target) -> (Vec<&'a str>, Vec<&'a str>) {
    fn extra<'x>(x: &'x Target, y: &Target) -> Vec<&'x str> {
        x.quals.iter().filter(|q| !y.quals.contains(q) && **q != y.key && !is_generic(q)).map(String::as_str).collect()
    }
    (extra(a, b), extra(b, a))
}

/// Aggettivi e nomi che si escludono: pubblico e privato, richiesta e risposta, npm e cargo.
fn opposite(a: &Target, b: &Target) -> bool {
    const GROUPS: &[&[&str]] = &[
        &["pubblico", "privato", "interno"],
        &["interno", "esterno"],
        &["richiesta", "risposta"],
        &["lettura", "scrittura", "read", "write"],
        &["nuovo", "vecchio", "esistente", "legacy", "old"],
        &["unitario", "integrazione", "e2e", "end-to-end"],
        &["frontend", "backend"],
        &["client", "server"],
        &["utente", "admin", "amministratore"],
        &["npm", "pnpm", "yarn", "pip", "cargo", "nuget", "maven", "gem"],
        &["italiano", "inglese", "english", "italian"],
        &["primo", "secondo", "ultimo", "first", "second", "last"],
        &["get", "post", "put", "patch", "delete"],
        &["sviluppo", "produzione"],
        &["input", "output"],
        &["mobile", "desktop"],
    ];
    let all = |t: &'_ Target| t.quals.iter().chain(&t.soft).cloned().collect::<Vec<String>>();
    let (qa, qb) = (all(a), all(b));
    GROUPS.iter().any(|group| {
        let of = |q: &[String]| q.iter().filter(|q| group.contains(&q.as_str())).cloned().collect::<Vec<_>>();
        let (x, y) = (of(&qa), of(&qb));
        !x.is_empty() && !y.is_empty() && !x.iter().any(|q| y.contains(q))
    })
}

/// Nome proprio di codice: `parse_date`, `orders.rs`, `v2`.
fn looks_technical(word: &str) -> bool {
    word.contains(['_', '.', '/', ':']) || word.chars().any(|c| c.is_ascii_digit())
}

fn spans(prop: &Prop, target: Option<&Target>) -> Vec<Range<usize>> {
    let mut out: Vec<Range<usize>> = prop.clause.verb.iter().map(|v| v.range.clone()).collect();
    out.extend(target.filter(|t| !t.range.is_empty()).map(|t| t.range.clone()));
    out
}

/// Il contrasto dipende da una parola dubbia: una di quelle su cui si regge o, con `stance`, una
/// prima del verbo, dove stanno negazioni e permessi.
fn shaky(prop: &Prop, spans: &[Range<usize>], stance: bool) -> bool {
    let head = prop.clause.range.start..prop.clause.verb.as_ref().map_or(prop.clause.range.end, |v| v.range.end);
    prop.unsure.iter().any(|u| {
        let hits = |r: &Range<usize>| u.start < r.end && r.start < u.end;
        spans.iter().any(hits) || (stance && hits(&head))
    })
}

// ---- Cosa hanno in comune ----

fn shared(a: &Card, b: &Card) -> Shared {
    let target = a.targets.iter().any(|x| b.targets.iter().any(|y| touches(x, y)));
    if target {
        return Shared::Target;
    }
    let axis = a.facts.iter().any(|x| b.facts.iter().any(|y| x.axis == y.axis && (!cards::is_measure(&x.axis) || same_measure(a, b, &x.axis))));
    let concept = a.concepts.iter().any(|c| c.pairs() && b.concepts.contains(c));
    if axis || concept { Shared::Concept } else { Shared::Nothing }
}

/// Parlano della stessa cosa, abbastanza da chiederlo al modello.
fn touches(a: &Target, b: &Target) -> bool {
    if a.others || b.others || opposite(a, b) {
        return false;
    }
    let specific = |t: &Target| !is_generic(&t.key) || !t.quals.is_empty();
    if (a.key == b.key || same_path(&a.key, &b.key)) && specific(a) && specific(b) {
        let (x, y) = differences(a, b);
        return x.is_empty() || y.is_empty() || a.quals.iter().any(|q| b.quals.contains(q));
    }
    (!is_generic(&a.key) && b.quals.contains(&a.key)) || (!is_generic(&b.key) && a.quals.contains(&b.key))
}

/// Coppia che un modello può guardare anche senza niente in comune.
fn comparable((pa, a): Side, (pb, b): Side) -> bool {
    pa.unsure.is_empty() && pb.unsure.is_empty() && a.action != Action::Other && b.action != Action::Other && !one_sided(a, b)
}

fn one_sided(a: &Card, b: &Card) -> bool {
    only_first_limited(a, b) || only_first_limited(b, a)
}

/// Le due schede dicono la stessa cosa, senza differenze.
fn twin((pa, a): Side, (pb, b): Side) -> bool {
    let same_targets = |f: fn(&Target) -> bool| {
        let of = |c: &Card| {
            let mut keys: Vec<(String, Vec<String>, Vec<String>)> = c
                .targets
                .iter()
                .filter(|t| f(t))
                .map(|t| {
                    let (mut q, mut s) = (t.quals.clone(), t.soft.clone());
                    q.sort();
                    s.sort();
                    (t.key.clone(), q, s)
                })
                .collect();
            keys.sort();
            keys
        };
        of(a) == of(b)
    };
    let general = |c: &Card| !c.verb.as_deref().is_some_and(is_specific_change);
    let forbidden = matches!(a.stance, Stance::Forbids(Action::Mutate | Action::Add | Action::Remove));
    let verbs = a.verb == b.verb || (forbidden && a.action == b.action && general(a) && general(b));
    let facts = a.facts.len() == b.facts.len() && a.facts.iter().zip(&b.facts).all(|(x, y)| x.axis == y.axis && x.claim == y.claim);
    let open = |p: &Prop| !p.orphans.is_empty() || !p.unsure.is_empty() || p.links.iter().any(|l| l.antecedent.is_empty());
    a.stance == b.stance
        && a.stance != Stance::None
        && (a.force == Force::Allowed) == (b.force == Force::Allowed)
        && verbs
        && (a.verb.is_some() || a.ban)
        && !a.targets.is_empty()
        && same_targets(|t| t.direct)
        && same_targets(|t| !t.direct)
        && facts
        && a.env == b.env
        && a.places == b.places
        && a.role == b.role
        && same_limits(&a.limits, &b.limits)
        && a.leftover == b.leftover
        && !a.then
        && !b.then
        && !open(pa)
        && !open(pb)
}

// ---- Verdetti ----

#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    /// Visto dalle regole.
    Contrast(Clash),
    /// Visto solo dal modello.
    Seen,
    Repetition,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Verdict {
    pub a: usize,
    pub b: usize,
    pub kind: Kind,
    pub certain: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Outcome {
    pub verdicts: Vec<Verdict>,
    /// Qualche risposta deve ancora arrivare.
    pub pending: bool,
    /// Coppie chieste al modello.
    pub asked: usize,
}

/// Verdetto di ogni coppia. I contrasti certi delle regole non passano dal modello.
pub fn judge(pairs: &Pairs, first: (&[Prop], &[Card]), second: (&[Prop], &[Card]), judge: &dyn Judge, profile: &Profile) -> Outcome {
    let mut out = Outcome::default();
    let same_text = std::ptr::eq(first.0, second.0);
    let mut ask: Vec<(&Pair, bool)> = Vec::new();
    for pair in pairs.list.iter() {
        if let Status::Exempt(why) = pair.status {
            out.pending |= why == Exempt::Pending;
            continue;
        }
        match &pair.clash {
            Some((clash, Strength::Certain)) => {
                out.verdicts.push(Verdict { a: pair.a, b: pair.b, kind: Kind::Contrast(clash.clone()), certain: true });
            }
            _ if pair.twin => out.verdicts.push(Verdict { a: pair.a, b: pair.b, kind: Kind::Repetition, certain: false }),
            _ => ask.push((pair, false)),
        }
    }
    let wide: Vec<Pair> = pairs
        .wide
        .iter()
        .map(|(a, b)| Pair { a: *a, b: *b, status: Status::Candidate, clash: None, shared: Shared::Nothing, twin: false })
        .collect();
    // Se le coppie sono troppe, prima quelle che le regole trovano più sospette.
    ask.sort_by_key(|(p, _)| std::cmp::Reverse((p.clash.as_ref().map(|(_, s)| *s), p.shared)));
    ask.extend(wide.iter().map(|p| (p, true)));
    for (at, (pair, _)) in ask.iter().enumerate() {
        let (a, b) = ((&first.0[pair.a], &first.1[pair.a]), (&second.0[pair.b], &second.1[pair.b]));
        let advice = pair.clash.as_ref().filter(|(_, s)| *s == Strength::Advice).map(|(c, _)| c.clone());
        let mut push = |kind: Kind, certain: bool| out.verdicts.push(Verdict { a: pair.a, b: pair.b, kind, certain });
        let answer = if at < profile.max_pairs { judge.compare(&a.0.resolved, &b.0.resolved) } else { Answer::Missing };
        match answer {
            Answer::Ready(scores) => {
                out.asked += 1;
                if contrasts(&scores, pair, a, b, profile) {
                    let kind = pair.clash.as_ref().map_or(Kind::Seen, |(c, _)| Kind::Contrast(c.clone()));
                    push(kind, profile.level == Level::Decide);
                } else if let Some(clash) = advice {
                    push(Kind::Contrast(clash), false);
                } else if repeats(&scores, a.1, b.1, profile) && !(same_text && steps(pair, a.0, b.0)) {
                    push(Kind::Repetition, false);
                }
            }
            other => {
                if other == Answer::Pending {
                    out.asked += 1;
                    out.pending = true;
                }
                if let Some(clash) = advice {
                    out.verdicts.push(Verdict { a: pair.a, b: pair.b, kind: Kind::Contrast(clash), certain: false });
                }
            }
        }
    }
    out.verdicts.sort_by_key(|v| (v.a, v.b));
    out
}

/// Contrasto secondo il modello, con le soglie del profilo.
fn contrasts(s: &Judgement, pair: &Pair, (pa, a): Side, (pb, b): Side, profile: &Profile) -> bool {
    let t = &profile.thresholds;
    // Il modello legge tutta la frase: una parola dubbia può cambiarne il senso. E una regola che
    // vale solo in un caso non contrasta con quella generale.
    if !pa.unsure.is_empty() || !pb.unsure.is_empty() || (one_sided(a, b) && pair.clash.is_none()) {
        return false;
    }
    let forbids = |c: &Card| matches!(c.stance, Stance::Forbids(_));
    // Due divieti o due permessi vanno insieme.
    if pair.clash.is_none() && ((forbids(a) && forbids(b)) || (a.force == Force::Allowed && b.force == Force::Allowed)) {
        return false;
    }
    let (min, max, entails) = (s.min_contradiction(), s.max_contradiction(), s.max_entailment());
    let both = min >= t.contrast_both;
    let strict = |c: &Card| c.ban || c.force == Force::Must;
    let allowed = (strict(a) && b.force == Force::Allowed) || (strict(b) && a.force == Force::Allowed);
    let backed = pair.clash.is_some() || opposite_wishes(a, b);
    // Senza lo stesso bersaglio a un modello poco preciso serve anche un segno opposto.
    if pair.shared != Shared::Target && pair.clash.is_none() && profile.level == Level::Advise {
        return both && (forbids(a) != forbids(b) || a.exclusive || b.exclusive);
    }
    both || (allowed && max >= t.contrast_allowed)
        || (backed && max >= t.contrast_backed && entails < t.contrast_backed_entailment)
        || (max >= t.contrast_alone && entails < t.contrast_alone_entailment)
}

/// Una vieta e l'altra chiede lo stesso tipo di azione, oppure una vuole solo quello.
fn opposite_wishes(a: &Card, b: &Card) -> bool {
    let against = |c: &Card, r: &Card| match (c.stance, r.stance) {
        (Stance::Forbids(f), Stance::Wants(w)) => {
            f == w || matches!((f, w), (Action::Mutate, Action::Remove | Action::Add) | (Action::Add, Action::Mutate) | (Action::Use, Action::Add))
        }
        _ => false,
    };
    let puts = |c: &Card| matches!(c.action, Action::Add | Action::Emit);
    against(a, b) || against(b, a) || ((a.exclusive || b.exclusive) && (puts(a) || puts(b)))
}

/// Due passi dello stesso lavoro, con verbi diversi: nella stessa frase o legati da un pronome
/// («trova la causa e correggila»). Uno segue dall'altro, non lo ripete.
fn steps(pair: &Pair, a: &Prop, b: &Prop) -> bool {
    let verb = |p: &Prop| p.clause.verb.as_ref().map(|v| v.lemma.clone());
    let linked = b.links.iter().any(|l| l.to == pair.a) || a.links.iter().any(|l| l.to == pair.b);
    verb(a) != verb(b) && (linked || a.clause.sentence == b.clause.sentence)
}

fn repeats(s: &Judgement, a: &Card, b: &Card, profile: &Profile) -> bool {
    let t = &profile.thresholds;
    s.min_entailment() >= t.repetition
        && s.max_contradiction() < t.repetition_contrast
        && !one_sided(a, b)
        // Valori diversi sullo stesso asse sono due richieste, non una ripetuta.
        && a.facts.iter().all(|x| b.facts.iter().filter(|y| y.axis == x.axis).all(|y| y.claim == x.claim))
        && matches!((a.stance, b.stance), (Stance::Forbids(_), Stance::Forbids(_)) | (Stance::Wants(_), Stance::Wants(_)) | (Stance::None, _) | (_, Stance::None))
}
