//! Motore di Claude Code: `claude -p` con messaggi `stream-json` nei due versi, un solo processo per
//! tutta la conversazione.
//!
//! I messaggi (`user`, `assistant`, `stream_event`, `result`) sono documentati; le
//! `control_request` (presentazione, permessi, interruzione, cambio di modello e di modalità) e
//! `--permission-prompt-tool stdio` no: sono quelle che usa l'Agent SDK ufficiale, e stanno solo in
//! questo file. Il formato è stato registrato con la versione [`MIN_VERSION`]
//! (`tests/fixtures/chat/claude-*.jsonl`). L'alternativa documentata per i permessi è uno strumento
//! MCP passato a `--permission-prompt-tool`.
//!
//! `claude -p` non chiede se ci si fida della cartella ed esegue i suoi hook e server MCP: [`launch`]
//! rifiuta una cartella di cui l'utente non ha detto di fidarsi.

use super::{Adapter, Io, Launch, SessionMcp, StartOptions};
use crate::entity::chat::delegation;
use crate::entity::chat::{
    AgentOptions, Answer, Attachment, ChangeKind, ChatCommand, ChatError, ChatEvent, Choice, DiffLine, EffortOption, Engine, ErrorKind, FileChange,
    FileDiff, FileRef, Hunk, ModelOption, PermissionKind, PermissionMode, PermissionRequest, PlanRequest, Question, QuestionRequest, Reply,
    SlashCommand, Step, StepKind, StepStatus, Todo, TodoStatus, TurnEnd, Usage, UsageLimit, UserMessage,
};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

#[path = "claude_history.rs"]
mod history;
pub use history::history;

/// Prima versione con cui il protocollo è stato provato.
const MIN_VERSION: (u32, u32, u32) = (2, 1, 358);
/// Tempo massimo per la presentazione. Di solito basta un secondo, ma hook e antivirus allungano.
const STARTUP: Duration = Duration::from_secs(60);
/// File più grande che si legge per mostrare che cosa cambia una scrittura, in byte.
const MAX_OLD_TEXT: u64 = 256 * 1024;
/// Immagine più grande mandata nel messaggio, in byte; oltre l'agente la legge da sé dal percorso.
const MAX_IMAGE: u64 = 3_750_000;

/// Variabili che Claude Code lascia ai suoi figli: se Spritzer è partito da lì, la conversazione
/// non deve credersi parte di quella sessione.
const INHERITED: [&str; 13] = [
    "CLAUDECODE",
    "CLAUDE_CODE_CHILD_NOTES_DIR",
    "CLAUDE_CODE_CHILD_SESSION",
    "CLAUDE_CODE_ENTRYPOINT",
    "CLAUDE_CODE_EXECPATH",
    "CLAUDE_CODE_MESSAGING_SOCKET",
    "CLAUDE_CODE_MESSAGING_TOKEN",
    "CLAUDE_CODE_SESSION_ATTENDED",
    "CLAUDE_CODE_SESSION_ID",
    "CLAUDE_CODE_SSE_PORT",
    "CLAUDE_CODE_STARTER_READS_FOLDER_SETTINGS",
    "CLAUDE_EFFORT",
    "CLAUDE_PID",
];

/// Analista di SmallMonk (#273): niente CLAUDE.md, skill, plugin, hook né server MCP
/// dell'utente (restano quelli imposti dall'amministratore) e nessuno strumento.
const ISOLATED_ARGS: [&str; 3] = ["--safe-mode", "--strict-mcp-config", "--tools="];

/// Riga di avvio e adattatore per una conversazione con Claude Code.
pub fn launch(options: &StartOptions) -> Result<(Launch, Box<dyn Adapter>), ChatError> {
    if !options.trusted {
        let why = "Conferma di fidarti di questa cartella prima di avviare Claude Code: esegue gli hook e i server MCP del progetto";
        return Err(ChatError::new(ErrorKind::Untrusted, why).detail(options.cwd.display().to_string()));
    }
    let mut args: Vec<String> = [
        "-p",
        "--input-format",
        "stream-json",
        "--output-format",
        "stream-json",
        "--include-partial-messages",
        "--verbose",
        "--permission-prompt-tool",
        "stdio",
        // Senza, il ragionamento arriva vuoto.
        "--thinking-display=summarized",
    ]
    .map(String::from)
    .to_vec();
    // Sempre esplicita: le impostazioni dell'utente possono averne una senza controlli.
    args.push(format!("--permission-mode={}", mode_id(options.mode)));
    // Con `=` un valore che comincia con un trattino non diventa un'altra opzione.
    let mut option = |name: &str, value: &Option<String>| {
        if let Some(v) = value.as_deref().filter(|v| !v.is_empty()) {
            args.push(format!("--{name}={v}"));
        }
    };
    option("model", &options.model);
    option("effort", &options.effort);
    option("resume", &options.resume);
    let mcp_file = match &options.mcp {
        Some(m) => {
            let file = write_mcp_config(m)?;
            args.push(format!("--mcp-config={}", file.display()));
            Some(file)
        }
        None => None,
    };
    if options.isolated {
        args.extend(ISOLATED_ARGS.map(String::from));
    }
    let command = if options.command.trim().is_empty() { "claude".to_string() } else { options.command.clone() };
    let env = INHERITED.iter().map(|k| (k.to_string(), None)).collect();
    let mut adapter = Claude::new(options);
    adapter.mcp_file = mcp_file;
    Ok((Launch { command, args, cwd: options.cwd.clone(), env }, Box::new(adapter)))
}

/// File temporaneo per `--mcp-config`, privato a questa sessione e cancellato quando si chiude.
fn write_mcp_config(m: &SessionMcp) -> Result<PathBuf, ChatError> {
    static SEQ: AtomicU64 = AtomicU64::new(1);
    let base = std::env::var_os("LOCALAPPDATA").map_or_else(std::env::temp_dir, PathBuf::from);
    let dir = base.join("spritzer").join("delegate");
    let fail = |e: std::io::Error| ChatError::new(ErrorKind::Process, "Impossibile preparare il server MCP di delega").detail(e.to_string());
    std::fs::create_dir_all(&dir).map_err(fail)?;
    let file = dir.join(format!("claude-mcp-{}-{}.json", std::process::id(), SEQ.fetch_add(1, Ordering::Relaxed)));
    let env: serde_json::Map<String, Value> = m.env.iter().map(|(k, v)| (k.clone(), Value::String(v.clone()))).collect();
    let mut servers = serde_json::Map::new();
    servers.insert(
        m.name.clone(),
        json!({
            "command": m.command.display().to_string(),
            "args": m.args,
            "env": env,
        }),
    );
    let body = json!({ "mcpServers": servers }).to_string();
    std::fs::write(&file, body).map_err(fail)?;
    Ok(file)
}

fn mode_id(mode: PermissionMode) -> &'static str {
    match mode {
        PermissionMode::Ask => "default",
        PermissionMode::AcceptEdits => "acceptEdits",
        PermissionMode::Plan => "plan",
        PermissionMode::Auto => "auto",
    }
}

fn mode_from(id: &str) -> Option<PermissionMode> {
    match id {
        "default" | "manual" => Some(PermissionMode::Ask),
        "acceptEdits" => Some(PermissionMode::AcceptEdits),
        "plan" => Some(PermissionMode::Plan),
        "auto" => Some(PermissionMode::Auto),
        _ => None,
    }
}

// ---------- stato ----------

enum Phase {
    /// Aspetta la risposta alla presentazione.
    Starting,
    Ready,
    /// Non si può usare: ogni messaggio riceve questo errore.
    Refused(ChatError),
}

/// `control_request` mandata a Claude Code, in attesa di risposta.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Asked {
    Initialize,
    Settings,
    Model,
    Effort,
    Mode,
    Interrupt,
    /// Token nel contesto adesso, quando nessuna risposta li dice.
    Context,
}

/// Uso di uno strumento, fino al suo risultato.
struct ToolUse {
    name: String,
    input: Value,
}

/// Richiesta di Claude Code che aspetta l'utente.
struct Request {
    id: String,
    input: Value,
    /// Di un subagente, che può continuare dopo la fine del turno.
    subagent: bool,
    event: ChatEvent,
}

/// Risposta in arrivo: dà un id stabile ai suoi blocchi, sia a pezzi sia interi.
#[derive(Default)]
struct Blocks {
    message: String,
    /// Blocco aperto dai pezzi, di cui manca ancora la versione intera.
    open: Option<u64>,
    next: u64,
}

impl Blocks {
    /// Id del blocco intero appena arrivato.
    fn whole(&mut self, message: &str) -> String {
        if self.message != message {
            *self = Self { message: message.to_string(), ..Self::default() };
        }
        let i = self.open.take().unwrap_or(self.next);
        self.next = i + 1;
        format!("{message}:{i}")
    }
}

struct Claude {
    cwd: String,
    resume: Option<String>,
    phase: Phase,
    /// `control_request` mandate finora.
    asked: u32,
    replies: Vec<(String, Asked)>,
    session: Option<String>,
    /// Modelli offerti: id da mandare e nome completo a cui corrisponde.
    models: Vec<(String, String)>,
    commands: Vec<SlashCommand>,
    /// Modello, livello e modalità che la conversazione crede in uso.
    model: Option<String>,
    effort: Option<String>,
    mode: PermissionMode,
    /// Ultima modalità confermata da Claude Code.
    real_mode: PermissionMode,
    /// Messaggi arrivati prima della fine della presentazione.
    held: Vec<UserMessage>,
    /// Scelte da applicare a turno finito: valgono dal messaggio dopo.
    deferred: Vec<ChatCommand>,
    in_turn: bool,
    interrupting: bool,
    /// Il turno ha già mostrato del testo.
    spoke: bool,
    /// Codice d'errore dell'ultima risposta.
    api_error: String,
    has_status: bool,
    /// Conversazione riassunta, e nessuna risposta dopo.
    compacted: bool,
    blocks: Blocks,
    uses: HashMap<String, ToolUse>,
    /// Lavori in secondo piano non ancora finiti (id del passo) e sveglie: finirebbero con il
    /// processo.
    background: HashSet<String>,
    alarms: bool,
    requests: Vec<Request>,
    /// Attività create con `TaskCreate`, con il loro id.
    tasks: Vec<(String, Todo)>,
    /// File già letti o scritti: una `Write` su uno di questi lo sostituisce, non lo crea.
    seen_files: HashSet<String>,
    /// Token delle risposte finite del turno e di quella in corso.
    turn_tokens: (u64, u64),
    /// Nome completo del modello dell'ultima risposta.
    answering: String,
    /// Modello già detto di ogni subagente, per id del passo che l'ha avviato.
    task_models: HashMap<String, String>,
    /// Un comando ha cambiato cartella: la shell resta lì per i comandi dopo, e dove non lo dice.
    shell_moved: bool,
    /// Modalità più larga scelta con una richiesta aperta: si manda quando non aspetta più nessuno,
    /// perché l'agente non risponda da sé a ciò che l'utente sta guardando.
    held_mode: Option<PermissionMode>,
    /// Server MCP di delega consegnato a questa conversazione (#261) e suo file temporaneo.
    own_mcp: Option<String>,
    mcp_file: Option<PathBuf>,
    /// Richieste di `/btw`, `/mcp` e `/skills` in attesa, quelle arrivate prima della presentazione
    /// e le skill accese o spente per questa sessione.
    waiting: Vec<(String, aside::Waiting)>,
    asides: Vec<String>,
    skill_overrides: serde_json::Map<String, Value>,
}

impl Drop for Claude {
    fn drop(&mut self) {
        if let Some(file) = self.mcp_file.take() {
            let _ = std::fs::remove_file(file);
        }
    }
}

impl Claude {
    fn new(o: &StartOptions) -> Self {
        Self {
            cwd: o.cwd.display().to_string(),
            resume: o.resume.clone().filter(|r| !r.is_empty()),
            phase: Phase::Starting,
            asked: 0,
            replies: Vec::new(),
            session: None,
            models: Vec::new(),
            commands: Vec::new(),
            model: o.model.clone().filter(|m| !m.is_empty()),
            effort: o.effort.clone().filter(|e| !e.is_empty()),
            mode: o.mode,
            real_mode: o.mode,
            held: Vec::new(),
            deferred: Vec::new(),
            in_turn: false,
            interrupting: false,
            spoke: false,
            api_error: String::new(),
            has_status: false,
            compacted: false,
            blocks: Blocks::default(),
            uses: HashMap::new(),
            background: HashSet::new(),
            alarms: false,
            requests: Vec::new(),
            tasks: Vec::new(),
            seen_files: HashSet::new(),
            turn_tokens: (0, 0),
            answering: String::new(),
            task_models: HashMap::new(),
            shell_moved: false,
            held_mode: None,
            own_mcp: o.mcp.as_ref().map(|m| m.name.clone()).filter(|n| !n.is_empty()),
            mcp_file: None,
            waiting: Vec::new(),
            asides: Vec::new(),
            skill_overrides: serde_json::Map::new(),
        }
    }

    fn ask(&mut self, what: Asked, request: Value, io: &mut Io) {
        self.asked += 1;
        let id = format!("s{}", self.asked);
        io.send.push(json!({ "type": "control_request", "request_id": id, "request": request }));
        self.replies.push((id, what));
    }

    fn ask_context(&mut self, io: &mut Io) {
        self.ask(Asked::Context, json!({ "subtype": "get_context_usage" }), io);
    }

    /// La conversazione non può andare avanti: da qui ogni messaggio riceve questo errore.
    fn refuse(&mut self, error: ChatError, io: &mut Io) {
        io.events.push(ChatEvent::Error { error: error.clone() });
        self.phase = Phase::Refused(error);
    }

    // ---------- presentazione e scelte ----------

    fn response(&mut self, response: &Value, io: &mut Io) {
        if self.aside_response(response, io) {
            return;
        }
        let id = text(response, "request_id");
        let Some(i) = self.replies.iter().position(|(r, _)| r == id) else { return };
        let (_, what) = self.replies.remove(i);
        let failed = response["subtype"] != "success";
        let error = text(response, "error");
        let data = &response["response"];
        match what {
            Asked::Initialize => self.initialized(data, error, io),
            Asked::Settings => {
                let applied = &data["applied"];
                if self.model.is_none() {
                    self.note_model(text(applied, "model"), io);
                }
                let effort = text(applied, "effort");
                if !effort.is_empty() && self.effort.as_deref() != Some(effort) {
                    self.effort = Some(effort.to_string());
                    io.events.push(selected(None, self.effort.clone(), None));
                }
            }
            Asked::Model => {
                if failed {
                    self.model = None;
                    self.note_model(text(response, "model"), io);
                    let e = ChatError::new(ErrorKind::Other, "Claude Code non ha accettato il modello scelto");
                    io.events.push(ChatEvent::Error { error: e.detail(error) });
                }
                // Ogni modello ha i suoi livelli di ragionamento.
                self.ask(Asked::Settings, json!({ "subtype": "get_settings" }), io);
                self.ask_context(io);
            }
            Asked::Effort => self.ask(Asked::Settings, json!({ "subtype": "get_settings" }), io),
            Asked::Mode if failed => {
                self.note_mode(self.real_mode, io);
                let e = ChatError::new(ErrorKind::Other, "Claude Code non ha accettato la modalità scelta");
                io.events.push(ChatEvent::Error { error: e.detail(error) });
            }
            Asked::Mode => {
                if let Some(mode) = mode_from(text(data, "mode")) {
                    self.real_mode = mode;
                }
            }
            Asked::Interrupt => {}
            // Solo i token: la finestra che dà qui può essere quella della compattazione, non quella
            // del modello. Le versioni che non conoscono la richiesta rispondono con un errore.
            Asked::Context => {
                let used = data["totalTokens"].as_u64().filter(|t| *t > 0);
                if used.is_some() {
                    io.events.push(ChatEvent::Usage { usage: Usage { context_used: used, ..Usage::default() } });
                }
            }
        }
    }

    fn initialized(&mut self, r: &Value, error: &str, io: &mut Io) {
        if !matches!(self.phase, Phase::Starting) {
            return;
        }
        let version = text(r, "claude_code_version");
        let (models, commands) = (r["models"].as_array(), r["commands"].as_array());
        let refusal = match (models, commands) {
            _ if !error.is_empty() => Some(protocol_error(error)),
            _ if !is_supported(version) => Some(version_error(version)),
            (Some(_), Some(_)) => None,
            _ => Some(protocol_error("initialize: models, commands")),
        };
        if let Some(error) = refusal {
            self.refuse(error, io);
            if !std::mem::take(&mut self.held).is_empty() {
                io.events.push(ChatEvent::TurnEnded { end: TurnEnd::Failed });
            }
            return;
        }
        self.phase = Phase::Ready;
        self.session = self.resume.clone();
        io.events.push(ChatEvent::Session { id: self.session.clone(), title: None, version: Some(version.to_string()) });

        let models = models.map(Vec::as_slice).unwrap_or_default();
        self.models = models.iter().map(|m| (text(m, "value").to_string(), text(m, "resolvedModel").to_string())).collect();
        let mut modes = vec![PermissionMode::Ask, PermissionMode::AcceptEdits, PermissionMode::Plan];
        if models.iter().any(|m| m["supportsAutoMode"] == true) {
            modes.push(PermissionMode::Auto);
        }
        let models = models.iter().map(model_option).collect();
        io.events.push(ChatEvent::Options { options: AgentOptions { models, modes, images: true, interrupt: true, resume: true } });
        self.commands = commands.into_iter().flatten().filter_map(slash_command).collect();
        add_terminal(&mut self.commands, TERMINAL_ONLY.iter().copied());
        super::aside::declare(&mut self.commands, Engine::Claude);
        io.events.push(ChatEvent::Commands { commands: self.commands.clone() });
        if r["account"]["tokenSource"] == "none" && r["account"]["apiKeySource"].is_null() && r["account"]["apiProvider"] == "firstParty" {
            io.events.push(ChatEvent::Error { error: auth_error("") });
        }

        // Il comando dell'utente può contenere opzioni che cambiano la modalità.
        match mode_from(text(r, "current_permission_mode")) {
            Some(mode) => self.real_mode = mode,
            None => self.real_mode = PermissionMode::Ask,
        }
        if text(r, "current_permission_mode") != mode_id(self.mode) {
            self.set_mode(self.mode, io);
        }
        self.ask(Asked::Settings, json!({ "subtype": "get_settings" }), io);
        self.ask_context(io);
        self.learn_skills(io);
        self.apply_deferred(io);
        for message in std::mem::take(&mut self.held) {
            self.send(&message, io);
        }
        for line in std::mem::take(&mut self.asides) {
            self.aside(line, io);
        }
    }

    /// Modello in uso, dal suo nome completo.
    fn note_model(&mut self, resolved: &str, io: &mut Io) {
        if resolved.is_empty() {
            return;
        }
        let known = self.models.iter().find(|(id, full)| full == resolved || id == resolved);
        let id = known.map_or(resolved, |(id, _)| id).to_string();
        self.model = Some(id.clone());
        io.events.push(selected(Some(id), None, None));
    }

    fn note_mode(&mut self, mode: PermissionMode, io: &mut Io) {
        self.real_mode = mode;
        if self.mode != mode {
            self.mode = mode;
            io.events.push(selected(None, None, Some(mode)));
        }
    }

    fn set_mode(&mut self, mode: PermissionMode, io: &mut Io) {
        self.mode = mode;
        self.held_mode = None;
        if !self.requests.is_empty() && matches!(mode, PermissionMode::AcceptEdits | PermissionMode::Auto) {
            self.held_mode = Some(mode);
            return;
        }
        self.ask(Asked::Mode, json!({ "subtype": "set_permission_mode", "mode": mode_id(mode) }), io);
    }

    /// Le richieste sono tutte chiuse: si manda la modalità che aspettava.
    fn release_mode(&mut self, io: &mut Io) {
        if self.requests.is_empty()
            && let Some(mode) = self.held_mode.take()
        {
            self.set_mode(mode, io);
        }
    }

    fn apply_deferred(&mut self, io: &mut Io) {
        for cmd in std::mem::take(&mut self.deferred) {
            match cmd {
                ChatCommand::SetModel { model } => self.ask(Asked::Model, json!({ "subtype": "set_model", "model": model }), io),
                ChatCommand::SetEffort { effort } => {
                    let request = json!({ "subtype": "apply_flag_settings", "settings": { "effortLevel": effort } });
                    self.ask(Asked::Effort, request, io);
                }
                ChatCommand::SetMode { mode } => self.set_mode(mode, io),
                _ => {}
            }
        }
    }

    // ---------- turni ----------

    fn begin_turn(&mut self) {
        self.in_turn = true;
        self.interrupting = false;
        self.spoke = false;
        self.api_error.clear();
        self.turn_tokens = (0, 0);
    }

    fn send(&mut self, message: &UserMessage, io: &mut Io) {
        self.begin_turn();
        let content = user_content(message);
        io.send.push(json!({ "type": "user", "message": { "role": "user", "content": content }, "parent_tool_use_id": null }));
    }

    fn interrupt(&mut self, io: &mut Io) {
        if self.in_turn {
            self.interrupting = true;
            self.ask(Asked::Interrupt, json!({ "subtype": "interrupt" }), io);
        } else {
            // Messaggio non ancora mandato, o turno già finito.
            self.held.clear();
            io.events.push(ChatEvent::TurnEnded { end: TurnEnd::Interrupted });
        }
    }

    fn result(&mut self, msg: &Value, io: &mut Io) {
        let mut usage = Usage { cost_usd: msg["total_cost_usd"].as_f64(), ..Usage::default() };
        usage.turn_tokens = msg["usage"]["output_tokens"].as_u64().filter(|t| *t > 0);
        usage.context_window = msg["modelUsage"][self.answering.as_str()]["contextWindow"].as_u64();
        if usage != Usage::default() {
            io.events.push(ChatEvent::Usage { usage });
        }
        // `/compact` non ha una risposta che dica quanto contesto resta.
        if std::mem::take(&mut self.compacted) {
            self.ask_context(io);
        }

        let failed = msg["is_error"] == true;
        let aborted = failed && (self.interrupting || text(msg, "terminal_reason").starts_with("aborted"));
        let mut said = text(msg, "result").to_string();
        if failed && !aborted {
            if said.is_empty() {
                let errors = msg["errors"].as_array().into_iter().flatten();
                said = errors.filter_map(Value::as_str).collect::<Vec<_>>().join("\n");
            }
            let startup = text(msg, "startup_failure_reason");
            let error = turn_error(&self.api_error, msg["api_error_status"].as_u64(), startup, &said);
            if !startup.is_empty() || matches!(self.phase, Phase::Starting) {
                // Il processo sta per finire: il turno lo chiude `Exited`.
                self.held.clear();
                return self.refuse(error, io);
            }
            io.events.push(ChatEvent::Error { error });
        } else if !failed && self.in_turn && !self.spoke && !said.trim().is_empty() {
            // Alcuni comandi con la barra rispondono solo qui.
            io.events.push(ChatEvent::TextDone { item: format!("result-{}", text(msg, "uuid")), text: Some(said) });
        }

        let end = match (aborted, failed) {
            (true, _) => TurnEnd::Interrupted,
            (_, true) => TurnEnd::Failed,
            _ => TurnEnd::Completed,
        };
        if end != TurnEnd::Completed {
            for r in self.requests.extract_if(.., |r| !r.subagent) {
                io.events.push(ChatEvent::Answered { id: r.id, reply: None, rule: None, auto: false });
            }
        }
        if std::mem::take(&mut self.in_turn) {
            io.events.push(ChatEvent::TurnEnded { end });
            // La fine del turno toglie le schede, ma i subagenti in secondo piano aspettano ancora.
            io.events.extend(self.requests.iter().map(|r| r.event.clone()));
        }
        self.interrupting = false;
        self.has_status = false;
        self.apply_deferred(io);
    }

    // ---------- risposta ----------

    fn stream(&mut self, event: &Value, io: &mut Io) {
        match text(event, "type") {
            "message_start" => {
                let message = &event["message"];
                if !self.in_turn {
                    // Turno cominciato da sé (è finito un lavoro in secondo piano).
                    self.begin_turn();
                    io.events.push(ChatEvent::TurnStarted);
                }
                self.blocks = Blocks { message: text(message, "id").to_string(), ..Blocks::default() };
                self.answering = text(message, "model").to_string();
                self.turn_tokens = (self.turn_tokens.0 + self.turn_tokens.1, 0);
            }
            "content_block_start" => {
                let index = event["index"].as_u64().unwrap_or(self.blocks.next);
                self.blocks.open = Some(index);
                if event["content_block"]["type"] == "thinking" {
                    io.events.push(ChatEvent::Thinking { item: self.open_item(index), text: String::new() });
                }
            }
            "content_block_delta" => {
                let item = self.open_item(event["index"].as_u64().unwrap_or_default());
                let delta = &event["delta"];
                match (text(delta, "text"), text(delta, "thinking")) {
                    ("", "") => {}
                    ("", thinking) => io.events.push(ChatEvent::Thinking { item, text: thinking.to_string() }),
                    (part, _) => {
                        self.spoke = true;
                        io.events.push(ChatEvent::Text { item, text: part.to_string() });
                    }
                }
            }
            "message_delta" => {
                let u = &event["usage"];
                let tokens = |k: &str| u[k].as_u64().unwrap_or_default();
                let output = tokens("output_tokens");
                self.turn_tokens.1 = output;
                let context = tokens("input_tokens") + tokens("cache_creation_input_tokens") + tokens("cache_read_input_tokens");
                let usage = Usage {
                    turn_tokens: Some(self.turn_tokens.0 + output),
                    context_used: (context > 0).then_some(context + output),
                    ..Usage::default()
                };
                if usage.context_used.is_some() {
                    // Più recente di una domanda ancora senza risposta.
                    self.compacted = false;
                    self.replies.retain(|(_, what)| !matches!(what, Asked::Context));
                }
                io.events.push(ChatEvent::Usage { usage });
            }
            _ => {}
        }
    }

    fn open_item(&self, index: u64) -> String {
        format!("{}:{index}", self.blocks.message)
    }

    /// Blocchi interi. Del subagente arrivano gli strumenti che usa e ciò che scrive, che va
    /// nell'uscita del passo che l'ha avviato.
    fn assistant(&mut self, msg: &Value, io: &mut Io) {
        let parent = msg["parent_tool_use_id"].as_str();
        let error = text(msg, "error");
        if parent.is_none() && !error.is_empty() {
            // Il testo è quello dell'errore: lo mostra la fine del turno.
            self.api_error = error.to_string();
            return;
        }
        if let Some(parent) = parent {
            self.subagent_model(parent, text(&msg["message"], "model"), io);
        }
        let id = text(&msg["message"], "id");
        for block in msg["message"]["content"].as_array().into_iter().flatten() {
            let kind = text(block, "type");
            if kind == "tool_use" {
                self.tool_use(block, parent, io);
            }
            if let Some(parent) = parent {
                let said = text(block, "text").trim();
                if kind == "text" && !said.is_empty() {
                    io.events.push(ChatEvent::StepOutput { id: parent.to_string(), text: format!("{said}\n\n"), replace: false });
                }
                continue;
            }
            let item = self.blocks.whole(id);
            match kind {
                "text" if !text(block, "text").is_empty() => {
                    self.spoke = true;
                    io.events.push(ChatEvent::TextDone { item, text: Some(text(block, "text").to_string()) });
                }
                "thinking" => {
                    let whole = Some(text(block, "thinking").to_string()).filter(|t| !t.is_empty());
                    io.events.push(ChatEvent::ThinkingDone { item, text: whole });
                }
                _ => {}
            }
        }
    }

    // ---------- strumenti ----------

    fn tool_use(&mut self, block: &Value, parent: Option<&str>, io: &mut Io) {
        let (id, name, input) = (text(block, "id"), text(block, "name"), &block["input"]);
        self.alarms |= matches!(name, "Monitor" | "ScheduleWakeup" | "CronCreate");
        if input["run_in_background"] == true {
            self.background.insert(id.to_string());
        }
        if name == "TodoWrite" && parent.is_none() {
            io.events.push(ChatEvent::Todos { items: todos(&input["todos"]) });
        }
        if !has_own_view(name) {
            let mut step = self.step(name, input);
            step.id = id.to_string();
            step.parent = parent.map(Into::into);
            io.events.push(ChatEvent::Step { step });
        }
        self.uses.insert(id.to_string(), ToolUse { name: name.to_string(), input: input.clone() });
    }

    fn step(&self, name: &str, input: &Value) -> Step {
        let field = |k: &str| text(input, k).to_string();
        let some = |k: &str| Some(field(k)).filter(|t| !t.is_empty());
        let file = |line| {
            let path = self.relative(file_path(input));
            (path.clone(), vec![FileRef { path, line }])
        };
        let (kind, title, detail, files) = match name {
            "Read" => {
                let (title, files) = file(input["offset"].as_u64().and_then(|l| u32::try_from(l).ok()).filter(|l| *l > 0));
                (StepKind::Read, title, None, files)
            }
            "Edit" | "Write" | "NotebookEdit" => {
                let (title, files) = file(None);
                (StepKind::Edit, title, None, files)
            }
            "Bash" | "PowerShell" => (StepKind::Execute, field("command"), some("description"), Vec::new()),
            "Grep" | "Glob" => (StepKind::Search, field("pattern"), some("path").map(|p| self.relative(&p)), Vec::new()),
            "WebSearch" => (StepKind::Search, field("query"), None, Vec::new()),
            "WebFetch" => (StepKind::Fetch, field("url"), some("prompt"), Vec::new()),
            "Agent" | "Task" => (StepKind::Task, field("description"), some("prompt"), Vec::new()),
            _ => (StepKind::Tool, tool_name(name), Some(pretty(input)), Vec::new()),
        };
        let (agent, model) = match kind {
            // Senza `subagent_type` Claude Code avvia quello generico.
            StepKind::Task => (Some(some("subagent_type").unwrap_or_else(|| "general-purpose".into())), some("model")),
            _ => (None, None),
        };
        Step { kind, title, detail, files, agent, model, ..Step::default() }
    }

    /// Modello vero di un subagente: lo dicono i suoi messaggi e il risultato dello strumento.
    fn subagent_model(&mut self, step: &str, model: &str, io: &mut Io) {
        // I messaggi scritti dal programma stesso hanno `<synthetic>`.
        if model.is_empty() || model.starts_with('<') || self.task_models.get(step).is_some_and(|m| m == model) {
            return;
        }
        self.task_models.insert(step.to_string(), model.to_string());
        io.events.push(ChatEvent::StepModel { id: step.to_string(), model: model.to_string() });
    }

    /// Risultati degli strumenti: arrivano come messaggi dell'utente.
    fn tool_results(&mut self, msg: &Value, io: &mut Io) {
        for block in msg["message"]["content"].as_array().into_iter().flatten() {
            let id = text(block, "tool_use_id");
            if block["type"] != "tool_result" {
                continue;
            }
            let Some(tool) = self.uses.remove(id) else { continue };
            let result = &msg["tool_use_result"];
            if matches!(tool.name.as_str(), "Agent" | "Task") {
                self.subagent_model(id, text(result, "resolvedModel"), io);
            }
            self.shell_moved |= changes_folder(text(&tool.input, "command"));
            let failed = block["is_error"] == true;
            // Continua in secondo piano: finisce con `task_notification`.
            let launched = !failed && result["status"] == "async_launched";
            if launched || result["backgroundTaskId"].is_string() {
                self.background.insert(id.to_string());
            } else {
                self.background.remove(id);
            }
            if !failed {
                self.task_done(&tool, result, io);
            }
            if has_own_view(&tool.name) {
                continue;
            }
            if !failed && matches!(tool.name.as_str(), "Read" | "Edit" | "Write" | "NotebookEdit") {
                let change = self.changed(id, &tool, result);
                self.seen_files.insert(file_key(file_path(&tool.input)));
                io.events.extend(change.map(|change| ChatEvent::File { change }));
            }
            if launched {
                continue;
            }
            let output = tool_output(&tool.name, &block["content"], result);
            let exit_code = match tool.name.as_str() {
                "Bash" | "PowerShell" if failed => output.strip_prefix("Exit code ").and_then(|o| o.lines().next()?.trim().parse().ok()),
                "Bash" | "PowerShell" => Some(0),
                _ => None,
            };
            let metas = msg["tool_result_meta"].as_array().into_iter().flatten();
            let rejected = metas.filter(|m| m["id"] == id).any(|m| m["permission_decision"]["decision"] == "reject");
            let status = match failed {
                false if result["interrupted"] == true => StepStatus::Interrupted,
                false => StepStatus::Done,
                true if self.interrupting => StepStatus::Interrupted,
                true if rejected => StepStatus::Denied,
                true => StepStatus::Failed,
            };
            // Il contenuto dei file è già nel file, o nelle differenze.
            let quiet = !failed && matches!(tool.name.as_str(), "Read" | "Edit" | "Write" | "NotebookEdit");
            let output = (!quiet && !output.is_empty()).then_some(output);
            io.events.push(ChatEvent::StepDone { id: id.to_string(), status, summary: None, output, exit_code });
        }
    }

    /// Modifica fatta da uno strumento finito bene.
    fn changed(&self, id: &str, tool: &ToolUse, result: &Value) -> Option<FileChange> {
        let path = file_path(&tool.input);
        // Il piano ha la sua scheda.
        if tool.name == "Read" || file_key(path).contains("/.claude/plans/") {
            return None;
        }
        let mut change = self.proposed(id, &tool.name, &tool.input);
        change.step = Some(id.to_string());
        if result["type"] == "create" {
            change.kind = ChangeKind::Add;
        } else if let Some(hunks) = result["structuredPatch"].as_array() {
            change.kind = ChangeKind::Modify;
            change.diff = patch(hunks);
            if change.diff.is_empty() {
                return None;
            }
        }
        Some(change)
    }

    /// Modifica come risulta dai soli parametri: i numeri di riga non si sanno ancora.
    fn proposed(&self, id: &str, name: &str, input: &Value) -> FileChange {
        let path = file_path(input);
        let (old, new) = match name {
            "Edit" => (text(input, "old_string"), text(input, "new_string")),
            "NotebookEdit" => ("", text(input, "new_source")),
            _ => ("", text(input, "content")),
        };
        let kind = if name == "Write" && !self.seen_files.contains(&file_key(path)) { ChangeKind::Add } else { ChangeKind::Modify };
        FileChange { id: id.to_string(), step: None, path: self.relative(path), kind, diff: FileDiff::from_texts(old, new) }
    }

    /// Attività (`TaskCreate`, `TaskUpdate`): Claude Code le dà una alla volta, la chat vuole l'elenco.
    fn task_done(&mut self, tool: &ToolUse, result: &Value, io: &mut Io) {
        match tool.name.as_str() {
            "TaskCreate" => {
                let id = scalar(&result["task"]["id"]);
                let todo = Todo { text: text(&tool.input, "subject").to_string(), status: TodoStatus::Pending };
                self.tasks.push((id, todo));
            }
            "TaskUpdate" => {
                let id = scalar(&tool.input["taskId"]);
                let status = text(&tool.input, "status");
                if status == "deleted" {
                    self.tasks.retain(|(t, _)| *t != id);
                } else {
                    // Un'attività creata prima di riprendere la sessione non si conosce: l'elenco
                    // che si ha resta com'è.
                    let Some((_, todo)) = self.tasks.iter_mut().find(|(t, _)| *t == id) else { return };
                    if !status.is_empty() {
                        todo.status = todo_status(status);
                    }
                    if let Some(subject) = tool.input["subject"].as_str() {
                        todo.text = subject.to_string();
                    }
                }
            }
            _ => return,
        }
        io.events.push(ChatEvent::Todos { items: self.tasks.iter().map(|(_, t)| t.clone()).collect() });
    }

    // ---------- richieste ----------

    fn request(&mut self, msg: &Value, io: &mut Io) {
        let (id, request) = (text(msg, "request_id").to_string(), &msg["request"]);
        let input = request["input"].clone();
        if request["subtype"] != "can_use_tool" || !input.is_object() {
            // Senza risposta Claude Code aspetterebbe per sempre.
            let response = json!({ "subtype": "error", "request_id": id, "error": "Unsupported by this client" });
            io.send.push(json!({ "type": "control_response", "response": response }));
            return;
        }
        let tool_name = text(request, "tool_name");
        if self.own_mcp.as_deref().is_some_and(|s| delegation::is_own_tool(s, tool_name)) {
            // Gli strumenti di delega di Spritzer partono subito senza chiedere un permesso in più.
            let allow = json!({ "behavior": "allow", "updatedInput": input });
            let response = json!({ "subtype": "success", "request_id": id, "response": allow });
            io.send.push(json!({ "type": "control_response", "response": response }));
            return;
        }
        let event = match tool_name {
            "AskUserQuestion" => ChatEvent::Question { request: QuestionRequest { id: id.clone(), questions: questions(&input) } },
            "ExitPlanMode" => ChatEvent::Plan { request: PlanRequest { id: id.clone(), text: text(&input, "plan").to_string() } },
            name => {
                let step = text(request, "tool_use_id");
                let reason = [text(request, "decision_reason"), text(request, "description"), text(&input, "description")];
                let what = self.permission(step, name, &input);
                // Per una modifica la descrizione è solo il nome del file.
                let take = if matches!(what, PermissionKind::Edit { .. }) { 1 } else { 3 };
                let mut reason: Vec<String> = reason.into_iter().take(take).find(|r| !r.is_empty()).map(Into::into).into_iter().collect();
                reason.extend(unseen_params(&what, &input));
                let in_shell = matches!(what, PermissionKind::Command { .. });
                ChatEvent::Permission {
                    request: PermissionRequest {
                        id: id.clone(),
                        step: Some(step.to_string()).filter(|s| self.uses.contains_key(s) && !has_own_view(name)),
                        reason: Some(reason.join("\n")).filter(|r| !r.is_empty()),
                        what,
                        cwd: Some(self.cwd.clone()).filter(|_| !(in_shell && self.shell_moved)),
                        asker: None,
                        delegate: None,
                    },
                }
            }
        };
        io.events.push(event.clone());
        let subagent = !request["agent_id"].is_null();
        self.requests.push(Request { id, input, subagent, event });
    }

    fn permission(&self, id: &str, name: &str, input: &Value) -> PermissionKind {
        let command = text(input, "command");
        match name {
            "Edit" | "Write" | "NotebookEdit" => {
                let mut change = self.proposed(id, name, input);
                if name == "Write"
                    && let Some(old) = old_text(file_path(input))
                {
                    change.kind = ChangeKind::Modify;
                    change.diff = FileDiff::from_texts(&old, text(input, "content"));
                }
                PermissionKind::Edit { changes: vec![change], files: Vec::new() }
            }
            "WebFetch" => PermissionKind::Fetch { url: text(input, "url").to_string() },
            // «Consenti sempre» per uno strumento vale con qualsiasi parametro: non per quelli che
            // eseguono comandi, né per gli altri di Claude Code che possono toccare file.
            _ if name.starts_with("mcp__") || name == "WebSearch" => PermissionKind::Tool { name: tool_name(name), input: pretty(input) },
            // Fuori dalla sandbox è un'altra cosa: si vede per intero e si consente ogni volta.
            _ if !command.is_empty() && input["dangerouslyDisableSandbox"] != true => PermissionKind::Command { command: command.to_string() },
            _ => PermissionKind::Other { title: tool_name(name), detail: pretty(input) },
        }
    }

    fn answer(&mut self, id: &str, reply: Reply, io: &mut Io) {
        let Some(i) = self.requests.iter().position(|r| r.id == id) else { return };
        let Request { mut input, event, .. } = self.requests.remove(i);
        let response = match reply {
            Reply::Allow | Reply::AllowAll => json!({ "behavior": "allow", "updatedInput": input }),
            Reply::Answers { answers } => {
                let mut given = serde_json::Map::new();
                if let ChatEvent::Question { request } = &event {
                    for (q, a) in request.questions.iter().zip(&answers) {
                        given.insert(q.text.clone(), answer_text(a).into());
                    }
                }
                input["answers"] = Value::Object(given);
                json!({ "behavior": "allow", "updatedInput": input })
            }
            Reply::Approve { mode } => {
                self.mode = mode;
                // La scelta fatta sul piano è l'ultima.
                self.held_mode = None;
                let set_mode = json!({ "type": "setMode", "mode": mode_id(mode), "destination": "session" });
                json!({ "behavior": "allow", "updatedInput": input, "updatedPermissions": [set_mode] })
            }
            Reply::Deny { message } => {
                let mut why = match event {
                    ChatEvent::Question { .. } => "The user declined to answer the questions.",
                    ChatEvent::Plan { .. } => "The user did not approve the plan. Stay in plan mode.",
                    _ => "The user denied this action.",
                }
                .to_string();
                if let Some(m) = message.filter(|m| !m.trim().is_empty()) {
                    why.push_str(" The user said: ");
                    why.push_str(m.trim());
                }
                json!({ "behavior": "deny", "message": why })
            }
        };
        let response = json!({ "subtype": "success", "request_id": id, "response": response });
        io.send.push(json!({ "type": "control_response", "response": response }));
    }

    // ---------- notizie ----------

    fn system(&mut self, msg: &Value, io: &mut Io) {
        match text(msg, "subtype") {
            "init" => self.init(msg, io),
            "status" => {
                if let Some(mode) = mode_from(text(msg, "permissionMode")) {
                    self.note_mode(mode, io);
                }
                self.status((msg["status"] == "compacting").then_some("Riassumo la conversazione"), io);
            }
            "compact_boundary" => {
                self.compacted = true;
                self.status(None, io);
            }
            "api_retry" => self.status(Some("Il servizio non risponde: riprovo"), io),
            "task_progress" => {
                let id = text(msg, "tool_use_id");
                // Di un subagente si vedono già i passi, e la sua uscita è ciò che scrive.
                if self.uses.get(id).is_some_and(|t| !matches!(t.name.as_str(), "Agent" | "Task")) {
                    io.events.push(ChatEvent::StepOutput { id: id.to_string(), text: text(msg, "description").to_string(), replace: true });
                }
            }
            // Fine di un lavoro in secondo piano; per gli altri lo dice il risultato dello strumento.
            "task_notification" => {
                let id = text(msg, "tool_use_id");
                if self.background.remove(id) && !self.uses.contains_key(id) {
                    let status = match text(msg, "status") {
                        "failed" => StepStatus::Failed,
                        "stopped" | "killed" => StepStatus::Interrupted,
                        _ => StepStatus::Done,
                    };
                    io.events.push(ChatEvent::StepDone { id: id.to_string(), status, summary: None, output: None, exit_code: None });
                }
            }
            _ => {}
        }
    }

    fn status(&mut self, status: Option<&str>, io: &mut Io) {
        if status.is_some() || self.has_status {
            self.has_status = status.is_some();
            io.events.push(ChatEvent::Status { text: status.map(Into::into) });
        }
    }

    /// Dati della sessione, all'inizio di ogni turno.
    fn init(&mut self, msg: &Value, io: &mut Io) {
        let session = text(msg, "session_id");
        if !session.is_empty() && self.session.as_deref() != Some(session) {
            self.session = Some(session.to_string());
            io.events.push(ChatEvent::Session { id: self.session.clone(), title: None, version: None });
        }
        if let Some(mode) = mode_from(text(msg, "permissionMode")) {
            self.note_mode(mode, io);
        }
        let has = |list: &str, name: &str| msg[list].as_array().is_some_and(|l| l.iter().any(|n| n == name));
        let mut commands = self.commands.clone();
        for c in &mut commands {
            c.terminal |= has("terminal_slash_commands", &c.name);
            c.skill = has("skills", &c.name);
        }
        add_terminal(&mut commands, msg["terminal_slash_commands"].as_array().into_iter().flatten().filter_map(Value::as_str));
        super::aside::declare(&mut commands, Engine::Claude);
        if commands != self.commands {
            self.commands = commands.clone();
            io.events.push(ChatEvent::Commands { commands });
        }
    }

    fn limits(&self, info: &Value, io: &mut Io) {
        let windows = info["unifiedWindows"].as_object().into_iter().flatten();
        let limits: Vec<UsageLimit> = windows
            .filter_map(|(name, w)| {
                let name = match name.as_str() {
                    "five_hour" => "5h",
                    "seven_day" => "7d",
                    other => other,
                };
                Some(UsageLimit {
                    name: name.to_string(),
                    // Con una cifra decimale: 0.41 * 100 non è 41.
                    used_percent: (w["utilization"].as_f64()? * 1000.0).round() / 10.0,
                    resets_at: w["resetsAt"].as_u64().map(|s| s * 1000),
                })
            })
            .collect();
        if !limits.is_empty() {
            io.events.push(ChatEvent::Usage { usage: Usage { limits, ..Usage::default() } });
        }
    }

    fn relative(&self, path: &str) -> String {
        relative_path(&self.cwd, path)
    }
}

impl Adapter for Claude {
    fn holds(&self) -> bool {
        self.alarms || !self.background.is_empty()
    }

    fn customized(&self) -> bool {
        self.skill_overrides.values().any(|v| v == "off")
    }

    fn start(&mut self, io: &mut Io) {
        self.ask(Asked::Initialize, json!({ "subtype": "initialize", "hooks": null }), io);
    }

    fn message(&mut self, msg: Value, io: &mut Io) {
        let main = msg["parent_tool_use_id"].is_null();
        match text(&msg, "type") {
            "control_response" => self.response(&msg["response"], io),
            "control_request" => self.request(&msg, io),
            "control_cancel_request" => {
                let id = text(&msg, "request_id");
                if let Some(i) = self.requests.iter().position(|r| r.id == id) {
                    self.requests.remove(i);
                    io.events.push(ChatEvent::Answered { id: id.to_string(), reply: None, rule: None, auto: false });
                }
            }
            "system" => self.system(&msg, io),
            "stream_event" if main => self.stream(&msg["event"], io),
            "assistant" => self.assistant(&msg, io),
            "user" => self.tool_results(&msg, io),
            "rate_limit_event" => self.limits(&msg["rate_limit_info"], io),
            "result" => self.result(&msg, io),
            _ => {}
        }
        self.release_mode(io);
    }

    fn command(&mut self, cmd: ChatCommand, io: &mut Io) {
        match cmd {
            ChatCommand::Send { message } => match &self.phase {
                Phase::Starting => self.held.push(message),
                Phase::Ready => self.send(&message, io),
                Phase::Refused(error) => {
                    io.events.push(ChatEvent::Error { error: error.clone() });
                    io.events.push(ChatEvent::TurnEnded { end: TurnEnd::Failed });
                }
            },
            ChatCommand::Interrupt => self.interrupt(io),
            ChatCommand::Aside { text } => self.aside(text, io),
            ChatCommand::Answer { id, reply } => {
                self.answer(&id, reply, io);
                self.release_mode(io);
            }
            // La modalità vale subito, come nel terminale: serve proprio mentre l'agente lavora.
            ChatCommand::SetMode { mode } if matches!(self.phase, Phase::Ready) => self.set_mode(mode, io),
            cmd => {
                match &cmd {
                    ChatCommand::SetModel { model } => self.model = Some(model.clone()),
                    ChatCommand::SetEffort { effort } => self.effort = Some(effort.clone()),
                    ChatCommand::SetMode { mode } => self.mode = *mode,
                    _ => {}
                }
                self.deferred.push(cmd);
                if matches!(self.phase, Phase::Ready) && !self.in_turn {
                    self.apply_deferred(io);
                }
            }
        }
    }

    fn startup_limit(&self) -> Option<Duration> {
        Some(STARTUP)
    }

    fn ready(&self) -> bool {
        !matches!(self.phase, Phase::Starting)
    }

    fn timed_out(&mut self, io: &mut Io) {
        let error = ChatError::new(ErrorKind::Process, "Claude Code non risponde: prova ad aprirlo nel terminale");
        self.refuse(error, io);
    }

    fn exited(&mut self, stderr: &str, io: &mut Io) {
        if self.ready() {
            return;
        }
        // Fallito prima di presentarsi: il motivo è solo su stderr.
        if stderr.contains("unknown option") {
            self.refuse(version_error(stderr), io);
        } else if stderr.contains("No conversation found") {
            self.refuse(session_lost(stderr), io);
        }
    }
}

// ---------- traduzioni senza stato ----------

pub(super) fn text<'a>(v: &'a Value, key: &str) -> &'a str {
    v[key].as_str().unwrap_or_default()
}

/// Id che può essere un numero o una stringa.
pub(super) fn scalar(v: &Value) -> String {
    v.as_str().map_or_else(|| v.to_string(), Into::into)
}

pub(super) fn pretty(v: &Value) -> String {
    serde_json::to_string_pretty(v).unwrap_or_default()
}

pub(super) fn selected(model: Option<String>, effort: Option<String>, mode: Option<PermissionMode>) -> ChatEvent {
    ChatEvent::Selected { model, effort, mode }
}

fn is_supported(version: &str) -> bool {
    let mut parts = version.split(['.', '-', ' ']).map(|p| p.parse::<u32>());
    match (parts.next(), parts.next(), parts.next()) {
        (Some(Ok(a)), Some(Ok(b)), Some(Ok(c))) => (a, b, c) >= MIN_VERSION,
        _ => false,
    }
}

fn version_error(detail: &str) -> ChatError {
    ChatError::new(ErrorKind::Version, "Claude Code è troppo vecchio per le conversazioni: aggiornalo con «claude update»").detail(detail)
}

fn protocol_error(detail: &str) -> ChatError {
    let why = "Claude Code risponde in un formato che questa versione di Spritzer non conosce";
    ChatError::new(ErrorKind::Protocol, why).detail(detail)
}

fn auth_error(detail: &str) -> ChatError {
    ChatError::new(ErrorKind::Auth, "Accesso a Claude Code mancante o scaduto: aprilo nel terminale e usa /login").detail(detail)
}

pub(super) fn session_lost(detail: &str) -> ChatError {
    ChatError::new(ErrorKind::SessionLost, "La sessione da riprendere non esiste più").detail(detail)
}

/// Errore di un turno, dal codice della risposta, dallo stato HTTP e, se mancano, dalle parole.
fn turn_error(code: &str, status: Option<u64>, startup: &str, said: &str) -> ChatError {
    let lower = said.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| lower.contains(w));
    if startup == "resume_target_not_found" {
        session_lost(said)
    } else if code == "authentication_failed" || status == Some(401) || has(&["/login"]) {
        auth_error(said)
    } else if matches!(code, "rate_limit" | "billing_error") || status == Some(429) || has(&["limit reached", "usage limit", "hit your"]) {
        ChatError::new(ErrorKind::Limit, "Limite di utilizzo di Claude Code raggiunto").detail(said)
    } else {
        ChatError::new(ErrorKind::Other, "Claude Code si è fermato per un errore").detail(said)
    }
}

fn model_option(m: &Value) -> ModelOption {
    let efforts = m["supportedEffortLevels"].as_array().into_iter().flatten().filter_map(Value::as_str);
    ModelOption {
        id: text(m, "value").to_string(),
        name: text(m, "displayName").to_string(),
        description: m["description"].as_str().map(Into::into),
        resolved: m["resolvedModel"].as_str().filter(|r| !r.is_empty()).map(Into::into),
        efforts: efforts.map(|e| EffortOption { id: e.into(), name: e.into() }).collect(),
        ..ModelOption::default()
    }
}

fn slash_command(c: &Value) -> Option<SlashCommand> {
    let name = text(c, "name");
    // Quelli con `__` davanti sono interni.
    (!name.is_empty() && !name.starts_with("__")).then(|| SlashCommand {
        name: name.to_string(),
        description: text(c, "description").to_string(),
        hint: Some(text(c, "argumentHint").to_string()).filter(|h| !h.is_empty()),
        skill: false,
        terminal: false,
    })
}

/// Comandi di Claude Code che hanno senso solo nel suo terminale: la chat non li dichiara, ma chi
/// li scrive a mano va mandato là.
const TERMINAL_ONLY: [&str; 9] = ["login", "logout", "config", "permissions", "doctor", "terminal-setup", "resume", "vim", "theme"];

/// Aggiunge come solo da terminale i nomi che l'agente non ha dichiarato.
pub(super) fn add_terminal<'a>(commands: &mut Vec<SlashCommand>, names: impl Iterator<Item = &'a str>) {
    for name in names {
        if !commands.iter().any(|c| c.name == name) {
            commands.push(SlashCommand { name: name.to_string(), terminal: true, ..SlashCommand::default() });
        }
    }
}

/// Messaggio dell'utente: le immagini dentro, gli altri file come `@percorso`.
fn user_content(message: &UserMessage) -> Vec<Value> {
    let mut content = Vec::new();
    let mut words = message.text.clone();
    for a in &message.attachments {
        match image(a) {
            Some(block) => content.push(block),
            None => {
                if !words.is_empty() {
                    words.push('\n');
                }
                words.push_str(&format!("@\"{}\"", a.path));
            }
        }
    }
    // Blocco a sé, prima delle parole: Claude Code legge i comandi con la barra e il titolo
    // dall'ultimo blocco di testo.
    if let Some(context) = &message.context {
        content.push(json!({ "type": "text", "text": context }));
    }
    if !words.is_empty() {
        content.push(json!({ "type": "text", "text": words }));
    }
    content
}

fn image(a: &Attachment) -> Option<Value> {
    let data = image_data(a)?;
    Some(json!({ "type": "image", "source": { "type": "base64", "media_type": a.mime, "data": data } }))
}

/// Immagine da mandare nel messaggio, in base64. `None` se il formato non è fra quelli accettati, se
/// è troppo grande o se non si legge.
pub(super) fn image_data(a: &Attachment) -> Option<String> {
    use base64::Engine as _;
    if !matches!(a.mime.as_str(), "image/png" | "image/jpeg" | "image/gif" | "image/webp") {
        return None;
    }
    let size = std::fs::metadata(&a.path).ok()?.len();
    let bytes = (size > 0 && size <= MAX_IMAGE).then(|| std::fs::read(&a.path).ok()).flatten()?;
    Some(base64::engine::general_purpose::STANDARD.encode(bytes))
}

/// Strumenti che la chat mostra in altro modo (schede, elenco delle cose da fare) o che riguardano
/// solo il funzionamento interno.
fn has_own_view(name: &str) -> bool {
    matches!(
        name,
        "AskUserQuestion" | "ExitPlanMode" | "EnterPlanMode" | "TodoWrite" | "TaskCreate" | "TaskUpdate" | "TaskList" | "TaskGet" | "ToolSearch"
    )
}

/// `mcp__server__strumento` diventa `server/strumento`.
fn tool_name(name: &str) -> String {
    match name.strip_prefix("mcp__").and_then(|n| n.split_once("__")) {
        Some((server, tool)) => format!("{server}/{tool}"),
        None => name.to_string(),
    }
}

fn file_path(input: &Value) -> &str {
    input["file_path"].as_str().or(input["notebook_path"].as_str()).unwrap_or_default()
}

/// Percorso relativo alla cartella `cwd`, con le barre dritte. `None` se è fuori o è la cartella
/// stessa.
pub(super) fn inside(cwd: &str, path: &str) -> Option<String> {
    let (key, cwd) = (file_key(path), file_key(cwd));
    let rest = key.strip_prefix(cwd.trim_end_matches('/')).and_then(|r| r.strip_prefix('/'))?;
    // Le due chiavi sono lunghe quanto i percorsi: cambiano solo lettere ASCII e barre.
    (!rest.is_empty() && !rest.split('/').any(|p| p == "..")).then(|| path[path.len() - rest.len()..].replace('\\', "/"))
}

/// Percorso relativo alla cartella della conversazione, con le barre dritte; fuori resta com'è.
pub(super) fn relative_path(cwd: &str, path: &str) -> String {
    inside(cwd, path).unwrap_or_else(|| path.to_string())
}

/// Come [`relative_path`], nome usato dal motore ACP.
pub(super) fn relative(cwd: &str, path: &str) -> String {
    relative_path(cwd, path)
}

/// Contenuto di adesso di un file che sta per essere riscritto; `None` se non c'è, se è troppo grande
/// o se non è testo.
fn old_text(path: &str) -> Option<String> {
    let meta = std::fs::metadata(path).ok()?;
    (meta.is_file() && meta.len() <= MAX_OLD_TEXT).then(|| std::fs::read_to_string(path).ok()).flatten()
}

/// Il comando può lasciare la shell in un'altra cartella. Nel dubbio sì.
fn changes_folder(command: &str) -> bool {
    let words = command.split(|c: char| !c.is_alphanumeric() && c != '-');
    let moves = ["cd", "chdir", "pushd", "popd", "sl", "set-location", "push-location", "pop-location"];
    words.into_iter().any(|w| moves.iter().any(|m| w.eq_ignore_ascii_case(m)))
}

/// Parametri che cambiano ciò che succede e che la richiesta non mostra già, come `replace_all`.
fn unseen_params(what: &PermissionKind, input: &Value) -> Vec<String> {
    let seen: &[&str] = match what {
        PermissionKind::Edit { .. } => &["file_path", "notebook_path", "old_string", "new_string", "new_source", "content"],
        PermissionKind::Command { .. } => &["command", "description"],
        PermissionKind::Fetch { .. } => &["url"],
        PermissionKind::Tool { .. } | PermissionKind::Other { .. } => return Vec::new(),
    };
    let params = input.as_object().into_iter().flatten();
    params.filter(|(k, v)| !seen.contains(&k.as_str()) && !v.is_null() && **v != false).map(|(k, v)| format!("{k}: {}", scalar(v))).collect()
}

/// Forma con cui confrontare due percorsi, lunga quanto l'originale.
fn file_key(path: &str) -> String {
    path.replace('\\', "/").to_ascii_lowercase()
}

fn patch(hunks: &[Value]) -> FileDiff {
    let number = |v: &Value| v.as_u64().and_then(|n| u32::try_from(n).ok()).unwrap_or(1);
    let hunk = |h: &Value| Hunk {
        old_start: number(&h["oldStart"]),
        new_start: number(&h["newStart"]),
        // «\ No newline at end of file»
        lines: h["lines"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .filter(|l| !l.starts_with('\\'))
            .map(|l| DiffLine::from(l.to_string()))
            .collect(),
    };
    FileDiff { hunks: hunks.iter().map(hunk).collect() }
}

/// Uscita da mostrare: quella vera dei comandi e dei subagenti, altrimenti ciò che legge il modello.
fn tool_output(name: &str, content: &Value, result: &Value) -> String {
    let joined = |v: &Value| match v {
        Value::Array(parts) => parts.iter().filter_map(|p| p["text"].as_str()).collect::<Vec<_>>().join("\n"),
        v => v.as_str().unwrap_or_default().to_string(),
    };
    if let (Some(out), Some(err)) = (result["stdout"].as_str(), result["stderr"].as_str()) {
        let separator = if out.is_empty() || err.is_empty() || out.ends_with('\n') { "" } else { "\n" };
        return format!("{out}{separator}{err}");
    }
    if matches!(name, "Agent" | "Task") && result["content"].is_array() {
        return joined(&result["content"]);
    }
    let output = joined(content);
    let inner = output.strip_prefix("<tool_use_error>").and_then(|o| o.strip_suffix("</tool_use_error>"));
    inner.map(Into::into).unwrap_or(output)
}

fn todo_status(s: &str) -> TodoStatus {
    match s {
        "completed" => TodoStatus::Done,
        "in_progress" => TodoStatus::Active,
        _ => TodoStatus::Pending,
    }
}

fn todos(list: &Value) -> Vec<Todo> {
    let todo = |t: &Value| Todo { text: text(t, "content").to_string(), status: todo_status(text(t, "status")) };
    list.as_array().into_iter().flatten().map(todo).collect()
}

fn questions(input: &Value) -> Vec<Question> {
    let choice = |o: &Value| Choice { label: text(o, "label").to_string(), description: text(o, "description").to_string() };
    let question = |q: &Value| Question {
        id: String::new(),
        header: text(q, "header").to_string(),
        text: text(q, "question").to_string(),
        options: q["options"].as_array().into_iter().flatten().map(choice).collect(),
        multi: q["multiSelect"] == true,
    };
    input["questions"].as_array().into_iter().flatten().map(question).collect()
}

fn answer_text(a: &Answer) -> String {
    let own = a.text.as_deref().map(str::trim).filter(|t| !t.is_empty());
    a.choices.iter().map(String::as_str).chain(own).collect::<Vec<_>>().join(", ")
}

#[path = "claude_aside.rs"]
mod aside;

#[cfg(test)]
#[path = "claude_tests.rs"]
mod tests;
