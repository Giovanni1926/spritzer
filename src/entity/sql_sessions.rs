//! Analisi delle sessioni SQL (Session Browser in stile Toad): modello puro, raggruppamento ad
//! albero, ricostruzione del piano di esecuzione in cache, comandi sicuri di terminazione e query
//! per Oracle (`V$` e `GV$` RAC), SQL Server, PostgreSQL e MySQL/MariaDB.
//!
//! Nessun I/O e nessuna dipendenza di piattaforma: l'esecuzione gira su una sessione di
//! monitoraggio dedicata in `src/boundary/system/sql_sessions.rs`.

use crate::entity::i18n::{fill, tr};
use crate::entity::sql::Engine;
use std::collections::{HashMap, HashSet};

/// Il motore espone sessioni server ispezionabili dal Session Browser.
pub fn supports_sessions(engine: Engine) -> bool {
    matches!(engine, Engine::Oracle | Engine::SqlServer | Engine::Postgres | Engine::MySql)
}

/// Motivo per cui il pulsante Analisi sessioni non è disponibile per un motore.
pub fn unsupported_reason(engine: Engine) -> &'static str {
    match engine {
        Engine::Sqlite => tr("SQLite è un database su file locale: non ha sessioni server da analizzare"),
        _ => tr("Analisi delle sessioni disponibile per Oracle, SQL Server, PostgreSQL e MySQL"),
    }
}

/// Identificatore univoco di una sessione sul server.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct SessionKey {
    /// SID (Oracle), `session_id` (SQL Server), `pid` (PostgreSQL), `id` (MySQL).
    pub sid: i64,
    /// `SERIAL#` su Oracle; 0 sugli altri motori.
    pub serial: i64,
    /// `INST_ID` su Oracle RAC (1 su istanza singola o altri motori).
    pub inst_id: i64,
    /// `SQL_ID` corrente o precedente (Oracle) oppure `sql_handle` esadecimale (SQL Server).
    pub sql_id: String,
    /// `SQL_CHILD_NUMBER` su Oracle.
    pub child_number: i64,
    /// `plan_handle` esadecimale (SQL Server) o `PLAN_HASH_VALUE` (Oracle).
    pub plan_ref: String,
}

impl SessionKey {
    /// Stessa sessione logica (SID + Serial# + Inst_ID), a prescindere dal cursore SQL corrente.
    pub fn same_session(&self, other: &Self) -> bool {
        self.sid == other.sid && self.serial == other.serial && self.inst_id == other.inst_id
    }

    pub fn display_id(&self, rac: bool) -> String {
        if rac && self.inst_id > 0 {
            if self.serial > 0 {
                format!("{} ({},{})", self.sid, self.serial, self.inst_id)
            } else {
                format!("{} (@{})", self.sid, self.inst_id)
            }
        } else if self.serial > 0 {
            format!("{},{}", self.sid, self.serial)
        } else {
            self.sid.to_string()
        }
    }
}

/// Stato sintetico di una sessione per filtri ed evidenziazione cromatica.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SessionStatus {
    Active,
    #[default]
    Inactive,
    Blocked,
    Killed,
    System,
}

impl SessionStatus {
    pub fn from_raw(raw: &str, blocking_sid: Option<i64>, is_system: bool) -> Self {
        if blocking_sid.is_some_and(|b| b > 0) {
            return Self::Blocked;
        }
        let u = raw.trim().to_ascii_uppercase();
        if matches!(u.as_str(), "KILLED" | "MARKED FOR KILL" | "FASTKILLED") {
            Self::Killed
        } else if is_system && !matches!(u.as_str(), "ACTIVE" | "RUNNING") {
            Self::System
        } else if matches!(u.as_str(), "ACTIVE" | "RUNNING" | "QUERY" | "RUNNABLE" | "SUSPENDED" | "EXECUTING") {
            Self::Active
        } else if is_system {
            Self::System
        } else {
            Self::Inactive
        }
    }

    pub fn is_busy(self) -> bool {
        matches!(self, Self::Active | Self::Blocked)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Active => tr("Attiva"),
            Self::Inactive => tr("Inattiva"),
            Self::Blocked => tr("Bloccata"),
            Self::Killed => tr("Terminata"),
            Self::System => crate::entity::i18n::tr_key("Sistema", "Sistema (sessioni SQL)"),
        }
    }
}

/// Una riga della lista sessioni.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SessionRow {
    pub key: SessionKey,
    pub username: String,
    pub program: String,
    pub machine: String,
    pub osuser: String,
    pub server: String,
    pub status: SessionStatus,
    pub status_raw: String,
    pub blocking_sid: Option<i64>,
    pub wait_event: String,
    pub seconds_in_wait: i64,
    pub module: String,
    pub logon_time: String,
    pub sql_preview: String,
}

impl SessionRow {
    /// Etichetta primaria mostrata nella prima colonna quando non si raggruppa per quello stesso campo.
    pub fn primary_label(&self, group_by: GroupBy) -> &str {
        match group_by {
            GroupBy::Program => non_empty(&self.username, non_empty(&self.program, "-")),
            GroupBy::Username => non_empty(&self.program, non_empty(&self.username, "-")),
            _ => non_empty(&self.program, non_empty(&self.username, "-")),
        }
    }

    pub fn matches_filter(&self, needle_lower: &str) -> bool {
        if needle_lower.is_empty() {
            return true;
        }
        let sid_s = self.key.sid.to_string();
        [
            self.username.as_str(),
            self.program.as_str(),
            self.machine.as_str(),
            self.osuser.as_str(),
            self.server.as_str(),
            self.status_raw.as_str(),
            self.wait_event.as_str(),
            self.module.as_str(),
            self.sql_preview.as_str(),
            self.key.sql_id.as_str(),
            sid_s.as_str(),
        ]
        .iter()
        .any(|f| f.to_lowercase().contains(needle_lower))
    }
}

fn non_empty<'a>(a: &'a str, fallback: &'a str) -> &'a str {
    if a.trim().is_empty() { fallback } else { a.trim() }
}

/// Criterio di raggruppamento dell'albero delle sessioni (predefinito: `Program`, come in Toad).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GroupBy {
    #[default]
    Program,
    Username,
    Machine,
    OsUser,
    Status,
    None,
}

impl GroupBy {
    pub const ALL: [GroupBy; 6] = [
        GroupBy::Program,
        GroupBy::Username,
        GroupBy::Machine,
        GroupBy::OsUser,
        GroupBy::Status,
        GroupBy::None,
    ];

    pub fn label(self) -> &'static str {
        match self {
            GroupBy::Program => tr("Programma"),
            GroupBy::Username => tr("Utente"),
            GroupBy::Machine => tr("Macchina"),
            GroupBy::OsUser => tr("Utente OS"),
            GroupBy::Status => tr("Stato"),
            GroupBy::None => tr("Nessuno"),
        }
    }

    pub fn key_of(self, row: &SessionRow) -> String {
        let raw = match self {
            GroupBy::Program => row.program.trim(),
            GroupBy::Username => row.username.trim(),
            GroupBy::Machine => row.machine.trim(),
            GroupBy::OsUser => row.osuser.trim(),
            GroupBy::Status => return row.status.label().to_string(),
            GroupBy::None => return String::new(),
        };
        if raw.is_empty() {
            tr("(sconosciuto)").to_string()
        } else {
            raw.to_string()
        }
    }
}

/// Riga visibile nell'albero delle sessioni.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TreeRow {
    Group {
        name: String,
        count: usize,
        active: usize,
        blocked: usize,
        expanded: bool,
    },
    Session {
        index: usize,
        indented: bool,
    },
}

/// Costruisce l'elenco piatto delle righe visibili dell'albero sessioni applicando filtro,
/// `active_only` e stato dei gruppi compressi.
pub fn build_tree(
    rows: &[SessionRow],
    filter: &str,
    active_only: bool,
    group_by: GroupBy,
    collapsed: &HashSet<String>,
) -> Vec<TreeRow> {
    let needle = filter.trim().to_lowercase();
    let mut matching: Vec<usize> = rows
        .iter()
        .enumerate()
        .filter(|(_, r)| (!active_only || r.status.is_busy()) && r.matches_filter(&needle))
        .map(|(i, _)| i)
        .collect();

    let rank = |s: SessionStatus| match s {
        SessionStatus::Blocked => 0u8,
        SessionStatus::Active => 1,
        SessionStatus::Killed => 2,
        SessionStatus::Inactive => 3,
        SessionStatus::System => 4,
    };

    if group_by == GroupBy::None {
        matching.sort_by(|&a, &b| {
            rank(rows[a].status)
                .cmp(&rank(rows[b].status))
                .then_with(|| rows[a].key.inst_id.cmp(&rows[b].key.inst_id))
                .then_with(|| rows[a].key.sid.cmp(&rows[b].key.sid))
        });
        return matching.into_iter().map(|index| TreeRow::Session { index, indented: false }).collect();
    }

    let mut groups: HashMap<String, Vec<usize>> = HashMap::new();
    for idx in matching {
        groups.entry(group_by.key_of(&rows[idx])).or_default().push(idx);
    }

    let mut ordered: Vec<(String, Vec<usize>)> = groups.into_iter().collect();
    ordered.sort_by_key(|(na, _)| na.to_lowercase());

    let mut out = Vec::new();
    for (name, mut indices) in ordered {
        indices.sort_by(|&a, &b| {
            rank(rows[a].status)
                .cmp(&rank(rows[b].status))
                .then_with(|| rows[a].username.to_lowercase().cmp(&rows[b].username.to_lowercase()))
                .then_with(|| rows[a].key.sid.cmp(&rows[b].key.sid))
        });
        let active = indices.iter().filter(|&&i| rows[i].status == SessionStatus::Active).count();
        let blocked = indices.iter().filter(|&&i| rows[i].status == SessionStatus::Blocked).count();
        let expanded = !collapsed.contains(&name);
        out.push(TreeRow::Group {
            name,
            count: indices.len(),
            active,
            blocked,
            expanded,
        });
        if expanded {
            for index in indices {
                out.push(TreeRow::Session { index, indented: true });
            }
        }
    }
    out
}

/// Le 4 schede principali del quadro superiore/sinistro (come in Toad Session Browser).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum MainTab {
    #[default]
    Sessions,
    Locks,
    RbsUsage,
    Waits,
}

impl MainTab {
    pub const ALL: [MainTab; 4] = [MainTab::Sessions, MainTab::Locks, MainTab::RbsUsage, MainTab::Waits];

    pub fn label(self) -> &'static str {
        match self {
            MainTab::Sessions => tr("Sessioni"),
            MainTab::Locks => tr("Lock"),
            MainTab::RbsUsage => tr("RBS / Undo"),
            MainTab::Waits => tr("Attese"),
        }
    }
}

/// Le 11 schede di dettaglio della sessione selezionata (tutte le schede di Toad).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum DetailTab {
    #[default]
    Session,
    Process,
    Io,
    Waits,
    CurrentStatement,
    OpenCursors,
    Access,
    Locks,
    RbsUsage,
    LongOps,
    Statistics,
}

impl DetailTab {
    pub const ALL: [DetailTab; 11] = [
        DetailTab::Session,
        DetailTab::Process,
        DetailTab::Io,
        DetailTab::Waits,
        DetailTab::CurrentStatement,
        DetailTab::OpenCursors,
        DetailTab::Access,
        DetailTab::Locks,
        DetailTab::RbsUsage,
        DetailTab::LongOps,
        DetailTab::Statistics,
    ];

    pub fn label(self) -> &'static str {
        match self {
            DetailTab::Session => tr("Sessione"),
            DetailTab::Process => tr("Processo"),
            DetailTab::Io => tr("I/O"),
            DetailTab::Waits => tr("Attese"),
            DetailTab::CurrentStatement => tr("Istruzione"),
            DetailTab::OpenCursors => tr("Cursori"),
            DetailTab::Access => tr("Accessi"),
            DetailTab::Locks => tr("Lock"),
            DetailTab::RbsUsage => tr("RBS / Undo"),
            DetailTab::LongOps => tr("Long Ops"),
            DetailTab::Statistics => tr("Statistiche"),
        }
    }

    pub fn full_label(self) -> &'static str {
        match self {
            DetailTab::CurrentStatement => tr("Istruzione corrente"),
            DetailTab::OpenCursors => tr("Cursori aperti"),
            DetailTab::LongOps => tr("Operazioni lunghe"),
            other => other.label(),
        }
    }
}

/// Sotto-schede della scheda `Istruzione corrente` (come in Toad).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StmtSubTab {
    #[default]
    Statement,
    ExplainPlan,
    Information,
}

impl StmtSubTab {
    pub const ALL: [StmtSubTab; 3] = [StmtSubTab::Statement, StmtSubTab::ExplainPlan, StmtSubTab::Information];

    pub fn label(self) -> &'static str {
        match self {
            StmtSubTab::Statement => tr("Istruzione"),
            StmtSubTab::ExplainPlan => tr("Piano di esecuzione"),
            StmtSubTab::Information => tr("Informazioni"),
        }
    }
}

/// Tabella generica colonne + righe testuali per le viste tabellari del Session Browser.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GridData {
    pub columns: Vec<String>,
    pub rows: Vec<Vec<String>>,
}

/// Nodo di un piano di esecuzione gerarchico (`Cached Explain Plan`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PlanNode {
    pub id: i64,
    pub parent_id: Option<i64>,
    pub depth: usize,
    pub operation: String,
    pub options: String,
    pub object: String,
    pub cost: String,
    pub bytes: String,
    pub cardinality: String,
    pub predicates: String,
    pub has_children: bool,
}

impl PlanNode {
    /// Descrizione leggibile in stile Toad (es. `TABLE ACCESS FULL ORDINI` o `HASH JOIN`).
    pub fn display_step(&self) -> String {
        let mut s = self.operation.clone();
        if !self.options.is_empty() {
            s.push(' ');
            s.push_str(&self.options);
        }
        if !self.object.is_empty() {
            s.push_str("  [");
            s.push_str(&self.object);
            s.push(']');
        }
        s
    }

    /// Metriche sintetiche mostrate a destra del passo (`Cost: …  Bytes: …  Card.: …`).
    pub fn metrics_summary(&self) -> String {
        let mut parts = Vec::new();
        if !self.cost.is_empty() {
            parts.push(format!("Cost: {}", self.cost));
        }
        if !self.bytes.is_empty() {
            parts.push(format!("Bytes: {}", self.bytes));
        }
        if !self.cardinality.is_empty() {
            parts.push(format!("Card.: {}", self.cardinality));
        }
        parts.join("   ")
    }
}

/// Indici dei nodi visibili nel piano tenendo conto dei nodi padre compressi (`collapsed`).
pub fn visible_plan_nodes(nodes: &[PlanNode], collapsed: &HashSet<i64>) -> Vec<usize> {
    if collapsed.is_empty() {
        return (0..nodes.len()).collect();
    }
    let mut hidden_ancestors: HashSet<i64> = HashSet::new();
    let mut out = Vec::with_capacity(nodes.len());
    for (idx, n) in nodes.iter().enumerate() {
        if let Some(pid) = n.parent_id
            && (collapsed.contains(&pid) || hidden_ancestors.contains(&pid))
        {
            hidden_ancestors.insert(n.id);
            continue;
        }
        out.push(idx);
    }
    out
}

/// Operazione lunga con percentuale di avanzamento.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LongOpRow {
    pub opname: String,
    pub target: String,
    pub sofar: f64,
    pub totalwork: f64,
    pub pct: f32,
    pub units: String,
    pub elapsed_secs: i64,
    pub remaining_secs: i64,
    pub message: String,
}

/// Contenuto completo della scheda `Istruzione corrente`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StatementBundle {
    pub sql_text: String,
    pub plan: Vec<PlanNode>,
    pub plan_note: Option<String>,
    pub info: Vec<(String, String)>,
}

/// Risultato caricato per una scheda di dettaglio.
#[derive(Clone, Debug, PartialEq)]
pub enum DetailPayload {
    KeyValues(Vec<(String, String)>),
    Grid(GridData),
    Statement(StatementBundle),
    LongOps(Vec<LongOpRow>),
}

/// Tipo di interruzione richiesta dall'utente sulla sessione selezionata.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KillKind {
    /// Interrompe la query o disconnette a fine transazione (`DISCONNECT POST_TRANSACTION`, `pg_cancel_backend`, `KILL QUERY`).
    DisconnectOrCancel,
    /// Termina immediatamente la sessione (`ALTER SYSTEM KILL SESSION … IMMEDIATE`, `KILL`, `pg_terminate_backend`, `KILL CONNECTION`).
    KillImmediate,
}

impl KillKind {
    pub fn button_label(self, engine: Engine) -> &'static str {
        match (self, engine) {
            (Self::DisconnectOrCancel, Engine::Oracle) => tr("Disconnetti"),
            (Self::DisconnectOrCancel, _) => tr("Interrompi"),
            (Self::KillImmediate, _) => tr("Termina"),
        }
    }

    pub fn supported(self, engine: Engine) -> bool {
        match (self, engine) {
            (Self::DisconnectOrCancel, Engine::SqlServer) => false,
            (_, e) => supports_sessions(e),
        }
    }
}

/// Genera il comando SQL validato per terminare o disconnettere `key`.
/// Tutti gli identificatori sono interi `i64`: nessuna interpolazione di stringhe non fidate.
pub fn kill_sql(engine: Engine, kind: KillKind, key: &SessionKey, rac: bool) -> Result<String, String> {
    if key.sid <= 0 {
        return Err(tr("Identificatore di sessione non valido").into());
    }
    let sid = key.sid;
    let serial = key.serial.max(0);
    let inst = key.inst_id.max(1);
    match (engine, kind) {
        (Engine::Oracle, KillKind::DisconnectOrCancel) => {
            if rac && inst > 0 {
                Ok(format!("ALTER SYSTEM DISCONNECT SESSION '{sid},{serial},@{inst}' POST_TRANSACTION"))
            } else {
                Ok(format!("ALTER SYSTEM DISCONNECT SESSION '{sid},{serial}' POST_TRANSACTION"))
            }
        }
        (Engine::Oracle, KillKind::KillImmediate) => {
            if rac && inst > 0 {
                Ok(format!("ALTER SYSTEM KILL SESSION '{sid},{serial},@{inst}' IMMEDIATE"))
            } else {
                Ok(format!("ALTER SYSTEM KILL SESSION '{sid},{serial}' IMMEDIATE"))
            }
        }
        (Engine::SqlServer, KillKind::KillImmediate) => Ok(format!("KILL {sid}")),
        (Engine::SqlServer, KillKind::DisconnectOrCancel) => Err(tr("SQL Server supporta solo KILL <session_id>").into()),
        (Engine::Postgres, KillKind::DisconnectOrCancel) => Ok(format!("SELECT pg_cancel_backend({sid})")),
        (Engine::Postgres, KillKind::KillImmediate) => Ok(format!("SELECT pg_terminate_backend({sid})")),
        (Engine::MySql, KillKind::DisconnectOrCancel) => Ok(format!("KILL QUERY {sid}")),
        (Engine::MySql, KillKind::KillImmediate) => Ok(format!("KILL CONNECTION {sid}")),
        _ => Err(unsupported_reason(engine).into()),
    }
}

/// Messaggio per il popup di conferma `Window::confirm` prima di eseguire Kill / Disconnect.
pub fn kill_confirm_prompt(engine: Engine, kind: KillKind, row: &SessionRow, rac: bool) -> Result<(String, String), String> {
    let sql = kill_sql(engine, kind, &row.key, rac)?;
    let who = non_empty(&row.username, "-");
    let prog = non_empty(&row.program, "-");
    let host = non_empty(&row.machine, "-");
    let id = row.key.display_id(rac);
    let action = match kind {
        KillKind::DisconnectOrCancel => tr("Disconnettere o interrompere la sessione selezionata?"),
        KillKind::KillImmediate => tr("Terminare immediatamente la sessione selezionata?"),
    };
    let msg = format!(
        "{action}\n\nSID/PID: {id}\n{}: {who}\n{}: {prog}\n{}: {host}\n\nSQL:\n{sql}",
        tr("Utente"),
        tr("Programma"),
        tr("Macchina"),
    );
    Ok((sql, msg))
}

/// Riconosce `ORA-00942` su viste `GV$` così il worker può ripiegare automaticamente su `V$`.
pub fn is_missing_view_error(err: &str) -> bool {
    let u = err.to_ascii_uppercase();
    u.contains("ORA-00942") || u.contains("INVALID OBJECT NAME") || u.contains("DOES NOT EXIST")
}

/// Arricchisce gli errori di permesso mancante con il privilegio richiesto dal motore.
pub fn friendly_privilege_hint(engine: Engine, err: &str) -> Option<String> {
    let u = err.to_ascii_uppercase();
    match engine {
        Engine::Oracle if u.contains("ORA-00942") || u.contains("ORA-01031") => Some(
            tr("Permessi insufficienti sulle viste dinamiche Oracle (V$/GV$): chiedi al DBA il ruolo SELECT_CATALOG_ROLE oppure il privilegio SELECT ANY DICTIONARY (e ALTER SYSTEM per terminare le sessioni).")
                .into(),
        ),
        Engine::SqlServer if u.contains("VIEW SERVER STATE") || u.contains("PERMISSION WAS DENIED") || u.contains("297") => Some(
            tr("Permessi insufficienti sulle viste dinamiche di SQL Server: occorre il permesso VIEW SERVER STATE (o VIEW DATABASE STATE su Azure SQL).")
                .into(),
        ),
        Engine::Postgres if u.contains("PERMISSION DENIED") => Some(
            tr("Permessi insufficienti su PostgreSQL: occorre il ruolo pg_monitor o pg_read_all_stats per ispezionare tutte le sessioni.")
                .into(),
        ),
        Engine::MySql if u.contains("1227") || u.contains("ACCESS DENIED") || u.contains("SELECT COMMAND DENIED") => Some(
            tr("Permessi insufficienti su MySQL/MariaDB: occorrono il privilegio PROCESS e SELECT su performance_schema.")
                .into(),
        ),
        _ => None,
    }
}

// ============================================================================
// Generatori SQL — Quadro principale (4 schede)
// ============================================================================

fn ora_view(rac: bool, base: &str) -> String {
    if rac { format!("gv${base}") } else { format!("v${base}") }
}

fn ora_inst_expr(rac: bool, alias: &str) -> String {
    if rac { format!("{alias}.inst_id") } else { "1".into() }
}

fn ora_inst_filter(rac: bool, alias: &str, inst_id: i64) -> String {
    if rac && inst_id > 0 {
        format!(" AND {alias}.inst_id = {inst_id}")
    } else {
        String::new()
    }
}

/// Query SQL per l'elenco delle sessioni (`MainTab::Sessions`).
/// Restituisce 16 colonne fisse nell'ordine atteso da [`parse_sessions`]:
/// `0:sid, 1:serial, 2:inst_id, 3:username, 4:program, 5:machine, 6:osuser, 7:server,
///  8:status, 9:blocking_sid, 10:wait_event, 11:seconds_in_wait, 12:module, 13:logon_time,
///  14:sql_id, 15:child_or_plan, 16:is_system, 17:sql_preview`
pub fn sessions_list_sql(engine: Engine, rac: bool) -> Result<String, String> {
    match engine {
        Engine::Oracle => {
            let v_sess = ora_view(rac, "session");
            let inst = ora_inst_expr(rac, "s");
            let self_excl = if rac {
                "NOT (s.sid = TO_NUMBER(SYS_CONTEXT('USERENV','SID')) AND s.inst_id = TO_NUMBER(SYS_CONTEXT('USERENV','INSTANCE')))"
            } else {
                "s.sid <> TO_NUMBER(SYS_CONTEXT('USERENV','SID'))"
            };
            Ok(format!(
                "SELECT s.sid, s.serial#, {inst}, \
                 NVL(s.username, 'ORACLE'), \
                 NVL(s.program, NVL(s.module, 'oracle')), \
                 NVL(s.machine, ''), \
                 NVL(s.osuser, ''), \
                 NVL(s.server, ''), \
                 NVL(s.status, ''), \
                 NVL(TO_CHAR(s.blocking_session), ''), \
                 NVL(s.event, ''), \
                 NVL(s.seconds_in_wait, 0), \
                 NVL(s.module, ''), \
                 NVL(TO_CHAR(s.logon_time, 'YYYY-MM-DD HH24:MI:SS'), ''), \
                 NVL(s.sql_id, NVL(s.prev_sql_id, '')), \
                 TO_CHAR(CASE WHEN s.sql_id IS NOT NULL THEN NVL(s.sql_child_number, 0) ELSE NVL(s.prev_child_number, 0) END), \
                 CASE WHEN s.type = 'BACKGROUND' THEN '1' ELSE '0' END, \
                 '' \
                 FROM {v_sess} s \
                 WHERE {self_excl} \
                 ORDER BY s.program, s.sid"
            ))
        }
        Engine::SqlServer => Ok(
            "SELECT s.session_id, 0, 1, \
             ISNULL(s.login_name, ''), \
             ISNULL(NULLIF(s.program_name, ''), 'SQL Server'), \
             ISNULL(s.host_name, ''), \
             ISNULL(s.nt_user_name, ''), \
             ISNULL(c.net_transport, CASE WHEN s.is_user_process = 1 THEN 'USER' ELSE 'SYSTEM' END), \
             UPPER(ISNULL(r.status, s.status)), \
             CASE WHEN ISNULL(r.blocking_session_id, 0) > 0 THEN CAST(r.blocking_session_id AS VARCHAR(20)) ELSE '' END, \
             ISNULL(r.wait_type, ''), \
             ISNULL(r.wait_time / 1000, 0), \
             ISNULL(DB_NAME(s.database_id), ''), \
             CONVERT(VARCHAR(19), s.login_time, 120), \
             ISNULL(CONVERT(VARCHAR(130), r.sql_handle, 1), ISNULL(CONVERT(VARCHAR(130), c.most_recent_sql_handle, 1), '')), \
             ISNULL(CONVERT(VARCHAR(130), r.plan_handle, 1), ''), \
             CASE WHEN s.is_user_process = 0 THEN '1' ELSE '0' END, \
             ISNULL(r.command, '') \
             FROM sys.dm_exec_sessions s \
             LEFT JOIN sys.dm_exec_requests r ON r.session_id = s.session_id \
             LEFT JOIN sys.dm_exec_connections c ON c.session_id = s.session_id \
             WHERE s.session_id <> @@SPID \
             ORDER BY s.program_name, s.session_id"
                .into(),
        ),
        Engine::Postgres => Ok(
            "SELECT a.pid, 0, 1, \
             COALESCE(a.usename, ''), \
             COALESCE(NULLIF(a.application_name, ''), COALESCE(a.backend_type, 'postgres')), \
             COALESCE(HOST(a.client_addr), COALESCE(a.client_hostname, 'local')), \
             COALESCE(a.usename, ''), \
             COALESCE(a.backend_type, 'client backend'), \
             UPPER(COALESCE(a.state, 'idle')), \
             COALESCE((SELECT (pg_blocking_pids(a.pid))[1]::text), ''), \
             COALESCE(a.wait_event_type || ': ' || a.wait_event, ''), \
             COALESCE(EXTRACT(EPOCH FROM (clock_timestamp() - a.state_change))::bigint, 0), \
             COALESCE(a.datname, ''), \
             COALESCE(TO_CHAR(a.backend_start, 'YYYY-MM-DD HH24:MI:SS'), ''), \
             '', \
             '', \
             CASE WHEN a.backend_type = 'client backend' THEN '0' ELSE '1' END, \
             LEFT(COALESCE(a.query, ''), 160) \
             FROM pg_stat_activity a \
             WHERE a.pid <> pg_backend_pid() \
             ORDER BY a.application_name, a.pid"
                .into(),
        ),
        Engine::MySql => Ok(
            "SELECT p.ID, 0, 1, \
             COALESCE(p.USER, ''), \
             COALESCE(NULLIF(p.DB, ''), 'MySQL'), \
             COALESCE(p.HOST, ''), \
             COALESCE(p.USER, ''), \
             COALESCE(p.COMMAND, ''), \
             CASE WHEN p.COMMAND IN ('Sleep', 'Daemon') THEN 'INACTIVE' ELSE 'ACTIVE' END, \
             '', \
             COALESCE(p.STATE, ''), \
             COALESCE(p.TIME, 0), \
             COALESCE(p.DB, ''), \
             '', \
             '', \
             '', \
             CASE WHEN p.USER = 'system user' OR p.COMMAND = 'Daemon' THEN '1' ELSE '0' END, \
             LEFT(COALESCE(p.INFO, ''), 160) \
             FROM information_schema.PROCESSLIST p \
             WHERE p.ID <> CONNECTION_ID() \
             ORDER BY p.USER, p.ID"
                .into(),
        ),
        _ => Err(unsupported_reason(engine).into()),
    }
}

/// Converte le righe restituite da [`sessions_list_sql`] in [`SessionRow`].
pub fn parse_sessions(raw_rows: &[Vec<String>]) -> Vec<SessionRow> {
    let mut out = Vec::with_capacity(raw_rows.len());
    for r in raw_rows {
        let cell = |i: usize| r.get(i).map(String::as_str).unwrap_or("").trim();
        let Ok(sid) = cell(0).parse::<i64>() else { continue };
        let serial = cell(1).parse::<i64>().unwrap_or(0);
        let inst_id = cell(2).parse::<i64>().unwrap_or(1);
        let blocking_sid = cell(9).parse::<i64>().ok().filter(|&b| b > 0);
        let is_system = cell(16) == "1";
        let status_raw = cell(8).to_string();
        let status = SessionStatus::from_raw(&status_raw, blocking_sid, is_system);
        let child_or_plan = cell(15);
        let child_number = child_or_plan.parse::<i64>().unwrap_or(0);
        let plan_ref = if child_or_plan.starts_with("0x") || child_or_plan.starts_with("0X") {
            child_or_plan.to_string()
        } else {
            String::new()
        };
        out.push(SessionRow {
            key: SessionKey {
                sid,
                serial,
                inst_id,
                sql_id: cell(14).to_string(),
                child_number,
                plan_ref,
            },
            username: cell(3).to_string(),
            program: cell(4).to_string(),
            machine: cell(5).to_string(),
            osuser: cell(6).to_string(),
            server: cell(7).to_string(),
            status,
            status_raw,
            blocking_sid,
            wait_event: cell(10).to_string(),
            seconds_in_wait: cell(11).parse::<i64>().unwrap_or(0),
            module: cell(12).to_string(),
            logon_time: cell(13).to_string(),
            sql_preview: cell(17).to_string(),
        });
    }
    out
}

/// Query e intestazioni per le altre 3 schede globali del quadro principale (`Locks`, `RbsUsage`, `Waits`).
pub fn main_tab_sql(engine: Engine, tab: MainTab, rac: bool) -> Result<(Vec<String>, String), String> {
    let cols = |names: &[&'static str]| names.iter().map(|s| tr(s).to_string()).collect::<Vec<_>>();
    match (engine, tab) {
        (_, MainTab::Sessions) => Err("handled by sessions_list_sql".into()),

        // ---------------- LOCK GLOBALI ----------------
        (Engine::Oracle, MainTab::Locks) => {
            let vl = ora_view(rac, "lock");
            let vs = ora_view(rac, "session");
            let join_inst = if rac { " AND s.inst_id = l.inst_id" } else { "" };
            let inst_col = if rac { "TO_CHAR(l.inst_id)" } else { "'1'" };
            Ok((
                cols(&["SID", "Inst", "Utente", "Programma", "Tipo", "Modo tenuto", "Richiesto", "Bloccante", "Oggetto / ID1", "Sec"]),
                format!(
                    "SELECT TO_CHAR(l.sid), {inst_col}, NVL(s.username,''), NVL(s.program,''), l.type, \
                     DECODE(l.lmode,0,'None',1,'Null',2,'Row-S',3,'Row-X',4,'Share',5,'S/Row-X',6,'Exclusive',TO_CHAR(l.lmode)), \
                     DECODE(l.request,0,'None',1,'Null',2,'Row-S',3,'Row-X',4,'Share',5,'S/Row-X',6,'Exclusive',TO_CHAR(l.request)), \
                     DECODE(l.block,0,'No',1,'Blocking','Global'), \
                     NVL(o.owner || '.' || o.object_name, TO_CHAR(l.id1)), \
                     TO_CHAR(l.ctime) \
                     FROM {vl} l \
                     JOIN {vs} s ON s.sid = l.sid{join_inst} \
                     LEFT JOIN all_objects o ON l.type = 'TM' AND o.object_id = l.id1 \
                     WHERE l.type IN ('TM','TX','UL') OR l.block > 0 OR l.request > 0 \
                     ORDER BY l.block DESC, l.request DESC, l.ctime DESC FETCH FIRST 500 ROWS ONLY"
                ),
            ))
        }
        (Engine::SqlServer, MainTab::Locks) => Ok((
            cols(&["SID", "Utente", "Tipo risorsa", "Database", "Modalità", "Stato", "Bloccata da"]),
            "SELECT TOP 500 CAST(tl.request_session_id AS VARCHAR(20)), \
             ISNULL(s.login_name,''), tl.resource_type, ISNULL(DB_NAME(tl.resource_database_id),''), \
             tl.request_mode, tl.request_status, \
             ISNULL(CAST(wt.blocking_session_id AS VARCHAR(20)), '') \
             FROM sys.dm_tran_locks tl \
             LEFT JOIN sys.dm_exec_sessions s ON s.session_id = tl.request_session_id \
             LEFT JOIN sys.dm_os_waiting_tasks wt ON wt.resource_address = tl.lock_owner_address \
             WHERE tl.request_session_id <> @@SPID \
             ORDER BY CASE WHEN tl.request_status = 'WAIT' THEN 0 ELSE 1 END, tl.request_session_id"
                .into(),
        )),
        (Engine::Postgres, MainTab::Locks) => Ok((
            cols(&["PID", "Utente", "Tipo lock", "Relazione", "Modalità", "Concesso", "Bloccato da"]),
            "SELECT l.pid::text, COALESCE(a.usename,''), l.locktype, \
             COALESCE(l.relation::regclass::text, COALESCE(l.transactionid::text, '')), \
             l.mode, CASE WHEN l.granted THEN 'YES' ELSE 'WAIT' END, \
             ARRAY_TO_STRING(pg_blocking_pids(l.pid), ',') \
             FROM pg_locks l \
             LEFT JOIN pg_stat_activity a ON a.pid = l.pid \
             WHERE l.pid IS NOT NULL AND l.pid <> pg_backend_pid() \
             ORDER BY l.granted ASC, l.pid LIMIT 500"
                .into(),
        )),
        (Engine::MySql, MainTab::Locks) => Ok((
            cols(&["Thread/Conn", "Schema", "Tabella", "Tipo lock", "Modalità", "Stato", "Dati"]),
            "SELECT COALESCE(CAST(ENGINE_TRANSACTION_ID AS CHAR),''), \
             COALESCE(OBJECT_SCHEMA,''), COALESCE(OBJECT_NAME,''), \
             COALESCE(LOCK_TYPE,''), COALESCE(LOCK_MODE,''), COALESCE(LOCK_STATUS,''), COALESCE(LOCK_DATA,'') \
             FROM performance_schema.data_locks LIMIT 500"
                .into(),
        )),

        // ---------------- RBS / UNDO GLOBALE ----------------
        (Engine::Oracle, MainTab::RbsUsage) => {
            let vt = ora_view(rac, "transaction");
            let vs = ora_view(rac, "session");
            let join_inst = if rac { " AND s.inst_id = t.inst_id" } else { "" };
            Ok((
                cols(&["SID", "Utente", "Programma", "Segmento Undo", "Stato", "Blocchi Undo", "Record Undo", "I/O logico", "I/O fisico", "Inizio"]),
                format!(
                    "SELECT TO_CHAR(s.sid), NVL(s.username,''), NVL(s.program,''), \
                     NVL(r.name, TO_CHAR(t.xidusn)), NVL(t.status,''), \
                     TO_CHAR(t.used_ublk), TO_CHAR(t.used_urec), \
                     TO_CHAR(t.log_io), TO_CHAR(t.phy_io), NVL(t.start_time,'') \
                     FROM {vt} t \
                     JOIN {vs} s ON s.saddr = t.ses_addr{join_inst} \
                     LEFT JOIN v$rollname r ON r.usn = t.xidusn \
                     ORDER BY t.used_ublk DESC"
                ),
            ))
        }
        (Engine::SqlServer, MainTab::RbsUsage) => Ok((
            cols(&["SID", "Utente", "Database", "Log usato (KB)", "Record log", "Inizio transazione"]),
            "SELECT CAST(st.session_id AS VARCHAR(20)), ISNULL(s.login_name,''), \
             ISNULL(DB_NAME(dt.database_id),''), \
             CAST(dt.database_transaction_log_bytes_used / 1024 AS VARCHAR(30)), \
             CAST(dt.database_transaction_log_record_count AS VARCHAR(30)), \
             ISNULL(CONVERT(VARCHAR(19), dt.database_transaction_begin_time, 120), '') \
             FROM sys.dm_tran_session_transactions st \
             JOIN sys.dm_tran_database_transactions dt ON dt.transaction_id = st.transaction_id \
             LEFT JOIN sys.dm_exec_sessions s ON s.session_id = st.session_id \
             ORDER BY dt.database_transaction_log_bytes_used DESC"
                .into(),
        )),
        (Engine::Postgres, MainTab::RbsUsage) => Ok((
            cols(&["PID", "Utente", "Applicazione", "Stato", "XID backend", "Xmin", "Inizio transazione", "Durata (s)"]),
            "SELECT pid::text, COALESCE(usename,''), COALESCE(application_name,''), COALESCE(state,''), \
             COALESCE(backend_xid::text,''), COALESCE(backend_xmin::text,''), \
             COALESCE(TO_CHAR(xact_start, 'YYYY-MM-DD HH24:MI:SS'), ''), \
             COALESCE(EXTRACT(EPOCH FROM (clock_timestamp() - xact_start))::bigint::text, '0') \
             FROM pg_stat_activity \
             WHERE xact_start IS NOT NULL AND pid <> pg_backend_pid() \
             ORDER BY xact_start ASC"
                .into(),
        )),
        (Engine::MySql, MainTab::RbsUsage) => Ok((
            cols(&["Conn ID", "ID Transazione", "Stato", "Righe modificate", "Righe bloccate", "Tabelle in uso", "Inizio"]),
            "SELECT CAST(trx_mysql_thread_id AS CHAR), trx_id, trx_state, \
             CAST(trx_rows_modified AS CHAR), CAST(trx_rows_locked AS CHAR), \
             CAST(trx_tables_in_use AS CHAR), CAST(trx_started AS CHAR) \
             FROM information_schema.innodb_trx \
             ORDER BY trx_started ASC"
                .into(),
        )),

        // ---------------- ATTESE GLOBALI ----------------
        (Engine::Oracle, MainTab::Waits) => {
            let vs = ora_view(rac, "session");
            let inst_col = if rac { "TO_CHAR(s.inst_id)" } else { "'1'" };
            Ok((
                cols(&["SID", "Inst", "Utente", "Programma", "Evento di attesa", "Classe", "Stato attesa", "Sec in attesa", "Bloccata da"]),
                format!(
                    "SELECT TO_CHAR(s.sid), {inst_col}, NVL(s.username,''), NVL(s.program,''), \
                     NVL(s.event,''), NVL(s.wait_class,''), NVL(s.state,''), \
                     TO_CHAR(NVL(s.seconds_in_wait, 0)), NVL(TO_CHAR(s.blocking_session),'') \
                     FROM {vs} s \
                     WHERE (s.wait_class <> 'Idle' OR s.status = 'ACTIVE') \
                     AND s.sid <> TO_NUMBER(SYS_CONTEXT('USERENV','SID')) \
                     ORDER BY s.seconds_in_wait DESC FETCH FIRST 500 ROWS ONLY"
                ),
            ))
        }
        (Engine::SqlServer, MainTab::Waits) => Ok((
            cols(&["SID", "Utente", "Tipo attesa", "Durata (ms)", "Bloccata da", "Descrizione risorsa"]),
            "SELECT TOP 500 CAST(wt.session_id AS VARCHAR(20)), ISNULL(s.login_name,''), \
             ISNULL(wt.wait_type,''), CAST(wt.wait_duration_ms AS VARCHAR(20)), \
             ISNULL(CAST(wt.blocking_session_id AS VARCHAR(20)),''), ISNULL(wt.resource_description,'') \
             FROM sys.dm_os_waiting_tasks wt \
             LEFT JOIN sys.dm_exec_sessions s ON s.session_id = wt.session_id \
             WHERE wt.session_id IS NOT NULL AND wt.session_id <> @@SPID \
             ORDER BY wt.wait_duration_ms DESC"
                .into(),
        )),
        (Engine::Postgres, MainTab::Waits) => Ok((
            cols(&["PID", "Utente", "Applicazione", "Tipo attesa", "Evento di attesa", "Stato", "Sec nello stato"]),
            "SELECT pid::text, COALESCE(usename,''), COALESCE(application_name,''), \
             COALESCE(wait_event_type,''), COALESCE(wait_event,''), COALESCE(state,''), \
             COALESCE(EXTRACT(EPOCH FROM (clock_timestamp() - state_change))::bigint::text, '0') \
             FROM pg_stat_activity \
             WHERE wait_event IS NOT NULL AND pid <> pg_backend_pid() \
             ORDER BY state_change ASC LIMIT 500"
                .into(),
        )),
        (Engine::MySql, MainTab::Waits) => Ok((
            cols(&["Conn ID", "Evento di attesa", "Oggetto", "Operazione", "Durata (ms)"]),
            "SELECT CAST(t.PROCESSLIST_ID AS CHAR), w.EVENT_NAME, \
             COALESCE(CONCAT(w.OBJECT_SCHEMA, '.', w.OBJECT_NAME), ''), \
             COALESCE(w.OPERATION, ''), \
             CAST(ROUND(w.TIMER_WAIT / 1000000000, 2) AS CHAR) \
             FROM performance_schema.events_waits_current w \
             JOIN performance_schema.threads t ON t.THREAD_ID = w.THREAD_ID \
             WHERE t.PROCESSLIST_ID IS NOT NULL AND t.PROCESSLIST_ID <> CONNECTION_ID() \
             ORDER BY w.TIMER_WAIT DESC LIMIT 500"
                .into(),
        )),
        _ => Err(unsupported_reason(engine).into()),
    }
}

// ============================================================================
// Generatori SQL — Quadro dettagli (11 schede di Toad)
// ============================================================================

/// Specifica delle query necessarie per popolare una scheda di dettaglio.
#[derive(Clone, Debug)]
pub enum DetailSpec {
    /// Una riga le cui colonne `(etichetta, valore)` vengono mostrate verticalmente.
    SingleRowKv { labels: Vec<String>, sql: String },
    /// Griglia di righe `(etichetta, valore)` dove la query restituisce già 2 colonne `(nome, valore)`.
    TwoColKv { sql: String },
    /// Griglia tabellare standard.
    Grid { columns: Vec<String>, sql: String },
    /// Scheda `Istruzione corrente` (testo SQL + piano in cache + metriche).
    Statement {
        sql_text_query: String,
        plan_query: Option<PlanQueryKind>,
        info_labels: Vec<String>,
        info_query: Option<String>,
        no_plan_note: Option<String>,
    },
    /// Scheda `Operazioni lunghe` (`opname, target, sofar, totalwork, units, elapsed, remaining, message`).
    LongOps { sql: String },
}

#[derive(Clone, Debug)]
pub enum PlanQueryKind {
    /// Righe piatte di `(G)V$SQL_PLAN`.
    OracleSqlPlan(String),
    /// Singola cella XML `ShowPlanXML` di SQL Server.
    SqlServerXml(String),
}

pub fn detail_tab_spec(engine: Engine, tab: DetailTab, key: &SessionKey, rac: bool) -> Result<DetailSpec, String> {
    let sid = key.sid;
    let serial = key.serial;
    let inst = key.inst_id.max(1);
    let cols = |names: &[&'static str]| names.iter().map(|s| tr(s).to_string()).collect::<Vec<_>>();

    match (engine, tab) {
        // ==================== 1. SESSION ====================
        (Engine::Oracle, DetailTab::Session) => {
            let vs = ora_view(rac, "session");
            let f_inst = ora_inst_filter(rac, "s", inst);
            Ok(DetailSpec::SingleRowKv {
                labels: cols(&[
                    "SID", "Serial#", "Istanza", "Utente DB", "Schema corrente", "Stato", "Server",
                    "Tipo", "Utente OS", "Macchina", "Terminale", "Programma", "Modulo", "Azione",
                    "Client Info", "Servizio", "Ora logon", "Inattività / Last Call (s)",
                    "SQL ID corrente", "SQL ID precedente", "Sessione bloccante",
                    "Evento corrente", "Classe attesa", "Secondi in attesa",
                ]),
                sql: format!(
                    "SELECT TO_CHAR(s.sid), TO_CHAR(s.serial#), {}, \
                     NVL(s.username,''), NVL(s.schemaname,''), NVL(s.status,''), NVL(s.server,''), \
                     NVL(s.type,''), NVL(s.osuser,''), NVL(s.machine,''), NVL(s.terminal,''), \
                     NVL(s.program,''), NVL(s.module,''), NVL(s.action,''), NVL(s.client_info,''), \
                     NVL(s.service_name,''), NVL(TO_CHAR(s.logon_time,'YYYY-MM-DD HH24:MI:SS'),''), \
                     TO_CHAR(NVL(s.last_call_et,0)), NVL(s.sql_id,''), NVL(s.prev_sql_id,''), \
                     NVL(TO_CHAR(s.blocking_session),''), NVL(s.event,''), NVL(s.wait_class,''), \
                     TO_CHAR(NVL(s.seconds_in_wait,0)) \
                     FROM {vs} s WHERE s.sid = {sid}{f_inst}",
                    ora_inst_expr(rac, "s")
                ),
            })
        }
        (Engine::SqlServer, DetailTab::Session) => Ok(DetailSpec::SingleRowKv {
            labels: cols(&[
                "Session ID", "Login", "Stato", "Host", "Programma", "Utente NT", "Database",
                "Ora login", "Ultima richiesta", "CPU (ms)", "Memoria (KB)", "Transazioni aperte",
                "Sessione bloccante", "Tipo attesa", "Comando",
            ]),
            sql: format!(
                "SELECT CAST(s.session_id AS VARCHAR(20)), ISNULL(s.login_name,''), ISNULL(s.status,''), \
                 ISNULL(s.host_name,''), ISNULL(s.program_name,''), ISNULL(s.nt_user_name,''), \
                 ISNULL(DB_NAME(s.database_id),''), CONVERT(VARCHAR(19), s.login_time, 120), \
                 ISNULL(CONVERT(VARCHAR(19), s.last_request_start_time, 120),''), \
                 CAST(s.cpu_time AS VARCHAR(20)), CAST(s.memory_usage * 8 AS VARCHAR(20)), \
                 CAST(s.open_transaction_count AS VARCHAR(20)), \
                 ISNULL(CAST(r.blocking_session_id AS VARCHAR(20)),''), ISNULL(r.wait_type,''), ISNULL(r.command,'') \
                 FROM sys.dm_exec_sessions s \
                 LEFT JOIN sys.dm_exec_requests r ON r.session_id = s.session_id \
                 WHERE s.session_id = {sid}"
            ),
        }),
        (Engine::Postgres, DetailTab::Session) => Ok(DetailSpec::SingleRowKv {
            labels: cols(&[
                "PID", "Utente", "Database", "Applicazione", "Indirizzo client", "Tipo backend",
                "Stato", "Avvio backend", "Inizio query", "Cambio stato", "Tipo attesa",
                "Evento attesa", "Bloccato da",
            ]),
            sql: format!(
                "SELECT pid::text, COALESCE(usename,''), COALESCE(datname,''), COALESCE(application_name,''), \
                 COALESCE(HOST(client_addr), 'local'), COALESCE(backend_type,''), COALESCE(state,''), \
                 COALESCE(TO_CHAR(backend_start,'YYYY-MM-DD HH24:MI:SS'),''), \
                 COALESCE(TO_CHAR(query_start,'YYYY-MM-DD HH24:MI:SS'),''), \
                 COALESCE(TO_CHAR(state_change,'YYYY-MM-DD HH24:MI:SS'),''), \
                 COALESCE(wait_event_type,''), COALESCE(wait_event,''), \
                 ARRAY_TO_STRING(pg_blocking_pids(pid), ',') \
                 FROM pg_stat_activity WHERE pid = {sid}"
            ),
        }),
        (Engine::MySql, DetailTab::Session) => Ok(DetailSpec::SingleRowKv {
            labels: cols(&["Connection ID", "Utente", "Host", "Database", "Comando", "Tempo (s)", "Stato"]),
            sql: format!(
                "SELECT CAST(ID AS CHAR), COALESCE(USER,''), COALESCE(HOST,''), COALESCE(DB,''), \
                 COALESCE(COMMAND,''), CAST(COALESCE(TIME,0) AS CHAR), COALESCE(STATE,'') \
                 FROM information_schema.PROCESSLIST WHERE ID = {sid}"
            ),
        }),

        // ==================== 2. PROCESS ====================
        (Engine::Oracle, DetailTab::Process) => {
            let vs = ora_view(rac, "session");
            let vp = ora_view(rac, "process");
            let join_inst = if rac { " AND p.inst_id = s.inst_id" } else { "" };
            let f_inst = ora_inst_filter(rac, "s", inst);
            Ok(DetailSpec::SingleRowKv {
                labels: cols(&[
                    "SPID (OS PID)", "PID Oracle", "Nome processo", "Utente OS processo",
                    "Terminale", "Programma server", "TraceID", "PGA usata (MB)",
                    "PGA allocata (MB)", "PGA liberabile (MB)", "PGA massima (MB)",
                ]),
                sql: format!(
                    "SELECT NVL(p.spid,''), TO_CHAR(p.pid), NVL(p.pname,''), NVL(p.username,''), \
                     NVL(p.terminal,''), NVL(p.program,''), NVL(p.traceid,''), \
                     TO_CHAR(ROUND(NVL(p.pga_used_mem,0)/1048576, 2)), \
                     TO_CHAR(ROUND(NVL(p.pga_alloc_mem,0)/1048576, 2)), \
                     TO_CHAR(ROUND(NVL(p.pga_freeable_mem,0)/1048576, 2)), \
                     TO_CHAR(ROUND(NVL(p.pga_max_mem,0)/1048576, 2)) \
                     FROM {vs} s JOIN {vp} p ON p.addr = s.paddr{join_inst} \
                     WHERE s.sid = {sid}{f_inst}"
                ),
            })
        }
        (Engine::SqlServer, DetailTab::Process) => Ok(DetailSpec::SingleRowKv {
            labels: cols(&[
                "PID client (Host)", "Interfaccia client", "Versione client", "Trasporto rete",
                "Protocollo", "Indirizzo client", "Porta client", "Autenticazione",
                "Pacchetti letti", "Pacchetti scritti",
            ]),
            sql: format!(
                "SELECT ISNULL(CAST(s.host_process_id AS VARCHAR(20)),''), ISNULL(s.client_interface_name,''), \
                 CAST(s.client_version AS VARCHAR(20)), ISNULL(c.net_transport,''), ISNULL(c.protocol_type,''), \
                 ISNULL(c.client_net_address,''), ISNULL(CAST(c.client_tcp_port AS VARCHAR(20)),''), \
                 ISNULL(c.auth_scheme,''), ISNULL(CAST(c.num_reads AS VARCHAR(20)),'0'), \
                 ISNULL(CAST(c.num_writes AS VARCHAR(20)),'0') \
                 FROM sys.dm_exec_sessions s \
                 LEFT JOIN sys.dm_exec_connections c ON c.session_id = s.session_id \
                 WHERE s.session_id = {sid}"
            ),
        }),
        (Engine::Postgres, DetailTab::Process) => Ok(DetailSpec::SingleRowKv {
            labels: cols(&["PID backend", "Tipo backend", "Host client", "Porta client", "Avvio processo", "SSL"]),
            sql: format!(
                "SELECT a.pid::text, COALESCE(a.backend_type,''), COALESCE(HOST(a.client_addr),'local'), \
                 COALESCE(a.client_port::text,''), COALESCE(TO_CHAR(a.backend_start,'YYYY-MM-DD HH24:MI:SS'),''), \
                 COALESCE((SELECT CASE WHEN ssl THEN 'TLS (' || COALESCE(version,'') || ')' ELSE 'No' END FROM pg_stat_ssl s WHERE s.pid = a.pid), 'n/d') \
                 FROM pg_stat_activity a WHERE a.pid = {sid}"
            ),
        }),
        (Engine::MySql, DetailTab::Process) => Ok(DetailSpec::SingleRowKv {
            labels: cols(&["Thread ID", "OS Thread ID", "Tipo", "Nome thread", "Tipo connessione", "Host"]),
            sql: format!(
                "SELECT CAST(THREAD_ID AS CHAR), COALESCE(CAST(THREAD_OS_ID AS CHAR),''), \
                 COALESCE(TYPE,''), COALESCE(NAME,''), COALESCE(CONNECTION_TYPE,''), COALESCE(PROCESSLIST_HOST,'') \
                 FROM performance_schema.threads WHERE PROCESSLIST_ID = {sid}"
            ),
        }),

        // ==================== 3. I/O ====================
        (Engine::Oracle, DetailTab::Io) => {
            let vio = ora_view(rac, "sess_io");
            let f_inst = ora_inst_filter(rac, "io", inst);
            Ok(DetailSpec::SingleRowKv {
                labels: cols(&[
                    "Block Gets", "Consistent Gets", "Physical Reads",
                    "Block Changes", "Consistent Changes",
                ]),
                sql: format!(
                    "SELECT TO_CHAR(io.block_gets), TO_CHAR(io.consistent_gets), TO_CHAR(io.physical_reads), \
                     TO_CHAR(io.block_changes), TO_CHAR(io.consistent_changes) \
                     FROM {vio} io WHERE io.sid = {sid}{f_inst}"
                ),
            })
        }
        (Engine::SqlServer, DetailTab::Io) => Ok(DetailSpec::SingleRowKv {
            labels: cols(&[
                "Letture fisiche sessione", "Scritture sessione", "Letture logiche sessione",
                "Letture richiesta attiva", "Scritture richiesta attiva", "Letture logiche richiesta attiva",
            ]),
            sql: format!(
                "SELECT CAST(s.reads AS VARCHAR(30)), CAST(s.writes AS VARCHAR(30)), CAST(s.logical_reads AS VARCHAR(30)), \
                 ISNULL(CAST(r.reads AS VARCHAR(30)),'0'), ISNULL(CAST(r.writes AS VARCHAR(30)),'0'), \
                 ISNULL(CAST(r.logical_reads AS VARCHAR(30)),'0') \
                 FROM sys.dm_exec_sessions s \
                 LEFT JOIN sys.dm_exec_requests r ON r.session_id = s.session_id \
                 WHERE s.session_id = {sid}"
            ),
        }),
        (Engine::Postgres, DetailTab::Io) => Ok(DetailSpec::Grid {
            columns: cols(&["Oggetto I/O", "Contesto", "Letture", "Scritture", "Estensioni", "Hit"]),
            sql: "SELECT COALESCE(object,''), COALESCE(context,''), \
                  COALESCE(reads::text,'0'), COALESCE(writes::text,'0'), \
                  COALESCE(extends::text,'0'), COALESCE(hits::text,'0') \
                  FROM pg_stat_io WHERE COALESCE(reads,0) + COALESCE(writes,0) + COALESCE(hits,0) > 0 \
                  ORDER BY reads DESC LIMIT 100"
                .into(),
        }),
        (Engine::MySql, DetailTab::Io) => Ok(DetailSpec::SingleRowKv {
            labels: cols(&["Righe esaminate (stmt)", "Righe inviate (stmt)", "Righe toccate (stmt)", "Tabelle tmp disco", "Tabelle tmp RAM"]),
            sql: format!(
                "SELECT CAST(COALESCE(sc.ROWS_EXAMINED,0) AS CHAR), CAST(COALESCE(sc.ROWS_SENT,0) AS CHAR), \
                 CAST(COALESCE(sc.ROWS_AFFECTED,0) AS CHAR), CAST(COALESCE(sc.CREATED_TMP_DISK_TABLES,0) AS CHAR), \
                 CAST(COALESCE(sc.CREATED_TMP_TABLES,0) AS CHAR) \
                 FROM performance_schema.threads t \
                 LEFT JOIN performance_schema.events_statements_current sc ON sc.THREAD_ID = t.THREAD_ID \
                 WHERE t.PROCESSLIST_ID = {sid}"
            ),
        }),

        // ==================== 4. WAITS (SESSIONE) ====================
        (Engine::Oracle, DetailTab::Waits) => {
            let vse = ora_view(rac, "session_event");
            let f_inst = ora_inst_filter(rac, "e", inst);
            Ok(DetailSpec::Grid {
                columns: cols(&["Evento", "Classe", "Attese totali", "Timeout", "Tempo atteso (s)", "Media (ms)", "Max (ms)"]),
                sql: format!(
                    "SELECT e.event, NVL(e.wait_class,''), TO_CHAR(e.total_waits), TO_CHAR(e.total_timeouts), \
                     TO_CHAR(ROUND(e.time_waited / 100, 2)), TO_CHAR(ROUND(e.average_wait * 10, 2)), \
                     TO_CHAR(ROUND(e.max_wait * 10, 2)) \
                     FROM {vse} e WHERE e.sid = {sid}{f_inst} \
                     ORDER BY e.time_waited DESC FETCH FIRST 300 ROWS ONLY"
                ),
            })
        }
        (Engine::SqlServer, DetailTab::Waits) => Ok(DetailSpec::Grid {
            columns: cols(&["Tipo attesa", "Conteggio", "Tempo attesa (ms)", "Max (ms)", "Signal (ms)"]),
            sql: format!(
                "SELECT wait_type, CAST(waiting_tasks_count AS VARCHAR(20)), \
                 CAST(wait_time_ms AS VARCHAR(20)), CAST(max_wait_time_ms AS VARCHAR(20)), \
                 CAST(signal_wait_time_ms AS VARCHAR(20)) \
                 FROM sys.dm_exec_session_wait_stats WHERE session_id = {sid} \
                 ORDER BY wait_time_ms DESC"
            ),
        }),
        (Engine::Postgres, DetailTab::Waits) => Ok(DetailSpec::Grid {
            columns: cols(&["Tipo attesa", "Evento corrente", "Stato", "Secondi nello stato"]),
            sql: format!(
                "SELECT COALESCE(wait_event_type,'(nessuna)'), COALESCE(wait_event,'-'), COALESCE(state,''), \
                 COALESCE(EXTRACT(EPOCH FROM (clock_timestamp() - state_change))::bigint::text, '0') \
                 FROM pg_stat_activity WHERE pid = {sid}"
            ),
        }),
        (Engine::MySql, DetailTab::Waits) => Ok(DetailSpec::Grid {
            columns: cols(&["Evento", "Oggetto", "Operazione", "Durata (ms)"]),
            sql: format!(
                "SELECT w.EVENT_NAME, COALESCE(CONCAT(w.OBJECT_SCHEMA,'.',w.OBJECT_NAME),''), \
                 COALESCE(w.OPERATION,''), CAST(ROUND(w.TIMER_WAIT/1000000000, 3) AS CHAR) \
                 FROM performance_schema.events_waits_history w \
                 JOIN performance_schema.threads t ON t.THREAD_ID = w.THREAD_ID \
                 WHERE t.PROCESSLIST_ID = {sid} ORDER BY w.EVENT_ID DESC LIMIT 200"
            ),
        }),

        // ==================== 5. CURRENT STATEMENT ====================
        (Engine::Oracle, DetailTab::CurrentStatement) => {
            let vs = ora_view(rac, "session");
            let vt = ora_view(rac, "sqltext_with_newlines");
            let vp = ora_view(rac, "sql_plan");
            let vq = ora_view(rac, "sql");
            let f_s_inst = ora_inst_filter(rac, "s", inst);
            let f_t_inst = ora_inst_filter(rac, "t", inst);
            let f_p_inst = ora_inst_filter(rac, "p", inst);
            let f_q_inst = ora_inst_filter(rac, "q", inst);

            let sql_id_sub = format!(
                "(SELECT COALESCE(s.sql_id, s.prev_sql_id) FROM {vs} s WHERE s.sid = {sid}{f_s_inst} FETCH FIRST 1 ROWS ONLY)"
            );
            let child_sub = format!(
                "(SELECT CASE WHEN s.sql_id IS NOT NULL THEN NVL(s.sql_child_number, 0) ELSE NVL(s.prev_child_number, 0) END \
                 FROM {vs} s WHERE s.sid = {sid}{f_s_inst} FETCH FIRST 1 ROWS ONLY)"
            );

            Ok(DetailSpec::Statement {
                sql_text_query: format!(
                    "SELECT t.sql_text FROM {vt} t WHERE t.sql_id = {sql_id_sub}{f_t_inst} ORDER BY t.piece"
                ),
                plan_query: Some(PlanQueryKind::OracleSqlPlan(format!(
                    "SELECT TO_CHAR(p.id), NVL(TO_CHAR(p.parent_id),''), TO_CHAR(NVL(p.depth,0)), \
                     NVL(p.operation,''), NVL(p.options,''), NVL(p.object_owner,''), NVL(p.object_name,''), \
                     NVL(TO_CHAR(p.cost),''), NVL(TO_CHAR(p.bytes),''), NVL(TO_CHAR(p.cardinality),''), \
                     NVL(SUBSTR(p.access_predicates,1,250),''), NVL(SUBSTR(p.filter_predicates,1,250),'') \
                     FROM {vp} p \
                     WHERE p.sql_id = {sql_id_sub} AND p.child_number = {child_sub}{f_p_inst} \
                     ORDER BY p.id"
                ))),
                info_labels: cols(&[
                    "SQL ID", "Plan Hash Value", "Child Number", "Schema parsing", "Modalità optimizer",
                    "Esecuzioni", "Parse Calls", "Buffer Gets", "Disk Reads", "Righe elaborate",
                    "Tempo CPU (s)", "Tempo Elapsed (s)", "Ultima attività",
                ]),
                info_query: Some(format!(
                    "SELECT q.sql_id, TO_CHAR(q.plan_hash_value), TO_CHAR(q.child_number), \
                     NVL(q.parsing_schema_name,''), NVL(q.optimizer_mode,''), \
                     TO_CHAR(q.executions), TO_CHAR(q.parse_calls), TO_CHAR(q.buffer_gets), \
                     TO_CHAR(q.disk_reads), TO_CHAR(q.rows_processed), \
                     TO_CHAR(ROUND(q.cpu_time/1000000, 3)), TO_CHAR(ROUND(q.elapsed_time/1000000, 3)), \
                     NVL(TO_CHAR(q.last_active_time, 'YYYY-MM-DD HH24:MI:SS'), '') \
                     FROM {vq} q \
                     WHERE q.sql_id = {sql_id_sub} AND q.child_number = {child_sub}{f_q_inst} \
                     FETCH FIRST 1 ROWS ONLY"
                )),
                no_plan_note: None,
            })
        }
        (Engine::SqlServer, DetailTab::CurrentStatement) => Ok(DetailSpec::Statement {
            sql_text_query: format!(
                "SELECT ISNULL(st.text, '') \
                 FROM sys.dm_exec_sessions s \
                 LEFT JOIN sys.dm_exec_requests r ON r.session_id = s.session_id \
                 LEFT JOIN sys.dm_exec_connections c ON c.session_id = s.session_id \
                 OUTER APPLY sys.dm_exec_sql_text(COALESCE(r.sql_handle, c.most_recent_sql_handle)) st \
                 WHERE s.session_id = {sid}"
            ),
            plan_query: Some(PlanQueryKind::SqlServerXml(format!(
                "SELECT ISNULL(CAST(qp.query_plan AS NVARCHAR(MAX)), '') \
                 FROM sys.dm_exec_requests r \
                 OUTER APPLY sys.dm_exec_query_plan(r.plan_handle) qp \
                 WHERE r.session_id = {sid}"
            ))),
            info_labels: cols(&[
                "Comando", "Stato", "Durata totale (ms)", "CPU (ms)", "Letture logiche",
                "Letture fisiche", "Scritture", "Percentuale completata", "Tipo attesa",
            ]),
            info_query: Some(format!(
                "SELECT ISNULL(r.command,''), ISNULL(r.status,''), CAST(r.total_elapsed_time AS VARCHAR(20)), \
                 CAST(r.cpu_time AS VARCHAR(20)), CAST(r.logical_reads AS VARCHAR(20)), \
                 CAST(r.reads AS VARCHAR(20)), CAST(r.writes AS VARCHAR(20)), \
                 CAST(ROUND(r.percent_complete, 1) AS VARCHAR(20)), ISNULL(r.wait_type,'') \
                 FROM sys.dm_exec_requests r WHERE r.session_id = {sid}"
            )),
            no_plan_note: None,
        }),
        (Engine::Postgres, DetailTab::CurrentStatement) => Ok(DetailSpec::Statement {
            sql_text_query: format!("SELECT COALESCE(query, '') FROM pg_stat_activity WHERE pid = {sid}"),
            plan_query: None,
            info_labels: cols(&["Stato", "Inizio query", "Durata query (s)", "Evento attesa", "Database", "Applicazione"]),
            info_query: Some(format!(
                "SELECT COALESCE(state,''), COALESCE(TO_CHAR(query_start,'YYYY-MM-DD HH24:MI:SS'),''), \
                 COALESCE(EXTRACT(EPOCH FROM (clock_timestamp() - query_start))::numeric(12,2)::text, '0'), \
                 COALESCE(wait_event_type || ': ' || wait_event, ''), COALESCE(datname,''), COALESCE(application_name,'') \
                 FROM pg_stat_activity WHERE pid = {sid}"
            )),
            no_plan_note: Some(
                tr("PostgreSQL non espone il piano in cache di un'altra sessione senza eseguire EXPLAIN: usa «Inserisci nell'editor» per analizzare la query in sicurezza.")
                    .into(),
            ),
        }),
        (Engine::MySql, DetailTab::CurrentStatement) => Ok(DetailSpec::Statement {
            sql_text_query: format!("SELECT COALESCE(INFO, '') FROM information_schema.PROCESSLIST WHERE ID = {sid}"),
            plan_query: None,
            info_labels: cols(&["Comando", "Stato", "Tempo (s)", "Database", "Host"]),
            info_query: Some(format!(
                "SELECT COALESCE(COMMAND,''), COALESCE(STATE,''), CAST(COALESCE(TIME,0) AS CHAR), \
                 COALESCE(DB,''), COALESCE(HOST,'') \
                 FROM information_schema.PROCESSLIST WHERE ID = {sid}"
            )),
            no_plan_note: Some(
                tr("MySQL non espone il piano in cache di un'altra sessione senza eseguire EXPLAIN: usa «Inserisci nell'editor» per analizzare la query in sicurezza.")
                    .into(),
            ),
        }),

        // ==================== 6. OPEN CURSORS ====================
        (Engine::Oracle, DetailTab::OpenCursors) => {
            let vc = ora_view(rac, "open_cursor");
            let f_inst = ora_inst_filter(rac, "c", inst);
            Ok(DetailSpec::Grid {
                columns: cols(&["SQL ID", "Utente", "Testo SQL (anteprima)"]),
                sql: format!(
                    "SELECT NVL(c.sql_id,''), NVL(c.user_name,''), NVL(c.sql_text,'') \
                     FROM {vc} c WHERE c.sid = {sid}{f_inst} \
                     ORDER BY c.sql_text FETCH FIRST 500 ROWS ONLY"
                ),
            })
        }
        (Engine::SqlServer, DetailTab::OpenCursors) => Ok(DetailSpec::Grid {
            columns: cols(&["Nome cursore", "Proprietà", "Aperto", "Fetch status", "Righe lette", "Istruzione"]),
            sql: format!(
                "SELECT ISNULL(c.name,''), ISNULL(c.properties,''), \
                 CASE WHEN c.is_open = 1 THEN 'YES' ELSE 'NO' END, \
                 CAST(c.fetch_status AS VARCHAR(20)), CAST(c.fetch_buffer_size AS VARCHAR(20)), \
                 ISNULL(SUBSTRING(st.text, 1, 200), '') \
                 FROM sys.dm_exec_cursors({sid}) c \
                 OUTER APPLY sys.dm_exec_sql_text(c.sql_handle) st"
            ),
        }),
        (Engine::Postgres, DetailTab::OpenCursors) => Ok(DetailSpec::Grid {
            columns: cols(&["Nota"]),
            sql: "SELECT 'pg_cursors mostra solo i cursori della sessione corrente in PostgreSQL'".into(),
        }),
        (Engine::MySql, DetailTab::OpenCursors) => Ok(DetailSpec::Grid {
            columns: cols(&["Statement", "Testo SQL", "Righe esaminate"]),
            sql: format!(
                "SELECT COALESCE(ps.STATEMENT_NAME,''), COALESCE(ps.SQL_TEXT,''), CAST(ps.SUM_ROWS_EXAMINED AS CHAR) \
                 FROM performance_schema.prepared_statements_instances ps \
                 JOIN performance_schema.threads t ON t.THREAD_ID = ps.OWNER_THREAD_ID \
                 WHERE t.PROCESSLIST_ID = {sid}"
            ),
        }),

        // ==================== 7. ACCESS ====================
        (Engine::Oracle, DetailTab::Access) => {
            let va = ora_view(rac, "access");
            let f_inst = ora_inst_filter(rac, "a", inst);
            Ok(DetailSpec::Grid {
                columns: cols(&["Schema", "Oggetto", "Tipo"]),
                sql: format!(
                    "SELECT NVL(a.owner,''), NVL(a.object,''), NVL(a.type,'') \
                     FROM {va} a WHERE a.sid = {sid}{f_inst} \
                     ORDER BY a.owner, a.object FETCH FIRST 500 ROWS ONLY"
                ),
            })
        }
        (Engine::SqlServer, DetailTab::Access) => Ok(DetailSpec::Grid {
            columns: cols(&["Database", "Tipo risorsa", "Modalità", "Stato"]),
            sql: format!(
                "SELECT DISTINCT ISNULL(DB_NAME(resource_database_id),''), resource_type, request_mode, request_status \
                 FROM sys.dm_tran_locks WHERE request_session_id = {sid}"
            ),
        }),
        (Engine::Postgres, DetailTab::Access) => Ok(DetailSpec::Grid {
            columns: cols(&["Relazione / Oggetto", "Tipo lock", "Modalità", "Concesso"]),
            sql: format!(
                "SELECT COALESCE(relation::regclass::text, locktype), locktype, mode, \
                 CASE WHEN granted THEN 'YES' ELSE 'WAIT' END \
                 FROM pg_locks WHERE pid = {sid} ORDER BY 1"
            ),
        }),
        (Engine::MySql, DetailTab::Access) => Ok(DetailSpec::Grid {
            columns: cols(&["Schema", "Oggetto", "Tipo", "Operazione"]),
            sql: format!(
                "SELECT DISTINCT COALESCE(w.OBJECT_SCHEMA,''), COALESCE(w.OBJECT_NAME,''), \
                 COALESCE(w.OBJECT_TYPE,''), COALESCE(w.OPERATION,'') \
                 FROM performance_schema.events_waits_history w \
                 JOIN performance_schema.threads t ON t.THREAD_ID = w.THREAD_ID \
                 WHERE t.PROCESSLIST_ID = {sid} AND w.OBJECT_NAME IS NOT NULL LIMIT 200"
            ),
        }),

        // ==================== 8. LOCKS (SESSIONE) ====================
        (Engine::Oracle, DetailTab::Locks) => {
            let vl = ora_view(rac, "lock");
            let f_inst = ora_inst_filter(rac, "l", inst);
            Ok(DetailSpec::Grid {
                columns: cols(&["Tipo", "Modo tenuto", "Richiesto", "Bloccante", "Oggetto / ID1", "ID2", "Tempo (s)"]),
                sql: format!(
                    "SELECT l.type, \
                     DECODE(l.lmode,0,'None',1,'Null',2,'Row-S (SS)',3,'Row-X (SX)',4,'Share',5,'S/Row-X (SSX)',6,'Exclusive',TO_CHAR(l.lmode)), \
                     DECODE(l.request,0,'None',1,'Null',2,'Row-S',3,'Row-X',4,'Share',5,'S/Row-X',6,'Exclusive',TO_CHAR(l.request)), \
                     DECODE(l.block,0,'No',1,'Blocking','Global'), \
                     NVL(o.owner || '.' || o.object_name, TO_CHAR(l.id1)), \
                     TO_CHAR(l.id2), TO_CHAR(l.ctime) \
                     FROM {vl} l \
                     LEFT JOIN all_objects o ON l.type = 'TM' AND o.object_id = l.id1 \
                     WHERE l.sid = {sid}{f_inst} ORDER BY l.block DESC, l.ctime DESC"
                ),
            })
        }
        (Engine::SqlServer, DetailTab::Locks) => Ok(DetailSpec::Grid {
            columns: cols(&["Tipo risorsa", "Database", "Descrizione", "Modalità", "Stato"]),
            sql: format!(
                "SELECT resource_type, ISNULL(DB_NAME(resource_database_id),''), \
                 ISNULL(resource_description,''), request_mode, request_status \
                 FROM sys.dm_tran_locks WHERE request_session_id = {sid}"
            ),
        }),
        (Engine::Postgres, DetailTab::Locks) => Ok(DetailSpec::Grid {
            columns: cols(&["Tipo lock", "Relazione", "Modalità", "Concesso", "Virtual XID"]),
            sql: format!(
                "SELECT locktype, COALESCE(relation::regclass::text,''), mode, \
                 CASE WHEN granted THEN 'YES' ELSE 'WAIT' END, COALESCE(virtualxid,'') \
                 FROM pg_locks WHERE pid = {sid}"
            ),
        }),
        (Engine::MySql, DetailTab::Locks) => Ok(DetailSpec::Grid {
            columns: cols(&["Schema", "Tabella", "Indice", "Tipo", "Modalità", "Stato"]),
            sql: format!(
                "SELECT COALESCE(dl.OBJECT_SCHEMA,''), COALESCE(dl.OBJECT_NAME,''), \
                 COALESCE(dl.INDEX_NAME,''), COALESCE(dl.LOCK_TYPE,''), \
                 COALESCE(dl.LOCK_MODE,''), COALESCE(dl.LOCK_STATUS,'') \
                 FROM performance_schema.data_locks dl \
                 JOIN performance_schema.threads t ON t.THREAD_ID = dl.THREAD_ID \
                 WHERE t.PROCESSLIST_ID = {sid}"
            ),
        }),

        // ==================== 9. RBS / UNDO (SESSIONE) ====================
        (Engine::Oracle, DetailTab::RbsUsage) => {
            let vt = ora_view(rac, "transaction");
            let vs = ora_view(rac, "session");
            let join_inst = if rac { " AND s.inst_id = t.inst_id" } else { "" };
            let f_inst = ora_inst_filter(rac, "s", inst);
            Ok(DetailSpec::Grid {
                columns: cols(&["Segmento Undo", "Stato", "Inizio", "Blocchi Undo", "Record Undo", "Log IO", "Phy IO", "CR Get"]),
                sql: format!(
                    "SELECT NVL(r.name, TO_CHAR(t.xidusn)), NVL(t.status,''), NVL(t.start_time,''), \
                     TO_CHAR(t.used_ublk), TO_CHAR(t.used_urec), TO_CHAR(t.log_io), \
                     TO_CHAR(t.phy_io), TO_CHAR(t.cr_get) \
                     FROM {vt} t \
                     JOIN {vs} s ON s.saddr = t.ses_addr{join_inst} \
                     LEFT JOIN v$rollname r ON r.usn = t.xidusn \
                     WHERE s.sid = {sid}{f_inst}"
                ),
            })
        }
        (Engine::SqlServer, DetailTab::RbsUsage) => Ok(DetailSpec::Grid {
            columns: cols(&["Transaction ID", "Database", "Log usato (KB)", "Record log", "Inizio"]),
            sql: format!(
                "SELECT CAST(dt.transaction_id AS VARCHAR(30)), ISNULL(DB_NAME(dt.database_id),''), \
                 CAST(dt.database_transaction_log_bytes_used / 1024 AS VARCHAR(30)), \
                 CAST(dt.database_transaction_log_record_count AS VARCHAR(30)), \
                 ISNULL(CONVERT(VARCHAR(19), dt.database_transaction_begin_time, 120), '') \
                 FROM sys.dm_tran_session_transactions st \
                 JOIN sys.dm_tran_database_transactions dt ON dt.transaction_id = st.transaction_id \
                 WHERE st.session_id = {sid}"
            ),
        }),
        (Engine::Postgres, DetailTab::RbsUsage) => Ok(DetailSpec::Grid {
            columns: cols(&["XID", "Xmin", "Inizio transazione", "Stato"]),
            sql: format!(
                "SELECT COALESCE(backend_xid::text,'-'), COALESCE(backend_xmin::text,'-'), \
                 COALESCE(TO_CHAR(xact_start,'YYYY-MM-DD HH24:MI:SS'),'-'), COALESCE(state,'') \
                 FROM pg_stat_activity WHERE pid = {sid} AND xact_start IS NOT NULL"
            ),
        }),
        (Engine::MySql, DetailTab::RbsUsage) => Ok(DetailSpec::Grid {
            columns: cols(&["ID Transazione", "Stato", "Righe modificate", "Righe bloccate", "Inizio"]),
            sql: format!(
                "SELECT trx_id, trx_state, CAST(trx_rows_modified AS CHAR), \
                 CAST(trx_rows_locked AS CHAR), CAST(trx_started AS CHAR) \
                 FROM information_schema.innodb_trx WHERE trx_mysql_thread_id = {sid}"
            ),
        }),

        // ==================== 10. LONG OPS ====================
        (Engine::Oracle, DetailTab::LongOps) => {
            let vlo = ora_view(rac, "session_longops");
            let f_inst = ora_inst_filter(rac, "lo", inst);
            let f_ser = if serial > 0 { format!(" AND lo.serial# = {serial}") } else { String::new() };
            Ok(DetailSpec::LongOps {
                sql: format!(
                    "SELECT NVL(lo.opname,''), NVL(lo.target,''), TO_CHAR(NVL(lo.sofar,0)), \
                     TO_CHAR(NVL(lo.totalwork,0)), NVL(lo.units,''), \
                     TO_CHAR(NVL(lo.elapsed_seconds,0)), TO_CHAR(NVL(lo.time_remaining,0)), \
                     NVL(lo.message,'') \
                     FROM {vlo} lo WHERE lo.sid = {sid}{f_ser}{f_inst} \
                     ORDER BY lo.start_time DESC FETCH FIRST 100 ROWS ONLY"
                ),
            })
        }
        (Engine::SqlServer, DetailTab::LongOps) => Ok(DetailSpec::LongOps {
            sql: format!(
                "SELECT ISNULL(r.command,''), ISNULL(DB_NAME(r.database_id),''), \
                 CAST(ROUND(r.percent_complete, 2) AS VARCHAR(20)), '100', '%', \
                 CAST(r.total_elapsed_time / 1000 AS VARCHAR(20)), \
                 CAST(r.estimated_completion_time / 1000 AS VARCHAR(20)), \
                 ISNULL(r.wait_type, '') \
                 FROM sys.dm_exec_requests r WHERE r.session_id = {sid}"
            ),
        }),
        (Engine::Postgres, DetailTab::LongOps) => Ok(DetailSpec::LongOps {
            sql: format!(
                "SELECT 'VACUUM', COALESCE(relid::regclass::text,''), heap_blks_scanned::text, \
                 GREATEST(heap_blks_total, 1)::text, 'blocks', '0', '0', COALESCE(phase,'') \
                 FROM pg_stat_progress_vacuum WHERE pid = {sid} \
                 UNION ALL \
                 SELECT 'CREATE INDEX', COALESCE(relid::regclass::text,''), blocks_done::text, \
                 GREATEST(blocks_total, 1)::text, 'blocks', '0', '0', COALESCE(phase,'') \
                 FROM pg_stat_progress_create_index WHERE pid = {sid}"
            ),
        }),
        (Engine::MySql, DetailTab::LongOps) => Ok(DetailSpec::LongOps {
            sql: format!(
                "SELECT st.EVENT_NAME, '', CAST(COALESCE(st.WORK_COMPLETED,0) AS CHAR), \
                 CAST(COALESCE(st.WORK_ESTIMATED,0) AS CHAR), 'steps', \
                 CAST(ROUND(COALESCE(st.TIMER_WAIT,0)/1000000000000, 0) AS CHAR), '0', '' \
                 FROM performance_schema.events_stages_current st \
                 JOIN performance_schema.threads t ON t.THREAD_ID = st.THREAD_ID \
                 WHERE t.PROCESSLIST_ID = {sid} AND st.WORK_ESTIMATED IS NOT NULL"
            ),
        }),

        // ==================== 11. STATISTICS ====================
        (Engine::Oracle, DetailTab::Statistics) => {
            let vss = ora_view(rac, "sesstat");
            let f_inst = ora_inst_filter(rac, "s", inst);
            Ok(DetailSpec::Grid {
                columns: cols(&["Statistica", "Valore"]),
                sql: format!(
                    "SELECT n.name, TO_CHAR(s.value) \
                     FROM {vss} s JOIN v$statname n ON n.statistic# = s.statistic# \
                     WHERE s.sid = {sid}{f_inst} AND s.value <> 0 \
                     ORDER BY n.name"
                ),
            })
        }
        (Engine::SqlServer, DetailTab::Statistics) => Ok(DetailSpec::TwoColKv {
            sql: format!(
                "SELECT 'CPU Time (ms)', CAST(cpu_time AS VARCHAR(30)) FROM sys.dm_exec_sessions WHERE session_id = {sid} \
                 UNION ALL SELECT 'Memory Usage (KB)', CAST(memory_usage * 8 AS VARCHAR(30)) FROM sys.dm_exec_sessions WHERE session_id = {sid} \
                 UNION ALL SELECT 'Physical Reads', CAST(reads AS VARCHAR(30)) FROM sys.dm_exec_sessions WHERE session_id = {sid} \
                 UNION ALL SELECT 'Writes', CAST(writes AS VARCHAR(30)) FROM sys.dm_exec_sessions WHERE session_id = {sid} \
                 UNION ALL SELECT 'Logical Reads', CAST(logical_reads AS VARCHAR(30)) FROM sys.dm_exec_sessions WHERE session_id = {sid} \
                 UNION ALL SELECT 'Row Count', CAST(row_count AS VARCHAR(30)) FROM sys.dm_exec_sessions WHERE session_id = {sid} \
                 UNION ALL SELECT 'Open Transactions', CAST(open_transaction_count AS VARCHAR(30)) FROM sys.dm_exec_sessions WHERE session_id = {sid}"
            ),
        }),
        (Engine::Postgres, DetailTab::Statistics) => Ok(DetailSpec::Grid {
            columns: cols(&["Metrica Database", "Valore"]),
            sql: format!(
                "SELECT 'xact_commit', d.xact_commit::text FROM pg_stat_database d JOIN pg_stat_activity a ON a.datid = d.datid WHERE a.pid = {sid} \
                 UNION ALL SELECT 'xact_rollback', d.xact_rollback::text FROM pg_stat_database d JOIN pg_stat_activity a ON a.datid = d.datid WHERE a.pid = {sid} \
                 UNION ALL SELECT 'blks_read', d.blks_read::text FROM pg_stat_database d JOIN pg_stat_activity a ON a.datid = d.datid WHERE a.pid = {sid} \
                 UNION ALL SELECT 'blks_hit', d.blks_hit::text FROM pg_stat_database d JOIN pg_stat_activity a ON a.datid = d.datid WHERE a.pid = {sid} \
                 UNION ALL SELECT 'tup_returned', d.tup_returned::text FROM pg_stat_database d JOIN pg_stat_activity a ON a.datid = d.datid WHERE a.pid = {sid} \
                 UNION ALL SELECT 'tup_inserted', d.tup_inserted::text FROM pg_stat_database d JOIN pg_stat_activity a ON a.datid = d.datid WHERE a.pid = {sid} \
                 UNION ALL SELECT 'tup_updated', d.tup_updated::text FROM pg_stat_database d JOIN pg_stat_activity a ON a.datid = d.datid WHERE a.pid = {sid} \
                 UNION ALL SELECT 'tup_deleted', d.tup_deleted::text FROM pg_stat_database d JOIN pg_stat_activity a ON a.datid = d.datid WHERE a.pid = {sid}"
            ),
        }),
        (Engine::MySql, DetailTab::Statistics) => Ok(DetailSpec::Grid {
            columns: cols(&["Variabile di stato", "Valore"]),
            sql: format!(
                "SELECT st.VARIABLE_NAME, COALESCE(st.VARIABLE_VALUE,'') \
                 FROM performance_schema.status_by_thread st \
                 JOIN performance_schema.threads t ON t.THREAD_ID = st.THREAD_ID \
                 WHERE t.PROCESSLIST_ID = {sid} AND st.VARIABLE_VALUE <> '0' AND st.VARIABLE_VALUE <> '' \
                 ORDER BY st.VARIABLE_NAME LIMIT 500"
            ),
        }),

        _ => Err(unsupported_reason(engine).into()),
    }
}

// ============================================================================
// Parser di risultati: Piano Oracle, Piano XML SQL Server, Long Ops
// ============================================================================

/// Ricostruisce l'albero del piano da righe `(G)V$SQL_PLAN`:
/// `0:id, 1:parent_id, 2:depth, 3:operation, 4:options, 5:owner, 6:object_name,
///  7:cost, 8:bytes, 9:cardinality, 10:access_predicates, 11:filter_predicates`
pub fn parse_oracle_plan(rows: &[Vec<String>]) -> Vec<PlanNode> {
    let mut nodes: Vec<PlanNode> = Vec::with_capacity(rows.len());
    let mut parents_with_children: HashSet<i64> = HashSet::new();

    for r in rows {
        let c = |i: usize| r.get(i).map(String::as_str).unwrap_or("").trim();
        let Ok(id) = c(0).parse::<i64>() else { continue };
        let parent_id = c(1).parse::<i64>().ok();
        if let Some(pid) = parent_id {
            parents_with_children.insert(pid);
        }
        let depth = c(2).parse::<usize>().unwrap_or(0);
        let owner = c(5);
        let obj = c(6);
        let object = if !owner.is_empty() && !obj.is_empty() {
            format!("{owner}.{obj}")
        } else {
            obj.to_string()
        };
        let acc = c(10);
        let flt = c(11);
        let predicates = match (acc.is_empty(), flt.is_empty()) {
            (true, true) => String::new(),
            (false, true) => format!("Access: {acc}"),
            (true, false) => format!("Filter: {flt}"),
            (false, false) => format!("Access: {acc} | Filter: {flt}"),
        };
        nodes.push(PlanNode {
            id,
            parent_id,
            depth,
            operation: c(3).to_string(),
            options: c(4).to_string(),
            object,
            cost: c(7).to_string(),
            bytes: c(8).to_string(),
            cardinality: c(9).to_string(),
            predicates,
            has_children: false,
        });
    }

    // Ricalcola profondità coerente se il driver non popola `depth` (es. tutti 0).
    let all_zero = nodes.len() > 1 && nodes.iter().skip(1).all(|n| n.depth == 0);
    if all_zero {
        let mut depth_by_id: HashMap<i64, usize> = HashMap::new();
        for n in &mut nodes {
            let d = n.parent_id.and_then(|p| depth_by_id.get(&p).map(|pd| pd + 1)).unwrap_or(0);
            n.depth = d;
            depth_by_id.insert(n.id, d);
        }
    }
    for n in &mut nodes {
        n.has_children = parents_with_children.contains(&n.id);
    }
    nodes
}

/// Estrae l'albero degli operatori `RelOp` da un documento XML `ShowPlanXML` di SQL Server.
pub fn parse_sqlserver_plan_xml(xml: &str) -> Vec<PlanNode> {
    let trimmed = xml.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    let Ok(doc) = roxmltree::Document::parse(trimmed) else {
        return Vec::new();
    };
    let mut nodes = Vec::new();
    let mut next_id = 0i64;
    fn walk(el: roxmltree::Node<'_, '_>, parent_relop: Option<i64>, depth: usize, next_id: &mut i64, out: &mut Vec<PlanNode>) {
        if el.is_element() && el.tag_name().name() == "RelOp" {
            let id = el.attribute("NodeId").and_then(|s| s.parse::<i64>().ok()).unwrap_or_else(|| {
                let v = *next_id;
                *next_id += 1;
                v
            });
            let phys = el.attribute("PhysicalOp").unwrap_or("RelOp").to_string();
            let logi = el.attribute("LogicalOp").unwrap_or("").to_string();
            let options = if logi.is_empty() || logi == phys { String::new() } else { format!("({logi})") };
            let cost = el
                .attribute("EstimatedTotalSubtreeCost")
                .and_then(|v| v.parse::<f64>().ok())
                .map(|f| format!("{f:.4}"))
                .unwrap_or_default();
            let card = el
                .attribute("EstimateRows")
                .and_then(|v| v.parse::<f64>().ok())
                .map(|f| format!("{f:.0}"))
                .unwrap_or_default();
            let bytes = el
                .attribute("AvgRowSize")
                .and_then(|v| v.parse::<f64>().ok())
                .map(|f| format!("{f:.0}"))
                .unwrap_or_default();
            // Oggetto diretto del RelOp (senza scendere nei RelOp figli).
            let object = el
                .children()
                .filter(|c| c.is_element() && c.tag_name().name() != "RelOp")
                .flat_map(|c| c.descendants())
                .find(|d| d.is_element() && d.tag_name().name() == "Object")
                .map(|obj| {
                    let schema = obj.attribute("Schema").unwrap_or("").trim_matches(['[', ']']);
                    let table = obj.attribute("Table").unwrap_or("").trim_matches(['[', ']']);
                    let index = obj.attribute("Index").unwrap_or("").trim_matches(['[', ']']);
                    let mut s = String::new();
                    if !schema.is_empty() {
                        s.push_str(schema);
                        s.push('.');
                    }
                    s.push_str(table);
                    if !index.is_empty() {
                        s.push_str(" (");
                        s.push_str(index);
                        s.push(')');
                    }
                    s
                })
                .unwrap_or_default();

            let idx = out.len();
            out.push(PlanNode {
                id,
                parent_id: parent_relop,
                depth,
                operation: phys,
                options,
                object,
                cost,
                bytes,
                cardinality: card,
                predicates: String::new(),
                has_children: false,
            });
            let before = out.len();
            for child in el.children().filter(|c| c.is_element()) {
                walk(child, Some(id), depth + 1, next_id, out);
            }
            if out.len() > before {
                out[idx].has_children = true;
            }
        } else {
            for child in el.children().filter(|c| c.is_element()) {
                walk(child, parent_relop, depth, next_id, out);
            }
        }
    }
    walk(doc.root_element(), None, 0, &mut next_id, &mut nodes);
    nodes
}

/// Converte le righe di `DetailSpec::LongOps` in [`LongOpRow`].
pub fn parse_long_ops(rows: &[Vec<String>]) -> Vec<LongOpRow> {
    rows.iter()
        .map(|r| {
            let c = |i: usize| r.get(i).map(String::as_str).unwrap_or("").trim();
            let sofar = c(2).parse::<f64>().unwrap_or(0.0);
            let totalwork = c(3).parse::<f64>().unwrap_or(0.0);
            let pct = if totalwork > 0.0 {
                ((sofar / totalwork) * 100.0).clamp(0.0, 100.0) as f32
            } else {
                0.0
            };
            LongOpRow {
                opname: c(0).to_string(),
                target: c(1).to_string(),
                sofar,
                totalwork,
                pct,
                units: c(4).to_string(),
                elapsed_secs: c(5).parse::<i64>().unwrap_or(0),
                remaining_secs: c(6).parse::<i64>().unwrap_or(0),
                message: c(7).to_string(),
            }
        })
        .collect()
}

/// Genera un comando `EXPLAIN` sicuro (commentato se la query non inizia con `SELECT`/`WITH`)
/// da inserire nell'editor SQL accanto.
pub fn editor_explain_snippet(engine: Engine, sql: &str) -> String {
    let trimmed = sql.trim().trim_end_matches(';');
    if trimmed.is_empty() {
        return String::new();
    }
    let first = trimmed.split_whitespace().next().unwrap_or("").to_ascii_uppercase();
    let read_only = matches!(first.as_str(), "SELECT" | "WITH");
    if !read_only {
        return format!("-- {}\n{trimmed};\n", fill("Query della sessione (verifica prima di eseguire EXPLAIN su {})", &[&first]));
    }
    match engine {
        Engine::Oracle => format!("EXPLAIN PLAN FOR\n{trimmed};\nSELECT * FROM TABLE(DBMS_XPLAN.DISPLAY);\n"),
        Engine::Postgres => format!("EXPLAIN (COSTS, VERBOSE, FORMAT TEXT)\n{trimmed};\n"),
        Engine::MySql => format!("EXPLAIN\n{trimmed};\n"),
        Engine::SqlServer => format!("SET SHOWPLAN_TEXT ON;\nGO\n{trimmed};\nGO\nSET SHOWPLAN_TEXT OFF;\n"),
        _ => format!("{trimmed};\n"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_row(sid: i64, user: &str, prog: &str, status: &str, blocking: Option<i64>) -> SessionRow {
        SessionRow {
            key: SessionKey { sid, serial: 100, inst_id: 1, ..Default::default() },
            username: user.into(),
            program: prog.into(),
            machine: "app-srv-01".into(),
            osuser: "svc".into(),
            server: "DEDICATED".into(),
            status: SessionStatus::from_raw(status, blocking, false),
            status_raw: status.into(),
            blocking_sid: blocking,
            ..Default::default()
        }
    }

    #[test]
    fn groups_by_program_and_counts_active_and_blocked() {
        let rows = vec![
            sample_row(10, "APP", "JDBC Thin Client", "INACTIVE", None),
            sample_row(20, "APP", "JDBC Thin Client", "ACTIVE", None),
            sample_row(30, "HR", "Toad.exe", "ACTIVE", Some(20)),
        ];
        let tree = build_tree(&rows, "", false, GroupBy::Program, &HashSet::new());
        assert_eq!(tree.len(), 5);
        assert_eq!(
            tree[0],
            TreeRow::Group {
                name: "JDBC Thin Client".into(),
                count: 2,
                active: 1,
                blocked: 0,
                expanded: true
            }
        );
        // La sessione ACTIVE viene ordinata prima di quella INACTIVE dentro il gruppo.
        assert_eq!(tree[1], TreeRow::Session { index: 1, indented: true });
        assert_eq!(tree[2], TreeRow::Session { index: 0, indented: true });
        assert_eq!(
            tree[3],
            TreeRow::Group {
                name: "Toad.exe".into(),
                count: 1,
                active: 0,
                blocked: 1,
                expanded: true
            }
        );
    }

    #[test]
    fn collapsed_group_and_active_filter() {
        let rows = vec![
            sample_row(10, "APP", "JDBC Thin Client", "INACTIVE", None),
            sample_row(20, "APP", "JDBC Thin Client", "ACTIVE", None),
        ];
        let mut collapsed = HashSet::new();
        collapsed.insert("JDBC Thin Client".to_string());
        let tree = build_tree(&rows, "", true, GroupBy::Program, &collapsed);
        assert_eq!(
            tree,
            vec![TreeRow::Group {
                name: "JDBC Thin Client".into(),
                count: 1,
                active: 1,
                blocked: 0,
                expanded: false
            }]
        );
    }

    #[test]
    fn kill_sql_validates_and_formats_all_engines() {
        let key = SessionKey { sid: 1859, serial: 4412, inst_id: 2, ..Default::default() };
        assert_eq!(
            kill_sql(Engine::Oracle, KillKind::KillImmediate, &key, true).unwrap(),
            "ALTER SYSTEM KILL SESSION '1859,4412,@2' IMMEDIATE"
        );
        assert_eq!(
            kill_sql(Engine::Oracle, KillKind::DisconnectOrCancel, &key, false).unwrap(),
            "ALTER SYSTEM DISCONNECT SESSION '1859,4412' POST_TRANSACTION"
        );
        assert_eq!(kill_sql(Engine::SqlServer, KillKind::KillImmediate, &key, false).unwrap(), "KILL 1859");
        assert_eq!(
            kill_sql(Engine::Postgres, KillKind::DisconnectOrCancel, &key, false).unwrap(),
            "SELECT pg_cancel_backend(1859)"
        );
        assert_eq!(
            kill_sql(Engine::MySql, KillKind::KillImmediate, &key, false).unwrap(),
            "KILL CONNECTION 1859"
        );
        let bad = SessionKey { sid: 0, ..Default::default() };
        assert!(kill_sql(Engine::Oracle, KillKind::KillImmediate, &bad, false).is_err());
    }

    #[test]
    fn oracle_plan_tree_and_collapse() {
        let raw = vec![
            vec!["0".into(), "".into(), "0".into(), "SELECT STATEMENT".into(), "".into(), "".into(), "".into(), "42".into(), "".into(), "".into(), "".into(), "".into()],
            vec!["1".into(), "0".into(), "1".into(), "HASH JOIN".into(), "".into(), "".into(), "".into(), "42".into(), "1024".into(), "10".into(), "\"A\".\"ID\"=\"B\".\"ID\"".into(), "".into()],
            vec!["2".into(), "1".into(), "2".into(), "TABLE ACCESS".into(), "FULL".into(), "HR".into(), "EMP".into(), "20".into(), "512".into(), "10".into(), "".into(), "".into()],
        ];
        let plan = parse_oracle_plan(&raw);
        assert_eq!(plan.len(), 3);
        assert!(plan[0].has_children);
        assert!(plan[1].has_children);
        assert!(!plan[2].has_children);
        assert_eq!(plan[2].display_step(), "TABLE ACCESS FULL  [HR.EMP]");

        let mut collapsed = HashSet::new();
        collapsed.insert(1);
        assert_eq!(visible_plan_nodes(&plan, &collapsed), vec![0, 1]);
    }

    #[test]
    fn sqlserver_showplan_xml_parses_relop_hierarchy() {
        let xml = r#"
        <ShowPlanXML xmlns="http://schemas.microsoft.com/sqlserver/2004/07/showplan">
          <BatchSequence><Batch><Statements><StmtSimple>
            <QueryPlan>
              <RelOp NodeId="0" PhysicalOp="Nested Loops" LogicalOp="Inner Join" EstimateRows="25" EstimatedTotalSubtreeCost="0.0123" AvgRowSize="64">
                <NestedLoops>
                  <RelOp NodeId="1" PhysicalOp="Index Seek" LogicalOp="Index Seek" EstimateRows="25" EstimatedTotalSubtreeCost="0.0032" AvgRowSize="32">
                    <IndexScan><Object Schema="[dbo]" Table="[Orders]" Index="[IX_Orders_Cust]" /></IndexScan>
                  </RelOp>
                </NestedLoops>
              </RelOp>
            </QueryPlan>
          </StmtSimple></Statements></Batch></BatchSequence>
        </ShowPlanXML>"#;
        let plan = parse_sqlserver_plan_xml(xml);
        assert_eq!(plan.len(), 2);
        assert_eq!(plan[0].operation, "Nested Loops");
        assert!(plan[0].has_children);
        assert_eq!(plan[1].depth, 1);
        assert_eq!(plan[1].object, "dbo.Orders (IX_Orders_Cust)");
    }

    #[test]
    fn all_supported_engines_produce_queries_for_every_tab() {
        let key = SessionKey { sid: 42, serial: 7, inst_id: 1, sql_id: "abc123".into(), child_number: 0, plan_ref: String::new() };
        for eng in [Engine::Oracle, Engine::SqlServer, Engine::Postgres, Engine::MySql] {
            assert!(supports_sessions(eng));
            assert!(!sessions_list_sql(eng, true).unwrap().is_empty());
            for mt in [MainTab::Locks, MainTab::RbsUsage, MainTab::Waits] {
                let (cols, sql) = main_tab_sql(eng, mt, true).unwrap();
                assert!(!cols.is_empty() && !sql.is_empty());
            }
            for dt in DetailTab::ALL {
                assert!(detail_tab_spec(eng, dt, &key, true).is_ok());
            }
        }
    }
}
