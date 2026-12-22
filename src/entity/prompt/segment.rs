//! Segmentazione del testo della finestra del prompt in blocchi.
//!
//! `segment` riceve il testo completo e gli intervalli (in byte) incollati dall'editor. Restituisce
//! blocchi contigui che coprono tutto il testo: nei tratti scritti a mano separa i blocchi fra
//! fence (codice) dalla prosa, mentre nei tratti incollati classifica i paragrafi in stack trace,
//! log, codice, JSON, griglia o diff. Il codice fra backtick dentro una frase resta prosa.

use std::ops::Range;

use serde_json::Value;

/// Origine di un blocco: scritto nell'editor o incollato.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    Written,
    Pasted,
}

/// Tipo di contenuto di un blocco.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlockKind {
    Prose,
    Code,
    Log,
    StackTrace,
    Json,
    Grid,
    Diff,
}

/// Un blocco di testo con la sua origine e il suo tipo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Block {
    /// Intervallo in byte nel testo di partenza.
    pub range: Range<usize>,
    pub origin: Origin,
    pub kind: BlockKind,
}

impl Block {
    /// Il testo del blocco dentro il testo di partenza.
    pub fn text<'a>(&self, source: &'a str) -> &'a str {
        &source[self.range.clone()]
    }
}

/// Divide `text` in blocchi, usando `pasted` per gli intervalli (in byte) incollati.
///
/// Gli intervalli fuori dal testo vengono tagliati, i confini che cadono dentro un carattere
/// vengono arretrati o avanzati al confine valido, e gli intervalli sovrapposti o adiacenti
/// vengono uniti.
pub fn segment(text: &str, pasted: &[Range<usize>]) -> Vec<Block> {
    if text.is_empty() {
        return Vec::new();
    }
    let pasted = normalize_pasted(text, pasted);
    let mut blocks = Vec::new();
    let mut pos = 0;
    for range in pasted {
        if pos < range.start {
            emit_region(text, pos, range.start, Origin::Written, &mut blocks);
        }
        emit_region(text, range.start, range.end, Origin::Pasted, &mut blocks);
        pos = range.end;
    }
    if pos < text.len() {
        emit_region(text, pos, text.len(), Origin::Written, &mut blocks);
    }
    blocks
}

fn normalize_pasted(text: &str, pasted: &[Range<usize>]) -> Vec<Range<usize>> {
    let len = text.len();
    let mut ranges = Vec::new();
    for r in pasted {
        let mut start = r.start.min(len);
        let mut end = r.end.min(len);
        if start > end {
            continue;
        }
        while start < end && !text.is_char_boundary(start) {
            start += 1;
        }
        while end > start && !text.is_char_boundary(end) {
            end -= 1;
        }
        if start < end {
            ranges.push(start..end);
        }
    }
    ranges.sort_by_key(|r| r.start);
    let mut merged: Vec<Range<usize>> = Vec::new();
    for r in ranges {
        if let Some(last) = merged.last_mut() {
            if r.start <= last.end {
                last.end = last.end.max(r.end);
                continue;
            }
        }
        merged.push(r);
    }
    merged
}

fn push_block(
    out: &mut Vec<Block>,
    start: usize,
    end: usize,
    origin: Origin,
    kind: BlockKind,
) {
    if start >= end {
        return;
    }
    if let Some(last) = out.last_mut() {
        if last.origin == origin && last.kind == kind && last.range.end == start {
            last.range.end = end;
            return;
        }
    }
    out.push(Block {
        range: start..end,
        origin,
        kind,
    });
}

#[derive(Clone, Copy)]
struct Line {
    start: usize,
    end: usize,
    /// Contenuto senza il terminatore di riga (`\r\n` o `\n`).
    content_len: usize,
}

fn lines_of(s: &str) -> Vec<Line> {
    let mut lines = Vec::new();
    let mut offset = 0;
    for part in s.split_inclusive('\n') {
        let start = offset;
        let end = offset + part.len();
        let mut content = part.strip_suffix('\n').unwrap_or(part);
        content = content.strip_suffix('\r').unwrap_or(content);
        lines.push(Line {
            start,
            end,
            content_len: content.len(),
        });
        offset = end;
    }
    lines
}

fn line_content<'a>(s: &'a str, line: &Line) -> &'a str {
    &s[line.start..line.start + line.content_len]
}

fn emit_region(
    text: &str,
    start: usize,
    end: usize,
    origin: Origin,
    out: &mut Vec<Block>,
) {
    if start >= end {
        return;
    }
    let region = &text[start..end];
    let lines = lines_of(region);
    let mut chunk_start = 0;
    let mut i = 0;
    while i < lines.len() {
        let content = line_content(region, &lines[i]);
        if let Some((ch, count)) = fence_open(content) {
            if chunk_start < lines[i].start {
                emit_plain(text, start + chunk_start, start + lines[i].start, origin, out);
            }
            let mut j = i + 1;
            let mut closing = None;
            while j < lines.len() {
                if fence_close(line_content(region, &lines[j]), ch, count) {
                    closing = Some(j);
                    break;
                }
                j += 1;
            }
            let block_end = match closing {
                Some(j) => start + lines[j].end,
                None => end,
            };
            push_block(out, start + lines[i].start, block_end, origin, BlockKind::Code);
            chunk_start = match closing {
                Some(j) => {
                    i = j + 1;
                    lines[j].end
                }
                None => {
                    i = lines.len();
                    lines[lines.len() - 1].end
                }
            };
            continue;
        }
        i += 1;
    }
    if chunk_start < region.len() {
        emit_plain(text, start + chunk_start, end, origin, out);
    }
}

fn fence_open(content: &str) -> Option<(char, usize)> {
    let trimmed = content.trim_start_matches(' ');
    if content.len() - trimmed.len() > 3 {
        return None;
    }
    let ch = trimmed.chars().next()?;
    if ch != '`' && ch != '~' {
        return None;
    }
    let count = trimmed.chars().take_while(|&c| c == ch).count();
    if count < 3 {
        return None;
    }
    Some((ch, count))
}

fn fence_close(content: &str, ch: char, min_count: usize) -> bool {
    let trimmed = content.trim_start_matches(' ');
    if content.len() - trimmed.len() > 3 {
        return false;
    }
    let count = trimmed.chars().take_while(|&c| c == ch).count();
    count >= min_count && trimmed[count..].trim().is_empty()
}

fn emit_plain(
    text: &str,
    start: usize,
    end: usize,
    origin: Origin,
    out: &mut Vec<Block>,
) {
    if start >= end {
        return;
    }
    match origin {
        Origin::Written => push_block(out, start, end, origin, BlockKind::Prose),
        Origin::Pasted => classify_pasted(text, start, end, out),
    }
}

fn classify_pasted(text: &str, start: usize, end: usize, out: &mut Vec<Block>) {
    let region = &text[start..end];
    let lines = lines_of(region);
    let mut local: Vec<(usize, usize, BlockKind)> = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        while i < lines.len() && line_content(region, &lines[i]).trim().is_empty() {
            i += 1;
        }
        if i >= lines.len() {
            break;
        }
        let first = i;
        while i < lines.len() && !line_content(region, &lines[i]).trim().is_empty() {
            i += 1;
        }
        let last = i - 1;
        let contents: Vec<&str> = (first..=last)
            .map(|idx| line_content(region, &lines[idx]))
            .collect();
        let para_start = start + lines[first].start;
        let para_end = start + lines[last].end;
        classify_paragraph(&contents, &lines[first..=last], start, para_start, para_end, &mut local);
    }
    if local.is_empty() {
        return;
    }
    local[0].0 = start;
    for idx in 1..local.len() {
        local[idx - 1].1 = local[idx].0;
    }
    if let Some(last) = local.last_mut() {
        last.1 = end;
    }
    let mut merged: Vec<(usize, usize, BlockKind)> = Vec::new();
    for (s, e, kind) in local {
        if let Some(last) = merged.last_mut() {
            if last.2 == kind {
                last.1 = e;
                continue;
            }
        }
        merged.push((s, e, kind));
    }
    for (s, e, kind) in merged {
        push_block(out, s, e, Origin::Pasted, kind);
    }
}

fn push_local(local: &mut Vec<(usize, usize, BlockKind)>, start: usize, end: usize, kind: BlockKind) {
    if start >= end {
        return;
    }
    if let Some(last) = local.last_mut() {
        if last.2 == kind && last.1 == start {
            last.1 = end;
            return;
        }
    }
    local.push((start, end, kind));
}

fn classify_paragraph(
    contents: &[&str],
    lines: &[Line],
    base: usize,
    para_start: usize,
    para_end: usize,
    local: &mut Vec<(usize, usize, BlockKind)>,
) {
    let joined = contents.join("\n");
    let trimmed = joined.trim();
    if (trimmed.starts_with('{') || trimmed.starts_with('['))
        && serde_json::from_str::<Value>(trimmed).is_ok()
    {
        push_local(local, para_start, para_end, BlockKind::Json);
        return;
    }
    if is_diff_paragraph(contents) {
        push_local(local, para_start, para_end, BlockKind::Diff);
        return;
    }
    if is_grid_paragraph(contents) {
        push_local(local, para_start, para_end, BlockKind::Grid);
        return;
    }

    let mut idx = 0;
    while idx < contents.len() {
        if let Some(marker) = contents[idx..]
            .iter()
            .position(|c| is_explicit_stack_start(c.trim()))
            .map(|p| idx + p)
        {
            if marker > idx {
                classify_quota(
                    &contents[idx..marker],
                    &lines[idx..marker],
                    base,
                    local,
                );
            }
            let mut end = marker + 1;
            while end < contents.len() {
                let cur = contents[end].trim();
                if is_stack_line(cur) {
                    end += 1;
                    continue;
                }
                if matches!(contents[end].chars().next(), Some(' ' | '\t'))
                    && !cur.is_empty()
                    && (is_stack_line(contents[end - 1].trim())
                        || is_explicit_stack_start(contents[end - 1].trim()))
                {
                    end += 1;
                    continue;
                }
                if is_exception_line(cur) {
                    end += 1;
                    continue;
                }
                break;
            }
            let s = base + lines[marker].start;
            let e = base + lines[end - 1].end;
            push_local(local, s, e, BlockKind::StackTrace);
            idx = end;
        } else {
            classify_quota(&contents[idx..], &lines[idx..], base, local);
            break;
        }
    }
}

fn classify_quota(
    contents: &[&str],
    lines: &[Line],
    base: usize,
    local: &mut Vec<(usize, usize, BlockKind)>,
) {
    if contents.is_empty() || lines.is_empty() {
        return;
    }
    let mut stack = 0usize;
    let mut log = 0usize;
    let mut code = 0usize;
    let mut total = 0usize;
    let markers = Markers::of(contents);
    let starts_with_item = markers.is_list_item(contents[0].trim());
    for c in contents {
        let t = c.trim();
        if t.is_empty() {
            continue;
        }
        total += 1;
        let mut class = classify_line(t);
        // Elenchi e citazioni Markdown sono prosa anche se nominano dei simboli.
        let continuation =
            starts_with_item && c.starts_with([' ', '\t']) && !t.ends_with([';', '{']);
        if class == LineClass::Code
            && (continuation || markers.is_list_item(t) || is_quote_line(t))
        {
            class = LineClass::Prose;
        }
        match class {
            LineClass::Stack => stack += 1,
            LineClass::Log => log += 1,
            LineClass::Code => code += 1,
            LineClass::Prose => {}
        }
    }
    let enough = |n: usize| total > 0 && n * 2 >= total;
    let kind = if enough(stack) && stack > 0 {
        BlockKind::StackTrace
    } else if enough(log) && log > 0 {
        BlockKind::Log
    } else if enough(code) && code > 0 {
        BlockKind::Code
    } else {
        BlockKind::Prose
    };
    let s = base + lines[0].start;
    let e = base + lines[lines.len() - 1].end;
    push_local(local, s, e, kind);
}

/// Cosa indicano `-`, `+` e `*` a inizio riga in un paragrafo: voci di elenco, oppure righe di
/// un diff senza intestazioni o di un commento a blocco.
struct Markers {
    diff: bool,
    comment: bool,
}

impl Markers {
    fn of(contents: &[&str]) -> Self {
        let lines = || contents.iter().map(|c| c.trim());
        let code_end = |t: &str| t.ends_with([';', '{', '}']);
        // Un diff ha sia righe tolte sia aggiunte, e almeno una finisce come il codice.
        let diff = lines().any(|t| t.starts_with("- "))
            && lines().any(|t| t.starts_with("+ "))
            && lines().any(|t| (t.starts_with("- ") || t.starts_with("+ ")) && code_end(t));
        let comment = lines().any(|t| t.starts_with("/*") || t.ends_with("*/"));
        Self { diff, comment }
    }

    fn is_list_item(&self, t: &str) -> bool {
        if t.starts_with("- ") || t.starts_with("+ ") {
            return !self.diff;
        }
        if t.starts_with("* ") {
            return !self.comment;
        }
        let digits = t.bytes().take_while(|b| b.is_ascii_digit()).count();
        digits > 0 && t[digits..].starts_with(". ")
    }
}

/// Citazione Markdown. Un `> ` seguito da un comando o da un'istruzione è un prompt di shell.
fn is_quote_line(t: &str) -> bool {
    let Some(rest) = t.strip_prefix("> ") else {
        return false;
    };
    let rest = without_inline_code(rest);
    !(rest.ends_with([';', '{']) || rest.contains("&&") || rest.contains("||"))
}

/// La riga con ogni tratto fra backtick sostituito da `_`; un backtick spaiato resta com'è.
fn without_inline_code(t: &str) -> String {
    let mut out = String::with_capacity(t.len());
    let mut rest = t;
    while let Some(open) = rest.find('`') {
        out.push_str(&rest[..open]);
        let ticks = rest[open..].bytes().take_while(|&b| b == b'`').count();
        let after = &rest[open + ticks..];
        match closing_ticks(after, ticks) {
            Some(end) => {
                out.push('_');
                rest = &after[end..];
            }
            None => {
                out.push_str(&rest[open..open + ticks]);
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// Fine del primo gruppo di esattamente `ticks` backtick in `s`.
fn closing_ticks(s: &str, ticks: usize) -> Option<usize> {
    let mut at = 0;
    while let Some(pos) = s[at..].find('`') {
        let start = at + pos;
        let count = s[start..].bytes().take_while(|&b| b == b'`').count();
        at = start + count;
        if count == ticks {
            return Some(at);
        }
    }
    None
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum LineClass {
    Stack,
    Log,
    Code,
    Prose,
}

fn classify_line(t: &str) -> LineClass {
    if is_stack_line(t) {
        LineClass::Stack
    } else if is_log_line(t) {
        LineClass::Log
    } else if is_code_line(t) {
        LineClass::Code
    } else {
        LineClass::Prose
    }
}

fn is_explicit_stack_start(t: &str) -> bool {
    t.starts_with("stack backtrace:")
        || t.starts_with("Traceback (most recent call last):")
        || t.starts_with("Exception in thread ")
}

fn is_stack_line(t: &str) -> bool {
    if t.is_empty() {
        return false;
    }
    if t.starts_with("stack backtrace:")
        || t.starts_with("Traceback (most recent call last):")
        || t.starts_with("Exception in thread ")
    {
        return true;
    }
    if t.starts_with("at ") || t.starts_with("at\t") {
        return true;
    }
    if t.starts_with("File \"") && t.contains("\", line ") {
        return true;
    }
    if t.starts_with("note: Some details are omitted")
        || t.starts_with("Note: Some details are omitted")
    {
        return true;
    }
    if t.starts_with("--- End of stack trace") || t.starts_with("--- End of inner exception") {
        return true;
    }
    let digits = t.bytes().take_while(|b| b.is_ascii_digit()).count();
    if digits > 0 && t[digits..].starts_with(": ") {
        return true;
    }
    is_exception_line(t)
}

fn is_exception_line(t: &str) -> bool {
    let Some(pos) = t.find(':') else {
        return false;
    };
    let head = t[..pos].trim();
    if head.contains(' ') {
        return false;
    }
    let name = head.rsplit('.').next().unwrap_or(head);
    (name.len() > 5 && name.ends_with("Error"))
        || (name.len() > 9 && name.ends_with("Exception"))
}

fn is_log_line(t: &str) -> bool {
    if t.is_empty() {
        return false;
    }
    if t.starts_with("running ") && t.contains(" test") {
        return true;
    }
    if t.starts_with("test ")
        && (t.contains(" ... ok")
            || t.contains(" ... FAILED")
            || t.contains(" ... ignored")
            || t.contains("... ok")
            || t.contains("... FAILED"))
    {
        return true;
    }
    if t.starts_with("test result:") {
        return true;
    }
    if t.starts_with("failures:") {
        return true;
    }
    if t.starts_with("---- ") && t.ends_with(" ----") {
        return true;
    }
    if t.starts_with("thread '") && t.contains("panicked") {
        return true;
    }
    if t.contains("panicked at ") {
        return true;
    }
    if t.starts_with("assertion ") && t.contains(" failed") {
        return true;
    }
    if t.starts_with("left:") || t.starts_with("right:") {
        return true;
    }
    if t.starts_with("error[")
        || t.starts_with("error: ")
        || t == "error:"
        || t.starts_with("warning: ")
        || t.starts_with("warning[")
    {
        return true;
    }
    if t.starts_with("Compiling ")
        || t.starts_with("Finished ")
        || t.starts_with("Checking ")
        || t.starts_with("Running `")
        || t.starts_with("Doc-tests ")
    {
        return true;
    }
    if has_log_prefix(t) {
        return true;
    }
    false
}

fn has_log_prefix(t: &str) -> bool {
    let mut rest = t;
    if let Some(inner) = rest.strip_prefix('[') {
        if let Some(pos) = inner.find(']') {
            let tag = &inner[..pos];
            if tag.chars().any(|c| c.is_ascii_digit())
                || is_level_word(tag.trim_matches(|c: char| !c.is_ascii_alphabetic()))
                || tag.eq_ignore_ascii_case("error")
                || tag.eq_ignore_ascii_case("warn")
                || tag.eq_ignore_ascii_case("info")
                || tag.eq_ignore_ascii_case("debug")
            {
                return true;
            }
            rest = inner[pos + 1..].trim_start();
        }
    } else if has_timestamp_prefix(rest) {
        let skip = rest
            .find(|c: char| c.is_whitespace())
            .map(|p| p + 1)
            .unwrap_or(rest.len());
        rest = rest[skip..].trim_start();
    }
    if let Some(inner) = rest.strip_prefix('[') {
        if let Some(pos) = inner.find(']') {
            let tag = inner[..pos].trim();
            if is_level_word(tag) {
                return true;
            }
        }
    }
    let token = rest
        .split_whitespace()
        .next()
        .unwrap_or("")
        .trim_matches(|c: char| c == ':' || c == '[' || c == ']');
    is_level_word(token)
}

fn is_level_word(word: &str) -> bool {
    matches!(
        word.to_ascii_uppercase().as_str(),
        "TRACE" | "DEBUG" | "INFO" | "WARN" | "WARNING" | "ERROR" | "FATAL" | "CRITICAL"
    )
}

fn has_timestamp_prefix(t: &str) -> bool {
    let b = t.as_bytes();
    if b.len() >= 10
        && b[0..4].iter().all(|c| c.is_ascii_digit())
        && b[4] == b'-'
        && b[5..7].iter().all(|c| c.is_ascii_digit())
        && b[7] == b'-'
        && b[8..10].iter().all(|c| c.is_ascii_digit())
    {
        return true;
    }
    if b.len() >= 8
        && b[0..2].iter().all(|c| c.is_ascii_digit())
        && b[2] == b':'
        && b[3..5].iter().all(|c| c.is_ascii_digit())
        && b[5] == b':'
        && b[6..8].iter().all(|c| c.is_ascii_digit())
    {
        return true;
    }
    false
}

fn is_code_line(t: &str) -> bool {
    if t.is_empty() {
        return false;
    }
    // I simboli citati fra backtick dentro una frase non fanno codice.
    let t = without_inline_code(t);
    let t = t.as_str();
    let first = t
        .split(|c: char| c.is_whitespace() || matches!(c, '(' | '{' | ':' | '!'))
        .next()
        .unwrap_or("");
    const KEYWORDS: &[&str] = &[
        "fn", "pub", "impl", "struct", "enum", "trait", "type", "use", "mod", "let", "const",
        "static", "mut", "return", "if", "else", "for", "while", "loop", "match", "def", "class",
        "import", "from", "function", "var", "async", "await", "public", "private", "protected",
        "void", "int", "string", "bool", "package", "SELECT", "INSERT", "UPDATE", "DELETE",
        "CREATE", "select", "insert", "update", "delete", "create", "#include", "#define",
        "#[derive",
    ];
    if KEYWORDS.contains(&first) {
        return true;
    }
    if t.starts_with("//") || t.starts_with("/*") || t.starts_with('*') && t.ends_with("*/") {
        return true;
    }
    if t.contains('{') || t.contains('}') || t.ends_with(';') {
        return true;
    }
    if t.contains("=>")
        || t.contains("->")
        || t.contains("::")
        || t.contains("==")
        || t.contains("!=")
        || t.contains("&&")
        || t.contains("||")
    {
        return true;
    }
    false
}

fn is_diff_paragraph(contents: &[&str]) -> bool {
    let nonempty: Vec<&str> = contents
        .iter()
        .copied()
        .filter(|c| !c.trim().is_empty())
        .collect();
    if nonempty.is_empty() {
        return false;
    }
    let mut has_marker = false;
    let mut diff_count = 0usize;
    for c in &nonempty {
        let tt = c.trim_start();
        if tt.starts_with("diff --git ")
            || tt.starts_with("@@")
            || c.starts_with("--- ")
            || c.starts_with("+++ ")
        {
            has_marker = true;
            diff_count += 1;
        } else if c.starts_with("index ")
            || c.starts_with("new file mode")
            || c.starts_with("deleted file mode")
            || c.starts_with("old mode")
            || c.starts_with("new mode")
            || c.starts_with("rename from")
            || c.starts_with("rename to")
            || c.starts_with("similarity index")
            || c.starts_with("Binary files")
            || c.starts_with('+')
            || c.starts_with('-')
            || c.starts_with(' ')
        {
            diff_count += 1;
        }
    }
    has_marker && diff_count * 10 >= nonempty.len() * 6
}

fn is_grid_paragraph(contents: &[&str]) -> bool {
    let nonempty: Vec<&str> = contents
        .iter()
        .copied()
        .map(|c| c.trim_end())
        .filter(|c| !c.trim().is_empty())
        .collect();
    if nonempty.is_empty() {
        return false;
    }
    if nonempty.iter().all(|l| {
        l.contains('\t') && l.split('\t').filter(|c| !c.trim().is_empty()).count() >= 2
    }) {
        return true;
    }
    let pipe_row = |l: &str| {
        let t = l.trim();
        t.matches('|').count() >= 2 && (t.starts_with('|') || t.ends_with('|'))
    };
    let border = |l: &str| {
        let t = l.trim();
        !t.is_empty()
            && t.chars()
                .all(|c| matches!(c, '+' | '-' | '=' | '|' | ' '))
            && t.contains('-')
            && t.contains('+')
    };
    nonempty.iter().all(|l| pipe_row(l) || border(l))
        && nonempty.iter().any(|l| pipe_row(l))
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOG_SPLIT: &str = include_str!("testdata/i02_log_split.txt");
    const JSON_TEN_LINES: &str = include_str!("testdata/i02_json.json");
    const GRID_TSV: &str = include_str!("testdata/i02_grid.tsv");
    const GRID_SQL: &str = include_str!("testdata/i02_grid_sql.txt");
    const STACK_DOTNET: &str = include_str!("testdata/i02_stack_dotnet.txt");
    const STACK_PYTHON: &str = include_str!("testdata/i02_stack_python.txt");
    const DIFF: &str = include_str!("testdata/i02_diff.txt");
    const PROSE_INLINE_FENCE: &str = include_str!("testdata/i02_prose_inline_fence.md");

    fn kinds_in(blocks: &[Block], origin: Origin) -> Vec<BlockKind> {
        blocks
            .iter()
            .filter(|b| b.origin == origin)
            .map(|b| b.kind)
            .collect()
    }

    fn assert_covers(text: &str, blocks: &[Block]) {
        let mut pos = 0;
        for b in blocks {
            assert_eq!(b.range.start, pos, "buco o sovrapposizione: {b:?}");
            pos = b.range.end;
        }
        assert_eq!(pos, text.len(), "i blocchi non coprono tutto il testo");
    }

    // I-02.1: frase scritta, riga vuota, log di split incollato.
    #[test]
    fn written_prose_followed_by_pasted_log_with_stack_trace() {
        let phrase = "il test di split non passa più dopo le modifiche di ieri, sistemalo";
        let text = format!("{phrase}\n\n{LOG_SPLIT}");
        let pasted_start = phrase.len() + 2;
        let blocks = segment(&text, &[pasted_start..text.len()]);
        assert_covers(&text, &blocks);

        let written: Vec<&Block> = blocks.iter().filter(|b| b.origin == Origin::Written).collect();
        assert_eq!(written.len(), 1);
        assert_eq!(written[0].kind, BlockKind::Prose);
        assert!(written[0].text(&text).contains(phrase));

        let pasted = kinds_in(&blocks, Origin::Pasted);
        assert!(pasted.contains(&BlockKind::Log), "{pasted:?}");
        assert!(pasted.contains(&BlockKind::StackTrace), "{pasted:?}");

        let stack = blocks
            .iter()
            .find(|b| b.kind == BlockKind::StackTrace)
            .expect("manca lo stack trace");
        assert_eq!(stack.origin, Origin::Pasted);
        let stack_text = stack.text(&text);
        assert!(stack_text.starts_with("stack backtrace:"), "{stack_text:?}");
        assert!(
            stack_text.trim_end().ends_with("note: Some details are omitted, run with `RUST_BACKTRACE=full` for a verbose backtrace."),
            "{stack_text:?}"
        );
        assert!(!stack_text.contains("test result: FAILED"));
        assert!(!stack_text.contains("panicked at"));
    }

    // I-02.2: JSON di dieci righe senza fence.
    #[test]
    fn pasted_json_without_fence() {
        let blocks = segment(JSON_TEN_LINES, &[0..JSON_TEN_LINES.len()]);
        assert_covers(JSON_TEN_LINES, &blocks);
        assert_eq!(kinds_in(&blocks, Origin::Pasted), vec![BlockKind::Json]);
        assert_eq!(JSON_TEN_LINES.lines().filter(|l| !l.trim().is_empty()).count(), 10);
    }

    // I-02.3: tre righe incollate da un foglio di calcolo separate da tabulazioni.
    #[test]
    fn pasted_tab_separated_grid() {
        let blocks = segment(GRID_TSV, &[0..GRID_TSV.len()]);
        assert_covers(GRID_TSV, &blocks);
        assert_eq!(kinds_in(&blocks, Origin::Pasted), vec![BlockKind::Grid]);
    }

    // I-02.4: frase con `split` fra backtick e poi blocco fra tre backtick con etichetta rust.
    #[test]
    fn written_inline_backticks_stay_prose_and_fenced_block_is_code() {
        let blocks = segment(PROSE_INLINE_FENCE, &[]);
        assert_covers(PROSE_INLINE_FENCE, &blocks);
        assert_eq!(kinds_in(&blocks, Origin::Written), vec![BlockKind::Prose, BlockKind::Code]);
        assert!(blocks[0].text(PROSE_INLINE_FENCE).contains("`split`"));
        let code = blocks[1].text(PROSE_INLINE_FENCE);
        assert!(code.starts_with("```rust"));
        assert!(code.contains("fn split"));
        assert!(code.trim_end().ends_with("```"));
    }

    // I-02.5: una frase sola incollata resta prosa incollata, non log.
    #[test]
    fn pasted_single_sentence_is_prose() {
        let text = "il test non passa per colpa di un caso limite";
        let blocks = segment(text, &[0..text.len()]);
        assert_eq!(blocks.len(), 1);
        assert_eq!(blocks[0].origin, Origin::Pasted);
        assert_eq!(blocks[0].kind, BlockKind::Prose);
    }

    #[test]
    fn pasted_stack_traces_dotnet_and_python() {
        for (text, expected_start) in [
            (STACK_DOTNET, "System.NullReferenceException"),
            (STACK_PYTHON, "Traceback (most recent call last):"),
        ] {
            let blocks = segment(text, &[0..text.len()]);
            assert_covers(text, &blocks);
            assert_eq!(kinds_in(&blocks, Origin::Pasted), vec![BlockKind::StackTrace], "{text}");
            assert!(blocks[0].text(text).starts_with(expected_start));
        }
    }

    #[test]
    fn pasted_diff_is_diff() {
        let blocks = segment(DIFF, &[0..DIFF.len()]);
        assert_covers(DIFF, &blocks);
        assert_eq!(kinds_in(&blocks, Origin::Pasted), vec![BlockKind::Diff]);
    }

    #[test]
    fn pasted_sql_grid_is_grid() {
        let blocks = segment(GRID_SQL, &[0..GRID_SQL.len()]);
        assert_covers(GRID_SQL, &blocks);
        assert_eq!(kinds_in(&blocks, Origin::Pasted), vec![BlockKind::Grid]);
    }

    #[test]
    fn pasted_code_paragraph_is_code() {
        let text = "fn main() {\n    let x = 1;\n    println!(\"{}\", x);\n}\n";
        let blocks = segment(text, &[0..text.len()]);
        assert_eq!(kinds_in(&blocks, Origin::Pasted), vec![BlockKind::Code]);
    }

    #[test]
    fn pasted_fenced_json_is_code_not_json() {
        let text = "```json\n{\n  \"a\": 1\n}\n```\n";
        let blocks = segment(text, &[0..text.len()]);
        assert_covers(text, &blocks);
        assert_eq!(kinds_in(&blocks, Origin::Pasted), vec![BlockKind::Code]);
    }

    #[test]
    fn pasted_prose_with_inline_code_stays_prose() {
        let text = "la funzione `split` non gestisce i blocchi PL/SQL, controlla il caso.\n";
        let blocks = segment(text, &[0..text.len()]);
        assert_eq!(kinds_in(&blocks, Origin::Pasted), vec![BlockKind::Prose]);
    }

    #[test]
    fn invalid_json_falls_back_to_classification() {
        let text = "{\n  \"id\": 41,\n  \"nome\": \"Ro\n";
        let blocks = segment(text, &[0..text.len()]);
        assert_covers(text, &blocks);
        assert!(blocks.iter().all(|b| b.kind != BlockKind::Json));
    }

    #[test]
    fn mixed_written_and_pasted_keep_origin_and_cover_text() {
        let text = "inizio\n\nline one\tvalue\nline two\tvalue\n\nfine";
        let pasted_start = text.find("line one").unwrap();
        let pasted_end = text.find("fine").unwrap();
        let blocks = segment(
            text,
            &[Range {
                start: pasted_start,
                end: pasted_end,
            }],
        );
        assert_covers(text, &blocks);
        assert_eq!(blocks[0].origin, Origin::Written);
        assert_eq!(blocks[0].kind, BlockKind::Prose);
        let grid = blocks.iter().find(|b| b.kind == BlockKind::Grid).unwrap();
        assert_eq!(grid.origin, Origin::Pasted);
        assert_eq!(blocks.last().unwrap().origin, Origin::Written);
        assert_eq!(blocks.last().unwrap().kind, BlockKind::Prose);
    }

    #[test]
    fn unsorted_overlapping_and_out_of_bounds_ranges_are_normalized() {
        let text = "uno\ndue\ntre\n";
        let blocks = segment(text, &[10..200, 0..8, 4..10]);
        assert_covers(text, &blocks);
        assert_eq!(blocks.len(), 1);
        assert_eq!(blocks[0].origin, Origin::Pasted);
    }

    fn pasted_kinds(text: &str) -> Vec<BlockKind> {
        let blocks = segment(text, &[0..text.len()]);
        assert_covers(text, &blocks);
        kinds_in(&blocks, Origin::Pasted)
    }

    #[test]
    fn pasted_list_with_backticks_and_symbols_is_prose() {
        let text = "- usa `a::b` e `x -> y`\n- il tipo Foo::Bar resta\n* passa da A -> B\n+ se `if` && `for`\n";
        assert_eq!(pasted_kinds(text), vec![BlockKind::Prose]);
    }

    #[test]
    fn pasted_numbered_list_is_prose() {
        let text = "1. apri `Cargo::new`\n2. cambia A -> B\n10. controlla x == y\n";
        assert_eq!(pasted_kinds(text), vec![BlockKind::Prose]);
    }

    #[test]
    fn pasted_multiline_list_item_is_prose() {
        let text = "- la prima voce continua\n  con Foo::bar e poi\n  if serve -> si passa oltre\n  use quello che c'è\n";
        assert_eq!(pasted_kinds(text), vec![BlockKind::Prose]);
    }

    #[test]
    fn pasted_list_after_sentence_is_prose() {
        let text = "Le regole sono queste:\n- niente `unwrap()` in `a::b`\n- il flusso è A -> B\n";
        assert_eq!(pasted_kinds(text), vec![BlockKind::Prose]);
    }

    #[test]
    fn pasted_list_then_blank_line_and_code_keeps_both_kinds() {
        let text = "- chiama `run::all`\n- poi A -> B\n\nfn main() {\n    run::all();\n}\n";
        assert_eq!(pasted_kinds(text), vec![BlockKind::Prose, BlockKind::Code]);
    }

    #[test]
    fn pasted_documentation_section_of_claude_md_is_prose() {
        let text = r"## Documentazione

- [docs/ARCHITETTURA.md](docs/ARCHITETTURA.md) — struttura del progetto, architettura Entity-Boundary-Control, scelte architetturali e tecnologiche, piano, stato, storico decisioni
- Issue GitHub con label `feature` — feature da fare e fatte (`Show-FeatureTree` in `scripts/features-gh.ps1`)
- [features/FEATURES.md](features/FEATURES.md), [features/IMPLEMENTED-FEATURES.md](features/IMPLEMENTED-FEATURES.md) — archivio delle feature prima della migrazione su GitHub
- [docs/kb/](docs/kb/README.md) — knowledge base funzionale: cosa fa l'app per area, come la vede l'utente (aggiornata a ogni feature implementata)
- [docs/studi/](docs/studi/) — studi e approfondimenti
- Ambiente di sviluppo: `. .\dev.ps1` (PATH, Zig 0.15.2, `CARGO_TARGET_DIR` fuori da OneDrive, uno per worktree; nei worktree nuovi copia la base `C:\dev\target\_base` e usa 3 job)
- Prima di avviare agenti in parallelo: `.\scripts\build-base.ps1` (non fa nulla se la base è aggiornata). Non impostare `CARGO_INCREMENTAL`
- Worktree temporanei di implementazione: `..\spritzer-worktree\<nome>` (fuori dal repo; pulizia con `scripts/cleanup-worktrees.ps1`)

Gli studi e gli approfondimenti vanno in `docs/studi/`.
";
        assert_eq!(pasted_kinds(text), vec![BlockKind::Prose]);
    }

    #[test]
    fn pasted_rust_function_stays_code() {
        let text = "pub fn total(items: &[Item]) -> usize {\n    let mut sum = 0;\n    for item in items {\n        sum += item.size;\n    }\n    sum\n}\n";
        assert_eq!(pasted_kinds(text), vec![BlockKind::Code]);
    }

    #[test]
    fn pasted_quote_with_symbols_is_prose() {
        let text = "> il modulo a::b chiama c -> d\n> e usa `x && y`\n";
        assert_eq!(pasted_kinds(text), vec![BlockKind::Prose]);
    }

    #[test]
    fn ambiguous_markers_in_real_code_stay_code() {
        for text in [
            "- let total = 1;\n+ let total = 2;\n",
            "/**\n * a -> b\n * c::d\n */\n",
            "> cargo build && cargo test\n> npm ci || exit 1\n",
        ] {
            assert_eq!(pasted_kinds(text), vec![BlockKind::Code], "{text}");
        }
    }

    #[test]
    fn indented_statements_under_a_list_item_stay_code() {
        let text = "- esempio\n    let a = 1;\n    match a {\n    let b = 2;\n";
        assert_eq!(pasted_kinds(text), vec![BlockKind::Code]);
    }

    #[test]
    fn inline_code_is_removed_only_when_closed() {
        assert_eq!(without_inline_code("usa `a::b` e ``c`d`` qui"), "usa _ e _ qui");
        assert_eq!(without_inline_code("un ` spaiato a::b"), "un ` spaiato a::b");
    }

    #[test]
    fn empty_text_has_no_blocks() {
        assert!(segment("", &[0..10]).is_empty());
    }

    #[test]
    fn block_text_returns_its_slice() {
        let text = "ciao";
        let blocks = segment(text, &[]);
        assert_eq!(blocks[0].text(text), "ciao");
    }
}
