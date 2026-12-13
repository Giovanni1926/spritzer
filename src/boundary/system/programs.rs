//! Programmi avviabili nelle shell: rilevamento all'avvio delle CLI degli agenti (Claude Code,
//! Codex), delle distribuzioni WSL e del runtime per la sandbox Linux (unkernel), elenco delle voci per i menu `+`/`▾` e per il launcher
//! (`Ctrl+B Spazio`), template dell'utente (`[[templates]]` in `config.toml`).
//!
//! Il rilevamento gira su un thread a parte una volta sola all'avvio e il risultato resta in
//! [`DETECTED`]: i menu aperti prima che finisca mostrano le voci come disponibili (nessuna
//! attesa sulla UI) e senza le distribuzioni WSL, che compaiono in fondo all'elenco appena il
//! rilevamento è pronto (gli indici delle voci già presenti non cambiano).

use crate::entity::config::{Config, Template};
use crate::boundary::ui::icons::Icon;
use crate::control::workspace::Program;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// Dove è stato trovato l'eseguibile di un agente.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Found {
    Missing,
    /// Nel PATH (o il comando in config è già un percorso esistente): si avvia così com'è.
    InPath,
    /// Fuori dal PATH, in una cartella d'installazione nota: si avvia con il percorso completo.
    At(PathBuf),
}

impl Found {
    pub fn ok(&self) -> bool {
        *self != Found::Missing
    }
}

/// Distribuzione WSL installata.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Distro {
    pub name: String,
    /// Distribuzione predefinita di `wsl.exe`.
    pub default: bool,
}

/// Esito del rilevamento all'avvio.
#[derive(Clone, Debug)]
pub struct Detected {
    pub claude: Found,
    pub codex: Found,
    /// Vuota se WSL non è installato o non ha distribuzioni.
    pub wsl: Vec<Distro>,
    /// Runtime per la sandbox Linux; `None` se non c'è né Node 24.20+ né Deno.
    pub sandbox: Option<SandboxRuntime>,
}

/// Runtime JavaScript che avvia la sandbox Linux di unkernel: un kernel Linux compilato in
/// WebAssembly che esegue programmi aarch64 (Alpine). Serve un motore con JSPI
/// (`WebAssembly.Suspending`): Node 24.20 o successivo, oppure Deno 2.x.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SandboxRuntime {
    /// `npx` del Node nel PATH.
    Node,
    /// `deno` (nel PATH o in una cartella d'installazione nota).
    Deno(Found),
}

static DETECTED: OnceLock<Detected> = OnceLock::new();

/// Risultato del rilevamento, `None` finché il thread non ha finito.
pub fn detected() -> Option<&'static Detected> {
    DETECTED.get()
}

/// Avvia il rilevamento su un thread a parte (una volta sola; le chiamate successive non fanno nulla).
pub fn start_detection(config: &Config) {
    static STARTED: std::sync::Once = std::sync::Once::new();
    let (claude, codex) = (config.claude_command.clone(), config.codex_command.clone());
    STARTED.call_once(move || {
        let _ = std::thread::Builder::new().name("rilevamento-programmi".into()).spawn(move || {
            let dirs = install_dirs();
            let det = Detected {
                claude: locate(&claude, &dirs),
                codex: locate(&codex, &dirs),
                wsl: wsl_distros(),
                sandbox: sandbox_runtime(&dirs),
            };
            let _ = DETECTED.set(det);
        });
    });
}

// ---------- ricerca degli eseguibili ----------

/// Primo elemento di una riga di comando (tra virgolette se ne ha).
pub fn first_token(cmd: &str) -> &str {
    let cmd = cmd.trim_start();
    if let Some(rest) = cmd.strip_prefix('"') {
        return rest.split('"').next().unwrap_or("");
    }
    cmd.split_whitespace().next().unwrap_or("")
}

/// Cartelle d'installazione note delle CLI fuori dal PATH (npm globale, installer nativo di
/// Claude Code, winget, scoop, pnpm, Volta, bun, cargo).
fn install_dirs() -> Vec<PathBuf> {
    let env = |k: &str| std::env::var_os(k).map(PathBuf::from);
    let mut v = Vec::new();
    if let Some(a) = env("APPDATA") {
        v.push(a.join("npm"));
    }
    if let Some(h) = env("USERPROFILE") {
        for sub in [".local\\bin", "scoop\\shims", ".bun\\bin", ".cargo\\bin"] {
            v.push(h.join(sub));
        }
    }
    if let Some(l) = env("LOCALAPPDATA") {
        for sub in ["Microsoft\\WinGet\\Links", "pnpm", "Volta\\bin"] {
            v.push(l.join(sub));
        }
    }
    v
}

fn path_exts() -> Vec<String> {
    let s = std::env::var("PATHEXT").ok().filter(|s| !s.trim().is_empty()).unwrap_or_else(|| ".COM;.EXE;.BAT;.CMD".into());
    s.split(';').map(|e| e.trim().to_ascii_lowercase()).filter(|e| e.starts_with('.')).collect()
}

/// Dove si trova il programma con cui inizia `cmd`.
fn locate(cmd: &str, extra: &[PathBuf]) -> Found {
    let path: Vec<PathBuf> = std::env::var_os("PATH").map(|p| std::env::split_paths(&p).collect()).unwrap_or_default();
    search(first_token(cmd), &path, extra, &path_exts(), &|p| p.is_file())
}

/// Logica pura di [`locate`]: `exists` dice se un file esiste.
fn search(token: &str, path: &[PathBuf], extra: &[PathBuf], exts: &[String], exists: &dyn Fn(&Path) -> bool) -> Found {
    if token.is_empty() {
        return Found::Missing;
    }
    let has_ext = Path::new(token).extension().is_some();
    let candidates = |dir: &Path| -> Option<PathBuf> {
        let base = dir.join(token);
        if has_ext && exists(&base) {
            return Some(base);
        }
        exts.iter().map(|e| dir.join(format!("{token}{e}"))).find(|p| exists(p))
    };
    // Percorso esplicito nel comando: nessuna ricerca.
    if token.contains(['\\', '/', ':']) {
        let p = Path::new(token);
        let ok = exists(p) || (!has_ext && exts.iter().any(|e| exists(Path::new(&format!("{token}{e}")))));
        return if ok { Found::InPath } else { Found::Missing };
    }
    if path.iter().any(|d| candidates(d).is_some()) {
        return Found::InPath;
    }
    extra.iter().find_map(|d| candidates(d)).map_or(Found::Missing, Found::At)
}

/// Riga di comando di un agente: se l'eseguibile è stato trovato fuori dal PATH, il primo
/// elemento diventa il percorso completo (tra virgolette se contiene spazi).
pub fn resolve_command(cmd: &str, found: Option<&Found>) -> String {
    let Some(Found::At(p)) = found else { return cmd.to_string() };
    let trimmed = cmd.trim_start();
    let token = first_token(trimmed);
    let skip = if trimmed.starts_with('"') { token.len() + 2 } else { token.len() };
    let rest = trimmed.get(skip.min(trimmed.len())..).unwrap_or("");
    let p = p.to_string_lossy();
    let p = if p.contains(' ') { format!("\"{p}\"") } else { p.into_owned() };
    format!("{p}{rest}")
}

/// Riga di comando dell'agente indicato, tenendo conto del rilevamento.
pub fn agent_command(cmd: &str, claude: bool) -> String {
    let found = detected().map(|d| if claude { &d.claude } else { &d.codex });
    resolve_command(cmd, found)
}

/// App riconosciuta dal primo elemento di una riga di comando (`claude` → `claude-code`).
pub fn app_from_command(cmd: &str) -> Option<&'static str> {
    let token = first_token(cmd);
    let name = Path::new(token).file_stem()?.to_string_lossy().to_ascii_lowercase();
    match name.as_str() {
        "claude" => Some("claude-code"),
        "codex" => Some("codex"),
        _ => None,
    }
}

/// Argomento per la riga di comando di Windows (regole di `CommandLineToArgvW`): tra virgolette
/// se serve, con le barre rovesciate prima di una virgoletta raddoppiate.
pub fn quote_arg(s: &str) -> String {
    if !s.is_empty() && !s.contains([' ', '\t', '"']) {
        return s.to_string();
    }
    let mut out = String::from("\"");
    let mut slashes = 0;
    for c in s.chars() {
        match c {
            '\\' => slashes += 1,
            '"' => {
                out.extend(std::iter::repeat_n('\\', slashes * 2 + 1));
                out.push('"');
                slashes = 0;
                continue;
            }
            _ => {}
        }
        if c != '\\' {
            out.extend(std::iter::repeat_n('\\', slashes));
            slashes = 0;
            out.push(c);
        }
    }
    out.extend(std::iter::repeat_n('\\', slashes * 2));
    out.push('"');
    out
}

/// Riga di comando di una shell WSL nella distribuzione `distro`, che parte nella cartella
/// Windows `cwd` (`wsl.exe --cd` accetta percorsi Windows e li traduce in `/mnt/...`).
pub fn wsl_command(distro: &str, cwd: &str) -> String {
    let mut s = format!("wsl.exe -d {}", quote_arg(distro));
    if !cwd.is_empty() {
        s.push_str(" --cd ");
        s.push_str(&quote_arg(cwd));
    }
    s
}

// ---------- sandbox Linux (unkernel) ----------

/// Pacchetto npm di unkernel, fissato a una versione provata su Windows (Deno 2.9.7): le
/// versioni nuove si adottano a mano dopo averle provate.
pub const UNKERNEL_PACKAGE: &str = "unkernel@0.3.0-261211-8c60aa6";

/// Versione minima di Node con JSPI attivo (`engines` del pacchetto unkernel).
const NODE_MIN: (u32, u32) = (24, 20);

/// Runtime disponibile per la sandbox: Node se è abbastanza recente, altrimenti Deno.
fn sandbox_runtime(dirs: &[PathBuf]) -> Option<SandboxRuntime> {
    let node = crate::boundary::platform::os::no_console(&mut std::process::Command::new("node"))
        .arg("--version")
        .output()
        .ok()
        .filter(|o| o.status.success())
        .and_then(|o| node_version(&String::from_utf8_lossy(&o.stdout)));
    if node.is_some_and(|v| v >= NODE_MIN) {
        return Some(SandboxRuntime::Node);
    }
    let path: Vec<PathBuf> = std::env::var_os("PATH").map(|p| std::env::split_paths(&p).collect()).unwrap_or_default();
    let mut extra = dirs.to_vec();
    if let Some(h) = std::env::var_os("USERPROFILE") {
        extra.push(PathBuf::from(h).join(".deno\\bin"));
    }
    let deno = search("deno", &path, &extra, &path_exts(), &|p| p.is_file());
    deno.ok().then_some(SandboxRuntime::Deno(deno))
}

/// `(major, minor)` dall'output di `node --version` (`v24.20.1`).
fn node_version(s: &str) -> Option<(u32, u32)> {
    let mut it = s.trim().strip_prefix('v')?.split('.');
    Some((it.next()?.parse().ok()?, it.next()?.parse().ok()?))
}

/// Riga di comando (senza `cmd /c`) della sandbox Linux: Alpine in unkernel, con la cartella
/// Windows `cwd` montata in sola lettura su `/work` e il log di boot del kernel spento
/// (`--append quiet`; con `--append` la distribuzione va indicata). Senza runtime rilevato si
/// prova `npx`.
pub fn sandbox_command(runtime: Option<&SandboxRuntime>, cwd: &str) -> String {
    let mut s = match runtime {
        Some(SandboxRuntime::Deno(found)) => resolve_command(&format!("deno run -A npm:{UNKERNEL_PACKAGE}"), Some(found)),
        _ => format!("npx -y {UNKERNEL_PACKAGE}"),
    };
    s.push_str(" --distro alpine --append quiet");
    if !cwd.is_empty() {
        s.push_str(" --mount ");
        // Barra finale tolta, tranne nella radice di un disco (`C:\`).
        let dir = Some(cwd.trim_end_matches(['\\', '/'])).filter(|d| !d.ends_with(':')).unwrap_or(cwd);
        s.push_str(&quote_arg(&format!("{dir}:/work:ro")));
    }
    s
}

pub const SANDBOX_MISSING: &str = "serve Node 24.20+ o Deno";

// ---------- WSL ----------

/// Distribuzioni WSL dal registro (`HKCU\...\Lxss`, una sottochiave per distribuzione con il
/// valore `DistributionName`): più veloce e affidabile che leggere `wsl -l -q` (UTF-16).
fn wsl_distros() -> Vec<Distro> {
    let sys = std::env::var_os("SystemRoot").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("C:\\Windows"));
    if !sys.join("System32").join("wsl.exe").is_file() {
        return Vec::new();
    }
    let (entries, default) = crate::boundary::platform::os::wsl_distros();
    distros_from(entries, default.as_deref())
}

/// Ordina e filtra le voci `(guid, nome)` del registro: la predefinita per prima, poi per nome;
/// escluse le distribuzioni interne di Docker Desktop (non sono shell da usare).
fn distros_from(entries: Vec<(String, String)>, default_guid: Option<&str>) -> Vec<Distro> {
    let is_default = |g: &str| default_guid.is_some_and(|d| d.eq_ignore_ascii_case(g));
    let mut v: Vec<Distro> = Vec::new();
    for (guid, name) in entries {
        let name = name.trim().to_string();
        if name.is_empty() || name.to_ascii_lowercase().starts_with("docker-desktop") || v.iter().any(|d| d.name.eq_ignore_ascii_case(&name)) {
            continue;
        }
        v.push(Distro { name, default: is_default(&guid) });
    }
    v.sort_by(|a, b| b.default.cmp(&a.default).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())));
    v
}

// ---------- voci per menu e launcher ----------

/// Voce avviabile (menu `+`/`▾`, scelta del programma per un nuovo workspace, launcher).
#[derive(Clone, Debug, PartialEq)]
pub struct Launchable {
    pub program: Program,
    pub label: String,
    /// Testo secondario (riga di comando di un template).
    pub detail: String,
    pub icon: Icon,
    pub enabled: bool,
    /// Nota a destra: "non installato", "predefinita".
    pub note: String,
    /// Cartella di avvio (template con `cwd`); `None` = cartella del workspace.
    pub cwd: Option<String>,
    /// Gruppo nei menu (le distribuzioni WSL vanno in un sottomenu se sono più di una).
    pub group: Group,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    Base,
    Wsl,
    Template,
}

pub const NOT_INSTALLED: &str = "non installato";

/// Programmi (PowerShell, agenti, WSL) secondo il rilevamento `det` (`None` = non ancora pronto:
/// tutto disponibile, nessuna distribuzione).
pub fn programs_from(det: Option<&Detected>) -> Vec<Launchable> {
    let base = |program, label: &str, icon, found: Option<&Found>| {
        let enabled = found.is_none_or(Found::ok);
        Launchable {
            program,
            label: label.into(),
            detail: String::new(),
            icon,
            enabled,
            note: if enabled { String::new() } else { NOT_INSTALLED.into() },
            cwd: None,
            group: Group::Base,
        }
    };
    let mut v = vec![
        base(Program::Shell, "PowerShell", Icon::PowerShell, None),
        base(Program::Claude, "Claude Code", Icon::Claude, det.map(|d| &d.claude)),
        base(Program::Codex, "Codex", Icon::Codex, det.map(|d| &d.codex)),
    ];
    let sandbox_ok = det.is_none_or(|d| d.sandbox.is_some());
    v.push(Launchable {
        program: Program::Sandbox,
        label: "Linux sandbox".into(),
        detail: String::new(),
        icon: Icon::Sandbox,
        enabled: sandbox_ok,
        note: if sandbox_ok { String::new() } else { SANDBOX_MISSING.into() },
        cwd: None,
        group: Group::Base,
    });
    for d in det.map(|d| d.wsl.as_slice()).unwrap_or_default() {
        v.push(Launchable {
            program: Program::Wsl(d.name.clone()),
            label: d.name.clone(),
            detail: String::new(),
            icon: Icon::Distro(d.name.clone()),
            enabled: true,
            note: if d.default { "predefinita".into() } else { String::new() },
            cwd: None,
            group: Group::Wsl,
        });
    }
    v
}

/// Programmi secondo il rilevamento corrente.
pub fn programs() -> Vec<Launchable> {
    programs_from(detected())
}

/// Template dell'utente come voci avviabili (quelli senza nome o comando sono ignorati).
pub fn templates_from(templates: &[Template]) -> Vec<Launchable> {
    templates
        .iter()
        .filter(|t| !t.name.trim().is_empty() && !t.command.trim().is_empty())
        .map(|t| Launchable {
            program: Program::Template { name: t.name.trim().into(), command: t.command.trim().into() },
            label: t.name.trim().into(),
            detail: t.command.trim().into(),
            icon: Icon::Template(t.name.trim().into()),
            enabled: true,
            note: String::new(),
            cwd: Some(t.cwd.trim().to_string()).filter(|c| !c.is_empty()),
            group: Group::Template,
        })
        .collect()
}

/// Etichetta completa di una voce nel launcher (le distribuzioni con il prefisso «WSL»).
pub fn full_label(l: &Launchable) -> String {
    match l.group {
        Group::Wsl => format!("WSL · {}", l.label),
        _ => l.label.clone(),
    }
}

/// Cartella di avvio di un template: `~` = home, percorso relativo = dentro la cartella del
/// workspace, assoluto così com'è.
pub fn template_cwd(tpl: &str, ws_cwd: &str, home: &str) -> String {
    let tpl = tpl.trim();
    if tpl == "~" {
        return home.to_string();
    }
    if let Some(rest) = tpl.strip_prefix("~\\").or_else(|| tpl.strip_prefix("~/")) {
        return Path::new(home).join(rest).to_string_lossy().into_owned();
    }
    let p = Path::new(tpl);
    if p.is_absolute() || ws_cwd.is_empty() {
        return tpl.to_string();
    }
    Path::new(ws_cwd).join(p).to_string_lossy().into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_token_and_app() {
        assert_eq!(first_token("  claude --continue"), "claude");
        assert_eq!(first_token("\"C:\\Program Files\\x\\codex.exe\" -m o3"), "C:\\Program Files\\x\\codex.exe");
        assert_eq!(first_token(""), "");
        assert_eq!(app_from_command("claude --resume"), Some("claude-code"));
        assert_eq!(app_from_command("\"C:\\a b\\Codex.CMD\""), Some("codex"));
        assert_eq!(app_from_command("npm run dev"), None);
    }

    #[test]
    fn search_prefers_path_then_install_dirs() {
        let exts: Vec<String> = [".exe", ".cmd"].iter().map(|s| s.to_string()).collect();
        let path = [PathBuf::from("C:\\bin")];
        let extra = [PathBuf::from("C:\\Users\\me\\AppData\\Roaming\\npm"), PathBuf::from("C:\\Users\\me\\.local\\bin")];
        let files = ["C:\\bin\\codex.cmd", "C:\\Users\\me\\.local\\bin\\claude.exe", "D:\\tools\\agent.exe"];
        let exists = |p: &Path| files.iter().any(|f| Path::new(f) == p);
        assert_eq!(search("codex", &path, &extra, &exts, &exists), Found::InPath);
        assert_eq!(search("claude", &path, &extra, &exts, &exists), Found::At(PathBuf::from("C:\\Users\\me\\.local\\bin\\claude.exe")));
        assert_eq!(search("claude.exe", &path, &extra, &exts, &exists), Found::At(PathBuf::from("C:\\Users\\me\\.local\\bin\\claude.exe")));
        assert_eq!(search("gemini", &path, &extra, &exts, &exists), Found::Missing);
        assert_eq!(search("D:\\tools\\agent", &path, &extra, &exts, &exists), Found::InPath);
        assert_eq!(search("D:\\tools\\manca.exe", &path, &extra, &exts, &exists), Found::Missing);
        assert_eq!(search("", &path, &extra, &exts, &exists), Found::Missing);
    }

    #[test]
    fn resolve_replaces_only_the_program() {
        let at = Found::At(PathBuf::from("C:\\Users\\me\\.local\\bin\\claude.exe"));
        assert_eq!(resolve_command("claude --continue", Some(&at)), "C:\\Users\\me\\.local\\bin\\claude.exe --continue");
        assert_eq!(resolve_command("claude", Some(&Found::InPath)), "claude");
        assert_eq!(resolve_command("claude", None), "claude");
        let spaced = Found::At(PathBuf::from("C:\\Users\\Mario Rossi\\npm\\codex.cmd"));
        assert_eq!(resolve_command("\"codex\" exec", Some(&spaced)), "\"C:\\Users\\Mario Rossi\\npm\\codex.cmd\" exec");
    }

    #[test]
    fn quoting_and_wsl_command() {
        assert_eq!(quote_arg("Ubuntu"), "Ubuntu");
        assert_eq!(quote_arg(""), "\"\"");
        assert_eq!(quote_arg("C:\\Users\\Mario Rossi"), "\"C:\\Users\\Mario Rossi\"");
        // Barra finale raddoppiata davanti alla virgoletta di chiusura.
        assert_eq!(quote_arg("C:\\a b\\"), "\"C:\\a b\\\\\"");
        assert_eq!(quote_arg("a\"b"), "\"a\\\"b\"");
        assert_eq!(wsl_command("Ubuntu-22.04", "C:\\src"), "wsl.exe -d Ubuntu-22.04 --cd C:\\src");
        assert_eq!(wsl_command("Debian", "C:\\Users\\Mario Rossi"), "wsl.exe -d Debian --cd \"C:\\Users\\Mario Rossi\"");
        assert_eq!(wsl_command("Debian", ""), "wsl.exe -d Debian");
    }

    #[test]
    fn sandbox_command_lines() {
        assert_eq!(node_version("v24.20.1\n"), Some((24, 20)));
        assert_eq!(node_version("v22.20.0"), Some((22, 20)));
        assert!(node_version("v22.20.0").unwrap() < NODE_MIN && (25, 0) >= NODE_MIN);
        assert_eq!(node_version("boh"), None);
        let pkg = UNKERNEL_PACKAGE;
        let q = "--distro alpine --append quiet";
        assert_eq!(sandbox_command(Some(&SandboxRuntime::Node), ""), format!("npx -y {pkg} {q}"));
        assert_eq!(sandbox_command(None, "C:\\src\\"), format!("npx -y {pkg} {q} --mount C:\\src:/work:ro"));
        assert_eq!(sandbox_command(None, "D:\\"), format!("npx -y {pkg} {q} --mount D:\\:/work:ro"));
        let deno = SandboxRuntime::Deno(Found::At(PathBuf::from("C:\\Users\\Mario Rossi\\.deno\\bin\\deno.exe")));
        assert_eq!(
            sandbox_command(Some(&deno), "C:\\Users\\Mario Rossi"),
            format!("\"C:\\Users\\Mario Rossi\\.deno\\bin\\deno.exe\" run -A npm:{pkg} {q} --mount \"C:\\Users\\Mario Rossi:/work:ro\"")
        );
    }

    #[test]
    fn distros_sorted_default_first_without_docker() {
        let e = |g: &str, n: &str| (g.to_string(), n.to_string());
        let v = distros_from(
            vec![e("{1}", "docker-desktop"), e("{2}", "Ubuntu"), e("{3}", "debian"), e("{4}", "Alpine"), e("{5}", ""), e("{6}", "ubuntu")],
            Some("{3}"),
        );
        let names: Vec<&str> = v.iter().map(|d| d.name.as_str()).collect();
        assert_eq!(names, ["debian", "Alpine", "Ubuntu"]);
        assert!(v[0].default && !v[1].default);
        assert!(distros_from(vec![], None).is_empty());
    }

    #[test]
    fn program_list_follows_detection() {
        // Rilevamento non ancora pronto: tutto disponibile, nessuna WSL.
        let v = programs_from(None);
        assert_eq!(v.len(), 4);
        assert!(v.iter().all(|l| l.enabled && l.note.is_empty()));
        let det = Detected {
            claude: Found::InPath,
            codex: Found::Missing,
            wsl: vec![Distro { name: "Ubuntu".into(), default: true }, Distro { name: "Debian".into(), default: false }],
            sandbox: None,
        };
        let v = programs_from(Some(&det));
        assert_eq!(v.len(), 6);
        assert!(v[1].enabled);
        assert!(!v[2].enabled);
        assert_eq!(v[2].note, NOT_INSTALLED);
        assert_eq!((&v[3].program, v[3].enabled, v[3].note.as_str()), (&Program::Sandbox, false, SANDBOX_MISSING));
        assert_eq!(v[4].program, Program::Wsl("Ubuntu".into()));
        assert_eq!((v[4].note.as_str(), full_label(&v[5]).as_str()), ("predefinita", "WSL · Debian"));
        // Prefisso stabile: le voci base restano negli stessi indici.
        assert_eq!(programs_from(None)[..4].iter().map(|l| &l.program).collect::<Vec<_>>(), v[..4].iter().map(|l| &l.program).collect::<Vec<_>>());
        let with_deno = Detected { sandbox: Some(SandboxRuntime::Deno(Found::InPath)), ..det };
        assert!(programs_from(Some(&with_deno))[3].enabled);
    }

    #[test]
    fn templates_become_launchables() {
        let t = |n: &str, c: &str, d: &str| Template { name: n.into(), command: c.into(), cwd: d.into() };
        let v = templates_from(&[t("Review", "claude \"/review\"", ""), t("", "x", ""), t("Dev", " npm run dev ", "web")]);
        assert_eq!(v.len(), 2);
        assert_eq!(v[0].program, Program::Template { name: "Review".into(), command: "claude \"/review\"".into() });
        assert_eq!(v[0].cwd, None);
        assert_eq!((v[1].detail.as_str(), v[1].cwd.as_deref()), ("npm run dev", Some("web")));
    }

    #[test]
    fn template_cwd_resolution() {
        assert_eq!(template_cwd("~", "C:\\ws", "C:\\Users\\me"), "C:\\Users\\me");
        assert_eq!(template_cwd("~\\src", "C:\\ws", "C:\\Users\\me"), "C:\\Users\\me\\src");
        assert_eq!(template_cwd("D:\\x", "C:\\ws", "C:\\Users\\me"), "D:\\x");
        assert_eq!(template_cwd("web", "C:\\ws", "C:\\Users\\me"), "C:\\ws\\web");
    }
}
