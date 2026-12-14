//! Bridge `statusLine` di Claude Code e collegamento in `~/.claude/settings.json`.
//!
//! Claude Code esegue il comando `statusLine` a ogni aggiornamento passandogli su stdin un
//! JSON con `session_id`, `transcript_path`, `cwd`, `model`, `cost`, `context_window` e, solo
//! per gli abbonati Pro/Max/Ultra (o dietro un gateway con limite di spesa), `rate_limits`
//! (`five_hour`, `seven_day`, `spend_limit`: `used_percentage` 0-100 e `resets_at` in secondi
//! Unix). Fonte: <https://code.claude.com/docs/en/statusline> (consultata il 2026-12-11).
//!
//! `spritzer.exe statusline` salva quel JSON in `%LOCALAPPDATA%\spritzer\cc\<session_id>.json`
//! (scrittura atomica) e poi, se l'utente aveva già una statusLine, la esegue con lo stesso stdin
//! e ne ripete l'output; altrimenti stampa una riga breve. La barra consumo (`usage.rs`) legge
//! quei file. Il binario è `windows_subsystem = "windows"`: stdin/stdout funzionano lo stesso
//! perché Claude Code (via Git Bash o PowerShell) passa le pipe come handle standard del
//! processo figlio (verificato con un eseguibile GUI di prova da bash, pwsh e powershell 5).
//!
//! Il collegamento è esplicito (riga "Collega Claude Code (statusLine)" nelle impostazioni):
//! backup di `settings.json`, statusLine precedente salvata in `config.toml` di spritzer,
//! scrittura atomica che preserva il resto del JSON (ordine delle chiavi compreso).

use crate::entity::config::Config;
use crate::boundary::system::usage::Limit;
use serde_json::{Value, json};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

pub const SUBCOMMAND: &str = "statusline";

/// Limite di spesa dietro un gateway Claude (`rate_limits.spend_limit`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Spend {
    pub used_percent: f64,
    pub resets_at: Option<i64>,
    pub used_usd: Option<f64>,
    pub limit_usd: Option<f64>,
    pub period: Option<String>,
}

/// Campi della statusLine che servono alla barra consumo.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StatusLine {
    pub session_id: String,
    pub cwd: String,
    pub transcript_path: String,
    pub model_id: String,
    pub cost_usd: Option<f64>,
    /// `context_window.total_input_tokens` (input + cache read + cache write).
    pub ctx_input: Option<u64>,
    pub ctx_output: Option<u64>,
    pub ctx_size: Option<u64>,
    /// Percentuale della finestra di autocompact (da v2.1.336; prima della finestra intera).
    pub ctx_used_pct: Option<f64>,
    pub five_hour: Option<Limit>,
    pub seven_day: Option<Limit>,
    pub spend: Option<Spend>,
}

impl StatusLine {
    pub fn parse(v: &Value) -> Self {
        let s = |v: &Value| v.as_str().unwrap_or_default().to_string();
        let cw = &v["context_window"];
        let rl = &v["rate_limits"];
        let limit = |o: &Value, minutes: u64| {
            Some(Limit { used_percent: o["used_percentage"].as_f64()?, window_minutes: Some(minutes), resets_at: o["resets_at"].as_i64() })
        };
        let sp = &rl["spend_limit"];
        let spend = sp["used_percentage"].as_f64().map(|used_percent| Spend {
            used_percent,
            resets_at: sp["resets_at"].as_i64(),
            used_usd: sp["used_usd"].as_f64(),
            limit_usd: sp["limit_usd"].as_f64(),
            period: sp["period"].as_str().map(str::to_string),
        });
        let cwd = v["workspace"]["current_dir"].as_str().or(v["cwd"].as_str()).unwrap_or_default().to_string();
        Self {
            session_id: s(&v["session_id"]),
            cwd,
            transcript_path: s(&v["transcript_path"]),
            model_id: s(&v["model"]["id"]),
            cost_usd: v["cost"]["total_cost_usd"].as_f64(),
            ctx_input: cw["total_input_tokens"].as_u64(),
            ctx_output: cw["total_output_tokens"].as_u64(),
            ctx_size: cw["context_window_size"].as_u64(),
            ctx_used_pct: cw["used_percentage"].as_f64(),
            five_hour: limit(&rl["five_hour"], 300),
            seven_day: limit(&rl["seven_day"], 10_080),
            spend,
        }
    }

    pub fn has_limits(&self) -> bool {
        self.five_hour.is_some() || self.seven_day.is_some() || self.spend.is_some()
    }

    /// Finestra di autocompact ricavata: `used_percentage` = `total_input_tokens` / finestra.
    /// Arrotondata a 1000 token; `None` se i dati non bastano.
    pub fn autocompact_window(&self) -> Option<u64> {
        let (input, pct) = (self.ctx_input?, self.ctx_used_pct?);
        if input < 1000 || pct < 0.5 {
            return None;
        }
        let w = (input as f64 * 100.0 / pct / 1000.0).round() as u64 * 1000;
        Some(match self.ctx_size {
            Some(size) if w > size => size,
            _ => w,
        })
    }
}

/// `%LOCALAPPDATA%\spritzer\cc`: un JSON per sessione di Claude Code.
pub fn cc_dir() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("spritzer").join("cc"))
}

/// Nome di file sicuro per un session_id.
fn file_stem(session_id: &str) -> String {
    let s: String = session_id.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_').take(100).collect();
    if s.is_empty() { "unknown".into() } else { s }
}

pub fn session_file(dir: &Path, session_id: &str) -> PathBuf {
    dir.join(format!("{}.json", file_stem(session_id)))
}

/// `cc\panes\<finestra>-<pane>.txt`: `transcript_path` della sessione di Claude Code che gira
/// in quel pane. Serve alla barra del contesto quando più sessioni condividono la cartella di
/// lavoro: il transcript più recente della cartella potrebbe essere di un altro pane.
pub fn pane_session_file(window: &str, pane: &str) -> Option<PathBuf> {
    Some(cc_dir()?.join("panes").join(format!("{}-{}.txt", file_stem(window), file_stem(pane))))
}

/// Lega la sessione di Claude Code al pane in cui gira. Lo chiamano la statusLine e gli hook,
/// che ereditano dal pane `SPRITZER_HWND`/`SPRITZER_PANE` e ricevono `transcript_path` su stdin.
/// Fuori da spritzer (variabili assenti) non fa nulla.
pub fn record_pane_session(v: &Value) {
    use crate::boundary::cli::hook::{ENV_HWND, ENV_PANE};
    let transcript = v["transcript_path"].as_str().unwrap_or_default().trim();
    let (Ok(window), Ok(pane)) = (std::env::var(ENV_HWND), std::env::var(ENV_PANE)) else { return };
    let Some(file) = pane_session_file(window.trim(), pane.trim()).filter(|_| !transcript.is_empty()) else { return };
    if std::fs::read_to_string(&file).is_ok_and(|s| s == transcript) {
        return;
    }
    let _ = write_atomic(&file, transcript.as_bytes());
    // Legami di finestre chiuse da tempo: si tolgono quando se ne scrive uno nuovo.
    if let Some(dir) = file.parent().and_then(|d| std::fs::read_dir(d).ok()) {
        let week = Duration::from_secs(7 * 86_400);
        for e in dir.flatten() {
            if e.metadata().and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().is_ok_and(|a| a > week)) {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
}

/// Transcript legato al pane da [`record_pane_session`], se esiste ancora.
pub fn pane_transcript(file: &Path) -> Option<PathBuf> {
    let p = PathBuf::from(std::fs::read_to_string(file).ok()?.trim());
    p.is_file().then_some(p)
}

/// Scrive `text` in `path` passando da un file temporaneo nella stessa cartella.
pub fn write_atomic(path: &Path, text: &[u8]) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension(format!("tmp{}", std::process::id()));
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, path).inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })
}

// ---------- sottocomando `spritzer.exe statusline` ----------

/// Entry point del sottocomando: deve essere veloce e non aprire finestre.
pub fn run() {
    let mut raw = Vec::new();
    let _ = std::io::stdin().read_to_end(&mut raw);
    let body = raw.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&raw);
    let v: Value = serde_json::from_slice(body).unwrap_or(Value::Null);
    if let (Some(dir), true) = (cc_dir(), v.is_object()) {
        let _ = write_atomic(&session_file(&dir, v["session_id"].as_str().unwrap_or_default()), body);
        record_pane_session(&v);
    }
    let prev = previous_command(&Config::load().claude_statusline_prev);
    let out = match prev {
        Some(cmd) => run_previous(&cmd, body).unwrap_or_default(),
        None => default_line(&v).into_bytes(),
    };
    let mut so = std::io::stdout().lock();
    let _ = so.write_all(&out);
    let _ = so.flush();
}

/// Comando della statusLine precedente (salvata in config come JSON), se è un comando e non
/// è il bridge stesso.
pub fn previous_command(prev_json: &str) -> Option<String> {
    let v: Value = serde_json::from_str(prev_json).ok()?;
    let cmd = v["command"].as_str()?.trim();
    (!cmd.is_empty() && !is_bridge_command(cmd)).then(|| cmd.to_string())
}

fn is_bridge_command(cmd: &str) -> bool {
    let c = cmd.to_ascii_lowercase();
    c.contains("spritzer") && c.trim_end().ends_with(SUBCOMMAND)
}

/// Bash di Git for Windows, come lo cerca Claude Code: `CLAUDE_CODE_GIT_BASH_PATH`, poi
/// accanto a `git.exe` nel PATH, poi la cartella d'installazione standard.
fn git_bash() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("CLAUDE_CODE_GIT_BASH_PATH").map(PathBuf::from).filter(|p| p.is_file()) {
        return Some(p);
    }
    let path = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path) {
        if dir.join("git.exe").is_file() {
            // ...\Git\cmd\git.exe o ...\Git\bin\git.exe → ...\Git\bin\bash.exe
            if let Some(root) = dir.parent() {
                let b = root.join("bin").join("bash.exe");
                if b.is_file() {
                    return Some(b);
                }
            }
        }
    }
    let pf = std::env::var_os("ProgramFiles").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(r"C:\Program Files"));
    Some(pf.join("Git").join("bin").join("bash.exe")).filter(|p| p.is_file())
}

/// Esegue la statusLine precedente con lo stesso stdin (come farebbe Claude Code: Git Bash se
/// c'è, altrimenti PowerShell) e ne restituisce lo stdout. Massimo 5 s.
fn run_previous(cmd: &str, stdin: &[u8]) -> Option<Vec<u8>> {
    use std::process::{Command, Stdio};
    let mut c = match git_bash() {
        Some(bash) => {
            let mut c = Command::new(bash);
            c.arg("-c").arg(cmd);
            c
        }
        None => {
            let mut c = Command::new("powershell.exe");
            c.args(["-NoProfile", "-NonInteractive", "-Command", cmd]);
            c
        }
    };
    let mut child = crate::boundary::platform::os::no_console(&mut c).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
    let mut si = child.stdin.take()?;
    let input = stdin.to_vec();
    std::thread::spawn(move || {
        let _ = si.write_all(&input);
    });
    let mut so = child.stdout.take()?;
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut out = Vec::new();
        let _ = so.read_to_end(&mut out);
        let _ = tx.send(out);
    });
    match rx.recv_timeout(Duration::from_secs(5)) {
        Ok(out) => {
            let _ = child.wait();
            Some(out)
        }
        Err(_) => {
            let _ = child.kill();
            None
        }
    }
}

/// Riga breve stampata quando l'utente non aveva una sua statusLine.
pub fn default_line(v: &Value) -> String {
    let mut parts = Vec::new();
    if let Some(m) = v["model"]["display_name"].as_str() {
        parts.push(m.to_string());
    }
    if let Some(p) = v["context_window"]["used_percentage"].as_f64() {
        parts.push(format!("ctx {p:.0}%"));
    }
    let sl = StatusLine::parse(v);
    if let Some(l) = &sl.five_hour {
        parts.push(format!("5h {:.0}%", l.used_percent));
    }
    if let Some(l) = &sl.seven_day {
        parts.push(format!("{} {:.0}%", crate::entity::i18n::tr("sett."), l.used_percent));
    }
    if let Some(s) = &sl.spend {
        parts.push(format!("{} {:.0}%", crate::entity::i18n::tr("spesa"), s.used_percent));
    }
    format!("{}\n", parts.join(" · "))
}

// ---------- collegamento in settings.json ----------

/// `settings.json` utente di Claude Code (`CLAUDE_CONFIG_DIR` o `%USERPROFILE%\.claude`).
pub fn claude_settings_path() -> Option<PathBuf> {
    Some(crate::boundary::system::usage::claude_home()?.join("settings.json"))
}

/// Comando da mettere in `statusLine.command`. Claude Code lo esegue con Git Bash (dove le `\`
/// sono caratteri di escape) o con PowerShell: barre in avanti e niente virgolette, che i due
/// interpreti leggono in modo diverso. Con spazi nel percorso si usa il nome corto 8.3.
pub fn bridge_command(exe: &Path) -> String {
    exe_command(exe, SUBCOMMAND)
}

/// `spritzer.exe <sub>` scritto come lo vuole un comando di Claude Code (vedi [`bridge_command`]).
pub fn exe_command(exe: &Path, sub: &str) -> String {
    let p = exe.to_string_lossy().trim_start_matches(r"\\?\").to_string();
    let p = if p.contains(' ') { short_path(&p).unwrap_or(p) } else { p };
    let p = p.replace('\\', "/");
    if p.contains(' ') { format!("\"{p}\" {sub}") } else { format!("{p} {sub}") }
}

fn short_path(p: &str) -> Option<String> {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetShortPathNameW(long: *const u16, short: *mut u16, len: u32) -> u32;
    }
    let wide: Vec<u16> = p.encode_utf16().chain(Some(0)).collect();
    let mut buf = vec![0u16; 1024];
    let n = unsafe { GetShortPathNameW(wide.as_ptr(), buf.as_mut_ptr(), buf.len() as u32) } as usize;
    (n > 0 && n < buf.len()).then(|| String::from_utf16_lossy(&buf[..n]))
}

#[derive(Clone, Debug, PartialEq)]
pub enum LinkState {
    Linked,
    NotLinked,
    /// settings.json illeggibile o non JSON: non si tocca.
    Invalid(String),
}

pub(crate) fn read_settings(path: &Path) -> Result<Value, String> {
    match std::fs::read(path) {
        Ok(b) => {
            let b = b.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&b);
            if b.iter().all(u8::is_ascii_whitespace) {
                return Ok(json!({}));
            }
            match serde_json::from_slice::<Value>(b) {
                Ok(v) if v.is_object() => Ok(v),
                Ok(_) => Err(crate::entity::i18n::tr("settings.json non è un oggetto JSON").into()),
                Err(e) => Err(crate::entity::i18n::fill("settings.json non valido: {}", &[&e.to_string()])),
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(json!({})),
        Err(e) => Err(crate::entity::i18n::fill("lettura settings.json: {}", &[&e.to_string()])),
    }
}

pub fn link_state(path: &Path) -> LinkState {
    match read_settings(path) {
        Ok(v) => {
            if v["statusLine"]["command"].as_str().is_some_and(is_bridge_command) {
                LinkState::Linked
            } else {
                LinkState::NotLinked
            }
        }
        Err(e) => LinkState::Invalid(e),
    }
}

pub(crate) fn backup(path: &Path) -> std::io::Result<()> {
    if path.is_file() {
        let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
        std::fs::copy(path, path.with_file_name(format!("settings.json.spritzer-{secs}.bak")))?;
    }
    Ok(())
}

pub(crate) fn write_settings(path: &Path, v: &Value) -> std::io::Result<()> {
    let mut text = serde_json::to_string_pretty(v).map_err(std::io::Error::other)?;
    text.push('\n');
    write_atomic(path, text.as_bytes())
}

/// Collega il bridge. Restituisce la statusLine precedente (JSON compatto, vuoto se assente o
/// se era già il bridge) da salvare nella configurazione di spritzer.
pub fn link(path: &Path, command: &str) -> Result<String, String> {
    let mut v = read_settings(path)?;
    let old = v.get("statusLine").cloned();
    if old.as_ref().is_some_and(|o| o["command"].as_str().is_some_and(is_bridge_command)) {
        v["statusLine"]["command"] = json!(command);
        write_settings(path, &v).map_err(|e| e.to_string())?;
        return Ok(String::new());
    }
    backup(path).map_err(|e| crate::entity::i18n::fill("backup di settings.json: {}", &[&e.to_string()]))?;
    // Il bridge è leggero: conserva `padding`/`refreshInterval` della statusLine precedente.
    let mut sl = json!({ "type": "command", "command": command });
    if let Some(o) = &old {
        for k in ["padding", "refreshInterval"] {
            if let Some(x) = o.get(k) {
                sl[k] = x.clone();
            }
        }
    }
    v["statusLine"] = sl;
    write_settings(path, &v).map_err(|e| e.to_string())?;
    Ok(old.map(|o| o.to_string()).unwrap_or_default())
}

/// Scollega il bridge ripristinando la statusLine precedente (`prev` vuoto = nessuna).
pub fn unlink(path: &Path, prev: &str) -> Result<(), String> {
    let mut v = read_settings(path)?;
    if !v["statusLine"]["command"].as_str().is_some_and(is_bridge_command) {
        return Ok(()); // già cambiata a mano: non si tocca
    }
    backup(path).map_err(|e| crate::entity::i18n::fill("backup di settings.json: {}", &[&e.to_string()]))?;
    let obj = v.as_object_mut().ok_or("settings.json non è un oggetto")?;
    match serde_json::from_str::<Value>(prev) {
        Ok(p) if p.is_object() => {
            obj.insert("statusLine".into(), p);
        }
        _ => {
            obj.shift_remove("statusLine");
        }
    }
    write_settings(path, &v).map_err(|e| e.to_string())
}

// ---------- riga delle impostazioni ----------

/// Tempo entro cui va ripetuto ←/→ per confermare.
const CONFIRM: Duration = Duration::from_secs(8);

pub fn row_value(pending: Option<Instant>) -> String {
    let Some(path) = claude_settings_path() else { return "—".into() };
    let state = link_state(&path);
    let armed = pending.is_some_and(|t| t.elapsed() < CONFIRM);
    match (state, armed) {
        (LinkState::Linked, true) => "Premi di nuovo per scollegare".into(),
        (LinkState::Linked, false) => "Collegato".into(),
        (LinkState::NotLinked, true) => "Premi di nuovo per collegare".into(),
        (LinkState::NotLinked, false) => "Non collegato".into(),
        (LinkState::Invalid(e), _) => e,
    }
}

/// ←/→ sulla riga: il primo tocco arma la conferma, il secondo (entro [`CONFIRM`]) collega o
/// scollega. Restituisce il messaggio per la barra di stato.
pub fn toggle(config: &mut Config, pending: &mut Option<Instant>) -> String {
    let Some(path) = claude_settings_path() else { return "USERPROFILE non impostato".into() };
    if !pending.is_some_and(|t| t.elapsed() < CONFIRM) {
        *pending = Some(Instant::now());
        return crate::entity::i18n::fill("Premi di nuovo ←/→ per confermare la modifica di {}", &[&path.display().to_string()]);
    }
    *pending = None;
    match link_state(&path) {
        LinkState::Invalid(e) => e,
        LinkState::Linked => match unlink(&path, &config.claude_statusline_prev) {
            Ok(()) => {
                config.claude_statusline_prev.clear();
                "statusLine di Claude Code ripristinata (backup accanto a settings.json)".into()
            }
            Err(e) => e,
        },
        LinkState::NotLinked => {
            let Ok(exe) = std::env::current_exe() else { return "percorso di spritzer.exe sconosciuto".into() };
            match link(&path, &bridge_command(&exe)) {
                Ok(prev) => {
                    config.claude_statusline_prev = prev;
                    "Claude Code collegato: i limiti 5h/settimana arrivano al prossimo aggiornamento della statusLine".into()
                }
                Err(e) => e,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pane_session_binding() {
        let f = pane_session_file("1234", "7").unwrap();
        assert!(f.ends_with("cc/panes/1234-7.txt") || f.ends_with(r"cc\panes\1234-7.txt"));
        assert!(pane_session_file("../x", "7").unwrap().file_name().unwrap().to_str().unwrap() == "x-7.txt");
        let d = tmp_dir("bind");
        let transcript = d.join("abc.jsonl");
        std::fs::write(&transcript, "{}\n").unwrap();
        let bind = d.join("bind.txt");
        std::fs::write(&bind, format!("{}\r\n", transcript.display())).unwrap();
        assert_eq!(pane_transcript(&bind), Some(transcript.clone()));
        std::fs::remove_file(&transcript).unwrap();
        assert_eq!(pane_transcript(&bind), None, "transcript sparito: si torna al più recente della cartella");
        let _ = std::fs::remove_dir_all(&d);
    }

    fn tmp_dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("spritzer-sl-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    const SAMPLE: &str = r#"{
        "cwd": "C:\\proj", "session_id": "abc-123", "transcript_path": "C:\\Users\\x\\.claude\\projects\\C--proj\\abc-123.jsonl",
        "model": {"id": "claude-opus-5-5", "display_name": "Opus"},
        "workspace": {"current_dir": "C:\\proj", "project_dir": "C:\\proj"},
        "cost": {"total_cost_usd": 0.5},
        "context_window": {"total_input_tokens": 36700, "total_output_tokens": 1200, "context_window_size": 1000000,
            "used_percentage": 9.175, "current_usage": {"input_tokens": 10, "output_tokens": 1200, "cache_creation_input_tokens": 700, "cache_read_input_tokens": 35990}},
        "rate_limits": {"five_hour": {"used_percentage": 23.5, "resets_at": 1738425600},
                        "seven_day": {"used_percentage": 41.2, "resets_at": 1738857600},
                        "spend_limit": {"used_percentage": 62.8, "resets_at": 1740787200, "used_usd": 314.12, "limit_usd": 500, "period": "monthly"}}
    }"#;

    #[test]
    fn parses_statusline_json() {
        let v: Value = serde_json::from_str(SAMPLE).unwrap();
        let s = StatusLine::parse(&v);
        assert_eq!(s.session_id, "abc-123");
        assert_eq!(s.cwd, r"C:\proj");
        assert_eq!(s.model_id, "claude-opus-5-5");
        assert_eq!(s.cost_usd, Some(0.5));
        assert_eq!((s.ctx_input, s.ctx_size), (Some(36700), Some(1_000_000)));
        let f = s.five_hour.clone().unwrap();
        assert_eq!((f.used_percent, f.window_minutes, f.resets_at), (23.5, Some(300), Some(1738425600)));
        assert_eq!(s.seven_day.as_ref().unwrap().window_minutes, Some(10_080));
        let sp = s.spend.clone().unwrap();
        assert_eq!((sp.used_usd, sp.limit_usd, sp.period.as_deref()), (Some(314.12), Some(500.0), Some("monthly")));
        // 36700 / 9,175% = 400k
        assert_eq!(s.autocompact_window(), Some(400_000));
        assert!(s.has_limits());
        // API: niente rate_limits, used_percentage null.
        let api = StatusLine::parse(&serde_json::from_str(r#"{"session_id":"x","context_window":{"used_percentage":null,"current_usage":null}}"#).unwrap());
        assert!(!api.has_limits());
        assert_eq!(api.autocompact_window(), None);
        assert_eq!(default_line(&v), "Opus · ctx 9% · 5h 24% · sett. 41% · spesa 63%\n");
    }

    #[test]
    fn session_file_is_sanitized_and_atomic() {
        let d = tmp_dir("cc");
        let p = session_file(&d, "../../evil:id");
        assert_eq!(p.file_name().unwrap().to_str().unwrap(), "evilid.json");
        write_atomic(&p, b"{}").unwrap();
        write_atomic(&p, b"{\"a\":1}").unwrap();
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "{\"a\":1}");
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), 1, "nessun file temporaneo rimasto");
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn previous_command_skips_bridge() {
        assert_eq!(previous_command(r#"{"type":"command","command":"~/.claude/sl.sh"}"#).as_deref(), Some("~/.claude/sl.sh"));
        assert_eq!(previous_command(r#"{"type":"command","command":"C:/x/spritzer.exe statusline"}"#), None);
        assert_eq!(previous_command(""), None);
        assert_eq!(bridge_command(Path::new(r"C:\dev\spritzer.exe")), "C:/dev/spritzer.exe statusline");
    }

    #[test]
    fn link_and_unlink_preserve_settings() {
        let d = tmp_dir("link");
        let p = d.join("settings.json");
        let original = "{\n  \"zeta\": 1,\n  \"statusLine\": {\n    \"type\": \"command\",\n    \"command\": \"~/.claude/sl.sh\",\n    \"padding\": 2\n  },\n  \"alpha\": {\n    \"b\": [1, 2]\n  }\n}\n";
        std::fs::write(&p, original).unwrap();
        assert_eq!(link_state(&p), LinkState::NotLinked);
        let prev = link(&p, "C:/dev/spritzer.exe statusline").unwrap();
        assert_eq!(serde_json::from_str::<Value>(&prev).unwrap()["command"], "~/.claude/sl.sh");
        assert_eq!(link_state(&p), LinkState::Linked);
        let v: Value = serde_json::from_str(&std::fs::read_to_string(&p).unwrap()).unwrap();
        // Ordine delle chiavi e resto del JSON invariati; padding conservato.
        assert_eq!(v.as_object().unwrap().keys().collect::<Vec<_>>(), ["zeta", "statusLine", "alpha"]);
        assert_eq!(v["alpha"]["b"], json!([1, 2]));
        assert_eq!(v["statusLine"]["padding"], 2);
        // Backup creato con il contenuto originale.
        let bak: Vec<_> = std::fs::read_dir(&d).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().ends_with(".bak")).collect();
        assert_eq!(bak.len(), 1);
        assert_eq!(std::fs::read_to_string(bak[0].path()).unwrap(), original);
        // Ricollegare non perde la statusLine precedente.
        assert_eq!(link(&p, "C:/dev/spritzer.exe statusline").unwrap(), "");
        unlink(&p, &prev).unwrap();
        let v: Value = serde_json::from_str(&std::fs::read_to_string(&p).unwrap()).unwrap();
        assert_eq!(v["statusLine"]["command"], "~/.claude/sl.sh");
        assert_eq!(v.as_object().unwrap().keys().collect::<Vec<_>>(), ["zeta", "statusLine", "alpha"]);
        assert_eq!(link_state(&p), LinkState::NotLinked);
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn link_without_previous_and_invalid_file() {
        let d = tmp_dir("link2");
        let p = d.join("settings.json");
        // File assente: viene creato; scollegando la chiave sparisce.
        let prev = link(&p, "C:/spritzer.exe statusline").unwrap();
        assert_eq!(prev, "");
        unlink(&p, &prev).unwrap();
        let v: Value = serde_json::from_str(&std::fs::read_to_string(&p).unwrap()).unwrap();
        assert!(v.get("statusLine").is_none());
        // JSON non valido: nessuna modifica.
        std::fs::write(&p, "{ // commento\n}").unwrap();
        assert!(matches!(link_state(&p), LinkState::Invalid(_)));
        assert!(link(&p, "C:/spritzer.exe statusline").is_err());
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "{ // commento\n}");
        let _ = std::fs::remove_dir_all(d);
    }
}
