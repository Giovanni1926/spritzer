//! TOML e YAML: solo spaziatura sicura. Spazi a fine riga, righe vuote multiple (per il YAML solo
//! dove non possono far parte di un testo su più righe) e, per il TOML, gli spazi attorno a `=`.
//! Stringhe su più righe, blocchi `|`/`>` e rientro del YAML non si toccano mai.

use super::{FormatError, changed};

fn indent_of(line: &str) -> usize {
    line.len() - line.trim_start_matches([' ', '\t']).len()
}

/// Dopo la formattazione i caratteri non bianchi devono essere gli stessi, nello stesso ordine.
fn same_chars(a: &str, b: &str) -> bool {
    a.chars().filter(|c| !c.is_whitespace()).eq(b.chars().filter(|c| !c.is_whitespace()))
}

// ---------- TOML ----------

struct TLine {
    /// La riga comincia dentro una stringa su più righe.
    start_ml: bool,
    /// L'a capo della riga è dentro una stringa su più righe.
    end_ml: bool,
    /// Byte del primo `=` di una riga `chiave = valore` (a profondità 0, fuori dalle stringhe).
    eq: Option<usize>,
}

fn toml_scan(lines: &[&str]) -> Vec<TLine> {
    let mut out = Vec::with_capacity(lines.len());
    let mut ml: Option<u8> = None;
    let mut depth = 0i32;
    for line in lines {
        let b = line.as_bytes();
        let start_ml = ml.is_some();
        let depth0 = depth;
        let mut eq = None;
        let mut i = 0;
        while i < b.len() {
            if let Some(q) = ml {
                if q == b'"' && b[i] == b'\\' {
                    i += 2;
                    continue;
                }
                if b[i] == q && b[i..].starts_with(&[q, q, q]) {
                    ml = None;
                    i += 3;
                    continue;
                }
                i += 1;
                continue;
            }
            match b[i] {
                b'#' => break,
                q @ (b'"' | b'\'') => {
                    if b[i..].starts_with(&[q, q, q]) {
                        ml = Some(q);
                        i += 3;
                        continue;
                    }
                    i += 1;
                    while i < b.len() && b[i] != q {
                        i += if q == b'"' && b[i] == b'\\' { 2 } else { 1 };
                    }
                    i += 1;
                }
                b'[' | b'{' => {
                    depth += 1;
                    i += 1;
                }
                b']' | b'}' => {
                    depth -= 1;
                    i += 1;
                }
                b'=' => {
                    if eq.is_none() && depth == 0 && depth0 == 0 && !start_ml {
                        eq = Some(i);
                    }
                    i += 1;
                }
                _ => i += 1,
            }
        }
        out.push(TLine { start_ml, end_ml: ml.is_some(), eq });
    }
    out
}

/// Il valore dopo `=` ha l'aspetto di un valore TOML (e non di un file INI o `.reg`)?
fn toml_value(v: &str) -> bool {
    let v = v.trim_start();
    v.starts_with(['"', '\'', '[', '{', '+', '-']) || v.starts_with(|c: char| c.is_ascii_digit()) || ["true", "false", "inf", "nan"].iter().any(|w| v.starts_with(w))
}

pub(crate) fn toml(text: &str) -> Result<String, FormatError> {
    let lines: Vec<&str> = text.split('\n').collect();
    let info = toml_scan(&lines);
    // Gli spazi attorno a `=` si toccano solo se tutte le righe `chiave = valore` sono TOML.
    let like = lines.iter().zip(&info).all(|(l, t)| t.eq.is_none_or(|e| !l[..e].trim().is_empty() && toml_value(&l[e + 1..])));
    let mut out: Vec<String> = Vec::with_capacity(lines.len());
    let mut blanks = 0;
    for (l, t) in lines.iter().zip(&info) {
        if t.start_ml && t.end_ml {
            out.push(l.to_string());
            blanks = 0;
            continue;
        }
        let line = if like && let Some(e) = t.eq {
            format!("{} = {}", l[..e].trim_end(), l[e + 1..].trim_start())
        } else {
            l.to_string()
        };
        let line = if t.end_ml { line } else { line.trim_end().to_string() };
        if line.is_empty() {
            if blanks == 0 {
                out.push(line);
            }
            blanks += 1;
        } else {
            blanks = 0;
            out.push(line);
        }
    }
    let r = out.join("\n");
    if same_chars(text, &r) { Ok(r) } else { Err(changed(text)) }
}

// ---------- YAML ----------

pub(crate) fn yaml(text: &str) -> Result<String, FormatError> {
    let lines: Vec<&str> = text.split('\n').collect();
    // Per ogni riga: (protetta, a capo dentro una stringa tra virgolette).
    let mut prot = vec![false; lines.len()];
    let mut end_q = vec![false; lines.len()];
    let mut q: Option<u8> = None;
    let mut block: Option<usize> = None;
    for (n, line) in lines.iter().enumerate() {
        if let Some(bi) = block {
            if line.trim().is_empty() || indent_of(line) > bi {
                prot[n] = true;
                continue;
            }
            block = None;
        }
        let b = line.as_bytes();
        let mut i = 0;
        let mut code_end = b.len();
        while i < b.len() {
            match q {
                Some(c) => {
                    if c == b'"' && b[i] == b'\\' {
                        i += 2;
                        continue;
                    }
                    if b[i] == c {
                        if c == b'\'' && b.get(i + 1) == Some(&b'\'') {
                            i += 2;
                            continue;
                        }
                        q = None;
                    }
                    i += 1;
                }
                None => {
                    let c = b[i];
                    let prev_ws = i == 0 || b[i - 1].is_ascii_whitespace();
                    if c == b'#' && prev_ws {
                        code_end = i;
                        break;
                    }
                    if (c == b'"' || c == b'\'') && (prev_ws || matches!(b[i - 1], b'[' | b'{' | b',' | b':')) {
                        q = Some(c);
                    }
                    i += 1;
                }
            }
        }
        end_q[n] = q.is_some();
        if q.is_none() {
            let code = line[..code_end.min(line.len())].trim_end();
            let mut toks = code.split_whitespace().rev();
            if let (Some(last), Some(_)) = (toks.next(), toks.next())
                && last.starts_with(['|', '>'])
                && last[1..].chars().all(|c| c == '+' || c == '-' || c.is_ascii_digit())
            {
                block = Some(indent_of(line));
            }
        }
    }
    // Riga vuota che si può unire alla precedente: dopo la riga non vuota successiva c'è un
    // inizio sicuro (colonna 0, commento, o meno rientrata della precedente).
    // Prossima riga non vuota a partire da ciascuna (calcolata da dietro: tempo lineare).
    let mut next_nb: Vec<Option<usize>> = vec![None; lines.len() + 1];
    for k in (0..lines.len()).rev() {
        next_nb[k] = if lines[k].trim().is_empty() { next_nb[k + 1] } else { Some(k) };
    }
    let mut out: Vec<String> = Vec::with_capacity(lines.len());
    let mut prev_indent = 0;
    let mut blanks = 0;
    for (n, line) in lines.iter().enumerate() {
        if prot[n] || end_q[n] {
            out.push(line.to_string());
            blanks = 0;
            if !line.trim().is_empty() {
                prev_indent = indent_of(line);
            }
            continue;
        }
        let t = if end_q[n] { line.to_string() } else { line.trim_end().to_string() };
        if t.is_empty() {
            blanks += 1;
            let safe = match next_nb[n + 1] {
                Some(k) => {
                    let s = lines[k].trim_start();
                    indent_of(lines[k]) == 0 || s.starts_with('#') || indent_of(lines[k]) < prev_indent
                }
                None => true,
            };
            if blanks == 1 || !safe {
                out.push(t);
            }
        } else {
            blanks = 0;
            prev_indent = indent_of(&t);
            out.push(t);
        }
    }
    let r = out.join("\n");
    if same_chars(text, &r) { Ok(r) } else { Err(changed(text)) }
}
