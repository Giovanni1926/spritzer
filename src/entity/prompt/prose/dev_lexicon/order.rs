//! Cosa viene prima e cosa dopo: «prima le migrazioni, poi i container».

use std::ops::Range;

use super::super::cards::{words, Card, Claim, Fact, Policy, Word};
use super::super::props::Prop;
use super::super::{lexicon, ConditionKind};
use super::Reading;

/// Azioni che si ripetono: stanno sia prima sia dopo un'altra.
const REPEATED: &[&str] = &[
    "test", "backup", "verifica", "controllo", "check", "log", "review", "lint", "linter", "commit", "build", "conferma", "approvazione", "typecheck", "fine", "inizio",
];

/// Chiave di un passo: il primo nome che dice qualcosa, o il nome del verbo.
fn step(r: &Reading, words: impl Iterator<Item = usize>) -> Option<(String, Range<usize>)> {
    // «L'avvio dei container»: il passo sono i container.
    const STARTS: &[&str] = &["avvio", "esecuzione", "lancio", "partenza", "start", "startup", "launch", "execution", "completamento", "completion", "termine", "volta", "passo", "step"];
    let mut verb = None;
    for i in words {
        let word: &Word = &r.words[i];
        let text = word.text.as_str();
        if let Some(form) = lexicon::italian_verbs(text).into_iter().map(|v| v.lemma).chain(lexicon::english_verb(text).map(|v| v.lemma)).find_map(|v| super::scene::event(&v)) {
            verb = verb.or(Some((form.to_string(), i..i + 1)));
            continue;
        }
        if let Some(key) = super::scene::thing_key(word, r.prop.lang, true, false).filter(|k| k.chars().count() > 2 && !STARTS.contains(&k.as_str())) {
            return Some((key, i..i + 1));
        }
    }
    verb
}

/// «Fai X prima di Y», «X dopo Y»: un fatto sull'ordine dei due.
pub(super) fn read(r: &Reading, out: &mut Vec<Fact>) {
    let base = r.clause.range.start;
    for c in &r.clause.conditions {
        let earlier = match c.kind {
            ConditionKind::Before if !c.negated => true,
            ConditionKind::After => false,
            _ => continue,
        };
        let inside = |i: &usize| c.range.contains(&(base + r.words[*i].range.start));
        let Some((own, span)) = step(r, (0..r.words.len()).filter(|i| !r.limited[*i])) else { continue };
        let Some((other, _)) = step(r, (0..r.words.len()).filter(inside)) else { continue };
        if own == other || [&own, &other].iter().any(|k| REPEATED.contains(&k.as_str())) || r.negated(&span) {
            continue;
        }
        out.push(fact(&own, &other, earlier, r.range(&span), c.text.clone()));
    }
}

/// `own` viene prima (o dopo) di `other`. Con [`Fact::only`] perché il «prima di» è il valore, non
/// un limite.
fn fact(own: &str, other: &str, earlier: bool, range: Range<usize>, shown: String) -> Fact {
    let first_is_own = own < other;
    let axis = if first_is_own { format!("ordine:{own}:{other}") } else { format!("ordine:{other}:{own}") };
    let claim = Claim::One(if earlier == first_is_own { "prima" } else { "dopo" }.into());
    Fact { policy: Policy::Work, only: true, ..Fact::new(axis, claim, range, shown) }
}

/// «Prima esegui le migrazioni e poi avvia i container»: il fatto va sulla prima delle due.
pub(super) fn sequence(props: &[Prop], cards: &mut [Card]) {
    for i in 0..props.len().saturating_sub(1) {
        let (a, b) = (&props[i], &props[i + 1]);
        let near = b.clause.sentence == a.clause.sentence;
        let (first, second) = (words(&a.clause.text), words(&b.clause.text));
        let starts = first.iter().take(2).any(|w| matches!(w.text.as_str(), "prima" | "first")) && a.clause.conditions.is_empty();
        if !(near && (cards[i + 1].then || starts)) || a.clause.negated || b.clause.negated {
            continue;
        }
        let (ra, rb) = (Reading::new(a, &first), Reading::new(b, &second));
        let (Some((own, span)), Some((other, _))) = (step(&ra, 0..first.len()), step(&rb, 0..second.len())) else { continue };
        if own == other || [&own, &other].iter().any(|k| REPEATED.contains(&k.as_str())) {
            continue;
        }
        let shown = a.clause.text.clone();
        let range = ra.range(&span);
        cards[i].claims.push(fact(&own, &other, true, range, shown));
    }
}
