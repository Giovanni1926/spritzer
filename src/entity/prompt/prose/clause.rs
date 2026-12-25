//! Proposizioni di una frase: verbo, oggetto, negazione, forza, condizioni e ambito.
//!
//! Non è un parser: legge le parole della frase a passate, con il lessico ([`super::lexicon`]) e
//! gli elenchi di parole grammaticali.
//!
//! 1. ogni parola riceve la sua classe e le sue letture possibili (`modifica` è verbo e nome);
//! 2. si staccano condizioni, tempi, eccezioni e cause ([`words::MARKS`]): la loro negazione non tocca la
//!    richiesta;
//! 3. il resto si divide dove comincia un'altra azione (`trova la causa e correggila`);
//! 4. ogni pezzo dà una [`Clause`].
//!
//! Dove la lettura non è sicura i campi restano vuoti: un dato mancante non fa danni, uno
//! sbagliato farebbe vedere un contrasto che non c'è.
//!
//! In [`words`] gli elenchi di parole grammaticali, in [`reader`] le letture delle parole, in
//! [`aside`] i passi 2 e 3, in [`draft`] il passo 4, in [`swap`] quello che una proposizione lascia per
//! prendere altro.

mod aside;
mod draft;
mod reader;
mod swap;
mod words;

use std::ops::Range;

use crate::entity::i18n::Lang;

use super::{Action, Clause, ClauseKind, Condition, ConditionKind, Force, Sentence, Verb};
use aside::{Aside, separates};
use draft::Draft;
use reader::Reader;
use words::*;
pub(super) use words::{Class, other};

/// Vero se il titolo o la voce vieta quello che introduce (`Da non fare`, `Out of scope`).
pub fn heading_bans(heading: &str) -> bool {
    let title = heading.to_lowercase().replace('’', "'");
    listed(BAN_TITLES, &title) || Reader::of_text(heading, Lang::It).first_is_negated()
}

/// Vero se poche parole prima dei due punti, in minuscolo, sono una voce (`Vincoli`) e non l'inizio
/// di una richiesta (`Se fallisce: …`, `Non toccare: …`).
pub fn is_label(words: &[&str]) -> bool {
    let text = words.join(" ");
    let lists = [BAN_TITLES, MAY_TITLES, MUST_TITLES, CONTEXT_TITLES];
    if lists.iter().any(|l| listed(l, &text)) || ENVIRONMENT_TITLES.iter().any(|(_, l)| listed(l, &text)) {
        return true;
    }
    let r = Reader::of_text(&text, Lang::It);
    if r.words.is_empty() || r.mark(0).is_some() || r.governor(&r.all, 0).is_some_and(|(_, g)| g != Gov::Ban) {
        return false;
    }
    let first = &r.words[0];
    let verb = first.class == Class::Content && r.order(&r.all, 0).is_some_and(|o| o.strong || words.len() > 1);
    !verb && first.class != Class::Neg && !r.words.iter().any(|w| w.class == Class::Aux)
}

/// Parole grammaticali di una lingua (articoli, preposizioni, congiunzioni, negazioni…).
pub(super) fn grammar(lang: Lang) -> impl Iterator<Item = (&'static str, Class)> {
    class_table(lang).iter().map(|(word, class)| (*word, *class))
}

pub(super) fn grammar_class(word: &str, lang: Lang) -> Option<Class> {
    class_table(lang).get(word).copied()
}

/// Vero se dopo questa parola, in minuscolo, la frase non può finire (`dal`, `e`, `the`).
pub fn is_dangling(word: &str) -> bool {
    use Class::{And, Clitic, Det, Di, Neg, Or, Prep, Rel};
    let class = |lang| class_table(lang).get(word).copied();
    class(Lang::It).or(class(Lang::En)).is_some_and(|c| matches!(c, And | Clitic | Det | Di | Neg | Or | Prep | Rel))
}

/// Quello che un titolo dice delle frasi che introduce.
#[derive(Default)]
struct Title {
    ban: bool,
    may: bool,
    must: bool,
    context: bool,
    env: Option<&'static str>,
    /// `Non modificare:`: il verbo di voci che sono solo nomi.
    order: Option<Clause>,
    condition: Option<Condition>,
}

impl Title {
    fn read(heading: &str, lang: Lang) -> Title {
        let name = heading.to_lowercase().replace('’', "'");
        let r = Reader::of_text(heading, lang);
        let known = [BAN_TITLES, MAY_TITLES, MUST_TITLES, CONTEXT_TITLES].iter().any(|l| listed(l, &name));
        let clauses = r.read(None);
        let first = clauses.first();
        let named = ENVIRONMENT_TITLES.iter().find(|(_, l)| listed(l, &name)).map(|(env, _)| *env);
        let condition = first.filter(|c| c.verb.is_none() && c.targets.is_empty()).and_then(|c| c.conditions.first());
        Title {
            ban: listed(BAN_TITLES, &name),
            may: listed(MAY_TITLES, &name),
            must: listed(MUST_TITLES, &name),
            context: listed(CONTEXT_TITLES, &name),
            env: named.or(first.and_then(|c| c.scope.env)),
            order: first
                .filter(|c| !known && c.kind == ClauseKind::Request && c.verb.is_some() && c.targets.is_empty())
                .cloned(),
            condition: condition.map(|c| Condition { range: 0..0, ..c.clone() }),
        }
    }

    fn apply(&self, c: &mut Clause) {
        if self.context && c.verb.is_none() && c.kind == ClauseKind::Request && !c.negated {
            c.kind = ClauseKind::Statement;
        }
        if c.kind == ClauseKind::Request && !c.negated {
            if let Some(order) = self.order.as_ref().filter(|_| c.verb.is_none()) {
                c.verb = order.verb.as_ref().map(|v| Verb { range: 0..0, ..v.clone() });
                (c.negated, c.force) = (order.negated, order.force);
            } else if self.ban {
                (c.negated, c.force) = (true, Force::Ban);
            } else if self.must && c.force == Force::Plain {
                c.force = Force::Must;
            } else if self.may && c.force == Force::Plain {
                c.force = Force::Allowed;
            }
        }
        c.scope.env = c.scope.env.or(self.env).filter(|_| c.scope.envs.is_empty());
        c.conditions.extend(self.condition.clone());
    }
}

impl Reader<'_> {
    /// Proposizioni della frase, senza quello che aggiunge il titolo.
    fn read(&self, title: Option<&Title>) -> Vec<Clause> {
        let asides = self.asides();
        let t: Vec<usize> = self.all.iter().copied().filter(|i| !asides.iter().any(|a| a.span.contains(i))).collect();
        let question = self.text.trim_end().ends_with('?');
        let splits = if t.is_empty() { Vec::new() } else { self.splits(&t) };
        let mut drafts: Vec<Draft> = Vec::new();
        // Parole di ogni proposizione, dalla prima che non è un segno o una congiunzione.
        let mut spans: Vec<Range<usize>> = Vec::new();
        // `src/api.rs: aggiungi…`: il luogo di quello che segue.
        let mut place: Option<String> = None;
        for (n, from) in splits.iter().enumerate() {
            let piece = &t[*from..splits.get(n + 1).copied().unwrap_or(t.len())];
            let Some(head) = piece.iter().position(|i| !separates(self.words[*i].class)) else { continue };
            let tail = piece.iter().rposition(|i| !separates(self.words[*i].class)).unwrap_or(head);
            let piece = &piece[head..=tail];
            let mut d = self.draft(piece, drafts.last());
            if d.clause.verb.is_none()
                && d.clause.targets.is_empty()
                && d.clause.pronouns.is_empty()
                && d.clause.around.is_empty()
                && d.envs.is_empty()
                && d.governor.is_none()
            {
                continue;
            }
            // `grazie mille`.
            let courtesy = matches!(self.words[piece[0]].text.as_str(), "grazie" | "thanks" | "ciao" | "hello" | "hi");
            if courtesy && d.clause.verb.is_none() {
                continue;
            }
            let after = self.words.get(piece[piece.len() - 1] + 1).is_some_and(|w| w.text == ":");
            if let [target] = d.clause.targets.as_slice()
                && after
                && target.technical
                && d.clause.verb.is_none()
                && !d.neg
                && d.governor.is_none()
            {
                place = Some(target.lemma.clone());
                continue;
            }
            if d.clause.scope.places.is_empty() {
                d.clause.scope.places.extend(place.clone());
            }
            // `nel mobile usa Kotlin, nel backend Go`: due luoghi diversi, anche se non sono componenti noti.
            if let (Some(here), Some(last)) = (&d.placed, drafts.last_mut())
                && let Some(there) = &last.placed
                && d.clause.verb.as_ref().map(|v| &v.lemma) == last.clause.verb.as_ref().map(|v| &v.lemma)
                && here != there
            {
                for (c, place) in [(&mut d.clause, here), (&mut last.clause, there)] {
                    if c.scope.places.is_empty() {
                        c.scope.places.push(place.clone());
                    }
                }
            }
            if let Some(last) = drafts.last() {
                self.inherit(&mut d, last, piece);
            }
            d.settle(question);
            spans.push(piece[0]..piece[piece.len() - 1] + 1);
            drafts.push(d);
        }
        // `modifica o cancella i test`: l'oggetto è uno solo.
        for n in (1..drafts.len()).rev() {
            let joined = spans[n].start > 0
                && matches!(self.words[spans[n].start - 1].class, Class::And | Class::Or)
                && spans[n - 1].end + 1 == spans[n].start;
            let alone = |c: &Clause| {
                c.verb.is_some()
                    && c.targets.is_empty()
                    && c.pronouns.is_empty()
                    && c.around.is_empty()
                    && c.scope.places.is_empty()
            };
            // `fermati e dimmelo`: il primo non ha un oggetto.
            let verb = drafts[n - 1].clause.verb.as_ref().map_or(0, |v| v.range.start);
            let named = self.words.iter().rev().find(|w| w.range.end <= verb).is_some_and(|w| w.class == Class::Det);
            // `run the build and deploy the app`: `the build` è già l'oggetto.
            let whole = named || self.words[spans[n - 1].end - 1].text == "fermati";
            if joined && !whole && alone(&drafts[n - 1].clause) {
                let next = &drafts[n].clause;
                let (targets, pronouns) = (next.targets.clone(), next.pronouns.clone());
                drafts[n - 1].clause.targets = targets;
                drafts[n - 1].clause.pronouns = pronouns;
            }
        }
        if drafts.is_empty() {
            // Solo una condizione o una causa: `se i test falliscono`.
            let conditions: Vec<Condition> = asides.iter().filter_map(|a| a.condition.clone()).collect();
            let kind = if question { ClauseKind::Question } else { ClauseKind::Statement };
            if asides.is_empty() {
                return Vec::new();
            }
            return vec![Clause {
                range: 0..self.text.len(),
                text: self.text.to_string(),
                kind,
                conditions,
                lang: Some(self.lang),
                ..Clause::default()
            }];
        }
        self.attach(&asides, &mut drafts, &mut spans);
        drafts.into_iter().zip(spans).map(|(d, span)| self.finish(d, span, title)).collect()
    }

    /// Quello che una proposizione coordinata prende da quella prima.
    fn inherit(&self, d: &mut Draft, last: &Draft, piece: &[usize]) {
        let joint = piece[0].checked_sub(1).map(|p| &self.words[p]);
        let Some(joint) = joint.filter(|w| matches!(w.class, Class::And | Class::Or | Class::Then)) else { return };
        if d.clause.by_user || last.clause.by_user {
            return;
        }
        if last.front && d.envs.is_empty() {
            d.envs = last.envs.clone();
            d.front = true;
        }
        let bare = d.governor.is_none() && !d.neg;
        let base = self
            .infinitive(piece, 0)
            .is_some_and(|o| o.lang == Lang::It || last.governor.is_some() || joint.class == Class::Or);
        if !bare || !base || last.told {
            return;
        }
        // `non modificare o cancellare`, `don't modify or delete`; `and` non porta la negazione.
        let banned = last.neg || last.governor == Some(Gov::Ban);
        if banned && self.lang == Lang::En && joint.class != Class::Or {
            return;
        }
        d.neg = last.neg;
        d.governor = last.governor;
    }

    /// Dà a ogni proposizione le condizioni che la limitano.
    fn attach(&self, asides: &[Aside], drafts: &mut [Draft], spans: &mut [Range<usize>]) {
        let mut carried: Vec<Vec<usize>> = vec![Vec::new(); drafts.len()];
        for a in asides {
            let next = spans.iter().position(|s| s.start >= a.span.end);
            let before = spans.iter().rposition(|s| s.start < a.span.start);
            let adjacent = |i: usize| {
                (a.span.end..spans[i].start)
                    .all(|k| separates(self.words[k].class) || asides.iter().any(|a| a.span.contains(&k)))
            };
            let owner = match (next, before) {
                (Some(i), None) => i,
                (Some(i), Some(_)) if a.leading && adjacent(i) && self.words[spans[i].start].class != Class::Rel => i,
                (_, Some(i)) => i,
                (None, None) => continue,
            };
            let leads = Some(owner) == next && Some(owner) != before;
            if let Some(condition) = &a.condition {
                drafts[owner].clause.conditions.push(condition.clone());
                if leads {
                    carried[owner].push(drafts[owner].clause.conditions.len() - 1);
                }
                if condition.kind == ConditionKind::Except {
                    let words: Vec<usize> = a.span.clone().collect();
                    let mut inner = Draft::default();
                    self.complements(&words, a.opening, &mut inner, Action::Other);
                    // `tranne sull'endpoint /health, che deve…`: la regola dopo vale lì.
                    if let Some(i) = next.filter(|i| self.words[spans[*i].start].class == Class::Rel) {
                        let places: Vec<String> = inner
                            .clause
                            .around
                            .iter()
                            .chain(&inner.clause.targets)
                            .filter(|t| t.technical)
                            .map(|t| t.lemma.clone())
                            .collect();
                        drafts[i].clause.scope.places.extend(places);
                    }
                } else if !condition.negated && drafts[owner].envs.is_empty() {
                    let found = a.span.clone().find_map(|k| {
                        self.phrase(environments(), &self.all, k).filter(|(len, _)| k + len <= a.span.end)
                    });
                    drafts[owner].envs.extend(found.map(|(_, env)| env));
                }
                // `se serve`, `if needed`: attenua.
                let eased = [
                    "servire",
                    "necessario",
                    "possibile",
                    "opportuno",
                    "need",
                    "needed",
                    "necessary",
                    "possible",
                    "appropriate",
                ];
                let short =
                    condition.lemmas.len() == 1 && eased.contains(&condition.lemmas[0].as_str()) && !condition.negated;
                let c = &mut drafts[owner].clause;
                if short
                    && condition.kind == ConditionKind::If
                    && c.force == Force::Plain
                    && c.kind == ClauseKind::Request
                {
                    c.force = Force::Allowed;
                }
            } else {
                let words: Vec<usize> = a.span.clone().collect();
                let mut inner = Draft::default();
                self.complements(&words, a.opening, &mut inner, Action::Other);
                let c = &mut drafts[owner].clause;
                let mut names = inner.clause.targets.into_iter().chain(inner.clause.around);
                // `controlla se il parser gestisce gli errori`.
                if c.targets.is_empty() && c.verb.as_ref().is_some_and(|v| v.action == Action::Inspect) && !leads {
                    c.targets.extend(names.next());
                }
                c.around.extend(names);
            }
            spans[owner].start = spans[owner].start.min(a.span.start);
            let end = if self.words[a.span.end - 1].class == Class::Punct { a.span.end - 1 } else { a.span.end };
            spans[owner].end = spans[owner].end.max(end);
        }
        // Una condizione messa davanti vale anche per le richieste dopo, fino alla prossima.
        for n in 1..drafts.len() {
            if carried[n].is_empty() && !carried[n - 1].is_empty() {
                let leading: Vec<Condition> =
                    carried[n - 1].iter().map(|i| drafts[n - 1].clause.conditions[*i].clone()).collect();
                let c = &mut drafts[n].clause;
                carried[n] = (c.conditions.len()..c.conditions.len() + leading.len()).collect();
                c.conditions.extend(leading);
            }
        }
    }

    fn finish(&self, mut d: Draft, span: Range<usize>, title: Option<&Title>) -> Clause {
        let mut envs = std::mem::take(&mut d.envs);
        envs.sort_unstable();
        envs.dedup();
        let mut c = d.clause;
        c.scope.env = envs.first().copied().filter(|_| envs.len() == 1);
        c.scope.envs = if envs.len() > 1 { envs } else { Vec::new() };
        c.range = self.words[span.start].range.start..self.words[span.end - 1].range.end;
        c.text = self.text[c.range.clone()].to_string();
        c.lang = Some(self.lang);
        if let Some(title) = title {
            title.apply(&mut c);
        }
        c
    }
}

/// Proposizioni della frase numero `index`.
pub fn clauses(index: usize, s: &Sentence) -> Vec<Clause> {
    let title = s.heading.as_deref().map(|h| Title::read(h, s.lang));
    let mut out = Reader::of_text(&s.text, s.lang).read(title.as_ref());
    out.iter_mut().for_each(|c| c.sentence = index);
    out
}

#[cfg(test)]
mod tests {
    use super::super::extract;
    use super::*;

    fn read(text: &str) -> Vec<Clause> {
        extract::sentences(text, &[], Lang::It).iter().enumerate().flat_map(|(n, s)| clauses(n, s)).collect()
    }

    /// Riassunto di una proposizione, per confrontarne tante in poco spazio.
    fn short(c: &Clause) -> String {
        let mut out = match c.kind {
            ClauseKind::Request => String::new(),
            ClauseKind::Statement => "(fatto) ".into(),
            ClauseKind::Question => "(domanda) ".into(),
        };
        out += if c.negated { "non " } else { "" };
        out += c.verb.as_ref().map_or("-", |v| &v.lemma);
        if c.force != Force::Plain {
            out += &format!(" {:?}", c.force);
        }
        out += if c.exclusive { " solo" } else { "" };
        for t in &c.targets {
            out += &format!(" [{}]", [&[t.lemma.clone()][..], &t.qualifiers].concat().join(" "));
        }
        for p in &c.pronouns {
            out += &format!(" ~{}", p.form);
        }
        for x in &c.conditions {
            out += &format!(" {:?}{}({})", x.kind, if x.negated { "!" } else { "" }, x.lemmas.join(" "));
        }
        out += &c.scope.env.map_or(String::new(), |e| format!(" @{e}"));
        out += &c.scope.envs.iter().map(|e| format!(" @{e}")).collect::<String>();
        out += if c.by_user { " (io)" } else { "" };
        out += &c.scope.places.iter().map(|p| format!(" in:{p}")).collect::<String>();
        out + &c.scope.role.as_ref().map_or(String::new(), |r| format!(" per:{r}"))
    }

    /// Ogni riga: la frase, `=>`, le sue proposizioni separate da ` / `.
    fn check(cases: &str) {
        let mut wrong = Vec::new();
        for case in cases.lines().map(str::trim).filter(|l| !l.is_empty()) {
            let (text, expected) = case.split_once(" => ").unwrap();
            let text = &text.replace("\\n", "\n");
            let found = read(text).iter().map(short).collect::<Vec<_>>().join(" / ");
            if found != expected {
                wrong.push(format!("{text}\n   atteso  {expected}\n   trovato {found}"));
            }
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }

    #[test]
    fn condition_keeps_its_own_negation() {
        check(
            "Se l'ordine non esiste restituisci 404 => restituire [404] If!(ordine esistere)
             If the order does not exist, return 404 => return [404] If!(order exist)
             If the order does not exist return 404 => return [404] If!(order exist)
             Se il test fallisce modifica il codice => modificare [codice] If(test fallire)
             Se l'utente modifica il codice, avvisa => avvisare If(utente modifica codice)
             Se il test fallisce e il log è vuoto, riprova => riprovare If(test fallire log vuoto)
             Se non riesci a riprodurre il bug, chiedimi i log => chiedere [log] If!(riuscire riprodurre bug)
             Se devi aggiungere una dipendenza chiedi prima => chiedere If(dovere aggiungere dipendenza)
             Se possibile evita unwrap => non usare Ban [unwrap] If(possibile)",
        );
    }

    #[test]
    fn otherwise_before_after_and_except_are_told_apart() {
        check(
            "Se fallisce, riprova, altrimenti restituisci 200 => riprovare If(fallire) / restituire [200] Otherwise()
             Prima di committare lancia i test => lanciare [test] Before(committare)
             Non fare merge finché non passano i test => non mergiare Ban [merge] Before(passare test)
             Don't deploy until the tests pass => non deploy Ban Before(test pass)
             Dopo il merge elimina il branch => eliminare [branch] After(merge)
             Non rilasciare finché i test non passano => non rilasciare Ban Before(test passare)
             Una volta finito, apri una PR => aprire [pr] After(finire)
             Once the build passes, deploy it => deploy ~it After(build pass)
             Modifica tutto tranne i test => modificare [tutto] Except(test)
             Change everything except the tests => change [everything] Except(test)
             Modifica tutti i file, test esclusi => modificare [file] Except(test)
             Do not merge unless CI is green => non merge Ban Except(ci green)
             Non pushare mai senza chiedere => non pushare Ban Except(chiedere)
             Non toccare nulla fuori da src/ => non toccare Ban [nulla] Except(src/)
             Se la migrazione fallisce fermati e dimmelo => fermare If(migrazione fallire) / dire ~lo If(migrazione fallire)
             Alla fine riassumi le modifiche => riassumere [modifica] After()
             Fai commit solo se te lo chiedo => committare [commit] If(chiedere)",
        );
    }

    #[test]
    fn exception_with_its_own_rule_becomes_a_clause() {
        check(
            "Rispondi sempre in JSON, tranne sull'endpoint /health che deve rispondere OK => \
             rispondere Must Except(endpoint /health) / rispondere Must [ok] in:/health
             Tranne sull'endpoint /health che deve rispondere OK in testo semplice => \
             rispondere Must [ok] Except(endpoint /health) in:/health",
        );
    }

    #[test]
    fn leading_condition_covers_the_joined_requests() {
        check(
            "Se la richiesta fallisce mostra un errore e non chiudere il modale => \
             mostrare [errore] If(richiesta fallire) / non chiudere Ban [modale] If(richiesta fallire)
             Dopo il login l'utente deve vedere la dashboard => vedere Must [dashboard] After(login)
             Aggiungi un test e aggiorna la documentazione se serve => \
             aggiungere [test] / aggiornare Allowed [documentazione] If(servire)",
        );
    }

    #[test]
    fn checked_question_is_not_a_condition() {
        check(
            "Controlla se il parser gestisce gli errori => controllare [parser]
             Check if the parser handles errors => check [parser]
             In the parser, add a log => add [log] in:parser
             Verifica che i test passino => verificare [test]",
        );
    }

    #[test]
    fn italian_bans_are_recognized() {
        check(
            "Non modificare le API pubbliche => non modificare Ban [api pubblico]
             Non modificarlo mai => non modificare Ban ~lo
             Refactora il parser senza toccare i test => refattorizzare [parser] / non toccare Ban [test]
             evita di aggiungere dipendenze => non aggiungere Ban [dipendenza]
             evita modifiche ai test => non modificare Ban [test]
             Evita unwrap => non usare Ban [unwrap]
             Evita i mock => non usare Ban [mock]
             Evita commenti inutili => non - Ban [commento inutile]
             vietato usare unwrap => non usare Ban [unwrap]
             L'uso di unwrap è vietato => non usare Ban [unwrap]
             Nessuna dipendenza nuova => non - Ban [dipendenza nuovo]
             Sono vietate nuove dipendenze => non - Ban [dipendenza nuovo]
             Non voglio nuove dipendenze => non - Ban [dipendenza nuovo]
             Nessuna modifica alle API => non modificare Ban [api]
             I test non vanno modificati => non modificare Ban [test]
             Le API pubbliche non si toccano => non toccare Ban [api pubblico]
             Lo schema non deve cambiare => non cambiare Ban [schema]
             Assicurati di non rompere le API => non rompere Ban [api]
             Non modificare o cancellare i test => non modificare Ban [test] / non cancellare Ban [test]",
        );
    }

    #[test]
    fn english_bans_are_recognized() {
        check(
            "Do not change the public API => non change Ban [api public]
             Don't touch the tests => non touch Ban [test]
             Never commit to main => non commit Ban
             Avoid adding dependencies => non add Ban [dependency]
             No new dependencies => non - Ban [dependency new]
             The use of any is forbidden => non use Ban [any]
             You can't use external libraries => non use Ban [library external]
             Make sure not to break the API => non break Ban [api]
             I don't want you to modify the tests => non modify Ban [test]
             Change nothing else => non change Ban [else]
             Don't modify or delete tests => non modify Ban [test] / non delete Ban [test]",
        );
    }

    #[test]
    fn obligation_permission_and_plain_request_differ() {
        check(
            "Devi aggiornare i test => aggiornare Must [test]
             Usa sempre TypeScript => usare Must [typescript]
             Obbligatorio usare Zod => usare Must [zod]
             Il codice va scritto in inglese => scrivere Must [codice]
             You must add tests => add Must [test]
             Always use tabs => use Must [tab]
             Tests are required => - Must [test]
             Puoi cambiare liberamente il codice => cambiare Allowed [codice]
             Se serve per pulire il codice, puoi cambiare le firme => cambiare Allowed [firma] If(servire pulire codice)
             Riscrivi pure il parser interno => riscrivere Allowed [parser interno]
             Feel free to change the API => change Allowed [api]
             You may change the API => change Allowed [api]
             Aggiorna le dipendenze quando serve => aggiornare Allowed [dipendenza] If(servire)
             Non serve aggiungere test => non aggiungere Allowed [test]
             You don't need to add tests => non add Allowed [test]
             Can you add tests? => add [test]",
        );
    }

    #[test]
    fn not_every_negation_is_a_ban() {
        check(
            "Non è vietato usare unwrap => usare Allowed [unwrap]
             Non solo i test, ma anche la documentazione => - [test] [documentazione]
             Non modificare più di 3 file => modificare [file]
             I can't compile the project => (fatto) non compile [project]
             The tests don't run => (fatto) non run
             La finestra non si chiude => (fatto) non chiudere
             Non ho ancora scritto i test => (fatto) non scrivere [test]
             Perché non usi Zod? => (domanda) -
             Non dimenticare di aggiornare il changelog => aggiornare Must [changelog]",
        );
    }

    #[test]
    fn negation_in_the_subject_is_a_ban() {
        check(
            "Nessun test deve fallire => non fallire Ban [test]
             Nessuno dei test esistenti va modificato => non modificare Ban [test esistente]
             None of the existing tests should change => non change Ban [test existing]
             Password cannot be empty => non be Ban [password]
             Il campo email non può essere vuoto => non essere Ban [campo email]",
        );
    }

    #[test]
    fn what_comes_with_a_request_is_not_the_request() {
        check(
            "Installa Zod per validare gli input => installare [zod]
             Usa Postgres al posto di MySQL => usare [postgres]
             Instead of tabs use spaces => use [space]
             Non usare unwrap perché può fallire, usa il punto interrogativo => \
             non usare Ban [unwrap] / usare [punto interrogativo]
             Tieni presente che il DB è condiviso => (fatto) condividere [db]
             Nel file src/api.rs aggiungi la funzione get_user => aggiungere [get_user funzione] in:src/api.rs
             src/api.rs: aggiungi la funzione get_user => aggiungere [get_user funzione] in:src/api.rs
             Ti prego di non toccare i test => non toccare Ban [test]",
        );
    }

    #[test]
    fn pronouns_are_taken_from_verb_endings() {
        check(
            "Mantienila retrocompatibile => mantenere ~la
             Trova la causa e correggila => trovare [causa] / correggere ~la
             Correggila e usale => correggere ~la / usare ~le
             Rename it and keep them => rename ~it / keep ~them
             Non lo modificare => non modificare Ban ~lo
             It should return null => return [null] ~it
             Change that => change ~that",
        );
        let c = &read("Mantienila retrocompatibile")[0];
        let p = &c.pronouns[0];
        assert_eq!(
            (p.gender, p.number, p.range.clone()),
            (super::super::Gender::Fem, super::super::Number::Sing, 8..10)
        );
    }

    #[test]
    fn sentence_splits_only_where_another_action_starts() {
        check(
            "Refactor orders.rs but don't touch the tests => refactor [orders.rs] / non touch Ban [test]
             Aggiungi test e documentazione => aggiungere [test] [documentazione]
             Fix the bug and update the docs => fix [bug] / update [docs]
             Add a button that opens the dialog and closes the menu => add [button]
             Aggiungi un test che verifica il login e controlla il token => aggiungere [test]
             Modifica o cancella i test => modificare [test] / cancellare [test]
             Modifica il backend, non il frontend => modificare [backend] / non modificare Ban [frontend]
             Usa tokio, non async-std => usare [tokio] / non usare Ban [async-std]
             Usa Postgres e non MySQL => usare [postgres] / non usare Ban [mysql]
             Refactora il modulo mantenendo le API => refattorizzare [modulo] / mantenere [api]
             Non toccare il db, massimo 200 righe => non toccare Ban [db] / - [riga]",
        );
    }

    #[test]
    fn english_words_that_are_also_nouns_can_open_an_order() {
        check(
            "Install zod => install [zod]
             Return 404 => return [404]
             Test the parser => test [parser]
             Open a pull request => open [request pull]
             Commit messages must be in English => be Must [message commit]
             Build fails on Windows => (fatto) fail
             Turn off the cache => turn off [cache]",
        );
    }

    #[test]
    fn code_and_jargon_stay_as_written() {
        check(
            "Refactora src/orders.rs => refattorizzare [src/orders.rs]
             Rinomina `foo` in `bar` => rinominare [foo]
             Installa la libreria esterna Zod => installare [zod libreria esterno]
             Usa la libreria Zod => usare [zod libreria]
             Formatta lo schema JSON => formattare [schema json]",
        );
        let c = &read("Refactora src/orders.rs")[0];
        assert!(c.targets[0].technical);
        assert_eq!(c.verb.as_ref().unwrap().action, Action::Mutate);
    }

    #[test]
    fn environments_are_stable_names() {
        check(
            "In locale usa SQLite, in produzione Postgres => usare [sqlite] @local / usare [postgres] @production
             In dev mostra un avviso se manca una chiave, in produzione usa l'inglese => \
             mostrare [avviso] If(mancare chiave) @local / usare [inglese] @production
             In dev e in produzione usa i log => usare [log] @local @production
             In dev, staging e produzione usa gli stessi segreti => usare [stesso segreto] @local @production @staging
             Logga le query in dev => loggare [query] @local
             Esegui i test in CI => eseguire [test] @ci
             Non usare mock nei test => non usare Ban [mock] @test
             Deploy to staging => deploy @staging
             Usa i flag in preview => usare [flag] @preview
             Porta la nuova versione in produzione => portare [versione nuovo] @production
             Usa la cache in produzione ma non in locale => usare [cache] @production / non usare Ban [cache] @local
             On staging, run the migrations and seed the DB => run [migration] @staging / seed [db] @staging
             Aggiungi il log in staging e in produzione => aggiungere [log] @production @staging
             Usa Postgres in produzione e SQLite nei test => usare [postgres] @production / usare [sqlite] @test
             In CI run all tests, locally only the unit ones => run [test] @ci / run solo [one unit] @local",
        );
    }

    #[test]
    fn without_and_no_ban_the_name_after_them() {
        check(
            "Rispondi senza emoji => rispondere / non - Ban [emoji]
             Rispondi in italiano senza preamboli => rispondere / non - Ban [preambolo]
             Implementa la ricerca senza test => implementare [ricerca] / non - Ban [test]
             Aggiorna il codice senza test né commenti => aggiornare [codice] / non - Ban [test] [commento]
             Return plain text, no markdown => return [text plain] / non - Ban [markdown]
             Write the parser with no comments => write [parser] / non - Ban [comment]
             Senza librerie esterne, implementa il parser => non - Ban [libreria esterno] / implementare [parser]
             Codice pulito, senza commenti => - [codice pulito] / non - Ban [commento]
             Refactora il modulo senza breaking change => refattorizzare [modulo] / non - Ban [change breaking]
             Build the page without any framework => build [page] / non - Ban [framework]
             Fallo senza librerie => fare ~lo / non - Ban [libreria]",
        );
    }

    #[test]
    fn without_after_a_name_may_describe_it() {
        check(
            "Elimina i file senza estensione => eliminare [file]
             Mostra gli ordini senza fattura => mostrare [ordine]
             Aggiungi un test per gli utenti senza email => aggiungere [test]
             Aggiungi i test alle funzioni senza test => aggiungere [test]
             Refactor functions without types => refactor [function]
             Create a user without a password => create [user]
             Fai il deploy senza la mia conferma => deployare [deploy]
             L'app deve funzionare senza JavaScript => funzionare Must [app]
             Without tests, this code is fragile => (fatto) -
             Users without an email should not get notifications => non get Ban [notification]
             Compila senza warning => compilare",
        );
    }

    #[test]
    fn the_verb_is_shared_by_parallel_places() {
        check(
            "Nel backend usa Rust, nel frontend React => usare [rust] in:backend / usare [react] in:frontend
             In the backend use Rust, in the frontend React => use [rust] in:backend / use [react] in:frontend
             Per il lint usa ESLint, per lo stile Tailwind => usare [eslint] in:lint / usare [tailwind] in:stile
             Nel frontend usa React, nel backend Express e nel worker Redis => \
             usare [react] in:frontend / usare [express] in:backend / usare [redis] in:worker
             Nel parser aggiungi un log e nel lexer un test => aggiungere [log] in:parser / aggiungere [test] in:lexer
             Use npm in the frontend and cargo in the backend => use [npm] in:frontend / use [cargo] in:backend
             Nel parser aggiungi un log, in particolare per gli errori => aggiungere [log] in:parser
             In the user update endpoint return 404 => return [404]
             In the parser fix error handling => fix [handling error] in:parser",
        );
    }

    #[test]
    fn a_negated_number_is_a_cap() {
        check(
            "Modifica non più di 3 file => modificare [file]
             Do not change more than 3 files => change [file]
             no more than 3 files => - [file]
             Non più di due dipendenze nuove => - [dipendenza nuovo]
             Answer in no more than 5 lines => answer
             Il file non deve avere più di 300 righe => avere Must [riga]
             La funzione non deve superare le 20 righe => non superare Ban [riga]
             At most two new functions => - [function new]",
        );
        let cap = |text: &str| read(text)[0].is_cap();
        assert!(["Non modificare più di 3 file", "Answer in no more than 5 lines"].into_iter().all(cap));
        assert!(!["Servono più di 3 file", "Non modificare i file"].into_iter().any(cap));
        let facts = super::super::cards::bounds(&read("Non aggiungere più di 2 dipendenze")[0]);
        assert_eq!(facts[0].claim, super::super::cards::Claim::Span { min: 0.0, max: 2.0, cap: true });
    }

    #[test]
    fn needs_and_facts_keep_subject_and_object() {
        check(
            "Le funzioni private non servono test => non - Allowed [test]
             Private functions don't need tests => non - Allowed [test]
             Le funzioni interne non richiedono documentazione => non - Allowed [documentazione]
             Non servono test per le funzioni private => non - Allowed [test]
             Le route interne non hanno limiti => (fatto) non avere [limite]
             Il servizio ha un bug sul login => (fatto) avere [bug] in:login
             Il progetto usa Node 18 => (fatto) usare [node 18]
             The project uses Node 18 => (fatto) use [node 18]",
        );
        let around = |text: &str| read(text)[0].around.iter().map(|t| t.lemma.clone()).collect::<Vec<_>>();
        assert_eq!(around("Le funzioni private non servono test"), ["funzione"]);
        assert_eq!(around("Le route interne non hanno limiti"), ["route"]);
    }

    #[test]
    fn passives_and_impersonal_forms_are_requests() {
        check(
            "I test vanno scritti in inglese => scrivere Must [test]
             le credenziali vanno lette da variabili d'ambiente => leggere Must [credenziale]
             sessions must be kept in Redis => keep Must [session]
             The config has to be read from the environment => read Must [config]
             Errors should never be swallowed => non swallow Ban [error]
             the API should stay REST => stay [api]
             voglio Java 17 => - [java 17]
             mi serve un endpoint per gli ordini => - [endpoint]
             I want a dark theme => - [theme dark]
             make sure every new function has a test => have [test]
             Assicurati che ogni endpoint abbia un test => avere [test]
             Assicurati che la build passi => passare [build]
             Assicurati che non ci siano warning => non - Ban [warning]
             si lavora su main => lavorare
             I commit si scrivono in inglese => scrivere [commit]
             Si apre un popup => (fatto) aprire [popup]
             Come si usa Zod? => (domanda) usare [zod]",
        );
    }

    #[test]
    fn what_the_user_does_is_not_for_the_agent() {
        check(
            "Il deploy lo faccio io => non deployare Ban [deploy] (io)
             I test li scrivo io => non scrivere Ban [test] (io)
             Al merge ci penso io => non mergiare Ban [merge] (io)
             Faccio io il deploy => non deployare Ban [deploy] (io)
             Lascia a me il deploy => non deployare Ban [deploy] (io)
             I'll do it myself => non do Ban (io)
             I'll take care of the release => non release Ban [release] (io)
             I'm going to run the migrations myself => non run Ban [migration] (io)
             Non committare, lo faccio io => non committare Ban / non fare Ban (io)
             Scrivi il codice, i test li scrivo io => scrivere [codice] / non scrivere Ban [test] (io)
             Io uso Windows => (fatto) usare [windows]
             Usa il formato che uso io => usare [formato]
             I'll add more details later => (fatto) add [later detail]
             I test non li toccare => non toccare Ban [test]
             Il parser lo restituisce => (fatto) restituire ~lo in:parser",
        );
    }

    #[test]
    fn making_something_happen_keeps_its_verb() {
        check(
            "Make the tests pass => pass [test]
             Make the parser faster => make [parser]
             Make a new endpoint for orders => make [endpoint new]
             Rendi il parser più veloce => rendere [parser]
             Rendi pubblico il metodo => rendere [metodo]
             Rispondi in inglese => rispondere",
        );
        let action = |text: &str| read(text)[0].verb.as_ref().unwrap().action;
        for text in ["Make the parser faster", "Rendi il parser più veloce", "Rendi pubblico il metodo"] {
            assert_eq!(action(text), Action::Mutate, "{text}");
        }
        assert_eq!(action("Rispondi in inglese"), Action::Emit);
    }

    #[test]
    fn english_modifiers_joined_by_and_are_one_name() {
        check(
            "Update the build and release scripts => update [script build release]
             Show the before and after numbers => show [number before after]
             Write unit and integration tests => write [test unit integration]
             Update the README and the tests => update [readme] [test]
             Update the parser and unit tests => update [parser] [test unit]
             Run the build and deploy the app => build / deploy [app]",
        );
    }

    #[test]
    fn what_is_left_behind_is_told_from_what_replaces_it() {
        let sides = |text: &str| {
            let clauses = read(text);
            let names =
                |terms: Vec<&super::super::Term>| terms.iter().map(|t| t.lemma.clone()).collect::<Vec<_>>().join(" ");
            clauses
                .iter()
                .map(|c| format!("{} -> {}", names(c.dropped()), names(c.adopted())))
                .collect::<Vec<_>>()
                .join(" / ")
        };
        for (text, expected) in [
            ("Usa Postgres al posto di MySQL", "mysql -> "),
            ("Usa Postgres invece di MySQL", "mysql -> "),
            ("use tokio instead of async-std", "async-std -> "),
            ("use Postgres rather than MySQL or MariaDB", "mysql mariadb -> "),
            ("sostituisci moment con date-fns", "moment -> date-fns"),
            ("replace moment with date-fns", "moment -> date-fns"),
            ("migra da Node 18 a Node 22", "node -> node"),
            ("migra da npm a pnpm", "npm -> pnpm"),
            ("move the tests from Jest to Vitest", "jest -> vitest"),
            ("use native functions to replace lodash", "lodash -> "),
            ("preferisci Postgres a MySQL", "mysql -> "),
            ("Sposta la funzione da utils.rs a helpers.rs", " -> "),
            ("Implementa il login con React", " -> "),
            ("Aggiungi un campo a User", " -> "),
        ] {
            assert_eq!(sides(text), expected, "{text}");
        }
    }

    #[test]
    fn places_and_roles_are_scope() {
        check(
            "Aggiungi un endpoint /users in api.rs => aggiungere [/users endpoint] in:api.rs
             Mostra il bottone solo agli admin => mostrare [bottone] per:admin
             Gli admin possono cancellare gli ordini => cancellare Allowed [ordine] per:admin
             Non mostrare il prezzo agli utenti anonimi => non mostrare Ban [prezzo] per:utente anonimo",
        );
    }

    #[test]
    fn only_limits_the_object() {
        check(
            "Usa solo Zod => usare solo [zod]
             Only modify orders.rs => modify solo [orders.rs]
             Return only the code => return solo [code]
             Limitati al file orders.rs => limitare solo [orders.rs file] in:orders.rs
             Committa solo dopo il mio ok => committare After()
             Rispondi solo con il codice => rispondere",
        );
    }

    #[test]
    fn generic_verbs_give_way_to_the_action_they_carry() {
        check(
            "Fai il merge della PR => mergiare [pr]
             Fai girare i test => girare [test]
             Fai una piccola modifica al parser => modificare [parser]
             Fammi un riassunto delle modifiche => riassumere [modifica]
             Refactor del parser => refattorizzare [parser]
             Senza commit => non committare Ban",
        );
        let action = |text: &str| read(text)[0].verb.as_ref().unwrap().action;
        for text in
            ["Fai il merge della PR", "Apri una PR", "Porta in produzione la versione nuova", "Open a pull request"]
        {
            assert_eq!(action(text), Action::Deliver, "{text}");
        }
        assert_eq!(action("Scrivi un test per il parser"), Action::Add);
        assert_eq!(action("Scrivi un riassunto"), Action::Emit);
    }

    #[test]
    fn statements_and_questions_are_not_requests() {
        check(
            "l'endpoint restituisce 500 => (fatto) restituire [500]
             ho aggiornato Node => (fatto) aggiornare [node]
             Il login non funziona => (fatto) non funzionare in:login
             We use Postgres => (fatto) use [postgres]
             Usiamo Postgres => (fatto) usare [postgres]
             The app crashes on startup => (fatto) crash
             Perché fallisce il test? => (domanda) -
             Dove sta il parser? => (domanda) - [parser]
             Voglio che l'endpoint restituisca 404 => restituire [404]",
        );
    }

    #[test]
    fn title_weighs_on_the_items_below_it() {
        check(
            "Da non fare:\\n- Modificare i test\\n- Nuove migrazioni => non modificare Ban [test] / non - Ban [migrazione nuovo]
             Out of scope:\\n- the billing module => non - Ban [module billing]
             Non toccare:\\n- orders.rs\\n- src/users.rs => non toccare Ban [orders.rs] / non toccare Ban [src/users.rs]
             Aggiungi:\\n- un test\\n- la documentazione => aggiungere [test] / aggiungere [documentazione]
             ## In produzione\\n- Disabilita i log => disabilitare [log] @production
             ## Quando il test fallisce\\n- Ferma la pipeline => fermare [pipeline] If(test fallire)
             Obbligatorio:\\n- Test unitari => - Must [test unitario]
             Opzionale:\\n- Documentazione => - Allowed [documentazione]
             ## Contesto\\n- App Rust con axum => (fatto) - [app rust]",
        );
    }

    #[test]
    fn labels_are_not_requests() {
        for label in ["vincoli", "output", "da non fare", "formato", "note", "in produzione"] {
            assert!(is_label(&label.split(' ').collect::<Vec<_>>()), "{label}");
        }
        for order in ["se fallisce", "correggi il bug", "non modificare i test", "prima di committare"] {
            assert!(!is_label(&order.split(' ').collect::<Vec<_>>()), "{order}");
        }
        assert!(heading_bans("Da non fare") && heading_bans("Out of scope") && heading_bans("Non toccare"));
        assert!(!heading_bans("Vincoli") && !heading_bans("Se il test non passa"));
        assert!(is_dangling("dal") && is_dangling("the") && !is_dangling("test"));
    }

    #[test]
    fn ranges_cover_the_clause_with_its_condition() {
        let text = "Trova la causa e, se serve, aggiungi un test";
        let clauses = read(text);
        assert_eq!(
            clauses.iter().map(|c| c.text.as_str()).collect::<Vec<_>>(),
            ["Trova la causa", "se serve, aggiungi un test"]
        );
        for c in &clauses {
            assert_eq!(&text[c.range.clone()], c.text);
            assert_eq!(c.lang, Some(Lang::It));
        }
        let c = &clauses[1];
        assert_eq!(&text[c.targets[0].range.clone()], "un test");
        assert_eq!(&text[c.verb.as_ref().unwrap().range.clone()], "aggiungi");
        assert_eq!(&text[c.conditions[0].range.clone()], "se serve");
    }

    /// Quello che la scheda del prototipo e questa lettura dicono in modo diverso, frase per frase.
    /// Le schede hanno un'azione per frase: con più proposizioni conta la prima.
    #[test]
    fn prototype_cards_are_matched() {
        let json = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/prose/poc_scenarios.json"));
        let scenarios: serde_json::Value = serde_json::from_str(json).unwrap();
        let mut found = std::collections::BTreeSet::new();
        for p in scenarios.as_array().unwrap().iter().flat_map(|s| s["propositions"].as_array().unwrap()) {
            let (raw, card) = (p["raw"].as_str().unwrap(), &p["card"]);
            let clauses = read(raw);
            let c = &clauses[0];
            let verb = c.verb.as_ref().unwrap();
            let action = serde_json::to_value(verb.action).unwrap();
            let strength = match clauses.iter().map(|c| c.force).find(|f| *f != Force::Plain).unwrap_or_default() {
                Force::Ban => "prohibition",
                Force::Must => "strict_obligation",
                Force::Plain => "directive",
                Force::Allowed => "hedged_permission",
            };
            let env = match c.scope.env {
                Some("local") => "env:sviluppo",
                Some("production") => "env:produzione",
                other => other.unwrap_or("-"),
            };
            let lower = card["verb"].as_str().unwrap_or("-").to_lowercase();
            let fields = [
                ("verbo", lower.as_str(), verb.lemma.as_str()),
                ("azione", card["action"].as_str().unwrap_or("-"), action.as_str().unwrap()),
                ("forza", card["strength"].as_str().unwrap_or("-"), strength),
                ("ambiente", card["env"].as_str().unwrap_or("-"), env),
            ];
            for (name, theirs, ours) in fields.into_iter().filter(|(_, a, b)| a != b) {
                found.insert(format!("{raw} {name}: {theirs} -> {ours}"));
            }
            let negated = clauses.iter().any(|c| c.negated);
            assert_eq!(negated, card["negated"].as_bool().unwrap(), "{raw}");
        }
        assert_eq!(found.into_iter().collect::<Vec<_>>(), PROTOTYPE_DIFFERENCES);
    }

    /// Il prototipo non classifica questi verbi, e su tre frasi il suo parser sbaglia il verbo.
    const PROTOTYPE_DIFFERENCES: &[&str] = &[
        "Fai un riepilogo dettagliato tra 15 e 20 righe. azione: other -> inspect",
        "Fai un riepilogo dettagliato tra 15 e 20 righe. verbo: fare -> riassumere",
        "In produzione disabilita tutti i log in console. azione: other -> skip",
        "In produzione disabilita tutti i log in console. verbo: disabilito -> disabilitare",
        "In sviluppo logga tutte le query SQL in console. azione: other -> emit",
        "In sviluppo logga tutte le query SQL in console. verbo: logere -> loggare",
        "Ottimizza la query SQL degli ordini riducendo la latenza sotto i 50 ms. azione: other -> mutate",
        "Ottimizza la query SQL degli ordini. azione: other -> mutate",
        "Tranne sull'endpoint /health che deve rispondere OK in testo semplice. azione: other -> emit",
        "Tranne sull'endpoint /health che deve rispondere OK in testo semplice. verbo: tranne -> rispondere",
        "Usa chiavi camelCase nel JSON della risposta. azione: other -> use",
        "Usa parametri preparati nella query SQL. azione: other -> use",
    ];

    /// Un prompt di 2000 caratteri, con i lessici già in memoria: in release pochi millisecondi. La
    /// soglia è larga apposta: ferma solo una lettura diventata quadratica.
    #[test]
    fn long_prompt_is_read_in_a_blink() {
        let block = "Se l'ordine non esiste restituisci 404, altrimenti restituisci l'ordine. Non toccare le API \
                     pubbliche e aggiungi un test per ogni caso limite.\n- In produzione disabilita i log.\n- Trova la \
                     causa del bug in src/orders.rs e correggila senza cambiare lo schema.\n\n";
        let text: String = block.chars().cycle().take(2000).collect();
        assert!(read(&text).len() > 30);
        let start = std::time::Instant::now();
        let count = read(&text).len();
        let spent = start.elapsed();
        println!("{count} proposizioni in {spent:?}");
        assert!(spent < std::time::Duration::from_secs(2), "{spent:?}");
    }
}
