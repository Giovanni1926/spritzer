//! Controllo dei file di istruzioni (studio finestra del prompt, I-23).
//!
//! Funzioni pure che lavorano sul testo del file (CLAUDE.md, AGENTS.md, skill, memoria) e sui
//! fatti del workspace forniti dal chiamante (indice dei file e dei simboli, peso dei file):
//! - peso per sezione in token, con il rapporto misurato per il Markdown italiano (I-01);
//! - confronto fra copie: impronta del file intero, poi sezione per sezione con diff per righe;
//! - riferimenti a file o simboli che non esistono nel workspace;
//! - rimandi a file grandi letti interi, da stringere a una sezione;
//! - sezioni che riguardano una sola estensione o cartella, da spostare in `.claude/rules/` con
//!   `paths:`.
//!
//! Il modulo non tocca il disco: il controllo riuscito (`fatti`) è implementato in `control` sopra
//! l'indice del workspace.

use regex_lite::Regex;
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::sync::OnceLock;

/// Rapporto caratteri/token del Markdown italiano misurato per I-01, in centesimi (2,17).
pub const MARKDOWN_CHARS_PER_TOKEN_HUNDREDTHS: u64 = 217;

/// Sopra questo peso (token stimati) un rimando a un file si segnala come troppo largo.
pub const LARGE_FILE_TOKENS: u64 = 10_000;

/// Stima i token di un testo Markdown con il rapporto misurato (I-01): arrotonda per eccesso.
pub fn estimate_tokens(text: &str) -> u64 {
    let chars = text.chars().count() as u64;
    chars.saturating_mul(100).div_ceil(MARKDOWN_CHARS_PER_TOKEN_HUNDREDTHS)
}

/// Una sezione del Markdown: ogni titolo ATX apre una sezione che arriva fino al titolo
/// successivo (qualunque sia il livello); il testo prima del primo titolo è la sezione con
/// `title` vuoto. I titoli dentro blocchi recintati non contano.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Section {
    /// Testo del titolo senza `#`; vuoto per l'introduzione prima del primo titolo.
    pub title: String,
    /// Livello del titolo (1-6); 0 per l'introduzione.
    pub level: u8,
    /// Riga 0-based in cui comincia la sezione (riga del titolo, o 0 per l'introduzione).
    pub line: usize,
    /// Testo della sezione, riga del titolo compresa.
    pub text: String,
    /// Peso stimato in token.
    pub tokens: u64,
}

/// Divide il Markdown in sezioni per titolo (vedi [`Section`]).
pub fn split_sections(markdown: &str) -> Vec<Section> {
    let lines: Vec<&str> = markdown.lines().collect();
    let mut starts: Vec<(usize, String, u8)> = Vec::new();
    let mut fence: Option<(u8, usize)> = None;
    for (i, line) in lines.iter().enumerate() {
        if let Some((ch, n)) = fence {
            let trimmed = line.trim_start();
            let run = trimmed.bytes().take_while(|b| *b == ch).count();
            if run >= n && trimmed[run..].trim().is_empty() {
                fence = None;
            }
            continue;
        }
        let trimmed = line.trim_start();
        if let Some((ch, n)) = fence_open(trimmed) {
            fence = Some((ch, n));
            continue;
        }
        if let Some((level, title)) = heading(line) {
            starts.push((i, title.to_string(), level));
        }
    }
    let mut out = Vec::new();
    let first = starts.first().map_or(lines.len(), |s| s.0);
    if first > 0 {
        let text = lines[..first].join("\n");
        if !text.trim().is_empty() {
            out.push(Section {
                title: String::new(),
                level: 0,
                line: 0,
                tokens: estimate_tokens(&text),
                text,
            });
        }
    }
    for (k, (start, title, level)) in starts.iter().enumerate() {
        let end = starts.get(k + 1).map_or(lines.len(), |s| s.0);
        let text = lines[*start..end].join("\n");
        out.push(Section {
            title: title.clone(),
            level: *level,
            line: *start,
            tokens: estimate_tokens(&text),
            text,
        });
    }
    out
}

/// Titolo ATX su una riga (1-6 `#`, spazio, testo, eventuali `#` finali).
fn heading(line: &str) -> Option<(u8, String)> {
    let trimmed = line.trim_start();
    let level = trimmed.bytes().take_while(|b| *b == b'#').count();
    if !(1..=6).contains(&level) {
        return None;
    }
    let rest = &trimmed[level..];
    if !rest.is_empty() && !rest.starts_with([' ', '\t']) {
        return None;
    }
    let mut title = rest.trim();
    let stripped = title.trim_end_matches('#');
    if stripped.len() != title.len() && stripped.is_empty_or_ends_with_space() {
        title = stripped.trim_end();
    }
    let title = title.trim().to_string();
    if title.is_empty() {
        None
    } else {
        Some((level as u8, title))
    }
}

trait EndsWithSpace {
    fn is_empty_or_ends_with_space(&self) -> bool;
}

impl EndsWithSpace for str {
    fn is_empty_or_ends_with_space(&self) -> bool {
        self.is_empty() || self.ends_with([' ', '\t'])
    }
}

/// Apertura di un blocco recintato (``` o ~~~, almeno tre).
fn fence_open(trimmed: &str) -> Option<(u8, usize)> {
    for ch in [b'`', b'~'] {
        let n = trimmed.bytes().take_while(|b| *b == ch).count();
        if n >= 3 {
            return Some((ch, n));
        }
    }
    None
}

/// Fatti del workspace necessari al controllo. Il chiamante fornisce l'indice del workspace:
/// quando un dato non è noto (per esempio indice non ancora pronto), i metodi devono rispondere
/// `true` / `None` per non produrre falsi allarmi.
pub trait Facts {
    /// Il percorso relativo al workspace (separatore `/`) esiste come file o cartella?
    fn path_exists(&self, path: &str) -> bool;
    /// Peso stimato in token del file, se esiste ed è noto.
    fn file_tokens(&self, path: &str) -> Option<u64>;
    /// Esiste una definizione con questo nome nel workspace?
    fn symbol_exists(&self, name: &str) -> bool;
}

/// Tipo di un riferimento morto.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ReferenceKind {
    File,
    Symbol,
}

/// Riferimento a un file o a un simbolo che non esiste nel workspace.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeadReference {
    /// Riga 0-based del file di istruzioni.
    pub line: usize,
    /// Titolo della sezione in cui compare (vuoto per l'introduzione).
    pub section: String,
    /// Testo com'è scritto nel file.
    pub text: String,
    /// Nome controllato (il simbolo, o il percorso normalizzato).
    pub name: String,
    pub kind: ReferenceKind,
    /// Che cosa fare: aggiornare il riferimento o toglierlo.
    pub note: String,
}

/// Rimando a un file grande letto intero, da stringere a una sezione.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LargeFileRef {
    pub line: usize,
    pub section: String,
    pub path: String,
    pub tokens: u64,
    pub note: String,
}

/// Proposta di spostare una sezione in `.claude/rules/` con un filtro `paths:`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RuleSuggestion {
    pub section: String,
    pub line: usize,
    pub tokens: u64,
    /// File di destinazione proposto, relativo al workspace (`.claude/rules/<slug>.md`).
    pub target: String,
    /// Valore del filtro `paths:` da mettere nella regola (es. `src/**/*.rs`).
    pub paths: String,
    pub note: String,
}

/// Esito del controllo di un file di istruzioni.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstructionsReport {
    pub sections: Vec<Section>,
    pub dead_refs: Vec<DeadReference>,
    pub large_refs: Vec<LargeFileRef>,
    pub rule_suggestions: Vec<RuleSuggestion>,
}

impl InstructionsReport {
    /// Peso totale stimato del file.
    pub fn total_tokens(&self) -> u64 {
        self.sections.iter().map(|s| s.tokens).sum()
    }
}

/// Controllo completo di un file di istruzioni.
pub fn analyze(markdown: &str, facts: &dyn Facts) -> InstructionsReport {
    let sections = split_sections(markdown);
    let mut dead_refs = Vec::new();
    let mut large_refs = Vec::new();
    let mut seen: HashSet<(usize, ReferenceKind, String)> = HashSet::new();
    for sec in &sections {
        let mut fence: Option<(u8, usize)> = None;
        for (i, line) in sec.text.lines().enumerate() {
            let global = sec.line + i;
            if let Some((ch, n)) = fence {
                let trimmed = line.trim_start();
                let run = trimmed.bytes().take_while(|b| *b == ch).count();
                if run >= n && trimmed[run..].trim().is_empty() {
                    fence = None;
                }
                continue;
            }
            let trimmed = line.trim_start();
            if let Some((ch, n)) = fence_open(trimmed) {
                fence = Some((ch, n));
                continue;
            }
            let candidates = line_candidates(line);
            for c in candidates {
                match c {
                    Candidate::Path { text, path } => {
                        if normalize_path(&path).is_none() {
                            continue;
                        }
                        let path = normalize_path(&path).unwrap_or_default();
                        if !seen.insert((global, ReferenceKind::File, path.clone())) {
                            continue;
                        }
                        if facts.path_exists(&path) {
                            if let Some(tokens) = facts.file_tokens(&path)
                                && tokens >= LARGE_FILE_TOKENS
                            {
                                large_refs.push(LargeFileRef {
                                    line: global,
                                    section: sec.title.clone(),
                                    path: path.clone(),
                                    tokens,
                                    note: format!(
                                        "Il file pesa circa {tokens} token: indica la sezione (`{path}#titolo`) invece del file intero."
                                    ),
                                });
                            }
                        } else {
                            dead_refs.push(DeadReference {
                                line: global,
                                section: sec.title.clone(),
                                text,
                                name: path,
                                kind: ReferenceKind::File,
                                note: "Il file non esiste nel workspace: aggiorna o togli il riferimento."
                                    .to_string(),
                            });
                        }
                    }
                    Candidate::Symbol { text, name } => {
                        if !seen.insert((global, ReferenceKind::Symbol, name.clone())) {
                            continue;
                        }
                        if !facts.symbol_exists(&name) {
                            dead_refs.push(DeadReference {
                                line: global,
                                section: sec.title.clone(),
                                text,
                                name,
                                kind: ReferenceKind::Symbol,
                                note: "Il simbolo non esiste nel codice: aggiorna o togli il riferimento."
                                    .to_string(),
                            });
                        }
                    }
                }
            }
        }
    }
    let rule_suggestions = rule_suggestions(&sections);
    InstructionsReport { sections, dead_refs, large_refs, rule_suggestions }
}

enum Candidate {
    Path { text: String, path: String },
    Symbol { text: String, name: String },
}

/// Tutti i candidati di una riga: blocchi di codice in linea, destinazioni dei link e percorsi
/// nudi nel testo.
fn line_candidates(line: &str) -> Vec<Candidate> {
    let mut out = Vec::new();
    for code in inline_code(line) {
        let raw = code.trim();
        if let Some(path) = as_path_token(raw) {
            out.push(Candidate::Path { text: raw.to_string(), path });
        } else if let Some(name) = symbol_name(raw) {
            out.push(Candidate::Symbol { text: raw.to_string(), name });
        }
    }
    for target in link_targets(line) {
        let raw = target.trim();
        if let Some(path) = as_path_token(raw) {
            out.push(Candidate::Path { text: raw.to_string(), path });
        }
    }
    for m in path_regex().find_iter(line) {
        let start = m.start();
        if line[..start].ends_with("//") || line[..start].ends_with("//www.") || is_path_tail(&line[..start]) {
            continue;
        }
        let raw = m.as_str();
        if let Some(path) = as_path_token(raw) {
            out.push(Candidate::Path { text: raw.to_string(), path });
        }
    }
    out
}

/// Ciò che precede è la parte che rende il match un pezzo di un percorso con segnaposto, di un
/// glob o di un percorso assoluto o fuori dal workspace (`<nome>.md`, `*.rs`, `~/.claude/x.json`,
/// `%APPDATA%\x.json`): non è un riferimento controllabile.
fn is_path_tail(before: &str) -> bool {
    before.ends_with(['>', '}', '<', '\\', '*', '/', '$', '%', '~'])
}

/// Contenuti delle sequenze fra backtick in linea, con la stessa lunghezza di backtick in
/// apertura e chiusura.
fn inline_code(line: &str) -> Vec<&str> {
    let bytes = line.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] != b'`' {
            i += 1;
            continue;
        }
        let n = bytes[i..].iter().take_while(|b| **b == b'`').count();
        let start = i + n;
        // Evita di trattare come codice in linea le recinzioni di un blocco.
        if n >= 3 {
            i = start;
            continue;
        }
        let mut j = start;
        let mut found = None;
        while j < bytes.len() {
            if bytes[j] == b'`' {
                let m = bytes[j..].iter().take_while(|b| **b == b'`').count();
                if m == n {
                    found = Some(j);
                    break;
                }
                j += m;
            } else {
                j += 1;
            }
        }
        if let Some(end) = found {
            out.push(&line[start..end]);
            i = end + n;
        } else {
            i = start;
        }
    }
    out
}

fn link_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"\]\(([^)\s]+)(?:\s+[^)]*)?\)").expect("regex link"))
}

fn link_targets(line: &str) -> Vec<&str> {
    link_regex().captures_iter(line).filter_map(|c| c.get(1).map(|m| m.as_str())).collect()
}

fn path_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"(?i)(?:[a-z0-9_.@+-]+/)*[a-z0-9_.@+-]+\.[a-z0-9]{1,8}\b",
        )
        .expect("regex percorsi")
    })
}

/// Riconosce un token come percorso di file del workspace; restituisce il testo normalizzato
/// (separatore `/`, senza `./` iniziale né `/` finale) o `None` se non è un percorso controllabile.
fn as_path_token(raw: &str) -> Option<String> {
    let s = raw.trim().trim_matches(|c: char| {
        matches!(c, '`' | '\'' | '"' | '(' | ')' | '[' | ']' | '<' | '>' | ',' | ';' | ':')
    });
    normalize_path(s)
}

fn normalize_path(raw: &str) -> Option<String> {
    if raw.is_empty() || raw.contains("://") || raw.starts_with('#') {
        return None;
    }
    if raw.contains([
        '*', '<', '>', '{', '}', '$', '%', '~', '\\', ' ', '|', '?', ':', '"', '\'', '\n', '\t',
    ]) {
        return None;
    }
    if raw.starts_with('/') || raw.starts_with("..") || raw.contains("...") {
        return None;
    }
    let s = raw.strip_prefix("./").unwrap_or(raw);
    let s = s.trim_end_matches('/');
    if s.is_empty() {
        return None;
    }
    let lower = s.to_ascii_lowercase();
    if [".git/", "target/", "node_modules/"].iter().any(|p| lower.starts_with(p)) {
        return None;
    }
    // Deve puntare a un file: l'ultimo componente ha un'estensione alfanumerica.
    let last = s.rsplit('/').next().unwrap_or(s);
    let (_, ext) = last.rsplit_once('.')?;
    if !ext.is_empty() && ext.len() <= 8 && ext.bytes().all(|b| b.is_ascii_alphanumeric()) {
        Some(s.to_string())
    } else {
        None
    }
}

/// Nome di un simbolo citato fra backtick, se ha l'aspetto di un identificatore di funzione o
/// simbolo (snake_case con underscore, oppure percorso `modulo::simbolo`).
fn symbol_name(raw: &str) -> Option<String> {
    let s = raw.trim();
    let s = s.strip_suffix("()").unwrap_or(s);
    if s.is_empty()
        || s.starts_with('-')
        || s.contains([
            ' ', '/', '\\', '.', '(', ')', '{', '}', '[', ']', '`', '"', '\'', ',', ';', ':', '<',
            '>', '=', '+', '*', '#', '!', '&', '|', '?',
        ])
    {
        return None;
    }
    let last = if let Some((prefix, last)) = s.rsplit_once("::") {
        if ["std", "core", "alloc"].iter().any(|p| prefix == *p || prefix.starts_with(&format!("{p}::"))) {
            return None;
        }
        let last = last.strip_suffix("()").unwrap_or(last);
        if !is_snake_ident(last) {
            return None;
        }
        last
    } else {
        if !is_snake_ident(s) {
            return None;
        }
        s
    };
    if last.len() < 4 || last.contains("::") {
        return None;
    }
    Some(last.to_string())
}

fn is_snake_ident(s: &str) -> bool {
    let b = s.as_bytes();
    if b.is_empty() || b[0].is_ascii_digit() || !s.contains('_') {
        return false;
    }
    b.iter().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == b'_')
}

/// Proposte di spostamento in `.claude/rules/` per le sezioni che parlano di una sola estensione
/// di file (o di una sola cartella di primo livello). Un singolo riferimento a un file specifico,
/// senza un'estensione generale (es. `.rs`), non basta: di solito è un rimando a un documento o a
/// una configurazione di contesto generale.
pub fn rule_suggestions(sections: &[Section]) -> Vec<RuleSuggestion> {
    let mut out = Vec::new();
    for sec in sections {
        if sec.title.is_empty() {
            continue;
        }
        let mut exts: Vec<String> = Vec::new();
        let mut dirs: Vec<String> = Vec::new();
        let mut paths: Vec<String> = Vec::new();
        let mut explicit_ext = false;
        let mut fence: Option<(u8, usize)> = None;
        for line in sec.text.lines() {
            if let Some((ch, n)) = fence {
                let trimmed = line.trim_start();
                let run = trimmed.bytes().take_while(|b| *b == ch).count();
                if run >= n && trimmed[run..].trim().is_empty() {
                    fence = None;
                }
                continue;
            }
            let trimmed = line.trim_start();
            if let Some((ch, n)) = fence_open(trimmed) {
                fence = Some((ch, n));
                continue;
            }
            for path in line_paths(line) {
                if let Some(ext) = extension_of(&path) {
                    if !paths.contains(&path) {
                        paths.push(path.clone());
                    }
                    if !exts.contains(&ext) {
                        exts.push(ext);
                    }
                    if let Some((dir, _)) = path.split_once('/') {
                        let dir = dir.to_string();
                        if !dirs.contains(&dir) {
                            dirs.push(dir);
                        }
                    }
                }
            }
            for code in inline_code(line) {
                let code = code.trim();
                if let Some(ext) = code.strip_prefix('.').filter(|e| {
                    !e.is_empty() && e.len() <= 8 && e.bytes().all(|b| b.is_ascii_alphanumeric())
                }) {
                    let ext = ext.to_ascii_lowercase();
                    explicit_ext = true;
                    if !exts.contains(&ext) {
                        exts.push(ext);
                    }
                }
            }
        }
        if exts.len() != 1 || (!explicit_ext && paths.len() < 2) {
            continue;
        }
        let ext = &exts[0];
        let paths = if dirs.len() == 1 {
            format!("{}/**/*.{}", dirs[0], ext)
        } else if dirs.is_empty() && ext == "rs" {
            // Un file Rust sta in `src/` per convenzione del progetto.
            "src/**/*.rs".to_string()
        } else {
            format!("**/*.{}", ext)
        };
        let slug = slugify(&sec.title);
        out.push(RuleSuggestion {
            section: sec.title.clone(),
            line: sec.line,
            tokens: sec.tokens,
            target: format!(".claude/rules/{slug}.md"),
            paths: paths.clone(),
            note: format!(
                "La sezione riguarda solo file `.{ext}`: spostala in `.claude/rules/{slug}.md` con `paths: {paths}`."
            ),
        });
    }
    out
}

fn line_paths(line: &str) -> Vec<String> {
    line_candidates(line)
        .into_iter()
        .filter_map(|c| match c {
            Candidate::Path { path, .. } => normalize_path(&path),
            Candidate::Symbol { .. } => None,
        })
        .collect()
}

fn extension_of(path: &str) -> Option<String> {
    let last = path.rsplit('/').next()?;
    let (_, ext) = last.rsplit_once('.')?;
    if ext.is_empty() {
        None
    } else {
        Some(ext.to_ascii_lowercase())
    }
}

fn slugify(title: &str) -> String {
    let mut out = String::new();
    for c in title.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    let out = out.trim_matches('-').to_string();
    if out.is_empty() { "sezione".to_string() } else { out }
}

// ---------- quali file sono istruzioni ----------

/// Il file è un file di istruzioni che un agente carica: CLAUDE.md, AGENTS.md, GEMINI.md, le
/// istruzioni di Copilot, le memorie e il Markdown di skill, regole, agenti e comandi.
pub fn is_instruction_path(path: &std::path::Path) -> bool {
    let parts: Vec<String> =
        path.components().map(|c| c.as_os_str().to_string_lossy().to_ascii_lowercase()).collect();
    let Some((name, dirs)) = parts.split_last() else { return false };
    if !name.ends_with(".md") || name.ends_with(".prompt.md") {
        return false;
    }
    if matches!(
        name.as_str(),
        "claude.md" | "claude.local.md" | "agents.md" | "gemini.md" | "copilot-instructions.md" | "memory.md" | "skill.md"
    ) {
        return true;
    }
    dirs.windows(2).any(|w| {
        matches!(w[0].as_str(), ".claude" | ".agents")
            && matches!(w[1].as_str(), "skills" | "rules" | "agents" | "commands" | "memory" | "projects")
    })
}

/// File di istruzioni attivi alla radice del workspace (oltre alle regole in `.claude/rules/`).
pub const ACTIVE_WORKSPACE_INSTRUCTION_FILES: &[&str] = &[
    "CLAUDE.md",
    "CLAUDE.local.md",
    ".claude/CLAUDE.md",
    "AGENTS.md",
    "AGENTS.local.md",
    "AGENTS.override.md",
    "GEMINI.md",
    ".github/copilot-instructions.md",
];

/// Il nome di un file dentro `.claude/rules/` è una regola attiva (Markdown, non `.prompt.md`).
pub fn is_active_rule_file(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.ends_with(".md") && !lower.ends_with(".prompt.md")
}

/// Percorsi (relativi al workspace, con `/`) delle copie che il file `rel` può avere.
pub fn copy_paths(rel: &str) -> Vec<String> {
    let (dir, name) = rel.rsplit_once('/').map_or(("", rel), |(d, n)| (d, n));
    let join = |n: &str| if dir.is_empty() { n.to_string() } else { format!("{dir}/{n}") };
    let mut out = Vec::new();
    match name {
        "CLAUDE.md" => out.push(join("AGENTS.md")),
        "AGENTS.md" => out.push(join("CLAUDE.md")),
        _ => {}
    }
    for (from, to) in [(".claude/skills/", ".agents/skills/"), (".agents/skills/", ".claude/skills/")] {
        if let Some(rest) = rel.strip_prefix(from) {
            out.push(format!("{to}{rest}"));
        }
    }
    out
}

// ---------- copie divergenti ----------

/// Normalizza per il confronto: fine riga `\n`, senza spazi finali, senza riga finale vuota.
fn normalize_for_compare(text: &str) -> String {
    text.lines().map(|l| l.trim_end_matches([' ', '\t', '\r'])).collect::<Vec<_>>().join("\n")
}

/// Impronta SHA-256 (esadecimale minuscolo) del testo normalizzato.
pub fn fingerprint(text: &str) -> String {
    let norm = normalize_for_compare(text);
    let digest = Sha256::digest(norm.as_bytes());
    let mut out = String::with_capacity(digest.len() * 2);
    for b in digest.iter() {
        use std::fmt::Write as _;
        let _ = write!(out, "{b:02x}");
    }
    out
}

/// Operazione di diff per righe di una sezione cambiata.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DiffOp {
    Same(String),
    Removed(String),
    Added(String),
}

/// Esito del confronto di una sezione fra le due copie.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SectionDiffKind {
    Equal,
    OnlyLeft,
    OnlyRight,
    Changed { diff: Vec<DiffOp> },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SectionDiff {
    pub title: String,
    pub kind: SectionDiffKind,
}

/// Confronto fra due copie di un file di istruzioni (es. CLAUDE.md e AGENTS.md).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CopiesComparison {
    pub left_path: String,
    pub right_path: String,
    pub left_fingerprint: String,
    pub right_fingerprint: String,
    pub identical: bool,
    /// Una voce per sezione della copia sinistra (più quelle solo nella destra), con il diff per
    /// righe dove il testo diverge.
    pub sections: Vec<SectionDiff>,
}

/// Confronta due copie: prima l'impronta del file intero; se diverge, sezione per sezione per
/// titolo (occorrenze nell'ordine) e diff per righe dentro le sezioni cambiate.
pub fn compare_copies(
    left_path: &str,
    left_text: &str,
    right_path: &str,
    right_text: &str,
) -> CopiesComparison {
    let left_fp = fingerprint(left_text);
    let right_fp = fingerprint(right_text);
    let identical = left_fp == right_fp;
    let left = split_sections(left_text);
    let right = split_sections(right_text);
    let mut used = vec![false; right.len()];
    let mut diffs = Vec::new();
    if !identical {
        for l in &left {
            let found = right.iter().enumerate().position(|(j, r)| !used[j] && r.title == l.title);
            match found {
                Some(j) => {
                    used[j] = true;
                    let ln = normalize_for_compare(&l.text);
                    let rn = normalize_for_compare(&right[j].text);
                    let kind = if ln == rn {
                        SectionDiffKind::Equal
                    } else {
                        let a: Vec<&str> = ln.lines().collect();
                        let b: Vec<&str> = rn.lines().collect();
                        SectionDiffKind::Changed { diff: diff_lines(&a, &b) }
                    };
                    diffs.push(SectionDiff { title: l.title.clone(), kind });
                }
                None => diffs.push(SectionDiff {
                    title: l.title.clone(),
                    kind: SectionDiffKind::OnlyLeft,
                }),
            }
        }
        for (j, r) in right.iter().enumerate() {
            if !used[j] {
                diffs.push(SectionDiff { title: r.title.clone(), kind: SectionDiffKind::OnlyRight });
            }
        }
    } else {
        for l in &left {
            diffs.push(SectionDiff { title: l.title.clone(), kind: SectionDiffKind::Equal });
        }
    }
    CopiesComparison {
        left_path: left_path.to_string(),
        right_path: right_path.to_string(),
        left_fingerprint: left_fp,
        right_fingerprint: right_fp,
        identical,
        sections: diffs,
    }
}

/// Titoli delle sezioni presenti in `primary` e assenti in `copy` (senza doppioni).
pub fn missing_section_titles(primary: &str, copy: &str) -> Vec<String> {
    let right: HashSet<String> =
        split_sections(copy).into_iter().map(|s| s.title).filter(|t| !t.is_empty()).collect();
    let mut out = Vec::new();
    for s in split_sections(primary) {
        if !s.title.is_empty() && !right.contains(&s.title) && !out.contains(&s.title) {
            out.push(s.title);
        }
    }
    out
}

/// Diff per righe con LCS. Per sezioni enormi (prodotto delle righe oltre 4 milioni) ripiega su
/// tutte le righe tolte e poi aggiunte, per non allocare una tabella troppo grande.
pub(crate) fn diff_lines(a: &[&str], b: &[&str]) -> Vec<DiffOp> {
    if a.len().saturating_mul(b.len()) > 4_000_000 {
        let mut out = Vec::with_capacity(a.len() + b.len());
        out.extend(a.iter().map(|l| DiffOp::Removed((*l).to_string())));
        out.extend(b.iter().map(|l| DiffOp::Added((*l).to_string())));
        return out;
    }
    let rows = a.len() + 1;
    let cols = b.len() + 1;
    let mut lcs = vec![0u32; rows * cols];
    for i in (0..a.len()).rev() {
        for j in (0..b.len()).rev() {
            lcs[i * cols + j] = if a[i] == b[j] {
                lcs[(i + 1) * cols + (j + 1)] + 1
            } else {
                lcs[(i + 1) * cols + j].max(lcs[i * cols + (j + 1)])
            };
        }
    }
    let mut out = Vec::new();
    let (mut i, mut j) = (0, 0);
    while i < a.len() && j < b.len() {
        if a[i] == b[j] {
            out.push(DiffOp::Same(a[i].to_string()));
            i += 1;
            j += 1;
        } else if lcs[(i + 1) * cols + j] >= lcs[i * cols + (j + 1)] {
            out.push(DiffOp::Removed(a[i].to_string()));
            i += 1;
        } else {
            out.push(DiffOp::Added(b[j].to_string()));
            j += 1;
        }
    }
    while i < a.len() {
        out.push(DiffOp::Removed(a[i].to_string()));
        i += 1;
    }
    while j < b.len() {
        out.push(DiffOp::Added(b[j].to_string()));
        j += 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    struct Fake {
        files: HashMap<String, u64>,
        symbols: HashSet<String>,
    }

    impl Fake {
        fn new() -> Self {
            Self { files: HashMap::new(), symbols: HashSet::new() }
        }
        fn file(mut self, path: &str, tokens: u64) -> Self {
            self.files.insert(path.to_string(), tokens);
            self
        }
        fn symbol(mut self, name: &str) -> Self {
            self.symbols.insert(name.to_string());
            self
        }
    }

    impl Facts for Fake {
        fn path_exists(&self, path: &str) -> bool {
            self.files.contains_key(path)
        }
        fn file_tokens(&self, path: &str) -> Option<u64> {
            self.files.get(path).copied()
        }
        fn symbol_exists(&self, name: &str) -> bool {
            self.symbols.contains(name)
        }
    }

    #[test]
    fn estimate_tokens_uses_measured_markdown_ratio() {
        assert_eq!(estimate_tokens(""), 0);
        assert_eq!(estimate_tokens(&"a".repeat(217)), 100);
        assert_eq!(estimate_tokens(&"a".repeat(218)), 101);
        // Un documento lungo come ARCHITETTURA.md alla misura di I-23: circa 92.000 token. La
        // lunghezza è fissa perché il file vero cresce a ogni feature.
        assert_eq!(estimate_tokens(&"a".repeat(199_640)), 92_000);
    }

    #[test]
    fn splits_sections_by_heading_ignoring_fences() {
        let md = "Intro\n\n## Uno\nTesto uno\n```\n# non titolo\n## neppure\n```\n### Dettaglio\nAltro\n## Due\nFine\n";
        let secs = split_sections(md);
        let titles: Vec<&str> = secs.iter().map(|s| s.title.as_str()).collect();
        assert_eq!(titles, vec!["", "Uno", "Dettaglio", "Due"]);
        assert_eq!(secs[0].level, 0);
        assert_eq!(secs[1].level, 2);
        assert_eq!(secs[2].level, 3);
        assert_eq!(secs[1].line, 2);
        assert!(secs[1].text.contains("# non titolo"));
        assert_eq!(secs[1].tokens, estimate_tokens(&secs[1].text));
        assert!(secs.iter().all(|s| s.tokens > 0));
    }

    #[test]
    fn heading_strips_trailing_hashes() {
        let secs = split_sections("## Titolo ##\ncorpo\n");
        assert_eq!(secs.len(), 1);
        assert_eq!(secs[0].title, "Titolo");
        let no_heading = split_sections("#senza spazio\n");
        assert_eq!(no_heading.len(), 1);
        assert_eq!(no_heading[0].title, "");
        assert_eq!(no_heading[0].line, 0);
        assert_eq!(split_sections("").len(), 0);
    }

    #[test]
    fn reports_dead_file_references() {
        let text = "Vedi `src/vecchio.rs` e `src/entity/sql.rs`.\nAnche [la guida](docs/manca.md) e https://example.com/foo/bar.md.\n";
        let facts = Fake::new().file("src/entity/sql.rs", 100);
        let rep = analyze(text, &facts);
        let dead: Vec<(&str, ReferenceKind)> =
            rep.dead_refs.iter().map(|d| (d.name.as_str(), d.kind)).collect();
        assert_eq!(
            dead,
            vec![("src/vecchio.rs", ReferenceKind::File), ("docs/manca.md", ReferenceKind::File)]
        );
        assert_eq!(rep.dead_refs[0].line, 0);
        assert_eq!(rep.dead_refs[0].section, "");
        assert_eq!(rep.dead_refs[1].line, 1);
    }

    #[test]
    fn ignores_references_in_fenced_code() {
        let text = "## Esempio\n```rust\n// vedi src/vecchio.rs e is_file_locked\n```\n";
        let facts = Fake::new();
        let rep = analyze(text, &facts);
        assert!(rep.dead_refs.is_empty());
    }

    #[test]
    fn reports_dead_symbol_references() {
        let text = "Usa `is_file_locked` e `estimate_tokens`.\n`std::vec::Vec` e `cargo test` non sono simboli.\n";
        let facts = Fake::new().symbol("estimate_tokens");
        let rep = analyze(text, &facts);
        assert_eq!(rep.dead_refs.len(), 1);
        let d = &rep.dead_refs[0];
        assert_eq!(d.text, "is_file_locked");
        assert_eq!(d.name, "is_file_locked");
        assert_eq!(d.kind, ReferenceKind::Symbol);
        assert!(d.note.contains("simbolo"));
    }

    #[test]
    fn reports_large_file_reads_whole() {
        let text = "## Contesto\nLeggi sempre docs/ARCHITETTURA.md e `docs/kb/README.md`.\n";
        let facts = Fake::new()
            .file("docs/ARCHITETTURA.md", 92_353)
            .file("docs/kb/README.md", 500);
        let rep = analyze(text, &facts);
        assert_eq!(rep.large_refs.len(), 1);
        let l = &rep.large_refs[0];
        assert_eq!(l.path, "docs/ARCHITETTURA.md");
        assert_eq!(l.tokens, 92_353);
        assert_eq!(l.line, 1);
        assert_eq!(l.section, "Contesto");
        assert!(l.note.contains("sezione"));
        assert!(rep.dead_refs.is_empty());
    }

    #[test]
    fn proposes_rules_for_single_extension_sections() {
        let md = "## Solo Rust\nUsa i file `src/a.rs` e `src/b.rs`.\n## Solo estensione\nRiguarda `.rs`.\n## Contesto\nLeggi sempre docs/ARCHITETTURA.md e vedi docs/ARCHITETTURA.md.\n## Misto\n`src/a.rs` e `docs/x.md`.\n## Generale\nNiente percorsi qui.\n";
        let secs = split_sections(md);
        let rules = rule_suggestions(&secs);
        assert_eq!(rules.len(), 2);
        assert_eq!(rules[0].section, "Solo Rust");
        assert_eq!(rules[0].paths, "src/**/*.rs");
        assert_eq!(rules[0].target, ".claude/rules/solo-rust.md");
        assert_eq!(rules[1].section, "Solo estensione");
        assert_eq!(rules[1].paths, "src/**/*.rs");
        assert_eq!(rules[1].target, ".claude/rules/solo-estensione.md");
        // Sul vero CLAUDE.md del repository nessuna sezione deve generare proposte spurie.
        let repo_rules = rule_suggestions(&split_sections(include_str!("../../../CLAUDE.md")));
        assert!(repo_rules.is_empty(), "proposte inattese su CLAUDE.md: {repo_rules:?}");
    }

    #[test]
    fn compares_copies_by_fingerprint_and_section_diff() {
        let left = "## Feature\n- a\n- b\n\n## Subagenti\nregola importante\n\n## Solo qui\nx\n";
        let right = "## Feature\n- a\n- c\n- b\n\n## Solo destra\ny\n";
        let cmp = compare_copies("CLAUDE.md", left, "AGENTS.md", right);
        assert!(!cmp.identical);
        assert_ne!(cmp.left_fingerprint, cmp.right_fingerprint);
        let feature = cmp.sections.iter().find(|s| s.title == "Feature").unwrap();
        match &feature.kind {
            SectionDiffKind::Changed { diff } => {
                assert!(diff.contains(&DiffOp::Removed("- a".to_string())) || diff.contains(&DiffOp::Same("- a".to_string())));
                assert!(diff.contains(&DiffOp::Added("- c".to_string())));
                assert!(diff.contains(&DiffOp::Same("- b".to_string())));
                assert!(!diff.iter().any(|d| matches!(d, DiffOp::Added(x) if x == "- a")));
            }
            other => panic!("diff inatteso: {other:?}"),
        }
        let sub = cmp.sections.iter().find(|s| s.title == "Subagenti").unwrap();
        assert_eq!(sub.kind, SectionDiffKind::OnlyLeft);
        let solo_dx = cmp.sections.iter().find(|s| s.title == "Solo destra").unwrap();
        assert_eq!(solo_dx.kind, SectionDiffKind::OnlyRight);
    }

    #[test]
    fn identical_copies_ignore_trailing_spaces_and_crlf() {
        let left = "## Uno\ntesto \n## Due\nfine\n";
        let right = "## Uno\r\ntesto\r\n## Due\r\nfine";
        let cmp = compare_copies("a", left, "b", right);
        assert!(cmp.identical);
        assert_eq!(cmp.left_fingerprint, cmp.right_fingerprint);
        assert!(cmp.sections.iter().all(|s| s.kind == SectionDiffKind::Equal));
    }

    #[test]
    fn missing_sections_lists_titles_only_in_primary() {
        let claude = "## Feature\nx\n## Implementazione con subagenti\ny\n## Documentazione\nz\n";
        let agents = "## Feature\nx\n## Documentazione\nz diverso\n";
        let missing = missing_section_titles(claude, agents);
        assert_eq!(missing, vec!["Implementazione con subagenti"]);
    }

    #[test]
    fn repository_claude_md_and_agents_md_signal_missing_subagents_section() {
        let claude = include_str!("../../../CLAUDE.md");
        let agents = include_str!("../../../AGENTS.md");
        let missing = missing_section_titles(claude, agents);
        assert!(
            missing.iter().any(|t| t == "Implementazione con subagenti"),
            "mancanti: {missing:?}"
        );
        let cmp = compare_copies("CLAUDE.md", claude, "AGENTS.md", agents);
        assert!(!cmp.identical);
        assert!(cmp.sections.iter().any(|s| {
            s.title == "Implementazione con subagenti" && s.kind == SectionDiffKind::OnlyLeft
        }));
        // AGENTS.md ha in più la nota su sccache nella sezione Documentazione.
        let doc = cmp.sections.iter().find(|s| s.title == "Documentazione").unwrap();
        match &doc.kind {
            SectionDiffKind::Changed { diff } => {
                assert!(
                    diff.iter().any(|d| matches!(d, DiffOp::Added(l) if l.contains("sccache"))),
                    "diff Documentazione: {diff:?}"
                );
            }
            other => panic!("atteso diff nella Documentazione, trovato {other:?}"),
        }
    }

    #[test]
    fn placeholders_globs_and_outside_paths_are_not_references() {
        let text = "`<nome>.prompt.md`, `*.prompt.md`, `~/.claude/settings.json`, `%APPDATA%\\x\\a.json`, `feature/<n>` e C:/dev/x.rs\n";
        assert!(analyze(text, &Fake::new()).dead_refs.is_empty());
    }

    #[test]
    fn recognizes_instruction_files_and_their_copies() {
        use std::path::Path;
        for p in ["CLAUDE.md", "a/AGENTS.md", r"C:\u\.claude\projects\x\memory\nota.md", ".claude/skills/x/ref.md", "s/SKILL.md"] {
            assert!(is_instruction_path(Path::new(p)), "{p}");
        }
        for p in ["README.md", "docs/a.md", "CLAUDE.txt", ".claude/commands/x.prompt.md", ".claude/worktrees/w/README.md", ""] {
            assert!(!is_instruction_path(Path::new(p)), "{p}");
        }
        assert_eq!(copy_paths("CLAUDE.md"), ["AGENTS.md"]);
        assert_eq!(copy_paths("sub/AGENTS.md"), ["sub/CLAUDE.md"]);
        assert_eq!(copy_paths(".claude/skills/a/SKILL.md"), [".agents/skills/a/SKILL.md"]);
        assert!(copy_paths("docs/a.md").is_empty());
    }

    #[test]
    fn active_rule_file_accepts_markdown_and_rejects_prompt_files() {
        assert!(is_active_rule_file("rust.md"));
        assert!(is_active_rule_file("STYLE.MD"));
        assert!(!is_active_rule_file("x.prompt.md"));
        assert!(!is_active_rule_file("notes.txt"));
        assert!(ACTIVE_WORKSPACE_INSTRUCTION_FILES.contains(&"CLAUDE.md"));
        assert!(ACTIVE_WORKSPACE_INSTRUCTION_FILES.contains(&"AGENTS.md"));
    }

    #[test]
    fn slugify_handles_accents_and_spaces() {
        assert_eq!(slugify("Solo Rust!"), "solo-rust");
        assert_eq!(slugify("Perché e dove"), "perch-e-dove");
        assert_eq!(slugify("###"), "sezione");
    }
}
