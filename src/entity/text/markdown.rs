//! Parser Markdown scritto a mano, per l'anteprima dell'editor.
//!
//! Copre ciò che serve a leggere README e note in stile GitHub: titoli ATX e setext (con
//! l'ancora `#titolo` come su GitHub), paragrafi con a capo forzato, elenchi puntati e numerati
//! annidati, liste di attività, blocchi di codice recintati e rientrati, citazioni annidate,
//! avvisi GitHub (`> [!NOTE]`…), linee orizzontali, tabelle con allineamento delle colonne,
//! `<details>`/`<summary>`, note a piè di pagina e link di riferimento. In linea: `codice`,
//! **grassetto**, *corsivo*, ~~barrato~~, link (anche automatici), immagini (testo
//! alternativo), entità e i tag HTML in linea più comuni (`<b>`, `<br>`, `<kbd>`…).
//!
//! Il documento è un albero di [`Node`]: ogni nodo porta la riga del sorgente da cui nasce
//! (0 = prima riga), per lo scorrimento sincronizzato fra testo e anteprima.
//!
//! Le immagini che stanno da sole in un paragrafo (`![alt](src)`, `[![alt](src)](href)`) e i
//! blocchi HTML con tag `<img>` (tipici dei README: `<p align="center"><img ...></p>`)
//! diventano un blocco [`Block::Images`]; gli altri blocchi HTML perdono i tag e restano
//! come testo. Non è un parser HTML completo: solo ciò che serve a leggere i README.

use std::collections::HashMap;

/// Tratto di testo con uno stile uniforme.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Inline {
    pub text: String,
    pub bold: bool,
    pub italic: bool,
    pub code: bool,
    pub strike: bool,
    /// Destinazione se il tratto è un link: URL, `#ancora` (titolo dello stesso documento) o
    /// `^etichetta` (nota a piè di pagina).
    pub link: Option<String>,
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

/// Allineamento di una colonna di tabella (`:---`, `:---:`, `---:`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    None,
    Left,
    Center,
    Right,
}

/// Tipo di avviso GitHub (`> [!NOTE]`…).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AlertKind {
    Note,
    Tip,
    Important,
    Warning,
    Caution,
}

/// Blocco con la riga del sorgente da cui comincia.
#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    pub line: usize,
    pub block: Block,
}

/// Elemento di elenco: blocchi propri (paragrafi, sotto-elenchi, codice…).
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub line: usize,
    /// Lista di attività: `Some(fatto)` per `- [ ]` / `- [x]`.
    pub task: Option<bool>,
    pub body: Vec<Node>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Table {
    pub align: Vec<Align>,
    pub head: Vec<Vec<Inline>>,
    pub rows: Vec<Vec<Vec<Inline>>>,
    /// Riga del sorgente di ogni riga del corpo.
    pub row_lines: Vec<usize>,
}

/// Nota a piè di pagina (`[^etichetta]: testo`), numerata nell'ordine delle definizioni.
#[derive(Clone, Debug, PartialEq)]
pub struct Footnote {
    pub line: usize,
    pub label: String,
    pub number: usize,
    pub body: Vec<Node>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Block {
    /// Titolo: livello 1-6, testo e ancora in stile GitHub (`#come-qui`).
    Heading { level: u8, content: Vec<Inline>, anchor: String },
    Paragraph(Vec<Inline>),
    /// Elenco: `start` = numero del primo elemento negli elenchi numerati.
    List { start: Option<u32>, items: Vec<Item> },
    /// Blocco di codice: linguaggio dichiarato dopo la recinzione (vuoto se assente) e testo.
    Code { lang: String, text: String },
    Quote(Vec<Node>),
    Alert { kind: AlertKind, body: Vec<Node> },
    Rule,
    Table(Table),
    /// Riga di immagini (badge dei README, figure): una o più immagini affiancate.
    /// `center`: blocco HTML con `align="center"` (es. `<p align="center">`).
    Images { items: Vec<Img>, center: bool },
    /// `<details>` richiudibile; `open` = aperto all'inizio (attributo `open`).
    Details { summary: Vec<Inline>, open: bool, body: Vec<Node> },
    /// Note a piè di pagina, in fondo al documento.
    Footnotes(Vec<Footnote>),
}

/// Contesto del documento: definizioni raccolte prima del parsing dei blocchi.
#[derive(Default)]
struct Ctx {
    /// Link di riferimento: etichetta minuscola → URL.
    refs: HashMap<String, String>,
    /// Note: etichetta minuscola → numero.
    notes: HashMap<String, usize>,
    footnotes: Vec<Footnote>,
    /// Ancore già usate (per i duplicati `-1`, `-2`).
    slugs: HashMap<String, usize>,
}

/// Righe con il loro numero nel sorgente.
type Lines = [(usize, String)];

/// Divide il documento in blocchi.
pub fn parse(src: &str) -> Vec<Node> {
    let lines: Vec<(usize, String)> = src.split('\n').enumerate().map(|(i, l)| (i, l.strip_suffix('\r').unwrap_or(l).to_string())).collect();
    let mut ctx = Ctx::default();
    prescan(&lines, &mut ctx);
    let mut out = blocks(&lines, &mut ctx);
    if !ctx.footnotes.is_empty() {
        let mut notes = std::mem::take(&mut ctx.footnotes);
        notes.sort_by_key(|f| f.number);
        let line = notes.iter().map(|f| f.line).max().unwrap_or(0);
        out.push(Node { line, block: Block::Footnotes(notes) });
    }
    out
}

/// Testo semplice di una sequenza di tratti.
pub fn plain(inl: &[Inline]) -> String {
    inl.iter().map(|i| i.text.as_str()).collect()
}

/// Ancora di un titolo come su GitHub: minuscole, spazi → `-`, punteggiatura tolta.
pub fn slug(text: &str) -> String {
    text.trim()
        .to_lowercase()
        .chars()
        .filter_map(|c| match c {
            ' ' => Some('-'),
            '-' | '_' => Some(c),
            c if c.is_alphanumeric() => Some(c),
            _ => None,
        })
        .collect()
}

fn anchor(ctx: &mut Ctx, inl: &[Inline]) -> String {
    let base = slug(&plain(inl));
    let n = ctx.slugs.entry(base.clone()).or_insert(0);
    let a = if *n == 0 { base } else { format!("{base}-{n}") };
    *n += 1;
    a
}

/// Raccoglie le definizioni di link di riferimento e di note (fuori dai blocchi di codice).
fn prescan(lines: &Lines, ctx: &mut Ctx) {
    let mut fence: Option<(char, usize)> = None;
    for (_, l) in lines {
        let t = l.trim();
        if let Some((c, n)) = fence {
            if closes(t, c, n) {
                fence = None;
            }
            continue;
        }
        if let Some(f) = fence_of(t) {
            fence = Some(f);
            continue;
        }
        if leading_width(l) >= 4 {
            continue;
        }
        if let Some((label, _)) = footnote_def(t) {
            let n = ctx.notes.len() + 1;
            ctx.notes.entry(label.to_lowercase()).or_insert(n);
        } else if let Some((label, url)) = ref_def(t) {
            ctx.refs.entry(label.to_lowercase()).or_insert(url);
        }
    }
}

/// `[^etichetta]: testo` → (etichetta, testo).
fn footnote_def(t: &str) -> Option<(String, &str)> {
    let rest = t.strip_prefix("[^")?;
    let close = rest.find("]:")?;
    let label = &rest[..close];
    if label.is_empty() || label.contains(char::is_whitespace) || label.contains(']') {
        return None;
    }
    Some((label.to_string(), rest[close + 2..].trim()))
}

/// `[etichetta]: url "titolo"` → (etichetta, url).
fn ref_def(t: &str) -> Option<(String, String)> {
    let rest = t.strip_prefix('[')?;
    if rest.starts_with('^') {
        return None;
    }
    let close = rest.find("]:")?;
    let label = &rest[..close];
    if label.trim().is_empty() || label.contains(['[', ']']) {
        return None;
    }
    let dest = rest[close + 2..].split_whitespace().next()?;
    let dest = dest.strip_prefix('<').and_then(|d| d.strip_suffix('>')).unwrap_or(dest);
    Some((label.trim().to_string(), decode_entities(dest)))
}

/// Inizio di un blocco che interrompe un paragrafo o una continuazione pigra.
fn is_block_start(t: &str) -> bool {
    heading(t).is_some() || fence_of(t).is_some() || t.starts_with('>') || is_rule(t) || list_marker(t).is_some_and(|(_, off)| off < t.len())
}

/// Prima riga non vuota a partire da `from`.
fn next_nonblank(lines: &Lines, from: usize) -> Option<usize> {
    (from..lines.len()).find(|&k| !lines[k].1.trim().is_empty())
}

/// Chiude il paragrafo in corso (o lo trasforma in riga di immagini).
fn flush_para(out: &mut Vec<Node>, para: &mut Vec<&str>, line: usize, ctx: &Ctx) {
    if para.is_empty() {
        return;
    }
    let text = para.join("\n");
    para.clear();
    let block = match image_row(&text) {
        Some(items) => Block::Images { items, center: false },
        None => Block::Paragraph(inline_ctx(text.trim_end(), ctx)),
    };
    out.push(Node { line, block });
}

fn blocks(lines: &Lines, ctx: &mut Ctx) -> Vec<Node> {
    let mut out = Vec::new();
    let mut para: Vec<&str> = Vec::new();
    let mut para_line = 0;
    let n = lines.len();
    let mut i = 0;
    while i < n {
        let ln = lines[i].0;
        let raw = lines[i].1.as_str();
        let line = raw.trim_end();
        let t = line.trim_start();
        let indent = leading_width(line);

        if t.is_empty() {
            flush_para(&mut out, &mut para, para_line, ctx);
            i += 1;
            continue;
        }
        if indent >= 4 {
            if !para.is_empty() {
                para.push(raw.trim_start());
                i += 1;
                continue;
            }
            // Codice rientrato: righe con almeno 4 spazi (e righe vuote in mezzo).
            let (mut end, mut j) = (i, i);
            while j < n {
                let l = &lines[j].1;
                if l.trim().is_empty() {
                    j += 1;
                } else if leading_width(l) >= 4 {
                    end = j;
                    j += 1;
                } else {
                    break;
                }
            }
            let text = lines[i..=end].iter().map(|(_, l)| dedent(l, 4)).collect::<Vec<_>>().join("\n");
            out.push(Node { line: ln, block: Block::Code { lang: String::new(), text } });
            i = end + 1;
            continue;
        }
        // Blocco di codice recintato.
        if let Some((fc, fl)) = fence_of(t) {
            flush_para(&mut out, &mut para, para_line, ctx);
            let lang = t[fl..].split_whitespace().next().unwrap_or("").to_string();
            let mut code = Vec::new();
            let mut j = i + 1;
            while j < n && !closes(lines[j].1.trim(), fc, fl) {
                code.push(dedent(&lines[j].1, indent));
                j += 1;
            }
            if j >= n {
                // Recinzione non chiusa: le righe vuote finali non fanno parte del codice.
                while code.last().is_some_and(|l| l.trim().is_empty()) {
                    code.pop();
                }
            }
            out.push(Node { line: ln, block: Block::Code { lang, text: code.join("\n") } });
            i = j + 1;
            continue;
        }
        // Nota a piè di pagina: `[^x]: testo` con le righe rientrate che seguono.
        if let Some((label, rest)) = footnote_def(t) {
            flush_para(&mut out, &mut para, para_line, ctx);
            let mut body = vec![(ln, rest.to_string())];
            let mut j = i + 1;
            while j < n {
                let l = &lines[j].1;
                if l.trim().is_empty() {
                    match next_nonblank(lines, j) {
                        Some(k) if leading_width(&lines[k].1) >= 4 => body.push((lines[j].0, String::new())),
                        _ => break,
                    }
                } else if leading_width(l) >= 2 {
                    body.push((lines[j].0, dedent(l, 4)));
                } else if !lines[j - 1].1.trim().is_empty() && !is_block_start(l.trim_start()) && footnote_def(l.trim_start()).is_none() {
                    body.push((lines[j].0, l.trim_start().to_string()));
                } else {
                    break;
                }
                j += 1;
            }
            let key = label.to_lowercase();
            let next = ctx.notes.len() + 1;
            let number = *ctx.notes.entry(key).or_insert(next);
            let parsed = blocks(&body, ctx);
            if !ctx.footnotes.iter().any(|f| f.number == number) {
                ctx.footnotes.push(Footnote { line: ln, label, number, body: parsed });
            }
            i = j;
            continue;
        }
        // Definizione di link di riferimento: non si mostra.
        if para.is_empty() && ref_def(t).is_some() {
            i += 1;
            continue;
        }
        // Blocco HTML: `<details>` fino alla chiusura, gli altri fino alla riga vuota.
        if para.is_empty() && is_html_start(t) {
            if t.len() >= 8 && t[..8].eq_ignore_ascii_case("<details") {
                let (node, next) = details(lines, i, ctx);
                out.push(node);
                i = next;
                continue;
            }
            let mut group = vec![t.to_string()];
            let mut j = i + 1;
            while j < n {
                let nt = lines[j].1.trim();
                if nt.is_empty() || fence_of(nt).is_some() {
                    break;
                }
                group.push(nt.to_string());
                j += 1;
            }
            out.extend(html_block(&group.join("\n")).into_iter().map(|block| Node { line: ln, block }));
            i = j;
            continue;
        }
        // Titolo setext: riga di = o - sotto un paragrafo.
        if !para.is_empty() && (t.chars().all(|c| c == '=') || (t.len() >= 2 && t.chars().all(|c| c == '-'))) {
            let level = if t.starts_with('=') { 1 } else { 2 };
            let text = para.join("\n");
            para.clear();
            let content = inline_ctx(text.trim(), ctx);
            let anchor = anchor(ctx, &content);
            out.push(Node { line: para_line, block: Block::Heading { level, content, anchor } });
            i += 1;
            continue;
        }
        // Tabella: riga con `|` seguita dalla riga dei delimitatori.
        if t.contains('|')
            && let Some(align) = lines.get(i + 1).and_then(|(_, l)| delimiter_row(l.trim()))
        {
            let head = split_row(t);
            if head.len() == align.len() {
                flush_para(&mut out, &mut para, para_line, ctx);
                let cols = align.len();
                let mut rows = Vec::new();
                let mut row_lines = Vec::new();
                let mut j = i + 2;
                while j < n {
                    let lt = lines[j].1.trim();
                    if lt.is_empty() || !lt.contains('|') || (!lt.starts_with('|') && is_block_start(lt)) {
                        break;
                    }
                    let mut cells = split_row(lt);
                    cells.resize(cols, String::new());
                    rows.push(cells.iter().map(|c| inline_ctx(c, ctx)).collect());
                    row_lines.push(lines[j].0);
                    j += 1;
                }
                let head = head.iter().map(|c| inline_ctx(c, ctx)).collect();
                out.push(Node { line: ln, block: Block::Table(Table { align, head, rows, row_lines }) });
                i = j;
                continue;
            }
        }
        if is_rule(t) {
            flush_para(&mut out, &mut para, para_line, ctx);
            out.push(Node { line: ln, block: Block::Rule });
            i += 1;
            continue;
        }
        if let Some((level, text)) = heading(t) {
            flush_para(&mut out, &mut para, para_line, ctx);
            let content = inline_ctx(text, ctx);
            let anchor = anchor(ctx, &content);
            out.push(Node { line: ln, block: Block::Heading { level, content, anchor } });
            i += 1;
            continue;
        }
        if t.starts_with('>') {
            flush_para(&mut out, &mut para, para_line, ctx);
            let mut inner: Vec<(usize, String)> = Vec::new();
            let mut j = i;
            while j < n {
                let l = &lines[j].1;
                let lt = l.trim_start();
                if lt.trim().is_empty() {
                    break;
                }
                if let Some(rest) = lt.strip_prefix('>') {
                    inner.push((lines[j].0, rest.strip_prefix(' ').unwrap_or(rest).to_string()));
                } else if inner.last().is_some_and(|(_, s)| !s.trim().is_empty()) && !is_block_start(lt) {
                    // Continuazione pigra del paragrafo citato.
                    inner.push((lines[j].0, lt.to_string()));
                } else {
                    break;
                }
                j += 1;
            }
            let alert = inner.first().and_then(|(_, s)| alert_kind(s.trim()));
            let block = match alert {
                Some((kind, rest)) => {
                    let mut body_lines = inner[1..].to_vec();
                    if !rest.is_empty() {
                        body_lines.insert(0, (inner[0].0, rest.to_string()));
                    }
                    Block::Alert { kind, body: blocks(&body_lines, ctx) }
                }
                None => Block::Quote(blocks(&inner, ctx)),
            };
            out.push(Node { line: ln, block });
            i = j;
            continue;
        }
        // Elenco (un marcatore vuoto non interrompe un paragrafo).
        if let Some((_, off)) = list_marker(t)
            && (para.is_empty() || off < t.len())
        {
            flush_para(&mut out, &mut para, para_line, ctx);
            let (start, items, next) = list(lines, i, ctx);
            out.push(Node { line: ln, block: Block::List { start, items } });
            i = next;
            continue;
        }
        if para.is_empty() {
            para_line = ln;
        }
        para.push(raw.trim_start());
        i += 1;
    }
    flush_para(&mut out, &mut para, para_line, ctx);
    out
}

/// Elenco a partire dalla riga `i` (un marcatore): numero iniziale, elementi, riga successiva.
fn list(lines: &Lines, mut i: usize, ctx: &mut Ctx) -> (Option<u32>, Vec<Item>, usize) {
    let n = lines.len();
    let start = list_marker(lines[i].1.trim_start()).and_then(|(num, _)| num);
    let ordered = start.is_some();
    let mut items = Vec::new();
    loop {
        let raw = lines[i].1.trim_end();
        let mi = leading_width(raw);
        let t = raw.trim_start();
        let Some((_, off)) = list_marker(t) else { break };
        // Colonna del contenuto: le righe rientrate almeno fin lì appartengono all'elemento.
        let c = mi + off;
        let mut content = t[off..].to_string();
        let mut task = None;
        for (pfx, done) in [("[ ]", false), ("[x]", true), ("[X]", true)] {
            if let Some(r) = content.strip_prefix(pfx)
                && (r.is_empty() || r.starts_with(' '))
            {
                task = Some(done);
                content = r.trim_start().to_string();
                break;
            }
        }
        let mut body = vec![(lines[i].0, content)];
        let mut j = i + 1;
        while j < n {
            let l = &lines[j].1;
            if l.trim().is_empty() {
                match next_nonblank(lines, j) {
                    Some(k) if leading_width(&lines[k].1) >= c => {
                        body.push((lines[j].0, String::new()));
                        j += 1;
                        continue;
                    }
                    _ => break,
                }
            }
            let ind = leading_width(l);
            let lt = l.trim_start();
            if ind >= c {
                body.push((lines[j].0, dedent(l, c)));
            } else if ind > mi && list_marker(lt).is_some() {
                // Sotto-elenco rientrato meno del contenuto (`1. a` / `  - b`): lo si accetta.
                body.push((lines[j].0, dedent(l, ind)));
            } else if !lines[j - 1].1.trim().is_empty() && !is_block_start(lt) && !lt.starts_with('|') {
                // Continuazione pigra del paragrafo.
                body.push((lines[j].0, lt.to_string()));
            } else {
                break;
            }
            j += 1;
        }
        items.push(Item { line: lines[i].0, task, body: blocks(&body, ctx) });
        // Elemento successivo dello stesso elenco, anche dopo righe vuote.
        if let Some(k) = next_nonblank(lines, j) {
            let l = &lines[k].1;
            let lt = l.trim_start();
            if leading_width(l) < 4
                && !is_rule(lt)
                && let Some((num, _)) = list_marker(lt)
                && num.is_some() == ordered
            {
                i = k;
                continue;
            }
        }
        return (start, items, j);
    }
    (start, items, i + 1)
}

/// `<details>` dalla riga `i` fino al `</details>` corrispondente: nodo e riga successiva.
fn details(lines: &Lines, i: usize, ctx: &mut Ctx) -> (Node, usize) {
    let mut depth = 0i32;
    let mut end = lines.len() - 1;
    for (k, (_, l)) in lines.iter().enumerate().skip(i) {
        let low = l.to_ascii_lowercase();
        depth += low.matches("<details").count() as i32;
        depth -= low.matches("</details").count() as i32;
        if depth <= 0 {
            end = k;
            break;
        }
    }
    let nums: Vec<usize> = lines[i..=end].iter().map(|(n, _)| *n).collect();
    let joined = lines[i..=end].iter().map(|(_, l)| l.as_str()).collect::<Vec<_>>().join("\n");
    // Le minuscole ASCII non cambiano le posizioni in byte.
    let low = joined.to_ascii_lowercase();
    let open_start = low.find("<details").unwrap_or(0);
    let open_end = tag_end(&joined, open_start).unwrap_or(joined.len().saturating_sub(1));
    let open = tag_attrs(&joined[(open_start + 1).min(open_end)..open_end]).iter().any(|(n, _)| n == "open");
    let close = low.rfind("</details").filter(|&c| c > open_end).unwrap_or(joined.len());
    let mut body_start = (open_end + 1).min(close);
    let mut summary = Vec::new();
    if let Some(s) = low[body_start..close].find("<summary")
        && low[body_start..body_start + s].trim().is_empty()
    {
        let s = body_start + s;
        if let Some(se) = tag_end(&joined, s).filter(|&e| e < close) {
            let cl = low[se..close].find("</summary").map(|e| se + e);
            let text_end = cl.unwrap_or(se + 1);
            summary = inline(joined[se + 1..text_end].trim());
            body_start = match cl {
                Some(e) => tag_end(&joined, e).map_or(close, |x| x + 1).min(close),
                None => se + 1,
            };
        }
    }
    let first = joined[..body_start].matches('\n').count();
    let body_lines: Vec<(usize, String)> =
        joined[body_start..close].split('\n').enumerate().map(|(k, s)| (nums[(first + k).min(nums.len() - 1)], s.to_string())).collect();
    let body = blocks(&body_lines, ctx);
    (Node { line: lines[i].0, block: Block::Details { summary, open, body } }, end + 1)
}

/// `[!NOTE]` (anche minuscolo) all'inizio di una citazione: tipo e testo dopo la marca.
fn alert_kind(s: &str) -> Option<(AlertKind, &str)> {
    let rest = s.strip_prefix("[!")?;
    let close = rest.find(']')?;
    let kind = match rest[..close].to_ascii_uppercase().as_str() {
        "NOTE" => AlertKind::Note,
        "TIP" => AlertKind::Tip,
        "IMPORTANT" => AlertKind::Important,
        "WARNING" => AlertKind::Warning,
        "CAUTION" => AlertKind::Caution,
        _ => return None,
    };
    Some((kind, rest[close + 1..].trim()))
}

/// Riga dei delimitatori di una tabella (`|---|:---:|`): allineamenti delle colonne.
fn delimiter_row(s: &str) -> Option<Vec<Align>> {
    if !s.contains('|') {
        return None;
    }
    let cells = split_row(s);
    if cells.is_empty() {
        return None;
    }
    cells
        .iter()
        .map(|c| {
            let c = c.trim();
            let left = c.starts_with(':');
            let right = c.ends_with(':') && c.len() > 1;
            let dashes = c.trim_start_matches(':').trim_end_matches(':');
            if dashes.is_empty() || !dashes.chars().all(|ch| ch == '-') {
                return None;
            }
            Some(match (left, right) {
                (true, true) => Align::Center,
                (true, false) => Align::Left,
                (false, true) => Align::Right,
                (false, false) => Align::None,
            })
        })
        .collect()
}

/// Celle di una riga di tabella: `|` iniziale e finale facoltativi; `\|` e `|` dentro il
/// `codice` non separano.
fn split_row(s: &str) -> Vec<String> {
    let s = s.trim();
    let s = s.strip_prefix('|').unwrap_or(s);
    let s = if s.ends_with('|') && !s.ends_with("\\|") { &s[..s.len() - 1] } else { s };
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut ticks = 0usize;
    let chars: Vec<char> = s.chars().collect();
    let mut k = 0;
    while k < chars.len() {
        let c = chars[k];
        if c == '\\' && chars.get(k + 1) == Some(&'|') {
            cur.push_str("\\|");
            k += 2;
            continue;
        }
        if c == '`' {
            let run = chars[k..].iter().take_while(|&&x| x == '`').count();
            if ticks == 0 {
                // Apre solo se più avanti c'è la chiusura.
                let rest: String = chars[k + run..].iter().collect();
                if rest.contains(&"`".repeat(run)) {
                    ticks = run;
                }
            } else if run == ticks {
                ticks = 0;
            }
            cur.extend(std::iter::repeat_n('`', run));
            k += run;
            continue;
        }
        if c == '|' && ticks == 0 {
            out.push(cur.trim().to_string());
            cur.clear();
        } else {
            cur.push(c);
        }
        k += 1;
    }
    out.push(cur.trim().to_string());
    out
}

/// Larghezza del rientro (tab = 4 spazi).
fn leading_width(line: &str) -> usize {
    let mut w = 0;
    for c in line.chars() {
        match c {
            ' ' => w += 1,
            '\t' => w += 4 - w % 4,
            _ => break,
        }
    }
    w
}

/// Toglie fino a `cols` colonne di rientro.
fn dedent(line: &str, cols: usize) -> String {
    let mut w = 0;
    for (i, c) in line.char_indices() {
        if w >= cols {
            return line[i..].to_string();
        }
        match c {
            ' ' => w += 1,
            '\t' => {
                let nw = w + 4 - w % 4;
                if nw > cols {
                    // Tab tolto in parte: il resto diventa spazi.
                    return format!("{}{}", " ".repeat(nw - cols), &line[i + 1..]);
                }
                w = nw;
            }
            _ => return line[i..].to_string(),
        }
    }
    String::new()
}

/// Recinzione di apertura: carattere (` o ~) e lunghezza (≥ 3).
fn fence_of(trimmed: &str) -> Option<(char, usize)> {
    let c = trimmed.chars().next().filter(|&c| c == '`' || c == '~')?;
    let n = trimmed.chars().take_while(|&x| x == c).count();
    if n < 3 || (c == '`' && trimmed[n..].contains('`')) {
        return None;
    }
    Some((c, n))
}

/// La riga (senza spazi ai lati) chiude una recinzione `c` lunga `n`?
fn closes(t: &str, c: char, n: usize) -> bool {
    !t.is_empty() && t.chars().all(|x| x == c) && t.chars().count() >= n
}

fn is_rule(trimmed: &str) -> bool {
    let compact: String = trimmed.chars().filter(|c| !c.is_whitespace()).collect();
    compact.len() >= 3 && ['-', '*', '_'].iter().any(|&m| compact.chars().all(|c| c == m))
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
    let text = rest.trim();
    let stripped = text.trim_end_matches('#');
    let text = if stripped.is_empty() || stripped.ends_with(' ') { stripped.trim_end() } else { text };
    Some((level as u8, text))
}

/// Marcatore di elenco: (numero se ordinato, byte fino al contenuto compresi gli spazi).
fn list_marker(t: &str) -> Option<(Option<u32>, usize)> {
    let b = t.as_bytes();
    let (num, mlen) = if matches!(b.first(), Some(b'-' | b'*' | b'+')) {
        (None, 1)
    } else {
        let d = b.iter().take_while(|c| c.is_ascii_digit()).count();
        if !(1..=9).contains(&d) || !matches!(b.get(d), Some(b'.' | b')')) {
            return None;
        }
        (Some(t[..d].parse().ok()?), d + 1)
    };
    match b.get(mlen) {
        None => Some((num, mlen)),
        Some(b' ' | b'\t') => {
            let sp = b[mlen..].iter().take_while(|&&c| c == b' ' || c == b'\t').count();
            // Più di 4 spazi: codice rientrato dentro l'elemento, il contenuto parte dopo 1 spazio.
            let sp = if sp > 4 || mlen + sp == b.len() { 1 } else { sp };
            Some((num, mlen + sp))
        }
        _ => None,
    }
}

// ---------------------------------------------------------------------------------------------
// In linea
// ---------------------------------------------------------------------------------------------

/// Stile corrente durante l'analisi in linea.
#[derive(Clone, Default, PartialEq)]
struct St {
    bold: bool,
    italic: bool,
    strike: bool,
    link: Option<String>,
}

/// Analizza gli stili in linea (senza link di riferimento né note).
pub fn inline(src: &str) -> Vec<Inline> {
    inline_ctx(src, &Ctx::default())
}

fn push_run(out: &mut Vec<Inline>, cur: &mut String, st: &St) {
    if cur.is_empty() {
        return;
    }
    let text = std::mem::take(cur);
    if let Some(last) = out.last_mut()
        && !last.code
        && last.bold == st.bold
        && last.italic == st.italic
        && last.strike == st.strike
        && last.link == st.link
    {
        last.text.push_str(&text);
        return;
    }
    out.push(Inline { text, bold: st.bold, italic: st.italic, code: false, strike: st.strike, link: st.link.clone() });
}

fn push_code(out: &mut Vec<Inline>, text: String, st: &St) {
    out.push(Inline { text, bold: st.bold, italic: st.italic, code: true, strike: st.strike, link: st.link.clone() });
}

/// Link nudo (`https://…`, `www.…`) che comincia in `i`: lunghezza in caratteri.
fn bare_url(chars: &[char], i: usize) -> Option<usize> {
    if i > 0 && (chars[i - 1].is_alphanumeric() || chars[i - 1] == '/') {
        return None;
    }
    let rest: String = chars[i..chars.len().min(i + 8)].iter().collect();
    if !(rest.starts_with("https://") || rest.starts_with("http://") || rest.starts_with("www.")) {
        return None;
    }
    let mut end = i;
    while end < chars.len() && !chars[end].is_whitespace() && chars[end] != '<' {
        end += 1;
    }
    // Punteggiatura finale e parentesi chiuse non aperte restano fuori.
    while end > i {
        let c = chars[end - 1];
        if ".,;:!?*_~'\"".contains(c) {
            end -= 1;
        } else if c == ')' && chars[i..end].iter().filter(|&&x| x == '(').count() < chars[i..end].iter().filter(|&&x| x == ')').count() {
            end -= 1;
        } else {
            break;
        }
    }
    let len = end - i;
    let min = if rest.starts_with("www.") { 5 } else { 9 };
    (len >= min).then_some(len)
}

fn inline_ctx(src: &str, ctx: &Ctx) -> Vec<Inline> {
    let chars: Vec<char> = src.chars().collect();
    let mut out: Vec<Inline> = Vec::new();
    let mut cur = String::new();
    let mut st = St::default();
    let mut i = 0;

    while i < chars.len() {
        let c = chars[i];
        // Fine riga: a capo forzato con due spazi o `\` prima, altrimenti spazio.
        if c == '\n' {
            let hard = cur.ends_with("  ");
            while cur.ends_with(' ') {
                cur.pop();
            }
            cur.push(if hard { '\n' } else { ' ' });
            i += 1;
            continue;
        }
        if c == '\\' && chars.get(i + 1) == Some(&'\n') {
            cur.push('\n');
            i += 2;
            continue;
        }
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
                push_run(&mut out, &mut cur, &st);
                let code: String = chars[i + ticks..end].iter().map(|&c| if c == '\n' { ' ' } else { c }).collect();
                let code = if code.len() > 2 && code.starts_with(' ') && code.ends_with(' ') && !code.trim().is_empty() {
                    code[1..code.len() - 1].to_string()
                } else {
                    code
                };
                push_code(&mut out, code, &st);
                i = end + ticks;
                continue;
            }
            cur.extend(std::iter::repeat_n('`', ticks));
            i += ticks;
            continue;
        }
        // Rimando a una nota: [^etichetta].
        if c == '[' && chars.get(i + 1) == Some(&'^')
            && let Some(close) = find_bracket(&chars, i + 1)
        {
            let label: String = chars[i + 2..close].iter().collect();
            if let Some(n) = ctx.notes.get(&label.to_lowercase()) {
                push_run(&mut out, &mut cur, &st);
                let mut s = st.clone();
                s.link = Some(format!("^{label}"));
                cur.push_str(&format!("[{n}]"));
                push_run(&mut out, &mut cur, &s);
                i = close + 1;
                continue;
            }
        }
        // Link e immagini: [testo](url), [testo][rif], [rif][], [rif] / ![alt](url).
        if c == '[' || (c == '!' && chars.get(i + 1) == Some(&'[')) {
            let image = c == '!';
            let start = if image { i + 2 } else { i + 1 };
            if let Some(close) = find_bracket(&chars, start) {
                let label: String = chars[start..close].iter().collect();
                let mut dest: Option<(String, usize)> = None;
                if chars.get(close + 1) == Some(&'(') {
                    let tail: String = chars[close + 1..].iter().collect();
                    if let Some((url, end)) = md_dest(&tail, 0) {
                        dest = Some((url, close + 1 + tail[..end].chars().count()));
                    }
                } else if chars.get(close + 1) == Some(&'[')
                    && let Some(rc) = find_bracket(&chars, close + 2)
                {
                    let r: String = chars[close + 2..rc].iter().collect();
                    let key = if r.trim().is_empty() { label.clone() } else { r };
                    if let Some(url) = ctx.refs.get(&key.trim().to_lowercase()) {
                        dest = Some((url.clone(), rc + 1));
                    }
                } else if let Some(url) = ctx.refs.get(&label.trim().to_lowercase()) {
                    dest = Some((url.clone(), close + 1));
                }
                if let Some((url, end)) = dest {
                    push_run(&mut out, &mut cur, &st);
                    let mut parts = inline_ctx(&label, ctx);
                    if image {
                        // Immagine in mezzo al testo: resta il testo alternativo.
                        parts = vec![Inline { text: plain(&parts), ..Inline::default() }];
                    }
                    for mut part in parts {
                        part.bold |= st.bold;
                        part.italic |= st.italic;
                        part.strike |= st.strike;
                        part.link = Some(url.clone());
                        out.push(part);
                    }
                    i = end;
                    continue;
                }
            }
        }
        // Autolink <https://…> e tag HTML in linea.
        if c == '<' {
            if let Some(end) = chars[i + 1..].iter().position(|&x| x == '>').map(|p| i + 1 + p) {
                let inner: String = chars[i + 1..end].iter().collect();
                let is_url = (inner.contains("://") || inner.starts_with("mailto:")) && !inner.contains(char::is_whitespace);
                let is_mail = !inner.contains(char::is_whitespace) && inner.contains('@') && !inner.contains(['/', ':']) && !inner.starts_with('@');
                if is_url || is_mail {
                    push_run(&mut out, &mut cur, &st);
                    let mut s = st.clone();
                    s.link = Some(if is_mail { format!("mailto:{inner}") } else { inner.clone() });
                    cur.push_str(&inner);
                    push_run(&mut out, &mut cur, &s);
                    i = end + 1;
                    continue;
                }
            }
            if let Some(n) = inline_tag(&chars, i, &mut out, &mut cur, &mut st) {
                i = n;
                continue;
            }
        }
        // Entità HTML.
        if c == '&'
            && let Some(semi) = chars[i + 1..chars.len().min(i + 12)].iter().position(|&x| x == ';').map(|p| i + 1 + p)
        {
            let name: String = chars[i + 1..semi].iter().collect();
            if let Some(d) = entity(&name) {
                cur.push(d);
                i = semi + 1;
                continue;
            }
        }
        // Link nudi.
        if st.link.is_none()
            && (c == 'h' || c == 'w')
            && let Some(len) = bare_url(&chars, i)
        {
            push_run(&mut out, &mut cur, &st);
            let url: String = chars[i..i + len].iter().collect();
            let mut s = st.clone();
            s.link = Some(if url.starts_with("www.") { format!("https://{url}") } else { url.clone() });
            cur.push_str(&url);
            push_run(&mut out, &mut cur, &s);
            i += len;
            continue;
        }
        // Barrato: ~~.
        if c == '~' && chars.get(i + 1) == Some(&'~') {
            let opening = !st.strike;
            if delimiter_ok(&chars, i, 2, opening, c) {
                push_run(&mut out, &mut cur, &st);
                st.strike = !st.strike;
                i += 2;
                continue;
            }
        }
        // Grassetto: ** o __.
        if (c == '*' || c == '_') && chars.get(i + 1) == Some(&c) {
            let opening = !st.bold;
            if delimiter_ok(&chars, i, 2, opening, c) {
                push_run(&mut out, &mut cur, &st);
                st.bold = !st.bold;
                i += 2;
                continue;
            }
        }
        // Corsivo: * o _.
        if c == '*' || c == '_' {
            let opening = !st.italic;
            if delimiter_ok(&chars, i, 1, opening, c) {
                push_run(&mut out, &mut cur, &st);
                st.italic = !st.italic;
                i += 1;
                continue;
            }
        }
        cur.push(c);
        i += 1;
    }
    push_run(&mut out, &mut cur, &st);
    out
}

/// Tag HTML in linea che comincia in `i` (`<b>`, `</em>`, `<br>`, `<kbd>…</kbd>`, `<a href>`…):
/// aggiorna lo stile e restituisce la posizione dopo il tag; `None` se non è un tag noto.
fn inline_tag(chars: &[char], i: usize, out: &mut Vec<Inline>, cur: &mut String, st: &mut St) -> Option<usize> {
    let rest: String = chars[i..].iter().collect();
    let end_b = tag_end(&rest, 0)?;
    let tag = &rest[1..end_b];
    if !tag.starts_with(|c: char| c.is_ascii_alphabetic() || c == '/') {
        return None;
    }
    let (name, closing) = tag_name(tag);
    let next = i + rest[..=end_b].chars().count();
    match name.as_str() {
        "br" => cur.push('\n'),
        "b" | "strong" => {
            push_run(out, cur, st);
            st.bold = !closing;
        }
        "i" | "em" => {
            push_run(out, cur, st);
            st.italic = !closing;
        }
        "s" | "del" | "strike" => {
            push_run(out, cur, st);
            st.strike = !closing;
        }
        "code" | "kbd" | "samp" | "tt" if !closing => {
            let low = rest.to_ascii_lowercase();
            let close = low[end_b..].find(&format!("</{name}")).map(|p| end_b + p)?;
            push_run(out, cur, st);
            push_code(out, decode_entities(&rest[end_b + 1..close]), st);
            let after = tag_end(&rest, close).unwrap_or(rest.len() - 1);
            return Some(i + rest[..=after].chars().count());
        }
        "a" => {
            push_run(out, cur, st);
            st.link = if closing { None } else { attr_of(&tag_attrs(tag), "href").or(Some(String::new())) };
        }
        "img" => {
            let attrs = tag_attrs(tag);
            push_run(out, cur, st);
            let mut s = st.clone();
            s.link = attr_of(&attrs, "src");
            cur.push_str(&attr_of(&attrs, "alt").unwrap_or_default());
            push_run(out, cur, &s);
        }
        "sup" | "sub" | "span" | "u" | "ins" | "mark" | "small" | "big" | "p" | "div" | "font" | "abbr" | "cite" | "q" | "var" | "picture" | "source" | "code"
        | "kbd" | "samp" | "tt" => {}
        _ => return None,
    }
    Some(next)
}

/// Entità HTML (senza `&` e `;`).
fn entity(name: &str) -> Option<char> {
    if let Some(num) = name.strip_prefix('#') {
        let v = match num.strip_prefix(['x', 'X']) {
            Some(h) => u32::from_str_radix(h, 16).ok()?,
            None => num.parse().ok()?,
        };
        return char::from_u32(v).filter(|&c| c != '\0');
    }
    Some(match name {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        "nbsp" => '\u{a0}',
        "copy" => '©',
        "reg" => '®',
        "trade" => '™',
        "hellip" => '…',
        "mdash" => '—',
        "ndash" => '–',
        "laquo" => '«',
        "raquo" => '»',
        "middot" => '·',
        "times" => '×',
        "rarr" => '→',
        "larr" => '←',
        "check" => '✓',
        _ => return None,
    })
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
    let mut k = from;
    while k < chars.len() {
        match chars[k] {
            '\\' => k += 1,
            '[' => depth += 1,
            ']' if depth == 0 => return Some(k),
            ']' => depth -= 1,
            _ => {}
        }
        k += 1;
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

/// Posizione del `>` che chiude il tag aperto in `start` (i `>` tra virgolette non contano).
fn tag_end(text: &str, start: usize) -> Option<usize> {
    let b = text.as_bytes();
    let mut quote: Option<u8> = None;
    for (k, &c) in b.iter().enumerate().skip(start + 1) {
        match quote {
            Some(q) if c == q => quote = None,
            Some(_) => {}
            None if c == b'"' || c == b'\'' => quote = Some(c),
            None if c == b'>' => return Some(k),
            None if c == b'<' => return None,
            None => {}
        }
    }
    None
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
        let end = if text[i..].starts_with("<!--") { text[i + 4..].find("-->").map(|e| (i + 4 + e + 2, true)) } else { tag_end(text, i).map(|k| (k, false)) };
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
    s.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&#39;", "'").replace("&nbsp;", "\u{a0}").replace("&amp;", "&")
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
mod tests;
