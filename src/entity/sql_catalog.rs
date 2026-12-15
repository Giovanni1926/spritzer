//! Catalogo di una connessione SQL (schemi → tabelle e viste → colonne) per l'explorer del
//! database a destra dell'editor e per il completamento dei nomi; SQLite incorporato.
//!
//! Tutto puro e testabile: il catalogo si legge nel boundary (`SQLTables`/`SQLColumns` via ODBC,
//! `sqlite_master` e `pragma table_info` per SQLite, src/boundary/system/sql_catalog.rs) e qui si
//! ordina, si appiattisce nelle righe dell'albero e si interroga per il completamento.

use crate::entity::sql::{Engine, LimitStyle, SqlConnection, TokKind, lex};

/// Prefisso della «stringa di connessione» di una connessione SQLite senza driver ODBC: il resto
/// è il percorso del file, aperto da SQLite incorporato (feature di Cargo `sqlite`).
pub const SQLITE_SCHEME: &str = "sqlite:";

impl SqlConnection {
    /// File del database se la connessione è SQLite **senza** driver né DSN: la apre SQLite
    /// incorporato al posto di ODBC. `None` per gli altri motori o se c'è un driver ODBC.
    pub fn sqlite_file(&self) -> Option<&str> {
        if self.engine() != Engine::Sqlite || !self.driver.trim().is_empty() || !self.dsn.trim().is_empty() {
            return None;
        }
        let f = if self.server.trim().is_empty() { self.database.trim() } else { self.server.trim() };
        (!f.is_empty()).then_some(f)
    }
}

/// Percorso del file da una stringa di connessione [`SQLITE_SCHEME`]`percorso`.
pub fn sqlite_path(cs: &str) -> Option<&str> {
    cs.strip_prefix(SQLITE_SCHEME).map(str::trim).filter(|p| !p.is_empty())
}

// ---------- modello ----------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TableKind {
    Table,
    View,
}

impl TableKind {
    /// Dal `TABLE_TYPE` di ODBC o dal `type` di `sqlite_master`.
    pub fn from_type(t: &str) -> Option<TableKind> {
        let t = t.trim().to_ascii_uppercase();
        if t.contains("VIEW") {
            Some(TableKind::View)
        } else if t == "TABLE" || t == "BASE TABLE" || t == "GLOBAL TEMPORARY" || t == "LOCAL TEMPORARY" {
            Some(TableKind::Table)
        } else {
            None
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CatColumn {
    pub name: String,
    /// Tipo come lo dichiara il database (`varchar(50)`, `INTEGER`, `decimal(12,2)`).
    pub type_name: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Table {
    pub name: String,
    pub kind: TableKind,
    /// Colonne in ordine di definizione.
    pub columns: Vec<CatColumn>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Schema {
    /// Vuoto se il motore non ha schemi (MySQL, file di testo).
    pub name: String,
    pub tables: Vec<Table>,
    /// Colonne non ancora lette (Oracle: all'inizio solo quelle dello schema corrente); si
    /// leggono quando serve con [`Catalog::with_columns`].
    pub lazy: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Catalog {
    /// Schemi in ordine alfabetico, quello predefinito per primo.
    pub schemas: Vec<Schema>,
    /// Schema che non serve scrivere nei nomi (`main` per SQLite); vuoto = sconosciuto.
    pub default_schema: String,
    /// Oltre i limiti di lettura: tabelle o colonne non tutte caricate.
    pub truncated: bool,
}

/// Una tabella o vista letta dal catalogo: (schema, nome, tipo).
pub type TableRow = (String, String, TableKind);
/// Una colonna letta dal catalogo: (schema, tabella, colonna, tipo), in ordine di definizione.
pub type ColumnRow = (String, String, String, String);

fn ci_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    a.to_lowercase().cmp(&b.to_lowercase()).then_with(|| a.cmp(b))
}

impl Catalog {
    /// Costruisce il catalogo dalle righe lette: schemi e tabelle in ordine alfabetico (senza
    /// distinguere maiuscole, lo schema predefinito per primo), colonne nell'ordine dato. Le
    /// colonne di tabelle non elencate si scartano.
    pub fn build(tables: Vec<TableRow>, columns: Vec<ColumnRow>, default_schema: &str, truncated: bool) -> Catalog {
        use std::collections::{HashMap, HashSet};
        // Indici per nome: con decine di migliaia di tabelle e centinaia di migliaia di colonne
        // una ricerca lineare per ogni riga costerebbe secondi.
        let mut schemas: Vec<Schema> = Vec::new();
        let mut by_schema: HashMap<String, usize> = HashMap::new();
        let mut seen: HashSet<(usize, String)> = HashSet::new();
        for (s, name, kind) in tables {
            let i = *by_schema.entry(s.clone()).or_insert_with(|| {
                schemas.push(Schema { name: s, tables: Vec::new(), lazy: false });
                schemas.len() - 1
            });
            if seen.insert((i, name.clone())) {
                schemas[i].tables.push(Table { name, kind, columns: Vec::new() });
            }
        }
        let def = default_schema.to_string();
        schemas.sort_by(|a, b| (a.name != def).cmp(&(b.name != def)).then_with(|| ci_cmp(&a.name, &b.name)));
        for s in &mut schemas {
            s.tables.sort_by(|a, b| ci_cmp(&a.name, &b.name));
        }
        let mut cat = Catalog { schemas, default_schema: def, truncated };
        cat.add_columns(columns);
        cat
    }

    /// Aggiunge le colonne alle tabelle già elencate (le altre si scartano).
    fn add_columns(&mut self, columns: Vec<ColumnRow>) {
        use std::collections::HashMap;
        let mut index: HashMap<(&str, &str), (usize, usize)> = HashMap::new();
        for (si, s) in self.schemas.iter().enumerate() {
            for (ti, t) in s.tables.iter().enumerate() {
                index.insert((s.name.as_str(), t.name.as_str()), (si, ti));
            }
        }
        let mut found: Vec<((usize, usize), CatColumn)> = Vec::with_capacity(columns.len());
        for (s, t, c, ty) in columns {
            if let Some(&at) = index.get(&(s.as_str(), t.as_str())) {
                found.push((at, CatColumn { name: c, type_name: ty }));
            }
        }
        drop(index);
        for ((si, ti), c) in found {
            self.schemas[si].tables[ti].columns.push(c);
        }
    }

    /// Copia del catalogo con le colonne dello schema `schema` lette a parte (righe
    /// (tabella, colonna, tipo) in ordine di definizione): lo schema non è più `lazy`.
    pub fn with_columns(&self, schema: &str, columns: Vec<(String, String, String)>) -> Catalog {
        let mut cat = self.clone();
        let Some(s) = cat.schemas.iter_mut().find(|s| s.name == schema) else { return cat };
        s.lazy = false;
        for t in &mut s.tables {
            t.columns.clear();
        }
        cat.add_columns(columns.into_iter().map(|(t, c, ty)| (schema.to_string(), t, c, ty)).collect());
        cat
    }

    /// Segna come `lazy` (colonne da leggere quando servono) gli schemi diversi da `loaded`.
    pub fn lazy_except(mut self, loaded: &str) -> Catalog {
        for s in &mut self.schemas {
            s.lazy = s.name != loaded;
        }
        self
    }

    /// Tabelle e viste in tutto il catalogo.
    pub fn table_count(&self) -> usize {
        self.schemas.iter().map(|s| s.tables.len()).sum()
    }

    /// Colonne lette in tutto il catalogo.
    pub fn column_count(&self) -> usize {
        self.schemas.iter().flat_map(|s| &s.tables).map(|t| t.columns.len()).sum()
    }

    /// Schemi `lazy` di cui servono le colonne per il completamento in `ctx` con le tabelle
    /// `refs` dell'istruzione: quelli delle tabelle citate (o di quella prima del punto).
    pub fn columns_wanted(&self, ctx: &Ctx, refs: &[TableRef]) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        let mut want = |schema: Option<&str>, table: &str| {
            if let Some((s, _)) = self.find_table(schema, table)
                && s.lazy
                && !out.contains(&s.name)
            {
                out.push(s.name.clone());
            }
        };
        match ctx.qualifier.as_deref() {
            Some(q) => match refs.iter().find(|r| r.alias.eq_ignore_ascii_case(q)) {
                Some(r) => want(r.schema.as_deref(), &r.table),
                None => want(None, q),
            },
            None => {
                for r in refs {
                    want(r.schema.as_deref(), &r.table);
                }
            }
        }
        out
    }

    /// Tabella per nome (senza distinguere maiuscole), nello schema `schema` se dato; senza
    /// schema si preferisce quello predefinito, poi il primo che la contiene.
    pub fn find_table(&self, schema: Option<&str>, name: &str) -> Option<(&Schema, &Table)> {
        fn in_schema<'a>(s: &'a Schema, name: &str) -> Option<&'a Table> {
            s.tables.iter().find(|t| t.name.eq_ignore_ascii_case(name))
        }
        if let Some(sn) = schema {
            let s = self.schemas.iter().find(|s| s.name.eq_ignore_ascii_case(sn))?;
            return in_schema(s, name).map(|t| (s, t));
        }
        let mut order: Vec<&Schema> = self.schemas.iter().collect();
        order.sort_by_key(|s| s.name != self.default_schema);
        order.into_iter().find_map(|s| in_schema(s, name).map(|t| (s, t)))
    }

    /// Quante tabelle hanno questo nome (in schemi diversi).
    fn same_name(&self, name: &str) -> usize {
        self.schemas.iter().filter(|s| s.tables.iter().any(|t| t.name.eq_ignore_ascii_case(name))).count()
    }

    /// Nome da scrivere nella query per la tabella `table` dello schema `schema`: con lo schema
    /// davanti, salvo lo schema predefinito o assente, con le virgolette del dialetto se servono.
    pub fn qualified(&self, schema: &str, table: &str, quote: (char, char)) -> String {
        let t = quote_ident(table, quote);
        if schema.is_empty() || schema == self.default_schema || self.schemas.len() == 1 {
            t
        } else {
            format!("{}.{t}", quote_ident(schema, quote))
        }
    }
}

// ---------- nomi e query ----------

/// Parole che come identificatori vanno tra virgolette (le più comuni fra i dialetti).
const RESERVED: &[&str] = &[
    "all", "alter", "and", "as", "asc", "between", "by", "case", "check", "column", "constraint", "create", "cross", "current",
    "date", "default", "delete", "desc", "distinct", "drop", "else", "end", "exists", "from", "full", "group", "having", "in",
    "index", "inner", "insert", "into", "is", "join", "key", "left", "like", "limit", "not", "null", "on", "or", "order",
    "outer", "primary", "references", "right", "select", "set", "table", "then", "time", "timestamp", "to", "union",
    "unique", "update", "user", "using", "values", "view", "when", "where", "with",
];

fn is_keyword(w: &str) -> bool {
    RESERVED.iter().any(|k| k.eq_ignore_ascii_case(w))
}

fn ident_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '$'
}

/// Identificatore com'è se è semplice (lettere, cifre, `_`, `$`, non inizia con una cifra e non
/// è una parola riservata), altrimenti tra le virgolette del dialetto (chiusura raddoppiata).
pub fn quote_ident(name: &str, quote: (char, char)) -> String {
    let simple = name.chars().next().is_some_and(|c| c.is_alphabetic() || c == '_') && name.chars().all(ident_char) && !is_keyword(name);
    if simple {
        name.to_string()
    } else {
        let close = quote.1.to_string();
        format!("{}{}{}", quote.0, name.replace(quote.1, &close.repeat(2)), quote.1)
    }
}

/// Toglie le virgolette da un identificatore (`"a b"`, `[a b]`, `` `a b` ``).
pub fn unquote(s: &str) -> String {
    let s = s.trim();
    let mut ch = s.chars();
    let (Some(first), Some(last)) = (ch.next(), s.chars().last()) else { return String::new() };
    let close = match first {
        '"' => '"',
        '[' => ']',
        '`' => '`',
        _ => return s.to_string(),
    };
    if s.len() >= 2 && last == close {
        let inner = &s[first.len_utf8()..s.len() - close.len_utf8()];
        inner.replace(&format!("{close}{close}"), &close.to_string())
    } else {
        s[first.len_utf8()..].to_string()
    }
}

/// Le prime `n` righe di `table` (già scritto come va nella query) nel dialetto: `SELECT TOP n`,
/// `LIMIT n` o `FETCH FIRST n ROWS ONLY`.
pub fn select_first(style: LimitStyle, table: &str, n: u32) -> String {
    match style {
        LimitStyle::Top => format!("SELECT TOP {n} * FROM {table}"),
        LimitStyle::Limit => format!("SELECT * FROM {table} LIMIT {n}"),
        LimitStyle::FetchFirst => format!("SELECT * FROM {table} FETCH FIRST {n} ROWS ONLY"),
    }
}

// ---------- righe dell'albero ----------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NodeKind {
    Schema,
    Table(TableKind),
    Column,
}

/// Una riga dell'albero dell'explorer del database.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Node {
    pub depth: usize,
    pub kind: NodeKind,
    /// Indici nel catalogo: schema, tabella, colonna (quelli che non servono valgono 0).
    pub schema: usize,
    pub table: usize,
    pub column: usize,
    /// Chiave stabile per ricordare le righe espanse ([`node_key`]).
    pub key: String,
    pub expanded: bool,
    pub has_children: bool,
}

/// Chiave di uno schema (`table` = None) o di una tabella, per l'insieme delle righe espanse.
pub fn node_key(schema: &str, table: Option<&str>) -> String {
    match table {
        Some(t) => format!("t\u{1f}{schema}\u{1f}{t}"),
        None => format!("s\u{1f}{schema}"),
    }
}

/// Righe visibili dell'albero: schemi (saltati se ce n'è uno solo), tabelle e viste, colonne
/// delle tabelle espanse. `expanded` dice se una chiave è espansa.
pub fn nodes(cat: &Catalog, expanded: &dyn Fn(&str) -> bool) -> Vec<Node> {
    let mut out = Vec::new();
    let flat = cat.schemas.len() <= 1;
    for (si, s) in cat.schemas.iter().enumerate() {
        let mut depth = 0;
        if !flat {
            let key = node_key(&s.name, None);
            let open = expanded(&key);
            out.push(Node { depth: 0, kind: NodeKind::Schema, schema: si, table: 0, column: 0, key, expanded: open, has_children: !s.tables.is_empty() });
            if !open {
                continue;
            }
            depth = 1;
        }
        for (ti, t) in s.tables.iter().enumerate() {
            let key = node_key(&s.name, Some(&t.name));
            let open = expanded(&key);
            // Schema `lazy`: le colonne si leggono all'espansione, la freccia c'è comunque.
            out.push(Node { depth, kind: NodeKind::Table(t.kind), schema: si, table: ti, column: 0, key, expanded: open, has_children: s.lazy || !t.columns.is_empty() });
            if open {
                for ci in 0..t.columns.len() {
                    out.push(Node { depth: depth + 1, kind: NodeKind::Column, schema: si, table: ti, column: ci, key: String::new(), expanded: false, has_children: false });
                }
            }
        }
    }
    out
}

// ---------- completamento ----------

/// Dove si trova il cursore per il completamento: parola iniziata (`prefix`, dal byte `start`
/// della riga) ed eventuale qualificatore prima del punto (`alias.`, `schema.`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ctx {
    pub prefix: String,
    pub start: usize,
    pub qualifier: Option<String>,
}

/// Contesto del completamento dal testo della riga fino al cursore. `None` dentro una stringa o
/// un commento, o se non c'è niente da completare (nessun prefisso e nessun punto).
pub fn context(before: &str) -> Option<Ctx> {
    let start = before.char_indices().rev().take_while(|&(_, c)| ident_char(c)).last().map_or(before.len(), |(i, _)| i);
    let prefix = &before[start..];
    if prefix.chars().next().is_some_and(|c| c.is_ascii_digit()) {
        return None;
    }
    // Dentro una stringa o un commento (anche non chiusi) non si completa.
    if let Some(t) = lex(before, false).last()
        && matches!(t.kind, TokKind::Str | TokKind::Comment)
        && t.range.end >= before.len()
        && t.range.start < start
    {
        return None;
    }
    let head = &before[..start];
    let qualifier = head.strip_suffix('.').and_then(|h| {
        let q = match h.chars().last()? {
            '"' | ']' | '`' => {
                let close = h.chars().last()?;
                let open = if close == ']' { '[' } else { close };
                let body = &h[..h.len() - 1];
                let i = body.rfind(open)?;
                &h[i..]
            }
            _ => {
                let i = h.char_indices().rev().take_while(|&(_, c)| ident_char(c)).last().map(|(i, _)| i)?;
                &h[i..]
            }
        };
        Some(unquote(q))
    });
    if qualifier.is_none() && prefix.is_empty() {
        return None;
    }
    Some(Ctx { prefix: prefix.to_string(), start, qualifier })
}

/// Una tabella citata nell'istruzione: nome con cui la si chiama (alias, o il nome stesso),
/// schema se scritto, nome della tabella.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TableRef {
    pub alias: String,
    pub schema: Option<String>,
    pub table: String,
}

/// Parole dopo cui non c'è un alias.
const NOT_ALIAS: &[&str] = &[
    "where", "join", "inner", "left", "right", "full", "outer", "cross", "natural", "on", "using", "group", "order", "having",
    "limit", "offset", "fetch", "union", "except", "intersect", "set", "values", "select", "with", "window", "for", "as",
    "lateral", "straight_join", "default", "returning", "when", "then", "go",
];

/// Tabelle citate dopo `FROM`, `JOIN`, `UPDATE`, `INTO` (e dopo le virgole di un `FROM`), con
/// gli alias (`ordini o`, `ordini AS o`, `dbo.ordini o`).
pub fn table_refs(sql: &str) -> Vec<TableRef> {
    let toks: Vec<_> = lex(sql, false).into_iter().filter(|t| t.kind != TokKind::Comment).collect();
    let text = |i: usize| &sql[toks[i].range.clone()];
    let is_word = |i: usize, w: &str| i < toks.len() && toks[i].kind == TokKind::Word && text(i).eq_ignore_ascii_case(w);
    let is_name = |i: usize| i < toks.len() && matches!(toks[i].kind, TokKind::Word | TokKind::Quoted);
    let is_punct = |i: usize, p: &str| i < toks.len() && toks[i].kind == TokKind::Punct && text(i) == p;
    let mut out = Vec::new();
    // Livello di parentesi del `FROM` aperto: le virgole contano solo a quel livello.
    let mut in_from: Option<i32> = None;
    let mut depth = 0i32;
    let mut i = 0;
    while i < toks.len() {
        if is_punct(i, "(") {
            depth += 1;
        } else if is_punct(i, ")") {
            depth -= 1;
            if in_from.is_some_and(|d| d > depth) {
                in_from = None;
            }
        }
        let starts = ["from", "join", "update", "into"].iter().any(|w| is_word(i, w)) || (in_from == Some(depth) && is_punct(i, ","));
        if is_word(i, "from") {
            in_from = Some(depth);
        } else if ["where", "group", "order", "having", "limit", "union", "set", "select"].iter().any(|w| is_word(i, w)) && in_from == Some(depth) {
            in_from = None;
        }
        if !starts {
            i += 1;
            continue;
        }
        let mut j = i + 1;
        let mut parts: Vec<String> = Vec::new();
        while is_name(j) && !(toks[j].kind == TokKind::Word && is_keyword(text(j)) && parts.is_empty() && !is_punct(j + 1, ".")) {
            parts.push(unquote(text(j)));
            if is_punct(j + 1, ".") && is_name(j + 2) {
                j += 2;
            } else {
                j += 1;
                break;
            }
        }
        if parts.is_empty() {
            i += 1;
            continue;
        }
        let table = parts.pop().unwrap_or_default();
        let schema = parts.pop();
        let mut k = j;
        if is_word(k, "as") {
            k += 1;
        }
        let alias = if is_name(k) && !NOT_ALIAS.iter().any(|w| is_word(k, w)) {
            let a = unquote(text(k));
            j = k + 1;
            a
        } else {
            table.clone()
        };
        out.push(TableRef { alias, schema, table });
        i = j;
    }
    out
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CandKind {
    Column,
    Table(TableKind),
    Schema,
}

/// Una voce del completamento.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Candidate {
    /// Testo da inserire al posto del prefisso (con le virgolette se servono).
    pub text: String,
    /// Nome mostrato.
    pub label: String,
    /// Dettaglio in grigio: tipo della colonna (con la tabella) o schema.
    pub detail: String,
    pub kind: CandKind,
}

/// Voci al massimo nel completamento.
pub const MAX_CANDIDATES: usize = 200;

fn starts_ci(s: &str, prefix: &str) -> bool {
    s.len() >= prefix.len() && s.get(..prefix.len()).is_some_and(|h| h.eq_ignore_ascii_case(prefix))
}

/// Voci del completamento per il contesto `ctx` con le tabelle `refs` dell'istruzione:
/// - dopo `alias.` o `tabella.`: le colonne di quella tabella; dopo `schema.`: le sue tabelle;
/// - altrimenti: le colonne delle tabelle citate, poi le tabelle e gli schemi che iniziano con il
///   prefisso.
///
/// Senza distinguere maiuscole; la voce identica al prefisso da sola non si propone.
pub fn candidates(cat: &Catalog, ctx: &Ctx, refs: &[TableRef], quote: (char, char)) -> Vec<Candidate> {
    let p = ctx.prefix.as_str();
    let mut out: Vec<Candidate> = Vec::new();
    let col = |out: &mut Vec<Candidate>, t: &Table, with_table: bool| {
        let mut cols: Vec<&CatColumn> = t.columns.iter().filter(|c| starts_ci(&c.name, p)).collect();
        cols.sort_by(|a, b| ci_cmp(&a.name, &b.name));
        for c in cols {
            if out.iter().any(|x| x.kind == CandKind::Column && x.label == c.name) {
                continue;
            }
            let detail = if with_table { format!("{} · {}", t.name, c.type_name) } else { c.type_name.clone() };
            out.push(Candidate { text: quote_ident(&c.name, quote), label: c.name.clone(), detail, kind: CandKind::Column });
        }
    };
    if let Some(q) = ctx.qualifier.as_deref() {
        let by_alias = refs.iter().find(|r| r.alias.eq_ignore_ascii_case(q)).and_then(|r| cat.find_table(r.schema.as_deref(), &r.table));
        if let Some((_, t)) = by_alias.or_else(|| cat.find_table(None, q)) {
            col(&mut out, t, false);
        } else if let Some(s) = cat.schemas.iter().find(|s| !s.name.is_empty() && s.name.eq_ignore_ascii_case(q)) {
            for t in s.tables.iter().filter(|t| starts_ci(&t.name, p)) {
                out.push(Candidate { text: quote_ident(&t.name, quote), label: t.name.clone(), detail: s.name.clone(), kind: CandKind::Table(t.kind) });
            }
        }
    } else {
        for r in refs {
            if let Some((_, t)) = cat.find_table(r.schema.as_deref(), &r.table) {
                col(&mut out, t, refs.len() > 1);
            }
        }
        let mut tables: Vec<(&Schema, &Table)> = cat.schemas.iter().flat_map(|s| s.tables.iter().map(move |t| (s, t))).filter(|(_, t)| starts_ci(&t.name, p)).collect();
        tables.sort_by(|a, b| ci_cmp(&a.1.name, &b.1.name));
        for (s, t) in tables {
            let text = if cat.same_name(&t.name) > 1 { cat.qualified(&s.name, &t.name, quote) } else { quote_ident(&t.name, quote) };
            out.push(Candidate { text, label: t.name.clone(), detail: s.name.clone(), kind: CandKind::Table(t.kind) });
        }
        for s in cat.schemas.iter().filter(|s| !s.name.is_empty() && cat.schemas.len() > 1 && starts_ci(&s.name, p)) {
            out.push(Candidate { text: quote_ident(&s.name, quote), label: s.name.clone(), detail: String::new(), kind: CandKind::Schema });
        }
    }
    out.truncate(MAX_CANDIDATES);
    if out.len() == 1 && out[0].label == p {
        out.clear();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::sql::{Auth, SqlConnection};

    fn cat() -> Catalog {
        let t = |s: &str, n: &str, k| (s.to_string(), n.to_string(), k);
        let c = |s: &str, t: &str, n: &str, ty: &str| (s.to_string(), t.to_string(), n.to_string(), ty.to_string());
        Catalog::build(
            vec![t("sales", "Ordini", TableKind::Table), t("dbo", "clienti", TableKind::Table), t("dbo", "v_ordini", TableKind::View), t("sales", "clienti", TableKind::Table)],
            vec![
                c("dbo", "clienti", "id", "int"),
                c("dbo", "clienti", "nome", "nvarchar(80)"),
                c("sales", "Ordini", "id", "int"),
                c("sales", "Ordini", "cliente_id", "int"),
                c("sales", "Ordini", "order", "int"),
                c("x", "fantasma", "a", "int"),
            ],
            "dbo",
            false,
        )
    }

    #[test]
    fn sqlite_without_driver_is_embedded() {
        let mut c = SqlConnection { name: "l".into(), engine: "sqlite".into(), server: "C:\\dati\\app.db".into(), auth: Auth::Password, user: "u".into(), ..Default::default() };
        assert_eq!(c.sqlite_file(), Some("C:\\dati\\app.db"));
        assert_eq!(c.connection_string(), "sqlite:C:\\dati\\app.db");
        assert_eq!(sqlite_path(&c.connection_string()), Some("C:\\dati\\app.db"));
        assert!(!c.needs_password());
        c.driver = "SQLite3 ODBC Driver".into();
        assert_eq!(c.sqlite_file(), None);
        assert_eq!(c.connection_string(), "Driver={SQLite3 ODBC Driver};Database=C:\\dati\\app.db;UID=u");
        let pg = SqlConnection { engine: "postgres".into(), server: "x".into(), ..Default::default() };
        assert_eq!(pg.sqlite_file(), None);
        assert_eq!(sqlite_path("Driver={x};Database=a"), None);
        assert_eq!(sqlite_path("sqlite:  "), None);
    }

    #[test]
    fn build_sorts_and_drops_orphans() {
        let c = cat();
        assert_eq!(c.schemas.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["dbo", "sales"]);
        assert_eq!(c.schemas[0].tables.iter().map(|t| t.name.as_str()).collect::<Vec<_>>(), ["clienti", "v_ordini"]);
        assert_eq!(c.schemas[1].tables.iter().map(|t| t.name.as_str()).collect::<Vec<_>>(), ["clienti", "Ordini"]);
        assert_eq!(c.find_table(None, "CLIENTI").map(|(s, _)| s.name.as_str()), Some("dbo"));
        assert_eq!(c.find_table(Some("sales"), "clienti").map(|(s, _)| s.name.as_str()), Some("sales"));
        assert_eq!(c.find_table(None, "ordini").unwrap().1.columns.len(), 3);
        assert!(c.find_table(None, "fantasma").is_none());
    }

    #[test]
    fn names_and_queries() {
        assert_eq!(quote_ident("ordini", ('[', ']')), "ordini");
        assert_eq!(quote_ident("Order", ('[', ']')), "[Order]");
        assert_eq!(quote_ident("a b", ('"', '"')), "\"a b\"");
        assert_eq!(quote_ident("x\"y", ('"', '"')), "\"x\"\"y\"");
        assert_eq!(quote_ident("1a", ('`', '`')), "`1a`");
        assert_eq!(quote_ident("città", ('"', '"')), "città");
        assert_eq!(unquote("[a]]b]"), "a]b");
        assert_eq!(unquote("\"x\"\"y\""), "x\"y");
        assert_eq!(unquote("plain"), "plain");
        let c = cat();
        assert_eq!(c.qualified("dbo", "clienti", ('[', ']')), "clienti");
        assert_eq!(c.qualified("sales", "Ordini", ('[', ']')), "sales.Ordini");
        assert_eq!(c.qualified("", "t", ('"', '"')), "t");
        assert_eq!(select_first(LimitStyle::Top, "t", 100), "SELECT TOP 100 * FROM t");
        assert_eq!(select_first(LimitStyle::Limit, "t", 100), "SELECT * FROM t LIMIT 100");
        assert_eq!(select_first(LimitStyle::FetchFirst, "t", 5), "SELECT * FROM t FETCH FIRST 5 ROWS ONLY");
        assert_eq!(TableKind::from_type("BASE TABLE"), Some(TableKind::Table));
        assert_eq!(TableKind::from_type("view"), Some(TableKind::View));
        assert_eq!(TableKind::from_type("SYSTEM TABLE"), None);
    }

    #[test]
    fn tree_nodes_follow_expansion() {
        let c = cat();
        let none = nodes(&c, &|_| false);
        assert_eq!(none.len(), 2);
        assert!(none.iter().all(|n| n.kind == NodeKind::Schema && !n.expanded));
        let open = [node_key("dbo", None), node_key("dbo", Some("clienti"))];
        let v = nodes(&c, &|k| open.iter().any(|o| o == k));
        let kinds: Vec<(usize, NodeKind)> = v.iter().map(|n| (n.depth, n.kind)).collect();
        assert_eq!(
            kinds,
            [(0, NodeKind::Schema), (1, NodeKind::Table(TableKind::Table)), (2, NodeKind::Column), (2, NodeKind::Column), (1, NodeKind::Table(TableKind::View)), (0, NodeKind::Schema)]
        );
        assert!(!v[4].has_children);
        // Uno schema solo: tabelle in cima, senza la riga dello schema.
        let single = Catalog::build(vec![("main".into(), "t".into(), TableKind::Table)], vec![], "main", false);
        let v = nodes(&single, &|_| false);
        assert_eq!((v.len(), v[0].depth, v[0].kind), (1, 0, NodeKind::Table(TableKind::Table)));
    }

    #[test]
    fn lazy_schemas_get_their_columns_later() {
        let c = cat().lazy_except("dbo");
        assert!(!c.schemas[0].lazy && c.schemas[1].lazy);
        assert_eq!((c.table_count(), c.column_count()), (4, 5));
        // Tabella di uno schema lazy: espandibile anche senza colonne.
        let open = [node_key("sales", None)];
        let v = nodes(&c, &|k| open.iter().any(|o| o == k));
        assert!(v.iter().filter(|n| matches!(n.kind, NodeKind::Table(_)) && n.schema == 1).all(|n| n.has_children));
        // Completamento su una tabella dello schema lazy: servono le sue colonne.
        let refs = table_refs("select from sales.clienti x, clienti");
        let ctx = Ctx { prefix: String::new(), start: 0, qualifier: None };
        assert_eq!(c.columns_wanted(&ctx, &refs), ["sales"]);
        let q = Ctx { prefix: String::new(), start: 0, qualifier: Some("x".into()) };
        assert_eq!(c.columns_wanted(&q, &refs), ["sales"]);
        let q = Ctx { prefix: String::new(), start: 0, qualifier: Some("clienti".into()) };
        assert!(c.columns_wanted(&q, &refs).is_empty());
        // Le colonne arrivano: lo schema non è più lazy, le vecchie si sostituiscono.
        let rows = vec![("clienti".to_string(), "id".to_string(), "NUMBER".to_string()), ("assente".into(), "x".into(), "y".into())];
        let c2 = c.with_columns("sales", rows);
        assert!(!c2.schemas[1].lazy);
        assert_eq!(c2.find_table(Some("sales"), "clienti").unwrap().1.columns.len(), 1);
        assert!(c2.find_table(Some("sales"), "Ordini").unwrap().1.columns.is_empty());
        assert!(c2.columns_wanted(&ctx, &refs).is_empty());
    }

    #[test]
    fn build_is_fast_on_big_catalogs() {
        let tables: Vec<TableRow> = (0..20_000).map(|i| (format!("S{}", i % 50), format!("T{i}"), TableKind::Table)).collect();
        let columns: Vec<ColumnRow> = (0..200_000).map(|i| (format!("S{}", (i / 10) % 50), format!("T{}", i / 10), format!("C{i}"), "int".into())).collect();
        let t0 = std::time::Instant::now();
        let c = Catalog::build(tables, columns, "S0", false);
        assert_eq!((c.table_count(), c.column_count()), (20_000, 200_000));
        assert!(t0.elapsed().as_secs() < 5, "{:?}", t0.elapsed());
    }

    #[test]
    fn completion_context() {
        assert_eq!(context("select no"), Some(Ctx { prefix: "no".into(), start: 7, qualifier: None }));
        assert_eq!(context("select c."), Some(Ctx { prefix: "".into(), start: 9, qualifier: Some("c".into()) }));
        assert_eq!(context("select [my t].co"), Some(Ctx { prefix: "co".into(), start: 14, qualifier: Some("my t".into()) }));
        assert_eq!(context("from \"a b\".x"), Some(Ctx { prefix: "x".into(), start: 11, qualifier: Some("a b".into()) }));
        assert_eq!(context("select "), None);
        assert_eq!(context("where a = 'ab"), None);
        assert_eq!(context("-- commento ab"), None);
        assert_eq!(context("select 12"), None);
        assert_eq!(context("select 'x' || ab").map(|c| c.prefix), Some("ab".into()));
    }

    #[test]
    fn table_references_and_aliases() {
        let r = table_refs("SELECT o.id FROM sales.Ordini AS o JOIN clienti c ON c.id = o.cliente_id, [dbo].[v_ordini] WHERE 1=1");
        assert_eq!(
            r,
            [
                TableRef { alias: "o".into(), schema: Some("sales".into()), table: "Ordini".into() },
                TableRef { alias: "c".into(), schema: None, table: "clienti".into() },
                TableRef { alias: "v_ordini".into(), schema: Some("dbo".into()), table: "v_ordini".into() },
            ]
        );
        assert_eq!(table_refs("update clienti set nome = 1")[0].alias, "clienti");
        assert_eq!(table_refs("select * from t where x in (select 1 from u)").iter().map(|r| r.table.as_str()).collect::<Vec<_>>(), ["t", "u"]);
        assert_eq!(table_refs("select * from t\nleft join u on 1=1").iter().map(|r| r.alias.as_str()).collect::<Vec<_>>(), ["t", "u"]);
        assert!(table_refs("select 1").is_empty());
    }

    #[test]
    fn completion_candidates() {
        let c = cat();
        let q = ('[', ']');
        let refs = table_refs("select from sales.Ordini o");
        let ctx = |p: &str, qual: Option<&str>| Ctx { prefix: p.into(), start: 0, qualifier: qual.map(str::to_string) };
        // Dopo `o.`: le colonne di Ordini, con le virgolette per le parole riservate.
        let v = candidates(&c, &ctx("", Some("o")), &refs, q);
        assert_eq!(v.iter().map(|x| x.text.as_str()).collect::<Vec<_>>(), ["cliente_id", "id", "[order]"]);
        assert_eq!(v[1].detail, "int");
        // Dopo `sales.`: le tabelle dello schema.
        let v = candidates(&c, &ctx("c", Some("sales")), &[], q);
        assert_eq!((v.len(), v[0].label.as_str(), v[0].kind), (1, "clienti", CandKind::Table(TableKind::Table)));
        // Senza qualificatore: colonne delle tabelle citate, poi tabelle e schemi.
        let v = candidates(&c, &ctx("c", None), &refs, q);
        let labels: Vec<(&str, CandKind)> = v.iter().map(|x| (x.text.as_str(), x.kind)).collect();
        assert_eq!(labels, [("cliente_id", CandKind::Column), ("clienti", CandKind::Table(TableKind::Table)), ("sales.clienti", CandKind::Table(TableKind::Table))]);
        let v = candidates(&c, &ctx("s", None), &[], q);
        assert_eq!(v.iter().map(|x| (x.label.as_str(), x.kind)).collect::<Vec<_>>(), [("sales", CandKind::Schema)]);
        // La sola voce uguale al prefisso non si propone.
        assert!(candidates(&c, &ctx("v_ordini", None), &[], q).is_empty());
        // Tabella non citata ma scritta per nome prima del punto.
        assert_eq!(candidates(&c, &ctx("n", Some("clienti")), &[], q).len(), 1);
    }
}
