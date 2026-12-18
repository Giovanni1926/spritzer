//! Oracle con il driver ufficiale in Rust (`oracledb`, feature di Cargo `oracle`) compilato dentro
//! l'eseguibile: niente helper, Instant Client, DLL né download. Server dalla 12c in su.
//!
//! Stesso modello del thread ODBC di src/boundary/system/sql.rs: un thread per connessione, comandi
//! dalla stessa coda, stessi eventi ([`super::Ev`]). Il catalogo dell'explorer gira su una
//! **seconda sessione** in un altro thread, aperta alla prima richiesta: non blocca le query.
//!
//! Il driver è una beta, quindi:
//! - ogni chiamata passa da `guard`: un suo panic (es. cifratura nativa richiesta dal server, che non
//!   ha) diventa un errore e chiude la connessione, non l'app;
//! - non ha un modo di annullare: «Annulla» agisce fra un blocco di righe e l'altro, altrimenti dopo
//!   [`super::ORACLE_GRACE`] la connessione si abbandona e la prossima esecuzione ne apre una nuova.
//!
//! Il driver non conferma da solo le modifiche: qui si fa `COMMIT` dopo ogni istruzione riuscita,
//! come con ODBC, e `ROLLBACK` se intanto è stata annullata.

#[cfg(not(feature = "oracle"))]
use super::Cmd;
use crate::entity::sql_oracle::ORACLE_NATIVE_SCHEME;
use std::sync::mpsc::Receiver;

/// La stringa di connessione è per il driver in Rust ([`ORACLE_NATIVE_SCHEME`]).
pub(super) fn is_oracle(cs: &str) -> bool {
    cs.starts_with(ORACLE_NATIVE_SCHEME)
}

#[cfg(not(feature = "oracle"))]
const MISSING: &str = "Il driver Oracle integrato non è compreso in questa build (feature `oracle`): installa e scegli un driver ODBC di Oracle.";

#[cfg(not(feature = "oracle"))]
pub(super) fn worker(name: String, generation: u64, _cs: String, rx: Receiver<Cmd>) {
    super::fail_queued(&name, generation, MISSING, &rx);
}

#[cfg(not(feature = "oracle"))]
pub(super) fn try_open(_cs: &str) -> Result<String, String> {
    Err(MISSING.into())
}

#[cfg(not(feature = "oracle"))]
pub(super) struct Monitor;

#[cfg(not(feature = "oracle"))]
impl Monitor {
    pub fn open(_cs: &str) -> Result<Self, String> {
        Err(MISSING.into())
    }
    pub fn query(&self, _sql: &str, _max: usize) -> Result<Vec<Vec<String>>, (String, bool)> {
        Err((MISSING.into(), true))
    }
    pub fn execute(&self, _sql: &str) -> Result<(), (String, bool)> {
        Err((MISSING.into(), true))
    }
    pub fn close(self) {}
}

#[cfg(feature = "oracle")]
pub(super) use imp::{Monitor, try_open, worker};

#[cfg(feature = "oracle")]
mod imp {
    use super::super::{Cmd, Ev, LOGIN_TIMEOUT, Limits, Row, STACK, catalog, comma, emit, fail_queued, finish, trace, worker_end};
    use super::{ORACLE_NATIVE_SCHEME, Receiver};
    use crate::entity::i18n::{fill, tr};
    use crate::entity::sql::{ColClass, Column, elapsed_label, parse_attrs, scrub_secrets};
    use crate::entity::sql_oracle::{SESSION_SQL, Stamp, clip, column_type, columns_sql, float_cell, hex_cell, locks_rows, schemas_sql, statement_text};
    use crate::entity::sql::Engine;
    use crate::entity::sql_catalog::{Answer, Branch, ObjKind, PAGE, Page, Schemas};
    use crate::entity::sql_objects::{PageQuery, definition_queries, page_sql};
    use crate::entity::sql_trace::{count, endpoint};
    use oracledb::{Config, Connection, Cursor, DbType, Error, ErrorKind, JsonValue, OracleIntervalDS, OracleIntervalYM, OracleNumber, OracleTimestamp};
    use std::panic::{AssertUnwindSafe, catch_unwind};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc::{Sender, channel};
    use std::time::{Duration, Instant};

    /// Righe per blocco consegnato alla UI.
    const BATCH_ROWS: usize = 256;
    /// Byte chiesti al server per giro di rete (righe × larghezza massima dichiarata).
    const FETCH_BYTES: usize = 4 << 20;
    /// Righe per giro con colonne CLOB, BLOB o LONG: arrivano intere, quindi se ne tengono poche.
    const LOB_ROWS: usize = 16;

    /// Chiamata al driver non riuscita.
    #[derive(Debug)]
    enum Fail {
        /// Errore dell'istruzione: la connessione resta buona.
        Stmt(String),
        /// La connessione non è più utilizzabile.
        Dead(String),
    }

    impl Fail {
        fn text(self) -> String {
            match self {
                Fail::Stmt(e) | Fail::Dead(e) => e,
            }
        }
    }

    /// Esegue una chiamata al driver fermando qui un suo panic.
    fn guard<T>(f: impl FnOnce() -> Result<T, Error>) -> Result<T, Fail> {
        match catch_unwind(AssertUnwindSafe(f)) {
            Ok(Ok(v)) => Ok(v),
            Ok(Err(e)) => Err(failure(&e)),
            Err(p) => {
                let what = p.downcast_ref::<&str>().map(|s| s.to_string()).or_else(|| p.downcast_ref::<String>().cloned()).unwrap_or_default();
                Err(Fail::Dead(fill("errore interno del driver Oracle integrato ({}): connessione chiusa. Se si ripete, installa un driver ODBC di Oracle e sceglilo nella connessione.", &[&scrub_secrets(&what)])))
            }
        }
    }

    fn failure(e: &Error) -> Fail {
        let mut text = e.to_string();
        if let Some(c) = std::error::Error::source(e) {
            text.push_str(&format!(": {c}"));
        }
        let text = scrub_secrets(&text);
        match e.kind() {
            ErrorKind::CallTimeoutExceeded => Fail::Stmt(tr("tempo massimo superato: query interrotta").into()),
            ErrorKind::ServerVersionNotSupported => Fail::Dead(tr("il driver Oracle integrato vuole un server 12c o successivo: installa un driver ODBC di Oracle e sceglilo nella connessione").into()),
            // Sessione chiusa dal server o dalla rete.
            ErrorKind::DbError(d) if matches!(d.code(), 28 | 1012 | 2396 | 3113 | 3114 | 3135) => Fail::Dead(text),
            // Rete caduta o risposta non capita: la conversazione col server non è più allineata.
            ErrorKind::DeadConnection
            | ErrorKind::NotConnected
            | ErrorKind::UnableToRecover
            | ErrorKind::LockPoisoned
            | ErrorKind::StreamOperation
            | ErrorKind::TlsOperation
            | ErrorKind::OutOfData
            | ErrorKind::UnexpectedResult
            | ErrorKind::UnexpectedError
            | ErrorKind::UnknownServerSidePiggyback(_)
            | ErrorKind::UnknownTtcMessageType(..) => Fail::Dead(text),
            _ => Fail::Stmt(text),
        }
    }

    fn config(cs: &str) -> Result<Config, String> {
        let attrs = parse_attrs(cs.strip_prefix(ORACLE_NATIVE_SCHEME).unwrap_or(cs));
        let get = |k: &str| attrs.iter().find(|(a, _)| a == k).map(|(_, v)| v.as_str()).unwrap_or("");
        guard(|| {
            let c = Config::default().set_connect_string(get("DS"))?;
            Ok(c.set_credentials(get("UID"), get("PWD")).set_transport_connect_timeout(Some(Duration::from_secs(LOGIN_TIMEOUT.into()))))
        })
        .map_err(Fail::text)
    }

    /// Login. Il driver limita solo l'attesa del collegamento TCP: se poi il server non risponde
    /// aspetterebbe per sempre, quindi il login sta in un thread e qui lo si attende al massimo il
    /// doppio di [`LOGIN_TIMEOUT`] (se riesce dopo, quella connessione si chiude da sé).
    fn login(cfg: Config) -> Result<Connection, String> {
        let (tx, rx) = channel();
        std::thread::Builder::new()
            .name("sql-oracle-login".into())
            .stack_size(STACK)
            .spawn(move || {
                let r = catch_unwind(AssertUnwindSafe(|| oracledb::connect(cfg))).map_err(|_| ());
                let _ = tx.send(match r {
                    Ok(Ok(c)) => Ok(c),
                    Ok(Err(e)) => Err(failure(&e).text()),
                    Err(()) => Err(tr("il driver Oracle integrato non riesce a collegarsi: di solito è perché il server richiede la cifratura nativa di Oracle (Native Network Encryption), che questo driver non ha. Installa un driver ODBC di Oracle e sceglilo nella connessione.").into()),
                });
            })
            .map_err(|e| e.to_string())?;
        rx.recv_timeout(Duration::from_secs(u64::from(LOGIN_TIMEOUT) * 2)).unwrap_or_else(|_| Err(tr("il server Oracle non ha completato il login in tempo").into()))
    }

    fn version(conn: &Connection) -> String {
        guard(|| conn.version()).map_or_else(|_| "Oracle".into(), |v| format!("Oracle {v}"))
    }

    /// Prova della connessione: versione di Oracle o errore.
    pub fn try_open(cs: &str) -> Result<String, String> {
        let conn = login(config(cs)?)?;
        let v = version(&conn);
        close(conn);
        Ok(v)
    }

    /// Chiude la connessione (il driver scrive al server anche quando la si libera).
    fn close(mut conn: Connection) {
        let _ = guard(move || conn.close());
    }

    /// Sessione Oracle dedicata per l'analisi delle sessioni (Session Browser): non blocca mai
    /// il thread principale delle query dell'editor.
    pub struct Monitor(Connection);

    impl Monitor {
        pub fn open(cs: &str) -> Result<Self, String> {
            let conn = login(config(cs)?)?;
            let _ = guard(|| conn.set_call_timeout(Some(Duration::from_secs(15))));
            Ok(Self(conn))
        }

        pub fn query(&self, sql: &str, max: usize) -> Result<Vec<Vec<String>>, (String, bool)> {
            let sql = statement_text(sql);
            texts(&self.0, sql, max)
                .map(|(rows, _)| {
                    rows.into_iter()
                        .map(|r| r.into_iter().map(|c| c.unwrap_or_default()).collect())
                        .collect()
                })
                .map_err(|f| {
                    let dead = matches!(f, Fail::Dead(_));
                    (f.text(), dead)
                })
        }

        pub fn execute(&self, sql: &str) -> Result<(), (String, bool)> {
            let sql = statement_text(sql);
            guard(|| {
                let mut st = self.0.statement(sql)?.build()?;
                st.execute(&[])?;
                Ok(())
            })
            .map_err(|f| {
                let dead = matches!(f, Fail::Dead(_));
                (f.text(), dead)
            })
        }

        pub fn close(self) {
            close(self.0);
        }
    }

    // ---------- celle ----------

    /// Come leggere una colonna (deciso una volta per risultato).
    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Kind {
        Number,
        Text,
        Double,
        Float,
        Bool,
        Stamp,
        Bytes,
        DaySecond,
        YearMonth,
        Json,
        /// Cursori, oggetti, vettori: solo il nome del tipo.
        Other,
    }

    fn kind_of(t: &DbType) -> (Kind, ColClass) {
        use oracledb as o;
        if t == o::DB_TYPE_NUMBER {
            (Kind::Number, ColClass::Decimal)
        } else if t == o::DB_TYPE_BINARY_INTEGER {
            (Kind::Number, ColClass::Int)
        } else if t == o::DB_TYPE_BINARY_DOUBLE {
            (Kind::Double, ColClass::Float)
        } else if t == o::DB_TYPE_BINARY_FLOAT {
            (Kind::Float, ColClass::Float)
        } else if t == o::DB_TYPE_BOOLEAN {
            (Kind::Bool, ColClass::Bool)
        } else if t == o::DB_TYPE_DATE || t == o::DB_TYPE_TIMESTAMP || t == o::DB_TYPE_TIMESTAMP_TZ || t == o::DB_TYPE_TIMESTAMP_LTZ {
            (Kind::Stamp, ColClass::DateTime)
        } else if t == o::DB_TYPE_RAW || t == o::DB_TYPE_LONG_RAW || t == o::DB_TYPE_BLOB {
            (Kind::Bytes, ColClass::Binary)
        } else if t == o::DB_TYPE_INTERVAL_DS {
            (Kind::DaySecond, ColClass::Text)
        } else if t == o::DB_TYPE_INTERVAL_YM {
            (Kind::YearMonth, ColClass::Text)
        } else if t == o::DB_TYPE_JSON {
            (Kind::Json, ColClass::Text)
        } else if [o::DB_TYPE_CURSOR, o::DB_TYPE_OBJECT, o::DB_TYPE_XMLTYPE, o::DB_TYPE_VECTOR, o::DB_TYPE_BFILE, o::DB_TYPE_UNKNOWN].contains(&t) {
            (Kind::Other, ColClass::Text)
        } else {
            (Kind::Text, ColClass::Text)
        }
    }

    /// CLOB, BLOB, LONG e JSON: valori che possono essere molto grandi.
    fn is_big(t: &DbType) -> bool {
        use oracledb as o;
        [o::DB_TYPE_LONG, o::DB_TYPE_LONG_NVARCHAR, o::DB_TYPE_LONG_RAW, o::DB_TYPE_CLOB, o::DB_TYPE_NCLOB, o::DB_TYPE_BLOB, o::DB_TYPE_JSON].contains(&t)
    }

    /// Tipo per l'intestazione. Il driver legge CLOB e BLOB come LONG e non li distingue più.
    fn type_name(t: &DbType, declared: String) -> String {
        use oracledb as o;
        if t == o::DB_TYPE_LONG {
            "clob/long".into()
        } else if t == o::DB_TYPE_LONG_NVARCHAR {
            "nclob".into()
        } else if t == o::DB_TYPE_LONG_RAW {
            "blob/long raw".into()
        } else {
            declared.to_lowercase()
        }
    }

    fn stamp(t: OracleTimestamp) -> Box<str> {
        Stamp { year: t.year(), month: t.month(), day: t.day(), hour: t.hour(), minute: t.minute(), second: t.second(), nanos: t.nanoseconds(), utc: t.is_utc() }.cell()
    }

    /// Valore `JSON` in testo JSON (numeri con tutte le cifre; date e binari come stringhe).
    fn json_text(v: &JsonValue, out: &mut String) {
        let quoted = |s: &str| serde_json::Value::from(s).to_string();
        match v {
            JsonValue::Null => out.push_str("null"),
            JsonValue::Boolean(b) => out.push_str(if *b { "true" } else { "false" }),
            JsonValue::Number(n) => out.push_str(&n.to_string()),
            JsonValue::BinaryDouble(f) => out.push_str(&float_cell(*f)),
            JsonValue::BinaryFloat(f) => out.push_str(&float_cell(*f)),
            JsonValue::String(s) => out.push_str(&quoted(s)),
            JsonValue::Timestamp(t) => out.push_str(&quoted(&stamp(*t))),
            JsonValue::IntervalDS(i) => out.push_str(&quoted(&i.to_string())),
            JsonValue::IntervalYM(i) => out.push_str(&quoted(&i.to_string())),
            JsonValue::Raw(b) | JsonValue::JsonId(b) => out.push_str(&quoted(&hex_cell(b, usize::MAX))),
            JsonValue::Vector(x) => out.push_str(&quoted(&format!("{x:?}"))),
            JsonValue::JsonArray(a) => {
                out.push('[');
                for (i, x) in a.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    json_text(x, out);
                }
                out.push(']');
            }
            JsonValue::JsonObject(m) => {
                // Il driver dà i campi in una mappa senza ordine: alfabetici, per un testo stabile.
                let mut keys: Vec<&String> = m.keys().collect();
                keys.sort();
                out.push('{');
                for (i, k) in keys.into_iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    out.push_str(&quoted(k));
                    out.push(':');
                    json_text(&m[k], out);
                }
                out.push('}');
            }
        }
    }

    fn cell(r: &oracledb::Row, k: usize, kind: Kind, max: usize) -> Option<Box<str>> {
        let v = match kind {
            Kind::Number => r.get::<Option<OracleNumber>>(k).map(|v| v.map(|n| n.to_string().into_boxed_str())),
            Kind::Text => r.get::<Option<&str>>(k).map(|v| v.map(|s| clip(s, max))).or_else(|_| r.get::<Option<String>>(k).map(|v| v.map(|s| clip(&s, max)))),
            Kind::Double => r.get::<Option<f64>>(k).map(|v| v.map(float_cell)),
            Kind::Float => r.get::<Option<f32>>(k).map(|v| v.map(float_cell)),
            Kind::Bool => r.get::<Option<bool>>(k).map(|v| v.map(|b| if b { "true".into() } else { "false".into() })),
            Kind::Stamp => r.get::<Option<OracleTimestamp>>(k).map(|v| v.map(stamp)),
            Kind::Bytes => r.get::<Option<&[u8]>>(k).map(|v| v.map(|b| hex_cell(b, max))),
            Kind::DaySecond => r.get::<Option<OracleIntervalDS>>(k).map(|v| v.map(|i| i.to_string().into_boxed_str())),
            Kind::YearMonth => r.get::<Option<OracleIntervalYM>>(k).map(|v| v.map(|i| i.to_string().into_boxed_str())),
            Kind::Json => r.get::<Option<JsonValue>>(k).map(|v| {
                v.map(|j| {
                    let mut s = String::new();
                    json_text(&j, &mut s);
                    clip(&s, max)
                })
            }),
            // Solo per sapere se è NULL: il valore non è convertibile.
            Kind::Other => r.get::<Option<String>>(k).map(|v| v.map(|s| clip(&s, max))),
        };
        // Valore che il driver non sa convertire: il tipo al posto del valore, non un errore che
        // farebbe perdere tutta la riga.
        v.unwrap_or_else(|_| Some(format!("({})", r.columns().get(k).map(|c| c.data_type()).unwrap_or_default()).into_boxed_str()))
    }

    // ---------- esecuzione ----------

    /// Risultato lasciato aperto oltre il limite di righe, per «carica altre righe».
    struct Parked {
        job: u64,
        stmt: usize,
        cursor: Cursor,
        kinds: Vec<Kind>,
        /// Riga già letta per sapere se ce n'erano altre.
        pending: Option<Row>,
    }

    impl Parked {
        fn next(&mut self, max_cell: usize) -> Result<Option<Row>, Fail> {
            if let Some(r) = self.pending.take() {
                return Ok(Some(r));
            }
            let (cursor, kinds) = (&mut self.cursor, &self.kinds);
            guard(|| {
                let Some(r) = cursor.next().transpose()? else { return Ok(None) };
                Ok(Some(kinds.iter().enumerate().map(|(k, &kind)| cell(&r, k, kind, max_cell)).collect::<Vec<_>>().into_boxed_slice()))
            })
        }

        /// Consegna fino al limite di righe: (righe consegnate, ce ne sono altre).
        fn pump(&mut self, limits: Limits, cancel: &AtomicBool) -> Result<(usize, bool), Fail> {
            let mut n = 0;
            let mut batch: Vec<Row> = Vec::new();
            let mut result = Ok(());
            while n < limits.row_limit && !cancel.load(Ordering::Relaxed) {
                match self.next(limits.max_cell) {
                    Ok(Some(r)) => batch.push(r),
                    Ok(None) => break,
                    Err(e) => {
                        result = Err(e);
                        break;
                    }
                }
                n += 1;
                if batch.len() >= BATCH_ROWS {
                    emit(self.job, Ev::Rows { stmt: self.stmt, rows: std::mem::take(&mut batch) });
                }
            }
            if !batch.is_empty() {
                emit(self.job, Ev::Rows { stmt: self.stmt, rows: batch });
            }
            result?;
            if n < limits.row_limit || cancel.load(Ordering::Relaxed) {
                return Ok((n, false));
            }
            self.pending = self.next(limits.max_cell)?;
            Ok((n, self.pending.is_some()))
        }
    }

    /// Righe da chiedere per giro di rete, dalla larghezza dichiarata delle colonne.
    fn fetch_rows(cols: &[oracledb::Metadata]) -> usize {
        if cols.iter().any(|c| is_big(c.db_type())) {
            return LOB_ROWS;
        }
        let width: usize = cols.iter().map(|c| c.buffer_size() as usize).sum();
        (FETCH_BYTES / width.max(1)).clamp(LOB_ROWS, 1000)
    }

    fn run_statement(conn: &Connection, name: &str, job: u64, i: usize, sql: &str, limits: Limits, cancel: &AtomicBool, can_park: bool, pending: &mut bool) -> Result<Option<Parked>, Fail> {
        let t0 = Instant::now();
        let sql = statement_text(sql);
        if sql.is_empty() {
            emit(job, Ev::Done { stmt: i, rows: None, affected: None, truncated: false, elapsed_ms: 0 });
            return Ok(None);
        }
        guard(|| conn.set_call_timeout((limits.timeout > 0).then(|| Duration::from_secs(limits.timeout.into()))))?;
        let mut st = guard(|| conn.statement(sql)?.build())?;
        if !st.is_query() {
            let done = guard(|| st.execute(&[]))?;
            if cancel.load(Ordering::Relaxed) {
                // Annullata mentre il server lavorava: le sue modifiche non devono restare.
                *pending = false;
                return guard(|| conn.rollback()).map(|()| None);
            }
            let affected = st.is_dml().then(|| done.rows_affected());
            if limits.autocommit {
                guard(|| conn.commit())?;
                *pending = false;
            } else {
                *pending = true;
            }
            emit(job, Ev::Done { stmt: i, rows: None, affected, truncated: false, elapsed_ms: t0.elapsed().as_millis() });
            return Ok(None);
        }
        // Prima le colonne, per dimensionare i giri di rete; poi l'esecuzione riusa lo stesso
        // cursore del server. Fuori dalla cache: rieseguire una `SELECT *` dopo un `ALTER TABLE`
        // deve vedere le colonne nuove.
        guard(|| st.ensure_fully_parsed())?;
        let per_trip = fetch_rows(st.out_metadata());
        drop(st);
        let first = per_trip.min(limits.row_limit.saturating_add(1));
        let cursor = guard(|| conn.statement(sql)?.fetch_array_size(per_trip as u32).prefetch_rows(first as u32).exclude_from_cache().build()?.query(&[]))?;
        let executed = t0.elapsed();
        let mut kinds = Vec::new();
        let mut columns = Vec::new();
        for c in cursor.columns() {
            let (kind, class) = kind_of(c.db_type());
            kinds.push(kind);
            columns.push(Column { name: c.name().to_string(), type_name: type_name(c.db_type(), c.data_type()), class });
        }
        emit(job, Ev::Columns { stmt: i, columns });
        let mut p = Parked { job, stmt: i, cursor, kinds, pending: None };
        let (rows, truncated) = p.pump(limits, cancel)?;
        note_times(name, job, i, executed, t0.elapsed() - executed, rows);
        // Una `SELECT … FOR UPDATE` lasciata aperta terrebbe bloccate le righe per gli altri.
        let locks = locks_rows(sql);
        let park = truncated && can_park && !locks && !cancel.load(Ordering::Relaxed);
        emit(job, Ev::SetEnd { stmt: i, rows, truncated, more: park });
        if locks {
            if limits.autocommit {
                guard(|| conn.commit())?;
                *pending = false;
            } else {
                *pending = true;
            }
        }
        emit(job, Ev::Done { stmt: i, rows: Some(rows), affected: None, truncated, elapsed_ms: t0.elapsed().as_millis() });
        Ok(park.then_some(p))
    }

    /// Traccia di dove va il tempo: esecuzione sul server o lettura delle righe.
    fn note_times(name: &str, job: u64, i: usize, exec: Duration, fetch: Duration, rows: usize) {
        let c = comma();
        let parts = [job.to_string(), (i + 1).to_string(), elapsed_label(exec.as_millis(), c), count(rows), elapsed_label(fetch.as_millis(), c)];
        trace::note(name, &fill("query {}, istruzione {}: esecuzione {}, lettura di {} righe {}", &parts.each_ref().map(String::as_str)));
    }

    pub fn worker(name: String, generation: u64, cs: String, rx: Receiver<Cmd>) {
        let target = endpoint(&cs);
        let t0 = Instant::now();
        let opened = config(&cs).and_then(|cfg| login(cfg.clone()).map(|conn| (cfg, conn)));
        drop(cs);
        let (cfg, conn) = match opened {
            Ok(v) => v,
            Err(e) => {
                trace::error(&name, &fill("login {}: {}", &[&target, &e]), Some(t0.elapsed()));
                return fail_queued(&name, generation, &e, &rx);
            }
        };
        trace::timed(&name, &fill("login {}", &[&target]), t0.elapsed());
        let note = fill("Connessione a {} in {}", &[&target, &elapsed_label(t0.elapsed().as_millis(), comma())]);
        let label = version(&conn);
        catalog::bind(generation);
        let opened = Instant::now();
        let mut announced = false;
        let mut parked: Option<Parked> = None;
        let mut asks: Option<Sender<Ask>> = None;
        // Transazione manuale aperta con modifiche non ancora confermate.
        let mut pending = false;
        // Perché la connessione non è più utilizzabile.
        let mut dead: Option<String> = None;
        while dead.is_none() && let Ok(cmd) = rx.recv() {
            match cmd {
                Cmd::Close => break,
                Cmd::Run { job, stmts, limits, cancel } => {
                    drop_parked(&mut parked);
                    if !announced {
                        announced = true;
                        emit(job, Ev::Connected(label.clone()));
                        emit(job, Ev::Info { stmt: 0, text: note.clone() });
                    }
                    if pending && (limits.autocommit || limits.batch_commit) {
                        if let Err(e) = guard(|| conn.commit()) {
                            dead = report(job, 0, e, &cancel);
                            finish(job, cancel.load(Ordering::Relaxed));
                            continue;
                        }
                        pending = false;
                    }
                    let step = if limits.batch == 0 { stmts.len().max(1) } else { limits.batch.max(1) };
                    let total_blocks = stmts.len().div_ceil(step).max(1);
                    let last = stmts.len().saturating_sub(1);
                    'blocks: for (bi, chunk) in stmts.chunks(step).enumerate() {
                        if cancel.load(Ordering::Relaxed) {
                            break;
                        }
                        if total_blocks > 1 {
                            emit(job, Ev::Batch { index: bi + 1, total: total_blocks });
                        }
                        let base = bi * step;
                        for (off, sql) in chunk.iter().enumerate() {
                            let i = base + off;
                            if cancel.load(Ordering::Relaxed) {
                                break 'blocks;
                            }
                            match run_statement(&conn, &name, job, i, sql, limits, &cancel, i == last, &mut pending) {
                                Ok(p) => parked = p,
                                Err(e) => {
                                    dead = report(job, i, e, &cancel);
                                    if !limits.autocommit && limits.batch_commit && pending {
                                        let _ = guard(|| conn.rollback());
                                        pending = false;
                                    }
                                    break 'blocks;
                                }
                            }
                        }
                        if !limits.autocommit && limits.batch_commit {
                            if cancel.load(Ordering::Relaxed) {
                                if pending {
                                    let _ = guard(|| conn.rollback());
                                    pending = false;
                                }
                                break;
                            }
                            if let Err(e) = guard(|| conn.commit()) {
                                let stmt = base + chunk.len().saturating_sub(1);
                                dead = report(job, stmt, e, &cancel);
                                let _ = guard(|| conn.rollback());
                                pending = false;
                                break;
                            }
                            pending = false;
                        }
                        if bi + 1 < total_blocks && limits.pause_ms > 0 {
                            super::super::pause_between_blocks(&cancel, limits.pause_ms);
                        }
                    }
                    if cancel.load(Ordering::Relaxed) && !limits.autocommit && limits.batch_commit && pending {
                        let _ = guard(|| conn.rollback());
                        pending = false;
                    }
                    finish(job, cancel.load(Ordering::Relaxed));
                }
                Cmd::Commit { job } => {
                    drop_parked(&mut parked);
                    let res = guard(|| conn.commit()).map_err(Fail::text);
                    if res.is_ok() {
                        pending = false;
                    }
                    emit(job, Ev::Tx { commit: true, error: res.err() });
                    finish(job, false);
                }
                Cmd::Rollback { job } => {
                    drop_parked(&mut parked);
                    let res = guard(|| conn.rollback()).map_err(Fail::text);
                    pending = false;
                    emit(job, Ev::Tx { commit: false, error: res.err() });
                    finish(job, false);
                }
                Cmd::More { job, limits, cancel } => {
                    match parked.take().filter(|p| p.job == job) {
                        Some(mut p) => match p.pump(limits, &cancel) {
                            Ok((rows, truncated)) => {
                                let keep = truncated && !cancel.load(Ordering::Relaxed);
                                emit(job, Ev::SetEnd { stmt: p.stmt, rows, truncated, more: keep });
                                parked = Some(p);
                                if !keep {
                                    drop_parked(&mut parked);
                                }
                            }
                            Err(e) => {
                                dead = report(job, p.stmt, e, &cancel);
                                parked = Some(p);
                                drop_parked(&mut parked);
                            }
                        },
                        None => emit(job, Ev::Error { stmt: 0, message: "il risultato non è più aperto: riesegui la query".into() }),
                    }
                    finish(job, cancel.load(Ordering::Relaxed));
                }
                Cmd::Catalog => ask(&mut asks, &name, generation, &cfg, Ask::Schemas),
                Cmd::Branch(b) => ask(&mut asks, &name, generation, &cfg, Ask::Branch(b)),
            }
        }
        if let Some(e) = dead {
            // I lavori arrivati intanto finiscono con lo stesso errore.
            fail_queued(&name, generation, &e, &rx);
        }
        drop_parked(&mut parked);
        if pending {
            let _ = guard(|| conn.rollback());
        }
        close(conn);
        worker_end(&name, generation, opened);
    }

    /// Errore di un'istruzione alla UI (non se è stata annullata); se la connessione non è più
    /// utilizzabile ne restituisce il motivo.
    fn report(job: u64, stmt: usize, e: Fail, cancel: &AtomicBool) -> Option<String> {
        let dead = matches!(e, Fail::Dead(_));
        let message = e.text();
        if !cancel.load(Ordering::Relaxed) {
            emit(job, Ev::Error { stmt, message: message.clone() });
        }
        dead.then_some(message)
    }

    /// Libera il risultato aperto (il driver rilascia il cursore).
    fn drop_parked(p: &mut Option<Parked>) {
        if let Some(p) = p.take() {
            let _ = guard(move || {
                drop(p);
                Ok(())
            });
        }
    }

    // ---------- catalogo (seconda sessione) ----------

    /// Richiesta dell'explorer: gli schemi o un ramo alla volta.
    enum Ask {
        Schemas,
        Branch(Branch),
    }

    impl Ask {
        fn fail(self, name: &str, e: String) {
            match self {
                Ask::Schemas => catalog::finish(name, Err(e)),
                Ask::Branch(b) => catalog::finish_branch(name, &b, Err(e)),
            }
        }
    }

    /// Gira la richiesta al thread del catalogo, avviandolo alla prima.
    fn ask(asks: &mut Option<Sender<Ask>>, name: &str, generation: u64, cfg: &Config, a: Ask) {
        if asks.is_none() {
            let (tx, rx) = channel();
            let (n, c) = (name.to_string(), cfg.clone());
            match std::thread::Builder::new().name(format!("sql-cat-{name}")).stack_size(STACK).spawn(move || explore(&n, generation, c, rx)) {
                Ok(_) => *asks = Some(tx),
                Err(e) => return a.fail(name, e.to_string()),
            }
        }
        if let Some(tx) = asks
            && let Err(e) = tx.send(a)
        {
            *asks = None;
            e.0.fail(name, tr("la connessione si è chiusa").into());
        }
    }

    /// Thread del catalogo: apre la sua sessione alla prima richiesta e la riapre se cade.
    fn explore(name: &str, generation: u64, cfg: Config, rx: Receiver<Ask>) {
        catalog::bind(generation);
        let mut session: Option<(Connection, String, String)> = None;
        while let Ok(a) = rx.recv() {
            if session.is_none() {
                let t0 = Instant::now();
                match open_explorer(cfg.clone()) {
                    Ok(s) => {
                        trace::timed(name, tr("login della seconda sessione (catalogo)"), t0.elapsed());
                        session = Some(s);
                    }
                    Err(e) => {
                        a.fail(name, e);
                        continue;
                    }
                }
            }
            let Some((conn, schema, own)) = &session else { continue };
            let dead = match answer(name, conn, schema, own, &a) {
                Ok(()) => false,
                Err(e) => {
                    let dead = matches!(e, Fail::Dead(_));
                    a.fail(name, e.text());
                    dead
                }
            };
            if dead && let Some((c, _, _)) = session.take() {
                close(c);
            }
        }
        if let Some((c, _, _)) = session {
            close(c);
        }
    }

    /// Seconda sessione con schema corrente e schema leggibile dalle viste `USER_`: quello
    /// dell'utente, se è anche il corrente (un trigger di logon può cambiarlo, e le viste lo seguono);
    /// altrimenti vuoto.
    fn open_explorer(cfg: Config) -> Result<(Connection, String, String), String> {
        let conn = login(cfg)?;
        let (rows, _) = texts(&conn, SESSION_SQL, 1).map_err(Fail::text)?;
        let mut it = rows.into_iter().flatten().map(Option::unwrap_or_default);
        let (schema, user) = (it.next().unwrap_or_default(), it.next().unwrap_or_default());
        let own = if user == schema { user } else { String::new() };
        Ok((conn, schema, own))
    }

    fn answer(name: &str, conn: &Connection, schema: &str, own: &str, a: &Ask) -> Result<(), Fail> {
        match a {
            Ask::Schemas => {
                let (rows, _) = texts(conn, &schemas_sql(), catalog::MAX_SCHEMAS)?;
                let mut names: Vec<String> = rows.into_iter().filter_map(|r| r.into_iter().next().flatten()).collect();
                // Lo schema corrente c'è sempre, anche se è di sistema (es. collegati come SYSTEM).
                if !schema.is_empty() && !names.iter().any(|n| n == schema) {
                    names.push(schema.to_string());
                }
                catalog::finish(name, Ok(Schemas { names, default: schema.to_string(), engine: Engine::Oracle }));
            }
            Ask::Branch(b) => {
                let answer = branch(conn, own, b)?;
                catalog::finish_branch(name, b, Ok(answer));
            }
        }
        Ok(())
    }

    /// Una pagina di voci di tipo `kind` (query di src/entity/sql_objects.rs).
    fn page(conn: &Connection, own: &str, schema: &str, kind: ObjKind, filter: &str, prefix: bool, offset: usize) -> Result<Page, Fail> {
        let q = PageQuery { schema, kind, filter, prefix, offset, limit: PAGE + 1, own };
        let Some(sql) = page_sql(Engine::Oracle, &q) else { return Ok(Page::default()) };
        let (rows, _) = texts(conn, &sql, PAGE + 1)?;
        Ok(catalog::page_from(rows, kind))
    }

    fn branch(conn: &Connection, own: &str, b: &Branch) -> Result<Answer, Fail> {
        Ok(match b {
            Branch::Objects { schema, kind, filter, offset } => Answer::Page(page(conn, own, schema, *kind, filter, false, *offset)?),
            Branch::Lookup { schema, prefix } => Answer::Page(catalog::lookup(Engine::Oracle, |k| page(conn, own, schema, k, prefix, true, 0))?),
            Branch::Columns { schema, table } => {
                let (rows, _) = texts(conn, &columns_sql(schema, table, own), catalog::MAX_COLUMNS)?;
                let cols = rows
                    .into_iter()
                    .filter_map(|r| {
                        let f = |k: usize| r.get(k).and_then(|v| v.as_deref());
                        Some((f(0)?.to_string(), column_type(f(1).unwrap_or(""), f(2), f(3), f(4), f(5))))
                    })
                    .collect();
                Answer::Columns(cols)
            }
            Branch::Definition { schema, kind, name } => {
                let qs = definition_queries(Engine::Oracle, schema, *kind, name, own);
                // Un errore di un tentativo (es. privilegi per `GET_DDL`) lascia provare il seguente;
                // una connessione caduta no.
                let mut dead = None;
                let text = catalog::definition(
                    qs,
                    |sql, max| match texts(conn, sql, max) {
                        Ok((rows, _)) => Ok(rows),
                        Err(Fail::Dead(e)) => {
                            dead = Some(e.clone());
                            Err(e)
                        }
                        Err(Fail::Stmt(e)) => Err(e),
                    },
                    catalog::no_definition,
                );
                match (text, dead) {
                    (_, Some(e)) => return Err(Fail::Dead(e)),
                    (Ok(t), None) => Answer::Text(t),
                    (Err(e), None) => return Err(Fail::Stmt(e)),
                }
            }
            Branch::TableInfo { schema, table } => {
                // Un errore di una sezione resta nella sezione; una connessione caduta no.
                let mut dead = None;
                let info = catalog::table_info_with(Engine::Oracle, schema, table, own, |sql, max| match texts(conn, sql, max) {
                    Ok((rows, _)) => Ok(rows),
                    Err(Fail::Dead(e)) => {
                        dead = Some(e.clone());
                        Err(e)
                    }
                    Err(Fail::Stmt(e)) => Err(e),
                });
                if let Some(e) = dead {
                    return Err(Fail::Dead(e));
                }
                Answer::Info(Box::new(info))
            }
        })
    }

    /// Righe in testo di una query del catalogo, al più `max`; `true` se ce n'erano altre.
    type Texts = (Vec<Vec<Option<String>>>, bool);

    fn texts(conn: &Connection, sql: &str, max: usize) -> Result<Texts, Fail> {
        guard(|| {
            let cur = conn.statement(sql)?.fetch_array_size(1000).prefetch_rows(1000).build()?.query(&[])?;
            let n = cur.columns().len();
            let mut rows = Vec::new();
            for r in cur {
                if rows.len() >= max {
                    return Ok((rows, true));
                }
                let r = r?;
                rows.push((0..n).map(|k| r.get::<Option<String>>(k)).collect::<Result<_, _>>()?);
            }
            Ok((rows, false))
        })
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use std::io::{Read, Write};
        use std::net::TcpListener;

        const CS: &str = "UID=utente;PWD={Segreta;1}";

        #[test]
        fn unreachable_server_gives_a_scrubbed_error() {
            let e = try_open(&format!("oracle:DS=127.0.0.1:1/XE;{CS}")).unwrap_err();
            assert!(!e.contains("Segreta"), "{e}");
            assert!(!e.is_empty());
        }

        /// Server finto che accetta il collegamento e pretende la cifratura nativa: nel driver è un
        /// `todo!()`, qui deve arrivare come errore che dice cosa fare.
        #[test]
        fn required_native_encryption_is_an_error_not_a_crash() {
            let srv = TcpListener::bind("127.0.0.1:0").unwrap();
            let port = srv.local_addr().unwrap().port();
            std::thread::spawn(move || {
                let Ok((mut s, _)) = srv.accept() else { return };
                let mut buf = [0u8; 4096];
                let _ = s.read(&mut buf);
                // TNS ACCEPT: intestazione di 8 byte, versione 319, 12 byte, flag NA richiesto.
                let mut body = vec![0x01, 0x3F];
                body.extend([0u8; 12]);
                body.push(0x10);
                body.extend([0u8; 40]);
                let mut p = ((body.len() + 8) as u16).to_be_bytes().to_vec();
                p.extend([0, 0, 2, 0, 0, 0]);
                p.extend(body);
                let _ = s.write_all(&p);
                let _ = s.read(&mut buf);
            });
            let e = try_open(&format!("oracle:DS=127.0.0.1:{port}/XE;{CS}")).unwrap_err();
            assert!(e.contains("Native Network Encryption"), "{e}");
        }

        #[test]
        fn panics_become_dead_connections() {
            let r: Result<(), Fail> = guard(|| panic!("rotto"));
            assert!(matches!(&r, Err(Fail::Dead(e)) if e.contains("rotto")), "{r:?}");
        }

        #[test]
        fn json_is_valid_and_stable() {
            let mut m = std::collections::HashMap::new();
            m.insert("b".to_string(), JsonValue::JsonArray(vec![JsonValue::Null, JsonValue::Boolean(true)]));
            m.insert("a\"".to_string(), JsonValue::String("x\ny".into()));
            let mut s = String::new();
            json_text(&JsonValue::JsonObject(m), &mut s);
            assert_eq!(s, r#"{"a\"":"x\ny","b":[null,true]}"#);
            assert!(serde_json::from_str::<serde_json::Value>(&s).is_ok());
        }
    }
}
