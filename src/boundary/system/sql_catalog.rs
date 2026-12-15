//! Catalogo delle connessioni SQL per l'explorer del database e il completamento: lo legge il
//! thread della connessione (comando `Cmd::Catalog`, dopo i lavori già in coda), l'esito resta in
//! una cache per nome di connessione e la UI viene svegliata con `Wake::Sql`.
//!
//! ODBC: `SQLTables` (tabelle e viste) e `SQLColumns`, portabili fra i driver. SQLite incorporato:
//! `sqlite_master` e `pragma table_info` (src/boundary/system/sql_sqlite.rs). Il modello è in
//! src/entity/sql_catalog.rs.

use super::{Cmd, WAKER, WORKERS, ensure_worker, lock, trace};
use crate::control::input::Wake;
use crate::entity::i18n::{fill, tr};
use crate::entity::sql::scrub_secrets;
use crate::entity::sql_catalog::{Catalog, ColumnRow, TableKind, TableRow};
use crate::entity::sql_trace::count;
use odbc_api::parameter::VarCharArray;
use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Instant;

/// Tabelle e colonne lette al massimo (database con migliaia di tabelle di sistema).
pub const MAX_TABLES: usize = 20_000;
pub const MAX_COLUMNS: usize = 200_000;

/// Stato del catalogo di una connessione.
#[derive(Clone, Debug)]
pub enum State {
    Loading,
    Ready(Arc<Catalog>),
    Failed(String),
}

static STATES: LazyLock<Mutex<HashMap<String, State>>> = LazyLock::new(|| Mutex::new(HashMap::new()));
/// Quando è stato chiesto il catalogo di ogni connessione (per la durata nella traccia).
static ASKED: LazyLock<Mutex<HashMap<String, Instant>>> = LazyLock::new(|| Mutex::new(HashMap::new()));
/// Colonne di schemi `lazy` chieste e non ancora arrivate: (connessione, schema) → quando.
static COLUMNS: LazyLock<Mutex<HashMap<(String, String), Instant>>> = LazyLock::new(|| Mutex::new(HashMap::new()));

/// Stato del catalogo della connessione `name` (`None` = mai chiesto).
pub fn state(name: &str) -> Option<State> {
    lock(&STATES).get(name).cloned()
}

/// Catalogo pronto della connessione `name`, se c'è (per il completamento).
pub fn ready(name: &str) -> Option<Arc<Catalog>> {
    match state(name)? {
        State::Ready(c) => Some(c),
        _ => None,
    }
}

/// Chiede di (ri)leggere il catalogo della connessione `name`. Se non è aperta serve `connect`
/// (stringa di connessione completa, come per [`super::run`]): la connessione resta poi aperta
/// per le query.
pub fn request(name: &str, connect: Option<String>) -> Result<(), String> {
    let mut workers = lock(&WORKERS);
    ensure_worker(&mut workers, name, connect)?;
    lock(&STATES).insert(name.to_string(), State::Loading);
    if workers[name].tx.send(Cmd::Catalog).is_err() {
        workers.remove(name);
        lock(&STATES).remove(name);
        return Err("la connessione si è chiusa".into());
    }
    drop(workers);
    lock(&ASKED).insert(name.to_string(), Instant::now());
    lock(&COLUMNS).retain(|(n, _), _| n != name);
    trace::note(name, tr("catalogo richiesto"));
    Ok(())
}

/// Esito della lettura (dal thread della connessione): in cache, e la UI si sveglia.
pub(super) fn finish(name: &str, res: Result<Catalog, String>) {
    let took = lock(&ASKED).remove(name).map(|t| t.elapsed());
    let st = match res {
        Ok(c) => {
            let mut text = fill("catalogo: {} tabelle e viste, {} colonne", &[&count(c.table_count()), &count(c.column_count())]);
            let lazy = c.schemas.iter().filter(|s| s.lazy).count();
            if lazy > 0 {
                text.push_str(&fill(" (colonne di altri {} schemi all'espansione)", &[&count(lazy)]));
            }
            if c.truncated {
                text.push_str(tr(" (troncato)"));
            }
            trace::timed(name, &text, took.unwrap_or_default());
            State::Ready(Arc::new(c))
        }
        Err(e) => {
            trace::error(name, &fill("catalogo: {}", &[&e]), took);
            State::Failed(e)
        }
    };
    lock(&STATES).insert(name.to_string(), st);
    if let Some(w) = WAKER.get() {
        w.wake(Wake::Sql);
    }
}

/// Chiede le colonne dello schema `schema`, rimasto `lazy` nel catalogo pronto della connessione
/// `name` (aperta): arrivano con `Wake::Sql` nel catalogo. Una richiesta alla volta per schema.
pub fn request_columns(name: &str, schema: &str) {
    let lazy = ready(name).is_some_and(|c| c.schemas.iter().any(|s| s.name == schema && s.lazy));
    if !lazy {
        return;
    }
    let key = (name.to_string(), schema.to_string());
    if lock(&COLUMNS).contains_key(&key) {
        return;
    }
    let workers = lock(&WORKERS);
    let Some(w) = workers.get(name) else { return };
    if w.tx.send(Cmd::Columns { schema: schema.to_string() }).is_ok() {
        drop(workers);
        lock(&COLUMNS).insert(key, Instant::now());
        trace::note(name, &fill("colonne dello schema {} richieste", &[schema]));
    }
}

/// Colonne di uno schema `lazy` arrivate (righe tabella, colonna, tipo): si uniscono al catalogo.
pub(super) fn finish_columns(name: &str, schema: &str, res: Result<Vec<(String, String, String)>, String>) {
    let took = lock(&COLUMNS).remove(&(name.to_string(), schema.to_string())).map(|t| t.elapsed());
    match res {
        Ok(rows) => {
            trace::timed(name, &fill("colonne dello schema {}: {}", &[schema, &count(rows.len())]), took.unwrap_or_default());
            let mut states = lock(&STATES);
            if let Some(State::Ready(c)) = states.get(name).cloned() {
                let merged = c.with_columns(schema, rows);
                states.insert(name.to_string(), State::Ready(Arc::new(merged)));
            }
        }
        // Il catalogo resta com'è (lo schema resta `lazy`: si potrà riprovare).
        Err(e) => trace::error(name, &fill("colonne dello schema {}: {}", &[schema, &e]), took),
    }
    if let Some(w) = WAKER.get() {
        w.wake(Wake::Sql);
    }
}

/// Il processo che leggeva il catalogo di `name` è finito con richieste in sospeso: il catalogo in
/// lettura finisce con l'errore `msg` e le richieste di colonne si dimenticano (si potranno rifare).
pub(super) fn helper_gone(name: &str, msg: &str) {
    lock(&COLUMNS).retain(|(n, _), _| n != name);
    if matches!(state(name), Some(State::Loading)) {
        finish(name, Err(msg.to_string()));
    }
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

/// Catalogo via ODBC: tabelle e viste del catalogo corrente (poi, se vuoto, senza filtro del
/// catalogo), poi le colonne con gli stessi filtri.
pub(super) fn load_odbc(conn: &odbc_api::Connection<'_>) -> Result<Catalog, String> {
    let err = |e: odbc_api::Error| scrub_secrets(&e.to_string());
    let current = conn.current_catalog().unwrap_or_default();
    let mut attempts: Vec<(String, &str)> = vec![(current.clone(), "%")];
    if !current.is_empty() {
        attempts.push((String::new(), "%"));
    }
    attempts.push((String::new(), ""));
    let mut tables: Vec<TableRow> = Vec::new();
    let mut truncated = false;
    let mut used: Option<(String, &str)> = None;
    let mut last_err = None;
    for (cat, schema) in attempts {
        let it = match conn.tables(&cat, schema, "%", "TABLE,VIEW") {
            Ok(it) => it,
            Err(e) => {
                last_err = Some(err(e));
                continue;
            }
        };
        for row in it {
            let row = row.map_err(err)?;
            let Some(kind) = TableKind::from_type(&text(&row.table_type)) else { continue };
            if tables.len() >= MAX_TABLES {
                truncated = true;
                break;
            }
            tables.push((text(&row.schema), text(&row.table), kind));
        }
        if !tables.is_empty() {
            used = Some((cat, schema));
            break;
        }
    }
    let Some((cat, schema)) = used else {
        return match last_err {
            Some(e) => Err(e),
            None => Ok(Catalog::default()),
        };
    };
    let mut columns: Vec<ColumnRow> = Vec::new();
    // Driver che non sanno elencare le colonne di tutte le tabelle insieme: l'albero resta con le
    // sole tabelle (l'errore non è fatale).
    if let Ok(it) = conn.columns(&cat, schema, "%", "%") {
        for row in it {
            let Ok(row) = row else { break };
            if columns.len() >= MAX_COLUMNS {
                truncated = true;
                break;
            }
            let ty = type_label(&text(&row.type_name), row.column_size.into_opt(), row.decimal_digits.into_opt());
            columns.push((text(&row.schema), text(&row.table), text(&row.column_name), ty));
        }
    }
    Ok(Catalog::build(tables, columns, "", truncated))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn column_type_labels() {
        assert_eq!(type_label("VARCHAR", Some(50), None), "varchar(50)");
        assert_eq!(type_label("nvarchar", Some(1 << 30), None), "nvarchar");
        assert_eq!(type_label("decimal", Some(12), Some(2)), "decimal(12,2)");
        assert_eq!(type_label("INTEGER", Some(10), Some(0)), "integer");
        assert_eq!(type_label("numeric(5,1)", Some(5), Some(1)), "numeric(5,1)");
    }

    /// ODBC reale: catalogo di una cartella di CSV con il driver di testo di Access (se c'è).
    #[cfg(windows)]
    #[test]
    fn csv_catalog_with_text_driver_if_installed() {
        use std::time::{Duration, Instant};
        let Some(driver) = super::super::drivers().unwrap_or_default().into_iter().find(|d| d.starts_with("Microsoft Access Text Driver")) else {
            eprintln!("driver di testo non installato: test saltato");
            return;
        };
        let dir = std::env::temp_dir().join(format!("spritzer-sqlcat-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("clienti.csv"), "id,nome\n1,uno\n").unwrap();
        std::fs::write(dir.join("ordini.csv"), "id,cliente,importo\n1,1,2.5\n").unwrap();
        let cs = format!("Driver={{{driver}}};DBQ={};Extensions=csv", dir.display());
        request("test-catalogo-csv", Some(cs)).unwrap();
        let t0 = Instant::now();
        let st = loop {
            match state("test-catalogo-csv") {
                Some(State::Loading) | None if t0.elapsed() < Duration::from_secs(60) => std::thread::sleep(Duration::from_millis(50)),
                other => break other,
            }
        };
        super::super::close("test-catalogo-csv");
        let _ = std::fs::remove_dir_all(&dir);
        let Some(State::Ready(cat)) = st else { panic!("{st:?}") };
        let (_, t) = cat.find_table(None, "ordini.csv").unwrap_or_else(|| panic!("{cat:?}"));
        assert_eq!(t.columns.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), ["id", "cliente", "importo"]);
        assert!(cat.find_table(None, "clienti.csv").is_some());
    }
}
