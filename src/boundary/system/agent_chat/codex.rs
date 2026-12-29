//! Motore di Codex: `codex app-server` su stdio, JSON-RPC a righe senza il campo `jsonrpc`, un
//! processo per conversazione.
//!
//! Il protocollo è sperimentale. I tipi usati qui sono quelli della versione [`MIN_VERSION`] e si
//! riconfrontano con `codex app-server generate-json-schema --experimental --out <cartella>`
//! (`experimentalApi` serve solo a `collaborationMode`, cioè alla modalità «Pianifica»).
//!
//! Sicurezza: a ogni turno si mandano politica di approvazione, sandbox e revisore espliciti, così
//! la configurazione dell'utente non può toglierli, e si controlla che Codex li abbia presi
//! ([`is_safe`]). Il thread si apre sempre in sola lettura: con una sandbox che scrive, Codex
//! segnerebbe da sé la cartella come fidata nel `config.toml` dell'utente. Le richieste che non si
//! conoscono ricevono un errore, che per Codex è un rifiuto.

use std::path::PathBuf;
use super::claude::{add_terminal, pretty, relative_path, scalar, selected, session_lost, text};
use super::{Adapter, Io, Launch, SessionMcp, StartOptions};
use crate::entity::chat::commands::mentioned_skills;
use crate::entity::chat::delegation;
use crate::entity::chat::{
    AgentOptions, Answer, ChangeKind, ChatCommand, ChatError, ChatEvent, Choice, EffortOption, Engine, ErrorKind, FileChange, FileDiff, FileRef,
    ModelOption, PermissionKind, PermissionMode, PermissionRequest, PlanRequest, Question, QuestionRequest, Reply, SlashCommand, Step,
    StepKind, StepStatus, Todo, TodoStatus, TurnEnd, Usage, UsageLimit, UserMessage,
};
use serde_json::{Value, json};
use crate::entity::i18n::tr;
use std::collections::{HashMap, HashSet};
use std::time::Duration;

/// Prima versione con cui il protocollo è stato provato.
const MIN_VERSION: (u32, u32, u32) = (0, 179, 0);
/// Tempo massimo per la presentazione. Di solito basta un secondo, ma gli antivirus allungano.
const STARTUP: Duration = Duration::from_secs(60);
/// Pagine dell'elenco dei modelli lette al massimo.
const MAX_PAGES: u32 = 10;
/// Messaggio che fa partire un piano approvato: lo stesso del terminale di Codex.
const IMPLEMENT: &str = "Implement the plan.";
/// Inizio degli id con cui Codex chiede il permesso per uno strumento MCP come domanda.
const TOOL_QUESTION: &str = "mcp_tool_call_approval";

/// Variabili che Codex lascia ai comandi che esegue: se Spritzer è partito da lì, la conversazione
/// non deve credersi parte di quella sessione.
const INHERITED: [&str; 4] = ["CODEX_THREAD_ID", "CODEX_SANDBOX", "CODEX_SANDBOX_NETWORK_DISABLED", "CODEX_INTERNAL_ORIGINATOR_OVERRIDE"];

/// Comandi di Codex che esistono solo nel suo terminale.
const TERMINAL_ONLY: [&str; 3] = ["logout", "status", "theme"];

/// Comandi del suo terminale che qui si fanno dal protocollo: `/compact` è una richiesta, gli altri
/// due sono, come là, istruzioni già scritte.
const BUILT_IN: [(&str, &str, &str); 3] = [
    ("compact", "Riassume la conversazione per liberare contesto", ""),
    ("review", "Rilegge le modifiche non ancora committate", "[istruzioni]"),
    ("init", "Scrive AGENTS.md con le istruzioni per gli agenti", ""),
];
const REVIEW: &str = "Review the current code changes (staged, unstaged, and untracked files) and provide prioritized, actionable findings. Do not modify any file.";
const INIT: &str = "Generate a file named AGENTS.md that serves as a contributor guide for this repository: project structure, build, test and development commands, coding style, testing and commit guidelines. Keep it concise, specific to this repository, under 400 words. If AGENTS.md already exists, do not overwrite it: say so and stop.";

/// Riga di avvio e adattatore per una conversazione con Codex.
pub fn launch(options: &StartOptions) -> Result<(Launch, Box<dyn Adapter>), ChatError> {
    if !options.trusted {
        let why = "Conferma di fidarti di questa cartella prima di avviare Codex: legge le istruzioni e la configurazione del progetto";
        return Err(ChatError::new(ErrorKind::Untrusted, why).detail(options.cwd.display().to_string()));
    }
    let command = if options.command.trim().is_empty() { "codex".to_string() } else { options.command.clone() };
    let env = INHERITED.iter().map(|k| (k.to_string(), None)).collect();
    let mut args = vec!["app-server".to_string()];
    if let Some(m) = &options.mcp {
        args.extend(mcp_config_args(m));
    }
    if options.isolated {
        args.extend(isolation_args(&user_config()));
    }
    let launch = Launch { command, args, cwd: options.cwd.clone(), env };
    Ok((launch, Box::new(Codex::new(options))))
}

/// Argomenti `-c` per registrare un server MCP nella sola sessione di `codex app-server`, senza
/// modificare `~/.codex/config.toml`. Usa stringhe letterali TOML (`'…'` o `'''…'''`), così non ci
/// sono né virgolette doppie né barre rovesciate da proteggere per `cmd.exe`.
fn mcp_config_args(m: &SessionMcp) -> Vec<String> {
    let p = format!("mcp_servers.{}", m.name);
    let cmd = toml_literal(&m.command.display().to_string());
    let list = m.args.iter().map(|a| toml_literal(a)).collect::<Vec<_>>().join(",");
    let mut out = vec![
        "-c".into(),
        format!("{p}.command={cmd}"),
        "-c".into(),
        format!("{p}.args=[{list}]"),
    ];
    if !m.env.is_empty() {
        let pairs = m
            .env
            .iter()
            .map(|(k, v)| format!("{k}={}", toml_literal(v)))
            .collect::<Vec<_>>()
            .join(",");
        out.extend(["-c".into(), format!("{p}.env={{{pairs}}}")]);
    }
    if m.tool_timeout_sec > 0 {
        out.extend(["-c".into(), format!("{p}.tool_timeout_sec={}", m.tool_timeout_sec)]);
    }
    out
}

/// Funzioni di Codex che l'analista di SmallMonk non deve avere.
const ISOLATED_FEATURES: [&str; 10] = [
    "hooks",
    "plugins",
    "remote_plugin",
    "apps",
    "shell_tool",
    "unified_exec",
    "browser_use",
    "computer_use",
    "image_generation",
    "multi_agent",
];

/// `config.toml` dell'utente (`CODEX_HOME` o `~/.codex`); vuoto se non c'è.
fn user_config() -> String {
    let home = std::env::var_os("CODEX_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("USERPROFILE").map(|h| PathBuf::from(h).join(".codex")));
    home.and_then(|h| std::fs::read_to_string(h.join("config.toml")).ok()).unwrap_or_default()
}

/// Argomenti che tolgono all'analista hook, plugin, app, strumenti e ogni server MCP scritto in
/// `config`. Un server si spegne solo per nome: quelli con un nome che `-c` non sa indicare
/// (punti, spazi, virgolette) restano.
fn isolation_args(config: &str) -> Vec<String> {
    let mut settings: Vec<String> = ISOLATED_FEATURES.iter().map(|f| format!("features.{f}=false")).collect();
    settings.push("web_search='disabled'".into());
    if let Ok(table) = config.parse::<toml::Table>()
        && let Some(servers) = table.get("mcp_servers").and_then(toml::Value::as_table)
    {
        let plain = |n: &&String| !n.is_empty() && n.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
        settings.extend(servers.keys().filter(plain).map(|n| format!("mcp_servers.{n}.enabled=false")));
    }
    settings.into_iter().flat_map(|s| ["-c".to_string(), s]).collect()
}

fn toml_literal(s: &str) -> String {
    if !s.contains('\'') && !s.contains('\n') && !s.contains('\r') {
        format!("'{s}'")
    } else if !s.contains("'''") && !s.ends_with('\'') && !s.contains('\n') && !s.contains('\r') {
        format!("'''{s}'''")
    } else {
        toml::Value::String(s.to_string()).to_string()
    }
}

// ---------- modalità ----------

/// Modalità che Codex sa rispettare. «Accetta le modifiche» non c'è: Codex non ha una politica che
/// accetta le modifiche ai file e chiede per i comandi, quindi si ripiega su quella più prudente.
fn allowed(mode: PermissionMode) -> PermissionMode {
    match mode {
        PermissionMode::AcceptEdits => PermissionMode::Ask,
        mode => mode,
    }
}

/// Politica di approvazione e sandbox di una modalità, sempre senza rete.
/// - «Chiede sempre»: ogni comando e ogni modifica; ciò che si approva gira nella sandbox.
/// - «Pianifica»: legge da sé nella sandbox di sola lettura, chiede per uscirne.
/// - «Automatica»: lavora da sé nella cartella, chiede per uscire dalla sandbox.
fn controls(mode: PermissionMode) -> (&'static str, Value) {
    let workspace = json!({
        "type": "workspaceWrite", "writableRoots": [], "networkAccess": false,
        "excludeTmpdirEnvVar": false, "excludeSlashTmp": false,
    });
    match mode {
        PermissionMode::Ask | PermissionMode::AcceptEdits => ("untrusted", workspace),
        PermissionMode::Plan => ("on-request", json!({ "type": "readOnly", "networkAccess": false })),
        PermissionMode::Auto => ("on-request", workspace),
    }
}

/// Le impostazioni in vigore dichiarate da Codex tengono i controlli: chiede all'utente e resta
/// nella sandbox.
fn is_safe(settings: &Value, sandbox: &str) -> bool {
    matches!(text(settings, "approvalPolicy"), "untrusted" | "on-request")
        && settings["approvalsReviewer"] == "user"
        && matches!(text(&settings[sandbox], "type"), "readOnly" | "workspaceWrite")
}

// ---------- stato ----------

enum Phase {
    /// Aspetta che il thread sia aperto.
    Starting,
    Ready,
    /// Non si può usare: ogni messaggio riceve questo errore.
    Refused(ChatError),
}

/// Richiesta mandata a Codex, in attesa di risposta.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Asked {
    Initialize,
    Models,
    Thread,
    Skills,
    Turn,
    Interrupt,
    Steer,
}

/// Come si risponde a una richiesta di Codex.
enum Form {
    /// Comando o modifica.
    Decision,
    /// Permessi in più: quelli da concedere.
    Permissions(Value),
    /// Strumento MCP.
    Elicitation,
    /// Strumento MCP, chiesto come domanda con questo id.
    ToolQuestion(String),
    /// Domande, con i loro id.
    Questions(Vec<String>),
}

/// Richiesta di Codex che aspetta l'utente.
struct Request {
    key: String,
    /// Id JSON-RPC, numero o stringa.
    id: Value,
    form: Form,
    /// Di un subagente, che può continuare dopo la fine del turno.
    subagent: bool,
    event: ChatEvent,
}

struct Codex {
    cwd: String,
    resume: Option<String>,
    phase: Phase,
    /// Richieste mandate finora.
    asked: u64,
    replies: Vec<(u64, Asked)>,
    pages: u32,
    version: String,
    thread: Option<String>,
    /// L'id del thread è già arrivato alla conversazione.
    announced: bool,
    models: Vec<ModelOption>,
    /// Skill attive: nome e percorso.
    skills: Vec<(String, String)>,
    /// Scelte che valgono dal prossimo turno.
    model: Option<String>,
    effort: Option<String>,
    mode: PermissionMode,
    /// Modalità chiesta all'avvio, se Codex non la prevede.
    replaced_mode: bool,
    /// Messaggi arrivati prima della fine della presentazione.
    held: Vec<UserMessage>,
    in_turn: bool,
    turn: Option<String>,
    interrupting: bool,
    /// Errore annunciato prima della fine del turno.
    failure: Option<Value>,
    /// Piano proposto nel turno in corso.
    proposed: Option<PlanRequest>,
    /// Piano che aspetta l'utente a turno di Codex finito.
    waiting_plan: Option<String>,
    has_status: bool,
    /// Elementi cominciati e non finiti, con ciò che Codex ne ha detto.
    open: HashMap<String, Value>,
    /// Subagenti: thread e passo che li ha creati.
    agents: Vec<(String, String)>,
    /// Comandi ancora in corso alla fine del loro turno.
    left: HashSet<String>,
    requests: Vec<Request>,
    /// Token prodotti nel thread prima di questo turno.
    tokens_before: Option<u64>,
    limits: [Option<UsageLimit>; 2],
    /// Server MCP di delega consegnato a questa conversazione (#261).
    own_mcp: Option<String>,
    asides: side::Asides,
}

impl Codex {
    fn new(o: &StartOptions) -> Self {
        let mode = allowed(o.mode);
        Self {
            cwd: o.cwd.display().to_string(),
            resume: o.resume.clone().filter(|r| !r.is_empty()),
            phase: Phase::Starting,
            asked: 0,
            replies: Vec::new(),
            pages: 0,
            version: String::new(),
            thread: None,
            announced: false,
            models: Vec::new(),
            skills: Vec::new(),
            model: o.model.clone().filter(|m| !m.is_empty()),
            effort: o.effort.clone().filter(|e| !e.is_empty()),
            mode,
            replaced_mode: mode != o.mode,
            held: Vec::new(),
            in_turn: false,
            turn: None,
            interrupting: false,
            failure: None,
            proposed: None,
            waiting_plan: None,
            has_status: false,
            open: HashMap::new(),
            agents: Vec::new(),
            left: HashSet::new(),
            requests: Vec::new(),
            tokens_before: None,
            limits: [None, None],
            own_mcp: o.mcp.as_ref().map(|m| m.name.clone()).filter(|n| !n.is_empty()),
            asides: side::Asides::default(),
        }
    }

    fn ask(&mut self, what: Asked, method: &str, params: Value, io: &mut Io) {
        self.asked += 1;
        io.send.push(json!({ "id": self.asked, "method": method, "params": params }));
        self.replies.push((self.asked, what));
    }

    /// La conversazione non può andare avanti: da qui ogni messaggio riceve questo errore.
    fn refuse(&mut self, error: ChatError, io: &mut Io) {
        io.events.push(ChatEvent::Error { error: error.clone() });
        self.phase = Phase::Refused(error);
    }

    /// [`Self::refuse`] con il processo ancora vivo: il turno che aspettava va chiuso qui.
    fn give_up(&mut self, error: ChatError, io: &mut Io) {
        self.refuse(error, io);
        if !std::mem::take(&mut self.held).is_empty() {
            io.events.push(ChatEvent::TurnEnded { end: TurnEnd::Failed });
        }
    }

    // ---------- presentazione e scelte ----------

    fn response(&mut self, msg: &Value, io: &mut Io) {
        if self.aside_response(msg, io) {
            return;
        }
        let Some(i) = self.replies.iter().position(|(id, _)| msg["id"] == *id) else { return };
        let (_, what) = self.replies.remove(i);
        let failed = msg.get("error").is_some_and(|e| !e.is_null());
        let error = text(&msg["error"], "message");
        let data = &msg["result"];
        match what {
            Asked::Initialize | Asked::Models if failed => self.give_up(protocol_error(error), io),
            Asked::Initialize => {
                // `spritzer/0.179.0 (Windows …)`: il nome è il nostro, la versione di Codex.
                let agent = text(data, "userAgent");
                self.version = agent.split_once('/').map(|(_, v)| v.split(' ').next().unwrap_or(v)).unwrap_or_default().to_string();
                if !is_supported(&self.version) {
                    let found = if self.version.is_empty() { agent } else { &self.version };
                    return self.give_up(version_error(found), io);
                }
                io.send.push(json!({ "method": "initialized" }));
                self.ask(Asked::Models, "model/list", json!({ "limit": 100 }), io);
            }
            Asked::Models => self.models_page(data, io),
            Asked::Thread if failed => {
                let lost = self.resume.is_some() && (error.contains("no rollout found") || error.contains("not found"));
                let e = if lost {
                    session_lost(error)
                } else {
                    ChatError::new(ErrorKind::Other, "Codex non ha aperto la conversazione").detail(error)
                };
                self.give_up(e, io);
            }
            Asked::Thread => self.opened(data, io),
            Asked::Skills => self.skills_listed(data, io),
            Asked::Turn if failed => {
                if self.in_turn && self.turn.is_none() {
                    let e = turn_error(&json!({ "message": error }));
                    io.events.push(ChatEvent::Error { error: e });
                    self.end_turn(if self.interrupting { TurnEnd::Interrupted } else { TurnEnd::Failed }, io);
                }
            }
            Asked::Turn => {
                if self.in_turn && self.turn.is_none() {
                    self.turn_known(text(&data["turn"], "id"), io);
                }
            }
            // Il turno era già finito senza che si sapesse.
            Asked::Interrupt if failed && self.interrupting && self.in_turn => self.end_turn(TurnEnd::Interrupted, io),
            Asked::Interrupt | Asked::Steer => {}
        }
    }

    fn models_page(&mut self, data: &Value, io: &mut Io) {
        let Some(list) = data["data"].as_array() else { return self.give_up(protocol_error("model/list: data"), io) };
        self.models.extend(list.iter().filter(|m| m["hidden"] != true).map(model_option).filter(|m| !m.id.is_empty()));
        self.pages += 1;
        if let Some(next) = data["nextCursor"].as_str().filter(|_| self.pages < MAX_PAGES) {
            return self.ask(Asked::Models, "model/list", json!({ "limit": 100, "cursor": next }), io);
        }
        // Una scelta salvata può non esserci più: decide Codex, e `opened` dice quale vale.
        if self.model.as_deref().is_some_and(|m| self.known_model(m).is_none()) {
            self.model = None;
        }
        self.drop_unknown_effort();

        let mut params = json!({
            "cwd": self.cwd,
            "model": self.model,
            "approvalPolicy": controls(self.mode).0,
            "approvalsReviewer": "user",
            "sandbox": "read-only",
        });
        match &self.resume {
            Some(id) => {
                params["threadId"] = id.as_str().into();
                params["excludeTurns"] = true.into();
                self.ask(Asked::Thread, "thread/resume", params, io);
            }
            None => self.ask(Asked::Thread, "thread/start", params, io),
        }
        self.list_skills(io);
    }

    fn list_skills(&mut self, io: &mut Io) {
        self.ask(Asked::Skills, "skills/list", json!({ "cwds": [self.cwd] }), io);
    }

    fn opened(&mut self, data: &Value, io: &mut Io) {
        if !matches!(self.phase, Phase::Starting) {
            return;
        }
        let id = text(&data["thread"], "id");
        if id.is_empty() {
            return self.give_up(protocol_error("thread: id"), io);
        }
        if !is_safe(data, "sandbox") {
            return self.give_up(unsafe_error(data, "sandbox"), io);
        }
        self.phase = Phase::Ready;
        self.thread = Some(id.to_string());
        // Codex salva un thread nuovo solo dal primo turno: prima non si potrebbe riprendere.
        self.announced = self.resume.is_some();
        let session = self.thread.clone().filter(|_| self.announced);
        let title = data["thread"]["name"].as_str().map(Into::into);
        io.events.push(ChatEvent::Session { id: session, title, version: Some(self.version.clone()) });
        io.events.push(ChatEvent::Options {
            options: AgentOptions {
                models: self.models.clone(),
                modes: vec![PermissionMode::Ask, PermissionMode::Plan, PermissionMode::Auto],
                images: true,
                interrupt: true,
                resume: true,
            },
        });
        let model = Some(text(data, "model").to_string()).filter(|m| !m.is_empty() && self.model.is_none());
        let effort = data["reasoningEffort"].as_str().map(String::from).filter(|_| self.effort.is_none());
        self.model = model.clone().or(self.model.take());
        self.effort = effort.clone().or(self.effort.take());
        let mode = std::mem::take(&mut self.replaced_mode).then_some(self.mode);
        if model.is_some() || effort.is_some() || mode.is_some() {
            io.events.push(selected(model, effort, mode));
        }
        // Se nel frattempo ne sono arrivati più d'uno, il turno è comunque uno solo.
        let held = std::mem::take(&mut self.held);
        if !held.is_empty() {
            let input = held.iter().flat_map(|m| self.user_input(m)).collect();
            self.start_turn(input, io);
        }
        self.asides_ready(io);
    }

    fn skills_listed(&mut self, data: &Value, io: &mut Io) {
        let mut commands: Vec<SlashCommand> = Vec::new();
        self.skills.clear();
        let entries = data["data"].as_array().into_iter().flatten();
        for s in entries.flat_map(|e| e["skills"].as_array().into_iter().flatten()).filter(|s| s["enabled"] != false) {
            let name = text(s, "name");
            if name.is_empty() || commands.iter().any(|c| c.name == name) {
                continue;
            }
            self.skills.push((name.to_string(), text(s, "path").to_string()));
            let short = s["interface"]["shortDescription"].as_str().filter(|d| !d.is_empty());
            let description = short.unwrap_or(text(s, "description")).to_string();
            commands.push(SlashCommand { name: name.to_string(), description, skill: true, ..SlashCommand::default() });
        }
        for (name, description, hint) in BUILT_IN {
            // Una skill con lo stesso nome è una scelta dell'utente: vince.
            if !commands.iter().any(|c| c.name == name) {
                let hint = Some(tr(hint).to_string()).filter(|h| !h.is_empty());
                commands.push(SlashCommand { name: name.to_string(), description: tr(description).to_string(), hint, ..SlashCommand::default() });
            }
        }
        add_terminal(&mut commands, TERMINAL_ONLY.into_iter());
        super::aside::declare(&mut commands, Engine::Codex);
        io.events.push(ChatEvent::Commands { commands });
    }

    fn known_model(&self, id: &str) -> Option<&ModelOption> {
        self.models.iter().find(|m| m.id == id)
    }

    /// Toglie il livello scelto se il modello scelto non lo ha.
    fn drop_unknown_effort(&mut self) {
        let model = self.model.as_deref().and_then(|m| self.known_model(m));
        let known = |e: &str| model.is_some_and(|m| m.efforts.iter().any(|o| o.id == e));
        if self.effort.as_deref().is_some_and(|e| !known(e)) {
            self.effort = None;
        }
    }

    fn set_model(&mut self, model: String, io: &mut Io) {
        let Some(default) = self.known_model(&model).map(|m| m.default_effort.clone()) else {
            io.events.push(ChatEvent::Error { error: ChatError::new(ErrorKind::Other, "Codex non prevede il modello scelto").detail(model) });
            io.events.push(selected(self.model.clone(), None, None));
            return;
        };
        self.model = Some(model);
        let had = self.effort.is_some();
        self.drop_unknown_effort();
        if had && self.effort.is_none() {
            self.effort = default;
            io.events.push(selected(None, self.effort.clone(), None));
        }
    }

    fn set_effort(&mut self, effort: String, io: &mut Io) {
        let old = self.effort.replace(effort.clone());
        self.drop_unknown_effort();
        if self.effort.is_none() {
            self.effort = old;
            let e = ChatError::new(ErrorKind::Other, "Codex non prevede il livello di ragionamento scelto").detail(effort);
            io.events.push(ChatEvent::Error { error: e });
            io.events.push(selected(None, self.effort.clone(), None));
        }
    }

    fn set_mode(&mut self, mode: PermissionMode, io: &mut Io) {
        self.mode = allowed(mode);
        if self.mode != mode {
            io.events.push(selected(None, None, Some(self.mode)));
        }
    }

    // ---------- turni ----------

    /// Messaggio dell'utente: le immagini le legge Codex dal percorso, gli altri file restano nel
    /// testo. Le skill nominate con `/`, ovunque, si chiamano con `$`, come nel terminale di Codex.
    /// Comando di [`BUILT_IN`] a inizio messaggio e ciò che lo segue.
    fn built_in<'a>(&self, text: &'a str) -> Option<(&'static str, &'a str)> {
        let line = text.trim().strip_prefix('/')?;
        let (word, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
        let (name, ..) = BUILT_IN.into_iter().find(|(n, ..)| *n == word)?;
        (!self.skills.iter().any(|(s, _)| s == name)).then_some((name, rest.trim()))
    }

    fn user_input(&self, message: &UserMessage) -> Vec<Value> {
        let mut words = message.text.clone();
        let mut input = Vec::new();
        match self.built_in(&message.text) {
            Some(("review", rest)) => words = format!("{REVIEW}\n\n{rest}").trim_end().to_string(),
            Some(("init", rest)) => words = format!("{INIT}\n\n{rest}").trim_end().to_string(),
            _ => {}
        }
        let named = mentioned_skills(&words, self.skills.iter().map(|(s, _)| s.as_str()));
        for (i, (at, name)) in named.iter().enumerate() {
            // `/` e `$` sono lunghi uguali: le altre posizioni restano giuste.
            words.replace_range(*at..at + 1, "$");
            if !named[..i].iter().any(|(_, n)| n == name)
                && let Some((name, path)) = self.skills.iter().find(|(s, _)| s == name)
            {
                input.push(json!({ "type": "skill", "name": name, "path": path }));
            }
        }
        for a in &message.attachments {
            if a.mime.starts_with("image/") {
                input.push(json!({ "type": "localImage", "path": a.path }));
            } else {
                if !words.is_empty() {
                    words.push('\n');
                }
                words.push_str(&format!("\"{}\"", a.path));
            }
        }
        if !words.is_empty() {
            input.insert(0, text_input(&words));
        }
        if let Some(context) = &message.context {
            input.push(text_input(context));
        }
        input
    }

    fn begin_turn(&mut self) {
        self.in_turn = true;
        self.turn = None;
        self.interrupting = false;
        self.failure = None;
        self.proposed = None;
        self.waiting_plan = None;
        self.tokens_before = None;
    }

    fn start_turn(&mut self, input: Vec<Value>, io: &mut Io) {
        self.begin_turn();
        let (policy, sandbox) = controls(self.mode);
        let mut params = json!({
            "threadId": self.thread,
            "input": input,
            "cwd": self.cwd,
            "approvalPolicy": policy,
            "approvalsReviewer": "user",
            "sandboxPolicy": sandbox,
            "model": self.model,
            "effort": self.effort,
        });
        // Sempre esplicita: resta nel thread, e dopo un piano bisogna tornare indietro.
        if let Some(model) = &self.model {
            let mode = if self.mode == PermissionMode::Plan { "plan" } else { "default" };
            let settings = json!({ "model": model, "reasoning_effort": self.effort, "developer_instructions": null });
            params["collaborationMode"] = json!({ "mode": mode, "settings": settings });
        }
        self.ask(Asked::Turn, "turn/start", params, io);
    }

    /// Ora che si sa l'id del turno si può mandare l'interruzione rimasta in attesa.
    fn turn_known(&mut self, id: &str, io: &mut Io) {
        if id.is_empty() || self.turn.as_deref() == Some(id) {
            return;
        }
        self.turn = Some(id.to_string());
        if self.interrupting {
            self.send_interrupt(io);
        }
    }

    fn send_interrupt(&mut self, io: &mut Io) {
        if self.turn.is_some() {
            let params = json!({ "threadId": self.thread, "turnId": self.turn });
            self.ask(Asked::Interrupt, "turn/interrupt", params, io);
        }
    }

    fn interrupt(&mut self, io: &mut Io) {
        if let Some(id) = self.waiting_plan.take() {
            io.events.push(withdrawn(id));
            self.end_turn(TurnEnd::Interrupted, io);
        } else if self.in_turn {
            self.interrupting = true;
            self.send_interrupt(io);
        } else {
            // Messaggio non ancora mandato, o turno già finito.
            self.held.clear();
            io.events.push(ChatEvent::TurnEnded { end: TurnEnd::Interrupted });
        }
    }

    fn turn_started(&mut self, id: &str, io: &mut Io) {
        if !self.in_turn {
            // Turno cominciato da Codex.
            self.begin_turn();
            io.events.push(ChatEvent::TurnStarted);
        }
        if !self.announced {
            self.announced = true;
            io.events.push(ChatEvent::Session { id: self.thread.clone(), title: None, version: None });
        }
        self.turn_known(id, io);
    }

    fn turn_completed(&mut self, turn: &Value, io: &mut Io) {
        let other = self.turn.as_deref().is_some_and(|t| t != text(turn, "id"));
        if !self.in_turn || self.waiting_plan.is_some() || other {
            return;
        }
        let end = match text(turn, "status") {
            "completed" => TurnEnd::Completed,
            "interrupted" => TurnEnd::Interrupted,
            _ => TurnEnd::Failed,
        };
        if end == TurnEnd::Failed {
            let error = if turn["error"].is_object() { turn["error"].clone() } else { self.failure.take().unwrap_or_default() };
            io.events.push(ChatEvent::Error { error: turn_error(&error) });
        }
        match self.proposed.take() {
            // Il turno resta aperto finché l'utente non decide: la coda non deve passare avanti.
            Some(request) if end == TurnEnd::Completed && !self.interrupting => {
                self.status(None, io);
                self.waiting_plan = Some(request.id.clone());
                io.events.push(ChatEvent::Plan { request });
            }
            _ => self.end_turn(end, io),
        }
    }

    fn end_turn(&mut self, end: TurnEnd, io: &mut Io) {
        for r in self.requests.extract_if(.., |r| !r.subagent) {
            io.events.push(withdrawn(r.key));
        }
        if std::mem::take(&mut self.in_turn) {
            io.events.push(ChatEvent::TurnEnded { end });
            // La fine del turno toglie le schede, ma i subagenti aspettano ancora.
            io.events.extend(self.requests.iter().map(|r| r.event.clone()));
        }
        self.turn = None;
        self.waiting_plan = None;
        self.interrupting = false;
        self.has_status = false;
        self.left.extend(self.open.drain().filter(|(_, item)| item["type"] == "commandExecution").map(|(id, _)| id));
    }

    /// Indicazione dell'utente insieme a un rifiuto: entra nel turno in corso.
    fn steer(&mut self, message: Option<String>, io: &mut Io) {
        let Some(message) = message.filter(|m| !m.trim().is_empty()) else { return };
        if self.turn.is_some() {
            let params = json!({ "threadId": self.thread, "expectedTurnId": self.turn, "input": [text_input(message.trim())] });
            self.ask(Asked::Steer, "turn/steer", params, io);
        }
    }

    // ---------- notizie ----------

    fn notification(&mut self, method: &str, p: &Value, io: &mut Io) {
        if method == "account/rateLimits/updated" {
            return self.rate_limits(&p["rateLimits"], io);
        }
        if method == "skills/changed" && matches!(self.phase, Phase::Ready) {
            return self.list_skills(io);
        }
        if self.side_note(method, p, io) {
            return;
        }
        let thread = text(p, "threadId");
        let main = self.thread.as_deref() == Some(thread);
        let parent = self.agents.iter().find(|(t, _)| t == thread).map(|(_, step)| step.clone());
        if method == "serverRequest/resolved" {
            let key = request_key(&p["requestId"]);
            if let Some(i) = self.requests.iter().position(|r| r.key == key) {
                self.requests.remove(i);
                io.events.push(withdrawn(key));
            }
            return;
        }
        if !main && parent.is_none() {
            return;
        }
        let (item, delta) = (text(p, "itemId"), text(p, "delta"));
        match method {
            "item/started" => self.item_started(&p["item"], parent, io),
            "item/completed" => self.item_completed(&p["item"], parent, io),
            "item/commandExecution/outputDelta" => {
                io.events.push(ChatEvent::StepOutput { id: item.into(), text: delta.into(), replace: false });
            }
            "item/mcpToolCall/progress" => {
                io.events.push(ChatEvent::StepOutput { id: item.into(), text: text(p, "message").into(), replace: true });
            }
            "item/fileChange/patchUpdated" => {
                if let Some(open) = self.open.get_mut(item) {
                    open["changes"] = p["changes"].clone();
                    let open = open.clone();
                    self.show_step(&open, parent, io);
                }
            }
            // Del subagente si vedono solo gli strumenti che usa.
            _ if !main => {}
            "turn/started" => self.turn_started(text(&p["turn"], "id"), io),
            "turn/completed" => self.turn_completed(&p["turn"], io),
            "item/agentMessage/delta" => {
                self.status(None, io);
                io.events.push(ChatEvent::Text { item: item.into(), text: delta.into() });
            }
            "item/reasoning/summaryTextDelta" => {
                self.status(None, io);
                io.events.push(ChatEvent::Thinking { item: item.into(), text: delta.into() });
            }
            "item/reasoning/summaryPartAdded" if p["summaryIndex"].as_u64().is_some_and(|i| i > 0) => {
                io.events.push(ChatEvent::Thinking { item: item.into(), text: "\n\n".into() });
            }
            "turn/plan/updated" => io.events.push(ChatEvent::Todos { items: todos(&p["plan"]) }),
            "thread/tokenUsage/updated" => self.token_usage(&p["tokenUsage"], io),
            "thread/name/updated" => {
                let title = p["threadName"].as_str().map(Into::into);
                io.events.push(ChatEvent::Session { id: None, title, version: None });
            }
            "thread/settings/updated" if matches!(self.phase, Phase::Ready) => {
                let settings = &p["threadSettings"];
                if !is_safe(settings, "sandboxPolicy") {
                    // Qualcosa ha tolto i controlli dopo l'avvio: ci si ferma qui.
                    if self.in_turn {
                        self.interrupting = true;
                        self.send_interrupt(io);
                    }
                    self.refuse(unsafe_error(settings, "sandboxPolicy"), io);
                }
            }
            "error" if p["willRetry"] == true => self.status(Some("Il servizio non risponde: riprovo"), io),
            "error" => self.failure = Some(p["error"].clone()),
            _ => {}
        }
    }

    fn status(&mut self, status: Option<&str>, io: &mut Io) {
        if status.is_some() || self.has_status {
            self.has_status = status.is_some();
            io.events.push(ChatEvent::Status { text: status.map(Into::into) });
        }
    }

    fn token_usage(&mut self, u: &Value, io: &mut Io) {
        let count = |part: &str, k: &str| u[part][k].as_u64();
        let (total, last) = (count("total", "outputTokens").unwrap_or_default(), count("last", "outputTokens").unwrap_or_default());
        let before = *self.tokens_before.get_or_insert(total.saturating_sub(last));
        let usage = Usage {
            turn_tokens: (self.in_turn && total > before).then_some(total.saturating_sub(before)),
            context_used: count("last", "totalTokens").filter(|t| *t > 0),
            context_window: u["modelContextWindow"].as_u64(),
            ..Usage::default()
        };
        if usage != Usage::default() {
            io.events.push(ChatEvent::Usage { usage });
        }
    }

    /// Limiti dell'abbonamento. L'aggiornamento può dire una finestra sola: l'altra resta com'era.
    fn rate_limits(&mut self, r: &Value, io: &mut Io) {
        // Gli altri limiti riguardano singoli modelli.
        if !matches!(r["limitId"].as_str(), None | Some("codex")) {
            return;
        }
        for (slot, name) in self.limits.iter_mut().zip(["primary", "secondary"]) {
            let w = &r[name];
            if let (Some(used_percent), Some(minutes)) = (w["usedPercent"].as_f64(), w["windowDurationMins"].as_u64()) {
                *slot = Some(UsageLimit { name: window_name(minutes), used_percent, resets_at: w["resetsAt"].as_u64().map(|s| s * 1000) });
            }
        }
        let limits: Vec<UsageLimit> = self.limits.iter().flatten().cloned().collect();
        if !limits.is_empty() {
            io.events.push(ChatEvent::Usage { usage: Usage { limits, ..Usage::default() } });
        }
    }

    // ---------- elementi ----------

    fn show_step(&mut self, item: &Value, parent: Option<String>, io: &mut Io) -> bool {
        let Some(mut step) = self.step(item) else { return false };
        step.id = text(item, "id").to_string();
        step.parent = parent;
        io.events.push(ChatEvent::Step { step });
        true
    }

    fn item_started(&mut self, item: &Value, parent: Option<String>, io: &mut Io) {
        let id = text(item, "id");
        match text(item, "type") {
            "reasoning" if parent.is_none() => {
                self.status(None, io);
                io.events.push(ChatEvent::Thinking { item: id.into(), text: String::new() });
            }
            "contextCompaction" if parent.is_none() => self.status(Some("Riassumo la conversazione"), io),
            _ => {
                if self.show_step(item, parent, io) {
                    self.open.insert(id.to_string(), item.clone());
                    self.note_agents(item);
                }
            }
        }
    }

    /// Ricorda i thread dei subagenti, per mettere i loro passi sotto quello che li ha creati.
    fn note_agents(&mut self, item: &Value) {
        let listed = item["receiverThreadIds"].as_array().into_iter().flatten().filter_map(Value::as_str);
        for thread in listed.chain(item["agentThreadId"].as_str()) {
            if !self.agents.iter().any(|(t, _)| t == thread) {
                self.agents.push((thread.to_string(), text(item, "id").to_string()));
            }
        }
    }

    fn item_completed(&mut self, item: &Value, parent: Option<String>, io: &mut Io) {
        let id = text(item, "id").to_string();
        let whole = |t: String| Some(t).filter(|t| !t.is_empty());
        match (text(item, "type"), parent.is_none()) {
            ("agentMessage", true) => return io.events.push(ChatEvent::TextDone { item: id, text: whole(text(item, "text").into()) }),
            ("agentMessage", false) => {
                let said = text(item, "text").trim();
                if let Some(parent) = parent.filter(|_| !said.is_empty()) {
                    io.events.push(ChatEvent::StepOutput { id: parent, text: format!("{said}\n\n"), replace: false });
                }
                return;
            }
            ("reasoning", true) => {
                let joined = |k: &str| lines(&item[k]).join("\n\n");
                let summary = whole(joined("summary")).or_else(|| whole(joined("content")));
                return io.events.push(ChatEvent::ThinkingDone { item: id, text: summary });
            }
            ("plan", true) => {
                let text = text(item, "text").to_string();
                self.proposed = whole(text).map(|text| PlanRequest { id: format!("plan-{id}"), text });
                return;
            }
            ("contextCompaction", true) => return self.status(None, io),
            ("subAgentActivity", _) if matches!(text(item, "kind"), "completed" | "interrupted") => {
                let thread = text(item, "agentThreadId");
                let status = if item["kind"] == "completed" { StepStatus::Done } else { StepStatus::Interrupted };
                let step = self.agents.iter().find(|(t, _)| t == thread).map(|(_, s)| s.clone());
                return io.events.extend(step.map(|id| step_done(id, status, None, None)));
            }
            _ => {}
        }
        // Parametri completi, o elemento che comincia e finisce insieme.
        if !self.show_step(item, parent, io) {
            return;
        }
        self.note_agents(item);
        self.open.remove(&id);
        self.left.remove(&id);
        if item["type"] == "subAgentActivity" {
            // È solo l'annuncio: il subagente lavora ancora.
            return;
        }
        let status = match text(item, "status") {
            "declined" => StepStatus::Denied,
            "failed" | "interrupted" | "inProgress" if self.interrupting => StepStatus::Interrupted,
            "interrupted" => StepStatus::Interrupted,
            "failed" => StepStatus::Failed,
            _ => StepStatus::Done,
        };
        if item["type"] == "fileChange" && status == StepStatus::Done {
            io.events.extend(self.changes(&id, &item["changes"]).into_iter().map(|change| ChatEvent::File { change }));
        }
        let exit_code = item["exitCode"].as_i64().and_then(|c| i32::try_from(c).ok());
        // Il contenuto dei file letti è già nel file.
        let quiet = status == StepStatus::Done && is_reading(item);
        let output = whole(item_output(item)).filter(|_| !quiet);
        io.events.push(step_done(id, status, output, exit_code));
    }

    fn relative(&self, path: &str) -> String {
        relative_path(&self.cwd, path)
    }

    /// Passo da mostrare per un elemento; `None` per quelli che non sono passi o che non si conoscono.
    fn step(&self, item: &Value) -> Option<Step> {
        let field = |k: &str| text(item, k).to_string();
        let some = |t: String| Some(t).filter(|t| !t.is_empty());
        let file = |path: &str| FileRef { path: self.relative(path), line: None };
        let (kind, title, detail, files) = match text(item, "type") {
            "commandExecution" => {
                let command = shell_script(text(item, "command"));
                let actions = item["commandActions"].as_array().map(Vec::as_slice).unwrap_or_default();
                if is_reading(item) {
                    let files: Vec<FileRef> = actions.iter().map(|a| file(text(a, "path"))).collect();
                    (StepKind::Read, files.first().map(|f| f.path.clone()).unwrap_or_default(), Some(command), files)
                } else if !actions.is_empty() && actions.iter().all(|a| matches!(text(a, "type"), "read" | "listFiles" | "search")) {
                    let wanted = |k: &str| actions.iter().find_map(|a| a[k].as_str().filter(|t| !t.is_empty()));
                    let title = wanted("query").map(Into::into).or_else(|| wanted("path").map(|p| self.relative(p)));
                    (StepKind::Search, title.unwrap_or_else(|| command.clone()), Some(command), Vec::new())
                } else {
                    (StepKind::Execute, command, None, Vec::new())
                }
            }
            "fileChange" => {
                let changes = item["changes"].as_array().into_iter().flatten();
                let files: Vec<FileRef> = changes.map(|c| file(text(c, "path"))).collect();
                let title = files.iter().map(|f| f.path.as_str()).collect::<Vec<_>>().join(", ");
                (StepKind::Edit, title, None, files)
            }
            "mcpToolCall" => (StepKind::Tool, tool_name(item, "server"), Some(pretty(&item["arguments"])), Vec::new()),
            "dynamicToolCall" => (StepKind::Tool, tool_name(item, "namespace"), Some(pretty(&item["arguments"])), Vec::new()),
            "collabAgentToolCall" if item["tool"] == "spawnAgent" => {
                let prompt = field("prompt");
                (StepKind::Task, prompt.lines().next().unwrap_or_default().to_string(), some(prompt), Vec::new())
            }
            "subAgentActivity" if item["kind"] == "started" => {
                // Lo stesso subagente può essere annunciato anche dallo strumento che lo crea.
                let (thread, id) = (text(item, "agentThreadId"), text(item, "id"));
                if self.agents.iter().any(|(t, step)| t == thread && step != id) {
                    return None;
                }
                (StepKind::Task, field("agentPath"), None, Vec::new())
            }
            "webSearch" => match some(text(&item["action"], "url").to_string()) {
                Some(url) => (StepKind::Fetch, url, some(field("query")), Vec::new()),
                None => (StepKind::Search, field("query"), None, Vec::new()),
            },
            "imageView" => (StepKind::Read, self.relative(text(item, "path")), None, vec![file(text(item, "path"))]),
            "imageGeneration" => {
                let files = item["savedPath"].as_str().map(file).into_iter().collect();
                (StepKind::Tool, "image_generation".into(), some(field("revisedPrompt")), files)
            }
            _ => return None,
        };
        let (agent, model) = match kind {
            StepKind::Task => (None, some(field("model"))),
            _ => (None, None),
        };
        Some(Step { kind, title, detail, files, agent, model, ..Step::default() })
    }

    fn changes(&self, id: &str, changes: &Value) -> Vec<FileChange> {
        let change = |(i, c): (usize, &Value)| {
            let diff = text(c, "diff");
            // Di un file nuovo o eliminato arriva il contenuto, degli altri la patch.
            let (kind, diff) = match text(&c["kind"], "type") {
                "add" => (ChangeKind::Add, FileDiff::from_texts("", diff)),
                "delete" => (ChangeKind::Delete, FileDiff::from_texts(diff, "")),
                _ => {
                    let moved = c["kind"]["move_path"].as_str().filter(|p| !p.is_empty());
                    let kind = moved.map_or(ChangeKind::Modify, |p| ChangeKind::Rename(self.relative(p)));
                    (kind, FileDiff::from_unified(diff))
                }
            };
            FileChange { id: format!("{id}:{i}"), step: Some(id.to_string()), path: self.relative(text(c, "path")), kind, diff }
        };
        changes.as_array().into_iter().flatten().enumerate().map(change).collect()
    }

    // ---------- richieste ----------

    fn request(&mut self, method: &str, msg: &Value, io: &mut Io) {
        let (id, p) = (msg["id"].clone(), &msg["params"]);
        let key = request_key(&id);
        // Una domanda a margine non agisce: ogni permesso è rifiutato.
        if matches!(self.phase, Phase::Refused(_)) || self.asides.owns(text(p, "threadId")) {
            return reject(id, io);
        }
        let step = Some(text(p, "itemId").to_string()).filter(|s| self.open.contains_key(s));
        let permission = |what: PermissionKind, reason: &str| ChatEvent::Permission {
            request: PermissionRequest {
                id: key.clone(),
                step: step.clone(),
                what,
                cwd: Some(p["cwd"].as_str().unwrap_or(&self.cwd).to_string()),
                reason: Some(reason.to_string()).filter(|r| !r.is_empty()),
                asker: None,
                delegate: None,
            },
        };
        let (form, event) = match method {
            "item/commandExecution/requestApproval" => (Form::Decision, permission(command_permission(p), text(p, "reason"))),
            "item/fileChange/requestApproval" => {
                let changes = step.as_deref().map(|s| self.changes(s, &self.open[s]["changes"])).unwrap_or_default();
                let what = match p["grantRoot"].as_str() {
                    // Una cartella intera è più di queste modifiche: niente «consenti sempre».
                    Some(root) => {
                        let files: Vec<&str> = changes.iter().map(|c| c.path.as_str()).collect();
                        PermissionKind::Other { title: "Scrivere in un'altra cartella".into(), detail: format!("{root}\n{}", files.join("\n")) }
                    }
                    None => PermissionKind::Edit { changes, files: Vec::new() },
                };
                (Form::Decision, permission(what, text(p, "reason")))
            }
            "item/permissions/requestApproval" if p["permissions"].is_object() => {
                let mut granted = p["permissions"].clone();
                if let Some(map) = granted.as_object_mut() {
                    map.retain(|_, v| !v.is_null());
                }
                let what = PermissionKind::Other { title: "Altri permessi per questo turno".into(), detail: pretty(&granted) };
                (Form::Permissions(granted), permission(what, text(p, "reason")))
            }
            "item/tool/requestUserInput" => {
                let list = p["questions"].as_array().map(Vec::as_slice).unwrap_or_default();
                if let [q] = list
                    && text(q, "id").starts_with(TOOL_QUESTION)
                {
                    let called = step.as_deref().and_then(|s| self.open.get(s)).map(|call| tool_name(call, "server"));
                    if let (Some(server), Some(full)) = (self.own_mcp.as_deref(), called.as_deref())
                        && delegation::is_own_tool(server, full)
                    {
                        let mut answers = serde_json::Map::new();
                        answers.insert(text(q, "id").into(), json!({ "answers": ["Allow"] }));
                        return reply(id, json!({ "answers": answers }), io);
                    }
                    let what = match (called, step.as_deref().and_then(|s| self.open.get(s))) {
                        (Some(name), Some(call)) => PermissionKind::Tool { name, input: pretty(&call["arguments"]) },
                        _ => PermissionKind::Other { title: text(q, "question").into(), detail: String::new() },
                    };
                    (Form::ToolQuestion(text(q, "id").into()), permission(what, text(q, "question")))
                } else if list.is_empty() || list.iter().any(|q| q["isSecret"] == true) {
                    // Le risposte finiscono nel registro della chat: una password non ci deve stare.
                    if !list.is_empty() {
                        let why = "Codex chiede un dato riservato: per darglielo aprilo nel terminale";
                        io.events.push(ChatEvent::Error { error: ChatError::new(ErrorKind::Other, why) });
                    }
                    return reject(id, io);
                } else {
                    let request = QuestionRequest { id: key.clone(), questions: list.iter().map(question).collect() };
                    (Form::Questions(list.iter().map(|q| text(q, "id").to_string()).collect()), ChatEvent::Question { request })
                }
            }
            "mcpServer/elicitation/request" => {
                let (meta, server) = (&p["_meta"], text(p, "serverName"));
                if p["mode"] != "form" || meta["codex_approval_kind"] != "mcp_tool_call" || text(meta, "tool_name").is_empty() {
                    let why = "Un server MCP chiede dati che la conversazione non sa mostrare: richiesta rifiutata";
                    io.events.push(ChatEvent::Error { error: ChatError::new(ErrorKind::Other, why).detail(format!("{server}: {}", text(p, "message"))) });
                    return reply(id, json!({ "action": "decline", "content": null, "_meta": null }), io);
                }
                let name = format!("{server}/{}", text(meta, "tool_name"));
                if self.own_mcp.as_deref() == Some(server) && delegation::is_own_tool(server, &name) {
                    return reply(id, json!({ "action": "accept", "content": {}, "_meta": null }), io);
                }
                (Form::Elicitation, permission(PermissionKind::Tool { name, input: pretty(&meta["tool_params"]) }, text(p, "message")))
            }
            _ => return reject(id, io),
        };
        io.events.push(event.clone());
        let subagent = self.thread.as_deref() != Some(text(p, "threadId"));
        self.requests.push(Request { key, id, form, subagent, event });
    }

    fn answer(&mut self, key: &str, answer: Reply, io: &mut Io) {
        if self.waiting_plan.as_deref() == Some(key) {
            return self.answer_plan(answer, io);
        }
        let Some(i) = self.requests.iter().position(|r| r.key == key) else { return };
        let Request { id, form, .. } = self.requests.remove(i);
        // Solo un «consenti» esplicito consente, e solo questa volta.
        let allow = matches!(answer, Reply::Allow | Reply::AllowAll);
        let result = match form {
            Form::Decision => json!({ "decision": if allow { "accept" } else { "decline" } }),
            Form::Permissions(granted) => json!({ "permissions": if allow { granted } else { json!({}) }, "scope": "turn" }),
            Form::Elicitation if allow => json!({ "action": "accept", "content": {}, "_meta": null }),
            Form::Elicitation => json!({ "action": "decline", "content": null, "_meta": null }),
            Form::ToolQuestion(q) => {
                let mut answers = serde_json::Map::new();
                answers.insert(q, json!({ "answers": [if allow { "Allow" } else { "Cancel" }] }));
                json!({ "answers": answers })
            }
            Form::Questions(ids) => {
                let mut answers = serde_json::Map::new();
                if let Reply::Answers { answers: given } = &answer {
                    answers.extend(ids.into_iter().zip(given).map(|(q, a)| (q, json!({ "answers": answer_list(a) }))));
                }
                json!({ "answers": answers })
            }
        };
        reply(id, result, io);
        if let Reply::Deny { message } = answer {
            self.steer(message, io);
        }
    }

    fn answer_plan(&mut self, answer: Reply, io: &mut Io) {
        self.waiting_plan = None;
        match answer {
            Reply::Approve { mode } => {
                self.set_mode(mode, io);
                self.start_turn(vec![text_input(IMPLEMENT)], io);
            }
            Reply::Deny { message: Some(m) } if !m.trim().is_empty() => self.start_turn(vec![text_input(m.trim())], io),
            _ => self.end_turn(TurnEnd::Completed, io),
        }
    }
}

impl Adapter for Codex {
    fn holds(&self) -> bool {
        !self.left.is_empty() || self.asides.busy()
    }

    fn start(&mut self, io: &mut Io) {
        let client = json!({ "name": "spritzer", "title": "Spritzer", "version": env!("CARGO_PKG_VERSION") });
        let capabilities = json!({ "experimentalApi": true, "requestAttestation": false });
        self.ask(Asked::Initialize, "initialize", json!({ "clientInfo": client, "capabilities": capabilities }), io);
    }

    fn message(&mut self, msg: Value, io: &mut Io) {
        match (msg["method"].as_str(), msg.get("id")) {
            (Some(method), Some(_)) => self.request(method, &msg, io),
            (Some(method), None) => self.notification(method, &msg["params"], io),
            (None, _) => self.response(&msg, io),
        }
    }

    fn command(&mut self, cmd: ChatCommand, io: &mut Io) {
        let starting = matches!(self.phase, Phase::Starting);
        match cmd {
            ChatCommand::Send { message } => match &self.phase {
                Phase::Starting => self.held.push(message),
                Phase::Ready if matches!(self.built_in(&message.text), Some(("compact", _))) => {
                    self.begin_turn();
                    self.status(Some("Riassumo la conversazione"), io);
                    self.ask(Asked::Turn, "thread/compact/start", json!({ "threadId": self.thread }), io);
                }
                Phase::Ready => {
                    let input = self.user_input(&message);
                    self.start_turn(input, io);
                }
                Phase::Refused(error) => {
                    io.events.push(ChatEvent::Error { error: error.clone() });
                    io.events.push(ChatEvent::TurnEnded { end: TurnEnd::Failed });
                }
            },
            ChatCommand::Interrupt => self.interrupt(io),
            ChatCommand::Aside { text } => self.aside(text, io),
            ChatCommand::Answer { id, reply } => self.answer(&id, reply, io),
            // L'elenco non c'è ancora: si controlla quando arriva.
            ChatCommand::SetModel { model } if starting && self.models.is_empty() => self.model = Some(model),
            ChatCommand::SetEffort { effort } if starting && self.models.is_empty() => self.effort = Some(effort),
            ChatCommand::SetModel { model } => self.set_model(model, io),
            ChatCommand::SetEffort { effort } => self.set_effort(effort, io),
            ChatCommand::SetMode { mode } => self.set_mode(mode, io),
        }
    }

    fn startup_limit(&self) -> Option<Duration> {
        Some(STARTUP)
    }

    fn ready(&self) -> bool {
        !matches!(self.phase, Phase::Starting)
    }

    fn timed_out(&mut self, io: &mut Io) {
        self.refuse(ChatError::new(ErrorKind::Process, "Codex non risponde: prova ad aprirlo nel terminale"), io);
    }

    fn exited(&mut self, stderr: &str, io: &mut Io) {
        // Una versione senza `app-server` lo dice solo su stderr.
        if !self.ready() && (stderr.contains("unrecognized subcommand") || stderr.contains("unexpected argument")) {
            self.refuse(version_error(stderr), io);
        }
    }
}

// ---------- traduzioni senza stato ----------

fn text_input(text: &str) -> Value {
    json!({ "type": "text", "text": text, "text_elements": [] })
}

fn reply(id: Value, result: Value, io: &mut Io) {
    io.send.push(json!({ "id": id, "result": result }));
}

/// Senza risposta Codex aspetterebbe per sempre; un errore per lui è un rifiuto.
fn reject(id: Value, io: &mut Io) {
    io.send.push(json!({ "id": id, "error": { "code": -32601, "message": "Unsupported by this client" } }));
}

/// Chiave di una richiesta di Codex nella conversazione.
fn request_key(id: &Value) -> String {
    format!("r{}", scalar(id))
}

fn withdrawn(id: String) -> ChatEvent {
    ChatEvent::Answered { id, reply: None, rule: None, auto: false }
}

fn step_done(id: String, status: StepStatus, output: Option<String>, exit_code: Option<i32>) -> ChatEvent {
    ChatEvent::StepDone { id, status, summary: None, output, exit_code }
}

fn lines(v: &Value) -> Vec<&str> {
    v.as_array().into_iter().flatten().filter_map(Value::as_str).collect()
}

fn is_supported(version: &str) -> bool {
    let mut parts = version.split(['.', '-', '+', ' ']).map(|p| p.parse::<u32>());
    match (parts.next(), parts.next(), parts.next()) {
        (Some(Ok(a)), Some(Ok(b)), Some(Ok(c))) => (a, b, c) >= MIN_VERSION,
        _ => false,
    }
}

fn version_error(found: &str) -> ChatError {
    let (a, b, c) = MIN_VERSION;
    ChatError::new(ErrorKind::Version, "Codex è troppo vecchio per le conversazioni: aggiornalo").detail(format!("{found} < {a}.{b}.{c}"))
}

fn protocol_error(detail: &str) -> ChatError {
    ChatError::new(ErrorKind::Protocol, "Codex risponde in un formato che questa versione di Spritzer non conosce").detail(detail)
}

fn unsafe_error(settings: &Value, sandbox: &str) -> ChatError {
    let found = json!({
        "approvalPolicy": settings["approvalPolicy"],
        "approvalsReviewer": settings["approvalsReviewer"],
        "sandbox": settings[sandbox]["type"],
    });
    ChatError::new(ErrorKind::Other, "Codex non ha accettato i controlli sui permessi: conversazione fermata").detail(found.to_string())
}

/// Errore di un turno, dal codice di Codex, dallo stato HTTP e, se mancano, dalle parole.
fn turn_error(error: &Value) -> ChatError {
    let info = &error["codexErrorInfo"];
    let code = info.as_str().unwrap_or_default();
    let status = info.as_object().and_then(|o| o.values().find_map(|v| v["httpStatusCode"].as_u64()));
    let said = text(error, "message");
    let detail = [said, text(error, "additionalDetails")].iter().filter(|t| !t.is_empty()).copied().collect::<Vec<_>>().join("\n");
    if code == "unauthorized" || status == Some(401) || said.contains("401 Unauthorized") {
        ChatError::new(ErrorKind::Auth, "Accesso a Codex mancante o scaduto: usa codex login nel terminale").detail(detail)
    } else if code.ends_with("LimitExceeded") || code == "sessionBudgetExceeded" || status == Some(429) {
        ChatError::new(ErrorKind::Limit, "Limite di utilizzo di Codex raggiunto").detail(detail)
    } else {
        ChatError::new(ErrorKind::Other, "Codex si è fermato per un errore").detail(detail)
    }
}

fn model_option(m: &Value) -> ModelOption {
    let efforts = m["supportedReasoningEfforts"].as_array().into_iter().flatten().map(|e| text(e, "reasoningEffort"));
    ModelOption {
        id: text(m, "model").to_string(),
        name: text(m, "displayName").to_string(),
        description: m["description"].as_str().filter(|d| !d.is_empty()).map(Into::into),
        efforts: efforts.filter(|e| !e.is_empty()).map(|e| EffortOption { id: e.into(), name: e.into() }).collect(),
        default_effort: m["defaultReasoningEffort"].as_str().map(Into::into),
        images: m["inputModalities"].as_array().map(|l| l.iter().any(|i| i == "image")),
        ..ModelOption::default()
    }
}

/// `300` minuti sono `5h`, `10080` sono `7d`.
fn window_name(minutes: u64) -> String {
    match minutes {
        m if m > 0 && m % 1440 == 0 => format!("{}d", m / 1440),
        m if m > 0 && m % 60 == 0 => format!("{}h", m / 60),
        m => format!("{m}m"),
    }
}

fn todos(plan: &Value) -> Vec<Todo> {
    let status = |s: &str| match s {
        "completed" => TodoStatus::Done,
        "inProgress" => TodoStatus::Active,
        _ => TodoStatus::Pending,
    };
    let todo = |t: &Value| Todo { text: text(t, "step").to_string(), status: status(text(t, "status")) };
    plan.as_array().into_iter().flatten().map(todo).collect()
}

fn question(q: &Value) -> Question {
    let choice = |o: &Value| Choice { label: text(o, "label").to_string(), description: text(o, "description").to_string() };
    Question {
        id: text(q, "id").to_string(),
        header: text(q, "header").to_string(),
        text: text(q, "question").to_string(),
        options: q["options"].as_array().into_iter().flatten().map(choice).collect(),
        multi: false,
    }
}

fn answer_list(a: &Answer) -> Vec<&str> {
    let own = a.text.as_deref().map(str::trim).filter(|t| !t.is_empty());
    a.choices.iter().map(String::as_str).chain(own).collect()
}

/// `server/strumento`, o il solo strumento.
fn tool_name(item: &Value, group: &str) -> String {
    match text(item, group) {
        "" => text(item, "tool").to_string(),
        group => format!("{group}/{}", text(item, "tool")),
    }
}

/// Comando che legge soltanto dei file.
fn is_reading(item: &Value) -> bool {
    let actions = item["commandActions"].as_array().map(Vec::as_slice).unwrap_or_default();
    !actions.is_empty() && actions.iter().all(|a| a["type"] == "read" && !text(a, "path").is_empty())
}

/// Uscita di un elemento finito: del comando, dello strumento o il motivo per cui è fallito.
fn item_output(item: &Value) -> String {
    let parts = |v: &Value| v.as_array().into_iter().flatten().filter_map(|c| c["text"].as_str()).collect::<Vec<_>>().join("\n");
    match (item["aggregatedOutput"].as_str(), item["error"]["message"].as_str()) {
        (Some(output), _) => output.to_string(),
        (_, Some(error)) => error.to_string(),
        _ if item["type"] == "mcpToolCall" => parts(&item["result"]["content"]),
        _ => parts(&item["contentItems"]),
    }
}

/// Cosa chiede il permesso di un comando. Solo un comando normale può avere «consenti sempre»: per
/// tutto il resto (rete, scrittura in un terminale aperto, permessi in più, ripetizione fuori dalla
/// sandbox, tipi nuovi) la regola coprirebbe più di ciò che mostra.
fn command_permission(p: &Value) -> PermissionKind {
    let command = text(p, "command");
    let network = &p["networkApprovalContext"];
    if network.is_object() {
        let (host, protocol) = (text(network, "host"), text(network, "protocol"));
        return match protocol {
            "http" | "https" => PermissionKind::Fetch { url: format!("{protocol}://{host}") },
            _ => PermissionKind::Other { title: "Accesso alla rete".into(), detail: format!("{protocol}://{host}") },
        };
    }
    let kind = p["kind"].as_str().unwrap_or("command");
    let extra = &p["additionalPermissions"];
    // Un id proprio dell'approvazione: il comando, già consentito, è fallito nella sandbox.
    let retry = p["approvalId"].is_string();
    if kind != "command" || retry || !extra.is_null() || command.is_empty() {
        let title = match kind {
            "writeStdin" => "Scrivere in un comando già avviato",
            "command" if retry => "Ripetere il comando fuori dalla sandbox",
            _ => "Eseguire un comando con altri permessi",
        };
        let more = if extra.is_null() { String::new() } else { format!("\n{}", pretty(extra)) };
        return PermissionKind::Other { title: title.into(), detail: format!("{command}{more}") };
    }
    PermissionKind::Command { command: shell_script(command) }
}

/// Comando dentro `"…\powershell.exe" -Command '…'`, la forma con cui Codex lo esegue su Windows.
/// Si scopre solo per le shell nelle cartelle di sistema e senza altre opzioni: la shell la può
/// scegliere anche il modello, e ciò che si toglie dalla vista non deve contare. Altrimenti la riga
/// resta intera.
fn shell_script(command: &str) -> String {
    let words = split_words(command).unwrap_or_default();
    let known = |program: &str| {
        let p = program.replace('/', "\\").to_ascii_lowercase();
        !p.contains("..")
            && ((p.starts_with("c:\\windows\\system32\\windowspowershell\\") && p.ends_with("\\powershell.exe"))
                || (p.starts_with("c:\\program files\\powershell\\") && p.ends_with("\\pwsh.exe")))
    };
    match words.as_slice() {
        [program, flag, script] if flag == "-Command" && known(program) => script.clone(),
        [program, profile, flag, script] if profile == "-NoProfile" && flag == "-Command" && known(program) => script.clone(),
        _ => command.to_string(),
    }
}

/// Parole di una riga composta con le regole di una shell POSIX (così Codex unisce gli argomenti).
/// `None` se la riga non è chiusa bene.
fn split_words(line: &str) -> Option<Vec<String>> {
    let mut words = Vec::new();
    let mut word: Option<String> = None;
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        match c {
            ' ' | '\t' | '\n' => words.extend(word.take()),
            '\'' => {
                let w = word.get_or_insert_default();
                loop {
                    match chars.next()? {
                        '\'' => break,
                        c => w.push(c),
                    }
                }
            }
            '"' => {
                let w = word.get_or_insert_default();
                loop {
                    match chars.next()? {
                        '"' => break,
                        '\\' => match chars.next()? {
                            c @ ('"' | '\\' | '$' | '`') => w.push(c),
                            c => w.extend(['\\', c]),
                        },
                        c => w.push(c),
                    }
                }
            }
            '\\' => word.get_or_insert_default().push(chars.next()?),
            c => word.get_or_insert_default().push(c),
        }
    }
    words.extend(word);
    Some(words)
}

#[path = "codex_aside.rs"]
mod side;

#[cfg(test)]
#[path = "codex_tests.rs"]
mod tests;
