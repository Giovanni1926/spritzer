//! Prove del profilo GitHub Copilot sul motore ACP. L'avvio
//! (`tests/fixtures/chat/copilot-avvio.jsonl`) è registrato con la 1.0.129 e ripulito; le risposte
//! di permessi e degli altri turni sono scritte a mano sulla forma vista dal vivo.

use super::super::acp::{self, Acp};
use super::super::{Adapter, Io, StartOptions};
use super::*;
use crate::entity::chat::commands::{menu, terminal_command};
use crate::entity::chat::{
    Activity, ChatEvent, Conversation, EntryKind, ErrorKind, Outcome, Pending, PermissionKind, PermissionRequest, Reply, Rule, StepStatus,
    UserMessage,
};
use serde_json::{Value, json};

const AVVIO: &str = include_str!("../../../../tests/fixtures/chat/copilot-avvio.jsonl");

fn options() -> StartOptions {
    StartOptions { cwd: "C:\\prova".into(), trusted: true, ..Default::default() }
}

fn recorded(n: usize) -> Value {
    serde_json::from_str(AVVIO.lines().nth(n).unwrap()).unwrap()
}

/// Motore e conversazione insieme, come nell'app.
struct Chat {
    adapter: Acp,
    chat: Conversation,
    sent: Vec<Value>,
    calls: Vec<Value>,
    events: Vec<ChatEvent>,
}

impl Chat {
    fn new(options: &StartOptions) -> Self {
        let adapter = Acp::new(&PROFILE, options);
        let mut c = Self { adapter, chat: Conversation::new(options.mode), sent: Vec::new(), calls: Vec::new(), events: Vec::new() };
        let mut io = Io::default();
        c.adapter.start(&mut io);
        c.take(io);
        c
    }

    /// Conversazione dopo l'avvio vero.
    fn ready() -> Self {
        let mut c = Self::new(&options());
        (0..3).for_each(|n| c.message(recorded(n)));
        c.sent.clear();
        c.events.clear();
        c
    }

    /// Con un turno aperto.
    fn working() -> Self {
        let mut c = Self::ready();
        c.user("ciao");
        c.sent.clear();
        c
    }

    fn take(&mut self, io: Io) {
        self.calls.extend(io.send.iter().cloned());
        self.sent.extend(io.send);
        for ev in io.events {
            self.events.push(ev.clone());
            let out = self.chat.apply(ev, 0);
            self.act(out);
        }
    }

    fn act(&mut self, out: Outcome) {
        for cmd in out.commands {
            let mut io = Io::default();
            self.adapter.command(cmd, &mut io);
            self.take(io);
        }
    }

    fn message(&mut self, msg: Value) {
        let mut io = Io::default();
        self.adapter.message(msg, &mut io);
        self.take(io);
    }

    fn update(&mut self, update: Value) {
        self.message(json!({ "jsonrpc": "2.0", "method": "session/update", "params": { "sessionId": "ses_copilot", "update": update } }));
    }

    fn user(&mut self, text: &str) {
        let out = self.chat.send(UserMessage::text(text), 0);
        self.act(out);
    }

    fn interrupt(&mut self) {
        let out = self.chat.interrupt();
        self.act(out);
    }

    fn set_mode(&mut self, mode: PermissionMode) {
        let out = self.chat.set_mode(mode, 0);
        self.act(out);
    }

    fn answer(&mut self, reply: Reply) {
        let id = self.chat.pending().first().expect("nessuna richiesta").id().to_string();
        let out = self.chat.answer(&id, reply, None, 0);
        assert!(!out.commands.is_empty(), "risposta non accettata");
        self.act(out);
    }

    fn reply(&mut self, method: &str, response: Value) {
        let asked = self.calls.iter().rev().find(|m| m["method"] == method);
        let id = asked.unwrap_or_else(|| panic!("nessuna {method}: {:?}", self.calls))["id"].clone();
        let mut response = response;
        response["id"] = id;
        self.message(response);
    }

    fn end(&mut self, reason: &str) {
        self.reply("session/prompt", json!({ "result": { "stopReason": reason } }));
    }

    fn methods(&self) -> Vec<&str> {
        self.sent.iter().filter_map(|m| m["method"].as_str()).collect()
    }

    fn answers(&self) -> Vec<&Value> {
        self.sent.iter().filter(|m| m["method"].is_null()).map(|m| if m["error"].is_null() { &m["result"] } else { &m["error"] }).collect()
    }

    fn texts(&self) -> Vec<&str> {
        self.chat.entries().iter().filter_map(|e| if let EntryKind::Text { text, .. } = &e.kind { Some(text.as_str()) } else { None }).collect()
    }

    fn errors(&self) -> Vec<ErrorKind> {
        self.events.iter().filter_map(|e| if let ChatEvent::Error { error } = e { Some(error.kind) } else { None }).collect()
    }

    fn asked(&self) -> &PermissionRequest {
        match self.chat.pending().last() {
            Some(Pending::Permission(r)) => r,
            other => panic!("{other:?}"),
        }
    }
}

fn permission(call: Value) -> Value {
    let options = json!([
        { "optionId": "allow_once", "kind": "allow_once", "name": "Allow once" },
        { "optionId": "reject_once", "kind": "reject_once", "name": "Deny" },
    ]);
    let params = json!({
        "sessionId": "ses_copilot",
        "toolCall": call,
        "options": options,
        "_meta": { "github.com/copilot": { "readOnly": true } },
    });
    json!({ "jsonrpc": "2.0", "id": 0, "method": "session/request_permission", "params": params })
}

fn shell(id: &str, command: &str) -> Value {
    json!({ "toolCallId": id, "title": command, "kind": "execute", "name": "shell", "rawInput": { "command": command } })
}

fn edit(id: &str, path: &str) -> Value {
    let diff = json!({ "type": "diff", "path": path, "oldText": "a\n", "newText": "b\n" });
    json!({ "toolCallId": id, "title": path, "kind": "edit", "name": "edit", "locations": [{ "path": path }], "content": [diff] })
}

fn with_status(mut call: Value, status: &str) -> Value {
    call["sessionUpdate"] = json!("tool_call_update");
    call["status"] = json!(status);
    call
}

fn chosen(option: &str) -> Value {
    json!({ "outcome": { "outcome": "selected", "optionId": option } })
}

// ---------- profilo e avvio ----------

#[test]
fn il_comando_predefinito_avvia_acp_stdio_senza_variabili_che_saltano_i_permessi() {
    let (launch, _) = acp::launch(&PROFILE, &options()).unwrap();
    assert_eq!(launch.command, "copilot");
    assert_eq!(launch.args, ["--acp", "--stdio"]);
    let env = launch.env;
    assert_eq!(
        env,
        vec![
            ("COPILOT_ALLOW_ALL".to_string(), None),
            ("COPILOT_ASSISTED_APPROVAL".to_string(), None),
        ]
    );
}

#[test]
fn cartella_non_fidata_e_opzioni_che_saltano_i_permessi_non_partono() {
    let untrusted = acp::launch(&PROFILE, &StartOptions { trusted: false, ..options() }).err().unwrap();
    assert_eq!(untrusted.kind, ErrorKind::Untrusted);
    for command in [
        "copilot --yolo",
        "copilot --allow-all",
        "copilot --allow-all-tools",
        "copilot --allow-all-paths",
        "copilot --allow-all-urls",
        "copilot --allow-tool=write",
        "copilot --allow-url github.com",
        "copilot --assisted-approval",
        "copilot --autopilot",
    ] {
        let error = acp::launch(&PROFILE, &StartOptions { command: command.into(), ..options() }).err().unwrap();
        assert_eq!(error.kind, ErrorKind::Other, "{command}");
    }
    // Le opzioni normali nel comando dell'utente passano.
    let (launch, _) = acp::launch(&PROFILE, &StartOptions { command: "copilot --model auto".into(), ..options() }).unwrap();
    assert_eq!(launch.command, "copilot --model auto");
}

#[test]
fn l_avvio_dichiara_le_modalita_di_copilot_e_i_suoi_comandi() {
    let mut c = Chat::new(&options());
    assert_eq!(c.sent[0]["params"]["clientCapabilities"]["_meta"]["github.com/copilot"]["interactive"], json!(true));
    (0..3).for_each(|n| c.message(recorded(n)));
    assert_eq!(c.methods(), ["initialize", "session/new"]);
    assert_eq!(c.sent[1]["params"], json!({ "cwd": "C:\\prova", "mcpServers": [] }));
    assert_eq!((c.chat.session(), c.chat.agent_version()), (Some("ses_copilot"), Some("1.0.129")));
    let o = c.chat.options();
    assert_eq!(o.modes, [PermissionMode::Ask, PermissionMode::AcceptEdits, PermissionMode::Plan], "niente «Automatica»");
    assert!(o.images && o.interrupt && o.resume);
    assert!(o.models.is_empty(), "Copilot non dichiara modelli: la tendina resta nascosta");

    let commands = c.chat.slash_commands();
    let find = |name: &str| commands.iter().find(|c| c.name == name).unwrap_or_else(|| panic!("manca /{name}"));
    assert!(!find("compact").terminal && !find("create-update-features").terminal);
    for name in ["diff", "resume", "login", "theme", "settings"] {
        assert!(find(name).terminal, "/{name} va nel terminale");
        assert!(menu(commands, name).is_empty(), "/{name} non compare nel menu");
        assert_eq!(terminal_command(&format!("/{name} adesso"), commands), Some(name));
    }
    assert_eq!(terminal_command("/compact", commands), None);
    assert!(!menu(commands, "").is_empty());
}

#[test]
fn un_vecchio_copilot_o_un_altro_protocollo_non_partono() {
    for (key, value, kind) in [("version", json!("1.0.128"), ErrorKind::Version), ("protocol", json!(2), ErrorKind::Protocol)] {
        let mut c = Chat::new(&options());
        let mut hello = recorded(0);
        match key {
            "version" => hello["result"]["agentInfo"]["version"] = value,
            _ => hello["result"]["protocolVersion"] = value,
        }
        c.message(hello);
        c.user("ciao");
        assert_eq!(c.errors(), [kind, kind], "anche al messaggio");
        assert_eq!((c.methods(), c.chat.activity()), (vec!["initialize"], Activity::Failed));
    }
}

#[test]
fn una_sessione_inutilizzata_si_chiude() {
    let mut c = Chat::ready();
    let mut io = Io::default();
    c.adapter.closing(&mut io);
    assert_eq!(io.send.iter().map(|m| m["method"].as_str().unwrap().to_string()).collect::<Vec<_>>(), ["session/close"]);
}

#[test]
fn si_riprende_con_session_load_senza_ripetere_la_storia() {
    let resume = StartOptions { resume: Some("ses_copilot".into()), ..options() };
    let mut c = Chat::new(&resume);
    c.message(recorded(0));
    assert_eq!(c.methods()[1], "session/load");
    assert_eq!(c.sent[1]["params"], json!({ "cwd": "C:\\prova", "mcpServers": [], "sessionId": "ses_copilot" }));
    c.update(json!({ "sessionUpdate": "agent_message_chunk", "content": { "type": "text", "text": "vecchio" } }));
    let mut result = recorded(1)["result"].clone();
    result.as_object_mut().unwrap().remove("sessionId");
    c.message(json!({ "jsonrpc": "2.0", "id": 2, "result": result }));
    assert_eq!((c.texts().len(), c.chat.session()), (0, Some("ses_copilot")));

    let mut c = Chat::new(&resume);
    c.message(recorded(0));
    c.reply("session/load", json!({ "error": { "code": -32602, "message": "Session not found: ses_copilot" } }));
    assert_eq!(c.errors(), [ErrorKind::SessionLost]);
}

// ---------- modalità e opzioni ----------

#[test]
fn le_modalita_usano_le_url_di_copilot_e_autopilot_torna_ad_agent() {
    let mut c = Chat::ready();
    c.set_mode(PermissionMode::Plan);
    assert_eq!(
        (c.sent.last().unwrap()["method"].as_str(), &c.sent.last().unwrap()["params"]),
        (Some("session/set_config_option"), &json!({ "sessionId": "ses_copilot", "configId": "mode", "value": PLAN }))
    );
    let mut configs = recorded(1)["result"]["configOptions"].clone();
    configs[0]["currentValue"] = json!(PLAN);
    c.reply("session/set_config_option", json!({ "result": { "configOptions": configs } }));
    assert_eq!(c.chat.mode(), PermissionMode::Plan);

    // «Accetta le modifiche» resta in Agent: le modifiche le accetta Spritzer.
    c.set_mode(PermissionMode::AcceptEdits);
    assert_eq!(c.sent.last().unwrap()["params"]["value"], AGENT);

    // Se la sessione parte in Autopilot, Spritzer la riporta ad Agent prima del primo messaggio.
    let mut c = Chat::new(&options());
    c.message(recorded(0));
    let mut result = recorded(1)["result"].clone();
    result["configOptions"][0]["currentValue"] = json!("https://agentclientprotocol.com/protocol/session-modes#autopilot");
    result["modes"]["currentModeId"] = json!("https://agentclientprotocol.com/protocol/session-modes#autopilot");
    c.message(json!({ "jsonrpc": "2.0", "id": 2, "result": result }));
    assert_eq!(
        (c.sent.last().unwrap()["params"]["configId"].as_str(), c.sent.last().unwrap()["params"]["value"].as_str()),
        (Some("mode"), Some(AGENT))
    );
}

#[test]
fn il_modello_e_il_ragionamento_servono_solo_se_copilot_li_dichiara() {
    let config = json!([
        {
            "type": "select", "id": "model", "name": "Model", "category": "model",
            "currentValue": "claude-sonnet-5.5",
            "options": [
                { "value": "claude-sonnet-5.5", "name": "Claude Sonnet 5.5" },
                { "value": "gpt-6-sol", "name": "GPT-6 Sol" }
            ]
        },
        {
            "type": "select", "id": "reasoning_effort", "name": "Reasoning effort", "category": "thought_level",
            "currentValue": "medium",
            "options": [
                { "value": "low", "name": "Low" },
                { "value": "medium", "name": "Medium" },
                { "value": "high", "name": "High" }
            ]
        },
        {
            "type": "select", "id": "allow_all", "name": "Permissions", "category": "permissions",
            "currentValue": "off",
            "options": [{ "value": "off", "name": "Manual" }, { "value": "on", "name": "Allow All" }]
        }
    ]);
    let mut c = Chat::new(&options());
    let mut result = recorded(1)["result"].clone();
    result["configOptions"] = config;
    c.message(recorded(0));
    c.message(json!({ "jsonrpc": "2.0", "id": 2, "result": result }));
    assert_eq!((c.chat.model(), c.chat.effort()), (Some("claude-sonnet-5.5"), Some("medium")));
    let o = c.chat.options();
    assert_eq!(o.models.iter().map(|m| m.name.as_str()).collect::<Vec<_>>(), ["Claude Sonnet 5.5", "GPT-6 Sol"]);
    assert_eq!(o.models[0].efforts.iter().map(|e| e.id.as_str()).collect::<Vec<_>>(), ["low", "medium", "high"]);
    assert_eq!(o.models[0].provider, None);

    c.set_mode(PermissionMode::Ask);
    c.sent.clear();
    let out = c.chat.set_effort("high", 0);
    c.act(out);
    assert_eq!(
        (c.sent.last().unwrap()["method"].as_str(), &c.sent.last().unwrap()["params"]),
        (Some("session/set_config_option"), &json!({ "sessionId": "ses_copilot", "configId": "reasoning_effort", "value": "high" }))
    );
}

// ---------- permessi, interruzione ----------

#[test]
fn i_permessi_si_consentono_solo_una_volta_e_l_interruzione_li_chiude() {
    let mut c = Chat::working();
    c.update(json!({ "sessionUpdate": "tool_call", "toolCallId": "t", "title": "echo ciao", "kind": "execute", "status": "pending", "rawInput": { "command": "echo ciao" } }));
    c.message(permission(shell("t", "echo ciao")));
    let asked = c.asked().clone();
    assert_eq!(asked.what, PermissionKind::Command { command: "echo ciao".into() });
    assert!(Rule::for_request(&asked).is_some());
    c.answer(Reply::Allow);
    assert_eq!(c.answers(), [&chosen("allow_once")], "mai «sempre» verso Copilot");
    let done = with_status(shell("t", "echo ciao"), "completed");
    c.update(done);

    c.message(permission(shell("u", "npm test")));
    c.interrupt();
    assert!(c.methods().contains(&"session/cancel"));
    assert_eq!(**c.answers().last().unwrap(), json!({ "outcome": { "outcome": "cancelled" } }));
    c.end("cancelled");
    assert_eq!(c.chat.activity(), Activity::Interrupted);
}

#[test]
fn accetta_le_modifiche_accetta_solo_i_file_della_cartella() {
    let start = StartOptions { mode: PermissionMode::AcceptEdits, ..options() };
    let mut c = Chat::new(&start);
    let mut result = recorded(1)["result"].clone();
    result["configOptions"][0]["currentValue"] = json!(AGENT);
    result["modes"]["currentModeId"] = json!(AGENT);
    c.message(recorded(0));
    c.message(json!({ "jsonrpc": "2.0", "id": 2, "result": result }));
    c.sent.clear();
    c.user("ciao");
    c.sent.clear();
    c.message(permission(edit("t", "C:\\prova\\src\\a.rs")));
    assert_eq!((c.answers(), c.chat.pending().len()), (vec![&chosen("allow_once")], 0));

    c.message(permission(edit("u", "C:\\prova\\.git\\hooks\\pre-commit")));
    assert_eq!((c.answers().len(), c.chat.pending().len()), (1, 1));
    c.message(permission(edit("v", "C:\\fuori\\a.rs")));
    assert_eq!(c.chat.pending().len(), 2);
}

#[test]
fn una_modifica_senza_permesso_ferma_la_conversazione() {
    let mut c = Chat::working();
    c.message(permission(edit("t", "C:\\prova\\a.rs")));
    c.answer(Reply::Allow);
    c.update(with_status(edit("t", "C:\\prova\\a.rs"), "completed"));
    assert_eq!((c.errors().len(), c.chat.activity()), (0, Activity::Working));
    c.update(with_status(edit("u", "C:\\prova\\b.rs"), "completed"));
    assert_eq!((c.methods(), c.chat.activity()), (vec!["session/cancel"], Activity::Failed));
    // Tutt'e due le modifiche sono avvenute, quindi i loro passi restano «fatti»: è la seconda, non
    // chiesta, a fermare la conversazione.
    assert_eq!(c.chat.entries().iter().filter(|e| matches!(&e.kind, EntryKind::Step(s) if s.status == StepStatus::Done)).count(), 2);
}

#[test]
fn smallmonk_analyst_disables_mcp_plugins_instructions_and_tools() {
    let args = super::isolation_args(r#"{"mcpServers":{"uno":{},"Due Parole":{}}}"#);
    for want in ["--disable-builtin-mcps", "--no-custom-instructions", "--available-tools=", "uno", "Due Parole"] {
        assert!(args.iter().any(|a| a == want), "{want}: {args:?}");
    }
    assert_eq!(args.iter().filter(|a| *a == "--disable-mcp-server").count(), 2);
    let (normal, _) = acp::launch(&PROFILE, &options()).unwrap();
    assert_eq!(normal.args, ["--acp", "--stdio"], "le conversazioni non cambiano");
    let (alone, _) = acp::launch(&PROFILE, &StartOptions { isolated: true, ..options() }).unwrap();
    assert!(alone.args.iter().any(|a| a == "--disable-builtin-mcps"));
    assert!(alone.env.contains(&("COPILOT_PLUGIN_DIR_ONLY".to_string(), Some("true".to_string()))));
}
