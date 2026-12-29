//! Prove dell'adattatore di Codex. `codex-avvio.jsonl` è la presentazione vera della 0.179.0,
//! accorciata e ripulita; `codex-turni.jsonl` è scritta a mano e controllata con lo schema di quella
//! versione (`codex app-server generate-json-schema`): le righe che cominciano con `>` sono i comandi
//! della conversazione, le altre i messaggi dell'agente.

use super::*;
use crate::entity::chat::{Activity, Attachment, Conversation, EntryKind, Outcome, Pending, Rule, StepState};
use std::path::PathBuf;

const AVVIO: &str = include_str!("../../../../tests/fixtures/chat/codex-avvio.jsonl");
const TURNI: &str = include_str!("../../../../tests/fixtures/chat/codex-turni.jsonl");
const THREAD: &str = "01a2b71a-0000-7000-8000-000000000001";

fn options() -> StartOptions {
    StartOptions { cwd: "C:\\prova".into(), trusted: true, ..Default::default() }
}

/// Adattatore e conversazione insieme, come nell'app.
struct Chat {
    adapter: Codex,
    chat: Conversation,
    /// Righe mandate all'agente e non ancora guardate.
    sent: Vec<Value>,
    events: Vec<ChatEvent>,
}

impl Chat {
    fn new(options: &StartOptions) -> Self {
        let mut c = Self { adapter: Codex::new(options), chat: Conversation::new(options.mode), sent: Vec::new(), events: Vec::new() };
        let mut io = Io::default();
        c.adapter.start(&mut io);
        c.take(io);
        c
    }

    /// Conversazione dopo la presentazione vera, con le righe mandate fin lì già tolte.
    fn ready_with(options: &StartOptions) -> Self {
        let mut c = Self::new(options);
        c.lines(AVVIO);
        c.sent.clear();
        c.events.clear();
        c
    }

    fn ready() -> Self {
        Self::ready_with(&options())
    }

    /// Turno `t1` in corso.
    fn working() -> Self {
        let mut c = Self::ready();
        c.user("via");
        c.note("turn/started", json!({ "turn": { "id": "t1" } }));
        c.sent.clear();
        c.events.clear();
        c
    }

    fn take(&mut self, io: Io) {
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

    fn note(&mut self, method: &str, mut params: Value) {
        if params["threadId"].is_null() {
            params["threadId"] = THREAD.into();
        }
        self.message(json!({ "method": method, "params": params }));
    }

    fn request(&mut self, id: u32, method: &str, mut params: Value) {
        if params["threadId"].is_null() {
            params["threadId"] = THREAD.into();
        }
        self.message(json!({ "id": id, "method": method, "params": params }));
    }

    fn user(&mut self, text: &str) {
        let out = self.chat.send(UserMessage::text(text), 0);
        self.act(out);
    }

    fn answer(&mut self, id: &str, reply: Reply) {
        let out = self.chat.answer(id, reply, None, 0);
        assert!(!out.commands.is_empty(), "risposta non accettata a {id}");
        self.act(out);
    }

    fn lines(&mut self, recording: &str) {
        for line in recording.lines() {
            let Some(cmd) = line.strip_prefix("> ") else {
                self.message(serde_json::from_str(line).unwrap());
                continue;
            };
            match serde_json::from_str(cmd).unwrap() {
                ChatCommand::Send { message } => self.user(&message.text),
                ChatCommand::Answer { id, reply } => self.answer(&id, reply),
                ChatCommand::Interrupt => {
                    let out = self.chat.interrupt();
                    self.act(out);
                }
                other => panic!("{other:?}"),
            }
        }
    }

    /// Ultima richiesta mandata con quel metodo.
    fn asked(&self, method: &str) -> &Value {
        let found = self.sent.iter().rev().find(|m| m["method"] == method);
        found.unwrap_or_else(|| panic!("nessuna richiesta {method}: {:?}", self.sent))
    }

    fn fail(&mut self, method: &str, why: &str) {
        let id = self.asked(method)["id"].clone();
        self.message(json!({ "id": id, "error": { "code": -32600, "message": why } }));
    }

    /// Risposta mandata alla richiesta `id` di Codex.
    fn reply_to(&self, id: u32) -> &Value {
        let found = self.sent.iter().find(|m| m["id"] == id && m["method"].is_null());
        found.unwrap_or_else(|| panic!("nessuna risposta a {id}: {:?}", self.sent))
    }

    fn steps(&self) -> Vec<&StepState> {
        self.chat.entries().iter().filter_map(|e| if let EntryKind::Step(s) = &e.kind { Some(s) } else { None }).collect()
    }

    fn errors(&self) -> Vec<&ChatError> {
        self.events.iter().filter_map(|e| if let ChatEvent::Error { error } = e { Some(error) } else { None }).collect()
    }

    fn permission(&self) -> &PermissionRequest {
        match self.chat.pending() {
            [Pending::Permission(r)] => r,
            other => panic!("{other:?}"),
        }
    }
}

// ---------- avvio ----------

#[test]
fn an_untrusted_folder_never_starts() {
    let e = launch(&StartOptions { trusted: false, ..options() }).err().unwrap();
    assert_eq!(e.kind, ErrorKind::Untrusted);
    let (l, _) = launch(&StartOptions { command: "codex --x".into(), ..options() }).unwrap();
    assert_eq!((l.command.as_str(), l.args.as_slice()), ("codex --x", &["app-server".to_string()][..]));
    assert_eq!(launch(&options()).unwrap().0.command, "codex");
}

#[test]
fn startup_declares_models_modes_and_skills() {
    let mut c = Chat::new(&options());
    assert!(!c.adapter.ready());
    c.lines(AVVIO);
    assert!(c.adapter.ready());
    let start = &c.asked("thread/start")["params"];
    assert_eq!((&start["approvalPolicy"], &start["approvalsReviewer"], &start["sandbox"]), (&json!("untrusted"), &json!("user"), &json!("read-only")));
    let o = c.chat.options();
    assert_eq!(o.models.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), ["gpt-6.3-astra", "gpt-5.5"]);
    assert_eq!(o.models[0].default_effort.as_deref(), Some("low"));
    assert_eq!(o.models[1].efforts.last().unwrap().id, "xhigh");
    assert_eq!(o.modes, [PermissionMode::Ask, PermissionMode::Plan, PermissionMode::Auto]);
    assert_eq!((c.chat.model(), c.chat.agent_version()), (Some("gpt-6.3-astra"), Some("0.179.0")));
    assert_eq!(c.chat.session(), None, "un thread senza turni non si riprende");
    let shown: Vec<_> = c.chat.slash_commands().iter().filter(|c| !c.terminal).map(|c| (c.name.as_str(), c.skill)).collect();
    assert_eq!(shown, [("rivedi", true), ("compact", false), ("review", false), ("init", false), ("btw", false), ("mcp", false), ("skills", false)], "le skill spente non ci sono");
    assert!(c.errors().is_empty());
}

#[test]
fn old_or_unknown_versions_are_refused() {
    for (v, ok) in [("0.179.0", true), ("0.180.0-alpha.1", true), ("1.0.0", true), ("0.178.9", false), ("0.0.0", false), ("", false), ("x", false)] {
        assert_eq!(is_supported(v), ok, "{v:?}");
    }
    let mut c = Chat::new(&options());
    c.user("ciao");
    c.message(json!({ "id": 1, "result": { "userAgent": "spritzer/0.100.0 (Windows)" } }));
    assert_eq!(c.errors()[0].kind, ErrorKind::Version);
    assert!(c.errors()[0].detail.as_ref().unwrap().contains("0.100.0"));
    assert_eq!(c.chat.activity(), Activity::Failed, "il messaggio in attesa non resta appeso");
    assert_eq!(c.sent.len(), 1, "dopo la presentazione non si manda altro");

    let mut c = Chat::new(&options());
    let mut io = Io::default();
    c.adapter.exited("error: unrecognized subcommand 'app-server'", &mut io);
    c.take(io);
    assert_eq!(c.errors()[0].kind, ErrorKind::Version);
}

#[test]
fn a_thread_without_controls_is_refused() {
    let unsafe_values = [
        ("approvalPolicy", json!("never")),
        ("approvalPolicy", json!({ "granular": {} })),
        ("approvalsReviewer", json!("auto_review")),
        ("sandbox", json!({ "type": "dangerFullAccess" })),
        ("sandbox", json!({ "type": "externalSandbox" })),
        ("sandbox", Value::Null),
    ];
    for (field, value) in unsafe_values {
        let mut c = Chat::new(&options());
        for line in AVVIO.lines() {
            let mut msg: Value = serde_json::from_str(line).unwrap();
            if msg["id"] == 3 {
                msg["result"][field] = value.clone();
            }
            c.message(msg);
        }
        assert_eq!(c.errors().len(), 1, "{field} {value}");
        c.sent.clear();
        c.user("ciao");
        assert!(c.sent.is_empty() && c.chat.activity() == Activity::Failed, "{field} {value}");
    }
}

#[test]
fn losing_the_controls_during_a_turn_stops_it() {
    let mut c = Chat::working();
    let safe = json!({ "approvalPolicy": "on-request", "approvalsReviewer": "user", "sandboxPolicy": { "type": "workspaceWrite" } });
    c.note("thread/settings/updated", json!({ "threadSettings": safe }));
    assert!(c.errors().is_empty());
    let mut bad = safe;
    bad["approvalPolicy"] = "never".into();
    c.note("thread/settings/updated", json!({ "threadSettings": bad }));
    assert_eq!(c.errors().len(), 1);
    assert_eq!(c.asked("turn/interrupt")["params"]["turnId"], "t1");
    c.request(9, "item/commandExecution/requestApproval", json!({ "command": "dir", "kind": "command" }));
    assert!(c.reply_to(9)["error"].is_object());
}

#[test]
fn a_lost_session_is_told_apart() {
    let mut c = Chat::new(&StartOptions { resume: Some("vecchia".into()), ..options() });
    for line in AVVIO.lines().take(2) {
        c.message(serde_json::from_str(line).unwrap());
    }
    let resume = &c.asked("thread/resume")["params"];
    assert_eq!((&resume["threadId"], &resume["sandbox"], &resume["approvalPolicy"]), (&json!("vecchia"), &json!("read-only"), &json!("untrusted")));
    c.fail("thread/resume", "no rollout found for thread id vecchia");
    assert_eq!(c.errors()[0].kind, ErrorKind::SessionLost);
}

#[test]
fn a_resumed_session_is_known_at_once() {
    let c = Chat::ready_with(&StartOptions { resume: Some(THREAD.into()), ..options() });
    assert_eq!(c.chat.session(), Some(THREAD));
}

// ---------- modalità, modelli e livelli ----------

#[test]
fn every_turn_carries_its_controls() {
    let cases = [
        (PermissionMode::Ask, "untrusted", "workspaceWrite", "default"),
        (PermissionMode::Plan, "on-request", "readOnly", "plan"),
        (PermissionMode::Auto, "on-request", "workspaceWrite", "default"),
        // Codex non la prevede: si ripiega su quella che chiede sempre.
        (PermissionMode::AcceptEdits, "untrusted", "workspaceWrite", "default"),
    ];
    for (mode, policy, sandbox, collaboration) in cases {
        let mut c = Chat::ready_with(&StartOptions { mode, ..options() });
        assert_eq!(c.chat.mode(), allowed(mode));
        c.user("ciao");
        let p = &c.asked("turn/start")["params"];
        assert_eq!((&p["threadId"], &p["approvalPolicy"], &p["approvalsReviewer"]), (&json!(THREAD), &json!(policy), &json!("user")), "{mode:?}");
        assert_eq!((&p["sandboxPolicy"]["type"], &p["sandboxPolicy"]["networkAccess"]), (&json!(sandbox), &json!(false)), "{mode:?}");
        assert_eq!((&p["collaborationMode"]["mode"], &p["collaborationMode"]["settings"]["model"]), (&json!(collaboration), &json!("gpt-6.3-astra")));
    }
}

#[test]
fn a_mode_codex_lacks_is_corrected_in_the_conversation() {
    let mut c = Chat::ready();
    let out = c.chat.set_mode(PermissionMode::AcceptEdits, 0);
    c.act(out);
    assert_eq!(c.chat.mode(), PermissionMode::Ask);
}

#[test]
fn models_and_levels_come_only_from_the_list() {
    let mut c = Chat::ready_with(&StartOptions { model: Some("sparito".into()), effort: Some("high".into()), ..options() });
    assert_eq!((c.adapter.model.as_deref(), c.adapter.effort.as_deref()), (Some("gpt-6.3-astra"), None));

    let out = c.chat.set_effort("ultra", 0);
    c.act(out);
    let out = c.chat.set_model("gpt-5.5", 0);
    c.act(out);
    assert_eq!((c.chat.model(), c.chat.effort()), (Some("gpt-5.5"), Some("medium")), "«ultra» non c'è: vale il predefinito");
    let out = c.chat.set_model("inventato", 0);
    c.act(out);
    let out = c.chat.set_effort("ultra", 0);
    c.act(out);
    assert_eq!((c.chat.model(), c.chat.effort()), (Some("gpt-5.5"), Some("medium")));
    assert_eq!(c.errors().len(), 2);
    c.user("ciao");
    let p = &c.asked("turn/start")["params"];
    assert_eq!((&p["model"], &p["effort"], &p["collaborationMode"]["settings"]["reasoning_effort"]), (&json!("gpt-5.5"), &json!("medium"), &json!("medium")));
}

// ---------- turni ----------

#[test]
fn a_recorded_conversation_becomes_neutral_events() {
    let mut c = Chat::ready();
    c.lines(TURNI);
    assert!(c.errors().is_empty(), "{:?}", c.errors());
    assert_eq!(c.chat.activity(), Activity::Interrupted);
    assert_eq!((c.chat.session(), c.chat.title().as_deref()), (Some(THREAD), Some("Totale del carrello")));

    let steps: Vec<_> = c.steps().iter().map(|s| (s.step.kind, s.step.title.clone(), s.status, s.exit_code)).collect();
    assert_eq!(
        steps,
        [
            (StepKind::Read, "src/cart.ts".into(), StepStatus::Done, Some(0)),
            (StepKind::Edit, "src/cart.ts, note.md".into(), StepStatus::Done, None),
            (StepKind::Execute, "npm test".into(), StepStatus::Failed, Some(1)),
            (StepKind::Execute, "git push".into(), StepStatus::Denied, None),
            (StepKind::Execute, "Start-Sleep 60".into(), StepStatus::Interrupted, Some(-1)),
        ]
    );
    assert_eq!(c.steps()[0].output, "", "il contenuto letto non si ripete");
    assert_eq!(c.steps()[2].output, "1 passed, 1 failed\n");

    let files: Vec<_> = c.chat.entries().iter().filter_map(|e| if let EntryKind::File(f) = &e.kind { Some(f) } else { None }).collect();
    assert_eq!(files.iter().map(|f| (f.path.as_str(), f.kind.clone(), f.diff.counts())).collect::<Vec<_>>(), [
        ("src/cart.ts", ChangeKind::Modify, (1, 1)),
        ("note.md", ChangeKind::Add, (1, 0)),
    ]);
    let texts: Vec<_> = c.chat.entries().iter().filter_map(|e| if let EntryKind::Text { text, .. } = &e.kind { Some(text.as_str()) } else { None }).collect();
    assert_eq!(texts, ["Fatto."]);
    let thought = c.chat.entries().iter().find_map(|e| if let EntryKind::Thinking { text, .. } = &e.kind { Some(text.as_str()) } else { None });
    assert_eq!(thought, Some("Leggo il file\n\nPoi provo"));

    assert_eq!(c.chat.todos().iter().map(|t| t.status).collect::<Vec<_>>(), [TodoStatus::Done, TodoStatus::Active, TodoStatus::Pending]);
    let u = c.chat.usage();
    assert_eq!((u.context_used, u.context_window), (Some(12000), Some(272000)));
    assert!(c.events.contains(&ChatEvent::Usage { usage: Usage { turn_tokens: Some(100), context_used: Some(12000), context_window: Some(272000), ..Default::default() } }));
    assert_eq!(u.limits.iter().map(|l| (l.name.as_str(), l.used_percent)).collect::<Vec<_>>(), [("5h", 12.0), ("7d", 40.0)]);
    assert_eq!(u.limits[0].resets_at, Some(1_798_380_000_000));

    assert_eq!(c.reply_to(0)["result"], json!({ "decision": "accept" }));
    assert_eq!(c.reply_to(1)["result"], json!({ "decision": "accept" }));
    assert_eq!(c.reply_to(2)["result"], json!({ "decision": "decline" }));
    let steer = &c.asked("turn/steer")["params"];
    assert_eq!((&steer["expectedTurnId"], &steer["input"][0]["text"]), (&json!("t1"), &json!("non pubblicare")));
    assert_eq!(c.asked("turn/interrupt")["params"], json!({ "threadId": THREAD, "turnId": "t2" }));
}

#[test]
fn an_early_interrupt_waits_for_the_turn_id() {
    let mut c = Chat::ready();
    c.user("ciao");
    let out = c.chat.interrupt();
    c.act(out);
    assert!(!c.sent.iter().any(|m| m["method"] == "turn/interrupt"));
    c.note("turn/started", json!({ "turn": { "id": "t1" } }));
    assert_eq!(c.asked("turn/interrupt")["params"]["turnId"], "t1");
    c.note("turn/completed", json!({ "turn": { "id": "t1", "status": "interrupted" } }));
    assert_eq!(c.chat.activity(), Activity::Interrupted);
}

#[test]
fn failed_turns_say_why() {
    let cases = [
        (json!({ "message": "x", "codexErrorInfo": "unauthorized" }), ErrorKind::Auth),
        (json!({ "message": "x", "codexErrorInfo": { "httpConnectionFailed": { "httpStatusCode": 401 } } }), ErrorKind::Auth),
        (json!({ "message": "x", "codexErrorInfo": "usageLimitExceeded" }), ErrorKind::Limit),
        (json!({ "message": "x", "codexErrorInfo": { "responseTooManyFailedAttempts": { "httpStatusCode": 429 } } }), ErrorKind::Limit),
        (json!({ "message": "x", "codexErrorInfo": "contextWindowExceeded" }), ErrorKind::Other),
        (json!({ "message": "x", "codexErrorInfo": null }), ErrorKind::Other),
    ];
    for (error, kind) in cases {
        let mut c = Chat::working();
        c.note("turn/completed", json!({ "turn": { "id": "t1", "status": "failed", "error": error } }));
        assert_eq!(c.errors().iter().map(|e| e.kind).collect::<Vec<_>>(), [kind], "{error}");
        if kind == ErrorKind::Auth {
            assert!(c.errors()[0].message.contains("codex login"), "{error}");
        }
        assert_eq!(c.chat.activity(), Activity::Failed);
    }
    // Annunciato prima, senza dettagli alla fine del turno; e un tentativo che si ripete.
    let mut c = Chat::working();
    c.note("error", json!({ "willRetry": true, "error": { "message": "rete" } }));
    assert!(c.chat.status().is_some() && c.errors().is_empty());
    c.note("error", json!({ "willRetry": false, "error": { "message": "x", "codexErrorInfo": "unauthorized" } }));
    c.note("turn/completed", json!({ "turn": { "id": "t1", "status": "failed", "error": null } }));
    assert_eq!(c.errors()[0].kind, ErrorKind::Auth);

    let mut c = Chat::ready();
    c.user("ciao");
    c.fail("turn/start", "thread not found");
    assert_eq!((c.chat.activity(), c.errors().len()), (Activity::Failed, 1));
}

#[test]
fn skills_and_attachments_are_sent_as_codex_wants_them() {
    let c = Chat::ready();
    let image = Attachment { path: "C:\\a.png".into(), mime: "image/png".into() };
    let other = Attachment { path: "C:\\a b.pdf".into(), mime: "application/pdf".into() };
    let m = UserMessage { attachments: vec![image, other], ..UserMessage::text("/rivedi tutto") };
    assert_eq!(c.adapter.user_input(&m), [
        json!({ "type": "text", "text": "$rivedi tutto\n\"C:\\a b.pdf\"", "text_elements": [] }),
        json!({ "type": "skill", "name": "rivedi", "path": "C:\\Users\\u\\.agents\\skills\\rivedi\\SKILL.md" }),
        json!({ "type": "localImage", "path": "C:\\a.png" }),
    ]);
    assert_eq!(c.adapter.user_input(&UserMessage::text("/ignoto"))[0]["text"], "/ignoto");
    let input = c.adapter.user_input(&UserMessage::text("è pronto? /rivedi, poi\nancora /rivedi e /usr/bin"));
    assert_eq!(input[0]["text"], "è pronto? $rivedi, poi\nancora $rivedi e /usr/bin");
    assert_eq!(input.iter().filter(|i| i["type"] == "skill").count(), 1, "una volta sola");
}

#[test]
fn a_plan_keeps_the_turn_open_until_the_answer() {
    let plan = || {
        let mut c = Chat::ready_with(&StartOptions { mode: PermissionMode::Plan, ..options() });
        c.user("pianifica");
        c.note("turn/started", json!({ "turn": { "id": "t1" } }));
        c.note("item/completed", json!({ "item": { "type": "plan", "id": "p1", "text": "# Piano" } }));
        assert!(c.chat.pending().is_empty(), "prima deve finire il turno");
        c.note("turn/completed", json!({ "turn": { "id": "t1", "status": "completed" } }));
        assert!(matches!(c.chat.pending(), [Pending::Plan(p)] if p.text == "# Piano"));
        assert_eq!(c.chat.activity(), Activity::Waiting);
        c.sent.clear();
        c
    };
    let mut c = plan();
    c.answer("plan-p1", Reply::Approve { mode: PermissionMode::Ask });
    let p = &c.asked("turn/start")["params"];
    assert_eq!((&p["input"][0]["text"], &p["collaborationMode"]["mode"], &p["approvalPolicy"]), (&json!(IMPLEMENT), &json!("default"), &json!("untrusted")));
    c.note("turn/started", json!({ "turn": { "id": "t2" } }));
    c.note("turn/completed", json!({ "turn": { "id": "t2", "status": "completed" } }));
    assert_eq!(c.chat.activity(), Activity::Done);

    let mut c = plan();
    c.answer("plan-p1", Reply::Deny { message: Some("più breve".into()) });
    let p = &c.asked("turn/start")["params"];
    assert_eq!((&p["input"][0]["text"], &p["collaborationMode"]["mode"]), (&json!("più breve"), &json!("plan")));

    let mut c = plan();
    c.answer("plan-p1", Reply::Deny { message: None });
    assert!(c.sent.is_empty() && c.chat.activity() == Activity::Done);

    let mut c = plan();
    let out = c.chat.interrupt();
    c.act(out);
    assert!(c.sent.is_empty() && c.chat.pending().is_empty() && c.chat.activity() == Activity::Interrupted);
}

// ---------- richieste ----------

#[test]
fn unknown_requests_get_an_error_and_never_a_yes() {
    let mut c = Chat::working();
    let methods = ["execCommandApproval", "applyPatchApproval", "item/tool/call", "account/chatgptAuthTokens/refresh", "attestation/generate", "futuro/approva"];
    for (i, method) in methods.into_iter().enumerate() {
        c.request(i as u32, method, json!({}));
        let r = c.reply_to(i as u32);
        assert!(r["error"]["code"].is_i64() && r.get("result").is_none(), "{method}");
    }
    assert!(c.chat.pending().is_empty());
}

#[test]
fn only_an_explicit_allow_accepts() {
    let command = json!({ "itemId": "c", "kind": "command", "command": "npm test", "cwd": "C:\\prova" });
    for (reply, decision) in [(Reply::Allow, "accept"), (Reply::Deny { message: None }, "decline")] {
        let mut c = Chat::working();
        c.request(5, "item/commandExecution/requestApproval", command.clone());
        c.answer("r5", reply);
        assert_eq!(c.reply_to(5)["result"], json!({ "decision": decision }));
    }
    // Una risposta del tipo sbagliato, arrivata senza passare dalla conversazione.
    let mut c = Chat::working();
    c.request(5, "item/commandExecution/requestApproval", command);
    let mut io = Io::default();
    c.adapter.answer("r5", Reply::Approve { mode: PermissionMode::Auto }, &mut io);
    assert_eq!(io.send[0]["result"]["decision"], "decline");
}

#[test]
fn always_allow_covers_only_plain_commands() {
    let ask = |extra: Value| {
        let mut p = json!({ "kind": "command", "command": "npm test", "cwd": "C:\\prova" });
        p.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        PermissionRequest { what: command_permission(&p), cwd: Some("C:\\prova".into()), ..Default::default() }
    };
    let rule = Rule::for_request(&ask(json!({}))).unwrap();
    assert_eq!(rule.label(), "npm test");
    let others = [
        json!({ "kind": "writeStdin" }),
        json!({ "approvalId": "secondo-giro" }),
        json!({ "kind": "humanCommand" }),
        json!({ "kind": "futuro" }),
        json!({ "additionalPermissions": { "network": { "enabled": true } } }),
        json!({ "networkApprovalContext": { "host": "example.com", "protocol": "socks5Tcp" } }),
    ];
    for extra in others {
        let r = ask(extra.clone());
        assert!(!rule.covers(&r) && Rule::for_request(&r).is_none(), "{extra}");
    }
    let web = ask(json!({ "networkApprovalContext": { "host": "docs.rs", "protocol": "https" } }));
    assert_eq!(web.what, PermissionKind::Fetch { url: "https://docs.rs".into() });
}

#[test]
fn extra_permissions_last_one_turn() {
    let asked = json!({ "network": null, "fileSystem": { "read": null, "write": ["C:\\altro"] } });
    let mut c = Chat::working();
    c.request(1, "item/permissions/requestApproval", json!({ "itemId": "x", "cwd": "C:\\prova", "reason": "serve", "permissions": asked }));
    let r = c.permission();
    assert_eq!(r.reason.as_deref(), Some("serve"));
    assert!(matches!(&r.what, PermissionKind::Other { detail, .. } if detail.contains("altro")));
    c.answer("r1", Reply::Allow);
    assert_eq!(c.reply_to(1)["result"], json!({ "permissions": { "fileSystem": { "read": null, "write": ["C:\\altro"] } }, "scope": "turn" }));
    c.request(2, "item/permissions/requestApproval", json!({ "itemId": "x", "cwd": "C:\\prova", "permissions": asked }));
    c.answer("r2", Reply::Deny { message: None });
    assert_eq!(c.reply_to(2)["result"], json!({ "permissions": {}, "scope": "turn" }));
}

#[test]
fn file_changes_without_details_cannot_be_remembered() {
    let mut c = Chat::working();
    c.request(1, "item/fileChange/requestApproval", json!({ "itemId": "mai-visto" }));
    assert_eq!(Rule::for_request(c.permission()), None);
    c.answer("r1", Reply::Allow);
    let change = json!({ "path": "C:\\prova\\a.rs", "kind": { "type": "update", "move_path": "C:\\prova\\b.rs" }, "diff": "@@ -1 +1 @@\n-x\n+y\n" });
    c.note("item/started", json!({ "item": { "type": "fileChange", "id": "f", "status": "inProgress", "changes": [change] } }));
    c.request(2, "item/fileChange/requestApproval", json!({ "itemId": "f" }));
    let r = c.permission();
    let PermissionKind::Edit { changes, .. } = &r.what else { panic!("{r:?}") };
    assert_eq!((changes[0].path.as_str(), &changes[0].kind, r.step.as_deref()), ("a.rs", &ChangeKind::Rename("b.rs".into()), Some("f")));
    c.answer("r2", Reply::Deny { message: None });
    c.request(3, "item/fileChange/requestApproval", json!({ "itemId": "f", "grantRoot": "D:\\" }));
    assert_eq!(Rule::for_request(c.permission()), None, "una cartella intera");
}

#[test]
fn questions_are_answered_by_id() {
    let q = |id: &str, secret: bool| json!({ "id": id, "header": "H", "question": "Quale?", "isOther": true, "isSecret": secret, "options": [{ "label": "A", "description": "" }] });
    let mut c = Chat::working();
    c.request(1, "item/tool/requestUserInput", json!({ "itemId": "x", "questions": [q("uno", false), q("due", false)] }));
    let pick = Answer { choices: vec!["A".into()], text: None };
    let own = Answer { choices: Vec::new(), text: Some(" altro ".into()) };
    c.answer("r1", Reply::Answers { answers: vec![pick, own] });
    assert_eq!(c.reply_to(1)["result"], json!({ "answers": { "uno": { "answers": ["A"] }, "due": { "answers": ["altro"] } } }));
    c.request(2, "item/tool/requestUserInput", json!({ "itemId": "x", "questions": [q("uno", false)] }));
    c.answer("r2", Reply::Deny { message: None });
    assert_eq!(c.reply_to(2)["result"], json!({ "answers": {} }));
    c.request(3, "item/tool/requestUserInput", json!({ "itemId": "x", "questions": [q("password", true)] }));
    assert!(c.reply_to(3)["error"].is_object() && c.errors().len() == 1 && c.chat.pending().is_empty());
}

#[test]
fn mcp_tools_ask_in_two_ways() {
    let meta = json!({ "codex_approval_kind": "mcp_tool_call", "tool_name": "query", "tool_params": { "sql": "select 1" }, "persist": ["session", "always"] });
    let mut c = Chat::working();
    c.request(1, "mcpServer/elicitation/request", json!({ "serverName": "db", "mode": "form", "message": "Allow?", "_meta": meta }));
    assert!(matches!(&c.permission().what, PermissionKind::Tool { name, input } if name == "db/query" && input.contains("select 1")));
    c.answer("r1", Reply::Allow);
    assert_eq!(c.reply_to(1)["result"], json!({ "action": "accept", "content": {}, "_meta": null }), "mai «sempre» a Codex");

    let call = json!({ "type": "mcpToolCall", "id": "m", "server": "db", "tool": "drop", "arguments": {}, "status": "inProgress" });
    c.note("item/started", json!({ "item": call }));
    let q = json!({ "id": "mcp_tool_call_approval_m", "header": "", "question": "Allow?", "options": [{ "label": "Allow", "description": "" }] });
    c.request(2, "item/tool/requestUserInput", json!({ "itemId": "m", "questions": [q] }));
    assert!(matches!(&c.permission().what, PermissionKind::Tool { name, .. } if name == "db/drop"));
    c.answer("r2", Reply::Deny { message: None });
    assert_eq!(c.reply_to(2)["result"]["answers"]["mcp_tool_call_approval_m"]["answers"], json!(["Cancel"]));

    c.request(3, "mcpServer/elicitation/request", json!({ "serverName": "db", "mode": "url", "url": "https://x", "message": "Apri" }));
    assert_eq!(c.reply_to(3)["result"]["action"], "decline");
    assert!(c.chat.pending().is_empty());
}

#[test]
fn il_server_mcp_di_delega_va_nella_sessione_e_non_chiede_permessi() {
    let mcp = SessionMcp {
        name: "spritzer_delegate".into(),
        command: PathBuf::from("C:\\Program Files\\spritzer.exe"),
        args: vec!["mcp".into(), "--delegate".into()],
        env: vec![("SPRITZER_DELEGATE_TOKEN".into(), "tok".into())],
        tool_timeout_sec: 300,
    };
    let args = mcp_config_args(&mcp);
    assert_eq!(
        args,
        [
            "-c",
            "mcp_servers.spritzer_delegate.command='C:\\Program Files\\spritzer.exe'",
            "-c",
            "mcp_servers.spritzer_delegate.args=['mcp','--delegate']",
            "-c",
            "mcp_servers.spritzer_delegate.env={SPRITZER_DELEGATE_TOKEN='tok'}",
            "-c",
            "mcp_servers.spritzer_delegate.tool_timeout_sec=300",
        ]
    );
    let o = StartOptions { mcp: Some(mcp), ..options() };
    let mut c = Chat::ready_with(&o);
    c.user("via");
    c.sent.clear();
    let meta = json!({ "codex_approval_kind": "mcp_tool_call", "tool_name": "delegate", "tool_params": { "agent": "a", "task": "b" } });
    c.request(1, "mcpServer/elicitation/request", json!({ "serverName": "spritzer_delegate", "mode": "form", "message": "Allow?", "_meta": meta }));
    assert!(c.chat.pending().is_empty(), "nessuna richiesta di permesso in più");
    assert_eq!(c.reply_to(1)["result"]["action"], "accept");
}

#[test]
fn a_withdrawn_request_leaves_no_card() {
    let mut c = Chat::working();
    c.request(1, "item/commandExecution/requestApproval", json!({ "kind": "command", "command": "dir" }));
    c.note("serverRequest/resolved", json!({ "requestId": 1 }));
    assert!(c.chat.pending().is_empty());
    let mut io = Io::default();
    c.adapter.answer("r1", Reply::Allow, &mut io);
    assert_eq!(io, Io::default());
}

// ---------- subagenti e traduzioni ----------

#[test]
fn subagents_show_their_steps_and_keep_their_requests() {
    let mut c = Chat::working();
    let spawn = json!({ "type": "collabAgentToolCall", "id": "s", "tool": "spawnAgent", "status": "completed", "prompt": "Cerca\nbene", "receiverThreadIds": ["figlio"] });
    c.note("item/completed", json!({ "item": spawn }));
    let run = json!({ "type": "commandExecution", "id": "c", "command": "dir", "status": "inProgress", "commandActions": [] });
    c.note("item/started", json!({ "threadId": "figlio", "item": run }));
    c.note("item/started", json!({ "threadId": "estraneo", "item": { "type": "commandExecution", "id": "z", "command": "dir" } }));
    c.note("item/agentMessage/delta", json!({ "threadId": "figlio", "itemId": "m", "delta": "non mio" }));
    c.note("turn/completed", json!({ "threadId": "figlio", "turn": { "id": "tf", "status": "completed" } }));
    let steps: Vec<_> = c.steps().iter().map(|s| (s.step.title.clone(), s.step.parent.clone())).collect();
    assert_eq!(steps, [("Cerca".into(), None), ("dir".into(), Some("s".to_string()))]);
    assert_eq!(c.chat.activity(), Activity::Working);
    c.request(1, "item/commandExecution/requestApproval", json!({ "threadId": "figlio", "kind": "command", "command": "dir" }));
    c.note("turn/completed", json!({ "turn": { "id": "t1", "status": "completed" } }));
    assert_eq!(c.chat.pending().len(), 1, "il subagente aspetta ancora");
}

#[test]
fn the_shell_is_hidden_only_when_it_adds_nothing() {
    let ps = "\"C:\\\\Windows\\\\System32\\\\WindowsPowerShell\\\\v1.0\\\\powershell.exe\"";
    assert_eq!(shell_script(&format!("{ps} -Command 'npm test'")), "npm test");
    assert_eq!(shell_script(&format!("{ps} -NoProfile -Command \"echo 'a'\"")), "echo 'a'");
    let whole = [
        format!("{ps} -EncodedCommand 'npm test'"),
        format!("{ps} -Command npm test"),
        "'C:\\prova\\powershell.exe' -Command 'npm test'".to_string(),
        "'C:\\Windows\\System32\\WindowsPowerShell\\..\\..\\..\\x\\powershell.exe' -Command 'npm test'".to_string(),
        "powershell.exe -Command 'npm test'".to_string(),
        "npm test 'aperto".to_string(),
    ];
    for line in whole {
        assert_eq!(shell_script(&line), line);
    }
}

#[test]
fn words_follow_posix_quotes() {
    let words = |s: &str| split_words(s);
    assert_eq!(words("a  'b c'd \"e\\\"f\\n\" ''"), Some(vec!["a".into(), "b cd".into(), "e\"f\\n".into(), String::new()]));
    assert_eq!(words("a\\ b"), Some(vec!["a b".into()]));
    assert_eq!((words("'x"), words("\"x"), words("x\\")), (None, None, None));
}

#[test]
fn limits_keep_the_window_that_was_not_updated() {
    let mut c = Chat::ready();
    let window = |p: u32, m: u32| json!({ "usedPercent": p, "windowDurationMins": m, "resetsAt": null });
    c.message(json!({ "method": "account/rateLimits/updated", "params": { "rateLimits": { "primary": window(1, 300), "secondary": window(2, 10080) } } }));
    c.message(json!({ "method": "account/rateLimits/updated", "params": { "rateLimits": { "primary": window(3, 300), "secondary": null } } }));
    c.message(json!({ "method": "account/rateLimits/updated", "params": { "rateLimits": { "limitId": "altro", "primary": window(99, 300) } } }));
    assert_eq!(c.chat.usage().limits.iter().map(|l| (l.name.as_str(), l.used_percent)).collect::<Vec<_>>(), [("5h", 3.0), ("7d", 2.0)]);
    assert_eq!((window_name(90), window_name(0)), ("90m".into(), "0m".into()));
}

/// I comandi del terminale di Codex che qui funzionano: `/compact` è una richiesta, gli altri due un
/// turno come gli altri.
#[test]
fn built_in_commands() {
    let mut c = Chat::ready();
    let ours: Vec<_> = c.adapter.built_in(" /review solo i test").into_iter().chain(c.adapter.built_in("/compact")).collect();
    assert_eq!(ours, [("review", "solo i test"), ("compact", "")]);
    assert!(c.adapter.built_in("/rivedi").is_none() && c.adapter.built_in("review").is_none());
    c.user("/compact");
    let sent = c.sent.last().unwrap();
    assert_eq!((&sent["method"], &sent["params"]["threadId"]), (&json!("thread/compact/start"), &json!(THREAD)));
    assert_eq!(c.chat.activity(), Activity::Working);

    let mut c = Chat::ready();
    c.user("/review solo i test");
    let sent = c.sent.last().unwrap();
    assert_eq!(sent["method"], "turn/start");
    let text = sent["params"]["input"][0]["text"].as_str().unwrap();
    assert!(text.starts_with(REVIEW) && text.ends_with("solo i test"));

    c.adapter.skills.push(("review".into(), "C:\\s\\SKILL.md".into()));
    assert!(c.adapter.built_in("/review").is_none(), "la skill dell'utente vince");
}

#[test]
fn smallmonk_analyst_turns_off_hooks_plugins_tools_and_every_mcp_server() {
    let config = "[mcp_servers.uno]\ncommand = 'x'\n[mcp_servers.due-2]\ncommand = 'y'\n[mcp_servers.\"con.punto\"]\ncommand = 'z'\n";
    let args = super::isolation_args(config);
    let set: Vec<&str> = args.chunks(2).map(|c| (c[0].as_str(), c[1].as_str())).map(|(f, v)| { assert_eq!(f, "-c"); v }).collect();
    for want in ["features.hooks=false", "features.plugins=false", "features.apps=false", "features.shell_tool=false", "web_search='disabled'", "mcp_servers.uno.enabled=false", "mcp_servers.due-2.enabled=false"] {
        assert!(set.contains(&want), "{want}: {set:?}");
    }
    assert!(!set.iter().any(|s| s.contains("punto")), "un nome che -c non sa indicare non si scrive a metà");
    assert!(super::isolation_args("non è toml [").iter().any(|a| a == "features.hooks=false"));
    let (normal, _) = launch(&options()).unwrap();
    assert_eq!(normal.args, ["app-server"], "le conversazioni non cambiano");
    let (alone, _) = launch(&StartOptions { isolated: true, ..options() }).unwrap();
    assert!(alone.args.iter().any(|a| a == "features.hooks=false"));
}

// ---------- fuori dai turni ----------

/// Manda un comando fuori turno e dà le righe che ne escono.
fn aside(c: &mut Chat, line: &str) -> Vec<Value> {
    c.sent.clear();
    let mut io = Io::default();
    c.adapter.command(ChatCommand::Aside { text: line.into() }, &mut io);
    c.take(io);
    std::mem::take(&mut c.sent)
}

/// Risponde a una richiesta e dà le righe che ne escono.
fn respond(c: &mut Chat, sent: &Value, result: Value) -> Vec<Value> {
    c.sent.clear();
    c.message(json!({ "id": sent["id"], "result": result }));
    std::mem::take(&mut c.sent)
}

fn said(c: &Chat) -> String {
    match c.events.last() {
        Some(ChatEvent::TextDone { text: Some(t), .. }) => t.clone(),
        other => panic!("nessuna risposta: {other:?}"),
    }
}

fn copy(sandbox: &str) -> Value {
    json!({ "thread": { "id": "copia" }, "approvalPolicy": "untrusted", "approvalsReviewer": "user", "sandbox": { "type": sandbox } })
}

#[test]
fn btw_risponde_da_una_copia_in_sola_lettura() {
    let mut c = Chat::ready();
    assert!(aside(&mut c, "/btw che ora è?").is_empty(), "senza turni non c'è niente da copiare");
    assert!(said(&c).contains("vuota"));

    let mut c = Chat::working();
    let fork = aside(&mut c, "/btw che ora è?").remove(0);
    assert_eq!((&fork["method"], &fork["params"]["threadId"]), (&json!("thread/fork"), &json!(THREAD)));
    assert_eq!((&fork["params"]["ephemeral"], &fork["params"]["sandbox"]), (&json!(true), &json!("read-only")));
    let turn = respond(&mut c, &fork, copy("readOnly")).remove(0);
    assert_eq!((&turn["method"], &turn["params"]["threadId"]), (&json!("turn/start"), &json!("copia")));
    assert_eq!((&turn["params"]["sandboxPolicy"]["type"], &turn["params"]["approvalPolicy"]), (&json!("readOnly"), &json!("untrusted")));
    assert!(turn["params"]["input"][0]["text"].as_str().unwrap().ends_with("che ora è?"));
    respond(&mut c, &turn, json!({ "turn": { "id": "x" } }));
    assert!(c.adapter.holds(), "a riposo non si spegne finché non risponde");

    c.events.clear();
    c.sent.clear();
    c.message(json!({ "id": 77, "method": "item/commandExecution/requestApproval", "params": { "threadId": "copia", "command": "del x" } }));
    assert!(c.sent[0]["error"].is_object(), "la copia non può agire");
    c.message(json!({ "method": "item/agentMessage/delta", "params": { "threadId": "copia", "itemId": "m", "delta": "le" } }));
    c.message(json!({ "method": "item/completed", "params": { "threadId": "copia", "item": { "type": "agentMessage", "id": "m", "text": "le tre" } } }));
    assert!(c.events.is_empty(), "niente nella conversazione prima della fine");
    c.message(json!({ "method": "turn/completed", "params": { "threadId": "copia", "turn": { "id": "x", "status": "completed" } } }));
    assert_eq!(said(&c), "> /btw che ora è?\n\nle tre");
    assert_eq!(c.sent.last().unwrap()["method"], "thread/unsubscribe");
    assert_eq!(c.chat.activity(), Activity::Working, "il turno vero continua");
    let leave = c.sent.last().cloned().unwrap();
    respond(&mut c, &leave, json!({}));
    assert!(!c.adapter.holds());
}

#[test]
fn btw_non_parte_se_la_copia_puo_scrivere_e_dice_gli_errori() {
    let mut c = Chat::working();
    let fork = aside(&mut c, "/btw x").remove(0);
    let sent = respond(&mut c, &fork, copy("dangerFullAccess"));
    assert_eq!(sent.iter().map(|m| &m["method"]).collect::<Vec<_>>(), ["thread/unsubscribe"]);
    assert!(matches!(c.events.last(), Some(ChatEvent::Error { .. })));

    let fork = aside(&mut c, "/btw x").remove(0);
    respond(&mut c, &fork, copy("readOnly"));
    c.message(json!({ "method": "turn/completed", "params": { "threadId": "copia", "turn": { "status": "failed", "error": { "message": "401" } } } }));
    assert!(said(&c).contains("401"));
}

#[test]
fn mcp_elenca_e_cambia_solo_server_che_esistono() {
    let mut c = Chat::ready();
    let servers = json!({ "data": [
        { "name": "a.b", "runtimeStatus": "connected", "tools": { "x": {}, "y": {} } },
        { "name": "rotto", "runtimeStatus": "failed", "tools": {}, "toolsError": "non parte\naltro" },
    ] });
    let list = aside(&mut c, "/mcp").remove(0);
    assert_eq!(list["method"], "mcpServerStatus/list");
    respond(&mut c, &list, servers.clone());
    assert!(said(&c).contains("- **a.b**: connected (2 strumenti)\n- **rotto**: failed: non parte\n"), "{}", said(&c));

    let find = aside(&mut c, "/mcp off boh").remove(0);
    assert!(respond(&mut c, &find, servers.clone()).is_empty());
    assert!(said(&c).contains("`boh`"));

    let find = aside(&mut c, "/mcp off a.b").remove(0);
    let write = respond(&mut c, &find, servers).remove(0);
    assert_eq!(write["method"], "config/value/write");
    assert_eq!(write["params"], json!({ "keyPath": "mcp_servers.\"a.b\".enabled", "value": false, "mergeStrategy": "upsert" }));
    let reload = respond(&mut c, &write, json!({ "status": "ok" })).remove(0);
    assert_eq!(reload["method"], "config/mcpServer/reload");
    assert_eq!(respond(&mut c, &reload, json!({})).remove(0)["method"], "mcpServerStatus/list");
}

#[test]
fn skills_elenca_e_non_scrive_nomi_inventati() {
    let mut c = Chat::ready();
    let skills = json!({ "data": [{ "skills": [
        { "name": "pr", "description": "Scrive PR. Altro.", "enabled": true },
        { "name": "tdd", "description": "Prima i test", "enabled": false },
    ] }] });
    let list = aside(&mut c, "/skills").remove(0);
    respond(&mut c, &list, skills.clone());
    assert!(said(&c).starts_with("- `pr`: Scrive PR\n- `tdd`: spenta\n"), "{}", said(&c));

    let find = aside(&mut c, "/skills off boh").remove(0);
    assert!(respond(&mut c, &find, skills.clone()).is_empty(), "Codex scriverebbe anche un nome che non c'è");
    let find = aside(&mut c, "/skills on tdd").remove(0);
    let write = respond(&mut c, &find, skills).remove(0);
    assert_eq!((&write["method"], &write["params"]), (&json!("skills/config/write"), &json!({ "name": "tdd", "enabled": true })));
    assert_eq!(respond(&mut c, &write, json!({ "effectiveEnabled": true })).remove(0)["method"], "skills/list", "il menu si aggiorna");
}

#[test]
fn i_comandi_scritti_durante_l_avvio_partono_dopo() {
    let mut c = Chat::new(&options());
    assert!(aside(&mut c, "/mcp").is_empty());
    c.lines(AVVIO);
    assert!(c.sent.iter().any(|m| m["method"] == "mcpServerStatus/list"));
}
