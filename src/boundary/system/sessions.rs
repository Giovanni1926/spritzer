//! Sessioni degli agenti (Claude Code, Codex) di una cartella, per la sezione SESSIONI
//! dell'explorer (`src/boundary/ui/explorer/sessions_section.rs`). Studio e formati in
//! `docs/studi/STUDIO-SESSIONI.md`.
//!
//! - **Claude Code**: `<claude home>\projects\<cwd codificato>\<id>.jsonl`; titolo dall'ultimo
//!   record `custom-title` / `agent-name` / `ai-title` / `last-prompt`, altrimenti dal primo
//!   messaggio utente. Attive: `<claude home>\sessions\<pid>.json` con il pid vivo.
//! - **Codex**: `<codex home>\sessions\YYYY\MM\DD\rollout-*.jsonl`, `session_meta` (id, cwd) in
//!   prima riga; titolo dal primo messaggio utente.
//! - **opencode**: `<opencode home>\opencode.db` (SQLite): tabella `session_v2` (id, directory,
//!   title, time_updated, token e costo).
//! - **GitHub Copilot CLI**: `<copilot home>\session-state\<id>\events.jsonl`: si cercano cwd,
//!   titolo e primo prompt utente negli eventi (formato permissivo, campi ricercati per nome).
//!
//! Di ogni file si leggono solo testa e coda ([`EDGE`]), con cache per (dimensione, mtime). La
//! scansione gira nel thread `sessions` ([`Lister`]), che sveglia la UI con `Wake::Sessions`.

use super::chat_store;
use super::usage::{self, Agent};
use crate::control::input::{Wake, Waker};
use serde_json::Value;
use std::collections::{HashMap, HashSet, VecDeque};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Byte letti all'inizio e alla fine di un file di sessione.
const EDGE: u64 = 64 * 1024;
/// Tetto per la prima riga di un rollout Codex (`session_meta` contiene le istruzioni).
const MAX_FIRST_LINE: usize = 1024 * 1024;
/// Sessioni mostrate al massimo per agente.
const MAX_PER_AGENT: usize = 50;
/// Rollout Codex esaminati al massimo (i più recenti).
const MAX_CODEX_FILES: usize = 400;
/// Intervallo fra due scansioni con la sezione aperta.
const POLL: Duration = Duration::from_secs(5);
/// Una scansione più vecchia di così si rifà prima di proporre che cosa riprendere.
const FRESH: Duration = Duration::from_secs(10);
/// Lunghezza massima del titolo.
const TITLE_MAX: usize = 120;

/// Una sessione elencata.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionInfo {
    pub agent: Agent,
    pub id: String,
    pub title: String,
    /// Cartella in cui riprenderla.
    pub cwd: String,
    /// Ultima modifica (secondi Unix).
    pub modified: i64,
    /// Processo dell'agente che la sta usando (solo Claude Code, da `sessions\<pid>.json`).
    pub active_pid: Option<u32>,
    /// File della sessione (transcript di Claude Code, rollout di Codex).
    pub path: PathBuf,
}

/// Nome dell'agente nei comandi di ripresa e nelle chiavi dei gruppi.
pub fn agent_key(a: Agent) -> &'static str {
    match a {
        Agent::Claude => "claude",
        Agent::Codex => "codex",
        Agent::OpenCode => "opencode",
        Agent::Copilot => "copilot",
        Agent::Antigravity => "antigravity",
    }
}

impl SessionInfo {
    /// Chiave della sessione nei gruppi (`src/entity/session_groups.rs`).
    pub fn key(&self) -> String {
        crate::entity::session_groups::session_key(agent_key(self.agent), &self.id)
    }
}

/// Elimina dal disco la sessione: il transcript di Claude Code con la cartella omonima dei
/// subagent (se c'è), o il rollout di Codex. Si rifiuta se il file non ha la forma attesa per
/// quella sessione (protezione contro un percorso sbagliato).
pub fn delete(s: &SessionInfo) -> std::io::Result<()> {
    if !valid_id(&s.id) {
        return Err(std::io::Error::other(crate::entity::i18n::tr("file della sessione non riconosciuto")));
    }
    match s.agent {
        Agent::Claude => {
            let p = &s.path;
            let name = p.file_name().and_then(|n| n.to_str()).unwrap_or_default();
            if name != format!("{}.jsonl", s.id) {
                return Err(std::io::Error::other(crate::entity::i18n::tr("file della sessione non riconosciuto")));
            }
            std::fs::remove_file(p)?;
            let dir = p.with_extension("");
            if dir.is_dir() {
                std::fs::remove_dir_all(dir)?;
            }
            Ok(())
        }
        Agent::Codex => {
            let p = &s.path;
            let name = p.file_name().and_then(|n| n.to_str()).unwrap_or_default();
            if !(name.starts_with("rollout-") && name.ends_with(".jsonl")) {
                return Err(std::io::Error::other(crate::entity::i18n::tr("file della sessione non riconosciuto")));
            }
            std::fs::remove_file(p)
        }
        Agent::OpenCode => delete_opencode(&s.id),
        Agent::Copilot => delete_copilot(s),
        // Le conversazioni di Antigravity non sono ancora elencate (nessuna da eliminare).
        Agent::Antigravity => Err(std::io::Error::other(crate::entity::i18n::tr("file della sessione non riconosciuto"))),
    }
}

fn delete_copilot(s: &SessionInfo) -> std::io::Result<()> {
    let dir = &s.path;
    let ok = dir.is_dir()
        && dir.file_name().and_then(|n| n.to_str()) == Some(s.id.as_str())
        && dir.parent().and_then(|p| p.file_name()).and_then(|n| n.to_str()) == Some("session-state");
    if !ok {
        return Err(std::io::Error::other(crate::entity::i18n::tr("file della sessione non riconosciuto")));
    }
    std::fs::remove_dir_all(dir)
}

#[cfg(feature = "sqlite")]
fn delete_opencode(id: &str) -> std::io::Result<()> {
    use rusqlite::{Connection, OpenFlags};
    let db = usage::opencode_db_path().ok_or_else(|| std::io::Error::other(crate::entity::i18n::tr("database di opencode non trovato")))?;
    let conn = Connection::open_with_flags(&db, OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX).map_err(|e| std::io::Error::other(e.to_string()))?;
    let _ = conn.busy_timeout(Duration::from_millis(500));
    let mut ids = vec![id.to_string()];
    let mut i = 0;
    while i < ids.len() {
        let mut st = conn.prepare("SELECT id FROM session_v2 WHERE parent_id = ?1").map_err(|e| std::io::Error::other(e.to_string()))?;
        let kids: Vec<String> = st
            .query_map([&ids[i]], |r| r.get::<_, String>(0))
            .map_err(|e| std::io::Error::other(e.to_string()))?
            .flatten()
            .collect();
        ids.extend(kids);
        i += 1;
    }
    conn.execute_batch("BEGIN IMMEDIATE").map_err(|e| std::io::Error::other(e.to_string()))?;
    for sid in &ids {
        for table in [
            "session_part",
            "session_message",
            "session_inbox",
            "session_asset",
            "blob_ref_v2",
            "codemode_repl_blob_ref",
            "codemode_repl_session",
            "instruction_entry",
            "instruction_state",
        ] {
            let _ = conn.execute(&format!("DELETE FROM {table} WHERE session_id = ?1"), [sid]);
        }
        conn.execute("DELETE FROM session_v2 WHERE id = ?1", [sid]).map_err(|e| std::io::Error::other(e.to_string()))?;
    }
    conn.execute_batch("COMMIT").map_err(|e| std::io::Error::other(e.to_string()))?;
    Ok(())
}

#[cfg(not(feature = "sqlite"))]
fn delete_opencode(_id: &str) -> std::io::Result<()> {
    Err(std::io::Error::other(crate::entity::i18n::tr("SQLite incorporato non compreso in questa build")))
}

/// Id accettabile come argomento della riga di comando (uuid e simili).
pub fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 100 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

// ---------- lettura dei file ----------

/// Testa e coda di un file (la coda vuota se il file sta tutto nella testa).
fn edges(p: &Path) -> Option<(String, String)> {
    let mut f = File::open(p).ok()?;
    let len = f.metadata().ok()?.len();
    let mut head = vec![0u8; len.min(EDGE) as usize];
    f.read_exact(&mut head).ok()?;
    let mut tail = Vec::new();
    if len > EDGE {
        f.seek(SeekFrom::Start((len - EDGE).max(EDGE))).ok()?;
        f.read_to_end(&mut tail).ok()?;
    }
    Some((String::from_utf8_lossy(&head).into_owned(), String::from_utf8_lossy(&tail).into_owned()))
}

/// Righe JSON complete di un pezzo di file (la prima e l'ultima possono essere tagliate: se non
/// si leggono come JSON si ignorano).
fn json_lines(s: &str) -> impl Iterator<Item = Value> + '_ {
    s.lines().filter_map(|l| serde_json::from_str::<Value>(l.trim_end_matches('\r')).ok())
}

/// Titolo su una riga, tagliato a [`TITLE_MAX`] caratteri.
fn clean_title(s: &str) -> String {
    let one: String = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if one.chars().count() > TITLE_MAX {
        let mut t: String = one.chars().take(TITLE_MAX - 1).collect();
        t.push('…');
        t
    } else {
        one
    }
}

/// Testo di un messaggio scritto dall'utente (non risultati di tool, non comandi o contesto
/// iniettato, che iniziano con `<`).
fn human_text(content: &Value) -> Option<&str> {
    let s = match content {
        Value::String(s) => s.as_str(),
        Value::Array(items) => items.iter().find_map(|b| {
            let ty = b["type"].as_str().unwrap_or_default();
            (ty == "text" || ty == "input_text").then(|| b["text"].as_str()).flatten()
        })?,
        _ => return None,
    };
    let t = s.trim();
    (!t.is_empty() && !t.starts_with('<')).then_some(t)
}

/// Dati di un transcript di Claude Code.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct ClaudeMeta {
    title: String,
    cwd: Option<String>,
    /// Ha almeno un messaggio dell'utente (altrimenti è una sessione vuota).
    has_user: bool,
}

/// Titolo e cwd da testa e coda di un transcript. Ordine di preferenza del titolo: nome dato
/// dall'utente, nome dell'agente, titolo generato, ultimo prompt, primo messaggio.
fn claude_meta(head: &str, tail: &str) -> ClaudeMeta {
    // (priorità, titolo): vale il record più forte, e a parità l'ultimo.
    let mut best: Option<(u8, String)> = None;
    let mut first_msg: Option<String> = None;
    let mut cwd = None;
    let mut has_user = false;
    for v in json_lines(head).chain(json_lines(tail)) {
        let (rank, key) = match v["type"].as_str().unwrap_or_default() {
            "custom-title" => (4, "customTitle"),
            "agent-name" => (3, "agentName"),
            "ai-title" => (2, "aiTitle"),
            "last-prompt" => (1, "lastPrompt"),
            "user" => {
                if v["isSidechain"].as_bool() == Some(true) {
                    continue;
                }
                if cwd.is_none() {
                    cwd = v["cwd"].as_str().map(str::to_string);
                }
                if let Some(t) = human_text(&v["message"]["content"]) {
                    has_user = true;
                    first_msg.get_or_insert_with(|| t.to_string());
                }
                continue;
            }
            _ => {
                if cwd.is_none() {
                    cwd = v["cwd"].as_str().map(str::to_string);
                }
                continue;
            }
        };
        if let Some(t) = v[key].as_str().map(str::trim).filter(|t| !t.is_empty())
            && best.as_ref().is_none_or(|(r, _)| rank >= *r)
        {
            best = Some((rank, t.to_string()));
        }
    }
    // Un ultimo prompt vale come messaggio dell'utente (il primo può stare oltre la testa).
    has_user |= best.as_ref().is_some_and(|(r, _)| *r >= 1);
    let title = best.map(|(_, t)| t).or(first_msg).map(|t| clean_title(&t)).unwrap_or_default();
    ClaudeMeta { title, cwd, has_user }
}

/// Dati della prima parte di un rollout Codex.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct CodexMeta {
    id: String,
    cwd: String,
    title: String,
}

/// Prima riga (fino a [`MAX_FIRST_LINE`]) più il resto della testa di un rollout.
fn rollout_head(p: &Path) -> Option<String> {
    let mut f = File::open(p).ok()?;
    let mut buf = Vec::new();
    let mut chunk = vec![0u8; 64 * 1024];
    loop {
        let n = f.read(&mut chunk).ok()?;
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&chunk[..n]);
        if let Some(i) = buf.iter().position(|b| *b == b'\n') {
            // Prima riga completa: si aggiunge ancora un po' di righe per il primo messaggio.
            if buf.len() >= i + EDGE as usize {
                break;
            }
        }
        if buf.len() > MAX_FIRST_LINE + EDGE as usize {
            break;
        }
    }
    Some(String::from_utf8_lossy(&buf).into_owned())
}

fn codex_meta(head: &str) -> Option<CodexMeta> {
    let mut lines = json_lines(head);
    let first = lines.next()?;
    let p = if first["payload"].is_object() { &first["payload"] } else { &first };
    let id = p["id"].as_str()?.to_string();
    let cwd = p["cwd"].as_str()?.to_string();
    let mut fallback = None;
    let mut title = None;
    for v in lines {
        let p = if v["payload"].is_object() { &v["payload"] } else { &v };
        let outer = v["type"].as_str().unwrap_or_default();
        let inner = p["type"].as_str().unwrap_or_default();
        if outer == "event_msg" && inner == "user_message" {
            if let Some(t) = p["message"].as_str().map(str::trim).filter(|t| !t.is_empty()) {
                title = Some(t.to_string());
                break;
            }
        } else if fallback.is_none() && inner == "message" && p["role"] == "user" {
            fallback = human_text(&p["content"]).map(str::to_string);
        }
    }
    let title = title.or(fallback).map(|t| clean_title(&t)).unwrap_or_default();
    Some(CodexMeta { id, cwd, title })
}

// ---------- scansione ----------

/// Chiave di cache di un file: dimensione e mtime.
type Stamp = (u64, SystemTime);

fn stamp(p: &Path) -> Option<Stamp> {
    let m = std::fs::metadata(p).ok()?;
    Some((m.len(), m.modified().ok()?))
}

fn secs(t: SystemTime) -> i64 {
    t.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

#[derive(Default)]
struct Cache {
    claude: HashMap<PathBuf, (Stamp, ClaudeMeta)>,
    codex: HashMap<PathBuf, (Stamp, Option<CodexMeta>)>,
    copilot: HashMap<PathBuf, (Stamp, CopilotMeta)>,
}

/// Cartella di progetto di Claude Code per `cwd` (anche con il nome troncato).
fn claude_project_dir(projects: &Path, cwd: &str) -> Option<PathBuf> {
    let name = usage::encode_project_dir(cwd);
    let dir = projects.join(&name);
    if dir.is_dir() {
        return Some(dir);
    }
    if name.len() <= 200 {
        return None;
    }
    let prefix: String = name.chars().take(200).collect();
    std::fs::read_dir(projects).ok()?.flatten().map(|e| e.path()).find(|p| p.is_dir() && p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with(&prefix)))
}

/// `sessionId` → pid delle sessioni di Claude Code in corso (`<home>\sessions\<pid>.json`).
fn claude_active(home: &Path, alive: &dyn Fn(u32) -> bool) -> HashMap<String, u32> {
    let mut out = HashMap::new();
    let Ok(rd) = std::fs::read_dir(home.join("sessions")) else { return out };
    for p in rd.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "json")) {
        let Some(pid) = p.file_stem().and_then(|s| s.to_str()).and_then(|s| s.parse::<u32>().ok()) else { continue };
        let Ok(bytes) = std::fs::read(&p) else { continue };
        let Ok(v) = serde_json::from_slice::<Value>(&bytes) else { continue };
        if v["pid"].as_u64().is_some_and(|x| x != u64::from(pid)) || !alive(pid) {
            continue;
        }
        if let Some(id) = v["sessionId"].as_str().filter(|id| valid_id(id)) {
            out.insert(id.to_string(), pid);
        }
    }
    out
}

fn scan_claude(home: &Path, cwd: &str, cache: &mut Cache, alive: &dyn Fn(u32) -> bool) -> Vec<SessionInfo> {
    let Some(dir) = claude_project_dir(&home.join("projects"), cwd) else { return Vec::new() };
    let Ok(rd) = std::fs::read_dir(&dir) else { return Vec::new() };
    let mut files: Vec<(PathBuf, Stamp)> = rd
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "jsonl"))
        .filter_map(|p| Some((p.clone(), stamp(&p)?)))
        .collect();
    files.sort_by_key(|f| std::cmp::Reverse(f.1.1));
    let active = claude_active(home, alive);
    let mut out = Vec::new();
    for (p, st) in files {
        if out.len() >= MAX_PER_AGENT {
            break;
        }
        let Some(id) = p.file_stem().and_then(|s| s.to_str()).filter(|id| valid_id(id)).map(str::to_string) else { continue };
        let meta = match cache.claude.get(&p) {
            Some((s, m)) if *s == st => m.clone(),
            _ => {
                let Some((head, tail)) = edges(&p) else { continue };
                let m = claude_meta(&head, &tail);
                cache.claude.insert(p.clone(), (st, m.clone()));
                m
            }
        };
        if !meta.has_user && !active.contains_key(&id) {
            continue;
        }
        let title = if meta.title.is_empty() { id.chars().take(8).collect() } else { meta.title };
        out.push(SessionInfo {
            agent: Agent::Claude,
            active_pid: active.get(&id).copied(),
            id,
            title,
            cwd: meta.cwd.unwrap_or_else(|| cwd.to_string()),
            modified: secs(st.1),
            path: p,
        });
    }
    out
}

fn scan_codex(sessions: &Path, cwd: &str, cache: &mut Cache) -> Vec<SessionInfo> {
    let mut files = Vec::new();
    'outer: for y in usage::subdirs_desc(sessions) {
        for m in usage::subdirs_desc(&y) {
            for d in usage::subdirs_desc(&m) {
                let mut day: Vec<PathBuf> = std::fs::read_dir(&d)
                    .map(|r| r.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "jsonl")).collect())
                    .unwrap_or_default();
                day.sort_by(|a, b| b.cmp(a));
                for p in day {
                    files.push(p);
                    if files.len() >= MAX_CODEX_FILES {
                        break 'outer;
                    }
                }
            }
        }
    }
    let mut out = Vec::new();
    for p in files {
        let Some(st) = stamp(&p) else { continue };
        let meta = match cache.codex.get(&p) {
            Some((s, m)) if *s == st => m.clone(),
            _ => {
                let m = rollout_head(&p).as_deref().and_then(codex_meta);
                cache.codex.insert(p.clone(), (st, m.clone()));
                m
            }
        };
        let Some(m) = meta.filter(|m| usage::same_dir(&m.cwd, cwd) && valid_id(&m.id)) else { continue };
        let title = if m.title.is_empty() { m.id.chars().take(8).collect() } else { m.title };
        out.push(SessionInfo { agent: Agent::Codex, id: m.id, title, cwd: m.cwd, modified: secs(st.1), active_pid: None, path: p });
    }
    out.sort_by_key(|s| std::cmp::Reverse(s.modified));
    out.truncate(MAX_PER_AGENT);
    out
}

#[cfg(feature = "sqlite")]
fn scan_opencode(cwd: &str) -> Vec<SessionInfo> {
    usage::opencode_db_path().filter(|p| p.is_file()).map(|db| scan_opencode_db(&db, cwd)).unwrap_or_default()
}

#[cfg(feature = "sqlite")]
fn scan_opencode_db(db: &Path, cwd: &str) -> Vec<SessionInfo> {
    use rusqlite::{Connection, OpenFlags};
    let Ok(conn) = Connection::open_with_flags(db, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX) else { return Vec::new() };
    let _ = conn.busy_timeout(Duration::from_millis(500));
    let mut out = Vec::new();
    let q = "SELECT id, title, directory, time_updated FROM session_v2 WHERE parent_id IS NULL AND time_archived IS NULL ORDER BY time_updated DESC LIMIT 5000";
    let Ok(mut st) = conn.prepare(q) else { return Vec::new() };
    let Ok(rows) = st.query_map([], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?, r.get::<_, String>(2)?, r.get::<_, i64>(3)?))
    }) else { return Vec::new() };
    for (id, title, directory, updated) in rows.flatten() {
        if out.len() >= MAX_PER_AGENT {
            break;
        }
        if !valid_id(&id) || !usage::same_dir(&directory, cwd) {
            continue;
        }
        let title = title.unwrap_or_default();
        let title = if title.trim().is_empty() { id.chars().take(8).collect() } else { clean_title(&title) };
        out.push(SessionInfo {
            agent: Agent::OpenCode,
            id,
            title,
            cwd: directory,
            modified: updated / 1000,
            active_pid: None,
            path: db.to_path_buf(),
        });
    }
    out.sort_by_key(|s| std::cmp::Reverse(s.modified));
    out.dedup_by(|a, b| a.id == b.id);
    out.truncate(MAX_PER_AGENT);
    out
}

#[cfg(not(feature = "sqlite"))]
fn scan_opencode(_cwd: &str) -> Vec<SessionInfo> {
    Vec::new()
}

#[cfg(not(feature = "sqlite"))]
fn scan_opencode_db(_db: &Path, _cwd: &str) -> Vec<SessionInfo> {
    Vec::new()
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct CopilotMeta {
    title: String,
    cwd: Option<String>,
    has_user: bool,
}

fn each_string<F: FnMut(&str, &str)>(v: &Value, f: &mut F) {
    match v {
        Value::Object(m) => {
            for (k, val) in m {
                if let Some(s) = val.as_str() {
                    f(k, s);
                } else {
                    each_string(val, f);
                }
            }
        }
        Value::Array(a) => {
            for x in a {
                each_string(x, f);
            }
        }
        _ => {}
    }
}

/// Dati di una sessione GitHub Copilot CLI da testa e coda di `events.jsonl`: i nomi dei campi
/// sono cercati ovunque nel JSON (formato tollerante fra versioni della CLI).
fn copilot_meta(head: &str, tail: &str) -> CopilotMeta {
    let mut cwd = None;
    let mut best: Option<(u8, String)> = None;
    let mut first = None;
    let mut has_user = false;
    for v in json_lines(head).chain(json_lines(tail)) {
        let ty = v["type"].as_str().or_else(|| v["event"].as_str()).unwrap_or_default().to_ascii_lowercase();
        let session_like = ty.is_empty() || ty.contains("session") || ty.contains("conversation") || ty.contains("workspace");
        let mut user_line = ty.contains("user") || ty.contains("prompt");
        each_string(&v, &mut |key, val| {
            let key = key.to_ascii_lowercase();
            let val = val.trim();
            if val.is_empty() || val.len() > 4096 {
                return;
            }
            match key.as_str() {
                "cwd" | "workingdirectory" | "working_directory" | "workdir" | "directory" | "sessiondirectory" | "session_directory" | "repositorypath" => {
                    cwd.get_or_insert_with(|| val.to_string());
                }
                "sessionname" | "session_name" | "displayname" | "display_name" => {
                    if best.as_ref().is_none_or(|(r, _)| *r <= 3) {
                        best = Some((3, val.to_string()));
                    }
                }
                "name" | "title" if session_like => {
                    if best.as_ref().is_none_or(|(r, _)| *r <= 3) {
                        best = Some((3, val.to_string()));
                    }
                }
                "summary" => {
                    if best.as_ref().is_none_or(|(r, _)| *r <= 2) {
                        best = Some((2, val.to_string()));
                    }
                }
                "prompt" | "usermessage" | "user_message" | "text" | "content" => {
                    if (user_line || ty.contains("message")) && !val.starts_with('<') {
                        first.get_or_insert_with(|| val.to_string());
                        user_line = true;
                        has_user = true;
                    }
                }
                _ => {}
            }
        });
        if user_line {
            has_user = true;
        }
    }
    let title = best.map(|(_, t)| t).or(first).map(|t| clean_title(&t)).unwrap_or_default();
    CopilotMeta { title, cwd, has_user }
}

fn scan_copilot(root: &Path, cwd: &str, cache: &mut Cache) -> Vec<SessionInfo> {
    let Ok(rd) = std::fs::read_dir(root) else { return Vec::new() };
    let mut dirs: Vec<(PathBuf, Stamp)> = rd
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .filter_map(|p| {
            let ev = p.join("events.jsonl");
            Some((p, stamp(&ev)?))
        })
        .collect();
    dirs.sort_by_key(|d| std::cmp::Reverse(d.1.1));
    let mut out = Vec::new();
    for (dir, st) in dirs {
        if out.len() >= MAX_PER_AGENT {
            break;
        }
        let Some(id) = dir.file_name().and_then(|n| n.to_str()).filter(|id| valid_id(id)).map(str::to_string) else { continue };
        let ev = dir.join("events.jsonl");
        let meta = match cache.copilot.get(&ev) {
            Some((s, m)) if *s == st => m.clone(),
            _ => {
                let Some((head, tail)) = edges(&ev) else { continue };
                let m = copilot_meta(&head, &tail);
                cache.copilot.insert(ev.clone(), (st, m.clone()));
                m
            }
        };
        if !meta.has_user {
            continue;
        }
        let Some(cwd_meta) = meta.cwd else { continue };
        if !usage::same_dir(&cwd_meta, cwd) {
            continue;
        }
        let title = if meta.title.is_empty() { id.chars().take(8).collect() } else { meta.title };
        out.push(SessionInfo { agent: Agent::Copilot, id, title, cwd: cwd_meta, modified: secs(st.1), active_pid: None, path: dir });
    }
    out.sort_by_key(|s| std::cmp::Reverse(s.modified));
    out.truncate(MAX_PER_AGENT);
    out
}

/// Sessioni di Claude Code, Codex, opencode e GitHub Copilot della cartella `cwd`, ognuna in
/// ordine dalla più recente.
fn list_with(cwd: &str, cache: &mut Cache, alive: &dyn Fn(u32) -> bool) -> Vec<SessionInfo> {
    let mut v = usage::claude_home().map(|h| scan_claude(&h, cwd, cache, alive)).unwrap_or_default();
    if let Some(s) = usage::codex_sessions_dir() {
        v.extend(scan_codex(&s, cwd, cache));
    }
    v.extend(scan_opencode(cwd));
    if let Some(s) = usage::copilot_sessions_dir().filter(|p| p.is_dir()) {
        v.extend(scan_copilot(&s, cwd, cache));
    }
    v
}

/// Sessione di Claude Code usata da uno dei processi `pids` (l'albero dei processi di un pane),
/// da `<home>\sessions\<pid>.json`.
pub fn claude_session_of(pids: &[u32]) -> Option<String> {
    let home = usage::claude_home()?;
    claude_active(&home, &|_| true).into_iter().find(|(_, pid)| pids.contains(pid)).map(|(id, _)| id)
}

/// Processo vivo che sta usando la sessione `id` di Claude Code, dentro o fuori da Spritzer.
pub fn claude_holder(id: &str) -> Option<u32> {
    let running = crate::boundary::platform::os::running_pids();
    claude_active(&usage::claude_home()?, &|pid| running.contains(&pid)).remove(id)
}

/// Ricerche di fila fuori dal thread UI: ogni cartella si legge una volta sola.
#[derive(Default)]
pub struct Finder {
    cache: Cache,
    folders: HashMap<String, Vec<SessionInfo>>,
}

impl Finder {
    fn folder(&mut self, cwd: &str) -> &[SessionInfo] {
        let cache = &mut self.cache;
        self.folders.entry(cwd.to_string()).or_insert_with(|| list_with(cwd, cache, &|_| true))
    }

    /// Sessione più recente di `agent` (`"claude"`, `"codex"`, …) nella cartella `cwd` modificata da
    /// `since` (secondi Unix) in poi: quella di un pane avviato a quell'ora.
    pub fn latest(&mut self, agent: &str, cwd: &str, since: i64) -> Option<String> {
        let list = self.folder(cwd).iter().filter(|s| agent_key(s.agent) == agent && s.modified >= since);
        list.max_by_key(|s| s.modified).map(|s| s.id.clone())
    }

    /// La sessione `id` di `agent` nella cartella `cwd`.
    pub fn find(&mut self, agent: &str, id: &str, cwd: &str) -> Option<SessionInfo> {
        self.folder(cwd).iter().find(|s| agent_key(s.agent) == agent && s.id == id).cloned()
    }
}

/// Ora attuale in secondi Unix.
pub fn now_secs() -> i64 {
    secs(SystemTime::now())
}

// ---------- thread ----------

/// Elenco di una cartella e quando ne è cominciata la lettura.
struct Scan {
    at: Instant,
    list: Arc<Vec<SessionInfo>>,
}

#[derive(Default)]
struct State {
    cwd: String,
    want: bool,
    kick: bool,
    quit: bool,
    /// Cartelle chieste con [`Lister::ask`], ancora da leggere.
    asked: VecDeque<String>,
    /// Ultima scansione di ogni cartella.
    results: HashMap<String, Scan>,
}

/// Che cosa deve fare adesso il thread.
#[derive(Debug, PartialEq)]
enum Next {
    /// Leggere la cartella; `asked` = qualcuno aspetta l'esito, anche se è uguale a prima.
    Scan { cwd: String, asked: bool },
    /// Aspettare la prossima scansione periodica.
    Poll,
    /// Aspettare che serva qualcosa.
    Idle,
    Quit,
}

impl State {
    fn next(&mut self) -> Next {
        if self.quit {
            return Next::Quit;
        }
        if let Some(cwd) = self.asked.pop_front() {
            return Next::Scan { cwd, asked: true };
        }
        if !self.want || self.cwd.is_empty() {
            return Next::Idle;
        }
        if std::mem::take(&mut self.kick) {
            return Next::Scan { cwd: self.cwd.clone(), asked: false };
        }
        Next::Poll
    }

    /// Tiene l'esito di una scansione cominciata a `at`. `true` se la UI va svegliata.
    fn store(&mut self, cwd: String, asked: bool, at: Instant, list: Vec<SessionInfo>) -> bool {
        match self.results.get_mut(&cwd) {
            Some(old) if *old.list == list => {
                old.at = at;
                asked
            }
            _ => {
                self.results.insert(cwd, Scan { at, list: Arc::new(list) });
                true
            }
        }
    }
}

type Shared = Arc<(Mutex<State>, Condvar)>;

/// Thread che tiene aggiornate le sessioni della cartella del workspace e legge, una volta per
/// richiesta, quelle di altre cartelle. La cache dei file è una sola per tutti.
pub struct Lister {
    shared: Shared,
    waker: Waker,
    started: bool,
}

impl Lister {
    pub fn new(waker: Waker) -> Self {
        Self { shared: Arc::default(), waker, started: false }
    }

    /// Da chiamare a ogni disegno: cartella e se la sezione è aperta. Economico se nulla cambia.
    pub fn sync(&mut self, cwd: &str, want: bool) {
        let (lock, cv) = &*self.shared;
        let mut s = lock.lock().unwrap();
        if s.cwd != cwd || s.want != want {
            s.kick |= s.cwd != cwd || want;
            s.cwd = cwd.to_string();
            s.want = want;
            cv.notify_all();
        }
        drop(s);
        if want && !cwd.is_empty() {
            self.start();
        }
    }

    fn start(&mut self) {
        if !self.started {
            let (shared, waker) = (self.shared.clone(), self.waker.clone());
            self.started = std::thread::Builder::new().name("sessions".into()).spawn(move || worker(shared, waker)).is_ok();
        }
    }

    /// Nuova scansione subito (tasto ⟳).
    pub fn kick(&self) {
        let (lock, cv) = &*self.shared;
        lock.lock().unwrap().kick = true;
        cv.notify_all();
    }

    /// Legge una volta la cartella `cwd`, anche con la sezione chiusa. L'esito arriva con
    /// `Wake::Sessions`: [`Self::scanned_since`] dice se è già quello chiesto.
    pub fn ask(&mut self, cwd: &str) {
        let (lock, cv) = &*self.shared;
        let mut s = lock.lock().unwrap();
        if !s.asked.iter().any(|c| c == cwd) {
            s.asked.push_back(cwd.to_string());
            cv.notify_all();
        }
        drop(s);
        self.start();
    }

    /// Sessioni dell'ultima scansione di `cwd`, se c'è stata.
    pub fn sessions(&self, cwd: &str) -> Option<Arc<Vec<SessionInfo>>> {
        self.shared.0.lock().unwrap().results.get(cwd).map(|s| s.list.clone())
    }

    /// Come [`Self::sessions`], solo se la scansione è cominciata da `at` in poi.
    pub fn scanned_since(&self, cwd: &str, at: Instant) -> Option<Arc<Vec<SessionInfo>>> {
        self.shared.0.lock().unwrap().results.get(cwd).filter(|s| s.at >= at).map(|s| s.list.clone())
    }

    /// Come [`Self::sessions`], solo se la scansione è di poco fa.
    pub fn fresh(&self, cwd: &str) -> Option<Arc<Vec<SessionInfo>>> {
        self.shared.0.lock().unwrap().results.get(cwd).filter(|s| s.at.elapsed() < FRESH).map(|s| s.list.clone())
    }
}

impl Drop for Lister {
    fn drop(&mut self) {
        let (lock, cv) = &*self.shared;
        lock.lock().unwrap().quit = true;
        cv.notify_all();
    }
}

fn worker(shared: Shared, waker: Waker) {
    let (lock, cv) = &*shared;
    let mut cache = Cache::default();
    loop {
        let (cwd, asked) = {
            let mut s = lock.lock().unwrap();
            loop {
                match s.next() {
                    Next::Quit => return,
                    Next::Scan { cwd, asked } => break (cwd, asked),
                    Next::Idle => s = cv.wait(s).unwrap(),
                    Next::Poll => {
                        let (g, t) = cv.wait_timeout(s, POLL).unwrap();
                        s = g;
                        s.kick |= t.timed_out();
                    }
                }
            }
        };
        let at = Instant::now();
        // Prima delle sessioni: chi le vede sa già quali hanno una conversazione salvata.
        if let Some(dir) = chat_store::dir() {
            chat_store::refresh_index(&dir);
        }
        let running: HashSet<u32> = crate::boundary::platform::os::running_pids();
        let list = list_with(&cwd, &mut cache, &|pid| running.contains(&pid));
        if lock.lock().unwrap().store(cwd, asked, at, list) {
            waker.wake(Wake::Sessions);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("spritzer-sessions-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn info(id: &str, modified: i64) -> SessionInfo {
        SessionInfo { agent: Agent::Claude, id: id.into(), title: id.into(), cwd: "C:\\p".into(), modified, active_pid: None, path: PathBuf::new() }
    }

    #[test]
    fn il_thread_serve_prima_chi_aspetta() {
        let mut s = State { cwd: "C:\\ws".into(), kick: true, ..Default::default() };
        assert_eq!(s.next(), Next::Idle, "sezione chiusa e niente di chiesto");
        s.asked.push_back("C:\\p".into());
        assert_eq!(s.next(), Next::Scan { cwd: "C:\\p".into(), asked: true }, "anche con la sezione chiusa");
        s.want = true;
        assert_eq!(s.next(), Next::Scan { cwd: "C:\\ws".into(), asked: false });
        assert_eq!(s.next(), Next::Poll);
        s.quit = true;
        assert_eq!(s.next(), Next::Quit);
    }

    #[test]
    fn la_scansione_chiesta_sveglia_anche_se_uguale() {
        let mut lister = Lister::new(Waker::default());
        let before = Instant::now();
        let store = |l: &mut Lister, cwd: &str, asked, list| l.shared.0.lock().unwrap().store(cwd.into(), asked, Instant::now(), list);
        assert!(store(&mut lister, "C:\\p", false, vec![info("a", 1)]));
        assert!(!store(&mut lister, "C:\\p", false, vec![info("a", 1)]), "uguale: nessuno la aspetta");
        let asked_at = Instant::now();
        assert!(lister.scanned_since("C:\\p", before).is_some() && lister.scanned_since("C:\\p", asked_at).is_none());
        assert!(store(&mut lister, "C:\\p", true, vec![info("a", 1)]), "chi aspetta va svegliato");
        assert_eq!(lister.scanned_since("C:\\p", asked_at).map(|l| l.len()), Some(1));
        // Ogni cartella ha il suo elenco.
        assert!(store(&mut lister, "C:\\q", true, Vec::new()));
        assert_eq!((lister.sessions("C:\\p").map(|l| l.len()), lister.fresh("C:\\q").map(|l| l.len())), (Some(1), Some(0)));
        assert!(lister.sessions("C:\\altra").is_none());
    }

    #[test]
    fn le_ricerche_leggono_la_cartella_una_volta() {
        let mut f = Finder::default();
        f.folders.insert("C:\\p".into(), vec![info("vecchia", 10), info("nuova", 30), info("media", 20)]);
        assert_eq!(f.latest("claude", "C:\\p", 15).as_deref(), Some("nuova"));
        assert_eq!((f.latest("claude", "C:\\p", 31), f.latest("codex", "C:\\p", 0)), (None, None));
        assert_eq!(f.find("claude", "media", "C:\\p").map(|s| s.modified), Some(20));
        assert_eq!(f.find("codex", "media", "C:\\p"), None);
    }

    /// Prova manuale sui file veri: `SPRITZER_SESSIONS_CWD=<cartella> cargo test real_listing -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn real_listing() {
        let cwd = std::env::var("SPRITZER_SESSIONS_CWD").unwrap_or_default();
        let running = crate::boundary::platform::os::running_pids();
        let t = std::time::Instant::now();
        let v = list_with(&cwd, &mut Cache::default(), &|p| running.contains(&p));
        println!("{} sessioni in {:?}", v.len(), t.elapsed());
        for s in &v {
            println!("{:?} {} {:?} {} | {}", s.agent, s.id, s.active_pid, s.modified, s.title);
        }
    }

    #[test]
    fn claude_title_priority() {
        let user = r#"{"type":"user","cwd":"C:\\p","message":{"role":"user","content":"ciao mondo"}}"#;
        let ai = r#"{"type":"ai-title","aiTitle":"titolo-ai"}"#;
        let custom = r#"{"type":"custom-title","customTitle":"Mio nome"}"#;
        let last = r#"{"type":"last-prompt","lastPrompt":"ultimo"}"#;
        let m = claude_meta(&format!("{user}\n{ai}\n{last}\n"), "");
        assert_eq!(m.title, "titolo-ai");
        assert_eq!(m.cwd.as_deref(), Some("C:\\p"));
        assert!(m.has_user);
        // Il nome dato dall'utente vince anche se compare prima.
        assert_eq!(claude_meta(&format!("{custom}\n{ai}\n"), "").title, "Mio nome");
        // Vale l'ultimo record dello stesso tipo (anche nella coda).
        assert_eq!(claude_meta(ai, r#"{"type":"ai-title","aiTitle":"nuovo"}"#).title, "nuovo");
        // Senza titoli: primo messaggio umano (i comandi e i tool_result non contano).
        let cmd = r#"{"type":"user","message":{"content":"<command-name>/clear</command-name>"}}"#;
        let tool = r#"{"type":"user","message":{"content":[{"type":"tool_result","content":"x"}]}}"#;
        let m = claude_meta(&format!("{cmd}\n{tool}\n{user}\n"), "");
        assert_eq!(m.title, "ciao mondo");
    }

    #[test]
    fn claude_empty_session_has_no_user() {
        let m = claude_meta(r#"{"type":"mode","mode":"x"}"#, "");
        assert!(!m.has_user);
        assert_eq!(m.title, "");
    }

    #[test]
    fn titles_are_one_line_and_bounded() {
        assert_eq!(clean_title("a\n  b\tc"), "a b c");
        let long = "x".repeat(500);
        assert_eq!(clean_title(&long).chars().count(), TITLE_MAX);
    }

    #[test]
    fn ids_are_validated() {
        assert!(valid_id("6ce223b3-243f-4573-90c2-95a4cb625287"));
        assert!(!valid_id(""));
        assert!(!valid_id("a b"));
        assert!(!valid_id("x\" & calc"));
    }

    #[test]
    fn codex_meta_reads_first_user_message() {
        let head = [
            r#"{"type":"session_meta","payload":{"id":"abc-1","cwd":"C:\\p","instructions":"..."}}"#,
            r#"{"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"<environment_context>x</environment_context>"}]}}"#,
            r#"{"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"dal response item"}]}}"#,
            r#"{"type":"event_msg","payload":{"type":"user_message","message":"sistema il bug"}}"#,
        ]
        .join("\n");
        let m = codex_meta(&head).unwrap();
        assert_eq!((m.id.as_str(), m.cwd.as_str(), m.title.as_str()), ("abc-1", "C:\\p", "sistema il bug"));
        let m = codex_meta(&head.lines().take(3).collect::<Vec<_>>().join("\n")).unwrap();
        assert_eq!(m.title, "dal response item");
        assert!(codex_meta("non json").is_none());
    }

    #[test]
    fn scan_claude_lists_project_sessions() {
        let home = tmp("claude");
        let cwd = "C:\\work\\proj";
        let proj = home.join("projects").join(usage::encode_project_dir(cwd));
        std::fs::create_dir_all(proj.join("sub-id").join("subagents")).unwrap();
        let user = r#"{"type":"user","cwd":"C:\\work\\proj","message":{"content":"fai x"}}"#;
        std::fs::write(proj.join("aaa-1.jsonl"), format!("{user}\n{}\n", r#"{"type":"ai-title","aiTitle":"fai-x"}"#)).unwrap();
        std::fs::write(proj.join("bbb-2.jsonl"), "{\"type\":\"mode\"}\n").unwrap(); // vuota
        std::fs::write(proj.join("ccc-3.jsonl"), "{\"type\":\"mode\"}\n").unwrap(); // vuota ma attiva
        std::fs::create_dir_all(home.join("sessions")).unwrap();
        std::fs::write(home.join("sessions").join("42.json"), r#"{"pid":42,"sessionId":"ccc-3","cwd":"C:\\work\\proj"}"#).unwrap();
        std::fs::write(home.join("sessions").join("7.json"), r#"{"pid":7,"sessionId":"aaa-1"}"#).unwrap(); // pid morto
        let mut cache = Cache::default();
        let v = scan_claude(&home, cwd, &mut cache, &|p| p == 42);
        let ids: Vec<&str> = v.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(ids.len(), 2);
        assert!(ids.contains(&"aaa-1") && ids.contains(&"ccc-3"));
        let a = v.iter().find(|s| s.id == "aaa-1").unwrap();
        assert_eq!((a.title.as_str(), a.cwd.as_str(), a.active_pid), ("fai-x", "C:\\work\\proj", None));
        assert_eq!(v.iter().find(|s| s.id == "ccc-3").unwrap().active_pid, Some(42));
        // Un'altra cartella non ha sessioni.
        assert!(scan_claude(&home, "C:\\work\\other", &mut cache, &|_| false).is_empty());
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn delete_removes_transcript_and_subagents() {
        let home = tmp("delete");
        let cwd = "C:\\work\\del";
        let proj = home.join("projects").join(usage::encode_project_dir(cwd));
        std::fs::create_dir_all(proj.join("aaa-1").join("subagents")).unwrap();
        std::fs::write(proj.join("aaa-1").join("subagents").join("agent-x.jsonl"), "{}\n").unwrap();
        let user = r#"{"type":"user","message":{"content":"fai x"}}"#;
        std::fs::write(proj.join("aaa-1.jsonl"), format!("{user}\n")).unwrap();
        std::fs::write(proj.join("bbb-2.jsonl"), format!("{user}\n")).unwrap();
        let v = scan_claude(&home, cwd, &mut Cache::default(), &|_| false);
        let s = v.iter().find(|s| s.id == "aaa-1").unwrap();
        assert_eq!(s.path, proj.join("aaa-1.jsonl"));
        delete(s).unwrap();
        assert!(!proj.join("aaa-1.jsonl").exists() && !proj.join("aaa-1").exists());
        assert!(proj.join("bbb-2.jsonl").exists(), "le altre sessioni restano");
        // Percorso che non corrisponde all'id: rifiutato, il file resta.
        let wrong = SessionInfo { id: "zzz-9".into(), path: proj.join("bbb-2.jsonl"), ..s.clone() };
        assert!(delete(&wrong).is_err());
        assert!(proj.join("bbb-2.jsonl").exists());
        // Rollout di Codex: solo il file.
        let roll = home.join("rollout-2026-x.jsonl");
        std::fs::write(&roll, "{}\n").unwrap();
        let c = SessionInfo { agent: Agent::Codex, id: "id-c".into(), path: roll.clone(), ..s.clone() };
        delete(&c).unwrap();
        assert!(!roll.exists());
        let bad = SessionInfo { agent: Agent::Codex, path: proj.join("bbb-2.jsonl"), ..c };
        assert!(delete(&bad).is_err());
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn session_key_has_agent_and_id() {
        let s = SessionInfo { agent: Agent::Codex, id: "x-1".into(), title: String::new(), cwd: String::new(), modified: 0, active_pid: None, path: PathBuf::new() };
        assert_eq!(s.key(), "codex:x-1");
    }

    #[test]
    fn copilot_meta_and_scan() {
        let events = [
            r#"{"type":"session.start","data":{"sessionId":"11111111-2222-3333-4444-555555555555","cwd":"C:\\work\\proj","title":"Sistema login"}}"#,
            r#"{"type":"user.message","data":{"content":"sistema il login"}}"#,
        ]
        .join("\n");
        let m = copilot_meta(&events, "");
        assert_eq!((m.title.as_str(), m.cwd.as_deref(), m.has_user), ("Sistema login", Some("C:\\work\\proj"), true));
        let id = "11111111-2222-3333-4444-555555555555";
        let base = tmp("copilot");
        let root = base.join("session-state");
        let dir = root.join(id);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("events.jsonl"), &events).unwrap();
        let other = root.join("aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee");
        std::fs::create_dir_all(&other).unwrap();
        std::fs::write(other.join("events.jsonl"), r#"{"type":"session.start","data":{"cwd":"C:\\altrove"}}"#).unwrap();
        let v = scan_copilot(&root, "C:\\work\\proj", &mut Cache::default());
        assert_eq!(v.len(), 1);
        assert_eq!((v[0].agent, v[0].id.as_str(), v[0].title.as_str()), (Agent::Copilot, id, "Sistema login"));
        delete(&v[0]).unwrap();
        assert!(!dir.exists() && other.exists());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[cfg(feature = "sqlite")]
    #[test]
    fn scan_opencode_filters_by_cwd_and_skips_children() {
        let root = tmp("opencode");
        let db = root.join("opencode.db");
        let conn = rusqlite::Connection::open(&db).unwrap();
        conn.execute_batch(
            "CREATE TABLE project(id TEXT PRIMARY KEY, worktree TEXT);
             CREATE TABLE session_v2(id TEXT PRIMARY KEY, project_id TEXT, parent_id TEXT, title TEXT, directory TEXT, time_updated INTEGER, time_archived INTEGER);",
        )
        .unwrap();
        conn.execute_batch(
            "INSERT INTO project VALUES ('p1', 'C:/work/proj');
             INSERT INTO session_v2 VALUES ('ses_a', 'p1', NULL, 'Sessione A', 'C:/work/proj', 2000, NULL);
             INSERT INTO session_v2 VALUES ('ses_child', 'p1', 'ses_a', 'Child', 'C:/work/proj', 3000, NULL);
             INSERT INTO session_v2 VALUES ('ses_arch', 'p1', NULL, 'Archiviata', 'C:/work/proj', 4000, 10);
             INSERT INTO session_v2 VALUES ('ses_other', 'p1', NULL, 'Altrove', 'C:/other', 5000, NULL);",
        )
        .unwrap();
        drop(conn);
        let v = scan_opencode_db(&db, "C:\\work\\proj");
        assert_eq!(v.len(), 1);
        assert_eq!((v[0].agent, v[0].id.as_str(), v[0].title.as_str(), v[0].modified), (Agent::OpenCode, "ses_a", "Sessione A", 2));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn scan_codex_filters_by_cwd() {
        let root = tmp("codex");
        let day = root.join("2026").join("12").join("14");
        std::fs::create_dir_all(&day).unwrap();
        let roll = |id: &str, cwd: &str, msg: &str| {
            format!(
                "{}\n{}\n",
                serde_json::json!({"type":"session_meta","payload":{"id":id,"cwd":cwd}}),
                serde_json::json!({"type":"event_msg","payload":{"type":"user_message","message":msg}})
            )
        };
        std::fs::write(day.join("rollout-a.jsonl"), roll("id-a", "C:\\work\\proj", "primo")).unwrap();
        std::fs::write(day.join("rollout-b.jsonl"), roll("id-b", "C:\\other", "altro")).unwrap();
        std::fs::write(day.join("rollout-c.jsonl"), roll("id-c", "c:/work/proj/", "secondo")).unwrap();
        let mut cache = Cache::default();
        let v = scan_codex(&root, "C:\\work\\proj", &mut cache);
        let mut ids: Vec<&str> = v.iter().map(|s| s.id.as_str()).collect();
        ids.sort();
        assert_eq!(ids, ["id-a", "id-c"]);
        assert!(v.iter().all(|s| s.agent == Agent::Codex));
        let _ = std::fs::remove_dir_all(&root);
    }
}
