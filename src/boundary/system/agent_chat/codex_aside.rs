//! `/btw`, `/mcp` e `/skills` di una conversazione con Codex.
//!
//! - `/btw` apre una copia del thread che Codex non salva (`thread/fork` con `ephemeral`), le fa la
//!   domanda in sola lettura e la lascia. Ogni permesso che la copia chiede è rifiutato.
//! - `/mcp on|off` e `/skills on|off` scrivono nella configurazione dell'utente: Codex non ha
//!   un interruttore per la sola conversazione, e la risposta lo dice.

use super::super::aside::{Order, order, say, say_answer, say_error, side_prompt, skill_line};
use super::{Codex, Io, Phase, is_safe, text, text_input};
use crate::entity::chat::{ChatError, ChatEvent};
use crate::entity::i18n::{fill, tr};
use serde_json::{Value, json};

/// Richiesta mandata, in attesa di risposta.
#[derive(Clone, Debug, PartialEq)]
enum Waiting {
    /// Copia del thread per questa domanda.
    Fork(String),
    /// Turno della copia con questo thread.
    Turn(String),
    McpList,
    /// Elenco letto per controllare il nome prima di scrivere la configurazione.
    McpFind(String, bool),
    McpWrite,
    McpReload,
    Skills,
    SkillFind(String, bool),
    SkillWrite(String, bool),
    /// La risposta non interessa.
    Quiet,
}

/// Domanda a margine in corso nella sua copia del thread.
struct Side {
    thread: String,
    question: String,
    /// Ultimo messaggio finito.
    answer: String,
}

#[derive(Default)]
pub(super) struct Asides {
    waiting: Vec<(u64, Waiting)>,
    /// Comandi arrivati prima della fine della presentazione.
    held: Vec<String>,
    sides: Vec<Side>,
}

impl Asides {
    pub(super) fn busy(&self) -> bool {
        !self.waiting.is_empty() || !self.sides.is_empty()
    }

    pub(super) fn owns(&self, thread: &str) -> bool {
        self.sides.iter().any(|s| s.thread == thread)
    }
}

/// Percorso di `mcp_servers.<nome>.enabled`, con il nome fra virgolette se serve.
fn enabled_key(name: &str) -> String {
    let plain = name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
    let name = if plain { name.to_string() } else { toml::Value::String(name.to_string()).to_string() };
    format!("mcp_servers.{name}.enabled")
}

fn servers(data: &Value) -> String {
    let line = |s: &Value| {
        let tools = s["tools"].as_object().map_or(0, |t| t.len());
        let tools = if tools > 0 { fill(" ({} strumenti)", &[&tools.to_string()]) } else { String::new() };
        let error = s["toolsError"].as_str().map(|e| format!(": {}", e.lines().next().unwrap_or_default())).unwrap_or_default();
        format!("- **{}**: {}{tools}{error}", text(s, "name"), text(s, "runtimeStatus"))
    };
    let lines: Vec<String> = data["data"].as_array().into_iter().flatten().map(line).collect();
    if lines.is_empty() {
        return tr("Nessun server MCP configurato.").to_string();
    }
    let note = tr("`/mcp off nome`, `/mcp on nome`: cambiano la configurazione di Codex, per tutte le sue conversazioni. Per aggiungerne uno: `codex mcp add` nel terminale.");
    format!("{}\n\n{note}", lines.join("\n"))
}

fn each_skill(data: &Value) -> impl Iterator<Item = &Value> {
    data["data"].as_array().into_iter().flatten().flat_map(|e| e["skills"].as_array().into_iter().flatten())
}

fn skills(data: &Value) -> String {
    let mut lines: Vec<String> = Vec::new();
    for s in each_skill(data) {
        let name = text(s, "name");
        let line = if s["enabled"] == false { fill("- `{}`: spenta", &[name]) } else { skill_line(name, text(s, "description")) };
        if !lines.contains(&line) {
            lines.push(line);
        }
    }
    if lines.is_empty() {
        return tr("Nessuna skill.").to_string();
    }
    format!("{}\n\n{}", lines.join("\n"), tr("`/skills off nome`, `/skills on nome`: cambiano la configurazione di Codex, per tutte le sue conversazioni."))
}

impl Codex {
    /// Comando scritto dall'utente, `line` compresa la barra.
    pub(super) fn aside(&mut self, line: String, io: &mut Io) {
        match &self.phase {
            Phase::Starting => return self.asides.held.push(line),
            Phase::Refused(error) => return io.events.push(ChatEvent::Error { error: error.clone() }),
            Phase::Ready => {}
        }
        match order(&line) {
            // Prima del primo turno Codex non ha ancora un thread da copiare.
            Order::Side(_) if !self.announced => say(tr("La conversazione è ancora vuota: scrivi la domanda come messaggio normale."), io),
            Order::Side(q) => {
                let params = json!({
                    "threadId": self.thread, "ephemeral": true, "excludeTurns": true, "cwd": self.cwd, "model": self.model,
                    "approvalPolicy": "untrusted", "approvalsReviewer": "user", "sandbox": "read-only",
                });
                self.aside_ask(Waiting::Fork(q.to_string()), "thread/fork", params, io);
            }
            Order::Mcp => self.mcp_list(Waiting::McpList, io),
            Order::McpSet(name, on) => self.mcp_list(Waiting::McpFind(name.to_string(), on), io),
            Order::Skills => self.skill_list(Waiting::Skills, io),
            Order::SkillSet(name, on) => self.skill_list(Waiting::SkillFind(name.to_string(), on), io),
            Order::McpReconnect(_) | Order::McpUsage => say(tr("Uso: `/mcp`, oppure `/mcp on|off nome`."), io),
            Order::SkillsUsage => say(tr("Uso: `/skills`, oppure `/skills on|off nome`."), io),
            Order::Nothing => {}
        }
    }

    /// Manda i comandi arrivati durante la presentazione.
    pub(super) fn asides_ready(&mut self, io: &mut Io) {
        for line in std::mem::take(&mut self.asides.held) {
            self.aside(line, io);
        }
    }

    fn aside_ask(&mut self, what: Waiting, method: &str, params: Value, io: &mut Io) {
        self.asked += 1;
        io.send.push(json!({ "id": self.asked, "method": method, "params": params }));
        self.asides.waiting.push((self.asked, what));
    }

    fn mcp_list(&mut self, what: Waiting, io: &mut Io) {
        let params = json!({ "threadId": self.thread, "detail": "toolsAndAuthOnly", "limit": 100 });
        self.aside_ask(what, "mcpServerStatus/list", params, io);
    }

    fn skill_list(&mut self, what: Waiting, io: &mut Io) {
        self.aside_ask(what, "skills/list", json!({ "cwds": [self.cwd], "forceReload": true }), io);
    }

    /// Risposta a una richiesta di questo modulo. `false` se non è una sua.
    pub(super) fn aside_response(&mut self, msg: &Value, io: &mut Io) -> bool {
        let Some(i) = self.asides.waiting.iter().position(|(id, _)| msg["id"] == *id) else { return false };
        let (_, what) = self.asides.waiting.remove(i);
        let data = &msg["result"];
        if let Some(error) = msg.get("error").filter(|e| !e.is_null()) {
            match what {
                Waiting::Quiet => {}
                Waiting::Turn(thread) => self.side_done(&thread, Some(text(error, "message")), io),
                _ => say_error(text(error, "message"), io),
            }
            return true;
        }
        match what {
            Waiting::Fork(question) => self.forked(question, data, io),
            Waiting::Turn(_) | Waiting::Quiet => {}
            Waiting::McpList => say(&servers(data), io),
            Waiting::McpFind(name, on) => {
                if data["data"].as_array().into_iter().flatten().any(|s| text(s, "name") == name) {
                    let params = json!({ "keyPath": enabled_key(&name), "value": on, "mergeStrategy": "upsert" });
                    self.aside_ask(Waiting::McpWrite, "config/value/write", params, io);
                } else {
                    say(&fill("Nessun server MCP si chiama `{}`.", &[&name]), io);
                }
            }
            Waiting::McpWrite => self.aside_ask(Waiting::McpReload, "config/mcpServer/reload", json!({}), io),
            Waiting::McpReload => self.mcp_list(Waiting::McpList, io),
            Waiting::Skills => say(&skills(data), io),
            // Codex scriverebbe nella configurazione anche un nome che non esiste.
            Waiting::SkillFind(name, on) => {
                if each_skill(data).any(|s| text(s, "name") == name) {
                    let params = json!({ "name": name, "enabled": on });
                    self.aside_ask(Waiting::SkillWrite(name, on), "skills/config/write", params, io);
                } else {
                    say(&fill("Nessuna skill si chiama `{}`.", &[&name]), io);
                }
            }
            Waiting::SkillWrite(name, on) => {
                let done = if on { "Skill `{}` accesa nella configurazione di Codex." } else { "Skill `{}` spenta nella configurazione di Codex." };
                say(&fill(done, &[&name]), io);
                // Il menu `/` segue.
                self.list_skills(io);
            }
        }
        true
    }

    fn forked(&mut self, question: String, data: &Value, io: &mut Io) {
        let thread = text(&data["thread"], "id").to_string();
        if thread.is_empty() {
            return say_error("thread/fork: thread.id", io);
        }
        if !is_safe(data, "sandbox") {
            self.aside_ask(Waiting::Quiet, "thread/unsubscribe", json!({ "threadId": thread }), io);
            let error = ChatError::new(crate::entity::chat::ErrorKind::Other, "Codex non ha aperto in sola lettura la copia per la domanda a margine");
            return io.events.push(ChatEvent::Error { error });
        }
        let params = json!({
            "threadId": thread,
            "input": [text_input(&side_prompt(&question))],
            "cwd": self.cwd,
            "approvalPolicy": "untrusted",
            "approvalsReviewer": "user",
            "sandboxPolicy": { "type": "readOnly", "networkAccess": false },
            "model": self.model,
            "effort": self.effort,
        });
        self.asides.sides.push(Side { thread: thread.clone(), question, answer: String::new() });
        self.aside_ask(Waiting::Turn(thread), "turn/start", params, io);
    }

    /// Notizia di una copia: conta solo la risposta. `false` se il thread non è di una copia.
    pub(super) fn side_note(&mut self, method: &str, p: &Value, io: &mut Io) -> bool {
        let thread = text(p, "threadId");
        let Some(side) = self.asides.sides.iter_mut().find(|s| s.thread == thread) else { return false };
        match method {
            "item/completed" if p["item"]["type"] == "agentMessage" => side.answer = text(&p["item"], "text").to_string(),
            "turn/completed" => {
                let turn = &p["turn"];
                let error = (turn["status"] != "completed").then(|| turn["error"]["message"].as_str().unwrap_or_else(|| text(turn, "status")));
                self.side_done(thread, error, io);
            }
            _ => {}
        }
        true
    }

    fn side_done(&mut self, thread: &str, error: Option<&str>, io: &mut Io) {
        let Some(i) = self.asides.sides.iter().position(|s| s.thread == thread) else { return };
        let side = self.asides.sides.remove(i);
        match error {
            Some(e) => say_error(e, io),
            None => say_answer(&side.question, &side.answer, io),
        }
        self.aside_ask(Waiting::Quiet, "thread/unsubscribe", json!({ "threadId": thread }), io);
    }
}
