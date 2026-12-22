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
//! `PreToolUse` su `Bash` aggiunge un avviso non bloccante (`additionalContext`) quando il
//! comando è `cargo build`/`cargo run` e l'eseguibile di destinazione è aperto: la build
//! fallirebbe con «Accesso negato» (os error 5).

use crate::boundary::cli::statusline::{backup, claude_settings_path, exe_command, read_settings, write_settings, LinkState};
use crate::entity::term::prompt::Signal;
use serde_json::{Value, json};
use std::io::Read;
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
/// Strumenti per cui il bridge riceve `PreToolUse`: domande e Bash (avviso prima della build).
const PRETOOLUSE_TOOLS: &str = "AskUserQuestion|ExitPlanMode|Bash";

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
    if event == "PreToolUse" && v["tool_name"].as_str() == Some("Bash") {
        if let Some(context) = build_context(&v) {
            println!("{}", build_context_output(&context));
        }
        return;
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

// ---------- avviso prima di una build con l'eseguibile aperto ----------

/// Dati di un comando `cargo build`/`cargo run` che scrive l'eseguibile.
#[derive(Debug, Clone, PartialEq, Eq)]
struct BuildCommand {
    release: bool,
    manifest_path: Option<PathBuf>,
    target_dir: Option<PathBuf>,
    bin: Option<String>,
}

/// Divide un comando Bash in segmenti (separatori `&&`, `||`, `;`, `|`, a capo) con i token
/// senza virgolette.
fn shell_segments(command: &str) -> Vec<Vec<String>> {
    let mut segments = vec![Vec::new()];
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    let mut chars = command.chars().peekable();
    while let Some(c) = chars.next() {
        if let Some(q) = quote {
            if c == q {
                quote = None;
            } else {
                cur.push(c);
            }
            continue;
        }
        match c {
            '"' | '\'' => quote = Some(c),
            ' ' | '\t' => {
                if !cur.is_empty() {
                    segments.last_mut().unwrap().push(std::mem::take(&mut cur));
                }
            }
            ';' | '|' | '&' | '\n' | '\r' => {
                if !cur.is_empty() {
                    segments.last_mut().unwrap().push(std::mem::take(&mut cur));
                }
                if !segments.last().unwrap().is_empty() {
                    segments.push(Vec::new());
                }
                if matches!(c, '&' | '|') && chars.peek() == Some(&c) {
                    chars.next();
                }
            }
            _ => cur.push(c),
        }
    }
    if !cur.is_empty() {
        segments.last_mut().unwrap().push(cur);
    }
    segments.retain(|s| !s.is_empty());
    segments
}

fn is_cargo_token(tok: &str) -> bool {
    let name = tok.rsplit(['/', '\\']).next().unwrap_or(tok).to_ascii_lowercase();
    name == "cargo" || name == "cargo.exe"
}

fn is_env_assignment(tok: &str) -> bool {
    let Some((name, _)) = tok.split_once('=') else { return false };
    !name.is_empty() && !tok.starts_with('-') && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Riconosce un comando che esegue `cargo build` o `cargo run` (non `cargo check`).
fn parse_cargo_build(command: &str) -> Option<BuildCommand> {
    for seg in shell_segments(command) {
        let mut tokens = seg.iter().skip_while(|t| is_env_assignment(t)).peekable();
        if !tokens.peek().is_some_and(|t| is_cargo_token(t)) {
            continue;
        }
        tokens.next();
        let sub = loop {
            let Some(t) = tokens.next() else { break None };
            if t.starts_with('-') || t.starts_with('+') {
                if matches!(t.as_str(), "--color" | "--config" | "-Z") {
                    tokens.next();
                }
                continue;
            }
            break Some(t.as_str());
        };
        if !matches!(sub, Some("build" | "run")) {
            continue;
        }
        let mut b = BuildCommand { release: false, manifest_path: None, target_dir: None, bin: None };
        while let Some(a) = tokens.next() {
            match a.as_str() {
                "--release" | "-r" => b.release = true,
                "--manifest-path" => b.manifest_path = tokens.next().map(PathBuf::from),
                "--target-dir" => b.target_dir = tokens.next().map(PathBuf::from),
                "--bin" => b.bin = tokens.next().cloned(),
                "--profile" => {
                    if tokens.next().map(String::as_str) == Some("release") {
                        b.release = true;
                    }
                }
                s if s.starts_with("--manifest-path=") => b.manifest_path = Some(PathBuf::from(&s["--manifest-path=".len()..])),
                s if s.starts_with("--target-dir=") => b.target_dir = Some(PathBuf::from(&s["--target-dir=".len()..])),
                s if s.starts_with("--bin=") => b.bin = Some(s["--bin=".len()..].to_string()),
                s if s.starts_with("--profile=") => b.release = &s["--profile=".len()..] == "release",
                _ => {}
            }
        }
        return Some(b);
    }
    None
}

fn find_manifest_dir(cwd: &Path) -> Option<PathBuf> {
    let mut dir = Some(cwd);
    while let Some(d) = dir {
        if d.join("Cargo.toml").is_file() {
            return Some(d.to_path_buf());
        }
        dir = d.parent();
    }
    None
}

/// Nome del pacchetto dal `Cargo.toml` (sezione `[package]`).
fn manifest_package_name(manifest: &Path) -> Option<String> {
    let text = std::fs::read_to_string(manifest).ok()?;
    let mut in_package = false;
    for line in text.lines() {
        let l = line.trim();
        if l.starts_with('[') {
            in_package = l == "[package]";
            continue;
        }
        if !in_package {
            continue;
        }
        if let Some(rest) = l.strip_prefix("name") {
            let rest = rest.trim_start();
            if let Some(v) = rest.strip_prefix('=') {
                let v = v.trim();
                let start = v.find('"')?;
                let after = &v[start + 1..];
                let end = after.find('"')?;
                if end > 0 {
                    return Some(after[..end].to_string());
                }
            }
        }
    }
    None
}

/// Eseguibile di destinazione di una build Rust: `<target>/<profilo>/<nome><suffisso>`.
fn resolve_product(build: &BuildCommand, cwd: &Path, env_target: Option<&str>) -> Option<PathBuf> {
    let manifest = match &build.manifest_path {
        Some(p) if p.is_absolute() => p.clone(),
        Some(p) => cwd.join(p),
        None => find_manifest_dir(cwd)?.join("Cargo.toml"),
    };
    let pkg_dir = manifest.parent()?;
    let name = build.bin.clone().or_else(|| manifest_package_name(&manifest))?;
    let target_dir = match &build.target_dir {
        Some(t) if t.is_absolute() => t.clone(),
        Some(t) => cwd.join(t),
        None => match env_target.map(str::trim).filter(|s| !s.is_empty()) {
            Some(t) => {
                let p = PathBuf::from(t);
                if p.is_absolute() { p } else { cwd.join(p) }
            }
            None => pkg_dir.join("target"),
        },
    };
    let profile = if build.release { "release" } else { "debug" };
    Some(target_dir.join(profile).join(format!("{name}{}", std::env::consts::EXE_SUFFIX)))
}

/// Testo di avviso se il comando `Bash` è una build Rust e l'eseguibile di destinazione è
/// aperto. `None` se non c'è nulla da segnalare.
pub fn build_context(v: &Value) -> Option<String> {
    let env_target = std::env::var("CARGO_TARGET_DIR").ok();
    build_context_with(v, env_target.as_deref(), &os::is_file_locked)
}

/// Logica di [`build_context`] con `CARGO_TARGET_DIR` e il controllo del lock iniettabili
/// (nei test l'ambiente si fissa e non serve aprire un file di sistema senza condivisione).
fn build_context_with(v: &Value, env_target: Option<&str>, locked: &dyn Fn(&Path) -> bool) -> Option<String> {
    let command = v["tool_input"]["command"].as_str()?;
    let build = parse_cargo_build(command)?;
    let cwd = v["cwd"]
        .as_str()
        .map(PathBuf::from)
        .filter(|p| !p.as_os_str().is_empty())
        .or_else(|| std::env::current_dir().ok())?;
    let exe = resolve_product(&build, &cwd, env_target)?;
    if !locked(&exe) {
        return None;
    }
    Some(format!(
        "L'eseguibile {} è aperto (in esecuzione): la build fallirà con «Accesso negato» (os error 5). Chiudilo prima di compilare.",
        exe.display()
    ))
}

fn build_context_output(context: &str) -> String {
    json!({
        "hookSpecificOutput": {
            "hookEventName": "PreToolUse",
            "additionalContext": context
        }
    })
    .to_string()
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
    fn cargo_build_command_detection() {
        assert!(parse_cargo_build("cargo build").is_some());
        assert!(parse_cargo_build("cargo run").is_some());
        assert!(parse_cargo_build("cd sub && cargo +nightly build --release").is_some_and(|b| b.release));
        assert!(parse_cargo_build("FOO=1 cargo build -r --bin other").is_some_and(|b| b.release && b.bin.as_deref() == Some("other")));
        assert!(parse_cargo_build("cargo build --manifest-path \"a b/Cargo.toml\" --target-dir out").is_some());
        assert!(parse_cargo_build("cargo check").is_none());
        assert!(parse_cargo_build("cargo test").is_none());
        assert!(parse_cargo_build("cargo clippy --all-targets").is_none());
        assert!(parse_cargo_build("echo cargo build").is_none());
        assert!(parse_cargo_build("cargo --version").is_none());
    }

    #[test]
    fn build_product_path_resolution() {
        let d = tmp_dir("buildpath");
        std::fs::write(d.join("Cargo.toml"), "[package]\nname = \"demo\"\nversion = \"0.1.0\"\n").unwrap();
        let suffix = std::env::consts::EXE_SUFFIX;
        let parse = |c: &str| parse_cargo_build(c).unwrap();
        let p = resolve_product(&parse("cargo build"), &d, None).unwrap();
        assert_eq!(p, d.join("target").join("debug").join(format!("demo{suffix}")));
        let p = resolve_product(&parse("cargo run --release"), &d, None).unwrap();
        assert_eq!(p, d.join("target").join("release").join(format!("demo{suffix}")));
        let p = resolve_product(&parse("cargo build"), &d, Some("out")).unwrap();
        assert_eq!(p, d.join("out").join("debug").join(format!("demo{suffix}")));
        let p = resolve_product(&parse("cargo build --bin tool"), &d, Some("C:/tmp/t")).unwrap();
        assert_eq!(p, PathBuf::from("C:/tmp/t").join("debug").join(format!("tool{suffix}")));
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn build_context_only_for_locked_target() {
        let d = tmp_dir("buildctx");
        std::fs::write(d.join("Cargo.toml"), "[package]\nname = \"demo\"\nversion = \"0.1.0\"\n").unwrap();
        let exe = d.join("target").join("debug").join(format!("demo{}", std::env::consts::EXE_SUFFIX));
        std::fs::create_dir_all(exe.parent().unwrap()).unwrap();
        std::fs::write(&exe, b"x").unwrap();
        let v = json!({
            "hook_event_name": "PreToolUse",
            "tool_name": "Bash",
            "cwd": d,
            "tool_input": { "command": "cargo build" }
        });
        let none = |_: &Path| false;
        assert_eq!(build_context_with(&v, None, &none), None, "eseguibile chiuso");
        let seen = std::cell::RefCell::new(Vec::new());
        let all = |p: &Path| {
            seen.borrow_mut().push(p.to_path_buf());
            true
        };
        let msg = build_context_with(&v, None, &all).expect("avviso con eseguibile aperto");
        assert_eq!(seen.borrow().as_slice(), &[exe.clone()]);
        assert!(msg.contains(&exe.display().to_string()));
        assert!(msg.contains("Accesso negato"));
        // Con `CARGO_TARGET_DIR`: l'eseguibile è nell'altra cartella.
        let seen_env = std::cell::RefCell::new(Vec::new());
        let capture_env = |p: &Path| {
            seen_env.borrow_mut().push(p.to_path_buf());
            true
        };
        assert!(build_context_with(&v, Some("out"), &capture_env).is_some());
        assert_eq!(
            seen_env.borrow().as_slice(),
            &[d.join("out").join("debug").join(format!("demo{}", std::env::consts::EXE_SUFFIX))]
        );
        let v_run = json!({
            "hook_event_name": "PreToolUse",
            "tool_name": "Bash",
            "cwd": d,
            "tool_input": { "command": "cargo run" }
        });
        assert!(build_context_with(&v_run, None, &all).is_some());
        let v_release = json!({
            "hook_event_name": "PreToolUse",
            "tool_name": "Bash",
            "cwd": d,
            "tool_input": { "command": "cargo build --release --bin other" }
        });
        let last = std::cell::RefCell::new(PathBuf::new());
        let capture = |p: &Path| {
            *last.borrow_mut() = p.to_path_buf();
            true
        };
        assert!(build_context_with(&v_release, None, &capture).is_some());
        assert_eq!(*last.borrow(), d.join("target").join("release").join(format!("other{}", std::env::consts::EXE_SUFFIX)));
        let out: Value = serde_json::from_str(&build_context_output(&msg)).unwrap();
        assert_eq!(out["hookSpecificOutput"]["hookEventName"], "PreToolUse");
        assert_eq!(out["hookSpecificOutput"]["additionalContext"], msg);
        assert!(out.get("decision").is_none());
        assert!(out["hookSpecificOutput"].get("permissionDecision").is_none());
        // Comandi che non scrivono l'eseguibile: nessun avviso, anche se il file è bloccato.
        for cmd in ["cargo check", "cargo test", "ls -la", "git status"] {
            let v_other = json!({
                "hook_event_name": "PreToolUse",
                "tool_name": "Bash",
                "cwd": d,
                "tool_input": { "command": cmd }
            });
            assert_eq!(build_context_with(&v_other, None, &all), None, "{cmd}");
        }
        // Senza comando o fuori da un progetto Rust: nessun avviso.
        let v_empty = json!({ "hook_event_name": "PreToolUse", "tool_name": "Bash", "cwd": d, "tool_input": {} });
        assert_eq!(build_context_with(&v_empty, None, &all), None);
        let no_manifest = tmp_dir("buildctx-nocargo");
        let v_outside = json!({
            "hook_event_name": "PreToolUse",
            "tool_name": "Bash",
            "cwd": no_manifest,
            "tool_input": { "command": "cargo build" }
        });
        assert_eq!(build_context_with(&v_outside, None, &all), None);
        let _ = std::fs::remove_dir_all(no_manifest);
        let _ = std::fs::remove_dir_all(d);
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
}
