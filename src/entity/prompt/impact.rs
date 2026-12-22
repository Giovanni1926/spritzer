//! Raggio d'azione e divisione del lavoro (I-34).
//!
//! Per i simboli citati in un prompt, gli usi trovati con `SymbolQuery::Usages` si dividono in
//! chiamanti (uso nel codice) e test (file di test per percorso: `tests/`, `*_test.*`,
//! `*.spec.*`; oppure uso dopo la riga di `#[cfg(test)]` del file). Se nessun uso sta in un test
//! la nota lo dice. La dimensione del compito viene dallo storico dei prompt simili: senza
//! storico non c'è stima e non è un errore. Se due o più richieste toccano insiemi di file
//! disgiunti, la nota propone di dividerle in workspace su worktree git, fino al numero massimo
//! di agenti paralleli (predefinito 4, impostazione `max_parallel_agents` di `config.toml`).
//!
//! Tutto è puro: i testi per l'utente sono generati qui (italiano o inglese) dai dati passati
//! dal chiamante.

use crate::entity::i18n::Lang;
use crate::entity::index::{CTX_DEF, SymbolKind, symbols};
use crate::entity::prompt::history::PromptRecord;
use crate::entity::text::syntax::Lang as SyntaxLang;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::ops::Range;

/// Percorso normalizzato per confronti e chiavi: `/`, senza `./` iniziale né `/` finale, minuscolo.
pub fn norm_path(path: &str) -> String {
    let p = path.trim().replace('\\', "/");
    let p = p.strip_prefix("./").unwrap_or(&p);
    p.trim_end_matches('/').to_lowercase()
}

/// Vero se il percorso è un file di test per convenzione: un componente `tests/`, un nome
/// `*_test.*` oppure `*.spec.*`. Il confronto non distingue maiuscole e accetta `\`.
pub fn is_test_path(path: &str) -> bool {
    let p = norm_path(path);
    if p.is_empty() {
        return false;
    }
    if p.split('/').any(|c| c == "tests") {
        return true;
    }
    let name = p.rsplit('/').next().unwrap_or(&p);
    if name.contains(".spec.") {
        return true;
    }
    name.rsplit_once('.').is_some_and(|(stem, _)| stem.ends_with("_test"))
}

/// Vero se l'uso alla riga `line` (0-based) del percorso `path` è di test: sta in un file di
/// test per percorso oppure alla riga `#[cfg(test)]` del file o dopo.
pub fn usage_is_test(path: &str, line: u32, cfg_test_line: Option<u32>) -> bool {
    is_test_path(path) || cfg_test_line.is_some_and(|start| line >= start)
}

/// Area dell'app a cui appartiene un percorso (per i raggruppamenti): `src/entity`,
/// `src/control`, `src/boundary/ui`, `src/boundary/system`, ...; per gli altri percorsi la prima
/// cartella.
pub fn area_of(path: &str) -> String {
    let p = norm_path(path);
    let parts: Vec<&str> = p.split('/').filter(|s| !s.is_empty()).collect();
    if parts.first() == Some(&"src") && parts.len() >= 3 && parts[1] == "boundary" && matches!(parts[2], "ui" | "system" | "platform" | "cli") {
        return format!("src/boundary/{}", parts[2]);
    }
    if parts.len() >= 2 && parts[0] == "src" {
        return format!("src/{}", parts[1]);
    }
    parts.first().copied().unwrap_or("").to_string()
}

/// Nome della funzione o del metodo che contiene la riga `line` (0-based) di `source` letto come
/// file `path`. Serve a mostrare i chiamanti per nome; `None` se nessuna definizione la precede.
pub fn caller_at(path: &str, source: &str, line: u32) -> Option<String> {
    let lang = SyntaxLang::from_path(std::path::Path::new(path));
    let mut best: Option<(u32, u32, String)> = None;
    for token in symbols::extract(lang, source) {
        if token.ctx & CTX_DEF == 0 || token.line > line {
            continue;
        }
        if !matches!(token.kind, Some(SymbolKind::Fn | SymbolKind::Method | SymbolKind::Sql)) {
            continue;
        }
        let key = (token.line, token.col);
        if best.as_ref().is_none_or(|(l, c, _)| key >= (*l, *c)) {
            best = Some((token.line, token.col, token.name));
        }
    }
    best.map(|(_, _, name)| name)
}

/// Una richiesta del prompt, come intervallo di byte nel testo originale.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RequestSpan {
    pub label: String,
    pub range: Range<usize>,
}

/// Divide il testo scritto in richieste (frasi, righe, elenchi e congiunzioni fra due richieste
/// imperative), ignorando il materiale incollato.
pub fn request_spans(text: &str, pasted: &[Range<usize>]) -> Vec<RequestSpan> {
    let masked = masked_text(text, pasted);
    let protected = protected_ranges(&masked);
    let bytes = masked.as_bytes();
    let mut raw: Vec<Range<usize>> = Vec::new();
    let mut start = 0usize;
    let mut i = 0usize;
    while i < bytes.len() {
        if !masked.is_char_boundary(i) {
            i += 1;
            continue;
        }
        let c = masked[i..].chars().next().unwrap_or('\0');
        let mut split = false;
        if c == '\n' || c == ';' || c == '!' || c == '?' {
            split = true;
        } else if c == '.' {
            let next = masked[i + c.len_utf8()..].chars().next();
            let list_marker = masked[start..i].trim().chars().all(|ch| ch.is_ascii_digit())
                && !masked[start..i].trim().is_empty();
            split = next.is_none_or(|n| n.is_whitespace()) && !list_marker;
        }
        if split && !protected.iter().any(|p| p.contains(&i)) {
            if start < i {
                raw.push(start..i);
            }
            start = i + c.len_utf8();
        }
        i += c.len_utf8();
    }
    if start < masked.len() {
        raw.push(start..masked.len());
    }
    let mut out = Vec::new();
    for range in raw {
        let trimmed = trim_piece(&masked, range);
        if trimmed.is_empty() {
            continue;
        }
        split_conjunctions(&masked, trimmed, &protected, text, &mut out);
    }
    out
}

fn masked_text(text: &str, pasted: &[Range<usize>]) -> String {
    if pasted.is_empty() {
        return text.to_string();
    }
    let mut bytes = text.as_bytes().to_vec();
    for r in pasted {
        let s = r.start.min(bytes.len());
        let e = r.end.min(bytes.len());
        if s < e {
            for b in &mut bytes[s..e] {
                *b = b' ';
            }
        }
    }
    String::from_utf8(bytes).unwrap_or_else(|_| text.to_string())
}

/// Intervalli di block code e codice in linea: dentro non si spezzano le richieste.
fn protected_ranges(text: &str) -> Vec<Range<usize>> {
    let mut fences: Vec<Range<usize>> = Vec::new();
    let mut offset = 0usize;
    let mut fence = false;
    for line in text.split_inclusive('\n') {
        let start = offset;
        let end = offset + line.len();
        offset = end;
        let trimmed = line.trim_start();
        if trimmed.starts_with("```") {
            fence = !fence;
            fences.push(start..end);
        } else if fence {
            fences.push(start..end);
        }
    }
    let in_fence = |i: usize| fences.iter().any(|r| r.contains(&i));
    let mut out = fences.clone();
    let mut i = 0usize;
    while i < text.len() {
        if !text.is_char_boundary(i) {
            i += 1;
            continue;
        }
        if !in_fence(i) && text.as_bytes()[i] == b'`' {
            if let Some(rel) = text[i + 1..].find('`') {
                let end = i + 1 + rel + 1;
                out.push(i..end);
                i = end;
                continue;
            }
        }
        let c = text[i..].chars().next().unwrap_or('\0');
        i += c.len_utf8();
    }
    out
}

fn trim_piece(text: &str, range: Range<usize>) -> Range<usize> {
    let mut r = range;
    loop {
        let slice = &text[r.clone()];
        let trimmed = slice.trim();
        let lead = slice.len() - slice.trim_start().len();
        r.start += lead;
        r.end = r.start + trimmed.len();
        if r.start >= r.end {
            return r;
        }
        let s = &text[r.clone()];
        if let Some(rest) = strip_list_marker(s) {
            let removed = s.len() - rest.len();
            r.start += removed;
            continue;
        }
        let s = &text[r.clone()];
        let trimmed = s.trim_end_matches([',', ';', ':', ' ']);
        let removed = s.len() - trimmed.len();
        r.end -= removed;
        break;
    }
    r
}

fn strip_list_marker(s: &str) -> Option<&str> {
    let first = s.chars().next()?;
    if matches!(first, '-' | '*' | '•') {
        let rest = &s[first.len_utf8()..];
        if rest.starts_with(' ') || rest.starts_with('\t') {
            return Some(rest.trim_start());
        }
    }
    let mut digits_end = 0usize;
    for (i, c) in s.char_indices() {
        if c.is_ascii_digit() {
            digits_end = i + c.len_utf8();
        } else {
            break;
        }
    }
    if digits_end > 0 {
        let rest = &s[digits_end..];
        if let Some(after) = rest.strip_prefix('.').or_else(|| rest.strip_prefix(')'))
            && (after.starts_with(' ') || after.starts_with('\t'))
        {
            return Some(after.trim_start());
        }
    }
    None
}

fn split_conjunctions(
    masked: &str,
    range: Range<usize>,
    protected: &[Range<usize>],
    original: &str,
    out: &mut Vec<RequestSpan>,
) {
    let tokens = word_tokens(masked, &range, protected);
    let mut cuts: Vec<(usize, usize)> = Vec::new();
    for (idx, (ws, we, word)) in tokens.iter().enumerate() {
        if !matches!(word.as_str(), "e" | "ed" | "and" | "oppure") || idx == 0 || idx + 1 >= tokens.len() {
            continue;
        }
        let mut next = idx + 1;
        if matches!(tokens[next].2.as_str(), "poi" | "then") {
            next += 1;
            if next >= tokens.len() {
                continue;
            }
        }
        if !is_request_verb(&tokens[next].2) {
            continue;
        }
        cuts.push((*ws, *we));
    }
    let mut piece_start = range.start;
    let mut pieces: Vec<Range<usize>> = Vec::new();
    for (cut_start, cut_end) in cuts {
        if cut_start > piece_start {
            pieces.push(piece_start..cut_start);
        }
        piece_start = cut_end;
    }
    if piece_start < range.end {
        pieces.push(piece_start..range.end);
    }
    for piece in pieces {
        let trimmed = trim_piece(masked, piece);
        if trimmed.is_empty() {
            continue;
        }
        let label = original
            .get(trimmed.clone())
            .unwrap_or("")
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        if !label.is_empty() {
            out.push(RequestSpan { label, range: trimmed });
        }
    }
}

fn word_tokens(text: &str, range: &Range<usize>, protected: &[Range<usize>]) -> Vec<(usize, usize, String)> {
    let mut out = Vec::new();
    let slice = &text[range.clone()];
    let mut i = 0usize;
    while i < slice.len() {
        let c = slice[i..].chars().next().unwrap_or('\0');
        if c.is_alphanumeric() || c == '_' {
            let st = i;
            i += c.len_utf8();
            while i < slice.len() {
                let n = slice[i..].chars().next().unwrap_or('\0');
                if n.is_alphanumeric() || n == '_' {
                    i += n.len_utf8();
                } else {
                    break;
                }
            }
            let abs = range.start + st;
            let abs_end = range.start + i;
            if !protected.iter().any(|p| p.start < abs_end && abs < p.end) {
                out.push((abs, abs_end, slice[st..i].to_lowercase()));
            }
        } else {
            i += c.len_utf8();
        }
    }
    out
}

fn is_request_verb(word: &str) -> bool {
    const PREFIXES: &[&str] = &[
        "corregg", "cambi", "aggiung", "modific", "sistem", "rinomin", "rimuov", "togli", "crea",
        "crei", "spost", "aggiorn", "controll", "verific", "scriv", "legg", "fai", "mostr",
        "nascond", "apri", "chiudi", "esegu", "testa", "inserisci", "elimin", "pulisci", "pulis",
        "fix", "chang", "add", "updat", "remov", "renam", "mov", "creat", "check", "run", "mak",
        "edit", "writ", "read", "replac", "delet", "insert", "show", "hide", "open", "clos",
        "test", "split", "merge",
    ];
    PREFIXES.iter().any(|p| word.starts_with(p))
}

/// Statistiche medie dei compiti nello storico (prompt che citano almeno un file), preferendo i
/// casi che condividono file con `cited_files`. `None` se lo storico non ha compiti con file.
pub fn size_history(records: &[PromptRecord], cited_files: &[String]) -> Option<SizeHistory> {
    let cited: BTreeSet<String> = cited_files.iter().map(|f| norm_path(f)).filter(|f| !f.is_empty()).collect();
    let mut all: Vec<(f32, f32, f32)> = Vec::new();
    let mut similar: Vec<(f32, f32, f32)> = Vec::new();
    for record in records {
        let files: BTreeSet<String> = record
            .files
            .iter()
            .map(|f| norm_path(f))
            .filter(|f| !f.is_empty())
            .collect();
        if files.is_empty() {
            continue;
        }
        let areas: BTreeSet<String> = files.iter().map(|f| area_of(f)).filter(|a| !a.is_empty()).collect();
        let requests = record
            .text
            .as_deref()
            .map(|t| request_spans(t, &[]).len())
            .filter(|n| *n > 0)
            .unwrap_or(1) as f32;
        let sample = (files.len() as f32, areas.len() as f32, requests);
        if !cited.is_empty() && files.iter().any(|f| cited.contains(f)) {
            similar.push(sample);
        }
        all.push(sample);
    }
    let chosen = if !similar.is_empty() { similar } else { all };
    if chosen.is_empty() {
        return None;
    }
    let n = chosen.len() as f32;
    Some(SizeHistory {
        samples: chosen.len(),
        avg_files: chosen.iter().map(|s| s.0).sum::<f32>() / n,
        avg_areas: chosen.iter().map(|s| s.1).sum::<f32>() / n,
        avg_requests: chosen.iter().map(|s| s.2).sum::<f32>() / n,
    })
}

/// Un uso di un simbolo citato, come arriva da `SymbolQuery::Usages`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Usage {
    /// Percorso relativo al workspace (con `/` o `\`).
    pub file: String,
    /// Riga 0-based dell'uso.
    pub line: u32,
    /// Nome della funzione o del metodo che contiene l'uso, se noto.
    pub caller: Option<String>,
}

impl Usage {
    pub fn new(file: &str, line: u32, caller: Option<&str>) -> Self {
        Usage { file: file.to_string(), line, caller: caller.map(str::to_string) }
    }
}

/// Simbolo citato nel prompt con i suoi usi trovati nell'indice.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct CitedSymbol {
    pub name: String,
    pub usages: Vec<Usage>,
}

/// Chiamante di un simbolo, già classificato come uso di codice (non di test).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct CallSite {
    /// Percorso normalizzato (minuscolo, `/`).
    pub file: String,
    pub line: u32,
    pub caller: Option<String>,
}

/// Uso di un simbolo in un test (riga 0-based).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct TestSite {
    pub file: String,
    pub line: u32,
}

/// Raggio d'azione di un simbolo: chi lo usa nel codice e quali test lo toccano.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SymbolImpact {
    pub symbol: String,
    pub callers: Vec<CallSite>,
    pub tests: Vec<TestSite>,
}

impl SymbolImpact {
    /// Vero se almeno un test usa il simbolo.
    pub fn has_tests(&self) -> bool {
        !self.tests.is_empty()
    }

    /// Aree dell'app toccate dagli usi (chiamanti e test), ordinate.
    pub fn areas(&self) -> Vec<String> {
        let mut areas: BTreeSet<String> = BTreeSet::new();
        for c in &self.callers {
            areas.insert(area_of(&c.file));
        }
        for t in &self.tests {
            areas.insert(area_of(&t.file));
        }
        areas.into_iter().collect()
    }

    /// Nota per l'utente con i chiamanti raggruppati per file e i test coinvolti; dice anche
    /// quando nessun test usa il simbolo.
    pub fn note(&self, lang: Lang) -> String {
        let mut parts: Vec<String> = Vec::new();
        if self.callers.is_empty() {
            parts.push(match lang {
                Lang::It => format!("{}: nessun chiamante nel codice", self.symbol),
                Lang::En => format!("{}: no callers in the code", self.symbol),
            });
        } else {
            let mut by_file: BTreeMap<&str, BTreeSet<String>> = BTreeMap::new();
            for c in &self.callers {
                let name = c
                    .caller
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                    .unwrap_or_else(|| match lang {
                        Lang::It => format!("riga {}", c.line + 1),
                        Lang::En => format!("line {}", c.line + 1),
                    });
                by_file.entry(c.file.as_str()).or_default().insert(name);
            }
            let groups: Vec<String> = by_file
                .iter()
                .map(|(file, names)| {
                    let names: Vec<String> = names.iter().cloned().collect();
                    format!("{} in {}", join_words(&names, lang), file)
                })
                .collect();
            let label = match lang {
                Lang::It => "chiamanti",
                Lang::En => "callers",
            };
            parts.push(format!("{}: {} {}", self.symbol, label, join_words(&groups, lang)));
        }
        if self.tests.is_empty() {
            parts.push(match lang {
                Lang::It => format!("nessun test usa {}", self.symbol),
                Lang::En => format!("no test uses {}", self.symbol),
            });
        } else {
            let sites: Vec<String> = self.tests.iter().map(|t| format!("{}:{}", t.file, t.line + 1)).collect();
            let label = match lang {
                Lang::It => "test",
                Lang::En => "tests",
            };
            parts.push(format!("{}: {}", label, sites.join(", ")));
        }
        parts.join("; ")
    }
}

/// Classifica gli usi di un simbolo con la riga di `#[cfg(test)]` per file (chiave: percorso,
/// anche non normalizzato; valore: riga 0-based dell'attributo).
pub fn symbol_impact(symbol: &CitedSymbol, cfg_test_lines: &HashMap<String, Option<u32>>) -> SymbolImpact {
    let cfg: HashMap<String, Option<u32>> = cfg_test_lines.iter().map(|(k, v)| (norm_path(k), *v)).collect();
    symbol_impact_norm(symbol, &cfg)
}

fn symbol_impact_norm(symbol: &CitedSymbol, cfg: &HashMap<String, Option<u32>>) -> SymbolImpact {
    let mut callers = Vec::new();
    let mut tests = Vec::new();
    for u in &symbol.usages {
        let file = norm_path(&u.file);
        let cfg_line = cfg.get(&file).copied().flatten();
        if usage_is_test(&file, u.line, cfg_line) {
            tests.push(TestSite { file, line: u.line });
        } else {
            callers.push(CallSite { file, line: u.line, caller: u.caller.clone() });
        }
    }
    callers.sort();
    callers.dedup();
    tests.sort();
    tests.dedup();
    SymbolImpact { symbol: symbol.name.clone(), callers, tests }
}

/// Una richiesta indipendente del prompt con i file che tocca.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Request {
    /// Etichetta della richiesta, come mostrarla nella proposta di divisione.
    pub label: String,
    /// File toccati (percorsi relativi al workspace).
    pub files: Vec<String>,
}

/// Un workspace proposto: le richieste da fare insieme e i file che tocca.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SplitWorkspace {
    pub requests: Vec<String>,
    pub files: Vec<String>,
}

impl SplitWorkspace {
    /// Etichetta della voce di menu per il workspace `index` (0-based): numero progressivo e
    /// richieste che comprende.
    pub fn menu_label(&self, index: usize, lang: Lang) -> String {
        let requests = join_words(&self.requests, lang);
        if requests.is_empty() {
            match lang {
                Lang::It => format!("{}. workspace", index + 1),
                Lang::En => format!("{}. workspace", index + 1),
            }
        } else {
            format!("{}. {}", index + 1, requests)
        }
    }

    /// File toccati dal workspace, per la scorciatoia del menu.
    pub fn files_label(&self) -> String {
        self.files.join(", ")
    }

    /// Nome di branch proposto per il worktree del workspace `index` (0-based):
    /// `split/<numero>-<slug>` dalla prima richiesta, con solo lettere minuscole, cifre e
    /// trattini, valido come nome di branch git.
    pub fn branch_hint(&self, index: usize) -> String {
        let slug = self.requests.first().map(|r| branch_slug(r)).unwrap_or_default();
        if slug.is_empty() {
            format!("split/workspace-{}", index + 1)
        } else {
            format!("split/{}-{}", index + 1, slug)
        }
    }
}

/// Parte di `text` adatta a un nome di branch: solo ASCII alfanumerico minuscolo e trattini
/// singoli, al più 32 caratteri, senza trattino iniziale o finale.
fn branch_slug(text: &str) -> String {
    let mut slug = String::new();
    for ch in text.chars() {
        if slug.len() >= 32 {
            break;
        }
        if ch.is_ascii_alphanumeric() {
            slug.push(ch.to_ascii_lowercase());
        } else if !slug.is_empty() && !slug.ends_with('-') {
            slug.push('-');
        }
    }
    while slug.ends_with('-') {
        slug.pop();
    }
    slug
}

/// Proposta di dividere richieste indipendenti in workspace su worktree git.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SplitPlan {
    pub workspaces: Vec<SplitWorkspace>,
    /// Le richieste superano il tetto di agenti paralleli: alcune condividono un workspace.
    pub capped: bool,
    pub max_parallel: usize,
}

impl SplitPlan {
    pub fn note(&self, lang: Lang) -> String {
        let n = self.workspaces.len();
        let max = self.max_parallel;
        match lang {
            Lang::It => {
                let capped = if self.capped { "; alcune richieste condividono un workspace" } else { "" };
                format!(
                    "Richieste indipendenti su file disgiunti: si possono dividere in {n} workspace su worktree git (fino a {max} agenti paralleli{capped})"
                )
            }
            Lang::En => {
                let capped = if self.capped { "; some requests share a workspace" } else { "" };
                format!(
                    "Independent requests on disjoint files: they can be split into {n} workspaces on git worktrees (up to {max} parallel agents{capped})"
                )
            }
        }
    }
}

/// Propone la divisione se e solo se ci sono almeno due richieste, ognuna con almeno un file
/// risolto, e i loro insiemi di file sono disgiunti (confronto normalizzato). Il numero di
/// workspace non supera `max_parallel` (almeno 1); oltre il tetto le richieste si raggruppano.
pub fn split_requests(requests: &[Request], max_parallel: usize) -> Option<SplitPlan> {
    if requests.len() < 2 {
        return None;
    }
    let max_parallel = max_parallel.max(1);
    let mut file_sets: Vec<BTreeSet<String>> = Vec::with_capacity(requests.len());
    let mut seen: HashMap<String, usize> = HashMap::new();
    for (i, r) in requests.iter().enumerate() {
        let mut set = BTreeSet::new();
        for f in &r.files {
            let n = norm_path(f);
            if n.is_empty() {
                continue;
            }
            if let Some(&other) = seen.get(&n) {
                if other != i {
                    return None;
                }
            }
            seen.insert(n.clone(), i);
            set.insert(n);
        }
        if set.is_empty() {
            return None;
        }
        file_sets.push(set);
    }
    let count = requests.len().min(max_parallel);
    if count < 2 {
        return None;
    }
    let base = requests.len() / count;
    let extra = requests.len() % count;
    let mut workspaces = Vec::with_capacity(count);
    let mut idx = 0;
    for w in 0..count {
        let n = base + usize::from(w < extra);
        let mut labels = Vec::with_capacity(n);
        let mut files: BTreeSet<String> = BTreeSet::new();
        for _ in 0..n {
            labels.push(requests[idx].label.clone());
            files.extend(file_sets[idx].iter().cloned());
            idx += 1;
        }
        workspaces.push(SplitWorkspace { requests: labels, files: files.into_iter().collect() });
    }
    Some(SplitPlan { workspaces, capped: requests.len() > max_parallel, max_parallel })
}

/// Statistiche medie di compiti simili nello storico dei prompt (I-36), per stimare la
/// dimensione del compito.
#[derive(Clone, Debug, PartialEq)]
pub struct SizeHistory {
    /// Casi simili nello storico.
    pub samples: usize,
    pub avg_files: f32,
    pub avg_areas: f32,
    pub avg_requests: f32,
}

/// Stima della dimensione del compito: file, aree dell'app e richieste attese.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SizeEstimate {
    pub files: u32,
    pub areas: u32,
    pub requests: u32,
}

/// Stima dallo storico; senza storico (o senza campioni) non c'è stima e non è un errore.
pub fn estimate_size(history: Option<&SizeHistory>) -> Option<SizeEstimate> {
    let h = history?;
    if h.samples == 0 {
        return None;
    }
    let round = |v: f32| -> u32 {
        if v.is_finite() && v > 0.0 {
            v.round().min(u32::MAX as f32) as u32
        } else {
            0
        }
    };
    Some(SizeEstimate { files: round(h.avg_files), areas: round(h.avg_areas), requests: round(h.avg_requests) })
}

/// Nota sulla stima della dimensione del compito.
pub fn size_note(estimate: &SizeEstimate, lang: Lang) -> String {
    match lang {
        Lang::It => format!(
            "Stima dal storico: circa {} file, {} aree dell'app, {} richieste",
            estimate.files, estimate.areas, estimate.requests
        ),
        Lang::En => format!(
            "Estimate from history: about {} files, {} app areas, {} requests",
            estimate.files, estimate.areas, estimate.requests
        ),
    }
}

/// Esito dell'analisi del raggio d'azione di un prompt.
#[derive(Clone, Debug, PartialEq)]
pub struct ImpactAnalysis {
    pub symbols: Vec<SymbolImpact>,
    pub estimate: Option<SizeEstimate>,
    pub split: Option<SplitPlan>,
}

impl ImpactAnalysis {
    /// Note da mostrare prima dell'invio: una per simbolo, poi stima e divisione se ci sono.
    pub fn notes(&self, lang: Lang) -> Vec<String> {
        let mut notes: Vec<String> = self.symbols.iter().map(|s| s.note(lang)).collect();
        if let Some(e) = &self.estimate {
            notes.push(size_note(e, lang));
        }
        if let Some(s) = &self.split {
            notes.push(s.note(lang));
        }
        notes
    }
}

/// Analizza simboli citati, storico e richieste del prompt.
pub fn analyze(
    symbols: &[CitedSymbol],
    cfg_test_lines: &HashMap<String, Option<u32>>,
    history: Option<&SizeHistory>,
    requests: &[Request],
    max_parallel_agents: usize,
) -> ImpactAnalysis {
    let cfg: HashMap<String, Option<u32>> = cfg_test_lines.iter().map(|(k, v)| (norm_path(k), *v)).collect();
    let symbols = symbols.iter().map(|s| symbol_impact_norm(s, &cfg)).collect();
    ImpactAnalysis {
        symbols,
        estimate: estimate_size(history),
        split: split_requests(requests, max_parallel_agents),
    }
}

/// Unisce parole con la virgola e la congiunzione finale, nell'ordine della lingua.
fn join_words(items: &[String], lang: Lang) -> String {
    match items.len() {
        0 => String::new(),
        1 => items[0].clone(),
        n => {
            let last = &items[n - 1];
            let head = items[..n - 1].join(", ");
            match lang {
                Lang::It => format!("{head} e {last}"),
                Lang::En => format!("{head} and {last}"),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::config::DEFAULT_MAX_PARALLEL_AGENTS;

    fn usage(file: &str, line: u32, caller: &str) -> Usage {
        Usage::new(file, line, Some(caller))
    }

    #[test]
    fn paste_text_ha_i_cinque_chiamanti_e_nessun_test() {
        let sym = CitedSymbol {
            name: "paste_text".into(),
            usages: vec![
                usage("src/control/app/keys.rs", 772, "paste"),
                usage("src/control/app/keys.rs", 812, "forward_notes"),
                usage("src/control/app/keys.rs", 830, "forward_errors"),
                usage("src/control/app/drop_glue.rs", 154, "drop_on_pane"),
                usage("src/control/app.rs", 459, "on_browser_wake"),
            ],
        };
        let impact = symbol_impact(&sym, &HashMap::new());
        assert_eq!(impact.callers.len(), 5);
        assert!(impact.tests.is_empty() && !impact.has_tests());
        let note = impact.note(Lang::It);
        for name in ["paste", "forward_notes", "forward_errors", "drop_on_pane", "on_browser_wake"] {
            assert!(note.contains(name), "{note}");
        }
        assert!(note.contains("keys.rs") && note.contains("drop_glue.rs") && note.contains("app.rs"), "{note}");
        assert!(note.contains("nessun test"), "{note}");
        let en = impact.note(Lang::En);
        assert!(en.contains("callers") && en.contains("no test") && en.contains("on_browser_wake"), "{en}");
        assert_eq!(impact.areas(), vec!["src/control".to_string()]);
    }

    #[test]
    fn uso_in_test_per_percorso_o_dopo_cfg_test() {
        let mut cfg = HashMap::new();
        cfg.insert("src/entity/sql.rs".into(), Some(100));
        let sym = CitedSymbol {
            name: "split".into(),
            usages: vec![
                usage("src/entity/sql.rs", 90, "cerca"),
                usage("src/entity/sql.rs", 100, "tests"),
                usage("src/entity/sql.rs", 120, "tests"),
                usage("tests/sql.rs", 5, "integration"),
                usage("src/entity/sql_test.rs", 7, "unit"),
                usage("web/editor.spec.ts", 9, "e2e"),
            ],
        };
        let impact = symbol_impact(&sym, &cfg);
        assert_eq!(impact.callers.len(), 1);
        assert_eq!(impact.callers[0].caller.as_deref(), Some("cerca"));
        assert_eq!(impact.tests.len(), 5);
        assert!(impact.has_tests());
        assert_eq!((impact.tests[0].file.as_str(), impact.tests[0].line), ("src/entity/sql.rs", 100));
        let note = impact.note(Lang::It);
        assert!(note.contains("test:") && note.contains("src/entity/sql.rs:101"), "{note}");
        assert!(!note.contains("nessun test"), "{note}");
    }

    #[test]
    fn percorsi_di_test_per_convenzione() {
        for p in [
            "tests/a.rs",
            "src/tests/foo.rs",
            "foo_test.rs",
            "src/foo_test.ts",
            "web/view.spec.ts",
            "C:\\repo\\tests\\x.rs",
            "Foo_Test.RS",
        ] {
            assert!(is_test_path(p), "{p}");
        }
        for p in ["src/test.rs", "src/contest.rs", "src/test_util.rs", "src/testing.rs", "src/foo_test_data.rs", "src/spec.rs", ""] {
            assert!(!is_test_path(p), "{p}");
        }
        assert!(usage_is_test("src/lib.rs", 10, Some(10)));
        assert!(!usage_is_test("src/lib.rs", 9, Some(10)));
        assert!(!usage_is_test("src/lib.rs", 10, None));
    }

    #[test]
    fn richieste_su_file_disgiunti_propongono_la_divisione() {
        let reqs = [
            Request { label: "correggi split in sql.rs".into(), files: vec!["src/entity/sql.rs".into()] },
            Request {
                label: "cambia il colore della barra del consumo".into(),
                files: vec!["src/boundary/ui/usage_panel.rs".into()],
            },
        ];
        let plan = split_requests(&reqs, DEFAULT_MAX_PARALLEL_AGENTS).unwrap();
        assert_eq!(plan.workspaces.len(), 2);
        assert!(!plan.capped);
        assert_eq!(plan.workspaces[0].requests, vec!["correggi split in sql.rs"]);
        assert_eq!(plan.workspaces[0].files, vec!["src/entity/sql.rs"]);
        assert_eq!(plan.workspaces[1].files, vec!["src/boundary/ui/usage_panel.rs"]);
        let note = plan.note(Lang::It);
        assert!(note.contains("2 workspace") && note.contains("worktree"), "{note}");
        assert!(plan.note(Lang::En).contains("2 workspaces"));
        // Stesso file con separatori o maiuscole diverse: non sono disgiunti.
        let same = [
            Request { label: "a".into(), files: vec!["src\\Entity\\Sql.rs".into()] },
            Request { label: "b".into(), files: vec!["./src/entity/sql.rs".into()] },
        ];
        assert!(split_requests(&same, 4).is_none());
        assert_eq!(area_of("src/boundary/ui/usage_panel.rs"), "src/boundary/ui");
        assert_eq!(area_of("src/entity/sql.rs"), "src/entity");
    }

    #[test]
    fn richieste_sullo_stesso_file_non_si_dividono() {
        let reqs = [
            Request { label: "a".into(), files: vec!["src/entity/sql.rs".into()] },
            Request { label: "b".into(), files: vec!["src/entity/sql.rs".into()] },
        ];
        assert!(split_requests(&reqs, 4).is_none());
        // Basta un file in comune fra due richieste con più file.
        let overlap = [
            Request { label: "a".into(), files: vec!["src/a.rs".into(), "src/b.rs".into()] },
            Request { label: "b".into(), files: vec!["src/c.rs".into(), "src/b.rs".into()] },
        ];
        assert!(split_requests(&overlap, 4).is_none());
        // Una richiesta senza file risolti non è dichiarata indipendente.
        let unknown = [
            Request { label: "a".into(), files: vec!["src/a.rs".into()] },
            Request { label: "b".into(), files: vec![] },
        ];
        assert!(split_requests(&unknown, 4).is_none());
        assert!(split_requests(&reqs[..1], 4).is_none());
    }

    #[test]
    fn divisione_limitata_al_numero_massimo_di_agenti_paralleli() {
        let reqs: Vec<Request> =
            (0..6).map(|i| Request { label: format!("r{i}"), files: vec![format!("src/f{i}.rs")] }).collect();
        let plan = split_requests(&reqs, DEFAULT_MAX_PARALLEL_AGENTS).unwrap();
        assert_eq!(plan.workspaces.len(), 4);
        assert!(plan.capped);
        assert_eq!(plan.workspaces.iter().map(|w| w.requests.len()).sum::<usize>(), 6);
        let all_files: Vec<&str> = plan.workspaces.iter().flat_map(|w| w.files.iter().map(String::as_str)).collect();
        assert_eq!(all_files.len(), 6);
        assert!(plan.note(Lang::It).contains("fino a 4 agenti paralleli"));
        assert_eq!(split_requests(&reqs, 2).unwrap().workspaces.len(), 2);
        assert!(split_requests(&reqs, 1).is_none());
        assert!(split_requests(&reqs, 0).is_none());
    }

    #[test]
    fn senza_storico_nessuna_stima_e_nessun_errore() {
        assert_eq!(estimate_size(None), None);
        let no_samples = SizeHistory { samples: 0, avg_files: 3.0, avg_areas: 2.0, avg_requests: 1.0 };
        assert_eq!(estimate_size(Some(&no_samples)), None);
        let symbols = [CitedSymbol { name: "paste_text".into(), usages: vec![usage("src/a.rs", 1, "f")] }];
        let analysis = analyze(&symbols, &HashMap::new(), None, &[], DEFAULT_MAX_PARALLEL_AGENTS);
        assert_eq!(analysis.estimate, None);
        assert!(!analysis.notes(Lang::It).iter().any(|n| n.contains("Stima")), "niente stima senza storico");
        // La divisione del lavoro non dipende dallo storico.
        let reqs = [
            Request { label: "a".into(), files: vec!["src/a.rs".into()] },
            Request { label: "b".into(), files: vec!["src/b.rs".into()] },
        ];
        let analysis = analyze(&symbols, &HashMap::new(), None, &reqs, DEFAULT_MAX_PARALLEL_AGENTS);
        assert!(analysis.split.is_some());
        assert!(analysis.estimate.is_none());
    }

    #[test]
    fn stima_e_analisi_completa() {
        let history = SizeHistory { samples: 12, avg_files: 2.4, avg_areas: 1.6, avg_requests: 3.0 };
        let estimate = estimate_size(Some(&history)).unwrap();
        assert_eq!(estimate, SizeEstimate { files: 2, areas: 2, requests: 3 });
        let note = size_note(&estimate, Lang::It);
        assert!(note.contains("2 file") && note.contains("2 aree") && note.contains("3 richieste"), "{note}");
        assert!(size_note(&estimate, Lang::En).contains("history"));

        let mut cfg = HashMap::new();
        cfg.insert("SRC\\Entity\\Sql.rs".into(), Some(50));
        let symbols = [CitedSymbol {
            name: "split".into(),
            usages: vec![
                usage("src/entity/sql.rs", 10, "parse"),
                usage("src/entity/sql.rs", 60, "test"),
                usage("src/control/app/keys.rs", 5, "on_key"),
            ],
        }];
        let reqs = [
            Request { label: "a".into(), files: vec!["src/entity/sql.rs".into()] },
            Request { label: "b".into(), files: vec!["src/boundary/ui/usage_panel.rs".into()] },
        ];
        let analysis = analyze(&symbols, &cfg, Some(&history), &reqs, DEFAULT_MAX_PARALLEL_AGENTS);
        let sym = &analysis.symbols[0];
        assert_eq!(sym.callers.len(), 2);
        assert_eq!(sym.tests.len(), 1);
        assert_eq!(sym.tests[0].line, 60);
        assert_eq!(sym.areas(), vec!["src/control".to_string(), "src/entity".to_string()]);
        let notes = analysis.notes(Lang::It);
        assert_eq!(notes.len(), 3, "{notes:?}");
        assert!(notes[0].contains("split") && notes[1].contains("Stima") && notes[2].contains("worktree"), "{notes:?}");
    }

    #[test]
    fn chiamante_dalla_funzione_che_contiene_la_riga() {
        let src = "fn paste() {\n    self.paste_text(\"x\");\n}\nfn forward_notes() {\n    self.paste_text(&notes);\n}\n";
        assert_eq!(caller_at("src/a.rs", src, 1).as_deref(), Some("paste"));
        assert_eq!(caller_at("src/a.rs", src, 4).as_deref(), Some("forward_notes"));
        assert_eq!(caller_at("src/a.rs", "", 4), None);
    }

    #[test]
    fn richieste_divise_per_frasi_congiunzioni_ed_elenchi() {
        let text = "correggi split in sql.rs e cambia il colore della barra del consumo";
        let spans = request_spans(text, &[]);
        assert_eq!(spans.len(), 2, "{spans:?}");
        assert_eq!(&text[spans[0].range.clone()], "correggi split in sql.rs");
        assert_eq!(&text[spans[1].range.clone()], "cambia il colore della barra del consumo");

        let list = "1. aggiungi un test in a.rs\n2. aggiorna docs/b.md";
        let spans = request_spans(list, &[]);
        assert_eq!(spans.len(), 2, "{spans:?}");
        assert!(spans[0].label.starts_with("aggiungi"));
        assert!(spans[1].label.starts_with("aggiorna"));

        // Non si spezza dentro il codice in linea e il materiale incollato non conta.
        let code = "usa `foo e cambia` in a.rs e aggiorna b.rs";
        let spans = request_spans(code, &[]);
        assert_eq!(spans.len(), 2, "{spans:?}");
        assert!(spans[0].label.contains("foo e cambia"), "{:?}", spans[0]);
        let pasted_start = code.find(" in a.rs").unwrap();
        let pasted = [pasted_start..code.len()];
        let spans = request_spans(code, &pasted);
        assert_eq!(spans.len(), 1, "{spans:?}");
        assert!(spans[0].label.contains("usa"));
    }

    #[test]
    fn storico_stima_dimensione_solo_con_compiti_nello_storico() {
        assert_eq!(size_history(&[], &[]), None);
        let rec = |files: &[&str], text: Option<&str>| PromptRecord {
            files: files.iter().map(|f| (*f).to_string()).collect(),
            text: text.map(str::to_string),
            ..Default::default()
        };
        let records = [
            rec(&["src/entity/sql.rs"], Some("correggi split in sql.rs e cambia il ritorno")),
            rec(&["src/a.rs", "src/b.rs"], Some("cambia a.rs e aggiorna b.rs")),
            rec(&[], Some("ciao")),
        ];
        let all = size_history(&records, &[]).unwrap();
        assert_eq!(all.samples, 2);
        assert!((all.avg_files - 1.5).abs() < 1e-6);
        assert!(all.avg_requests >= 1.0);
        let similar = size_history(&records, &["src/entity/sql.rs".to_string()]).unwrap();
        assert_eq!(similar.samples, 1);
        assert!((similar.avg_files - 1.0).abs() < 1e-6);
        assert!((similar.avg_areas - 1.0).abs() < 1e-6);
        assert!((similar.avg_requests - 2.0).abs() < 1e-6);
    }

    #[test]
    fn voci_del_menu_e_branch_proposto_per_ogni_workspace() {
        let reqs = [
            Request { label: "correggi split in sql.rs".into(), files: vec!["src/entity/sql.rs".into()] },
            Request {
                label: "cambia il colore della barra del consumo".into(),
                files: vec!["src/boundary/ui/usage_panel.rs".into()],
            },
        ];
        let plan = split_requests(&reqs, DEFAULT_MAX_PARALLEL_AGENTS).unwrap();
        assert_eq!(plan.workspaces[0].menu_label(0, Lang::It), "1. correggi split in sql.rs");
        assert_eq!(plan.workspaces[1].menu_label(1, Lang::En), "2. cambia il colore della barra del consumo");
        assert_eq!(plan.workspaces[0].files_label(), "src/entity/sql.rs");
        assert_eq!(plan.workspaces[0].branch_hint(0), "split/1-correggi-split-in-sql-rs");
        assert!(plan.workspaces[1].branch_hint(1).starts_with("split/2-cambia-il-colore"));
        // Il branch proposto non contiene spazi né caratteri accentuati (valido per git).
        let odd = SplitWorkspace { requests: vec!["sistemà l’«errore»!".into()], files: vec![] };
        assert_eq!(odd.branch_hint(0), "split/1-sistem-l-errore");
        // Richiesta senza caratteri utilizzabili: ripiego stabile sul numero del workspace.
        let empty = SplitWorkspace { requests: vec!["!!!".into()], files: vec![] };
        assert_eq!(empty.branch_hint(2), "split/workspace-3");
        // Oltre il limite delle voci, i workspace restano al massimo max_parallel.
        let many: Vec<Request> =
            (0..6).map(|i| Request { label: format!("cambia r{i}"), files: vec![format!("src/f{i}.rs")] }).collect();
        let capped = split_requests(&many, DEFAULT_MAX_PARALLEL_AGENTS).unwrap();
        let labels: Vec<String> =
            capped.workspaces.iter().enumerate().map(|(i, w)| w.menu_label(i, Lang::It)).collect();
        assert_eq!(labels.len(), 4);
        assert!(labels.iter().all(|l| l.contains("cambia r")), "{labels:?}");
    }
}
