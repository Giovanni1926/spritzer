//! `/btw` e `/mcp` di una conversazione ACP.
//!
//! - `/btw` copia la sessione (`session/fork`), riporta la copia su «Chiede sempre» (eredita la
//!   modalità, anche quella automatica), le fa la domanda e la cancella, o la chiude se l'agente
//!   non sa cancellare. Ogni permesso che la copia chiede è rifiutato: non è la nostra sessione.
//! - `/mcp` non passa dal protocollo: si usa `mcp list|enable|disable` dell'agente ([`Io::run`]).
//!
//! Le skill non si possono elencare: l'agente le dichiara fra i comandi senza distinguerle.

use super::super::aside::{Order, order, say, say_answer, say_error, side_prompt};
use super::{Acp, Io, Phase, choices, error_text, list, text};
use crate::entity::chat::{ChatEvent, PermissionMode};
use crate::entity::i18n::{fill, tr};
use serde_json::{Value, json};
use std::collections::VecDeque;

/// Richiesta mandata per una copia, in attesa di risposta.
#[derive(Clone, Debug, PartialEq)]
enum Waiting {
    /// Copia per questa domanda.
    Fork(String),
    /// Scelta della copia: sessione, e se senza non si può andare avanti.
    Setup(String, bool),
    Prompt(String),
    /// La risposta non interessa.
    Quiet,
}

/// Domanda a margine in corso nella sua copia.
struct Side {
    session: String,
    question: String,
    answer: String,
    /// Scelte ancora da mandare: metodo, parametri, se è obbligatoria.
    setup: VecDeque<(&'static str, Value, bool)>,
}

#[derive(Default)]
pub(super) struct Asides {
    pub(super) can_fork: bool,
    pub(super) can_delete: bool,
    waiting: Vec<(u64, Waiting)>,
    /// Comandi arrivati prima della sessione.
    held: Vec<String>,
    sides: Vec<Side>,
    /// Server da accendere o spegnere appena l'elenco dice che esistono.
    switches: Vec<(String, bool)>,
}

impl Asides {
    pub(super) fn busy(&self) -> bool {
        !self.waiting.is_empty() || !self.sides.is_empty()
    }
}

/// Valore in uso di un'opzione della sessione, con il suo id. Solo se `wanted` è fra le scelte.
fn option(data: &Value, category: &str, wanted: &str) -> Option<(String, String)> {
    let o = list(&data["configOptions"]).find(|o| o["category"] == category || o["category"].is_null() && o["id"] == category)?;
    choices(o).any(|c| text(c, "value") == wanted).then(|| (text(o, "id").to_string(), text(o, "currentValue").to_string()))
}

impl Acp {
    /// Comando scritto dall'utente, `line` compresa la barra.
    pub(super) fn aside(&mut self, line: String, io: &mut Io) {
        match &self.phase {
            Phase::Starting => return self.asides.held.push(line),
            Phase::Refused(error) => return io.events.push(ChatEvent::Error { error: error.clone() }),
            Phase::Ready => {}
        }
        let mcp = |args: &[&str]| args.iter().map(|a| a.to_string()).collect::<Vec<_>>();
        match order(&line) {
            Order::Side(_) if !self.asides.can_fork => say(tr("Questa versione dell'agente non sa rispondere a una domanda a margine."), io),
            Order::Side(_) if self.unused => say(tr("La conversazione è ancora vuota: scrivi la domanda come messaggio normale."), io),
            Order::Side(q) => {
                let params = json!({ "sessionId": self.session, "cwd": self.cwd, "mcpServers": [] });
                self.aside_call(Waiting::Fork(q.to_string()), "session/fork", params, io);
            }
            Order::Mcp => io.run.push(mcp(&["mcp", "list"])),
            // `agy mcp disable` scrive nella configurazione anche un nome che non esiste: prima si legge
            // l'elenco. Un nome che comincia con «-» sarebbe un'opzione del comando.
            Order::McpSet(name, on) if self.profile.mcp_switch && !name.starts_with('-') => {
                self.asides.switches.push((name.to_string(), on));
                io.run.push(mcp(&["mcp", "list"]));
            }
            Order::McpSet(..) | Order::McpReconnect(_) | Order::McpUsage => {
                let usage = if self.profile.mcp_switch { "Uso: `/mcp`, oppure `/mcp on|off nome`." } else { "Uso: `/mcp`. Questo agente accende e spegne i server solo dal suo file di configurazione." };
                say(tr(usage), io);
            }
            Order::Skills | Order::SkillSet(..) | Order::SkillsUsage | Order::Nothing => {}
        }
    }

    /// Manda i comandi arrivati prima della sessione.
    pub(super) fn asides_ready(&mut self, io: &mut Io) {
        for line in std::mem::take(&mut self.asides.held) {
            self.aside(line, io);
        }
    }

    /// Fine di un comando `mcp` dell'agente.
    pub(super) fn mcp_ran(&mut self, args: &[String], result: Result<String, String>, io: &mut Io) {
        let listed = args.iter().any(|a| a == "list");
        let switch = (listed && !self.asides.switches.is_empty()).then(|| self.asides.switches.remove(0));
        match result {
            Err(e) => say_error(&e, io),
            Ok(out) if let Some((name, on)) = &switch => {
                // Il nome è la prima colonna, seguita da almeno due spazi.
                if out.lines().skip(1).any(|l| l.strip_prefix(name.as_str()).is_some_and(|r| r.starts_with("  "))) {
                    io.run.push(vec!["mcp".into(), if *on { "enable" } else { "disable" }.into(), name.clone()]);
                } else {
                    say(&fill("Nessun server MCP si chiama `{}`.", &[name]), io);
                }
            }
            Ok(out) if listed => {
                let program = self.profile.program;
                let mut body = format!("```text\n{}\n```\n\n", out.trim().replace("```", "'''"));
                if self.profile.mcp_switch {
                    body += &fill("`/mcp off nome`, `/mcp on nome`: valgono per tutte le conversazioni dell'agente; a quella aperta può servire ripartire. Per aggiungerne uno: `{} mcp add` nel terminale.", &[program]);
                } else {
                    body += &fill("Per aggiungerne uno: `{} mcp add` nel terminale.", &[program]);
                }
                say(&body, io);
            }
            Ok(_) => io.run.push(vec!["mcp".into(), "list".into()]),
        }
    }

    fn aside_call(&mut self, what: Waiting, method: &str, params: Value, io: &mut Io) {
        self.calls += 1;
        io.send.push(json!({ "jsonrpc": "2.0", "id": self.calls, "method": method, "params": params }));
        self.asides.waiting.push((self.calls, what));
    }

    /// Risposta a una richiesta di questo modulo. `false` se non è una sua.
    pub(super) fn aside_response(&mut self, msg: &Value, io: &mut Io) -> bool {
        let Some(i) = self.asides.waiting.iter().position(|(id, _)| msg["id"] == *id) else { return false };
        let (_, what) = self.asides.waiting.remove(i);
        let error = msg.get("error").filter(|e| !e.is_null()).map(error_text);
        match (what, error) {
            (Waiting::Quiet, _) => {}
            (Waiting::Fork(_), Some(e)) => say_error(&e, io),
            (Waiting::Fork(question), None) => self.forked(question, &msg["result"], io),
            (Waiting::Setup(session, true), Some(e)) => self.side_done(&session, Some(e), io),
            (Waiting::Setup(session, _), _) => self.side_next(&session, io),
            (Waiting::Prompt(session), error) => self.side_done(&session, error, io),
        }
        true
    }

    fn forked(&mut self, question: String, data: &Value, io: &mut Io) {
        let session = text(data, "sessionId").to_string();
        if session.is_empty() {
            return say_error("session/fork: sessionId", io);
        }
        let mut setup = VecDeque::new();
        let set = |id: &str, value: &str| json!({ "sessionId": session, "configId": id, "value": value });
        if let Some((id, now)) = option(data, "model", &self.model)
            && now != self.model
        {
            setup.push_back(("session/set_config_option", set(&id, &self.model), false));
        }
        // Modalità che chiede i permessi: senza, la copia potrebbe agire da sé.
        let ask = self.mode_id(PermissionMode::Ask).unwrap_or_default();
        if !ask.is_empty() {
            match option(data, "mode", &ask) {
                Some((_, now)) if now == ask => {}
                Some((id, _)) => setup.push_back(("session/set_config_option", set(&id, &ask), true)),
                None if data["modes"]["currentModeId"] == ask.as_str() => {}
                None => setup.push_back(("session/set_mode", json!({ "sessionId": session, "modeId": ask }), true)),
            }
        }
        self.asides.sides.push(Side { session: session.clone(), question, answer: String::new(), setup });
        self.side_next(&session, io);
    }

    /// Prossima scelta della copia, o la domanda quando sono finite.
    fn side_next(&mut self, session: &str, io: &mut Io) {
        let Some(side) = self.asides.sides.iter_mut().find(|s| s.session == session) else { return };
        if let Some((method, params, needed)) = side.setup.pop_front() {
            return self.aside_call(Waiting::Setup(session.to_string(), needed), method, params, io);
        }
        let prompt = json!([{ "type": "text", "text": side_prompt(&side.question) }]);
        let params = json!({ "sessionId": session, "prompt": prompt });
        self.aside_call(Waiting::Prompt(session.to_string()), "session/prompt", params, io);
    }

    /// Aggiornamento di un'altra sessione: se è di una copia conta solo la risposta.
    pub(super) fn side_update(&mut self, session: &str, u: &Value) {
        if u["sessionUpdate"] == "agent_message_chunk"
            && let Some(side) = self.asides.sides.iter_mut().find(|s| s.session == session)
        {
            side.answer.push_str(text(&u["content"], "text"));
        }
    }

    fn side_done(&mut self, session: &str, error: Option<String>, io: &mut Io) {
        let Some(i) = self.asides.sides.iter().position(|s| s.session == session) else { return };
        let side = self.asides.sides.remove(i);
        match error {
            Some(e) => say_error(&e, io),
            None => say_answer(&side.question, &side.answer, io),
        }
        let method = match (self.asides.can_delete, self.can_close) {
            (true, _) => "session/delete",
            (_, true) => "session/close",
            _ => return,
        };
        self.aside_call(Waiting::Quiet, method, json!({ "sessionId": session }), io);
    }
}
