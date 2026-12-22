//! Struttura di una tabella per il popup di `Ctrl+click` sul nome nell'editor SQL: colonne (tipo,
//! null, default, chiave), vincoli (chiave primaria, chiavi esterne con la tabella a cui puntano,
//! unici, check), indici e trigger.
//!
//! Qui il modello, le query per motore (solo testo SQL, sempre filtrate per schema e nome della
//! tabella: le esegue il boundary, src/boundary/system/sql_catalog.rs) e la lettura delle righe in
//! un formato comune, uno per sezione:
//! - colonne: nome, tipo, nullable (`Y`/`N`), default, chiave primaria (`Y`/`N`) e, per Oracle,
//!   lunghezza, precisione, scala e caratteri (il tipo si compone con [`column_type`]);
//! - vincoli: nome, tipo (`P`/`R`/`F`/`U`/`C` o le parole intere), colonna, schema, tabella e
//!   colonna a cui punta una chiave esterna, condizione di un check (una riga per colonna);
//! - indici: nome, unico (`Y`/`UNIQUE`/…), colonna (una riga per colonna);
//! - trigger: nome, momento, evento, stato e, per SQLite, il testo `CREATE TRIGGER` da cui si
//!   ricavano momento ed evento.
//!
//! Ogni sezione può fallire da sola: l'errore resta nella sua sezione, le altre si mostrano.
//! I motori senza query qui (ODBC generico) producono le stesse righe con le funzioni di catalogo
//! del driver (`SQLColumns`, `SQLPrimaryKeys`, `SQLForeignKeys`, `SQLStatistics`), senza trigger.

use crate::entity::i18n::tr;
use crate::entity::sql::{Engine, SqlConnection, TokKind, lex};
use crate::entity::sql_catalog::{CatColumn, Catalog, quote_ident, unquote};
use crate::entity::sql_oracle::column_type;
use std::collections::{HashMap, VecDeque};
use std::ops::Range;

/// Righe in testo di una query.
pub type Rows = Vec<Vec<Option<String>>>;

/// Una sezione letta, o il motivo per cui non c'è.
pub type Section<T> = Result<Vec<T>, String>;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ColumnInfo {
    pub name: String,
    pub type_name: String,
    /// `None` se il driver non lo dice.
    pub nullable: Option<bool>,
    /// Espressione del default, com'è nel catalogo.
    pub default: Option<String>,
    pub pk: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ConsKind {
    Primary,
    Foreign,
    Unique,
    Check,
}

impl ConsKind {
    pub fn label(self) -> &'static str {
        match self {
            ConsKind::Primary => "PRIMARY KEY",
            ConsKind::Foreign => "FOREIGN KEY",
            ConsKind::Unique => "UNIQUE",
            ConsKind::Check => "CHECK",
        }
    }

    fn parse(s: &str) -> Option<ConsKind> {
        let s = s.trim().to_ascii_uppercase();
        Some(match s.chars().next()? {
            'P' => ConsKind::Primary,
            'R' | 'F' => ConsKind::Foreign,
            'U' => ConsKind::Unique,
            'C' => ConsKind::Check,
            _ => return None,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Constraint {
    /// Vuoto se il motore non dà un nome (SQLite).
    pub name: String,
    pub kind: ConsKind,
    pub columns: Vec<String>,
    /// Chiave esterna: schema (vuoto = quello della tabella), tabella e colonne a cui punta.
    pub ref_schema: String,
    pub ref_table: String,
    pub ref_columns: Vec<String>,
    /// Check: la condizione, senza `CHECK` e senza le parentesi esterne.
    pub condition: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IndexInfo {
    pub name: String,
    pub unique: bool,
    pub columns: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TriggerInfo {
    pub name: String,
    /// `BEFORE`, `AFTER`, `INSTEAD OF` (con `EACH ROW` se il motore lo dice).
    pub timing: String,
    /// `INSERT OR UPDATE`, `DELETE`, …
    pub event: String,
    /// `ENABLED`/`DISABLED`; vuoto se il motore non lo dice.
    pub status: String,
}

/// Struttura di una tabella o vista.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TableInfo {
    pub schema: String,
    pub table: String,
    pub columns: Section<ColumnInfo>,
    pub constraints: Section<Constraint>,
    pub indexes: Section<IndexInfo>,
    /// `None` se il motore (o il driver) non sa elencarli.
    pub triggers: Option<Section<TriggerInfo>>,
}

/// Sezione a cui appartengono le righe di una query.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Columns,
    Constraints,
    /// Vincoli in più che non tutte le versioni hanno (check di MySQL 8.0.16+): se la query non
    /// riesce si ignora.
    ExtraConstraints,
    /// SQLite: testo `CREATE TABLE`, da cui si leggono i check (si ignora se non riesce).
    CreateSql,
    Indexes,
    Triggers,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InfoQuery {
    pub part: Part,
    pub sql: String,
}

fn q(part: Part, sql: String) -> InfoQuery {
    InfoQuery { part, sql }
}

/// Letterale SQL tra apici (come in src/entity/sql_objects.rs).
fn lit(e: Engine, v: &str) -> String {
    let v = v.replace('\'', "''");
    match e {
        Engine::MySql => format!("'{}'", v.replace('\\', "\\\\")),
        Engine::SqlServer => format!("N'{v}'"),
        _ => format!("'{v}'"),
    }
}

/// Query della struttura della tabella `table` dello schema `schema` (vuoto = corrente) per il
/// motore `e`; `own` = schema dell'utente Oracle leggibile dalle viste `USER_`. Vuoto se il motore
/// non ha query qui (il boundary usa le funzioni di catalogo di ODBC).
pub fn info_queries(e: Engine, schema: &str, table: &str, own: &str) -> Vec<InfoQuery> {
    match e {
        Engine::Oracle => oracle(schema, table, own),
        Engine::SqlServer => sqlserver(schema, table),
        Engine::Postgres => postgres(schema, table),
        Engine::MySql => mysql(schema, table),
        Engine::Sqlite => sqlite(schema, table),
        _ => Vec::new(),
    }
}

fn oracle(schema: &str, table: &str, own: &str) -> Vec<InfoQuery> {
    let e = Engine::Oracle;
    let t = lit(e, table);
    let mine = !own.is_empty() && (schema == own || schema.is_empty());
    // Viste `USER_` senza il filtro sul proprietario, `ALL_` con.
    let p = if mine { "user" } else { "all" };
    let s = if schema.is_empty() { "SYS_CONTEXT('USERENV','CURRENT_SCHEMA')".to_string() } else { lit(e, schema) };
    let own_cond = |col: &str| if mine { String::new() } else { format!(" AND {col} = {s}") };
    let columns = format!(
        "SELECT c.column_name, c.data_type, c.nullable, c.data_default, \
         (SELECT 'Y' FROM {p}_constraints k JOIN {p}_cons_columns kc ON kc.owner = k.owner AND kc.constraint_name = k.constraint_name \
         WHERE k.constraint_type = 'P' AND k.table_name = c.table_name{} AND kc.column_name = c.column_name AND ROWNUM = 1), \
         c.data_length, c.data_precision, c.data_scale, c.char_length \
         FROM {p}_tab_columns c WHERE c.table_name = {t}{} ORDER BY c.column_id",
        own_cond("k.owner"),
        own_cond("c.owner")
    );
    // `search_condition` è LONG: solo nella lista delle colonne; i NOT NULL di sistema si scartano
    // leggendo le righe.
    let constraints = format!(
        "SELECT k.constraint_name, k.constraint_type, kc.column_name, r.owner, r.table_name, rc.column_name, k.search_condition \
         FROM {p}_constraints k \
         LEFT JOIN {p}_cons_columns kc ON kc.owner = k.owner AND kc.constraint_name = k.constraint_name \
         LEFT JOIN all_constraints r ON r.owner = k.r_owner AND r.constraint_name = k.r_constraint_name \
         LEFT JOIN all_cons_columns rc ON rc.owner = r.owner AND rc.constraint_name = r.constraint_name AND rc.position = kc.position \
         WHERE k.table_name = {t}{} AND k.constraint_type IN ('P','R','U','C') \
         ORDER BY k.constraint_type, k.constraint_name, kc.position",
        own_cond("k.owner")
    );
    // `USER_IND_COLUMNS` non ha il proprietario dell'indice.
    let ind_join = if mine { "ic.index_name = i.index_name".to_string() } else { "ic.index_owner = i.owner AND ic.index_name = i.index_name".to_string() };
    let indexes = format!(
        "SELECT i.index_name, i.uniqueness, ic.column_name FROM {p}_indexes i JOIN {p}_ind_columns ic ON {ind_join} \
         WHERE i.table_name = {t}{} ORDER BY i.index_name, ic.column_position",
        own_cond("i.table_owner")
    );
    let triggers = format!("SELECT trigger_name, trigger_type, triggering_event, status FROM {p}_triggers WHERE table_name = {t}{} ORDER BY trigger_name", own_cond("table_owner"));
    vec![q(Part::Columns, columns), q(Part::Constraints, constraints), q(Part::Indexes, indexes), q(Part::Triggers, triggers)]
}

fn sqlserver(schema: &str, table: &str) -> Vec<InfoQuery> {
    let e = Engine::SqlServer;
    let s = if schema.is_empty() { "SCHEMA_NAME()".to_string() } else { lit(e, schema) };
    let oid = format!("OBJECT_ID(QUOTENAME({s}) + N'.' + QUOTENAME({}))", lit(e, table));
    let columns = format!(
        "SELECT c.name, t.name + CASE \
         WHEN t.name IN ('varchar','char','varbinary','binary') THEN '(' + CASE WHEN c.max_length = -1 THEN 'max' ELSE CAST(c.max_length AS varchar(10)) END + ')' \
         WHEN t.name IN ('nvarchar','nchar') THEN '(' + CASE WHEN c.max_length = -1 THEN 'max' ELSE CAST(c.max_length / 2 AS varchar(10)) END + ')' \
         WHEN t.name IN ('decimal','numeric') THEN '(' + CAST(c.precision AS varchar(10)) + ',' + CAST(c.scale AS varchar(10)) + ')' \
         ELSE '' END, \
         CASE WHEN c.is_nullable = 1 THEN 'Y' ELSE 'N' END, dc.definition, \
         CASE WHEN EXISTS (SELECT 1 FROM sys.indexes i JOIN sys.index_columns ic ON ic.object_id = i.object_id AND ic.index_id = i.index_id \
         WHERE i.object_id = c.object_id AND i.is_primary_key = 1 AND ic.column_id = c.column_id) THEN 'Y' ELSE 'N' END \
         FROM sys.columns c JOIN sys.types t ON t.user_type_id = c.user_type_id \
         LEFT JOIN sys.default_constraints dc ON dc.object_id = c.default_object_id \
         WHERE c.object_id = {oid} ORDER BY c.column_id"
    );
    let constraints = format!(
        "SELECT k.name, CASE k.type WHEN 'PK' THEN 'P' ELSE 'U' END, COL_NAME(ic.object_id, ic.column_id), NULL, NULL, NULL, NULL, ic.key_ordinal \
         FROM sys.key_constraints k JOIN sys.index_columns ic ON ic.object_id = k.parent_object_id AND ic.index_id = k.unique_index_id \
         WHERE k.parent_object_id = {oid} \
         UNION ALL \
         SELECT f.name, 'R', COL_NAME(fc.parent_object_id, fc.parent_column_id), OBJECT_SCHEMA_NAME(fc.referenced_object_id), \
         OBJECT_NAME(fc.referenced_object_id), COL_NAME(fc.referenced_object_id, fc.referenced_column_id), NULL, fc.constraint_column_id \
         FROM sys.foreign_keys f JOIN sys.foreign_key_columns fc ON fc.constraint_object_id = f.object_id \
         WHERE f.parent_object_id = {oid} \
         UNION ALL \
         SELECT cc.name, 'C', COL_NAME(cc.parent_object_id, cc.parent_column_id), NULL, NULL, NULL, cc.definition, 0 \
         FROM sys.check_constraints cc WHERE cc.parent_object_id = {oid} \
         ORDER BY 2, 1, 8"
    );
    let indexes = format!(
        "SELECT i.name, CASE WHEN i.is_unique = 1 THEN 'Y' ELSE 'N' END, COL_NAME(ic.object_id, ic.column_id) \
         FROM sys.indexes i JOIN sys.index_columns ic ON ic.object_id = i.object_id AND ic.index_id = i.index_id \
         WHERE i.object_id = {oid} AND i.name IS NOT NULL AND ic.is_included_column = 0 ORDER BY i.name, ic.key_ordinal"
    );
    let triggers = format!(
        "SELECT t.name, CASE WHEN t.is_instead_of_trigger = 1 THEN 'INSTEAD OF' ELSE 'AFTER' END, \
         STUFF((SELECT ', ' + ev.type_desc FROM sys.trigger_events ev WHERE ev.object_id = t.object_id FOR XML PATH('')), 1, 2, ''), \
         CASE WHEN t.is_disabled = 1 THEN 'DISABLED' ELSE 'ENABLED' END \
         FROM sys.triggers t WHERE t.parent_id = {oid} ORDER BY t.name"
    );
    vec![q(Part::Columns, columns), q(Part::Constraints, constraints), q(Part::Indexes, indexes), q(Part::Triggers, triggers)]
}

fn postgres(schema: &str, table: &str) -> Vec<InfoQuery> {
    let e = Engine::Postgres;
    let ns = if schema.is_empty() { "current_schema()".to_string() } else { lit(e, schema) };
    let rel = format!(
        "(SELECT c.oid FROM pg_catalog.pg_class c JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace WHERE n.nspname = {ns} AND c.relname = {})",
        lit(e, table)
    );
    let columns = format!(
        "SELECT a.attname, pg_catalog.format_type(a.atttypid, a.atttypmod), CASE WHEN a.attnotnull THEN 'N' ELSE 'Y' END, \
         pg_catalog.pg_get_expr(d.adbin, d.adrelid), \
         CASE WHEN EXISTS (SELECT 1 FROM pg_catalog.pg_constraint k WHERE k.conrelid = a.attrelid AND k.contype = 'p' AND a.attnum = ANY (k.conkey)) THEN 'Y' ELSE 'N' END \
         FROM pg_catalog.pg_attribute a LEFT JOIN pg_catalog.pg_attrdef d ON d.adrelid = a.attrelid AND d.adnum = a.attnum \
         WHERE a.attrelid = {rel} AND a.attnum > 0 AND NOT a.attisdropped ORDER BY a.attnum"
    );
    let constraints = format!(
        "SELECT k.conname, upper(k.contype::text), a.attname, rn.nspname, rc.relname, ra.attname, \
         CASE WHEN k.contype = 'c' THEN pg_catalog.pg_get_constraintdef(k.oid, true) END \
         FROM pg_catalog.pg_constraint k \
         LEFT JOIN LATERAL unnest(k.conkey) WITH ORDINALITY AS u(attnum, pos) ON true \
         LEFT JOIN pg_catalog.pg_attribute a ON a.attrelid = k.conrelid AND a.attnum = u.attnum \
         LEFT JOIN pg_catalog.pg_class rc ON rc.oid = k.confrelid \
         LEFT JOIN pg_catalog.pg_namespace rn ON rn.oid = rc.relnamespace \
         LEFT JOIN pg_catalog.pg_attribute ra ON ra.attrelid = k.confrelid AND ra.attnum = k.confkey[u.pos] \
         WHERE k.conrelid = {rel} AND k.contype IN ('p','f','u','c') ORDER BY k.contype, k.conname, u.pos"
    );
    let indexes = format!(
        "SELECT ic.relname, CASE WHEN x.indisunique THEN 'Y' ELSE 'N' END, \
         COALESCE(a.attname, pg_catalog.pg_get_indexdef(x.indexrelid, u.pos::int, true)) \
         FROM pg_catalog.pg_index x JOIN pg_catalog.pg_class ic ON ic.oid = x.indexrelid \
         CROSS JOIN LATERAL unnest(x.indkey::int2[]) WITH ORDINALITY AS u(attnum, pos) \
         LEFT JOIN pg_catalog.pg_attribute a ON a.attrelid = x.indrelid AND a.attnum = u.attnum AND u.attnum > 0 \
         WHERE x.indrelid = {rel} AND u.pos <= x.indnkeyatts ORDER BY ic.relname, u.pos"
    );
    let triggers = format!(
        "SELECT t.tgname, \
         CASE WHEN t.tgtype::int & 2 <> 0 THEN 'BEFORE' WHEN t.tgtype::int & 64 <> 0 THEN 'INSTEAD OF' ELSE 'AFTER' END \
         || CASE WHEN t.tgtype::int & 1 <> 0 THEN ' EACH ROW' ELSE ' EACH STATEMENT' END, \
         concat_ws(' OR ', CASE WHEN t.tgtype::int & 4 <> 0 THEN 'INSERT' END, CASE WHEN t.tgtype::int & 16 <> 0 THEN 'UPDATE' END, \
         CASE WHEN t.tgtype::int & 8 <> 0 THEN 'DELETE' END, CASE WHEN t.tgtype::int & 32 <> 0 THEN 'TRUNCATE' END), \
         CASE t.tgenabled WHEN 'D' THEN 'DISABLED' ELSE 'ENABLED' END \
         FROM pg_catalog.pg_trigger t WHERE t.tgrelid = {rel} AND NOT t.tgisinternal ORDER BY t.tgname"
    );
    vec![q(Part::Columns, columns), q(Part::Constraints, constraints), q(Part::Indexes, indexes), q(Part::Triggers, triggers)]
}

fn mysql(schema: &str, table: &str) -> Vec<InfoQuery> {
    let e = Engine::MySql;
    let db = if schema.is_empty() { "DATABASE()".to_string() } else { lit(e, schema) };
    let t = lit(e, table);
    let columns = format!(
        "SELECT column_name, column_type, CASE WHEN is_nullable = 'YES' THEN 'Y' ELSE 'N' END, column_default, \
         CASE WHEN column_key = 'PRI' THEN 'Y' ELSE 'N' END \
         FROM information_schema.columns WHERE table_schema = {db} AND table_name = {t} ORDER BY ordinal_position"
    );
    let constraints = format!(
        "SELECT tc.constraint_name, tc.constraint_type, k.column_name, k.referenced_table_schema, k.referenced_table_name, k.referenced_column_name, NULL \
         FROM information_schema.table_constraints tc \
         JOIN information_schema.key_column_usage k ON k.constraint_schema = tc.constraint_schema AND k.constraint_name = tc.constraint_name \
         AND k.table_schema = tc.table_schema AND k.table_name = tc.table_name \
         WHERE tc.table_schema = {db} AND tc.table_name = {t} AND tc.constraint_type IN ('PRIMARY KEY','UNIQUE','FOREIGN KEY') \
         ORDER BY tc.constraint_type, tc.constraint_name, k.ordinal_position"
    );
    // `check_constraints` c'è da MySQL 8.0.16 (e MariaDB 10.2): prima la query non riesce.
    let checks = format!(
        "SELECT cc.constraint_name, 'C', NULL, NULL, NULL, NULL, cc.check_clause \
         FROM information_schema.check_constraints cc JOIN information_schema.table_constraints tc \
         ON tc.constraint_schema = cc.constraint_schema AND tc.constraint_name = cc.constraint_name \
         WHERE tc.table_schema = {db} AND tc.table_name = {t} AND tc.constraint_type = 'CHECK' ORDER BY cc.constraint_name"
    );
    let indexes = format!(
        "SELECT index_name, CASE WHEN non_unique = 0 THEN 'Y' ELSE 'N' END, column_name \
         FROM information_schema.statistics WHERE table_schema = {db} AND table_name = {t} ORDER BY index_name, seq_in_index"
    );
    let triggers = format!(
        "SELECT trigger_name, action_timing, event_manipulation, NULL FROM information_schema.triggers \
         WHERE event_object_schema = {db} AND event_object_table = {t} ORDER BY trigger_name"
    );
    vec![q(Part::Columns, columns), q(Part::Constraints, constraints), q(Part::ExtraConstraints, checks), q(Part::Indexes, indexes), q(Part::Triggers, triggers)]
}

fn sqlite(schema: &str, table: &str) -> Vec<InfoQuery> {
    let e = Engine::Sqlite;
    let db = if schema.is_empty() { "main" } else { schema };
    let (t, d) = (lit(e, table), lit(e, db));
    let master = format!("{}.sqlite_master", quote_ident(db, ('"', '"')));
    // Solo colonne di testo: il boundary legge le celle come testo.
    let columns = format!(
        "SELECT name, type, CASE WHEN \"notnull\" THEN 'N' ELSE 'Y' END, dflt_value, CASE WHEN pk > 0 THEN 'Y' ELSE 'N' END \
         FROM pragma_table_info({t}, {d}) ORDER BY cid"
    );
    let pk = format!("SELECT '', 'P', name, NULL, NULL, NULL, NULL FROM pragma_table_info({t}, {d}) WHERE pk > 0 ORDER BY pk");
    let fk = format!("SELECT 'fk' || id, 'R', \"from\", {d}, \"table\", \"to\", NULL FROM pragma_foreign_key_list({t}, {d}) ORDER BY id, seq");
    let unique = format!(
        "SELECT il.name, 'U', ii.name, NULL, NULL, NULL, NULL FROM pragma_index_list({t}, {d}) il, pragma_index_info(il.name, {d}) ii \
         WHERE il.origin = 'u' ORDER BY il.name, ii.seqno"
    );
    let create = format!("SELECT sql FROM {master} WHERE type = 'table' AND name = {t}");
    let indexes = format!(
        "SELECT il.name, CASE WHEN il.\"unique\" THEN 'Y' ELSE 'N' END, ii.name FROM pragma_index_list({t}, {d}) il, pragma_index_info(il.name, {d}) ii \
         ORDER BY il.name, ii.seqno"
    );
    let triggers = format!("SELECT name, NULL, NULL, NULL, sql FROM {master} WHERE type = 'trigger' AND tbl_name = {t} ORDER BY name");
    vec![
        q(Part::Columns, columns),
        q(Part::Constraints, pk),
        q(Part::Constraints, fk),
        q(Part::Constraints, unique),
        q(Part::CreateSql, create),
        q(Part::Indexes, indexes),
        q(Part::Triggers, triggers),
    ]
}

// ---------- lettura delle righe ----------

fn cell(r: &[Option<String>], k: usize) -> Option<&str> {
    r.get(k).and_then(|v| v.as_deref())
}

fn text(r: &[Option<String>], k: usize) -> String {
    cell(r, k).map(str::trim).unwrap_or_default().to_string()
}

/// Sì/no da un valore del catalogo (`Y`, `YES`, `1`, `true`, `UNIQUE`…); `None` se non si capisce.
pub fn flag(v: Option<&str>) -> Option<bool> {
    let v = v?.trim().to_ascii_uppercase();
    match v.as_str() {
        "Y" | "YES" | "1" | "T" | "TRUE" | "UNIQUE" => Some(true),
        "N" | "NO" | "0" | "F" | "FALSE" | "NONUNIQUE" => Some(false),
        _ => None,
    }
}

/// Testo su una riga sola (default e condizioni possono andare a capo).
fn one_line(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Toglie le parentesi che racchiudono tutto il testo (`((a > 0))` → `a > 0`).
fn strip_parens(s: &str) -> &str {
    let mut s = s.trim();
    while s.starts_with('(') && s.ends_with(')') {
        // La prima parentesi deve chiudersi con l'ultima.
        let mut depth = 0i32;
        let mut closes_at_end = false;
        for (i, c) in s.char_indices() {
            match c {
                '(' => depth += 1,
                ')' => {
                    depth -= 1;
                    if depth == 0 {
                        closes_at_end = i == s.len() - 1;
                        break;
                    }
                }
                _ => {}
            }
        }
        if !closes_at_end {
            break;
        }
        s = s[1..s.len() - 1].trim();
    }
    s
}

/// Condizione di un check com'è da mostrare: senza `CHECK` davanti e senza parentesi esterne.
pub fn check_condition(s: &str) -> String {
    let s = one_line(s);
    let t = s.trim();
    let t = match t.get(..5) {
        Some(h) if h.eq_ignore_ascii_case("check") && !t[5..].starts_with(|c: char| c.is_alphanumeric() || c == '_') => t[5..].trim_start(),
        _ => t,
    };
    strip_parens(t).to_string()
}

/// Check di Oracle generato per una colonna `NOT NULL` (`"COL" IS NOT NULL`): non si mostra.
fn oracle_not_null(name: &str, cond: &str) -> bool {
    let c = cond.trim().to_ascii_uppercase();
    let Some(col) = c.strip_suffix("IS NOT NULL") else { return false };
    let col = col.trim();
    name.starts_with("SYS_C") && !col.is_empty() && !col.contains(" AND ") && !col.contains(" OR ")
}

fn columns_from(e: Engine, rows: &Rows) -> Vec<ColumnInfo> {
    rows.iter()
        .filter_map(|r| {
            let name = text(r, 0);
            if name.is_empty() {
                return None;
            }
            let type_name = if e == Engine::Oracle { column_type(&text(r, 1), cell(r, 5), cell(r, 6), cell(r, 7), cell(r, 8)) } else { text(r, 1) };
            let default = cell(r, 3).map(one_line).filter(|d| !d.is_empty());
            Some(ColumnInfo { name, type_name, nullable: flag(cell(r, 2)), default, pk: flag(cell(r, 4)) == Some(true) })
        })
        .collect()
}

fn push_unique(v: &mut Vec<String>, s: String) {
    if !s.is_empty() && !v.contains(&s) {
        v.push(s);
    }
}

fn constraints_from(e: Engine, rows: &Rows, out: &mut Vec<Constraint>) {
    for r in rows {
        let Some(kind) = cell(r, 1).and_then(ConsKind::parse) else { continue };
        let name = text(r, 0);
        // Righe dello stesso vincolo (una per colonna) una dopo l'altra; SQLite non dà nomi
        // alla chiave primaria: una sola.
        let same = out.last_mut().filter(|c| c.kind == kind && c.name == name && (!name.is_empty() || kind == ConsKind::Primary));
        let c = match same {
            Some(c) => c,
            None => {
                out.push(Constraint { name, kind, columns: Vec::new(), ref_schema: text(r, 3), ref_table: text(r, 4), ref_columns: Vec::new(), condition: String::new() });
                out.last_mut().expect("appena aggiunto")
            }
        };
        push_unique(&mut c.columns, text(r, 2));
        if kind == ConsKind::Foreign {
            // Colonne a cui punta: in ordine, anche ripetute no.
            let rc = text(r, 5);
            if !rc.is_empty() && c.ref_columns.len() < c.columns.len() {
                c.ref_columns.push(rc);
            }
        }
        if kind == ConsKind::Check && c.condition.is_empty() {
            c.condition = cell(r, 6).map(check_condition).unwrap_or_default();
        }
    }
    if e == Engine::Oracle {
        out.retain(|c| !(c.kind == ConsKind::Check && oracle_not_null(&c.name, &c.condition)));
    }
}

fn indexes_from(rows: &Rows) -> Vec<IndexInfo> {
    let mut out: Vec<IndexInfo> = Vec::new();
    for r in rows {
        let name = text(r, 0);
        if name.is_empty() {
            continue;
        }
        if out.last().is_none_or(|i| i.name != name) {
            out.push(IndexInfo { name, unique: flag(cell(r, 1)) == Some(true), columns: Vec::new() });
        }
        if let Some(i) = out.last_mut() {
            push_unique(&mut i.columns, text(r, 2));
        }
    }
    out
}

fn triggers_from(rows: &Rows) -> Vec<TriggerInfo> {
    rows.iter()
        .filter_map(|r| {
            let name = text(r, 0);
            if name.is_empty() {
                return None;
            }
            let (mut timing, mut event) = (one_line(&text(r, 1)), one_line(&text(r, 2)));
            if timing.is_empty()
                && let Some(sql) = cell(r, 4)
            {
                (timing, event) = sqlite_trigger_timing(sql);
            }
            Some(TriggerInfo { name, timing, event, status: text(r, 3) })
        })
        .collect()
}

/// Momento ed evento di un trigger SQLite dal suo `CREATE TRIGGER` (prima di `ON`): `BEFORE`
/// se non è scritto, come per SQLite.
pub fn sqlite_trigger_timing(sql: &str) -> (String, String) {
    let toks: Vec<_> = lex(sql, false).into_iter().filter(|t| t.kind != TokKind::Comment).collect();
    let word = |i: usize| toks.get(i).filter(|t| matches!(t.kind, TokKind::Word | TokKind::Quoted)).map(|t| &sql[t.range.clone()]);
    let is = |i: usize, w: &str| toks.get(i).is_some_and(|t| t.kind == TokKind::Word && sql[t.range.clone()].eq_ignore_ascii_case(w));
    let Some(mut i) = (0..toks.len()).find(|&i| is(i, "trigger")) else { return (String::new(), String::new()) };
    i += 1;
    if is(i, "if") && is(i + 1, "not") && is(i + 2, "exists") {
        i += 3;
    }
    // Nome, anche `schema.nome`.
    if word(i).is_some() {
        i += 1;
        while toks.get(i).is_some_and(|t| &sql[t.range.clone()] == ".") && word(i + 1).is_some() {
            i += 2;
        }
    }
    let mut timing = String::from("BEFORE");
    if is(i, "before") || is(i, "after") {
        timing = sql[toks[i].range.clone()].to_ascii_uppercase();
        i += 1;
    } else if is(i, "instead") && is(i + 1, "of") {
        timing = "INSTEAD OF".into();
        i += 2;
    }
    let mut event = Vec::new();
    while i < toks.len() && !is(i, "on") {
        let t = &sql[toks[i].range.clone()];
        let kw = ["insert", "update", "delete", "of", "or"].iter().any(|k| t.eq_ignore_ascii_case(k));
        event.push(if kw { t.to_ascii_uppercase() } else { t.to_string() });
        i += 1;
    }
    let event = event.join(" ").replace(" ,", ",");
    (timing, event)
}

/// Check scritti nel `CREATE TABLE` di SQLite (`CHECK (…)`, con `CONSTRAINT nome` davanti se
/// c'è), alla buona: il catalogo di SQLite non li elenca.
pub fn create_table_checks(sql: &str) -> Vec<Constraint> {
    let toks: Vec<_> = lex(sql, false).into_iter().filter(|t| t.kind != TokKind::Comment).collect();
    let txt = |i: usize| &sql[toks[i].range.clone()];
    let mut out = Vec::new();
    for i in 0..toks.len() {
        if !(toks[i].kind == TokKind::Word && txt(i).eq_ignore_ascii_case("check")) || toks.get(i + 1).is_none_or(|t| &sql[t.range.clone()] != "(") {
            continue;
        }
        let mut depth = 0;
        let mut end = None;
        for (j, t) in toks.iter().enumerate().skip(i + 1) {
            match &sql[t.range.clone()] {
                "(" => depth += 1,
                ")" => {
                    depth -= 1;
                    if depth == 0 {
                        end = Some(j);
                        break;
                    }
                }
                _ => {}
            }
        }
        let Some(end) = end else { continue };
        let cond = &sql[toks[i + 1].range.end..toks[end].range.start];
        let name = if i >= 2 && toks[i - 2].kind == TokKind::Word && txt(i - 2).eq_ignore_ascii_case("constraint") {
            crate::entity::sql_catalog::unquote(txt(i - 1))
        } else {
            String::new()
        };
        out.push(Constraint { name, kind: ConsKind::Check, columns: Vec::new(), ref_schema: String::new(), ref_table: String::new(), ref_columns: Vec::new(), condition: check_condition(cond) });
    }
    out
}

/// Struttura della tabella dalle righe lette per ogni query (nell'ordine di [`info_queries`]).
/// Una sezione fallisce se fallisce una delle sue query obbligatorie; i trigger sono `None` se
/// non c'è nessuna query per loro.
pub fn assemble(e: Engine, schema: &str, table: &str, results: Vec<(Part, Result<Rows, String>)>) -> TableInfo {
    let mut columns: Section<ColumnInfo> = Ok(Vec::new());
    let mut cons: Section<Constraint> = Ok(Vec::new());
    let mut indexes: Section<IndexInfo> = Ok(Vec::new());
    let mut triggers: Option<Section<TriggerInfo>> = None;
    let mut checks: Vec<Constraint> = Vec::new();
    for (part, res) in results {
        match (part, res) {
            (Part::Columns, Ok(rows)) => {
                if let Ok(v) = &mut columns {
                    v.extend(columns_from(e, &rows));
                }
            }
            (Part::Constraints | Part::ExtraConstraints, Ok(rows)) => {
                if let Ok(v) = &mut cons {
                    constraints_from(e, &rows, v);
                }
            }
            (Part::CreateSql, Ok(rows)) => {
                for sql in rows.iter().filter_map(|r| cell(r, 0)) {
                    checks.extend(create_table_checks(sql));
                }
            }
            (Part::Indexes, Ok(rows)) => {
                if let Ok(v) = &mut indexes {
                    v.extend(indexes_from(&rows));
                }
            }
            (Part::Triggers, Ok(rows)) => match &mut triggers {
                Some(Ok(v)) => v.extend(triggers_from(&rows)),
                Some(Err(_)) => {}
                None => triggers = Some(Ok(triggers_from(&rows))),
            },
            (Part::ExtraConstraints | Part::CreateSql, Err(_)) => {}
            (Part::Columns, Err(m)) => columns = columns.and(Err(m)),
            (Part::Constraints, Err(m)) => cons = cons.and(Err(m)),
            (Part::Indexes, Err(m)) => indexes = indexes.and(Err(m)),
            (Part::Triggers, Err(m)) => {
                if !matches!(triggers, Some(Err(_))) {
                    triggers = Some(Err(m));
                }
            }
        }
    }
    if let Ok(v) = &mut cons {
        v.extend(checks);
        // Prima la chiave primaria, poi le esterne, gli unici e i check (ordine stabile).
        v.sort_by_key(|c| c.kind);
    }
    TableInfo { schema: schema.to_string(), table: table.to_string(), columns, constraints: cons, indexes, triggers }
}

// ---------- testo del popup ----------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineKind {
    /// Titolo di una sezione (`Colonne (5)`).
    Section,
    Row,
    /// Sezione vuota o non disponibile.
    Note,
    Error,
    /// Riga vuota fra le sezioni.
    Blank,
}

/// Una riga del popup: testo (copiabile), stile e, per una chiave esterna, il collegamento alla
/// tabella a cui punta (byte del testo, schema, tabella).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InfoLine {
    pub text: String,
    pub kind: LineKind,
    pub link: Option<(Range<usize>, String, String)>,
}

impl InfoLine {
    fn new(text: impl Into<String>, kind: LineKind) -> InfoLine {
        InfoLine { text: text.into(), kind, link: None }
    }
}

fn pad(s: &str, w: usize) -> String {
    let n = s.chars().count();
    format!("{s}{}", " ".repeat(w.saturating_sub(n)))
}

fn section<T>(out: &mut Vec<InfoLine>, title: &str, s: &Section<T>, empty: &str, rows: impl FnOnce(&[T], &mut Vec<InfoLine>)) {
    if !out.is_empty() {
        out.push(InfoLine::new("", LineKind::Blank));
    }
    match s {
        Ok(v) => {
            out.push(InfoLine::new(format!("{title} ({})", v.len()), LineKind::Section));
            if v.is_empty() {
                out.push(InfoLine::new(format!("  {empty}"), LineKind::Note));
            } else {
                rows(v, out);
            }
        }
        Err(e) => {
            out.push(InfoLine::new(title, LineKind::Section));
            for l in e.lines().filter(|l| !l.trim().is_empty()) {
                out.push(InfoLine::new(format!("  {}", l.trim_end()), LineKind::Error));
            }
        }
    }
}

/// Righe del popup per la struttura `info`: sezioni Colonne, Vincoli, Indici, Trigger, con le
/// colonne allineate.
/// Senza colonne la tabella non c'è (nome scritto a mano, non nel catalogo letto) o l'utente non
/// la vede: una riga sola, «tabella non trovata», al posto delle sezioni vuote.
pub fn info_lines(info: &TableInfo) -> Vec<InfoLine> {
    let mut out = Vec::new();
    if info.columns.as_ref().is_ok_and(Vec::is_empty) {
        out.push(InfoLine::new(tr("Tabella non trovata (o non visibile con questo utente)"), LineKind::Note));
        return out;
    }
    let fk_cols: Vec<&str> = info.constraints.as_ref().map(|v| v.iter().filter(|c| c.kind == ConsKind::Foreign).flat_map(|c| c.columns.iter().map(String::as_str)).collect()).unwrap_or_default();
    section(&mut out, tr("Colonne"), &info.columns, tr("nessuna"), |cols, out| {
        let nw = cols.iter().map(|c| c.name.chars().count()).max().unwrap_or(0);
        let tw = cols.iter().map(|c| c.type_name.chars().count()).max().unwrap_or(0);
        for c in cols {
            let mut keys = Vec::new();
            if c.pk {
                keys.push("PK");
            }
            if fk_cols.contains(&c.name.as_str()) {
                keys.push("FK");
            }
            let null = match c.nullable {
                Some(true) => "NULL",
                Some(false) => "NOT NULL",
                None => "",
            };
            let mut line = format!("  {} {} {} {}", pad(&keys.join(" "), 5), pad(&c.name, nw), pad(&c.type_name, tw), pad(null, 8));
            if let Some(d) = &c.default {
                line.push_str(&format!(" DEFAULT {d}"));
            }
            out.push(InfoLine::new(line.trim_end(), LineKind::Row));
        }
    });
    section(&mut out, tr("Vincoli"), &info.constraints, tr("nessuno"), |cons, out| {
        let nw = cons.iter().map(|c| c.name.chars().count()).max().unwrap_or(0);
        for c in cons {
            let mut line = format!("  {} {}", pad(c.kind.label(), 11), pad(&c.name, nw));
            if !c.columns.is_empty() {
                line.push_str(&format!(" ({})", c.columns.join(", ")));
            }
            let mut link = None;
            match c.kind {
                ConsKind::Foreign if !c.ref_table.is_empty() => {
                    let schema = if c.ref_schema.is_empty() { info.schema.clone() } else { c.ref_schema.clone() };
                    let shown = if schema == info.schema || schema.is_empty() { c.ref_table.clone() } else { format!("{schema}.{}", c.ref_table) };
                    line.push_str(" → ");
                    let start = line.len();
                    line.push_str(&shown);
                    link = Some((start..line.len(), schema, c.ref_table.clone()));
                    if !c.ref_columns.is_empty() {
                        line.push_str(&format!(" ({})", c.ref_columns.join(", ")));
                    }
                }
                ConsKind::Check if !c.condition.is_empty() => line.push_str(&format!(": {}", c.condition)),
                _ => {}
            }
            let trimmed = line.trim_end().len();
            line.truncate(trimmed);
            out.push(InfoLine { text: line, kind: LineKind::Row, link });
        }
    });
    section(&mut out, tr("Indici"), &info.indexes, tr("nessuno"), |idx, out| {
        let nw = idx.iter().map(|i| i.name.chars().count()).max().unwrap_or(0);
        for i in idx {
            let mut line = format!("  {} ({})", pad(&i.name, nw), i.columns.join(", "));
            if i.unique {
                line.push_str("  UNIQUE");
            }
            out.push(InfoLine::new(line, LineKind::Row));
        }
    });
    match &info.triggers {
        Some(s) => section(&mut out, tr("Trigger"), s, tr("nessuno"), |trg, out| {
            let nw = trg.iter().map(|t| t.name.chars().count()).max().unwrap_or(0);
            let ww = trg.iter().map(|t| format!("{} {}", t.timing, t.event).trim().chars().count()).max().unwrap_or(0);
            for t in trg {
                let when = format!("{} {}", t.timing, t.event).trim().to_string();
                out.push(InfoLine::new(format!("  {} {} {}", pad(&t.name, nw), pad(&when, ww), t.status).trim_end(), LineKind::Row));
            }
        }),
        None => {
            out.push(InfoLine::new("", LineKind::Blank));
            out.push(InfoLine::new(tr("Trigger"), LineKind::Section));
            out.push(InfoLine::new(format!("  {}", tr("non disponibili con questo driver")), LineKind::Note));
        }
    }
    out
}

// ---------- riferimenti del prompt: tabelle, colonne, percorso fra chiavi esterne (#156) ----------

/// Identità di una tabella del catalogo SQL: schema e nome come li dà il database.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TableId {
    pub schema: String,
    pub table: String,
}

impl TableId {
    pub fn new(schema: impl Into<String>, table: impl Into<String>) -> TableId {
        TableId { schema: schema.into(), table: table.into() }
    }

    fn key(&self) -> (String, String) {
        (self.schema.to_ascii_lowercase(), self.table.to_ascii_lowercase())
    }

    /// Nome da mostrare: senza schema se è quello predefinito (o vuoto), altrimenti `schema.tabella`.
    pub fn label(&self, default_schema: &str) -> String {
        if self.schema.is_empty() || self.schema.eq_ignore_ascii_case(default_schema) {
            self.table.clone()
        } else {
            format!("{}.{}", self.schema, self.table)
        }
    }
}

/// Chiave esterna di una tabella: colonne della tabella che puntano a colonne di un'altra.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ForeignKey {
    pub columns: Vec<String>,
    pub ref_schema: String,
    pub ref_table: String,
    pub ref_columns: Vec<String>,
}

/// Una tabella del catalogo della connessione per i riferimenti del prompt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CatalogTable {
    pub id: TableId,
    pub columns: Vec<CatColumn>,
    pub foreign_keys: Vec<ForeignKey>,
}

fn foreign_keys_of(info: &TableInfo) -> Vec<ForeignKey> {
    let Ok(cons) = &info.constraints else { return Vec::new() };
    cons.iter()
        .filter(|c| c.kind == ConsKind::Foreign && !c.ref_table.is_empty() && !c.columns.is_empty())
        .map(|c| ForeignKey {
            columns: c.columns.clone(),
            ref_schema: if c.ref_schema.is_empty() { info.schema.clone() } else { c.ref_schema.clone() },
            ref_table: c.ref_table.clone(),
            ref_columns: c.ref_columns.clone(),
        })
        .collect()
}

/// Catalogo delle tabelle di una connessione per i riferimenti del prompt: nomi, colonne e
/// chiavi esterne. Si costruisce dal catalogo dell'explorer ([`Catalog`]) e dalle strutture
/// lette ([`TableInfo`]); le tabelle senza struttura hanno solo le colonne (nessun percorso).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TableCatalog {
    pub default_schema: String,
    pub tables: Vec<CatalogTable>,
}

impl TableCatalog {
    pub fn new(default_schema: impl Into<String>, tables: Vec<CatalogTable>) -> TableCatalog {
        TableCatalog { default_schema: default_schema.into(), tables }
    }

    /// Dal catalogo della connessione e dalle strutture delle tabelle (che portano le chiavi
    /// esterne). Le tabelle solo nelle strutture si aggiungono; le colonne si prendono dal
    /// catalogo se lette, altrimenti dalla struttura.
    pub fn from_catalog(catalog: &Catalog, infos: &[TableInfo]) -> TableCatalog {
        let info_for = |schema: &str, table: &str| {
            infos.iter().find(|i| {
                i.table.eq_ignore_ascii_case(table) && (i.schema.is_empty() || i.schema.eq_ignore_ascii_case(schema))
            })
        };
        let mut tables = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for s in &catalog.schemas {
            let mut objs: Vec<&crate::entity::sql_catalog::Obj> = Vec::new();
            for f in &s.folders {
                if f.kind.has_columns()
                    && let Some(items) = f.items.ready()
                {
                    objs.extend(items.iter());
                }
            }
            for l in &s.lookups {
                if let Some(page) = l.found.ready() {
                    objs.extend(page.rows.iter().filter(|o| o.kind.has_columns()));
                }
            }
            for o in objs {
                if !seen.insert((s.name.to_ascii_lowercase(), o.name.to_ascii_lowercase())) {
                    continue;
                }
                let id = TableId::new(&s.name, &o.name);
                let info = info_for(&s.name, &o.name);
                let mut columns: Vec<CatColumn> = s.columns_of(&o.name).ready().cloned().unwrap_or_default();
                if columns.is_empty()
                    && let Some(i) = info
                    && let Ok(cols) = &i.columns
                {
                    columns = cols.iter().map(|c| CatColumn { name: c.name.clone(), type_name: c.type_name.clone() }).collect();
                }
                let foreign_keys = info.map(foreign_keys_of).unwrap_or_default();
                tables.push(CatalogTable { id, columns, foreign_keys });
            }
        }
        for info in infos {
            let k = (info.schema.to_ascii_lowercase(), info.table.to_ascii_lowercase());
            if !seen.insert(k) {
                continue;
            }
            let columns = info
                .columns
                .as_ref()
                .map(|cols| cols.iter().map(|c| CatColumn { name: c.name.clone(), type_name: c.type_name.clone() }).collect())
                .unwrap_or_default();
            tables.push(CatalogTable { id: TableId::new(&info.schema, &info.table), columns, foreign_keys: foreign_keys_of(info) });
        }
        TableCatalog { default_schema: catalog.default_schema.clone(), tables }
    }

    /// Tabella per nome (senza distinguere maiuscole), nello schema indicato se c'è.
    pub fn find(&self, schema: Option<&str>, name: &str) -> Option<&CatalogTable> {
        let name = name.trim();
        let schema = schema.map(str::trim).filter(|s| !s.is_empty());
        self.tables.iter().find(|t| {
            t.id.table.eq_ignore_ascii_case(name)
                && schema.is_none_or(|s| t.id.schema.eq_ignore_ascii_case(s))
        })
    }

    /// Tabelle dal nome più vicino a `name` (distanza di modifica entro metà del nome, al più
    /// `limit`), dalla più vicina.
    pub fn nearest(&self, name: &str, limit: usize) -> Vec<TableId> {
        let query = unquote(name.trim()).to_ascii_lowercase();
        if query.is_empty() || limit == 0 {
            return Vec::new();
        }
        let cutoff = ((query.chars().count() + 1) / 2).max(2);
        let mut scored: Vec<(usize, String, String, TableId)> = self
            .tables
            .iter()
            .filter_map(|t| {
                let cand = t.id.table.to_ascii_lowercase();
                let d = edit_distance(&query, &cand);
                (d <= cutoff).then(|| (d, cand, t.id.schema.to_ascii_lowercase(), t.id.clone()))
            })
            .collect();
        scored.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)).then_with(|| a.2.cmp(&b.2)));
        scored.into_iter().take(limit).map(|(_, _, _, id)| id).collect()
    }

    /// Grafo delle chiavi esterne fra le tabelle del catalogo (non orientato per i percorsi).
    pub fn graph(&self) -> ForeignKeyGraph {
        ForeignKeyGraph::from_tables(&self.tables)
    }

    /// Tabelle e colonne citate in un testo libero: i nomi di tabelle note che compaiono come
    /// parole (anche al singolare o al plurale), i nomi qualificati `schema.tabella`, e il nome
    /// dopo «tabella»/«table» anche se non esiste.
    pub fn mentions(&self, prompt: &str) -> Vec<SqlMention> {
        let tokens = prompt_tokens(prompt);
        let mut mentions: Vec<SqlMention> = Vec::new();
        let mut after_table = false;
        for tok in &tokens {
            let low = tok.to_ascii_lowercase();
            if matches!(low.as_str(), "tabella" | "tabelle" | "table" | "tables") {
                after_table = true;
                continue;
            }
            if after_table {
                after_table = false;
                if !STOPWORDS.contains(&low.as_str()) && low.chars().any(|c| c.is_alphabetic()) {
                    // Scritto come nome di tabella: vale solo il nome esatto, non il singolare o
                    // il plurale («la tabella fatture» con la sola `fattura` non esiste).
                    let (schema, table) = split_qualified(tok);
                    let name = self.find(schema.as_deref(), &table).map_or_else(|| tok.clone(), |t| self.mention_name(&t.id));
                    merge_mention(&mut mentions, name, Vec::new());
                    continue;
                }
            }
            if let Some(id) = self.lookup_token(tok) {
                merge_mention(&mut mentions, self.mention_name(&id), Vec::new());
            } else if let Some((prefix, _col)) = tok.rsplit_once('.')
                && let Some(id) = self.lookup_token(prefix)
            {
                merge_mention(&mut mentions, self.mention_name(&id), Vec::new());
            }
        }
        // Colonne citate: token uguali a nomi di colonne delle tabelle già citate, o
        // `tabella.colonna` (che aggiunge anche la tabella se non era già presente).
        for tok in &tokens {
            let low = tok.to_ascii_lowercase();
            if matches!(low.as_str(), "tabella" | "tabelle" | "table" | "tables") {
                continue;
            }
            if let Some((table_part, col_part)) = tok.rsplit_once('.') {
                let col = unquote(col_part);
                let Some(id) = self.lookup_token(table_part) else { continue };
                let Some(table) = self.find(Some(&id.schema), &id.table) else { continue };
                let Some(col) = table.columns.iter().find(|c| c.name.eq_ignore_ascii_case(&col)).map(|c| c.name.clone()) else {
                    continue;
                };
                let name = self.mention_name(&id);
                if let Some(m) = mentions.iter_mut().find(|m| m.table.eq_ignore_ascii_case(&name)) {
                    if !m.columns.iter().any(|x| x.eq_ignore_ascii_case(&col)) {
                        m.columns.push(col);
                    }
                } else {
                    mentions.push(SqlMention { table: name, columns: vec![col] });
                }
            } else {
                for m in mentions.iter_mut() {
                    let (schema, name) = split_qualified(&m.table);
                    let Some(table) = self.find(schema.as_deref(), &name) else { continue };
                    if let Some(col) = table.columns.iter().find(|c| c.name.eq_ignore_ascii_case(&low)).map(|c| c.name.clone())
                        && !m.columns.iter().any(|x| x.eq_ignore_ascii_case(&col))
                    {
                        m.columns.push(col);
                    }
                }
            }
        }
        mentions
    }

    /// Come [`mentions`](Self::mentions), con la posizione di ogni citazione. Una tabella che si
    /// chiama come una parola comune (`user`, `order`, `file`) conta solo se è scritta come
    /// tabella: dopo «tabella»/«table» (o `FROM`, `JOIN`, `INTO`, `UPDATE` maiuscoli), seguita da
    /// «table», fra apici o backtick, con lo schema o con una sua colonna (`user.email`).
    pub fn cited(&self, prompt: &str) -> Vec<CitedTable> {
        let words = words(prompt);
        let mut out = Vec::new();
        for mention in self.mentions(prompt) {
            let (schema, name) = split_qualified(&mention.table);
            let known = self.find(schema.as_deref(), &name).map(|t| t.id.key());
            let mut first: Option<std::ops::Range<usize>> = None;
            let mut explicit: Option<std::ops::Range<usize>> = None;
            for (i, &(at, word)) in words.iter().enumerate() {
                let same = |w: &str| match &known {
                    Some(key) => self.lookup_token(w).is_some_and(|id| id.key() == *key),
                    None => w.eq_ignore_ascii_case(&mention.table),
                };
                let whole = same(word);
                let column = !whole
                    && word.rsplit_once('.').is_some_and(|(table, column)| {
                        same(table)
                            && self
                                .find(schema.as_deref(), &name)
                                .is_some_and(|t| t.columns.iter().any(|c| c.name.eq_ignore_ascii_case(column)))
                    });
                if !whole && !column && !word.rsplit_once('.').is_some_and(|(table, _)| same(table)) {
                    continue;
                }
                let span = at..at + word.len();
                first.get_or_insert_with(|| span.clone());
                let before = i.checked_sub(1).map(|k| words[k].1).unwrap_or_default();
                let after = words.get(i + 1).map(|w| w.1).unwrap_or_default();
                let marked = matches!(before.to_ascii_lowercase().as_str(), "tabella" | "tabelle" | "table" | "tables")
                    || matches!(before, "FROM" | "JOIN" | "INTO" | "UPDATE")
                    || matches!(after.to_ascii_lowercase().as_str(), "table" | "tables")
                    || prompt[..at].ends_with(['`', '"', '['])
                    || (whole && word.contains('.'))
                    || column;
                if marked {
                    explicit.get_or_insert(span);
                }
            }
            let common = COMMON_WORDS.contains(&name.to_ascii_lowercase().as_str());
            let span = if common { explicit } else { explicit.or(first) };
            if let Some(span) = span {
                out.push(CitedTable { mention, span });
            }
        }
        out
    }

    fn mention_name(&self, id: &TableId) -> String {
        if id.schema.is_empty() { id.table.clone() } else { format!("{}.{}", id.schema, id.table) }
    }

    fn lookup_token(&self, tok: &str) -> Option<TableId> {
        let tok = tok.trim().trim_matches('.');
        if tok.is_empty() {
            return None;
        }
        let (schema, name) = split_qualified(tok);
        if let Some(t) = self.find(schema.as_deref(), &name) {
            return Some(t.id.clone());
        }
        if schema.is_some() {
            return None;
        }
        // Singolare/plurale fatto cadere la vocale finale (`prodotto` → `prodotti`).
        let token = name.to_ascii_lowercase();
        if token.chars().count() < 4 || !token.chars().last().is_some_and(is_i_vowel) {
            return None;
        }
        let stem = &token[..token.len() - 1];
        let mut found: Vec<TableId> = self
            .tables
            .iter()
            .filter(|t| {
                let cand = t.id.table.to_ascii_lowercase();
                cand.chars().count() >= 4 && cand.chars().last().is_some_and(is_i_vowel) && &cand[..cand.len() - 1] == stem
            })
            .map(|t| t.id.clone())
            .collect();
        found.sort();
        found.dedup();
        (found.len() == 1).then(|| found.remove(0))
    }

    /// Riferimenti SQL per le tabelle e colonne citate: tabella risolta, colonne citate, passi
    /// di join del percorso più breve fra le coppie di tabelle citate, dialetto e permesso di
    /// scrittura della connessione; note per tabelle inesistenti (con i nomi vicini) e coppie
    /// senza percorso.
    pub fn prompt_refs(&self, mentions: &[SqlMention], connection: &ConnectionHint) -> PromptSqlRefs {
        let graph = self.graph();
        let mut tables: Vec<PromptTable> = Vec::new();
        let mut ids: Vec<TableId> = Vec::new();
        let mut notes: Vec<PromptNote> = Vec::new();
        for m in mentions {
            let text = m.table.trim();
            if text.is_empty() {
                continue;
            }
            let (schema, name) = split_qualified(text);
            match self.find(schema.as_deref(), &name) {
                Some(t) => {
                    let key = t.id.key();
                    let cols = match_columns(&t.columns, &m.columns);
                    if let Some(pos) = ids.iter().position(|id| id.key() == key) {
                        let pt = &mut tables[pos];
                        for c in cols {
                            if !pt.columns.iter().any(|x| x.eq_ignore_ascii_case(&c)) {
                                pt.columns.push(c);
                            }
                        }
                    } else {
                        ids.push(t.id.clone());
                        tables.push(PromptTable { id: t.id.clone(), columns: cols });
                    }
                }
                None => {
                    if !notes.iter().any(|n| matches!(n, PromptNote::TableNotFound { table, .. } if table.eq_ignore_ascii_case(text))) {
                        notes.push(PromptNote::TableNotFound {
                            table: text.to_string(),
                            nearest: self.nearest(&name, 3),
                        });
                    }
                }
            }
        }
        let mut joins: Vec<JoinStep> = Vec::new();
        for i in 0..ids.len() {
            for j in (i + 1)..ids.len() {
                match graph.shortest_path(&ids[i], &ids[j]) {
                    Some(path) => {
                        for step in path {
                            if !joins.iter().any(|s| same_join(s, &step)) {
                                joins.push(step);
                            }
                        }
                    }
                    None => notes.push(PromptNote::NoPath { from: ids[i].clone(), to: ids[j].clone() }),
                }
            }
        }
        PromptSqlRefs {
            connection: *connection,
            default_schema: self.default_schema.clone(),
            tables,
            joins,
            notes,
        }
    }

    /// Come [`prompt_refs`](Self::prompt_refs) partendo direttamente dal testo del prompt.
    pub fn prompt_refs_from_text(&self, prompt: &str, connection: &ConnectionHint) -> PromptSqlRefs {
        self.prompt_refs(&self.mentions(prompt), connection)
    }
}

/// Una tabella o colonna citata nel prompt, prima della risoluzione nel catalogo.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SqlMention {
    pub table: String,
    pub columns: Vec<String>,
}

/// Riferimento risolto di una tabella citata: le colonne nominate nel prompt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PromptTable {
    pub id: TableId,
    /// Colonne citate nel prompt (vuoto se nessuna).
    pub columns: Vec<String>,
}

/// Una chiave esterna vista come unione fra due tabelle (per il percorso più breve).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JoinStep {
    pub from: TableId,
    pub from_columns: Vec<String>,
    pub to: TableId,
    pub to_columns: Vec<String>,
}

impl JoinStep {
    /// Condizione di join fra le due tabelle, orientata lungo il percorso: `clienti.id =
    /// ordini.cliente_id`; con più colonne unite da ` AND `.
    pub fn condition(&self, default_schema: &str) -> String {
        let a = self.from.label(default_schema);
        let b = self.to.label(default_schema);
        self.from_columns
            .iter()
            .zip(self.to_columns.iter())
            .map(|(x, y)| format!("{a}.{x} = {b}.{y}"))
            .collect::<Vec<_>>()
            .join(" AND ")
    }
}

fn same_join(a: &JoinStep, b: &JoinStep) -> bool {
    let cols = |x: &[String], y: &[String]| x.len() == y.len() && x.iter().zip(y).all(|(a, b)| a.eq_ignore_ascii_case(b));
    (a.from.key() == b.from.key() && a.to.key() == b.to.key() && cols(&a.from_columns, &b.from_columns) && cols(&a.to_columns, &b.to_columns))
        || (a.from.key() == b.to.key() && a.to.key() == b.from.key() && cols(&a.from_columns, &b.to_columns) && cols(&a.to_columns, &b.from_columns))
}

/// Grafo delle chiavi esterne fra tabelle, non orientato per la ricerca del percorso più breve.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ForeignKeyGraph {
    nodes: Vec<TableId>,
    edges: Vec<GraphEdge>,
    adj: Vec<Vec<Adj>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct GraphEdge {
    from: usize,
    to: usize,
    /// Coppie `(colonna della tabella che possiede la chiave, colonna a cui punta)`.
    pairs: Vec<(String, String)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Adj {
    to: usize,
    edge: usize,
    forward: bool,
}

impl ForeignKeyGraph {
    pub fn from_tables(tables: &[CatalogTable]) -> ForeignKeyGraph {
        let mut nodes: Vec<TableId> = Vec::new();
        let mut index: HashMap<(String, String), usize> = HashMap::new();
        let add = |id: &TableId, nodes: &mut Vec<TableId>, index: &mut HashMap<(String, String), usize>| -> usize {
            let k = id.key();
            if let Some(&i) = index.get(&k) {
                return i;
            }
            let i = nodes.len();
            nodes.push(id.clone());
            index.insert(k, i);
            i
        };
        for t in tables {
            add(&t.id, &mut nodes, &mut index);
        }
        let mut edges: Vec<GraphEdge> = Vec::new();
        for t in tables {
            let from = add(&t.id, &mut nodes, &mut index);
            for fk in &t.foreign_keys {
                if fk.ref_table.trim().is_empty() || fk.columns.is_empty() || fk.ref_columns.is_empty() {
                    continue;
                }
                let ref_schema = if fk.ref_schema.trim().is_empty() { t.id.schema.clone() } else { fk.ref_schema.clone() };
                let target = TableId::new(ref_schema, fk.ref_table.trim());
                let to = add(&target, &mut nodes, &mut index);
                let pairs: Vec<(String, String)> = fk
                    .columns
                    .iter()
                    .zip(fk.ref_columns.iter())
                    .map(|(a, b)| (a.clone(), b.clone()))
                    .collect();
                if !pairs.is_empty() && !edges.iter().any(|e| e.from == from && e.to == to && e.pairs == pairs) {
                    edges.push(GraphEdge { from, to, pairs });
                }
            }
        }
        let mut adj: Vec<Vec<Adj>> = vec![Vec::new(); nodes.len()];
        for (i, e) in edges.iter().enumerate() {
            adj[e.from].push(Adj { to: e.to, edge: i, forward: true });
            if e.from != e.to {
                adj[e.to].push(Adj { to: e.from, edge: i, forward: false });
            }
        }
        ForeignKeyGraph { nodes, edges, adj }
    }

    /// Tabelle del grafo (anche quelle raggiunte solo da una chiave esterna).
    pub fn tables(&self) -> &[TableId] {
        &self.nodes
    }

    fn index_of(&self, id: &TableId) -> Option<usize> {
        let k = id.key();
        self.nodes.iter().position(|n| n.key() == k)
    }

    /// Percorso più breve (in ampiezza) fra due tabelle seguendo le chiavi esterne anche al
    /// contrario; ogni passo dà la condizione di join orientata dalla prima alla seconda.
    /// `None` se non sono collegate; vuoto se sono la stessa tabella.
    pub fn shortest_path(&self, from: &TableId, to: &TableId) -> Option<Vec<JoinStep>> {
        let a = self.index_of(from)?;
        let b = self.index_of(to)?;
        if a == b {
            return Some(Vec::new());
        }
        let mut prev: Vec<Option<(usize, usize, bool)>> = vec![None; self.nodes.len()];
        let mut seen = vec![false; self.nodes.len()];
        let mut queue = VecDeque::from([a]);
        seen[a] = true;
        while let Some(u) = queue.pop_front() {
            for adj in &self.adj[u] {
                if seen[adj.to] {
                    continue;
                }
                seen[adj.to] = true;
                prev[adj.to] = Some((u, adj.edge, adj.forward));
                if adj.to == b {
                    queue.clear();
                    break;
                }
                queue.push_back(adj.to);
            }
        }
        if !seen[b] {
            return None;
        }
        let mut steps = Vec::new();
        let mut cur = b;
        while cur != a {
            let (p, ei, forward) = prev[cur]?;
            let e = &self.edges[ei];
            let (from_node, to_node, from_cols, to_cols) = if forward {
                (e.from, e.to, e.pairs.iter().map(|(f, _)| f.clone()).collect(), e.pairs.iter().map(|(_, t)| t.clone()).collect())
            } else {
                (e.to, e.from, e.pairs.iter().map(|(_, t)| t.clone()).collect(), e.pairs.iter().map(|(f, _)| f.clone()).collect())
            };
            steps.push(JoinStep {
                from: self.nodes[from_node].clone(),
                from_columns: from_cols,
                to: self.nodes[to_node].clone(),
                to_columns: to_cols,
            });
            cur = p;
        }
        steps.reverse();
        Some(steps)
    }
}

/// Dialetto e permesso di scrittura della connessione per i riferimenti del prompt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ConnectionHint {
    pub engine: Engine,
    pub read_only: bool,
    pub cli_writes: bool,
}

impl ConnectionHint {
    pub fn from_connection(c: &SqlConnection) -> ConnectionHint {
        ConnectionHint { engine: c.engine(), read_only: c.read_only, cli_writes: c.cli_writes }
    }

    /// Dialetto SQL del motore (es. `SQLite`, `PostgreSQL`).
    pub fn dialect(&self) -> &'static str {
        self.engine.profile().label
    }

    /// L'agente può modificare i dati. Da CLI e MCP decide solo `cli_writes`: `read_only` chiede
    /// conferma nell'app, non ferma l'agente.
    pub fn writes(&self) -> bool {
        self.cli_writes
    }

    pub fn permission(&self) -> &'static str {
        if self.cli_writes {
            "scrittura consentita"
        } else if self.read_only {
            "sola lettura"
        } else {
            "scrittura non consentita da CLI e MCP"
        }
    }
}

/// Una nota dei riferimenti del prompt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PromptNote {
    /// Tabella citata che non è nel catalogo, con le tabelle dal nome più vicino.
    TableNotFound { table: String, nearest: Vec<TableId> },
    /// Due tabelle citate non collegate da un percorso di chiavi esterne.
    NoPath { from: TableId, to: TableId },
}

impl PromptNote {
    pub fn text(&self, default_schema: &str) -> String {
        match self {
            PromptNote::TableNotFound { table, nearest } => {
                let mut s = format!("tabella non trovata: {table}");
                if !nearest.is_empty() {
                    let names: Vec<String> = nearest.iter().map(|t| t.label(default_schema)).collect();
                    s.push_str(&format!("; tabelle dal nome più vicino: {}", names.join(", ")));
                }
                s
            }
            PromptNote::NoPath { from, to } => {
                format!("non c'è un percorso fra le tabelle citate: {} e {}", from.label(default_schema), to.label(default_schema))
            }
        }
    }
}

/// Esito dei riferimenti SQL del prompt per una connessione.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PromptSqlRefs {
    pub connection: ConnectionHint,
    pub default_schema: String,
    pub tables: Vec<PromptTable>,
    pub joins: Vec<JoinStep>,
    pub notes: Vec<PromptNote>,
}

impl PromptSqlRefs {
    pub fn dialect(&self) -> &'static str {
        self.connection.dialect()
    }

    pub fn permission(&self) -> &'static str {
        self.connection.permission()
    }

    pub fn conditions(&self) -> Vec<String> {
        self.joins.iter().map(|j| j.condition(&self.default_schema)).collect()
    }

    pub fn note_texts(&self) -> Vec<String> {
        self.notes.iter().map(|n| n.text(&self.default_schema)).collect()
    }
}

const STOPWORDS: &[&str] = &[
    "il", "lo", "la", "i", "gli", "le", "un", "uno", "una", "di", "del", "dello", "della", "dei", "degli", "delle", "a", "al",
    "allo", "alla", "ai", "agli", "alle", "da", "dal", "dallo", "dalla", "dai", "dagli", "dalle", "in", "nel", "nello", "nella",
    "nei", "negli", "nelle", "su", "sul", "sullo", "sulla", "sui", "sugli", "sulle", "per", "con", "tra", "fra", "e", "ed", "o",
    "od", "che", "non", "esiste", "inesistente", "manca", "sono", "è", "the", "a", "an", "of", "to", "in", "on", "and", "or",
    // «una tabella nuova», «la tabella HTML»: non sono nomi.
    "nuova", "nuovo", "nuove", "temporanea", "vuota", "esistente", "chiamata", "html", "markdown", "new", "temporary", "temp",
    "empty", "called", "named", "with", "for", "that", "which", "where", "from", "is", "are", "or",
];

/// Parole comuni che in un prompt quasi mai nominano una tabella anche se ce n'è una con quel
/// nome: valgono solo se scritte come tabella (vedi [`TableCatalog::cited`]).
const COMMON_WORDS: &[&str] = &[
    "user", "users", "order", "orders", "file", "files", "log", "logs", "type", "types", "name", "names", "data", "dati",
    "value", "values", "key", "keys", "group", "groups", "table", "test", "tests", "error", "errors", "errore", "errori",
    "event", "events", "message", "messages", "code", "page", "item", "items", "list", "config", "settings", "status", "state",
    "date", "time", "text", "number", "session", "sessions", "task", "tasks", "project", "option", "options", "version",
    "path", "line", "lines", "link", "links", "check", "result", "results", "field", "row", "column", "role", "roles",
    "token", "tokens", "action", "change", "changes", "model", "view", "query", "index", "report", "job", "jobs", "nome",
    "tipo", "valore",
];

/// Parola del testo con i suoi byte.
fn words(text: &str) -> Vec<(usize, &str)> {
    let is_word = |c: char| c.is_alphanumeric() || matches!(c, '_' | '$' | '.');
    let mut out = Vec::new();
    let mut start = None;
    for (i, c) in text.char_indices().chain(std::iter::once((text.len(), ' '))) {
        match (is_word(c), start) {
            (true, None) => start = Some(i),
            (false, Some(s)) => {
                let raw = &text[s..i];
                let lead = raw.len() - raw.trim_start_matches('.').len();
                let word = raw.trim_matches('.');
                if !word.is_empty() {
                    out.push((s + lead, word));
                }
                start = None;
            }
            _ => {}
        }
    }
    out
}

/// Tabella citata nel testo, con i byte della parola che la nomina.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CitedTable {
    pub mention: SqlMention,
    pub span: std::ops::Range<usize>,
}

fn is_i_vowel(c: char) -> bool {
    matches!(c.to_ascii_lowercase(), 'a' | 'e' | 'i' | 'o' | 'u')
}

/// Parole del testo separando punteggiatura e virgolette; i punti interni restano (nomi
/// qualificati `schema.tabella`).
fn prompt_tokens(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '`' | '"' => {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
                let mut q = String::new();
                for n in chars.by_ref() {
                    if n == c {
                        break;
                    }
                    q.push(n);
                }
                let q = q.trim();
                if !q.is_empty() {
                    out.push(q.to_string());
                }
            }
            '[' => {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
                let mut q = String::new();
                let mut closed = false;
                while let Some(n) = chars.next() {
                    if n == ']' {
                        closed = true;
                        break;
                    }
                    q.push(n);
                }
                if closed && !q.trim().is_empty() {
                    out.push(q.trim().to_string());
                }
            }
            c if c.is_alphanumeric() || c == '_' || c == '$' || c == '.' => cur.push(c),
            _ => {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
            }
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out.into_iter()
        .map(|t| t.trim_matches('.').to_string())
        .filter(|t| !t.is_empty())
        .collect()
}

fn split_qualified(name: &str) -> (Option<String>, String) {
    let name = name.trim();
    match name.rsplit_once('.') {
        Some((s, t)) if !s.trim().is_empty() && !t.trim().is_empty() => (Some(unquote(s.trim())), unquote(t.trim())),
        _ => (None, unquote(name)),
    }
}

fn merge_mention(mentions: &mut Vec<SqlMention>, table: String, columns: Vec<String>) {
    if let Some(m) = mentions.iter_mut().find(|m| m.table.eq_ignore_ascii_case(&table)) {
        for c in columns {
            if !m.columns.iter().any(|x| x.eq_ignore_ascii_case(&c)) {
                m.columns.push(c);
            }
        }
    } else {
        mentions.push(SqlMention { table, columns });
    }
}

fn match_columns(columns: &[CatColumn], cited: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    for c in cited {
        let c = unquote(c.rsplit('.').next().unwrap_or(c).trim());
        if c.is_empty() {
            continue;
        }
        let canonical = if columns.is_empty() {
            Some(c)
        } else {
            columns.iter().find(|col| col.name.eq_ignore_ascii_case(&c)).map(|col| col.name.clone())
        };
        if let Some(col) = canonical
            && !out.iter().any(|x: &String| x.eq_ignore_ascii_case(&col))
        {
            out.push(col);
        }
    }
    out
}

/// Distanza di modifica (Levenshtein) fra due stringhe, senza distinguere maiuscole.
fn edit_distance(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.to_ascii_lowercase().chars().collect();
    let b: Vec<char> = b.to_ascii_lowercase().chars().collect();
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    let mut cur = vec![0; b.len() + 1];
    for (i, ca) in a.iter().enumerate() {
        cur[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let cost = usize::from(ca != cb);
            cur[j + 1] = (prev[j + 1] + 1).min(cur[j] + 1).min(prev[j] + cost);
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    prev[b.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(v: &[&[Option<&str>]]) -> Rows {
        v.iter().map(|r| r.iter().map(|c| c.map(str::to_string)).collect()).collect()
    }

    #[test]
    fn every_engine_has_filtered_queries() {
        for e in [Engine::Oracle, Engine::SqlServer, Engine::Postgres, Engine::MySql, Engine::Sqlite] {
            let qs = info_queries(e, "S'x", "T'y", "");
            assert!(qs.iter().any(|q| q.part == Part::Columns) && qs.iter().any(|q| q.part == Part::Triggers), "{e:?}");
            // Sempre filtrate per schema e tabella, con gli apici protetti.
            for q in &qs {
                assert!(q.sql.contains("T''y"), "{e:?}: {}", q.sql);
                assert!(q.sql.contains("S''x") || q.sql.contains("S'x\""), "{e:?}: {}", q.sql);
            }
        }
        assert!(info_queries(Engine::Generic, "s", "t", "").is_empty());
        // Oracle: viste `USER_` per lo schema dell'utente (senza filtro sul proprietario).
        let own = info_queries(Engine::Oracle, "APP", "T", "APP");
        assert!(own.iter().all(|q| !q.sql.contains("owner = 'APP'") && !q.sql.contains("all_tab_columns")));
        assert!(own[0].sql.contains("FROM user_tab_columns c"));
        let other = info_queries(Engine::Oracle, "HR", "T", "APP");
        assert!(other[0].sql.contains("all_tab_columns") && other[0].sql.contains("c.owner = 'HR'"));
        assert!(other[2].sql.contains("ic.index_owner = i.owner") && other[2].sql.contains("i.table_owner = 'HR'"));
        assert!(info_queries(Engine::SqlServer, "", "t", "")[0].sql.contains("SCHEMA_NAME()"));
        assert!(info_queries(Engine::Postgres, "", "t", "")[0].sql.contains("current_schema()"));
        assert!(info_queries(Engine::MySql, "", "t", "").iter().any(|q| q.part == Part::ExtraConstraints && q.sql.contains("DATABASE()")));
        assert!(info_queries(Engine::Sqlite, "", "t", "")[0].sql.contains("pragma_table_info('t', 'main')"));
    }

    #[test]
    fn rows_become_sections() {
        let cols = rows(&[
            &[Some("ID"), Some("NUMBER"), Some("N"), None, Some("Y"), Some("22"), Some("10"), Some("0"), Some("0")],
            &[Some("NOME"), Some("VARCHAR2"), Some("Y"), Some("'x'\n  "), None, Some("80"), None, None, Some("40")],
        ]);
        let cons = rows(&[
            &[Some("PK_T"), Some("P"), Some("ID"), None, None, None, None],
            &[Some("FK_A"), Some("R"), Some("A"), Some("HR"), Some("ALTRA"), Some("X"), None],
            &[Some("FK_A"), Some("R"), Some("B"), Some("HR"), Some("ALTRA"), Some("Y"), None],
            &[Some("SYS_C001"), Some("C"), Some("ID"), None, None, None, Some("\"ID\" IS NOT NULL")],
            &[Some("CK_N"), Some("C"), Some("NOME"), None, None, None, Some("(nome <> 'z')")],
            &[Some("UQ"), Some("U"), Some("NOME"), None, None, None, None],
        ]);
        let idx = rows(&[&[Some("IX"), Some("NONUNIQUE"), Some("A")], &[Some("IX"), Some("NONUNIQUE"), Some("B")], &[Some("PK_T"), Some("UNIQUE"), Some("ID")]]);
        let info = assemble(
            Engine::Oracle,
            "APP",
            "T",
            vec![(Part::Columns, Ok(cols)), (Part::Constraints, Ok(cons)), (Part::Indexes, Ok(idx)), (Part::Triggers, Err("ORA-00942".into()))],
        );
        let c = info.columns.as_ref().unwrap();
        assert_eq!(c[0], ColumnInfo { name: "ID".into(), type_name: "NUMBER(10)".into(), nullable: Some(false), default: None, pk: true });
        assert_eq!((c[1].type_name.as_str(), c[1].default.as_deref(), c[1].pk), ("VARCHAR2(40)", Some("'x'"), false));
        let k = info.constraints.as_ref().unwrap();
        assert_eq!(k.iter().map(|c| (c.kind, c.name.as_str())).collect::<Vec<_>>(), [(ConsKind::Primary, "PK_T"), (ConsKind::Foreign, "FK_A"), (ConsKind::Unique, "UQ"), (ConsKind::Check, "CK_N")]);
        assert_eq!((k[1].columns.clone(), k[1].ref_table.as_str(), k[1].ref_columns.clone()), (vec!["A".to_string(), "B".into()], "ALTRA", vec!["X".to_string(), "Y".into()]));
        assert_eq!(k[3].condition, "nome <> 'z'");
        let i = info.indexes.as_ref().unwrap();
        assert_eq!((i[0].name.as_str(), i[0].unique, i[0].columns.len(), i[1].unique), ("IX", false, 2, true));
        assert_eq!(info.triggers, Some(Err("ORA-00942".into())));
        // Una sezione che fallisce non toglie le altre; un vincolo in più che fallisce si ignora.
        let info = assemble(Engine::MySql, "", "t", vec![(Part::Columns, Err("negato".into())), (Part::Constraints, Ok(Vec::new())), (Part::ExtraConstraints, Err("manca".into()))]);
        assert_eq!((info.columns, info.constraints, info.triggers), (Err("negato".to_string()), Ok(Vec::new()), None));
    }

    #[test]
    fn checks_and_triggers_from_sqlite_text() {
        assert_eq!(check_condition("CHECK ((saldo >= 0))"), "saldo >= 0");
        assert_eq!(check_condition("([a]>(0)) AND ([b]<(1))"), "([a]>(0)) AND ([b]<(1))");
        assert_eq!(check_condition("checked = 1"), "checked = 1");
        let c = create_table_checks("CREATE TABLE t(a INT CHECK (a > 0), b TEXT, CONSTRAINT ck_b CHECK (length(b) < 10)) -- check(x)");
        assert_eq!(c.iter().map(|c| (c.name.as_str(), c.condition.as_str())).collect::<Vec<_>>(), [("", "a > 0"), ("ck_b", "length(b) < 10")]);
        assert_eq!(sqlite_trigger_timing("CREATE TRIGGER IF NOT EXISTS main.tr AFTER UPDATE OF a, b ON t BEGIN SELECT 1; END"), ("AFTER".into(), "UPDATE OF a, b".into()));
        assert_eq!(sqlite_trigger_timing("create trigger tr instead of insert on v begin end"), ("INSTEAD OF".into(), "INSERT".into()));
        assert_eq!(sqlite_trigger_timing("CREATE TRIGGER tr DELETE ON t BEGIN END"), ("BEFORE".into(), "DELETE".into()));
        let t = triggers_from(&rows(&[&[Some("tr"), None, None, None, Some("CREATE TRIGGER tr AFTER INSERT ON t BEGIN END")]]));
        assert_eq!(t[0], TriggerInfo { name: "tr".into(), timing: "AFTER".into(), event: "INSERT".into(), status: String::new() });
        assert_eq!((flag(Some(" yes ")), flag(Some("0")), flag(Some("boh")), flag(None)), (Some(true), Some(false), None, None));
    }

    #[test]
    fn popup_lines_are_aligned_and_link_foreign_keys() {
        let info = TableInfo {
            schema: "main".into(),
            table: "ordini".into(),
            columns: Ok(vec![
                ColumnInfo { name: "id".into(), type_name: "integer".into(), nullable: Some(false), default: None, pk: true },
                ColumnInfo { name: "cliente".into(), type_name: "int".into(), nullable: Some(true), default: Some("0".into()), pk: false },
            ]),
            constraints: Ok(vec![Constraint {
                name: "fk1".into(),
                kind: ConsKind::Foreign,
                columns: vec!["cliente".into()],
                ref_schema: "main".into(),
                ref_table: "clienti".into(),
                ref_columns: vec!["id".into()],
                condition: String::new(),
            }]),
            indexes: Err("negato\nseconda riga".into()),
            triggers: None,
        };
        let l = info_lines(&info);
        let texts: Vec<&str> = l.iter().map(|l| l.text.as_str()).collect();
        assert_eq!(texts[0], "Colonne (2)");
        assert_eq!(texts[1], "  PK    id      integer NOT NULL");
        assert_eq!(texts[2], "  FK    cliente int     NULL     DEFAULT 0");
        let fk = l.iter().find(|l| l.link.is_some()).unwrap();
        assert_eq!(fk.text, "  FOREIGN KEY fk1 (cliente) → clienti (id)");
        let (r, s, t) = fk.link.clone().unwrap();
        assert_eq!((&fk.text[r], s.as_str(), t.as_str()), ("clienti", "main", "clienti"));
        assert!(l.iter().filter(|l| l.kind == LineKind::Error).count() == 2);
        assert_eq!(l.last().unwrap().kind, LineKind::Note);
        // Nessuna colonna: la tabella non c'è.
        let none = TableInfo { columns: Ok(Vec::new()), constraints: Ok(Vec::new()), indexes: Ok(Vec::new()), triggers: Some(Ok(Vec::new())), ..info };
        let l = info_lines(&none);
        assert_eq!((l.len(), l[0].kind), (1, LineKind::Note));
    }

    fn fk(cols: &[&str], table: &str, ref_cols: &[&str]) -> ForeignKey {
        ForeignKey {
            columns: cols.iter().map(|s| s.to_string()).collect(),
            ref_schema: String::new(),
            ref_table: table.into(),
            ref_columns: ref_cols.iter().map(|s| s.to_string()).collect(),
        }
    }

    fn ct(schema: &str, name: &str, cols: &[&str], fks: Vec<ForeignKey>) -> CatalogTable {
        CatalogTable {
            id: TableId::new(schema, name),
            columns: cols.iter().map(|c| CatColumn { name: (*c).into(), type_name: "text".into() }).collect(),
            foreign_keys: fks,
        }
    }

    fn sample_catalog() -> TableCatalog {
        TableCatalog::new(
            "main",
            vec![
                ct("main", "clienti", &["id", "nome", "email", "citta"], vec![]),
                ct("main", "ordini", &["id", "cliente_id", "data", "totale"], vec![fk(&["cliente_id"], "clienti", &["id"])]),
                ct(
                    "main",
                    "righe_ordine",
                    &["id", "ordine_id", "prodotto_id", "quantita"],
                    vec![fk(&["ordine_id"], "ordini", &["id"]), fk(&["prodotto_id"], "prodotti", &["id"])],
                ),
                ct("main", "prodotti", &["id", "nome", "prezzo", "categoria"], vec![]),
                ct("main", "fattura", &["id", "cliente_id", "totale"], vec![fk(&["cliente_id"], "clienti", &["id"])]),
                ct("main", "note", &["id", "testo"], vec![]),
            ],
        )
    }

    fn sqlite_ro() -> ConnectionHint {
        let c = SqlConnection { engine: "sqlite".into(), read_only: true, ..Default::default() };
        ConnectionHint::from_connection(&c)
    }

    fn assert_no_path(refs: &PromptSqlRefs) {
        assert!(refs.notes.iter().any(|n| matches!(n, PromptNote::NoPath { .. })), "{:?}", refs.notes);
    }

    #[test]
    fn foreign_key_graph_finds_shortest_paths_in_both_directions() {
        let cat = sample_catalog();
        let g = cat.graph();
        let id = |n: &str| TableId::new("main", n);
        let path = g.shortest_path(&id("clienti"), &id("prodotti")).unwrap();
        let conds: Vec<String> = path.iter().map(|s| s.condition("main")).collect();
        assert_eq!(
            conds,
            [
                "clienti.id = ordini.cliente_id",
                "ordini.id = righe_ordine.ordine_id",
                "righe_ordine.prodotto_id = prodotti.id",
            ]
        );
        // Al contrario i passi si invertono ma restano join valide.
        let back = g.shortest_path(&id("prodotti"), &id("clienti")).unwrap();
        let back: Vec<String> = back.iter().map(|s| s.condition("main")).collect();
        assert_eq!(
            back,
            [
                "prodotti.id = righe_ordine.prodotto_id",
                "righe_ordine.ordine_id = ordini.id",
                "ordini.cliente_id = clienti.id",
            ]
        );
        assert_eq!(g.shortest_path(&id("clienti"), &id("clienti")), Some(Vec::new()));
        assert_eq!(g.shortest_path(&id("clienti"), &id("note")), None);
        assert_eq!(g.shortest_path(&id("clienti"), &TableId::new("main", "assente")), None);
        // Chiave esterna composta e schema diverso nel nome mostrato.
        let composite = TableCatalog::new(
            "app",
            vec![
                ct("hr", "a", &["p", "q"], vec![]),
                CatalogTable {
                    id: TableId::new("hr", "b"),
                    columns: vec![CatColumn { name: "x".into(), type_name: "int".into() }, CatColumn { name: "y".into(), type_name: "int".into() }],
                    foreign_keys: vec![ForeignKey {
                        columns: vec!["x".into(), "y".into()],
                        ref_schema: "hr".into(),
                        ref_table: "a".into(),
                        ref_columns: vec!["p".into(), "q".into()],
                    }],
                },
            ],
        );
        let p = composite.graph().shortest_path(&TableId::new("hr", "b"), &TableId::new("hr", "a")).unwrap();
        assert_eq!(p[0].condition("app"), "hr.b.x = hr.a.p AND hr.b.y = hr.a.q");
    }

    #[test]
    fn prompt_refs_case_i21_sqlite_read_only_with_path() {
        let refs = sample_catalog().prompt_refs_from_text(
            "quanti clienti hanno comprato il prodotto Caffè nel 2026?",
            &sqlite_ro(),
        );
        assert_eq!((refs.dialect(), refs.permission(), refs.connection.writes()), ("SQLite", "sola lettura", false));
        assert_eq!(refs.tables.iter().map(|t| t.id.table.as_str()).collect::<Vec<_>>(), ["clienti", "prodotti"]);
        assert_eq!(
            refs.conditions(),
            [
                "clienti.id = ordini.cliente_id",
                "ordini.id = righe_ordine.ordine_id",
                "righe_ordine.prodotto_id = prodotti.id",
            ]
        );
        assert!(refs.notes.is_empty());
    }

    #[test]
    fn prompt_refs_missing_table_notes_nearest_and_no_path() {
        let cat = sample_catalog();
        let refs = cat.prompt_refs_from_text("la tabella fatture non esiste", &sqlite_ro());
        assert_eq!(refs.tables.len(), 0);
        assert_eq!(refs.notes.len(), 1);
        match &refs.notes[0] {
            PromptNote::TableNotFound { table, nearest } => {
                assert_eq!(table, "fatture");
                assert!(nearest.iter().any(|t| t.table == "fattura"), "{nearest:?}");
            }
            n => panic!("nota inattesa: {n:?}"),
        }
        let text = refs.note_texts()[0].clone();
        assert!(text.contains("tabella non trovata") && text.contains("fattura"), "{text}");

        let refs = cat.prompt_refs_from_text("le tabelle clienti e note", &sqlite_ro());
        assert_eq!(refs.tables.iter().map(|t| t.id.table.as_str()).collect::<Vec<_>>(), ["clienti", "note"]);
        assert!(refs.joins.is_empty());
        assert_no_path(&refs);
        assert!(refs.note_texts()[0].contains("non c'è un percorso fra le tabelle citate"), "{:?}", refs.note_texts());

        // Una tabella assente non impedisce il percorso fra quelle trovate.
        let refs = cat.prompt_refs(
            &[
                SqlMention { table: "clienti".into(), columns: vec![] },
                SqlMention { table: "fatture".into(), columns: vec![] },
                SqlMention { table: "prodotti".into(), columns: vec![] },
            ],
            &sqlite_ro(),
        );
        assert_eq!(refs.conditions().len(), 3);
        assert_eq!(refs.notes.len(), 1);
        assert!(matches!(&refs.notes[0], PromptNote::TableNotFound { table, .. } if table == "fatture"));
    }

    #[test]
    fn prompt_refs_cited_columns_and_connection_permissions() {
        let cat = sample_catalog();
        let refs = cat.prompt_refs_from_text("il prodotto Caffè dei clienti con email, main.clienti.citta", &sqlite_ro());
        let clienti = refs.tables.iter().find(|t| t.id.table == "clienti").unwrap();
        let prodotti = refs.tables.iter().find(|t| t.id.table == "prodotti").unwrap();
        assert_eq!(clienti.columns, ["email", "citta"]);
        assert_eq!(prodotti.columns, Vec::<String>::new());
        // Colonne inesistenti o non citate non si inventano.
        let refs = cat.prompt_refs(
            &[SqlMention { table: "clienti".into(), columns: vec!["EMAIL".into(), "boh".into()] }],
            &sqlite_ro(),
        );
        assert_eq!(refs.tables[0].columns, ["email"]);

        let mut c = SqlConnection { engine: "postgres".into(), read_only: false, cli_writes: false, ..Default::default() };
        let hint = ConnectionHint::from_connection(&c);
        assert_eq!((hint.dialect(), hint.permission(), hint.writes()), ("PostgreSQL", "scrittura non consentita da CLI e MCP", false));
        c.cli_writes = true;
        let hint = ConnectionHint::from_connection(&c);
        assert_eq!((hint.dialect(), hint.permission(), hint.writes()), ("PostgreSQL", "scrittura consentita", true));
        c.read_only = true;
        let hint = ConnectionHint::from_connection(&c);
        // `read_only` con le modifiche consentite dalla CLI: l'agente può scrivere.
        assert_eq!((hint.permission(), hint.writes()), ("scrittura consentita", true));
        c.cli_writes = false;
        let hint = ConnectionHint::from_connection(&c);
        assert_eq!((hint.permission(), hint.writes()), ("sola lettura", false));
        assert_eq!(ConnectionHint::from_connection(&SqlConnection { engine: "sqlserver".into(), read_only: true, ..Default::default() }).dialect(), "SQL Server");
        assert_eq!(ConnectionHint::from_connection(&SqlConnection { engine: "oracle".into(), read_only: true, ..Default::default() }).dialect(), "Oracle");
    }

    #[test]
    fn table_catalog_from_sql_catalog_uses_columns_and_table_infos() {
        use crate::entity::sql_catalog::{Answer, Branch, Catalog, Obj, ObjKind, Page, Schemas};
        let sample = sample_catalog();
        let mut catalog = Catalog::new(Schemas { names: vec!["main".into()], default: "main".into(), engine: Engine::Sqlite });
        let b = Branch::first("main", ObjKind::Table, "");
        catalog.set_loading(&b);
        catalog.apply(&b, Answer::Page(Page { rows: sample.tables.iter().map(|t| Obj::new(t.id.table.clone(), ObjKind::Table)).collect(), more: false }));
        for t in &sample.tables {
            catalog.set_columns("main", &t.id.table, t.columns.iter().map(|c| (c.name.clone(), c.type_name.clone())).collect());
        }
        let infos: Vec<TableInfo> = sample
            .tables
            .iter()
            .map(|t| TableInfo {
                schema: t.id.schema.clone(),
                table: t.id.table.clone(),
                columns: Ok(t.columns.iter().map(|c| ColumnInfo { name: c.name.clone(), type_name: c.type_name.clone(), nullable: None, default: None, pk: false }).collect()),
                constraints: Ok(t
                    .foreign_keys
                    .iter()
                    .map(|f| Constraint {
                        name: String::new(),
                        kind: ConsKind::Foreign,
                        columns: f.columns.clone(),
                        ref_schema: f.ref_schema.clone(),
                        ref_table: f.ref_table.clone(),
                        ref_columns: f.ref_columns.clone(),
                        condition: String::new(),
                    })
                    .collect()),
                indexes: Ok(Vec::new()),
                triggers: None,
            })
            .collect();
        let built = TableCatalog::from_catalog(&catalog, &infos);
        assert_eq!(built.find(None, "CLIENTI").map(|t| t.id.table.as_str()), Some("clienti"));
        assert_eq!(built.tables.len(), sample.tables.len());
        let refs = built.prompt_refs_from_text("il prodotto dei clienti", &sqlite_ro());
        assert_eq!(refs.conditions().len(), 3);
        assert!(refs.notes.is_empty());
        // Senza strutture le tabelle restano ma non hanno percorsi: nota.
        let bare = TableCatalog::from_catalog(&catalog, &[]);
        let refs = bare.prompt_refs_from_text("il prodotto dei clienti", &sqlite_ro());
        assert_eq!(refs.tables.len(), 2);
        assert_no_path(&refs);
    }

    #[test]
    fn cited_tables_carry_the_position_of_the_word() {
        let c = sample_catalog();
        let text = "quanti clienti hanno comprato il prodotto Caffè?";
        let got: Vec<&str> = c.cited(text).iter().map(|t| &text[t.span.clone()]).collect();
        assert_eq!(got, ["clienti", "prodotto"]);
    }

    #[test]
    fn common_words_need_to_be_written_as_tables() {
        let c = TableCatalog::new(
            "main",
            vec![ct("main", "user", &["id", "email"], vec![]), ct("main", "file", &["id"], vec![]), ct("main", "clienti", &["id"], vec![])],
        );
        assert!(c.cited("leggi il file e avvisa lo user").is_empty());
        for text in ["la tabella user", "the user table", "`user`", "SELECT * FROM user", "main.user", "user.email"] {
            assert_eq!(c.cited(text).len(), 1, "{text}");
        }
        let got = c.cited("i clienti nel file");
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].mention.table, "main.clienti");
        assert!(c.cited("crea una tabella nuova").is_empty());
    }

    #[test]
    fn nearest_uses_edit_distance_with_cutoff_and_limit() {
        let cat = sample_catalog();
        let nearest = cat.nearest("prodott", 3);
        assert_eq!(nearest.iter().map(|t| t.table.as_str()).collect::<Vec<_>>(), ["prodotti"]);
        let nearest = cat.nearest("fatture", 3);
        assert_eq!(nearest.iter().map(|t| t.table.as_str()).collect::<Vec<_>>(), ["fattura"]);
        assert!(cat.nearest("zzzzzzzz", 3).is_empty());
        assert_eq!(cat.nearest("", 3), Vec::<TableId>::new());
        assert!(cat.nearest("clienti", 0).is_empty());
    }
}
