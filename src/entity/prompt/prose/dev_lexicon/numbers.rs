//! Numeri: quanto dura, quante volte, ogni quanto, quando, quale versione.

use std::ops::Range;
use std::sync::OnceLock;

use super::super::cards::{bound_after, bound_before, canon, number, unit, Bound, Claim, Fact, Policy};
use super::super::{lexicon, Force, Gender, Number};
use super::pattern::Phrases;
use super::Reading;
use crate::entity::i18n::Lang;

/// Cosa misura un numero, senza dire di che cosa.
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Time,
    Size,
    Percent,
    Pixels,
    Chars,
    /// Un numero e basta.
    Count,
}

struct Aspect {
    axis: &'static str,
    kind: Kind,
    policy: Policy,
    nouns: &'static [&'static str],
    names: &'static str,
}

const fn aspect(axis: &'static str, kind: Kind, nouns: &'static [&'static str], names: &'static str) -> Aspect {
    Aspect { axis, kind, policy: Policy::Thing, nouns, names }
}

const ASPECTS: &[Aspect] = &[
    aspect("timeout", Kind::Time, &["timeout", "tempo", "time", "attesa"], "timeout | timeouts | time out | tempo limite/massimo | deadline"),
    aspect("scadenza", Kind::Time, &["scadenza", "durata", "ttl", "expiry", "validità", "lifetime", "tempo"], "scad* | expir* | ttl | validità | durata/durare/dura/durano | lifetime | time to live | last/lasts | valid/valida/valido/validi for/per"),
    aspect("conservazione", Kind::Time, &["conservazione", "retention", "tempo", "periodo", "cancellazione"], "conserv* | retention | retain* | keep | tieni/tenere/mantieni/mantenere/teniamo | delet* .. after/older | elimin* .. dopo | cancell* .. dopo | rimuov* .. dopo | older than | più vecchi di"),
    aspect("attesa", Kind::Time, &["attesa", "ritardo", "delay", "pausa", "tempo"], "aspett* | attend* | attesa | wait/waits/waiting | delay | pausa | ritardo | sleep | debounce | throttle | risp* .. entro/sotto | respond* .. within/under"),
    aspect("tempo di risposta", Kind::Time, &["latenza", "latency", "tempo", "time", "risposta", "response", "p95", "p99"], "latenza | latency | response time/times | tempo/tempi di risposta | p95 | p99 | rispond* | respond* | risposta/risposte"),
    aspect("aggiornamento", Kind::Time, &["aggiornamento", "refresh", "intervallo", "interval", "polling"], "polling | poll | refresh interval | intervallo di aggiornamento | interval"),
    aspect("porta", Kind::Count, &["porta", "port", "locale", "localhost"], "porta | port | localhost | listen/listens/listening/ascolta/ascoltare/ascolti/ascolto on/su/sulla"),
    aspect("elementi per pagina", Kind::Count, &["pagina", "elemento", "risultato", "item", "paginazione", "pagination", "volta"], "per pagina | a pagina | per page | page size | a page | in ogni pagina | alla volta | at a time"),
    aspect("repliche", Kind::Count, &["replica", "istanza", "instance", "pod", "deployment", "servizio", "grappolo", "numero", "number", "autoscaler", "autoscaling", "scale", "hpa"], "replica/repliche/replicas | istanza/istanze/instance/instances | pod/pods"),
    aspect("nodi", Kind::Count, &["nodo", "node", "grappolo", "numero", "number"], "nodo/nodi/node/nodes"),
    aspect("tentativi", Kind::Count, &["tentativo", "volta", "retry", "errore", "attempt"], "tentativ* | riprov* | ritent* | retry/retries/retried/retrying | attempt/attempts"),
    aspect("copertura", Kind::Percent, &["copertura", "coverage", "test"], "copertura | coverage | coperto/coperta | covered"),
    aspect("decimali", Kind::Count, &["decimale", "cifra", "digit", "decimal"], "decimal/decimals/decimali | cifre decimali | decimal places/digits"),
    aspect("lavoratori", Kind::Count, &["worker", "thread", "processo", "process", "core"], "worker/workers | thread/threads | processi/processes paralleli/parallel? | core/cores | concurrency | concorrenza"),
    aspect("dimensione", Kind::Size, &["dimensione", "size", "peso", "limite", "limit", "massimo"], "dimensione/dimensioni | size/sizes | pes*/pesare | peso | grande/grandi | large/larger/bigger | limite/limit | upload | allegat* | bundle | file/files | attachment/attachments | immagin* | image/images | memoria/memory/ram"),
    aspect("lunghezza", Kind::Chars, &["lunghezza", "length", "minimo", "massimo", "carattere", "character"], "caratteri | characters | chars | character"),
    aspect("larghezza", Kind::Pixels, &["larghezza", "width", "larga"], "largh* | width | wide | larg*"),
    aspect("altezza in pixel", Kind::Pixels, &["altezza", "height", "alta"], "altezza | height | tall"),
    aspect("carattere", Kind::Pixels, &["font", "carattere", "size", "dimensione"], "font | font-size | testo | text"),
    aspect("spaziatura", Kind::Pixels, &["margine", "padding", "margin", "gap", "spazio", "radius", "raggio"], "margin* | padding | gap | spaziatura | spacing | radius | raggio"),
];

/// Che unità segue il numero, e il fattore per portarla a quella base.
fn measure(word: &str) -> Option<(Kind, f64)> {
    const DAY: f64 = 86_400_000.0;
    Some(match word {
        "giorno" | "giorni" | "day" | "days" | "gg" => (Kind::Time, DAY),
        "settimana" | "settimane" | "week" | "weeks" => (Kind::Time, 7.0 * DAY),
        "mese" | "mesi" | "month" | "months" => (Kind::Time, 30.0 * DAY),
        "anno" | "anni" | "year" | "years" => (Kind::Time, 365.0 * DAY),
        "tb" => (Kind::Size, 1024.0 * 1024.0 * 1024.0),
        "px" | "pixel" | "pixels" => (Kind::Pixels, 1.0),
        "percento" | "percent" => (Kind::Percent, 1.0),
        "minute" => (Kind::Time, 60_000.0),
        _ => match unit(word)? {
            ("tempo", f, _) => (Kind::Time, f),
            ("dimensione", f, _) => (Kind::Size, f),
            ("percentuale", ..) => (Kind::Percent, 1.0),
            ("caratteri", ..) => (Kind::Chars, 1.0),
            ("retry", ..) => (Kind::Count, 1.0),
            _ => return None,
        },
    })
}

const REJECTING: &str = "rifiutare bloccare scartare fallire respingere interrompere segnalare avvisare reject block fail refuse deny discard abort break warn alert rompere";

/// Ogni quanto: valore in millisecondi.
const RATES: &[(&str, f64)] = &[
    ("ogni minuto | every minute | once a minute | al minuto | per minute", 60_000.0),
    ("ogni ora | every hour | hourly | orario/oraria/orari | una volta all ora | once an hour | all/per ora | volta l ora | per hour", 3_600_000.0),
    ("ogni giorno/notte/mattina/sera/mattino | every day/night/morning/evening | daily | nightly | giornalier* | quotidian* | una volta al giorno | once a/per day | tutti i giorni | tutte le notti/sere/mattine", 86_400_000.0),
    (
        "ogni settimana/lunedì/martedì/mercoledì/giovedì/venerdì/sabato/domenica/weekend | every week/monday/tuesday/wednesday/thursday/friday/saturday/sunday/weekend | weekly | settimanal* | una volta a/alla settimana | once a/per week",
        604_800_000.0,
    ),
    ("ogni mese | every month | monthly | mensil* | una volta al mese | once a/per month", 2_592_000_000.0),
    ("ogni anno | every year | yearly | annual* | una volta all anno | once a year", 31_536_000_000.0),
];

const DAYS: &[(&str, &str)] = &[
    ("lunedì | monday | mondays", "lunedì"),
    ("martedì | tuesday | tuesdays", "martedì"),
    ("mercoledì | wednesday | wednesdays", "mercoledì"),
    ("giovedì | thursday | thursdays", "giovedì"),
    ("venerdì | friday | fridays", "venerdì"),
    ("sabato | saturday | saturdays", "sabato"),
    ("domenica | sunday | sundays", "domenica"),
];

/// Tecnologie con versioni che contano, con il nome dell'asse.
const VERSIONED: &str = "node java jdk python php ruby go golang rust react vue angular svelte next nuxt django rails laravel symfony boot \
     postgres postgresql mysql mariadb redis mongodb elasticsearch kubernetes k8s ios ipados android sdk minsdk targetsdk typescript kotlin \
     swift flutter dart net dotnet bootstrap tailwind jquery webpack vite terraform ubuntu debian alpine windows macos chrome firefox safari \
     express hibernate junit xcode gradle openapi tls http ecmascript electron pandas numpy pytorch tensorflow spark airflow oracle mssql \
     nginx nestjs jest cypress playwright eslint prisma cmake gcc qt unity unreal wordpress drupal magento odoo spring api c++ cpp sass";

/// Cose nate con una versione: usarle la richiede.
const FEATURES: &[(&str, &str, f64)] = &[
    ("match statement/statements | match/case | structural pattern matching | match//case", "python", 3010.0),
    ("walrus | walrus operator", "python", 3008.0),
    ("exception groups | tomllib", "python", 3011.0),
    ("java records | record java | record patterns", "java", 16000.0),
    ("virtual thread/threads | thread virtuali", "java", 21000.0),
    ("text blocks", "java", 15000.0),
    ("sealed classes/interfaces", "java", 17000.0),
    ("server components | react server components | useactionstate", "react", 19000.0),
    ("usetransition | usedeferredvalue | useid | usesyncexternalstore", "react", 18000.0),
    ("script setup | composition api", "vue", 3000.0),
    ("swiftdata", "ios", 17000.0),
    ("navigationstack | swift charts", "ios", 16000.0),
    ("optional chaining | nullish coalescing", "ecmascript", 2_020_000.0),
    ("top-level await", "ecmascript", 2_022_000.0),
    ("signals di angular | angular signals", "angular", 16000.0),
];

struct Tables {
    aspects: Phrases<usize>,
    rates: Phrases<f64>,
    days: Phrases<&'static str>,
    features: Phrases<(&'static str, f64)>,
}

fn tables() -> &'static Tables {
    static TABLES: OnceLock<Tables> = OnceLock::new();
    TABLES.get_or_init(|| Tables {
        aspects: Phrases::new(ASPECTS.iter().enumerate().map(|(i, a)| (a.names, i))),
        rates: Phrases::new(RATES.iter().copied()),
        days: Phrases::new(DAYS.iter().copied()),
        features: Phrases::new(FEATURES.iter().map(|(p, t, v)| (*p, (*t, *v)))),
    })
}

pub(super) fn read(r: &Reading, out: &mut Vec<Fact>) {
    let t = tables();
    let versions = versions(r, t, out);
    let rates = rates(r, t, out);
    days(r, t, out);
    let hours = hours(r, out);
    let taken = |i: usize| versions.iter().chain(&rates).chain(&hours).any(|s| s.contains(&i));
    amounts(r, t, &taken, out);
    several(r, out);
    windows(r, out);
    retention(r, out);
    jumps(r, out);
    refused(r, out);
    statuses(r, out);
}

/// «Un solo indice», «più indici», «un file per servizio»: uno o tanti, anche senza un numero.
fn several(r: &Reading, out: &mut Vec<Fact>) {
    const ONE: &[&str] = &["solo", "sola", "unico", "unica", "single", "singolo", "singola"];
    const MANY: &[&str] = &["più", "diversi", "diverse", "vari", "varie", "multiple", "several", "many", "various", "molteplici", "numerosi", "numerose", "multipli", "tanti", "tante", "separate", "distinct", "individual"];
    const APART: &[&str] = &["separati", "separate", "separato", "separata", "distinti", "distinte", "distinto", "distinta", "multipli", "multiple", "diversi", "diverse", "singoli", "singole"];
    const NAMES: &[&str] = &["page", "sign-on", "source", "responsibility", "quote", "quotes", "line", "thread", "tenant", "sign", "volta", "giorno", "colpo", "alla"];
    let noun = |i: usize| -> Option<String> {
        let text = r.text(i);
        let lemma = lexicon::noun_lemma(text, r.prop.lang, Gender::Unknown);
        let known = text.chars().count() > 2 && text.chars().all(|c| c.is_alphabetic() || c == '-') && !NAMES.contains(&text) && !ONE.contains(&text) && !MANY.contains(&text);
        let is_noun = !lexicon::italian_nouns(text).is_empty() || lemma != text || r.prop.lang == Lang::En && !super::super::cards::STOPWORDS.contains(&text) && lexicon::english_verb(text).is_none_or(|v| v.lemma != text);
        (known && is_noun && unit(text).is_none()).then(|| canon(&lemma).to_string())
    };
    let few = Claim::Span { min: 0.0, max: 1.0, cap: true };
    let lots = Claim::Span { min: 2.0, max: f64::INFINITY, cap: false };
    const COPIES: &[&str] = &["replica", "istanza", "instance", "pod"];
    let mut put = |span: Range<usize>, key: String, claim: &Claim| {
        let axis = if COPIES.contains(&key.as_str()) { "numero:repliche".to_string() } else { format!("quanti:{key}") };
        if r.free(&span) && !r.negated(&span) && !r.clause.negated && !out.iter().any(|f| f.axis == axis) {
            out.push(Fact { policy: Policy::State, ..Fact::new(axis, claim.clone(), r.range(&span), r.quote(&span)) });
        }
    };
    // Chi scala da solo ne avrà più di una.
    if let Some(i) = (0..r.words.len()).find(|i| r.text(*i).starts_with("autoscal") || matches!(r.text(*i), "hpa" | "keda")) {
        put(i..i + 1, "replica".into(), &lots);
    }
    for i in 0..r.words.len() {
        let (word, before) = (r.text(i), r.text(i.wrapping_sub(1)));
        let article = matches!(before, "un" | "uno" | "una" | "one" | "a" | "in" | "unica" | "unico");
        if ONE.contains(&word) && (article || word == "single" || word.starts_with("unic")) {
            // «Un solo turno», «one single index», «una dashboard unica».
            let next = if ONE.contains(&r.text(i + 1)) { i + 2 } else { i + 1 };
            if let Some(key) = noun(next) {
                put(i.saturating_sub(usize::from(article))..next + 1, key, &few);
            } else if word.starts_with("unic") {
                if let Some(key) = i.checked_sub(1).and_then(noun) {
                    put(i - 1..i + 1, key, &few);
                }
            }
        } else if MANY.contains(&word) && !matches!(before, "di" | "di più" | "il" | "la" | "lo" | "i" | "le" | "the" | "più" | "how" | "molto") {
            // «Più turni», non «più veloce» né «più di 3».
            let plural = |i: usize| r.prop.lang == Lang::En && r.text(i).ends_with('s') || r.prop.lang == Lang::It && lexicon::italian_nouns(r.text(i)).iter().any(|(_, _, n)| *n == Number::Plur);
            if let Some(key) = noun(i + 1).filter(|_| plural(i + 1)) {
                put(i..i + 2, key, &lots);
            }
        }
        if APART.contains(&word) && i > 0 {
            if let Some(key) = noun(i - 1) {
                put(i - 1..i + 1, key, &lots);
            }
        }
        if matches!(word, "separate" | "distinct" | "its") && matches!(before, "a" | "an" | "in" | "into" | "own") {
            if let Some(key) = noun(i + 1) {
                put(i..i + 2, key, &lots);
            }
        }
        // «Un file per servizio», «one index per tenant».
        if matches!(word, "un" | "uno" | "una" | "one" | "a" | "an") && matches!(r.text(i + 2), "per" | "for" | "ogni" | "each") && (r.text(i + 2) == "per" || matches!(r.text(i + 3), "each" | "every")) {
            let time = ["giorn", "settiman", "mes", "minut", "second", "day", "week", "month", "hour", "or", "volta"].iter().any(|s| r.text(i + 3).starts_with(s));
            let each = matches!(r.text(i + 3), "ogni" | "ciascun" | "ciascuna" | "ciascuno" | "each" | "every") || r.prop.lang == Lang::En || word != "a" && noun(i + 3).is_some() && r.text(i + 4).is_empty();
            if let Some(key) = noun(i + 1).filter(|_| each && !time) {
                put(i..(i + 4).min(r.words.len()), key, &lots);
            }
        }
    }
}

/// «Mai fra le 22 e le 8», «dalle 9 alle 18»: fra che ore, in minuti.
fn windows(r: &Reading, out: &mut Vec<Fact>) {
    let clock = |mut i: usize| -> Option<(f64, usize, bool)> {
        while matches!(r.text(i), "le" | "the" | "alle" | "ore") {
            i += 1;
        }
        let word = r.text(i);
        match word {
            "mezzanotte" | "midnight" => return Some((0.0, i + 1, true)),
            "mezzogiorno" | "noon" => return Some((720.0, i + 1, true)),
            _ => {}
        }
        let (digits, suffix) = word.split_at(word.find(|c: char| !c.is_ascii_digit()).unwrap_or(word.len()));
        let hour: f64 = digits.parse().ok().filter(|h| *h <= 24.0)?;
        let next = r.text(i + 1);
        let (suffix, end) = if matches!(suffix, "am" | "pm") { (suffix, i + 1) } else if matches!(next, "am" | "pm") { (next, i + 2) } else { ("", i + 1) };
        let minutes = suffix.strip_prefix(':').and_then(|m| m.parse::<f64>().ok()).unwrap_or(0.0);
        let hour = match suffix {
            "pm" if hour < 12.0 => hour + 12.0,
            "am" if hour == 12.0 => 0.0,
            _ => hour,
        };
        Some((hour * 60.0 + minutes, end, !suffix.is_empty()))
    };
    for i in 0..r.words.len() {
        if !matches!(r.text(i), "tra" | "fra" | "between" | "dalle" | "from") {
            continue;
        }
        let Some((from, mid, marked)) = clock(i + 1) else { continue };
        let joined = matches!(r.text(mid), "e" | "and" | "alle" | "to" | "until" | "till");
        let Some((to, end, late)) = clock(if r.text(mid) == "alle" { mid } else { mid + 1 }).filter(|_| joined) else { continue };
        if !(marked || late || matches!(r.text(i + 1), "le") || r.text(i) == "dalle") {
            continue;
        }
        let banned = r.clause.negated || r.negated(&(i..end));
        let (min, max) = if banned { (to, from) } else { (from, to) };
        if min < max {
            let span = i..end;
            out.push(Fact { policy: Policy::Thing, nouns: RATE_NOUNS, only: true, ..Fact::new("orario", Claim::Span { min, max, cap: false }, r.range(&span), r.quote(&span)) });
        }
    }
}

/// «Tieni i backup per 30 giorni», «cancella quelli più vecchi di una settimana».
fn retention(r: &Reading, out: &mut Vec<Fact>) {
    const AXIS: &str = "numero:conservazione";
    if out.iter().any(|f| f.axis == AXIS) || r.clause.kind == super::super::ClauseKind::Question {
        return;
    }
    let keeps = r.has_stem(&["conserv", "tien", "tener", "tenut", "manten", "mantien", "keep", "kept", "retain", "retention", "stored", "archivi"]);
    let drops = r.has_stem(&["cancell", "elimin", "rimuov", "delet", "remov", "purg", "drop", "butta", "scart", "expire", "scad"]);
    if keeps == drops || r.negators.first().is_some_and(|n| n.start < 3) {
        return;
    }
    for i in 0..r.words.len() {
        let one = matches!(r.text(i), "un" | "una" | "a" | "an" | "one");
        let Some(value) = number(r.text(i)).or_else(|| one.then_some(1.0)) else { continue };
        let Some((Kind::Time, factor)) = measure(r.text(i + 1)) else { continue };
        let before = |list: &[&str]| (i.saturating_sub(4)..i).any(|k| list.contains(&r.text(k)));
        let aged = before(&["più", "older", "vecchi", "vecchie", "oltre", "dopo", "after", "than", "over", "superano"]);
        if factor < 3_600_000.0 || drops && !aged || keeps && !before(&["per", "for", "last", "ultimi", "ultime", "almeno", "least"]) {
            continue;
        }
        let nouns = ASPECTS.iter().find(|a| a.axis == "conservazione").map_or(&[][..], |a| a.nouns);
        let span = i..i + 2;
        out.push(Fact { policy: Policy::Thing, nouns, only: true, ..Fact::new(AXIS, exact(value * factor), r.range(&span), r.quote(&span)) });
        return;
    }
}

/// «Rifiuta i file oltre 5 MB»: il massimo è 5 MB.
fn refused(r: &Reading, out: &mut Vec<Fact>) {
    if !r.has_stem(&["rifiut", "respin", "reject", "refus", "blocca", "block", "scart", "discard"]) || r.clause.negated {
        return;
    }
    for i in 1..r.words.len() {
        let over = matches!(r.text(i - 1), "oltre" | "sopra" | "above" | "over" | "than" | "di" | "beyond");
        let Some(value) = number(r.text(i)).filter(|_| over) else { continue };
        if let Some((Kind::Size, factor)) = measure(r.text(i + 1)) {
            let nouns = ASPECTS.iter().find(|a| a.axis == "dimensione").map_or(&[][..], |a| a.nouns);
            let span = i - 1..i + 2;
            out.retain(|f| f.axis != "numero:dimensione");
            out.push(Fact { policy: Policy::Thing, nouns, only: true, ..Fact::new("numero:dimensione", bounded(Bound::Max, false, value * factor), r.range(&span), r.quote(&span)) });
        }
    }
}

/// «Solo aggiornamenti di patch», «porta Spring dalla 2.7 alla 3».
fn jumps(r: &Reading, out: &mut Vec<Fact>) {
    static TABLE: OnceLock<Phrases<bool>> = OnceLock::new();
    let table = TABLE.get_or_init(|| {
        Phrases::new([
            ("solo/only/soltanto/just .. patch/minor/minori | niente/no/nessuna/senza/without/non/not/never/avoid/evita* .. major/maggiori/maggiore .. | niente/no/senza/without/non/never .. salt*/jump/jumps .. versione/version?", false),
            ("next/latest/new/prossima/ultima/nuova major/maggiore .. | major version/upgrade/upgrades/bump | versione maggiore | cambio di major", true),
        ])
    });
    let nouns = &["versione", "aggiornamento", "dipendenza", "patch", "libreria", "major", "minor", "upgrade"];
    let mut put = |yes: bool, span: Range<usize>| {
        let claim = Claim::One(if yes { "sì" } else { "no" }.into());
        out.push(Fact { policy: Policy::Act, nouns, ..Fact::new("salto di versione", claim, r.range(&span), r.quote(&span)) });
    };
    if let Some((span, yes)) = table.find(r.words, |_, _| true).into_iter().find(|(s, _)| r.free(s)) {
        return put(*yes, span);
    }
    let raises = r.clause.verb.as_ref().is_some_and(|v| !r.clause.negated && matches!(v.lemma.as_str(), "portare" | "aggiornare" | "passare" | "migrare" | "update" | "upgrade" | "bump" | "move" | "migrate" | "bring"));
    let major = |i: usize| r.text(i).trim_start_matches('v').split('.').next().and_then(|m| m.parse::<u32>().ok());
    for i in 0..r.words.len() {
        if raises && matches!(r.text(i), "dalla" | "da" | "dal" | "from") {
            if let (Some(from), "alla" | "a" | "al" | "to", Some(to)) = (major(i + 1), r.text(i + 2), major(i + 3)) {
                put(to > from, i..i + 4);
                return;
            }
        }
    }
}

/// «Rispondi 404», «status 403».
fn statuses(r: &Reading, out: &mut Vec<Fact>) {
    let speaks = r.has_stem(&["restitu", "rispond", "return", "respond", "status", "http", "risposta", "torn", "ritorn"]);
    for i in 0..r.words.len() {
        let word = r.text(i);
        let code = word.len() == 3 && word.starts_with(['2', '3', '4', '5']) && word.chars().all(|c| c.is_ascii_digit());
        if code && speaks && r.free(&(i..i + 1)) && unit(r.text(i + 1)).is_none() {
            let claim = if r.negated(&(i..i + 1)) { Claim::Not(word.into()) } else { Claim::One(word.into()) };
            let nouns = &["errore", "risposta", "status", "codice", "http", "stato", "richiesta", "api"];
            out.push(Fact { policy: Policy::State, nouns, ..Fact::new("stato http", claim, r.range(&(i..i + 1)), r.quote(&(i..i + 1))) });
        }
    }
}

fn exact(value: f64) -> Claim {
    Claim::Span { min: value, max: value, cap: false }
}

fn amounts(r: &Reading, t: &Tables, taken: &dyn Fn(usize) -> bool, out: &mut Vec<Fact>) {
    // «Rifiuta i file se superano i 5 MB»: la soglia sta nella condizione, rovesciata.
    let rejects = r.clause.verb.as_ref().is_some_and(|v| !r.clause.negated && REJECTING.split_whitespace().any(|w| w == v.lemma));
    let numbers: Vec<usize> = (0..r.words.len()).filter(|i| number(r.text(*i)).is_some() && !taken(*i) && (rejects || !r.limited[*i])).collect();
    if numbers.is_empty() {
        return;
    }
    let aspects = t.aspects.find(r.words, |x, y| x == y);
    let denied = r.clause.negated || r.clause.force == Force::Ban;
    for i in numbers {
        let value = number(r.text(i)).unwrap_or_default();
        let measured = measure(r.text(i + 1));
        let (kind, factor) = measured.unwrap_or((Kind::Count, 1.0));
        let last = if measured.is_some() { i + 1 } else { i };
        let held = r.limited[i];
        let (from, to, claim) = match (bound_before(r.words, i), bound_after(r.words, last)) {
            (Some((from, bound, _)), _) if held => (from, last, bounded(if bound == Bound::Max { Bound::Min } else { Bound::Max }, false, value * factor)),
            _ if held && matches!(r.text(i.wrapping_sub(1)), "after" | "dopo" | "oltre" | "over" | "above" | "beyond") => (i - 1, last, bounded(Bound::Max, false, value * factor)),
            _ if held => continue,
            (Some((from, bound, flips)), _) => (from, last, bounded(bound, flips && denied, value * factor)),
            (None, Some((bound, to))) => (i, to, bounded(bound, false, value * factor)),
            _ if denied => continue,
            _ => (i, last, exact(value * factor)),
        };
        let gap = |s: &Range<usize>| if s.start > to { s.start - to } else { from.saturating_sub(s.end - 1) };
        let found = aspects.iter().filter(|(s, a)| ASPECTS[**a].kind == kind && (held || r.free(s)) && gap(s) <= 8).min_by_key(|(s, a)| (gap(s) + usize::from(kind == Kind::Time && ASPECTS[**a].axis != "timeout"), **a));
        if let Some((span, a)) = found {
            let a = &ASPECTS[**a];
            // Il nome dell'aspetto sta nella stessa citazione se è attaccato al numero.
            let near = gap(span) <= 6 && !(from.min(span.start)..to.max(span.end - 1)).any(|i| number(r.text(i)).is_some() && !(from..=to).contains(&i));
            // Sotto quale copertura fallire: è un valore scelto, non un minimo che ne lascia altri.
            let claim = if a.axis == "copertura" { exact(value * factor) } else { claim };
            let whole = if near { from.min(span.start)..to.max(span.end - 1) + 1 } else { from..to + 1 };
            // «Aspetta 500 ms prima di rispondere»: la risposta non arriva prima.
            let replies = |c: &super::super::Condition| c.kind == super::super::ConditionKind::Before && ["rispo", "respon", "repl", "restitu", "return"].iter().any(|s| c.text.to_lowercase().contains(s));
            if a.axis == "attesa" && r.clause.conditions.iter().any(replies) {
                let claim = Claim::Span { min: value * factor, max: f64::INFINITY, cap: false };
                let nouns = ASPECTS.iter().find(|x| x.axis == "tempo di risposta").map_or(a.nouns, |x| x.nouns);
                out.push(Fact { policy: a.policy, nouns, only: true, ..Fact::new("numero:tempo di risposta", claim, r.range(&whole), r.quote(&whole)) });
            }
            let own = |i: &usize| !(from..=to).contains(i) && !span.contains(i);
            let loose = whole.clone().filter(own).map(|i| r.range(&(i..i + 1))).collect();
            out.push(Fact { policy: a.policy, nouns: a.nouns, loose, only: held, ..Fact::new(format!("numero:{}", a.axis), claim, r.range(&whole), r.quote(&whole)) });
            continue;
        }
        let known = r.text(i + 1);
        if measured.is_some() || i == 0 && r.clause.verb.is_none() && r.words.len() > 6 {
            continue;
        }
        // «Mostra 10 prodotti»: quante cose. «Altre 3» si aggiungono, «HTTP 404» è un nome.
        let before = r.text(i.wrapping_sub(1));
        let adds = ["altr", "more", "another", "additional", "ulterior", "extra", "further"].iter().any(|s| before.starts_with(s) || known.starts_with(s));
        let lemma = lexicon::noun_lemma(known, r.prop.lang, Gender::Unknown);
        let noun = known.chars().count() > 2 && known.chars().all(char::is_alphabetic) && (!lexicon::italian_nouns(known).is_empty() || lemma != known);
        if adds || !noun || unit(known).is_some() || number(known).is_some() {
            continue;
        }
        let whole = from..i + 2;
        out.push(Fact { policy: Policy::State, only: held, ..Fact::new(format!("quanti:{}", canon(&lemma)), claim, r.range(&whole), r.quote(&whole)) });
    }
}

fn bounded(bound: Bound, flip: bool, value: f64) -> Claim {
    match (bound, flip) {
        (Bound::Max, false) | (Bound::Min, true) => Claim::Span { min: 0.0, max: value, cap: true },
        _ => Claim::Span { min: value, max: f64::INFINITY, cap: false },
    }
}

const RATE_NOUNS: &[&str] = &["frequenza", "frequency", "giorno", "notte", "settimana", "mese", "ora", "minuto", "day", "night", "week", "month", "hour", "minute", "volta", "schedule"];

fn rates(r: &Reading, t: &Tables, out: &mut Vec<Fact>) -> Vec<Range<usize>> {
    let mut spans: Vec<(Range<usize>, f64)> = t.rates.find(r.words, |_, _| true).into_iter().map(|(s, v)| (s, *v)).collect();
    for i in 0..r.words.len() {
        // «Ogni 15 minuti», «every 6 hours».
        if matches!(r.text(i), "ogni" | "every") {
            if let (Some(n), Some((Kind::Time, factor))) = (number(r.text(i + 1)), measure(r.text(i + 2))) {
                spans.push((i..i + 3, n * factor));
            }
        }
        // «Tre volte al giorno», «twice a day».
        let times = if r.text(i) == "twice" { Some((2.0, i + 1)) } else { number(r.text(i)).filter(|_| matches!(r.text(i + 1), "volte" | "times")).map(|n| (n, i + 2)) };
        if let Some((n, at)) = times {
            let at = if matches!(r.text(at), "al" | "alla" | "a" | "per" | "all" | "ogni" | "every" | "an") { at + 1 } else { at };
            if let Some((Kind::Time, factor)) = measure(r.text(at)) {
                spans.push((i..at + 1, factor / n));
            }
        }
    }
    for (span, value) in &spans {
        // «Once an hour» non è un «once» di tempo.
        if !r.free(span) && r.text(span.start) != "once" || r.negated(span) {
            continue;
        }
        out.push(Fact { policy: Policy::Thing, nouns: RATE_NOUNS, ..Fact::new("frequenza", exact(*value), r.range(span), r.quote(span)) });
    }
    spans.into_iter().map(|(s, _)| s).collect()
}

fn days(r: &Reading, t: &Tables, out: &mut Vec<Fact>) {
    for (span, day) in t.days.find(r.words, |x, y| x == y) {
        // «Dal lunedì al venerdì» è un intervallo.
        if !r.free(&span) || matches!(r.text(span.start.wrapping_sub(1)), "dal" | "al" | "from" | "to" | "through" | "da" | "a") {
            continue;
        }
        let claim = if r.negated(&span) { Claim::Not(day.to_string()) } else { Claim::One(day.to_string()) };
        out.push(Fact { policy: Policy::Thing, nouns: RATE_NOUNS, ..Fact::new("giorno", claim, r.range(&span), r.quote(&span)) });
    }
}

/// «Alle 3 di notte», «at 11pm», «a mezzanotte».
fn hours(r: &Reading, out: &mut Vec<Fact>) -> Vec<Range<usize>> {
    let mut spans = Vec::new();
    for i in 0..r.words.len() {
        let word = r.text(i);
        let found = match word {
            "mezzanotte" | "midnight" => Some((0.0, i + 1)),
            "mezzogiorno" | "noon" => Some((720.0, i + 1)),
            _ if matches!(r.text(i.wrapping_sub(1)), "alle" | "at" | "ore") && word.chars().count() <= 5 => {
                let (digits, suffix) = word.split_at(word.find(|c: char| !c.is_ascii_digit()).unwrap_or(word.len()));
                let hour: Option<f64> = digits.parse().ok().filter(|h| *h <= 24.0);
                let suffix = if suffix.is_empty() { r.text(i + 1) } else { suffix };
                let late = suffix == "pm" || matches!((r.text(i + 1), r.text(i + 2)), ("di" | "del", "sera" | "pomeriggio"));
                let minutes: f64 = r.text(i + 1).parse().ok().filter(|m: &f64| *m < 60.0 && r.text(i + 1).len() == 2).unwrap_or(0.0);
                let clock = matches!(suffix, "am" | "pm" | "di" | "del" | "in" | "utc" | "of" | "" | "e" | "and" | "ogni" | "every") || r.text(i + 1).len() == 2;
                hour.filter(|_| clock && suffix != "%").map(|h| ((if late && h < 12.0 { h + 12.0 } else { h }) * 60.0 + minutes, i + 1))
            }
            _ => None,
        };
        let Some((value, end)) = found else { continue };
        let span = i..end;
        if r.free(&span) && !r.negated(&span) {
            out.push(Fact { policy: Policy::Thing, nouns: RATE_NOUNS, ..Fact::new("orario", exact(value), r.range(&span), r.quote(&(i.saturating_sub(1)..end))) });
        }
        spans.push(span);
    }
    spans
}

// ---- Versioni ----

/// Versione come numero: `3.10` viene dopo `3.9`.
fn version(word: &str) -> Option<(f64, f64)> {
    let word = word.strip_prefix('v').unwrap_or(word);
    let mut parts = word.split('.');
    let major: f64 = parts.next().filter(|p| !p.is_empty() && p.len() <= 4 && p.chars().all(|c| c.is_ascii_digit()))?.parse().ok()?;
    match parts.next() {
        Some(minor) if minor.chars().all(|c| c.is_ascii_digit()) && !minor.is_empty() => {
            let at = major * 1000.0 + minor.parse::<f64>().ok()?;
            Some((at, at + 0.999))
        }
        Some("x" | "y") | None => Some((major * 1000.0, major * 1000.0 + 999.0)),
        Some(_) => None,
    }
}

fn versioned(word: &str) -> Option<&str> {
    let name = word.trim_end_matches(".js").trim_end_matches("js").trim_end_matches('.');
    let name = match name {
        "jdk" => "java",
        "golang" => "go",
        "postgresql" => "postgres",
        "k8s" => "kubernetes",
        "ipados" => "ios",
        "minsdk" | "targetsdk" => "android",
        "dotnet" => "net",
        "cpp" => "c++",
        other => other,
    };
    VERSIONED.split_whitespace().any(|v| v == name).then_some(name)
}

const VERSION_NOUNS: &[&str] = &["versione", "version", "progetto", "runtime", "target", "codice", "browser", "supporto", "linguaggio"];

/// Una tecnologia con la sua versione: nome dell'asse, valori, parole.
fn mentions(r: &Reading) -> Vec<(String, (f64, f64), Range<usize>)> {
    let mut out = Vec::new();
    for i in 0..r.words.len() {
        let word = r.text(i);
        // «ES2020», «es6».
        if let Some(year) = word.strip_prefix("es").and_then(|y| y.parse::<f64>().ok()) {
            let year = if year < 100.0 { year + 2009.0 } else { year };
            out.push(("ecmascript".into(), (year * 1000.0, year * 1000.0 + 999.0), i..i + 1));
            continue;
        }
        // «node:22-alpine», «python3.9».
        let glued = word.split_once(':').or_else(|| word.find(|c: char| c.is_ascii_digit()).filter(|at| *at > 1).map(|at| word.split_at(at)));
        if let Some((name, tail)) = glued {
            let number = tail.split('-').next().unwrap_or(tail);
            if let (Some(name), Some(v)) = (versioned(name), version(number)) {
                out.push((name.to_string(), v, i..i + 1));
                continue;
            }
        }
        let Some(name) = versioned(word) else { continue };
        let mut at = i + 1;
        while matches!(r.text(at), "versione" | "version" | "alla" | "to" | "a" | ">=" | "≥" | "almeno" | "level" | "js" | "minimum" | "dalla" | "from" | "the" | "di" | "v")
            && at - i <= 3
        {
            at += 1;
        }
        let Some(v) = version(r.text(at)) else { continue };
        // «React 3 volte», «go 2 steps»: il numero conta altro.
        if measure(r.text(at + 1)).is_some() || matches!(r.text(at + 1), "volte" | "times" | "volta") || name == "go" && !r.text(at).contains('.') {
            continue;
        }
        if name == "api" && !r.text(at).starts_with('v') && r.text(at - 1) != "level" {
            continue;
        }
        out.push((name.to_string(), v, i..at + 1));
    }
    // «La v2 dell'API», «v1 endpoints».
    if !out.iter().any(|(n, ..)| n == "api") && (r.has(&["api", "endpoint", "endpoints", "apis"])) {
        for i in 0..r.words.len() {
            let word = r.text(i);
            if word.starts_with('v') && word.len() <= 3 {
                if let Some(v) = version(word) {
                    out.push(("api".into(), v, i..i + 1));
                }
            }
        }
    }
    out
}

fn versions(r: &Reading, t: &Tables, out: &mut Vec<Fact>) -> Vec<Range<usize>> {
    let found = mentions(r);
    let mut spans = Vec::new();
    let supports = r.has_stem(&["support", "compatib", "funzion", "test", "verific", "work"]);
    for (n, (name, (low, high), span)) in found.iter().enumerate() {
        spans.push(span.clone());
        if !r.free(span) || r.negated(span) {
            continue;
        }
        let before = r.text(span.start.wrapping_sub(1));
        let earlier = r.text(span.start.wrapping_sub(2));
        let inside = |list: &[&str]| span.clone().any(|i| list.contains(&r.text(i)));
        let moving = found[n + 1..].iter().any(|(other, ..)| other == name)
            || (span.end..(span.end + 4).min(r.words.len())).any(|i| matches!(r.text(i), "a" | "alla" | "al" | "to") && version(r.text(i + 1)).is_some());
        let origin = matches!(before, "da" | "dal" | "dalla" | "from" | "since");
        if origin && moving {
            // «Da Node 18 a 22»: vale il punto d'arrivo.
            if let Some(i) = (span.end..(span.end + 4).min(r.words.len())).find(|i| matches!(r.text(*i), "a" | "alla" | "al" | "to")) {
                if let Some((low, high)) = version(r.text(i + 1)) {
                    push(out, r, name, Claim::Span { min: low, max: high, cap: false }, &(i + 1..i + 2));
                }
            }
            continue;
        }
        // Scartata: «invece di Java 8», «replace Python 2 with …».
        if matches!((earlier, before), ("invece" | "posto", "di" | "del") | ("instead", "of") | ("rather", "than")) || r.waived() {
            continue;
        }
        let after = (r.text(span.end), r.text(span.end + 1));
        let least = matches!(before, "almeno" | ">=" | "≥" | "minimo" | "minimum") || before == "least" || origin || inside(&[">=", "≥", "almeno", "minimum", "from", "dalla"])
            || after.0 == "+"
            || matches!(after, ("o" | "e", s) if s.starts_with("super") || s.starts_with("success") || s == "oltre")
            || matches!(after, ("or" | "and", "later" | "newer" | "higher" | "above" | "up" | "greater"))
            || matches!(after, ("in", "poi"))
            || r.has(&["richiede", "requires", "require", "introdotto", "introdotta", "introdotti", "introduced", "minimum", "minimo", "minima", "minsdk", "disponibile"]);
        let claim = if least { Claim::Span { min: *low, max: f64::INFINITY, cap: false } } else { Claim::Span { min: *low, max: *high, cap: false } };
        if supports && !r.clause.exclusive {
            // Deve andare anche lì: contrasta solo con chi chiede di più.
            let top = if matches!(name.as_str(), "http" | "tls") { *high } else { *high };
            minimum(out, r, name, Claim::Span { min: 0.0, max: top, cap: false }, span);
            continue;
        }
        if least {
            minimum(out, r, name, claim.clone(), span);
        }
        push(out, r, name, claim, span);
    }
    for (span, (name, value)) in t.features.find(r.words, |_, _| true) {
        if r.free(&span) && !r.negated(&span) && !r.waived() {
            let claim = Claim::Span { min: *value, max: f64::INFINITY, cap: false };
            minimum(out, r, name, claim.clone(), &span);
            push(out, r, name, claim, &span);
        }
    }
    spans
}

fn push(out: &mut Vec<Fact>, r: &Reading, name: &str, claim: Claim, span: &Range<usize>) {
    out.push(Fact { policy: Policy::Single, nouns: VERSION_NOUNS, ..Fact::new(format!("versione:{name}"), claim, r.range(span), r.quote(span)) });
}

fn minimum(out: &mut Vec<Fact>, r: &Reading, name: &str, claim: Claim, span: &Range<usize>) {
    out.push(Fact { policy: Policy::Single, nouns: VERSION_NOUNS, ..Fact::new(format!("versione minima:{name}"), claim, r.range(span), r.quote(span)) });
}
