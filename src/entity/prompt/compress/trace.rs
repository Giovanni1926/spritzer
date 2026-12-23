//! Riduzione degli stack trace: Rust (anche backtrace MSVC), .NET, Python e JavaScript.
//!
//! I frame il cui file è nel workspace (l'elenco arriva come parametro) restano, compattati in
//! una riga; gli altri vengono riassunti in una riga con il numero di frame omessi. Le righe che
//! non sono frame (messaggio di panic o eccezione) restano intatte.

use super::{lines, split_ending, Kind, Recorder};
use regex_lite::Regex;
use std::sync::LazyLock;

static PY_FILE_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"^\s*File "(.+)", line (\d+)(?:, in (.+?))?\s*$"#).expect("regex frame Python")
});
static DOTNET_IN_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^\s*at\s+(.+?)\s+in\s+(.+):line\s+(\d+)\s*$").expect("regex frame .NET")
});
static JS_ARGS_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^\s*at\s+(?:async\s+)?(.+?)\s+\((.+):(\d+):(\d+)\)\s*$")
        .expect("regex frame JavaScript con nome")
});
static JS_BARE_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^\s*at\s+(?:async\s+)?(.+):(\d+):(\d+)\s*$")
        .expect("regex frame JavaScript senza nome")
});
static RUST_NUM_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^\s*(\d+):\s+(.+?)\s*$").expect("regex frame Rust numerato")
});
static RUST_AT_SRC_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^\s*at\s+(.+?):(\d+)(?::(\d+))?\s*$").expect("regex sorgente frame Rust")
});
static RUST_AT_SYMBOL_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\s*at\s+(.+?)\s*$").expect("regex simbolo frame Rust"));
static DOTNET_NOFILE_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^\s*at\s+(.+?\(.*\))\s*$").expect("regex frame .NET senza file")
});

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Lang {
    RustNumbered,
    RustAt,
    DotNet,
    Python,
    Js,
}

#[derive(Clone, Debug)]
struct Frame {
    lang: Lang,
    number: Option<usize>,
    symbol: String,
    file: Option<String>,
    line: Option<u32>,
    col: Option<u32>,
    /// Righe originali del frame, compreso l'eventuale `at` o la riga di codice Python.
    raw: String,
    /// Riga di codice subito dopo un frame Python (da tenere con il frame).
    continuation: String,
    std_core: bool,
    workspace: bool,
}

struct RawLine<'a> {
    raw: &'a str,
    content: &'a str,
    ending: &'a str,
}

fn raw_lines(text: &str) -> Vec<RawLine<'_>> {
    lines(text)
        .into_iter()
        .map(|raw| {
            let (content, ending) = split_ending(raw);
            RawLine { raw, content, ending }
        })
        .collect()
}

/// Riduce i frame di stack trace del testo. `workspace` è l'elenco dei file del workspace,
/// relativi alla sua radice (accetta `/` o `\`).
pub fn compress(text: &str, workspace: &[String]) -> super::Compressed {
    let ws: Vec<String> = workspace.iter().map(|w| normalize_path(w)).collect();
    let lines = raw_lines(text);
    let mut rec = Recorder::new();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < lines.len() {
        if let Some((frame, consumed)) = parse_frame(&lines, i, &ws) {
            let mut frames = vec![frame];
            i += consumed;
            while let Some((frame, consumed)) = parse_frame(&lines, i, &ws) {
                frames.push(frame);
                i += consumed;
            }
            let before: String = frames.iter().map(|f| f.raw.as_str()).collect();
            let nl = if before.contains("\r\n") { "\r\n" } else { "\n" };
            let mut after = reduce_run(&frames, nl);
            if !before.ends_with('\n') && after.ends_with(nl) {
                after.truncate(after.len() - nl.len());
            }
            if after != before {
                rec.push(Kind::Trace, before, after.clone(), &out);
                out.push_str(&after);
            } else {
                out.push_str(&before);
            }
        } else {
            out.push_str(lines[i].raw);
            i += 1;
        }
    }
    rec.finish(out)
}

fn parse_frame(lines: &[RawLine<'_>], i: usize, ws: &[String]) -> Option<(Frame, usize)> {
    if i >= lines.len() {
        return None;
    }
    let content = lines[i].content;
    let ending = lines[i].ending;
    let raw1 = lines[i].raw;

    // Python: File "...", line N, in nome
    if let Some(caps) = PY_FILE_RE.captures(content) {
        let file = caps.get(1).map(|m| m.as_str().to_string());
        let line = caps.get(2).and_then(|m| m.as_str().parse::<u32>().ok());
        let symbol = caps
            .get(3)
            .map(|m| m.as_str().trim().to_string())
            .unwrap_or_else(|| "<module>".to_string());
        let mut raw = raw1.to_string();
        let mut continuation = String::new();
        let mut consumed = 1;
        let base_indent = indent_of(content);
        if let Some(next) = lines.get(i + 1) {
            let nc = next.content;
            if !nc.trim().is_empty()
                && indent_of(nc) > base_indent
                && !looks_like_frame(nc)
            {
                raw.push_str(next.raw);
                continuation.push_str(next.raw);
                consumed = 2;
            }
        }
        let mut frame = make_frame(
            Lang::Python,
            None,
            symbol,
            file,
            line,
            None,
            raw,
            continuation,
            ending,
            ws,
        );
        if frame.file.is_none() {
            // Un frame Python senza file resta un frame (fuori dal workspace).
            frame.workspace = false;
        }
        return Some((frame, consumed));
    }

    // .NET con file: at Classe.Metodo(...) in C:\...\File.cs:line 42
    if let Some(caps) = DOTNET_IN_RE.captures(content) {
        let symbol = caps.get(1).map(|m| m.as_str().to_string()).unwrap_or_default();
        let file = caps.get(2).map(|m| m.as_str().to_string());
        let line = caps.get(3).and_then(|m| m.as_str().parse::<u32>().ok());
        let frame = make_frame(
            Lang::DotNet,
            None,
            symbol,
            file,
            line,
            None,
            raw1.to_string(),
            String::new(),
            ending,
            ws,
        );
        return Some((frame, 1));
    }

    // JavaScript con nome: at fn (file:riga:colonna)
    if let Some(caps) = JS_ARGS_RE.captures(content) {
        let symbol = caps.get(1).map(|m| m.as_str().to_string()).unwrap_or_default();
        let file = caps.get(2).map(|m| m.as_str().to_string());
        let line = caps.get(3).and_then(|m| m.as_str().parse::<u32>().ok());
        let col = caps.get(4).and_then(|m| m.as_str().parse::<u32>().ok());
        let frame = make_frame(
            Lang::Js,
            None,
            symbol,
            file,
            line,
            col,
            raw1.to_string(),
            String::new(),
            ending,
            ws,
        );
        return Some((frame, 1));
    }

    // JavaScript senza nome: at file:riga:colonna
    if let Some(caps) = JS_BARE_RE.captures(content) {
        let file = caps.get(1).map(|m| m.as_str().to_string());
        let line = caps.get(2).and_then(|m| m.as_str().parse::<u32>().ok());
        let col = caps.get(3).and_then(|m| m.as_str().parse::<u32>().ok());
        let frame = make_frame(
            Lang::Js,
            None,
            String::new(),
            file,
            line,
            col,
            raw1.to_string(),
            String::new(),
            ending,
            ws,
        );
        return Some((frame, 1));
    }

    // Rust stile MSVC: riga `at simbolo` (senza numero) seguita da `at percorso:riga`.
    if let Some(caps) = RUST_AT_SYMBOL_RE.captures(content) {
        let rest = caps.get(1).map(|m| m.as_str().trim()).unwrap_or("");
        let next_src = lines.get(i + 1).and_then(|next| RUST_AT_SRC_RE.captures(next.content));
        let rust_symbol = rest.contains("::") || rest.starts_with("0x") || rest == "<unknown>";
        if rust_symbol && !rest.contains(" in ") {
            let symbol = strip_address(rest).to_string();
            if let Some(src) = next_src {
                let file = src.get(1).map(|m| m.as_str().to_string());
                let line = src.get(2).and_then(|m| m.as_str().parse::<u32>().ok());
                let col = src.get(3).and_then(|m| m.as_str().parse::<u32>().ok());
                let mut raw = raw1.to_string();
                raw.push_str(lines[i + 1].raw);
                let frame = make_frame(
                    Lang::RustAt,
                    None,
                    symbol,
                    file,
                    line,
                    col,
                    raw,
                    String::new(),
                    ending,
                    ws,
                );
                return Some((frame, 2));
            }
            let frame = make_frame(
                Lang::RustAt,
                None,
                symbol,
                None,
                None,
                None,
                raw1.to_string(),
                String::new(),
                ending,
                ws,
            );
            return Some((frame, 1));
        }
    }

    // Rust numerato: `   N: simbolo` con eventuale `at percorso:riga` a capo.
    if let Some(caps) = RUST_NUM_RE.captures(content) {
        let number = caps.get(1).and_then(|m| m.as_str().parse::<usize>().ok());
        let rest = caps.get(2).map(|m| m.as_str()).unwrap_or("").trim();
        let next_src = lines.get(i + 1).and_then(|next| RUST_AT_SRC_RE.captures(next.content));
        let rust_like = next_src.is_some()
            || rest.contains("::")
            || rest.starts_with("0x")
            || rest == "<unknown>";
        if rust_like {
            let symbol = strip_address(rest).to_string();
            let mut raw = raw1.to_string();
            let mut consumed = 1;
            let mut file = None;
            let mut line = None;
            let mut col = None;
            if let Some(src) = next_src {
                file = src.get(1).map(|m| m.as_str().to_string());
                line = src.get(2).and_then(|m| m.as_str().parse::<u32>().ok());
                col = src.get(3).and_then(|m| m.as_str().parse::<u32>().ok());
                raw.push_str(lines[i + 1].raw);
                consumed = 2;
            }
            let frame = make_frame(
                Lang::RustNumbered,
                number,
                symbol,
                file,
                line,
                col,
                raw,
                String::new(),
                ending,
                ws,
            );
            return Some((frame, consumed));
        }
    }

    // .NET senza file: at Classe.Metodo(argomenti)
    if let Some(caps) = DOTNET_NOFILE_RE.captures(content) {
        let symbol = caps.get(1).map(|m| m.as_str().to_string()).unwrap_or_default();
        let frame = make_frame(
            Lang::DotNet,
            None,
            symbol,
            None,
            None,
            None,
            raw1.to_string(),
            String::new(),
            ending,
            ws,
        );
        return Some((frame, 1));
    }

    None
}

fn looks_like_frame(content: &str) -> bool {
    PY_FILE_RE.is_match(content)
        || DOTNET_IN_RE.is_match(content)
        || JS_ARGS_RE.is_match(content)
        || JS_BARE_RE.is_match(content)
        || DOTNET_NOFILE_RE.is_match(content)
}

fn indent_of(s: &str) -> usize {
    s.chars().take_while(|c| *c == ' ' || *c == '\t').count()
}

fn strip_address(s: &str) -> &str {
    if let Some(after) = s.strip_prefix("0x") {
        if let Some(pos) = after.find(" - ") {
            return &after[pos + 3..];
        }
    }
    s
}

#[allow(clippy::too_many_arguments)]
fn make_frame(
    lang: Lang,
    number: Option<usize>,
    symbol: String,
    file: Option<String>,
    line: Option<u32>,
    col: Option<u32>,
    raw: String,
    continuation: String,
    _ending: &str,
    ws: &[String],
) -> Frame {
    let workspace = file
        .as_deref()
        .map(|f| in_workspace(f, ws))
        .unwrap_or(false);
    let std_core = is_std_core(lang, &symbol, file.as_deref());
    Frame { lang, number, symbol, file, line, col, raw, continuation, std_core, workspace }
}

fn normalize_path(path: &str) -> String {
    let mut s = path.trim().replace('\\', "/");
    loop {
        if let Some(rest) = s.strip_prefix("./") {
            s = rest.to_string();
        } else if let Some(rest) = s.strip_prefix(".\\") {
            s = rest.to_string();
        } else {
            break;
        }
    }
    s.to_ascii_lowercase()
}

fn in_workspace(file: &str, ws: &[String]) -> bool {
    if ws.is_empty() {
        return false;
    }
    let f = normalize_path(file);
    ws.iter().any(|w| {
        if w.is_empty() {
            false
        } else {
            let w = w.trim_start_matches('/');
            f == w || f.ends_with(&format!("/{w}"))
        }
    })
}

fn is_std_core(lang: Lang, symbol: &str, file: Option<&str>) -> bool {
    match lang {
        Lang::RustNumbered | Lang::RustAt => {
            let sym = symbol.trim();
            let from_symbol = sym.starts_with("std::")
                || sym.starts_with("core::")
                || sym.starts_with("alloc::")
                || sym.contains("begin_panic_handler")
                || sym == "<unknown>";
            let from_file = file
                .map(|f| {
                    let n = normalize_path(f);
                    n.starts_with("/rustc/")
                        || n.contains("/library/std/")
                        || n.contains("/library/core/")
                        || n.contains("/library/alloc/")
                        || n.contains("/library\\std\\")
                })
                .unwrap_or(false);
            from_symbol || from_file
        }
        _ => false,
    }
}

fn format_kept(f: &Frame) -> String {
    let loc = match (&f.file, f.line) {
        (Some(file), Some(line)) => match f.col {
            Some(col) => format!(" ({file}:{line}:{col})"),
            None => format!(" ({file}:{line})"),
        },
        (Some(file), None) => format!(" ({file})"),
        _ => String::new(),
    };
    match f.lang {
        Lang::RustNumbered => format!(
            "{}: {}{}",
            f.number.map(|n| n.to_string()).unwrap_or_default(),
            f.symbol,
            loc
        ),
        Lang::RustAt | Lang::DotNet | Lang::Python => format!("at {}{}", f.symbol, loc),
        Lang::Js => {
            if f.symbol.is_empty() {
                format!("at{}", loc)
            } else {
                format!("at {}{}", f.symbol, loc)
            }
        }
    }
}

fn reduce_run(frames: &[Frame], nl: &str) -> String {
    let kept: Vec<&Frame> = frames.iter().filter(|f| f.workspace).collect();
    let omitted: Vec<&Frame> = frames.iter().filter(|f| !f.workspace).collect();
    let mut out = String::new();
    if !kept.is_empty() {
        out.push_str("frame del workspace:");
        out.push_str(nl);
        for f in &kept {
            out.push_str(&format_kept(f));
            out.push_str(nl);
            if !f.continuation.is_empty() {
                out.push_str(&f.continuation);
            }
        }
    }
    if !omitted.is_empty() {
        let std_count = omitted.iter().filter(|f| f.std_core).count();
        if std_count == omitted.len() {
            out.push_str(&format!("{} frame di std e core omessi", omitted.len()));
        } else if std_count > 0 {
            out.push_str(&format!(
                "{} frame omessi ({} di std e core)",
                omitted.len(),
                std_count
            ));
        } else {
            out.push_str(&format!("{} frame omessi", omitted.len()));
        }
        out.push_str(nl);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ws(paths: &[&str]) -> Vec<String> {
        paths.iter().map(|p| p.to_string()).collect()
    }

    #[test]
    fn rust_keeps_workspace_frames_and_counts_std_core() {
        let input = "\
stack backtrace:
   0: std::panicking::begin_panic_handler
             at /rustc/abc/library\\std\\src\\panicking.rs:697
   1: core::panicking::panic_fmt
             at /rustc/abc/library\\core\\src\\panicking.rs:80
   2: core::result::unwrap_failed
   3: core::option::Option::unwrap
   4: spritzer::entity::sql::tests::split_plsql_units
             at .\\src\\entity\\sql.rs:2014
   5: spritzer::entity::sql::tests::split_plsql_units::closure$0
             at .\\src\\entity\\sql.rs:1985
   6: core::ops::function::FnOnce::call_once
   7: alloc::vec::Vec::push
note: Some details are omitted, run with `RUST_BACKTRACE=full` for a verbose backtrace.
";
        let c = compress(input, &ws(&["src/entity/sql.rs"]));
        assert!(c.text.contains("frame del workspace:"));
        assert!(c.text.contains("4: spritzer::entity::sql::tests::split_plsql_units"));
        assert!(c.text.contains(".\\src\\entity\\sql.rs:2014"));
        assert!(c.text.contains("5: spritzer::entity::sql::tests::split_plsql_units::closure$0"));
        assert!(c.text.contains(".\\src\\entity\\sql.rs:1985"));
        assert!(c.text.contains("6 frame di std e core omessi"));
        assert!(!c.text.contains("begin_panic_handler"));
        assert!(!c.text.contains("core::result::unwrap_failed"));
        // Le righe non frame restano.
        assert!(c.text.starts_with("stack backtrace:\n"));
        assert!(c.text.contains("note: Some details are omitted"));
        assert_eq!(c.undo_all().as_deref(), Some(input));
    }

    #[test]
    fn rust_msvc_backtrace_with_address_is_parsed() {
        let input = "\
   0:     0x7ff7a1b2c3d4 - std::panicking::begin_panic_handler
             at D:\\a\\_work\\1\\s\\library\\std\\src\\panicking.rs:697
   1:     0x7ff7a1b2c3d5 - spritzer::entity::sql::split
             at C:\\work\\spritzer\\src\\entity\\sql.rs:1946
";
        let c = compress(input, &ws(&["src\\entity\\sql.rs"]));
        assert!(c.text.contains("1: spritzer::entity::sql::split"));
        assert!(c.text.contains("C:\\work\\spritzer\\src\\entity\\sql.rs:1946"));
        assert!(c.text.contains("1 frame di std e core omessi"));
        assert_eq!(c.undo_all().as_deref(), Some(input));
    }

    #[test]
    fn rust_msvc_at_symbol_frames_without_numbers() {
        let input = "\
  at std::panicking::begin_panic_handler
  at D:\\a\\_work\\1\\s\\library\\std\\src\\panicking.rs:697
  at spritzer::entity::sql::split
  at .\\src\\entity\\sql.rs:1946
";
        let c = compress(input, &ws(&["src/entity/sql.rs"]));
        assert!(c.text.contains("at spritzer::entity::sql::split"));
        assert!(c.text.contains(".\\src\\entity\\sql.rs:1946"));
        assert!(c.text.contains("1 frame di std e core omessi"));
        assert_eq!(c.undo_all().as_deref(), Some(input));
    }

    #[test]
    fn dotnet_keeps_workspace_frames_and_summarizes_others() {
        let input = "\
System.NullReferenceException: Object reference not set to an instance of an object.
   at Spritzer.Services.OrderService.CalculateTotal(Order order) in C:\\work\\src\\OrderService.cs:line 42
   at Spritzer.Web.OrdersController.Post(OrderRequest request) in C:\\work\\src\\OrdersController.cs:line 18
   at Microsoft.AspNetCore.Mvc.Infrastructure.ActionMethodExecutor.TaskOfIActionResultExecutor.Execute(IActionResultTypeMapper mapper, ObjectMethodExecutor executor, Object controller, Object[] arguments)
   at lambda_method4(Closure, Object, Object[])
   at Microsoft.AspNetCore.Mvc.Infrastructure.ControllerActionInvoker.<InvokeActionMethodAsync>g__Logged|12_1(ControllerActionInvoker invoker)
";
        let c = compress(input, &ws(&["src/OrderService.cs", "src/OrdersController.cs"]));
        assert!(c.text.contains("Spritzer.Services.OrderService.CalculateTotal"));
        assert!(c.text.contains("C:\\work\\src\\OrderService.cs:42"));
        assert!(c.text.contains("Spritzer.Web.OrdersController.Post"));
        assert!(c.text.contains("3 frame omessi"));
        assert!(!c.text.contains("lambda_method4"));
        assert!(c.text.starts_with("System.NullReferenceException"));
        assert_eq!(c.undo_all().as_deref(), Some(input));
    }

    #[test]
    fn python_keeps_workspace_frames_and_omits_library() {
        let input = "\
Traceback (most recent call last):
  File \"src/app.py\", line 27, in <module>
    main()
  File \"src/app.py\", line 21, in main
    total = calculate(items)
  File \"C:\\Python\\lib\\json.py\", line 5, in dumps
    return encoder.encode(obj)
  File \"src/app.py\", line 14, in calculate
    return total / count
ZeroDivisionError: division by zero
";
        let c = compress(input, &ws(&["src/app.py"]));
        assert!(c.text.contains("at <module> (src/app.py:27)"));
        assert!(c.text.contains("at main (src/app.py:21)"));
        assert!(c.text.contains("at calculate (src/app.py:14)"));
        assert!(c.text.contains("    main()"));
        assert!(c.text.contains("1 frame omessi"));
        assert!(!c.text.contains("json.py"));
        assert!(c.text.contains("ZeroDivisionError: division by zero"));
        assert_eq!(c.undo_all().as_deref(), Some(input));
    }

    #[test]
    fn javascript_keeps_workspace_frames_and_omits_node_modules() {
        let input = "\
TypeError: Cannot read properties of undefined (reading 'id')
    at validate (C:\\work\\src\\app.js:10:5)
    at async Object.<anonymous> (C:\\work\\src\\app.js:22:3)
    at Object.<anonymous> (C:\\work\\node_modules\\pkg\\index.js:3:1)
    at process.processTicksAndRejections (node:internal/process/task_queues:95:5)
";
        let c = compress(input, &ws(&["src/app.js"]));
        assert!(c.text.contains("at validate (C:\\work\\src\\app.js:10:5)"));
        assert!(c.text.contains("at Object.<anonymous> (C:\\work\\src\\app.js:22:3)"));
        assert!(c.text.contains("2 frame omessi"));
        assert!(!c.text.contains("node_modules"));
        assert!(c.text.starts_with("TypeError:"));
        assert_eq!(c.undo_all().as_deref(), Some(input));
    }

    #[test]
    fn no_frames_is_unchanged() {
        let input = "solo un errore\nsenza stack\n";
        let c = compress(input, &ws(&["src/app.js"]));
        assert_eq!(c, super::super::Compressed::unchanged(input));
    }

    #[test]
    fn empty_workspace_omits_all_frames() {
        let input = "    at foo (src/a.js:1:2)\n    at bar (src/b.js:3:4)\n";
        let c = compress(input, &[]);
        assert_eq!(c.text, "2 frame omessi\n");
        assert_eq!(c.undo_all().as_deref(), Some(input));
    }
}
