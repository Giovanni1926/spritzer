//! Sessioni degli agenti (Claude Code, Codex) di una cartella, per la sezione SESSIONI
//! dell'explorer (`src/boundary/ui/explorer/sessions_section.rs`). Studio e formati in
//! `docs/STUDIO-SESSIONI.md`.
//!
//! - **Claude Code**: `<claude home>\projects\<cwd codificato>\<id>.jsonl`; titolo dall'ultimo
//!   record `custom-title` / `agent-name` / `ai-title` / `last-prompt`, altrimenti dal primo
//!   messaggio utente. Attive: `<claude home>\sessions\<pid>.json` con il pid vivo.
//! - **Codex**: `<codex home>\sessions\YYYY\MM\DD\rollout-*.jsonl`, `session_meta` (id, cwd) in
//!   prima riga; titolo dal primo messaggio utente.
//!
//! Di ogni file si leggono solo testa e coda ([`EDGE`]), con cache per (dimensione, mtime). La
//! scansione gira nel thread `sessions` ([`Lister`]), che sveglia la UI con `Wake::Sessions`.

use super::usage::{self, Agent};
use crate::control::input::{Wake, Waker};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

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
    let p = &s.path;
    let name = p.file_name().and_then(|n| n.to_str()).unwrap_or_default();
    let ok = valid_id(&s.id)
        && match s.agent {
            Agent::Claude => name == format!("{}.jsonl", s.id),
            Agent::Codex => name.starts_with("rollout-") && name.ends_with(".jsonl"),
        };
    if !ok {
        return Err(std::io::Error::other(crate::entity::i18n::tr("file della sessione non riconosciuto")));
    }
    std::fs::remove_file(p)?;
    if s.agent == Agent::Claude {
        let dir = p.with_extension("");
        if dir.is_dir() {
            std::fs::remove_dir_all(dir)?;
        }
    }
    Ok(())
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

/// Sessioni di Claude Code e Codex della cartella `cwd`, ognuna in ordine dalla più recente.
fn list_with(cwd: &str, cache: &mut Cache, alive: &dyn Fn(u32) -> bool) -> Vec<SessionInfo> {
    let mut v = usage::claude_home().map(|h| scan_claude(&h, cwd, cache, alive)).unwrap_or_default();
    if let Some(s) = usage::codex_sessions_dir() {
        v.extend(scan_codex(&s, cwd, cache));
    }
    v
}

// ---------- thread ----------

#[derive(Default)]
struct State {
    cwd: String,
    want: bool,
    kick: bool,
    quit: bool,
    /// Cartella e sessioni dell'ultima scansione.
    result: Option<(String, Arc<Vec<SessionInfo>>)>,
}

type Shared = Arc<(Mutex<State>, Condvar)>;

/// Thread che tiene aggiornate le sessioni della cartella del workspace.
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
        if want && !cwd.is_empty() && !self.started {
            self.started = true;
            let (shared, waker) = (self.shared.clone(), self.waker.clone());
            let _ = std::thread::Builder::new().name("sessions".into()).spawn(move || worker(shared, waker));
        }
    }

    /// Nuova scansione subito (tasto ⟳).
    pub fn kick(&self) {
        let (lock, cv) = &*self.shared;
        lock.lock().unwrap().kick = true;
        cv.notify_all();
    }

    /// Sessioni dell'ultima scansione, se riguarda `cwd`.
    pub fn sessions(&self, cwd: &str) -> Option<Arc<Vec<SessionInfo>>> {
        let s = self.shared.0.lock().unwrap();
        s.result.as_ref().filter(|(c, _)| c == cwd).map(|(_, v)| v.clone())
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
        let cwd = {
            let mut s = lock.lock().unwrap();
            loop {
                if s.quit {
                    return;
                }
                if s.want && !s.cwd.is_empty() && s.kick {
                    break;
                }
                if !s.want || s.cwd.is_empty() {
                    s = cv.wait(s).unwrap();
                    continue;
                }
                let (g, t) = cv.wait_timeout(s, POLL).unwrap();
                s = g;
                if t.timed_out() {
                    break;
                }
            }
            s.kick = false;
            s.cwd.clone()
        };
        let running: HashSet<u32> = crate::boundary::platform::os::running_pids();
        let list = list_with(&cwd, &mut cache, &|pid| running.contains(&pid));
        let mut s = lock.lock().unwrap();
        let changed = s.result.as_ref().is_none_or(|(c, v)| *c != cwd || **v != list);
        if changed {
            s.result = Some((cwd, Arc::new(list)));
            drop(s);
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
