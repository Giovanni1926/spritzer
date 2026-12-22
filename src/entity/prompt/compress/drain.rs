//! Raggruppamento delle righe di log, sul modello di Drain (#215): le righe che differiscono solo
//! per valori variabili (numeri, id, indirizzi, percorsi, orari, nome di un test) diventano una
//! voce `[xN] …` al posto della prima. Ciò che è uguale in tutte resta scritto; di ciò che cambia
//! si riportano i valori:
//!
//! - fino a [`MAX_LISTED`] diversi, ciascuno con il conteggio: `{200 ×3, 500 ×1}`;
//! - oltre, minimo e massimo se sono numeri (`{11–8012}`), altrimenti quanti sono;
//! - degli orari, il primo e l'ultimo.
//!
//! Le righe uniche restano intere, come quelle con un livello di avviso o d'errore, una posizione
//! `file:riga`, il codice citato dal compilatore e i frame di stack: di queste si raggruppano solo
//! quelle identiche. Un gruppo che peserebbe quanto le sue righe non si forma.
//!
//! La scansione è scritta a mano: il «Dopo» si ricalcola mentre si scrive, anche su log da decine
//! di migliaia di righe.

use super::{lines, split_ending, Change, Compressed, Kind, Recorder};
use regex_lite::Regex;
use std::collections::HashMap;
use std::fmt::Write as _;
use std::ops::Range;
use std::sync::LazyLock;

/// Valori diversi riportati uno per uno.
const MAX_LISTED: usize = 5;

/// Oltre questo numero di gruppi la riduzione è una voce sola (trovare l'occorrenza di ogni
/// voce costa quanto rileggere tutto il testo).
const MAX_ENTRIES: usize = 200;

/// Lettere che possono seguire un numero come unità di misura (`12ms`, `3MiB`, `5bytes`).
const MAX_UNIT: usize = 5;

const LEVELS: [&str; 5] = ["warn", "warning", "error", "fatal", "critical"];

const MONTHS: [&[u8]; 12] =
    [b"Jan", b"Feb", b"Mar", b"Apr", b"May", b"Jun", b"Jul", b"Aug", b"Sep", b"Oct", b"Nov", b"Dec"];

/// Estensioni che fanno di `nome.ext:12` una posizione in un sorgente (e non `host:porta`).
const EXTENSIONS: &[&str] = &[
    "rs", "py", "js", "jsx", "ts", "tsx", "mjs", "cjs", "cs", "java", "kt", "go", "c", "h", "cc",
    "cpp", "hpp", "rb", "php", "swift", "scala", "sql", "pls", "pkb", "pks", "vue", "svelte",
    "html", "css", "scss", "json", "toml", "yaml", "yml", "xml", "md", "ps1", "sh", "zig", "lua",
    "dart", "ex", "exs", "fs", "vb", "gradle", "properties", "conf", "ini", "txt",
];

static TEST_LINE_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(\s*test )(\S+)( \.\.\. (?:ok|ignored(?:, \d+ measured)?))$")
        .expect("regex riga di test")
});

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SlotKind {
    Time,
    Number,
    Id,
    Ip,
    Version,
    Path,
    Name,
}

/// Parte di una riga che può cambiare fra le righe di uno stesso gruppo.
struct Slot {
    range: Range<usize>,
    kind: SlotKind,
}

struct Line<'a> {
    raw: &'a str,
    content: &'a str,
    slots: Vec<Slot>,
    /// Indice del gruppo, per le righe che ne possono far parte.
    group: Option<usize>,
}

/// Riduce il log raggruppando le righe che cambiano solo nei valori.
pub fn compress(text: &str) -> Compressed {
    let mut all: Vec<Line<'_>> = lines(text)
        .into_iter()
        .map(|raw| Line { raw, content: split_ending(raw).0, slots: Vec::new(), group: None })
        .collect();

    let mut keys: HashMap<String, usize> = HashMap::new();
    let mut groups: Vec<Vec<usize>> = Vec::new();
    for i in 0..all.len() {
        let content = all[i].content;
        if content.trim().is_empty() {
            continue;
        }
        let key = if is_protected(content) {
            let next = all.get(i + 1).map_or("", |l| l.content);
            if !groups_when_identical(content, next) {
                continue;
            }
            format!("\u{0}{content}")
        } else {
            all[i].slots = slots(content);
            skeleton(content, &all[i].slots)
        };
        let group = *keys.entry(key).or_insert_with(|| {
            groups.push(Vec::new());
            groups.len() - 1
        });
        groups[group].push(i);
        all[i].group = Some(group);
    }

    // Il riassunto di ogni gruppo che fa risparmiare.
    let summaries: Vec<Option<String>> = groups
        .iter()
        .map(|members| {
            if members.len() < 2 {
                return None;
            }
            let summary = summarize(&all, members);
            let before: usize = members.iter().map(|&i| all[i].raw.chars().count()).sum();
            (summary.chars().count() < before).then_some(summary)
        })
        .collect();

    let accepted = summaries.iter().flatten().count();
    if accepted == 0 {
        return Compressed::unchanged(text);
    }
    // Una voce per gruppo si può annullare da sola solo se le sue righe sono di seguito:
    // altrimenti annullando tornerebbero tutte nel posto della prima.
    let entries = accepted <= MAX_ENTRIES
        && groups.iter().zip(&summaries).all(|(members, summary)| {
            summary.is_none() || members[members.len() - 1] - members[0] + 1 == members.len()
        });

    let mut rec = Recorder::new();
    let mut out = String::with_capacity(text.len());
    for (i, line) in all.iter().enumerate() {
        let group = line.group.and_then(|g| summaries[g].as_ref().map(|s| (g, s)));
        match group {
            None => out.push_str(line.raw),
            Some((g, summary)) if groups[g][0] == i => {
                if entries {
                    let before: String = groups[g].iter().map(|&p| all[p].raw).collect();
                    rec.push(Kind::DrainGroup, before, summary.clone(), &out);
                }
                out.push_str(summary);
            }
            Some(_) => {}
        }
    }
    if entries {
        rec.finish(out)
    } else {
        let change = Change { kind: Kind::DrainGroup, before: text.to_string(), after: out.clone(), nth: 0 };
        Compressed { text: out, changes: vec![change] }
    }
}

/// La riga senza le parti variabili, con il loro tipo al posto del valore.
fn skeleton(content: &str, slots: &[Slot]) -> String {
    let mut key = String::with_capacity(content.len());
    let mut at = 0;
    for slot in slots {
        key.push_str(&content[at..slot.range.start]);
        key.push('\u{1}');
        key.push(char::from(b'a' + slot.kind as u8));
        at = slot.range.end;
    }
    key.push_str(&content[at..]);
    key
}

/// La voce `[xN] …` di un gruppo, con il terminatore della sua prima riga.
fn summarize(all: &[Line<'_>], members: &[usize]) -> String {
    let first = &all[members[0]];
    let mut out = format!("[x{}] ", members.len());
    let mut at = 0;
    for (n, slot) in first.slots.iter().enumerate() {
        out.push_str(&first.content[at..slot.range.start]);
        at = slot.range.end;
        let values = members.iter().map(|&i| &all[i].content[all[i].slots[n].range.clone()]);
        write_values(&mut out, slot.kind, values);
    }
    out.push_str(&first.content[at..]);
    out.push_str(split_ending(first.raw).1);
    out
}

fn write_values<'a>(out: &mut String, kind: SlotKind, values: impl Iterator<Item = &'a str>) {
    // Valori diversi nell'ordine in cui compaiono, con il conteggio.
    let mut seen: HashMap<&str, usize> = HashMap::new();
    let mut distinct: Vec<(&str, usize)> = Vec::new();
    let mut last = "";
    for value in values {
        last = value;
        let at = *seen.entry(value).or_insert_with(|| {
            distinct.push((value, 0));
            distinct.len() - 1
        });
        distinct[at].1 += 1;
    }
    if let [(value, _)] = distinct.as_slice() {
        out.push_str(value);
        return;
    }
    out.push('{');
    if kind == SlotKind::Time {
        let _ = write!(out, "{} → {last}", distinct[0].0);
    } else if distinct.len() <= MAX_LISTED {
        for (n, (value, count)) in distinct.iter().enumerate() {
            let sep = if n == 0 { "" } else { ", " };
            let _ = write!(out, "{sep}{value} ×{count}");
        }
    } else if kind == SlotKind::Number {
        let number = |v: &str| v.parse::<f64>().unwrap_or(0.0);
        let by_value = |a: &&(&str, usize), b: &&(&str, usize)| number(a.0).total_cmp(&number(b.0));
        let min = distinct.iter().min_by(by_value).map_or("", |v| v.0);
        let max = distinct.iter().max_by(by_value).map_or("", |v| v.0);
        let _ = write!(out, "{min}–{max}");
    } else {
        let _ = write!(out, "{} valori diversi", distinct.len());
    }
    out.push('}');
}

/// Vero per le righe da non mascherare: avvisi, errori, posizioni nel codice, messaggi di panic,
/// riepiloghi, codice citato dal compilatore e frame di stack.
pub fn is_protected(content: &str) -> bool {
    let t = content.trim_start();
    // Un test riuscito non è un avviso, qualunque sia il suo nome.
    if t.is_empty() || (t.starts_with("test ") && TEST_LINE_RE.is_match(content)) {
        return false;
    }
    is_structural(content)
        || has_level(t)
        || has_position(t)
        || t.contains("FAILED")
        || t.contains("panicked at")
        || t.starts_with("thread '")
        || t.starts_with("error")
        || t.starts_with("Error")
        || t.starts_with("failures:")
        || t.starts_with("---- ")
        || t.contains(" stdout ----")
        || t.starts_with("test result:")
        || t.starts_with("stack backtrace:")
        || t.starts_with("note:")
        || t.starts_with("help:")
        || t.starts_with("left:")
        || t.starts_with("right:")
        || t.starts_with("assertion")
        || t.starts_with("Traceback")
        || t.contains("Exception")
        || t.starts_with("Caused by:")
}

/// Righe il cui senso dipende da quelle vicine: non si raggruppano nemmeno se identiche.
fn is_structural(content: &str) -> bool {
    let t = content.trim_start();
    let indented = t.len() < content.len();
    let after_digits = t.trim_start_matches(|c: char| c.is_ascii_digit());
    let numbered = after_digits.len() < t.len();
    // `120 | codice`, `   |`, `^^^^`, `--> file`, `= note: …`
    (numbered && (after_digits.trim_start() == "|" || after_digits.trim_start().starts_with("| ")))
        || (indented && (t == "|" || t.starts_with("| ")))
        || t.starts_with('^')
        || t.starts_with("~~")
        || t.starts_with("-->")
        || t.starts_with("::: ")
        || t.starts_with("= note")
        || t.starts_with("= help")
        // Frame di stack.
        || (numbered && after_digits.strip_prefix(':').is_some_and(|r| r.starts_with([' ', '\t'])))
        || t.starts_with("at ")
        || t.starts_with("File \"")
}

/// Vero per le righe protette che, se identiche, diventano una voce con il conteggio: avvisi,
/// errori e posizioni che stanno da sole (non l'intestazione di un blocco che continua sotto).
fn groups_when_identical(content: &str, next: &str) -> bool {
    let t = content.trim_start();
    !is_structural(content)
        && (has_level(t) || has_position(t))
        && !(next.starts_with([' ', '\t']) || is_structural(next))
}

fn is_word(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

/// Vero se la riga porta un livello di avviso o d'errore (`WARN`, `[error]`, `level=warn`), non
/// un nome di modulo o di file (`app::error`, `src/error.rs`).
fn has_level(t: &str) -> bool {
    let b = t.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if !is_word(b[i]) {
            i += 1;
            continue;
        }
        let start = i;
        while i < b.len() && is_word(b[i]) {
            i += 1;
        }
        if LEVELS.iter().any(|l| l.as_bytes().eq_ignore_ascii_case(&b[start..i])) {
            let before = &b[..start];
            let after = &b[i..];
            let in_name = before.ends_with(b"/")
                || before.ends_with(b"\\")
                || before.ends_with(b"::")
                || before.ends_with(b".")
                || after.starts_with(b"::")
                || after.starts_with(b"/")
                || after.starts_with(b"\\")
                || (after.starts_with(b".") && after.get(1).is_some_and(u8::is_ascii_alphanumeric));
            if !in_name {
                return true;
            }
        }
    }
    false
}

/// Vero se la riga indica un punto di un sorgente: `file.rs:12`, `File.cs:line 12`, `a.ts(3,5)`.
fn has_position(t: &str) -> bool {
    let b = t.as_bytes();
    let digit = |i: usize| b.get(i).is_some_and(u8::is_ascii_digit);
    for (dot, _) in t.match_indices('.') {
        if dot == 0 || !is_word(b[dot - 1]) {
            continue;
        }
        let mut end = dot + 1;
        while end < b.len() && b[end].is_ascii_alphanumeric() {
            end += 1;
        }
        if !EXTENSIONS.iter().any(|e| e.as_bytes().eq_ignore_ascii_case(&b[dot + 1..end])) {
            continue;
        }
        let rest = &b[end..];
        let found = (rest.starts_with(b":") && digit(end + 1))
            || (rest.starts_with(b":line ") && digit(end + 6))
            || (rest.starts_with(b"(") && digit(end + 1) && {
                let comma = end + 1 + b[end + 1..].iter().take_while(|c| c.is_ascii_digit()).count();
                b.get(comma) == Some(&b',') && digit(comma + 1)
            });
        if found {
            return true;
        }
    }
    false
}

/// Le parti variabili di una riga, in ordine e senza sovrapposizioni.
fn slots(content: &str) -> Vec<Slot> {
    let mut out = Vec::new();
    if content.trim_start().starts_with("test ")
        && let Some(name) = TEST_LINE_RE.captures(content).and_then(|c| c.get(2))
    {
        out.push(Slot { range: name.range(), kind: SlotKind::Name });
        return out;
    }
    let b = content.as_bytes();
    let chunk = |c: u8| is_word(c) || matches!(c, b'.' | b'-' | b'/' | b'\\');
    let mut i = 0;
    while i < b.len() {
        if b[i].is_ascii_alphanumeric()
            && (i == 0 || !is_word(b[i - 1]))
            && let Some(end) = time_at(b, i)
        {
            out.push(Slot { range: i..end, kind: SlotKind::Time });
            i = end;
            continue;
        }
        if !chunk(b[i]) {
            i += 1;
            continue;
        }
        let mut end = i;
        // `C:\…`
        if b[i].is_ascii_alphabetic() && b.get(i + 1) == Some(&b':') && matches!(b.get(i + 2), Some(b'/' | b'\\')) {
            end = i + 2;
        }
        while end < b.len() && chunk(b[end]) {
            end += 1;
        }
        if is_path(&b[i..end]) {
            while matches!(b[end - 1], b'.' | b'-') {
                end -= 1;
            }
            out.push(Slot { range: i..end, kind: SlotKind::Path });
        } else {
            // Attaccato a una lettera accentata, il primo tratto è parte della parola.
            let glued = content[..i].chars().next_back().is_some_and(|c| !c.is_ascii() && c.is_alphabetic());
            let mut from = i;
            while glued && from < end && is_word(b[from]) {
                from += 1;
            }
            values_in(b, from, end, &mut out);
        }
        i = end;
    }
    out
}

/// Un percorso ha almeno una lettera (`50/50` non lo è) e un separatore fra due nomi.
fn is_path(chunk: &[u8]) -> bool {
    let separator = |c: u8| matches!(c, b'/' | b'\\');
    chunk.iter().any(u8::is_ascii_alphabetic)
        && chunk.windows(3).any(|w| !separator(w[0]) && separator(w[1]) && !separator(w[2]))
}

/// Id, indirizzi e numeri in `b[from..to]`; le cifre dentro un identificatore (`i32`, `utf8`)
/// restano.
fn values_in(b: &[u8], from: usize, to: usize, out: &mut Vec<Slot>) {
    let word_end = |mut i: usize| {
        while i < to && is_word(b[i]) {
            i += 1;
        }
        i
    };
    let digits_end = |mut i: usize| {
        while i < to && b[i].is_ascii_digit() {
            i += 1;
        }
        i
    };
    let mut i = from;
    while i < to {
        if !is_word(b[i]) {
            i += 1;
            continue;
        }
        if i + 36 <= to && is_uuid(&b[i..i + 36]) && word_end(i + 36) == i + 36 {
            out.push(Slot { range: i..i + 36, kind: SlotKind::Id });
            i += 36;
            continue;
        }
        let end = word_end(i);
        // `v1.2.3`: la versione comincia dopo la `v`.
        if b[i] == b'v' && i + 1 < end && digits_end(i + 1) == end && end < to && b[end] == b'.' {
            i += 1;
            continue;
        }
        if is_hex_id(&b[i..end]) {
            out.push(Slot { range: i..end, kind: SlotKind::Id });
            i = end;
        } else if b[i].is_ascii_digit() {
            let mut number = digits_end(i);
            let mut parts = 1;
            while number + 1 < to && b[number] == b'.' && b[number + 1].is_ascii_digit() {
                number = digits_end(number + 1);
                parts += 1;
            }
            let tail = word_end(number);
            let unit = &b[number..tail];
            if unit.len() <= MAX_UNIT && unit.iter().all(u8::is_ascii_alphabetic) {
                let kind = match parts {
                    1 | 2 => SlotKind::Number,
                    4 => SlotKind::Ip,
                    _ => SlotKind::Version,
                };
                out.push(Slot { range: i..number, kind });
            }
            i = tail;
        } else {
            i = end;
        }
    }
}

fn is_uuid(s: &[u8]) -> bool {
    s.iter().enumerate().all(|(i, c)| match i {
        8 | 13 | 18 | 23 => *c == b'-',
        _ => c.is_ascii_hexdigit(),
    })
}

/// `0x…` o almeno 8 cifre esadecimali con dentro sia lettere sia cifre.
fn is_hex_id(word: &[u8]) -> bool {
    let (prefixed, hex) = match word.strip_prefix(b"0x") {
        Some(rest) => (true, rest),
        None => (false, word),
    };
    !hex.is_empty()
        && hex.iter().all(u8::is_ascii_hexdigit)
        && (prefixed
            || (hex.len() >= 8 && hex.iter().any(u8::is_ascii_digit) && hex.iter().any(u8::is_ascii_alphabetic)))
}

/// Se in `b[at..]` comincia una data o un orario, dove finisce.
fn time_at(b: &[u8], at: usize) -> Option<usize> {
    // `#` è una cifra, ogni altro byte vale se stesso.
    let fits = |i: usize, pattern: &[u8]| {
        b.get(i..i + pattern.len()).is_some_and(|s| {
            s.iter().zip(pattern).all(|(c, p)| if *p == b'#' { c.is_ascii_digit() } else { c == p })
        })
    };
    let zone = |i: usize| match b.get(i) {
        Some(b'Z') => i + 1,
        Some(b'+' | b'-') if fits(i + 1, b"##:##") => i + 6,
        Some(b'+' | b'-') if fits(i + 1, b"####") => i + 5,
        _ => i,
    };
    let clock = |i: usize| {
        let mut end = if fits(i, b"##:##:##") {
            i + 8
        } else if fits(i, b"#:##:##") {
            i + 7
        } else {
            return None;
        };
        if matches!(b.get(end), Some(b'.' | b',')) && fits(end + 1, b"#") {
            end += 1;
            while fits(end, b"#") {
                end += 1;
            }
        }
        Some(zone(end))
    };
    let month = |i: usize| b.get(i..i + 3).is_some_and(|m| MONTHS.contains(&m));

    let end = if fits(at, b"####-##-##") || fits(at, b"####/##/##") {
        let day = at + 10;
        matches!(b.get(day), Some(b'T' | b' ')).then(|| clock(day + 1)).flatten().unwrap_or(day)
    } else if fits(at, b"##/") && month(at + 3) && fits(at + 6, b"/####:") {
        // `22/Dec/2026:10:00:00 +0100`
        let end = clock(at + 12)?;
        if b.get(end) == Some(&b' ') { zone(end + 1) } else { end }
    } else if month(at) {
        // `Dec  2 10:00:00`
        let mut i = at + 3;
        while b.get(i) == Some(&b' ') {
            i += 1;
        }
        let day = i;
        while fits(i, b"#") {
            i += 1;
        }
        if day == at + 3 || !(1..=2).contains(&(i - day)) || b.get(i) != Some(&b' ') {
            return None;
        }
        clock(i + 1)?
    } else {
        clock(at)?
    };
    (!fits(end, b"#")).then_some(end)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Riduce e controlla che annullando torni l'originale.
    fn reduced(input: &str) -> String {
        let c = compress(input);
        assert_eq!(c.undo_all().as_deref(), Some(input));
        c.text
    }

    fn requests() -> String {
        [(1, 200, 12), (2, 200, 15), (3, 500, 8012), (4, 200, 11)]
            .iter()
            .map(|(s, status, ms)| {
                format!("2026-12-22T10:00:0{s}Z INFO request GET /api/orders status={status} in {ms}ms\n")
            })
            .collect()
    }

    #[test]
    fn group_reports_values_counts_and_first_and_last_time() {
        assert_eq!(
            reduced(&requests()),
            "[x4] {2026-12-22T10:00:01Z → 2026-12-22T10:00:04Z} INFO request GET /api/orders status={200 ×3, 500 ×1} in {12 ×1, 15 ×1, 8012 ×1, 11 ×1}ms\n"
        );
    }

    #[test]
    fn many_values_become_a_range_or_a_count() {
        let input: String = (1..=8)
            .map(|i| format!("worker {} finished job /tmp/jobs/{i}.bin in {}ms\n", i % 2, i * 100))
            .collect();
        assert_eq!(
            reduced(&input),
            "[x8] worker {1 ×4, 0 ×4} finished job {8 valori diversi} in {100–800}ms\n"
        );
    }

    #[test]
    fn unique_lines_stay_whole() {
        let input = "Listening on 127.0.0.1:8080 after 340ms\nLoaded 12 plugins from C:\\app\\plugins\n";
        let c = compress(input);
        assert_eq!(c.text, input);
        assert!(!c.changed());
        assert_eq!(compress(""), Compressed::unchanged(""));
    }

    #[test]
    fn warnings_errors_positions_and_compiler_lines_stay_whole() {
        for line in [
            "WARN pool exhausted: 50/50 connections, waited 30000ms",
            "2026-12-22 10:00:00 [error] upstream timed out",
            "time=1 level=warn msg=slow",
            "{\"level\":\"Fatal\",\"code\":7}",
            "CRITICAL: disk 98% full",
            "  --> src/entity/sql.rs:120:9",
            "120 |     let x: i32 = y;",
            "    |                  ^^^^",
            "Program.cs:line 42",
            "src/app.ts(3,5): unused",
        ] {
            assert!(is_protected(line), "{line}");
        }
        for line in ["connected to db.example.com:5432", "test app::error::retries ... ok", "compiled src/error.rs"] {
            assert!(!is_protected(line), "{line}");
        }
        let input = "WARN pool exhausted: 50/50 connections, waited 30000ms\nWARN pool exhausted: 50/50 connections, waited 30001ms\n  --> src/entity/sql.rs:120:9\n    |\n    |\n    |\n";
        assert_eq!(reduced(input), input);
    }

    #[test]
    fn identical_warnings_are_counted_but_block_headers_are_not() {
        let input = "WARN retry queue full\n".repeat(3);
        assert_eq!(reduced(&input), "[x3] WARN retry queue full\n");
        let blocks = "warning: unused variable\n  --> src/a.rs:1:5\nwarning: unused variable\n  --> src/a.rs:9:5\n";
        assert_eq!(reduced(blocks), blocks);
    }

    #[test]
    fn digits_inside_identifiers_are_not_masked() {
        let found = |line: &str| -> Vec<String> {
            slots(line).iter().map(|s| line[s.range.clone()].to_string()).collect()
        };
        assert!(found("cast i32 to utf8 in worker_3 job1008").is_empty());
        assert_eq!(found("db-42 took 0.5s, 12 rows, 50/50"), ["42", "0.5", "12", "50", "50"]);
        assert_eq!(
            found("550e8400-e29b-41d4-a716-446655440000 from 10.0.0.7 v1.2.3 at 0x1F 3fa9c1e2"),
            ["550e8400-e29b-41d4-a716-446655440000", "10.0.0.7", "1.2.3", "0x1F", "3fa9c1e2"]
        );
        assert_eq!(
            found("Dec  2 10:00:00 - 22/Dec/2026:10:00:00 +0100 - 10:00:00,123"),
            ["Dec  2 10:00:00", "22/Dec/2026:10:00:00 +0100", "10:00:00,123"]
        );
        let input = "parsed field as i32 in 4ms\nparsed field as i32 in 9ms\n";
        assert_eq!(reduced(input), "[x2] parsed field as i32 in {4 ×1, 9 ×1}ms\n");
    }

    #[test]
    fn group_stays_at_its_first_line_and_interleaved_lines_undo_exactly() {
        let input = "request number 1 served to client\nstarting the cleanup task now\nrequest number 2 served to client\n";
        assert_eq!(
            reduced(input),
            "[x2] request number {1 ×1, 2 ×1} served to client\nstarting the cleanup task now\n"
        );
    }

    #[test]
    fn group_heavier_than_its_lines_is_not_formed() {
        let input = "a 1\na 2\n";
        assert_eq!(compress(input), Compressed::unchanged(input));
    }

    #[test]
    fn crlf_log_round_trip() {
        let input = "test a::one_long_test_name ... ok\r\ntest b::two_long_test_name ... ok\r\ntest c::x ... ok\r\ntest d::y ... ok\r\ntest e::z ... ok\r\ntest f::w ... ok\r\n";
        assert_eq!(reduced(input), "[x6] test {6 valori diversi} ... ok\r\n");
    }

    #[test]
    fn many_groups_become_a_single_entry() {
        let input: String = (0..MAX_ENTRIES + 1)
            .map(|i| format!("the step called part_{i} ended in 1ms\n").repeat(2))
            .collect();
        let c = compress(&input);
        assert_eq!(c.changes.len(), 1);
        assert_eq!(c.undo_all().as_deref(), Some(input.as_str()));
    }
}
