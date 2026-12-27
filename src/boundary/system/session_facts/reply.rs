//! Ultima risposta testuale dell'agente dal transcript già letto (#185).
//!
//! Il lettore è un adattatore sottile sopra [`ReplyExtractor`] dell'entity: qui sta solo la
//! corrispondenza con l'`Agent` del consumo (`usage::Agent`) e la lettura del file JSONL di
//! Claude Code. Il testo non viene mai scritto su disco: resta in memoria finché la finestra
//! del prompt è aperta.

use super::super::usage::Agent;
use crate::entity::prompt::reply::{ReplyAgent, ReplyExtractor, ReplyFacts};
use std::io::{BufRead, BufReader};
use std::path::Path;

/// Traduce l'agente del consumo nell'agente dell'anteprima.
pub fn reply_agent(agent: Agent) -> ReplyAgent {
    match agent {
        Agent::Claude => ReplyAgent::Claude,
        Agent::Codex => ReplyAgent::Codex,
        Agent::OpenCode => ReplyAgent::OpenCode,
        Agent::Copilot => ReplyAgent::Copilot,
        Agent::Antigravity => ReplyAgent::Other,
    }
}

/// Lettore dell'ultima risposta testuale dalle righe del transcript.
#[derive(Clone, Debug)]
pub struct ReplyReader {
    agent: ReplyAgent,
    extractor: ReplyExtractor,
}

impl ReplyReader {
    /// Lettore per l'agente, solo se l'agente ha un lettore del transcript; `None` per gli
    /// agenti non supportati (nessuna anteprima).
    pub fn for_agent(agent: Agent) -> Option<Self> {
        let agent = reply_agent(agent);
        agent.has_reply_reader().then(|| Self { agent, extractor: ReplyExtractor::default() })
    }

    pub fn agent(&self) -> ReplyAgent {
        self.agent
    }

    /// Riga del transcript già letta (JSONL di Claude Code).
    pub fn feed_line(&mut self, line: &str) {
        if self.agent.has_reply_reader() {
            self.extractor.feed_line(line);
        }
    }

    /// Ultima risposta letta, o `None` se il transcript finora non ha niente di utile.
    pub fn facts(&self) -> Option<ReplyFacts> {
        self.extractor.facts()
    }

    /// Dimentica quanto letto (per esempio quando cambia il transcript del pane).
    pub fn clear(&mut self) {
        self.extractor.clear();
    }
}

/// Legge un transcript JSONL già esistente e restituisce l'ultima risposta testuale.
/// `None` se l'agente non ha un lettore, se il file manca o non si può leggere, o se il
/// transcript non contiene ancora né un prompt né una risposta.
pub fn read_transcript(agent: Agent, path: &Path) -> Option<ReplyFacts> {
    let mut reader = ReplyReader::for_agent(agent)?;
    let file = std::fs::File::open(path).ok()?;
    for line in BufReader::new(file).lines() {
        let Ok(line) = line else { break };
        reader.feed_line(&line);
    }
    reader.facts()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::prompt::reply::ReplyState;

    fn write_transcript(name: &str, lines: &[&str]) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("spritzer-session-facts-reply-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("transcript.jsonl");
        std::fs::write(&path, lines.join("\n") + "\n").unwrap();
        path
    }

    const USER: &str = r#"{"type":"user","message":{"role":"user","content":"sistema il test"}}"#;
    const TOOL: &str = r#"{"type":"assistant","message":{"id":"m1","model":"claude-opus-5-5","content":[{"type":"tool_use","id":"t1","name":"Read","input":{}}],"stop_reason":"tool_use"}}"#;
    const REPLY: &str = r#"{"type":"assistant","message":{"id":"m2","model":"claude-opus-5-5","content":[{"type":"text","text":"Corretto: il test ora passa."}],"stop_reason":"end_turn"}}"#;

    #[test]
    fn reads_ready_reply_from_transcript_file() {
        let path = write_transcript("ready", &[USER, TOOL, REPLY]);
        let f = read_transcript(Agent::Claude, &path).unwrap();
        assert_eq!(f.state, ReplyState::Ready);
        assert_eq!(f.text, "Corretto: il test ora passa.");
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn transcript_only_prompt_or_tool_is_in_progress() {
        let path = write_transcript("progress", &[USER, TOOL]);
        let f = read_transcript(Agent::Claude, &path).unwrap();
        assert_eq!(f.state, ReplyState::InProgress);
        assert_eq!(f.text, "");
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn incremental_lines_move_from_in_progress_to_ready() {
        let mut r = ReplyReader::for_agent(Agent::Claude).unwrap();
        assert_eq!(r.agent(), ReplyAgent::Claude);
        assert_eq!(r.facts(), None);
        r.feed_line(USER);
        let f = r.facts().unwrap();
        assert_eq!(f.state, ReplyState::InProgress);
        assert_eq!(f.text, "");
        r.feed_line(TOOL);
        assert_eq!(r.facts().unwrap().state, ReplyState::InProgress);
        r.feed_line(REPLY);
        let f = r.facts().unwrap();
        assert_eq!(f.state, ReplyState::Ready);
        assert_eq!(f.text, "Corretto: il test ora passa.");
        // Una nuova riga dopo la risposta non la perde se è solo un tool_result.
        r.feed_line(
            r#"{"type":"user","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"t1","content":"ok"}]}}"#,
        );
        assert_eq!(r.facts().unwrap().state, ReplyState::Ready);
        assert_eq!(r.facts().unwrap().text, "Corretto: il test ora passa.");
        r.clear();
        assert_eq!(r.facts(), None);
    }

    #[test]
    fn unsupported_agent_has_no_reader_and_no_preview() {
        for agent in [Agent::Codex, Agent::OpenCode, Agent::Copilot] {
            assert!(ReplyReader::for_agent(agent).is_none(), "agente senza lettore: {agent:?}");
        }
        let path = write_transcript("unsupported", &[USER, REPLY]);
        assert_eq!(read_transcript(Agent::Codex, &path), None);
        assert_eq!(read_transcript(Agent::Copilot, &path), None);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn missing_transcript_gives_none() {
        let dir = std::env::temp_dir().join(format!("spritzer-session-facts-reply-missing-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(read_transcript(Agent::Claude, &dir.join("non-esiste.jsonl")), None);
    }

    #[test]
    fn malformed_and_empty_transcript_give_none() {
        let path = write_transcript("malformed", &["{, non json", "", r#"{"type":"system","subtype":"compact_boundary"}"#]);
        assert_eq!(read_transcript(Agent::Claude, &path), None);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }
}
