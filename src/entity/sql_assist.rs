//! Aiuti alla scrittura SQL per il completamento (voci in src/entity/sql_catalog.rs [`suggest`],
//! lista e suggerimento in linea in src/boundary/ui/explorer/sql_complete.rs): parole chiave e
//! funzioni per dialetto, punto della query prima del cursore ([`Clause`]), confronto sulle parti
//! dei nomi (`ordcli` → `ORDINI_CLIENTI`), testo «fantasma» dopo il cursore, nomi già usati nel file.
//!
//! Costi: liste statiche e lavoro in memoria, una volta per tasto (mai al disegno); per le parole
//! che non corrispondono nessuna allocazione.
//!
//! [`suggest`]: crate::entity::sql_catalog::suggest

use crate::entity::sql::{Engine, TokKind, lex};
use crate::entity::sql_catalog::unquote;
use std::collections::HashSet;
use std::ops::Range;

// ---------- parole chiave e funzioni ----------

/// Che cosa è una parola delle liste.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WordKind {
    /// Comando che apre un'istruzione (`SELECT`, `INSERT INTO`, …).
    Statement,
    Keyword,
    /// Funzione: si inserisce con le parentesi e il cursore dentro.
    Function,
}

/// Comandi comuni a tutti i dialetti.
const STATEMENTS: &[&str] = &[
    "SELECT", "INSERT INTO", "UPDATE", "DELETE FROM", "WITH", "CREATE TABLE", "CREATE VIEW", "CREATE INDEX", "CREATE", "ALTER TABLE",
    "ALTER", "DROP TABLE", "DROP", "TRUNCATE TABLE", "GRANT", "REVOKE", "COMMIT", "ROLLBACK",
];

/// Parole chiave comuni (ANSI), anche di più parole.
const KEYWORDS: &[&str] = &[
    "FROM", "WHERE", "JOIN", "INNER JOIN", "LEFT JOIN", "LEFT OUTER JOIN", "RIGHT JOIN", "FULL OUTER JOIN", "CROSS JOIN", "ON", "AND",
    "OR", "NOT", "IN", "NOT IN", "EXISTS", "NOT EXISTS", "BETWEEN", "LIKE", "NOT LIKE", "IS NULL", "IS NOT NULL", "NULL", "AS",
    "DISTINCT", "GROUP BY", "ORDER BY", "HAVING", "UNION", "UNION ALL", "INTERSECT", "EXCEPT", "CASE", "WHEN", "THEN", "ELSE", "END",
    "ASC", "DESC", "VALUES", "SET", "INTO", "ALL", "ANY", "PRIMARY KEY", "FOREIGN KEY", "REFERENCES", "DEFAULT", "UNIQUE", "CHECK",
    "CONSTRAINT", "CURRENT_DATE", "CURRENT_TIMESTAMP", "OVER", "PARTITION BY", "USING", "TABLE", "VIEW", "INDEX", "NULLS FIRST",
    "NULLS LAST",
];

/// Funzioni comuni.
const FUNCTIONS: &[&str] = &[
    "COUNT", "SUM", "AVG", "MIN", "MAX", "COALESCE", "NULLIF", "UPPER", "LOWER", "TRIM", "LTRIM", "RTRIM", "ROUND", "ABS", "FLOOR",
    "REPLACE", "CAST", "ROW_NUMBER", "RANK", "DENSE_RANK", "LAG", "LEAD",
];

/// Parole in più del dialetto: (comandi, parole chiave, funzioni).
fn dialect(e: Engine) -> (&'static [&'static str], &'static [&'static str], &'static [&'static str]) {
    match e {
        Engine::Oracle => (
            &["CREATE OR REPLACE", "DECLARE", "BEGIN", "EXPLAIN PLAN FOR", "MERGE INTO", "EXECUTE"],
            &["DUAL", "ROWNUM", "ROWID", "SYSDATE", "SYSTIMESTAMP", "MINUS", "CONNECT BY", "START WITH", "PRIOR", "LEVEL", "FETCH FIRST", "ROWS ONLY", "OFFSET"],
            &[
                "NVL", "NVL2", "DECODE", "TO_DATE", "TO_CHAR", "TO_NUMBER", "TO_TIMESTAMP", "TRUNC", "SUBSTR", "INSTR", "LENGTH", "ADD_MONTHS",
                "MONTHS_BETWEEN", "LAST_DAY", "LISTAGG", "REGEXP_LIKE", "REGEXP_SUBSTR", "REGEXP_REPLACE", "CEIL", "MOD", "LPAD", "RPAD",
                "EXTRACT", "GREATEST", "LEAST",
            ],
        ),
        Engine::SqlServer => (
            &["DECLARE", "BEGIN TRANSACTION", "EXEC", "USE", "MERGE INTO", "PRINT"],
            &["TOP", "NOLOCK", "CROSS APPLY", "OUTER APPLY", "OFFSET", "FETCH NEXT", "ROWS ONLY", "IDENTITY", "OUTPUT"],
            &[
                "ISNULL", "GETDATE", "GETUTCDATE", "SYSDATETIME", "DATEADD", "DATEDIFF", "DATEPART", "DATENAME", "CONVERT", "TRY_CAST",
                "TRY_CONVERT", "LEN", "CHARINDEX", "SUBSTRING", "LEFT", "RIGHT", "IIF", "FORMAT", "STRING_AGG", "CONCAT", "NEWID", "CEILING",
                "SCOPE_IDENTITY", "EOMONTH",
            ],
        ),
        Engine::Postgres => (
            &["CREATE OR REPLACE", "EXPLAIN ANALYZE", "EXPLAIN", "VACUUM", "MERGE INTO", "BEGIN", "SHOW"],
            &["ILIKE", "LIMIT", "OFFSET", "RETURNING", "ON CONFLICT", "DO NOTHING", "SERIAL", "FETCH FIRST", "LATERAL"],
            &[
                "NOW", "DATE_TRUNC", "DATE_PART", "TO_CHAR", "TO_DATE", "TO_TIMESTAMP", "TO_NUMBER", "EXTRACT", "AGE", "STRING_AGG",
                "ARRAY_AGG", "LENGTH", "SUBSTRING", "POSITION", "CONCAT", "GREATEST", "LEAST", "GENERATE_SERIES", "CEIL", "REGEXP_REPLACE",
                "SPLIT_PART", "LPAD", "RPAD",
            ],
        ),
        Engine::MySql => (
            &["SHOW TABLES", "SHOW", "DESCRIBE", "USE", "REPLACE INTO", "EXPLAIN", "START TRANSACTION"],
            &["LIMIT", "OFFSET", "AUTO_INCREMENT", "ON DUPLICATE KEY UPDATE", "REGEXP", "STRAIGHT_JOIN"],
            &[
                "IFNULL", "IF", "NOW", "CURDATE", "DATE_FORMAT", "STR_TO_DATE", "DATE_ADD", "DATE_SUB", "DATEDIFF", "CONCAT", "CONCAT_WS",
                "GROUP_CONCAT", "LENGTH", "SUBSTRING", "LOCATE", "CEIL", "LAST_INSERT_ID", "LPAD", "RPAD", "GREATEST", "LEAST",
            ],
        ),
        Engine::Sqlite => (
            &["PRAGMA", "VACUUM", "ATTACH DATABASE", "EXPLAIN QUERY PLAN", "REPLACE INTO", "BEGIN TRANSACTION"],
            &["LIMIT", "OFFSET", "AUTOINCREMENT", "GLOB", "WITHOUT ROWID", "ROWID", "RETURNING", "ON CONFLICT"],
            &[
                "IFNULL", "IIF", "DATE", "TIME", "DATETIME", "STRFTIME", "JULIANDAY", "LENGTH", "SUBSTR", "INSTR", "GROUP_CONCAT", "PRINTF",
                "TYPEOF", "LAST_INSERT_ROWID", "RANDOM", "CHANGES",
            ],
        ),
        Engine::Snowflake => (
            &["CREATE OR REPLACE", "MERGE INTO", "SHOW", "DESCRIBE", "USE"],
            &["LIMIT", "OFFSET", "QUALIFY", "ILIKE", "SAMPLE"],
            &["NVL", "NVL2", "IFF", "DECODE", "DATEADD", "DATEDIFF", "DATE_TRUNC", "TO_DATE", "TO_CHAR", "TO_NUMBER", "LISTAGG", "ARRAY_AGG", "LENGTH", "SUBSTR", "CONCAT", "SPLIT_PART"],
        ),
        Engine::Databricks => (
            &["CREATE OR REPLACE", "MERGE INTO", "SHOW", "DESCRIBE", "USE", "OPTIMIZE"],
            &["LIMIT", "OFFSET", "QUALIFY", "ILIKE", "LATERAL VIEW"],
            &["NVL", "IFNULL", "DATE_ADD", "DATEDIFF", "DATE_TRUNC", "DATE_FORMAT", "TO_DATE", "CONCAT", "CONCAT_WS", "COLLECT_LIST", "COLLECT_SET", "SIZE", "EXPLODE", "SUBSTRING", "LENGTH"],
        ),
        Engine::Generic => (&[], &["LIMIT", "OFFSET", "FETCH FIRST"], &["SUBSTRING", "LENGTH", "CONCAT", "EXTRACT"]),
    }
}

/// Parole chiave, comandi e funzioni del dialetto `e` (prima quelle comuni), in maiuscolo.
pub fn words(e: Engine) -> impl Iterator<Item = (&'static str, WordKind)> {
    let (s, k, f) = dialect(e);
    let tag = |v: &'static [&'static str], kind: WordKind| v.iter().map(move |w| (*w, kind));
    tag(STATEMENTS, WordKind::Statement)
        .chain(tag(s, WordKind::Statement))
        .chain(tag(KEYWORDS, WordKind::Keyword))
        .chain(tag(k, WordKind::Keyword))
        .chain(tag(FUNCTIONS, WordKind::Function))
        .chain(tag(f, WordKind::Function))
}

/// `word` nel caso di ciò che sta scrivendo l'utente: tutto minuscolo se `typed` ha solo
/// minuscole, altrimenti maiuscolo.
pub fn case_like(typed: &str, word: &str) -> String {
    let lower = typed.chars().any(char::is_lowercase) && !typed.chars().any(char::is_uppercase);
    if lower { word.to_lowercase() } else { word.to_uppercase() }
}

// ---------- punto della query ----------

/// Punto dell'istruzione in cui si scrive: decide quali voci vengono prima.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Clause {
    /// Sconosciuto: colonne, tabelle, schemi, poi funzioni e parole chiave.
    #[default]
    Any,
    /// Inizio dell'istruzione: i comandi.
    Start,
    /// Dopo FROM/JOIN/INTO/UPDATE/TABLE (o una virgola del FROM): tabelle e schemi.
    Table,
    /// Dopo SELECT/WHERE/ON/AND/OR/BY/HAVING/SET… o un operatore: colonne e funzioni.
    Expr,
    /// Dopo un nome o un valore, o una parola che ne vuole un'altra (GROUP, LEFT, INSERT…):
    /// parole chiave.
    Keyword,
}

/// Parole dopo cui viene il nome di una tabella.
const TO_TABLE: &[&str] = &["from", "join", "into", "update", "table"];
/// Parole dopo cui viene un'espressione (colonne, funzioni, valori).
const TO_EXPR: &[&str] = &[
    "select", "where", "on", "and", "or", "by", "having", "set", "when", "then", "else", "case", "not", "distinct", "values",
    "returning", "in", "like", "ilike", "between",
];
/// Parole che ne vogliono un'altra (`GROUP` → `BY`, `LEFT` → `JOIN`, `INSERT` → `INTO`).
const TO_KEYWORD: &[&str] = &[
    "insert", "delete", "create", "alter", "drop", "truncate", "merge", "group", "order", "partition", "left", "right", "inner",
    "outer", "full", "cross", "natural", "union", "intersect", "except", "minus", "with", "is", "as",
];

fn among(list: &[&str], w: &str) -> bool {
    list.iter().any(|k| k.eq_ignore_ascii_case(w))
}

/// Punto della query alla fine di `before` (il testo dell'istruzione fino alla parola che si sta
/// scrivendo, esclusa): commenti e stringhe non contano, le parentesi aprono un livello (una
/// sottoquery o una lista di valori o colonne).
pub fn clause_at(before: &str) -> Clause {
    #[derive(Clone, Copy)]
    struct Level {
        base: Clause,
        wants_kw: bool,
    }
    let start = Level { base: Clause::Start, wants_kw: false };
    let mut stack = vec![start];
    let mut operand = false;
    for t in lex(before, false) {
        let text = &before[t.range.clone()];
        let top = stack.last_mut().expect("mai vuota");
        match t.kind {
            TokKind::Comment => continue,
            TokKind::Semi | TokKind::Go => {
                stack = vec![start];
                operand = false;
                continue;
            }
            TokKind::Word if among(TO_TABLE, text) => *top = Level { base: Clause::Table, wants_kw: false },
            TokKind::Word if among(TO_EXPR, text) => *top = Level { base: Clause::Expr, wants_kw: false },
            TokKind::Word if among(TO_KEYWORD, text) => top.wants_kw = true,
            TokKind::Word | TokKind::Quoted | TokKind::Str | TokKind::Number => {
                operand = true;
                continue;
            }
            TokKind::Punct => match text {
                "(" => stack.push(Level { base: Clause::Expr, wants_kw: false }),
                ")" => {
                    if stack.len() > 1 {
                        stack.pop();
                    }
                    operand = true;
                    continue;
                }
                "," => top.wants_kw = false,
                // `SELECT *`, `t.*`: un valore; `a * b`: un operatore.
                "*" if !operand => {
                    operand = true;
                    continue;
                }
                _ => {}
            },
        }
        operand = false;
    }
    let top = stack.last().expect("mai vuota");
    match top.base {
        _ if top.wants_kw => Clause::Keyword,
        _ if operand => Clause::Keyword,
        b => b,
    }
}

// ---------- confronto dei nomi ----------

/// Confronto di un nome con ciò che si sta scrivendo ([`Matcher::rank`]).
pub struct Matcher {
    /// Scritto, in minuscolo ASCII.
    typed: Vec<u8>,
    /// Le sole lettere e cifre, per il confronto sulle parti.
    alnum: Vec<u8>,
    /// Confronto sulle parti attivo (almeno due caratteri scritti).
    approx: bool,
}

/// Inizio di una parte del nome: dopo un separatore (`_`, `$`, spazio, `.`), una minuscola seguita
/// da una maiuscola (`ordiniClienti`), l'inizio di un numero.
fn part_start(n: &[u8], j: usize) -> bool {
    let c = n[j];
    if !c.is_ascii_alphanumeric() {
        return false;
    }
    if j == 0 {
        return true;
    }
    let b = n[j - 1];
    (b < 0x80 && !b.is_ascii_alphanumeric()) || (b.is_ascii_lowercase() && c.is_ascii_uppercase()) || (c.is_ascii_digit() && !b.is_ascii_digit())
}

/// `p` (minuscolo) si ottiene prendendo l'inizio di alcune parti di `n`, in ordine, dalla parte che
/// inizia a `from` in poi. `budget` limita i tentativi (nomi patologici).
fn humps(p: &[u8], n: &[u8], from: usize, budget: &mut u32) -> bool {
    if p.is_empty() {
        return true;
    }
    for j in from..n.len() {
        if !part_start(n, j) {
            continue;
        }
        let mut k = 0;
        while k < p.len() && j + k < n.len() && (k == 0 || !part_start(n, j + k)) && n[j + k].to_ascii_lowercase() == p[k] {
            k += 1;
        }
        for m in (1..=k).rev() {
            if *budget == 0 {
                return false;
            }
            *budget -= 1;
            if humps(&p[m..], n, j + m, budget) {
                return true;
            }
        }
    }
    false
}

/// `p` è una sottosequenza di `n` (senza distinguere maiuscole ASCII): filtro veloce prima di [`humps`].
fn subsequence(p: &[u8], n: &[u8]) -> bool {
    let mut it = n.iter();
    p.iter().all(|c| it.any(|x| x.to_ascii_lowercase() == *c))
}

impl Matcher {
    pub fn new(typed: &str) -> Matcher {
        let t = typed.to_ascii_lowercase().into_bytes();
        let alnum: Vec<u8> = t.iter().copied().filter(u8::is_ascii_alphanumeric).collect();
        let approx = typed.chars().count() >= 2 && !alnum.is_empty();
        Matcher { typed: t, alnum, approx }
    }

    /// Come `name` corrisponde: `Some(0)` se inizia con lo scritto, `Some(1)` se lo scritto è fatto
    /// di inizi delle sue parti (`ordcli` → `ORDINI_CLIENTI`, `oc` → `OrdiniClienti`), `None` se no.
    /// Senza distinguere maiuscole; nessuna allocazione.
    pub fn rank(&self, name: &str) -> Option<u8> {
        let n = name.as_bytes();
        if n.len() >= self.typed.len() && n[..self.typed.len()].eq_ignore_ascii_case(&self.typed) {
            return Some(0);
        }
        if !self.approx || self.alnum.len() > 32 || n.len() > 128 || !subsequence(&self.alnum, n) {
            return None;
        }
        let mut budget = 400;
        humps(&self.alnum, n, 0, &mut budget).then_some(1)
    }
}

// ---------- suggerimento in linea e nomi del file ----------

/// Resto della voce `text` da mostrare in grigio dopo lo scritto `typed`: solo se la voce inizia
/// con lo scritto (senza distinguere maiuscole) e lo allunga.
pub fn ghost(typed: &str, text: &str) -> Option<String> {
    if typed.is_empty() || text.len() <= typed.len() || !text.is_char_boundary(typed.len()) {
        return None;
    }
    text[..typed.len()].eq_ignore_ascii_case(typed).then(|| text[typed.len()..].to_string())
}

/// Nomi scritti nel testo (parole e identificatori tra virgolette, in minuscolo), salvo il token
/// che tocca `skip` (la parola che si sta scrivendo).
pub fn used_words(text: &str, skip: Range<usize>) -> HashSet<String> {
    lex(text, false)
        .into_iter()
        .filter(|t| matches!(t.kind, TokKind::Word | TokKind::Quoted) && !(t.range.start <= skip.end && skip.start <= t.range.end))
        .map(|t| unquote(&text[t.range]).to_lowercase())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_follow_the_dialect() {
        let has = |e: Engine, w: &str, k: WordKind| words(e).any(|x| x == (w, k));
        assert!(has(Engine::Oracle, "NVL", WordKind::Function) && has(Engine::Oracle, "DUAL", WordKind::Keyword));
        assert!(!has(Engine::SqlServer, "NVL", WordKind::Function) && has(Engine::SqlServer, "ISNULL", WordKind::Function));
        assert!(has(Engine::SqlServer, "TOP", WordKind::Keyword) && has(Engine::Postgres, "ILIKE", WordKind::Keyword));
        assert!(has(Engine::MySql, "IFNULL", WordKind::Function) && has(Engine::Sqlite, "PRAGMA", WordKind::Statement));
        for e in [Engine::Oracle, Engine::SqlServer, Engine::Postgres, Engine::MySql, Engine::Sqlite, Engine::Snowflake, Engine::Databricks, Engine::Generic] {
            assert!(has(e, "GROUP BY", WordKind::Keyword) && has(e, "SELECT", WordKind::Statement) && has(e, "COALESCE", WordKind::Function), "{e:?}");
            // Nessun doppione e tutto in maiuscolo.
            let all: Vec<&str> = words(e).map(|w| w.0).collect();
            let set: HashSet<&str> = all.iter().copied().collect();
            assert_eq!(all.len(), set.len(), "{e:?}");
            assert!(all.iter().all(|w| w.to_uppercase() == *w), "{e:?}");
        }
    }

    #[test]
    fn case_follows_the_user() {
        assert_eq!(case_like("sel", "SELECT"), "select");
        assert_eq!(case_like("SEL", "SELECT"), "SELECT");
        assert_eq!(case_like("Sel", "GROUP BY"), "GROUP BY");
        assert_eq!(case_like("gr", "GROUP BY"), "group by");
        assert_eq!(case_like("_", "x"), "X");
    }

    #[test]
    fn clauses_before_the_caret() {
        use Clause::*;
        let cases = [
            ("", Start),
            ("  -- commento\n", Start),
            ("select 1; ", Start),
            ("select ", Expr),
            ("select a, ", Expr),
            ("select a ", Keyword),
            ("select * ", Keyword),
            ("select a * ", Expr),
            ("select a from ", Table),
            ("select a from t ", Keyword),
            ("select a from t x, ", Table),
            ("select a from t join ", Table),
            ("select a from t left ", Keyword),
            ("select a from t where ", Expr),
            ("select a from t where x = ", Expr),
            ("select a from t where x = 'from' ", Keyword),
            ("select a from t where x = 1 and ", Expr),
            ("select a from t group ", Keyword),
            ("select a from t group by ", Expr),
            ("select a from t where x in (select b from ", Table),
            ("select a from t where x in (select b from u) ", Keyword),
            ("select count(", Expr),
            ("select count(*) ", Keyword),
            ("insert ", Keyword),
            ("insert into ", Table),
            ("insert into t (", Expr),
            ("update ", Table),
            ("update t set ", Expr),
            ("update t set a = 1, ", Expr),
            ("delete ", Keyword),
            ("delete from ", Table),
            ("create ", Keyword),
            ("create table ", Table),
            ("select a as x, ", Expr),
            ("select a from t union ", Keyword),
            ("select a /* from */ ", Keyword),
        ];
        for (text, want) in cases {
            assert_eq!(clause_at(text), want, "{text:?}");
        }
    }

    #[test]
    fn names_match_by_prefix_or_parts() {
        let m = Matcher::new("ordcli");
        assert_eq!(m.rank("ORDINI_CLIENTI"), Some(1));
        assert_eq!(m.rank("OrdiniClienti"), Some(1));
        assert_eq!(m.rank("ordcli_x"), Some(0));
        assert_eq!(m.rank("ORDINI"), None);
        assert_eq!(m.rank("CLIENTI_ORDINI"), None);
        // Parti saltate: `cli` trova anche `ORDINI_CLIENTI`.
        assert_eq!(Matcher::new("cli").rank("ORDINI_CLIENTI"), Some(1));
        assert_eq!(Matcher::new("grby").rank("GROUP BY"), Some(1));
        assert_eq!(Matcher::new("v_ord").rank("v_ordini"), Some(0));
        assert_eq!(Matcher::new("vord").rank("v_ordini"), Some(1));
        // Un carattere solo: solo per inizio.
        assert_eq!(Matcher::new("c").rank("ORDINI_CLIENTI"), None);
        assert_eq!(Matcher::new("C").rank("clienti"), Some(0));
        // Lettere a caso dentro le parti no.
        assert_eq!(Matcher::new("and").rank("ANALYZE"), None);
        assert_eq!(Matcher::new("rdn").rank("ORDINI"), None);
        // Le lettere non ASCII non contano per le parti.
        assert_eq!(Matcher::new("città").rank("CITTÀ_X"), Some(1));
        assert_eq!(Matcher::new("t1").rank("tab_10"), Some(1));
        // Nomi lunghi e ripetitivi: i tentativi sono limitati.
        assert_eq!(Matcher::new(&("a".repeat(20) + "z")).rank(&("ab_".repeat(40) + "xz")), None);
    }

    #[test]
    fn ghost_is_the_rest_of_the_choice() {
        assert_eq!(ghost("sel", "select"), Some("ect".into()));
        assert_eq!(ghost("ord", "ORDINI"), Some("INI".into()));
        assert_eq!(ghost("nv", "nvl()"), Some("l()".into()));
        assert_eq!(ghost("ord", "sales.Ordini"), None);
        assert_eq!(ghost("ordini", "ordini"), None);
        assert_eq!(ghost("", "x"), None);
        assert_eq!(ghost("ordcli", "ORDINI_CLIENTI"), None);
    }

    #[test]
    fn used_words_skip_the_word_being_typed() {
        let t = "select Nome, \"Città\" from clienti where no";
        let u = used_words(t, t.len() - 2..t.len());
        assert!(u.contains("nome") && u.contains("città") && u.contains("clienti") && u.contains("select"));
        assert!(!u.contains("no"));
    }
}
