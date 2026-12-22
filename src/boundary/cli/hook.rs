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

use crate::boundary::cli::statusline::{backup, claude_settings_path, exe_command, read_settings, write_atomic, write_settings, LinkState};
use crate::entity::term::prompt::Signal;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom, Write};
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
    ("PreToolUse", Some(QUESTION_TOOLS)),
    ("PostToolUse", Some(QUESTION_TOOLS)),
    ("UserPromptSubmit", None),
    ("Stop", None),
    ("SessionEnd", None),
];
/// Strumenti che fanno una domanda all'utente (scelte, approvazione del piano).
const QUESTION_TOOLS: &str = "AskUserQuestion|ExitPlanMode";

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
        let _ = writeln!(std::io::stdout(), "{out}");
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

/// Quanti byte dalla coda del transcript si leggono al massimo: l'hook ha un timeout di 10 s e
/// i transcript possono essere decine di MB.
const TRANSCRIPT_TAIL: u64 = 4 << 20;

/// Dopo tanti blocchi consecutivi dello `Stop` la verifica si lascia perdere e lo `Stop` passa.
pub const MAX_STOP_BLOCKS: u32 = 8;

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

/// File del conteggio dei blocchi consecutivi dello `Stop` per la sessione.
pub fn stop_state_file(dir: &Path, session_id: &str) -> PathBuf {
    dir.join(format!("{}.stop.json", session_stem(session_id)))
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

/// Contenuto del file dei controlli di una sessione (stesso formato di #159).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PromptControls {
    pub session_id: String,
    /// Registrati da un prompt mandato dalla finestra: solo questi possono bloccare o rifiutare.
    pub window: bool,
    /// Comando di verifica dichiarato nel prompt (da controllare allo `Stop`).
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

    /// JSON nel formato del file dei controlli.
    pub fn to_json(&self) -> String {
        let context: Vec<Value> = self
            .context
            .iter()
            .map(|e| {
                let mut o = serde_json::Map::new();
                if let Some(ev) = &e.event {
                    o.insert("event".into(), json!(ev));
                }
                if let Some(t) = &e.tool {
                    o.insert("tool".into(), json!(t));
                }
                o.insert("text".into(), json!(e.text));
                Value::Object(o)
            })
            .collect();
        json!({
            "session_id": self.session_id,
            "window": self.window,
            "verify": self.verify,
            "scope": self.scope,
            "context": context
        })
        .to_string()
    }

    /// Scrive il file dei controlli della sessione in `dir` (scrittura atomica).
    pub fn save(&self, dir: &Path) -> std::io::Result<()> {
        write_atomic(&controls_file(dir, &self.session_id), self.to_json().as_bytes())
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

fn content_text(c: &Value) -> String {
    match c {
        Value::String(s) => s.clone(),
        Value::Array(parts) => parts.iter().filter_map(|p| p["text"].as_str()).collect::<Vec<_>>().join("\n"),
        _ => String::new(),
    }
}

fn parse_exit_code(text: &str) -> Option<i32> {
    let lower = text.to_ascii_lowercase();
    for needle in ["exit code ", "exit status ", "codice di uscita "] {
        if let Some(pos) = lower.find(needle) {
            let rest = lower[pos + needle.len()..].trim_start();
            let end = rest.find(|c: char| !(c.is_ascii_digit() || c == '-')).unwrap_or(rest.len());
            if let Ok(n) = rest[..end].parse::<i32>() {
                return Some(n);
            }
        }
    }
    None
}

/// Legge gli ultimi `max` byte di un file; se parte a metà riga scarta la riga parziale.
fn read_tail(path: &Path, max: u64) -> std::io::Result<Vec<u8>> {
    let mut f = std::fs::File::open(path)?;
    let len = f.metadata()?.len();
    let mut buf = Vec::new();
    if len > max {
        f.seek(SeekFrom::Start(len - max))?;
        f.read_to_end(&mut buf)?;
        if let Some(pos) = buf.iter().position(|&b| b == b'\n') {
            buf.drain(..=pos);
        }
    } else {
        f.read_to_end(&mut buf)?;
    }
    Ok(buf)
}

fn command_matches(cmd: &str, verify: &str) -> bool {
    let norm = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase();
    norm(cmd).contains(&norm(verify))
}

#[derive(Default)]
struct Transcript {
    last_edit: Option<usize>,
    bash: Vec<(usize, String, String)>,
    results: HashMap<String, (bool, Option<i32>)>,
}

fn scan_transcript(data: &[u8]) -> Transcript {
    let mut t = Transcript::default();
    for (idx, raw) in data.split(|&b| b == b'\n').enumerate() {
        let line = raw.strip_suffix(b"\r").unwrap_or(raw);
        if !line.windows(9).any(|w| w == b"tool_use\"") && !line.windows(12).any(|w| w == b"tool_result\"") {
            continue;
        }
        let Ok(v) = serde_json::from_slice::<Value>(line) else { continue };
        let Some(items) = v["message"]["content"].as_array() else { continue };
        for it in items {
            match it["type"].as_str() {
                Some("tool_use") => {
                    let name = it["name"].as_str().unwrap_or_default();
                    if name == "Edit" || name == "Write" {
                        t.last_edit = Some(idx);
                    }
                    if name == "Bash" {
                        let id = it["id"].as_str().unwrap_or_default().to_string();
                        let cmd = it["input"]["command"].as_str().unwrap_or_default().to_string();
                        t.bash.push((idx, id, cmd));
                    }
                }
                Some("tool_result") => {
                    let id = it["tool_use_id"].as_str().unwrap_or_default().to_string();
                    let is_error = it["is_error"].as_bool().unwrap_or(false);
                    let code = parse_exit_code(&content_text(&it["content"]));
                    let ok = !is_error && code.is_none_or(|n| n == 0);
                    t.results.insert(id, (ok, code));
                }
                _ => {}
            }
        }
    }
    t
}

fn check_transcript(data: &[u8], verify: &str) -> Result<(), String> {
    let t = scan_transcript(data);
    let after = t.last_edit.map_or(0, |i| i + 1);
    let attempt = t.bash.iter().rev().find(|(idx, _, cmd)| *idx >= after && command_matches(cmd, verify));
    let Some((_, id, _)) = attempt else {
        return Err(format!(
            "La verifica «{verify}» non è stata eseguita dopo l'ultima modifica: eseguila e aspetta che passi prima di fermarti."
        ));
    };
    let Some((ok, code)) = t.results.get(id) else {
        return Err(format!(
            "La verifica «{verify}» non è stata eseguita dopo l'ultima modifica (nessun esito): eseguila e aspetta che passi prima di fermarti."
        ));
    };
    if *ok {
        Ok(())
    } else if let Some(n) = code {
        Err(format!("La verifica «{verify}» è uscita con codice {n}: correggi e rieseguila prima di fermarti."))
    } else {
        Err(format!("La verifica «{verify}» non è passata: correggi e rieseguila prima di fermarti."))
    }
}

fn verify_stop(v: &Value, verify: &str) -> Result<(), String> {
    let path = v["transcript_path"].as_str().unwrap_or_default().trim();
    if path.is_empty() {
        return Err(format!(
            "La verifica «{verify}» non è stata eseguita dopo l'ultima modifica (transcript mancante)."
        ));
    }
    let data = read_tail(Path::new(path), TRANSCRIPT_TAIL).map_err(|e| {
        format!("La verifica «{verify}» non è stata eseguita dopo l'ultima modifica (transcript non leggibile: {e}).")
    })?;
    check_transcript(&data, verify)
}

fn read_blocks(path: &Path, session: &str) -> u32 {
    let Ok(text) = std::fs::read_to_string(path) else { return 0 };
    let Ok(v) = serde_json::from_str::<Value>(&text) else { return 0 };
    if v["session_id"].as_str().is_some_and(|s| s != session) {
        return 0;
    }
    v["blocks"].as_u64().unwrap_or(0).min(u64::from(u32::MAX)) as u32
}

fn write_blocks(path: &Path, session: &str, blocks: u32, log: &dyn Fn(&str)) {
    let body = json!({ "session_id": session, "blocks": blocks }).to_string();
    if let Err(e) = write_atomic(path, body.as_bytes()) {
        log(&format!("stato Stop {}: {e}", path.display()));
    }
}

fn stop_response(
    v: &Value,
    session: &str,
    controls: &PromptControls,
    state_path: &Path,
    log: &dyn Fn(&str),
) -> Option<String> {
    // I prompt scritti direttamente nel pane non registrano controlli dalla finestra: lo Stop
    // non blocca mai.
    if !controls.window {
        return None;
    }
    let verify = controls.verify.as_deref()?;
    let active = v["stop_hook_active"].as_bool().unwrap_or(false);
    // Un nuovo ciclo di Stop (senza `stop_hook_active`) parte da zero blocchi.
    let blocks = if active { read_blocks(state_path, session) } else { 0 };
    if let Err(reason) = verify_stop(v, verify) {
        if blocks >= MAX_STOP_BLOCKS {
            let _ = std::fs::remove_file(state_path);
            log(&format!("verifica «{verify}» non superata dopo {MAX_STOP_BLOCKS} blocchi: lo Stop passa"));
            return None;
        }
        write_blocks(state_path, session, blocks + 1, log);
        return Some(json!({ "decision": "block", "reason": reason }).to_string());
    }
    if blocks != 0 || state_path.is_file() {
        let _ = std::fs::remove_file(state_path);
    }
    None
}

fn respond_in(event: &str, v: &Value, dir: &Path, log: &dyn Fn(&str)) -> Option<String> {
    if event != "Stop" {
        return None;
    }
    let session = v["session_id"].as_str().unwrap_or_default().trim();
    if session.is_empty() {
        return None;
    }
    let path = controls_file(dir, session);
    let controls = load_controls(&path, session, log)?;
    let state = stop_state_file(dir, session);
    stop_response(v, session, &controls, &state, log)
}

/// Risposta JSON da stampare su stdout per l'evento, se c'è; `None` = nessun output (come oggi).
pub fn respond(event: &str, v: &Value) -> Option<String> {
    let dir = controls_dir()?;
    respond_in(event, v, &dir, &log_error)
}

// ---------- collegamento in settings.json ----------

fn is_hook_command(cmd: &str) -> bool {
    let c = cmd.trim().to_ascii_lowercase();
    c.contains("spritzer") && c.split_whitespace().nth_back(0) == Some(SUBCOMMAND)
}

/// Gruppi `{matcher, hooks: [...]}` di un evento che contengono il bridge.
fn has_bridge(groups: &Value) -> bool {
    groups.as_array().is_some_and(|gs| {
        gs.iter().any(|g| g["hooks"].as_array().is_some_and(|hs| hs.iter().any(|h| h["command"].as_str().is_some_and(is_hook_command))))
    })
}

pub fn link_state(path: &Path) -> LinkState {
    match read_settings(path) {
        Ok(v) if EVENTS.iter().all(|(e, _)| has_bridge(&v["hooks"][*e])) => LinkState::Linked,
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
        assert_eq!(v["hooks"]["PreToolUse"][0]["matcher"], QUESTION_TOOLS);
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

    fn write_controls(d: &Path, session: &str, body: &str) -> PathBuf {
        std::fs::create_dir_all(d).unwrap();
        let p = controls_file(d, session);
        std::fs::write(&p, body).unwrap();
        p
    }

    fn tool_use_line(id: &str, name: &str, input: Value) -> String {
        json!({
            "type": "assistant",
            "message": { "role": "assistant", "content": [{ "type": "tool_use", "id": id, "name": name, "input": input }] }
        })
        .to_string()
    }

    fn tool_result_line(id: &str, content: &str, is_error: bool) -> String {
        json!({
            "type": "user",
            "message": { "role": "user", "content": [{ "type": "tool_result", "tool_use_id": id, "content": content, "is_error": is_error }] }
        })
        .to_string()
    }

    fn write_transcript(d: &Path, name: &str, lines: &[String]) -> PathBuf {
        let t = d.join(name);
        std::fs::write(&t, lines.join("\n") + "\n").unwrap();
        t
    }

    fn stop_event(session: &str, transcript: &Path, active: bool) -> Value {
        json!({
            "session_id": session,
            "hook_event_name": "Stop",
            "transcript_path": transcript,
            "stop_hook_active": active
        })
    }

    #[test]
    fn controls_path_parse_save_and_format() {
        let d = tmp_dir("controls-format");
        assert_eq!(
            controls_file(&d, "../../evil:id").file_name().unwrap().to_str().unwrap(),
            "evilid.json"
        );
        assert_eq!(
            stop_state_file(&d, "../../evil:id").file_name().unwrap().to_str().unwrap(),
            "evilid.stop.json"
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
        // Salvataggio atomico e rilettura identica.
        c.save(&d).unwrap();
        let text = std::fs::read_to_string(controls_file(&d, "S")).unwrap();
        assert_eq!(PromptControls::parse(&text).unwrap(), c);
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
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn missing_other_session_and_corrupt_controls() {
        let d = tmp_dir("controls-missing");
        let log = std::cell::RefCell::new(Vec::<String>::new());
        let capture = |m: &str| log.borrow_mut().push(m.to_string());
        let transcript = d.join("t.jsonl");
        assert_eq!(respond_in("Stop", &stop_event("S", &transcript, false), &d, &capture), None);
        assert!(log.borrow().is_empty());
        // File di un'altra sessione (dichiarato S, evento di ALTRA): come oggi, nessun log.
        write_controls(&d, "S", r#"{"session_id":"S","window":true,"verify":"cargo test"}"#);
        assert_eq!(respond_in("Stop", &stop_event("ALTRA", &transcript, false), &d, &capture), None);
        assert!(log.borrow().is_empty());
        // File rovinato: come oggi, errore nel log.
        write_controls(&d, "S", "{non json");
        assert_eq!(respond_in("Stop", &stop_event("S", &transcript, false), &d, &capture), None);
        assert_eq!(log.borrow().len(), 1);
        assert!(log.borrow()[0].contains("JSON"), "{:?}", log.borrow());
        // File della sessione sbagliata nel contenuto: come oggi, senza log.
        log.borrow_mut().clear();
        write_controls(&d, "ALTRA", r#"{"session_id":"S","window":true,"verify":"cargo test"}"#);
        assert_eq!(respond_in("Stop", &stop_event("ALTRA", &transcript, false), &d, &capture), None);
        assert!(log.borrow().is_empty());
        // Eventi diversi da Stop non sono ancora risposti da questo branch.
        write_controls(&d, "S", r#"{"session_id":"S","window":true,"verify":"cargo test"}"#);
        assert_eq!(respond_in("UserPromptSubmit", &stop_event("S", &transcript, false), &d, &capture), None);
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn stop_verification_after_last_edit() {
        let d = tmp_dir("controls-stop");
        let body = json!({ "session_id": "S", "window": true, "verify": "cargo test sql::" }).to_string();
        write_controls(&d, "S", &body);
        let none = |_: &str| {};
        // 1. Verifica riuscita prima dell'ultima modifica: non conta.
        let t = write_transcript(&d, "a.jsonl", &[
            tool_use_line("b1", "Bash", json!({ "command": "cargo test sql::" })),
            tool_result_line("b1", "ok", false),
            tool_use_line("e1", "Edit", json!({ "file_path": "src/entity/sql.rs" })),
        ]);
        let out = respond_in("Stop", &stop_event("S", &t, false), &d, &none).expect("blocco");
        let j: Value = serde_json::from_str(&out).unwrap();
        assert_eq!(j["decision"], "block");
        assert!(j["reason"].as_str().unwrap().contains("non è stata eseguita dopo l'ultima modifica"), "{j}");
        // 2. Verifica eseguita dopo l'Edit ma uscita con 101.
        let t = write_transcript(&d, "b.jsonl", &[
            tool_use_line("e1", "Edit", json!({ "file_path": "src/entity/sql.rs" })),
            tool_use_line("b2", "Bash", json!({ "command": "cargo test sql:: -- --nocapture" })),
            tool_result_line("b2", "Exit code 101\nfailed", true),
        ]);
        let out = respond_in("Stop", &stop_event("S", &t, false), &d, &none).expect("blocco");
        let j: Value = serde_json::from_str(&out).unwrap();
        assert_eq!(j["decision"], "block");
        assert!(j["reason"].as_str().unwrap().contains("uscita con codice 101"), "{j}");
        // 3. Verifica eseguita dopo l'Edit e uscita con 0: lo Stop passa.
        let t = write_transcript(&d, "c.jsonl", &[
            tool_use_line("e1", "Edit", json!({ "file_path": "src/entity/sql.rs" })),
            tool_use_line("b3", "Bash", json!({ "command": "cargo test sql::" })),
            tool_result_line("b3", "Exit code 0\ntest result: ok", false),
        ]);
        assert_eq!(respond_in("Stop", &stop_event("S", &t, true), &d, &none), None);
        // Anche dopo Write senza codice esplicito nell'uscita.
        let t = write_transcript(&d, "d.jsonl", &[
            tool_use_line("e2", "Write", json!({ "file_path": "src/entity/x.rs" })),
            tool_use_line("b4", "Bash", json!({ "command": "cargo test sql::" })),
            tool_result_line("b4", "test result: ok", false),
        ]);
        assert_eq!(respond_in("Stop", &stop_event("S", &t, false), &d, &none), None);
        // 4. Altro comando Bash: non conta.
        let t = write_transcript(&d, "e.jsonl", &[
            tool_use_line("e3", "Edit", json!({ "file_path": "src/entity/sql.rs" })),
            tool_use_line("b5", "Bash", json!({ "command": "cargo check" })),
            tool_result_line("b5", "ok", false),
        ]);
        assert!(respond_in("Stop", &stop_event("S", &t, false), &d, &none).is_some());
        // 5. Prompt scritto nel pane (nessun `window`): lo Stop non blocca mai.
        write_controls(&d, "S2", r#"{"session_id":"S2","window":false,"verify":"cargo test sql::"}"#);
        assert_eq!(respond_in("Stop", &stop_event("S2", &t, false), &d, &none), None);
        write_controls(&d, "S3", r#"{"session_id":"S3","verify":"cargo test sql::"}"#);
        assert_eq!(respond_in("Stop", &stop_event("S3", &t, false), &d, &none), None);
        // 6. Transcript mancante: blocca con il motivo.
        let missing = d.join("manca.jsonl");
        let out = respond_in("Stop", &stop_event("S", &missing, false), &d, &none).expect("blocco");
        assert!(out.contains("non è stata eseguita dopo l'ultima modifica"));
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn stop_passes_after_eight_blocks_and_resets_on_success() {
        let d = tmp_dir("controls-blocks");
        let body = json!({ "session_id": "S", "window": true, "verify": "cargo test sql::" }).to_string();
        write_controls(&d, "S", &body);
        let none = |_: &str| {};
        let t = write_transcript(&d, "fail.jsonl", &[
            tool_use_line("e1", "Edit", json!({ "file_path": "src/entity/sql.rs" })),
        ]);
        // Primo Stop senza stop_hook_active: blocca e conta 1.
        assert!(respond_in("Stop", &stop_event("S", &t, false), &d, &none).is_some());
        assert_eq!(read_blocks(&stop_state_file(&d, "S"), "S"), 1);
        // Altri sette blocchi con stop_hook_active.
        for n in 2..=MAX_STOP_BLOCKS {
            let out = respond_in("Stop", &stop_event("S", &t, true), &d, &none)
                .unwrap_or_else(|| panic!("blocco {n} atteso"));
            assert!(out.contains("\"block\""), "{out}");
            assert_eq!(read_blocks(&stop_state_file(&d, "S"), "S"), n);
        }
        // Nono Stop: passa e azzera lo stato.
        assert_eq!(respond_in("Stop", &stop_event("S", &t, true), &d, &none), None);
        assert!(!stop_state_file(&d, "S").exists());
        // Un nuovo ciclo riparte da zero.
        assert!(respond_in("Stop", &stop_event("S", &t, false), &d, &none).is_some());
        assert_eq!(read_blocks(&stop_state_file(&d, "S"), "S"), 1);
        // Una verifica riuscita azzera il conteggio.
        let ok = write_transcript(&d, "ok.jsonl", &[
            tool_use_line("e1", "Edit", json!({ "file_path": "src/entity/sql.rs" })),
            tool_use_line("b1", "Bash", json!({ "command": "cargo test sql::" })),
            tool_result_line("b1", "Exit code 0", false),
        ]);
        assert_eq!(respond_in("Stop", &stop_event("S", &ok, true), &d, &none), None);
        assert!(!stop_state_file(&d, "S").exists());
        // Un Stop senza stop_hook_active ignora un conteggio rimasto da prima.
        write_blocks(&stop_state_file(&d, "S"), "S", MAX_STOP_BLOCKS, &none);
        assert!(respond_in("Stop", &stop_event("S", &t, false), &d, &none).is_some());
        assert_eq!(read_blocks(&stop_state_file(&d, "S"), "S"), 1);
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn transcript_read_from_tail_50mb() {
        let d = tmp_dir("controls-50mb");
        let body = json!({ "session_id": "S", "window": true, "verify": "cargo test sql::" }).to_string();
        write_controls(&d, "S", &body);
        let t = d.join("big.jsonl");
        let tail = format!(
            "\n{}\n{}\n{}\n{}\n",
            tool_use_line("b1", "Bash", json!({ "command": "cargo test sql::" })),
            tool_result_line("b1", "ok", false),
            tool_use_line("e1", "Edit", json!({ "file_path": "src/entity/sql.rs" })),
            tool_use_line("x", "Read", json!({ "file_path": "a" }))
        );
        let total = 50 * 1024 * 1024usize;
        let prefix = (total - tail.len()) as u64;
        {
            use std::io::Write as _;
            let mut f = std::fs::File::create(&t).unwrap();
            f.set_len(prefix).unwrap();
            f.seek(SeekFrom::Start(prefix)).unwrap();
            f.write_all(tail.as_bytes()).unwrap();
        }
        assert_eq!(std::fs::metadata(&t).unwrap().len(), total as u64);
        let start = Instant::now();
        let out = respond_in("Stop", &stop_event("S", &t, false), &d, &|_| {}).expect("blocco");
        assert!(out.contains("non è stata eseguita dopo l'ultima modifica"), "{out}");
        assert!(start.elapsed() < Duration::from_secs(3), "lettura dalla coda troppo lenta: {:?}", start.elapsed());
        let _ = std::fs::remove_dir_all(d);
    }
}
