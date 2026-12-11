//! Parser Markdown minimale, scritto a mano, per l'anteprima dell'editor.
//!
//! Copre il sottoinsieme che serve a leggere README e note: titoli ATX e setext, paragrafi,
//! elenchi puntati/numerati (con rientro), blocchi di codice recintati, citazioni, regole
//! orizzontali, tabelle (mostrate come testo monospazio) e, in linea, `codice`, **grassetto**,
//! *corsivo*, [link](url) e immagini (testo alternativo).

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Inline {
    pub text: String,
    pub bold: bool,
    pub italic: bool,
    pub code: bool,
    pub link: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Block {
    Heading(u8, Vec<Inline>),
    Paragraph(Vec<Inline>),
    /// `ordered`: numero dell'elemento negli elenchi numerati; `depth`: livello di rientro.
    ListItem { ordered: Option<u32>, depth: usize, content: Vec<Inline> },
    /// Blocco di codice: linguaggio dichiarato dopo la recinzione (vuoto se assente) e testo.
    Code { lang: String, text: String },
    Quote(Vec<Inline>),
    Rule,
}

/// Divide il documento in blocchi.
pub fn parse(src: &str) -> Vec<Block> {
    let mut out = Vec::new();
    let mut para: Vec<String> = Vec::new();
    let mut quote: Vec<String> = Vec::new();
    // Elemento di elenco in corso: (ordinato, profondità, righe).
    let mut item: Option<(Option<u32>, usize, Vec<String>)> = None;
    let mut lines = src.lines().peekable();

    fn flush(out: &mut Vec<Block>, para: &mut Vec<String>, quote: &mut Vec<String>, item: &mut Option<(Option<u32>, usize, Vec<String>)>) {
        if !para.is_empty() {
            out.push(Block::Paragraph(inline(&para.join(" "))));
            para.clear();
        }
        if !quote.is_empty() {
            out.push(Block::Quote(inline(&quote.join(" "))));
            quote.clear();
        }
        if let Some((ordered, depth, text)) = item.take() {
            out.push(Block::ListItem { ordered, depth, content: inline(&text.join(" ")) });
        }
    }

    while let Some(raw) = lines.next() {
        let line = raw.trim_end();
        let trimmed = line.trim_start();
        let indent = leading_width(line);

        if trimmed.is_empty() {
            flush(&mut out, &mut para, &mut quote, &mut item);
            continue;
        }
        // Blocco di codice recintato.
        if let Some(fence) = fence_of(trimmed) {
            flush(&mut out, &mut para, &mut quote, &mut item);
            let lang = trimmed.trim_start_matches(fence.chars().next().unwrap()).trim().split_whitespace().next().unwrap_or("").to_string();
            let mut code = Vec::new();
            for l in lines.by_ref() {
                if l.trim_start().starts_with(fence) && l.trim().trim_start_matches(fence.chars().next().unwrap()).is_empty() {
                    break;
                }
                // Toglie il rientro della recinzione, se presente.
                let strip = leading_width(l).min(indent);
                code.push(l.chars().skip(strip).collect::<String>());
            }
            out.push(Block::Code { lang, text: code.join("\n") });
            continue;
        }
        // Titolo setext: riga di = o - sotto un paragrafo.
        if !para.is_empty() && indent < 4 {
            if trimmed.chars().all(|c| c == '=') {
                let text = para.join(" ");
                para.clear();
                out.push(Block::Heading(1, inline(&text)));
                continue;
            }
            if trimmed.chars().all(|c| c == '-') && trimmed.len() >= 2 {
                let text = para.join(" ");
                para.clear();
                out.push(Block::Heading(2, inline(&text)));
                continue;
            }
        }
        if is_rule(trimmed) {
            flush(&mut out, &mut para, &mut quote, &mut item);
            out.push(Block::Rule);
            continue;
        }
        if let Some((level, text)) = heading(trimmed) {
            flush(&mut out, &mut para, &mut quote, &mut item);
            out.push(Block::Heading(level, inline(text)));
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix('>') {
            if !para.is_empty() || item.is_some() {
                flush(&mut out, &mut para, &mut quote, &mut item);
            }
            let rest = rest.strip_prefix(' ').unwrap_or(rest);
            // Riga vuota dentro la citazione (`>` da solo): nuovo paragrafo citato.
            if rest.trim().is_empty() {
                if !quote.is_empty() {
                    out.push(Block::Quote(inline(&quote.join(" "))));
                    quote.clear();
                }
            } else {
                quote.push(rest.trim().to_string());
            }
            continue;
        }
        if let Some((ordered, text)) = list_marker(trimmed) {
            flush(&mut out, &mut para, &mut quote, &mut item);
            item = Some((ordered, indent / 2, vec![text.trim().to_string()]));
            continue;
        }
        // Tabelle: righe che iniziano con `|`, mostrate così come sono.
        if trimmed.starts_with('|') {
            flush(&mut out, &mut para, &mut quote, &mut item);
            let mut rows = vec![trimmed.to_string()];
            while let Some(next) = lines.peek() {
                let t = next.trim();
                if !t.starts_with('|') {
                    break;
                }
                rows.push(t.to_string());
                lines.next();
            }
            out.push(Block::Code { lang: String::new(), text: rows.join("\n") });
            continue;
        }
        // Continuazione pigra di un elemento di elenco o di una citazione.
        if let Some((_, _, text)) = item.as_mut() {
            text.push(trimmed.to_string());
            continue;
        }
        if !quote.is_empty() {
            quote.push(trimmed.to_string());
            continue;
        }
        para.push(trimmed.to_string());
    }
    flush(&mut out, &mut para, &mut quote, &mut item);
    out
}

/// Larghezza del rientro (tab = 4 spazi).
fn leading_width(line: &str) -> usize {
    let mut w = 0;
    for c in line.chars() {
        match c {
            ' ' => w += 1,
            '\t' => w += 4,
            _ => break,
        }
    }
    w
}

fn fence_of(trimmed: &str) -> Option<&'static str> {
    if trimmed.starts_with("```") {
        Some("```")
    } else if trimmed.starts_with("~~~") {
        Some("~~~")
    } else {
        None
    }
}

fn is_rule(trimmed: &str) -> bool {
    let compact: String = trimmed.chars().filter(|c| !c.is_whitespace()).collect();
    compact.len() >= 3
        && ['-', '*', '_'].iter().any(|&m| compact.chars().all(|c| c == m))
}

fn heading(trimmed: &str) -> Option<(u8, &str)> {
    let level = trimmed.chars().take_while(|&c| c == '#').count();
    if !(1..=6).contains(&level) {
        return None;
    }
    let rest = &trimmed[level..];
    if !rest.is_empty() && !rest.starts_with(' ') && !rest.starts_with('\t') {
        return None;
    }
    // Toglie gli eventuali # di chiusura.
    let text = rest.trim().trim_end_matches('#').trim_end();
    Some((level as u8, text))
}

/// Marcatore di elenco: (numero se ordinato, testo). Le caselle di spunta `[ ]`/`[x]`
/// diventano i simboli ☐/☑ in testa al testo.
fn list_marker(trimmed: &str) -> Option<(Option<u32>, String)> {
    for m in ["- ", "* ", "+ "] {
        if let Some(rest) = trimmed.strip_prefix(m) {
            if let Some(r) = rest.strip_prefix("[ ] ") {
                return Some((None, format!("☐ {r}")));
            }
            if let Some(r) = rest.strip_prefix("[x] ").or_else(|| rest.strip_prefix("[X] ")) {
                return Some((None, format!("☑ {r}")));
            }
            return Some((None, rest.to_string()));
        }
    }
    let digits = trimmed.chars().take_while(|c| c.is_ascii_digit()).count();
    if (1..=9).contains(&digits) {
        let rest = &trimmed[digits..];
        if let Some(r) = rest.strip_prefix(". ").or_else(|| rest.strip_prefix(") ")) {
            return Some((trimmed[..digits].parse().ok(), r.to_string()));
        }
    }
    None
}

/// Analizza gli stili in linea.
pub fn inline(src: &str) -> Vec<Inline> {
    let chars: Vec<char> = src.chars().collect();
    let mut out: Vec<Inline> = Vec::new();
    let mut cur = String::new();
    let (mut bold, mut italic) = (false, false);
    let mut i = 0;

    let push = |out: &mut Vec<Inline>, cur: &mut String, bold: bool, italic: bool, code: bool, link: bool| {
        if cur.is_empty() {
            return;
        }
        let text = std::mem::take(cur);
        if let Some(last) = out.last_mut() {
            if last.bold == bold && last.italic == italic && last.code == code && last.link == link {
                last.text.push_str(&text);
                return;
            }
        }
        out.push(Inline { text, bold, italic, code, link });
    };

    while i < chars.len() {
        let c = chars[i];
        // Carattere escape.
        if c == '\\' && i + 1 < chars.len() && chars[i + 1].is_ascii_punctuation() {
            cur.push(chars[i + 1]);
            i += 2;
            continue;
        }
        // Codice in linea: `...` (anche con più backtick).
        if c == '`' {
            let ticks = chars[i..].iter().take_while(|&&c| c == '`').count();
            if let Some(end) = find_seq(&chars, i + ticks, &vec!['`'; ticks]) {
                push(&mut out, &mut cur, bold, italic, false, false);
                let code: String = chars[i + ticks..end].iter().collect();
                let code = if code.len() > 2 && code.starts_with(' ') && code.ends_with(' ') && !code.trim().is_empty() {
                    code[1..code.len() - 1].to_string()
                } else {
                    code
                };
                out.push(Inline { text: code, bold, italic, code: true, link: false });
                i = end + ticks;
                continue;
            }
        }
        // Link e immagini: [testo](url) / ![alt](url).
        if c == '[' || (c == '!' && chars.get(i + 1) == Some(&'[')) {
            let start = if c == '!' { i + 2 } else { i + 1 };
            if let Some(close) = find_bracket(&chars, start) {
                if chars.get(close + 1) == Some(&'(') {
                    if let Some(paren) = chars[close + 2..].iter().position(|&c| c == ')') {
                        push(&mut out, &mut cur, bold, italic, false, false);
                        let label: String = chars[start..close].iter().collect();
                        for mut part in inline(&label) {
                            part.bold |= bold;
                            part.italic |= italic;
                            part.link = true;
                            out.push(part);
                        }
                        i = close + 2 + paren + 1;
                        continue;
                    }
                }
            }
        }
        // Grassetto: ** o __.
        if (c == '*' || c == '_') && chars.get(i + 1) == Some(&c) {
            let opening = !bold;
            if delimiter_ok(&chars, i, 2, opening, c) {
                push(&mut out, &mut cur, bold, italic, false, false);
                bold = !bold;
                i += 2;
                continue;
            }
        }
        // Corsivo: * o _.
        if c == '*' || c == '_' {
            let opening = !italic;
            if delimiter_ok(&chars, i, 1, opening, c) {
                push(&mut out, &mut cur, bold, italic, false, false);
                italic = !italic;
                i += 1;
                continue;
            }
        }
        cur.push(c);
        i += 1;
    }
    push(&mut out, &mut cur, bold, italic, false, false);
    out
}

/// Un delimitatore apre se seguito da non-spazio (e, per `_`, non preceduto da una lettera:
/// `snake_case` resta com'è) e se più avanti c'è una chiusura; chiude se preceduto da non-spazio.
fn delimiter_ok(chars: &[char], i: usize, n: usize, opening: bool, c: char) -> bool {
    let before = if i == 0 { None } else { Some(chars[i - 1]) };
    let after = chars.get(i + n).copied();
    if opening {
        let Some(a) = after else { return false };
        if a.is_whitespace() {
            return false;
        }
        if c == '_' && before.is_some_and(|b| b.is_alphanumeric()) {
            return false;
        }
        // Deve esistere una chiusura corrispondente.
        let seq = vec![c; n];
        let mut j = i + n + 1;
        while let Some(pos) = find_seq(chars, j, &seq) {
            if !chars[pos - 1].is_whitespace() && (n == 2 || chars.get(pos + 1) != Some(&c) || chars.get(pos + 2) == Some(&c)) {
                return true;
            }
            j = pos + 1;
        }
        false
    } else {
        let Some(b) = before else { return false };
        if b.is_whitespace() {
            return false;
        }
        if c == '_' && after.is_some_and(|a| a.is_alphanumeric()) {
            return false;
        }
        true
    }
}

fn find_seq(chars: &[char], from: usize, seq: &[char]) -> Option<usize> {
    if seq.is_empty() || from >= chars.len() {
        return None;
    }
    (from..=chars.len().saturating_sub(seq.len())).find(|&k| chars[k..k + seq.len()] == *seq)
}

fn find_bracket(chars: &[char], from: usize) -> Option<usize> {
    let mut depth = 0;
    for (k, &c) in chars.iter().enumerate().skip(from) {
        match c {
            '[' => depth += 1,
            ']' if depth == 0 => return Some(k),
            ']' => depth -= 1,
            _ => {}
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain(v: &[Inline]) -> String {
        v.iter().map(|i| i.text.as_str()).collect()
    }

    #[test]
    fn headings_and_paragraphs() {
        let b = parse("# Titolo\n\nRiga uno\nriga due\n\n### Sotto ###\n#nontitolo");
        assert_eq!(b.len(), 4);
        assert!(matches!(&b[0], Block::Heading(1, t) if plain(t) == "Titolo"));
        assert!(matches!(&b[1], Block::Paragraph(t) if plain(t) == "Riga uno riga due"));
        assert!(matches!(&b[2], Block::Heading(3, t) if plain(t) == "Sotto"));
        assert!(matches!(&b[3], Block::Paragraph(t) if plain(t) == "#nontitolo"));
    }

    #[test]
    fn setext_headings() {
        let b = parse("Grande\n===\n\nMedio\n---\n");
        assert!(matches!(&b[0], Block::Heading(1, t) if plain(t) == "Grande"));
        assert!(matches!(&b[1], Block::Heading(2, t) if plain(t) == "Medio"));
    }

    #[test]
    fn lists() {
        let b = parse("- uno\n- due\n  continua\n  - annidato\n1. primo\n2) secondo");
        assert_eq!(b.len(), 5);
        assert!(matches!(&b[0], Block::ListItem { ordered: None, depth: 0, content } if plain(content) == "uno"));
        assert!(matches!(&b[1], Block::ListItem { ordered: None, depth: 0, content } if plain(content) == "due continua"));
        assert!(matches!(&b[2], Block::ListItem { ordered: None, depth: 1, .. }));
        assert!(matches!(&b[3], Block::ListItem { ordered: Some(1), .. }));
        assert!(matches!(&b[4], Block::ListItem { ordered: Some(2), content, .. } if plain(content) == "secondo"));
    }

    #[test]
    fn code_blocks_quotes_rules() {
        let b = parse("```rust\nfn main() {\n    *x*\n}\n```\n> citato\n> ancora\n\n---\n***\n| a | b |\n|---|---|");
        assert_eq!(b[0], Block::Code { lang: "rust".into(), text: "fn main() {\n    *x*\n}".into() });
        assert!(matches!(&b[1], Block::Quote(t) if plain(t) == "citato ancora"));
        assert_eq!(b[2], Block::Rule);
        assert_eq!(b[3], Block::Rule);
        assert_eq!(b[4], Block::Code { lang: String::new(), text: "| a | b |\n|---|---|".into() });
    }

    #[test]
    fn unterminated_fence_takes_rest() {
        let b = parse("```\nabc\n");
        assert_eq!(b, vec![Block::Code { lang: String::new(), text: "abc".into() }]);
    }

    #[test]
    fn inline_styles() {
        let v = inline("a **b** *c* `d*e` [f](http://x) _g_ snake_case_name");
        let find = |t: &str| v.iter().find(|i| i.text == t).cloned().unwrap_or_else(|| panic!("{t} in {v:?}"));
        assert!(find("b").bold);
        assert!(find("c").italic);
        let d = find("d*e");
        assert!(d.code && !d.italic);
        assert!(find("f").link);
        assert!(find("g").italic);
        assert_eq!(plain(&v), "a b c d*e f g snake_case_name");
    }

    #[test]
    fn inline_nested_and_unmatched() {
        let v = inline("***tutto*** e 2 * 3 e **aperto");
        assert!(v.iter().any(|i| i.text == "tutto" && i.bold && i.italic));
        assert_eq!(plain(&v), "tutto e 2 * 3 e **aperto");
        let v = inline("\\*letterale\\* ![alt](img.png)");
        assert_eq!(plain(&v), "*letterale* alt");
        assert!(v.last().unwrap().link);
    }
}
