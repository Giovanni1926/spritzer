//! SQLite incorporato (feature di Cargo `sqlite`, crate `rusqlite` con la libreria compilata
//! dentro l'eseguibile): una connessione `sqlite` senza driver ODBC apre il file direttamente.
//!
//! Stesso modello del thread ODBC di src/boundary/system/sql.rs: un thread per connessione
//! aperta, comandi dalla stessa coda, stessi eventi ([`Ev`]) a blocchi di righe, quindi griglia e
//! messaggi non cambiano. «Annulla» interrompe davvero l'istruzione in corso (progress handler di
//! SQLite che guarda il flag del lavoro). Il catalogo viene da `sqlite_master` e
//! `pragma table_info`.

use super::Cmd;
use std::path::{Path, PathBuf};
use std::sync::mpsc::Receiver;

/// Connessione fallita o SQLite non disponibile: i lavori in coda finiscono con l'errore e il
/// thread si toglie dal registro (come il thread ODBC).
fn fail(name: &str, generation: u64, msg: &str, rx: &Receiver<Cmd>) {
    super::trace::error(name, &crate::entity::i18n::fill("apertura di SQLite: {}", &[msg]), None);
    super::fail_queued(name, generation, msg, rx);
}

#[cfg(not(feature = "sqlite"))]
const MISSING: &str = "SQLite incorporato non è compreso in questa build (feature `sqlite`): usa un driver ODBC per SQLite.";

#[cfg(not(feature = "sqlite"))]
pub(super) fn worker(name: String, generation: u64, _path: PathBuf, rx: Receiver<Cmd>) {
    fail(&name, generation, MISSING, &rx);
}

#[cfg(not(feature = "sqlite"))]
pub(super) fn try_open(_path: &Path) -> Result<String, String> {
    Err(MISSING.into())
}

#[cfg(feature = "sqlite")]
pub(super) use imp::{try_open, worker};

#[cfg(feature = "sqlite")]
mod imp {
    use super::super::catalog::{MAX_COLUMNS, MAX_TABLES};
    use super::super::{Cmd, Ev, Limits, Row, catalog, emit, finish};
    use super::{Path, PathBuf, Receiver, fail};
    use crate::entity::i18n::fill;
    use crate::entity::sql::{ColClass, Column, TokKind, lex, modifies_data};
    use crate::entity::sql_catalog::{Catalog, TableKind};
    use rusqlite::types::ValueRef;
    use rusqlite::{Connection, OpenFlags};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::{Duration, Instant};

    /// Righe per blocco consegnato alla UI.
    const BATCH_ROWS: usize = 256;
    /// Istruzioni della macchina virtuale di SQLite fra due controlli di «Annulla».
    const PROGRESS_OPS: i32 = 10_000;

    fn label() -> String {
        format!("SQLite {}", rusqlite::version())
    }

    /// Apre il file (deve esistere: un percorso sbagliato non crea un database vuoto).
    fn open(path: &Path) -> Result<Connection, String> {
        if !path.is_file() {
            return Err(fill("Il file del database SQLite non esiste: {}", &[&path.display().to_string()]));
        }
        let flags = OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_URI | OpenFlags::SQLITE_OPEN_NO_MUTEX;
        let conn = Connection::open_with_flags(path, flags).map_err(|e| e.to_string())?;
        // Database bloccato da un altro processo: si aspetta un po' prima dell'errore.
        let _ = conn.busy_timeout(Duration::from_secs(5));
        // Un file che non è un database dà errore solo alla prima lettura.
        conn.query_row("SELECT count(*) FROM sqlite_master", [], |_| Ok(())).map_err(|e| e.to_string())?;
        Ok(conn)
    }

    /// Prova della connessione: versione di SQLite o errore.
    pub fn try_open(path: &Path) -> Result<String, String> {
        open(path).map(|_| label())
    }

    pub fn worker(name: String, generation: u64, path: PathBuf, rx: Receiver<Cmd>) {
        let t0 = Instant::now();
        let mut conn = match open(&path) {
            Ok(c) => c,
            Err(e) => return fail(&name, generation, &e, &rx),
        };
        let took = t0.elapsed();
        super::super::trace::timed(&name, &fill("apertura di {}", &[&path.display().to_string()]), took);
        let note = fill("Connessione a {} in {}", &[&path.display().to_string(), &crate::entity::sql::elapsed_label(took.as_millis(), super::super::comma())]);
        let opened = Instant::now();
        let mut announced = false;
        while let Ok(cmd) = rx.recv() {
            match cmd {
                Cmd::Run { job, stmts, limits, cancel } => {
                    if !announced {
                        announced = true;
                        emit(job, Ev::Connected(label()));
                        emit(job, Ev::Info { stmt: 0, text: note.clone() });
                    }
                    let flag = cancel.clone();
                    let _ = conn.progress_handler(PROGRESS_OPS, Some(move || flag.load(Ordering::Relaxed)));
                    for (i, sql) in stmts.iter().enumerate() {
                        if cancel.load(Ordering::Relaxed) {
                            break;
                        }
                        if let Err(e) = run_statement(&conn, job, i, sql, limits, &cancel) {
                            emit(job, Ev::Error { stmt: i, message: e });
                            break;
                        }
                    }
                    let _ = conn.progress_handler(0, None::<fn() -> bool>);
                    finish(job, cancel.load(Ordering::Relaxed));
                }
                // SQLite legge fino al limite in una volta: non lascia risultati aperti.
                Cmd::More { job, cancel, .. } => {
                    emit(job, Ev::Error { stmt: 0, message: "il risultato non è più aperto: riesegui la query".into() });
                    finish(job, cancel.load(Ordering::Relaxed));
                }
                Cmd::Catalog => catalog::finish(&name, load_catalog(&conn).map_err(|e| e.to_string())),
                Cmd::Columns { .. } => {}
                Cmd::Close => break,
            }
        }
        drop(conn);
        super::super::worker_end(&name, generation, opened);
    }

    /// Classe di rappresentazione dal tipo dichiarato (regole di affinità di SQLite, più date e
    /// booleani per nome).
    pub fn decl_class(decl: &str) -> Option<ColClass> {
        let d = decl.to_ascii_uppercase();
        if d.is_empty() {
            return None;
        }
        Some(if d.contains("BOOL") {
            ColClass::Bool
        } else if d.contains("DATE") || d.contains("TIME") {
            ColClass::DateTime
        } else if d.contains("INT") {
            ColClass::Int
        } else if d.contains("CHAR") || d.contains("CLOB") || d.contains("TEXT") {
            ColClass::Text
        } else if d.contains("BLOB") {
            ColClass::Binary
        } else if d.contains("REAL") || d.contains("FLOA") || d.contains("DOUB") {
            ColClass::Float
        } else if d.contains("DEC") || d.contains("NUM") {
            ColClass::Decimal
        } else {
            ColClass::Text
        })
    }

    /// Classe e nome del tipo da un valore (colonne senza tipo dichiarato: espressioni).
    fn value_class(v: ValueRef<'_>) -> Option<(ColClass, &'static str)> {
        match v {
            ValueRef::Null => None,
            ValueRef::Integer(_) => Some((ColClass::Int, "integer")),
            ValueRef::Real(_) => Some((ColClass::Float, "real")),
            ValueRef::Text(_) => Some((ColClass::Text, "text")),
            ValueRef::Blob(_) => Some((ColClass::Binary, "blob")),
        }
    }

    /// Valore in testo come lo mostra la griglia: numeri come SQLite, testo al più `max`
    /// caratteri (poi `…`), blob in esadecimale `0x…`.
    pub fn value_text(v: ValueRef<'_>, max: usize) -> Option<Box<str>> {
        let s = match v {
            ValueRef::Null => return None,
            ValueRef::Integer(i) => i.to_string(),
            ValueRef::Real(f) if f.fract() == 0.0 && f.abs() < 1e15 => format!("{f:.1}"),
            ValueRef::Real(f) => f.to_string(),
            ValueRef::Text(t) => {
                let s = String::from_utf8_lossy(t);
                match s.char_indices().nth(max) {
                    Some((i, _)) => format!("{}…", &s[..i]),
                    None => s.into_owned(),
                }
            }
            ValueRef::Blob(b) => {
                let n = (max / 2).max(1);
                let mut s = String::with_capacity(2 + b.len().min(n) * 2 + 3);
                s.push_str("0x");
                for x in b.iter().take(n) {
                    s.push_str(&format!("{x:02X}"));
                }
                if b.len() > n {
                    s.push('…');
                }
                s
            }
        };
        Some(s.into_boxed_str())
    }

    /// L'istruzione cambia righe (il conteggio di SQLite vale solo per queste, non per il DDL).
    fn is_dml(sql: &str) -> bool {
        let first = lex(sql, false).into_iter().find(|t| t.kind == TokKind::Word).map(|t| sql[t.range].to_ascii_lowercase());
        match first.as_deref() {
            Some("insert" | "update" | "delete" | "replace" | "upsert") => true,
            Some("with") => modifies_data(sql),
            _ => false,
        }
    }

    fn row_of(r: &rusqlite::Row<'_>, n: usize, max: usize) -> Row {
        (0..n).map(|k| r.get_ref(k).ok().and_then(|v| value_text(v, max))).collect::<Vec<_>>().into_boxed_slice()
    }

    fn run_statement(conn: &Connection, job: u64, i: usize, sql: &str, limits: Limits, cancel: &AtomicBool) -> Result<(), String> {
        let t0 = Instant::now();
        let err = |e: rusqlite::Error| if cancel.load(Ordering::Relaxed) { "interrotta".to_string() } else { e.to_string() };
        let before = conn.total_changes();
        let mut stmt = conn.prepare(sql).map_err(err)?;
        let n = stmt.column_count();
        if n == 0 {
            stmt.raw_execute().map_err(err)?;
            let affected = is_dml(sql).then(|| conn.total_changes().saturating_sub(before));
            emit(job, Ev::Done { stmt: i, rows: None, affected, truncated: false, elapsed_ms: t0.elapsed().as_millis() });
            return Ok(());
        }
        let names: Vec<String> = stmt.column_names().map(str::to_string).collect();
        let decls: Vec<String> = stmt.columns().map(|c| c.decl_type().unwrap_or_default().to_string()).collect();
        let mut rows = stmt.raw_query();
        // La prima riga si legge prima delle colonne: dà il tipo alle espressioni senza tipo.
        let mut batch: Vec<Row> = Vec::new();
        let mut guessed: Vec<Option<(ColClass, &'static str)>> = vec![None; n];
        if let Some(r) = rows.next().map_err(err)? {
            for (k, g) in guessed.iter_mut().enumerate() {
                *g = r.get_ref(k).ok().and_then(value_class);
            }
            batch.push(row_of(r, n, limits.max_cell));
        }
        let columns: Vec<Column> = names
            .into_iter()
            .zip(decls)
            .zip(guessed)
            .map(|((name, decl), g)| match decl_class(&decl) {
                Some(class) => Column { name, type_name: decl.to_lowercase(), class },
                None => Column { name, type_name: g.map_or("", |g| g.1).to_string(), class: g.map_or(ColClass::Text, |g| g.0) },
            })
            .collect();
        emit(job, Ev::Columns { stmt: i, columns });
        let mut total = batch.len();
        let mut truncated = false;
        if total > 0 {
            loop {
                if total >= limits.row_limit {
                    // Al limite: c'è almeno un'altra riga?
                    truncated = rows.next().map_err(err)?.is_some();
                    break;
                }
                let Some(r) = rows.next().map_err(err)? else { break };
                batch.push(row_of(r, n, limits.max_cell));
                total += 1;
                if batch.len() >= BATCH_ROWS {
                    emit(job, Ev::Rows { stmt: i, rows: std::mem::take(&mut batch) });
                    if cancel.load(Ordering::Relaxed) {
                        break;
                    }
                }
            }
        }
        if !batch.is_empty() {
            emit(job, Ev::Rows { stmt: i, rows: batch });
        }
        emit(job, Ev::SetEnd { stmt: i, rows: total, truncated, more: false });
        emit(job, Ev::Done { stmt: i, rows: Some(total), affected: None, truncated, elapsed_ms: t0.elapsed().as_millis() });
        Ok(())
    }

    /// Identificatore SQLite tra virgolette doppie.
    fn q(s: &str) -> String {
        format!("\"{}\"", s.replace('"', "\"\""))
    }

    /// Catalogo: per ogni database collegato (`main`, `temp`, `ATTACH`) tabelle e viste di
    /// `sqlite_master` (senza quelle interne `sqlite_…`) e le loro colonne.
    pub fn load_catalog(conn: &Connection) -> rusqlite::Result<Catalog> {
        let dbs: Vec<String> = conn.prepare("PRAGMA database_list")?.query_map([], |r| r.get::<_, String>(1))?.collect::<Result<_, _>>()?;
        let mut tables = Vec::new();
        let mut columns = Vec::new();
        let mut truncated = false;
        'dbs: for db in dbs {
            let sql = format!("SELECT name, type FROM {}.sqlite_master WHERE type IN ('table', 'view') AND name NOT LIKE 'sqlite!_%' ESCAPE '!' ORDER BY name", q(&db));
            let list: Vec<(String, String)> = conn.prepare(&sql)?.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_, _>>()?;
            for (t, ty) in list {
                if tables.len() >= MAX_TABLES {
                    truncated = true;
                    break 'dbs;
                }
                let kind = TableKind::from_type(&ty).unwrap_or(TableKind::Table);
                let info = format!("PRAGMA {}.table_info({})", q(&db), q(&t));
                // Una vista rotta (tabella sparita) dà errore: resta senza colonne.
                if let Ok(mut st) = conn.prepare(&info)
                    && let Ok(cols) = st.query_map([], |r| Ok((r.get::<_, String>(1)?, r.get::<_, Option<String>>(2)?)))
                {
                    for (c, ty) in cols.flatten() {
                        if columns.len() >= MAX_COLUMNS {
                            truncated = true;
                            break;
                        }
                        columns.push((db.clone(), t.clone(), c, ty.unwrap_or_default().to_lowercase()));
                    }
                }
                tables.push((db.clone(), t, kind));
            }
        }
        Ok(Catalog::build(tables, columns, "main", truncated))
    }
}

#[cfg(all(test, feature = "sqlite"))]
mod tests {
    use super::super::{Ev, Limits, Row, close, run, take};
    use super::imp::{decl_class, value_text};
    use crate::entity::sql::ColClass;
    use rusqlite::types::ValueRef;
    use std::time::{Duration, Instant};

    fn wait(job: u64) -> Vec<Ev> {
        let t0 = Instant::now();
        let mut all = Vec::new();
        while t0.elapsed() < Duration::from_secs(30) {
            let evs = take(job);
            let done = evs.iter().any(|e| matches!(e, Ev::Finished { .. }));
            all.extend(evs);
            if done {
                return all;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        panic!("lavoro {job} non finito: {all:?}");
    }

    fn rows(evs: &[Ev], stmt: usize) -> Vec<Row> {
        evs.iter().filter_map(|e| if let Ev::Rows { stmt: s, rows } = e { (*s == stmt).then_some(rows.clone()) } else { None }).flatten().collect()
    }

    #[test]
    fn values_and_types() {
        assert_eq!(value_text(ValueRef::Integer(42), 10).as_deref(), Some("42"));
        assert_eq!(value_text(ValueRef::Real(2.0), 10).as_deref(), Some("2.0"));
        assert_eq!(value_text(ValueRef::Real(2.5), 10).as_deref(), Some("2.5"));
        assert_eq!(value_text(ValueRef::Text("àbcdef".as_bytes()), 3).as_deref(), Some("àbc…"));
        assert_eq!(value_text(ValueRef::Blob(&[1, 0xAB, 3]), 4).as_deref(), Some("0x01AB…"));
        assert_eq!(value_text(ValueRef::Null, 4), None);
        assert_eq!(decl_class("INTEGER"), Some(ColClass::Int));
        assert_eq!(decl_class("varchar(20)"), Some(ColClass::Text));
        assert_eq!(decl_class("DATETIME"), Some(ColClass::DateTime));
        assert_eq!(decl_class("decimal(10,2)"), Some(ColClass::Decimal));
        assert_eq!(decl_class(""), None);
    }

    /// Percorso completo con un file temporaneo: DDL, righe toccate, risultato con NULL e limite,
    /// tipi dedotti per le espressioni, errore SQL, catalogo, file inesistente.
    #[test]
    fn sqlite_end_to_end() {
        let dir = std::env::temp_dir().join(format!("spritzer-sqlite-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("prova.db");
        let _ = std::fs::remove_file(&file);
        rusqlite::Connection::open(&file).unwrap().execute_batch("CREATE TABLE vuota(x)").unwrap();
        let cs = format!("{}{}", crate::entity::sql_catalog::SQLITE_SCHEME, file.display());
        let limits = Limits { row_limit: 2, timeout: 0, max_cell: 100 };
        let stmts = vec![
            "CREATE TABLE clienti(id INTEGER PRIMARY KEY, nome TEXT, saldo REAL)".to_string(),
            "INSERT INTO clienti(nome, saldo) VALUES ('uno', 1.5), (NULL, 2), ('tre', 3)".to_string(),
            "CREATE VIEW v_clienti AS SELECT id, nome FROM clienti".to_string(),
            "SELECT id, nome, saldo, id * 2 AS doppio FROM clienti ORDER BY id".to_string(),
            "SELECT * FROM inesistente".to_string(),
            "SELECT 'mai eseguita'".to_string(),
        ];
        let job = run("test-sqlite", Some(cs.clone()), stmts, limits).unwrap();
        let evs = wait(job);
        assert!(matches!(&evs[0], Ev::Connected(s) if s.starts_with("SQLite 3.")), "{evs:?}");
        assert!(evs.iter().any(|e| matches!(e, Ev::Done { stmt: 0, rows: None, affected: None, .. })), "{evs:?}");
        assert!(evs.iter().any(|e| matches!(e, Ev::Done { stmt: 1, affected: Some(3), .. })), "{evs:?}");
        let Some(Ev::Columns { columns, .. }) = evs.iter().find(|e| matches!(e, Ev::Columns { stmt: 3, .. })) else { panic!("{evs:?}") };
        let cols: Vec<(&str, &str, ColClass)> = columns.iter().map(|c| (c.name.as_str(), c.type_name.as_str(), c.class)).collect();
        assert_eq!(cols, [("id", "integer", ColClass::Int), ("nome", "text", ColClass::Text), ("saldo", "real", ColClass::Float), ("doppio", "integer", ColClass::Int)]);
        let r = rows(&evs, 3);
        assert_eq!(r.len(), 2);
        assert_eq!(r[0].iter().map(|v| v.as_deref()).collect::<Vec<_>>(), [Some("1"), Some("uno"), Some("1.5"), Some("2")]);
        assert_eq!(r[1][1], None);
        assert_eq!(r[1][2].as_deref(), Some("2.0"));
        assert!(evs.iter().any(|e| matches!(e, Ev::Done { stmt: 3, rows: Some(2), truncated: true, .. })), "{evs:?}");
        assert!(evs.iter().any(|e| matches!(e, Ev::Error { stmt: 4, message } if message.contains("inesistente"))), "{evs:?}");
        assert!(!evs.iter().any(|e| matches!(e, Ev::Columns { stmt: 5, .. })));
        assert!(matches!(evs.last(), Some(Ev::Finished { cancelled: false })));

        // Catalogo sulla connessione già aperta.
        use super::super::catalog::{State, request, state};
        request("test-sqlite", None).unwrap();
        let t0 = Instant::now();
        let st = loop {
            match state("test-sqlite") {
                Some(State::Loading) | None if t0.elapsed() < Duration::from_secs(30) => std::thread::sleep(Duration::from_millis(20)),
                other => break other,
            }
        };
        let Some(State::Ready(cat)) = st else { panic!("{st:?}") };
        assert_eq!(cat.schemas.len(), 1);
        assert_eq!(cat.schemas[0].name, "main");
        let names: Vec<&str> = cat.schemas[0].tables.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(names, ["clienti", "v_clienti", "vuota"]);
        let (_, t) = cat.find_table(None, "clienti").unwrap();
        assert_eq!(t.columns.iter().map(|c| (c.name.as_str(), c.type_name.as_str())).collect::<Vec<_>>(), [("id", "integer"), ("nome", "text"), ("saldo", "real")]);
        assert_eq!(cat.find_table(None, "v_clienti").unwrap().1.kind, crate::entity::sql_catalog::TableKind::View);
        close("test-sqlite");

        // Prova della connessione e file inesistente.
        assert!(super::super::try_connect(&cs).unwrap().starts_with("SQLite"));
        let missing = format!("{}{}", crate::entity::sql_catalog::SQLITE_SCHEME, dir.join("manca.db").display());
        assert!(super::super::try_connect(&missing).is_err());
        let job = run("test-sqlite-manca", Some(missing), vec!["select 1".into()], limits).unwrap();
        let evs = wait(job);
        assert!(evs.iter().any(|e| matches!(e, Ev::Error { message, .. } if message.contains("manca.db"))), "{evs:?}");
        assert!(!dir.join("manca.db").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// «Annulla» interrompe una query lunga senza righe (progress handler).
    #[test]
    fn sqlite_cancel_interrupts() {
        let dir = std::env::temp_dir().join(format!("spritzer-sqlite-c-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("c.db");
        rusqlite::Connection::open(&file).unwrap().execute_batch("SELECT 1").unwrap();
        let cs = format!("{}{}", crate::entity::sql_catalog::SQLITE_SCHEME, file.display());
        let limits = Limits { row_limit: 10, timeout: 0, max_cell: 100 };
        let slow = "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n) SELECT count(*) FROM n".to_string();
        let job = run("test-sqlite-cancel", Some(cs), vec![slow, "select 2".into()], limits).unwrap();
        std::thread::sleep(Duration::from_millis(300));
        super::super::cancel(job);
        let evs = wait(job);
        close("test-sqlite-cancel");
        let _ = std::fs::remove_dir_all(&dir);
        assert!(matches!(evs.last(), Some(Ev::Finished { cancelled: true })), "{evs:?}");
        assert!(evs.iter().any(|e| matches!(e, Ev::Error { stmt: 0, message } if message == "interrotta")), "{evs:?}");
    }
}
