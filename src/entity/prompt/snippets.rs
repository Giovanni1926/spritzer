//! Libreria di prompt riutilizzabili nella finestra del prompt: ognuno ha un nome unico e un
//! testo nel quale si possono mettere segnaposto `{{nome}}`, compilati al momento dell'inserimento.
//! La libreria appartiene al workspace e si salva su disco in un file per workspace
//! (`src/boundary/system/snippets.rs`).
//!
//! Qui la logica è pura (niente disco, niente UI): nomi, testi, segnaposto, ricerca, compilazione.

use crate::entity::prompt::variables::{self, Variable};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::ops::Range;

/// Versione del formato scritto da questa versione di spritzer.
pub const VERSION: u64 = 1;

/// Lunghezza massima del nome di uno snippet (caratteri).
pub const NAME_MAX: usize = 60;

/// Lunghezza massima del testo di uno snippet (caratteri).
pub const TEXT_MAX: usize = 16_000;

/// Lunghezza massima del nome di un segnaposto (caratteri, spazi esterni esclusi).
pub const PLACEHOLDER_NAME_MAX: usize = 40;

/// Nome non accettabile per uno snippet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NameError {
    /// Vuoto (o solo spazi).
    Empty,
    /// Esiste già uno snippet con questo nome (senza distinguere maiuscole e minuscole).
    Exists,
}

impl std::fmt::Display for NameError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            NameError::Empty => f.write_str("nome vuoto"),
            NameError::Exists => f.write_str("nome già usato"),
        }
    }
}

impl std::error::Error for NameError {}

/// Segnaposto non valido nel testo.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PlaceholderError {
    /// `{{` senza il `}}` di chiusura. `start` è la posizione in byte dell'apertura.
    Unclosed { start: usize },
    /// `{{}}` (o solo spazi dentro). Posizioni in byte dell'intero segnaposto.
    EmptyName { start: usize, end: usize },
    /// Nome con caratteri non ammessi o troppo lungo.
    InvalidName { start: usize, end: usize, name: String },
}

impl std::fmt::Display for PlaceholderError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PlaceholderError::Unclosed { start } => write!(f, "segnaposto senza chiusura a {start}"),
            PlaceholderError::EmptyName { .. } => f.write_str("segnaposto senza nome"),
            PlaceholderError::InvalidName { name, .. } => write!(f, "nome di segnaposto non valido: {name}"),
        }
    }
}

impl std::error::Error for PlaceholderError {}

/// Una libreria o un testo non accettabili.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SnippetError {
    Name(NameError),
    /// Testo vuoto o fatto solo di spazi.
    EmptyText,
    /// Testo oltre [`TEXT_MAX`] caratteri.
    TextTooLong,
    Placeholder(PlaceholderError),
}

impl From<NameError> for SnippetError {
    fn from(e: NameError) -> Self {
        SnippetError::Name(e)
    }
}

impl From<PlaceholderError> for SnippetError {
    fn from(e: PlaceholderError) -> Self {
        SnippetError::Placeholder(e)
    }
}

impl std::fmt::Display for SnippetError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SnippetError::Name(e) => e.fmt(f),
            SnippetError::EmptyText => f.write_str("testo dello snippet vuoto"),
            SnippetError::TextTooLong => write!(f, "testo dello snippet oltre {TEXT_MAX} caratteri"),
            SnippetError::Placeholder(e) => e.fmt(f),
        }
    }
}

impl std::error::Error for SnippetError {}

/// Un segnaposto trovato nel testo: nome e posizione in byte dell'intero `{{nome}}`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Placeholder {
    pub name: String,
    pub start: usize,
    pub end: usize,
}

/// Nome ripulito: su una riga, spazi compressi, al più [`NAME_MAX`] caratteri.
pub fn clean_name(name: &str) -> Result<String, NameError> {
    let one: String = name.split_whitespace().collect::<Vec<_>>().join(" ");
    if one.is_empty() {
        return Err(NameError::Empty);
    }
    Ok(one.chars().take(NAME_MAX).collect())
}

fn valid_placeholder_name(name: &str) -> bool {
    !name.is_empty()
        && name.chars().count() <= PLACEHOLDER_NAME_MAX
        && name.chars().all(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '.'))
}

/// Tutti i segnaposto `{{nome}}` del testo, in ordine di comparsa. Errori sul primo segnaposto
/// malformato: `{{` senza `}}`, nome vuoto o con caratteri diversi da lettere, cifre, `_`, `-`,
/// `.`. Le graffe singole e i `}}` senza apertura sono testo normale.
pub fn placeholders(text: &str) -> Result<Vec<Placeholder>, PlaceholderError> {
    let mut out = Vec::new();
    let mut i = 0;
    while let Some(rel) = text[i..].find("{{") {
        let start = i + rel;
        let after = start + 2;
        let Some(close_rel) = text[after..].find("}}") else {
            return Err(PlaceholderError::Unclosed { start });
        };
        let end = after + close_rel + 2;
        let name = text[after..after + close_rel].trim();
        if name.is_empty() {
            return Err(PlaceholderError::EmptyName { start, end });
        }
        if !valid_placeholder_name(name) {
            return Err(PlaceholderError::InvalidName { start, end, name: name.to_string() });
        }
        out.push(Placeholder { name: name.to_string(), start, end });
        i = end;
    }
    Ok(out)
}

/// Nomi distinti dei segnaposto del testo, nell'ordine in cui compaiono: sono i campi del modulo
/// di compilazione prima dell'inserimento.
pub fn placeholder_names(text: &str) -> Result<Vec<String>, PlaceholderError> {
    let mut names: Vec<String> = Vec::new();
    for p in placeholders(text)? {
        if !names.iter().any(|n| n == &p.name) {
            names.push(p.name);
        }
    }
    Ok(names)
}

/// Errore di compilazione di un testo con segnaposto.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FillError {
    /// Il testo contiene un segnaposto malformato.
    Placeholder(PlaceholderError),
    /// Mancano i valori di questi segnaposto (nomi distinti, in ordine di comparsa).
    Missing(Vec<String>),
}

impl From<PlaceholderError> for FillError {
    fn from(e: PlaceholderError) -> Self {
        FillError::Placeholder(e)
    }
}

impl std::fmt::Display for FillError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            FillError::Placeholder(e) => e.fmt(f),
            FillError::Missing(names) => write!(f, "valori mancanti per: {}", names.join(", ")),
        }
    }
}

impl std::error::Error for FillError {}

/// Compila i segnaposto `{{nome}}` del testo con i valori dati (chiave = nome, esatto). Ogni
/// segnaposto diventa il proprio valore, senza espansioni successive; un valore vuoto è valido.
/// Restituisce errore se il testo ha un segnaposto malformato o se manca il valore di almeno un
/// segnaposto.
pub fn fill(text: &str, values: &BTreeMap<String, String>) -> Result<String, FillError> {
    let found = placeholders(text)?;
    let mut missing: Vec<String> = Vec::new();
    for p in &found {
        if !values.contains_key(&p.name) && !missing.iter().any(|n| n == &p.name) {
            missing.push(p.name.clone());
        }
    }
    if !missing.is_empty() {
        return Err(FillError::Missing(missing));
    }
    let mut out = String::with_capacity(text.len());
    let mut last = 0;
    for p in &found {
        out.push_str(&text[last..p.start]);
        out.push_str(&values[&p.name]);
        last = p.end;
    }
    out.push_str(&text[last..]);
    Ok(out)
}

/// Segnaposto da chiedere nel modulo prima dell'inserimento: quelli del testo, senza le
/// variabili dinamiche (`{{file}}`, `{{branch}}`, …), che si espandono da sé nel «Dopo».
pub fn fields(text: &str) -> Result<Vec<String>, PlaceholderError> {
    let mut names = placeholder_names(text)?;
    names.retain(|n| Variable::from_name(n).is_none());
    Ok(names)
}

/// Testo da inserire: ogni segnaposto con un valore non vuoto lo prende; gli altri, e le variabili
/// dinamiche, restano scritti nella forma `{{nome}}` (senza spazi interni, così si riconoscono).
pub fn compose(text: &str, values: &BTreeMap<String, String>) -> Result<String, PlaceholderError> {
    let mut out = String::with_capacity(text.len());
    let mut last = 0;
    for p in placeholders(text)? {
        out.push_str(&text[last..p.start]);
        match values.get(&p.name).filter(|v| !v.is_empty() && Variable::from_name(&p.name).is_none()) {
            Some(value) => out.push_str(value),
            None => out.push_str(&variables::token(&p.name)),
        }
        last = p.end;
    }
    out.push_str(&text[last..]);
    Ok(out)
}

/// Intervalli dei segnaposto ancora da compilare in un testo qualsiasi (per evidenziarli): le
/// graffe malformate si saltano invece di dare errore, le variabili dinamiche non contano.
pub fn unfilled(text: &str) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    let mut i = 0;
    while let Some(rel) = text[i..].find("{{") {
        let start = i + rel;
        let Some(close) = text[start + 2..].find("}}") else { break };
        let end = start + 2 + close + 2;
        let name = text[start + 2..start + 2 + close].trim();
        if valid_placeholder_name(name) {
            if Variable::from_name(name).is_none() {
                out.push(start..end);
            }
            i = end;
        } else {
            i = start + 1;
        }
    }
    out
}

/// Controlla che il testo di uno snippet sia accettabile: non vuoto, entro [`TEXT_MAX`]
/// caratteri, con segnaposto validi.
pub fn validate_text(text: &str) -> Result<(), SnippetError> {
    if text.trim().is_empty() {
        return Err(SnippetError::EmptyText);
    }
    if text.chars().count() > TEXT_MAX {
        return Err(SnippetError::TextTooLong);
    }
    placeholders(text)?;
    Ok(())
}

/// Uno snippet salvato: nome univoco nella libreria e testo (compresa l'eventuale formattazione).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Snippet {
    pub name: String,
    pub text: String,
}

impl Snippet {
    /// Segnaposto del testo (vedi [`placeholders`]).
    pub fn placeholders(&self) -> Result<Vec<Placeholder>, PlaceholderError> {
        placeholders(&self.text)
    }

    /// Testo compilato con `values` (vedi [`fill`]).
    pub fn fill(&self, values: &BTreeMap<String, String>) -> Result<String, FillError> {
        fill(&self.text, values)
    }
}

/// Libreria di snippet di un workspace, nell'ordine di inserimento.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SnippetLibrary {
    pub v: u64,
    pub snippets: Vec<Snippet>,
}

impl SnippetLibrary {
    pub fn new() -> Self {
        Self { v: VERSION, snippets: Vec::new() }
    }

    pub fn is_empty(&self) -> bool {
        self.snippets.is_empty()
    }

    /// Indice dello snippet con questo nome (senza distinguere maiuscole e minuscole).
    pub fn find(&self, name: &str) -> Option<usize> {
        let n = name.trim().to_lowercase();
        self.snippets.iter().position(|s| s.name.to_lowercase() == n)
    }

    /// Snippet con questo nome.
    pub fn get(&self, name: &str) -> Option<&Snippet> {
        self.find(name).map(|i| &self.snippets[i])
    }

    /// Nuovo snippet in fondo. Rifiuta nome vuoto o già usato (senza distinguere maiuscole e
    /// minuscole) e testo non valido.
    pub fn create(&mut self, name: &str, text: &str) -> Result<usize, SnippetError> {
        let name = clean_name(name)?;
        if self.find(&name).is_some() {
            return Err(NameError::Exists.into());
        }
        validate_text(text)?;
        self.snippets.push(Snippet { name, text: text.to_string() });
        Ok(self.snippets.len() - 1)
    }

    /// Modifica lo snippet `old_name`: nuovo nome e nuovo testo. `Ok(false)` se `old_name` non
    /// esiste. Il nome può restare lo stesso (anche cambiando solo maiuscole e minuscole), ma non
    /// diventare quello di un altro snippet. In caso di errore lo snippet resta com'era.
    pub fn edit(&mut self, old_name: &str, new_name: &str, text: &str) -> Result<bool, SnippetError> {
        let name = clean_name(new_name)?;
        let Some(i) = self.find(old_name) else { return Ok(false) };
        if self.find(&name).is_some_and(|j| j != i) {
            return Err(NameError::Exists.into());
        }
        validate_text(text)?;
        self.snippets[i] = Snippet { name, text: text.to_string() };
        Ok(true)
    }

    /// Elimina lo snippet con questo nome. `true` se esisteva.
    pub fn remove(&mut self, name: &str) -> bool {
        let Some(i) = self.find(name) else { return false };
        self.snippets.remove(i);
        true
    }

    /// Indici degli snippet che contengono tutte le parole della ricerca (senza distinguere
    /// maiuscole e minuscole), ognuna nel nome o nel testo. Prima quelli con tutte le parole nel
    /// nome, poi gli altri; a parità l'ordine della libreria. Ricerca vuota (o di soli spazi):
    /// tutti, in ordine.
    pub fn search(&self, query: &str) -> Vec<usize> {
        let terms: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
        if terms.is_empty() {
            return (0..self.snippets.len()).collect();
        }
        let (mut by_name, mut by_text) = (Vec::new(), Vec::new());
        for (i, s) in self.snippets.iter().enumerate() {
            let name = s.name.to_lowercase();
            let text = s.text.to_lowercase();
            if !terms.iter().all(|t| name.contains(t) || text.contains(t)) {
                continue;
            }
            if terms.iter().all(|t| name.contains(t)) {
                by_name.push(i);
            } else {
                by_text.push(i);
            }
        }
        by_name.extend(by_text);
        by_name
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn values(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
    }

    #[test]
    fn placeholders_are_found_in_order() {
        let p = placeholders("Ciao {{nome}}, riguarda {{file}} e di nuovo {{ nome }}!").unwrap();
        assert_eq!(p.len(), 3);
        assert_eq!(p[0].name, "nome");
        assert_eq!(&"Ciao {{nome}}, riguarda {{file}} e di nuovo {{ nome }}!"[p[0].start..p[0].end], "{{nome}}");
        assert_eq!(p[1].name, "file");
        assert_eq!(p[2].name, "nome");
        assert_eq!(placeholder_names("{{nome}} {{file}} {{nome}}").unwrap(), ["nome", "file"]);
        assert_eq!(placeholder_names("senza segnaposto").unwrap(), Vec::<String>::new());
    }

    #[test]
    fn accents_and_symbols_in_placeholder_names() {
        let p = placeholders("{{perché}} {{n_1}} {{a-b}} {{v1.2}}").unwrap();
        assert_eq!(p.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["perché", "n_1", "a-b", "v1.2"]);
    }

    #[test]
    fn single_braces_and_stray_close_are_text() {
        let text = "JSON { \"a\": 1 } e }} isolato, niente segnaposto";
        assert_eq!(placeholders(text).unwrap(), Vec::new());
        assert_eq!(fill(text, &BTreeMap::new()).unwrap(), text);
    }

    #[test]
    fn malformed_placeholders_are_rejected() {
        assert_eq!(placeholders("prima {{nome"), Err(PlaceholderError::Unclosed { start: 6 }));
        assert!(matches!(placeholders("{{}}"), Err(PlaceholderError::EmptyName { start: 0, end: 4 })));
        assert!(matches!(placeholders("{{   }}"), Err(PlaceholderError::EmptyName { .. })));
        assert!(matches!(placeholders("{{a b}}"), Err(PlaceholderError::InvalidName { .. })));
        assert!(matches!(placeholders("{{a{b}}"), Err(PlaceholderError::InvalidName { .. })));
        let long = format!("{{{{{}}}}}", "x".repeat(PLACEHOLDER_NAME_MAX + 1));
        assert!(matches!(placeholders(&long), Err(PlaceholderError::InvalidName { .. })));
        assert!(placeholders(&format!("{{{{{}}}}}", "x".repeat(PLACEHOLDER_NAME_MAX))).is_ok());
    }

    #[test]
    fn fill_replaces_every_occurrence_without_recursion() {
        let text = "Ciao {{nome}}, leggi {{file}} ({{nome}})";
        let out = fill(text, &values(&[("nome", "{{file}}"), ("file", "README.md")])).unwrap();
        assert_eq!(out, "Ciao {{file}}, leggi README.md ({{file}})");
        // Valore esplicito vuoto: ammesso; chiavi in più: ignorate.
        let out = fill("a {{x}} b", &values(&[("x", ""), ("altro", "y")])).unwrap();
        assert_eq!(out, "a  b");
    }

    #[test]
    fn fill_reports_missing_values_once_in_order() {
        let err = fill("{{a}} {{b}} {{a}} {{c}}", &values(&[("b", "B")])).unwrap_err();
        assert_eq!(err, FillError::Missing(vec!["a".into(), "c".into()]));
        assert!(matches!(fill("{{", &BTreeMap::new()), Err(FillError::Placeholder(PlaceholderError::Unclosed { .. }))));
    }

    #[test]
    fn validation_checks_text_limits() {
        assert_eq!(validate_text("ciao {{nome}}"), Ok(()));
        assert_eq!(validate_text("   \n\t"), Err(SnippetError::EmptyText));
        let ok = "x".repeat(TEXT_MAX);
        assert_eq!(validate_text(&ok), Ok(()));
        assert_eq!(validate_text(&format!("{ok}x")), Err(SnippetError::TextTooLong));
        assert!(matches!(validate_text("ciao {{nome"), Err(SnippetError::Placeholder(_))));
    }

    #[test]
    fn names_are_cleaned_and_bounded() {
        assert_eq!(clean_name("  mio \n prompt  "), Ok("mio prompt".into()));
        assert_eq!(clean_name("  \t "), Err(NameError::Empty));
        assert_eq!(clean_name(&"x".repeat(100)).unwrap().chars().count(), NAME_MAX);
    }

    #[test]
    fn create_find_edit_remove() {
        let mut lib = SnippetLibrary::new();
        assert!(lib.is_empty());
        let i = lib.create("Riepilogo", "Riassumi {{file}}").unwrap();
        assert_eq!(i, 0);
        assert!(!lib.is_empty());
        assert_eq!(lib.create("riepilogo", "altro").unwrap_err(), SnippetError::Name(NameError::Exists));
        assert_eq!(lib.create("   ", "testo").unwrap_err(), SnippetError::Name(NameError::Empty));
        assert_eq!(lib.create("Vuoto", "  ").unwrap_err(), SnippetError::EmptyText);
        assert!(matches!(lib.create("Rotto", "{{x"), Err(SnippetError::Placeholder(_))));
        assert_eq!(lib.snippets.len(), 1, "gli errori non aggiungono nulla");
        assert_eq!(lib.find("RIEPILOGO"), Some(0));
        assert_eq!(lib.get("Riepilogo").unwrap().text, "Riassumi {{file}}");

        // Modifica: nome e testo nuovi; nome di un altro rifiutato, stato invariato.
        lib.create("Bug", "Correggi {{bug}}").unwrap();
        assert!(lib.edit("bug", "Bug", "Correggi {{bug}} con test").unwrap());
        assert_eq!(lib.get("bug").unwrap().text, "Correggi {{bug}} con test");
        assert_eq!(lib.edit("Bug", "RIEPILOGO", "x").unwrap_err(), SnippetError::Name(NameError::Exists));
        assert_eq!(lib.get("Bug").unwrap().text, "Correggi {{bug}} con test");
        // Solo maiuscole/minuscole: permesso; rinomina con cambio di posizione.
        assert!(lib.edit("Bug", "BUG", "Correggi {{bug}} con test").unwrap());
        assert!(lib.edit("BUG", "Errore", "Correggi {{bug}} con test e prova").unwrap());
        assert!(lib.get("bug").is_none());
        assert_eq!(lib.get("Errore").unwrap().text, "Correggi {{bug}} con test e prova");
        // Testo non valido: rifiutato senza toccare lo snippet.
        assert_eq!(lib.edit("Errore", "Altro", " ").unwrap_err(), SnippetError::EmptyText);
        assert_eq!(lib.get("Errore").unwrap().name, "Errore");
        // Snippet inesistente.
        assert!(!lib.edit("Nessuno", "x", "testo").unwrap());
        // Eliminazione.
        assert!(lib.remove("errore"));
        assert!(!lib.remove("errore"));
        assert_eq!(lib.snippets.len(), 1);
    }

    #[test]
    fn search_matches_name_and_text_with_name_first() {
        let mut lib = SnippetLibrary::new();
        lib.create("Riepilogo file", "Riassumi le modifiche del file {{file}}").unwrap();
        lib.create("Bug", "Correggi il bug nel file indicato").unwrap();
        lib.create("Test", "Scrivi i test per la correzione").unwrap();
        assert_eq!(lib.search(""), [0, 1, 2]);
        assert_eq!(lib.search("   "), [0, 1, 2]);
        // Nel nome viene prima; il nome "Bug" non contiene "file".
        assert_eq!(lib.search("file"), [0, 1]);
        assert_eq!(lib.search("FILE"), [0, 1]);
        assert_eq!(lib.search("test"), [2]);
        // Tutte le parole devono comparire (nome o testo).
        assert_eq!(lib.search("correzione test"), [2]);
        assert_eq!(lib.search("bug test"), Vec::<usize>::new());
        assert_eq!(lib.search("riepilogo modifiche"), [0]);
    }

    #[test]
    fn snippet_helpers_compile() {
        let mut lib = SnippetLibrary::new();
        lib.create("Fix", "Sistema {{file}} in {{lang}}").unwrap();
        let s = lib.get("fix").unwrap();
        assert_eq!(s.placeholders().unwrap().len(), 2);
        assert_eq!(placeholder_names(&s.text).unwrap(), ["file", "lang"]);
        assert_eq!(
            s.fill(&values(&[("file", "a.rs"), ("lang", "Rust")])).unwrap(),
            "Sistema a.rs in Rust"
        );
        assert!(matches!(s.fill(&values(&[("file", "a.rs")])), Err(FillError::Missing(_))));
    }

    #[test]
    fn fields_skip_dynamic_variables() {
        assert_eq!(fields("{{file}} {{lingua}} {{ branch }} {{lingua}} {{date}} {{cwd}} {{selection}}").unwrap(), ["lingua"]);
        assert!(fields("{{").is_err());
    }

    #[test]
    fn compose_keeps_empty_fields_and_variables() {
        let text = "{{ a }} {{b}} {{ file }} {{a}}";
        assert_eq!(compose(text, &values(&[("a", "1"), ("b", ""), ("file", "x")])).unwrap(), "1 {{b}} {{file}} 1");
        assert_eq!(compose(text, &BTreeMap::new()).unwrap(), "{{a}} {{b}} {{file}} {{a}}");
    }

    #[test]
    fn unfilled_marks_placeholders_and_tolerates_braces() {
        let text = "{{a b}} {{perché}} {{file}} {{x";
        let found: Vec<&str> = unfilled(text).into_iter().map(|r| &text[r]).collect();
        assert_eq!(found, ["{{perché}}"]);
        assert_eq!(unfilled("{{{a}} }} {{"), [1..6]);
    }

    #[test]
    fn serialization_roundtrip_and_defaults() {
        let mut lib = SnippetLibrary { v: VERSION, ..Default::default() };
        lib.create("Ciao", "Ciao {{nome}}").unwrap();
        lib.create("Bug", "Correggi {{bug}}").unwrap();
        let text = serde_json::to_string(&lib).unwrap();
        assert!(text.contains(r#""v":1"#) && text.contains(r#""name":"Ciao""#), "{text}");
        let back: SnippetLibrary = serde_json::from_str(&text).unwrap();
        assert_eq!(back, lib);
        // Campi mancanti: valori predefiniti (file vecchi o scritti a mano).
        let empty: SnippetLibrary = serde_json::from_str("{}").unwrap();
        assert_eq!(empty, SnippetLibrary::default());
        let old: SnippetLibrary = serde_json::from_str(r#"{"snippets":[{"name":"A"}]}"#).unwrap();
        assert_eq!(old.v, 0);
        assert_eq!(old.snippets[0], Snippet { name: "A".into(), text: String::new() });
    }
}
