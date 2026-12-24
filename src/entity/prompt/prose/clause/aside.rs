//! Condizioni, tempi, eccezioni, cause e scopi, e i punti in cui comincia un'altra proposizione.

use std::ops::Range;

use crate::entity::i18n::Lang;

use super::super::extract::TokenKind;
use super::super::lexicon::{self, Forms};
use super::super::{Action, Condition, ConditionKind, Gender, Number, Term};
use super::draft::PLACES;
use super::reader::{EN_NOUN_VERBS, GERUND_REQUESTS, Group, Order, Reader, Word, best, within};
use super::words::{Class, Gov, Mark, environments, marks};

/// Cose di cui si serve chi lavora: `senza X` le vieta sempre.
const MEANS: &str = "asterisco abbreviazione boilerplate bullet chiacchiera code codice snippet crate dependency \
     dipendenza emoji emoticon \
     esempio example explanation fronzolo framework hack introduction introduzione libreria library macro markdown \
     mock monkeypatch orm package pacchetto placeholder plugin polyfill preamble preambolo premessa scorciatoia \
     shortcut spiegazione stub unwrap workaround";
/// Cose che il codice può avere o no: `le funzioni senza test` le descrive, `implementa la ricerca senza test`
/// le vieta.
const TRAITS: &str = "commento comment docstring documentation documentazione errore error log logging migration \
     migrazione test testing tipo type warning";

const WORKING: &str = "funzionare work girare partire start load caricare comportare behave";

/// Parole della frase che non sono la richiesta, ma dicono quando, perché o a che scopo vale.
pub(super) struct Aside {
    pub(super) span: Range<usize>,
    /// Parole della formula che la apre: `al posto di`.
    pub(super) opening: usize,
    /// `None` per cause, concessioni e scopi.
    pub(super) condition: Option<Condition>,
    /// Viene prima della richiesta che limita, e vale anche per quelle coordinate.
    pub(super) leading: bool,
}

fn named_in(term: &Term, list: &str) -> bool {
    within(list, &term.lemma) || term.qualifiers.iter().any(|q| within(list, q))
}

pub(super) fn separates(class: Class) -> bool {
    matches!(class, Class::Punct | Class::And | Class::Or | Class::But | Class::Then)
}

impl Reader<'_> {
    /// Formula che apre una condizione, una causa o uno scopo in `k`.
    pub(super) fn mark(&self, k: usize) -> Option<(usize, Mark)> {
        let t = &self.all;
        let before = k.checked_sub(1).and_then(|p| self.at(t, p));
        let after = |c: Class| before.is_some_and(|w| w.class == c);
        let Some((len, mark)) = self.phrase(marks(), t, k) else {
            // Scopo: `per evitare errori`, `to validate the input`.
            let purpose = match self.at(t, k)?.text.as_str() {
                "per" => {
                    let from = if self.class(t, k + 1) == Some(Class::Neg) { k + 2 } else { k + 1 };
                    self.infinitive_it(t, from).is_some()
                }
                "to" => {
                    let wished = self.governor(t, 0).is_some_and(|(_, g)| g == Gov::Wrap);
                    let leads = k > 0
                        && self.order(t, k - 1).is_some_and(|o| lexicon::action_of(&o.lemma, o.lang) == Action::Other);
                    // `I'm going to deploy it`.
                    let going = before.is_some_and(|w| w.text == "going");
                    !wished
                        && !leads
                        && !going
                        && !after(Class::Neg)
                        && !after(Class::Ask)
                        && self.infinitive(t, k + 1).is_some_and(|o| o.lang == Lang::En)
                }
                _ => false,
            };
            return purpose.then_some((1, (None, false)));
        };
        let next = self.class(t, k + len);
        let ends = next.is_none_or(|c| c == Class::Punct);
        let kept = match self.at(t, k)?.text.as_str() {
            "se" | "if" | "quando" | "when" if len == 1 && self.asks_about(k) => return Some((1, (None, true))),
            // `the before and after numbers`.
            "after" | "before" if after(Class::Det) || k > 1 && self.words[k - 2].text == "before" => false,
            "dopo" | "after" | "before" | "once" | "salvo" => !ends,
            "appena" => !ends && !after(Class::Aux),
            "else" => !after(Class::All),
            // `unless I say otherwise`.
            "otherwise" | "altrimenti" => !ends || !after(Class::Content),
            // `non toccare nulla fuori da src/`, `non pushare senza chiedere`: solo dopo un divieto.
            "fuori" | "al" | "outside" | "senza" | "without" if mark.0 == Some(ConditionKind::Except) => {
                !ends && self.forbids_before(k)
            }
            "una" => len > 2 || next.is_some_and(|c| matches!(c, Class::Content | Class::Det | Class::Clitic)),
            "esclusi" | "escluse" | "escluso" | "esclusa" => !ends,
            _ => true,
        };
        kept.then_some((len, mark))
    }

    /// Vero se fra l'ultimo segno e `k` c'è un divieto.
    fn forbids_before(&self, k: usize) -> bool {
        let from = (0..k).rev().find(|p| separates(self.words[*p].class)).map_or(0, |p| p + 1);
        self.is_negated(&self.all, from, k)
    }

    /// Vero se la parola prima di `k` è un verbo che regge una domanda: `verifica se`, `check if`.
    pub(super) fn asks_about(&self, k: usize) -> bool {
        let t = &self.all;
        let Some(mut p) = k.checked_sub(1) else { return false };
        if p > 0 && matches!(self.words[p].class, Class::Object | Class::Clitic) || self.words[p].text == "me" {
            p = p.saturating_sub(1);
        }
        let opens = p == 0
            || !matches!(
                self.words[p - 1].class,
                Class::Det | Class::Clitic | Class::Content | Class::Prep | Class::Di
            );
        let asks = |o: Order| {
            let asking = ["chiedere", "sapere", "decidere", "vedere", "ask", "know", "see", "decide", "wonder", "tell"];
            lexicon::action_of(&o.lemma, o.lang) == Action::Inspect || asking.contains(&o.lemma.as_str())
        };
        let to_verb = p > 0 && matches!(self.words[p - 1].text.as_str(), "to" | "di" | "a" | "per");
        (opens || to_verb) && self.order(t, p).or_else(|| self.infinitive(t, p)).is_some_and(asks)
    }

    pub(super) fn asides(&self) -> Vec<Aside> {
        let mut out: Vec<Aside> = Vec::new();
        let mut k = 0;
        while k < self.words.len() {
            if let Some((len, _)) = self.governor(&self.all, k) {
                k += len;
                continue;
            }
            let lead = |p: usize| separates(self.words[p].class) || self.words[p].class == Class::Adverb;
            if self.words[k].text.starts_with("esclus") && self.mark(k).is_none() {
                // `modifica tutto, test esclusi`.
                let from = (0..k).rev().find(|p| separates(self.words[*p].class)).map(|p| p + 1);
                if let Some(from) = from.filter(|f| *f < k && out.last().is_none_or(|a| a.span.end <= *f)) {
                    let mut condition = self.condition(ConditionKind::Except, from..k + 1, 0);
                    condition.lemmas.pop();
                    out.push(Aside { span: from..k + 1, opening: 0, condition: Some(condition), leading: false });
                }
            }
            let Some((len, (kind, mut finite))) = self.mark(k) else {
                k += 1;
                continue;
            };
            let leading = k == 0 || lead(k - 1);
            let mut from = k + len;
            // `tranne quando`: una formula sola.
            if let Some((more, (_, inner))) = self.mark(from).filter(|(_, (k, _))| *k != Some(ConditionKind::Except)) {
                from += more;
                finite = inner;
            }
            let end = self.aside_end(from, kind, finite, leading).max(from.min(self.words.len()));
            // `per sostituire lodash`: il verbo dello scopo non è un nome.
            let purpose = kind.is_none() && len == 1 && self.infinitive(&self.all, from).is_some();
            let opening = (from - k + usize::from(purpose)).min(end - k);
            let mut condition = kind.map(|kind| self.condition(kind, k..end, from - k));
            // `finché i test non passano`: vale prima che passino.
            if let Some(c) = condition.as_mut().filter(|c| c.negated && self.words[k].text.starts_with("fin")) {
                (c.kind, c.negated) = (ConditionKind::Before, false);
            }
            out.push(Aside { span: k..end, opening, condition, leading });
            k = end;
        }
        out
    }

    /// Prima parola dopo quelle della condizione, il cui contenuto comincia a `from`.
    pub(super) fn aside_end(&self, from: usize, kind: Option<ConditionKind>, finite: bool, leading: bool) -> usize {
        let t = &self.all;
        // `alla fine riassumi…`: la formula basta da sola, se non segue `di`.
        let whole = ["fine", "termine", "end"].contains(&self.words[from - 1].text.as_str());
        if kind == Some(ConditionKind::Otherwise) || whole && self.class(t, from) != Some(Class::Di) {
            return from;
        }
        // Una condizione con il verbo non finisce prima di averlo letto (`se necessario` non ne ha).
        let mut told =
            !finite || self.words.get(from).is_some_and(|w| w.adjective && !w.noun || self.participle(w).is_some());
        let mut comma = None;
        let mut k = from;
        while k < t.len() {
            let w = &self.words[k];
            if separates(w.class) {
                let next = self.after_separators(k);
                let joined = matches!(w.class, Class::And | Class::Or);
                let otherwise = self.mark(next).is_some_and(|(_, (kind, _))| kind == Some(ConditionKind::Otherwise));
                if w.text == ")"
                    || otherwise
                    || (told && !(leading && joined) && self.starts(t, next, !joined, !joined))
                {
                    return k;
                }
                if w.class == Class::Punct {
                    comma.get_or_insert(k);
                }
                k = next;
                continue;
            }
            if k > from {
                let except = kind == Some(ConditionKind::Except) && w.class == Class::Rel;
                if except && (self.governor(t, k + 1).is_some() || self.class(t, k + 1) == Some(Class::Neg)) {
                    return k;
                }
                if self.mark(k).is_some_and(|(_, (kind, _))| !leading || kind == Some(ConditionKind::Otherwise)) {
                    return k;
                }
                if told && leading && self.resumes(k) {
                    return k;
                }
            }
            told |= self.tells(k);
            k += 1;
        }
        // Senza una richiesta riconosciuta dopo, la prima virgola.
        comma.filter(|_| leading).unwrap_or(t.len())
    }

    pub(super) fn after_separators(&self, mut k: usize) -> usize {
        while self.words.get(k).is_some_and(|w| separates(w.class)) {
            k += 1;
        }
        k
    }

    /// Vero se in `k`, dentro una condizione e senza virgola, comincia la richiesta: `se l'ordine
    /// non esiste restituisci 404`.
    pub(super) fn resumes(&self, k: usize) -> bool {
        use Class::{Always, And, Ask, Aux, Clitic, Demo, Det, Di, Neg, Never, NoDet, Or, Prep, Rel, Subject};
        let previous = self.words[k - 1].class;
        if matches!(
            previous,
            Always | And | Ask | Aux | Clitic | Demo | Det | Di | Neg | Never | NoDet | Or | Prep | Rel | Subject
        ) {
            return false;
        }
        let t = &self.all;
        // `se devi aggiungere una dipendenza`: l'infinito è ancora della condizione.
        if self.infinitive_it(t, k).is_some() {
            return false;
        }
        let clear = self.lang == Lang::It
            || self.words[k].class != Class::Content
            || self.opens_object(t, k + 1)
            || matches!(self.words[k].text.as_str(), "use" | "add" | "create" | "keep" | "make" | "remove")
            || k + 1 == t.len();
        // `dopo il login l'utente vede la dashboard`.
        let named = matches!(self.words[k].class, Det | Clitic) && self.has_subject(t, k);
        named || clear && self.starts(t, k, false, true)
    }

    /// Vero se la parola in `k` è il verbo di una frase subordinata.
    pub(super) fn tells(&self, k: usize) -> bool {
        let w = &self.words[k];
        let previous = k.checked_sub(1).map(|p| &self.words[p]);
        if w.class != Class::Content {
            return w.class == Class::Aux;
        }
        let named = previous.is_some_and(|p| {
            matches!(p.class, Class::Det | Class::Clitic | Class::Di | Class::Prep | Class::Demo | Class::NoDet)
        });
        if self.lang == Lang::En && w.english.is_some() {
            let noun = within(EN_NOUN_VERBS, w.english.as_ref().map_or("", |v| &v.lemma));
            let after_name = previous.is_some_and(|p| {
                matches!(p.class, Class::Content | Class::Subject | Class::Object | Class::Neg | Class::Aux)
            });
            return !w.english_has(Forms::GERUND) && !named && (!noun || after_name);
        }
        let forms =
            [Forms::THIRD, Forms::SECOND, Forms::FIRST, Forms::PAST, Forms::FUTURE, Forms::WE, Forms::SUBJUNCTIVE];
        forms.iter().any(|f| w.has(*f)) && !(named && (w.noun || w.adjective))
    }

    /// Forma maschile di un participio: `aggiornata` → `aggiornare`.
    pub(super) fn participle(&self, w: &Word) -> Option<Order> {
        let made = |lemma: String, lang| Some(Order { lemma, lang, strong: false, third: false, clitic: None });
        if w.class != Class::Content || w.kind != TokenKind::Word {
            return None;
        }
        if let Some(lemma) = best(&w.verbs, Forms::PARTICIPLE) {
            return made(lemma, Lang::It);
        }
        let v = w.english.as_ref().filter(|v| v.forms.has(Forms::PARTICIPLE))?;
        made(v.lemma.clone(), Lang::En)
    }

    /// Come [`Reader::participle`], dopo `be`: anche le forme uguali alla base (`must be read`) e i verbi
    /// che il lessico non ha (`should never be swallowed`).
    pub(super) fn passive(&self, w: &Word) -> Option<Order> {
        let known = self.participle(w);
        if known.is_some() || self.lang == Lang::It || w.class != Class::Content || w.kind != TokenKind::Word {
            return known;
        }
        let same = within("cast cut hit put read reset run set split", &w.text).then(|| w.text.clone());
        let unknown = w.text.strip_suffix("ed").filter(|s| s.len() > 3 && w.english.is_none()).map(str::to_string);
        same.or(unknown).map(|lemma| Order { lemma, lang: Lang::En, strong: false, third: false, clitic: None })
    }

    /// Condizione nelle parole `span`; le prime `opening` sono la formula che la apre.
    pub(super) fn condition(&self, kind: ConditionKind, span: Range<usize>, opening: usize) -> Condition {
        let end = span.clone().rev().find(|i| !separates(self.words[*i].class)).map_or(span.end, |i| i + 1);
        let words = &self.words[(span.start + opening).min(end)..end];
        let range = self.words[span.start].range.start..self.words[end - 1].range.end;
        Condition {
            kind,
            text: self.text[range.clone()].to_string(),
            range,
            negated: words.iter().any(|w| matches!(w.class, Class::Neg | Class::Never | Class::NoDet)),
            lemmas: (0..words.len())
                .filter(|i| words[*i].class == Class::Content)
                .map(|i| self.base_form(&words[i], i > 0 && words[i - 1].class == Class::Aux))
                .collect(),
        }
    }

    /// Forma base di una parola di contenuto; dopo `è` un aggettivo resta tale (`vuota`).
    pub(super) fn base_form(&self, w: &Word, after_aux: bool) -> String {
        if after_aux && w.adjective && self.participle(w).is_none() {
            return self.qualifier_base(w);
        }
        if w.kind != TokenKind::Word || w.noun || lexicon::is_tech_name(&w.text) {
            return self.noun_base(w, Gender::Unknown);
        }
        let english = w.english.as_ref().filter(|_| self.lang == Lang::En || w.foreign());
        let modal = w
            .verbs
            .iter()
            .find(|v| ["dovere", "potere", "volere", "fare", "dare", "andare", "stare"].contains(&v.lemma.as_str()));
        let verb = english.or(modal).or(w.verbs.first()).or(w.host.as_ref().map(|(v, _)| v));
        verb.map_or_else(|| self.qualifier_base(w), |v| v.lemma.clone())
    }

    // -----------------------------------------------------------------------------------------
    // Dove comincia un'altra proposizione
    // -----------------------------------------------------------------------------------------

    /// Vero se in `k` comincia una proposizione con la sua azione. `subjects`: anche con un
    /// soggetto davanti (`l'endpoint restituisce`); `first`: niente di dubbio prima.
    pub(super) fn starts(&self, t: &[usize], mut k: usize, subjects: bool, first: bool) -> bool {
        use Class::{Adverb, Always, Clitic, May, Neg, Never, NoDet, Only, Subject, Then};
        while self.class(t, k).is_some_and(|c| matches!(c, Adverb | Always | May | Only | Then)) {
            k += 1;
        }
        if self.governor(t, k).is_some() {
            return true;
        }
        // `in produzione usa…`, `nel parser aggiungi…`.
        let place = self
            .phrase(environments(), t, k)
            .map(|(len, _)| k + len)
            .or_else(|| self.group(t, k + 1).filter(|_| self.class(t, k) == Some(Class::Prep)).map(|g| g.next));
        if let Some(mut next) = place {
            while self.class(t, next).is_some_and(separates) {
                next += 1;
            }
            // `in produzione manca la chiave` racconta: vale solo un verbo di richiesta.
            let asks = |o: &Order| o.strong || !o.third || lexicon::action_of(&o.lemma, o.lang) != Action::Other;
            return self.sure_order(t, next, true).as_ref().is_some_and(asks) || subjects && self.speaks(t, next);
        }
        match self.class(t, k) {
            None => return false,
            Some(NoDet) => return subjects && self.group(t, k).is_some_and(|g| g.negated),
            Some(Neg | Never) => {
                while self.class(t, k).is_some_and(|c| matches!(c, Adverb | Neg | Never | Clitic))
                    || self.at(t, k).is_some_and(|w| w.text == "to")
                {
                    k += 1;
                }
                return self.infinitive(t, k).is_some()
                    || self.governor(t, k).is_some()
                    || subjects && self.finite(t, k).is_some();
            }
            // `lo faccio io`, `me ne occupo io`, `I'll do it`.
            Some(Clitic | Subject) if subjects && self.speaks(t, k) => return true,
            Some(Clitic) if matches!(self.at(t, k).map(|w| w.text.as_str()), Some("mi" | "ci")) => k += 1,
            _ => {}
        }
        self.sure_order(t, k, first).is_some()
            || self.infinitive_it(t, k).is_some()
            || (subjects && self.has_subject(t, k))
    }

    /// Vero se in `k` c'è un nome seguito dal suo verbo: `i test devono`, `the endpoint returns`.
    pub(super) fn has_subject(&self, t: &[usize], k: usize) -> bool {
        let Some(mut g) = self.group(t, k) else { return false };
        // `la pagina si blocca`, `i test li scrivo io`.
        while self.class(t, g.next) == Some(Class::Clitic) {
            g.next += 1;
        }
        let verb = self.class(t, g.next).is_some_and(|c| matches!(c, Class::Aux | Class::Neg));
        verb || self.governor(t, g.next).is_some() || (self.only_verb(t, g.next) && self.finite(t, g.next).is_some())
    }

    /// Vero se in `k` parla una persona, con il verbo coniugato dopo i pronomi: `lo faccio io`, `me ne
    /// occupo io`, `I'll do it`.
    fn speaks(&self, t: &[usize], k: usize) -> bool {
        let mut next = k;
        while self.class(t, next).is_some_and(|c| matches!(c, Class::Clitic | Class::Subject)) {
            next += 1;
        }
        if self.lang == Lang::En {
            return matches!(self.at(t, k).map(|w| w.text.as_str()), Some("i" | "we"))
                && self.class(t, next) == Some(Class::Aux);
        }
        self.only_verb(t, next) && self.finite(t, next).is_some()
    }

    /// Vero se `senza X` in `k` è un divieto per la richiesta (`implementa la ricerca senza test`) e non
    /// un attributo del nome prima (`elimina i file senza estensione`).
    fn bans_name(&self, t: &[usize], from: usize, k: usize) -> bool {
        let Some(at) = self.without(t, k) else { return false };
        // `senza la mia conferma`, `without a config file`: una cosa precisa, non un divieto.
        let Some(g) = self.group(t, at) else { return false };
        let one = named_in(&g.term, MEANS) && self.at(t, at).is_some_and(|w| within("a an un uno una un'", &w.text));
        if self.class(t, at).is_some_and(|c| matches!(c, Class::Det | Class::Clitic | Class::Demo))
            && !self.at(t, at).is_some_and(|w| within("any alcun alcuna alcun' altri altre other", &w.text))
            && !one
        {
            return false;
        }
        // `senza nuove dipendenze`, `without additional libraries`.
        let news = ["nuovo", "ulteriore", "aggiuntivo", "new", "additional", "extra", "altro", "other", "breaking"];
        let added = g.term.qualifiers.iter().any(|q| news.contains(&q.as_str()));
        let named = |list: &str| named_in(&g.term, list);
        let means = added || g.code || lexicon::is_tool(&g.term.lemma) || named(MEANS);
        let order = (from..k)
            .find_map(|j| self.sure_order(t, j, j == from).or_else(|| self.infinitive_it(t, j)).map(|o| (j, o)));
        let ruled = (from..k).any(|j| self.governor(t, j).is_some_and(|(_, g)| g != Gov::Tell));
        let Some((verb, order)) = order else { return separates(self.words[t[k - 1]].class) || means && ruled };
        let tells = "spiegare descrivere riassumere illustrare dire explain describe summarize summarise tell";
        match lexicon::action_of(&order.lemma, order.lang) {
            Action::Add | Action::Emit | Action::Mutate | Action::Use => {}
            Action::Run if order.lemma == "build" => {}
            Action::Inspect if within(tells, &order.lemma) => {}
            // `fallo senza librerie`; `deve funzionare senza JavaScript` invece dice come deve essere.
            Action::Other if means && !within(WORKING, &order.lemma) => {}
            _ => return added,
        }
        if means || separates(self.words[t[k - 1]].class) {
            return true;
        }
        // Senza un oggetto (`rispondi in italiano senza preamboli`) il divieto è del verbo.
        let object = (verb + 1..k).find(|j| self.group(t, *j).is_some());
        let Some(object) = object.filter(|j| self.class(t, j - 1) != Some(Class::Prep)) else { return true };
        // `la ricerca senza test` sì, `le funzioni senza test` no.
        let inside = (object..k).any(|j| self.class(t, j) == Some(Class::Prep));
        let several = self.group(t, object).is_some_and(|g| g.term.number == Number::Plur);
        let makes = matches!(lexicon::action_of(&order.lemma, order.lang), Action::Add | Action::Emit)
            && !matches!(self.class(t, object), Some(Class::Det | Class::Clitic));
        named(TRAITS) && !inside && (!several || makes)
    }

    /// Prime parole delle proposizioni di `t`.
    pub(super) fn splits(&self, t: &[usize]) -> Vec<usize> {
        let mut out = vec![0];
        for k in 1..t.len() {
            let from = out[out.len() - 1];
            if self.splits_at(t, from, k) {
                out.push(k);
            }
        }
        out
    }

    pub(super) fn splits_at(&self, t: &[usize], from: usize, k: usize) -> bool {
        use Class::{
            All, And, Ask, But, Clitic, Content, Demo, Det, Di, Neg, Never, NoDet, Object, Only, Or, Prep, Punct, Rel,
        };
        let (Some(w), Some(previous)) = (self.at(t, k), self.at(t, k - 1)) else { return false };
        let full = (from..k).any(|j| {
            self.class(t, j).is_some_and(|c| matches!(c, Content | All | Object | NoDet))
                && self.governed_by(t, from, j).is_none()
        });
        // `senza librerie esterne, implementa il parser`: prima un divieto, poi la richiesta.
        if previous.class == Punct && self.without(t, from).is_some() && self.bare_ban(&t[from..k - 1]).is_some() {
            return self.sure_order(t, k, true).is_some() || self.governor(t, k).is_some();
        }
        if !full || separates(w.class) || (matches!(previous.class, Punct | And | Or) && self.only_place(t, from, k)) {
            return false;
        }
        if matches!(w.text.as_str(), "senza" | "without" | "with" | "con") && self.without(t, k).is_some() {
            return self.bans_name(t, from, k);
        }
        if matches!(w.text.as_str(), "senza" | "without") {
            return self.infinitive_it(t, k + 1).is_some() || self.gerund(t, k + 1).is_some();
        }
        // Dentro `the build and release scripts`.
        if (from + 1..k).rev().take(5).any(|j| self.paired_name(t, j).is_some_and(|end| end > k)) {
            return false;
        }
        let names = matches!(previous.class, Content | Object | Punct | And | But) || previous.text == "by";
        if names
            && self.order(t, k - 1).is_none_or(|o| !o.strong)
            && self.gerund(t, k).is_some_and(|o| GERUND_REQUESTS.contains(&o.lemma.as_str()))
        {
            return self.governed_by(t, from, k - 1).is_none();
        }
        let gap = t[k] != t[k - 1] + 1;
        let relative = (from..k).any(|j| {
            self.class(t, j).is_some_and(|c| matches!(c, Rel | Ask))
                || (self.class(t, j) == Some(Demo)
                    && j > from
                    && self.class(t, j - 1) == Some(Content)
                    && self.group(t, j).is_none())
        });
        if !separates(previous.class) && !gap {
            // Due ordini senza punteggiatura: `correggi il bug lancia i test`.
            let order = self.order(t, k).filter(|o| o.strong && o.lang == Lang::It);
            return order.is_some()
                && matches!(previous.class, Content | All)
                && !relative
                && !self.only_place(t, from, k)
                && self.order(t, k - 1).is_none();
        }
        let joint = previous.class;
        let ellipsis =
            |at: usize| self.group(t, at).is_some() || self.class(t, at).is_some_and(|c| matches!(c, Prep | Di));
        match w.class {
            Rel => return gap && (self.governor(t, k + 1).is_some() || self.class(t, k + 1) == Some(Neg)),
            Neg | Never if matches!(joint, But | Punct) && ellipsis(k + 1) => return true,
            // `usa Postgres e non MySQL`.
            Neg if joint == And
                && self.group(t, k + 1).is_some_and(|g| self.class(t, g.next).is_none_or(separates)) =>
            {
                return true;
            }
            Only if (joint == But || joint == Punct && self.is_negated(t, from, k)) && ellipsis(k + 1) => return true,
            NoDet if joint == Or => return false,
            Det | Clitic | Content | Prep if joint == But && self.is_negated(t, from, k) && ellipsis(k) => return true,
            _ => {}
        }
        // `non toccare il db, massimo 200 righe`: un'altra regola, non un altro oggetto.
        if joint == Punct && matches!(w.text.as_str(), "massimo" | "max" | "minimo" | "min" | "almeno") {
            return true;
        }
        let relative_place = (from..k).any(|j| self.class(t, j) == Some(Rel));
        // `nel backend usa Rust, nel frontend React`.
        let environment = self.phrase(environments(), t, k).is_some();
        if let Some(end) = self.place_end(t, k).filter(|_| !relative_place && !environment)
            && let Some(first) = self.at(t, from).filter(|p| p.class == Prep)
            && (first.text == w.text || within(PLACES, &first.text) && within(PLACES, &w.text))
            && ((from + 2..k).any(|j| self.sure_order(t, j, true).is_some()) || self.place_end(t, from).is_some())
        {
            return end < t.len();
        }
        // `usa Postgres in produzione e SQLite nei test`.
        if matches!(joint, And | Punct)
            && !relative_place
            && self.object_there(t, k).is_some_and(|end| self.class(t, end).is_none_or(separates))
            && (from + 2..k - 1).any(|j| self.place_at(t, j) == Some(k - 1))
            && (from..k).any(|j| self.sure_order(t, j, j == from).is_some())
        {
            return true;
        }
        // `in locale usa SQLite, in produzione Postgres`.
        if let Some((len, _)) = self.phrase(environments(), t, k)
            && (from..k).any(|j| self.phrase(environments(), t, j).is_some())
        {
            let mut next = k + len;
            while self.class(t, next).is_some_and(|c| separates(c) || c == Only) {
                next += 1;
            }
            return self.group(t, next).is_some() || self.starts(t, next, false, true);
        }
        let order = self.sure_order(t, k, joint == Punct);
        if order.as_ref().is_some_and(|o| relative && o.third && joint != Punct) {
            return false;
        }
        // `the API and release notes`: un altro nome, non un ordine.
        let bare =
            self.class(t, k + 1) == Some(Content) && order.as_ref().is_some_and(|o| o.lang == Lang::En && !o.strong);
        let modifier =
            "build cache commit deploy design format lint log output print release report request response test type";
        if joint != Punct && bare && within(modifier, &w.text) && (from..k).any(|j| self.class(t, j) == Some(Det)) {
            return false;
        }
        self.starts(t, k, !(relative && joint != Punct), joint == Punct)
    }

    /// Vero se da `from` a `to` c'è solo un luogo messo davanti: `nel parser,`, `on staging,`.
    fn only_place(&self, t: &[usize], from: usize, to: usize) -> bool {
        let environment = self.phrase(environments(), t, from).map(|(len, _)| from + len);
        let front = |g: &Group| {
            self.class(t, from) == Some(Class::Prep) && self.place_end(t, from).is_none_or(|end| end >= g.next)
        };
        let place = || self.group(t, from + 1).filter(front).map(|g| g.next);
        let end = environment.or_else(place);
        end.is_some_and(|end| end <= to && (end..to).all(|j| self.class(t, j).is_some_and(separates)))
    }

    /// Formula che copre la parola in `k`, fra quelle che cominciano da `from`.
    pub(super) fn governed_by(&self, t: &[usize], from: usize, k: usize) -> Option<Gov> {
        (from.max(k.saturating_sub(6))..=k)
            .find_map(|j| self.governor(t, j).filter(|(len, _)| j + len > k).map(|(_, g)| g))
    }

    pub(super) fn is_negated(&self, t: &[usize], from: usize, to: usize) -> bool {
        (from..to)
            .any(|j| self.class(t, j) == Some(Class::Neg) || self.governor(t, j).is_some_and(|(_, g)| g == Gov::Ban))
    }
}
