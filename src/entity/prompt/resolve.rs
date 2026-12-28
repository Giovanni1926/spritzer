//! Riferimenti scritti in un messaggio: estrazione di menzioni e deittici e scelta fra i candidati
//! trovati nell'indice.
//!
//! Puro e senza I/O: definizioni e file li cerca il control nell'indice del workspace e li passa
//! qui. Le righe sono sempre 0-based, come nell'indice; [`Candidate::label`] le mostra 1-based
//! (`file:riga`).

use crate::entity::index::fuzzy;
use crate::entity::index::{Hit, Origin, SymbolKind};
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
}

/// Possibile bersaglio di una menzione.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Candidate {
    pub name: String,
    /// Percorso relativo con `/`.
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

    /// Posizione leggibile (`file:riga` 1-based).
    pub fn label(&self) -> String {
        match (&self.file, self.line) {
            (Some(f), Some(l)) => format!("{f}:{}", l.saturating_add(1)),
            (Some(f), None) => f.clone(),
            (None, _) => self.name.clone(),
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

/// Che cosa si è trovato per una menzione.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Resolved {
    One(Candidate),
    /// Più candidati con quel nome, in ordine di posizione.
    Many(Vec<Candidate>),
    /// Nessuno con quel nome, ma uno vicino (refuso).
    Near(Candidate),
    None,
}

impl Resolved {
    /// `None` se non c'è nessun candidato esatto.
    fn exact(candidates: Vec<Candidate>) -> Option<Self> {
        let mut found = dedup_sorted(candidates);
        match found.len() {
            0 => None,
            1 => found.pop().map(Resolved::One),
            _ => Some(Resolved::Many(found)),
        }
    }
}

/// Risolve una menzione con i candidati esatti e quelli vicini trovati nell'indice. Senza esatti
/// vale il nome più vicino entro la soglia di refuso.
pub fn resolve_candidates(mention: &Mention, exact: &[Candidate], near: &[Candidate]) -> Resolved {
    if let Some(found) = Resolved::exact(exact.to_vec()) {
        return found;
    }
    let query = mention.text.rsplit('.').next().unwrap_or(&mention.text);
    let near = near.iter().filter_map(|c| Some((typo_distance(query, &c.name)?, c)));
    near.min().map_or(Resolved::None, |(_, c)| Resolved::Near(c.clone()))
}

/// Risolve una menzione di percorso fra i file del workspace (`paths` relativi con `/`), usando
/// l'indice fuzzy di `entity::index::fuzzy` per il refuso.
pub fn resolve_file(mention: &Mention, paths: &[String]) -> Resolved {
    let q = normalize_path(strip_line_suffix(mention.text.trim()));
    let ql = q.to_lowercase();
    let named = |p: &&String| {
        let p = normalize_path(p).to_lowercase();
        p == ql || p.ends_with(&format!("/{ql}"))
    };
    if let Some(found) = Resolved::exact(paths.iter().filter(named).map(Candidate::file).collect()) {
        return found;
    }
    match fuzzy::rank(&q, paths.iter().map(String::as_str), 5).first() {
        Some(top) => Resolved::Near(Candidate::file(&paths[top.index as usize])),
        None => Resolved::None,
    }
}

fn dedup_sorted(mut v: Vec<Candidate>) -> Vec<Candidate> {
    v.sort();
    v.dedup();
    v.sort_by(|a, b| a.label().cmp(&b.label()).then_with(|| a.name.cmp(&b.name)));
    // Due definizioni sulla stessa riga danno lo stesso riferimento: sono un candidato solo.
    v.dedup_by(|a, b| a.label() == b.label());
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

    fn m(text: &str) -> Mention {
        Mention { text: text.to_string(), kind: MentionKind::Symbol, quoted: true, start: 0, end: text.len() }
    }

    fn sym(name: &str, file: &str, line0: u32, kind: SymbolKind) -> Candidate {
        Candidate::symbol(name, file, line0, 0, kind)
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
    fn simbolo_unico_o_ambiguo() {
        let one = sym("split_plsql_units", "src/entity/sql.rs", 1984, SymbolKind::Fn);
        let twice = [one.clone(), one.clone()];
        assert_eq!(resolve_candidates(&m("split_plsql_units"), &twice, &[]), Resolved::One(one));
        let cs = [
            sym("split", "src/entity/sql.rs", 1445, SymbolKind::Fn),
            sym("split", "src/entity/layout.rs", 78, SymbolKind::Fn),
            sym("split", "src/control/app/panes.rs", 146, SymbolKind::Fn),
        ];
        let Resolved::Many(candidates) = resolve_candidates(&m("split"), &cs, &[]) else { panic!("tre candidati") };
        let got: Vec<String> = candidates.iter().map(Candidate::label).collect();
        assert_eq!(got, ["src/control/app/panes.rs:147", "src/entity/layout.rs:79", "src/entity/sql.rs:1446"]);
    }

    #[test]
    fn un_refuso_trova_il_nome_piu_vicino() {
        let near = [
            sym("parse_run", "src/entity/sql.rs", 10, SymbolKind::Fn),
            sym("parse_status", "src/boundary/system/git.rs", 182, SymbolKind::Fn),
        ];
        assert_eq!(resolve_candidates(&m("parse_staus"), &[], &near), Resolved::Near(near[1].clone()));
        assert_eq!(resolve_candidates(&m("zzzzzzzz"), &[], &near), Resolved::None, "troppo lontano");
    }

    #[test]
    fn percorso_unico_ambiguo_o_con_un_refuso() {
        let paths = ["src/entity/sql.rs".to_string(), "tests/sql.rs".to_string()];
        let file = |text: &str| resolve_file(&Mention { kind: MentionKind::Path, quoted: false, ..m(text) }, &paths);
        let sql = Candidate::file("src/entity/sql.rs");
        assert_eq!(file("src/entity/sql.rs"), Resolved::One(sql.clone()));
        assert_eq!(file("Entity/SQL.rs:12"), Resolved::One(sql.clone()));
        assert_eq!(file("sql.rs"), Resolved::Many(vec![sql.clone(), Candidate::file("tests/sql.rs")]));
        assert_eq!(file("src/entty/sql.rs"), Resolved::Near(sql));
        assert_eq!(file("zzz.txt"), Resolved::None);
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
    fn distanza_di_edit_e_soglia() {
        assert_eq!(edit_distance("parse_staus", "parse_status"), 1);
        assert_eq!(edit_distance("splt", "split"), 1);
        assert_eq!(edit_distance("abc", "xyz"), 3);
        assert_eq!(typo_threshold(2), 0);
        assert_eq!(typo_threshold(5), 1);
        assert_eq!(typo_threshold(11), 2);
    }
}
