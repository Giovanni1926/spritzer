//! `/btw`, `/mcp` e `/skills` di una conversazione con Claude Code: richieste di controllo, che
//! valgono anche mentre l'agente lavora. La risposta compare nel registro come testo.
//!
//! ```text
//!  /btw <domanda>                      domanda a margine, non entra nel contesto
//!  /mcp [on|off|reconnect <server>]    server MCP e il loro stato
//!  /skills [on|off <skill>]            skill; lo spegnimento vale per questa conversazione
//! ```

use super::super::aside::{Order, order, say, say_answer, say_error, skill_line};
use super::{Claude, Io, Phase, text};
use crate::entity::chat::ChatEvent;
use crate::entity::i18n::{fill, tr};
use serde_json::{Value, json};

/// Richiesta mandata, in attesa di risposta.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Waiting {
    /// Domanda di `/btw`.
    Side(String),
    McpList,
    /// Cambio a un server MCP: dopo si rilegge l'elenco.
    McpSet,
    Skills,
    /// Quali comandi sono skill, chiesto all'avvio per il menu.
    SkillNames,
    /// Skill accesa o spenta: nome e stato chiesto.
    SkillSet(String, bool),
}

/// Markdown dell'elenco dei server di `mcp_status`.
fn servers(data: &Value) -> String {
    let lines: Vec<String> = data["mcpServers"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|s| format!("- **{}**: {} ({})", text(s, "name"), text(s, "status"), text(s, "scope")))
        .collect();
    if lines.is_empty() {
        return tr("Nessun server MCP configurato.").to_string();
    }
    format!("{}\n\n{}", lines.join("\n"), tr("`/mcp off nome`, `/mcp on nome`, `/mcp reconnect nome`. Per aggiungerne uno: `claude mcp add` nel terminale."))
}

/// Markdown dell'elenco di `reload_skills`, più quelle spente qui (Claude Code le toglie).
fn skills(data: &Value, off: &serde_json::Map<String, Value>) -> String {
    let mut lines: Vec<String> = data["skills"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|s| off.get(text(s, "name")).is_none_or(|v| v != "off"))
        .map(|s| skill_line(text(s, "name"), text(s, "description")))
        .collect();
    lines.extend(off.iter().filter(|(_, v)| *v == "off").map(|(n, _)| fill("- `{}`: spenta", &[n])));
    format!("{}\n\n{}", lines.join("\n"), tr("`/skills off nome`, `/skills on nome`: vale per questa conversazione."))
}

impl Claude {
    /// Comando scritto dall'utente, `line` compresa la barra.
    pub(super) fn aside(&mut self, line: String, io: &mut Io) {
        match &self.phase {
            Phase::Starting => return self.asides.push(line),
            Phase::Refused(error) => return io.events.push(ChatEvent::Error { error: error.clone() }),
            Phase::Ready => {}
        }
        match order(&line) {
            Order::Side(q) => self.control(Waiting::Side(q.to_string()), json!({ "subtype": "side_question", "question": q }), io),
            Order::Mcp => self.control(Waiting::McpList, json!({ "subtype": "mcp_status" }), io),
            Order::McpSet(name, on) => self.control(Waiting::McpSet, json!({ "subtype": "mcp_toggle", "serverName": name, "enabled": on }), io),
            Order::McpReconnect(name) => self.control(Waiting::McpSet, json!({ "subtype": "mcp_reconnect", "serverName": name }), io),
            Order::Skills => self.control(Waiting::Skills, json!({ "subtype": "reload_skills" }), io),
            Order::SkillSet(name, on) => {
                let mut all = self.skill_overrides.clone();
                all.insert(name.to_string(), if on { "on" } else { "off" }.into());
                let request = json!({ "subtype": "apply_flag_settings", "settings": { "skillOverrides": all } });
                self.control(Waiting::SkillSet(name.to_string(), on), request, io);
            }
            Order::McpUsage => say(tr("Uso: `/mcp`, oppure `/mcp on|off|reconnect nome`."), io),
            Order::SkillsUsage => say(tr("Uso: `/skills`, oppure `/skills on|off nome`."), io),
            Order::Nothing => {}
        }
    }

    /// Claude Code dice quali comandi sono skill solo a turno iniziato: qui si chiede prima.
    pub(super) fn learn_skills(&mut self, io: &mut Io) {
        self.control(Waiting::SkillNames, json!({ "subtype": "reload_skills" }), io);
    }

    fn control(&mut self, what: Waiting, request: Value, io: &mut Io) {
        self.asked += 1;
        let id = format!("s{}", self.asked);
        io.send.push(json!({ "type": "control_request", "request_id": id, "request": request }));
        self.waiting.push((id, what));
    }

    /// Risposta a una richiesta di questo modulo. `false` se non è una sua.
    pub(super) fn aside_response(&mut self, response: &Value, io: &mut Io) -> bool {
        let id = text(response, "request_id");
        let Some(i) = self.waiting.iter().position(|(r, _)| r == id) else { return false };
        let (_, what) = self.waiting.remove(i);
        if response["subtype"] != "success" {
            if what == Waiting::SkillNames {
                return true;
            }
            say_error(text(response, "error"), io);
            return true;
        }
        let data = &response["response"];
        match what {
            Waiting::Side(question) => say_answer(&question, text(data, "response"), io),
            Waiting::McpList => say(&servers(data), io),
            Waiting::McpSet => self.control(Waiting::McpList, json!({ "subtype": "mcp_status" }), io),
            Waiting::SkillNames => {
                let names: Vec<&str> = data["skills"].as_array().into_iter().flatten().map(|s| text(s, "name")).collect();
                let mut commands = self.commands.clone();
                for c in &mut commands {
                    c.skill |= names.contains(&c.name.as_str());
                }
                if commands != self.commands {
                    self.commands = commands.clone();
                    io.events.push(ChatEvent::Commands { commands });
                }
            }
            Waiting::Skills => say(&skills(data, &self.skill_overrides), io),
            Waiting::SkillSet(name, on) => {
                self.skill_overrides.insert(name.clone(), if on { "on" } else { "off" }.into());
                let done = if on { "Skill `{}` accesa per questa conversazione." } else { "Skill `{}` spenta per questa conversazione." };
                say(&fill(done, &[&name]), io);
            }
        }
        true
    }
}
