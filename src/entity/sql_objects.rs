//! Query del catalogo per tipo di risorsa e per motore, per l'explorer del database: una pagina di
//! voci di una cartella (nome e padre, in ordine di nome, filtrate per nome dal database) e il
//! testo della definizione di una voce. Solo testo SQL: le esegue il boundary
//! (src/boundary/system/sql_catalog.rs, sql_oracle_native.rs, sql_sqlite.rs).
//!
//! - Oracle (12c+): viste `USER_`/`ALL_` (`ALL_OBJECTS` per tipo), `OFFSET … FETCH NEXT`,
//!   definizioni con `DBMS_METADATA.GET_DDL` e, senza i privilegi, da `ALL_SOURCE`/`ALL_VIEWS`;
//! - SQL Server (2012+): `sys.objects` e viste di sistema, `OFFSET … FETCH NEXT`, `OBJECT_DEFINITION`;
//! - PostgreSQL (11+): `pg_catalog`, `LIMIT … OFFSET`, `pg_get_viewdef`/`pg_get_functiondef`/…;
//! - MySQL: `information_schema`, `LIMIT … OFFSET`, `SHOW CREATE …`;
//! - SQLite: `sqlite_master`, `LIMIT … OFFSET`, la colonna `sql`.
//!
//! Gli altri motori non hanno query qui ([`page_sql`] dà `None`): il boundary usa le funzioni di
//! catalogo di ODBC (`SQLTables`, `SQLProcedures`).

use crate::entity::sql::Engine;
use crate::entity::sql_catalog::{ObjKind, quote_ident};

/// Una pagina da leggere.
#[derive(Clone, Copy, Debug)]
pub struct PageQuery<'a> {
    /// Vuoto = schema corrente della sessione (o motore senza schemi).
    pub schema: &'a str,
    pub kind: ObjKind,
    /// Testo da cercare nel nome (vuoto = tutti), senza distinguere maiuscole.
    pub filter: &'a str,
    /// Il nome deve **iniziare** con `filter` (completamento) invece di contenerlo (filtro).
    pub prefix: bool,
    pub offset: usize,
    /// Righe da leggere: una pagina più una, per sapere se ce ne sono altre.
    pub limit: usize,
    /// Oracle: schema dell'utente della sessione, leggibile dalle viste `USER_` (più veloci).
    pub own: &'a str,
}

/// Carattere di protezione nei `LIKE`: né `\` (che MySQL tratta già nelle stringhe) né un jolly.
const ESC: char = '!';

/// Letterale SQL tra apici (apici interni raddoppiati; per MySQL anche le `\`).
fn lit(e: Engine, v: &str) -> String {
    let v = v.replace('\'', "''");
    match e {
        Engine::MySql => format!("'{}'", v.replace('\\', "\\\\")),
        Engine::SqlServer => format!("N'{v}'"),
        _ => format!("'{v}'"),
    }
}

/// Modello di `LIKE` per cercare `text` nel nome (o all'inizio, con `prefix`), con i jolly del
/// testo protetti da [`ESC`]; in maiuscolo se `upper` (il nome si confronta con `UPPER(…)`).
fn like_pattern(e: Engine, text: &str, prefix: bool, upper: bool) -> String {
    let mut p = String::with_capacity(text.len() + 4);
    if !prefix {
        p.push('%');
    }
    let text = if upper { text.to_uppercase() } else { text.to_string() };
    for c in text.chars() {
        // `[` è un jolly solo per SQL Server (proteggerlo altrove è un errore per Oracle).
        if c == '%' || c == '_' || c == ESC || (c == '[' && e == Engine::SqlServer) {
            p.push(ESC);
        }
        p.push(c);
    }
    p.push('%');
    p
}

/// Condizione `AND … LIKE …` sulla colonna `col` (niente senza filtro).
fn name_filter(e: Engine, col: &str, q: &PageQuery) -> String {
    if q.filter.is_empty() {
        return String::new();
    }
    match e {
        Engine::Postgres => format!(" AND {col} ILIKE {} ESCAPE '{ESC}'", lit(e, &like_pattern(e, q.filter, q.prefix, false))),
        _ => format!(" AND UPPER({col}) LIKE {} ESCAPE '{ESC}'", lit(e, &like_pattern(e, q.filter, q.prefix, true))),
    }
}

/// Il nome soddisfa il filtro (contiene `filter`, o inizia con esso con `prefix`) senza distinguere
/// maiuscole: per le funzioni di catalogo di ODBC, che non sanno filtrare così.
pub fn name_matches(name: &str, filter: &str, prefix: bool) -> bool {
    if filter.is_empty() {
        return true;
    }
    let (n, f) = (name.to_lowercase(), filter.to_lowercase());
    if prefix { n.starts_with(&f) } else { n.contains(&f) }
}

/// Coda della query per la pagina: ordine stabile per nome e righe da saltare e da leggere.
fn paging(e: Engine, order: &str, q: &PageQuery) -> String {
    match e {
        Engine::Oracle | Engine::SqlServer => format!(" ORDER BY {order} OFFSET {} ROWS FETCH NEXT {} ROWS ONLY", q.offset, q.limit),
        _ => format!(" ORDER BY {order} LIMIT {} OFFSET {}", q.limit, q.offset),
    }
}

/// Query di una pagina della cartella `q.kind`: righe (nome, padre). `None` se il motore non ha
/// query qui o non ha quel tipo.
pub fn page_sql(e: Engine, q: &PageQuery) -> Option<String> {
    match e {
        Engine::Oracle => oracle_page(q),
        Engine::SqlServer => sqlserver_page(q),
        Engine::Postgres => postgres_page(q),
        Engine::MySql => mysql_page(q),
        Engine::Sqlite => sqlite_page(q),
        _ => None,
    }
}

fn oracle_page(q: &PageQuery) -> Option<String> {
    let e = Engine::Oracle;
    let own = !q.own.is_empty() && (q.schema == q.own || q.schema.is_empty());
    // Viste `USER_` senza la colonna del proprietario, `ALL_` con il filtro sullo schema.
    let (pre, owner) = if own {
        ("user", String::new())
    } else if q.schema.is_empty() {
        ("all", " AND owner = SYS_CONTEXT('USERENV','CURRENT_SCHEMA')".to_string())
    } else {
        ("all", format!(" AND owner = {}", lit(e, q.schema)))
    };
    let (name, parent, from, cond) = match q.kind {
        ObjKind::Table => ("table_name", "NULL", "tables", "nested = 'NO' AND secondary = 'N' AND dropped = 'NO'".to_string()),
        ObjKind::View => ("view_name", "NULL", "views", "1 = 1".to_string()),
        ObjKind::Index => ("index_name", "table_name", "indexes", "1 = 1".to_string()),
        ObjKind::Trigger => ("trigger_name", "table_name", "triggers", "1 = 1".to_string()),
        ObjKind::Synonym => ("synonym_name", "table_owner || '.' || table_name", "synonyms", "1 = 1".to_string()),
        k => {
            let t = match k {
                ObjKind::MatView => "MATERIALIZED VIEW",
                ObjKind::Procedure => "PROCEDURE",
                ObjKind::Function => "FUNCTION",
                ObjKind::Package => "PACKAGE",
                ObjKind::Sequence => "SEQUENCE",
                _ => "TYPE",
            };
            ("object_name", "NULL", "objects", format!("object_type = '{t}'"))
        }
    };
    Some(format!("SELECT {name}, {parent} FROM {pre}_{from} WHERE {cond}{owner}{}{}", name_filter(e, name, q), paging(e, name, q)))
}

fn sqlserver_page(q: &PageQuery) -> Option<String> {
    let e = Engine::SqlServer;
    let sid = if q.schema.is_empty() { "SCHEMA_ID()".to_string() } else { format!("SCHEMA_ID({})", lit(e, q.schema)) };
    let objects = |types: &str, parent: &str| {
        format!(
            "SELECT o.name, {parent} FROM sys.objects o WHERE o.schema_id = {sid} AND o.is_ms_shipped = 0 AND o.type IN ({types}){}{}",
            name_filter(e, "o.name", q),
            paging(e, "o.name", q)
        )
    };
    Some(match q.kind {
        ObjKind::Table => objects("'U'", "NULL"),
        ObjKind::View => objects("'V'", "NULL"),
        ObjKind::Procedure => objects("'P','PC','X','RF'", "NULL"),
        ObjKind::Function => objects("'FN','IF','TF','FS','FT','AF'", "NULL"),
        ObjKind::Sequence => objects("'SO'", "NULL"),
        ObjKind::Trigger => objects("'TR'", "OBJECT_NAME(o.parent_object_id)"),
        ObjKind::Synonym => format!("SELECT s.name, s.base_object_name FROM sys.synonyms s WHERE s.schema_id = {sid}{}{}", name_filter(e, "s.name", q), paging(e, "s.name", q)),
        ObjKind::Type => format!("SELECT t.name, NULL FROM sys.types t WHERE t.is_user_defined = 1 AND t.schema_id = {sid}{}{}", name_filter(e, "t.name", q), paging(e, "t.name", q)),
        ObjKind::Index => format!(
            "SELECT i.name, o.name FROM sys.indexes i JOIN sys.objects o ON o.object_id = i.object_id WHERE o.schema_id = {sid} AND o.is_ms_shipped = 0 AND i.name IS NOT NULL AND i.is_hypothetical = 0{}{}",
            name_filter(e, "i.name", q),
            paging(e, "i.name, o.name", q)
        ),
        ObjKind::MatView | ObjKind::Package => return None,
    })
}

fn postgres_page(q: &PageQuery) -> Option<String> {
    let e = Engine::Postgres;
    let ns = if q.schema.is_empty() { "current_schema()".to_string() } else { lit(e, q.schema) };
    let rel = |kinds: &str, parent: &str| {
        format!(
            "SELECT c.relname, {parent} FROM pg_catalog.pg_class c JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace WHERE n.nspname = {ns} AND c.relkind IN ({kinds}){}{}",
            name_filter(e, "c.relname", q),
            paging(e, "c.relname", q)
        )
    };
    let routines = |kind: &str| {
        format!(
            "SELECT DISTINCT p.proname, NULL::text FROM pg_catalog.pg_proc p JOIN pg_catalog.pg_namespace n ON n.oid = p.pronamespace WHERE n.nspname = {ns} AND p.prokind = '{kind}'{}{}",
            name_filter(e, "p.proname", q),
            paging(e, "p.proname", q)
        )
    };
    Some(match q.kind {
        ObjKind::Table => rel("'r','p','f'", "NULL"),
        ObjKind::View => rel("'v'", "NULL"),
        ObjKind::MatView => rel("'m'", "NULL"),
        ObjKind::Sequence => rel("'S'", "NULL"),
        ObjKind::Index => rel("'i','I'", "(SELECT t.relname FROM pg_catalog.pg_index x JOIN pg_catalog.pg_class t ON t.oid = x.indrelid WHERE x.indexrelid = c.oid)"),
        ObjKind::Function => routines("f"),
        ObjKind::Procedure => routines("p"),
        ObjKind::Trigger => format!(
            "SELECT t.tgname, c.relname FROM pg_catalog.pg_trigger t JOIN pg_catalog.pg_class c ON c.oid = t.tgrelid JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace WHERE n.nspname = {ns} AND NOT t.tgisinternal{}{}",
            name_filter(e, "t.tgname", q),
            paging(e, "t.tgname, c.relname", q)
        ),
        ObjKind::Type => format!(
            "SELECT t.typname, NULL FROM pg_catalog.pg_type t JOIN pg_catalog.pg_namespace n ON n.oid = t.typnamespace WHERE n.nspname = {ns} AND t.typtype IN ('c','d','e','r','m') AND t.typcategory <> 'A' AND (t.typrelid = 0 OR (SELECT c.relkind FROM pg_catalog.pg_class c WHERE c.oid = t.typrelid) = 'c'){}{}",
            name_filter(e, "t.typname", q),
            paging(e, "t.typname", q)
        ),
        ObjKind::Package | ObjKind::Synonym => return None,
    })
}

fn mysql_page(q: &PageQuery) -> Option<String> {
    let e = Engine::MySql;
    let db = if q.schema.is_empty() { "DATABASE()".to_string() } else { lit(e, q.schema) };
    let (name, parent, from, cond) = match q.kind {
        ObjKind::Table => ("table_name", "NULL", "tables", format!("table_schema = {db} AND table_type = 'BASE TABLE'")),
        ObjKind::View => ("table_name", "NULL", "tables", format!("table_schema = {db} AND table_type = 'VIEW'")),
        ObjKind::Procedure => ("routine_name", "NULL", "routines", format!("routine_schema = {db} AND routine_type = 'PROCEDURE'")),
        ObjKind::Function => ("routine_name", "NULL", "routines", format!("routine_schema = {db} AND routine_type = 'FUNCTION'")),
        ObjKind::Trigger => ("trigger_name", "event_object_table", "triggers", format!("trigger_schema = {db}")),
        ObjKind::Index => {
            return Some(format!(
                "SELECT DISTINCT index_name, table_name FROM information_schema.statistics WHERE table_schema = {db}{}{}",
                name_filter(e, "index_name", q),
                paging(e, "index_name, table_name", q)
            ));
        }
        _ => return None,
    };
    Some(format!("SELECT {name}, {parent} FROM information_schema.{from} WHERE {cond}{}{}", name_filter(e, name, q), paging(e, name, q)))
}

fn sqlite_page(q: &PageQuery) -> Option<String> {
    let e = Engine::Sqlite;
    let (ty, parent) = match q.kind {
        ObjKind::Table => ("table", "NULL"),
        ObjKind::View => ("view", "NULL"),
        ObjKind::Index => ("index", "tbl_name"),
        ObjKind::Trigger => ("trigger", "tbl_name"),
        _ => return None,
    };
    let db = quote_ident(if q.schema.is_empty() { "main" } else { q.schema }, ('"', '"'));
    // Tabelle interne (`sqlite_sequence`, indici automatici) escluse.
    Some(format!(
        "SELECT name, {parent} FROM {db}.sqlite_master WHERE type = '{ty}' AND name NOT LIKE 'sqlite{ESC}_%' ESCAPE '{ESC}'{}{}",
        name_filter(e, "name", q),
        paging(e, "name", q)
    ))
}

// ---------- definizioni ----------

/// Un modo di leggere la definizione: si provano in ordine finché uno dà testo.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DefQuery {
    /// La colonna `col` della prima riga, con `prefix` davanti.
    Value { sql: String, col: usize, prefix: String },
    /// Sorgente PL/SQL a righe (tipo, riga, testo): riga e testo si uniscono con [`join_source`].
    Source { sql: String },
}

/// Modi di leggere la definizione della voce `name` di tipo `kind`; vuoto se il motore non la sa
/// dare (allora il menu non ha la voce).
pub fn definition_queries(e: Engine, schema: &str, kind: ObjKind, name: &str, own: &str) -> Vec<DefQuery> {
    let value = |sql: String| DefQuery::Value { sql, col: 0, prefix: String::new() };
    match e {
        Engine::Oracle => {
            let ddl = match kind {
                ObjKind::Table => "TABLE",
                ObjKind::View => "VIEW",
                ObjKind::MatView => "MATERIALIZED_VIEW",
                ObjKind::Procedure => "PROCEDURE",
                ObjKind::Function => "FUNCTION",
                ObjKind::Package => "PACKAGE",
                ObjKind::Sequence => "SEQUENCE",
                ObjKind::Trigger => "TRIGGER",
                ObjKind::Index => "INDEX",
                ObjKind::Synonym => "SYNONYM",
                ObjKind::Type => "TYPE",
            };
            let owner = if schema.is_empty() { String::new() } else { format!(", {}", lit(e, schema)) };
            let mut out = vec![value(format!("SELECT DBMS_METADATA.GET_DDL('{ddl}', {}{owner}) FROM DUAL", lit(e, name)))];
            // Senza i privilegi per `GET_DDL` sugli oggetti di altri: il sorgente dalle viste.
            let (pre, own_cond) = if !own.is_empty() && (schema == own || schema.is_empty()) {
                ("user", String::new())
            } else if schema.is_empty() {
                ("all", " AND owner = SYS_CONTEXT('USERENV','CURRENT_SCHEMA')".to_string())
            } else {
                ("all", format!(" AND owner = {}", lit(e, schema)))
            };
            let types = match kind {
                ObjKind::Procedure => Some("'PROCEDURE'"),
                ObjKind::Function => Some("'FUNCTION'"),
                ObjKind::Package => Some("'PACKAGE','PACKAGE BODY'"),
                ObjKind::Trigger => Some("'TRIGGER'"),
                ObjKind::Type => Some("'TYPE','TYPE BODY'"),
                _ => None,
            };
            if let Some(t) = types {
                out.push(DefQuery::Source { sql: format!("SELECT type, line, text FROM {pre}_source WHERE name = {} AND type IN ({t}){own_cond} ORDER BY type, line", lit(e, name)) });
            }
            if kind == ObjKind::View {
                let q = quote_ident(name, ('"', '"'));
                out.push(DefQuery::Value { sql: format!("SELECT text FROM {pre}_views WHERE view_name = {}{own_cond}", lit(e, name)), col: 0, prefix: format!("CREATE OR REPLACE VIEW {q} AS\n") });
            }
            out
        }
        Engine::SqlServer => match kind {
            ObjKind::View | ObjKind::Procedure | ObjKind::Function | ObjKind::Trigger => {
                let s = if schema.is_empty() { "SCHEMA_NAME()".to_string() } else { lit(e, schema) };
                vec![value(format!("SELECT OBJECT_DEFINITION(OBJECT_ID(QUOTENAME({s}) + N'.' + QUOTENAME({})))", lit(e, name)))]
            }
            _ => Vec::new(),
        },
        Engine::Postgres => {
            let ns = if schema.is_empty() { "current_schema()".to_string() } else { lit(e, schema) };
            let n = lit(e, name);
            let full = if schema.is_empty() { quote_ident(name, ('"', '"')) } else { format!("{}.{}", quote_ident(schema, ('"', '"')), quote_ident(name, ('"', '"'))) };
            let rel = |kinds: &str, f: &str| format!("SELECT {f} FROM pg_catalog.pg_class c JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace WHERE n.nspname = {ns} AND c.relname = {n} AND c.relkind IN ({kinds})");
            let nl = "';' || chr(10) || chr(10)";
            match kind {
                ObjKind::View => vec![DefQuery::Value { sql: rel("'v'", "pg_catalog.pg_get_viewdef(c.oid, true)"), col: 0, prefix: format!("CREATE OR REPLACE VIEW {full} AS\n") }],
                ObjKind::MatView => vec![DefQuery::Value { sql: rel("'m'", "pg_catalog.pg_get_viewdef(c.oid, true)"), col: 0, prefix: format!("CREATE MATERIALIZED VIEW {full} AS\n") }],
                ObjKind::Index => vec![value(rel("'i','I'", "pg_catalog.pg_get_indexdef(c.oid)"))],
                ObjKind::Function | ObjKind::Procedure => {
                    let k = if kind == ObjKind::Function { 'f' } else { 'p' };
                    vec![value(format!(
                        "SELECT string_agg(pg_catalog.pg_get_functiondef(p.oid), {nl} ORDER BY p.oid) FROM pg_catalog.pg_proc p JOIN pg_catalog.pg_namespace n ON n.oid = p.pronamespace WHERE n.nspname = {ns} AND p.proname = {n} AND p.prokind = '{k}'"
                    ))]
                }
                ObjKind::Trigger => vec![value(format!(
                    "SELECT string_agg(pg_catalog.pg_get_triggerdef(t.oid, true), {nl} ORDER BY t.oid) FROM pg_catalog.pg_trigger t JOIN pg_catalog.pg_class c ON c.oid = t.tgrelid JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace WHERE n.nspname = {ns} AND t.tgname = {n}"
                ))],
                _ => Vec::new(),
            }
        }
        Engine::MySql => {
            let (what, col) = match kind {
                ObjKind::Table => ("TABLE", 1),
                ObjKind::View => ("VIEW", 1),
                ObjKind::Procedure => ("PROCEDURE", 2),
                ObjKind::Function => ("FUNCTION", 2),
                ObjKind::Trigger => ("TRIGGER", 2),
                _ => return Vec::new(),
            };
            let q = |s: &str| format!("`{}`", s.replace('`', "``"));
            let full = if schema.is_empty() { q(name) } else { format!("{}.{}", q(schema), q(name)) };
            vec![DefQuery::Value { sql: format!("SHOW CREATE {what} {full}"), col, prefix: String::new() }]
        }
        Engine::Sqlite => {
            let ty = match kind {
                ObjKind::Table => "table",
                ObjKind::View => "view",
                ObjKind::Index => "index",
                ObjKind::Trigger => "trigger",
                _ => return Vec::new(),
            };
            let db = quote_ident(if schema.is_empty() { "main" } else { schema }, ('"', '"'));
            vec![value(format!("SELECT sql FROM {db}.sqlite_master WHERE type = '{ty}' AND name = {}", lit(e, name)))]
        }
        _ => Vec::new(),
    }
}

/// Il motore sa dare la definizione delle voci di tipo `kind`.
pub fn can_define(e: Engine, kind: ObjKind) -> bool {
    !definition_queries(e, "s", kind, "n", "").is_empty()
}

/// Testo da righe (riga, testo) di `ALL_SOURCE` (colonne 2 e 3 di [`DefQuery::Source`]): `CREATE OR REPLACE` davanti alla prima
/// riga di ogni unità (specifica e corpo), `/` di SQL*Plus fra un'unità e l'altra.
pub fn join_source(rows: &[(String, String)]) -> String {
    let mut out = String::new();
    for (line, text) in rows {
        if line.trim() == "1" {
            if !out.is_empty() {
                if !out.ends_with('\n') {
                    out.push('\n');
                }
                out.push_str("/\n\n");
            }
            out.push_str("CREATE OR REPLACE ");
        }
        out.push_str(text);
    }
    if !out.is_empty() {
        if !out.ends_with('\n') {
            out.push('\n');
        }
        out.push_str("/\n");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn q<'a>(schema: &'a str, kind: ObjKind, filter: &'a str) -> PageQuery<'a> {
        PageQuery { schema, kind, filter, prefix: false, offset: 500, limit: 501, own: "" }
    }

    #[test]
    fn every_folder_of_every_engine_has_a_query() {
        use crate::entity::sql_catalog::object_kinds;
        for e in [Engine::Oracle, Engine::SqlServer, Engine::Postgres, Engine::MySql, Engine::Sqlite] {
            for k in object_kinds(e) {
                let sql = page_sql(e, &q("s", k, "x")).unwrap_or_else(|| panic!("{e:?} {k:?}"));
                assert!(sql.contains("ORDER BY") && sql.contains("500") && sql.contains("501"), "{e:?} {k:?}: {sql}");
            }
        }
        assert!(page_sql(Engine::Generic, &q("s", ObjKind::Table, "")).is_none());
        assert!(page_sql(Engine::Sqlite, &q("main", ObjKind::Procedure, "")).is_none());
    }

    #[test]
    fn oracle_pages() {
        let own = PageQuery { own: "APP", ..q("APP", ObjKind::Table, "") };
        assert_eq!(
            page_sql(Engine::Oracle, &own).unwrap(),
            "SELECT table_name, NULL FROM user_tables WHERE nested = 'NO' AND secondary = 'N' AND dropped = 'NO' ORDER BY table_name OFFSET 500 ROWS FETCH NEXT 501 ROWS ONLY"
        );
        let pk = page_sql(Engine::Oracle, &q("O'X", ObjKind::Package, "a_b%")).unwrap();
        assert_eq!(
            pk,
            "SELECT object_name, NULL FROM all_objects WHERE object_type = 'PACKAGE' AND owner = 'O''X' AND UPPER(object_name) LIKE '%A!_B!%%' ESCAPE '!' ORDER BY object_name OFFSET 500 ROWS FETCH NEXT 501 ROWS ONLY"
        );
        let pre = PageQuery { prefix: true, offset: 0, ..q("S", ObjKind::View, "ord") };
        assert!(page_sql(Engine::Oracle, &pre).unwrap().contains("UPPER(view_name) LIKE 'ORD%'"));
        assert!(page_sql(Engine::Oracle, &q("S", ObjKind::Index, "")).unwrap().starts_with("SELECT index_name, table_name FROM all_indexes"));
        assert!(page_sql(Engine::Oracle, &q("S", ObjKind::MatView, "")).unwrap().contains("object_type = 'MATERIALIZED VIEW'"));
        assert!(page_sql(Engine::Oracle, &q("", ObjKind::Synonym, "")).unwrap().contains("owner = SYS_CONTEXT('USERENV','CURRENT_SCHEMA')"));
    }

    #[test]
    fn other_engines_pages() {
        let ss = page_sql(Engine::SqlServer, &q("dbo", ObjKind::Procedure, "x[y")).unwrap();
        assert!(ss.contains("o.schema_id = SCHEMA_ID(N'dbo')") && ss.contains("LIKE N'%X![Y%' ESCAPE '!'") && ss.ends_with("OFFSET 500 ROWS FETCH NEXT 501 ROWS ONLY"), "{ss}");
        assert!(page_sql(Engine::SqlServer, &q("", ObjKind::Table, "")).unwrap().contains("SCHEMA_ID()"));
        let pg = page_sql(Engine::Postgres, &q("public", ObjKind::Function, "Calc")).unwrap();
        assert!(pg.contains("prokind = 'f'") && pg.contains("p.proname ILIKE '%Calc%' ESCAPE '!'") && pg.ends_with("LIMIT 501 OFFSET 500"), "{pg}");
        let my = page_sql(Engine::MySql, &q("", ObjKind::Trigger, "a\\b'")).unwrap();
        assert!(my.contains("trigger_schema = DATABASE()") && my.contains("LIKE '%A\\\\B''%'"), "{my}");
        let lite = page_sql(Engine::Sqlite, &q("altro db", ObjKind::Index, "")).unwrap();
        assert_eq!(lite, "SELECT name, tbl_name FROM \"altro db\".sqlite_master WHERE type = 'index' AND name NOT LIKE 'sqlite!_%' ESCAPE '!' ORDER BY name LIMIT 501 OFFSET 500");
    }

    #[test]
    fn definitions() {
        let o = definition_queries(Engine::Oracle, "APP", ObjKind::Package, "PKG", "APP");
        assert_eq!(o[0], DefQuery::Value { sql: "SELECT DBMS_METADATA.GET_DDL('PACKAGE', 'PKG', 'APP') FROM DUAL".into(), col: 0, prefix: String::new() });
        assert!(matches!(&o[1], DefQuery::Source { sql } if sql.contains("user_source") && sql.contains("'PACKAGE BODY'")));
        assert!(matches!(&definition_queries(Engine::Oracle, "X", ObjKind::View, "V", "APP")[1], DefQuery::Value { sql, prefix, .. } if sql.contains("all_views") && prefix.starts_with("CREATE OR REPLACE VIEW V AS")));
        assert!(can_define(Engine::Oracle, ObjKind::Sequence));
        assert!(can_define(Engine::SqlServer, ObjKind::Trigger) && !can_define(Engine::SqlServer, ObjKind::Table));
        assert!(matches!(&definition_queries(Engine::Postgres, "public", ObjKind::View, "v", "")[0], DefQuery::Value { prefix, .. } if prefix == "CREATE OR REPLACE VIEW public.v AS\n"));
        assert!(matches!(&definition_queries(Engine::MySql, "", ObjKind::Procedure, "p`x", "")[0], DefQuery::Value { sql, col: 2, .. } if sql == "SHOW CREATE PROCEDURE `p``x`"));
        assert!(can_define(Engine::Sqlite, ObjKind::Trigger) && !can_define(Engine::Sqlite, ObjKind::Procedure));
        assert!(!can_define(Engine::Generic, ObjKind::View));
        let src = [("1", "PACKAGE p AS\n"), ("2", "END;"), ("1", "PACKAGE BODY p AS\n"), ("2", "END;\n")].map(|(l, t)| (l.to_string(), t.to_string()));
        assert_eq!(join_source(&src), "CREATE OR REPLACE PACKAGE p AS\nEND;\n/\n\nCREATE OR REPLACE PACKAGE BODY p AS\nEND;\n/\n");
        assert_eq!(join_source(&[]), "");
    }

    #[test]
    fn client_side_name_filter() {
        assert!(name_matches("Ordini", "", false));
        assert!(name_matches("Ordini", "DIN", false) && !name_matches("Ordini", "DIN", true));
        assert!(name_matches("Ordini", "or", true) && !name_matches("Ordini", "x", false));
    }
}
