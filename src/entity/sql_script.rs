//! Script SQL eseguito fuori dall'app (CLI `spritzer-sql`, server MCP): istruzioni con la loro
//! posizione nel testo, controllo delle istruzioni che modificano prima di eseguire, posizione di
//! un errore nello script.
//!
//! La divisione è quella dell'editor ([`split`]); il controllo delle modifiche parte da
//! [`modifies_data`] (quello della conferma nell'app) e aggiunge i verbi che fuori dall'app, senza
//! nessuno che confermi, vanno trattati come modifiche anche se l'app non li chiede.

// Usato da src/boundary/system/sql_exec.rs, che per ora usano solo i test (`spritzer-sql` arriva dopo).
#![allow(dead_code)]

use crate::entity::sql::{Script, TokKind, lex, modifies_data, split};
use crate::entity::sql_view::{error_location, line_col_of};

/// Posizione nel testo dello script: riga e colonna da 1, colonna in caratteri.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Position {
    pub line: usize,
    pub column: usize,
}

/// Posizione del byte `off` di `text`.
pub fn position(text: &str, off: usize) -> Position {
    let (line, col) = line_col_of(text, off);
    Position { line: line + 1, column: col + 1 }
}

/// Un'istruzione dello script: testo da mandare al driver e dove comincia.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScriptStatement {
    pub sql: String,
    /// Byte di `text` dove comincia l'istruzione.
    pub offset: usize,
    pub position: Position,
}

/// Istruzioni di `text` divise come fa l'editor con «Esegui tutto».
pub fn statements(text: &str, script: Script) -> Vec<ScriptStatement> {
    split(text, script)
        .iter()
        .map(|s| ScriptStatement { sql: s.sql(text).into_owned(), offset: s.range.start, position: position(text, s.range.start) })
        .collect()
}

/// Posizione di un errore del driver nell'istruzione `stmt` dello script `text`: quella indicata dal
/// messaggio (riga e colonna, posizione, testo citato), altrimenti l'inizio dell'istruzione.
pub fn error_position(text: &str, stmt: &ScriptStatement, message: &str) -> Position {
    let at = error_location(message, &stmt.sql).map_or(0, |r| r.start);
    // `sql` può avere un `;` in più alla fine (blocchi): oltre, si resta nell'istruzione.
    let off = (stmt.offset + at).min(text.len());
    position(text, if text.is_char_boundary(off) { off } else { stmt.offset })
}

/// Verbi che fuori dall'app contano come modifiche oltre a quelli di [`modifies_data`]:
/// commenti sugli oggetti, manutenzione (statistiche, indici, spazio), blocchi espliciti, carico e
/// scarico di file, database collegati, viste materializzate, comandi di Oracle che toccano lo
/// schema o il cestino.
const MORE_WRITE_WORDS: &[&str] = &[
    "comment", "vacuum", "reindex", "cluster", "analyze", "analyse", "optimize", "lock", "copy", "load", "unload", "import",
    "attach", "detach", "refresh", "undrop", "restore", "purge", "flashback", "audit", "noaudit", "put", "remove", "checkpoint",
];

/// Verbi che dentro `EXPLAIN` fanno eseguire davvero l'istruzione (`EXPLAIN ANALYZE INSERT …`).
const EXPLAIN_WRITES: &[&str] = &["insert", "update", "delete", "merge", "create", "drop", "alter", "truncate"];

/// `PRAGMA` di SQLite che leggono soltanto anche con un argomento.
const READ_PRAGMAS: &[&str] = &[
    "table_info", "table_xinfo", "table_list", "index_list", "index_info", "index_xinfo", "foreign_key_list", "foreign_key_check",
    "integrity_check", "quick_check", "database_list", "collation_list", "function_list", "module_list", "pragma_list", "compile_options",
];

/// L'istruzione può modificare dati, schema o stato del database? Più prudente di
/// [`modifies_data`]: in più i verbi di [`MORE_WRITE_WORDS`], `EXPLAIN ANALYZE` di
/// un'istruzione che modifica, `PRAGMA` con un valore (tranne quelli che leggono) e
/// `SELECT … FOR UPDATE` (blocca righe).
pub fn writes(sql: &str) -> bool {
    if modifies_data(sql) {
        return true;
    }
    let toks: Vec<_> = lex(sql, false).into_iter().filter(|t| t.kind != TokKind::Comment).collect();
    let words: Vec<String> = toks.iter().filter(|t| t.kind == TokKind::Word).map(|t| sql[t.range.clone()].to_ascii_lowercase()).collect();
    let Some(verb) = words.first() else { return false };
    if MORE_WRITE_WORDS.contains(&verb.as_str()) {
        return true;
    }
    match verb.as_str() {
        "explain" => words.iter().any(|w| EXPLAIN_WRITES.contains(&w.as_str())),
        "pragma" => {
            // `PRAGMA [schema.]nome [= valore | (valore)]`: con un valore cambia un'impostazione.
            let name = words.get(1..).and_then(|w| w.iter().find(|w| !matches!(w.as_str(), "main" | "temp"))).map(String::as_str).unwrap_or("");
            let has_value = toks.iter().any(|t| t.kind == TokKind::Punct && matches!(&sql[t.range.clone()], "=" | "("));
            has_value && !READ_PRAGMAS.contains(&name)
        }
        "select" | "with" => words.windows(2).any(|w| w[0] == "for" && w[1] == "update"),
        _ => false,
    }
}

/// Prima istruzione che modifica ([`writes`]), se c'è.
pub fn first_write(stmts: &[ScriptStatement]) -> Option<usize> {
    stmts.iter().position(|s| writes(&s.sql))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn statements_with_positions() {
        let text = "select 1;\n-- commento\n  select 'a;b'\n  from t;\n\nupdate t set x = 1";
        let s = statements(text, Script::Plain);
        assert_eq!(s.iter().map(|s| s.sql.as_str()).collect::<Vec<_>>(), ["select 1", "select 'a;b'\n  from t", "update t set x = 1"]);
        assert_eq!(s.iter().map(|s| (s.position.line, s.position.column)).collect::<Vec<_>>(), [(1, 1), (3, 3), (6, 1)]);
        assert_eq!(first_write(&s), Some(2));
        assert_eq!(first_write(&s[..2]), None);
        // Righe GO di SQL Server e blocchi PL/SQL come nell'editor.
        assert_eq!(statements("select 1\nGO\nselect 2", Script::TSql).len(), 2);
        let plsql = statements("begin\n  null;\nend;\n/\nselect 1 from dual", Script::Oracle);
        assert_eq!(plsql.len(), 2);
        assert!(plsql[0].sql.ends_with(';'));
    }

    #[test]
    fn error_positions_in_the_script() {
        let text = "select 1;\nselect *\nfrom tabella_che_manca";
        let s = statements(text, Script::Plain);
        // SQLite: «no such table: tabella_che_manca» non dice dove; il nome si cerca nell'istruzione.
        assert_eq!(error_position(text, &s[1], "no such table: tabella_che_manca"), Position { line: 3, column: 6 });
        // Nessun indizio: l'inizio dell'istruzione.
        assert_eq!(error_position(text, &s[1], "errore"), Position { line: 2, column: 1 });
        assert_eq!(position("àb\ncd", 3), Position { line: 1, column: 3 });
    }

    /// Le istruzioni che anche l'app considera modifiche (conferma sulle connessioni in sola lettura).
    #[test]
    fn modifies_data_verbs() {
        for s in [
            "INSERT INTO t VALUES (1)",
            "update t set a = 1",
            "DELETE FROM t",
            "MERGE INTO t USING s ON 1=1 WHEN MATCHED THEN DELETE",
            "create table x(a int)",
            "drop view v",
            "alter table t add c int",
            "truncate table t",
            "grant select on t to u",
            "with x as (select 1) update t set a = 1",
            "select a into nuova from t",
            "call p()",
            "exec p",
            "declare x int; begin null; end;",
        ] {
            assert!(modifies_data(s), "{s}");
            assert!(writes(s), "{s}");
        }
        for s in ["select 1", "with x as (select 1) select * from x", "values (1)", "show tables", "describe t"] {
            assert!(!modifies_data(s), "{s}");
        }
    }

    #[test]
    fn writes_is_stricter_than_the_app() {
        for s in [
            "COMMENT ON TABLE t IS 'x'",
            "vacuum",
            "analyze t",
            "explain analyze delete from t",
            "lock table t in exclusive mode",
            "copy t from '/tmp/x.csv'",
            "attach database 'x.db' as x",
            "refresh materialized view mv",
            "pragma journal_mode = wal",
            "pragma main.user_version(3)",
            "select * from t for update",
            "-- nota\nPURGE RECYCLEBIN",
        ] {
            assert!(!modifies_data(s), "{s}");
            assert!(writes(s), "{s}");
        }
        for s in [
            "select * from t",
            "explain select * from t",
            "explain query plan select 1",
            "pragma table_info(t)",
            "pragma user_version",
            "select 'for update' from t",
            "select \"lock\" from t",
            "set nocount on",
            "use db",
            "",
            "-- solo un commento",
        ] {
            assert!(!writes(s), "{s}");
        }
    }
}
