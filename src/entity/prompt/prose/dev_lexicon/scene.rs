//! Di che cosa parla una proposizione, per sapere se due valori diversi riguardano la stessa cosa.
//!
//! Non serve un oggetto letto alla perfezione: bastano i nomi, divisi fra quello di cui si parla
//! (`il timeout della cache`) e quello che lo colloca (`per il frontend`, `nel form`).

use std::ops::Range;
use std::sync::OnceLock;

use super::super::cards::{canon, path_key, Word, STOPWORDS};
use super::super::props::Prop;
use super::super::{lexicon, Force, Gender};
use super::pattern::Phrases;
use crate::entity::i18n::Lang;

/// Che parte ha un nome nella proposizione.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// Quello di cui si parla.
    Core,
    /// Dove: «nel form», «sul server».
    Place,
    /// Per chi o per che cosa.
    Purpose,
    /// Con che cosa, da dove: non dice di che cosa si parla.
    Means,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Thing {
    pub key: String,
    /// In [`super::super::Sentence::text`]; vuoto se viene da un pronome.
    pub range: Range<usize>,
    pub role: Role,
    /// Nomi con lo stesso numero stanno insieme: «timeout di connessione».
    pub group: usize,
    /// Quello che non ci deve essere: «senza cookie», «niente emoji».
    pub denied: bool,
    /// Con che cosa si fa, o dove si mette una cosa nuova: «con uno script», «in una sottoquery».
    pub tool: bool,
}

/// Nomi di una proposizione.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Scene {
    pub things: Vec<Thing>,
    /// Nome dell'azione («cancellare» → `cancellazione`): conta se non c'è altro.
    pub event: Option<&'static str>,
    /// Vale ovunque: «in tutto il progetto», «sempre», «every».
    pub wide: bool,
    /// Senza eccezioni: «mai», «sempre», «nessuna».
    pub absolute: bool,
    /// Quando succede, se è un momento che si ripete: `notte`, `pr`, `push`.
    pub moments: Vec<&'static str>,
    /// «Gli altri», «il resto»: tutto tranne quello di cui si è parlato.
    pub others: bool,
    /// Parla della cosa intera di cui parla il testo: «deve funzionare offline».
    pub topic: bool,
    /// In inglese il nome principale è l'ultimo: «password authentication».
    english: bool,
}

impl Scene {
    /// La prima cosa di cui si parla, con le parole che la precisano: quello che si cambia.
    pub fn changed(&self) -> Option<Vec<&Thing>> {
        let first = self.things.iter().find(|t| t.role == Role::Core && !t.denied && !t.range.is_empty())?;
        Some(self.things.iter().filter(|t| t.group == first.group && t.role == first.role).collect())
    }
}

/// Come stanno fra loro le cose di cui parlano due proposizioni.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Relation {
    Same,
    /// La prima, la seconda o nessuna delle due dice di che cosa parla.
    Open(bool, bool),
    /// Hanno in comune solo un nome generico, o una nomina quello di cui parla l'altra.
    Near,
    /// Una dice solo dove («nella dashboard»), l'altra che cosa.
    Where,
    Apart,
    /// Cose che si escludono: lettura e scrittura, desktop e mobile.
    Opposite,
}

/// Preposizioni che collocano; `di` continua il nome prima.
const ASIDE: &[&str] = &[
    "a", "ad", "al", "allo", "alla", "all", "ai", "agli", "alle", "da", "dal", "dallo", "dalla", "dall", "dai", "dagli", "dalle", "in", "nel",
    "nello", "nella", "nell", "nei", "negli", "nelle", "con", "col", "su", "sul", "sullo", "sulla", "sull", "sui", "sugli", "sulle", "per",
    "tra", "fra", "sotto", "sopra", "dentro", "presso", "verso", "entro", "oltre", "tramite", "mediante", "attraverso", "durante",
    "to", "against", "on", "at", "by", "for", "from", "with", "into", "within", "inside", "under", "over", "through", "via", "during", "across",
    "using", "usando", "when", "while",
];
/// Preposizioni di mezzo o provenienza.
const MEANS: &[&str] = &[
    "con", "col", "with", "by", "tramite", "mediante", "attraverso", "through", "via", "using", "usando", "da", "dal", "dallo", "dalla", "dall",
    "dai", "dagli", "dalle", "from", "when", "while",
];
const ARTICLES: &[&str] = &["il", "lo", "la", "l", "i", "gli", "le", "un", "uno", "una", "the", "a", "an", "ogni", "every", "each", "all", "any", "tutti", "tutte"];
const OF: &[&str] = &["di", "d", "del", "dello", "della", "dell", "dei", "degli", "delle", "of", "s"];

/// Parole che non sono mai una cosa di cui si parla.
const EMPTY: &[&str] = &[
    "default", "predefinito", "predefinita", "impostazione", "maniera", "volta", "volte", "sempre", "solo", "soltanto", "sola", "ancora", "ora",
    "adesso", "poi", "prima", "dopo", "infine", "subito", "invece", "inoltre", "almeno", "massimo", "minimo", "circa", "sotto", "oltre", "tutto",
    "tutta", "tutti", "tutte", "nessun", "nessuna", "nessuno", "niente", "nulla", "qualsiasi", "qualunque", "stesso", "stessa", "nuovo", "nuova",
    "nuovi", "nuove", "attuale", "esistente", "esistenti", "presente", "corrente", "vero", "giusto", "corretto", "semplice", "possibile",
    "necessario", "utile", "eventuale", "singolo", "singola", "proprio", "vario", "diverso", "seguente", "dove", "come", "quando", "quale",
    "cosa", "perché", "mio", "mia", "tuo", "tua", "suo", "sua", "loro", "nostro", "nostra", "io", "tu", "noi", "me", "te", "sé", "qui", "più",
    "meno", "molto", "poco", "bene", "male", "due", "tre", "direttamente", "completamente", "interamente", "esattamente", "cui", "ne", "ci", "vi",
    "mi", "ti", "si", "c", "v", "s", "t", "ll", "re", "ve", "d", "m", "new", "existing", "current", "same", "other", "others", "own", "every", "each",
    "both", "either", "one", "ones", "two", "three", "here", "there", "now", "then", "again", "still", "already", "later", "earlier", "newer",
    "older", "least", "most", "more", "less", "than", "maximum", "minimum", "up", "down", "off", "out", "directly", "completely", "entirely",
    "fully", "exactly", "everything", "anything", "nothing", "something", "everywhere", "instead", "rather", "well", "please", "i", "we", "they",
    "he", "she", "them", "its", "their", "our", "my", "his", "her", "which", "who", "whose", "what", "where", "why", "how", "if", "because",
    "so", "that", "these", "those", "such", "as", "like", "way", "time", "times", "need", "needs", "want", "ok", "okay", "sì", "yes",
    "ovunque", "dappertutto", "chiunque", "ognuno", "ciascuno", "ciascuna", "anche", "pure", "neanche", "nemmeno", "però", "ma", "oppure",
    "quindi", "cioè", "ecco", "appena", "finché", "mentre", "se", "whenever", "until", "unless", "before", "after", "once", "fine", "end",
    "alone", "stare", "mano", "hand", "untouched", "unchanged", "invariato", "quello", "quella", "quelli", "quelle", "questo", "questa", "questi", "queste", "di", "del", "della", "dell", "dei", "degli", "delle", "dello", "of", "will", "would", "could", "has", "have", "had", "been", "being", "was",
    "were", "did", "done", "non", "senza", "without", "cannot", "eventualmente", "actually", "really", "simply", "automatically", "manually",
    "automaticamente", "manualmente", "già", "poter", "able", "adding", "entirely", "small", "single", "big", "large", "simple", "quick", "full", "corrispondente", "relativo", "relativa", "right", "away", "good", "best", "better", "meglio",
];

/// Contenitori: da soli non dicono quale.
pub fn is_container(key: &str) -> bool {
    matches!(
        key,
        "codice" | "file" | "modulo" | "funzione" | "progetto" | "metodo" | "classe" | "componente" | "cartella" | "script" | "app"
            | "applicazione" | "application" | "software" | "sistema" | "system" | "dato" | "dati" | "data" | "testo" | "text" | "nome" | "valore"
            | "tipo" | "variabile" | "pagina" | "documento" | "document" | "riga" | "line" | "row" | "record" | "modifica" | "change" | "sezione"
            | "section" | "campo" | "parametro" | "output" | "input" | "problema" | "tabella" | "elemento" | "item" | "element" | "oggetto" | "object"
            | "lavoro" | "work" | "task" | "attività" | "prodotto" | "servizio" | "service" | "parte" | "part" | "caso" | "case" | "contenuto"
            | "content" | "risultato" | "result" | "libreria" | "dipendenza" | "strumento" | "tool" | "colonna" | "schermata" | "screen" | "form"
            | "ambiente" | "environment" | "macchina" | "machine" | "utente" | "team" | "proprietà" | "property" | "lista" | "list" | "elenco"
            | "blocco" | "block" | "punto" | "limite" | "limit" | "azione" | "action" | "operazione" | "operation" | "messaggio" | "implementazione"
            | "implementation" | "logica" | "logic" | "gestione" | "management" | "stato" | "scelta" | "option" | "opzione" | "modo" | "mode"
            | "server" | "macchinario" | "chiamata" | "call" | "richiesta" | "versione" | "version"
    )
}

/// Gruppi di parole che si escludono: chi parla di una non parla dell'altra.
pub const OPPOSITES: &[&[&str]] = &[
    &["pubblico", "privato", "interno"],
    &["interno", "esterno"],
    &["richiesta", "risposta"],
    &["lettura", "scrittura", "read", "write"],
    &["read", "connect", "write", "idle"],
    &["lettura", "connessione", "scrittura"],
    &["nuovo", "vecchio", "esistente", "legacy", "old"],
    &["unitario", "integrazione", "e2e", "end-to-end"],
    &["frontend", "backend"],
    &["client", "server"],
    &["utente", "admin", "amministratore", "ospite"],
    &["anonimo", "autenticato", "loggato", "anonymous", "authenticated"],
    &["npm", "pnpm", "yarn", "pip", "cargo", "nuget", "maven", "gem"],
    &["italiano", "inglese", "english", "italian"],
    &["primo", "secondo", "terzo", "ultimo", "first", "second", "third", "last"],
    &["get", "post", "put", "patch", "delete"],
    &["sviluppo", "produzione", "staging", "collaudo", "production", "development"],
    &["input", "output"],
    &["mobile", "desktop", "tablet"],
    &["ios", "android", "web"],
    &["windows", "linux", "macos"],
    &["header", "footer", "sidebar"],
    &["intestazione", "piè"],
    &["principale", "secondario", "primary", "secondary"],
    &["primary", "replica"],
    &["sinistra", "destra", "left", "right"],
    &["sopra", "top", "bottom"],
    &["mattina", "sera", "notte"],
    &["minimo", "massimo", "min", "max"],
    &["chiaro", "scuro", "light", "dark"],
    &["login", "logout", "registrazione"],
    &["import", "export"],
    &["importazione", "esportazione"],
    &["successo", "errore"],
    &["attivo", "annullato", "archiviato"],
    &["cliente", "fornitore"],
    &["giornaliero", "settimanale", "mensile", "daily", "weekly", "monthly"],
];

const MOMENTS: &[(&str, &str)] = &[
    ("di/ogni/la/alla/durante notte | every/each/at/during/overnight night | nightly | notturn* | overnight", "notte"),
    ("su/sulle/sulla/on/nelle/nella/ogni/every/each/for/per/in draft/ogni/every/each/le/all/the/tutte/open? pr/prs/pull | a ogni pr", "pr"),
    ("ogni/every/each/al/sul/on push | on every/each push | sui push", "push"),
    ("ogni/every/each/al/per/before/prima commit | pre-commit | on every/each commit", "commit"),
    ("alla fine | at the end | in fondo | infine | finally | when done | quando hai finito", "fine"),
    ("ogni/every/each/after/dopo ogni/every/each/la/any/the? modifica/change/edit/step/passo", "modifica"),
    ("nel/nei/weekend/on weekends/weekend/fine | weekly | ogni settimana | every week | settimanal*", "settimana"),
    ("prima di/del/della/before/on/alla/ogni/at/for/per a/the/ogni/every/each/una? release/rilascio/releases/deploy", "release"),
    ("lunedì | monday", "lunedì"),
    ("martedì | tuesday", "martedì"),
    ("mercoledì | wednesday", "mercoledì"),
    ("giovedì | thursday", "giovedì"),
    ("venerdì | friday", "venerdì"),
    ("sabato | saturday", "sabato"),
    ("domenica | sunday", "domenica"),
    ("altri giorni | other days | giorni feriali | weekdays", "altri giorni"),
    ("ogni mese | monthly | mensil* | every month", "mese"),
    ("ogni giorno | daily | every day | giornalier*", "giorno"),
    ("ogni ora | hourly | every hour", "ora"),
    ("all avvio | on/at startup/boot | al boot | al primo avvio", "avvio"),
];

fn moments(tokens: &[Word]) -> Vec<&'static str> {
    static TABLE: OnceLock<Phrases<&'static str>> = OnceLock::new();
    let table = TABLE.get_or_init(|| Phrases::new(MOMENTS.iter().copied()));
    let mut out: Vec<&'static str> = table.find(tokens, |_, _| true).into_iter().map(|(_, m)| *m).collect();
    out.sort();
    out.dedup();
    out
}

/// Nome dell'azione di un verbo, per le frasi che dicono la stessa cosa col verbo e col nome.
pub fn event(verb: &str) -> Option<&'static str> {
    Some(match verb {
        "cancellare" | "eliminare" | "rimuovere" | "delete" | "remove" | "drop" => "cancellazione",
        "rispondere" | "respond" | "reply" | "answer" => "risposta",
        "loggare" | "log" => "log",
        "deployare" | "deploy" | "rilasciare" | "release" | "pubblicare" | "publish" => "deploy",
        "committare" | "commit" => "commit",
        "esportare" | "export" => "esportazione",
        "importare" | "import" => "importazione",
        "autenticare" | "authenticate" | "accedere" => "login",
        "registrare" | "register" => "registrazione",
        "pagare" | "pay" => "pagamento",
        "cercare" | "search" => "ricerca",
        "migrare" | "migrate" => "migrazione",
        "documentare" | "document" => "documentazione",
        "testare" | "test" => "test",
        "commentare" | "comment" => "commento",
        "spiegare" | "explain" => "spiegazione",
        "riassumere" | "summarize" | "summarise" => "riepilogo",
        "ricaricare" | "reload" | "refresh" => "aggiornamento",
        "notificare" | "notify" => "notifica",
        "salvare" | "save" | "store" => "salvataggio",
        _ => return None,
    })
}

/// Negano la cosa che segue, non il verbo.
pub const DENYING: &[&str] = &["senza", "without", "niente", "nessun", "nessuna", "nessuno", "no", "zero"];
/// Uniscono due cose dello stesso elenco.
const JOINING: &[&str] = &["e", "ed", "o", "od", "né", "and", "or", "nor", "oppure", "plus", "più"];

/// Nome di una parola in forma stabile, o niente se non è un nome.
pub fn thing_key(word: &Word, lang: Lang, after_verb_mark: bool, bare: bool) -> Option<String> {
    let text = word.text.as_str();
    if !text.starts_with(|c: char| c.is_alphabetic() || c == '_' || c == '/' || c == '.') || EMPTY.contains(&text) || STOPWORDS.contains(&text) {
        return None;
    }
    if text.contains(['/', '.', '_', ':']) {
        return Some(path_key(text));
    }
    let units = ["giorn", "settiman", "minut", "second", "second", "month", "week", "millis"];
    if super::super::cards::unit(text).is_some_and(|(axis, ..)| axis == "tempo" || axis == "dimensione") || units.iter().any(|u| text.starts_with(u)) {
        return None;
    }
    // Avverbi: «fisicamente», «asynchronously».
    if text.ends_with("mente") || (text.ends_with("ly") && text.len() > 5 && !matches!(text, "assembly" | "reply" | "family" | "supply")) {
        return None;
    }
    if canon(text) != text {
        return Some(canon(text).to_string());
    }
    let mut noun = !lexicon::italian_nouns(text).is_empty();
    // «L'utente scarica un file»: senza articolo è il verbo. «Data crescente»: è l'aggettivo.
    let speaks = || lexicon::italian_verbs(text).iter().any(|v| v.forms.has(lexicon::Forms::THIRD) || v.forms.has(lexicon::Forms::SUBJUNCTIVE));
    if bare && noun && lang == Lang::It && (speaks() || lexicon::italian_adjective(text).is_some()) {
        noun = false;
    }
    if !noun && lang == Lang::It && lexicon::italian_adjective(text).is_some() && !lexicon::is_tech_name(text) {
        // Alcuni aggettivi dicono di quale cosa si parla: pubblico, mobile, principale.
        let lemma = lexicon::italian_adjective(text).unwrap_or_default();
        let key = canon(&lemma);
        return OPPOSITES.iter().any(|g| g.contains(&key)).then(|| key.to_string());
    }
    if !noun && !lexicon::is_tech_name(text) {
        // Aggettivi e verbi italiani; un verbo inglese dopo `to` o un modale.
        if !lexicon::italian_verbs(text).is_empty() || lexicon::split_enclitic(text).is_some() {
            return None;
        }
        if after_verb_mark && lexicon::english_verb(text).is_some_and(|v| v.lemma == text) {
            return None;
        }
    }
    let lemma = lexicon::noun_lemma(text, lang, Gender::Unknown);
    let key = [lemma.as_str(), text].into_iter().map(|w| (w, canon(w))).find(|(w, key)| w != key).map_or(lemma.as_str(), |(_, key)| key);
    (!EMPTY.contains(&key)).then(|| key.to_string())
}

/// Nomi della proposizione, compresi quelli portati dai pronomi.
pub fn scene(prop: &Prop, tokens: &[Word], limited: &dyn Fn(&Word) -> bool) -> Scene {
    let clause = &prop.clause;
    let base = clause.range.start;
    let mut things: Vec<Thing> = Vec::new();
    for term in &prop.inherited {
        for word in super::super::cards::words(&term.text) {
            if let Some(key) = thing_key(&word, prop.lang, false, false) {
                things.push(Thing { key, range: 0..0, role: Role::Core, group: 0, denied: false, tool: false });
            }
        }
    }
    let verb = clause.verb.as_ref().map(|v| v.range.clone());
    let on_verb = |w: &Word| verb.as_ref().is_some_and(|v| v.start < base + w.range.end && base + w.range.start < v.end);
    let mut role = Role::Core;
    let (mut group, mut denied, mut tool) = (1, false, false);
    let english = prop.lang == Lang::En;
    for (i, word) in tokens.iter().enumerate() {
        let text = word.text.as_str();
        // «Una replica sola perché il servizio non regge»: il motivo non è una cosa in più.
        if i > 0 && matches!(text, "because" | "perché" | "poiché" | "siccome" | "giacché") {
            break;
        }
        let previous = i.checked_sub(1).map(|p| tokens[p].text.as_str());
        if DENYING.contains(&text) {
            (group, denied, tool, role) = (group + 1, true, false, Role::Core);
            continue;
        }
        if JOINING.contains(&text) {
            group += 1;
            continue;
        }
        if ASIDE.contains(&text) && !(english && matches!(text, "a" | "all")) {
            (group, denied) = (group + 1, false);
            tool = matches!(text, "con" | "col" | "with" | "tramite" | "mediante" | "attraverso" | "through" | "via" | "using" | "usando")
                || matches!(text, "in" | "into") && tokens.get(i + 1).is_some_and(|n| matches!(n.text.as_str(), "un" | "uno" | "una" | "a" | "an"));
            role = match text {
                "per" | "for" => Role::Purpose,
                _ if MEANS.contains(&text) => Role::Means,
                _ => Role::Place,
            };
            continue;
        }
        if OF.contains(&text) {
            continue;
        }
        if ARTICLES.contains(&text) {
            if !previous.is_some_and(|p| ASIDE.contains(&p) || ARTICLES.contains(&p)) {
                role = Role::Core;
                tool = false;
                group += 1;
            }
            continue;
        }
        if on_verb(word) {
            (group, denied, tool, role) = (group + 1, false, false, Role::Core);
            continue;
        }
        if limited(word) {
            continue;
        }
        let marked = previous.is_none_or(|p| matches!(p, "to" | "not" | "must" | "should" | "can" | "will" | "never" | "don" | "t" | "always" | "may" | "and"));
        let after_verb = i > 0 && on_verb(&tokens[i - 1]);
        let same = |p: &str| matches!(p, "stesso" | "stessa" | "stessi" | "stesse" | "nuovo" | "nuova" | "nuovi" | "nuove" | "ogni" | "qualsiasi" | "qualunque" | "primo" | "prima" | "ultimo" | "ultima" | "singolo" | "singola" | "solo" | "sola" | "più");
        let bare = !after_verb && previous.is_some_and(|p| !same(p) && !ASIDE.contains(&p) && !ARTICLES.contains(&p) && !OF.contains(&p));
        // «`reports`», «/orders»: un nome scritto come codice non è un verbo.
        let code = clause.text.get(..word.range.start).is_some_and(|t| t.ends_with(['`', '/']));
        // Un nome proprio è una cosa anche se la parola vuol dire altro: «il bottone Salva».
        let written = clause.text.get(word.range.clone()).unwrap_or_default();
        let proper = i > 0 && written.starts_with(char::is_uppercase) && !EMPTY.contains(&text) && !STOPWORDS.contains(&text);
        // «La porta 22», «il passo 3»: il numero dice quale.
        let numbered = previous.is_some_and(|p| matches!(p, "porta" | "port" | "passo" | "step" | "fase" | "phase" | "issue" | "ticket" | "livello" | "level" | "capitolo" | "chapter"))
            && text.chars().all(|c| c.is_ascii_digit());
        let key = thing_key(word, prop.lang, marked && !code, bare).or_else(|| (proper || numbered).then(|| canon(text).to_string()));
        if let Some(key) = key {
            things.push(Thing { key, range: base + word.range.start..base + word.range.end, role, group, denied, tool });
        }
    }
    let wide = clause.force == Force::Must && tokens.iter().any(|w| matches!(w.text.as_str(), "sempre" | "always"))
        || tokens.iter().any(|w| {
            matches!(
                w.text.as_str(),
                "tutto" | "tutta" | "tutti" | "tutte" | "ovunque" | "dappertutto" | "everywhere" | "everything" | "all" | "every" | "any" | "ogni"
                    | "qualsiasi" | "qualunque" | "entire" | "whole" | "intero" | "intera" | "mai" | "never"
            )
        });
    let absolute = tokens.iter().any(|w| matches!(w.text.as_str(), "nessun" | "nessuna" | "nessuno" | "mai" | "sempre" | "any" | "never" | "always" | "zero"));
    const OTHERS: &[&str] = &["altri", "altre", "altro", "altra", "other", "others", "resto", "rest", "remaining", "rimanenti", "restanti", "rimanente", "restante"];
    let only_that = |i: usize| i > 0 && matches!(tokens[i - 1].text.as_str(), "nessun" | "nessuna" | "no" | "alcun" | "alcuna" | "any" | "un" | "un'" | "uno" | "una");
    let others = tokens.iter().enumerate().any(|(i, w)| OTHERS.contains(&w.text.as_str()) && !only_that(i) && !(i > 0 && matches!(tokens[i - 1].text.as_str(), "dagli" | "dalle" | "dall" | "dal" | "from" | "tra" | "fra" | "between")) && (w.text != "rest" || i > 0 && tokens[i - 1].text == "the"));
    Scene { things, event: clause.verb.as_ref().and_then(|v| event(&v.lemma)), wide, absolute, moments: moments(tokens), others, topic: false, english }
}

/// Cose che stanno dentro altre: «ogni pod» vale anche per i suoi container.
const INSIDE: &[(&str, &[&str])] = &[
    ("pod", &["contenitore", "sidecar", "init"]),
    ("api", &["endpoint", "route", "rotta", "callback", "firma", "prop", "props"]),
    ("pdf", &["piede", "intestazione", "logo"]),
    ("schema", &["colonna", "tabella", "campo", "indice"]),
    ("interfaccia", &["bottone", "colore", "layout", "icona", "schermata", "menu"]),
    ("tabella", &["colonna", "indice", "riga"]),
    ("notifica", &["email", "sms", "push", "avviso"]),
    ("documento", &["sezione", "capitolo", "paragrafo", "titolo", "introduzione"]),
    ("documentazione", &["readme", "guida", "sezione", "capitolo"]),
    ("sito", &["pagina", "home", "blog", "intestazione", "piede"]),
    ("pagina", &["bottone", "titolo", "modale", "intestazione", "piede", "tabella", "lista"]),
    ("database", &["tabella", "colonna", "indice"]),
    ("servizio", &["worker", "gateway", "api"]),
    ("dipendenza", &["libreria", "pacchetto"]),
    ("file", &["script", "readme", "config"]),
    ("test", &["unitario", "integrazione", "e2e"]),
    ("password", &["pin"]),
    ("personale", &["email", "telefono", "indirizzo", "cognome"]),
];

impl Scene {
    /// Le cose di cui parla vengono solo da un pronome.
    pub fn borrowed(&self) -> bool {
        let mut core = self.things.iter().filter(|t| t.role == Role::Core).peekable();
        core.peek().is_some() && core.all(|t| t.range.is_empty())
    }
}

/// Hanno una cosa in comune fra quelle di cui parlano.
pub fn shares(a: &Scene, b: &Scene) -> bool {
    // «Togli le voci dalla pagina» parla anche della pagina; «con il logger» non parla dei log.
    let named = |s: &'_ Scene| -> Vec<(bool, String)> { s.things.iter().filter(|t| matches!(t.role, Role::Core | Role::Place) && !t.denied).map(|t| (t.role == Role::Core, t.key.clone())).collect() };
    let y = named(b);
    named(a).iter().any(|(ca, k)| y.iter().any(|(cb, l)| (*ca || *cb) && akin(k, l)))
}

/// Una delle due nomina un pezzo di quello di cui parla l'altra.
pub fn contains(a: &Scene, b: &Scene) -> bool {
    let core = |s: &Scene| -> Vec<String> { s.things.iter().filter(|t| t.role == Role::Core).map(|t| t.key.clone()).collect() };
    let (x, y) = (core(a), core(b));
    let (x, y): (Vec<&str>, Vec<&str>) = (x.iter().map(String::as_str).collect(), y.iter().map(String::as_str).collect());
    holds(&x, &y) || holds(&y, &x)
}

fn holds(a: &[&str], b: &[&str]) -> bool {
    INSIDE.iter().any(|(whole, parts)| a.contains(whole) && !b.contains(whole) && parts.iter().any(|p| b.contains(p)))
}

/// Confronta due scene, senza le parole dei fatti (`skip`) e quelle che nominano l'asse (`nouns`).
pub fn relate(a: &Scene, skip_a: &[Range<usize>], b: &Scene, skip_b: &[Range<usize>], nouns: &[&str]) -> Relation {
    let (wide_a, wide_b) = (a.wide, b.wide);
    let topic = a.topic != b.topic;
    let (a, b) = (Split::new(a, skip_a, nouns), Split::new(b, skip_b, nouns));
    let meets = |x: &[&str], y: &[&str]| x.iter().any(|k| y.iter().any(|l| akin(k, l)));
    if excluded(&a.all(), &b.all()) {
        return Relation::Opposite;
    }
    if a.core.is_empty() || b.core.is_empty() {
        let named = |x: &Split| !x.core.is_empty() || !x.place.is_empty();
        // «In produzione usa Postgres», «in produzione usa MySQL».
        if a.core.is_empty() && b.core.is_empty() && meets(&a.place, &b.place) {
            return Relation::Same;
        }
        if meets(&a.loose, &b.loose) && !(named(&a) && named(&b)) {
            return if named(&a) || named(&b) { Relation::Near } else { Relation::Same };
        }
        // «La cache per il login», «la cache per le immagini».
        if !a.purpose.is_empty() && !b.purpose.is_empty() && !meets(&a.purpose, &b.known()) && !meets(&b.purpose, &a.known()) {
            return Relation::Apart;
        }
        // «La cache per le pagine», «mai in cache il carrello».
        let cased = |x: &Split, y: &Split| x.core.is_empty() && !x.purpose.is_empty() && !y.core.is_empty() && !meets(&x.purpose, &y.known());
        if cased(&a, &b) || cased(&b, &a) {
            return Relation::Apart;
        }
        if !(named(&a) && named(&b)) {
            return Relation::Open(!named(&a), !named(&b));
        }
    }
    let apart = |x: &[&str], y: &[&str]| !x.is_empty() && !y.is_empty() && !meets(x, &b.known()) && !meets(y, &a.known());
    if a.same_core(&b) {
        // «Il timeout del client» e «il timeout del server», «gzip per il testo» e «per le immagini».
        return if apart(&a.place, &b.place) || apart(&a.purpose, &b.purpose) { Relation::Apart } else { Relation::Same };
    }
    // «Nella dashboard niente librerie di grafici»: dice solo dove.
    let only_where = |x: &Split| x.core.is_empty() && !x.vague;
    if (only_where(&a) || only_where(&b)) && (a.place.is_empty() || b.place.is_empty()) {
        return if meets(&a.known(), &b.known()) { Relation::Near } else { Relation::Where };
    }
    if meets(&a.core, &b.core) {
        // «Il timeout di connessione» e «il timeout di lettura».
        return Relation::Apart;
    }
    if meets(&a.core, &b.known()) || meets(&b.core, &a.known()) || meets(&a.place, &b.place) && (a.core.is_empty() || b.core.is_empty()) {
        return Relation::Near;
    }
    fn every<'x>(x: &Split<'x>) -> Vec<&'x str> {
        [x.core.as_slice(), &x.loose].concat()
    }
    if wide_a && holds(&every(&a), &every(&b)) || wide_b && holds(&every(&b), &every(&a)) {
        return Relation::Near;
    }
    // «Deve funzionare offline»: vale per ogni pezzo di quello che si sta facendo.
    if topic { Relation::Near } else { Relation::Apart }
}

/// Segna le proposizioni che parlano della cosa intera: la prima che il testo nomina.
pub fn topics<'a>(scenes: impl Iterator<Item = &'a mut Scene>) {
    let mut subject: Vec<String> = Vec::new();
    for scene in scenes {
        let core: Vec<String> = scene.things.iter().filter(|t| t.role == Role::Core && !t.denied).map(|t| t.key.clone()).collect();
        if core.is_empty() {
            continue;
        }
        if subject.is_empty() {
            subject = core;
            continue;
        }
        // Un pronome che la richiama, o lo stesso nome.
        scene.topic = scene.things.iter().any(|t| t.range.is_empty() && subject.contains(&t.key));
    }
}

/// Nomi di una scena divisi per la parte che hanno.
struct Split<'a> {
    core: Vec<&'a str>,
    place: Vec<&'a str>,
    purpose: Vec<&'a str>,
    means: Vec<&'a str>,
    /// Contenitori: `file`, `servizio`, `campo`.
    loose: Vec<&'a str>,
    /// Parla di un contenitore: «il nome», «il campo».
    vague: bool,
    /// Le cose di cui parla, col gruppo in cui stanno; il vero dice che è il nome principale.
    groups: Vec<(usize, &'a str, bool)>,
}

impl<'a> Split<'a> {
    fn new(scene: &'a Scene, skip: &[Range<usize>], nouns: &[&str]) -> Self {
        let mut out = Split { core: Vec::new(), place: Vec::new(), purpose: Vec::new(), means: Vec::new(), loose: Vec::new(), vague: false, groups: Vec::new() };
        for (at, t) in scene.things.iter().enumerate() {
            let inside = !t.range.is_empty() && skip.iter().any(|s| t.range.start < s.end && s.start < t.range.end);
            if inside || nouns.contains(&t.key.as_str()) {
                continue;
            }
            out.vague |= is_container(&t.key) && t.role == Role::Core;
            let list = match (is_container(&t.key), t.role) {
                (true, _) => &mut out.loose,
                (_, Role::Core) => &mut out.core,
                (_, Role::Place) => &mut out.place,
                (_, Role::Purpose) => &mut out.purpose,
                (_, Role::Means) => &mut out.means,
            };
            if !list.contains(&t.key.as_str()) {
                list.push(&t.key);
            }
            if t.role == Role::Core && !is_container(&t.key) {
                let near = |i: usize| scene.things.get(i).is_some_and(|x| x.group == t.group && x.role == t.role && !is_container(&x.key));
                let head = if scene.english { !near(at + 1) } else { !at.checked_sub(1).is_some_and(near) };
                out.groups.push((t.group, &t.key, head));
            }
        }
        if out.core.is_empty() && out.place.is_empty() && out.loose.is_empty() {
            out.core.extend(scene.event.filter(|e| !nouns.contains(e)));
        }
        out
    }

    /// Un nome in comune, senza precisazioni diverse accanto.
    fn same_core(&self, other: &Split) -> bool {
        let beside = |s: &Split, group: usize, key: &str| -> Vec<String> { s.groups.iter().filter(|(g, k, _)| *g == group && !akin(k, key)).map(|(_, k, _)| k.to_string()).collect() };
        self.groups.iter().any(|(ga, ka, first)| {
            other.groups.iter().filter(|(_, kb, _)| akin(ka, kb)).any(|(gb, kb, second)| {
                let (x, y) = (beside(self, *ga, ka), beside(other, *gb, kb));
                !(*first && *second) || x.is_empty() || y.is_empty() || x.iter().any(|k| y.iter().any(|l| akin(k, l)))
            })
        }) || self.groups.is_empty() && other.groups.is_empty() && self.core.iter().any(|k| other.core.contains(k))
    }

    fn known(&self) -> Vec<&'a str> {
        [self.core.as_slice(), &self.place, &self.purpose, &self.means].concat()
    }

    fn all(&self) -> Vec<String> {
        [self.known().as_slice(), &self.loose].concat().into_iter().map(String::from).collect()
    }
}

/// Lo stesso nome, o lo stesso file scritto più corto.
pub fn akin(a: &str, b: &str) -> bool {
    let bare = |x: &str| lexicon::english_singular(x.trim_matches('/'));
    a == b || (a.contains('/') || b.contains('/')) && (super::super::cards::same_path(a, b) || canon(&bare(a)) == canon(&bare(b)))
}

pub fn excluded(a: &[String], b: &[String]) -> bool {
    OPPOSITES.iter().any(|group| {
        let of = |keys: &[String]| -> Vec<&str> { group.iter().copied().filter(|g| keys.iter().any(|k| k == g)).collect() };
        let (x, y) = (of(a), of(b));
        !x.is_empty() && !y.is_empty() && !x.iter().any(|g| y.contains(g))
    })
}
