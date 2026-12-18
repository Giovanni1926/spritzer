//! Esecuzione **sincrona** di uno script SQL su una connessione salvata, fuori dall'app: base
//! dell'eseguibile console `spritzer-sql` (CLI e server MCP). Niente thread della UI né `Waker`:
//! [`run_script`] torna quando lo script è finito.
//!
//! Riusa tutto il percorso dell'app: lo stesso corpo del thread di connessione (ODBC, SQLite
//! incorporato, Oracle con il driver in Rust, scelto da [`super::worker_body`]) riceve un solo
//! `Cmd::Run` seguito da `Cmd::Close`, e gli eventi ([`Ev`]) si raccolgono con [`super::take`]
//! invece che dalla UI. Il thread non entra nel registro delle connessioni dell'app: ogni chiamata
//! apre la sua connessione e la chiude alla fine. Annullamento per il timeout con
//! [`super::cancel`], come «Annulla» nell'app.
//!
//! Transazioni:
//! - modifiche non consentite: lo script si rifiuta **prima** di eseguire se un'istruzione modifica
//!   ([`writes`](crate::entity::sql_script::writes)); in più, con SQLite e Oracle (che hanno sempre
//!   le transazioni) si esegue in una transazione mai confermata, annullata alla chiusura;
//! - modifiche consentite: tutto in una transazione, `COMMIT` alla fine e `ROLLBACK` al primo
//!   errore; con [`Options::autocommit`] ogni istruzione si conferma da sé (serve anche per gli
//!   script che aprono e chiudono le loro transazioni).

// Usato dall'eseguibile console `spritzer-sql` (CLI e server MCP), che arriva dopo: finché non
// c'è, nell'app lo usano solo i test.
#![allow(dead_code)]

use super::{ACTIVE, CANCELS, Cmd, Ev, Limits, NEXT, NoConnect, STACK, STARTED, cancel, connect_string, lock, take, trace, worker_body};
use crate::entity::i18n::fill;
use crate::entity::sql::{ResultSet, SqlConfig};
use crate::entity::sql_script::{Position, ScriptStatement, error_position, first_write, statements};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::time::{Duration, Instant};

/// Opzioni di un'esecuzione. Limite di righe e timeout, se mancano, vengono da `[sql]`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Options {
    /// Consenti le istruzioni che modificano dati o schema.
    pub allow_writes: bool,
    /// Con le modifiche consentite: ogni istruzione confermata subito, senza la transazione
    /// unica dello script.
    pub autocommit: bool,
    /// Righe lette al massimo per risultato (`row_limit` di `[sql]` se manca).
    pub row_limit: Option<usize>,
    /// Secondi per istruzione, 0 = nessuno (`timeout` di `[sql]` se manca).
    pub timeout: Option<u32>,
}

/// Cosa è successo alla transazione dello script.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tx {
    /// Modifiche non consentite (niente da confermare).
    ReadOnly,
    /// Ogni istruzione confermata da sé.
    Autocommit,
    /// Script finito senza errori: modifiche confermate.
    Committed,
    /// Errore o timeout: modifiche annullate.
    RolledBack,
}

/// Esito di un'istruzione eseguita.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StatementOutcome {
    /// Indice nello script (da 0).
    pub index: usize,
    pub sql: String,
    /// Dove comincia nello script.
    pub position: Position,
    /// Risultati tabellari, nell'ordine (righe in testo, `truncated` oltre il limite).
    pub results: Vec<ResultSet>,
    /// Righe toccate, se il driver lo dice.
    pub affected: Option<u64>,
    /// Messaggi del server (`PRINT`, `RAISE NOTICE`, avvisi del driver).
    pub messages: Vec<String>,
    pub elapsed_ms: u128,
}

/// Errore di un'istruzione: lo script si è fermato lì.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StatementError {
    pub index: usize,
    /// Posizione nello script: quella indicata dal driver, altrimenti l'inizio dell'istruzione.
    pub position: Position,
    /// Già ripulito delle password.
    pub message: String,
}

/// Esito di uno script eseguito (anche in parte).
#[derive(Clone, Debug, PartialEq)]
pub struct Outcome {
    /// Motore secondo il driver (`Microsoft SQL Server`, `SQLite 3.x`…).
    pub dbms: String,
    /// Messaggi della connessione (apertura, abbandono dopo il timeout).
    pub messages: Vec<String>,
    /// Istruzioni eseguite, compresa quella fallita.
    pub statements: Vec<StatementOutcome>,
    /// Primo errore: le istruzioni successive non sono state eseguite.
    pub error: Option<StatementError>,
    pub tx: Tx,
}

/// Lo script non è stato eseguito (o la connessione non si è aperta).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ExecError {
    /// Nessuna connessione salvata con questo nome.
    UnknownConnection(String),
    /// Connessione incompleta, password non salvata o login non riuscito.
    Connect(String),
    /// Lo script non contiene istruzioni.
    Empty,
    /// L'istruzione `index` modifica e le modifiche non sono consentite: niente è stato eseguito.
    WritesNotAllowed { index: usize, position: Position, sql: String },
}

impl std::fmt::Display for ExecError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ExecError::UnknownConnection(n) => f.write_str(&fill("Nessuna connessione SQL salvata con il nome «{}».", &[n])),
            ExecError::Connect(m) => f.write_str(m),
            ExecError::Empty => f.write_str(crate::entity::i18n::tr("Nessuna istruzione da eseguire.")),
            ExecError::WritesNotAllowed { index, position, .. } => f.write_str(&fill(
                "L'istruzione {} (riga {}, colonna {}) modifica dati o schema e le modifiche non sono consentite: lo script non è stato eseguito.",
                &[&(index + 1).to_string(), &position.line.to_string(), &position.column.to_string()],
            )),
        }
    }
}

impl std::error::Error for ExecError {}

/// Attesa dei risultati fra un controllo del timeout e l'altro.
const POLL: Duration = Duration::from_millis(20);
/// Margine sul timeout dei driver che lo applicano da sé (ODBC, Oracle) prima di annullare.
const DRIVER_MARGIN: Duration = Duration::from_secs(5);
/// Attesa della chiusura della connessione dopo la fine dello script (rollback, disconnessione).
const CLOSE_WAIT: Duration = Duration::from_secs(10);

/// Esegue lo script `text` sulla connessione salvata `name` di `cfg` e torna quando ha finito.
/// La password viene solo dalla Gestione credenziali (mai chiesta): senza, errore. Le istruzioni
/// si dividono come nell'editor; ci si ferma al primo errore.
pub fn run_script(cfg: &SqlConfig, name: &str, text: &str, opts: &Options) -> Result<Outcome, ExecError> {
    let conn = cfg.find(name).ok_or_else(|| ExecError::UnknownConnection(name.to_string()))?;
    let stmts = statements(text, conn.engine().script());
    if stmts.is_empty() {
        return Err(ExecError::Empty);
    }
    if !opts.allow_writes
        && let Some(i) = first_write(&stmts)
    {
        return Err(ExecError::WritesNotAllowed { index: i, position: stmts[i].position, sql: stmts[i].sql.clone() });
    }
    let cs = connect_string(conn, || None).map_err(|e: NoConnect| ExecError::Connect(e.message().to_string()))?;
    let sqlite = crate::entity::sql_catalog::sqlite_path(&cs).is_some();
    // Transazione sempre disponibile: anche in sola lettura si esegue senza mai confermare.
    let has_tx = sqlite || super::oracle_native::is_oracle(&cs);
    let base = Limits::from_config(cfg);
    let (autocommit, batch_commit) = match (opts.allow_writes, opts.autocommit) {
        (false, _) => (!has_tx, false),
        (true, true) => (true, false),
        (true, false) => (false, true),
    };
    let limits = Limits {
        row_limit: opts.row_limit.unwrap_or(base.row_limit).max(1),
        timeout: opts.timeout.unwrap_or(base.timeout),
        batch: 0,
        pause_ms: 0,
        autocommit,
        batch_commit,
        ..base
    };
    // Senza risposta dal driver oltre il timeout (più il margine se il driver lo applica da sé) si
    // annulla. SQLite non ha un timeout suo: lo fa l'annullamento.
    let idle = (limits.timeout > 0).then(|| Duration::from_secs(limits.timeout.into()) + if sqlite { Duration::ZERO } else { DRIVER_MARGIN });
    let sqls = stmts.iter().map(|s| s.sql.clone()).collect();
    let run = execute(conn.name.trim(), cs, sqls, limits, idle).map_err(ExecError::Connect)?;
    let tx = match (opts.allow_writes, opts.autocommit) {
        (false, _) => Tx::ReadOnly,
        (true, true) => Tx::Autocommit,
        (true, false) => Tx::Committed,
    };
    collect(text, &stmts, run, tx, limits.timeout)
}

/// Eventi di un'esecuzione e se è stata annullata per il timeout.
struct Run {
    events: Vec<Ev>,
    timed_out: bool,
}

/// Esegue `stmts` su una connessione nuova aperta con `cs`, nel corpo del thread di connessione
/// dell'app su un thread a parte (stack come le connessioni dell'app), e ne raccoglie gli eventi.
/// Dopo la connessione, senza eventi per più di `idle` annulla il lavoro.
fn execute(name: &str, cs: String, stmts: Vec<String>, limits: Limits, idle: Option<Duration>) -> Result<Run, String> {
    let job = NEXT.fetch_add(1, Ordering::Relaxed);
    let generation = NEXT.fetch_add(1, Ordering::Relaxed);
    let flag = Arc::new(AtomicBool::new(false));
    let (tx, rx) = channel();
    let n = stmts.len();
    // Il canale resta con i due comandi: il thread esegue lo script, poi chiude la connessione.
    let _ = tx.send(Cmd::Run { job, stmts, limits, cancel: flag.clone() });
    let _ = tx.send(Cmd::Close);
    drop(tx);
    lock(&CANCELS).insert(job, flag);
    lock(&ACTIVE).insert(job, (name.to_string(), generation));
    lock(&STARTED).insert(job, Instant::now());
    trace::note(name, &fill("query {} fuori dall'app ({} istruzioni): {}", &[&job.to_string(), &n.to_string(), &crate::entity::sql_trace::endpoint(&cs)]));
    let (body, _) = worker_body(name, generation, cs, rx);
    let (done_tx, done_rx) = channel::<()>();
    let spawned = std::thread::Builder::new().name(format!("sql-exec-{name}")).stack_size(STACK).spawn(move || {
        body();
        let _ = done_tx.send(());
    });
    if let Err(e) = spawned {
        forget_job(job);
        return Err(e.to_string());
    }
    let mut events = Vec::new();
    let mut connected = false;
    let mut last = Instant::now();
    let mut timed_out = false;
    let mut ended = false;
    loop {
        if !ended {
            ended = !matches!(done_rx.recv_timeout(POLL), Err(RecvTimeoutError::Timeout));
        }
        let evs = take(job);
        if !evs.is_empty() {
            last = Instant::now();
            connected |= evs.iter().any(|e| matches!(e, Ev::Connected(_)));
        }
        let finished = evs.iter().any(|e| matches!(e, Ev::Finished { .. }));
        events.extend(evs);
        if finished {
            break;
        }
        if ended {
            // Il thread è finito senza `Finished` (panic nel driver): gli ultimi eventi e basta.
            events.extend(take(job));
            forget_job(job);
            events.push(Ev::Error { stmt: 0, message: "il thread della connessione è terminato in modo inatteso".into() });
            return Ok(Run { events, timed_out });
        }
        if connected
            && !timed_out
            && let Some(idle) = idle
            && last.elapsed() > idle
        {
            timed_out = true;
            cancel(job);
        }
    }
    // Lo script è finito: si aspetta la chiusura della connessione (rollback, disconnessione),
    // non oltre `CLOSE_WAIT` (un driver bloccato dopo l'annullamento resta al suo thread).
    if !ended {
        let _ = done_rx.recv_timeout(CLOSE_WAIT);
    }
    Ok(Run { events, timed_out })
}

/// Toglie il lavoro dai registri (thread finito senza `Finished`).
fn forget_job(job: u64) {
    lock(&CANCELS).remove(&job);
    lock(&ACTIVE).remove(&job);
    lock(&STARTED).remove(&job);
}

/// Esito dello script dagli eventi del lavoro.
fn collect(text: &str, stmts: &[ScriptStatement], run: Run, tx: Tx, timeout: u32) -> Result<Outcome, ExecError> {
    let mut out = Outcome { dbms: String::new(), messages: Vec::new(), statements: Vec::new(), error: None, tx };
    let mut connected = false;
    // Il primo messaggio dopo `Connected` è quello della connessione (tempo di apertura).
    let mut note = false;
    let mut done = 0usize;
    let mut cancelled = false;
    fn entry<'a>(out: &'a mut Outcome, stmts: &[ScriptStatement], i: usize) -> &'a mut StatementOutcome {
        let i = i.min(stmts.len().saturating_sub(1));
        if let Some(k) = out.statements.iter().position(|s| s.index == i) {
            return &mut out.statements[k];
        }
        out.statements.push(StatementOutcome { index: i, sql: stmts[i].sql.clone(), position: stmts[i].position, ..Default::default() });
        out.statements.last_mut().expect("appena aggiunta")
    }
    for ev in run.events {
        match ev {
            Ev::Connected(dbms) => {
                connected = true;
                note = true;
                out.dbms = dbms;
            }
            Ev::Info { stmt, text } => {
                if note {
                    note = false;
                    out.messages.push(text);
                } else {
                    entry(&mut out, stmts, stmt).messages.push(text);
                }
            }
            Ev::Columns { stmt, columns } => {
                note = false;
                entry(&mut out, stmts, stmt).results.push(ResultSet { columns, rows: Vec::new(), truncated: false });
            }
            Ev::Rows { stmt, rows } => {
                if let Some(rs) = entry(&mut out, stmts, stmt).results.last_mut() {
                    rs.rows.extend(rows);
                }
            }
            Ev::SetEnd { stmt, truncated, .. } => {
                if let Some(rs) = entry(&mut out, stmts, stmt).results.last_mut() {
                    rs.truncated = truncated;
                }
            }
            Ev::Done { stmt, affected, elapsed_ms, .. } => {
                note = false;
                let s = entry(&mut out, stmts, stmt);
                s.affected = affected;
                s.elapsed_ms = elapsed_ms;
                done = done.max(stmt + 1);
            }
            Ev::Error { stmt, message } => {
                note = false;
                if !connected {
                    return Err(ExecError::Connect(message));
                }
                if out.error.is_none() {
                    entry(&mut out, stmts, stmt);
                    let i = stmt.min(stmts.len() - 1);
                    out.error = Some(StatementError { index: i, position: error_position(text, &stmts[i], &message), message });
                }
            }
            Ev::Abandoned { secs } => {
                out.messages.push(fill("Il driver non ha interrotto la query entro {} s: connessione abbandonata.", &[&secs.to_string()]));
            }
            Ev::Finished { cancelled: c } => cancelled |= c,
            Ev::Batch { .. } | Ev::Tx { .. } => {}
        }
    }
    if !connected && out.error.is_none() && out.statements.is_empty() {
        return Err(ExecError::Connect("connessione non riuscita".into()));
    }
    if run.timed_out || (cancelled && out.error.is_none()) {
        // Annullata per il timeout: l'errore del driver («interrotta», o nessuno) diventa il timeout.
        let i = done.min(stmts.len() - 1);
        entry(&mut out, stmts, i);
        let message = fill("timeout: nessuna risposta dal database entro {} s", &[&timeout.to_string()]);
        out.error = Some(StatementError { index: i, position: stmts[i].position, message });
    }
    if out.error.is_some() && tx == Tx::Committed {
        out.tx = Tx::RolledBack;
    }
    out.statements.sort_by_key(|s| s.index);
    Ok(out)
}

#[cfg(all(test, feature = "sqlite"))]
mod tests {
    use super::*;

    /// Database SQLite temporaneo con la tabella `t(x)` e una configurazione con la connessione
    /// `prova` (senza password) che lo apre.
    struct Db {
        dir: std::path::PathBuf,
        file: std::path::PathBuf,
        cfg: SqlConfig,
    }

    impl Db {
        fn new(tag: &str) -> Db {
            let dir = std::env::temp_dir().join(format!("spritzer-sqlexec-{tag}-{}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            let file = dir.join("prova.db");
            let _ = std::fs::remove_file(&file);
            rusqlite::Connection::open(&file).unwrap().execute_batch("CREATE TABLE t(x INTEGER, nome TEXT); INSERT INTO t VALUES (1, 'uno'), (2, NULL), (3, 'tre');").unwrap();
            // Come in `config.toml`: indipendente dalla rappresentazione interna del motore.
            let toml = format!("row_limit = 2\ntimeout = 0\n\n[[connections]]\nname = \"prova\"\nengine = \"sqlite\"\nauth = \"none\"\nserver = '{}'\n", file.display());
            let cfg: SqlConfig = toml::from_str(&toml).unwrap();
            Db { dir, file, cfg }
        }

        fn count(&self) -> i64 {
            rusqlite::Connection::open(&self.file).unwrap().query_row("SELECT count(*) FROM t", [], |r| r.get(0)).unwrap()
        }

        fn run(&self, text: &str, opts: Options) -> Result<Outcome, ExecError> {
            run_script(&self.cfg, "prova", text, &opts)
        }
    }

    impl Drop for Db {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    fn cells(rs: &ResultSet) -> Vec<Vec<Option<&str>>> {
        rs.rows.iter().map(|r| r.iter().map(|v| v.as_deref()).collect()).collect()
    }

    const WRITE: Options = Options { allow_writes: true, autocommit: false, row_limit: None, timeout: None };

    #[test]
    fn reads_and_truncates() {
        let db = Db::new("read");
        let out = db.run("select x, nome from t order by x;\n-- commento\nselect count(*) as n from t", Options::default()).unwrap();
        assert!(out.dbms.starts_with("SQLite 3."), "{out:?}");
        assert_eq!(out.messages.len(), 1, "{out:?}");
        assert_eq!(out.error, None);
        assert_eq!(out.tx, Tx::ReadOnly);
        assert_eq!(out.statements.len(), 2);
        let first = &out.statements[0].results[0];
        assert_eq!(first.columns.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), ["x", "nome"]);
        // `row_limit = 2` della configurazione: la terza riga non si legge.
        assert_eq!(cells(first), [vec![Some("1"), Some("uno")], vec![Some("2"), None]]);
        assert!(first.truncated);
        assert_eq!(out.statements[1].position, Position { line: 3, column: 1 });
        assert_eq!(cells(&out.statements[1].results[0]), [vec![Some("3")]]);
        assert!(!out.statements[1].results[0].truncated);
        // Il limite delle opzioni vince su quello della configurazione.
        let out = db.run("select x from t", Options { row_limit: Some(10), ..Options::default() }).unwrap();
        assert_eq!(out.statements[0].results[0].rows.len(), 3);
        assert!(!out.statements[0].results[0].truncated);
    }

    #[test]
    fn refuses_writes_before_running() {
        let db = Db::new("refuse");
        let err = db.run("select 1;\ninsert into t values (9, 'nove');\nselect 2", Options::default()).unwrap_err();
        assert_eq!(err, ExecError::WritesNotAllowed { index: 1, position: Position { line: 2, column: 1 }, sql: "insert into t values (9, 'nove')".into() });
        assert_eq!(db.count(), 3);
        // Anche i verbi che l'app non chiede di confermare (es. un PRAGMA che cambia un'impostazione).
        assert!(matches!(db.run("pragma user_version = 5", Options::default()), Err(ExecError::WritesNotAllowed { index: 0, .. })));
        assert_eq!(db.run("", Options::default()), Err(ExecError::Empty));
        assert!(matches!(run_script(&db.cfg, "manca", "select 1", &Options::default()), Err(ExecError::UnknownConnection(_))));
    }

    #[test]
    fn commits_at_the_end() {
        let db = Db::new("commit");
        let out = db.run("insert into t values (4, 'quattro');\nupdate t set nome = 'x' where x <= 2;\nselect count(*) from t", WRITE).unwrap();
        assert_eq!(out.error, None, "{out:?}");
        assert_eq!(out.tx, Tx::Committed);
        assert_eq!(out.statements[0].affected, Some(1));
        assert_eq!(out.statements[1].affected, Some(2));
        assert_eq!(cells(&out.statements[2].results[0]), [vec![Some("4")]]);
        assert_eq!(db.count(), 4);
    }

    #[test]
    fn rolls_back_at_the_first_error() {
        let db = Db::new("rollback");
        let text = "insert into t values (4, 'quattro');\nselect *\n  from tabella_che_manca;\ninsert into t values (5, 'cinque')";
        let out = db.run(text, WRITE).unwrap();
        let err = out.error.clone().expect("errore");
        assert_eq!(err.index, 1);
        assert!(err.message.contains("tabella_che_manca"), "{err:?}");
        // La posizione del nome citato dal messaggio, nello script.
        assert_eq!(err.position, Position { line: 3, column: 8 });
        assert_eq!(out.tx, Tx::RolledBack);
        assert_eq!(out.statements.iter().map(|s| s.index).collect::<Vec<_>>(), [0, 1], "la terza non parte");
        assert_eq!(db.count(), 3, "anche la prima istruzione è annullata");
    }

    #[test]
    fn autocommit_keeps_what_ran_before_the_error() {
        let db = Db::new("auto");
        let out = db.run("insert into t values (4, 'quattro');\ninsert into manca values (1);\ninsert into t values (5, 'cinque')", Options { autocommit: true, ..WRITE }).unwrap();
        assert_eq!(out.tx, Tx::Autocommit);
        assert_eq!(out.error.as_ref().map(|e| e.index), Some(1));
        assert_eq!(db.count(), 4);
        // Con l'autocommit lo script può gestire le sue transazioni.
        let out = db.run("begin;\ninsert into t values (6, 'sei');\ncommit", Options { autocommit: true, ..WRITE }).unwrap();
        assert_eq!(out.error, None, "{out:?}");
        assert_eq!(db.count(), 5);
    }

    #[test]
    fn timeout_interrupts() {
        let db = Db::new("timeout");
        let slow = "select 1;\nWITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n) SELECT count(*) FROM n;\nselect 3";
        let t0 = Instant::now();
        let out = db.run(slow, Options { timeout: Some(1), ..Options::default() }).unwrap();
        assert!(t0.elapsed() < Duration::from_secs(20), "{:?}", t0.elapsed());
        let err = out.error.expect("timeout");
        assert_eq!(err.index, 1);
        assert!(err.message.starts_with("timeout"), "{}", err.message);
        assert_eq!(out.statements.len(), 2);
    }

    #[test]
    fn missing_file_is_a_connection_error() {
        let db = Db::new("missing");
        let mut cfg = db.cfg.clone();
        cfg.connections[0].server = db.dir.join("manca.db").display().to_string();
        let err = run_script(&cfg, "prova", "select 1", &Options::default()).unwrap_err();
        assert!(matches!(&err, ExecError::Connect(m) if m.contains("manca.db")), "{err:?}");
    }
}
