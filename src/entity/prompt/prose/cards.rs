//! Schede delle proposizioni: bersagli, concetti e fatti confrontabili.
//!
//! Una scheda dice in forma stabile (uguale per italiano e inglese) cosa chiede o vieta una
//! proposizione, su che cosa, entro quali limiti e con quali valori. Due schede si confrontano in
//! [`super::pairs`] senza più guardare il testo.

use std::collections::HashMap;
use std::ops::Range;
use std::sync::OnceLock;

use super::dev_lexicon::hands::{self, Path};
use super::dev_lexicon::presence::{self, Item};
use super::dev_lexicon::scene::{self, Scene};
use super::props::Prop;
use super::{dev_lexicon, lexicon, Action, Clause, ClauseKind, ConditionKind, Force, Term};

/// Valore dichiarato su un asse. Due fatti sullo stesso asse si confrontano con [`disagree`].
#[derive(Clone, Debug, PartialEq)]
pub struct Fact {
    /// Nome stabile dell'asse: `righe`, `version:node`, `git:push`.
    pub axis: String,
    pub claim: Claim,
    /// Dove sta scritto, in [`super::Sentence::text`].
    pub range: Range<usize>,
    /// Come citarlo in una nota: `Node 18`, `massimo 3 righe`. Per [`Claim::Not`] e
    /// [`Claim::Nothing`] la cosa esclusa, senza la negazione.
    pub shown: String,
    pub policy: Policy,
    /// Nomi dell'asse (`tema`, `lingua`): non dicono di che cosa si parla.
    pub nouns: &'static [&'static str],
    /// Quel valore e nessun altro: «solo npm».
    pub only: bool,
    /// Parole dentro `range` che non fanno parte del valore: «cancellazione *di un cliente* logica».
    pub loose: Vec<Range<usize>>,
    /// Vale anche detto come un fatto: «il merge lo faccio io».
    pub firm: bool,
    /// Si ricava da quello che la proposizione chiede, non è scritto: da solo non dice che due
    /// proposizioni parlano della stessa cosa.
    pub implied: bool,
}

/// Quando due valori diversi sullo stesso asse si scontrano.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Policy {
    /// Soglie numeriche: solo se misurano la stessa cosa.
    #[default]
    Measure,
    /// Regola di tutto il lavoro, senza un oggetto: su che branch si sta.
    Work,
    /// Cosa da fare o no: un divieto generale vale per tutto, uno particolare solo per il suo caso.
    Act,
    /// Un progetto ne sceglie una sola: npm o yarn.
    Single,
    /// Dipende dalla cosa: il titolo in blu, il bordo in rosso.
    Thing,
    /// Come [`Policy::Thing`], ma senza sapere di che cosa si parla è solo un sospetto.
    State,
    /// Se ne possono avere tanti: contrasta solo con chi dice «solo».
    Listed,
}

impl Fact {
    pub fn new(axis: impl Into<String>, claim: Claim, range: Range<usize>, shown: impl Into<String>) -> Self {
        Fact {
            axis: axis.into(),
            claim,
            range,
            shown: shown.into(),
            policy: Policy::Measure,
            nouns: &[],
            only: false,
            loose: Vec::new(),
            firm: false,
            implied: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Claim {
    /// Un valore fra quelli che si escludono a vicenda. Più [`Claim::One`] sullo stesso asse nella
    /// stessa proposizione sono un elenco: vanno bene tutti.
    One(String),
    /// Quel valore no.
    Not(String),
    /// Nessun valore dell'asse: «nessuna dipendenza nuova».
    Nothing,
    /// Intervallo di numeri, estremi compresi. `cap`: è un tetto («massimo 3 righe»).
    Span { min: f64, max: f64, cap: bool },
}

/// Quanto si scontrano i fatti di due schede.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Disagreement {
    /// Valori che non possono valere insieme.
    Incompatible,
    /// Due tetti diversi per la stessa cosa.
    Caps,
}

/// Due tetti sono diversi davvero se uno è almeno così volte l'altro.
const CAP_RATIO: f64 = 1.8;

/// Confronta due fatti sullo stesso asse, presi uno alla volta.
pub fn disagree(a: &Claim, b: &Claim) -> Option<Disagreement> {
    use Claim::*;
    let hit = |yes: bool| yes.then_some(Disagreement::Incompatible);
    match (a, b) {
        (One(x), One(y)) => hit(!same_value(x, y)),
        (One(x), Not(y)) | (Not(y), One(x)) => hit(same_value(x, y)),
        (One(_), Nothing) | (Nothing, One(_)) => hit(true),
        (One(x), Span { min, max, .. }) | (Span { min, max, .. }, One(x)) => {
            let n: f64 = x.split('.').take(2).collect::<Vec<_>>().join(".").parse().ok()?;
            hit(n < *min || n > *max)
        }
        (Span { min: a_min, max: a_max, cap: a_cap }, Span { min: b_min, max: b_max, cap: b_cap }) => {
            if a_max < b_min || b_max < a_min {
                return Some(Disagreement::Incompatible);
            }
            let (low, high) = (a_max.min(*b_max), a_max.max(*b_max));
            (*a_cap && *b_cap && high >= low.max(1.0) * CAP_RATIO).then_some(Disagreement::Caps)
        }
        _ => None,
    }
}

/// Stesso valore, contando che `18` comprende `18.2`.
fn same_value(a: &str, b: &str) -> bool {
    if a.eq_ignore_ascii_case(b) {
        return true;
    }
    let numeric = |s: &str| s.starts_with(|c: char| c.is_ascii_digit());
    let inside = |long: &str, short: &str| long.strip_prefix(short).is_some_and(|rest| rest.starts_with('.'));
    numeric(a) && numeric(b) && (inside(a, b) || inside(b, a))
}

/// Modalità del compito intero.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Normal,
    /// Solo guardare: non si tocca il codice.
    ReadOnly,
    /// Il codice riscritto per intero.
    FullRewrite,
}

/// Cosa vuole la proposizione, con «mantieni» letto come «non modificare» e «salta» come «non
/// eseguire».
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Stance {
    #[default]
    None,
    Wants(Action),
    Forbids(Action),
}

/// Aree di cui parla una proposizione, dal prototipo più quelle che servono a capire se una frase
/// c'entra col resto.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Concept {
    ApiContract,
    OutputFormat,
    Length,
    Dependencies,
    Database,
    Testing,
    Logging,
    Security,
    Performance,
    CodeStructure,
    Language,
    /// Git, consegna, ambienti.
    Delivery,
    /// Interfaccia grafica.
    Interface,
    /// Dominio dell'applicazione: utenti, ordini, pagamenti.
    Product,
    /// Resto del vocabolario di chi sviluppa.
    Work,
}

impl Concept {
    /// Due proposizioni con questo concetto in comune si confrontano anche senza lo stesso
    /// bersaglio. Gli altri concetti sono troppo larghi.
    pub fn pairs(self) -> bool {
        !matches!(self, Concept::CodeStructure | Concept::Delivery | Concept::Interface | Concept::Product | Concept::Work)
    }

    /// Vincolo che vale in qualunque prompt: lunghezza, lingua, tono.
    pub fn is_meta(self) -> bool {
        matches!(self, Concept::Length | Concept::Language)
    }
}

const TERMS: &[(Concept, &[&str])] = &[
    (Concept::ApiContract, &[
        "api", "endpoint", "firma", "interfaccia", "contratto", "contract", "retrocompatibilità", "retrocompatibile",
        "compatibilità", "compatibile", "backward", "compatible", "compatibility", "breaking", "pubblico", "esportare",
        "export", "rest", "graphql",
    ]),
    (Concept::OutputFormat, &[
        "json", "markdown", "yaml", "yml", "xml", "csv", "html", "formato", "output", "risposta", "schema", "tabella",
        "elenco", "lista", "list", "testo", "text", "plain", "blocco", "block", "spiegazione", "commento", "prosa", "prose",
    ]),
    (Concept::Length, &[
        "riga", "parola", "carattere", "frase", "paragrafo", "pagina", "punto", "breve", "conciso", "sintetico",
        "compatto", "dettagliato", "esteso", "lungo", "prolisso", "riepilogo", "token", "line", "word", "character",
        "sentence", "paragraph", "bullet", "short", "brief", "concise", "detailed", "verbose", "long", "righe", "parole",
        "lines", "words", "bullets", "caratteri", "frasi", "paragrafi",
    ]),
    (Concept::Dependencies, &[
        "dipendenza", "npm", "pnpm", "yarn", "cargo", "pip", "framework", "sdk", "zod", "lodash", "axios", "react",
        "express", "bun",
    ]),
    (Concept::Database, &[
        "database", "sql", "postgres", "mysql", "sqlite", "query", "tabella", "colonna", "indice", "migrazione", "orm",
        "prisma", "transazione", "transaction", "record", "join",
    ]),
    (Concept::Testing, &[
        "test", "unitario", "integrazione", "e2e", "regressione", "regression", "suite", "copertura", "coverage", "mock",
        "assert", "vitest", "jest", "pytest", "verde", "linter", "typecheck", "lint", "fixture",
    ]),
    (Concept::Logging, &[
        "log", "console", "stdout", "stderr", "errore", "eccezione", "stack", "trace", "retry", "timeout", "fallback",
        "warning", "debug",
    ]),
    (Concept::Security, &[
        "sicurezza", "security", "vulnerabilità", "vulnerability", "autenticazione", "authentication", "auth", "login",
        "sessione", "session", "token", "jwt", "password", "permesso", "permission", "ruolo", "role", "validazione",
        "validation", "validare", "validate", "sanificare", "sanitize", "input", "xss", "csrf", "injection",
    ]),
    (Concept::Performance, &[
        "performance", "prestazione", "latenza", "latency", "velocità", "speed", "veloce", "fast", "lento", "slow",
        "memoria", "memory", "ram", "cpu", "cache", "caching", "allocazione", "allocation", "complessità", "complexity",
        "p95", "p99", "throughput", "ottimizzare", "optimize",
    ]),
    (Concept::CodeStructure, &[
        "codice", "file", "funzione", "metodo", "classe", "parser", "compilatore", "compiler", "server", "client",
        "componente", "variabile", "tipo", "typescript", "javascript", "rust", "python", "refactoring", "refactor",
        "callback", "async", "modulo", "java", "go", "kotlin", "struct", "trait", "enum", "hook", "handler", "service",
        "servizio", "controller", "middleware", "loop", "ciclo", "costante", "constant", "costruttore", "constructor",
    ]),
    (Concept::Language, &[
        "italiano", "inglese", "english", "italian", "lingua", "language", "tono", "tone", "formale", "formal", "informale",
        "informal", "professionale", "professional", "tecnico", "technical", "stile", "style", "grammatica", "grammar",
        "tradurre", "translate",
    ]),
    (Concept::Delivery, &[
        "git", "commit", "committare", "branch", "push", "pushare", "merge", "mergiare", "pr", "rebase", "squash", "tag",
        "release", "rilascio", "rilasciare", "deploy", "deployare", "main", "master", "develop", "changelog", "ci",
        "pipeline", "staging", "produzione", "production", "docker", "container", "workflow", "review", "revert", "bump",
        "issue", "ticket", "hotfix", "patch",
    ]),
    (Concept::Interface, &[
        "ui", "ux", "frontend", "bottone", "pulsante", "button", "finestra", "window", "pannello", "panel", "menu",
        "sidebar", "barra", "bar", "icona", "icon", "colore", "color", "tema", "theme", "layout", "css", "tailwind", "modale",
        "modal", "dialogo", "dialog", "popup", "tooltip", "form", "modulo", "campo", "etichetta", "label", "titolo", "title",
        "header", "footer", "immagine", "image", "animazione", "animation", "schermata", "screen", "scheda", "tab", "link",
        "pagina", "home", "mobile", "responsive", "accessibilità", "accessibility", "font", "margine", "margin", "click",
    ]),
    (Concept::Product, &[
        "utente", "cliente", "customer", "ordine", "prodotto", "product", "carrello", "cart", "pagamento", "payment",
        "fattura", "invoice", "prezzo", "price", "sconto", "discount", "account", "profilo", "profile", "abbonamento",
        "subscription", "email", "mail", "notifica", "notification", "messaggio", "report", "statistica", "dashboard",
        "admin", "amministratore", "azienda", "company", "contatto", "contact", "indirizzo", "address", "spedizione",
        "shipping", "magazzino", "catalogo", "catalog", "ricerca", "search", "filtro", "filter", "calendario", "calendar",
        "evento", "event", "data", "date", "ora", "valuta", "currency", "importo", "amount", "coupon", "listino",
    ]),
    (Concept::Work, &[
        "bug", "crash", "feature", "funzionalità", "progetto", "app", "applicazione", "application", "software", "script",
        "comando", "command", "terminale", "terminal", "shell", "configurazione", "build", "versione", "version",
        "documentazione", "readme", "nome", "cartella", "variabile", "ambiente", "environment", "esempio", "example",
        "architettura", "architecture", "studio", "piano", "plan", "analisi", "analysis", "prompt", "agente", "agent",
        "modello", "model", "requisito", "requirement", "specifica", "spec", "algoritmo", "algorithm", "struttura",
        "parametro", "valore", "chiave", "dato", "dati", "dataset", "stato", "state", "coda", "queue", "thread", "processo",
        "process", "http", "https", "url", "rete", "network", "websocket", "socket", "porta", "port", "host", "dns", "proxy",
        "regex", "stringa", "string", "array", "oggetto", "object", "mappa", "map", "numero", "number", "buffer", "byte",
        "webhook", "job", "cron", "worker", "plugin", "estensione", "extension", "editor", "ide", "licenza", "license",
        "todo", "problema", "problem", "soluzione", "solution", "modifica", "change", "comportamento", "logica", "logic",
        "limite", "limit", "soglia", "threshold", "edge", "case", "flag", "opzione", "option", "metrica", "metric",
    ]),
];

fn concepts_of(word: &str) -> &'static [Concept] {
    static MAP: OnceLock<HashMap<&'static str, Vec<Concept>>> = OnceLock::new();
    let map = MAP.get_or_init(|| {
        let mut map: HashMap<&'static str, Vec<Concept>> = HashMap::new();
        for (concept, terms) in TERMS {
            for term in *terms {
                map.entry(term).or_default().push(*concept);
            }
        }
        map
    });
    map.get(canon(word)).or_else(|| map.get(word)).map_or(&[], Vec::as_slice)
}

/// Forma unica di un nome nelle due lingue: `dependencies` e `libreria` sono `dipendenza`.
pub fn canon(lemma: &str) -> &str {
    match lemma {
        "dependency" | "dependencies" | "dipendenze" | "libreria" | "librerie" | "library" | "libraries" | "pacchetto"
        | "pacchetti" | "package" | "packages" | "crate" | "crates" => "dipendenza",
        "response" | "responses" | "reply" | "answer" | "answers" | "risposte" => "risposta",
        "stylesheet" | "stylesheets" => "css",
        "request" | "requests" | "richieste" => "richiesta",
        "signature" | "signatures" | "firme" => "firma",
        "interface" | "interfaces" | "interfacce" => "interfaccia",
        "schemas" | "schemi" => "schema",
        "format" | "formats" | "formati" => "formato",
        "comment" | "comments" | "commenti" => "commento",
        "code" | "sorgente" | "source" | "codebase" => "codice",
        "files" => "file",
        "module" | "modules" | "moduli" => "modulo",
        "function" | "functions" | "funzioni" => "funzione",
        "method" | "methods" | "metodi" => "metodo",
        "class" | "classes" | "classi" => "classe",
        "project" | "repo" | "repository" => "progetto",
        "tests" | "testing" => "test",
        "folder" | "folders" | "directory" | "cartelle" => "cartella",
        "field" | "fields" | "campi" => "campo",
        "parameter" | "parameters" | "param" | "params" | "argomento" | "argument" | "arguments" | "parametri" => "parametro",
        "column" | "columns" | "colonne" => "colonna",
        "table" | "tables" | "tabelle" => "tabella",
        "index" | "indexes" | "indici" => "indice",
        "key" | "keys" | "chiavi" => "chiave",
        "name" | "names" | "nomi" => "nome",
        "migration" | "migrations" | "migrazioni" => "migrazione",
        "error" | "errors" | "errori" => "errore",
        "exception" | "exceptions" | "eccezioni" => "eccezione",
        "user" | "users" | "utenti" => "utente",
        "config" | "configuration" | "configurazioni" => "configurazione",
        "documentation" | "docs" | "doc" => "documentazione",
        "public" | "pubblica" | "pubbliche" | "pubblici" => "pubblico",
        "private" | "privata" | "private_" => "privato",
        "internal" | "interna" | "interne" | "interni" => "interno",
        "external" | "esterna" | "esterne" | "esterni" => "esterno",
        "new" | "nuova" | "nuove" | "nuovi" => "nuovo",
        "existing" => "esistente",
        "unit" => "unitario",
        "integration" => "integrazione",
        "order" | "orders" | "ordini" => "ordine",
        "summary" | "riassunto" | "sintesi" | "recap" | "resoconto" | "sommario" | "overview" => "riepilogo",
        "explanation" | "explanations" => "spiegazione",
        "message" | "messages" | "messaggi" => "messaggio",
        "variable" | "variables" | "variabili" => "variabile",
        "type" | "types" | "tipi" => "tipo",
        "endpoints" | "route" | "routes" | "rotta" | "rotte" => "endpoint",
        "apis" => "api",
        "logs" | "logging" => "log",
        "commits" => "commit",
        "branches" | "ramo" => "branch",
        "pull request" | "pull-request" | "prs" => "pr",
        "value" | "values" | "valori" => "valore",
        "component" | "components" | "componenti" => "componente",
        "page" | "pages" | "pagine" => "pagina",
        "behavior" | "behaviour" => "comportamento",
        "structure" => "struttura",
        "queries" => "query",
        "db" => "database",
        "js" => "javascript",
        "ts" => "typescript",
        "postgresql" => "postgres",
        "other" | "others" | "altra" | "altri" | "altre" | "rest_" | "resto" | "rimanente" | "remaining" | "ulteriore"
        | "ulteriori" | "further" | "additional" | "aggiuntivo" | "else" => "altro",
        other => synonym(other).unwrap_or(other),
    }
}

/// Nomi che vogliono dire la stessa cosa, nelle due lingue. La prima parola è quella usata.
const SYNONYMS: &str = "bottone pulsante button btn buttons bottoni pulsanti | fattura invoice invoices fatture | stato state status stati | \
     cliente customer customers clienti | pagamento payment payments pagamenti checkout | lista list lists elenco liste elenchi listing | \
     immagine image images immagini picture foto photo | titolo title titles titoli heading headings | \
     intestazione header headers testata intestazioni | prodotto product products prodotti articolo | carrello cart basket | ricerca search | \
     filtro filter filters filtri | modale modal dialog dialogo popup modali | finestra window | tema theme | colore color colour colori colors | \
     sfondo background | bordo border | riga row rows righe record records | cella cell cells celle | grafico chart charts grafici graph | \
     tabellone board | utilità utility utils | permesso permission permissions permessi | ruolo role roles ruoli | \
     sessione session sessions sessioni | notifica notification notifications notifiche | avviso alert alerts warning avvisi | registro registry | \
     coda queue queues code | evento event events eventi | porta port ports porte | chiamata call calls chiamate | \
     servizio service services servizi | istanza instance instances istanze | rete network | risorsa resource resources risorse | \
     regola rule rules regole | prezzo price prices prezzi | sconto discount discounts sconti | importo amount amounts importi | valuta currency | \
     spedizione shipping shipment | indirizzo address addresses indirizzi | telefono phone cellulare | cognome surname | età age | \
     registrazione signup sign-up registration iscrizione | accesso access login sign-in signin | profilo profile profiles profili | \
     documento document documents documenti | allegato attachment attachments allegati | etichetta label labels etichette | \
     testo text texts testi copy | traduzione translation translations traduzioni | lingua language languages lingue | home homepage | \
     schermata screen screens schermate view vista | barra bar | laterale sidebar | menu menus | icona icon icons icone | scheda tab tabs schede | \
     casella checkbox checkboxes | form forms | animazione animation animations animazioni | transizione transition transitions transizioni | \
     compilazione compilation | rilascio release releases rilasci | versione version versions versioni | \
     aggiornamento update updates aggiornamenti | salvataggio saving | cancellazione deletion eliminazione rimozione removal | \
     esportazione export exports | importazione import imports | sincronizzazione sync synchronization | pianificazione scheduling | \
     processo process processes processi | comando command commands comandi | esempio example examples esempi | \
     guida guide guides tutorial manuale | capitolo chapter chapters capitoli | paragrafo paragraph paragraphs paragrafi | \
     sezione section sections sezioni | nota note notes | elemento item items element elements elementi | risultato result results risultati | \
     ordinamento sorting | gruppo group groups gruppi | squadra team | azienda company | fornitore supplier vendor fornitori | \
     dipendente employee employees dipendenti | report reports | movimento movements movimenti | conto conti | saldo balance | \
     tentativo attempt attempts tentativi | attesa waiting | latenza latency | memoria memory | disco disk | \
     certificato certificate certificates certificati | segreto secret secrets segreti | credenziale credential credentials credenziali | \
     cifratura encryption | password passwords passphrase | bilanciatore balancer | sottorete subnet subnets sottoreti | \
     dominio domain domains domini | server servers | contenitore container containers | grappolo cluster clusters | nodo node nodes nodi | \
     job jobs | procedura procedure procedures | partizione partition partitions partizioni | vincolo constraint constraints vincoli | \
     relazione relationship relationships relazioni | modello model models modelli | entità entity entities | \
     dispositivo device devices dispositivi | tastiera keyboard | gesto gesture gestures | tocco touch | mappa map maps mappe | \
     posizione location position posizioni | sensore sensor sensors sensori | temperatura temperature | metrica metric metrics metriche | \
     cruscotto dashboard dashboards | traccia trace traces tracce | iscritto subscriber | abbonamento subscription subscriptions abbonamenti | \
     promemoria reminder reminders | calendario calendar | appuntamento appointment appointments appuntamenti | \
     prenotazione booking bookings reservation prenotazioni | magazzino warehouse inventory stock | categoria category categories categorie | \
     corpo body | percorso path paths percorsi | cancello gateway | scheletro skeleton | caricamento loading upload uploads caricamenti | \
     scaricamento download downloads | piede footer | striscia banner | suggerimento tooltip hint suggerimenti | carattere font fonts caratteri | \
     margine margin margins margini";

fn synonym(word: &str) -> Option<&'static str> {
    static MAP: OnceLock<HashMap<&'static str, &'static str>> = OnceLock::new();
    MAP.get_or_init(|| {
        let mut map = HashMap::new();
        for group in SYNONYMS.split('|') {
            let mut words = group.split_whitespace();
            if let Some(first) = words.next() {
                words.for_each(|w| {
                    map.entry(w).or_insert(first);
                });
            }
        }
        map
    })
    .get(word)
    .copied()
}

/// Parole contenitore: come bersaglio non dicono niente.
pub fn is_filler(lemma: &str) -> bool {
    matches!(
        lemma,
        "cosa" | "modo" | "parte" | "caso" | "esempio" | "elemento" | "sistema" | "tutto" | "questo" | "quello" | "stesso"
            | "ogni" | "alcun" | "alcuno" | "qualche" | "nessuno" | "favore" | "cortesia" | "piacere" | "volta" | "motivo" | "niente"
            | "nulla" | "thing" | "way" | "part" | "sample" | "element" | "everything" | "anything" | "nothing"
            | "something" | "reason" | "please"
    )
}

/// Bersagli troppo generici per dire che due richieste parlano della stessa cosa: serve anche
/// quale («modulo pagamenti»).
pub fn is_generic(key: &str) -> bool {
    matches!(
        key,
        "codice" | "file" | "modulo" | "funzione" | "progetto" | "test" | "metodo" | "classe" | "componente" | "cartella"
            | "script" | "app" | "applicazione" | "application" | "software" | "dato" | "dati" | "data" | "testo" | "text" | "nome"
            | "valore" | "tipo" | "variabile" | "pagina" | "documento" | "document" | "riga" | "line" | "modifica" | "change"
            | "cambiamento" | "sezione" | "section" | "campo" | "parametro" | "errore" | "output" | "input" | "bug" | "problema"
            | "problem" | "nuovo"
    )
}

pub fn is_environment(lemma: &str) -> bool {
    matches!(
        lemma,
        "produzione" | "production" | "prod" | "staging" | "sviluppo" | "development" | "dev" | "locale" | "local" | "ci"
            | "preview" | "collaudo"
    )
}

/// Aggettivi che non cambiano di cosa si parla: «nuove dipendenze npm esterne» sono dipendenze.
pub fn is_soft(qualifier: &str) -> bool {
    matches!(
        qualifier,
        "nuovo" | "esterno" | "terzo" | "npm" | "runtime" | "attuale" | "esistente" | "current" | "corrente" | "extra" | "tutto"
            | "intero" | "qualunque" | "qualsiasi" | "any" | "all" | "vario" | "third-party" | "semplice" | "completo"
    )
}

/// Bersaglio in forma stabile.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Target {
    /// Nome principale ([`canon`]); per percorsi e identificatori il testo in minuscolo.
    pub key: String,
    /// Quello che lo precisa, senza gli aggettivi che non cambiano di cosa si parla.
    pub quals: Vec<String>,
    /// Aggettivi tolti da `quals`.
    pub soft: Vec<String>,
    pub technical: bool,
    /// «le altre funzioni», «il resto»: tutto tranne quello di cui si parla.
    pub others: bool,
    pub text: String,
    /// In [`super::Sentence::text`]; vuoto se viene da un pronome.
    pub range: Range<usize>,
    /// È l'oggetto del verbo, non un altro nome della proposizione.
    pub direct: bool,
}

/// Condizione o tempo che limita la proposizione, confrontabile.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Limit {
    pub kind: ConditionKind,
    pub negated: bool,
    pub lemmas: Vec<String>,
    pub text: String,
}

/// Scheda di una proposizione.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Card {
    /// Chiede o vieta qualcosa; affermazioni e domande non si confrontano.
    pub request: bool,
    pub action: Action,
    pub verb: Option<String>,
    pub stance: Stance,
    pub force: Force,
    /// Divieto, o «mantieni com'è».
    pub ban: bool,
    pub exclusive: bool,
    pub targets: Vec<Target>,
    pub concepts: Vec<Concept>,
    /// Soglie scritte in numeri.
    pub facts: Vec<Fact>,
    /// Le soglie e tutto quello che la proposizione fissa sugli assi del mestiere.
    pub claims: Vec<Fact>,
    pub scene: Scene,
    /// Cose escluse e cose messe o usate, qualunque siano.
    pub banned: Vec<Item>,
    /// Percorsi da lasciare come sono, e percorsi che cambia.
    pub paths: (Vec<Path>, Vec<Path>),
    pub used: Vec<Item>,
    pub asked: Vec<Item>,
    pub mode: Mode,
    pub env: Option<&'static str>,
    pub places: Vec<String>,
    pub role: Option<String>,
    /// Condizioni e tempi veri: «se serve» non limita niente.
    pub limits: Vec<Limit>,
    pub otherwise: bool,
    /// «tranne…», «unless…».
    pub exception: bool,
    /// Passo successivo: «poi…», «infine…».
    pub then: bool,
    /// Vale solo adesso: «non ancora», «per ora».
    pub for_now: bool,
    /// Parole di contenuto che non sono verbo, bersaglio né condizione.
    pub leftover: Vec<String>,
    /// Senza verbo e dentro una frase più lunga, o un elenco: un inciso, non una richiesta.
    pub fragment: bool,
}

impl Card {
    /// Vale solo in certi casi, ambienti, luoghi o momenti.
    pub fn limited(&self) -> bool {
        self.env.is_some() || !self.places.is_empty() || self.role.is_some() || !self.limits.is_empty()
    }

    pub fn direct(&self) -> impl Iterator<Item = &Target> {
        self.targets.iter().filter(|t| t.direct)
    }

    /// Una condizione vera (`se i test passano`), non un tempo.
    pub fn conditional(&self) -> bool {
        self.limits.iter().any(|l| l.kind == ConditionKind::If)
    }

    pub fn timed(&self) -> bool {
        self.limits.iter().any(|l| matches!(l.kind, ConditionKind::Before | ConditionKind::After))
    }
}

const EXCEPTIONS: &[&str] = &[
    "tranne", "eccetto", "salvo", "a meno che", "fatta eccezione", "ad eccezione di", "a eccezione di", "fuorché",
    "escluso quando", "esclusa quando", "except", "unless", "other than", "apart from", "with the exception",
];

const HEDGES: &[&str] = &[
    "se serve", "se necessario", "se possibile", "se ti è comodo", "se vuoi", "se preferisci", "se ritieni", "se occorre",
    "se ti serve", "se ce n è bisogno", "quando serve", "ove possibile", "dove possibile", "dove serve", "se riesci", "se puoi",
    "if needed", "if necessary", "if possible", "if you want", "if you like", "if you prefer", "if required", "if you need",
    "if it helps", "when needed", "when necessary", "where possible", "as needed", "where needed", "if you can",
];

const THEN: &[&str] = &[
    "poi", "infine", "dopodiché", "successivamente", "alla fine", "in seguito", "then", "finally", "afterwards", "after that",
    "next", "at the end", "lastly",
];

/// «Non committare ancora»: un divieto che vale adesso, non dopo.
const FOR_NOW: &[&str] = &["ora", "adesso", "ancora", "per il momento", "subito", "now", "yet", "for the moment", "right away"];

/// Schede di tutte le proposizioni di un testo.
pub fn cards(props: &[Prop]) -> Vec<Card> {
    let mut out: Vec<Card> = props.iter().map(card).collect();
    dev_lexicon::sequence(props, &mut out);
    scene::topics(out.iter_mut().filter(|c| c.request).map(|c| &mut c.scene));
    for (prop, card) in props.iter().zip(&mut out) {
        let clause = &prop.clause;
        let alone = props.iter().filter(|p| p.clause.sentence == clause.sentence).count() == 1;
        let tokens = words(&clause.text);
        // «Niente emoji» e «Solo REST» sono richieste anche senza verbo.
        let told = card.ban && tokens.first().is_some_and(|w| presence::denies(&w.text)) || card.exclusive || clause.force == Force::Must || card.claims.iter().any(|f| f.only);
        // «Salva il file, senza finestra»: un dettaglio di quella frase, se non è una regola del mestiere.
        let detail = !alone && clause.verb.is_none() && tokens.first().is_some_and(|w| matches!(w.text.as_str(), "senza" | "without")) && !card.claims.iter().any(|f| matches!(f.policy, Policy::Act | Policy::Work));
        card.fragment = detail || clause.verb.is_none() && !told && !(alone && tokens.len() <= FRAGMENT_WORDS);
    }
    out
}

/// Senza verbo, una frase più lunga è una descrizione o un elenco.
const FRAGMENT_WORDS: usize = 8;

/// Scheda di una proposizione con i pronomi già risolti.
pub fn card(prop: &Prop) -> Card {
    let clause = &prop.clause;
    let tokens = words(&clause.text);
    let mut action = clause.verb.as_ref().map(|v| v.action).unwrap_or_default();
    let verb = clause.verb.as_ref().map(|v| v.lemma.to_lowercase());
    let ban = clause.force == Force::Ban || (clause.negated && clause.force != Force::Allowed);
    let mut targets = targets(prop, verb.as_deref());
    // «Installa le dipendenze» mette quelle già dichiarate: non ne aggiunge.
    let installs = verb.as_deref().is_some_and(is_install);
    if installs && !ban && targets.iter().any(|t| t.direct && t.key == "dipendenza" && t.quals.is_empty() && !t.soft.iter().any(|s| s == "nuovo")) {
        action = Action::Run;
    }
    let leftover = leftover(clause, &tokens);
    let keeps = action == Action::Preserve;
    if keeps {
        // «Mantieni i test verdi» chiede una proprietà, non di lasciare i test come sono.
        for target in &mut targets {
            target.quals.retain(|q| !is_untouched(q));
        }
    }
    let property = keeps && (leftover.iter().any(|w| !is_untouched(w)) || targets.iter().any(|t| t.direct && t.quals.iter().any(|q| is_quality(q))));
    let stance = match (action, ban) {
        (_, _) if clause.negated && clause.force == Force::Allowed => Stance::None,
        (Action::Preserve, false) if !property => Stance::Forbids(Action::Mutate),
        (Action::Preserve, _) => Stance::None,
        (Action::Skip, false) => Stance::Forbids(Action::Run),
        (Action::Skip, true) => Stance::Wants(Action::Run),
        (action, true) => Stance::Forbids(action),
        (action, false) => Stance::Wants(action),
    };
    let resolved = words(&prop.resolved);
    let limited = |w: &Word| {
        let at = clause.range.start + w.range.start;
        clause.conditions.iter().any(|c| c.range.contains(&at) && is_limit(clause, c))
    };
    let scene = scene::scene(prop, &tokens, &limited);
    let facts = bounds(clause);
    let claims: Vec<Fact> = facts.iter().cloned().chain(dev_lexicon::facts(prop, &tokens, &scene)).collect();
    // «Scrivi in Java», «Sul client»: è il valore, non il posto dove vale.
    let value = |p: &str| claims.iter().filter(|f| !f.implied).any(|f| f.axis == "lavoro:file_unico" || f.policy != Policy::Measure && (f.shown.to_lowercase().contains(p) || f.nouns.contains(&canon(p))));
    // «Il client deve riprovare»: è chi lo fa, non dove.
    let subject = |p: &str| !p.contains(['/', '.', '_']) && clause.force == Force::Must && scene.things.first().is_some_and(|t| t.role == scene::Role::Core && t.key == canon(p) && !t.range.is_empty());
    let places: Vec<String> = clause.scope.places.iter().map(|p| path_key(p)).filter(|p| !value(p) && !subject(p)).collect();
    // «Come utente non root»: è il valore, non chi lo fa.
    let role = clause.scope.role.as_ref().map(|r| r.to_lowercase()).filter(|r| !claims.iter().any(|f| f.policy == Policy::Thing && r.split_whitespace().any(|w| f.shown.to_lowercase().contains(w))));
    let mut card = Card {
        request: is_request(prop, &tokens),
        action,
        ban: ban || matches!(stance, Stance::Forbids(_)),
        stance,
        force: clause.force,
        exclusive: clause.exclusive,
        concepts: concepts(clause, &targets, &resolved, verb.as_deref()),
        targets,
        facts,
        claims,
        scene,
        banned: Vec::new(),
        paths: Default::default(),
        used: Vec::new(),
        asked: Vec::new(),
        mode: Mode::Normal,
        env: clause.scope.env,
        places,
        role,
        limits: limits(clause).into_iter().chain(beyond(clause, &tokens)).collect(),
        otherwise: clause.conditions.iter().any(|c| c.kind == ConditionKind::Otherwise),
        exception: clause.conditions.iter().any(|c| c.kind == ConditionKind::Except) || find_phrase(&tokens, EXCEPTIONS).is_some(),
        then: find_phrase(&tokens, THEN).is_some_and(|(at, _)| at <= 2),
        for_now: find_phrase(&tokens, FOR_NOW).is_some(),
        leftover,
        fragment: false,
        verb,
    };
    card.mode = mode(&card, clause, &tokens);
    (card.banned, card.used) = (presence::banned(&card, prop, &tokens), presence::used(&card, prop.lang, &tokens));
    card.asked = presence::asked(&card, prop);
    card.paths = hands::touched(prop, &tokens, card.request);
    // «Usa Postgres al posto di MySQL», «migra da Jest a Vitest»: quello che si lascia non è chiesto.
    let left: Vec<Range<usize>> = clause.dropped().iter().map(|t| t.range.clone()).collect();
    let kept = |r: &Range<usize>| !left.iter().any(|l| l.start < r.end && r.start < l.end);
    card.claims.retain(|f| !matches!(f.policy, Policy::Single | Policy::Thing | Policy::Listed) || !matches!(f.claim, Claim::One(_)) || kept(&f.range));
    card.used.retain(|i| i.range.is_empty() || kept(&i.range));
    card
}

/// Chiede o vieta qualcosa, anche detto come un fatto.
pub fn is_request(prop: &Prop, tokens: &[Word]) -> bool {
    let clause = &prop.clause;
    clause.kind == ClauseKind::Request || clause.kind == ClauseKind::Statement && (clause.force == Force::Must || is_order(prop, tokens))
}

/// Un'affermazione che dice come si deve fare: «gli allegati si cancellano solo dal pannello», «già
/// che ci sei aggiorna», «do it with plain CSS».
fn is_order(prop: &Prop, tokens: &[Word]) -> bool {
    let text = |i: usize| tokens.get(i).map_or("", |w| w.text.as_str());
    let has = |list: &[&str]| tokens.iter().any(|w| list.contains(&w.text.as_str()));
    if prop.lang == crate::entity::i18n::Lang::En {
        let start = if matches!((text(0), text(1)), ("while", "you")) { tokens.iter().position(|w| w.text == "it").map_or(0, |i| i + 1) } else { 0 };
        return lexicon::english_verb(text(start)).is_some_and(|v| v.lemma == text(start)) && !matches!(text(start + 1), "is" | "are" | "was" | "of" | "has" | "must" | "should" | "");
    }
    let passive = tokens.iter().zip(tokens.iter().skip(1)).any(|(a, b)| a.text == "si" && !lexicon::italian_verbs(&b.text).is_empty());
    let aside = matches!((text(0), text(1), text(2)), ("già" | "visto" | "dato", "che", "ci"));
    aside && prop.clause.verb.is_some() || passive && has(&["solo", "soltanto", "sempre", "mai", "esclusivamente"])
}

/// «Per i file oltre 50.000 righe genera un CSV»: vale solo per quelli.
fn beyond(clause: &Clause, tokens: &[Word]) -> Option<Limit> {
    let opens = tokens.first().is_some_and(|w| matches!(w.text.as_str(), "per" | "for" | "con" | "with" | "su" | "on" | "sotto" | "sopra" | "oltre" | "over" | "above" | "below" | "under"));
    let verb = clause.verb.as_ref().map(|v| v.range.start.saturating_sub(clause.range.start))?;
    let bound = tokens.iter().position(|w| {
        w.range.end <= verb && matches!(w.text.as_str(), "oltre" | "over" | "above" | "sopra" | "sotto" | "under" | "below" | "più" | "more" | "larger" | "bigger" | "smaller" | "less" | "meno" | "superiori" | "inferiori")
    })?;
    let lemmas: Vec<String> = tokens[bound..].iter().take_while(|w| w.range.end <= verb).map(|w| w.text.clone()).collect();
    (opens && lemmas.iter().any(|l| number(l).is_some())).then(|| Limit { kind: ConditionKind::If, negated: false, lemmas, text: clause.text.get(..verb).unwrap_or_default().trim().to_string() })
}

fn is_install(verb: &str) -> bool {
    matches!(verb, "installare" | "install")
}

/// «Invariato», «com'è»: chi mantiene chiede proprio questo.
fn is_untouched(word: &str) -> bool {
    matches!(
        word,
        "invariato" | "invariata" | "invariati" | "invariate" | "intatto" | "intatta" | "intatti" | "intatte" | "com" | "come" | "così"
            | "inalterato" | "inalterata" | "stesso" | "stessa" | "stessi" | "stesse" | "attuale" | "attuali" | "esistente" | "esistenti"
            | "unchanged" | "untouched" | "intact" | "is" | "are" | "as-is" | "as" | "same" | "current" | "existing" | "stabile" | "alone"
    )
}

/// Qualità da conservare: non vietano di cambiare la cosa.
fn is_quality(word: &str) -> bool {
    let word = word.trim_end_matches(['o', 'a', 'i', 'e']);
    matches!(
        word,
        "retrocompatibil" | "compatibil" | "compatibl" | "verd" | "green" | "semplic" | "simpl" | "pulit" | "clean" | "aggiornat"
            | "leggibil" | "readabl" | "coerent" | "consistent" | "cort" | "brev" | "veloc" | "fast" | "sicur" | "saf" | "small"
            | "piccol" | "short" | "backward-compatibl" | "backwards-compatibl"
    )
}

fn targets(prop: &Prop, verb: Option<&str>) -> Vec<Target> {
    let clause = &prop.clause;
    let mut out: Vec<Target> = Vec::new();
    let mut push = |term: &Term, direct: bool, inherited: bool| {
        let lemma = term.lemma.trim().to_lowercase();
        if lemma.is_empty() || is_filler(&lemma) {
            return;
        }
        let mut key = if term.technical { path_key(&lemma) } else { canon(&lemma).to_string() };
        if term.technical && canon(&key) != key {
            key = canon(&key).to_string();
        }
        let (mut quals, mut soft) = (Vec::new(), Vec::new());
        let mut others = key == "altro";
        for q in &term.qualifiers {
            let q = path_key(&q.to_lowercase());
            let q = canon(&q).to_string();
            if q == "altro" {
                others = true;
            } else if is_soft(&q) {
                soft.push(q);
            } else if !is_environment(&q) && !is_filler(&q) && !quals.contains(&q) {
                quals.push(q);
            }
        }
        // «Installa zod»: zod è una dipendenza.
        if direct && key != "dipendenza" && term.technical && verb.is_some_and(is_install) && !key.contains(['/', '.']) {
            quals.insert(0, std::mem::replace(&mut key, "dipendenza".into()));
        }
        let range = if inherited { 0..0 } else { term.range.clone() };
        let target = Target { key, quals, soft, technical: term.technical, others, text: term.text.clone(), range, direct };
        if !out.iter().any(|t| t.key == target.key && t.quals == target.quals) {
            out.push(target);
        }
    };
    for term in &clause.targets {
        push(term, true, false);
    }
    for term in &prop.inherited {
        push(term, true, true);
    }
    for term in &clause.around {
        push(term, false, false);
    }
    out
}

fn concepts(clause: &Clause, targets: &[Target], resolved: &[Word], verb: Option<&str>) -> Vec<Concept> {
    let mut out: Vec<Concept> = Vec::new();
    let mut add = |word: &str| {
        for concept in concepts_of(word) {
            if !out.contains(concept) {
                out.push(*concept);
            }
        }
    };
    for word in resolved {
        add(&word.text);
    }
    for target in targets {
        add(&target.key);
        target.quals.iter().chain(&target.soft).for_each(|q| add(q));
    }
    for term in clause.targets.iter().chain(&clause.around) {
        add(&term.lemma.to_lowercase());
    }
    if let Some(verb) = verb {
        add(verb);
    }
    out.sort();
    out
}

fn limits(clause: &Clause) -> Vec<Limit> {
    let mut out: Vec<Limit> = clause
        .conditions
        .iter()
        .filter(|c| matches!(c.kind, ConditionKind::If | ConditionKind::Before | ConditionKind::After))
        .filter(|c| find_phrase(&words(&c.text), HEDGES).is_none_or(|(at, _)| at > 0) && is_limit(clause, c))
        .map(|c| {
            let mut lemmas: Vec<String> = c.lemmas.iter().map(|l| canon(&l.to_lowercase()).to_string()).collect();
            lemmas.sort();
            lemmas.dedup();
            Limit { kind: c.kind, negated: c.negated, lemmas, text: c.text.clone() }
        })
        .collect();
    out.sort_by(|a, b| (a.kind as u8, &a.lemmas).cmp(&(b.kind as u8, &b.lemmas)));
    out
}

pub const STOPWORDS: &[&str] = &[
    "a", "ad", "ai", "agli", "al", "alla", "alle", "allo", "anche", "che", "ci", "con", "da", "dai", "dagli", "dal", "dalla", "dalle",
    "dallo", "d", "dei", "degli", "del", "della", "delle", "dello", "di", "e", "ed", "essere", "fare", "gli", "i", "il", "in", "l", "la",
    "le", "li", "lo", "ma", "mi", "ne", "nei", "negli", "nel", "nella", "nelle", "nello", "o", "od", "per", "più", "pure", "quindi",
    "si", "sono", "su", "sui", "sul", "sulla", "sulle", "sullo", "ti", "tra", "fra", "un", "una", "uno", "va", "vanno", "è", "ogni",
    "tutto", "tutta", "tutti", "tutte", "non", "mai", "sempre", "solo", "soltanto", "esclusivamente", "unicamente", "assolutamente",
    "tassativamente", "obbligatoriamente", "devi", "deve", "devono", "puoi", "può", "possono", "liberamente", "alcun", "alcuna",
    "alcuno", "nessun", "nessuna", "nessuno", "qualche", "motivo", "caso", "favore", "però", "senza", "poi", "infine", "invece",
    "eventualmente", "magari", "evita", "evitare", "vietato", "the", "an", "and", "any", "or", "of", "to", "for", "with", "on",
    "at", "by", "from", "but", "be", "do", "does", "don", "t", "not", "never", "always", "only", "just", "must", "should", "shall",
    "can", "may", "feel", "free", "please", "no", "all", "every", "each", "this", "that", "it", "is", "are", "s", "then", "also",
    "so", "you", "your", "avoid", "ensure", "sure", "make", "under", "circumstances", "ever", "mandatory", "via", "me", "gli",
];

/// La condizione limita davvero la proposizione: non è un'attesa («dopo 7 giorni») né quello che si
/// accetta («va bene se il bundle arriva a 1 MB»).
pub fn is_limit(clause: &Clause, condition: &super::Condition) -> bool {
    const FINE: &[&str] = &[
        "va", "bene", "anche", "ok", "okay", "it", "s", "is", "fine", "acceptable", "accettabile", "non", "è", "importa", "problem", "problema", "no", "un", "a", "not",
        "nessun", "pazienza", "c", "that", "there",
    ];
    let head = condition.range.start.saturating_sub(clause.range.start).min(clause.text.len());
    let before = words(clause.text.get(..head).unwrap_or_default());
    let accepted = condition.kind == ConditionKind::If && before.len() > 1 && before.iter().all(|w| FINE.contains(&w.text.as_str()));
    !accepted && !is_delay(&condition.text)
}

/// «Dopo 7 giorni», «after 30 minutes»: quanto aspettare, non un caso particolare.
pub fn is_delay(text: &str) -> bool {
    const UNITS: &[&str] = &["giorno", "giorni", "day", "days", "settimana", "settimane", "week", "weeks", "mese", "mesi", "month", "months", "anno", "anni", "year", "years"];
    let words = words(text);
    let at = words.iter().take(3).position(|w| number(&w.text).is_some());
    at.is_some_and(|at| at > 0 && words.get(at + 1).is_some_and(|u| UNITS.contains(&u.text.as_str()) || unit(&u.text).is_some_and(|(axis, ..)| axis == "tempo")))
}

/// Parole di contenuto che restano tolti verbo, nomi, pronomi, condizioni e parole di servizio.
fn leftover(clause: &Clause, tokens: &[Word]) -> Vec<String> {
    let base = clause.range.start;
    // «Fai il deploy» può avere come verbo `deployare`: la parola «deploy» è già lì.
    let verb = clause.verb.as_ref().map(|v| v.lemma.to_lowercase()).unwrap_or_default();
    let stem = |w: &str| w.chars().take(4).collect::<String>();
    let is_verb = |w: &str| w == verb || (w.chars().count() >= 4 && stem(w) == stem(&verb));
    let mut taken: Vec<&Range<usize>> = clause.targets.iter().chain(&clause.around).map(|t| &t.range).collect();
    taken.extend(clause.verb.iter().map(|v| &v.range));
    taken.extend(clause.conditions.iter().map(|c| &c.range));
    taken.extend(clause.pronouns.iter().map(|p| &p.range));
    let mut out: Vec<String> = tokens
        .iter()
        .filter(|w| w.text.chars().next().is_some_and(char::is_alphanumeric))
        .filter(|w| !STOPWORDS.contains(&w.text.as_str()) && !is_verb(&w.text))
        .filter(|w| !taken.iter().any(|r| r.start < base + w.range.end && base + w.range.start < r.end))
        .map(|w| w.text.clone())
        .collect();
    out.sort();
    out.dedup();
    out
}

const FULL: &[&str] = &[
    "completo", "completa", "intero", "intera", "aggiornato", "aggiornata", "corretto", "corretta", "riscritto", "riscritta",
    "full", "complete", "entire", "whole", "updated", "fixed", "corrected", "rewritten",
];

const HANDS_OFF: &[&str] = &[
    "senza modificare", "senza toccare", "senza riscrivere", "senza cambiare", "without changing", "without modifying",
    "without touching", "without editing", "without rewriting",
];

const QUESTION_WORDS: &[&str] = &[
    "dove", "cosa", "come", "quale", "quali", "perché", "se", "che", "where", "what", "why", "how", "which", "whether",
];

fn mode(card: &Card, clause: &Clause, tokens: &[Word]) -> Mode {
    if !card.request || card.limited() {
        return Mode::Normal;
    }
    let is_code = |w: &str| matches!(canon(w), "codice" | "file");
    let anything = |w: &str| matches!(w, "niente" | "nulla" | "nient" | "anything" | "nothing");
    // Tutto il codice: nessun nome che lo precisi.
    let whole_code = !clause.targets.is_empty()
        && card.targets.iter().filter(|t| t.direct).all(|t| is_code(&t.key) && t.quals.is_empty() && !t.others && !t.technical)
        && card.direct().next().is_some();
    if card.stance == Stance::Forbids(Action::Mutate)
        && (whole_code || (card.targets.is_empty() && tokens.iter().any(|w| anything(&w.text))))
    {
        return Mode::ReadOnly;
    }
    if card.action == Action::Inspect && !card.ban {
        if let Some((at, len)) = find_phrase(tokens, HANDS_OFF) {
            let mut object = tokens[at + len..].iter().filter(|w| !STOPWORDS.contains(&w.text.as_str()));
            if object.next().is_some_and(|w| is_code(&w.text) || anything(&w.text)) && object.next().is_none() {
                return Mode::ReadOnly;
            }
        }
        // «Spiegami solo dove sono i bug»: solo spiegare. «Analizza solo orders.rs» no.
        let verb = clause.verb.as_ref().map(|v| v.range.start.saturating_sub(clause.range.start));
        let only = tokens.iter().position(|w| matches!(w.text.as_str(), "solo" | "soltanto" | "only" | "just"));
        if let (Some(verb), Some(only)) = (verb, only) {
            let before = tokens[only].range.end <= verb && !tokens[only..].is_empty() && only + 1 < tokens.len() && tokens[only + 1].range.start <= verb;
            let asks = tokens.get(only + 1).is_some_and(|w| QUESTION_WORDS.contains(&w.text.as_str()));
            if before || asks {
                return Mode::ReadOnly;
            }
        }
        return Mode::Normal;
    }
    if !card.ban && matches!(card.action, Action::Emit | Action::Mutate | Action::Other | Action::Add) {
        let patch = card.action == Action::Emit && tokens.iter().any(|w| w.text == "patch");
        let full = tokens.iter().enumerate().any(|(i, w)| {
            is_code(&w.text) && {
                let near = &tokens[i.saturating_sub(2)..(i + 3).min(tokens.len())];
                near.iter().any(|n| FULL.contains(&n.text.as_str())) || (i >= 2 && tokens[i - 2].text == "tutto" && tokens[i - 1].text == "il")
            }
        });
        if patch || full {
            return Mode::FullRewrite;
        }
    }
    Mode::Normal
}

// ---- Numeri ----

/// Unità di misura: asse, fattore per portarla all'unità dell'asse, e se misura un testo.
pub fn unit(word: &str) -> Option<(&'static str, f64, bool)> {
    Some(match word {
        "riga" | "righe" | "linea" | "linee" | "line" | "lines" | "loc" => ("righe", 1.0, true),
        "parola" | "parole" | "word" | "words" => ("parole", 1.0, true),
        "carattere" | "caratteri" | "char" | "chars" | "character" | "characters" => ("caratteri", 1.0, true),
        "punto" | "punti" | "bullet" | "bullets" | "point" | "points" => ("punti", 1.0, true),
        "frase" | "frasi" | "sentence" | "sentences" => ("frasi", 1.0, true),
        "paragrafo" | "paragrafi" | "paragraph" | "paragraphs" => ("paragrafi", 1.0, true),
        "ms" | "millisecondo" | "millisecondi" | "millisecond" | "milliseconds" => ("tempo", 1.0, false),
        "s" | "sec" | "secondo" | "secondi" | "second" | "seconds" => ("tempo", 1000.0, false),
        "min" | "minuto" | "minuti" | "minute" | "minutes" => ("tempo", 60_000.0, false),
        "ora" | "ore" | "hour" | "hours" => ("tempo", 3_600_000.0, false),
        "kb" | "kilobyte" => ("dimensione", 1.0, false),
        "mb" | "megabyte" => ("dimensione", 1024.0, false),
        "gb" | "gigabyte" => ("dimensione", 1024.0 * 1024.0, false),
        "%" => ("percentuale", 1.0, false),
        "token" | "tokens" => ("token", 1.0, true),
        "query" | "queries" => ("query", 1.0, false),
        "dipendenza" | "dipendenze" | "dependency" | "dependencies" | "libreria" | "librerie" | "library" | "libraries" => {
            ("dipendenze", 1.0, false)
        }
        "errore" | "errori" | "error" | "errors" => ("errori", 1.0, false),
        "warning" | "warnings" | "avviso" | "avvisi" => ("warning", 1.0, false),
        "retry" | "retries" | "tentativo" | "tentativi" | "attempt" | "attempts" => ("retry", 1.0, false),
        _ => return None,
    })
}

/// Vero per gli assi dei numeri con un'unità: si confrontano solo se misurano la stessa cosa.
pub fn is_measure(axis: &str) -> bool {
    matches!(
        axis,
        "righe" | "parole" | "caratteri" | "punti" | "frasi" | "paragrafi" | "tempo" | "dimensione" | "percentuale" | "token"
            | "query" | "dipendenze" | "errori" | "warning" | "retry"
    )
}

/// L'asse misura quanto è lungo un testo.
pub fn is_text_measure(axis: &str) -> bool {
    matches!(axis, "righe" | "parole" | "caratteri" | "punti" | "frasi" | "paragrafi" | "token")
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Bound {
    Max,
    Min,
}

/// Prima del numero. Le forme già negate stanno per prime; `true` se una negazione della
/// proposizione le rovescia («non scrivere più di 50 righe» è un tetto).
const COMPARATORS: &[(&str, Bound, bool)] = &[
    ("non oltre", Bound::Max, false),
    ("non più di", Bound::Max, false),
    ("non meno di", Bound::Min, false),
    ("non superare", Bound::Max, false),
    ("non superi", Bound::Max, false),
    ("non supera", Bound::Max, false),
    ("non superino", Bound::Max, false),
    ("non deve superare", Bound::Max, false),
    ("non devono superare", Bound::Max, false),
    ("al massimo", Bound::Max, false),
    ("massimo", Bound::Max, false),
    ("massima", Bound::Max, false),
    ("max", Bound::Max, false),
    ("entro", Bound::Max, false),
    ("fino a", Bound::Max, false),
    ("al di sotto di", Bound::Max, true),
    ("al di sotto dei", Bound::Max, true),
    ("al di sotto delle", Bound::Max, true),
    ("inferiore a", Bound::Max, true),
    ("inferiore ai", Bound::Max, true),
    ("inferiore alle", Bound::Max, true),
    ("meno di", Bound::Max, true),
    ("sotto", Bound::Max, true),
    ("no more than", Bound::Max, false),
    ("not more than", Bound::Max, false),
    ("no longer than", Bound::Max, false),
    ("not longer than", Bound::Max, false),
    ("no less than", Bound::Min, false),
    ("not less than", Bound::Min, false),
    ("no fewer than", Bound::Min, false),
    ("not exceed", Bound::Max, false),
    ("at most", Bound::Max, false),
    ("maximum of", Bound::Max, false),
    ("maximum", Bound::Max, false),
    ("within", Bound::Max, false),
    ("up to", Bound::Max, false),
    ("less than", Bound::Max, true),
    ("fewer than", Bound::Max, true),
    ("under", Bound::Max, true),
    ("below", Bound::Max, true),
    ("<=", Bound::Max, false),
    ("≤", Bound::Max, false),
    ("<", Bound::Max, false),
    ("almeno", Bound::Min, false),
    ("minimo", Bound::Min, false),
    ("minima", Bound::Min, false),
    ("min", Bound::Min, false),
    ("più di", Bound::Min, true),
    ("oltre", Bound::Min, true),
    ("superiore a", Bound::Min, true),
    ("superiore ai", Bound::Min, true),
    ("superiore alle", Bound::Min, true),
    ("superare", Bound::Min, true),
    ("at least", Bound::Min, false),
    ("minimum of", Bound::Min, false),
    ("minimum", Bound::Min, false),
    ("more than", Bound::Min, true),
    ("longer than", Bound::Min, true),
    ("over", Bound::Min, true),
    ("above", Bound::Min, true),
    ("exceed", Bound::Min, true),
    (">=", Bound::Min, false),
    ("≥", Bound::Min, false),
    (">", Bound::Min, false),
];

/// Dopo l'unità: «3 righe al massimo».
const TRAILING: &[(&str, Bound)] = &[
    ("al massimo", Bound::Max),
    ("massimo", Bound::Max),
    ("max", Bound::Max),
    ("o meno", Bound::Max),
    ("at most", Bound::Max),
    ("maximum", Bound::Max),
    ("or less", Bound::Max),
    ("or fewer", Bound::Max),
    ("almeno", Bound::Min),
    ("minimo", Bound::Min),
    ("o più", Bound::Min),
    ("at least", Bound::Min),
    ("minimum", Bound::Min),
    ("or more", Bound::Min),
];

/// Soglie scritte nella proposizione, senza quelle dentro una condizione («se il file supera le 500
/// righe, dividilo»).
pub fn bounds(clause: &Clause) -> Vec<Fact> {
    let base = clause.range.start;
    let tokens = words(&clause.text);
    let mut out: Vec<Fact> = Vec::new();
    if !tokens.iter().any(|w| number(&w.text).is_some() || is_zero(&w.text)) {
        return out;
    }
    let conditional = |w: &Word| clause.conditions.iter().any(|c| c.range.start <= base + w.range.start && base + w.range.end <= c.range.end);
    let denied = clause.negated || clause.force == Force::Ban || clause.is_cap();
    let mut fact = |axis: &str, min: f64, max: f64, cap: bool, from: usize, to: usize| {
        let range = tokens[from].range.start..tokens[to].range.end;
        out.push(Fact::new(axis, Claim::Span { min, max, cap }, base + range.start..base + range.end, &clause.text[range]));
    };
    let mut i = 0;
    while i < tokens.len() {
        if conditional(&tokens[i]) {
            i += 1;
            continue;
        }
        if is_zero(&tokens[i].text) {
            if let Some((axis @ ("dipendenze" | "errori" | "warning" | "retry"), ..)) = tokens.get(i + 1).and_then(|w| unit(&w.text)) {
                fact(axis, 0.0, 0.0, true, i, i + 1);
            }
            i += 1;
            continue;
        }
        let Some(first) = number(&tokens[i].text) else {
            i += 1;
            continue;
        };
        // «15-20 righe», «tra 15 e 20 righe», «from 15 to 20 lines».
        let joined = tokens.get(i + 1).is_some_and(|w| matches!(w.text.as_str(), "-" | "–" | "—"));
        let spoken = i > 0
            && tokens.get(i + 1).is_some_and(|w| {
                matches!(
                    (tokens[i - 1].text.as_str(), w.text.as_str()),
                    ("tra" | "fra", "e") | ("between", "and") | ("da", "a") | ("from", "to")
                )
            });
        if joined || spoken {
            if let (Some(second), Some((axis, factor, _))) =
                (tokens.get(i + 2).and_then(|w| number(&w.text)), tokens.get(i + 3).and_then(|w| unit(&w.text)))
            {
                let (low, high) = (first.min(second) * factor, first.max(second) * factor);
                fact(axis, low, high, false, if spoken { i - 1 } else { i }, i + 3);
                i += 4;
                continue;
            }
        }
        let mut at = i + 1;
        if tokens.get(at).is_some_and(|w| w.text == "bullet") && tokens.get(at + 1).is_some_and(|w| unit(&w.text).is_some()) {
            at += 1;
        }
        let Some((axis, factor, text)) = tokens.get(at).and_then(|w| unit(&w.text)) else {
            i += 1;
            continue;
        };
        let value = first * factor;
        let before = bound_before(&tokens, i);
        let after = bound_after(&tokens, at);
        let exact = i > 0 && text && matches!(tokens[i - 1].text.as_str(), "in" | "esattamente" | "exactly");
        let mut put = |bound: Bound, from: usize, to: usize| match bound {
            Bound::Max => fact(axis, 0.0, value, true, from, to),
            Bound::Min => fact(axis, value, f64::INFINITY, false, from, to),
        };
        if let Some((from, bound, flips)) = before {
            let bound = match (bound, flips && denied) {
                (Bound::Max, true) => Bound::Min,
                (Bound::Min, true) => Bound::Max,
                (bound, false) => bound,
            };
            put(bound, from, at);
        } else if let Some((bound, to)) = after {
            put(bound, i, to);
        } else if exact && !denied {
            fact(axis, value, value, false, i - 1, at);
        }
        i = at + 1;
    }
    out
}

/// Confronto che finisce prima del numero in `i`: dove comincia, quale, e se una negazione lo
/// rovescia.
pub fn bound_before(tokens: &[Word], i: usize) -> Option<(usize, Bound, bool)> {
    let mut end = i;
    while end > 0 && matches!(tokens[end - 1].text.as_str(), "i" | "gli" | "le" | "il" | "la" | "l" | "the" | "a" | "circa" | "about") {
        end -= 1;
    }
    // «fino a 3», «superiore a 3»: la «a» fa parte del confronto.
    [i, end].iter().find_map(|&end| {
        COMPARATORS
            .iter()
            .filter(|(phrase, ..)| ends_with(&tokens[..end], phrase))
            .max_by_key(|(phrase, ..)| phrase.split(' ').count())
            .map(|(phrase, bound, flips)| (end - phrase.split(' ').count(), *bound, *flips))
    })
}

/// Confronto subito dopo l'unità in `at`, e dove finisce.
pub fn bound_after(tokens: &[Word], at: usize) -> Option<(Bound, usize)> {
    TRAILING.iter().find_map(|(phrase, bound)| {
        let len = phrase.split(' ').count();
        let hit = starts_with(tokens.get(at + 1..).unwrap_or(&[]), phrase) && tokens.get(at + 1 + len).is_none_or(|w| number(&w.text).is_none());
        hit.then_some((*bound, at + len))
    })
}

fn is_zero(word: &str) -> bool {
    matches!(word, "zero" | "nessun" | "nessuna" | "nessuno" | "no" | "alcun" | "alcuna")
}

pub fn number(word: &str) -> Option<f64> {
    let spelled = match word {
        "due" | "two" => 2.0,
        "tre" | "three" => 3.0,
        "quattro" | "four" => 4.0,
        "cinque" | "five" => 5.0,
        "sei" | "six" => 6.0,
        "sette" | "seven" => 7.0,
        "otto" | "eight" => 8.0,
        "nove" | "nine" => 9.0,
        "dieci" | "ten" => 10.0,
        "venti" | "twenty" => 20.0,
        "cento" => 100.0,
        _ => 0.0,
    };
    if spelled > 0.0 {
        return Some(spelled);
    }
    if !word.starts_with(|c: char| c.is_ascii_digit()) || !word.chars().all(|c| c.is_ascii_digit() || matches!(c, '.' | ',')) {
        return None;
    }
    // «1.000 righe»: gruppi di tre cifre, non decimali.
    let groups: Vec<&str> = word.split(['.', ',']).collect();
    if groups.len() > 1 && groups[1..].iter().all(|g| g.len() == 3) && groups[0] != "0" {
        return groups.concat().parse().ok();
    }
    word.replace(',', ".").parse().ok()
}

// ---- Parole ----

/// Parola o segno di un testo, in minuscolo, con l'intervallo nel testo.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Word {
    pub text: String,
    pub range: Range<usize>,
}

/// Parole di un testo. Percorsi, versioni e parole col trattino restano intere (`orders.rs`,
/// `1.5`, `back-end`); gli apostrofi dividono (`l'ordine`, `don't`), come i numeri dall'unità
/// (`50ms`).
pub fn words(text: &str) -> Vec<Word> {
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let end_of = |i: usize| chars.get(i).map_or(text.len(), |(b, _)| *b);
    let wordy = |c: char| c.is_alphanumeric() || c == '_';
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i].1;
        let start = i;
        if wordy(c) {
            i += 1;
            while i < chars.len() {
                let (c, prev) = (chars[i].1, chars[i - 1].1);
                let next = chars.get(i + 1).map(|(_, c)| *c);
                let digits = text[chars[start].0..chars[i].0].chars().all(|c| c.is_ascii_digit() || matches!(c, '.' | ','));
                if wordy(c) {
                    // «50ms»: il numero finisce qui; «p95», «e2e» e «3d» no.
                    if digits && c.is_alphabetic() && is_glued_unit(&chars[i..]) {
                        break;
                    }
                    i += 1;
                } else if matches!(c, '.' | ',') && prev.is_ascii_digit() && digits && next.is_some_and(|n| n.is_ascii_digit()) {
                    i += 1;
                } else if matches!(c, '.' | '/' | '\\' | ':') && next.is_some_and(|n| n.is_alphanumeric() || n == '_') && !digits {
                    i += 1;
                } else if c == '-' && !digits && next.is_some_and(char::is_alphanumeric) {
                    i += 1;
                } else {
                    break;
                }
            }
        } else if matches!(c, '<' | '>') {
            i += 1;
            if chars.get(i).is_some_and(|(_, c)| *c == '=') {
                i += 1;
            }
        } else if matches!(c, '≤' | '≥' | '%' | '+' | '-' | '–' | '—') {
            i += 1;
        } else {
            i += 1;
            continue;
        }
        let range = chars[start].0..end_of(i);
        out.push(Word { text: text[range.clone()].to_lowercase(), range });
    }
    out
}

fn is_glued_unit(rest: &[(usize, char)]) -> bool {
    let word: String = rest.iter().map(|(_, c)| *c).take_while(|c| c.is_alphanumeric()).collect();
    matches!(word.to_lowercase().as_str(), "ms" | "s" | "sec" | "min" | "kb" | "mb" | "gb")
}

fn starts_with(tokens: &[Word], phrase: &str) -> bool {
    let mut at = 0;
    phrase.split(' ').all(|p| {
        at += 1;
        tokens.get(at - 1).is_some_and(|w| w.text == p)
    })
}

fn ends_with(tokens: &[Word], phrase: &str) -> bool {
    let len = phrase.split(' ').count();
    tokens.len() >= len && starts_with(&tokens[tokens.len() - len..], phrase)
}

/// Prima espressione dell'elenco presente nel testo: posizione e numero di parole.
pub fn find_phrase(tokens: &[Word], phrases: &[&str]) -> Option<(usize, usize)> {
    (0..tokens.len()).find_map(|at| {
        phrases
            .iter()
            .filter(|p| starts_with(&tokens[at..], p))
            .map(|p| (at, p.split(' ').count()))
            .max_by_key(|(_, len)| *len)
    })
}

/// Percorso o identificatore confrontabile: `.\src\Orders.rs` diventa `src/orders.rs`.
pub fn path_key(text: &str) -> String {
    let clean = text.trim().trim_matches('`').replace('\\', "/").to_lowercase();
    clean.strip_prefix("./").unwrap_or(&clean).trim_end_matches('/').to_string()
}

/// Lo stesso file o cartella, anche scritto più corto: `orders.rs` e `src/orders.rs`.
pub fn same_path(a: &str, b: &str) -> bool {
    let tail = |long: &str, short: &str| long.strip_suffix(short).is_some_and(|head| head.ends_with('/'));
    a == b || tail(a, b) || tail(b, a)
}

/// `inner` sta dentro la cartella `outer`.
pub fn inside(inner: &str, outer: &str) -> bool {
    inner.strip_prefix(outer).is_some_and(|rest| rest.starts_with('/'))
}

#[cfg(test)]
mod tests {
    use super::super::analyze::sample::*;
    use super::*;

    fn spans(text: &str) -> Vec<(String, f64, f64, String)> {
        spans_of(c(text))
    }

    fn spans_of(b: B) -> Vec<(String, f64, f64, String)> {
        bounds(&b.build())
            .into_iter()
            .map(|f| match f.claim {
                Claim::Span { min, max, .. } => (f.axis, min, max, f.shown),
                _ => unreachable!(),
            })
            .collect()
    }

    const INF: f64 = f64::INFINITY;

    #[test]
    fn words_keep_paths_and_split_units() {
        let text = |s: &str| words(s).into_iter().map(|w| w.text).collect::<Vec<_>>();
        assert_eq!(text("Apri src/orders.rs, l'ordine non è 1.5"), ["apri", "src/orders.rs", "l", "ordine", "non", "è", "1.5"]);
        assert_eq!(text("<= 50ms, 15-20 righe, back-end p95"), ["<=", "50", "ms", "15", "-", "20", "righe", "back-end", "p95"]);
        assert_eq!(text("Don't touch it."), ["don", "t", "touch", "it"]);
        for w in words("È già così: `àè` → 3°") {
            assert!(!w.text.is_empty() && w.range.start < w.range.end);
        }
    }

    #[test]
    fn numeric_bounds_in_italian() {
        for (text, axis, min, max, shown) in [
            ("Riassumi in massimo 3 righe", "righe", 0.0, 3.0, "massimo 3 righe"),
            ("Fai un riepilogo tra 15 e 20 righe", "righe", 15.0, 20.0, "tra 15 e 20 righe"),
            ("Scrivi 15-20 righe", "righe", 15.0, 20.0, "15-20 righe"),
            ("Riduci la latenza sotto i 50 ms", "tempo", 0.0, 50.0, "sotto i 50 ms"),
            ("Rispondi entro 2 secondi", "tempo", 0.0, 2000.0, "entro 2 secondi"),
            ("Scrivi almeno 500 parole", "parole", 500.0, INF, "almeno 500 parole"),
            ("Usa non più di 3 tentativi", "retry", 0.0, 3.0, "non più di 3 tentativi"),
            ("Resta in 5 punti", "punti", 5.0, 5.0, "in 5 punti"),
            ("Il file deve avere 1.000 righe al massimo", "righe", 0.0, 1000.0, "1.000 righe al massimo"),
            ("Rispondi in tre righe al massimo", "righe", 0.0, 3.0, "tre righe al massimo"),
            ("Lascia zero warning", "warning", 0.0, 0.0, "zero warning"),
        ] {
            assert_eq!(spans(text), [(axis.to_string(), min, max, shown.to_string())], "{text}");
        }
        assert!(spans("Aggiorna 3 righe").is_empty());
        assert!(spans("Porta Node a 22").is_empty());
    }

    #[test]
    fn numeric_bounds_in_english() {
        for (text, axis, min, max) in [
            ("Summarize in at most 3 lines", "righe", 0.0, 3.0),
            ("Keep it under 200 words", "parole", 0.0, 200.0),
            ("Write no more than 5 bullet points", "punti", 0.0, 5.0),
            ("Write at least 15 lines", "righe", 15.0, INF),
            ("Write between 15 and 20 lines", "righe", 15.0, 20.0),
            ("Answer within 2 seconds", "tempo", 0.0, 2000.0),
            ("Keep the bundle below 1.5MB", "dimensione", 0.0, 1536.0),
            ("Retry up to 3 attempts", "retry", 0.0, 3.0),
            ("Use 100 words or less", "parole", 0.0, 100.0),
        ] {
            let got = spans(text);
            assert_eq!(got.len(), 1, "{text}: {got:?}");
            assert_eq!((got[0].0.as_str(), got[0].1, got[0].2), (axis, min, max), "{text}");
        }
    }

    #[test]
    fn a_negation_flips_only_the_comparisons_it_reaches() {
        let max = spans_of(c("Non scrivere più di 50 righe").ban());
        assert_eq!((max[0].1, max[0].2), (0.0, 50.0));
        let max = spans_of(c("Do not write more than 50 lines").ban());
        assert_eq!((max[0].1, max[0].2), (0.0, 50.0));
        let max = spans_of(c("Non superare le 50 righe").ban());
        assert_eq!((max[0].1, max[0].2), (0.0, 50.0));
        let min = spans_of(c("Non scrivere meno di 10 righe").ban());
        assert_eq!((min[0].1, min[0].2), (10.0, INF));
    }

    #[test]
    fn a_number_inside_a_condition_is_not_a_bound() {
        let clause = c("Se il file supera oltre 500 righe, dividilo").cond(ConditionKind::If, "Se il file supera oltre 500 righe", false, &["file"]);
        assert!(spans_of(clause).is_empty());
    }

    #[test]
    fn facts_on_the_same_axis() {
        let one = |s: &str| Claim::One(s.into());
        let not = |s: &str| Claim::Not(s.into());
        let span = |min, max, cap| Claim::Span { min, max, cap };
        let hard = Some(Disagreement::Incompatible);
        assert_eq!(disagree(&one("18"), &one("22")), hard);
        assert_eq!(disagree(&one("18"), &one("18.2")), None);
        assert_eq!(disagree(&one("18"), &one("180")), hard);
        assert_eq!(disagree(&one("tokio"), &not("Tokio")), hard);
        assert_eq!(disagree(&one("tokio"), &not("async-std")), None);
        assert_eq!(disagree(&Claim::Nothing, &one("zod")), hard);
        assert_eq!(disagree(&one("16"), &span(18.0, INF, false)), hard);
        assert_eq!(disagree(&one("20.1"), &span(18.0, INF, false)), None);
        assert_eq!(disagree(&span(0.0, 3.0, true), &span(15.0, 20.0, false)), hard);
        assert_eq!(disagree(&span(0.0, 3.0, true), &span(0.0, 15.0, true)), Some(Disagreement::Caps));
        assert_eq!(disagree(&span(0.0, 10.0, true), &span(0.0, 15.0, true)), None);
    }

    #[test]
    fn task_modes() {
        let mode = |b: B| cards_of(&[b])[0].mode;
        let code = |b: B, t: &str| b.verb("modificare", Action::Mutate).ban().obj(t, "codice", &[], M, S);
        assert_eq!(mode(code(c("Non modificare il codice"), "il codice")), Mode::ReadOnly);
        assert_eq!(mode(c("Non modificare niente").verb("modificare", Action::Mutate).ban()), Mode::ReadOnly);
        assert_eq!(
            mode(c("Non modificare il codice dei test").verb("modificare", Action::Mutate).ban().obj("il codice dei test", "codice", &["test"], M, S)),
            Mode::Normal
        );
        let explain = |t: &str| c(t).verb("spiegare", Action::Inspect);
        assert_eq!(mode(explain("Spiegami solo dove sono i bug").only()), Mode::ReadOnly);
        assert_eq!(mode(explain("Spiegami i bug senza modificare il codice")), Mode::ReadOnly);
        assert_eq!(mode(explain("Spiegami i bug senza modificare il codice dei test")), Mode::Normal);
        assert_eq!(mode(c("Analizza solo orders.rs").verb("analizzare", Action::Inspect).only()), Mode::Normal);
        assert_eq!(mode(c("Only explain the bug").en().verb("explain", Action::Inspect).only()), Mode::ReadOnly);
        assert_eq!(mode(c("Restituisci il file completo riscritto").verb("restituire", Action::Emit)), Mode::FullRewrite);
        assert_eq!(mode(c("Return the full updated file").en().verb("return", Action::Emit)), Mode::FullRewrite);
        assert_eq!(mode(c("Riscrivi tutto il codice").verb("riscrivere", Action::Mutate)), Mode::FullRewrite);
        assert_eq!(mode(c("Restituisci il codice HTTP").verb("restituire", Action::Emit)), Mode::Normal);
    }

    #[test]
    fn keeping_a_quality_is_not_a_ban() {
        let stance = |b: B| cards_of(&[b])[0].stance;
        let keep = |t: &str| c(t).verb("mantenere", Action::Preserve);
        assert_eq!(stance(keep("Mantieni le API pubbliche").obj("le API pubbliche", "api", &["pubblico"], F, P)), Stance::Forbids(Action::Mutate));
        assert_eq!(stance(keep("Mantieni la firma invariata").obj("la firma", "firma", &[], F, S)), Stance::Forbids(Action::Mutate));
        assert_eq!(stance(keep("Mantieni i test verdi").obj("i test verdi", "test", &["verde"], M, P)), Stance::None);
        assert_eq!(stance(keep("Mantieni la API retrocompatibile").obj("la API", "api", &[], F, S)), Stance::None);
    }

    #[test]
    fn installing_declared_dependencies_adds_nothing() {
        let act = |b: B| cards_of(&[b])[0].stance;
        let install = |t: &str| c(t).verb("installare", Action::Add);
        assert_eq!(act(install("Installa le dipendenze").obj("le dipendenze", "dipendenza", &[], F, P)), Stance::Wants(Action::Run));
        assert_eq!(act(install("Installa la libreria zod").obj("la libreria zod", "libreria", &["zod"], F, S)), Stance::Wants(Action::Add));
        let zod = &cards_of(&[install("Installa zod").tech("zod")])[0];
        assert_eq!((zod.targets[0].key.as_str(), zod.targets[0].quals.as_slice()), ("dipendenza", &["zod".to_string()][..]));
    }

    #[test]
    fn hedges_are_not_conditions() {
        let limits = |t: &str, lemmas: &[&str]| cards_of(&[c(t).cond(ConditionKind::If, t, false, lemmas)])[0].limits.len();
        assert_eq!(limits("se serve per pulire il codice", &["servire", "codice"]), 0);
        assert_eq!(limits("if needed", &["need"]), 0);
        assert_eq!(limits("se i test passano", &["test", "passare"]), 1);
    }
}
