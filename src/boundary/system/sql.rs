//! SQL: esecuzione delle query via ODBC, driver installati, connessione ricordata per file e
//! «Apri nel terminale» (CLI del motore in una ConPTY).
//! Il modello (connessioni, profili, stringa di connessione, divisione delle istruzioni,
//! risultati) è in src/entity/sql.rs.
//!
//! ODBC è portabile (driver manager di Windows, unixODBC/iODBC altrove): per questo il modulo sta
//! in `boundary/system` e non in `platform`. Un **thread per connessione aperta** possiede la
//! connessione e riceve i comandi da una coda; i risultati arrivano a blocchi in una coda per
//! lavoro, e la UI viene svegliata con `Wake::Sql` e li prende con [`take`]. Nessun thread
//! finché non si apre una connessione.
//!
//! Annullamento: `SQLCancel` sull'istruzione in corso da un altro thread (l'handle sta in un
//! registro protetto); se il driver non torna entro [`CANCEL_GRACE`] la connessione si abbandona e
//! la prossima esecuzione ne apre una nuova. Un result set oltre il limite di righe dell'ultima
//! istruzione resta aperto per «carica altre righe» ([`more`]).

use crate::control::input::{Wake, Waker};
use crate::entity::sql::{ColClass, Column, DriverSource, SqlConfig, elapsed_label, parse_winget_versions, scrub_secrets, valid_version, winget_args, winget_versions_args};
use odbc_api::buffers::{ColumnarBuffer, TextColumn, WCharColumn};
use odbc_api::handles::{AnyHandle, Diagnostics, Record, SqlResult, SqlText, Statement, slice_to_utf8};
use odbc_api::sys::{HStmt, Handle, HandleType, SQLFreeHandle};
use odbc_api::{BlockCursor, ConnectionOptions, Cursor, CursorImpl, DataType, ResultSetMetadata};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, LazyLock, Mutex, OnceLock};
use std::time::Instant;

/// Catalogo (schemi, tabelle, colonne) delle connessioni, letto dal thread della connessione.
#[path = "sql_catalog.rs"]
pub mod catalog;
/// Analisi delle sessioni server (Session Browser stile Toad) su connessione dedicata.
#[path = "sql_sessions.rs"]
pub mod sessions;
/// SQLite incorporato (feature `sqlite`): stesso modello di thread e risultati di ODBC.
#[path = "sql_sqlite.rs"]
mod sqlite;
/// Traccia delle connessioni (scheda «Traccia» e file di log).
#[path = "sql_trace.rs"]
pub mod trace;

/// Oracle con il driver in Rust compilato dentro l'eseguibile (feature `oracle`).
#[path = "sql_oracle_native.rs"]
mod oracle_native;

/// Esecuzione sincrona di uno script fuori dall'app (CLI e server MCP), sugli stessi thread.
#[path = "sql_exec.rs"]
pub mod exec;

fn spritzer_sql_exe() -> String {
    std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.join("spritzer-sql.exe"))).map_or_else(|| "spritzer-sql.exe".to_string(), |p| p.display().to_string())
}

/// Testo fra doppi apici per PowerShell (backtick, doppi apici e `$` protetti con backtick).
fn ps_double(s: &str) -> String {
    format!("\"{}\"", s.replace('`', "``").replace('"', "`\"").replace('$', "`$"))
}

/// Testo fra apici singoli per PowerShell (un apice si raddoppia).
fn ps_single(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

/// Comando `spritzer-sql` per la connessione `name`, pronto da incollare in PowerShell: il call
/// operator `&` serve per eseguire un percorso tra apici; `spritzer-sql.exe` sta accanto
/// all'eseguibile dell'app (senza percorso se non si trova).
pub fn spritzer_cli_command(name: &str) -> String {
    format!("& {} --connection {} --query \"SELECT 1\"", ps_double(&spritzer_sql_exe()), ps_double(name))
}

/// Script PowerShell fra apici singoli (per stare in `-Command "..."`) che esegue il comando
/// `spritzer-sql` della connessione: lo usa «Apri nel terminale» dentro una shell con `-NoExit`.
pub fn spritzer_cli_script(name: &str) -> String {
    format!("& {} --connection {} --query 'SELECT 1'", ps_single(&spritzer_sql_exe()), ps_single(name))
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
    /// Istruzioni per blocco (0 = tutte insieme).
    pub batch: usize,
    /// Pausa fra i blocchi in millisecondi.
    pub pause_ms: u32,
    /// Modalità di conferma: `true` = autocommit, `false` = transazione con Commit.
    pub autocommit: bool,
    /// In modalità Commit, conferma o annulla la transazione a ogni blocco.
    pub batch_commit: bool,
}

impl Limits {
    pub fn from_config(c: &SqlConfig) -> Limits {
        Limits {
            row_limit: c.row_limit.max(1) as usize,
            timeout: c.timeout,
            max_cell: c.max_cell.clamp(16, 1 << 20) as usize,
            batch: c.batch_size as usize,
            pause_ms: c.batch_pause_ms,
            autocommit: c.autocommit,
            batch_commit: c.batch_commit,
        }
    }
}

/// Cosa arriva dal thread di una connessione per un lavoro.
#[derive(Clone, Debug, PartialEq)]
pub enum Ev {
    /// Connessione aperta (al primo lavoro): nome del DBMS secondo il driver.
    Connected(String),
    /// L'istruzione `stmt` restituisce un (nuovo) result set con queste colonne: una scheda.
    Columns { stmt: usize, columns: Vec<Column> },
    /// Un blocco di righe dell'ultimo result set dell'istruzione `stmt`.
    Rows { stmt: usize, rows: Vec<Row> },
    /// Fine della lettura dell'ultimo result set di `stmt`: righe lette in questo giro, oltre il
    /// limite, `more` = il cursore resta aperto e [`more`] può leggere altre righe.
    SetEnd { stmt: usize, rows: usize, truncated: bool, more: bool },
    /// Messaggio informativo del server (`PRINT`, `RAISE NOTICE`, avvisi del driver).
    Info { stmt: usize, text: String },
    /// Inizio del blocco `index` di `total` (script diviso in blocchi).
    Batch { index: usize, total: usize },
    /// Esito di Commit o Rollback (`error` = messaggio, altrimenti riuscito).
    Tx { commit: bool, error: Option<String> },
    /// Istruzione finita: righe lette (se aveva risultati), righe toccate (se il driver lo
    /// sa), oltre il limite di righe, durata.
    Done { stmt: usize, rows: Option<usize>, affected: Option<u64>, truncated: bool, elapsed_ms: u128 },
    /// Errore dell'istruzione `stmt` (le successive non si eseguono), già ripulito delle password.
    Error { stmt: usize, message: String },
    /// Il driver non ha interrotto la query entro `secs` secondi ([`CANCEL_GRACE`]): la connessione è
    /// stata abbandonata (si chiude quando il driver torna) e alla prossima esecuzione se ne apre una nuova.
    Abandoned { secs: u64 },
    /// Fine del lavoro (`cancelled` = interrotto con [`cancel`]).
    Finished { cancelled: bool },
}

enum Cmd {
    Run { job: u64, stmts: Vec<String>, limits: Limits, cancel: Arc<AtomicBool> },
    /// Altre righe del risultato lasciato aperto dal lavoro `job`.
    More { job: u64, limits: Limits, cancel: Arc<AtomicBool> },
    /// Conferma la transazione aperta della connessione.
    Commit { job: u64 },
    /// Annulla la transazione aperta della connessione.
    Rollback { job: u64 },
    /// Nomi degli schemi per l'explorer (esito in [`catalog::finish`]).
    Catalog,
    /// Un ramo del catalogo: pagina di una cartella, colonne, nomi per il completamento,
    /// definizione ([`catalog::finish_branch`]).
    Branch(crate::entity::sql_catalog::Branch),
    Close,
}

struct Worker {
    /// Generazione: un thread finito toglie dal registro solo sé stesso.
    generation: u64,
    tx: Sender<Cmd>,
    /// Attesa dopo «Annulla» prima di abbandonare la connessione.
    grace: std::time::Duration,
}

/// Attesa dopo `SQLCancel` prima di abbandonare la connessione.
const CANCEL_GRACE: std::time::Duration = std::time::Duration::from_secs(5);
/// La stessa attesa con il driver Oracle in Rust, che non sa annullare: basta il tempo di finire il
/// blocco di righe in arrivo, aspettare di più non serve.
const ORACLE_GRACE: std::time::Duration = std::time::Duration::from_secs(2);

static NEXT: AtomicU64 = AtomicU64::new(1);
static WORKERS: LazyLock<Mutex<HashMap<String, Worker>>> = LazyLock::new(|| Mutex::new(HashMap::new()));
static EVENTS: LazyLock<Mutex<HashMap<u64, Vec<Ev>>>> = LazyLock::new(|| Mutex::new(HashMap::new()));
static CANCELS: LazyLock<Mutex<HashMap<u64, Arc<AtomicBool>>>> = LazyLock::new(|| Mutex::new(HashMap::new()));
/// Lavori di cui nessuno leggerà più i risultati (file chiuso): i loro eventi si scartano.
static FORGOTTEN: LazyLock<Mutex<HashSet<u64>>> = LazyLock::new(|| Mutex::new(HashSet::new()));
/// Lavori accodati o in corso: connessione e generazione del thread che li esegue.
static ACTIVE: LazyLock<Mutex<HashMap<u64, (String, u64)>>> = LazyLock::new(|| Mutex::new(HashMap::new()));
/// Istruzione in esecuzione per lavoro, per `SQLCancel` da un altro thread: un posto per
/// istruzione con l'handle (puntatore come intero). Il thread di lavoro svuota il posto sotto il
/// suo lucchetto prima di liberare l'handle, quindi chi annulla non usa mai un handle liberato; un
/// `SQLCancel` che si blocca nel driver blocca solo quel posto, non le altre connessioni.
/// Apertura e chiusura delle connessioni ODBC una alla volta in tutto il processo: alcuni driver
/// (il driver di testo di Access) vanno in crash se una connessione si chiude in un thread mentre
/// un'altra si apre. Non serializza le query, solo login e disconnessione.
static LIFECYCLE: Mutex<()> = Mutex::new(());
static RUNNING: LazyLock<Mutex<HashMap<u64, Slot>>> = LazyLock::new(|| Mutex::new(HashMap::new()));

/// Posto dell'handle di un'istruzione (`None` = già liberato).
type Slot = Arc<Mutex<Option<usize>>>;
static WAKER: OnceLock<Waker> = OnceLock::new();

/// Da chiamare una volta all'avvio: chi svegliare quando arrivano risultati.
pub fn init(waker: Waker) {
    let _ = WAKER.set(waker);
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Virgola decimale nei testi (interfaccia in italiano).
fn comma() -> bool {
    crate::entity::i18n::lang() == crate::entity::i18n::Lang::It
}

/// Quando è partito ogni lavoro (per la durata nella traccia).
static STARTED: LazyLock<Mutex<HashMap<u64, Instant>>> = LazyLock::new(|| Mutex::new(HashMap::new()));

/// Connessione del lavoro `job` (vuoto se non è più attivo).
fn job_conn(job: u64) -> String {
    lock(&ACTIVE).get(&job).map(|(n, _)| n.clone()).unwrap_or_default()
}

/// Voce della traccia per gli eventi che contano di un lavoro: fine di un'istruzione, errori,
/// abbandono, fine del lavoro.
fn trace_ev(job: u64, ev: &Ev) {
    use crate::entity::i18n::fill;
    use crate::entity::sql_trace::count;
    match ev {
        Ev::Done { stmt, rows, affected, elapsed_ms, .. } => {
            let what = match (rows, affected) {
                (Some(n), _) => fill("{} righe", &[&count(*n)]),
                (None, Some(n)) => fill("{} righe toccate", &[&count(*n as usize)]),
                (None, None) => crate::entity::i18n::tr("eseguita").to_string(),
            };
            let text = fill("query {}, istruzione {}: {}", &[&job.to_string(), &(stmt + 1).to_string(), &what]);
            trace::timed(&job_conn(job), &text, std::time::Duration::from_millis(*elapsed_ms as u64));
        }
        Ev::Error { stmt, message } => {
            let text = fill("query {}, istruzione {}: {}", &[&job.to_string(), &(stmt + 1).to_string(), message]);
            trace::error(&job_conn(job), &text, None);
        }
        Ev::Finished { cancelled } => {
            let t = lock(&STARTED).remove(&job).map(|t| t.elapsed()).unwrap_or_default();
            let text = if *cancelled { fill("query {} annullata", &[&job.to_string()]) } else { fill("query {} finita", &[&job.to_string()]) };
            trace::timed(&job_conn(job), &text, t);
        }
        _ => {}
    }
}

/// Accoda un evento del lavoro `job`; sveglia la UI se la coda era vuota.
fn emit(job: u64, ev: Ev) {
    trace_ev(job, &ev);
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

/// Fine di un lavoro: `Finished` e tolto dai lavori attivi.
fn finish(job: u64, cancelled: bool) {
    emit(job, Ev::Finished { cancelled });
    lock(&ACTIVE).remove(&job);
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
    let n = stmts.len();
    send(&mut workers, name, job, Cmd::Run { job, stmts, limits, cancel: cancel.clone() }, cancel)?;
    drop(workers);
    lock(&STARTED).insert(job, Instant::now());
    let text = if n == 1 { crate::entity::i18n::fill("query {} iniziata", &[&job.to_string()]) } else { crate::entity::i18n::fill("query {} iniziata ({} istruzioni)", &[&job.to_string(), &n.to_string()]) };
    trace::note(name, &text);
    Ok(job)
}

/// Apre in anticipo la connessione `name` con la stringa `connect` (password compresa) se non è
/// già aperta: il login avviene prima della prima query (Oracle, password già salvata).
pub fn preconnect(name: &str, connect: String) -> Result<(), String> {
    let mut workers = lock(&WORKERS);
    if workers.contains_key(name) {
        return Ok(());
    }
    trace::note(name, crate::entity::i18n::tr("apertura in anticipo (password salvata)"));
    ensure_worker(&mut workers, name, Some(connect))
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
    trace::note(name, &crate::entity::i18n::fill("avvio del thread della connessione: {}", &[&crate::entity::sql_trace::endpoint(&cs)]));
    let (body, grace) = worker_body(name, generation, cs, rx);
    std::thread::Builder::new().name(format!("sql-{name}")).stack_size(STACK).spawn(body).map_err(|e| e.to_string())?;
    workers.insert(name.to_string(), Worker { generation, tx, grace });
    Ok(())
}

/// Corpo del thread di una connessione secondo la stringa `cs` (password compresa): SQLite
/// incorporato (`sqlite:percorso`), Oracle con il driver in Rust o ODBC; e l'attesa dopo «Annulla»
/// prima di abbandonarla. Il corpo esegue i comandi di `rx` finché arriva `Cmd::Close` o il canale
/// si chiude.
fn worker_body(name: &str, generation: u64, cs: String, rx: Receiver<Cmd>) -> (Box<dyn FnOnce() + Send>, std::time::Duration) {
    let owned = name.to_string();
    let native = oracle_native::is_oracle(&cs);
    let grace = if native { ORACLE_GRACE } else { CANCEL_GRACE };
    let body: Box<dyn FnOnce() + Send> = match crate::entity::sql_catalog::sqlite_path(&cs).map(PathBuf::from) {
        Some(path) => Box::new(move || sqlite::worker(owned, generation, path, rx)),
        None if native => Box::new(move || oracle_native::worker(owned, generation, cs, rx)),
        None => Box::new(move || worker(owned, generation, cs, rx)),
    };
    (body, grace)
}

/// Accoda `cmd` (del lavoro `job`) al thread della connessione `name`, già nel registro.
fn send(workers: &mut HashMap<String, Worker>, name: &str, job: u64, cmd: Cmd, cancel: Arc<AtomicBool>) -> Result<(), String> {
    let Some(w) = workers.get(name) else { return Err("connessione non aperta".into()) };
    lock(&CANCELS).insert(job, cancel);
    lock(&ACTIVE).insert(job, (name.to_string(), w.generation));
    if w.tx.send(cmd).is_err() {
        workers.remove(name);
        lock(&CANCELS).remove(&job);
        lock(&ACTIVE).remove(&job);
        return Err("la connessione si è chiusa".into());
    }
    Ok(())
}

/// Legge altre righe (fino al limite) del risultato che il lavoro `job` ha lasciato aperto
/// (`Ev::SetEnd { more: true }`). Gli eventi arrivano di nuovo per `job`, fino a `Finished`.
pub fn more(name: &str, job: u64, limits: Limits) -> Result<(), String> {
    let cancel = Arc::new(AtomicBool::new(false));
    let mut workers = lock(&WORKERS);
    lock(&FORGOTTEN).remove(&job);
    send(&mut workers, name, job, Cmd::More { job, limits, cancel: cancel.clone() }, cancel)?;
    drop(workers);
    lock(&STARTED).insert(job, Instant::now());
    trace::note(name, &crate::entity::i18n::fill("query {}: altre righe", &[&job.to_string()]));
    Ok(())
}

/// Conferma la transazione aperta della connessione `name` (modalità Commit).
pub fn commit(name: &str) -> Result<u64, String> {
    let job = NEXT.fetch_add(1, Ordering::Relaxed);
    let cancel = Arc::new(AtomicBool::new(false));
    let mut workers = lock(&WORKERS);
    send(&mut workers, name, job, Cmd::Commit { job }, cancel)?;
    drop(workers);
    trace::note(name, crate::entity::i18n::tr("commit richiesto"));
    Ok(job)
}

/// Annulla la transazione aperta della connessione `name` (modalità Commit).
pub fn rollback(name: &str) -> Result<u64, String> {
    let job = NEXT.fetch_add(1, Ordering::Relaxed);
    let cancel = Arc::new(AtomicBool::new(false));
    let mut workers = lock(&WORKERS);
    send(&mut workers, name, job, Cmd::Rollback { job }, cancel)?;
    drop(workers);
    trace::note(name, crate::entity::i18n::tr("rollback richiesto"));
    Ok(job)
}

/// Pausa fra due blocchi, interrompibile con Annulla.
fn pause_between_blocks(cancel: &AtomicBool, ms: u32) {
    let mut left = ms;
    while left > 0 && !cancel.load(Ordering::Relaxed) {
        let step = left.min(50);
        std::thread::sleep(std::time::Duration::from_millis(u64::from(step)));
        left -= step;
    }
}

/// Eventi arrivati per il lavoro `job` (svuota la coda).
pub fn take(job: u64) -> Vec<Ev> {
    let evs = lock(&EVENTS).remove(&job).unwrap_or_default();
    if evs.iter().any(|e| matches!(e, Ev::Finished { .. })) {
        lock(&CANCELS).remove(&job);
    }
    evs
}

/// Annulla il lavoro `job`: niente più blocchi di righe né istruzioni, e `SQLCancel` sull'istruzione
/// in corso (da questo thread: ODBC lo permette). Se il driver non lo rispetta entro
/// [`CANCEL_GRACE`], la connessione si abbandona: il lavoro finisce subito con `Ev::Abandoned` e
/// la prossima esecuzione apre una connessione nuova.
pub fn cancel(job: u64) {
    let Some(flag) = lock(&CANCELS).get(&job).cloned() else { return };
    let first = !flag.swap(true, Ordering::Relaxed);
    if first {
        trace::note(&job_conn(job), &crate::entity::i18n::fill("annulla la query {}", &[&job.to_string()]));
    }
    // `SQLCancel` in un thread a parte: alcuni driver (es. il driver di testo di Access) la
    // fanno aspettare finché l'istruzione non finisce, e la UI non deve bloccarsi.
    if let Some(slot) = lock(&RUNNING).get(&job).cloned() {
        let _ = std::thread::Builder::new().name("sql-cancel".into()).stack_size(64 << 10).spawn(move || {
            let h = slot.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(h) = *h {
                // Sicuro: l'handle è vivo finché sta nel posto, e il lucchetto del posto è tenuto.
                unsafe {
                    let _ = odbc_api::sys::SQLCancel(HStmt(h as *mut std::ffi::c_void));
                }
            }
        });
    }
    if first {
        let _ = std::thread::Builder::new().name("sql-watchdog".into()).stack_size(64 << 10).spawn(move || watchdog(job));
    }
}

/// Aspetta che il lavoro annullato finisca; oltre [`CANCEL_GRACE`] abbandona la connessione.
fn watchdog(job: u64) {
    let t0 = Instant::now();
    let name = job_conn(job);
    let grace = lock(&WORKERS).get(&name).map_or(CANCEL_GRACE, |w| w.grace);
    while t0.elapsed() < grace {
        if !lock(&ACTIVE).contains_key(&job) {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    let Some((name, generation)) = lock(&ACTIVE).remove(&job) else { return };
    {
        // Il thread resta bloccato nel driver: lo si toglie dal registro (il canale si chiude e,
        // quando il driver torna, il thread finisce e chiude la connessione).
        let mut w = lock(&WORKERS);
        if w.get(&name).is_some_and(|w| w.generation == generation) {
            w.remove(&name);
        }
    }
    trace::error(&name, &crate::entity::i18n::fill("query {}: il driver non ha interrotto la query, connessione abbandonata", &[&job.to_string()]), Some(t0.elapsed()));
    emit(job, Ev::Abandoned { secs: grace.as_secs() });
    emit(job, Ev::Finished { cancelled: true });
    // Gli eventi che il thread manderà ancora per questo lavoro si scartano.
    lock(&FORGOTTEN).insert(job);
}

/// Nessuno leggerà più i risultati di `job` (file chiuso): si ferma e i suoi eventi si scartano.
pub fn forget(job: u64) {
    cancel(job);
    lock(&FORGOTTEN).insert(job);
    lock(&EVENTS).remove(&job);
}

/// Chiude la connessione `name` (il thread finisce dopo il lavoro in corso).
pub fn close(name: &str) {
    catalog::forget_infos(name);
    let w = lock(&WORKERS).remove(name);
    if let Some(w) = w {
        trace::note(name, crate::entity::i18n::tr("chiusura della connessione richiesta"));
        let _ = w.tx.send(Cmd::Close);
    }
}

/// Fine del thread di una connessione: si toglie dal registro (se è ancora lui) e lo scrive nella
/// traccia con quanto è rimasta aperta.
fn worker_end(name: &str, generation: u64, opened: Instant) {
    let mut w = lock(&WORKERS);
    if w.get(name).is_some_and(|w| w.generation == generation) {
        w.remove(name);
    }
    drop(w);
    // Rami del catalogo chiesti e mai letti (thread finito con la coda non vuota).
    catalog::gone(name, generation, crate::entity::i18n::tr("la connessione si è chiusa"));
    trace::timed(name, crate::entity::i18n::tr("connessione chiusa (aperta per)"), opened.elapsed());
}

/// Connessione non riuscita: i lavori in coda finiscono con l'errore e il thread si toglie dal
/// registro (la prossima esecuzione riparte con la password di nuovo). Per tutti i tipi di
/// thread (ODBC, SQLite, Oracle).
fn fail_queued(name: &str, generation: u64, msg: &str, rx: &Receiver<Cmd>) {
    let mut w = lock(&WORKERS);
    if w.get(name).is_some_and(|w| w.generation == generation) {
        w.remove(name);
    }
    drop(w);
    while let Ok(cmd) = rx.try_recv() {
        match cmd {
            Cmd::Run { job, .. } | Cmd::More { job, .. } => {
                emit(job, Ev::Error { stmt: 0, message: msg.to_string() });
                finish(job, false);
            }
            Cmd::Commit { job } => {
                emit(job, Ev::Tx { commit: true, error: Some(msg.to_string()) });
                finish(job, false);
            }
            Cmd::Rollback { job } => {
                emit(job, Ev::Tx { commit: false, error: Some(msg.to_string()) });
                finish(job, false);
            }
            Cmd::Catalog => catalog::finish(name, Err(msg.to_string())),
            Cmd::Branch(b) => catalog::finish_branch(name, &b, Err(msg.to_string())),
            Cmd::Close => {}
        }
    }
}

/// Istruzione ODBC di un lavoro. L'handle è registrato in `RUNNING` (per `SQLCancel` da un altro
/// thread) e si libera sotto lo stesso lucchetto: chi annulla non usa mai un handle già liberato.
/// Va liberata prima della connessione (il thread della connessione la possiede).
struct Stmt {
    h: HStmt,
    job: u64,
    slot: Slot,
}

impl Stmt {
    fn alloc(conn: &odbc_api::Connection<'_>, job: u64, timeout: u32) -> Result<Stmt, odbc_api::Error> {
        let mut pre = conn.preallocate()?;
        if timeout > 0 {
            // Non tutti i driver lo rispettano (SQLite, MariaDB): l'errore non è fatale.
            let _ = pre.set_query_timeout_sec(timeout as usize);
        }
        let h = pre.into_handle().into_sys();
        let slot: Slot = Arc::new(Mutex::new(Some(h.0 as usize)));
        lock(&RUNNING).insert(job, slot.clone());
        Ok(Stmt { h, job, slot })
    }
}

/// Toglie `slot` dal registro per `job` (se è ancora lui).
fn unregister(job: u64, slot: &Slot) {
    let mut r = lock(&RUNNING);
    if r.get(&job).is_some_and(|s| Arc::ptr_eq(s, slot)) {
        r.remove(&job);
    }
}

impl Drop for Stmt {
    fn drop(&mut self) {
        unregister(self.job, &self.slot);
        let mut slot = lock(&self.slot);
        *slot = None;
        // Sicuro: l'handle è nostro e nessuno lo usa più (posto svuotato sotto il suo lucchetto).
        unsafe {
            let _ = SQLFreeHandle(HandleType::Stmt, self.h.as_handle());
        }
    }
}

// Sicuro: `h` è un handle di istruzione valido finché `Stmt` vive.
unsafe impl AnyHandle for Stmt {
    fn as_handle(&self) -> Handle {
        self.h.as_handle()
    }

    fn handle_type(&self) -> HandleType {
        HandleType::Stmt
    }
}

impl Statement for Stmt {
    fn as_sys(&self) -> HStmt {
        self.h
    }

    /// L'handle è nostro: si libera intero alla fine, niente `SQLCloseCursor` a metà.
    fn end_cursor_scope(&mut self) -> SqlResult<()> {
        SqlResult::Success(())
    }
}

/// Cursore a blocchi di un result set (righe in testo UTF-16).
type Block = BlockCursor<CursorImpl<Stmt>, ColumnarBuffer<WCharColumn>>;

/// Result set lasciato aperto oltre il limite di righe, per «carica altre righe».
struct Parked {
    job: u64,
    stmt: usize,
    block: Block,
    /// Righe già lette dal driver ma non ancora consegnate (oltre il limite).
    pending: Vec<Row>,
    lens: Vec<usize>,
    /// Posto dell'handle dell'istruzione, per registrarlo di nuovo in `RUNNING`.
    slot: Slot,
}

impl Parked {
    /// Annullabile durante la lettura di altre righe (il lavoro ha lo stesso numero).
    fn running(&self, on: bool) {
        if on {
            lock(&RUNNING).insert(self.job, self.slot.clone());
        } else {
            unregister(self.job, &self.slot);
        }
    }
}

/// Lettura del catalogo: se non riesce e c'è un risultato lasciato aperto, lo chiude e riprova
/// (SQL Server senza MARS non accetta altro sulla connessione finché il cursore è aperto).
fn unparked<T>(parked: &mut Option<Parked>, read: impl Fn() -> Result<T, String>) -> Result<T, String> {
    read().or_else(|e| if parked.take().is_some() { read() } else { Err(e) })
}

fn worker(name: String, generation: u64, conn_str: String, rx: Receiver<Cmd>) {
    use crate::entity::i18n::fill;
    catalog::bind(generation);
    let opts = ConnectionOptions { login_timeout_sec: Some(LOGIN_TIMEOUT), ..Default::default() };
    let target = crate::entity::sql_trace::endpoint(&conn_str);
    let wait = Instant::now();
    let life = lock(&LIFECYCLE);
    let t0 = Instant::now();
    let conn = odbc_api::environment().and_then(|env| env.connect_with_connection_string(&conn_str, opts));
    let took = t0.elapsed();
    drop(life);
    drop(conn_str);
    let conn = match conn {
        Ok(c) => c,
        Err(e) => {
            // Connessione fallita: tutti i lavori in coda finiscono con l'errore.
            let msg = scrub_secrets(&e.to_string());
            trace::error(&name, &fill("login {}: {}", &[&target, &msg]), Some(took));
            return fail_queued(&name, generation, &msg, &rx);
        }
    };
    let queued = t0.duration_since(wait);
    if queued.as_millis() >= 100 {
        trace::timed(&name, crate::entity::i18n::tr("attesa di altre aperture o chiusure ODBC"), queued);
    }
    trace::timed(&name, &fill("login {}", &[&target]), took);
    let opened = Instant::now();
    // Fasi della connessione, nei Messaggi del primo lavoro.
    let notes = vec![fill("Connessione a {} in {}", &[&target, &elapsed_label(took.as_millis(), comma())])];
    let mut announced = false;
    // Dichiarato dopo `conn`: l'istruzione rimasta aperta si libera prima della connessione.
    let mut parked: Option<Parked> = None;
    while let Ok(cmd) = rx.recv() {
        match cmd {
            Cmd::Close => break,
            Cmd::Catalog => catalog::finish(&name, unparked(&mut parked, || catalog::load_schemas(&conn))),
            Cmd::Branch(b) => catalog::finish_branch(&name, &b, unparked(&mut parked, || catalog::load_branch(&conn, &b))),
            Cmd::More { job, limits, cancel } => {
                let p = parked.take();
                match p {
                    Some(mut p) if p.job == job => {
                        p.running(true);
                        match pump(&mut p.block, &mut p.pending, job, p.stmt, &p.lens, limits.row_limit, &cancel) {
                            Ok((n, truncated)) => {
                                let keep = truncated && !cancel.load(Ordering::Relaxed);
                                emit(job, Ev::SetEnd { stmt: p.stmt, rows: n, truncated, more: keep });
                                if keep {
                                    p.running(false);
                                    parked = Some(p);
                                }
                            }
                            Err(e) => {
                                if !cancel.load(Ordering::Relaxed) {
                                    emit(job, Ev::Error { stmt: p.stmt, message: scrub_secrets(&e.to_string()) });
                                }
                            }
                        }
                    }
                    other => {
                        drop(other);
                        emit(job, Ev::Error { stmt: 0, message: "il risultato non è più aperto: riesegui la query".into() });
                    }
                }
                finish(job, cancel.load(Ordering::Relaxed));
            }
            Cmd::Run { job, stmts, limits, cancel } => {
                // Un risultato lasciato aperto blocca la connessione (SQL Server senza MARS).
                parked = None;
                if !announced {
                    announced = true;
                    emit(job, Ev::Connected(conn.database_management_system_name().unwrap_or_default()));
                    for text in &notes {
                        emit(job, Ev::Info { stmt: 0, text: text.clone() });
                    }
                }
                if conn.is_autocommit().ok() != Some(limits.autocommit)
                    && let Err(e) = conn.set_autocommit(limits.autocommit)
                {
                    emit(job, Ev::Error { stmt: 0, message: scrub_secrets(&e.to_string()) });
                    finish(job, false);
                    continue;
                }
                let mut cancelled = false;
                let step = if limits.batch == 0 { stmts.len().max(1) } else { limits.batch.max(1) };
                let total_blocks = stmts.len().div_ceil(step).max(1);
                let last = stmts.len().saturating_sub(1);
                'blocks: for (bi, chunk) in stmts.chunks(step).enumerate() {
                    if cancel.load(Ordering::Relaxed) {
                        cancelled = true;
                        break;
                    }
                    if total_blocks > 1 {
                        emit(job, Ev::Batch { index: bi + 1, total: total_blocks });
                    }
                    let base = bi * step;
                    for (off, sql) in chunk.iter().enumerate() {
                        let i = base + off;
                        if cancel.load(Ordering::Relaxed) {
                            cancelled = true;
                            break 'blocks;
                        }
                        match run_statement(&conn, job, i, sql, limits, &cancel, i == last) {
                            Ok(p) => parked = p,
                            Err(e) => {
                                // Annullata: l'errore del driver («operazione annullata») non serve.
                                if !cancel.load(Ordering::Relaxed) {
                                    emit(job, Ev::Error { stmt: i, message: scrub_secrets(&e.to_string()) });
                                }
                                if !limits.autocommit && limits.batch_commit {
                                    let _ = conn.rollback();
                                }
                                break 'blocks;
                            }
                        }
                    }
                    if !limits.autocommit && limits.batch_commit
                        && let Err(e) = conn.commit()
                    {
                        let stmt = base + chunk.len().saturating_sub(1);
                        emit(job, Ev::Error { stmt, message: scrub_secrets(&e.to_string()) });
                        let _ = conn.rollback();
                        break;
                    }
                    if bi + 1 < total_blocks && limits.pause_ms > 0 {
                        pause_between_blocks(&cancel, limits.pause_ms);
                        if cancel.load(Ordering::Relaxed) {
                            cancelled = true;
                            break;
                        }
                    }
                }
                if (cancelled || cancel.load(Ordering::Relaxed)) && !limits.autocommit && limits.batch_commit {
                    let _ = conn.rollback();
                }
                finish(job, cancelled || cancel.load(Ordering::Relaxed));
            }
            Cmd::Commit { job } => {
                parked = None;
                let result = if conn.is_autocommit().unwrap_or(true) {
                    Err("autocommit attivo: niente da confermare".to_string())
                } else {
                    conn.commit().map_err(|e| scrub_secrets(&e.to_string()))
                };
                emit(job, Ev::Tx { commit: true, error: result.err() });
                finish(job, false);
            }
            Cmd::Rollback { job } => {
                parked = None;
                let result = if conn.is_autocommit().unwrap_or(true) {
                    Err("autocommit attivo: niente da annullare".to_string())
                } else {
                    conn.rollback().map_err(|e| scrub_secrets(&e.to_string()))
                };
                emit(job, Ev::Tx { commit: false, error: result.err() });
                finish(job, false);
            }
        }
    }
    let life = lock(&LIFECYCLE);
    drop(parked);
    if conn.is_autocommit().ok() == Some(false) {
        let _ = conn.rollback();
    }
    drop(conn);
    drop(life);
    worker_end(&name, generation, opened);
}

/// Messaggi informativi (`SQL_SUCCESS_WITH_INFO`) dell'ultima chiamata su `h`.
fn infos(h: &impl Diagnostics, job: u64, i: usize) {
    let mut rec = Record::with_capacity(512);
    let mut n = 1;
    while n < 64 && rec.fill_from(h, n) {
        let text = slice_to_utf8(&rec.message).unwrap_or_default();
        let text = text.trim();
        if !text.is_empty() {
            emit(job, Ev::Info { stmt: i, text: scrub_secrets(text) });
        }
        n += 1;
    }
}

/// Esito di una chiamata ODBC senza valore: `Ok(true)` riuscita, `Ok(false)` `SQL_NO_DATA`;
/// gli avvisi diventano `Ev::Info`.
fn check(r: SqlResult<()>, h: &impl Diagnostics, job: u64, i: usize) -> Result<bool, odbc_api::Error> {
    match r {
        SqlResult::NoData => Ok(false),
        SqlResult::SuccessWithInfo(()) => {
            infos(h, job, i);
            Ok(true)
        }
        SqlResult::Success(()) => Ok(true),
        other => other.into_result(h).map(|_| true),
    }
}

/// Esegue un'istruzione e ne legge tutti i result set (uno per scheda, `SQLMoreResults`) e le
/// righe toccate. Con `can_park` (ultima istruzione del lavoro) un result set oltre il limite
/// resta aperto e viene restituito per «carica altre righe»: gli eventuali result set successivi
/// non si leggono.
fn run_statement(conn: &odbc_api::Connection<'_>, job: u64, i: usize, sql: &str, limits: Limits, cancel: &AtomicBool, can_park: bool) -> Result<Option<Parked>, odbc_api::Error> {
    let t0 = Instant::now();
    let mut stmt = Stmt::alloc(conn, job, limits.timeout)?;
    let slot = stmt.slot.clone();
    let text = SqlText::new(sql);
    // Sicuro: nessun parametro legato, l'handle è nostro.
    let r = unsafe { stmt.exec_direct(&text) };
    check(r, &stmt, job, i)?;
    let mut rows_total: Option<usize> = None;
    let mut affected: Option<u64> = None;
    let mut truncated_any = false;
    loop {
        let cols = stmt.num_result_cols().into_result(&stmt)?;
        if cols > 0 {
            // Sicuro: con colonne l'istruzione è in stato di cursore.
            let cursor = unsafe { CursorImpl::new(stmt) };
            let (mut block, lens) = open_set(cursor, job, i, limits)?;
            let mut pending = Vec::new();
            let (n, truncated) = if lens.is_empty() { (0, false) } else { pump(&mut block, &mut pending, job, i, &lens, limits.row_limit, cancel)? };
            *rows_total.get_or_insert(0) += n;
            truncated_any |= truncated;
            let park = truncated && can_park && !cancel.load(Ordering::Relaxed);
            emit(job, Ev::SetEnd { stmt: i, rows: n, truncated, more: park });
            if park {
                emit(job, Ev::Done { stmt: i, rows: rows_total, affected, truncated: true, elapsed_ms: t0.elapsed().as_millis() });
                let p = Parked { job, stmt: i, block, pending, lens, slot };
                p.running(false);
                return Ok(Some(p));
            }
            let (cursor, _buffer) = block.unbind()?;
            // Senza chiudere il cursore: `SQLMoreResults` passa al result set successivo.
            stmt = cursor.into_stmt();
        } else if let Ok(n) = stmt.row_count().into_result(&stmt)
            && n >= 0
        {
            *affected.get_or_insert(0) += n as u64;
        }
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        // Sicuro: nessun buffer legato (sciolto sopra).
        let r = unsafe { stmt.more_results() };
        if !check(r, &stmt, job, i)? {
            break;
        }
    }
    emit(job, Ev::Done { stmt: i, rows: rows_total, affected, truncated: truncated_any, elapsed_ms: t0.elapsed().as_millis() });
    Ok(None)
}

/// Colonne del result set (evento `Columns`) e cursore a blocchi con un buffer di testo UTF-16
/// (il driver converte numeri e date). Senza colonne il buffer è vuoto e `lens` anche.
fn open_set(mut cursor: CursorImpl<Stmt>, job: u64, i: usize, limits: Limits) -> Result<(Block, Vec<usize>), odbc_api::Error> {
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
    let per_row: usize = lens.iter().map(|l| (l + 1) * 2 + 8).sum();
    let batch = (BATCH_BYTES / per_row.max(1)).clamp(1, BATCH_ROWS).min(limits.row_limit.max(1));
    let buffer = ColumnarBuffer::<WCharColumn>::new(lens.iter().enumerate().map(|(k, &l)| ((k + 1) as u16, TextColumn::new(batch, l))).collect());
    Ok((cursor.bind_buffer(buffer)?, lens))
}

/// Righe di un blocco letto dal driver (testo troncato a `lens` segnato con «…»).
fn block_rows(b: &ColumnarBuffer<WCharColumn>, lens: &[usize]) -> Vec<Row> {
    (0..b.num_rows())
        .map(|r| {
            let row: Vec<Option<Box<str>>> = (0..lens.len())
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
            row.into_boxed_slice()
        })
        .collect()
}

/// Consegna fino a `max` righe del result set: prima quelle già lette (`pending`), poi dal driver
/// a blocchi. Restituisce (righe consegnate, ce ne sono altre); le righe lette oltre `max`
/// restano in `pending`. Con `cancel` si ferma fra un blocco e l'altro.
fn pump(block: &mut Block, pending: &mut Vec<Row>, job: u64, i: usize, lens: &[usize], max: usize, cancel: &AtomicBool) -> Result<(usize, bool), odbc_api::Error> {
    let mut total = 0usize;
    let deliver = |rows: &mut Vec<Row>, total: &mut usize| -> bool {
        let take = rows.len().min(max - *total);
        let rest = rows.split_off(take);
        let chunk = std::mem::replace(rows, rest);
        *total += chunk.len();
        if !chunk.is_empty() {
            emit(job, Ev::Rows { stmt: i, rows: chunk });
        }
        // true = restano righe oltre il limite
        !rows.is_empty()
    };
    if !pending.is_empty() && deliver(pending, &mut total) {
        return Ok((total, true));
    }
    while total < max {
        if cancel.load(Ordering::Relaxed) {
            return Ok((total, false));
        }
        let Some(b) = block.fetch()? else { return Ok((total, false)) };
        let mut rows = block_rows(b, lens);
        if deliver(&mut rows, &mut total) {
            *pending = rows;
            return Ok((total, true));
        }
    }
    // Al limite: c'è almeno un'altra riga? (resta da parte per il giro dopo)
    if let Some(b) = block.fetch()? {
        let rows = block_rows(b, lens);
        if !rows.is_empty() {
            *pending = rows;
            return Ok((total, true));
        }
    }
    Ok((total, false))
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

/// Un DSN di Windows: nome, nome del driver con cui è configurato e se è di sistema (altrimenti
/// dell'utente).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DataSource {
    pub name: String,
    pub driver: String,
    pub system: bool,
}

/// DSN dell'utente e di sistema (`SQLDataSources`), in ordine alfabetico, prima quelli dell'utente
/// a parità di nome.
pub fn data_sources() -> Result<Vec<DataSource>, String> {
    let env = odbc_api::environment().map_err(|e| e.to_string())?;
    let mut v = Vec::new();
    for (list, system) in [(env.user_data_sources(), false), (env.system_data_sources(), true)] {
        for d in list.map_err(|e| e.to_string())? {
            v.push(DataSource { name: d.server_name, driver: d.driver, system });
        }
    }
    v.sort_by_key(|d| (d.name.to_lowercase(), d.system));
    Ok(v)
}

/// Installa con `winget` il driver ODBC di un motore, in una console a parte che resta aperta
/// per leggere l'esito (`cmd /k`, niente script). Oracle non ne ha bisogno
/// ([`oracle_native`]). Torna subito; i driver si rileggono quando l'utente torna nella finestra. Con `version` installa quella (`--version`, mai `--force`: se winget rifiuta, il
/// messaggio resta nella console); senza, la più recente.
pub fn install_driver(src: DriverSource, version: Option<&str>) -> Result<(), String> {
    let DriverSource::Winget(id) = src;
    if let Some(v) = version
        && !valid_version(v)
    {
        return Err(crate::entity::i18n::fill("versione non valida: {}", &[v]));
    }
    let mut cmd = std::process::Command::new("cmd.exe");
    cmd.arg("/k").arg("winget").args(winget_args(id, version));
    crate::boundary::platform::os::new_console(&mut cmd).spawn().map(|_| ()).map_err(|e| e.to_string())
}

/// Tempo massimo per leggere le versioni di un pacchetto con `winget`.
const VERSIONS_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);

/// Stato della lettura delle versioni di un pacchetto `winget`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Versions {
    Loading,
    /// Dalla più recente.
    Ready(Vec<String>),
    Failed(String),
}

/// Versioni lette finora (per pacchetto), per tutta la sessione dell'app.
static VERSIONS: LazyLock<Mutex<HashMap<String, Versions>>> = LazyLock::new(|| Mutex::new(HashMap::new()));

/// Stato delle versioni del pacchetto `id`; `None` se non sono mai state chieste.
pub fn driver_versions(id: &str) -> Option<Versions> {
    lock(&VERSIONS).get(id).cloned()
}

/// Avvia (se serve) la lettura delle versioni del pacchetto `id` in un thread: l'esito arriva con
/// `Wake::Sql` e si legge con [`driver_versions`]. Una lettura già fatta o in corso non si
/// ripete; una fallita si ritenta.
pub fn request_driver_versions(id: &str) {
    {
        let mut m = lock(&VERSIONS);
        if matches!(m.get(id), Some(Versions::Loading | Versions::Ready(_))) {
            return;
        }
        m.insert(id.to_string(), Versions::Loading);
    }
    let key = id.to_string();
    let spawned = std::thread::Builder::new().name("winget-versions".into()).stack_size(STACK).spawn({
        let key = key.clone();
        move || {
            let res = match read_versions(&key) {
                Ok(v) => Versions::Ready(v),
                Err(e) => Versions::Failed(e),
            };
            lock(&VERSIONS).insert(key, res);
            if let Some(w) = WAKER.get() {
                w.wake(Wake::Sql);
            }
        }
    });
    if let Err(e) = spawned {
        lock(&VERSIONS).insert(key, Versions::Failed(e.to_string()));
    }
}

/// Esegue `winget show --versions` senza console, con timeout; allo scadere uccide solo il
/// processo avviato qui.
fn read_versions(id: &str) -> Result<Vec<String>, String> {
    use crate::entity::i18n::{fill, tr};
    use std::io::Read;
    use std::process::Stdio;
    let mut cmd = std::process::Command::new("winget");
    cmd.args(winget_versions_args(id)).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
    crate::boundary::platform::os::no_console(&mut cmd);
    let mut child = cmd.spawn().map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound { tr("winget non è installato su questo PC").to_string() } else { fill("winget non si avvia: {}", &[&e.to_string()]) }
    })?;
    let mut out = child.stdout.take().ok_or_else(|| tr("winget: uscita non leggibile").to_string())?;
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let mut b = Vec::new();
        let _ = out.read_to_end(&mut b);
        let _ = tx.send(b);
    });
    match rx.recv_timeout(VERSIONS_TIMEOUT) {
        Ok(b) => {
            let status = child.wait().ok();
            let v = parse_winget_versions(&String::from_utf8_lossy(&b));
            if v.is_empty() {
                let code = status.and_then(|s| s.code()).map_or(String::new(), |c| c.to_string());
                return Err(fill("winget non ha trovato versioni di {} (codice {})", &[id, &code]));
            }
            Ok(v)
        }
        Err(_) => {
            let _ = child.kill();
            let _ = child.wait();
            Err(fill("winget non ha risposto entro {} secondi", &[&VERSIONS_TIMEOUT.as_secs().to_string()]))
        }
    }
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
        use crate::entity::i18n::fill;
        let target = crate::entity::sql_trace::endpoint(&conn_str);
        trace::note(&name, &fill("prova della connessione: {}", &[&target]));
        let t0 = Instant::now();
        let res = try_connect(&conn_str);
        drop(conn_str);
        match &res {
            Ok(v) => trace::timed(&name, &fill("prova riuscita: {}", &[v]), t0.elapsed()),
            Err(e) => trace::error(&name, &fill("prova non riuscita: {}", &[e]), Some(t0.elapsed())),
        }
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
    if oracle_native::is_oracle(conn_str) {
        return oracle_native::try_open(conn_str);
    }
    if let Some(path) = crate::entity::sql_catalog::sqlite_path(conn_str) {
        return sqlite::try_open(std::path::Path::new(path));
    }
    let opts = ConnectionOptions { login_timeout_sec: Some(LOGIN_TIMEOUT), ..Default::default() };
    let _life = lock(&LIFECYCLE);
    let env = odbc_api::environment().map_err(|e| scrub_secrets(&e.to_string()))?;
    let conn = env.connect_with_connection_string(conn_str, opts).map_err(|e| scrub_secrets(&e.to_string()))?;
    Ok(conn.database_management_system_name().unwrap_or_default())
}

/// Chiave della password di una connessione nella Gestione credenziali.
pub fn secret_key(name: &str) -> String {
    format!("spritzer:sql:{}", name.trim())
}

/// Perché non c'è la stringa di connessione completa di una connessione.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NoConnect {
    /// La connessione non ha né un driver né un DSN (né un file SQLite o un server Oracle).
    Incomplete,
    /// Serve una password: non è nella Gestione credenziali e non è stata data.
    NoPassword,
}

impl NoConnect {
    pub fn message(&self) -> &'static str {
        match self {
            NoConnect::Incomplete => crate::entity::i18n::tr("La connessione non ha né un driver né un DSN: completala nelle impostazioni (scheda SQL)."),
            NoConnect::NoPassword => crate::entity::i18n::tr("Nessuna password salvata per la connessione: salvala nelle impostazioni (scheda SQL)."),
        }
    }
}

/// Stringa di connessione completa di `conn`, password compresa se serve: dalla Gestione
/// credenziali, altrimenti da `ask` (che può chiederla all'utente o non darla).
pub fn connect_string(conn: &crate::entity::sql::SqlConnection, ask: impl FnOnce() -> Option<String>) -> Result<String, NoConnect> {
    let mut cs = conn.connection_string();
    if cs.is_empty() {
        return Err(NoConnect::Incomplete);
    }
    if conn.needs_password() {
        let saved = crate::boundary::platform::secrets::get(&secret_key(&conn.name));
        let pwd = saved.or_else(ask).ok_or(NoConnect::NoPassword)?;
        cs.push(';');
        cs.push_str(&crate::entity::sql::password_attr(&pwd));
    }
    Ok(cs)
}

// ---------- connessione ricordata per file ----------

fn files_path() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("APPDATA")?).join("spritzer").join("sql-files.json"))
}

/// Chiave canonica di un percorso: separatori `/` e minuscole (Windows non distingue le
/// maiuscole e un file aperto da «Cerca file» può aver ricevuto separatori misti).
fn normalize_key(key: &str) -> String {
    key.replace('\\', "/").to_lowercase()
}

fn file_key(path: &Path) -> String {
    normalize_key(&path.to_string_lossy())
}

fn lookup(map: &HashMap<String, String>, key: &str) -> Option<String> {
    map.get(key)
        .or_else(|| map.iter().find(|(k, _)| normalize_key(k) == key).map(|(_, v)| v))
        .cloned()
}

/// Connessione scelta l'ultima volta per il file `path`.
pub fn remembered(path: &Path) -> Option<String> {
    let text = std::fs::read_to_string(files_path()?).ok()?;
    let map: HashMap<String, String> = serde_json::from_str(&text).ok()?;
    lookup(&map, &file_key(path))
}

/// Inserisce la voce in `map` con chiave canonica e toglie le vecchie chiavi equivalenti.
/// Restituisce `true` se il contenuto è cambiato (e va riscritto).
fn remember_in(map: &mut HashMap<String, String>, path: &Path, name: &str) -> bool {
    let key = file_key(path);
    if map.get(&key).map(String::as_str) == Some(name) {
        return false;
    }
    map.retain(|k, _| normalize_key(k) != key);
    map.insert(key, name.to_string());
    true
}

/// Ricorda la connessione `name` per il file `path` (file piccolo, scritto solo quando cambia).
pub fn remember(path: &Path, name: &str) {
    let Some(p) = files_path() else { return };
    let mut map: HashMap<String, String> = std::fs::read_to_string(&p).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
    if !remember_in(&mut map, path, name) {
        return;
    }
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
    fn remembered_file_key_ignores_separators_and_case() {
        let backslash = Path::new(r"W:\acme-shop\queries\top-customers.sql");
        let mixed = Path::new(r"W:\acme-shop\queries/top-customers.sql");
        let slash = Path::new("w:/ACME-SHOP/queries/top-customers.sql");
        assert_eq!(file_key(backslash), "w:/acme-shop/queries/top-customers.sql");
        assert_eq!(file_key(backslash), file_key(mixed));
        assert_eq!(file_key(backslash), file_key(slash));

        // Una voce salvata prima del fix (con `\`) si ritrova da un percorso con `/` misti.
        let mut map = HashMap::from([(r"W:\acme-shop\queries\top-customers.sql".to_string(), "Produzione".to_string())]);
        assert_eq!(lookup(&map, &file_key(mixed)).as_deref(), Some("Produzione"));
        // La riscrittura usa la chiave canonica e toglie il vecchio duplicato.
        assert!(remember_in(&mut map, mixed, "Produzione"));
        assert_eq!(map.len(), 1);
        assert_eq!(map.get("w:/acme-shop/queries/top-customers.sql").map(String::as_str), Some("Produzione"));
        assert!(!remember_in(&mut map, backslash, "Produzione"), "nessuna riscrittura se la voce non cambia");
        assert!(remember_in(&mut map, backslash, "Test"));
        assert_eq!(map.get("w:/acme-shop/queries/top-customers.sql").map(String::as_str), Some("Test"));
    }

    #[test]
    fn spritzer_command_and_script() {
        let cmd = spritzer_cli_command("vendite");
        assert!(cmd.starts_with("& \""), "{cmd}");
        assert!(cmd.contains("spritzer-sql.exe"), "{cmd}");
        assert!(cmd.ends_with("--connection \"vendite\" --query \"SELECT 1\""), "{cmd}");
        let script = spritzer_cli_script("l'utente");
        assert!(script.starts_with("& '"), "{script}");
        assert!(script.contains("--connection 'l''utente' --query 'SELECT 1'"), "{script}");
        let odd = spritzer_cli_command("a\"$b");
        assert!(odd.ends_with("--connection \"a`\"`$b\" --query \"SELECT 1\""), "{odd}");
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

    /// Il driver di testo di Access (motore Jet) serializza le connessioni: i test che lo usano
    /// girano uno alla volta, altrimenti uno lento fa scadere l'attesa degli altri.
    static TEXT_DRIVER: Mutex<()> = Mutex::new(());

    fn serial() -> std::sync::MutexGuard<'static, ()> {
        TEXT_DRIVER.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Eventi del lavoro fino a `Finished`; mai più di 60 s (poi il test fallisce).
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
        let limits = Limits { row_limit: 10, timeout: 5, max_cell: 100, batch: 0, pause_ms: 0, autocommit: true, batch_commit: false };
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
        let _serial = serial();
        let Some(driver) = drivers().unwrap_or_default().into_iter().find(|d| d.starts_with("Microsoft Access Text Driver")) else {
            eprintln!("driver di testo non installato: test saltato");
            return;
        };
        let dir = std::env::temp_dir().join(format!("spritzer-sql-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("dati.csv"), "id,nome\n1,uno\n2,\n3,tre\n").unwrap();
        let cs = format!("Driver={{{driver}}};DBQ={};Extensions=csv", dir.display());
        let limits = Limits { row_limit: 2, timeout: 0, max_cell: 100, batch: 0, pause_ms: 0, autocommit: true, batch_commit: false };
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

    /// Driver di testo di Access e una cartella temporanea con `files`; `None` se il driver non c'è.
    #[cfg(windows)]
    fn text_driver(tag: &str, files: &[(&str, String)]) -> Option<(String, std::path::PathBuf)> {
        let Some(driver) = drivers().unwrap_or_default().into_iter().find(|d| d.starts_with("Microsoft Access Text Driver")) else {
            eprintln!("driver di testo non installato: test saltato");
            return None;
        };
        let dir = std::env::temp_dir().join(format!("spritzer-sql-{tag}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for (name, text) in files {
            std::fs::write(dir.join(name), text).unwrap();
        }
        Some((format!("Driver={{{driver}}};DBQ={};Extensions=csv", dir.display()), dir))
    }

    fn rows_of(evs: &[Ev]) -> Vec<Row> {
        evs.iter().filter_map(|e| if let Ev::Rows { rows, .. } = e { Some(rows.clone()) } else { None }).flatten().collect()
    }

    /// «Carica altre righe»: oltre il limite il cursore resta aperto e [`more`] legge il resto,
    /// senza perdere le righe già lette dal driver nel blocco oltre il limite.
    #[cfg(windows)]
    #[test]
    fn more_rows_after_the_limit_if_text_driver_installed() {
        let _serial = serial();
        let csv = (1..=5).fold("id,nome\n".to_string(), |s, i| format!("{s}{i},n{i}\n"));
        let Some((cs, dir)) = text_driver("more", &[("dati.csv", csv)]) else { return };
        let limits = Limits { row_limit: 2, timeout: 0, max_cell: 100, batch: 0, pause_ms: 0, autocommit: true, batch_commit: false };
        let job = run("test-more", Some(cs), vec!["SELECT id FROM dati.csv ORDER BY id".into()], limits).unwrap();
        let evs = wait(job);
        assert_eq!(rows_of(&evs).len(), 2);
        assert!(evs.iter().any(|e| matches!(e, Ev::SetEnd { rows: 2, truncated: true, more: true, .. })), "{evs:?}");
        more("test-more", job, limits).unwrap();
        let evs = wait(job);
        let ids: Vec<String> = rows_of(&evs).iter().map(|r| r[0].as_deref().unwrap_or("").to_string()).collect();
        assert_eq!(ids, ["3", "4"]);
        assert!(evs.iter().any(|e| matches!(e, Ev::SetEnd { rows: 2, more: true, .. })), "{evs:?}");
        more("test-more", job, limits).unwrap();
        let evs = wait(job);
        assert_eq!(rows_of(&evs).len(), 1);
        assert!(evs.iter().any(|e| matches!(e, Ev::SetEnd { rows: 1, truncated: false, more: false, .. })), "{evs:?}");
        // Cursore chiuso: un altro «carica» dà un errore, non un blocco.
        more("test-more", job, limits).unwrap();
        assert!(wait(job).iter().any(|e| matches!(e, Ev::Error { .. })));
        close("test-more");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Più istruzioni: la seconda sbaglia, la prima ha il suo risultato e la terza non si esegue.
    #[cfg(windows)]
    #[test]
    fn statement_errors_stop_the_job_if_text_driver_installed() {
        let _serial = serial();
        let Some((cs, dir)) = text_driver("err", &[("dati.csv", "id,nome\n1,uno\n".into())]) else { return };
        let limits = Limits { row_limit: 10, timeout: 0, max_cell: 100, batch: 0, pause_ms: 0, autocommit: true, batch_commit: false };
        let stmts = vec!["SELECT id FROM dati.csv".into(), "SELEC nome FROM dati.csv".into(), "SELECT nome FROM dati.csv".into()];
        let job = run("test-err", Some(cs), stmts, limits).unwrap();
        let evs = wait(job);
        close("test-err");
        let _ = std::fs::remove_dir_all(&dir);
        assert!(evs.iter().any(|e| matches!(e, Ev::Done { stmt: 0, rows: Some(1), .. })), "{evs:?}");
        assert!(evs.iter().any(|e| matches!(e, Ev::Error { stmt: 1, .. })), "{evs:?}");
        assert!(!evs.iter().any(|e| matches!(e, Ev::Columns { stmt: 2, .. })), "{evs:?}");
        assert!(matches!(evs.last(), Some(Ev::Finished { cancelled: false })));
    }

    /// Annullamento di una query lunga (prodotto cartesiano su un CSV): il lavoro finisce come
    /// annullato entro l'attesa di `SQLCancel`, che il driver la rispetti o no (connessione
    /// abbandonata).
    #[cfg(windows)]
    #[test]
    #[ignore = "pesante: prodotto cartesiano sul driver di testo (CPU e file temporanei); da lanciare a mano con --ignored"]
    fn cancel_stops_a_long_query_if_text_driver_installed() {
        let csv = (0..3000).fold("n\n".to_string(), |s, i| format!("{s}{i}\n"));
        let Some((cs, dir)) = text_driver("cancel", &[("big.csv", csv)]) else { return };
        let limits = Limits { row_limit: 10, timeout: 0, max_cell: 100, batch: 0, pause_ms: 0, autocommit: true, batch_commit: false };
        let job = run("test-cancel", Some(cs), vec!["SELECT COUNT(*) FROM big.csv a, big.csv b, big.csv c".into()], limits).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(1500));
        let t0 = Instant::now();
        cancel(job);
        let evs = wait(job);
        let took = t0.elapsed();
        assert!(matches!(evs.last(), Some(Ev::Finished { cancelled: true })), "{evs:?}");
        assert!(took < CANCEL_GRACE + std::time::Duration::from_secs(3), "{took:?}");
        let abandoned = evs.iter().any(|e| matches!(e, Ev::Abandoned { .. }));
        eprintln!("annullamento in {took:?}: {}", if abandoned { "driver fermo, connessione abbandonata" } else { "SQLCancel rispettato" });
        if abandoned {
            assert!(!is_open("test-cancel"));
        }
        close("test-cancel");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
