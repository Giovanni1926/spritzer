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
//!
//! Controlli della finestra per sessione (#159): la finestra scrive
//! `%LOCALAPPDATA%\spritzer\controls\<session_id>.json` quando manda un prompt; l'hook lo legge
//! e risponde con il JSON di Claude Code. Campi: `session_id`, `window` (controlli registrati da
//! un prompt mandato dalla finestra: solo questi possono bloccare o rifiutare), `verify` (comando
//! da verificare allo `Stop`), `scope` (file consentiti per Edit/Write) e `context` (voci
//! `{event, tool, text}`, testo o mappa evento→testo). Senza file, con il file di un'altra
//! sessione o con un file rovinato l'hook fa come prima (nessuno stdout, codice 0); l'errore del
//! file rovinato va in `%LOCALAPPDATA%\spritzer\hook.log`. Il transcript si legge dalla coda
//! (ultimi 4 MB) per restare sotto il timeout di 10 s.

use crate::boundary::cli::mcp;
use crate::boundary::cli::statusline::{backup, claude_settings_path, exe_command, read_settings, write_settings, LinkState};
use crate::entity::integrations::{self, HOOK_EVENTS, QUESTION_TOOLS};
use crate::entity::prompt::glossary::is_clear_command;
use crate::entity::prompt_glossary::{Glossary, context_text, match_prompt};
use crate::entity::term::commands::{CommandSummary, format_context};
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

/// Avviso dell'hook alla finestra che non cambia lo stato dell'agente.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Notice {
    /// Dopo otto blocchi dello `Stop` la verifica si e' lasciata perdere (#160).
    VerifyFailed,
}

impl Notice {
    pub fn as_str(self) -> &'static str {
        match self {
            Notice::VerifyFailed => "verify-failed",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "verify-failed" => Some(Notice::VerifyFailed),
            _ => None,
        }
    }
}

/// Messaggio da `spritzer.exe hook` alla finestra.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Incoming {
    State(Signal),
    Notice(Notice),
}

/// Testo del messaggio verso la finestra: `<pane> <stato>`.
pub fn encode(pane: u32, sig: Signal) -> String {
    format!("{pane} {}", sig.as_str())
}

/// Testo dell'avviso verso la finestra: `<pane> <avviso>`.
pub fn encode_notice(pane: u32, notice: Notice) -> String {
    format!("{pane} {}", notice.as_str())
}

pub fn decode(data: &[u8]) -> Option<(u32, Incoming)> {
    let s = std::str::from_utf8(data).ok()?;
    let (pane, kind) = s.trim().split_once(' ')?;
    let pane = pane.parse().ok()?;
    if let Some(notice) = Notice::parse(kind) {
        return Some((pane, Incoming::Notice(notice)));
    }
    Some((pane, Incoming::State(Signal::parse(kind)?)))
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
    if event == "PreToolUse" && is_shell_tool(v["tool_name"].as_str().unwrap_or_default()) {
        let build = build_context(&v);
        if let Some(mut out) = respond(event, &v) {
            if let Some(context) = build {
                if let Ok(mut parsed) = serde_json::from_str::<Value>(&out) {
                    let existing = parsed["hookSpecificOutput"]["additionalContext"]
                        .as_str()
                        .unwrap_or_default()
                        .to_string();
                    let joined = if existing.is_empty() {
                        context
                    } else {
                        format!("{context}\n\n{existing}")
                    };
                    parsed["hookSpecificOutput"]["additionalContext"] = json!(joined);
                    if parsed["hookSpecificOutput"]["hookEventName"].is_null() {
                        parsed["hookSpecificOutput"]["hookEventName"] = json!("PreToolUse");
                    }
                    out = parsed.to_string();
                }
            }
            println!("{out}");
        } else if let Some(context) = build {
            println!("{}", build_context_output(&context));
        }
        return;
    }
    let env = |k| std::env::var(k).ok().and_then(|s| s.trim().parse::<u64>().ok());
    let mut extra = if event == "UserPromptSubmit" {
        env(ENV_PANE).and_then(|pane| terminal_context(pane as u32))
    } else {
        None
    };
    // Indice momentaneo dei termini (#172): se il prompt cita termini confermati della
    // sessione, l'hook aggiunge termine e destinazione come `additionalContext`, insieme
    // all'eventuale contesto dei comandi dei terminali (#163) e a quello della finestra (#159).
    if event == "UserPromptSubmit" {
        if let Some(glossary) = prompt_context(&v) {
            extra = Some(match extra {
                Some(prev) => format!("{glossary}\n\n{prev}"),
                None => glossary,
            });
        }
    }
    if event == "SessionEnd" {
        if let Some(dir) = glossary_dir() {
            clear_glossary_in(&dir, &v);
        }
    }
    let (response, verify_failed) = respond_with_notice(event, &v);
    if let Some(out) = response_with_context(event, response, extra) {
        println!("{out}");
    }
    if event == "SessionEnd" {
        if let Some(dir) = controls_dir() {
            clear_controls_in(&dir, &v);
        }
    }
    if let (Some(hwnd), Some(pane)) = (env(ENV_HWND), env(ENV_PANE)) {
        if verify_failed {
            send_notice(hwnd as isize, pane as u32, Notice::VerifyFailed);
        }
        if let Some(sig) = signal(event, &v) {
            send(hwnd as isize, pane as u32, sig);
        }
    }
}

/// Contesto sui comandi finiti nei terminali del workspace dall'ultimo turno, come testo da
/// unire all'`additionalContext` della risposta.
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

/// Unisce il nostro `additionalContext` (testo, una riga per comando) con la risposta di
/// `respond`/build, che può già avere il suo `additionalContext` o un altro campo (es. `decision`).
/// Se non c'è né risposta né contesto non stampa nulla.
fn response_with_context(event: &str, response: Option<String>, extra: Option<String>) -> Option<String> {
    let extra = extra.filter(|s| !s.is_empty());
    match (response, extra) {
        (None, None) => None,
        (Some(out), None) => Some(out),
        (None, Some(extra)) => Some(
            json!({
                "hookSpecificOutput": {
                    "hookEventName": event,
                    "additionalContext": extra,
                }
            })
            .to_string(),
        ),
        (Some(out), Some(extra)) => {
            if let Ok(mut parsed) = serde_json::from_str::<Value>(&out) {
                if let Some(hook) = parsed.get_mut("hookSpecificOutput").and_then(Value::as_object_mut) {
                    let existing = hook
                        .get("additionalContext")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string();
                    let joined = if existing.is_empty() { extra } else { format!("{extra}\n\n{existing}") };
                    hook.insert("additionalContext".to_string(), json!(joined));
                    if !hook.contains_key("hookEventName") {
                        hook.insert("hookEventName".to_string(), json!(event));
                    }
                    return Some(parsed.to_string());
                }
            }
            Some(out)
        }
    }
}

fn send(window: isize, pane: u32, sig: Signal) -> bool {
    os::send_to_window(window, encode(pane, sig).as_bytes())
}

fn send_notice(window: isize, pane: u32, notice: Notice) -> bool {
    os::send_to_window(window, encode_notice(pane, notice).as_bytes())
}

// ---------- indice dei termini (#172) ----------

/// `%LOCALAPPDATA%\spritzer\glossary`: un JSON per sessione di Claude Code. Lo scrive
/// `prompt_terms_glue.rs` (#171, #172) e lo legge l'hook `UserPromptSubmit`.
pub fn glossary_dir() -> Option<PathBuf> {
    let base = std::env::var_os("LOCALAPPDATA").filter(|v| !v.is_empty())?;
    Some(PathBuf::from(base).join("spritzer").join("glossary"))
}

/// File dell'indice per `session_id` (stessa pulizia dei nomi della statusLine).
pub fn glossary_file(dir: &Path, session_id: &str) -> PathBuf {
    crate::boundary::cli::statusline::session_file(dir, session_id)
}

/// Scrive atomicamente (se `Some`) o rimuove (se `None`) il file dell'indice di `session_id`.
pub fn sync_glossary_file(dir: &Path, session_id: &str, json: Option<&str>) -> std::io::Result<()> {
    let session = session_id.trim();
    if session.is_empty() {
        return Ok(());
    }
    let path = glossary_file(dir, session);
    match json {
        Some(text) => crate::boundary::cli::statusline::write_atomic(&path, text.as_bytes()),
        None => match std::fs::remove_file(&path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e),
        },
    }
}

/// Rimuove il file dell'indice della sessione in `dir` quando la sessione termina (`SessionEnd`).
pub fn clear_glossary_in(dir: &Path, v: &Value) {
    let Some(session) = v["session_id"].as_str().map(str::trim).filter(|s| !s.is_empty()) else {
        return;
    };
    let _ = sync_glossary_file(dir, session, None);
}

/// Testo `additionalContext` per un prompt dato il contenuto del file dell'indice.
pub fn context_from_glossary(text: &str, prompt: &str) -> Option<String> {
    let glossary = Glossary::from_json(text)?;
    let matches = match_prompt(prompt, &glossary);
    context_text(&matches)
}

/// Contesto per un evento `UserPromptSubmit` leggendo l'indice in `dir`. File assente o
/// illeggibile: nessun contesto. Il comando `/clear` svuota l'indice della sessione anche dal
/// file dell'hook e non restituisce contesto.
pub fn prompt_context_in(dir: &Path, v: &Value) -> Option<String> {
    let prompt = v["prompt"].as_str()?;
    let session = v["session_id"].as_str()?.trim();
    if session.is_empty() {
        return None;
    }
    if is_clear_command(prompt) {
        let _ = sync_glossary_file(dir, session, None);
        return None;
    }
    let path = glossary_file(dir, session);
    let text = std::fs::read_to_string(path).ok()?;
    context_from_glossary(&text, prompt)
}

/// Contesto per un evento `UserPromptSubmit`: legge l'indice della sessione indicata da
/// `session_id` nel JSON dell'hook. File assente o illeggibile: nessun contesto.
pub fn prompt_context(v: &Value) -> Option<String> {
    prompt_context_in(&glossary_dir()?, v)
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

/// Un comando semplice: parole senza virgolette e operatori che lo precedono e lo seguono.
#[derive(Debug, Default)]
struct Segment {
    words: Vec<String>,
    before: Option<Sep>,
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
            let before = self.segments.last().and_then(|s| s.after);
            self.segments.push(Segment { words: std::mem::take(&mut self.words), before, after: Some(sep) });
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
            let before = self.segments.last().and_then(|s| s.after);
            self.segments.push(Segment { words: self.words, before, after: None });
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

fn build_context_output(context: &str) -> String {
    json!({
        "hookSpecificOutput": {
            "hookEventName": "PreToolUse",
            "additionalContext": context
        }
    })
    .to_string()
}

// ---------- controlli della finestra per sessione ----------

/// Quanti byte dalla coda del transcript si leggono al massimo: l'hook ha un timeout di 10 s e
/// i transcript possono essere decine di MB.
const TRANSCRIPT_TAIL: u64 = 4 << 20;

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

/// Dopo tanti blocchi consecutivi dello `Stop` la verifica si lascia perdere e lo `Stop` passa.
pub const MAX_STOP_BLOCKS: u32 = 8;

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

/// Contenuto del file dei controlli di una sessione.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PromptControls {
    pub session_id: String,
    /// Registrati da un prompt mandato dalla finestra: solo questi possono bloccare o rifiutare.
    pub window: bool,
    /// Primo `UserPromptSubmit` della finestra ancora atteso (`Some(true)` all'invio dalla
    /// finestra, `Some(false)` dopo il `UserPromptSubmit` del turno): permette di distinguere
    /// un prompt successivo scritto direttamente nel pane anche se il turno precedente è stato
    /// interrotto prima dello `Stop`.
    pub pending: Option<bool>,
    /// Comando di verifica dichiarato nel prompt (da controllare allo `Stop`).
    pub verify: Option<String>,
    /// File consentiti per `Edit`/`Write` (perimetro dichiarato nel prompt).
    pub scope: Vec<String>,
    /// Contesto da aggiungere agli eventi (al massimo `additionalContext` se non `window`).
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
        let pending = obj.get("pending").and_then(Value::as_bool);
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
        Ok(Self { session_id, window, pending, verify, scope, context })
    }
}

fn remove_if_exists(path: &Path) -> std::io::Result<()> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
    }
}

fn read_controls_object(path: &Path, session: &str) -> Option<serde_json::Map<String, Value>> {
    let text = std::fs::read_to_string(path).ok()?;
    let Value::Object(obj) = serde_json::from_str::<Value>(&text).ok()? else {
        return None;
    };
    let file_session = obj
        .get("session_id")
        .or_else(|| obj.get("session"))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim();
    if file_session.is_empty() || file_session == session {
        Some(obj)
    } else {
        None
    }
}

/// Cosa fare del campo `verify` del file dei controlli quando la finestra invia un prompt.
#[derive(Clone, Copy)]
enum VerifyUpdate<'a> {
    /// Lascia com'è (usato dal solo perimetro, #161).
    Preserve,
    /// Imposta il comando declarato oppure lo azzera se il prompt non ne dichiara uno (#160).
    Set(Option<&'a str>),
}

fn sync_controls_fields(
    dir: &Path,
    session_id: &str,
    scope: &[String],
    verify: VerifyUpdate<'_>,
) -> std::io::Result<()> {
    let session = session_id.trim();
    if session.is_empty() {
        return Ok(());
    }
    let path = controls_file(dir, session);
    let mut obj = read_controls_object(&path, session).unwrap_or_default();
    for alias in ["session", "from_window", "origin", "perimeter"] {
        obj.remove(alias);
    }
    obj.insert("session_id".into(), json!(session));
    obj.insert("window".into(), json!(true));
    obj.insert("pending".into(), json!(true));
    obj.insert("scope".into(), json!(scope));
    if let VerifyUpdate::Set(command) = verify {
        for k in ["verify", "verification", "verify_command"] {
            obj.remove(k);
        }
        if let Some(cmd) = command.map(str::trim).filter(|s| !s.is_empty()) {
            obj.insert("verify".into(), json!(cmd));
        }
    }
    let body = serde_json::to_string(&Value::Object(obj)).map_err(std::io::Error::other)?;
    crate::boundary::cli::statusline::write_atomic(&path, body.as_bytes())
}

/// Scrive atomicamente il perimetro dichiarato dalla finestra per `session_id`, preservando gli
/// eventuali altri campi del file (es. `verify` o `context`) e azzerando `scope` quando è vuoto.
pub fn sync_controls_scope(dir: &Path, session_id: &str, scope: &[String]) -> std::io::Result<()> {
    sync_controls_fields(dir, session_id, scope, VerifyUpdate::Preserve)
}

/// Scrive atomicamente i controlli di un prompt inviato dalla finestra per `session_id`:
/// perimetro e comando di verifica (`verify`), azzerando la verifica quando il prompt non ne
/// dichiara una e preservando gli altri campi (es. `context`).
pub fn sync_controls(
    dir: &Path,
    session_id: &str,
    scope: &[String],
    verify: Option<&str>,
) -> std::io::Result<()> {
    sync_controls_fields(dir, session_id, scope, VerifyUpdate::Set(verify))
}

/// Rimuove il file dei controlli e lo stato dello `Stop` di `session_id` in `dir`.
pub fn clear_controls_file(dir: &Path, session_id: &str) -> std::io::Result<()> {
    let session = session_id.trim();
    if session.is_empty() {
        return Ok(());
    }
    remove_if_exists(&controls_file(dir, session))?;
    remove_if_exists(&stop_state_file(dir, session))
}

/// Rimuove i file dei controlli della sessione in `dir` alla fine della sessione (`SessionEnd`).
pub fn clear_controls_in(dir: &Path, v: &Value) {
    let Some(session) = v["session_id"].as_str().map(str::trim).filter(|s| !s.is_empty()) else {
        return;
    };
    let _ = clear_controls_file(dir, session);
}

fn set_controls_pending_false(controls_path: &Path, session: &str, log: &dyn Fn(&str)) {
    let Some(mut obj) = read_controls_object(controls_path, session) else { return };
    obj.insert("pending".into(), json!(false));
    if let Ok(body) = serde_json::to_string(&Value::Object(obj))
        && let Err(e) = crate::boundary::cli::statusline::write_atomic(controls_path, body.as_bytes())
    {
        log(&format!("file dei controlli {}: {e}", controls_path.display()));
    }
}

fn clear_turn_controls(controls_path: &Path, session: &str, log: &dyn Fn(&str)) {
    if let Some(dir) = controls_path.parent() {
        let _ = remove_if_exists(&stop_state_file(dir, session));
    }
    let Some(mut obj) = read_controls_object(controls_path, session) else {
        let _ = remove_if_exists(controls_path);
        return;
    };
    let has_context = serde_json::to_string(&Value::Object(obj.clone()))
        .ok()
        .and_then(|s| PromptControls::parse(&s).ok())
        .is_some_and(|c| !c.context.is_empty());
    if !has_context {
        let _ = remove_if_exists(controls_path);
        return;
    }
    for k in ["from_window", "origin", "perimeter", "verify", "verification", "verify_command"] {
        obj.remove(k);
    }
    obj.insert("session_id".into(), json!(session));
    obj.insert("window".into(), json!(false));
    obj.insert("pending".into(), json!(false));
    obj.insert("scope".into(), json!([]));
    if let Ok(body) = serde_json::to_string(&Value::Object(obj))
        && let Err(e) = crate::boundary::cli::statusline::write_atomic(controls_path, body.as_bytes())
    {
        log(&format!("file dei controlli {}: {e}", controls_path.display()));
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

fn context_matches(e: &ContextEntry, event: &str, tool: &str) -> bool {
    let event_ok = e.event.as_deref().is_none_or(|ev| ev == "*" || ev.eq_ignore_ascii_case(event));
    let tool_ok = match e.tool.as_deref() {
        None => true,
        Some(t) => !tool.is_empty() && t.split('|').any(|x| x.trim().eq_ignore_ascii_case(tool)),
    };
    event_ok && tool_ok
}

fn joined_context(controls: &PromptControls, event: &str, tool: &str) -> String {
    controls
        .context
        .iter()
        .filter(|e| context_matches(e, event, tool))
        .map(|e| e.text.as_str())
        .collect::<Vec<_>>()
        .join("\n")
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

/// Per gli strumenti che modificano un file, il campo di `tool_input` con il suo percorso.
fn edited_path_key(tool: &str) -> Option<&'static str> {
    match tool {
        "Edit" | "Write" | "MultiEdit" => Some("file_path"),
        "NotebookEdit" => Some("notebook_path"),
        _ => None,
    }
}

fn path_in_scope(cwd: &str, path: &str, scope: &[String]) -> bool {
    let file = normalize_path(cwd, path);
    scope.iter().any(|raw| {
        let trimmed = raw.trim().trim_matches('"').trim_matches('\'');
        if !trimmed.is_empty()
            && !trimmed.contains(['/', '\\'])
            && !matches!(trimmed, "." | "..")
            && file.rsplit('/').next().is_some_and(|name| name.eq_ignore_ascii_case(trimmed))
        {
            return true;
        }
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

/// Come è stata eseguita la verifica dentro un comando di shell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Verification {
    /// L'uscita 0 del comando intero garantisce che la verifica è passata.
    Reliable,
    /// L'uscita è quella di una pipe.
    Piped,
    /// `;`, `||`, `&` o un a capo nascondono l'uscita, o la verifica può non essere partita.
    Masked,
}

fn same_word(cmd: &str, verify: &str, program: bool) -> bool {
    let norm = |s: &str| s.replace('\\', "/").to_lowercase();
    let (mut c, mut v) = (norm(cmd), norm(verify));
    if program && !v.contains('/') {
        // `cargo.exe` e il percorso completo di `cargo` sono `cargo`.
        let name = |s: &str| {
            let base = s.rsplit('/').next().unwrap_or(s);
            base.strip_suffix(".exe").unwrap_or(base).to_string()
        };
        (c, v) = (name(&c), name(&v));
    }
    c == v
}

/// Cerca la verifica in posizione di comando (non fra virgolette né fra gli argomenti di un
/// altro programma) e dice se il codice di uscita è affidabile. `None`: non è stata eseguita.
fn verification_in(command: &str, verify: &str, powershell: bool) -> Option<Verification> {
    let wanted = shell_segments(verify, powershell);
    let run = shell_segments(command, powershell);
    if wanted.is_empty() || run.len() < wanted.len() {
        return None;
    }
    let mut found = None;
    for start in 0..=run.len() - wanted.len() {
        let matches = wanted.iter().enumerate().all(|(k, w)| {
            let seg = &run[start + k];
            let words = command_words(&seg.words);
            let expected = command_words(&w.words);
            !expected.is_empty()
                && words.len() >= expected.len()
                && expected.iter().enumerate().all(|(n, e)| same_word(&words[n], e, n == 0))
                && (k + 1 == wanted.len() || seg.after == w.after)
        });
        if !matches {
            continue;
        }
        let end = start + wanted.len() - 1;
        let tail = &run[end..];
        let masked_by = tail.iter().enumerate().find_map(|(k, seg)| {
            let last = k + 1 == tail.len();
            match seg.after {
                Some(Sep::Pipe) => Some(Verification::Piped),
                Some(Sep::Background) => Some(Verification::Masked),
                Some(Sep::Or | Sep::Seq) if !last => Some(Verification::Masked),
                _ => None,
            }
        });
        // Dopo `||` la verifica parte solo se il comando precedente è fallito.
        let outcome = match masked_by {
            Some(m) => m,
            None if run[start].before == Some(Sep::Or) => Verification::Masked,
            None => return Some(Verification::Reliable),
        };
        found = Some(outcome);
    }
    found
}

/// Vero se il risultato di uno strumento di shell dice solo che il comando è andato in background.
fn is_background_result(text: &str) -> bool {
    let first = text.trim_start().lines().next().unwrap_or_default();
    first.starts_with("Command ") && first.contains("background") && first.contains(" ID")
}

#[derive(Default)]
struct Transcript {
    last_edit: Option<usize>,
    commands: Vec<ShellCommand>,
    results: HashMap<String, ShellResult>,
}

struct ShellCommand {
    line: usize,
    id: String,
    command: String,
    powershell: bool,
    background: bool,
}

struct ShellResult {
    ok: bool,
    code: Option<i32>,
    background: bool,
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
                    if edited_path_key(name).is_some() {
                        t.last_edit = Some(idx);
                    }
                    if is_shell_tool(name) {
                        t.commands.push(ShellCommand {
                            line: idx,
                            id: it["id"].as_str().unwrap_or_default().to_string(),
                            command: it["input"]["command"].as_str().unwrap_or_default().to_string(),
                            powershell: name == "PowerShell",
                            background: it["input"]["run_in_background"].as_bool().unwrap_or(false),
                        });
                    }
                }
                Some("tool_result") => {
                    let id = it["tool_use_id"].as_str().unwrap_or_default().to_string();
                    let is_error = it["is_error"].as_bool().unwrap_or(false);
                    let text = content_text(&it["content"]);
                    let code = parse_exit_code(&text);
                    let ok = !is_error && code.is_none_or(|n| n == 0);
                    t.results.insert(id, ShellResult { ok, code, background: is_background_result(&text) });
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
    let attempt = t.commands.iter().rev().filter(|c| c.line >= after).find_map(|c| {
        verification_in(&c.command, verify, c.powershell).map(|outcome| (c, outcome))
    });
    let Some((command, outcome)) = attempt else {
        return Err(format!(
            "La verifica «{verify}» non è stata eseguita dopo l'ultima modifica: eseguila e aspetta che passi prima di fermarti."
        ));
    };
    match outcome {
        Verification::Piped => {
            return Err(format!(
                "La verifica «{verify}» è stata eseguita in una pipe: l'uscita è quella dell'ultimo comando della pipe, non della verifica. Rilancia il comando da solo, senza pipe, e aspetta che passi prima di fermarti."
            ));
        }
        Verification::Masked => {
            return Err(format!(
                "La verifica «{verify}» è stata eseguita insieme ad altri comandi che ne nascondono il codice di uscita (`;`, `||`, `&` o un a capo): rilancia il comando da solo e aspetta che passi prima di fermarti."
            ));
        }
        Verification::Reliable => {}
    }
    let result = t.results.get(&command.id);
    if command.background || result.is_some_and(|r| r.background) {
        return Err(format!(
            "La verifica «{verify}» è stata lanciata in background e non ha un esito: rilancia il comando da solo, in primo piano, e aspetta che passi prima di fermarti."
        ));
    }
    let Some(result) = result else {
        return Err(format!(
            "La verifica «{verify}» non è stata eseguita dopo l'ultima modifica (nessun esito): eseguila e aspetta che passi prima di fermarti."
        ));
    };
    if result.ok {
        Ok(())
    } else if let Some(n) = result.code {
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
    if let Err(e) = crate::boundary::cli::statusline::write_atomic(path, body.as_bytes()) {
        log(&format!("stato Stop {}: {e}", path.display()));
    }
}

/// Risposta per un evento e, se quel `Stop` ha lasciato perdere la verifica dopo il limite di
/// blocchi, il segnale da mandare alla finestra (#160).
fn response_with_notice(
    event: &str,
    v: &Value,
    controls_path: &Path,
    log: &dyn Fn(&str),
) -> (Option<String>, bool) {
    let session = v["session_id"].as_str().unwrap_or_default().trim();
    if session.is_empty() {
        return (None, false);
    }
    if event == "UserPromptSubmit"
        && v["prompt"].as_str().is_some_and(|p| p.trim().eq_ignore_ascii_case("/clear"))
    {
        let _ = remove_if_exists(controls_path);
        if let Some(dir) = controls_path.parent() {
            let _ = remove_if_exists(&stop_state_file(dir, session));
        }
        return (None, false);
    }
    let Some(mut controls) = load_controls(controls_path, session, log) else {
        return (None, false);
    };
    if event == "UserPromptSubmit" {
        match controls.pending {
            Some(true) => {
                controls.pending = Some(false);
                set_controls_pending_false(controls_path, session, log);
            }
            Some(false) => {
                controls.window = false;
                controls.scope.clear();
                controls.verify = None;
                controls.pending = Some(false);
                clear_turn_controls(controls_path, session, log);
            }
            None => {}
        }
    }
    let tool = v["tool_name"].as_str().unwrap_or_default();
    let context = joined_context(&controls, event, tool);
    if event == "Stop" && controls.window {
        if let Some(cmd) = controls.verify.as_deref() {
            let state = controls_path.parent().map(|d| stop_state_file(d, session));
            match verify_stop(v, cmd) {
                Ok(()) => {
                    if let Some(p) = &state {
                        if p.is_file() {
                            let _ = std::fs::remove_file(p);
                        }
                    }
                }
                Err(reason) => {
                    let active = v["stop_hook_active"].as_bool().unwrap_or(false);
                    // Un nuovo ciclo di Stop (senza `stop_hook_active`) parte da zero blocchi.
                    let blocks = if active { state.as_deref().map_or(0, |p| read_blocks(p, session)) } else { 0 };
                    if blocks >= MAX_STOP_BLOCKS {
                        if let Some(p) = &state {
                            let _ = std::fs::remove_file(p);
                        }
                        log(&format!("verifica «{cmd}» non superata dopo {MAX_STOP_BLOCKS} blocchi: lo Stop passa"));
                        return (None, true);
                    } else {
                        if let Some(p) = &state {
                            write_blocks(p, session, blocks + 1, log);
                        }
                        return (Some(json!({ "decision": "block", "reason": reason }).to_string()), false);
                    }
                }
            }
        }
    }
    if event == "Stop" && controls.pending.is_some() {
        clear_turn_controls(controls_path, session, log);
    }
    if event == "PreToolUse" && controls.window && !controls.scope.is_empty() {
        let path = edited_path_key(tool).and_then(|key| v["tool_input"][key].as_str());
        if let Some(path) = path.map(str::trim).filter(|p| !p.is_empty()) {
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
                if !context.is_empty() {
                    out["hookSpecificOutput"]["additionalContext"] = json!(context);
                }
                return (Some(out.to_string()), false);
            }
        }
    }
    if context.is_empty() {
        return (None, false);
    }
    (Some(json!({
        "hookSpecificOutput": {
            "hookEventName": event,
            "additionalContext": context
        }
    }).to_string()), false)
}

#[cfg(test)]
fn response_with(event: &str, v: &Value, controls_path: &Path, log: &dyn Fn(&str)) -> Option<String> {
    response_with_notice(event, v, controls_path, log).0
}

/// Risposta JSON da stampare su stdout per l'evento, se c'è; `None` = nessun output (come oggi).
pub fn respond(event: &str, v: &Value) -> Option<String> {
    respond_with_notice(event, v).0
}

fn respond_with_notice(event: &str, v: &Value) -> (Option<String>, bool) {
    let session = v["session_id"].as_str().unwrap_or_default().trim();
    if session.is_empty() {
        return (None, false);
    }
    let Some(dir) = controls_dir() else { return (None, false) };
    let path = controls_file(&dir, session);
    response_with_notice(event, v, &path, &log_error)
}

// ---------- collegamento in settings.json ----------

fn is_hook_command(cmd: &str) -> bool {
    let c = cmd.trim().to_ascii_lowercase();
    c.contains("spritzer") && c.split_whitespace().nth_back(0) == Some(SUBCOMMAND)
}

/// Gruppi `{matcher, hooks: [...]}` di un evento che contengono il bridge.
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
            assert_eq!(decode(encode(42, s).as_bytes()), Some((42, Incoming::State(s))));
        }
        assert_eq!(
            decode(encode_notice(42, Notice::VerifyFailed).as_bytes()),
            Some((42, Incoming::Notice(Notice::VerifyFailed)))
        );
        assert_eq!(decode(b"x blocked"), None);
        assert_eq!(decode(b"3 nope"), None);
        assert_eq!(decode(b"\xff"), None);
        // Nessuna finestra con quell'handle: invio rifiutato senza errori.
        assert!(!send(0x7fff_fff0, 1, Signal::Done));
        assert!(!send_notice(0x7fff_fff0, 1, Notice::VerifyFailed));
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
        for tool in ["Edit", "Write", "MultiEdit", "NotebookEdit", "Bash", "PowerShell", "AskUserQuestion", "ExitPlanMode"] {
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
    fn glossary_file_sync_and_session_end_cleanup() {
        let d = tmp_dir("glossary-sync");
        let body = r#"{"version":1,"terms":[{"term":"pannello del consumo","destinations":[{"kind":"file","target":"src/boundary/system/usage.rs"}],"count":1,"status":"confirmed"}]}"#;
        sync_glossary_file(&d, "sess-1", Some(body)).unwrap();
        let submit = json!({
            "hook_event_name": "UserPromptSubmit",
            "session_id": "sess-1",
            "prompt": "sistema il pannello del consumo"
        });
        let ctx = prompt_context_in(&d, &submit).expect("contesto presente");
        assert!(ctx.contains("pannello del consumo"));
        assert!(ctx.contains("src/boundary/system/usage.rs"));

        // `/clear` scritto direttamente come prompt non restituisce contesto e svuota il file
        // della sessione.
        let clear_prompt = json!({
            "hook_event_name": "UserPromptSubmit",
            "session_id": "sess-1",
            "prompt": " /clear "
        });
        assert_eq!(prompt_context_in(&d, &clear_prompt), None);
        assert!(!glossary_file(&d, "sess-1").exists());
        assert_eq!(prompt_context_in(&d, &submit), None);

        // Il file riscritto viene rimosso anche alla fine della sessione.
        sync_glossary_file(&d, "sess-1", Some(body)).unwrap();
        clear_glossary_in(&d, &json!({ "hook_event_name": "SessionEnd", "session_id": "sess-1" }));
        assert!(!glossary_file(&d, "sess-1").exists());
        assert_eq!(prompt_context_in(&d, &submit), None);

        // Sessione vuota ignorata, rimozione idempotente.
        sync_glossary_file(&d, "  ", Some(body)).unwrap();
        sync_glossary_file(&d, "sess-1", None).unwrap();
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
        let out = response_with_context("UserPromptSubmit", None, Some(ctx.clone())).unwrap();
        let v: Value = serde_json::from_str(&out).unwrap();
        assert_eq!(v["hookSpecificOutput"]["hookEventName"], "UserPromptSubmit");
        assert_eq!(
            v["hookSpecificOutput"]["additionalContext"].as_str().unwrap(),
            "pane 3: cargo test sql:: (uscita 101, 57 righe)\npane 1: git status (uscita 0, 2 righe)"
        );
        assert!(!ctx.contains("running 0 tests"));
        // Nessun comando: niente riga e niente JSON.
        assert!(response_with_context("UserPromptSubmit", None, None).is_none());
        // Risposta d'errore o non JSON: nessun comando.
        assert!(parse_commands(&json!({ "content": [{ "type": "text", "text": "errore" }], "isError": true })).is_empty());
        assert!(parse_commands(&json!({ "content": [{ "type": "text", "text": "non json" }] })).is_empty());
        assert!(parse_commands(&Value::Null).is_empty());
    }

    #[test]
    fn response_with_context_combines_with_respond_and_build() {
        let our_ctx = "pane 3: cargo test sql:: (uscita 101, 57 righe)".to_string();
        let respond = Some(
            json!({
                "hookSpecificOutput": {
                    "hookEventName": "UserPromptSubmit",
                    "additionalContext": "contesto della finestra"
                }
            })
            .to_string(),
        );
        let out = response_with_context("UserPromptSubmit", respond, Some(our_ctx.clone())).unwrap();
        let v: Value = serde_json::from_str(&out).unwrap();
        assert_eq!(
            v["hookSpecificOutput"]["additionalContext"],
            format!("{our_ctx}\n\ncontesto della finestra")
        );
        // Solo risposta di respond (senza nostri comandi): resta identica.
        let only = response_with_context("UserPromptSubmit", Some(r#"{"hookSpecificOutput":{"hookEventName":"UserPromptSubmit","additionalContext":"solo"}}"#.into()), None).unwrap();
        assert_eq!(only, r#"{"hookSpecificOutput":{"hookEventName":"UserPromptSubmit","additionalContext":"solo"}}"#);
        // Risposta di respond con additionalContext vuoto: mette il nostro.
        let empty = response_with_context(
            "UserPromptSubmit",
            Some(r#"{"hookSpecificOutput":{"hookEventName":"UserPromptSubmit"}}"#.into()),
            Some(our_ctx.clone()),
        )
        .unwrap();
        let v: Value = serde_json::from_str(&empty).unwrap();
        assert_eq!(v["hookSpecificOutput"]["additionalContext"], our_ctx);
        // Risposta con altri campi (es. decision): non si perde nulla.
        let other = response_with_context(
            "Stop",
            Some(r#"{"decision":"block","reason":"no"}"#.into()),
            Some("extra".into()),
        )
        .unwrap();
        assert_eq!(other, r#"{"decision":"block","reason":"no"}"#);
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
    fn link_without_multiedit_matcher_is_updated_by_relink() {
        let d = tmp_dir("relink-multiedit");
        let p = d.join("settings.json");
        link(&p, "C:/spritzer.exe hook").unwrap();
        let old = std::fs::read_to_string(&p)
            .unwrap()
            .replace(integrations::PRETOOLUSE_TOOLS, "AskUserQuestion|ExitPlanMode|Edit|Write|Bash|PowerShell");
        std::fs::write(&p, old).unwrap();
        assert_eq!(link_state(&p), LinkState::NotLinked);
        link(&p, "C:/spritzer.exe hook").unwrap();
        assert_eq!(link_state(&p), LinkState::Linked);
        let v: Value = serde_json::from_str(&std::fs::read_to_string(&p).unwrap()).unwrap();
        let pre = v["hooks"]["PreToolUse"].as_array().unwrap();
        assert_eq!(pre.len(), 1);
        assert_eq!(pre[0]["matcher"], integrations::PRETOOLUSE_TOOLS);
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn pre_tool_use_scope_covers_multiedit_and_notebookedit() {
        let d = tmp_dir("controls-scope-multi");
        let body = json!({ "session_id": "S", "window": true, "scope": ["src/entity"] }).to_string();
        let p = write_controls(&d, "S", &body);
        let none = |_: &str| {};
        let tool = |name: &str, input: Value| json!({
            "session_id": "S",
            "hook_event_name": "PreToolUse",
            "tool_name": name,
            "cwd": "C:\\proj",
            "tool_input": input
        });
        for (name, key) in [("MultiEdit", "file_path"), ("NotebookEdit", "notebook_path")] {
            let inside = tool(name, json!({ key: "src/entity/a.ipynb" }));
            assert_eq!(response_with("PreToolUse", &inside, &p, &none), None, "{name}");
            let outside = tool(name, json!({ key: "src/boundary/a.ipynb" }));
            let out = response_with("PreToolUse", &outside, &p, &none).expect("rifiuto");
            let j: Value = serde_json::from_str(&out).unwrap();
            assert_eq!(j["hookSpecificOutput"]["permissionDecision"], "deny", "{name}");
            assert_eq!(
                j["hookSpecificOutput"]["permissionDecisionReason"],
                "Modifica fuori dal perimetro dichiarato nel prompt: src/boundary/a.ipynb non è fra i file consentiti (src/entity).",
            );
        }
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn multiedit_and_notebookedit_require_a_new_verification() {
        for tool in ["MultiEdit", "NotebookEdit"] {
            let data = [
                tool_use_line("b1", "Bash", json!({ "command": "cargo test" })),
                tool_result_line("b1", "Exit code 0", false),
                tool_use_line("e1", tool, json!({})),
            ]
            .join("\n");
            assert!(check_transcript(data.as_bytes(), "cargo test").is_err(), "{tool}");
        }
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
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn missing_other_session_and_corrupt_controls() {
        let d = tmp_dir("controls-missing");
        let log = std::cell::RefCell::new(Vec::<String>::new());
        let capture = |m: &str| log.borrow_mut().push(m.to_string());
        let p = controls_file(&d, "S");
        // Nessun file: come oggi, nessun log.
        assert_eq!(response_with("Stop", &event_v("S", "Stop"), &p, &capture), None);
        assert!(log.borrow().is_empty());
        // File di un'altra sessione (contenuto dichiara S, evento di ALTRA): come oggi, nessun log.
        let p = write_controls(&d, "S", r#"{"session_id":"S","context":"x"}"#);
        assert_eq!(response_with("Stop", &event_v("ALTRA", "Stop"), &p, &capture), None);
        assert!(log.borrow().is_empty());
        // File rovinato: come oggi, errore nel log.
        let p = write_controls(&d, "S", "{non json");
        assert_eq!(response_with("Stop", &event_v("S", "Stop"), &p, &capture), None);
        assert_eq!(log.borrow().len(), 1);
        assert!(log.borrow()[0].contains("JSON"), "{:?}", log.borrow());
        // File per la sessione ma di un'altra (mismatch del campo): come oggi, senza log.
        log.borrow_mut().clear();
        let p = write_controls(&d, "ALTRA", r#"{"session_id":"S","window":true,"verify":"cargo test"}"#);
        assert_eq!(response_with("Stop", &event_v("ALTRA", "Stop"), &p, &capture), None);
        assert!(log.borrow().is_empty());
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn response_for_every_event() {
        let d = tmp_dir("controls-events");
        let events = ["PermissionRequest", "Notification", "PreToolUse", "PostToolUse", "UserPromptSubmit", "Stop", "SessionEnd"];
        let ctx: Vec<Value> = events.iter().map(|e| json!({ "event": e, "text": format!("ctx {e}") })).collect();
        let body = json!({ "session_id": "S", "window": true, "context": ctx }).to_string();
        let p = write_controls(&d, "S", &body);
        let none = |_: &str| panic!("nessun errore atteso nel log");
        for e in events {
            let v = event_v("S", e);
            let out = response_with(e, &v, &p, &none).unwrap_or_else(|| panic!("nessuna risposta per {e}"));
            let j: Value = serde_json::from_str(&out).unwrap();
            assert_eq!(j["hookSpecificOutput"]["hookEventName"], e);
            assert_eq!(j["hookSpecificOutput"]["additionalContext"], format!("ctx {e}"));
            assert!(j["hookSpecificOutput"].get("permissionDecision").is_none());
            assert!(j.get("decision").is_none());
        }
        // Contesto filtrato per strumento.
        let body = json!({
            "session_id": "S",
            "context": [
                { "event": "PreToolUse", "tool": "Bash", "text": "solo Bash" },
                { "event": "PreToolUse", "tool": "Edit|Write", "text": "solo Edit" }
            ]
        })
        .to_string();
        let p = write_controls(&d, "S", &body);
        let edit = json!({ "session_id": "S", "hook_event_name": "PreToolUse", "tool_name": "Edit" });
        let bash = json!({ "session_id": "S", "hook_event_name": "PreToolUse", "tool_name": "Bash" });
        let post = json!({ "session_id": "S", "hook_event_name": "PostToolUse", "tool_name": "Bash" });
        let out = response_with("PreToolUse", &edit, &p, &none).unwrap();
        assert!(out.contains("solo Edit") && !out.contains("solo Bash"));
        let out = response_with("PreToolUse", &bash, &p, &none).unwrap();
        assert!(out.contains("solo Bash") && !out.contains("solo Edit"));
        assert_eq!(response_with("PostToolUse", &post, &p, &none), None);
        let _ = std::fs::remove_dir_all(d);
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

    fn write_transcript(d: &Path, lines: &[String]) -> PathBuf {
        let t = d.join("transcript.jsonl");
        std::fs::write(&t, lines.join("\n") + "\n").unwrap();
        t
    }

    #[test]
    fn stop_verification_after_last_edit() {
        let d = tmp_dir("controls-stop");
        let body = json!({ "session_id": "S", "window": true, "verify": "cargo test sql::" }).to_string();
        let p = write_controls(&d, "S", &body);
        let none = |_: &str| {};
        let stop = |t: &Path| json!({ "session_id": "S", "hook_event_name": "Stop", "transcript_path": t });
        // 1. Nessun comando di verifica dopo l'ultima modifica.
        let t = write_transcript(&d, &[
            tool_use_line("b1", "Bash", json!({ "command": "cargo test sql::" })),
            tool_result_line("b1", "ok", false),
            tool_use_line("e1", "Edit", json!({ "file_path": "src/entity/sql.rs" })),
        ]);
        let out = response_with("Stop", &stop(&t), &p, &none).expect("blocco");
        let j: Value = serde_json::from_str(&out).unwrap();
        assert_eq!(j["decision"], "block");
        assert!(j["reason"].as_str().unwrap().contains("non è stata eseguita dopo l'ultima modifica"), "{j}");
        // 2. Verifica eseguita dopo l'Edit ma uscita con 101.
        let t = write_transcript(&d, &[
            tool_use_line("e1", "Edit", json!({ "file_path": "src/entity/sql.rs" })),
            tool_use_line("b2", "Bash", json!({ "command": "cargo test sql:: -- --nocapture" })),
            tool_result_line("b2", "Exit code 101\nfailed", true),
        ]);
        let out = response_with("Stop", &stop(&t), &p, &none).expect("blocco");
        let j: Value = serde_json::from_str(&out).unwrap();
        assert_eq!(j["decision"], "block");
        let reason = j["reason"].as_str().unwrap();
        assert!(reason.contains("uscita") && reason.contains("101"), "{reason}");
        // 3. Verifica eseguita dopo l'Edit e uscita con 0: lo Stop passa (nessuno stdout).
        let t = write_transcript(&d, &[
            tool_use_line("e1", "Edit", json!({ "file_path": "src/entity/sql.rs" })),
            tool_use_line("b3", "Bash", json!({ "command": "cargo test sql::" })),
            tool_result_line("b3", "Exit code 0\ntest result: ok", false),
        ]);
        assert_eq!(response_with("Stop", &stop(&t), &p, &none), None);
        let t = write_transcript(&d, &[
            tool_use_line("e2", "Write", json!({ "file_path": "src/entity/x.rs" })),
            tool_use_line("b4", "Bash", json!({ "command": "cargo test sql::" })),
            tool_result_line("b4", "test result: ok", false),
        ]);
        assert_eq!(response_with("Stop", &stop(&t), &p, &none), None);
        // 4. Altro comando Bash: non conta.
        let t = write_transcript(&d, &[
            tool_use_line("e3", "Edit", json!({ "file_path": "src/entity/sql.rs" })),
            tool_use_line("b5", "Bash", json!({ "command": "cargo check" })),
            tool_result_line("b5", "ok", false),
        ]);
        assert!(response_with("Stop", &stop(&t), &p, &none).is_some());
        // 5. Controlli non dalla finestra (prompt scritto nel pane): lo Stop non blocca.
        let p_other = write_controls(&d, "S2", r#"{"session_id":"S2","verify":"cargo test sql::"}"#);
        let v = json!({ "session_id": "S2", "hook_event_name": "Stop", "transcript_path": t });
        assert_eq!(response_with("Stop", &v, &p_other, &none), None);
        // 6. Transcript mancante: blocca con il motivo.
        let v = stop(&d.join("manca.jsonl"));
        let out = response_with("Stop", &v, &p, &none).expect("blocco");
        assert!(out.contains("non è stata eseguita dopo l'ultima modifica"));
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn verification_only_in_command_position_with_reliable_exit() {
        use Verification::{Masked, Piped, Reliable};
        let bash = |cmd: &str| verification_in(cmd, "cargo test", false);
        for cmd in [
            "cargo test",
            "cargo test sql:: -- --nocapture",
            "cd sub && cargo test",
            "cd sub; cargo test",
            "echo via\ncargo test\n",
            "RUST_LOG=debug cargo test",
            "cd x && RUST_BACKTRACE=1 timeout 600 cargo test 2>&1",
            "cargo test > out.log 2>&1",
            "cargo test &> out.log",
            "cargo test && echo ok",
            "cargo test;",
            "(cd sub && cargo test)",
            "cargo test # poi; echo",
            "~/.cargo/bin/cargo.exe test",
            "cargo \\\n  test",
            "ls | wc -l; cargo test",
        ] {
            assert_eq!(bash(cmd), Some(Reliable), "{cmd}");
        }
        for cmd in [
            "cargo test 2>&1 | tail -n 40",
            "cargo test |& tail",
            "cd sub && cargo test | tail",
            "cargo test && echo ok | cat",
        ] {
            assert_eq!(bash(cmd), Some(Piped), "{cmd}");
        }
        for cmd in [
            "cargo test; echo fine",
            "cargo test\necho fine",
            "cargo test || true",
            "cargo test && echo ok || echo no",
            "cargo test && echo ok; echo fine",
            "cargo test &",
            "cargo test & echo avviato",
            "true || cargo test",
            "(cargo test) || true",
        ] {
            assert_eq!(bash(cmd), Some(Masked), "{cmd}");
        }
        for cmd in [
            "echo \"cargo test\"",
            "echo cargo test",
            "echo 'x && cargo test'",
            "echo \"a \\\" ; cargo test\"",
            "git commit -m \"fix; cargo test\"",
            "grep -rn \"cargo test\" docs",
            "ls # ; cargo test",
            "cat <<'EOF'\ncargo test\nEOF",
            "echo $(cargo test)",
            "! cargo test",
            "cargo check",
            "cargo testx",
        ] {
            assert_eq!(bash(cmd), None, "{cmd}");
        }
        let ps = |cmd: &str| verification_in(cmd, "cargo test", true);
        assert_eq!(ps("cd \"C:\\proj\\\"; cargo test"), Some(Reliable));
        assert_eq!(ps("$env:RUST_LOG='x'; & \"C:\\bin\\cargo.exe\" test"), Some(Reliable));
        assert_eq!(ps("cargo test; Write-Host fine"), Some(Masked));
        assert_eq!(ps("cargo test 2>&1 | Select-Object -Last 40"), Some(Piped));
        assert_eq!(ps("Write-Output @'\ncargo test\n'@"), None);
        assert_eq!(ps("Write-Output \"`\"; cargo test\""), None);
        // Una verifica fatta di più comandi va eseguita intera.
        let both = "cargo build && cargo test";
        assert_eq!(verification_in("cd x && cargo build && cargo test", both, false), Some(Reliable));
        assert_eq!(verification_in("cargo test", both, false), None);
        assert_eq!(verification_in("cargo build; cargo test", both, false), None);
    }

    #[test]
    fn stop_blocks_masked_background_and_quoted_verification() {
        let d = tmp_dir("controls-stop-masked");
        let body = json!({ "session_id": "S", "window": true, "verify": "cargo test" }).to_string();
        let p = write_controls(&d, "S", &body);
        let none = |_: &str| {};
        let run = |input: Value, result: &str| {
            let t = write_transcript(&d, &[
                tool_use_line("e1", "Edit", json!({ "file_path": "src/entity/sql.rs" })),
                tool_use_line("b1", "Bash", input),
                tool_result_line("b1", result, false),
            ]);
            let stop = json!({ "session_id": "S", "hook_event_name": "Stop", "transcript_path": t });
            response_with("Stop", &stop, &p, &none)
        };
        let reason = |out: Option<String>| {
            let j: Value = serde_json::from_str(&out.expect("blocco")).unwrap();
            assert_eq!(j["decision"], "block");
            j["reason"].as_str().unwrap().to_string()
        };
        // Uscita 0 data dall'echo, con i test falliti.
        let r = reason(run(json!({ "command": "cargo test; echo fine" }), "test result: FAILED\nfine"));
        assert!(r.contains("rilancia il comando da solo"), "{r}");
        // In background: nessun esito, sia dal parametro sia dal testo del risultato.
        let started = "Command running in background with ID: b1x. Output is being written to: C:\\x.log";
        let r = reason(run(json!({ "command": "cargo test", "run_in_background": true }), started));
        assert!(r.contains("background"), "{r}");
        let r = reason(run(json!({ "command": "cargo test" }), started));
        assert!(r.contains("background"), "{r}");
        // Solo citato.
        let r = reason(run(json!({ "command": "echo \"cargo test\"" }), "cargo test"));
        assert!(r.contains("non è stata eseguita"), "{r}");
        // Verde come prima.
        assert_eq!(run(json!({ "command": "cargo test && echo ok" }), "test result: ok\nok"), None);
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn stop_verification_powershell_and_pipe_rejected() {
        let d = tmp_dir("controls-stop-pwsh");
        let body = json!({ "session_id": "S", "window": true, "verify": "cargo test sql::" }).to_string();
        let p = write_controls(&d, "S", &body);
        let none = |_: &str| {};
        let stop = |t: &Path| json!({ "session_id": "S", "hook_event_name": "Stop", "transcript_path": t });

        // PowerShell con uscita 0 dopo l'Edit: lo Stop passa.
        let t = write_transcript(&d, &[
            tool_use_line("e1", "Edit", json!({ "file_path": "src/entity/sql.rs" })),
            tool_use_line("p1", "PowerShell", json!({ "command": "cargo test sql::" })),
            tool_result_line("p1", "Exit code 0\ntest result: ok", false),
        ]);
        assert_eq!(response_with("Stop", &stop(&t), &p, &none), None);

        // PowerShell con uscita diversa da 0: blocca con il codice.
        let t = write_transcript(&d, &[
            tool_use_line("e1", "Edit", json!({ "file_path": "src/entity/sql.rs" })),
            tool_use_line("p2", "PowerShell", json!({ "command": "cargo test sql::" })),
            tool_result_line("p2", "Exit code 101\nfailed", true),
        ]);
        let out = response_with("Stop", &stop(&t), &p, &none).expect("blocco");
        let j: Value = serde_json::from_str(&out).unwrap();
        assert_eq!(j["decision"], "block");
        let reason = j["reason"].as_str().unwrap();
        assert!(reason.contains("uscita") && reason.contains("101"), "{reason}");

        // PowerShell prima dell'ultima modifica: non conta.
        let t = write_transcript(&d, &[
            tool_use_line("p3", "PowerShell", json!({ "command": "cargo test sql::" })),
            tool_result_line("p3", "Exit code 0", false),
            tool_use_line("e2", "Write", json!({ "file_path": "src/entity/sql.rs" })),
        ]);
        let out = response_with("Stop", &stop(&t), &p, &none).expect("blocco");
        assert!(out.contains("non è stata eseguita dopo l'ultima modifica"), "{out}");

        // Comando in pipe con uscita 0: non è affidabile, lo Stop blocca e chiede di rieseguirlo.
        for (tool, cmd) in [
            ("Bash", "cargo test sql:: 2>&1 | tail -n 40"),
            ("PowerShell", "cargo test sql:: 2>&1 | Select-Object -Last 40"),
        ] {
            let t = write_transcript(&d, &[
                tool_use_line("e3", "Edit", json!({ "file_path": "src/entity/sql.rs" })),
                tool_use_line("b1", tool, json!({ "command": cmd })),
                tool_result_line("b1", "Exit code 0\ntest result: ok", false),
            ]);
            let out = response_with("Stop", &stop(&t), &p, &none).expect("blocco per la pipe");
            let j: Value = serde_json::from_str(&out).unwrap();
            assert_eq!(j["decision"], "block", "{tool}: {j}");
            let reason = j["reason"].as_str().unwrap();
            assert!(reason.contains("pipe") && reason.contains("senza pipe"), "{tool}: {reason}");
        }

        // Lo stesso comando senza pipe e con uscita 0 passa.
        let t = write_transcript(&d, &[
            tool_use_line("e4", "Edit", json!({ "file_path": "src/entity/sql.rs" })),
            tool_use_line("b2", "Bash", json!({ "command": "cargo test sql::" })),
            tool_result_line("b2", "Exit code 0", false),
        ]);
        assert_eq!(response_with("Stop", &stop(&t), &p, &none), None);

        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn stop_passes_after_eight_blocks_and_resets_on_success() {
        let d = tmp_dir("controls-blocks");
        let body = json!({ "session_id": "S", "window": true, "verify": "cargo test sql::" }).to_string();
        let p = write_controls(&d, "S", &body);
        let none = |_: &str| {};
        let t = write_transcript(&d, &[
            tool_use_line("e1", "Edit", json!({ "file_path": "src/entity/sql.rs" })),
        ]);
        let stop = |t: &Path, active: bool| json!({
            "session_id": "S",
            "hook_event_name": "Stop",
            "transcript_path": t,
            "stop_hook_active": active
        });
        let state = stop_state_file(&d, "S");
        // Primo Stop senza stop_hook_active: blocca e conta 1.
        assert!(response_with("Stop", &stop(&t, false), &p, &none).is_some());
        assert_eq!(read_blocks(&state, "S"), 1);
        // Altri sette blocchi con stop_hook_active.
        for n in 2..=MAX_STOP_BLOCKS {
            let out = response_with("Stop", &stop(&t, true), &p, &none).unwrap_or_else(|| panic!("blocco {n} atteso"));
            assert!(out.contains("\"block\""), "{out}");
            assert_eq!(read_blocks(&state, "S"), n);
        }
        // Nono Stop: passa, azzera lo stato e chiede alla finestra di segnalare l'esito.
        let (out, failed) = response_with_notice("Stop", &stop(&t, true), &p, &none);
        assert_eq!(out, None);
        assert!(failed, "la finestra deve segnalare che la verifica non è riuscita");
        assert!(!state.exists());
        // Un nuovo ciclo riparte da zero.
        assert!(response_with("Stop", &stop(&t, false), &p, &none).is_some());
        assert_eq!(read_blocks(&state, "S"), 1);
        // Una verifica riuscita azzera il conteggio.
        let ok = write_transcript(&d, &[
            tool_use_line("e1", "Edit", json!({ "file_path": "src/entity/sql.rs" })),
            tool_use_line("b1", "Bash", json!({ "command": "cargo test sql::" })),
            tool_result_line("b1", "Exit code 0", false),
        ]);
        assert_eq!(response_with("Stop", &stop(&ok, true), &p, &none), None);
        assert!(!state.exists());
        // Un Stop senza stop_hook_active ignora un conteggio rimasto da prima.
        let fail = write_transcript(&d, &[
            tool_use_line("e1", "Edit", json!({ "file_path": "src/entity/sql.rs" })),
        ]);
        write_blocks(&state, "S", MAX_STOP_BLOCKS, &none);
        assert!(response_with("Stop", &stop(&fail, false), &p, &none).is_some());
        assert_eq!(read_blocks(&state, "S"), 1);
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn transcript_read_from_tail_50mb() {
        let d = tmp_dir("controls-50mb");
        let body = json!({ "session_id": "S", "window": true, "verify": "cargo test sql::" }).to_string();
        let p = write_controls(&d, "S", &body);
        let t = d.join("big.jsonl");
        let tail = format!(
            "\n{}\n{}\n{}\n{}\n",
            tool_use_line("b1", "Bash", json!({ "command": "cargo test sql::" })),
            tool_result_line("b1", "ok", false),
            tool_use_line("e1", "Edit", json!({ "file_path": "src/entity/sql.rs" })),
            // Ultima riga parziale vuota; l'Edit dopo la verifica la invalida.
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
        let v = json!({ "session_id": "S", "hook_event_name": "Stop", "transcript_path": t });
        let start = Instant::now();
        let out = response_with("Stop", &v, &p, &|_| {}).expect("blocco");
        assert!(out.contains("non è stata eseguita dopo l'ultima modifica"), "{out}");
        assert!(start.elapsed() < Duration::from_secs(3), "lettura dalla coda troppo lenta: {:?}", start.elapsed());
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
        // Controlli non dalla finestra: niente rifiuto, al massimo contesto.
        let body = json!({
            "session_id": "S",
            "scope": ["src/entity/sql.rs"],
            "context": "solo informativo"
        })
        .to_string();
        let p = write_controls(&d, "S", &body);
        let out = response_with("PreToolUse", &tool("Edit", "src/entity/other.rs"), &p, &none).unwrap();
        let j: Value = serde_json::from_str(&out).unwrap();
        assert!(j["hookSpecificOutput"].get("permissionDecision").is_none());
        assert_eq!(j["hookSpecificOutput"]["additionalContext"], "solo informativo");

        // Cartella con `/` finale e nome di file senza cartella.
        sync_controls_scope(&d, "S2", &["src/entity/".into()]).unwrap();
        let p2 = controls_file(&d, "S2");
        let tool2 = |name: &str, path: &str| json!({
            "session_id": "S2",
            "hook_event_name": "PreToolUse",
            "tool_name": name,
            "cwd": "C:\\proj",
            "tool_input": { "file_path": path }
        });
        assert_eq!(response_with("PreToolUse", &tool2("Edit", "src/entity/sql.rs"), &p2, &none), None);
        assert!(response_with("PreToolUse", &tool2("Write", "src/boundary/sql.rs"), &p2, &none).is_some());
        sync_controls_scope(&d, "S2", &["sql.rs".into()]).unwrap();
        assert_eq!(response_with("PreToolUse", &tool2("Edit", "src/entity/sql.rs"), &p2, &none), None);
        assert!(response_with("PreToolUse", &tool2("Edit", "src/entity/other.rs"), &p2, &none).is_some());
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn sync_controls_sets_and_clears_verify_preserving_other_fields() {
        let d = tmp_dir("controls-verify");
        let p = write_controls(&d, "S", r#"{"session_id":"S","context":"nota","verify":"vecchio"}"#);
        sync_controls(&d, "S", &["src/a.rs".into()], Some("cargo test sql::")).unwrap();
        let parsed = PromptControls::parse(&std::fs::read_to_string(&p).unwrap()).unwrap();
        assert!(parsed.window);
        assert_eq!(parsed.pending, Some(true));
        assert_eq!(parsed.verify.as_deref(), Some("cargo test sql::"));
        assert_eq!(parsed.scope, ["src/a.rs"]);
        assert_eq!(parsed.context.len(), 1);
        // Un prompt dalla finestra senza verifica azzera `verify` (anche alias) e lascia il resto.
        sync_controls(&d, "S", &[], None).unwrap();
        let raw: Value = serde_json::from_str(&std::fs::read_to_string(&p).unwrap()).unwrap();
        assert!(raw.get("verify").is_none() && raw.get("verification").is_none() && raw.get("verify_command").is_none());
        assert_eq!(raw["context"], "nota");
        assert_eq!(raw["scope"], json!([]));
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn scope_lifecycle_sync_direct_prompt_stop_clear_and_session_end() {
        let d = tmp_dir("controls-lifecycle");
        let none = |_: &str| {};
        let p = controls_file(&d, "S");
        let submit = |prompt: &str| json!({
            "session_id": "S",
            "hook_event_name": "UserPromptSubmit",
            "prompt": prompt
        });
        let tool = |name: &str, path: &str| json!({
            "session_id": "S",
            "hook_event_name": "PreToolUse",
            "tool_name": name,
            "cwd": "C:\\proj",
            "tool_input": { "file_path": path }
        });
        let stop = json!({ "session_id": "S", "hook_event_name": "Stop" });

        // 1. Prompt dalla finestra con perimetro + altri campi preesistenti (es. verify di #160):
        //    preserva `verify` e `context`, rifiuta Edit/Write fuori perimetro, poi Stop pulisce.
        write_controls(&d, "S", r#"{"session_id":"S","verify":"cargo test","perimeter":["old.rs"],"context":[{"event":"UserPromptSubmit","text":"nota"}]}"#);
        sync_controls_scope(&d, "S", &["src/entity/sql.rs".into()]).unwrap();
        let saved = PromptControls::parse(&std::fs::read_to_string(&p).unwrap()).unwrap();
        assert!(saved.window);
        assert_eq!(saved.pending, Some(true));
        assert_eq!(saved.verify.as_deref(), Some("cargo test"));
        assert_eq!(saved.scope, ["src/entity/sql.rs"]);
        assert_eq!(saved.context.len(), 1);

        // Il UserPromptSubmit di questo turno della finestra consuma `pending` senza azzerare scope.
        let out = response_with("UserPromptSubmit", &submit("modifica solo src/entity/sql.rs"), &p, &none).unwrap();
        assert!(out.contains("nota"));
        assert_eq!(response_with("PreToolUse", &tool("Edit", "src/entity/sql.rs"), &p, &none), None);
        assert!(response_with("PreToolUse", &tool("Write", "src/boundary/system/sql.rs"), &p, &none).is_some());

        // Turno successivo scritto DIRETTAMENTE nel pane (anche se lo Stop del turno prima
        // non era arrivato per interruzione): azzera il perimetro della finestra e non blocca.
        let out = response_with("UserPromptSubmit", &submit("ora modifica altro"), &p, &none).unwrap();
        assert!(out.contains("nota"));
        assert_eq!(response_with("PreToolUse", &tool("Write", "src/boundary/system/sql.rs"), &p, &none), None);

        // 2. Nuovo prompt dalla finestra con perimetro, poi Stop normale: pulisce tutto (nessun context).
        let _ = std::fs::remove_file(&p);
        sync_controls_scope(&d, "S", &["src/entity/sql.rs".into()]).unwrap();
        assert_eq!(response_with("UserPromptSubmit", &submit("solo sql.rs"), &p, &none), None);
        assert!(response_with("PreToolUse", &tool("Edit", "src/other.rs"), &p, &none).is_some());
        assert_eq!(response_with("Stop", &stop, &p, &none), None);
        assert!(!p.exists());
        assert_eq!(response_with("PreToolUse", &tool("Edit", "src/other.rs"), &p, &none), None);

        // 3. Nuovo prompt dalla finestra SENZA perimetro dopo uno con perimetro: azzera `scope`.
        sync_controls_scope(&d, "S", &["src/entity/sql.rs".into()]).unwrap();
        sync_controls_scope(&d, "S", &[]).unwrap();
        let saved = PromptControls::parse(&std::fs::read_to_string(&p).unwrap()).unwrap();
        assert!(saved.scope.is_empty());
        assert_eq!(response_with("PreToolUse", &tool("Edit", "src/other.rs"), &p, &none), None);

        // 4. `/clear` scritto nel pane rimuove file dei controlli e stato dello Stop.
        sync_controls_scope(&d, "S", &["src/entity/sql.rs".into()]).unwrap();
        write_blocks(&stop_state_file(&d, "S"), "S", 2, &none);
        assert_eq!(response_with("UserPromptSubmit", &submit(" /clear "), &p, &none), None);
        assert!(!p.exists());
        assert!(!stop_state_file(&d, "S").exists());

        // 5. `SessionEnd` rimuove file dei controlli e stato dello Stop.
        sync_controls_scope(&d, "S", &["src/entity/sql.rs".into()]).unwrap();
        write_blocks(&stop_state_file(&d, "S"), "S", 1, &none);
        clear_controls_in(&d, &json!({ "hook_event_name": "SessionEnd", "session_id": "S" }));
        assert!(!p.exists());
        assert!(!stop_state_file(&d, "S").exists());

        let _ = std::fs::remove_dir_all(d);
    }
}
