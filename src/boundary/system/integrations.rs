//! Controlli dello stato delle integrazioni con gli agenti (Claude Code, Codex).
//!
//! Osserva file, PATH e processi (`--version` con timeout di 2 s) in un thread di background,
//! mai sul thread della UI, e produce le posizioni della checklist definita in
//! `entity::integrations`. La funzione [`refresh`] chiede un nuovo giro di controlli: la UI la
//! richiama a ogni apertura della categoria (e dopo una riparazione); l'esito arriva con
//! `Wake::Integrations` e resta disponibile con [`checks`].
//!
//! Cosa guarda:
//! - comando dell'agente configurato (`claude_command`, `codex_command`): ricerca come
//!   `boundary::system::programs` (PATH e cartelle d'installazione note) e `--version`;
//! - `spritzer.exe` nel PATH;
//! - statusLine e hook di spritzer in `~/.claude/settings.json` (`cli::statusline`,
//!   `cli::hook`);
//! - server MCP "spritzer" in `~/.claude.json` e `~/.codex/config.toml` (facoltativo).

use crate::boundary::cli::{hook, statusline};
use crate::boundary::platform::os;
use crate::boundary::system::programs;
use crate::control::input::{Wake, Waker};
use crate::entity::config::Config;
use crate::entity::integrations::{self, Agent, Check, CommandStatus, Facts};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

/// Attesa massima per `--version`.
const VERSION_TIMEOUT: Duration = Duration::from_secs(2);
/// Oltre questa dimensione un file di configurazione non viene letto.
const MAX_CONFIG: u64 = 16 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
struct Request {
    claude_command: String,
    codex_command: String,
}

impl Request {
    fn from_config(c: &Config) -> Self {
        Self { claude_command: c.claude_command.clone(), codex_command: c.codex_command.clone() }
    }
}

#[derive(Default)]
struct State {
    request: Option<Request>,
    result: Option<Vec<Check>>,
    running: bool,
}

struct Hub {
    state: Mutex<State>,
    cv: Condvar,
}

static HUB: OnceLock<Hub> = OnceLock::new();

fn hub() -> &'static Hub {
    HUB.get_or_init(|| Hub { state: Mutex::new(State::default()), cv: Condvar::new() })
}

fn lock() -> std::sync::MutexGuard<'static, State> {
    hub().state.lock().unwrap_or_else(|e| e.into_inner())
}

/// Avvia il thread dei controlli (una volta sola) con il waker della finestra.
pub fn init(waker: Waker) {
    static STARTED: OnceLock<()> = OnceLock::new();
    if STARTED.set(()).is_ok() {
        let _ = std::thread::Builder::new().name("integrations".into()).stack_size(256 * 1024).spawn(move || worker(waker));
    }
}

/// Chiede un nuovo giro di controlli in background: va chiamata all'apertura della categoria
/// «Integrazioni» delle impostazioni. L'esito arriva con `Wake::Integrations`.
#[allow(dead_code)] // la categoria che la richiama è la sotto-feature #31
pub fn refresh(config: &Config) {
    let h = hub();
    let mut s = lock();
    s.request = Some(Request::from_config(config));
    s.running = true;
    h.cv.notify_all();
}

/// Ultimo esito dei controlli, `None` finché non ne è finito uno.
#[allow(dead_code)] // usato dalla categoria «Integrazioni» (#31)
pub fn checks() -> Option<Vec<Check>> {
    lock().result.clone()
}

/// Vero mentre è in corso un giro di controlli.
#[allow(dead_code)] // usato dalla categoria «Integrazioni» (#31)
pub fn is_running() -> bool {
    lock().running
}

fn worker(waker: Waker) {
    let h = hub();
    loop {
        let req = {
            let mut s = lock();
            loop {
                if let Some(r) = s.request.take() {
                    break r;
                }
                s.running = false;
                s = h.cv.wait(s).unwrap_or_else(|e| e.into_inner());
            }
        };
        let checks = run_checks(&req);
        let mut s = lock();
        // Se nel frattempo è stata chiesta un'altra ricognizione, questo esito è vecchio.
        if s.request.is_none() {
            s.result = Some(checks);
            s.running = false;
            drop(s);
            waker.wake(Wake::Integrations);
        }
    }
}

fn run_checks(req: &Request) -> Vec<Check> {
    let spritzer_in_path = spritzer_in_path();
    let (statusline_on, hooks_on) = match statusline::claude_settings_path() {
        Some(p) => (statusline::link_state(&p) == statusline::LinkState::Linked, hook::link_state(&p) == statusline::LinkState::Linked),
        None => (false, false),
    };
    let claude_mcp = claude_mcp_paths().iter().any(|p| read_capped(p).is_some_and(|t| integrations::claude_mcp_configured(&t)));
    let codex_mcp = codex_config_path().and_then(|p| read_capped(&p)).is_some_and(|t| integrations::codex_mcp_configured(&t));
    let mut out = Vec::new();
    for agent in Agent::ALL {
        let configured = match agent {
            Agent::Claude => &req.claude_command,
            Agent::Codex => &req.codex_command,
        };
        let facts = Facts {
            command: command_status(configured),
            spritzer_in_path,
            statusline: statusline_on,
            hooks: hooks_on,
            mcp: match agent {
                Agent::Claude => claude_mcp,
                Agent::Codex => codex_mcp,
            },
        };
        out.extend(integrations::evaluate(agent, &facts));
    }
    out
}

// ---------- comando dell'agente e `--version` ----------

/// Stato del comando configurato: trovato (con versione, se `--version` risponde) o mancante.
fn command_status(configured: &str) -> CommandStatus {
    if configured.trim().is_empty() {
        return CommandStatus::Missing { configured: configured.trim().to_string() };
    }
    let found = programs::locate_program(configured);
    if !found.ok() {
        return CommandStatus::Missing { configured: configured.trim().to_string() };
    }
    let resolved = programs::resolve_command(configured, Some(&found));
    let version = version_output(&resolved).and_then(|out| integrations::version_from_output(&out));
    CommandStatus::Found { version }
}

/// Esegue `<comando> --version` con il timeout di [`VERSION_TIMEOUT`] e restituisce lo stdout.
fn version_output(resolved: &str) -> Option<String> {
    let comspec = std::env::var("COMSPEC").ok().filter(|c| !c.trim().is_empty()).unwrap_or_else(|| "cmd.exe".into());
    let mut cmd = Command::new(comspec);
    // Gli shim npm degli agenti sono `.cmd`: passare da cmd.exe li esegue come nelle shell dei pane.
    // Riga grezza fra virgolette esterne (tolte da `/s`): i percorsi con spazi restano quotati.
    cmd.args(["/d", "/s", "/c"]);
    os::raw_arg(&mut cmd, &format!("\"{resolved} --version\""));
    run_with_timeout(cmd, VERSION_TIMEOUT)
}

/// Esegue `cmd` senza finestra e ne legge lo stdout, uccidendolo se non finisce entro `timeout`.
fn run_with_timeout(mut cmd: Command, timeout: Duration) -> Option<String> {
    os::no_console(&mut cmd).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
    let mut child = cmd.spawn().ok()?;
    let mut stdout = child.stdout.take()?;
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        use std::io::Read;
        let mut buf = Vec::new();
        if stdout.read_to_end(&mut buf).is_ok() {
            let _ = tx.send(buf);
        }
    });
    let deadline = Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) => {
                let now = Instant::now();
                if now >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return None;
                }
                std::thread::sleep((deadline - now).min(Duration::from_millis(20)));
            }
            Err(_) => {
                let _ = child.kill();
                return None;
            }
        }
    }
    let wait = deadline.saturating_duration_since(Instant::now()).max(Duration::from_millis(50));
    let buf = rx.recv_timeout(wait).ok()?;
    Some(String::from_utf8_lossy(&buf).into_owned())
}

// ---------- PATH e file di configurazione ----------

/// Vero se `spritzer` (con un'estensione di PATHEXT, di norma spritzer.exe) è in una cartella
/// del PATH.
fn spritzer_in_path() -> bool {
    let dirs: Vec<PathBuf> = std::env::var_os("PATH").map(|p| std::env::split_paths(&p).collect()).unwrap_or_default();
    spritzer_in_dirs(&dirs, &path_exts(), &|p| p.is_file())
}

fn path_exts() -> Vec<String> {
    let s = std::env::var("PATHEXT").ok().filter(|s| !s.trim().is_empty()).unwrap_or_else(|| ".COM;.EXE;.BAT;.CMD".into());
    s.split(';').map(|e| e.trim().to_ascii_lowercase()).filter(|e| e.starts_with('.')).collect()
}

/// Logica pura di [`spritzer_in_path`]: cerca `spritzer<ext>` nelle cartelle indicate.
fn spritzer_in_dirs(dirs: &[PathBuf], exts: &[String], exists: &dyn Fn(&Path) -> bool) -> bool {
    dirs.iter().any(|d| exts.iter().any(|e| exists(&d.join(format!("spritzer{e}")))))
}

fn home_dir() -> Option<PathBuf> {
    std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(PathBuf::from)
}

/// Possibili `~/.claude.json` dell'utente: `CLAUDE_CONFIG_DIR` (se impostata) e la home.
fn claude_mcp_paths() -> Vec<PathBuf> {
    let mut v = Vec::new();
    if let Some(d) = std::env::var_os("CLAUDE_CONFIG_DIR") {
        v.push(PathBuf::from(d).join(".claude.json"));
    }
    if let Some(h) = home_dir() {
        let p = h.join(".claude.json");
        if !v.contains(&p) {
            v.push(p);
        }
    }
    v
}

/// `config.toml` di Codex: `CODEX_HOME/config.toml` o `%USERPROFILE%\.codex\config.toml`.
fn codex_config_path() -> Option<PathBuf> {
    if let Some(d) = std::env::var_os("CODEX_HOME") {
        return Some(PathBuf::from(d).join("config.toml"));
    }
    Some(home_dir()?.join(".codex").join("config.toml"))
}

fn read_capped(path: &Path) -> Option<String> {
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() > MAX_CONFIG {
        return None;
    }
    let bytes = std::fs::read(path).ok()?;
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&bytes);
    String::from_utf8(bytes.to_vec()).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_spritzer_in_path_dirs_only() {
        let dirs = [PathBuf::from("C:\\a"), PathBuf::from("C:\\b")];
        let exts: Vec<String> = [".exe", ".cmd"].iter().map(|s| s.to_string()).collect();
        let files = ["C:\\b\\altro.exe", "C:\\a\\altro.exe"];
        let exists = |p: &Path| files.iter().any(|f| Path::new(f) == p);
        assert!(!spritzer_in_dirs(&dirs, &exts, &exists));
        let files = ["C:\\b\\spritzer.exe"];
        let exists = |p: &Path| files.iter().any(|f| Path::new(f) == p);
        assert!(spritzer_in_dirs(&dirs, &exts, &exists));
        assert!(!spritzer_in_dirs(&[], &exts, &exists));
        let files = ["C:\\a\\spritzer.cmd"];
        let exists = |p: &Path| files.iter().any(|f| Path::new(f) == p);
        assert!(spritzer_in_dirs(&dirs, &exts, &exists));
        assert!(!spritzer_in_dirs(&dirs, &[], &exists));
    }

    #[test]
    fn version_command_reads_stdout_and_times_out() {
        let mut ok = Command::new("cmd.exe");
        ok.args(["/d", "/s", "/c"]);
        os::raw_arg(&mut ok, "\"echo 2.1.341\"");
        let out = run_with_timeout(ok, Duration::from_secs(2)).unwrap();
        assert_eq!(integrations::version_from_output(&out).as_deref(), Some("2.1.341"));

        // Processo che non finisce: ucciso allo scadere del timeout, nessun esito.
        let mut slow = Command::new("cmd.exe");
        slow.args(["/c", "ping", "-n", "10", "127.0.0.1"]);
        assert_eq!(run_with_timeout(slow, Duration::from_millis(150)), None);
    }
}
