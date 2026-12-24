//! Cose che ci devono essere o no, qualunque siano: «niente emoji» e «chiudi con un'emoji».
//!
//! Non serve una tabella: basta che una proposizione escluda un nome e l'altra lo metta, lo usi o
//! lo faccia con un verbo dello stesso tipo.

use std::ops::Range;

use super::super::cards::{is_soft, Card};
use super::super::{Action, Force};
use super::scene::{akin, is_container, Role, Thing};
use crate::entity::i18n::Lang;

/// Un nome escluso o messo da una proposizione.
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub key: String,
    /// Le altre parole del suo gruppo: «cookie *di terze parti*».
    pub besides: Vec<String>,
    /// In [`super::super::Sentence::text`].
    pub range: Range<usize>,
    pub kind: Kind,
    pub how: How,
}

/// Che tipo di verbo lo riguarda.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Mettere, usare, avere.
    Put,
    /// Farne uno nuovo.
    Create,
    Send,
    Show,
    Store,
    Call,
    Ask,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum How {
    /// È quello che si chiede o si vieta.
    Object,
    /// Con che cosa si fa: «con un'emoji», «senza JavaScript».
    Means,
    /// «In una sottoquery».
    Inside,
}

fn kind_of_verb(card: &Card) -> Option<Kind> {
    let Some(verb) = card.verb.as_deref() else { return Some(Kind::Put) };
    Some(match verb {
        "mandare" | "inviare" | "spedire" | "notificare" | "send" | "notify" | "email" | "deliver" | "recapitare" => Kind::Send,
        "mostrare" | "visualizzare" | "stampare" | "esporre" | "show" | "display" | "print" | "expose" | "render" | "log" | "loggare" => Kind::Show,
        "salvare" | "memorizzare" | "conservare" | "archiviare" | "persistere" | "store" | "save" | "persist" | "keep" | "retain" => Kind::Store,
        "chiamare" | "invocare" | "contattare" | "call" | "invoke" | "contact" => Kind::Call,
        "chiedere" | "richiedere" | "domandare" | "ask" | "require" | "request" | "prompt" => Kind::Ask,
        "creare" | "aggiungere" | "scrivere" | "generare" | "introdurre" | "create" | "add" | "write" | "generate" | "introduce" | "build" | "make" | "definire" | "define" => Kind::Create,
        "usare" | "utilizzare" | "adottare" | "sfruttare" | "mettere" | "inserire" | "includere" | "installare" | "chiudere" | "iniziare" | "finire" | "allegare" | "avere" | "contenere"
        | "impiegare" | "use" | "utilize" | "adopt" | "employ" | "put" | "insert" | "include" | "embed" | "install" | "attach" | "have" | "contain" | "end" | "start" | "close" | "begin"
        | "leverage" | "rely" | "essere" | "be" | "prevedere" | "mantenere" | "tenere" | "lasciare" | "leave" => Kind::Put,
        _ => match card.action {
            Action::Use => Kind::Put,
            Action::Add => Kind::Create,
            Action::Emit => Kind::Show,
            _ => return None,
        },
    })
}

/// Parole troppo larghe per dire che due proposizioni parlano della stessa cosa.
fn is_vague(key: &str) -> bool {
    is_container(key)
        || matches!(
            key,
            "test" | "errore" | "bug" | "commit" | "push" | "merge" | "branch" | "deploy" | "pr" | "dipendenza" | "commento" | "changelog" | "downtime" | "breaking" | "tempo" | "modo"
                | "giorno" | "problema" | "cambiamento" | "soluzione" | "esempio" | "example" | "formato" | "regola" | "spiegazione" | "conferma" | "confirmation" | "permesso" | "approvazione"
                | "caratteristica" | "feature" | "funzionalità" | "logica" | "comportamento" | "struttura" | "uso" | "use" | "nome" | "api" | "endpoint" | "database"
        )
}

/// Il nome principale di un gruppo e quello che lo precisa. In inglese il principale è l'ultimo;
/// se è un contenitore («uno script JS») conta chi lo precisa.
fn head(group: &[&Thing], lang: Lang) -> Option<(usize, Vec<String>)> {
    let plain = |i: &usize| !is_vague(&group[*i].key);
    let order: Vec<usize> = if lang == Lang::En { (0..group.len()).rev().collect() } else { (0..group.len()).collect() };
    let first = *order.first()?;
    let at = if is_container(&group[first].key) { order.into_iter().find(plain)? } else { Some(first).filter(plain)? };
    let besides = group.iter().enumerate().filter(|(i, t)| *i != at && !is_soft(&t.key) && !is_container(&t.key)).map(|(_, t)| t.key.clone()).collect();
    Some((at, besides))
}

fn groups(card: &Card) -> Vec<Vec<&Thing>> {
    let mut out: Vec<Vec<&Thing>> = Vec::new();
    for t in &card.scene.things {
        match out.last_mut() {
            Some(last) if last[0].group == t.group => last.push(t),
            _ => out.push(vec![t]),
        }
    }
    out
}

fn item(group: &[&Thing], lang: Lang, kind: Kind, how: How) -> Option<Item> {
    let (at, besides) = head(group, lang)?;
    Some(Item { key: group[at].key.clone(), besides, range: group[at].range.clone(), kind, how })
}

/// Quello che la proposizione esclude.
pub fn banned(card: &Card, lang: Lang) -> Vec<Item> {
    if card.force == Force::Allowed || !card.request {
        return Vec::new();
    }
    let verbless = card.verb.is_none();
    let mut out = Vec::new();
    for group in groups(card) {
        if group[0].denied {
            let how = if verbless { How::Object } else { How::Means };
            out.extend(item(&group, lang, Kind::Put, how));
        } else if card.ban && !matches!(card.action, Action::Preserve | Action::Skip) && group[0].role == Role::Core {
            // «Non usare cursori»; senza verbo, «not inheritance».
            out.extend(kind_of_verb(card).and_then(|k| item(&group, lang, k, How::Object)));
        }
    }
    out
}

/// Quello che la proposizione mette, usa o fa.
pub fn used(card: &Card, lang: Lang) -> Vec<Item> {
    let leaves = matches!(card.action, Action::Remove | Action::Skip | Action::Preserve) || matches!(card.verb.as_deref(), Some("sostituire" | "rimpiazzare" | "replace" | "swap" | "convertire" | "convert"));
    if card.ban || leaves || !card.request {
        return Vec::new();
    }
    let kind = kind_of_verb(card);
    let mut out = Vec::new();
    for group in groups(card).into_iter().filter(|g| !g[0].denied) {
        let (kind, how) = match (group[0].role, kind) {
            (Role::Core, Some(kind)) => (kind, How::Object),
            (Role::Means, _) if group[0].tool => (Kind::Put, How::Means),
            (Role::Place, _) if group[0].tool => (Kind::Put, How::Inside),
            _ => continue,
        };
        out.extend(item(&group, lang, kind, how));
    }
    out
}

/// Chi esclude `ban` esclude anche quell'uso.
pub fn clash(ban: &Item, used: &Item) -> bool {
    let same_kind = match (ban.kind, used.kind) {
        // «Non creare file nuovi» lascia usare quelli che ci sono.
        (Kind::Create, k) => k == Kind::Create,
        (Kind::Put, Kind::Put | Kind::Create) => true,
        (a, b) => a == b,
    };
    // «Niente cookie di terze parti» non vieta gli altri cookie.
    let covered = ban.besides.iter().all(|b| used.besides.iter().any(|u| akin(b, u)));
    same_kind && covered && akin(&ban.key, &used.key)
}
