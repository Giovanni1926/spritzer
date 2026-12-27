//! Delega a un agente del progetto (#261): lato di controllo.
//!
//! [`DelegateHub`] tiene il server MCP di sessione (`spritzer mcp --delegate`, in
//! `boundary::cli::mcp::delegate`), i token legati alle conversazioni e le sessioni dei delegati.
//! Non conosce l'interfaccia: riceve dal chiamante una [`ParentView`] della conversazione
//! delegante e restituisce [`Notice`] da mostrare all'utente. L'aggancio all'`App` è in fondo al
//! file (token e server alla sola sessione della chat, `Wake::Delegate`, interruzione e chiusura).
//!
//! Una conversazione ha al più una delega alla volta; il delegato parte nella stessa cartella,
//! senza il server MCP di delega (un solo livello), con i permessi decisi da
//! `entity::chat::delegation::decide_permission` senza mai fermarsi ad aspettare l'utente.

use super::App;
use super::panes::PaneState;
use crate::boundary::cli::mcp::delegate::{BridgeCommand, BridgeEvent, DelegateServer, SlotInfo};
use crate::boundary::cli::mcp::SUBCOMMAND as MCP_SUBCOMMAND;
use crate::boundary::platform::pty::Job;
use crate::boundary::system::agent_chat::{self, ChatInbox, ChatSession, SessionMcp, StartOptions};
use crate::boundary::system::project_agents as disk;
use crate::boundary::system::trust;
use crate::control::input::{Wake, Waker};
use crate::entity::chat::delegation::{
    self, CheckError, DelegateDecision, DelegateOutcome, CODEX_TOOL_TIMEOUT_SEC, ENV_ADDR, ENV_TOKEN, FLAG_DELEGATE, MCP_SERVER,
};
use crate::entity::chat::project_agents::ProjectAgent;
use crate::entity::chat::{
    ChatError, ChatEvent, Conversation, Engine, ErrorKind, PermissionMode, Reply, Rule, TurnEnd, UserMessage,
};
use crate::entity::config::Config;
use crate::entity::layout::PaneId;
use serde_json::Value;
use std::collections::{BTreeSet, HashMap};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::mpsc::Sender;
use std::sync::Arc;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

/// Ciò che il hub deve sapere della conversazione che delega.
#[derive(Clone, Debug)]
pub struct ParentView {
    pub caller: Engine,
    pub cwd: PathBuf,
    /// Agenti del progetto spenti in questa conversazione.
    pub off: BTreeSet<String>,
    pub mode: PermissionMode,
    /// Regole «Consenti sempre» già scelte nella conversazione principale.
    pub rules: Vec<Rule>,
    pub trust_file: Option<PathBuf>,
    pub book_file: Option<PathBuf>,
}

/// Errore leggibile da mostrare all'utente nella conversazione delegante.
pub struct Notice {
    pub pane: u32,
    pub error: ChatError,
}

/// Strumento di delega richiesto dal ponte MCP, già validato negli argomenti.
#[derive(Clone, Debug, PartialEq, Eq)]
enum DelegateCall {
    Start { agent: String, task: String },
    Message { id: String, text: String },
    Result { id: String },
    Stop { id: String },
}

fn arg_text(args: &Value, key: &str) -> String {
    args.get(key).and_then(Value::as_str).unwrap_or_default().trim().to_string()
}

fn parse_call(name: &str, args: &Value) -> Result<DelegateCall, String> {
    match name {
        delegation::TOOL_DELEGATE => Ok(DelegateCall::Start { agent: arg_text(args, "agent"), task: arg_text(args, "task") }),
        delegation::TOOL_MESSAGE => {
            let id = arg_text(args, "id");
            if id.is_empty() {
                return Err("Manca l'identificativo della delega (`id`).".into());
            }
            let text = arg_text(args, "text");
            if text.is_empty() {
                return Err("Il testo del messaggio per il delegato è vuoto.".into());
            }
            Ok(DelegateCall::Message { id, text })
        }
        delegation::TOOL_RESULT => {
            let id = arg_text(args, "id");
            if id.is_empty() {
                return Err("Manca l'identificativo della delega (`id`).".into());
            }
            Ok(DelegateCall::Result { id })
        }
        delegation::TOOL_STOP => {
            let id = arg_text(args, "id");
            if id.is_empty() {
                return Err("Manca l'identificativo della delega (`id`).".into());
            }
            Ok(DelegateCall::Stop { id })
        }
        other => Err(format!("Strumento di delega sconosciuto: «{}».", delegation_visible_name(other))),
    }
}

fn delegation_visible_name(s: &str) -> String {
    crate::entity::chat::project_agents::visible(s)
}

struct Slot {
    token: String,
    next_run: u64,
    run: Option<DelegateRun>,
}

struct DelegateRun {
    id: String,
    agent: ProjectAgent,
    parent_mode: PermissionMode,
    cwd: PathBuf,
    conversation: Conversation,
    session: Option<ChatSession>,
    key: Option<u32>,
    /// Indice del primo blocco del turno corrente in `conversation.entries()`.
    turn_from: usize,
    turn_started: Instant,
    status: Option<String>,
    last_error: Option<ChatError>,
    denials: Vec<String>,
    waiter: Option<Sender<BridgeEvent>>,
    last_result: Option<String>,
}

struct Finalized {
    text: String,
    notice: Option<ChatError>,
}

/// Server MCP e sessioni di delega di tutte le conversazioni aperte.
pub struct DelegateHub {
    server: Option<DelegateServer>,
    inbox: Arc<ChatInbox>,
    slots: HashMap<u32, Slot>,
    /// Chiave della coda eventi del delegato → conversazione delegante.
    keys: HashMap<u32, u32>,
    next_key: u32,
}

fn session_mcp(addr: SocketAddr, token: &str) -> Option<SessionMcp> {
    let exe = std::env::current_exe().ok()?;
    Some(SessionMcp {
        name: MCP_SERVER.to_string(),
        command: exe,
        args: vec![MCP_SUBCOMMAND.to_string(), FLAG_DELEGATE.to_string()],
        env: vec![(ENV_ADDR.to_string(), addr.to_string()), (ENV_TOKEN.to_string(), token.to_string())],
        tool_timeout_sec: CODEX_TOOL_TIMEOUT_SEC,
    })
}

fn start_failure(agent: &ProjectAgent, err: &ChatError, verb: &str) -> (String, ChatError) {
    let message = format!("{verb} il delegato «{}» ({}): {}", agent.name, agent.engine.name(), err.message);
    let mut text = format!("Esito: errore\n{message}");
    if let Some(detail) = err.detail.as_deref().map(str::trim).filter(|d| !d.is_empty()) {
        text.push_str(&format!("\nDettaglio: {detail}"));
    }
    let notice = ChatError { kind: err.kind, message: format!("Delegato «{}» ({}): {}", agent.name, agent.engine.name(), err.message), detail: err.detail.clone() };
    (text, notice)
}

fn reply_done(reply: Sender<BridgeEvent>, text: impl Into<String>, is_error: bool) {
    let _ = reply.send(BridgeEvent::Done { text: text.into(), is_error });
}

fn finalize_run(run: &mut DelegateRun, end: TurnEnd, note: Option<&str>) -> Finalized {
    let entries = run.conversation.entries();
    let from = run.turn_from.min(entries.len());
    let report = delegation::extract_report(&entries[from..]);
    let files = delegation::touched_files(entries);
    let outcome = delegation::decide_outcome(Some(end), false, run.last_error.is_some(), !run.denials.is_empty());
    let mut details: Vec<String> = Vec::new();
    if let Some(e) = &run.last_error {
        let mut s = e.message.clone();
        if let Some(d) = e.detail.as_deref().map(str::trim).filter(|d| !d.is_empty()) {
            s.push_str(&format!(" — {d}"));
        }
        details.push(s);
    }
    if !run.denials.is_empty() {
        details.push(format!("permessi o richieste rifiutate: {}", run.denials.join("; ")));
    }
    if let Some(n) = note.map(str::trim).filter(|n| !n.is_empty()) {
        details.push(n.to_string());
    }
    let detail = (!details.is_empty()).then(|| details.join(" · "));
    let can_continue = run.session.is_some() || run.conversation.session().is_some();
    let text = delegation::format_finished(&run.id, &run.agent.name, run.agent.engine, outcome, &files, detail.as_deref(), &report, can_continue);
    run.last_result = Some(text.clone());
    run.status = None;
    if let Some(w) = run.waiter.take() {
        let _ = w.send(BridgeEvent::Done { text: text.clone(), is_error: false });
    }
    let notice = (outcome == DelegateOutcome::Error).then(|| match &run.last_error {
        Some(e) => ChatError {
            kind: e.kind,
            message: format!("Delegato «{}» ({}): {}", run.agent.name, run.agent.engine.name(), e.message),
            detail: e.detail.clone(),
        },
        None => ChatError {
            kind: ErrorKind::Other,
            message: format!("Delegato «{}» ({}): il turno è fallito", run.agent.name, run.agent.engine.name()),
            detail: note.map(str::to_string),
        },
    });
    Finalized { text, notice }
}

/// Interrompe subito il turno del delegato: comando di interruzione, processo fermato, turno
/// chiuso come interrotto e resoconto finale inviato a chi aspettava.
fn stop_run(run: &mut DelegateRun, keys: &mut HashMap<u32, u32>, note: &str) -> Finalized {
    if let Some(session) = &run.session {
        for cmd in run.conversation.interrupt().commands {
            session.command(cmd);
        }
    }
    if let Some(session) = run.session.take() {
        session.stop();
    }
    if let Some(key) = run.key.take() {
        keys.remove(&key);
    }
    let now = now_ms();
    if run.conversation.turn_started().is_some() {
        let _ = run.conversation.apply(ChatEvent::TurnEnded { end: TurnEnd::Interrupted }, now);
    }
    finalize_run(run, TurnEnd::Interrupted, Some(note))
}

impl DelegateHub {
    pub fn new(waker: Waker) -> Self {
        let inbox = Arc::new(ChatInbox::with_wake(waker.clone(), Wake::Delegate));
        let server = DelegateServer::start(waker);
        Self { server, inbox, slots: HashMap::new(), keys: HashMap::new(), next_key: 1 }
    }

    fn alloc_key(&mut self) -> u32 {
        let key = self.next_key;
        self.next_key = self.next_key.wrapping_add(1).max(1);
        key
    }

    fn pane_of_token(&self, token: &str) -> Option<u32> {
        self.slots.iter().find(|(_, s)| s.token == token).map(|(pane, _)| *pane)
    }

    /// Registra (o aggiorna) il token della conversazione `pane` e restituisce il server MCP da
    /// passare alla sua sessione. `None` se il ponte locale non è partito.
    pub fn register(&mut self, pane: u32, info: SlotInfo) -> Option<SessionMcp> {
        let server = self.server.as_ref()?;
        let addr = server.addr();
        let token = match self.slots.get_mut(&pane) {
            Some(slot) => {
                let token = slot.token.clone();
                server.upsert_slot(&token, info);
                token
            }
            None => {
                let token = DelegateServer::new_token();
                server.upsert_slot(&token, info);
                self.slots.insert(pane, Slot { token: token.clone(), next_run: 0, run: None });
                token
            }
        };
        session_mcp(addr, &token)
    }

    /// Aggiorna i dati del token esistente (per esempio gli interruttori degli agenti cambiati).
    pub fn refresh(&mut self, pane: u32, info: SlotInfo) {
        let Some(server) = self.server.as_ref() else { return };
        let Some(slot) = self.slots.get_mut(&pane) else { return };
        server.upsert_slot(&slot.token, info);
    }

    /// Chiude la delega della conversazione e revoca il suo token.
    pub fn close(&mut self, pane: u32) {
        if let Some(slot) = self.slots.remove(&pane) {
            if let Some(server) = &self.server {
                server.remove_slot(&slot.token);
            }
            if let Some(mut run) = slot.run {
                if run.conversation.turn_started().is_some() {
                    let _ = stop_run(&mut run, &mut self.keys, "la conversazione è stata chiusa");
                } else {
                    if let Some(key) = run.key.take() {
                        self.keys.remove(&key);
                    }
                    if let Some(session) = run.session.take() {
                        session.stop();
                    }
                    if let Some(w) = run.waiter.take() {
                        let _ = w.send(BridgeEvent::Done { text: "La conversazione di Spritzer è stata chiusa.".into(), is_error: true });
                    }
                }
            }
        }
    }

    /// Chiude tutte le deleghe (uscita dell'app).
    pub fn close_all(&mut self) {
        let panes: Vec<u32> = self.slots.keys().copied().collect();
        for pane in panes {
            self.close(pane);
        }
        self.keys.clear();
        self.server = None;
    }

    /// Il delegante è stato fermato: ferma anche il delegato se sta lavorando.
    pub fn interrupt(&mut self, pane: u32) {
        let keys = &mut self.keys;
        let Some(slot) = self.slots.get_mut(&pane) else { return };
        let Some(run) = slot.run.as_mut() else { return };
        if run.conversation.turn_started().is_some() {
            let _ = stop_run(run, keys, "interrotto perché il delegante è stato fermato");
        }
    }

    fn dispose_old_run(&mut self, run: DelegateRun) {
        if let Some(key) = run.key {
            self.keys.remove(&key);
        }
        let mut session = run.session;
        if let Some(s) = session.take() {
            s.stop();
        }
        if let Some(w) = run.waiter {
            let _ = w.send(BridgeEvent::Done { text: "La delega è stata sostituita da una nuova delega.".into(), is_error: true });
        }
    }

    fn open_session(&mut self, engine: Engine, options: &StartOptions, job: Option<&Job>) -> Result<(ChatSession, u32), ChatError> {
        let key = self.alloc_key();
        let inbox = self.inbox.clone();
        agent_chat::open(key, engine, options, job, inbox).map(|s| (s, key))
    }

    fn handle_event(&mut self, key: u32, pane: u32, event: ChatEvent, parent_rules: &[Rule], notices: &mut Vec<Notice>) {
        let now = now_ms();
        let Some(slot) = self.slots.get_mut(&pane) else { return };
        let Some(run) = slot.run.as_mut() else { return };
        if run.key != Some(key) {
            return;
        }
        let progress = delegation::step_progress(&run.agent.name, run.agent.engine, &event);
        let turn_end = match &event {
            ChatEvent::TurnEnded { end } => Some(*end),
            _ => None,
        };
        let exited = match &event {
            ChatEvent::Exited { code, stderr } => Some((*code, stderr.clone())),
            _ => None,
        };
        match &event {
            ChatEvent::Status { text: Some(t) } if !t.trim().is_empty() => run.status = Some(t.clone()),
            ChatEvent::Error { error } => run.last_error = Some(error.clone()),
            _ => {}
        }
        let was_active = run.conversation.turn_started().is_some();
        let outcome = run.conversation.apply(event, now);
        if let Some(session) = &run.session {
            for cmd in outcome.commands {
                session.command(cmd);
            }
        }
        if let Some(msg) = progress
            && let Some(w) = &run.waiter
        {
            let _ = w.send(BridgeEvent::Progress(msg));
        }
        let pending: Vec<_> = run.conversation.pending().to_vec();
        for p in pending {
            match delegation::decide_permission(&run.cwd, run.parent_mode, parent_rules, &p) {
                DelegateDecision::Allow => {
                    let out = run.conversation.answer(p.id(), Reply::Allow, None, now);
                    if let Some(session) = &run.session {
                        for cmd in out.commands {
                            session.command(cmd);
                        }
                    }
                }
                DelegateDecision::Deny { message, summary } => {
                    run.denials.push(summary);
                    let out = run.conversation.answer(p.id(), Reply::Deny { message: Some(message) }, None, now);
                    if let Some(session) = &run.session {
                        for cmd in out.commands {
                            session.command(cmd);
                        }
                    }
                }
            }
        }
        if let Some(end) = turn_end {
            let fin = finalize_run(run, end, None);
            if let Some(error) = fin.notice {
                notices.push(Notice { pane, error });
            }
        }
        if let Some((code, stderr)) = exited {
            if let Some(session) = run.session.take() {
                session.stop();
            }
            if let Some(old_key) = run.key.take() {
                self.keys.remove(&old_key);
            }
            if was_active && turn_end.is_none() && run.last_result.is_none() {
                let detail = match (code, stderr.trim()) {
                    (Some(c), s) if !s.is_empty() => format!("Il processo del delegato è uscito (codice {c}): {s}"),
                    (Some(c), _) => format!("Il processo del delegato è uscito (codice {c})"),
                    (None, s) if !s.is_empty() => format!("Il processo del delegato è uscito: {s}"),
                    _ => "Il processo del delegato è uscito".to_string(),
                };
                if run.last_error.is_none() {
                    run.last_error = Some(ChatError::new(ErrorKind::Process, detail));
                }
                let fin = finalize_run(run, TurnEnd::Failed, None);
                if let Some(error) = fin.notice {
                    notices.push(Notice { pane, error });
                }
            }
        }
    }

    fn handle_call(
        &mut self,
        token: String,
        name: String,
        args: &Value,
        reply: Sender<BridgeEvent>,
        config: &Config,
        job: Option<&Job>,
        parents: &mut dyn FnMut(u32) -> Option<ParentView>,
        notices: &mut Vec<Notice>,
    ) {
        let Some(pane) = self.pane_of_token(&token) else {
            reply_done(reply, "Token di delega non valido o conversazione chiusa.", true);
            return;
        };
        let call = match parse_call(&name, args) {
            Ok(c) => c,
            Err(msg) => {
                reply_done(reply, msg, true);
                return;
            }
        };
        match call {
            DelegateCall::Start { agent, task } => self.call_delegate(pane, &agent, &task, reply, config, job, parents, notices),
            DelegateCall::Message { id, text } => self.call_message(pane, &id, &text, reply, config, job, parents, notices),
            DelegateCall::Result { id } => self.call_result(pane, &id, reply),
            DelegateCall::Stop { id } => self.call_stop(pane, &id, reply),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn call_delegate(
        &mut self,
        pane: u32,
        requested_agent: &str,
        task: &str,
        reply: Sender<BridgeEvent>,
        config: &Config,
        job: Option<&Job>,
        parents: &mut dyn FnMut(u32) -> Option<ParentView>,
        notices: &mut Vec<Notice>,
    ) {
        let Some(parent) = parents(pane) else {
            reply_done(reply, "La conversazione delegante non è più aperta.", true);
            return;
        };
        let parsed = disk::load(&parent.cwd).parsed;
        let book = disk::load_book(parent.book_file.as_deref());
        let folder_key = trust::folder_key(&parent.cwd);
        let trusted = trust::is_trusted(parent.trust_file.as_deref(), &parent.cwd);
        let active = self
            .slots
            .get(&pane)
            .and_then(|s| s.run.as_ref())
            .filter(|r| r.conversation.turn_started().is_some())
            .map(|r| (r.id.clone(), r.agent.name.clone()));
        let checked = delegation::check_start(
            parent.mode,
            active.as_ref().map(|(id, agent)| (id.as_str(), agent.as_str())),
            &parsed,
            &book,
            folder_key.as_deref(),
            trusted,
            &parent.off,
            requested_agent,
            task,
        );
        let agent = match checked {
            Ok(a) => a,
            Err(e) => {
                let text = check_error_message(&e);
                reply_done(reply, text, true);
                return;
            }
        };
        let old = self.slots.get_mut(&pane).and_then(|s| s.run.take());
        if let Some(old) = old {
            self.dispose_old_run(old);
        }
        let run_id = {
            let Some(slot) = self.slots.get_mut(&pane) else {
                reply_done(reply, "La conversazione delegante non è più aperta.", true);
                return;
            };
            slot.next_run += 1;
            format!("d{}", slot.next_run)
        };
        let mode = delegation::delegate_start_mode(parent.mode, agent.engine);
        let options = StartOptions {
            trusted: true,
            command: super::chat_glue::command_of(agent.engine, config),
            cwd: parent.cwd.clone(),
            resume: None,
            model: agent.model.clone().filter(|m| !m.is_empty()),
            effort: agent.effort.clone().filter(|e| !e.is_empty()),
            mode,
            mcp: None,
        };
        let (session, key) = match self.open_session(agent.engine, &options, job) {
            Ok(opened) => opened,
            Err(err) => {
                let (text, notice) = start_failure(&agent, &err, "Impossibile avviare");
                reply_done(reply, text, true);
                notices.push(Notice { pane, error: notice });
                return;
            }
        };
        let mut conversation = Conversation::new(mode);
        let turn_from = conversation.entries().len();
        let out = conversation.send(
            UserMessage { text: task.to_string(), from: Some(parent.caller.name().to_string()), ..Default::default() },
            now_ms(),
        );
        for cmd in out.commands {
            session.command(cmd);
        }
        let _ = reply.send(BridgeEvent::Started { id: run_id.clone() });
        let run = DelegateRun {
            id: run_id,
            agent,
            parent_mode: parent.mode,
            cwd: parent.cwd,
            conversation,
            session: Some(session),
            key: Some(key),
            turn_from,
            turn_started: Instant::now(),
            status: None,
            last_error: None,
            denials: Vec::new(),
            waiter: Some(reply),
            last_result: None,
        };
        if let Some(slot) = self.slots.get_mut(&pane) {
            slot.run = Some(run);
        }
        self.keys.insert(key, pane);
    }

    #[allow(clippy::too_many_arguments)]
    fn call_message(
        &mut self,
        pane: u32,
        id: &str,
        text: &str,
        reply: Sender<BridgeEvent>,
        config: &Config,
        job: Option<&Job>,
        parents: &mut dyn FnMut(u32) -> Option<ParentView>,
        notices: &mut Vec<Notice>,
    ) {
        let Some(parent) = parents(pane) else {
            reply_done(reply, "La conversazione delegante non è più aperta.", true);
            return;
        };
        let current = self.slots.get(&pane).and_then(|s| s.run.as_ref());
        let Some(run) = current else {
            reply_done(reply, format!("Nessuna delega in questa conversazione per l'id «{id}»."), true);
            return;
        };
        if run.id != id {
            reply_done(
                reply,
                format!("L'id «{id}» non corrisponde all'ultima delega di questa conversazione (id «{}»).", run.id),
                true,
            );
            return;
        }
        if run.conversation.turn_started().is_some() {
            reply_done(
                reply,
                format!("La delega {id} è ancora al lavoro: usa `delegate_result` con id \"{id}\" per attendere il risultato."),
                true,
            );
            return;
        }
        if run.waiter.is_some() {
            reply_done(reply, format!("C'è già una chiamata in attesa per la delega {id}."), true);
            return;
        }
        let needs_open = run.session.is_none();
        let agent = run.agent.clone();
        let cwd = run.cwd.clone();
        let mode = run.conversation.mode();
        let resume = run.conversation.session().map(str::to_string);
        if needs_open {
            if !trust::is_trusted(parent.trust_file.as_deref(), &cwd) {
                reply_done(reply, "La cartella del progetto non è più fidata in Spritzer: non si può riprendere il delegato.", true);
                return;
            }
            let options = StartOptions {
                trusted: true,
                command: super::chat_glue::command_of(agent.engine, config),
                cwd: cwd.clone(),
                resume,
                model: agent.model.clone().filter(|m| !m.is_empty()),
                effort: agent.effort.clone().filter(|e| !e.is_empty()),
                mode,
                mcp: None,
            };
            match self.open_session(agent.engine, &options, job) {
                Ok((session, key)) => {
                    let old_key = {
                        let Some(slot) = self.slots.get_mut(&pane) else { return };
                        let Some(run) = slot.run.as_mut() else { return };
                        run.session = Some(session);
                        run.key.replace(key)
                    };
                    if let Some(old) = old_key {
                        self.keys.remove(&old);
                    }
                    self.keys.insert(key, pane);
                }
                Err(err) => {
                    let (text, notice) = start_failure(&agent, &err, "Impossibile riprendere");
                    reply_done(reply, text, true);
                    notices.push(Notice { pane, error: notice });
                    return;
                }
            }
        }
        let now = now_ms();
        let Some(slot) = self.slots.get_mut(&pane) else { return };
        let Some(run) = slot.run.as_mut() else { return };
        let turn_from = run.conversation.entries().len();
        run.last_error = None;
        run.denials.clear();
        run.last_result = None;
        run.status = None;
        run.turn_from = turn_from;
        run.turn_started = Instant::now();
        let out = run.conversation.send(
            UserMessage { text: text.to_string(), from: Some(parent.caller.name().to_string()), ..Default::default() },
            now,
        );
        if let Some(session) = &run.session {
            for cmd in out.commands {
                session.command(cmd);
            }
        }
        let _ = reply.send(BridgeEvent::Started { id: run.id.clone() });
        run.waiter = Some(reply);
    }

    fn call_result(&mut self, pane: u32, id: &str, reply: Sender<BridgeEvent>) {
        let Some(slot) = self.slots.get_mut(&pane) else {
            reply_done(reply, format!("Nessuna delega in questa conversazione per l'id «{id}»."), true);
            return;
        };
        let Some(run) = slot.run.as_mut() else {
            reply_done(reply, format!("Nessuna delega in questa conversazione per l'id «{id}»."), true);
            return;
        };
        if run.id != id {
            reply_done(
                reply,
                format!("L'id «{id}» non corrisponde all'ultima delega di questa conversazione (id «{}»).", run.id),
                true,
            );
            return;
        }
        if let Some(text) = &run.last_result {
            reply_done(reply, text.clone(), false);
            return;
        }
        if run.conversation.turn_started().is_none() {
            reply_done(reply, format!("La delega {id} non è in corso."), true);
            return;
        }
        if run.waiter.is_some() {
            reply_done(reply, format!("C'è già una chiamata in attesa per la delega {id}."), true);
            return;
        }
        let _ = reply.send(BridgeEvent::Started { id: run.id.clone() });
        run.waiter = Some(reply);
    }

    fn call_stop(&mut self, pane: u32, id: &str, reply: Sender<BridgeEvent>) {
        let Some(slot) = self.slots.get_mut(&pane) else {
            reply_done(reply, format!("Nessuna delega in questa conversazione per l'id «{id}»."), true);
            return;
        };
        let Some(run) = slot.run.as_mut() else {
            reply_done(reply, format!("Nessuna delega in questa conversazione per l'id «{id}»."), true);
            return;
        };
        if run.id != id {
            reply_done(
                reply,
                format!("L'id «{id}» non corrisponde all'ultima delega di questa conversazione (id «{}»).", run.id),
                true,
            );
            return;
        }
        if run.last_result.is_some() && run.conversation.turn_started().is_none() {
            reply_done(reply, run.last_result.clone().unwrap_or_default(), false);
            return;
        }
        let fin = stop_run(run, &mut self.keys, "fermato con `delegate_stop`");
        reply_done(reply, fin.text, false);
    }

    fn handle_still_working(&mut self, token: &str, id: Option<String>, reply: Sender<(String, bool)>) {
        let Some(pane) = self.pane_of_token(token) else {
            let _ = reply.send(("Token di delega non valido o conversazione chiusa.".into(), true));
            return;
        };
        let Some(slot) = self.slots.get_mut(&pane) else {
            let _ = reply.send(("Conversazione chiusa.".into(), true));
            return;
        };
        let Some(run) = slot.run.as_mut() else {
            let _ = reply.send(("Nessuna delega in corso.".into(), true));
            return;
        };
        if let Some(wanted) = id.as_deref().filter(|wanted| *wanted != run.id) {
            let _ = reply.send((format!("La delega «{wanted}» non è più quella in corso (id «{}»).", run.id), true));
            return;
        }
        if run.conversation.turn_started().is_none() {
            if let Some(text) = &run.last_result {
                let _ = reply.send((text.clone(), false));
            } else {
                let _ = reply.send((format!("La delega {} non è in corso.", run.id), true));
            }
            return;
        }
        run.waiter = None;
        let elapsed = run.turn_started.elapsed().as_secs();
        let activity = delegation::last_activity_summary(run.conversation.entries(), run.status.as_deref());
        let files = delegation::touched_files(run.conversation.entries());
        let text = delegation::format_still_working(&run.id, &run.agent.name, run.agent.engine, elapsed, &activity, &files);
        let _ = reply.send((text, false));
    }

    /// Elabora eventi dei delegati e chiamate del ponte MCP. `parents` fornisce la vista della
    /// conversazione delegante al momento della chiamata; gli errori da mostrare all'utente sono
    /// restituiti come [`Notice`].
    pub fn pump(&mut self, config: &Config, job: Option<&Job>, parents: &mut dyn FnMut(u32) -> Option<ParentView>) -> Vec<Notice> {
        let mut notices = Vec::new();
        let events = self.inbox.drain();
        for (key, event) in events {
            let Some(pane) = self.keys.get(&key).copied() else { continue };
            let rules = parents(pane).map(|p| p.rules).unwrap_or_default();
            self.handle_event(key, pane, event, &rules, &mut notices);
        }
        let commands = self.server.as_ref().map(DelegateServer::drain).unwrap_or_default();
        for cmd in commands {
            match cmd {
                BridgeCommand::Call { token, name, args, reply } => {
                    self.handle_call(token, name, &args, reply, config, job, parents, &mut notices);
                }
                BridgeCommand::StillWorking { token, id, reply } => self.handle_still_working(&token, id, reply),
            }
        }
        notices
    }
}

fn check_error_message(error: &CheckError) -> String {
    error.message()
}

// ---------- aggancio all'App ----------

/// Cartella del pane: tab che lo contiene (per gli interruttori degli agenti del workspace), con
/// ripiego su `Agenti del progetto` del pane.
fn pane_off(tabs: &[crate::control::workspace::Tab], id: PaneId, fallback: &BTreeSet<String>) -> BTreeSet<String> {
    tabs.iter()
        .find(|t| t.layout.contains(id) || t.parked.contains(&id))
        .map(|t| t.settings.agents_off.clone())
        .unwrap_or_else(|| fallback.clone())
}

impl App {
    fn parent_slot_info(&self, id: PaneId) -> Option<SlotInfo> {
        let p = self.panes.get(&id)?;
        let chat = p.chat()?;
        let off = pane_off(&self.tabs, id, &chat.start.project.off);
        Some(SlotInfo {
            caller: chat.engine,
            cwd: PathBuf::from(&p.cwd),
            off,
            trust_file: trust::path(),
            book_file: disk::book_path(),
            wait_limit: None,
        })
    }

    /// Token e server MCP da passare alla sessione della chat `id` (mai ai terminali né ai
    /// delegati).
    pub(super) fn delegate_session_mcp(&mut self, id: PaneId) -> Option<SessionMcp> {
        let info = self.parent_slot_info(id)?;
        self.delegate.register(id.0, info)
    }

    /// Gli interruttori degli agenti del progetto sono cambiati: si aggiorna il token della chat.
    pub(super) fn delegate_refresh_slot(&mut self, id: PaneId) {
        if let Some(info) = self.parent_slot_info(id) {
            self.delegate.refresh(id.0, info);
        }
    }

    /// La chat si chiude (o passa al terminale, o perde la fiducia): si ferma il delegato e si
    /// revoca il token.
    pub(super) fn delegate_close_pane(&mut self, id: PaneId) {
        self.delegate.close(id.0);
    }

    /// Il delegante è stato interrotto: si ferma anche il delegato.
    pub(super) fn delegate_interrupt_pane(&mut self, id: PaneId) {
        self.delegate.interrupt(id.0);
    }

    /// All'uscita dell'app.
    pub(super) fn delegate_shutdown(&mut self) {
        self.delegate.close_all();
    }

    /// Eventi dei delegati e chiamate del ponte MCP (`Wake::Delegate`).
    pub(super) fn delegate_wake(&mut self) {
        let notices = {
            let App { delegate, panes, config, job, tabs, .. } = self;
            let trust_file = trust::path();
            let book_file = disk::book_path();
            delegate.pump(config, job.as_ref(), &mut |pane| {
                let id = PaneId(pane);
                let p = panes.get(&id)?;
                let chat = p.chat()?;
                Some(ParentView {
                    caller: chat.engine,
                    cwd: PathBuf::from(&p.cwd),
                    off: pane_off(tabs, id, &chat.start.project.off),
                    mode: chat.conversation.mode(),
                    rules: chat.conversation.rules().to_vec(),
                    trust_file: trust_file.clone(),
                    book_file: book_file.clone(),
                })
            })
        };
        for notice in notices {
            self.delegate_notify(notice.pane, notice.error);
        }
    }

    fn delegate_notify(&mut self, pane: u32, error: ChatError) {
        let id = PaneId(pane);
        if self.panes.get(&id).and_then(PaneState::chat).is_none() {
            return;
        }
        self.chat_act(id, |c, now| c.apply(ChatEvent::Error { error }, now));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn strumenti_e_argomenti_del_ponte() {
        assert_eq!(
            parse_call("delegate", &json!({ "agent": " revisore ", "task": " controlla " })),
            Ok(DelegateCall::Start { agent: "revisore".into(), task: "controlla".into() })
        );
        assert_eq!(
            parse_call("delegate_message", &json!({ "id": "d1", "text": "ora i test" })),
            Ok(DelegateCall::Message { id: "d1".into(), text: "ora i test".into() })
        );
        assert_eq!(parse_call("delegate_result", &json!({ "id": "d1" })), Ok(DelegateCall::Result { id: "d1".into() }));
        assert_eq!(parse_call("delegate_stop", &json!({ "id": "d2" })), Ok(DelegateCall::Stop { id: "d2".into() }));
        assert!(parse_call("delegate_result", &json!({})).unwrap_err().contains("id"));
        assert!(parse_call("delegate_stop", &json!({ "id": "  " })).unwrap_err().contains("id"));
        assert!(parse_call("delegate_message", &json!({ "id": "d1", "text": "  " })).unwrap_err().contains("vuoto"));
        assert!(parse_call("altro", &json!({})).unwrap_err().contains("sconosciuto"));
        assert_eq!(parse_call("delegate", &json!({})), Ok(DelegateCall::Start { agent: String::new(), task: String::new() }));
    }

    #[test]
    fn errore_di_avvio_leggibile_per_delegante_e_utente() {
        let agent = ProjectAgent { name: "revisore".into(), engine: Engine::Codex, model: None, effort: None, goal: "g".into() };
        let err = ChatError::new(ErrorKind::NotInstalled, "Agente non trovato su questo computer").detail("codex");
        let (text, notice) = start_failure(&agent, &err, "Impossibile avviare");
        assert!(text.contains("Esito: errore"));
        assert!(text.contains("revisore") && text.contains("Codex") && text.contains("Agente non trovato"));
        assert!(text.contains("codex"));
        assert_eq!(notice.kind, ErrorKind::NotInstalled);
        assert!(notice.message.contains("revisore") && notice.message.contains("Agente non trovato"));
        assert_eq!(notice.detail.as_deref(), Some("codex"));
    }

    #[test]
    fn interruttori_dalla_tab_o_dal_pane() {
        let mut tabs = vec![crate::control::workspace::Tab::new("1".into(), crate::entity::layout::Layout::new(PaneId(1)), String::new())];
        let off = BTreeSet::from(["a".to_string()]);
        let fallback = BTreeSet::from(["b".to_string()]);
        tabs[0].settings.agents_off = off.clone();
        assert_eq!(pane_off(&tabs, PaneId(1), &fallback), off);
        assert_eq!(pane_off(&tabs, PaneId(2), &fallback), fallback);
    }

    #[test]
    fn hub_registra_token_distinti_e_revoca() {
        let mut hub = DelegateHub::new(Waker::default());
        let info = |caller| SlotInfo {
            caller,
            cwd: std::env::temp_dir(),
            off: BTreeSet::new(),
            trust_file: None,
            book_file: None,
            wait_limit: None,
        };
        let a = hub.register(1, info(Engine::Claude)).expect("ponte di delega partito");
        let b = hub.register(2, info(Engine::Opencode)).expect("ponte di delega partito");
        assert_eq!(a.name, MCP_SERVER);
        assert!(a.env.iter().any(|(k, _)| k == ENV_ADDR) && a.env.iter().any(|(k, _)| k == ENV_TOKEN));
        assert_eq!(a.args, [MCP_SUBCOMMAND.to_string(), FLAG_DELEGATE.to_string()]);
        assert_ne!(a.env.iter().find(|(k, _)| k == ENV_TOKEN), b.env.iter().find(|(k, _)| k == ENV_TOKEN));
        let a2 = hub.register(1, info(Engine::Codex)).expect("ponte di delega partito");
        assert_eq!(a.env, a2.env, "stesso token per la stessa conversazione");
        assert!(hub.pane_of_token(&a.env.iter().find(|(k, _)| k == ENV_TOKEN).unwrap().1).is_some());
        hub.close(1);
        assert!(hub.pane_of_token(&a.env.iter().find(|(k, _)| k == ENV_TOKEN).unwrap().1).is_none());
        assert!(hub.pane_of_token(&b.env.iter().find(|(k, _)| k == ENV_TOKEN).unwrap().1).is_some());
        hub.close_all();
        assert!(hub.pane_of_token(&b.env.iter().find(|(k, _)| k == ENV_TOKEN).unwrap().1).is_none());
    }
}
