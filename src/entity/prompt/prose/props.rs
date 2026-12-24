//! Pronomi delle proposizioni: a cosa si riferiscono, o che non si riferiscono a niente.
//!
//! Il riferimento è il nome compatibile per genere e numero più vicino, cercato all'indietro; in
//! una proposizione l'oggetto viene prima degli altri nomi. Il modello legge la proposizione con il
//! riferimento al posto del pronome ([`Prop::resolved`]).

use std::ops::Range;

use super::cards::{self, find_phrase, words, Word};
use super::{Clause, Gender, Number, Pronoun, Sentence, Term};
use crate::entity::i18n::Lang;

/// Pronome legato a una proposizione precedente.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
    /// Come è scritto il pronome.
    pub form: String,
    /// Proposizione a cui si lega; la stessa, se il nome sta nella sua condizione.
    pub to: usize,
    /// Nome a cui si riferisce; vuoto se si riferisce a tutta la proposizione («fai questo»).
    pub antecedent: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Prop {
    pub clause: Clause,
    /// Testo con il riferimento al posto del pronome.
    pub resolved: String,
    /// Nomi portati dai pronomi: valgono come oggetto.
    pub inherited: Vec<Term>,
    /// Pronomi che in tutto il prompt non hanno niente a cui riferirsi.
    pub orphans: Vec<Pronoun>,
    pub links: Vec<Link>,
    pub lang: Lang,
    /// La frase aspetta ancora i dizionari.
    pub pending: bool,
    /// Parole dubbie della proposizione (intervalli nel testo della frase).
    pub unsure: Vec<Range<usize>>,
}

/// Rimandi a un testo precedente: nella prima proposizione non rimandano a niente.
const BACK_REFERENCES: &[&str] = &[
    "come detto sopra", "come detto prima", "come indicato sopra", "come indicato prima", "come specificato sopra",
    "come richiesto sopra", "come visto sopra", "come visto prima", "quanto detto sopra", "la regola precedente",
    "le regole precedenti", "il punto precedente", "as said above", "as mentioned above", "as described above",
    "as stated above", "the previous rule", "the previous point", "the rules above", "the rule above",
];

/// «lo so», «lo stesso»: non rimandano a un oggetto.
const EMPTY_LO: &[&str] = &["so", "sai", "sa", "sappiamo", "sapete", "sanno", "stesso", "dico", "ammetto", "giuro"];

/// «it» impersonale: `it is important…`, `it seems…`, `it depends`.
const EMPTY_IT_VERBS: &[&str] = &[
    "seems", "seem", "turns", "looks", "appears", "depends", "matters", "happens", "takes", "makes", "follows",
];
const EMPTY_IT_ADJECTIVES: &[&str] = &[
    "important", "necessary", "possible", "impossible", "better", "best", "ok", "okay", "fine", "worth", "easy",
    "easier", "hard", "clear", "critical", "essential", "recommended", "required", "useful", "good", "nice", "great",
    "time", "up", "enough", "likely", "safe", "mandatory", "vital", "crucial", "not", "noted", "a",
];

/// Parole dopo «this/that/questo» usato da solo; prima di un nome è un aggettivo.
const AFTER_BARE_DEMONSTRATIVE: &[&str] = &[
    "is", "are", "was", "were", "should", "must", "will", "can", "could", "may", "might", "would", "has", "have",
    "does", "do", "means", "way", "in", "to", "for", "with", "and", "or", "as", "if", "when", "because", "so", "too",
    "into", "by", "from", "on", "at", "out", "first", "then", "now", "please", "properly", "without", "before",
    "after", "again", "è", "sono", "deve", "devono", "va", "vanno", "può", "possono", "non", "a", "con", "per", "e",
    "o", "ed", "come", "se", "quando", "dove", "senza", "prima", "dopo", "fa", "fanno", "qui", "ora", "subito",
    "bene", "meglio", "significa", "vuol", "vale", "perché", "da", "di", "su", "anche", "però", "ma",
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Form {
    /// Rimanda a un nome: `lo`, `la`, `it`, `them`.
    Noun,
    /// Può rimandare a un nome o a tutta la frase prima: `questo`, `this`, `that`, `ciò`.
    Whole,
    /// Non si guarda: `ne`, `ci`, `gli`.
    Skip,
}

fn form_of(form: &str) -> Form {
    match form {
        "lo" | "la" | "li" | "le" | "l" | "esso" | "essa" | "essi" | "esse" | "it" | "them" | "they" | "itself" => Form::Noun,
        "questo" | "questa" | "questi" | "queste" | "quello" | "quella" | "quelli" | "quelle" | "ciò" | "this" | "that"
        | "these" | "those" => Form::Whole,
        _ => Form::Skip,
    }
}

/// Nome a cui un pronome può riferirsi, con la proposizione da cui viene.
struct Known {
    prop: usize,
    /// Prima gli oggetti (0), poi i nomi ripresi da un pronome (1), poi gli altri (2).
    rank: u8,
    term: Term,
}

/// Risolve i pronomi guardando le proposizioni precedenti.
pub fn resolve(sentences: &[Sentence], clauses: Vec<Clause>) -> Vec<Prop> {
    // Genere e numero sicuri in tutto il prompt: un pronome scritto prima del suo nome («mantienila
    // compatibile, l'API…») non è senza riferimento.
    let anywhere: Vec<(Gender, Number)> = clauses
        .iter()
        .flat_map(|c| c.targets.iter().chain(&c.around))
        .filter(|t| plausible(t) && t.gender != Gender::Unknown && t.number != Number::Unknown)
        .map(|t| (t.gender, t.number))
        .collect();
    let total = clauses.len();
    let mut known: Vec<Known> = Vec::new();
    let mut out: Vec<Prop> = Vec::with_capacity(clauses.len());
    for (index, clause) in clauses.into_iter().enumerate() {
        let sentence = sentences.get(clause.sentence);
        let mut prop = Prop {
            resolved: clause.text.clone(),
            inherited: Vec::new(),
            orphans: Vec::new(),
            links: Vec::new(),
            lang: clause.lang.or(sentence.map(|s| s.lang)).unwrap_or(Lang::It),
            pending: sentence.is_some_and(|s| s.pending),
            unsure: sentence
                .map(|s| s.unsure.iter().filter(|u| overlaps(u, &clause.range)).cloned().collect())
                .unwrap_or_default(),
            clause,
        };
        let tokens = words(&prop.clause.text);
        let mut edits: Vec<(Range<usize>, String)> = Vec::new();
        for pronoun in &prop.clause.pronouns {
            let form = pronoun.form.to_lowercase();
            let kind = form_of(&form);
            let place = locate(&prop.clause, pronoun);
            if kind == Form::Skip || !is_reference(&form, &tokens, place.as_ref()) {
                continue;
            }
            if let Some(found) = antecedent(&known, pronoun, &prop.clause, index) {
                let (to, term) = (found.0, found.1.clone());
                prop.links.push(Link { form: pronoun.form.clone(), to, antecedent: term.text.clone() });
                if kind == Form::Noun {
                    if let Some(place) = place {
                        edits.push(replacement(&prop.clause.text, place, &term.text));
                    }
                    if !prop.inherited.iter().any(|t| t.lemma == term.lemma) {
                        prop.inherited.push(term);
                    }
                }
                continue;
            }
            if kind == Form::Whole && index > 0 {
                prop.links.push(Link { form: pronoun.form.clone(), to: index - 1, antecedent: String::new() });
                continue;
            }
            let own_condition = prop
                .clause
                .conditions
                .iter()
                .any(|c| !c.lemmas.is_empty() && c.range.start < pronoun.range.start);
            let elsewhere = anywhere.iter().any(|(g, n)| *g == pronoun.gender && *n == pronoun.number);
            // «Fai questo: …»: annuncia quello che segue.
            let ahead = kind == Form::Whole && total > 1;
            if !own_condition && !elsewhere && !ahead {
                prop.orphans.push(pronoun.clone());
            }
        }
        if index == 0 {
            if let Some((start, len)) = find_phrase(&tokens, BACK_REFERENCES) {
                let range = tokens[start].range.start..tokens[start + len - 1].range.end;
                prop.orphans.push(Pronoun {
                    form: prop.clause.text[range.clone()].to_string(),
                    range: prop.clause.range.start + range.start..prop.clause.range.start + range.end,
                    gender: Gender::Unknown,
                    number: Number::Unknown,
                });
            }
        }
        // Da destra a sinistra, così gli intervalli restano validi.
        edits.sort_by_key(|(r, _)| std::cmp::Reverse(r.start));
        let mut limit = usize::MAX;
        for (range, text) in edits {
            if range.end <= limit {
                limit = range.start;
                prop.resolved.replace_range(range, &text);
            }
        }
        remember(&mut known, index, &prop);
        out.push(prop);
    }
    out
}

fn remember(known: &mut Vec<Known>, index: usize, prop: &Prop) {
    let groups = [(2, &prop.clause.around), (1, &prop.inherited), (0, &prop.clause.targets)];
    for (rank, terms) in groups {
        for term in terms.iter().filter(|t| plausible(t)) {
            known.push(Known { prop: index, rank, term: term.clone() });
        }
    }
}

/// Il nome più vicino che va bene. Nella stessa proposizione vince chi ha genere e numero certi,
/// poi l'oggetto. Nella proposizione del pronome contano solo i nomi della sua condizione
/// («se la funzione è lenta, riscrivila»).
fn antecedent<'a>(known: &'a [Known], pronoun: &Pronoun, clause: &'a Clause, index: usize) -> Option<(usize, &'a Term)> {
    let own = clause.around.iter().chain(&clause.targets).filter(|t| {
        plausible(t)
            && t.range.end <= pronoun.range.start
            && clause.conditions.iter().any(|c| c.range.start <= t.range.start && t.range.end <= c.range.end)
    });
    if let Some(term) = own.filter(|t| compatible(t, pronoun)).last() {
        return Some((index, term));
    }
    let mut end = known.len();
    while end > 0 {
        let prop = known[end - 1].prop;
        let start = known[..end].iter().rposition(|k| k.prop != prop).map_or(0, |i| i + 1);
        let best = known[start..end]
            .iter()
            .filter(|k| compatible(&k.term, pronoun))
            .min_by_key(|k| (!exact(&k.term, pronoun), k.rank));
        if let Some(k) = best {
            return Some((k.prop, &k.term));
        }
        end = start;
    }
    None
}

fn compatible(term: &Term, pronoun: &Pronoun) -> bool {
    let gender = term.gender == Gender::Unknown || pronoun.gender == Gender::Unknown || term.gender == pronoun.gender;
    let number = term.number == Number::Unknown || pronoun.number == Number::Unknown || term.number == pronoun.number;
    gender && number
}

fn exact(term: &Term, pronoun: &Pronoun) -> bool {
    (pronoun.gender == Gender::Unknown || term.gender == pronoun.gender)
        && (pronoun.number == Number::Unknown || term.number == pronoun.number)
}

/// Un nome a cui ha senso riferirsi: non un'unità di misura, un ambiente, un formato o una parola
/// contenitore («modo», «caso»).
fn plausible(term: &Term) -> bool {
    let lemma = term.lemma.to_lowercase();
    !lemma.is_empty()
        && !lemma.starts_with(|c: char| c.is_ascii_digit())
        && !cards::is_filler(&lemma)
        && !cards::is_environment(&lemma)
        && cards::unit(&lemma).is_none()
        && !matches!(lemma.as_str(), "json" | "yaml" | "yml" | "xml" | "csv" | "html" | "markdown" | "sql" | "css" | "utf-8")
}

/// Posizione del pronome in [`Clause::text`].
fn locate(clause: &Clause, pronoun: &Pronoun) -> Option<Range<usize>> {
    let form = pronoun.form.to_lowercase();
    let start = pronoun.range.start.checked_sub(clause.range.start);
    let end = pronoun.range.end.checked_sub(clause.range.start);
    if let (Some(start), Some(end)) = (start, end) {
        if let Some(text) = clause.text.get(start..end) {
            let text = text.to_lowercase();
            if text == form {
                return Some(start..end);
            }
            // L'intervallo copre tutta la parola: il pronome è la coda.
            if text.ends_with(&form) && text.len() > form.len() {
                return Some(end - form.len()..end);
            }
        }
    }
    words(&clause.text).into_iter().find(|w| w.text == form).map(|w| w.range)
}

/// Se il pronome rimanda davvero a qualcosa (vedi [`EMPTY_LO`], [`EMPTY_IT_VERBS`]).
fn is_reference(form: &str, tokens: &[Word], place: Option<&Range<usize>>) -> bool {
    let Some(place) = place else { return true };
    // Attaccato al verbo (`mantienila`): è sempre un oggetto.
    let Some(at) = tokens.iter().position(|w| w.range == *place) else { return true };
    let next = |n: usize| tokens.get(at + n).map(|w| w.text.as_str()).unwrap_or("");
    let before = if at > 0 { tokens[at - 1].text.as_str() } else { "" };
    match form {
        "lo" => !EMPTY_LO.contains(&next(1)),
        "it" => {
            let be = matches!(next(1), "is" | "s" | "was" | "will" | "would" | "should" | "must" | "can" | "may" | "might");
            let after = if be && next(2) == "be" { next(3) } else { next(2) };
            let empty = EMPTY_IT_VERBS.contains(&next(1)) || (be && EMPTY_IT_ADJECTIVES.contains(&after));
            let idiom = matches!((before, next(1)), ("make", "so") | ("make", "possible") | ("make", "clear") | ("make", "easy"))
                || matches!(before, "that's" | "got");
            !empty && !idiom
        }
        "this" | "that" | "these" | "those" | "questo" | "questa" | "questi" | "queste" | "quello" | "quella" | "quelli"
        | "quelle" => {
            let n = next(1);
            n.is_empty() || AFTER_BARE_DEMONSTRATIVE.contains(&n)
        }
        _ => true,
    }
}

/// Pezzo da rimpiazzare e testo nuovo: `modificarlo` diventa `modificare il parser`.
fn replacement(text: &str, place: Range<usize>, antecedent: &str) -> (Range<usize>, String) {
    let head = &text[..place.start];
    let attached = head.chars().next_back().is_some_and(char::is_alphanumeric);
    if !attached {
        return (place, antecedent.to_string());
    }
    let from = head.char_indices().rev().take_while(|(_, c)| c.is_alphanumeric()).last().map_or(0, |(i, _)| i);
    let base = &head[from..];
    let verb = if base.ends_with("ur") || base.ends_with("or") || base.ends_with("trar") {
        format!("{base}re")
    } else if base.ends_with('r') {
        format!("{base}e")
    } else if matches!(base.to_lowercase().as_str(), "fal" | "dal" | "dil" | "stal") {
        base[..base.len() - 1].to_string()
    } else {
        base.to_string()
    };
    (from..place.end, format!("{verb} {antecedent}"))
}

fn overlaps(a: &Range<usize>, b: &Range<usize>) -> bool {
    a.start < b.end && b.start < a.end
}

#[cfg(test)]
mod tests {
    use super::super::analyze::sample::*;
    use super::*;

    #[test]
    fn clitics_take_the_nearest_noun_with_the_same_gender_and_number() {
        let props = resolve_all(&[
            c("Riscrivi pure il parser interno").verb("riscrivere", Action::Mutate).obj("il parser interno", "parser", &["interno"], M, S),
            c("non toccare le API pubbliche").verb("toccare", Action::Mutate).ban().obj("le API pubbliche", "api", &["pubblico"], F, P),
            c("Non modificarlo mai").verb("modificare", Action::Mutate).ban().enclitic("lo", M, S),
        ]);
        assert_eq!(props[2].resolved, "Non modificare il parser interno mai");
        assert_eq!(props[2].links, [Link { form: "lo".into(), to: 0, antecedent: "il parser interno".into() }]);
        assert_eq!(props[2].inherited[0].lemma, "parser");
        assert!(props.iter().all(|p| p.orphans.is_empty()));
    }

    #[test]
    fn a_pronoun_without_a_possible_noun_is_an_orphan() {
        let props = resolve_all(&[
            c("Formatta lo schema JSON delle risposte").verb("formattare", Action::Emit).obj("lo schema JSON delle risposte", "schema", &["json", "risposta"], M, S),
            c("Mantienila retrocompatibile").verb("mantenere", Action::Preserve).enclitic("la", F, S),
        ]);
        assert_eq!(props[1].orphans.len(), 1);
        assert_eq!(props[1].resolved, "Mantienila retrocompatibile");
        // Il nome c'è, anche se arriva dopo.
        let props = resolve_all(&[
            c("Mantienila retrocompatibile").verb("mantenere", Action::Preserve).enclitic("la", F, S),
            c("Aggiorna la firma").verb("aggiornare", Action::Mutate).obj("la firma", "firma", &[], F, S),
        ]);
        assert!(props[0].orphans.is_empty() && props[0].links.is_empty());
    }

    #[test]
    fn the_condition_of_the_same_clause_gives_the_noun() {
        let props = resolve_all(&[c("Se la funzione è lenta, riscrivila")
            .verb("riscrivere", Action::Mutate)
            .cond(ConditionKind::If, "Se la funzione è lenta", false, &["funzione", "lento"])
            .near("la funzione", "funzione", &[], F, S)
            .enclitic("la", F, S)]);
        assert!(props[0].orphans.is_empty());
        assert_eq!(props[0].resolved, "Se la funzione è lenta, riscrivi la funzione");
        // Senza il nome riconosciuto resta il dubbio, non un errore.
        let props = resolve_all(&[c("Se l'ordine manca, crealo")
            .verb("creare", Action::Add)
            .cond(ConditionKind::If, "Se l'ordine manca", false, &["ordine", "mancare"])
            .enclitic("lo", M, S)]);
        assert!(props[0].orphans.is_empty());
    }

    #[test]
    fn english_pronouns_and_impersonal_it() {
        let props = resolve_all(&[
            c("Rewrite the parser").en().verb("rewrite", Action::Mutate).obj("the parser", "parser", &[], U, S),
            c("Do not break it").en().verb("break", Action::Mutate).ban().pron("it", U, S),
        ]);
        assert_eq!(props[1].resolved, "Do not break the parser");
        for (text, orphan) in [
            ("It is important to keep the tests green", false),
            ("Make sure it works", true),
            ("Fix it", true),
            ("It seems slow", false),
        ] {
            let at = if text.contains(" it") { "it" } else { "It" };
            let props = resolve_all(&[c(text).en().pron(at, U, S)]);
            assert_eq!(!props[0].orphans.is_empty(), orphan, "{text}");
        }
    }

    #[test]
    fn demonstratives_before_a_noun_and_whole_sentences() {
        let props = resolve_all(&[c("Fix this function").en().pron("this", U, S)]);
        assert!(props[0].orphans.is_empty());
        let props = resolve_all(&[c("Fix this").en().pron("this", U, S)]);
        assert_eq!(props[0].orphans.len(), 1);
        let props = resolve_all(&[c("L'endpoint va in errore").state(), c("Correggi questo").pron("questo", M, S)]);
        assert!(props[1].orphans.is_empty());
        assert_eq!(props[1].links[0].to, 0);
        let props = resolve_all(&[c("Lo so che è tardi").pron("Lo", M, S)]);
        assert!(props[0].orphans.is_empty());
    }

    #[test]
    fn back_references_need_a_text_before() {
        let clause = || c("Come detto sopra, aggiorna i test").verb("aggiornare", Action::Mutate).obj("i test", "test", &[], M, P);
        let props = resolve_all(&[clause()]);
        assert_eq!(props[0].orphans[0].form, "Come detto sopra");
        let props = resolve_all(&[c("Correggi il login").verb("correggere", Action::Mutate), clause()]);
        assert!(props[1].orphans.is_empty());
    }

    #[test]
    fn units_and_formats_are_not_what_a_pronoun_means() {
        let props = resolve_all(&[
            c("Esporta la tabella in CSV")
                .verb("esportare", Action::Emit)
                .obj("la tabella", "tabella", &[], F, S)
                .near("CSV", "csv", &[], U, N),
            c("Ordinala per data").verb("ordinare", Action::Mutate).enclitic("la", F, S),
        ]);
        assert_eq!(props[1].resolved, "Ordina la tabella per data");
    }
}
