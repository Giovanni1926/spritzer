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
//! Su `UserPromptSubmit` l'hook fa anche da ponte per l'indice momentaneo dei termini
//! (#172): se il prompt cita termini confermati nel file della sessione
//! (`%LOCALAPPDATA%\spritzer\glossary\<session_id>.json`), stampa su stdout il JSON con
//! `hookSpecificOutput.additionalContext`; i termini probabili non si usano mai.
//!
//! Senza spritzer (variabili assenti, finestra chiusa) il comando legge stdin, non stampa
//! nulla ed esce con 0: Claude Code non se ne accorge.
//!
//! Il collegamento è esplicito (riga "Collega Claude Code (hook)" nelle impostazioni), come
//! per la statusLine: backup di `settings.json`, voci aggiunte accanto a quelle dell'utente e
//! tolte allo scollegamento senza toccare il resto.

use crate::boundary::cli::statusline::{backup, claude_settings_path, exe_command, read_settings, write_settings, LinkState};
use crate::entity::prompt_glossary::{Glossary, context_text, match_prompt};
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
    // Indice momentaneo dei termini (#172): se il prompt cita termini confermati della
    // sessione, l'hook aggiunge termine e destinazione come `additionalContext`.
    if event == "UserPromptSubmit"
        && let Some(ctx) = prompt_context(&v)
    {
        let out = context_output(&ctx);
        let mut so = std::io::stdout().lock();
        let _ = writeln!(so, "{out}");
        let _ = so.flush();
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

// ---------- indice dei termini (#172) ----------

/// `%LOCALAPPDATA%\spritzer\glossary`: un JSON per sessione di Claude Code. Lo scrive
/// `prompt_glue.rs` (#171) e lo legge l'hook `UserPromptSubmit`.
pub fn glossary_dir() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("spritzer").join("glossary"))
}

/// File dell'indice per `session_id` (stessa pulizia dei nomi della statusLine).
pub fn glossary_file(dir: &Path, session_id: &str) -> PathBuf {
    crate::boundary::cli::statusline::session_file(dir, session_id)
}

/// Testo `additionalContext` per un prompt dato il contenuto del file dell'indice.
pub fn context_from_glossary(text: &str, prompt: &str) -> Option<String> {
    let glossary = Glossary::from_json(text)?;
    let matches = match_prompt(prompt, &glossary);
    context_text(&matches)
}

/// Contesto per un evento `UserPromptSubmit`: legge l'indice della sessione indicata da
/// `session_id` nel JSON dell'hook. File assente o illeggibile: nessun contesto.
pub fn prompt_context(v: &Value) -> Option<String> {
    let prompt = v["prompt"].as_str()?;
    let session = v["session_id"].as_str()?.trim();
    if session.is_empty() {
        return None;
    }
    let path = glossary_file(&glossary_dir()?, session);
    let text = std::fs::read_to_string(path).ok()?;
    context_from_glossary(&text, prompt)
}

/// JSON di risposta dell'hook con `additionalContext` (formato stderr/stdout degli hook di
/// Claude Code per `UserPromptSubmit`).
pub fn context_output(context: &str) -> Value {
    json!({
        "hookSpecificOutput": {
            "hookEventName": "UserPromptSubmit",
            "additionalContext": context,
        }
    })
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
    fn glossary_context_only_confirmed_terms() {
        let index = r#"{
            "version": 1,
            "terms": [
                { "term": "pannello del consumo", "status": "confirmed",
                  "destinations": [{"kind":"file","target":"src/boundary/system/usage.rs"}] },
                { "term": "consumo", "status": "probable",
                  "destinations": [{"kind":"file","target":"src/boundary/ui/usage_panel.rs"}] }
            ]
        }"#;
        let ctx = context_from_glossary(index, "sistema il pannello del consumo").unwrap();
        assert!(ctx.contains("pannello del consumo"));
        assert!(ctx.contains("src/boundary/system/usage.rs"));
        // Il probabile non entra anche se menzionato.
        assert!(!ctx.contains("usage_panel.rs"));
        // Prompt senza termini confermati: nessun contesto.
        assert_eq!(context_from_glossary(index, "aggiungi un test"), None);
        assert_eq!(context_from_glossary(index, "parla del consumo"), None);
        // Indice assente o rotto: nessun contesto, nessun errore.
        assert_eq!(context_from_glossary("", "pannello del consumo"), None);
    }

    #[test]
    fn glossary_output_and_session_file() {
        let out = context_output("termine accanto al file");
        assert_eq!(out["hookSpecificOutput"]["hookEventName"], "UserPromptSubmit");
        assert_eq!(out["hookSpecificOutput"]["additionalContext"], "termine accanto al file");

        let d = tmp_dir("glossary");
        let p = glossary_file(&d, "abc-123/../x");
        assert_eq!(p.file_name().unwrap().to_str().unwrap(), "abc-123x.json");
        assert_eq!(glossary_file(&d, "").file_name().unwrap().to_str().unwrap(), "unknown.json");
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
}
