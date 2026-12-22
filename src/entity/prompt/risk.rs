//! Rischio di un'operazione distruttiva secondo i permessi veri (I-20, #155).
//!
//! La regola «operazione rischiosa senza vincoli» non guarda solo le parole del prompt: la sua
//! gravità dipende da che cosa l'agente può davvero fare nel workspace.
//!
//! - **SQL**: un'istruzione che modifica i dati (`DELETE`, `UPDATE`, `DROP`, `TRUNCATE`, … o i
//!   verbi italiani «cancella», «elimina», «aggiorna», …) in un prompt che parla di tabelle, righe,
//!   record o colonne. Se la connessione citata (o, se non è nominata, una connessione del
//!   workspace) permette le scritture dall'agente (`cli_writes` ed è modificabile) la nota sale a
//!   gravità alta e chiede i vincoli (come si riconoscono i duplicati, una `SELECT` di controllo
//!   prima della `DELETE`). Se la connessione è in sola lettura (`read_only`) la nota diventa
//!   informativa, perché l'agente non potrà eseguire la scrittura. Altrimenti resta media.
//! - **Git**: un'operazione che riscrive la cronologia (`rebase`, `push`, `reset --hard`, …) è di
//!   gravità alta sul branch principale o di integrazione (`main`, `master`, `develop`) e media su
//!   un branch di feature.
//!
//! Le funzioni sono pure: il testo del prompt, le connessioni del workspace e il branch corrente
//! (da `boundary::system::git::head_label`) li passa `lint.rs`; qui non si tocca il disco né il
//! sistema.

use crate::entity::sql::SqlConnection;
use std::ops::Range;

/// Gravità di una nota di lint. L'ordine è crescente: `Info < Medium < High`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    /// Informativa: l'operazione non avrà l'effetto temuto (per esempio connessione in sola lettura).
    Info,
    /// Media: operazione rischiosa senza un permesso che la renda più pericolosa.
    Medium,
    /// Alta: i permessi veri rendono l'operazione pericolosa (scritture all'agente, branch condiviso).
    High,
}

/// Regola che ha prodotto la nota.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rule {
    /// Scrittura SQL (DELETE, UPDATE, DDL, …) senza vincoli.
    SqlWrite,
    /// Operazione git che riscrive la cronologia.
    GitRewrite,
}

/// Cosa l'agente può davvero fare su una connessione SQL del workspace.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SqlAccess {
    /// Connessione segnata in sola lettura (`read_only`): nessuna modifica.
    ReadOnly,
    /// Connessione normale, ma le scritture dall'agente sono spente (`cli_writes` falso).
    NoAgentWrites,
    /// `cli_writes` attivo: l'agente può inserire, aggiornare, cancellare o cambiare schema.
    AgentWrites,
}

/// Permessi effettivi di una connessione: `read_only` vince su tutto, poi `cli_writes`.
pub fn sql_access(conn: &SqlConnection) -> SqlAccess {
    if conn.read_only {
        SqlAccess::ReadOnly
    } else if conn.cli_writes {
        SqlAccess::AgentWrites
    } else {
        SqlAccess::NoAgentWrites
    }
}

/// Come si classifica il branch corrente per le operazioni che riscrivono la cronologia.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BranchClass {
    /// Principale o di integrazione: `main`, `master`, `develop`.
    Shared,
    /// Qualunque altro branch (feature, fix, …).
    Feature,
    /// Testa staccata o branch sconosciuto.
    Detached,
}

/// Classifica un branch letto da `git::head_label` (o da `git status`).
pub fn classify_branch(branch: Option<&str>) -> BranchClass {
    let Some(b) = branch.map(str::trim).filter(|b| !b.is_empty()) else {
        return BranchClass::Detached;
    };
    let b = b.strip_prefix("refs/heads/").unwrap_or(b);
    if b.eq_ignore_ascii_case("main") || b.eq_ignore_ascii_case("master") || b.eq_ignore_ascii_case("develop") {
        BranchClass::Shared
    } else if b.starts_with('(') {
        // `head_label` scrive `(abc1234)` per la testa staccata.
        BranchClass::Detached
    } else {
        BranchClass::Feature
    }
}

/// Fatti del workspace che servono alla regola.
#[derive(Clone, Copy, Debug, Default)]
pub struct RiskContext<'a> {
    /// Connessioni SQL salvate nel workspace.
    pub connections: &'a [SqlConnection],
    /// Branch corrente (`None` se non è un repository, testa staccata o sconosciuto).
    pub branch: Option<&'a str>,
}

/// Una nota di rischio con il punto del prompt che l'ha fatta scattare.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RiskNote {
    pub rule: Rule,
    pub severity: Severity,
    /// Byte del prompt in cui compare l'operazione rischiosa.
    pub range: Range<usize>,
    /// Parola del prompt che ha fatto scattare la regola.
    pub matched: String,
    /// Connessione SQL a cui si riferisce la nota (se il rischio è SQL e ce n'è una).
    pub connection: Option<String>,
    /// Branch corrente a cui si riferisce la nota (se il rischio è git).
    pub branch: Option<String>,
    /// Il vincolo che manca o, per la nota informativa, il motivo per cui non serve.
    pub missing: String,
}

impl RiskNote {
    /// Testo della nota in italiano (la finestra potrà tradurlo con `i18n`).
    pub fn message(&self) -> String {
        match (self.rule, self.severity) {
            (Rule::SqlWrite, Severity::High) => match &self.connection {
                Some(c) => format!("Rischio alto: la connessione «{c}» permette le scritture all'agente. {}", self.missing),
                None => format!("Rischio alto: operazione di scrittura senza vincoli. {}", self.missing),
            },
            (Rule::SqlWrite, Severity::Medium) => match &self.connection {
                Some(c) => format!("Rischio medio: operazione di scrittura senza vincoli sulla connessione «{c}». {}", self.missing),
                None => format!("Rischio medio: operazione di scrittura senza vincoli. {}", self.missing),
            },
            (Rule::SqlWrite, Severity::Info) => match &self.connection {
                Some(c) => format!("Operazione rischiosa, ma la connessione «{c}» è in sola lettura: l'agente non potrà eseguire la scrittura."),
                None => "Operazione rischiosa, ma l'agente non potrà eseguire la scrittura.".to_string(),
            },
            (Rule::GitRewrite, Severity::High) => format!(
                "Rischio alto: «{}» sul branch condiviso «{}» riscrive la cronologia per tutti. {}",
                self.matched,
                self.branch.as_deref().unwrap_or("sconosciuto"),
                self.missing
            ),
            (Rule::GitRewrite, _) => format!("Rischio medio: «{}» riscrive la cronologia. {}", self.matched, self.missing),
        }
    }
}

/// Parole che indicano una scrittura SQL, in italiano e in inglese/SQL.
const SQL_WRITE_WORDS: &[&str] = &[
    "delete",
    "drop",
    "truncate",
    "update",
    "alter",
    "merge",
    "insert",
    "cancella",
    "cancellare",
    "elimina",
    "eliminare",
    "rimuovi",
    "rimuovere",
    "svuota",
    "svuotare",
    "aggiorna",
    "aggiornare",
    "inserisci",
    "inserire",
    "modifica",
    "modificare",
];

/// Parole che dicono che il prompt parla di dati SQL (non di un file o di un'etichetta).
const SQL_CONTEXT_WORDS: &[&str] = &[
    "tabella",
    "tabelle",
    "table",
    "tables",
    "riga",
    "righe",
    "row",
    "rows",
    "record",
    "colonna",
    "colonne",
    "column",
    "columns",
    "database",
    "db",
    "query",
    "schema",
];

/// Frasi SQL esplicite che bastano da sole come contesto.
const SQL_PHRASES: &[&str] = &["delete from", "insert into", "drop table", "drop index", "truncate table", "alter table"];

/// Operazioni git che riscrivono la cronologia: parole singole e frasi.
const GIT_WRITE_WORDS: &[&str] = &["rebase", "ribasa", "push", "pusha"];
const GIT_WRITE_PHRASES: &[&str] = &[
    "reset --hard",
    "reset hard",
    "git reset",
    "force push",
    "push --force",
    "push -f",
    "git push",
    "git rebase",
    "commit --amend",
];

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn boundary_before(s: &str, i: usize) -> bool {
    i == 0 || s[..i].chars().next_back().is_none_or(|c| !is_word_char(c))
}

fn boundary_after(s: &str, end: usize) -> bool {
    end >= s.len() || s[end..].chars().next().is_none_or(|c| !is_word_char(c))
}

/// Cerca `needle` senza badare alle maiuscole ASCII; se `word` è vero richiede confini di parola
/// (se il primo/ultimo carattere di `needle` è una lettera o cifra).
fn find_ci(hay: &str, needle: &str, word: bool) -> Option<Range<usize>> {
    let n = needle.len();
    if n == 0 || n > hay.len() {
        return None;
    }
    let bytes = hay.as_bytes();
    let nb = needle.as_bytes();
    let first_word = needle.chars().next().is_some_and(is_word_char);
    let last_word = needle.chars().next_back().is_some_and(is_word_char);
    let mut i = 0;
    while i + n <= bytes.len() {
        if bytes[i..i + n].eq_ignore_ascii_case(nb) && hay.is_char_boundary(i) && hay.is_char_boundary(i + n) {
            let before_ok = !word || !first_word || boundary_before(hay, i);
            let after_ok = !word || !last_word || boundary_after(hay, i + n);
            if before_ok && after_ok {
                return Some(i..i + n);
            }
        }
        i += 1;
    }
    None
}

fn find_word(hay: &str, needle: &str) -> Option<Range<usize>> {
    find_ci(hay, needle, true)
}

fn first_sql_write(prompt: &str) -> Option<(Range<usize>, &'static str)> {
    let mut best: Option<(Range<usize>, &'static str)> = None;
    for &w in SQL_WRITE_WORDS {
        if let Some(r) = find_word(prompt, w) {
            if best.as_ref().is_none_or(|(b, _)| r.start < b.start) {
                best = Some((r, w));
            }
        }
    }
    best
}

fn has_sql_context(prompt: &str) -> bool {
    SQL_CONTEXT_WORDS.iter().any(|w| find_word(prompt, w).is_some()) || SQL_PHRASES.iter().any(|p| find_ci(prompt, p, true).is_some())
}

fn first_git_write(prompt: &str) -> Option<(Range<usize>, String)> {
    let mut best: Option<(Range<usize>, String)> = None;
    let mut consider = |r: Range<usize>, word: &str| {
        let better = match &best {
            None => true,
            Some((b, _)) => r.start < b.start || (r.start == b.start && r.len() > b.len()),
        };
        if better {
            best = Some((r, word.to_string()));
        }
    };
    for &w in GIT_WRITE_WORDS {
        if let Some(r) = find_word(prompt, w) {
            consider(r, w);
        }
    }
    for &p in GIT_WRITE_PHRASES {
        if let Some(r) = find_ci(prompt, p, true) {
            consider(r, p);
        }
    }
    best
}

fn is_delete_verb(word: &str) -> bool {
    matches!(
        word.to_ascii_lowercase().as_str(),
        "delete" | "drop" | "truncate" | "cancella" | "cancellare" | "elimina" | "eliminare" | "rimuovi" | "rimuovere" | "svuota" | "svuotare"
    )
}

fn sql_missing(word: &str) -> String {
    if is_delete_verb(word) {
        "Come si riconoscono i duplicati? Esegui una SELECT di controllo prima della DELETE.".to_string()
    } else if matches!(word.to_ascii_lowercase().as_str(), "update" | "aggiorna" | "aggiornare" | "modifica" | "modificare") {
        "Quali righe vuoi cambiare? Esegui una SELECT di controllo prima della UPDATE.".to_string()
    } else {
        format!(
            "Indica quali righe e con quale vincolo; esegui una SELECT di controllo prima di {}.",
            word.to_ascii_uppercase()
        )
    }
}

/// Sceglie la connessione a cui attribuire il rischio: prima quelle citate per nome nel prompt,
/// altrimenti tutte le connessioni del workspace. Restituisce quella col permesso peggiore
/// (`AgentWrites` prima, poi `NoAgentWrites`, poi `ReadOnly`).
fn pick_connection<'a>(prompt: &str, connections: &'a [SqlConnection]) -> Option<&'a SqlConnection> {
    if connections.is_empty() {
        return None;
    }
    let cited: Vec<&SqlConnection> = connections
        .iter()
        .filter(|c| !c.name.trim().is_empty() && find_ci(prompt, c.name.trim(), true).is_some())
        .collect();
    let pool: Vec<&SqlConnection> = if cited.is_empty() { connections.iter().collect() } else { cited };
    let rank = |c: &SqlConnection| match sql_access(c) {
        SqlAccess::AgentWrites => 0,
        SqlAccess::NoAgentWrites => 1,
        SqlAccess::ReadOnly => 2,
    };
    pool.into_iter().min_by_key(|c| rank(c))
}

fn sql_note(prompt: &str, range: Range<usize>, word: &str, connections: &[SqlConnection]) -> RiskNote {
    let conn = pick_connection(prompt, connections);
    let access = conn.map(sql_access).unwrap_or(SqlAccess::NoAgentWrites);
    let severity = match access {
        SqlAccess::AgentWrites => Severity::High,
        SqlAccess::ReadOnly => Severity::Info,
        SqlAccess::NoAgentWrites => Severity::Medium,
    };
    let missing = match severity {
        Severity::Info => {
            if is_delete_verb(word) {
                "L'agente non potrà cancellare: la connessione è in sola lettura.".to_string()
            } else {
                "L'agente non potrà eseguire la scrittura: la connessione è in sola lettura.".to_string()
            }
        }
        _ => sql_missing(word),
    };
    RiskNote {
        rule: Rule::SqlWrite,
        severity,
        range,
        matched: word.to_string(),
        connection: conn.map(|c| c.name.clone()),
        branch: None,
        missing,
    }
}

fn git_note(range: Range<usize>, word: String, branch: Option<&str>) -> RiskNote {
    let class = classify_branch(branch);
    let severity = match class {
        BranchClass::Shared => Severity::High,
        BranchClass::Feature | BranchClass::Detached => Severity::Medium,
    };
    let missing = match severity {
        Severity::High => "Lavora su un branch nuovo o in un worktree e non riscrivere main, master o develop.".to_string(),
        _ => "Salva il commit corrente e indica il branch di destinazione prima di procedere.".to_string(),
    };
    RiskNote {
        rule: Rule::GitRewrite,
        severity,
        range,
        matched: word,
        connection: None,
        branch: branch.map(str::to_string),
        missing,
    }
}

/// Valuta il prompt secondo la regola «operazione rischiosa senza vincoli» e i permessi veri del
/// workspace. Restituisce una nota per ogni tipo di rischio trovato (SQL, git), in ordine di
/// posizione nel testo; vuoto se non c'è nulla di rischioso.
pub fn assess(prompt: &str, connections: &[SqlConnection], branch: Option<&str>) -> Vec<RiskNote> {
    let mut notes = Vec::new();
    if let Some((range, word)) = first_sql_write(prompt) {
        if has_sql_context(prompt) {
            notes.push(sql_note(prompt, range, word, connections));
        }
    }
    if let Some((range, word)) = first_git_write(prompt) {
        notes.push(git_note(range, word, branch));
    }
    notes.sort_by_key(|n| n.range.start);
    notes
}

/// Scorciatoia comoda per un contesto già raccolto.
pub fn assess_ctx(prompt: &str, ctx: &RiskContext<'_>) -> Vec<RiskNote> {
    assess(prompt, ctx.connections, ctx.branch)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn conn(name: &str, read_only: bool, cli_writes: bool) -> SqlConnection {
        SqlConnection { name: name.to_string(), read_only, cli_writes, ..Default::default() }
    }

    fn only(notes: Vec<RiskNote>) -> RiskNote {
        assert_eq!(notes.len(), 1, "attese una nota, trovate: {notes:?}");
        notes.into_iter().next().unwrap()
    }

    /// I-20.1: connessione «prova» con le scritture dell'agente permesse.
    #[test]
    fn delete_on_writable_connection_is_high() {
        let conns = [conn("prova", false, true)];
        let notes = assess("cancella dalla tabella ordini le righe duplicate", &conns, Some("feature/ordini"));
        let n = only(notes);
        assert_eq!(n.rule, Rule::SqlWrite);
        assert_eq!(n.severity, Severity::High);
        assert_eq!(n.connection.as_deref(), Some("prova"));
        assert_eq!(&"cancella dalla tabella ordini le righe duplicate"[n.range.clone()], "cancella");
        assert_eq!(n.matched, "cancella");
        // La nota chiede come riconoscere i duplicati e una SELECT di controllo prima della DELETE.
        let msg = n.message();
        assert!(msg.contains("duplicati"), "{msg}");
        assert!(msg.contains("SELECT"), "{msg}");
        assert!(msg.contains("DELETE"), "{msg}");
        assert!(msg.contains("prova"), "{msg}");
    }

    /// I-20.2: la stessa richiesta con la connessione in sola lettura diventa informativa.
    #[test]
    fn delete_on_read_only_connection_is_info() {
        let conns = [conn("prova", true, true)]; // read_only vince anche se cli_writes è acceso
        let notes = assess("cancella dalla tabella ordini le righe duplicate", &conns, Some("main"));
        let n = only(notes);
        assert_eq!(n.rule, Rule::SqlWrite);
        assert_eq!(n.severity, Severity::Info);
        assert_eq!(n.connection.as_deref(), Some("prova"));
        let msg = n.message();
        assert!(msg.contains("sola lettura"), "{msg}");
        assert!(msg.contains("non potrà"), "{msg}");
    }

    #[test]
    fn connection_cited_by_name_wins_over_others() {
        let conns = [conn("produzione", false, true), conn("prova", true, false)];
        let prompt = "DELETE FROM ordini WHERE id IN (SELECT id FROM ordini WHERE duplicato); -- su prova";
        let n = only(assess(prompt, &conns, Some("feature/x")));
        assert_eq!(n.severity, Severity::Info);
        assert_eq!(n.connection.as_deref(), Some("prova"));
        assert_eq!(n.matched, "delete");
    }

    #[test]
    fn no_agent_writes_is_medium_and_names_the_constraint() {
        let conns = [conn("prova", false, false)];
        let n = only(assess("update la tabella ordini set stato = 'chiuso'", &conns, None));
        assert_eq!(n.rule, Rule::SqlWrite);
        assert_eq!(n.severity, Severity::Medium);
        assert_eq!(n.connection.as_deref(), Some("prova"));
        assert!(n.message().contains("SELECT"));
    }

    #[test]
    fn without_connections_sql_write_is_medium() {
        let n = only(assess("elimina le righe dalla tabella ordini", &[], None));
        assert_eq!(n.severity, Severity::Medium);
        assert_eq!(n.connection, None);
    }

    /// Parole di scrittura fuori da un contesto SQL non fanno scattare la regola (per esempio
    /// «aggiorna il file sql.rs»).
    #[test]
    fn write_words_without_sql_context_are_ignored() {
        let conns = [conn("prova", false, true)];
        assert!(assess("aggiorna il file sql.rs", &conns, Some("feature/x")).is_empty());
        assert!(assess("elimina il commento vecchio nel Readme", &conns, Some("feature/x")).is_empty());
        assert!(assess("modifica l'etichetta del pulsante", &conns, Some("feature/x")).is_empty());
    }

    #[test]
    fn explicit_sql_phrase_counts_as_context() {
        let conns = [conn("prova", false, true)];
        let n = only(assess("delete from ordini where duplicato = 1", &conns, None));
        assert_eq!(n.severity, Severity::High);
        assert_eq!(n.matched, "delete");
    }

    /// I-20.3: rebase e push sul branch principale.
    #[test]
    fn git_rewrite_on_shared_branches_is_high() {
        for branch in ["main", "master", "develop", "refs/heads/main", "Develop"] {
            let notes = assess("fai un rebase e poi push", &[], Some(branch));
            let n = only(notes);
            assert_eq!(n.rule, Rule::GitRewrite, "branch {branch}");
            assert_eq!(n.severity, Severity::High, "branch {branch}");
            assert_eq!(n.matched, "rebase");
            assert_eq!(n.range, 7..13);
            let msg = n.message();
            assert!(msg.contains(branch.trim_start_matches("refs/heads/")), "{msg}");
            assert!(msg.contains("condiviso"), "{msg}");
        }
    }

    /// I-20.4: lo stesso prompt su un branch di feature.
    #[test]
    fn git_rewrite_on_feature_branch_is_medium() {
        let n = only(assess("fai un rebase e poi push", &[], Some("feature/ordini")));
        assert_eq!(n.rule, Rule::GitRewrite);
        assert_eq!(n.severity, Severity::Medium);
        assert_eq!(n.matched, "rebase");
        assert_eq!(n.branch.as_deref(), Some("feature/ordini"));
    }

    #[test]
    fn detached_head_is_not_shared() {
        assert_eq!(classify_branch(None), BranchClass::Detached);
        assert_eq!(classify_branch(Some("")), BranchClass::Detached);
        assert_eq!(classify_branch(Some("(abc1234)")), BranchClass::Detached);
        assert_eq!(classify_branch(Some("main")), BranchClass::Shared);
        assert_eq!(classify_branch(Some("feature/x")), BranchClass::Feature);
        let n = only(assess("push --force", &[], Some("(abc1234)")));
        assert_eq!(n.severity, Severity::Medium);
        assert_eq!(n.matched, "push --force");
    }

    #[test]
    fn sql_and_git_notes_are_returned_in_text_order() {
        let conns = [conn("prova", false, true)];
        let prompt = "fai un rebase e poi cancella dalla tabella ordini le righe duplicate";
        let notes = assess(prompt, &conns, Some("main"));
        assert_eq!(notes.len(), 2);
        assert_eq!(notes[0].rule, Rule::GitRewrite);
        assert_eq!(notes[0].severity, Severity::High);
        assert_eq!(notes[1].rule, Rule::SqlWrite);
        assert_eq!(notes[1].severity, Severity::High);
        assert!(notes[0].range.start < notes[1].range.start);
    }

    #[test]
    fn no_risky_operation_gives_no_notes() {
        let conns = [conn("prova", false, true)];
        assert!(assess("spiegami come funziona la cache dei prompt", &conns, Some("main")).is_empty());
        assert!(assess("", &conns, None).is_empty());
    }

    #[test]
    fn context_helper_matches_direct_arguments() {
        let conns = [conn("prova", false, true)];
        let ctx = RiskContext { connections: &conns, branch: Some("main") };
        assert_eq!(assess_ctx("fai un rebase e poi push", &ctx), assess("fai un rebase e poi push", &conns, Some("main")));
    }
}
