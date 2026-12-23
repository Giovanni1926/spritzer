//! Lettore dei transcript di Claude Code: righe JSONL in `~/.claude/projects/.../<id>.jsonl`.
//!
//! Riconosce gli strumenti `Read` (con `offset` e `limit`), `Edit`, `Write`, i comandi di shell
//! che leggono file (tramite il parser puro in `entity::prompt::session`) e il record di
//! compattazione `system/compact_boundary`. Il contesto e l'ora dell'ultima risposta vengono
//! dall'ultimo messaggio `assistant` del thread principale.

use super::super::usage::parse_rfc3339;
use crate::entity::prompt::reply::{ReplyExtractor, ReplyFacts};
use crate::entity::prompt::session::{Compaction, LineRange, SessionFacts, commit_facts, normalize_path, shell_reads};
use serde_json::Value;
use std::collections::HashMap;

/// Caratteri dell'ultima risposta che si tengono: la domanda, se c'è, sta in fondo.
const REPLY_CHARS: usize = 4_000;

fn reply_tail(text: &str) -> String {
    let text = text.trim();
    let skip = text.chars().count().saturating_sub(REPLY_CHARS);
    text.chars().skip(skip).collect()
}

/// Accumula i fatti di una sessione Claude Code dalle righe del suo transcript.
#[derive(Clone, Debug, Default)]
pub struct ClaudeReader {
    facts: SessionFacts,
    reply: ReplyExtractor,
    cwd: Option<String>,
    /// Comandi di shell senza risultato: id dello strumento → (comando, in background).
    pending: HashMap<String, (String, bool)>,
    /// Modello dell'ultima risposta.
    model: String,
}

impl ClaudeReader {
    pub fn new(cwd: Option<String>) -> Self {
        Self { facts: SessionFacts::default(), cwd, ..Self::default() }
    }

    pub fn facts(&self) -> &SessionFacts {
        &self.facts
    }

    /// Ultima risposta testuale con il suo stato (in corso/pronta), per la finestra del prompt.
    pub fn reply_facts(&self) -> Option<ReplyFacts> {
        self.reply.facts()
    }

    /// Ultima risposta testuale. I risultati degli strumenti (righe grandi) non contano.
    fn feed_reply(&mut self, line: &str) {
        if !line.contains("assistant") && (!line.contains(r#""user""#) || line.contains("tool_result")) {
            return;
        }
        self.reply.feed_line(line);
        self.facts.last_reply = self.reply.facts().map(|f| reply_tail(&f.text)).filter(|t| !t.is_empty());
    }

    pub fn model(&self) -> &str {
        &self.model
    }

    /// Riga del transcript (JSONL). Le righe che non servono vengono scartate senza parse.
    pub fn feed_line(&mut self, line: &str) {
        self.feed_reply(line);
        if !line.contains("assistant")
            && !line.contains("tool_use")
            && !line.contains("compact_boundary")
            && !(self.cwd.is_none() && line.contains("cwd"))
        {
            return;
        }
        let Ok(v) = serde_json::from_str::<Value>(line) else { return };
        if let Some(c) = v["cwd"].as_str() {
            self.cwd = Some(c.to_string());
        }
        match v["type"].as_str().unwrap_or_default() {
            "system" if v["subtype"] == "compact_boundary" => {
                let meta = &v["compactMetadata"];
                self.facts.record_compaction(Compaction {
                    at: v["timestamp"].as_str().and_then(parse_rfc3339),
                    before_tokens: meta["preTokens"].as_u64(),
                    after_tokens: meta["postTokens"].as_u64(),
                });
            }
            "assistant" => self.feed_assistant(&v),
            "user" => self.feed_results(&v),
            _ => {}
        }
    }

    /// Risultati degli strumenti: esito dei comandi di shell e commit nella loro uscita.
    fn feed_results(&mut self, v: &Value) {
        let Some(items) = v["message"]["content"].as_array() else { return };
        for it in items {
            if it["type"] != "tool_result" {
                continue;
            }
            let Some((command, background)) = it["tool_use_id"].as_str().and_then(|id| self.pending.remove(id)) else { continue };
            let output = match it["content"].as_array() {
                Some(blocks) => blocks.iter().filter_map(|b| b["text"].as_str()).collect::<Vec<_>>().join("\n"),
                None => it["content"].as_str().unwrap_or_default().to_string(),
            };
            let exit = if it["is_error"].as_bool() == Some(true) {
                // Rifiutato dall'utente: il comando non è partito.
                if output.contains("doesn't want to proceed") {
                    continue;
                }
                output.strip_prefix("Exit code ").and_then(|r| r.split_whitespace().next()?.parse().ok())
            } else {
                (!background).then_some(0)
            };
            for c in commit_facts(&command, &output) {
                self.facts.record_commit(c);
            }
            self.facts.record_command(&command, exit);
        }
    }

    fn feed_assistant(&mut self, v: &Value) {
        // Le righe di un subagent (Task) non entrano nel contesto della sessione principale: dopo
        // il riepilogo quello che il subagent ha letto o scritto non è più nel contesto.
        if v["isSidechain"].as_bool() == Some(true) {
            return;
        }
        if let Some(items) = v["message"]["content"].as_array() {
            for it in items {
                if it["type"] != "tool_use" {
                    continue;
                }
                let name = it["name"].as_str().unwrap_or_default();
                let inp = &it["input"];
                match name {
                    "Read" => {
                        let Some(raw) = inp["file_path"].as_str() else { continue };
                        let limit = inp["limit"].as_u64();
                        if limit == Some(0) {
                            continue;
                        }
                        let lines = LineRange::from_offset_limit(inp["offset"].as_u64(), limit);
                        let path = normalize_path(self.cwd.as_deref(), raw);
                        self.facts.record_read(path, lines);
                    }
                    "Edit" | "Write" | "MultiEdit" | "NotebookEdit" => {
                        let raw = inp["file_path"].as_str().or_else(|| inp["notebook_path"].as_str()).unwrap_or_default();
                        if !raw.is_empty() {
                            self.facts.record_modified(normalize_path(self.cwd.as_deref(), raw));
                        }
                    }
                    "Bash" | "PowerShell" => {
                        let cmd = inp["command"].as_str().unwrap_or_default();
                        if let Some(id) = it["id"].as_str().filter(|_| !cmd.is_empty()) {
                            let background = inp["run_in_background"].as_bool() == Some(true);
                            self.pending.insert(id.to_string(), (cmd.to_string(), background));
                        }
                        for r in shell_reads(cmd) {
                            let path = normalize_path(self.cwd.as_deref(), &r.path);
                            self.facts.record_read(path, r.lines);
                        }
                    }
                    _ => {}
                }
            }
        }
        let model = v["message"]["model"].as_str().unwrap_or_default();
        if model.starts_with('<') {
            return;
        }
        if !model.is_empty() {
            self.model = model.to_string();
        }
        if let Some(u) = v["message"]["usage"].as_object() {
            let n = |k: &str| u.get(k).and_then(Value::as_u64).unwrap_or(0);
            let context = n("input_tokens")
                + n("cache_creation_input_tokens")
                + n("cache_read_input_tokens")
                + n("output_tokens");
            self.facts.context_tokens = Some(context);
        }
        if let Some(ts) = v["timestamp"].as_str().and_then(parse_rfc3339) {
            self.facts.last_response_at = Some(ts);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::boundary::system::session_facts::tail::Tail;
    use crate::entity::prompt::session::FileRead;

    const CWD: &str = r"C:\work\app";

    fn assistant(content: &str, usage: &str, ts: &str) -> String {
        format!(
            r#"{{"type":"assistant","timestamp":"{ts}","isSidechain":false,"message":{{"id":"m{ts}","model":"claude-opus-5-5","content":[{content}],"usage":{usage}}}}}"#
        )
    }

    fn tool(name: &str, input: &str) -> String {
        format!(r#"{{"type":"tool_use","id":"t1","name":"{name}","input":{input}}}"#)
    }

    fn case1_lines() -> Vec<String> {
        vec![
            format!(r#"{{"type":"user","cwd":"{}","message":{{"role":"user","content":"guarda sql.rs"}}}}"#, CWD.replace('\\', "\\\\")),
            assistant(
                &tool("Read", r#"{"file_path":"C:\\work\\app\\src\\entity\\sql.rs","offset":1440,"limit":110}"#),
                r#"{"input_tokens":10,"cache_creation_input_tokens":1000,"cache_read_input_tokens":2000,"output_tokens":50}"#,
                "2026-12-22T10:00:01.000Z",
            ),
            assistant(
                &tool("Bash", r#"{"command":"sed -n '1980,2020p' src/entity/sql.rs"}"#),
                r#"{"input_tokens":2,"cache_creation_input_tokens":100,"cache_read_input_tokens":3000,"output_tokens":10}"#,
                "2026-12-22T10:00:02.000Z",
            ),
            assistant(
                &tool("Edit", r#"{"file_path":"C:\\work\\app\\src\\entity\\sql.rs","old_string":"a","new_string":"b"}"#),
                r#"{"input_tokens":2,"cache_creation_input_tokens":100,"cache_read_input_tokens":3100,"output_tokens":10}"#,
                "2026-12-22T10:00:03.000Z",
            ),
            assistant(
                &tool("Bash", r#"{"command":"cat Cargo.toml"}"#),
                r#"{"input_tokens":2,"cache_creation_input_tokens":100,"cache_read_input_tokens":3200,"output_tokens":10}"#,
                "2026-12-22T10:00:04.000Z",
            ),
            r#"{"type":"system","subtype":"compact_boundary","timestamp":"2026-12-22T10:04:00.000Z","content":"Conversation compacted","compactMetadata":{"trigger":"auto","preTokens":100000,"postTokens":12000}}"#.to_string(),
            assistant(
                &tool("Read", r#"{"file_path":"C:\\work\\app\\src\\boundary\\system\\usage.rs"}"#),
                r#"{"input_tokens":5,"cache_creation_input_tokens":200,"cache_read_input_tokens":90000,"output_tokens":120}"#,
                "2026-12-22T10:05:00.000Z",
            ),
        ]
    }

    #[test]
    fn reads_claude_case_i08_1() {
        let mut r = ClaudeReader::new(Some(CWD.into()));
        for l in case1_lines() {
            r.feed_line(&l);
        }
        let f = r.facts();
        assert_eq!(
            f.reads,
            vec![
                FileRead { path: "src/entity/sql.rs".into(), lines: LineRange { start: 1440, end: Some(1549) }, before_compaction: true },
                FileRead { path: "src/entity/sql.rs".into(), lines: LineRange { start: 1980, end: Some(2020) }, before_compaction: true },
                FileRead { path: "Cargo.toml".into(), lines: LineRange::whole(), before_compaction: true },
                FileRead { path: "src/boundary/system/usage.rs".into(), lines: LineRange::whole(), before_compaction: false },
            ]
        );
        assert_eq!(f.modified, ["src/entity/sql.rs"]);
        assert_eq!(f.compactions.len(), 1);
        let c = &f.compactions[0];
        assert_eq!(c.at, parse_rfc3339("2026-12-22T10:04:00.000Z"));
        assert_eq!((c.before_tokens, c.after_tokens), (Some(100_000), Some(12_000)));
        assert_eq!(f.context_tokens, Some(5 + 200 + 90_000 + 120));
        assert_eq!(f.last_response_at, parse_rfc3339("2026-12-22T10:05:00.000Z"));
    }

    #[test]
    fn commands_get_their_outcome_and_commits() {
        let mut r = ClaudeReader::new(Some(CWD.into()));
        let run = |r: &mut ClaudeReader, id: &str, input: &str, result: &str| {
            r.feed_line(&format!(
                r#"{{"type":"assistant","message":{{"model":"claude-opus-5-5","content":[{{"type":"tool_use","id":"{id}","name":"Bash","input":{input}}}]}}}}"#
            ));
            r.feed_line(&format!(
                r#"{{"type":"user","message":{{"role":"user","content":[{{"type":"tool_result","tool_use_id":"{id}",{result}}}]}}}}"#
            ));
        };
        run(&mut r, "a", r#"{"command":"cargo test sql::"}"#, r#""content":"Exit code 101\npanicked","is_error":true"#);
        run(&mut r, "b", r#"{"command":"cargo test sql::"}"#, r#""content":"ok""#);
        run(&mut r, "c", r#"{"command":"git commit -m x"}"#, r#""content":[{"type":"text","text":"[main 1a2b3c4] Fix"}]"#);
        run(&mut r, "d", r#"{"command":"npm start","run_in_background":true}"#, r#""content":"running""#);
        run(&mut r, "e", r#"{"command":"cargo build"}"#, r#""content":"The user doesn't want to proceed","is_error":true"#);
        let got: Vec<_> = r.facts().commands.iter().map(|c| (c.command.as_str(), c.exit_code)).collect();
        assert_eq!(got, [("cargo test sql::", Some(101)), ("cargo test sql::", Some(0)), ("git commit -m x", Some(0)), ("npm start", None)]);
        assert_eq!(r.facts().commits.len(), 1);
        assert_eq!(r.facts().commits[0].hash, "1a2b3c4");
        assert_eq!(r.model(), "claude-opus-5-5");
    }

    #[test]
    fn ignores_sidechain_synthetic_and_malformed_lines() {
        let mut r = ClaudeReader::new(Some(CWD.into()));
        r.feed_line(r#"{"type":"assistant","timestamp":"2026-12-22T10:00:00Z","message":{"model":"claude-opus-5-5","content":[],"usage":{"input_tokens":1,"output_tokens":1}}}"#);
        r.feed_line(r#"{non json"#);
        r.feed_line(r#"{"type":"user","message":{"role":"user","content":"ciao"}}"#);
        r.feed_line(r#"{"type":"assistant","timestamp":"2026-12-22T10:01:00Z","isSidechain":true,"message":{"model":"claude-opus-5-5","content":[],"usage":{"input_tokens":100,"output_tokens":100}}}"#);
        r.feed_line(
            r#"{"type":"assistant","timestamp":"2026-12-22T10:01:30Z","isSidechain":true,"message":{"model":"claude-opus-5-5","content":[{"type":"tool_use","id":"t9","name":"Read","input":{"file_path":"C:\\work\\app\\src\\entity\\sql.rs"}}],"usage":{"input_tokens":100,"output_tokens":100}}}"#,
        );
        r.feed_line(r#"{"type":"assistant","timestamp":"2026-12-22T10:02:00Z","message":{"model":"<synthetic>","content":[],"usage":{"input_tokens":0,"output_tokens":0}}}"#);
        assert_eq!(r.facts().context_tokens, Some(2));
        assert_eq!(r.facts().last_response_at, parse_rfc3339("2026-12-22T10:00:00Z"));
        assert!(r.facts().reads.is_empty());
    }

    #[test]
    fn reads_only_appended_lines_incrementally() {
        let dir = std::env::temp_dir().join(format!("spritzer-session-facts-claude-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("s.jsonl");
        let first = case1_lines();
        std::fs::write(&p, first.join("\n") + "\n").unwrap();
        let mut tail = Tail::new(p.clone());
        let mut r = ClaudeReader::new(Some(CWD.into()));
        let mut seen = 0;
        assert_eq!(tail.read_new(|l| {
            seen += 1;
            r.feed_line(l);
        }), Some(true));
        assert_eq!(seen, first.len());
        assert_eq!(r.facts().reads.len(), 4);

        let more = [
            assistant(&tool("Read", r#"{"file_path":"C:\\work\\app\\README.md"}"#), r#"{"input_tokens":1,"output_tokens":1}"#, "2026-12-22T10:06:00.000Z"),
            assistant(&tool("Bash", r#"{"command":"head -n 5 src/lib.rs"}"#), r#"{"input_tokens":1,"output_tokens":1}"#, "2026-12-22T10:06:01.000Z"),
            assistant(&tool("Write", r#"{"file_path":"C:\\work\\app\\notes.txt","content":"x"}"#), r#"{"input_tokens":2,"cache_read_input_tokens":90500,"output_tokens":40}"#, "2026-12-22T10:06:02.000Z"),
        ];
        {
            use std::io::Write;
            let mut f = std::fs::OpenOptions::new().append(true).open(&p).unwrap();
            f.write_all((more.join("\n") + "\n").as_bytes()).unwrap();
        }
        seen = 0;
        assert_eq!(tail.read_new(|l| {
            seen += 1;
            r.feed_line(l);
        }), Some(true));
        assert_eq!(seen, 3, "la lettura incrementale passa solo le tre righe nuove");
        let f = r.facts();
        assert_eq!(f.reads.len(), 6);
        assert_eq!(f.reads[4].path, "README.md");
        assert_eq!(f.reads[5], FileRead { path: "src/lib.rs".into(), lines: LineRange { start: 1, end: Some(5) }, before_compaction: false });
        assert_eq!(f.modified, ["src/entity/sql.rs", "notes.txt"]);
        assert_eq!(f.context_tokens, Some(2 + 90_500 + 40));
        assert_eq!(f.last_response_at, parse_rfc3339("2026-12-22T10:06:02.000Z"));
        assert_eq!(tail.read_new(|_| {}), Some(false));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn keeps_the_last_reply_until_the_next_prompt() {
        let mut r = ClaudeReader::new(None);
        r.feed_line(r#"{"type":"user","message":{"role":"user","content":"ciao"}}"#);
        assert_eq!(r.facts().last_reply, None);
        r.feed_line(r#"{"type":"assistant","message":{"id":"m1","model":"claude-x","content":[{"type":"text","text":"Quale file?"}]}}"#);
        assert_eq!(r.facts().last_reply.as_deref(), Some("Quale file?"));
        r.feed_line(r#"{"type":"user","message":{"role":"user","content":"main.rs"}}"#);
        assert_eq!(r.facts().last_reply, None);
    }

    #[test]
    fn reply_facts_go_from_in_progress_to_ready() {
        use crate::entity::prompt::reply::ReplyState;
        let mut r = ClaudeReader::new(None);
        assert_eq!(r.reply_facts(), None);
        r.feed_line(r#"{"type":"user","message":{"role":"user","content":"ciao"}}"#);
        let f = r.reply_facts().unwrap();
        assert_eq!(f.state, ReplyState::InProgress);
        assert_eq!(f.text, "");
        r.feed_line(
            r#"{"type":"assistant","message":{"id":"m1","model":"claude-x","content":[{"type":"text","text":"Ecco fatto."}],"stop_reason":"end_turn"}}"#,
        );
        let f = r.reply_facts().unwrap();
        assert_eq!(f.state, ReplyState::Ready);
        assert_eq!(f.text, "Ecco fatto.");
    }

    #[test]
    fn a_long_reply_keeps_its_end() {
        let text = format!("{}fine?", "è".repeat(REPLY_CHARS));
        let tail = reply_tail(&text);
        assert_eq!(tail.chars().count(), REPLY_CHARS);
        assert!(tail.ends_with("fine?"));
    }
}
