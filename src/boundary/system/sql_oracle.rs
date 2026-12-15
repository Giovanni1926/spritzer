//! Oracle senza driver ODBC né Instant Client: l'helper .NET `spritzer-oracle.exe`
//! (tools/oracle-helper, compilato da build.rs con il csc di .NET Framework 4, già presente in
//! Windows) con il driver gestito di Oracle, `Oracle.ManagedDataAccess.dll`.
//!
//! Il driver non sta nel pacchetto di spritzer: al primo uso si scarica da nuget.org (versione
//! fissa, SHA-256 controllato) in `%LOCALAPPDATA%\spritzer\oracle\<versione>`. Niente browser,
//! script o permessi di amministratore.
//!
//! Stesso modello del thread ODBC di src/boundary/system/sql.rs: un thread per connessione,
//! comandi dalla stessa coda, stessi eventi ([`Ev`]). Il thread parla con l'helper a righe JSON
//! (protocollo in testa a tools/oracle-helper/SpritzerOracle.cs); «Annulla» manda `cancel`, che
//! l'helper gira a `DbCommand.Cancel`.
//!
//! Velocità:
//! - l'avvio di un processo .NET costa da 1 a vari secondi (antivirus, JIT del driver da 4,6 MB):
//!   [`prewarm`] avvia un helper in anticipo, appena si sceglie una connessione Oracle, e la prima
//!   connessione lo prende già pronto (driver caricato e riscaldato, manca solo il login);
//! - il catalogo dell'explorer gira nell'helper su una **seconda sessione** in un altro thread: le
//!   risposte (con `"tag":"cat"`) le gestisce direttamente il thread che legge l'output, quindi
//!   non blocca mai le query; colonne solo dello schema corrente, le altre all'espansione.

use super::{Cmd, Ev, Limits, Row, catalog, comma, emit, fail_queued, finish, lock, trace, worker_end};
use crate::entity::i18n::{fill, tr};
use crate::entity::sql::{Column, ORACLE_NET_SCHEME, elapsed_label, oracle_net_class, parse_attrs, scrub_secrets};
use crate::entity::sql_catalog::{Catalog, ColumnRow, TableKind, TableRow};
use crate::entity::sql_trace::{count, endpoint, size};
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

/// Versione del driver gestito di Oracle (19c: si collega a database dalla 11.2 in poi).
const ODP_VERSION: &str = "19.33.0";
const ODP_URL: &str = "https://api.nuget.org/v3-flatcontainer/oracle.manageddataaccess/19.33.0/oracle.manageddataaccess.19.33.0.nupkg";
/// SHA-256 del pacchetto NuGet scaricato.
const ODP_SHA256: &str = "5899a3c211b4bf327460303084e57c1a2cfbb1d0c607840fae0a6fc340fddfdf";
/// Il driver dentro il pacchetto (.NET Framework 4.6.2 e successivi).
const ODP_ENTRY: &str = "lib/net462/Oracle.ManagedDataAccess.dll";
const ODP_DLL: &str = "Oracle.ManagedDataAccess.dll";
const HELPER: &str = "spritzer-oracle.exe";
const DEAD: &str = "il processo del driver Oracle si è chiuso";

/// La stringa di connessione è per l'helper .NET ([`ORACLE_NET_SCHEME`]).
pub(super) fn is_oracle_net(cs: &str) -> bool {
    cs.starts_with(ORACLE_NET_SCHEME)
}

/// Un solo download del driver alla volta.
static DOWNLOAD: Mutex<()> = Mutex::new(());

/// Il driver gestito di Oracle, scaricato da nuget.org se non c'è ancora (`who` = connessione,
/// per la traccia).
fn ensure_driver(who: &str) -> Result<PathBuf, String> {
    let _one = lock(&DOWNLOAD);
    let base = std::env::var_os("LOCALAPPDATA").ok_or("LOCALAPPDATA non impostata")?;
    let dir = PathBuf::from(base).join("spritzer").join("oracle").join(ODP_VERSION);
    let dll = dir.join(ODP_DLL);
    if dll.is_file() {
        return Ok(dll);
    }
    let t0 = Instant::now();
    let r = crate::boundary::platform::http::get(ODP_URL, 32 << 20, 120_000).map_err(|e| {
        let msg = format!("download del driver Oracle da nuget.org non riuscito: {e}");
        trace::error(who, &msg, Some(t0.elapsed()));
        msg
    })?;
    trace::timed(who, &fill("download del driver Oracle da nuget.org ({})", &[&size(r.body.len() as u64, comma())]), t0.elapsed());
    let hash: String = {
        use sha2::{Digest, Sha256};
        Sha256::digest(&r.body).iter().map(|b| format!("{b:02x}")).collect()
    };
    if hash != ODP_SHA256 {
        let msg = "il driver Oracle scaricato non corrisponde a quello atteso (SHA-256): non usato";
        trace::error(who, msg, None);
        return Err(msg.into());
    }
    let data = crate::entity::zip::entry(&r.body, ODP_ENTRY, 32 << 20).ok_or("driver Oracle non trovato nel pacchetto NuGet")?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let tmp = dir.join(format!("{ODP_DLL}.part"));
    std::fs::write(&tmp, &data).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, &dll).map_err(|e| e.to_string())?;
    Ok(dll)
}

/// L'helper: accanto a spritzer.exe (pacchetto e build) o dove l'ha compilato build.rs.
fn helper_path() -> Result<PathBuf, String> {
    let next = std::env::current_exe().ok().and_then(|e| e.parent().map(|d| d.join(HELPER)));
    next.filter(|p| p.is_file())
        .or_else(|| option_env!("SPRITZER_ORACLE_HELPER").map(PathBuf::from).filter(|p| p.is_file()))
        .ok_or_else(|| format!("{HELPER} non trovato accanto a spritzer.exe"))
}

/// Processo helper avviato (con o senza connessione aperta).
struct Proc {
    child: Child,
    stdin: ChildStdin,
    /// Risposte dell'helper (non del catalogo) con l'istante d'arrivo.
    rx: Receiver<(Instant, Value)>,
    spawned: Instant,
    /// Connessione servita: la imposta chi prende il processo; le risposte del catalogo vanno lì.
    name: Arc<OnceLock<String>>,
    /// Richieste del catalogo senza risposta (se l'helper muore, finiscono con l'errore).
    cat_pending: Arc<AtomicUsize>,
}

/// Helper avviato in anticipo ([`prewarm`]) che aspetta una connessione.
static WARM: Mutex<Option<Proc>> = Mutex::new(None);
static WARMING: AtomicBool = AtomicBool::new(false);

impl Proc {
    fn spawn(who: &str) -> Result<Proc, String> {
        let dll = ensure_driver(who)?;
        let helper = helper_path()?;
        let mut cmd = Command::new(&helper);
        cmd.arg(&dll).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
        crate::boundary::platform::os::no_console(&mut cmd);
        let spawned = Instant::now();
        let mut child = cmd.spawn().map_err(|e| format!("{HELPER}: {e}"))?;
        let (Some(stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
            let _ = child.kill();
            return Err(DEAD.into());
        };
        let name: Arc<OnceLock<String>> = Arc::new(OnceLock::new());
        let cat_pending = Arc::new(AtomicUsize::new(0));
        let (tx, rx) = channel();
        let (n2, p2) = (name.clone(), cat_pending.clone());
        let _ = std::thread::Builder::new().name("sql-oracle-out".into()).stack_size(256 << 10).spawn(move || {
            for line in BufReader::new(stdout).lines() {
                let Ok(line) = line else { break };
                let Ok(v) = serde_json::from_str::<Value>(&line) else { continue };
                if v["tag"].as_str() == Some("cat") {
                    p2.fetch_sub(1, Ordering::Relaxed);
                    if let Some(n) = n2.get() {
                        on_catalog(n, &v);
                    }
                    continue;
                }
                if tx.send((Instant::now(), v)).is_err() {
                    break;
                }
            }
            // Helper finito: le richieste del catalogo rimaste non avranno risposta.
            if let Some(n) = n2.get()
                && p2.load(Ordering::Relaxed) > 0
            {
                catalog::helper_gone(n, DEAD);
            }
        });
        Ok(Proc { child, stdin, rx, spawned, name, cat_pending })
    }

    fn alive(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }

    fn send(&mut self, v: &Value) -> Result<(), ()> {
        writeln!(self.stdin, "{v}").and_then(|_| self.stdin.flush()).map_err(|_| ())
    }

    /// Prossima risposta dell'helper e quando è arrivata. Con `cancel`, appena il flag si alza
    /// manda `cancel` (una volta).
    fn next_at(&mut self, cancel: Option<(&AtomicBool, &mut bool)>) -> Result<(Instant, Value), ()> {
        let mut cancel = cancel;
        loop {
            match self.rx.recv_timeout(Duration::from_millis(100)) {
                Ok(v) => return Ok(v),
                Err(RecvTimeoutError::Timeout) => {
                    if let Some((flag, sent)) = cancel.as_mut()
                        && !**sent
                        && flag.load(Ordering::Relaxed)
                    {
                        **sent = true;
                        let _ = self.send(&json!({ "op": "cancel" }));
                    }
                }
                Err(RecvTimeoutError::Disconnected) => return Err(()),
            }
        }
    }

    fn next(&mut self, cancel: Option<(&AtomicBool, &mut bool)>) -> Result<Value, ()> {
        self.next_at(cancel).map(|(_, v)| v)
    }
}

impl Drop for Proc {
    fn drop(&mut self) {
        let _ = self.send(&json!({ "op": "close" }));
        for _ in 0..40 {
            if matches!(self.child.try_wait(), Ok(Some(_))) {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Avvia in background un helper senza connessione, se non ce n'è già uno pronto: la prossima
/// connessione Oracle lo prende già avviato (scarica anche il driver, se manca). Da chiamare
/// appena si sceglie una connessione Oracle in un file `.sql`.
pub fn prewarm() {
    if lock(&WARM).as_mut().is_some_and(Proc::alive) || WARMING.swap(true, Ordering::AcqRel) {
        return;
    }
    let spawned = std::thread::Builder::new().name("sql-oracle-warm".into()).stack_size(256 << 10).spawn(|| {
        match Proc::spawn("") {
            Ok(mut p) => {
                trace::note("", tr("helper Oracle avviato in anticipo"));
                // Il driver caricato: l'helper è pronto per il login.
                match p.next_at(None) {
                    Ok((at, v)) if v["ev"].as_str() == Some("ready") => {
                        trace::timed("", tr("helper Oracle pronto (driver caricato)"), at.duration_since(p.spawned));
                        // Lo «ready» è già letto: chi prende il processo non deve aspettarlo.
                        *lock(&WARM) = Some(p);
                    }
                    Ok((_, v)) => trace::error("", &scrub_secrets(v["message"].as_str().unwrap_or(DEAD)), None),
                    Err(()) => trace::error("", DEAD, None),
                }
            }
            Err(e) => trace::error("", &fill("avvio in anticipo dell'helper Oracle: {}", &[&e]), None),
        }
        WARMING.store(false, Ordering::Release);
    });
    if spawned.is_err() {
        WARMING.store(false, Ordering::Release);
    }
}

/// Helper pronto preso da [`WARM`], se vivo (il suo «ready» l'ha già letto [`prewarm`]). Se
/// l'avvio in anticipo è in corso lo si aspetta: è partito prima, quindi è pronto prima di un
/// processo nuovo.
fn take_warm() -> Option<Proc> {
    let t0 = Instant::now();
    while WARMING.load(Ordering::Acquire) && lock(&WARM).is_none() && t0.elapsed() < Duration::from_secs(60) {
        std::thread::sleep(Duration::from_millis(50));
    }
    let mut p = lock(&WARM).take()?;
    p.alive().then_some(p)
}

/// Processo helper con la connessione aperta.
struct Session {
    p: Proc,
    version: String,
}

/// Errore di un'istruzione (la sessione resta) o dell'helper (la sessione è persa).
enum Fail {
    Stmt(String),
    Dead(String),
}

impl Session {
    /// Avvia l'helper (o prende quello avviato in anticipo) e apre la connessione con la stringa
    /// [`ORACLE_NET_SCHEME`] (password compresa, che passa all'helper solo su stdin). `name` =
    /// connessione servita (le risposte del catalogo vanno lì; `None` per la prova); le fasi con
    /// i tempi vanno nella traccia e in `notes` (per i Messaggi del primo lavoro).
    fn start(cs: &str, name: Option<&str>, notes: &mut Vec<String>) -> Result<Session, String> {
        let who = name.unwrap_or("");
        let attrs = parse_attrs(cs.strip_prefix(ORACLE_NET_SCHEME).unwrap_or(cs));
        let get = |k: &str| attrs.iter().find(|(a, _)| a.eq_ignore_ascii_case(k)).map(|(_, v)| v.clone()).unwrap_or_default();
        let target = endpoint(cs);
        let c = comma();
        let mut p = match take_warm() {
            Some(p) => {
                trace::note(who, tr("helper Oracle già avviato in anticipo"));
                notes.push(tr("Helper Oracle già pronto (avviato in anticipo).").to_string());
                p
            }
            None => {
                let t0 = Instant::now();
                let mut p = Proc::spawn(who)?;
                let (at, v) = p.next_at(None).map_err(|_| DEAD.to_string())?;
                if v["ev"].as_str() != Some("ready") {
                    let msg = scrub_secrets(v["message"].as_str().unwrap_or(DEAD));
                    trace::error(who, &fill("avvio dell'helper Oracle: {}", &[&msg]), Some(t0.elapsed()));
                    return Err(msg);
                }
                let took = at.duration_since(p.spawned);
                trace::timed(who, tr("avvio dell'helper Oracle (processo .NET e driver)"), took);
                notes.push(fill("Helper Oracle avviato in {}", &[&elapsed_label(took.as_millis(), c)]));
                p
            }
        };
        if let Some(n) = name {
            let _ = p.name.set(n.to_string());
        }
        let t0 = Instant::now();
        p.send(&json!({ "op": "open", "dataSource": get("DS"), "user": get("UID"), "password": get("PWD") })).map_err(|_| DEAD.to_string())?;
        let v = p.next(None).map_err(|_| DEAD.to_string())?;
        let took = t0.elapsed();
        match v["ev"].as_str() {
            Some("opened") => {
                trace::timed(who, &fill("login {}", &[&target]), took);
                notes.push(fill("Connessione a {} in {}", &[&target, &elapsed_label(took.as_millis(), c)]));
                Ok(Session { p, version: v["version"].as_str().unwrap_or_default().to_string() })
            }
            _ => {
                let msg = scrub_secrets(v["message"].as_str().unwrap_or(DEAD));
                trace::error(who, &fill("login {}: {}", &[&target, &msg]), Some(took));
                Err(msg)
            }
        }
    }

    /// Eventi di `run`/`more` fino a `end`: colonne, righe, fine del result set (e, per `run`,
    /// l'esito dell'istruzione). Restituisce se il risultato è rimasto aperto.
    fn pump(&mut self, name: &str, job: u64, stmt: usize, cancel: &AtomicBool, t0: Option<Instant>) -> Result<bool, Fail> {
        let mut sent = false;
        loop {
            let v = self.p.next(Some((cancel, &mut sent))).map_err(|_| Fail::Dead(DEAD.into()))?;
            match v["ev"].as_str().unwrap_or("") {
                "columns" => {
                    let columns: Vec<Column> = v["cols"]
                        .as_array()
                        .map(|a| {
                            a.iter()
                                .map(|c| Column {
                                    name: c["name"].as_str().unwrap_or("").to_string(),
                                    type_name: c["type"].as_str().unwrap_or("").to_lowercase(),
                                    class: oracle_net_class(c["net"].as_str().unwrap_or("")),
                                })
                                .collect()
                        })
                        .unwrap_or_default();
                    emit(job, Ev::Columns { stmt, columns });
                }
                "rows" => {
                    let rows: Vec<Row> = v["rows"]
                        .as_array()
                        .map(|a| {
                            a.iter()
                                .map(|r| r.as_array().map(|cells| cells.iter().map(|c| c.as_str().map(Box::from)).collect::<Vec<_>>().into_boxed_slice()).unwrap_or_default())
                                .collect()
                        })
                        .unwrap_or_default();
                    if !rows.is_empty() {
                        emit(job, Ev::Rows { stmt, rows });
                    }
                }
                "end" => {
                    let n = v["rows"].as_i64().unwrap_or(-1);
                    let truncated = v["truncated"].as_bool().unwrap_or(false);
                    let more = v["more"].as_bool().unwrap_or(false);
                    let affected = v["affected"].as_i64().filter(|&a| a >= 0).map(|a| a as u64);
                    let rows = usize::try_from(n).ok();
                    // Dove va il tempo: esecuzione sul server o lettura delle righe.
                    let (exec, fetch) = (v["execMs"].as_u64().unwrap_or(0) as u128, v["fetchMs"].as_u64().unwrap_or(0) as u128);
                    let c = comma();
                    trace::note(
                        name,
                        &fill("query {}, istruzione {}: esecuzione {}, lettura di {} righe {}", &[&job.to_string(), &(stmt + 1).to_string(), &elapsed_label(exec, c), &count(rows.unwrap_or(0)), &elapsed_label(fetch, c)]),
                    );
                    if let Some(rows) = rows {
                        emit(job, Ev::SetEnd { stmt, rows, truncated, more });
                    }
                    if let Some(t0) = t0 {
                        emit(job, Ev::Done { stmt, rows, affected, truncated, elapsed_ms: t0.elapsed().as_millis() });
                    }
                    return Ok(more);
                }
                "error" => return Err(Fail::Stmt(scrub_secrets(v["message"].as_str().unwrap_or("errore")))),
                _ => {}
            }
        }
    }

    /// Manda una richiesta del catalogo (la risposta arriva al thread che legge l'output).
    fn catalog_request(&mut self, req: &Value) -> Result<(), ()> {
        self.p.cat_pending.fetch_add(1, Ordering::Relaxed);
        let r = self.p.send(req);
        if r.is_err() {
            self.p.cat_pending.fetch_sub(1, Ordering::Relaxed);
        }
        r
    }
}

fn text(x: &Value) -> String {
    x.as_str().unwrap_or("").to_string()
}

/// Risposta del catalogo dall'helper (thread che legge l'output): tabelle di tutti gli schemi
/// e colonne dello schema corrente (gli altri restano `lazy`), o le colonne di uno schema.
fn on_catalog(name: &str, v: &Value) {
    match v["ev"].as_str().unwrap_or("") {
        "catalog" => {
            let open_ms = v["openMs"].as_u64().unwrap_or(0);
            if open_ms > 0 {
                trace::timed(name, tr("login della seconda sessione (catalogo)"), Duration::from_millis(open_ms));
            }
            let tables: Vec<TableRow> = v["tables"]
                .as_array()
                .map(|a| a.iter().filter_map(|t| Some((text(&t[0]), text(&t[1]), TableKind::from_type(t[2].as_str()?)?))).collect())
                .unwrap_or_default();
            let columns: Vec<ColumnRow> = v["columns"].as_array().map(|a| a.iter().map(|c| (text(&c[0]), text(&c[1]), text(&c[2]), text(&c[3]))).collect()).unwrap_or_default();
            let schema = v["defaultSchema"].as_str().unwrap_or("");
            let cat = Catalog::build(tables, columns, schema, v["truncated"].as_bool().unwrap_or(false)).lazy_except(schema);
            catalog::finish(name, Ok(cat));
        }
        "schemaColumns" => {
            let schema = text(&v["schema"]);
            let rows: Vec<(String, String, String)> = v["columns"].as_array().map(|a| a.iter().map(|c| (text(&c[0]), text(&c[1]), text(&c[2]))).collect()).unwrap_or_default();
            catalog::finish_columns(name, &schema, Ok(rows));
        }
        _ => {
            let msg = scrub_secrets(v["message"].as_str().unwrap_or("errore"));
            if v["op"].as_str() == Some("columns") {
                catalog::finish_columns(name, &text(&v["schema"]), Err(msg));
            } else {
                catalog::finish(name, Err(msg));
            }
        }
    }
}

/// Prova della connessione: versione di Oracle o errore.
pub(super) fn try_open(cs: &str) -> Result<String, String> {
    Session::start(cs, None, &mut Vec::new()).map(|s| format!("Oracle {}", s.version))
}

pub(super) fn worker(name: String, generation: u64, cs: String, rx: Receiver<Cmd>) {
    let mut notes = Vec::new();
    let mut s = match Session::start(&cs, Some(&name), &mut notes) {
        Ok(s) => s,
        Err(e) => return fail_queued(&name, generation, &e, &rx),
    };
    drop(cs);
    let opened = Instant::now();
    let mut announced = false;
    // Lavoro e istruzione col risultato lasciato aperto nell'helper.
    let mut parked: Option<(u64, usize)> = None;
    let mut alive = true;
    while alive && let Ok(cmd) = rx.recv() {
        match cmd {
            Cmd::Close => break,
            Cmd::Run { job, stmts, limits, cancel } => {
                parked = None;
                if !announced {
                    announced = true;
                    emit(job, Ev::Connected(format!("Oracle {}", s.version)));
                    for text in &notes {
                        emit(job, Ev::Info { stmt: 0, text: text.clone() });
                    }
                }
                let last = stmts.len().saturating_sub(1);
                for (i, sql) in stmts.iter().enumerate() {
                    if cancel.load(Ordering::Relaxed) {
                        break;
                    }
                    let Limits { row_limit, timeout, max_cell } = limits;
                    let req = json!({ "op": "run", "sql": sql, "limit": row_limit, "maxCell": max_cell, "timeout": timeout, "canPark": i == last });
                    let r = if s.p.send(&req).is_err() { Err(Fail::Dead(DEAD.into())) } else { s.pump(&name, job, i, &cancel, Some(Instant::now())) };
                    match r {
                        Ok(true) => parked = Some((job, i)),
                        Ok(false) => {}
                        Err(Fail::Stmt(e)) => {
                            if !cancel.load(Ordering::Relaxed) {
                                emit(job, Ev::Error { stmt: i, message: e });
                            }
                            break;
                        }
                        Err(Fail::Dead(e)) => {
                            emit(job, Ev::Error { stmt: i, message: e });
                            alive = false;
                            break;
                        }
                    }
                }
                finish(job, cancel.load(Ordering::Relaxed));
            }
            Cmd::More { job, limits, cancel } => {
                if let Some((_, stmt)) = parked.take().filter(|&(j, _)| j == job) {
                    let req = json!({ "op": "more", "limit": limits.row_limit, "maxCell": limits.max_cell });
                    let r = if s.p.send(&req).is_err() { Err(Fail::Dead(DEAD.into())) } else { s.pump(&name, job, stmt, &cancel, None) };
                    match r {
                        Ok(true) => parked = Some((job, stmt)),
                        Ok(false) => {}
                        Err(Fail::Stmt(e)) => emit(job, Ev::Error { stmt, message: e }),
                        Err(Fail::Dead(e)) => {
                            emit(job, Ev::Error { stmt, message: e });
                            alive = false;
                        }
                    }
                } else {
                    emit(job, Ev::Error { stmt: 0, message: "il risultato non è più aperto: riesegui la query".into() });
                }
                finish(job, cancel.load(Ordering::Relaxed));
            }
            // Il catalogo non passa da questa coda di lavoro: l'helper lo legge su un'altra
            // sessione e la risposta la gestisce il thread dell'output.
            Cmd::Catalog => {
                let req = json!({ "op": "catalog", "maxTables": catalog::MAX_TABLES, "maxColumns": catalog::MAX_COLUMNS });
                if s.catalog_request(&req).is_err() {
                    catalog::finish(&name, Err(DEAD.into()));
                    alive = false;
                }
            }
            Cmd::Columns { schema } => {
                let req = json!({ "op": "columns", "schema": schema, "maxColumns": catalog::MAX_COLUMNS });
                if s.catalog_request(&req).is_err() {
                    catalog::finish_columns(&name, &schema, Err(DEAD.into()));
                    alive = false;
                }
            }
        }
    }
    drop(s);
    worker_end(&name, generation, opened);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Percorso completo senza database: driver scaricato da nuget.org (SHA-256), helper avviato,
    /// errore di connessione dal driver di Oracle senza la password.
    #[test]
    #[ignore = "rete: scarica il driver da nuget.org la prima volta"]
    fn unreachable_server_gives_a_scrubbed_error() {
        let r = try_open("oracle-net:DS=127.0.0.1:1/XE;UID=utente;PWD={Segreta;1}");
        let Err(e) = r else { panic!("{r:?}") };
        assert!(!e.contains("Segreta"), "{e}");
        assert!(!e.contains(DEAD), "{e}");
        eprintln!("{e}");
    }

    /// Helper avviato in anticipo: la connessione dopo lo prende già pronto (stesso errore di
    /// connessione, senza aspettare l'avvio del processo).
    #[test]
    #[ignore = "rete: scarica il driver da nuget.org la prima volta"]
    fn prewarmed_helper_is_taken_by_the_next_connection() {
        prewarm();
        let t0 = Instant::now();
        while lock(&WARM).is_none() && t0.elapsed() < Duration::from_secs(60) {
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(lock(&WARM).is_some());
        let mut notes = Vec::new();
        let r = Session::start("oracle-net:DS=127.0.0.1:1/XE;UID=u;PWD=p", None, &mut notes);
        assert!(r.is_err());
        assert!(lock(&WARM).is_none());
        assert!(notes.iter().any(|n| n.contains("anticipo")), "{notes:?}");
    }
}
