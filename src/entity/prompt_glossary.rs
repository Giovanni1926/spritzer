//! Indice momentaneo dei termini di una sessione, nella parte che serve all'hook
//! `UserPromptSubmit` di Claude Code (#172).
//!
//! Per `prompt_glue.rs` (#171) l'indice vive in memoria; per l'hook `prompt_glue.rs` lo
//! scrive in un file JSON per sessione (`%LOCALAPPDATA%\spritzer\glossary\<session_id>.json`,
//! il percorso lo dà `boundary::cli::hook::glossary_file`). Formato minimo:
//!
//! ```json
//! {
//!   "version": 1,
//!   "terms": [
//!     {
//!       "term": "pannello del consumo",
//!       "destinations": [{ "kind": "file", "target": "src/boundary/system/usage.rs" }],
//!       "count": 2,
//!       "origin": "prompt",
//!       "status": "confirmed"
//!     }
//!   ]
//! }
//! ```
//!
//! `kind` è `file`, `symbol`, `label` o `table`; `status` è `confirmed` o `probable`. Solo i
//! termini `confirmed` arrivano al prompt: quelli `probable` non si usano mai nell'hook.
//! `count` e `origin` sono facoltativi e restano nel modello per `prompt_glue.rs`.
//!
//! La normalizzazione dei termini unisce minuscole, articoli tolti e singolare/plurale (si
//! toglie la vocale finale delle parole di almeno 4 lettere: `pannello` e `pannelli` danno
//! `pannell`), così lo stesso termine scritto con o senza articolo, al singolare o al plurale,
//! si riconosce nel prompt.

use serde_json::{Value, json};

/// Versione del formato del file scritta e accettata.
pub const FILE_VERSION: u32 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Confirmed,
    Probable,
}

impl Status {
    fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "confirmed" => Some(Status::Confirmed),
            "probable" => Some(Status::Probable),
            _ => None,
        }
    }

    fn as_str(self) -> &'static str {
        match self {
            Status::Confirmed => "confirmed",
            Status::Probable => "probable",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DestKind {
    File,
    Symbol,
    Label,
    Table,
    Other,
}

impl DestKind {
    fn parse(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "file" => DestKind::File,
            "symbol" => DestKind::Symbol,
            "label" => DestKind::Label,
            "table" => DestKind::Table,
            _ => DestKind::Other,
        }
    }

    fn as_str(self) -> &'static str {
        match self {
            DestKind::File => "file",
            DestKind::Symbol => "symbol",
            DestKind::Label => "label",
            DestKind::Table => "table",
            DestKind::Other => "other",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Destination {
    pub kind: DestKind,
    pub target: String,
}

impl Destination {
    /// Testo mostrato all'agente: il percorso o il nome della destinazione.
    pub fn display(&self) -> &str {
        &self.target
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GlossaryEntry {
    pub term: String,
    pub destinations: Vec<Destination>,
    pub count: u32,
    pub origin: Option<String>,
    pub status: Status,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Glossary {
    pub version: u32,
    pub terms: Vec<GlossaryEntry>,
}

impl Glossary {
    /// Legge il file dell'indice. Un file malformato o di un'altra versione dà `None`; le voci
    /// incomplete (senza termine, stato o destinazione) si scartano una a una.
    pub fn from_json(text: &str) -> Option<Self> {
        let v: Value = serde_json::from_str(text).ok()?;
        Self::from_value(&v)
    }

    pub fn from_value(v: &Value) -> Option<Self> {
        let obj = v.as_object()?;
        let version = obj.get("version").and_then(Value::as_u64).unwrap_or(0) as u32;
        if version != FILE_VERSION {
            return None;
        }
        let mut terms = Vec::new();
        for item in obj.get("terms").and_then(Value::as_array).into_iter().flatten() {
            let Some(term) = item
                .get("term")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|t| !t.is_empty())
            else {
                continue;
            };
            // Senza stato esplicito la voce è probabile: non deve mai arrivare all'hook.
            let status = Status::parse(item.get("status").and_then(Value::as_str).unwrap_or_default())
                .unwrap_or(Status::Probable);
            let destinations: Vec<Destination> = item
                .get("destinations")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(|d| {
                    let o = d.as_object()?;
                    let target = o.get("target").and_then(Value::as_str)?.trim();
                    if target.is_empty() {
                        return None;
                    }
                    let kind = DestKind::parse(o.get("kind").and_then(Value::as_str).unwrap_or_default());
                    Some(Destination { kind, target: target.to_string() })
                })
                .collect();
            if destinations.is_empty() {
                continue;
            }
            terms.push(GlossaryEntry {
                term: term.to_string(),
                destinations,
                count: item.get("count").and_then(Value::as_u64).unwrap_or(0).min(u32::MAX as u64) as u32,
                origin: item.get("origin").and_then(Value::as_str).map(str::to_string),
                status,
            });
        }
        Some(Glossary { version, terms })
    }

    /// Serializza nel formato minimo del file (lo usa `prompt_glue.rs` per scriverlo).
    pub fn to_value(&self) -> Value {
        let terms: Vec<Value> = self
            .terms
            .iter()
            .map(|e| {
                let destinations: Vec<Value> = e
                    .destinations
                    .iter()
                    .map(|d| json!({ "kind": d.kind.as_str(), "target": d.target }))
                    .collect();
                let mut o = json!({
                    "term": e.term,
                    "destinations": destinations,
                    "count": e.count,
                    "status": e.status.as_str(),
                });
                if let Some(origin) = &e.origin {
                    o["origin"] = json!(origin);
                }
                o
            })
            .collect();
        json!({ "version": FILE_VERSION, "terms": terms })
    }

    pub fn to_json(&self) -> String {
        self.to_value().to_string()
    }
}

/// Articoli e preposizioni articolate (senza l'apostrofo, che il tokenizzatore separa).
const ARTICLES: &[&str] = &[
    "il", "lo", "la", "i", "gli", "le", "l", "un", "uno", "una", "del", "dello", "della", "dei",
    "degli", "delle", "dell", "al", "allo", "alla", "ai", "agli", "alle", "all", "dal", "dallo",
    "dalla", "dai", "dagli", "dalle", "dall", "nel", "nello", "nella", "nei", "negli", "nelle",
    "nell", "sul", "sullo", "sulla", "sui", "sugli", "sulle", "sull", "col", "coi", "collo",
    "colla",
];

fn is_article(token: &str) -> bool {
    ARTICLES.contains(&token)
}

/// Riduce una parola al singolare/plurale comune togliendo la vocale finale (o `i` -> `o`
/// per le parole di 3 lettere come `uso`/`usi`).
fn stem_token(token: &str) -> String {
    let chars: Vec<char> = token.chars().collect();
    if chars.len() < 3 {
        return token.to_string();
    }
    let last = *chars.last().unwrap();
    if chars.len() == 3 {
        if last == 'i' {
            let mut s: String = chars[..2].iter().collect();
            s.push('o');
            return s;
        }
        return token.to_string();
    }
    if matches!(last, 'a' | 'e' | 'i' | 'o') {
        chars[..chars.len() - 1].iter().collect()
    } else {
        token.to_string()
    }
}

/// Minuscole, solo lettere e cifre, articoli tolti, singolare e plurale uniti.
pub fn tokenize(text: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut cur = String::new();
    for ch in text.to_lowercase().chars() {
        if ch.is_alphanumeric() {
            cur.push(ch);
        } else if !cur.is_empty() {
            tokens.push(std::mem::take(&mut cur));
        }
    }
    if !cur.is_empty() {
        tokens.push(cur);
    }
    tokens
        .into_iter()
        .filter(|t| !is_article(t))
        .map(|t| stem_token(&t))
        .filter(|t| !t.is_empty())
        .collect()
}

/// Termine normalizzato, parole separate da uno spazio.
pub fn normalize(term: &str) -> String {
    tokenize(term).join(" ")
}

fn contains_window(haystack: &[String], needle: &[String]) -> bool {
    if needle.is_empty() || needle.len() > haystack.len() {
        return false;
    }
    haystack.windows(needle.len()).any(|w| w == needle)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TermMatch {
    pub term: String,
    pub destinations: Vec<Destination>,
}

/// Termini confermati dell'indice che compaiono nel prompt (articoli e plurali compresi).
/// I termini probabili non si restituiscono mai.
pub fn match_prompt(prompt: &str, glossary: &Glossary) -> Vec<TermMatch> {
    let prompt_tokens = tokenize(prompt);
    if prompt_tokens.is_empty() {
        return Vec::new();
    }
    let mut out: Vec<TermMatch> = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    for entry in &glossary.terms {
        if entry.status != Status::Confirmed {
            continue;
        }
        let key = normalize(&entry.term);
        if key.is_empty() || seen.contains(&key) {
            continue;
        }
        let tokens = tokenize(&entry.term);
        if !contains_window(&prompt_tokens, &tokens) {
            continue;
        }
        seen.push(key);
        out.push(TermMatch { term: entry.term.clone(), destinations: entry.destinations.clone() });
    }
    out
}

/// Testo da mettere in `additionalContext`, o `None` se il prompt non cita termini confermati.
pub fn context_text(matches: &[TermMatch]) -> Option<String> {
    if matches.is_empty() {
        return None;
    }
    let mut lines = vec!["Termini confermati in questa sessione (indice dei termini di Spritzer):".to_string()];
    for m in matches {
        let dests: Vec<&str> = m.destinations.iter().map(Destination::display).collect();
        lines.push(format!("- \"{}\" in questa sessione è {}", m.term, dests.join(", ")));
    }
    Some(lines.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(term: &str, target: &str, status: Status) -> GlossaryEntry {
        GlossaryEntry {
            term: term.into(),
            destinations: vec![Destination { kind: DestKind::File, target: target.into() }],
            count: 1,
            origin: Some("prompt".into()),
            status,
        }
    }

    #[test]
    fn normalization_drops_case_articles_and_number() {
        assert_eq!(normalize("Pannello del Consumo"), normalize("i pannelli dei consumi"));
        assert_eq!(normalize("pannello del consumo"), "pannell consum");
        assert_eq!(normalize("l'usage_panel"), normalize("usage panel"));
        assert_eq!(normalize("Il file"), normalize("i file"));
        assert_eq!(normalize("  ...  "), "");
    }

    #[test]
    fn matches_confirmed_terms_ignoring_articles_and_plurals() {
        let g = Glossary {
            version: FILE_VERSION,
            terms: vec![
                entry("pannello del consumo", "src/boundary/system/usage.rs", Status::Confirmed),
                entry("consumo", "src/boundary/ui/usage_panel.rs", Status::Probable),
                entry("tavolo", "users", Status::Confirmed),
            ],
        };
        let m = match_prompt("Sistema il pannello del consumo", &g);
        assert_eq!(m.len(), 1);
        assert_eq!(m[0].term, "pannello del consumo");
        assert_eq!(m[0].destinations[0].target, "src/boundary/system/usage.rs");

        // Plurale del termine e articolo diverso.
        let m = match_prompt("I pannelli dei consumi non si aggiornano", &g);
        assert_eq!(m.len(), 1);

        // Il termine probabile non compare mai, anche se scritto uguale.
        let m = match_prompt("il consumo è sbagliato", &g);
        assert!(m.is_empty());

        // Parola solo parzialmente uguale: niente falso positivo.
        let m = match_prompt("consumatore e pannellatura", &g);
        assert!(m.is_empty());
    }

    #[test]
    fn repeated_term_is_reported_once_and_empty_prompt_is_ignored() {
        let g = Glossary {
            version: FILE_VERSION,
            terms: vec![
                entry("pannello del consumo", "a.rs", Status::Confirmed),
                entry("pannello del consumo", "b.rs", Status::Confirmed),
            ],
        };
        assert_eq!(match_prompt("pannello del consumo", &g).len(), 1);
        assert!(match_prompt("", &g).is_empty());
        assert!(match_prompt("   !!!", &g).is_empty());
    }

    #[test]
    fn parses_only_complete_entries_and_requires_current_version() {
        let text = r#"{
            "version": 1,
            "terms": [
                { "term": "pannello del consumo", "status": "confirmed",
                  "destinations": [{"kind":"file","target":"src/boundary/system/usage.rs"}] },
                { "term": "senza stato", "destinations": [{"kind":"file","target":"x.rs"}] },
                { "term": "senza destinazione", "status": "confirmed", "destinations": [] },
                { "term": "  ", "status": "confirmed", "destinations": [{"kind":"file","target":"y.rs"}] },
                { "term": "simbolo", "status": "probable", "count": 3, "origin": "prompt",
                  "destinations": [{"kind":"symbol","target":"usage::draw"}] }
            ]
        }"#;
        let g = Glossary::from_json(text).unwrap();
        assert_eq!(g.version, 1);
        assert_eq!(g.terms.len(), 3);
        assert_eq!(g.terms[0].status, Status::Confirmed);
        assert_eq!(g.terms[0].destinations[0].kind, DestKind::File);
        // Stato assente -> probabile, mai usato dall'hook.
        assert_eq!(g.terms[1].term, "senza stato");
        assert_eq!(g.terms[1].status, Status::Probable);
        assert_eq!(g.terms[2].term, "simbolo");
        assert_eq!(g.terms[2].status, Status::Probable);
        assert_eq!(g.terms[2].destinations[0].kind, DestKind::Symbol);
        assert_eq!(g.terms[2].count, 3);

        assert!(Glossary::from_json(r#"{"version":2,"terms":[]}"#).is_none());
        assert!(Glossary::from_json("non json").is_none());
        assert!(Glossary::from_json("[]").is_none());
    }

    #[test]
    fn serialization_roundtrip() {
        let g = Glossary {
            version: FILE_VERSION,
            terms: vec![entry("pannello del consumo", "src/boundary/system/usage.rs", Status::Confirmed)],
        };
        let text = g.to_json();
        assert_eq!(Glossary::from_json(&text).unwrap(), g);
    }

    #[test]
    fn context_text_lists_term_and_destination() {
        let g = Glossary {
            version: FILE_VERSION,
            terms: vec![entry("pannello del consumo", "src/boundary/system/usage.rs", Status::Confirmed)],
        };
        let m = match_prompt("sistema il pannello del consumo", &g);
        let text = context_text(&m).unwrap();
        assert!(text.contains("pannello del consumo"));
        assert!(text.contains("src/boundary/system/usage.rs"));
        assert!(text.contains("in questa sessione è"));
        assert_eq!(context_text(&[]), None);
    }
}
