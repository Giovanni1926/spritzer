//! Motore per gli agenti che parlano [Agent Client Protocol](https://agentclientprotocol.com):
//! JSON-RPC a righe su stdin e stdout, un processo e una sessione per conversazione.
//!
//! Qui c'è solo ciò che è uguale per tutti; ciò che cambia da un agente all'altro sta nel suo
//! [`Profile`] (`opencode.rs`). Una funzione che l'agente non dichiara non si offre.
//!
//! Regole che valgono per ogni agente:
//! - si usano solo le modalità elencate nel [`Profile`]: una senza controlli non si sceglie mai,
//!   nemmeno se l'agente la dichiara o ci parte dentro;
//! - ogni permesso diventa un [`ChatEvent::Permission`] e si risponde solo «consenti una volta», mai
//!   «sempre»: quello lo salverebbe l'agente, per tutto il progetto;
//! - a una richiesta che non si conosce si risponde con un errore. Spritzer non dichiara file e
//!   terminale (`fs`, `terminal`): l'agente usa i suoi strumenti, che passano dai permessi, e una
//!   lettura o scrittura chiesta lo stesso a Spritzer si rifiuta.

use super::claude::{add_terminal, image_data, inside, relative};
use super::{Adapter, Io, Launch, SessionMcp, StartOptions};
use crate::entity::chat::delegation;
use crate::entity::chat::{
    AgentOptions, Answer, Attachment, ChangeKind, ChatCommand, ChatError, ChatEvent, Choice, EffortOption, Engine, ErrorKind, FileChange,
    FileDiff, FileRef, ModelOption, PermissionKind, PermissionMode, PermissionRequest, Question, QuestionRequest, Reply, SlashCommand, Step,
    StepKind, StepStatus, Todo, TodoStatus, TurnEnd, Usage, UserMessage,
};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::time::Duration;

/// Versione del protocollo parlata qui.
const PROTOCOL: u64 = 1;
/// Tempo massimo fino alla sessione pronta: opencode ci mette circa 3 secondi, ma la prima volta
/// può scaricare i suoi plugin.
const STARTUP: Duration = Duration::from_secs(60);
/// Codice JSON-RPC di ACP per «serve l'accesso».
const AUTH_REQUIRED: i64 = -32000;
const METHOD_NOT_FOUND: i64 = -32601;

/// Strumenti dell'agente da non mostrare come gli altri.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Special {
    /// Elenco delle cose da fare (`todos`: `content`, `status`).
    Todos,
    /// Ha già la sua scheda (domande).
    Hidden,
    /// Subagente.
    Task,
    /// Non tocca file e non esegue comandi: si può consentire sempre, con qualsiasi parametro.
    Harmless,
}

/// Ciò che distingue un agente ACP dagli altri.
pub struct Profile {
    pub engine: Engine,
    /// Comando se la configurazione è vuota, e argomenti che avviano il server ACP.
    pub program: &'static str,
    pub args: &'static [&'static str],
    /// Opzioni che spengono i permessi: con una di queste nel comando dell'utente non si parte.
    pub refused_args: &'static [&'static str],
    /// Prima versione provata.
    pub min_version: (u32, u32, u32),
    /// Frasi per cartella non fidata, versione vecchia e accesso mancante.
    pub untrusted: &'static str,
    pub too_old: &'static str,
    pub sign_in: &'static str,
    /// Variabili del processo, comprese le regole sui permessi. Un errore ferma l'avvio.
    pub env: fn() -> Result<Vec<(String, Option<String>)>, ChatError>,
    /// Modalità dell'agente che si possono usare, con il loro id. Senza una voce per
    /// [`PermissionMode::AcceptEdits`] l'agente resta in «Chiede sempre» e alle modifiche dentro la
    /// cartella risponde Spritzer.
    pub modes: &'static [(PermissionMode, &'static str)],
    /// I permessi si chiedono in qualunque modalità (li impone [`Self::env`]): vanno bene anche
    /// quelle create dall'utente, e un agente che non ne ha.
    pub any_mode: bool,
    /// Ogni modifica a un file deve chiedere: se una avviene senza, le regole non valgono più e la
    /// conversazione si ferma.
    pub edits_ask: bool,
    /// File di configurazione dell'agente: «Accetta le modifiche» non li copre.
    pub protected: &'static [&'static str],
    /// Il nome dei modelli è «Fornitore / Modello».
    pub provider_in_name: bool,
    pub tools: &'static [(&'static str, Special)],
    /// Comandi che esistono solo nel terminale dell'agente: non li dichiara il protocollo, ma chi
    /// li scrive a mano nella chat va mandato nel terminale. Si aggiungono solo se l'agente non li
    /// dichiara già.
    pub terminal_commands: &'static [&'static str],
    /// Il comando ha `mcp enable` e `mcp disable`, oltre a `mcp list`.
    pub mcp_switch: bool,
    /// Chiavi di `_meta`: aggiornamento di un subagente, nuovo tentativo in corso.
    pub child_meta: &'static str,
    pub retry_meta: &'static str,
}

/// Riga di avvio e adattatore per una conversazione con l'agente di `profile`.
pub fn launch(profile: &'static Profile, options: &StartOptions) -> Result<(Launch, Box<dyn Adapter>), ChatError> {
    if !options.trusted {
        return Err(ChatError::new(ErrorKind::Untrusted, profile.untrusted).detail(options.cwd.display().to_string()));
    }
    let command = if options.command.trim().is_empty() { profile.program.to_string() } else { options.command.clone() };
    let refused = command.split_whitespace().map(|w| w.trim_matches('"')).find(|w| {
        let name = w.split('=').next().unwrap_or(w);
        profile.refused_args.contains(&name)
    });
    if let Some(arg) = refused {
        let why = "Il comando dell'agente contiene un'opzione che salta i permessi: toglila dalle impostazioni";
        return Err(ChatError::new(ErrorKind::Other, why).detail(arg));
    }
    let mut args: Vec<String> = profile.args.iter().map(|a| a.to_string()).collect();
    let mut env = (profile.env)()?;
    if options.isolated {
        match profile.engine {
            Engine::Copilot => super::copilot::isolate(&mut args, &mut env),
            Engine::Opencode => super::opencode::isolate(&mut env),
            // Antigravity non ha un modo documentato per escludere le personalizzazioni.
            _ => {}
        }
    }
    Ok((Launch { command, args, cwd: options.cwd.clone(), env }, Box::new(Acp::new(profile, options))))
}

// ---------- stato ----------

enum Phase {
    /// Presentazione, sessione e prime scelte.
    Starting,
    Ready,
    /// Non si può usare: ogni messaggio riceve questo errore.
    Refused(ChatError),
}

/// Richiesta mandata all'agente, in attesa di risposta.
#[derive(Clone, Debug, PartialEq)]
enum Asked {
    Initialize,
    Session,
    Model,
    Effort,
    Mode(String),
    Prompt,
}

/// Richiesta dell'agente che aspetta l'utente.
struct Request {
    /// Id negli eventi.
    id: String,
    /// Id JSON-RPC.
    rpc: Value,
    kind: RequestKind,
    /// Di un subagente, che può continuare dopo la fine del turno.
    child: bool,
    event: ChatEvent,
}

enum RequestKind {
    Permission { allow: String, reject: Option<String>, tool: String },
    Form(Vec<Field>),
}

/// Campo di un modulo (`elicitation/create`), nell'ordine delle domande.
struct Field {
    key: String,
    /// Campo per la risposta scritta a mano, accanto a una scelta.
    custom: Option<String>,
    /// Opzioni: etichetta mostrata e valore da mandare.
    values: Vec<(String, String)>,
    multi: bool,
}

/// Strumento in uso, somma degli aggiornamenti arrivati.
#[derive(Default)]
struct Tool {
    name: String,
    title: String,
    kind: String,
    paths: Vec<FileRef>,
    input: Value,
    /// `rawOutput` dello strumento: di un subagente dice il modello.
    output: Value,
    content: Vec<Value>,
    /// Ultimo passo mostrato: gli aggiornamenti uguali non si ripetono.
    shown: Option<Step>,
    ended: bool,
}

/// Blocco di testo o ragionamento ancora aperto.
#[derive(PartialEq)]
struct Block {
    thinking: bool,
    message: String,
    item: String,
}

pub(super) struct Acp {
    profile: &'static Profile,
    cwd: String,
    resume: Option<String>,
    phase: Phase,
    calls: u64,
    asked: Vec<(u64, Asked)>,
    session: Option<String>,
    /// La sessione riprende con `session/load`: fino alla risposta arriva la storia già mostrata.
    replaying: bool,
    can_close: bool,
    images: bool,
    /// Id delle opzioni di sessione; vuoto se l'agente non le ha.
    model_option: String,
    effort_option: String,
    /// `None` se la modalità si cambia con `session/set_mode`.
    mode_option: Option<String>,
    models: Vec<ModelOption>,
    /// Livelli visti per ogni modello: l'agente dice solo quelli del modello in uso.
    efforts: HashMap<String, Vec<EffortOption>>,
    model: String,
    effort: String,
    /// Modalità dichiarate e quella in uso, con i nomi dell'agente.
    agent_modes: Vec<String>,
    agent_mode: String,
    /// Modalità dell'agente per «Chiede sempre», se non è quella del [`Profile`].
    base_mode: Option<String>,
    mode: PermissionMode,
    declared: Option<AgentOptions>,
    /// Scelte da applicare appena l'agente è fermo.
    want_model: Option<String>,
    want_effort: Option<String>,
    want_mode: bool,
    /// Messaggio in attesa che l'agente sia pronto.
    held: Option<UserMessage>,
    /// La sessione è nuova e non ha ancora ricevuto messaggi.
    unused: bool,
    in_turn: bool,
    interrupting: bool,
    /// Indicazioni date con un rifiuto: ACP non le porta, si mandano a turno finito.
    feedback: Vec<String>,
    requests: Vec<Request>,
    /// Richieste ricevute finora.
    received: u64,
    tools: HashMap<String, Tool>,
    /// Strumenti per cui l'agente ha chiesto il permesso, e quelli rifiutati.
    cleared: HashSet<String>,
    denied: HashSet<String>,
    block: Option<Block>,
    blocks: u64,
    has_status: bool,
    /// Server MCP di sessione (delega di Spritzer, #261), passato a `session/new|resume|load`.
    mcp: Option<SessionMcp>,
    asides: aside::Asides,
}

impl Acp {
    pub(super) fn new(profile: &'static Profile, o: &StartOptions) -> Self {
        let some = |v: &Option<String>| v.clone().filter(|v| !v.is_empty());
        Self {
            profile,
            cwd: o.cwd.display().to_string(),
            resume: some(&o.resume),
            phase: Phase::Starting,
            calls: 0,
            asked: Vec::new(),
            session: None,
            replaying: false,
            can_close: false,
            images: false,
            model_option: String::new(),
            effort_option: String::new(),
            mode_option: None,
            models: Vec::new(),
            efforts: HashMap::new(),
            model: String::new(),
            effort: String::new(),
            agent_modes: Vec::new(),
            agent_mode: String::new(),
            base_mode: None,
            mode: o.mode,
            declared: None,
            want_model: some(&o.model),
            want_effort: some(&o.effort),
            want_mode: true,
            held: None,
            unused: false,
            in_turn: false,
            interrupting: false,
            feedback: Vec::new(),
            requests: Vec::new(),
            received: 0,
            tools: HashMap::new(),
            cleared: HashSet::new(),
            denied: HashSet::new(),
            block: None,
            blocks: 0,
            has_status: false,
            mcp: o.mcp.clone(),
            asides: aside::Asides::default(),
        }
    }

    fn call(&mut self, what: Asked, method: &str, params: Value, io: &mut Io) {
        self.calls += 1;
        io.send.push(json!({ "jsonrpc": "2.0", "id": self.calls, "method": method, "params": params }));
        self.asked.push((self.calls, what));
    }

    /// La conversazione non può andare avanti: da qui ogni messaggio riceve questo errore.
    fn refuse(&mut self, error: ChatError, io: &mut Io) {
        io.events.push(ChatEvent::Error { error: error.clone() });
        self.phase = Phase::Refused(error);
        if self.held.take().is_some() || std::mem::take(&mut self.in_turn) {
            io.events.push(ChatEvent::TurnEnded { end: TurnEnd::Failed });
        }
    }

    fn error(&self, kind: ErrorKind, message: &str, detail: &str, io: &mut Io) {
        io.events.push(ChatEvent::Error { error: ChatError::new(kind, message).detail(detail) });
    }

    // ---------- presentazione e sessione ----------

    fn response(&mut self, msg: &Value, io: &mut Io) {
        if self.aside_response(msg, io) {
            return;
        }
        let Some(i) = self.asked.iter().position(|(id, _)| msg["id"] == *id) else { return };
        let (_, what) = self.asked.remove(i);
        if matches!(self.phase, Phase::Refused(_)) {
            return;
        }
        let error = msg.get("error").filter(|e| !e.is_null());
        let result = &msg["result"];
        match (what, error) {
            (Asked::Initialize, None) => self.initialized(result, io),
            (Asked::Session, None) => self.opened(result, io),
            (Asked::Initialize | Asked::Session, Some(e)) => {
                let detail = error_text(e);
                let error = if self.resume.is_some() && is_missing_session(&detail) {
                    ChatError::new(ErrorKind::SessionLost, "La sessione da riprendere non esiste più").detail(detail)
                } else {
                    self.explain(e, "L'agente non ha aperto la conversazione")
                };
                self.refuse(error, io);
            }
            (Asked::Prompt, error) => self.turn_done(result, error, io),
            (Asked::Mode(_), Some(e)) => self.mode_failed(&error_text(e), io),
            (Asked::Mode(id), None) => {
                // `session/set_mode` non dice niente: se non c'è errore vale quella chiesta.
                if result["configOptions"].is_array() {
                    self.config(&result["configOptions"], io);
                } else {
                    self.agent_mode = id.clone();
                }
                if self.agent_mode == id { self.sync(io) } else { self.mode_failed(&self.agent_mode.clone(), io) }
            }
            (Asked::Model, Some(e)) => {
                self.error(ErrorKind::Other, "L'agente non ha accettato il modello scelto", &error_text(e), io);
                io.events.push(selected(Some(&self.model), None, None));
                self.sync(io);
            }
            (Asked::Effort, Some(e)) => {
                self.error(ErrorKind::Other, "L'agente non ha accettato il livello di ragionamento scelto", &error_text(e), io);
                io.events.push(selected(None, Some(&self.effort), None));
                self.sync(io);
            }
            (Asked::Model | Asked::Effort, None) => {
                self.config(&result["configOptions"], io);
                self.sync(io);
            }
        }
    }

    fn initialized(&mut self, r: &Value, io: &mut Io) {
        let version = text(&r["agentInfo"], "version");
        if r["protocolVersion"].as_u64() != Some(PROTOCOL) {
            let why = "L'agente parla una versione del protocollo che Spritzer non conosce";
            return self.refuse(ChatError::new(ErrorKind::Protocol, why).detail(r["protocolVersion"].to_string()), io);
        }
        if !at_least(version, self.profile.min_version) {
            return self.refuse(ChatError::new(ErrorKind::Version, self.profile.too_old).detail(version), io);
        }
        io.events.push(ChatEvent::Session { id: None, title: None, version: Some(version.to_string()) });
        let caps = &r["agentCapabilities"];
        // Una funzione si dichiara con un oggetto, anche vuoto, o con `true`.
        let has = |v: &Value| v.is_object() || *v == true;
        let sessions = &caps["sessionCapabilities"];
        self.images = has(&caps["promptCapabilities"]["image"]);
        self.can_close = has(&sessions["close"]);
        self.asides.can_fork = has(&sessions["fork"]);
        self.asides.can_delete = has(&sessions["delete"]);
        let (resume, load) = (has(&sessions["resume"]), has(&caps["loadSession"]));
        self.declared = Some(AgentOptions { images: self.images, interrupt: true, resume: resume || load, ..AgentOptions::default() });
        let mcp_servers = match &self.mcp {
            Some(m) => json!([{
                "name": m.name,
                "command": m.command.display().to_string(),
                "args": m.args,
                "env": m.env.iter().map(|(k, v)| json!({ "name": k, "value": v })).collect::<Vec<_>>(),
            }]),
            None => json!([]),
        };
        let mut params = json!({ "cwd": self.cwd, "mcpServers": mcp_servers });
        let method = match &self.resume {
            None => "session/new",
            Some(_) if !resume && !load => {
                let why = "L'agente non sa riprendere una conversazione: aprine una nuova";
                return self.refuse(ChatError::new(ErrorKind::SessionLost, why), io);
            }
            Some(id) => {
                params["sessionId"] = id.as_str().into();
                self.session = Some(id.clone());
                // Senza la storia, che la conversazione ha già.
                self.replaying = !resume;
                if resume { "session/resume" } else { "session/load" }
            }
        };
        self.unused = self.resume.is_none();
        self.call(Asked::Session, method, params, io);
    }

    fn opened(&mut self, r: &Value, io: &mut Io) {
        self.replaying = false;
        if self.session.is_none() {
            self.session = r["sessionId"].as_str().filter(|s| !s.is_empty()).map(Into::into);
        }
        if self.session.is_none() {
            let why = "L'agente risponde in un formato che questa versione di Spritzer non conosce";
            return self.refuse(ChatError::new(ErrorKind::Protocol, why).detail("session/new: sessionId"), io);
        }
        io.events.push(ChatEvent::Session { id: self.session.clone(), title: None, version: None });
        // Forma di prima di `configOptions`: solo la modalità.
        if r["modes"].is_object() {
            self.agent_modes = list(&r["modes"]["availableModes"]).map(|m| text(m, "id").to_string()).collect();
            self.agent_mode = text(&r["modes"], "currentModeId").to_string();
        }
        self.config(&r["configOptions"], io);
        if self.profile.any_mode && !self.profile.modes.iter().any(|(_, id)| *id == self.agent_mode) {
            self.base_mode = Some(self.agent_mode.clone()).filter(|m| !m.is_empty());
        }
        self.declare(io);
        self.sync(io);
    }

    // ---------- scelte ----------

    /// Opzioni della sessione: modello, ragionamento e modalità. Le altre non si mostrano.
    fn config(&mut self, options: &Value, io: &mut Io) {
        let Some(options) = options.as_array() else { return };
        let find = |category: &str, id: &str| {
            let by_category = options.iter().find(|o| o["category"] == category);
            by_category.or_else(|| options.iter().find(|o| o["category"].is_null() && o["id"] == id)).filter(|o| o["options"].is_array())
        };
        let (model, effort) = (self.model.clone(), self.effort.clone());
        if let Some(o) = find("model", "model") {
            self.model_option = text(o, "id").to_string();
            self.model = text(o, "currentValue").to_string();
            self.models = choices(o).map(|c| self.model_choice(c)).collect();
        }
        match find("thought_level", "effort") {
            Some(o) => {
                self.effort_option = text(o, "id").to_string();
                self.effort = text(o, "currentValue").to_string();
                let level = |c: &Value| EffortOption { id: text(c, "value").into(), name: text(c, "name").into() };
                self.efforts.insert(self.model.clone(), choices(o).map(level).collect());
            }
            None => {
                self.effort_option.clear();
                self.effort.clear();
                self.efforts.insert(self.model.clone(), Vec::new());
            }
        }
        if let Some(o) = find("mode", "mode") {
            self.mode_option = Some(text(o, "id").to_string());
            self.agent_modes = choices(o).map(|c| text(c, "value").to_string()).collect();
            let mode = text(o, "currentValue").to_string();
            self.note_mode(mode, io);
        }
        for m in &mut self.models {
            m.efforts = self.efforts.get(&m.id).cloned().unwrap_or_default();
        }
        let changed = |new: &str, old: &str| (new != old && !new.is_empty()).then(|| new.to_string());
        let (model, effort) = (changed(&self.model, &model), changed(&self.effort, &effort));
        // Una scelta dell'utente ancora da applicare conta più di ciò che è in uso adesso.
        let (model, effort) = (model.filter(|_| self.want_model.is_none()), effort.filter(|_| self.want_effort.is_none()));
        if self.session.is_some() && !matches!(self.phase, Phase::Refused(_)) {
            self.declare(io);
            if model.is_some() || effort.is_some() {
                io.events.push(ChatEvent::Selected { model, effort, mode: None });
            }
        }
    }

    fn model_choice(&self, c: &Value) -> ModelOption {
        let name = text(c, "name");
        let split = name.split_once(" / ").filter(|_| self.profile.provider_in_name);
        ModelOption {
            id: text(c, "value").to_string(),
            name: split.map_or(name, |(_, n)| n).to_string(),
            provider: split.map(|(p, _)| p.to_string()),
            description: c["description"].as_str().map(Into::into),
            ..ModelOption::default()
        }
    }

    /// Manda modelli e modalità, se sono cambiati.
    fn declare(&mut self, io: &mut Io) {
        use PermissionMode::*;
        let modes = [Ask, AcceptEdits, Plan, Auto].into_iter().filter(|m| self.mode_id(*m).is_some()).collect();
        let Some(old) = &self.declared else { return };
        let new = AgentOptions { models: self.models.clone(), modes, ..old.clone() };
        if *old != new {
            io.events.push(ChatEvent::Options { options: new.clone() });
            self.declared = Some(new);
        }
    }

    /// Modalità dell'agente che corrisponde a `mode`: vuota se non ne ha nessuna, `None` se non si
    /// può offrire.
    fn mode_id(&self, mode: PermissionMode) -> Option<String> {
        let listed = |mode| self.profile.modes.iter().find(|(m, _)| *m == mode).map(|(_, id)| *id);
        let known = |id: &str| self.agent_modes.iter().any(|m| m == id);
        match mode {
            PermissionMode::AcceptEdits if listed(mode).is_none() => self.mode_id(PermissionMode::Ask),
            PermissionMode::Ask => {
                if self.agent_modes.is_empty() {
                    return self.profile.any_mode.then(String::new);
                }
                self.base_mode.clone().filter(|b| known(b)).or_else(|| listed(mode).filter(|id| known(id)).map(Into::into))
            }
            _ => listed(mode).filter(|id| known(id)).map(Into::into),
        }
    }

    /// L'agente dice in che modalità è. Se l'ha cambiata da sé la conversazione lo segue; se ne ha
    /// presa una che non si può usare lo si riporta indietro.
    fn note_mode(&mut self, id: String, io: &mut Io) {
        let before = std::mem::replace(&mut self.agent_mode, id);
        let settled = matches!(self.phase, Phase::Ready) && !self.want_mode && !self.asked.iter().any(|(_, a)| matches!(a, Asked::Mode(_)));
        if !settled || before == self.agent_mode || self.mode_id(self.mode).as_deref() == Some(&self.agent_mode) {
            return;
        }
        use PermissionMode::*;
        let mode = [Ask, Plan, Auto].into_iter().find(|m| self.mode_id(*m).as_deref() == Some(&self.agent_mode));
        let mode = mode.or_else(|| self.profile.any_mode.then_some(Ask));
        self.want_mode = mode.is_none();
        self.mode = mode.unwrap_or(Ask);
        io.events.push(selected(None, None, Some(self.mode)));
        if self.want_mode {
            self.error(ErrorKind::Other, "L'agente ha cambiato da solo la modalità dei permessi: Spritzer rimette «Chiede sempre»", "", io);
            // Anche a metà turno: aspettare vorrebbe dire lasciarlo lavorare senza controlli.
            self.set_mode(io);
        }
    }

    fn mode_failed(&mut self, detail: &str, io: &mut Io) {
        if self.mode_id(self.mode) == self.mode_id(PermissionMode::Ask) {
            let why = "L'agente non accetta una modalità che chiede i permessi: la conversazione non può andare avanti";
            return self.refuse(ChatError::new(ErrorKind::Other, why).detail(detail), io);
        }
        self.error(ErrorKind::Other, "L'agente non ha accettato la modalità scelta", detail, io);
        self.mode = PermissionMode::Ask;
        self.want_mode = true;
        io.events.push(selected(None, None, Some(self.mode)));
        self.sync(io);
    }

    /// Porta l'agente nella modalità voluta. `true` se c'è da aspettare una risposta.
    fn set_mode(&mut self, io: &mut Io) -> bool {
        self.want_mode = false;
        let Some(id) = self.mode_id(self.mode) else {
            self.mode_failed("", io);
            return true;
        };
        if id == self.agent_mode {
            return false;
        }
        match self.mode_option.clone() {
            Some(option) => self.set_option(Asked::Mode(id.clone()), &option, &id, io),
            None => self.call(Asked::Mode(id.clone()), "session/set_mode", json!({ "sessionId": self.session, "modeId": id }), io),
        }
        true
    }

    fn set_option(&mut self, what: Asked, option: &str, value: &str, io: &mut Io) {
        let params = json!({ "sessionId": self.session, "configId": option, "value": value });
        self.call(what, "session/set_config_option", params, io);
    }

    /// Applica le scelte una alla volta (il modello cambia i livelli) e poi manda il messaggio che
    /// aspettava. A turno aperto non fa niente: valgono dal messaggio dopo.
    fn sync(&mut self, io: &mut Io) {
        if self.in_turn || self.session.is_none() || !self.asked.is_empty() || matches!(self.phase, Phase::Refused(_)) {
            return;
        }
        if let Some(model) = self.want_model.take().filter(|m| *m != self.model) {
            if self.models.iter().any(|m| m.id == model) {
                let option = self.model_option.clone();
                return self.set_option(Asked::Model, &option, &model, io);
            }
            self.error(ErrorKind::Other, "Il modello scelto non è fra quelli dell'agente", &model, io);
            io.events.push(selected(Some(&self.model), None, None));
        }
        if let Some(effort) = self.want_effort.take().filter(|e| *e != self.effort) {
            if self.efforts.get(&self.model).is_some_and(|l| l.iter().any(|e| e.id == effort)) {
                let option = self.effort_option.clone();
                return self.set_option(Asked::Effort, &option, &effort, io);
            }
            // Livello di un altro modello: resta quello in uso.
            io.events.push(selected(None, Some(&self.effort), None));
        }
        if self.want_mode && self.set_mode(io) {
            return;
        }
        self.phase = Phase::Ready;
        if let Some(message) = self.held.take() {
            let prompt = self.prompt(&message);
            self.send(prompt, io);
        }
        self.asides_ready(io);
    }

    // ---------- turni ----------

    fn send(&mut self, prompt: Vec<Value>, io: &mut Io) {
        self.in_turn = true;
        self.interrupting = false;
        self.unused = false;
        self.block = None;
        self.tools.retain(|_, t| !t.ended);
        self.call(Asked::Prompt, "session/prompt", json!({ "sessionId": self.session, "prompt": prompt }), io);
    }

    /// Messaggio dell'utente: le immagini dentro, se l'agente le accetta, gli altri file come link.
    fn prompt(&self, message: &UserMessage) -> Vec<Value> {
        let mut content = Vec::new();
        for a in &message.attachments {
            content.push(match image_data(a).filter(|_| self.images) {
                Some(data) => json!({ "type": "image", "mimeType": a.mime, "data": data }),
                None => link(a),
            });
        }
        if !message.text.is_empty() {
            content.push(json!({ "type": "text", "text": message.text }));
        }
        if let Some(context) = &message.context {
            content.push(json!({ "type": "text", "text": context }));
        }
        content
    }

    fn interrupt(&mut self, io: &mut Io) {
        if !self.in_turn {
            // Messaggio non ancora mandato, o turno già finito.
            self.held = None;
            io.events.push(ChatEvent::TurnEnded { end: TurnEnd::Interrupted });
            return;
        }
        self.interrupting = true;
        self.feedback.clear();
        io.send.push(json!({ "jsonrpc": "2.0", "method": "session/cancel", "params": { "sessionId": self.session } }));
        self.withdraw(true, io);
    }

    /// Chiude le richieste ancora aperte, senza consentire nulla. Quelle dei subagenti, che
    /// continuano, solo con `all`.
    fn withdraw(&mut self, all: bool, io: &mut Io) {
        for r in self.requests.extract_if(.., |r| all || !r.child) {
            io.send.push(cancelled(&r));
            io.events.push(ChatEvent::Answered { id: r.id, reply: None, rule: None, auto: false });
        }
    }

    fn turn_done(&mut self, r: &Value, error: Option<&Value>, io: &mut Io) {
        if !self.in_turn {
            return;
        }
        self.close_block(io);
        if let Some(tokens) = r["usage"]["outputTokens"].as_u64().filter(|t| *t > 0) {
            io.events.push(ChatEvent::Usage { usage: Usage { turn_tokens: Some(tokens), ..Usage::default() } });
        }
        let end = match (error, text(r, "stopReason")) {
            (Some(_), _) if self.interrupting => TurnEnd::Interrupted,
            (Some(e), _) => {
                let error = self.explain(e, "L'agente si è fermato per un errore");
                io.events.push(ChatEvent::Error { error });
                TurnEnd::Failed
            }
            (None, "cancelled") => TurnEnd::Interrupted,
            (None, "refusal") => {
                self.error(ErrorKind::Other, "Il modello si è rifiutato di rispondere", "", io);
                TurnEnd::Failed
            }
            (None, why @ ("max_tokens" | "max_turn_requests")) => {
                self.error(ErrorKind::Other, "L'agente si è fermato al limite di lunghezza di una risposta", why, io);
                TurnEnd::Completed
            }
            _ => TurnEnd::Completed,
        };
        self.status(None, io);
        self.withdraw(false, io);
        self.in_turn = false;
        let feedback = std::mem::take(&mut self.feedback);
        if !feedback.is_empty() && !self.interrupting && error.is_none() {
            // Per l'utente è lo stesso turno: ha detto cosa fare invece.
            return self.send(vec![json!({ "type": "text", "text": feedback.join("\n") })], io);
        }
        self.interrupting = false;
        io.events.push(ChatEvent::TurnEnded { end });
        // La fine del turno toglie le schede, ma i subagenti in secondo piano aspettano ancora.
        io.events.extend(self.requests.iter().map(|r| r.event.clone()));
        self.sync(io);
    }

    /// Errore dell'agente nelle parole di Spritzer.
    fn explain(&self, e: &Value, otherwise: &str) -> ChatError {
        let detail = error_text(e);
        let (status, name) = (e["data"]["status"].as_u64(), text(&e["data"], "errorName"));
        if e["code"].as_i64() == Some(AUTH_REQUIRED) || status == Some(401) {
            ChatError::new(ErrorKind::Auth, self.profile.sign_in).detail(detail)
        } else if status == Some(429) || name.contains("rate-limit") || name.contains("quota") {
            ChatError::new(ErrorKind::Limit, "Limite di utilizzo dell'agente raggiunto").detail(detail)
        } else {
            ChatError::new(ErrorKind::Other, otherwise).detail(detail)
        }
    }

    // ---------- aggiornamenti ----------

    fn update(&mut self, u: &Value, io: &mut Io) {
        let kind = text(u, "sessionUpdate");
        let child = !u["_meta"][self.profile.child_meta].is_null();
        if self.replaying && kind != "available_commands_update" {
            return;
        }
        match kind {
            // Dei subagenti si mostrano solo gli strumenti.
            "agent_message_chunk" | "agent_thought_chunk" if !child => {
                let part = text(&u["content"], "text");
                if !part.is_empty() {
                    self.chunk(kind == "agent_thought_chunk", text(u, "messageId"), part, io);
                }
            }
            "tool_call" | "tool_call_update" => self.tool(u, io),
            "plan" => {
                let items = list(&u["entries"]).map(todo).collect();
                io.events.push(ChatEvent::Todos { items });
            }
            "available_commands_update" => {
                let mut commands: Vec<SlashCommand> = list(&u["availableCommands"]).filter_map(slash_command).collect();
                add_terminal(&mut commands, self.profile.terminal_commands.iter().copied());
                super::aside::declare(&mut commands, self.profile.engine);
                io.events.push(ChatEvent::Commands { commands });
            }
            "config_option_update" => self.config(&u["configOptions"], io),
            "current_mode_update" => self.note_mode(text(u, "currentModeId").to_string(), io),
            "session_info_update" => {
                if let Some(title) = u["title"].as_str().filter(|t| !t.trim().is_empty()) {
                    io.events.push(ChatEvent::Session { id: None, title: Some(title.to_string()), version: None });
                }
                if let Some(retry) = u["_meta"].get(self.profile.retry_meta) {
                    self.status((!retry.is_null()).then_some("Il servizio non risponde: riprovo"), io);
                }
            }
            "usage_update" => {
                let usage = Usage {
                    context_used: u["used"].as_u64(),
                    context_window: u["size"].as_u64().filter(|s| *s > 0),
                    cost_usd: u["cost"]["amount"].as_f64().filter(|c| *c > 0.0 && u["cost"]["currency"] == "USD"),
                    ..Usage::default()
                };
                io.events.push(ChatEvent::Usage { usage });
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

    /// Pezzo di testo o di ragionamento. Un blocco finisce quando cambia messaggio o comincia altro.
    fn chunk(&mut self, thinking: bool, message: &str, part: &str, io: &mut Io) {
        if !self.block.as_ref().is_some_and(|b| b.thinking == thinking && b.message == message) {
            self.close_block(io);
            self.blocks += 1;
            self.block = Some(Block { thinking, message: message.to_string(), item: format!("b{}", self.blocks) });
        }
        let item = self.block.as_ref().map(|b| b.item.clone()).unwrap_or_default();
        let text = part.to_string();
        io.events.push(if thinking { ChatEvent::Thinking { item, text } } else { ChatEvent::Text { item, text } });
    }

    fn close_block(&mut self, io: &mut Io) {
        if let Some(Block { thinking, item, .. }) = self.block.take() {
            io.events.push(if thinking { ChatEvent::ThinkingDone { item, text: None } } else { ChatEvent::TextDone { item, text: None } });
        }
    }

    // ---------- strumenti ----------

    fn special(&self, t: &Tool) -> Option<Special> {
        let name = if t.name.is_empty() { &t.title } else { &t.name };
        self.profile.tools.iter().find(|(n, _)| n == name).map(|(_, s)| *s)
    }

    /// Aggiunge a uno strumento i campi arrivati: quelli assenti restano com'erano.
    fn merge(t: &mut Tool, u: &Value) {
        for (field, key) in [(&mut t.name, "name"), (&mut t.title, "title"), (&mut t.kind, "kind")] {
            if let Some(v) = u[key].as_str().filter(|v| !v.is_empty()) {
                *field = v.to_string();
            }
        }
        if let Some(l) = u["locations"].as_array() {
            let line = |l: &Value| l["line"].as_u64().and_then(|n| u32::try_from(n).ok()).filter(|n| *n > 0);
            t.paths = l.iter().filter(|l| l["path"].is_string()).map(|l| FileRef { path: text(l, "path").into(), line: line(l) }).collect();
        }
        if !u["rawInput"].is_null() {
            t.input = u["rawInput"].clone();
        }
        if !u["rawOutput"].is_null() {
            t.output = u["rawOutput"].clone();
        }
        if let Some(c) = u["content"].as_array() {
            t.content = c.clone();
        }
    }

    fn tool(&mut self, u: &Value, io: &mut Io) {
        let id = text(u, "toolCallId").to_string();
        if id.is_empty() {
            return;
        }
        self.close_block(io);
        let mut t = self.tools.remove(&id).unwrap_or_default();
        Self::merge(&mut t, u);
        let special = self.special(&t);
        let status = text(u, "status");
        let ended = matches!(status, "completed" | "failed");
        if special == Some(Special::Todos) && t.input["todos"].is_array() && !t.ended {
            io.events.push(ChatEvent::Todos { items: list(&t.input["todos"]).map(todo).collect() });
        }
        if !matches!(special, Some(Special::Todos | Special::Hidden)) {
            let step = Step { id: id.clone(), ..self.step(&t, special) };
            if t.shown.as_ref() != Some(&step) {
                io.events.push(ChatEvent::Step { step: step.clone() });
                t.shown = Some(step);
            }
            if ended && !t.ended {
                self.tool_done(&id, &t, status == "failed", &u["rawOutput"], io);
            } else if !ended && u["content"].is_array() {
                let output = output(&t.content);
                if !output.is_empty() {
                    io.events.push(ChatEvent::StepOutput { id: id.clone(), text: output, replace: true });
                }
            }
        }
        t.ended |= ended;
        let unasked = status == "completed" && self.profile.edits_ask && is_edit(&t.kind) && !self.cleared.contains(&id);
        let title = t.title.clone();
        self.tools.insert(id, t);
        if unasked && !matches!(self.phase, Phase::Refused(_)) {
            io.send.push(json!({ "jsonrpc": "2.0", "method": "session/cancel", "params": { "sessionId": self.session } }));
            self.withdraw(true, io);
            let why = "L'agente ha modificato un file senza chiedere il permesso: la conversazione si ferma. Controlla le sue regole sui permessi";
            self.refuse(ChatError::new(ErrorKind::Other, why).detail(title), io);
        }
    }

    fn step(&self, t: &Tool, special: Option<Special>) -> Step {
        let input = |keys: &[&str]| keys.iter().find_map(|k| t.input[*k].as_str()).filter(|v| !v.is_empty()).map(String::from);
        let title = || t.title.clone();
        let files: Vec<FileRef> = t.paths.iter().map(|f| FileRef { path: relative(&self.cwd, &f.path), line: f.line }).collect();
        let first = || files.first().map_or_else(title, |f| f.path.clone());
        let kind = match t.kind.as_str() {
            _ if special == Some(Special::Task) => StepKind::Task,
            "read" => StepKind::Read,
            "edit" => StepKind::Edit,
            "delete" => StepKind::Delete,
            "move" => StepKind::Move,
            "search" => StepKind::Search,
            "execute" => StepKind::Execute,
            "fetch" => StepKind::Fetch,
            _ => StepKind::Tool,
        };
        let (title, detail, files) = match kind {
            StepKind::Read | StepKind::Edit | StepKind::Delete | StepKind::Move => (first(), None, files),
            StepKind::Execute => (command(&t.input).unwrap_or_else(title), input(&["description"]), Vec::new()),
            StepKind::Search => (input(&["pattern", "query"]).unwrap_or_else(title), input(&["path"]).map(|p| relative(&self.cwd, &p)), Vec::new()),
            StepKind::Fetch => (input(&["url"]).unwrap_or_else(title), None, Vec::new()),
            StepKind::Task => (input(&["description"]).unwrap_or_else(title), input(&["prompt"]), Vec::new()),
            _ => (title(), pretty(&t.input), Vec::new()),
        };
        let (agent, model) = match kind {
            StepKind::Task => (input(&["subagent_type", "agent_type", "agent"]), task_model(&t.output).or_else(|| input(&["model"]))),
            _ => (None, None),
        };
        Step { kind, title, detail, files, agent, model, ..Step::default() }
    }

    fn tool_done(&mut self, id: &str, t: &Tool, failed: bool, raw: &Value, io: &mut Io) {
        if !failed {
            for change in self.changes(id, t, raw) {
                io.events.push(ChatEvent::File { change: FileChange { step: Some(id.to_string()), ..change } });
            }
        }
        let status = match failed {
            false => StepStatus::Done,
            true if self.denied.contains(id) => StepStatus::Denied,
            true if self.interrupting => StepStatus::Interrupted,
            true => StepStatus::Failed,
        };
        // Il contenuto dei file è già nel file, o nelle differenze.
        let quiet = !failed && (t.kind == "read" || is_edit(&t.kind));
        let output = output(&t.content);
        let code = [&raw["metadata"]["exit"], &raw["exitCode"], &raw["exit_code"]].into_iter().find_map(Value::as_i64);
        io.events.push(ChatEvent::StepDone {
            id: id.to_string(),
            status,
            summary: None,
            output: (!quiet && !output.is_empty()).then_some(output),
            exit_code: code.and_then(|c| i32::try_from(c).ok()).filter(|_| t.kind == "execute"),
        });
    }

    /// Differenze contenute in uno strumento, proposte o fatte.
    fn changes(&self, id: &str, t: &Tool, raw: &Value) -> Vec<FileChange> {
        let deleted = |path: &str| {
            let files = list(&raw["metadata"]["files"]);
            files.filter(|f| f["status"] == "deleted").any(|f| same_file(&self.cwd, text(f, "file"), path))
        };
        let change = |(i, d): (usize, &Value)| {
            let path = text(d, "path");
            let kind = match &d["oldText"] {
                Value::Null => ChangeKind::Add,
                _ if t.kind == "delete" || deleted(path) => ChangeKind::Delete,
                _ => ChangeKind::Modify,
            };
            let diff = FileDiff::from_texts(text(d, "oldText"), text(d, "newText"));
            FileChange { id: format!("{id}:{i}"), step: None, path: relative(&self.cwd, path), kind, diff }
        };
        t.content.iter().filter(|c| c["type"] == "diff").enumerate().map(change).collect()
    }

    // ---------- richieste ----------

    fn request(&mut self, msg: &Value, io: &mut Io) {
        let (rpc, params) = (msg["id"].clone(), &msg["params"]);
        let ours = self.session.is_some() && params["sessionId"].as_str() == self.session.as_deref();
        let usable = ours && matches!(self.phase, Phase::Ready);
        match text(msg, "method") {
            "session/request_permission" if !usable || self.interrupting => {
                io.send.push(json!({ "jsonrpc": "2.0", "id": rpc, "result": { "outcome": { "outcome": "cancelled" } } }));
            }
            "session/request_permission" => self.permission(rpc, params, io),
            "elicitation/create" if usable && !self.interrupting => match form(&params["requestedSchema"], text(params, "message")) {
                Some((questions, fields)) if text(params, "mode") != "url" => {
                    self.close_block(io);
                    let id = self.next_request();
                    let event = ChatEvent::Question { request: QuestionRequest { id: id.clone(), questions } };
                    io.events.push(event.clone());
                    self.requests.push(Request { id, rpc, kind: RequestKind::Form(fields), child: false, event });
                }
                _ => io.send.push(json!({ "jsonrpc": "2.0", "id": rpc, "result": { "action": "decline" } })),
            },
            "elicitation/create" => io.send.push(json!({ "jsonrpc": "2.0", "id": rpc, "result": { "action": "cancel" } })),
            // Senza risposta l'agente aspetterebbe per sempre.
            method => {
                let error = json!({ "code": METHOD_NOT_FOUND, "message": format!("Unsupported by this client: {method}") });
                io.send.push(json!({ "jsonrpc": "2.0", "id": rpc, "error": error }));
            }
        }
    }

    fn next_request(&mut self) -> String {
        self.received += 1;
        format!("{}:{}", self.session.as_deref().unwrap_or_default(), self.received)
    }

    fn permission(&mut self, rpc: Value, params: &Value, io: &mut Io) {
        let call = &params["toolCall"];
        let tool = text(call, "toolCallId").to_string();
        let option = |kind: &str| list(&params["options"]).filter(|o| o["kind"] == kind).map(|o| text(o, "optionId").to_string()).collect::<Vec<_>>();
        let reject = option("reject_once").into_iter().next();
        // Con più modi di consentire non si sa cosa si accetterebbe; con il solo «sempre» l'agente
        // salverebbe la regola.
        let [allow] = &option("allow_once")[..] else {
            io.send.push(verdict(&rpc, reject.as_deref()));
            self.denied.insert(tool);
            let why = "L'agente ha chiesto un permesso senza una sola scelta «consenti una volta»: Spritzer l'ha rifiutato";
            return self.error(ErrorKind::Other, why, text(call, "title"), io);
        };
        self.close_block(io);
        let known = self.tools.get(&tool);
        let step = known.filter(|t| t.shown.is_some()).map(|_| tool.clone());
        let mut t = Tool::default();
        if let Some(k) = known {
            t = Tool { name: k.name.clone(), title: k.title.clone(), kind: k.kind.clone(), paths: k.paths.clone(), input: k.input.clone(), ..t };
        }
        Self::merge(&mut t, call);
        let own_delegate = self.mcp.as_ref().is_some_and(|m| {
            delegation::is_own_tool(&m.name, &t.name) || delegation::is_own_tool(&m.name, &t.title)
        });
        if own_delegate {
            self.cleared.insert(tool);
            io.send.push(verdict(&rpc, Some(allow)));
            return;
        }
        let what = self.what(&tool, &t);
        let meta = &call["_meta"][self.profile.child_meta];
        let child = !meta.is_null();
        let reason = [text(meta, "title"), text(&t.input, "description")].into_iter().find(|r| !r.is_empty()).map(Into::into);
        let accepted = self.mode == PermissionMode::AcceptEdits && self.mode_id(self.mode) == self.mode_id(PermissionMode::Ask) && self.covers(&what, &t);
        let id = self.next_request();
        let event =
            ChatEvent::Permission {
                request: PermissionRequest {
                    id: id.clone(),
                    step,
                    what,
                    cwd: Some(self.cwd.clone()),
                    reason,
                    asker: None,
                    delegate: None,
                },
            };
        io.events.push(event.clone());
        self.cleared.insert(tool.clone());
        let kind = RequestKind::Permission { allow: allow.clone(), reject, tool };
        self.requests.push(Request { id: id.clone(), rpc, kind, child, event });
        if accepted {
            io.events.push(ChatEvent::Answered { id: id.clone(), reply: Some(Reply::Allow), rule: None, auto: true });
            self.answer(&id, Reply::Allow, io);
        }
    }

    /// Cosa si chiede di fare. Ciò che non si riconosce resta [`PermissionKind::Other`], che si può
    /// consentire solo una volta.
    fn what(&self, id: &str, t: &Tool) -> PermissionKind {
        if let Some(command) = command(&t.input).or_else(|| (t.kind == "execute").then(|| t.title.clone())).filter(|c| !c.is_empty()) {
            return PermissionKind::Command { command };
        }
        if is_edit(&t.kind) {
            let changes = self.changes(id, t, &Value::Null);
            let paths = t.paths.iter().map(|f| FileRef { path: relative(&self.cwd, &f.path), line: f.line });
            // Le differenze possono non nominare tutti i file (l'origine di uno spostamento).
            let files: Vec<FileRef> = paths.filter(|f| !changes.iter().any(|c| c.path == f.path)).collect();
            if !changes.is_empty() || !files.is_empty() {
                return PermissionKind::Edit { changes, files };
            }
        }
        let url = text(&t.input, "url");
        if t.kind == "fetch" && !url.is_empty() {
            return PermissionKind::Fetch { url: url.to_string() };
        }
        let name = if t.name.is_empty() { t.title.clone() } else { t.name.clone() };
        if self.special(t) == Some(Special::Harmless) {
            return PermissionKind::Tool { name, input: pretty(&t.input).unwrap_or_default() };
        }
        let mut detail: Vec<String> = t.paths.iter().map(|f| f.path.clone()).collect();
        if !t.title.is_empty() && t.title != name && !detail.contains(&t.title) {
            detail.insert(0, t.title.clone());
        }
        detail.extend(pretty(&t.input));
        PermissionKind::Other { title: name, detail: detail.join("\n") }
    }

    /// «Accetta le modifiche»: solo file dentro la cartella, esclusi quelli nascosti (`.git`,
    /// `.github`…) e la configurazione dell'agente, con cui si darebbe altri permessi.
    fn covers(&self, what: &PermissionKind, t: &Tool) -> bool {
        let PermissionKind::Edit { changes, .. } = what else { return false };
        let diffs = t.content.iter().filter(|c| c["type"] == "diff").map(|d| text(d, "path"));
        let mut paths = t.paths.iter().map(|f| f.path.as_str()).chain(diffs).peekable();
        // Senza le differenze non si sa cosa cambierebbe.
        !changes.is_empty() && paths.peek().is_some() && paths.all(|p| self.is_ordinary(p))
    }

    fn is_ordinary(&self, path: &str) -> bool {
        let Some(inner) = inside(&self.cwd, path) else { return false };
        // I due punti sono un flusso alternativo di NTFS o il nome di un'altra macchina.
        let plain = |p: &str| !p.is_empty() && !p.starts_with('.') && !p.contains(':') && !self.profile.protected.contains(&p.to_lowercase().as_str());
        inner.split('/').all(plain) && stays_inside(Path::new(&self.cwd), Path::new(path))
    }

    fn answer(&mut self, id: &str, reply: Reply, io: &mut Io) {
        let Some(i) = self.requests.iter().position(|r| r.id == id) else { return };
        let r = self.requests.remove(i);
        let question = matches!(r.kind, RequestKind::Form(_));
        let (response, message) = match (&r.kind, reply) {
            (RequestKind::Permission { allow, .. }, Reply::Allow | Reply::AllowAll) => (verdict(&r.rpc, Some(allow)), None),
            (RequestKind::Permission { reject, tool, .. }, reply) => {
                self.denied.insert(tool.clone());
                let message = if let Reply::Deny { message } = reply { message } else { None };
                (verdict(&r.rpc, reject.as_deref()), message)
            }
            (RequestKind::Form(fields), Reply::Answers { answers }) => match form_answer(fields, &answers) {
                Ok(content) => (json!({ "jsonrpc": "2.0", "id": r.rpc, "result": { "action": "accept", "content": content } }), None),
                // Parole dell'utente dove l'agente accetta solo le sue opzioni.
                Err(words) => (json!({ "jsonrpc": "2.0", "id": r.rpc, "result": { "action": "decline" } }), Some(words)),
            },
            (RequestKind::Form(_), reply) => {
                let message = if let Reply::Deny { message } = reply { message } else { None };
                (json!({ "jsonrpc": "2.0", "id": r.rpc, "result": { "action": "decline" } }), message)
            }
        };
        io.send.push(response);
        if let Some(m) = message.filter(|m| !m.trim().is_empty()) {
            let what = if question { "About your question, the user said" } else { "The user denied that action and said" };
            self.feedback.push(format!("{what}: {}", m.trim()));
        }
    }
}

impl Adapter for Acp {
    fn holds(&self) -> bool {
        !self.in_turn && self.tools.values().any(|t| !t.ended) || self.asides.busy()
    }

    fn unused(&self) -> bool {
        self.unused
    }

    fn start(&mut self, io: &mut Io) {
        let params = json!({
            "protocolVersion": PROTOCOL,
            "clientCapabilities": {
                "fs": { "readTextFile": false, "writeTextFile": false },
                "terminal": false,
                "elicitation": { "form": {} },
                // Spritzer è guidato da una persona: Copilot distingue gli editor interattivi dai
                // client automatici a partire da questo annuncio.
                "_meta": { "github.com/copilot": { "interactive": true } },
            },
            "clientInfo": { "name": "spritzer", "title": "Spritzer", "version": env!("CARGO_PKG_VERSION") },
        });
        self.call(Asked::Initialize, "initialize", params, io);
    }

    fn message(&mut self, msg: Value, io: &mut Io) {
        let has_id = !msg["id"].is_null();
        if !msg["method"].is_string() {
            if has_id {
                self.response(&msg, io);
            }
        } else if has_id {
            self.request(&msg, io);
        } else if msg["method"] == "session/update" {
            // Il primo aggiornamento può precedere la risposta che dà l'id alla sessione.
            let params = &msg["params"];
            let ours = self.session.is_none() || params["sessionId"].as_str() == self.session.as_deref();
            if ours && !matches!(self.phase, Phase::Refused(_)) {
                self.update(&params["update"], io);
            } else if !ours {
                self.side_update(text(params, "sessionId"), &params["update"]);
            }
        }
    }

    fn command(&mut self, cmd: ChatCommand, io: &mut Io) {
        match cmd {
            ChatCommand::Send { message } => match &self.phase {
                Phase::Refused(error) => {
                    io.events.push(ChatEvent::Error { error: error.clone() });
                    io.events.push(ChatEvent::TurnEnded { end: TurnEnd::Failed });
                }
                _ => {
                    self.held = Some(message);
                    self.sync(io);
                }
            },
            ChatCommand::Interrupt => self.interrupt(io),
            ChatCommand::Aside { text } => self.aside(text, io),
            ChatCommand::Answer { id, reply } => self.answer(&id, reply, io),
            ChatCommand::SetModel { model } => {
                self.want_model = Some(model);
                self.sync(io);
            }
            ChatCommand::SetEffort { effort } => {
                self.want_effort = Some(effort);
                self.sync(io);
            }
            // Se cambia solo chi risponde alle modifiche vale subito, altrimenti dal messaggio dopo.
            ChatCommand::SetMode { mode } => {
                self.mode = mode;
                self.want_mode = true;
                self.sync(io);
            }
        }
    }

    fn ran(&mut self, args: &[String], result: Result<String, String>, io: &mut Io) {
        self.mcp_ran(args, result, io);
    }

    fn startup_limit(&self) -> Option<Duration> {
        Some(STARTUP)
    }

    fn ready(&self) -> bool {
        !matches!(self.phase, Phase::Starting)
    }

    fn timed_out(&mut self, io: &mut Io) {
        self.refuse(ChatError::new(ErrorKind::Process, "L'agente non risponde: prova ad aprirlo nel terminale"), io);
    }

    fn closing(&mut self, io: &mut Io) {
        // Aperta solo per leggere gli elenchi: resterebbe vuota fra le sessioni dell'agente.
        if self.can_close && self.unused && self.session.is_some() {
            io.send.push(json!({ "jsonrpc": "2.0", "id": self.calls + 1, "method": "session/close", "params": { "sessionId": self.session } }));
        }
    }
}

// ---------- traduzioni senza stato ----------

fn text<'a>(v: &'a Value, key: &str) -> &'a str {
    v[key].as_str().unwrap_or_default()
}

fn list(v: &Value) -> impl Iterator<Item = &Value> {
    v.as_array().into_iter().flatten()
}

/// Parametri per esteso; niente se sono vuoti.
fn pretty(v: &Value) -> Option<String> {
    let empty = v.is_null() || v.as_object().is_some_and(|o| o.is_empty());
    (!empty).then(|| serde_json::to_string_pretty(v).unwrap_or_default())
}

fn selected(model: Option<&str>, effort: Option<&str>, mode: Option<PermissionMode>) -> ChatEvent {
    let some = |v: Option<&str>| v.filter(|v| !v.is_empty()).map(Into::into);
    ChatEvent::Selected { model: some(model), effort: some(effort), mode }
}

pub(super) fn at_least(version: &str, min: (u32, u32, u32)) -> bool {
    let mut parts = version.trim_start_matches('v').split(['.', '-', '+', ' ']).map(|p| p.parse::<u32>());
    match (parts.next(), parts.next(), parts.next()) {
        (Some(Ok(a)), Some(Ok(b)), Some(Ok(c))) => (a, b, c) >= min,
        _ => false,
    }
}

fn error_text(e: &Value) -> String {
    let (message, details) = (text(e, "message"), text(&e["data"], "details"));
    if details.is_empty() { message.to_string() } else { format!("{message}\n{details}") }
}

/// Il protocollo non ha un codice per una sessione che non c'è.
fn is_missing_session(message: &str) -> bool {
    let m = message.to_lowercase();
    m.contains("session") && (m.contains("not found") || m.contains("does not belong") || m.contains("does not exist"))
}

/// Voci di un'opzione, anche quando sono divise in gruppi.
fn choices(option: &Value) -> impl Iterator<Item = &Value> {
    list(&option["options"]).flat_map(|o| match o["options"].as_array() {
        Some(group) => group.iter().collect::<Vec<_>>(),
        None => vec![o],
    })
}

fn slash_command(c: &Value) -> Option<SlashCommand> {
    let name = text(c, "name").trim_start_matches('/');
    (!name.is_empty()).then(|| SlashCommand {
        name: name.to_string(),
        description: text(c, "description").to_string(),
        hint: c["input"]["hint"].as_str().filter(|h| !h.is_empty()).map(Into::into),
        ..SlashCommand::default()
    })
}

fn todo(t: &Value) -> Todo {
    let status = match text(t, "status") {
        "completed" | "cancelled" => TodoStatus::Done,
        "in_progress" => TodoStatus::Active,
        _ => TodoStatus::Pending,
    };
    Todo { text: text(t, "content").to_string(), status }
}

fn is_edit(kind: &str) -> bool {
    matches!(kind, "edit" | "delete" | "move")
}

/// Comando di uno strumento: una riga, o programma e argomenti.
/// Modello di un subagente, «fornitore/modello» (`rawOutput.metadata.model` di opencode).
fn task_model(output: &Value) -> Option<String> {
    let model = &output["metadata"]["model"];
    let id = model["modelID"].as_str().filter(|m| !m.is_empty())?;
    Some(match model["providerID"].as_str().filter(|p| !p.is_empty()) {
        Some(provider) => format!("{provider}/{id}"),
        None => id.to_string(),
    })
}

fn command(input: &Value) -> Option<String> {
    let value = if input["command"].is_null() { &input["cmd"] } else { &input["command"] };
    let words = || list(value).filter_map(Value::as_str).collect::<Vec<_>>().join(" ");
    value.as_str().map(Into::into).or_else(|| value.is_array().then(words)).filter(|c: &String| !c.is_empty())
}

fn output(content: &[Value]) -> String {
    let parts = content.iter().filter(|c| c["type"] == "content").map(|c| text(&c["content"], "text"));
    parts.filter(|t| !t.is_empty()).collect::<Vec<_>>().join("\n")
}

fn same_file(cwd: &str, a: &str, b: &str) -> bool {
    let key = |p: &str| relative(cwd, p).replace('\\', "/").to_lowercase();
    key(a) == key(b)
}

/// Seguendo collegamenti e giunzioni il file resta nella cartella. Se la cartella non si legge vale
/// il solo percorso.
fn stays_inside(cwd: &Path, path: &Path) -> bool {
    let Ok(root) = std::fs::canonicalize(cwd) else { return true };
    // Un file nuovo non esiste ancora: conta la prima cartella che c'è.
    path.ancestors().find_map(|p| std::fs::canonicalize(p).ok()).is_some_and(|p| p.starts_with(&root))
}

/// Risposta a un permesso: l'opzione scelta, o «annullato» se l'agente non ne dà una per rifiutare.
fn verdict(rpc: &Value, option: Option<&str>) -> Value {
    let outcome = match option {
        Some(id) => json!({ "outcome": "selected", "optionId": id }),
        None => json!({ "outcome": "cancelled" }),
    };
    json!({ "jsonrpc": "2.0", "id": rpc, "result": { "outcome": outcome } })
}

fn cancelled(r: &Request) -> Value {
    match r.kind {
        RequestKind::Permission { .. } => verdict(&r.rpc, None),
        RequestKind::Form(_) => json!({ "jsonrpc": "2.0", "id": r.rpc, "result": { "action": "cancel" } }),
    }
}

/// File allegato come link: l'agente lo legge da sé.
fn link(a: &Attachment) -> Value {
    let name = a.path.rsplit(['/', '\\']).next().unwrap_or(&a.path);
    let mut path = String::new();
    for b in a.path.replace('\\', "/").bytes() {
        match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'/' | b':' | b'-' | b'_' | b'.' | b'~' => path.push(b as char),
            b => path.push_str(&format!("%{b:02X}")),
        }
    }
    let uri = match path.strip_prefix("//") {
        Some(share) => format!("file://{share}"),
        None => format!("file:///{}", path.trim_start_matches('/')),
    };
    let mut link = json!({ "type": "resource_link", "uri": uri, "name": name });
    if !a.mime.is_empty() {
        link["mimeType"] = a.mime.as_str().into();
    }
    link
}

/// Modulo di `elicitation/create` come domande: scelte singole o multiple e testo libero. `None` se
/// ha un campo obbligatorio di un altro tipo.
fn form(schema: &Value, message: &str) -> Option<(Vec<Question>, Vec<Field>)> {
    let properties = schema["properties"].as_object()?;
    let required = |key: &str| list(&schema["required"]).any(|r| r == key);
    let (mut questions, mut fields) = (Vec::new(), Vec::new());
    for (key, p) in properties {
        // Risposta scritta a mano accanto a una scelta: è la stessa domanda.
        if key.strip_suffix("_custom").is_some_and(|base| properties.contains_key(base)) {
            continue;
        }
        let multi = p["type"] == "array";
        let source = if multi { &p["items"] } else { p };
        let titled = list(&source["oneOf"]).chain(list(&source["anyOf"]));
        let mut values: Vec<(String, Choice)> = titled
            .filter_map(|o| {
                let value = o["const"].as_str()?;
                let label = o["title"].as_str().filter(|t| !t.is_empty()).unwrap_or(value).to_string();
                Some((value.to_string(), Choice { label, description: text(o, "description").to_string() }))
            })
            .collect();
        if values.is_empty() {
            let plain = |v: &str| (v.to_string(), Choice { label: v.to_string(), description: String::new() });
            values = list(&source["enum"]).filter_map(Value::as_str).map(plain).collect();
        }
        if (p["type"] != "string" && !multi) || (multi && values.is_empty()) {
            if required(key) {
                return None;
            }
            continue;
        }
        let (title, description) = (text(p, "title"), text(p, "description"));
        let ask = [description, title, message].into_iter().find(|t| !t.is_empty()).unwrap_or(key);
        let custom = format!("{key}_custom");
        let options: Vec<Choice> = values.iter().map(|(_, c)| c.clone()).collect();
        // Le etichette tornano come risposta: due uguali non si distinguerebbero.
        if options.iter().enumerate().any(|(i, o)| options[..i].iter().any(|p| p.label == o.label)) {
            return None;
        }
        let values = values.into_iter().map(|(value, c)| (c.label, value)).collect();
        questions.push(Question {
            id: key.clone(),
            header: if description.is_empty() { String::new() } else { title.to_string() },
            text: ask.to_string(),
            options,
            multi,
        });
        fields.push(Field { key: key.clone(), custom: properties.contains_key(&custom).then_some(custom), values, multi });
    }
    (!questions.is_empty()).then_some((questions, fields))
}

/// Contenuto da mandare per le risposte; `Err` con le parole dell'utente se il modulo non ha un
/// campo per scriverle.
fn form_answer(fields: &[Field], answers: &[Answer]) -> Result<Value, String> {
    let mut content = serde_json::Map::new();
    for (f, a) in fields.iter().zip(answers) {
        let picked: Vec<&str> = f.values.iter().filter(|(label, _)| a.choices.contains(label)).map(|(_, v)| v.as_str()).collect();
        if f.multi && !picked.is_empty() {
            content.insert(f.key.clone(), json!(picked));
        } else if let Some(value) = picked.first() {
            content.insert(f.key.clone(), json!(value));
        }
        let Some(words) = a.text.as_deref().map(str::trim).filter(|t| !t.is_empty()) else { continue };
        match &f.custom {
            Some(custom) => content.insert(custom.clone(), json!(words)),
            None if f.values.is_empty() => content.insert(f.key.clone(), json!(words)),
            None => return Err(words.to_string()),
        };
    }
    Ok(Value::Object(content))
}

#[path = "acp_aside.rs"]
mod aside;

#[cfg(test)]
#[path = "acp_tests.rs"]
mod tests;
