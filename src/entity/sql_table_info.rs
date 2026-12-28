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
use crate::entity::sql::{Engine, TokKind, lex};
use crate::entity::sql_catalog::quote_ident;
use crate::entity::sql_oracle::column_type;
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
}
