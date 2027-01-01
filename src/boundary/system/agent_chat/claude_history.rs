//! Messaggi di una sessione di Claude Code dal suo transcript
//! (`<claude home>\projects\…\<sessione>.jsonl`), per aprire in conversazione una sessione nata, o
//! andata avanti, nel terminale.
//!
//! Le righe `assistant` e i risultati degli strumenti hanno la stessa forma dei messaggi dal vivo:
//! li traduce lo stesso adattatore. Qui ci sono i messaggi dell'utente, i confini dei turni e le
//! domande con le loro risposte, che dal vivo passano dalle `control_request`.

use super::*;
use crate::boundary::system::usage::{ClaudeContext, MsgUsage, parse_rfc3339};
use crate::entity::chat::Recorded;

/// Testi che Claude Code scrive al posto dell'utente.
const INJECTED: [&str; 8] =
    ["<local-command-", "<system-reminder>", "<task-notification", "<bash-", "<user-prompt-submit-hook", "<command-message>", "[Image: source:", crate::entity::agent_env::CONTEXT_TAG];
const INTERRUPTED: &str = "[Request interrupted by user";

/// Eventi di un transcript, o della sua parte finale. Le righe rotte o sconosciute si saltano.
pub fn history(transcript: &str, cwd: &str) -> Vec<Recorded> {
    let options = StartOptions { cwd: cwd.into(), ..StartOptions::default() };
    let mut r = Reader { adapter: Claude::new(&options), out: Vec::new(), at: 0, turn: false, finished: false, users: 0, asked: HashMap::new(), context: ClaudeContext::default() };
    for line in transcript.lines() {
        // Le altre righe (richieste al servizio, istantanee dei file) sono molte e grandi.
        if ["\"user\"", "\"assistant\"", "\"queued_command\"", "\"compact_boundary\""].iter().any(|k| line.contains(k))
            && let Ok(v) = serde_json::from_str(line)
        {
            r.line(v);
        }
    }
    r.end_turn(if r.finished { TurnEnd::Completed } else { TurnEnd::Interrupted });
    if let Some(used) = r.context.used() {
        r.push(ChatEvent::Usage { usage: Usage { context_used: Some(used), ..Usage::default() } });
    }
    r.out
}

struct Reader {
    adapter: Claude,
    out: Vec<Recorded>,
    /// Momento della riga (millisecondi Unix), mai all'indietro.
    at: u64,
    turn: bool,
    /// L'ultima risposta non aspettava strumenti: il turno era finito.
    finished: bool,
    users: u32,
    /// Domande senza risposta: id dello strumento → domande (vuote per un piano).
    asked: HashMap<String, Vec<Question>>,
    context: ClaudeContext,
}

impl Reader {
    fn push(&mut self, event: ChatEvent) {
        self.out.push(Recorded { at: self.at, event });
    }

    fn end_turn(&mut self, end: TurnEnd) {
        if std::mem::take(&mut self.turn) {
            self.push(ChatEvent::TurnEnded { end });
        }
    }

    fn line(&mut self, mut v: Value) {
        if ["isSidechain", "isMeta", "isCompactSummary"].iter().any(|k| v[*k] == true) {
            return;
        }
        let before = self.at;
        self.at = v["timestamp"].as_str().and_then(millis).unwrap_or(0).max(before);
        match text(&v, "type") {
            "assistant" => self.assistant(v, before),
            "user" if by_user(&v) => {
                let results: Vec<Value> = v["message"]["content"].as_array().into_iter().flatten().filter(|b| b["type"] == "tool_result").cloned().collect();
                if results.is_empty() {
                    self.user(&v["message"]["content"]);
                    return;
                }
                v["tool_use_result"] = v["toolUseResult"].take();
                results.iter().for_each(|b| self.answered(b, &v["tool_use_result"]));
                self.finished = false;
                self.adapt(v, before);
            }
            // Messaggio mandato mentre l'agente lavorava.
            "attachment" => {
                let a = &v["attachment"];
                if a["type"] == "queued_command" && a["commandMode"] == "prompt" && by_user(a) {
                    self.user(&a["prompt"]);
                }
            }
            "system" if v["subtype"] == "compact_boundary" => self.context.compacted(&v),
            _ => {}
        }
    }

    fn user(&mut self, content: &Value) {
        let (words, images) = said(content);
        if words.starts_with(INTERRUPTED) {
            return self.end_turn(TurnEnd::Interrupted);
        }
        if words.is_empty() && images.is_empty() {
            return;
        }
        self.end_turn(TurnEnd::Completed);
        self.users += 1;
        // Non si confondono con gli id che dà la conversazione (`u1`), usati anche per la coda.
        let message = UserMessage { id: format!("h{}", self.users), attachments: images, ..UserMessage::text(words) };
        self.push(ChatEvent::User { message });
        (self.turn, self.finished) = (true, false);
    }

    fn assistant(&mut self, v: Value, before: u64) {
        if !self.turn {
            self.turn = true;
            self.push(ChatEvent::TurnStarted);
        }
        if v["isApiErrorMessage"] == true {
            let error = turn_error(text(&v, "error"), v["apiErrorStatus"].as_u64(), "", &said(&v["message"]["content"]).0);
            self.push(ChatEvent::Error { error });
            return self.end_turn(TurnEnd::Failed);
        }
        self.finished = v["message"]["stop_reason"] != "tool_use";
        // `<synthetic>`: scritto da Claude Code, non dal modello.
        if v["message"]["usage"].is_object() && !text(&v["message"], "model").starts_with('<') {
            self.context.reply(&MsgUsage::from_json(&v["message"]["usage"]));
        }
        let blocks: Vec<Value> = v["message"]["content"].as_array().into_iter().flatten().filter(|b| b["type"] == "tool_use").cloned().collect();
        self.adapt(v, before);
        for b in blocks {
            let (id, input) = (text(&b, "id").to_string(), &b["input"]);
            match text(&b, "name") {
                "ExitPlanMode" if !text(input, "plan").is_empty() => {
                    self.push(ChatEvent::Plan { request: PlanRequest { id: id.clone(), text: text(input, "plan").to_string() } });
                    self.asked.insert(id, Vec::new());
                }
                "AskUserQuestion" => {
                    let questions = questions(input);
                    self.push(ChatEvent::Question { request: QuestionRequest { id: id.clone(), questions: questions.clone() } });
                    self.asked.insert(id, questions);
                }
                _ => {}
            }
        }
    }

    /// Risposta a una domanda o a un piano, se `block` è il risultato di uno dei due.
    fn answered(&mut self, block: &Value, result: &Value) {
        let id = text(block, "tool_use_id");
        let Some(questions) = self.asked.remove(id) else { return };
        let answer = |q: &Question| Answer { choices: Vec::new(), text: result["answers"][q.text.as_str()].as_str().map(Into::into) };
        let reply = if block["is_error"] == true {
            Reply::Deny { message: None }
        } else if questions.is_empty() {
            Reply::Approve { mode: PermissionMode::Ask }
        } else {
            Reply::Answers { answers: questions.iter().map(answer).collect() }
        };
        self.push(ChatEvent::Answered { id: id.to_string(), reply: Some(reply), rule: None, auto: false });
    }

    /// Riga tradotta dall'adattatore dei messaggi dal vivo.
    fn adapt(&mut self, v: Value, before: u64) {
        let mut io = Io::default();
        self.adapter.message(v, &mut io);
        for event in io.events {
            match event {
                // Il testo del ragionamento spesso non è nel transcript.
                ChatEvent::ThinkingDone { text: None, .. } => {}
                ChatEvent::ThinkingDone { item, text } => {
                    // La riga si scrive alla fine: il ragionamento è cominciato dopo quella prima.
                    let start = ChatEvent::Thinking { item: item.clone(), text: String::new() };
                    self.out.push(Recorded { at: if before == 0 { self.at } else { before }, event: start });
                    self.push(ChatEvent::ThinkingDone { item, text });
                }
                ChatEvent::StepDone { id, status: StepStatus::Failed, output: Some(o), .. } if o.contains("doesn't want to proceed with this tool use") => {
                    self.push(ChatEvent::StepDone { id, status: StepStatus::Denied, summary: None, output: None, exit_code: None });
                }
                event => self.push(event),
            }
        }
    }
}

/// La riga viene dall'utente: messaggi di altri agenti e notifiche hanno la stessa forma, ma
/// `isMeta` o un'altra origine. Le versioni vecchie l'origine non la scrivono.
fn by_user(v: &Value) -> bool {
    v["isMeta"] != true && v["origin"]["kind"].as_str().is_none_or(|k| k == "human")
}

/// Parole e immagini di un messaggio scritto dall'utente; vuoto se l'ha scritto Claude Code.
fn said(content: &Value) -> (String, Vec<Attachment>) {
    let mut images = Vec::new();
    let mut parts = Vec::new();
    match content {
        Value::String(s) => parts.push(s.as_str()),
        Value::Array(blocks) => {
            for b in blocks {
                match text(b, "type") {
                    "text" => parts.push(text(b, "text")),
                    "image" => {
                        // Solo il nome da mostrare: il contenuto è nel transcript.
                        let mime = b["source"]["media_type"].as_str().unwrap_or("image/png");
                        images.push(Attachment { path: mime.replace('/', "."), mime: mime.to_string() });
                    }
                    _ => {}
                }
            }
        }
        _ => {}
    }
    let words = parts.iter().filter_map(|p| command(p).or_else(|| (!INJECTED.iter().any(|i| p.trim_start().starts_with(i))).then(|| p.trim().to_string())));
    (words.filter(|w| !w.is_empty()).collect::<Vec<_>>().join("\n"), images)
}

/// Comando con la barra, come l'ha scritto l'utente.
fn command(part: &str) -> Option<String> {
    if !part.trim_start().starts_with("<command-") {
        return None;
    }
    let tag = |name: &str| Some(part.split_once(&format!("<{name}>"))?.1.split_once(&format!("</{name}>"))?.0.trim());
    let name = tag("command-name")?;
    Some(format!("{name} {}", tag("command-args").unwrap_or_default()).trim().to_string())
}

/// Millisecondi Unix di `2026-12-27T10:00:00.123Z`.
fn millis(s: &str) -> Option<u64> {
    let secs = u64::try_from(parse_rfc3339(s)?).ok()?;
    let ms = s.get(19..23).and_then(|f| f.strip_prefix('.')?.parse::<u64>().ok()).unwrap_or(0);
    Some(secs * 1000 + ms)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::chat::{Activity, Conversation, EntryKind};

    fn at(sec: u32, mut v: Value) -> String {
        v["timestamp"] = format!("2026-12-27T10:00:{sec:02}.250Z").into();
        v.to_string()
    }

    /// Una sessione ripresa mostra subito il suo contesto, anche se dopo `/compact` non si è
    /// scritto altro.
    #[test]
    fn the_context_of_the_last_answer() {
        let answer = |sec, tokens: u64| {
            let usage = json!({ "input_tokens": 1, "cache_read_input_tokens": tokens - 1, "output_tokens": 10 });
            at(sec, json!({ "type": "assistant", "message": { "id": format!("m{sec}"), "model": "claude-opus-5-5", "stop_reason": "end_turn", "content": [{ "type": "text", "text": "ok" }], "usage": usage } }))
        };
        let used = |lines: &[String]| {
            let mut c = Conversation::default();
            for r in history(&lines.join("\n"), "C:\\prova") {
                c.apply(r.event, r.at);
            }
            c.usage().context_used
        };
        let mut lines = vec![user(1, "ciao".into())];
        assert_eq!(used(&lines), None);
        lines.extend([answer(2, 30_000), user(3, "ancora".into()), answer(4, 200_000)]);
        assert_eq!(used(&lines), Some(200_010));
        lines.push(at(5, json!({ "type": "system", "subtype": "compact_boundary", "compactMetadata": { "trigger": "manual", "postTokens": 8_000 } })));
        assert_eq!(used(&lines), Some(38_000), "istruzioni e strumenti, più ciò che resta");
    }

    fn user(sec: u32, content: Value) -> String {
        at(sec, json!({ "type": "user", "message": { "role": "user", "content": content } }))
    }

    fn assistant(sec: u32, id: &str, stop: &str, block: Value) -> String {
        at(sec, json!({ "type": "assistant", "message": { "id": id, "stop_reason": stop, "content": [block] } }))
    }

    fn result(sec: u32, id: &str, error: bool, content: &str, result: Value) -> String {
        let block = json!({ "type": "tool_result", "tool_use_id": id, "is_error": error, "content": content });
        at(sec, json!({ "type": "user", "message": { "content": [block] }, "toolUseResult": result }))
    }

    fn open(lines: &[String]) -> Conversation {
        Conversation::restore(history(&lines.join("\n"), "C:\\p")).0
    }

    #[test]
    fn a_terminal_session_becomes_a_conversation() {
        let c = open(&[
            at(0, json!({ "type": "user", "isMeta": true, "message": { "content": "contesto" } })),
            user(1, "Sistema il test".into()),
            assistant(5, "m1", "tool_use", json!({ "type": "thinking", "thinking": "Guardo." })),
            assistant(6, "m1", "tool_use", json!({ "type": "tool_use", "id": "t1", "name": "Bash", "input": { "command": "npm test" } })),
            result(8, "t1", false, "ok", json!({ "stdout": "27 passati", "stderr": "" })),
            "{ riga rotta \"user\"".to_string(),
            at(9, json!({ "type": "assistant", "isSidechain": true, "message": { "id": "x", "content": [{ "type": "text", "text": "subagente" }] } })),
            assistant(10, "m2", "end_turn", json!({ "type": "text", "text": "Fatto." })),
        ]);
        let kinds: Vec<_> = c.entries().iter().map(|e| &e.kind).collect();
        assert_eq!(kinds.len(), 4, "{kinds:#?}");
        assert!(matches!(kinds[0], EntryKind::User(m) if m.text == "Sistema il test" && m.id == "h1"));
        let EntryKind::Thinking { ended: Some(ended), .. } = kinds[1] else { panic!() };
        assert_eq!(ended - c.entries()[1].at, 4000);
        assert!(matches!(kinds[2], EntryKind::Step(s) if s.status == StepStatus::Done && s.output == "27 passati" && s.exit_code == Some(0)));
        assert!(matches!(kinds[3], EntryKind::Text { text, .. } if text == "Fatto."));
        assert_eq!((c.activity(), c.entries()[0].at % 1000), (Activity::Done, 250));
    }

    #[test]
    fn turns_end_where_they_ended_in_the_terminal() {
        let bash = json!({ "type": "tool_use", "id": "t1", "name": "Bash", "input": { "command": "dir" } });
        let c = open(&[
            user(1, "uno".into()),
            assistant(2, "m1", "tool_use", bash.clone()),
            result(3, "t1", true, "The user doesn't want to proceed with this tool use.", json!("rejected")),
            user(3, json!([{ "type": "text", "text": "[Request interrupted by user for tool use]" }])),
            user(4, "due".into()),
            assistant(5, "m2", "end_turn", json!({ "type": "text", "text": "Ecco" })),
            at(6, json!({ "type": "attachment", "attachment": { "type": "queued_command", "commandMode": "prompt", "prompt": "tre" } })),
        ]);
        let stops = c.entries().iter().filter(|e| matches!(e.kind, EntryKind::Stopped(TurnEnd::Interrupted))).count();
        assert_eq!(stops, 2, "interrotto dall'utente, e quello in corso alla chiusura");
        assert!(c.entries().iter().any(|e| matches!(&e.kind, EntryKind::Step(s) if s.status == StepStatus::Denied)));
        assert_eq!(c.sent_texts(), ["uno", "due", "tre"]);
        assert_eq!(c.activity(), Activity::Interrupted);
    }

    #[test]
    fn questions_and_plans_keep_their_answers() {
        let ask = json!({ "questions": [{ "question": "Quale?", "header": "Scelta", "options": [{ "label": "A", "description": "" }] }] });
        let c = open(&[
            user(1, "vai".into()),
            assistant(2, "m1", "tool_use", json!({ "type": "tool_use", "id": "q", "name": "AskUserQuestion", "input": ask })),
            result(3, "q", false, "ok", json!({ "answers": { "Quale?": "A" } })),
            assistant(4, "m2", "tool_use", json!({ "type": "tool_use", "id": "p", "name": "ExitPlanMode", "input": { "plan": "# Piano" } })),
            result(5, "p", true, "no", json!("no")),
        ]);
        assert!(c.entries().iter().any(|e| matches!(&e.kind, EntryKind::Question { reply: Some(Reply::Answers { answers }), .. } if answers[0].text.as_deref() == Some("A"))));
        assert!(c.entries().iter().any(|e| matches!(&e.kind, EntryKind::Plan { reply: Some(Reply::Deny { .. }), .. })));
        assert!(c.pending().is_empty());
    }

    #[test]
    fn only_what_the_user_wrote_is_a_message() {
        let words = |v: Value| said(&v).0;
        assert_eq!(words("<command-message>rivedi</command-message>\n<command-name>/rivedi</command-name>\n<command-args>src</command-args>".into()), "/rivedi src");
        assert_eq!(words("<local-command-stdout>x</local-command-stdout>".into()), "");
        assert_eq!(words("<div> non si chiude".into()), "<div> non si chiude");
        assert_eq!(words(json!([{ "type": "text", "text": "<system-reminder>x</system-reminder>" }, { "type": "text", "text": "ciao" }])), "ciao");
        let (_, images) = said(&json!([{ "type": "image", "source": { "media_type": "image/png", "data": "" } }]));
        assert_eq!(images[0].path, "image.png");
        assert!(history("", "C:\\p").is_empty());
    }

    /// Le voci in coda portano anche messaggi di altri agenti e notifiche; un formato sconosciuto
    /// si salta e il resto si legge.
    #[test]
    fn only_the_user_queues_messages() {
        let queued = |sec, mode: &str, more: Value, prompt: Value| {
            let mut a = json!({ "type": "queued_command", "commandMode": mode, "prompt": prompt });
            a.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            at(sec, json!({ "type": "attachment", "attachment": a }))
        };
        let human = json!({ "humanTurn": true, "origin": { "kind": "human" } });
        let c = open(&[
            user(1, "uno".into()),
            queued(2, "prompt", human.clone(), "due".into()),
            queued(3, "prompt", human.clone(), json!([{ "type": "image", "source": { "media_type": "image/png" } }, { "type": "text", "text": "tre" }])),
            queued(4, "prompt", json!({ "isMeta": true, "origin": { "kind": "peer" } }), "da un agente".into()),
            queued(5, "task-notification", json!({}), "notifica".into()),
            queued(6, "prompt", human, json!({ "nuovo": "formato" })),
            at(7, json!({ "type": "attachment", "attachment": "altro \"queued_command\"" })),
            at(8, json!({ "type": "user", "origin": { "kind": "task-notification" }, "message": { "content": "notifica" } })),
            user(9, "quattro".into()),
        ]);
        assert_eq!(c.sent_texts(), ["uno", "due", "tre", "quattro"]);
    }

    #[test]
    fn service_errors_close_the_turn() {
        let mut v: Value = serde_json::from_str(&assistant(2, "m", "stop_sequence", json!({ "type": "text", "text": "limit" }))).unwrap();
        (v["isApiErrorMessage"], v["error"]) = (true.into(), "rate_limit".into());
        let c = open(&[user(1, "vai".into()), v.to_string()]);
        assert!(c.entries().iter().any(|e| matches!(&e.kind, EntryKind::Error(e) if e.kind == ErrorKind::Limit)));
        assert_eq!(c.activity(), Activity::Failed);
    }
}
