//! Letture delle parole di una frase: verbo, nome, aggettivo, e i gruppi di un nome.

use std::ops::Range;

use crate::entity::i18n::Lang;

use super::super::extract::{TokenKind, tokens};
use super::super::lexicon::{self, Enclitic, Forms, VerbForm};
use super::super::{Action, Gender, Number, Term};
use super::words::{Class, Gov, Phrases, class_of, environments, governors, other};
use crate::entity::prompt::spell_rank;

/// Nomi inglesi che ne precisano un altro anche in coppia: `build and release scripts` è un nome solo.
const EN_MODIFIERS: &str = "admin after api auth backend before build cache client commit configuration create cron \
     debug delete deploy design desktop dev development download e2e error export format frontend get import input \
     install integration light dark lint local log login logout mobile output page patch post preview private prod \
     production public pull push put query read release remote request response server setup shutdown signin signout \
     signup staging start startup stop success teardown test unit update upload user validation warning write";
/// Parole in `-ing` che di solito sono nomi: `senza warning`, `no logging`.
const ING_NOUNS: &str = "binding building caching heading logging mapping meeting nesting padding polling routing \
     setting spacing streaming string styling typing warning";
/// Aggettivi inglesi in coda a un nome che ne dicono lo stato (`keep the API unchanged`), non parti del nome.
const EN_STATES: &str = "stable unchanged untouched intact compatible backward-compatible backwards-compatible as-is \
     simple small clean short alone faster slower simpler cleaner smaller shorter safer clearer readable minimal \
     consistent private public optional empty green open";
/// Verbi inglesi che dopo un luogo in apertura reggono la richiesta anche senza articolo: `in the backend use Rust`.
const EN_LEADS: &str = "add avoid create display fix implement keep make prefer print put remove rename replace return \
     show throw use write";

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
     handler sidebar header footer checkout login dashboard home homepage gateway scheduler database cli lexer mobile";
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

pub(super) fn is_state(word: &str) -> bool {
    let able = word.len() > 6 && (word.ends_with("able") || word.ends_with("ible"));
    within(EN_STATES, word) || able && !matches!(word, "variable" | "executable" | "deliverable")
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

    /// `warning`, `logging`: un nome, non un gerundio.
    pub(super) fn is_ing_noun(&self) -> bool {
        within(ING_NOUNS, &self.text)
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
            // `private functions`: in inglese una parola comune non è un verbo italiano.
            let italian = lang == Lang::It || spell_rank::common(Lang::En).binary_search(&t.text.as_str()).is_err();
            let verbs = if content && italian { lexicon::italian_verbs(&t.text) } else { Vec::new() };
            // `USA` è un paese, `usa` un verbo.
            let noun = content && !lexicon::italian_nouns(&t.text).is_empty() && (t.text != "usa" || t.upper);
            let adjective = content && lexicon::italian_adjective(&t.text).is_some();
            words.push(Word {
                range: t.range,
                host: if content && italian && verbs.is_empty() { lexicon::split_enclitic(&t.text) } else { None },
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
            // `modifica non più di 3 file`.
            Class::Neg | Class::NoDet => first && self.more_than(t, k + 1).is_some(),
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
        // `senza warning`, `without breaking changes`.
        let named = w.is_ing_noun() && !self.opens_object(t, k + 1)
            || w.text == "breaking" && self.at(t, k + 1).is_some_and(|n| n.text.starts_with("change"));
        if named {
            return None;
        }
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

    /// `più di 3`, `non oltre 3`, `no more than 3` in `k`: posto del numero.
    pub(super) fn more_than(&self, t: &[usize], k: usize) -> Option<usize> {
        let is = |k: usize, words: &str| self.at(t, k).is_some_and(|w| within(words, &w.text));
        let from = k + usize::from(is(k, "non no not"));
        let next = if is(from, "più more") && is(from + 1, "di than") {
            from + 2
        } else if from > k && is(from, "oltre over") {
            from + 1
        } else {
            return None;
        };
        self.at(t, next).is_some_and(is_count).then_some(next)
    }

    /// `al massimo 3`, `at most two`, `up to 5` in `k`: posto del numero.
    pub(super) fn at_most(&self, t: &[usize], k: usize) -> Option<usize> {
        let word = |k: usize| self.at(t, k).map_or("", |w| w.text.as_str());
        let limit = matches!(
            (word(k), word(k + 1)),
            ("al", "massimo" | "minimo") | ("at", "most" | "least") | ("up", "to") | ("fino", "a")
        );
        (limit && self.at(t, k + 2).is_some_and(is_count)).then_some(k + 2)
    }

    /// Prima parola dopo `senza`, `without`, `with no` in `k`, se comincia un nome e non un'azione
    /// (`senza toccare`).
    pub(super) fn without(&self, t: &[usize], k: usize) -> Option<usize> {
        let w = self.at(t, k)?;
        let next = k + 1;
        let opens = match w.text.as_str() {
            "senza" | "without" => self.infinitive_it(t, next).is_none() && self.gerund(t, next).is_none(),
            "with" | "con" => self.class(t, next) == Some(Class::NoDet),
            _ => false,
        };
        (opens && self.group(t, next).is_some()).then_some(next)
    }

    /// Vero se tutto il pezzo è `senza test né commenti`: un divieto senza verbo.
    pub(super) fn bare_ban(&self, t: &[usize]) -> Option<usize> {
        let from = self.without(t, 0)?;
        let event = self.event(t, from).is_some_and(|(_, _, next, whole)| {
            whole || self.class(t, next).is_none_or(|c| matches!(c, Class::Prep | Class::Punct))
        });
        let named =
            |k: usize| self.class(t, k) != Some(Class::Aux) && !self.only_verb(t, k) && self.governor(t, k).is_none();
        (!event && (from..t.len()).all(named)).then_some(from)
    }

    /// Dove finisce il luogo messo davanti in `k` (`nel frontend` in `nel frontend React`) quando
    /// quello che segue è un nome, non un verbo: prima parola dopo.
    pub(super) fn place_end(&self, t: &[usize], k: usize) -> Option<usize> {
        use Class::{All, Clitic, Content, Demo, Det, Di, NoDet, Only, Prep};
        if self.class(t, k) != Some(Prep) {
            return None;
        }
        let mut first = k + 1;
        while self.class(t, first).is_some_and(|c| matches!(c, Det | Demo | Clitic)) {
            first += 1;
        }
        let word = |j: usize| self.at(t, j).filter(|w| w.class == Content);
        word(first)?;
        let mut j = first + 1;
        // `nel file src/api.rs`.
        let kinds = "file modulo module cartella folder directory componente component classe class funzione function \
             servizio service script crate package pacchetto pagina page";
        if self.at(t, first).is_some_and(|w| within(kinds, &w.text)) && word(j).is_some_and(Word::is_name) {
            j += 1;
        }
        while word(j).is_some_and(|w| w.kind == TokenKind::Word && !w.capital && !w.upper && !lexicon::is_tool(&w.text))
        {
            if self.sure_order(t, j, true).is_some_and(|o| o.strong) {
                return None;
            }
            j += 1;
        }
        let object = |c: Class| matches!(c, All | Clitic | Content | Demo | Det | NoDet | Only);
        if self.class(t, j) == Some(Di) {
            return None;
        }
        if self.class(t, j).is_some_and(object) {
            let ordered = self.sure_order(t, j, true).is_some() || self.governor(t, j).is_some();
            return (!ordered).then_some(j);
        }
        // `nel lexer logos`: l'ultimo nome è la cosa, se non è un aggettivo del primo.
        let last = word(j - 1).filter(|w| j - first >= 2 && !(w.adjective && !w.noun));
        last.map(|_| j - 1)
    }

    /// Dove finisce il luogo o l'ambiente che comincia in `k`, se è riconoscibile come tale:
    /// `in produzione`, `nel parser`, `in api.rs`.
    pub(super) fn place_at(&self, t: &[usize], k: usize) -> Option<usize> {
        if let Some((len, _)) = self.phrase(environments(), t, k) {
            return Some(k + len);
        }
        let place = self.at(t, k).filter(|w| w.class == Class::Prep && within(super::draft::PLACES, &w.text));
        let g = place.and_then(|_| self.group(t, k + 1))?;
        (g.code || within(COMPONENTS, &g.term.lemma)).then_some(g.next)
    }

    /// `SQLite nei test` tutto intero: un oggetto con il suo luogo, e il verbo di prima.
    pub(super) fn object_there(&self, t: &[usize], k: usize) -> Option<usize> {
        let g = self.group(t, k).filter(|g| !g.negated)?;
        self.place_at(t, g.next)
    }

    /// Vero se la parola inglese in `k` è il verbo dopo un luogo in apertura senza virgola: `in the
    /// backend use Rust`, `in the user update endpoint return 404`.
    fn follows_place(&self, t: &[usize], k: usize) -> bool {
        let base = |j: usize| self.at(t, j).filter(|w| w.english_has(Forms::IMPERATIVE) && w.kind == TokenKind::Word);
        let Some(w) = base(k).filter(|_| self.lang == Lang::En) else { return false };
        let Some(prep) = (0..k).rev().find(|j| self.class(t, *j) != Some(Class::Content)) else { return false };
        let prep = if self.class(t, prep) == Some(Class::Det) { prep.wrapping_sub(1) } else { prep };
        let opens = self.class(t, prep) == Some(Class::Prep)
            && (0..prep).all(|j| self.class(t, j).is_some_and(|c| matches!(c, Class::Adverb | Class::Punct)));
        if !opens || self.class(t, k - 1) != Some(Class::Content) {
            return false;
        }
        let sure = |j: usize| base(j).is_some() && self.opens_object(t, j + 1);
        let later = (k + 1..t.len()).take_while(|j| self.class(t, *j) == Some(Class::Content)).any(sure);
        sure(k) || within(EN_LEADS, &w.text) && !later && self.class(t, k + 1) == Some(Class::Content)
    }

    /// `build and release scripts` in `k`: due nomi che ne precisano un terzo. Dà la prima parola
    /// dopo il nome intero.
    pub(super) fn paired_name(&self, t: &[usize], k: usize) -> Option<usize> {
        if self.lang != Lang::En || k == 0 {
            return None;
        }
        let modifier = |j: usize| self.at(t, j).is_some_and(|w| within(EN_MODIFIERS, &w.text));
        let joined = self.at(t, k + 1).is_some_and(|w| matches!(w.text.as_str(), "and" | "or" | "/" | "&"));
        if !joined || !modifier(k) || !modifier(k + 2) {
            return None;
        }
        let mut next = k + 3;
        while self.at(t, next).is_some_and(|w| w.class == Class::Content && w.kind == TokenKind::Word)
            && !self.ends_name(t, next)
            && self.governor(t, next).is_none()
        {
            next += 1;
        }
        // Prima ci vuole un articolo o un verbo: `build and test everything` sono due ordini.
        let led = matches!(self.class(t, k - 1), Some(Class::Det | Class::Demo | Class::Content | Class::Prep));
        (next > k + 3 && led).then_some(next)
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
        if self.only_verb(t, k) || self.follows_place(t, k) {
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
        // `assicurati che la build passi`.
        let wished = w.noun
            && w.has(Forms::SUBJUNCTIVE)
            && self.class(t, k + 1).is_none_or(|c| !matches!(c, Class::Content | Class::Di))
            && self.class(t, k - 1) == Some(Class::Content)
            && (0..k)
                .rev()
                .find(|j| !matches!(self.class(t, *j), Some(Class::Content | Class::Det | Class::Clitic)))
                .is_some_and(|j| self.at(t, j).is_some_and(|w| w.text == "che"));
        wished || verb && (object || self.at(t, k + 1).is_some_and(named))
    }

    /// Gruppo del nome che comincia in `k`.
    pub(super) fn group(&self, t: &[usize], k: usize) -> Option<Group> {
        let (mut gender, mut number) = (Gender::Unknown, Number::Unknown);
        let (mut negated, mut from, mut lone) = (false, k, None);
        while let Some(w) = self.at(t, from) {
            let counts = (w.kind == TokenKind::Number || w.class == Class::Content && is_count(w))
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
        if let Some(end) = self.paired_name(t, from) {
            run.extend((from..end).filter(|j| *j != from + 1).map(|j| t[j]));
            next = end;
        }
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
            let noun = |i: &usize| plain(i) && !is_state(&word(*i).text);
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

/// Un numero, in cifre o in lettere.
fn is_count(w: &Word) -> bool {
    let spelled = "un uno una due tre quattro cinque sei sette otto nove dieci venti cento one two three four five six \
         seven eight nine ten twenty";
    w.kind == TokenKind::Number || within(spelled, &w.text)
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
