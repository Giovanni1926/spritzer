//! Fatti della sessione di destinazione letti da opencode (`opencode.db`).
//!
//! Formato ricavato dal database locale di opencode (schema `session_v2`): messaggi e chiamate
//! agli strumenti stanno in due coppie di tabelle.
//!
//! - **Formato attuale** (`session_message` + `session_part`): `session_message` ha `type`
//!   (`user`, `assistant`, `compaction`, ...), `seq` crescente per sessione e `data` JSON. La
//!   compattazione è un messaggio `type = "compaction"` (con `data.time.created`; i token prima e
//!   dopo non sono registrati). I messaggi `assistant` hanno `data.tokens` (`input`, `output`,
//!   `reasoning`, `cache.read`, `cache.write`) e `data.time.completed` in millisecondi. Le chiamate
//!   agli strumenti sono in `session_part` (`type = "tool"`), con `data.name` (`read`, `edit`,
//!   `write`, `shell`, ...) e `data.state`: `status` (`pending`/`running`/`completed`/`error`),
//!   `input` (`path` o `filePath`, `offset`, `limit`, `command`, `workdir`).
//! - **Formato precedente** (`message` + `part`): `message.data.role` (`user`/`assistant`) e parti
//!   `data.type = "tool"` con `data.tool` (stessi nomi, `bash` invece di `shell`, `filePath`
//!   invece di `path`), oppure `data.type = "compaction"`. Si legge solo per le sessioni che non
//!   hanno ancora righe in `session_message`.
//!
//! Tutto è in sola lettura (`SQLITE_OPEN_READ_ONLY`). La lettura è incrementale: si tengono
//! l'ultimo `seq` di `session_message` (l'ultimo messaggio viene sempre riletto, così le parti
//! aggiunte dopo l'inserimento del messaggio non si perdono) e gli id delle chiamate e delle
//! compattazioni già registrate; nel formato precedente si deduplica per id di parte.

use crate::boundary::platform::os::ProcessInfo;
use crate::entity::prompt::session::{Compaction, SessionFacts};
use std::collections::HashSet;
use std::path::Path;

/// Lettore incrementale dei fatti di una sessione opencode.
#[derive(Clone, Debug, Default)]
pub struct OpencodeReader {
    cwd: Option<String>,
    facts: SessionFacts,
    session: Option<String>,
    last_seq: Option<i64>,
    seen_calls: HashSet<String>,
    seen_compactions: HashSet<String>,
    seen_legacy_parts: HashSet<String>,
}

impl OpencodeReader {
    pub fn new(cwd: Option<String>) -> Self {
        Self { cwd, ..Self::default() }
    }

    pub fn facts(&self) -> &SessionFacts {
        &self.facts
    }

    fn reset_session(&mut self) {
        self.facts = SessionFacts::default();
        self.session = None;
        self.last_seq = None;
        self.seen_calls.clear();
        self.seen_compactions.clear();
        self.seen_legacy_parts.clear();
    }

    /// Legge le novità della sessione `session_id` dal database `db`. Restituisce `true` se i
    /// fatti sono cambiati.
    pub fn poll(&mut self, db: &Path, session_id: &str) -> bool {
        if self.session.as_deref() != Some(session_id) {
            self.reset_session();
            self.session = Some(session_id.to_string());
        }
        let before = (
            self.facts.reads.len(),
            self.facts.modified.len(),
            self.facts.compactions.len(),
            self.facts.context_tokens,
            self.facts.last_response_at,
        );
        self.poll_db(db, session_id);
        let after = (
            self.facts.reads.len(),
            self.facts.modified.len(),
            self.facts.compactions.len(),
            self.facts.context_tokens,
            self.facts.last_response_at,
        );
        after != before
    }

    /// Lettura completa in un colpo solo (usata dai test).
    #[cfg(test)]
    pub fn read(db: &Path, session_id: &str, cwd: Option<&str>) -> SessionFacts {
        let mut r = Self::new(cwd.map(str::to_string));
        r.poll(db, session_id);
        r.facts
    }

    fn handle_tool(&mut self, data: &serde_json::Value) {
        let state = &data["state"];
        if state["status"].as_str() == Some("error") {
            return;
        }
        let inp = &state["input"];
        let name = data["name"]
            .as_str()
            .or_else(|| data["tool"].as_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        let raw_path = inp["path"]
            .as_str()
            .or_else(|| inp["filePath"].as_str())
            .or_else(|| inp["file_path"].as_str());
        match name.as_str() {
            "read" => {
                let Some(raw) = raw_path else { return };
                let limit = inp["limit"].as_u64();
                if limit == Some(0) {
                    return;
                }
                let lines = crate::entity::prompt::session::LineRange::from_offset_limit(inp["offset"].as_u64(), limit);
                let path = crate::entity::prompt::session::normalize_path(self.cwd.as_deref(), raw);
                self.facts.record_read(path, lines);
            }
            "edit" | "write" | "multiedit" | "notebookedit" | "patch" | "apply_patch" => {
                if let Some(raw) = raw_path {
                    let path = crate::entity::prompt::session::normalize_path(self.cwd.as_deref(), raw);
                    self.facts.record_modified(path);
                }
            }
            "shell" | "bash" => {
                let Some(cmd) = inp["command"].as_str() else { return };
                let base = inp["workdir"].as_str().or(self.cwd.as_deref());
                for r in crate::entity::prompt::session::shell_reads(cmd) {
                    let path = crate::entity::prompt::session::normalize_path(base, &r.path);
                    self.facts.record_read(path, r.lines);
                }
            }
            _ => {}
        }
    }

    fn feed_assistant(&mut self, data: &serde_json::Value, fallback_ms: i64) {
        let Some(tokens) = data["tokens"].as_object() else { return };
        let n = |k: &str| tokens.get(k).and_then(serde_json::Value::as_u64).unwrap_or(0);
        let cache = tokens.get("cache").and_then(serde_json::Value::as_object);
        let nc = |k: &str| cache.and_then(|c| c.get(k)).and_then(serde_json::Value::as_u64).unwrap_or(0);
        let total = n("input")
            .saturating_add(n("output"))
            .saturating_add(n("reasoning"))
            .saturating_add(nc("read"))
            .saturating_add(nc("write"));
        self.facts.context_tokens = Some(total);
        let ms = data["time"]["completed"]
            .as_i64()
            .or_else(|| data["time"]["created"].as_i64())
            .unwrap_or(fallback_ms);
        if ms > 0 {
            self.facts.last_response_at = Some(ms / 1000);
        }
    }

    fn feed_compaction(&mut self, at_ms: Option<i64>) {
        let at = at_ms.filter(|ms| *ms > 0).map(|ms| ms / 1000);
        self.facts.record_compaction(Compaction { at, before_tokens: None, after_tokens: None });
    }

    fn new_has_session_messages(&self) -> bool {
        self.last_seq.is_some()
    }
}

/// Sessione opencode più recente della cartella `cwd` nel database (non figlia e non archiviata).
#[cfg(feature = "sqlite")]
pub(crate) fn latest_session(db: &Path, cwd: &str) -> Option<String> {
    use rusqlite::{Connection, OpenFlags};
    use std::time::Duration;
    let conn = Connection::open_with_flags(db, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX).ok()?;
    let _ = conn.busy_timeout(Duration::from_millis(500));
    let mut st = conn
        .prepare("SELECT id, directory FROM session_v2 WHERE parent_id IS NULL AND time_archived IS NULL ORDER BY time_updated DESC LIMIT 5000")
        .ok()?;
    let rows = st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))).ok()?;
    rows.flatten().find(|(_, dir)| super::transcript::same_dir(dir, cwd)).map(|(id, _)| id)
}

#[cfg(not(feature = "sqlite"))]
pub(crate) fn latest_session(_db: &Path, _cwd: &str) -> Option<String> {
    None
}

/// Divide una riga di comando in parole rispettando le virgolette doppie.
fn split_cmdline(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let (mut quote, mut has) = (false, false);
    for c in s.chars() {
        match c {
            '"' => {
                quote = !quote;
                has = true;
            }
            c if c.is_whitespace() && !quote => {
                if has {
                    out.push(std::mem::take(&mut cur));
                    has = false;
                }
            }
            c => {
                cur.push(c);
                has = true;
            }
        }
    }
    if has {
        out.push(cur);
    }
    out
}

fn exe_name(token: &str) -> String {
    token.replace('/', "\\").rsplit('\\').next().unwrap_or(token).to_ascii_lowercase()
}

fn is_opencode_exe(name: &str) -> bool {
    matches!(name, "opencode" | "opencode.exe" | "opencode.cmd" | "opencode.ps1" | "opencode.bat")
}

/// Argomenti di opencode se la riga di comando è di opencode o di `cmd.exe /c "opencode ..."`.
/// Altri programmi del pane (es. una shell che esegue uno script con la stringa `opencode`)
/// non contano.
fn opencode_args(cmd: &str) -> Option<Vec<String>> {
    let tokens = split_cmdline(cmd);
    let first = tokens.first()?;
    if is_opencode_exe(&exe_name(first)) {
        return Some(tokens);
    }
    if matches!(exe_name(first).as_str(), "cmd" | "cmd.exe") {
        let i = tokens.iter().position(|t| t.eq_ignore_ascii_case("/c"))?;
        let inner = split_cmdline(&tokens[i + 1..].join(" "));
        if inner.first().is_some_and(|t| is_opencode_exe(&exe_name(t))) {
            return Some(inner);
        }
    }
    None
}

fn session_from_args(tokens: &[String]) -> Option<String> {
    let valid = |s: &str| {
        let s = s.trim_matches('"');
        (!s.is_empty() && s.len() <= 100 && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')).then(|| s.to_string())
    };
    for (i, t) in tokens.iter().enumerate() {
        let val = if let Some(v) = t.strip_prefix("--session=") {
            Some(v)
        } else if t == "--session" {
            tokens.get(i + 1).map(String::as_str)
        } else {
            None
        };
        if let Some(id) = val.and_then(valid) {
            return Some(id);
        }
    }
    None
}

/// Id della sessione passata con `--session` nella riga di comando di un processo del pane.
#[cfg(all(test, feature = "sqlite"))]
fn session_from_cmdline(cmd: &str) -> Option<String> {
    let tokens = opencode_args(cmd)?;
    if tokens.iter().any(|t| t.eq_ignore_ascii_case("--fork")) {
        return None;
    }
    session_from_args(&tokens)
}

/// Id della sessione esplicita (`--session <id>`) fra i processi del pane, preferendo le righe
/// di comando già lette in `Target.processes` (ripiego sul pid con `process_command_line`).
/// Con `--fork` opencode crea una sessione nuova con un altro id: si usa il ripiego sulla
/// sessione più recente della cartella.
pub(crate) fn session_hint(pid: Option<u32>, processes: &[ProcessInfo]) -> Option<String> {
    let cmds: Vec<String> = if processes.is_empty() {
        let Some(root) = pid else { return None };
        crate::boundary::platform::os::process_tree(root)
            .into_iter()
            .filter_map(crate::boundary::platform::os::process_command_line)
            .collect()
    } else {
        processes.iter().map(|p| p.cmdline.clone()).filter(|c| !c.is_empty()).collect()
    };
    let mut hint = None;
    for cmd in cmds {
        let Some(args) = opencode_args(&cmd) else { continue };
        if args.iter().any(|t| t.eq_ignore_ascii_case("--fork")) {
            return None;
        }
        if hint.is_none() {
            hint = session_from_args(&args);
        }
    }
    hint
}

#[cfg(feature = "sqlite")]
fn session_exists(db: &Path, session_id: &str) -> bool {
    use rusqlite::{Connection, OpenFlags};
    use std::time::Duration;
    let Ok(conn) = Connection::open_with_flags(db, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX) else { return false };
    let _ = conn.busy_timeout(Duration::from_millis(500));
    conn.query_row(
        "SELECT count(*) FROM session_v2 WHERE id = ?1 AND parent_id IS NULL AND time_archived IS NULL",
        [session_id],
        |r| r.get::<_, i64>(0),
    )
    .map(|n| n > 0)
    .unwrap_or(false)
}

#[cfg(not(feature = "sqlite"))]
fn session_exists(_db: &Path, _session_id: &str) -> bool {
    false
}

/// Risolve la sessione: la sessione esplicita del processo se esiste nel database, altrimenti
/// (senza `--session`) la più recente della cartella. Una sessione `--session` non ancora
/// registrata non ricade su quella di un altro pane.
pub(crate) fn resolve_for(db: &Path, cwd: &str, hint: Option<String>) -> Option<String> {
    if let Some(id) = hint {
        return session_exists(db, &id).then_some(id);
    }
    latest_session(db, cwd)
}

pub(crate) fn resolve_session(db: &Path, cwd: &str, pid: Option<u32>, processes: &[ProcessInfo]) -> Option<String> {
    resolve_for(db, cwd, session_hint(pid, processes))
}

#[cfg(feature = "sqlite")]
impl OpencodeReader {
    fn poll_db(&mut self, db: &Path, session_id: &str) {
        use rusqlite::{Connection, OpenFlags};
        use std::time::Duration;

        let Ok(conn) = Connection::open_with_flags(db, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX) else {
            return;
        };
        let _ = conn.busy_timeout(Duration::from_millis(500));
        let has_table: i64 = conn
            .query_row("SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name = 'session_message'", [], |r| r.get(0))
            .unwrap_or(0);
        let has_new = has_table > 0
            && conn
                .query_row("SELECT count(*) FROM session_message WHERE session_id = ?1", [session_id], |r| r.get::<_, i64>(0))
                .unwrap_or(0)
                > 0;
        if has_new || self.new_has_session_messages() {
            self.poll_new(&conn, session_id);
        } else {
            self.poll_legacy(&conn, session_id);
        }
    }

    fn poll_new(&mut self, conn: &rusqlite::Connection, session_id: &str) {
        use rusqlite::params;
        // Messaggi del formato attuale: dall'ultimo `seq` in poi (l'ultimo si rilegge per le parti
        // aggiunte dopo l'inserimento del messaggio).
        let mut msgs: Vec<(String, String, i64, i64, String)> = Vec::new();
        let res = match self.last_seq {
            Some(seq) => conn
                .prepare(
                    "SELECT id, type, seq, time_created, data FROM session_message \
                     WHERE session_id = ?1 AND seq >= ?2 ORDER BY seq ASC",
                )
                .map(|mut st| {
                    let rows = st
                        .query_map(params![session_id, seq], |r| {
                            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, i64>(2)?, r.get::<_, i64>(3)?, r.get::<_, String>(4)?))
                        })
                        .map(|rows| rows.flatten().collect::<Vec<_>>());
                    rows
                })
                .map_err(|e| e.to_string())
                .and_then(|rows| rows.map_err(|e| e.to_string())),
            None => conn
                .prepare(
                    "SELECT id, type, seq, time_created, data FROM session_message \
                     WHERE session_id = ?1 ORDER BY seq ASC",
                )
                .map(|mut st| {
                    let rows = st
                        .query_map(params![session_id], |r| {
                            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, i64>(2)?, r.get::<_, i64>(3)?, r.get::<_, String>(4)?))
                        })
                        .map(|rows| rows.flatten().collect::<Vec<_>>());
                    rows
                })
                .map_err(|e| e.to_string())
                .and_then(|rows| rows.map_err(|e| e.to_string())),
        };
        if let Ok(rows) = res {
            msgs = rows;
        }
        let mut max_seq = self.last_seq;
        for m in &msgs {
            if max_seq.is_none_or(|s| m.2 > s) {
                max_seq = Some(m.2);
            }
        }

        // Parti delle stesse righe, in ordine di messaggio e ordinale.
        let mut parts: std::collections::HashMap<String, Vec<(i64, Option<String>, String)>> = std::collections::HashMap::new();
        let threshold = self.last_seq.or(Some(-1)).unwrap_or(-1);
        let mut part_rows: Vec<(String, i64, Option<String>, String)> = Vec::new();
        if let Ok(mut st) = conn.prepare(
            "SELECT p.message_id, p.ordinal, p.call_id, p.data FROM session_part p \
             JOIN session_message m ON p.message_id = m.id \
             WHERE p.session_id = ?1 AND m.seq >= ?2 ORDER BY m.seq ASC, p.ordinal ASC",
        ) {
            if let Ok(rows) = st.query_map(params![session_id, threshold], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?, r.get::<_, Option<String>>(2)?, r.get::<_, String>(3)?))
            }) {
                part_rows.extend(rows.flatten());
            }
        }
        for (mid, ord, call_id, data) in part_rows {
            if mid.is_empty() {
                continue;
            }
            parts.entry(mid).or_default().push((ord, call_id, data));
        }

        for (id, ty, _seq, time_created, data) in &msgs {
            match ty.as_str() {
                "compaction" => {
                    if self.seen_compactions.insert(id.clone()) {
                        let d: serde_json::Value = serde_json::from_str(data).unwrap_or_default();
                        let at = d["time"]["created"].as_i64().or(Some(*time_created));
                        self.feed_compaction(at);
                    }
                }
                "assistant" => {
                    if let Ok(d) = serde_json::from_str::<serde_json::Value>(data) {
                        self.feed_assistant(&d, *time_created);
                    }
                }
                _ => {}
            }
            if let Some(ps) = parts.get(id) {
                for (ord, col_call, pdata) in ps {
                    let Ok(d) = serde_json::from_str::<serde_json::Value>(pdata) else { continue };
                    if d["type"].as_str() != Some("tool") {
                        continue;
                    }
                    let key = d["id"]
                        .as_str()
                        .or_else(|| d["callID"].as_str())
                        .or(col_call.as_deref())
                        .map(str::to_string)
                        .unwrap_or_else(|| format!("{id}:{ord}"));
                    let status = d["state"]["status"].as_str().unwrap_or_default();
                    if status == "pending" || status == "running" {
                        continue;
                    }
                    if !self.seen_calls.insert(key) {
                        continue;
                    }
                    if status == "error" {
                        continue;
                    }
                    self.handle_tool(&d);
                }
            }
        }
        self.last_seq = max_seq;
    }

    fn poll_legacy(&mut self, conn: &rusqlite::Connection, session_id: &str) {
        use rusqlite::params;
        let mut rows: Vec<(String, i64, String)> = Vec::new();
        if let Ok(mut st) = conn.prepare(
            "SELECT p.id, p.time_created, p.data FROM part p \
             JOIN message m ON p.message_id = m.id \
             WHERE p.session_id = ?1 ORDER BY m.time_created ASC, p.rowid ASC",
        ) {
            if let Ok(rs) = st.query_map(params![session_id], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?, r.get::<_, String>(2)?))
            }) {
                rows.extend(rs.flatten());
            }
        }
        for (id, time_created, data) in rows {
            if self.seen_legacy_parts.contains(&id) {
                continue;
            }
            let Ok(d) = serde_json::from_str::<serde_json::Value>(&data) else { continue };
            match d["type"].as_str().unwrap_or_default() {
                "compaction" => {
                    self.seen_legacy_parts.insert(id);
                    self.feed_compaction(Some(time_created));
                }
                "tool" => {
                    let status = d["state"]["status"].as_str().unwrap_or_default();
                    if status == "pending" || status == "running" {
                        continue;
                    }
                    self.seen_legacy_parts.insert(id);
                    if status == "error" {
                        continue;
                    }
                    self.handle_tool(&d);
                }
                _ => {
                    self.seen_legacy_parts.insert(id);
                }
            }
        }
        // Contesto e ora dell'ultima risposta dall'ultimo messaggio dell'assistente.
        if let Ok(mut st) = conn.prepare(
            "SELECT time_created, data FROM message \
             WHERE session_id = ?1 AND data LIKE '%\"role\":\"assistant\"%' \
             ORDER BY time_created DESC LIMIT 5",
        ) {
            if let Ok(rs) = st.query_map(params![session_id], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))) {
                for (time_created, data) in rs.flatten() {
                    let Ok(d) = serde_json::from_str::<serde_json::Value>(&data) else { continue };
                    if d["role"].as_str() == Some("assistant") && d["tokens"].is_object() {
                        self.feed_assistant(&d, time_created);
                        break;
                    }
                }
            }
        }
    }
}

#[cfg(not(feature = "sqlite"))]
impl OpencodeReader {
    fn poll_db(&mut self, _db: &Path, _session_id: &str) {}
}

#[cfg(test)]
#[cfg(feature = "sqlite")]
mod tests {
    use super::*;
    use crate::entity::prompt::session::{FileRead, LineRange};
    use rusqlite::Connection;
    use std::path::PathBuf;

    const CWD: &str = r"C:\work\app";

    fn tmp_db(name: &str) -> (PathBuf, PathBuf) {
        let d = std::env::temp_dir().join(format!("spritzer-session-facts-opencode-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let db = d.join("opencode.db");
        (d, db)
    }

    fn new_schema(conn: &Connection) {
        conn.execute_batch(
            "CREATE TABLE session_message(
                id TEXT PRIMARY KEY, session_id TEXT NOT NULL, type TEXT NOT NULL, seq INTEGER NOT NULL,
                time_created INTEGER NOT NULL, time_updated INTEGER NOT NULL, data TEXT NOT NULL);
             CREATE TABLE session_part(
                message_id TEXT NOT NULL, session_id TEXT NOT NULL, ordinal INTEGER NOT NULL, type TEXT NOT NULL,
                call_id TEXT, time_created INTEGER NOT NULL, time_updated INTEGER NOT NULL, data TEXT NOT NULL,
                PRIMARY KEY(message_id, ordinal));",
        )
        .unwrap();
    }

    fn tool_part(name: &str, input: serde_json::Value) -> String {
        serde_json::json!({
            "type": "tool",
            "id": format!("call_{name}_{input}"),
            "name": name,
            "state": {"status": "completed", "input": input}
        })
        .to_string()
    }

    fn assistant_data(input: u64, output: u64, reasoning: u64, cache_read: u64, cache_write: u64, completed: i64) -> String {
        serde_json::json!({
            "role": "assistant",
            "tokens": {"input": input, "output": output, "reasoning": reasoning, "cache": {"read": cache_read, "write": cache_write}},
            "time": {"created": completed - 1000, "completed": completed}
        })
        .to_string()
    }

    #[test]
    fn reads_current_format_case_i08_4() {
        let (dir, db) = tmp_db("new");
        let conn = Connection::open(&db).unwrap();
        new_schema(&conn);
        conn.execute(
            "INSERT INTO session_message VALUES ('m1','ses','user',1,1000,1000,?1)",
            [r#"{"text":"guarda sql.rs"}"#],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO session_message VALUES ('m2','ses','assistant',2,2000,3000,?1)",
            [assistant_data(10, 5, 1, 1000, 200, 1_792_000_003_000)],
        )
        .unwrap();
        let p2 = [
            tool_part("read", serde_json::json!({"path": r"C:\work\app\src\entity\sql.rs", "offset": 1440, "limit": 110})),
            tool_part("shell", serde_json::json!({"command": "sed -n '1980,2020p' src/entity/sql.rs"})),
            tool_part("edit", serde_json::json!({"path": r"C:\work\app\src\entity\sql.rs", "oldString": "a", "newString": "b"})),
            tool_part("shell", serde_json::json!({"command": "cat Cargo.toml"})),
        ];
        for (i, data) in p2.iter().enumerate() {
            conn.execute(
                "INSERT INTO session_part VALUES ('m2','ses',?1,'tool',NULL,2000,2000,?2)",
                rusqlite::params![i as i64, data],
            )
            .unwrap();
        }
        conn.execute(
            "INSERT INTO session_message VALUES ('m3','ses','compaction',3,4000,4000,?1)",
            [r#"{"status":"completed","reason":"auto","summary":"...","time":{"created":1792000004000}}"#],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO session_message VALUES ('m4','ses','assistant',4,5000,6000,?1)",
            [assistant_data(5, 10, 0, 90000, 0, 1_792_000_100_000)],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO session_part VALUES ('m4','ses',0,'tool',NULL,5000,5000,?1)",
            [tool_part("read", serde_json::json!({"path": r"C:\work\app\src\boundary\system\usage.rs"}))],
        )
        .unwrap();
        drop(conn);

        let mut r = OpencodeReader::new(Some(CWD.into()));
        assert!(r.poll(&db, "ses"));
        let f = r.facts();
        assert_eq!(
            f.reads,
            vec![
                FileRead { path: "src/entity/sql.rs".into(), lines: LineRange { start: 1440, end: Some(1549) }, before_compaction: true },
                FileRead { path: "src/entity/sql.rs".into(), lines: LineRange { start: 1980, end: Some(2020) }, before_compaction: true },
                FileRead { path: "Cargo.toml".into(), lines: LineRange::whole(), before_compaction: true },
                FileRead { path: "src/boundary/system/usage.rs".into(), lines: LineRange::whole(), before_compaction: false },
            ]
        );
        assert_eq!(f.modified, ["src/entity/sql.rs"]);
        assert_eq!(f.compactions.len(), 1);
        let c = &f.compactions[0];
        assert_eq!(c.at, Some(1_792_000_004));
        assert_eq!((c.before_tokens, c.after_tokens), (None, None));
        // L'ultimo messaggio dell'assistente aggiorna contesto e ora.
        assert_eq!(f.context_tokens, Some(5 + 10 + 90000));
        assert_eq!(f.last_response_at, Some(1_792_000_100));
        let f2 = OpencodeReader::read(&db, "ses", Some(CWD));
        assert_eq!(f2, *f);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn new_format_reads_incrementally_and_skips_errors() {
        let (dir, db) = tmp_db("inc");
        let conn = Connection::open(&db).unwrap();
        new_schema(&conn);
        conn.execute(
            "INSERT INTO session_message VALUES ('m1','ses','assistant',1,1000,1000,?1)",
            [assistant_data(1, 1, 0, 0, 0, 2000)],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO session_part VALUES ('m1','ses',0,'tool','call_a',1000,1000,?1)",
            [tool_part("read", serde_json::json!({"path": r"C:\work\app\a.rs"}))],
        )
        .unwrap();
        // Chiamata in errore: non conta.
        conn.execute(
            "INSERT INTO session_part VALUES ('m1','ses',1,'tool','call_err',1000,1000,?1)",
            [serde_json::json!({"type":"tool","id":"call_err","name":"read","state":{"status":"error","input":{"path":r"C:\work\app\err.rs"}}}).to_string()],
        )
        .unwrap();
        drop(conn);

        let mut r = OpencodeReader::new(Some(CWD.into()));
        assert!(r.poll(&db, "ses"));
        assert_eq!(r.facts().reads.len(), 1);
        assert!(!r.poll(&db, "ses"), "senza novita' non cambia");

        // Nuovo messaggio con una parte aggiunta dopo l'inserimento del messaggio.
        let conn = Connection::open(&db).unwrap();
        conn.execute(
            "INSERT INTO session_message VALUES ('m2','ses','assistant',2,3000,3000,?1)",
            [assistant_data(2, 3, 0, 100, 0, 4000)],
        )
        .unwrap();
        drop(conn);
        assert!(r.poll(&db, "ses"));
        assert_eq!(r.facts().reads.len(), 1);
        assert_eq!(r.facts().context_tokens, Some(105));

        let conn = Connection::open(&db).unwrap();
        conn.execute(
            "INSERT INTO session_part VALUES ('m2','ses',0,'tool','call_b',3000,3000,?1)",
            [tool_part("read", serde_json::json!({"path": r"C:\work\app\b.rs", "limit": 5}))],
        )
        .unwrap();
        drop(conn);
        assert!(r.poll(&db, "ses"));
        let f = r.facts();
        assert_eq!(f.reads.len(), 2);
        assert_eq!(f.reads[1], FileRead { path: "b.rs".into(), lines: LineRange { start: 1, end: Some(5) }, before_compaction: false });
        assert_eq!(f.reads[0].path, "a.rs");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn reads_legacy_format() {
        let (dir, db) = tmp_db("legacy");
        let conn = Connection::open(&db).unwrap();
        conn.execute_batch(
            "CREATE TABLE message(id TEXT PRIMARY KEY, session_id TEXT NOT NULL, time_created INTEGER NOT NULL,
                time_updated INTEGER NOT NULL, data TEXT NOT NULL);
             CREATE TABLE part(id TEXT PRIMARY KEY, message_id TEXT NOT NULL, session_id TEXT NOT NULL,
                time_created INTEGER NOT NULL, time_updated INTEGER NOT NULL, data TEXT NOT NULL);",
        )
        .unwrap();
        conn.execute(
            "INSERT INTO message VALUES ('m1','ses',2000,2000,?1)",
            [assistant_data(3, 4, 0, 500, 0, 3000)],
        )
        .unwrap();
        let parts = [
            serde_json::json!({"type":"tool","tool":"read","callID":"c1","state":{"status":"completed","input":{"filePath":r"C:\work\app\src\a.rs","offset":10,"limit":20}}}).to_string(),
            serde_json::json!({"type":"tool","tool":"bash","callID":"c2","state":{"status":"completed","input":{"command":"Get-Content src\\b.rs -TotalCount 50"}}}).to_string(),
            serde_json::json!({"type":"tool","tool":"write","callID":"c3","state":{"status":"completed","input":{"filePath":r"C:\work\app\new.txt","content":"x"}}}).to_string(),
            serde_json::json!({"type":"compaction","auto":true}).to_string(),
        ];
        for (i, data) in parts.iter().enumerate() {
            conn.execute(
                "INSERT INTO part VALUES (?1,'m1','ses',2000,2000,?2)",
                rusqlite::params![format!("p{i}"), data],
            )
            .unwrap();
        }
        drop(conn);

        let mut r = OpencodeReader::new(Some(CWD.into()));
        assert!(r.poll(&db, "ses"));
        let f = r.facts();
        assert_eq!(
            f.reads,
            vec![
                FileRead { path: "src/a.rs".into(), lines: LineRange { start: 10, end: Some(29) }, before_compaction: true },
                FileRead { path: "src/b.rs".into(), lines: LineRange { start: 1, end: Some(50) }, before_compaction: true },
            ]
        );
        assert_eq!(f.modified, ["new.txt"]);
        assert_eq!(f.compactions.len(), 1);
        assert_eq!(f.context_tokens, Some(3 + 4 + 500));
        assert_eq!(f.last_response_at, Some(3));
        assert!(!r.poll(&db, "ses"), "le parti gia' lette non si ripetono");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn missing_db_or_session_is_empty_and_changes_with_session() {
        let (dir, db) = tmp_db("empty");
        let mut r = OpencodeReader::new(Some(CWD.into()));
        assert!(!r.poll(&db, "nessuna"));
        assert!(r.facts().is_empty());
        assert!(!r.poll(&dir.join("manca.db"), "nessuna"));
        let conn = Connection::open(&db).unwrap();
        new_schema(&conn);
        conn.execute(
            "INSERT INTO session_message VALUES ('m1','altra','assistant',1,1000,1000,?1)",
            [assistant_data(7, 0, 0, 0, 0, 5000)],
        )
        .unwrap();
        drop(conn);
        assert!(r.poll(&db, "altra"));
        assert_eq!(r.facts().context_tokens, Some(7));
        // Cambiare sessione azzera i fatti.
        assert!(!r.poll(&db, "nessuna"));
        assert!(r.facts().is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn reads_session_hint_from_cmdline() {
        assert_eq!(session_from_cmdline(r#"cmd.exe /d /s /c "opencode --session ses_abc""#).as_deref(), Some("ses_abc"));
        assert_eq!(session_from_cmdline(r#""C:\Program Files\opencode.exe" --session=ab_12"#).as_deref(), Some("ab_12"));
        assert_eq!(session_from_cmdline("opencode --continue"), None);
        assert_eq!(session_from_cmdline("opencode --session ab-12 --fork"), None, "il fork crea un'altra sessione");
        assert_eq!(session_from_cmdline(r#"cmd.exe /d /s /c "opencode --session ab-12 --fork""#), None);
        assert_eq!(session_from_cmdline("notepad C:\\opencode.txt --session ab"), None);
        assert_eq!(
            session_from_cmdline(r#"powershell.exe -Command "Select-String -Pattern 'opencode --session x'""#),
            None,
            "una shell che cita opencode non conta come sessione"
        );
    }

    #[test]
    fn resolve_prefers_hint_and_falls_back_to_latest() {
        let (dir, db) = tmp_db("resolve");
        let conn = Connection::open(&db).unwrap();
        conn.execute_batch(
            "CREATE TABLE session_v2(id TEXT PRIMARY KEY, directory TEXT NOT NULL, time_updated INTEGER NOT NULL,
                parent_id TEXT, time_archived INTEGER);",
        )
        .unwrap();
        conn.execute("INSERT INTO session_v2 VALUES ('old', ?1, 1000, NULL, NULL)", [CWD]).unwrap();
        conn.execute("INSERT INTO session_v2 VALUES ('new', ?1, 2000, NULL, NULL)", [CWD]).unwrap();
        conn.execute("INSERT INTO session_v2 VALUES ('other', 'C:/altro', 3000, NULL, NULL)", []).unwrap();
        conn.execute("INSERT INTO session_v2 VALUES ('arch', ?1, 4000, NULL, 1)", [CWD]).unwrap();
        drop(conn);
        assert_eq!(resolve_for(&db, CWD, Some("old".into())).as_deref(), Some("old"));
        assert_eq!(resolve_for(&db, CWD, Some("missing".into())), None, "una sessione nuova non mostra quella di un altro pane");
        assert_eq!(resolve_for(&db, CWD, None).as_deref(), Some("new"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn hint_from_pane_processes_uses_cmdline_and_rejects_fork() {
        let p = |cmd: &str| ProcessInfo { pid: 1, parent: 0, name: "opencode.exe".into(), cmdline: cmd.into() };
        assert_eq!(session_hint(None, &[p("opencode --session ses_new")]).as_deref(), Some("ses_new"));
        assert_eq!(session_hint(None, &[p("opencode --session ses_old --fork")]), None);
        assert_eq!(session_hint(None, &[p("opencode --continue")]), None);
    }
}
