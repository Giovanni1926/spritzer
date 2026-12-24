//! Su quali parti del progetto si può lavorare: «tocca solo il CSS», «il backend non va toccato».
//!
//! Una richiesta di cambiare un componente è una richiesta sul frontend, anche se non lo dice.

use std::sync::OnceLock;

use super::super::cards::{canon, Claim, Fact, Policy};
use super::super::{Action, ClauseKind, Force};
use super::pattern::Phrases;
use super::scene::Scene;
use super::Reading;

/// Una parte del progetto: il suo nome quando si parla di tutta, e quello che ci sta dentro.
struct Layer {
    axis: &'static str,
    /// «Il backend», «lo schema del database».
    whole: &'static str,
    /// Nomi delle cose che ne fanno parte, in forma stabile.
    parts: &'static [&'static str],
}

const LAYERS: &[Layer] = &[
    Layer {
        axis: "stile",
        whole: "css | scss | stile/stili/styles/styling/style | stylesheet/stylesheets | foglio/fogli di stile",
        parts: &["css", "scss", "stylesheet", "tailwind", "colore", "margine", "sfondo", "bordo", "carattere", "spaziatura", "padding", "ombra", "shadow"],
    },
    Layer {
        axis: "frontend",
        whole: "frontend | front-end | front end | client side | lato client | interfaccia | ui",
        parts: &["componente", "bottone", "schermata", "modale", "layout", "react", "vue", "angular", "svelte", "tooltip", "suggerimento", "hook", "menu", "icona", "intestazione", "laterale", "sidebar", "navbar", "html", "jsx", "css", "form", "animazione", "tema", "piede", "cruscotto", "frontend", "scheda", "striscia"],
    },
    Layer {
        axis: "backend",
        whole: "backend | back-end | back end | server side | server-side | lato server | api | codice server | server code",
        parts: &["endpoint", "api", "controller", "middleware", "route", "rotta", "handler", "backend", "repository", "resolver", "microservizio", "microservice", "dto"],
    },
    Layer {
        axis: "database",
        whole: "database/databases | db | base dati | schema/schemi | database schema | modello dati | data model",
        parts: &["colonna", "migrazione", "indice", "tabella", "vincolo", "trigger", "schema", "database", "partizione", "sequence", "vista"],
    },
    Layer { axis: "test", whole: "test/tests | suite | file/codice di test | test files/code", parts: &["test", "spec", "fixture", "mock"] },
    Layer {
        axis: "documentazione",
        whole: "documentazione | documentation | docs | readme | readme.md | commenti | comments",
        parts: &["documentazione", "readme", "readme.md", "docs", "changelog", "wiki", "guida"],
    },
    Layer {
        axis: "infrastruttura",
        whole: "infrastruttura | infrastructure | pipeline | ci | workflow/workflows | dockerfile/dockerfiles | configurazione .. server/build? | build config/configuration",
        parts: &["dockerfile", "pipeline", "workflow", "terraform", "helm", "docker-compose", "compose", "docker-compose.yml", "nginx", "kubernetes", "infrastruttura", "deployment"],
    },
    Layer {
        axis: "codice",
        whole: "codice di/in produzione | production code | codice applicativo/sorgente/esistente? | application/source code | implementazione | implementation | logica applicativa | business logic | logica di business",
        parts: &["funzione", "metodo", "classe", "servizio", "componente", "endpoint", "controller", "modulo", "algoritmo", "middleware", "hook", "handler", "logica"],
    },
];

const CHANGE_WORDS: &str = "tocca* | modific* | cambi* | touch* | modify/modifying/modified | change/changes/changing/changed | edit/edits/editing | alter/altering | lavora/lavorare | work/working | intervieni/intervenire/interventi | aggiorn* | update/updates";

struct Tables {
    whole: Phrases<usize>,
    change: Phrases<()>,
    /// Il perimetro detto senza un «solo» né un «non».
    kept: Phrases<bool>,
}

fn tables() -> &'static Tables {
    static TABLES: OnceLock<Tables> = OnceLock::new();
    TABLES.get_or_init(|| Tables {
        whole: Phrases::new(LAYERS.iter().enumerate().map(|(i, l)| (l.whole, i))),
        change: Phrases::new([(CHANGE_WORDS, ())]),
        kept: Phrases::new([
            ("limit*/restrict/confine/stay/resta/rimani/keep/tieni/concentra*/focus .. a/al/alla/alle/ai/to/within/in/sul/sulla/nel/on? | non uscire da/dal/dalla", true),
            ("off limits/off-limits | off-limits | fuori/out .. perimetro/scope/discussione/ambito | congelat*/frozen/bloccat*/locked | lascia*/leave .. stare/alone/com/come/as | intoccabil* | untouched | hands off | giù le mani", false),
        ]),
    })
}

fn put(out: &mut Vec<Fact>, layer: usize, yes: bool, fact: &Fact) {
    let claim = Claim::One(if yes { "sì" } else { "no" }.into());
    out.push(Fact { axis: format!("perimetro:{}", LAYERS[layer].axis), claim, ..fact.clone() });
}

pub(super) fn read(r: &Reading, scene: &Scene, out: &mut Vec<Fact>) {
    if r.clause.kind == ClauseKind::Question {
        return;
    }
    let t = tables();
    let action = r.clause.verb.as_ref().map(|v| v.action);
    let verb = r.clause.verb.as_ref().map_or("", |v| v.lemma.as_str());
    let wholes: Vec<_> = t.whole.find(r.words, |x, y| x == y).into_iter().filter(|(s, _)| r.free(s)).collect();
    // «Non verificato a mano nell'interfaccia» racconta, non vieta.
    if r.has_stem(&["verificat", "provat", "testat", "controllat", "verified", "tested", "checked"]) {
        return;
    }
    let speaks = !t.change.find(r.words, |_, _| true).is_empty();
    let kept = t.kept.find(r.words, |_, _| true).first().map(|(_, k)| **k);
    // «Solo frontend», «non toccare il database», «il backend è off limits».
    for (span, layer) in &wholes {
        let fact = Fact { policy: Policy::Work, ..Fact::new("", Claim::Nothing, r.range(span), r.quote(span)) };
        let negated = r.negated(span) || r.clause.negated;
        // «I test esistenti»: quelli nuovi si scrivono.
        let narrowed = is_narrowed(r, scene, span, **layer) || r.has(&["esistenti", "esistente", "existing", "vecchi", "vecchie", "old", "attuali", "current"]);
        let verbless = r.clause.verb.is_none();
        if (negated && (speaks || verbless && r.words.len() <= 6) || kept == Some(false) && !negated) && !narrowed && !r.waived() {
            put(out, **layer, false, &fact);
            // Chi non può toccare il frontend non può toccare neanche il CSS.
            if LAYERS[**layer].axis == "frontend" {
                put(out, 0, false, &fact);
            }
            return;
        }
        let only = r.only(span) && (speaks || verbless) || kept == Some(true);
        if only && !negated && !narrowed {
            let inside = |i: usize| wholes.iter().any(|(_, l)| **l == i) || LAYERS[i].axis == "stile" && wholes.iter().any(|(_, l)| LAYERS[**l].axis == "frontend");
            for i in (0..LAYERS.len()).filter(|i| !inside(*i)) {
                // Il codice è tutto quello che non è prova o documentazione.
                let code = LAYERS[i].axis == "codice";
                if code && !wholes.iter().all(|(_, l)| matches!(LAYERS[**l].axis, "test" | "documentazione" | "stile" | "infrastruttura")) {
                    continue;
                }
                put(out, i, false, &fact);
            }
            return;
        }
    }
    changes(r, scene, action, verb, out);
}

/// «Lo schema della tabella utenti», «il CSS del login»: è una cosa, non tutta la parte.
fn is_narrowed(r: &Reading, scene: &Scene, span: &std::ops::Range<usize>, layer: usize) -> bool {
    let at = r.range(span);
    let others = scene.things.iter().filter(|t| !(t.range.start < at.end && at.start < t.range.end) && !t.range.is_empty());
    let of = |k: &str| LAYERS.iter().any(|l| l.axis == k) || LAYERS[layer].parts.contains(&k) || matches!(k, "codice" | "file" | "progetto" | "modifica" | "change" | "lato" | "logica" | "produzione" | "production" | "perimetro" | "scope" | "limit" | "parte" | "part" | "discussione");
    others.into_iter().any(|t| !of(&t.key))
}

/// Una richiesta di cambiare qualcosa dice da sola in che parte si lavora.
fn changes(r: &Reading, scene: &Scene, action: Option<Action>, verb: &str, out: &mut Vec<Fact>) {
    let writes = matches!(verb, "scrivere" | "creare" | "write" | "create" | "implementare" | "implement" | "rinominare" | "rename" | "refactor" | "rifattorizzare" | "estrarre" | "extract");
    if r.clause.negated || r.clause.force == Force::Ban || !r.request || !(writes || matches!(action, Some(Action::Add | Action::Mutate | Action::Remove))) {
        return;
    }
    // Il primo nome dopo il verbo è quello che cambia: «aggiungi i test per l'endpoint».
    let Some(group) = scene.changed() else { return };
    let base = r.clause.range.start;
    let last = |t: &super::scene::Thing| r.words.iter().position(|w| base + w.range.start == t.range.start);
    let Some(head) = group.iter().find_map(|t| LAYERS.iter().any(|l| l.parts.contains(&t.key.as_str())).then_some(*t)).or(group.first().copied()) else { return };
    let Some(at) = last(head) else { return };
    let fact = Fact { policy: Policy::Work, implied: true, ..Fact::new("", Claim::Nothing, r.range(&(at..at + 1)), r.quote(&(at..at + 1))) };
    let tested = group.iter().any(|t| matches!(t.key.as_str(), "test" | "spec" | "fixture"));
    // «Aggiungi un ritardo in PaymentService», «un log nel controller»: conta anche dove.
    if !tested && !LAYERS.iter().any(|l| matches!(l.axis, "documentazione" | "test") && l.parts.contains(&head.key.as_str())) {
        let place = scene.things.iter().filter(|t| t.role == super::scene::Role::Place && !t.range.is_empty()).find_map(|t| last(t).map(|at| (t, at)));
        if let Some((t, at)) = place {
            let fact = Fact { range: r.range(&(at..at + 1)), shown: r.quote(&(at..at + 1)), ..fact.clone() };
            for (i, layer) in LAYERS.iter().enumerate() {
                let inside = layer.parts.contains(&t.key.as_str()) || layer.axis == "codice" && is_identifier(&fact.shown);
                if inside && !is_ambiguous(r, layer.axis, &t.key) {
                    put(out, i, true, &fact);
                }
            }
        }
    }
    for (i, layer) in LAYERS.iter().enumerate() {
        let named = layer.parts.contains(&head.key.as_str());
        // `discount_test.py` è un test.
        if layer.axis == "test" && !named {
            let text = r.text(at).to_lowercase();
            if text.contains('.') && (text.contains("test") || text.contains("spec.")) {
                put(out, i, true, &fact);
                return;
            }
        }
        // `PaymentService`, `parseDate()`: codice, se non è un test.
        let identifier = layer.axis == "codice" && is_identifier(&r.quote(&(at..at + 1)));
        if (named || identifier) && (!tested || layer.axis == "test") && !is_ambiguous(r, layer.axis, &head.key) {
            put(out, i, true, &fact);
        }
    }
}

fn is_identifier(text: &str) -> bool {
    let lower = text.to_lowercase();
    let camel = text.chars().zip(text.chars().skip(1)).any(|(a, b)| a.is_lowercase() && b.is_uppercase());
    (camel || text.contains('_') || text.ends_with("()")) && !lower.contains("test") && !lower.contains("spec") && !text.contains(['/', '.'])
}

/// «Tabella» e «colonna» sono anche cose che si vedono in una pagina.
fn is_ambiguous(r: &Reading, layer: &str, key: &str) -> bool {
    let data = ["database", "db", "sql", "migrazione", "migration", "postgres", "mysql", "chiave", "foreign", "varchar", "integer", "nullable", "indice", "index", "schema"];
    match (layer, key) {
        ("database", "tabella" | "colonna" | "vista" | "trigger") => !r.words.iter().any(|w| data.contains(&canon(&w.text)) || w.text.contains('_') || data.contains(&w.text.as_str())),
        ("frontend", "scheda" | "tema" | "menu" | "form") => r.has(&["database", "db", "api"]),
        _ => false,
    }
}
