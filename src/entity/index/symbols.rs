//! Estrazione di definizioni (`DEF` + `SymbolKind`) e usi nel codice (`CODE`) sopra il lexer di
//! `entity::text::syntax` (piano §5.C.1): commenti, stringhe e numeri non producono token; un
//! identificatore dopo una parola chiave dichiarativa del linguaggio è una definizione, gli altri
//! identificatori non-keyword sono usi.
//!
//! Ondata 1, agente 1b.

use super::{CTX_CODE, CTX_DEF, SymbolKind};
use crate::entity::text::syntax::{Lang, Span, State, Tok, highlight};

/// Identificatore trovato nel testo.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Token {
    /// Nome com'è scritto (non case-folded).
    pub name: String,
    /// Riga 0-based.
    pub line: u32,
    /// Byte di inizio nella riga.
    pub col: u32,
    /// `CTX_DEF` o `CTX_CODE`.
    pub ctx: u8,
    /// Tipo, solo per le definizioni.
    pub kind: Option<SymbolKind>,
}

/// Tutti i token di un testo intero (righe separate da `\n`, `\r\n` tollerato).
pub fn extract(lang: Lang, text: &str) -> Vec<Token> {
    if !has_symbols(lang) {
        return Vec::new();
    }
    let mut w = Walker::new(lang);
    let mut st = State::Normal;
    let mut words = Vec::new();
    for (i, line) in text.lines().enumerate() {
        let (spans, next) = highlight(lang, line, st);
        st = next;
        words.clear();
        collect_words(lang, line, &spans, &mut words);
        w.line(i as u32, line, &words);
    }
    w.out
}

/// Identificatore di codice sotto il byte `col` di una riga, con lo stato del lexer a inizio
/// riga (quello che l'editor ha già per l'evidenziazione). `None` in commenti, stringhe,
/// numeri, parole chiave o fuori da un identificatore. Restituisce `(inizio, fine)` in byte.
pub fn ident_at(lang: Lang, line: &str, state: State, col: usize) -> Option<(usize, usize)> {
    if !has_symbols(lang) || col > line.len() {
        return None;
    }
    let (spans, _) = highlight(lang, line, state);
    let mut words = Vec::new();
    collect_words(lang, line, &spans, &mut words);
    let hit = |w: &&Word| w.k == WK::Ident && w.s <= col && col < w.e;
    let w = words.iter().find(hit).or_else(|| words.iter().find(|w| w.k == WK::Ident && w.e == col))?;
    Some((w.s, w.e))
}

// ---------- parole del lexer ----------

/// Natura di una "parola" (identificatore o parola riservata) trovata in una riga.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum WK {
    /// Identificatore utente (variabile, funzione, tipo con iniziale maiuscola, ...).
    Ident,
    /// Parola chiave o costante del linguaggio.
    Kw,
    /// Tipo primitivo (`i32`, `int`, `void`): non è un identificatore, ma può precedere un nome.
    Ty,
}

#[derive(Clone, Copy, Debug)]
struct Word {
    s: usize,
    e: usize,
    k: WK,
}

fn is_id(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_' || c >= 0x80
}

/// Identificatori non coperti da nessun tratto del lexer (`Tok::Text`): corse di caratteri
/// identificatore, con `-` interno nei nomi PowerShell (`Get-Item`).
fn scan_gap(b: &[u8], a: usize, z: usize, dash: bool, out: &mut Vec<Word>) {
    let mut i = a;
    while i < z {
        if !is_id(b[i]) {
            i += 1;
            continue;
        }
        let st = i;
        while i < z && (is_id(b[i]) || (dash && b[i] == b'-' && i + 1 < z && b[i + 1].is_ascii_alphabetic())) {
            i += 1;
        }
        if !b[st].is_ascii_digit() {
            out.push(Word { s: st, e: i, k: WK::Ident });
        }
    }
}

/// Parole di una riga nell'ordine in cui compaiono: commenti, stringhe, numeri, attributi e
/// identificatori fra virgolette non sono mai identificatori di codice.
fn collect_words(lang: Lang, line: &str, spans: &[Span], out: &mut Vec<Word>) {
    let b = line.as_bytes();
    let dash = lang == Lang::PowerShell;
    let sql = lang == Lang::Sql;
    let mut pos = 0;
    for &(s, e, tok) in spans {
        if s < pos || e > b.len() || s >= e {
            continue;
        }
        scan_gap(b, pos, s, dash, out);
        pos = e;
        match tok {
            Tok::Keyword | Tok::Const => out.push(Word { s, e, k: WK::Kw }),
            Tok::Type => {
                let first = b[s];
                let prim = sql || first.is_ascii_lowercase() || &line[s..e] == "Self";
                out.push(Word { s, e, k: if prim { WK::Ty } else { WK::Ident } });
            }
            Tok::Func => {
                if b[e - 1] == b'!' && lang == Lang::Rust {
                    if &line[s..e] == "macro_rules!" {
                        out.push(Word { s, e, k: WK::Kw });
                    } else if e - 1 > s {
                        out.push(Word { s, e: e - 1, k: WK::Ident });
                    }
                } else {
                    out.push(Word { s, e, k: WK::Ident });
                }
            }
            // Variabili `$nome` di PowerShell e shell.
            Tok::Attr if matches!(lang, Lang::PowerShell | Lang::Shell) && b[s] == b'$' && e > s + 1 => {
                let name = &b[s + 1..e];
                if name.iter().all(|&c| is_id(c)) && !name[0].is_ascii_digit() && name != b"_" {
                    out.push(Word { s: s + 1, e, k: WK::Ident });
                }
            }
            // Identificatori SQL fra virgolette: `"nome"`, `[nome]`, `` `nome` ``.
            Tok::Key if sql && e - s >= 3 => {
                let close = match b[s] {
                    b'"' => b'"',
                    b'[' => b']',
                    b'`' => b'`',
                    _ => 0,
                };
                if close != 0 && b[e - 1] == close {
                    out.push(Word { s: s + 1, e: e - 1, k: WK::Ident });
                }
            }
            _ => {}
        }
    }
    scan_gap(b, pos, b.len(), dash, out);
}

// ---------- regole di definizione ----------

fn eq(a: &str, b: &str, ci: bool) -> bool {
    if ci { a.eq_ignore_ascii_case(b) } else { a == b }
}

/// Parola chiave dichiarativa → tipo del simbolo che introduce.
fn decl(lang: Lang, w: &str) -> Option<SymbolKind> {
    use SymbolKind as K;
    Some(match (lang, w) {
        (Lang::Rust, "fn") => K::Fn,
        (Lang::Rust, "struct") => K::Struct,
        (Lang::Rust, "enum") => K::Enum,
        (Lang::Rust, "trait") => K::Trait,
        (Lang::Rust, "type") => K::Type,
        (Lang::Rust, "const") => K::Const,
        (Lang::Rust, "static") => K::Static,
        (Lang::Rust, "mod") => K::Module,
        (Lang::Rust, "macro_rules!") => K::Macro,
        (Lang::Python, "def") => K::Fn,
        (Lang::Python, "class") => K::Class,
        (Lang::Js, "function") => K::Fn,
        (Lang::Js, "class") => K::Class,
        (Lang::Js, "interface") => K::Interface,
        (Lang::Js, "type") => K::Type,
        (Lang::Js, "enum") => K::Enum,
        (Lang::Js, "const" | "let" | "var") => K::Var,
        (Lang::Js, "namespace") => K::Module,
        (Lang::C, "struct") => K::Struct,
        (Lang::C, "enum") => K::Enum,
        (Lang::C, "class") => K::Class,
        (Lang::C, "namespace") => K::Module,
        (Lang::CSharp, "class" | "record") => K::Class,
        (Lang::CSharp, "struct") => K::Struct,
        (Lang::CSharp, "interface") => K::Interface,
        (Lang::CSharp, "enum") => K::Enum,
        (Lang::CSharp, "namespace") => K::Module,
        (Lang::Java, "class" | "record" | "object") => K::Class,
        (Lang::Java, "interface") => K::Interface,
        (Lang::Java, "enum") => K::Enum,
        (Lang::Java, "fun" | "def") => K::Fn,
        (Lang::Go, "type") => K::Type,
        (Lang::PowerShell, w) if w.eq_ignore_ascii_case("function") || w.eq_ignore_ascii_case("filter") => K::Fn,
        (Lang::PowerShell, w) if w.eq_ignore_ascii_case("class") => K::Class,
        (Lang::PowerShell, w) if w.eq_ignore_ascii_case("enum") => K::Enum,
        (Lang::Shell, "function") => K::Fn,
        _ => return None,
    })
}

/// Modificatori che possono stare fra la parola dichiarativa e il nome (`static mut X`).
fn keeps_pending(w: &str) -> bool {
    matches!(w, "mut" | "unsafe" | "async" | "extern" | "partial")
}

/// Parole chiave dopo le quali `Nome(` è una chiamata, non una firma.
fn denies_signature(w: &str) -> bool {
    matches!(
        w,
        "if" | "while" | "for" | "foreach" | "switch" | "else" | "return" | "new" | "throw" | "case" | "typeof" | "await" | "in"
            | "is" | "as" | "delete" | "goto" | "yield" | "do" | "using" | "not" | "sizeof" | "catch" | "lock" | "when" | "where"
    )
}

/// Oggetti SQL che `CREATE` può introdurre.
fn sql_object(w: &str) -> bool {
    ["table", "view", "function", "procedure", "proc", "package", "trigger", "type", "index", "sequence"]
        .iter()
        .any(|k| w.eq_ignore_ascii_case(k))
}

fn sql_create_modifier(w: &str) -> bool {
    [
        "or", "replace", "global", "temporary", "temp", "unlogged", "unique", "clustered", "nonclustered", "materialized",
        "recursive", "editionable", "noneditionable", "external", "virtual", "fulltext", "spatial",
    ]
    .iter()
    .any(|k| w.eq_ignore_ascii_case(k))
}

fn gap_blank(g: &str, star: bool) -> bool {
    g.bytes().all(|c| c == b' ' || c == b'\t' || (star && c == b'*'))
}

/// Spazio fra il tipo di ritorno e il nome in una firma C-like: spazi, `>` / `[]` attaccati al
/// tipo, `*`/`&` (solo dopo un tipo noto), `::`.
fn gap_signature(g: &str, star_ok: bool) -> bool {
    if g == "::" {
        return true;
    }
    let b = g.as_bytes();
    let mut i = 0;
    if b.first() == Some(&b'?') {
        i += 1;
    }
    while i < b.len() && (b[i] == b'>' || (b[i] == b'[' && b.get(i + 1) == Some(&b']'))) {
        i += if b[i] == b'[' { 2 } else { 1 };
    }
    let rest = &b[i..];
    if rest.is_empty() {
        return i > 0;
    }
    if rest.iter().any(|&c| c == b'*' || c == b'&') && !star_ok {
        return false;
    }
    let has_sep = i > 0 || rest.iter().any(|&c| matches!(c, b' ' | b'\t' | b'*' | b'&'));
    has_sep && rest.iter().all(|&c| matches!(c, b' ' | b'\t' | b'*' | b'&'))
}

struct Prev {
    k: WK,
    /// Iniziale maiuscola (probabile nome di tipo).
    upper: bool,
    deny: bool,
    end: usize,
}

struct Walker {
    lang: Lang,
    out: Vec<Token>,
    pending: Option<SymbolKind>,
    /// In C/C++ `struct X` è una definizione solo se seguita da `{` o `:`.
    strict: bool,
    /// Fine del receiver Go `(r *T)` da saltare dopo `func`.
    recv_end: usize,
    last_end: usize,
    prev: Option<Prev>,
    /// SQL: 0 nulla, 1 dopo `CREATE`, 2 in attesa del nome.
    sql: u8,
}

impl Walker {
    fn new(lang: Lang) -> Walker {
        Walker { lang, out: Vec::new(), pending: None, strict: false, recv_end: 0, last_end: 0, prev: None, sql: 0 }
    }

    fn push(&mut self, line_no: u32, line: &str, w: &Word, ctx: u8, kind: Option<SymbolKind>) {
        self.out.push(Token { name: line[w.s..w.e].to_string(), line: line_no, col: w.s as u32, ctx, kind });
    }

    fn line(&mut self, line_no: u32, line: &str, words: &[Word]) {
        self.last_end = 0;
        self.recv_end = 0;
        self.prev = None;
        for w in words {
            self.word(line_no, line, w);
        }
        // Una dichiarazione resta in sospeso fra le righe solo se la riga finisce con la parola.
        if self.pending.is_some() && !line[self.last_end.min(line.len())..].trim().is_empty() {
            self.pending = None;
        }
    }

    fn word(&mut self, line_no: u32, line: &str, w: &Word) {
        let text = &line[w.s..w.e];
        if w.s < self.recv_end {
            if w.k == WK::Ident {
                self.push(line_no, line, w, CTX_CODE, None);
            }
            self.last_end = w.e;
            return;
        }
        let from = self.last_end.max(self.recv_end).min(w.s);
        let gap = &line[from..w.s];
        if self.lang == Lang::Sql {
            self.sql_word(line_no, line, w);
        } else {
            match w.k {
                WK::Kw => self.keyword(line, w),
                WK::Ty => self.pending = None,
                WK::Ident => self.ident(line_no, line, w, gap),
            }
        }
        self.prev = Some(Prev {
            k: w.k,
            upper: text.as_bytes()[0].is_ascii_uppercase(),
            deny: w.k == WK::Kw && denies_signature(text),
            end: w.e,
        });
        self.last_end = w.e;
    }

    fn keyword(&mut self, line: &str, w: &Word) {
        let text = &line[w.s..w.e];
        if self.lang == Lang::Go && text == "func" {
            self.go_func(line, w);
        } else if let Some(k) = decl(self.lang, text) {
            self.pending = Some(k);
            self.strict = self.lang == Lang::C && matches!(k, SymbolKind::Struct | SymbolKind::Enum | SymbolKind::Class);
        } else if self.pending.is_some() && !keeps_pending(text) {
            self.pending = None;
        }
    }

    /// `func (r *T) Nome(` salta il receiver; `func(` anonima non ha nome.
    fn go_func(&mut self, line: &str, w: &Word) {
        self.pending = None;
        let b = line.as_bytes();
        let skip_ws = |mut i: usize| {
            while i < b.len() && (b[i] == b' ' || b[i] == b'\t') {
                i += 1;
            }
            i
        };
        let i = skip_ws(w.e);
        if i >= b.len() {
            return;
        }
        if b[i] == b'(' {
            let (mut depth, mut j) = (0i32, i);
            while j < b.len() {
                match b[j] {
                    b'(' => depth += 1,
                    b')' => {
                        depth -= 1;
                        if depth == 0 {
                            break;
                        }
                    }
                    _ => {}
                }
                j += 1;
            }
            if j >= b.len() {
                return;
            }
            let k = skip_ws(j + 1);
            let mut m = k;
            while m < b.len() && is_id(b[m]) {
                m += 1;
            }
            let m2 = skip_ws(m);
            if m > k && m2 < b.len() && matches!(b[m2], b'(' | b'[') {
                self.pending = Some(SymbolKind::Fn);
                self.recv_end = j + 1;
            }
        } else if is_id(b[i]) {
            self.pending = Some(SymbolKind::Fn);
        }
    }

    fn ident(&mut self, line_no: u32, line: &str, w: &Word, gap: &str) {
        let after = line[w.e..].trim_start();
        let next = after.as_bytes().first().copied();
        if let Some(mut k) = self.pending.take() {
            let strict_ok = !self.strict || matches!(next, None | Some(b'{') | Some(b':'));
            if gap_blank(gap, self.lang == Lang::Js) && strict_ok {
                if self.lang == Lang::Go && k == SymbolKind::Type {
                    let kw_is = |kw: &str| after.strip_prefix(kw).is_some_and(|r| !r.bytes().next().is_some_and(is_id));
                    if kw_is("struct") {
                        k = SymbolKind::Struct;
                    } else if kw_is("interface") {
                        k = SymbolKind::Interface;
                    }
                }
                self.push(line_no, line, w, CTX_DEF, Some(k));
                return;
            }
        }
        // Shell: `nome() {`.
        if self.lang == Lang::Shell && line[..w.s].trim().is_empty() {
            let r = after.strip_prefix('(').map(str::trim_start);
            if r.is_some_and(|r| r.starts_with(')')) {
                self.push(line_no, line, w, CTX_DEF, Some(SymbolKind::Fn));
                return;
            }
        }
        // C/C#/Java: `tipo nome(` è una firma.
        if matches!(self.lang, Lang::C | Lang::CSharp | Lang::Java)
            && next == Some(b'(')
            && let Some(p) = &self.prev
        {
            let star_ok = p.k == WK::Ty || p.upper;
            if !p.deny && p.end <= w.s && gap_signature(&line[p.end..w.s], star_ok) {
                let kind = if self.lang == Lang::C { SymbolKind::Fn } else { SymbolKind::Method };
                self.push(line_no, line, w, CTX_DEF, Some(kind));
                return;
            }
        }
        self.push(line_no, line, w, CTX_CODE, None);
    }

    fn sql_word(&mut self, line_no: u32, line: &str, w: &Word) {
        let text = &line[w.s..w.e];
        let quoted = w.s > 0 && matches!(line.as_bytes()[w.s - 1], b'"' | b'[' | b'`');
        if self.sql == 0 && !quoted && text.eq_ignore_ascii_case("create") {
            self.sql = 1;
            return;
        }
        if self.sql == 1 && !quoted {
            if sql_create_modifier(text) {
                return;
            }
            self.sql = if sql_object(text) { 2 } else { 0 };
            if self.sql == 2 {
                return;
            }
        }
        if self.sql == 2 {
            if !quoted && ["if", "not", "exists", "body"].iter().any(|k| text.eq_ignore_ascii_case(k)) {
                return;
            }
            if w.k == WK::Ident {
                // `schema.nome`: la definizione è l'ultimo pezzo.
                let rest = &line.as_bytes()[w.e + usize::from(quoted)..];
                let qualified = rest.first() == Some(&b'.') && rest.get(1).is_some_and(|&c| is_id(c) || matches!(c, b'"' | b'[' | b'`'));
                if qualified {
                    self.push(line_no, line, w, CTX_CODE, None);
                } else {
                    self.sql = 0;
                    self.push(line_no, line, w, CTX_DEF, Some(SymbolKind::Sql));
                }
                return;
            }
            self.sql = 0;
            return;
        }
        if w.k == WK::Ident {
            self.push(line_no, line, w, CTX_CODE, None);
        }
    }
}

/// Il linguaggio ha regole di definizione (gli altri file vanno solo nei trigrammi).
pub fn has_symbols(lang: Lang) -> bool {
    !matches!(lang, Lang::Plain | Lang::Markdown | Lang::Json | Lang::Yaml | Lang::Toml | Lang::Css | Lang::Html | Lang::Http | Lang::Batch)
}

#[cfg(test)]
mod tests {
    use super::*;
    use SymbolKind as K;

    fn defs(lang: Lang, src: &str) -> Vec<(String, SymbolKind)> {
        extract(lang, src).into_iter().filter(|t| t.ctx == CTX_DEF).map(|t| (t.name, t.kind.unwrap())).collect()
    }

    fn codes(lang: Lang, src: &str) -> Vec<String> {
        extract(lang, src).into_iter().filter(|t| t.ctx == CTX_CODE).map(|t| t.name).collect()
    }

    fn d(v: &[(&str, SymbolKind)]) -> Vec<(String, SymbolKind)> {
        v.iter().map(|(n, k)| (n.to_string(), *k)).collect()
    }

    fn all(lang: Lang, src: &str) -> Vec<String> {
        extract(lang, src).into_iter().map(|t| t.name).collect()
    }

    #[test]
    fn rust_defs_and_uses() {
        let src = "pub struct Foo;\nenum Color { Red }\ntrait Shape {}\ntype Alias = u8;\nconst MAX: usize = 3;\nstatic mut COUNT: u32 = 0;\nmod util;\nmacro_rules! mio { () => {} }\n\
                   pub const fn calc(x: i32) -> i32 { helper(x) + 1 }\nimpl Foo { fn new() -> Self { let v = Vec::new(); mio!(v); Foo } }\n";
        assert_eq!(
            defs(Lang::Rust, src),
            d(&[
                ("Foo", K::Struct),
                ("Color", K::Enum),
                ("Shape", K::Trait),
                ("Alias", K::Type),
                ("MAX", K::Const),
                ("COUNT", K::Static),
                ("util", K::Module),
                ("mio", K::Macro),
                ("calc", K::Fn),
                ("new", K::Fn)
            ])
        );
        let c = codes(Lang::Rust, src);
        assert!(c.contains(&"helper".to_string()) && c.contains(&"Vec".to_string()) && c.contains(&"x".to_string()));
        assert!(!c.contains(&"fn".to_string()) && !c.contains(&"i32".to_string()) && !c.contains(&"Self".to_string()));
        assert!(c.contains(&"mio".to_string()), "uso di macro: {c:?}");
    }

    #[test]
    fn rust_comments_and_strings_are_silent() {
        let src = "// fn ghost() {}\nfn real() {\n    /* fn hidden\n       struct Nope */\n    let s = \"fn str_fn struct S\";\n    let r = r#\"\n       fn raw_fn\n    \"#;\n    let n = 0x1F; // trailing call()\n    /* a /* nested */ nested_comment */ after();\n}\n";
        let names = all(Lang::Rust, src);
        for bad in ["ghost", "hidden", "Nope", "str_fn", "raw_fn", "call", "nested", "nested_comment", "0x1F", "S"] {
            assert!(!names.contains(&bad.to_string()), "{bad} non doveva comparire: {names:?}");
        }
        assert!(names.contains(&"real".to_string()) && names.contains(&"after".to_string()));
        assert_eq!(defs(Lang::Rust, src), d(&[("real", K::Fn)]));
    }

    #[test]
    fn python_defs_and_triple_strings() {
        let src = "class Server(Base):\n    \"\"\"\n    def not_a_def(self):\n    class Fake:\n    \"\"\"\n    def start(self, port):\n        # def commented\n        x = 'def quoted'\n        run(port)\n";
        assert_eq!(defs(Lang::Python, src), d(&[("Server", K::Class), ("start", K::Fn)]));
        let c = codes(Lang::Python, src);
        assert!(c.contains(&"Base".to_string()) && c.contains(&"run".to_string()) && c.contains(&"port".to_string()));
        for bad in ["not_a_def", "Fake", "commented", "quoted", "self"] {
            assert!(!all(Lang::Python, src).contains(&bad.to_string()), "{bad}");
        }
    }

    #[test]
    fn js_ts_defs() {
        let src = "export function* gen() {}\nclass App extends Base {}\ninterface Props { a: number }\ntype Id = string;\nenum Mode { A }\nconst handler = () => call();\nlet counter = 0;\nconst s = `template function fake`;\n";
        assert_eq!(
            defs(Lang::Js, src),
            d(&[
                ("gen", K::Fn),
                ("App", K::Class),
                ("Props", K::Interface),
                ("Id", K::Type),
                ("Mode", K::Enum),
                ("handler", K::Var),
                ("counter", K::Var),
                ("s", K::Var)
            ])
        );
        let n = all(Lang::Js, src);
        assert!(n.contains(&"call".to_string()) && n.contains(&"Base".to_string()));
        assert!(!n.contains(&"fake".to_string()) && !n.contains(&"template".to_string()));
    }

    #[test]
    fn csharp_defs_and_signatures() {
        let src = "namespace Demo {\n  public class Service : IService {\n    private readonly int _n;\n    public Service(int n) { _n = n; }\n    public static string Format(string a) { return Helper(a) + Other.Call(1); }\n    /* void Ghost() */\n    List<int> Items() { var v = new List<int>(); Run(v); return v; }\n  }\n  interface IService {}\n  enum Kind { A }\n  struct P {}\n}\n";
        let df = defs(Lang::CSharp, src);
        assert_eq!(
            df,
            d(&[
                ("Demo", K::Module),
                ("Service", K::Class),
                ("Service", K::Method),
                ("Format", K::Method),
                ("Items", K::Method),
                ("IService", K::Interface),
                ("Kind", K::Enum),
                ("P", K::Struct)
            ])
        );
        let c = codes(Lang::CSharp, src);
        for good in ["Helper", "Call", "Run", "Other", "IService"] {
            assert!(c.contains(&good.to_string()), "{good}: {c:?}");
        }
        assert!(!all(Lang::CSharp, src).contains(&"Ghost".to_string()));
    }

    #[test]
    fn java_defs() {
        let src = "public class Main {\n  public static void main(String[] args) {\n    if (ok(args)) { System.out.println(\"class Fake\"); }\n    int r = compute(2, other(3));\n    return;\n  }\n  private int compute(int a, int b) { return a * helper(b); }\n}\ninterface Repo {}\n";
        assert_eq!(
            defs(Lang::Java, src),
            d(&[("Main", K::Class), ("main", K::Method), ("compute", K::Method), ("Repo", K::Interface)])
        );
        let c = codes(Lang::Java, src);
        for good in ["ok", "compute", "other", "helper", "println"] {
            assert!(c.contains(&good.to_string()), "{good}: {c:?}");
        }
        assert!(!all(Lang::Java, src).contains(&"Fake".to_string()));
    }

    #[test]
    fn c_defs() {
        let src = "struct Point { int x; };\nstruct Point p;\nstatic int add(int a, int b) { return a + mul(a, b); }\nchar *name(void);\n";
        assert_eq!(defs(Lang::C, src), d(&[("Point", K::Struct), ("add", K::Fn), ("name", K::Fn)]));
        assert!(codes(Lang::C, src).contains(&"mul".to_string()));
    }

    #[test]
    fn go_defs() {
        let src = "package main\ntype Server struct { n int }\ntype Handler interface { Serve() }\ntype ID int\nfunc (s *Server) Start(port int) error { return listen(port) }\nfunc main() { f := func(x int) int { return x }; Run(f) }\n// func ghost()\nvar raw = `func fake()`\n";
        assert_eq!(
            defs(Lang::Go, src),
            d(&[("Server", K::Struct), ("Handler", K::Interface), ("ID", K::Type), ("Start", K::Fn), ("main", K::Fn)])
        );
        let c = codes(Lang::Go, src);
        assert!(c.contains(&"s".to_string()) && c.contains(&"listen".to_string()) && c.contains(&"Run".to_string()));
        let n = all(Lang::Go, src);
        assert!(!n.contains(&"ghost".to_string()) && !n.contains(&"fake".to_string()));
    }

    #[test]
    fn sql_defs_case_insensitive() {
        let src = "CREATE TABLE users (id int, name text);\ncreate or replace view dbo.Active_Users as select id from users -- create table nope\n;\nCREATE INDEX idx_name ON users (name);\nCREATE PACKAGE BODY pkg_x IS\ncreate function [dbo].[GetX]() returns int;\n/* create table ghost\n   (id int) */\nselect 'create table str' from users;\n";
        assert_eq!(
            defs(Lang::Sql, src),
            d(&[("users", K::Sql), ("Active_Users", K::Sql), ("idx_name", K::Sql), ("pkg_x", K::Sql), ("GetX", K::Sql)])
        );
        let c = codes(Lang::Sql, src);
        assert!(c.contains(&"dbo".to_string()) && c.contains(&"id".to_string()));
        let n = all(Lang::Sql, src);
        for bad in ["nope", "ghost", "str"] {
            assert!(!n.contains(&bad.to_string()), "{bad}: {n:?}");
        }
    }

    #[test]
    fn powershell_defs() {
        let src = "function Get-Thing {\n  param($Name)\n  <# function Fake-One\n  #>\n  Write-Host \"function Fake-Two\" $Name\n}\nfilter Only-Big { $_ }\n";
        assert_eq!(defs(Lang::PowerShell, src), d(&[("Get-Thing", K::Fn), ("Only-Big", K::Fn)]));
        let c = codes(Lang::PowerShell, src);
        assert!(c.contains(&"Write-Host".to_string()) && c.contains(&"Name".to_string()));
        let n = all(Lang::PowerShell, src);
        assert!(!n.iter().any(|x| x.starts_with("Fake")));
    }

    #[test]
    fn shell_defs() {
        let src = "function deploy {\n  echo \"function str\"\n}\nbuild() {\n  make all # build() fake\n}\n";
        assert_eq!(defs(Lang::Shell, src), d(&[("deploy", K::Fn), ("build", K::Fn)]));
        let c = codes(Lang::Shell, src);
        assert!(c.contains(&"make".to_string()));
        assert!(!all(Lang::Shell, src).contains(&"str".to_string()));
    }

    #[test]
    fn no_symbols_languages_are_empty() {
        assert!(extract(Lang::Json, "{\"a\": 1}").is_empty());
        assert!(extract(Lang::Plain, "fn main() {}").is_empty());
        assert!(extract(Lang::Markdown, "# titolo").is_empty());
    }

    #[test]
    fn crlf_and_positions() {
        let t = extract(Lang::Rust, "fn a() {}\r\n\r\n  fn bé() {}\r\n");
        let a = &t[0];
        assert_eq!((a.name.as_str(), a.line, a.col), ("a", 0, 3));
        let b = t.iter().find(|x| x.name == "bé").unwrap();
        assert_eq!((b.line, b.col), (2, 5));
    }

    #[test]
    fn ident_at_cases() {
        let l = "let foo = bar(\"baz\"); // qux";
        let at = |col| ident_at(Lang::Rust, l, State::Normal, col);
        assert_eq!(at(5), Some((4, 7)));
        assert_eq!(at(7), Some((4, 7)), "fine parola");
        assert_eq!(at(11), Some((10, 13)));
        assert_eq!(at(0), None, "keyword");
        assert_eq!(at(16), None, "stringa");
        assert_eq!(at(24), None, "commento");
        assert_eq!(at(8), None, "spazio fra le parole");
        assert_eq!(ident_at(Lang::Rust, "x = 42", State::Normal, 5), None, "numero");
        // Dentro un commento a blocco multilinea.
        assert_eq!(ident_at(Lang::Rust, "dentro il commento", State::Comment(1), 2), None);
        assert_eq!(ident_at(Lang::Rust, "dentro */ fuori()", State::Comment(1), 12), Some((10, 15)));
        assert_eq!(ident_at(Lang::PowerShell, "$name = 1", State::Normal, 2), Some((1, 5)));
        assert_eq!(ident_at(Lang::Json, "abc", State::Normal, 1), None);
    }
}
