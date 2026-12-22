//! Intervalli di righe dei riferimenti (caso I-16): un simbolo o una sezione Markdown citati
//! diventano `file:inizio-fine`, cos├¼ l'agente legge solo quel pezzo.
//!
//! Tutte le funzioni sono pure: ricevono il testo del file (e la riga della definizione, come la
//! d├á l'indice, o il titolo della sezione) e restituiscono righe 1-based, estremi inclusi, come
//! le mostra l'editor.

use crate::entity::text::markdown::{self, Block, Node};

/// Intervallo di righe 1-based, estremi inclusi (`file:inizio-fine`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LineRange {
    pub start: u32,
    pub end: u32,
}

impl LineRange {
    /// Numero di righe comprese nell'intervallo (almeno 1).
    pub fn len(&self) -> u32 {
        self.end.saturating_sub(self.start) + 1
    }

    /// Intervallo vuoto (nessuna riga).
    pub fn is_empty(&self) -> bool {
        self.end < self.start
    }
}

/// Riferimento nel formato `file:inizio-fine`.
pub fn pointer(path: &str, range: LineRange) -> String {
    format!("{path}:{}-{}", range.start, range.end)
}

/// Intervallo di un simbolo: dal suo commento di documentazione alla fine della definizione.
/// `def_line` ├¿ la riga 0-based della definizione (come `Def::line` dell'indice).
///
/// La fine si trova contando le parentesi graffe dalla riga della definizione (un'istruzione
/// senza corpo termina al `;`); se non c'├¿ un corpo a graffe (es. Python) si va fino all'ultima
/// riga rientrata, quindi all'ultima riga del file se il simbolo ├¿ l'ultimo.
pub fn symbol_range(src: &str, def_line: usize) -> Option<LineRange> {
    let lines: Vec<&str> = src.lines().map(|l| l.strip_suffix('\r').unwrap_or(l)).collect();
    if def_line >= lines.len() {
        return None;
    }
    let start = doc_start(&lines, def_line);
    let end = definition_end(&lines, def_line);
    Some(LineRange {
        start: start as u32 + 1,
        end: end as u32 + 1,
    })
}

/// Come [`symbol_range`], ma gi├á formattato in `path:inizio-fine`.
pub fn symbol_pointer(path: &str, src: &str, def_line: usize) -> Option<String> {
    symbol_range(src, def_line).map(|r| pointer(path, r))
}

/// Riga 0-based da cui comincia il simbolo: il primo commento di documentazione sopra la
/// definizione (righe `///`, `//`, `#` o blocco `/** ... */`); gli attributi `#[...]` e i
/// decoratori `@...` fra commento e definizione si saltano.
fn doc_start(lines: &[&str], def_line: usize) -> usize {
    let mut i = def_line;
    let mut start = def_line;
    while i > 0 {
        let t = lines[i - 1].trim();
        if t.is_empty() {
            break;
        }
        if t.starts_with("#[") || t.starts_with('@') {
            i -= 1;
            continue;
        }
        if is_line_doc(t) {
            i -= 1;
            start = i;
            continue;
        }
        if t.ends_with("*/") {
            if let Some(j) = block_doc_start(lines, i - 1) {
                i = j;
                start = j;
                continue;
            }
        }
        break;
    }
    start
}

fn is_line_doc(t: &str) -> bool {
    t.starts_with("//") || (t.starts_with('#') && !t.starts_with("#[") && !t.starts_with("#!"))
}

/// Se la riga `end` chiude un blocco `/** ... */`, riga 0-based del suo inizio.
fn block_doc_start(lines: &[&str], end: usize) -> Option<usize> {
    if let Some(pos) = lines[end].find("/**") {
        return (lines[end][..pos].trim().is_empty()).then_some(end);
    }
    let mut j = end;
    while j > 0 {
        j -= 1;
        let t = lines[j].trim();
        if let Some(pos) = t.find("/**") {
            return t[..pos].trim().is_empty().then_some(j);
        }
        if !(t.starts_with('*') || t.is_empty()) {
            return None;
        }
    }
    None
}

/// Riga 0-based dell'ultima riga della definizione che comincia a `def_line`.
fn definition_end(lines: &[&str], def_line: usize) -> usize {
    let mut braces: i32 = 0;
    let mut parens: i32 = 0;
    let mut brackets: i32 = 0;
    let mut opened = false;
    let mut block_comment = false;
    let mut quote: Option<char> = None;

    for (idx, line) in lines.iter().enumerate().skip(def_line) {
        let chars: Vec<char> = line.chars().collect();
        let mut k = 0;
        while k < chars.len() {
            let c = chars[k];
            let next = chars.get(k + 1).copied();
            if block_comment {
                if c == '*' && next == Some('/') {
                    block_comment = false;
                    k += 2;
                } else {
                    k += 1;
                }
                continue;
            }
            if let Some(q) = quote {
                if c == '\\' {
                    k += 2;
                } else {
                    if c == q {
                        quote = None;
                    }
                    k += 1;
                }
                continue;
            }
            match c {
                '/' if next == Some('/') => break,
                '/' if next == Some('*') => {
                    block_comment = true;
                    k += 2;
                }
                '"' | '`' => {
                    quote = Some(c);
                    k += 1;
                }
                '\'' => {
                    if let Some(after) = single_quoted_end(&chars, k) {
                        k = after;
                    } else {
                        k += 1;
                    }
                }
                '{' => {
                    braces += 1;
                    opened = true;
                    k += 1;
                }
                '}' => {
                    if braces > 0 {
                        braces -= 1;
                        if opened && braces == 0 && parens == 0 && brackets == 0 {
                            return idx;
                        }
                    }
                    k += 1;
                }
                '(' => {
                    parens += 1;
                    k += 1;
                }
                ')' => {
                    parens = (parens - 1).max(0);
                    k += 1;
                }
                '[' => {
                    brackets += 1;
                    k += 1;
                }
                ']' => {
                    brackets = (brackets - 1).max(0);
                    k += 1;
                }
                ';' if !opened && parens == 0 && brackets == 0 => return idx,
                _ => k += 1,
            }
        }
    }

    // Senza corpo a graffe n├® `;` (Python, Ruby...): finisce prima della riga successiva con
    // rientro uguale o minore, altrimenti all'ultima riga del file.
    let base = indent(lines[def_line]);
    let mut end = lines.len() - 1;
    for (idx, line) in lines.iter().enumerate().skip(def_line + 1) {
        if line.trim().is_empty() {
            continue;
        }
        if indent(line) <= base {
            end = idx - 1;
            break;
        }
    }
    while end > def_line && lines[end].trim().is_empty() {
        end -= 1;
    }
    end
}

/// Fine di un letterale fra apici singoli a partire da `k` (indice del primo `'`), se lo ├¿:
/// carattere (`'x'`, `'\n'`) o stringa breve fra apici; `None` per le lifetime Rust (`'a`).
fn single_quoted_end(chars: &[char], k: usize) -> Option<usize> {
    let after = *chars.get(k + 1)?;
    if after == '\\' {
        let mut j = k + 3;
        while j < chars.len() && j <= k + 8 {
            if chars[j] == '\'' {
                return Some(j + 1);
            }
            j += 1;
        }
        return None;
    }
    if chars.get(k + 2) == Some(&'\'') {
        return Some(k + 3);
    }
    // Stringa fra apici singoli: identificatore seguito subito da `'` (JS/Python); una lifetime
    // (`'a>`, `'a,`) non ha l'apice di chiusura attaccato al nome.
    if after.is_alphabetic() || after == '_' {
        let mut j = k + 2;
        while j < chars.len() && (chars[j].is_alphanumeric() || chars[j] == '_') {
            j += 1;
        }
        if chars.get(j) == Some(&'\'') {
            return Some(j + 1);
        }
    }
    None
}

fn indent(line: &str) -> usize {
    line.chars().take_while(|c| c.is_whitespace()).map(|c| if c == '\t' { 4 } else { 1 }).sum()
}

struct Heading {
    line: usize,
    level: u8,
    text: String,
    anchor: String,
}

/// Intervallo di una sezione Markdown: dal titolo alla riga prima del titolo successivo di
/// livello uguale o superiore (all'ultima riga del file se non ce n'├¿). `heading` pu├▓ essere
/// il testo del titolo o la sua ancora (`#come-qui`), senza distinzione di maiuscole.
pub fn markdown_section_range(src: &str, heading: &str) -> Option<LineRange> {
    let mut headings = Vec::new();
    walk_headings(&markdown::parse(src), &mut headings);
    headings.sort_by_key(|h| h.line);
    let want = heading.trim().trim_start_matches('#');
    let want_slug = markdown::slug(want);
    let idx = headings.iter().position(|h| {
        h.text.trim().eq_ignore_ascii_case(want)
            || h.anchor == want_slug
            || h.anchor.eq_ignore_ascii_case(want)
    })?;
    let h = &headings[idx];
    let start = h.line as u32 + 1;
    let end = headings[idx + 1..]
        .iter()
        .find(|n| n.level <= h.level)
        .map(|n| n.line as u32)
        .unwrap_or_else(|| src.lines().count().max(1) as u32);
    Some(LineRange { start, end: end.max(start) })
}

/// Come [`markdown_section_range`], ma gi├á formattato in `path:inizio-fine`.
pub fn markdown_section_pointer(path: &str, src: &str, heading: &str) -> Option<String> {
    markdown_section_range(src, heading).map(|r| pointer(path, r))
}

fn walk_headings(nodes: &[Node], out: &mut Vec<Heading>) {
    for n in nodes {
        match &n.block {
            Block::Heading { level, content, anchor } => out.push(Heading {
                line: n.line,
                level: *level,
                text: markdown::plain(content),
                anchor: anchor.clone(),
            }),
            Block::Quote(body) | Block::Alert { body, .. } => walk_headings(body, out),
            Block::Details { body, .. } => walk_headings(body, out),
            Block::List { items, .. } => {
                for item in items {
                    walk_headings(&item.body, out);
                }
            }
            Block::Footnotes(notes) => {
                for note in notes {
                    walk_headings(&note.body, out);
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RUST: &str = "\
use x;

/// Divide `text` nelle sue istruzioni.
/// Seconda riga del commento.
pub fn split(text: &str) -> Vec<String> {
    let s = \"} non chiude\";
    // } neppure questo
    if text.is_empty() {
        return Vec::new();
    }
    vec![s.to_string()]
}

fn dopo() {}
";

    #[test]
    fn symbol_from_doc_comment_to_closing_brace() {
        let def_line = 4; // `pub fn split`
        assert_eq!(symbol_range(RUST, def_line), Some(LineRange { start: 3, end: 12 }));
        assert_eq!(
            symbol_pointer("src/entity/sql.rs", RUST, def_line).as_deref(),
            Some("src/entity/sql.rs:3-12")
        );
    }

    #[test]
    fn symbol_last_in_file_reaches_last_line() {
        let src = "/// Fine.\npub fn ultima() -> u8 {\n    1\n}\n";
        assert_eq!(symbol_range(src, 1), Some(LineRange { start: 1, end: 4 }));
    }

    #[test]
    fn symbol_without_doc_and_one_line_declaration() {
        let src = "pub struct Foo;\n\npub fn dopo() {}\n";
        assert_eq!(symbol_range(src, 0), Some(LineRange { start: 1, end: 1 }));
        assert_eq!(symbol_range(src, 2), Some(LineRange { start: 3, end: 3 }));
    }

    #[test]
    fn symbol_block_doc_and_attribute() {
        let src = "/** Documentazione\n * su due righe.\n */\n#[inline]\npub fn f() {\n}\n";
        assert_eq!(symbol_range(src, 4), Some(LineRange { start: 1, end: 6 }));
    }

    #[test]
    fn symbol_python_indentation_and_last() {
        let src = "# doc\ndef prima(a):\n    if a:\n        return 1\n    return 0\n\ndef seconda():\n    return 2\n";
        assert_eq!(symbol_range(src, 1), Some(LineRange { start: 1, end: 5 }));
        assert_eq!(symbol_range(src, 6), Some(LineRange { start: 7, end: 8 }));
    }

    #[test]
    fn symbol_invalid_line() {
        assert_eq!(symbol_range("", 0), None);
        assert_eq!(symbol_range("a\n", 1), None);
    }

    #[test]
    fn markdown_section_to_next_same_or_higher_heading() {
        let src = "# Titolo\n\n## Misure\n\ntesto\n\n### Dettaglio\n\nx\n\n## Storico\n\nfine\n";
        // `## Misure` (riga 3) include il sottotitolo `### Dettaglio` e finisce prima di `## Storico`.
        assert_eq!(markdown_section_range(src, "Misure"), Some(LineRange { start: 3, end: 10 }));
        assert_eq!(markdown_section_range(src, "#misure"), Some(LineRange { start: 3, end: 10 }));
        // `### Dettaglio` finisce anch'esso prima di `## Storico` (livello superiore).
        assert_eq!(markdown_section_range(src, "Dettaglio"), Some(LineRange { start: 7, end: 10 }));
        // L'ultima sezione arriva all'ultima riga del file.
        assert_eq!(markdown_section_range(src, "Storico"), Some(LineRange { start: 11, end: 13 }));
        assert_eq!(
            markdown_section_pointer("docs/ARCHITETTURA.md", src, "Misure").as_deref(),
            Some("docs/ARCHITETTURA.md:3-10")
        );
    }

    #[test]
    fn markdown_same_level_ends_before_next_same_level() {
        let src = "## A\nuno\n\n## B\ndue\n";
        assert_eq!(markdown_section_range(src, "A"), Some(LineRange { start: 1, end: 3 }));
        assert_eq!(markdown_section_range(src, "B"), Some(LineRange { start: 4, end: 5 }));
        assert_eq!(markdown_section_range(src, "Manca"), None);
    }

    #[test]
    fn markdown_setext_and_inline_code_heading() {
        let src = "Grande\n======\n\ncodice\n\n`fn` qui\n---------\n\ntesto\n";
        assert_eq!(markdown_section_range(src, "Grande"), Some(LineRange { start: 1, end: 9 }));
        assert_eq!(markdown_section_range(src, "fn qui"), Some(LineRange { start: 6, end: 9 }));
    }
}
