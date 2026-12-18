//! Server MCP di `spritzer-sql`: `spritzer-sql --mcp` parla JSON-RPC 2.0 su stdio (un messaggio per
//! riga, come `spritzer.exe mcp` in src/boundary/cli/mcp.rs) e permette a un agente di interrogare
//! i database delle connessioni salvate nella scheda SQL di Spritzer.
//!
//! È autonomo: non serve l'app aperta. Le regole sono quelle della riga di comando
//! (src/boundary/cli/sql_client.rs, di cui gli strumenti sono un guscio): solo connessioni con una
//! prova riuscita, modifiche solo se la connessione le consente (`cli_writes`), password dalla
//! Gestione credenziali, limiti di righe e timeout. I risultati sono testo tabellare, con il
//! troncamento detto in chiaro.

use crate::boundary::cli::sql_client::{self, Env};
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};

const DEFAULT_PROTOCOL: &str = "2025-06-18";

/// Righe di un risultato se l'agente non dice `max_rows`, e massimo consentito.
pub const DEFAULT_MAX_ROWS: u64 = 200;
pub const MAX_ROWS_LIMIT: u64 = 1000;

pub const INSTRUCTIONS: &str = "Questo server interroga i database delle connessioni salvate nella scheda SQL di Spritzer \
(SQL Server, PostgreSQL, MySQL, Oracle, SQLite, ODBC…). Usalo quando serve leggere dati o la struttura di un database: \
prima sql_list_connections per i nomi delle connessioni utilizzabili, poi sql_list_tables e sql_describe_table per capire \
le tabelle, infine sql_query per le query. Sono utilizzabili solo le connessioni che l'utente ha provato con successo nelle \
impostazioni SQL. Le istruzioni che modificano dati o schema sono rifiutate, a meno che l'utente abbia attivato \
«Consenti modifiche dalla CLI e da MCP» nella connessione: non tentarle senza che l'utente le abbia chieste. \
Le query restituiscono al massimo max_rows righe (predefinito 200): dai al database i filtri e i limiti che servono \
invece di leggere intere tabelle; se un risultato è troncato il testo lo dice.";

/// Serve il protocollo MCP: legge i messaggi da `env.input` e scrive le risposte su `out` fino
/// alla fine dell'input. Codice di uscita 0.
pub fn serve<W: Write>(env: &mut Env, out: &mut W) -> i32 {
    let (cfg, reason) = (env.cfg, env.reason);
    let reader = BufReader::new(&mut *env.input);
    for line in reader.lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        let mut call = |name: &str, args: &Value| {
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| call_tool(name, args, cfg, reason))).unwrap_or_else(|_| tool_error(format!("errore interno nello strumento {name}")))
        };
        let reply = match serde_json::from_str::<Value>(&line) {
            Ok(Value::Array(batch)) => {
                let replies: Vec<Value> = batch.iter().filter_map(|m| handle(m, &mut call)).collect();
                if replies.is_empty() { None } else { Some(Value::Array(replies)) }
            }
            Ok(msg) => handle(&msg, &mut call),
            Err(e) => Some(json!({ "jsonrpc": "2.0", "id": null, "error": { "code": -32700, "message": format!("JSON non valido: {e}") } })),
        };
        if let Some(r) = reply {
            let _ = writeln!(out, "{r}");
            let _ = out.flush();
        }
    }
    sql_client::EXIT_OK
}

/// Gestione di un messaggio JSON-RPC; `call` esegue gli strumenti.
pub fn handle(msg: &Value, call: &mut dyn FnMut(&str, &Value) -> Value) -> Option<Value> {
    let method = msg.get("method").and_then(Value::as_str).unwrap_or_default();
    // Notifiche (senza id) e risposte del client: nessuna risposta.
    let id = msg.get("id").cloned()?;
    if method.starts_with("notifications/") {
        return None;
    }
    let result = match method {
        "initialize" => {
            let version = msg.pointer("/params/protocolVersion").and_then(Value::as_str).unwrap_or(DEFAULT_PROTOCOL);
            json!({
                "protocolVersion": version,
                "capabilities": { "tools": {} },
                "serverInfo": { "name": "spritzer-sql", "version": env!("CARGO_PKG_VERSION") },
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
        _ => return Some(json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32601, "message": format!("metodo sconosciuto: {method}") } })),
    };
    Some(json!({ "jsonrpc": "2.0", "id": id, "result": result }))
}

fn tool_error(msg: impl Into<String>) -> Value {
    json!({ "content": [{ "type": "text", "text": msg.into() }], "isError": true })
}

fn string_arg<'a>(args: &'a Value, key: &str) -> Result<&'a str, String> {
    match args.get(key).and_then(Value::as_str).map(str::trim) {
        Some(v) if !v.is_empty() => Ok(v),
        _ => Err(format!("manca il parametro «{key}»")),
    }
}

/// Argomenti della riga di comando che corrispondono alla chiamata dello strumento `name`.
pub fn cli_args(name: &str, args: &Value) -> Result<Vec<String>, String> {
    let s = |v: &str| v.to_string();
    Ok(match name {
        "sql_list_connections" => {
            let mut a = vec![s("--list-connections")];
            if args.get("all").and_then(Value::as_bool).unwrap_or(false) {
                a.push(s("--all"));
            }
            a
        }
        "sql_query" => {
            let rows = args.get("max_rows").and_then(Value::as_u64).unwrap_or(DEFAULT_MAX_ROWS).clamp(1, MAX_ROWS_LIMIT);
            let script = args.get("script").and_then(Value::as_str).filter(|t| !t.trim().is_empty()).ok_or("manca il parametro «script»")?;
            // Un solo «-» è lo standard input per la CLI: qui sarebbe uno script vuoto.
            let script = if script.trim() == "-" { " - " } else { script };
            vec![s("--connection"), s(string_arg(args, "connection")?), s("--query"), s(script), s("--max-rows"), rows.to_string()]
        }
        "sql_list_tables" => {
            let mut a = vec![s("--connection"), s(string_arg(args, "connection")?), s("--tables")];
            if let Some(schema) = args.get("schema").and_then(Value::as_str).map(str::trim).filter(|v| !v.is_empty()) {
                if schema.starts_with('-') {
                    return Err("schema non valido".into());
                }
                a.push(s(schema));
            }
            a
        }
        "sql_describe_table" => vec![s("--connection"), s(string_arg(args, "connection")?), s("--describe"), s(string_arg(args, "table")?)],
        other => return Err(format!("strumento sconosciuto: {other}")),
    })
}

/// Esegue lo strumento con le regole della CLI e ne fa il risultato MCP: testo di stdout seguito da
/// quello di stderr (troncamento, righe toccate, errori); `isError` se la CLI esce con un errore.
fn call_tool(name: &str, args: &Value, cfg: &dyn Fn() -> crate::entity::sql::SqlConfig, reason: &dyn Fn(&crate::entity::sql::SqlConnection) -> Option<&'static str>) -> Value {
    let argv = match cli_args(name, args) {
        Ok(a) => a,
        Err(e) => return tool_error(e),
    };
    let mut out = Vec::new();
    let mut err = Vec::new();
    let code = sql_client::run_with(&argv, &mut Env { cfg, reason, input: &mut std::io::empty() }, &mut out, &mut err);
    let mut text = String::from_utf8_lossy(&out).into_owned();
    let err = String::from_utf8_lossy(&err).replace("spritzer-sql: ", "").replace("--max-rows", "max_rows");
    if !err.trim().is_empty() {
        if !text.is_empty() && !text.ends_with('\n') {
            text.push('\n');
        }
        if !text.is_empty() {
            text.push('\n');
        }
        text.push_str(err.trim_end());
        text.push('\n');
    }
    if text.trim().is_empty() {
        text = if code == sql_client::EXIT_OK { "Eseguito, nessun risultato.".into() } else { format!("errore (codice {code})") };
    }
    json!({ "content": [{ "type": "text", "text": text }], "isError": code != sql_client::EXIT_OK })
}

fn tool(name: &str, description: &str, properties: Value, required: &[&str]) -> Value {
    json!({ "name": name, "description": description, "inputSchema": { "type": "object", "properties": properties, "required": required } })
}

/// Gli strumenti del server.
pub fn tools() -> Value {
    json!([
        tool("sql_list_connections",
            "Elenca le connessioni SQL che si possono usare: nome, gruppo, motore, server/database, se è in sola lettura e se consente modifiche. Parti da qui per sapere il nome della connessione da passare agli altri strumenti.",
            json!({ "all": { "type": "boolean", "description": "Elenca anche le connessioni non utilizzabili, con il motivo (mai provata, password non salvata…).", "default": false } }),
            &[]),
        tool("sql_query",
            "Esegue uno script SQL (una o più istruzioni separate da ; o GO) su una connessione e restituisce i risultati come tabelle di testo. Le istruzioni che modificano dati o schema (INSERT, UPDATE, DELETE, DDL…) sono rifiutate se la connessione non le consente. I risultati sono limitati a max_rows righe e il testo dice se sono stati troncati; per tabelle grandi filtra o limita la query.",
            json!({
                "connection": { "type": "string", "description": "Nome della connessione (senza distinguere maiuscole)." },
                "script": { "type": "string", "description": "Istruzione o script SQL, nel dialetto del motore." },
                "max_rows": { "type": "integer", "description": format!("Righe al massimo per risultato (1–{MAX_ROWS_LIMIT}).") , "default": DEFAULT_MAX_ROWS }
            }),
            &["connection", "script"]),
        tool("sql_list_tables",
            "Elenca le tabelle e le viste di uno schema della connessione (lo schema predefinito se manca).",
            json!({
                "connection": { "type": "string", "description": "Nome della connessione." },
                "schema": { "type": "string", "description": "Schema (facoltativo)." }
            }),
            &["connection"]),
        tool("sql_describe_table",
            "Mostra la struttura di una tabella o vista: colonne (tipo, null, default, chiave), vincoli, indici e trigger.",
            json!({
                "connection": { "type": "string", "description": "Nome della connessione." },
                "table": { "type": "string", "description": "Nome della tabella, con lo schema se serve: schema.tabella." }
            }),
            &["connection", "table"]),
    ])
}

// ---------- registrazione negli agenti ----------

/// Nome con cui il server è registrato negli agenti.
pub const SERVER_NAME: &str = "spritzer-sql";

/// Agenti in cui si può registrare il server.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Agent {
    Claude,
    Codex,
    Copilot,
}

impl Agent {
    pub const ALL: [Agent; 3] = [Agent::Claude, Agent::Codex, Agent::Copilot];

    pub fn label(self) -> &'static str {
        match self {
            Agent::Claude => "Claude Code",
            Agent::Codex => "Codex",
            Agent::Copilot => "Copilot",
        }
    }
}

/// File di configurazione degli agenti.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Paths {
    /// `~/.claude.json` (o `CLAUDE_CONFIG_DIR`): qui Claude Code tiene i server MCP dell'utente.
    pub claude_json: PathBuf,
    /// `config.toml` di Codex (`CODEX_HOME` o `~/.codex`).
    pub codex_config: PathBuf,
    /// `mcp-config.json` di Copilot (`COPILOT_HOME` o `~/.copilot`).
    pub copilot_config: PathBuf,
}

impl Paths {
    pub fn from_env() -> Paths {
        let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(PathBuf::from).unwrap_or_default();
        let claude_json = std::env::var_os("CLAUDE_CONFIG_DIR").map(|d| PathBuf::from(d).join(".claude.json")).unwrap_or_else(|| home.join(".claude.json"));
        let codex_config = std::env::var_os("CODEX_HOME").map(|d| PathBuf::from(d).join("config.toml")).unwrap_or_else(|| home.join(".codex").join("config.toml"));
        let copilot_config = crate::boundary::system::usage::copilot_home().unwrap_or_else(|| home.join(".copilot")).join("mcp-config.json");
        Paths { claude_json, codex_config, copilot_config }
    }

    fn of(&self, a: Agent) -> &Path {
        match a {
            Agent::Claude => &self.claude_json,
            Agent::Codex => &self.codex_config,
            Agent::Copilot => &self.copilot_config,
        }
    }
}

/// Percorso di `spritzer-sql.exe`: accanto all'eseguibile in corso.
pub fn exe_path() -> PathBuf {
    std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.join("spritzer-sql.exe"))).unwrap_or_else(|| PathBuf::from("spritzer-sql.exe"))
}

/// Il comando da eseguire a mano per registrare il server in `agent`.
pub fn manual_command(agent: Agent, exe: &str) -> String {
    match agent {
        Agent::Claude => format!("claude mcp add --scope user {SERVER_NAME} -- \"{exe}\" --mcp"),
        Agent::Codex => format!("# in {}\n[mcp_servers.{SERVER_NAME}]\ncommand = {}\nargs = [\"--mcp\"]", "~/.codex/config.toml", toml::Value::String(exe.to_string())),
        Agent::Copilot => format!("# in ~/.copilot/mcp-config.json\n\"mcpServers\": {{ \"{SERVER_NAME}\": {{ \"command\": {}, \"args\": [\"--mcp\"] }} }}", serde_json::Value::String(exe.to_string())),
    }
}

fn read_text(path: &Path) -> Option<String> {
    let bytes = std::fs::read(path).ok()?;
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&bytes);
    String::from_utf8(bytes.to_vec()).ok()
}

fn codex_header(line: &str) -> Option<&str> {
    let t = line.trim();
    t.strip_prefix('[').filter(|r| !r.starts_with('[')).and_then(|r| r.split(']').next()).map(str::trim)
}

fn is_codex_server_header(line: &str) -> bool {
    codex_header(line).is_some_and(|h| h == format!("mcp_servers.{SERVER_NAME}") || h.starts_with(&format!("mcp_servers.{SERVER_NAME}.")))
}

/// Il server è registrato in `agent` (si legge il suo file di configurazione).
pub fn is_registered(agent: Agent, paths: &Paths) -> bool {
    let Some(text) = read_text(paths.of(agent)) else { return false };
    match agent {
        Agent::Codex => text.lines().any(|l| codex_header(l) == Some(&format!("mcp_servers.{SERVER_NAME}"))),
        Agent::Claude | Agent::Copilot => serde_json::from_str::<Value>(&text).ok().is_some_and(|v| v.get("mcpServers").and_then(|m| m.get(SERVER_NAME)).is_some()),
    }
}

/// Stato di ogni agente, nell'ordine di [`Agent::ALL`].
pub fn status(paths: &Paths) -> [bool; 3] {
    Agent::ALL.map(|a| is_registered(a, paths))
}

fn write_atomic(path: &Path, text: &str) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    let tmp = path.with_extension("tmp-spritzer");
    std::fs::write(&tmp, text).and_then(|()| std::fs::rename(&tmp, path)).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("impossibile scrivere {}: {e}", path.display())
    })
}

/// Cambia un file JSON di configurazione (oggetto) con `apply`; un file non valido non si tocca.
fn edit_json(path: &Path, apply: impl FnOnce(&mut serde_json::Map<String, Value>)) -> Result<(), String> {
    let mut root = match read_text(path) {
        Some(t) if !t.trim().is_empty() => serde_json::from_str::<Value>(&t).map_err(|e| format!("{} non è JSON valido ({e}): non l'ho modificato", path.display()))?,
        _ => json!({}),
    };
    let obj = root.as_object_mut().ok_or_else(|| format!("{} non è un oggetto JSON: non l'ho modificato", path.display()))?;
    apply(obj);
    let mut text = serde_json::to_string_pretty(&root).unwrap_or_default();
    text.push('\n');
    write_atomic(path, &text)
}

/// Registra il server in `agent` con `exe`. Claude Code si registra con il suo comando
/// (`run` lo esegue: argomenti dopo `claude`, `true` se riuscito); Codex e Copilot scrivendo il
/// loro file. Restituisce una riga che dice cosa è stato fatto.
pub fn register(agent: Agent, paths: &Paths, exe: &str, run: &dyn Fn(&[String]) -> bool) -> Result<String, String> {
    match agent {
        Agent::Claude => {
            let args: Vec<String> = ["mcp", "add", "--scope", "user", SERVER_NAME, "--", exe, "--mcp"].iter().map(|s| s.to_string()).collect();
            if is_registered(agent, paths) {
                // Già presente (forse con un percorso vecchio): si toglie e si riaggiunge.
                run(&["mcp".into(), "remove".into(), "--scope".into(), "user".into(), SERVER_NAME.into()]);
            }
            if run(&args) {
                Ok(format!("{}: server MCP «{SERVER_NAME}» registrato (scope utente).", agent.label()))
            } else {
                Err(format!("{}: registrazione non riuscita (claude non trovato?). Comando da eseguire a mano:\n  {}", agent.label(), manual_command(agent, exe)))
            }
        }
        Agent::Codex => {
            let current = read_text(&paths.codex_config).unwrap_or_default();
            let mut text = remove_codex_block(&current);
            if !text.is_empty() && !text.ends_with('\n') {
                text.push('\n');
            }
            let exe_toml = toml::Value::String(exe.to_string());
            text.push_str(&format!("\n[mcp_servers.{SERVER_NAME}]\ncommand = {exe_toml}\nargs = [\"--mcp\"]\n"));
            write_atomic(&paths.codex_config, &text)?;
            Ok(format!("{}: aggiunto [mcp_servers.{SERVER_NAME}] in {}", agent.label(), paths.codex_config.display()))
        }
        Agent::Copilot => {
            edit_json(&paths.copilot_config, |obj| {
                let servers = obj.entry("mcpServers".to_string()).or_insert_with(|| json!({}));
                if !servers.is_object() {
                    *servers = json!({});
                }
                servers.as_object_mut().expect("oggetto").insert(SERVER_NAME.into(), json!({ "command": exe, "args": ["--mcp"] }));
            })?;
            Ok(format!("{}: server MCP «{SERVER_NAME}» registrato in {}", agent.label(), paths.copilot_config.display()))
        }
    }
}

/// Il testo di `config.toml` di Codex senza la tabella del server (e le sue sotto-tabelle).
fn remove_codex_block(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut skipping = false;
    for line in text.split_inclusive('\n') {
        if let Some(_h) = codex_header(line) {
            skipping = is_codex_server_header(line);
        } else if line.trim_start().starts_with("[[") {
            skipping = false;
        }
        if !skipping {
            out.push_str(line);
        }
    }
    // La riga vuota che precedeva il blocco non resta a fine file.
    let trimmed = out.trim_end_matches(['\r', '\n']).len();
    if trimmed < out.len() {
        out.truncate(trimmed);
        out.push('\n');
    }
    out
}

/// Toglie il server da `agent`. Se non c'era dice che non c'era (non è un errore).
pub fn unregister(agent: Agent, paths: &Paths, run: &dyn Fn(&[String]) -> bool) -> Result<String, String> {
    if !is_registered(agent, paths) {
        return Ok(format!("{}: «{SERVER_NAME}» non era registrato.", agent.label()));
    }
    match agent {
        Agent::Claude => {
            let args: Vec<String> = ["mcp", "remove", "--scope", "user", SERVER_NAME].iter().map(|s| s.to_string()).collect();
            if run(&args) {
                Ok(format!("{}: server MCP «{SERVER_NAME}» rimosso.", agent.label()))
            } else {
                Err(format!("{}: rimozione non riuscita. Comando da eseguire a mano:\n  claude mcp remove --scope user {SERVER_NAME}", agent.label()))
            }
        }
        Agent::Codex => {
            let text = remove_codex_block(&read_text(&paths.codex_config).unwrap_or_default());
            write_atomic(&paths.codex_config, &text)?;
            Ok(format!("{}: rimosso [mcp_servers.{SERVER_NAME}] da {}", agent.label(), paths.codex_config.display()))
        }
        Agent::Copilot => {
            edit_json(&paths.copilot_config, |obj| {
                if let Some(m) = obj.get_mut("mcpServers").and_then(Value::as_object_mut) {
                    m.remove(SERVER_NAME);
                }
            })?;
            Ok(format!("{}: server MCP «{SERVER_NAME}» rimosso da {}", agent.label(), paths.copilot_config.display()))
        }
    }
}

/// Esegue `claude <args>` (via `cmd /c`, per gli shim `.cmd` di npm). Senza finestra.
pub fn run_claude(args: &[String]) -> bool {
    let mut cmd = std::process::Command::new("cmd");
    cmd.arg("/c").arg("claude").args(args).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
    cmd.status().map(|s| s.success()).unwrap_or(false)
}

/// `spritzer-sql --mcp install` / `uninstall`: tutti gli agenti, una riga ciascuno su `out`.
/// `true` se nessuno è fallito.
pub fn install_all<W: Write>(install: bool, paths: &Paths, exe: &str, run: &dyn Fn(&[String]) -> bool, out: &mut W) -> bool {
    let mut ok = true;
    for a in Agent::ALL {
        let r = if install { register(a, paths, exe, run) } else { unregister(a, paths, run) };
        match r {
            Ok(line) => {
                let _ = writeln!(out, "{line}");
            }
            Err(e) => {
                ok = false;
                let _ = writeln!(out, "{e}");
            }
        }
    }
    ok
}

/// Legge i messaggi da `input` (per i test).
#[allow(dead_code)]
pub fn serve_from<R: Read, W: Write>(mut input: R, out: &mut W, cfg: &dyn Fn() -> crate::entity::sql::SqlConfig, reason: &dyn Fn(&crate::entity::sql::SqlConnection) -> Option<&'static str>) -> i32 {
    serve(&mut Env { cfg, reason, input: &mut input }, out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::sql::{Auth, SqlConfig, SqlConnection};

    struct Db {
        dir: std::path::PathBuf,
        cfg: SqlConfig,
    }

    impl Db {
        fn new(tag: &str, writes: bool) -> Db {
            let dir = std::env::temp_dir().join(format!("spritzer-sqlmcp-{tag}-{}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            let file = dir.join("prova.db");
            let _ = std::fs::remove_file(&file);
            rusqlite::Connection::open(&file).unwrap().execute_batch("CREATE TABLE t(x INTEGER PRIMARY KEY, nome TEXT); INSERT INTO t VALUES (1, 'uno'), (2, NULL), (3, 'tre');").unwrap();
            let mk = |name: &str| SqlConnection { name: name.into(), engine: "sqlite".into(), server: file.display().to_string(), auth: Auth::None, cli_writes: writes, ..Default::default() };
            Db { dir, cfg: SqlConfig { connections: vec![mk("Prova"), mk("Spenta")], ..Default::default() } }
        }

        /// Manda i messaggi (uno per riga) e restituisce le risposte.
        fn talk(&self, messages: &[Value]) -> Vec<Value> {
            let input = messages.iter().map(|m| m.to_string()).collect::<Vec<_>>().join("\n");
            let mut out = Vec::new();
            let reason = |c: &SqlConnection| if c.name == "Spenta" { Some("mai provata") } else { None };
            let code = serve_from(input.as_bytes(), &mut out, &|| self.cfg.clone(), &reason);
            assert_eq!(code, 0);
            String::from_utf8(out).unwrap().lines().map(|l| serde_json::from_str(l).unwrap()).collect()
        }

        fn call(&self, name: &str, args: Value) -> Value {
            let r = self.talk(&[json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": name, "arguments": args } })]);
            r[0]["result"].clone()
        }
    }

    impl Drop for Db {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    fn text(r: &Value) -> &str {
        r["content"][0]["text"].as_str().unwrap()
    }

    #[test]
    fn protocol_initialize_list_ping_and_errors() {
        let db = Db::new("proto", false);
        let r = db.talk(&[
            json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": { "protocolVersion": "2025-03-26" } }),
            json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }),
            json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" }),
            json!({ "jsonrpc": "2.0", "id": 3, "method": "ping" }),
            json!({ "jsonrpc": "2.0", "id": "x", "method": "boh" }),
        ]);
        assert_eq!(r.len(), 4, "la notifica non ha risposta");
        assert_eq!(r[0]["result"]["protocolVersion"], "2025-03-26");
        assert_eq!(r[0]["result"]["serverInfo"]["name"], "spritzer-sql");
        assert!(r[0]["result"]["instructions"].as_str().unwrap().contains("sql_list_connections"));
        let names: Vec<&str> = r[1]["result"]["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap()).collect();
        assert_eq!(names, ["sql_list_connections", "sql_query", "sql_list_tables", "sql_describe_table"]);
        assert!(r[2]["result"].is_object());
        assert_eq!(r[3]["error"]["code"], -32601);
        assert_eq!(r[3]["id"], "x");
    }

    #[test]
    fn invalid_json_is_a_parse_error() {
        let mut out = Vec::new();
        serve_from("{non json\n".as_bytes(), &mut out, &SqlConfig::default, &|_| None);
        let v: Value = serde_json::from_str(String::from_utf8(out).unwrap().trim()).unwrap();
        assert_eq!(v["error"]["code"], -32700);
    }

    #[test]
    fn list_connections_only_eligible_unless_all() {
        let db = Db::new("list", false);
        let r = db.call("sql_list_connections", json!({}));
        assert_eq!(r["isError"], false);
        assert!(text(&r).contains("Prova") && !text(&r).contains("Spenta"), "{}", text(&r));
        let r = db.call("sql_list_connections", json!({ "all": true }));
        assert!(text(&r).contains("Spenta") && text(&r).contains("mai provata"), "{}", text(&r));
    }

    #[test]
    fn query_returns_a_table_and_truncates_explicitly() {
        let db = Db::new("query", false);
        let r = db.call("sql_query", json!({ "connection": "prova", "script": "select x, nome from t order by x" }));
        assert_eq!(r["isError"], false);
        assert!(text(&r).contains("uno") && text(&r).contains("NULL") && text(&r).starts_with('┌'), "{}", text(&r));
        let r = db.call("sql_query", json!({ "connection": "Prova", "script": "select x from t", "max_rows": 2 }));
        assert!(text(&r).contains("troncato a 2 righe") && text(&r).contains("max_rows") && !text(&r).contains("--max-rows"), "{}", text(&r));
        // Limite massimo e minimo.
        assert_eq!(cli_args("sql_query", &json!({ "connection": "a", "script": "b", "max_rows": 999999 })).unwrap()[5], MAX_ROWS_LIMIT.to_string());
        assert_eq!(cli_args("sql_query", &json!({ "connection": "a", "script": "b", "max_rows": 0 })).unwrap()[5], "1");
        assert_eq!(cli_args("sql_query", &json!({ "connection": "a", "script": "b" })).unwrap()[5], DEFAULT_MAX_ROWS.to_string());
    }

    #[test]
    fn writes_refused_without_cli_writes_and_done_with_it() {
        let db = Db::new("nowrite", false);
        let r = db.call("sql_query", json!({ "connection": "Prova", "script": "delete from t" }));
        assert_eq!(r["isError"], true);
        assert!(text(&r).contains("non consente le modifiche"), "{}", text(&r));
        let r = db.call("sql_query", json!({ "connection": "Prova", "script": "select count(*) as n from t" }));
        assert!(text(&r).contains(" 3 "), "{}", text(&r));
        let db = Db::new("write", true);
        let r = db.call("sql_query", json!({ "connection": "Prova", "script": "delete from t where x = 1" }));
        assert_eq!(r["isError"], false, "{}", text(&r));
        assert!(text(&r).contains("1 righe toccate"), "{}", text(&r));
        let r = db.call("sql_query", json!({ "connection": "Prova", "script": "select count(*) as n from t" }));
        assert!(text(&r).contains(" 2 "), "{}", text(&r));
    }

    #[test]
    fn errors_are_tool_errors() {
        let db = Db::new("errors", false);
        let r = db.call("sql_query", json!({ "connection": "Spenta", "script": "select 1" }));
        assert_eq!(r["isError"], true);
        assert!(text(&r).contains("mai provata"), "{}", text(&r));
        let r = db.call("sql_query", json!({ "connection": "Prova", "script": "select * from manca" }));
        assert_eq!(r["isError"], true);
        assert!(text(&r).contains("manca"), "{}", text(&r));
        let r = db.call("sql_query", json!({ "script": "select 1" }));
        assert_eq!(r["isError"], true);
        assert!(text(&r).contains("connection"), "{}", text(&r));
        let r = db.call("nope", json!({}));
        assert_eq!(r["isError"], true);
        let r = db.call("sql_list_tables", json!({ "connection": "Prova", "schema": "--format" }));
        assert_eq!(r["isError"], true);
    }

    #[test]
    fn list_tables_and_describe() {
        let db = Db::new("catalog", false);
        let r = db.call("sql_list_tables", json!({ "connection": "Prova" }));
        assert_eq!(r["isError"], false, "{}", text(&r));
        assert!(text(&r).contains("│ t ") && text(&r).contains("tabella"), "{}", text(&r));
        let r = db.call("sql_describe_table", json!({ "connection": "Prova", "table": "t" }));
        assert_eq!(r["isError"], false, "{}", text(&r));
        assert!(text(&r).contains("Colonne (2)") && text(&r).contains("PK"), "{}", text(&r));
        let r = db.call("sql_describe_table", json!({ "connection": "Prova", "table": "manca" }));
        assert_eq!(r["isError"], true);
    }

    // ---------- registrazione ----------

    struct Fake {
        dir: std::path::PathBuf,
        paths: Paths,
    }

    impl Fake {
        fn new(tag: &str) -> Fake {
            let dir = std::env::temp_dir().join(format!("spritzer-sqlmcp-reg-{tag}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            let paths = Paths { claude_json: dir.join(".claude.json"), codex_config: dir.join("codex").join("config.toml"), copilot_config: dir.join("copilot").join("mcp-config.json") };
            Fake { dir, paths }
        }
    }

    impl Drop for Fake {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    const EXE: &str = "C:\\Program Files\\Spritzer\\spritzer-sql.exe";

    #[test]
    fn claude_uses_its_command_and_status_reads_its_file() {
        let f = Fake::new("claude");
        assert_eq!(status(&f.paths), [false, false, false]);
        let calls = std::cell::RefCell::new(Vec::<Vec<String>>::new());
        let run = |a: &[String]| {
            calls.borrow_mut().push(a.to_vec());
            true
        };
        let line = register(Agent::Claude, &f.paths, EXE, &run).unwrap();
        assert!(line.contains("registrato"), "{line}");
        assert_eq!(calls.borrow()[0], ["mcp", "add", "--scope", "user", "spritzer-sql", "--", EXE, "--mcp"]);
        // Il comando non scrive il file: finché il file non lo dice, non risulta registrato.
        assert!(!is_registered(Agent::Claude, &f.paths));
        std::fs::write(&f.paths.claude_json, r#"{"mcpServers":{"spritzer-sql":{"command":"x"},"altro":{}}}"#).unwrap();
        assert!(is_registered(Agent::Claude, &f.paths));
        // Già presente: prima remove, poi add.
        calls.borrow_mut().clear();
        register(Agent::Claude, &f.paths, EXE, &run).unwrap();
        assert_eq!(calls.borrow()[0][1], "remove");
        assert_eq!(calls.borrow()[1][1], "add");
        calls.borrow_mut().clear();
        unregister(Agent::Claude, &f.paths, &run).unwrap();
        assert_eq!(calls.borrow()[0], ["mcp", "remove", "--scope", "user", "spritzer-sql"]);
        let err = register(Agent::Claude, &f.paths, EXE, &|_| false).unwrap_err();
        assert!(err.contains("claude mcp add --scope user spritzer-sql"), "{err}");
    }

    #[test]
    fn codex_block_is_added_replaced_and_removed_keeping_the_rest() {
        let f = Fake::new("codex");
        std::fs::create_dir_all(f.paths.codex_config.parent().unwrap()).unwrap();
        let original = "model = \"gpt\"\n\n[mcp_servers.spritzer]\ncommand = \"a\"\nargs = [\"mcp\"]\n\n[projects.x]\ntrust = true\n";
        std::fs::write(&f.paths.codex_config, original).unwrap();
        assert!(!is_registered(Agent::Codex, &f.paths), "«spritzer» non è «spritzer-sql»");
        register(Agent::Codex, &f.paths, EXE, &|_| true).unwrap();
        let text = std::fs::read_to_string(&f.paths.codex_config).unwrap();
        assert!(text.starts_with(original.trim_end()), "{text}");
        let parsed: toml::Value = toml::from_str(&text).unwrap();
        assert_eq!(parsed["mcp_servers"]["spritzer-sql"]["command"].as_str(), Some(EXE));
        assert_eq!(parsed["mcp_servers"]["spritzer-sql"]["args"][0].as_str(), Some("--mcp"));
        assert_eq!(parsed["mcp_servers"]["spritzer"]["command"].as_str(), Some("a"));
        assert!(is_registered(Agent::Codex, &f.paths));
        // Registrare di nuovo non duplica.
        register(Agent::Codex, &f.paths, "C:\\altro\\spritzer-sql.exe", &|_| true).unwrap();
        let text = std::fs::read_to_string(&f.paths.codex_config).unwrap();
        assert_eq!(text.matches("[mcp_servers.spritzer-sql]").count(), 1, "{text}");
        assert!(text.contains("altro"));
        unregister(Agent::Codex, &f.paths, &|_| true).unwrap();
        let text = std::fs::read_to_string(&f.paths.codex_config).unwrap();
        assert_eq!(text, original);
        assert!(!is_registered(Agent::Codex, &f.paths));
        assert!(unregister(Agent::Codex, &f.paths, &|_| true).unwrap().contains("non era registrato"));
    }

    #[test]
    fn copilot_json_keeps_other_servers() {
        let f = Fake::new("copilot");
        std::fs::create_dir_all(f.paths.copilot_config.parent().unwrap()).unwrap();
        std::fs::write(&f.paths.copilot_config, r#"{"mcpServers":{"spritzer":{"command":"a","args":["mcp"]}},"altro":1}"#).unwrap();
        register(Agent::Copilot, &f.paths, EXE, &|_| true).unwrap();
        let v: Value = serde_json::from_str(&std::fs::read_to_string(&f.paths.copilot_config).unwrap()).unwrap();
        assert_eq!(v["mcpServers"]["spritzer-sql"]["command"], EXE);
        assert_eq!(v["mcpServers"]["spritzer-sql"]["args"][0], "--mcp");
        assert_eq!(v["mcpServers"]["spritzer"]["command"], "a");
        assert_eq!(v["altro"], 1);
        assert!(is_registered(Agent::Copilot, &f.paths));
        unregister(Agent::Copilot, &f.paths, &|_| true).unwrap();
        let v: Value = serde_json::from_str(&std::fs::read_to_string(&f.paths.copilot_config).unwrap()).unwrap();
        assert!(v["mcpServers"].get("spritzer-sql").is_none() && v["mcpServers"].get("spritzer").is_some());
    }

    #[test]
    fn invalid_json_is_not_touched_and_missing_files_are_created() {
        let f = Fake::new("invalid");
        std::fs::create_dir_all(f.paths.copilot_config.parent().unwrap()).unwrap();
        std::fs::write(&f.paths.copilot_config, "{non json").unwrap();
        let err = register(Agent::Copilot, &f.paths, EXE, &|_| true).unwrap_err();
        assert!(err.contains("non è JSON valido"), "{err}");
        assert_eq!(std::fs::read_to_string(&f.paths.copilot_config).unwrap(), "{non json");
        let f = Fake::new("created");
        register(Agent::Copilot, &f.paths, EXE, &|_| true).unwrap();
        register(Agent::Codex, &f.paths, EXE, &|_| true).unwrap();
        assert!(is_registered(Agent::Copilot, &f.paths) && is_registered(Agent::Codex, &f.paths));
    }

    #[test]
    fn install_all_reports_each_agent() {
        let f = Fake::new("all");
        let mut out = Vec::new();
        let ok = install_all(true, &f.paths, EXE, &|_| false, &mut out);
        assert!(!ok, "Claude non riuscito");
        let text = String::from_utf8(out).unwrap();
        assert!(text.contains("Claude Code: registrazione non riuscita") && text.contains("Codex: aggiunto") && text.contains("Copilot: server MCP"), "{text}");
        assert_eq!(status(&f.paths), [false, true, true]);
        let mut out = Vec::new();
        assert!(install_all(false, &f.paths, EXE, &|_| true, &mut out));
        assert_eq!(status(&f.paths), [false, false, false]);
        let text = String::from_utf8(out).unwrap();
        assert!(text.contains("Claude Code: «spritzer-sql» non era registrato"), "{text}");
    }
}
