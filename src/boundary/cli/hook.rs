//! Bridge degli hook di Claude Code: `spritzer.exe hook` dice a spritzer quando Claude Code
//! aspetta una tua risposta (stato `blocked`), lavora o ha finito, senza OSC 7501.
//!
//! Claude Code esegue i comandi hook come processi figli e passa su stdin un JSON con
//! `hook_event_name` (più `notification_type`, `tool_name`, ...). Fonte:
//! <https://code.claude.com/docs/en/hooks> (consultata il 2026-12-11). Lo stdout di un hook non
//! arriva al terminale, quindi serve un canale verso la finestra:
//! - spritzer mette nell'ambiente di ogni pane `SPRITZER_HWND` (la finestra) e `SPRITZER_PANE`
//!   (l'id del pane); Claude Code e i suoi hook li ereditano;
//! - `spritzer.exe hook` consegna `<pane> <stato>` a quella finestra con
//!   `platform::os::send_to_window` (su Windows `WM_COPYDATA`, dopo aver controllato che sia
//!   davvero una finestra di spritzer).
//!
//! Scartato: scrivere una OSC su `CONOUT$`. Il hook gira sotto Git Bash con le pipe come
//! handle standard e, se Claude Code lo avvia con `windowsHide`, senza console; l'eventuale
//! sequenza si mescolerebbe comunque con il ridisegno di Ink.
//!
//! Senza spritzer (variabili assenti, finestra chiusa) il comando legge stdin, non stampa
//! nulla ed esce con 0: Claude Code non se ne accorge.
//!
//! Il collegamento è esplicito (riga "Collega Claude Code (hook)" nelle impostazioni), come
//! per la statusLine: backup di `settings.json`, voci aggiunte accanto a quelle dell'utente e
//! tolte allo scollegamento senza toccare il resto.
//!
//! Controlli della finestra per sessione (#161): il file dei controlli
//! `%LOCALAPPDATA%\spritzer\controls\<session_id>.json` (formato di #159) dichiara i controlli
//! registrati da un prompt mandato dalla finestra. Campi: `session_id`, `window` (solo i
//! controlli registrati dalla finestra possono rifiutare), `verify`, `scope` (file consentiti
//! per `Edit`/`Write`) e `context`. Se il perimetro c'è, `PreToolUse` su `Edit` e `Write` fuori
//! dal perimetro risponde `permissionDecision: "deny"` con il motivo; i comandi shell non sono
//! controllati. Senza file, con il file di un'altra sessione o con un file rovinato l'hook fa
//! come prima (nessuno stdout, codice 0); l'errore del file rovinato va in
//! `%LOCALAPPDATA%\spritzer\hook.log`.

use crate::boundary::cli::statusline::{backup, claude_settings_path, exe_command, read_settings, write_settings, LinkState};
use crate::entity::term::prompt::Signal;
use serde_json::{Value, json};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use crate::boundary::platform::os;

pub const SUBCOMMAND: &str = "hook";
pub const ENV_HWND: &str = "SPRITZER_HWND";
pub const ENV_PANE: &str = "SPRITZER_PANE";
/// Oltre questa dimensione lo stdin del hook si scarta (i JSON degli hook sono piccoli, ma
/// `tool_input` può contenere un file intero).
const MAX_STDIN: u64 = 4 << 20;

/// Eventi collegati e loro `matcher` (`None` = tutti, o evento senza matcher).
const EVENTS: [(&str, Option<&str>); 7] = [
    ("PermissionRequest", None),
    ("Notification", None),
    ("PreToolUse", Some(PRETOOLUSE_TOOLS)),
    ("PostToolUse", Some(QUESTION_TOOLS)),
    ("UserPromptSubmit", None),
    ("Stop", None),
    ("SessionEnd", None),
];
/// Strumenti che fanno una domanda all'utente (scelte, approvazione del piano).
const QUESTION_TOOLS: &str = "AskUserQuestion|ExitPlanMode";
/// Strumenti ascoltati in `PreToolUse`: domande e modifica dei file (perimetro).
const PRETOOLUSE_TOOLS: &str = "AskUserQuestion|ExitPlanMode|Edit|Write";

impl Signal {
    pub fn as_str(self) -> &'static str {
        match self {
            Signal::Blocked => "blocked",
            Signal::Working => "working",
            Signal::Done => "done",
            Signal::Clear => "clear",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "blocked" => Signal::Blocked,
            "working" => Signal::Working,
            "done" => Signal::Done,
            "clear" => Signal::Clear,
            _ => return None,
        })
    }
}

/// Stato comunicato da un evento hook. `event` viene da `hook_event_name` (o, se manca,
/// dall'argomento della riga di comando).
pub fn signal(event: &str, v: &Value) -> Option<Signal> {
    let tool = v["tool_name"].as_str().unwrap_or_default();
    let asks = QUESTION_TOOLS.split('|').any(|t| t == tool);
    match event {
        "PermissionRequest" => Some(Signal::Blocked),
        "Notification" => {
            let kind = v["notification_type"].as_str().unwrap_or_default();
            let msg = v["message"].as_str().unwrap_or_default().to_ascii_lowercase();
            // `idle_prompt` (in attesa da 60 s dopo aver finito) e `auth_success` non cambiano nulla.
            let blocked = matches!(kind, "permission_prompt" | "elicitation_dialog")
                || (kind.is_empty() && msg.contains("permission"));
            blocked.then_some(Signal::Blocked)
        }
        "PreToolUse" if asks => Some(Signal::Blocked),
        "PostToolUse" | "PostToolUseFailure" if asks => Some(Signal::Working),
        "UserPromptSubmit" => Some(Signal::Working),
        "Stop" => Some(Signal::Done),
        "SessionEnd" => Some(Signal::Clear),
        _ => None,
    }
}

/// Testo del messaggio verso la finestra: `<pane> <stato>`.
pub fn encode(pane: u32, sig: Signal) -> String {
    format!("{pane} {}", sig.as_str())
}

pub fn decode(data: &[u8]) -> Option<(u32, Signal)> {
    let s = std::str::from_utf8(data).ok()?;
    let (pane, sig) = s.trim().split_once(' ')?;
    Some((pane.parse().ok()?, Signal::parse(sig)?))
}

// ---------- sottocomando `spritzer.exe hook [evento]` ----------

/// Entry point del sottocomando: veloce, silenzioso, sempre codice di uscita 0.
pub fn run(arg: Option<&str>) {
    let mut raw = Vec::new();
    let _ = std::io::stdin().take(MAX_STDIN).read_to_end(&mut raw);
    let body = raw.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&raw);
    let v: Value = serde_json::from_slice(body).unwrap_or(Value::Null);
    // Ogni evento porta `transcript_path`: lega la sessione al pane per la barra del contesto.
    crate::boundary::cli::statusline::record_pane_session(&v);
    let event = v["hook_event_name"].as_str().or(arg).unwrap_or_default();
    if let Some(out) = respond(event, &v) {
        println!("{out}");
    }
    let Some(sig) = signal(event, &v) else { return };
    let env = |k| std::env::var(k).ok().and_then(|s| s.trim().parse::<u64>().ok());
    if let (Some(hwnd), Some(pane)) = (env(ENV_HWND), env(ENV_PANE)) {
        send(hwnd as isize, pane as u32, sig);
    }
}

fn send(window: isize, pane: u32, sig: Signal) -> bool {
    os::send_to_window(window, encode(pane, sig).as_bytes())
}

// ---------- controlli della finestra per sessione ----------

/// Cartella dei file dei controlli per sessione (`%LOCALAPPDATA%\spritzer\controls`).
pub fn controls_dir() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("spritzer").join("controls"))
}

/// Nome di file sicuro per un `session_id` (stessa regola di `statusline::session_file`).
fn session_stem(session_id: &str) -> String {
    let s: String = session_id.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_').take(100).collect();
    if s.is_empty() { "unknown".into() } else { s }
}

/// File dei controlli della sessione dentro `dir`.
pub fn controls_file(dir: &Path, session_id: &str) -> PathBuf {
    dir.join(format!("{}.json", session_stem(session_id)))
}

/// File di log degli errori dell'hook (`%LOCALAPPDATA%\spritzer\hook.log`).
pub fn log_path() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("spritzer").join("hook.log"))
}

fn log_error(msg: &str) {
    let Some(path) = log_path() else { return };
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let ts = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
        let _ = writeln!(f, "{ts} hook: {msg}");
    }
}

/// Una voce di contesto aggiunto (`additionalContext`) per un evento e, se serve, uno strumento.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ContextEntry {
    pub event: Option<String>,
    pub tool: Option<String>,
    pub text: String,
}

/// Contenuto del file dei controlli di una sessione (formato di #159).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PromptControls {
    pub session_id: String,
    /// Registrati da un prompt mandato dalla finestra: solo questi possono bloccare o rifiutare.
    pub window: bool,
    /// Comando di verifica dichiarato nel prompt (controllato allo `Stop` da #159).
    #[allow(dead_code)]
    pub verify: Option<String>,
    /// File consentiti per `Edit`/`Write` (perimetro dichiarato nel prompt).
    pub scope: Vec<String>,
    /// Contesto da aggiungere agli eventi.
    pub context: Vec<ContextEntry>,
}

fn verify_command(v: &Value) -> Option<String> {
    let text = match v {
        Value::String(s) => s.as_str(),
        Value::Object(o) => o.get("command").or_else(|| o.get("cmd")).and_then(Value::as_str)?,
        _ => return None,
    };
    let t = text.trim();
    (!t.is_empty()).then(|| t.to_string())
}

fn push_scope(v: &Value, out: &mut Vec<String>) {
    match v {
        Value::String(s) => {
            let t = s.trim();
            if !t.is_empty() {
                out.push(t.to_string());
            }
        }
        Value::Array(a) => {
            for x in a {
                push_scope(x, out);
            }
        }
        Value::Object(o) => {
            for k in ["files", "paths", "include"] {
                if let Some(x) = o.get(k) {
                    push_scope(x, out);
                }
            }
        }
        _ => {}
    }
}

fn push_context(v: &Value, inherited_event: Option<&str>, out: &mut Vec<ContextEntry>) {
    match v {
        Value::String(s) => {
            let t = s.trim();
            if !t.is_empty() {
                out.push(ContextEntry { event: inherited_event.map(str::to_string), tool: None, text: t.to_string() });
            }
        }
        Value::Array(a) => {
            for x in a {
                push_context(x, inherited_event, out);
            }
        }
        Value::Object(o) => {
            let text = o.get("text").or_else(|| o.get("context")).or_else(|| o.get("message")).and_then(Value::as_str);
            if let Some(text) = text {
                let text = text.trim();
                if text.is_empty() {
                    return;
                }
                let event: Vec<Option<String>> = match o.get("event").or_else(|| o.get("evento")) {
                    Some(Value::Array(a)) => a.iter().map(|x| x.as_str().map(str::to_string)).collect(),
                    Some(Value::String(s)) => vec![Some(s.clone())],
                    _ => vec![inherited_event.map(str::to_string)],
                };
                let tool = match o.get("tool").or_else(|| o.get("tools")) {
                    Some(Value::Array(a)) => Some(a.iter().filter_map(Value::as_str).collect::<Vec<_>>().join("|")),
                    Some(Value::String(s)) => Some(s.clone()),
                    _ => None,
                };
                for e in event {
                    out.push(ContextEntry { event: e, tool: tool.clone(), text: text.to_string() });
                }
            } else {
                // Mappa evento → testo.
                for (k, x) in o {
                    push_context(x, Some(k), out);
                }
            }
        }
        _ => {}
    }
}

impl PromptControls {
    pub fn parse(text: &str) -> Result<Self, String> {
        let v: Value = serde_json::from_str(text).map_err(|e| format!("non è JSON: {e}"))?;
        let Some(obj) = v.as_object() else { return Err("il file non è un oggetto JSON".into()) };
        let session_id = obj
            .get("session_id")
            .or_else(|| obj.get("session"))
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim()
            .to_string();
        let window = obj
            .get("window")
            .or_else(|| obj.get("from_window"))
            .and_then(Value::as_bool)
            .unwrap_or_else(|| obj.get("origin").and_then(Value::as_str) == Some("window"));
        let verify = obj
            .get("verify")
            .or_else(|| obj.get("verification"))
            .and_then(verify_command)
            .or_else(|| obj.get("verify_command").and_then(verify_command));
        let mut scope = Vec::new();
        for k in ["scope", "perimeter"] {
            if let Some(x) = obj.get(k) {
                push_scope(x, &mut scope);
            }
        }
        let mut context = Vec::new();
        for k in ["context", "additionalContext", "additional_context"] {
            if let Some(x) = obj.get(k) {
                push_context(x, None, &mut context);
            }
        }
        Ok(Self { session_id, window, verify, scope, context })
    }
}

fn load_controls(path: &Path, session: &str, log: &dyn Fn(&str)) -> Option<PromptControls> {
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return None,
        Err(e) => {
            log(&format!("file dei controlli {}: {e}", path.display()));
            return None;
        }
    };
    match PromptControls::parse(&text) {
        Ok(c) if c.session_id.is_empty() || c.session_id == session => Some(c),
        // File di un'altra sessione: come se non ci fosse.
        Ok(_) => None,
        Err(e) => {
            log(&format!("file dei controlli {}: {e}", path.display()));
            None
        }
    }
}

fn normalize_path(cwd: &str, raw: &str) -> String {
    let raw = raw.trim().trim_matches('"').trim_matches('\'');
    let p = raw.replace('\\', "/");
    let p = p.strip_prefix("./").unwrap_or(&p).to_string();
    let is_abs = p.starts_with('/') || (p.len() >= 2 && p.as_bytes()[1] == b':');
    let full = if is_abs {
        p
    } else {
        let c = cwd.trim().replace('\\', "/");
        let c = c.trim_end_matches('/');
        if c.is_empty() { p } else { format!("{c}/{p}") }
    };
    let mut parts: Vec<&str> = Vec::new();
    for seg in full.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            s => parts.push(s),
        }
    }
    parts.join("/")
}

fn path_in_scope(cwd: &str, path: &str, scope: &[String]) -> bool {
    let file = normalize_path(cwd, path);
    scope.iter().any(|raw| {
        let entry = normalize_path(cwd, raw);
        let entry = entry.trim_end_matches('/');
        if entry.is_empty() {
            return false;
        }
        file.eq_ignore_ascii_case(entry)
            || (file.get(..entry.len()).is_some_and(|h| h.eq_ignore_ascii_case(entry))
                && file.as_bytes().get(entry.len()) == Some(&b'/'))
    })
}

fn response_with(event: &str, v: &Value, controls_path: &Path, log: &dyn Fn(&str)) -> Option<String> {
    let session = v["session_id"].as_str().unwrap_or_default().trim();
    if session.is_empty() {
        return None;
    }
    let controls = load_controls(controls_path, session, log)?;
    let tool = v["tool_name"].as_str().unwrap_or_default();
    if event == "PreToolUse" && controls.window && matches!(tool, "Edit" | "Write") && !controls.scope.is_empty() {
        if let Some(path) = v["tool_input"]["file_path"].as_str().map(str::trim).filter(|p| !p.is_empty()) {
            let cwd = v["cwd"].as_str().unwrap_or_default();
            if !path_in_scope(cwd, path, &controls.scope) {
                let reason = format!(
                    "Modifica fuori dal perimetro dichiarato nel prompt: {path} non è fra i file consentiti ({}).",
                    controls.scope.join(", ")
                );
                let mut out = json!({
                    "hookSpecificOutput": {
                        "hookEventName": "PreToolUse",
                        "permissionDecision": "deny",
                        "permissionDecisionReason": reason
                    }
                });
                // Le voci di contesto per lo strumento restano informative anche sul rifiuto.
                let context: Vec<&str> = controls
                    .context
                    .iter()
                    .filter(|e| e.event.as_deref().is_none_or(|ev| ev == "*" || ev.eq_ignore_ascii_case(event)))
                    .filter(|e| match e.tool.as_deref() {
                        None => true,
                        Some(t) => t.split('|').any(|x| x.trim().eq_ignore_ascii_case(tool)),
                    })
                    .map(|e| e.text.as_str())
                    .collect();
                if !context.is_empty() {
                    out["hookSpecificOutput"]["additionalContext"] = json!(context.join("\n"));
                }
                return Some(out.to_string());
            }
        }
    }
    None
}

/// Risposta JSON da stampare su stdout per l'evento, se c'è; `None` = nessun output.
pub fn respond(event: &str, v: &Value) -> Option<String> {
    let session = v["session_id"].as_str().unwrap_or_default().trim();
    if session.is_empty() {
        return None;
    }
    let dir = controls_dir()?;
    let path = controls_file(&dir, session);
    response_with(event, v, &path, &log_error)
}

// ---------- collegamento in settings.json ----------

fn is_hook_command(cmd: &str) -> bool {
    let c = cmd.trim().to_ascii_lowercase();
    c.contains("spritzer") && c.split_whitespace().nth_back(0) == Some(SUBCOMMAND)
}

/// Gruppi `{matcher, hooks: [...]}` di un evento che contengono il bridge con il `matcher`
/// atteso (`None` = gruppo senza matcher): ricollegare aggiorna i matcher vecchi.
fn has_bridge(groups: &Value, matcher: Option<&str>) -> bool {
    let Some(gs) = groups.as_array() else { return false };
    gs.iter().any(|g| {
        let matcher_ok = match matcher {
            Some(m) => g.get("matcher").and_then(Value::as_str) == Some(m),
            None => g.get("matcher").is_none_or(Value::is_null),
        };
        matcher_ok
            && g["hooks"]
                .as_array()
                .is_some_and(|hs| hs.iter().any(|h| h["command"].as_str().is_some_and(is_hook_command)))
    })
}

pub fn link_state(path: &Path) -> LinkState {
    match read_settings(path) {
        Ok(v) if EVENTS.iter().all(|(e, m)| has_bridge(&v["hooks"][*e], *m)) => LinkState::Linked,
        Ok(_) => LinkState::NotLinked,
        Err(e) => LinkState::Invalid(e),
    }
}

/// Toglie le voci del bridge da `v["hooks"]`, eliminando gruppi ed eventi rimasti vuoti.
/// Restituisce true se ha tolto qualcosa.
fn strip_bridge(v: &mut Value) -> bool {
    let Some(hooks) = v.get_mut("hooks").and_then(Value::as_object_mut) else { return false };
    let mut changed = false;
    for groups in hooks.values_mut() {
        let Some(gs) = groups.as_array_mut() else { continue };
        for g in gs.iter_mut() {
            if let Some(hs) = g.get_mut("hooks").and_then(Value::as_array_mut) {
                let before = hs.len();
                hs.retain(|h| !h["command"].as_str().is_some_and(is_hook_command));
                changed |= hs.len() != before;
            }
        }
        gs.retain(|g| g["hooks"].as_array().is_none_or(|hs| !hs.is_empty()));
    }
    hooks.retain(|_, gs| gs.as_array().is_none_or(|a| !a.is_empty()));
    if hooks.is_empty()
        && let Some(o) = v.as_object_mut()
    {
        o.shift_remove("hooks");
    }
    changed
}

/// Collega il bridge: un gruppo per evento, in coda a quelli dell'utente.
pub fn link(path: &Path, command: &str) -> Result<(), String> {
    let mut v = read_settings(path)?;
    if !v["hooks"].is_null() && !v["hooks"].is_object() {
        return Err(crate::entity::i18n::tr("settings.json: \"hooks\" non è un oggetto").into());
    }
    backup(path).map_err(|e| crate::entity::i18n::fill("backup di settings.json: {}", &[&e.to_string()]))?;
    strip_bridge(&mut v);
    if v.get("hooks").is_none() {
        v["hooks"] = json!({});
    }
    for (event, matcher) in EVENTS {
        let mut group = json!({ "hooks": [{ "type": "command", "command": command, "timeout": 10 }] });
        if let Some(m) = matcher {
            group["matcher"] = json!(m);
        }
        let groups = &mut v["hooks"][event];
        if !groups.is_array() {
            *groups = json!([]);
        }
        if let Some(a) = groups.as_array_mut() {
            a.push(group);
        }
    }
    write_settings(path, &v).map_err(|e| e.to_string())
}

/// Scollega il bridge (le altre voci restano).
pub fn unlink(path: &Path) -> Result<(), String> {
    let mut v = read_settings(path)?;
    let mut probe = v.clone();
    if !strip_bridge(&mut probe) {
        return Ok(());
    }
    backup(path).map_err(|e| crate::entity::i18n::fill("backup di settings.json: {}", &[&e.to_string()]))?;
    strip_bridge(&mut v);
    write_settings(path, &v).map_err(|e| e.to_string())
}

// ---------- riga delle impostazioni ----------

/// Tempo entro cui va ripetuto ←/→ per confermare.
const CONFIRM: Duration = Duration::from_secs(8);

pub fn row_value(pending: Option<Instant>) -> String {
    let Some(path) = claude_settings_path() else { return "—".into() };
    let armed = pending.is_some_and(|t| t.elapsed() < CONFIRM);
    match (link_state(&path), armed) {
        (LinkState::Linked, true) => "Premi di nuovo per scollegare".into(),
        (LinkState::Linked, false) => "Collegato".into(),
        (LinkState::NotLinked, true) => "Premi di nuovo per collegare".into(),
        (LinkState::NotLinked, false) => "Non collegato".into(),
        (LinkState::Invalid(e), _) => e,
    }
}

/// ←/→ sulla riga: il primo tocco arma la conferma, il secondo collega o scollega.
/// Restituisce il messaggio per la barra di stato.
pub fn toggle(pending: &mut Option<Instant>) -> String {
    let Some(path) = claude_settings_path() else { return "USERPROFILE non impostato".into() };
    if !pending.is_some_and(|t| t.elapsed() < CONFIRM) {
        *pending = Some(Instant::now());
        return crate::entity::i18n::fill("Premi di nuovo ←/→ per confermare la modifica di {}", &[&path.display().to_string()]);
    }
    *pending = None;
    match link_state(&path) {
        LinkState::Invalid(e) => e,
        LinkState::Linked => match unlink(&path) {
            Ok(()) => "Hook di Claude Code tolti (backup accanto a settings.json)".into(),
            Err(e) => e,
        },
        LinkState::NotLinked => {
            let Ok(exe) = std::env::current_exe() else { return "percorso di spritzer.exe sconosciuto".into() };
            match link(&path, &exe_command(&exe, SUBCOMMAND)) {
                Ok(()) => "Hook collegati: vale per le sessioni di Claude Code avviate da ora".into(),
                Err(e) => e,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp_dir(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("spritzer-hook-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn sig(json: &str) -> Option<Signal> {
        let v: Value = serde_json::from_str(json).unwrap();
        signal(v["hook_event_name"].as_str().unwrap_or("Notification"), &v)
    }

    #[test]
    fn events_map_to_states() {
        assert_eq!(sig(r#"{"hook_event_name":"PermissionRequest","tool_name":"Bash"}"#), Some(Signal::Blocked));
        assert_eq!(
            sig(r#"{"hook_event_name":"Notification","notification_type":"permission_prompt","message":"Claude needs your permission to use Bash"}"#),
            Some(Signal::Blocked)
        );
        assert_eq!(sig(r#"{"hook_event_name":"Notification","notification_type":"elicitation_dialog"}"#), Some(Signal::Blocked));
        assert_eq!(sig(r#"{"hook_event_name":"Notification","notification_type":"idle_prompt","message":"Claude is waiting for your input"}"#), None);
        // Versioni senza notification_type: si guarda il messaggio.
        assert_eq!(sig(r#"{"hook_event_name":"Notification","message":"Claude needs your permission to use Write"}"#), Some(Signal::Blocked));
        assert_eq!(sig(r#"{"hook_event_name":"PreToolUse","tool_name":"AskUserQuestion"}"#), Some(Signal::Blocked));
        assert_eq!(sig(r#"{"hook_event_name":"PreToolUse","tool_name":"Bash"}"#), None);
        assert_eq!(sig(r#"{"hook_event_name":"PostToolUse","tool_name":"ExitPlanMode"}"#), Some(Signal::Working));
        assert_eq!(sig(r#"{"hook_event_name":"UserPromptSubmit","prompt":"ciao"}"#), Some(Signal::Working));
        assert_eq!(sig(r#"{"hook_event_name":"Stop"}"#), Some(Signal::Done));
        assert_eq!(sig(r#"{"hook_event_name":"SessionEnd","reason":"exit"}"#), Some(Signal::Clear));
        assert_eq!(sig(r#"{"hook_event_name":"SubagentStop"}"#), None);
        // Senza JSON vale l'argomento della riga di comando.
        assert_eq!(signal("Stop", &Value::Null), Some(Signal::Done));
    }

    #[test]
    fn message_roundtrip() {
        for s in [Signal::Blocked, Signal::Working, Signal::Done, Signal::Clear] {
            assert_eq!(decode(encode(42, s).as_bytes()), Some((42, s)));
        }
        assert_eq!(decode(b"x blocked"), None);
        assert_eq!(decode(b"3 nope"), None);
        assert_eq!(decode(b"\xff"), None);
        // Nessuna finestra con quell'handle: invio rifiutato senza errori.
        assert!(!send(0x7fff_fff0, 1, Signal::Done));
    }

    #[test]
    fn command_detection() {
        assert!(is_hook_command("C:/dev/spritzer.exe hook"));
        assert!(is_hook_command("\"C:/Program Files/spritzer/spritzer.exe\" hook"));
        assert!(!is_hook_command("C:/dev/spritzer.exe statusline"));
        assert!(!is_hook_command("~/.claude/hook.sh"));
    }

    #[test]
    fn link_and_unlink_keep_user_hooks() {
        let d = tmp_dir("link");
        let p = d.join("settings.json");
        let original = r#"{
  "model": "opus",
  "hooks": {
    "Stop": [{ "hooks": [{ "type": "command", "command": "~/.claude/notify.sh" }] }]
  }
}
"#;
        std::fs::write(&p, original).unwrap();
        assert_eq!(link_state(&p), LinkState::NotLinked);
        link(&p, "C:/dev/spritzer.exe hook").unwrap();
        assert_eq!(link_state(&p), LinkState::Linked);
        let v: Value = serde_json::from_str(&std::fs::read_to_string(&p).unwrap()).unwrap();
        assert_eq!(v["hooks"]["Stop"].as_array().unwrap().len(), 2);
        assert_eq!(v["hooks"]["Stop"][0]["hooks"][0]["command"], "~/.claude/notify.sh");
        assert_eq!(v["hooks"]["PreToolUse"][0]["matcher"], PRETOOLUSE_TOOLS);
        assert_eq!(v["hooks"]["PostToolUse"][0]["matcher"], QUESTION_TOOLS);
        assert!(v["hooks"]["PermissionRequest"][0].get("matcher").is_none());
        assert_eq!(v["hooks"]["Notification"][0]["hooks"][0]["type"], "command");
        // Ricollegare non duplica.
        link(&p, "C:/new/spritzer.exe hook").unwrap();
        let v: Value = serde_json::from_str(&std::fs::read_to_string(&p).unwrap()).unwrap();
        assert_eq!(v["hooks"]["Stop"].as_array().unwrap().len(), 2);
        assert_eq!(v["hooks"]["Stop"][1]["hooks"][0]["command"], "C:/new/spritzer.exe hook");
        unlink(&p).unwrap();
        let v: Value = serde_json::from_str(&std::fs::read_to_string(&p).unwrap()).unwrap();
        assert_eq!(v, serde_json::from_str::<Value>(original).unwrap());
        assert_eq!(link_state(&p), LinkState::NotLinked);
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn link_without_hooks_and_invalid() {
        let d = tmp_dir("link2");
        let p = d.join("settings.json");
        link(&p, "C:/spritzer.exe hook").unwrap();
        unlink(&p).unwrap();
        let v: Value = serde_json::from_str(&std::fs::read_to_string(&p).unwrap()).unwrap();
        assert!(v.get("hooks").is_none());
        std::fs::write(&p, r#"{"hooks": 3}"#).unwrap();
        assert!(link(&p, "C:/spritzer.exe hook").is_err());
        assert_eq!(std::fs::read_to_string(&p).unwrap(), r#"{"hooks": 3}"#);
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn old_link_without_edit_write_matcher_is_not_linked_and_relink_updates_it() {
        let d = tmp_dir("relink");
        let p = d.join("settings.json");
        // Collegamento vecchio: PreToolUse solo su AskUserQuestion|ExitPlanMode.
        let old = r#"{
  "hooks": {
    "PermissionRequest": [{ "hooks": [{ "type": "command", "command": "C:/spritzer.exe hook", "timeout": 10 }] }],
    "Notification": [{ "hooks": [{ "type": "command", "command": "C:/spritzer.exe hook", "timeout": 10 }] }],
    "PreToolUse": [{ "matcher": "AskUserQuestion|ExitPlanMode", "hooks": [{ "type": "command", "command": "C:/spritzer.exe hook", "timeout": 10 }] }],
    "PostToolUse": [{ "matcher": "AskUserQuestion|ExitPlanMode", "hooks": [{ "type": "command", "command": "C:/spritzer.exe hook", "timeout": 10 }] }],
    "UserPromptSubmit": [{ "hooks": [{ "type": "command", "command": "C:/spritzer.exe hook", "timeout": 10 }] }],
    "Stop": [{ "hooks": [{ "type": "command", "command": "C:/spritzer.exe hook", "timeout": 10 }] }],
    "SessionEnd": [{ "hooks": [{ "type": "command", "command": "C:/spritzer.exe hook", "timeout": 10 }] }]
  }
}"#;
        std::fs::write(&p, old).unwrap();
        assert_eq!(link_state(&p), LinkState::NotLinked);
        link(&p, "C:/spritzer.exe hook").unwrap();
        assert_eq!(link_state(&p), LinkState::Linked);
        let v: Value = serde_json::from_str(&std::fs::read_to_string(&p).unwrap()).unwrap();
        let pre = v["hooks"]["PreToolUse"].as_array().unwrap();
        assert_eq!(pre.len(), 1, "il vecchio gruppo è stato sostituito");
        assert_eq!(pre[0]["matcher"], PRETOOLUSE_TOOLS);
        for tool in ["Edit", "Write"] {
            assert!(PRETOOLUSE_TOOLS.split('|').any(|t| t == tool), "{tool}");
        }
        let _ = std::fs::remove_dir_all(d);
    }

    fn write_controls(d: &Path, session: &str, body: &str) -> PathBuf {
        let p = controls_file(d, session);
        std::fs::create_dir_all(d).unwrap();
        std::fs::write(&p, body).unwrap();
        p
    }

    fn event_v(session: &str, event: &str) -> Value {
        json!({ "session_id": session, "hook_event_name": event })
    }

    #[test]
    fn controls_path_sanitized_and_parsed() {
        let d = tmp_dir("controls-path");
        assert_eq!(
            controls_file(&d, "../../evil:id").file_name().unwrap().to_str().unwrap(),
            "evilid.json"
        );
        let c = PromptControls::parse(
            r#"{
              "session_id": "S",
              "window": true,
              "verify": { "command": "cargo test sql::" },
              "scope": ["src/entity/sql.rs", { "files": ["src/entity/other.rs"] }],
              "context": [
                { "event": "PreToolUse", "tool": "Bash", "text": "nota bash" },
                "nota per tutti",
                { "UserPromptSubmit": "nota prompt" }
              ]
            }"#,
        )
        .unwrap();
        assert_eq!(c.session_id, "S");
        assert!(c.window);
        assert_eq!(c.verify.as_deref(), Some("cargo test sql::"));
        assert_eq!(c.scope, ["src/entity/sql.rs", "src/entity/other.rs"]);
        assert_eq!(c.context.len(), 3);
        assert_eq!(c.context[0].event.as_deref(), Some("PreToolUse"));
        assert_eq!(c.context[0].tool.as_deref(), Some("Bash"));
        assert_eq!(c.context[1].event, None);
        assert_eq!(c.context[2].event.as_deref(), Some("UserPromptSubmit"));
        assert_eq!(c.context[2].text, "nota prompt");
        // Alias del formato.
        let c = PromptControls::parse(r#"{"session":"X","from_window":true,"verification":"cargo test","perimeter":"src/a.rs","additionalContext":"ciao"}"#).unwrap();
        assert_eq!(c.session_id, "X");
        assert!(c.window);
        assert_eq!(c.verify.as_deref(), Some("cargo test"));
        assert_eq!(c.scope, ["src/a.rs"]);
        assert_eq!(c.context[0].text, "ciao");
        // Non JSON, array, campi opzionali.
        assert!(PromptControls::parse("{rotto").is_err());
        assert!(PromptControls::parse("[]").is_err());
        let c = PromptControls::parse("{}").unwrap();
        assert!(!c.window && c.verify.is_none() && c.scope.is_empty() && c.context.is_empty());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn missing_other_session_and_corrupt_controls() {
        let d = tmp_dir("controls-missing");
        let log = std::cell::RefCell::new(Vec::<String>::new());
        let capture = |m: &str| log.borrow_mut().push(m.to_string());
        let p = controls_file(&d, "S");
        // Nessun file: come oggi, nessun log.
        assert_eq!(response_with("PreToolUse", &event_v("S", "PreToolUse"), &p, &capture), None);
        assert!(log.borrow().is_empty());
        // File di un'altra sessione: come se non ci fosse, nessun log.
        let p = write_controls(&d, "S", r#"{"session_id":"S","window":true,"scope":["src/a.rs"]}"#);
        assert_eq!(response_with("PreToolUse", &event_v("ALTRA", "PreToolUse"), &p, &capture), None);
        assert!(log.borrow().is_empty());
        // File rovinato: come oggi, errore nel log.
        let p = write_controls(&d, "S", "{non json");
        assert_eq!(response_with("PreToolUse", &event_v("S", "PreToolUse"), &p, &capture), None);
        assert_eq!(log.borrow().len(), 1);
        assert!(log.borrow()[0].contains("JSON"), "{:?}", log.borrow());
        // File per la sessione ma con un altro `session_id` dentro: nessun log.
        log.borrow_mut().clear();
        let p = write_controls(&d, "ALTRA", r#"{"session_id":"S","window":true,"scope":["src/a.rs"]}"#);
        assert_eq!(response_with("PreToolUse", &event_v("ALTRA", "PreToolUse"), &p, &capture), None);
        assert!(log.borrow().is_empty());
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn pre_tool_use_scope_denies_only_from_window() {
        let d = tmp_dir("controls-scope");
        let body = json!({ "session_id": "S", "window": true, "scope": ["src/entity/sql.rs"] }).to_string();
        let p = write_controls(&d, "S", &body);
        let none = |_: &str| {};
        let tool = |name: &str, path: &str| json!({
            "session_id": "S",
            "hook_event_name": "PreToolUse",
            "tool_name": name,
            "cwd": "C:\\proj",
            "tool_input": { "file_path": path }
        });
        // Dentro il perimetro (anche percorso relativo o con separatori misti): permesso.
        assert_eq!(response_with("PreToolUse", &tool("Edit", "C:\\proj\\src\\entity\\sql.rs"), &p, &none), None);
        assert_eq!(response_with("PreToolUse", &tool("Write", "src/entity/sql.rs"), &p, &none), None);
        // Fuori dal perimetro: rifiuto con il motivo.
        for (name, path) in [
            ("Edit", "C:\\proj\\src\\boundary\\system\\sql.rs"),
            ("Write", "src/entity/other.rs"),
            ("Edit", "..\\entity\\sql.rs"),
        ] {
            let out = response_with("PreToolUse", &tool(name, path), &p, &none).expect("rifiuto");
            let j: Value = serde_json::from_str(&out).unwrap();
            assert_eq!(j["hookSpecificOutput"]["hookEventName"], "PreToolUse");
            assert_eq!(j["hookSpecificOutput"]["permissionDecision"], "deny");
            let reason = j["hookSpecificOutput"]["permissionDecisionReason"].as_str().unwrap();
            assert!(reason.contains("perimetro") && reason.contains(path), "{reason}");
            assert!(j.get("decision").is_none());
        }
        // Bash non è controllato dal perimetro.
        let bash = json!({
            "session_id": "S",
            "hook_event_name": "PreToolUse",
            "tool_name": "Bash",
            "cwd": "C:\\proj",
            "tool_input": { "command": "mv src/x.rs src/entity/sql.rs" }
        });
        assert_eq!(response_with("PreToolUse", &bash, &p, &none), None);
        // Perimetro di una cartella.
        let body = json!({ "session_id": "S", "window": true, "scope": ["src/entity"] }).to_string();
        let p = write_controls(&d, "S", &body);
        assert_eq!(response_with("PreToolUse", &tool("Write", "src/entity/sql.rs"), &p, &none), None);
        assert!(response_with("PreToolUse", &tool("Write", "src/entity2/sql.rs"), &p, &none).is_some());
        // Altri eventi e strumenti non sono toccati.
        assert_eq!(response_with("PostToolUse", &tool("Edit", "src/entity/other.rs"), &p, &none), None);
        assert_eq!(response_with("PreToolUse", &tool("Read", "src/entity/other.rs"), &p, &none), None);
        // Controlli non dalla finestra: niente rifiuto.
        let body = json!({
            "session_id": "S",
            "scope": ["src/entity/sql.rs"],
            "context": "solo informativo"
        })
        .to_string();
        let p = write_controls(&d, "S", &body);
        assert_eq!(response_with("PreToolUse", &tool("Edit", "src/entity/other.rs"), &p, &none), None);
        // Senza perimetro: nessun rifiuto.
        let body = json!({ "session_id": "S", "window": true }).to_string();
        let p = write_controls(&d, "S", &body);
        assert_eq!(response_with("PreToolUse", &tool("Edit", "src/entity/other.rs"), &p, &none), None);
        let _ = std::fs::remove_dir_all(d);
    }
}
