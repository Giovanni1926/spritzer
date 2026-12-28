//! Risoluzione dei riferimenti scritti nel prompt: estrazione di menzioni e deittici e scelta fra
//! i candidati trovati nell'indice, nel catalogo SQL o in git.
//!
//! Puro e senza I/O: qui non si aprono file né si avviano ricerche. Il control (quando ci sarà la
//! finestra del prompt) chiede le definizioni con `IndexRegistry::symbols`, i file con `search`,
//! il catalogo SQL con `sql_catalog::ready` e i commit del giorno prima con `git`; poi passa i
//! candidati a queste funzioni. Le righe sono sempre 0-based, come nell'indice; [`Reference::label`]
//! le mostra 1-based (`file:riga`).

use crate::entity::index::fuzzy;
use crate::entity::index::{Hit, Origin, SymbolKind};
use crate::entity::sql_catalog::{Catalog, Load, Obj, ObjKind};
use regex_lite::{Regex, RegexBuilder};
use std::collections::HashSet;
use std::sync::LazyLock;

/// Estensioni riconosciute come nomi di file (senza il punto), dalla più lunga alla più corta
/// dove una è prefisso di un'altra.
const EXTENSIONS: &str = "markdown|md|sqlite3|sqlite|jsonc|properties|gradle|svelte|python|yaml|toml|lock|txt|json|yml|sql|tsx|ts|jsx|js|mjs|cjs|css|scss|sass|less|html|htm|xml|svg|py|pyw|go|java|kt|kts|scala|rb|php|swift|cpp|cxx|cc|hpp|hh|c|h|cs|fs|vb|ps1|psm1|psd1|sh|bash|zsh|fish|bat|cmd|cfg|ini|conf|env|log|http|rest|vue|zig|nix|lua|dart|spx|webp|png|jpg|jpeg|gif|ico|bmp|pdf|docx|doc|xlsx|xls|pptx|wav|mp3|mp4|wasm|dll|exe|lib|db|rs";

static RE_URL: LazyLock<Regex> =
    LazyLock::new(|| RegexBuilder::new(r#"https?://[^\s<>"'`]+"#).case_insensitive(true).build().unwrap());

/// Percorso con almeno un separatore: `src/entity/sql.rs`, `C:\dev\x`, `./docs/kb`.
static RE_PATH_SLASH: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?:[A-Za-z]:)?(?:\.{1,2}[/\\])?[A-Za-z0-9_.-]+(?:[/\\][A-Za-z0-9_.-]+)+").unwrap()
});

/// Nome di file con un'estensione nota (`Cargo.toml`, `sql.rs`, `foo.test.ts`).
static RE_FILE_NAME: LazyLock<Regex> = LazyLock::new(|| {
    RegexBuilder::new(&format!(r"(?:[A-Za-z0-9_-]+\.)+(?:{EXTENSIONS})\b"))
        .case_insensitive(true)
        .build()
        .unwrap()
});

/// Tabella qualificata dallo schema (`dbo.Orders`).
static RE_TABLE_QUALIFIED: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\b[A-Za-z_][A-Za-z0-9_]*\.[A-Za-z_][A-Za-z0-9_]*\b").unwrap()
});

/// Nome di tabella dopo la parola che lo introduce (`la tabella clienti`, `table orders`).
static RE_TABLE_CONTEXT: LazyLock<Regex> = LazyLock::new(|| {
    RegexBuilder::new(r"\b(?:tabella|tabelle|table|tables|vista|viste|view|views)\s+([A-Za-z_][A-Za-z0-9_]*(?:\.[A-Za-z_][A-Za-z0-9_]*)?)\b")
        .case_insensitive(true)
        .build()
        .unwrap()
});

/// Nome SQL in maiuscolo con underscore (`ORDER_ITEMS`).
static RE_TABLE_UPPER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\b[A-Z][A-Z0-9]*(?:_[A-Z0-9]+)+\b").unwrap());

/// Identificatore `snake_case` minuscolo (`split_plsql_units`).
static RE_SNAKE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\b[a-z][a-z0-9]*(?:_[a-z0-9]+)+\b").unwrap());

/// Identificatore `CamelCase` (`IndexRegistry`, `SqlConnection`).
static RE_CAMEL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\b[A-Z][a-z0-9]+(?:[A-Z][a-z0-9]*)+\b").unwrap());

static RE_THIS_FILE: LazyLock<Regex> = LazyLock::new(|| {
    RegexBuilder::new(r"\b(?:questo\s+(?:stesso\s+)?(?:file|documento)|this\s+file)\b")
        .case_insensitive(true)
        .build()
        .unwrap()
});
static RE_THE_ERROR: LazyLock<Regex> = LazyLock::new(|| {
    RegexBuilder::new(r"\b(?:l['’]\s*errore|l\s+errore|the\s+error|ultimo\s+errore)\b")
        .case_insensitive(true)
        .build()
        .unwrap()
});
static RE_YESTERDAY: LazyLock<Regex> =
    LazyLock::new(|| RegexBuilder::new(r"\b(?:ieri|yesterday)\b").case_insensitive(true).build().unwrap());

// ---------------------------------------------------------------------------------------------
// Estrazione
// ---------------------------------------------------------------------------------------------

/// Forma di una menzione scritta nel prompt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MentionKind {
    /// Percorso o nome di file con estensione.
    Path,
    /// Identificatore di codice (`snake_case`, `CamelCase`, o un nome semplice fra backtick).
    Symbol,
    /// Nome di tabella SQL (con schema o in maiuscolo con underscore).
    Table,
    /// Testo fra backtick che non ha la forma di un percorso o di un identificatore.
    Quoted,
}

/// Menzione trovata nel testo del prompt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mention {
    /// Testo normalizzato da cercare: percorso con `/` e senza `./`, senza `:riga` in coda.
    pub text: String,
    pub kind: MentionKind,
    /// Era fra backtick.
    pub quoted: bool,
    /// Byte nel testo originale, dal primo all'ultimo carattere della menzione (backtick esclusi).
    pub start: usize,
    pub end: usize,
}

/// Deittico nel testo del prompt.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DeicticKind {
    /// «questo file» / «questo documento»: documento attivo nell'editor.
    ThisFile,
    /// «l'errore» / «l’errore» / «ultimo errore»: ultimo errore del pane di destinazione o delle
    /// shell nella stessa cartella.
    TheError,
    /// «ieri» / «yesterday»: commit del giorno prima sui file citati.
    Yesterday,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Deictic {
    pub kind: DeicticKind,
    /// Byte nel testo originale.
    pub start: usize,
    pub end: usize,
}

/// Menzioni e deittici estratti dal testo del prompt.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Extraction {
    pub mentions: Vec<Mention>,
    pub deictics: Vec<Deictic>,
}

/// Estrae menzioni e deittici dal testo; i blocchi fra tre backtick (materiale incollato) si
/// saltano. Le menzioni sono distinte per testo, in ordine di apparizione.
pub fn extract(text: &str) -> Extraction {
    let fences = fence_spans(text);
    let mut protected = fences.clone();
    let mut mentions: Vec<Mention> = Vec::new();

    // Testo fra backtick (inline code): una menzione, protetta dalla scansione successiva.
    let bytes = text.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if let Some((_, end)) = fences.iter().find(|&&(s, e)| s <= i && i < e) {
            i = *end;
            continue;
        }
        if bytes[i] == b'`' {
            // Una recinzione di tre backtick fuori dalla riga di apertura non si tratta come
            // menzione inline: si salta la sequenza.
            let run = bytes[i..].iter().take_while(|&&b| b == b'`').count();
            if run >= 3 {
                i += run;
                continue;
            }
            let content_start = i + 1;
            if let Some(rel) = text[content_start..].find('`')
                && !text[content_start..content_start + rel].contains('\n')
            {
                let content_end = content_start + rel;
                let full_end = content_end + 1;
                if let Some((s, mut e)) = trimmed_span(text, content_start, content_end) {
                    // `file.md#ancora`: la menzione è il file, l'ancora sceglie la sezione (#151).
                    if let Some((file, _)) = text[s..e].split_once('#')
                        && is_markdown_path(file)
                    {
                        e = s + file.len();
                    }
                    let raw = &text[s..e];
                    let kind = classify_token(raw);
                    mentions.push(Mention {
                        text: normalize_mention(raw, kind),
                        kind,
                        quoted: true,
                        start: s,
                        end: e,
                    });
                }
                protected.push((i, full_end));
                i = full_end;
                continue;
            }
        }
        i += 1;
    }

    let urls: Vec<(usize, usize)> = RE_URL.find_iter(text).map(|m| (m.start(), m.end())).collect();
    let blocked = |s: usize, e: usize| overlaps_any(s, e, &protected) || overlaps_any(s, e, &urls);

    let mut raw: Vec<RawMention> = Vec::new();

    for m in RE_PATH_SLASH.find_iter(text) {
        let s = m.start();
        let mut e = m.end();
        while e > s && matches!(text.as_bytes()[e - 1], b'.' | b'-' | b'_') {
            e -= 1;
        }
        if e <= s || blocked(s, e) {
            continue;
        }
        let tok = &text[s..e];
        if valid_slash_path(tok) {
            raw.push(RawMention {
                start: s,
                end: e,
                text: normalize_mention(tok, MentionKind::Path),
                kind: MentionKind::Path,
            });
        }
    }
    for m in RE_FILE_NAME.find_iter(text) {
        if blocked(m.start(), m.end()) {
            continue;
        }
        let tok = &text[m.start()..m.end()];
        raw.push(RawMention {
            start: m.start(),
            end: m.end(),
            text: normalize_mention(tok, MentionKind::Path),
            kind: MentionKind::Path,
        });
    }
    for m in RE_TABLE_QUALIFIED.find_iter(text) {
        if blocked(m.start(), m.end()) {
            continue;
        }
        let tok = &text[m.start()..m.end()];
        if looks_like_path(tok) {
            continue;
        }
        let Some((a, b)) = tok.split_once('.') else { continue };
        if a.chars().count() < 2 || b.chars().count() < 2 {
            continue;
        }
        raw.push(RawMention {
            start: m.start(),
            end: m.end(),
            text: tok.to_string(),
            kind: MentionKind::Table,
        });
    }
    for caps in RE_TABLE_CONTEXT.captures_iter(text) {
        let Some(m) = caps.get(1) else { continue };
        if blocked(m.start(), m.end()) || m.as_str().chars().count() < 3 {
            continue;
        }
        let tok = m.as_str();
        if looks_like_path(tok) {
            continue;
        }
        raw.push(RawMention {
            start: m.start(),
            end: m.end(),
            text: tok.to_string(),
            kind: MentionKind::Table,
        });
    }
    for m in RE_TABLE_UPPER.find_iter(text) {
        if blocked(m.start(), m.end()) {
            continue;
        }
        raw.push(RawMention {
            start: m.start(),
            end: m.end(),
            text: m.as_str().to_string(),
            kind: MentionKind::Table,
        });
    }
    for m in RE_SNAKE.find_iter(text) {
        if blocked(m.start(), m.end()) {
            continue;
        }
        raw.push(RawMention {
            start: m.start(),
            end: m.end(),
            text: m.as_str().to_string(),
            kind: MentionKind::Symbol,
        });
    }
    for m in RE_CAMEL.find_iter(text) {
        if blocked(m.start(), m.end()) {
            continue;
        }
        raw.push(RawMention {
            start: m.start(),
            end: m.end(),
            text: m.as_str().to_string(),
            kind: MentionKind::Symbol,
        });
    }

    // Le menzioni più lunghe vincono su quelle contenute (percorso intero su `sql.rs`,
    // `dbo.Orders` su `Orders`).
    raw.sort_by(|a, b| a.start.cmp(&b.start).then_with(|| b.end.cmp(&a.end)).then_with(|| kind_rank(a.kind).cmp(&kind_rank(b.kind))));
    let mut taken: Vec<(usize, usize)> = Vec::new();
    for r in raw {
        if overlaps_any(r.start, r.end, &taken) {
            continue;
        }
        taken.push((r.start, r.end));
        mentions.push(Mention { text: r.text, kind: r.kind, quoted: false, start: r.start, end: r.end });
    }
    mentions.sort_by_key(|m| m.start);
    let mut seen = HashSet::new();
    mentions.retain(|m| seen.insert(m.text.clone()));

    let mut deictics: Vec<Deictic> = Vec::new();
    for (re, kind) in [(&*RE_THIS_FILE, DeicticKind::ThisFile), (&*RE_THE_ERROR, DeicticKind::TheError), (&*RE_YESTERDAY, DeicticKind::Yesterday)] {
        for m in re.find_iter(text) {
            if !blocked(m.start(), m.end()) {
                deictics.push(Deictic { kind, start: m.start(), end: m.end() });
            }
        }
    }
    deictics.sort_by_key(|d| d.start);
    let mut seen_kind = HashSet::new();
    deictics.retain(|d| seen_kind.insert(d.kind));

    Extraction { mentions, deictics }
}

struct RawMention {
    start: usize,
    end: usize,
    text: String,
    kind: MentionKind,
}

fn kind_rank(k: MentionKind) -> u8 {
    match k {
        MentionKind::Path => 0,
        MentionKind::Table => 1,
        MentionKind::Symbol => 2,
        MentionKind::Quoted => 3,
    }
}

/// Spazi iniziali e finali tolti da `[s, e)`, con i byte aggiornati; `None` se resta vuoto.
fn trimmed_span(text: &str, s: usize, e: usize) -> Option<(usize, usize)> {
    let inner = &text[s..e];
    let lead = inner.len() - inner.trim_start().len();
    let trail = inner.len() - inner.trim_end().len();
    let s = s + lead;
    let e = e - trail;
    (e > s).then_some((s, e))
}

fn overlaps_any(s: usize, e: usize, spans: &[(usize, usize)]) -> bool {
    spans.iter().any(|&(a, b)| s < b && a < e)
}

fn fence_spans(text: &str) -> Vec<(usize, usize)> {
    let mut spans = Vec::new();
    let mut open: Option<(usize, char)> = None;
    let mut off = 0usize;
    for line in text.split_inclusive('\n') {
        let start = off;
        off += line.len();
        let no_nl = line.strip_suffix('\n').unwrap_or(line);
        let no_cr = no_nl.strip_suffix('\r').unwrap_or(no_nl);
        let trimmed = no_cr.trim_start();
        let Some(first) = trimmed.chars().next() else { continue };
        if first != '`' && first != '~' {
            continue;
        }
        let run = trimmed.chars().take_while(|&c| c == first).count();
        if run < 3 {
            continue;
        }
        match open {
            None => open = Some((start, first)),
            Some((s, c)) if c == first => {
                spans.push((s, off));
                open = None;
            }
            _ => {}
        }
    }
    if let Some((s, _)) = open {
        spans.push((s, text.len()));
    }
    spans
}

fn classify_token(raw: &str) -> MentionKind {
    let t = raw.trim();
    if looks_like_path(strip_line_suffix(t)) {
        MentionKind::Path
    } else if looks_like_table(t) {
        MentionKind::Table
    } else if looks_like_symbol(t) {
        MentionKind::Symbol
    } else {
        MentionKind::Quoted
    }
}

fn normalize_mention(raw: &str, kind: MentionKind) -> String {
    match kind {
        MentionKind::Path => normalize_path(strip_line_suffix(raw.trim())),
        _ => raw.trim().to_string(),
    }
}

fn normalize_path(p: &str) -> String {
    let t = p.trim().replace('\\', "/");
    let mut out = t.as_str();
    while let Some(rest) = out.strip_prefix("./") {
        out = rest;
    }
    out.to_string()
}

/// `src/entity/sql.rs:1446` → `src/entity/sql.rs` (anche `:col`).
pub(super) fn strip_line_suffix(s: &str) -> &str {
    let mut cur = s;
    loop {
        let Some((head, tail)) = cur.rsplit_once(':') else { return cur };
        if !head.is_empty() && !tail.is_empty() && tail.chars().all(|c| c.is_ascii_digit()) {
            cur = head;
        } else {
            return cur;
        }
    }
}

fn has_known_ext(s: &str) -> bool {
    let name = s.rsplit(['/', '\\']).next().unwrap_or(s);
    RE_FILE_NAME.find(name).is_some_and(|m| m.start() == 0 && m.end() == name.len())
}

pub(super) fn is_markdown_path(s: &str) -> bool {
    let low = s.to_ascii_lowercase();
    !s.chars().any(char::is_whitespace) && (low.ends_with(".md") || low.ends_with(".markdown"))
}

pub(super) fn looks_like_path(s: &str) -> bool {
    let s = s.trim();
    if s.is_empty() || s.chars().any(char::is_whitespace) || !s.chars().any(|c| c.is_alphabetic()) {
        return false;
    }
    let t = s.replace('\\', "/");
    if t.contains('/') {
        if has_known_ext(&t) {
            return true;
        }
        return t.starts_with("./") || t.starts_with("../") || t.starts_with('/') || is_drive_path(&t);
    }
    has_known_ext(&t)
}

fn valid_slash_path(tok: &str) -> bool {
    let s = strip_line_suffix(tok.trim());
    if s.is_empty() || s.chars().any(char::is_whitespace) || !s.chars().any(|c| c.is_alphabetic()) {
        return false;
    }
    let t = s.replace('\\', "/");
    has_known_ext(&t) || t.starts_with("./") || t.starts_with("../") || t.starts_with('/') || is_drive_path(&t)
}

fn is_drive_path(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':'
}

fn is_ident(s: &str) -> bool {
    let mut it = s.chars();
    matches!(it.next(), Some(c) if c.is_alphabetic() || c == '_') && it.all(|c| c.is_alphanumeric() || c == '_')
}

fn looks_like_symbol(s: &str) -> bool {
    is_ident(s.trim())
}

fn looks_like_table(s: &str) -> bool {
    let s = s.trim();
    if let Some((a, b)) = s.split_once('.')
        && !b.contains('.')
        && is_ident(a)
        && is_ident(b)
        && a.chars().count() >= 2
        && b.chars().count() >= 2
        && !has_known_ext(s)
    {
        return true;
    }
    RE_TABLE_UPPER.find(s).is_some_and(|m| m.start() == 0 && m.end() == s.len())
}

// ---------------------------------------------------------------------------------------------
// Candidati e riferimenti
// ---------------------------------------------------------------------------------------------

/// Da dove viene un candidato.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum CandidateKind {
    /// File del workspace (menzione di percorso).
    File,
    /// Definizione di simbolo nell'indice.
    Symbol(SymbolKind),
    /// Occorrenza di testo o uso (non una definizione).
    Text,
    /// Voce del catalogo SQL.
    Table { schema: Option<String>, kind: ObjKind },
}

/// Possibile bersaglio di una menzione.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Candidate {
    pub name: String,
    /// Percorso relativo con `/`; `None` per le tabelle.
    pub file: Option<String>,
    /// Riga 0-based; `None` per i file senza riga.
    pub line: Option<u32>,
    /// Colonna in byte 0-based.
    pub col: u32,
    pub kind: CandidateKind,
}

impl Candidate {
    /// Definizione o uso di un simbolo.
    pub fn symbol(name: impl Into<String>, file: impl Into<String>, line: u32, col: u32, kind: SymbolKind) -> Candidate {
        let file = normalize_path(&file.into());
        Candidate {
            name: name.into(),
            file: Some(file),
            line: Some(line),
            col,
            kind: CandidateKind::Symbol(kind),
        }
    }

    /// File del workspace (senza riga).
    pub fn file(path: impl Into<String>) -> Candidate {
        let path = normalize_path(&path.into());
        let name = path.rsplit('/').next().unwrap_or(&path).to_string();
        Candidate { name, file: Some(path), line: None, col: 0, kind: CandidateKind::File }
    }

    /// Voce del catalogo SQL.
    pub fn table(schema: Option<&str>, name: impl Into<String>, kind: ObjKind) -> Candidate {
        Candidate {
            name: name.into(),
            file: None,
            line: None,
            col: 0,
            kind: CandidateKind::Table { schema: schema.map(str::to_string), kind },
        }
    }

    /// Candidato da un risultato dell'indice (`Found` del boundary). Il nome si allarga
    /// all'identificatore intero attorno all'occorrenza (`parse` in `parse_status()`).
    pub fn from_hit(hit: &Hit, def: Option<SymbolKind>) -> Candidate {
        let file = match &hit.origin {
            Origin::Disk(p) => normalize_path(p),
            Origin::Unsaved(p) => normalize_path(&p.to_string_lossy()),
        };
        let name = hit_name(hit);
        let col = hit.start;
        let kind = match def {
            Some(k) => CandidateKind::Symbol(k),
            None => CandidateKind::Text,
        };
        Candidate { name, file: Some(file), line: Some(hit.line), col, kind }
    }

    /// Posizione leggibile (`file:riga` 1-based, `schema.tabella`, ...).
    pub fn label(&self) -> String {
        match (&self.kind, &self.file) {
            (CandidateKind::Table { schema: Some(s), .. }, None) => format!("{s}.{}", self.name),
            (_, Some(f)) => match self.line {
                Some(l) => format!("{f}:{}", l.saturating_add(1)),
                None => f.clone(),
            },
            _ => self.name.clone(),
        }
    }

    /// Riferimento da mettere nel «Dopo».
    pub fn reference(&self) -> Reference {
        match &self.kind {
            CandidateKind::Table { schema, kind } => {
                Reference::Table { schema: schema.clone(), name: self.name.clone(), kind: *kind }
            }
            _ => match &self.file {
                Some(path) => Reference::File {
                    path: path.clone(),
                    line: self.line,
                    col: matches!(self.kind, CandidateKind::Symbol(_) | CandidateKind::Text).then_some(self.col),
                },
                None => Reference::File { path: self.name.clone(), line: self.line, col: None },
            },
        }
    }
}

/// Riferimento risolto, da aggiungere al «Dopo».
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Reference {
    /// Posizione in un file del workspace; `line` 0-based.
    File { path: String, line: Option<u32>, col: Option<u32> },
    /// Voce del catalogo SQL.
    Table { schema: Option<String>, name: String, kind: ObjKind },
    /// Commit di git.
    Commit { hash: String, date: String, subject: String },
    /// Errore preso da un pane.
    PaneError { pane: u32, line: Option<u32>, text: String },
}

impl Reference {
    /// Testo mostrato all'utente (`src/entity/sql.rs:1985`, `dbo.orders`, `abc1234 correzione`).
    pub fn label(&self) -> String {
        match self {
            Reference::File { path, line: Some(l), .. } => format!("{path}:{}", l.saturating_add(1)),
            Reference::File { path, .. } => path.clone(),
            Reference::Table { schema: Some(s), name, .. } => format!("{s}.{name}"),
            Reference::Table { schema: None, name, .. } => name.clone(),
            Reference::Commit { hash, subject, .. } => {
                let short = &hash[..hash.len().min(7)];
                if subject.is_empty() {
                    short.to_string()
                } else {
                    format!("{short} {subject}")
                }
            }
            Reference::PaneError { pane, text, .. } => {
                let first = text.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("");
                format!("pane {pane}: {first}")
            }
        }
    }
}

/// Nota mostrata nella finestra per una menzione non risolta in modo univoco.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Note {
    /// Più candidati: l'utente sceglie quale mettere nel «Dopo».
    Choose { mention: String, candidates: Vec<Candidate> },
    /// Nessun candidato esatto ma uno vicino (refuso).
    Forse { mention: String, suggestion: Candidate },
}

impl Note {
    /// Titolo della nota: «Scegli» oppure «Forse `nome`».
    pub fn title(&self) -> String {
        match self {
            Note::Choose { .. } => "Scegli".to_string(),
            Note::Forse { suggestion, .. } => format!("Forse `{}`", suggestion.name),
        }
    }
}

/// Esito della risoluzione di una menzione o di un deittico.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Resolution {
    /// Riferimenti certi da aggiungere al «Dopo».
    pub references: Vec<Reference>,
    /// Note per l'utente (ambiguità, refusi).
    pub notes: Vec<Note>,
}

impl Resolution {
    /// Aggiunge un altro esito, senza doppioni.
    pub fn merge(&mut self, other: Resolution) {
        for r in other.references {
            if !self.references.contains(&r) {
                self.references.push(r);
            }
        }
        for n in other.notes {
            if !self.notes.contains(&n) {
                self.notes.push(n);
            }
        }
    }
}

    /// Nome intero dell'identificatore nell'occorrenza di `hit` (`line_text` può essere
    /// accorciato: `line_offset` riporta i byte alla riga).
    fn hit_name(hit: &Hit) -> String {
        let line = hit.line_text.as_str();
        let mut s = (hit.start.saturating_sub(hit.line_offset) as usize).min(line.len());
        let mut e = (hit.end.saturating_sub(hit.line_offset) as usize).min(line.len());
        while s > 0 && !line.is_char_boundary(s) {
            s -= 1;
        }
        while e < line.len() && !line.is_char_boundary(e) {
            e += 1;
        }
        if s > e {
            return String::new();
        }
        let is_id = |c: char| c.is_alphanumeric() || c == '_';
        let mut a = s;
        while a > 0 {
            let Some(prev) = line[..a].chars().next_back() else { break };
            if !is_id(prev) {
                break;
            }
            a -= prev.len_utf8();
        }
        let mut b = e;
        while b < line.len() {
            let Some(next) = line[b..].chars().next() else { break };
            if !is_id(next) {
                break;
            }
            b += next.len_utf8();
        }
        if b > a { line[a..b].to_string() } else { line[s..e].to_string() }
    }

// ---------------------------------------------------------------------------------------------
// Scelta fra i candidati
// ---------------------------------------------------------------------------------------------

/// Risolve una menzione con i candidati esatti e quelli vicini forniti dall'esterno (indice e
/// catalogo SQL). Più candidati esatti: decide il materiale incollato (`pasted`) se uno solo è
/// nominato lì, altrimenti nota «Scegli». Nessun esatto: il nome più vicino entro la soglia di
/// refuso diventa nota «Forse `nome`».
pub fn resolve_candidates(mention: &Mention, exact: &[Candidate], near: &[Candidate], pasted: &str) -> Resolution {
    let exact = dedup_sorted(exact.to_vec());
    if !exact.is_empty() {
        if exact.len() == 1 {
            return Resolution { references: vec![exact[0].reference()], notes: Vec::new() };
        }
        if let Some(pick) = pasted_pick(&exact, pasted) {
            return Resolution { references: vec![pick.reference()], notes: Vec::new() };
        }
        return Resolution {
            references: Vec::new(),
            notes: vec![Note::Choose { mention: mention.text.clone(), candidates: exact }],
        };
    }

    let near = dedup_sorted(near.to_vec());
    if near.is_empty() {
        return Resolution::default();
    }
    let query = mention.text.rsplit('.').next().unwrap_or(&mention.text);
    let mut best: Option<(usize, Candidate)> = None;
    for c in near {
        let Some(d) = typo_distance(query, &c.name) else { continue };
        let better = match &best {
            None => true,
            Some((bd, bc)) => d < *bd || (d == *bd && c < *bc),
        };
        if better {
            best = Some((d, c));
        }
    }
    match best {
        Some((_, suggestion)) => Resolution {
            references: Vec::new(),
            notes: vec![Note::Forse { mention: mention.text.clone(), suggestion }],
        },
        None => Resolution::default(),
    }
}

/// Risolve una menzione di percorso fra i file del workspace (`paths` relativi con `/`), usando
/// l'indice fuzzy di `entity::index::fuzzy` per il refuso.
pub fn resolve_file(mention: &Mention, paths: &[String], pasted: &str) -> Resolution {
    let q = normalize_path(strip_line_suffix(mention.text.trim()));
    let ql = q.to_lowercase();
    let mut exact: Vec<Candidate> = Vec::new();
    for p in paths {
        let pn = normalize_path(p);
        let pl = pn.to_lowercase();
        let base = pl.rsplit('/').next().unwrap_or(&pl);
        let hit = pl == ql || pl.ends_with(&format!("/{ql}")) || (!ql.contains('/') && base == ql);
        if hit {
            exact.push(Candidate::file(pn));
        }
    }
    let exact = dedup_sorted(exact);
    if !exact.is_empty() {
        if exact.len() == 1 {
            return Resolution { references: vec![exact[0].reference()], notes: Vec::new() };
        }
        if let Some(pick) = pasted_pick(&exact, pasted) {
            return Resolution { references: vec![pick.reference()], notes: Vec::new() };
        }
        return Resolution {
            references: Vec::new(),
            notes: vec![Note::Choose { mention: mention.text.clone(), candidates: exact }],
        };
    }
    let ranked = fuzzy::rank(&q, paths.iter().map(String::as_str), 5);
    let Some(top) = ranked.first() else {
        return Resolution::default();
    };
    let path = &paths[top.index as usize];
    let suggestion = Candidate::file(normalize_path(path));
    Resolution {
        references: Vec::new(),
        notes: vec![Note::Forse { mention: mention.text.clone(), suggestion }],
    }
}

/// Candidati esatti del catalogo SQL (tabelle e viste già lette) per la menzione o il nome.
pub fn table_candidates(cat: &Catalog, query: &str) -> Vec<Candidate> {
    let (want_schema, want_name) = match query.rsplit_once('.') {
        Some((s, n)) if !s.is_empty() && !n.is_empty() => (Some(s), n),
        _ => (None, query),
    };
    let want_l = want_name.to_lowercase();
    let mut out = Vec::new();
    for schema in &cat.schemas {
        if let Some(ws) = want_schema
            && !schema.name.eq_ignore_ascii_case(ws)
        {
            continue;
        }
        collect_tables(schema, Some(&want_l), &mut out);
    }
    dedup_sorted(out)
}

/// Risolve una menzione di tabella nel catalogo SQL: esatta (una o più, anche fra schemi diversi)
/// o, se non c'è, il nome di tabella più vicino come refuso.
pub fn resolve_table(mention: &Mention, cat: &Catalog, pasted: &str) -> Resolution {
    let exact = table_candidates(cat, &mention.text);
    if !exact.is_empty() {
        return resolve_candidates(mention, &exact, &[], pasted);
    }
    let mut all = Vec::new();
    for schema in &cat.schemas {
        collect_tables(schema, None, &mut all);
    }
    let all = dedup_sorted(all);
    resolve_candidates(mention, &[], &all, pasted)
}

fn collect_tables(schema: &crate::entity::sql_catalog::Schema, want_l: Option<&str>, out: &mut Vec<Candidate>) {
    let matches = |obj: &Obj| want_l.is_none_or(|w| obj.name.to_lowercase() == w);
    for folder in &schema.folders {
        if !folder.kind.has_columns() {
            continue;
        }
        if let Load::Ready(items) = &folder.items {
            for obj in items.iter().filter(|o| matches(o)) {
                out.push(Candidate::table(Some(&schema.name), &obj.name, folder.kind));
            }
        }
    }
    for lookup in &schema.lookups {
        if let Load::Ready(page) = &lookup.found {
            for obj in page.rows.iter().filter(|o| o.kind.has_columns() && matches(o)) {
                out.push(Candidate::table(Some(&schema.name), &obj.name, obj.kind));
            }
        }
    }
}

fn dedup_sorted(mut v: Vec<Candidate>) -> Vec<Candidate> {
    v.sort();
    v.dedup();
    v.sort_by(|a, b| a.label().cmp(&b.label()).then_with(|| a.name.cmp(&b.name)));
    v
}

/// Distanza fra un nome scritto e uno esistente, senza badare alle maiuscole; `None` oltre la
/// soglia di refuso, che cresce con la lunghezza del nome.
pub fn typo_distance(written: &str, name: &str) -> Option<usize> {
    let (nw, nn) = (written.chars().count(), name.chars().count());
    let max = typo_threshold(nw);
    if nw.abs_diff(nn) > max {
        return None;
    }
    let d = edit_distance(&written.to_lowercase(), &name.to_lowercase());
    (d <= max).then_some(d)
}

fn typo_threshold(len: usize) -> usize {
    match len {
        0..=2 => 0,
        3..=5 => 1,
        6..=12 => 2,
        _ => 3,
    }
}

/// Distanza di edit (Damerau-Levenshtein ristretta): sostituzione, inserimento, cancellazione e
/// scambio di due caratteri adiacenti.
fn edit_distance(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    if a.is_empty() {
        return b.len();
    }
    if b.is_empty() {
        return a.len();
    }
    let mut prev2 = vec![0usize; b.len() + 1];
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    let mut cur = vec![0usize; b.len() + 1];
    for i in 1..=a.len() {
        cur[0] = i;
        for j in 1..=b.len() {
            let cost = usize::from(a[i - 1] != b[j - 1]);
            let mut d = (prev[j] + 1).min(cur[j - 1] + 1).min(prev[j - 1] + cost);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                d = d.min(prev2[j - 2] + 1);
            }
            cur[j] = d;
        }
        std::mem::swap(&mut prev2, &mut prev);
        std::mem::swap(&mut prev, &mut cur);
    }
    prev[b.len()]
}

/// Il materiale incollato decide fra più candidati se nomina uno solo di essi (percorso, modulo
/// `entity::sql`, nome di file, oppure `schema.tabella`).
fn pasted_pick(candidates: &[Candidate], pasted: &str) -> Option<Candidate> {
    if pasted.trim().is_empty() {
        return None;
    }
    let mut best: Option<(usize, i32)> = None;
    let mut ties = 0usize;
    for (i, c) in candidates.iter().enumerate() {
        let score = pasted_evidence(c, pasted);
        if score <= 0 {
            continue;
        }
        match best {
            None => {
                best = Some((i, score));
                ties = 1;
            }
            Some((_, b)) if score > b => {
                best = Some((i, score));
                ties = 1;
            }
            Some((_, b)) if score == b => ties += 1,
            _ => {}
        }
    }
    if ties == 1 {
        best.map(|(i, _)| candidates[i].clone())
    } else {
        None
    }
}

fn pasted_evidence(c: &Candidate, pasted: &str) -> i32 {
    let p = pasted.to_lowercase().replace('\\', "/");
    match &c.kind {
        CandidateKind::Table { schema, .. } => {
            let mut score = 0;
            if let Some(s) = schema {
                let q = format!("{}.{}", s, c.name).to_lowercase();
                if contains_token(&p, &q) {
                    score += 70;
                }
            }
            if c.name.chars().count() >= 4 && contains_token(&p, &c.name.to_lowercase()) {
                score += 30;
            }
            score
        }
        _ => {
            let Some(file) = &c.file else { return 0 };
            let f = file.to_lowercase().replace('\\', "/");
            let f = f.trim_start_matches("./");
            let mut score = 0;
            if contains_token(&p, f) {
                score += 100;
            }
            if let Some(parts) = module_parts(f) {
                for i in 0..parts.len().saturating_sub(1) {
                    let suffix = parts[i..].join("::");
                    if contains_token(&p, &suffix) {
                        score += if i == 0 { 80 } else { 60 };
                        break;
                    }
                }
            }
            let name = f.rsplit('/').next().unwrap_or(f);
            if name.contains('.') && contains_token(&p, name) {
                score += 50;
            }
            score
        }
    }
}

/// `src/entity/sql.rs` → `["entity", "sql"]` (toglie la radice sorgente e l'estensione).
fn module_parts(file: &str) -> Option<Vec<String>> {
    let stem = match file.rsplit_once('.') {
        Some((s, ext)) if !s.is_empty() && !ext.contains('/') => s,
        _ => file,
    };
    let mut parts: Vec<String> = stem.split('/').filter(|p| !p.is_empty()).map(str::to_string).collect();
    if matches!(parts.first().map(String::as_str), Some("src" | "lib" | "crates")) {
        parts.remove(0);
    }
    (parts.len() >= 2).then_some(parts)
}

/// `needle` compare in `hay` (entrambi già minuscoli) con confini non alfanumerici.
fn contains_token(hay: &str, needle: &str) -> bool {
    if needle.is_empty() {
        return false;
    }
    let word = |c: char| c.is_alphanumeric() || c == '_';
    hay.match_indices(needle).any(|(i, _)| {
        let before = hay[..i].chars().next_back();
        let after = hay[i + needle.len()..].chars().next();
        !before.is_some_and(word) && !after.is_some_and(word)
    })
}

// ---------------------------------------------------------------------------------------------
// Deittici
// ---------------------------------------------------------------------------------------------

/// Errore osservato in un pane (o in una shell della stessa cartella).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PaneError {
    pub pane: u32,
    /// Riga 0-based nel pane, se nota.
    pub line: Option<u32>,
    pub text: String,
}

/// Commit letto da git con i file toccati (percorsi relativi, `/`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Commit {
    pub hash: String,
    /// `YYYY-MM-DD`.
    pub date: String,
    pub subject: String,
    pub files: Vec<String>,
}

impl Commit {
    pub fn short_hash(&self) -> &str {
        let n = self.hash.len().min(7);
        &self.hash[..n]
    }
}

/// Fatti di sessione per i deittici, forniti dal control (che sa documento attivo, errori dei pane
/// e commit letti da git).
#[derive(Clone, Copy, Debug, Default)]
pub struct DeicticContext<'a> {
    /// Documento attivo nell'editor, percorso relativo al workspace.
    pub active_file: Option<&'a str>,
    /// Ultimo errore nel pane di destinazione.
    pub target_error: Option<&'a PaneError>,
    /// Ultimi errori delle shell nella stessa cartella del pane di destinazione.
    pub folder_errors: &'a [PaneError],
    /// Commit del giorno prima, anche di file non citati (si filtra qui).
    pub yesterday_commits: &'a [Commit],
}

/// Risolve un deittico; `cited_files` sono i file già risolti dalle menzioni del prompt (servono a
/// «ieri»).
pub fn resolve_deictic(kind: DeicticKind, ctx: &DeicticContext<'_>, cited_files: &[String]) -> Resolution {
    match kind {
        DeicticKind::ThisFile => match ctx.active_file.map(str::trim).filter(|s| !s.is_empty()) {
            Some(path) => Resolution {
                references: vec![Reference::File { path: normalize_path(path), line: None, col: None }],
                notes: Vec::new(),
            },
            None => Resolution::default(),
        },
        DeicticKind::TheError => {
            let pick = ctx
                .target_error
                .filter(|e| !e.text.trim().is_empty())
                .or_else(|| ctx.folder_errors.iter().find(|e| !e.text.trim().is_empty()));
            match pick {
                Some(e) => Resolution {
                    references: vec![Reference::PaneError {
                        pane: e.pane,
                        line: e.line,
                        text: e.text.trim().to_string(),
                    }],
                    notes: Vec::new(),
                },
                None => Resolution::default(),
            }
        }
        DeicticKind::Yesterday => {
            let cited: Vec<String> = cited_files.iter().map(|f| normalize_path(f)).filter(|f| !f.is_empty()).collect();
            let mut references = Vec::new();
            for c in ctx.yesterday_commits {
                let touches = if cited.is_empty() {
                    true
                } else {
                    c.files.iter().any(|f| {
                        let cf = normalize_path(f);
                        cited.iter().any(|q| path_matches(&cf, q))
                    })
                };
                if touches {
                    let r = Reference::Commit { hash: c.hash.clone(), date: c.date.clone(), subject: c.subject.clone() };
                    if !references.contains(&r) {
                        references.push(r);
                    }
                }
            }
            Resolution { references, notes: Vec::new() }
        }
    }
}

/// Risolve tutti i deittici presenti nell'estrazione.
pub fn resolve_deictics(extraction: &Extraction, ctx: &DeicticContext<'_>, cited_files: &[String]) -> Resolution {
    let mut out = Resolution::default();
    for d in &extraction.deictics {
        out.merge(resolve_deictic(d.kind, ctx, cited_files));
    }
    out
}

fn path_matches(file: &str, cited: &str) -> bool {
    let f = file.to_lowercase();
    let c = cited.to_lowercase();
    f == c
        || f.ends_with(&format!("/{c}"))
        || (!c.contains('/') && f.rsplit('/').next().is_some_and(|n| n == c))
}

/// Data `YYYY-MM-DD` del giorno prima, dal tempo Unix e dallo scarto del fuso locale in secondi.
pub fn yesterday_date(now_unix: i64, utc_offset_secs: i64) -> String {
    let local = now_unix.saturating_add(utc_offset_secs);
    let days = local.div_euclid(86_400) - 1;
    let (y, m, d) = civil_from_days(days);
    format!("{y:04}-{m:02}-{d:02}")
}

/// Giorno civile (anno, mese, giorno) dal numero di giorni dall'epoca (algoritmo `civil_from_days`).
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m as u32, d as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markdown_files_are_paths_with_or_without_anchor() {
        for (text, want) in [
            ("la sezione Misure di ARCHITETTURA.md.", "ARCHITETTURA.md"),
            ("leggi ARCHITETTURA.md#misure", "ARCHITETTURA.md"),
            ("leggi docs/ARCHITETTURA.md#misure", "docs/ARCHITETTURA.md"),
            ("leggi `docs/ARCHITETTURA.md#misure`", "docs/ARCHITETTURA.md"),
            ("leggi `README.md`", "README.md"),
        ] {
            let m = extract(text).mentions;
            assert_eq!(m.len(), 1, "{text}: {m:?}");
            assert_eq!((m[0].text.as_str(), m[0].kind, &text[m[0].start..m[0].end]), (want, MentionKind::Path, want), "{text}");
        }
        // URL con ancora e numero di issue non sono file.
        assert!(extract("vedi https://a.it/x.md#misure e la issue #151").mentions.is_empty());
    }
    use crate::entity::sql_catalog::{Answer, Branch, ObjKind, Page, Schemas};

    fn m(text: &str) -> Mention {
        Mention { text: text.to_string(), kind: MentionKind::Symbol, quoted: true, start: 0, end: text.len() }
    }

    fn sym(name: &str, file: &str, line0: u32, kind: SymbolKind) -> Candidate {
        Candidate::symbol(name, file, line0, 0, kind)
    }

    fn labels(r: &Resolution) -> Vec<String> {
        r.references.iter().map(Reference::label).collect()
    }

    #[test]
    fn estrae_backtick_simboli_parole_e_tabelle() {
        let text = "Guarda `split_plsql_units` in src/entity/sql.rs, il tipo IndexRegistry, \
                    file_tree, dbo.Orders e ORDER_ITEMS; anche `parse_staus` e `cargo test sql::`.";
        let ex = extract(text);
        let got: Vec<(&str, MentionKind, bool)> = ex.mentions.iter().map(|m| (m.text.as_str(), m.kind, m.quoted)).collect();
        assert_eq!(
            got,
            [
                ("split_plsql_units", MentionKind::Symbol, true),
                ("src/entity/sql.rs", MentionKind::Path, false),
                ("IndexRegistry", MentionKind::Symbol, false),
                ("file_tree", MentionKind::Symbol, false),
                ("dbo.Orders", MentionKind::Table, false),
                ("ORDER_ITEMS", MentionKind::Table, false),
                ("parse_staus", MentionKind::Symbol, true),
                ("cargo test sql::", MentionKind::Quoted, true),
            ]
        );
    }

    #[test]
    fn estrazione_normalizza_percorsi_e_salta_rumore() {
        let text = "Vedi `./src\\entity\\sql.rs:1446` e Cargo.toml; e.g. https://example.com/a/b.rs e 1/2.";
        let ex = extract(text);
        let got: Vec<(&str, MentionKind)> = ex.mentions.iter().map(|m| (m.text.as_str(), m.kind)).collect();
        assert_eq!(got, [("src/entity/sql.rs", MentionKind::Path), ("Cargo.toml", MentionKind::Path)]);
    }

    #[test]
    fn estrazione_salta_i_blocchi_di_codice() {
        let text = "Prima `split` poi\n```rust\nlet parse_status = 1;\n```\nma non `parse_status`.";
        let ex = extract(text);
        let got: Vec<&str> = ex.mentions.iter().map(|m| m.text.as_str()).collect();
        assert_eq!(got, ["split", "parse_status"]);
    }

    #[test]
    fn estrae_deittici_solo_fuori_dai_backtick() {
        let text = "Guarda questo file, sistema l’errore e dimmi le modifiche di ieri; \
                    `questo file` qui è solo codice.";
        let ex = extract(text);
        let kinds: Vec<DeicticKind> = ex.deictics.iter().map(|d| d.kind).collect();
        assert_eq!(kinds, [DeicticKind::ThisFile, DeicticKind::TheError, DeicticKind::Yesterday]);
        assert_eq!(extract("`ieri`").deictics, []);
        assert_eq!(extract("ieri").deictics[0].kind, DeicticKind::Yesterday);
    }

    #[test]
    fn estrae_tabelle_dal_contesto() {
        let ex = extract("Guarda la tabella clienti e le viste dbo.ordini.");
        let got: Vec<(&str, MentionKind)> = ex.mentions.iter().map(|m| (m.text.as_str(), m.kind)).collect();
        assert_eq!(got, [("clienti", MentionKind::Table), ("dbo.ordini", MentionKind::Table)]);
    }

    #[test]
    fn simbolo_unico_diventa_riferimento_file_riga() {
        let mention = m("split_plsql_units");
        let c = sym("split_plsql_units", "src/entity/sql.rs", 1984, SymbolKind::Fn);
        let r = resolve_candidates(&mention, &[c], &[], "");
        assert_eq!(labels(&r), ["src/entity/sql.rs:1985"]);
        assert!(r.notes.is_empty());
    }

    #[test]
    fn simbolo_ambiguo_scegli_con_tre_candidati() {
        let mention = m("split");
        let cs = [
            sym("split", "src/entity/sql.rs", 1445, SymbolKind::Fn),
            sym("split", "src/entity/layout.rs", 78, SymbolKind::Fn),
            sym("split", "src/control/app/panes.rs", 146, SymbolKind::Fn),
        ];
        let r = resolve_candidates(&mention, &cs, &[], "");
        assert!(r.references.is_empty());
        assert_eq!(r.notes.len(), 1);
        let Note::Choose { candidates, .. } = &r.notes[0] else { panic!("attesa nota Scegli") };
        assert_eq!(r.notes[0].title(), "Scegli");
        let got: Vec<String> = candidates.iter().map(Candidate::label).collect();
        assert_eq!(
            got,
            ["src/control/app/panes.rs:147", "src/entity/layout.rs:79", "src/entity/sql.rs:1446"]
        );
    }

    #[test]
    fn materiale_incollato_decide_fra_i_candidati() {
        let mention = m("split");
        let cs = [
            sym("split", "src/entity/sql.rs", 1445, SymbolKind::Fn),
            sym("split", "src/entity/layout.rs", 78, SymbolKind::Fn),
            sym("split", "src/control/app/panes.rs", 146, SymbolKind::Fn),
        ];
        let pasted = "error[E0599]: no function `split` found in `entity::sql`\n  --> src\\entity\\sql.rs:1446:1";
        let r = resolve_candidates(&mention, &cs, &[], pasted);
        assert_eq!(labels(&r), ["src/entity/sql.rs:1446"]);
        assert!(r.notes.is_empty());
        // Materiale che non nomina nessuno: resta la scelta.
        let r = resolve_candidates(&mention, &cs, &[], "un log qualsiasi");
        assert_eq!(r.notes.len(), 1);
        assert!(matches!(r.notes[0], Note::Choose { .. }));
    }

    #[test]
    fn refuso_diventa_forse_col_nome_piu_vicino() {
        let mention = m("parse_staus");
        let near = [
            sym("parse_status", "src/boundary/system/git.rs", 182, SymbolKind::Fn),
            sym("parse_run", "src/entity/sql.rs", 10, SymbolKind::Fn),
        ];
        let r = resolve_candidates(&mention, &[], &near, "");
        assert!(r.references.is_empty());
        let Note::Forse { suggestion, .. } = &r.notes[0] else { panic!("attesa nota Forse") };
        assert_eq!(r.notes[0].title(), "Forse `parse_status`");
        assert_eq!(suggestion.label(), "src/boundary/system/git.rs:183");
        // Troppo lontano: nessuna nota.
        let r = resolve_candidates(&m("zzzzzzzz"), &[], &near, "");
        assert!(r.notes.is_empty() && r.references.is_empty());
    }

    #[test]
    fn percorso_unico_e_ambiguo() {
        let paths = vec!["src/entity/sql.rs".to_string(), "tests/sql.rs".to_string()];
        let mention = Mention { text: "src/entity/sql.rs".into(), kind: MentionKind::Path, quoted: false, start: 0, end: 17 };
        let r = resolve_file(&mention, &paths, "");
        assert_eq!(labels(&r), ["src/entity/sql.rs"]);

        let mention = Mention { text: "sql.rs".into(), kind: MentionKind::Path, quoted: false, start: 0, end: 6 };
        let r = resolve_file(&mention, &paths, "");
        assert!(r.references.is_empty());
        assert_eq!(r.notes[0].title(), "Scegli");
        // Il materiale incollato nomina un percorso: sceglie quello.
        let r = resolve_file(&mention, &paths, "panico in src/entity/sql.rs:12");
        assert_eq!(labels(&r), ["src/entity/sql.rs"]);

        // Refuso di percorso: fuzzy.
        let typo = Mention { text: "src/entty/sql.rs".into(), kind: MentionKind::Path, quoted: false, start: 0, end: 17 };
        let r = resolve_file(&typo, &paths, "");
        assert_eq!(r.notes[0].title(), "Forse `sql.rs`");
        let Note::Forse { suggestion, .. } = &r.notes[0] else { panic!() };
        assert_eq!(suggestion.label(), "src/entity/sql.rs");
    }

    #[test]
    fn catalogo_sql_tabelle_e_schemi() {
        let mut cat = Catalog::new(Schemas { names: vec!["dbo".into(), "sales".into()], default: "dbo".into(), engine: crate::entity::sql::Engine::SqlServer });
        for (schema, rows) in [
            ("dbo", vec![("clienti", ObjKind::Table), ("v_ordini", ObjKind::View)]),
            ("sales", vec![("clienti", ObjKind::Table)]),
        ] {
            let b = Branch::first(schema, ObjKind::Table, "");
            cat.apply(&b, Answer::Page(Page { rows: rows.iter().map(|&(n, k)| Obj { name: n.into(), kind: k, parent: String::new() }).collect(), more: false }));
        }
        // La seconda cartella (View) non è stata riempita: la tabella dbo.clienti c'è.
        let cs = table_candidates(&cat, "dbo.clienti");
        assert_eq!(cs.len(), 1);
        assert_eq!(cs[0].label(), "dbo.clienti");
        let mention = Mention { text: "dbo.clienti".into(), kind: MentionKind::Table, quoted: false, start: 0, end: 11 };
        let r = resolve_table(&mention, &cat, "");
        assert_eq!(labels(&r), ["dbo.clienti"]);
        // Senza schema, stesso nome in due schemi: Scegli.
        let cs = table_candidates(&cat, "clienti");
        assert_eq!(cs.iter().map(Candidate::label).collect::<Vec<_>>(), ["dbo.clienti", "sales.clienti"]);
        let mention = Mention { text: "clienti".into(), kind: MentionKind::Table, quoted: false, start: 0, end: 7 };
        let r = resolve_table(&mention, &cat, "");
        assert_eq!(r.notes[0].title(), "Scegli");
        // Refuso sul nome della tabella.
        let mention = Mention { text: "clientii".into(), kind: MentionKind::Table, quoted: false, start: 0, end: 8 };
        let r = resolve_table(&mention, &cat, "");
        assert!(r.notes.iter().any(|n| n.title() == "Forse `clienti`"));
    }

    #[test]
    fn deittico_questo_file_segue_il_documento_attivo() {
        let ctx = DeicticContext { active_file: Some("src/entity/sql.rs"), ..Default::default() };
        let r = resolve_deictic(DeicticKind::ThisFile, &ctx, &[]);
        assert_eq!(labels(&r), ["src/entity/sql.rs"]);
        let r = resolve_deictic(DeicticKind::ThisFile, &DeicticContext::default(), &[]);
        assert!(r.references.is_empty());
    }

    #[test]
    fn deittico_errore_preferisce_il_pane_di_destinazione() {
        let target = PaneError { pane: 3, line: Some(10), text: "thread 'main' panicked at src/entity/sql.rs:2014".into() };
        let shell = PaneError { pane: 4, line: None, text: "error: test failed".into() };
        let shells = [shell];
        let ctx = DeicticContext { target_error: Some(&target), folder_errors: &shells, ..Default::default() };
        let r = resolve_deictic(DeicticKind::TheError, &ctx, &[]);
        assert_eq!(r.references.len(), 1);
        let Reference::PaneError { pane, line, text } = &r.references[0] else { panic!() };
        assert_eq!((*pane, *line, text.as_str()), (3, Some(10), "thread 'main' panicked at src/entity/sql.rs:2014"));
        assert!(r.references[0].label().starts_with("pane 3: thread 'main' panicked"));
        // Senza errore nel pane di destinazione si ripiega sulle shell della stessa cartella.
        let ctx = DeicticContext { target_error: None, folder_errors: &shells, ..Default::default() };
        let r = resolve_deictic(DeicticKind::TheError, &ctx, &[]);
        assert_eq!(labels(&r), ["pane 4: error: test failed"]);
    }

    #[test]
    fn deittico_ieri_filtra_i_commit_sui_file_citati() {
        let commits = [
            Commit { hash: "1111111aaaaaaaa".into(), date: "2026-12-21".into(), subject: "split sql".into(), files: vec!["src/entity/sql.rs".into(), "src/entity/sql_catalog.rs".into()] },
            Commit { hash: "2222222bbbbbbbb".into(), date: "2026-12-21".into(), subject: "tema".into(), files: vec!["src/entity/theme.rs".into()] },
        ];
        let ctx = DeicticContext { yesterday_commits: &commits, ..Default::default() };
        let cited = vec!["src/entity/sql.rs".to_string()];
        let r = resolve_deictic(DeicticKind::Yesterday, &ctx, &cited);
        assert_eq!(labels(&r), ["1111111 split sql"]);
        // Senza file citati restano tutti i commit del giorno prima.
        let r = resolve_deictic(DeicticKind::Yesterday, &ctx, &[]);
        assert_eq!(r.references.len(), 2);
        // Anche un nome di file senza cartella trova il percorso relativo del commit.
        let r = resolve_deictic(DeicticKind::Yesterday, &ctx, &["sql.rs".into()]);
        assert_eq!(labels(&r), ["1111111 split sql"]);
    }

    #[test]
    fn deittici_tutti_insieme() {
        let text = "guarda questo file, sistema l'errore e dimmi ieri";
        let ex = extract(text);
        let target = PaneError { pane: 1, line: None, text: "panic".into() };
        let commits = [Commit { hash: "abcdef0123".into(), date: "2026-12-21".into(), subject: "x".into(), files: vec!["a.rs".into()] }];
        let ctx = DeicticContext { active_file: Some("a.rs"), target_error: Some(&target), folder_errors: &[], yesterday_commits: &commits };
        let r = resolve_deictics(&ex, &ctx, &["a.rs".into()]);
        assert_eq!(r.references.len(), 3);
        assert_eq!(labels(&r), ["a.rs", "pane 1: panic", "abcdef0 x"]);
    }

    #[test]
    fn candidate_da_hit_dell_indice() {
        let hit = Hit {
            origin: Origin::Disk("src/entity/sql.rs".into()),
            line: 1984,
            start: 3,
            end: 20,
            line_text: "fn split_plsql_units() {".into(),
            line_offset: 0,
            block_end: None,
        };
        let c = Candidate::from_hit(&hit, Some(SymbolKind::Fn));
        assert_eq!((c.name.as_str(), c.label().as_str()), ("split_plsql_units", "src/entity/sql.rs:1985"));
        // Occorrenza parziale di una ricerca testuale: il nome si allarga all'identificatore.
        let partial = Hit { start: 0, end: 5, line_text: "parse_status()".into(), ..hit.clone() };
        assert_eq!(Candidate::from_hit(&partial, None).name, "parse_status");
    }

    #[test]
    fn data_di_ieri_e_cambi_di_anno() {
        assert_eq!(yesterday_date(86_400, 0), "1970-01-01");
        assert_eq!(yesterday_date(0, 3600), "1969-12-31");
        assert_eq!(yesterday_date(951_868_800, 0), "2000-02-29");
    }

    #[test]
    fn distanza_di_edit_e_soglia() {
        assert_eq!(edit_distance("parse_staus", "parse_status"), 1);
        assert_eq!(edit_distance("splt", "split"), 1);
        assert_eq!(edit_distance("abc", "xyz"), 3);
        assert_eq!(typo_threshold(2), 0);
        assert_eq!(typo_threshold(5), 1);
        assert_eq!(typo_threshold(11), 2);
    }

    #[test]
    fn merge_senza_doppioni() {
        let r = Reference::File { path: "a.rs".into(), line: None, col: None };
        let mut a = Resolution { references: vec![r.clone()], notes: vec![] };
        a.merge(Resolution { references: vec![r, Reference::File { path: "b.rs".into(), line: None, col: None }], notes: vec![] });
        assert_eq!(a.references.len(), 2);
    }
}
