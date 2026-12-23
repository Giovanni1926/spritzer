//! Catalogo di una connessione SQL (schemi → cartelle per tipo di risorsa → voci → colonne) per
//! l'explorer del database a destra dell'editor e per il completamento dei nomi; SQLite incorporato.
//!
//! Si legge a pezzi, solo ciò che si apre: prima i nomi degli schemi, poi una cartella (tabelle,
//! viste, procedure, …) di uno schema aperto, **a pagine** di [`PAGE`] voci con la riga «Carica
//! altre…» in fondo, poi le colonne di una tabella aperta; ogni ramo ha il suo stato ([`Load`]).
//! Una cartella si può filtrare per nome: il filtro lo applica il database e la lettura riparte
//! dalla prima pagina. Il completamento non dipende dalle pagine lette: chiede a parte i nomi che
//! iniziano con il prefisso scritto ([`Branch::Lookup`]).
//!
//! Tutto puro e testabile: i rami si leggono nel boundary (query per motore di
//! src/entity/sql_objects.rs, `SQLTables`/`SQLColumns` via ODBC, `sqlite_master` per SQLite,
//! src/boundary/system/sql_catalog.rs) e qui si ordinano, si appiattiscono nelle righe dell'albero
//! e si interrogano per il completamento.

use crate::entity::sql::{Engine, LimitStyle, SqlConnection, TokKind, lex};
use crate::entity::sql_assist::{Clause, Matcher, WordKind, case_like, words};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

/// Prefisso della «stringa di connessione» di una connessione SQLite senza driver ODBC: il resto
/// è il percorso del file, aperto da SQLite incorporato (feature di Cargo `sqlite`).
pub const SQLITE_SCHEME: &str = "sqlite:";

/// Voci per pagina di una cartella dell'explorer (e al più per una ricerca del completamento).
pub const PAGE: usize = 500;
/// Ricerche del completamento ricordate per schema (le più vecchie si dimenticano).
const MAX_LOOKUPS: usize = 32;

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

/// Tipo di risorsa di uno schema: una cartella dell'explorer per ognuno che il motore ha.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ObjKind {
    Table,
    View,
    MatView,
    Procedure,
    Function,
    /// Package di Oracle (specifica e corpo insieme).
    Package,
    Sequence,
    Trigger,
    Index,
    Synonym,
    Type,
}

impl ObjKind {
    pub const ALL: [ObjKind; 11] = [
        ObjKind::Table,
        ObjKind::View,
        ObjKind::MatView,
        ObjKind::Procedure,
        ObjKind::Function,
        ObjKind::Package,
        ObjKind::Sequence,
        ObjKind::Trigger,
        ObjKind::Index,
        ObjKind::Synonym,
        ObjKind::Type,
    ];

    /// Dal `TABLE_TYPE` di ODBC o dal `type` di `sqlite_master` (solo tabelle e viste).
    pub fn from_type(t: &str) -> Option<ObjKind> {
        let t = t.trim().to_ascii_uppercase();
        if t.contains("VIEW") {
            Some(ObjKind::View)
        } else if t == "TABLE" || t == "BASE TABLE" || t == "GLOBAL TEMPORARY" || t == "LOCAL TEMPORARY" {
            Some(ObjKind::Table)
        } else {
            None
        }
    }

    /// Ha colonne (si espande, si interroga con SELECT, serve al completamento).
    pub fn has_columns(self) -> bool {
        matches!(self, ObjKind::Table | ObjKind::View | ObjKind::MatView)
    }

    /// Nome della cartella (in italiano: lo traduce la UI).
    pub fn label(self) -> &'static str {
        match self {
            ObjKind::Table => "Tabelle",
            ObjKind::View => "Viste",
            ObjKind::MatView => "Viste materializzate",
            ObjKind::Procedure => "Procedure",
            ObjKind::Function => "Funzioni",
            ObjKind::Package => "Package",
            ObjKind::Sequence => "Sequenze",
            ObjKind::Trigger => "Trigger",
            ObjKind::Index => "Indici",
            ObjKind::Synonym => "Sinonimi",
            ObjKind::Type => "Tipi",
        }
    }

    /// Sigla del badge davanti al nome.
    pub fn badge(self) -> &'static str {
        match self {
            ObjKind::Table => "T",
            ObjKind::View => "V",
            ObjKind::MatView => "MV",
            ObjKind::Procedure => "P",
            ObjKind::Function => "F",
            ObjKind::Package => "PK",
            ObjKind::Sequence => "SQ",
            ObjKind::Trigger => "TR",
            ObjKind::Index => "IX",
            ObjKind::Synonym => "SY",
            ObjKind::Type => "TY",
        }
    }

    /// La cartella è aperta finché l'utente non la chiude (le tabelle, come prima delle cartelle).
    pub fn open_by_default(self) -> bool {
        self == ObjKind::Table
    }
}

/// Cartelle di ogni schema per il motore `e`, solo i tipi che ha.
pub fn object_kinds(e: Engine) -> Vec<ObjKind> {
    use ObjKind::*;
    match e {
        Engine::Oracle => ObjKind::ALL.to_vec(),
        Engine::SqlServer => vec![Table, View, Procedure, Function, Sequence, Trigger, Index, Synonym, Type],
        Engine::Postgres => vec![Table, View, MatView, Procedure, Function, Sequence, Trigger, Index, Type],
        Engine::MySql => vec![Table, View, Procedure, Function, Trigger, Index],
        Engine::Sqlite => vec![Table, View, Index, Trigger],
        // ODBC generico: `SQLTables` e `SQLProcedures`.
        Engine::Snowflake | Engine::Databricks | Engine::Generic => vec![Table, View, Procedure],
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

/// Una voce di una cartella (o di una ricerca del completamento).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Obj {
    pub name: String,
    pub kind: ObjKind,
    /// Tabella di un indice o di un trigger, destinazione di un sinonimo; vuoto se non serve.
    pub parent: String,
}

impl Obj {
    pub fn new(name: impl Into<String>, kind: ObjKind) -> Obj {
        Obj { name: name.into(), kind, parent: String::new() }
    }
}

/// Una pagina di voci letta dal database.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Page {
    pub rows: Vec<Obj>,
    /// Ce ne sono altre dopo queste.
    pub more: bool,
}

impl Page {
    /// Pagina da `rows` lette chiedendone `page + 1`: l'ultima, se c'è, dice solo che ce ne sono altre.
    pub fn from_rows(mut rows: Vec<Obj>, page: usize) -> Page {
        let more = rows.len() > page;
        rows.truncate(page);
        Page { rows, more }
    }

    /// Più pagine (una per tipo) in una sola, in ordine di nome e al più `page` voci.
    pub fn merge(pages: Vec<Page>, page: usize) -> Page {
        let mut more = pages.iter().any(|p| p.more);
        let mut rows: Vec<Obj> = pages.into_iter().flat_map(|p| p.rows).collect();
        rows.sort_by(|a, b| ci_cmp(&a.name, &b.name));
        if rows.len() > page {
            more = true;
            rows.truncate(page);
        }
        Page { rows, more }
    }
}

/// Altre voci da leggere in fondo a una cartella.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum More {
    /// Lette tutte.
    #[default]
    No,
    /// Ce ne sono altre: riga «Carica altre…».
    Yes,
    Loading,
    Failed(String),
}

/// Una cartella di uno schema: le voci di un tipo, a pagine, con il filtro per nome.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Folder {
    pub kind: ObjKind,
    /// Voci lette finora (le pagine una dopo l'altra), in ordine di nome.
    pub items: Load<Vec<Obj>>,
    pub more: More,
    /// Filtro per nome applicato dal database (vuoto = nessuno).
    pub filter: String,
}

impl Folder {
    fn new(kind: ObjKind) -> Folder {
        Folder { kind, items: Load::Unread, more: More::No, filter: String::new() }
    }

    /// Tutte le voci lette, senza filtro.
    fn complete(&self) -> bool {
        self.filter.is_empty() && self.items.ready().is_some() && self.more == More::No
    }
}

/// Nomi di tabelle e viste che iniziano con `prefix`, chiesti dal completamento.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Lookup {
    pub prefix: String,
    pub found: Load<Page>,
}

/// Un ramo dell'albero (o una richiesta) da leggere a parte.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Branch {
    /// Una pagina di una cartella: le voci di tipo `kind` dalla `offset`-esima, con il filtro.
    Objects { schema: String, kind: ObjKind, filter: String, offset: usize },
    /// Colonne di una tabella o vista.
    Columns { schema: String, table: String },
    /// Tabelle e viste che iniziano con `prefix` (completamento).
    Lookup { schema: String, prefix: String },
    /// Testo della definizione di una voce, da inserire nell'editor (non tocca l'albero).
    Definition { schema: String, kind: ObjKind, name: String },
    /// Struttura di una tabella o vista per il popup di `Ctrl+click` (non tocca l'albero):
    /// colonne, vincoli, indici e trigger ([`crate::entity::sql_table_info`]).
    TableInfo { schema: String, table: String },
}

impl Branch {
    /// Prima pagina della cartella `kind` dello schema, con il filtro.
    pub fn first(schema: &str, kind: ObjKind, filter: &str) -> Branch {
        Branch::Objects { schema: schema.to_string(), kind, filter: filter.to_string(), offset: 0 }
    }
}

/// Risposta del database a un [`Branch`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answer {
    /// Per `Objects` e `Lookup`.
    Page(Page),
    /// Per `Columns`: (nome, tipo) in ordine di definizione.
    Columns(Vec<(String, String)>),
    /// Per `Definition`.
    Text(String),
    /// Per `TableInfo`.
    Info(Box<crate::entity::sql_table_info::TableInfo>),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Schema {
    /// Vuoto se il motore non ha schemi (MySQL, file di testo).
    pub name: String,
    /// Una cartella per tipo di risorsa del motore.
    pub folders: Vec<Folder>,
    /// Colonne delle tabelle e viste lette, per nome esatto.
    pub columns: HashMap<String, Load<Vec<CatColumn>>>,
    /// Ricerche del completamento, la più recente in fondo.
    pub lookups: Vec<Lookup>,
}

static UNREAD_COLUMNS: Load<Vec<CatColumn>> = Load::Unread;

impl Schema {
    /// Colonne della tabella `table` (nome esatto).
    pub fn columns_of(&self, table: &str) -> &Load<Vec<CatColumn>> {
        self.columns.get(table).unwrap_or(&UNREAD_COLUMNS)
    }

    #[cfg(test)]
    pub fn folder(&self, kind: ObjKind) -> Option<&Folder> {
        self.folders.iter().find(|f| f.kind == kind)
    }

    fn folder_mut(&mut self, kind: ObjKind) -> Option<&mut Folder> {
        self.folders.iter_mut().find(|f| f.kind == kind)
    }

    /// Tabelle e viste note: quelle delle cartelle lette e quelle trovate dal completamento.
    fn tables(&self) -> impl Iterator<Item = &Obj> {
        let folders = self.folders.iter().filter(|f| f.kind.has_columns()).flat_map(|f| f.items.ready().into_iter().flatten());
        let found = self.lookups.iter().flat_map(|l| l.found.ready().into_iter().flat_map(|p| p.rows.iter()));
        folders.chain(found)
    }

    /// Tabella o vista nota con questo nome esatto.
    fn knows(&self, table: &str) -> bool {
        self.tables().any(|t| t.name == table)
    }

    /// Tabella o vista nota per nome, senza distinguere maiuscole.
    fn table_ci(&self, name: &str) -> Option<&Obj> {
        self.tables().find(|t| t.name.eq_ignore_ascii_case(name))
    }

    /// Tutte le tabelle e viste sono lette (cartelle senza filtro e senza altre pagine).
    fn names_complete(&self) -> bool {
        self.folders.iter().filter(|f| f.kind.has_columns()).all(Folder::complete)
    }
}

/// Elenco degli schemi letto dal database.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Schemas {
    /// Un solo nome vuoto se il motore non ha schemi.
    pub names: Vec<String>,
    /// Schema che non serve scrivere nei nomi; vuoto = sconosciuto.
    pub default: String,
    /// Motore riconosciuto dal driver: decide le cartelle ([`object_kinds`]).
    pub engine: Engine,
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
    /// Motore riconosciuto dal driver.
    pub engine: Engine,
}

/// Ordine per nome senza distinguere maiuscole (a parità, quello esatto); senza allocazioni.
fn ci_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    a.chars().flat_map(char::to_lowercase).cmp(b.chars().flat_map(char::to_lowercase)).then_with(|| a.cmp(b))
}

/// Aggiunge a `out` il ramo `b` se il suo contenuto `l` non è ancora arrivato.
fn want<T>(l: &Load<T>, b: impl FnOnce() -> Branch, out: &mut Wanted) {
    match l {
        Load::Unread => push_once(b(), out),
        Load::Loading => out.loading = true,
        Load::Ready(_) | Load::Failed(_) => {}
    }
}

fn push_once(b: Branch, out: &mut Wanted) {
    if !out.unread.contains(&b) {
        out.unread.push(b);
    }
}

/// Voci senza doppioni (stesso nome e stesso padre).
fn dedup(rows: Vec<Obj>, seen: &mut std::collections::HashSet<(String, String)>) -> Vec<Obj> {
    rows.into_iter().filter(|o| seen.insert((o.name.clone(), o.parent.clone()))).collect()
}

impl Catalog {
    /// Catalogo con i soli nomi degli schemi, tutti da leggere: in ordine alfabetico (senza
    /// distinguere maiuscole), quello predefinito per primo; in ognuno le cartelle del motore.
    pub fn new(s: Schemas) -> Catalog {
        let def = s.default;
        let mut names = s.names;
        names.sort_by(|a, b| (*a != def).cmp(&(*b != def)).then_with(|| ci_cmp(a, b)));
        names.dedup();
        let kinds = object_kinds(s.engine);
        let schema = |name| Arc::new(Schema { name, folders: kinds.iter().map(|&k| Folder::new(k)).collect(), ..Default::default() });
        Catalog { schemas: names.into_iter().map(schema).collect(), default_schema: def, engine: s.engine }
    }

    fn schema_mut(&mut self, name: &str) -> Option<&mut Schema> {
        self.schemas.iter_mut().find(|s| s.name == name).map(Arc::make_mut)
    }

    /// Il ramo è in lettura. Per la prima pagina di una cartella vale anche come cambio di filtro:
    /// le voci di prima si scartano (e con loro le colonne lette delle tabelle che conteneva).
    pub fn set_loading(&mut self, b: &Branch) {
        match b {
            Branch::Objects { schema, kind, filter, offset } => {
                let Some(s) = self.schema_mut(schema) else { return };
                let Some(f) = s.folder_mut(*kind) else { return };
                if *offset == 0 {
                    let old = std::mem::replace(&mut f.items, Load::Loading);
                    f.more = More::No;
                    f.filter = filter.clone();
                    if kind.has_columns() {
                        // Colonne in lettura no: la risposta che arriva vale ancora.
                        for o in old.ready().into_iter().flatten() {
                            if !matches!(s.columns.get(&o.name), Some(Load::Loading)) {
                                s.columns.remove(&o.name);
                            }
                        }
                    }
                } else if f.filter == *filter && f.items.ready().is_some_and(|v| v.len() == *offset) {
                    f.more = More::Loading;
                }
            }
            Branch::Columns { schema, table } => {
                if let Some(s) = self.schema_mut(schema).filter(|s| s.knows(table)) {
                    s.columns.insert(table.clone(), Load::Loading);
                }
            }
            Branch::Lookup { schema, prefix } => {
                let Some(s) = self.schema_mut(schema) else { return };
                s.lookups.retain(|l| l.prefix != *prefix);
                s.lookups.push(Lookup { prefix: prefix.clone(), found: Load::Loading });
                if s.lookups.len() > MAX_LOOKUPS {
                    // Si dimentica la più vecchia non in lettura.
                    if let Some(i) = s.lookups.iter().position(|l| l.found != Load::Loading) {
                        s.lookups.remove(i);
                    }
                }
            }
            Branch::Definition { .. } | Branch::TableInfo { .. } => {}
        }
    }

    /// La lettura del ramo non è riuscita: il resto dell'albero non cambia. Una pagina dopo la
    /// prima lascia le voci già lette e mostra l'errore sulla riga «Carica altre…».
    pub fn set_failed(&mut self, b: &Branch, msg: &str) {
        match b {
            Branch::Objects { schema, kind, filter, offset } => {
                let Some(f) = self.schema_mut(schema).and_then(|s| s.folder_mut(*kind)) else { return };
                if f.filter != *filter {
                    return;
                }
                if *offset == 0 {
                    f.items = Load::Failed(msg.to_string());
                    f.more = More::No;
                } else if f.items.ready().is_some_and(|v| v.len() == *offset) {
                    f.more = More::Failed(msg.to_string());
                }
            }
            Branch::Columns { schema, table } => {
                if let Some(s) = self.schema_mut(schema).filter(|s| s.knows(table)) {
                    s.columns.insert(table.clone(), Load::Failed(msg.to_string()));
                }
            }
            Branch::Lookup { schema, prefix } => {
                if let Some(l) = self.schema_mut(schema).and_then(|s| s.lookups.iter_mut().find(|l| l.prefix == *prefix)) {
                    l.found = Load::Failed(msg.to_string());
                }
            }
            Branch::Definition { .. } | Branch::TableInfo { .. } => {}
        }
    }

    /// Risposta arrivata per il ramo `b`. Si scarta se non corrisponde più a ciò che l'albero
    /// mostra (schema sparito, filtro cambiato, pagina che non segue le voci lette).
    pub fn apply(&mut self, b: &Branch, a: Answer) {
        match (b, a) {
            (Branch::Objects { schema, kind, filter, offset }, Answer::Page(p)) => {
                let Some(f) = self.schema_mut(schema).and_then(|s| s.folder_mut(*kind)) else { return };
                if f.filter != *filter {
                    return;
                }
                let more = if p.more { More::Yes } else { More::No };
                if *offset == 0 {
                    let mut rows = dedup(p.rows, &mut Default::default());
                    rows.iter_mut().for_each(|o| o.kind = *kind);
                    f.items = Load::Ready(rows);
                    f.more = more;
                } else if let Load::Ready(items) = &mut f.items
                    && items.len() == *offset
                {
                    let mut seen = items.iter().map(|o| (o.name.clone(), o.parent.clone())).collect();
                    let mut rows = dedup(p.rows, &mut seen);
                    rows.iter_mut().for_each(|o| o.kind = *kind);
                    items.extend(rows);
                    f.more = more;
                }
            }
            (Branch::Columns { schema, table }, Answer::Columns(cols)) => self.set_columns(schema, table, cols),
            (Branch::Lookup { schema, prefix }, Answer::Page(p)) => {
                if let Some(l) = self.schema_mut(schema).and_then(|s| s.lookups.iter_mut().find(|l| l.prefix == *prefix)) {
                    l.found = Load::Ready(p);
                }
            }
            _ => {}
        }
    }

    /// Colonne (nome, tipo) della tabella arrivate, in ordine di definizione. Niente se la tabella
    /// non è (più) fra quelle note.
    pub fn set_columns(&mut self, schema: &str, table: &str, cols: Vec<(String, String)>) {
        if let Some(s) = self.schema_mut(schema).filter(|s| s.knows(table)) {
            s.columns.insert(table.to_string(), Load::Ready(cols.into_iter().map(|(name, type_name)| CatColumn { name, type_name }).collect()));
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
    /// `tabella.` le colonne di quella tabella, dopo `schema.` i suoi nomi; altrimenti le colonne
    /// delle tabelle citate e i nomi dello schema predefinito che iniziano con il prefisso. I nomi
    /// si chiedono a parte ([`Branch::Lookup`]) solo se le cartelle lette non li hanno già tutti e
    /// nessuna ricerca con un prefisso più corto li ha trovati tutti; le colonne solo di tabelle
    /// note. Rami in lettura o falliti non si chiedono di nuovo; mai tutti gli schemi.
    pub fn wanted(&self, ctx: &Ctx, refs: &[TableRef]) -> Wanted {
        let mut out = Wanted::default();
        match ctx.qualifier.as_deref() {
            Some(q) => match refs.iter().find(|r| r.alias.eq_ignore_ascii_case(q)) {
                Some(r) => self.want_columns(r.schema.as_deref(), &r.table, &mut out),
                None if self.find_table(None, q).is_none() && self.schema_ci(q).is_some() => self.want_names(self.schema_ci(q), &ctx.prefix, &mut out),
                None => self.want_columns(None, q, &mut out),
            },
            None => {
                for r in refs {
                    self.want_columns(r.schema.as_deref(), &r.table, &mut out);
                }
                self.want_names(self.home_schema(), &ctx.prefix, &mut out);
            }
        }
        out
    }

    /// Nomi di tabelle e viste dello schema `s` che iniziano con `prefix`.
    fn want_names(&self, s: Option<&Schema>, prefix: &str, out: &mut Wanted) {
        let Some(s) = s else { return };
        if s.names_complete() {
            return;
        }
        for l in s.lookups.iter().filter(|l| starts_ci(prefix, &l.prefix)) {
            match &l.found {
                // Trovati tutti con un prefisso più corto (o uguale).
                Load::Ready(p) if !p.more => return,
                Load::Loading => {
                    out.loading = true;
                    return;
                }
                // Stesso prefisso: si è già chiesto quanto si poteva (o non è riuscito).
                _ if l.prefix.len() == prefix.len() => return,
                _ => {}
            }
        }
        push_once(Branch::Lookup { schema: s.name.clone(), prefix: prefix.to_string() }, out);
    }

    /// Colonne di una tabella citata se è nota, altrimenti la ricerca del suo nome nello schema.
    fn want_columns(&self, schema: Option<&str>, table: &str, out: &mut Wanted) {
        match self.find_table(schema, table) {
            Some((s, t)) => want(s.columns_of(&t.name), || Branch::Columns { schema: s.name.clone(), table: t.name.clone() }, out),
            None => self.want_names(schema.map_or_else(|| self.home_schema(), |s| self.schema_ci(s)), table, out),
        }
    }

    /// Tabella o vista nota per nome (senza distinguere maiuscole), nello schema `schema` se dato;
    /// senza schema si preferisce quello predefinito, poi il primo che la contiene.
    pub fn find_table(&self, schema: Option<&str>, name: &str) -> Option<(&Schema, &Obj)> {
        if let Some(sn) = schema {
            let s = self.schemas.iter().find(|s| s.name.eq_ignore_ascii_case(sn))?;
            return s.table_ci(name).map(|t| (s.as_ref(), t));
        }
        // Lo schema predefinito, se c'è, è il primo.
        self.schemas.iter().find_map(|s| s.table_ci(name).map(|t| (s.as_ref(), t)))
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

    /// Cartella della riga `n` (schema e cartella esistenti).
    pub fn folder_of(&self, n: &Node) -> Option<(&Schema, &Folder)> {
        let s = self.schemas.get(n.schema)?;
        Some((s, s.folders.get(n.folder)?))
    }

    /// Voce della riga `n` (voce, colonna o avviso nelle colonne).
    pub fn obj_of(&self, n: &Node) -> Option<(&Schema, &Obj)> {
        let (s, f) = self.folder_of(n)?;
        Some((s, f.items.ready()?.get(n.item)?))
    }

    /// Ramo a cui appartiene la riga `n` dell'albero: quello che apre (cartella, tabella) o quello
    /// in cui si trova (colonna, avviso, filtro); «Carica altre…» è la pagina successiva. Le voci
    /// senza colonne e gli schemi non ne hanno.
    pub fn branch(&self, n: &Node) -> Option<Branch> {
        let (s, f) = self.folder_of(n)?;
        match n.kind {
            NodeKind::Folder(_) | NodeKind::Filter | NodeKind::Note { in_table: false, .. } => Some(Branch::first(&s.name, f.kind, &f.filter)),
            NodeKind::More => Some(Branch::Objects { schema: s.name.clone(), kind: f.kind, filter: f.filter.clone(), offset: f.items.ready().map_or(0, Vec::len) }),
            NodeKind::Object(k) if !k.has_columns() => None,
            NodeKind::Object(_) | NodeKind::Column | NodeKind::Note { in_table: true, .. } => {
                let o = self.obj_of(n)?.1;
                Some(Branch::Columns { schema: s.name.clone(), table: o.name.clone() })
            }
            NodeKind::Schema => None,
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

/// Avviso mostrato come riga dentro un ramo aperto.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Note {
    Loading,
    /// Ramo letto e vuoto.
    Empty,
    Failed(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NodeKind {
    Schema,
    /// Cartella di un tipo di risorsa.
    Folder(ObjKind),
    /// Voce di una cartella.
    Object(ObjKind),
    Column,
    /// Filtro per nome della cartella (attivo o in scrittura), prima riga della cartella.
    Filter,
    /// «Carica altre…» in fondo a una cartella letta solo in parte (o la pagina in lettura, o il
    /// suo errore).
    More,
    /// `in_table`: l'avviso riguarda le colonne di una tabella, non le voci di una cartella.
    Note { note: Note, in_table: bool },
}

/// Una riga dell'albero dell'explorer del database.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Node {
    pub depth: usize,
    pub kind: NodeKind,
    /// Indici nel catalogo: schema, cartella, voce, colonna (quelli che non servono valgono 0).
    pub schema: usize,
    pub folder: usize,
    pub item: usize,
    pub column: usize,
    /// Chiave stabile per ricordare le righe espanse ([`schema_key`], [`folder_key`], [`object_key`]).
    pub key: String,
    pub expanded: bool,
    /// Si può aprire: schemi, cartelle e tabelle, anche mai letti (o letti e vuoti).
    pub has_children: bool,
}

pub fn schema_key(schema: &str) -> String {
    format!("s\u{1f}{schema}")
}

/// Chiave di una cartella. Per quelle aperte da sé ([`ObjKind::open_by_default`]) la chiave
/// nell'insieme delle espanse vuol dire «chiusa».
pub fn folder_key(schema: &str, kind: ObjKind) -> String {
    format!("f\u{1f}{schema}\u{1f}{kind:?}")
}

pub fn object_key(schema: &str, kind: ObjKind, name: &str) -> String {
    format!("o\u{1f}{schema}\u{1f}{kind:?}\u{1f}{name}")
}

/// Avviso di un ramo aperto che non ha (ancora) righe da mostrare.
fn note_of<T>(l: &Load<Vec<T>>) -> Option<Note> {
    match l {
        Load::Unread | Load::Loading => Some(Note::Loading),
        Load::Failed(e) => Some(Note::Failed(e.clone())),
        Load::Ready(v) => v.is_empty().then_some(Note::Empty),
    }
}

/// Uno schema solo non ha una riga: le sue cartelle stanno in cima, sempre a vista.
fn is_flat(cat: &Catalog) -> bool {
    cat.schemas.len() <= 1
}

/// La cartella è aperta: per quelle aperte da sé la chiave segna la chiusura.
fn folder_open(schema: &str, kind: ObjKind, expanded: &dyn Fn(&str) -> bool) -> bool {
    expanded(&folder_key(schema, kind)) != kind.open_by_default()
}

/// Righe visibili dell'albero: schemi (saltati se ce n'è uno solo), cartelle, voci delle cartelle
/// aperte (con il filtro in cima se c'è e «Carica altre…» in fondo se non sono tutte), colonne
/// delle tabelle espanse; nei rami aperti senza righe un avviso (in lettura, vuoto, errore).
/// `expanded` dice se una chiave è espansa; `editing` = cartella (schema, tipo) di cui si sta
/// scrivendo il filtro.
pub fn nodes(cat: &Catalog, expanded: &dyn Fn(&str) -> bool, editing: Option<(&str, ObjKind)>) -> Vec<Node> {
    let mut out = Vec::new();
    let flat = is_flat(cat);
    let row = |depth: usize, kind: NodeKind, schema: usize, folder: usize, item: usize| Node {
        depth,
        kind,
        schema,
        folder,
        item,
        column: 0,
        key: String::new(),
        expanded: false,
        has_children: false,
    };
    for (si, s) in cat.schemas.iter().enumerate() {
        let mut depth = 0;
        if !flat {
            let key = schema_key(&s.name);
            let open = expanded(&key);
            out.push(Node { key, expanded: open, has_children: true, ..row(0, NodeKind::Schema, si, 0, 0) });
            if !open {
                continue;
            }
            depth = 1;
        }
        for (fi, f) in s.folders.iter().enumerate() {
            let open = folder_open(&s.name, f.kind, expanded);
            out.push(Node { key: folder_key(&s.name, f.kind), expanded: open, has_children: true, ..row(depth, NodeKind::Folder(f.kind), si, fi, 0) });
            if !open {
                continue;
            }
            let d = depth + 1;
            if !f.filter.is_empty() || editing == Some((s.name.as_str(), f.kind)) {
                out.push(row(d, NodeKind::Filter, si, fi, 0));
            }
            if let Some(n) = note_of(&f.items) {
                out.push(row(d, NodeKind::Note { note: n, in_table: false }, si, fi, 0));
            }
            for (oi, o) in f.items.ready().into_iter().flatten().enumerate() {
                let cols = o.kind.has_columns();
                let key = if cols { object_key(&s.name, o.kind, &o.name) } else { String::new() };
                let open = cols && expanded(&key);
                out.push(Node { key, expanded: open, has_children: cols, ..row(d, NodeKind::Object(o.kind), si, fi, oi) });
                if !open {
                    continue;
                }
                let c = s.columns_of(&o.name);
                if let Some(n) = note_of(c) {
                    out.push(row(d + 1, NodeKind::Note { note: n, in_table: true }, si, fi, oi));
                }
                for ci in 0..c.ready().map_or(0, Vec::len) {
                    out.push(Node { column: ci, ..row(d + 1, NodeKind::Column, si, fi, oi) });
                }
            }
            if f.items.ready().is_some() && f.more != More::No {
                out.push(row(d, NodeKind::More, si, fi, 0));
            }
        }
    }
    out
}

/// Rami aperti nell'albero e mai letti (cartelle aperte da sé, rami rimasti espansi dopo
/// «Aggiorna»): gli unici da leggere senza un click.
pub fn open_unread(cat: &Catalog, expanded: &dyn Fn(&str) -> bool) -> Vec<Branch> {
    let mut out = Vec::new();
    for s in &cat.schemas {
        if !is_flat(cat) && !expanded(&schema_key(&s.name)) {
            continue;
        }
        for f in s.folders.iter().filter(|f| folder_open(&s.name, f.kind, expanded)) {
            if f.items.is_unread() {
                out.push(Branch::first(&s.name, f.kind, &f.filter));
            }
            for o in f.items.ready().into_iter().flatten().filter(|o| o.kind.has_columns()) {
                let b = Branch::Columns { schema: s.name.clone(), table: o.name.clone() };
                if s.columns_of(&o.name).is_unread() && expanded(&object_key(&s.name, o.kind, &o.name)) && !out.contains(&b) {
                    out.push(b);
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


// ---------- nome sotto il mouse (Ctrl+click) ----------

/// Nome (anche composto, `schema.tabella`, `alias.colonna`) sotto una posizione della riga: le
/// parti senza virgolette, quella indicata e i byte della riga da sottolineare.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NameAt {
    pub parts: Vec<String>,
    /// Parti scritte tra virgolette (il database le prende com'è, maiuscole comprese).
    pub quoted: Vec<bool>,
    /// Parte sotto la posizione.
    pub index: usize,
    /// Byte della parte sotto la posizione.
    pub start: usize,
    pub end: usize,
}

impl NameAt {
    /// Per risolverla serve sapere gli alias dell'istruzione (nome semplice o prima parte).
    pub fn needs_refs(&self) -> bool {
        self.index == 0
    }
}

/// Nome sotto il byte `col` della riga `line` (parola o identificatore tra virgolette), con le parti
/// unite da `.` prima e dopo. `None` fuori da un nome (stringhe, commenti, numeri, spazi).
pub fn name_at(line: &str, col: usize) -> Option<NameAt> {
    let toks = lex(line, false);
    let is_name = |i: usize| toks.get(i).is_some_and(|t| matches!(t.kind, TokKind::Word | TokKind::Quoted));
    let is_dot = |i: usize| toks.get(i).is_some_and(|t| t.kind == TokKind::Punct && &line[t.range.clone()] == ".");
    let at = toks.iter().position(|t| t.range.start <= col && col < t.range.end)?;
    if !is_name(at) {
        return None;
    }
    let mut first = at;
    while first >= 2 && is_dot(first - 1) && is_name(first - 2) {
        first -= 2;
    }
    let mut last = at;
    while is_dot(last + 1) && is_name(last + 2) {
        last += 2;
    }
    let parts = (first..=last).step_by(2).map(|i| unquote(&line[toks[i].range.clone()])).collect();
    let quoted = (first..=last).step_by(2).map(|i| toks[i].kind == TokKind::Quoted).collect();
    Some(NameAt { parts, quoted, index: (at - first) / 2, start: toks[at].range.start, end: toks[at].range.end })
}

/// Tabella o vista nota indicata dal nome `n` (schema, nome, tipo): un nome semplice può essere un
/// alias dell'istruzione (`refs`) o il nome della tabella; con lo schema davanti (`schema.tabella`)
/// la tabella di quello schema. Le colonne (`alias.colonna`) e gli schemi non sono tabelle. Solo dal
/// catalogo già letto: nessuna lettura.
pub fn resolve_name(cat: &Catalog, n: &NameAt, refs: &[TableRef]) -> Option<(String, String, ObjKind)> {
    let prefix = n.parts.get(..=n.index)?;
    let hit = match prefix {
        [w] => refs
            .iter()
            .filter(|r| r.alias.eq_ignore_ascii_case(w))
            .find_map(|r| cat.find_table(r.schema.as_deref(), &r.table))
            .or_else(|| cat.find_table(None, w)),
        [.., s, t] => cat.find_table(Some(s), t),
        [] => None,
    }?;
    Some((hit.0.name.clone(), hit.1.name.clone(), hit.1.kind))
}

/// Tabella non (ancora) nel catalogo letto ma scritta dove va una tabella (`clause` è il punto
/// della query prima del nome, [`crate::entity::sql_assist::clause_at`]: dopo FROM/JOIN/INTO/
/// UPDATE/TABLE o una virgola del FROM): (schema, nome) da chiedere al database. Lo schema è
/// quello scritto (`schema.tabella`, con il nome esatto se lo schema è noto) o quello predefinito;
/// i nomi senza virgolette nel caso del motore (maiuscolo per Oracle e Snowflake, minuscolo per
/// PostgreSQL). `None` per le parole chiave, gli schemi e i nomi in altri punti.
pub fn guess_table(cat: &Catalog, n: &NameAt, clause: Clause) -> Option<(String, String)> {
    if clause != Clause::Table || n.index + 1 != n.parts.len() || n.parts.len() > 2 {
        return None;
    }
    let quoted = |i: usize| n.quoted.get(i).copied().unwrap_or(false);
    let word = &n.parts[n.index];
    if word.is_empty() || (!quoted(n.index) && (is_keyword(word) || words(cat.engine).any(|(w, _)| w.eq_ignore_ascii_case(word)))) {
        return None;
    }
    let norm = |s: &str, q: bool| match cat.engine {
        _ if q => s.to_string(),
        Engine::Oracle | Engine::Snowflake => s.to_uppercase(),
        Engine::Postgres => s.to_lowercase(),
        _ => s.to_string(),
    };
    let schema = match n.parts.len() {
        2 => cat.schema_ci(&n.parts[0]).map_or_else(|| norm(&n.parts[0], quoted(0)), |s| s.name.clone()),
        _ => cat.default_schema.clone(),
    };
    Some((schema, norm(word, quoted(n.index))))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CandKind {
    Column,
    Table(ObjKind),
    Schema,
    /// Parola chiave o comando del dialetto ([`crate::entity::sql_assist::words`]).
    Keyword,
    /// Funzione del dialetto: `text` finisce con `()` e il cursore va fra le parentesi.
    Function,
    /// Termine della sessione nel «Prima» del Prompt Cleaner (#171).
    Term,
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

/// Come scegliere e ordinare le voci del completamento ([`suggest`]).
#[derive(Clone, Copy, Debug, Default)]
pub struct Hints<'a> {
    /// Punto della query prima del cursore: decide quali voci vengono prima.
    pub clause: Clause,
    /// Anche parole chiave e funzioni del dialetto del catalogo.
    pub keywords: bool,
    /// Nomi già scritti nel file (in minuscolo): a parità vengono prima.
    pub used: Option<&'a HashSet<String>>,
}

/// Una voce con ciò che decide il suo posto.
struct Ranked {
    c: Candidate,
    /// 0 inizia con lo scritto, 1 per parti del nome ([`Matcher::rank`]).
    tier: u8,
    /// Gruppo secondo il punto della query ([`group`]).
    group: u8,
    used: bool,
}

/// Posto del tipo di voce nel punto `clause` della query (prima i numeri più bassi); `None` = la
/// voce lì non serve.
fn group(kind: CandKind, statement: bool, clause: Clause) -> Option<u8> {
    use CandKind::*;
    let g = match (clause, kind) {
        (Clause::Any, Column) => 0,
        (Clause::Any, Table(_)) => 1,
        (Clause::Any, Schema) => 2,
        (Clause::Any, Function) => 3,
        (Clause::Any, Keyword) => 4,
        // Solo del Prompt Cleaner.
        (_, Term) => return None,
        (Clause::Start, Keyword) => u8::from(!statement),
        (Clause::Start, _) => return None,
        (Clause::Table, Table(_)) => 0,
        (Clause::Table, Schema) => 1,
        (Clause::Table, Keyword) => 2,
        (Clause::Table, Column | Function) => return None,
        (Clause::Expr, Column) => 0,
        (Clause::Expr, Function) => 1,
        (Clause::Expr, Keyword) => 2,
        (Clause::Expr, Table(_)) => 3,
        (Clause::Expr, Schema) => 4,
        (Clause::Keyword, Keyword) => 0,
        (Clause::Keyword, Column) => 1,
        (Clause::Keyword, Function) => 2,
        (Clause::Keyword, Table(_)) => 3,
        (Clause::Keyword, Schema) => 4,
    };
    Some(g)
}

/// Tabelle e viste note che corrispondono allo scritto, senza doppioni per schema: le migliori
/// [`MAX_CANDIDATES`] (prima di creare le voci: gli schemi grandi ne hanno migliaia), con
/// (corrispondenza, non usata nel file).
fn matching_tables<'a>(schemas: &mut dyn Iterator<Item = &'a Schema>, m: &Matcher, is_used: &dyn Fn(&str) -> bool) -> Vec<(u8, bool, &'a Schema, &'a Obj)> {
    let mut v: Vec<(u8, bool, &Schema, &Obj)> = Vec::new();
    for s in schemas {
        let mut seen = HashSet::new();
        for t in s.tables() {
            if let Some(tier) = m.rank(&t.name)
                && seen.insert(t.name.as_str())
            {
                v.push((tier, !is_used(&t.name), s, t));
            }
        }
    }
    v.sort_by(|a, b| (a.0, a.1).cmp(&(b.0, b.1)).then_with(|| ci_cmp(&a.3.name, &b.3.name)));
    v.truncate(MAX_CANDIDATES);
    v
}

/// Voci del completamento per il contesto `ctx` con le tabelle `refs` dell'istruzione, nell'ordine
/// di sempre e senza parole chiave ([`suggest`] con [`Hints`] predefiniti).
#[cfg(test)]
pub fn candidates(cat: &Catalog, ctx: &Ctx, refs: &[TableRef], quote: (char, char)) -> Vec<Candidate> {
    suggest(cat, ctx, refs, quote, &Hints::default())
}

/// Voci del completamento per il contesto `ctx` con le tabelle `refs` dell'istruzione:
/// - dopo `alias.` o `tabella.`: le colonne di quella tabella; dopo `schema.`: le sue tabelle;
/// - altrimenti: colonne delle tabelle citate, tabelle (con lo schema davanti se non è quello
///   predefinito), schemi e, con `h.keywords`, parole chiave e funzioni del dialetto; quali e in
///   che ordine lo decide il punto della query (`h.clause`, [`group`]).
///
/// Ordine: prima chi inizia con lo scritto, poi chi corrisponde per parti del nome (`ordcli` →
/// `ORDINI_CLIENTI`, da due caratteri); a parità il gruppo, i nomi già usati nel file (`h.used`),
/// il nome; ordine stabile. Le parole chiave nel caso dello scritto ([`case_like`]).
///
/// Solo da ciò che è già stato letto (cartelle e ricerche) e dalle liste statiche: cosa manca lo
/// dice [`Catalog::wanted`]. La voce identica al prefisso da sola non si propone, una parola
/// chiave già scritta per intero mai.
pub fn suggest(cat: &Catalog, ctx: &Ctx, refs: &[TableRef], quote: (char, char), h: &Hints) -> Vec<Candidate> {
    let p = ctx.prefix.as_str();
    let m = Matcher::new(p);
    let clause = if ctx.qualifier.is_some() { Clause::Any } else { h.clause };
    let is_used = |name: &str| h.used.is_some_and(|u| u.contains(&name.to_lowercase()));
    let mut out: Vec<Ranked> = Vec::new();
    let mut push = |out: &mut Vec<Ranked>, c: Candidate, tier: u8, statement: bool| {
        if let Some(group) = group(c.kind, statement, clause) {
            let used = is_used(&c.label);
            out.push(Ranked { c, tier, group, used });
        }
    };
    let col = |out: &mut Vec<Ranked>, push: &mut dyn FnMut(&mut Vec<Ranked>, Candidate, u8, bool), s: &Schema, t: &Obj, with_table: bool| {
        for c in s.columns_of(&t.name).ready().into_iter().flatten() {
            let Some(tier) = m.rank(&c.name) else { continue };
            if out.iter().any(|x| x.c.kind == CandKind::Column && x.c.label == c.name) {
                continue;
            }
            let detail = if with_table { format!("{} · {}", t.name, c.type_name) } else { c.type_name.clone() };
            push(out, Candidate { text: quote_ident(&c.name, quote), label: c.name.clone(), detail, kind: CandKind::Column }, tier, false);
        }
    };
        if let Some(q) = ctx.qualifier.as_deref() {
        let by_alias = refs.iter().find(|r| r.alias.eq_ignore_ascii_case(q)).and_then(|r| cat.find_table(r.schema.as_deref(), &r.table));
        if let Some((s, t)) = by_alias.or_else(|| cat.find_table(None, q)) {
            col(&mut out, &mut push, s, t, false);
        } else if let Some(s) = cat.schema_ci(q) {
            for (tier, _, s, t) in matching_tables(&mut std::iter::once(s), &m, &is_used) {
                push(&mut out, Candidate { text: quote_ident(&t.name, quote), label: t.name.clone(), detail: s.name.clone(), kind: CandKind::Table(t.kind) }, tier, false);
            }
        }
    } else {
        if clause != Clause::Start {
            if clause != Clause::Table {
                for r in refs {
                    if let Some((s, t)) = cat.find_table(r.schema.as_deref(), &r.table) {
                        col(&mut out, &mut push, s, t, refs.len() > 1);
                    }
                }
            }
            for (tier, _, s, t) in matching_tables(&mut cat.schemas.iter().map(Arc::as_ref), &m, &is_used) {
                push(&mut out, Candidate { text: cat.qualified(&s.name, &t.name, quote), label: t.name.clone(), detail: s.name.clone(), kind: CandKind::Table(t.kind) }, tier, false);
            }
            for s in cat.schemas.iter().filter(|s| !s.name.is_empty() && cat.schemas.len() > 1) {
                if let Some(tier) = m.rank(&s.name) {
                    push(&mut out, Candidate { text: quote_ident(&s.name, quote), label: s.name.clone(), detail: String::new(), kind: CandKind::Schema }, tier, false);
                }
            }
        }
        if h.keywords && !p.is_empty() {
            for (w, k) in words(cat.engine) {
                if w.eq_ignore_ascii_case(p) {
                    continue;
                }
                let Some(tier) = m.rank(w) else { continue };
                let (kind, text) = match k {
                    WordKind::Function => (CandKind::Function, format!("{}()", case_like(p, w))),
                    _ => (CandKind::Keyword, case_like(p, w)),
                };
                push(&mut out, Candidate { text, label: w.to_string(), detail: String::new(), kind }, tier, k == WordKind::Statement);
            }
        }
    }
    out.sort_by(|a, b| (a.tier, a.group, !a.used).cmp(&(b.tier, b.group, !b.used)).then_with(|| ci_cmp(&a.c.label, &b.c.label)));
    out.truncate(MAX_CANDIDATES);
    let mut out: Vec<Candidate> = out.into_iter().map(|r| r.c).collect();
    if out.len() == 1 && out[0].label == p {
        out.clear();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::sql::{Auth, SqlConnection};
    use ObjKind::{Procedure, Table, View};

    fn schemas(names: &[&str], default: &str) -> Catalog {
        Catalog::new(Schemas { names: names.iter().map(|s| s.to_string()).collect(), default: default.into(), engine: Engine::Generic })
    }

    fn page(rows: &[(&str, ObjKind)], more: bool) -> Page {
        Page { rows: rows.iter().map(|(n, k)| Obj::new(*n, *k)).collect(), more }
    }

    /// Ramo chiesto e arrivato.
    fn put(c: &mut Catalog, b: &Branch, rows: &[(&str, ObjKind)], more: bool) {
        c.set_loading(b);
        c.apply(b, Answer::Page(page(rows, more)));
    }

    /// Prima pagina, completa, delle tabelle e delle viste di uno schema.
    fn fill(c: &mut Catalog, schema: &str, rows: &[(&str, ObjKind)]) {
        for k in [Table, View] {
            let mine: Vec<(&str, ObjKind)> = rows.iter().copied().filter(|r| r.1 == k).collect();
            put(c, &first(schema, k), &mine, false);
        }
    }

    fn first(schema: &str, kind: ObjKind) -> Branch {
        Branch::first(schema, kind, "")
    }

    fn cols(c: &[(&str, &str)]) -> Vec<(String, String)> {
        c.iter().map(|(n, t)| (n.to_string(), t.to_string())).collect()
    }

    fn co(schema: &str, table: &str) -> Branch {
        Branch::Columns { schema: schema.into(), table: table.into() }
    }

    fn lk(schema: &str, prefix: &str) -> Branch {
        Branch::Lookup { schema: schema.into(), prefix: prefix.into() }
    }

    fn names(f: &Folder) -> Vec<&str> {
        f.items.ready().into_iter().flatten().map(|o| o.name.as_str()).collect()
    }

    /// Due schemi con tabelle e viste lette e le colonne di due tabelle.
    fn cat() -> Catalog {
        let mut c = schemas(&["sales", "dbo"], "dbo");
        fill(&mut c, "sales", &[("Ordini", Table), ("clienti", Table)]);
        fill(&mut c, "dbo", &[("v_ordini", View), ("clienti", Table)]);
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
    fn folders_follow_the_engine() {
        assert_eq!(object_kinds(Engine::Oracle).len(), 11);
        assert!(object_kinds(Engine::Oracle).contains(&ObjKind::Package));
        assert_eq!(object_kinds(Engine::Sqlite), [Table, View, ObjKind::Index, ObjKind::Trigger]);
        assert!(!object_kinds(Engine::SqlServer).contains(&ObjKind::Package));
        assert!(object_kinds(Engine::Postgres).contains(&ObjKind::MatView));
        assert_eq!(object_kinds(Engine::Generic), [Table, View, Procedure]);
        let c = Catalog::new(Schemas { names: vec!["main".into()], default: "main".into(), engine: Engine::Sqlite });
        assert_eq!(c.schemas[0].folders.iter().map(|f| f.kind).collect::<Vec<_>>(), object_kinds(Engine::Sqlite));
        assert!(c.schemas[0].folders.iter().all(|f| f.items.is_unread() && f.more == More::No && f.filter.is_empty()));
        assert!(Table.has_columns() && ObjKind::MatView.has_columns() && !Procedure.has_columns());
        assert!(ObjKind::ALL.iter().all(|k| !k.label().is_empty() && !k.badge().is_empty()));
        assert_eq!(ObjKind::from_type("BASE TABLE"), Some(Table));
        assert_eq!(ObjKind::from_type("view"), Some(View));
        assert_eq!(ObjKind::from_type("SYSTEM TABLE"), None);
    }

    #[test]
    fn pages_build_from_extra_row_and_merge() {
        let rows = |n: usize| (0..n).map(|i| Obj::new(format!("t{i:03}"), Table)).collect::<Vec<_>>();
        let p = Page::from_rows(rows(4), 3);
        assert_eq!((p.rows.len(), p.more), (3, true));
        assert!(!Page::from_rows(rows(3), 3).more);
        let m = Page::merge(vec![page(&[("b", Table), ("d", Table)], false), page(&[("A", View), ("c", View)], false)], 3);
        assert_eq!((m.rows.iter().map(|o| o.name.as_str()).collect::<Vec<_>>(), m.more), (vec!["A", "b", "c"], true));
        assert!(Page::merge(vec![page(&[("a", Table)], true)], 10).more);
    }

    #[test]
    fn branches_fill_in_order_and_ignore_orphans() {
        let mut c = schemas(&["sales", "Alfa", "dbo", "sales"], "dbo");
        // Schema predefinito per primo, senza doppioni, niente letto.
        assert_eq!(c.schemas.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["dbo", "Alfa", "sales"]);
        assert!(c.schemas.iter().all(|s| s.folders.iter().all(|f| f.items.is_unread())));
        // Una cartella si legge senza toccare le altre; voci nell'ordine del database, senza doppioni.
        put(&mut c, &first("sales", Table), &[("Ordini", Table), ("clienti", Table), ("Ordini", Table)], false);
        assert_eq!(names(c.schemas[2].folder(Table).unwrap()), ["Ordini", "clienti"]);
        assert!(c.schemas[2].folder(View).unwrap().items.is_unread());
        assert!(c.schemas[0].folder(Table).unwrap().items.is_unread());
        let (s, t) = c.find_table(Some("SALES"), "ordini").unwrap();
        assert!(s.columns_of(&t.name).is_unread());
        // Un errore resta sul suo ramo.
        c.set_failed(&co("sales", "Ordini"), "no");
        c.set_failed(&first("dbo", Table), "negato");
        assert_eq!(c.schemas[2].columns_of("Ordini"), &Load::Failed("no".into()));
        assert_eq!(c.schemas[0].folder(Table).unwrap().items, Load::Failed("negato".into()));
        assert!(c.schemas[2].columns_of("clienti").is_unread());
        // Risposte per rami che non ci sono più: nessun effetto.
        let before = c.clone();
        put(&mut c, &first("sparito", Table), &[("t", Table)], false);
        c.set_columns("sales", "fantasma", cols(&[("a", "int")]));
        c.set_columns("dbo", "clienti", cols(&[("a", "int")]));
        c.set_loading(&co("dbo", "clienti"));
        c.set_loading(&Branch::Definition { schema: "dbo".into(), kind: Procedure, name: "p".into() });
        assert_eq!(c, before);
        // Rileggere una cartella azzera le colonne delle sue tabelle.
        c.set_columns("sales", "clienti", cols(&[("id", "int")]));
        c.set_loading(&first("sales", Table));
        assert_eq!(c.schemas[2].folder(Table).unwrap().items, Load::Loading);
        assert!(c.schemas[2].columns.is_empty());
        put(&mut c, &first("sales", Table), &[("clienti", Table)], false);
        assert!(c.schemas[2].columns_of("clienti").is_unread());

        let c = cat();
        assert_eq!(c.find_table(None, "CLIENTI").map(|(s, _)| s.name.as_str()), Some("dbo"));
        assert_eq!(c.find_table(Some("sales"), "clienti").map(|(s, _)| s.name.as_str()), Some("sales"));
        let (s, t) = c.find_table(None, "ordini").unwrap();
        assert_eq!(s.columns_of(&t.name).ready().map(Vec::len), Some(3));
        assert_eq!(c.find_table(None, "v_ordini").unwrap().1.kind, View);
        assert!(c.find_table(None, "fantasma").is_none());
    }

    #[test]
    fn pages_append_and_filters_restart() {
        let mut c = schemas(&["main"], "main");
        let rows: Vec<String> = (0..700).map(|i| format!("T{i:03}")).collect();
        let slice = |a: usize, b: usize| rows[a..b].iter().map(|n| (n.as_str(), Table)).collect::<Vec<_>>();
        let folder = |c: &Catalog| c.schemas[0].folder(Table).unwrap().clone();
        put(&mut c, &first("main", Table), &slice(0, PAGE), true);
        assert_eq!((names(&folder(&c)).len(), folder(&c).more), (PAGE, More::Yes));
        // «Carica altre…»: la pagina dopo, in coda; una voce ripetuta al confine non si duplica.
        let next = Branch::Objects { schema: "main".into(), kind: Table, filter: String::new(), offset: PAGE };
        c.set_loading(&next);
        assert_eq!(folder(&c).more, More::Loading);
        c.apply(&next, Answer::Page(page(&slice(PAGE - 1, 700), false)));
        assert_eq!((names(&folder(&c)).len(), folder(&c).more), (700, More::No));
        assert_eq!(names(&folder(&c))[699], "T699");
        // La stessa pagina arrivata due volte, o in ritardo: non segue più le voci lette.
        let before = c.clone();
        c.apply(&next, Answer::Page(page(&slice(PAGE, 700), false)));
        assert_eq!(c, before);
        // Filtro: si riparte dalla prima pagina; la risposta senza filtro arrivata tardi si scarta.
        let filtered = Branch::first("main", Table, "T69");
        c.set_columns("main", "T001", cols(&[("a", "int")]));
        c.set_loading(&filtered);
        assert_eq!((folder(&c).filter.as_str(), folder(&c).items.clone()), ("T69", Load::Loading));
        assert!(c.schemas[0].columns.is_empty());
        c.apply(&first("main", Table), Answer::Page(page(&slice(0, 3), false)));
        c.set_failed(&first("main", Table), "vecchio");
        assert_eq!(folder(&c).items, Load::Loading);
        put(&mut c, &filtered, &slice(690, 700), false);
        assert_eq!(names(&folder(&c)).len(), 10);
        // Pagina successiva non riuscita: le voci restano, l'errore va sulla riga in fondo, che riprova.
        put(&mut c, &filtered, &slice(690, 695), true);
        let next = Branch::Objects { schema: "main".into(), kind: Table, filter: "T69".into(), offset: 5 };
        c.set_loading(&next);
        c.set_failed(&next, "rete");
        assert_eq!((names(&folder(&c)).len(), folder(&c).more), (5, More::Failed("rete".into())));
        let v = nodes(&c, &|_| false, None);
        let more = v.iter().find(|n| n.kind == NodeKind::More).unwrap();
        assert_eq!(c.branch(more), Some(next));
        // Il filtro ha la sua riga in cima alla cartella; la riga c'è anche mentre lo si scrive.
        assert_eq!(v[1].kind, NodeKind::Filter);
        assert_eq!(c.branch(&v[1]), Some(filtered.clone()));
        put(&mut c, &first("main", Table), &slice(0, 2), false);
        assert!(!nodes(&c, &|_| false, None).iter().any(|n| n.kind == NodeKind::Filter));
        assert_eq!(nodes(&c, &|_| false, Some(("main", Table)))[1].kind, NodeKind::Filter);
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
    }

    #[test]
    fn tree_nodes_follow_expansion() {
        let c = cat();
        let none = nodes(&c, &|_| false, None);
        assert_eq!(none.len(), 2);
        assert!(none.iter().all(|n| n.kind == NodeKind::Schema && !n.expanded));
        let mut open = vec![schema_key("dbo"), object_key("dbo", Table, "clienti")];
        let v = nodes(&c, &keys(&open), None);
        let kinds: Vec<(usize, NodeKind)> = v.iter().map(|n| (n.depth, n.kind.clone())).collect();
        assert_eq!(
            kinds,
            [
                (0, NodeKind::Schema),
                (1, NodeKind::Folder(Table)),
                (2, NodeKind::Object(Table)),
                (3, NodeKind::Column),
                (3, NodeKind::Column),
                (1, NodeKind::Folder(View)),
                (1, NodeKind::Folder(Procedure)),
                (0, NodeKind::Schema)
            ]
        );
        // Le tabelle si aprono da sé, le altre cartelle no.
        assert!(v[1].expanded && !v[5].expanded && v[5].has_children);
        assert_eq!(c.branch(&v[0]), None);
        assert_eq!(c.branch(&v[1]), Some(first("dbo", Table)));
        assert_eq!(c.branch(&v[2]), Some(co("dbo", "clienti")));
        assert_eq!(c.branch(&v[3]), Some(co("dbo", "clienti")));
        assert_eq!(c.branch(&v[5]), Some(first("dbo", View)));
        // Viste aperte, tabelle chiuse (la chiave della cartella aperta da sé vuol dire «chiusa»).
        open.push(folder_key("dbo", View));
        open.push(folder_key("dbo", Table));
        let v = nodes(&c, &keys(&open), None);
        let kinds: Vec<NodeKind> = v.iter().map(|n| n.kind.clone()).collect();
        assert_eq!(kinds, [NodeKind::Schema, NodeKind::Folder(Table), NodeKind::Folder(View), NodeKind::Object(View), NodeKind::Folder(Procedure), NodeKind::Schema]);
        // Colonne mai lette: la freccia c'è comunque.
        assert!(v[3].has_children && !v[1].expanded);
        assert_eq!(c.obj_of(&v[3]).map(|(_, o)| o.name.as_str()), Some("v_ordini"));
    }

    #[test]
    fn objects_without_columns_do_not_expand() {
        let mut c = schemas(&["main"], "main");
        put(&mut c, &first("main", Procedure), &[("calcola", Procedure)], false);
        let open = [folder_key("main", Procedure)];
        let v = nodes(&c, &keys(&open), None);
        let p = v.iter().find(|n| n.kind == NodeKind::Object(Procedure)).unwrap();
        assert!(!p.has_children && p.key.is_empty());
        assert_eq!(c.branch(p), None);
        assert!(c.find_table(None, "calcola").is_none());
    }

    #[test]
    fn open_branches_show_their_state() {
        let note = |n: &Node| match &n.kind {
            NodeKind::Note { note, in_table } => Some((n.depth, note.clone(), *in_table)),
            _ => None,
        };
        let mut c = schemas(&["a", "b"], "");
        // Più schemi: chiusi, con la freccia, e niente da leggere finché non si aprono.
        let v = nodes(&c, &|_| false, None);
        assert!(v.len() == 2 && v.iter().all(|n| n.has_children));
        assert!(open_unread(&c, &|_| false).is_empty());
        let open = [schema_key("a"), object_key("a", Table, "t"), object_key("b", Table, "x")];
        // Aperto lo schema, si leggono le sole tabelle (la cartella aperta da sé).
        assert_eq!(open_unread(&c, &keys(&open)), [first("a", Table)]);
        c.set_loading(&first("a", Table));
        assert!(open_unread(&c, &keys(&open)).is_empty());
        let v = nodes(&c, &keys(&open), None);
        assert_eq!((v.len(), note(&v[2])), (6, Some((2, Note::Loading, false))));
        assert_eq!(c.branch(&v[2]), Some(first("a", Table)));
        c.set_failed(&first("a", Table), "negato");
        // Un errore si vede e non si richiede da sé.
        assert!(open_unread(&c, &keys(&open)).is_empty());
        assert_eq!(note(&nodes(&c, &keys(&open), None)[2]), Some((2, Note::Failed("negato".into()), false)));
        put(&mut c, &first("a", Table), &[], false);
        assert_eq!(note(&nodes(&c, &keys(&open), None)[2]), Some((2, Note::Empty, false)));
        // Tabella rimasta espansa: si leggono solo le sue colonne.
        put(&mut c, &first("a", Table), &[("t", Table), ("u", Table)], true);
        assert_eq!(open_unread(&c, &keys(&open)), [co("a", "t")]);
        c.set_columns("a", "t", Vec::new());
        let v = nodes(&c, &keys(&open), None);
        assert_eq!(note(&v[3]), Some((3, Note::Empty, true)));
        assert_eq!(c.branch(&v[3]), Some(co("a", "t")));
        assert_eq!(v[5].kind, NodeKind::More);
        assert_eq!(c.branch(&v[5]), Some(Branch::Objects { schema: "a".into(), kind: Table, filter: String::new(), offset: 2 }));
    }

    #[test]
    fn single_schema_is_flat_and_always_open() {
        for name in ["main", ""] {
            let mut c = schemas(&[name], name);
            assert_eq!(open_unread(&c, &|_| false), [first(name, Table)]);
            let v = nodes(&c, &|_| false, None);
            assert_eq!((v.len(), v[0].depth, v[0].kind.clone()), (4, 0, NodeKind::Folder(Table)));
            assert_eq!(v[1].kind, NodeKind::Note { note: Note::Loading, in_table: false });
            put(&mut c, &first(name, Table), &[("t", Table)], false);
            // Le cartelle in cima, senza la riga dello schema; mai le colonne in anticipo.
            let v = nodes(&c, &|_| false, None);
            assert_eq!((v.len(), v[1].depth, v[1].kind.clone()), (4, 1, NodeKind::Object(Table)));
            assert!(open_unread(&c, &|_| false).is_empty());
        }
        assert!(nodes(&Catalog::default(), &|_| true, None).is_empty());
    }

    #[test]
    fn completion_asks_only_what_it_needs() {
        let ctx = |p: &str, qual: Option<&str>| Ctx { prefix: p.into(), start: 0, qualifier: qual.map(str::to_string) };
        let mut c = schemas(&["dbo", "sales", "hr"], "dbo");
        // Nomi che iniziano con il prefisso, solo nello schema predefinito.
        assert_eq!(c.wanted(&ctx("cl", None), &[]).unread, [lk("dbo", "cl")]);
        assert_eq!(c.wanted(&ctx("", Some("SALES")), &[]).unread, [lk("sales", "")]);
        // Tabella citata con lo schema: prima il suo nome, poi le sue sole colonne.
        let refs = table_refs("select from sales.clienti x, ordini");
        assert_eq!(c.wanted(&ctx("", Some("x")), &refs).unread, [lk("sales", "clienti")]);
        assert_eq!(c.wanted(&ctx("o", None), &refs).unread, [lk("sales", "clienti"), lk("dbo", "ordini"), lk("dbo", "o")]);
        // In lettura: non si richiede, ma si aspetta.
        c.set_loading(&lk("sales", "clienti"));
        assert_eq!(c.wanted(&ctx("", Some("x")), &refs), Wanted { unread: Vec::new(), loading: true });
        c.apply(&lk("sales", "clienti"), Answer::Page(page(&[("CLIENTI", Table)], false)));
        assert_eq!(c.wanted(&ctx("", Some("x")), &refs).unread, [co("sales", "CLIENTI")]);
        // Un errore non si richiede a ogni tasto.
        c.set_loading(&co("sales", "CLIENTI"));
        c.set_failed(&co("sales", "CLIENTI"), "no");
        assert_eq!(c.wanted(&ctx("", Some("x")), &refs), Wanted::default());
        // Un prefisso più corto in lettura copre quelli più lunghi; trovati tutti, non si chiede più.
        c.set_loading(&lk("dbo", "c"));
        assert_eq!(c.wanted(&ctx("cl", None), &[]), Wanted { unread: Vec::new(), loading: true });
        c.apply(&lk("dbo", "c"), Answer::Page(page(&[("conti", Table)], false)));
        assert_eq!(c.wanted(&ctx("co", None), &[]), Wanted::default());
        assert_eq!(c.wanted(&ctx("cl", None), &[]), Wanted::default());
        // Troppi per una pagina: un prefisso più lungo si chiede di nuovo, lo stesso no.
        put(&mut c, &lk("dbo", "o"), &[("o1", Table)], true);
        assert_eq!(c.wanted(&ctx("o", None), &[]), Wanted::default());
        assert_eq!(c.wanted(&ctx("or", None), &[]).unread, [lk("dbo", "or")]);
        c.set_loading(&lk("dbo", "x"));
        c.set_failed(&lk("dbo", "x"), "no");
        assert_eq!(c.wanted(&ctx("x", None), &[]), Wanted::default());
        // Tabelle e viste tutte lette: niente ricerche.
        fill(&mut c, "dbo", &[("ordini", Table)]);
        assert_eq!(c.wanted(&ctx("zz", None), &[]), Wanted::default());
        assert_eq!(c.wanted(&ctx("o", None), &refs).unread, [co("dbo", "ordini")]);
        assert_eq!(c.wanted(&ctx("", Some("ordini")), &[]).unread, [co("dbo", "ordini")]);
        // Nomi sconosciuti: niente altri schemi letti per cercarli.
        assert!(c.wanted(&ctx("", Some("boh")), &refs).unread.iter().all(|b| !matches!(b, Branch::Lookup { .. })));
        assert!(c.wanted(&ctx("", Some("z")), &table_refs("select from manca z")).unread.is_empty());
        // Una cartella filtrata non conta come letta tutta.
        put(&mut c, &Branch::first("dbo", Table, "ord"), &[("ordini", Table)], false);
        assert_eq!(c.wanted(&ctx("zz", None), &[]).unread, [lk("dbo", "zz")]);
        // Schema predefinito sconosciuto: si usa l'unico che c'è, altrimenti niente.
        assert!(schemas(&["a", "b"], "").wanted(&ctx("x", None), &table_refs("select from t")).unread.is_empty());
        assert_eq!(schemas(&["a"], "").wanted(&ctx("x", None), &[]).unread, [lk("a", "x")]);
        assert_eq!(schemas(&[""], "").wanted(&ctx("x", None), &[]).unread, [lk("", "x")]);
    }

    #[test]
    fn lookups_are_bounded() {
        let mut c = schemas(&["dbo"], "dbo");
        for i in 0..MAX_LOOKUPS + 10 {
            put(&mut c, &lk("dbo", &format!("p{i}")), &[], false);
        }
        assert_eq!(c.schemas[0].lookups.len(), MAX_LOOKUPS);
        assert_eq!(c.schemas[0].lookups.last().unwrap().prefix, format!("p{}", MAX_LOOKUPS + 9));
    }

    #[test]
    fn big_schemas_are_fast() {
        let rows: Vec<Obj> = (0..20_000).map(|i| Obj::new(format!("T{i}"), Table)).collect();
        let t0 = std::time::Instant::now();
        let mut c = schemas(&["S0", "S1"], "S0");
        c.set_loading(&first("S0", Table));
        c.apply(&first("S0", Table), Answer::Page(Page { rows, more: true }));
        let shared = c.clone();
        put(&mut c, &first("S1", Table), &[("t", Table)], false);
        // Gli schemi che non cambiano non si copiano.
        assert!(Arc::ptr_eq(&c.schemas[0], &shared.schemas[0]));
        // Tutto aperto: per schema la riga, tre cartelle, gli avvisi delle due non lette; per ogni
        // tabella la sua riga e quella dell'avviso; «Carica altre…» per S0.
        let all = |k: &str| !k.starts_with("f\u{1f}") || !k.ends_with("Table");
        assert_eq!(nodes(&c, &all, None).len(), (1 + 3 + 2 + 2 * 20_000 + 1) + (1 + 3 + 2 + 2));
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
        assert_eq!((v.len(), v[0].label.as_str(), v[0].kind), (1, "clienti", CandKind::Table(Table)));
        // Senza qualificatore: colonne delle tabelle citate, poi tabelle e schemi.
        let v = candidates(&c, &ctx("c", None), &refs, q);
        let labels: Vec<(&str, CandKind)> = v.iter().map(|x| (x.text.as_str(), x.kind)).collect();
        assert_eq!(labels, [("cliente_id", CandKind::Column), ("clienti", CandKind::Table(Table)), ("sales.clienti", CandKind::Table(Table))]);
        let v = candidates(&c, &ctx("s", None), &[], q);
        assert_eq!(v.iter().map(|x| (x.label.as_str(), x.kind)).collect::<Vec<_>>(), [("sales", CandKind::Schema)]);
        // La sola voce uguale al prefisso non si propone.
        assert!(candidates(&c, &ctx("v_ordini", None), &[], q).is_empty());
        // Tabelle di altri schemi già letti: con lo schema davanti.
        assert_eq!(candidates(&c, &ctx("ord", None), &[], q)[0].text, "sales.Ordini");
        // Tabella non citata ma scritta per nome prima del punto.
        assert_eq!(candidates(&c, &ctx("n", Some("clienti")), &[], q).len(), 1);
        // Nomi trovati dalla ricerca del completamento (non nelle pagine lette), senza doppioni.
        let mut c = c;
        put(&mut c, &lk("dbo", "z"), &[("zeta", View), ("clienti", Table)], false);
        let v = candidates(&c, &ctx("z", None), &[], q);
        assert_eq!(v.iter().map(|x| (x.text.as_str(), x.kind)).collect::<Vec<_>>(), [("zeta", CandKind::Table(View))]);
        assert_eq!(candidates(&c, &ctx("cl", None), &[], q).len(), 2);
    }

    #[test]
    fn names_under_the_mouse_resolve_to_known_tables() {
        let c = cat();
        let line = r#"select o.id, x from sales."Ordini" o join clienti c on c.id = o.cliente_id -- clienti"#;
        let at = |needle: &str, k: usize| name_at(line, line.match_indices(needle).nth(k).unwrap().0);
        let refs = table_refs(line);
        let resolve = |n: Option<NameAt>| n.and_then(|n| resolve_name(&c, &n, &refs));
        // Tabella con lo schema davanti, tra virgolette: si sottolinea solo il nome.
        let n = at("Ordini", 0).unwrap();
        assert_eq!((n.parts.clone(), n.index, &line[n.start..n.end]), (vec!["sales".to_string(), "Ordini".into()], 1, "\"Ordini\""));
        assert!(!n.needs_refs());
        assert_eq!(resolve(Some(n)), Some(("sales".into(), "Ordini".into(), Table)));
        // Nome semplice (schema predefinito) e alias davanti a una colonna.
        assert_eq!(resolve(at("clienti", 0)), Some(("dbo".into(), "clienti".into(), Table)));
        assert_eq!(resolve(at("o.id", 0)), Some(("sales".into(), "Ordini".into(), Table)));
        assert_eq!(resolve(at("c.id", 0)), Some(("dbo".into(), "clienti".into(), Table)));
        // Colonne, schemi, parole qualsiasi e commenti no.
        assert_eq!(resolve(at("id", 0)), None);
        assert_eq!(resolve(at("sales", 0)), None);
        assert_eq!(resolve(at("join", 0)), None);
        assert_eq!(at("clienti", 1), None);
        assert_eq!(name_at("select 1", 7), None);
        assert_eq!(name_at("a  b", 1), None);
    }

    fn sctx(p: &str) -> Ctx {
        Ctx { prefix: p.into(), start: 0, qualifier: None }
    }

    fn texts(v: &[Candidate]) -> Vec<&str> {
        v.iter().map(|c| c.text.as_str()).collect()
    }

    #[test]
    fn keywords_and_functions_follow_the_clause() {
        let q = ('"', '"');
        // Senza connessione (catalogo vuoto): solo parole chiave, nel caso dello scritto.
        let empty = Catalog { engine: Engine::Oracle, ..Default::default() };
        let h = |clause| Hints { clause, keywords: true, used: None };
        let v = suggest(&empty, &sctx("sel"), &[], q, &h(Clause::Start));
        assert_eq!(texts(&v), ["select"]);
        let v = suggest(&empty, &sctx("GRO"), &[], q, &h(Clause::Keyword));
        assert_eq!(texts(&v)[0], "GROUP BY");
        // Funzioni con le parentesi; a inizio istruzione e dopo FROM no.
        let v = suggest(&empty, &sctx("nv"), &[], q, &h(Clause::Expr));
        assert_eq!(texts(&v), ["nvl()", "nvl2()"]);
        assert_eq!(v[0].kind, CandKind::Function);
        assert!(suggest(&empty, &sctx("nv"), &[], q, &h(Clause::Table)).is_empty());
        assert!(suggest(&empty, &sctx("nv"), &[], q, &h(Clause::Start)).is_empty());
        // Il dialetto conta.
        let pg = Catalog { engine: Engine::Postgres, ..Default::default() };
        assert!(suggest(&pg, &sctx("nv"), &[], q, &h(Clause::Expr)).is_empty());
        assert_eq!(texts(&suggest(&pg, &sctx("ili"), &[], q, &h(Clause::Keyword))), ["ilike"]);
        // A inizio istruzione prima i comandi.
        let v = suggest(&empty, &sctx("de"), &[], q, &h(Clause::Start));
        assert_eq!(v[0].text, "declare");
        assert!(v.iter().position(|c| c.text == "delete from") < v.iter().position(|c| c.text == "default"));
        // Una parola già scritta per intero non si propone; quelle più lunghe sì.
        let v = suggest(&empty, &sctx("order"), &[], q, &h(Clause::Keyword));
        assert_eq!(texts(&v), ["order by"]);
        // Senza `keywords` (predefinito) niente parole chiave.
        assert!(candidates(&empty, &sctx("sel"), &[], q).is_empty());

        // Con il catalogo: dopo FROM prima le tabelle (niente colonne), dopo SELECT prima le colonne
        // e le funzioni, dopo un nome prima le parole chiave.
        let mut c = cat();
        c.engine = Engine::SqlServer;
        let refs = table_refs("select from dbo.clienti");
        let v = suggest(&c, &sctx("c"), &refs, q, &h(Clause::Table));
        assert_eq!(v[0].kind, CandKind::Table(Table));
        assert!(v.iter().all(|x| !matches!(x.kind, CandKind::Column | CandKind::Function)));
        assert!(v.iter().any(|x| x.kind == CandKind::Keyword && x.text == "cross join"));
        let v = suggest(&c, &sctx("n"), &refs, q, &h(Clause::Expr));
        assert_eq!((v[0].text.as_str(), v[0].kind), ("nome", CandKind::Column));
        assert_eq!(v[1].text, "newid()");
        let kinds: Vec<CandKind> = v.iter().map(|x| x.kind).collect();
        assert!(kinds.iter().position(|k| *k == CandKind::Keyword) > kinds.iter().position(|k| *k == CandKind::Function));
        let v = suggest(&c, &sctx("n"), &refs, q, &h(Clause::Keyword));
        assert_eq!(v[0].kind, CandKind::Keyword);
        // Dopo `alias.` sempre e solo le colonne.
        let v = suggest(&c, &Ctx { prefix: "n".into(), start: 0, qualifier: Some("clienti".into()) }, &refs, q, &h(Clause::Keyword));
        assert_eq!(texts(&v), ["nome"]);
    }

    #[test]
    fn ranking_prefix_then_parts_then_used_names() {
        let q = ('"', '"');
        let mut c = schemas(&["main"], "main");
        fill(&mut c, "main", &[("ORDINI_CLIENTI", Table), ("ORDCLI_STORICO", Table), ("CLIENTI", Table), ("ORDINI", Table), ("ORARI", Table)]);
        let h = Hints { clause: Clause::Table, keywords: true, used: None };
        // Prima chi inizia con lo scritto, poi per parti del nome.
        let v = suggest(&c, &sctx("ordcli"), &[], q, &h);
        assert_eq!(texts(&v), ["ORDCLI_STORICO", "ORDINI_CLIENTI"]);
        // Parità: prima i nomi già usati nel file, poi in ordine di nome; stabile.
        let v = suggest(&c, &sctx("or"), &[], q, &h);
        assert_eq!(&texts(&v)[..4], ["ORARI", "ORDCLI_STORICO", "ORDINI", "ORDINI_CLIENTI"]);
        let used: HashSet<String> = ["ordini".to_string()].into();
        let hu = Hints { used: Some(&used), ..h };
        let v = suggest(&c, &sctx("or"), &[], q, &hu);
        assert_eq!(&texts(&v)[..4], ["ORDINI", "ORARI", "ORDCLI_STORICO", "ORDINI_CLIENTI"]);
        assert_eq!(texts(&suggest(&c, &sctx("or"), &[], q, &hu)), texts(&v));
        // La parola chiave (`ORDER BY`) dopo le tabelle, dopo FROM.
        assert_eq!(v.iter().position(|x| x.kind == CandKind::Keyword), Some(4));
        // Un carattere solo: niente corrispondenze per parti.
        let v = suggest(&c, &sctx("c"), &[], q, &h);
        assert!(!texts(&v).contains(&"ORDINI_CLIENTI"));
    }

    #[test]
    fn suggestions_are_fast_on_big_catalogs() {
        let q = ('"', '"');
        let mut c = schemas(&["main"], "main");
        let rows: Vec<Obj> = (0..20_000).map(|i| Obj::new(format!("TAB_{i}_ORDINI_CLIENTI"), Table)).collect();
        c.set_loading(&first("main", Table));
        c.apply(&first("main", Table), Answer::Page(Page { rows, more: false }));
        let h = Hints { clause: Clause::Expr, keywords: true, used: None };
        let t0 = std::time::Instant::now();
        let v = suggest(&c, &sctx("tocl"), &[], q, &h);
        assert_eq!(v.len(), MAX_CANDIDATES);
        // In debug è molto più lento che in release: il limite è largo.
        assert!(t0.elapsed().as_millis() < 500, "{:?}", t0.elapsed());
    }

    #[test]
    fn tables_not_yet_read_are_guessed_in_table_position() {
        use crate::entity::sql_assist::clause_at;
        let mut c = cat();
        let line = r#"select x.a from sales.righe x, ordini_storici join "Misto" m on 1=1 where k in (select 1 from dual)"#;
        let guess = |c: &Catalog, needle: &str| {
            let at = line.find(needle).unwrap();
            let n = name_at(line, at).unwrap();
            // Testo prima della prima parte del nome.
            let first = line[..n.start].trim_end_matches(|ch: char| ch != ' ' && ch != ',');
            guess_table(c, &n, clause_at(first))
        };
        assert_eq!(guess(&c, "righe"), Some(("sales".into(), "righe".into())));
        assert_eq!(guess(&c, "Misto"), Some(("dbo".into(), "Misto".into())));
        assert_eq!(guess(&c, "ordini_storici"), Some(("dbo".into(), "ordini_storici".into())));
        // Alias, colonne, schemi e parole chiave no.
        assert_eq!(guess(&c, "x, "), None);
        assert_eq!(guess(&c, "sales"), None);
        assert_eq!(guess(&c, "k in"), None);
        c.engine = Engine::Oracle;
        assert_eq!(guess(&c, "dual"), None);
        // Oracle: maiuscolo senza virgolette, com'è tra virgolette; lo schema noto con il suo nome.
        assert_eq!(guess(&c, "righe"), Some(("sales".into(), "RIGHE".into())));
        assert_eq!(guess(&c, "Misto"), Some(("dbo".into(), "Misto".into())));
        c.engine = Engine::Postgres;
        assert_eq!(guess(&c, "Misto"), Some(("dbo".into(), "Misto".into())));
        assert_eq!(guess_table(&c, &name_at("from Righe", 6).unwrap(), Clause::Table), Some(("dbo".into(), "righe".into())));
        assert_eq!(guess_table(&c, &name_at("from Righe", 6).unwrap(), Clause::Keyword), None);
    }
}
