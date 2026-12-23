//! Dalla descrizione a parole ai file probabili (I-12, #147).
//!
//! Dato un prompt scritto a parole («la voce Stacca in una finestra non funziona», «il pannello
//! del consumo») propone pochi file del workspace come puntatori da aggiungere al «Dopo» con un
//! click. Le fonti vanno dalla più generale alla più specifica:
//!
//! 1. **etichette** citate fra virgolette o dopo una voce di interfaccia («la voce …», «il
//!    pulsante …», «the … item»), cercate letteralmente nel codice del workspace;
//! 2. **tabelle di traduzione**, solo dove esistono: `src/entity/i18n.rs` in Spritzer, JSON di
//!    locale, `.po`, `.resx` altrove; dall'etichetta italiana o inglese si cercano l'altra
//!    lingua e la chiave;
//! 3. **documentazione del progetto**: titoli e sezioni dei file Markdown (qui `docs/kb/` e
//!    `docs/ARCHITETTURA.md`) accostati alle parole del prompt; i titoli trovati si cercano nel
//!    codice (commenti di testa compresi: sono i documenti dei moduli);
//! 4. **storico dei prompt**: co-occorrenze tra le parole del prompt e i file toccati da prompt
//!    passati simili, quando lo storico c'è.
//!
//! Un workspace senza tabelle di traduzione usa solo il primo passo (e la documentazione o lo
//! storico se presenti), senza errori. I risultati restano probabili: chi li mostra li offre in
//! un elenco, mai nel «Dopo» senza un click.
//!
//! Il modulo è puro: l'accesso ai file del workspace passa dal tratto [`Workspace`], che il
//! boundary implementa con la ricerca sui file dell'indice (`boundary::system::index`).

use regex_lite::Regex;
use serde_json::Value;
use std::collections::{HashMap, HashSet};

/// Tetto ai risultati restituiti: pochi file probabili, non un elenco infinito.
pub const MAX_PROPOSALS: usize = 12;

/// Tetto alle righe chieste alla ricerca letterale per ogni termine.
const FIND_LIMIT: usize = 40;
/// Tetto ai file proposti dal passo sulla documentazione.
const MAX_DOC_PROPOSALS: usize = 6;
/// Tetto ai file proposti dallo storico.
const MAX_HISTORY_PROPOSALS: usize = 4;

/// Una riga trovata in un file del workspace (per la ricerca letterale).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileHit {
    /// Percorso relativo alla cartella del workspace, separatore `/`.
    pub path: String,
    /// Riga 1-based.
    pub line: u32,
    /// Testo della riga, senza fine riga.
    pub text: String,
}

/// Accesso in sola lettura ai file del workspace.
///
/// Il boundary lo realizza con l'indice (elenco dei file, ricerca letterale senza distinzione
/// maiuscole/minuscole, lettura dei pochi file che servono a tabelle e documentazione). Nei test
/// basta un workspace in memoria.
pub trait Workspace {
    /// Percorsi relativi di tutti i file del workspace (separatore `/`).
    fn paths(&self) -> Vec<String>;
    /// Righe che contengono `needle` letteralmente, senza distinzione maiuscole/minuscole,
    /// al massimo `limit` occorrenze.
    fn find(&self, needle: &str, limit: usize) -> Vec<FileHit>;
    /// Contenuto di un file, oppure `None` se non è leggibile.
    fn read(&self, path: &str) -> Option<String>;
}

/// Da dove viene un file proposto.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Provenance {
    /// Etichetta trovata letteralmente nel codice.
    Label,
    /// Etichetta tradotta da una tabella di traduzione.
    Translation,
    /// Titolo o sezione della documentazione del progetto.
    Documentation,
    /// Co-occorrenza parole e file dallo storico dei prompt.
    History,
}

impl Provenance {
    /// Etichetta breve per l'interfaccia.
    pub fn label(self) -> &'static str {
        match self {
            Provenance::Label => "etichetta",
            Provenance::Translation => "traduzione",
            Provenance::Documentation => "documentazione",
            Provenance::History => "storico",
        }
    }
}

/// Un file probabile, con la sua provenienza. Entra nel «Dopo» solo con un click.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Proposal {
    pub path: String,
    /// Riga 1-based, quando il risultato è un uso preciso; `None` per lo storico (file intero).
    pub line: Option<u32>,
    pub provenance: Provenance,
    /// Etichetta o titolo che ha portato al file.
    pub term: String,
    /// Dettaglio della provenienza (es. `src/entity/i18n.rs:509`, `docs/kb/consumo.md`).
    pub origin: Option<String>,
    /// Rilevanza: più alto, più probabile.
    pub score: u32,
}

/// Un prompt passato e i file che ha toccato (dallo storico, I-36).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HistoryEntry {
    pub prompt: String,
    pub files: Vec<String>,
}

/// Trova i file probabili per `prompt`, uniti da tutte le fonti e ordinati per rilevanza.
pub fn resolve(prompt: &str, ws: &dyn Workspace, history: &[HistoryEntry]) -> Vec<Proposal> {
    if prompt.trim().is_empty() {
        return Vec::new();
    }
    let paths = ws.paths();
    let table_paths: Vec<String> = paths.iter().filter(|p| table_kind(p).is_some()).cloned().collect();
    let tables = load_tables(&table_paths, ws);
    let labels = collect_labels(prompt, &tables);

    let mut candidates: Vec<Proposal> = Vec::new();
    literal_and_translation(&labels, &tables, ws, &table_paths, &mut candidates);
    documentation(prompt, ws, &paths, &table_paths, &mut candidates);
    from_history(prompt, history, &mut candidates);

    merge(candidates)
}

// ---------------------------------------------------------------------------------------------
// Estrazione delle etichette citate
// ---------------------------------------------------------------------------------------------

/// Parole che introducono un'etichetta subito dopo («la voce …», «il pulsante …»).
fn is_cue_before(w: &str) -> bool {
    matches!(
        w,
        "voce" | "voci"
            | "pulsante"
            | "pulsanti"
            | "bottone"
            | "menu"
            | "etichetta"
            | "etichette"
            | "opzione"
            | "opzioni"
            | "comando"
            | "comandi"
            | "scheda"
            | "schede"
            | "button"
            | "label"
            | "option"
            | "command"
            | "tab"
            | "entry"
            | "item"
    )
}

/// Parole che seguono un'etichetta italiana o inglese («the … item»).
fn is_cue_after(w: &str) -> bool {
    matches!(w, "item" | "button" | "label" | "option" | "command" | "entry" | "tab")
}

/// Parole che chiudono un'etichetta: verbi, negazioni, congiunzioni.
fn is_stop(w: &str) -> bool {
    matches!(
        w,
        "non"
            | "che"
            | "e"
            | "ed"
            | "ma"
            | "se"
            | "quando"
            | "come"
            | "dove"
            | "perché"
            | "perche"
            | "è"
            | "funziona"
            | "lavora"
            | "dovrebbe"
            | "serve"
            | "manca"
            | "doesnt"
            | "doesn't"
            | "does"
            | "not"
            | "is"
            | "are"
            | "was"
            | "were"
            | "that"
            | "which"
            | "when"
            | "where"
            | "why"
            | "how"
            | "and"
            | "or"
            | "but"
    )
}

/// Articoli e preposizioni che iniziano un sintagma: non fanno parte dell'etichetta.
fn is_article(w: &str) -> bool {
    matches!(
        w,
        "il" | "lo"
            | "la"
            | "i"
            | "gli"
            | "le"
            | "un"
            | "uno"
            | "una"
            | "del"
            | "dello"
            | "della"
            | "dei"
            | "degli"
            | "delle"
            | "di"
            | "a"
            | "al"
            | "allo"
            | "alla"
            | "the"
            | "an"
    )
}

/// Parola con i suoi byte nel testo originale.
#[derive(Clone, Copy)]
struct Word<'a> {
    start: usize,
    end: usize,
    text: &'a str,
}

/// Parole del testo (lettere e cifre; apostrofo e trattino separano) con i loro byte.
fn words(s: &str) -> Vec<Word<'_>> {
    let mut out = Vec::new();
    let mut start: Option<usize> = None;
    for (i, c) in s.char_indices() {
        if c.is_alphanumeric() {
            start.get_or_insert(i);
        } else if let Some(st) = start.take() {
            out.push(Word { start: st, end: i, text: &s[st..i] });
        }
    }
    if let Some(st) = start {
        out.push(Word { start: st, end: s.len(), text: &s[st..] });
    }
    out
}

/// Il tratto fra due parole è solo spazi (nessuna punteggiatura che chiuda l'etichetta)?
fn gap_is_space(s: &str, a: usize, b: usize) -> bool {
    s.get(a..b).is_some_and(|g| g.chars().all(char::is_whitespace))
}

/// Etichette citate nel prompt: fra virgolette o riconosciute da una voce di interfaccia.
pub fn extract_labels(prompt: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    collect_quoted(prompt, &mut out);

    let ws = words(prompt);
    for (i, w) in ws.iter().enumerate() {
        let lw = w.text.to_lowercase();
        if is_cue_before(&lw) {
            let phrase = take_after(prompt, &ws, i + 1);
            push_label(&mut out, &phrase);
        }
        if is_cue_after(&lw) {
            let phrase = take_before(prompt, &ws, i);
            push_label(&mut out, &phrase);
        }
    }
    out
}

/// Parole dopo una voce introduttiva, fino a 5, fermandosi a punteggiatura o parola di chiusura.
fn take_after(prompt: &str, ws: &[Word<'_>], from: usize) -> String {
    if from >= ws.len() {
        return String::new();
    }
    let first = ws[from];
    if is_stop(&first.text.to_lowercase()) {
        return String::new();
    }
    let mut end = first.end;
    let mut count = 1;
    for pair in ws[from..].windows(2) {
        if count >= 5 {
            break;
        }
        let (a, b) = (pair[0], pair[1]);
        if !gap_is_space(prompt, a.end, b.start) || is_stop(&b.text.to_lowercase()) {
            break;
        }
        end = b.end;
        count += 1;
    }
    prompt[first.start..end].trim().to_string()
}

/// Parole prima di una voce finale («the Detach into a window item»), fino a 5, fermandosi a
/// punteggiatura, parola di chiusura o articolo che apre il sintagma. Gli articoli interni
/// all'etichetta (`Open to the side`) restano; quello che la precede (`the …`) no.
fn take_before(prompt: &str, ws: &[Word<'_>], cue: usize) -> String {
    if cue == 0 {
        return String::new();
    }
    let mut start = ws[cue - 1].start;
    let mut count = 1;
    let mut j = cue - 1;
    while j > 0 && count < 5 {
        let prev = ws[j - 1];
        let cur = ws[j];
        let lp = prev.text.to_lowercase();
        if !gap_is_space(prompt, prev.end, cur.start) || is_stop(&lp) {
            break;
        }
        // Con almeno due parole già raccolte, un articolo che precede è quello del sintagma.
        if is_article(&lp) && count >= 2 {
            break;
        }
        start = prev.start;
        count += 1;
        j -= 1;
    }
    prompt[start..ws[cue - 1].end].trim().to_string()
}

/// Frasi fra virgolette: `"…"`, `«…»`, `“…”`, `‘…’`, `'…'` (quest'ultime solo con uno spazio
/// dentro, per non prendere gli apostrofi).
fn collect_quoted(prompt: &str, out: &mut Vec<String>) {
    let chars: Vec<(usize, char)> = prompt.char_indices().collect();
    let mut i = 0;
    while i < chars.len() {
        let (start, c) = chars[i];
        let close = match c {
            '"' => Some('"'),
            '«' => Some('»'),
            '“' => Some('”'),
            '‘' => Some('’'),
            '\'' => {
                let before_ok = i == 0 || !chars[i - 1].1.is_alphanumeric();
                let next_is_space = chars.get(i + 1).is_some_and(|(_, n)| !n.is_whitespace() && *n != '\'');
                (before_ok && next_is_space).then_some('\'')
            }
            _ => None,
        };
        let Some(close) = close else {
            i += 1;
            continue;
        };
        let mut j = i + 1;
        while j < chars.len() && chars[j].1 != close {
            j += 1;
        }
        if j >= chars.len() {
            break;
        }
        let end = chars[j].0;
        let inner = prompt[start + c.len_utf8()..end].trim();
        if c == '\'' {
            // Virgoletta singola: solo se chiusa da uno spazio e senza apostrofi dentro.
            let after_ok = chars.get(j + 1).is_none_or(|(_, n)| !n.is_alphanumeric());
            if !after_ok || inner.contains('\'') || !inner.contains(' ') {
                i += 1;
                continue;
            }
        }
        push_label(out, inner);
        i = j + 1;
    }
}

/// Aggiunge un'etichetta candidata se ha una forma plausibile, senza doppioni.
fn push_label(out: &mut Vec<String>, raw: &str) {
    let mut s = raw.trim();
    // Virgolette e punteggiatura di fine frase.
    s = s.trim_matches(|c: char| c.is_whitespace() || "\"'«»“”‘’`".contains(c));
    s = s.trim_end_matches(['.', ',', ';', ':', '!', '?']);
    let s = s.trim();
    if s.chars().count() < 2 || s.chars().count() > 80 || s.contains(['\n', '\r', '/', '\\']) {
        return;
    }
    let n = s.split_whitespace().count();
    if n == 0 || n > 6 || !s.chars().any(char::is_alphabetic) {
        return;
    }
    let low = s.to_lowercase();
    if out.iter().any(|x| x.to_lowercase() == low) {
        return;
    }
    out.push(s.to_string());
}

/// Etichette del prompt più quelle delle tabelle di traduzione che compaiono nel prompt.
fn collect_labels(prompt: &str, tables: &[TableEntry]) -> Vec<String> {
    let mut labels = extract_labels(prompt);
    let prompt_low = prompt.to_lowercase();
    let mut found: Vec<String> = Vec::new();
    for e in tables {
        for side in [&e.left, &e.right] {
            if !side.contains(' ') || side.contains("{}") || side.chars().count() < 4 {
                continue;
            }
            if contains_phrase(&prompt_low, &side.to_lowercase()) && !found.iter().any(|x| x.eq_ignore_ascii_case(side)) {
                found.push(side.clone());
            }
        }
    }
    // Le più lunghe per prime, al massimo 4: un'etichetta lunga è più specifica di una corta.
    found.sort_by_key(|s| std::cmp::Reverse(s.chars().count()));
    found.truncate(4);
    for f in found {
        if !labels.iter().any(|x| x.to_lowercase() == f.to_lowercase()) {
            labels.push(f);
        }
    }
    labels
}

/// `needle` (minuscolo) compare in `hay` (minuscolo) con confini di parola.
fn contains_phrase(hay: &str, needle: &str) -> bool {
    if needle.is_empty() {
        return false;
    }
    let mut from = 0;
    while let Some(i) = hay[from..].find(needle) {
        let start = from + i;
        let end = start + needle.len();
        let before = hay[..start].chars().next_back();
        let after = hay[end..].chars().next();
        let boundary = |c: Option<char>| c.is_none_or(|c| !c.is_alphanumeric() && c != '_');
        if boundary(before) && boundary(after) {
            return true;
        }
        from = end;
    }
    false
}

// ---------------------------------------------------------------------------------------------
// Tabelle di traduzione
// ---------------------------------------------------------------------------------------------

/// Una coppia di etichette equivalenti in due lingue, con la posizione in cui è scritta.
#[derive(Clone, Debug, PartialEq, Eq)]
struct TableEntry {
    left: String,
    right: String,
    /// Chiave usata dal codice (JSON, `.resx`); assente per le coppie in codice e `.po`.
    key: Option<String>,
    file: String,
    line: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TableKind {
    RustI18n,
    Json,
    Po,
    Resx,
}

/// Riconosce una tabella di traduzione dal percorso.
fn table_kind(path: &str) -> Option<TableKind> {
    let low = path.to_lowercase();
    let name = low.rsplit('/').next().unwrap_or(&low);
    if low.ends_with(".po") {
        return Some(TableKind::Po);
    }
    if low.ends_with(".resx") {
        return Some(TableKind::Resx);
    }
    if low.ends_with(".json") && is_locale_json(path) {
        return Some(TableKind::Json);
    }
    if name == "i18n.rs" || name == "translations.rs" {
        return Some(TableKind::RustI18n);
    }
    None
}

/// Un JSON è di locale se il nome è una lingua (`it.json`, `en-US.json`) o sta in una cartella
/// di traduzioni (`locales/`, `i18n/`, `lang/`, `translations/`).
fn is_locale_json(path: &str) -> bool {
    let low = path.to_lowercase();
    let parts: Vec<&str> = low.split('/').collect();
    let name = parts.last().copied().unwrap_or("");
    let stem = name.strip_suffix(".json").unwrap_or(name);
    if is_lang_code(stem) {
        return true;
    }
    parts[..parts.len().saturating_sub(1)]
        .iter()
        .any(|d| matches!(*d, "locales" | "locale" | "i18n" | "lang" | "languages" | "translations"))
}

/// Codice di lingua a due lettere, con eventuale regione (`en-us`, `pt_br`).
fn is_lang_code(s: &str) -> bool {
    let mut it = s.split(['-', '_']);
    let Some(first) = it.next() else { return false };
    let Some(rest) = it.next() else {
        return first.len() == 2 && first.chars().all(|c| c.is_ascii_alphabetic());
    };
    first.len() == 2
        && first.chars().all(|c| c.is_ascii_alphabetic())
        && rest.len() == 2
        && rest.chars().all(|c| c.is_ascii_alphanumeric())
        && it.next().is_none()
}

/// Carica tutte le tabelle di traduzione trovate nel workspace. Un file illeggibile o malformato
/// si salta in silenzio: il resto della risoluzione continua.
fn load_tables(paths: &[String], ws: &dyn Workspace) -> Vec<TableEntry> {
    let mut out = Vec::new();
    // JSON e .resx si accoppiano per chiave fra file diversi della stessa cartella.
    let mut keyed: HashMap<(String, String), Vec<(String, String, u32)>> = HashMap::new();
    let mut keyed_order: Vec<(String, String)> = Vec::new();
    for path in paths {
        let Some(kind) = table_kind(path) else { continue };
        let Some(text) = ws.read(path) else { continue };
        match kind {
            TableKind::RustI18n => parse_rust_i18n(path, &text, &mut out),
            TableKind::Po => parse_po(path, &text, &mut out),
            TableKind::Json => {
                let dir = path.rsplit_once('/').map(|(d, _)| d.to_string()).unwrap_or_default();
                for (key, value) in parse_json_locale(&text) {
                    let group = (dir.clone(), key);
                    let vec = keyed.entry(group.clone()).or_insert_with(|| {
                        keyed_order.push(group);
                        Vec::new()
                    });
                    let line = line_of(&text, &format!("\"{value}\"")).unwrap_or(1);
                    vec.push((value, path.clone(), line));
                }
            }
            TableKind::Resx => {
                let dir = path.rsplit_once('/').map(|(d, _)| d.to_string()).unwrap_or_default();
                for (key, value, line) in parse_resx(&text) {
                    let group = (dir.clone(), key.clone());
                    let vec = keyed.entry(group.clone()).or_insert_with(|| {
                        keyed_order.push(group);
                        Vec::new()
                    });
                    vec.push((value, path.clone(), line));
                    // La chiave serve a ritrovare gli usi nel codice (`Resources.Chiave`).
                    let last = key.rsplit('.').next().unwrap_or(&key).to_string();
                    if last != key && !keyed.contains_key(&(dir.clone(), last.clone())) {
                        // Solo la chiave completa è registrata qui: la ricerca nel codice prova
                        // anche l'ultimo segmento.
                        let _ = last;
                    }
                }
            }
        }
    }
    // Coppie fra lingue diverse per la stessa chiave.
    for group in keyed_order {
        let Some(values) = keyed.get(&group) else { continue };
        let key = group.1;
        for i in 0..values.len() {
            for j in (i + 1)..values.len() {
                let (a, b) = (&values[i], &values[j]);
                if a.1 == b.1 || a.0 == b.0 {
                    continue;
                }
                out.push(TableEntry { left: a.0.clone(), right: b.0.clone(), key: Some(key.clone()), file: a.1.clone(), line: a.2 });
            }
        }
    }
    out
}

/// Numero di riga (1-based) della prima riga che contiene `needle`.
fn line_of(text: &str, needle: &str) -> Option<u32> {
    text.lines().enumerate().find(|(_, l)| l.contains(needle)).map(|(i, _)| i as u32 + 1)
}

/// Coppie `("italiano", "inglese")` di un file di codice come `src/entity/i18n.rs`.
fn parse_rust_i18n(path: &str, text: &str, out: &mut Vec<TableEntry>) {
    for (i, line) in text.lines().enumerate() {
        let t = line.trim();
        if t.starts_with("//") || !t.starts_with("(\"") {
            continue;
        }
        let Some(after_paren) = t.strip_prefix('(') else { continue };
        let Some((a, rest)) = take_rust_string(after_paren) else { continue };
        let rest = rest.trim_start();
        let Some(rest) = rest.strip_prefix(',') else { continue };
        let rest = rest.trim_start();
        let Some((b, _)) = take_rust_string(rest) else { continue };
        if !a.is_empty() && !b.is_empty() {
            out.push(TableEntry {
                left: a,
                right: b,
                key: None,
                file: path.to_string(),
                line: i as u32 + 1,
            });
        }
    }
}

/// Legge la stringa Rust fra virgolette all'inizio di `s` (che comincia con `"`), con gli escape
/// più comuni. Restituisce il testo e il resto dopo la virgoletta di chiusura.
fn take_rust_string(s: &str) -> Option<(String, &str)> {
    let s = s.strip_prefix('"')?;
    let mut out = String::new();
    let mut chars = s.char_indices();
    while let Some((i, c)) = chars.next() {
        match c {
            '"' => return Some((out, &s[i + 1..])),
            '\\' => {
                let (_, e) = chars.next()?;
                match e {
                    'n' => out.push('\n'),
                    't' => out.push('\t'),
                    'r' => out.push('\r'),
                    '"' => out.push('"'),
                    '\\' => out.push('\\'),
                    '\'' => out.push('\''),
                    other => {
                        out.push('\\');
                        out.push(other);
                    }
                }
            }
            _ => out.push(c),
        }
    }
    None
}

/// Flatten di un JSON di locale: chiavi punteggiate (`save.button`) e valori stringa.
fn parse_json_locale(text: &str) -> Vec<(String, String)> {
    let Ok(v) = serde_json::from_str::<Value>(text) else { return Vec::new() };
    let mut out = Vec::new();
    flatten_json(&v, "", &mut out);
    out
}

fn flatten_json(v: &Value, prefix: &str, out: &mut Vec<(String, String)>) {
    match v {
        Value::Object(map) => {
            for (k, val) in map {
                let key = if prefix.is_empty() { k.clone() } else { format!("{prefix}.{k}") };
                flatten_json(val, &key, out);
            }
        }
        Value::String(s) => {
            if !prefix.is_empty() && !s.is_empty() {
                out.push((prefix.to_string(), s.clone()));
            }
        }
        Value::Array(arr) => {
            for (i, val) in arr.iter().enumerate() {
                let key = format!("{prefix}[{i}]");
                flatten_json(val, &key, out);
            }
        }
        _ => {}
    }
}

/// Coppie `msgid` / `msgstr` di un file gettext `.po`.
fn parse_po(path: &str, text: &str, out: &mut Vec<TableEntry>) {
    let mut msgid = String::new();
    let mut msgstr = String::new();
    let mut id_line = 1u32;
    let mut in_msgstr = false;
    let mut has_id = false;
    let mut line_no = 0u32;

    let flush = |id: &mut String, s: &mut String, l: &mut u32, has: &mut bool, out: &mut Vec<TableEntry>| {
        if *has && !id.is_empty() && !s.is_empty() && id != s {
            out.push(TableEntry { left: id.clone(), right: s.clone(), key: None, file: path.to_string(), line: *l });
        }
        id.clear();
        s.clear();
        *has = false;
    };

    for line in text.lines() {
        line_no += 1;
        let t = line.trim();
        if t.is_empty() {
            flush(&mut msgid, &mut msgstr, &mut id_line, &mut has_id, out);
            in_msgstr = false;
            continue;
        }
        if t.starts_with('#') {
            continue;
        }
        if let Some(rest) = t.strip_prefix("msgid ") {
            if has_id {
                flush(&mut msgid, &mut msgstr, &mut id_line, &mut has_id, out);
            }
            msgid = po_quoted(rest);
            id_line = line_no;
            has_id = true;
            in_msgstr = false;
        } else if let Some(rest) = t.strip_prefix("msgstr ") {
            msgstr = po_quoted(rest);
            in_msgstr = true;
        } else if t.starts_with('"') {
            let part = po_quoted(t);
            if in_msgstr {
                msgstr.push_str(&part);
            } else if has_id {
                msgid.push_str(&part);
            }
        }
    }
    flush(&mut msgid, &mut msgstr, &mut id_line, &mut has_id, out);
}

/// Contenuto della stringa fra virgolette in una riga `.po`, con gli escape.
fn po_quoted(rest: &str) -> String {
    let t = rest.trim();
    let Some(inner) = t.strip_prefix('"').and_then(|x| x.strip_suffix('"')) else { return String::new() };
    let mut out = String::new();
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some('"') => out.push('"'),
                Some('\\') => out.push('\\'),
                Some(other) => out.push(other),
                None => break,
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// Voci `<data name="Chiave"><value>Testo</value></data>` di un `.resx`.
fn parse_resx(text: &str) -> Vec<(String, String, u32)> {
    let mut out = Vec::new();
    let Ok(data) = Regex::new(r#"(?s)<data\b[^>]*\bname="([^"]+)"[^>]*>(.*?)</data>"#) else { return out };
    let Ok(val) = Regex::new(r#"(?s)<value>(.*?)</value>"#) else { return out };
    for cap in data.captures_iter(text) {
        let Some(m) = cap.get(0) else { continue };
        let key = cap.get(1).map(|x| x.as_str()).unwrap_or("");
        let Some(vm) = val.captures(&cap[2]).and_then(|c| c.get(1)) else { continue };
        let value = xml_unescape(vm.as_str().trim());
        if !key.is_empty() && !value.is_empty() {
            let line = text[..m.start()].bytes().filter(|b| *b == b'\n').count() as u32 + 1;
            out.push((key.to_string(), value, line));
        }
    }
    out
}

fn xml_unescape(s: &str) -> String {
    s.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

/// Limita le righe di ricerca a codice: fuori documentazione, tabelle e file di locale.
fn is_code_path(path: &str, table_paths: &[String]) -> bool {
    let low = path.to_lowercase();
    !(low.ends_with(".md")
        || low.ends_with(".po")
        || low.ends_with(".resx")
        || low.ends_with(".spx")
        || table_paths.iter().any(|t| t == path))
}

/// Una riga di commento non è un uso dell'etichetta nel codice.
fn is_comment_line(text: &str) -> bool {
    let t = text.trim_start();
    t.starts_with("//") || t.starts_with("/*") || t.starts_with('*') || t.starts_with("<!--")
}

fn literal_and_translation(
    labels: &[String],
    tables: &[TableEntry],
    ws: &dyn Workspace,
    table_paths: &[String],
    out: &mut Vec<Proposal>,
) {
    for label in labels {
        // Primo passo: l'etichetta così com'è nel codice.
        for h in ws.find(label, FIND_LIMIT) {
            if !is_code_path(&h.path, table_paths) || is_comment_line(&h.text) {
                continue;
            }
            out.push(Proposal {
                path: h.path,
                line: Some(h.line),
                provenance: Provenance::Label,
                term: label.clone(),
                origin: None,
                score: 100,
            });
        }
        // Secondo passo: dall'etichetta all'altra lingua (e alla chiave) nella tabella, e da lì
        // agli usi nel codice.
        for (entry, other) in table_lookup(tables, label) {
            let origin = Some(format!("{}:{}", entry.file, entry.line));
            let mut needles: Vec<&str> = Vec::new();
            if !other.is_empty() {
                needles.push(other);
            }
            if let Some(key) = &entry.key {
                if !key.is_empty() {
                    needles.push(key);
                    if let Some(last) = key.rsplit('.').next() {
                        if last != key && !needles.contains(&last) {
                            needles.push(last);
                        }
                    }
                }
            }
            for needle in needles {
                for h in ws.find(needle, FIND_LIMIT) {
                    if !is_code_path(&h.path, table_paths) || is_comment_line(&h.text) {
                        continue;
                    }
                    out.push(Proposal {
                        path: h.path,
                        line: Some(h.line),
                        provenance: Provenance::Translation,
                        term: label.clone(),
                        origin: origin.clone(),
                        score: 95,
                    });
                }
            }
        }
    }
}

/// Dalla tabella all'etichetta equivalente (o alla chiave, se in codice si usa quella).
fn table_lookup<'a>(tables: &'a [TableEntry], label: &str) -> Vec<(&'a TableEntry, &'a str)> {
    let low = normalize_space(label).to_lowercase();
    let mut out = Vec::new();
    for e in tables {
        if normalize_space(&e.left).to_lowercase() == low {
            if e.right.to_lowercase() != low {
                out.push((e, e.right.as_str()));
            }
        } else if normalize_space(&e.right).to_lowercase() == low && e.left.to_lowercase() != low {
            out.push((e, e.left.as_str()));
        }
    }
    out
}

fn normalize_space(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

// ---------------------------------------------------------------------------------------------
// Documentazione del progetto
// ---------------------------------------------------------------------------------------------

struct Doc {
    path: String,
    title: Option<String>,
    /// Titoli di sezione con la riga (1-based).
    headings: Vec<(u32, String)>,
}

fn is_doc_path(path: &str) -> bool {
    let low = path.to_lowercase();
    if !low.ends_with(".md") {
        return false;
    }
    let name = low.rsplit('/').next().unwrap_or(&low);
    low.starts_with("docs/")
        || matches!(name, "architettura.md" | "readme.md" | "agents.md" | "claude.md" | "contributing.md")
}

/// Titoli Markdown (`# …`) di un documento.
fn parse_doc(path: &str, text: &str) -> Doc {
    let mut title: Option<String> = None;
    let mut headings = Vec::new();
    let mut in_fence = false;
    for (i, line) in text.lines().enumerate() {
        let t = line.trim();
        if t.starts_with("```") {
            in_fence = !in_fence;
            continue;
        }
        if in_fence || !t.starts_with('#') {
            continue;
        }
        let hashes = t.chars().take_while(|c| *c == '#').count();
        if hashes == 0 || hashes > 6 {
            continue;
        }
        let rest = &t[hashes..];
        if !rest.starts_with(' ') {
            continue;
        }
        let h = rest.trim().trim_end_matches('#').trim();
        if h.is_empty() {
            continue;
        }
        if hashes == 1 && title.is_none() {
            title = Some(h.to_string());
        }
        headings.push((i as u32 + 1, h.to_string()));
    }
    if title.is_none() {
        title = headings.first().map(|(_, h)| h.clone());
    }
    Doc { path: path.to_string(), title, headings }
}

/// Parole significative di un testo (minuscole, senza articoli e parole vuote).
fn content_words(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for w in words(text) {
        let low = w.text.to_lowercase();
        if low.chars().count() < 2 || is_article(&low) || is_stop(&low) {
            continue;
        }
        if is_filler(&low) {
            continue;
        }
        if !out.contains(&low) {
            out.push(low);
        }
    }
    out
}

/// Parole di riempimento comuni in italiano e inglese che non distinguono un titolo.
fn is_filler(w: &str) -> bool {
    matches!(
        w,
        "gli" | "sul" | "sui" | "sugli" | "sulle" | "nel" | "nello" | "nella" | "nei" | "negli"
            | "nelle" | "col" | "coi" | "per" | "con" | "tra" | "fra" | "come" | "anche" | "più"
            | "piu" | "dei" | "degli" | "delle" | "questo" | "questa" | "questi" | "queste"
            | "suo" | "sua" | "loro" | "who" | "with" | "from" | "into" | "for" | "the" | "of" | "to"
            | "and" | "not" | "this" | "that" | "these" | "those" | "your" | "our" | "its" | "has"
            | "have" | "will" | "can" | "use" | "uses" | "used"
    )
}

/// Un titolo accosta il prompt se tutte le sue parole significative sono nel prompt.
fn heading_matches(heading_words: &[String], prompt_words: &HashSet<String>) -> bool {
    if heading_words.is_empty() || !heading_words.iter().all(|w| prompt_words.contains(w)) {
        return false;
    }
    heading_words.len() >= 2 || heading_words[0].chars().count() >= 5
}

fn documentation(prompt: &str, ws: &dyn Workspace, paths: &[String], table_paths: &[String], out: &mut Vec<Proposal>) {
    let prompt_words: HashSet<String> = content_words(prompt).into_iter().collect();
    if prompt_words.is_empty() {
        return;
    }
    let docs: Vec<Doc> = paths
        .iter()
        .filter(|p| is_doc_path(p))
        .filter_map(|p| ws.read(p).map(|t| parse_doc(p, &t)))
        .collect();
    if docs.is_empty() {
        return;
    }

    // Documenti accostati al prompt: titolo o sezione le cui parole stanno nel prompt, oppure
    // il nome del file (la sua radice) citato nel prompt.
    let mut matched: Vec<(u32, usize, &Doc)> = Vec::new();
    for (di, doc) in docs.iter().enumerate() {
        let mut score = 0u32;
        let stem = doc.path.rsplit('/').next().unwrap_or(&doc.path).trim_end_matches(".md").to_lowercase();
        if prompt_words.contains(&stem) {
            score += 4;
        }
        let mut matched_heads = 0u32;
        for (_, h) in &doc.headings {
            if heading_matches(&content_words(h), &prompt_words) {
                matched_heads += 1;
            }
        }
        score += matched_heads * 2;
        if score > 0 {
            let low_path = doc.path.to_lowercase();
            if low_path.starts_with("docs/kb/") || low_path == "docs/architettura.md" || low_path.ends_with("/architettura.md") {
                score += 1;
            }
            matched.push((score, di, doc));
        }
    }
    matched.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    if let Some(&(best, _, _)) = matched.first() {
        if best >= 5 {
            matched.retain(|&(s, _, _)| s * 2 >= best);
        }
    }
    matched.truncate(3);

    // Per ogni documento, i suoi titoli (prima quelli accostati al prompt) si cercano nel codice.
    let find_limit = 20;
    let mut per_file: HashMap<String, Proposal> = HashMap::new();
    for (doc_score, _, doc) in matched {
        let mut terms: Vec<String> = Vec::new();
        let push_term = |t: &str, terms: &mut Vec<String>| {
            if !t.is_empty() && !terms.iter().any(|x| x.eq_ignore_ascii_case(t)) {
                terms.push(t.to_string());
            }
        };
        for (_, h) in &doc.headings {
            if heading_matches(&content_words(h), &prompt_words) {
                push_term(h, &mut terms);
            }
        }
        if let Some(t) = &doc.title {
            push_term(t, &mut terms);
        }
        for (_, h) in &doc.headings {
            push_term(h, &mut terms);
        }
        terms.truncate(6);
        if terms.is_empty() {
            continue;
        }
        for term in terms {
            let matched_term = heading_matches(&content_words(&term), &prompt_words);
            for h in ws.find(&term, find_limit) {
                if !is_code_path(&h.path, table_paths) {
                    continue;
                }
                // Un commento di testa (`//!` o `///`) che nomina il titolo è il documento del
                // modulo: vale più di un'occorrenza qualsiasi.
                let doc_comment = {
                    let t = h.text.trim_start();
                    t.starts_with("//!") || t.starts_with("///")
                };
                let mut score = 60 + (doc_score * 2).min(16) + if matched_term { 8 } else { 0 } + if doc_comment { 4 } else { 0 };
                if h.text.contains(&term) {
                    score += 2;
                }
                let cand = Proposal {
                    path: h.path.clone(),
                    line: Some(h.line),
                    provenance: Provenance::Documentation,
                    term: term.clone(),
                    origin: Some(doc.path.clone()),
                    score,
                };
                per_file
                    .entry(h.path.clone())
                    .and_modify(|old| {
                        if cand.score > old.score {
                            *old = cand.clone();
                        }
                    })
                    .or_insert(cand);
            }
        }
    }
    let mut doc_props: Vec<Proposal> = per_file.into_values().collect();
    doc_props.sort_by(|a, b| b.score.cmp(&a.score).then(a.path.cmp(&b.path)));
    doc_props.truncate(MAX_DOC_PROPOSALS);
    out.extend(doc_props);
}

// ---------------------------------------------------------------------------------------------
// Storico dei prompt
// ---------------------------------------------------------------------------------------------

fn from_history(prompt: &str, history: &[HistoryEntry], out: &mut Vec<Proposal>) {
    if history.is_empty() {
        return;
    }
    let pwords = content_words(prompt);
    if pwords.is_empty() {
        return;
    }
    let mut best: HashMap<String, Proposal> = HashMap::new();
    for entry in history {
        let ewords: HashSet<String> = content_words(&entry.prompt).into_iter().collect();
        let shared: Vec<&str> = pwords.iter().filter(|w| ewords.contains(*w)).map(|s| s.as_str()).collect();
        if shared.is_empty() {
            continue;
        }
        let score = 30 + 10 * shared.len() as u32;
        let term = shared.join(" ");
        for file in &entry.files {
            let cand = Proposal {
                path: file.clone(),
                line: None,
                provenance: Provenance::History,
                term: term.clone(),
                origin: Some("storico dei prompt".into()),
                score,
            };
            best.entry(file.clone())
                .and_modify(|old| {
                    if cand.score > old.score {
                        *old = cand.clone();
                    }
                })
                .or_insert(cand);
        }
    }
    let mut v: Vec<Proposal> = best.into_values().collect();
    v.sort_by(|a, b| b.score.cmp(&a.score).then(a.path.cmp(&b.path)));
    v.truncate(MAX_HISTORY_PROPOSALS);
    out.extend(v);
}

// ---------------------------------------------------------------------------------------------
// Unione e ordinamento
// ---------------------------------------------------------------------------------------------

/// Unisce i candidati di tutte le fonti: un risultato per `(percorso, riga)` (tenendo quello con
/// rilevanza maggiore), lo storico non ripete un file già proposto, e il totale è limitato.
fn merge(mut candidates: Vec<Proposal>) -> Vec<Proposal> {
    candidates.sort_by(|a, b| {
        b.score
            .cmp(&a.score)
            .then(a.provenance.cmp(&b.provenance))
            .then(a.path.cmp(&b.path))
            .then(a.line.cmp(&b.line))
    });
    let mut kept: Vec<Proposal> = Vec::new();
    let mut seen: HashSet<(String, Option<u32>)> = HashSet::new();
    let mut seen_paths: HashSet<String> = HashSet::new();
    for p in candidates {
        if p.line.is_none() && seen_paths.contains(&p.path) {
            continue;
        }
        if !seen.insert((p.path.clone(), p.line)) {
            continue;
        }
        seen_paths.insert(p.path.clone());
        kept.push(p);
        if kept.len() >= MAX_PROPOSALS {
            break;
        }
    }
    kept
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Mem {
        files: Vec<(String, String)>,
    }

    impl Mem {
        fn new(files: &[(&str, &str)]) -> Self {
            Self { files: files.iter().map(|(p, t)| (p.to_string(), t.to_string())).collect() }
        }
    }

    impl Workspace for Mem {
        fn paths(&self) -> Vec<String> {
            self.files.iter().map(|(p, _)| p.clone()).collect()
        }

        fn find(&self, needle: &str, limit: usize) -> Vec<FileHit> {
            let n = needle.to_lowercase();
            let mut out = Vec::new();
            if n.is_empty() {
                return out;
            }
            for (path, text) in &self.files {
                for (i, line) in text.lines().enumerate() {
                    if line.to_lowercase().contains(&n) {
                        out.push(FileHit { path: path.clone(), line: i as u32 + 1, text: line.to_string() });
                        if out.len() >= limit {
                            return out;
                        }
                    }
                }
            }
            out
        }

        fn read(&self, path: &str) -> Option<String> {
            self.files.iter().find(|(p, _)| p == path).map(|(_, t)| t.clone())
        }
    }

    #[test]
    fn labels_from_quotes_and_cues() {
        let l = extract_labels("la voce Stacca in una finestra non funziona per i file .http");
        assert_eq!(l, vec!["Stacca in una finestra"]);
        let l = extract_labels("the Detach into a window item does nothing");
        assert_eq!(l, vec!["Detach into a window"]);
        let l = extract_labels("il pulsante Salva bozza non salva");
        assert_eq!(l, vec!["Salva bozza"]);
        let l = extract_labels("premi «Apri a lato» e poi \"Chiudi\".");
        assert!(l.iter().any(|x| x == "Apri a lato"));
        assert!(l.iter().any(|x| x == "Chiudi"));
    }

    #[test]
    fn empty_prompt_returns_nothing() {
        let ws = Mem::new(&[("src/a.rs", "fn a() {}")]);
        assert!(resolve("  ", &ws, &[]).is_empty());
    }

    #[test]
    fn literal_label_in_workspace_without_translation_tables() {
        let ws = Mem::new(&[(
            "src/components/Editor.tsx",
            "export function Editor() {\n  return (\n    <button>Salva bozza</button>\n  );\n}\n",
        )]);
        let got = resolve("il pulsante Salva bozza non salva", &ws, &[]);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].path, "src/components/Editor.tsx");
        assert_eq!(got[0].line, Some(3));
        assert_eq!(got[0].provenance, Provenance::Label);
        assert_eq!(got[0].term, "Salva bozza");
        assert!(got.iter().all(|p| p.provenance != Provenance::Translation));
    }

    #[test]
    fn spritzer_i18n_italian_label_finds_code_uses_not_comments() {
        let ws = Mem::new(&[
            (
                "src/entity/i18n.rs",
                "// traduzioni\nstatic EN: &[(&str, &str)] = &[\n    // tab\n    (\"Stacca in una finestra\", \"Detach into a window\"),\n];\n",
            ),
            (
                "src/boundary/ui/explorer/mod.rs",
                "//! Documenti\n/// «Stacca in una finestra» nel menu\nfn menu() {\n    let d = MenuItem::new(ID, \"Stacca in una finestra\");\n    // commento con Stacca in una finestra\n    let t = tr(\"Stacca in una finestra\");\n}\n",
            ),
        ]);
        let got = resolve("la voce Stacca in una finestra non funziona per i file .http", &ws, &[]);
        let uses: Vec<(String, Option<u32>, Provenance)> =
            got.into_iter().map(|p| (p.path, p.line, p.provenance)).collect();
        assert_eq!(
            uses,
            vec![
                ("src/boundary/ui/explorer/mod.rs".to_string(), Some(4), Provenance::Label),
                ("src/boundary/ui/explorer/mod.rs".to_string(), Some(6), Provenance::Label),
            ]
        );
    }

    #[test]
    fn spritzer_i18n_english_label_goes_through_table() {
        let ws = Mem::new(&[
            (
                "src/entity/i18n.rs",
                "static EN: &[(&str, &str)] = &[\n    (\"Stacca in una finestra\", \"Detach into a window\"),\n];\n",
            ),
            (
                "src/boundary/ui/explorer/mod.rs",
                "fn menu() {\n    let d = MenuItem::new(ID, \"Stacca in una finestra\");\n    let t = tr(\"Stacca in una finestra\");\n}\n",
            ),
        ]);
        let got = resolve("the Detach into a window item does nothing", &ws, &[]);
        assert_eq!(got.len(), 2);
        for p in &got {
            assert_eq!(p.path, "src/boundary/ui/explorer/mod.rs");
            assert_eq!(p.provenance, Provenance::Translation);
            assert_eq!(p.origin.as_deref(), Some("src/entity/i18n.rs:2"));
        }
        assert_eq!(got[0].line, Some(2));
        assert_eq!(got[1].line, Some(3));
    }

    #[test]
    fn json_locale_table_maps_value_to_other_language_value() {
        let ws = Mem::new(&[
            ("locales/it.json", "{\n  \"save\": {\n    \"button\": \"Salva bozza\"\n  }\n}\n"),
            ("locales/en.json", "{\n  \"save\": {\n    \"button\": \"Save draft\"\n  }\n}\n"),
            ("src/Editor.ts", "const label = t(\"Save draft\");\n"),
        ]);
        let got = resolve("il pulsante Salva bozza non salva", &ws, &[]);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].path, "src/Editor.ts");
        assert_eq!(got[0].provenance, Provenance::Translation);
        assert_eq!(got[0].term, "Salva bozza");
    }

    #[test]
    fn json_locale_table_finds_key_in_code() {
        let ws = Mem::new(&[
            ("locales/it.json", "{\"save\": {\"button\": \"Salva bozza\"}}\n"),
            ("locales/en.json", "{\"save\": {\"button\": \"Save draft\"}}\n"),
            ("src/Editor.tsx", "export const b = () => <button>{t(\"save.button\")}</button>;\n"),
        ]);
        let got = resolve("il pulsante Salva bozza non salva", &ws, &[]);
        assert!(got.iter().any(|p| p.path == "src/Editor.tsx" && p.provenance == Provenance::Translation));
    }

    #[test]
    fn po_table_maps_msgstr_to_msgid() {
        let ws = Mem::new(&[
            (
                "locale/it/LC_MESSAGES/app.po",
                "msgid \"Save draft\"\nmsgstr \"Salva bozza\"\n\nmsgid \"Close\"\nmsgstr \"Chiudi\"\n",
            ),
            ("src/Editor.ts", "const label = gettext(\"Save draft\");\n"),
        ]);
        let got = resolve("il pulsante Salva bozza non salva", &ws, &[]);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].path, "src/Editor.ts");
        assert_eq!(got[0].provenance, Provenance::Translation);
        assert_eq!(got[0].origin.as_deref(), Some("locale/it/LC_MESSAGES/app.po:1"));
    }

    #[test]
    fn resx_table_maps_key_used_in_code() {
        let ws = Mem::new(&[
            (
                "Resources.resx",
                "<root>\n  <data name=\"SaveDraft\" xml:space=\"preserve\">\n    <value>Save draft</value>\n  </data>\n</root>\n",
            ),
            (
                "Resources.it.resx",
                "<root>\n  <data name=\"SaveDraft\" xml:space=\"preserve\">\n    <value>Salva bozza</value>\n  </data>\n</root>\n",
            ),
            ("src/Editor.cs", "var label = Resources.SaveDraft;\n"),
        ]);
        let got = resolve("il pulsante Salva bozza non salva", &ws, &[]);
        assert!(got.iter().any(|p| p.path == "src/Editor.cs" && p.provenance == Provenance::Translation));
    }

    #[test]
    fn malformed_tables_do_not_fail() {
        let ws = Mem::new(&[
            ("locales/it.json", "{ non è json"),
            ("locale/app.po", "msgid \"senza virgolette\n"),
            ("Resources.resx", "<data name=\"X\"><nonvalue>"),
            ("src/App.tsx", "const l = \"Salva bozza\";\n"),
        ]);
        let got = resolve("il pulsante Salva bozza non salva", &ws, &[]);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].path, "src/App.tsx");
        assert_eq!(got[0].provenance, Provenance::Label);
    }

    #[test]
    fn documentation_titles_lead_to_code_files() {
        let ws = Mem::new(&[
            ("docs/kb/consumo.md", "# Consumo degli agenti\n\n## Pannello consumo\n\n`Ctrl+B u`.\n\n## Barra del consumo\n\nBarra in basso.\n\n## Ripartizione del contesto\n\nCome `/context`.\n"),
            ("docs/kb/browser.md", "# Browser di debug\n\n## Pannello\n\nApre il browser.\n"),
            ("docs/ARCHITETTURA.md", "# Architettura e scelte di Spritzer\n\n## I livelli\n"),
            ("src/boundary/ui/browser_panel.rs", "//! Pannello del browser.\nfn draw() {}\n"),
            ("src/boundary/ui/usage_panel.rs", "//! Pannello consumo completo (Claude Code, Codex).\nfn draw() {}\n"),
            ("src/boundary/system/usage.rs", "//! Barra del consumo agenti per il pane.\n//!\n//! ## Ripartizione del contesto (stima)\nfn read() {}\n"),
            ("src/entity/i18n.rs", "static EN: &[(&str, &str)] = &[\n    (\"Pannello consumo agenti\", \"Agent usage panel\"),\n];\n"),
        ]);
        let got = resolve("sistema il pannello del consumo", &ws, &[]);
        let doc: Vec<&Proposal> = got.iter().filter(|p| p.provenance == Provenance::Documentation).collect();
        assert!(doc.iter().any(|p| p.path == "src/boundary/ui/usage_panel.rs"));
        assert!(doc.iter().any(|p| p.path == "src/boundary/system/usage.rs"));
        assert!(doc.iter().all(|p| p.origin.as_deref() == Some("docs/kb/consumo.md")));
    }

    #[test]
    fn history_cooccurrences_propose_files() {
        let ws = Mem::new(&[("src/a.rs", "fn a() {}\n"), ("src/b.rs", "fn b() {}\n")]);
        let hist = vec![
            HistoryEntry { prompt: "sistema il pannello consumo".into(), files: vec!["src/a.rs".into()] },
            HistoryEntry { prompt: "aggiungi un test a b".into(), files: vec!["src/b.rs".into()] },
        ];
        let got = resolve("controlla il pannello consumo", &ws, &hist);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].path, "src/a.rs");
        assert_eq!(got[0].line, None);
        assert_eq!(got[0].provenance, Provenance::History);
    }

    #[test]
    fn history_does_not_repeat_a_file_already_proposed() {
        let ws = Mem::new(&[("src/Editor.tsx", "<button>Salva bozza</button>\n")]);
        let hist = vec![HistoryEntry { prompt: "Salva bozza".into(), files: vec!["src/Editor.tsx".into()] }];
        let got = resolve("il pulsante Salva bozza non salva", &ws, &hist);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].provenance, Provenance::Label);
    }

    #[test]
    fn results_are_capped_and_deduplicated() {
        let mut files = Vec::new();
        for i in 0..30 {
            files.push((format!("src/f{i}.rs"), "\"Etichetta lunga\"\n".to_string()));
        }
        let refs: Vec<(&str, &str)> = files.iter().map(|(p, t)| (p.as_str(), t.as_str())).collect();
        let ws = Mem::new(&refs);
        let got = resolve("la voce Etichetta lunga non funziona", &ws, &[]);
        assert_eq!(got.len(), MAX_PROPOSALS);
        let mut keys: Vec<(String, Option<u32>)> = got.iter().map(|p| (p.path.clone(), p.line)).collect();
        keys.sort();
        keys.dedup();
        assert_eq!(keys.len(), MAX_PROPOSALS);
    }
}
