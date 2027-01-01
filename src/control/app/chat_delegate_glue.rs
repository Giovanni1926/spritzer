//! Delega a un agente del progetto (#261): lato di controllo.
//!
//! [`DelegateHub`] tiene il server MCP di sessione (`spritzer mcp --delegate`, in
//! `boundary::cli::mcp::delegate`), i token legati alle conversazioni e le sessioni dei delegati.
//! Non conosce l'interfaccia: riceve dal chiamante una [`ParentView`] della conversazione
//! delegante e restituisce [`Notice`] da mostrare all'utente. L'aggancio all'`App` è in fondo al
//! file (token e server alla sola sessione della chat, `Wake::Delegate`, interruzione e chiusura).
//!
//! Una conversazione può avere più deleghe al lavoro insieme (#286): [`Slot::runs`] le tiene tutte,
//! anche finite, e ognuna ha processo, id, stato, resoconto, permessi e regole suoi. Il delegato
//! parte nella stessa cartella, senza il server MCP di delega (un solo livello). Le sue richieste di permesso compaiono come
//! schede nella chat delegante e nel suo pane (#263): le modifiche sicure al progetto in «Accetta
//! le modifiche»/«Automatica» passano da sole, il resto aspetta l'utente; le regole «Consenti
//! sempre» del delegato sono sue e valgono fino alla fine della delega.
//!
//! Se il delegante chiude il turno lasciando deleghe in corso, quando sono finite tutte riceve un
//! solo messaggio con i resoconti che non ha letto (#289, regola in `entity::chat::wake`).

mod reopen;
mod sync;

use super::App;
use super::chat_glue::{ChatPane, IDLE, can_rest};
use super::panes::{PaneBody, PaneState};
use reopen::{NO_SESSION, ReopenError, UNTRUSTED_RESUME};
use crate::boundary::cli::mcp::delegate::{BridgeCommand, BridgeEvent, CallReply, DelegateServer, SlotInfo};
use crate::boundary::cli::mcp::SUBCOMMAND as MCP_SUBCOMMAND;
use crate::boundary::platform::pty::Job;
use crate::boundary::platform::sound;
use crate::boundary::system::agent_chat::{self, ChatInbox, ChatSession, Closing, SessionMcp, StartOptions};
use crate::boundary::system::project_agents as disk;
use crate::boundary::system::trust;
use crate::control::input::{Wake, Waker};
use crate::control::workspace::Program;
use crate::entity::agent_env::{self, Target};
use crate::entity::chat::delegation::{
    self, CheckError, DelegateCard, DelegateDecision, DelegateOutcome, DelegateRow, DelegateStatus, CODEX_TOOL_TIMEOUT_SEC,
    ENV_ADDR, ENV_TOKEN, FLAG_DELEGATE, KnownDelegate, MCP_SERVER, PeerConflict, WorkPeriod,
};
use crate::entity::chat::options::Catalog;
use crate::entity::chat::project_agents::{ProjectAgent, same_name};
use crate::entity::chat::wake::{self, ReportWake};
use crate::entity::chat::{
    ChatCommand, ChatError, ChatEvent, Conversation, Engine, EntryKind, ErrorKind, Pending, PermissionMode, Recorded, Reply, Rule,
    TurnEnd, UserMessage,
};
use crate::entity::config::Config;
use crate::entity::layout::PaneId;
use crate::entity::onboarding::HintEvent;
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
    /// La conversazione delegante ha «Consenti tutto»: anche i permessi del delegato passano da soli.
    pub allow_all: bool,
    /// File toccati dal delegante con il momento dell'evento, per l'avviso sui file in comune (#263).
    pub touched: Vec<(u64, String)>,
    pub trust_file: Option<PathBuf>,
    pub book_file: Option<PathBuf>,
    /// Modelli dichiarati dai motori: servono a risolvere e validare l'agente al volo.
    pub catalog: Catalog,
    /// Id delle deleghe già presenti nella conversazione: i nuovi non li riusano (#262).
    pub existing_delegates: Vec<String>,
    /// Schede delle deleghe salvate nella conversazione: quelle di prima della riapertura restano
    /// solo lì (#288).
    pub past: Vec<DelegateCard>,
}

/// Errore leggibile da mostrare all'utente nella conversazione delegante.
pub struct Notice {
    pub pane: u32,
    pub error: ChatError,
}

/// Strumento di delega richiesto dal ponte MCP, già validato negli argomenti.
#[derive(Clone, Debug, PartialEq, Eq)]
enum DelegateCall {
    /// `wait` falso: si risponde subito con l'id e il delegante prosegue (#286).
    Start { target: delegation::DelegateTarget, task: String, wait: bool },
    Message { id: String, text: String },
    Result { id: String },
    Stop { id: String },
    List,
}

fn arg_text(args: &Value, key: &str) -> String {
    args.get(key).and_then(Value::as_str).unwrap_or_default().trim().to_string()
}

fn arg_opt(args: &Value, key: &str) -> Option<String> {
    let text = arg_text(args, key);
    (!text.is_empty()).then_some(text)
}

/// `wait` di `delegate`: vero se manca. Alcuni modelli scrivono i booleani come testo.
fn arg_wait(args: &Value) -> bool {
    match args.get("wait") {
        Some(Value::Bool(b)) => *b,
        Some(Value::String(s)) => !s.trim().eq_ignore_ascii_case("false"),
        _ => true,
    }
}

fn parse_call(name: &str, args: &Value) -> Result<DelegateCall, String> {
    match name {
        delegation::TOOL_DELEGATE => Ok(DelegateCall::Start {
            target: delegation::DelegateTarget {
                agent: arg_text(args, "agent"),
                engine: arg_opt(args, "engine"),
                model: arg_opt(args, "model"),
                effort: arg_opt(args, "effort"),
            },
            task: arg_text(args, "task"),
            wait: arg_wait(args),
        }),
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
        delegation::TOOL_LIST => Ok(DelegateCall::List),
        other => Err(format!("Strumento di delega sconosciuto: «{}».", delegation_visible_name(other))),
    }
}

fn delegation_visible_name(s: &str) -> String {
    crate::entity::chat::project_agents::visible(s)
}

/// Ciò che il hub chiede al processo di un delegato; nei test è finto.
trait DelegateSession {
    fn command(&self, cmd: ChatCommand);
    /// Ferma subito il processo. La fine si aspetta con [`Closing`], mai sul thread UI.
    fn stop(self: Box<Self>) -> Option<Closing>;
    /// Spegnerlo a riposo farebbe perdere qualcosa.
    fn holds(&self) -> bool {
        false
    }
    /// Chiude con garbo un delegato a riposo, lasciandogli salvare la sessione.
    fn rest(self: Box<Self>) -> Option<Closing> {
        self.stop()
    }
}

impl DelegateSession for ChatSession {
    fn command(&self, cmd: ChatCommand) {
        ChatSession::command(self, cmd);
    }

    fn stop(self: Box<Self>) -> Option<Closing> {
        Some(self.stop_later())
    }

    fn holds(&self) -> bool {
        ChatSession::holds(self)
    }

    fn rest(self: Box<Self>) -> Option<Closing> {
        Some(self.finish_later())
    }
}

type OpenSession = fn(u32, Engine, &StartOptions, Option<&Job>, Arc<ChatInbox>) -> Result<Box<dyn DelegateSession>, ChatError>;

fn open_agent(
    key: u32,
    engine: Engine,
    options: &StartOptions,
    job: Option<&Job>,
    inbox: Arc<ChatInbox>,
) -> Result<Box<dyn DelegateSession>, ChatError> {
    agent_chat::open(key, engine, options, job, inbox).map(|s| Box::new(s) as Box<dyn DelegateSession>)
}

/// Deleghe di una conversazione.
struct Slot {
    token: String,
    next_run: u64,
    /// Tutte quelle avviate da quando la chat è aperta, anche finite, in ordine di avvio.
    runs: Vec<DelegateRun>,
}

impl Slot {
    fn run(&self, id: &str) -> Option<&DelegateRun> {
        self.runs.iter().find(|r| r.id == id)
    }

    fn run_mut(&mut self, id: &str) -> Option<&mut DelegateRun> {
        self.runs.iter_mut().find(|r| r.id == id)
    }

    fn known(&self) -> Vec<KnownDelegate<'_>> {
        self.runs.iter().map(|r| (r.id.as_str(), r.agent.name.as_str(), r.status_now())).collect()
    }

    /// Ricalcola i file in comune fra le deleghe, anche di quelle finite (#287).
    fn refresh_peers(&mut self) {
        let found: Vec<Vec<PeerConflict>> = self
            .runs
            .iter()
            .map(|me| {
                let others: Vec<_> = self
                    .runs
                    .iter()
                    .filter(|r| r.id != me.id)
                    .map(|r| (r.id.as_str(), r.agent.name.as_str(), r.work.as_slice()))
                    .collect();
                delegation::peer_conflicts(&me.cwd, &me.work, &others)
            })
            .collect();
        for (run, peers) in self.runs.iter_mut().zip(found) {
            if run.peers != peers {
                run.peers = peers;
                run.rev += 1;
            }
        }
    }

    /// Prossimo id mai usato nella conversazione, nemmeno dalle schede salvate (`taken`).
    fn next_id(&mut self, taken: &[String]) -> String {
        loop {
            self.next_run += 1;
            let id = format!("d{}", self.next_run);
            if !taken.contains(&id) {
                return id;
            }
        }
    }
}

/// Di chi sono gli eventi di una chiave della coda: conversazione delegante e id della delega.
#[derive(Clone, Debug, PartialEq, Eq)]
struct RunRef {
    pane: u32,
    id: String,
}

type Keys = HashMap<u32, RunRef>;

struct DelegateRun {
    id: String,
    agent: ProjectAgent,
    task: String,
    parent_mode: PermissionMode,
    cwd: PathBuf,
    conversation: Conversation,
    session: Option<Box<dyn DelegateSession>>,
    key: Option<u32>,
    /// Indice del primo blocco del turno corrente in `conversation.entries()`.
    turn_from: usize,
    turn_started: Instant,
    /// Inizio e fine Unix della delega, per la durata nella scheda (#262).
    started_at: u64,
    ended_at: Option<u64>,
    /// Stato mostrato nella scheda (#262).
    state: DelegateStatus,
    /// Resoconto e dettaglio dell'ultimo turno chiuso (#262).
    report: Option<String>,
    detail: Option<String>,
    status: Option<String>,
    last_error: Option<ChatError>,
    denials: Vec<String>,
    /// File modificati anche dal delegante durante questa delega (#263).
    conflicts: Vec<String>,
    /// Periodi di lavoro, uno per turno: servono a sapere chi ha lavorato insieme a chi (#287).
    work: Vec<WorkPeriod>,
    /// File modificati anche da altri delegati (#287).
    peers: Vec<PeerConflict>,
    /// Chiamate MCP che aspettano il resoconto. Chi ha smesso di aspettare resta qui finché un
    /// invio non fallisce.
    waiters: Vec<CallReply>,
    last_result: Option<String>,
    /// L'ultimo resoconto come l'ha chiuso [`finalize_run`], per riconoscerne uno nuovo.
    closed_as: Option<String>,
    /// `last_result` è già arrivato al delegante: da lì non cambia più.
    report_read: bool,
    /// Che cosa fa il resoconto se il delegante non l'ha letto (#289).
    wake: ReportWake,
    /// Revisione della conversazione e da quando è quella, per il riposo (#288).
    quiet: Option<(u64, Instant)>,
    /// Chiusura in corso del processo fermato o messo a riposo.
    resting: Option<Closing>,
    /// Messaggio per il processo nuovo, che parte quando `resting` è finita.
    held: Vec<ChatCommand>,
    /// Cresce quando cambia qualcosa della scheda che non passa dalla conversazione.
    rev: u64,
    /// Com'era la delega l'ultima volta che se n'è allineata la scheda.
    synced: Option<sync::Stamp>,
}

/// La sessione si può riprendere con un processo nuovo.
fn resumable(conv: &Conversation) -> bool {
    conv.options().resume && conv.session().is_some()
}

impl DelegateRun {
    /// Il turno è aperto: il delegato lavora o aspetta un permesso.
    fn working(&self) -> bool {
        self.conversation.turn_started().is_some()
    }

    /// Manda i comandi al processo. Se quello di prima si sta ancora chiudendo il messaggio aspetta
    /// quello nuovo.
    fn send(&mut self, commands: Vec<ChatCommand>) {
        if let Some(session) = &self.session {
            commands.into_iter().for_each(|cmd| session.command(cmd));
        } else if self.resting.is_some() {
            self.held.extend(commands.into_iter().filter(|c| matches!(c, ChatCommand::Send { .. })));
        }
    }

    /// Stato mostrato: un permesso in sospeso conta più del turno aperto.
    fn status_now(&self) -> DelegateStatus {
        if self.state.active() && self.conversation.pending().iter().any(|p| matches!(p, Pending::Permission(_))) {
            DelegateStatus::WaitingPermission
        } else {
            self.state
        }
    }

    /// Azzera ciò che riguarda il turno precedente, prima di mandare un messaggio a un delegato fermo.
    fn begin_turn(&mut self, now: u64) {
        self.last_error = None;
        self.denials.clear();
        self.last_result = None;
        self.closed_as = None;
        self.report_read = false;
        self.wake = ReportWake::Wakes;
        self.status = None;
        self.quiet = None;
        self.rev += 1;
        self.state = DelegateStatus::Running;
        self.ended_at = None;
        self.report = None;
        self.detail = None;
        self.conflicts.clear();
        self.work.push(WorkPeriod { start: now, ..Default::default() });
        self.started_at = now;
        self.turn_from = self.conversation.entries().len();
        self.turn_started = Instant::now();
    }

    /// Si può mandare un altro messaggio: il processo c'è ancora o la sessione si riprende.
    fn continuable(&self) -> bool {
        self.session.is_some() || resumable(&self.conversation)
    }

    /// Spegne il processo di un delegato finito e fermo da [`IDLE`], se la sessione si riprende.
    fn rest(&mut self, now: Instant, keys: &mut Keys) {
        let changes = self.conversation.changes();
        let since = match self.quiet {
            Some((seen, at)) if seen == changes => at,
            _ => now,
        };
        self.quiet = Some((changes, since));
        if now.duration_since(since) < IDLE || !can_rest(&self.conversation) || !resumable(&self.conversation) {
            return;
        }
        let Some(session) = self.session.take_if(|s| !s.holds()) else { return };
        self.resting = session.rest();
        if let Some(key) = self.key.take() {
            keys.remove(&key);
        }
    }

    fn row(&self) -> DelegateRow {
        DelegateRow {
            id: self.id.clone(),
            agent: self.agent.name.clone(),
            engine: self.agent.engine,
            task: self.task.clone(),
            status: self.status_now(),
            duration_secs: self.ended_at.unwrap_or_else(now_ms).saturating_sub(self.started_at) / 1000,
            report_read: Some(self.report_read),
            can_continue: !self.working() && self.continuable(),
            past: false,
        }
    }

    /// Aggiorna i file del periodo di lavoro corrente; `true` se sono cambiati.
    fn record_work(&mut self) -> bool {
        let entries = self.conversation.entries();
        let files = delegation::work_files(&entries[self.turn_from.min(entries.len())..]);
        match self.work.last_mut() {
            Some(period) if period.files != files => {
                period.files = files;
                true
            }
            _ => false,
        }
    }

    /// Consegna al delegante il resoconto dell'ultimo turno con `send`, che dice se è arrivato: è
    /// l'unica strada, per chi aspettava, per gli strumenti e per il risveglio. Al primo arrivo il
    /// testo riceve l'avviso sui file in comune con gli altri delegati noto in quel momento (#287),
    /// non cambia più e risulta letto. `false` se non c'è un resoconto o non è arrivato.
    fn deliver(&mut self, send: impl FnOnce(&str) -> bool) -> bool {
        let Some(text) = &self.last_result else { return false };
        if self.report_read {
            return send(text);
        }
        let text = delegation::with_peer_warning(text, &self.peers);
        let arrived = send(&text);
        if arrived {
            self.last_result = Some(text);
            self.report_read = true;
        }
        arrived
    }
}

/// Server MCP e sessioni di delega di tutte le conversazioni aperte.
pub struct DelegateHub {
    server: Option<DelegateServer>,
    inbox: Arc<ChatInbox>,
    slots: HashMap<u32, Slot>,
    /// Chiave della coda eventi del delegato → la sua delega.
    keys: Keys,
    next_key: u32,
    open: OpenSession,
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

fn reply_done(reply: CallReply, text: impl Into<String>, is_error: bool) {
    let _ = reply.send(BridgeEvent::Done { text: text.into(), is_error });
}

/// Manda un resoconto a una chiamata. `false` se non aspettava più o il ponte si è scollegato.
fn send_report(reply: &CallReply, text: &str) -> bool {
    reply.send(BridgeEvent::Done { text: text.to_string(), is_error: false }).is_ok()
}

/// Chiude il turno del delegato: resoconto, esito e consegna a chi aspettava. Restituisce l'errore da
/// mostrare all'utente, se il turno è fallito.
fn finalize_run(run: &mut DelegateRun, end: TurnEnd, note: Option<&str>) -> Option<ChatError> {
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
    if let Some(warning) = delegation::conflicts_warning(&run.conflicts) {
        details.push(warning);
    }
    if let Some(n) = note.map(str::trim).filter(|n| !n.is_empty()) {
        details.push(n.to_string());
    }
    let detail = (!details.is_empty()).then(|| details.join(" · "));
    let can_continue = run.continuable();
    let text = delegation::format_finished(&run.id, &run.agent.name, run.agent.engine, outcome, &files, detail.as_deref(), &report, can_continue);
    // Senza l'avviso fra delegati, che si aggiunge alla consegna (#287). Il delegato può continuare
    // da solo dopo la fine del turno: se dice altro il resoconto è di nuovo da leggere (#289).
    if run.closed_as.as_ref() != Some(&text) {
        run.closed_as = Some(text.clone());
        run.last_result = Some(text.clone());
        run.report_read = false;
    }
    run.status = None;
    run.state = DelegateStatus::from_outcome(outcome);
    run.ended_at = Some(now_ms().max(run.started_at));
    run.report = Some(report);
    run.detail = detail;
    run.rev += 1;
    let ended = run.ended_at;
    if let Some(period) = run.work.last_mut() {
        period.end = period.end.or(ended);
    }
    // Se nessuno riceve adesso, il resoconto resta da leggere e l'avviso si decide alla consegna.
    let waiters = std::mem::take(&mut run.waiters);
    run.deliver(|text| waiters.iter().fold(false, |arrived, w| send_report(w, text) || arrived));
    (outcome == DelegateOutcome::Error).then(|| match &run.last_error {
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
    })
}

/// Interrompe subito il turno del delegato: comando di interruzione, processo fermato (senza
/// aspettarne la fine), turno chiuso come interrotto e resoconto finale inviato a chi aspettava.
fn stop_run(run: &mut DelegateRun, keys: &mut Keys, note: &str) {
    let commands = run.conversation.interrupt().commands;
    run.send(commands);
    shut_run(run, keys);
    let now = now_ms();
    if run.working() {
        let _ = run.conversation.apply(ChatEvent::TurnEnded { end: TurnEnd::Interrupted }, now);
    }
    let _ = finalize_run(run, TurnEnd::Interrupted, Some(note));
}

/// Ferma il processo del delegato; la delega resta, con ciò che ha prodotto.
fn shut_run(run: &mut DelegateRun, keys: &mut Keys) {
    run.held.clear();
    if let Some(session) = run.session.take() {
        run.resting = session.stop();
    }
    if let Some(key) = run.key.take() {
        keys.remove(&key);
    }
}

/// Scheda della delega ricavata dallo stato vivo del run (#262).
fn run_card(run: &DelegateRun) -> DelegateCard {
    let mut card = DelegateCard::new(&run.id, &run.agent.name, run.agent.engine, &run.task, run.started_at);
    card.status = run.status_now();
    card.model = run.conversation.model_resolved().map(String::from).or_else(|| run.agent.model.clone().filter(|m| !m.is_empty()));
    card.ended_at = run.ended_at;
    card.tokens = run.conversation.usage().turn_tokens.filter(|n| *n > 0);
    card.steps = delegation::delegate_steps(run.conversation.entries());
    card.report = run.report.clone();
    card.detail = run.detail.clone();
    card.files = delegation::touched_files(run.conversation.entries());
    card.conflicts = run.conflicts.clone();
    card.peer_conflicts = run.peers.clone();
    card
}

/// La conversazione delegante si chiude: le schede `cards` ancora attive diventano «Interrotta» e
/// le richieste riportate dei delegati spariscono, perché nessuno può più rispondere. Restituisce
/// gli eventi da salvare.
fn interrupt_cards(conv: &mut Conversation, cards: Vec<DelegateCard>, now: u64) -> Vec<Recorded> {
    let mut events = Vec::new();
    for mut card in cards.into_iter().filter(DelegateCard::is_active) {
        card.interrupt_at(now);
        events.extend(conv.apply(ChatEvent::Delegate { card }, now).events);
    }
    conv.set_mirrored(delegation::MIRROR_PREFIX, Vec::new());
    events
}

/// Stato del pane di un delegato dall'attività della sua conversazione.
pub(super) fn delegate_pane_state(conv: &Conversation) -> Option<String> {
    match conv.activity() {
        crate::entity::chat::Activity::New => None,
        crate::entity::chat::Activity::Working => Some("working".into()),
        crate::entity::chat::Activity::Waiting => Some("blocked".into()),
        crate::entity::chat::Activity::Done => Some("done".into()),
        crate::entity::chat::Activity::Interrupted => Some("idle".into()),
        crate::entity::chat::Activity::Failed => Some("error".into()),
    }
}

impl DelegateHub {
    pub fn new(waker: Waker) -> Self {
        let inbox = Arc::new(ChatInbox::with_wake(waker.clone(), Wake::Delegate));
        let server = DelegateServer::start(waker);
        Self { server, inbox, slots: HashMap::new(), keys: HashMap::new(), next_key: 1, open: open_agent }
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
                self.slots.insert(pane, Slot { token: token.clone(), next_run: 0, runs: Vec::new() });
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

    /// Chiude tutte le deleghe della conversazione e revoca il suo token.
    pub fn close(&mut self, pane: u32) {
        let Some(slot) = self.slots.remove(&pane) else { return };
        if let Some(server) = &self.server {
            server.remove_slot(&slot.token);
        }
        for mut run in slot.runs {
            if run.working() {
                stop_run(&mut run, &mut self.keys, "la conversazione è stata chiusa");
            } else {
                shut_run(&mut run, &mut self.keys);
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

    /// Il delegante è stato fermato: ferma anche tutti i delegati che stanno lavorando. I resoconti
    /// avuti finora non lo risvegliano più (#289).
    pub fn interrupt(&mut self, pane: u32) {
        let Some(slot) = self.slots.get_mut(&pane) else { return };
        for run in &mut slot.runs {
            if run.working() {
                stop_run(run, &mut self.keys, "interrotto perché il delegante è stato fermato");
            }
            run.wake = ReportWake::Silent;
        }
    }

    fn run(&self, pane: u32, id: &str) -> Option<&DelegateRun> {
        self.slots.get(&pane)?.run(id)
    }

    fn run_mut(&mut self, pane: u32, id: &str) -> Option<&mut DelegateRun> {
        self.slots.get_mut(&pane)?.run_mut(id)
    }

    /// Spiegazione per un id che non è di nessuna delega della conversazione, con quelli validi,
    /// comprese le schede salvate `past`.
    fn unknown(&self, pane: u32, id: &str, past: &[DelegateCard]) -> String {
        let slot = self.slots.get(&pane);
        let mut known: Vec<KnownDelegate<'_>> = past
            .iter()
            .filter(|c| slot.is_none_or(|s| s.run(&c.id).is_none()))
            .map(|c| (c.id.as_str(), c.agent.as_str(), DelegateRow::past(c).status))
            .collect();
        known.extend(slot.map(Slot::known).unwrap_or_default());
        delegation::unknown_delegate(id, &known)
    }

    /// Spegne i delegati finiti e fermi da [`IDLE`]: ripartono al messaggio successivo (#288).
    pub fn rest(&mut self, now: Instant) {
        for run in self.slots.values_mut().flat_map(|s| &mut s.runs) {
            run.rest(now, &mut self.keys);
        }
    }

    /// C'è il processo di un delegato acceso.
    pub fn awake(&self) -> bool {
        self.slots.values().flat_map(|s| &s.runs).any(|r| r.session.is_some())
    }

    fn open_session(
        &mut self,
        engine: Engine,
        options: &StartOptions,
        job: Option<&Job>,
    ) -> Result<(Box<dyn DelegateSession>, u32), ChatError> {
        let key = self.alloc_key();
        (self.open)(key, engine, options, job, self.inbox.clone()).map(|s| (s, key))
    }

    fn handle_event(
        &mut self,
        key: u32,
        event: ChatEvent,
        parent_mode: PermissionMode,
        parent_allow_all: bool,
        parent_touched: &[(u64, String)],
        notices: &mut Vec<Notice>,
    ) {
        let now = now_ms();
        let Some(RunRef { pane, id }) = self.keys.get(&key).cloned() else { return };
        let Some(run) = self.slots.get_mut(&pane).and_then(|s| s.run_mut(&id)) else { return };
        if run.key != Some(key) {
            return;
        }
        run.parent_mode = parent_mode;
        // Chi chiede si vede sulla scheda: il nome dell'agente del progetto e il motore (#263).
        let event = match event {
            ChatEvent::Permission { mut request } => {
                if request.asker.is_none() {
                    request.asker = Some(delegation::delegate_asker(&run.agent.name, run.agent.engine));
                }
                ChatEvent::Permission { request }
            }
            other => other,
        };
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
        let was_active = run.working();
        let outcome = run.conversation.apply(event, now);
        run.send(outcome.commands);
        if let Some(msg) = progress {
            run.waiters.retain(|w| w.send(BridgeEvent::Progress(msg.clone())).is_ok());
        }
        let pending: Vec<_> = run.conversation.pending().to_vec();
        for p in pending {
            match delegation::decide_permission(&run.cwd, run.parent_mode, parent_allow_all, &p) {
                DelegateDecision::Allow => {
                    let out = run.conversation.answer(p.id(), Reply::Allow, None, now);
                    run.send(out.commands);
                }
                // Resta nella scheda: la risposta arriva dalla chat delegante o dal pane del delegato.
                DelegateDecision::Ask => {}
                DelegateDecision::Deny { message, summary } => {
                    run.denials.push(summary);
                    let out = run.conversation.answer(p.id(), Reply::Deny { message: Some(message) }, None, now);
                    run.send(out.commands);
                }
            }
        }
        let files = delegation::touched_files(run.conversation.entries());
        run.conflicts = delegation::common_files(&run.cwd, parent_touched, run.started_at, &files);
        // I file in comune fra delegati vanno saputi prima di chiudere il resoconto (#287).
        let moved = run.record_work();
        let Some(slot) = self.slots.get_mut(&pane) else { return };
        if moved {
            slot.refresh_peers();
        }
        let Some(run) = slot.run_mut(&id) else { return };
        // Se c'erano messaggi in coda il turno è ripartito subito: la delega non è ancora finita.
        if let Some(end) = turn_end.filter(|_| !run.working()) {
            if let Some(error) = finalize_run(run, end, None) {
                notices.push(Notice { pane, error });
            }
        } else if run.working() && run.state != DelegateStatus::WaitingPermission {
            run.state = DelegateStatus::Running;
        }
        if let Some((code, stderr)) = exited {
            shut_run(run, &mut self.keys);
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
                if let Some(error) = finalize_run(run, TurnEnd::Failed, None) {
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
        reply: CallReply,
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
            DelegateCall::Start { target, task, wait } => self.call_delegate(pane, &target, &task, wait, reply, config, job, parents, notices),
            DelegateCall::Message { id, text } => self.call_message(pane, &id, &text, reply, config, job, parents, notices),
            DelegateCall::Result { id } => self.call_result(pane, &id, reply, parents),
            DelegateCall::Stop { id } => self.call_stop(pane, &id, reply, parents),
            DelegateCall::List => self.call_list(pane, reply, parents),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn call_delegate(
        &mut self,
        pane: u32,
        target: &delegation::DelegateTarget,
        task: &str,
        wait: bool,
        reply: CallReply,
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
        let checked = delegation::check_start(
            parent.mode,
            &parsed,
            &book,
            folder_key.as_deref(),
            trusted,
            &parent.off,
            &parent.catalog,
            target,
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
        let Some(run_id) = self.slots.get_mut(&pane).map(|s| s.next_id(&parent.existing_delegates)) else {
            reply_done(reply, "La conversazione delegante non è più aperta.", true);
            return;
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
            isolated: false,
            env: config.agent_env.resolve(Target::of_engine(agent.engine), &agent_env::process_env),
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
        let started_at = now_ms();
        let out = conversation.send(
            UserMessage { text: task.to_string(), from: Some(parent.caller.name().to_string()), ..Default::default() },
            started_at,
        );
        for mut cmd in out.commands {
            if let ChatCommand::Send { message } = &mut cmd {
                message.context = config.agent_env.context_for(Target::of_engine(agent.engine), &agent_env::process_env);
            }
            session.command(cmd);
        }
        let _ = reply.send(BridgeEvent::Started { id: run_id.clone() });
        let waiters = if wait {
            vec![reply]
        } else {
            reply_done(reply, delegation::format_started(&run_id, &agent.name, agent.engine), false);
            Vec::new()
        };
        self.keys.insert(key, RunRef { pane, id: run_id.clone() });
        let run = DelegateRun {
            id: run_id,
            agent,
            task: task.to_string(),
            parent_mode: parent.mode,
            cwd: parent.cwd,
            conversation,
            session: Some(session),
            key: Some(key),
            turn_from,
            turn_started: Instant::now(),
            started_at,
            ended_at: None,
            state: DelegateStatus::Running,
            report: None,
            detail: None,
            status: None,
            last_error: None,
            denials: Vec::new(),
            conflicts: Vec::new(),
            work: vec![WorkPeriod { start: started_at, ..Default::default() }],
            peers: Vec::new(),
            waiters,
            last_result: None,
            closed_as: None,
            report_read: false,
            wake: ReportWake::Wakes,
            quiet: None,
            resting: None,
            held: Vec::new(),
            rev: 0,
            synced: None,
        };
        if let Some(slot) = self.slots.get_mut(&pane) {
            slot.runs.push(run);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn call_message(
        &mut self,
        pane: u32,
        id: &str,
        text: &str,
        reply: CallReply,
        config: &Config,
        job: Option<&Job>,
        parents: &mut dyn FnMut(u32) -> Option<ParentView>,
        notices: &mut Vec<Notice>,
    ) {
        let Some(parent) = parents(pane) else {
            reply_done(reply, "La conversazione delegante non è più aperta.", true);
            return;
        };
        let Some(run) = self.run(pane, id) else {
            let text = match parent.past.iter().find(|c| c.id == id) {
                Some(_) => format!("La delega {id} è {}", delegation::PAST_NOTE),
                None => self.unknown(pane, id, &parent.past),
            };
            reply_done(reply, text, true);
            return;
        };
        if run.working() {
            reply_done(
                reply,
                format!("La delega {id} è ancora al lavoro: usa `delegate_result` con id \"{id}\" per attendere il risultato."),
                true,
            );
            return;
        }
        match self.reopen(pane, id, parent.trust_file.as_deref(), config, job) {
            Ok(()) => {}
            Err(ReopenError::Untrusted) => {
                reply_done(reply, UNTRUSTED_RESUME, true);
                return;
            }
            Err(ReopenError::NoSession) => {
                reply_done(reply, NO_SESSION, true);
                return;
            }
            Err(ReopenError::Start(agent, err)) => {
                let (text, notice) = start_failure(&agent, &err, "Impossibile riprendere");
                reply_done(reply, text, true);
                notices.push(Notice { pane, error: notice });
                return;
            }
        }
        let now = now_ms();
        let Some(run) = self.run_mut(pane, id) else { return };
        run.begin_turn(now);
        let out = run.conversation.send(
            UserMessage { text: text.to_string(), from: Some(parent.caller.name().to_string()), ..Default::default() },
            now,
        );
        run.send(out.commands);
        let _ = reply.send(BridgeEvent::Started { id: run.id.clone() });
        run.waiters.push(reply);
    }

    fn call_list(&mut self, pane: u32, reply: CallReply, parents: &mut dyn FnMut(u32) -> Option<ParentView>) {
        let Some(parent) = parents(pane) else {
            reply_done(reply, "La conversazione delegante non è più aperta.", true);
            return;
        };
        let slot = self.slots.get(&pane);
        let mut rows: Vec<DelegateRow> =
            parent.past.iter().filter(|c| slot.is_none_or(|s| s.run(&c.id).is_none())).map(DelegateRow::past).collect();
        rows.extend(slot.iter().flat_map(|s| &s.runs).map(DelegateRun::row));
        reply_done(reply, delegation::format_list(&rows), false);
    }

    /// `id` non è di una delega in memoria: se è nelle schede salvate se ne restituisce il
    /// resoconto, altrimenti si elencano quelle valide.
    fn reply_past(&self, pane: u32, id: &str, reply: CallReply, parents: &mut dyn FnMut(u32) -> Option<ParentView>) {
        let past = parents(pane).map(|p| p.past).unwrap_or_default();
        match past.iter().find(|c| c.id == id) {
            Some(card) => reply_done(reply, delegation::format_past(card), false),
            None => reply_done(reply, self.unknown(pane, id, &past), true),
        }
    }

    fn call_result(&mut self, pane: u32, id: &str, reply: CallReply, parents: &mut dyn FnMut(u32) -> Option<ParentView>) {
        if self.run(pane, id).is_none() {
            return self.reply_past(pane, id, reply, parents);
        }
        let Some(run) = self.run_mut(pane, id) else { return };
        if run.last_result.is_some() {
            run.deliver(|text| send_report(&reply, text));
        } else if run.working() {
            let _ = reply.send(BridgeEvent::Started { id: run.id.clone() });
            run.waiters.push(reply);
        } else {
            reply_done(reply, format!("La delega {id} non è in corso."), true);
        }
    }

    fn call_stop(&mut self, pane: u32, id: &str, reply: CallReply, parents: &mut dyn FnMut(u32) -> Option<ParentView>) {
        if self.run(pane, id).is_none() {
            return self.reply_past(pane, id, reply, parents);
        }
        let Some(run) = self.slots.get_mut(&pane).and_then(|s| s.run_mut(id)) else { return };
        if run.working() || run.last_result.is_none() {
            stop_run(run, &mut self.keys, "fermato con `delegate_stop`");
        }
        run.deliver(|text| send_report(&reply, text));
    }

    /// Schede delle deleghe della conversazione `pane`, in ordine di avvio.
    pub fn cards_of(&self, pane: u32) -> Vec<DelegateCard> {
        self.slots.get(&pane).map(|s| s.runs.iter().map(run_card).collect()).unwrap_or_default()
    }

    /// Schede di tutte le deleghe vive, per conversazione delegante (#262).
    pub fn cards(&self) -> Vec<(u32, DelegateCard)> {
        self.slots.iter().flat_map(|(pane, slot)| slot.runs.iter().map(|run| (*pane, run_card(run)))).collect()
    }

    /// Conversazione del delegato `id` della conversazione `pane`, se è ancora in memoria (#262).
    pub fn conversation(&self, pane: u32, id: &str) -> Option<&Conversation> {
        self.run(pane, id).map(|r| &r.conversation)
    }

    /// Pane con una delega registrata (anche finita).
    pub fn panes(&self) -> Vec<u32> {
        self.slots.keys().copied().collect()
    }

    /// Richieste dei delegati da mostrare nella chat delegante, con id proprio e chi chiede (#263).
    /// Se più deleghe hanno lo stesso agente, chi chiede dice anche l'id della sua.
    pub fn mirrored_pending(&self, pane: u32) -> Vec<Pending> {
        let Some(slot) = self.slots.get(&pane) else { return Vec::new() };
        let mut out = Vec::new();
        for run in &slot.runs {
            let same = |r: &&DelegateRun| r.agent.engine == run.agent.engine && same_name(&r.agent.name, &run.agent.name);
            let twins = slot.runs.iter().filter(same).count() > 1;
            for p in run.conversation.pending() {
                let Pending::Permission(r) = p else { continue };
                let mut r = r.clone();
                r.id = delegation::mirror_id(&run.id, &r.id);
                r.delegate = Some(run.id.clone());
                if twins {
                    r.asker = Some(delegation::delegate_asker_with_id(&run.agent.name, run.agent.engine, &run.id));
                }
                out.push(Pending::Permission(r));
            }
        }
        out
    }

    fn answer_run(&mut self, pane: u32, run_id: &str, id: &str, reply: Reply, always: Option<Rule>) -> bool {
        let now = now_ms();
        let Some(run) = self.run_mut(pane, run_id) else { return false };
        let Some(asked) = run.conversation.pending().iter().find(|p| p.id() == id).cloned() else { return false };
        if !asked.accepts(&reply) {
            return false;
        }
        if matches!(reply, Reply::Deny { .. })
            && let Pending::Permission(req) = &asked
        {
            run.denials.push(delegation::summarize_denied_permission(req));
        }
        let out = run.conversation.answer(id, reply, always, now);
        run.send(out.commands);
        true
    }

    /// Risposta data dalla scheda nel pane del delegato `run` (#263).
    pub fn answer_from_pane(&mut self, pane: u32, run_id: &str, id: &str, reply: Reply, always: Option<Rule>) -> bool {
        self.answer_run(pane, run_id, id, reply, always)
    }

    /// Risposta data dalla scheda riportata nella chat delegante (#263): l'id ha il prefisso della delega.
    pub fn answer_mirrored(&mut self, pane: u32, mirror_id: &str, reply: Reply, always: Option<Rule>) -> bool {
        let Some((run_id, id)) = delegation::mirror_parts(mirror_id) else { return false };
        self.answer_run(pane, run_id, id, reply, always)
    }

    /// «Consenti tutto» nella chat delegante `pane`: consente i permessi in attesa di tutti i suoi
    /// delegati.
    pub fn consent_all_pending(&mut self, pane: u32) -> bool {
        let now = now_ms();
        let Some(slot) = self.slots.get_mut(&pane) else { return false };
        let mut changed = false;
        for run in &mut slot.runs {
            let ids: Vec<String> =
                run.conversation.pending().iter().filter(|p| matches!(p, Pending::Permission(_))).map(|p| p.id().to_string()).collect();
            for id in ids {
                let out = run.conversation.answer(&id, Reply::Allow, None, now);
                run.send(out.commands);
                changed |= !out.events.is_empty();
            }
        }
        changed
    }

    /// «Ferma» dalla scheda o dal campo del pane del delegato: solo quella delega. `true` se c'era
    /// un turno in corso.
    pub fn stop_ui(&mut self, pane: u32, id: &str) -> bool {
        let Some(run) = self.slots.get_mut(&pane).and_then(|s| s.run_mut(id)).filter(|r| r.working()) else { return false };
        stop_run(run, &mut self.keys, "fermato dall'utente");
        run.wake = ReportWake::Joins;
        true
    }

    /// Messaggio scritto dall'utente nel pane del delegato (#262): resta nella chat del delegato e
    /// entra nel resoconto quando il turno (o la coda) finisce. Se il delegato lavora, va in coda;
    /// se è fermo, riprende la sessione.
    pub fn user_message(
        &mut self,
        pane: u32,
        id: &str,
        text: &str,
        config: &Config,
        job: Option<&Job>,
        parent: &ParentView,
    ) -> Result<(), String> {
        let text = text.trim();
        if text.is_empty() {
            return Err("Il messaggio per il delegato è vuoto.".to_string());
        }
        let gone = || format!("La delega «{id}» non è più in memoria: non si può continuare.");
        if self.run(pane, id).is_none() {
            return Err(gone());
        }
        self.reopen(pane, id, parent.trust_file.as_deref(), config, job).map_err(|e| match e {
            ReopenError::Untrusted => UNTRUSTED_RESUME.to_string(),
            ReopenError::NoSession => NO_SESSION.to_string(),
            ReopenError::Start(agent, err) => {
                format!("Impossibile riprendere il delegato «{}» ({}): {}", agent.name, agent.engine.name(), err.message)
            }
        })?;
        let now = now_ms();
        let run = self.run_mut(pane, id).ok_or_else(gone)?;
        if !run.working() {
            // La fa ripartire l'utente: il delegante si risveglia solo se aspettava già questo
            // resoconto (#289).
            let awaited = !run.report_read && run.wake == ReportWake::Wakes;
            run.begin_turn(now);
            run.wake = if awaited { ReportWake::Wakes } else { ReportWake::Joins };
        }
        let out = run.conversation.send(UserMessage::text(text), now);
        run.send(out.commands);
        Ok(())
    }

    /// Il limite di attesa di una chiamata è scaduto: «ancora al lavoro», o il risultato se il turno
    /// si è appena chiuso. Il ponte non aspetta più la chiamata: chi la serviva sparisce da
    /// `waiters` al primo invio fallito, senza toccare le altre in attesa della stessa delega.
    fn handle_still_working(&mut self, token: &str, id: Option<String>, reply: Sender<(String, bool)>) {
        let pane = self.pane_of_token(token);
        // Il turno può essersi appena chiuso: ciò che parte da qui è il resoconto.
        if let Some(run) = pane.zip(id.as_deref()).and_then(|(pane, id)| self.run_mut(pane, id))
            && !run.working()
            && run.last_result.is_some()
        {
            run.deliver(|text| reply.send((text.to_string(), false)).is_ok());
            return;
        }
        let slot = pane.and_then(|pane| self.slots.get(&pane));
        let answer = match (slot, id) {
            (None, _) => ("Token di delega non valido o conversazione chiusa.".to_string(), true),
            // La chiamata non ha fatto in tempo a sapere il suo id.
            (Some(slot), None) => (delegation::format_not_started(&slot.known()), true),
            (Some(slot), Some(id)) => match slot.run(&id) {
                None => (delegation::unknown_delegate(&id, &slot.known()), true),
                Some(run) if run.working() => {
                    let elapsed = run.turn_started.elapsed().as_secs();
                    let entries = run.conversation.entries();
                    let activity = delegation::last_activity_summary(entries, run.status.as_deref());
                    let files = delegation::touched_files(entries);
                    (delegation::format_still_working(&run.id, &run.agent.name, run.agent.engine, elapsed, &activity, &files), false)
                }
                Some(_) => (format!("La delega {id} non è in corso."), true),
            },
        };
        let _ = reply.send(answer);
    }

    /// Messaggio che risveglia il delegante `pane`, se è il momento (#289): da chiamare quando
    /// cambia una delega o finisce il turno del delegante, la cui conversazione è `delegator`. I
    /// resoconti che contiene risultano letti: ognuno risveglia una volta sola.
    pub fn wake_message(&mut self, pane: u32, delegator: &Conversation) -> Option<UserMessage> {
        let slot = self.slots.get_mut(&pane)?;
        let runs: Vec<wake::RunState> =
            slot.runs.iter().map(|r| wake::RunState { working: r.working(), read: r.report_read, wake: r.wake }).collect();
        let mut reports = Vec::new();
        for i in wake::due(wake::is_free(delegator), &runs) {
            slot.runs[i].deliver(|text| {
                reports.push(text.to_string());
                true
            });
        }
        (!reports.is_empty()).then(|| wake::message(&reports))
    }

    /// Elabora eventi dei delegati e chiamate del ponte MCP. `parents` fornisce la vista della
    /// conversazione delegante al momento della chiamata; gli errori da mostrare all'utente sono
    /// restituiti come [`Notice`].
    pub fn pump(&mut self, config: &Config, job: Option<&Job>, parents: &mut dyn FnMut(u32) -> Option<ParentView>) -> Vec<Notice> {
        let mut notices = Vec::new();
        let events = self.inbox.drain();
        // Con più delegati al lavoro arrivano molti eventi insieme: la vista del delegante, che qui
        // non cambia, si prepara una volta sola.
        let mut views: HashMap<u32, (PermissionMode, bool, Vec<(u64, String)>)> = HashMap::new();
        for (key, event) in events {
            let Some(pane) = self.keys.get(&key).map(|r| r.pane) else { continue };
            let (mode, allow_all, touched) =
                views.entry(pane).or_insert_with(|| parents(pane).map(|p| (p.mode, p.allow_all, p.touched)).unwrap_or_default());
            self.handle_event(key, event, *mode, *allow_all, touched, &mut notices);
        }
        self.resume_rested(config, job, parents, &mut notices);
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

/// Pane già aperto per la delega `run` della conversazione `parent` (#262).
pub(super) fn find_delegate_pane(panes: &HashMap<PaneId, PaneState>, parent: PaneId, run: &str) -> Option<PaneId> {
    panes.iter().find_map(|(id, p)| {
        let (pa, r) = p.chat()?.delegate_link()?;
        (pa == parent && r == run).then_some(*id)
    })
}

/// Vista della conversazione delegante `id` al momento della chiamata.
fn parent_view(
    panes: &HashMap<PaneId, PaneState>,
    tabs: &[crate::control::workspace::Tab],
    id: PaneId,
    trust_file: Option<PathBuf>,
    book_file: Option<PathBuf>,
    catalog: &Catalog,
) -> Option<ParentView> {
    let p = panes.get(&id)?;
    let chat = p.chat()?;
    let mut past: Vec<DelegateCard> = Vec::new();
    for e in chat.conversation.entries() {
        if let EntryKind::Delegate(card) = &e.kind {
            match past.iter_mut().find(|c| c.id == card.id) {
                Some(old) => *old = card.clone(),
                None => past.push(card.clone()),
            }
        }
    }
    let existing_delegates = past.iter().map(|c| c.id.clone()).collect();
    Some(ParentView {
        caller: chat.engine,
        cwd: PathBuf::from(&p.cwd),
        off: pane_off(tabs, id, &chat.start.project.off),
        mode: chat.conversation.mode(),
        allow_all: chat.conversation.allow_all(),
        touched: delegation::delegator_touches(chat.conversation.entries()),
        trust_file,
        book_file,
        catalog: catalog.clone(),
        existing_delegates,
        past,
    })
}

impl App {
    fn parent_view_of(&self, id: PaneId) -> Option<ParentView> {
        parent_view(&self.panes, &self.tabs, id, trust::path(), disk::book_path(), &self.chat_catalog)
    }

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
            catalog: self.chat_catalog.clone(),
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

    /// La chat si chiude (o passa al terminale, o perde la fiducia): le schede delle deleghe in
    /// corso diventano «Interrotta», si fermano tutti i delegati e si revoca il token.
    pub(super) fn delegate_close_pane(&mut self, id: PaneId) {
        if self.is_delegate_pane(id) {
            return;
        }
        let cards = self.delegate.cards_of(id.0);
        if let Some(chat) = self.chat_mut(id) {
            let events = interrupt_cards(&mut chat.conversation, cards, now_ms());
            if !events.is_empty() {
                chat.file.append(events);
                chat.save();
            }
        }
        let linked: Vec<PaneId> = self
            .panes
            .iter()
            .filter_map(|(pid, p)| {
                let chat = p.chat()?;
                let (parent, _) = chat.delegate_link().or_else(|| chat.subagent_link())?;
                (parent == id).then_some(*pid)
            })
            .collect();
        self.delegate.close(id.0);
        for pane in linked {
            self.remove_pane(pane);
        }
    }

    /// Il delegante è stato interrotto: si fermano anche tutti i suoi delegati.
    pub(super) fn delegate_interrupt_pane(&mut self, id: PaneId) {
        self.delegate.interrupt(id.0);
        self.delegate_sync();
    }

    /// All'uscita dell'app.
    pub(super) fn delegate_shutdown(&mut self) {
        self.delegate.close_all();
    }

    /// Eventi dei delegati e chiamate del ponte MCP (`Wake::Delegate`).
    pub(super) fn delegate_wake(&mut self) {
        let notices = {
            let App { delegate, panes, config, job, tabs, chat_catalog, .. } = self;
            let trust_file = trust::path();
            let book_file = disk::book_path();
            delegate.pump(config, job.as_ref(), &mut |pane| {
                parent_view(panes, tabs, PaneId(pane), trust_file.clone(), book_file.clone(), chat_catalog)
            })
        };
        for notice in notices {
            self.delegate_notify(notice.pane, notice.error);
        }
        self.delegate_sync();
        self.chat_watch_idle();
    }

    fn delegate_notify(&mut self, pane: u32, error: ChatError) {
        let id = PaneId(pane);
        if self.panes.get(&id).and_then(PaneState::chat).is_none() {
            return;
        }
        self.chat_act(id, |c, now| c.apply(ChatEvent::Error { error }, now));
    }

    /// Fa riprendere i deleganti che avevano chiuso il turno e le cui deleghe sono finite tutte
    /// (#289). Parte come un messaggio dell'utente, senza toccare il campo né lo scorrimento.
    pub(super) fn delegate_resume(&mut self) {
        for pane in self.delegate.panes() {
            let id = PaneId(pane);
            // Chi sta passando al terminale non riceve altro.
            let Some(chat) = self.panes.get(&id).and_then(PaneState::chat).filter(|c| !c.leaving()) else { continue };
            if let Some(message) = self.delegate.wake_message(pane, &chat.conversation) {
                self.chat_act(id, |c, now| c.send(message, now));
            }
        }
    }

    /// Una delega chiede un permesso: solo qui suona e lampeggia la taskbar (#262).
    fn delegate_alert(&mut self, parent: PaneId) {
        let watching = self.tabs[self.active].layout.focus == parent && self.win.is_foreground();
        let audible = !(self.config.sound_only_unfocused && watching);
        self.win.flash_if_background();
        if audible {
            sound::play(&self.config.sound_blocked);
        }
        self.fire_hint(HintEvent::FirstBlocked);
    }

    /// «Apri» dalla scheda: porta il delegato in un pane accanto, o va a quello già aperto (#262).
    pub(super) fn delegate_open_pane(&mut self, parent: PaneId, run: &str) {
        if let Some(existing) = find_delegate_pane(&self.panes, parent, run) {
            self.reveal(existing);
            return;
        }
        let Some(card) = self.panes.get(&parent).and_then(PaneState::chat).and_then(|chat| {
            chat.conversation.entries().iter().rev().find_map(|e| match &e.kind {
                EntryKind::Delegate(c) if c.id == run => Some(c.clone()),
                _ => None,
            })
        }) else {
            return;
        };
        let caller = self.panes.get(&parent).and_then(PaneState::chat).map_or_else(String::new, |c| c.engine.name().to_string());
        let snapshot = self
            .delegate
            .conversation(parent.0, run)
            .cloned()
            .unwrap_or_else(|| delegation::card_conversation(&card, &caller));
        let cwd = self.panes.get(&parent).map(|p| p.cwd.clone()).unwrap_or_default();
        let id = self.alloc_id();
        let chat = ChatPane::open_delegate(card.engine, snapshot, parent, run.to_string(), card.agent.clone(), card.task.clone());
        let state = delegate_pane_state(&chat.conversation);
        let mut pane = PaneState::new(PaneBody::Chat(Box::new(chat)), Program::Chat(card.engine), cwd, None);
        pane.state = state;
        self.panes.insert(id, pane);
        let axis = self.split_axis(parent);
        self.place_new_pane(parent, axis, id);
        self.set_focus(id);
        self.relayout();
        self.save();
        self.invalidate();
    }

    /// Risposta a una scheda del delegato, data dalla chat delegante (`run` = `None`) o dal pane
    /// del delegato (#263). La stessa richiesta si chiude in tutti e due i posti.
    pub(super) fn delegate_card_answer(
        &mut self,
        pane: PaneId,
        run: Option<&str>,
        id: &str,
        reply: Reply,
        always: Option<Rule>,
    ) -> bool {
        let ok = match run {
            Some(run) => self.delegate.answer_from_pane(pane.0, run, id, reply, always),
            None => self.delegate.answer_mirrored(pane.0, id, reply, always),
        };
        if ok {
            self.delegate_sync();
            self.invalidate();
        }
        ok
    }

    /// «Ferma» dalla scheda della delega.
    pub(super) fn delegate_stop_card(&mut self, parent: PaneId, run: &str) {
        if self.delegate.stop_ui(parent.0, run) {
            self.delegate_sync();
            self.invalidate();
        }
    }

    /// Testo scritto nel campo del pane di un delegato: va al delegato, non alla chat locale.
    pub(super) fn delegate_submit_pane(&mut self, id: PaneId) {
        let Some(chat) = self.chat_mut(id) else { return };
        if !chat.view.composer.attached.is_empty() {
            self.status_msg = "Il delegato non riceve allegati: toglili o scrivi testo.".to_string();
            self.invalidate();
            return;
        }
        if !chat.view.composer.has_text() {
            return;
        }
        let typed = chat.view.composer.text().trim_end().to_string();
        // Il costo è quello della conversazione del delegato, che riceve il testo.
        let Some(cost) = self.chat_budget_gate(id, &typed, None) else { return };
        let Some(text) = self.chat_mut(id).and_then(|c| c.view.composer.take()) else { return };
        if self.delegate_send_from_pane(id, &text) {
            self.chat_budget_record(id, cost.as_ref(), None, &text);
        }
    }

    /// Manda al delegato il testo scritto nel suo pane.
    pub(super) fn delegate_send_from_pane(&mut self, id: PaneId, text: &str) -> bool {
        let Some((parent, run)) = self.delegate_pane_link(id) else { return false };
        let Some(view) = self.parent_view_of(parent) else {
            self.status_msg = "La conversazione delegante non è più aperta.".to_string();
            self.invalidate();
            return false;
        };
        match self.delegate.user_message(parent.0, &run, text, &self.config, self.job.as_ref(), &view) {
            Ok(()) => {
                self.delegate_sync();
                self.chat_watch_idle();
                if let Some(chat) = self.chat_mut(id) {
                    chat.view.log.scroll_to_end();
                }
                self.invalidate();
                true
            }
            Err(e) => {
                self.status_msg = e;
                self.invalidate();
                false
            }
        }
    }

    /// Esc o il pulsante di arresto nel pane del delegato: ferma la delega.
    pub(super) fn delegate_stop_from_pane(&mut self, id: PaneId) -> bool {
        let Some((parent, run)) = self.delegate_pane_link(id) else { return false };
        if self.delegate.stop_ui(parent.0, &run) {
            self.delegate_sync();
            self.invalidate();
            true
        } else {
            false
        }
    }

    /// Click sulla riga del delegato in colonna Agenti: porta alla sua scheda nella chat.
    pub(super) fn open_delegate_card(&mut self, parent: PaneId, run: &str) {
        let found = self.chat_mut(parent).is_some_and(|chat| chat.view.log.reveal_delegate(&chat.conversation, run));
        if found {
            self.reveal(parent);
            self.invalidate();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::chat::{ChangeKind, FileChange, PermissionKind, PermissionRequest, Step, StepKind};
    use serde_json::json;
    use std::sync::mpsc::{Receiver, channel};

    fn hub_con_richiesta(id: &str, command: &str) -> DelegateHub {
        let mut hub = DelegateHub::new(Waker::default());
        let agent = ProjectAgent { name: "documentatore".into(), engine: Engine::Copilot, model: None, effort: None, goal: "g".into() };
        let mut conversation = Conversation::new(PermissionMode::Ask);
        conversation.send(UserMessage::text("compito"), 1_000);
        let request = crate::entity::chat::PermissionRequest {
            id: id.into(),
            what: crate::entity::chat::PermissionKind::Command { command: command.into() },
            cwd: Some("C:\\p".into()),
            asker: Some(delegation::delegate_asker(&agent.name, agent.engine)),
            ..Default::default()
        };
        conversation.apply(ChatEvent::Permission { request }, 1_001);
        let run = DelegateRun {
            id: "d1".into(),
            agent,
            task: "fai".into(),
            parent_mode: PermissionMode::Ask,
            cwd: PathBuf::from("C:\\p"),
            conversation,
            session: None,
            key: None,
            turn_from: 0,
            turn_started: Instant::now(),
            started_at: 1_000,
            ended_at: None,
            state: DelegateStatus::Running,
            report: None,
            detail: None,
            status: None,
            last_error: None,
            denials: Vec::new(),
            conflicts: Vec::new(),
            work: Vec::new(),
            peers: Vec::new(),
            waiters: Vec::new(),
            last_result: None,
            closed_as: None,
            report_read: false,
            wake: ReportWake::Wakes,
            quiet: None,
            resting: None,
            held: Vec::new(),
            rev: 0,
            synced: None,
        };
        hub.slots.insert(1, Slot { token: "t".into(), next_run: 1, runs: vec![run] });
        hub
    }

    // ---------- più deleghe insieme (#286) ----------

    #[derive(Clone, Debug, PartialEq)]
    enum Did {
        Told(ChatCommand),
        Stopped,
    }

    thread_local! {
        /// Ciò che i delegati finti di questo test hanno ricevuto, con la chiave della loro coda.
        static DID: std::cell::RefCell<Vec<(u32, Did)>> = const { std::cell::RefCell::new(Vec::new()) };
        /// Se c'è, i processi finti non finiscono da soli: la fine di ognuno la decide il test.
        static SLOW: std::cell::RefCell<Option<Vec<Arc<std::sync::OnceLock<bool>>>>> = const { std::cell::RefCell::new(None) };
    }

    /// Processo finto di un delegato: annota i comandi, gli eventi li manda il test.
    struct FakeSession(u32);

    impl DelegateSession for FakeSession {
        fn command(&self, cmd: ChatCommand) {
            DID.with_borrow_mut(|d| d.push((self.0, Did::Told(cmd))));
        }

        fn stop(self: Box<Self>) -> Option<Closing> {
            DID.with_borrow_mut(|d| d.push((self.0, Did::Stopped)));
            SLOW.with_borrow_mut(|slow| {
                let slow = slow.as_mut()?;
                let (closing, end) = Closing::by_hand();
                slow.push(end);
                Some(closing)
            })
        }
    }

    fn open_fake(
        key: u32,
        _: Engine,
        options: &StartOptions,
        _: Option<&Job>,
        _: Arc<ChatInbox>,
    ) -> Result<Box<dyn DelegateSession>, ChatError> {
        assert!(options.trusted && options.mcp.is_none(), "un solo livello, solo in cartelle fidate");
        Ok(Box::new(FakeSession(key)))
    }

    /// Ciò che una chiamata MCP ha ricevuto finora.
    #[derive(Debug, Default)]
    struct Got {
        started: Option<String>,
        progress: Vec<String>,
        done: Option<(String, bool)>,
    }

    fn got(rx: &Receiver<BridgeEvent>) -> Got {
        let mut out = Got::default();
        for event in rx.try_iter() {
            match event {
                BridgeEvent::Started { id } => out.started = Some(id),
                BridgeEvent::Progress(text) => out.progress.push(text),
                BridgeEvent::Done { text, is_error } => out.done = Some((text, is_error)),
            }
        }
        out
    }

    /// Una conversazione che delega (pane 1), con delegati finti.
    struct Bench {
        hub: DelegateHub,
        parent: ParentView,
        dir: PathBuf,
    }

    impl Bench {
        fn new(tag: &str) -> Self {
            DID.with_borrow_mut(Vec::clear);
            SLOW.set(None);
            let dir = std::env::temp_dir().join(format!("spritzer-deleghe-{}-{tag}", std::process::id()));
            let cwd = dir.join("progetto");
            std::fs::create_dir_all(&cwd).unwrap();
            let trust_file = dir.join("trusted-folders.json");
            trust::set(Some(&trust_file), &cwd, true).unwrap();
            let mut hub = DelegateHub::new(Waker::default());
            hub.open = open_fake;
            hub.slots.insert(1, Slot { token: "t".into(), next_run: 0, runs: Vec::new() });
            let parent = ParentView {
                caller: Engine::Claude,
                cwd,
                off: BTreeSet::new(),
                mode: PermissionMode::Ask,
                allow_all: false,
                touched: Vec::new(),
                trust_file: Some(trust_file),
                book_file: None,
                catalog: Catalog::default(),
                existing_delegates: Vec::new(),
                past: Vec::new(),
            };
            Self { hub, parent, dir }
        }

        fn call(&mut self, name: &str, args: Value) -> Receiver<BridgeEvent> {
            let (tx, rx) = channel();
            let parent = self.parent.clone();
            let mut notices = Vec::new();
            self.hub.handle_call("t".into(), name.into(), &args, CallReply::new(tx), &Config::default(), None, &mut |_| Some(parent.clone()), &mut notices);
            assert!(notices.is_empty());
            rx
        }

        /// Delega un compito a un agente al volo che si chiama come il modello.
        fn delegate(&mut self, model: &str) -> Receiver<BridgeEvent> {
            self.call("delegate", json!({ "engine": "opencode", "model": model, "task": format!("compito di {model}") }))
        }

        fn key(&self, id: &str) -> u32 {
            self.hub.run(1, id).unwrap().key.unwrap()
        }

        /// Eventi dei delegati nell'ordine dato, come arrivano dalla coda.
        fn events(&mut self, events: Vec<(&str, ChatEvent)>) {
            for (id, event) in events {
                self.hub.inbox.push(self.key(id), vec![event]);
            }
            let parent = self.parent.clone();
            assert!(self.hub.pump(&Config::default(), None, &mut |_| Some(parent.clone())).is_empty());
        }

        fn statuses(&self) -> Vec<(String, DelegateStatus)> {
            self.hub.cards_of(1).into_iter().map(|c| (c.id, c.status)).collect()
        }

        fn stopped(&self) -> Vec<u32> {
            DID.with_borrow(|d| d.iter().filter(|(_, did)| *did == Did::Stopped).map(|(key, _)| *key).collect())
        }
    }

    impl Drop for Bench {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    fn step(title: &str) -> ChatEvent {
        // Id uguali per delegati diversi: li sceglie il motore, non devono confondersi.
        ChatEvent::Step { step: Step { id: "s1".into(), kind: StepKind::Read, title: title.into(), ..Default::default() } }
    }

    fn said(text: &str) -> ChatEvent {
        ChatEvent::TextDone { item: "t1".into(), text: Some(text.into()) }
    }

    fn asks(id: &str, command: &str) -> ChatEvent {
        ChatEvent::Permission {
            request: PermissionRequest {
                id: id.into(),
                what: PermissionKind::Command { command: command.into() },
                cwd: Some("C:\\p".into()),
                ..Default::default()
            },
        }
    }

    const END: ChatEvent = ChatEvent::TurnEnded { end: TurnEnd::Completed };

    /// L'agente dichiara di saper riprendere la sessione.
    fn resumes() -> ChatEvent {
        ChatEvent::Options { options: crate::entity::chat::AgentOptions { resume: true, ..Default::default() } }
    }

    fn session(id: &str) -> ChatEvent {
        ChatEvent::Session { id: Some(id.into()), title: None, version: None }
    }

    /// Testo della risposta immediata di una chiamata, e se è un errore.
    fn answer(b: &mut Bench, tool: &str, args: Value) -> (String, bool) {
        got(&b.call(tool, args)).done.expect("risposta immediata")
    }

    // ---------- elenco, deleghe finite e riposo (#288) ----------

    #[test]
    fn delegate_list_con_deleghe_al_lavoro_finite_e_di_prima_della_riapertura() {
        let mut b = Bench::new("elenco");
        // In «Pianifica» l'elenco funziona lo stesso.
        b.parent.mode = PermissionMode::Plan;
        let mut old = DelegateCard::new("d1", "vecchio", Engine::Codex, "compito di ieri", 1_000);
        old.status = DelegateStatus::Finished;
        old.ended_at = Some(61_000);
        old.report = Some("Fatto ieri.".into());
        b.parent.past = vec![old];
        b.parent.existing_delegates = vec!["d1".into()];
        assert!(answer(&mut b, "delegate_list", json!({})).0.contains("d1 · «vecchio»"));

        b.parent.mode = PermissionMode::Ask;
        let calls = [b.delegate("uno"), b.delegate("due")];
        let unheard = b.call("delegate", json!({ "engine": "opencode", "model": "tre", "task": "x", "wait": false }));
        assert_eq!(got(&unheard).started.as_deref(), Some("d4"));
        b.events(vec![("d2", said("Uno.")), ("d2", END), ("d4", said("Quattro.")), ("d4", END)]);
        assert!(got(&calls[0]).done.is_some());

        let (text, error) = answer(&mut b, "delegate_list", json!({}));
        assert!(!error, "{text}");
        let lines: Vec<&str> = text.lines().filter(|l| l.starts_with("- ")).collect();
        assert_eq!(lines.len(), 4, "{text}");
        assert!(lines[0].contains("d1 ·") && lines[0].contains("durata 1 min 0 s") && lines[0].ends_with("di prima della riapertura"), "{text}");
        assert!(lines[1].contains("d2 ·") && lines[1].contains("resoconto già letto"), "{text}");
        assert!(lines[2].contains("d3 ·") && lines[2].contains("stato: al lavoro") && lines[2].contains("continuare: no"), "{text}");
        assert!(lines[3].contains("d4 ·") && lines[3].contains("resoconto non letto"), "{text}");
        assert!(text.contains("Compito: compito di uno"), "{text}");

        // Si raccoglie quello non letto.
        assert!(answer(&mut b, "delegate_result", json!({ "id": "d4" })).0.contains("Quattro."));
        assert!(answer(&mut b, "delegate_list", json!({})).0.lines().any(|l| l.contains("d4 ·") && l.contains("già letto")));

        // La delega di prima: il resoconto si legge, ma non si continua.
        for tool in ["delegate_result", "delegate_stop"] {
            let (text, error) = answer(&mut b, tool, json!({ "id": "d1" }));
            assert!(!error && text.contains("Fatto ieri.") && text.contains("delega nuova"), "{tool}: {text}");
        }
        let (text, error) = answer(&mut b, "delegate_message", json!({ "id": "d1", "text": "ancora" }));
        assert!(error && text.contains("non si può continuare") && text.contains("delega nuova"), "{text}");
        let (text, error) = answer(&mut b, "delegate_result", json!({ "id": "d9" }));
        assert!(error && text.contains("d1 («vecchio»") && text.contains("d4"), "{text}");
    }

    #[test]
    fn un_messaggio_alla_prima_di_tre_deleghe_finite() {
        let mut b = Bench::new("prima-di-tre");
        let _calls = (b.delegate("uno"), b.delegate("due"), b.delegate("tre"));
        b.events(vec![("d1", resumes()), ("d1", session("s-uno")), ("d1", said("Uno.")), ("d1", END), ("d2", END), ("d3", END)]);
        let again = b.call("delegate_message", json!({ "id": "d1", "text": "ora i test" }));
        assert_eq!(got(&again).started.as_deref(), Some("d1"));
        assert!(!b.hub.run(1, "d1").unwrap().report_read, "il turno nuovo non è ancora letto");
        b.events(vec![("d1", said("Fatti i test.")), ("d1", END)]);
        assert!(got(&again).done.unwrap().0.contains("Fatti i test."));
        assert!(b.hub.run(1, "d1").unwrap().report_read);
        assert!(b.stopped().is_empty(), "il processo era ancora acceso");
    }

    #[test]
    fn un_delegato_fermo_si_spegne_e_riparte_al_messaggio_successivo() {
        let mut b = Bench::new("riposo");
        let _calls = (b.delegate("uno"), b.delegate("due"), b.delegate("tre"));
        let k1 = b.key("d1");
        b.events(vec![
            ("d1", resumes()),
            ("d1", session("s-uno")),
            ("d1", END),
            ("d2", session("s-due")),
            ("d2", END),
            ("d3", resumes()),
            ("d3", session("s-tre")),
        ]);
        let start = Instant::now();
        let second = std::time::Duration::from_secs(1);
        b.hub.rest(start);
        b.hub.rest(start + IDLE - second);
        assert!(b.stopped().is_empty(), "non ancora cinque minuti");
        b.hub.rest(start + IDLE);
        // d2 non sa riprendere la sessione e d3 lavora: restano accesi.
        assert_eq!(b.stopped(), [k1]);
        assert!(b.hub.awake() && b.hub.run(1, "d1").unwrap().session.is_none());
        assert!(answer(&mut b, "delegate_list", json!({})).0.lines().any(|l| l.contains("d1 ·") && l.contains("continuare: sì")));

        let again = b.call("delegate_message", json!({ "id": "d1", "text": "riprendi" }));
        assert_eq!(got(&again).started.as_deref(), Some("d1"));
        assert_ne!(b.key("d1"), k1);
        b.events(vec![("d1", said("Ripreso.")), ("d1", END)]);
        assert!(got(&again).done.unwrap().0.contains("Ripreso."));
    }

    #[test]
    fn una_delega_senza_sessione_da_riprendere_non_si_continua() {
        let mut b = Bench::new("non-continuabile");
        let _call = b.delegate("uno");
        let stop = answer(&mut b, "delegate_stop", json!({ "id": "d1" })).0;
        assert!(!stop.contains("delegate_message"), "{stop}");
        let (text, error) = answer(&mut b, "delegate_message", json!({ "id": "d1", "text": "ancora" }));
        assert!(error && text.contains("non si può riprendere") && text.contains("delega nuova"), "{text}");
        assert!(answer(&mut b, "delegate_list", json!({})).0.contains("continuare: no"));
        assert!(!b.hub.awake());
    }

    fn pairs(items: &[(&str, DelegateStatus)]) -> Vec<(String, DelegateStatus)> {
        items.iter().map(|(id, s)| (id.to_string(), *s)).collect()
    }

    // ---------- file in comune fra delegati (#287) ----------

    fn edits(path: &str) -> ChatEvent {
        ChatEvent::File { change: FileChange { id: "f1".into(), path: path.into(), kind: ChangeKind::Modify, ..Default::default() } }
    }

    /// I periodi si misurano in millisecondi: separa ciò che il test vuole in momenti diversi.
    fn tick() {
        std::thread::sleep(std::time::Duration::from_millis(2));
    }

    fn peers_of(bench: &Bench, id: &str) -> Vec<(String, String)> {
        let card = bench.hub.cards_of(1).into_iter().find(|c| c.id == id).unwrap();
        card.peer_conflicts.into_iter().map(|c| (c.path, c.id)).collect()
    }

    fn shared(path: &str, id: &str) -> Vec<(String, String)> {
        vec![(path.to_string(), id.to_string())]
    }

    #[test]
    fn stesso_file_da_due_delegati_insieme_avvisa_entrambi_e_entra_nel_resoconto_non_consegnato() {
        let mut bench = Bench::new("comune");
        let first = bench.delegate("m-uno");
        let second = bench.call("delegate", json!({ "engine": "opencode", "model": "m-due", "task": "t", "wait": false }));
        assert!(got(&second).done.is_some(), "con wait: false risponde subito");
        tick();
        bench.events(vec![("d1", edits("src/a.rs")), ("d2", edits("src/a.rs"))]);
        assert_eq!(peers_of(&bench, "d1"), shared("src/a.rs", "d2"));
        assert_eq!(peers_of(&bench, "d2"), shared("src/a.rs", "d1"));
        bench.events(vec![("d1", END), ("d2", END)]);
        let waited = got(&first).done.unwrap().0;
        assert!(waited.contains("file modificati anche da «m-due» (d2): src/a.rs"), "{waited}");
        let collected = got(&bench.call("delegate_result", json!({ "id": "d2" }))).done.unwrap().0;
        assert!(collected.contains("file modificati anche da «m-uno» (d1): src/a.rs"), "{collected}");
    }

    #[test]
    fn un_resoconto_gia_consegnato_non_cambia_e_si_aggiorna_solo_la_scheda() {
        let mut bench = Bench::new("consegnato");
        let first = bench.delegate("m-uno");
        let _second = bench.delegate("m-due");
        tick();
        bench.events(vec![("d1", edits("a.rs")), ("d1", END)]);
        let delivered = got(&first).done.unwrap().0;
        assert!(!delivered.contains("anche da"), "{delivered}");
        bench.events(vec![("d2", edits("a.rs"))]);
        assert_eq!(peers_of(&bench, "d1"), shared("a.rs", "d2"));
        let again = got(&bench.call("delegate_result", json!({ "id": "d1" }))).done.unwrap().0;
        assert_eq!(again, delivered);
    }

    #[test]
    fn un_resoconto_raccolto_dopo_dice_i_conflitti_nati_quando_la_delega_era_finita() {
        let mut bench = Bench::new("dopo");
        bench.call("delegate", json!({ "engine": "opencode", "model": "m-uno", "task": "t", "wait": false }));
        bench.call("delegate", json!({ "engine": "opencode", "model": "m-due", "task": "t", "wait": false }));
        tick();
        bench.events(vec![("d1", edits("a.rs")), ("d1", END), ("d2", edits("a.rs"))]);
        let late = got(&bench.call("delegate_result", json!({ "id": "d1" }))).done.unwrap().0;
        assert!(late.contains("file modificati anche da «m-due» (d2): a.rs"), "{late}");
    }

    #[test]
    fn deleghe_una_dopo_l_altra_non_danno_avvisi() {
        let mut bench = Bench::new("sequenza");
        let _first = bench.delegate("m-uno");
        tick();
        bench.events(vec![("d1", edits("a.rs")), ("d1", END)]);
        tick();
        let second = bench.delegate("m-due");
        bench.events(vec![("d2", edits("a.rs")), ("d2", END)]);
        assert!(peers_of(&bench, "d1").is_empty() && peers_of(&bench, "d2").is_empty());
        let report = got(&second).done.unwrap().0;
        assert!(!report.contains("anche da"), "{report}");
    }

    #[test]
    fn file_in_comune_fra_il_delegante_e_due_delegati() {
        let mut bench = Bench::new("tutti");
        bench.parent.touched = vec![(u64::MAX, "a.rs".to_string())];
        let _first = bench.delegate("m-uno");
        let _second = bench.delegate("m-due");
        tick();
        bench.events(vec![("d1", edits("a.rs")), ("d2", edits("a.rs"))]);
        for card in bench.hub.cards_of(1) {
            assert_eq!(card.conflicts, vec!["a.rs".to_string()], "{}", card.id);
            assert_eq!(card.peer_conflicts.len(), 1, "{}", card.id);
        }
    }

    #[test]
    fn due_deleghe_insieme_con_eventi_intrecciati() {
        use DelegateStatus::{Finished, Running};
        let mut b = Bench::new("intrecciate");
        let (one, two) = (b.delegate("uno"), b.delegate("due"));
        assert_eq!((got(&one).started.as_deref(), got(&two).started.as_deref()), (Some("d1"), Some("d2")));
        assert_eq!(b.statuses(), pairs(&[("d1", Running), ("d2", Running)]));
        // A ognuno il suo compito.
        let tasks: Vec<(u32, String)> = DID.with_borrow(|d| {
            d.iter().filter_map(|(k, did)| if let Did::Told(ChatCommand::Send { message }) = did { Some((*k, message.text.clone())) } else { None }).collect()
        });
        assert_eq!(tasks, [(b.key("d1"), "compito di uno".to_string()), (b.key("d2"), "compito di due".to_string())]);

        b.events(vec![("d1", step("a.rs")), ("d2", step("b.rs")), ("d1", said("Fatto uno.")), ("d2", said("Fatto due.")), ("d2", END)]);
        let (g1, g2) = (got(&one), got(&two));
        assert!(g1.progress.len() == 1 && g1.progress[0].contains("a.rs"), "{g1:?}");
        assert!(g2.progress.len() == 1 && g2.progress[0].contains("b.rs"), "{g2:?}");
        assert!(g1.done.is_none(), "la prima lavora ancora");
        let (text, error) = g2.done.unwrap();
        assert!(!error && text.starts_with("Delega d2") && text.contains("Fatto due.") && !text.contains("Fatto uno."), "{text}");
        assert_eq!(b.statuses(), pairs(&[("d1", Running), ("d2", Finished)]));

        b.events(vec![("d1", END)]);
        let (text, _) = got(&one).done.unwrap();
        assert!(text.starts_with("Delega d1") && text.contains("Fatto uno."), "{text}");
        // Le deleghe finite restano: una nuova non le scarta e i resoconti si rileggono per id.
        let _three = b.delegate("tre");
        assert_eq!(b.statuses(), pairs(&[("d1", Finished), ("d2", Finished), ("d3", Running)]));
        assert!(got(&b.call("delegate_result", json!({ "id": "d1" }))).done.unwrap().0.contains("Fatto uno."));
        assert!(b.stopped().is_empty());
    }

    #[test]
    fn stesso_agente_due_volte_la_richiesta_dice_anche_l_id() {
        let mut b = Bench::new("stesso");
        let _calls = (b.delegate("uno"), b.delegate("uno"), b.delegate("altro"));
        b.events(vec![("d2", asks("p1", "cargo test")), ("d3", asks("p1", "cargo doc"))]);
        let askers: Vec<(String, String)> =
            b.hub.mirrored_pending(1).iter().map(|p| (p.id().to_string(), p.asker().unwrap().to_string())).collect();
        assert_eq!(
            askers,
            [
                ("delegate-d2-p1".to_string(), "uno (opencode, d2)".to_string()),
                ("delegate-d3-p1".to_string(), "altro (opencode)".to_string()),
            ]
        );
        assert_eq!(b.hub.cards_of(1)[0].status, DelegateStatus::Running);
        assert_eq!(b.hub.cards_of(1)[1].status, DelegateStatus::WaitingPermission);
    }

    #[test]
    fn fermare_una_delega_lascia_lavorare_le_altre() {
        use DelegateStatus::{Interrupted, Running};
        let mut b = Bench::new("ferma");
        let calls = [b.delegate("uno"), b.delegate("due"), b.delegate("tre")];
        let (k1, k2) = (b.key("d1"), b.key("d2"));
        let stop = got(&b.call("delegate_stop", json!({ "id": "d1" }))).done.unwrap();
        assert!(!stop.1 && stop.0.contains("Delega d1") && stop.0.contains("Esito: interrotto"), "{stop:?}");
        assert_eq!(got(&calls[0]).done.unwrap().0, stop.0, "anche chi aspettava riceve l'esito");
        assert_eq!(b.statuses(), pairs(&[("d1", Interrupted), ("d2", Running), ("d3", Running)]));
        // «Ferma» sulla scheda.
        assert!(b.hub.stop_ui(1, "d2") && !b.hub.stop_ui(1, "d2") && !b.hub.stop_ui(1, "d9"));
        assert_eq!(b.stopped(), [k1, k2]);
        b.events(vec![("d3", step("c.rs"))]);
        let g3 = got(&calls[2]);
        assert!(g3.progress.len() == 1 && g3.done.is_none(), "{g3:?}");
        // Un id che non esiste elenca quelli validi, per tutti gli strumenti.
        for (tool, args) in [
            ("delegate_stop", json!({ "id": "d9" })),
            ("delegate_result", json!({ "id": "d9" })),
            ("delegate_message", json!({ "id": "d9", "text": "ciao" })),
        ] {
            let (text, error) = got(&b.call(tool, args)).done.unwrap();
            assert!(error && text.contains("«d9»") && ["d1", "d2", "d3"].iter().all(|id| text.contains(id)), "{tool}: {text}");
        }
    }

    #[test]
    fn interrompere_o_chiudere_il_delegante_ferma_tutte() {
        use DelegateStatus::{Finished, Interrupted};
        let mut b = Bench::new("tutte");
        let calls = [b.delegate("uno"), b.delegate("due"), b.delegate("tre")];
        b.events(vec![("d3", said("Fatto.")), ("d3", END)]);
        b.hub.interrupt(1);
        assert_eq!(b.statuses(), pairs(&[("d1", Interrupted), ("d2", Interrupted), ("d3", Finished)]));
        assert_eq!(b.stopped().len(), 2, "quella finita resta com'è");
        for rx in &calls[..2] {
            assert!(got(rx).done.unwrap().0.contains("il delegante è stato fermato"));
        }

        let calls = [b.delegate("quattro"), b.delegate("cinque")];
        // Le schede della chat, con una richiesta riportata ancora aperta.
        b.events(vec![("d5", asks("p1", "cargo test"))]);
        let mut chat = Conversation::new(PermissionMode::Ask);
        for card in b.hub.cards_of(1) {
            chat.apply(ChatEvent::Delegate { card }, 1);
        }
        chat.set_mirrored(delegation::MIRROR_PREFIX, b.hub.mirrored_pending(1));
        assert_eq!(chat.pending().len(), 1);
        let events = interrupt_cards(&mut chat, b.hub.cards_of(1), 2);
        assert_eq!(events.len(), 2, "solo le deleghe in corso");
        let active = chat.entries().iter().filter(|e| matches!(&e.kind, EntryKind::Delegate(c) if c.is_active())).count();
        assert_eq!((active, chat.pending().len()), (0, 0));

        b.hub.close(1);
        assert_eq!(b.stopped().len(), 5, "si spegne anche il processo di quella finita");
        assert!(b.hub.keys.is_empty() && b.hub.cards().is_empty());
        for rx in &calls {
            assert!(got(rx).done.unwrap().0.contains("la conversazione è stata chiusa"));
        }
    }

    #[test]
    fn i_permessi_vanno_alla_delega_giusta_anche_fra_d1_e_d10() {
        let mut b = Bench::new("permessi");
        let one = b.delegate("uno");
        b.hub.slots.get_mut(&1).unwrap().next_run = 9;
        let ten = b.delegate("dieci");
        assert_eq!(got(&ten).started.as_deref(), Some("d10"));
        b.events(vec![("d1", asks("p1", "cargo test")), ("d10", asks("p1", "cargo test")), ("d10", asks("0-p1", "git push"))]);
        let ids = |hub: &DelegateHub| hub.mirrored_pending(1).iter().map(|p| p.id().to_string()).collect::<Vec<_>>();
        assert_eq!(ids(&b.hub), ["delegate-d1-p1", "delegate-d10-p1", "delegate-d10-0-p1"]);

        assert!(b.hub.answer_mirrored(1, "delegate-d10-p1", Reply::Deny { message: None }, None));
        assert_eq!(ids(&b.hub), ["delegate-d1-p1", "delegate-d10-0-p1"]);
        assert!(b.hub.run(1, "d1").unwrap().denials.is_empty() && b.hub.run(1, "d10").unwrap().denials.len() == 1);
        // «Consenti sempre» di d1 non vale per d10.
        let Pending::Permission(request) = b.hub.conversation(1, "d1").unwrap().pending()[0].clone() else { panic!() };
        assert!(b.hub.answer_mirrored(1, "delegate-d1-p1", Reply::Allow, Rule::for_request(&request)));
        b.events(vec![("d1", asks("p2", "cargo test")), ("d10", asks("p2", "cargo test"))]);
        assert_eq!(ids(&b.hub), ["delegate-d10-0-p1", "delegate-d10-p2"]);
        // «Consenti tutto» nella chat delegante vale per tutte.
        b.events(vec![("d1", asks("p3", "git push"))]);
        assert_eq!(ids(&b.hub).len(), 3);
        assert!(b.hub.consent_all_pending(1));
        assert!(ids(&b.hub).is_empty());
        let answered = DID.with_borrow(|d| d.iter().filter(|(_, did)| matches!(did, Did::Told(ChatCommand::Answer { .. }))).map(|(k, _)| *k).collect::<Vec<_>>());
        let (k1, k10) = (b.key("d1"), b.key("d10"));
        assert_eq!(answered.iter().filter(|k| **k == k1).count(), 3);
        assert_eq!(answered.iter().filter(|k| **k == k10).count(), 3);
        assert!(got(&one).done.is_none());
    }

    #[test]
    fn senza_attesa_risponde_subito_e_il_resoconto_si_raccoglie_dopo() {
        let mut b = Bench::new("subito");
        let call = b.call("delegate", json!({ "engine": "opencode", "model": "uno", "task": "x", "wait": false }));
        let g = got(&call);
        let (text, error) = g.done.unwrap();
        assert_eq!(g.started.as_deref(), Some("d1"));
        assert!(!error && text.contains("Delega d1") && text.contains("delegate_result") && !text.contains("Esito"), "{text}");
        assert_eq!(b.statuses(), pairs(&[("d1", DelegateStatus::Running)]));

        // Due raccolte insieme; a una scade il limite di attesa e l'altra continua ad aspettare.
        let late = b.call("delegate_result", json!({ "id": "d1" }));
        let patient = b.call("delegate_result", json!({ "id": "d1" }));
        let (tx, rx) = channel();
        b.hub.handle_still_working("t", Some("d1".into()), tx);
        let (text, error) = rx.try_recv().unwrap();
        assert!(!error && text.contains("ancora al lavoro") && text.contains("d1"), "{text}");
        drop(late);
        b.events(vec![("d1", said("Fatto.")), ("d1", END)]);
        assert!(got(&patient).done.unwrap().0.contains("Fatto."));
        // Senza id (la chiamata non era ancora partita) si elencano le deleghe.
        let (tx, rx) = channel();
        b.hub.handle_still_working("t", None, tx);
        assert!(rx.try_recv().unwrap().0.contains("d1 («uno», finito)"));
    }

    #[test]
    fn un_messaggio_continua_la_delega_indicata_riaprendone_la_sessione() {
        let mut b = Bench::new("continua");
        let _calls = (b.delegate("uno"), b.delegate("due"));
        b.events(vec![("d1", resumes()), ("d1", session("s-uno")), ("d1", END)]);
        b.events(vec![("d1", ChatEvent::Exited { code: Some(0), stderr: String::new() })]);
        assert!(b.hub.run(1, "d1").unwrap().session.is_none());
        let again = b.call("delegate_message", json!({ "id": "d1", "text": "ora i test" }));
        assert_eq!(got(&again).started.as_deref(), Some("d1"));
        b.events(vec![("d2", said("Due.")), ("d1", said("Ancora uno.")), ("d1", END)]);
        let (text, _) = got(&again).done.unwrap();
        assert!(text.contains("Delega d1") && text.contains("Ancora uno.") && !text.contains("Due."), "{text}");
        assert_eq!(b.statuses(), pairs(&[("d1", DelegateStatus::Finished), ("d2", DelegateStatus::Running)]));
        // Mentre lavora non si può scrivergli dagli strumenti.
        assert!(got(&b.call("delegate_message", json!({ "id": "d2", "text": "x" }))).done.unwrap().1);
    }

    // ---------- processo di prima ancora in chiusura ----------

    impl Bench {
        /// Delega «d1» finita, che si può riprendere e il cui processo ci mette a chiudersi.
        fn slow(tag: &str) -> Self {
            let mut b = Self::new(tag);
            SLOW.set(Some(Vec::new()));
            let _call = b.delegate("uno");
            b.events(vec![("d1", resumes()), ("d1", session("s-uno")), ("d1", said("Fatto.")), ("d1", END)]);
            let start = Instant::now();
            b.hub.rest(start);
            b.hub.rest(start + IDLE);
            assert_eq!(b.stopped().len(), 1);
            b
        }

        /// Il processo in chiusura finisce e la UI si sveglia.
        fn ended(&mut self) -> Vec<Notice> {
            SLOW.with_borrow(|slow| slow.iter().flatten().for_each(|end| {
                let _ = end.set(true);
            }));
            let parent = self.parent.clone();
            self.hub.pump(&Config::default(), None, &mut |_| Some(parent.clone()))
        }

        fn sent(&self) -> Vec<String> {
            DID.with_borrow(|d| {
                let text = |did: &Did| if let Did::Told(ChatCommand::Send { message }) = did { Some(message.text.clone()) } else { None };
                d.iter().filter_map(|(_, did)| text(did)).skip(1).collect()
            })
        }
    }

    #[test]
    fn il_messaggio_aspetta_la_fine_del_processo_di_prima() {
        let mut b = Bench::slow("chiusura");
        let again = b.call("delegate_message", json!({ "id": "d1", "text": "riprendi" }));
        let g = got(&again);
        assert!(g.started.as_deref() == Some("d1") && g.done.is_none());
        assert!(!b.hub.awake() && b.sent().is_empty(), "la sessione è ancora dell'altro processo");
        assert_eq!(b.statuses(), pairs(&[("d1", DelegateStatus::Running)]));
        // Un altro messaggio va in coda, un risveglio qualunque non cambia niente.
        let parent = b.parent.clone();
        b.hub.user_message(1, "d1", "e poi questo", &Config::default(), None, &parent).unwrap();
        b.events(Vec::new());
        assert!(!b.hub.awake());

        assert!(b.ended().is_empty());
        assert_eq!(b.sent(), ["riprendi"]);
        b.events(vec![("d1", END)]);
        assert_eq!(b.sent(), ["riprendi", "e poi questo"]);
        b.events(vec![("d1", said("Ripreso.")), ("d1", END)]);
        assert!(got(&again).done.unwrap().0.contains("Ripreso."));
    }

    #[test]
    fn fermato_o_chiuso_mentre_aspetta_non_riparte() {
        let mut b = Bench::slow("chiusura-ferma");
        let again = b.call("delegate_message", json!({ "id": "d1", "text": "riprendi" }));
        assert!(b.hub.stop_ui(1, "d1"));
        assert!(got(&again).done.unwrap().0.contains("fermato dall'utente"));
        assert!(b.ended().is_empty() && b.sent().is_empty() && !b.hub.awake());

        let mut b = Bench::slow("chiusura-chat");
        let again = b.call("delegate_message", json!({ "id": "d1", "text": "riprendi" }));
        b.hub.close(1);
        assert!(got(&again).done.unwrap().0.contains("la conversazione è stata chiusa"));
        assert!(b.ended().is_empty() && b.sent().is_empty() && !b.hub.awake());
    }

    /// La fiducia può mancare quando tocca a lui: chi aspettava lo sa e la delega non resta aperta.
    #[test]
    fn una_ripresa_rimandata_che_non_riesce_si_dice() {
        let mut b = Bench::slow("chiusura-fiducia");
        let again = b.call("delegate_message", json!({ "id": "d1", "text": "riprendi" }));
        trust::set(b.parent.trust_file.as_deref(), &b.parent.cwd, false).unwrap();
        assert_eq!(b.ended().len(), 1);
        assert_eq!(got(&again).done, Some((UNTRUSTED_RESUME.to_string(), true)));
        assert_eq!(b.statuses(), pairs(&[("d1", DelegateStatus::Error)]));
        assert!(!b.hub.awake() && b.sent().is_empty());
    }

    /// Una scheda si rifà solo se è cambiata la delega o, finché lavora, il delegante.
    #[test]
    fn le_schede_si_riguardano_solo_se_e_cambiato_qualcosa() {
        let mut b = Bench::new("schede");
        let _calls = (b.delegate("uno"), b.delegate("due"));
        let ids = |b: &mut Bench, parent: u64| b.hub.changed_cards(|_| Some(parent)).into_iter().map(|(_, c)| c.id).collect::<Vec<_>>();
        assert_eq!(ids(&mut b, 1), ["d1", "d2"]);
        assert!(ids(&mut b, 1).is_empty());
        b.events(vec![("d2", step("a.rs"))]);
        assert_eq!(ids(&mut b, 1), ["d2"]);
        assert_eq!(ids(&mut b, 2), ["d1", "d2"]);
        b.events(vec![("d1", said("Fatto.")), ("d1", END)]);
        assert_eq!(ids(&mut b, 2), ["d1"]);
        assert_eq!(ids(&mut b, 3), ["d2"], "quella finita non dipende più dal delegante");
        assert!(b.hub.stop_ui(1, "d2"));
        assert_eq!(ids(&mut b, 3), ["d2"]);
        assert!(b.hub.changed_cards(|_| None).is_empty());
    }

    // ---------- risveglio del delegante (#289) ----------

    impl Bench {
        /// Delega senza aspettare.
        fn launch(&mut self, model: &str) {
            let _ = self.call("delegate", json!({ "engine": "opencode", "model": model, "task": "x", "wait": false }));
        }

        fn wake(&mut self, delegator: &Conversation) -> Option<UserMessage> {
            self.hub.wake_message(1, delegator)
        }
    }

    fn turn_open() -> Conversation {
        let mut c = Conversation::new(PermissionMode::Ask);
        c.send(UserMessage::text("delega"), 1);
        c
    }

    fn turn_closed() -> Conversation {
        let mut c = turn_open();
        c.apply(END, 2);
        c
    }

    #[test]
    fn due_deleghe_finite_a_turno_chiuso_risvegliano_una_volta_sola() {
        let mut b = Bench::new("risveglio");
        b.launch("uno");
        b.launch("due");
        let mut chat = turn_closed();
        b.events(vec![("d1", said("Fatto uno.")), ("d1", END)]);
        assert_eq!(b.wake(&chat), None, "una lavora ancora");
        b.events(vec![("d2", said("Fatto due.")), ("d2", END)]);
        let m = b.wake(&chat).expect("tutte finite");
        assert_eq!((m.from.as_deref(), m.reports), (Some("Spritzer"), 2));
        assert!(m.text.contains("Fatto uno.") && m.text.contains("Fatto due."), "{}", m.text);
        assert_eq!(b.wake(&chat), None, "nessun doppio invio");
        // Il delegante riprende e chiude di nuovo il turno: non c'è altro da leggere.
        chat.send(m, 3);
        chat.apply(END, 4);
        assert_eq!(b.wake(&chat), None);
        // Un turno nuovo dello stesso delegato è un resoconto nuovo.
        drop(b.call("delegate_message", json!({ "id": "d1", "text": "ora i test" })));
        assert_eq!(b.wake(&chat), None);
        b.events(vec![("d1", ChatEvent::TextDone { item: "t2".into(), text: Some("Test scritti.".into()) }), ("d1", END)]);
        let m = b.wake(&chat).expect("nessuno aspettava più la chiamata");
        assert!(m.reports == 1 && m.text.contains("Test scritti.") && !m.text.contains("Fatto due."), "{}", m.text);
    }

    #[test]
    fn i_resoconti_gia_letti_non_si_rimandano() {
        let mut b = Bench::new("letti");
        // Letto da chi aspettava, con `delegate_result` e con la risposta a tempo scaduto.
        let waiting = b.delegate("uno");
        b.launch("due");
        b.launch("tre");
        b.launch("quattro");
        for id in ["d1", "d2", "d3", "d4"] {
            b.events(vec![(id, said("Fatto.")), (id, END)]);
        }
        assert!(got(&waiting).done.is_some());
        assert!(got(&b.call("delegate_result", json!({ "id": "d2" }))).done.is_some());
        let (tx, rx) = channel();
        b.hub.handle_still_working("t", Some("d3".into()), tx);
        assert!(!rx.try_recv().unwrap().1);
        assert_eq!(b.wake(&turn_open()), None, "si guarda alla fine del turno");
        let m = b.wake(&turn_closed()).unwrap();
        assert!(m.reports == 1 && m.text.contains("Delega d4"), "{}", m.text);

        b.launch("cinque");
        b.events(vec![("d5", END)]);
        let _ = got(&b.call("delegate_result", json!({ "id": "d5" })));
        assert_eq!(b.wake(&turn_closed()), None, "letto tutto: nessun risveglio");
    }

    #[test]
    fn chi_non_aspetta_piu_non_ha_letto_il_resoconto() {
        let mut b = Bench::new("scaduta");
        drop(b.delegate("uno"));
        b.events(vec![("d1", said("Fatto.")), ("d1", END)]);
        assert_eq!(b.wake(&turn_closed()).map(|m| m.reports), Some(1));
    }

    #[test]
    fn invia_ora_lascia_le_deleghe_al_lavoro_e_non_silenziose() {
        use super::super::chat_glue::stops_delegates;
        let mut b = Bench::new("invia-ora-deleghe");
        b.launch("uno");
        b.launch("due");
        let mut parent = turn_open();
        parent.send(UserMessage::text("nuovo"), 2);
        let queued = parent.queue()[0].message.id.clone();
        let out = parent.send_queued_now(&queued, 3);
        assert_eq!(out.commands, [ChatCommand::Interrupt]);
        let event = ChatEvent::TurnEnded { end: TurnEnd::Interrupted };
        let stop = stops_delegates(&event, parent.sending_now());
        let out = parent.apply(event, 4);
        assert!(out.commands.iter().any(|cmd| matches!(cmd, ChatCommand::Send { message } if message.text == "nuovo")));
        if stop {
            b.hub.interrupt(1);
        }
        assert!(!stop);
        assert_eq!(b.statuses(), pairs(&[("d1", DelegateStatus::Running), ("d2", DelegateStatus::Running)]));
        assert!(b.stopped().is_empty());
        assert_eq!(b.hub.run(1, "d1").unwrap().wake, ReportWake::Wakes);

        b.events(vec![("d1", said("Fatto.")), ("d1", END)]);
        assert!(b.wake(&parent).is_none(), "aspetta anche l'altra delega e la fine del turno");
        b.events(vec![("d2", END)]);
        assert!(b.wake(&parent).is_none(), "il delegante sta ancora lavorando al messaggio nuovo");
        parent.apply(END, 5);
        let m = b.wake(&parent).expect("i resoconti arrivano al delegante");
        assert!(m.reports == 2 && m.text.contains("Fatto."), "{}", m.text);
    }

    #[test]
    fn esc_e_stop_fermano_le_deleghe_e_esc_dopo_invia_ora_vince() {
        use super::super::chat_glue::stops_delegates;
        use DelegateStatus::{Interrupted, Running};
        let mut b = Bench::new("stop-deleghe");
        b.launch("uno");
        b.launch("due");
        assert!(b.hub.stop_ui(1, "d1"));
        assert_eq!(b.statuses(), pairs(&[("d1", Interrupted), ("d2", Running)]));
        b.hub.interrupt(1);
        assert_eq!(b.statuses(), pairs(&[("d1", Interrupted), ("d2", Interrupted)]));
        assert_eq!(b.stopped().len(), 2);

        let mut b = Bench::new("esc-dopo-invia-ora");
        b.launch("uno");
        let mut parent = turn_open();
        parent.send(UserMessage::text("nuovo"), 2);
        let queued = parent.queue()[0].message.id.clone();
        let out = parent.send_queued_now(&queued, 3);
        assert_eq!(out.commands, [ChatCommand::Interrupt]);
        parent.interrupt();
        assert!(!parent.sending_now());
        let event = ChatEvent::TurnEnded { end: TurnEnd::Interrupted };
        assert!(stops_delegates(&event, parent.sending_now()));
        let out = parent.apply(event, 4);
        assert!(!out.commands.iter().any(|cmd| matches!(cmd, ChatCommand::Send { .. })));
        b.hub.interrupt(1);
        assert_eq!(b.statuses(), pairs(&[("d1", Interrupted)]));
        assert_eq!(b.hub.run(1, "d1").unwrap().wake, ReportWake::Silent);
        assert_eq!(b.wake(&turn_closed()), None, "Esc non risveglia");
    }

    #[test]
    fn un_attesa_annullata_non_ferma_la_delega_ne_segna_letto_il_resoconto() {
        let mut b = Bench::new("attesa-annullata");
        let waiting = b.call("delegate", json!({ "engine": "opencode", "model": "uno", "task": "x" }));
        assert_eq!(got(&waiting).started.as_deref(), Some("d1"));
        drop(waiting);
        assert_eq!(b.statuses(), pairs(&[("d1", DelegateStatus::Running)]));
        b.events(vec![("d1", said("Fatto."))]);
        assert_eq!(b.statuses(), pairs(&[("d1", DelegateStatus::Running)]), "la delega continua");
        b.events(vec![("d1", END)]);
        assert_eq!(b.statuses(), pairs(&[("d1", DelegateStatus::Finished)]));
        assert!(b.stopped().is_empty());
        let run = b.hub.run(1, "d1").unwrap();
        assert!(!run.report_read, "nessuno ha ricevuto il resoconto");
        assert_eq!(run.wake, ReportWake::Wakes);
        let m = b.wake(&turn_closed()).expect("il risveglio lo consegna");
        assert!(m.reports == 1 && m.text.contains("Fatto."), "{}", m.text);
        assert!(b.hub.run(1, "d1").unwrap().report_read);
    }

    #[test]
    fn ferma_non_risveglia_da_sola_e_l_interruzione_mai() {
        let mut b = Bench::new("fermate");
        b.launch("uno");
        assert!(b.hub.stop_ui(1, "d1"));
        assert_eq!(b.wake(&turn_closed()), None, "fermata dall'utente, da sola");
        b.launch("due");
        b.events(vec![("d2", said("Fatto due.")), ("d2", END)]);
        let m = b.wake(&turn_closed()).unwrap();
        assert!(m.reports == 2 && m.text.contains("Esito: interrotto") && m.text.contains("Fatto due."), "{}", m.text);

        b.launch("tre");
        b.launch("quattro");
        b.events(vec![("d3", said("Fatto.")), ("d3", END)]);
        b.hub.interrupt(1);
        assert_eq!(b.wake(&turn_closed()), None, "neanche dopo il messaggio successivo dell'utente");
        assert!(got(&b.call("delegate_result", json!({ "id": "d3" }))).done.unwrap().0.contains("Fatto."), "si può ancora chiedere");
    }

    // ---------- incroci fra avviso sui file, elenco e risveglio (#287, #288, #289) ----------

    #[test]
    fn l_avviso_aggiunto_alla_consegna_non_rende_il_resoconto_di_nuovo_da_leggere() {
        let mut b = Bench::new("avviso-e-risveglio");
        b.launch("uno");
        b.launch("due");
        tick();
        b.events(vec![("d1", edits("a.rs")), ("d2", edits("a.rs")), ("d1", said("Uno.")), ("d1", END), ("d2", said("Due.")), ("d2", END)]);
        let m = b.wake(&turn_closed()).unwrap();
        assert!(m.reports == 2 && m.text.contains("anche da «due» (d2): a.rs") && m.text.contains("anche da «uno» (d1): a.rs"), "{}", m.text);
        // Riletto dopo il risveglio è lo stesso testo, con un avviso solo.
        let again = answer(&mut b, "delegate_result", json!({ "id": "d1" })).0;
        assert!(m.text.contains(&again) && again.matches("Avviso di Spritzer").count() == 1, "{again}");

        // Il motore riapre e chiude il turno da solo senza dire altro: niente di nuovo da leggere.
        b.events(vec![("d1", ChatEvent::TurnStarted), ("d1", END)]);
        assert!(b.hub.run(1, "d1").unwrap().report_read);
        assert_eq!(b.wake(&turn_closed()), None);
        assert_eq!(answer(&mut b, "delegate_result", json!({ "id": "d1" })).0, again);
        // Se invece dice altro, il resoconto è nuovo e porta ancora l'avviso.
        let more = ChatEvent::TextDone { item: "t2".into(), text: Some("Finito anche il resto.".into()) };
        b.events(vec![("d1", ChatEvent::TurnStarted), ("d1", more), ("d1", END)]);
        let m = b.wake(&turn_closed()).unwrap();
        assert!(m.reports == 1 && m.text.contains("Finito anche il resto."), "{}", m.text);
        assert_eq!(m.text.matches("Avviso di Spritzer").count(), 1, "{}", m.text);
    }

    #[test]
    fn un_delegato_a_riposo_con_il_resoconto_non_letto_risveglia_lo_stesso() {
        let mut b = Bench::new("riposo-e-risveglio");
        b.launch("uno");
        b.launch("due");
        let k1 = b.key("d1");
        b.events(vec![("d1", resumes()), ("d1", session("s-uno")), ("d1", said("Fatto uno.")), ("d1", END)]);
        let start = Instant::now();
        b.hub.rest(start);
        b.hub.rest(start + IDLE);
        assert_eq!(b.stopped(), [k1], "spento prima che il delegante lo leggesse");
        assert_eq!(b.wake(&turn_closed()), None, "d2 lavora ancora");
        b.events(vec![("d2", said("Fatto due.")), ("d2", END)]);
        let m = b.wake(&turn_closed()).unwrap();
        assert!(m.reports == 2 && m.text.contains("Fatto uno.") && m.text.contains("Fatto due."), "{}", m.text);
        // Anche quando a riposo c'è solo lui.
        b.launch("tre");
        b.events(vec![("d3", resumes()), ("d3", session("s-tre")), ("d3", said("Fatto tre.")), ("d3", END)]);
        let start = Instant::now();
        b.hub.rest(start);
        b.hub.rest(start + IDLE);
        assert!(b.hub.run(1, "d3").unwrap().session.is_none());
        assert_eq!(b.wake(&turn_closed()).map(|m| m.reports), Some(1));
    }

    #[test]
    fn delegate_list_segna_letto_il_resoconto_consegnato_dal_risveglio() {
        let mut b = Bench::new("elenco-e-risveglio");
        b.launch("uno");
        b.events(vec![("d1", said("Fatto.")), ("d1", END)]);
        assert!(answer(&mut b, "delegate_list", json!({})).0.contains("resoconto non letto"));
        // Una risposta che non arriva a nessuno non conta come lettura.
        let (tx, rx) = channel();
        drop(rx);
        b.hub.handle_still_working("t", Some("d1".into()), tx);
        assert!(answer(&mut b, "delegate_list", json!({})).0.contains("resoconto non letto"));
        assert!(b.wake(&turn_closed()).is_some());
        let list = answer(&mut b, "delegate_list", json!({})).0;
        assert!(list.contains("resoconto già letto") && !list.contains("resoconto non letto"), "{list}");
    }

    #[test]
    fn un_delegato_ripreso_dall_utente_non_risveglia_chi_aveva_gia_letto() {
        let mut b = Bench::new("ripreso");
        b.launch("uno");
        b.events(vec![("d1", END)]);
        assert!(got(&b.call("delegate_result", json!({ "id": "d1" }))).done.is_some());
        let parent = b.parent.clone();
        b.hub.user_message(1, "d1", "ancora", &Config::default(), None, &parent).unwrap();
        b.launch("due");
        b.events(vec![("d2", said("Fatto due.")), ("d2", END)]);
        assert_eq!(b.wake(&turn_closed()), None, "d1 lavora ancora");
        b.events(vec![("d1", said("Ancora fatto.")), ("d1", END)]);
        assert_eq!(b.wake(&turn_closed()).map(|m| m.reports), Some(2), "accompagna l'altra");
        b.hub.user_message(1, "d1", "e poi", &Config::default(), None, &parent).unwrap();
        b.events(vec![("d1", END)]);
        assert_eq!(b.wake(&turn_closed()), None, "da sola no");
    }

    #[test]
    fn la_richiesta_del_delegato_si_vede_in_due_posti_e_si_risponde_una_volta() {
        let mut hub = hub_con_richiesta("p1", "cargo test");
        let mirrored = hub.mirrored_pending(1);
        assert_eq!(mirrored.len(), 1);
        let Pending::Permission(r) = &mirrored[0] else { panic!() };
        assert_eq!(r.id, "delegate-d1-p1");
        assert_eq!(r.delegate.as_deref(), Some("d1"));
        assert_eq!(r.asker.as_deref(), Some("documentatore (GitHub Copilot)"));
        assert_eq!(
            delegation::delegate_asker("documentatore", Engine::Copilot),
            "documentatore (GitHub Copilot)"
        );
        // Risponde nella chat delegante: la delega riceve la risposta e l'altra scheda sparisce.
        assert!(hub.answer_mirrored(1, "delegate-d1-p1", Reply::Allow, None));
        assert!(hub.mirrored_pending(1).is_empty());
        assert!(hub.conversation(1, "d1").unwrap().pending().is_empty());
        // Una seconda risposta alla stessa richiesta non passa, da nessuno dei due posti.
        assert!(!hub.answer_mirrored(1, "delegate-d1-p1", Reply::Allow, None));
        assert!(!hub.answer_from_pane(1, "d1", "p1", Reply::Allow, None));
        assert!(!hub.answer_mirrored(1, "delegate-d2-p1", Reply::Allow, None));
        assert!(!hub.answer_from_pane(1, "d2", "p1", Reply::Allow, None));
    }

    #[test]
    fn consenti_sempre_del_delegato_copre_le_successive_solo_in_questa_delega() {
        let mut hub = hub_con_richiesta("p1", "cargo test");
        let rule = Rule::for_request(&crate::entity::chat::PermissionRequest {
            id: "p1".into(),
            what: crate::entity::chat::PermissionKind::Command { command: "cargo test".into() },
            cwd: Some("C:\\p".into()),
            ..Default::default()
        })
        .unwrap();
        // Un'altra richiesta già in attesa dello stesso delegato.
        let second = crate::entity::chat::PermissionRequest {
            id: "p2".into(),
            what: crate::entity::chat::PermissionKind::Command { command: "cargo test -- --nocapture".into() },
            cwd: Some("C:\\p".into()),
            asker: Some("documentatore (GitHub Copilot)".into()),
            ..Default::default()
        };
        {
            let run = hub.run_mut(1, "d1").unwrap();
            run.conversation.apply(ChatEvent::Permission { request: second }, 1_002);
            assert_eq!(run.conversation.pending().len(), 2);
        }
        // Consenti sempre dal pane del delegato: copre anche la seconda in attesa.
        assert!(hub.answer_from_pane(1, "d1", "p1", Reply::Allow, Some(rule.clone())));
        {
            let run = hub.run(1, "d1").unwrap();
            assert!(run.conversation.pending().is_empty());
            assert_eq!(run.conversation.rules(), &[rule]);
        }
        assert!(hub.mirrored_pending(1).is_empty());
        // Una nuova delega non eredita le regole di quella finita.
        let fresh = hub_con_richiesta("p1", "cargo test");
        assert!(fresh.conversation(1, "d1").unwrap().rules().is_empty());
    }

    #[test]
    fn consenti_tutto_del_delegante_consente_le_richieste_del_delegato() {
        let mut hub = hub_con_richiesta("p1", "cargo test");
        assert!(hub.consent_all_pending(1));
        assert!(hub.conversation(1, "d1").unwrap().pending().is_empty());
        assert!(hub.mirrored_pending(1).is_empty());
        assert!(!hub.consent_all_pending(1), "niente più in attesa");
        assert!(hub.run(1, "d1").unwrap().denials.is_empty());
        // Un permesso che arriva dopo, con «Consenti tutto» nella chat delegante, si consente da solo.
        let mut hub = hub_con_richiesta("p1", "cargo test");
        assert!(hub.answer_mirrored(1, "delegate-d1-p1", Reply::Allow, None));
        {
            let run = hub.run_mut(1, "d1").unwrap();
            run.key = Some(9);
        }
        hub.keys.insert(9, RunRef { pane: 1, id: "d1".into() });
        let mut notices = Vec::new();
        let request = crate::entity::chat::PermissionRequest {
            id: "p2".into(),
            what: crate::entity::chat::PermissionKind::Command { command: "git push".into() },
            cwd: Some("C:\\p".into()),
            ..Default::default()
        };
        hub.handle_event(9, ChatEvent::Permission { request }, PermissionMode::Ask, true, &[], &mut notices);
        assert!(hub.conversation(1, "d1").unwrap().pending().is_empty());
        assert!(hub.mirrored_pending(1).is_empty());
        assert!(notices.is_empty());
        assert!(hub.run(1, "d1").unwrap().denials.is_empty());
    }

    #[test]
    fn un_permesso_rifiutato_dall_utente_entra_nel_resoconto() {
        let mut hub = hub_con_richiesta("p1", "cargo test");
        assert!(hub.answer_mirrored(1, "delegate-d1-p1", Reply::Deny { message: Some("usa npm".into()) }, None));
        assert!(hub.conversation(1, "d1").unwrap().pending().is_empty());
        let card = hub.cards_of(1).remove(0);
        assert_eq!(card.status, DelegateStatus::Running);
        // Al turno chiuso l'esito è «rifiutato» e il dettaglio nomina il comando rifiutato.
        let run = hub.run_mut(1, "d1").unwrap();
        let _ = finalize_run(run, TurnEnd::Completed, None);
        let text = run.last_result.clone().unwrap();
        assert_eq!(run.state, DelegateStatus::Rejected);
        assert!(text.contains("Esito: rifiutato") && text.contains("comando rifiutato"));
        let _ = card;
    }

    #[test]
    fn strumenti_e_argomenti_del_ponte() {
        assert_eq!(
            parse_call("delegate", &json!({ "agent": " revisore ", "task": " controlla " })),
            Ok(DelegateCall::Start {
                target: delegation::DelegateTarget { agent: "revisore".into(), ..Default::default() },
                task: "controlla".into(),
                wait: true,
            })
        );
        assert_eq!(
            parse_call(
                "delegate",
                &json!({ "engine": "opencode", "model": "deepseek/deepseek-flash", "effort": "low", "task": " controlla " })
            ),
            Ok(DelegateCall::Start {
                target: delegation::DelegateTarget {
                    agent: String::new(),
                    engine: Some("opencode".into()),
                    model: Some("deepseek/deepseek-flash".into()),
                    effort: Some("low".into()),
                },
                task: "controlla".into(),
                wait: true,
            })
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
        assert_eq!(
            parse_call("delegate", &json!({})),
            Ok(DelegateCall::Start { target: delegation::DelegateTarget::default(), task: String::new(), wait: true })
        );
        for (wait, expected) in [(json!(false), false), (json!("False"), false), (json!(true), true), (json!(null), true)] {
            let call = parse_call("delegate", &json!({ "engine": "codex", "task": "x", "wait": wait })).unwrap();
            assert!(matches!(call, DelegateCall::Start { wait, .. } if wait == expected), "{call:?}");
        }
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
    fn il_pane_di_un_delegato_si_trova_per_delegante_e_id() {
        let mut card = DelegateCard::new("d1", "documentatore", Engine::Claude, "Commenta orders.ts", 1_000);
        card.finish(DelegateOutcome::Finished, Some("Fatto.".into()), None, Vec::new(), 5_000);
        let conv = delegation::card_conversation(&card, "Claude Code");
        assert_eq!(delegate_pane_state(&conv).as_deref(), Some("done"));
        let active = {
            let mut c = Conversation::new(PermissionMode::Ask);
            c.send(UserMessage::text("lavora"), 1);
            c
        };
        assert_eq!(delegate_pane_state(&active).as_deref(), Some("working"));
        let chat = ChatPane::open_delegate(
            Engine::Claude,
            conv,
            PaneId(3),
            "d1".into(),
            "documentatore".into(),
            "Commenta orders.ts".into(),
        );
        let pane = PaneState::new(PaneBody::Chat(Box::new(chat)), Program::Chat(Engine::Claude), String::new(), None);
        let mut panes = HashMap::new();
        panes.insert(PaneId(7), pane);
        assert_eq!(find_delegate_pane(&panes, PaneId(3), "d1"), Some(PaneId(7)));
        assert_eq!(find_delegate_pane(&panes, PaneId(3), "d2"), None);
        assert_eq!(find_delegate_pane(&panes, PaneId(4), "d1"), None);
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
            catalog: Catalog::default(),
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
