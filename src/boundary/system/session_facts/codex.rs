//! Lettore dei rollout di Codex: righe JSONL in
//! `<CODEX_HOME | %USERPROFILE%\.codex>\sessions\YYYY\MM\DD\rollout-*.jsonl`.
//!
//! Riconosce i comandi di shell dei `response_item` di tipo `function_call` (`shell`,
//! `shell_command`, `local_shell`, `exec_command`), con le letture estratte dal parser puro in
//! `entity::prompt::session`; le patch `apply_patch` (`custom_tool_call` o `function_call`)
//! come file modificati; il contesto dagli eventi `event_msg` di tipo `token_count`
//! (`info.last_token_usage`); l'ora dell'ultima risposta dai messaggi `assistant` o eventi
//! `agent_message`/`task_complete`; la compattazione se il rollout la registra (`compacted`,
//! `context_compacted`, `compaction`).

use super::super::usage::{field, parse_rfc3339};
use crate::entity::prompt::session::{Compaction, SessionFacts, normalize_path, shell_reads};
use serde_json::Value;

/// Accumula i fatti di una sessione Codex dalle righe del suo rollout.
#[derive(Clone, Debug, Default)]
pub struct CodexReader {
    facts: SessionFacts,
    cwd: Option<String>,
}

impl CodexReader {
    pub fn new(cwd: Option<String>) -> Self {
        Self { facts: SessionFacts::default(), cwd }
    }

    pub fn facts(&self) -> &SessionFacts {
        &self.facts
    }

    /// Riga del rollout (JSONL). Le righe che non servono vengono scartate senza parse.
    pub fn feed_line(&mut self, line: &str) {
        if !line.contains("response_item")
            && !line.contains("event_msg")
            && !line.contains("session_meta")
            && !line.contains("turn_context")
            && !line.contains("compacted")
            && !line.contains("compaction")
            && !line.contains("token_count")
            && !line.contains("function_call")
            && !line.contains("custom_tool_call")
            && !(self.cwd.is_none() && line.contains("cwd"))
        {
            return;
        }
        let Ok(v) = serde_json::from_str::<Value>(line) else { return };
        // Formato attuale: {timestamp, type, payload:{type,...}}; formato vecchio: campi al
        // primo livello.
        let p = if v["payload"].is_object() { &v["payload"] } else { &v };
        let outer = v["type"].as_str().unwrap_or_default();
        let inner = p["type"].as_str().unwrap_or_default();
        let at = v["timestamp"].as_str().and_then(parse_rfc3339);
        if outer == "session_meta" || outer == "turn_context" || (self.cwd.is_none() && p["cwd"].is_string() && p["id"].is_string()) {
            if let Some(c) = p["cwd"].as_str() {
                self.cwd = Some(c.to_string());
            }
        }
        match outer {
            "response_item" => self.feed_item(p, at),
            "event_msg" => self.feed_event(p, inner, at),
            "compacted" | "compaction" => self.record_compaction(p, at),
            // Formato vecchio, senza envelope `payload`.
            "function_call" | "custom_tool_call" | "message" => self.feed_item(p, at),
            "token_count" => self.feed_token_count(p),
            _ => {}
        }
    }

    fn feed_item(&mut self, p: &Value, at: Option<i64>) {
        match p["type"].as_str().unwrap_or_default() {
            "function_call" | "custom_tool_call" => self.feed_call(p),
            "message" => {
                if p["role"] == "assistant" {
                    if let Some(t) = at {
                        self.facts.last_response_at = Some(t);
                    }
                }
            }
            "compaction" | "compacted" => self.record_compaction(p, at),
            _ => {}
        }
    }

    fn feed_call(&mut self, p: &Value) {
        let name = p["name"].as_str().unwrap_or_default().to_ascii_lowercase();
        if name.contains("patch") {
            if let Some(patch) = patch_text(p) {
                self.record_patch(&patch);
            }
            return;
        }
        if !is_shell_tool(&name) {
            return;
        }
        let Some(cmd) = shell_command(p) else { return };
        for r in shell_reads(&cmd) {
            let path = normalize_path(self.cwd.as_deref(), &r.path);
            self.facts.record_read(path, r.lines);
        }
    }

    fn feed_event(&mut self, p: &Value, inner: &str, at: Option<i64>) {
        match inner {
            "token_count" => self.feed_token_count(p),
            "context_compacted" | "compacted" | "compaction" => self.record_compaction(p, at),
            "agent_message" | "task_complete" => {
                if let Some(t) = at {
                    self.facts.last_response_at = Some(t);
                }
            }
            _ => {}
        }
    }

    fn feed_token_count(&mut self, p: &Value) {
        let info = &p["info"];
        if !info.is_object() {
            return;
        }
        let last = field(info, "last_token_usage", "lastTokenUsage");
        if !last.is_object() {
            return;
        }
        let n = |k: &str| field(last, k, camel(k)).as_u64().unwrap_or(0);
        let total = field(last, "total_tokens", "totalTokens").as_u64().unwrap_or(0);
        let context = if total > 0 { total } else { n("input_tokens") + n("output_tokens") };
        if context > 0 {
            self.facts.context_tokens = Some(context);
        }
        if let Some(w) = field(info, "model_context_window", "modelContextWindow").as_u64().filter(|w| *w > 0) {
            self.facts.context_window = Some(w);
        }
    }

    fn record_patch(&mut self, patch: &str) {
        for line in patch.lines() {
            let line = line.trim();
            let path = if let Some(p) = line
                .strip_prefix("*** Update File:")
                .or_else(|| line.strip_prefix("*** Add File:"))
                .or_else(|| line.strip_prefix("*** Delete File:"))
                .or_else(|| line.strip_prefix("*** Move to:"))
            {
                Some(p)
            } else if let Some(p) = line.strip_prefix("+++ ") {
                // Fallback per patch in formato diff unificato.
                let p = p.split('\t').next().unwrap_or(p).trim();
                Some(p.strip_prefix("b/").unwrap_or(p))
            } else {
                None
            };
            let Some(path) = path.map(str::trim).filter(|p| !p.is_empty()) else { continue };
            if path == "/dev/null" {
                continue;
            }
            let path = normalize_path(self.cwd.as_deref(), path);
            self.facts.record_modified(path);
        }
    }

    fn record_compaction(&mut self, p: &Value, at: Option<i64>) {
        let num = |keys: &[&str]| keys.iter().find_map(|k| p[*k].as_u64());
        self.facts.record_compaction(Compaction {
            at,
            before_tokens: num(&["pre_tokens", "preTokens", "before_tokens", "beforeTokens"]),
            after_tokens: num(&["post_tokens", "postTokens", "after_tokens", "afterTokens"]),
        });
    }
}

fn camel(snake: &str) -> &str {
    match snake {
        "input_tokens" => "inputTokens",
        "output_tokens" => "outputTokens",
        _ => snake,
    }
}

fn is_shell_tool(name: &str) -> bool {
    name.contains("shell")
        || matches!(name, "exec_command" | "exec" | "run_command" | "command" | "unified_exec")
}

/// Argomenti di una chiamata a strumento: di solito `arguments` e' una stringa JSON con il
/// comando; `custom_tool_call` porta il testo in `input`; alcune versioni usano un oggetto.
fn call_arguments(p: &Value) -> Option<Value> {
    match p.get("arguments") {
        Some(Value::String(s)) => serde_json::from_str::<Value>(s).ok(),
        Some(v) if v.is_object() => Some(v.clone()),
        _ => match p.get("input") {
            Some(Value::String(s)) => serde_json::from_str::<Value>(s).ok().or_else(|| Some(Value::String(s.clone()))),
            Some(v) if v.is_object() => Some(v.clone()),
            _ => None,
        },
    }
}

fn shell_command(p: &Value) -> Option<String> {
    let args = call_arguments(p)?;
    if let Some(cmd) = args["cmd"].as_str().or_else(|| args["command"].as_str()) {
        return Some(cmd.to_string());
    }
    if let Some(arr) = args["command"].as_array() {
        return command_from_argv(arr);
    }
    match args {
        Value::String(s) if !s.trim().is_empty() => Some(s),
        _ => None,
    }
}

/// Comando effettivo da un argv del tipo `["powershell", "-Command", "Get-Content ..."]`,
/// `["bash", "-lc", "..."]`, `["cmd", "/c", "..."]`; altrimenti gli argomenti uniti.
fn command_from_argv(arr: &[Value]) -> Option<String> {
    let toks: Vec<&str> = arr.iter().filter_map(Value::as_str).collect();
    if toks.is_empty() {
        return None;
    }
    let program = toks[0].rsplit(['/', '\\']).next().unwrap_or(toks[0]).to_ascii_lowercase();
    let program = program.strip_suffix(".exe").unwrap_or(&program);
    let is_shell = matches!(program, "bash" | "sh" | "zsh" | "fish" | "pwsh" | "powershell" | "cmd");
    if is_shell {
        for (i, t) in toks.iter().enumerate().skip(1) {
            let flag = t.to_ascii_lowercase();
            if matches!(flag.as_str(), "-c" | "-lc" | "-command" | "/c") {
                if let Some(cmd) = toks.get(i + 1) {
                    return Some((*cmd).to_string());
                }
            }
        }
    }
    Some(
        toks.iter()
            .map(|t| if t.contains(char::is_whitespace) && !(t.starts_with('"') || t.starts_with('\'')) { format!("\"{t}\"") } else { (*t).to_string() })
            .collect::<Vec<_>>()
            .join(" "),
    )
}

fn patch_text(p: &Value) -> Option<String> {
    if let Some(s) = p["input"].as_str() {
        return Some(s.to_string());
    }
    match call_arguments(p)? {
        Value::String(s) => Some(s),
        v => v["input"].as_str().map(str::to_string).or_else(|| v["patch"].as_str().map(str::to_string)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::boundary::system::session_facts::tail::Tail;
    use crate::entity::prompt::session::{FileRead, LineRange};

    const CWD: &str = r"C:\work\app";

    fn line(v: serde_json::Value) -> String {
        v.to_string()
    }

    fn session_meta() -> String {
        line(serde_json::json!({
            "timestamp": "2026-12-22T10:00:00.000Z",
            "type": "session_meta",
            "payload": {"id": "abc-1", "cwd": CWD, "originator": "codex_cli_rs", "cli_version": "0.80.0"}
        }))
    }

    fn shell_call(command: serde_json::Value) -> String {
        let args = serde_json::json!({"command": command}).to_string();
        line(serde_json::json!({
            "timestamp": "2026-12-22T10:00:01.000Z",
            "type": "response_item",
            "payload": {"type": "function_call", "name": "shell", "arguments": args, "call_id": "c1"}
        }))
    }

    fn apply_patch(input: &str) -> String {
        line(serde_json::json!({
            "timestamp": "2026-12-22T10:00:02.000Z",
            "type": "response_item",
            "payload": {"type": "custom_tool_call", "name": "apply_patch", "input": input, "call_id": "c2"}
        }))
    }

    fn token_count(last_total: u64, input: u64, output: u64, ts: &str) -> String {
        line(serde_json::json!({
            "timestamp": ts,
            "type": "event_msg",
            "payload": {
                "type": "token_count",
                "info": {
                    "total_token_usage": {"input_tokens": input + 5000, "cached_input_tokens": 3000, "output_tokens": output + 100, "total_tokens": last_total + 5000},
                    "last_token_usage": {"input_tokens": input, "cached_input_tokens": 0, "output_tokens": output, "total_tokens": last_total},
                    "model_context_window": 272000
                },
                "rate_limits": null
            }
        }))
    }

    #[test]
    fn reads_codex_case_i08_2() {
        let mut r = CodexReader::new(Some(CWD.into()));
        for l in [
            session_meta(),
            shell_call(serde_json::json!(["powershell", "-NoProfile", "-Command", r"Get-Content src\entity\sql.rs -TotalCount 50"])),
            apply_patch("*** Begin Patch\n*** Update File: src/entity/sql.rs\n@@\n-a\n+b\n*** End Patch"),
            token_count(2800, 2500, 300, "2026-12-22T10:00:03.000Z"),
            line(serde_json::json!({
                "timestamp": "2026-12-22T10:00:04.000Z",
                "type": "response_item",
                "payload": {"type": "message", "role": "assistant", "content": [{"type": "output_text", "text": "fatto"}]}
            })),
        ] {
            r.feed_line(&l);
        }
        let f = r.facts();
        assert_eq!(
            f.reads,
            vec![FileRead { path: "src/entity/sql.rs".into(), lines: LineRange { start: 1, end: Some(50) }, before_compaction: false }]
        );
        assert_eq!(f.modified, ["src/entity/sql.rs"]);
        assert_eq!(f.context_tokens, Some(2800));
        assert_eq!(f.context_window, Some(272_000));
        assert_eq!(f.last_response_at, parse_rfc3339("2026-12-22T10:00:04.000Z"));
        assert!(f.compactions.is_empty());
    }

    #[test]
    fn reads_shell_from_string_cmd_and_multiple_reads() {
        let mut r = CodexReader::new(Some(CWD.into()));
        r.feed_line(&session_meta());
        // function_call con arguments oggetto e comando stringa (shell_command/exec_command).
        r.feed_line(&line(serde_json::json!({
            "type": "response_item",
            "payload": {"type": "function_call", "name": "exec_command", "arguments": serde_json::json!({"cmd": "sed -n '10,20p' src/lib.rs && cat Cargo.toml"}).to_string()}
        })));
        // Più letture in pipe e separatori, con `Get-Content` e `head`.
        r.feed_line(&shell_call(serde_json::json!("Get-Content notes.txt | Select-Object -First 7; head -n 3 README.md")));
        // Strumento che non è shell né patch: ignorato.
        r.feed_line(&line(serde_json::json!({
            "type": "response_item",
            "payload": {"type": "function_call", "name": "update_plan", "arguments": "{\"plan\":\"cat x\"}"}
        })));
        let f = r.facts();
        assert_eq!(f.reads.len(), 4);
        assert_eq!(f.reads[0], FileRead { path: "src/lib.rs".into(), lines: LineRange { start: 10, end: Some(20) }, before_compaction: false });
        assert_eq!(f.reads[1], FileRead { path: "Cargo.toml".into(), lines: LineRange::whole(), before_compaction: false });
        assert_eq!(f.reads[2], FileRead { path: "notes.txt".into(), lines: LineRange { start: 1, end: Some(7) }, before_compaction: false });
        assert_eq!(f.reads[3], FileRead { path: "README.md".into(), lines: LineRange { start: 1, end: Some(3) }, before_compaction: false });
        assert!(f.modified.is_empty());
    }

    #[test]
    fn patches_record_modified_files_and_dedup() {
        let mut r = CodexReader::new(Some(CWD.into()));
        r.feed_line(&session_meta());
        r.feed_line(&apply_patch(
            "*** Begin Patch\n*** Add File: src/new.rs\n+fn main() {}\n*** Update File: src\\old.rs\n@@\n*** Move to: src/moved.rs\n*** Delete File: C:\\work\\app\\temp.txt\n*** End Patch",
        ));
        // Patch come function_call con arguments JSON contenente `input`.
        let args = serde_json::json!({"input": "*** Begin Patch\n*** Update File: src/old.rs\n*** End Patch"}).to_string();
        r.feed_line(&line(serde_json::json!({
            "type": "response_item",
            "payload": {"type": "function_call", "name": "apply_patch", "arguments": args}
        })));
        let f = r.facts();
        assert_eq!(f.modified, ["src/new.rs", "src/old.rs", "src/moved.rs", "temp.txt"]);
        assert!(f.reads.is_empty());
    }

    #[test]
    fn context_from_token_count_and_compaction_marks_earlier_reads() {
        let mut r = CodexReader::new(Some(CWD.into()));
        r.feed_line(&session_meta());
        r.feed_line(&shell_call(serde_json::json!("cat a.rs")));
        // Compattazione registrata come `compacted` con token pre/post.
        r.feed_line(&line(serde_json::json!({
            "timestamp": "2026-12-22T10:05:00.000Z",
            "type": "compacted",
            "payload": {"message": "compattato", "preTokens": 100000, "postTokens": 12000}
        })));
        r.feed_line(&shell_call(serde_json::json!("cat b.rs")));
        // Vecchio formato: campi al primo livello e token_count con campi camelCase.
        r.feed_line(&line(serde_json::json!({
            "timestamp": "2026-12-22T10:06:00.000Z",
            "type": "token_count",
            "info": {"lastTokenUsage": {"inputTokens": 1000, "outputTokens": 200, "totalTokens": 1200}}
        })));
        // Compattazione come evento e messaggio dell'agente.
        r.feed_line(&line(serde_json::json!({
            "timestamp": "2026-12-22T10:07:00.000Z",
            "type": "event_msg",
            "payload": {"type": "context_compacted"}
        })));
        r.feed_line(&line(serde_json::json!({
            "timestamp": "2026-12-22T10:08:00.000Z",
            "type": "event_msg",
            "payload": {"type": "agent_message", "message": "ok"}
        })));
        let f = r.facts();
        assert_eq!(f.compactions.len(), 2);
        assert_eq!(f.compactions[0].at, parse_rfc3339("2026-12-22T10:05:00.000Z"));
        assert_eq!((f.compactions[0].before_tokens, f.compactions[0].after_tokens), (Some(100_000), Some(12_000)));
        assert_eq!(f.compactions[1].at, parse_rfc3339("2026-12-22T10:07:00.000Z"));
        assert!(f.reads[0].before_compaction);
        assert!(f.reads[1].before_compaction, "la seconda compattazione segna anche b.rs come anteriore");
        assert_eq!(f.context_tokens, Some(1200));
        assert_eq!(f.last_response_at, parse_rfc3339("2026-12-22T10:08:00.000Z"));
    }

    #[test]
    fn ignores_malformed_and_unrelated_lines_and_reads_cwd_from_turn_context() {
        let mut r = CodexReader::new(None);
        r.feed_line("{non json");
        r.feed_line(r#"{"type":"turn_context","payload":{"cwd":"C:\\work\\app","model":"gpt-5-codex"}}"#);
        r.feed_line(r#"{"type":"event_msg","payload":{"type":"user_message","message":"ciao"}}"#);
        r.feed_line(r#"{"type":"response_item","payload":{"type":"reasoning","summary":[]}}"#);
        r.feed_line(&line(serde_json::json!({
            "type": "event_msg",
            "payload": {"type": "token_count", "info": null}
        })));
        r.feed_line(&shell_call(serde_json::json!(r"C:\work\app\src\a.rs")));
        assert!(r.facts().reads.is_empty());
        r.feed_line(&shell_call(serde_json::json!("cat src/a.rs")));
        assert_eq!(r.facts().reads[0].path, "src/a.rs", "cwd preso da turn_context");
        assert_eq!(r.facts().context_tokens, None);
        assert_eq!(r.facts().last_response_at, None);
    }

    #[test]
    fn reads_only_appended_lines_incrementally() {
        let dir = std::env::temp_dir().join(format!("spritzer-session-facts-codex-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("rollout-abc.jsonl");
        let first = [
            session_meta(),
            shell_call(serde_json::json!(["powershell", "-Command", r"Get-Content src\entity\sql.rs -TotalCount 50"])),
            apply_patch("*** Begin Patch\n*** Update File: src/entity/sql.rs\n*** End Patch"),
        ];
        std::fs::write(&p, first.join("\n") + "\n").unwrap();
        let mut tail = Tail::new(p.clone());
        let mut r = CodexReader::new(Some(CWD.into()));
        let mut seen = 0;
        assert_eq!(tail.read_new(|l| {
            seen += 1;
            r.feed_line(l);
        }), Some(true));
        assert_eq!(seen, 3);
        assert_eq!(r.facts().reads.len(), 1);
        assert_eq!(r.facts().modified, ["src/entity/sql.rs"]);

        let more = [
            shell_call(serde_json::json!("cat Cargo.toml")),
            apply_patch("*** Begin Patch\n*** Update File: src/entity/sql.rs\n*** Update File: src/lib.rs\n*** End Patch"),
            token_count(22400, 21000, 1400, "2026-12-22T10:09:00.000Z"),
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
        assert_eq!(f.reads.len(), 2);
        assert_eq!(f.reads[1], FileRead { path: "Cargo.toml".into(), lines: LineRange::whole(), before_compaction: false });
        assert_eq!(f.modified, ["src/entity/sql.rs", "src/lib.rs"]);
        assert_eq!(f.context_tokens, Some(22_400));
        assert_eq!(tail.read_new(|_| {}), Some(false));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
