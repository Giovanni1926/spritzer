//! Cose che devono restare come sono, e file oltre i quali non si va.
//!
//! «L'interfaccia deve restare identica», «keep the config format unchanged», «tocca solo tax.py».

use std::ops::Range;
use std::sync::OnceLock;

use super::super::cards::{canon, Claim, Fact, Policy};
use super::super::{Action, ClauseKind, Force};
use super::pattern::Phrases;
use super::scene::{Role, Scene, OPPOSITES};
use super::work::FROZEN;
use super::Reading;

const SAME: &str = "deve/devono/dev/must/should/has/have/to/keep/lascia*/tieni/mantieni/leave/resta/restano/restino/resti/rimane/rimangono/rimanga/stay/stays/remain/remains/be/is/are/essere/restare/rimanere .. .. \
     identic*/invariat*/unchanged/uguale/uguali/intatt*/untouched/immutat* | byte for byte | byte-for-byte | pixel perfect/per | pixel-perfect | exactly/esattamente as/come it/they/is/are/prima/adesso/ora/oggi/before | as/come it/they is/are/oggi/prima/adesso/before | \
     stay/stays/remain/remains/be/keep/keeps/kept .. the same | restare/resta/restano/restino/rimanere/rimanga/essere/tieni/mantieni/lascia .. lo/la/gli/le/il stesso/stessa/stessi/stesse | così com è/era | non/not/never/t/mai .. deve/devono/must/should/may/va/vanno .. cambi*/change/changes/variare | \
     must/should/may/can not/never change | lascia*/leave/keep/tieni/mantieni .. in place | lascia*/leave .. alone/stare/perdere | non cambi/cambino/cambia/varia/vari mai? | as is | as-is";

const SCHEMA: &[&str] = &["schema", "database", "tabella", "colonna", "indice", "campo"];
const LOOKS: &str = "interfaccia/ui/grafica/aspetto/design/layout/look/interface/appearance/visuals/schermata/schermate/screens";
const MOVES: &[&str] = &[
    "spostare", "move", "cambiare", "change", "restyle", "ridisegnare", "redesign", "colorare", "ingrandire", "rimpicciolire", "allargare", "enlarge", "resize", "aggiungere", "add", "togliere", "remove", "rimuovere",
    "nascondere", "hide", "mettere", "put", "place", "sostituire", "replace", "aggiornare", "update", "rename", "rinominare", "modificare", "modify", "rendere", "make",
];

struct Tables {
    same: Phrases<()>,
    looks: Phrases<()>,
    only: Phrases<()>,
}

fn tables() -> &'static Tables {
    static TABLES: OnceLock<Tables> = OnceLock::new();
    TABLES.get_or_init(|| Tables {
        same: Phrases::new([(SAME, ())]),
        looks: Phrases::new([(LOOKS, ())]),
        only: Phrases::new([(
            "tocca*/modific*/cambia*/touch/modify/change/edit/lavora/work/interveni*/limit*/restrict/resta/stay/changes/modifiche .. solo/soltanto/only/unicamente/just | solo/only/soltanto .. tocca*/modific*/cambia*/touch/modify/change/changing/edit/editing | limit*/restrict/confine .. a/to/al/alla",
            (),
        )]),
    })
}

fn act(axis: &str, yes: bool, range: Range<usize>, shown: String) -> Fact {
    Fact { policy: Policy::Act, implied: yes, ..Fact::new(axis, Claim::One(if yes { "sì" } else { "no" }.into()), range, shown) }
}

fn is_path(text: &str) -> bool {
    text.rsplit_once('.').is_some_and(|(name, ext)| !name.is_empty() && (1..=6).contains(&ext.len()) && ext.chars().all(char::is_alphanumeric) && !ext.starts_with(|c: char| c.is_ascii_digit())) || text.trim_matches('/').contains('/')
}

pub(super) fn read(r: &Reading, scene: &Scene, out: &mut Vec<Fact>) {
    if r.clause.kind == ClauseKind::Question || r.waived() {
        return;
    }
    let t = tables();
    let action = r.clause.verb.as_ref().map(|v| v.action);
    let verb = r.clause.verb.as_ref().map_or("", |v| v.lemma.as_str());
    let changes = !r.clause.negated && r.clause.force != Force::Ban && r.request;
    let same = t.same.find(r.words, |_, _| true).into_iter().map(|(s, _)| s).find(|s| r.free(s));
    let looks = t.looks.find(r.words, |_, _| true).into_iter().map(|(s, _)| s).next();
    let hands_off = r.clause.negated && matches!(action, Some(Action::Mutate));
    if let Some(span) = same.clone().filter(|_| !matches!(verb, "fare" | "do" | "restituire" | "return")) {
        if !out.iter().any(|f| f.axis == FROZEN) {
            // Dentro la formula c'è anche la cosa: «il *formato del file* deve restare uguale».
            let loose = t.same.skipped(r.words, &span).into_iter().map(|i| r.range(&(i..i + 1))).collect();
            out.push(Fact { firm: true, loose, ..act(FROZEN, false, r.range(&span), r.quote(&span)) });
        }
    }
    // «Non modificare lo schema del database», «aggiungi una colonna».
    let schema = |list: &[&str]| scene.changed().and_then(|g| g.into_iter().find(|t| list.contains(&t.key.as_str())).map(|t| t.range.start)).and_then(|s| r.words.iter().position(|w| r.clause.range.start + w.range.start == s));
    if let Some(at) = schema(&["schema"]).filter(|_| hands_off) {
        out.push(Fact { firm: true, nouns: SCHEMA, ..act("resta:schema", false, r.range(&(at..at + 1)), r.quote(&(at..at + 1))) });
    } else if let Some(at) = schema(&["colonna", "indice", "tabella"]).filter(|_| changes && matches!(action, Some(Action::Add | Action::Remove))) {
        out.push(Fact { nouns: SCHEMA, ..act("resta:schema", true, r.range(&(at..at + 1)), r.quote(&(at..at + 1))) });
    }
    // L'aspetto: chi lo vuole uguale non vuole bottoni spostati.
    if let Some(span) = looks.filter(|_| same.is_some() || hands_off) {
        out.push(Fact { policy: Policy::Work, firm: true, ..act("resta:aspetto", false, r.range(&span), r.quote(&span)) });
    } else if changes && MOVES.contains(&verb) {
        const VISUAL: &[&str] = &["bottone", "colore", "sfondo", "bordo", "carattere", "margine", "layout", "icona", "logo", "animazione", "ombra", "spaziatura", "tema", "intestazione", "piede"];
        let base = r.clause.range.start;
        let head = scene.changed().and_then(|g| g.into_iter().find(|t| VISUAL.contains(&t.key.as_str())));
        if let Some(at) = head.and_then(|t| r.words.iter().position(|w| base + w.range.start == t.range.start)) {
            out.push(Fact { policy: Policy::Work, ..act("resta:aspetto", true, r.range(&(at..at + 1)), r.quote(&(at..at + 1))) });
        }
    }
    files(r, t, changes && matches!(action, Some(Action::Mutate | Action::Add | Action::Remove)), out);
    attributes(r, scene, changes, out);
}

/// «Tocca solo tax.py» contro «aggiorna anche checkout.py».
fn files(r: &Reading, t: &Tables, changes: bool, out: &mut Vec<Fact>) {
    let paths: Vec<usize> = (0..r.words.len()).filter(|i| is_path(r.text(*i)) && r.free(&(*i..*i + 1))).collect();
    if paths.is_empty() || r.clause.negated {
        return;
    }
    let only = !t.only.find(r.words, |_, _| true).is_empty() || r.clause.exclusive && changes;
    if !(only || changes) {
        return;
    }
    for i in paths {
        let text = r.text(i);
        if !only && ["test", "spec", "readme", "changelog", "docs"].iter().any(|s| text.contains(s)) {
            continue;
        }
        let span = i..i + 1;
        out.push(Fact { policy: Policy::Listed, only, implied: !only, ..Fact::new("perimetro:file", Claim::One(super::super::cards::path_key(text)), r.range(&span), r.quote(&span)) });
    }
}

/// Specie di cose che sono o l'una o l'altra: «tutte le sottoreti devono essere private».
const EITHER: usize = 1;

/// «Tutte le sottoreti private» contro «in una sottorete pubblica»: un aggettivo contrario sullo
/// stesso nome.
fn attributes(r: &Reading, scene: &Scene, changes: bool, out: &mut Vec<Fact>) {
    for (at, word) in r.words.iter().enumerate() {
        let key = canon(&word.text);
        for (value, other) in OPPOSITES.iter().take(EITHER).flat_map(|g| g.iter().map(move |v| (*v, *g))) {
            if key != value {
                continue;
            }
            let own = scene.things.iter().find(|t| r.clause.range.start + word.range.start == t.range.start);
            let is_noun = |x: &&super::scene::Thing| x.key != key && !other.contains(&x.key.as_str()) && !x.range.is_empty();
            // «La sottorete privata», «le sottoreti devono essere private».
            let noun = own.and_then(|t| scene.things.iter().find(|x| x.group == t.group && is_noun(x)));
            let Some(noun) = noun.or_else(|| scene.things.iter().find(|x| x.role == Role::Core && is_noun(x)).filter(|_| r.has(&["essere", "be", "è", "sono", "is", "are", "siano", "sia"]))) else { continue };
            let must = scene.wide || r.clause.exclusive || r.clause.force == Force::Must;
            if !(must || changes && matches!(noun.role, Role::Core | Role::Place)) {
                continue;
            }
            let span = at..at + 1;
            let claim = if r.negated(&span) { Claim::Not(value.into()) } else { Claim::One(value.into()) };
            out.push(Fact { policy: Policy::Listed, only: scene.wide || r.clause.exclusive, implied: true, ..Fact::new(format!("com'è:{}", noun.key), claim, r.range(&span), r.quote(&span)) });
        }
    }
}
