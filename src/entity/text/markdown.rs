//! Parser Markdown minimale, scritto a mano, per l'anteprima dell'editor.
//!
//! Copre il sottoinsieme che serve a leggere README e note: titoli ATX e setext, paragrafi,
//! elenchi puntati/numerati (con rientro), blocchi di codice recintati, citazioni, regole
//! orizzontali, tabelle (mostrate come testo monospazio) e, in linea, `codice`, **grassetto**,
//! *corsivo*, [link](url) e immagini (testo alternativo).
//!
//! Le immagini che stanno da sole in un paragrafo (`![alt](src)`, `[![alt](src)](href)`) e i
//! blocchi HTML con tag `<img>` (tipici dei README: `<p align="center"><img ...></p>`)
//! diventano un blocco [`Block::Images`]; gli altri blocchi HTML perdono i tag e restano
//! come testo. Non è un parser HTML completo: solo ciò che serve a leggere i README.

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Inline {
    pub text: String,
    pub bold: bool,
    pub italic: bool,
    pub code: bool,
    pub link: bool,
}

/// Immagine da mostrare in un blocco di immagini.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Img {
    /// Sorgente così come scritta (percorso relativo, assoluto, `file://`, `http(s)://`, `data:` lasciato com'è).
    pub src: String,
    pub alt: String,
    /// Dimensioni richieste in pixel CSS (attributi `width`/`height` di `<img>`), se presenti e numeriche (es. "680" o "680px"; le percentuali si ignorano).
    pub width: Option<f32>,
    pub height: Option<f32>,
    /// Destinazione se l'immagine è dentro un link `[![alt](src)](href)` o `<a href=..><img ..></a>`.
    pub link: Option<String>,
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
    /// Riga di immagini (badge dei README, figure): una o più immagini affiancate.
    /// `center`: blocco HTML con `align="center"` (es. `<p align="center">`).
    Images { items: Vec<Img>, center: bool },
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
            let text = para.join(" ");
            match image_row(&text) {
                Some(items) => out.push(Block::Images { items, center: false }),
                None => out.push(Block::Paragraph(inline(&text))),
            }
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
            let lang = trimmed.trim_start_matches(fence.chars().next().unwrap()).split_whitespace().next().unwrap_or("").to_string();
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
        // Blocco HTML: righe consecutive che iniziano con un tag.
        if para.is_empty() && quote.is_empty() && item.is_none() && indent < 4 && is_html_start(trimmed) {
            let mut group = vec![trimmed.to_string()];
            while let Some(next) = lines.peek() {
                let t = next.trim();
                if t.is_empty() || fence_of(t).is_some() {
                    break;
                }
                group.push(t.to_string());
                lines.next();
            }
            out.extend(html_block(&group.join("\n")));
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
        if let Some(last) = out.last_mut() && last.bold == bold && last.italic == italic && last.code == code && last.link == link {
            last.text.push_str(&text);
            return;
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
            if let Some(close) = find_bracket(&chars, start) && chars.get(close + 1) == Some(&'(') && let Some(paren) = chars[close + 2..].iter().position(|&c| c == ')') {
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

// ---------------------------------------------------------------------------------------------
// Immagini: Markdown e HTML
// ---------------------------------------------------------------------------------------------

/// Pezzo di un frammento HTML: testo oppure tag (senza `<` e `>`; i commenti sono tag vuoti).
enum Piece {
    Text(String),
    Tag(String),
}

/// Una riga è l'inizio di un blocco HTML se comincia con un tag (`<p>`, `</p>`, `<!-- -->`),
/// non con un'autolink come `<https://...>`.
fn is_html_start(trimmed: &str) -> bool {
    let Some(rest) = trimmed.strip_prefix('<') else { return false };
    let rest = rest.strip_prefix('/').unwrap_or(rest);
    if rest.starts_with('!') {
        return true;
    }
    if !rest.starts_with(|c: char| c.is_ascii_alphabetic()) {
        return false;
    }
    let after = rest.trim_start_matches(|c: char| c.is_ascii_alphanumeric());
    after.is_empty() || after.starts_with(|c: char| c.is_whitespace() || c == '>' || c == '/')
}

/// Divide un frammento HTML in testo e tag. I `>` dentro i valori tra virgolette non chiudono il tag.
fn split_html(text: &str) -> Vec<Piece> {
    let b = text.as_bytes();
    let mut out = Vec::new();
    let (mut start, mut i) = (0, 0);
    while i < b.len() {
        let tag_like = b[i] == b'<' && b.get(i + 1).is_some_and(|&c| c.is_ascii_alphabetic() || c == b'/' || c == b'!');
        if !tag_like {
            i += 1;
            continue;
        }
        let end = if text[i..].starts_with("<!--") {
            text[i + 4..].find("-->").map(|e| (i + 4 + e + 2, true))
        } else {
            let mut quote: Option<u8> = None;
            let mut found = None;
            for (k, &c) in b.iter().enumerate().skip(i + 1) {
                match quote {
                    Some(q) if c == q => quote = None,
                    Some(_) => {}
                    None if c == b'"' || c == b'\'' => quote = Some(c),
                    None if c == b'>' => {
                        found = Some((k, false));
                        break;
                    }
                    None => {}
                }
            }
            found
        };
        let Some((end, comment)) = end else {
            i += 1;
            continue;
        };
        if start < i {
            out.push(Piece::Text(text[start..i].to_string()));
        }
        out.push(Piece::Tag(if comment { String::new() } else { text[i + 1..end].to_string() }));
        i = end + 1;
        start = i;
    }
    if start < text.len() {
        out.push(Piece::Text(text[start..].to_string()));
    }
    out
}

/// Nome minuscolo del tag e se è di chiusura.
fn tag_name(tag: &str) -> (String, bool) {
    let closing = tag.starts_with('/');
    let name = tag.trim_start_matches('/').chars().take_while(|c| c.is_ascii_alphanumeric()).collect::<String>();
    (name.to_ascii_lowercase(), closing)
}

/// Attributi di un tag: nomi minuscoli, valori (tra virgolette doppie, singole o senza) con le entità decodificate.
fn tag_attrs(tag: &str) -> Vec<(String, String)> {
    let b = tag.as_bytes();
    let mut out = Vec::new();
    let mut i = usize::from(b.first() == Some(&b'/'));
    while i < b.len() && b[i].is_ascii_alphanumeric() {
        i += 1;
    }
    while i < b.len() {
        while i < b.len() && (b[i].is_ascii_whitespace() || b[i] == b'/') {
            i += 1;
        }
        let start = i;
        while i < b.len() && !b[i].is_ascii_whitespace() && b[i] != b'=' && b[i] != b'/' {
            i += 1;
        }
        if i == start {
            i += 1;
            continue;
        }
        let name = tag[start..i].to_ascii_lowercase();
        while i < b.len() && b[i].is_ascii_whitespace() {
            i += 1;
        }
        let mut value = "";
        if i < b.len() && b[i] == b'=' {
            i += 1;
            while i < b.len() && b[i].is_ascii_whitespace() {
                i += 1;
            }
            if i < b.len() && (b[i] == b'"' || b[i] == b'\'') {
                let q = b[i];
                i += 1;
                let vs = i;
                while i < b.len() && b[i] != q {
                    i += 1;
                }
                value = &tag[vs..i];
                i += 1;
            } else {
                let vs = i;
                while i < b.len() && !b[i].is_ascii_whitespace() {
                    i += 1;
                }
                value = tag[vs..i].trim_end_matches('/');
            }
        }
        out.push((name, decode_entities(value)));
    }
    out
}

fn attr_of(attrs: &[(String, String)], name: &str) -> Option<String> {
    attrs.iter().find(|(n, _)| n == name).map(|(_, v)| v.clone())
}

/// Decodifica le entità HTML più comuni (`&amp;` per ultima, per non decodificare due volte).
fn decode_entities(s: &str) -> String {
    s.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&#39;", "'").replace("&amp;", "&")
}

/// Dimensione in pixel da un attributo `width`/`height`: "680" o "680px"; le percentuali non valgono.
fn css_pixels(v: &str) -> Option<f32> {
    let v = v.trim();
    let num = match v.len().checked_sub(2).and_then(|n| v.get(n..)) {
        Some(s) if s.eq_ignore_ascii_case("px") => v[..v.len() - 2].trim_end(),
        _ => v,
    };
    num.parse::<f32>().ok().filter(|n| n.is_finite() && *n > 0.0)
}

/// Converte un blocco HTML: se contiene `<img>` diventa `Images`; altrimenti restano solo i testi.
fn html_block(text: &str) -> Vec<Block> {
    let pieces = split_html(text);
    let mut items = Vec::new();
    let mut center = false;
    let mut link: Option<String> = None;
    let mut visible = String::new();
    for piece in &pieces {
        match piece {
            Piece::Text(t) => visible.push_str(t),
            Piece::Tag(tag) => {
                let (name, closing) = tag_name(tag);
                // I tag a livello di blocco separano le parole, gli altri no.
                if !matches!(name.as_str(), "" | "b" | "i" | "em" | "strong" | "code" | "span" | "a" | "sub" | "sup" | "u") {
                    visible.push(' ');
                }
                if closing {
                    if name == "a" {
                        link = None;
                    }
                    continue;
                }
                let attrs = tag_attrs(tag);
                if attr_of(&attrs, "align").is_some_and(|a| a.trim().eq_ignore_ascii_case("center")) {
                    center = true;
                }
                match name.as_str() {
                    "a" => link = attr_of(&attrs, "href"),
                    "img" => items.push(Img {
                        src: attr_of(&attrs, "src").unwrap_or_default(),
                        alt: attr_of(&attrs, "alt").unwrap_or_default(),
                        width: attr_of(&attrs, "width").as_deref().and_then(css_pixels),
                        height: attr_of(&attrs, "height").as_deref().and_then(css_pixels),
                        link: link.clone(),
                    }),
                    _ => {}
                }
            }
        }
    }
    if !items.is_empty() {
        return vec![Block::Images { items, center }];
    }
    let visible = decode_entities(&visible).split_whitespace().collect::<Vec<_>>().join(" ");
    if visible.is_empty() { Vec::new() } else { vec![Block::Paragraph(inline(&visible))] }
}

/// Se il paragrafo è fatto solo di immagini Markdown (anche dentro un link) le restituisce.
fn image_row(text: &str) -> Option<Vec<Img>> {
    let s = text.trim();
    let b = s.as_bytes();
    let mut items = Vec::new();
    let mut pos = 0;
    loop {
        while pos < b.len() && b[pos].is_ascii_whitespace() {
            pos += 1;
        }
        if pos >= b.len() {
            break;
        }
        if s[pos..].starts_with("![") {
            let (img, end) = md_image(s, pos)?;
            items.push(img);
            pos = end;
        } else if s[pos..].starts_with("[![") {
            let (mut img, end) = md_image(s, pos + 1)?;
            if b.get(end) != Some(&b']') || b.get(end + 1) != Some(&b'(') {
                return None;
            }
            let (href, end) = md_dest(s, end + 1)?;
            img.link = Some(href);
            items.push(img);
            pos = end;
        } else {
            return None;
        }
    }
    if items.is_empty() { None } else { Some(items) }
}

/// `![alt](src "titolo")` a partire da `pos`: immagine e posizione dopo la `)`.
fn md_image(s: &str, pos: usize) -> Option<(Img, usize)> {
    if !s[pos..].starts_with("![") {
        return None;
    }
    let b = s.as_bytes();
    let mut depth = 0;
    let close = (pos + 2..b.len()).find(|&k| match b[k] {
        b'[' => {
            depth += 1;
            false
        }
        b']' if depth == 0 => true,
        b']' => {
            depth -= 1;
            false
        }
        _ => false,
    })?;
    if b.get(close + 1) != Some(&b'(') {
        return None;
    }
    let (src, end) = md_dest(s, close + 1)?;
    let alt = inline(&s[pos + 2..close]).iter().map(|i| i.text.as_str()).collect();
    Some((Img { src, alt, ..Img::default() }, end))
}

/// Destinazione tra parentesi `(url "titolo")` con `(` in `open`: URL e posizione dopo la `)`.
fn md_dest(s: &str, open: usize) -> Option<(String, usize)> {
    let b = s.as_bytes();
    let skip_ws = |mut i: usize| {
        while i < b.len() && b[i].is_ascii_whitespace() {
            i += 1;
        }
        i
    };
    let mut i = skip_ws(open + 1);
    let dest;
    if b.get(i) == Some(&b'<') {
        let e = s[i + 1..].find('>')?;
        dest = &s[i + 1..i + 1 + e];
        i += e + 2;
    } else {
        let start = i;
        let mut depth = 0;
        while i < b.len() {
            match b[i] {
                b'(' => depth += 1,
                b')' if depth == 0 => break,
                b')' => depth -= 1,
                c if c.is_ascii_whitespace() => break,
                _ => {}
            }
            i += 1;
        }
        dest = &s[start..i];
    }
    i = skip_ws(i);
    if let Some(&q) = b.get(i).filter(|&&c| c == b'"' || c == b'\'' || c == b'(') {
        let close = if q == b'(' { b')' } else { q };
        let e = s[i + 1..].find(close as char)?;
        i = skip_ws(i + e + 2);
    }
    (b.get(i) == Some(&b')')).then(|| (decode_entities(dest), i + 1))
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

    fn images(b: &Block) -> (&[Img], bool) {
        match b {
            Block::Images { items, center } => (items, *center),
            other => panic!("atteso Images, trovato {other:?}"),
        }
    }

    #[test]
    fn badge_row_with_linked_images() {
        let b = parse("[![CI](https://github.com/o/r/actions/workflows/ci.yml/badge.svg)](https://github.com/o/r/actions) [![crates](https://img.shields.io/crates/v/x.svg)](https://crates.io/crates/x)\n![licenza](https://img.shields.io/badge/l-MIT-blue.svg)");
        assert_eq!(b.len(), 1);
        let (items, center) = images(&b[0]);
        assert!(!center);
        assert_eq!(items.len(), 3);
        assert_eq!(items[0].alt, "CI");
        assert_eq!(items[0].src, "https://github.com/o/r/actions/workflows/ci.yml/badge.svg");
        assert_eq!(items[0].link.as_deref(), Some("https://github.com/o/r/actions"));
        assert_eq!(items[1].link.as_deref(), Some("https://crates.io/crates/x"));
        assert_eq!(items[2].link, None);
    }

    #[test]
    fn single_image_with_title_and_spaces() {
        let b = parse("![logo](img/a.png \"Titolo\")\n\n![due](<img/con spazi.png>)");
        assert_eq!(b.len(), 2);
        let (items, _) = images(&b[0]);
        assert_eq!(items, &[Img { src: "img/a.png".into(), alt: "logo".into(), ..Img::default() }]);
        assert_eq!(images(&b[1]).0[0].src, "img/con spazi.png");
    }

    #[test]
    fn html_centered_image() {
        let b = parse("<p align=\"center\">\n  <img src=\"docs/a.svg\" width=\"680\" alt=\"Diagramma\">\n</p>\n\nDopo");
        assert_eq!(b.len(), 2);
        let (items, center) = images(&b[0]);
        assert!(center);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].src, "docs/a.svg");
        assert_eq!(items[0].alt, "Diagramma");
        assert_eq!(items[0].width, Some(680.0));
        assert_eq!(items[0].height, None);
        assert!(matches!(&b[1], Block::Paragraph(t) if plain(t) == "Dopo"));
    }

    #[test]
    fn html_linked_image_attributes() {
        let b = parse("<a href='https://x.io/?a=1&amp;b=2'><IMG SRC=pic.png Width=\"120px\" height=50% alt='a &quot;b&quot;'></a>");
        let (items, center) = images(&b[0]);
        assert!(!center);
        assert_eq!(items[0].src, "pic.png");
        assert_eq!(items[0].alt, "a \"b\"");
        assert_eq!(items[0].width, Some(120.0));
        assert_eq!(items[0].height, None);
        assert_eq!(items[0].link.as_deref(), Some("https://x.io/?a=1&b=2"));
    }

    #[test]
    fn paragraph_mixing_text_and_image_stays_paragraph() {
        let b = parse("Ecco ![alt](a.png) nel testo");
        assert_eq!(b.len(), 1);
        assert!(matches!(&b[0], Block::Paragraph(t) if plain(t) == "Ecco alt nel testo"));
    }

    #[test]
    fn html_without_images_keeps_text_only() {
        let b = parse("<div>\n<p align=\"center\">\n</p>\n<br>\n</div>\n\n<p>Ciao <b>mondo</b> &amp; co</p>");
        assert_eq!(b.len(), 1);
        assert!(matches!(&b[0], Block::Paragraph(t) if plain(t) == "Ciao mondo & co"));
    }

    #[test]
    fn mermaid_fence_stays_code() {
        let b = parse("```mermaid\ngraph TD\n  A[<img src=\"x\">] --> B\n```");
        assert_eq!(b, vec![Block::Code { lang: "mermaid".into(), text: "graph TD\n  A[<img src=\"x\">] --> B".into() }]);
    }
}
