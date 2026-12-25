//! Lettura di una proposizione: verbo, oggetto, forza, luogo e pronomi.

use std::ops::Range;

use crate::entity::i18n::Lang;

use super::super::lexicon::{self, Forms};
use super::super::{Action, Clause, ClauseKind, Force, Gender, Number, Pronoun, Verb};
use super::reader::*;
use super::words::{Class, Gov, bare_environment, environments};

/// Quello che si sa di una proposizione mentre la si legge.
#[derive(Default)]
pub(super) struct Draft {
    pub(super) clause: Clause,
    /// Ambienti nominati: se sono più d'uno non ne vale nessuno.
    pub(super) envs: Vec<&'static str>,
    /// L'ambiente viene prima del verbo, e vale anche per le richieste coordinate.
    pub(super) front: bool,
    /// `non`, `mai`, `senza`: non il divieto detto dalla formula.
    pub(super) neg: bool,
    pub(super) governor: Option<Gov>,
    pub(super) always: bool,
    /// Racconta un fatto.
    pub(super) told: bool,
    /// Il verbo è un imperativo.
    pub(super) ordered: bool,
    /// Il pronome è il soggetto (`it should return null`), non l'oggetto.
    pub(super) agent: bool,
    /// Luogo messo davanti al verbo: `nel backend usa Rust`.
    pub(super) placed: Option<String>,
}

impl Draft {
    pub(super) fn govern(&mut self, g: Gov) {
        self.governor = match (self.governor, g) {
            (Some(old), Gov::Wrap | Gov::Polite) if old != Gov::Wrap => Some(old),
            _ => Some(g),
        };
    }

    /// Negazione e forza, da formule e avverbi.
    pub(super) fn settle(&mut self, question: bool) {
        let c = &mut self.clause;
        c.by_user &= !question;
        if c.by_user {
            (c.kind, c.negated, c.force) = (ClauseKind::Request, true, Force::Ban);
            return;
        }
        let request = self.governor.is_some() || self.ordered && !question;
        c.kind = if question && !(self.governor.is_some_and(|g| matches!(g, Gov::May | Gov::Polite)) || self.ordered) {
            ClauseKind::Question
        } else if self.told && !request {
            ClauseKind::Statement
        } else {
            ClauseKind::Request
        };
        // `non è vietato`.
        if self.governor == Some(Gov::Ban) && self.neg {
            self.governor = Some(Gov::May);
            self.neg = false;
        }
        c.negated = match self.governor {
            Some(Gov::Ban) => true,
            Some(Gov::Weak) => true,
            _ => self.neg,
        };
        c.force = match self.governor {
            _ if c.kind != ClauseKind::Request => Force::Plain,
            Some(Gov::Weak) => Force::Allowed,
            _ if c.negated => Force::Ban,
            Some(Gov::May) if question => Force::Plain,
            Some(Gov::Must | Gov::WrapMust) => Force::Must,
            _ if self.always => Force::Must,
            Some(Gov::May) => Force::Allowed,
            _ => c.force,
        };
    }
}

/// Preposizioni di luogo; quelle di arrivo valgono con chi aggiunge, quelle di origine con chi toglie.
pub(super) const PLACES: &str = "in nel nello nella nell' nei negli nelle su sul sullo sulla sull' sui sugli sulle \
     dentro presso sotto on within inside into under at";
pub(super) const PLACES_TO: &str = "a ad al allo alla all' ai agli alle to";
pub(super) const PLACES_FROM: &str = "da dal dallo dalla dall' dai dagli dalle from";
/// `i nomi vanno in inglese`.
const STYLES: &str = "inglese italiano maiuscolo minuscolo camelCase snake_case PascalCase kebab-case";
/// Negazioni che raccontano: `doesn't work`.
pub(super) const TOLD_NEGATIONS: &str =
    "doesn't didn't isn't aren't wasn't weren't won't haven't hasn't hadn't couldn't wouldn't";
/// Predicati che vietano, permettono, obbligano: `è vietato`, `is not allowed`.
pub(super) const PREDICATES: &[(Gov, &str)] = &[
    (Gov::Ban, "vietato vietata vietati vietate proibito proibita proibiti proibite forbidden prohibited banned"),
    (
        Gov::May,
        "consentito consentita consentiti consentite permesso permessa permessi permesse ammesso ammessa ammessi \
         ammesse allowed permitted optional opzionale opzionali facoltativo",
    ),
    (
        Gov::Must,
        "obbligatorio obbligatoria obbligatori obbligatorie necessario necessaria necessari necessarie richiesto \
         richiesta richiesti richieste required mandatory needed",
    ),
];
/// Ultime parole delle formule che dicono di cosa c'è bisogno: dopo viene un nome.
const NEEDS: &str = "serve servono servirebbe servirebbero occorre occorrono richiede richiedono vogliono vuole need \
     needs require bisogno di for";
/// Verbi che nella forma impersonale danno una regola: `si usano i tab`, `si lavora su main`.
const RULES: &str = "aggiungere committare documentare formattare lavorare mergiare modificare nominare pushare \
     scrivere testare toccare usare utilizzare";
/// Verbi che non dicono l'azione, detta dal nome: `il deploy lo faccio io`, `I'll handle the merge`.
const HANDLING: &str = "fare pensare occupare gestire lasciare do handle manage take deal leave care";

/// Nome del mestiere, non una parola comune: `unwrap`, `any`.
fn is_jargon(lemma: &str, lang: Lang) -> bool {
    match lang {
        Lang::It => !lexicon::knows_italian(lemma),
        Lang::En => within("any eval expect goto inheritance panic unsafe unwrap var globals", lemma),
    }
}

impl Reader<'_> {
    pub(super) fn negate(&self, d: &mut Draft, w: &Word) {
        if d.governor == Some(Gov::May) && !d.neg {
            // `puoi non aggiungere test`.
            d.governor = Some(Gov::Weak);
        } else {
            d.neg = true;
        }
        d.told |= within(TOLD_NEGATIONS, &w.text) && d.governor.is_none();
    }

    /// Vero se `solo` in `k` limita l'oggetto (`usa solo Zod`), non il quando o il dove.
    pub(super) fn limits_object(&self, t: &[usize], k: usize) -> bool {
        let after = self
            .class(t, k + 1)
            .is_some_and(|c| !matches!(c, Class::Prep | Class::Di | Class::Punct | Class::Ask | Class::Rel));
        let before = k.checked_sub(1).and_then(|p| self.class(t, p));
        after
            && t.get(k + 1).is_some_and(|n| *n == t[k] + 1)
            && !matches!(before, Some(Class::Det | Class::Clitic | Class::Neg))
    }

    pub(super) fn pronoun(&self, d: &mut Draft, w: &Word) {
        let (gender, number) = match w.text.as_str() {
            "it" => (Gender::Unknown, Number::Sing),
            "them" => (Gender::Unknown, Number::Plur),
            "l'" => (Gender::Unknown, Number::Sing),
            "li" => (Gender::Masc, Number::Plur),
            word => determiner_agreement(word),
        };
        d.clause.pronouns.push(Pronoun { form: w.text.clone(), range: w.range.clone(), gender, number });
    }

    /// Verbo di una frase in cui chi scrive dice che ci pensa lui: `i test li scrivo io`, `ci penso io`,
    /// `I'll do it myself`, `leave the deploy to me`.
    fn user_does(&self, t: &[usize]) -> Option<usize> {
        let text = |k: usize| self.at(t, k).map_or("", |w| w.text.as_str());
        let says = |word: &str| (0..t.len()).find(|k| text(*k) == word);
        let asks = |c: Class| matches!(c, Class::Neg | Class::Never | Class::Ask | Class::Rel);
        if (0..t.len()).any(|k| self.class(t, k).is_some_and(asks)) {
            return None;
        }
        if let Some(io) = says("io").filter(|io| *io > 0) {
            let mine = |w: &Word| {
                w.class == Class::Content && (w.has(Forms::FIRST) || w.has(Forms::FUTURE) && w.text.ends_with('ò'))
            };
            return (0..io).rev().find(|k| self.at(t, *k).is_some_and(mine));
        }
        // `lascia a me il deploy`, `leave it to me`.
        if says("me").is_some_and(|k| k > 0 && matches!(text(k - 1), "a" | "to")) {
            let left = |k: &usize| self.order(t, *k).is_some_and(|o| matches!(o.lemma.as_str(), "lasciare" | "leave"));
            return (0..t.len()).find(left);
        }
        let i = says("i")?;
        let own = says("myself").is_some();
        let mut v = i + 1;
        let will = matches!(text(v), "'ll" | "will" | "'m" | "am");
        while matches!(text(v), "'ll" | "will" | "am" | "'m" | "going" | "to" | "prefer" | "'d" | "rather") {
            v += 1;
        }
        let base = text(v) == "do" || self.at(t, v).is_some_and(|w| w.english_has(Forms::IMPERATIVE));
        let handled = match text(v) {
            "handle" | "manage" => true,
            "take" => text(v + 1) == "care",
            "deal" => text(v + 1) == "with",
            "do" => matches!(text(v + 1), "it" | "that" | "this" | "them"),
            _ => false,
        };
        (base && (own || will && handled)).then_some(v)
    }

    /// Proposizione in cui ci pensa chi scrive: il verbo è quello del nome d'azione, se c'è.
    fn user_draft(&self, t: &[usize]) -> Option<Draft> {
        let v = self.user_does(t)?;
        let word = self.at(t, v)?;
        let (lemma, lang) = if self.lang == Lang::En || word.verbs.is_empty() {
            (word.english.as_ref().map_or(word.text.clone(), |e| e.lemma.clone()), Lang::En)
        } else {
            (best(&word.verbs, Forms::FIRST.with(Forms::FUTURE).with(Forms::IMPERATIVE))?, Lang::It)
        };
        let mut d = Draft::default();
        d.clause.by_user = true;
        let mut k = 0;
        while let Some(w) = self.at(t, k) {
            if let Some((len, env)) = self.phrase(environments(), t, k) {
                d.envs.push(env);
                k += len;
                continue;
            }
            let linked = matches!(w.class, Class::Prep | Class::Di);
            // `I'm going to deploy it`: fra il soggetto e il verbo non ci sono oggetti.
            let subject =
                self.lang == Lang::En && k < v && (0..=k).any(|j| self.at(t, j).is_some_and(|w| w.text == "i"));
            if subject || k == v || k == v + 1 && w.text == "care" {
                k += 1;
                continue;
            }
            // `le lancio io`: `le` è un pronome, non l'articolo di un nome.
            let apart = |g: &Group| k > v || g.next <= v;
            let Some(g) = self.group(t, k + usize::from(linked)).filter(apart) else {
                if matches!(w.class, Class::Clitic | Class::Object)
                    && !matches!(w.text.as_str(), "mi" | "ti" | "ci" | "vi" | "si" | "ne")
                {
                    self.pronoun(&mut d, w);
                }
                k += 1;
                continue;
            };
            k = g.next;
            // `al merge ci penso io`, `del deploy me ne occupo io`.
            let object =
                !linked || w.class == Class::Di || within(PLACES_TO, &w.text) || matches!(w.text.as_str(), "with");
            if object && d.clause.targets.is_empty() {
                d.clause.targets.push(g.term);
            } else {
                self.locate(&mut d, &w.text, &g, Action::Other);
            }
        }
        let vague = within(HANDLING, &lemma);
        // `lo faccio io`: `lo` è quello che si è appena detto, non un nome.
        if !d.clause.targets.is_empty() || vague {
            d.clause
                .pronouns
                .retain(|p| d.clause.targets.is_empty() && matches!(p.form.as_str(), "li" | "le" | "la" | "them"));
        }
        let event = d.clause.targets.first().filter(|_| vague).and_then(|g| lexicon::event_verb(&g.lemma, self.lang));
        let (lemma, lang) = event.map_or((lemma, lang), |verb| (verb.to_string(), self.lang));
        let action = lexicon::action_of(&lemma, lang);
        d.clause.verb = Some(Verb { lemma, range: word.range.clone(), action });
        Some(d)
    }

    /// Proposizione che riprende il verbo di prima con un altro luogo: `nel frontend React`, `SQLite
    /// nei test`.
    fn elsewhere(&self, t: &[usize], last: &Draft) -> Option<Draft> {
        last.clause.verb.as_ref()?;
        let mut d = Draft { neg: last.neg, governor: last.governor, ..Draft::default() };
        d.clause.exclusive = false;
        let joined = t.first().is_some_and(|i| *i > 0 && matches!(self.words[i - 1].class, Class::And | Class::Punct));
        let there = last.placed.is_some() && self.phrase(environments(), t, 0).is_none();
        let action = last.clause.verb.as_ref().map_or(Action::Other, |v| v.action);
        if let Some(from) = self.place_end(t, 0).filter(|end| there && *end < t.len()) {
            let g = self.group(&t[..from], 1)?;
            self.locate(&mut d, "in", &g, action);
            d.placed = Some(g.term.lemma);
            self.complements(t, from, &mut d, action);
        } else if joined
            && (!last.envs.is_empty() || !last.clause.scope.places.is_empty())
            && self.object_there(t, 0) == Some(t.len())
        {
            self.complements(t, 0, &mut d, action);
        } else {
            return None;
        }
        d.clause.verb = last.clause.verb.clone();
        (!d.clause.targets.is_empty()).then_some(d)
    }

    /// Legge la proposizione nelle parole `t`; `last` è quella prima, per i verbi sottintesi.
    pub(super) fn draft(&self, t: &[usize], last: Option<&Draft>) -> Draft {
        use Class::{
            Adverb, All, Always, And, Ask, Aux, But, Clitic, Content, Demo, Det, Di, May, Neg, Never, NoDet, Object,
            Only, Or, Possessive, Prep, Punct, Rel, Subject, Then,
        };
        if let Some(d) = self.user_draft(t).or_else(|| last.and_then(|last| self.elsewhere(t, last))) {
            return d;
        }
        let mut d = Draft::default();
        if let Some(from) = self.bare_ban(t) {
            self.complements(t, from, &mut d, Action::Other);
            d.neg = true;
            return d;
        }
        let mut subject: Option<Group> = None;
        let mut verb: Option<(Order, usize)> = None;
        let (mut body, mut k, mut k_predicate) = (None, 0, 0);
        let (mut aux, mut passive, mut someone, mut gerund, mut predicate) = (false, false, false, false, false);
        // Prima parola dopo `le funzioni private non servono`, e la formula di un divieto (`evita`).
        let (mut needs, mut formula) = (None, None);
        // `come si usa Zod?`: non è un ordine.
        let asking = self.text.trim_end().ends_with('?');
        while let Some(w) = self.at(t, k) {
            // `non più di due dipendenze`: `non` è del numero.
            if let Some(number) = self.more_than(t, k).filter(|_| matches!(w.class, Neg | NoDet)) {
                body.get_or_insert(k);
                k = number;
                continue;
            }
            if let Some((len, g)) = self.governor(t, k) {
                // `I can't compile the project`: racconta, non vieta.
                let mine =
                    self.at(t, k.saturating_sub(1)).is_some_and(|w| k > 0 && matches!(w.text.as_str(), "i" | "io"));
                if g == Gov::Tell || mine {
                    d.neg |= g == Gov::Ban;
                    (d.told, someone) = (true, true);
                    k += len;
                    continue;
                }
                d.govern(g);
                let closing = self.at(t, k + len - 1).map_or("", |w| w.text.as_str());
                gerund = matches!(
                    closing,
                    "avoid"
                        | "avoiding"
                        | "stop"
                        | "from"
                        | "about"
                        | "bother"
                        | "evita"
                        | "evitate"
                        | "evitare"
                        | "evitando"
                );
                if gerund {
                    formula = Some(k);
                }
                k += len;
                if within(NEEDS, closing) && matches!(g, Gov::Weak | Gov::Wrap | Gov::Must) {
                    needs = Some((k, subject.is_some())).filter(|(k, _)| self.group(t, *k).is_some());
                }
                continue;
            }
            if let Some((len, env)) = self.phrase(environments(), t, k) {
                body.get_or_insert(k);
                d.envs.push(env);
                d.front = true;
                k = self.more_environments(t, k + len, &mut d.envs);
                continue;
            }
            let wants = d.neg || d.governor.is_some();
            match w.class {
                Neg | Never => {
                    self.negate(&mut d, w);
                    d.told |= d.governor.is_none() && self.lang == Lang::En && (someone || subject.is_some());
                }
                Always => d.always = true,
                May => d.clause.force = Force::Allowed,
                Only => d.clause.exclusive |= self.limits_object(t, k),
                // `un endpoint che restituisce…`: il verbo della relativa non è quello della richiesta.
                Rel if subject.is_some() => {
                    let verbs =
                        (k..t.len()).filter(|j| self.class(t, *j) == Some(Aux) || self.only_verb(t, *j)).count();
                    d.told |= d.governor.is_none() && verbs > 1;
                    break;
                }
                Adverb | Punct | And | Or | But | Then | Rel | Possessive => {}
                Subject => someone |= !matches!(w.text.as_str(), "you" | "tu" | "voi"),
                Object => {
                    self.pronoun(&mut d, w);
                    (someone, d.agent) = (true, true);
                }
                Clitic | Demo if self.group(t, k).is_none() => {
                    if !matches!(w.text.as_str(), "mi" | "ti" | "ci" | "vi" | "si" | "ne") {
                        self.pronoun(&mut d, w);
                    }
                    someone |= w.class == Demo;
                    d.agent |= w.class == Demo;
                }
                // `senza toccare i test`, `senza commit`; `gli utenti senza email` è un attributo.
                Prep if matches!(w.text.as_str(), "senza" | "without")
                    && (self.infinitive_it(t, k + 1).or_else(|| self.gerund(t, k + 1)).is_some()
                        || k == 0 && self.event(t, k + 1).is_some()) =>
                {
                    d.neg = true;
                    gerund = w.text == "without";
                }
                Prep if (wants || w.text == "by" || subject.is_some())
                    && self.infinitive(t, k + 1).or_else(|| self.gerund(t, k + 1)).is_some() =>
                {
                    someone = false;
                    if subject.is_some() && w.text == "to" {
                        d.governor.get_or_insert(Gov::Wrap);
                    }
                }
                Ask => {
                    body.get_or_insert(k);
                    d.told = true;
                }
                // `do not`: un divieto, non un ausiliare che racconta.
                // `be concise`.
                Aux if w.text == "be" && k + 1 < t.len() && subject.is_none() && !someone && d.governor.is_none() => {
                    d.ordered = true;
                    verb = Some((
                        Order { lemma: "be".into(), lang: Lang::En, strong: true, third: false, clitic: None },
                        k,
                    ));
                    break;
                }
                Aux if w.text == "do" && self.class(t, k + 1) == Some(Neg) && subject.is_none() && !someone => {}
                // `password cannot be empty`, `il campo non può essere vuoto`.
                Aux if d.governor.is_some()
                    && matches!(w.text.as_str(), "be" | "essere")
                    && self.at(t, k + 1).is_some_and(|w| {
                        self.passive(w).is_none() && !PREDICATES.iter().any(|(_, list)| within(list, &w.text))
                    }) =>
                {
                    body.get_or_insert(k);
                    let lang = if w.text == "be" { Lang::En } else { Lang::It };
                    verb = Some((Order { lemma: w.text.clone(), lang, strong: true, third: false, clitic: None }, k));
                    break;
                }
                Aux => {
                    body.get_or_insert(k);
                    let mut n = k + 1;
                    while self.class(t, n).is_some_and(|c| matches!(c, Aux | Adverb | Always | Neg)) {
                        n += 1;
                    }
                    let be = matches!(w.text.as_str(), "be" | "is" | "are" | "was" | "were" | "been" | "being");
                    let past = |w: &Word| if be { self.passive(w) } else { self.participle(w) };
                    let done = self.at(t, n).is_some_and(|w| past(w).is_some());
                    match w.text.as_str() {
                        "va" | "vanno" | "vada" | "vadano"
                            if done || self.at(t, k + 2).is_some_and(|w| within(STYLES, &w.text)) =>
                        {
                            d.govern(Gov::Must)
                        }
                        "andrebbe" | "andrebbero" if done => d.govern(Gov::Should),
                        _ => d.told |= d.governor.is_none(),
                    }
                    let having = [
                        "ha", "ho", "hai", "abbiamo", "avete", "hanno", "aveva", "avevano", "avrà", "abbia", "abbiano",
                        "avere", "have", "has", "had", "'ve", "do", "does", "did",
                    ];
                    // `le route interne non hanno limiti`, `ogni funzione deve avere un test`.
                    let owned = having.contains(&w.text.as_str())
                        && !matches!(w.text.as_str(), "do" | "does" | "did")
                        && self.class(t, n) != Some(Prep)
                        && self.group(t, n).is_some();
                    if !done && (owned || d.governor.is_some() && matches!(w.text.as_str(), "avere" | "have")) {
                        let english = matches!(w.text.as_str(), "have" | "has" | "had" | "'ve");
                        let (lemma, lang) = if english { ("have", Lang::En) } else { ("avere", Lang::It) };
                        for j in k + 1..n {
                            if let Some(w) = self.at(t, j).filter(|w| w.class == Neg) {
                                self.negate(&mut d, w);
                            }
                        }
                        // `non deve avere più di 300 righe`: il limite si legge dopo il verbo.
                        let at = if self.more_than(t, k + 1).is_some() { k } else { n - 1 };
                        verb =
                            Some((Order { lemma: lemma.into(), lang, strong: true, third: false, clitic: None }, at));
                        break;
                    }
                    passive = done && !having.contains(&w.text.as_str());
                    aux = true;
                }
                All | Clitic | Content | Demo | Det | Di | NoDet | Prep => {
                    body.get_or_insert(k);
                    if (aux || subject.is_some() || k == 0)
                        && let Some((g, _)) = PREDICATES.iter().find(|(_, list)| within(list, &w.text))
                    {
                        // Con `non`: vietare diventa permettere, permettere vietare, obbligare lasciare libero.
                        d.governor = Some(match (g, std::mem::take(&mut d.neg)) {
                            (g, false) => *g,
                            (Gov::Ban, true) => Gov::May,
                            (Gov::May, true) => Gov::Ban,
                            (_, true) => Gov::Weak,
                        });
                        d.told = false;
                        (predicate, k_predicate) = (true, k);
                        k += 1;
                        continue;
                    }
                    if aux && let Some(o) = if passive { self.passive(w) } else { self.participle(w) } {
                        verb = Some((o, k));
                        break;
                    }
                    let found = if gerund {
                        self.gerund(t, k)
                    } else if needs.is_some() && self.lang == Lang::En {
                        // `private functions don't need tests`.
                        None
                    } else if aux && d.governor.is_some() {
                        // `non può essere vuota`: non è un ordine.
                        None
                    } else if d.governor.is_some() {
                        self.infinitive(t, k).or_else(|| self.sure_order(t, k, true)).or_else(|| {
                            self.finite(t, k)
                                .filter(|_| !w.noun || subject.is_some() && w.has(Forms::SUBJUNCTIVE))
                                .filter(|_| self.lang == Lang::It || subject.is_some() || someone)
                        })
                    } else if d.neg {
                        let plural = |w: &Word| w.text.ends_with("te") || self.lang == Lang::En;
                        self.infinitive(t, k)
                            .or_else(|| self.gerund(t, k))
                            .or_else(|| self.sure_order(t, k, true).filter(|_| plural(w)))
                    } else if subject.is_none() && !someone && !aux && !(asking && d.told) {
                        let order = self.sure_order(t, k, true);
                        d.ordered = order.is_some();
                        let request = |o: &Order| GERUND_REQUESTS.contains(&o.lemma.as_str());
                        order.or_else(|| self.infinitive_it(t, k)).or_else(|| self.gerund(t, k).filter(request))
                    } else {
                        // Dopo un nome vale solo un ordine che non si può leggere in altro modo.
                        let order = self.order(t, k).filter(|o| o.strong && o.lang == Lang::It);
                        d.ordered = order.is_some();
                        passive = d.ordered;
                        order
                    };
                    if found.is_some() {
                        verb = found.map(|o| (o, k));
                        break;
                    }
                    let told = {
                        let sure = self.only_verb(t, k) || w.telling() || self.opens_object(t, k + 1) || d.neg;
                        someone
                            || sure && subject.is_some()
                            || d.neg
                            || if self.lang == Lang::It { !w.noun } else { self.only_verb(t, k) }
                    };
                    let named = needs.is_some() && self.lang == Lang::En;
                    if let Some(o) =
                        self.finite(t, k).filter(|_| told && !gerund && !named && (!aux || d.governor.is_none()))
                    {
                        let we = w.has(Forms::WE) && !someone && subject.is_none();
                        let action = lexicon::action_of(&o.lemma, o.lang);
                        d.told |= !(we
                            && matches!(
                                action,
                                Action::Add | Action::Mutate | Action::Remove | Action::Run | Action::Deliver
                            ));
                        // `i test non si toccano`: un divieto.
                        let rules = ["toccare", "usare", "utilizzare", "modificare", "committare", "pushare", "fare"];
                        let impersonal = self.at(t, k.saturating_sub(1)).is_some_and(|w| w.text == "si");
                        if d.neg && impersonal && rules.contains(&o.lemma.as_str()) {
                            d.govern(Gov::Must);
                            passive = true;
                        } else if !d.neg
                            && impersonal
                            && within(RULES, &o.lemma)
                            && !w.has(Forms::PAST)
                            && !(0..k).any(|j| self.class(t, j) == Some(Ask))
                        {
                            // `i commit si scrivono in inglese`.
                            d.ordered = true;
                            passive = true;
                        }
                        verb = Some((o, k));
                        break;
                    }
                    if matches!(w.class, Prep | Di) {
                        if let Some(g) = self.group(t, k + 1) {
                            let front = subject.is_none() && d.governor.is_none() && !d.neg && !someone;
                            let serves = matches!(w.text.as_str(), "per" | "for");
                            let component = within(COMPONENTS, &g.term.lemma);
                            let preposition = if front && serves && component { "in" } else { &w.text };
                            if front && d.placed.is_none() && (serves || within(PLACES, &w.text)) {
                                d.placed = Some(g.term.lemma.clone());
                            }
                            self.locate(&mut d, preposition, &g, Action::Other);
                            k = g.next;
                            continue;
                        }
                    } else if let Some(g) = self.group(t, k) {
                        k = g.next;
                        match subject {
                            None => subject = Some(g),
                            Some(_) => d.clause.around.push(g.term),
                        }
                        continue;
                    }
                }
            }
            k += 1;
        }
        let implied = verb.is_none() && !predicate && subject.as_ref().is_none_or(|g| !g.negated);
        let first = self.at(t, 0).map(|w| w.class);
        let ellipsis = matches!(first, Some(Neg | Never | Only))
            || d.front
            || t.first().is_some_and(|i| *i > 0 && self.words[i - 1].class == But);
        if let Some(last) =
            last.filter(|l| implied && ellipsis && l.clause.verb.is_some() && !gerund && d.governor.is_none())
        {
            // `modifica il backend, non il frontend`.
            d.clause.around.clear();
            self.complements(t, body.unwrap_or(0), &mut d, Action::Other);
            d.clause.verb = last.clause.verb.clone();
            if d.clause.targets.is_empty() {
                d.clause.targets = last.clause.targets.clone();
            }
            return d;
        }
        let mut resumed = false;
        let (lemma, lang, at, from) = match verb {
            Some((order, at)) => {
                // `i test non li toccare`, `il parser lo riscriviamo dopo`: il nome davanti è l'oggetto.
                let w = &self.words[t[at]];
                if let Some(g) = &subject
                    && at > g.next
                    && (order.strong || !w.has(Forms::THIRD))
                    && let Some(p) = d.clause.pronouns.last()
                    && self.words[t[at - 1]].range == p.range
                    && matches!(p.form.as_str(), "lo" | "la" | "li" | "le" | "l'")
                    && (p.gender == Gender::Unknown || g.term.gender == Gender::Unknown || p.gender == g.term.gender)
                {
                    d.clause.pronouns.pop();
                    resumed = true;
                }
                if let Some(c) = &order.clitic {
                    let word = &self.words[t[at]].range;
                    let range = word.start + c.at..word.end;
                    d.clause.pronouns.push(Pronoun {
                        form: c.form.to_string(),
                        range,
                        gender: c.gender,
                        number: c.number,
                    });
                }
                (order.lemma, order.lang, at, at + 1)
            }
            None => {
                let Some(start) = body else { return d };
                if let Some((at, true)) = needs
                    && let Some(g) = subject.take()
                {
                    // `le funzioni private non servono test`.
                    d.clause.around.clear();
                    d.clause.scope.places.clear();
                    self.complements(t, at, &mut d, Action::Other);
                    self.locate(&mut d, "in", &g, Action::Other);
                    return d;
                }
                // `refactor del parser`, `nessuna modifica alle API`.
                let event = self.event(t, start).filter(|(_, _, next, whole)| {
                    *whole || self.class(t, *next).is_none_or(|c| matches!(c, Prep | Punct))
                });
                let Some((verb, at, next, whole)) = event else {
                    d.clause.around.clear();
                    d.clause.scope.places.clear();
                    d.neg |= subject.as_ref().is_some_and(|g| g.negated);
                    let mut from = start;
                    if let Some(g) = subject.filter(|_| predicate) {
                        // `il campo email è obbligatorio`: dopo il predicato, solo il contorno.
                        d.clause.targets.push(g.term);
                        from = k_predicate + 1;
                    }
                    self.complements(t, from, &mut d, Action::Other);
                    // `evita unwrap`, `avoid lodash`: non usarlo.
                    if d.governor == Some(Gov::Ban)
                        && let Some(at) = formula
                        && d.clause.targets.first().is_some_and(|g| g.technical || is_jargon(&g.lemma, self.lang))
                    {
                        let lemma = if self.lang == Lang::En { "use" } else { "usare" };
                        let range = self.words[t[at]].range.clone();
                        d.clause.verb = Some(Verb { lemma: lemma.into(), range, action: Action::Use });
                    }
                    return d;
                };
                d.neg |= self.class(t, start) == Some(NoDet);
                subject = None;
                d.clause.around.clear();
                (verb.to_string(), self.lang, at, if whole { next } else { at })
            }
        };
        let object = subject.is_some() && (passive || predicate || resumed);
        self.act(t, d, (lemma, lang), at..from, subject, object)
    }

    /// Completa una proposizione con il suo verbo: classe d'azione, oggetto e luogo. `spot` va dal
    /// verbo alla prima parola dopo; `object`: il nome davanti al verbo ne è l'oggetto.
    pub(super) fn act(
        &self,
        t: &[usize],
        mut d: Draft,
        verb: (String, Lang),
        spot: Range<usize>,
        subject: Option<Group>,
        object: bool,
    ) -> Draft {
        let (mut lemma, mut lang) = verb;
        let (mut at, mut from) = (spot.start, spot.end);
        // `make the tests pass`: come `fai passare i test`.
        if matches!(lemma.as_str(), "make" | "let" | "get")
            && let Some((g, verb, next)) = self.made_to(t, from)
        {
            d.clause.targets.push(g.term);
            let word = &self.words[t[next - 1]];
            let action = lexicon::action_of(&verb, Lang::En);
            d.clause.verb = Some(Verb { lemma: verb, range: word.range.clone(), action });
            self.complements(t, next, &mut d, Action::Other);
            return d;
        }
        if let Some(verb) = lexicon::event_verb(&lemma, Lang::It).filter(|_| self.lang == Lang::It && lang == Lang::En)
        {
            // `senza commit`.
            (lemma, lang) = (verb.to_string(), Lang::It);
        }
        if lemma == "lasciare" && self.at(t, from).is_some_and(|w| w.text == "stare") {
            from += 1;
        }
        for _ in 0..3 {
            // `fai girare i test`, `aiutami a capire`, `try to fix`.
            let mut next = from;
            while self.class(t, next).is_some_and(|c| matches!(c, Class::Subject | Class::Object))
                || self
                    .at(t, next)
                    .is_some_and(|w| w.class != Class::Det && matches!(w.text.as_str(), "a" | "di" | "to"))
            {
                next += 1;
            }
            // `keep going`, `start using`.
            let lasting = matches!(lemma.as_str(), "keep" | "start" | "begin" | "continue");
            if let Some(o) = self.gerund(t, from).filter(|_| lasting) {
                (lemma, lang, at, from) = (o.lemma, o.lang, from, from + 1);
                continue;
            }
            let event = self.event(t, from).filter(|_| LIGHT_VERBS.contains(&lemma.as_str()));
            let generic = event.is_none() && lexicon::action_of(&lemma, lang) == Action::Other;
            let helps = next > from || matches!(lemma.as_str(), "fare" | "help" | "potere" | "dovere" | "volere");
            if let Some(o) = self.infinitive(t, next).filter(|_| generic && helps) {
                if let Some(c) = &o.clitic {
                    let word = &self.words[t[next]].range;
                    let range = word.start + c.at..word.end;
                    d.clause.pronouns.push(Pronoun {
                        form: c.form.to_string(),
                        range,
                        gender: c.gender,
                        number: c.number,
                    });
                }
                (lemma, lang, at, from) = (o.lemma, o.lang, next, next + 1);
                continue;
            }
            // `fai il merge della PR`, `make changes to the parser`.
            let Some((verb, noun, next, whole)) = event else { break };
            d.neg |= self.class(t, from) == Some(Class::NoDet);
            let named = whole || lexicon::action_of(verb, self.lang) != Action::Deliver;
            (lemma, lang, at, from) = (verb.to_string(), self.lang, noun, if named { next } else { noun });
            break;
        }
        // `turn off the cache`, `turn it off`.
        for k in [from, t.len().saturating_sub(1)] {
            if let Some(w) =
                self.at(t, k).filter(|w| w.class == Class::Prep && lexicon::phrasal(&lemma, &w.text).is_some())
            {
                lemma = format!("{lemma} {}", w.text);
                from += usize::from(k == from);
                break;
            }
        }
        let mut action = lexicon::action_of(&lemma, lang);
        let restricted = d.clause.exclusive;
        let front = d.envs.len();
        let mut subject = subject;
        // `solo gli admin possono…`: limita chi, non che cosa.
        d.clause.exclusive &= subject.is_none() || object;
        // `le firme devono restare uguali`: quello che si dice riguarda il soggetto.
        let copula =
            ["restare", "rimanere", "essere", "diventare", "sembrare", "be", "stay", "remain", "become", "seem"];
        if let Some(g) = subject.take_if(|_| object || copula.contains(&lemma.as_str())) {
            d.neg |= g.negated;
            d.clause.targets.push(g.term);
        }
        let limits = matches!(lemma.as_str(), "limitare" | "limit" | "restrict");
        let word = &self.words[t[at.min(t.len() - 1)]];
        d.clause.verb = Some(Verb { lemma: lemma.clone(), range: word.range.clone(), action });
        self.complements(t, from, &mut d, if limits { Action::Add } else { action });
        // `only run the tests in CI` limita il dove, non l'oggetto.
        let empty = d.clause.targets.is_empty() && d.clause.pronouns.is_empty();
        d.clause.exclusive &= !(restricted && (empty || d.envs.len() > front));
        let bare = d.clause.targets.is_empty();
        d.clause.exclusive |= limits;
        if let Some(g) = subject {
            // `nessun test deve fallire`.
            d.neg |= g.negated;
            if d.clause.targets.is_empty() && d.clause.pronouns.is_empty() && !d.told {
                d.clause.targets.push(g.term);
            } else {
                self.locate(&mut d, "in", &g, action);
            }
        }
        // `attieniti allo stile esistente`, `limitati al parser`.
        if d.clause.targets.is_empty()
            && matches!(lemma.as_str(), "attenere" | "limitare" | "limit" | "stick to")
            && !d.clause.around.is_empty()
        {
            let term = d.clause.around.remove(0);
            d.clause.targets.push(term);
        }
        let first = d.clause.targets.first();
        let about = |list: &[&str]| {
            first.is_some_and(|t| {
                list.contains(&t.lemma.as_str()) || t.qualifiers.iter().any(|q| list.contains(&q.as_str()))
            })
        };
        let ships = ["portare", "mandare", "mettere", "send", "ship", "move", "bring", "push", "take", "put"];
        if OPENING_VERBS.contains(&lemma.as_str()) && about(&["pr", "mr", "pull", "pull request", "merge request"])
            || ships.contains(&lemma.as_str())
                && d.envs[front..].iter().any(|e| matches!(*e, "production" | "staging" | "preview"))
        {
            action = Action::Deliver;
        } else if matches!(lemma.as_str(), "scrivere" | "write")
            && about(&[
                "test",
                "codice",
                "code",
                "funzione",
                "function",
                "file",
                "script",
                "documentazione",
                "documentation",
                "docs",
            ])
        {
            action = Action::Add;
        } else if matches!(lemma.as_str(), "mergiare" | "merge")
            && about(&["funzione", "function", "file", "modulo", "module", "classe", "class", "tabella", "table"])
        {
            action = Action::Mutate;
        } else if lemma == "lanciare" && about(&["errore", "eccezione", "error", "exception"]) {
            action = Action::Other;
        } else if lemma == "rendere" && !d.clause.targets.is_empty() {
            // `rendi il parser più veloce`.
            action = Action::Mutate;
        } else if lemma == "make" && bare && d.clause.around.iter().any(|g| is_state(&g.lemma)) {
            // `make it faster`.
            action = Action::Mutate;
        } else if lemma == "make"
            && let Some(target) = d.clause.targets.first_mut()
            && let Some(at) = target.qualifiers.iter().position(|q| is_state(q))
        {
            target.qualifiers.remove(at);
            action = Action::Mutate;
        }
        if let Some(verb) = &mut d.clause.verb {
            verb.action = action;
        }
        d
    }

    /// Gli altri ambienti di `in dev, staging e produzione`: aggiunge quelli che trova da `k` e dà la
    /// parola dopo.
    fn more_environments(&self, t: &[usize], mut k: usize, envs: &mut Vec<&'static str>) -> usize {
        loop {
            let mut next = k;
            while self.class(t, next).is_some_and(|c| matches!(c, Class::Punct | Class::And | Class::Or)) {
                next += 1;
            }
            let env = self.at(t, next).filter(|_| next > k).and_then(|w| bare_environment(&w.text));
            let Some(env) = env else { return k };
            envs.push(env);
            k = next + 1;
        }
    }

    /// `the tests pass` dopo `make`: il nome, il verbo e la parola dopo.
    fn made_to(&self, t: &[usize], k: usize) -> Option<(Group, String, usize)> {
        let acts = "appear build compile crash exit fail load pass render respond restart return run start stop work";
        let v = (k + 1..t.len())
            .take_while(|j| self.class(t, *j).is_some_and(|c| matches!(c, Class::Content | Class::Det)))
            .find(|j| within(acts, &self.words[t[*j]].text))?;
        let nominal = self.class(t, v + 1) == Some(Class::Content);
        let g = self.group(&t[..v], k).filter(|g| g.next == v && !nominal)?;
        Some((g, self.words[t[v]].text.clone(), v + 1))
    }

    /// Nome d'azione in `k` (`il merge della PR`): il suo verbo, dove sta, la parola dopo e se
    /// quella comincia il complemento.
    pub(super) fn event(&self, t: &[usize], k: usize) -> Option<(&'static str, usize, usize, bool)> {
        use Class::{Clitic, Content, Demo, Det, Di, NoDet, Subject};
        let mut j = k;
        while self.class(t, j).is_some_and(|c| matches!(c, Clitic | Demo | Det | Di | NoDet | Subject)) {
            j += 1;
        }
        let known = |j: usize| {
            self.at(t, j).filter(|w| w.class == Content).and_then(|w| lexicon::event_verb(&w.text, self.lang))
        };
        // `una piccola modifica`, `a quick refactor`.
        if known(j).is_none()
            && known(j + 1).is_some()
            && self.at(t, j).is_some_and(|w| w.class == Content && (w.adjective || self.lang == Lang::En))
        {
            j += 1;
        }
        let verb = known(j)?;
        let mut next = j + 1;
        while self.at(t, next).is_some_and(|w| w.class == Content && w.adjective && !w.noun) {
            next += 1;
        }
        // `the release script`: non è l'azione.
        if self.class(t, next) == Some(Content) && self.lang == Lang::En {
            return None;
        }
        let linked = self.at(t, next).is_some_and(|w| w.class == Di || within(PLACES_TO, &w.text));
        let whole = linked && self.group(t, next + 1).is_some();
        Some((verb, j, if whole { next + 1 } else { next }, whole))
    }

    /// Nome retto da una preposizione: luogo, chi riguarda, o solo un altro nome.
    pub(super) fn locate(&self, d: &mut Draft, preposition: &str, g: &Group, action: Action) {
        let result = d.clause.verb.as_ref().is_some_and(|v| RESULT_VERBS.contains(&v.lemma.as_str()));
        let place = within(PLACES, preposition) && !(result && matches!(preposition, "in" | "into"))
            || within(PLACES_TO, preposition) && action == Action::Add
            || within(PLACES_FROM, preposition) && action == Action::Remove;
        let lemma = &g.term.lemma;
        if place && (g.code || within(COMPONENTS, lemma)) && !d.clause.scope.places.contains(lemma) {
            d.clause.scope.places.push(lemma.clone());
        }
        let role = if within(ROLES, lemma) {
            Some(lemma.clone())
        } else {
            g.term.qualifiers.first().filter(|_| within(GENERIC_ROLES, lemma)).map(|q| format!("{lemma} {q}"))
        };
        d.clause.scope.role = d.clause.scope.role.take().or(role);
        d.clause.around.push(g.term.clone());
    }

    /// Nomi, luoghi e avverbi dalla parola `k` in poi. Quelli senza preposizione, subito dopo il
    /// verbo o uniti da `e` e virgole, sono l'oggetto.
    pub(super) fn complements(&self, t: &[usize], mut k: usize, d: &mut Draft, action: Action) {
        use Class::{
            All, Always, And, Ask, Aux, Clitic, Content, Demo, Det, Di, May, Neg, Never, NoDet, Object, Only, Or, Prep,
            Punct, Rel, Subject,
        };
        let start = k;
        let agent = d.agent && d.clause.verb.is_some();
        let mut object = (d.clause.pronouns.is_empty() || agent) && d.clause.targets.is_empty();
        let (mut relative, mut asked) = (false, false);
        let mut preposition: Option<&str> = None;
        while let Some(w) = self.at(t, k) {
            if let Some((len, env)) = self.phrase(environments(), t, k) {
                let mut envs = vec![env];
                object &= k == start;
                k = self.more_environments(t, k + len, &mut envs);
                if !relative {
                    d.envs.extend(envs);
                }
                continue;
            }
            if let Some((len, _)) = self.governor(t, k).filter(|(_, g)| relative || asked || *g != Gov::Wrap) {
                k += len;
                continue;
            }
            // `non modificare più di 3 file`: un limite ([`Clause::is_cap`]), non un divieto.
            if let Some(number) = self.more_than(t, k) {
                d.neg = false;
                k = number;
                continue;
            }
            let goes_on = |next: usize| self.at(t, next).is_some_and(|w| matches!(w.class, And | Or) || w.text == ",");
            match w.class {
                Punct if w.text != "," => object = false,
                Always => d.always |= !relative,
                Never if !relative => self.negate(d, w),
                May if !relative => d.clause.force = Force::Allowed,
                Only => d.clause.exclusive |= !relative && self.limits_object(t, k),
                // `verifica che i test passino`: il nome è quello di cui si parla.
                Rel if k == start && d.clause.verb.is_some() => asked = true,
                Rel => (relative, object) = (true, false),
                Ask => (asked, object) = (true, d.clause.targets.is_empty()),
                Object if !relative => {
                    self.pronoun(d, w);
                    object = false;
                }
                // `al massimo 3 dipendenze`, `at most 3 files`.
                Prep if self.at_most(t, k).is_some() => k += 1,
                // `in no more than 5 lines`, `con non più di 3 file`.
                Prep if self.more_than(t, k + 1).is_some() => {
                    (object, preposition) = (false, Some(w.text.as_str()));
                    k = self.more_than(t, k + 1).unwrap_or(k + 1);
                    continue;
                }
                Prep | Di => {
                    let partitive = w.class == Di && !matches!(w.text.as_str(), "di" | "d'" | "of") && object;
                    let Some(g) = self.group(t, k + 1) else {
                        // `per migliorare`, `without breaking`: nomi di un'altra azione.
                        object = false;
                        k += 1;
                        continue;
                    };
                    k = g.next;
                    if partitive {
                        d.clause.targets.push(g.term);
                        object = goes_on(k);
                    } else {
                        self.locate(d, &w.text, &g, action);
                        object = false;
                        preposition = goes_on(k).then_some(&w.text);
                    }
                    continue;
                }
                All | Clitic | Content | Demo | Det | NoDet => {
                    // `mantieni intatte le API`.
                    let quality =
                        w.adjective && !w.noun || w.foreign() && (w.text.ends_with("bile") || w.text.ends_with("bili"));
                    // `rendi pubblico il metodo`, `mantieni verde la build`.
                    let renders = w.adjective
                        && d.clause.verb.as_ref().is_some_and(|v| {
                            matches!(v.lemma.as_str(), "rendere" | "mantenere" | "tenere" | "lasciare")
                        });
                    let state = w.class == Content
                        && (quality || renders)
                        && self.class(t, k + 1).is_some_and(|c| matches!(c, Clitic | Det | Demo));
                    let after_aux =
                        || k > start && self.class(t, k - 1).is_some_and(|c| matches!(c, Neg | Aux | Subject));
                    let verbal = w.class == Content
                        && (self.only_verb(t, k)
                            || (w.english.is_some() && !w.is_ing_noun() || self.participle(w).is_some())
                                && after_aux()
                            || (asked && self.finite(t, k).is_some() && !w.noun));
                    if state || verbal {
                        object &= asked || state;
                        k += 1;
                        continue;
                    }
                    let Some(g) = self.group(t, k) else {
                        let after_noun = k > start && self.class(t, k - 1) == Some(Content);
                        if w.text == "that" && after_noun {
                            relative = true;
                        } else if !relative
                            && !matches!(w.text.as_str(), "mi" | "ti" | "ci" | "vi" | "si" | "ne")
                            && w.class != Det
                        {
                            self.pronoun(d, w);
                        }
                        object = false;
                        k += 1;
                        continue;
                    };
                    k = g.next;
                    if object {
                        d.neg |= g.negated && !asked;
                        d.clause.targets.push(g.term);
                        object = goes_on(k);
                    } else if let Some(p) = preposition {
                        self.locate(d, p, &g, action);
                        preposition = preposition.filter(|_| goes_on(k));
                    } else {
                        d.clause.around.push(g.term);
                    }
                    continue;
                }
                _ => {}
            }
            k += 1;
        }
    }
}
