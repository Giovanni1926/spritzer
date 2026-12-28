//! Intervalli di righe dei riferimenti (caso I-16): un simbolo o una sezione Markdown citati
//! diventano `file:inizio-fine`, così l'agente legge solo quel pezzo.
//!
//! Tutte le funzioni sono pure: ricevono il testo del file (e la riga della definizione, come la
//! dà l'indice, o il titolo della sezione) e restituiscono righe 1-based, estremi inclusi, come
//! le mostra l'editor.

use crate::entity::index::SymbolKind;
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

/// Come si riconoscono commenti e corpi, dall'estensione del file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Style {
    /// Corpi fra graffe (Rust, C, C#, Java, JS, TS, Go...).
    Braces,
    /// Corpi a rientro (Python).
    Indented,
    /// Graffe e commenti con `#` (PowerShell, shell).
    Hash,
    /// Graffe assenti, istruzioni chiuse da `;`, commenti con `--`.
    Sql,
}

/// `None` per i linguaggi di cui non si sa trovare la fine di una definizione (`end`, `then`...).
fn style_of(path: &str) -> Option<Style> {
    let ext = path.rsplit_once('.')?.1.to_ascii_lowercase();
    Some(match ext.as_str() {
        "rs" | "c" | "h" | "cpp" | "cxx" | "cc" | "hpp" | "hh" | "cs" | "java" | "kt" | "kts" | "js" | "jsx" | "mjs"
        | "cjs" | "ts" | "tsx" | "go" | "swift" | "php" | "scala" | "zig" | "dart" | "css" | "scss" | "less" | "svelte"
        | "vue" => Style::Braces,
        "py" | "pyw" => Style::Indented,
        "ps1" | "psm1" | "sh" | "bash" | "zsh" => Style::Hash,
        "sql" => Style::Sql,
        _ => return None,
    })
}

/// Intervallo di un simbolo: dal suo commento di documentazione alla fine della definizione.
/// `def_line` è la riga 0-based della definizione (come `Def::line` dell'indice); `path` serve a
/// riconoscere il linguaggio (`None` se non lo si sa leggere).
///
/// La fine si trova contando le parentesi graffe dalla riga della definizione (un'istruzione
/// senza corpo termina al `;` o dove le righe tornano al suo rientro); in Python si va fino
/// all'ultima riga rientrata, quindi all'ultima riga del file se il simbolo è l'ultimo.
pub fn symbol_range(path: &str, src: &str, def_line: usize) -> Option<LineRange> {
    let style = style_of(path)?;
    let lines: Vec<&str> = src.lines().map(|l| l.strip_suffix('\r').unwrap_or(l)).collect();
    if def_line >= lines.len() {
        return None;
    }
    let start = doc_start(&lines, def_line, style);
    let end = definition_end(&lines, def_line, style);
    Some(LineRange {
        start: start as u32 + 1,
        end: end as u32 + 1,
    })
}

/// Intervallo di una definizione trovata dall'indice, controllata sul testo com'è ora: `name` deve
/// stare alla colonna `col` (byte) della riga `def_line`. `None` se il file è cambiato, il
/// linguaggio non si sa leggere o la fine non è affidabile: meglio la sola riga che un intervallo
/// sbagliato.
pub fn definition_range(
    path: &str,
    src: &str,
    def_line: usize,
    col: usize,
    name: &str,
    kind: SymbolKind,
) -> Option<LineRange> {
    let line = src.lines().nth(def_line)?;
    let rest = line.get(col..)?.strip_prefix(name)?;
    let word = |c: char| c.is_alphanumeric() || c == '_';
    if name.is_empty() || rest.starts_with(word) || line[..col].ends_with(word) {
        return None;
    }
    // Il corpo di procedure e funzioni SQL ha i suoi `;`: la fine non si sa.
    if kind == SymbolKind::Sql {
        let low = line.to_ascii_lowercase();
        if ["procedure", "function", "trigger", "package", " proc "].iter().any(|w| low.contains(w)) {
            return None;
        }
    }
    symbol_range(path, src, def_line)
}

/// Riga 0-based da cui comincia il simbolo: il primo commento di documentazione sopra la
/// definizione (righe `///`, `//`, `#` o blocco `/** ... */`); gli attributi `#[...]` e i
/// decoratori `@...` fra commento e definizione si saltano.
fn doc_start(lines: &[&str], def_line: usize, style: Style) -> usize {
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
        if is_line_doc(t, style) {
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

fn is_line_doc(t: &str, style: Style) -> bool {
    match style {
        Style::Braces => t.starts_with("//"),
        Style::Indented | Style::Hash => t.starts_with('#') && !t.starts_with("#!"),
        Style::Sql => t.starts_with("--"),
    }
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
fn definition_end(lines: &[&str], def_line: usize, style: Style) -> usize {
    if style == Style::Indented {
        return indented_end(lines, def_line);
    }
    let base = indent(lines[def_line]);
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
                '#' if style == Style::Hash && (k == 0 || chars[k - 1].is_whitespace()) => break,
                '-' if style == Style::Sql && next == Some('-') => break,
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
                    } else if !opened {
                        // Chiude il blocco che contiene la definizione (ultimo campo o variante).
                        return idx.saturating_sub(1).max(def_line);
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
        // Senza `;` (Go, Kotlin, JS, varianti di un enum): l'istruzione è finita se la riga dopo
        // torna al rientro della definizione e non la continua.
        if !opened && parens == 0 && brackets == 0 && !block_comment && quote.is_none() && !continues(lines, idx, base) {
            return idx;
        }
    }
    lines.len() - 1
}

/// La definizione che arriva alla riga `idx` continua in quella dopo.
fn continues(lines: &[&str], idx: usize, base: usize) -> bool {
    let code = lines[idx].split("//").next().unwrap_or_default().trim_end();
    if ["=", "(", "[", ",", "+", "-", "*", "/", "&", "|", "<", ":", "where"].iter().any(|w| code.ends_with(w))
        && !(code.ends_with(',') && indent(lines[idx]) == base)
        && !code.ends_with("*/")
    {
        return true;
    }
    let Some(next) = lines[idx + 1..].iter().find(|l| !l.trim().is_empty()) else { return false };
    let t = next.trim_start();
    indent(next) > base
        || ["{", "where", "(", ".", "|", "&", "+", "=", ":", "->", "?", "throws", "extends", "implements"]
            .iter()
            .any(|w| t.starts_with(w))
}

/// Fine di un corpo a rientro: prima della riga successiva con rientro uguale o minore (dopo che
/// le parentesi della firma si sono chiuse), altrimenti l'ultima riga del file.
fn indented_end(lines: &[&str], def_line: usize) -> usize {
    let base = indent(lines[def_line]);
    let balance = |l: &str| {
        l.split('#').next().unwrap_or_default().chars().fold(0i32, |n, c| match c {
            '(' | '[' | '{' => n + 1,
            ')' | ']' | '}' => n - 1,
            _ => n,
        })
    };
    let mut open = balance(lines[def_line]);
    let mut end = lines.len() - 1;
    for (idx, line) in lines.iter().enumerate().skip(def_line + 1) {
        if open > 0 {
            open += balance(line);
            continue;
        }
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

/// Fine di un letterale fra apici singoli a partire da `k` (indice del primo `'`), se lo è:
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

/// Titolo di un file Markdown con l'intervallo della sua sezione.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Section {
    pub title: String,
    pub anchor: String,
    pub range: LineRange,
}

struct Heading {
    line: usize,
    level: u8,
    text: String,
    anchor: String,
}

/// Intervallo di una sezione Markdown: dal titolo alla riga prima del titolo successivo di
/// livello uguale o superiore (all'ultima riga del file se non ce n'è). `heading` può essere
/// il testo del titolo o la sua ancora (`#come-qui`), senza distinzione di maiuscole.
pub fn markdown_section_range(src: &str, heading: &str) -> Option<LineRange> {
    let want = heading.trim().trim_start_matches('#');
    let want_slug = markdown::slug(want);
    markdown_sections(src)
        .into_iter()
        .find(|s| {
            s.title.eq_ignore_ascii_case(want) || s.anchor == want_slug || s.anchor.eq_ignore_ascii_case(want)
        })
        .map(|s| s.range)
}

/// Tutte le sezioni del file, in ordine di riga.
pub fn markdown_sections(src: &str) -> Vec<Section> {
    let mut headings = Vec::new();
    walk_headings(&markdown::parse(src), &mut headings);
    headings.sort_by_key(|h| h.line);
    let last = src.lines().count().max(1) as u32;
    (0..headings.len())
        .map(|i| {
            let h = &headings[i];
            let start = h.line as u32 + 1;
            let end = headings[i + 1..].iter().find(|n| n.level <= h.level).map_or(last, |n| n.line as u32);
            Section {
                title: h.text.trim().to_string(),
                anchor: h.anchor.clone(),
                range: LineRange { start, end: end.max(start) },
            }
        })
        .collect()
}

/// Parole che introducono (o seguono) il titolo di una sezione.
const SECTION_WORDS: [&str; 4] = ["sezione", "section", "paragrafo", "capitolo"];

/// La menzione ai byte `start..end` può citare una sezione: c'è `#` subito dopo o la riga nomina una
/// sezione. Evita di leggere i file citati per intero.
pub fn may_cite_section(text: &str, start: usize, end: usize) -> bool {
    let line = text[..start].rsplit('\n').next().unwrap_or_default().to_lowercase()
        + &text[start..].split('\n').next().unwrap_or_default().to_lowercase();
    text[end..].starts_with('#') || SECTION_WORDS.iter().any(|w| line.contains(w))
}

/// La sezione citata insieme al file menzionato ai byte `start..end` di `text`: `file.md#ancora`,
/// oppure «la sezione Titolo di file.md» / «the Title section» sulla stessa riga. Con più titoli
/// uguali, o nessuno, `None`: resta il file intero.
pub fn cited_section<'a>(text: &str, start: usize, end: usize, sections: &'a [Section]) -> Option<&'a Section> {
    let only = |mut found: Vec<&'a Section>| if found.len() == 1 { found.pop() } else { None };
    if let Some(rest) = text.get(end..).and_then(|t| t.strip_prefix('#')) {
        let anchor: String = rest.chars().take_while(|c| c.is_alphanumeric() || matches!(c, '-' | '_')).collect();
        let anchor = anchor.to_lowercase();
        return only(sections.iter().filter(|s| s.anchor.to_lowercase() == anchor).collect());
    }
    let from = text.get(..start)?.rfind('\n').map_or(0, |i| i + 1);
    let to = text.get(end..)?.find('\n').map_or(text.len(), |i| end + i);
    let line = text[from..to].to_lowercase();
    // La posizione della menzione nella riga in minuscolo.
    let at = text[from..start].to_lowercase().len();
    let quote = |c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '`' | '*' | ':' | '«' | '»' | '“' | '”');
    let boundary = |c: Option<char>| !c.is_some_and(char::is_alphanumeric);
    // (distanza dalla menzione, lunghezza del titolo): vince la più vicina, poi il titolo più lungo.
    let mut best: Option<(usize, usize)> = None;
    let mut found: Vec<&'a Section> = Vec::new();
    for word in SECTION_WORDS {
        for (i, _) in line.match_indices(word) {
            let after = line[i + word.len()..].trim_start_matches(quote);
            let before = line[..i].trim_end_matches(quote);
            for s in sections {
                let title = s.title.to_lowercase();
                // `## 5. Misure` si cita anche come «Misure».
                let bare = title.trim_start_matches(|c: char| c.is_ascii_digit() || matches!(c, '.' | ')' | ' '));
                let hit = [title.as_str(), bare].into_iter().filter(|t| !t.is_empty()).any(|t| {
                    after.strip_prefix(t).is_some_and(|r| boundary(r.chars().next()))
                        || before.strip_suffix(t).is_some_and(|r| boundary(r.chars().next_back()))
                });
                if !hit {
                    continue;
                }
                let key = (i.abs_diff(at), usize::MAX - title.len());
                if best.is_none_or(|b| key < b) {
                    best = Some(key);
                    found = vec![s];
                } else if best == Some(key) && !found.iter().any(|f| f.range == s.range) {
                    found.push(s);
                }
            }
        }
    }
    only(found)
}

/// Come [`markdown_section_range`], ma già formattato in `path:inizio-fine`.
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
        assert_eq!(symbol_range("a.rs", RUST, def_line), Some(LineRange { start: 3, end: 12 }));
        let r = definition_range("src/entity/sql.rs", RUST, def_line, 7, "split", SymbolKind::Fn).unwrap();
        assert_eq!(pointer("src/entity/sql.rs", r), "src/entity/sql.rs:3-12");
    }

    #[test]
    fn symbol_last_in_file_reaches_last_line() {
        let src = "/// Fine.\npub fn ultima() -> u8 {\n    1\n}\n";
        assert_eq!(symbol_range("a.rs", src, 1), Some(LineRange { start: 1, end: 4 }));
    }

    #[test]
    fn symbol_without_doc_and_one_line_declaration() {
        let src = "pub struct Foo;\n\npub fn dopo() {}\n";
        assert_eq!(symbol_range("a.rs", src, 0), Some(LineRange { start: 1, end: 1 }));
        assert_eq!(symbol_range("a.rs", src, 2), Some(LineRange { start: 3, end: 3 }));
    }

    #[test]
    fn symbol_block_doc_and_attribute() {
        let src = "/** Documentazione\n * su due righe.\n */\n#[inline]\npub fn f() {\n}\n";
        assert_eq!(symbol_range("a.rs", src, 4), Some(LineRange { start: 1, end: 6 }));
    }

    #[test]
    fn symbol_python_indentation_and_last() {
        let src = "# doc\ndef prima(a):\n    if a:\n        return 1\n    return 0\n\ndef seconda():\n    return 2\n";
        assert_eq!(symbol_range("a.py", src, 1), Some(LineRange { start: 1, end: 5 }));
        assert_eq!(symbol_range("a.py", src, 6), Some(LineRange { start: 7, end: 8 }));
    }

    #[test]
    fn symbol_invalid_line() {
        assert_eq!(symbol_range("a.rs", "", 0), None);
        assert_eq!(symbol_range("a.rs", "a\n", 1), None);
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

    fn range(path: &str, src: &str, line: usize) -> (u32, u32) {
        let r = symbol_range(path, src, line).unwrap();
        (r.start, r.end)
    }

    #[test]
    fn definitions_without_semicolon_or_body_stop_in_time() {
        let go = "const X = 5\nconst Y = {\n}\n\nfunc f() {\n}\n";
        assert_eq!(range("a.go", go, 0), (1, 1));
        let rust = "enum E {\n    Uno,\n    Due\n}\n\nfn f() {}\n";
        assert_eq!(range("a.rs", rust, 1), (2, 2));
        assert_eq!(range("a.rs", rust, 2), (3, 3));
        let clause = "pub fn f<T>(x: T) -> T\nwhere\n    T: Copy,\n{\n    x\n}\n";
        assert_eq!(range("a.rs", clause, 0), (1, 6));
        let value = "const A: &[u8] =\n    &[1, 2];\nfn dopo() {}\n";
        assert_eq!(range("a.rs", value, 0), (1, 2));
    }

    #[test]
    fn python_signature_on_more_lines_and_c_preprocessor() {
        let py = "def f(\n    a,\n):\n    d = {}\n    return d\n\nx = 1\n";
        assert_eq!(range("a.py", py, 0), (1, 5));
        let c = "#include <x.h>\nint main(void)\n{\n}\n";
        assert_eq!(range("a.c", c, 1), (2, 4));
    }

    #[test]
    fn changed_file_or_unknown_language_give_no_range() {
        let src = "fn altro() {}\nfn split_all() {}\n";
        for (line, col) in [(0, 3), (1, 3), (7, 0)] {
            assert_eq!(definition_range("a.rs", src, line, col, "split", SymbolKind::Fn), None);
        }
        assert_eq!(definition_range("a.lua", "function f()\nend\n", 0, 9, "f", SymbolKind::Fn), None);
        let sql = "CREATE PROCEDURE p AS\nBEGIN\n  SELECT 1;\nEND\n";
        assert_eq!(definition_range("a.sql", sql, 0, 17, "p", SymbolKind::Sql), None);
        let table = "-- Ordini\nCREATE TABLE ordini (\n  id int\n);\n";
        assert_eq!(
            definition_range("a.sql", table, 1, 13, "ordini", SymbolKind::Sql),
            Some(LineRange { start: 1, end: 4 })
        );
    }

    #[test]
    fn apostrophes_in_hash_and_sql_comments_are_ignored() {
        assert_eq!(range("a.ps1", "function F {\n    # l'uno }\n}\n", 0), (1, 3));
        assert_eq!(range("a.sql", "CREATE TABLE t (\n  a int -- l'uno );\n);\n", 0), (1, 3));
    }

    #[test]
    fn section_cited_next_to_the_file() {
        let src = "# Doc\n\n## Scelte\n\n### Misure\n\nx\n\n## Storico decisioni\n\nfine\n";
        let sections = markdown_sections(src);
        let cited = |text: &str| {
            let start = text.find("ARCHITETTURA.md").unwrap();
            cited_section(text, start, start + "ARCHITETTURA.md".len(), &sections).map(|s| (s.range.start, s.range.end))
        };
        // Caso I-16.2: dal titolo alla riga prima di `## Storico decisioni`.
        assert_eq!(cited("la sezione Misure di ARCHITETTURA.md"), Some((5, 8)));
        assert_eq!(cited("in ARCHITETTURA.md, paragrafo «Storico decisioni»"), Some((9, 11)));
        assert_eq!(cited("the Misure section of ARCHITETTURA.md"), Some((5, 8)));
        assert_eq!(cited("leggi ARCHITETTURA.md#misure"), Some((5, 8)));
        assert_eq!(cited("le Misure di ARCHITETTURA.md"), None);
        assert_eq!(cited("la sezione Misurazioni di ARCHITETTURA.md"), None);
        assert_eq!(cited("la sezione Misure\ndi ARCHITETTURA.md"), None);
        let twice = markdown_sections("## A\n\n## A\n");
        assert_eq!(cited_section("sezione A di x.md", 13, 17, &twice), None);
    }
}
