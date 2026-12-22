//! Riduzione di una griglia di risultati (tabella ASCII, Markdown o TSV): tiene l'intestazione,
//! le prime righe, il conteggio delle righe totali e di quelle omesse e le statistiche per
//! colonna calcolate su tutte le righe.

use super::{lines, split_ending, Change, Compressed, Kind};
use crate::entity::tokens::{estimate, TextKind};
use std::cmp::Ordering;
use std::collections::HashMap;

/// Righe di dati da tenere prima del conteggio.
pub const MAX_ROWS: usize = 5;

/// Fino a quanti valori diversi una colonna mostra i conteggi di ognuno.
pub const MAX_COUNTED_VALUES: usize = 5;

/// Riduce la griglia; se ha poche righe, se non riconosce il formato o se il risultato non pesa
/// meno dell'originale lascia il testo com'era.
pub fn compress(text: &str) -> Compressed {
    let Some((header, rows, format)) = parse_grid(text) else {
        return Compressed::unchanged(text);
    };
    if rows.len() <= MAX_ROWS {
        return Compressed::unchanged(text);
    }
    let total = rows.len();
    let kept = MAX_ROWS;
    let omitted = total - kept;
    let nl = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let mut out_lines: Vec<&str> = Vec::with_capacity(kept + 2);
    out_lines.push(header);
    for row in rows.iter().take(kept) {
        out_lines.push(row);
    }
    let summary = format!("... {total} righe in totale, {omitted} omesse");
    let mut out = out_lines.join(nl);
    if !out.is_empty() {
        out.push_str(nl);
    }
    out.push_str(&summary);
    out.push_str(nl);
    out.push_str("Statistiche su tutte le righe:");
    for line in column_stats(header, &rows, format) {
        out.push_str(nl);
        out.push_str(&line);
    }
    if text.ends_with('\n') {
        out.push_str(nl);
    }
    if estimate(&out, TextKind::Output) >= estimate(text, TextKind::Output) {
        return Compressed::unchanged(text);
    }
    Compressed {
        text: out.clone(),
        changes: vec![Change { kind: Kind::Grid, before: text.to_string(), after: out, nth: 0 }],
    }
}

/// Come sono separate le celle.
#[derive(Clone, Copy)]
enum Format {
    Pipe,
    Tsv,
}

/// Intestazione, righe di dati (senza righe di bordo) e formato.
fn parse_grid(text: &str) -> Option<(&str, Vec<&str>, Format)> {
    let raw = lines(text);
    if raw.is_empty() {
        return None;
    }
    let contents: Vec<(&str, &str)> = raw
        .iter()
        .map(|line| {
            let (content, _) = split_ending(line);
            (*line, content)
        })
        .collect();
    let non_empty: Vec<&str> = contents
        .iter()
        .filter(|(_, c)| !c.trim().is_empty())
        .map(|(raw, _)| *raw)
        .collect();
    if non_empty.len() < 2 {
        return None;
    }

    // Tabella con pipe: ogni riga non vuota è `| ... |`, un bordo `+---+` o un separatore.
    let all_pipe_or_border = contents.iter().all(|(_, c)| {
        let t = c.trim();
        t.is_empty()
            || t.starts_with('|')
            || (t.starts_with('+') && t.ends_with('+') && is_rule(t))
    });
    if all_pipe_or_border {
        let mut table: Vec<&str> = Vec::new();
        for ra in &non_empty {
            let (content, _) = split_ending(ra);
            let t = content.trim();
            if is_rule(t) {
                continue;
            }
            if t.starts_with('|') {
                table.push(*ra);
            } else {
                return None;
            }
        }
        if table.len() < 2 {
            return None;
        }
        let header = split_ending(table[0]).0;
        let rows: Vec<&str> = table[1..].iter().map(|l| split_ending(l).0).collect();
        return Some((header, rows, Format::Pipe));
    }

    // TSV: almeno due colonne e stesso numero di colonne in tutte le righe non vuote. Una riga di
    // sole tabulazioni è una riga di valori vuoti e conta.
    let non_empty: Vec<&str> = contents
        .iter()
        .filter(|(_, c)| !c.trim_matches(' ').is_empty())
        .map(|(raw, _)| *raw)
        .collect();
    let tabs: Vec<usize> = non_empty
        .iter()
        .map(|ra| split_ending(ra).0.matches('\t').count())
        .collect();
    let cols = tabs[0];
    if cols == 0 || tabs.iter().any(|&t| t != cols) {
        return None;
    }
    let header = split_ending(non_empty[0]).0;
    let rows: Vec<&str> = non_empty[1..].iter().map(|l| split_ending(l).0).collect();
    Some((header, rows, Format::Tsv))
}

/// Celle di una riga, senza spazi attorno. Nelle tabelle con pipe `\|` non separa.
fn cells(line: &str, format: Format) -> Vec<&str> {
    match format {
        Format::Tsv => line.split('\t').map(str::trim).collect(),
        Format::Pipe => {
            let t = line.trim();
            let t = t.strip_prefix('|').unwrap_or(t);
            let t = if t.ends_with("\\|") { t } else { t.strip_suffix('|').unwrap_or(t) };
            let mut out = Vec::new();
            let (mut start, mut previous) = (0, ' ');
            for (i, c) in t.char_indices() {
                if c == '|' && previous != '\\' {
                    out.push(t[start..i].trim());
                    start = i + 1;
                }
                previous = c;
            }
            out.push(t[start..].trim());
            out
        }
    }
}

fn is_null(cell: &str) -> bool {
    cell.is_empty() || cell.eq_ignore_ascii_case("null") || cell.eq_ignore_ascii_case("(null)")
}

/// Una riga di statistiche per ogni colonna dell'intestazione. A una riga più corta mancano celle,
/// che valgono null; quelle in più rispetto all'intestazione si ignorano.
fn column_stats(header: &str, rows: &[&str], format: Format) -> Vec<String> {
    let names = cells(header, format);
    let rows: Vec<Vec<&str>> = rows.iter().map(|row| cells(row, format)).collect();
    names
        .iter()
        .enumerate()
        .map(|(column, name)| {
            let values = rows.iter().map(|row| row.get(column).copied().unwrap_or(""));
            let stats = describe(values);
            if name.is_empty() {
                format!("colonna {}: {stats}", column + 1)
            } else {
                format!("{name}: {stats}")
            }
        })
        .collect()
}

/// Con pochi valori diversi i conteggi (dal più frequente), altrimenti il numero dei distinti con
/// minimo e massimo se sono tutti numeri o tutti date ISO; in coda i null, se ce ne sono.
fn describe<'a>(values: impl Iterator<Item = &'a str>) -> String {
    let mut nulls = 0usize;
    let mut distinct: Vec<(&str, usize)> = Vec::new();
    let mut index: HashMap<&str, usize> = HashMap::new();
    for value in values {
        if is_null(value) {
            nulls += 1;
            continue;
        }
        let at = *index.entry(value).or_insert_with(|| {
            distinct.push((value, 0));
            distinct.len() - 1
        });
        distinct[at].1 += 1;
    }
    let mut parts: Vec<String> = Vec::new();
    if distinct.len() <= MAX_COUNTED_VALUES {
        // Ordinamento stabile: a parità di conteggio resta l'ordine di comparsa.
        distinct.sort_by(|a, b| b.1.cmp(&a.1));
        parts.extend(distinct.iter().map(|(value, count)| format!("{value} ×{count}")));
    } else {
        parts.push(format!("{} distinti", distinct.len()));
        let all: Vec<&str> = distinct.iter().map(|(value, _)| *value).collect();
        if let Some((min, max)) = number_range(&all).or_else(|| date_range(&all)) {
            parts.push(format!("min {min}, max {max}"));
        }
    }
    if nulls > 0 {
        parts.push(format!("null {nulls}"));
    }
    parts.join(", ")
}

/// Numero in notazione con il punto decimale; gli interi restano esatti.
#[derive(Clone, Copy)]
struct Number {
    integer: Option<i128>,
    float: f64,
}

impl Number {
    fn parse(value: &str) -> Option<Self> {
        // Esclude `inf`, `nan` e simili, che `f64` accetterebbe.
        if !value.bytes().all(|b| b.is_ascii_digit() || matches!(b, b'+' | b'-' | b'.' | b'e' | b'E')) {
            return None;
        }
        let float: f64 = value.parse().ok().filter(|f: &f64| f.is_finite())?;
        Some(Self { integer: value.parse().ok(), float })
    }

    fn compare(self, other: Self) -> Ordering {
        match (self.integer, other.integer) {
            (Some(a), Some(b)) => a.cmp(&b),
            _ => self.float.total_cmp(&other.float),
        }
    }
}

fn number_range<'a>(values: &[&'a str]) -> Option<(&'a str, &'a str)> {
    let numbers = values
        .iter()
        .map(|v| Number::parse(v).map(|n| (n, *v)))
        .collect::<Option<Vec<_>>>()?;
    let min = numbers.iter().min_by(|a, b| a.0.compare(b.0))?;
    let max = numbers.iter().max_by(|a, b| a.0.compare(b.0))?;
    Some((min.1, max.1))
}

/// Chiave ordinabile e fuso di una data ISO (`AAAA-MM-GG`, con ora facoltativa).
fn iso_date(value: &str) -> Option<(String, &str)> {
    let digits = |s: &str, at: usize, len: usize| -> Option<u32> {
        let part = s.get(at..at + len)?;
        part.bytes().all(|b| b.is_ascii_digit()).then(|| part.parse().ok()).flatten()
    };
    let byte = |at: usize| value.as_bytes().get(at).copied();
    digits(value, 0, 4)?;
    let (month, day) = (digits(value, 5, 2)?, digits(value, 8, 2)?);
    if byte(4) != Some(b'-') || byte(7) != Some(b'-') || !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    if value.len() == 10 {
        return Some((value.to_string(), ""));
    }
    if !matches!(byte(10), Some(b' ' | b'T')) || byte(13) != Some(b':') {
        return None;
    }
    digits(value, 11, 2)?;
    digits(value, 14, 2)?;
    let zone_at = value[11..].find(['Z', '+', '-']).map_or(value.len(), |i| i + 11);
    let (time, zone) = value[11..].split_at(zone_at - 11);
    if !time.bytes().all(|b| b.is_ascii_digit() || matches!(b, b':' | b'.')) {
        return None;
    }
    Some((format!("{} {time}", &value[..10]), zone.trim()))
}

/// Minimo e massimo di date ISO; con fusi diversi l'ordine testuale non vale e non si riportano.
fn date_range<'a>(values: &[&'a str]) -> Option<(&'a str, &'a str)> {
    let dates = values
        .iter()
        .map(|v| iso_date(v).map(|d| (d, *v)))
        .collect::<Option<Vec<_>>>()?;
    let zone = dates.first()?.0 .1;
    if dates.iter().any(|(d, _)| d.1 != zone) {
        return None;
    }
    let min = dates.iter().min_by(|a, b| a.0 .0.cmp(&b.0 .0))?;
    let max = dates.iter().max_by(|a, b| a.0 .0.cmp(&b.0 .0))?;
    Some((min.1, max.1))
}

fn is_rule(t: &str) -> bool {
    if t.is_empty() {
        return false;
    }
    let has_rule = t.chars().any(|c| c == '-' || c == '=' || c == '+');
    has_rule
        && t.chars()
            .all(|c| c == '|' || c == '-' || c == '=' || c == '+' || c == ':' || c == ' ')
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ascii_table(rows: usize) -> String {
        let mut s = String::from("+----+-------+------------------+\n| id | nome  | email            |\n+----+-------+------------------+\n");
        for i in 1..=rows {
            s.push_str(&format!(
                "| {i:<2} | utente{i:<2} | utente{i}@example.com |\n"
            ));
        }
        s.push_str("+----+-------+------------------+\n");
        s
    }

    #[test]
    fn ascii_grid_keeps_header_first_rows_and_count() {
        let input = ascii_table(100);
        let c = compress(&input);
        assert!(c.changed());
        assert_eq!(c.changes[0].kind, Kind::Grid);
        assert!(c.text.starts_with("| id | nome  | email            |\n"));
        assert!(c.text.contains("| 1  | utente1  | utente1@example.com |"));
        assert!(c.text.contains("| 5  |"));
        assert!(!c.text.contains("| 6  |"));
        assert!(c.text.contains("100 righe in totale"));
        assert!(c.text.contains("95 omesse"));
        assert_eq!(c.undo_all().as_deref(), Some(input.as_str()));
    }

    #[test]
    fn tsv_grid_keeps_header_first_rows_and_count() {
        let mut input = String::from("id\tnome\temail\n");
        for i in 1..=20 {
            input.push_str(&format!("{i}\tutente{i}\tutente{i}@example.com\n"));
        }
        let c = compress(&input);
        assert!(c.text.starts_with("id\tnome\temail\n"));
        assert!(c.text.contains("1\tutente1"));
        assert!(c.text.contains("5\tutente5"));
        assert!(!c.text.contains("6\tutente6"));
        assert!(c.text.contains("20 righe in totale, 15 omesse"));
        assert_eq!(c.undo_all().as_deref(), Some(input.as_str()));
    }

    #[test]
    fn markdown_grid_is_reduced() {
        let mut input = String::from("| id | nome |\n|---|---|\n");
        for i in 1..=40 {
            input.push_str(&format!("| {i} | utente{i} |\n"));
        }
        let c = compress(&input);
        assert!(c.text.starts_with("| id | nome |\n"));
        assert!(c.text.contains("40 righe in totale, 35 omesse"));
        assert_eq!(c.undo_all().as_deref(), Some(input.as_str()));
    }

    #[test]
    fn small_grid_is_unchanged() {
        let input = "+----+-------+------------------+\n| id | nome  | email            |\n+----+-------+------------------+\n| 1  | Anna  | anna@example.com |\n| 2  | Bruno | bruno@example.com|\n+----+-------+------------------+\n";
        assert_eq!(compress(&input), Compressed::unchanged(&input));
    }

    #[test]
    fn non_grid_is_unchanged() {
        let input = "una riga normale\nun'altra riga\n";
        assert_eq!(compress(input), Compressed::unchanged(input));
    }

    #[test]
    fn crlf_grid_preserves_line_endings() {
        let mut input = String::from("a\tb\r\n");
        for i in 1..=60 {
            input.push_str(&format!("{i}\tx{i}\r\n"));
        }
        let c = compress(&input);
        assert!(c.text.contains("\r\n"));
        assert!(c.text.ends_with("\r\n"));
        assert_eq!(c.text.matches('\n').count(), c.text.matches("\r\n").count());
        assert_eq!(c.undo_all().as_deref(), Some(input.as_str()));
    }

    /// Righe `id, stato, importo, data`: un solo `KO` alla riga 30, importo vuoto o `NULL` in due
    /// righe.
    fn orders(sep: &str, edge: &str) -> String {
        let line = |cells: [String; 4]| format!("{edge}{}{edge}\n", cells.join(sep));
        let mut s = line(["id", "stato", "importo", "creato"].map(String::from));
        for i in 1..=40 {
            let amount = match i {
                7 => String::new(),
                8 => "NULL".to_string(),
                20 => "-3.5".to_string(),
                33 => "1000".to_string(),
                _ => format!("{i}"),
            };
            let state = if i == 30 { "KO" } else { "OK" };
            let date = format!("2024-03-{:02} 10:00:00", (i + 10) % 28 + 1);
            s.push_str(&line([i.to_string(), state.to_string(), amount, date]));
        }
        s
    }

    #[test]
    fn statistics_cover_all_rows_in_every_format() {
        for input in [orders("\t", ""), orders(" | ", "|")] {
            let c = compress(&input);
            assert!(c.text.contains("40 righe in totale, 35 omesse\nStatistiche su tutte le righe:\n"), "{}", c.text);
            assert!(c.text.contains("\nid: 40 distinti, min 1, max 40\n"), "{}", c.text);
            assert!(c.text.contains("\nstato: OK ×39, KO ×1\n"), "{}", c.text);
            assert!(c.text.contains("\nimporto: 38 distinti, min -3.5, max 1000, null 2\n"), "{}", c.text);
            assert!(c.text.contains("\ncreato: 28 distinti, min 2024-03-01 10:00:00, max 2024-03-28 10:00:00\n"), "{}", c.text);
            assert_eq!(c.undo_all().as_deref(), Some(input.as_str()));
        }
    }

    #[test]
    fn rows_with_a_different_number_of_cells_count_missing_ones_as_null() {
        let mut input = String::from("| id | nome |\n");
        for i in 1..=40 {
            input.push_str(&format!("| {i} | utente |\n"));
        }
        input.push_str("| 41 |\n| 42 | utente | in più |\n|\n");
        let c = compress(&input);
        assert!(c.text.contains("43 righe in totale"), "{}", c.text);
        assert!(c.text.contains("id: 42 distinti, min 1, max 42, null 1"), "{}", c.text);
        assert!(c.text.contains("nome: utente ×41, null 2"), "{}", c.text);
        assert!(!c.text.contains("in più"));
        assert_eq!(c.undo_all().as_deref(), Some(input.as_str()));
    }

    #[test]
    fn tsv_row_of_only_tabs_is_a_row_of_nulls() {
        let mut input = String::from("a\tb\n");
        for _ in 0..40 {
            input.push_str("uno\tdue\n");
        }
        input.push_str("\t\n");
        let c = compress(&input);
        assert!(c.text.contains("41 righe in totale"), "{}", c.text);
        assert!(c.text.contains("a: uno ×40, null 1"), "{}", c.text);
    }

    #[test]
    fn column_description_limits() {
        let describe_all = |values: &[&str]| describe(values.iter().copied());
        // Fino a cinque valori i conteggi, dal più frequente; con sei solo il numero.
        assert_eq!(describe_all(&["b", "a", "a", "c", "d", "e"]), "a ×2, b ×1, c ×1, d ×1, e ×1");
        assert_eq!(describe_all(&["a", "b", "c", "d", "e", "f"]), "6 distinti");
        assert_eq!(describe_all(&["", "NULL", "(null)", "null"]), "null 4");
        // Interi oltre la precisione dei decimali.
        assert_eq!(
            describe_all(&["9007199254740993", "9007199254740992", "1", "2", "3", "4"]),
            "6 distinti, min 1, max 9007199254740993"
        );
        // Colonne miste, `nan` e fusi diversi non hanno minimo e massimo.
        assert_eq!(describe_all(&["1", "2", "3", "4", "5", "x"]), "6 distinti");
        assert_eq!(describe_all(&["1", "2", "3", "4", "5", "nan"]), "6 distinti");
        let mixed = ["2024-01-01T10:00Z", "2024-01-02T10:00Z", "2024-01-03T10:00Z", "2024-01-04T10:00Z", "2024-01-05T10:00Z", "2024-01-06T10:00+02:00"];
        assert_eq!(describe_all(&mixed), "6 distinti");
        let days = ["2024-05-02", "2023-12-31", "2024-01-01", "2024-02-01", "2024-03-01", "2024-04-01"];
        assert_eq!(describe_all(&days), "6 distinti, min 2023-12-31, max 2024-05-02");
    }

    #[test]
    fn grid_that_would_get_heavier_is_unchanged() {
        let input = "a\tb\n1\tx\n2\ty\n3\tz\n4\tw\n5\tv\n6\tu\n";
        assert_eq!(compress(input), Compressed::unchanged(input));
    }
}
