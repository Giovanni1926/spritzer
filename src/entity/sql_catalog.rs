//! Catalogo di una connessione SQL (schemi → tabelle e viste → colonne) per l'explorer del
//! database a destra dell'editor e per il completamento dei nomi; SQLite incorporato.
//!
//! Si legge a pezzi, solo ciò che si apre: prima i nomi degli schemi, poi le tabelle di uno schema
//! aperto, poi le colonne di una tabella aperta; ogni ramo ha il suo stato ([`Load`]).
//!
//! Tutto puro e testabile: i rami si leggono nel boundary (`SQLTables`/`SQLColumns` via ODBC,
//! `sqlite_master` e `pragma table_info` per SQLite, src/boundary/system/sql_catalog.rs) e qui si
//! ordinano, si appiattiscono nelle righe dell'albero e si interrogano per il completamento.

use crate::entity::sql::{Engine, LimitStyle, SqlConnection, TokKind, lex};
use std::sync::Arc;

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

/// Contenuto di un ramo dell'albero: si legge solo quando il ramo si apre (o quando serve al
/// completamento).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Load<T> {
    /// Mai letto (o da rileggere dopo «Aggiorna»).
    #[default]
    Unread,
    Loading,
    Ready(T),
    /// Lettura non riuscita, con il messaggio: si riprova riaprendo il ramo.
    Failed(String),
}

impl<T> Load<T> {
    pub fn ready(&self) -> Option<&T> {
        match self {
            Load::Ready(v) => Some(v),
            _ => None,
        }
    }

    pub fn is_unread(&self) -> bool {
        matches!(self, Load::Unread)
    }
}

/// Un ramo dell'albero da leggere a parte.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Branch {
    /// Tabelle e viste di uno schema.
    Tables { schema: String },
    /// Colonne di una tabella o vista.
    Columns { schema: String, table: String },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Table {
    pub name: String,
    pub kind: TableKind,
    /// Colonne in ordine di definizione.
    pub columns: Load<Vec<CatColumn>>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Schema {
    /// Vuoto se il motore non ha schemi (MySQL, file di testo).
    pub name: String,
    /// Tabelle e viste in ordine alfabetico.
    pub tables: Load<Vec<Table>>,
    /// Oltre il limite di lettura: non tutte le tabelle sono nell'elenco.
    pub truncated: bool,
}

/// Elenco degli schemi letto dal database.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Schemas {
    /// Un solo nome vuoto se il motore non ha schemi.
    pub names: Vec<String>,
    /// Schema che non serve scrivere nei nomi; vuoto = sconosciuto.
    pub default: String,
}

/// Tabelle e viste di uno schema lette dal database.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Tables {
    pub rows: Vec<(String, TableKind)>,
    /// Ce n'erano altre oltre il limite di lettura.
    pub truncated: bool,
}

/// Cosa manca al completamento ([`Catalog::wanted`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Wanted {
    /// Rami mai letti da chiedere.
    pub unread: Vec<Branch>,
    /// Qualcosa che serve è già in lettura.
    pub loading: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Catalog {
    /// Schemi in ordine alfabetico, quello predefinito per primo. Dietro `Arc`: il catalogo si
    /// copia a ogni ramo letto, gli schemi che non cambiano no.
    pub schemas: Vec<Arc<Schema>>,
    /// Schema che non serve scrivere nei nomi (`main` per SQLite); vuoto = sconosciuto.
    pub default_schema: String,
}

fn ci_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    a.to_lowercase().cmp(&b.to_lowercase()).then_with(|| a.cmp(b))
}

/// Aggiunge a `out` il ramo `b` se il suo contenuto `l` non è ancora arrivato.
fn want<T>(l: &Load<T>, b: impl FnOnce() -> Branch, out: &mut Wanted) {
    match l {
        Load::Unread => {
            let b = b();
            if !out.unread.contains(&b) {
                out.unread.push(b);
            }
        }
        Load::Loading => out.loading = true,
        Load::Ready(_) | Load::Failed(_) => {}
    }
}

impl Catalog {
    /// Catalogo con i soli nomi degli schemi, tutti da leggere: in ordine alfabetico (senza
    /// distinguere maiuscole), quello predefinito per primo.
    pub fn new(s: Schemas) -> Catalog {
        let def = s.default;
        let mut names = s.names;
        names.sort_by(|a, b| (*a != def).cmp(&(*b != def)).then_with(|| ci_cmp(a, b)));
        names.dedup();
        Catalog { schemas: names.into_iter().map(|name| Arc::new(Schema { name, ..Default::default() })).collect(), default_schema: def }
    }

    fn schema_mut(&mut self, name: &str) -> Option<&mut Schema> {
        self.schemas.iter_mut().find(|s| s.name == name).map(Arc::make_mut)
    }

    fn table_mut(&mut self, schema: &str, table: &str) -> Option<&mut Table> {
        match &mut self.schema_mut(schema)?.tables {
            Load::Ready(ts) => ts.iter_mut().find(|t| t.name == table),
            _ => None,
        }
    }

    /// Tabelle e viste dello schema `schema` arrivate: sostituiscono le precedenti, in ordine
    /// alfabetico e con le colonne da leggere. Niente se lo schema non c'è (più).
    pub fn set_tables(&mut self, schema: &str, t: Tables) {
        let Some(s) = self.schema_mut(schema) else { return };
        let mut seen = std::collections::HashSet::new();
        let mut tables: Vec<Table> = t.rows.into_iter().filter(|(name, _)| seen.insert(name.clone())).map(|(name, kind)| Table { name, kind, columns: Load::Unread }).collect();
        tables.sort_by(|a, b| ci_cmp(&a.name, &b.name));
        s.tables = Load::Ready(tables);
        s.truncated = t.truncated;
    }

    /// Colonne (nome, tipo) della tabella arrivate, in ordine di definizione. Niente se la tabella
    /// non c'è (più).
    pub fn set_columns(&mut self, schema: &str, table: &str, cols: Vec<(String, String)>) {
        if let Some(t) = self.table_mut(schema, table) {
            t.columns = Load::Ready(cols.into_iter().map(|(name, type_name)| CatColumn { name, type_name }).collect());
        }
    }

    /// Il ramo è in lettura.
    pub fn set_loading(&mut self, b: &Branch) {
        match b {
            Branch::Tables { schema } => {
                if let Some(s) = self.schema_mut(schema) {
                    s.tables = Load::Loading;
                    s.truncated = false;
                }
            }
            Branch::Columns { schema, table } => {
                if let Some(t) = self.table_mut(schema, table) {
                    t.columns = Load::Loading;
                }
            }
        }
    }

    /// La lettura del ramo non è riuscita: il resto dell'albero non cambia.
    pub fn set_failed(&mut self, b: &Branch, msg: &str) {
        match b {
            Branch::Tables { schema } => {
                if let Some(s) = self.schema_mut(schema) {
                    s.tables = Load::Failed(msg.to_string());
                    s.truncated = false;
                }
            }
            Branch::Columns { schema, table } => {
                if let Some(t) = self.table_mut(schema, table) {
                    t.columns = Load::Failed(msg.to_string());
                }
            }
        }
    }

    /// Schema predefinito: quello dichiarato dal database o l'unico che c'è.
    fn home_schema(&self) -> Option<&Schema> {
        let by_name = self.schemas.iter().find(|s| s.name == self.default_schema);
        by_name.or_else(|| self.schemas.first().filter(|_| self.schemas.len() == 1)).map(Arc::as_ref)
    }

    /// Schema per nome, senza distinguere maiuscole.
    fn schema_ci(&self, name: &str) -> Option<&Schema> {
        self.schemas.iter().find(|s| !s.name.is_empty() && s.name.eq_ignore_ascii_case(name)).map(Arc::as_ref)
    }

    /// Cosa manca al completamento in `ctx` con le tabelle `refs` dell'istruzione: dopo `alias.` o
    /// `tabella.` le colonne di quella tabella, dopo `schema.` le sue tabelle; altrimenti le colonne
    /// delle tabelle citate e le tabelle dello schema predefinito. Le colonne si chiedono solo dopo
    /// l'elenco delle tabelle del loro schema. Rami in lettura o falliti non si chiedono di nuovo;
    /// mai tutti gli schemi in cerca di un nome.
    pub fn wanted(&self, ctx: &Ctx, refs: &[TableRef]) -> Wanted {
        let mut out = Wanted::default();
        match ctx.qualifier.as_deref() {
            Some(q) => match refs.iter().find(|r| r.alias.eq_ignore_ascii_case(q)) {
                Some(r) => self.want_columns(r.schema.as_deref(), &r.table, &mut out),
                None if self.find_table(None, q).is_none() && self.schema_ci(q).is_some() => self.want_tables(self.schema_ci(q), &mut out),
                None => self.want_columns(None, q, &mut out),
            },
            None => {
                for r in refs {
                    self.want_columns(r.schema.as_deref(), &r.table, &mut out);
                }
                self.want_tables(self.home_schema(), &mut out);
            }
        }
        out
    }

    fn want_tables(&self, s: Option<&Schema>, out: &mut Wanted) {
        if let Some(s) = s {
            want(&s.tables, || Branch::Tables { schema: s.name.clone() }, out);
        }
    }

    /// Colonne di una tabella citata se il suo schema è già letto, altrimenti le tabelle dello schema.
    fn want_columns(&self, schema: Option<&str>, table: &str, out: &mut Wanted) {
        match self.find_table(schema, table) {
            Some((s, t)) => want(&t.columns, || Branch::Columns { schema: s.name.clone(), table: t.name.clone() }, out),
            None => self.want_tables(schema.map_or_else(|| self.home_schema(), |s| self.schema_ci(s)), out),
        }
    }

    /// Tabella già letta per nome (senza distinguere maiuscole), nello schema `schema` se dato;
    /// senza schema si preferisce quello predefinito, poi il primo che la contiene.
    pub fn find_table(&self, schema: Option<&str>, name: &str) -> Option<(&Schema, &Table)> {
        fn in_schema<'a>(s: &'a Schema, name: &str) -> Option<&'a Table> {
            s.tables.ready()?.iter().find(|t| t.name.eq_ignore_ascii_case(name))
        }
        if let Some(sn) = schema {
            let s = self.schemas.iter().find(|s| s.name.eq_ignore_ascii_case(sn))?;
            return in_schema(s, name).map(|t| (s.as_ref(), t));
        }
        // Lo schema predefinito, se c'è, è il primo.
        self.schemas.iter().find_map(|s| in_schema(s, name).map(|t| (s.as_ref(), t)))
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

    /// Ramo a cui appartiene la riga `n` dell'albero: quello che apre (schema, tabella) o quello in
    /// cui si trova (colonna, avviso).
    pub fn branch(&self, n: &Node) -> Option<Branch> {
        let s = self.schemas.get(n.schema)?;
        if matches!(n.kind, NodeKind::Schema | NodeKind::Note { in_table: false, .. }) {
            return Some(Branch::Tables { schema: s.name.clone() });
        }
        let t = s.tables.ready()?.get(n.table)?;
        Some(Branch::Columns { schema: s.name.clone(), table: t.name.clone() })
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

/// Avviso mostrato come riga dentro un ramo aperto.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Note {
    Loading,
    /// Ramo letto e vuoto.
    Empty,
    /// Elenco delle tabelle tagliato al limite di lettura.
    Truncated,
    Failed(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NodeKind {
    Schema,
    Table(TableKind),
    Column,
    /// `in_table`: l'avviso riguarda le colonne di una tabella, non le tabelle di uno schema.
    Note { note: Note, in_table: bool },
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
    /// Si può aprire: schemi e tabelle, anche mai letti (o letti e vuoti).
    pub has_children: bool,
}

/// Chiave di uno schema (`table` = None) o di una tabella, per l'insieme delle righe espanse.
pub fn node_key(schema: &str, table: Option<&str>) -> String {
    match table {
        Some(t) => format!("t\u{1f}{schema}\u{1f}{t}"),
        None => format!("s\u{1f}{schema}"),
    }
}

/// Avviso di un ramo aperto che non ha (ancora) righe da mostrare.
fn note_of<T>(l: &Load<Vec<T>>) -> Option<Note> {
    match l {
        Load::Unread | Load::Loading => Some(Note::Loading),
        Load::Failed(e) => Some(Note::Failed(e.clone())),
        Load::Ready(v) => v.is_empty().then_some(Note::Empty),
    }
}

/// Uno schema solo non ha una riga: le sue tabelle stanno in cima, sempre aperte.
fn is_flat(cat: &Catalog) -> bool {
    cat.schemas.len() <= 1
}

/// Righe visibili dell'albero: schemi (saltati se ce n'è uno solo), tabelle e viste, colonne
/// delle tabelle espanse; nei rami aperti senza righe un avviso (in lettura, vuoto, errore).
/// `expanded` dice se una chiave è espansa.
pub fn nodes(cat: &Catalog, expanded: &dyn Fn(&str) -> bool) -> Vec<Node> {
    let mut out = Vec::new();
    let flat = is_flat(cat);
    let note = |depth: usize, schema: usize, table: usize, note: Note, in_table: bool| Node {
        depth,
        kind: NodeKind::Note { note, in_table },
        schema,
        table,
        column: 0,
        key: String::new(),
        expanded: false,
        has_children: false,
    };
    for (si, s) in cat.schemas.iter().enumerate() {
        let mut depth = 0;
        if !flat {
            let key = node_key(&s.name, None);
            let open = expanded(&key);
            out.push(Node { depth: 0, kind: NodeKind::Schema, schema: si, table: 0, column: 0, key, expanded: open, has_children: true });
            if !open {
                continue;
            }
            depth = 1;
        }
        if let Some(n) = note_of(&s.tables) {
            out.push(note(depth, si, 0, n, false));
        }
        for (ti, t) in s.tables.ready().into_iter().flatten().enumerate() {
            let key = node_key(&s.name, Some(&t.name));
            let open = expanded(&key);
            out.push(Node { depth, kind: NodeKind::Table(t.kind), schema: si, table: ti, column: 0, key, expanded: open, has_children: true });
            if !open {
                continue;
            }
            if let Some(n) = note_of(&t.columns) {
                out.push(note(depth + 1, si, ti, n, true));
            }
            for ci in 0..t.columns.ready().map_or(0, Vec::len) {
                out.push(Node { depth: depth + 1, kind: NodeKind::Column, schema: si, table: ti, column: ci, key: String::new(), expanded: false, has_children: false });
            }
        }
        if s.truncated {
            out.push(note(depth, si, 0, Note::Truncated, false));
        }
    }
    out
}

/// Rami aperti nell'albero e mai letti (schema unico appena scoperto, rami rimasti espansi dopo
/// «Aggiorna»): gli unici da leggere senza un click.
pub fn open_unread(cat: &Catalog, expanded: &dyn Fn(&str) -> bool) -> Vec<Branch> {
    let mut out = Vec::new();
    for s in &cat.schemas {
        if !is_flat(cat) && !expanded(&node_key(&s.name, None)) {
            continue;
        }
        if s.tables.is_unread() {
            out.push(Branch::Tables { schema: s.name.clone() });
        }
        for t in s.tables.ready().into_iter().flatten() {
            if t.columns.is_unread() && expanded(&node_key(&s.name, Some(&t.name))) {
                out.push(Branch::Columns { schema: s.name.clone(), table: t.name.clone() });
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
/// - altrimenti: le colonne delle tabelle citate, poi le tabelle (con lo schema davanti se non è
///   quello predefinito) e gli schemi che iniziano con il prefisso.
///
/// Solo da ciò che è già stato letto: cosa manca lo dice [`Catalog::wanted`].
/// Senza distinguere maiuscole; la voce identica al prefisso da sola non si propone.
pub fn candidates(cat: &Catalog, ctx: &Ctx, refs: &[TableRef], quote: (char, char)) -> Vec<Candidate> {
    let p = ctx.prefix.as_str();
    let mut out: Vec<Candidate> = Vec::new();
    let col = |out: &mut Vec<Candidate>, t: &Table, with_table: bool| {
        let mut cols: Vec<&CatColumn> = t.columns.ready().into_iter().flatten().filter(|c| starts_ci(&c.name, p)).collect();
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
        } else if let Some(s) = cat.schema_ci(q) {
            for t in s.tables.ready().into_iter().flatten().filter(|t| starts_ci(&t.name, p)) {
                out.push(Candidate { text: quote_ident(&t.name, quote), label: t.name.clone(), detail: s.name.clone(), kind: CandKind::Table(t.kind) });
            }
        }
    } else {
        for r in refs {
            if let Some((_, t)) = cat.find_table(r.schema.as_deref(), &r.table) {
                col(&mut out, t, refs.len() > 1);
            }
        }
        let mut tables: Vec<(&Schema, &Table)> =
            cat.schemas.iter().flat_map(|s| s.tables.ready().into_iter().flatten().map(move |t| (s.as_ref(), t))).filter(|(_, t)| starts_ci(&t.name, p)).collect();
        tables.sort_by(|a, b| ci_cmp(&a.1.name, &b.1.name));
        for (s, t) in tables {
            out.push(Candidate { text: cat.qualified(&s.name, &t.name, quote), label: t.name.clone(), detail: s.name.clone(), kind: CandKind::Table(t.kind) });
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

    fn schemas(names: &[&str], default: &str) -> Catalog {
        Catalog::new(Schemas { names: names.iter().map(|s| s.to_string()).collect(), default: default.into() })
    }

    fn tables(rows: &[(&str, TableKind)]) -> Tables {
        Tables { rows: rows.iter().map(|(n, k)| (n.to_string(), *k)).collect(), truncated: false }
    }

    fn cols(c: &[(&str, &str)]) -> Vec<(String, String)> {
        c.iter().map(|(n, t)| (n.to_string(), t.to_string())).collect()
    }

    fn tb(schema: &str) -> Branch {
        Branch::Tables { schema: schema.into() }
    }

    fn co(schema: &str, table: &str) -> Branch {
        Branch::Columns { schema: schema.into(), table: table.into() }
    }

    /// Due schemi con le tabelle lette e le colonne di due tabelle.
    fn cat() -> Catalog {
        let mut c = schemas(&["sales", "dbo"], "dbo");
        c.set_tables("sales", tables(&[("Ordini", TableKind::Table), ("clienti", TableKind::Table)]));
        c.set_tables("dbo", tables(&[("v_ordini", TableKind::View), ("clienti", TableKind::Table)]));
        c.set_columns("dbo", "clienti", cols(&[("id", "int"), ("nome", "nvarchar(80)")]));
        c.set_columns("sales", "Ordini", cols(&[("id", "int"), ("cliente_id", "int"), ("order", "int")]));
        c
    }

    fn keys(open: &[String]) -> impl Fn(&str) -> bool + '_ {
        move |k| open.iter().any(|o| o == k)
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
    fn branches_fill_in_order_and_ignore_orphans() {
        let mut c = schemas(&["sales", "Alfa", "dbo", "sales"], "dbo");
        // Schema predefinito per primo, senza doppioni, niente letto.
        assert_eq!(c.schemas.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["dbo", "Alfa", "sales"]);
        assert!(c.schemas.iter().all(|s| s.tables.is_unread()));
        // Uno schema si legge senza toccare gli altri; tabelle in ordine e senza doppioni.
        c.set_tables("sales", tables(&[("Ordini", TableKind::Table), ("clienti", TableKind::Table), ("Ordini", TableKind::Table)]));
        assert_eq!(c.schemas[2].tables.ready().unwrap().iter().map(|t| t.name.as_str()).collect::<Vec<_>>(), ["clienti", "Ordini"]);
        assert!(c.schemas[0].tables.is_unread());
        assert!(c.find_table(Some("SALES"), "ordini").unwrap().1.columns.is_unread());
        // Un errore resta sul suo ramo.
        c.set_failed(&co("sales", "Ordini"), "no");
        c.set_failed(&tb("dbo"), "negato");
        assert_eq!(c.find_table(None, "ordini").unwrap().1.columns, Load::Failed("no".into()));
        assert_eq!(c.schemas[0].tables, Load::Failed("negato".into()));
        assert!(c.find_table(None, "clienti").unwrap().1.columns.is_unread());
        // Risposte per rami che non ci sono più: nessun effetto.
        let before = c.clone();
        c.set_tables("sparito", tables(&[("t", TableKind::Table)]));
        c.set_columns("sales", "fantasma", cols(&[("a", "int")]));
        c.set_columns("dbo", "clienti", cols(&[("a", "int")]));
        c.set_loading(&co("dbo", "clienti"));
        assert_eq!(c, before);
        // Rileggere uno schema azzera le sue colonne.
        c.set_columns("sales", "clienti", cols(&[("id", "int")]));
        c.set_loading(&tb("sales"));
        assert_eq!(c.schemas[2].tables, Load::Loading);
        c.set_tables("sales", tables(&[("clienti", TableKind::Table)]));
        assert!(c.find_table(None, "clienti").unwrap().1.columns.is_unread());

        let c = cat();
        assert_eq!(c.find_table(None, "CLIENTI").map(|(s, _)| s.name.as_str()), Some("dbo"));
        assert_eq!(c.find_table(Some("sales"), "clienti").map(|(s, _)| s.name.as_str()), Some("sales"));
        assert_eq!(c.find_table(None, "ordini").unwrap().1.columns.ready().map(Vec::len), Some(3));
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
        let v = nodes(&c, &keys(&open));
        let kinds: Vec<(usize, NodeKind)> = v.iter().map(|n| (n.depth, n.kind.clone())).collect();
        assert_eq!(
            kinds,
            [(0, NodeKind::Schema), (1, NodeKind::Table(TableKind::Table)), (2, NodeKind::Column), (2, NodeKind::Column), (1, NodeKind::Table(TableKind::View)), (0, NodeKind::Schema)]
        );
        // Colonne mai lette: la freccia c'è comunque.
        assert!(v[4].has_children);
        assert_eq!(c.branch(&v[0]), Some(tb("dbo")));
        assert_eq!(c.branch(&v[4]), Some(co("dbo", "v_ordini")));
        assert_eq!(c.branch(&v[2]), Some(co("dbo", "clienti")));
    }

    #[test]
    fn open_branches_show_their_state() {
        let note = |n: &Node| match &n.kind {
            NodeKind::Note { note, in_table } => Some((n.depth, note.clone(), *in_table)),
            _ => None,
        };
        let mut c = schemas(&["a", "b"], "");
        // Più schemi: chiusi, con la freccia, e niente da leggere finché non si aprono.
        let v = nodes(&c, &|_| false);
        assert!(v.len() == 2 && v.iter().all(|n| n.has_children));
        assert!(open_unread(&c, &|_| false).is_empty());
        let open = [node_key("a", None), node_key("a", Some("t")), node_key("b", Some("x"))];
        assert_eq!(open_unread(&c, &keys(&open)), [tb("a")]);
        c.set_loading(&tb("a"));
        assert!(open_unread(&c, &keys(&open)).is_empty());
        let v = nodes(&c, &keys(&open));
        assert_eq!((v.len(), note(&v[1])), (3, Some((1, Note::Loading, false))));
        assert_eq!(c.branch(&v[1]), Some(tb("a")));
        c.set_failed(&tb("a"), "negato");
        // Un errore si vede e non si richiede da sé.
        assert!(open_unread(&c, &keys(&open)).is_empty());
        assert_eq!(note(&nodes(&c, &keys(&open))[1]), Some((1, Note::Failed("negato".into()), false)));
        c.set_tables("a", Tables::default());
        assert_eq!(note(&nodes(&c, &keys(&open))[1]), Some((1, Note::Empty, false)));
        // Tabella rimasta espansa: si leggono solo le sue colonne.
        c.set_tables("a", Tables { truncated: true, ..tables(&[("t", TableKind::Table), ("u", TableKind::Table)]) });
        assert_eq!(open_unread(&c, &keys(&open)), [co("a", "t")]);
        c.set_columns("a", "t", Vec::new());
        let v = nodes(&c, &keys(&open));
        assert_eq!(note(&v[2]), Some((2, Note::Empty, true)));
        assert_eq!(c.branch(&v[2]), Some(co("a", "t")));
        assert_eq!(note(&v[4]), Some((1, Note::Truncated, false)));
    }

    #[test]
    fn single_schema_is_flat_and_always_open() {
        for name in ["main", ""] {
            let mut c = schemas(&[name], name);
            assert_eq!(open_unread(&c, &|_| false), [tb(name)]);
            let v = nodes(&c, &|_| false);
            assert_eq!((v.len(), v[0].depth, v[0].kind.clone()), (1, 0, NodeKind::Note { note: Note::Loading, in_table: false }));
            c.set_tables(name, tables(&[("t", TableKind::Table)]));
            // Le tabelle in cima, senza la riga dello schema; mai le colonne in anticipo.
            let v = nodes(&c, &|_| false);
            assert_eq!((v.len(), v[0].depth, v[0].kind.clone()), (1, 0, NodeKind::Table(TableKind::Table)));
            assert!(open_unread(&c, &|_| false).is_empty());
        }
        assert!(nodes(&Catalog::default(), &|_| true).is_empty());
    }

    #[test]
    fn completion_asks_only_what_it_needs() {
        let ctx = |qual: Option<&str>| Ctx { prefix: String::new(), start: 0, qualifier: qual.map(str::to_string) };
        let mut c = schemas(&["dbo", "sales", "hr"], "dbo");
        // Senza contesto: le tabelle dello schema predefinito, mai quelle di tutti.
        assert_eq!(c.wanted(&ctx(None), &[]).unread, [tb("dbo")]);
        assert_eq!(c.wanted(&ctx(Some("SALES")), &[]).unread, [tb("sales")]);
        // Tabella citata con lo schema: prima l'elenco delle tabelle, poi le sue sole colonne.
        let refs = table_refs("select from sales.clienti x, ordini");
        assert_eq!(c.wanted(&ctx(Some("x")), &refs).unread, [tb("sales")]);
        assert_eq!(c.wanted(&ctx(None), &refs).unread, [tb("sales"), tb("dbo")]);
        // In lettura: non si richiede, ma si aspetta.
        c.set_loading(&tb("sales"));
        assert_eq!(c.wanted(&ctx(Some("x")), &refs), Wanted { unread: Vec::new(), loading: true });
        c.set_tables("sales", tables(&[("CLIENTI", TableKind::Table), ("altra", TableKind::Table)]));
        assert_eq!(c.wanted(&ctx(Some("x")), &refs).unread, [co("sales", "CLIENTI")]);
        // Un errore non si richiede a ogni tasto.
        c.set_failed(&co("sales", "CLIENTI"), "no");
        assert_eq!(c.wanted(&ctx(Some("x")), &refs), Wanted::default());
        c.set_failed(&tb("dbo"), "no");
        assert!(c.wanted(&ctx(None), &refs).unread.is_empty());
        c.set_tables("dbo", tables(&[("ordini", TableKind::Table)]));
        assert_eq!(c.wanted(&ctx(None), &refs).unread, [co("dbo", "ordini")]);
        assert_eq!(c.wanted(&ctx(Some("ordini")), &[]).unread, [co("dbo", "ordini")]);
        // Nomi sconosciuti: niente altri schemi letti per cercarli.
        assert!(c.wanted(&ctx(Some("boh")), &refs).unread.is_empty());
        assert!(c.wanted(&ctx(Some("z")), &table_refs("select from manca z")).unread.is_empty());
        // Schema predefinito sconosciuto: si usa l'unico che c'è, altrimenti niente.
        assert!(schemas(&["a", "b"], "").wanted(&ctx(None), &table_refs("select from t")).unread.is_empty());
        assert_eq!(schemas(&["a"], "").wanted(&ctx(None), &[]).unread, [tb("a")]);
        assert_eq!(schemas(&[""], "").wanted(&ctx(None), &[]).unread, [tb("")]);
    }

    #[test]
    fn big_schemas_are_fast() {
        let rows: Vec<(String, TableKind)> = (0..20_000).map(|i| (format!("T{i}"), TableKind::Table)).collect();
        let t0 = std::time::Instant::now();
        let mut c = schemas(&["S0", "S1"], "S0");
        c.set_tables("S0", Tables { rows, truncated: false });
        let shared = c.clone();
        c.set_tables("S1", tables(&[("t", TableKind::Table)]));
        // Gli schemi che non cambiano non si copiano.
        assert!(Arc::ptr_eq(&c.schemas[0], &shared.schemas[0]));
        // Due schemi e, per ogni tabella aperta, la sua riga e quella dell'avviso.
        assert_eq!(nodes(&c, &|_| true).len(), 2 + 2 * 20_001);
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
        // Tabelle di altri schemi già letti: con lo schema davanti.
        assert_eq!(candidates(&c, &ctx("ord", None), &[], q)[0].text, "sales.Ordini");
        // Tabella non citata ma scritta per nome prima del punto.
        assert_eq!(candidates(&c, &ctx("n", Some("clienti")), &[], q).len(), 1);
    }
}
