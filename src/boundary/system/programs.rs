//! Programmi avviabili nelle shell: rilevamento all'avvio delle CLI degli agenti (Claude Code,
//! Codex, opencode, GitHub Copilot CLI, Antigravity CLI) e delle distribuzioni WSL, elenco delle voci per i menu `+`/`▾` e per il launcher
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
    pub opencode: Found,
    pub copilot: Found,
    pub antigravity: Found,
    /// `bash.exe` di Git for Windows, se installato.
    pub git_bash: Option<PathBuf>,
    /// Vuota se WSL non è installato o non ha distribuzioni.
    pub wsl: Vec<Distro>,
}

impl Detected {
    /// Esito per l'agente di una conversazione.
    pub fn of(&self, engine: crate::entity::chat::Engine) -> &Found {
        use crate::entity::chat::Engine;
        match engine {
            Engine::Claude => &self.claude,
            Engine::Codex => &self.codex,
            Engine::Copilot => &self.copilot,
            Engine::Opencode => &self.opencode,
            Engine::Antigravity => &self.antigravity,
        }
    }
}

static DETECTED: OnceLock<Detected> = OnceLock::new();

/// Risultato del rilevamento, `None` finché il thread non ha finito.
pub fn detected() -> Option<&'static Detected> {
    DETECTED.get()
}

/// Avvia il rilevamento su un thread a parte (una volta sola; le chiamate successive non fanno nulla).
pub fn start_detection(config: &Config) {
    static STARTED: std::sync::Once = std::sync::Once::new();
    let (claude, codex, opencode, copilot, antigravity) = (
        config.claude_command.clone(),
        config.codex_command.clone(),
        config.opencode_command.clone(),
        config.copilot_command.clone(),
        config.antigravity_command.clone(),
    );
    STARTED.call_once(move || {
        let _ = std::thread::Builder::new().name("rilevamento-programmi".into()).spawn(move || {
            let dirs = install_dirs();
            let det = Detected {
                claude: locate(&claude, &dirs),
                codex: locate(&codex, &dirs),
                opencode: locate(&opencode, &dirs),
                copilot: locate(&copilot, &dirs),
                antigravity: locate(&antigravity, &dirs),
                git_bash: git_bash(),
                wsl: wsl_distros(),
            };
            let _ = DETECTED.set(det);
        });
    });
}

// ---------- ricerca degli eseguibili ----------

/// Bash di Git for Windows, come lo cerca Claude Code: `CLAUDE_CODE_GIT_BASH_PATH`, poi
/// accanto a `git.exe` nel PATH, poi la cartella d'installazione standard.
pub fn git_bash() -> Option<PathBuf> {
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

/// Primo elemento di una riga di comando (tra virgolette se ne ha).
pub fn first_token(cmd: &str) -> &str {
    let cmd = cmd.trim_start();
    if let Some(rest) = cmd.strip_prefix('"') {
        return rest.split('"').next().unwrap_or("");
    }
    cmd.split_whitespace().next().unwrap_or("")
}

/// Cartelle d'installazione note delle CLI fuori dal PATH (npm globale, installer nativo di
/// Claude Code, winget, scoop, pnpm, Volta, bun, cargo, installer di Antigravity).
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
        for sub in ["Microsoft\\WinGet\\Links", "pnpm", "Volta\\bin", "agy\\bin"] {
            v.push(l.join(sub));
        }
    }
    v
}

fn path_exts() -> Vec<String> {
    let s = std::env::var("PATHEXT").ok().filter(|s| !s.trim().is_empty()).unwrap_or_else(|| ".COM;.EXE;.BAT;.CMD".into());
    s.split(';').map(|e| e.trim().to_ascii_lowercase()).filter(|e| e.starts_with('.')).collect()
}

/// Dove si trova il programma con cui inizia `cmd` (PATH e cartelle d'installazione note).
pub(crate) fn locate_program(cmd: &str) -> Found {
    locate(cmd, &install_dirs())
}

/// Percorso completo del programma con cui inizia `cmd` e argomenti che lo seguono, per avviarlo
/// senza passare da una shell. `None` se non si trova.
pub fn resolve_program(cmd: &str) -> Option<(PathBuf, Vec<String>)> {
    let mut words = split_args(cmd).into_iter();
    let token = words.next().filter(|t| !t.is_empty())?;
    let dirs = if token.contains(['\\', '/', ':']) {
        vec![PathBuf::new()]
    } else {
        let path = std::env::var_os("PATH").unwrap_or_default();
        std::env::split_paths(&path).chain(install_dirs()).collect()
    };
    let program = find_program(&token, &dirs, &path_exts(), &|p| p.is_file())?;
    Some((program, words.collect()))
}

/// Logica pura di [`resolve_program`]. Un file senza estensione non si avvia: accanto agli shim
/// `.cmd` npm mette uno script di shell con lo stesso nome.
fn find_program(token: &str, dirs: &[PathBuf], exts: &[String], exists: &dyn Fn(&Path) -> bool) -> Option<PathBuf> {
    let lower = token.to_ascii_lowercase();
    let whole = exts.iter().any(|e| lower.ends_with(e.as_str()));
    dirs.iter().find_map(|d| {
        let exact = whole.then(|| d.join(token)).filter(|p| exists(p));
        exact.or_else(|| exts.iter().map(|e| d.join(format!("{token}{e}"))).find(|p| exists(p)))
    })
}

/// Divide una riga di comando agli spazi fuori dalle virgolette; le barre rovesciate restano
/// (sono percorsi).
fn split_args(cmd: &str) -> Vec<String> {
    let (mut out, mut word, mut quoted) = (Vec::new(), None::<String>, false);
    for c in cmd.chars() {
        match c {
            '"' => {
                quoted = !quoted;
                word.get_or_insert_default();
            }
            c if c.is_whitespace() && !quoted => out.extend(word.take()),
            c => word.get_or_insert_default().push(c),
        }
    }
    out.extend(word);
    out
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

/// Riga di comando dell'agente indicato (`claude`, `codex`, `opencode`, `copilot`,
/// `antigravity`), tenendo
/// conto del rilevamento.
pub fn agent_command(cmd: &str, agent: &str) -> String {
    let found = detected().and_then(|d| match agent {
        "claude" => Some(&d.claude),
        "codex" => Some(&d.codex),
        "opencode" => Some(&d.opencode),
        "copilot" => Some(&d.copilot),
        "antigravity" => Some(&d.antigravity),
        _ => None,
    });
    resolve_command(cmd, found)
}

/// App riconosciuta dal primo elemento di una riga di comando (`claude` → `claude-code`).
pub fn app_from_command(cmd: &str) -> Option<&'static str> {
    let token = first_token(cmd);
    let name = Path::new(token).file_stem()?.to_string_lossy().to_ascii_lowercase();
    match name.as_str() {
        "claude" => Some("claude-code"),
        "codex" => Some("codex"),
        "opencode" => Some("opencode"),
        "copilot" => Some("copilot"),
        "agy" => Some("antigravity"),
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

// ---------- shell integration OSC 133 ----------

/// Script PowerShell che avvolge `prompt` (D con il codice del comando precedente, A, il
/// prompt originale, B) e manda C all'Invio con PSReadLine. Se il prompt originale contiene già
/// marcature OSC 133 (oh-my-posh configurato) restituisce il suo testo senza aggiungerne.
pub fn pwsh_integration_script() -> &'static str {
    r#"$global:__spritzer_orig_prompt = $function:prompt
$global:__spritzer_had_prompt = $false
function global:prompt {
    # `$?` e `$LASTEXITCODE` vanno letti per primi: ogni altro comando li cambia.
    $spritzer_ok = $?
    $spritzer_last = $LASTEXITCODE
    $code = 0
    if ($global:__spritzer_had_prompt -and -not $spritzer_ok) {
        # Un cmdlet fallito non tocca $LASTEXITCODE (resta quello di un comando precedente): vale 1.
        if ($spritzer_last -is [int] -and $spritzer_last -ne 0) { $code = $spritzer_last } else { $code = 1 }
    }
    $global:__spritzer_had_prompt = $true
    $text = ''
    if ($null -ne $global:__spritzer_orig_prompt) {
        # Il prompt originale può mostrare lo stato del comando: glielo si lascia com'era.
        $global:LASTEXITCODE = $spritzer_last
        $out = & $global:__spritzer_orig_prompt
        if ($out -is [array]) { $text = ($out | ForEach-Object { [string]$_ }) -join '' } else { $text = [string]$out }
    }
    $esc = [string][char]27
    $st = $esc + [char]92
    # Prompt che manda già le marcature (oh-my-posh): si usa il suo testo, senza doppioni.
    if ($text.Contains($esc + ']133;')) { return $text }
    # `redraw=0`: PowerShell non ridisegna il prompt al ridimensionamento, il terminale non deve cancellarlo.
    return ($esc + ']133;D;' + $code + $st + $esc + ']133;A;redraw=0' + $st + $text + $esc + ']133;B' + $st)
}
try {
    if (Get-Module -ListAvailable -Name PSReadLine) {
        Import-Module PSReadLine -ErrorAction SilentlyContinue
        # C appena l'utente accetta la riga (PSReadLine stampa il testo prima di Invio).
        Set-PSReadLineKeyHandler -Key Enter -ScriptBlock {
            param($key, $arg)
            $line = $null
            $cursor = $null
            [Microsoft.PowerShell.PSConsoleReadLine]::GetBufferState([ref]$line, [ref]$cursor)
            if ($line -and $line.Trim().Length -gt 0) {
                [Console]::Write(([string][char]27) + ']133;C' + ([string][char]27) + [char]92)
            }
            [Microsoft.PowerShell.PSConsoleReadLine]::AcceptLine()
        }
    }
} catch {}
"#
}

/// Riga di comando della shell PowerShell con lo script OSC 133 codificato (`-EncodedCommand`
/// usa UTF-16LE in base64), oppure invariata se non è PowerShell o ha già un `-Command`.
pub fn with_shell_integration(command_line: &str) -> String {
    if !is_powershell_command(command_line) {
        return command_line.to_string();
    }
    let lower = command_line.to_ascii_lowercase();
    if lower.contains("-command") || lower.contains("-encodedcommand") || lower.contains("-file") {
        return command_line.to_string();
    }
    let script = pwsh_integration_script();
    let bytes: Vec<u8> = script.encode_utf16().flat_map(u16::to_le_bytes).collect();
    use base64::Engine;
    let encoded = base64::engine::general_purpose::STANDARD.encode(bytes);
    if lower.contains("-noexit") {
        format!("{command_line} -EncodedCommand {encoded}")
    } else {
        format!("{command_line} -NoExit -EncodedCommand {encoded}")
    }
}

/// True se il primo elemento della riga di comando è `pwsh` o `powershell`.
pub fn is_powershell_command(command_line: &str) -> bool {
    let token = first_token(command_line);
    let name = Path::new(token).file_stem().map(|s| s.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    matches!(name.as_str(), "pwsh" | "powershell")
}

/// Script bash dell'integrazione OSC 133: replica l'avvio di una shell di login (profilo di
/// sistema e utente) e poi usa `PROMPT_COMMAND` per D/A e `PS1`/`PS0` per B/C. Se il prompt
/// manda già le marcature (oh-my-posh) non ne aggiunge.
pub fn bash_integration_script() -> &'static str {
    r#"# Integrazione OSC 133 di Spritzer per bash (caricato con --init-file).
if [ -f /etc/profile ]; then . /etc/profile; fi
if [ -f "$HOME/.bash_profile" ]; then . "$HOME/.bash_profile"
elif [ -f "$HOME/.bash_login" ]; then . "$HOME/.bash_login"
elif [ -f "$HOME/.profile" ]; then . "$HOME/.profile"
fi

# Il prompt manda già le marcature (oh-my-posh, prompt personalizzati)? Allora niente doppioni.
__spritzer_osc133_foreign() {
    [[ "$PS1" == *"133;"* || "$PROMPT_COMMAND" == *"133;"* || "$PROMPT_COMMAND" == *"oh-my-posh"* || "$PROMPT_COMMAND" == *"_omp"* ]]
}

# Prima di PROMPT_COMMAND: D con il codice del comando precedente, poi A.
__spritzer_osc133_prompt() {
    local __spritzer_code=$?
    printf '\033]133;D;%d\033\\\033]133;A\033\\' "$__spritzer_code"
    return $__spritzer_code
}

if ! __spritzer_osc133_foreign; then
    # Senza PS1 il prompt resterebbe fatto della sola marcatura (invisibile): il predefinito di bash.
    if [ -z "$PS1" ]; then PS1='\s-\v\$ '; fi
    PS1="${PS1}"'\[\033]133;B\033\\\]'
    PS0="${PS0}"'\033]133;C\033\\'
    PROMPT_COMMAND="__spritzer_osc133_prompt${PROMPT_COMMAND:+; $PROMPT_COMMAND}"
fi
"#
}

/// Percorso dello script bash dell'integrazione (in `%LOCALAPPDATA%\spritzer`).
pub fn bash_integration_path() -> Option<PathBuf> {
    let base = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).or_else(|| Some(std::env::temp_dir()))?;
    Some(base.join("spritzer").join("shell-integration.bash"))
}

/// Scrive lo script bash dell'integrazione se manca o è cambiato e ne restituisce il percorso.
pub fn ensure_bash_integration() -> Option<PathBuf> {
    let path = bash_integration_path()?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).ok()?;
    }
    let script = bash_integration_script();
    // Bash vuole LF anche se il sorgente (o una futura modifica) usasse CRLF.
    let lf = script.replace("\r\n", "\n");
    if std::fs::read_to_string(&path).ok().as_deref() != Some(lf.as_str()) {
        std::fs::write(&path, lf).ok()?;
    }
    Some(path)
}

/// Riga di comando per bash con `--init-file` che carica lo script dell'integrazione (in
/// sostituzione di `--login`, che lo script replica). Senza script disponibile resta `--login -i`.
pub fn git_bash_command(exe: &str) -> String {
    match bash_integration_path() {
        Some(p) => git_bash_command_with(exe, &p),
        None => format!("{exe} --login -i"),
    }
}

fn git_bash_command_with(exe: &str, path: &Path) -> String {
    let p = path.to_string_lossy().replace('\\', "/");
    format!("{exe} --init-file {} -i", quote_arg(&p))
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
    /// Connessione SSH (src/boundary/system/ssh.rs): il gruppo della connessione è in `note`.
    Ssh,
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
    let git_bash = det.map(|d| if d.git_bash.is_some() { Found::InPath } else { Found::Missing });
    let mut v = vec![
        base(Program::Shell, "PowerShell", Icon::PowerShell, None),
        base(Program::GitBash, "Git Bash", Icon::GitBash, git_bash.as_ref()),
        base(Program::Claude, "Claude Code", Icon::Claude, det.map(|d| &d.claude)),
        base(Program::Codex, "Codex", Icon::Codex, det.map(|d| &d.codex)),
        base(Program::OpenCode, "opencode", Icon::OpenCode, det.map(|d| &d.opencode)),
        base(Program::Copilot, "GitHub Copilot", Icon::Copilot, det.map(|d| &d.copilot)),
        base(Program::Antigravity, "Antigravity", Icon::Antigravity, det.map(|d| &d.antigravity)),
    ];
    // Sandbox Linux: unkernel incluso nell'app, gira nel WebView2 (sempre disponibile).
    v.push(Launchable {
        program: Program::Sandbox,
        label: "Linux sandbox".into(),
        detail: String::new(),
        icon: Icon::Sandbox,
        enabled: true,
        note: String::new(),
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
        Group::Ssh => format!("SSH · {}", l.label),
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

    /// `agy` fuori dal PATH si trova nella cartella del suo installer e si avvia col percorso.
    #[test]
    fn antigravity_found_in_installer_folder() {
        let dir = PathBuf::from(r"C:\Users\a b\AppData\Local\agy\bin");
        let exe = dir.join("agy.exe");
        let found = search("agy", &[], std::slice::from_ref(&dir), &[".exe".into()], &|p| p == exe);
        assert_eq!(found, Found::At(exe.clone()));
        assert_eq!(resolve_command("agy --continue", Some(&found)), format!("\"{}\" --continue", exe.display()));
        assert_eq!(app_from_command("agy --continue"), Some("antigravity"));
        assert_eq!(app_from_command(&format!("\"{}\"", exe.display())), Some("antigravity"));
        if std::env::var_os("LOCALAPPDATA").is_some() {
            assert!(install_dirs().iter().any(|d| d.ends_with("agy\\bin")));
        }
    }

    #[test]
    fn command_lines_are_split_outside_quotes() {
        assert_eq!(split_args(r#" "C:\Program Files\x\claude.exe"  --model  "a b" "" "#), [r"C:\Program Files\x\claude.exe", "--model", "a b", ""]);
        assert!(split_args("  ").is_empty());
    }

    #[test]
    fn programs_resolve_to_a_file_that_can_start() {
        let files = [r"C:\npm\claude", r"C:\npm\claude.cmd", r"C:\bin\claude.exe", r"C:\bin\tool.1.exe"].map(PathBuf::from);
        let exts = [".exe".to_string(), ".cmd".to_string()];
        let find = |token: &str, dirs: &[&str]| {
            let dirs: Vec<PathBuf> = dirs.iter().map(PathBuf::from).collect();
            find_program(token, &dirs, &exts, &|p| files.iter().any(|f| f == p))
        };
        assert_eq!(find("claude", &[r"C:\npm", r"C:\bin"]), Some(files[1].clone()), "lo script senza estensione si salta");
        assert_eq!(find("claude.exe", &[r"C:\npm", r"C:\bin"]), Some(files[2].clone()));
        assert_eq!(find("tool.1", &[r"C:\bin"]), Some(files[3].clone()), "il punto nel nome non è un'estensione");
        assert_eq!(find(r"C:\bin\claude", &[""]), Some(files[2].clone()));
        assert_eq!(find("codex", &[r"C:\npm"]), None);
    }

    #[test]
    fn first_token_and_app() {
        assert_eq!(first_token("  claude --continue"), "claude");
        assert_eq!(first_token("\"C:\\Program Files\\x\\codex.exe\" -m o3"), "C:\\Program Files\\x\\codex.exe");
        assert_eq!(first_token(""), "");
        assert_eq!(app_from_command("claude --resume"), Some("claude-code"));
        assert_eq!(app_from_command("\"C:\\a b\\Codex.CMD\""), Some("codex"));
        assert_eq!(app_from_command("opencode --session x"), Some("opencode"));
        assert_eq!(app_from_command("\"C:\\npm\\copilot.cmd\" --resume x"), Some("copilot"));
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
        assert_eq!(v.len(), 8);
        assert!(v.iter().all(|l| l.enabled && l.note.is_empty()));
        let det = Detected {
            claude: Found::InPath,
            codex: Found::Missing,
            opencode: Found::InPath,
            copilot: Found::Missing,
            antigravity: Found::At(PathBuf::from("C:\\agy\\bin\\agy.exe")),
            git_bash: None,
            wsl: vec![Distro { name: "Ubuntu".into(), default: true }, Distro { name: "Debian".into(), default: false }],
        };
        let v = programs_from(Some(&det));
        assert_eq!(v.len(), 10);
        assert_eq!((&v[1].program, v[1].enabled, v[1].note.as_str()), (&Program::GitBash, false, NOT_INSTALLED));
        assert!(v[2].enabled);
        assert!(!v[3].enabled);
        assert_eq!(v[3].note, NOT_INSTALLED);
        assert!(v[4].enabled);
        assert_eq!((&v[4].program, &v[5].program), (&Program::OpenCode, &Program::Copilot));
        assert!(!v[5].enabled);
        assert_eq!((&v[6].program, v[6].label.as_str(), v[6].enabled), (&Program::Antigravity, "Antigravity", true));
        assert_eq!((&v[7].program, v[7].enabled), (&Program::Sandbox, true));
        assert_eq!(v[8].program, Program::Wsl("Ubuntu".into()));
        assert_eq!((v[8].note.as_str(), full_label(&v[9]).as_str()), ("predefinita", "WSL · Debian"));
        let det = Detected { git_bash: Some(PathBuf::from("C:\\Git\\bin\\bash.exe")), ..det };
        assert!(programs_from(Some(&det))[1].enabled);
        // Prefisso stabile: le voci base restano negli stessi indici.
        assert_eq!(programs_from(None)[..7].iter().map(|l| &l.program).collect::<Vec<_>>(), v[..7].iter().map(|l| &l.program).collect::<Vec<_>>());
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

    #[test]
    fn pwsh_integration_wraps_prompt_without_duplicates() {
        let script = pwsh_integration_script();
        assert!(script.contains("]133;D;") && script.contains("]133;A;redraw=0") && script.contains("]133;B"));
        assert!(script.contains("]133;C") && script.contains("Set-PSReadLineKeyHandler -Key Enter"));
        assert!(script.contains("Contains($esc + ']133;')"), "controllo dei doppioni dal prompt originale");
        assert!(script.contains("$LASTEXITCODE"));
        assert!(script.contains("$spritzer_ok = $?"), "lo stato va letto prima di ogni altro comando");
        assert!(script.contains("[Microsoft.PowerShell.PSConsoleReadLine]::GetBufferState"));
        assert!(script.contains("[Microsoft.PowerShell.PSConsoleReadLine]::AcceptLine()"));
        // La riga di comando aggiunge l'EncodedCommand (UTF-16LE base64) e lascia stare cmd.exe.
        let line = with_shell_integration("pwsh.exe -NoLogo");
        assert!(line.starts_with("pwsh.exe -NoLogo -NoExit -EncodedCommand "), "{line}");
        let b64 = line.rsplit(' ').next().unwrap();
        use base64::Engine;
        let bytes = base64::engine::general_purpose::STANDARD.decode(b64).unwrap();
        let decoded: Vec<u16> = bytes.chunks_exact(2).map(|b| u16::from_le_bytes([b[0], b[1]])).collect();
        assert_eq!(String::from_utf16(&decoded).unwrap(), script);
        assert_eq!(with_shell_integration("cmd.exe /k"), "cmd.exe /k");
        assert_eq!(with_shell_integration("pwsh.exe -EncodedCommand abc"), "pwsh.exe -EncodedCommand abc");
        assert!(is_powershell_command("\"C:\\Program Files\\PowerShell\\7\\pwsh.exe\""));
        assert!(!is_powershell_command("bash.exe --login -i"));
    }

    #[test]
    fn bash_integration_uses_prompt_command_and_ps0() {
        let script = bash_integration_script();
        assert!(script.contains("/etc/profile") && script.contains(".bash_profile"));
        assert!(script.contains("PROMPT_COMMAND=") && script.contains("PS0="));
        assert!(script.contains("]133;D;%d") && script.contains("]133;A") && script.contains("]133;B"));
        assert!(script.contains("]133;C") && script.contains("oh-my-posh"));
        // Il controllo dei doppioni si fa una volta al caricamento: dopo, PS1 contiene la nostra B.
        assert!(script.contains("if ! __spritzer_osc133_foreign; then"), "{script}");
        assert!(script.contains("if [ -z \"$PS1\" ]"), "senza PS1 il prompt resterebbe invisibile");
        let line = git_bash_command_with("bash.exe", Path::new("C:\\Users\\me\\AppData\\Local\\spritzer\\shell-integration.bash"));
        assert_eq!(line, "bash.exe --init-file C:/Users/me/AppData/Local/spritzer/shell-integration.bash -i");
        let spaced = git_bash_command_with("\"C:\\Program Files\\Git\\bin\\bash.exe\"", Path::new("C:\\a b\\s.bash"));
        assert!(spaced.contains("--init-file \"C:/a b/s.bash\" -i"), "{spaced}");
    }
}
