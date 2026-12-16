//! Markdown: tabelle con le colonne allineate, spazi a fine riga tolti (due spazi finali = a
//! capo forzato: restano due), righe vuote multiple ridotte a una. I blocchi di codice recintati
//! (``` e ~~~) restano com'erano.

use crate::entity::text::buffer::char_cols;

/// Larghezza a schermo di un testo.
fn width(s: &str) -> usize {
    s.chars().map(char_cols).sum()
}

/// Recinto di codice che apre alla riga: (carattere, lunghezza).
fn open_fence(line: &str) -> Option<(char, usize)> {
    let t = line.trim_start();
    let ch = t.chars().next().filter(|c| matches!(c, '`' | '~'))?;
    let len = t.chars().take_while(|&c| c == ch).count();
    if len < 3 || (ch == '`' && t[len..].contains('`')) {
        return None;
    }
    Some((ch, len))
}

fn closes_fence(line: &str, ch: char, len: usize) -> bool {
    let t = line.trim();
    t.len() >= len && t.chars().all(|c| c == ch)
}

/// Celle di una riga di tabella (senza i `|` esterni), tagliate.
fn cells(line: &str) -> Vec<String> {
    let t = line.trim();
    let t = t.strip_prefix('|').unwrap_or(t);
    let t = match t.strip_suffix('|') {
        Some(r) if !r.ends_with('\\') => r,
        _ => t,
    };
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut esc = false;
    for c in t.chars() {
        if c == '|' && !esc {
            out.push(cur.trim().to_string());
            cur.clear();
        } else {
            cur.push(c);
        }
        esc = c == '\\' && !esc;
    }
    out.push(cur.trim().to_string());
    out
}

#[derive(Clone, Copy, PartialEq)]
enum Align {
    None,
    Left,
    Center,
    Right,
}

/// Riga di delimitatori (`|---|:--:|`): gli allineamenti, se lo è.
fn delimiter(line: &str) -> Option<Vec<Align>> {
    let t = line.trim();
    if !t.contains('-') || !t.chars().all(|c| matches!(c, '|' | ':' | '-' | ' ' | '\t')) {
        return None;
    }
    cells(t)
        .iter()
        .map(|c| {
            let (l, r) = (c.starts_with(':'), c.ends_with(':'));
            let core = c.trim_matches(':');
            (!core.is_empty() && core.chars().all(|x| x == '-')).then_some(match (l, r) {
                (true, true) => Align::Center,
                (true, false) => Align::Left,
                (false, true) => Align::Right,
                _ => Align::None,
            })
        })
        .collect()
}

fn is_table_row(line: &str) -> bool {
    let t = line.trim_start();
    !t.is_empty() && t.contains('|') && !t.starts_with('>')
}

/// Tabella che comincia a `lines[i]`: (righe usate, testo allineato).
fn table(lines: &[&str], i: usize) -> Option<(usize, Vec<String>)> {
    if !is_table_row(lines[i]) {
        return None;
    }
    let aligns = delimiter(lines.get(i + 1)?)?;
    let head = cells(lines[i]);
    if head.len() != aligns.len() {
        return None;
    }
    let mut rows = vec![head];
    let mut j = i + 2;
    while j < lines.len() && is_table_row(lines[j]) && open_fence(lines[j]).is_none() {
        rows.push(cells(lines[j]));
        j += 1;
    }
    let ncol = rows.iter().map(Vec::len).max().unwrap_or(0);
    let mut w = vec![3usize; ncol];
    for r in &rows {
        for (k, c) in r.iter().enumerate() {
            w[k] = w[k].max(width(c));
        }
    }
    let indent: String = lines[i].chars().take_while(|c| c.is_whitespace()).collect();
    let render = |r: &[String]| -> String {
        let mut s = indent.clone();
        s.push('|');
        for (k, c) in r.iter().enumerate() {
            let pad = w[k] - width(c);
            let right = aligns.get(k) == Some(&Align::Right);
            s.push(' ');
            if right {
                s.push_str(&" ".repeat(pad));
            }
            s.push_str(c);
            if !right {
                s.push_str(&" ".repeat(pad));
            }
            s.push_str(" |");
        }
        s
    };
    let mut out = vec![render(&rows[0])];
    let mut d = indent.clone();
    d.push('|');
    for (k, a) in aligns.iter().enumerate() {
        let n = w[k];
        d.push(' ');
        d.push_str(&match a {
            Align::Left => format!(":{}", "-".repeat(n - 1)),
            Align::Center => format!(":{}:", "-".repeat(n - 2)),
            Align::Right => format!("{}:", "-".repeat(n - 1)),
            Align::None => "-".repeat(n),
        });
        d.push_str(" |");
    }
    out.push(d);
    out.extend(rows[1..].iter().map(|r| render(r)));
    Some((j - i, out))
}

pub(crate) fn format(text: &str) -> String {
    let lines: Vec<&str> = text.split('\n').collect();
    let mut out: Vec<String> = Vec::with_capacity(lines.len());
    let mut fence: Option<(char, usize)> = None;
    let mut blanks = 0;
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i];
        if let Some((ch, len)) = fence {
            out.push(line.to_string());
            if closes_fence(line, ch, len) {
                fence = None;
            }
            i += 1;
            continue;
        }
        if let Some(f) = open_fence(line) {
            fence = Some(f);
            blanks = 0;
            out.push(line.to_string());
            i += 1;
            continue;
        }
        if line.trim().is_empty() {
            if blanks == 0 {
                out.push(String::new());
            }
            blanks += 1;
            i += 1;
            continue;
        }
        blanks = 0;
        if let Some((used, rows)) = table(&lines, i) {
            out.extend(rows);
            i += used;
            continue;
        }
        let trimmed = line.trim_end_matches([' ', '\t']);
        let hard_break = line.ends_with("  ") && !trimmed.trim_start().starts_with('#');
        out.push(if hard_break { format!("{trimmed}  ") } else { trimmed.to_string() });
        i += 1;
    }
    out.join("\n")
}
