//! Drain semplificato per i log: maschera numeri, id e percorsi, raggruppa le righe uguali in
//! `[xN] modello` e lascia intere le righe d'errore e i frame di stack trace.
//!
//! I segnaposto sono `<N>`, `<ID>`, `<IP>`, `<PERCORSO>` e, per la riga dei test di cargo,
//! `<NOME>`. Le righe ripetute diventano una sola voce `[xN] modello`; annullandola tornano le
//! righe originali byte per byte.

use super::{lines, split_ending, Kind, Recorder};
use regex_lite::Regex;
use std::collections::HashMap;
use std::sync::LazyLock;

static TEST_LINE_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(\s*test )(\S+)( \.\.\. (?:ok|ignored(?:, \d+ measured)?))$")
        .expect("regex riga di test")
});
static UUID_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\b[0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{12}\b")
        .expect("regex UUID")
});
static IP_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\b(?:\d{1,3}\.){3}\d{1,3}\b").expect("regex IP"));
static PATH_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?:(?:[A-Za-z]:)?[\\/]|\.{1,2}[\\/])?(?:[A-Za-z0-9_.-]+[\\/])+[A-Za-z0-9_.-]+")
        .expect("regex percorso")
});
static NUM_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\d+").expect("regex numero"));
static HEX_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\b(?:0x)?[0-9a-fA-F]{8,}\b").expect("regex id esadecimale"));
static FRAME_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\s*\d+:\s").expect("regex frame rust"));
/// Livello di log d'errore dentro una riga (es. `2026-12-22T10:00:08Z ERROR worker ...`).
static LOG_ERROR_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\b(?:ERROR|FATAL|CRITICAL)\b").expect("regex livello errore")
});

/// Riduce il log: maschera le parti variabili e raggruppa le righe con lo stesso modello.
pub fn compress(text: &str) -> super::Compressed {
    let raw = lines(text);
    if raw.is_empty() {
        return super::Compressed::unchanged(text);
    }
    struct Info<'a> {
        raw: &'a str,
        content: &'a str,
        ending: &'a str,
        template: Option<String>,
    }
    let infos: Vec<Info<'_>> = raw
        .iter()
        .map(|line| {
            let (content, ending) = split_ending(line);
            let protected = is_protected(content);
            let template = if protected || content.trim().is_empty() {
                None
            } else {
                Some(template_of(content))
            };
            Info { raw: line, content, ending, template }
        })
        .collect();

    let mut groups: HashMap<String, Vec<usize>> = HashMap::new();
    for (i, info) in infos.iter().enumerate() {
        if let Some(t) = &info.template {
            groups.entry(t.clone()).or_default().push(i);
        }
    }

    let mut rec = Recorder::new();
    let mut out = String::with_capacity(text.len());
    for (i, info) in infos.iter().enumerate() {
        if let Some(template) = &info.template {
            if let Some(positions) = groups.get(template) {
                if positions.len() >= 2 {
                    if positions[0] != i {
                        continue;
                    }
                    let mut before = String::new();
                    for &p in positions {
                        before.push_str(infos[p].raw);
                    }
                    let after = format!("[x{}] {}{}", positions.len(), template, info.ending);
                    rec.push(Kind::DrainGroup, before, after.clone(), &out);
                    out.push_str(&after);
                    continue;
                }
            }
            let after = format!("{template}{}", info.ending);
            if template != info.content {
                rec.push(Kind::DrainMask, info.raw.to_string(), after.clone(), &out);
                out.push_str(&after);
            } else {
                out.push_str(info.raw);
            }
        } else {
            out.push_str(info.raw);
        }
    }
    rec.finish(out)
}

/// Modello di una riga di log: le parti variabili diventano segnaposto.
pub fn template_of(content: &str) -> String {
    if let Some(caps) = TEST_LINE_RE.captures(content) {
        let prefix = caps.get(1).map(|m| m.as_str()).unwrap_or("");
        let suffix = caps.get(3).map(|m| m.as_str()).unwrap_or("");
        return format!("{prefix}<NOME>{suffix}");
    }
    let mut s = content.to_string();
    s = UUID_RE.replace_all(&s, "<ID>").into_owned();
    s = IP_RE.replace_all(&s, "<IP>").into_owned();
    s = PATH_RE.replace_all(&s, "<PERCORSO>").into_owned();
    s = HEX_RE.replace_all(&s, "<ID>").into_owned();
    s = NUM_RE.replace_all(&s, "<N>").into_owned();
    s
}

/// Vero per le righe da tenere intere: errori, messaggi di panic, riepiloghi e frame di stack.
pub fn is_protected(content: &str) -> bool {
    let t = content.trim_start();
    if t.is_empty() {
        return false;
    }
    t.contains("FAILED")
        || t.contains("panicked at")
        || t.starts_with("thread '")
        || t.starts_with("error")
        || t.starts_with("Error")
        || t.starts_with("warning:")
        || t.starts_with("failures:")
        || t.starts_with("---- ")
        || t.contains(" stdout ----")
        || t.starts_with("test result:")
        || t.starts_with("stack backtrace:")
        || t.starts_with("note:")
        || t.starts_with("left:")
        || t.starts_with("right:")
        || t.starts_with("assertion")
        || t.starts_with("at ")
        || t.starts_with("Traceback")
        || t.starts_with("File \"")
        || t.contains("Exception")
        || t.starts_with("Caused by:")
        || LOG_ERROR_RE.is_match(t)
        || FRAME_RE.is_match(t)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn masks_numbers_ids_paths_and_ips() {
        let input = "request id 550e8400-e29b-41d4-a716-446655440000 from 10.0.0.7 to db-42 at src\\entity\\sql.rs:2014\n";
        let c = compress(input);
        assert_eq!(
            c.text,
            "request id <ID> from <IP> to db-<N> at <PERCORSO>:<N>\n"
        );
        assert!(c.changes.iter().any(|ch| ch.kind == Kind::DrainMask));
        assert_eq!(c.undo_all().as_deref(), Some(input));
    }

    #[test]
    fn groups_repeated_lines_with_template() {
        let input = "test a::one ... ok\ntest b::two ... ok\ntest c::three ... ok\n";
        let c = compress(input);
        assert_eq!(c.text, "[x3] test <NOME> ... ok\n");
        assert_eq!(c.changes.len(), 1);
        let change = &c.changes[0];
        assert_eq!(change.kind, Kind::DrainGroup);
        assert_eq!(change.before, input);
        assert_eq!(change.after, "[x3] test <NOME> ... ok\n");
        assert_eq!(c.undo_all().as_deref(), Some(input));
    }

    #[test]
    fn keeps_error_lines_intact() {
        let input = "test entity::sql::tests::split_plsql_units ... FAILED\nthread 'entity::sql::tests::split_plsql_units' panicked at src\\entity\\sql.rs:2014:9:\nassertion `left == right` failed\n  left: 3\n right: 2\ntest result: FAILED. 38 passed; 1 failed\n";
        let c = compress(input);
        assert_eq!(c.text, input);
        assert!(!c.changed());
    }

    #[test]
    fn keeps_log_error_lines_intact() {
        let error_line =
            "2026-12-22T10:00:08Z ERROR worker 24 failed job 1008: connection refused (os error 10061)\n";
        let c = compress(error_line);
        assert_eq!(c.text, error_line);
        assert!(!c.changed());

        let input = "2026-12-22T10:00:01Z INFO worker 1 started job 1001\n2026-12-22T10:00:02Z INFO worker 2 started job 1002\n2026-12-22T10:00:08Z ERROR worker 24 failed job 1008: connection refused (os error 10061)\n";
        let c = compress(input);
        assert_eq!(
            c.text,
            "[x2] <N>-<N>-<N>T<N>:<N>:<N>Z INFO worker <N> started job <N>\n2026-12-22T10:00:08Z ERROR worker 24 failed job 1008: connection refused (os error 10061)\n"
        );
        assert!(c.text.contains(error_line.trim_end()));
        assert_eq!(c.undo_all().as_deref(), Some(input));
    }

    #[test]
    fn different_lines_sharing_a_template_are_grouped() {
        let input = "connection to 10.0.0.1:80 refused\nconnection to 10.0.0.2:80 refused\nconnection to 10.0.0.3:80 refused\nother line\n";
        let c = compress(input);
        assert_eq!(
            c.text,
            "[x3] connection to <IP>:<N> refused\nother line\n"
        );
        assert_eq!(c.undo_all().as_deref(), Some(input));
    }

    #[test]
    fn crlf_log_round_trip() {
        let input = "test a::x ... ok\r\ntest b::y ... ok\r\n";
        let c = compress(input);
        assert_eq!(c.text, "[x2] test <NOME> ... ok\r\n");
        assert_eq!(c.undo_all().as_deref(), Some(input));
    }

    #[test]
    fn template_does_not_touch_non_test_identifiers() {
        let line = "Compiling spritzer v0.2.1 (C:\\work\\spritzer)";
        assert_eq!(
            template_of(line),
            "Compiling spritzer v<N>.<N>.<N> (<PERCORSO>)"
        );
    }
}
