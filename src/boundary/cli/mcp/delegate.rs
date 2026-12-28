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
//!   da passare a `delegate_result`.

use crate::boundary::system::project_agents;
use crate::control::input::{Wake, Waker};
use crate::entity::chat::Engine;
use crate::entity::chat::delegation::{self, AgentBrief, ENV_ADDR, ENV_TOKEN, MCP_SERVER};
use crate::entity::chat::options::Catalog;
use serde_json::{Value, json};
use std::collections::{BTreeSet, HashMap};
use std::io::{BufRead, BufReader, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const DEFAULT_PROTOCOL: &str = "2025-06-18";

// ---------- lato agente: `spritzer mcp --delegate` su stdio ----------

pub fn run_stdio() {
    let addr = std::env::var(ENV_ADDR).ok().filter(|s| !s.trim().is_empty());
    let token = std::env::var(ENV_TOKEN).ok().filter(|s| !s.trim().is_empty());
    let stdin = std::io::stdin();
    let stdout = std::io::stdout();
    serve_stdio(stdin.lock(), stdout.lock(), addr.as_deref(), token.as_deref());
}

/// Ciclo JSON-RPC 2.0 su `input` / `out`, separato dalle variabili d'ambiente per i test.
pub fn serve_stdio(input: impl BufRead, mut out: impl Write, addr: Option<&str>, token: Option<&str>) {
    for line in input.lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        let reply = match serde_json::from_str::<Value>(&line) {
            Ok(Value::Array(batch)) => {
                let mut replies = Vec::new();
                for m in &batch {
                    if let Some(r) = handle_rpc(m, addr, token, &mut out) {
                        replies.push(r);
                    }
                }
                (!replies.is_empty()).then_some(Value::Array(replies))
            }
            Ok(msg) => handle_rpc(&msg, addr, token, &mut out),
            Err(e) => Some(json!({
                "jsonrpc": "2.0",
                "id": null,
                "error": { "code": -32700, "message": format!("JSON non valido: {e}") }
            })),
        };
        if let Some(r) = reply {
            if writeln!(out, "{r}").and_then(|()| out.flush()).is_err() {
                break;
            }
        }
    }
}

fn handle_rpc(msg: &Value, addr: Option<&str>, token: Option<&str>, out: &mut impl Write) -> Option<Value> {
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
            call_remote(addr, token, name, &args, progress_token.as_ref(), out)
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

fn call_remote(
    addr: Option<&str>,
    token: Option<&str>,
    name: &str,
    args: &Value,
    progress_token: Option<&Value>,
    mcp_out: &mut impl Write,
) -> Value {
    let Some(token) = token.filter(|t| !t.trim().is_empty()) else {
        return tool_reply("Token della conversazione mancante: lo strumento di delega è riservato alle chat di Spritzer.", true);
    };
    let mut stream = match connect_bridge(addr, Duration::from_secs(3)) {
        Ok(s) => s,
        Err(e) => return tool_reply(e, true),
    };
    // Più lungo del limite di attesa più ampio (180 s di Codex), così la risposta «ancora al lavoro»
    // arriva sempre prima della scadenza del socket.
    let _ = stream.set_read_timeout(Some(Duration::from_secs(360)));
    let req = json!({ "token": token, "action": "call", "name": name, "arguments": args });
    if writeln!(stream, "{req}").and_then(|()| stream.flush()).is_err() {
        return tool_reply("Connessione con la conversazione di Spritzer interrotta.", true);
    }
    let reader = BufReader::new(stream);
    for line in reader.lines() {
        let Ok(line) = line else { break };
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
                    let _ = writeln!(mcp_out, "{note}");
                    let _ = mcp_out.flush();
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

/// Richiesta consegnata dal ponte TCP al thread principale (`Wake::Delegate`).
pub enum BridgeCommand {
    Call {
        token: String,
        name: String,
        args: Value,
        reply: Sender<BridgeEvent>,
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
            let (ev_tx, ev_rx) = channel();
            if shared
                .tx
                .send(BridgeCommand::Call { token: token.to_string(), name: name.clone(), args, reply: ev_tx })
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

            let limit = slot.wait_limit.unwrap_or_else(|| delegation::wait_limit(slot.caller));
            let deadline = Instant::now() + limit;
            let mut run_id: Option<String> = None;
            let mut step = 0u64;

            loop {
                let remaining = deadline.saturating_duration_since(Instant::now());
                match ev_rx.recv_timeout(remaining) {
                    Ok(BridgeEvent::Started { id }) => run_id = Some(id),
                    Ok(BridgeEvent::Progress(message)) => {
                        step += 1;
                        let frame = json!({ "kind": "progress", "step": step, "message": message });
                        if writeln!(stream, "{frame}").and_then(|()| stream.flush()).is_err() {
                            return;
                        }
                    }
                    Ok(BridgeEvent::Done { text, is_error }) => {
                        let _ = writeln!(stream, "{}", json!({ "kind": "done", "text": text, "isError": is_error }));
                        let _ = stream.flush();
                        return;
                    }
                    Err(RecvTimeoutError::Timeout) => {
                        let (snap_tx, snap_rx) = channel();
                        let _ = shared.tx.send(BridgeCommand::StillWorking {
                            token: token.to_string(),
                            id: run_id.clone(),
                            reply: snap_tx,
                        });
                        shared.waker.wake(Wake::Delegate);
                        let (text, is_error) = snap_rx.recv_timeout(Duration::from_secs(3)).unwrap_or_else(|_| {
                            let id = run_id.as_deref().unwrap_or("d1");
                            (
                                format!(
                                    "Delega {id}: ancora al lavoro. Chiama `delegate_result` con `id: \"{id}\"` per continuare ad attendere."
                                ),
                                false,
                            )
                        });
                        let _ = writeln!(stream, "{}", json!({ "kind": "done", "text": text, "isError": is_error }));
                        let _ = stream.flush();
                        return;
                    }
                    Err(RecvTimeoutError::Disconnected) => {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::boundary::system::{project_agents as disk, trust};
    use crate::entity::chat::{AgentOptions, ModelOption};
    use crate::entity::chat::project_agents::ProjectAgent;
    use std::io::Cursor;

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

            let mut out = Vec::new();
            serve_stdio(Cursor::new(requests), &mut out, Some(&addr), Some(&token));
            let lines: Vec<Value> = String::from_utf8(out)
                .unwrap()
                .lines()
                .map(|l| serde_json::from_str(l).unwrap())
                .collect();

            // 1: initialize, 2: tools/list, 3: notifications/progress, 4: call result, 5: still working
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

            assert_eq!(lines[2]["method"], "notifications/progress");
            assert_eq!(lines[2]["params"]["progressToken"], "pt-42");
            assert!(lines[2]["params"]["message"].as_str().unwrap().contains("Legge src/lib.rs"));

            assert_eq!(lines[3]["id"], 3);
            assert_eq!(lines[3]["result"]["content"][0]["text"], "Esito: finito");
            assert_eq!(lines[3]["result"]["isError"], false);

            assert_eq!(lines[4]["id"], 4);
            assert!(lines[4]["result"]["content"][0]["text"].as_str().unwrap().contains("ancora al lavoro"));
            assert_eq!(lines[4]["result"]["isError"], false);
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

        let mut out = Vec::new();
        serve_stdio(Cursor::new(&call), &mut out, Some(&addr), None);
        let r: Value = serde_json::from_slice(&out).unwrap();
        assert_eq!(r["result"]["isError"], true);
        assert!(r["result"]["content"][0]["text"].as_str().unwrap().contains("Token"));

        let mut out2 = Vec::new();
        serve_stdio(Cursor::new(&call), &mut out2, Some(&addr), Some("token-sconosciuto"));
        let r2: Value = serde_json::from_slice(&out2).unwrap();
        assert_eq!(r2["result"]["isError"], true);
        assert!(r2["result"]["content"][0]["text"].as_str().unwrap().contains("non valido"));
    }
}
