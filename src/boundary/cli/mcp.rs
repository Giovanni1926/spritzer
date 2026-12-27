//! Server MCP di spritzer: permette a un agente (Claude Code, Codex…) di comandare il browser di
//! debug come farebbe una persona, per aprire, leggere e provare le interfacce web locali e per
//! leggere/risolvere le note dell'utente.
//!
//! Due metà nello stesso eseguibile:
//! - `spritzer.exe mcp`: server MCP su stdio (JSON-RPC 2.0, un messaggio per riga), il modo
//!   standard con cui gli agenti avviano un server MCP. Non tocca il browser: inoltra ogni
//!   chiamata all'app aperta.
//! - [`serve`], dentro l'app: ascolta su 127.0.0.1 (porta casuale) e scrive porta e token in
//!   `%LOCALAPPDATA%\spritzer\mcp.json`. Ogni connessione porta una sola chiamata
//!   (`{token, name, arguments}` → `{content, isError}`), eseguita da `browser::automation`.
//!
//! Se spritzer non è aperto, `spritzer.exe mcp` lo avvia e riprova per qualche secondo.
//! `spritzer.exe mcp install` registra il server per Claude Code e Codex.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::entity::chat::delegation::FLAG_DELEGATE;
use crate::entity::term::commands::{CommandLog, CommandRecord};

pub mod delegate;

pub const SUBCOMMAND: &str = "mcp";

const DEFAULT_PROTOCOL: &str = "2025-06-18";
/// Righe dell'output restituite da `terminal_tail` senza `righe`.
const DEFAULT_TAIL_ROWS: u64 = 80;
/// Tetto per `terminal_tail` (una richiesta non deve leggere un output intero).
const MAX_TAIL_ROWS: u64 = 2000;

const INSTRUCTIONS: &str = "Questo server comanda il browser di debug di spritzer (WebView2, motore di Edge) \
nella finestra dell'utente. Serve per aprire, ispezionare e provare interfacce web locali (server di \
sviluppo su localhost) e per leggere e risolvere le note che l'utente ha scritto sulla pagina. \
Usalo: dopo aver cambiato un'interfaccia web, per verificare il risultato (browser_open, browser_snapshot, \
browser_click, browser_type, browser_screenshot, browser_console); quando l'utente parla del browser, \
della pagina o delle sue note (browser_notes). Dopo aver sistemato una nota chiama browser_resolve_note \
con il suo id e una frase che spiega la soluzione: la nota sparisce dalla pagina e l'utente legge la spiegazione. \
Gli elementi si indicano con un riferimento [eN] dell'ultima browser_snapshot, un selettore CSS o il testo visibile. \
Per i terminali di spritzer usa terminal_tail(pane, righe) per leggere le ultime righe dell'output dell'ultimo \
comando finito in un pane: i comandi terminati fra due prompt (pane, comando, uscita, numero di righe) sono \
già elencati nel contesto dei prompt mandati dal pane.";

// ---------- lato agente: `spritzer.exe mcp` ----------

pub fn run(args: &[String]) {
    if args.iter().any(|a| a == FLAG_DELEGATE) {
        delegate::run_stdio();
        return;
    }
    if args.first().map(String::as_str) == Some("install") {
        install();
        return;
    }
    let stdin = std::io::stdin();
    let mut out = std::io::stdout();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        let reply = match serde_json::from_str::<Value>(&line) {
            Ok(Value::Array(batch)) => {
                let replies: Vec<Value> = batch.iter().filter_map(|m| handle(m, &forward)).collect();
                if replies.is_empty() { None } else { Some(Value::Array(replies)) }
            }
            Ok(msg) => handle(&msg, &forward),
            Err(e) => Some(json!({ "jsonrpc": "2.0", "id": null, "error": { "code": -32700, "message": format!("JSON non valido: {e}") } })),
        };
        if let Some(r) = reply {
            let _ = writeln!(out, "{r}");
            let _ = out.flush();
        }
    }
}

/// Gestione pura di un messaggio JSON-RPC (senza inoltro): per i test.
#[cfg_attr(not(test), allow(dead_code))]
pub fn handle_message(msg: &Value) -> Option<Value> {
    handle(msg, &|_, _| json!({ "content": [{ "type": "text", "text": "non disponibile nei test" }], "isError": true }))
}

fn handle(msg: &Value, call: &dyn Fn(&str, &Value) -> Value) -> Option<Value> {
    let method = msg.get("method").and_then(Value::as_str).unwrap_or_default();
    let id = msg.get("id").cloned();
    // Notifiche (senza id) e risposte del client: nessuna risposta.
    let id = id?;
    if method.starts_with("notifications/") {
        return None;
    }
    let result = match method {
        "initialize" => {
            let version = msg.pointer("/params/protocolVersion").and_then(Value::as_str).unwrap_or(DEFAULT_PROTOCOL);
            json!({
                "protocolVersion": version,
                "capabilities": { "tools": {} },
                "serverInfo": { "name": "spritzer", "version": env!("CARGO_PKG_VERSION") },
                "instructions": INSTRUCTIONS,
            })
        }
        "ping" => json!({}),
        "tools/list" => json!({ "tools": tools() }),
        "tools/call" => {
            let name = msg.pointer("/params/name").and_then(Value::as_str).unwrap_or_default();
            let args = msg.pointer("/params/arguments").cloned().unwrap_or_else(|| json!({}));
            call(name, &args)
        }
        _ => {
            return Some(json!({
                "jsonrpc": "2.0", "id": id,
                "error": { "code": -32601, "message": format!("metodo sconosciuto: {method}") }
            }));
        }
    };
    Some(json!({ "jsonrpc": "2.0", "id": id, "result": result }))
}

fn tool_error(msg: impl Into<String>) -> Value {
    json!({ "content": [{ "type": "text", "text": msg.into() }], "isError": true })
}

fn endpoint_path() -> PathBuf {
    let base = std::env::var("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(|_| std::env::temp_dir());
    base.join("spritzer").join("mcp.json")
}

/// Una chiamata all'app aperta; `None` se non risponde.
fn try_forward(name: &str, args: &Value) -> Option<Value> {
    // Gli strumenti più lenti (navigazione, attese) restano sotto i 90 s.
    request_local(name, args, Duration::from_secs(2), Duration::from_secs(120))
}

/// Chiamata rapida all'app aperta, senza avviarla e senza aspettare a lungo: per gli hook, che
/// devono restare veloci e silenziosi. `None` se l'app non risponde.
pub(crate) fn query_local(name: &str, args: &Value, wait: Duration) -> Option<Value> {
    request_local(name, args, wait, wait)
}

fn request_local(name: &str, args: &Value, connect_wait: Duration, read_wait: Duration) -> Option<Value> {
    let ep: Value = serde_json::from_str(&std::fs::read_to_string(endpoint_path()).ok()?).ok()?;
    let port = ep.get("port")?.as_u64()? as u16;
    let token = ep.get("token")?.as_str()?.to_string();
    let addr = std::net::SocketAddr::from(([127, 0, 0, 1], port));
    let mut stream = TcpStream::connect_timeout(&addr, connect_wait).ok()?;
    let req = json!({ "token": token, "name": name, "arguments": args });
    writeln!(stream, "{req}").ok()?;
    stream.flush().ok()?;
    let _ = stream.set_read_timeout(Some(read_wait));
    let mut line = String::new();
    BufReader::new(stream).read_line(&mut line).ok()?;
    serde_json::from_str(&line).ok()
}

fn forward(name: &str, args: &Value) -> Value {
    if let Some(r) = try_forward(name, args) {
        return r;
    }
    // spritzer non è aperto (o il file è vecchio): lo avvia e riprova.
    if let Ok(exe) = std::env::current_exe() {
        // Staccato dalla console del client MCP: chiusa quella, spritzer resta aperto.
        let _ = crate::boundary::platform::os::detached(&mut std::process::Command::new(exe))
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn();
    }
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(15) {
        std::thread::sleep(Duration::from_millis(500));
        if let Some(r) = try_forward(name, args) {
            return r;
        }
    }
    tool_error("spritzer non risponde: non è aperto o non è stato possibile avviarlo. Apri spritzer e riprova.")
}

fn install() {
    let Ok(exe) = std::env::current_exe() else {
        eprintln!("impossibile trovare il percorso di spritzer.exe");
        return;
    };
    let exe = exe.to_string_lossy().to_string();
    let manual = format!("claude mcp add --scope user spritzer -- \"{exe}\" mcp");
    let ok = std::process::Command::new("cmd")
        .args(["/c", "claude", "mcp", "add", "--scope", "user", "spritzer", "--", &exe, "mcp"])
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    if ok {
        println!("Claude Code: server MCP «spritzer» registrato (scope utente).");
    } else {
        println!("Claude Code: registrazione non riuscita (claude non trovato o server già presente). Comando da eseguire a mano:\n  {manual}");
    }

    let home = std::env::var("USERPROFILE").map(PathBuf::from).unwrap_or_default();
    let codex = home.join(".codex").join("config.toml");
    let current = std::fs::read_to_string(&codex).unwrap_or_default();
    if current.contains("[mcp_servers.spritzer]") {
        println!("Codex: «spritzer» è già in {}", codex.display());
    } else {
        let exe_toml = toml::Value::String(exe.clone()).to_string();
        let block = format!("\n[mcp_servers.spritzer]\ncommand = {exe_toml}\nargs = [\"mcp\"]\n");
        let _ = std::fs::create_dir_all(codex.parent().unwrap_or(&home));
        let mut text = current;
        text.push_str(&block);
        match std::fs::write(&codex, text) {
            Ok(()) => println!("Codex: aggiunto [mcp_servers.spritzer] in {}", codex.display()),
            Err(e) => println!("Codex: impossibile scrivere {}: {e}", codex.display()),
        }
    }

    // opencode: ~/.config/opencode/opencode.json (mcp.<nome>.command, args in un array).
    let oc_dir = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).unwrap_or_else(|| home.join(".config")).join("opencode");
    update_json(&oc_dir.join("opencode.json"), "opencode", &exe, |obj| {
        let mcp = obj.entry("mcp".to_string()).or_insert_with(|| json!({}));
        if let Some(m) = mcp.as_object_mut() {
            m.insert("spritzer".into(), json!({ "type": "local", "command": [exe, "mcp"], "enabled": true }));
        }
    });
    // GitHub Copilot CLI: ~/.copilot/mcp-config.json (COPILOT_HOME o ~/.copilot).
    let cp_dir = crate::boundary::system::usage::copilot_home().unwrap_or_else(|| home.join(".copilot"));
    update_json(&cp_dir.join("mcp-config.json"), "GitHub Copilot", &exe, |obj| {
        let servers = obj.entry("mcpServers".to_string()).or_insert_with(|| json!({}));
        if let Some(m) = servers.as_object_mut() {
            m.insert("spritzer".into(), json!({ "command": exe, "args": ["mcp"] }));
        }
    });
}

/// Aggiunge o aggiorna il server MCP «spritzer» in un file JSON di configurazione.
fn update_json(path: &std::path::Path, tool: &str, exe: &str, apply: impl FnOnce(&mut serde_json::Map<String, serde_json::Value>)) {
    let current = std::fs::read_to_string(path).ok();
    let mut root: serde_json::Value = match current.as_deref() {
        Some(t) if !t.trim().is_empty() => match serde_json::from_str(t) {
            Ok(v) => v,
            Err(e) => {
                println!("{tool}: {} non è JSON valido ({e}): aggiungi a mano il server MCP «spritzer» con comando \"{}\" e argomento \"mcp\"", path.display(), exe);
                return;
            }
        },
        _ => json!({}),
    };
    let Some(obj) = root.as_object_mut() else {
        println!("{tool}: {} non è un oggetto JSON: aggiungi a mano il server MCP «spritzer»", path.display());
        return;
    };
    apply(obj);
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let mut text = serde_json::to_string_pretty(&root).unwrap_or_default();
    text.push('\n');
    match std::fs::write(path, text) {
        Ok(()) => println!("{tool}: server MCP «spritzer» registrato in {}", path.display()),
        Err(e) => println!("{tool}: impossibile scrivere {}: {e}", path.display()),
    }
}

// ---------- lato app: ponte locale ----------

/// Avvia il ponte locale per `spritzer.exe mcp`. Da chiamare una volta all'avvio dell'app.
pub fn serve() {
    let Ok(listener) = TcpListener::bind(("127.0.0.1", 0)) else { return };
    let Ok(addr) = listener.local_addr() else { return };
    let token = random_token();
    let path = endpoint_path();
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let body = json!({ "port": addr.port(), "token": token, "pid": std::process::id() }).to_string();
    // Scrittura atomica: file temporaneo e poi rinomina.
    let tmp = path.with_extension("json.tmp");
    if std::fs::write(&tmp, body).is_err() || std::fs::rename(&tmp, &path).is_err() {
        return;
    }
    let _ = std::thread::Builder::new().name("spritzer-mcp".into()).spawn(move || {
        for stream in listener.incoming().flatten() {
            let token = token.clone();
            let _ = std::thread::Builder::new().name("spritzer-mcp-call".into()).spawn(move || serve_one(stream, &token));
        }
    });
}

fn serve_one(stream: TcpStream, token: &str) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
    let mut reader = BufReader::new(match stream.try_clone() {
        Ok(s) => s,
        Err(_) => return,
    });
    let mut line = String::new();
    if reader.read_line(&mut line).is_err() {
        return;
    }
    let reply = match serde_json::from_str::<Value>(&line) {
        Ok(req) if req.get("token").and_then(Value::as_str) == Some(token) => {
            let name = req.get("name").and_then(Value::as_str).unwrap_or_default().to_string();
            let args = req.get("arguments").cloned().unwrap_or_else(|| json!({}));
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| call(&name, &args)))
                .unwrap_or_else(|_| tool_error(format!("errore interno nello strumento {name}")))
        }
        Ok(_) => tool_error("token non valido"),
        Err(e) => tool_error(format!("richiesta non valida: {e}")),
    };
    let mut stream = stream;
    let _ = writeln!(stream, "{reply}");
    let _ = stream.flush();
}

fn random_token() -> String {
    use std::hash::{BuildHasher, Hasher};
    let mut out = String::new();
    for i in 0..4u64 {
        let mut h = std::collections::hash_map::RandomState::new().build_hasher();
        h.write_u64(i);
        h.write_u128(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0));
        h.write_u32(std::process::id());
        out.push_str(&format!("{:016x}", h.finish()));
    }
    out
}

/// Esegue uno strumento nell'app e prepara il risultato MCP.
fn call(name: &str, args: &Value) -> Value {
    use crate::boundary::platform::browser::automation as a;
    let r = match name {
        "browser_open" => a::open_url(args),
        "browser_back" => a::back(),
        "browser_reload" => a::reload(),
        "browser_snapshot" => a::snapshot(args),
        "browser_click" => a::click(args),
        "browser_type" => a::type_text(args),
        "browser_press_key" => a::press_key(args),
        "browser_screenshot" => a::screenshot(args),
        "browser_eval" => a::evaluate(args),
        "browser_wait_for" => a::wait_for(args),
        "browser_console" => a::console(args),
        "browser_notes" => a::notes(args),
        "browser_resolve_note" => a::resolve(args),
        // Chiamata interna del hook `UserPromptSubmit` (non è fra gli strumenti MCP esposti).
        "terminal_commands" => terminal_commands(args),
        "terminal_tail" => terminal_tail(args),
        other => Err(format!("strumento sconosciuto: {other}")),
    };
    match r {
        Ok(content) => json!({ "content": content, "isError": false }),
        Err(e) => tool_error(e),
    }
}

// ---------- comandi dei pane per hook e `terminal_tail` ----------

/// Stato condiviso fra il thread UI (che pubblica i comandi dei pane) e il ponte locale.
/// I comandi sono divisi per workspace; ogni pane è legato al workspace che lo contiene.
#[derive(Default)]
struct TerminalState {
    pane_workspace: HashMap<u32, String>,
    logs: HashMap<String, CommandLog>,
}

fn terminal_state() -> &'static Mutex<TerminalState> {
    static STATE: OnceLock<Mutex<TerminalState>> = OnceLock::new();
    STATE.get_or_init(|| Mutex::new(TerminalState::default()))
}

fn lock_terminal() -> std::sync::MutexGuard<'static, TerminalState> {
    terminal_state().lock().unwrap_or_else(|e| e.into_inner())
}

/// Lega un pane al suo workspace (chiave stabile, es. il percorso della cartella o l'id della
/// tab): le richieste arrivano con il pane agente e così si leggono solo i terminali del suo
/// workspace. Da chiamare alla creazione del pane; `terminal_unbind_pane` alla chiusura.
pub fn terminal_bind_pane(pane: u32, workspace: &str) {
    lock_terminal().pane_workspace.insert(pane, workspace.to_string());
}

/// Toglie il legame del pane chiuso.
pub fn terminal_unbind_pane(pane: u32) {
    lock_terminal().pane_workspace.remove(&pane);
}

/// Pubblica un comando terminato in un pane (dall'integrazione OSC 133 dei terminali).
pub fn terminal_command_finished(pane: u32, command: &str, exit: Option<i32>, output: Vec<String>) {
    let mut st = lock_terminal();
    let ws = st.pane_workspace.get(&pane).cloned().unwrap_or_default();
    st.logs.entry(ws).or_default().record(CommandRecord { pane, command: command.to_string(), exit, output });
}

/// Riepiloghi dei comandi finiti nel workspace del pane agente dall'ultimo prompt di quel pane.
fn terminal_commands(args: &Value) -> Result<Vec<Value>, String> {
    let agent = args.get("pane").and_then(Value::as_u64).unwrap_or(0) as u32;
    let summaries = {
        let mut st = lock_terminal();
        let ws = st.pane_workspace.get(&agent).cloned().unwrap_or_default();
        st.logs.entry(ws).or_default().since_last_turn(agent)
    };
    let text = serde_json::to_string(&summaries).map_err(|e| e.to_string())?;
    Ok(vec![json!({ "type": "text", "text": text })])
}

/// Parametri di `terminal_tail(pane, righe)`.
fn tail_params(args: &Value) -> Result<(u32, usize), String> {
    let pane = args
        .get("pane")
        .and_then(|v| v.as_u64().or_else(|| v.as_str().and_then(|s| s.trim().parse().ok())))
        .ok_or_else(|| "terminale_tail: manca il numero del pane".to_string())? as u32;
    let rows = args.get("righe").and_then(Value::as_u64).unwrap_or(DEFAULT_TAIL_ROWS).clamp(1, MAX_TAIL_ROWS);
    Ok((pane, rows as usize))
}

fn terminal_tail(args: &Value) -> Result<Vec<Value>, String> {
    let (pane, rows) = tail_params(args)?;
    let lines = {
        let st = lock_terminal();
        let ws = st.pane_workspace.get(&pane).cloned().unwrap_or_default();
        st.logs.get(&ws).and_then(|log| log.tail(pane, rows))
    };
    let Some(lines) = lines else {
        return Err(format!("nessun comando finito registrato nel pane {pane}"));
    };
    Ok(vec![json!({ "type": "text", "text": lines.join("\n") })])
}

const TARGET_HELP: &str = "Elemento: riferimento [eN] dell'ultima browser_snapshot (es. \"e3\"), un selettore CSS (es. \"#login button[type=submit]\") o il testo visibile (es. \"Salva\").";

fn tool(name: &str, description: &str, properties: Value, required: &[&str]) -> Value {
    json!({
        "name": name,
        "description": description,
        "inputSchema": { "type": "object", "properties": properties, "required": required },
    })
}

fn tools() -> Value {
    json!([
        tool("browser_open",
            "Apre un URL nel browser di debug di spritzer (la finestra si mostra all'utente) e aspetta il caricamento; restituisce l'istantanea della pagina. Usalo per vedere un'interfaccia web locale, ad esempio il server di sviluppo dopo una modifica. Senza schema, localhost e IP locali usano http://.",
            json!({ "url": { "type": "string", "description": "Indirizzo, es. http://localhost:5173/ o localhost:3000/login" } }),
            &["url"]),
        tool("browser_back",
            "Torna alla pagina precedente nella cronologia e restituisce la nuova istantanea.",
            json!({}), &[]),
        tool("browser_reload",
            "Ricarica la pagina corrente (ad esempio dopo aver cambiato il codice, se il server non ricarica da solo) e restituisce l'istantanea.",
            json!({}), &[]),
        tool("browser_snapshot",
            "Legge la pagina aperta: titoli ed elementi interattivi visibili con una descrizione leggibile (ruolo, nome, stato) e un riferimento [eN] da usare con browser_click e browser_type. Usalo prima di interagire e per verificare cosa mostra la pagina. I riferimenti valgono fino all'istantanea successiva.",
            json!({ "text": { "type": "boolean", "description": "Aggiunge anche il testo visibile della pagina (fino a 6000 caratteri).", "default": false } }),
            &[]),
        tool("browser_click",
            "Clicca un elemento con un vero click del mouse (DevTools Protocol), dopo averlo portato in vista; restituisce cosa è stato cliccato e la nuova istantanea.",
            json!({
                "target": { "type": "string", "description": TARGET_HELP },
                "double": { "type": "boolean", "description": "Doppio click.", "default": false },
                "button": { "type": "string", "enum": ["left", "right", "middle"], "default": "left" }
            }),
            &["target"]),
        tool("browser_type",
            "Scrive del testo in un campo (input, textarea, contenteditable) come da tastiera. Senza target scrive nell'elemento che ha il focus.",
            json!({
                "target": { "type": "string", "description": TARGET_HELP },
                "text": { "type": "string", "description": "Testo da scrivere." },
                "clear": { "type": "boolean", "description": "Svuota prima il campo.", "default": true },
                "submit": { "type": "boolean", "description": "Preme Invio dopo aver scritto (invia il modulo).", "default": false }
            }),
            &["text"]),
        tool("browser_press_key",
            "Preme un tasto o una combinazione nella pagina, es. \"Enter\", \"Escape\", \"Tab\", \"ArrowDown\", \"F5\", \"Control+A\", \"Shift+Tab\".",
            json!({ "key": { "type": "string", "description": "Tasto, con modificatori separati da +." } }),
            &["key"]),
        tool("browser_screenshot",
            "Fotografa la pagina (parte visibile, pagina intera o un solo elemento) e restituisce l'immagine PNG. Usalo per controllare l'aspetto: layout, colori, allineamenti, testo tagliato.",
            json!({
                "target": { "type": "string", "description": format!("Facoltativo. {TARGET_HELP}") },
                "full_page": { "type": "boolean", "description": "Tutta la pagina, non solo la parte visibile.", "default": false }
            }),
            &[]),
        tool("browser_eval",
            "Esegue un'espressione JavaScript nella pagina e restituisce il valore (le Promise vengono attese). Utile per leggere stato, stili calcolati o dati che l'istantanea non mostra.",
            json!({ "expression": { "type": "string", "description": "Espressione JavaScript, es. document.querySelectorAll('li').length" } }),
            &["expression"]),
        tool("browser_wait_for",
            "Aspetta che compaia un testo e/o un elemento (selettore CSS) visibile, ad esempio dopo un click che carica dati. Senza testo né selettore aspetta solo il tempo indicato.",
            json!({
                "text": { "type": "string", "description": "Testo che deve comparire nella pagina." },
                "selector": { "type": "string", "description": "Selettore CSS di un elemento che deve essere visibile." },
                "timeout_ms": { "type": "integer", "description": "Tempo massimo in millisecondi (100–60000).", "default": 10000 }
            }),
            &[]),
        tool("browser_console",
            "Errori e avvisi della console JavaScript e richieste di rete fallite (HTTP ≥ 400) catturati nella pagina. Controllalo dopo ogni modifica o interazione per accorgerti di errori invisibili.",
            json!({ "clear": { "type": "boolean", "description": "Svuota l'elenco dopo averlo letto.", "default": false } }),
            &[]),
        tool("browser_notes",
            "Note che l'utente ha scritto sulla pagina con lo strumento di annotazione: per ognuna id, elemento descritto, posizione nella pagina, selettore e cosa va cambiato. Usalo quando l'utente parla delle sue note o ti chiede di sistemare la pagina.",
            json!({ "include_resolved": { "type": "boolean", "description": "Include anche le note già risolte, con la soluzione.", "default": false } }),
            &[]),
        tool("browser_resolve_note",
            "Segna una nota come risolta dopo averla sistemata: la nota sparisce dalla pagina e l'utente vede la tua spiegazione. Verifica prima il risultato (browser_reload/browser_snapshot/browser_screenshot).",
            json!({
                "id": { "type": "string", "description": "Id della nota (da browser_notes o dal testo delle note)." },
                "solution": { "type": "string", "description": "Una o due frasi per l'utente: cosa hai cambiato e dove (file)." }
            }),
            &["id", "solution"]),
        tool("terminal_tail",
            "Restituisce le ultime righe dell'output dell'ultimo comando finito in un terminale di spritzer. Usalo quando il contesto del prompt cita un comando finito (pane, comando, uscita, numero di righe) e ti serve il contenuto per capire cosa è successo. I comandi finiti fra due prompt sono già riassunti nel contesto del prompt, senza contenuto.",
            json!({
                "pane": { "type": "integer", "description": "Numero del pane del terminale (quello indicato nel contesto)." },
                "righe": { "type": "integer", "description": "Quante righe finali dell'output leggere (1–2000).", "default": DEFAULT_TAIL_ROWS, "minimum": 1, "maximum": MAX_TAIL_ROWS }
            }),
            &["pane"]),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tools_have_unique_names_and_object_schemas() {
        let list = tools();
        let arr = list.as_array().unwrap();
        let mut names: Vec<&str> = arr.iter().map(|t| t["name"].as_str().unwrap()).collect();
        let n = names.len();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), n);
        for t in arr {
            assert_eq!(t["inputSchema"]["type"], "object", "{}", t["name"]);
            assert!(t["inputSchema"]["properties"].is_object());
            assert!(t["description"].as_str().unwrap().len() > 30);
        }
    }

    #[test]
    fn jsonrpc_initialize_list_and_errors() {
        let r = handle_message(&json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": { "protocolVersion": "2025-03-26" } })).unwrap();
        assert_eq!(r["result"]["protocolVersion"], "2025-03-26");
        assert_eq!(r["result"]["serverInfo"]["name"], "spritzer");
        assert!(r["result"]["capabilities"]["tools"].is_object());
        let r = handle_message(&json!({ "jsonrpc": "2.0", "id": 2, "method": "initialize", "params": {} })).unwrap();
        assert_eq!(r["result"]["protocolVersion"], DEFAULT_PROTOCOL);
        assert!(handle_message(&json!({ "jsonrpc": "2.0", "method": "notifications/initialized" })).is_none());
        let r = handle_message(&json!({ "jsonrpc": "2.0", "id": 3, "method": "tools/list" })).unwrap();
        assert!(r["result"]["tools"].as_array().unwrap().len() >= 13);
        let r = handle_message(&json!({ "jsonrpc": "2.0", "id": "x", "method": "boh" })).unwrap();
        assert_eq!(r["error"]["code"], -32601);
        assert_eq!(r["id"], "x");
        let r = handle_message(&json!({ "jsonrpc": "2.0", "id": 4, "method": "ping" })).unwrap();
        assert!(r["result"].is_object());
    }

    /// Flusso completo: OSC 133 del terminale -> comando finito pubblicato all'app -> riepilogo
    /// letto dall'hook (`terminal_commands`) e righe chieste dall'agente (`terminal_tail`).
    #[test]
    fn osc133_command_flows_to_mcp_summary_and_tail() {
        use crate::entity::term::commands::CommandSummary;
        use crate::entity::term::pane::VtPane;

        let shell = 9101u32;
        let agent = 9102u32;
        let other = 9103u32;
        terminal_bind_pane(shell, "test-ws-osc133");
        terminal_bind_pane(agent, "test-ws-osc133");
        terminal_bind_pane(other, "test-ws-osc133-alt");

        let mut vt = VtPane::new(40, 8, 100).unwrap();
        let fed = vt.feed(
            b"\x1b]133;A\x07PS C:\\x> \x1b]133;B\x07cargo test sql::\r\n\x1b]133;C\x07running 0 tests\r\nerror: test failed\r\n\x1b]133;D;101\x07",
        );
        assert_eq!(fed.finished_commands.len(), 1);
        for cmd in &fed.finished_commands {
            terminal_command_finished(shell, &cmd.command, cmd.exit_code, cmd.output.clone());
        }

        // L'hook chiede i comandi dall'ultimo turno del pane agente del workspace.
        let reply = call("terminal_commands", &json!({ "pane": agent }));
        let text = reply["content"][0]["text"].as_str().unwrap();
        let summaries: Vec<CommandSummary> = serde_json::from_str(text).unwrap();
        assert_eq!(summaries.len(), 1);
        assert_eq!(summaries[0].pane, shell);
        assert_eq!(summaries[0].command, "cargo test sql::");
        assert_eq!(summaries[0].exit, Some(101));
        assert_eq!(summaries[0].lines, 2);
        assert!(!text.contains("error: test failed"), "la riga di contesto non porta il contenuto");

        // Nessun comando nuovo fra due prompt: nessuna riga.
        let again = call("terminal_commands", &json!({ "pane": agent }));
        let empty: Vec<CommandSummary> = serde_json::from_str(again["content"][0]["text"].as_str().unwrap()).unwrap();
        assert!(empty.is_empty());

        // `terminal_tail` restituisce le righe richieste del comando del pane.
        let tail = call("terminal_tail", &json!({ "pane": shell, "righe": 1 }));
        assert_eq!(tail["isError"], false);
        assert_eq!(tail["content"][0]["text"], "error: test failed");

        // Un comando in un altro workspace non entra nel contesto di questo.
        terminal_command_finished(other, "git status", Some(0), vec!["clean".into()]);
        let still = call("terminal_commands", &json!({ "pane": agent }));
        let none: Vec<CommandSummary> = serde_json::from_str(still["content"][0]["text"].as_str().unwrap()).unwrap();
        assert!(none.is_empty());

        terminal_unbind_pane(shell);
        terminal_unbind_pane(agent);
        terminal_unbind_pane(other);
    }

    #[test]
    fn terminal_tail_tool_and_parameters() {
        let list = tools();
        let tail = list.as_array().unwrap().iter().find(|t| t["name"] == "terminal_tail").unwrap();
        assert_eq!(tail["inputSchema"]["properties"]["pane"]["type"], "integer");
        assert_eq!(tail["inputSchema"]["properties"]["righe"]["type"], "integer");
        assert_eq!(tail["inputSchema"]["required"], json!(["pane"]));
        assert!(tail["description"].as_str().unwrap().contains("terminale"));
        assert_eq!(tail_params(&json!({ "pane": 3 })), Ok((3, DEFAULT_TAIL_ROWS as usize)));
        assert_eq!(tail_params(&json!({ "pane": "4", "righe": 57 })), Ok((4, 57)));
        assert_eq!(tail_params(&json!({ "pane": 1, "righe": 0 })), Ok((1, 1)));
        assert_eq!(tail_params(&json!({ "pane": 1, "righe": 99999 })), Ok((1, MAX_TAIL_ROWS as usize)));
        assert!(tail_params(&json!({})).is_err());
        assert!(tail_params(&json!({ "pane": "boh" })).is_err());
    }
}
