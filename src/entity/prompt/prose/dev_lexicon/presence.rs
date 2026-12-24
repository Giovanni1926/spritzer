//! Cose che ci devono essere o no, qualunque siano: «niente emoji» e «chiudi con un'emoji».
//!
//! Non serve una tabella: basta che una proposizione escluda un nome e l'altra lo metta, lo usi o
//! lo faccia con un verbo dello stesso tipo.

use std::ops::Range;
use std::sync::OnceLock;

use super::super::cards::{is_soft, Card, Word};
use super::super::props::Prop;
use super::super::{Action, ClauseKind, Force};
use super::pattern::Phrases;
use super::scene::{akin, is_container, Role, Thing, DENYING};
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
    /// Parola larga («i test», «il deploy»): conta solo se la riserva qualcun altro.
    pub wide: bool,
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
    /// Lo fa qualcun altro, o non ora: «ci penso io», «fuori ambito».
    Reserved,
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

/// Non sono cose, anche se stanno dove ci sarebbe un nome.
fn is_no_thing(key: &str) -> bool {
    let participle = key.is_ascii() && key.ends_with("ed") && key.len() > 5;
    participle
        || matches!(
            key,
            "quiet" | "silent" | "shown" | "else" | "wrong" | "short" | "long" | "true" | "false" | "null" | "blank" | "empty" | "left" | "right" | "altro" | "altra" | "altri" | "altre" | "stesso"
                | "stessa" | "capo" | "answer" | "yes" | "point" | "kind" | "sort" | "matter" | "idea" | "sense" | "senso" | "fretta" | "hurry" | "rush" | "dubbio" | "doubt" | "bisogno" | "problemi"
        )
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
fn head(group: &[&Thing], lang: Lang, wide: bool) -> Option<(usize, Vec<String>)> {
    let plain = |i: &usize| if wide { !is_container(&group[*i].key) } else { !is_vague(&group[*i].key) };
    let order: Vec<usize> = if lang == Lang::En { (0..group.len()).rev().collect() } else { (0..group.len()).collect() };
    let first = *order.first()?;
    let at = if is_container(&group[first].key) { order.into_iter().find(plain)? } else { Some(first).filter(plain)? };
    let besides = group.iter().enumerate().filter(|(i, t)| *i != at && !is_soft(&t.key) && !is_container(&t.key)).map(|(_, t)| t.key.clone()).collect();
    Some((at, besides))
}

/// Contenitori che si possono contare: «nessuna tabella nuova» contro «crea la tabella export».
fn named(group: &[&Thing], lang: Lang) -> Option<(usize, Vec<String>)> {
    let kind = |t: &&Thing| is_countable(&t.key);
    let at = if lang == Lang::En { group.iter().rposition(|t| kind(&t)) } else { group.iter().position(|t| kind(&t)) }?;
    Some((at, group.iter().enumerate().filter(|(i, t)| *i != at && !is_soft(&t.key)).map(|(_, t)| t.key.clone()).collect()))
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
    let (at, besides) = head(group, lang, true).or_else(|| (kind == Kind::Create).then(|| named(group, lang)).flatten())?;
    if is_no_thing(&group[at].key) {
        return None;
    }
    // Un contenitore da creare si conta: «nessuna tabella nuova».
    let counted = kind == Kind::Create && is_countable(&group[at].key);
    Some(Item { key: group[at].key.clone(), besides, range: group[at].range.clone(), kind, how, wide: is_vague(&group[at].key) && !counted })
}

fn is_countable(key: &str) -> bool {
    matches!(key, "tabella" | "file" | "classe" | "colonna" | "campo" | "pagina" | "funzione" | "servizio" | "modulo" | "cartella" | "script" | "componente")
}

/// La cosa la fa chi scrive o qualcun altro, o non fa parte del lavoro.
const RESERVED: &str = "lo/la/li/le/l faccio/scrivo/gestisco/sistemo/preparo/seguo/curo/aggiungo/creo/aggiorno/lancio .. io/dopo/poi? | ci penso/pensa/pensiamo/pensano io/noi/lui/il/la/loro? | me ne occupo | ce ne occupiamo | se ne occupa/occupano | \
     lascia*/lasciate .. a me/noi/loro | li/le/lo/la fa/fanno/scrive/scrivono/gestisce/cura/segue .. il/la/un/altro team/collega/reparto? | i ll do/handle/write/take/add/make/deal/run/manage/update/create/fix | i will do/handle/write/take/add/make/deal/run/manage/update/create/fix | i m handling/writing/doing | \
     leave .. to me/us/them | handled/done/managed/written/owned/covered by me/us/the/another/our/someone | fuori ambito/scope/perimetro | out of scope | out-of-scope | not/non in scope | not/non part of this/the | non fa/fanno parte | non è/sono compito/tuo/oggetto/necessari* | not your job/task/concern | is/are my job | is/are on me | \
     un/another altro team | in un altro ticket/issue/pr/momento | in a separate/different/later/follow-up/another ticket/issue/pr/task | in a follow-up";

fn is_reserved(prop: &Prop, words: &[Word]) -> bool {
    static TABLE: OnceLock<Phrases<()>> = OnceLock::new();
    let hits = TABLE.get_or_init(|| Phrases::new([(RESERVED, ())])).find(words, |_, _| true);
    (prop.clause.by_user || !hits.is_empty()) && prop.clause.kind != ClauseKind::Question
}

/// «Niente», «senza», «no»: dicono da sole che la cosa non ci deve essere.
pub fn denies(word: &str) -> bool {
    DENYING.contains(&word) || matches!(word, "not" | "non" | "never" | "mai")
}

/// Quello che la proposizione esclude.
pub fn banned(card: &Card, prop: &Prop, words: &[Word]) -> Vec<Item> {
    let lang = prop.lang;
    if is_reserved(prop, words) && !card.exception && card.limits.is_empty() {
        let mut out: Vec<Item> = groups(card).iter().filter(|g| g[0].role == Role::Core).filter_map(|g| item(g, lang, Kind::Create, How::Reserved)).collect();
        if let (true, Some(event), Some(verb)) = (out.is_empty(), card.scene.event, &prop.clause.verb) {
            out.push(Item { key: event.into(), besides: Vec::new(), range: verb.range.clone(), kind: Kind::Create, how: How::Reserved, wide: true });
        }
        return out;
    }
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
pub fn used(card: &Card, lang: Lang, words: &[Word]) -> Vec<Item> {
    let leaves = matches!(card.action, Action::Remove | Action::Skip | Action::Preserve) || matches!(card.verb.as_deref(), Some("sostituire" | "rimpiazzare" | "replace" | "swap" | "convertire" | "convert"));
    // «In una tabella export_jobs che crei tu».
    let creates = words.windows(2).any(|w| matches!((w[0].text.as_str(), w[1].text.as_str()), ("you", "create" | "add" | "make") | ("che", "crei" | "creerai" | "aggiungi") | ("da", "creare")));
    if card.ban || leaves && !creates || !card.request {
        return Vec::new();
    }
    let kind = kind_of_verb(card);
    let mut out = Vec::new();
    for group in groups(card).into_iter().filter(|g| !g[0].denied) {
        let (kind, how) = match (group[0].role, kind) {
            (Role::Place | Role::Means, _) if creates => (Kind::Create, How::Object),
            (Role::Core, Some(kind)) => (kind, How::Object),
            (Role::Means, _) if group[0].tool => (Kind::Put, How::Means),
            (Role::Place, _) if group[0].tool => (Kind::Put, How::Inside),
            _ => continue,
        };
        out.extend(item(&group, lang, kind, how));
        if let Some((at, besides)) = named(&group, lang).filter(|_| kind == Kind::Create && how == How::Object) {
            out.push(Item { key: group[at].key.clone(), besides, range: group[at].range.clone(), kind, how, wide: false });
        }
    }
    out
}

/// Quello che la proposizione chiede di fare, per chi si è riservato la stessa cosa.
pub fn asked(card: &Card, prop: &Prop) -> Vec<Item> {
    if card.ban || !card.request || matches!(card.action, Action::Inspect | Action::Preserve | Action::Skip) {
        return Vec::new();
    }
    let mut out: Vec<Item> = groups(card).iter().filter(|g| g[0].role == Role::Core && !g[0].denied).take(1).filter_map(|g| item(g, prop.lang, Kind::Create, How::Object)).collect();
    if let (Some(event), Some(verb)) = (card.scene.event, &prop.clause.verb) {
        out.push(Item { key: event.into(), besides: Vec::new(), range: verb.range.clone(), kind: Kind::Create, how: How::Object, wide: true });
    }
    out
}

/// Chi esclude `ban` esclude anche quell'uso.
pub fn clash(ban: &Item, used: &Item) -> bool {
    if ban.how == How::Reserved {
        return akin(&ban.key, &used.key) && ban.besides.iter().all(|b| used.besides.iter().any(|u| akin(b, u)));
    }
    if ban.wide || used.wide {
        return false;
    }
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
