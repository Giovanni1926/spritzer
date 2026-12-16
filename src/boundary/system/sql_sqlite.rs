//! SQLite incorporato (feature di Cargo `sqlite`, crate `rusqlite` con la libreria compilata
//! dentro l'eseguibile): una connessione `sqlite` senza driver ODBC apre il file direttamente.
//!
//! Stesso modello del thread ODBC di src/boundary/system/sql.rs: un thread per connessione
//! aperta, comandi dalla stessa coda, stessi eventi ([`Ev`]) a blocchi di righe, quindi griglia e
//! messaggi non cambiano. «Annulla» interrompe davvero l'istruzione in corso (progress handler di
//! SQLite che guarda il flag del lavoro). Il catalogo viene da `pragma database_list`,
//! `sqlite_master` del database aperto e `pragma table_info` della tabella aperta.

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
    use super::super::catalog::{MAX_COLUMNS, Rows};
    use super::super::{Cmd, Ev, Limits, Row, catalog, emit, finish};
    use super::{Path, PathBuf, Receiver, fail};
    use crate::entity::i18n::fill;
    use crate::entity::sql::{ColClass, Column, TokKind, lex, modifies_data};
    use crate::entity::sql::Engine;
    use crate::entity::sql_catalog::{Answer, Branch, ObjKind, PAGE, Page, Schemas};
    use crate::entity::sql_objects::{PageQuery, definition_queries, page_sql};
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
        catalog::bind(generation);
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
        let mut in_tx = false;
        while let Ok(cmd) = rx.recv() {
            match cmd {
                Cmd::Run { job, stmts, limits, cancel } => {
                    if !announced {
                        announced = true;
                        emit(job, Ev::Connected(label()));
                        emit(job, Ev::Info { stmt: 0, text: note.clone() });
                    }
                    if limits.autocommit {
                        if in_tx || !conn.is_autocommit() {
                            if let Err(e) = conn.execute_batch("COMMIT") {
                                emit(job, Ev::Error { stmt: 0, message: e.to_string() });
                                finish(job, false);
                                continue;
                            }
                            in_tx = false;
                        }
                    } else if !limits.batch_commit && !in_tx {
                        if let Err(e) = conn.execute_batch("BEGIN") {
                            emit(job, Ev::Error { stmt: 0, message: e.to_string() });
                            finish(job, false);
                            continue;
                        }
                        in_tx = true;
                    }
                    let flag = cancel.clone();
                    let _ = conn.progress_handler(PROGRESS_OPS, Some(move || flag.load(Ordering::Relaxed)));
                    let step = if limits.batch == 0 { stmts.len().max(1) } else { limits.batch.max(1) };
                    let total_blocks = stmts.len().div_ceil(step).max(1);
                    'blocks: for (bi, chunk) in stmts.chunks(step).enumerate() {
                        if cancel.load(Ordering::Relaxed) {
                            break;
                        }
                        if total_blocks > 1 {
                            emit(job, Ev::Batch { index: bi + 1, total: total_blocks });
                        }
                        if !limits.autocommit && limits.batch_commit && !in_tx {
                            if let Err(e) = conn.execute_batch("BEGIN") {
                                emit(job, Ev::Error { stmt: bi * step, message: e.to_string() });
                                break;
                            }
                            in_tx = true;
                        }
                        let base = bi * step;
                        for (off, sql) in chunk.iter().enumerate() {
                            let i = base + off;
                            if cancel.load(Ordering::Relaxed) {
                                break 'blocks;
                            }
                            if let Err(e) = run_statement(&conn, job, i, sql, limits, &cancel) {
                                emit(job, Ev::Error { stmt: i, message: e });
                                if !limits.autocommit && limits.batch_commit {
                                    let _ = conn.execute_batch("ROLLBACK");
                                    in_tx = false;
                                }
                                break 'blocks;
                            }
                        }
                        if !limits.autocommit && limits.batch_commit {
                            if let Err(e) = conn.execute_batch("COMMIT") {
                                let stmt = base + chunk.len().saturating_sub(1);
                                emit(job, Ev::Error { stmt, message: e.to_string() });
                                let _ = conn.execute_batch("ROLLBACK");
                                in_tx = false;
                                break;
                            }
                            in_tx = false;
                        }
                        if bi + 1 < total_blocks && limits.pause_ms > 0 {
                            super::super::pause_between_blocks(&cancel, limits.pause_ms);
                        }
                    }
                    if cancel.load(Ordering::Relaxed) && !limits.autocommit && limits.batch_commit && in_tx {
                        let _ = conn.execute_batch("ROLLBACK");
                        in_tx = false;
                    }
                    if in_tx && conn.is_autocommit() {
                        in_tx = false;
                    }
                    let _ = conn.progress_handler(0, None::<fn() -> bool>);
                    finish(job, cancel.load(Ordering::Relaxed));
                }
                Cmd::Commit { job } => {
                    let result = if in_tx || !conn.is_autocommit() {
                        conn.execute_batch("COMMIT").map_err(|e| e.to_string())
                    } else {
                        Err("autocommit attivo: niente da confermare".to_string())
                    };
                    if result.is_ok() {
                        in_tx = false;
                    }
                    emit(job, Ev::Tx { commit: true, error: result.err() });
                    finish(job, false);
                }
                Cmd::Rollback { job } => {
                    let result = if in_tx || !conn.is_autocommit() {
                        conn.execute_batch("ROLLBACK").map_err(|e| e.to_string())
                    } else {
                        Err("autocommit attivo: niente da annullare".to_string())
                    };
                    in_tx = false;
                    emit(job, Ev::Tx { commit: false, error: result.err() });
                    finish(job, false);
                }
                // SQLite legge fino al limite in una volta: non lascia risultati aperti.
                Cmd::More { job, cancel, .. } => {
                    emit(job, Ev::Error { stmt: 0, message: "il risultato non è più aperto: riesegui la query".into() });
                    finish(job, cancel.load(Ordering::Relaxed));
                }
                Cmd::Catalog => catalog::finish(&name, load_schemas(&conn).map_err(|e| e.to_string())),
                Cmd::Branch(b) => catalog::finish_branch(&name, &b, load_branch(&conn, &b)),
                Cmd::Close => break,
            }
        }
        if in_tx || !conn.is_autocommit() {
            let _ = conn.execute_batch("ROLLBACK");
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

    /// Gli «schemi» di SQLite: i database collegati (`main`, `temp` se usato, `ATTACH`).
    fn load_schemas(conn: &Connection) -> rusqlite::Result<Schemas> {
        let names = conn.prepare("PRAGMA database_list")?.query_map([], |r| r.get::<_, String>(1))?.collect::<Result<_, _>>()?;
        Ok(Schemas { names, default: "main".into(), engine: Engine::Sqlite })
    }

    /// Righe in testo di una query del catalogo, al più `max`.
    fn texts(conn: &Connection, sql: &str, max: usize) -> rusqlite::Result<Rows> {
        let mut st = conn.prepare(sql)?;
        let n = st.column_count();
        let rows = st.query_map([], |r| (0..n).map(|k| r.get::<_, Option<String>>(k)).collect::<rusqlite::Result<Vec<_>>>())?;
        rows.take(max).collect()
    }

    /// Una pagina di voci di tipo `kind` del database `db` (`sqlite_master`, senza quelle interne).
    fn page(conn: &Connection, db: &str, kind: ObjKind, filter: &str, prefix: bool, offset: usize) -> rusqlite::Result<Page> {
        let q = PageQuery { schema: db, kind, filter, prefix, offset, limit: PAGE + 1, own: "" };
        let Some(sql) = page_sql(Engine::Sqlite, &q) else { return Ok(Page::default()) };
        Ok(catalog::page_from(texts(conn, &sql, PAGE + 1)?, kind))
    }

    /// Legge un ramo del catalogo (non gli schemi).
    fn load_branch(conn: &Connection, b: &Branch) -> Result<Answer, String> {
        let e = |e: rusqlite::Error| e.to_string();
        match b {
            Branch::Objects { schema, kind, filter, offset } => page(conn, schema, *kind, filter, false, *offset).map(Answer::Page).map_err(e),
            Branch::Lookup { schema, prefix } => catalog::lookup(Engine::Sqlite, |k| page(conn, schema, k, prefix, true, 0)).map(Answer::Page).map_err(e),
            Branch::Columns { schema, table } => load_columns(conn, schema, table).map(Answer::Columns).map_err(e),
            Branch::Definition { schema, kind, name } => {
                catalog::definition(definition_queries(Engine::Sqlite, schema, *kind, name, ""), |sql, max| texts(conn, sql, max).map_err(e), catalog::no_definition).map(Answer::Text)
            }
            Branch::TableInfo { schema, table } => Ok(Answer::Info(Box::new(catalog::table_info_with(Engine::Sqlite, schema, table, "", |sql, max| texts(conn, sql, max).map_err(e))))),
        }
    }

    /// Colonne di una tabella o vista. Una vista rotta (tabella sparita) dà errore.
    fn load_columns(conn: &Connection, db: &str, table: &str) -> rusqlite::Result<Vec<(String, String)>> {
        let mut st = conn.prepare(&format!("PRAGMA {}.table_info({})", q(db), q(table)))?;
        let cols = st.query_map([], |r| Ok((r.get(1)?, r.get::<_, Option<String>>(2)?.unwrap_or_default().to_lowercase())))?;
        cols.take(MAX_COLUMNS).collect()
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
        let limits = Limits { row_limit: 2, timeout: 0, max_cell: 100, batch: 0, pause_ms: 0, autocommit: true, batch_commit: false };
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

        // Catalogo sulla connessione già aperta: un ramo alla volta.
        use super::super::catalog::{request, request_branch, take_definitions, wait_for};
        use crate::entity::sql_catalog::{Branch, Catalog, Load, ObjKind, object_kinds};
        let n = "test-sqlite";
        let columns = |schema: &str, table: &str| Branch::Columns { schema: schema.into(), table: table.into() };
        let folder = |c: &Catalog, s: usize, k: ObjKind| c.schemas[s].folder(k).unwrap().clone();
        let read = |c: &Catalog, s: usize, k: ObjKind| folder(c, s, k).items.ready().is_some();
        let names = |c: &Catalog, s: usize, k: ObjKind| folder(c, s, k).items.ready().unwrap().iter().map(|o| (o.name.clone(), o.parent.clone())).collect::<Vec<_>>();
        let own = |v: &[(&str, &str)]| v.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect::<Vec<_>>();
        request(n, None).unwrap();
        let cat = wait_for(n, |_| true);
        assert_eq!(cat.schemas.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["main"]);
        assert_eq!(cat.schemas[0].folders.iter().map(|f| f.kind).collect::<Vec<_>>(), object_kinds(crate::entity::sql::Engine::Sqlite));
        request_branch(n, None, Branch::first("main", ObjKind::Table, ""));
        let cat = wait_for(n, |c| read(c, 0, ObjKind::Table));
        assert_eq!(names(&cat, 0, ObjKind::Table), own(&[("clienti", ""), ("vuota", "")]));
        assert!(cat.schemas[0].columns.is_empty());
        request_branch(n, None, Branch::first("main", ObjKind::View, ""));
        let cat = wait_for(n, |c| read(c, 0, ObjKind::View));
        assert_eq!(names(&cat, 0, ObjKind::View), own(&[("v_clienti", "")]));
        request_branch(n, None, columns("main", "clienti"));
        let cat = wait_for(n, |c| c.schemas[0].columns_of("clienti").ready().is_some());
        let cols = cat.schemas[0].columns_of("clienti").ready().unwrap();
        assert_eq!(cols.iter().map(|c| (c.name.as_str(), c.type_name.as_str())).collect::<Vec<_>>(), [("id", "integer"), ("nome", "text"), ("saldo", "real")]);
        assert!(cat.schemas[0].columns_of("v_clienti").is_unread());
        // Indici e trigger con la loro tabella; filtro per nome applicato da SQLite (senza
        // distinguere maiuscole); nomi per il completamento; definizione.
        wait(run(n, None, vec!["CREATE INDEX ix_nome ON clienti(nome)".into(), "CREATE TRIGGER tr_saldo AFTER UPDATE ON clienti BEGIN SELECT 1; END".into()], limits).unwrap());
        request_branch(n, None, Branch::first("main", ObjKind::Index, ""));
        request_branch(n, None, Branch::first("main", ObjKind::Trigger, ""));
        let cat = wait_for(n, |c| read(c, 0, ObjKind::Index) && read(c, 0, ObjKind::Trigger));
        assert_eq!(names(&cat, 0, ObjKind::Index), own(&[("ix_nome", "clienti")]));
        assert_eq!(names(&cat, 0, ObjKind::Trigger), own(&[("tr_saldo", "clienti")]));
        request_branch(n, None, Branch::first("main", ObjKind::Table, "UOT"));
        let cat = wait_for(n, |c| read(c, 0, ObjKind::Table));
        assert_eq!(names(&cat, 0, ObjKind::Table), own(&[("vuota", "")]));
        let look = Branch::Lookup { schema: "main".into(), prefix: "V".into() };
        request_branch(n, None, look.clone());
        let cat = wait_for(n, |c| c.schemas[0].lookups.iter().any(|l| l.found.ready().is_some()));
        let found = cat.schemas[0].lookups[0].found.ready().unwrap();
        assert_eq!(found.rows.iter().map(|o| (o.name.as_str(), o.kind)).collect::<Vec<_>>(), [("v_clienti", ObjKind::View), ("vuota", ObjKind::Table)]);
        let def = Branch::Definition { schema: "main".into(), kind: ObjKind::View, name: "v_clienti".into() };
        request_branch(n, None, def.clone());
        let t0 = Instant::now();
        let defs = loop {
            let d = take_definitions(n);
            if !d.is_empty() || t0.elapsed() > Duration::from_secs(30) {
                break d;
            }
            std::thread::sleep(Duration::from_millis(20));
        };
        assert_eq!(defs, [(def, Ok("CREATE VIEW v_clienti AS SELECT id, nome FROM clienti".to_string()))]);
        // Vista rotta: l'errore resta sul suo ramo.
        std::fs::write(dir.join("b.db"), "").unwrap();
        wait(run(n, None, vec!["CREATE TABLE \"con spazio\"(a)".into(), "CREATE VIEW rotta AS SELECT * FROM sparita".into(), format!("ATTACH '{}' AS \"altro db\"", dir.join("b.db").display())], limits).unwrap());
        wait(run(n, None, vec!["CREATE TABLE \"altro db\".\"con spazio\"(b INTEGER)".into()], limits).unwrap());
        request_branch(n, None, Branch::first("main", ObjKind::View, ""));
        wait_for(n, |c| c.find_table(None, "rotta").is_some());
        request_branch(n, None, columns("main", "rotta"));
        let cat = wait_for(n, |c| matches!(c.schemas[0].columns_of("rotta"), Load::Failed(_)));
        assert!(cat.find_table(None, "v_clienti").is_some());
        // Più database collegati: nessuno si legge da sé, e una tabella con lo stesso nome ha le
        // colonne del suo.
        request(n, None).unwrap();
        let cat = wait_for(n, |c| c.schemas.len() == 2);
        assert!(cat.schemas[0].name == "main" && cat.schemas.iter().all(|s| s.folders.iter().all(|f| f.items.is_unread())), "{cat:?}");
        request_branch(n, None, Branch::first("altro db", ObjKind::Table, ""));
        wait_for(n, |c| read(c, 1, ObjKind::Table));
        request_branch(n, None, columns("altro db", "con spazio"));
        let cat = wait_for(n, |c| c.schemas[1].columns_of("con spazio").ready().is_some());
        assert_eq!(cat.schemas[1].columns_of("con spazio").ready().unwrap()[0].name, "b");
        assert!(folder(&cat, 0, ObjKind::Table).items.is_unread());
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

    /// Struttura di una tabella (popup di Ctrl+click): colonne, vincoli (anche i check dal
    /// `CREATE TABLE`), indici e trigger, una sola lettura e poi dalla cache fino a «Aggiorna».
    #[test]
    fn sqlite_table_info() {
        use super::super::catalog::{request, request_branch, table_info};
        use crate::entity::sql_catalog::Branch;
        use crate::entity::sql_table_info::ConsKind;
        let dir = std::env::temp_dir().join(format!("spritzer-sqlite-ti-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("ti.db");
        let _ = std::fs::remove_file(&file);
        rusqlite::Connection::open(&file)
            .unwrap()
            .execute_batch(
                "CREATE TABLE clienti(id INTEGER PRIMARY KEY, codice TEXT NOT NULL UNIQUE);
                 CREATE TABLE ordini(id INTEGER PRIMARY KEY, cliente INTEGER REFERENCES clienti(id), importo REAL DEFAULT 0,
                   CONSTRAINT ck_importo CHECK (importo >= 0));
                 CREATE INDEX ix_cliente ON ordini(cliente, importo);
                 CREATE TRIGGER tr_ordini AFTER INSERT ON ordini BEGIN SELECT 1; END;",
            )
            .unwrap();
        let cs = format!("{}{}", crate::entity::sql_catalog::SQLITE_SCHEME, file.display());
        let limits = Limits { row_limit: 10, timeout: 0, max_cell: 100, batch: 0, pause_ms: 0, autocommit: true, batch_commit: false };
        let n = "test-sqlite-ti";
        wait(run(n, Some(cs), vec!["select 1".into()], limits).unwrap());
        request(n, None).unwrap();
        let wait_info = |table: &str| {
            let t0 = Instant::now();
            loop {
                if let Some(r) = table_info(n, "main", table) {
                    break r;
                }
                assert!(t0.elapsed() < Duration::from_secs(30), "struttura di {table} non arrivata");
                std::thread::sleep(Duration::from_millis(20));
            }
        };
        request_branch(n, None, Branch::TableInfo { schema: "main".into(), table: "ordini".into() });
        let info = wait_info("ordini").unwrap();
        let cols = info.columns.as_ref().unwrap();
        assert_eq!(cols.iter().map(|c| (c.name.as_str(), c.pk, c.nullable)).collect::<Vec<_>>(), [("id", true, Some(true)), ("cliente", false, Some(true)), ("importo", false, Some(true))]);
        assert_eq!(cols[2].default.as_deref(), Some("0"));
        let cons = info.constraints.as_ref().unwrap();
        assert_eq!(cons.iter().map(|c| c.kind).collect::<Vec<_>>(), [ConsKind::Primary, ConsKind::Foreign, ConsKind::Check]);
        assert_eq!((cons[1].columns.clone(), cons[1].ref_table.as_str(), cons[1].ref_columns.clone()), (vec!["cliente".to_string()], "clienti", vec!["id".to_string()]));
        assert_eq!((cons[2].name.as_str(), cons[2].condition.as_str()), ("ck_importo", "importo >= 0"));
        let idx = info.indexes.as_ref().unwrap();
        assert_eq!(idx.iter().map(|i| (i.name.as_str(), i.unique, i.columns.join(","))).collect::<Vec<_>>(), [("ix_cliente", false, "cliente,importo".to_string())]);
        let trg = info.triggers.clone().unwrap().unwrap();
        assert_eq!((trg[0].name.as_str(), trg[0].timing.as_str(), trg[0].event.as_str()), ("tr_ordini", "AFTER", "INSERT"));
        // Vincolo UNIQUE (indice automatico) dell'altra tabella.
        request_branch(n, None, Branch::TableInfo { schema: "main".into(), table: "clienti".into() });
        let info = wait_info("clienti").unwrap();
        let cons = info.constraints.as_ref().unwrap();
        assert!(cons.iter().any(|c| c.kind == ConsKind::Unique && c.columns == ["codice"]), "{cons:?}");
        assert_eq!(info.columns.as_ref().unwrap()[1].nullable, Some(false));
        // «Aggiorna» dimentica le strutture lette.
        request(n, None).unwrap();
        assert!(table_info(n, "main", "ordini").is_none());
        close(n);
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
        let limits = Limits { row_limit: 10, timeout: 0, max_cell: 100, batch: 0, pause_ms: 0, autocommit: true, batch_commit: false };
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

    /// Modalità Commit (pulsante Commit/Rollback) e script a blocchi.
    #[test]
    fn sqlite_transactions_and_batches() {
        let dir = std::env::temp_dir().join(format!("spritzer-sqlite-tx-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("tx.db");
        let _ = std::fs::remove_file(&file);
        rusqlite::Connection::open(&file).unwrap().execute_batch("CREATE TABLE t(x INTEGER)").unwrap();
        let cs = format!("{}{}", crate::entity::sql_catalog::SQLITE_SCHEME, file.display());
        let name = "test-sqlite-tx";
        let manual = Limits { row_limit: 10, timeout: 0, max_cell: 100, batch: 2, pause_ms: 0, autocommit: false, batch_commit: false };
        let job = run(name, Some(cs), vec!["INSERT INTO t VALUES (1)".into(), "INSERT INTO t VALUES (2)".into(), "INSERT INTO t VALUES (3)".into()], manual).unwrap();
        let evs = wait(job);
        let batches: Vec<(usize, usize)> = evs.iter().filter_map(|e| if let Ev::Batch { index, total } = e { Some((*index, *total)) } else { None }).collect();
        assert_eq!(batches, [(1, 2), (2, 2)]);
        let count = || rusqlite::Connection::open(&file).unwrap().query_row("SELECT count(*) FROM t", [], |r| r.get::<_, i64>(0)).unwrap();
        assert_eq!(count(), 0, "in modalità Commit le modifiche non sono ancora visibili");
        let evs = wait(super::super::commit(name).unwrap());
        assert!(evs.iter().any(|e| matches!(e, Ev::Tx { commit: true, error: None })), "{evs:?}");
        assert_eq!(count(), 3);
        wait(run(name, None, vec!["INSERT INTO t VALUES (4)".into()], manual).unwrap());
        assert_eq!(count(), 3);
        let evs = wait(super::super::rollback(name).unwrap());
        assert!(evs.iter().any(|e| matches!(e, Ev::Tx { commit: false, error: None })), "{evs:?}");
        assert_eq!(count(), 3);
        // Con «Conferma ogni blocco» un errore annulla il blocco, le istruzioni seguenti non partono.
        let auto_block = Limits { batch: 2, autocommit: false, batch_commit: true, ..manual };
        let job = run(name, None, vec!["INSERT INTO t VALUES (5)".into(), "INSERT INTO tabella_inesistente VALUES (1)".into(), "INSERT INTO t VALUES (6)".into()], auto_block).unwrap();
        let evs = wait(job);
        assert!(evs.iter().any(|e| matches!(e, Ev::Error { stmt: 1, .. })), "{evs:?}");
        assert_eq!(count(), 3);
        close(name);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
