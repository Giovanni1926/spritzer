//! Riduzione di una griglia di risultati (tabella ASCII, Markdown o TSV): tiene l'intestazione,
//! le prime righe e il conteggio delle righe totali e di quelle omesse.

use super::{lines, split_ending, Change, Compressed, Kind};

/// Righe di dati da tenere prima del conteggio.
pub const MAX_ROWS: usize = 5;

/// Riduce la griglia; sotto la soglia o se non riconosce il formato lascia il testo com'era.
pub fn compress(text: &str) -> Compressed {
    let Some((header, rows, table_lines)) = parse_grid(text) else {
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
    if text.ends_with('\n') {
        out.push_str(nl);
    }
    if out == text || table_lines == 0 {
        return Compressed::unchanged(text);
    }
    Compressed {
        text: out.clone(),
        changes: vec![Change { kind: Kind::Grid, before: text.to_string(), after: out, nth: 0 }],
    }
}

/// Intestazione, righe di dati e numero di righe della tabella (senza righe di bordo).
fn parse_grid(text: &str) -> Option<(&str, Vec<&str>, usize)> {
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
        return Some((header, rows, table.len()));
    }

    // TSV: almeno due colonne e stesso numero di colonne in tutte le righe non vuote.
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
    Some((header, rows, non_empty.len()))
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
        for i in 1..=12 {
            input.push_str(&format!("| {i} | utente{i} |\n"));
        }
        let c = compress(&input);
        assert!(c.text.starts_with("| id | nome |\n"));
        assert!(c.text.contains("12 righe in totale, 7 omesse"));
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
        for i in 1..=10 {
            input.push_str(&format!("{i}\tx{i}\r\n"));
        }
        let c = compress(&input);
        assert!(c.text.contains("\r\n"));
        assert!(c.text.ends_with("\r\n"));
        assert_eq!(c.undo_all().as_deref(), Some(input.as_str()));
    }
}
