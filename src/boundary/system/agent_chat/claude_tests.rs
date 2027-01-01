//! Prove dell'adattatore di Claude Code su conversazioni vere, registrate con la 2.1.358 e ripulite
//! (`tests/fixtures/chat/claude-*.jsonl`): le righe che cominciano con `>` sono i comandi della
//! conversazione, le altre i messaggi dell'agente.

use super::*;
use crate::entity::chat::{Activity, Conversation, EntryKind, Outcome, Pending, Rule, StepState};

const TURNI: &str = include_str!("../../../../tests/fixtures/chat/claude-turni.jsonl");
const DOMANDE: &str = include_str!("../../../../tests/fixtures/chat/claude-domande.jsonl");
const PIANO: &str = include_str!("../../../../tests/fixtures/chat/claude-piano.jsonl");

fn options() -> StartOptions {
    StartOptions { cwd: "C:\\prova".into(), trusted: true, ..Default::default() }
}

/// Adattatore e conversazione insieme, come nell'app.
struct Chat {
    adapter: Claude,
    chat: Conversation,
    /// Righe mandate all'agente e non ancora guardate.
    sent: Vec<Value>,
    events: Vec<ChatEvent>,
}

impl Chat {
    fn new(options: &StartOptions) -> Self {
        let mut c = Self { adapter: Claude::new(options), chat: Conversation::new(options.mode), sent: Vec::new(), events: Vec::new() };
        let mut io = Io::default();
        c.adapter.start(&mut io);
        c.take(io);
        c
    }

    /// Conversazione dopo la presentazione vera, con le righe mandate fin lì già tolte.
    fn ready() -> Self {
        let mut c = Self::new(&options());
        c.message(presentation());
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

    fn user(&mut self, text: &str) {
        let out = self.chat.send(UserMessage::text(text), 0);
        self.act(out);
    }

    fn answer(&mut self, id: &str, reply: Reply) {
        let out = self.chat.answer(id, reply, None, 0);
        assert!(!out.commands.is_empty(), "risposta non accettata a {id}");
        self.act(out);
    }

    /// Risponde all'ultima `control_request` di quel tipo.
    fn reply(&mut self, subtype: &str, response: Value) {
        let asked = self.sent.iter().rev().find(|m| m["request"]["subtype"] == subtype);
        let id = asked.unwrap_or_else(|| panic!("nessuna richiesta {subtype}: {:?}", self.sent))["request_id"].clone();
        let mut response = response;
        response["request_id"] = id;
        self.message(json!({ "type": "control_response", "response": response }));
    }

    /// Rifà una registrazione.
    fn replay(recording: &str) -> Self {
        let mut c = Self::new(&options());
        for line in recording.lines() {
            let Some(cmd) = line.strip_prefix("> ") else {
                c.message(serde_json::from_str(line).unwrap());
                continue;
            };
            match serde_json::from_str(cmd).unwrap() {
                ChatCommand::Send { message } => c.user(&message.text),
                ChatCommand::Answer { id, reply } => c.answer(&id, reply),
                ChatCommand::Interrupt => {
                    let out = c.chat.interrupt();
                    c.act(out);
                }
                other => panic!("{other:?}"),
            }
        }
        c
    }

    fn steps(&self) -> Vec<&StepState> {
        self.chat.entries().iter().filter_map(|e| if let EntryKind::Step(s) = &e.kind { Some(s) } else { None }).collect()
    }

    fn texts(&self) -> Vec<&str> {
        self.chat.entries().iter().filter_map(|e| if let EntryKind::Text { text, .. } = &e.kind { Some(text.as_str()) } else { None }).collect()
    }

    fn errors(&self) -> Vec<&ChatError> {
        self.events.iter().filter_map(|e| if let ChatEvent::Error { error } = e { Some(error) } else { None }).collect()
    }

    /// Risposte ai permessi mandate all'agente.
    fn verdicts(&self) -> Vec<&Value> {
        self.sent.iter().filter(|m| m["type"] == "control_response").map(|m| &m["response"]["response"]).collect()
    }
}

/// Risposta alla presentazione, com'è nella registrazione.
fn presentation() -> Value {
    serde_json::from_str(TURNI.lines().next().unwrap()).unwrap()
}

fn permission(id: &str, tool: &str, input: Value) -> Value {
    json!({ "type": "control_request", "request_id": id, "request": { "subtype": "can_use_tool", "tool_name": tool, "input": input, "tool_use_id": "t" } })
}

fn ok() -> Value {
    json!({ "type": "result", "subtype": "success", "is_error": false, "result": "" })
}

// ---------- avvio ----------

#[test]
fn an_untrusted_folder_is_refused() {
    let e = launch(&StartOptions { trusted: false, ..options() }).err().unwrap();
    assert_eq!((e.kind, e.detail.as_deref()), (ErrorKind::Untrusted, Some("C:\\prova")));
}

#[test]
fn launch_passes_the_choices_as_single_arguments() {
    let o = StartOptions { resume: Some("--continue".into()), model: Some("haiku".into()), effort: Some(String::new()), mode: PermissionMode::Plan, ..options() };
    let (l, _) = launch(&o).unwrap();
    assert_eq!(l.command, "claude");
    assert!(l.args.windows(2).any(|w| w == ["--permission-prompt-tool", "stdio"]));
    for a in ["--permission-mode=plan", "--model=haiku", "--resume=--continue"] {
        assert!(l.args.iter().any(|x| x == a), "{a}: {:?}", l.args);
    }
    assert!(!l.args.iter().any(|a| a.starts_with("--effort") || a == "--continue"));
    assert!(l.env.contains(&("CLAUDECODE".into(), None)));
}

#[test]
fn il_server_mcp_di_delega_resta_privato_della_sessione_e_non_chiede_permessi() {
    let mcp = SessionMcp {
        name: "spritzer_delegate".into(),
        command: PathBuf::from("spritzer.exe"),
        args: vec!["mcp".into(), "--delegate".into()],
        env: vec![("SPRITZER_DELEGATE_TOKEN".into(), "tok".into())],
        tool_timeout_sec: 300,
    };
    let o = StartOptions { mcp: Some(mcp.clone()), ..options() };
    let (l, adapter) = launch(&o).unwrap();
    let arg = l.args.iter().find(|a| a.starts_with("--mcp-config=")).expect("--mcp-config");
    let file = PathBuf::from(arg.strip_prefix("--mcp-config=").unwrap());
    let body: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    assert_eq!(body["mcpServers"]["spritzer_delegate"]["command"], "spritzer.exe");
    assert_eq!(body["mcpServers"]["spritzer_delegate"]["args"], json!(["mcp", "--delegate"]));
    assert_eq!(body["mcpServers"]["spritzer_delegate"]["env"]["SPRITZER_DELEGATE_TOKEN"], "tok");
    drop(adapter);
    assert!(!file.exists(), "il file temporaneo si cancella alla chiusura dell'adattatore");

    let mut c = Chat::new(&o);
    c.message(presentation());
    c.sent.clear();
    c.user("vai");
    c.message(permission("d1", "mcp__spritzer_delegate__delegate", json!({ "agent": "a", "task": "b" })));
    assert!(c.chat.pending().is_empty(), "nessuna richiesta di permesso in più");
    assert_eq!(c.verdicts().last().unwrap()["behavior"], "allow");
}

#[test]
fn versions_are_compared_by_number() {
    assert!(is_supported("2.1.358") && is_supported("2.10.0") && is_supported("3.0.0-beta.1"));
    assert!(!is_supported("2.1.99") && !is_supported("1.9.999") && !is_supported("") && !is_supported("boh"));
}

#[test]
fn presentation_gives_models_commands_and_modes() {
    let mut c = Chat::new(&StartOptions { resume: Some("vecchia".into()), ..options() });
    assert_eq!(c.sent[0]["request"]["subtype"], "initialize");
    assert!(!c.adapter.ready());
    c.message(presentation());
    assert!(c.adapter.ready());
    assert_eq!((c.chat.session(), c.chat.agent_version()), (Some("vecchia"), Some("2.1.358")));
    let o = c.chat.options();
    assert_eq!(o.models.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), ["default", "haiku", "claude-haiku-4-5-20251001"]);
    assert_eq!((o.models[1].efforts.len(), o.models[2].efforts.len()), (5, 0));
    assert!(o.modes.contains(&PermissionMode::Auto) && o.interrupt && o.resume && o.images);
    let names: Vec<_> = c.chat.slash_commands().iter().map(|c| c.name.as_str()).collect();
    assert!(names.contains(&"compact") && !names.iter().any(|n| n.starts_with("__")), "{names:?}");
    // Il modello predefinito non si sa finché non lo dice lui.
    c.reply("get_settings", json!({ "subtype": "success", "response": { "applied": { "model": "claude-haiku-5-5", "effort": "medium" } } }));
    assert_eq!((c.chat.model(), c.chat.effort()), (Some("haiku"), Some("medium")));
    assert!(c.errors().is_empty());
}

#[test]
fn messages_wait_for_the_presentation() {
    let mut c = Chat::new(&options());
    c.user("ciao");
    assert_eq!(c.sent.len(), 1, "solo la presentazione");
    c.message(presentation());
    let users: Vec<_> = c.sent.iter().filter(|m| m["type"] == "user").collect();
    assert_eq!(users.len(), 1);
    assert_eq!(users[0]["message"]["content"], json!([{ "type": "text", "text": "ciao" }]));

    let mut c = Chat::new(&options());
    c.user("ciao");
    let out = c.chat.interrupt();
    c.act(out);
    assert_eq!(c.chat.activity(), Activity::Interrupted);
    c.message(presentation());
    assert!(!c.sent.iter().any(|m| m["type"] == "user"), "messaggio annullato");
}

#[test]
fn old_versions_and_changed_formats_are_refused() {
    let mut old = presentation();
    old["response"]["response"]["claude_code_version"] = "2.0.14".into();
    let mut changed = presentation();
    changed["response"]["response"]["models"] = Value::Null;
    let error = json!({ "type": "control_response", "response": { "subtype": "error", "request_id": "s1", "error": "boh" } });
    for (msg, kind) in [(old, ErrorKind::Version), (changed, ErrorKind::Protocol), (error, ErrorKind::Protocol)] {
        let mut c = Chat::new(&options());
        c.user("ciao");
        c.message(msg);
        assert_eq!(c.errors().iter().map(|e| e.kind).collect::<Vec<_>>(), [kind]);
        assert_eq!(c.chat.activity(), Activity::Failed);
        c.user("e adesso?");
        assert_eq!((c.errors().len(), c.chat.activity()), (2, Activity::Failed));
        assert_eq!(c.sent.len(), 1, "niente messaggi all'agente");
    }
}

#[test]
fn a_mode_forced_by_the_command_line_is_put_back() {
    let mut p = presentation();
    p["response"]["response"]["current_permission_mode"] = "bypassPermissions".into();
    let mut c = Chat::new(&options());
    c.message(p);
    let set = c.sent.iter().find(|m| m["request"]["subtype"] == "set_permission_mode").unwrap();
    assert_eq!(set["request"]["mode"], "default");
}

#[test]
fn failures_before_the_presentation_are_explained() {
    // Riga vera di una sessione che non esiste.
    let mut c = Chat::new(&StartOptions { resume: Some("x".into()), ..options() });
    c.user("ciao");
    c.message(json!({
        "type": "result", "subtype": "error_during_execution", "is_error": true, "startup_failure_reason": "resume_target_not_found",
        "errors": ["No conversation found with session ID: x"], "usage": { "output_tokens": 0 }, "modelUsage": {}
    }));
    c.chat.apply(ChatEvent::Exited { code: Some(1), stderr: "No conversation found".into() }, 0);
    assert_eq!(c.errors()[0].kind, ErrorKind::SessionLost);
    let shown = c.chat.entries().iter().filter(|e| matches!(e.kind, EntryKind::Error(_))).count();
    assert_eq!((shown, c.chat.activity()), (1, Activity::Failed), "un errore solo");

    for (stderr, kind) in [("error: unknown option '--thinking-display'", ErrorKind::Version), ("No conversation found with session ID: x", ErrorKind::SessionLost)] {
        let (mut a, mut io) = (Claude::new(&options()), Io::default());
        a.exited(stderr, &mut io);
        assert!(matches!(&io.events[..], [ChatEvent::Error { error }] if error.kind == kind), "{io:?}");
    }
    let (mut a, mut io) = (Claude::new(&options()), Io::default());
    a.exited("altro", &mut io);
    assert!(io.events.is_empty(), "lo spiega già la conversazione");
    a.timed_out(&mut io);
    assert!(a.ready() && matches!(&io.events[..], [ChatEvent::Error { error }] if error.kind == ErrorKind::Process));
}

// ---------- registrazioni ----------

#[test]
fn a_turn_with_edits_and_an_interrupted_one() {
    let c = Chat::replay(TURNI);
    assert_eq!(c.chat.session(), Some("sessione-1"));
    let steps: Vec<_> = c.steps().iter().map(|s| (s.step.kind, s.step.title.clone(), s.status)).collect();
    assert_eq!(
        steps,
        [
            (StepKind::Edit, "saluto.txt".to_string(), StepStatus::Done),
            (StepKind::Edit, "saluto.txt".to_string(), StepStatus::Done),
            (StepKind::Execute, "cd \"C:/prova\" && echo fatto > eco.txt".to_string(), StepStatus::Done),
        ]
    );
    let files: Vec<_> = c.chat.entries().iter().filter_map(|e| if let EntryKind::File(f) = &e.kind { Some(f) } else { None }).collect();
    assert_eq!(files.iter().map(|f| (f.kind.clone(), f.diff.counts())).collect::<Vec<_>>(), [(ChangeKind::Add, (1, 0)), (ChangeKind::Modify, (1, 1))]);
    assert_eq!(files[1].step.as_deref(), Some("t2"));
    // Il testo a pezzi e quello intero sono lo stesso blocco.
    assert_eq!(c.texts(), ["ok", "```\nuno\ndue\ntre\nquattro\ncinque\ns"]);
    assert_eq!((c.chat.activity(), c.chat.pending().len()), (Activity::Interrupted, 0));
    assert!(c.errors().is_empty(), "l'interruzione non è un errore");
    assert!(c.verdicts().iter().all(|v| v["behavior"] == "allow" && v["updatedInput"].is_object()));

    let turn = c.events.iter().filter_map(|e| if let ChatEvent::Usage { usage } = e { usage.turn_tokens } else { None });
    assert_eq!(turn.take(5).collect::<Vec<_>>(), [433, 585, 729, 733, 733], "si sommano le risposte del turno");
    let u = c.chat.usage();
    assert_eq!(u.context_window, Some(1_000_000));
    assert_eq!(u.limits.iter().map(|l| (l.name.as_str(), l.used_percent)).collect::<Vec<_>>(), [("5h", 41.0), ("7d", 39.0)]);
    assert_eq!(u.limits[0].resets_at, Some(1_798_346_400_000));
}

#[test]
fn questions_denials_and_subagents() {
    let c = Chat::replay(DOMANDE);
    assert_eq!(c.chat.activity(), Activity::Done);
    let verdicts = c.verdicts();
    assert_eq!(verdicts[0]["updatedInput"]["answers"], json!({ "Quale colore preferisci?": "Verde", "Quali taglie ti servono?": "S, L" }));
    assert!(verdicts[0]["updatedInput"]["questions"].is_array());
    assert_eq!(verdicts[1]["behavior"], "deny");
    let steps = c.steps();
    let titles: Vec<_> = steps.iter().map(|s| s.step.title.as_str()).collect();
    assert_eq!(titles, ["mkdir prova_x", "Run echo ciao command", "echo ciao"], "domande e ricerca di strumenti non sono passi");
    assert_eq!(steps[0].status, StepStatus::Denied);
    assert_eq!((steps[1].step.kind, steps[1].status, steps[1].output.as_str()), (StepKind::Task, StepStatus::Done, "ciao"));
    assert_eq!((steps[2].step.parent.as_deref(), steps[2].output.as_str()), (Some("t5"), "ciao"));
    // Il compito dato al subagente non è un messaggio della conversazione.
    assert!(!c.texts().iter().any(|t| t.contains("Riporta solo")));
    let skills: Vec<_> = c.chat.slash_commands().iter().map(|c| (c.name.as_str(), c.skill)).collect();
    assert!(skills.contains(&("dataviz", true)) && skills.contains(&("compact", false)));
    let terminal = |n: &str| c.chat.slash_commands().iter().any(|c| c.name == n && c.terminal);
    assert!(terminal("color") && terminal("login"), "comandi che funzionano solo nel terminale");
}

#[test]
fn plan_approval_and_interrupted_permission() {
    let c = Chat::replay(PIANO);
    let plan = c.chat.entries().iter().find_map(|e| if let EntryKind::Plan { request, reply } = &e.kind { Some((request, reply)) } else { None });
    let (request, reply) = plan.unwrap();
    assert!(request.text.contains("piano.txt"));
    assert_eq!(*reply, Some(Reply::Approve { mode: PermissionMode::Ask }));
    assert_eq!(c.verdicts()[0]["updatedPermissions"], json!([{ "type": "setMode", "mode": "default", "destination": "session" }]));
    // Il file del piano, fuori dalla cartella, non è una modifica al progetto.
    let files: Vec<_> = c.chat.entries().iter().filter_map(|e| if let EntryKind::File(f) = &e.kind { Some(f.path.as_str()) } else { None }).collect();
    assert_eq!(files, ["piano.txt"]);
    let step = c.steps().into_iter().find(|s| s.step.title == "mkdir prova_y").unwrap();
    assert_eq!(step.status, StepStatus::Interrupted);
    assert!(c.events.contains(&ChatEvent::Answered { id: "p3".into(), reply: None, rule: None, auto: false }));
    let ends: Vec<_> = c.events.iter().filter_map(|e| if let ChatEvent::TurnEnded { end } = e { Some(*end) } else { None }).collect();
    assert_eq!(ends, [TurnEnd::Completed, TurnEnd::Interrupted, TurnEnd::Completed]);
    let context = c.texts().into_iter().filter(|t| t.starts_with("## Context Usage")).count();
    assert_eq!(context, 1, "la risposta di un comando non si ripete");
}

// ---------- permessi ----------

#[test]
fn permissions_say_what_will_happen() {
    let mut c = Chat::ready();
    c.user("vai");
    let mut ask = |id: &str, tool: &str, input: Value| {
        c.message(permission(id, tool, input));
        let Some(Pending::Permission(r)) = c.chat.pending().last().cloned() else { panic!("{tool}") };
        assert_eq!((r.id.as_str(), r.cwd.as_deref()), (id, Some("C:\\prova")));
        r
    };
    let r = ask("1", "PowerShell", json!({ "command": "npm test", "description": "Lancia i test" }));
    assert_eq!((&r.what, r.reason.as_deref()), (&PermissionKind::Command { command: "npm test".into() }, Some("Lancia i test")));
    assert_eq!(r.step, None, "il passo non è mai arrivato");

    let r = ask("2", "Edit", json!({ "file_path": "C:\\Prova\\src\\a.rs", "old_string": "uno", "new_string": "due" }));
    let PermissionKind::Edit { changes, .. } = &r.what else { panic!("{r:?}") };
    assert_eq!((changes[0].path.as_str(), changes[0].diff.counts(), &changes[0].kind), ("src/a.rs", (1, 1), &ChangeKind::Modify));

    let r = ask("3", "mcp__db__query", json!({ "sql": "select 1" }));
    assert!(matches!(&r.what, PermissionKind::Tool { name, input } if name == "db/query" && input.contains("select 1")));
    let r = ask("4", "WebFetch", json!({ "url": "https://docs.rs/x", "prompt": "leggi" }));
    assert_eq!(r.what, PermissionKind::Fetch { url: "https://docs.rs/x".into() });
    // Strumenti che eseguono altro: niente «consenti sempre» con qualsiasi parametro.
    let r = ask("5", "Monitor", json!({ "command": "tail -f x & calc" }));
    assert!(matches!(r.what, PermissionKind::Command { .. }) && Rule::for_request(&r).is_none());
    let r = ask("6", "Skill", json!({ "skill": "verify" }));
    assert!(matches!(r.what, PermissionKind::Other { .. }) && Rule::for_request(&r).is_none());
}

fn asked(c: &mut Chat, tool: &str, input: Value) -> PermissionRequest {
    let id = format!("r{}", c.chat.pending().len());
    c.message(permission(&id, tool, input));
    let Some(Pending::Permission(r)) = c.chat.pending().last().cloned() else { panic!("{tool}") };
    r
}

#[test]
fn a_permission_hides_no_parameter() {
    let mut c = Chat::ready();
    c.user("vai");
    let edit = json!({ "file_path": "C:\\prova\\a.rs", "old_string": "a", "new_string": "b", "replace_all": true });
    assert_eq!(asked(&mut c, "Edit", edit).reason.as_deref(), Some("replace_all: true"));
    let edit = json!({ "file_path": "C:\\prova\\a.rs", "old_string": "a", "new_string": "b", "replace_all": false });
    assert_eq!(asked(&mut c, "Edit", edit).reason, None);
    let cell = json!({ "notebook_path": "C:\\prova\\a.ipynb", "new_source": "", "edit_mode": "delete", "cell_id": "x" });
    let reason = asked(&mut c, "NotebookEdit", cell).reason.unwrap();
    assert!(reason.contains("edit_mode: delete") && reason.contains("cell_id: x"), "{reason}");
    let r = asked(&mut c, "Bash", json!({ "command": "npm test", "description": "Prova", "run_in_background": true }));
    assert_eq!(r.reason.as_deref(), Some("Prova\nrun_in_background: true"));
    let r = asked(&mut c, "Bash", json!({ "command": "npm test", "dangerouslyDisableSandbox": true }));
    assert!(matches!(&r.what, PermissionKind::Other { detail, .. } if detail.contains("dangerouslyDisableSandbox")));
    assert_eq!(Rule::for_request(&r), None);
}

#[test]
fn writing_over_a_file_shows_what_changes() {
    let path = std::env::temp_dir().join(format!("spritzer-chat-write-{}.txt", std::process::id()));
    std::fs::write(&path, "uno\ndue\n").unwrap();
    let mut c = Chat::ready();
    c.user("vai");
    let mut write = |content: &str| {
        let r = asked(&mut c, "Write", json!({ "file_path": path.display().to_string(), "content": content }));
        let PermissionKind::Edit { changes, .. } = r.what else { panic!() };
        (changes[0].kind.clone(), changes[0].diff.counts())
    };
    assert_eq!(write("uno\ntre\n"), (ChangeKind::Modify, (1, 1)));
    assert_eq!(write(""), (ChangeKind::Modify, (0, 2)), "svuotarlo si vede");
    std::fs::remove_file(&path).unwrap();
    assert_eq!(write("uno\n"), (ChangeKind::Add, (1, 0)));
}

/// Dopo un `cd` la shell può essere altrove: la cartella non si dichiara e «sempre» non vale più.
#[test]
fn the_folder_is_unknown_after_a_change_of_folder() {
    let mut c = Chat::ready();
    c.user("vai");
    let run = |c: &mut Chat, id: &str, command: &str| {
        let content = json!([{ "type": "tool_use", "id": id, "name": "Bash", "input": { "command": command } }]);
        c.message(json!({ "type": "assistant", "message": { "id": id, "content": content }, "parent_tool_use_id": null }));
        let result = json!([{ "type": "tool_result", "tool_use_id": id, "content": "ok" }]);
        c.message(json!({ "type": "user", "message": { "content": result }, "parent_tool_use_id": null }));
    };
    run(&mut c, "a", "npm test");
    let before = asked(&mut c, "Bash", json!({ "command": "npm test" }));
    let rule = Rule::for_request(&before).unwrap();
    run(&mut c, "b", "cd src && ls");
    let after = asked(&mut c, "Bash", json!({ "command": "npm test" }));
    assert_eq!((after.cwd.as_deref(), Rule::for_request(&after), rule.covers(&after)), (None, None, false));
    let edit = asked(&mut c, "Edit", json!({ "file_path": "C:\\prova\\a.rs", "old_string": "a", "new_string": "b" }));
    assert!(edit.cwd.is_some(), "i file hanno percorsi interi");
    for (command, moves) in [("Set-Location x; ls", true), ("(cd x)", true), ("abcd cd-rom", false), ("git log", false)] {
        assert_eq!(changes_folder(command), moves, "{command}");
    }
}

#[test]
fn a_denial_carries_the_users_words() {
    let mut c = Chat::ready();
    c.user("vai");
    c.message(permission("1", "Bash", json!({ "command": "rm x" })));
    c.answer("1", Reply::Deny { message: Some(" usa git rm ".into()) });
    assert_eq!(c.verdicts()[0], &json!({ "behavior": "deny", "message": "The user denied this action. The user said: usa git rm" }));
}

#[test]
fn unknown_requests_get_an_answer() {
    let mut c = Chat::ready();
    c.message(json!({ "type": "control_request", "request_id": "9", "request": { "subtype": "elicitation" } }));
    assert_eq!((c.sent[0]["response"]["subtype"].as_str(), c.sent[0]["response"]["request_id"].as_str()), (Some("error"), Some("9")));
    assert!(c.events.is_empty());
    c.message(json!({ "type": "ologramma" }));
    c.message(json!({ "type": "system", "subtype": "ologramma" }));
    assert!(c.events.is_empty());
}

#[test]
fn a_background_subagent_keeps_its_request_after_the_turn() {
    let mut c = Chat::ready();
    c.user("vai");
    let mut ask = permission("1", "Bash", json!({ "command": "ls" }));
    ask["request"]["agent_id"] = "a1".into();
    c.message(ask);
    c.message(ok());
    assert_eq!((c.chat.turn_started(), c.chat.pending().len()), (None, 1));
    c.answer("1", Reply::Allow);
    assert_eq!(c.verdicts().len(), 1);
}

// ---------- modello, livello, modalità ----------

#[test]
fn model_and_effort_change_from_the_next_message() {
    let mut c = Chat::ready();
    c.user("vai");
    c.sent.clear();
    let out = c.chat.set_model("haiku", 0);
    c.act(out);
    let out = c.chat.set_effort("low", 0);
    c.act(out);
    assert!(c.sent.is_empty(), "a turno in corso si aspetta");
    let out = c.chat.set_mode(PermissionMode::AcceptEdits, 0);
    c.act(out);
    assert_eq!(c.sent[0]["request"], json!({ "subtype": "set_permission_mode", "mode": "acceptEdits" }), "la modalità vale subito");
    c.message(ok());
    assert_eq!(c.sent[1]["request"], json!({ "subtype": "set_model", "model": "haiku" }));
    assert_eq!(c.sent[2]["request"], json!({ "subtype": "apply_flag_settings", "settings": { "effortLevel": "low" } }));

    c.reply("set_model", json!({ "subtype": "error", "error": "Model 'haiku' not found", "model": "claude-opus-5-6" }));
    assert_eq!(c.chat.model(), Some("default"), "torna quello vero");
    assert_eq!(c.errors().len(), 1);
    c.reply("get_settings", json!({ "subtype": "success", "response": { "applied": { "model": "claude-opus-5-6", "effort": "high" } } }));
    assert_eq!(c.chat.effort(), Some("high"));
}

/// Con una modalità più larga l'agente potrebbe chiudere da sé la richiesta che si sta guardando:
/// la modalità parte quando l'utente ha risposto.
#[test]
fn a_looser_mode_waits_for_the_open_request() {
    let modes = |c: &Chat| c.sent.iter().filter(|m| m["request"]["subtype"] == "set_permission_mode").map(|m| m["request"]["mode"].clone()).collect::<Vec<_>>();
    let mut c = Chat::ready();
    c.user("vai");
    c.message(permission("a", "Bash", json!({ "command": "npm test" })));
    c.message(permission("b", "Bash", json!({ "command": "ls" })));
    c.sent.clear();
    let out = c.chat.set_mode(PermissionMode::AcceptEdits, 0);
    c.act(out);
    assert!(c.sent.is_empty());
    c.answer("a", Reply::Allow);
    assert!(modes(&c).is_empty(), "ne resta una");
    c.answer("b", Reply::Deny { message: None });
    assert_eq!(modes(&c), ["acceptEdits"]);
    assert_eq!(c.chat.mode(), PermissionMode::AcceptEdits);

    // Una più stretta vale subito, e prende il posto di quella che aspettava.
    c.message(permission("d", "Bash", json!({ "command": "ls" })));
    c.sent.clear();
    for mode in [PermissionMode::Auto, PermissionMode::Ask] {
        let out = c.chat.set_mode(mode, 0);
        c.act(out);
    }
    assert_eq!(modes(&c), ["default"]);
    c.message(json!({ "type": "control_cancel_request", "request_id": "d" }));
    assert_eq!(modes(&c), ["default"]);
}

#[test]
fn a_refused_mode_goes_back_and_the_agents_own_changes_are_followed() {
    let mut c = Chat::ready();
    let out = c.chat.set_mode(PermissionMode::Auto, 0);
    c.act(out);
    c.reply("set_permission_mode", json!({ "subtype": "error", "error": "no" }));
    assert_eq!((c.chat.mode(), c.errors().len()), (PermissionMode::Ask, 1));
    c.message(json!({ "type": "system", "subtype": "status", "status": null, "permissionMode": "plan" }));
    assert_eq!(c.chat.mode(), PermissionMode::Plan);
}

// ---------- turni ed errori ----------

#[test]
fn errors_of_a_turn_are_readable() {
    // Risposta vera senza accesso.
    let mut c = Chat::ready();
    c.user("ciao");
    c.message(json!({
        "type": "assistant", "parent_tool_use_id": null, "error": "authentication_failed",
        "message": { "id": "x", "model": "<synthetic>", "content": [{ "type": "text", "text": "Not logged in · Please run /login" }] }
    }));
    c.message(json!({ "type": "result", "subtype": "success", "is_error": true, "terminal_reason": "api_error", "result": "Not logged in · Please run /login" }));
    assert!(c.errors()[0].kind == ErrorKind::Auth && c.errors()[0].needs_terminal());
    assert_eq!((c.texts().len(), c.chat.activity()), (0, Activity::Failed));

    for (code, status, said, kind) in [
        ("rate_limit", None, "", ErrorKind::Limit),
        ("", Some(429), "", ErrorKind::Limit),
        ("", None, "You've hit your limit · resets 5pm", ErrorKind::Limit),
        ("", Some(401), "", ErrorKind::Auth),
        ("server_error", Some(529), "Overloaded", ErrorKind::Other),
    ] {
        assert_eq!(turn_error(code, status, "", said).kind, kind, "{code} {status:?} {said}");
    }

    let mut none = presentation();
    none["response"]["response"]["account"] = json!({ "tokenSource": "none", "apiProvider": "firstParty" });
    let mut c = Chat::new(&options());
    c.message(none);
    assert_eq!(c.errors()[0].kind, ErrorKind::Auth, "si sa già prima del primo messaggio");
}

#[test]
fn a_turn_started_by_the_agent_is_followed_to_the_end() {
    let mut c = Chat::ready();
    let start = json!({ "type": "message_start", "message": { "id": "m", "model": "claude-haiku-5-5" } });
    c.message(json!({ "type": "stream_event", "event": start, "parent_tool_use_id": null }));
    assert_eq!(c.chat.activity(), Activity::Working);
    c.message(ok());
    assert_eq!(c.chat.activity(), Activity::Done);
    let ended = c.events.len();
    c.message(ok());
    assert!(!c.events[ended..].iter().any(|e| matches!(e, ChatEvent::TurnEnded { .. })), "nessun turno da chiudere");
}

#[test]
fn a_command_that_only_has_a_result_is_shown() {
    let mut c = Chat::ready();
    c.user("/qualcosa");
    c.message(json!({ "type": "result", "subtype": "success", "is_error": false, "result": "Fatto." }));
    assert_eq!(c.texts(), ["Fatto."]);
}

#[test]
fn status_is_shown_only_while_it_lasts() {
    let mut c = Chat::ready();
    c.user("/compact");
    c.events.clear();
    c.message(json!({ "type": "system", "subtype": "status", "status": "requesting" }));
    assert!(c.events.is_empty());
    c.message(json!({ "type": "system", "subtype": "status", "status": "compacting" }));
    assert!(c.chat.status().is_some());
    c.message(json!({ "type": "system", "subtype": "compact_boundary" }));
    assert_eq!(c.chat.status(), None);
}

/// Il contesto si chiede quando nessuna risposta lo dice: all'avvio, dopo `/compact` e col modello
/// cambiato.
#[test]
fn the_context_is_asked_when_no_answer_tells_it() {
    fn asked(c: &mut Chat) -> Option<String> {
        let sent = std::mem::take(&mut c.sent);
        let r = sent.iter().find(|m| m["request"]["subtype"] == "get_context_usage")?;
        Some(r["request_id"].as_str().unwrap().to_string())
    }
    fn tell(c: &mut Chat, id: &str, tokens: u64) {
        let response = json!({ "subtype": "success", "request_id": id, "response": { "totalTokens": tokens, "rawMaxTokens": 400_000 } });
        c.message(json!({ "type": "control_response", "response": response }));
    }
    let delta = json!({ "type": "stream_event", "parent_tool_use_id": null, "event": { "type": "message_delta", "usage": { "input_tokens": 90_000, "output_tokens": 10 } } });
    let result = json!({ "type": "result", "subtype": "success", "result": "" });

    let mut c = Chat::new(&options());
    c.message(presentation());
    let id = asked(&mut c).expect("all'avvio");
    tell(&mut c, &id, 27_000);
    assert_eq!((c.chat.usage().context_used, c.chat.usage().context_window), (Some(27_000), None));
    c.user("ciao");
    c.message(delta.clone());
    c.message(result.clone());
    assert_eq!(c.chat.usage().context_used, Some(90_010));
    assert!(asked(&mut c).is_none(), "la risposta l'ha già detto");

    c.user("/compact");
    c.message(json!({ "type": "system", "subtype": "compact_boundary", "compact_metadata": { "post_tokens": 7_827 } }));
    c.message(result.clone());
    let id = asked(&mut c).expect("dopo /compact");
    tell(&mut c, &id, 28_720);
    assert_eq!(c.chat.usage().context_used, Some(28_720));

    // Compattazione automatica: il turno va avanti e la risposta dopo dice già tutto.
    c.user("ancora");
    c.message(json!({ "type": "system", "subtype": "compact_boundary" }));
    c.message(delta);
    c.message(result);
    assert!(asked(&mut c).is_none());

    let out = c.chat.set_model("sonnet", 0);
    c.act(out);
    c.reply("set_model", json!({ "model": "sonnet" }));
    let id = asked(&mut c).expect("col modello nuovo");
    // Una domanda a cui non si è ancora risposto è superata dalla prima risposta del modello.
    c.user("e adesso");
    c.message(json!({ "type": "stream_event", "parent_tool_use_id": null, "event": { "type": "message_delta", "usage": { "input_tokens": 500, "output_tokens": 1 } } }));
    tell(&mut c, &id, 3);
    assert_eq!(c.chat.usage().context_used, Some(501));
}

// ---------- strumenti ----------

#[test]
fn todo_lists_come_from_both_kinds_of_tools() {
    let mut c = Chat::ready();
    c.user("vai");
    let mut run = |id: &str, name: &str, input: Value, result: Value| {
        let tool = json!({ "type": "tool_use", "id": id, "name": name, "input": input });
        c.message(json!({ "type": "assistant", "message": { "id": id, "content": [tool] }, "parent_tool_use_id": null }));
        let done = json!({ "type": "tool_result", "tool_use_id": id, "content": "ok" });
        c.message(json!({ "type": "user", "message": { "content": [done] }, "parent_tool_use_id": null, "tool_use_result": result }));
        assert!(c.steps().is_empty(), "le attività non sono passi");
        c.chat.todos().iter().map(|t| (t.text.clone(), t.status)).collect::<Vec<_>>()
    };
    let list = json!({ "todos": [{ "content": "uno", "status": "completed" }, { "content": "due", "status": "in_progress" }] });
    assert_eq!(run("a", "TodoWrite", list, json!({})), [("uno".into(), TodoStatus::Done), ("due".into(), TodoStatus::Active)]);

    run("b", "TaskCreate", json!({ "subject": "leggi" }), json!({ "task": { "id": "1", "subject": "leggi" } }));
    run("c", "TaskCreate", json!({ "subject": "scrivi" }), json!({ "task": { "id": "2", "subject": "scrivi" } }));
    let got = run("d", "TaskUpdate", json!({ "taskId": "1", "status": "completed" }), json!({}));
    assert_eq!(got, [("leggi".into(), TodoStatus::Done), ("scrivi".into(), TodoStatus::Pending)]);
    assert_eq!(run("e", "TaskUpdate", json!({ "taskId": "2", "status": "deleted" }), json!({})).len(), 1);
    // Un aggiornamento a un'attività sconosciuta (sessione ripresa) non svuota l'elenco.
    assert_eq!(run("f", "TaskUpdate", json!({ "taskId": "9", "status": "completed" }), json!({})).len(), 1);
}

#[test]
fn failed_commands_keep_code_and_output() {
    let mut c = Chat::ready();
    c.user("vai");
    let tool = json!({ "type": "tool_use", "id": "t", "name": "Bash", "input": { "command": "cargo test" } });
    c.message(json!({ "type": "assistant", "message": { "id": "m", "content": [tool] }, "parent_tool_use_id": null }));
    let done = json!({ "type": "tool_result", "tool_use_id": "t", "is_error": true, "content": "Exit code 101\nrotto" });
    c.message(json!({ "type": "user", "message": { "content": [done] }, "parent_tool_use_id": null, "tool_use_result": "Error: Exit code 101\nrotto" }));
    let s = c.steps()[0];
    assert_eq!((s.status, s.exit_code, s.output.as_str()), (StepStatus::Failed, Some(101), "Exit code 101\nrotto"));
}

#[test]
fn overwriting_a_file_already_read_is_a_change() {
    let mut a = Claude::new(&options());
    let write = json!({ "file_path": "C:/prova/a.txt", "content": "x" });
    assert_eq!(a.proposed("1", "Write", &write).kind, ChangeKind::Add);
    a.seen_files.insert(file_key("C:\\PROVA\\a.txt"));
    assert_eq!(a.proposed("1", "Write", &write).kind, ChangeKind::Modify);
}

#[test]
fn paths_are_relative_only_inside_the_folder() {
    let a = Claude::new(&options());
    assert_eq!(a.relative("c:\\Prova\\src\\Città.rs"), "src/Città.rs");
    for p in ["C:\\prova", "C:\\provami\\a.rs", "C:\\prova\\..\\a.rs", "D:\\a.rs", ""] {
        assert_eq!(a.relative(p), p);
    }
}

#[test]
fn attachments_are_embedded_or_named() {
    let dir = std::env::temp_dir().join(format!("spritzer-claude-allegati-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let png = dir.join("a.png");
    std::fs::write(&png, b"abc").unwrap();
    let file = |p: &std::path::Path, mime: &str| Attachment { path: p.display().to_string(), mime: mime.into() };
    let missing = dir.join("manca.png");
    let attachments = vec![file(&png, "image/png"), file(&missing, "image/png"), file(&png, "text/plain")];
    let content = user_content(&UserMessage { text: "guarda".into(), attachments, ..Default::default() });
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(content.len(), 2);
    assert_eq!(content[0]["source"], json!({ "type": "base64", "media_type": "image/png", "data": "YWJj" }));
    assert_eq!(content[1]["text"], format!("guarda\n@\"{}\"\n@\"{}\"", missing.display(), png.display()));
}

/// Un comando e un subagente in secondo piano tengono acceso l'agente finché non finiscono davvero.
#[test]
fn background_work_holds_the_agent() {
    let mut c = Chat::ready();
    c.user("vai");
    let call = |c: &mut Chat, id: &str, name: &str, input: Value, result: Value| {
        c.message(json!({ "type": "assistant", "message": { "id": format!("m-{id}"), "content": [{ "type": "tool_use", "id": id, "name": name, "input": input }] } }));
        c.message(json!({ "type": "user", "message": { "content": [{ "type": "tool_result", "tool_use_id": id, "content": "avviato" }] }, "tool_use_result": result }));
    };
    call(&mut c, "a", "Bash", json!({ "command": "ls" }), json!({ "stdout": "" }));
    assert!(!c.adapter.holds());
    call(&mut c, "b", "Bash", json!({ "command": "npm start", "run_in_background": true }), json!({ "backgroundTaskId": "k1" }));
    // Anche senza che l'agente l'abbia chiesto: può andarci da solo.
    call(&mut c, "g", "Agent", json!({ "description": "Cerca", "prompt": "cerca", "subagent_type": "Explore" }), json!({ "status": "async_launched", "agentId": "k2" }));
    c.message(json!({ "type": "result", "subtype": "success", "is_error": false, "result": "" }));
    let status = |c: &Chat, id: &str| c.chat.entries().iter().find_map(|e| if let EntryKind::Step(s) = &e.kind { (s.step.id == id).then_some(s.status) } else { None });
    assert!(c.adapter.holds());
    assert_eq!(status(&c, "g"), Some(StepStatus::Running));
    let over = |id: &str| json!({ "type": "system", "subtype": "task_notification", "tool_use_id": id, "status": "completed" });
    c.message(over("g"));
    assert_eq!(status(&c, "g"), Some(StepStatus::Done));
    assert!(c.adapter.holds(), "il comando è ancora acceso");
    c.message(over("b"));
    assert!(!c.adapter.holds());
}

/// Di un subagente si sa il tipo da subito e il modello vero dai suoi messaggi o dal risultato.
#[test]
fn a_subagent_tells_its_type_and_model() {
    let mut c = Chat::ready();
    c.user("vai");
    let spawn = |c: &mut Chat, id: &str, input: Value| {
        c.message(json!({ "type": "assistant", "message": { "id": format!("m-{id}"), "content": [{ "type": "tool_use", "id": id, "name": "Agent", "input": input }] } }));
    };
    let who = |c: &Chat, id: &str| c.chat.entries().iter().find_map(|e| if let EntryKind::Step(s) = &e.kind { (s.step.id == id).then(|| s.step.who()) } else { None }).flatten();
    spawn(&mut c, "a", json!({ "description": "Cerca", "prompt": "cerca", "subagent_type": "Explore", "model": "haiku" }));
    assert_eq!(who(&c, "a").as_deref(), Some("Explore · haiku"));
    for model in ["claude-haiku-5-5", "<synthetic>"] {
        c.message(json!({ "type": "assistant", "parent_tool_use_id": "a", "message": { "id": "x", "model": model, "content": [] } }));
    }
    assert_eq!(who(&c, "a").as_deref(), Some("Explore · claude-haiku-5-5"));
    spawn(&mut c, "b", json!({ "description": "Prova", "prompt": "prova" }));
    assert_eq!(who(&c, "b").as_deref(), Some("general-purpose"));
    c.message(json!({ "type": "user", "message": { "content": [{ "type": "tool_result", "tool_use_id": "b", "content": "ok" }] }, "tool_use_result": { "status": "async_launched", "agentId": "k", "resolvedModel": "claude-opus-5-6" } }));
    assert_eq!(who(&c, "b").as_deref(), Some("general-purpose · claude-opus-5-6"));
}

#[test]
fn smallmonk_analyst_starts_without_user_mcp_plugins_hooks_and_tools() {
    let (normal, _) = launch(&options()).unwrap();
    let (alone, _) = launch(&StartOptions { isolated: true, ..options() }).unwrap();
    for arg in ["--safe-mode", "--strict-mcp-config", "--tools="] {
        assert!(alone.args.iter().any(|a| a == arg), "{arg}");
        assert!(!normal.args.iter().any(|a| a == arg), "le conversazioni non cambiano: {arg}");
    }
    assert!(alone.args.starts_with(&normal.args), "il resto è lo stesso, permessi compresi");
}

/// Il menu in mezzo al testo propone le skill anche prima del primo messaggio.
#[test]
fn all_avvio_chiede_quali_comandi_sono_skill() {
    let mut c = Chat::new(&options());
    c.message(presentation());
    let asked = c.sent.iter().find(|m| m["request"]["subtype"] == "reload_skills").cloned().expect("nessuna richiesta");
    let answer = json!({ "skills": [{ "name": "dataviz", "description": "" }] });
    c.message(json!({ "type": "control_response", "response": { "subtype": "success", "request_id": asked["request_id"], "response": answer } }));
    let skills: Vec<_> = c.chat.slash_commands().iter().filter(|c| c.skill).map(|c| c.name.as_str()).collect();
    assert_eq!(skills, ["dataviz"]);
}

#[test]
fn comandi_fuori_turno_btw_mcp_skills() {
    let mut c = Chat::ready();
    let aside = |c: &mut Chat, line: &str| {
        let mut io = Io::default();
        c.adapter.command(ChatCommand::Aside { text: line.into() }, &mut io);
        c.take(io);
        c.sent.last().cloned().unwrap_or_default()
    };
    let answer = |c: &mut Chat, sent: &Value, data: Value| {
        c.message(json!({ "type": "control_response", "response": { "subtype": "success", "request_id": sent["request_id"], "response": data } }));
        match c.events.last() {
            Some(ChatEvent::TextDone { text: Some(t), .. }) => t.clone(),
            _ => String::new(),
        }
    };
    let sent = aside(&mut c, "/btw che ora è?");
    assert_eq!(sent["request"], json!({ "subtype": "side_question", "question": "che ora è?" }));
    let said = answer(&mut c, &sent, json!({ "response": "le tre" }));
    assert!(said.starts_with("> /btw che ora è?") && said.ends_with("le tre"), "{said}");

    let sent = aside(&mut c, "/mcp disable mio server");
    assert_eq!(sent["request"], json!({ "subtype": "mcp_toggle", "serverName": "mio server", "enabled": false }));
    answer(&mut c, &sent, json!({}));
    let list = c.sent.last().cloned().unwrap();
    assert_eq!(list["request"]["subtype"], "mcp_status", "dopo un cambio si rilegge l'elenco");
    let said = answer(&mut c, &list, json!({ "mcpServers": [{ "name": "mio server", "status": "disabled", "scope": "user" }] }));
    assert!(said.contains("**mio server**: disabled"), "{said}");

    assert!(!c.adapter.customized());
    let sent = aside(&mut c, "/skills off tdd");
    assert_eq!(sent["request"]["settings"], json!({ "skillOverrides": { "tdd": "off" } }));
    answer(&mut c, &sent, Value::Null);
    assert!(c.adapter.customized(), "a riposo non si spegne");
    let sent = aside(&mut c, "/skills");
    let said = answer(&mut c, &sent, json!({ "skills": [{ "name": "pr", "description": "Scrive PR. Altro." }] }));
    assert!(said.contains("- `pr`: Scrive PR\n") && said.contains("`tdd`"), "{said}");
}
