//! Vista dei risultati SQL e posizione degli errori: logica pura, senza finestra, testata.
//!
//! - **Ordinamento e filtro** come permutazione di indici sulle righe *già caricate* ([`View`]):
//!   i dati del [`ResultSet`] non si copiano né si riordinano.
//! - **Statistiche** della selezione (conteggio; per le colonne numeriche somma, media, minimo,
//!   massimo).
//! - **Esportazioni**: TSV, CSV, Markdown, JSON, `INSERT`; **tabella di testo** a passo fisso.
//! - **Visualizzatore di valore**: JSON/XML indentati, binari in esadecimale, a capo del testo.
//! - **Posizione di un errore** del driver dentro l'istruzione (riga/colonna, posizione, testo
//!   «near …»).
//!
//! Il disegno è in src/boundary/ui/explorer/sql_panel.rs e sql_viewer.rs.

use crate::entity::i18n::tr;
use crate::entity::sql::{ColClass, ResultSet, TokKind, cell_display, lex};
use crate::entity::text::buffer::char_cols;
use std::cmp::Ordering;
use std::ops::Range;

// ---------- ordinamento e filtro ----------

/// Ordinamento e filtro rapido di un risultato, come permutazione degli indici delle righe
/// caricate. Senza ordinamento né filtro la permutazione non esiste (identità).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct View {
    /// Colonna e verso (`true` = crescente).
    pub sort: Option<(usize, bool)>,
    /// Testo cercato in tutte le colonne (senza distinguere maiuscole e minuscole).
    pub filter: String,
    order: Option<Vec<usize>>,
    /// Righe del risultato quando la permutazione è stata costruita.
    built_for: usize,
}

impl View {
    /// C'è un ordinamento o un filtro.
    pub fn active(&self) -> bool {
        self.sort.is_some() || !self.filter.trim().is_empty()
    }

    /// Righe mostrate.
    pub fn len(&self, rs: &ResultSet) -> usize {
        self.order.as_ref().map_or(rs.rows.len(), Vec::len)
    }

    /// Indice nel risultato della riga mostrata `i`.
    pub fn row(&self, i: usize) -> usize {
        self.order.as_ref().map_or(i, |o| o[i])
    }

    /// Indici nel risultato delle righe mostrate `range`.
    pub fn rows(&self, range: Range<usize>) -> Vec<usize> {
        match &self.order {
            Some(o) => o[range.start.min(o.len())..range.end.min(o.len())].to_vec(),
            None => range.collect(),
        }
    }

    /// Ricostruisce la permutazione (dopo un cambio di ordinamento o filtro).
    pub fn rebuild(&mut self, rs: &ResultSet) {
        self.built_for = rs.rows.len();
        if !self.active() {
            self.order = None;
            return;
        }
        let needle = self.filter.trim().to_lowercase();
        let mut order: Vec<usize> = (0..rs.rows.len()).filter(|&r| needle.is_empty() || row_matches(&rs.rows[r], &needle)).collect();
        if let Some((col, asc)) = self.sort
            && let Some(c) = rs.columns.get(col)
        {
            let class = c.class;
            let cell = |r: usize| rs.rows[r].get(col).and_then(|v| v.as_deref());
            order.sort_by(|&a, &b| {
                let o = compare(cell(a), cell(b), class);
                if asc { o } else { o.reverse() }
            });
        }
        self.order = Some(order);
    }

    /// Aggiorna la permutazione se sono arrivate righe dopo l'ultima costruzione.
    pub fn sync(&mut self, rs: &ResultSet) {
        if self.active() && self.built_for != rs.rows.len() {
            self.rebuild(rs);
        }
    }

    /// Click sull'intestazione della colonna `col`: crescente → decrescente → ordine originale.
    pub fn toggle_sort(&mut self, col: usize, rs: &ResultSet) {
        self.sort = match self.sort {
            Some((c, true)) if c == col => Some((col, false)),
            Some((c, false)) if c == col => None,
            _ => Some((col, true)),
        };
        self.rebuild(rs);
    }

    pub fn set_filter(&mut self, text: &str, rs: &ResultSet) {
        self.filter = text.to_string();
        self.rebuild(rs);
    }
}

/// Testo incollato nel filtro rapido (campo a una riga): gli a capo diventano spazi (un CRLF
/// vale uno spazio) e quelli in fondo si scartano.
pub fn normalize_filter_paste(text: &str) -> String {
    text.trim_end_matches(['\r', '\n']).replace("\r\n", " ").replace(['\r', '\n'], " ")
}

fn row_matches(row: &[Option<Box<str>>], needle: &str) -> bool {
    row.iter().flatten().any(|v| contains_ci(v, needle))
}

/// `hay` contiene `needle` (già minuscolo) senza distinguere maiuscole e minuscole.
fn contains_ci(hay: &str, needle: &str) -> bool {
    if hay.is_ascii() && needle.is_ascii() {
        let (h, n) = (hay.as_bytes(), needle.as_bytes());
        return n.is_empty() || h.windows(n.len()).any(|w| w.eq_ignore_ascii_case(n));
    }
    hay.to_lowercase().contains(needle)
}

/// Confronto di due celle per l'ordinamento: `NULL` prima di tutto; numeri per valore (esatto
/// per i decimali scritti in cifre, anche oltre la precisione di `f64`); testo senza distinguere
/// maiuscole e minuscole, poi per byte.
pub fn compare(a: Option<&str>, b: Option<&str>, class: ColClass) -> Ordering {
    match (a, b) {
        (None, None) => Ordering::Equal,
        (None, Some(_)) => Ordering::Less,
        (Some(_), None) => Ordering::Greater,
        (Some(x), Some(y)) => {
            if class.right() {
                if let Some(o) = cmp_decimal(x.trim(), y.trim()) {
                    return o;
                }
                if let (Ok(p), Ok(q)) = (x.trim().parse::<f64>(), y.trim().parse::<f64>()) {
                    return p.partial_cmp(&q).unwrap_or(Ordering::Equal);
                }
            }
            let o = x.chars().flat_map(char::to_lowercase).cmp(y.chars().flat_map(char::to_lowercase));
            o.then_with(|| x.cmp(y))
        }
    }
}

/// Parti di un decimale scritto in cifre: segno negativo, parte intera senza zeri iniziali,
/// parte decimale senza zeri finali. `None` se non è nella forma `[-+]cifre[.cifre]`.
fn decimal_parts(s: &str) -> Option<(bool, &str, &str)> {
    let (neg, rest) = match s.as_bytes().first()? {
        b'-' => (true, &s[1..]),
        b'+' => (false, &s[1..]),
        _ => (false, s),
    };
    let (int, frac) = rest.split_once('.').unwrap_or((rest, ""));
    if (int.is_empty() && frac.is_empty()) || !int.bytes().all(|b| b.is_ascii_digit()) || !frac.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let int = int.trim_start_matches('0');
    let frac = frac.trim_end_matches('0');
    // -0 = 0
    let neg = neg && !(int.is_empty() && frac.is_empty());
    Some((neg, int, frac))
}

fn cmp_decimal(a: &str, b: &str) -> Option<Ordering> {
    let (na, ia, fa) = decimal_parts(a)?;
    let (nb, ib, fb) = decimal_parts(b)?;
    let abs = ia.len().cmp(&ib.len()).then_with(|| ia.cmp(ib)).then_with(|| fa.cmp(fb));
    Some(match (na, nb) {
        (false, false) => abs,
        (true, true) => abs.reverse(),
        (true, false) => Ordering::Less,
        (false, true) => Ordering::Greater,
    })
}

// ---------- statistiche della selezione ----------

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Stats {
    /// Celle selezionate.
    pub cells: usize,
    /// Celle numeriche (colonne di numeri, valore leggibile).
    pub nums: usize,
    pub sum: f64,
    pub min: f64,
    pub max: f64,
    /// Decimali massimi visti (per mostrare somma, minimo e massimo).
    pub scale: usize,
}

impl Stats {
    pub fn avg(&self) -> Option<f64> {
        (self.nums > 0).then(|| self.sum / self.nums as f64)
    }
}

/// Statistiche delle celle `rows` × `cols` (indici nel risultato).
pub fn stats(rs: &ResultSet, rows: &[usize], cols: Range<usize>) -> Stats {
    let cols = cols.start.min(rs.columns.len())..cols.end.min(rs.columns.len());
    let mut s = Stats { cells: rows.len() * cols.len(), ..Default::default() };
    let numeric: Vec<usize> = cols.filter(|&c| rs.columns[c].class.right()).collect();
    if numeric.is_empty() {
        return s;
    }
    for &r in rows {
        let Some(row) = rs.rows.get(r) else { continue };
        for &c in &numeric {
            let Some(v) = row.get(c).and_then(|v| v.as_deref()) else { continue };
            let v = v.trim();
            let Ok(x) = v.parse::<f64>() else { continue };
            if !x.is_finite() {
                continue;
            }
            if s.nums == 0 {
                s.min = x;
                s.max = x;
            } else {
                s.min = s.min.min(x);
                s.max = s.max.max(x);
            }
            s.nums += 1;
            s.sum += x;
            if let Some((_, f)) = v.split_once('.')
                && !f.contains(['e', 'E'])
            {
                s.scale = s.scale.max(f.len().min(6));
            }
        }
    }
    s
}

/// Numero con separatore delle migliaia e `decimals` decimali, nello stile della lingua
/// (`1.234,50` con la virgola decimale, `1,234.50` senza).
pub fn format_num(v: f64, decimals: usize, comma: bool) -> String {
    let s = format!("{:.*}", decimals, v.abs());
    let (int, frac) = s.split_once('.').unwrap_or((&s, ""));
    let (th, dec) = if comma { ('.', ',') } else { (',', '.') };
    let mut out = String::new();
    if v < 0.0 && s.bytes().any(|b| b.is_ascii_digit() && b != b'0') {
        out.push('-');
    }
    for (i, c) in int.chars().enumerate() {
        if i > 0 && (int.len() - i).is_multiple_of(3) {
            out.push(th);
        }
        out.push(c);
    }
    if !frac.is_empty() {
        out.push(dec);
        out.push_str(frac);
    }
    out
}

/// Testo delle statistiche numeriche per la barra di stato (`None` se non ci sono numeri, o
/// una sola cella).
pub fn stats_label(s: &Stats, comma: bool) -> Option<String> {
    if s.nums == 0 || s.cells < 2 {
        return None;
    }
    let avg_dec = s.scale.clamp(2, 6);
    Some(format!(
        "Σ {}  ·  {} {}  ·  {} {}  ·  {} {}",
        format_num(s.sum, s.scale, comma),
        tr("media"),
        format_num(s.avg().unwrap_or(0.0), avg_dec, comma),
        tr("min"),
        format_num(s.min, s.scale, comma),
        tr("max"),
        format_num(s.max, s.scale, comma),
    ))
}

// ---------- esportazioni ----------

/// Formati di copia e salvataggio.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Tsv,
    Csv,
    Markdown,
    Json,
    Insert,
    /// Tabella di testo a passo fisso (modalità testo).
    Text,
}

impl Format {
    /// Estensione del file salvato.
    pub fn ext(self) -> &'static str {
        match self {
            Format::Tsv => "tsv",
            Format::Csv => "csv",
            Format::Markdown => "md",
            Format::Json => "json",
            Format::Insert => "sql",
            Format::Text => "txt",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Format::Tsv => "TSV",
            Format::Csv => "CSV",
            Format::Markdown => "Markdown",
            Format::Json => "JSON",
            Format::Insert => "INSERT",
            Format::Text => "Testo",
        }
    }
}

/// Le righe `rows` (indici nel risultato) e le colonne `cols` nel formato `f`. `table` serve solo
/// per `INSERT`.
pub fn export(f: Format, rs: &ResultSet, rows: &[usize], cols: Range<usize>, header: bool, table: &str) -> String {
    let cols = cols.start.min(rs.columns.len())..cols.end.min(rs.columns.len());
    match f {
        Format::Tsv => delimited(rs, rows, cols, header, '\t'),
        Format::Csv => delimited(rs, rows, cols, true, ','),
        Format::Markdown => markdown(rs, rows, cols),
        Format::Json => json(rs, rows, cols),
        Format::Insert => inserts(rs, rows, cols, table),
        Format::Text => text_table(rs, rows, cols),
    }
}

fn cell(rs: &ResultSet, r: usize, c: usize) -> Option<&str> {
    rs.rows.get(r).and_then(|row| row.get(c)).and_then(|v| v.as_deref())
}

/// TSV (incolla in Excel) o CSV (RFC 4180): virgolette se servono, `NULL` = vuoto, righe `\r\n`.
fn delimited(rs: &ResultSet, rows: &[usize], cols: Range<usize>, header: bool, sep: char) -> String {
    let value = |v: Option<&str>| -> String {
        match v {
            None => String::new(),
            Some(s) if s.contains([sep, '\n', '\r', '"']) || (sep == ',' && s != s.trim()) => format!("\"{}\"", s.replace('"', "\"\"")),
            Some(s) => s.to_string(),
        }
    };
    let sep_s = sep.to_string();
    let mut lines = Vec::with_capacity(rows.len() + 1);
    if header {
        lines.push(rs.columns[cols.clone()].iter().map(|c| value(Some(&c.name))).collect::<Vec<_>>().join(&sep_s));
    }
    for &r in rows {
        lines.push(cols.clone().map(|c| value(cell(rs, r, c))).collect::<Vec<_>>().join(&sep_s));
    }
    lines.join("\r\n")
}

/// Tabella Markdown: numeri allineati a destra, `|` protetti, a capo come `<br>`.
fn markdown(rs: &ResultSet, rows: &[usize], cols: Range<usize>) -> String {
    let esc = |s: &str| s.replace('\\', "\\\\").replace('|', "\\|").replace("\r\n", "<br>").replace(['\n', '\r'], "<br>");
    let mut out = String::new();
    let names: Vec<String> = rs.columns[cols.clone()].iter().map(|c| esc(&c.name)).collect();
    out.push_str(&format!("| {} |\n", names.join(" | ")));
    let seps: Vec<&str> = rs.columns[cols.clone()].iter().map(|c| if c.class.right() { "---:" } else { "---" }).collect();
    out.push_str(&format!("| {} |\n", seps.join(" | ")));
    for &r in rows {
        let vals: Vec<String> = cols.clone().map(|c| cell(rs, r, c).map_or("NULL".to_string(), esc)).collect();
        out.push_str(&format!("| {} |\n", vals.join(" | ")));
    }
    out
}

/// Numero valido per JSON (e per SQL senza virgolette).
pub fn is_number(s: &str) -> bool {
    let b = s.as_bytes();
    let mut i = 0;
    if b.first() == Some(&b'-') {
        i += 1;
    }
    let digits = |i: &mut usize| {
        let s = *i;
        while *i < b.len() && b[*i].is_ascii_digit() {
            *i += 1;
        }
        *i > s
    };
    let int_start = i;
    if !digits(&mut i) {
        return false;
    }
    // Niente zeri iniziali (`007` non è un numero JSON).
    if b[int_start] == b'0' && i - int_start > 1 {
        return false;
    }
    if i < b.len() && b[i] == b'.' {
        i += 1;
        if !digits(&mut i) {
            return false;
        }
    }
    if i < b.len() && (b[i] == b'e' || b[i] == b'E') {
        i += 1;
        if i < b.len() && (b[i] == b'+' || b[i] == b'-') {
            i += 1;
        }
        if !digits(&mut i) {
            return false;
        }
    }
    i == b.len()
}

/// Nomi delle colonne resi unici (`id`, `id_2`…): chiavi JSON.
fn unique_names(names: &[&str]) -> Vec<String> {
    let mut out: Vec<String> = Vec::with_capacity(names.len());
    for n in names {
        let mut name = n.to_string();
        let mut k = 2;
        while out.contains(&name) {
            name = format!("{n}_{k}");
            k += 1;
        }
        out.push(name);
    }
    out
}

fn bool_value(s: &str) -> Option<bool> {
    match s.trim().to_ascii_lowercase().as_str() {
        "1" | "true" | "t" | "yes" | "y" => Some(true),
        "0" | "false" | "f" | "no" | "n" => Some(false),
        _ => None,
    }
}

/// Array di oggetti JSON: `NULL` → `null`, numeri e booleani senza virgolette (se il valore lo
/// permette), il resto come stringa.
fn json(rs: &ResultSet, rows: &[usize], cols: Range<usize>) -> String {
    let names: Vec<&str> = rs.columns[cols.clone()].iter().map(|c| c.name.as_str()).collect();
    let keys = unique_names(&names);
    let q = |s: &str| serde_json::to_string(s).unwrap_or_else(|_| "\"\"".into());
    let mut out = String::from("[");
    for (k, &r) in rows.iter().enumerate() {
        out.push_str(if k == 0 { "\n  {" } else { ",\n  {" });
        for (j, c) in cols.clone().enumerate() {
            let v = match cell(rs, r, c) {
                None => "null".to_string(),
                Some(s) => match rs.columns[c].class {
                    cl if cl.right() && is_number(s.trim()) => s.trim().to_string(),
                    ColClass::Bool => bool_value(s).map_or_else(|| q(s), |b| b.to_string()),
                    _ => q(s),
                },
            };
            out.push_str(&format!("{}\n    {}: {v}", if j == 0 { "" } else { "," }, q(&keys[j])));
        }
        out.push_str("\n  }");
    }
    out.push_str(if rows.is_empty() { "]" } else { "\n]" });
    out
}

/// Identificatore SQL: così com'è se semplice, altrimenti tra virgolette doppie (standard).
pub fn quote_ident(name: &str) -> String {
    let simple = name.chars().next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_') && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    if simple { name.to_string() } else { format!("\"{}\"", name.replace('"', "\"\"")) }
}

/// Valore SQL letterale: `NULL`, numeri e binari esadecimali senza virgolette, il resto tra
/// apici con gli apici raddoppiati.
pub fn sql_literal(v: Option<&str>, class: ColClass) -> String {
    let Some(s) = v else { return "NULL".into() };
    let t = s.trim();
    match class {
        c if c.right() && is_number(t) => t.to_string(),
        ColClass::Bool if t == "0" || t == "1" => t.to_string(),
        ColClass::Binary if !t.is_empty() && t.trim_start_matches("0x").bytes().all(|b| b.is_ascii_hexdigit()) => {
            format!("0x{}", t.trim_start_matches("0x"))
        }
        _ => format!("'{}'", s.replace('\'', "''")),
    }
}

/// Un `INSERT` per riga nella tabella `table`.
fn inserts(rs: &ResultSet, rows: &[usize], cols: Range<usize>, table: &str) -> String {
    let names: Vec<String> = rs.columns[cols.clone()].iter().map(|c| quote_ident(&c.name)).collect();
    let head = format!("INSERT INTO {table} ({}) VALUES (", names.join(", "));
    let mut out = String::new();
    for &r in rows {
        let vals: Vec<String> = cols.clone().map(|c| sql_literal(cell(rs, r, c), rs.columns[c].class)).collect();
        out.push_str(&head);
        out.push_str(&vals.join(", "));
        out.push_str(");\n");
    }
    out
}

/// Tabella della query, per gli `INSERT`: il nome (anche qualificato o quotato) dopo il primo
/// `FROM` di primo livello.
pub fn guess_table(sql: &str) -> Option<String> {
    let toks: Vec<_> = lex(sql, false).into_iter().filter(|t| t.kind != TokKind::Comment).collect();
    let mut depth = 0i32;
    let mut k = 0;
    while k < toks.len() {
        let t = &toks[k];
        let s = &sql[t.range.clone()];
        match t.kind {
            TokKind::Punct if s == "(" => depth += 1,
            TokKind::Punct if s == ")" => depth -= 1,
            TokKind::Word if depth == 0 && s.eq_ignore_ascii_case("from") => {
                let mut name = String::new();
                let mut j = k + 1;
                while let Some(t) = toks.get(j) {
                    let s = &sql[t.range.clone()];
                    let part = matches!(t.kind, TokKind::Word | TokKind::Quoted);
                    let dot = t.kind == TokKind::Punct && s == ".";
                    let want_part = name.is_empty() || name.ends_with('.');
                    if (part && want_part) || (dot && !want_part) {
                        name.push_str(s);
                        j += 1;
                    } else {
                        break;
                    }
                }
                let name = name.trim_end_matches('.');
                return (!name.is_empty() && !name.starts_with('(')).then(|| name.to_string());
            }
            _ => {}
        }
        k += 1;
    }
    None
}

// ---------- modalità testo ----------

/// Caratteri al più per colonna nella tabella di testo.
pub const TEXT_MAX_COL: usize = 60;

fn width(s: &str) -> usize {
    s.chars().map(char_cols).sum()
}

/// Il risultato come tabella di testo a passo fisso con bordi in caratteri (per ticket e chat):
/// numeri a destra, `NULL` scritto, testo lungo troncato con «…», a capo come `↵`.
pub fn text_table(rs: &ResultSet, rows: &[usize], cols: Range<usize>) -> String {
    let cols: Vec<usize> = cols.collect();
    let shown = |v: Option<&str>| v.map_or_else(|| "NULL".to_string(), |s| cell_display(s, TEXT_MAX_COL));
    let mut widths: Vec<usize> = cols.iter().map(|&c| width(&cell_display(&rs.columns[c].name, TEXT_MAX_COL))).collect();
    let body: Vec<Vec<String>> = rows.iter().map(|&r| cols.iter().map(|&c| shown(cell(rs, r, c))).collect()).collect();
    for row in &body {
        for (k, v) in row.iter().enumerate() {
            widths[k] = widths[k].max(width(v));
        }
    }
    let line = |l: char, m: char, r: char| {
        let parts: Vec<String> = widths.iter().map(|&w| "─".repeat(w + 2)).collect();
        format!("{l}{}{r}\n", parts.join(&m.to_string()))
    };
    let row_text = |vals: &[String], right: &dyn Fn(usize) -> bool| {
        let mut s = String::from("│");
        for (k, v) in vals.iter().enumerate() {
            let pad = " ".repeat(widths[k].saturating_sub(width(v)));
            if right(k) {
                s.push_str(&format!(" {pad}{v} │"));
            } else {
                s.push_str(&format!(" {v}{pad} │"));
            }
        }
        s.push('\n');
        s
    };
    let mut out = line('┌', '┬', '┐');
    let names: Vec<String> = cols.iter().map(|&c| cell_display(&rs.columns[c].name, TEXT_MAX_COL)).collect();
    out.push_str(&row_text(&names, &|_| false));
    out.push_str(&line('├', '┼', '┤'));
    let right = |k: usize| rs.columns[cols[k]].class.right();
    for row in &body {
        out.push_str(&row_text(row, &right));
    }
    out.push_str(&line('└', '┴', '┘'));
    out
}

// ---------- visualizzatore di valore ----------

/// Come mostrare un valore per intero.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ValueKind {
    Null,
    Json,
    Xml,
    Text,
    Binary,
}

/// Tipo di contenuto di una cella: binari dalla colonna, JSON e XML riconosciuti dal testo.
pub fn value_kind(v: Option<&str>, class: ColClass) -> ValueKind {
    let Some(s) = v else { return ValueKind::Null };
    if class == ColClass::Binary {
        return ValueKind::Binary;
    }
    let t = s.trim();
    if (t.starts_with('{') || t.starts_with('[')) && serde_json::from_str::<serde_json::Value>(t).is_ok() {
        return ValueKind::Json;
    }
    if t.starts_with('<') && t.ends_with('>') {
        return ValueKind::Xml;
    }
    ValueKind::Text
}

/// Testo da mostrare nel visualizzatore: JSON e XML indentati, binari in esadecimale, testo con
/// i ritorni a capo normalizzati.
pub fn value_text(v: &str, kind: ValueKind) -> String {
    match kind {
        ValueKind::Null => "NULL".into(),
        ValueKind::Json => crate::entity::http_file::format_json(v.trim()).unwrap_or_else(|| v.to_string()),
        ValueKind::Xml => crate::entity::http_file::indent_xml(v.trim()),
        ValueKind::Binary => hex_dump(v),
        ValueKind::Text => v.replace("\r\n", "\n").replace('\r', "\n"),
    }
}

/// Binario (in cifre esadecimali, come lo dà il driver, con o senza `0x`) come dump: indirizzo,
/// 16 byte in esadecimale, caratteri ASCII stampabili.
pub fn hex_dump(hex: &str) -> String {
    let h = hex.trim();
    let h = h.strip_prefix("0x").or_else(|| h.strip_prefix("0X")).unwrap_or(h);
    let bytes: Vec<u8> = h.as_bytes().chunks(2).filter_map(|p| std::str::from_utf8(p).ok().and_then(|s| u8::from_str_radix(s, 16).ok())).collect();
    if bytes.is_empty() {
        return h.to_string();
    }
    let mut out = format!("{} byte\n", bytes.len());
    for (k, chunk) in bytes.chunks(16).enumerate() {
        let hexs: Vec<String> = chunk.iter().map(|b| format!("{b:02X}")).collect();
        let ascii: String = chunk.iter().map(|&b| if (0x20..0x7F).contains(&b) { b as char } else { '.' }).collect();
        out.push_str(&format!("{:08X}  {:<47}  {ascii}\n", k * 16, hexs.join(" ")));
    }
    out.trim_end().to_string()
}

/// Spezza una riga in pezzi larghi al più `cols` colonne (a capo dopo uno spazio se possibile):
/// intervalli di byte della riga.
pub fn wrap_line(line: &str, cols: usize) -> Vec<Range<usize>> {
    let cols = cols.max(1);
    let mut out = Vec::new();
    let mut start = 0;
    let mut w = 0;
    let mut last_space: Option<usize> = None;
    for (i, c) in line.char_indices() {
        let cw = if c == '\t' { 4 } else { char_cols(c) };
        if w + cw > cols && i > start {
            let cut = last_space.filter(|&s| s > start).unwrap_or(i);
            out.push(start..cut);
            start = cut;
            w = line[start..i].chars().map(|c| if c == '\t' { 4 } else { char_cols(c) }).sum();
            last_space = None;
        }
        w += cw;
        if c == ' ' {
            last_space = Some(i + 1);
        }
    }
    out.push(start..line.len());
    out
}

// ---------- posizione degli errori ----------

/// Numero intero all'inizio di `s` (dopo spazi).
fn leading_num(s: &str) -> Option<usize> {
    let t = s.trim_start();
    let end = t.find(|c: char| !c.is_ascii_digit()).unwrap_or(t.len());
    t[..end].parse().ok()
}

/// Riga (1…) e colonna (1…) citate nel messaggio: `line 3, column 7` (Oracle), `line 1 at
/// position 7` (Snowflake, posizione da 0), `at line 2` (MySQL), `LINE 2:` (PostgreSQL).
fn line_col(msg: &str) -> Option<(usize, Option<usize>)> {
    let low = msg.to_ascii_lowercase();
    let mut from = 0;
    while let Some(k) = low[from..].find("line") {
        let at = from + k;
        from = at + 4;
        // «line» come parola (non «newline», «inline»).
        if at > 0 && low.as_bytes()[at - 1].is_ascii_alphabetic() {
            continue;
        }
        let rest = &low[at + 4..];
        let rest = rest.strip_prefix(':').unwrap_or(rest);
        let Some(line) = leading_num(rest) else { continue };
        if line == 0 {
            continue;
        }
        let after = rest.trim_start().trim_start_matches(|c: char| c.is_ascii_digit());
        let after = after.trim_start_matches([',', ':']).trim_start();
        let col = if let Some(r) = after.strip_prefix("column") {
            leading_num(r.trim_start_matches(':'))
        } else if let Some(r) = after.strip_prefix("col") {
            leading_num(r.trim_start_matches(['.', ':']))
        } else if let Some(r) = after.strip_prefix("at position") {
            leading_num(r).map(|p| p + 1)
        } else {
            None
        };
        return Some((line, col.filter(|&c| c > 0)));
    }
    None
}

/// Posizione assoluta (carattere 1…) citata come `Position: 15` / `position 15` (PostgreSQL).
fn char_position(msg: &str) -> Option<usize> {
    let low = msg.to_ascii_lowercase();
    let k = low.find("position")?;
    let rest = low[k + 8..].trim_start_matches([':', ' ']);
    leading_num(rest).filter(|&p| p > 0)
}

/// Testo citato vicino all'errore: `near 'x'`, `at or near "x"`, `near the keyword 'x'`, nomi
/// non validi (`Invalid column name 'x'`, `column "x" does not exist`, `no such table: x`,
/// `"X": invalid identifier`).
fn quoted_hint(msg: &str) -> Option<String> {
    let low = msg.to_ascii_lowercase();
    let quoted_after = |key: &str| -> Option<String> {
        let k = low.find(key)?;
        let rest = msg[k + key.len()..].trim_start();
        let q = rest.chars().next()?;
        if !matches!(q, '\'' | '"' | '`') {
            return None;
        }
        let body = &rest[1..];
        let end = body.find(q)?;
        Some(body[..end].to_string())
    };
    for key in ["near the keyword", "at or near", "near", "column name", "object name", "column", "relation", "table", "function"] {
        if let Some(s) = quoted_after(key).filter(|s| !s.trim().is_empty()) {
            return Some(s);
        }
    }
    for key in ["no such table:", "no such column:", "no such function:"] {
        if let Some(k) = low.find(key) {
            let rest = msg[k + key.len()..].trim_start();
            let end = rest.find(|c: char| c.is_whitespace() || c == ';' || c == ',').unwrap_or(rest.len());
            if end > 0 {
                return Some(rest[..end].to_string());
            }
        }
    }
    // Oracle: `ORA-00904: "XYZ": invalid identifier`.
    if let Some(k) = low.find("\": invalid identifier") {
        let start = msg[..k].rfind('"')?;
        return Some(msg[start + 1..k].to_string());
    }
    None
}

/// Byte della riga `line` (1…) e colonna `col` (carattere 1…) di `text`.
fn offset_of(text: &str, line: usize, col: usize) -> Option<usize> {
    let mut start = 0;
    for _ in 1..line {
        start += text[start..].find('\n')? + 1;
    }
    let end = text[start..].find('\n').map_or(text.len(), |e| start + e);
    let l = &text[start..end];
    let c = l.char_indices().nth(col.saturating_sub(1)).map_or(l.len(), |(i, _)| i);
    Some(start + c)
}

/// Fine della parola (o del singolo simbolo) che inizia a `at`.
fn word_end(text: &str, at: usize) -> usize {
    let rest = &text[at..];
    let mut end = 0;
    for (i, c) in rest.char_indices() {
        if c.is_alphanumeric() || c == '_' || c == '.' || c == '@' || c == '#' || c == '$' {
            end = i + c.len_utf8();
        } else {
            if i == 0 && !c.is_whitespace() {
                end = c.len_utf8();
            }
            break;
        }
    }
    at + end
}

/// Prima occorrenza di `needle` in `text` da `from`, senza distinguere maiuscole e minuscole;
/// preferisce una parola intera.
fn find_ci(text: &str, needle: &str, from: usize) -> Option<usize> {
    let n = needle.to_lowercase();
    if n.is_empty() {
        return None;
    }
    let hay = text.to_lowercase();
    // `to_lowercase` può cambiare le lunghezze fuori dall'ASCII: in quel caso si rinuncia.
    if hay.len() != text.len() || from > hay.len() {
        return None;
    }
    let is_word = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '_');
    let mut first = None;
    let mut k = from;
    while let Some(i) = hay[k..].find(&n) {
        let at = k + i;
        let before = hay[..at].chars().next_back();
        let after = hay[at + n.len()..].chars().next();
        if !is_word(before) && !is_word(after) {
            return Some(at);
        }
        first.get_or_insert(at);
        k = at + n.len().max(1);
        if k >= hay.len() {
            break;
        }
    }
    first
}

/// Intervallo di byte dell'istruzione `stmt` indicato dal messaggio d'errore `msg` del driver,
/// se il messaggio dice dove: riga e colonna, posizione, o il testo citato «near …» cercato
/// nell'istruzione (dalla riga indicata, se c'è).
pub fn error_location(msg: &str, stmt: &str) -> Option<Range<usize>> {
    let hint = quoted_hint(msg);
    // Del testo citato basta la prima parola (MySQL ne cita fino a 80 caratteri).
    let hint_word = hint.as_deref().map(|h| {
        let h = h.trim();
        let end = h.find(char::is_whitespace).unwrap_or(h.len());
        h[..end].to_string()
    });
    let lc = line_col(msg);
    if let Some((line, col)) = lc
        && let Some(line_start) = offset_of(stmt, line, 1)
    {
        let line_end = stmt[line_start..].find('\n').map_or(stmt.len(), |e| line_start + e);
        if let Some(c) = col {
            let at = offset_of(stmt, line, c)?;
            let end = word_end(stmt, at).max(at);
            return Some(if end > at { at..end } else { at..(at + stmt[at..].chars().next().map_or(0, char::len_utf8)) });
        }
        if let Some(h) = &hint_word
            && let Some(at) = find_ci(stmt, h, line_start)
        {
            return Some(at..at + h.len());
        }
        return Some(line_start..line_end);
    }
    if lc.is_none()
        && let Some(p) = char_position(msg)
    {
        let at = stmt.char_indices().nth(p - 1).map(|(i, _)| i)?;
        return Some(at..word_end(stmt, at).max(at + 1).min(stmt.len()));
    }
    let h = hint_word?;
    let at = find_ci(stmt, &h, 0)?;
    Some(at..at + h.len())
}

/// Riga (0…) e colonna in caratteri (0…) del byte `off` di `text`.
pub fn line_col_of(text: &str, off: usize) -> (usize, usize) {
    let off = off.min(text.len());
    let before = &text[..off];
    let line = before.matches('\n').count();
    let start = before.rfind('\n').map_or(0, |k| k + 1);
    (line, text[start..off].chars().count())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::sql::Column;

    fn rs() -> ResultSet {
        let col = |n: &str, t: &str, class| Column { name: n.into(), type_name: t.into(), class };
        let row = |v: &[Option<&str>]| v.iter().map(|x| x.map(|s| s.into())).collect::<Vec<_>>().into_boxed_slice();
        ResultSet {
            columns: vec![col("id", "int", ColClass::Int), col("nome", "nvarchar(80)", ColClass::Text), col("importo", "decimal(12,2)", ColClass::Decimal)],
            rows: vec![
                row(&[Some("3"), Some("Verdi"), Some("12400.00")]),
                row(&[Some("1"), Some("rossi | figli"), Some("1250.50")]),
                row(&[Some("2"), None, Some("-980.5")]),
                row(&[Some("10"), Some("Bianchi \"B\""), None]),
            ],
            truncated: false,
        }
    }

    #[test]
    fn sort_cycles_and_is_numeric_for_numbers() {
        let rs = rs();
        let mut v = View::default();
        assert!(!v.active());
        assert_eq!(v.rows(0..4), [0, 1, 2, 3]);
        v.toggle_sort(0, &rs);
        // Numeri per valore: 1, 2, 3, 10 (non «10» prima di «2»).
        assert_eq!(v.rows(0..4), [1, 2, 0, 3]);
        v.toggle_sort(0, &rs);
        assert_eq!(v.rows(0..4), [3, 0, 2, 1]);
        v.toggle_sort(0, &rs);
        assert_eq!(v.sort, None);
        assert_eq!(v.rows(0..4), [0, 1, 2, 3]);
        // Testo senza maiuscole/minuscole, NULL per primo.
        v.toggle_sort(1, &rs);
        assert_eq!(v.rows(0..4), [2, 3, 1, 0]);
        // Decimali: negativo, NULL per primo.
        v.toggle_sort(2, &rs);
        assert_eq!(v.rows(0..4), [3, 2, 1, 0]);
    }

    #[test]
    fn filter_is_case_insensitive_on_all_columns_and_syncs() {
        let mut rs = rs();
        let mut v = View::default();
        v.set_filter("ROSSI", &rs);
        assert_eq!((v.len(&rs), v.row(0)), (1, 1));
        v.set_filter("  ", &rs);
        assert!(!v.active());
        assert_eq!(v.len(&rs), 4);
        v.set_filter("1", &rs);
        assert_eq!(v.rows(0..9), [0, 1, 3]);
        rs.rows.push(vec![Some("11".into()), None, None].into_boxed_slice());
        v.sync(&rs);
        assert_eq!(v.rows(0..9), [0, 1, 3, 4]);
        v.set_filter("città", &rs);
        assert_eq!(v.len(&rs), 0);
    }

    #[test]
    fn filter_paste_normalizes_newlines_to_spaces() {
        assert_eq!(normalize_filter_paste("a\r\nb\nc\rd"), "a b c d");
        assert_eq!(normalize_filter_paste("  x  "), "  x  ");
        assert_eq!(normalize_filter_paste("a\n\r\n"), "a");
        assert_eq!(normalize_filter_paste(""), "");
    }

    #[test]
    fn decimal_compare_is_exact() {
        assert_eq!(compare(Some("12345678901234567890.1"), Some("12345678901234567890.2"), ColClass::Decimal), Ordering::Less);
        assert_eq!(compare(Some("-1.5"), Some("-1.25"), ColClass::Decimal), Ordering::Less);
        assert_eq!(compare(Some("0.10"), Some("0.1"), ColClass::Decimal), Ordering::Equal);
        assert_eq!(compare(Some("-0"), Some("0"), ColClass::Int), Ordering::Equal);
        assert_eq!(compare(Some("1e3"), Some("999"), ColClass::Float), Ordering::Greater);
        assert_eq!(compare(None, Some("a"), ColClass::Text), Ordering::Less);
        assert_eq!(compare(Some("b"), Some("A"), ColClass::Text), Ordering::Greater);
    }

    #[test]
    fn selection_stats() {
        let rs = rs();
        let s = stats(&rs, &[0, 1, 2, 3], 0..3);
        assert_eq!(s.cells, 12);
        // id: 3+1+2+10; importo: 12400 + 1250.5 - 980.5 (NULL saltato).
        assert_eq!(s.nums, 7);
        assert!((s.sum - (16.0 + 12670.0)).abs() < 1e-9);
        assert_eq!((s.min, s.max, s.scale), (-980.5, 12400.0, 2));
        assert_eq!(stats(&rs, &[0, 1], 1..2).nums, 0);
        let only = stats(&rs, &[0, 1], 2..3);
        assert_eq!(stats_label(&only, true).unwrap(), "Σ 13.650,50  ·  media 6.825,25  ·  min 1.250,50  ·  max 12.400,00");
        assert_eq!(stats_label(&stats(&rs, &[0], 2..3), true), None);
        assert_eq!(format_num(-1234567.891, 2, false), "-1,234,567.89");
        assert_eq!(format_num(999.0, 0, true), "999");
        assert_eq!(format_num(-0.001, 2, true), "0,00");
    }

    #[test]
    fn exports() {
        let rs = rs();
        assert_eq!(export(Format::Csv, &rs, &[1, 2], 0..2, true, ""), "id,nome\r\n1,rossi | figli\r\n2,");
        assert_eq!(export(Format::Csv, &rs, &[3], 1..2, false, ""), "nome\r\n\"Bianchi \"\"B\"\"\"");
        assert_eq!(export(Format::Tsv, &rs, &[2], 0..3, false, ""), "2\t\t-980.5");
        assert_eq!(export(Format::Markdown, &rs, &[1, 2], 0..3, true, ""), "| id | nome | importo |\n| ---: | --- | ---: |\n| 1 | rossi \\| figli | 1250.50 |\n| 2 | NULL | -980.5 |\n");
        assert_eq!(
            export(Format::Json, &rs, &[1, 3], 0..3, true, ""),
            "[\n  {\n    \"id\": 1,\n    \"nome\": \"rossi | figli\",\n    \"importo\": 1250.50\n  },\n  {\n    \"id\": 10,\n    \"nome\": \"Bianchi \\\"B\\\"\",\n    \"importo\": null\n  }\n]"
        );
        assert_eq!(export(Format::Json, &rs, &[], 0..3, true, ""), "[]");
        assert_eq!(
            export(Format::Insert, &rs, &[2, 3], 0..3, true, "dbo.clienti"),
            "INSERT INTO dbo.clienti (id, nome, importo) VALUES (2, NULL, -980.5);\nINSERT INTO dbo.clienti (id, nome, importo) VALUES (10, 'Bianchi \"B\"', NULL);\n"
        );
        assert_eq!(sql_literal(Some("l'ora"), ColClass::Text), "'l''ora'");
        assert_eq!(sql_literal(Some("1F8B"), ColClass::Binary), "0x1F8B");
        assert_eq!(sql_literal(Some("007"), ColClass::Int), "'007'");
        assert_eq!(quote_ident("Data creazione"), "\"Data creazione\"");
        assert_eq!(unique_names(&["id", "id", "x"]), ["id", "id_2", "x"]);
        assert!(is_number("-1.5e10") && is_number("0.25") && !is_number("1.") && !is_number("01") && !is_number("NaN"));
    }

    #[test]
    fn guesses_the_table_of_a_query() {
        assert_eq!(guess_table("SELECT * FROM dbo.Clienti c WHERE x = 1").as_deref(), Some("dbo.Clienti"));
        assert_eq!(guess_table("select a from [Vendite 2026].dbo.[Ordini]").as_deref(), Some("[Vendite 2026].dbo.[Ordini]"));
        assert_eq!(guess_table("SELECT (SELECT max(x) FROM t2) FROM \"t1\"").as_deref(), Some("\"t1\""));
        assert_eq!(guess_table("SELECT 1"), None);
        assert_eq!(guess_table("SELECT * FROM (SELECT 1) x"), None);
    }

    #[test]
    fn text_table_aligns_numbers_and_marks_null() {
        let rs = rs();
        let t = text_table(&rs, &[1, 2], 0..2);
        assert_eq!(
            t,
            "┌────┬───────────────┐\n│ id │ nome          │\n├────┼───────────────┤\n│  1 │ rossi | figli │\n│  2 │ NULL          │\n└────┴───────────────┘\n"
        );
    }

    #[test]
    fn value_viewer_formats() {
        assert_eq!(value_kind(None, ColClass::Text), ValueKind::Null);
        assert_eq!(value_kind(Some(" {\"a\":1}"), ColClass::Text), ValueKind::Json);
        assert_eq!(value_kind(Some("{non json"), ColClass::Text), ValueKind::Text);
        assert_eq!(value_kind(Some("<a><b/></a>"), ColClass::Text), ValueKind::Xml);
        assert_eq!(value_kind(Some("00FF"), ColClass::Binary), ValueKind::Binary);
        assert_eq!(value_text("{\"a\":[1,2]}", ValueKind::Json), "{\n  \"a\": [\n    1,\n    2\n  ]\n}");
        assert_eq!(value_text("<a><b>x</b></a>", ValueKind::Xml), "<a>\n  <b>x</b>\n</a>");
        assert_eq!(value_text("a\r\nb", ValueKind::Text), "a\nb");
        assert_eq!(hex_dump("0x48656C6C6F00"), "6 byte\n00000000  48 65 6C 6C 6F 00                                Hello.");
        assert_eq!(hex_dump("zz"), "zz");
    }

    #[test]
    fn wraps_lines_at_spaces() {
        let l = "uno due tre quattro";
        let parts: Vec<&str> = wrap_line(l, 8).into_iter().map(|r| &l[r]).collect();
        assert_eq!(parts, ["uno due ", "tre ", "quattro"]);
        let parts: Vec<&str> = wrap_line("abcdefghij", 4).into_iter().map(|r| &"abcdefghij"[r]).collect();
        assert_eq!(parts, ["abcd", "efgh", "ij"]);
        assert_eq!(wrap_line("", 5), vec![0..0]);
    }

    #[test]
    fn error_positions_from_driver_messages() {
        let stmt = "SELECT id,\n  nome\nFORM clienti";
        let at = |msg: &str| error_location(msg, stmt).map(|r| &stmt[r]);
        // SQL Server: solo il testo citato.
        assert_eq!(at("[Microsoft][ODBC Driver 18 for SQL Server][SQL Server]Incorrect syntax near 'FORM'."), Some("FORM"));
        assert_eq!(at("Incorrect syntax near the keyword 'nome'."), Some("nome"));
        // MySQL: testo citato (lungo) e riga.
        assert_eq!(at("You have an error in your SQL syntax; check the manual ... near 'FORM clienti' at line 3"), Some("FORM"));
        // Oracle: riga e colonna.
        assert_eq!(at("ORA-06550: line 2, column 3:\nPL/SQL: ORA-00904"), Some("nome"));
        // Snowflake: posizione da 0.
        assert_eq!(at("SQL compilation error:\nsyntax error line 3 at position 0 unexpected 'FORM'."), Some("FORM"));
        // PostgreSQL: testo citato tra virgolette doppie, o posizione assoluta.
        assert_eq!(at("ERROR: syntax error at or near \"FORM\";\nError while executing the query"), Some("FORM"));
        assert_eq!(at("ERROR: column \"nome\" does not exist\nPosition: 14"), Some("nome"));
        assert_eq!(at("ERROR: something\nPosition: 8"), Some("id"));
        // SQLite.
        assert_eq!(at("near \"FORM\": syntax error"), Some("FORM"));
        assert_eq!(error_location("no such table: clienti", stmt).map(|r| &stmt[r]), Some("clienti"));
        // Oracle, identificatore non valido.
        assert_eq!(error_location("ORA-00904: \"NOME\": invalid identifier", stmt).map(|r| &stmt[r]), Some("nome"));
        // Senza indicazioni, o testo citato che non c'è.
        assert_eq!(at("Login timeout expired"), None);
        assert_eq!(at("Invalid object name 'altro'."), None);
        // Riga senza colonna né testo: tutta la riga.
        assert_eq!(at("Error at line 2"), Some("  nome"));
        // «newline» non è «line».
        assert_eq!(at("unexpected newline 5"), None);
        assert_eq!(line_col_of(stmt, stmt.find("FORM").unwrap()), (2, 0));
        assert_eq!(line_col_of("aé\nxy", 5), (1, 1));
    }
}
