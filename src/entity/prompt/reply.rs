//! Ultima risposta testuale dell'agente dal transcript (#185).
//!
//! Tutto qui è puro: niente disco, niente thread, niente UI. Il modulo estrae l'ultima risposta
//! testuale dalle righe JSONL del transcript (formato di Claude Code) e ne tiene lo stato: «in
//! corso» mentre l'agente sta lavorando, «pronta» quando c'è una risposta testuale finale.
//! Serve al lint (per riconoscere le risposte brevi a una domanda) e ai fatti di sessione; la
//! lettura del file del transcript sta nel boundary (`src/boundary/system/session_facts/`).

use serde_json::Value;

/// Agente di destinazione del prompt, come lo conosce l'anteprima.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReplyAgent {
    Claude,
    Codex,
    OpenCode,
    Copilot,
    /// Agente sconosciuto o assente (per esempio un pane shell).
    Other,
}

impl ReplyAgent {
    /// Vero se per l'agente esiste un lettore dell'ultima risposta testuale del transcript.
    /// Per ora il formato letto è quello di Claude Code; gli altri agenti non hanno lettore
    /// finché non arriva il loro.
    pub fn has_reply_reader(self) -> bool {
        matches!(self, ReplyAgent::Claude)
    }
}

/// Stato dell'ultima risposta dell'agente.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ReplyState {
    /// L'agente sta ancora lavorando all'ultimo turno.
    #[default]
    InProgress,
    /// L'ultima risposta testuale è pronta.
    Ready,
}

/// Fatti dell'ultima risposta testuale di una sessione, letti dal transcript.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReplyFacts {
    /// Testo dell'ultima risposta testuale (vuoto se l'agente non ha ancora scritto testo).
    pub text: String,
    /// Stato dell'ultimo turno dell'agente.
    pub state: ReplyState,
}

/// Estrae l'ultima risposta testuale dalle righe JSONL del transcript di Claude Code e ne
/// segue lo stato.
///
/// Regole:
/// - un messaggio `user` non meta e non `tool_result` apre un nuovo turno: la risposta
///   precedente sparisce e lo stato torna «in corso»;
/// - i messaggi `assistant` dei subagent (`isSidechain`) e quelli sintetici (modello `<...>`)
///   non contano;
/// - si tiene il testo dell'ultimo messaggio `assistant` che contiene blocchi `text`; i blocchi
///   `thinking` e `tool_use` non sono testo della risposta;
/// - finché il messaggio contiene (o dichiara con `stop_reason: "tool_use"`) una chiamata a
///   strumento lo stato è «in corso»; quando l'ultimo messaggio testuale non ha chiamate a
///   strumento pendenti lo stato è «pronta»;
/// - righe malformate o di altro tipo vengono ignorate.
#[derive(Clone, Debug, Default)]
pub struct ReplyExtractor {
    /// Id del messaggio assistant di cui si accumula il testo.
    id: Option<String>,
    /// Blocchi di testo del messaggio assistant in accumulo.
    blocks: Vec<String>,
    /// Il messaggio assistant in accumulo contiene una chiamata a strumento.
    message_tool: bool,
    /// Ultima risposta testuale disponibile.
    text: String,
    state: ReplyState,
    /// Almeno una riga utile (prompt utente o messaggio assistant) è stata letta.
    active: bool,
}

impl ReplyExtractor {
    /// Riga del transcript JSONL (Claude Code).
    pub fn feed_line(&mut self, line: &str) {
        let line = line.trim();
        if line.is_empty() {
            return;
        }
        let Ok(v) = serde_json::from_str::<Value>(line) else { return };
        match v["type"].as_str().unwrap_or_default() {
            "user" => self.feed_user(&v),
            "assistant" => self.feed_assistant(&v),
            _ => {}
        }
    }

    /// Fatti correnti, o `None` se il transcript finora non contiene né un prompt utente né un
    /// messaggio dell'agente.
    pub fn facts(&self) -> Option<ReplyFacts> {
        self.active.then(|| ReplyFacts { text: self.text.clone(), state: self.state })
    }

    /// Dimentica quanto letto (per esempio quando cambia il transcript osservato).
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    fn feed_user(&mut self, v: &Value) {
        let Some(_) = human_prompt(v) else { return };
        self.id = None;
        self.blocks.clear();
        self.message_tool = false;
        self.text.clear();
        self.state = ReplyState::InProgress;
        self.active = true;
    }

    fn feed_assistant(&mut self, v: &Value) {
        if v["isSidechain"].as_bool() == Some(true) {
            return;
        }
        let msg = &v["message"];
        let model = msg["model"].as_str().unwrap_or_default();
        if model.starts_with('<') {
            return;
        }
        let Some(items) = msg["content"].as_array() else { return };
        let id = msg["id"]
            .as_str()
            .filter(|s| !s.is_empty())
            .or_else(|| v["uuid"].as_str().filter(|s| !s.is_empty()));
        let same = id.is_some() && self.id.as_deref() == id;
        if !same {
            self.id = id.map(str::to_string);
            self.blocks.clear();
            self.message_tool = false;
        }
        let mut has_text = false;
        let mut has_tool = false;
        for it in items {
            match it["type"].as_str() {
                Some("text") => {
                    if let Some(t) = it["text"].as_str().filter(|t| !t.trim().is_empty()) {
                        if !self.blocks.iter().any(|b| b == t) {
                            self.blocks.push(t.to_string());
                        }
                        has_text = true;
                    }
                }
                Some("tool_use") => has_tool = true,
                _ => {}
            }
        }
        if msg["stop_reason"].as_str() == Some("tool_use") {
            has_tool = true;
        }
        self.message_tool |= has_tool;
        self.active = true;
        if has_text {
            self.text = self.blocks.join("\n");
        }
        if self.message_tool {
            self.state = ReplyState::InProgress;
        } else if !self.blocks.is_empty() {
            self.state = ReplyState::Ready;
        }
    }
}

/// Testo di un messaggio `user` se è un prompt scritto dall'utente; `None` per risultati di
/// strumenti, messaggi meta, comandi locali e contenuti vuoti.
fn human_prompt(v: &Value) -> Option<String> {
    if v["isSidechain"].as_bool() == Some(true) || v["isMeta"].as_bool() == Some(true) {
        return None;
    }
    let text = match &v["message"]["content"] {
        Value::String(s) => {
            let s = s.trim();
            if s.is_empty() {
                return None;
            }
            s.to_string()
        }
        Value::Array(items) => {
            if items.iter().any(|it| it["type"] == "tool_result") {
                return None;
            }
            let mut parts = Vec::new();
            for it in items {
                if it["type"] == "text"
                    && let Some(t) = it["text"].as_str().map(str::trim).filter(|t| !t.is_empty())
                {
                    parts.push(t);
                }
            }
            if parts.is_empty() {
                return None;
            }
            parts.join("\n")
        }
        _ => return None,
    };
    if text.starts_with("<command-") || text.starts_with("<local-command-") {
        return None;
    }
    Some(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn user(text: &str) -> String {
        format!(r#"{{"type":"user","message":{{"role":"user","content":"{text}"}}}}"#)
    }

    fn assistant(id: &str, content: &str, stop_reason: Option<&str>) -> String {
        let stop = stop_reason.map_or_else(|| "null".to_string(), |s| format!(r#""{s}""#));
        format!(
            r#"{{"type":"assistant","message":{{"id":"{id}","model":"claude-opus-5-5","role":"assistant","content":[{content}],"stop_reason":{stop}}}}}"#
        )
    }

    fn text(s: &str) -> String {
        format!(r#"{{"type":"text","text":"{s}"}}"#)
    }

    fn tool(id: &str, name: &str) -> String {
        format!(r#"{{"type":"tool_use","id":"{id}","name":"{name}","input":{{}}}}"#)
    }

    #[test]
    fn ready_reply_from_transcript() {
        let mut e = ReplyExtractor::default();
        assert_eq!(e.facts(), None, "transcript senza righe utili: nessun fatto");
        e.feed_line(&user("sistema il test"));
        e.feed_line(&assistant("m1", &text("Fatto: ho corretto `split` e i test passano."), Some("end_turn")));
        let f = e.facts().unwrap();
        assert_eq!(f.state, ReplyState::Ready);
        assert_eq!(f.text, "Fatto: ho corretto `split` e i test passano.");
    }

    #[test]
    fn in_progress_after_prompt_and_while_tool_runs() {
        let mut e = ReplyExtractor::default();
        e.feed_line(&user("guarda sql.rs"));
        e.feed_line(&assistant("m1", &tool("t1", "Read"), Some("tool_use")));
        let f = e.facts().unwrap();
        assert_eq!(f.state, ReplyState::InProgress);
        assert_eq!(f.text, "");
        // Il risultato dello strumento è un messaggio user con tool_result: non apre un turno.
        e.feed_line(
            r#"{"type":"user","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"t1","content":"ok"}]}}"#,
        );
        assert_eq!(e.facts().unwrap().state, ReplyState::InProgress);
    }

    #[test]
    fn interim_text_while_tool_runs_then_final_reply() {
        let mut e = ReplyExtractor::default();
        e.feed_line(&user("controlla"));
        e.feed_line(&assistant("m1", &format!("{},{}", text("Controllo…"), tool("t1", "Read")), Some("tool_use")));
        assert_eq!(e.facts().unwrap().state, ReplyState::InProgress);
        assert_eq!(e.facts().unwrap().text, "Controllo…");
        e.feed_line(&assistant("m2", &format!("{},{}", text("Tutto a posto."), tool("t2", "Bash")), Some("tool_use")));
        assert_eq!(e.facts().unwrap().text, "Tutto a posto.");
        assert_eq!(e.facts().unwrap().state, ReplyState::InProgress);
        e.feed_line(&assistant("m3", &text("Finito: nessun errore."), Some("end_turn")));
        let f = e.facts().unwrap();
        assert_eq!(f.state, ReplyState::Ready);
        assert_eq!(f.text, "Finito: nessun errore.");
    }

    #[test]
    fn new_prompt_clears_previous_reply_and_restarts_in_progress() {
        let mut e = ReplyExtractor::default();
        e.feed_line(&user("primo"));
        e.feed_line(&assistant("m1", &text("prima risposta"), None));
        assert_eq!(e.facts().unwrap().state, ReplyState::Ready);
        e.feed_line(&user("secondo"));
        let f = e.facts().unwrap();
        assert_eq!(f.state, ReplyState::InProgress);
        assert_eq!(f.text, "", "la risposta del turno precedente non resta nell'anteprima");
    }

    #[test]
    fn same_message_multiple_blocks_and_repeated_lines() {
        let mut e = ReplyExtractor::default();
        e.feed_line(&user("spiega"));
        e.feed_line(&assistant("m1", &text("prima parte"), None));
        e.feed_line(&assistant("m1", &text("seconda parte"), None));
        e.feed_line(&assistant("m1", &text("seconda parte"), None));
        let f = e.facts().unwrap();
        assert_eq!(f.state, ReplyState::Ready);
        assert_eq!(f.text, "prima parte\nseconda parte");
    }

    #[test]
    fn tool_use_in_same_message_keeps_in_progress() {
        let mut e = ReplyExtractor::default();
        e.feed_line(&user("fai"));
        e.feed_line(&assistant("m1", &text("cio che dico"), None));
        e.feed_line(&assistant("m1", &tool("t1", "Edit"), Some("tool_use")));
        assert_eq!(e.facts().unwrap().state, ReplyState::InProgress);
        e.feed_line(&assistant("m1", &text("ancora testo"), None));
        assert_eq!(e.facts().unwrap().state, ReplyState::InProgress, "lo strumento pendente nel messaggio resta");
    }

    #[test]
    fn ignores_sidechain_synthetic_meta_malformed_and_other_lines() {
        let mut e = ReplyExtractor::default();
        e.feed_line(&user("vero prompt"));
        e.feed_line("{non json");
        e.feed_line(r#"{"type":"system","subtype":"compact_boundary"}"#);
        e.feed_line(r#"{"type":"user","isMeta":true,"message":{"role":"user","content":"<local-command-caveat>"}}"#);
        e.feed_line(r#"{"type":"user","message":{"role":"user","content":"<command-name>/clear</command-name>"}}"#);
        e.feed_line(r#"{"type":"assistant","isSidechain":true,"message":{"id":"s1","model":"claude-opus-5-5","content":[{"type":"text","text":"subagent"}]}}"#);
        e.feed_line(r#"{"type":"assistant","message":{"id":"s2","model":"<synthetic>","content":[{"type":"text","text":"sintetico"}]}}"#);
        e.feed_line(r#"{"type":"assistant","message":{"id":"m1","model":"claude-opus-5-5","content":[{"type":"thinking","thinking":"penso"},{"type":"text","text":"  "}]}}"#);
        assert_eq!(e.facts().unwrap().state, ReplyState::InProgress);
        assert_eq!(e.facts().unwrap().text, "");
        e.feed_line(r#"{"type":"assistant","message":{"id":"m2","model":"claude-opus-5-5","content":[{"type":"text","text":"risposta vera"}]}}"#);
        let f = e.facts().unwrap();
        assert_eq!(f.state, ReplyState::Ready);
        assert_eq!(f.text, "risposta vera");
    }

    #[test]
    fn supported_agents_have_a_reply_reader_others_do_not() {
        assert!(ReplyAgent::Claude.has_reply_reader());
        for agent in [ReplyAgent::Codex, ReplyAgent::OpenCode, ReplyAgent::Copilot, ReplyAgent::Other] {
            assert!(!agent.has_reply_reader(), "agente senza lettore: {agent:?}");
        }
    }

    #[test]
    fn array_user_prompt_and_tool_result_distinguished() {
        let mut e = ReplyExtractor::default();
        e.feed_line(r#"{"type":"user","message":{"role":"user","content":[{"type":"text","text":"prompt da array"}]}}"#);
        assert_eq!(e.facts().unwrap().state, ReplyState::InProgress);
        e.feed_line(r#"{"type":"assistant","message":{"id":"m1","model":"claude-opus-5-5","content":[{"type":"text","text":"risposta"}]}}"#);
        assert_eq!(e.facts().unwrap().state, ReplyState::Ready);
        // Un tool_result dopo non cancella la risposta pronta.
        e.feed_line(r#"{"type":"user","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"t1","content":"ok"}]}}"#);
        let f = e.facts().unwrap();
        assert_eq!(f.state, ReplyState::Ready);
        assert_eq!(f.text, "risposta");
    }

    #[test]
    fn clear_forgets_everything() {
        let mut e = ReplyExtractor::default();
        e.feed_line(&user("x"));
        e.feed_line(&assistant("m1", &text("y"), Some("end_turn")));
        assert!(e.facts().is_some());
        e.clear();
        assert_eq!(e.facts(), None);
    }
}
