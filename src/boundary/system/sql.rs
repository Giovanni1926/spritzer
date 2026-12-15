//! SQL: esecuzione delle query via ODBC, driver installati, connessione ricordata per file e
//! «Apri nel terminale» (CLI del motore in una ConPTY, voci per i menu `▾` e il launcher).
//! Il modello (connessioni, profili, stringa di connessione, divisione delle istruzioni,
//! risultati) è in src/entity/sql.rs.
//!
//! ODBC è portabile (driver manager di Windows, unixODBC/iODBC altrove): per questo il modulo sta
//! in `boundary/system` e non in `platform`. Un **thread per connessione aperta** possiede la
//! connessione e riceve i comandi da una coda; i risultati arrivano a blocchi in una coda per
//! lavoro, e la UI viene svegliata con `Wake::Sql` e li prende con [`take`]. Nessun thread
//! finché non si apre una connessione.

use crate::boundary::system::programs::{Group, Launchable, quote_arg};
use crate::boundary::ui::icons::Icon;
use crate::control::input::{Wake, Waker};
use crate::control::workspace::Program;
use crate::entity::sql::{ColClass, Column, SqlConfig, scrub_secrets};
use odbc_api::buffers::{ColumnarBuffer, TextColumn, WCharColumn};
use odbc_api::{ConnectionOptions, Cursor, DataType};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, LazyLock, Mutex, OnceLock};
use std::time::Instant;

/// Catalogo (schemi, tabelle, colonne) delle connessioni, letto dal thread della connessione.
#[path = "sql_catalog.rs"]
pub mod catalog;
/// SQLite incorporato (feature `sqlite`): stesso modello di thread e risultati di ODBC.
#[path = "sql_sqlite.rs"]
mod sqlite;

/// Comando da eseguire con `cmd /c` per aprire la CLI della connessione `name`: la riga
/// scritta in `cli`, altrimenti quella costruita dal profilo del motore. Vuoto se non c'è (si
/// apre la shell). Con cmd funzionano anche gli shim `.cmd` e un eseguibile mancante dà il
/// messaggio di cmd nel terminale.
pub fn cli_command(cfg: &SqlConfig, name: &str) -> String {
    let Some(c) = cfg.find(name) else { return String::new() };
    if !c.cli.trim().is_empty() {
        return c.cli.trim().to_string();
    }
    c.cli_args().map(|a| a.iter().map(|x| quote_arg(x)).collect::<Vec<_>>().join(" ")).unwrap_or_default()
}

/// Voci avviabili: le connessioni con una CLI (scritta o del profilo), per gruppo come
/// [`SqlConfig::groups`]. Gruppo in `note`, riassunto in `detail`.
pub fn launchables(cfg: &SqlConfig) -> Vec<Launchable> {
    let mut v = Vec::new();
    for (group, idx) in cfg.groups() {
        for i in idx {
            let c = &cfg.connections[i];
            let name = c.name.trim();
            if name.is_empty() || (c.cli.trim().is_empty() && c.cli_args().is_none()) {
                continue;
            }
            v.push(Launchable {
                program: Program::Sql(name.to_string()),
                label: name.to_string(),
                detail: c.summary(),
                icon: Icon::Database,
                enabled: true,
                note: group.clone(),
                cwd: None,
                group: Group::Sql,
            });
        }
    }
    v
}

// ---------- esecuzione via ODBC ----------

/// Secondi di attesa per il login al server.
const LOGIN_TIMEOUT: u32 = 15;
/// Righe lette per giro al massimo (il buffer resta comunque sotto [`BATCH_BYTES`]).
const BATCH_ROWS: usize = 256;
/// Memoria massima del buffer di un giro di lettura.
const BATCH_BYTES: usize = 4 << 20;
/// Stack dei thread delle connessioni (i driver ODBC sono codice C di terzi: margine ampio;
/// la memoria si impegna solo se usata).
const STACK: usize = 1 << 20;

/// Riga di un risultato: valori in testo, `None` = `NULL`.
pub type Row = Box<[Option<Box<str>>]>;

/// Limiti di un'esecuzione (da `[sql]` di `config.toml`).
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub row_limit: usize,
    /// Secondi; 0 = nessuno.
    pub timeout: u32,
    /// Caratteri per cella.
    pub max_cell: usize,
}

impl Limits {
    pub fn from_config(c: &SqlConfig) -> Limits {
        Limits { row_limit: c.row_limit.max(1) as usize, timeout: c.timeout, max_cell: c.max_cell.clamp(16, 1 << 20) as usize }
    }
}

/// Cosa arriva dal thread di una connessione per un lavoro.
#[derive(Clone, Debug, PartialEq)]
pub enum Ev {
    /// Connessione aperta (al primo lavoro): nome del DBMS secondo il driver.
    Connected(String),
    /// L'istruzione `stmt` restituisce righe con queste colonne.
    Columns { stmt: usize, columns: Vec<Column> },
    /// Un blocco di righe dell'istruzione `stmt`.
    Rows { stmt: usize, rows: Vec<Row> },
    /// Istruzione finita: righe lette (se aveva un risultato), righe toccate (se il driver lo
    /// sa), oltre il limite di righe, durata.
    Done { stmt: usize, rows: Option<usize>, affected: Option<u64>, truncated: bool, elapsed_ms: u128 },
    /// Errore dell'istruzione `stmt` (le successive non si eseguono), già ripulito delle password.
    Error { stmt: usize, message: String },
    /// Fine del lavoro (`cancelled` = interrotto con [`cancel`]).
    Finished { cancelled: bool },
}

enum Cmd {
    Run { job: u64, stmts: Vec<String>, limits: Limits, cancel: Arc<AtomicBool> },
    /// Legge il catalogo per l'explorer del database (esito in [`catalog`]).
    Catalog,
    Close,
}

struct Worker {
    /// Generazione: un thread finito toglie dal registro solo sé stesso.
    generation: u64,
    tx: Sender<Cmd>,
}

static NEXT: AtomicU64 = AtomicU64::new(1);
static WORKERS: LazyLock<Mutex<HashMap<String, Worker>>> = LazyLock::new(|| Mutex::new(HashMap::new()));
static EVENTS: LazyLock<Mutex<HashMap<u64, Vec<Ev>>>> = LazyLock::new(|| Mutex::new(HashMap::new()));
static CANCELS: LazyLock<Mutex<HashMap<u64, Arc<AtomicBool>>>> = LazyLock::new(|| Mutex::new(HashMap::new()));
/// Lavori di cui nessuno leggerà più i risultati (file chiuso): i loro eventi si scartano.
static FORGOTTEN: LazyLock<Mutex<HashSet<u64>>> = LazyLock::new(|| Mutex::new(HashSet::new()));
static WAKER: OnceLock<Waker> = OnceLock::new();

/// Da chiamare una volta all'avvio: chi svegliare quando arrivano risultati.
pub fn init(waker: Waker) {
    let _ = WAKER.set(waker);
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Accoda un evento del lavoro `job`; sveglia la UI se la coda era vuota.
fn emit(job: u64, ev: Ev) {
    {
        let mut f = lock(&FORGOTTEN);
        if f.contains(&job) {
            if matches!(ev, Ev::Finished { .. }) {
                f.remove(&job);
                lock(&CANCELS).remove(&job);
            }
            return;
        }
    }
    let mut q = lock(&EVENTS);
    let list = q.entry(job).or_default();
    let wake = list.is_empty();
    list.push(ev);
    drop(q);
    if wake && let Some(w) = WAKER.get() {
        w.wake(Wake::Sql);
    }
}

/// La connessione `name` ha già un thread aperto (non serve la password).
pub fn is_open(name: &str) -> bool {
    lock(&WORKERS).contains_key(name)
}

/// Esegue `stmts` in ordine sulla connessione `name`. Se non è aperta, `connect` è la stringa
/// di connessione completa (password compresa): il thread la usa e la scarta. Restituisce il
/// numero del lavoro da passare a [`take`] e [`cancel`].
pub fn run(name: &str, connect: Option<String>, stmts: Vec<String>, limits: Limits) -> Result<u64, String> {
    let job = NEXT.fetch_add(1, Ordering::Relaxed);
    let cancel = Arc::new(AtomicBool::new(false));
    let mut workers = lock(&WORKERS);
    ensure_worker(&mut workers, name, connect)?;
    lock(&CANCELS).insert(job, cancel.clone());
    let w = &workers[name];
    if w.tx.send(Cmd::Run { job, stmts, limits, cancel }).is_err() {
        workers.remove(name);
        return Err("la connessione si è chiusa".into());
    }
    Ok(job)
}

/// Avvia il thread della connessione `name` se non c'è: con la stringa `connect` (password
/// compresa); una stringa `sqlite:percorso` apre SQLite incorporato invece di ODBC.
fn ensure_worker(workers: &mut HashMap<String, Worker>, name: &str, connect: Option<String>) -> Result<(), String> {
    if workers.contains_key(name) {
        return Ok(());
    }
    let Some(cs) = connect else { return Err("connessione non aperta".into()) };
    let (tx, rx) = channel();
    let generation = NEXT.fetch_add(1, Ordering::Relaxed);
    let owned = name.to_string();
    let body: Box<dyn FnOnce() + Send> = match crate::entity::sql_catalog::sqlite_path(&cs).map(PathBuf::from) {
        Some(path) => Box::new(move || sqlite::worker(owned, generation, path, rx)),
        None => Box::new(move || worker(owned, generation, cs, rx)),
    };
    std::thread::Builder::new().name(format!("sql-{name}")).stack_size(STACK).spawn(body).map_err(|e| e.to_string())?;
    workers.insert(name.to_string(), Worker { generation, tx });
    Ok(())
}

/// Eventi arrivati per il lavoro `job` (svuota la coda).
pub fn take(job: u64) -> Vec<Ev> {
    let evs = lock(&EVENTS).remove(&job).unwrap_or_default();
    if evs.iter().any(|e| matches!(e, Ev::Finished { .. })) {
        lock(&CANCELS).remove(&job);
    }
    evs
}

/// Ferma il lavoro `job` fra un blocco di righe e l'altro (e salta le istruzioni rimanenti).
/// L'istruzione in corso sul server non si interrompe (`SQLCancel`: fase 2).
pub fn cancel(job: u64) {
    if let Some(c) = lock(&CANCELS).get(&job) {
        c.store(true, Ordering::Relaxed);
    }
}

/// Nessuno leggerà più i risultati di `job` (file chiuso): si ferma e i suoi eventi si scartano.
pub fn forget(job: u64) {
    cancel(job);
    lock(&FORGOTTEN).insert(job);
    lock(&EVENTS).remove(&job);
}

/// Chiude la connessione `name` (il thread finisce dopo il lavoro in corso).
pub fn close(name: &str) {
    if let Some(w) = lock(&WORKERS).remove(name) {
        let _ = w.tx.send(Cmd::Close);
    }
}

fn worker(name: String, generation: u64, conn_str: String, rx: Receiver<Cmd>) {
    let opts = ConnectionOptions { login_timeout_sec: Some(LOGIN_TIMEOUT), ..Default::default() };
    let conn = odbc_api::environment().and_then(|env| env.connect_with_connection_string(&conn_str, opts));
    drop(conn_str);
    let conn = match conn {
        Ok(c) => c,
        Err(e) => {
            // Connessione fallita: tutti i lavori in coda finiscono con l'errore.
            let msg = scrub_secrets(&e.to_string());
            let mut w = lock(&WORKERS);
            if w.get(&name).is_some_and(|w| w.generation == generation) {
                w.remove(&name);
            }
            drop(w);
            while let Ok(cmd) = rx.try_recv() {
                match cmd {
                    Cmd::Run { job, .. } => {
                        emit(job, Ev::Error { stmt: 0, message: msg.clone() });
                        emit(job, Ev::Finished { cancelled: false });
                    }
                    Cmd::Catalog => catalog::finish(&name, Err(msg.clone())),
                    Cmd::Close => {}
                }
            }
            return;
        }
    };
    let mut announced = false;
    while let Ok(cmd) = rx.recv() {
        let (job, stmts, limits, cancel) = match cmd {
            Cmd::Run { job, stmts, limits, cancel } => (job, stmts, limits, cancel),
            Cmd::Catalog => {
                catalog::finish(&name, catalog::load_odbc(&conn));
                continue;
            }
            Cmd::Close => break,
        };
        if !announced {
            announced = true;
            emit(job, Ev::Connected(conn.database_management_system_name().unwrap_or_default()));
        }
        let mut cancelled = false;
        for (i, sql) in stmts.iter().enumerate() {
            if cancel.load(Ordering::Relaxed) {
                cancelled = true;
                break;
            }
            if let Err(e) = run_statement(&conn, job, i, sql, limits, &cancel) {
                emit(job, Ev::Error { stmt: i, message: scrub_secrets(&e.to_string()) });
                break;
            }
        }
        emit(job, Ev::Finished { cancelled: cancelled || cancel.load(Ordering::Relaxed) });
    }
    let mut w = lock(&WORKERS);
    if w.get(&name).is_some_and(|w| w.generation == generation) {
        w.remove(&name);
    }
}

fn run_statement(conn: &odbc_api::Connection<'_>, job: u64, i: usize, sql: &str, limits: Limits, cancel: &AtomicBool) -> Result<(), odbc_api::Error> {
    let t0 = Instant::now();
    let mut stmt = conn.preallocate()?;
    if limits.timeout > 0 {
        // Non tutti i driver lo rispettano (SQLite, MariaDB): l'errore non è fatale.
        let _ = stmt.set_query_timeout_sec(limits.timeout as usize);
    }
    let read = match stmt.execute(sql, ())? {
        Some(cursor) => Some(read_cursor(cursor, job, i, limits, cancel)?),
        None => None,
    };
    let (rows, truncated) = match read {
        Some((n, t)) => (Some(n), t),
        None => (None, false),
    };
    let affected = if rows.is_none() { stmt.row_count().ok().flatten().map(|n| n as u64) } else { None };
    emit(job, Ev::Done { stmt: i, rows, affected, truncated, elapsed_ms: t0.elapsed().as_millis() });
    Ok(())
}

/// Legge il risultato a blocchi come testo UTF-16 (il driver converte numeri e date), fino al
/// limite di righe. Restituisce (righe lette, ce n'erano altre).
fn read_cursor(mut cursor: impl Cursor, job: u64, i: usize, limits: Limits, cancel: &AtomicBool) -> Result<(usize, bool), odbc_api::Error> {
    let n = cursor.num_result_cols()?.max(0) as u16;
    let mut columns = Vec::with_capacity(n as usize);
    let mut lens = Vec::with_capacity(n as usize);
    for c in 1..=n {
        let name = cursor.col_name(c)?;
        let dt = cursor.col_data_type(c)?;
        let (type_name, class) = type_label(dt);
        let display = cursor.col_display_size(c)?.map(|v| v.get());
        lens.push(buffer_len(class, display, limits.max_cell));
        columns.push(Column { name, type_name, class });
    }
    emit(job, Ev::Columns { stmt: i, columns });
    if n == 0 {
        return Ok((0, false));
    }
    let per_row: usize = lens.iter().map(|l| (l + 1) * 2 + 8).sum();
    let batch = (BATCH_BYTES / per_row.max(1)).clamp(1, BATCH_ROWS).min(limits.row_limit.max(1));
    let buffer = ColumnarBuffer::<WCharColumn>::new(lens.iter().enumerate().map(|(k, &l)| ((k + 1) as u16, TextColumn::new(batch, l))).collect());
    let mut block = cursor.bind_buffer(buffer)?;
    let mut total = 0usize;
    let mut truncated = false;
    while let Some(b) = block.fetch()? {
        let take = b.num_rows().min(limits.row_limit - total);
        let mut rows: Vec<Row> = Vec::with_capacity(take);
        for r in 0..take {
            let row: Vec<Option<Box<str>>> = (0..n as usize)
                .map(|c| {
                    b.column(c).get(r).map(|u| {
                        let mut s = String::from_utf16_lossy(u);
                        if u.len() >= lens[c] {
                            s.push('…');
                        }
                        s.into_boxed_str()
                    })
                })
                .collect();
            rows.push(row.into_boxed_slice());
        }
        total += take;
        if !rows.is_empty() {
            emit(job, Ev::Rows { stmt: i, rows });
        }
        if take < b.num_rows() {
            truncated = true;
            break;
        }
        if total >= limits.row_limit {
            // Al limite: c'è almeno un'altra riga?
            truncated = block.fetch()?.is_some_and(|b| b.num_rows() > 0);
            break;
        }
        if cancel.load(Ordering::Relaxed) {
            break;
        }
    }
    Ok((total, truncated))
}

/// Caratteri del buffer di una colonna: la larghezza di visualizzazione dichiarata dal driver
/// (con un margine), mai oltre `max_cell`; senza dichiarazione `max_cell` per il testo.
fn buffer_len(class: ColClass, display: Option<usize>, max_cell: usize) -> usize {
    let fallback = match class {
        ColClass::Text | ColClass::Binary => max_cell,
        _ => 64,
    };
    display.map_or(fallback, |d| d.saturating_add(4)).clamp(1, max_cell)
}

/// Tipo SQL abbreviato e classe di rappresentazione per la griglia.
pub fn type_label(dt: DataType) -> (String, ColClass) {
    let len = |l: Option<std::num::NonZeroUsize>| l.map_or("max".to_string(), |v| v.to_string());
    match dt {
        DataType::Integer => ("int".into(), ColClass::Int),
        DataType::SmallInt => ("smallint".into(), ColClass::Int),
        DataType::TinyInt => ("tinyint".into(), ColClass::Int),
        DataType::BigInt => ("bigint".into(), ColClass::Int),
        DataType::Decimal { precision, scale } => (format!("decimal({precision},{scale})"), ColClass::Decimal),
        DataType::Numeric { precision, scale } => (format!("numeric({precision},{scale})"), ColClass::Decimal),
        DataType::Float { .. } => ("float".into(), ColClass::Float),
        DataType::Real => ("real".into(), ColClass::Float),
        DataType::Double => ("double".into(), ColClass::Float),
        DataType::Date => ("date".into(), ColClass::DateTime),
        DataType::Time { .. } => ("time".into(), ColClass::DateTime),
        DataType::Timestamp { .. } => ("timestamp".into(), ColClass::DateTime),
        DataType::Bit => ("bit".into(), ColClass::Bool),
        DataType::Char { length } => (format!("char({})", len(length)), ColClass::Text),
        DataType::WChar { length } => (format!("nchar({})", len(length)), ColClass::Text),
        DataType::Varchar { length } => (format!("varchar({})", len(length)), ColClass::Text),
        DataType::WVarchar { length } => (format!("nvarchar({})", len(length)), ColClass::Text),
        DataType::LongVarchar { .. } => ("text".into(), ColClass::Text),
        DataType::WLongVarchar { .. } => ("ntext".into(), ColClass::Text),
        DataType::Binary { length } => (format!("binary({})", len(length)), ColClass::Binary),
        DataType::Varbinary { length } => (format!("varbinary({})", len(length)), ColClass::Binary),
        DataType::LongVarbinary { .. } => ("blob".into(), ColClass::Binary),
        DataType::Other { data_type, .. } => (format!("tipo {}", data_type.0), ColClass::Text),
        DataType::Unknown => ("?".into(), ColClass::Text),
    }
}

/// Nomi dei driver ODBC installati (a 64 bit come l'app), in ordine alfabetico.
pub fn drivers() -> Result<Vec<String>, String> {
    let env = odbc_api::environment().map_err(|e| e.to_string())?;
    let mut v: Vec<String> = env.drivers().map_err(|e| e.to_string())?.into_iter().map(|d| d.description).collect();
    v.sort_by_key(|d| d.to_lowercase());
    Ok(v)
}

/// Esiti delle prove di connessione: nome della connessione e nome del DBMS o errore.
/// Nome della connessione provata ed esito.
pub type TestResult = (String, Result<String, String>);

static TESTS: LazyLock<Mutex<Vec<TestResult>>> = LazyLock::new(|| Mutex::new(Vec::new()));

/// Prova la connessione `name` con la stringa `conn_str` in un thread (il login può durare fino
/// al timeout): l'esito arriva con `Wake::Sql` e si prende con [`take_tests`]. La stringa (che
/// può contenere la password) vive solo nel thread.
pub fn test_connection(name: &str, conn_str: String) {
    let name = name.to_string();
    let spawned = std::thread::Builder::new().name("sql-test".into()).stack_size(STACK).spawn(move || {
        let res = try_connect(&conn_str);
        drop(conn_str);
        lock(&TESTS).push((name, res));
        if let Some(w) = WAKER.get() {
            w.wake(Wake::Sql);
        }
    });
    if let Err(e) = spawned {
        lock(&TESTS).push((String::new(), Err(e.to_string())));
    }
}

/// Esiti arrivati delle prove di connessione.
pub fn take_tests() -> Vec<TestResult> {
    std::mem::take(&mut *lock(&TESTS))
}

/// Connessione di prova (bloccante): nome del DBMS o errore ripulito delle password.
fn try_connect(conn_str: &str) -> Result<String, String> {
    if let Some(path) = crate::entity::sql_catalog::sqlite_path(conn_str) {
        return sqlite::try_open(std::path::Path::new(path));
    }
    let opts = ConnectionOptions { login_timeout_sec: Some(LOGIN_TIMEOUT), ..Default::default() };
    let env = odbc_api::environment().map_err(|e| scrub_secrets(&e.to_string()))?;
    let conn = env.connect_with_connection_string(conn_str, opts).map_err(|e| scrub_secrets(&e.to_string()))?;
    Ok(conn.database_management_system_name().unwrap_or_default())
}

/// Chiave della password di una connessione nella Gestione credenziali.
pub fn secret_key(name: &str) -> String {
    format!("spritzer:sql:{}", name.trim())
}

// ---------- connessione ricordata per file ----------

fn files_path() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("APPDATA")?).join("spritzer").join("sql-files.json"))
}

fn file_key(path: &Path) -> String {
    path.to_string_lossy().to_lowercase()
}

/// Connessione scelta l'ultima volta per il file `path`.
pub fn remembered(path: &Path) -> Option<String> {
    let text = std::fs::read_to_string(files_path()?).ok()?;
    let map: HashMap<String, String> = serde_json::from_str(&text).ok()?;
    map.get(&file_key(path)).cloned()
}

/// Ricorda la connessione `name` per il file `path` (file piccolo, scritto solo quando cambia).
pub fn remember(path: &Path, name: &str) {
    let Some(p) = files_path() else { return };
    let mut map: HashMap<String, String> = std::fs::read_to_string(&p).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
    if map.get(&file_key(path)).map(String::as_str) == Some(name) {
        return;
    }
    map.insert(file_key(path), name.to_string());
    if let (Some(dir), Ok(text)) = (p.parent(), serde_json::to_string_pretty(&map)) {
        let _ = std::fs::create_dir_all(dir);
        let _ = std::fs::write(&p, text);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::sql::{Auth, SqlConnection};

    #[test]
    fn cli_lines_and_launchables() {
        let cfg = SqlConfig {
            connections: vec![
                SqlConnection {
                    name: "vendite".into(),
                    driver: "ODBC Driver 18 for SQL Server".into(),
                    server: "db.lan".into(),
                    database: "Vendite 2026".into(),
                    auth: Auth::Integrated,
                    group: "Prod".into(),
                    ..Default::default()
                },
                SqlConnection { name: "locale".into(), dsn: "x".into(), cli: "duckdb C:\\dati\\a.duckdb".into(), ..Default::default() },
                SqlConnection { name: "spark".into(), driver: "Simba Spark ODBC Driver".into(), ..Default::default() },
            ],
            ..Default::default()
        };
        assert_eq!(cli_command(&cfg, "vendite"), "sqlcmd -S db.lan -d \"Vendite 2026\" -E");
        assert_eq!(cli_command(&cfg, "locale"), "duckdb C:\\dati\\a.duckdb");
        assert_eq!(cli_command(&cfg, "spark"), "");
        assert_eq!(cli_command(&cfg, "assente"), "");
        let v = launchables(&cfg);
        let got: Vec<(&str, &str)> = v.iter().map(|l| (l.label.as_str(), l.note.as_str())).collect();
        assert_eq!(got, [("vendite", "Prod"), ("locale", "")]);
        assert!(v.iter().all(|l| l.group == Group::Sql && l.icon == Icon::Database));
    }

    #[test]
    fn type_labels_and_buffers() {
        use std::num::NonZeroUsize;
        assert_eq!(type_label(DataType::Decimal { precision: 12, scale: 2 }), ("decimal(12,2)".into(), ColClass::Decimal));
        assert_eq!(type_label(DataType::WVarchar { length: NonZeroUsize::new(80) }), ("nvarchar(80)".into(), ColClass::Text));
        assert_eq!(type_label(DataType::Varchar { length: None }).0, "varchar(max)");
        assert_eq!(type_label(DataType::BigInt).1, ColClass::Int);
        assert_eq!(buffer_len(ColClass::Text, None, 4096), 4096);
        assert_eq!(buffer_len(ColClass::Text, Some(80), 4096), 84);
        assert_eq!(buffer_len(ColClass::Text, Some(1 << 30), 4096), 4096);
        assert_eq!(buffer_len(ColClass::Int, None, 4096), 64);
    }

    /// ODBC reale: il driver manager di Windows elenca almeno il driver «SQL Server» di sistema.
    #[cfg(windows)]
    #[test]
    fn lists_installed_odbc_drivers() {
        let d = drivers().expect("SQLDrivers");
        assert!(d.iter().any(|n| n == "SQL Server"), "{d:?}");
    }

    fn wait(job: u64) -> Vec<Ev> {
        let t0 = Instant::now();
        let mut all = Vec::new();
        while t0.elapsed().as_secs() < 60 {
            let evs = take(job);
            let done = evs.iter().any(|e| matches!(e, Ev::Finished { .. }));
            all.extend(evs);
            if done {
                return all;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        panic!("lavoro {job} non finito: {all:?}");
    }

    /// ODBC reale, percorso d'errore: connessione rifiutata (nessun server sulla porta 1); la
    /// password non compare nel messaggio e il thread si toglie dal registro.
    #[cfg(windows)]
    #[test]
    fn failed_connection_reports_scrubbed_error() {
        let cs = format!("Driver={{SQL Server}};Server=127.0.0.1,1;UID=u;{}", crate::entity::sql::password_attr("Segreta;1"));
        let limits = Limits { row_limit: 10, timeout: 5, max_cell: 100 };
        let job = run("test-rifiutata", Some(cs), vec!["select 1".into()], limits).unwrap();
        let evs = wait(job);
        let Some(Ev::Error { message, .. }) = evs.iter().find(|e| matches!(e, Ev::Error { .. })) else { panic!("{evs:?}") };
        assert!(!message.contains("Segreta"), "{message}");
        assert!(!is_open("test-rifiutata"));
        assert!(run("test-rifiutata", None, vec![], limits).is_err());
    }

    /// ODBC reale, percorso completo (righe, NULL, limite, righe toccate) con il driver di testo
    /// di Access se installato (Office a 64 bit): un CSV in una cartella temporanea.
    #[cfg(windows)]
    #[test]
    fn query_csv_with_text_driver_if_installed() {
        let Some(driver) = drivers().unwrap_or_default().into_iter().find(|d| d.starts_with("Microsoft Access Text Driver")) else {
            eprintln!("driver di testo non installato: test saltato");
            return;
        };
        let dir = std::env::temp_dir().join(format!("spritzer-sql-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("dati.csv"), "id,nome\n1,uno\n2,\n3,tre\n").unwrap();
        let cs = format!("Driver={{{driver}}};DBQ={};Extensions=csv", dir.display());
        let limits = Limits { row_limit: 2, timeout: 0, max_cell: 100 };
        let job = run("test-csv", Some(cs), vec!["SELECT id, nome FROM dati.csv ORDER BY id".into()], limits).unwrap();
        let evs = wait(job);
        close("test-csv");
        let _ = std::fs::remove_dir_all(&dir);
        assert!(matches!(evs.first(), Some(Ev::Connected(_))), "{evs:?}");
        let Some(Ev::Columns { columns, .. }) = evs.iter().find(|e| matches!(e, Ev::Columns { .. })) else { panic!("{evs:?}") };
        assert_eq!(columns.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), ["id", "nome"]);
        let rows: Vec<&Row> = evs.iter().filter_map(|e| if let Ev::Rows { rows, .. } = e { Some(rows) } else { None }).flatten().collect();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0][1].as_deref(), Some("uno"));
        assert_eq!(rows[1][1], None);
        assert!(evs.iter().any(|e| matches!(e, Ev::Done { rows: Some(2), truncated: true, .. })), "{evs:?}");
    }
}
