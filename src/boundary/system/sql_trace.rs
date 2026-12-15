//! Traccia delle connessioni SQL (scheda «Traccia» del pannello SQL e file di log): le voci
//! arrivano dai thread delle connessioni (ODBC, SQLite, helper di Oracle), dalle prove di
//! connessione, dal catalogo e dal download del driver di Oracle. Le ultime
//! [`CAPACITY`](crate::entity::sql_trace::CAPACITY) restano in memoria; ognuna si aggiunge anche a
//! `%LOCALAPPDATA%\spritzer\sql-trace.log` (oltre 1 MB il file diventa `sql-trace.old.log` e se ne
//! inizia uno nuovo). Mai password né stringhe di connessione intere: chi scrive passa testi già
//! ripuliti ([`crate::entity::sql_trace::endpoint`], `scrub_secrets`), e qui si ripulisce ancora.
//!
//! Formattazione e anello sono in src/entity/sql_trace.rs.

use super::{WAKER, lock};
use crate::control::input::Wake;
use crate::entity::sql::scrub_secrets;
use crate::entity::sql_trace::{Entry, Log};
use std::io::Write;
use std::path::PathBuf;
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Oltre questa dimensione il file di log ricomincia (il vecchio resta come `.old.log`).
const MAX_FILE: u64 = 1 << 20;

static LOG: LazyLock<Mutex<Log>> = LazyLock::new(|| Mutex::new(Log::default()));
/// Il file di log si scrive da un thread alla volta.
static FILE: Mutex<()> = Mutex::new(());

/// File di log della traccia.
pub fn log_path() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("spritzer").join("sql-trace.log"))
}

fn now_local_ms() -> i64 {
    let utc = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() as i64;
    utc + crate::boundary::platform::os::local_offset() * 1000
}

fn add(conn: &str, text: &str, ms: Option<u128>, error: bool) {
    let e = Entry { local_ms: now_local_ms(), conn: conn.to_string(), text: scrub_secrets(text), ms, error };
    append_file(&e.log_line());
    lock(&LOG).push(e);
    if let Some(w) = WAKER.get() {
        w.wake(Wake::Sql);
    }
}

/// Evento senza durata.
pub fn note(conn: &str, text: &str) {
    add(conn, text, None, false);
}

/// Operazione finita in `d`.
pub fn timed(conn: &str, text: &str, d: Duration) {
    add(conn, text, Some(d.as_millis()), false);
}

/// Errore (con la durata dell'operazione fallita, se c'è).
pub fn error(conn: &str, text: &str, d: Option<Duration>) {
    add(conn, text, d.map(|d| d.as_millis()), true);
}

/// Generazione della traccia: cambia a ogni voce (la UI rilegge solo allora).
pub fn generation() -> u64 {
    lock(&LOG).generation()
}

/// Righe della traccia (la più vecchia per prima) e generazione.
pub fn lines(decimal_comma: bool) -> (u64, Vec<(String, bool)>) {
    let log = lock(&LOG);
    (log.generation(), log.entries().map(|e| (e.line(decimal_comma), e.error)).collect())
}

fn append_file(line: &str) {
    let Some(path) = log_path() else { return };
    let _one = lock(&FILE);
    if std::fs::metadata(&path).is_ok_and(|m| m.len() > MAX_FILE) {
        let _ = std::fs::rename(&path, path.with_extension("old.log"));
    }
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
        let _ = writeln!(f, "{line}");
    }
}
