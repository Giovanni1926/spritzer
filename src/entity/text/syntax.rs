//! Evidenziazione sintattica leggera, scritta a mano, riga per riga.
//!
//! Ogni riga si analizza con lo stato con cui è finita la precedente (commento a blocco,
//! stringa su più righe, tag HTML aperto, blocco di codice Markdown), così l'editor ricalcola
//! solo dalla prima riga modificata. Un unico scanner "a parole chiave" copre i linguaggi tipo
//! C (Rust, JS/TS, C/C++, C#, Go, Java, Python, PowerShell, shell, batch); JSON, TOML/INI,
//! YAML, Markdown, HTML/XML e CSS hanno funzioni dedicate. I colori vengono dalla palette di
//! sintassi del tema dell'editor (`palette_color`); sfondo, testo e resto della UI restano del
//! tema dell'app.

use crate::entity::theme::SyntaxPalette;
use std::path::Path;

/// Categoria di un tratto di testo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tok {
    Text,
    Keyword,
    Type,
    Str,
    Num,
    Comment,
    Func,
    Const,
    /// Attributi, decoratori, variabili `$x`, parametri `-Path`, lifetime.
    Attr,
    Tag,
    /// Chiavi di JSON/TOML/YAML e proprietà CSS.
    Key,
    Heading,
    /// Grassetto Markdown.
    Strong,
    Punct,
}

/// Tratto colorato: byte iniziale, byte finale (escluso), categoria.
pub type Span = (usize, usize, Tok);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lang {
    Plain,
    Rust,
    Toml,
    Json,
    Markdown,
    Python,
    Js,
    C,
    CSharp,
    Go,
    Java,
    PowerShell,
    Yaml,
    Html,
    Css,
    Shell,
    Batch,
    /// Richieste HTTP (`.http`, `.rest`) dell'API explorer.
    Http,
    /// Query SQL (`.sql`): dialetto comune a SQL Server, PostgreSQL, MySQL, Oracle, SQLite.
    Sql,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Delim {
    /// `"""` o `'''` (byte della virgoletta).
    Triple(u8),
    /// Template string JS / stringa grezza Go.
    Backtick,
    /// Stringa `"…"` che continua alla riga dopo (Rust, C#).
    Dq,
    /// Stringa grezza Rust `r#"…"#` (numero di `#`).
    Raw(u8),
    /// Here-string PowerShell `@"…"@` / `@'…'@`.
    Here(u8),
    /// Stringa SQL `'…'` (o identificatore `"…"`) che continua alla riga dopo (byte della
    /// virgoletta; la virgoletta raddoppiata è un carattere della stringa).
    SqlQuote(u8),
    /// Dollar-quoting di PostgreSQL `$tag$…$tag$` (lunghezza del tag, 0 = `$$`).
    Dollar(u8),
}

/// Stato a inizio riga.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum State {
    #[default]
    Normal,
    /// Commento a blocco con la sua profondità (Rust li annida).
    Comment(u8),
    Str(Delim),
    /// Dentro un tag HTML/XML aperto su più righe.
    Tag,
    /// Dentro un blocco di codice recintato Markdown.
    Fence,
    /// File `.http`: 1 = header della richiesta, 2 = corpo (prima della riga della richiesta: `Normal`).
    Http(u8),
}

impl Lang {
    pub fn from_path(path: &Path) -> Lang {
        let name = path.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
        match name.as_str() {
            "cargo.lock" | ".editorconfig" | ".gitconfig" => return Lang::Toml,
            ".bashrc" | ".bash_profile" | ".profile" | ".zshrc" | "dockerfile" | "makefile" | ".env" => return Lang::Shell,
            _ => {}
        }
        let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        Self::from_name(&ext)
    }

    /// Da estensione o nome del linguaggio (anche l'etichetta dei blocchi ``` Markdown).
    pub fn from_name(name: &str) -> Lang {
        match name.trim().to_lowercase().as_str() {
            "rs" | "rust" => Lang::Rust,
            "toml" | "ini" | "cfg" | "conf" | "inf" | "reg" | "properties" | "gitconfig" => Lang::Toml,
            "json" | "jsonc" | "json5" | "jsonl" | "ndjson" | "geojson" | "code-workspace" | "ipynb" => Lang::Json,
            "md" | "markdown" | "mdx" => Lang::Markdown,
            "py" | "pyw" | "pyi" | "python" | "py3" => Lang::Python,
            "js" | "mjs" | "cjs" | "jsx" | "ts" | "mts" | "cts" | "tsx" | "javascript" | "typescript" | "node" => Lang::Js,
            "c" | "h" | "cpp" | "cc" | "cxx" | "hpp" | "hh" | "hxx" | "ino" | "c++" | "cu" | "hlsl" | "glsl" | "rc" => Lang::C,
            "cs" | "csx" | "csharp" | "c#" => Lang::CSharp,
            "go" | "golang" => Lang::Go,
            "java" | "kt" | "kts" | "scala" | "groovy" | "gradle" | "kotlin" => Lang::Java,
            "ps1" | "psm1" | "psd1" | "powershell" | "pwsh" | "ps" => Lang::PowerShell,
            "yaml" | "yml" => Lang::Yaml,
            "html" | "htm" | "xhtml" | "xml" | "svg" | "xaml" | "csproj" | "vcxproj" | "props" | "targets" | "resx"
            | "manifest" | "plist" | "vue" | "svelte" => Lang::Html,
            "css" | "scss" | "less" | "sass" => Lang::Css,
            "sh" | "bash" | "zsh" | "fish" | "shell" | "console" | "dockerfile" | "mk" => Lang::Shell,
            "bat" | "cmd" | "batch" => Lang::Batch,
            "http" | "rest" => Lang::Http,
            "sql" | "ddl" | "dml" | "pgsql" | "plsql" | "tsql" | "mysql" | "sqlite" | "psql" => Lang::Sql,
            _ => Lang::Plain,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Lang::Plain => "Testo",
            Lang::Rust => "Rust",
            Lang::Toml => "TOML",
            Lang::Json => "JSON",
            Lang::Markdown => "Markdown",
            Lang::Python => "Python",
            Lang::Js => "JavaScript/TypeScript",
            Lang::C => "C/C++",
            Lang::CSharp => "C#",
            Lang::Go => "Go",
            Lang::Java => "Java",
            Lang::PowerShell => "PowerShell",
            Lang::Yaml => "YAML",
            Lang::Html => "HTML/XML",
            Lang::Css => "CSS",
            Lang::Shell => "Shell",
            Lang::Batch => "Batch",
            Lang::Http => "HTTP",
            Lang::Sql => "SQL",
        }
    }
}

/// Colore di una categoria nella palette di sintassi del tema dell'editor: `Text` e `Strong`
/// restano il `fg` del tema dell'app (`app_fg`), passato a parte perché lo sfondo e il testo
/// dell'editor seguono il tema dell'app.
pub fn palette_color(p: &SyntaxPalette, app_fg: u32, tok: Tok) -> u32 {
    match tok {
        Tok::Text | Tok::Strong => app_fg,
        Tok::Keyword => p.keyword,
        Tok::Type => p.ty,
        Tok::Str => p.string,
        Tok::Num => p.num,
        Tok::Const => p.constant,
        Tok::Comment => p.comment,
        Tok::Punct => p.punct,
        Tok::Func => p.func,
        Tok::Attr => p.attr,
        Tok::Tag => p.tag,
        Tok::Key => p.key,
        Tok::Heading => p.heading,
    }
}

/// (grassetto, corsivo) di una categoria.
pub fn style(tok: Tok) -> (bool, bool) {
    match tok {
        Tok::Heading | Tok::Strong => (true, false),
        Tok::Comment => (false, true),
        _ => (false, false),
    }
}

/// Tratti colorati di una riga e stato per la riga successiva.
pub fn highlight(lang: Lang, line: &str, st: State) -> (Vec<Span>, State) {
    let mut out = Vec::new();
    let st = match lang {
        Lang::Plain => State::Normal,
        Lang::Json => json(line, st, &mut out),
        Lang::Toml => toml(line, st, &mut out),
        Lang::Yaml => yaml(line, &mut out),
        Lang::Markdown => markdown(line, st, &mut out),
        Lang::Html => html(line, st, &mut out),
        Lang::Css => css(line, st, &mut out),
        Lang::Batch => batch(line, &mut out),
        Lang::Http => http(line, st, &mut out),
        Lang::Sql => sql(line, st, &mut out),
        _ => code(spec(lang), lang, line, 0, st, &mut out),
    };
    (out, st)
}

/// Tratti che coprono tutta la riga (i buchi diventano `Tok::Text`).
pub fn runs(line: &str, spans: &[Span]) -> Vec<Span> {
    let mut out = Vec::with_capacity(spans.len() * 2 + 1);
    let mut pos = 0;
    for &(s, e, t) in spans {
        let (s, e) = (s.max(pos), e.min(line.len()));
        if s >= e {
            continue;
        }
        if s > pos {
            out.push((pos, s, Tok::Text));
        }
        out.push((s, e, t));
        pos = e;
    }
    if pos < line.len() {
        out.push((pos, line.len(), Tok::Text));
    }
    out
}

// ---------- scanner per i linguaggi tipo C ----------

struct Spec {
    line: &'static [&'static str],
    block: Option<(&'static str, &'static str)>,
    nested: bool,
    kw: &'static [&'static str],
    types: &'static [&'static str],
    consts: &'static [&'static str],
    /// Parole chiave senza distinzione maiuscole (liste in minuscolo).
    ci: bool,
    /// Identificatori con iniziale maiuscola = tipi.
    cap_types: bool,
    /// Variabili `$nome`.
    var: bool,
    /// Variabili `%nome%` (batch).
    pct_var: bool,
    /// Decoratori/annotazioni `@nome`.
    at_attr: bool,
    triple: bool,
    backtick: bool,
    /// `'…'` è una stringa (in Rust/C/C#/Java/Go è un carattere o un lifetime).
    sq: bool,
    /// `"…"` può continuare alla riga dopo.
    dq_multi: bool,
    /// Direttive `#include` / `#region` a inizio riga.
    preproc: bool,
    /// `-` dentro gli identificatori (cmdlet `Get-Item`).
    dash_words: bool,
}

const BASE: Spec = Spec {
    line: &[],
    block: None,
    nested: false,
    kw: &[],
    types: &[],
    consts: &[],
    ci: false,
    cap_types: false,
    var: false,
    pct_var: false,
    at_attr: false,
    triple: false,
    backtick: false,
    sq: false,
    dq_multi: false,
    preproc: false,
    dash_words: false,
};

const RUST: Spec = Spec {
    line: &["//"],
    block: Some(("/*", "*/")),
    nested: true,
    kw: &[
        "as", "async", "await", "break", "const", "continue", "crate", "dyn", "else", "enum", "extern", "fn", "for", "if", "impl",
        "in", "let", "loop", "match", "mod", "move", "mut", "pub", "ref", "return", "self", "static", "struct", "super", "trait",
        "type", "unsafe", "use", "where", "while", "yield",
    ],
    types: &[
        "i8", "i16", "i32", "i64", "i128", "isize", "u8", "u16", "u32", "u64", "u128", "usize", "f32", "f64", "bool", "char", "str",
        "Self",
    ],
    consts: &["true", "false", "None", "Some", "Ok", "Err"],
    cap_types: true,
    dq_multi: true,
    ..BASE
};

const PYTHON: Spec = Spec {
    line: &["#"],
    kw: &[
        "and", "as", "assert", "async", "await", "break", "class", "continue", "def", "del", "elif", "else", "except", "finally",
        "for", "from", "global", "if", "import", "in", "is", "lambda", "nonlocal", "not", "or", "pass", "raise", "return", "try",
        "while", "with", "yield", "match", "case",
    ],
    types: &["int", "str", "float", "bool", "list", "dict", "set", "tuple", "bytes", "object", "type"],
    consts: &["True", "False", "None", "self", "cls"],
    cap_types: true,
    at_attr: true,
    triple: true,
    sq: true,
    ..BASE
};

const JS: Spec = Spec {
    line: &["//"],
    block: Some(("/*", "*/")),
    kw: &[
        "break", "case", "catch", "class", "const", "continue", "debugger", "default", "delete", "do", "else", "export", "extends",
        "finally", "for", "function", "if", "import", "in", "instanceof", "let", "new", "of", "return", "super", "switch", "this",
        "throw", "try", "typeof", "var", "void", "while", "with", "yield", "async", "await", "static", "get", "set", "from", "as",
        "type", "interface", "enum", "implements", "private", "public", "protected", "readonly", "declare", "namespace", "keyof",
        "abstract", "satisfies",
    ],
    types: &["string", "number", "boolean", "any", "unknown", "never", "object", "bigint", "symbol"],
    consts: &["true", "false", "null", "undefined", "NaN", "Infinity"],
    cap_types: true,
    at_attr: true,
    backtick: true,
    sq: true,
    ..BASE
};

const C: Spec = Spec {
    line: &["//"],
    block: Some(("/*", "*/")),
    kw: &[
        "break", "case", "const", "continue", "default", "do", "else", "enum", "extern", "for", "goto", "if", "inline", "register",
        "restrict", "return", "sizeof", "static", "struct", "switch", "typedef", "union", "volatile", "while", "class", "namespace",
        "template", "typename", "public", "private", "protected", "virtual", "override", "new", "delete", "this", "using", "try",
        "catch", "throw", "operator", "friend", "constexpr", "noexcept", "static_cast", "dynamic_cast", "reinterpret_cast",
        "const_cast", "explicit", "mutable", "final", "co_await", "co_return", "decltype",
    ],
    types: &[
        "void", "char", "short", "int", "long", "float", "double", "bool", "unsigned", "signed", "auto", "size_t", "int8_t",
        "int16_t", "int32_t", "int64_t", "uint8_t", "uint16_t", "uint32_t", "uint64_t", "wchar_t", "std",
    ],
    consts: &["true", "false", "NULL", "nullptr"],
    preproc: true,
    ..BASE
};

const CSHARP: Spec = Spec {
    line: &["//"],
    block: Some(("/*", "*/")),
    kw: &[
        "abstract", "as", "base", "break", "case", "catch", "checked", "class", "const", "continue", "default", "delegate", "do",
        "else", "enum", "event", "explicit", "extern", "finally", "fixed", "for", "foreach", "goto", "if", "implicit", "in",
        "interface", "internal", "is", "lock", "namespace", "new", "operator", "out", "override", "params", "private", "protected",
        "public", "readonly", "ref", "return", "sealed", "sizeof", "stackalloc", "static", "struct", "switch", "this", "throw",
        "try", "typeof", "unchecked", "unsafe", "using", "virtual", "volatile", "while", "var", "async", "await", "get", "set",
        "init", "record", "yield", "when", "where", "nameof", "partial", "required",
    ],
    types: &[
        "bool", "byte", "char", "decimal", "double", "float", "int", "long", "object", "sbyte", "short", "string", "uint", "ulong",
        "ushort", "void", "dynamic", "nint", "nuint",
    ],
    consts: &["true", "false", "null"],
    cap_types: true,
    dq_multi: true,
    preproc: true,
    ..BASE
};

const GO: Spec = Spec {
    line: &["//"],
    block: Some(("/*", "*/")),
    kw: &[
        "break", "case", "chan", "const", "continue", "default", "defer", "else", "fallthrough", "for", "func", "go", "goto", "if",
        "import", "interface", "map", "package", "range", "return", "select", "struct", "switch", "type", "var",
    ],
    types: &[
        "bool", "byte", "complex64", "complex128", "error", "float32", "float64", "int", "int8", "int16", "int32", "int64", "rune",
        "string", "uint", "uint8", "uint16", "uint32", "uint64", "uintptr", "any",
    ],
    consts: &["true", "false", "nil", "iota"],
    backtick: true,
    ..BASE
};

const JAVA: Spec = Spec {
    line: &["//"],
    block: Some(("/*", "*/")),
    kw: &[
        "abstract", "assert", "break", "case", "catch", "class", "const", "continue", "default", "do", "else", "enum", "extends",
        "final", "finally", "for", "goto", "if", "implements", "import", "instanceof", "interface", "native", "new", "package",
        "private", "protected", "public", "return", "static", "strictfp", "super", "switch", "synchronized", "this", "throw",
        "throws", "transient", "try", "volatile", "while", "var", "record", "yield", "sealed", "permits", "fun", "val", "object",
        "when", "is", "in", "override", "data", "companion", "lateinit", "def",
    ],
    types: &["boolean", "byte", "char", "double", "float", "int", "long", "short", "void"],
    consts: &["true", "false", "null"],
    cap_types: true,
    at_attr: true,
    ..BASE
};

const POWERSHELL: Spec = Spec {
    line: &["#"],
    block: Some(("<#", "#>")),
    kw: &[
        "begin", "break", "catch", "class", "continue", "data", "do", "dynamicparam", "else", "elseif", "end", "enum", "exit",
        "filter", "finally", "for", "foreach", "function", "if", "in", "param", "process", "return", "switch", "throw", "trap",
        "try", "until", "using", "while", "hidden", "static",
    ],
    consts: &["true", "false", "null"],
    ci: true,
    var: true,
    sq: true,
    dash_words: true,
    ..BASE
};

const PS_OPS: &[&str] = &[
    "-eq", "-ne", "-gt", "-ge", "-lt", "-le", "-like", "-notlike", "-match", "-notmatch", "-contains", "-notcontains", "-in",
    "-notin", "-replace", "-and", "-or", "-not", "-xor", "-is", "-isnot", "-as", "-f", "-split", "-join", "-band", "-bor",
    "-ceq", "-cne", "-ilike", "-imatch", "-creplace",
];

const SHELL: Spec = Spec {
    line: &["#"],
    kw: &[
        "if", "then", "else", "elif", "fi", "case", "esac", "for", "select", "while", "until", "do", "done", "in", "function",
        "time", "return", "exit", "export", "local", "readonly", "declare", "unset", "source", "alias", "from", "run", "copy",
        "workdir", "env", "arg", "entrypoint", "cmd", "expose", "label", "volume", "user", "shell",
    ],
    consts: &["true", "false"],
    ci: false,
    var: true,
    sq: true,
    ..BASE
};

const BATCH: Spec = Spec {
    kw: &[
        "echo", "set", "if", "else", "goto", "call", "exit", "for", "in", "do", "not", "exist", "defined", "errorlevel", "setlocal",
        "endlocal", "shift", "pause", "cd", "pushd", "popd", "start", "equ", "neq", "lss", "leq", "gtr", "geq", "off", "on",
    ],
    ci: true,
    pct_var: true,
    ..BASE
};

const TOML: Spec = Spec { line: &["#", ";"], consts: &["true", "false"], triple: true, sq: true, ..BASE };

const YAML: Spec = Spec {
    line: &["#"],
    consts: &["true", "false", "null", "yes", "no", "on", "off", "True", "False", "Null", "~"],
    sq: true,
    ..BASE
};

fn spec(lang: Lang) -> &'static Spec {
    match lang {
        Lang::Rust => &RUST,
        Lang::Python => &PYTHON,
        Lang::Js => &JS,
        Lang::C => &C,
        Lang::CSharp => &CSHARP,
        Lang::Go => &GO,
        Lang::Java => &JAVA,
        Lang::PowerShell => &POWERSHELL,
        Lang::Shell => &SHELL,
        Lang::Batch => &BATCH,
        Lang::Toml => &TOML,
        Lang::Yaml => &YAML,
        _ => &BASE,
    }
}

fn is_ident(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_' || c >= 0x80
}

/// Fine di un identificatore che parte da `i`.
fn ident_end(b: &[u8], mut i: usize, dash: bool) -> usize {
    while i < b.len() && (is_ident(b[i]) || (dash && b[i] == b'-' && b.get(i + 1).is_some_and(|c| c.is_ascii_alphabetic()))) {
        i += 1;
    }
    i
}

/// Fine (esclusa) di una stringa chiusa da `q` a partire da `i`; None se non si chiude.
fn quote_end(b: &[u8], mut i: usize, q: u8, escapes: bool) -> Option<usize> {
    while i < b.len() {
        if escapes && b[i] == b'\\' {
            i += 2;
            continue;
        }
        if b[i] == q {
            return Some(i + 1);
        }
        i += 1;
    }
    None
}

/// Fine di un commento a blocco aperto (profondità `depth`): (posizione, profondità rimasta).
fn block_end(b: &[u8], mut i: usize, open: &str, close: &str, nested: bool, mut depth: u8) -> (usize, u8) {
    while i < b.len() {
        if nested && b[i..].starts_with(open.as_bytes()) {
            depth = depth.saturating_add(1);
            i += open.len();
        } else if b[i..].starts_with(close.as_bytes()) {
            depth -= 1;
            i += close.len();
            if depth == 0 {
                return (i, 0);
            }
        } else {
            i += 1;
        }
    }
    (b.len(), depth)
}

/// Fine di una stringa su più righe ancora aperta.
fn delim_end(b: &[u8], i: usize, d: Delim) -> Option<usize> {
    match d {
        Delim::Triple(q) => {
            let mut j = i;
            while j < b.len() {
                if b[j] == b'\\' {
                    j += 2;
                    continue;
                }
                if b[j..].starts_with(&[q, q, q]) {
                    return Some(j + 3);
                }
                j += 1;
            }
            None
        }
        Delim::Backtick => quote_end(b, i, b'`', true),
        Delim::Dq => quote_end(b, i, b'"', true),
        Delim::Raw(h) => {
            let mut j = i;
            while j < b.len() {
                if b[j] == b'"' && b[j + 1..].iter().take(h as usize).filter(|&&c| c == b'#').count() == h as usize {
                    return Some(j + 1 + h as usize);
                }
                j += 1;
            }
            None
        }
        Delim::Here(q) => (i == 0 && b.starts_with(&[q, b'@'])).then_some(2),
        Delim::SqlQuote(q) => sql_quote_end(b, i, q),
        Delim::Dollar(len) => dollar_end(b, i, len as usize),
    }
}

fn kw_match(list: &[&str], word: &str, ci: bool) -> bool {
    if ci { list.iter().any(|k| k.eq_ignore_ascii_case(word)) } else { list.contains(&word) }
}

fn code(s: &Spec, lang: Lang, line: &str, from: usize, st: State, out: &mut Vec<Span>) -> State {
    let b = line.as_bytes();
    let n = b.len();
    let mut i = from;
    match st {
        State::Comment(depth) => {
            let (open, close) = s.block.unwrap_or(("/*", "*/"));
            let (end, d) = block_end(b, i, open, close, s.nested, depth.max(1));
            out.push((i, end, Tok::Comment));
            if d > 0 {
                return State::Comment(d);
            }
            i = end;
        }
        State::Str(d) => match delim_end(b, i, d) {
            Some(end) => {
                out.push((i, end, Tok::Str));
                i = end;
            }
            None => {
                out.push((i, n, Tok::Str));
                return st;
            }
        },
        _ => {}
    }
    while i < n {
        let c = b[i];
        if c == b' ' || c == b'\t' {
            i += 1;
            continue;
        }
        let rest = &b[i..];
        let prev = if i > 0 { b[i - 1] } else { b' ' };
        if let Some((open, close)) = s.block && rest.starts_with(open.as_bytes()) {
            let (end, d) = block_end(b, i + open.len(), open, close, s.nested, 1);
            out.push((i, end, Tok::Comment));
            if d > 0 {
                return State::Comment(d);
            }
            i = end;
            continue;
        }
        if s.line.iter().any(|p| rest.starts_with(p.as_bytes())) && (c != b'#' || matches!(prev, b' ' | b'\t' | b'(' | b';')) {
            out.push((i, n, Tok::Comment));
            return State::Normal;
        }
        // Attributi Rust `#[…]` / `#![…]`.
        if lang == Lang::Rust && c == b'#' && (rest.starts_with(b"#[") || rest.starts_with(b"#![")) {
            let mut depth = 0;
            let mut j = i;
            while j < n {
                match b[j] {
                    b'[' => depth += 1,
                    b']' => {
                        depth -= 1;
                        if depth == 0 {
                            j += 1;
                            break;
                        }
                    }
                    _ => {}
                }
                j += 1;
            }
            out.push((i, j, Tok::Attr));
            i = j;
            continue;
        }
        if s.preproc && c == b'#' && line[..i].trim().is_empty() {
            let mut j = i + 1;
            while j < n && b[j] == b' ' {
                j += 1;
            }
            let end = ident_end(b, j, false);
            out.push((i, end, Tok::Attr));
            // `#include <x>`: il percorso come stringa.
            if let Some(lt) = line[end..].find('<') && let Some(gt) = line[end + lt..].find('>') {
                out.push((end + lt, end + lt + gt + 1, Tok::Str));
                i = end + lt + gt + 1;
                continue;
            }
            i = end;
            continue;
        }
        // Stringhe triple (Python, TOML).
        if s.triple && (rest.starts_with(b"\"\"\"") || rest.starts_with(b"'''")) {
            let d = Delim::Triple(c);
            match delim_end(b, i + 3, d) {
                Some(end) => {
                    out.push((i, end, Tok::Str));
                    i = end;
                    continue;
                }
                None => {
                    out.push((i, n, Tok::Str));
                    return State::Str(d);
                }
            }
        }
        // Stringhe grezze Rust r"…", r#"…"#, br"…".
        if lang == Lang::Rust && (c == b'r' || (c == b'b' && b.get(i + 1) == Some(&b'r'))) && !is_ident(prev) {
            let start = if c == b'b' { i + 2 } else { i + 1 };
            let hashes = b[start.min(n)..].iter().take_while(|&&x| x == b'#').count();
            if b.get(start + hashes) == Some(&b'"') {
                let d = Delim::Raw(hashes as u8);
                match delim_end(b, start + hashes + 1, d) {
                    Some(end) => {
                        out.push((i, end, Tok::Str));
                        i = end;
                        continue;
                    }
                    None => {
                        out.push((i, n, Tok::Str));
                        return State::Str(d);
                    }
                }
            }
        }
        // Prefissi di stringa: b"…" (Rust), @"…" / $"…" (C#).
        if (lang == Lang::Rust && c == b'b' && !is_ident(prev) && b.get(i + 1) == Some(&b'"'))
            || (lang == Lang::CSharp && (c == b'@' || c == b'$') && b.get(i + 1) == Some(&b'"'))
        {
            out.push((i, i + 1, Tok::Str));
            i += 1;
            continue;
        }
        // Here-string PowerShell.
        if lang == Lang::PowerShell && (rest.starts_with(b"@\"") || rest.starts_with(b"@'")) && line[i + 2..].trim().is_empty() {
            out.push((i, n, Tok::Str));
            return State::Str(Delim::Here(b[i + 1]));
        }
        if c == b'"' {
            match quote_end(b, i + 1, b'"', true) {
                Some(end) => {
                    out.push((i, end, Tok::Str));
                    i = end;
                }
                None => {
                    out.push((i, n, Tok::Str));
                    if s.dq_multi {
                        return State::Str(Delim::Dq);
                    }
                    i = n;
                }
            }
            continue;
        }
        if c == b'\'' {
            if s.sq {
                let end = quote_end(b, i + 1, b'\'', !matches!(lang, Lang::PowerShell | Lang::Shell)).unwrap_or(n);
                out.push((i, end, Tok::Str));
                i = end;
                continue;
            }
            // Carattere 'x' / '\n' oppure lifetime 'a.
            let ch_len = line[i + 1..].chars().next().map_or(0, char::len_utf8);
            if b.get(i + 1) == Some(&b'\\') {
                let end = quote_end(b, i + 1, b'\'', true).unwrap_or(n);
                out.push((i, end, Tok::Str));
                i = end;
            } else if ch_len > 0 && b.get(i + 1 + ch_len) == Some(&b'\'') {
                out.push((i, i + 2 + ch_len, Tok::Str));
                i += 2 + ch_len;
            } else if lang == Lang::Rust && b.get(i + 1).is_some_and(|&x| is_ident(x)) {
                let end = ident_end(b, i + 1, false);
                out.push((i, end, Tok::Attr));
                i = end;
            } else {
                i += 1;
            }
            continue;
        }
        if s.backtick && c == b'`' {
            match quote_end(b, i + 1, b'`', true) {
                Some(end) => {
                    out.push((i, end, Tok::Str));
                    i = end;
                }
                None => {
                    out.push((i, n, Tok::Str));
                    return State::Str(Delim::Backtick);
                }
            }
            continue;
        }
        if s.var && c == b'$' {
            let end = if b.get(i + 1) == Some(&b'{') {
                line[i..].find('}').map_or(n, |p| i + p + 1)
            } else {
                let mut e = ident_end(b, i + 1, false);
                // $env:PATH, $script:x
                if lang == Lang::PowerShell && b.get(e) == Some(&b':') && b.get(e + 1).is_some_and(|&x| is_ident(x)) {
                    e = ident_end(b, e + 1, false);
                }
                if e == i + 1 && b.get(e).is_some_and(|x| b"?#@*0123456789_!$".contains(x)) {
                    e += 1;
                }
                e
            };
            let name = &line[i + 1..end];
            let tok = if kw_match(s.consts, name, true) { Tok::Const } else { Tok::Attr };
            out.push((i, end, tok));
            i = end.max(i + 1);
            continue;
        }
        if s.pct_var && c == b'%' {
            let end = match b.get(i + 1) {
                Some(d) if d.is_ascii_digit() || *d == b'~' || *d == b'*' => ident_end(b, i + 2, false),
                Some(b'%') => ident_end(b, i + 2, false),
                _ => line[i + 1..].find('%').map_or(i + 1, |p| i + p + 2),
            };
            out.push((i, end, Tok::Attr));
            i = end;
            continue;
        }
        if s.at_attr && c == b'@' && b.get(i + 1).is_some_and(|x| x.is_ascii_alphabetic()) {
            let mut end = ident_end(b, i + 1, false);
            while b.get(end) == Some(&b'.') && b.get(end + 1).is_some_and(|&x| is_ident(x)) {
                end = ident_end(b, end + 1, false);
            }
            out.push((i, end, Tok::Attr));
            i = end;
            continue;
        }
        if c.is_ascii_digit() && !is_ident(prev) {
            let mut j = i;
            while j < n && (is_ident(b[j]) || (b[j] == b'.' && b.get(j + 1).is_some_and(u8::is_ascii_digit))) {
                j += 1;
            }
            out.push((i, j, Tok::Num));
            i = j;
            continue;
        }
        if lang == Lang::PowerShell && c == b'-' && b.get(i + 1).is_some_and(u8::is_ascii_alphabetic) && !is_ident(prev) {
            let end = ident_end(b, i + 1, false);
            let tok = if kw_match(PS_OPS, &line[i..end], true) { Tok::Keyword } else { Tok::Attr };
            out.push((i, end, tok));
            i = end;
            continue;
        }
        if is_ident(c) && !c.is_ascii_digit() {
            let end = ident_end(b, i, s.dash_words);
            let w = &line[i..end];
            let next = line[end..].trim_start().as_bytes().first().copied();
            let tok = if kw_match(s.kw, w, s.ci) {
                Tok::Keyword
            } else if kw_match(s.consts, w, s.ci) {
                Tok::Const
            } else if kw_match(s.types, w, s.ci) {
                Tok::Type
            } else if lang == Lang::Rust && b.get(end) == Some(&b'!') && b.get(end + 1) != Some(&b'=') {
                out.push((i, end + 1, Tok::Func));
                i = end + 1;
                continue;
            } else if next == Some(b'(') {
                Tok::Func
            } else if s.cap_types && w.as_bytes()[0].is_ascii_uppercase() {
                Tok::Type
            } else if lang == Lang::PowerShell && w.contains('-') {
                Tok::Func
            } else {
                Tok::Text
            };
            if tok != Tok::Text {
                out.push((i, end, tok));
            }
            i = end;
            continue;
        }
        i += 1;
    }
    State::Normal
}

// ---------- SQL ----------

/// Parole chiave SQL (minuscole; il confronto non distingue maiuscole): standard più le più
/// comuni di T-SQL, PL/pgSQL, MySQL e Oracle.
const SQL_KW: &[&str] = &[
    "add", "all", "alter", "and", "any", "as", "asc", "begin", "between", "by", "cascade", "case", "check", "column",
    "commit", "constraint", "create", "cross", "database", "declare", "default", "delete", "desc", "distinct", "drop", "else",
    "end", "except", "exec", "execute", "exists", "fetch", "first", "for", "foreign", "from", "full", "function", "go", "grant",
    "group", "having", "if", "ilike", "in", "index", "inner", "insert", "intersect", "into", "is", "join", "key", "language",
    "lateral", "left", "like", "limit", "merge", "natural", "next", "not", "nulls", "of", "offset", "on", "only", "or",
    "order", "outer", "over", "partition", "primary", "procedure", "references", "replace", "returning", "returns", "revoke",
    "right", "rollback", "row", "rows", "schema", "select", "set", "table", "then", "to", "top", "transaction", "trigger",
    "truncate", "union", "unique", "update", "use", "using", "values", "view", "when", "where", "while", "window", "with",
    "return", "print", "raise", "loop", "elsif", "elseif", "do", "temporary", "temp", "identity", "auto_increment",
    "autoincrement", "pragma", "explain", "analyze", "vacuum", "show", "describe", "nocount", "output", "inserted", "deleted",
    "matched", "recursive", "materialized", "sequence", "comment", "conflict", "nothing", "collate", "escape",
];

const SQL_TYPES: &[&str] = &[
    "bigint", "binary", "bit", "blob", "bool", "boolean", "char", "character", "clob", "date", "datetime", "datetime2",
    "datetimeoffset", "dec", "decimal", "double", "float", "image", "int", "integer", "interval", "json", "jsonb", "money",
    "nchar", "ntext", "number", "numeric", "nvarchar", "nvarchar2", "precision", "real", "serial", "bigserial", "smallint",
    "smalldatetime", "text", "time", "timestamp", "timestamptz", "tinyint", "uniqueidentifier", "uuid", "varbinary", "varchar",
    "varchar2", "xml", "bytea", "mediumint", "longtext", "mediumtext", "tinytext", "enum", "rowid", "zone", "varying",
];

const SQL_CONSTS: &[&str] = &["null", "true", "false", "unknown", "current_date", "current_time", "current_timestamp", "current_user"];

/// Fine (esclusa) di una stringa SQL chiusa da `q` a partire da `i`: la virgoletta raddoppiata
/// (`''`, `""`) è un carattere; nessun escape con `\`. None se non si chiude sulla riga.
fn sql_quote_end(b: &[u8], mut i: usize, q: u8) -> Option<usize> {
    while i < b.len() {
        if b[i] == q {
            if b.get(i + 1) == Some(&q) {
                i += 2;
                continue;
            }
            return Some(i + 1);
        }
        i += 1;
    }
    None
}

/// Tag di dollar-quoting che inizia in `i` (`$$` o `$nome$`): lunghezza del nome.
fn dollar_tag(b: &[u8], i: usize) -> Option<usize> {
    if b.get(i) != Some(&b'$') {
        return None;
    }
    let mut j = i + 1;
    while j < b.len() && (b[j].is_ascii_alphabetic() || b[j] == b'_' || (j > i + 1 && b[j].is_ascii_digit())) {
        j += 1;
    }
    (b.get(j) == Some(&b'$')).then_some(j - i - 1)
}

/// Fine (esclusa) di un blocco dollar-quoted con tag lungo `len`, cercata da `i`.
fn dollar_end(b: &[u8], mut i: usize, len: usize) -> Option<usize> {
    while i < b.len() {
        if b[i] == b'$' && dollar_tag(b, i) == Some(len) {
            return Some(i + len + 2);
        }
        i += 1;
    }
    None
}

/// SQL: commenti `--` e `/* */`, stringhe `'…'` (anche `N'…'`, `E'…'`), identificatori quotati
/// `"…"`, `[…]`, `` `…` ``, dollar-quoting, variabili `@x`/`:x`/`$1`, numeri, parole chiave,
/// tipi e costanti senza distinzione di maiuscole, funzioni (nome seguito da `(`).
fn sql(line: &str, st: State, out: &mut Vec<Span>) -> State {
    let b = line.as_bytes();
    let n = b.len();
    let mut i = 0;
    match st {
        State::Comment(_) => {
            let (end, d) = block_end(b, 0, "/*", "*/", false, 1);
            out.push((0, end, Tok::Comment));
            if d > 0 {
                return st;
            }
            i = end;
        }
        State::Str(d) => match delim_end(b, 0, d) {
            Some(end) => {
                let tok = if d == Delim::SqlQuote(b'"') { Tok::Key } else { Tok::Str };
                out.push((0, end, tok));
                i = end;
            }
            None => {
                let tok = if d == Delim::SqlQuote(b'"') { Tok::Key } else { Tok::Str };
                out.push((0, n, tok));
                return st;
            }
        },
        _ => {}
    }
    while i < n {
        let c = b[i];
        let rest = &b[i..];
        let prev = if i > 0 { b[i - 1] } else { b' ' };
        if rest.starts_with(b"--") {
            out.push((i, n, Tok::Comment));
            return State::Normal;
        }
        if rest.starts_with(b"/*") {
            let (end, d) = block_end(b, i + 2, "/*", "*/", false, 1);
            out.push((i, end, Tok::Comment));
            if d > 0 {
                return State::Comment(1);
            }
            i = end;
            continue;
        }
        // Prefissi di stringa: N'…' (Unicode T-SQL), E'…' (escape PostgreSQL), X'…'/B'…'.
        if matches!(c.to_ascii_uppercase(), b'N' | b'E' | b'X' | b'B') && b.get(i + 1) == Some(&b'\'') && !is_ident(prev) {
            out.push((i, i + 1, Tok::Str));
            i += 1;
            continue;
        }
        if c == b'\'' || c == b'"' {
            let tok = if c == b'"' { Tok::Key } else { Tok::Str };
            match sql_quote_end(b, i + 1, c) {
                Some(end) => {
                    out.push((i, end, tok));
                    i = end;
                }
                None => {
                    out.push((i, n, tok));
                    return State::Str(Delim::SqlQuote(c));
                }
            }
            continue;
        }
        if c == b'[' || c == b'`' {
            let close = if c == b'[' { b']' } else { b'`' };
            let end = b[i + 1..].iter().position(|&x| x == close).map_or(n, |p| i + p + 2);
            out.push((i, end, Tok::Key));
            i = end;
            continue;
        }
        if c == b'$' {
            if let Some(len) = dollar_tag(b, i) {
                let body = i + len + 2;
                match dollar_end(b, body, len) {
                    Some(end) => {
                        out.push((i, end, Tok::Str));
                        i = end;
                    }
                    None => {
                        out.push((i, n, Tok::Str));
                        return State::Str(Delim::Dollar(len.min(255) as u8));
                    }
                }
                continue;
            }
            // Parametri posizionali `$1`.
            if b.get(i + 1).is_some_and(u8::is_ascii_digit) {
                let end = ident_end(b, i + 1, false);
                out.push((i, end, Tok::Attr));
                i = end;
                continue;
            }
        }
        // Variabili `@x`, `@@ROWCOUNT` (T-SQL, MySQL) e parametri `:nome` (non `::tipo`).
        if (c == b'@' && b.get(i + 1).is_some_and(|&x| is_ident(x) || x == b'@'))
            || (c == b':' && prev != b':' && b.get(i + 1).is_some_and(|&x| x.is_ascii_alphabetic() || x == b'_'))
        {
            let start = if b.get(i + 1) == Some(&b'@') { i + 2 } else { i + 1 };
            let end = ident_end(b, start, false);
            out.push((i, end, Tok::Attr));
            i = end;
            continue;
        }
        if c.is_ascii_digit() && !is_ident(prev) {
            let mut j = i;
            while j < n && (is_ident(b[j]) || (b[j] == b'.' && b.get(j + 1).is_some_and(u8::is_ascii_digit))) {
                j += 1;
            }
            out.push((i, j, Tok::Num));
            i = j;
            continue;
        }
        if is_ident(c) {
            let end = ident_end(b, i, false);
            let w = &line[i..end];
            let next = line[end..].trim_start().as_bytes().first().copied();
            // Un nome dopo `.` è una colonna o una tabella, mai una parola chiave.
            let tok = if prev == b'.' {
                Tok::Text
            } else if kw_match(SQL_KW, w, true) {
                Tok::Keyword
            } else if kw_match(SQL_CONSTS, w, true) {
                Tok::Const
            } else if kw_match(SQL_TYPES, w, true) {
                Tok::Type
            } else if next == Some(b'(') {
                Tok::Func
            } else {
                Tok::Text
            };
            if tok != Tok::Text {
                out.push((i, end, tok));
            }
            i = end;
            continue;
        }
        i += 1;
    }
    State::Normal
}

// ---------- formati di dati ----------

fn json(line: &str, st: State, out: &mut Vec<Span>) -> State {
    let b = line.as_bytes();
    let n = b.len();
    let mut i = 0;
    if let State::Comment(_) = st {
        let (end, d) = block_end(b, 0, "/*", "*/", false, 1);
        out.push((0, end, Tok::Comment));
        if d > 0 {
            return st;
        }
        i = end;
    }
    while i < n {
        let c = b[i];
        if b[i..].starts_with(b"//") {
            out.push((i, n, Tok::Comment));
            break;
        }
        if b[i..].starts_with(b"/*") {
            let (end, d) = block_end(b, i + 2, "/*", "*/", false, 1);
            out.push((i, end, Tok::Comment));
            if d > 0 {
                return State::Comment(1);
            }
            i = end;
            continue;
        }
        if c == b'"' {
            let end = quote_end(b, i + 1, b'"', true).unwrap_or(n);
            let key = line[end..].trim_start().starts_with(':');
            out.push((i, end, if key { Tok::Key } else { Tok::Str }));
            i = end;
        } else if c.is_ascii_digit() || (c == b'-' && b.get(i + 1).is_some_and(u8::is_ascii_digit)) {
            let mut j = i + 1;
            while j < n && (b[j].is_ascii_alphanumeric() || matches!(b[j], b'.' | b'+' | b'-')) {
                j += 1;
            }
            out.push((i, j, Tok::Num));
            i = j;
        } else if c.is_ascii_alphabetic() {
            let end = ident_end(b, i, false);
            if matches!(&line[i..end], "true" | "false" | "null") {
                out.push((i, end, Tok::Const));
            }
            i = end;
        } else if matches!(c, b'{' | b'}' | b'[' | b']' | b':' | b',') {
            out.push((i, i + 1, Tok::Punct));
            i += 1;
        } else {
            i += 1;
        }
    }
    State::Normal
}

/// Fine della chiave `chiave =` / `chiave:` (byte del separatore), ignorando le virgolette.
fn key_end(line: &str, from: usize, sep: u8) -> Option<usize> {
    let b = line.as_bytes();
    let mut i = from;
    while i < b.len() {
        match b[i] {
            b'"' | b'\'' => i = quote_end(b, i + 1, b[i], true)?,
            b'#' if sep == b':' && i > from && b[i - 1] == b' ' => return None,
            c if c == sep => {
                if sep == b':' && !matches!(b.get(i + 1), None | Some(b' ') | Some(b'\t')) {
                    i += 1;
                    continue;
                }
                return Some(i);
            }
            _ => i += 1,
        }
    }
    None
}

fn toml(line: &str, st: State, out: &mut Vec<Span>) -> State {
    if st != State::Normal {
        return code(&TOML, Lang::Toml, line, 0, st, out);
    }
    let t = line.trim_start();
    let ind = line.len() - t.len();
    if t.starts_with('[') {
        let end = t.rfind(']').map_or(line.len(), |p| ind + p + 1);
        out.push((ind, end, Tok::Type));
        return code(&TOML, Lang::Toml, line, end, State::Normal, out);
    }
    if !t.starts_with('#') && !t.starts_with(';') && let Some(eq) = key_end(line, ind, b'=') {
        let kend = ind + line[ind..eq].trim_end().len();
        if kend > ind {
            out.push((ind, kend, Tok::Key));
        }
        return code(&TOML, Lang::Toml, line, eq + 1, State::Normal, out);
    }
    code(&TOML, Lang::Toml, line, 0, State::Normal, out)
}

fn yaml(line: &str, out: &mut Vec<Span>) -> State {
    let t = line.trim_start();
    let ind = line.len() - t.len();
    if t.starts_with('#') {
        out.push((ind, line.len(), Tok::Comment));
        return State::Normal;
    }
    if t == "---" || t == "..." {
        out.push((ind, line.len(), Tok::Punct));
        return State::Normal;
    }
    let mut p = ind;
    while line[p..].starts_with("- ") || line[p..] == *"-" {
        out.push((p, p + 1, Tok::Punct));
        p += 1;
        p += line[p..].len() - line[p..].trim_start().len();
    }
    if let Some(colon) = key_end(line, p, b':') {
        if colon > p {
            out.push((p, colon, Tok::Key));
        }
        p = colon + 1;
    }
    // Ancore e alias.
    let rest = line[p..].trim_start();
    let q = line.len() - rest.len();
    if rest.starts_with('&') || rest.starts_with('*') {
        let end = q + rest.find(' ').unwrap_or(rest.len());
        out.push((q, end, Tok::Attr));
        p = end;
    }
    code(&YAML, Lang::Yaml, line, p, State::Normal, out);
    State::Normal
}

/// `line[from..to]` come `tok`, con le `{{variabili}}` come attributi (tratti ordinati).
fn with_vars(line: &str, from: usize, to: usize, tok: Tok, out: &mut Vec<Span>) {
    let mut p = from;
    while let Some(s) = line[p..to].find("{{").map(|i| p + i) {
        let Some(e) = line[s + 2..to].find("}}").map(|i| s + 4 + i) else { break };
        if s > p {
            out.push((p, s, tok));
        }
        out.push((s, e, Tok::Attr));
        p = e;
    }
    if p < to {
        out.push((p, to, tok));
    }
}

/// File `.http`: `###`, commenti, variabili, riga della richiesta, header e corpo.
fn http(line: &str, st: State, out: &mut Vec<Span>) -> State {
    let t = line.trim_start();
    let ind = line.len() - t.len();
    if t.starts_with("###") {
        out.push((ind, line.len(), Tok::Heading));
        return State::Normal;
    }
    let comment = t.starts_with('#') || t.starts_with("//");
    match st {
        State::Http(1) => {
            if t.is_empty() {
                return State::Http(2);
            }
            if comment {
                out.push((ind, line.len(), Tok::Comment));
            } else if t.starts_with('?') || t.starts_with('&') {
                with_vars(line, ind, line.len(), Tok::Str, out);
            } else if let Some(c) = line.find(':') {
                out.push((ind, c, Tok::Key));
                out.push((c, c + 1, Tok::Punct));
                with_vars(line, c + 1, line.len(), Tok::Text, out);
            }
            State::Http(1)
        }
        State::Http(_) => {
            if t.starts_with('>') {
                out.push((ind, line.len(), Tok::Func));
                return State::Http(2);
            }
            let mut spans = Vec::new();
            if t.starts_with('<') {
                html(line, State::Normal, &mut spans);
            } else {
                json(line, State::Normal, &mut spans);
            }
            let mut vars = Vec::new();
            with_vars(line, 0, line.len(), Tok::Text, &mut vars);
            vars.retain(|v| v.2 == Tok::Attr);
            spans.retain(|s| !vars.iter().any(|v| s.0 < v.1 && v.0 < s.1));
            spans.extend(vars);
            spans.sort_by_key(|s| s.0);
            out.extend(spans);
            State::Http(2)
        }
        _ => {
            if t.is_empty() {
                return State::Normal;
            }
            if comment {
                match line.find("@name") {
                    Some(i) => {
                        out.push((ind, i, Tok::Comment));
                        out.push((i, i + 5, Tok::Attr));
                        out.push((i + 5, line.len(), Tok::Comment));
                    }
                    None => out.push((ind, line.len(), Tok::Comment)),
                }
                return State::Normal;
            }
            if t.starts_with('@') {
                let end = line.find('=').unwrap_or(line.len());
                out.push((ind, end, Tok::Key));
                with_vars(line, end, line.len(), Tok::Text, out);
                return State::Normal;
            }
            // Riga della richiesta: metodo, URL, versione.
            let mut p = ind;
            let first = t.split_whitespace().next().unwrap_or("");
            if first.bytes().all(|b| b.is_ascii_uppercase()) && t.len() > first.len() {
                out.push((p, p + first.len(), Tok::Keyword));
                p += first.len();
            }
            match line.rfind(" HTTP/") {
                Some(v) if v >= p => {
                    with_vars(line, p, v, Tok::Str, out);
                    out.push((v + 1, line.len(), Tok::Comment));
                }
                _ => with_vars(line, p, line.len(), Tok::Str, out),
            }
            State::Http(1)
        }
    }
}

fn batch(line: &str, out: &mut Vec<Span>) -> State {
    let t = line.trim_start();
    let ind = line.len() - t.len();
    let lower = t.to_ascii_lowercase();
    if lower == "rem" || lower.starts_with("rem ") || lower.starts_with("@rem") || t.starts_with("::") {
        out.push((ind, line.len(), Tok::Comment));
        return State::Normal;
    }
    if t.starts_with(':') {
        out.push((ind, line.len(), Tok::Func));
        return State::Normal;
    }
    let mut from = ind;
    if t.starts_with('@') {
        out.push((ind, ind + 1, Tok::Punct));
        from += 1;
    }
    code(&BATCH, Lang::Batch, line, from, State::Normal, out)
}

// ---------- Markdown, HTML, CSS ----------

fn fence(t: &str) -> bool {
    t.starts_with("```") || t.starts_with("~~~")
}

fn markdown(line: &str, st: State, out: &mut Vec<Span>) -> State {
    let t = line.trim_start();
    let ind = line.len() - t.len();
    let n = line.len();
    if st == State::Fence {
        if fence(t) {
            out.push((0, n, Tok::Punct));
            return State::Normal;
        }
        out.push((0, n, Tok::Str));
        return State::Fence;
    }
    if fence(t) {
        out.push((ind, ind + 3, Tok::Punct));
        out.push((ind + 3, n, Tok::Attr));
        return State::Fence;
    }
    let hashes = t.bytes().take_while(|&c| c == b'#').count();
    if (1..=6).contains(&hashes) && matches!(t.as_bytes().get(hashes), None | Some(b' ')) {
        out.push((ind, n, Tok::Heading));
        return State::Normal;
    }
    if t.starts_with('>') {
        out.push((ind, n, Tok::Comment));
        return State::Normal;
    }
    let compact: String = t.chars().filter(|c| !c.is_whitespace()).collect();
    if compact.len() >= 3 && (compact.chars().all(|c| c == '-') || compact.chars().all(|c| c == '*') || compact.chars().all(|c| c == '=')) {
        out.push((ind, n, Tok::Punct));
        return State::Normal;
    }
    let mut i = ind;
    // Marcatore di elenco.
    let digits = t.bytes().take_while(u8::is_ascii_digit).count();
    if t.starts_with("- ") || t.starts_with("* ") || t.starts_with("+ ") {
        out.push((ind, ind + 1, Tok::Keyword));
        i = ind + 2;
    } else if digits > 0 && matches!(t.as_bytes().get(digits), Some(b'.') | Some(b')')) && t.as_bytes().get(digits + 1) == Some(&b' ') {
        out.push((ind, ind + digits + 1, Tok::Keyword));
        i = ind + digits + 2;
    }
    if line[i..].starts_with("[ ] ") || line[i..].starts_with("[x] ") || line[i..].starts_with("[X] ") {
        out.push((i, i + 3, Tok::Keyword));
        i += 4;
    }
    md_inline(line, i, out);
    State::Normal
}

fn md_inline(line: &str, mut i: usize, out: &mut Vec<Span>) {
    let b = line.as_bytes();
    let n = b.len();
    while i < n {
        match b[i] {
            b'\\' => i += 1 + line[i + 1..].chars().next().map_or(0, char::len_utf8),
            b'`' => {
                let ticks = b[i..].iter().take_while(|&&c| c == b'`').count();
                let close = "`".repeat(ticks);
                match line[i + ticks..].find(&close) {
                    Some(p) => {
                        let end = i + ticks + p + ticks;
                        out.push((i, end, Tok::Str));
                        i = end;
                    }
                    None => i += ticks,
                }
            }
            b'*' | b'_' if b.get(i + 1) == Some(&b[i]) => {
                let pat = &line[i..i + 2];
                match line[i + 2..].find(pat) {
                    Some(p) if p > 0 => {
                        let end = i + 2 + p + 2;
                        out.push((i, end, Tok::Strong));
                        i = end;
                    }
                    _ => i += 2,
                }
            }
            b'[' | b'!' if b[i] == b'[' || b.get(i + 1) == Some(&b'[') => {
                let s = if b[i] == b'!' { i + 1 } else { i };
                let Some(close) = line[s..].find("](") else {
                    i += 1;
                    continue;
                };
                let Some(paren) = line[s + close..].find(')') else {
                    i += 1;
                    continue;
                };
                out.push((i, s + close + 1, Tok::Func));
                out.push((s + close + 1, s + close + paren + 1, Tok::Attr));
                i = s + close + paren + 1;
            }
            b'<' if line[i..].starts_with("<http") => {
                let end = line[i..].find('>').map_or(n, |p| i + p + 1);
                out.push((i, end, Tok::Attr));
                i = end;
            }
            _ => i += 1,
        }
    }
}

/// Attributi dentro un tag da `i`: (posizione, il tag è ancora aperto a fine riga).
fn tag_attrs(line: &str, mut i: usize, out: &mut Vec<Span>) -> (usize, bool) {
    let b = line.as_bytes();
    let n = b.len();
    while i < n {
        match b[i] {
            b'>' => {
                out.push((i, i + 1, Tok::Tag));
                return (i + 1, false);
            }
            b'/' | b'?' if b.get(i + 1) == Some(&b'>') => {
                out.push((i, i + 2, Tok::Tag));
                return (i + 2, false);
            }
            b'"' | b'\'' => {
                let end = quote_end(b, i + 1, b[i], false).unwrap_or(n);
                out.push((i, end, Tok::Str));
                i = end;
            }
            c if is_ident(c) || c == b'@' || c == b':' => {
                let mut end = i + 1;
                while end < n && (is_ident(b[end]) || matches!(b[end], b'-' | b':' | b'.')) {
                    end += 1;
                }
                out.push((i, end, Tok::Attr));
                i = end;
            }
            _ => i += 1,
        }
    }
    (n, true)
}

fn html(line: &str, st: State, out: &mut Vec<Span>) -> State {
    let b = line.as_bytes();
    let n = b.len();
    let mut i = 0;
    match st {
        State::Comment(_) => {
            let (end, d) = block_end(b, 0, "<!--", "-->", false, 1);
            out.push((0, end, Tok::Comment));
            if d > 0 {
                return st;
            }
            i = end;
        }
        State::Tag => {
            let (end, open) = tag_attrs(line, 0, out);
            if open {
                return State::Tag;
            }
            i = end;
        }
        _ => {}
    }
    while i < n {
        if b[i..].starts_with(b"<!--") {
            let (end, d) = block_end(b, i + 4, "<!--", "-->", false, 1);
            out.push((i, end, Tok::Comment));
            if d > 0 {
                return State::Comment(1);
            }
            i = end;
        } else if b[i] == b'<' && b.get(i + 1).is_some_and(|&c| c.is_ascii_alphabetic() || matches!(c, b'/' | b'!' | b'?')) {
            let mut end = i + 1;
            if matches!(b[end], b'/' | b'!' | b'?') {
                end += 1;
            }
            while end < n && (is_ident(b[end]) || matches!(b[end], b'-' | b':' | b'.')) {
                end += 1;
            }
            out.push((i, end, Tok::Tag));
            let (next, open) = tag_attrs(line, end, out);
            if open {
                return State::Tag;
            }
            i = next;
        } else if b[i] == b'&' {
            match line[i..].find(';') {
                Some(p) if p <= 10 && line[i + 1..i + p].bytes().all(|c| c.is_ascii_alphanumeric() || c == b'#') && p > 1 => {
                    out.push((i, i + p + 1, Tok::Const));
                    i += p + 1;
                }
                _ => i += 1,
            }
        } else {
            i += 1;
        }
    }
    State::Normal
}

fn css(line: &str, st: State, out: &mut Vec<Span>) -> State {
    let b = line.as_bytes();
    let n = b.len();
    let mut i = 0;
    if let State::Comment(_) = st {
        let (end, d) = block_end(b, 0, "/*", "*/", false, 1);
        out.push((0, end, Tok::Comment));
        if d > 0 {
            return st;
        }
        i = end;
    }
    let mut value = false;
    let declaration_line = line.contains(';') || !line.contains('{');
    while i < n {
        let c = b[i];
        if b[i..].starts_with(b"/*") {
            let (end, d) = block_end(b, i + 2, "/*", "*/", false, 1);
            out.push((i, end, Tok::Comment));
            if d > 0 {
                return State::Comment(1);
            }
            i = end;
            continue;
        }
        if b[i..].starts_with(b"//") && (i == 0 || b[i - 1] != b':') {
            out.push((i, n, Tok::Comment));
            break;
        }
        match c {
            b'"' | b'\'' => {
                let end = quote_end(b, i + 1, c, true).unwrap_or(n);
                out.push((i, end, Tok::Str));
                i = end;
            }
            b'@' => {
                let end = ident_end(b, i + 1, true);
                out.push((i, end, Tok::Keyword));
                i = end;
            }
            b'#' => {
                let end = ident_end(b, i + 1, true);
                out.push((i, end, if value { Tok::Num } else { Tok::Type }));
                i = end;
            }
            b'.' if !value && b.get(i + 1).is_some_and(|c| c.is_ascii_alphabetic() || *c == b'_' || *c == b'-') => {
                let end = ident_end(b, i + 1, true);
                out.push((i, end, Tok::Type));
                i = end;
            }
            b'!' if line[i + 1..].starts_with("important") => {
                out.push((i, i + 10, Tok::Keyword));
                i += 10;
            }
            b':' => {
                value = declaration_line;
                i += 1;
            }
            b';' | b'{' | b'}' => {
                value = false;
                i += 1;
            }
            _ if c.is_ascii_digit()
                || ((c == b'.' || c == b'-') && b.get(i + 1).is_some_and(u8::is_ascii_digit) && (i == 0 || !is_ident(b[i - 1]))) =>
            {
                let mut j = i + 1;
                while j < n && (b[j].is_ascii_alphanumeric() || b[j] == b'.' || b[j] == b'%') {
                    j += 1;
                }
                out.push((i, j, Tok::Num));
                i = j;
            }
            _ if is_ident(c) || c == b'-' => {
                let end = ident_end(b, i, true).max(i + 1);
                let after = line[end..].trim_start();
                let tok = if after.starts_with('(') {
                    Tok::Func
                } else if value {
                    Tok::Text
                } else if after.starts_with(':')
                    && !after.starts_with("::")
                    && declaration_line
                    && matches!(after.as_bytes().get(1), None | Some(b' ') | Some(b'\t'))
                {
                    Tok::Key
                } else {
                    Tok::Tag
                };
                if tok != Tok::Text {
                    out.push((i, end, tok));
                }
                i = end;
            }
            _ => i += 1,
        }
    }
    State::Normal
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Testo dei tratti della categoria indicata.
    fn of(lang: Lang, line: &str, tok: Tok) -> Vec<String> {
        highlight(lang, line, State::Normal).0.iter().filter(|s| s.2 == tok).map(|s| line[s.0..s.1].to_string()).collect()
    }

    #[test]
    fn rust_tokens() {
        let l = r#"#[derive(Debug)] pub fn main() -> Vec<u8> { let s = "ciao"; println!("x"); 'a'; 42 } // fine"#;
        assert_eq!(of(Lang::Rust, l, Tok::Attr), ["#[derive(Debug)]"]);
        assert_eq!(of(Lang::Rust, l, Tok::Keyword), ["pub", "fn", "let"]);
        assert_eq!(of(Lang::Rust, l, Tok::Func), ["main", "println!"]);
        assert_eq!(of(Lang::Rust, l, Tok::Type), ["Vec", "u8"]);
        assert_eq!(of(Lang::Rust, l, Tok::Str), ["\"ciao\"", "\"x\"", "'a'"]);
        assert_eq!(of(Lang::Rust, l, Tok::Num), ["42"]);
        assert_eq!(of(Lang::Rust, l, Tok::Comment), ["// fine"]);
        assert_eq!(of(Lang::Rust, "fn f<'a>(x: &'a str)", Tok::Attr), ["'a", "'a"]);
    }

    #[test]
    fn sql_tokens() {
        let l = "SELECT u.id, COUNT(*) AS n, N'Città' FROM [dbo].[utenti] u WHERE u.\"stato\" = 'it''s' AND x > 1.5 -- nota";
        assert_eq!(of(Lang::Sql, l, Tok::Keyword), ["SELECT", "AS", "FROM", "WHERE", "AND"]);
        assert_eq!(of(Lang::Sql, l, Tok::Func), ["COUNT"]);
        assert_eq!(of(Lang::Sql, l, Tok::Str), ["N", "'Città'", "'it''s'"]);
        assert_eq!(of(Lang::Sql, l, Tok::Key), ["[dbo]", "[utenti]", "\"stato\""]);
        assert_eq!(of(Lang::Sql, l, Tok::Num), ["1.5"]);
        assert_eq!(of(Lang::Sql, l, Tok::Comment), ["-- nota"]);
        assert_eq!(of(Lang::Sql, "select id from t where a is null and b::int = :p and c = @v and d = $1", Tok::Attr), [":p", "@v", "$1"]);
        assert_eq!(of(Lang::Sql, "create table t (id int, nome varchar(80), x.select)", Tok::Type), ["int", "varchar"]);
        assert_eq!(of(Lang::Sql, "SELECT NULL, true", Tok::Const), ["NULL", "true"]);
        assert_eq!(Lang::from_path(std::path::Path::new("q.SQL")), Lang::Sql);
    }

    #[test]
    fn sql_multiline_states() {
        let (_, st) = highlight(Lang::Sql, "select 1; /* inizio", State::Normal);
        assert_eq!(st, State::Comment(1));
        let (spans, st) = highlight(Lang::Sql, "fine */ select", st);
        assert_eq!((spans[0], spans[1], st), ((0, 7, Tok::Comment), (8, 14, Tok::Keyword), State::Normal));
        let (_, st) = highlight(Lang::Sql, "insert into t values ('riga uno", State::Normal);
        assert_eq!(st, State::Str(Delim::SqlQuote(b'\'')));
        let (spans, st) = highlight(Lang::Sql, "riga '' due') ;", st);
        assert_eq!((spans[0], st), ((0, 12, Tok::Str), State::Normal));
        let (_, st) = highlight(Lang::Sql, "create function f() returns int as $body$", State::Normal);
        assert_eq!(st, State::Str(Delim::Dollar(4)));
        let (_, st) = highlight(Lang::Sql, "  select $$ dentro $$;", st);
        assert_eq!(st, State::Str(Delim::Dollar(4)));
        let (spans, st) = highlight(Lang::Sql, "$body$ language sql;", st);
        assert_eq!((spans[0], spans[1], st), ((0, 6, Tok::Str), (7, 15, Tok::Keyword), State::Normal));
        assert_eq!(of(Lang::Sql, "select $$a$$, $t$b$t$", Tok::Str), ["$$a$$", "$t$b$t$"]);
    }

    #[test]
    fn multiline_states() {
        let (_, st) = highlight(Lang::Rust, "let a = 1; /* inizio /* annidato */", State::Normal);
        assert_eq!(st, State::Comment(1));
        let (spans, st) = highlight(Lang::Rust, "ancora */ let b", st);
        assert_eq!(st, State::Normal);
        assert_eq!(spans[0], (0, 9, Tok::Comment));
        assert_eq!(spans[1], (10, 13, Tok::Keyword));

        let (_, st) = highlight(Lang::Python, "x = \"\"\"doc", State::Normal);
        assert_eq!(st, State::Str(Delim::Triple(b'"')));
        let (spans, st) = highlight(Lang::Python, "fine\"\"\" + 1", st);
        assert_eq!((spans[0], st), ((0, 7, Tok::Str), State::Normal));

        let (_, st) = highlight(Lang::Rust, "let s = r#\"grezza", State::Normal);
        assert_eq!(st, State::Str(Delim::Raw(1)));
        assert_eq!(highlight(Lang::Rust, "x\"#;", st).1, State::Normal);

        let (_, st) = highlight(Lang::Js, "const t = `riga", State::Normal);
        assert_eq!(st, State::Str(Delim::Backtick));
    }

    #[test]
    fn data_formats() {
        let l = r#"  "nome": "spritzer", "n": -1.5e3, "ok": true, "x": null"#;
        assert_eq!(of(Lang::Json, l, Tok::Key), ["\"nome\"", "\"n\"", "\"ok\"", "\"x\""]);
        assert_eq!(of(Lang::Json, l, Tok::Str), ["\"spritzer\""]);
        assert_eq!(of(Lang::Json, l, Tok::Num), ["-1.5e3"]);
        assert_eq!(of(Lang::Json, l, Tok::Const), ["true", "null"]);

        assert_eq!(of(Lang::Toml, "[package.metadata]", Tok::Type), ["[package.metadata]"]);
        let l = "name = \"x\" # commento";
        assert_eq!(of(Lang::Toml, l, Tok::Key), ["name"]);
        assert_eq!(of(Lang::Toml, l, Tok::Str), ["\"x\""]);
        assert_eq!(of(Lang::Toml, l, Tok::Comment), ["# commento"]);

        let l = "  - name: \"ciao\" # c";
        assert_eq!(of(Lang::Yaml, l, Tok::Key), ["name"]);
        assert_eq!(of(Lang::Yaml, l, Tok::Str), ["\"ciao\""]);
        assert_eq!(of(Lang::Yaml, l, Tok::Comment), ["# c"]);
        assert_eq!(of(Lang::Yaml, "url: http://x:80", Tok::Key), ["url"]);
    }

    #[test]
    fn scripting() {
        let l = "Get-ChildItem -Path $env:TEMP | Where-Object { $_.Length -gt 10 } # c";
        assert_eq!(of(Lang::PowerShell, l, Tok::Func), ["Get-ChildItem", "Where-Object"]);
        assert_eq!(of(Lang::PowerShell, l, Tok::Attr), ["-Path", "$env:TEMP", "$_"]);
        assert_eq!(of(Lang::PowerShell, l, Tok::Keyword), ["-gt"]);
        assert_eq!(of(Lang::PowerShell, "if ($TRUE) {}", Tok::Const), ["$TRUE"]);
        assert_eq!(of(Lang::Shell, "echo \"$HOME\" # x", Tok::Comment), ["# x"]);
        assert_eq!(of(Lang::Shell, "a=b#c", Tok::Comment), Vec::<String>::new());
        assert_eq!(of(Lang::Batch, "set X=%PATH%", Tok::Attr), ["%PATH%"]);
        assert_eq!(of(Lang::Batch, "REM nota", Tok::Comment), ["REM nota"]);
        assert_eq!(of(Lang::Python, "@dataclass", Tok::Attr), ["@dataclass"]);
        assert_eq!(of(Lang::C, "#include <stdio.h>", Tok::Str), ["<stdio.h>"]);
    }

    #[test]
    fn markup() {
        assert_eq!(of(Lang::Markdown, "## Titolo", Tok::Heading), ["## Titolo"]);
        let l = "- vedi `cargo` e **qui** [link](http://x)";
        assert_eq!(of(Lang::Markdown, l, Tok::Keyword), ["-"]);
        assert_eq!(of(Lang::Markdown, l, Tok::Str), ["`cargo`"]);
        assert_eq!(of(Lang::Markdown, l, Tok::Strong), ["**qui**"]);
        assert_eq!(of(Lang::Markdown, l, Tok::Func), ["[link]"]);
        let (_, st) = highlight(Lang::Markdown, "```rust", State::Normal);
        assert_eq!(st, State::Fence);
        assert_eq!(highlight(Lang::Markdown, "# non titolo", st).0, vec![(0, 12, Tok::Str)]);
        assert_eq!(highlight(Lang::Markdown, "```", st).1, State::Normal);

        let l = r#"<a href="x" class=y>testo &amp; </a>"#;
        assert_eq!(of(Lang::Html, l, Tok::Tag), ["<a", ">", "</a", ">"]);
        assert_eq!(of(Lang::Html, l, Tok::Attr), ["href", "class", "y"]);
        assert_eq!(of(Lang::Html, l, Tok::Const), ["&amp;"]);
        let (_, st) = highlight(Lang::Html, "<div id=\"a\"", State::Normal);
        assert_eq!(st, State::Tag);
        let (_, st) = highlight(Lang::Html, "<!-- commento", State::Normal);
        assert_eq!(st, State::Comment(1));

        let l = "  color: #fff; margin: 4px !important;";
        assert_eq!(of(Lang::Css, l, Tok::Key), ["color", "margin"]);
        assert_eq!(of(Lang::Css, l, Tok::Num), ["#fff", "4px"]);
        assert_eq!(of(Lang::Css, ".btn:hover, #main {", Tok::Type), [".btn", "#main"]);
    }

    #[test]
    fn http_tokens() {
        let mut st = State::Normal;
        let mut hl = |l: &str| {
            let (spans, next) = highlight(Lang::Http, l, st);
            st = next;
            spans.iter().map(|s| (l[s.0..s.1].to_string(), s.2)).collect::<Vec<_>>()
        };
        assert_eq!(hl("### Crea"), [("### Crea".to_string(), Tok::Heading)]);
        let r = hl("POST {{base}}/u HTTP/1.1");
        assert_eq!(r[0], ("POST".to_string(), Tok::Keyword));
        assert!(r.contains(&("{{base}}".to_string(), Tok::Attr)));
        assert_eq!(r.last().unwrap(), &("HTTP/1.1".to_string(), Tok::Comment));
        assert_eq!(hl("Accept: {{t}}")[0], ("Accept".to_string(), Tok::Key));
        assert!(hl("").is_empty());
        let b = hl("{\"a\": \"{{x}}\"}");
        assert!(b.contains(&("{{x}}".to_string(), Tok::Attr)));
        assert!(b.iter().all(|s| !s.0.is_empty()));
        assert_eq!(Lang::from_path(std::path::Path::new("a.http")), Lang::Http);
    }

    #[test]
    fn runs_cover_line_and_utf8() {
        let l = "let è = \"città\"; // ò";
        let (spans, _) = highlight(Lang::Rust, l, State::Normal);
        let r = runs(l, &spans);
        assert_eq!(r.first().unwrap().0, 0);
        assert_eq!(r.last().unwrap().1, l.len());
        for w in r.windows(2) {
            assert_eq!(w[0].1, w[1].0);
        }
        for (s, e, _) in r {
            assert!(l.is_char_boundary(s) && l.is_char_boundary(e));
        }
    }

    #[test]
    fn lang_detection() {
        assert_eq!(Lang::from_path(Path::new("C:\\a\\main.RS")), Lang::Rust);
        assert_eq!(Lang::from_path(Path::new("Cargo.lock")), Lang::Toml);
        assert_eq!(Lang::from_path(Path::new("x.tsx")), Lang::Js);
        assert_eq!(Lang::from_path(Path::new("profile.ps1")), Lang::PowerShell);
        assert_eq!(Lang::from_name("c++"), Lang::C);
        assert_eq!(Lang::from_path(Path::new("senza")), Lang::Plain);
    }

    const ALL_TOKS: [Tok; 14] = [
        Tok::Text, Tok::Keyword, Tok::Type, Tok::Str, Tok::Num, Tok::Comment, Tok::Func, Tok::Const, Tok::Attr, Tok::Tag,
        Tok::Key, Tok::Heading, Tok::Strong, Tok::Punct,
    ];

    #[test]
    fn theme_colors_differ_from_text() {
        for t in crate::entity::theme::THEMES {
            for tok in [Tok::Keyword, Tok::Str, Tok::Comment, Tok::Func] {
                assert_ne!(palette_color(&t.syntax, t.ui.fg, tok), t.ui.bg, "{} {:?}", t.name, tok);
            }
        }
    }

    #[test]
    fn palette_covers_every_token() {
        const TOKS: [Tok; 12] = [
            Tok::Keyword, Tok::Type, Tok::Str, Tok::Num, Tok::Const, Tok::Comment, Tok::Punct, Tok::Func, Tok::Attr,
            Tok::Tag, Tok::Key, Tok::Heading,
        ];
        for t in crate::entity::theme::THEMES {
            let p = &t.syntax;
            assert_eq!(palette_color(p, t.ui.fg, Tok::Text), t.ui.fg, "{}", t.name);
            assert_eq!(palette_color(p, t.ui.fg, Tok::Strong), t.ui.fg, "{}", t.name);
            let expected = [
                p.keyword, p.ty, p.string, p.num, p.constant, p.comment, p.punct, p.func, p.attr, p.tag, p.key, p.heading,
            ];
            for (tok, want) in TOKS.into_iter().zip(expected) {
                assert_eq!(palette_color(p, t.ui.fg, tok), want, "{} {:?}", t.name, tok);
            }
        }
    }

    /// La sintassi segue la palette del tema dell'editor scelto, non quella del tema dell'app;
    /// `Text` e `Strong` restano il `fg` del tema dell'app.
    #[test]
    fn syntax_follows_editor_theme() {
        let app = crate::entity::theme::by_name("Catppuccin Mocha");
        let editor = crate::entity::theme::by_name("Dracula");
        let other = crate::entity::theme::by_name("One Dark");
        // Stesso tema dell'app, temi editor diversi: keyword e commenti cambiano.
        assert_ne!(
            palette_color(&editor.syntax, app.ui.fg, Tok::Keyword),
            palette_color(&other.syntax, app.ui.fg, Tok::Keyword)
        );
        assert_ne!(
            palette_color(&editor.syntax, app.ui.fg, Tok::Comment),
            palette_color(&other.syntax, app.ui.fg, Tok::Comment)
        );
        // Ogni categoria risolve sulla palette dell'editor, non su quella dell'app.
        assert_eq!(palette_color(&editor.syntax, app.ui.fg, Tok::Keyword), editor.syntax.keyword);
        assert_eq!(palette_color(&editor.syntax, app.ui.fg, Tok::Comment), editor.syntax.comment);
        assert_ne!(palette_color(&editor.syntax, app.ui.fg, Tok::Keyword), app.syntax.keyword);
        // Ogni `Tok` è coperto e nessuno dipende da un colore mancante.
        for t in crate::entity::theme::THEMES {
            for tok in ALL_TOKS {
                let _ = palette_color(&t.syntax, app.ui.fg, tok);
            }
        }
        for tok in [Tok::Text, Tok::Strong] {
            assert_eq!(palette_color(&editor.syntax, app.ui.fg, tok), app.ui.fg);
            // Con un altro tema dell'app il testo segue l'app, non l'editor.
            let app2 = crate::entity::theme::by_name("Solarized Light");
            assert_eq!(palette_color(&editor.syntax, app2.ui.fg, tok), app2.ui.fg);
        }
    }
}
