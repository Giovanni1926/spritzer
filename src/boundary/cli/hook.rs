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
//! `PreToolUse` su `Bash` e `PowerShell` aggiunge un avviso non bloccante (`additionalContext`)
//! quando il comando è `cargo build`/`cargo run` e l'eseguibile di destinazione è aperto: la
//! build fallirebbe con «Accesso negato» (os error 5).
//!
//! Su `UserPromptSubmit` l'hook aggiunge al contesto i comandi finiti nei terminali del workspace
//! dall'ultimo turno (#163).
//!
//! Senza spritzer (variabili assenti, finestra chiusa) il comando legge stdin, non stampa
//! nulla ed esce con 0: Claude Code non se ne accorge.
//!
//! Il collegamento è esplicito (riga "Collega Claude Code (hook)" nelle impostazioni), come
//! per la statusLine: backup di `settings.json`, voci aggiunte accanto a quelle dell'utente e
//! tolte allo scollegamento senza toccare il resto.
//!
//! Un evento o uno strumento che l'hook non conosce (configurazioni scritte da versioni precedenti,
//! che ascoltano anche `Edit` e `Write`) non stampa nulla ed esce con 0.

use crate::boundary::cli::mcp;
use crate::boundary::cli::statusline::{backup, claude_settings_path, exe_command, read_settings, write_settings, LinkState};
use crate::entity::integrations::{self, HOOK_EVENTS, QUESTION_TOOLS};
use crate::entity::term::commands::{CommandSummary, format_context};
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

/// Eventi collegati e loro `matcher` (`None` = tutti, o evento senza matcher): la tabella
/// sta nel modello delle integrazioni (`entity::integrations::HOOK_EVENTS`).
const EVENTS: [(&str, Option<&str>); 7] = HOOK_EVENTS;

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

/// Vero se il testo è il comando slash `/clear` (anche con spazi attorno).
fn is_clear_command(text: &str) -> bool {
    text.trim().eq_ignore_ascii_case("/clear")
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
        "UserPromptSubmit" => Some(if v["prompt"].as_str().is_some_and(is_clear_command) {
            Signal::Clear
        } else {
            Signal::Working
        }),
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
    let (pane, kind) = s.trim().split_once(' ')?;
    Some((pane.parse().ok()?, Signal::parse(kind)?))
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
    let env = |k| std::env::var(k).ok().and_then(|s| s.trim().parse::<u64>().ok());
    let context = added_context(event, &v, build_context, || terminal_context(env(ENV_PANE)? as u32));
    if let Some(context) = context {
        // Senza `println!`: se Claude Code ha già chiuso la pipe l'hook finisce comunque con 0.
        let _ = writeln!(std::io::stdout(), "{}", context_output(event, &context));
    }
    if let (Some(hwnd), Some(pane), Some(sig)) = (env(ENV_HWND), env(ENV_PANE), signal(event, &v)) {
        send(hwnd as isize, pane as u32, sig);
    }
}

/// Testo da aggiungere al contesto dell'agente: l'avviso prima di una build con l'eseguibile aperto
/// e, a ogni prompt, i comandi finiti nei terminali. Gli altri eventi non aggiungono niente.
fn added_context(
    event: &str,
    v: &Value,
    build: impl Fn(&Value) -> Option<String>,
    terminals: impl Fn() -> Option<String>,
) -> Option<String> {
    match event {
        "PreToolUse" if is_shell_tool(v["tool_name"].as_str().unwrap_or_default()) => build(v),
        "UserPromptSubmit" => terminals(),
        _ => None,
    }
    .filter(|s| !s.is_empty())
}

/// Comandi finiti nei terminali del workspace dall'ultimo turno, per l'`additionalContext`.
/// `None` se l'app non risponde, se il canale locale non c'è o se non c'è nessun comando.
fn terminal_context(pane: u32) -> Option<String> {
    let wait = Duration::from_millis(800);
    let reply = mcp::query_local("terminal_commands", &json!({ "pane": pane }), wait)?;
    let summaries = parse_commands(&reply);
    let ctx = format_context(&summaries);
    (!ctx.is_empty()).then_some(ctx)
}

/// Estrae i riepiloghi dalla risposta del canale locale (`{content: [{type:"text", text:"[...]"}]}`).
fn parse_commands(reply: &Value) -> Vec<CommandSummary> {
    if reply.get("isError").and_then(Value::as_bool) == Some(true) {
        return Vec::new();
    }
    reply
        .pointer("/content/0/text")
        .and_then(Value::as_str)
        .and_then(|text| serde_json::from_str::<Vec<CommandSummary>>(text).ok())
        .unwrap_or_default()
}

/// Risposta dell'hook con `additionalContext`, su una riga.
fn context_output(event: &str, context: &str) -> String {
    json!({
        "hookSpecificOutput": {
            "hookEventName": event,
            "additionalContext": context,
        }
    })
    .to_string()
}

fn send(window: isize, pane: u32, sig: Signal) -> bool {
    os::send_to_window(window, encode(pane, sig).as_bytes())
}

// ---------- avviso prima di una build con l'eseguibile aperto ----------

/// Dati di un comando `cargo build`/`run`/`test` che può scrivere l'eseguibile.
#[derive(Debug, Clone, PartialEq, Eq)]
struct BuildCommand {
    release: bool,
    manifest_path: Option<PathBuf>,
    target_dir: Option<PathBuf>,
    bin: Option<String>,
    /// `cargo test`: l'eseguibile si riscrive solo se ci sono test d'integrazione.
    needs_integration_tests: bool,
}

/// Vero se lo strumento di Claude Code esegue un comando di shell: `Bash` o, su Windows,
/// `PowerShell`.
fn is_shell_tool(tool: &str) -> bool {
    matches!(tool, "Bash" | "PowerShell")
}

// ---------- lettura dei comandi di shell ----------

/// Operatore fra un comando e il successivo. `Seq` è `;` o un a capo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Sep {
    And,
    Or,
    Seq,
    Pipe,
    Background,
}

/// Un comando semplice: parole senza virgolette e operatore che lo segue.
#[derive(Debug, Default)]
struct Segment {
    words: Vec<String>,
    after: Option<Sep>,
}

#[derive(Default)]
struct ShellReader {
    segments: Vec<Segment>,
    words: Vec<String>,
    word: String,
    /// Vero se la parola in corso esiste, anche se vuota (`""`).
    open: bool,
}

impl ShellReader {
    fn push(&mut self, c: char) {
        self.word.push(c);
        self.open = true;
    }

    fn end_word(&mut self) {
        if std::mem::take(&mut self.open) {
            self.words.push(std::mem::take(&mut self.word));
        }
    }

    fn end_segment(&mut self, sep: Sep) {
        self.end_word();
        if !self.words.is_empty() {
            self.segments.push(Segment { words: std::mem::take(&mut self.words), after: Some(sep) });
        } else if sep != Sep::Seq {
            // `)` seguito da un operatore, o a capo prima di un operatore: vale l'operatore.
            if let Some(last) = self.segments.last_mut() {
                last.after = Some(sep);
            }
        }
    }

    fn finish(mut self) -> Vec<Segment> {
        self.end_word();
        if !self.words.is_empty() {
            self.segments.push(Segment { words: self.words, after: None });
        }
        self.segments
    }
}

/// Legge un comando di `Bash` o, con `powershell`, di `PowerShell`: separa i comandi semplici
/// tenendo conto di virgolette, escape, commenti, heredoc e redirezioni. Il testo fra virgolette
/// o in un heredoc non diventa mai un comando.
fn shell_segments(command: &str, powershell: bool) -> Vec<Segment> {
    let chars: Vec<char> = command.chars().collect();
    let at = |i: usize| chars.get(i).copied();
    let escape = if powershell { '`' } else { '\\' };
    let mut r = ShellReader::default();
    let mut heredocs: Vec<String> = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        i += 1;
        // Escape. In Bash `\` davanti a un carattere qualsiasi resta com'è: sono percorsi Windows.
        if c == escape {
            match at(i) {
                Some('\r' | '\n') => {
                    i += if at(i) == Some('\r') && at(i + 1) == Some('\n') { 2 } else { 1 };
                    continue;
                }
                Some(n) if powershell || matches!(n, '"' | '\'' | '\\' | ';' | '&' | '|' | ' ' | '#') => {
                    r.push(n);
                    i += 1;
                    continue;
                }
                _ => {}
            }
        }
        match c {
            // Here-string di PowerShell: il corpo è testo.
            '@' if powershell && matches!(at(i), Some('"' | '\'')) && matches!(at(i + 1), Some('\r' | '\n')) => {
                let q = chars[i];
                i += 1;
                while i < chars.len() && !(chars[i] == '\n' && at(i + 1) == Some(q) && at(i + 2) == Some('@')) {
                    i += 1;
                }
                i += 3;
                r.open = true;
            }
            '"' | '\'' => {
                r.open = true;
                while let Some(n) = at(i) {
                    i += 1;
                    if n == c {
                        break;
                    }
                    if c == '"' && n == escape && at(i).is_some_and(|x| powershell || matches!(x, '"' | '\\' | '$' | '`')) {
                        r.push(chars[i]);
                        i += 1;
                        continue;
                    }
                    r.push(n);
                }
            }
            '#' if !r.open => {
                while i < chars.len() && chars[i] != '\n' {
                    i += 1;
                }
            }
            ' ' | '\t' | '\r' => r.end_word(),
            '\n' => {
                r.end_segment(Sep::Seq);
                for delimiter in heredocs.drain(..) {
                    while i < chars.len() {
                        let end = chars[i..].iter().position(|&x| x == '\n').map_or(chars.len(), |p| i + p);
                        let line: String = chars[i..end].iter().collect();
                        i = end + 1;
                        if line.trim() == delimiter {
                            break;
                        }
                    }
                }
            }
            ';' => r.end_segment(Sep::Seq),
            '|' if at(i) == Some('|') => {
                i += 1;
                r.end_segment(Sep::Or);
            }
            '|' => {
                if at(i) == Some('&') {
                    i += 1;
                }
                r.end_segment(Sep::Pipe);
            }
            '&' if at(i) == Some('&') => {
                i += 1;
                r.end_segment(Sep::And);
            }
            // `2>&1` e `&>file` sono redirezioni; `& programma` è l'operatore di chiamata.
            '&' if r.word.ends_with(['>', '<']) || at(i) == Some('>') => r.push(c),
            '&' if !r.open && r.words.is_empty() => {}
            '&' => r.end_segment(Sep::Background),
            '<' if !powershell && at(i) == Some('<') && at(i + 1) != Some('<') && !r.word.ends_with('<') => {
                r.end_word();
                i += 1;
                if at(i) == Some('-') {
                    i += 1;
                }
                while matches!(at(i), Some(' ' | '\t')) {
                    i += 1;
                }
                let mut delimiter = String::new();
                while let Some(n) = at(i).filter(|n| !n.is_whitespace() && !matches!(n, ';' | '&' | '|' | '<' | '>' | ')')) {
                    if !matches!(n, '"' | '\'' | '\\') {
                        delimiter.push(n);
                    }
                    i += 1;
                }
                if !delimiter.is_empty() {
                    heredocs.push(delimiter);
                }
            }
            '>' | '<' => {
                if !r.word.chars().all(|x| x.is_ascii_digit() || matches!(x, '>' | '<' | '&')) {
                    r.end_word();
                }
                r.push(c);
            }
            // Raggruppamenti: `(cargo test)`, `{ cargo test }`.
            '(' | '{' if !r.open => {}
            ')' | '}' => r.end_word(),
            _ => r.push(c),
        }
    }
    r.finish()
}

/// Parole del comando senza i prefissi che non ne cambiano l'esito: `VAR=x`, `env`, `time`,
/// `nice`, `timeout N`.
fn command_words(words: &[String]) -> &[String] {
    let mut rest = words;
    while let Some(first) = rest.first() {
        if is_env_assignment(first) || matches!(first.as_str(), "env" | "time" | "nice") {
            rest = &rest[1..];
        } else if first == "timeout" {
            rest = &rest[1..];
            while rest.first().is_some_and(|w| w.starts_with('-')) {
                rest = &rest[1..];
            }
            rest = rest.get(1..).unwrap_or_default();
        } else {
            break;
        }
    }
    rest
}

fn is_cargo_token(tok: &str) -> bool {
    let name = tok.rsplit(['/', '\\']).next().unwrap_or(tok).to_ascii_lowercase();
    name == "cargo" || name == "cargo.exe"
}

fn is_env_assignment(tok: &str) -> bool {
    let Some((name, _)) = tok.split_once('=') else { return false };
    !name.is_empty() && !tok.starts_with('-') && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// I comandi `cargo build`/`run`/`test` (anche con gli alias `b`, `r`, `t`) che possono
/// scrivere l'eseguibile. Non `check` né `clippy`, e non `cargo test` limitato a libreria, bin,
/// esempi o doctest: compila solo in `deps/`.
fn parse_cargo_builds(command: &str, powershell: bool) -> Vec<BuildCommand> {
    shell_segments(command, powershell).iter().filter_map(|seg| parse_cargo_segment(&seg.words)).collect()
}

fn parse_cargo_segment(words: &[String]) -> Option<BuildCommand> {
    let mut tokens = command_words(words).iter();
    if !tokens.next().is_some_and(|t| is_cargo_token(t)) {
        return None;
    }
    let sub = loop {
        let t = tokens.next()?;
        if t.starts_with('-') || t.starts_with('+') {
            if matches!(t.as_str(), "--color" | "--config" | "-Z") {
                tokens.next();
            }
            continue;
        }
        break t.as_str();
    };
    let test = match sub {
        "build" | "b" | "run" | "r" => false,
        "test" | "t" => true,
        _ => return None,
    };
    let mut b = BuildCommand {
        release: false,
        manifest_path: None,
        target_dir: None,
        bin: None,
        needs_integration_tests: test,
    };
    // Selezione dei target di `cargo test`.
    let (mut narrowed, mut integration) = (false, false);
    while let Some(a) = tokens.next() {
        match a.as_str() {
            // Il resto è del programma o dei test.
            "--" => break,
            "--release" | "-r" => b.release = true,
            "--manifest-path" => b.manifest_path = tokens.next().map(PathBuf::from),
            "--target-dir" => b.target_dir = tokens.next().map(PathBuf::from),
            "--bin" => {
                narrowed = true;
                b.bin = tokens.next().cloned();
            }
            "--lib" | "--bins" | "--examples" | "--doc" => narrowed = true,
            "--example" => {
                narrowed = true;
                tokens.next();
            }
            "--tests" | "--all-targets" => integration = true,
            "--test" => {
                integration = true;
                tokens.next();
            }
            "--profile" => {
                if tokens.next().map(String::as_str) == Some("release") {
                    b.release = true;
                }
            }
            s if s.starts_with("--manifest-path=") => b.manifest_path = Some(PathBuf::from(&s["--manifest-path=".len()..])),
            s if s.starts_with("--target-dir=") => b.target_dir = Some(PathBuf::from(&s["--target-dir=".len()..])),
            s if s.starts_with("--bin=") => {
                narrowed = true;
                b.bin = Some(s["--bin=".len()..].to_string());
            }
            s if s.starts_with("--example=") => narrowed = true,
            s if s.starts_with("--test=") => integration = true,
            s if s.starts_with("--profile=") => b.release = &s["--profile=".len()..] == "release",
            _ => {}
        }
    }
    if test && narrowed && !integration {
        return None;
    }
    Some(b)
}

/// Vero se il pacchetto ha test d'integrazione: cargo, per eseguirli, ricostruisce i bin.
fn has_integration_tests(manifest: &Path) -> bool {
    let Ok(text) = std::fs::read_to_string(manifest) else { return false };
    let lines = || text.lines().map(|l| l.split('#').next().unwrap_or_default().replace(' ', ""));
    if lines().any(|l| l == "[[test]]") {
        return true;
    }
    if lines().any(|l| l == "autotests=false") {
        return false;
    }
    let Some(entries) = manifest.parent().and_then(|d| std::fs::read_dir(d.join("tests")).ok()) else { return false };
    entries.flatten().map(|e| e.path()).any(|p| {
        (p.is_file() && p.extension().is_some_and(|x| x == "rs")) || p.join("main.rs").is_file()
    })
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

fn build_manifest(build: &BuildCommand, cwd: &Path) -> Option<PathBuf> {
    Some(match &build.manifest_path {
        Some(p) if p.is_absolute() => p.clone(),
        Some(p) => cwd.join(p),
        None => find_manifest_dir(cwd)?.join("Cargo.toml"),
    })
}

/// Eseguibile di destinazione di una build Rust: `<target>/<profilo>/<nome><suffisso>`.
fn resolve_product(build: &BuildCommand, cwd: &Path, env_target: Option<&str>) -> Option<PathBuf> {
    let manifest = build_manifest(build, cwd)?;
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

/// Testo di avviso se il comando di shell (`Bash` o `PowerShell`) è una build Rust e
/// l'eseguibile di destinazione è aperto. `None` se non c'è nulla da segnalare.
pub fn build_context(v: &Value) -> Option<String> {
    let env_target = std::env::var("CARGO_TARGET_DIR").ok();
    build_context_with(v, env_target.as_deref(), &os::is_file_locked)
}

/// Logica di [`build_context`] con `CARGO_TARGET_DIR` e il controllo del lock iniettabili
/// (nei test l'ambiente si fissa e non serve aprire un file di sistema senza condivisione).
fn build_context_with(v: &Value, env_target: Option<&str>, locked: &dyn Fn(&Path) -> bool) -> Option<String> {
    let command = v["tool_input"]["command"].as_str()?;
    let builds = parse_cargo_builds(command, v["tool_name"].as_str() == Some("PowerShell"));
    let cwd = v["cwd"]
        .as_str()
        .map(PathBuf::from)
        .filter(|p| !p.as_os_str().is_empty())
        .or_else(|| std::env::current_dir().ok())?;
    let exe = builds.iter().find_map(|build| {
        if build.needs_integration_tests && !build_manifest(build, &cwd).is_some_and(|m| has_integration_tests(&m)) {
            return None;
        }
        resolve_product(build, &cwd, env_target).filter(|exe| locked(exe))
    })?;
    Some(format!(
        "L'eseguibile {} è aperto (in esecuzione): la build fallirà con «Accesso negato» (os error 5). Chiudilo prima di compilare.",
        exe.display()
    ))
}

// ---------- collegamento in settings.json ----------

fn is_hook_command(cmd: &str) -> bool {
    let c = cmd.trim().to_ascii_lowercase();
    c.contains("spritzer") && c.split_whitespace().nth_back(0) == Some(SUBCOMMAND)
}

/// Vero se un gruppo `{matcher, hooks: [...]}` di un evento contiene il bridge.
fn has_bridge(groups: &Value, matcher: Option<&str>) -> bool {
    integrations::hook_group_matches(groups, matcher, &is_hook_command)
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
        assert_eq!(
            sig(r#"{"hook_event_name":"UserPromptSubmit","prompt":" /clear "}"#),
            Some(Signal::Clear)
        );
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
        // Avviso della verifica, tolta: un hook di una versione precedente non rompe la finestra.
        assert_eq!(decode(b"3 verify-failed"), None);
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
        assert_eq!(v["hooks"]["PreToolUse"][0]["matcher"], integrations::PRETOOLUSE_TOOLS);
        let matcher = v["hooks"]["PreToolUse"][0]["matcher"].as_str().unwrap();
        for tool in ["Bash", "PowerShell", "AskUserQuestion", "ExitPlanMode"] {
            assert!(matcher.split('|').any(|t| t == tool), "{tool} in {matcher}");
        }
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
    fn shell_tool_recognition_includes_powershell() {
        assert!(is_shell_tool("Bash"));
        assert!(is_shell_tool("PowerShell"));
        assert!(!is_shell_tool("Edit"));
        assert!(!is_shell_tool("Write"));
        assert!(!is_shell_tool(""));
    }

    fn parse_cargo_build(command: &str) -> Option<BuildCommand> {
        parse_cargo_builds(command, false).into_iter().next()
    }

    #[test]
    fn cargo_aliases_and_test_selection() {
        for cmd in ["cargo b", "cargo r", "cargo +nightly b --release", "cargo --color never r"] {
            assert!(parse_cargo_build(cmd).is_some_and(|b| !b.needs_integration_tests), "{cmd}");
        }
        for cmd in ["cargo test", "cargo t", "cargo test sql:: -- --lib", "cargo test --test cli", "cargo test --lib --tests"] {
            assert!(parse_cargo_build(cmd).is_some_and(|b| b.needs_integration_tests), "{cmd}");
        }
        for cmd in [
            "cargo c",
            "cargo check",
            "cargo clippy",
            "cargo test --lib",
            "cargo t --bins",
            "cargo test --bin spritzer",
            "cargo test --doc",
            "cargo test --example demo",
            "echo \"cargo b\"",
        ] {
            assert!(parse_cargo_build(cmd).is_none(), "{cmd}");
        }
        // Gli argomenti dopo `--` non sono di cargo.
        assert!(parse_cargo_build("cargo run -- --release").is_some_and(|b| !b.release));
        // Un `cargo test` senza effetti non nasconde la build che segue.
        assert_eq!(parse_cargo_builds("cargo test && cargo build", false).len(), 2);
    }

    #[test]
    fn build_context_for_aliases_and_tests() {
        let d = tmp_dir("build-alias");
        std::fs::write(d.join("Cargo.toml"), "[package]\nname = \"app\"\n").unwrap();
        let exe = d.join("target").join("debug").join(format!("app{}", std::env::consts::EXE_SUFFIX));
        let locked = |p: &Path| p == exe;
        let warns = |cmd: &str| {
            let v = json!({ "tool_name": "Bash", "cwd": d, "tool_input": { "command": cmd } });
            build_context_with(&v, None, &locked).is_some()
        };
        assert!(warns("cargo b"));
        assert!(warns("cargo r"));
        // Solo test unitari: `target/debug/app` non viene riscritto.
        assert!(!warns("cargo test"));
        assert!(warns("cargo test && cargo build"));
        std::fs::create_dir_all(d.join("tests")).unwrap();
        std::fs::write(d.join("tests").join("prova.sql"), "").unwrap();
        assert!(!warns("cargo test"));
        std::fs::write(d.join("tests").join("cli.rs"), "").unwrap();
        assert!(warns("cargo test"));
        assert!(warns("cargo t"));
        assert!(!warns("cargo test --lib"));
        // Il profilo release non tocca l'eseguibile debug aperto.
        for cmd in ["cargo b --release", "cargo test --release", "cargo check", "cargo c", "cargo clippy"] {
            assert!(!warns(cmd), "{cmd}");
        }
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn cargo_build_command_detection() {
        assert!(parse_cargo_build("cargo build").is_some());
        assert!(parse_cargo_build("cargo run").is_some());
        assert!(parse_cargo_build("cd sub && cargo +nightly build --release").is_some_and(|b| b.release));
        assert!(parse_cargo_build("FOO=1 cargo build -r --bin other").is_some_and(|b| b.release && b.bin.as_deref() == Some("other")));
        assert!(parse_cargo_build("cargo build --manifest-path \"a b/Cargo.toml\" --target-dir out").is_some());
        assert!(parse_cargo_build("cargo check").is_none());
        assert!(parse_cargo_build("cargo test --lib").is_none());
        assert!(parse_cargo_build("cargo clippy --all-targets").is_none());
        assert!(parse_cargo_build("echo cargo build").is_none());
        assert!(parse_cargo_build("cargo --version").is_none());
        // Comandi PowerShell: chiamata con &, virgolette e assegnazione $env.
        assert!(parse_cargo_build("& 'C:\\tools\\cargo.exe' build").is_some());
        assert!(parse_cargo_build("$env:RUSTFLAGS='-D warnings'; cargo.exe run --release")
            .is_some_and(|b| b.release));
        assert!(parse_cargo_build("Get-ChildItem; cargo check").is_none());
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
        // Lo stesso avviso vale per i comandi lanciati con lo strumento PowerShell.
        let v_ps = json!({
            "hook_event_name": "PreToolUse",
            "tool_name": "PowerShell",
            "cwd": d,
            "tool_input": { "command": "cargo build --release --bin other" }
        });
        assert!(build_context_with(&v_ps, None, &all).is_some());
        let v_ps_check = json!({
            "hook_event_name": "PreToolUse",
            "tool_name": "PowerShell",
            "cwd": d,
            "tool_input": { "command": "cargo check" }
        });
        assert_eq!(build_context_with(&v_ps_check, None, &all), None);
        let out: Value = serde_json::from_str(&context_output("PreToolUse", &msg)).unwrap();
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
    fn prompt_context_extracts_summaries_without_content() {
        let cmds = json!([
            { "pane": 3, "command": "cargo test sql::", "exit": 101, "lines": 57 },
            { "pane": 1, "command": "git status", "exit": 0, "lines": 2 }
        ]);
        let reply = json!({
            "content": [{ "type": "text", "text": cmds.to_string() }],
            "isError": false
        });
        let summaries = parse_commands(&reply);
        assert_eq!(summaries.len(), 2);
        assert_eq!(summaries[0].pane, 3);
        assert_eq!(summaries[0].exit, Some(101));
        assert_eq!(summaries[0].lines, 57);

        let ctx = format_context(&summaries);
        let out = context_output("UserPromptSubmit", &ctx);
        let v: Value = serde_json::from_str(&out).unwrap();
        assert_eq!(v["hookSpecificOutput"]["hookEventName"], "UserPromptSubmit");
        assert_eq!(
            v["hookSpecificOutput"]["additionalContext"].as_str().unwrap(),
            "pane 3: cargo test sql:: (uscita 101, 57 righe)\npane 1: git status (uscita 0, 2 righe)"
        );
        assert!(!ctx.contains("running 0 tests"));
        // Risposta d'errore o non JSON: nessun comando.
        assert!(parse_commands(&json!({ "content": [{ "type": "text", "text": "errore" }], "isError": true })).is_empty());
        assert!(parse_commands(&json!({ "content": [{ "type": "text", "text": "non json" }] })).is_empty());
        assert!(parse_commands(&Value::Null).is_empty());
    }

    #[test]
    fn old_link_without_new_matcher_is_not_linked_and_relink_updates_it() {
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
        assert_eq!(pre[0]["matcher"], integrations::PRETOOLUSE_TOOLS);
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn link_of_previous_versions_stays_linked() {
        let d = tmp_dir("relink-edit");
        let p = d.join("settings.json");
        link(&p, "C:/spritzer.exe hook").unwrap();
        for old in ["AskUserQuestion|ExitPlanMode|Edit|Write|MultiEdit|NotebookEdit|Bash|PowerShell", "AskUserQuestion|ExitPlanMode|Edit|Write|Bash|PowerShell"] {
            let mut v: Value = serde_json::from_str(&std::fs::read_to_string(&p).unwrap()).unwrap();
            v["hooks"]["PreToolUse"][0]["matcher"] = json!(old);
            std::fs::write(&p, v.to_string()).unwrap();
            assert_eq!(link_state(&p), LinkState::Linked, "{old}");
        }
        // Ricollegando, l'hook non parte più a ogni modifica di file.
        link(&p, "C:/spritzer.exe hook").unwrap();
        let v: Value = serde_json::from_str(&std::fs::read_to_string(&p).unwrap()).unwrap();
        assert_eq!(v["hooks"]["PreToolUse"].as_array().unwrap().len(), 1);
        assert_eq!(v["hooks"]["PreToolUse"][0]["matcher"], integrations::PRETOOLUSE_TOOLS);
        let _ = std::fs::remove_dir_all(d);
    }

    /// Gli agenti aperti con la configurazione di prima chiamano ancora l'hook per `Edit`, `Write` e
    /// `Stop`: niente blocchi, niente rifiuti, niente testo; gli stati restano quelli.
    #[test]
    fn events_of_previous_configurations_are_silent_and_keep_the_states() {
        let build = |_: &Value| Some("build".to_string());
        let terminals = || Some("comandi".to_string());
        let event = |name: &str, tool: &str| {
            json!({ "hook_event_name": name, "session_id": "S", "cwd": "C:\\proj", "tool_name": tool,
                    "tool_input": { "file_path": "C:\\fuori\\a.rs" }, "stop_hook_active": true })
        };
        for (name, tool, state) in [
            ("PreToolUse", "Edit", None),
            ("PreToolUse", "Write", None),
            ("PreToolUse", "MultiEdit", None),
            ("PreToolUse", "NotebookEdit", None),
            ("PostToolUse", "Edit", None),
            ("Stop", "", Some(Signal::Done)),
            ("SessionEnd", "", Some(Signal::Clear)),
            ("EventoSconosciuto", "Bash", None),
            ("", "", None),
        ] {
            let v = event(name, tool);
            assert_eq!(added_context(name, &v, build, terminals), None, "{name} {tool}");
            assert_eq!(signal(name, &v), state, "{name} {tool}");
        }
        let shell = event("PreToolUse", "PowerShell");
        assert_eq!(added_context("PreToolUse", &shell, build, terminals).as_deref(), Some("build"));
        assert_eq!(added_context("UserPromptSubmit", &Value::Null, build, terminals).as_deref(), Some("comandi"));
        assert_eq!(added_context("UserPromptSubmit", &Value::Null, build, || Some(String::new())), None);
    }

    #[test]
    fn clear_command_alone() {
        assert!(is_clear_command(" /CLEAR "));
        assert!(!is_clear_command("non /clear"));
        assert!(!is_clear_command("/clear altro"));
    }
}
