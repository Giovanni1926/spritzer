//! Coppie di proposizioni da confrontare e loro verdetto.
//!
//! Prima le regole ([`candidates`], senza modello): scartano le coppie che non parlano della stessa
//! cosa, riconoscono quelle che non possono contrastare (ambienti, condizioni, luoghi diversi,
//! eccezioni) e trovano i contrasti certi. Poi il modello ([`judge`]) guarda quelle rimaste. Le
//! esenzioni valgono sempre, anche per un modello preciso. Nel dubbio non c'è contrasto.

use std::ops::Range;

use super::cards::{self, disagree, inside, is_generic, same_path, Card, Claim, Disagreement, Fact, Limit, Mode, Policy, Stance, Target};
use super::dev_lexicon::hands::{self, CAN_DO, ONLY_LOOK};
use super::dev_lexicon::work::FROZEN;
use super::dev_lexicon::presence::{self, How, Item};
use super::dev_lexicon::scene::{self, Relation};
use super::props::Prop;
use super::{Action, Answer, ClauseKind, ConditionKind, Force, Judge};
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
    let mut blocked = exempt(a, b);
    let mut clash = if blocked.is_none() { rule(a, b, same_text) } else { Ok(None) };
    if matches!(blocked, Some(Exempt::NotRequest | Exempt::Phase | Exempt::Condition)) {
        // Un'affermazione che vale come una regola, o due momenti che non si escludono.
        if let Some(found) = outside_exemption(a, b, blocked, same_text) {
            blocked = None;
            clash = Ok(Some(found));
        }
    }
    if same_text {
        let kept = std::mem::replace(&mut clash, Ok(None));
        clash = kept.map(|found| found.and_then(|f| temper(a, b, f)));
    }
    let shared = shared(a.1, b.1);
    // «Il framework deve essere Django»: detto come un fatto, ma un modello preciso lo confronta.
    let told = blocked == Some(Exempt::NotRequest) && (a.1.request || b.1.request) && apart(a, b).is_none();
    let nothing = shared == Shared::Nothing && matches!(clash, Ok(None));
    if nothing || told {
        if profile.breadth == Breadth::Wide && (blocked.is_none() || told) && comparable(a, b) {
            out.wide.push(at);
            return;
        }
        if nothing {
            return;
        }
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

/// Toglie o indebolisce i contrasti che stanno in un inciso o dentro una frase sola.
fn temper((pa, a): Side, (pb, b): Side, (clash, strength): (Clash, Strength)) -> Found {
    let together = pa.clause.sentence == pb.clause.sentence;
    match &clash {
        Clash::Values { a: fa, b: fb } | Clash::Caps { a: fa, b: fb } => {
            // «Usa questo formato, non quello»: si precisa, non ci si contraddice.
            if together && fa.policy != Policy::Measure || a.fragment && b.fragment {
                return None;
            }
            // «Ogni lunedì: ordini», «ogni venerdì: resi»: voci di un elenco. «Database: Postgres» no.
            let label = |p: &Prop| p.clause.text.contains(':') && p.clause.text.len() <= 40;
            let item = |p: &Prop, c: &Card, f: &Fact| c.verb.is_none() && !c.ban && !c.exclusive && !f.only && c.force == Force::Plain && !(label(p) && f.policy == Policy::Single);
            if item(pa, a, fa) && item(pb, b, fb) && !(label(pa) && label(pb)) {
                return None;
            }
            Some((clash, if a.fragment || b.fragment { strength.min(Strength::Advice) } else { strength }))
        }
        Clash::Opposed(_) => {
            // «Fallo tu, mai con uno script»: il verbo viene dalla prima.
            let borrowed = pb.clause.verb.as_ref().is_none_or(|v| v.range.start < pb.clause.range.start);
            (!(together && borrowed && a.verb == b.verb)).then_some((clash, strength))
        }
        Clash::Mode => Some((clash, strength)),
    }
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
    apart((pa, a), (pb, b))
}

/// Ambienti, ruoli, luoghi, casi o momenti diversi: le due frasi non si toccano.
fn apart((pa, a): Side, (pb, b): Side) -> Option<Exempt> {
    if a.exception || b.exception {
        return Some(Exempt::Exception);
    }
    if a.otherwise || b.otherwise {
        return Some(Exempt::Condition);
    }
    let envs = |p: &Prop, c: &Card| if p.clause.scope.envs.is_empty() { c.env.into_iter().collect() } else { p.clause.scope.envs.clone() };
    let (envs_a, envs_b) = (envs(pa, a), envs(pb, b));
    if !envs_a.is_empty() && !envs_b.is_empty() && !envs_a.iter().any(|e| envs_b.contains(e)) {
        return Some(Exempt::Environment);
    }
    if matches!((&a.role, &b.role), (Some(x), Some(y)) if x != y) {
        return Some(Exempt::Role);
    }
    // «Per i file piccoli», «per i file grandi».
    let size = |p: &Prop| cards::words(&p.clause.text).iter().take(4).find_map(|w| match w.text.as_str() {
        "piccolo" | "piccola" | "piccoli" | "piccole" | "small" => Some(false),
        "grande" | "grandi" | "grossi" | "grosse" | "large" | "big" => Some(true),
        _ => None,
    });
    if matches!((size(pa), size(pb)), (Some(x), Some(y)) if x != y) {
        return Some(Exempt::Condition);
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
    let (facts, aside) = facts_clash(a, b, same_text)?;
    if let Some((clash, strength @ Strength::Certain)) = facts {
        // Se è anche un divieto contro una richiesta, la nota può proporre l'eccezione da scrivere.
        let yes_no = matches!(&clash, Clash::Values { a, .. } if a.policy == Policy::Act);
        let banned = if yes_no { opposed(a, b, true, same_text).and_then(|o| o.map_or_else(|| opposed(b, a, false, same_text), |o| Ok(Some(o)))) } else { Ok(None) };
        return match banned {
            Err(Exempt::Unsure) => Err(Exempt::Unsure),
            Ok(Some((o, _))) => Ok(Some((Clash::Opposed(o), strength))),
            _ => Ok(Some((clash, strength))),
        };
    }
    let present = presence_clash(a, b, same_text);
    if let Some((_, Strength::Certain)) = &present {
        return Ok(present);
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
    if found.is_none() {
        if let Some(found) = path_clash(a, b).or_else(|| undone(a, b)) {
            return Ok(Some(found));
        }
    }
    if facts.is_some() {
        return Ok(facts);
    }
    if present.is_some() {
        return Ok(present);
    }
    if let (None, Some(why)) = (&found, aside) {
        return Err(why);
    }
    // «Non toccare il codice» e «correggi il bug»: forse due passi, forse no. Decide il modello.
    let changes = |c: &Card| !c.ban && matches!(c.stance, Stance::Wants(Action::Mutate | Action::Add | Action::Remove));
    if found.is_none() && !(b.1.then && same_text) && ((modes.0 == Mode::ReadOnly && changes(b.1)) || (modes.1 == Mode::ReadOnly && changes(a.1))) {
        return Ok(Some((Clash::Mode, Strength::Hint)));
    }
    Ok(found)
}

type Found = Option<(Clash, Strength)>;

/// Fatti sullo stesso asse che non vanno d'accordo. Con l'esenzione che ha tolto un contrasto,
/// quando i valori sono diversi ma parlano di cose diverse.
fn facts_clash((pa, a): Side, (pb, b): Side, same_text: bool) -> Result<(Found, Option<Exempt>), Exempt> {
    let mut best: Found = None;
    let mut aside = None;
    let mut seen: Vec<&str> = Vec::new();
    for fact in &a.claims {
        let axis = fact.axis.as_str();
        if seen.contains(&axis) {
            continue;
        }
        seen.push(axis);
        let left: Vec<&Fact> = a.claims.iter().filter(|f| f.axis == axis).collect();
        let right: Vec<&Fact> = b.claims.iter().filter(|f| f.axis == axis).collect();
        if right.is_empty() || (fact.policy == Policy::Measure && !same_measure(a, b, axis)) {
            continue;
        }
        let Some((fa, fb, how)) = axis_clash(&left, &right) else { continue };
        // Un permesso aggiunge un'alternativa: contrasta solo con chi la esclude.
        // «Facoltativo» è un permesso già nel valore.
        let values = matches!((&fa.claim, &fb.claim), (Claim::One(_), Claim::One(_))) && matches!(fact.policy, Policy::Single | Policy::Thing) && !matches!(axis, "obbligatorio" | "accesso");
        let only = |c: &Card, f: &Fact| c.exclusive || f.only;
        if values && ((a.force == Force::Allowed && !only(b, fb)) || (b.force == Force::Allowed && !only(a, fa))) {
            continue;
        }
        let strength = if fact.policy == Policy::Measure {
            // «Usa Node 18, poi passa a Node 22»: due momenti.
            let why = if one_sided(a, b) { Some(Exempt::Special) } else { (b.then && same_text).then_some(Exempt::Phase) };
            if why.is_some() {
                aside = aside.or(why);
                continue;
            }
            Strength::Certain
        } else {
            match weigh((a, fa), (b, fb), same_text) {
                Ok(strength) => strength,
                Err(why) => {
                    aside = aside.or(Some(why));
                    continue;
                }
            }
        };
        let head = matches!(fact.policy, Policy::Act | Policy::Work);
        if shaky(pa, std::slice::from_ref(&fa.range), head) || shaky(pb, std::slice::from_ref(&fb.range), head) {
            return Err(Exempt::Unsure);
        }
        let (a, b) = (fa.clone(), fb.clone());
        let (clash, strength) = match how {
            Disagreement::Incompatible => (Clash::Values { a, b }, strength),
            Disagreement::Caps => (Clash::Caps { a, b }, Strength::Advice),
        };
        if best.as_ref().is_none_or(|(_, s)| *s < strength) {
            best = Some((clash, strength));
        }
    }
    Ok((best, aside))
}

/// Una esclude quello che l'altra mette o usa: «niente emoji», «chiudi con un'emoji».
fn presence_clash((pa, a): Side, (pb, b): Side, same_text: bool) -> Found {
    let fact = |item: &Item, prop: &Prop, value: &str| {
        let text = &prop.clause.text;
        let at = item.range.start.saturating_sub(prop.clause.range.start)..item.range.end.saturating_sub(prop.clause.range.start);
        let shown = text.get(at).filter(|t| !t.is_empty()).unwrap_or(&item.key).to_string();
        Fact { policy: Policy::Act, ..Fact::new(format!("cosa:{}", item.key), Claim::One(value.into()), item.range.clone(), shown) }
    };
    // Un divieto con un posto o uno scopo suo («nel titolo», «per il layout») non dice altro.
    let elsewhere = |c: &Card, ban: &Item, o: &Card| {
        let own = |t: &&scene::Thing| t.role != scene::Role::Core && t.range != ban.range && !scene::is_container(&t.key);
        c.scene.things.iter().filter(own).any(|t| !o.scene.things.iter().any(|x| scene::akin(&x.key, &t.key)))
    };
    let mut best: Found = None;
    let against = |bans: &[Item], o: &'_ Card| if bans.iter().any(|i| i.how == How::Reserved) { o.asked.clone() } else { o.used.clone() };
    for ((c, bans), (o, uses)) in [((a, &a.banned), (b, against(&a.banned, b))), ((b, &b.banned), (a, against(&b.banned, a)))] {
        for (ban, used) in bans.iter().flat_map(|x| uses.iter().map(move |y| (x, y))) {
            if !presence::clash(ban, used) || elsewhere(c, ban, o) {
                continue;
            }
            let first = std::ptr::eq(c, a);
            let (fa, fb) = if first { (fact(ban, pa, "no"), fact(used, pb, "sì")) } else { (fact(used, pa, "sì"), fact(ban, pb, "no")) };
            if shaky(pa, std::slice::from_ref(&fa.range), true) || shaky(pb, std::slice::from_ref(&fb.range), true) {
                continue;
            }
            // «Deve funzionare senza JavaScript», «carica i dati con uno script JS».
            let tools = ban.how == How::Means && used.how != How::Object && super::lexicon::is_tech_name(&ban.key) && c.verb.is_some();
            let strength = match weigh((a, &fa), (b, &fb), same_text) {
                Ok(strength) => strength,
                Err(Exempt::Place | Exempt::Special) if tools && !c.limited() && !o.limited() => Strength::Advice,
                Err(_) => continue,
            };
            // «Senza connessione» parla di quel caso: serve la stessa cosa.
            let aside = ban.how == How::Means || used.range.is_empty();
            if aside && !tools && (c.verb.is_none() || o.verb.is_none() || !matches!(related(a, &fa, b, &fb), Relation::Same | Relation::Near)) {
                continue;
            }
            // «Senza grafici» dentro un'altra richiesta è un dettaglio di quella.
            let strength = if matches!(ban.how, How::Object | How::Reserved) && used.how == How::Object && used.besides.is_empty() { strength } else { Strength::Advice };
            if best.as_ref().is_none_or(|(_, s)| *s < strength) {
                best = Some((Clash::Values { a: fa, b: fb }, strength));
            }
        }
    }
    best
}

/// «Non toccare `docs/`» e «aggiorna `docs/guida.md`».
fn path_clash((pa, a): Side, (pb, b): Side) -> Found {
    let fact = |yes: bool, path: &hands::Path, prop: &Prop| {
        let at = path.range.start.saturating_sub(prop.clause.range.start)..path.range.end.saturating_sub(prop.clause.range.start);
        let shown = prop.clause.text.get(at).unwrap_or(&path.key).to_string();
        Fact { policy: Policy::Act, ..Fact::new(FROZEN, Claim::One(if yes { "sì" } else { "no" }.into()), path.range.clone(), shown) }
    };
    for (first, kept, changed) in [(true, &a.paths.0, &b.paths.1), (false, &b.paths.0, &a.paths.1)] {
        let Some((k, c)) = kept.iter().flat_map(|k| changed.iter().map(move |c| (k, c))).find(|(k, c)| hands::covers(k, c)) else { continue };
        let (fa, fb) = if first { (fact(false, k, pa), fact(true, c, pb)) } else { (fact(true, c, pa), fact(false, k, pb)) };
        if shaky(pa, std::slice::from_ref(&fa.range), true) || shaky(pb, std::slice::from_ref(&fb.range), true) || a.limited() != b.limited() {
            return None;
        }
        return Some((Clash::Values { a: fa, b: fb }, Strength::Certain));
    }
    None
}

/// «Rimuovi il logger» e «aggiungi il logger a tutte le funzioni»: fare e disfare la stessa cosa.
fn undone((pa, a): Side, (pb, b): Side) -> Found {
    let (gone, put) = match (a.stance, b.stance) {
        (Stance::Wants(Action::Remove), Stance::Wants(Action::Add)) => (a, b),
        (Stance::Wants(Action::Add), Stance::Wants(Action::Remove)) => (b, a),
        _ => return None,
    };
    let cased = |c: &Card| !c.limits.is_empty() || c.env.is_some() || c.role.is_some();
    if cased(a) || cased(b) || b.then || a.scene.others || b.scene.others {
        return None;
    }
    let renewed = |c: &Card| c.targets.iter().any(|t| t.soft.iter().chain(&t.quals).any(|s| matches!(cards::canon(s), "nuovo" | "vecchio" | "new" | "old" | "altro" | "another")));
    if renewed(a) || renewed(b) {
        return None;
    }
    let named = |t: &&Target| t.direct && !t.range.is_empty() && !is_generic(&t.key) && !t.others;
    for t in gone.targets.iter().filter(named) {
        // La cosa tolta è quella aggiunta, o il posto dove se ne aggiunge un'altra.
        let same = put.targets.iter().find(|x| x.key == t.key && !x.range.is_empty() && t.quals.iter().all(|q| x.quals.contains(q)) && (x.quals.len() == t.quals.len() || !x.direct));
        // «Aggiungi una ricerca alla barra» quando la barra va tolta.
        let host = put.scene.things.iter().find(|x| t.quals.is_empty() && x.role == scene::Role::Place && x.key == t.key && !x.range.is_empty());
        let Some(at) = same.map(|x| x.range.clone()).or_else(|| host.map(|x| x.range.clone())) else { continue };
        let elsewhere = |c: &Card, own: &Target| c.scene.things.iter().any(|y| y.role != scene::Role::Core && !y.range.is_empty() && !scene::akin(&y.key, &own.key));
        // «Togli il banner dalla home», «aggiungilo ai prezzi».
        if elsewhere(gone, t) || shaky(pa, &[], true) || shaky(pb, &[], true) {
            return None;
        }
        let fact = |yes: bool, at: &Range<usize>| Fact { policy: Policy::Act, ..Fact::new(format!("cosa:{}", t.key), Claim::One(if yes { "sì" } else { "no" }.into()), at.clone(), t.text.clone()) };
        let (fa, fb) = if std::ptr::eq(gone, a) { (fact(false, &t.range), fact(true, &at)) } else { (fact(true, &at), fact(false, &t.range)) };
        return Some((Clash::Values { a: fa, b: fb }, Strength::Advice));
    }
    None
}

/// Il fatto esclude qualcosa senza chiedere altro.
fn forbids(f: &Fact) -> bool {
    matches!(&f.claim, Claim::Not(_) | Claim::Nothing) || matches!(&f.claim, Claim::One(v) if v == "no" && matches!(f.policy, Policy::Act | Policy::Work))
}

/// Le due parlano della stessa cosa, per l'asse di `f`? Le parole che danno un valore a un asse
/// qualsiasi («con separatore punto e virgola») non sono la cosa.
pub fn related(a: &Card, f: &Fact, b: &Card, g: &Fact) -> Relation {
    let values = |c: &Card, own: &Fact| -> Vec<Range<usize>> {
        let values = c.claims.iter().filter(|x| x.axis == f.axis || matches!(x.policy, Policy::Single | Policy::Thing | Policy::State));
        let mut out = vec![own.range.start..own.loose.first().map_or(own.range.end, |l| l.start)];
        for x in values {
            let mut at = x.range.start;
            for hole in &x.loose {
                out.push(at..hole.start);
                at = hole.end;
            }
            out.push(at..x.range.end);
        }
        out
    };
    scene::relate(&a.scene, &values(a, f), &b.scene, &values(b, g), f.nouns)
}

/// Quanto conta un valore diverso, guardando di che cosa parlano le due e quando valgono.
fn weigh((a, fa): (&Card, &Fact), (b, fb): (&Card, &Fact), same_text: bool) -> Result<Strength, Exempt> {
    let absolute = |c: &Card, f: &Fact| (forbids(f) || c.exclusive || f.only) && !c.limited();
    let (abs_a, abs_b) = (absolute(a, fa), absolute(b, fb));
    // «Non committare ancora», «poi committa»: due momenti.
    if (forbids(fa) && a.for_now && !b.for_now) || (forbids(fb) && b.for_now && !a.for_now) {
        return Err(Exempt::Phase);
    }
    if b.then && same_text && !abs_a {
        return Err(Exempt::Phase);
    }
    // I test unitari sulle PR, tutti di notte.
    let (when_a, when_b) = (&a.scene.moments, &b.scene.moments);
    if !when_a.is_empty() && !when_b.is_empty() && !when_a.iter().any(|m| when_b.contains(m)) && matches!(fa.policy, Policy::Work | Policy::Act) {
        return Err(Exempt::Phase);
    }
    // «La domenica copia completa, gli altri giorni incrementale».
    if a.scene.others != b.scene.others {
        return Err(Exempt::Place);
    }
    // «Niente mock per le funzioni pure», «mock solo per il gateway».
    if fa.policy == Policy::Act {
        let aside = |c: &Card, f: &Fact| -> Vec<String> {
            let own = |t: &&scene::Thing| matches!(t.role, scene::Role::Purpose | scene::Role::Place) && !(t.range.start < f.range.end && f.range.start < t.range.end) && !f.nouns.contains(&t.key.as_str());
            c.scene.things.iter().filter(own).map(|t| t.key.clone()).collect()
        };
        let (x, y) = (aside(a, fa), aside(b, fb));
        if !x.is_empty() && !y.is_empty() && !x.iter().any(|k| y.iter().any(|l| scene::akin(k, l))) {
            return Err(Exempt::Place);
        }
    }
    if fa.policy == Policy::Listed && !(fa.only || fb.only) {
        return Err(Exempt::Special);
    }
    let relation = if fa.policy == Policy::Work { Relation::Same } else { related(a, fa, b, fb) };
    let wide = |c: &Card, f: &Fact| c.scene.wide || f.only || c.exclusive || forbids(f);
    // Una cosa in sola lettura non si aggiorna; senza sapere quale non si può dire.
    if fa.axis == FROZEN && a.env != b.env {
        return Err(Exempt::Environment);
    }
    if fa.axis == FROZEN {
        return if (relation != Relation::Opposite && scene::shares(&a.scene, &b.scene)) || scene::contains(&a.scene, &b.scene) { Ok(Strength::Advice) } else { Err(Exempt::Special) };
    }
    // «Fai solo un'analisi», «quando confermo implementa»: due momenti.
    if fa.axis == ONLY_LOOK && (!a.limits.is_empty() || !b.limits.is_empty() || b.then && same_text) {
        return Err(Exempt::Phase);
    }
    if fa.axis.starts_with(CAN_DO) {
        return if a.limited() || b.limited() { Err(Exempt::Special) } else { Ok(Strength::Advice) };
    }
    // «Traduci la guida in inglese», «lascia in italiano i nomi dei menu»: è l'eccezione.
    let part = |c: &Card, o: &Card| c.action == Action::Preserve && o.action != Action::Preserve && c.scene.things.iter().any(|t| t.role == scene::Role::Core);
    if fa.axis == "lingua" && (part(a, b) || part(b, a)) {
        return Err(Exempt::Place);
    }
    // «Rispondi in italiano», «i nomi delle variabili in inglese».
    let speaks = |c: &Card| matches!(c.verb.as_deref(), Some("rispondere" | "answer" | "respond" | "reply" | "spiegare" | "explain"));
    if fa.axis == "lingua" && speaks(a) != speaks(b) && !(fa.only || fb.only || a.scene.wide || b.scene.wide) && matches!(relation, Relation::Open(..)) {
        return Err(Exempt::Place);
    }
    if fa.axis == "perimetro:file" {
        return Ok(Strength::Certain);
    }
    let strength = match (fa.policy, relation) {
        (_, Relation::Opposite) => return Err(Exempt::Place),
        (_, Relation::Same) | (Policy::Work, _) => Strength::Certain,
        // Un divieto con un oggetto suo non dice niente degli altri.
        (Policy::Act, Relation::Open(open_a, open_b)) => {
            let general = if forbids(fa) { open_a } else { open_b };
            if general { Strength::Certain } else { return Err(Exempt::Special) }
        }
        (Policy::Single | Policy::Thing, Relation::Open(true, true)) => Strength::Certain,
        (_, Relation::Open(true, true)) => Strength::Advice,
        (policy, Relation::Open(open_a, _)) => {
            let ((open, fo), (named, fn_)) = if open_a { ((a, fa), (b, fb)) } else { ((b, fb), (a, fa)) };
            match (wide(open, fo), policy) {
                (true, Policy::Single) => Strength::Certain,
                (true, _) | (false, Policy::Single) => Strength::Advice,
                // «Kotlin per tutto il codice Android» e «scrivi la classe in Java».
                _ if named.scene.wide || fn_.only => Strength::Advice,
                _ => Strength::Advice,
            }
        }
        // «Aggiungi la cache al catalogo», «mai in cache il carrello».
        (Policy::State | Policy::Act, Relation::Where) => return Err(Exempt::Place),
        (_, Relation::Near | Relation::Where) => Strength::Advice,
        // «Fallo con CSS puro»: la cosa viene dalla frase prima, il divieto no.
        (Policy::Act, Relation::Apart) if forbids(fa) && a.scene.borrowed() || forbids(fb) && b.scene.borrowed() => Strength::Advice,
        (Policy::Single, Relation::Apart) if fa.only || fb.only => Strength::Advice,
        (Policy::Single, Relation::Apart) if (a.scene.wide && wide(a, fa)) || (b.scene.wide && wide(b, fb)) => Strength::Advice,
        (_, Relation::Apart) => return Err(Exempt::Place),
    };
    // «Quando si cancella un cliente», parlando di cancellazioni, non limita niente.
    let (free_a, free_b) = (without_topical(a, fa, b), without_topical(b, fb, a));
    let (a, b) = (free_a.as_ref().unwrap_or(a), free_b.as_ref().unwrap_or(b));
    match (only_first_limited(a, b), only_first_limited(b, a)) {
        (false, false) => Ok(strength),
        (true, true) => Err(Exempt::Special),
        (first, _) => {
            // `x` vale solo in certi casi, l'altra sempre.
            let (x, absolute, fx) = if first { (a, abs_b, fa) } else { (b, abs_a, fb) };
            // Con [`Fact::only`] il limite fa parte del valore: «aspetta 500 ms prima di rispondere».
            let fy = if first { fb } else { fa };
            // «Lavora su main», «apri una PR quando hai finito»: prima o poi succede comunque.
            if !absolute && fx.policy == Policy::Work && !forbids(fx) && !forbids(fy) && !x.limits.is_empty() && x.limits.iter().all(is_ordinary) && x.env.is_none() && x.role.is_none() && x.places.is_empty() {
                return Ok(Strength::Advice);
            }
            // «Nella dashboard niente librerie di grafici», «disegna il grafico con Chart.js».
            let only_there = x.env.is_none() && x.role.is_none() && x.limits.is_empty() && fx.policy == Policy::Single && forbids(fx) && !forbids(fy);
            // «Senza nessuna interazione»: non lascia casi fuori, neanche quello.
            let y = if first { b } else { a };
            if y.scene.absolute && matches!(fx.policy, Policy::State | Policy::Thing) && x.env.is_none() && x.role.is_none() {
                return Ok(Strength::Advice);
            }
            if !fx.only && !only_there && (!absolute || forbids(fx) || !matches!(fx.policy, Policy::Work | Policy::Act | Policy::Single)) {
                return Err(Exempt::Special);
            }
            let ordinary = x.env.is_none() && x.role.is_none() && x.places.is_empty() && x.limits.iter().all(is_ordinary);
            Ok(if ordinary { strength } else { Strength::Advice })
        }
    }
}

/// La scheda senza le condizioni che nominano solo quello di cui si parla.
fn without_topical(c: &Card, f: &Fact, other: &Card) -> Option<Card> {
    let topical = |l: &Limit| {
        !l.lemmas.is_empty()
            && l.lemmas.iter().all(|w| {
                let key = scene::event(w).unwrap_or(w);
                f.nouns.contains(&key) || other.scene.things.iter().any(|t| t.key == key) || c.scene.things.iter().any(|t| t.key == key)
            })
    };
    let limits: Vec<Limit> = c.limits.iter().filter(|l| l.negated || !topical(l)).cloned().collect();
    // «L'endpoint /reports è pubblico», «rifiuta le richieste a /reports»: il posto è la cosa.
    let places: Vec<String> = c.places.iter().filter(|p| !other.scene.things.iter().any(|t| scene::akin(&t.key, p))).cloned().collect();
    // I test end-to-end girano nell'ambiente di test: non è un caso particolare.
    let env = c.env.filter(|e| !(*e == "test" && f.nouns.contains(e)));
    (limits.len() < c.limits.len() || places.len() < c.places.len() || env != c.env).then(|| Card { limits, places, env, ..c.clone() })
}

/// Verbi che portano una cosa da com'è a come deve essere.
fn is_change(verb: &str) -> bool {
    matches!(
        verb,
        "rendere" | "impostare" | "mettere" | "portare" | "passare" | "fare" | "cambiare" | "aggiornare" | "migrare" | "convertire" | "make" | "set" | "switch"
            | "turn" | "move" | "bring" | "change" | "update" | "migrate" | "convert" | "salvare" | "save" | "store" | "abilitare" | "disabilitare" | "attivare"
            | "disattivare" | "enable" | "disable" | "volere" | "want"
    )
}

/// Prima o poi succede sempre: «quando i test passano», «alla fine», «dopo ogni modifica».
fn is_ordinary(limit: &Limit) -> bool {
    const USUAL: &[&str] = &[
        "test", "passare", "verde", "finire", "fine", "completare", "terminare", "funzionare", "pronto", "ogni", "modifica", "pass", "green", "finish", "done",
        "complete", "ready", "work", "end", "ci", "build", "every", "change", "task", "lavoro", "suite", "tutto", "compilare", "compile", "step", "passo",
    ];
    if limit.negated {
        return false;
    }
    matches!(limit.kind, ConditionKind::Before | ConditionKind::After) || limit.lemmas.iter().any(|l| USUAL.contains(&l.as_str()))
}

/// Contrasti che valgono anche fra coppie di solito esenti.
fn outside_exemption(a: Side, b: Side, why: Option<Exempt>, same_text: bool) -> Found {
    let (ca, cb) = (a.1, b.1);
    let reserved = |c: &Card| c.banned.iter().any(|i| i.how == How::Reserved);
    if why == Some(Exempt::NotRequest) && (reserved(ca) || reserved(cb)) {
        if let Some(found) = presence_clash(a, b, same_text) {
            return Some(found);
        }
    }
    let question = |s: Side| s.0.clause.kind == ClauseKind::Question;
    if question(a) || question(b) || ca.exception || cb.exception || ca.otherwise || cb.otherwise {
        return None;
    }
    let (Some((clash @ Clash::Values { .. }, strength)), _) = (match why {
        // «Non fare il merge finché non approvo», «appena la CI è verde fai il merge»: la prima
        // vieta quello che l'altra fa senza aspettare.
        Some(Exempt::Phase | Exempt::Condition) => {
            let waits = |c: &Card| !c.limits.is_empty() && c.limits.iter().all(|l| l.kind == ConditionKind::Before);
            let meets = ca.limits.iter().any(|x| cb.limits.iter().any(|y| x.lemmas.iter().any(|l| y.lemmas.contains(l))));
            let (free_a, free_b) = (Card { limits: Vec::new(), ..ca.clone() }, Card { limits: Vec::new(), ..cb.clone() });
            let found = facts_clash((a.0, &free_a), (b.0, &free_b), same_text).ok()?;
            let Some((Clash::Values { a: fa, b: fb }, _)) = &found.0 else { return None };
            let held = |f: &Fact, c: &Card, o: &Card| forbids(f) && f.policy == Policy::Act && waits(c) && !waits(o);
            if meets || ca.env != cb.env || !(held(fa, ca, cb) || held(fb, cb, ca)) {
                return None;
            }
            found
        }
        _ => {
            if matches!((ca.env, cb.env), (Some(x), Some(y)) if x != y) || (!ca.limits.is_empty() && !cb.limits.is_empty()) {
                return None;
            }
            facts_clash(a, b, same_text).ok()?
        }
    }) else {
        return None;
    };
    if why != Some(Exempt::NotRequest) {
        return Some((clash, strength));
    }
    let Clash::Values { a: fa, b: fb } = &clash else { return None };
    let holds = |c: &Card, f: &Fact| c.request || f.firm;
    if holds(ca, fa) && holds(cb, fb) {
        return Some((clash, strength));
    }
    // «Le password sono in MD5. Usa bcrypt»: la prima dice com'è adesso, la seconda come deve
    // diventare.
    let changes = matches!(cb.action, Action::Add | Action::Mutate | Action::Remove) || cb.verb.as_deref().is_some_and(is_change);
    let one_choice = matches!(fa.policy, Policy::Single | Policy::Act | Policy::Work);
    let kept = holds(ca, fa) || !(changes || !one_choice && cb.action == Action::Use);
    let shared = strength == Strength::Certain || matches!(fa.policy, Policy::Act | Policy::Work) || matches!(related(ca, fa, cb, fb), Relation::Same | Relation::Near);
    (kept && shared).then_some((clash, Strength::Advice))
}

/// Più valori sullo stesso asse nella stessa proposizione sono un elenco («Node 18 e Node 22»):
/// contrastano solo se nessuno va bene all'altra.
fn axis_clash<'a>(left: &[&'a Fact], right: &[&'a Fact]) -> Option<(&'a Fact, &'a Fact, Disagreement)> {
    // Anche «Node 18 e Node 22» sono un elenco, benché scritti come intervalli.
    let listed = |f: &Fact| match f.claim {
        Claim::One(_) => true,
        Claim::Span { min, max, cap } => f.policy != Policy::Measure && !cap && max.is_finite() && min > 0.0,
        _ => false,
    };
    let ones = |facts: &[&'a Fact]| facts.iter().copied().filter(|f| listed(f)).collect::<Vec<_>>();
    let (a, b) = (ones(left), ones(right));
    if !a.is_empty() && !b.is_empty() && a.iter().all(|x| b.iter().all(|y| disagree(&x.claim, &y.claim).is_some())) {
        return Some((a[0], b[0], Disagreement::Incompatible));
    }
    let mut caps = None;
    for x in left {
        for y in right {
            if listed(x) && listed(y) {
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
    let forbidden = match c.stance {
        Stance::Forbids(forbidden) => forbidden,
        // «Tieni la v1 funzionante»: non la si toglie.
        Stance::None if c.action == Action::Preserve && c.force != Force::Allowed => Action::Remove,
        _ => return Ok(None),
    };
    let Stance::Wants(wanted) = r.stance else { return Ok(None) };
    if !reaches(c, forbidden, r, wanted) {
        return Ok(None);
    }
    let Some(found) = same_object(c, forbidden, r) else { return Ok(None) };
    let narrower = matches!(found.fit, Fit::Part | Fit::Place);
    // Un divieto che vale solo in certi casi è l'eccezione di una richiesta generale.
    // «Lascia il vecchio crontab finché non confrontiamo», «togli le voci del crontab»: aspettare
    // vieta di farlo subito.
    let waits = c.action == Action::Preserve && !c.limits.is_empty() && c.limits.iter().all(|l| l.kind == ConditionKind::Before) && !r.limited() && !r.then && c.env.is_none() && c.role.is_none() && c.places.is_empty();
    if only_first_limited(c, r) && !waits || (found.fit == Fit::Wider && !first) || !complements_meet(c, r) {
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
    // «Non scrivere niente», «scrivi il riepilogo»: il primo di solito parla di altro.
    let bare = c.targets.is_empty() && !r.targets.is_empty() && forbidden != Action::Deliver;
    // Un pronome di qualche frase dopo può riferirsi ad altro.
    let far = found.request.is_some_and(|t| t.range.is_empty()) && pc.clause.sentence.abs_diff(pr.clause.sentence) > 1;
    let strength = if found.fit == Fit::Near || r.conditional() {
        Strength::Hint
    } else if bare || far || waits {
        Strength::Advice
    } else {
        Strength::Certain
    };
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
    let state = |t: &Target| matches!(t.key.as_str(), "working" | "running" | "available" | "functional" | "funzionante" | "attivo" | "alive" | "stable");
    let mut others = c.targets.iter().filter(|t| !t.direct && !state(t) && (!is_generic(&t.key) || !t.quals.is_empty())).peekable();
    // «La tabella movimenti» e «movimenti».
    let named = |t: &Target, x: &Target| is_generic(&t.key) | matches!(t.key.as_str(), "tabella" | "servizio" | "endpoint") && t.quals.contains(&x.key);
    others.peek().is_none() || c.scene.wide || others.any(|t| r.targets.iter().any(|x| same_thing(t, x) || named(t, x) || named(x, t)) || r.places.iter().any(|p| same_path(p, &t.key)))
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
    // «I file in `migrations/`»: il nome è generico, il posto no.
    let same_place = !c.places.is_empty() && !r.places.is_empty() && places_meet(&c.places, &r.places);
    let same_verb = c.verb.is_some() && c.verb == r.verb;
    // «Non committare» e «committa le modifiche»: il divieto vale per qualunque oggetto.
    if c.targets.is_empty() {
        let support = matches!(c.verb.as_deref(), None | Some("fare" | "essere" | "avere" | "usare" | "potere" | "do" | "be" | "have" | "make" | "use"));
        let bare = same_verb && !support && c.leftover.is_empty() && c.claims.is_empty();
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
            if let Some(fit) = fit(ban, request, same_verb || same_place && ban.key == request.key, forbidden == Action::Add) {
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
    // «Tieni l'API v1», «rimuovi gli endpoint v1».
    let api = |t: &Target| matches!(t.key.as_str(), "api" | "endpoint");
    if api(ban) && api(request) && common {
        return Some(Fit::Same);
    }
    // «Non riavviare il database», «riavvia Postgres».
    let family = std::iter::once(&ban.key).chain(&ban.quals).any(|w| kind_of(&request.key) == Some(w.as_str()));
    if family && (ban.quals.is_empty() || is_generic(&ban.key) || matches!(ban.key.as_str(), "server" | "servizio" | "dipendenza")) {
        return Some(Fit::Part);
    }
    // «Le firme pubbliche» e «un parametro delle firme pubbliche»: una parte della cosa vietata.
    if request.quals.contains(&ban.key) && (!is_generic(&ban.key) || (common && extra_ban.is_empty())) {
        return Some(if extra_ban.is_empty() && is_part(&request.key) { Fit::Part } else { Fit::Near });
    }
    None
}

/// Di che specie è una cosa col nome proprio.
fn kind_of(name: &str) -> Option<&'static str> {
    Some(match name {
        "postgres" | "mysql" | "mariadb" | "sqlite" | "mongodb" | "oracle" | "redis" | "mssql" | "sqlserver" | "cassandra" | "elasticsearch" => "database",
        "react" | "vue" | "angular" | "svelte" | "django" | "rails" | "laravel" | "spring" | "express" => "framework",
        "nginx" | "apache" | "caddy" | "traefik" | "haproxy" => "proxy",
        "email" | "telefono" | "indirizzo" | "cognome" | "iban" => "personale",
        "docker" | "podman" => "contenitore",
        "eslint" | "clippy" | "ruff" | "pylint" | "flake8" | "stylelint" => "linter",
        "prettier" | "rustfmt" | "black" | "biome" => "formatter",
        "webpack" | "vite" | "rollup" | "esbuild" => "bundler",
        _ => return None,
    })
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
    let all = |t: &'_ Target| t.quals.iter().chain(&t.soft).cloned().collect::<Vec<String>>();
    let (qa, qb) = (all(a), all(b));
    scene::excluded(&qa, &qb)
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
    let axis = a.claims.iter().any(|x| {
        b.claims.iter().any(|y| {
            let same = || match x.policy {
                Policy::Measure => !cards::is_measure(&x.axis) || same_measure(a, b, &x.axis),
                Policy::Work => true,
                _ => !matches!(related(a, x, b, y), Relation::Apart | Relation::Opposite),
            };
            x.axis == y.axis && !(x.implied || y.implied) && same()
        })
    });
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
fn comparable((pa, _): Side, (pb, _): Side) -> bool {
    pa.unsure.is_empty() && pb.unsure.is_empty()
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
    let facts = a.claims.len() == b.claims.len() && a.claims.iter().zip(&b.claims).all(|(x, y)| x.axis == y.axis && x.claim == y.claim);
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
                // «Leggi il file», «non modificarlo»: due passi, se le regole non dicono altro.
                let steps = same_text && steps(pair, a.0, b.0);
                let by_model = !matches!(pair.clash, Some((_, Strength::Advice)));
                if !(steps && by_model) && contrasts(&scores, pair, a, b, profile) {
                    let kind = pair.clash.as_ref().map_or(Kind::Seen, |(c, _)| Kind::Contrast(c.clone()));
                    push(kind, profile.level == Level::Decide);
                } else if let Some(clash) = advice {
                    push(Kind::Contrast(clash), false);
                } else if repeats(&scores, a.1, b.1, profile) && !steps {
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
    // Un modello che guarda tutte le coppie è abbastanza preciso da non volere conferme dalle regole.
    let trusted = profile.breadth == Breadth::Wide;
    // Il modello legge tutta la frase: una parola dubbia può cambiarne il senso. E una regola che
    // vale solo in un caso non contrasta con quella generale.
    if !pa.unsure.is_empty() || !pb.unsure.is_empty() || (!trusted && one_sided(a, b) && pair.clash.is_none()) {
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
    if pair.shared != Shared::Target && pair.clash.is_none() && !trusted && profile.level == Level::Advise {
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
/// («trova la causa e correggila»). Uno segue dall'altro: non lo ripete e non lo smentisce.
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
        && a.claims.iter().all(|x| b.claims.iter().filter(|y| y.axis == x.axis).all(|y| y.claim == x.claim))
        && matches!((a.stance, b.stance), (Stance::Forbids(_), Stance::Forbids(_)) | (Stance::Wants(_), Stance::Wants(_)) | (Stance::None, _) | (_, Stance::None))
}
