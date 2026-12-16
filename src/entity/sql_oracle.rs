//! Oracle senza ODBC: quando si usa il driver in Rust compilato nell'eseguibile, testo delle
//! istruzioni, celle e query del catalogo. Tutto puro: le connessioni stanno nel boundary
//! (src/boundary/system/sql_oracle_native.rs).
// Senza la feature `oracle` celle e query di questo modulo non servono.
#![cfg_attr(not(feature = "oracle"), allow(dead_code))]

use crate::entity::sql::{Engine, SqlConnection, TokKind, lex};

/// Prefisso della «stringa di connessione» di Oracle con il driver in Rust. Seguono `DS=`
/// (descrittore o `host:porta/servizio`) e `UID=`; la password arriva come `PWD=` all'ultimo momento.
pub const ORACLE_NATIVE_SCHEME: &str = "oracle:";

/// Valore di `driver` scritto dalle versioni che avevano anche un helper .NET: vale come vuoto.
const OLD_NET_DRIVER: &str = "Oracle .NET";

impl SqlConnection {
    /// Oracle con il driver in Rust. No per gli altri motori, con un DSN o con un driver ODBC di
    /// Oracle. Un driver di un altro motore (es. «SQL Server» scelto per sbaglio) non conta.
    pub fn oracle_native(&self) -> bool {
        let d = self.driver.trim();
        self.engine() == Engine::Oracle && self.dsn.trim().is_empty() && (d.eq_ignore_ascii_case(OLD_NET_DRIVER) || Engine::from_driver(d) != Engine::Oracle)
    }
}

/// Testo da mandare a Oracle: senza il `;` finale, che nelle istruzioni SQL è un errore, ma
/// lasciandolo ai blocchi PL/SQL, che lo vogliono.
pub fn statement_text(sql: &str) -> &str {
    let s = sql.trim();
    if !s.ends_with(';') || is_plsql(s) { s } else { s.trim_end_matches(|c: char| c == ';' || c.is_whitespace()) }
}

/// Blocco anonimo o creazione di un'unità PL/SQL.
fn is_plsql(sql: &str) -> bool {
    let words: Vec<String> = lex(sql, false).into_iter().filter(|t| t.kind == TokKind::Word).map(|t| sql[t.range].to_ascii_uppercase()).collect();
    match words.first().map(String::as_str) {
        Some("BEGIN" | "DECLARE") => true,
        Some("CREATE") => words
            .iter()
            .skip(1)
            .find(|w| !matches!(w.as_str(), "OR" | "REPLACE" | "EDITIONABLE" | "NONEDITIONABLE"))
            .is_some_and(|w| matches!(w.as_str(), "PROCEDURE" | "FUNCTION" | "PACKAGE" | "TRIGGER" | "TYPE")),
        _ => false,
    }
}

/// Query che blocca le righe lette (`SELECT … FOR UPDATE`).
pub fn locks_rows(sql: &str) -> bool {
    let words: Vec<_> = lex(sql, false).into_iter().filter(|t| t.kind == TokKind::Word).map(|t| &sql[t.range]).collect();
    words.windows(2).any(|w| w[0].eq_ignore_ascii_case("for") && w[1].eq_ignore_ascii_case("update"))
}

// ---------- celle ----------

/// Testo di una cella, al più `max` caratteri (poi `…`).
pub fn clip(s: &str, max: usize) -> Box<str> {
    match s.char_indices().nth(max) {
        Some((i, _)) => format!("{}…", &s[..i]).into_boxed_str(),
        None => s.into(),
    }
}

/// Byte in esadecimale `0x…`, al più `max` caratteri.
pub fn hex_cell(b: &[u8], max: usize) -> Box<str> {
    use std::fmt::Write;
    let n = (max / 2).max(1);
    let mut s = String::with_capacity(5 + b.len().min(n) * 2);
    s.push_str("0x");
    for x in b.iter().take(n) {
        let _ = write!(s, "{x:02X}");
    }
    if b.len() > n {
        s.push('…');
    }
    s.into_boxed_str()
}

/// `BINARY_DOUBLE`/`BINARY_FLOAT`: in notazione scientifica quando le cifre sarebbero troppe.
pub fn float_cell<T: std::fmt::Display + std::fmt::LowerExp + Copy + Into<f64>>(v: T) -> Box<str> {
    let a = v.into().abs();
    let s = if a.is_finite() && a != 0.0 && !(1e-5..1e15).contains(&a) { format!("{v:e}") } else { v.to_string() };
    s.into_boxed_str()
}

/// Data e ora `AAAA-MM-GG hh:mm:ss`, con i decimali dei secondi solo se ci sono. Il driver dà in
/// UTC i valori con fuso orario: `utc` aggiunge `+00:00`, per non farli sembrare ora locale.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stamp {
    pub year: i16,
    pub month: u8,
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
    pub nanos: u32,
    pub utc: bool,
}

impl Stamp {
    pub fn cell(&self) -> Box<str> {
        let mut s = format!("{:04}-{:02}-{:02} {:02}:{:02}:{:02}", self.year, self.month, self.day, self.hour, self.minute, self.second);
        if self.nanos != 0 {
            s.push('.');
            s.push_str(format!("{:09}", self.nanos).trim_end_matches('0'));
        }
        if self.utc {
            s.push_str(" +00:00");
        }
        s.into_boxed_str()
    }
}

// ---------- catalogo, un passo alla volta ----------

/// Schemi di Oracle stesso non segnati `ORACLE_MAINTAINED` in tutte le versioni.
const SYSTEM_OWNERS: &[&str] = &["APEX_PUBLIC_USER", "FLOWS_FILES", "ORDDATA", "PERFSTAT", "SI_INFORMTN_SCHEMA", "SYSMAN"];

/// Schema corrente e utente della sessione.
pub const SESSION_SQL: &str = "SELECT SYS_CONTEXT('USERENV','CURRENT_SCHEMA'), SYS_CONTEXT('USERENV','SESSION_USER') FROM DUAL";

/// Letterale SQL tra apici (apici interni raddoppiati).
fn literal(v: &str) -> String {
    format!("'{}'", v.replace('\'', "''"))
}

/// Nomi degli schemi non di sistema. Da `ALL_USERS`, che risponde subito: cercare chi possiede
/// davvero tabelle (`DISTINCT owner` da `ALL_TABLES`) sui database grandi costa secondi.
/// (`ORACLE_MAINTAINED` c'è dalla 12c, la più vecchia versione accettata dal driver.)
pub fn schemas_sql() -> String {
    let owners: Vec<String> = SYSTEM_OWNERS.iter().map(|o| literal(o)).collect();
    format!("SELECT username FROM all_users WHERE oracle_maintained = 'N' AND username NOT IN ({}) AND username NOT LIKE 'APEX\\_%' ESCAPE '\\' ORDER BY username", owners.join(","))
}

/// Tabelle e viste di uno schema: nome, `TABLE` o `VIEW`. Dalle viste `USER_` (veloci, senza
/// controlli dei privilegi) se è `own`, lo schema dell'utente della sessione quando è anche il corrente.
pub fn tables_sql(schema: &str, own: &str) -> String {
    if schema == own {
        "SELECT table_name, 'TABLE' FROM user_tables WHERE nested = 'NO' AND secondary = 'N' UNION ALL SELECT view_name, 'VIEW' FROM user_views".into()
    } else {
        let o = literal(schema);
        format!("SELECT table_name, 'TABLE' FROM all_tables WHERE owner = {o} AND nested = 'NO' AND secondary = 'N' UNION ALL SELECT view_name, 'VIEW' FROM all_views WHERE owner = {o}")
    }
}

/// Colonne di una tabella o vista: nome, tipo, lunghezza, precisione, scala, caratteri.
pub fn columns_sql(schema: &str, table: &str, own: &str) -> String {
    const FIELDS: &str = "column_name, data_type, data_length, data_precision, data_scale, char_length";
    let t = literal(table);
    if schema == own {
        format!("SELECT {FIELDS} FROM user_tab_columns WHERE table_name = {t} ORDER BY column_id")
    } else {
        format!("SELECT {FIELDS} FROM all_tab_columns WHERE owner = {} AND table_name = {t} ORDER BY column_id", literal(schema))
    }
}

/// Tipo come lo si scrive (`VARCHAR2(50)`, `NUMBER(12,2)`, `DATE`) dai campi di [`columns_sql`].
pub fn column_type(ty: &str, len: Option<&str>, prec: Option<&str>, scale: Option<&str>, chars: Option<&str>) -> String {
    if ty.contains("CHAR") {
        let n = chars.filter(|c| *c != "0").or(len).unwrap_or("");
        return format!("{ty}({n})");
    }
    match (ty, prec) {
        ("RAW", _) => format!("RAW({})", len.unwrap_or("")),
        ("NUMBER", Some(p)) => match scale.filter(|s| *s != "0") {
            Some(s) => format!("NUMBER({p},{s})"),
            None => format!("NUMBER({p})"),
        },
        _ => ty.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn client_choice() {
        let mut c = SqlConnection { engine: "oracle".into(), ..Default::default() };
        assert!(c.oracle_native());
        c.driver = "SQL Server".into();
        assert!(c.oracle_native());
        c.driver = OLD_NET_DRIVER.into();
        assert!(c.oracle_native());
        c.driver = "Oracle in instantclient_23_6".into();
        assert!(!c.oracle_native());
        c.driver.clear();
        c.dsn = "ORA".into();
        assert!(!c.oracle_native());
        assert!(!SqlConnection { engine: "postgres".into(), ..Default::default() }.oracle_native());
    }

    #[test]
    fn trailing_semicolon_only_for_plsql() {
        assert_eq!(statement_text(" SELECT 1 FROM dual ; "), "SELECT 1 FROM dual");
        assert_eq!(statement_text("SELECT 1 FROM dual"), "SELECT 1 FROM dual");
        assert_eq!(statement_text("BEGIN NULL; END;"), "BEGIN NULL; END;");
        assert_eq!(statement_text("declare x int; begin null; end;"), "declare x int; begin null; end;");
        let p = "CREATE OR REPLACE EDITIONABLE PROCEDURE p AS BEGIN NULL; END p;";
        assert_eq!(statement_text(p), p);
        assert_eq!(statement_text("CREATE TABLE t (type int);"), "CREATE TABLE t (type int)");
        assert_eq!(statement_text("SELECT CASE WHEN 1=1 THEN 1 END;"), "SELECT CASE WHEN 1=1 THEN 1 END");
    }

    #[test]
    fn for_update_is_recognised() {
        assert!(locks_rows("SELECT * FROM t WHERE id = 1 for  update OF a NOWAIT"));
        assert!(!locks_rows("SELECT 'for update' FROM t -- for update"));
    }

    #[test]
    fn cells() {
        assert_eq!(&*clip("perché", 10), "perché");
        assert_eq!(&*clip("perché no", 6), "perché…");
        assert_eq!(&*hex_cell(&[1, 0xAB], 16), "0x01AB");
        assert_eq!(&*hex_cell(&[1, 2, 3], 4), "0x0102…");
        assert_eq!(&*float_cell(1.5f64), "1.5");
        assert_eq!(&*float_cell(0f64), "0");
        assert_eq!(&*float_cell(1e300f64), "1e300");
        assert_eq!(&*float_cell(0.1f32), "0.1");
        let mut s = Stamp { year: 2026, month: 12, day: 16, hour: 9, minute: 5, second: 0, nanos: 0, utc: false };
        assert_eq!(&*s.cell(), "2026-12-16 09:05:00");
        (s.nanos, s.utc) = (120_000_000, true);
        assert_eq!(&*s.cell(), "2026-12-16 09:05:00.12 +00:00");
    }

    #[test]
    fn catalog_queries_and_types() {
        assert!(tables_sql("AREAS", "AREAS").contains("user_tables"));
        assert!(tables_sql("ALTRO", "AREAS").contains("all_views WHERE owner = 'ALTRO'"));
        assert!(columns_sql("AREAS", "T", "AREAS").contains("user_tab_columns WHERE table_name = 'T'"));
        assert!(columns_sql("O'X", "A'B", "AREAS").contains("owner = 'O''X' AND table_name = 'A''B'"));
        assert!(schemas_sql().contains("ESCAPE '\\' ORDER"));
        assert_eq!(column_type("VARCHAR2", Some("200"), None, None, Some("50")), "VARCHAR2(50)");
        assert_eq!(column_type("CHAR", Some("3"), None, None, Some("0")), "CHAR(3)");
        assert_eq!(column_type("NUMBER", Some("22"), Some("12"), Some("2"), Some("0")), "NUMBER(12,2)");
        assert_eq!(column_type("NUMBER", Some("22"), Some("12"), Some("0"), None), "NUMBER(12)");
        assert_eq!(column_type("NUMBER", Some("22"), None, None, None), "NUMBER");
        assert_eq!(column_type("RAW", Some("16"), None, None, None), "RAW(16)");
        assert_eq!(column_type("DATE", Some("7"), None, None, None), "DATE");
    }
}
