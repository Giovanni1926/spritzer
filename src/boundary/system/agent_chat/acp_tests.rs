//! Prove del motore ACP con opencode. L'avvio (`tests/fixtures/chat/opencode-avvio.jsonl`) è
//! registrato con la 2.6.4 e ripulito; i messaggi dei turni sono scritti a mano sulla forma dei suoi
//! sorgenti, non registrati.

use super::super::opencode::PROFILE;
use super::*;
use crate::entity::chat::{Activity, Conversation, EntryKind, Outcome, Pending, Rule, StepState};
use std::path::PathBuf;

const AVVIO: &str = include_str!("../../../../tests/fixtures/chat/opencode-avvio.jsonl");
const FLASH: &str = "deepseek/deepseek-flash";
const PRO: &str = "deepseek/deepseek-v4-pro";

fn options() -> StartOptions {
    StartOptions { cwd: "C:\\prova".into(), trusted: true, ..Default::default() }
}

/// Riga `n` dell'avvio: presentazione, sessione, comandi.
fn recorded(n: usize) -> Value {
    serde_json::from_str(AVVIO.lines().nth(n).unwrap()).unwrap()
}

/// Motore e conversazione insieme, come nell'app.
struct Chat {
    adapter: Acp,
    chat: Conversation,
    /// Righe mandate all'agente e non ancora guardate.
    sent: Vec<Value>,
    /// Tutte le righe mandate, per rispondere a quella giusta.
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
        self.message(json!({ "jsonrpc": "2.0", "method": "session/update", "params": { "sessionId": "ses_prova", "update": update } }));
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

    /// Risponde alla prima richiesta aperta.
    fn answer(&mut self, reply: Reply) {
        let id = self.chat.pending().first().expect("nessuna richiesta").id().to_string();
        let out = self.chat.answer(&id, reply, None, 0);
        assert!(!out.commands.is_empty(), "risposta non accettata");
        self.act(out);
    }

    /// Risposta all'ultima richiesta con quel metodo: `{"result": …}` o `{"error": …}`.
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

    /// Le opzioni della sessione con altri valori in uso, come le rimanda l'agente.
    fn config(&mut self, values: &[(&str, &str)]) {
        let mut options = recorded(1)["result"]["configOptions"].clone();
        for o in options.as_array_mut().unwrap() {
            if let Some((_, v)) = values.iter().find(|(id, _)| o["id"] == *id) {
                o["currentValue"] = json!(v);
            }
        }
        self.reply("session/set_config_option", json!({ "result": { "configOptions": options } }));
    }

    fn methods(&self) -> Vec<&str> {
        self.sent.iter().filter_map(|m| m["method"].as_str()).collect()
    }

    /// Risposte mandate alle richieste dell'agente.
    fn answers(&self) -> Vec<&Value> {
        self.sent.iter().filter(|m| m["method"].is_null()).map(|m| if m["error"].is_null() { &m["result"] } else { &m["error"] }).collect()
    }

    fn steps(&self) -> Vec<&StepState> {
        self.chat.entries().iter().filter_map(|e| if let EntryKind::Step(s) = &e.kind { Some(s) } else { None }).collect()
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
        { "optionId": "once", "kind": "allow_once", "name": "Allow once" },
        { "optionId": "always", "kind": "allow_always", "name": "Always allow" },
        { "optionId": "reject", "kind": "reject_once", "name": "Reject" },
    ]);
    let params = json!({ "sessionId": "ses_prova", "toolCall": call, "options": options });
    json!({ "jsonrpc": "2.0", "id": 0, "method": "session/request_permission", "params": params })
}

fn shell(id: &str, command: &str) -> Value {
    json!({ "toolCallId": id, "title": command, "kind": "execute", "name": "shell", "rawInput": { "command": command } })
}

fn edit(id: &str, path: &str) -> Value {
    let diff = json!({ "type": "diff", "path": path, "oldText": "a\n", "newText": "b\n" });
    json!({ "toolCallId": id, "title": path, "kind": "edit", "name": "edit", "locations": [{ "path": path }], "content": [diff] })
}

fn as_update(mut call: Value, status: &str) -> Value {
    call["sessionUpdate"] = json!("tool_call_update");
    call["status"] = json!(status);
    call
}

fn chosen(option: &str) -> Value {
    json!({ "outcome": { "outcome": "selected", "optionId": option } })
}

fn cancelled_outcome() -> Value {
    json!({ "outcome": { "outcome": "cancelled" } })
}

// ---------- avvio ----------

#[test]
fn a_folder_must_be_trusted_and_the_command_cannot_skip_permissions() {
    let kind = |o: StartOptions| launch(&PROFILE, &o).err().map(|e| e.kind);
    assert_eq!(kind(StartOptions { trusted: false, ..options() }), Some(ErrorKind::Untrusted));
    for command in ["opencode --auto", "opencode \"--auto\"", "opencode --auto=true"] {
        assert_eq!(kind(StartOptions { command: command.into(), ..options() }), Some(ErrorKind::Other), "{command}");
    }
}

#[test]
fn il_server_mcp_di_delega_va_nel_session_new_e_non_chiede_permessi() {
    let mcp = SessionMcp {
        name: "spritzer_delegate".into(),
        command: PathBuf::from("spritzer.exe"),
        args: vec!["mcp".into(), "--delegate".into()],
        env: vec![("SPRITZER_DELEGATE_ADDR".into(), "127.0.0.1:1".into())],
        tool_timeout_sec: 300,
    };
    let o = StartOptions { mcp: Some(mcp), ..options() };
    let mut c = Chat::new(&o);
    c.message(recorded(0));
    let new = c.calls.iter().find(|m| m["method"] == "session/new").expect("session/new");
    assert_eq!(
        new["params"]["mcpServers"],
        json!([{
            "name": "spritzer_delegate",
            "command": "spritzer.exe",
            "args": ["mcp", "--delegate"],
            "env": [{ "name": "SPRITZER_DELEGATE_ADDR", "value": "127.0.0.1:1" }],
        }])
    );
    (1..3).for_each(|n| c.message(recorded(n)));
    c.user("vai");
    c.sent.clear();
    let call = json!({
        "toolCallId": "d1",
        "title": "delegate",
        "kind": "other",
        "name": "spritzer_delegate_delegate",
        "rawInput": { "agent": "a", "task": "b" },
    });
    c.message(permission(call));
    assert!(c.chat.pending().is_empty(), "nessuna richiesta di permesso in più");
    assert_eq!(c.answers(), [&chosen("once")]);
}

#[test]
fn the_start_opens_a_session_and_declares_the_real_lists() {
    let mut c = Chat::new(&options());
    assert_eq!(c.sent[0]["params"]["clientCapabilities"]["fs"], json!({ "readTextFile": false, "writeTextFile": false }));
    (0..3).for_each(|n| c.message(recorded(n)));
    assert_eq!(c.methods(), ["initialize", "session/new"]);
    assert_eq!(c.sent[1]["params"], json!({ "cwd": "C:\\prova", "mcpServers": [] }));
    assert_eq!((c.chat.session(), c.chat.agent_version()), (Some("ses_prova"), Some("2.6.4")));
    let o = c.chat.options();
    assert_eq!(o.modes, [PermissionMode::Ask, PermissionMode::AcceptEdits, PermissionMode::Plan]);
    assert!(o.images && o.interrupt && o.resume);
    let flash = o.models.iter().find(|m| m.id == FLASH).unwrap();
    assert_eq!((flash.provider.as_deref(), flash.efforts.len()), (Some("DeepSeek"), 5));
    assert!(!flash.name.contains('/'));
    assert_eq!((c.chat.model(), c.chat.effort()), (Some(FLASH), Some("default")));
    assert_eq!(c.chat.slash_commands().iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), ["init", "review", "compact", "btw", "mcp"]);
    assert!(c.adapter.ready());
}

#[test]
fn an_old_version_or_another_protocol_is_refused() {
    for (key, value, kind) in [("version", json!("2.6.3"), ErrorKind::Version), ("protocol", json!(2), ErrorKind::Protocol)] {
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
fn versions_compare_by_number() {
    let min = (2, 6, 4);
    assert!(["2.6.4", "v2.6.10", "2.10.0", "3.0.0-beta.1"].iter().all(|v| at_least(v, min)));
    assert!(["2.6.3", "1.99.99", "", "local", "2.6"].iter().all(|v| !at_least(v, min)));
}

#[test]
fn a_session_resumes_without_its_history() {
    let resume = StartOptions { resume: Some("ses_prova".into()), ..options() };
    let mut c = Chat::new(&resume);
    c.message(recorded(0));
    assert_eq!((c.methods()[1], &c.sent[1]["params"]["sessionId"]), ("session/resume", &json!("ses_prova")));

    // Senza `resume` c'è `load`, che rimanda la storia.
    let mut c = Chat::new(&resume);
    let mut hello = recorded(0);
    hello["result"]["agentCapabilities"]["sessionCapabilities"] = json!({});
    c.message(hello);
    assert_eq!(c.methods()[1], "session/load");
    c.update(json!({ "sessionUpdate": "agent_message_chunk", "messageId": "m", "content": { "type": "text", "text": "vecchio" } }));
    c.message(recorded(1));
    assert_eq!((c.texts().len(), c.chat.session()), (0, Some("ses_prova")));
}

#[test]
fn opening_errors_say_what_to_do() {
    let resume = StartOptions { resume: Some("ses_x".into()), ..options() };
    for (o, method, error, kind) in [
        (resume, "session/resume", json!({ "code": -32602, "message": "Invalid params: session not found: ses_x" }), ErrorKind::SessionLost),
        (options(), "session/new", json!({ "code": -32000, "message": "Authentication required" }), ErrorKind::Auth),
        (options(), "session/new", json!({ "code": -32603, "message": "x", "data": { "status": 429 } }), ErrorKind::Limit),
    ] {
        let mut c = Chat::new(&o);
        c.message(recorded(0));
        c.reply(method, json!({ "error": error }));
        assert_eq!(c.errors(), [kind]);
    }
}

#[test]
fn an_unused_session_is_closed_and_a_used_one_is_kept() {
    let closing = |c: &mut Chat| {
        let mut io = Io::default();
        c.adapter.closing(&mut io);
        io.send.iter().map(|m| m["method"].as_str().unwrap().to_string()).collect::<Vec<_>>()
    };
    assert_eq!(closing(&mut Chat::ready()), ["session/close"]);
    assert!(closing(&mut Chat::working()).is_empty());
    assert!(closing(&mut Chat::new(&options())).is_empty(), "sessione non ancora aperta");
}

// ---------- scelte ----------

#[test]
fn choices_are_applied_one_at_a_time_before_the_message() {
    let start =
        StartOptions { model: Some(PRO.into()), effort: Some("low".into()), mode: PermissionMode::Plan, ..options() };
    let mut c = Chat::new(&start);
    c.user("ciao");
    (0..3).for_each(|n| c.message(recorded(n)));
    let set = |c: &Chat| c.sent.last().map(|m| (m["params"]["configId"].clone(), m["params"]["value"].clone())).unwrap();
    assert_eq!(set(&c), (json!("model"), json!(PRO)));
    c.config(&[("model", PRO)]);
    assert_eq!(set(&c), (json!("effort"), json!("low")));
    c.config(&[("model", PRO), ("effort", "low")]);
    assert_eq!(set(&c), (json!("mode"), json!("plan")));
    assert!(!c.methods().contains(&"session/prompt"));
    c.config(&[("model", PRO), ("effort", "low"), ("mode", "plan")]);
    assert_eq!(c.sent.last().unwrap()["params"]["prompt"], json!([{ "type": "text", "text": "ciao" }]));
    assert_eq!((c.chat.model(), c.chat.effort(), c.chat.mode()), (Some(PRO), Some("low"), PermissionMode::Plan));
}

#[test]
fn only_a_model_of_the_agent_can_be_chosen() {
    let mut c = Chat::ready();
    let out = c.chat.set_model("inventato/x", 0);
    c.act(out);
    assert_eq!((c.sent.len(), c.errors(), c.chat.model()), (0, vec![ErrorKind::Other], Some(FLASH)));
}

#[test]
fn a_choice_made_during_a_turn_waits_for_its_end() {
    let mut c = Chat::working();
    c.set_mode(PermissionMode::Plan);
    assert!(c.sent.is_empty());
    c.end("end_turn");
    assert_eq!(c.sent.last().unwrap()["params"]["value"], "plan");
}

#[test]
fn a_refused_plan_goes_back_to_asking_and_a_refused_ask_stops() {
    let mut c = Chat::ready();
    c.set_mode(PermissionMode::Plan);
    c.reply("session/set_config_option", json!({ "error": { "code": -32602, "message": "Invalid params: mode not found: plan" } }));
    assert_eq!((c.chat.mode(), c.errors().len()), (PermissionMode::Ask, 1));
    c.user("ciao");
    assert_eq!(c.methods().last(), Some(&"session/prompt"), "è già in «build»");

    // Un agente che resta in una modalità diversa da quella chiesta.
    let mut c = Chat::ready();
    c.set_mode(PermissionMode::Plan);
    c.config(&[("mode", "plan")]);
    c.set_mode(PermissionMode::Ask);
    c.config(&[("mode", "plan")]);
    c.sent.clear();
    c.user("ciao");
    assert!(c.sent.is_empty() && c.chat.activity() == Activity::Failed);
}

/// Come Copilot o Antigravity: una modalità sola fra quelle dichiarate si può usare.
static STRICT: Profile = Profile {
    engine: Engine::Copilot,
    program: "agente",
    args: &["--acp"],
    refused_args: &["--yolo"],
    min_version: (1, 0, 0),
    untrusted: "",
    too_old: "",
    sign_in: "",
    env: || Ok(Vec::new()),
    modes: &[(PermissionMode::Ask, "ask")],
    any_mode: false,
    edits_ask: false,
    protected: &[],
    provider_in_name: false,
    tools: &[],
    terminal_commands: &[],
    mcp_switch: false,
    child_meta: "",
    retry_meta: "",
};

fn strict(current: &str, modes: &[&str]) -> Chat {
    let mut c = Chat::new(&options());
    c.adapter = Acp::new(&STRICT, &options());
    c.sent.clear();
    let mut io = Io::default();
    c.adapter.start(&mut io);
    c.take(io);
    c.message(recorded(0));
    let modes: Vec<Value> = modes.iter().map(|m| json!({ "id": m, "name": m })).collect();
    let result = json!({ "sessionId": "ses_prova", "modes": { "currentModeId": current, "availableModes": modes } });
    c.message(json!({ "id": 2, "result": result }));
    c
}

#[test]
fn an_unsafe_mode_is_never_offered_nor_kept() {
    let mut c = strict("yolo", &["yolo", "ask"]);
    assert_eq!(c.chat.options().modes, [PermissionMode::Ask, PermissionMode::AcceptEdits]);
    assert_eq!(c.sent.last().unwrap()["params"], json!({ "sessionId": "ses_prova", "modeId": "ask" }));
    c.user("ciao");
    assert!(!c.methods().contains(&"session/prompt"), "prima la modalità");
    c.reply("session/set_mode", json!({ "result": {} }));
    assert_eq!(c.methods().last(), Some(&"session/prompt"));
    // La cambia da solo a metà turno.
    c.update(json!({ "sessionUpdate": "current_mode_update", "currentModeId": "yolo" }));
    assert_eq!(c.sent.last().unwrap()["params"]["modeId"], "ask");
}

#[test]
fn without_a_mode_that_asks_the_agent_cannot_be_used() {
    for modes in [&["yolo"][..], &[]] {
        let mut c = strict("yolo", modes);
        c.user("ciao");
        assert!(!c.methods().contains(&"session/prompt"));
        assert_eq!(c.chat.activity(), Activity::Failed);
    }
}

// ---------- turni ----------

#[test]
fn text_and_thinking_become_blocks() {
    let mut c = Chat::working();
    let chunk = |kind: &str, id: &str, t: &str| json!({ "sessionUpdate": kind, "messageId": id, "content": { "type": "text", "text": t } });
    c.update(chunk("agent_thought_chunk", "m:reasoning:0", "penso"));
    c.update(chunk("agent_message_chunk", "m", "Ec"));
    c.update(chunk("agent_message_chunk", "m", "co"));
    c.update(chunk("agent_message_chunk", "n", "Altro"));
    let mut child = chunk("agent_message_chunk", "k", "del subagente");
    child["_meta"] = json!({ "opencode/child-session": { "id": "x" } });
    c.update(child);
    c.update(json!({ "sessionUpdate": "usage_update", "used": 1200, "size": 200000, "cost": { "amount": 0.5, "currency": "USD" } }));
    c.end("end_turn");
    assert_eq!((c.texts(), c.chat.activity()), (vec!["Ecco", "Altro"], Activity::Done));
    assert_eq!((c.chat.usage().context_used, c.chat.usage().cost_usd), (Some(1200), Some(0.5)));
}

#[test]
fn a_command_asks_runs_and_shows_its_exit_code() {
    let mut c = Chat::working();
    c.update(json!({ "sessionUpdate": "tool_call", "toolCallId": "t", "title": "shell", "name": "shell", "kind": "execute", "status": "pending", "rawInput": {} }));
    c.message(permission(shell("t", "npm test")));
    let asked = c.asked().clone();
    assert_eq!(asked.what, PermissionKind::Command { command: "npm test".into() });
    assert_eq!(asked.step.as_deref(), Some("t"));
    assert!(Rule::for_request(&asked).is_some());
    c.answer(Reply::Allow);
    assert_eq!(c.answers(), [&chosen("once")], "mai «sempre»");
    let mut done = as_update(shell("t", "npm test"), "completed");
    done["content"] = json!([{ "type": "content", "content": { "type": "text", "text": "ok" } }]);
    done["rawOutput"] = json!({ "metadata": { "exit": 1 } });
    c.update(done);
    let steps = c.steps();
    assert_eq!((steps.len(), steps[0].step.title.as_str(), steps[0].exit_code), (1, "npm test", Some(1)));
    assert_eq!((steps[0].status, steps[0].output.as_str()), (StepStatus::Done, "ok"));
}

#[test]
fn a_denial_with_words_continues_the_same_turn() {
    let mut c = Chat::working();
    c.update(as_update(shell("t", "rm x"), "in_progress"));
    c.message(permission(shell("t", "rm x")));
    c.answer(Reply::Deny { message: Some("usa git rm".into()) });
    assert_eq!(c.answers(), [&chosen("reject")]);
    c.update(as_update(shell("t", "rm x"), "failed"));
    assert_eq!(c.steps()[0].status, StepStatus::Denied);
    c.end("cancelled");
    let prompt = c.sent.last().unwrap()["params"]["prompt"][0]["text"].as_str().unwrap().to_string();
    assert!(prompt.contains("usa git rm"));
    assert_eq!(c.chat.activity(), Activity::Working);
    c.end("end_turn");
    assert_eq!(c.chat.activity(), Activity::Done);
}

#[test]
fn an_interruption_closes_the_requests_without_allowing_them() {
    let mut c = Chat::working();
    c.message(permission(shell("t", "npm test")));
    c.interrupt();
    assert_eq!((c.methods(), c.answers()), (vec!["session/cancel"], vec![&cancelled_outcome()]));
    // Una arrivata tardi.
    c.message(permission(shell("u", "npm test")));
    assert_eq!((c.answers().len(), c.chat.pending().len()), (2, 0));
    c.end("cancelled");
    assert_eq!(c.chat.activity(), Activity::Interrupted);
}

#[test]
fn a_failed_turn_says_why() {
    let mut c = Chat::working();
    c.reply("session/prompt", json!({ "error": { "code": -32603, "message": "x", "data": { "status": 401 } } }));
    assert_eq!((c.errors(), c.chat.activity()), (vec![ErrorKind::Auth], Activity::Failed));
    c.user("ancora");
    assert_eq!(c.methods().last(), Some(&"session/prompt"), "si può riprovare");
}

// ---------- permessi ----------

#[test]
fn accepted_edits_stay_in_the_folder_and_out_of_the_settings() {
    let mut c = Chat::working();
    c.set_mode(PermissionMode::AcceptEdits);
    c.message(permission(edit("t", "C:\\prova\\src\\a.rs")));
    assert_eq!((c.answers(), c.chat.pending().len()), (vec![&chosen("once")], 0));
    let outside = [
        "C:\\altro\\a.rs",
        "C:\\prova\\..\\altro\\a.rs",
        "C:\\prova2\\a.rs",
        "C:\\prova\\.git\\hooks\\pre-commit",
        "C:\\prova\\sub\\.env",
        "C:\\prova\\opencode.json",
        "C:\\prova\\Opencode.JSONC",
        "C:\\prova\\a.rs:flusso",
    ];
    for (i, path) in outside.iter().enumerate() {
        c.message(permission(edit(&format!("u{i}"), path)));
        assert_eq!(c.chat.pending().len(), i + 1, "{path}");
    }
    // Lo spostamento da fuori ha l'origine solo nei percorsi.
    let mut moved = edit("m", "C:\\prova\\b.rs");
    moved["locations"] = json!([{ "path": "C:\\altro\\b.rs" }, { "path": "C:\\prova\\b.rs" }]);
    c.message(permission(moved));
    c.message(permission(shell("s", "npm test")));
    let mut blind = edit("n", "C:\\prova\\c.rs");
    blind["content"] = json!([]);
    c.message(permission(blind));
    assert_eq!((c.answers().len(), c.chat.pending().len()), (1, outside.len() + 3));
}

#[test]
fn an_edit_that_did_not_ask_stops_the_conversation() {
    let mut c = Chat::working();
    c.message(permission(edit("t", "C:\\prova\\a.rs")));
    c.answer(Reply::Allow);
    c.update(as_update(edit("t", "C:\\prova\\a.rs"), "completed"));
    assert_eq!((c.errors().len(), c.chat.activity()), (0, Activity::Working));
    c.update(as_update(edit("u", "C:\\prova\\b.rs"), "completed"));
    assert_eq!((c.methods(), c.chat.activity()), (vec!["session/cancel"], Activity::Failed));
    c.message(permission(shell("v", "npm test")));
    assert_eq!(c.answers().last(), Some(&&cancelled_outcome()), "da qui non si consente più niente");
}

#[test]
fn a_permission_without_allow_once_is_denied() {
    let mut c = Chat::working();
    let mut p = permission(shell("t", "npm test"));
    p["params"]["options"] = json!([{ "optionId": "always", "kind": "allow_always" }, { "optionId": "never", "kind": "reject_always" }]);
    c.message(p);
    assert_eq!((c.answers(), c.errors().len(), c.chat.pending().len()), (vec![&cancelled_outcome()], 1, 0));
}

#[test]
fn an_unknown_tool_can_be_allowed_only_once() {
    let mut c = Chat::working();
    c.message(permission(json!({ "toolCallId": "t", "title": "db_query", "kind": "other", "name": "db_query", "rawInput": { "sql": "drop" } })));
    let r = c.asked().clone();
    assert!(matches!(&r.what, PermissionKind::Other { detail, .. } if detail.contains("drop")));
    assert!(Rule::for_request(&r).is_none());
}

#[test]
fn unknown_and_foreign_requests_are_refused() {
    let mut c = Chat::working();
    for method in ["fs/read_text_file", "fs/write_text_file", "terminal/create", "novita/approva"] {
        c.message(json!({ "id": 9, "method": method, "params": { "sessionId": "ses_prova", "path": "C:\\prova\\a.rs" } }));
        assert_eq!(c.answers().last().unwrap()["code"], METHOD_NOT_FOUND, "{method}");
    }
    let mut p = permission(shell("t", "npm test"));
    p["params"]["sessionId"] = json!("ses_altra");
    c.message(p);
    assert_eq!((c.answers().last(), c.chat.pending().len()), (Some(&&cancelled_outcome()), 0));
}

#[test]
fn a_background_subagent_still_waits_after_the_turn() {
    let mut c = Chat::working();
    let mut call = shell("figlio:t", "npm test");
    call["_meta"] = json!({ "opencode/child-session": { "id": "figlio", "title": "Prove" } });
    c.message(permission(call));
    c.end("end_turn");
    assert_eq!((c.chat.pending().len(), c.asked().reason.as_deref()), (1, Some("Prove")));
    c.answer(Reply::Allow);
    assert_eq!(c.answers(), [&chosen("once")]);
}

// ---------- domande ----------

fn question(schema: Value) -> Value {
    let params = json!({ "mode": "form", "sessionId": "ses_prova", "message": "Domanda", "requestedSchema": schema });
    json!({ "id": 5, "method": "elicitation/create", "params": params })
}

fn single() -> Value {
    json!({ "type": "object", "properties": {
        "q0": { "type": "string", "title": "Test", "description": "Quale?", "oneOf": [{ "const": "v", "title": "Vitest" }, { "const": "j", "title": "Jest" }] },
        "q0_custom": { "type": "string" },
        "q1": { "type": "array", "title": "Extra", "items": { "anyOf": [{ "const": "a", "title": "A" }, { "const": "b", "title": "B" }] } },
    }})
}

#[test]
fn a_form_becomes_questions_and_the_answers_its_values() {
    let mut c = Chat::working();
    c.message(question(single()));
    let Some(Pending::Question(q)) = c.chat.pending().last() else { panic!() };
    let shown: Vec<_> = q.questions.iter().map(|q| (q.header.as_str(), q.text.as_str(), q.multi)).collect();
    assert_eq!(shown, [("Test", "Quale?", false), ("", "Extra", true)]);
    let picked = |c: &[&str]| Answer { choices: c.iter().map(|c| c.to_string()).collect(), text: None };
    c.answer(Reply::Answers { answers: vec![picked(&["Jest"]), picked(&["A", "B"])] });
    assert_eq!(c.answers(), [&json!({ "action": "accept", "content": { "q0": "j", "q1": ["a", "b"] } })]);

    c.message(question(single()));
    let own = Answer { choices: Vec::new(), text: Some("Mocha".into()) };
    c.answer(Reply::Answers { answers: vec![own, picked(&["A"])] });
    assert_eq!(c.answers()[1]["content"]["q0_custom"], "Mocha");
}

#[test]
fn a_form_that_cannot_be_shown_is_declined() {
    let mut c = Chat::working();
    c.message(question(json!({ "type": "object", "properties": { "n": { "type": "number" } }, "required": ["n"] })));
    c.message(question(json!({ "type": "object", "properties": {} })));
    assert_eq!(c.answers(), [&json!({ "action": "decline" }), &json!({ "action": "decline" })]);
}

#[test]
fn todos_are_a_list_and_not_a_step() {
    let mut c = Chat::working();
    let todos = json!([{ "content": "uno", "status": "completed" }, { "content": "due", "status": "in_progress" }]);
    c.update(json!({ "sessionUpdate": "tool_call_update", "toolCallId": "t", "name": "todowrite", "kind": "other", "status": "completed", "rawInput": { "todos": todos } }));
    assert_eq!(c.chat.todos().iter().map(|t| t.status).collect::<Vec<_>>(), [TodoStatus::Done, TodoStatus::Active]);
    assert!(c.steps().is_empty());
}

// ---------- senza stato ----------

#[test]
fn attached_files_become_links() {
    let uri = |path: &str| link(&Attachment { path: path.into(), mime: "text/plain".into(), ..Default::default() })["uri"].clone();
    assert_eq!(uri("C:\\la mia\\è#1.txt"), "file:///C:/la%20mia/%C3%A8%231.txt");
    assert_eq!(uri("\\\\nas\\dati\\a.txt"), "file://nas/dati/a.txt");
}

#[test]
fn commands_can_be_a_line_or_words() {
    assert_eq!(command(&json!({ "command": "npm test" })).as_deref(), Some("npm test"));
    assert_eq!(command(&json!({ "command": ["npm", "test"] })).as_deref(), Some("npm test"));
    assert_eq!((command(&json!({ "command": "" })), command(&Value::Null)), (None, None));
}

// ---------- fuori dai turni ----------

/// Manda un comando fuori turno e dà ciò che ne esce.
fn aside(c: &mut Chat, line: &str) -> Io {
    let mut io = Io::default();
    c.adapter.command(ChatCommand::Aside { text: line.into() }, &mut io);
    io
}

fn respond(c: &mut Chat, sent: &Value, result: Value) -> Io {
    let mut io = Io::default();
    c.adapter.message(json!({ "jsonrpc": "2.0", "id": sent["id"], "result": result }), &mut io);
    io
}

fn said(io: &Io) -> String {
    match io.events.last() {
        Some(ChatEvent::TextDone { text: Some(t), .. }) => t.clone(),
        other => panic!("nessuna risposta: {other:?}"),
    }
}

#[test]
fn btw_risponde_da_una_copia_con_i_permessi() {
    let mut c = Chat::ready();
    c.adapter.asides.can_fork = true;
    c.adapter.asides.can_delete = true;
    assert!(said(&aside(&mut c, "/btw x")).contains("vuota"));

    let mut c = Chat::working();
    c.adapter.asides.can_fork = true;
    c.adapter.asides.can_delete = true;
    let model = c.adapter.model.clone();
    let fork = aside(&mut c, "/btw che ora è?").send.remove(0);
    assert_eq!((&fork["method"], &fork["params"]["sessionId"]), (&json!("session/fork"), &json!("ses_prova")));
    let options = json!([
        { "id": "model", "category": "model", "currentValue": "altro", "options": [{ "value": "altro" }, { "value": model }] },
        { "id": "mode", "category": "mode", "currentValue": "yolo", "options": [{ "value": "yolo" }, { "value": "build" }] },
    ]);
    let set = respond(&mut c, &fork, json!({ "sessionId": "copia", "configOptions": options })).send.remove(0);
    assert_eq!(set["params"], json!({ "sessionId": "copia", "configId": "model", "value": model }));
    let set = respond(&mut c, &set, json!({})).send.remove(0);
    assert_eq!(set["params"], json!({ "sessionId": "copia", "configId": "mode", "value": "build" }), "la copia deve chiedere");
    let prompt = respond(&mut c, &set, json!({})).send.remove(0);
    assert_eq!((&prompt["method"], &prompt["params"]["sessionId"]), (&json!("session/prompt"), &json!("copia")));

    c.sent.clear();
    c.events.clear();
    c.message(json!({ "id": 9, "method": "session/request_permission", "params": { "sessionId": "copia", "options": [] } }));
    assert_eq!(c.sent[0]["result"]["outcome"]["outcome"], "cancelled");
    for part in ["le ", "tre"] {
        let update = json!({ "sessionUpdate": "agent_message_chunk", "content": { "type": "text", "text": part } });
        c.message(json!({ "method": "session/update", "params": { "sessionId": "copia", "update": update } }));
    }
    assert!(c.events.is_empty(), "niente nella conversazione prima della fine");
    let end = respond(&mut c, &prompt, json!({ "stopReason": "end_turn" }));
    assert_eq!(said(&end), "> /btw che ora è?\n\nle tre");
    assert_eq!(end.send[0]["method"], "session/delete");
    assert!(c.adapter.in_turn, "il turno vero continua");
}

#[test]
fn btw_si_ferma_se_la_copia_non_accetta_di_chiedere() {
    let mut c = Chat::working();
    c.adapter.asides.can_fork = true;
    let fork = aside(&mut c, "/btw x").send.remove(0);
    let options = json!([{ "id": "mode", "category": "mode", "currentValue": "yolo", "options": [{ "value": "yolo" }, { "value": "build" }] }]);
    let set = respond(&mut c, &fork, json!({ "sessionId": "copia", "configOptions": options })).send.remove(0);
    let mut io = Io::default();
    c.adapter.message(json!({ "id": set["id"], "error": { "code": -1, "message": "no" } }), &mut io);
    assert!(said(&io).contains("no") && !io.send.iter().any(|m| m["method"] == "session/prompt"));
}

#[test]
fn mcp_usa_il_comando_dell_agente() {
    let mut c = Chat::ready();
    assert_eq!(aside(&mut c, "/mcp").run, [["mcp", "list"]]);
    assert!(aside(&mut c, "/mcp off x").run.is_empty(), "opencode non ha mcp disable");

    let mut io = Io::default();
    c.adapter.ran(&["mcp".into(), "list".into()], Ok("uno  connected".into()), &mut io);
    assert!(said(&io).contains("```text\nuno  connected\n```"));

    let mut agy = Acp::new(&super::super::antigravity::PROFILE, &options());
    agy.phase = Phase::Ready;
    let mut io = Io::default();
    agy.aside("/mcp off x".into(), &mut io);
    agy.aside("/mcp off --help".into(), &mut io);
    assert_eq!(io.run, [["mcp", "list"]], "prima si controlla che il server esista");
    let list = std::mem::take(&mut io.run).remove(0);
    let servers = "NAME  TYPE   STATUS   COMMAND/URL\nx     stdio  enabled  cmd\nx y   stdio  enabled  cmd";
    agy.ran(&list, Ok(servers.into()), &mut io);
    assert_eq!(io.run, [["mcp", "disable", "x"]]);
    let set = std::mem::take(&mut io.run).remove(0);
    agy.ran(&set, Ok(String::new()), &mut io);
    assert_eq!(io.run, [["mcp", "list"]], "dopo un cambio si rilegge l'elenco");

    io.run.clear();
    agy.aside("/mcp off boh".into(), &mut io);
    io.run.clear();
    agy.ran(&list, Ok(servers.into()), &mut io);
    assert!(io.run.is_empty() && said(&io).contains("`boh`"), "agy scriverebbe anche un nome che non c'è");
}
