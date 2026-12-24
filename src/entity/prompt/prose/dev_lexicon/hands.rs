//! Mani ferme: chi vuole solo un'analisi, e i percorsi da non toccare.

use std::ops::Range;
use std::sync::OnceLock;

use super::super::cards::{canon, inside, path_key, same_path, Claim, Fact, Policy, Word};
use super::super::props::Prop;
use super::super::{lexicon, Action, ClauseKind, Force};
use super::pattern::Phrases;
use super::scene;
use super::Reading;

/// Asse di chi chiede solo di guardare.
pub const ONLY_LOOK: &str = "mani:codice";

const LOOK: &str = "solo/soltanto/only/just .. suggerimenti/suggestions/consigli/feedback/osservazioni/parere/proposte/advice/findings/comments/analisi/analysis/spiegazione/explanation/review/report/diagnosi/analizza*/analyze/analyse/report/explain/spiega*/segnala*/describe/descriv* | \
     non/not/never/t/senza/without/niente/no scrivere/scrivi/write/writing/modificare/modify/modifying/toccare/touch/touching/cambiare/change/changing/fix/fixing/correggere/implement/implementare? any/alcun/il/the/nessun? codice/code/niente/nulla/anything/nothing";

const WORKING: &[&str] = &["implementare", "implement", "correggere", "fix", "sviluppare", "develop", "rifattorizzare", "refactor", "riscrivere", "rewrite", "risolvere", "resolve", "programmare"];

/// «Non scrivere codice» contro «implementa la correzione».
pub(super) fn read(r: &Reading, out: &mut Vec<Fact>) {
    static TABLE: OnceLock<Phrases<()>> = OnceLock::new();
    if r.clause.kind == ClauseKind::Question || r.waived() {
        return;
    }
    offered(r, out);
    let mut put = |yes: bool, span: Range<usize>| {
        let claim = Claim::One(if yes { "sì" } else { "no" }.into());
        out.push(Fact { policy: Policy::Work, implied: yes, ..Fact::new(ONLY_LOOK, claim, r.range(&span), r.quote(&span)) });
    };
    let look = TABLE.get_or_init(|| Phrases::new([(LOOK, ())])).find(r.words, |_, _| true).into_iter().map(|(s, _)| s).find(|s| r.free(s));
    if let Some(span) = look {
        // «Non modificare il codice del parser», «solo un report in PDF»: parla di altro.
        let rest = r.words[span.end..].iter().filter(|w| !matches!(w.text.as_str(), "ancora" | "yet" | "ora" | "now" | "per" | "for" | "del" | "dei" | "the" | "of" | "bug" | "problema" | "problemi" | "problem" | "problems" | "issue" | "issues"));
        let report = r.clause.verb.as_ref().is_none_or(|v| !matches!(v.action, Action::Mutate | Action::Remove) || r.clause.negated);
        if rest.count() == 0 && report {
            put(false, span);
        }
        return;
    }
    let Some(verb) = r.clause.verb.as_ref().filter(|v| WORKING.contains(&v.lemma.as_str())) else { return };
    let prose = r.words.iter().any(|w| matches!(canon(&w.text), "test" | "documentazione" | "readme" | "testo" | "text" | "refuso" | "typo" | "traduzione" | "guida" | "grammatica" | "articolo" | "email"));
    if !r.clause.negated && r.clause.force != Force::Ban && r.request && !prose {
        if let Some(at) = r.words.iter().position(|w| r.clause.range.start + w.range.start == verb.range.start) {
            put(true, at..at + 1);
        }
    }
}

/// Assi di quello che chi usa il programma può fare: «un messaggio non si cancella».
pub const CAN_DO: &str = "si può:";

/// «I messaggi non si possono cancellare» contro «un pulsante per eliminare il messaggio».
fn offered(r: &Reading, out: &mut Vec<Fact>) {
    let Some(verb) = &r.clause.verb else { return };
    let act = |w: &Word| lexicon::italian_verbs(&w.text).into_iter().map(|v| v.lemma).chain(lexicon::english_verb(&w.text).map(|v| v.lemma)).find_map(|v| scene::event(&v));
    let objects = |words: &[Word]| words.iter().filter_map(|w| scene::thing_key(w, r.prop.lang, false, false)).take(3).collect::<Vec<_>>();
    let (at, yes) = if r.clause.negated || r.clause.force == Force::Ban {
        // Solo quello che vale per tutti: «non cancellare la tabella» riguarda chi lavora.
        let can = r.has(&["può", "possono", "can", "cannot", "deve", "devono", "must", "possibile", "possible"]);
        let Some(at) = r.words.iter().position(|w| can && r.clause.range.start + w.range.start == verb.range.start) else { return };
        (at, false)
    } else if verb.action == Action::Add && r.has(&["bottone", "pulsante", "button", "link", "comando", "command", "endpoint", "rotta", "route", "azione", "action", "opzione", "option", "possibilità", "voce", "icona", "icon", "menu"]) {
        let Some(at) = (1..r.words.len()).find(|i| matches!(r.text(i - 1), "per" | "to" | "di") && act(&r.words[*i]).is_some()) else { return };
        (at, true)
    } else {
        return;
    };
    let Some(event) = act(&r.words[at]) else { return };
    let after = objects(&r.words[at + 1..]);
    let named = if after.is_empty() { objects(&r.words[..at]) } else { after };
    let span = at..at + 1;
    for object in named {
    out.push(Fact { policy: Policy::Work, ..Fact::new(format!("{CAN_DO}{event}:{object}"), Claim::One(if yes { "sì" } else { "no" }.into()), r.range(&span), r.quote(&span)) });
    }
}

/// Un percorso nominato, con le parole che lo dicono.
#[derive(Clone, Debug, PartialEq)]
pub struct Path {
    pub key: String,
    /// In [`super::super::Sentence::text`].
    pub range: Range<usize>,
}

fn paths(prop: &Prop, words: &[Word]) -> Vec<Path> {
    let base = prop.clause.range.start;
    let text = &prop.clause.text;
    let mut out = Vec::new();
    for (i, word) in words.iter().enumerate() {
        let near = |k: usize| words.get(k).map_or("", |w| w.text.as_str());
        let slashed = text.get(word.range.end..).is_some_and(|t| t.starts_with('/')) || text.get(..word.range.start).is_some_and(|t| t.ends_with('/') && !t.ends_with("//"));
        let file = word.text.rsplit_once('.').is_some_and(|(name, ext)| name.len() > 1 && (1..=5).contains(&ext.len()) && ext.chars().all(char::is_alphabetic));
        let folder = matches!(near(i.wrapping_sub(1)), "cartella" | "directory") || matches!(near(i + 1), "folder" | "directory" | "dir");
        let named = word.text.contains('/') || slashed || file || folder;
        let plain = matches!(word.text.as_str(), "the" | "this" | "that" | "di" | "del" | "in" | "and" | "or" | "e" | "o") || word.text.contains("://");
        if named && !plain {
            out.push(Path { key: path_key(&word.text), range: base + word.range.start..base + word.range.end });
        }
    }
    out
}

/// Percorsi che la proposizione vuole lasciare com'è (`false`) o cambia (`true`).
pub fn touched(prop: &Prop, words: &[Word], request: bool) -> (Vec<Path>, Vec<Path>) {
    let clause = &prop.clause;
    let Some(verb) = clause.verb.as_ref().filter(|_| request) else { return Default::default() };
    let whole = !words.iter().any(|w| matches!(w.text.as_str(), "nome" | "name" | "from" | "da" | "dal" | "dalla" | "come" | "like" | "esistenti" | "existing"));
    let alone = verb.action == Action::Preserve && words.iter().any(|w| matches!(w.text.as_str(), "alone" | "stare" | "untouched" | "intatta" | "intatto" | "com" | "is"));
    if clause.negated && matches!(verb.lemma.as_str(), "toccare" | "modificare" | "cambiare" | "alterare" | "touch" | "modify" | "change" | "edit" | "alter") || alone {
        return (paths(prop, words), Vec::new());
    }
    if !clause.negated && whole && clause.force != Force::Ban && matches!(verb.action, Action::Mutate | Action::Add | Action::Remove) {
        return (Vec::new(), paths(prop, words));
    }
    Default::default()
}

/// `path` è `kept` o ci sta dentro.
pub fn covers(kept: &Path, path: &Path) -> bool {
    let deep = !kept.key.contains('/') && !kept.key.contains('.') && path.key.split('/').rev().skip(1).any(|part| part == kept.key);
    same_path(&kept.key, &path.key) || inside(&path.key, &kept.key) || deep
}
