//! Esecuzione non bloccante per l'Analisi delle sessioni SQL (Session Browser).
//!
//! Apre una **connessione di monitoraggio dedicata** per la connessione attiva solo quando il
//! pannello Sessioni è visibile e la chiude immediatamente quando l'utente nasconde il pannello,
//! passa alle Risorse del database o chiude il foglio SQL. Così:
//! - non blocca né rallenta mai una query lunga nell'editor SQL accanto (anzi permette di vederne
//!   il piano in cache, le attese o di interromperla);
//! - quando il pannello Sessioni è chiuso ci sono zero thread e zero connessioni aperte.

use super::{LIFECYCLE, LOGIN_TIMEOUT, NEXT, STACK, WAKER, lock, oracle_native, trace};
use crate::control::input::Wake;
use crate::entity::i18n::{fill, tr};
use crate::entity::sql::{Engine, scrub_secrets};
use crate::entity::sql_sessions::{
    DetailPayload, DetailSpec, DetailTab, GridData, MainTab, PlanQueryKind, SessionKey, SessionRow,
    StatementBundle, detail_tab_spec, friendly_privilege_hint, is_missing_view_error, main_tab_sql,
    parse_long_ops, parse_oracle_plan, parse_sessions, parse_sqlserver_plan_xml, sessions_list_sql,
};
use crate::entity::sql_trace::{count, endpoint};
use odbc_api::{ConnectionOptions, Cursor, ResultSetMetadata};
use std::collections::HashMap;
use std::sync::LazyLock;
use std::sync::Mutex;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Instant;

/// Massimo numero di righe lette da una vista di sistema.
const MAX_MONITOR_ROWS: usize = 5_000;

/// Istantanea dello stato corrente del Session Browser per una connessione.
#[derive(Clone, Debug)]
pub struct MonitorSnapshot {
    pub loading_main: bool,
    pub loading_detail: bool,
    pub sessions: Vec<SessionRow>,
    pub main_grids: HashMap<MainTab, GridData>,
    pub main_error: Option<String>,
    pub detail_key: Option<SessionKey>,
    pub detail_tab: Option<DetailTab>,
    pub detail_data: Option<DetailPayload>,
    pub detail_error: Option<String>,
    pub rac_effective: bool,
    pub updated_at: Option<Instant>,
    pub version: u64,
}

impl Default for MonitorSnapshot {
    fn default() -> Self {
        Self {
            loading_main: false,
            loading_detail: false,
            sessions: Vec::new(),
            main_grids: HashMap::new(),
            main_error: None,
            detail_key: None,
            detail_tab: None,
            detail_data: None,
            detail_error: None,
            rac_effective: true,
            updated_at: None,
            version: 0,
        }
    }
}

enum MonCmd {
    Main {
        req_id: u64,
        engine: Engine,
        tab: MainTab,
        rac: bool,
    },
    Detail {
        req_id: u64,
        engine: Engine,
        tab: DetailTab,
        key: SessionKey,
        rac: bool,
    },
    Kill {
        engine: Engine,
        sql: String,
        tab: MainTab,
        rac: bool,
        main_req_id: u64,
    },
    Close,
}

struct MonWorker {
    generation: u64,
    tx: Sender<MonCmd>,
}

#[derive(Default)]
struct MonStore {
    workers: HashMap<String, MonWorker>,
    states: HashMap<String, MonitorSnapshot>,
    latest_main_req: HashMap<String, u64>,
    latest_detail_req: HashMap<String, u64>,
    kill_notices: HashMap<String, Result<String, String>>,
    rac_disabled_auto: HashMap<String, bool>,
}

static MON: LazyLock<Mutex<MonStore>> = LazyLock::new(|| Mutex::new(MonStore::default()));

fn wake() {
    if let Some(w) = WAKER.get() {
        w.wake(Wake::Sql);
    }
}

fn decorate_error(engine: Engine, raw: &str) -> String {
    let clean = scrub_secrets(raw);
    if let Some(hint) = friendly_privilege_hint(engine, &clean) {
        format!("{hint}\n\n{clean}")
    } else {
        clean
    }
}

/// La sessione di monitoraggio per `name` è già aperta?
pub fn is_open(name: &str) -> bool {
    lock(&MON).workers.contains_key(name.trim())
}

/// Legge l'istantanea corrente per la connessione `name`.
pub fn snapshot(name: &str) -> MonitorSnapshot {
    lock(&MON).states.get(name.trim()).cloned().unwrap_or_default()
}

/// Preleva e rimuove l'ultimo esito di un comando Kill/Disconnect per `name`.
pub fn take_kill_notice(name: &str) -> Option<Result<String, String>> {
    lock(&MON).kill_notices.remove(name.trim())
}

/// Chiude la sessione di monitoraggio della connessione `name` e libera lo stato.
pub fn close(name: &str) {
    let key = name.trim();
    let mut st = lock(&MON);
    st.latest_main_req.remove(key);
    st.latest_detail_req.remove(key);
    if let Some(s) = st.states.get_mut(key) {
        s.loading_main = false;
        s.loading_detail = false;
    }
    if let Some(w) = st.workers.remove(key) {
        drop(st);
        trace::note(key, tr("chiusura sessione di monitoraggio richiesta"));
        let _ = w.tx.send(MonCmd::Close);
    }
}

/// Chiude tutte le sessioni di monitoraggio aperte.
pub fn close_all() {
    let names: Vec<String> = lock(&MON).workers.keys().cloned().collect();
    for n in names {
        close(&n);
    }
}

fn ensure_worker(st: &mut MonStore, name: &str, connect: Option<String>) -> Result<(), String> {
    if st.workers.contains_key(name) {
        return Ok(());
    }
    let Some(cs) = connect else {
        return Err(tr("connessione di monitoraggio non aperta").into());
    };
    let (tx, rx) = channel();
    let generation = NEXT.fetch_add(1, Ordering::Relaxed);
    let owned = name.to_string();
    trace::note(name, &fill("avvio sessione di monitoraggio: {}", &[&endpoint(&cs)]));
    let native = oracle_native::is_oracle(&cs);
    let body: Box<dyn FnOnce() + Send> = if native {
        Box::new(move || oracle_worker(owned, generation, cs, rx))
    } else {
        Box::new(move || odbc_worker(owned, generation, cs, rx))
    };
    std::thread::Builder::new()
        .name(format!("sql-mon-{name}"))
        .stack_size(STACK)
        .spawn(body)
        .map_err(|e| e.to_string())?;
    st.workers.insert(name.to_string(), MonWorker { generation, tx });
    Ok(())
}

/// Richiede l'aggiornamento della scheda principale `tab` (`Sessions`, `Locks`, `RbsUsage`, `Waits`).
pub fn refresh_main(
    name: &str,
    engine: Engine,
    connect: Option<String>,
    tab: MainTab,
    rac: bool,
) -> Result<(), String> {
    let key = name.trim();
    let mut st = lock(&MON);
    ensure_worker(&mut st, key, connect)?;
    let req_id = NEXT.fetch_add(1, Ordering::Relaxed);
    let rac = rac && !st.rac_disabled_auto.get(key).copied().unwrap_or(false);
    st.latest_main_req.insert(key.to_string(), req_id);
    {
        let snap = st.states.entry(key.to_string()).or_default();
        snap.loading_main = true;
        snap.main_error = None;
        snap.rac_effective = rac;
        snap.version = snap.version.wrapping_add(1);
    }
    if let Some(w) = st.workers.get(key)
        && w.tx.send(MonCmd::Main { req_id, engine, tab, rac }).is_err()
    {
        st.workers.remove(key);
        return Err(tr("la sessione di monitoraggio si è chiusa").into());
    }
    Ok(())
}

/// Richiede il caricamento della scheda di dettaglio `tab` per la sessione `session_key`.
pub fn fetch_detail(
    name: &str,
    engine: Engine,
    connect: Option<String>,
    tab: DetailTab,
    session_key: SessionKey,
    rac: bool,
) -> Result<(), String> {
    let key = name.trim();
    let mut st = lock(&MON);
    ensure_worker(&mut st, key, connect)?;
    let req_id = NEXT.fetch_add(1, Ordering::Relaxed);
    let rac = rac && !st.rac_disabled_auto.get(key).copied().unwrap_or(false);
    st.latest_detail_req.insert(key.to_string(), req_id);
    {
        let snap = st.states.entry(key.to_string()).or_default();
        snap.loading_detail = true;
        snap.detail_error = None;
        snap.detail_key = Some(session_key.clone());
        snap.detail_tab = Some(tab);
        snap.version = snap.version.wrapping_add(1);
    }
    if let Some(w) = st.workers.get(key)
        && w.tx
            .send(MonCmd::Detail {
                req_id,
                engine,
                tab,
                key: session_key,
                rac,
            })
            .is_err()
    {
        st.workers.remove(key);
        return Err(tr("la sessione di monitoraggio si è chiusa").into());
    }
    Ok(())
}

/// Invia un comando validato di Kill o Disconnect sulla sessione di monitoraggio, seguito da un
/// rinfresco automatico della scheda principale `tab`.
pub fn run_kill(
    name: &str,
    engine: Engine,
    connect: Option<String>,
    sql: String,
    tab: MainTab,
    rac: bool,
) -> Result<(), String> {
    let key = name.trim();
    let mut st = lock(&MON);
    ensure_worker(&mut st, key, connect)?;
    let main_req_id = NEXT.fetch_add(1, Ordering::Relaxed);
    let rac = rac && !st.rac_disabled_auto.get(key).copied().unwrap_or(false);
    st.latest_main_req.insert(key.to_string(), main_req_id);
    {
        let snap = st.states.entry(key.to_string()).or_default();
        snap.loading_main = true;
        snap.version = snap.version.wrapping_add(1);
    }
    if let Some(w) = st.workers.get(key)
        && w.tx
            .send(MonCmd::Kill {
                engine,
                sql,
                tab,
                rac,
                main_req_id,
            })
            .is_err()
    {
        st.workers.remove(key);
        return Err(tr("la sessione di monitoraggio si è chiusa").into());
    }
    Ok(())
}

fn worker_fail_login(name: &str, generation: u64, msg: &str) {
    let mut st = lock(&MON);
    if st.workers.get(name).is_some_and(|w| w.generation == generation) {
        st.workers.remove(name);
    }
    let snap = st.states.entry(name.to_string()).or_default();
    snap.loading_main = false;
    snap.loading_detail = false;
    snap.main_error = Some(msg.to_string());
    snap.version = snap.version.wrapping_add(1);
    drop(st);
    wake();
}

fn worker_cleanup(name: &str, generation: u64, opened: Instant) {
    let mut st = lock(&MON);
    if st.workers.get(name).is_some_and(|w| w.generation == generation) {
        st.workers.remove(name);
    }
    if let Some(snap) = st.states.get_mut(name) {
        snap.loading_main = false;
        snap.loading_detail = false;
        snap.version = snap.version.wrapping_add(1);
    }
    drop(st);
    trace::timed(name, tr("sessione di monitoraggio chiusa (aperta per)"), opened.elapsed());
    wake();
}

// ============================================================================
// Esecuzione dei comandi tramite un backend astratto (Oracle nativo o ODBC)
// ============================================================================

trait Backend {
    fn query(&self, sql: &str, max: usize) -> Result<Vec<Vec<String>>, (String, bool)>;
    fn execute(&self, sql: &str) -> Result<(), (String, bool)>;
}

fn handle_cmd<B: Backend>(name: &str, generation: u64, backend: &B, cmd: MonCmd) -> bool {
    let mut dead = false;
    match cmd {
        MonCmd::Close => return true,
        MonCmd::Main { req_id, engine, tab, rac } => {
            if lock(&MON).latest_main_req.get(name).copied() != Some(req_id) {
                return false;
            }
            let t0 = Instant::now();
            let (res, used_rac, fell_back) = exec_main(backend, engine, tab, rac, &mut dead);
            let mut st = lock(&MON);
            if st.workers.get(name).is_some_and(|w| w.generation != generation)
                || st.latest_main_req.get(name).copied() != Some(req_id)
            {
                return dead;
            }
            if fell_back {
                st.rac_disabled_auto.insert(name.to_string(), true);
            }
            let snap = st.states.entry(name.to_string()).or_default();
            snap.loading_main = false;
            snap.rac_effective = used_rac;
            match res {
                Ok(MainOutcome::Sessions(rows)) => {
                    let n = rows.len();
                    snap.sessions = rows;
                    snap.main_error = None;
                    snap.updated_at = Some(Instant::now());
                    snap.version = snap.version.wrapping_add(1);
                    drop(st);
                    trace::timed(name, &fill("sessioni lette: {}", &[&count(n)]), t0.elapsed());
                }
                Ok(MainOutcome::Grid(grid)) => {
                    let n = grid.rows.len();
                    snap.main_grids.insert(tab, grid);
                    snap.main_error = None;
                    snap.updated_at = Some(Instant::now());
                    snap.version = snap.version.wrapping_add(1);
                    drop(st);
                    trace::timed(name, &format!("{}: {}", tab.label(), count(n)), t0.elapsed());
                }
                Err(e) => {
                    let msg = decorate_error(engine, &e);
                    snap.main_error = Some(msg.clone());
                    snap.version = snap.version.wrapping_add(1);
                    drop(st);
                    trace::error(name, &format!("monitor {}: {}", tab.label(), scrub_secrets(&e)), Some(t0.elapsed()));
                }
            }
            wake();
        }
        MonCmd::Detail {
            req_id,
            engine,
            tab,
            key,
            rac,
        } => {
            if lock(&MON).latest_detail_req.get(name).copied() != Some(req_id) {
                return false;
            }
            let t0 = Instant::now();
            let res = exec_detail(backend, engine, tab, &key, rac, &mut dead);
            let mut st = lock(&MON);
            if st.workers.get(name).is_some_and(|w| w.generation != generation)
                || st.latest_detail_req.get(name).copied() != Some(req_id)
            {
                return dead;
            }
            let snap = st.states.entry(name.to_string()).or_default();
            snap.loading_detail = false;
            snap.detail_key = Some(key);
            snap.detail_tab = Some(tab);
            match res {
                Ok(payload) => {
                    snap.detail_data = Some(payload);
                    snap.detail_error = None;
                    snap.version = snap.version.wrapping_add(1);
                    drop(st);
                    trace::timed(name, &format!("dettaglio {}", tab.full_label()), t0.elapsed());
                }
                Err(e) => {
                    snap.detail_data = None;
                    snap.detail_error = Some(decorate_error(engine, &e));
                    snap.version = snap.version.wrapping_add(1);
                    drop(st);
                    trace::error(name, &format!("dettaglio {}: {}", tab.full_label(), scrub_secrets(&e)), Some(t0.elapsed()));
                }
            }
            wake();
        }
        MonCmd::Kill {
            engine,
            sql,
            tab,
            rac,
            main_req_id,
        } => {
            let t0 = Instant::now();
            let kill_res = backend.execute(&sql);
            match kill_res {
                Ok(()) => {
                    trace::timed(name, &format!("azione sessione: {sql}"), t0.elapsed());
                    lock(&MON)
                        .kill_notices
                        .insert(name.to_string(), Ok(fill("Comando eseguito: {}", &[&sql])));
                }
                Err((e, d)) => {
                    dead = d;
                    let msg = decorate_error(engine, &e);
                    trace::error(name, &format!("azione sessione fallita ({sql}): {}", scrub_secrets(&e)), Some(t0.elapsed()));
                    lock(&MON).kill_notices.insert(name.to_string(), Err(msg));
                }
            }
            wake();
            if !dead {
                return handle_cmd(
                    name,
                    generation,
                    backend,
                    MonCmd::Main {
                        req_id: main_req_id,
                        engine,
                        tab,
                        rac,
                    },
                );
            } else {
                let mut st = lock(&MON);
                if let Some(snap) = st.states.get_mut(name) {
                    snap.loading_main = false;
                    snap.version = snap.version.wrapping_add(1);
                }
                drop(st);
                wake();
            }
        }
    }
    dead
}

enum MainOutcome {
    Sessions(Vec<SessionRow>),
    Grid(GridData),
}

fn exec_main<B: Backend>(
    backend: &B,
    engine: Engine,
    tab: MainTab,
    rac: bool,
    dead: &mut bool,
) -> (Result<MainOutcome, String>, bool, bool) {
    let attempt = |use_rac: bool, dead_flag: &mut bool| -> Result<MainOutcome, String> {
        match tab {
            MainTab::Sessions => {
                let sql = sessions_list_sql(engine, use_rac)?;
                let rows = backend.query(&sql, MAX_MONITOR_ROWS).map_err(|(e, d)| {
                    *dead_flag = d;
                    e
                })?;
                Ok(MainOutcome::Sessions(parse_sessions(&rows)))
            }
            other => {
                let (columns, sql) = main_tab_sql(engine, other, use_rac)?;
                let rows = backend.query(&sql, MAX_MONITOR_ROWS).map_err(|(e, d)| {
                    *dead_flag = d;
                    e
                })?;
                Ok(MainOutcome::Grid(GridData { columns, rows }))
            }
        }
    };

    match attempt(rac, dead) {
        Ok(v) => (Ok(v), rac, false),
        Err(e) if engine == Engine::Oracle && rac && !*dead && is_missing_view_error(&e) => {
            // Fallback trasparente da GV$ a V$ se le viste RAC non sono accessibili.
            match attempt(false, dead) {
                Ok(v) => (Ok(v), false, true),
                Err(e2) => (Err(e2), false, false),
            }
        }
        Err(e) => (Err(e), rac, false),
    }
}

fn exec_detail<B: Backend>(
    backend: &B,
    engine: Engine,
    tab: DetailTab,
    key: &SessionKey,
    rac: bool,
    dead: &mut bool,
) -> Result<DetailPayload, String> {
    let run = |use_rac: bool, dead_flag: &mut bool| -> Result<DetailPayload, String> {
        let spec = detail_tab_spec(engine, tab, key, use_rac)?;
        match spec {
            DetailSpec::SingleRowKv { labels, sql } => {
                let rows = backend.query(&sql, 1).map_err(|(e, d)| {
                    *dead_flag = d;
                    e
                })?;
                let first = rows.into_iter().next().unwrap_or_default();
                let kvs = labels
                    .into_iter()
                    .enumerate()
                    .map(|(i, lbl)| (lbl, first.get(i).cloned().unwrap_or_default()))
                    .collect();
                Ok(DetailPayload::KeyValues(kvs))
            }
            DetailSpec::TwoColKv { sql } => {
                let rows = backend.query(&sql, MAX_MONITOR_ROWS).map_err(|(e, d)| {
                    *dead_flag = d;
                    e
                })?;
                let kvs = rows
                    .into_iter()
                    .map(|r| {
                        let k = r.first().cloned().unwrap_or_default();
                        let v = r.get(1).cloned().unwrap_or_default();
                        (k, v)
                    })
                    .collect();
                Ok(DetailPayload::KeyValues(kvs))
            }
            DetailSpec::Grid { columns, sql } => {
                let rows = backend.query(&sql, MAX_MONITOR_ROWS).map_err(|(e, d)| {
                    *dead_flag = d;
                    e
                })?;
                Ok(DetailPayload::Grid(GridData { columns, rows }))
            }
            DetailSpec::LongOps { sql } => {
                let rows = backend.query(&sql, 500).map_err(|(e, d)| {
                    *dead_flag = d;
                    e
                })?;
                Ok(DetailPayload::LongOps(parse_long_ops(&rows)))
            }
            DetailSpec::Statement {
                sql_text_query,
                plan_query,
                info_labels,
                info_query,
                no_plan_note,
            } => {
                let piece_rows = backend.query(&sql_text_query, 4_000).map_err(|(e, d)| {
                    *dead_flag = d;
                    e
                })?;
                let mut sql_text = String::new();
                for r in piece_rows {
                    if let Some(piece) = r.first() {
                        sql_text.push_str(piece);
                    }
                }
                let mut plan = Vec::new();
                let mut plan_note = no_plan_note;
                if let Some(pq) = plan_query {
                    match pq {
                        PlanQueryKind::OracleSqlPlan(psql) => {
                            if let Ok(prows) = backend.query(&psql, 2_000) {
                                plan = parse_oracle_plan(&prows);
                            }
                        }
                        PlanQueryKind::SqlServerXml(xsql) => {
                            if let Ok(xrows) = backend.query(&xsql, 1)
                                && let Some(xml) = xrows.first().and_then(|r| r.first())
                            {
                                plan = parse_sqlserver_plan_xml(xml);
                            }
                        }
                    }
                }
                if plan.is_empty() && plan_note.is_none() {
                    plan_note = Some(if sql_text.trim().is_empty() {
                        tr("Nessuna istruzione attiva o in cache per questa sessione.").into()
                    } else {
                        tr("Nessun piano di esecuzione trovato in cache per questo cursore.").into()
                    });
                }
                let mut info = Vec::new();
                if let Some(isql) = info_query
                    && let Ok(irows) = backend.query(&isql, 1)
                    && let Some(first) = irows.into_iter().next()
                {
                    info = info_labels
                        .into_iter()
                        .enumerate()
                        .map(|(i, lbl)| (lbl, first.get(i).cloned().unwrap_or_default()))
                        .collect();
                }
                Ok(DetailPayload::Statement(StatementBundle {
                    sql_text,
                    plan,
                    plan_note,
                    info,
                }))
            }
        }
    };

    match run(rac, dead) {
        Ok(p) => Ok(p),
        Err(e) if engine == Engine::Oracle && rac && !*dead && is_missing_view_error(&e) => run(false, dead),
        Err(e) => Err(e),
    }
}

// ============================================================================
// Worker Oracle nativo e Worker ODBC
// ============================================================================

impl Backend for oracle_native::Monitor {
    fn query(&self, sql: &str, max: usize) -> Result<Vec<Vec<String>>, (String, bool)> {
        oracle_native::Monitor::query(self, sql, max)
    }

    fn execute(&self, sql: &str) -> Result<(), (String, bool)> {
        oracle_native::Monitor::execute(self, sql)
    }
}

fn oracle_worker(name: String, generation: u64, cs: String, rx: Receiver<MonCmd>) {
    let target = endpoint(&cs);
    let t0 = Instant::now();
    let mon = oracle_native::Monitor::open(&cs);
    drop(cs);
    let mon = match mon {
        Ok(m) => m,
        Err(e) => {
            trace::error(&name, &fill("login monitor {}: {}", &[&target, &e]), Some(t0.elapsed()));
            return worker_fail_login(&name, generation, &e);
        }
    };
    trace::timed(&name, &fill("login monitor {}", &[&target]), t0.elapsed());
    let opened = Instant::now();
    while let Ok(cmd) = rx.recv() {
        if handle_cmd(&name, generation, &mon, cmd) {
            break;
        }
    }
    mon.close();
    worker_cleanup(&name, generation, opened);
}

struct OdbcMonitor<'a>(&'a odbc_api::Connection<'a>);

impl Backend for OdbcMonitor<'_> {
    fn query(&self, sql: &str, max: usize) -> Result<Vec<Vec<String>>, (String, bool)> {
        let mut out = Vec::new();
        let Some(mut cur) = self.0.execute(sql, (), Some(15)).map_err(odbc_err)? else {
            return Ok(out);
        };
        let cols = usize::try_from(cur.num_result_cols().map_err(odbc_err)?).unwrap_or(0);
        let mut buf = Vec::new();
        while out.len() < max
            && let Some(mut row) = cur.next_row().map_err(odbc_err)?
        {
            let mut r = Vec::with_capacity(cols);
            for c in 1..=cols {
                let some = row.get_wide_text(c as u16, &mut buf).map_err(odbc_err)?;
                r.push(if some { String::from_utf16_lossy(&buf) } else { String::new() });
            }
            out.push(r);
        }
        Ok(out)
    }

    fn execute(&self, sql: &str) -> Result<(), (String, bool)> {
        let _ = self.0.execute(sql, (), Some(15)).map_err(odbc_err)?;
        Ok(())
    }
}

fn odbc_err(e: odbc_api::Error) -> (String, bool) {
    let s = scrub_secrets(&e.to_string());
    let u = s.to_ascii_uppercase();
    let dead = u.contains("08S01") || u.contains("08003") || u.contains("COMMUNICATION LINK FAILURE");
    (s, dead)
}

fn odbc_worker(name: String, generation: u64, cs: String, rx: Receiver<MonCmd>) {
    let opts = ConnectionOptions {
        login_timeout_sec: Some(LOGIN_TIMEOUT),
        ..Default::default()
    };
    let target = endpoint(&cs);
    let life = lock(&LIFECYCLE);
    let t0 = Instant::now();
    let conn = odbc_api::environment().and_then(|env| env.connect_with_connection_string(&cs, opts));
    let took = t0.elapsed();
    drop(life);
    drop(cs);
    let conn = match conn {
        Ok(c) => c,
        Err(e) => {
            let msg = scrub_secrets(&e.to_string());
            trace::error(&name, &fill("login monitor {}: {}", &[&target, &msg]), Some(took));
            return worker_fail_login(&name, generation, &msg);
        }
    };
    let _ = conn.set_autocommit(true);
    trace::timed(&name, &fill("login monitor {}", &[&target]), took);
    let opened = Instant::now();
    let mon = OdbcMonitor(&conn);
    while let Ok(cmd) = rx.recv() {
        if handle_cmd(&name, generation, &mon, cmd) {
            break;
        }
    }
    let life = lock(&LIFECYCLE);
    drop(conn);
    drop(life);
    worker_cleanup(&name, generation, opened);
}
