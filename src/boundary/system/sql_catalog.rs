//! Catalogo delle connessioni SQL per l'explorer del database e il completamento, letto a pezzi:
//! prima i nomi degli schemi ([`request`]), poi solo i rami che si aprono ([`request_branch`]:
//! tabelle di uno schema, colonne di una tabella). Lo legge il thread della connessione (comandi
//! `Cmd::Catalog`, `Cmd::Tables`, `Cmd::Columns`, dopo i lavori già in coda) e risponde con
//! [`finish`], [`finish_tables`], [`finish_columns`]; l'esito resta in una cache per nome di
//! connessione e la UI viene svegliata con `Wake::Sql`.
//!
//! Ogni richiesta inviata sta fra quelle in sospeso finché non arriva la risposta: la stessa non si
//! manda due volte, una risposta che nessuno aspetta si scarta, e se il thread della connessione
//! finisce ([`gone`]) le sue diventano errori.
//!
//! ODBC: `SQLTables` (elenco degli schemi, poi tabelle e viste di uno) e `SQLColumns`, portabili
//! fra i driver. SQLite incorporato: `sqlite_master` e `pragma table_info`
//! (src/boundary/system/sql_sqlite.rs). Il modello è in src/entity/sql_catalog.rs.

use super::{CANCEL_GRACE, Cmd, WAKER, WORKERS, ensure_worker, lock, trace};
use crate::control::input::Wake;
use crate::entity::i18n::{fill, tr};
use crate::entity::sql::scrub_secrets;
use crate::entity::sql_catalog::{Branch, Catalog, Schemas, TableKind, Tables};
use crate::entity::sql_trace::count;
use odbc_api::buffers::RowVec;
use odbc_api::handles::Statement;
use odbc_api::parameter::VarCharArray;
use odbc_api::sys::{SQLTablesW, SqlReturn};
use odbc_api::{Cursor, CursorImpl, CursorRow, TablesRow};
use std::cell::Cell;
use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};

/// Tabelle lette al massimo per schema, e colonne al massimo per tabella.
pub const MAX_TABLES: usize = 20_000;
pub const MAX_COLUMNS: usize = 200_000;

/// Stato del catalogo di una connessione: riguarda l'elenco degli schemi, ogni ramo ha poi il suo
/// ([`crate::entity::sql_catalog::Load`]).
#[derive(Clone, Debug)]
pub enum State {
    Loading,
    Ready(Arc<Catalog>),
    Failed(String),
}

/// Cosa si è chiesto: un ramo, o l'elenco degli schemi (`None`).
type What = Option<Branch>;

/// Richiesta inviata e senza risposta.
struct Asked {
    /// Generazione del thread a cui è andata: solo la sua risposta vale.
    generation: u64,
    at: Instant,
    /// Già data per persa da [`expire`].
    expired: bool,
}

#[derive(Default)]
struct Store {
    states: HashMap<String, State>,
    asked: HashMap<(String, What), Asked>,
}

static STORE: LazyLock<Mutex<Store>> = LazyLock::new(|| Mutex::new(Store::default()));

thread_local! {
    /// Generazione della connessione servita da questo thread ([`bind`]); 0 = non dichiarata.
    static GENERATION: Cell<u64> = const { Cell::new(0) };
}

impl Store {
    /// Cambia il catalogo pronto della connessione `name`, se c'è.
    fn edit(&mut self, name: &str, f: impl FnOnce(&mut Catalog)) {
        if let Some(State::Ready(c)) = self.states.get_mut(name) {
            f(Arc::make_mut(c));
        }
    }

    fn set_loading(&mut self, name: &str, what: &What) {
        match what {
            Some(b) => self.edit(name, |c| c.set_loading(b)),
            // «Aggiorna»: l'albero di prima resta a vista finché non arrivano gli schemi.
            None if matches!(self.states.get(name), Some(State::Ready(_))) => {}
            None => {
                self.states.insert(name.to_string(), State::Loading);
            }
        }
    }

    fn set_failed(&mut self, name: &str, what: &What, msg: &str) {
        match what {
            Some(b) => self.edit(name, |c| c.set_failed(b, msg)),
            None => {
                self.states.insert(name.to_string(), State::Failed(msg.to_string()));
            }
        }
    }

    /// I rami con una richiesta ancora in sospeso tornano «in lettura» (dopo che il catalogo o lo
    /// schema che li contiene è stato sostituito): non si chiedono una seconda volta.
    fn mark_asked(&mut self, name: &str) {
        let Some(State::Ready(c)) = self.states.get_mut(name) else { return };
        for ((_, what), _) in self.asked.iter().filter(|((n, _), a)| n == name && !a.expired) {
            if let Some(b) = what {
                Arc::make_mut(c).set_loading(b);
            }
        }
    }

    /// Risposta a `what` arrivata: da quanto la si aspettava. `None` se non l'aspetta nessuno (già
    /// arrivata, o chiesta di nuovo a un thread più recente di questo): va scartata.
    fn answered(&mut self, name: &str, what: What) -> Option<Duration> {
        let key = (name.to_string(), what);
        let from = GENERATION.get();
        if from != 0 && self.asked.get(&key).is_some_and(|a| a.generation != from) {
            return None;
        }
        self.asked.remove(&key).map(|a| a.at.elapsed())
    }
}

/// Dichiara che questo thread risponde per la connessione di generazione `generation`: le sue
/// risposte in ritardo non si confondono con quelle di una connessione più recente con lo stesso
/// nome. Senza, si accettano le risposte a qualunque richiesta in sospeso.
pub(super) fn bind(generation: u64) {
    GENERATION.set(generation);
}

/// Stato del catalogo della connessione `name` (`None` = mai chiesto).
pub fn state(name: &str) -> Option<State> {
    expire(name);
    lock(&STORE).states.get(name).cloned()
}

/// Catalogo pronto della connessione `name`, se c'è (per il completamento).
pub fn ready(name: &str) -> Option<Arc<Catalog>> {
    match state(name)? {
        State::Ready(c) => Some(c),
        _ => None,
    }
}

/// L'elenco degli schemi di `name` è in (ri)lettura.
pub fn refreshing(name: &str) -> bool {
    lock(&STORE).asked.contains_key(&(name.to_string(), None))
}

/// Richieste a un thread che non è più nel registro (connessione chiusa o abbandonata con il driver
/// bloccato) e che non ha risposto entro un'attesa ragionevole: il ramo mostra un errore invece di
/// restare in lettura. Se il thread poi risponde, la risposta vale.
fn expire(name: &str) {
    if !lock(&STORE).asked.iter().any(|((n, _), a)| n == name && !a.expired) {
        return;
    }
    let live = lock(&WORKERS).get(name).map(|w| w.generation);
    let mut st = lock(&STORE);
    let mut late: Vec<What> = Vec::new();
    for ((n, what), a) in &mut st.asked {
        if n == name && !a.expired && Some(a.generation) != live && a.at.elapsed() > CANCEL_GRACE * 2 {
            a.expired = true;
            late.push(what.clone());
        }
    }
    for what in late {
        st.set_failed(name, &what, tr("la connessione si è chiusa"));
    }
}

/// Chiede di (ri)leggere i nomi degli schemi della connessione `name`. Se non è aperta serve
/// `connect` (stringa di connessione completa, come per [`super::run`]): la connessione resta poi
/// aperta per le query.
pub fn request(name: &str, connect: Option<String>) -> Result<(), String> {
    ask(name, connect, None)
}

/// Chiede di (ri)leggere un ramo del catalogo pronto di `name` (`connect` come per [`request`]): il
/// ramo è subito «in lettura» e i dati arrivano con `Wake::Sql`. Niente se è già in sospeso.
pub fn request_branch(name: &str, connect: Option<String>, branch: Branch) {
    if let Err(e) = ask(name, connect, Some(branch.clone())) {
        fail_branch(name, branch, &e);
    }
}

/// Il ramo non si è potuto chiedere: mostra il motivo, e riaprendolo si riprova.
pub fn fail_branch(name: &str, branch: Branch, msg: &str) {
    lock(&STORE).set_failed(name, &Some(branch), msg);
}

fn ask(name: &str, connect: Option<String>, what: What) -> Result<(), String> {
    let mut workers = lock(&WORKERS);
    ensure_worker(&mut workers, name, connect)?;
    let generation = workers[name].generation;
    let key = (name.to_string(), what.clone());
    {
        // Prima dell'invio: la risposta può arrivare subito.
        let mut st = lock(&STORE);
        st.set_loading(name, &what);
        if st.asked.get(&key).is_some_and(|a| a.generation == generation) {
            return Ok(());
        }
        st.asked.insert(key.clone(), Asked { generation, at: Instant::now(), expired: false });
    }
    let cmd = match what {
        None => Cmd::Catalog,
        Some(Branch::Tables { schema }) => Cmd::Tables { schema },
        Some(Branch::Columns { schema, table }) => Cmd::Columns { schema, table },
    };
    if workers[name].tx.send(cmd).is_err() {
        workers.remove(name);
        let mut st = lock(&STORE);
        st.asked.remove(&key);
        if matches!(st.states.get(name), Some(State::Loading)) {
            st.states.remove(name);
        }
        return Err(tr("la connessione si è chiusa").into());
    }
    Ok(())
}

fn wake() {
    if let Some(w) = WAKER.get() {
        w.wake(Wake::Sql);
    }
}

/// Nomi degli schemi arrivati (dal thread della connessione): tutti i rami sono da leggere.
pub(super) fn finish(name: &str, res: Result<Schemas, String>) {
    finish_read(name, res.map(|s| (s, Vec::new())));
}

/// Come [`finish`], con le tabelle di alcuni schemi già lette: i driver ODBC che non sanno elencare
/// gli schemi danno solo le tabelle, che non si rileggono all'apertura.
pub(super) fn finish_read(name: &str, res: Result<(Schemas, Vec<(String, Tables)>), String>) {
    let mut st = lock(&STORE);
    let Some(took) = st.answered(name, None) else { return };
    match res {
        Ok((schemas, read)) => {
            let mut text = fill("schemi: {}", &[&count(schemas.names.len())]);
            if !schemas.default.is_empty() {
                text.push_str(&fill(" (predefinito {})", &[&schemas.default]));
            }
            if !read.is_empty() {
                let n: usize = read.iter().map(|(_, t)| t.rows.len()).sum();
                text.push_str(&fill(", {} tabelle e viste (il driver non elenca gli schemi)", &[&count(n)]));
                if read.iter().any(|(_, t)| t.truncated) {
                    text.push_str(tr(" (troncato)"));
                }
            }
            let mut cat = Catalog::new(schemas);
            for (schema, t) in read {
                cat.set_tables(&schema, t);
            }
            st.states.insert(name.to_string(), State::Ready(Arc::new(cat)));
            st.mark_asked(name);
            drop(st);
            trace::timed(name, &text, took);
        }
        Err(e) => {
            st.set_failed(name, &None, &e);
            drop(st);
            trace::error(name, &fill("schemi: {}", &[&e]), Some(took));
        }
    }
    wake();
}

/// Tabelle e viste dello schema `schema` arrivate.
pub(super) fn finish_tables(name: &str, schema: &str, res: Result<Tables, String>) {
    let what = Some(Branch::Tables { schema: schema.to_string() });
    let entry = |what: &str| if schema.is_empty() { fill("tabelle e viste: {}", &[what]) } else { fill("tabelle e viste dello schema {}: {}", &[schema, what]) };
    let mut st = lock(&STORE);
    let Some(took) = st.answered(name, what.clone()) else { return };
    match res {
        Ok(t) => {
            let mut text = entry(&count(t.rows.len()));
            if t.truncated {
                text.push_str(tr(" (troncato)"));
            }
            st.edit(name, |c| c.set_tables(schema, t));
            st.mark_asked(name);
            drop(st);
            trace::timed(name, &text, took);
        }
        Err(e) => {
            st.set_failed(name, &what, &e);
            drop(st);
            trace::error(name, &entry(&e), Some(took));
        }
    }
    wake();
}

/// Colonne (nome, tipo) della tabella `table` arrivate, in ordine di definizione.
pub(super) fn finish_columns(name: &str, schema: &str, table: &str, res: Result<Vec<(String, String)>, String>) {
    let what = Some(Branch::Columns { schema: schema.to_string(), table: table.to_string() });
    let full = if schema.is_empty() { table.to_string() } else { format!("{schema}.{table}") };
    let mut st = lock(&STORE);
    let Some(took) = st.answered(name, what.clone()) else { return };
    match res {
        Ok(cols) => {
            let text = fill("colonne di {}: {}", &[&full, &count(cols.len())]);
            st.edit(name, |c| c.set_columns(schema, table, cols));
            drop(st);
            trace::timed(name, &text, took);
        }
        Err(e) => {
            st.set_failed(name, &what, &e);
            drop(st);
            trace::error(name, &fill("colonne di {}: {}", &[&full, &e]), Some(took));
        }
    }
    wake();
}

/// Il thread (o il processo) che leggeva il catalogo di `name` è finito: le richieste rimaste senza
/// risposta alla sua generazione diventano errori con il messaggio `msg` (si potranno rifare).
pub(super) fn gone(name: &str, generation: u64, msg: &str) {
    let mut st = lock(&STORE);
    let left: Vec<What> = st.asked.iter().filter(|((n, _), a)| n == name && a.generation == generation).map(|((_, w), _)| w.clone()).collect();
    for what in &left {
        st.asked.remove(&(name.to_string(), what.clone()));
        st.set_failed(name, what, msg);
    }
    drop(st);
    if !left.is_empty() {
        trace::error(name, &fill("catalogo: {}", &[msg]), None);
        wake();
    }
}

// ---------- lettura via ODBC ----------

type Conn<'c> = odbc_api::Connection<'c>;

fn err(e: odbc_api::Error) -> String {
    scrub_secrets(&e.to_string())
}

/// Testo di una cella di catalogo: UTF-8 se valido, altrimenti byte della code page (Latin-1).
fn text<const N: usize>(v: &VarCharArray<N>) -> String {
    let b = v.as_bytes().unwrap_or_default();
    match std::str::from_utf8(b) {
        Ok(s) => s.to_string(),
        Err(_) => b.iter().map(|&c| c as char).collect(),
    }
}

/// Tipo leggibile di una colonna da `TYPE_NAME`, `COLUMN_SIZE` e `DECIMAL_DIGITS`: la
/// lunghezza per testo e binari, precisione e scala per i decimali.
pub fn type_label(name: &str, size: Option<i32>, digits: Option<i16>) -> String {
    let n = name.trim().to_lowercase();
    if n.contains('(') {
        return n;
    }
    let sized = ["char", "binary", "varbinary", "bit varying"].iter().any(|k| n.contains(k));
    let scaled = ["decimal", "numeric", "number"].iter().any(|k| n.contains(k));
    match (size, digits) {
        (Some(s), _) if sized && s > 0 && s < 1 << 30 => format!("{n}({s})"),
        (Some(p), Some(d)) if scaled && p > 0 => format!("{n}({p},{d})"),
        _ => n,
    }
}

/// Nome da usare in un argomento «pattern» di `SQLTables`/`SQLColumns`: `_` e `%` sono caratteri
/// jolly, protetti con `\` (il carattere di protezione di quasi tutti i driver).
fn escape(name: &str) -> String {
    let mut out = String::with_capacity(name.len() + 2);
    for c in name.chars() {
        if matches!(c, '_' | '%' | '\\') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// Argomenti (catalogo, schema, tabella) da provare in ordine finché uno non dà righe: catalogo
/// corrente, poi senza filtro del catalogo e, se il motore non ha schemi, senza filtro dello schema.
/// Prima con i caratteri jolly protetti, poi con i nomi com'è (driver che non conoscono `\`): le
/// righe di troppo le toglie chi legge, confrontando i nomi esatti.
fn attempts(current: &str, schema: &str, table: Option<&str>) -> Vec<(String, String, String)> {
    let mut out: Vec<(String, String, String)> = Vec::new();
    for esc in [true, false] {
        let pat = |s: &str| if esc { escape(s) } else { s.to_string() };
        let t = table.map_or_else(|| "%".to_string(), pat);
        let mut scopes = Vec::new();
        if !current.is_empty() {
            scopes.push((current, if schema.is_empty() { "%".to_string() } else { pat(schema) }));
        }
        scopes.push(("", if schema.is_empty() { "%".to_string() } else { pat(schema) }));
        if schema.is_empty() {
            scopes.push(("", String::new()));
        }
        for (c, s) in scopes {
            let a = (c.to_string(), s, t.clone());
            if !out.contains(&a) {
                out.push(a);
            }
        }
    }
    out
}

/// Una riga del catalogo del driver appartiene allo schema chiesto: nome esatto (o non dichiarato),
/// e catalogo corrente se il driver lo dichiara. `tried` = catalogo del tentativo: senza, e senza
/// schema, si accetta quello che il driver dà (i file di testo non dichiarano bene il catalogo).
fn belongs(row_cat: &str, row_schema: &str, current: &str, tried: &str, schema: &str) -> bool {
    let cat = row_cat.is_empty() || current.is_empty() || row_cat.eq_ignore_ascii_case(current) || (tried.is_empty() && schema.is_empty());
    cat && (row_schema == schema || row_schema.is_empty())
}

/// Schema corrente della sessione, se il motore ne ha uno e lo si sa chiedere; vuoto altrimenti.
fn default_schema(conn: &Conn<'_>, dbms: &str) -> String {
    let d = dbms.to_ascii_lowercase();
    let has = |names: &[&str]| names.iter().any(|n| d.contains(n));
    let sql = if has(&["sql server"]) {
        "SELECT SCHEMA_NAME()"
    } else if has(&["postgres", "redshift", "spark", "databricks", "snowflake", "duckdb"]) {
        "SELECT current_schema()"
    } else if has(&["oracle"]) {
        "SELECT SYS_CONTEXT('USERENV', 'CURRENT_SCHEMA') FROM DUAL"
    } else if has(&["db2"]) {
        "VALUES CURRENT SCHEMA"
    } else {
        return String::new();
    };
    let read = || -> Option<String> {
        let mut cur = conn.execute(sql, (), None).ok()??;
        let mut row: CursorRow<'_> = cur.next_row().ok()??;
        let mut buf = Vec::new();
        row.get_wide_text(1, &mut buf).ok()?.then(|| String::from_utf16_lossy(&buf).trim().to_string())
    };
    read().unwrap_or_default()
}

/// Schemi che non contengono mai tabelle dell'utente e che il driver elenca comunque: quelli dei
/// ruoli fissi di SQL Server e quelli interni di PostgreSQL (`pg_…`, nome riservato).
fn internal_schema(dbms: &str, name: &str) -> bool {
    const ROLES: [&str; 9] =
        ["db_accessadmin", "db_backupoperator", "db_datareader", "db_datawriter", "db_ddladmin", "db_denydatareader", "db_denydatawriter", "db_owner", "db_securityadmin"];
    let d = dbms.to_ascii_lowercase();
    (d.contains("sql server") && ROLES.contains(&name)) || (d.contains("postgres") && name.starts_with("pg_"))
}

/// Nomi degli schemi con `SQLTables` in modalità elenco (`SQL_ALL_SCHEMAS`: schema `%`, catalogo e
/// tabella **vuoti**). La si chiama direttamente: odbc-api passa NULL al posto di una stringa vuota,
/// che per molti driver vuol dire «nessun filtro», cioè tutte le tabelle. `None` se il driver non la
/// sa fare; i nomi vuoti e quelli di altri cataloghi si scartano.
fn list_schemas(conn: &Conn<'_>, current: &str) -> Option<Vec<String>> {
    let stmt = conn.preallocate().ok()?.into_handle();
    let (empty, all) = ([0u16], ['%' as u16, 0]);
    // Sicuro: handle di istruzione valido e nostro, stringhe vive per tutta la chiamata.
    let r = unsafe { SQLTablesW(stmt.as_sys(), empty.as_ptr(), 0, all.as_ptr(), 1, empty.as_ptr(), 0, empty.as_ptr(), 0) };
    if !matches!(r, SqlReturn::SUCCESS | SqlReturn::SUCCESS_WITH_INFO) {
        return None;
    }
    // Sicuro: `SQLTables` riuscita lascia l'istruzione in stato di cursore.
    let cursor = unsafe { CursorImpl::new(stmt) };
    let mut names: Vec<String> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for row in cursor.bind_buffer(RowVec::<TablesRow>::new(100)).ok()? {
        let row = row.ok()?;
        let (cat, name) = (text(&row.catalog), text(&row.schema));
        let here = cat.is_empty() || current.is_empty() || cat.eq_ignore_ascii_case(current);
        if here && !name.is_empty() && seen.insert(name.clone()) {
            names.push(name);
        }
    }
    Some(names)
}

/// Nomi degli schemi. Se il driver non li elenca (o non ne ha: MySQL, file di testo) si leggono le
/// sole tabelle, senza colonne, e gli schemi sono quelli che dichiarano: le tabelle già lette
/// tornano insieme, per non rileggerle.
pub(super) fn load_schemas(conn: &Conn<'_>) -> Result<(Schemas, Vec<(String, Tables)>), String> {
    let dbms = conn.database_management_system_name().unwrap_or_default();
    let current = conn.current_catalog().unwrap_or_default();
    let mut names = list_schemas(conn, &current).unwrap_or_default();
    names.retain(|n| !internal_schema(&dbms, n));
    let mut read: Vec<(String, Tables)> = Vec::new();
    if names.is_empty() {
        let (rows, truncated) = read_tables(conn, &current, None)?;
        let mut at: HashMap<String, usize> = HashMap::new();
        for (schema, table, kind) in rows {
            let i = *at.entry(schema.clone()).or_insert_with(|| {
                read.push((schema, Tables { rows: Vec::new(), truncated }));
                read.len() - 1
            });
            read[i].1.rows.push((table, kind));
        }
        names = read.iter().map(|(s, _)| s.clone()).collect();
    }
    let default = Some(default_schema(conn, &dbms)).filter(|d| names.contains(d)).unwrap_or_default();
    Ok((Schemas { names, default }, read))
}

/// Tabelle e viste dello schema `schema` (vuoto = motore senza schemi).
pub(super) fn load_tables(conn: &Conn<'_>, schema: &str) -> Result<Tables, String> {
    let current = conn.current_catalog().unwrap_or_default();
    let (rows, truncated) = read_tables(conn, &current, Some(schema))?;
    Ok(Tables { rows: rows.into_iter().map(|(_, t, k)| (t, k)).collect(), truncated })
}

/// Righe (schema, tabella, tipo) di `SQLTables` per uno schema, o per tutti (`None`): il primo
/// tentativo di [`attempts`] che ne dà. L'errore solo se nessun tentativo è riuscito.
#[allow(clippy::type_complexity)]
fn read_tables(conn: &Conn<'_>, current: &str, schema: Option<&str>) -> Result<(Vec<(String, String, TableKind)>, bool), String> {
    let mut failed = None;
    let mut worked = false;
    for (cat, sch, tab) in attempts(current, schema.unwrap_or(""), None) {
        let it = match conn.tables(&cat, &sch, &tab, "TABLE,VIEW") {
            Ok(it) => it,
            Err(e) => {
                failed = Some(err(e));
                continue;
            }
        };
        worked = true;
        let mut rows = Vec::new();
        for row in it {
            let row = row.map_err(err)?;
            let Some(kind) = TableKind::from_type(&text(&row.table_type)) else { continue };
            let s = text(&row.schema);
            if schema.is_some_and(|want| !belongs(&text(&row.catalog), &s, current, &cat, want)) {
                continue;
            }
            if rows.len() >= MAX_TABLES {
                return Ok((rows, true));
            }
            rows.push((s, text(&row.table), kind));
        }
        if !rows.is_empty() {
            return Ok((rows, false));
        }
    }
    failed.filter(|_| !worked).map_or(Ok((Vec::new(), false)), Err)
}

/// Colonne (nome, tipo) della tabella `table` con `SQLColumns`: solo le righe con il nome esatto
/// della tabella, perché l'argomento è un pattern (`my_table` troverebbe anche `myxtable`).
pub(super) fn load_columns(conn: &Conn<'_>, schema: &str, table: &str) -> Result<Vec<(String, String)>, String> {
    let current = conn.current_catalog().unwrap_or_default();
    let mut failed = None;
    let mut worked = false;
    for (cat, sch, tab) in attempts(&current, schema, Some(table)) {
        let it = match conn.columns(&cat, &sch, &tab, "%") {
            Ok(it) => it,
            Err(e) => {
                failed = Some(err(e));
                continue;
            }
        };
        worked = true;
        let mut cols = Vec::new();
        for row in it {
            let row = row.map_err(err)?;
            if text(&row.table) != table || !belongs(&text(&row.catalog), &text(&row.schema), &current, &cat, schema) {
                continue;
            }
            if cols.len() >= MAX_COLUMNS {
                break;
            }
            cols.push((text(&row.column_name), type_label(&text(&row.type_name), row.column_size.into_opt(), row.decimal_digits.into_opt())));
        }
        if !cols.is_empty() {
            return Ok(cols);
        }
    }
    failed.filter(|_| !worked).map_or(Ok(Vec::new()), Err)
}

/// Aspetta (al più 60 s) che `done` sia vera per lo stato del catalogo di `name`, e lo restituisce.
#[cfg(test)]
pub(super) fn wait_for(name: &str, done: impl Fn(&Catalog) -> bool) -> Arc<Catalog> {
    let t0 = Instant::now();
    loop {
        match state(name) {
            Some(State::Ready(c)) if done(&c) => return c,
            Some(State::Failed(e)) => panic!("catalogo di {name}: {e}"),
            st if t0.elapsed() > Duration::from_secs(60) => panic!("catalogo di {name}: {st:?}"),
            _ => std::thread::sleep(Duration::from_millis(20)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Worker, worker_end};
    use super::*;
    use crate::entity::sql_catalog::Load;
    use std::sync::mpsc::{Receiver, channel};

    #[test]
    fn column_type_labels() {
        assert_eq!(type_label("VARCHAR", Some(50), None), "varchar(50)");
        assert_eq!(type_label("nvarchar", Some(1 << 30), None), "nvarchar");
        assert_eq!(type_label("decimal", Some(12), Some(2)), "decimal(12,2)");
        assert_eq!(type_label("INTEGER", Some(10), Some(0)), "integer");
        assert_eq!(type_label("numeric(5,1)", Some(5), Some(1)), "numeric(5,1)");
    }

    #[test]
    fn patterns_are_escaped_and_rows_filtered() {
        assert_eq!(escape("my_table%\\x"), "my\\_table\\%\\\\x");
        let a = |c: &str, s: &str, t: &str| (c.to_string(), s.to_string(), t.to_string());
        assert_eq!(attempts("db", "dbo", None), [a("db", "dbo", "%"), a("", "dbo", "%")]);
        assert_eq!(attempts("", "", None), [a("", "%", "%"), a("", "", "%")]);
        assert_eq!(
            attempts("db", "dbo", Some("my_table")),
            [a("db", "dbo", "my\\_table"), a("", "dbo", "my\\_table"), a("db", "dbo", "my_table"), a("", "dbo", "my_table")]
        );
        assert!(belongs("DB", "dbo", "db", "db", "dbo"));
        assert!(belongs("", "", "db", "", "dbo"));
        assert!(!belongs("db", "dbx", "db", "db", "dbo"));
        assert!(!belongs("altro", "dbo", "db", "", "dbo"));
        assert!(belongs("C:\\dati", "", "c:\\DATI\\", "", ""));
        assert!(!belongs("C:\\dati", "", "c:\\DATI\\", "c:\\DATI\\", ""));
        assert!(internal_schema("Microsoft SQL Server", "db_owner") && !internal_schema("Microsoft SQL Server", "dbo"));
        assert!(internal_schema("PostgreSQL", "pg_toast") && !internal_schema("Oracle", "pg_toast"));
    }

    /// Connessione finta nel registro: i comandi arrivano al test invece che a un driver.
    fn fake(name: &str, generation: u64) -> Receiver<Cmd> {
        let (tx, rx) = channel();
        lock(&WORKERS).insert(name.to_string(), Worker { generation, tx, grace: Duration::ZERO });
        rx
    }

    fn sent(rx: &Receiver<Cmd>) -> Vec<String> {
        rx.try_iter()
            .map(|c| match c {
                Cmd::Catalog => "catalogo".to_string(),
                Cmd::Tables { schema } => format!("tabelle {schema}"),
                Cmd::Columns { schema, table } => format!("colonne {schema}.{table}"),
                _ => "altro".to_string(),
            })
            .collect()
    }

    fn schemas(names: &[&str]) -> Schemas {
        Schemas { names: names.iter().map(|s| s.to_string()).collect(), default: names[0].into() }
    }

    fn tables(names: &[&str]) -> Tables {
        Tables { rows: names.iter().map(|n| (n.to_string(), TableKind::Table)).collect(), truncated: false }
    }

    fn tb(schema: &str) -> Branch {
        Branch::Tables { schema: schema.into() }
    }

    fn co(schema: &str, table: &str) -> Branch {
        Branch::Columns { schema: schema.into(), table: table.into() }
    }

    #[test]
    fn only_opened_branches_are_asked_once() {
        let n = "test-cat-rami";
        let rx = fake(n, 901);
        request(n, None).unwrap();
        request(n, None).unwrap();
        assert!(matches!(state(n), Some(State::Loading)));
        assert_eq!(sent(&rx), ["catalogo"]);
        finish(n, Ok(schemas(&["a", "b"])));
        // Gli schemi da soli non chiedono altro.
        assert!(sent(&rx).is_empty());
        request_branch(n, None, tb("a"));
        request_branch(n, None, tb("a"));
        assert_eq!(sent(&rx), ["tabelle a"]);
        assert_eq!(ready(n).unwrap().schemas[0].tables, Load::Loading);
        finish_tables(n, "a", Ok(tables(&["t", "u"])));
        request_branch(n, None, co("a", "t"));
        assert_eq!(sent(&rx), ["colonne a.t"]);
        // Schema riletto con le colonne di una tabella in sospeso: restano «in lettura».
        request_branch(n, None, tb("a"));
        finish_tables(n, "a", Ok(tables(&["t"])));
        assert_eq!(ready(n).unwrap().find_table(None, "t").unwrap().1.columns, Load::Loading);
        finish_columns(n, "a", "t", Ok(vec![("id".into(), "int".into())]));
        assert_eq!(ready(n).unwrap().find_table(None, "t").unwrap().1.columns.ready().unwrap().len(), 1);
        // Un errore resta sul ramo e si può riprovare.
        sent(&rx);
        request_branch(n, None, tb("b"));
        finish_tables(n, "b", Err("negato".into()));
        let c = ready(n).unwrap();
        assert_eq!(c.schemas[1].tables, Load::Failed("negato".into()));
        assert!(c.find_table(None, "t").is_some());
        request_branch(n, None, tb("b"));
        assert_eq!(sent(&rx), ["tabelle b", "tabelle b"]);
        // «Aggiorna»: l'albero resta finché non arrivano gli schemi, poi i rami sono da rileggere
        // (quello ancora in sospeso no).
        request(n, None).unwrap();
        assert!(refreshing(n) && ready(n).is_some());
        finish(n, Ok(schemas(&["a", "b"])));
        let c = ready(n).unwrap();
        assert!(!refreshing(n) && c.schemas[0].tables.is_unread());
        assert_eq!(c.schemas[1].tables, Load::Loading);
        lock(&WORKERS).remove(n);
    }

    #[test]
    fn late_and_orphan_answers_are_harmless() {
        let n = "test-cat-ritardo";
        // Nessuno l'ha chiesto: niente stati inventati.
        finish(n, Ok(schemas(&["x"])));
        finish_tables(n, "x", Ok(tables(&["t"])));
        assert!(state(n).is_none());
        let rx = fake(n, 911);
        request(n, None).unwrap();
        finish(n, Ok(schemas(&["a", "b"])));
        request_branch(n, None, tb("a"));
        // Connessione chiusa e riaperta: la richiesta va al thread nuovo, la risposta del vecchio
        // si scarta e non toglie l'attesa.
        let rx2 = fake(n, 912);
        assert_eq!(sent(&rx), ["catalogo", "tabelle a"]);
        request_branch(n, None, tb("a"));
        assert_eq!(sent(&rx2), ["tabelle a"]);
        std::thread::spawn(move || {
            bind(911);
            finish_tables(n, "a", Ok(tables(&["vecchia"])));
            gone(n, 911, "chiusa");
        })
        .join()
        .unwrap();
        assert_eq!(ready(n).unwrap().schemas[0].tables, Load::Loading);
        std::thread::spawn(move || {
            bind(912);
            finish_tables(n, "a", Ok(tables(&["nuova"])));
            finish_tables(n, "a", Err("doppia".into()));
        })
        .join()
        .unwrap();
        assert!(ready(n).unwrap().find_table(None, "nuova").is_some());
        // Il thread finisce: i rami in lettura diventano errori, gli altri restano.
        request_branch(n, None, co("a", "nuova"));
        request_branch(n, None, tb("b"));
        worker_end(n, 912, Instant::now());
        let c = ready(n).unwrap();
        assert!(matches!(&c.find_table(None, "nuova").unwrap().1.columns, Load::Failed(_)));
        assert!(matches!(&c.schemas[1].tables, Load::Failed(_)));
        // Connessione chiusa e nessuna stringa per riaprirla: errore sul ramo, non un'attesa.
        request_branch(n, None, tb("b"));
        assert!(matches!(&ready(n).unwrap().schemas[1].tables, Load::Failed(_)));
    }

    /// ODBC reale: catalogo di una cartella di CSV con il driver di testo di Access (se c'è). Un
    /// solo livello senza nome, con le tabelle; le colonne solo della tabella aperta.
    #[cfg(windows)]
    #[test]
    fn csv_catalog_with_text_driver_if_installed() {
        let Some(driver) = super::super::drivers().unwrap_or_default().into_iter().find(|d| d.starts_with("Microsoft Access Text Driver")) else {
            eprintln!("driver di testo non installato: test saltato");
            return;
        };
        let dir = std::env::temp_dir().join(format!("spritzer-sqlcat-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("clienti.csv"), "id,nome\n1,uno\n").unwrap();
        std::fs::write(dir.join("ordini.csv"), "id,cliente,importo\n1,1,2.5\n").unwrap();
        // Nomi che il carattere jolly `_` confonde.
        std::fs::write(dir.join("my_t.csv"), "giusta\n1\n").unwrap();
        std::fs::write(dir.join("myxt.csv"), "sbagliata\n1\n").unwrap();
        let cs = format!("Driver={{{driver}}};DBQ={};Extensions=csv", dir.display());
        let n = "test-catalogo-csv";
        request(n, Some(cs)).unwrap();
        let cat = wait_for(n, |_| true);
        assert_eq!(cat.schemas.len(), 1, "{cat:?}");
        let schema = cat.schemas[0].name.clone();
        let cat = wait_for(n, |c| {
            if c.schemas[0].tables.is_unread() {
                request_branch(n, None, tb(&schema));
            }
            c.schemas[0].tables.ready().is_some()
        });
        assert!(cat.schemas[0].tables.ready().unwrap().iter().all(|t| t.columns.is_unread()), "{cat:?}");
        let columns = |table: &str| {
            request_branch(n, None, co(&schema, table));
            let cat = wait_for(n, |c| !matches!(c.find_table(None, table).unwrap_or_else(|| panic!("{c:?}")).1.columns, Load::Unread | Load::Loading));
            cat.find_table(None, table).unwrap().1.columns.clone()
        };
        let names = |l: Load<Vec<crate::entity::sql_catalog::CatColumn>>| l.ready().unwrap_or_else(|| panic!("{l:?}")).iter().map(|c| c.name.clone()).collect::<Vec<_>>();
        assert_eq!(names(columns("ordini.csv")), ["id", "cliente", "importo"]);
        assert_eq!(names(columns("my_t.csv")), ["giusta"]);
        assert!(ready(n).unwrap().find_table(None, "clienti.csv").unwrap().1.columns.is_unread());
        // Rileggere un ramo passa da `SQLTables` filtrata.
        request_branch(n, None, tb(&schema));
        let cat = wait_for(n, |c| c.schemas[0].tables.ready().is_some());
        super::super::close(n);
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(cat.schemas[0].tables.ready().unwrap().len(), 4, "{cat:?}");
    }
}
