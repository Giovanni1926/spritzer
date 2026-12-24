//! Letture delle parole di una frase: verbo, nome, aggettivo, e i gruppi di un nome.

use std::ops::Range;

use crate::entity::i18n::Lang;

use super::super::extract::{TokenKind, tokens};
use super::super::lexicon::{self, Enclitic, Forms, VerbForm};
use super::super::{Action, Gender, Number, Term};
use super::words::{Class, Gov, Phrases, class_of, governors, other};

/// Verbi inglesi che sono anche nomi: da soli non bastano a dire che comincia un ordine.
pub(super) const EN_NOUN_VERBS: &str = "access answer audit back batch benchmark bind block branch break build bump \
     bundle cache call capture catch cause change check clean clear clone close comment complete correct count \
     commit control copy cover crash cut deal debug delay deploy design display document download draft drop \
     duplicate edit end escape exit export fetch fill filter find fit fix flag flow focus force fork format freeze \
     function group guard guess handle hash help highlight hold hook host hover import increase increment index init \
     inline input issue join jump key kill label launch lead limit link lint list load lock log look loop lower map \
     mark match matter measure mention merge mix mock monitor mount move name need note open order output override \
     overwrite own pack pass patch pause pick pin pipe place plan play point poll port post prefix press print \
     process profile prune pull push query queue raise read rebase record redirect reference refactor refresh \
     release reload rename render repair repeat reply report request reset respect restart result retry return reuse \
     revert review roll round route run save scaffold scale scan schedule scope score scroll search select separate \
     set share shift ship show sign sketch skip sort spin split squash stage start stash stop store stream stub \
     study style subject summary support swap switch sync tag talk target test throttle toggle touch trace track \
     trigger trim try tune turn type update upgrade upload use version view visit wait walk watch wire work worry \
     wrap write zip";

/// Seconde parole di nomi composti inglesi: `test coverage`, `commit message`, `log level`.
pub(super) const EN_COMPOUND_TAILS: &str = "coverage message messages level levels type types notes value values \
     time times history step steps key keys size count status date path paths suite suites";

/// Terze persone che dopo un nome sono il suo verbo anche se somigliano a un plurale: `the build breaks`.
const EN_TELLING: &str =
    "break close crash contain exit fail hang match need open pass return run show support throw use work";

/// Terze persone che lo sono solo se segue un altro nome: `the parser handles errors`.
const EN_ACTING: &str = "call change check handle load log process read render report trigger update write";

/// Imperativi con il pronome che sono anche nomi.
pub(super) const VERB_FIRST: &[&str] =
    &["cambiale", "provale", "fallo", "falla", "falle", "fermati", "limitati", "portale"];

/// Nomi generici che precedono (o in inglese seguono) il nome proprio di una tecnologia.
pub(super) const NAMED_KINDS: &str = "libreria librerie pacchetto framework runtime database db linguaggio \
     dipendenza crate plugin tool strumento motore orm bundler linter library package dependency language engine";
/// Formati, protocolli, gestori di pacchetti e stili di nome: qualificano (`schema JSON`), non danno il nome alla cosa.
pub(super) const FORMATS: &str = "json yaml yml xml csv html css sql http https rest graphql toml markdown pdf png \
     svg utf unicode api npm pnpm yarn pip cargo maven gradle nuget camelcase snake_case kebab-case pascalcase";
pub(super) const COMPONENTS: &str = "backend frontend parser router controller middleware client server worker \
     handler sidebar header footer checkout login dashboard home homepage gateway scheduler database cli";
pub(super) const ROLES: &str =
    "admin amministratore moderatore operatore ospite guest owner superuser superadmin moderator operator manager";
pub(super) const GENERIC_ROLES: &str = "utente cliente user customer visitatore visitor";

pub(super) const LIGHT_VERBS: &[&str] =
    &["fare", "effettuare", "eseguire", "lanciare", "apportare", "do", "make", "perform", "run"];
pub(super) const OPENING_VERBS: &[&str] =
    &["aprire", "creare", "inviare", "mandare", "open", "create", "submit", "send", "make", "fare"];
/// Verbi il cui complemento con `in` è un risultato o una destinazione, non un luogo.
pub(super) const RESULT_VERBS: &[&str] = &[
    "rinominare",
    "convertire",
    "trasformare",
    "cambiare",
    "tradurre",
    "migrare",
    "dividere",
    "spostare",
    "copiare",
    "estrarre",
    "refattorizzare",
    "rename",
    "convert",
    "transform",
    "change",
    "translate",
    "migrate",
    "split",
    "move",
    "copy",
    "extract",
    "refactor",
    "turn",
];
/// Gerundi che reggono una richiesta propria: `usando tokio`, `keeping the API`.
pub(super) const GERUND_REQUESTS: &[&str] =
    &["usare", "utilizzare", "mantenere", "lasciare", "conservare", "preservare", "use", "keep", "preserve", "leave"];

pub(super) fn within(list: &str, word: &str) -> bool {
    list.split_whitespace().any(|w| w == word)
}

pub(super) struct Word {
    pub(super) range: Range<usize>,
    pub(super) text: String,
    pub(super) kind: TokenKind,
    pub(super) class: Class,
    pub(super) capital: bool,
    pub(super) upper: bool,
    /// Letture verbali italiane, senza e con il pronome attaccato.
    pub(super) verbs: Vec<VerbForm>,
    pub(super) host: Option<(VerbForm, Option<Enclitic>)>,
    pub(super) english: Option<VerbForm>,
    pub(super) noun: bool,
    pub(super) adjective: bool,
}

impl Word {
    /// Parola che il lessico italiano non ha.
    pub(super) fn foreign(&self) -> bool {
        self.kind == TokenKind::Word && self.verbs.is_empty() && self.host.is_none() && !self.noun && !self.adjective
    }

    pub(super) fn nominal(&self) -> bool {
        self.kind != TokenKind::Word || self.noun || self.foreign()
    }

    pub(super) fn has(&self, forms: Forms) -> bool {
        self.verbs.iter().any(|v| v.forms.has(forms))
    }

    pub(super) fn english_has(&self, forms: Forms) -> bool {
        self.english.as_ref().is_some_and(|v| v.forms.has(forms))
    }

    /// Terza persona inglese che si legge come verbo dopo un nome.
    pub(super) fn telling(&self) -> bool {
        self.english.as_ref().is_some_and(|v| {
            v.forms.has(Forms::THIRD) && (within(EN_TELLING, &v.lemma) || !within(EN_NOUN_VERBS, &v.lemma))
        })
    }

    /// Codice, percorso o testo fra virgolette, ma non una versione (`>=18`, `v2`).
    pub(super) fn is_name(&self) -> bool {
        let version = || {
            self.text
                .trim_start_matches(['v', '<', '>', '=', '~', '^', '≥', '≤', ' '])
                .starts_with(|c: char| c.is_ascii_digit())
        };
        matches!(self.kind, TokenKind::Code | TokenKind::Quote) && !version()
    }
}

/// Lettura di una parola come verbo che regge una proposizione.
#[derive(Clone, Debug)]
pub(super) struct Order {
    pub(super) lemma: String,
    pub(super) lang: Lang,
    /// Non si può leggere come nome, aggettivo o terza persona.
    pub(super) strong: bool,
    /// Si legge anche come terza persona: `aggiorna`.
    pub(super) third: bool,
    pub(super) clitic: Option<Enclitic>,
}

/// Gruppo di un nome: articolo, aggettivi, nome, complementi con `di`.
pub(super) struct Group {
    pub(super) term: Term,
    pub(super) next: usize,
    /// Con `nessuno`, `no`, `zero`.
    pub(super) negated: bool,
    /// Il nome è un identificatore, un percorso o codice.
    pub(super) code: bool,
}

pub(super) struct Reader<'a> {
    pub(super) text: &'a str,
    pub(super) lang: Lang,
    pub(super) words: Vec<Word>,
    /// Indici di tutte le parole.
    pub(super) all: Vec<usize>,
}

impl<'a> Reader<'a> {
    pub(super) fn of_text(text: &'a str, lang: Lang) -> Reader<'a> {
        let tokens = tokens(text);
        let shouted =
            tokens.iter().filter(|t| t.kind == TokenKind::Word).all(|t| t.upper || t.text.chars().count() == 1);
        let mut words: Vec<Word> = Vec::with_capacity(tokens.len());
        for t in tokens {
            let class = match t.kind {
                TokenKind::Punct => Class::Punct,
                TokenKind::Word => {
                    let previous = words.last();
                    let pronoun = previous.is_some_and(|p| {
                        matches!(p.class, Class::Subject | Class::Object | Class::Demo | Class::Ask)
                            || matches!(p.text.as_str(), "let" | "there")
                    });
                    match class_of(&t.text, lang) {
                        Class::Possessive if pronoun => Class::Aux,
                        // `CI` e `AI` scritte maiuscole sono sigle.
                        _ if t.upper && !shouted && matches!(t.text.as_str(), "ci" | "ai" | "it" | "us") => {
                            Class::Content
                        }
                        // `rispondi OK`.
                        _ if t.upper && t.text == "ok" && previous.is_some_and(|p| p.class == Class::Content) => {
                            Class::Content
                        }
                        c => c,
                    }
                }
                _ => Class::Content,
            };
            let content = t.kind == TokenKind::Word && class == Class::Content;
            let verbs = if content { lexicon::italian_verbs(&t.text) } else { Vec::new() };
            let noun = content && !lexicon::italian_nouns(&t.text).is_empty();
            let adjective = content && lexicon::italian_adjective(&t.text).is_some();
            words.push(Word {
                range: t.range,
                host: if content && verbs.is_empty() { lexicon::split_enclitic(&t.text) } else { None },
                english: if content { lexicon::english_verb(&t.text) } else { None },
                text: t.text,
                kind: t.kind,
                class,
                capital: t.capital,
                upper: t.upper && !shouted,
                verbs,
                noun,
                adjective,
            });
        }
        for i in 1..words.len() {
            // `no commit` in una frase italiana; da solo `no` è una risposta.
            let next = words[i].class;
            if words[i - 1].text == "no" && next == Class::Content {
                words[i - 1].class = Class::NoDet;
            }
            // `check that the tests pass`: una congiunzione.
            if words[i - 1].text == "that"
                && matches!(next, Class::Det | Class::All | Class::NoDet | Class::Subject | Class::Object | Class::Demo)
            {
                words[i - 1].class = Class::Rel;
            }
            // `non solo i test`: non nega.
            if words[i - 1].class == Class::Neg && next == Class::Only {
                words[i - 1].class = Class::Adverb;
                words[i].class = Class::Adverb;
            }
        }
        let all = (0..words.len()).collect();
        Reader { text, lang, words, all }
    }

    pub(super) fn first_is_negated(&self) -> bool {
        self.read(None).first().is_some_and(|c| c.negated)
    }

    pub(super) fn at(&self, t: &[usize], k: usize) -> Option<&Word> {
        t.get(k).map(|i| &self.words[*i])
    }

    pub(super) fn class(&self, t: &[usize], k: usize) -> Option<Class> {
        self.at(t, k).map(|w| w.class)
    }

    /// Formula che comincia a `k`, la più lunga: quante parole prende e il suo valore.
    pub(super) fn phrase<T: Copy>(&self, table: &Phrases<T>, t: &[usize], k: usize) -> Option<(usize, T)> {
        let first = self.at(t, k).filter(|w| w.kind == TokenKind::Word)?;
        let matches = |words: &Vec<&str>| {
            words
                .iter()
                .enumerate()
                .all(|(n, w)| self.at(t, k + n).is_some_and(|x| x.kind == TokenKind::Word && x.text == *w))
        };
        table.get(first.text.as_str())?.iter().find(|(words, _)| matches(words)).map(|(words, v)| (words.len(), *v))
    }

    pub(super) fn governor(&self, t: &[usize], k: usize) -> Option<(usize, Gov)> {
        let own = self.phrase(governors(self.lang), t, k);
        let found = own.or_else(|| {
            self.phrase(governors(other(self.lang)), t, k).filter(|_| {
                // Nell'altra lingua può essere una parola comune (`serve the files`).
                self.at(t, k).is_some_and(|w| {
                    self.lang == Lang::It && !w.noun && w.verbs.is_empty() || w.class != Class::Content
                })
            })
        })?;
        // `stop the server` è un ordine, `stop adding` un divieto.
        let stops = self.at(t, k).is_some_and(|w| w.text == "stop")
            && !self.at(t, k + 1).is_some_and(|w| w.english_has(Forms::GERUND));
        (!stops).then_some(found)
    }

    /// Vero se la parola comincia quello che segue un verbo: articolo, codice, numero, `che`…
    pub(super) fn opens_object(&self, t: &[usize], k: usize) -> bool {
        use Class::{All, Always, Ask, Clitic, Demo, Det, May, NoDet, Object, Only, Rel};
        self.at(t, k).is_some_and(|w| {
            w.kind == TokenKind::Code
                || matches!(w.kind, TokenKind::Quote | TokenKind::Number)
                || matches!(w.class, Det | Clitic | Demo | NoDet | All | Always | Only | May | Object | Ask | Rel)
        })
    }

    /// Lettura di `k` come ordine: imperativo italiano o forma base inglese.
    pub(super) fn order(&self, t: &[usize], k: usize) -> Option<Order> {
        let w = self.at(t, k).filter(|w| w.class == Class::Content && w.kind == TokenKind::Word)?;
        let nounish = w.noun || w.adjective;
        if let Some((v, clitic)) = &w.host
            && v.forms.has(Forms::IMPERATIVE.with(Forms::WE))
            && (!nounish || VERB_FIRST.contains(&w.text.as_str()))
        {
            return Some(Order {
                lemma: v.lemma.clone(),
                lang: Lang::It,
                strong: true,
                third: false,
                clitic: clitic.clone(),
            });
        }
        if VERB_FIRST.contains(&w.text.as_str())
            && let Some((v, clitic)) = lexicon::split_enclitic(&w.text)
        {
            return Some(Order { lemma: v.lemma, lang: Lang::It, strong: true, third: false, clitic });
        }
        let base = w.english.as_ref().filter(|v| v.forms.has(Forms::IMPERATIVE));
        if self.lang == Lang::En
            && let Some(v) = base
        {
            let strong = !within(EN_NOUN_VERBS, &w.text);
            return Some(Order { lemma: v.lemma.clone(), lang: Lang::En, strong, third: false, clitic: None });
        }
        if let Some(lemma) = best(&w.verbs, Forms::IMPERATIVE) {
            let third = w.has(Forms::THIRD);
            return Some(Order { lemma, lang: Lang::It, strong: !third && !nounish, third, clitic: None });
        }
        // Verbo inglese in una frase italiana: `skip the tests`, `refactor src/orders.rs`.
        let v = base.filter(|_| !w.noun && !w.adjective && self.opens_object(t, k + 1))?;
        Some(Order { lemma: v.lemma.clone(), lang: Lang::En, strong: false, third: false, clitic: None })
    }

    /// L'ordine in `k`, se il contesto conferma che è un verbo. `first`: niente prima nel pezzo.
    pub(super) fn sure_order(&self, t: &[usize], k: usize, first: bool) -> Option<Order> {
        let order = self.order(t, k)?;
        let w = self.at(t, k)?;
        if order.strong || (order.lang == Lang::It && !w.noun && !w.adjective) || self.opens_object(t, k + 1) {
            return Some(order);
        }
        let Some(next) = self.at(t, k + 1) else {
            let runs =
                matches!(lexicon::action_of(&order.lemma, order.lang), Action::Deliver | Action::Run | Action::Inspect);
            return (order.lang == Lang::It || first || runs).then_some(order);
        };
        let sure = match next.class {
            Class::Punct | Class::And | Class::Or | Class::But | Class::Then | Class::Adverb => true,
            Class::Di => first && lexicon::event_verb(&w.text, order.lang).is_some(),
            Class::Prep => first || order.lang == Lang::En,
            Class::Content if order.lang == Lang::En => !self.heads_a_name(t, k),
            Class::Content => {
                let adjective = next.adjective
                    && !next.noun
                    && !self.at(t, k + 2).is_some_and(|w| w.class == Class::Content && w.nominal());
                let known = lexicon::action_of(&order.lemma, order.lang) != Action::Other;
                !adjective
                    && next.verbs.iter().all(|v| !v.forms.has(Forms::INFINITIVE))
                    && (first || known && next.nominal())
            }
            _ => false,
        };
        sure.then_some(order)
    }

    /// Vero se la parola inglese in `k` è il primo nome di un soggetto o di un nome composto:
    /// `commit messages must…`, `build fails`, `test coverage`.
    pub(super) fn heads_a_name(&self, t: &[usize], k: usize) -> bool {
        if self.at(t, k + 1).is_some_and(|w| within(EN_COMPOUND_TAILS, &w.text))
            && !matches!(self.at(t, k).map(|w| w.text.as_str()), Some("add" | "rename" | "update" | "change" | "set"))
        {
            return true;
        }
        for j in k + 1..t.len() {
            let w = &self.words[t[j]];
            if w.class != Class::Content {
                return w.class == Class::Aux || w.class == Class::Neg || self.governor(t, j).is_some();
            }
            if w.telling() {
                return true;
            }
        }
        false
    }

    /// Infinito italiano (`modificarlo`), o forma base inglese dopo `don't`, `must`, `to`.
    pub(super) fn infinitive(&self, t: &[usize], k: usize) -> Option<Order> {
        let w = self.at(t, k).filter(|w| w.class == Class::Content && w.kind == TokenKind::Word)?;
        let made = |lemma: String, lang, clitic| Some(Order { lemma, lang, strong: true, third: false, clitic });
        if let Some((v, clitic)) = &w.host
            && v.forms.has(Forms::INFINITIVE)
        {
            return made(v.lemma.clone(), Lang::It, clitic.clone());
        }
        if let Some(lemma) = best(&w.verbs, Forms::INFINITIVE) {
            return made(lemma, Lang::It, None);
        }
        let v =
            w.english.as_ref().filter(|v| v.forms.has(Forms::INFINITIVE) && (self.lang == Lang::En || w.foreign()))?;
        made(v.lemma.clone(), Lang::En, None)
    }

    pub(super) fn gerund(&self, t: &[usize], k: usize) -> Option<Order> {
        let w = self.at(t, k).filter(|w| w.class == Class::Content && w.kind == TokenKind::Word)?;
        let made = |lemma: String, lang, clitic| Some(Order { lemma, lang, strong: true, third: false, clitic });
        if let Some((v, clitic)) = &w.host
            && v.forms.has(Forms::GERUND)
        {
            return made(v.lemma.clone(), Lang::It, clitic.clone());
        }
        if let Some(lemma) = best(&w.verbs, Forms::GERUND) {
            return made(lemma, Lang::It, None);
        }
        let v = w.english.as_ref().filter(|v| v.forms.has(Forms::GERUND) && (self.lang == Lang::En || w.foreign()))?;
        made(v.lemma.clone(), Lang::En, None)
    }

    /// Verbo coniugato che descrive (`restituisce`, `ho`, `returns`), con la sua forma base.
    pub(super) fn finite(&self, t: &[usize], k: usize) -> Option<Order> {
        let w = self.at(t, k)?;
        let made = |lemma: String, lang| Some(Order { lemma, lang, strong: false, third: true, clitic: None });
        if w.class == Class::Aux {
            return made(String::new(), self.lang);
        }
        if w.class != Class::Content || w.kind != TokenKind::Word {
            return None;
        }
        let told = Forms::THIRD
            .with(Forms::FIRST)
            .with(Forms::PAST)
            .with(Forms::FUTURE)
            .with(Forms::WE)
            .with(Forms::SUBJUNCTIVE);
        if self.lang == Lang::It || w.english.is_none() {
            return made(best(&w.verbs, told)?, Lang::It);
        }
        let v = w.english.as_ref()?;
        // Una forma base dopo un soggetto è un presente plurale: `tests fail`.
        made(v.lemma.clone(), Lang::En).filter(|_| !v.forms.has(Forms::GERUND))
    }

    /// Vero se la parola in `k` si legge solo come verbo.
    pub(super) fn only_verb(&self, t: &[usize], k: usize) -> bool {
        self.at(t, k).filter(|w| w.kind == TokenKind::Word && w.class == Class::Content).is_some_and(|w| {
            if self.lang == Lang::En && w.english.is_some() {
                let past = Forms::PAST.with(Forms::THIRD);
                return w.english_has(past) && !within(EN_NOUN_VERBS, w.english.as_ref().map_or("", |v| &v.lemma));
            }
            !w.noun && !w.adjective && (!w.verbs.is_empty() || w.host.is_some())
        })
    }

    /// Vero se dopo un nome la parola in `k` non ne fa più parte, perché è il verbo.
    pub(super) fn ends_name(&self, t: &[usize], k: usize) -> bool {
        let w = &self.words[t[k]];
        if w.kind != TokenKind::Word {
            return false;
        }
        if self.only_verb(t, k) {
            return true;
        }
        let object = self
            .class(t, k + 1)
            .is_some_and(|c| matches!(c, Class::Det | Class::Clitic | Class::Object | Class::NoDet));
        if self.lang == Lang::En && w.english.is_some() {
            let third = w.english_has(Forms::THIRD)
                && self.at(t, k + 1).is_some_and(|n| n.kind == TokenKind::Number || n.is_name());
            let base = w.english_has(Forms::IMPERATIVE);
            // `the tests pass`.
            let plural = self.at(t, k - 1).is_some_and(|p| p.text != lexicon::english_singular(&p.text));
            let tells = base
                && plural
                && within(EN_TELLING, &w.text)
                && (self.class(t, k + 1) != Some(Class::Content) || matches!(w.text.as_str(), "need" | "contain"));
            // `the parser handles errors`.
            let acts = !plural
                && w.english.as_ref().is_some_and(|v| v.forms.has(Forms::THIRD) && within(EN_ACTING, &v.lemma))
                && self.class(t, k + 1) == Some(Class::Content);
            return tells
                || acts
                || w.telling()
                || !w.english_has(Forms::GERUND) && (object || third)
                || base && !within(EN_NOUN_VERBS, &w.text);
        }
        let named = |n: &Word| {
            n.is_name() && !w.noun || n.class == Class::Content && (n.capital || lexicon::is_tech_name(&n.text))
        };
        // `la libreria esterna Zod`: un aggettivo, anche se si legge `esternare`.
        let verb = w.verbs.iter().any(|v| {
            v.forms.has(Forms::IMPERATIVE.with(Forms::THIRD))
                && (!w.adjective || lexicon::action_of(&v.lemma, Lang::It) != Action::Other)
        });
        verb && (object || self.at(t, k + 1).is_some_and(named))
    }

    /// Gruppo del nome che comincia in `k`.
    pub(super) fn group(&self, t: &[usize], k: usize) -> Option<Group> {
        let (mut gender, mut number) = (Gender::Unknown, Number::Unknown);
        let (mut negated, mut from, mut lone) = (false, k, None);
        while let Some(w) = self.at(t, from) {
            let counts = w.kind == TokenKind::Number
                && self.at(t, from + 1).is_some_and(|n| {
                    n.kind == TokenKind::Word && n.class == Class::Content && !self.only_verb(t, from + 1)
                });
            let article = match w.class {
                Class::Clitic => matches!(w.text.as_str(), "lo" | "la" | "le" | "l'"),
                Class::Det | Class::Demo | Class::NoDet | Class::All => true,
                Class::Adverb => matches!(w.text.as_str(), "più" | "meno" | "almeno" | "circa"),
                Class::Content => {
                    matches!(w.text.as_str(), "massimo" | "minimo" | "max" | "min")
                        && self.at(t, from + 1).is_some_and(|n| n.kind == TokenKind::Number)
                }
                _ => false,
            };
            if !counts && !article {
                break;
            }
            negated |= w.class == Class::NoDet;
            let (g, n) = determiner_agreement(&w.text);
            gender = if g == Gender::Unknown { gender } else { g };
            number = if n == Number::Unknown { number } else { n };
            if matches!(w.class, Class::All | Class::NoDet)
                || matches!(w.text.as_str(), "altri" | "altre" | "tutti" | "tutte" | "all")
            {
                lone = Some(from);
            }
            from += 1;
        }
        // `any`, il tipo di TypeScript.
        if from > k
            && self.at(t, from - 1).is_some_and(|w| w.text == "any")
            && self.class(t, from) != Some(Class::Content)
        {
            lone = Some(from - 1);
        }
        let mut run: Vec<usize> = Vec::new();
        let mut next = from;
        while let Some(w) = self.at(t, next) {
            let apart = next > from && t[next] != t[next - 1] + 1;
            if w.class == Class::Possessive && !run.is_empty() {
                next += 1;
                continue;
            }
            let governs = !run.is_empty() && w.kind == TokenKind::Word && self.governor(t, next).is_some();
            if w.class != Class::Content
                || apart
                || governs
                || (run.is_empty() && (self.only_verb(t, next) || lone.is_some() && w.telling()))
                || (!run.is_empty() && self.ends_name(t, next))
            {
                break;
            }
            run.push(t[next]);
            next += 1;
        }
        if run.is_empty() {
            // `tutto`, `nulla`, `altro`: il nome è la parola stessa.
            let at = lone?;
            let w = self.at(t, at)?;
            // `nessuno dei test`, `none of the tests`: il nome è quello dopo.
            let of = |g: &Group| g.next > at + 2 || self.class(t, at + 2) == Some(Class::Content);
            if self.class(t, at + 1) == Some(Class::Di)
                && let Some(mut g) = self.group(t, at + 2).filter(of)
            {
                g.term.range.start = self.words[t[k]].range.start;
                g.term.text = self.text[g.term.range.clone()].to_string();
                g.negated |= w.class == Class::NoDet || w.text == "none";
                return Some(g);
            }
            let range = self.words[t[k]].range.start..w.range.end;
            let term = Term {
                lemma: w.text.clone(),
                text: self.text[range.clone()].to_string(),
                range,
                gender: Gender::Unknown,
                number: Number::Unknown,
                technical: w.text == "any",
                qualifiers: Vec::new(),
            };
            let nothing = |w: &Word| w.class == Class::NoDet || matches!(w.text.as_str(), "nothing" | "nulla");
            let negated = (k..=at).any(|j| self.at(t, j).is_some_and(nothing));
            return Some(Group { term, next: at + 1, negated, code: false });
        }
        let (head, kind) = self.head(&run);
        let base = |i: usize, gender: Gender| self.noun_base(&self.words[i], gender);
        let agreeing = kind.unwrap_or(head);
        let (g, n) = if self.words[agreeing].kind == TokenKind::Word {
            lexicon::noun_agreement(&self.words[agreeing].text)
        } else {
            (Gender::Unknown, Number::Unknown)
        };
        let plural =
            self.lang == Lang::En && self.words[agreeing].text != lexicon::english_singular(&self.words[agreeing].text);
        gender = if gender == Gender::Unknown { g } else { gender };
        number = match number {
            Number::Unknown if plural => Number::Plur,
            Number::Unknown => n,
            n => n,
        };
        let w = &self.words[head];
        let lemma = base(head, if kind.is_none() { gender } else { Gender::Unknown });
        let technical = w.is_name()
            || lexicon::is_tech_name(&w.text)
            || lexicon::is_tech_name(&lemma)
            || (w.upper && w.text.len() <= 5);
        let mut qualifiers: Vec<String> =
            run.iter().filter(|i| **i != head).map(|i| self.qualifier_base(&self.words[*i])).collect();
        let mut end = run[run.len() - 1];
        // Complementi: `le firme delle funzioni pubbliche`.
        while self.class(t, next) == Some(Class::Di) && self.infinitive_it(t, next + 1).is_none() {
            let Some(more) = self.group(t, next + 1) else { break };
            qualifiers.push(more.term.lemma);
            qualifiers.extend(more.term.qualifiers);
            next = more.next;
            end = t[next - 1];
        }
        let range = self.words[t[k]].range.start..self.words[end].range.end;
        let term =
            Term { lemma, text: self.text[range.clone()].to_string(), range, gender, number, technical, qualifiers };
        Some(Group { term, next, negated, code: w.is_name() })
    }

    pub(super) fn infinitive_it(&self, t: &[usize], k: usize) -> Option<Order> {
        self.infinitive(t, k).filter(|o| o.lang == Lang::It)
    }

    /// Nome principale fra le parole di un gruppo; se è un identificatore o il nome di una
    /// tecnologia (`la libreria esterna Zod`), anche il nome generico che lo accompagna.
    pub(super) fn head(&self, run: &[usize]) -> (usize, Option<usize>) {
        let word = |i: usize| &self.words[i];
        let base = |i: usize| self.noun_base(word(i), Gender::Unknown);
        let is_kind = |i: usize| word(i).kind == TokenKind::Word && within(NAMED_KINDS, &base(i));
        let brand = |i: usize| {
            let w = word(i);
            w.kind == TokenKind::Word
                && !within(FORMATS, &w.text)
                && (lexicon::is_tech_name(&w.text) || (w.capital && i > 0 && w.foreign()))
        };
        let named = run
            .iter()
            .copied()
            .find(|i| word(*i).is_name() && !within(FORMATS, &word(*i).text.to_lowercase()))
            .or_else(|| {
                let kind = run.iter().copied().find(|i| is_kind(*i))?;
                run.iter().copied().find(|i| *i != kind && brand(*i))
            });
        let plain = |i: &usize| Some(*i) != named && word(*i).kind == TokenKind::Word;
        let head = if self.lang == Lang::It {
            let first = run.iter().position(plain).unwrap_or(0);
            let mut at = first;
            // Aggettivi davanti al nome: `nuove dipendenze`.
            let follows = |n: usize| word(n).adjective || word(n).upper || within(FORMATS, &word(n).text);
            while word(run[at]).adjective
                && run
                    .get(at + 1)
                    .is_some_and(|n| plain(n) && word(*n).nominal() && !(word(run[at]).noun && follows(*n)))
            {
                at += 1;
            }
            // Nomi composti inglesi: `pull request`, `feature flag`.
            let mixed = |n: usize| self.text[word(n).range.clone()].chars().skip(1).any(char::is_uppercase);
            while word(run[at]).foreign()
                && !mixed(run[at])
                && run
                    .get(at + 1)
                    .is_some_and(|n| plain(n) && word(*n).foreign() && !word(*n).upper && !word(*n).capital)
            {
                at += 1;
            }
            run[at]
        } else {
            let states = "stable unchanged untouched intact compatible backward-compatible backwards-compatible \
                 as-is simple small clean short alone faster slower simpler cleaner smaller shorter safer clearer \
                 readable minimal consistent private public optional empty green open";
            let noun = |i: &usize| plain(i) && !within(states, &word(*i).text);
            run.iter().rev().copied().find(noun).or(run.iter().rev().copied().find(plain)).unwrap_or(run[0])
        };
        match named {
            Some(n) if n != head => (n, Some(head).filter(|h| plain(h))),
            _ => (head, None),
        }
    }

    pub(super) fn noun_base(&self, w: &Word, gender: Gender) -> String {
        match w.kind {
            TokenKind::Word => lexicon::noun_lemma(&w.text, self.lang, gender),
            _ => w.text.clone(),
        }
    }

    pub(super) fn qualifier_base(&self, w: &Word) -> String {
        let adjective =
            (w.kind == TokenKind::Word && w.adjective && !w.noun && w.english.is_none() && self.lang == Lang::It)
                .then(|| lexicon::italian_adjective(&w.text));
        adjective.flatten().unwrap_or_else(|| self.noun_base(w, Gender::Unknown))
    }
}

/// Forma base preferita fra le letture con `forms`: quella di un verbo con una classe d'azione.
pub(super) fn best(verbs: &[VerbForm], forms: Forms) -> Option<String> {
    let mut found = verbs.iter().filter(|v| v.forms.has(forms));
    let first = found.clone().next()?;
    Some(found.find(|v| lexicon::action_of(&v.lemma, Lang::It) != Action::Other).unwrap_or(first).lemma.clone())
}

/// Genere e numero detti dall'articolo, dal dimostrativo o dalla preposizione articolata.
pub(super) fn determiner_agreement(word: &str) -> (Gender, Number) {
    use Gender::{Fem, Masc};
    use Number::{Plur, Sing};
    match word {
        "il" | "lo" | "un" | "uno" | "nessun" | "nessuno" | "questo" | "quello" | "quel" | "del" | "dello" | "al"
        | "nel" | "sul" | "dal" | "nello" | "sullo" | "allo" | "mio" | "tuo" | "suo" | "nostro" | "alcun" => {
            (Masc, Sing)
        }
        "la" | "una" | "un'" | "nessuna" | "nessun'" | "questa" | "quella" | "della" | "alla" | "nella" | "sulla"
        | "dalla" | "mia" | "tua" | "sua" | "nostra" | "alcuna" | "tutta" => (Fem, Sing),
        "i" | "gli" | "questi" | "quelli" | "quei" | "quegli" | "dei" | "degli" | "ai" | "agli" | "nei" | "negli"
        | "sui" | "sugli" | "alcuni" | "tutti" | "altri" => (Masc, Plur),
        "le" | "queste" | "quelle" | "delle" | "alle" | "nelle" | "sulle" | "alcune" | "tutte" | "altre" => (Fem, Plur),
        "l'" | "dell'" | "all'" | "nell'" | "sull'" | "quest'" | "quell'" | "ogni" | "qualsiasi" | "a" | "an"
        | "this" | "that" | "each" | "every" => (Gender::Unknown, Sing),
        "these" | "those" | "all" | "many" | "several" | "both" => (Gender::Unknown, Plur),
        _ => (Gender::Unknown, Number::Unknown),
    }
}
