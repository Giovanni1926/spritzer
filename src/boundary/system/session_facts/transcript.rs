//! Ricerca del file di sessione (transcript/rollout/eventi) di un pane per i vari agenti.
//! Estratta da `usage.rs` perché la usano la barra del consumo, i subagent, la sezione SESSIONI
//! e i fatti della sessione.

use serde_json::Value;
use std::collections::HashMap;
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// Nome della cartella di progetto di Claude Code per un cwd.
pub fn encode_project_dir(cwd: &str) -> String {
    cwd.trim_end_matches(['\\', '/']).chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect()
}

/// Cartella di Claude Code: `CLAUDE_CONFIG_DIR` o `%USERPROFILE%\.claude`.
pub(crate) fn claude_home() -> Option<PathBuf> {
    if let Some(d) = std::env::var_os("CLAUDE_CONFIG_DIR") {
        return Some(PathBuf::from(d));
    }
    Some(PathBuf::from(std::env::var_os("USERPROFILE")?).join(".claude"))
}

pub(crate) fn claude_projects_dir() -> Option<PathBuf> {
    Some(claude_home()?.join("projects"))
}

pub(crate) fn claude_transcript(cwd: &str) -> Option<PathBuf> {
    let root = claude_projects_dir()?;
    let name = encode_project_dir(cwd);
    let mut dir = root.join(&name);
    if !dir.is_dir() {
        // Percorsi molto lunghi: Claude Code tronca il nome e aggiunge un suffisso.
        let prefix: String = name.chars().take(200).collect();
        dir = std::fs::read_dir(&root)
            .ok()?
            .flatten()
            .map(|e| e.path())
            .find(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.len() > name.len().min(200) && n.starts_with(&prefix)))?;
    }
    newest(std::fs::read_dir(dir).ok()?.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "jsonl")))
}

/// Sessione di Claude Code trovata fra i processi di un pane.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum PaneSession {
    /// Transcript della sessione.
    Transcript(PathBuf),
    /// Sessione appena aperta: il transcript non esiste ancora (niente dati da mostrare, e non
    /// quelli di un'altra sessione della stessa cartella).
    Pending,
}

/// Sessione di Claude Code che gira nel processo `root` o in un suo discendente. Claude Code
/// scrive `<CLAUDE_CONFIG_DIR>\sessions\<pid>.json` con `sessionId` e `cwd` della sessione
/// corrente (aggiornati anche dopo `/clear` e `/resume`). Il formato non è documentato: se il
/// file manca o cambia si passa al legame di hook/statusLine e poi al transcript più recente.
pub(crate) fn session_transcript(root: u32) -> Option<PaneSession> {
    session_transcript_in(&crate::boundary::platform::os::process_tree(root))
}

/// Come [`session_transcript`], cercando i file sessione fra i pid già raccolti del pane
/// (processi discendenti di [`crate::boundary::system::usage::Target`]).
pub(crate) fn session_transcript_in(pids: &[u32]) -> Option<PaneSession> {
    let home = claude_home()?;
    let projects = home.join("projects");
    let sessions = home.join("sessions");
    pids.iter().copied().find_map(|pid| {
        let bytes = std::fs::read(sessions.join(format!("{pid}.json"))).ok()?;
        let v: Value = serde_json::from_slice(&bytes).ok()?;
        if v["pid"].as_u64().is_some_and(|p| p != u64::from(pid)) {
            return None;
        }
        let id = v["sessionId"].as_str()?;
        Some(transcript_by_id(&projects, id, v["cwd"].as_str().unwrap_or_default()).map_or(PaneSession::Pending, PaneSession::Transcript))
    })
}

/// `<projects>\<cwd codificato>\<id>.jsonl`, altrimenti lo stesso file in un'altra cartella di
/// progetto (cwd cambiato o nome troncato). None se l'id non è valido o il file non c'è.
fn transcript_by_id(projects: &Path, id: &str, cwd: &str) -> Option<PathBuf> {
    if id.is_empty() || id.len() > 100 || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
        return None;
    }
    let file = format!("{id}.jsonl");
    let direct = projects.join(encode_project_dir(cwd)).join(&file);
    if direct.is_file() {
        return Some(direct);
    }
    std::fs::read_dir(projects).ok()?.flatten().map(|e| e.path().join(&file)).find(|p| p.is_file())
}

pub(crate) fn mtime(p: &Path) -> Option<SystemTime> {
    std::fs::metadata(p).and_then(|m| m.modified()).ok()
}

fn newest(paths: impl Iterator<Item = PathBuf>) -> Option<PathBuf> {
    paths.filter_map(|p| Some((mtime(&p)?, p))).max_by_key(|(t, _)| *t).map(|(_, p)| p)
}

pub(crate) fn codex_sessions_dir() -> Option<PathBuf> {
    if let Some(d) = std::env::var_os("CODEX_HOME") {
        return Some(PathBuf::from(d).join("sessions"));
    }
    Some(PathBuf::from(std::env::var_os("USERPROFILE")?).join(".codex").join("sessions"))
}

/// Database locale di opencode (`XDG_DATA_HOME\opencode\opencode.db`, altrimenti
/// `%USERPROFILE%\.local\share\opencode\opencode.db`).
pub(crate) fn opencode_db_path() -> Option<PathBuf> {
    if let Some(d) = std::env::var_os("XDG_DATA_HOME") {
        return Some(PathBuf::from(d).join("opencode").join("opencode.db"));
    }
    Some(PathBuf::from(std::env::var_os("USERPROFILE")?).join(".local").join("share").join("opencode").join("opencode.db"))
}

/// Cartella di stato delle sessioni di GitHub Copilot CLI (`COPILOT_HOME` o `%USERPROFILE%\.copilot`).
pub(crate) fn copilot_home() -> Option<PathBuf> {
    if let Some(d) = std::env::var_os("COPILOT_HOME") {
        return Some(PathBuf::from(d));
    }
    Some(PathBuf::from(std::env::var_os("USERPROFILE")?).join(".copilot"))
}

pub(crate) fn copilot_sessions_dir() -> Option<PathBuf> {
    Some(copilot_home()?.join("session-state"))
}

pub(crate) fn same_dir(a: &str, b: &str) -> bool {
    let norm = |s: &str| s.trim_start_matches(r"\\?\").replace('/', "\\").trim_end_matches('\\').to_lowercase();
    norm(a) == norm(b)
}

/// Sottocartelle ordinate per nome decrescente (anni, mesi, giorni).
pub(crate) fn subdirs_desc(p: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(p).map(|r| r.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect()).unwrap_or_default();
    v.sort_by(|a, b| b.cmp(a));
    v
}

/// Cwd dalla prima riga (`session_meta`) di un rollout Codex.
fn parse_rollout_cwd(line: &str) -> Option<String> {
    let v: Value = serde_json::from_str(line).ok()?;
    let p = if v["payload"].is_object() { &v["payload"] } else { &v };
    let outer = v["type"].as_str().unwrap_or_default();
    if outer == "session_meta" || (p["cwd"].is_string() && p["id"].is_string()) {
        p["cwd"].as_str().map(str::to_string)
    } else {
        v["cwd"].as_str().map(str::to_string)
    }
}

/// Cwd di un rollout Codex, dalla sua prima riga.
pub(crate) fn rollout_cwd(p: &Path) -> Option<String> {
    let mut f = File::open(p).ok()?;
    let mut buf = vec![0u8; 64 * 1024];
    let n = f.read(&mut buf).ok()?;
    let line = buf[..n].split(|b| *b == b'\n').next()?;
    parse_rollout_cwd(std::str::from_utf8(line).ok()?)
}

/// Rollout di Codex più recente della cartella `cwd` dentro `root`.
pub(crate) fn find_codex_rollout_in(root: &Path, cwd: &str, cache: &mut HashMap<PathBuf, Option<String>>) -> Option<PathBuf> {
    // Ultimi 7 giorni con sessioni: anni -> mesi -> giorni, dal più recente.
    let mut days = Vec::new();
    'outer: for y in subdirs_desc(root) {
        for m in subdirs_desc(&y) {
            for d in subdirs_desc(&m) {
                days.push(d);
                if days.len() >= 7 {
                    break 'outer;
                }
            }
        }
    }
    let mut files: Vec<(SystemTime, PathBuf)> = days
        .iter()
        .flat_map(|d| std::fs::read_dir(d).into_iter().flatten().flatten().map(|e| e.path()))
        .filter(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("rollout-") && n.ends_with(".jsonl")))
        .filter_map(|p| Some((mtime(&p)?, p)))
        .collect();
    files.sort_by_key(|f| std::cmp::Reverse(f.0));
    for (_, p) in files {
        let c = cache.entry(p.clone()).or_insert_with(|| rollout_cwd(&p));
        if c.as_deref().is_some_and(|c| same_dir(c, cwd)) {
            return Some(p);
        }
    }
    None
}

/// Rollout di Codex più recente della cartella `cwd` in `%USERPROFILE%\.codex\sessions`.
pub(crate) fn find_codex_rollout(cwd: &str, cache: &mut HashMap<PathBuf, Option<String>>) -> Option<PathBuf> {
    let root = codex_sessions_dir()?;
    find_codex_rollout_in(&root, cwd, cache)
}

/// Cwd annidato in un evento Copilot (`context.cwd`, `cwd`, `workingDirectory`…).
fn copilot_event_cwd(v: &Value) -> Option<&str> {
    match v {
        Value::Object(map) => {
            for (k, val) in map {
                let nk: String = k.chars().filter(|c| c.is_ascii_alphanumeric()).map(|c| c.to_ascii_lowercase()).collect();
                if matches!(nk.as_str(), "cwd" | "workingdirectory" | "workdir") {
                    if let Some(s) = val.as_str().map(str::trim).filter(|s| !s.is_empty()) {
                        return Some(s);
                    }
                }
            }
            map.values().find_map(copilot_event_cwd)
        }
        Value::Array(items) => items.iter().find_map(copilot_event_cwd),
        _ => None,
    }
}

/// Cwd da un `events.jsonl` di GitHub Copilot CLI: `session.start` (o ripresa/cambio cartella)
/// nei primi eventi. Tollera i nomi dei campi delle diverse versioni della CLI.
fn copilot_cwd(p: &Path) -> Option<String> {
    let mut f = File::open(p).ok()?;
    let mut buf = vec![0u8; 64 * 1024];
    let n = f.read(&mut buf).ok()?;
    for line in buf[..n].split(|b| *b == b'\n').take(50) {
        let Ok(l) = std::str::from_utf8(line) else { continue };
        let Ok(v) = serde_json::from_str::<Value>(l) else { continue };
        let ty = v["type"].as_str().or_else(|| v["event"].as_str()).unwrap_or_default();
        if matches!(ty, "session.start" | "session.resume" | "session.context_changed") {
            if let Some(c) = copilot_event_cwd(&v["data"]) {
                return Some(c.to_string());
            }
        }
    }
    None
}

/// `events.jsonl` di GitHub Copilot CLI più recente della cartella `cwd` dentro `root`.
pub(crate) fn find_copilot_events_in(root: &Path, cwd: &str, cache: &mut HashMap<PathBuf, Option<String>>) -> Option<PathBuf> {
    let mut files: Vec<(SystemTime, PathBuf)> = std::fs::read_dir(root)
        .ok()?
        .flatten()
        .map(|e| e.path().join("events.jsonl"))
        .filter_map(|p| Some((mtime(&p)?, p)))
        .collect();
    files.sort_by_key(|f| std::cmp::Reverse(f.0));
    for (_, p) in files.into_iter().take(60) {
        let c = cache.entry(p.clone()).or_insert_with(|| copilot_cwd(&p));
        if c.as_deref().is_some_and(|c| same_dir(c, cwd)) {
            return Some(p);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_project_dir() {
        assert_eq!(encode_project_dir(r"C:\Users\mario.rossi\My Docs - X\app_1"), "C--Users-mario-rossi-My-Docs---X-app-1");
        assert_eq!(encode_project_dir(r"D:\work\"), "D--work");
    }

    #[test]
    fn finds_transcript_by_session_id() {
        let root = std::env::temp_dir().join(format!("spritzer-usage-byid-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let cwd = r"C:\work\app";
        let own = root.join(encode_project_dir(cwd));
        let other = root.join("C--elsewhere");
        std::fs::create_dir_all(&own).unwrap();
        std::fs::create_dir_all(&other).unwrap();
        std::fs::write(own.join("aaa-1.jsonl"), "").unwrap();
        std::fs::write(own.join("bbb-2.jsonl"), "").unwrap(); // più recente, ma di un'altra sessione
        std::fs::write(other.join("ccc-3.jsonl"), "").unwrap();
        assert_eq!(transcript_by_id(&root, "aaa-1", cwd), Some(own.join("aaa-1.jsonl")));
        assert_eq!(transcript_by_id(&root, "ccc-3", cwd), Some(other.join("ccc-3.jsonl")), "cwd cambiato: si cerca nelle altre cartelle");
        assert_eq!(transcript_by_id(&root, "zzz", cwd), None, "transcript non ancora creato");
        assert_eq!(transcript_by_id(&root, r"..\aaa-1", cwd), None);
        assert_eq!(transcript_by_id(&root, "", cwd), None);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn finds_codex_rollout_and_copilot_events_by_cwd() {
        let root = std::env::temp_dir().join(format!("spritzer-session-facts-find-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let day = root.join("codex").join("2026").join("12").join("22");
        std::fs::create_dir_all(&day).unwrap();
        let rollout = day.join("rollout-abc.jsonl");
        std::fs::write(&rollout, r#"{"type":"session_meta","payload":{"id":"abc","cwd":"C:\\work\\app"}}"#).unwrap();
        let mut cache = HashMap::new();
        assert_eq!(find_codex_rollout_in(&root.join("codex"), r"c:/work/app/", &mut cache), Some(rollout.clone()));
        assert_eq!(find_codex_rollout_in(&root.join("codex"), r"C:\altro", &mut cache.clone()), None);

        let copilot = root.join("copilot");
        let mine = copilot.join("sess-a");
        let other = copilot.join("sess-b");
        std::fs::create_dir_all(&mine).unwrap();
        std::fs::create_dir_all(&other).unwrap();
        std::fs::write(mine.join("events.jsonl"), r#"{"type":"session.start","data":{"context":{"cwd":"C:\\work\\app"}}}"#).unwrap();
        std::fs::write(other.join("events.jsonl"), r#"{"type":"session.start","data":{"context":{"cwd":"C:\\altro"}}}"#).unwrap();
        let mut cache = HashMap::new();
        assert_eq!(find_copilot_events_in(&copilot, r"c:/work/app", &mut cache), Some(mine.join("events.jsonl")));
        assert_eq!(find_copilot_events_in(&copilot, r"C:\manca", &mut cache), None);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn copilot_cwd_reads_nested_and_snake_fields() {
        let v = serde_json::json!({"context": {"working_directory": r"C:\work\app"}});
        assert_eq!(copilot_event_cwd(&v), Some(r"C:\work\app"));
        let v = serde_json::json!({"data": {"CWD": ""}, "nested": {"workDir": r"D:\altro"}});
        assert_eq!(copilot_event_cwd(&v), Some(r"D:\altro"));
        assert_eq!(copilot_event_cwd(&serde_json::json!({"x": 1})), None);

        let root = std::env::temp_dir().join(format!("spritzer-copilot-cwd-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let dir = root.join("sess-1");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("events.jsonl"),
            "{\"type\":\"session.resume\",\"data\":{\"working_directory\":\"C:\\\\work\\\\app\"}}\n",
        )
        .unwrap();
        let mut cache = HashMap::new();
        assert_eq!(
            find_copilot_events_in(&root, r"c:/work/app", &mut cache),
            Some(dir.join("events.jsonl"))
        );
        let _ = std::fs::remove_dir_all(&root);
    }
}
