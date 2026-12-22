//! Fatti di una sessione di un agente: modello comune a tutti i lettori dei transcript
//! (Claude Code, Codex, GitHub Copilot CLI, opencode) e parser puro dei comandi di shell che
//! leggono file. I lettori dei formati stanno in `src/boundary/system/session_facts/`.

/// Intervallo di righe di un file, 1-based, estremi inclusi. `end` mancante vuol dire fino alla
/// fine del file (o dall'inizio se `start` vale 1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LineRange {
    pub start: u32,
    pub end: Option<u32>,
}

impl LineRange {
    pub const fn whole() -> Self {
        Self { start: 1, end: None }
    }

    pub const fn new(start: u32, end: Option<u32>) -> Self {
        Self { start, end }
    }

    /// Da `offset` (riga iniziale, 1-based) e `limit` (numero di righe) dello strumento Read.
    pub fn from_offset_limit(offset: Option<u64>, limit: Option<u64>) -> Self {
        let start = offset.unwrap_or(1).max(1).min(u64::from(u32::MAX)) as u32;
        let end = limit.map(|n| {
            let last = u64::from(start) + n.saturating_sub(1);
            last.min(u64::from(u32::MAX)) as u32
        });
        Self { start, end }
    }

    pub fn contains(&self, line: u32) -> bool {
        line >= self.start && self.end.is_none_or(|end| line <= end)
    }

    pub fn overlaps(&self, other: &Self) -> bool {
        let a_end = self.end.unwrap_or(u32::MAX);
        let b_end = other.end.unwrap_or(u32::MAX);
        self.start <= b_end && other.start <= a_end
    }
}

/// Lettura di un file (o di un suo intervallo) fatta dall'agente.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileRead {
    /// Percorso normalizzato (separatori `/`, relativo alla cartella della sessione quando
    /// rientra in essa).
    pub path: String,
    pub lines: LineRange,
    /// La lettura precede l'ultima compattazione della sessione.
    pub before_compaction: bool,
}

/// Compattazione del contesto registrata nel transcript.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Compaction {
    /// Istante del record, secondi Unix.
    pub at: Option<i64>,
    /// Token prima della compattazione, se il formato li riporta.
    pub before_tokens: Option<u64>,
    /// Token dopo la compattazione, se il formato li riporta.
    pub after_tokens: Option<u64>,
}

/// Cosa la sessione di destinazione ha già letto e modificato, con il contesto e l'ora
/// dell'ultima risposta.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SessionFacts {
    pub reads: Vec<FileRead>,
    pub modified: Vec<String>,
    pub compactions: Vec<Compaction>,
    /// Token del contesto dell'ultimo messaggio dell'agente, se noti.
    pub context_tokens: Option<u64>,
    /// Ora dell'ultima risposta dell'agente, secondi Unix.
    pub last_response_at: Option<i64>,
}

impl SessionFacts {
    pub fn is_empty(&self) -> bool {
        self.reads.is_empty()
            && self.modified.is_empty()
            && self.compactions.is_empty()
            && self.context_tokens.is_none()
            && self.last_response_at.is_none()
    }

    pub fn record_read(&mut self, path: impl Into<String>, lines: LineRange) {
        let path = path.into();
        if path.is_empty() {
            return;
        }
        self.reads.push(FileRead { path, lines, before_compaction: false });
    }

    /// Registra un file modificato, senza duplicati (i percorsi di Windows non distinguono le
    /// maiuscole).
    pub fn record_modified(&mut self, path: impl Into<String>) {
        let path = path.into();
        if path.is_empty() || self.modified.iter().any(|p| p.eq_ignore_ascii_case(&path)) {
            return;
        }
        self.modified.push(path);
    }

    pub fn record_compaction(&mut self, compaction: Compaction) {
        for r in &mut self.reads {
            r.before_compaction = true;
        }
        self.compactions.push(compaction);
    }

    /// Percorsi distinti letti o modificati, nell'ordine in cui compaiono.
    pub fn files_touched(&self) -> Vec<&str> {
        let mut v: Vec<&str> = Vec::new();
        for p in self.reads.iter().map(|r| r.path.as_str()).chain(self.modified.iter().map(String::as_str)) {
            if !v.iter().any(|x| x.eq_ignore_ascii_case(p)) {
                v.push(p);
            }
        }
        v
    }
}

/// Normalizza un percorso di transcript o di shell: separatori `/`, senza `./` davanti, e
/// relativo alla cartella `cwd` della sessione quando ci sta dentro (confronto senza maiuscole,
/// come su Windows).
pub fn normalize_path(cwd: Option<&str>, raw: &str) -> String {
    let raw = raw.trim().trim_matches('"').trim_matches('\'');
    let p = collapse_slashes(&raw.replace('\\', "/"));
    let p = p.strip_prefix("./").unwrap_or(&p);
    if let Some(cwd) = cwd {
        let c = collapse_slashes(&cwd.replace('\\', "/"));
        let c = c.trim_end_matches('/');
        if !c.is_empty() {
            if p.eq_ignore_ascii_case(c) {
                return ".".into();
            }
            if p.len() > c.len() && p.as_bytes()[c.len()] == b'/' && p[..c.len()].eq_ignore_ascii_case(c) {
                return p[c.len() + 1..].to_string();
            }
        }
    }
    p.to_string()
}

fn collapse_slashes(p: &str) -> String {
    let mut out = String::with_capacity(p.len());
    let mut prev = false;
    for c in p.chars() {
        if c == '/' {
            if !prev {
                out.push(c);
            }
            prev = true;
        } else {
            out.push(c);
            prev = false;
        }
    }
    out
}

/// Lettura di un file fatta da un comando di shell.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShellRead {
    /// Percorso come scritto nel comando (da normalizzare con [`normalize_path`]).
    pub path: String,
    pub lines: LineRange,
}

/// Riconosce le letture di file in una riga di comando di shell (`sed -n 'a,bp'`, `cat`,
/// `Get-Content`, `head`, anche in più comandi separati da `;`, `&&`, `||` o `|`). Funzione
/// pura: non esegue niente e non tocca il disco.
pub fn shell_reads(command: &str) -> Vec<ShellRead> {
    let mut out = Vec::new();
    for cmd in split_commands(command) {
        let mut reads: Vec<ShellRead> = Vec::new();
        for seg in split_pipeline(&cmd) {
            let tokens = tokenize(&seg);
            if tokens.is_empty() {
                continue;
            }
            match parse_stage(&tokens) {
                Stage::Reads(mut rs) => reads.append(&mut rs),
                Stage::Limit(n) => {
                    for r in &mut reads {
                        apply_limit(r, n);
                    }
                }
                Stage::Other => {}
            }
        }
        out.extend(reads);
    }
    out
}

enum Stage {
    Reads(Vec<ShellRead>),
    /// `head` o `Select-Object -First N` senza file: limita l'output dello stadio precedente.
    Limit(usize),
    Other,
}

fn parse_stage(tokens: &[String]) -> Stage {
    let mut i = 0;
    while i < tokens.len() && is_env_assignment(&tokens[i]) {
        i += 1;
    }
    let Some(cmd) = tokens.get(i) else { return Stage::Other };
    let name = command_name(cmd);
    let args = &tokens[i + 1..];
    match name.as_str() {
        "cat" | "type" | "get-content" | "gc" => parse_content(args),
        "head" => parse_head(args),
        "sed" => parse_sed(args),
        "select-object" => parse_select_object(args),
        _ => Stage::Other,
    }
}

fn command_name(tok: &str) -> String {
    let base = tok.rsplit(['/', '\\']).next().unwrap_or(tok).to_ascii_lowercase();
    base.strip_suffix(".exe").unwrap_or(&base).to_string()
}

fn is_env_assignment(tok: &str) -> bool {
    let Some((name, _)) = tok.split_once('=') else { return false };
    !name.is_empty() && name.chars().next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_') && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn split_commands(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if let Some(q) = quote {
            cur.push(c);
            if c == q {
                quote = None;
            }
            continue;
        }
        match c {
            '\'' | '"' => {
                quote = Some(c);
                cur.push(c);
            }
            '\n' | '\r' | ';' => flush(&mut out, &mut cur),
            '&' if chars.peek() == Some(&'&') => {
                chars.next();
                flush(&mut out, &mut cur);
            }
            '|' if chars.peek() == Some(&'|') => {
                chars.next();
                flush(&mut out, &mut cur);
            }
            _ => cur.push(c),
        }
    }
    flush(&mut out, &mut cur);
    out
}

fn split_pipeline(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    for c in s.chars() {
        if let Some(q) = quote {
            cur.push(c);
            if c == q {
                quote = None;
            }
            continue;
        }
        match c {
            '\'' | '"' => {
                quote = Some(c);
                cur.push(c);
            }
            '|' => flush(&mut out, &mut cur),
            _ => cur.push(c),
        }
    }
    flush(&mut out, &mut cur);
    out
}

fn flush(out: &mut Vec<String>, cur: &mut String) {
    if !cur.trim().is_empty() {
        out.push(cur.trim().to_string());
    }
    cur.clear();
}

fn tokenize(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut have = false;
    let mut quote: Option<char> = None;
    for c in s.chars() {
        if let Some(q) = quote {
            if c == q {
                quote = None;
            } else {
                cur.push(c);
            }
            continue;
        }
        match c {
            '\'' | '"' => {
                quote = Some(c);
                have = true;
            }
            ' ' | '\t' | '\r' | '\n' => {
                if have {
                    out.push(std::mem::take(&mut cur));
                    have = false;
                }
            }
            _ => {
                cur.push(c);
                have = true;
            }
        }
    }
    if have {
        out.push(cur);
    }
    out
}

/// Token di redirezione (`>`, `2>/dev/null`, `>>file`, ...): non è un file letto.
fn skip_redirect(args: &[String], i: &mut usize) -> bool {
    let t = &args[*i];
    let bare = matches!(t.as_str(), ">" | ">>" | "<" | "2>" | "2>>" | "&>" | "&>>" | "1>" | "1>>");
    if bare {
        *i += 1;
        if *i < args.len() {
            *i += 1;
        }
        return true;
    }
    if t.contains('>') || t.starts_with('<') {
        *i += 1;
        return true;
    }
    false
}

fn ps_option(tok: &str) -> Option<(String, Option<String>)> {
    if !tok.starts_with('-') || tok.starts_with("--") {
        return None;
    }
    let body = &tok[1..];
    if body.is_empty() || !body.chars().next().is_some_and(|c| c.is_ascii_alphabetic()) {
        return None;
    }
    match tok.split_once(':') {
        Some((name, value)) => Some((name.to_ascii_lowercase(), Some(value.to_string()))),
        None => Some((tok.to_ascii_lowercase(), None)),
    }
}

fn next_value(args: &[String], i: &mut usize) -> Option<String> {
    let v = args.get(*i + 1)?.clone();
    *i += 1;
    Some(v)
}

fn parse_content(args: &[String]) -> Stage {
    let mut paths: Vec<String> = Vec::new();
    let mut limit: Option<usize> = None;
    let mut tail = false;
    let mut i = 0;
    let mut after_dashdash = false;
    while i < args.len() {
        let t = args[i].clone();
        if after_dashdash {
            if t != "-" && !t.is_empty() {
                paths.push(t);
            }
            i += 1;
            continue;
        }
        if t == "--" {
            after_dashdash = true;
            i += 1;
            continue;
        }
        if skip_redirect(args, &mut i) {
            continue;
        }
        if let Some((name, attached)) = ps_option(&t) {
            match name.as_str() {
                "-totalcount" | "-head" | "-first" => {
                    let v = match attached {
                        Some(v) => Some(v),
                        None => next_value(args, &mut i),
                    };
                    if let Some(n) = v.and_then(|s| s.trim().parse::<usize>().ok()) {
                        limit = Some(n);
                    }
                }
                "-path" | "-literalpath" => {
                    if let Some(p) = attached.or_else(|| next_value(args, &mut i)) {
                        paths.push(p);
                    }
                }
                "-tail" => {
                    tail = true;
                    if attached.is_none() && args.get(i + 1).is_some_and(|s| !s.starts_with('-')) {
                        i += 1;
                    }
                }
                "-encoding" | "-delimiter" | "-readcount" | "-filter" | "-include" | "-exclude" | "-erroraction" => {
                    if attached.is_none() && args.get(i + 1).is_some_and(|s| !s.starts_with('-')) {
                        i += 1;
                    }
                }
                _ => {}
            }
            i += 1;
            continue;
        }
        if t.starts_with('-') && t.len() > 1 {
            i += 1;
            continue;
        }
        if t != "-" && !t.is_empty() {
            paths.push(t);
        }
        i += 1;
    }
    finish_reads(paths, limit, tail)
}

fn finish_reads(paths: Vec<String>, limit: Option<usize>, tail: bool) -> Stage {
    if tail {
        return Stage::Other;
    }
    if paths.is_empty() {
        return match limit {
            Some(n) if n > 0 => Stage::Limit(n),
            _ => Stage::Other,
        };
    }
    if limit == Some(0) {
        return Stage::Other;
    }
    let end = limit.map(|n| u32::try_from(n).unwrap_or(u32::MAX));
    Stage::Reads(paths.into_iter().map(|path| ShellRead { path, lines: LineRange { start: 1, end } }).collect())
}

fn parse_head(args: &[String]) -> Stage {
    let mut n: usize = 10;
    let mut paths: Vec<String> = Vec::new();
    let mut i = 0;
    let mut after_dashdash = false;
    while i < args.len() {
        let t = args[i].clone();
        if after_dashdash {
            if t != "-" && !t.is_empty() {
                paths.push(t);
            }
            i += 1;
            continue;
        }
        if t == "--" {
            after_dashdash = true;
            i += 1;
            continue;
        }
        if skip_redirect(args, &mut i) {
            continue;
        }
        if t == "-n" || t == "--lines" {
            if let Some(v) = next_value(args, &mut i) {
                if let Ok(v) = v.parse::<usize>() {
                    n = v;
                }
            }
        } else if let Some(v) = t.strip_prefix("--lines=") {
            if let Ok(v) = v.parse::<usize>() {
                n = v;
            }
        } else if let Some(v) = t.strip_prefix("-n").filter(|v| !v.is_empty()) {
            if let Ok(v) = v.parse::<usize>() {
                n = v;
            }
        } else if t.starts_with('-') && t.len() > 1 && t[1..].chars().all(|c| c.is_ascii_digit()) {
            if let Ok(v) = t[1..].parse::<usize>() {
                n = v;
            }
        } else if t.starts_with('-') && t != "-" {
            // Altre opzioni (`-q`, `-v`, ...).
        } else if t != "-" && !t.is_empty() {
            paths.push(t);
        }
        i += 1;
    }
    if paths.is_empty() {
        return if n > 0 { Stage::Limit(n) } else { Stage::Other };
    }
    if n == 0 {
        return Stage::Other;
    }
    let end = Some(u32::try_from(n).unwrap_or(u32::MAX));
    Stage::Reads(paths.into_iter().map(|path| ShellRead { path, lines: LineRange { start: 1, end } }).collect())
}

fn parse_sed(args: &[String]) -> Stage {
    let mut quiet = false;
    let mut exprs: Vec<String> = Vec::new();
    let mut files: Vec<String> = Vec::new();
    let mut have_script = false;
    let mut i = 0;
    while i < args.len() {
        let t = args[i].clone();
        if t == "-n" || t == "--quiet" || t == "--silent" {
            quiet = true;
        } else if t == "-e" || t == "--expression" {
            if let Some(e) = next_value(args, &mut i) {
                exprs.push(e);
                have_script = true;
            }
        } else if let Some(e) = t.strip_prefix("--expression=") {
            exprs.push(e.to_string());
            have_script = true;
        } else if t.starts_with('-') && t != "-" {
            // Altre opzioni di sed (`-E`, `-r`, `-i`, ...).
        } else if !have_script {
            exprs.push(t);
            have_script = true;
        } else {
            files.push(t);
        }
        i += 1;
    }
    if !quiet || files.is_empty() {
        return Stage::Other;
    }
    let ranges: Vec<LineRange> = exprs.iter().filter_map(|e| sed_range(e)).collect();
    if ranges.is_empty() {
        return Stage::Other;
    }
    let mut reads = Vec::new();
    for f in files {
        for r in &ranges {
            reads.push(ShellRead { path: f.clone(), lines: *r });
        }
    }
    Stage::Reads(reads)
}

fn sed_range(expr: &str) -> Option<LineRange> {
    let s = expr.trim().strip_suffix('p')?.trim_end();
    let (a, b) = match s.split_once(',') {
        Some((a, b)) => (a.trim(), Some(b.trim())),
        None => (s, None),
    };
    let start = a.parse::<u32>().ok()?.max(1);
    let end = match b {
        None => Some(start),
        Some("$") => None,
        Some(x) => Some(x.parse::<u32>().ok()?.max(start)),
    };
    Some(LineRange { start, end })
}

fn parse_select_object(args: &[String]) -> Stage {
    let mut n = None;
    let mut i = 0;
    while i < args.len() {
        let t = args[i].to_ascii_lowercase();
        if let Some((name, attached)) = ps_option(&t) {
            if name == "-first" || name == "-head" || name == "-totalcount" {
                let v = match attached {
                    Some(v) => Some(v),
                    None => next_value(args, &mut i),
                };
                if let Some(v) = v.and_then(|s| s.parse::<usize>().ok()) {
                    n = Some(v);
                }
            }
        }
        i += 1;
    }
    match n {
        Some(n) if n > 0 => Stage::Limit(n),
        _ => Stage::Other,
    }
}

fn apply_limit(r: &mut ShellRead, n: usize) {
    if r.lines.start != 1 {
        return;
    }
    let cap = u32::try_from(n).unwrap_or(u32::MAX);
    r.lines.end = Some(r.lines.end.map_or(cap, |e| e.min(cap)));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_range_basics() {
        let r = LineRange::from_offset_limit(Some(1440), Some(110));
        assert_eq!(r, LineRange { start: 1440, end: Some(1549) });
        assert!(r.contains(1440) && r.contains(1549) && !r.contains(1439) && !r.contains(1550));
        assert_eq!(LineRange::from_offset_limit(None, None), LineRange::whole());
        assert_eq!(LineRange::from_offset_limit(Some(50), None), LineRange { start: 50, end: None });
        assert_eq!(LineRange::from_offset_limit(None, Some(20)), LineRange { start: 1, end: Some(20) });
        assert!(LineRange::whole().contains(1) && LineRange::whole().contains(1_000_000));
        assert!(r.overlaps(&LineRange { start: 1500, end: Some(1600) }));
        assert!(!r.overlaps(&LineRange { start: 1550, end: Some(1600) }));
        assert!(r.overlaps(&LineRange::new(100, None)));
    }

    #[test]
    fn normalizes_paths() {
        assert_eq!(normalize_path(None, r"src\entity\sql.rs"), "src/entity/sql.rs");
        assert_eq!(normalize_path(Some(r"C:\work\proj"), r"C:\work\proj\src\entity\sql.rs"), "src/entity/sql.rs");
        assert_eq!(normalize_path(Some(r"c:\WORK\proj\\"), r"C:/work/proj/src/a.rs"), "src/a.rs");
        assert_eq!(normalize_path(Some(r"C:\work\proj"), "./src/a.rs"), "src/a.rs");
        assert_eq!(normalize_path(Some(r"C:\work\proj"), r"D:\other\a.rs"), "D:/other/a.rs");
        assert_eq!(normalize_path(Some(r"C:\work\proj"), r"C:\work\proj"), ".");
    }

    #[test]
    fn parses_shell_reads() {
        let r = shell_reads("sed -n '1980,2020p' src/entity/sql.rs");
        assert_eq!(r, [ShellRead { path: "src/entity/sql.rs".into(), lines: LineRange { start: 1980, end: Some(2020) } }]);

        let r = shell_reads("cat Cargo.toml");
        assert_eq!(r, [ShellRead { path: "Cargo.toml".into(), lines: LineRange::whole() }]);

        let r = shell_reads(r"Get-Content src\entity\sql.rs -TotalCount 50");
        assert_eq!(r, [ShellRead { path: r"src\entity\sql.rs".into(), lines: LineRange { start: 1, end: Some(50) } }]);

        let r = shell_reads("head -n 20 README.md");
        assert_eq!(r, [ShellRead { path: "README.md".into(), lines: LineRange { start: 1, end: Some(20) } }]);
        assert_eq!(shell_reads("head -3 a.txt")[0].lines, LineRange { start: 1, end: Some(3) });
        assert_eq!(shell_reads("head a.txt")[0].lines, LineRange { start: 1, end: Some(10) });
        assert_eq!(shell_reads("sed -n '10,$p' a.rs")[0].lines, LineRange { start: 10, end: None });
        assert_eq!(shell_reads("sed -n 7p a.rs")[0].lines, LineRange { start: 7, end: Some(7) });
    }

    #[test]
    fn shell_splits_commands_pipelines_and_quotes() {
        let r = shell_reads("cat a.rs; sed -n '10,20p' b.rs && cat c.txt");
        assert_eq!(r.len(), 3);
        assert_eq!((r[0].path.as_str(), r[1].lines), ("a.rs", LineRange { start: 10, end: Some(20) }));
        assert_eq!(r[2].path, "c.txt");

        let r = shell_reads("cat a.rs | head -n 5");
        assert_eq!(r, [ShellRead { path: "a.rs".into(), lines: LineRange { start: 1, end: Some(5) } }]);

        let r = shell_reads("Get-Content a.rs | Select-Object -First 7");
        assert_eq!(r, [ShellRead { path: "a.rs".into(), lines: LineRange { start: 1, end: Some(7) } }]);

        let r = shell_reads("Get-Content 'dir/my file.txt' -TotalCount 2");
        assert_eq!(r, [ShellRead { path: "dir/my file.txt".into(), lines: LineRange { start: 1, end: Some(2) } }]);

        let r = shell_reads("cat a.rs 2>/dev/null > out.txt");
        assert_eq!(r, [ShellRead { path: "a.rs".into(), lines: LineRange::whole() }]);

        assert!(shell_reads("ls -la; grep -n foo src/a.rs | head").is_empty());
        assert!(shell_reads("sed '10,20p' a.rs").is_empty(), "senza -n sed non e' una lettura semplice");
        assert!(shell_reads("Get-Content a.rs -Tail 5").is_empty(), "la coda non ha un inizio noto");
    }

    #[test]
    fn facts_track_reads_modifications_and_compaction() {
        let mut f = SessionFacts::default();
        assert!(f.is_empty());
        f.record_read("src/a.rs", LineRange::new(1, Some(10)));
        f.record_read("src/a.rs", LineRange::new(20, Some(30)));
        f.record_modified("src/a.rs");
        f.record_modified("src/a.rs");
        assert_eq!(f.modified, ["src/a.rs"]);
        f.record_compaction(Compaction { at: Some(100), before_tokens: Some(50_000), after_tokens: Some(8_000) });
        assert!(f.reads.iter().all(|r| r.before_compaction));
        f.record_read("src/b.rs", LineRange::whole());
        assert!(!f.reads[2].before_compaction);
        assert_eq!(f.compactions.len(), 1);
        assert_eq!(f.files_touched(), ["src/a.rs", "src/b.rs"]);
    }
}
