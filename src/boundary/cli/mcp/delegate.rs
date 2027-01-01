//! Server MCP di delega (`spritzer mcp --delegate`) e ponte locale per la singola conversazione
//! che lo riceve (#261).
//!
//! A differenza di `spritzer mcp` (browser di debug):
//! - non si installa nei file di configurazione dell'utente e non avvia mai una finestra di
//!   Spritzer se il ponte non risponde;
//! - riceve indirizzo e token segreto legato alla conversazione tramite variabili d'ambiente
//!   ([`ENV_ADDR`], [`ENV_TOKEN`]) passate solo al processo dell'agente di quella chat;
//! - inoltra in tempo reale le notifiche di avanzamento MCP (`notifications/progress`) e, prima
//!   che scada il limite di attesa del motore chiamante, risponde «ancora al lavoro» con l'`id`
//!   da passare a `delegate_result`;
//! - ogni `tools/call` gira in un thread suo (#285): il lettore di stdin continua a servire le
//!   altre richieste, e le risposte, ognuna con il suo `id`, possono uscire in ordine diverso.

use crate::boundary::system::project_agents;
use crate::control::input::{Wake, Waker};
use crate::entity::chat::Engine;
use crate::entity::chat::delegation::{self, AgentBrief, ENV_ADDR, ENV_TOKEN, MCP_SERVER};
use crate::entity::chat::options::Catalog;
use serde_json::{Value, json};
use std::collections::{BTreeSet, HashMap};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

const DEFAULT_PROTOCOL: &str = "2025-06-18";

// ---------- lato agente: `spritzer mcp --delegate` su stdio ----------

pub fn run_stdio() {
    let addr = std::env::var(ENV_ADDR).ok().filter(|s| !s.trim().is_empty());
    let token = std::env::var(ENV_TOKEN).ok().filter(|s| !s.trim().is_empty());
    let out = Arc::new(Mutex::new(std::io::stdout()));
    serve_stdio(std::io::stdin().lock(), out.clone(), addr.as_deref(), token.as_deref());
    // Le chiamate appese non si aspettano: finiscono con il processo. L'uscita resta occupata da
    // qui in poi, così l'arresto non può troncare a metà una riga che uno di quei thread inizia ora.
    std::mem::forget(out.lock().unwrap_or_else(PoisonError::into_inner));
}

struct InFlightEntry {
    stream: TcpStream,
    cancelled: Arc<AtomicBool>,
}

type InFlight = Arc<Mutex<HashMap<String, InFlightEntry>>>;

/// Chiave stabile per l'id di una richiesta JSON-RPC (numero o stringa).
fn request_key(id: &Value) -> String {
    match id {
        Value::String(s) => format!("s:{s}"),
        Value::Number(n) => format!("n:{n}"),
        other => format!("j:{other}"),
    }
}

/// `notifications/cancelled`: annulla la chiamata indicata e chiude il suo collegamento, così il
/// ponte di Spritzer se ne accorge e non considera consegnato il resoconto.
fn cancel_requests(msg: &Value, inflight: &InFlight) {
    let one = |m: &Value| {
        if m.get("method").and_then(Value::as_str) != Some("notifications/cancelled") {
            return;
        }
        let Some(id) = m.pointer("/params/requestId") else { return };
        let entry = inflight.lock().unwrap_or_else(|e| e.into_inner()).remove(&request_key(id));
        if let Some(entry) = entry {
            entry.cancelled.store(true, Ordering::Relaxed);
            let _ = entry.stream.shutdown(Shutdown::Both);
        }
    };
    match msg {
        Value::Array(batch) => batch.iter().for_each(one),
        single => one(single),
    }
}

/// Ciclo JSON-RPC 2.0 su `input` / `out`, separato dalle variabili d'ambiente per i test.
///
/// Ritorna alla chiusura di `input` senza aspettare le chiamate in corso: restituisce i thread
/// ancora da raccogliere, che scrivono su `out` la loro risposta quando arriva.
pub fn serve_stdio<W: Write + Send + 'static>(
    input: impl BufRead,
    out: Arc<Mutex<W>>,
    addr: Option<&str>,
    token: Option<&str>,
) -> Vec<JoinHandle<()>> {
    let mut calls: Vec<JoinHandle<()>> = Vec::new();
    let inflight: InFlight = Arc::new(Mutex::new(HashMap::new()));
    for line in input.lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        let msg = match serde_json::from_str::<Value>(&line) {
            Ok(msg) => msg,
            Err(e) => {
                let error = json!({
                    "jsonrpc": "2.0",
                    "id": null,
                    "error": { "code": -32700, "message": format!("JSON non valido: {e}") }
                });
                if !send_line(&out, &error) {
                    break;
                }
                continue;
            }
        };
        cancel_requests(&msg, &inflight);
        let slow = match &msg {
            Value::Array(batch) => batch.iter().any(is_tool_call),
            single => is_tool_call(single),
        };
        if slow {
            let out = out.clone();
            let addr = addr.map(str::to_string);
            let token = token.map(str::to_string);
            let inflight = inflight.clone();
            calls.retain(|c| !c.is_finished());
            calls.push(std::thread::spawn(move || {
                if let Some(r) = handle_message(&msg, addr.as_deref(), token.as_deref(), &out, &inflight) {
                    send_line(&out, &r);
                }
            }));
        } else if let Some(r) = handle_message(&msg, addr, token, &out, &inflight)
            && !send_line(&out, &r)
        {
            break;
        }
    }
    calls
}

/// Scrive un messaggio come riga intera: l'uscita è condivisa fra lettore e chiamate, e il lucchetto
/// tenuto per tutta la riga impedisce che avanzamenti e risposte si mescolino.
fn send_line(out: &Mutex<impl Write>, msg: &Value) -> bool {
    let line = format!("{msg}\n");
    let mut out = out.lock().unwrap_or_else(PoisonError::into_inner);
    out.write_all(line.as_bytes()).and_then(|()| out.flush()).is_ok()
}

fn is_tool_call(msg: &Value) -> bool {
    msg.get("id").is_some() && msg.get("method").and_then(Value::as_str) == Some("tools/call")
}

/// Risposta a un messaggio o a un batch. Le `tools/call` di un batch girano insieme e la risposta
/// resta un solo array, nell'ordine delle richieste.
fn handle_message(
    msg: &Value,
    addr: Option<&str>,
    token: Option<&str>,
    out: &Mutex<impl Write + Send>,
    inflight: &InFlight,
) -> Option<Value> {
    let Value::Array(batch) = msg else {
        return handle_rpc(msg, addr, token, out, inflight);
    };
    let replies: Vec<Value> = std::thread::scope(|scope| {
        // Prima si avviano tutte, poi si raccolgono.
        let pending: Vec<_> = batch
            .iter()
            .map(|m| {
                if is_tool_call(m) {
                    Ok(scope.spawn(move || handle_rpc(m, addr, token, out, inflight)))
                } else {
                    Err(handle_rpc(m, addr, token, out, inflight))
                }
            })
            .collect();
        pending.into_iter().filter_map(|p| p.map_or_else(|ready| ready, |call| call.join().ok().flatten())).collect()
    });
    (!replies.is_empty()).then_some(Value::Array(replies))
}

fn handle_rpc(msg: &Value, addr: Option<&str>, token: Option<&str>, out: &Mutex<impl Write>, inflight: &InFlight) -> Option<Value> {
    let method = msg.get("method").and_then(Value::as_str).unwrap_or_default();
    let id = msg.get("id").cloned()?;
    if method.starts_with("notifications/") {
        return None;
    }
    let result = match method {
        "initialize" => {
            let version = msg.pointer("/params/protocolVersion").and_then(Value::as_str).unwrap_or(DEFAULT_PROTOCOL);
            let remote = describe_remote(addr, token).unwrap_or_default();
            json!({
                "protocolVersion": version,
                "capabilities": { "tools": {} },
                "serverInfo": { "name": MCP_SERVER, "version": env!("CARGO_PKG_VERSION") },
                "instructions": delegation::server_instructions(&remote.agents, &remote.catalog),
            })
        }
        "ping" => json!({}),
        "tools/list" => {
            let remote = describe_remote(addr, token).unwrap_or_default();
            json!({ "tools": delegation::tools_schema(&remote.agents, &remote.catalog) })
        }
        "tools/call" => {
            let name = msg.pointer("/params/name").and_then(Value::as_str).unwrap_or_default();
            let args = msg.pointer("/params/arguments").cloned().unwrap_or_else(|| json!({}));
            let progress_token = msg
                .pointer("/params/_meta/progressToken")
                .filter(|v| v.is_string() || v.is_number())
                .cloned();
            call_remote(addr, token, name, &args, progress_token.as_ref(), out, inflight, &request_key(&id))
        }
        _ => {
            return Some(json!({
                "jsonrpc": "2.0",
                "id": id,
                "error": { "code": -32601, "message": format!("metodo sconosciuto: {method}") }
            }));
        }
    };
    Some(json!({ "jsonrpc": "2.0", "id": id, "result": result }))
}

fn tool_reply(text: impl Into<String>, is_error: bool) -> Value {
    json!({ "content": [{ "type": "text", "text": text.into() }], "isError": is_error })
}

fn connect_bridge(addr: Option<&str>, timeout: Duration) -> Result<TcpStream, String> {
    let addr = addr.filter(|a| !a.trim().is_empty()).ok_or_else(|| "indirizzo del ponte di delega mancante".to_string())?;
    let parsed: SocketAddr = addr.parse().map_err(|_| "indirizzo del ponte di delega non valido".to_string())?;
    TcpStream::connect_timeout(&parsed, timeout)
        .map_err(|_| "La conversazione di Spritzer non è raggiungibile o è stata chiusa.".to_string())
}

#[derive(Default)]
struct Remote {
    agents: Vec<AgentBrief>,
    catalog: Catalog,
}

fn describe_remote(addr: Option<&str>, token: Option<&str>) -> Option<Remote> {
    let token = token.filter(|t| !t.trim().is_empty())?;
    let mut stream = connect_bridge(addr, Duration::from_secs(2)).ok()?;
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let req = json!({ "token": token, "action": "describe" });
    writeln!(stream, "{req}").ok()?;
    stream.flush().ok()?;
    let mut line = String::new();
    BufReader::new(stream).read_line(&mut line).ok()?;
    let v: Value = serde_json::from_str(&line).ok()?;
    if v["ok"] != true {
        return None;
    }
    Some(Remote {
        agents: serde_json::from_value(v["agents"].clone()).ok()?,
        catalog: serde_json::from_value(v["catalog"].clone()).unwrap_or_default(),
    })
}

struct InFlightCall<'a> {
    map: &'a InFlight,
    key: Option<String>,
    cancelled: Arc<AtomicBool>,
}

impl<'a> InFlightCall<'a> {
    fn register(map: &'a InFlight, key: &str, stream: &TcpStream) -> Self {
        let cancelled = Arc::new(AtomicBool::new(false));
        let saved = stream.try_clone().ok().map(|clone| {
            map.lock().unwrap_or_else(|e| e.into_inner()).insert(
                key.to_string(),
                InFlightEntry { stream: clone, cancelled: cancelled.clone() },
            );
            key.to_string()
        });
        Self { map, key: saved, cancelled }
    }
}

impl Drop for InFlightCall<'_> {
    fn drop(&mut self) {
        if let Some(key) = &self.key {
            self.map.lock().unwrap_or_else(|e| e.into_inner()).remove(key);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn call_remote(
    addr: Option<&str>,
    token: Option<&str>,
    name: &str,
    args: &Value,
    progress_token: Option<&Value>,
    mcp_out: &Mutex<impl Write>,
    inflight: &InFlight,
    request: &str,
) -> Value {
    let Some(token) = token.filter(|t| !t.trim().is_empty()) else {
        return tool_reply("Token della conversazione mancante: lo strumento di delega è riservato alle chat di Spritzer.", true);
    };
    let mut stream = match connect_bridge(addr, Duration::from_secs(3)) {
        Ok(s) => s,
        Err(e) => return tool_reply(e, true),
    };
    let _inflight = InFlightCall::register(inflight, request, &stream);
    let cancelled = _inflight.cancelled.clone();
    let req = json!({ "token": token, "action": "call", "name": name, "arguments": args });
    if writeln!(stream, "{req}").and_then(|()| stream.flush()).is_err() {
        return tool_reply("Connessione con la conversazione di Spritzer interrotta.", true);
    }
    // Il timeout breve serve solo a riprendere il controllo e accorgersi di un annullamento; le
    // attese lunghe (180 s di Codex in poi) le gestisce il ponte con «ancora al lavoro».
    let _ = stream.set_read_timeout(Some(Duration::from_millis(100)));
    let mut pending: Vec<u8> = Vec::new();
    let mut line = String::new();
    let mut buf = [0u8; 4096];
    loop {
        if cancelled.load(Ordering::Relaxed) {
            return tool_reply("La delega è stata annullata.", true);
        }
        match stream.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                pending.extend_from_slice(&buf[..n]);
                while let Some(pos) = pending.iter().position(|b| *b == b'\n') {
                    line.clear();
                    line.push_str(&String::from_utf8_lossy(&pending[..pos]));
                    pending.drain(..=pos);
                    if line.trim().is_empty() {
                        continue;
                    }
                    let Ok(frame) = serde_json::from_str::<Value>(&line) else { continue };
                    match frame["kind"].as_str() {
                        Some("progress") => {
                            if let Some(pt) = progress_token {
                                let step = frame["step"].as_u64().unwrap_or(1);
                                let message = frame["message"].as_str().unwrap_or_default();
                                let note = json!({
                                    "jsonrpc": "2.0",
                                    "method": "notifications/progress",
                                    "params": {
                                        "progressToken": pt,
                                        "progress": step,
                                        "message": message,
                                    }
                                });
                                send_line(mcp_out, &note);
                            }
                        }
                        Some("done") => {
                            let text = frame["text"].as_str().unwrap_or_default();
                            let is_error = frame["isError"] == true;
                            return tool_reply(text, is_error);
                        }
                        _ => {}
                    }
                }
            }
            Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut | std::io::ErrorKind::Interrupted) => {}
            Err(_) => break,
        }
    }
    tool_reply("La conversazione di Spritzer è stata chiusa mentre la delega era in corso.", true)
}

// ---------- lato app: ponte TCP locale per le conversazioni ----------

/// Stato pubblicato per il token di una conversazione aperta.
#[derive(Clone, Debug)]
pub struct SlotInfo {
    pub caller: Engine,
    pub cwd: PathBuf,
    pub off: BTreeSet<String>,
    pub trust_file: Option<PathBuf>,
    pub book_file: Option<PathBuf>,
    /// Ultimi modelli dichiarati dai motori: finiscono nella descrizione degli strumenti di delega.
    pub catalog: Catalog,
    /// Sovrascrive `delegation::wait_limit(caller)` nei test rapidi.
    pub wait_limit: Option<Duration>,
}

/// Eventi mandati dal coordinatore della delega alla chiamata MCP in attesa.
#[derive(Clone, Debug)]
pub enum BridgeEvent {
    /// Identificativo della delega avviata o agganciata (serve se scade il tempo di attesa).
    Started { id: String },
    /// Avanzamento intermedio da inoltrare come `notifications/progress`.
    Progress(String),
    /// Risultato conclusivo per questa chiamata MCP.
    Done { text: String, is_error: bool },
}

/// Risposta a una chiamata MCP in attesa. Diventa chiusa quando il ponte si accorge che il
/// processo dell'agente si è scollegato: un resoconto mandato dopo non risulta consegnato.
#[derive(Clone)]
pub struct CallReply {
    tx: Sender<BridgeEvent>,
    closed: Arc<AtomicBool>,
}

impl CallReply {
    pub fn new(tx: Sender<BridgeEvent>) -> Self {
        Self { tx, closed: Arc::new(AtomicBool::new(false)) }
    }

    pub fn send(&self, event: BridgeEvent) -> Result<(), BridgeEvent> {
        if self.is_closed() {
            return Err(event);
        }
        self.tx.send(event).map_err(|e| e.0)
    }

    pub fn is_closed(&self) -> bool {
        self.closed.load(Ordering::Relaxed)
    }
}

/// Richiesta consegnata dal ponte TCP al thread principale (`Wake::Delegate`).
pub enum BridgeCommand {
    Call {
        token: String,
        name: String,
        args: Value,
        reply: CallReply,
    },
    /// Il limite di attesa della singola chiamata MCP è scaduto: chiede il testo «ancora al lavoro»
    /// (o il risultato finale se il turno si è appena concluso) e sgancia l'attesa.
    StillWorking {
        token: String,
        id: Option<String>,
        reply: Sender<(String, bool)>,
    },
}

struct Shared {
    slots: Mutex<HashMap<String, SlotInfo>>,
    tx: Sender<BridgeCommand>,
    waker: Waker,
    closed: AtomicBool,
}

impl Shared {
    fn slot(&self, token: &str) -> Option<SlotInfo> {
        self.slots.lock().unwrap_or_else(|e| e.into_inner()).get(token).cloned()
    }
}

/// Server TCP su `127.0.0.1:0` posseduto dall'istanza di Spritzer (o da un banco di prova).
pub struct DelegateServer {
    addr: SocketAddr,
    shared: Arc<Shared>,
    rx: Mutex<Receiver<BridgeCommand>>,
}

impl DelegateServer {
    pub fn start(waker: Waker) -> Option<Self> {
        let listener = TcpListener::bind(("127.0.0.1", 0)).ok()?;
        let addr = listener.local_addr().ok()?;
        let (tx, rx) = channel();
        let shared = Arc::new(Shared {
            slots: Mutex::new(HashMap::new()),
            tx,
            waker,
            closed: AtomicBool::new(false),
        });
        let s = shared.clone();
        std::thread::Builder::new()
            .name("spritzer-mcp-delegate".into())
            .spawn(move || {
                for stream in listener.incoming().flatten() {
                    if s.closed.load(Ordering::Relaxed) {
                        break;
                    }
                    let s2 = s.clone();
                    let _ = std::thread::Builder::new()
                        .name("spritzer-mcp-dcall".into())
                        .spawn(move || serve_connection(stream, &s2));
                }
            })
            .ok()?;
        Some(Self { addr, shared, rx: Mutex::new(rx) })
    }

    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    pub fn upsert_slot(&self, token: &str, info: SlotInfo) {
        self.shared.slots.lock().unwrap_or_else(|e| e.into_inner()).insert(token.to_string(), info);
    }

    pub fn remove_slot(&self, token: &str) {
        self.shared.slots.lock().unwrap_or_else(|e| e.into_inner()).remove(token);
    }

    pub fn clear_slots(&self) {
        self.shared.slots.lock().unwrap_or_else(|e| e.into_inner()).clear();
    }

    pub fn drain(&self) -> Vec<BridgeCommand> {
        let rx = self.rx.lock().unwrap_or_else(|e| e.into_inner());
        let mut out = Vec::new();
        while let Ok(cmd) = rx.try_recv() {
            out.push(cmd);
        }
        out
    }

    /// Genera un token casuale a 256 bit in esadecimale, unico per conversazione.
    pub fn new_token() -> String {
        use std::collections::hash_map::RandomState;
        use std::hash::{BuildHasher, Hasher};
        static SEQ: AtomicU64 = AtomicU64::new(1);
        let seq = SEQ.fetch_add(1, Ordering::Relaxed);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let mut out = String::with_capacity(64);
        for i in 0..4u64 {
            let mut h = RandomState::new().build_hasher();
            h.write_u64(seq);
            h.write_u64(i);
            h.write_u128(nanos);
            h.write_u32(std::process::id());
            out.push_str(&format!("{:016x}", h.finish()));
        }
        out
    }
}

impl Drop for DelegateServer {
    fn drop(&mut self) {
        self.shared.closed.store(true, Ordering::Relaxed);
        let _ = TcpStream::connect_timeout(&self.addr, Duration::from_millis(50));
    }
}

fn serve_connection(mut stream: TcpStream, shared: &Shared) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
    let Ok(cloned) = stream.try_clone() else { return };
    let mut line = String::new();
    if BufReader::new(cloned).read_line(&mut line).is_err() || line.trim().is_empty() {
        return;
    }
    let Ok(req) = serde_json::from_str::<Value>(&line) else {
        let _ = writeln!(stream, "{}", json!({ "kind": "done", "text": "Richiesta non valida.", "isError": true }));
        return;
    };
    let token = req["token"].as_str().unwrap_or_default();
    let Some(slot) = shared.slot(token) else {
        let err = json!({
            "ok": false,
            "kind": "done",
            "text": "Token di delega non valido o conversazione chiusa.",
            "isError": true,
        });
        let _ = writeln!(stream, "{err}");
        let _ = stream.flush();
        return;
    };

    match req["action"].as_str() {
        Some("describe") => {
            let agents: Vec<AgentBrief> = project_agents::usable(
                &slot.cwd,
                slot.trust_file.as_deref(),
                slot.book_file.as_deref(),
                &slot.off,
            )
            .iter()
            .map(AgentBrief::from)
            .collect();
            let _ = writeln!(stream, "{}", json!({ "ok": true, "engine": slot.caller, "agents": agents, "catalog": slot.catalog }));
            let _ = stream.flush();
        }
        Some("call") => {
            let name = req["name"].as_str().unwrap_or_default().to_string();
            let args = req.get("arguments").cloned().unwrap_or_else(|| json!({}));
            // Per `delegate_message`, `delegate_result` e `delegate_stop` l'id è già nella chiamata:
            // va letto prima che gli argomenti passino all'app.
            let asked_id = args["id"].as_str().map(str::trim).filter(|id| !id.is_empty()).map(str::to_string);
            let (ev_tx, ev_rx) = channel();
            let closed = Arc::new(AtomicBool::new(false));
            let reply = CallReply { tx: ev_tx, closed: closed.clone() };
            if shared
                .tx
                .send(BridgeCommand::Call { token: token.to_string(), name: name.clone(), args, reply: reply.clone() })
                .is_err()
            {
                let _ = writeln!(
                    stream,
                    "{}",
                    json!({ "kind": "done", "text": "Conversazione di Spritzer chiusa.", "isError": true })
                );
                return;
            }
            shared.waker.wake(Wake::Delegate);
            let _watch = Watcher::spawn(&stream, closed.clone());

            let limit = slot.wait_limit.unwrap_or_else(|| delegation::wait_limit(slot.caller));
            let deadline = Instant::now() + limit;
            let mut run_id = asked_id;
            let mut step = 0u64;

            loop {
                if reply.is_closed() {
                    return;
                }
                let remaining = deadline.saturating_duration_since(Instant::now());
                // Un pezzo alla volta per accorgersi presto della disconnessione del processo.
                let wait = remaining.min(Duration::from_millis(100));
                match ev_rx.recv_timeout(wait) {
                    Ok(event) => {
                        if reply.is_closed() {
                            return;
                        }
                        match event {
                            BridgeEvent::Started { id } => run_id = Some(id),
                            BridgeEvent::Progress(message) => {
                                step += 1;
                                let frame = json!({ "kind": "progress", "step": step, "message": message });
                                if writeln!(stream, "{frame}").and_then(|()| stream.flush()).is_err() {
                                    return;
                                }
                            }
                            BridgeEvent::Done { text, is_error } => {
                                let _ = writeln!(stream, "{}", json!({ "kind": "done", "text": text, "isError": is_error }));
                                let _ = stream.flush();
                                return;
                            }
                        }
                    }
                    Err(RecvTimeoutError::Timeout) => {
                        if reply.is_closed() {
                            return;
                        }
                        if Instant::now() < deadline {
                            continue;
                        }
                        let (snap_tx, snap_rx) = channel();
                        let _ = shared.tx.send(BridgeCommand::StillWorking {
                            token: token.to_string(),
                            id: run_id.clone(),
                            reply: snap_tx,
                        });
                        shared.waker.wake(Wake::Delegate);
                        let (text, is_error) = snap_rx
                            .recv_timeout(Duration::from_secs(3))
                            .unwrap_or_else(|_| (still_working_fallback(run_id.as_deref()), false));
                        let _ = writeln!(stream, "{}", json!({ "kind": "done", "text": text, "isError": is_error }));
                        let _ = stream.flush();
                        return;
                    }
                    Err(RecvTimeoutError::Disconnected) => {
                        if reply.is_closed() {
                            return;
                        }
                        let _ = writeln!(
                            stream,
                            "{}",
                            json!({ "kind": "done", "text": "La delega è terminata per chiusura della conversazione.", "isError": true })
                        );
                        let _ = stream.flush();
                        return;
                    }
                }
            }
        }
        _ => {
            let _ = writeln!(stream, "{}", json!({ "kind": "done", "text": "Azione sconosciuta.", "isError": true }));
        }
    }
}

/// Sorveglia il lato client del ponte durante una chiamata: se il processo dell'agente chiude il
/// collegamento, la risposta diventa chiusa e un resoconto mandato dopo non risulta consegnato.
struct Watcher {
    stop: Arc<AtomicBool>,
}

impl Watcher {
    fn spawn(stream: &TcpStream, closed: Arc<AtomicBool>) -> Option<Self> {
        let mut watch = stream.try_clone().ok()?;
        let _ = watch.set_read_timeout(Some(Duration::from_millis(80)));
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        std::thread::Builder::new()
            .name("spritzer-mcp-watch".into())
            .spawn(move || {
                let mut buf = [0u8; 16];
                while !flag.load(Ordering::Relaxed) {
                    match watch.read(&mut buf) {
                        Ok(0) => {
                            closed.store(true, Ordering::Relaxed);
                            return;
                        }
                        Ok(_) => {}
                        Err(e)
                            if matches!(
                                e.kind(),
                                std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut | std::io::ErrorKind::Interrupted
                            ) => {}
                        Err(_) => {
                            closed.store(true, Ordering::Relaxed);
                            return;
                        }
                    }
                }
            })
            .ok()?;
        Some(Self { stop })
    }
}

impl Drop for Watcher {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// Testo «ancora al lavoro» di ripiego, quando l'app non risponde in tempo. Con più deleghe insieme
/// un id tirato a indovinare potrebbe essere di un'altra: se non è noto non se ne nomina nessuno.
fn still_working_fallback(id: Option<&str>) -> String {
    match id {
        Some(id) => format!(
            "Delega {id}: ancora al lavoro. Chiama `delegate_result` con `id: \"{id}\"` per continuare ad attendere."
        ),
        None => "La delega è ancora al lavoro. Richiama `delegate_result` con l'id ricevuto per continuare ad attendere."
            .to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::boundary::system::{project_agents as disk, trust};
    use crate::entity::chat::{AgentOptions, ModelOption};
    use crate::entity::chat::project_agents::ProjectAgent;
    use std::io::{Cursor, Read};

    /// Margine largo: serve solo a far fallire un test invece di bloccarlo su una macchina carica.
    const PATIENCE: Duration = Duration::from_secs(5);

    /// Serve tutte le richieste, aspetta le chiamate avviate e restituisce le righe uscite.
    fn serve_all(requests: String, addr: &str, token: Option<&str>) -> Vec<Value> {
        let out = Arc::new(Mutex::new(Vec::new()));
        for call in serve_stdio(Cursor::new(requests), out.clone(), Some(addr), token) {
            call.join().unwrap();
        }
        let bytes = out.lock().unwrap().clone();
        json_lines(bytes)
    }

    fn json_lines(bytes: Vec<u8>) -> Vec<Value> {
        String::from_utf8(bytes).unwrap().lines().map(|l| serde_json::from_str(l).unwrap()).collect()
    }

    /// Ponte finto: consegna al test ogni richiesta con la sua connessione, così è il test a
    /// decidere quando e che cosa rispondere.
    fn fake_bridge() -> (String, Receiver<(Value, TcpStream)>) {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let addr = listener.local_addr().unwrap().to_string();
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let mut line = String::new();
                BufReader::new(stream.try_clone().unwrap()).read_line(&mut line).unwrap();
                if tx.send((serde_json::from_str(&line).unwrap(), stream)).is_err() {
                    break;
                }
            }
        });
        (addr, rx)
    }

    fn progress(stream: &mut TcpStream, step: u64, message: &str) {
        writeln!(stream, "{}", json!({ "kind": "progress", "step": step, "message": message })).unwrap();
    }

    fn done(stream: &mut TcpStream, text: &str) {
        writeln!(stream, "{}", json!({ "kind": "done", "text": text, "isError": false })).unwrap();
    }

    fn call(id: u64, task: &str, progress_token: Value) -> Value {
        json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": "tools/call",
            "params": {
                "name": "delegate",
                "arguments": { "task": task },
                "_meta": { "progressToken": progress_token }
            }
        })
    }

    fn task_of(request: &Value) -> String {
        request["arguments"]["task"].as_str().unwrap().to_string()
    }

    fn text_of(reply: &Value) -> &str {
        reply["result"]["content"][0]["text"].as_str().unwrap()
    }

    /// Stdin tenuto aperto dal test: finisce quando il mittente viene chiuso.
    struct Input {
        rx: Receiver<Vec<u8>>,
        rest: Vec<u8>,
    }

    impl Read for Input {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            if self.rest.is_empty() {
                match self.rx.recv() {
                    Ok(bytes) => self.rest = bytes,
                    Err(_) => return Ok(0),
                }
            }
            let n = buf.len().min(self.rest.len());
            buf[..n].copy_from_slice(&self.rest[..n]);
            self.rest.drain(..n);
            Ok(n)
        }
    }

    /// Stdout che consegna al test ogni riga appena è completa.
    struct Output {
        tx: Sender<String>,
        partial: Vec<u8>,
    }

    impl Write for Output {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            for &b in buf {
                if b == b'\n' {
                    let _ = self.tx.send(String::from_utf8(std::mem::take(&mut self.partial)).unwrap());
                } else {
                    self.partial.push(b);
                }
            }
            Ok(buf.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    /// Processo MCP in un thread, con stdin aperto e un ponte finto.
    struct Session {
        stdin: Option<Sender<Vec<u8>>>,
        stdout: Receiver<String>,
        ended: Receiver<Vec<JoinHandle<()>>>,
        bridge: Receiver<(Value, TcpStream)>,
    }

    impl Session {
        fn start() -> Self {
            let (addr, bridge) = fake_bridge();
            let (stdin, rx) = channel();
            let (tx, stdout) = channel();
            let (end_tx, ended) = channel();
            std::thread::spawn(move || {
                let input = BufReader::new(Input { rx, rest: Vec::new() });
                let out = Arc::new(Mutex::new(Output { tx, partial: Vec::new() }));
                let _ = end_tx.send(serve_stdio(input, out, Some(&addr), Some("t")));
            });
            Self { stdin: Some(stdin), stdout, ended, bridge }
        }

        fn send(&self, msg: &Value) {
            self.stdin.as_ref().unwrap().send(format!("{msg}\n").into_bytes()).unwrap();
        }

        fn reply(&self) -> Value {
            serde_json::from_str(&self.stdout.recv_timeout(PATIENCE).expect("nessuna riga in uscita")).unwrap()
        }

        fn request(&self) -> (Value, TcpStream) {
            self.bridge.recv_timeout(PATIENCE).expect("nessuna richiesta al ponte")
        }

        /// Due richieste arrivate al ponte, ordinate per compito.
        fn two_requests(&self) -> (TcpStream, TcpStream) {
            let (first, second) = (self.request(), self.request());
            if task_of(&first.0) < task_of(&second.0) { (first.1, second.1) } else { (second.1, first.1) }
        }
    }

    fn setup_trusted_project(tag: &str) -> (PathBuf, PathBuf, PathBuf, PathBuf) {
        let base = std::env::temp_dir().join(format!("spritzer-mcp-deleg-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let proj = base.join("proj");
        std::fs::create_dir_all(&proj).unwrap();
        let trust_file = base.join("trusted-folders.json");
        let book_file = base.join("accepted-agents.json");
        trust::set(Some(&trust_file), &proj, true).unwrap();
        let agent = ProjectAgent {
            name: "revisore".into(),
            engine: Engine::Opencode,
            model: None,
            effort: None,
            goal: "Revisiona il codice Rust".into(),
        };
        disk::save(&proj, &disk::load(&proj), &disk::Change::Add(agent.clone())).unwrap();
        let key = trust::folder_key(&proj).unwrap();
        disk::change_book(Some(&book_file), |b| b.accept(&key, &agent)).unwrap();
        (base, proj, trust_file, book_file)
    }

    #[test]
    fn initialize_list_progress_and_still_working_round_trip() {
        let (base, proj, trust_file, book_file) = setup_trusted_project("stdio");
        let server = DelegateServer::start(Waker::default()).unwrap();
        let token = DelegateServer::new_token();
        server.upsert_slot(
            &token,
            SlotInfo {
                caller: Engine::Claude,
                cwd: proj.clone(),
                off: BTreeSet::new(),
                trust_file: Some(trust_file),
                book_file: Some(book_file),
                catalog: Catalog::from([(
                    Engine::Opencode,
                    AgentOptions { models: vec![ModelOption { id: "deepseek/deepseek-flash".into(), ..Default::default() }], ..Default::default() },
                )]),
                wait_limit: Some(Duration::from_millis(120)),
            },
        );
        let addr = server.addr().to_string();

        // Thread che simula il gestore UI: prima chiamata finisce dopo due notifiche di avanzamento;
        // seconda chiamata supera il limite di 120 ms e scatta «ancora al lavoro».
        let srv_ref = &server;
        std::thread::scope(|scope| {
            scope.spawn(move || {
                let mut handled = 0;
                let start = Instant::now();
                while handled < 3 && start.elapsed() < Duration::from_secs(5) {
                    for cmd in srv_ref.drain() {
                        match cmd {
                            BridgeCommand::Call { name, args, reply, .. } if name == "delegate" => {
                                assert_eq!(args["engine"], "opencode");
                                assert_eq!(args["model"], "deepseek/deepseek-flash");
                                assert_eq!(args["task"], "controlla");
                                reply.send(BridgeEvent::Started { id: "d1".into() }).unwrap();
                                reply.send(BridgeEvent::Progress("revisore (opencode): Legge src/lib.rs".into())).unwrap();
                                reply.send(BridgeEvent::Done { text: "Esito: finito".into(), is_error: false }).unwrap();
                                handled += 1;
                            }
                            BridgeCommand::Call { name, reply, .. } if name == "delegate_result" => {
                                reply.send(BridgeEvent::Started { id: "d2".into() }).unwrap();
                                // Non manda `Done`: lascia scattare il timeout di attesa!
                                std::mem::forget(reply);
                                handled += 1;
                            }
                            BridgeCommand::StillWorking { id, reply, .. } => {
                                assert_eq!(id.as_deref(), Some("d2"));
                                reply
                                    .send((
                                        "Delega d2 («revisore» · opencode): ancora al lavoro. Chiama `delegate_result` con `id: \"d2\"`.".into(),
                                        false,
                                    ))
                                    .unwrap();
                                handled += 1;
                            }
                            _ => {}
                        }
                    }
                    std::thread::sleep(Duration::from_millis(10));
                }
            });

            let requests = [
                json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": { "protocolVersion": "2025-06-18" } }),
                json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }),
                json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" }),
                json!({
                    "jsonrpc": "2.0",
                    "id": 3,
                    "method": "tools/call",
                    "params": {
                        "name": "delegate",
                        "arguments": { "engine": "opencode", "model": "deepseek/deepseek-flash", "task": "controlla" },
                        "_meta": { "progressToken": "pt-42" }
                    }
                }),
                json!({
                    "jsonrpc": "2.0",
                    "id": 4,
                    "method": "tools/call",
                    "params": { "name": "delegate_result", "arguments": { "id": "d2" } }
                }),
            ]
            .iter()
            .map(Value::to_string)
            .collect::<Vec<_>>()
            .join("\n");

            let lines = serve_all(requests, &addr, Some(&token));

            // 1: initialize, 2: tools/list; poi, in qualunque ordine fra le due chiamate,
            // notifications/progress, call result e still working.
            assert_eq!(lines.len(), 5, "{lines:?}");
            assert_eq!(lines[0]["result"]["serverInfo"]["name"], MCP_SERVER);
            assert!(lines[0]["result"]["instructions"].as_str().unwrap().contains("revisore"));
            let tools = lines[1]["result"]["tools"].as_array().unwrap();
            assert_eq!(tools.len(), 5);
            assert!(tools[0]["description"].as_str().unwrap().contains("Revisiona il codice Rust"));
            assert!(tools[0]["description"].as_str().unwrap().contains("al volo"));
            assert!(tools[0]["description"].as_str().unwrap().contains("deepseek/deepseek-flash"));
            assert_eq!(tools[0]["inputSchema"]["required"], json!(["task"]));
            assert_eq!(tools[0]["inputSchema"]["properties"]["engine"]["enum"][3], "opencode");
            let instructions = lines[0]["result"]["instructions"].as_str().unwrap();
            assert!(instructions.contains("al volo") && instructions.contains("deepseek/deepseek-flash"));

            let position = |id: u64| lines.iter().position(|l| l["id"] == id).unwrap();
            let note = lines.iter().position(|l| l["method"] == "notifications/progress").unwrap();
            assert_eq!(lines[note]["params"]["progressToken"], "pt-42");
            assert!(lines[note]["params"]["message"].as_str().unwrap().contains("Legge src/lib.rs"));

            let finished = &lines[position(3)];
            assert!(note < position(3), "l'avanzamento precede la risposta della sua chiamata");
            assert_eq!(text_of(finished), "Esito: finito");
            assert_eq!(finished["result"]["isError"], false);

            let waiting = &lines[position(4)];
            assert!(text_of(waiting).contains("ancora al lavoro"));
            assert_eq!(waiting["result"]["isError"], false);
        });

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn token_assente_o_revocato_viene_rifiutato_senza_avviare_spritzer() {
        let server = DelegateServer::start(Waker::default()).unwrap();
        let addr = server.addr().to_string();
        let call = json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "tools/call",
            "params": { "name": "delegate", "arguments": { "agent": "a", "task": "b" } }
        })
        .to_string();

        let r = &serve_all(call.clone(), &addr, None)[0];
        assert_eq!(r["result"]["isError"], true);
        assert!(text_of(r).contains("Token"));

        let r2 = &serve_all(call, &addr, Some("token-sconosciuto"))[0];
        assert_eq!(r2["result"]["isError"], true);
        assert!(text_of(r2).contains("non valido"));
    }

    #[test]
    fn due_chiamate_insieme_girano_in_parallelo_e_rispondono_in_ordine_libero() {
        let session = Session::start();
        session.send(&call(1, "a", json!("pa")));
        session.send(&call(2, "b", json!("pb")));
        // Entrambe al ponte prima di qualunque risposta: in fila la seconda non arriverebbe.
        let (mut a, mut b) = session.two_requests();

        done(&mut b, "fatta b");
        let first = session.reply();
        assert_eq!((first["id"].as_u64(), text_of(&first)), (Some(2), "fatta b"));
        done(&mut a, "fatta a");
        let second = session.reply();
        assert_eq!((second["id"].as_u64(), text_of(&second)), (Some(1), "fatta a"));
    }

    #[test]
    fn ping_e_tools_list_rispondono_durante_una_chiamata() {
        let session = Session::start();
        session.send(&call(1, "lenta", json!(1)));
        let (_, mut slow) = session.request();

        session.send(&json!({ "jsonrpc": "2.0", "id": 2, "method": "ping" }));
        assert_eq!(session.reply()["id"], 2);

        session.send(&json!({ "jsonrpc": "2.0", "id": 3, "method": "tools/list" }));
        let (describe, mut stream) = session.request();
        assert_eq!(describe["action"], "describe");
        writeln!(stream, "{}", json!({ "ok": true, "agents": [], "catalog": {} })).unwrap();
        let list = session.reply();
        assert_eq!(list["id"], 3);
        assert_eq!(list["result"]["tools"].as_array().unwrap().len(), delegation::TOOLS.len());

        done(&mut slow, "fine");
        assert_eq!(session.reply()["id"], 1);
    }

    #[test]
    fn progress_token_diversi_non_si_scambiano() {
        let session = Session::start();
        session.send(&call(1, "a", json!("pa")));
        session.send(&call(2, "b", json!(7)));
        let (mut a, mut b) = session.two_requests();

        for step in 1..=3 {
            for (stream, task, token) in [(&mut b, "b", json!(7)), (&mut a, "a", json!("pa"))] {
                progress(stream, step, task);
                let note = session.reply();
                assert_eq!(note["method"], "notifications/progress");
                assert_eq!(note["params"]["progressToken"], token);
                assert_eq!(note["params"]["message"], task);
                assert_eq!(note["params"]["progress"], step);
            }
        }
        done(&mut a, "a");
        assert_eq!(session.reply()["id"], 1);
        done(&mut b, "b");
        assert_eq!(session.reply()["id"], 2);
    }

    /// Scrive pochi byte per volta, cedendo il processore: senza il lucchetto tenuto per l'intera
    /// riga, chiamate contemporanee si mescolerebbero.
    struct Trickle(Vec<u8>);

    impl Write for Trickle {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            let n = buf.len().min(7);
            self.0.extend_from_slice(&buf[..n]);
            std::thread::yield_now();
            Ok(n)
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn le_righe_restano_json_validi_con_piu_chiamate_insieme() {
        const CALLS: u64 = 4;
        const STEPS: u64 = 25;
        let (addr, bridge) = fake_bridge();
        let requests = (1..=CALLS).map(|i| call(i, "x", json!(i)).to_string()).collect::<Vec<_>>().join("\n");
        let out = Arc::new(Mutex::new(Trickle(Vec::new())));
        let calls = serve_stdio(Cursor::new(requests), out.clone(), Some(&addr), Some("t"));
        let streams: Vec<TcpStream> = (0..CALLS).map(|_| bridge.recv_timeout(PATIENCE).unwrap().1).collect();
        std::thread::scope(|scope| {
            for mut stream in streams {
                scope.spawn(move || {
                    for step in 1..=STEPS {
                        progress(&mut stream, step, "Legge un file dal nome piuttosto lungo: è così");
                    }
                    done(&mut stream, "fine");
                });
            }
        });
        for c in calls {
            c.join().unwrap();
        }

        let lines = json_lines(out.lock().unwrap().0.clone());
        assert_eq!(lines.len() as u64, CALLS * (STEPS + 1));
        assert_eq!(lines.iter().filter(|l| l.get("result").is_some()).count() as u64, CALLS);
    }

    #[test]
    fn le_chiamate_di_un_batch_girano_insieme_e_la_risposta_e_un_solo_array() {
        let session = Session::start();
        session.send(&json!([call(1, "a", json!("pa")), { "jsonrpc": "2.0", "id": 2, "method": "ping" }, call(3, "b", json!("pb"))]));
        let (mut a, mut b) = session.two_requests();
        done(&mut b, "fatta b");
        done(&mut a, "fatta a");

        let replies = session.reply();
        let ids: Vec<u64> = replies.as_array().unwrap().iter().map(|r| r["id"].as_u64().unwrap()).collect();
        assert_eq!(ids, [1, 2, 3]);
        assert_eq!(text_of(&replies[0]), "fatta a");
        assert_eq!(text_of(&replies[2]), "fatta b");
    }

    #[test]
    fn la_chiusura_di_stdin_non_aspetta_la_chiamata_in_corso() {
        let mut session = Session::start();
        session.send(&call(1, "appesa", json!(1)));
        let (_, stream) = session.request();

        session.stdin = None;
        let calls = session.ended.recv_timeout(PATIENCE).expect("il ciclo aspetta la chiamata appesa");
        assert_eq!(calls.len(), 1);
        assert!(!calls[0].is_finished());

        // Chiuso il ponte, anche il thread rimasto finisce.
        drop(stream);
        for c in calls {
            c.join().unwrap();
        }
        assert_eq!(session.reply()["result"]["isError"], true);
    }

    /// Chiamata che scade senza `Started` e con l'app che non risponde al `StillWorking` (il
    /// mittente lasciato cadere fa scattare subito il ripiego): restituisce l'id passato all'app e
    /// il testo arrivato all'agente.
    fn expired_without_answer(name: &str, args: Value) -> (Option<String>, String) {
        let server = DelegateServer::start(Waker::default()).unwrap();
        server.upsert_slot(
            "t",
            SlotInfo {
                caller: Engine::Claude,
                cwd: PathBuf::new(),
                off: BTreeSet::new(),
                trust_file: None,
                book_file: None,
                catalog: Catalog::default(),
                wait_limit: Some(Duration::from_millis(50)),
            },
        );
        let addr = server.addr().to_string();
        let request = json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "tools/call",
            "params": { "name": name, "arguments": args }
        })
        .to_string();
        let client = std::thread::spawn(move || serve_all(request, &addr, Some("t")));

        let start = Instant::now();
        // Tiene vivo il canale della chiamata: se cadesse, il ponte vedrebbe la chat chiusa.
        let mut pending = Vec::new();
        let asked = 'bridge: loop {
            for cmd in server.drain() {
                match cmd {
                    BridgeCommand::Call { reply, .. } => pending.push(reply),
                    BridgeCommand::StillWorking { id, .. } => break 'bridge id,
                }
            }
            assert!(start.elapsed() < PATIENCE, "nessun StillWorking dal ponte");
            std::thread::sleep(Duration::from_millis(5));
        };
        let lines = client.join().unwrap();
        assert_eq!(lines[0]["result"]["isError"], false);
        (asked, text_of(&lines[0]).to_string())
    }

    #[test]
    fn il_ripiego_ancora_al_lavoro_usa_lid_della_chiamata() {
        let (asked, text) = expired_without_answer("delegate_result", json!({ "id": "d7" }));
        assert_eq!(asked.as_deref(), Some("d7"));
        assert!(text.contains("Delega d7: ancora al lavoro") && text.contains("id: \"d7\""), "{text}");
    }

    #[test]
    fn il_ripiego_ancora_al_lavoro_non_inventa_un_id_sconosciuto() {
        let (asked, text) = expired_without_answer("delegate", json!({ "task": "x" }));
        assert_eq!(asked, None);
        assert!(text.contains("ancora al lavoro") && text.contains("id ricevuto"), "{text}");
        assert!(!text.contains("d1"), "{text}");
    }

    #[test]
    fn se_il_ponte_si_scollega_il_waiter_diventa_chiuso() {
        let server = DelegateServer::start(Waker::default()).unwrap();
        server.upsert_slot(
            "t",
            SlotInfo {
                caller: Engine::Claude,
                cwd: PathBuf::new(),
                off: BTreeSet::new(),
                trust_file: None,
                book_file: None,
                catalog: Catalog::default(),
                wait_limit: Some(Duration::from_secs(30)),
            },
        );
        let addr = server.addr().to_string();
        let mut stream = TcpStream::connect(&addr).unwrap();
        writeln!(stream, "{}", json!({ "token": "t", "action": "call", "name": "delegate", "arguments": { "task": "x" } })).unwrap();
        stream.flush().unwrap();
        let start = Instant::now();
        let reply = loop {
            let mut found = None;
            for cmd in server.drain() {
                if let BridgeCommand::Call { reply, .. } = cmd {
                    found = Some(reply);
                }
            }
            if let Some(reply) = found {
                break reply;
            }
            assert!(start.elapsed() < PATIENCE, "nessuna chiamata al ponte");
            std::thread::sleep(Duration::from_millis(5));
        };
        drop(stream);
        let start = Instant::now();
        while !reply.is_closed() {
            assert!(start.elapsed() < PATIENCE, "il ponte non si è accorto della disconnessione");
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(reply.send(BridgeEvent::Done { text: "fatto".into(), is_error: false }).is_err());
    }

    #[test]
    fn la_notifica_di_annullamento_chiude_il_collegamento_della_chiamata() {
        let session = Session::start();
        session.send(&call(1, "lunga", json!(1)));
        let (_request, mut stream) = session.request();
        session.send(&json!({
            "jsonrpc": "2.0",
            "method": "notifications/cancelled",
            "params": { "requestId": 1 }
        }));
        let reply = session.reply();
        assert_eq!(reply["id"], 1);
        assert_eq!(reply["result"]["isError"], true);
        stream.set_read_timeout(Some(PATIENCE)).unwrap();
        let mut buf = [0u8; 1];
        match stream.read(&mut buf) {
            Ok(0) | Err(_) => {}
            Ok(n) => panic!("il collegamento al ponte doveva chiudersi, letti {n} byte"),
        }
    }
}
