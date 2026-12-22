//! Lettore degli eventi di GitHub Copilot CLI: righe JSONL di
//! `COPILOT_HOME\session-state\<id>\events.jsonl`.
//!
//! Gli eventi interessanti sono `assistant.message` (con `toolRequests`), `tool.execution_start`,
//! `assistant.turn_end` e `session.usage_record`. Il formato non è documentato e cambia fra
//! versioni della CLI: i nomi dei campi si cercano ovunque nel JSON, senza distinguere maiuscole,
//! `_` e `-` (stessa logica tollerante di `sessions.rs`). Le chiamate agli strumenti che leggono
//! file, le modifiche e i comandi di shell alimentano il modello comune in
//! `entity::prompt::session`; il contesto viene da `session.usage_record`.

use crate::boundary::system::usage::{copilot_sessions_dir, parse_rfc3339, same_dir};
use crate::entity::prompt::session::{LineRange, SessionFacts, normalize_path, shell_reads};
use serde_json::Value;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// Accumula i fatti di una sessione GitHub Copilot CLI dalle righe del suo `events.jsonl`.
#[derive(Clone, Debug, Default)]
pub struct CopilotReader {
    facts: SessionFacts,
    cwd: Option<String>,
    seen_calls: HashSet<String>,
}

impl CopilotReader {
    pub fn new(cwd: Option<String>) -> Self {
        Self { facts: SessionFacts::default(), cwd, seen_calls: HashSet::new() }
    }

    pub fn facts(&self) -> &SessionFacts {
        &self.facts
    }

    /// Riga di `events.jsonl`. Le righe che non riguardano i fatti della sessione si scartano
    /// senza parse (i risultati degli strumenti possono essere enormi).
    pub fn feed_line(&mut self, line: &str) {
        if !line.contains("session.start")
            && !line.contains("session.context_changed")
            && !line.contains("assistant.message")
            && !line.contains("assistant.turn_end")
            && !line.contains("tool.execution_start")
            && !line.contains("session.usage_record")
        {
            return;
        }
        let Ok(v) = serde_json::from_str::<Value>(line) else { return };
        let ty = v["type"]
            .as_str()
            .or_else(|| v["event"].as_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        match ty.as_str() {
            "session.start" | "session.context_changed" => self.feed_cwd(&v),
            "assistant.message" => {
                if let Some(ts) = event_time(&v) {
                    self.facts.last_response_at = Some(ts);
                }
                self.feed_tool_requests(&v);
            }
            "assistant.turn_end" => {
                if let Some(ts) = event_time(&v) {
                    self.facts.last_response_at = Some(ts);
                }
            }
            "tool.execution_start" => {
                let data = &v["data"];
                let name = find_str(data, &["toolname", "name", "tool"]).unwrap_or_default();
                let raw_args = find_value(data, &["arguments", "input", "args", "parameters"]);
                let call_id = find_str(data, &["toolcallid", "callid"]);
                self.record_call(name, raw_args, call_id);
            }
            "session.usage_record" => self.feed_usage(&v),
            _ => {}
        }
    }

    fn feed_cwd(&mut self, v: &Value) {
        let data = &v["data"];
        if let Some(c) = find_str(data, &["cwd", "workingdirectory", "workdir"]) {
            if !c.is_empty() {
                self.cwd = Some(c.to_string());
            }
        }
    }

    fn feed_tool_requests(&mut self, v: &Value) {
        let items = v["data"]["toolRequests"]
            .as_array()
            .or_else(|| v["data"]["tool_requests"].as_array())
            .or_else(|| v["toolRequests"].as_array())
            .or_else(|| find_value(&v["data"], &["toolrequests"]).and_then(Value::as_array));
        let Some(items) = items else { return };
        for tr in items {
            let name = find_str(tr, &["name", "toolname", "tool"]).unwrap_or_default();
            let raw_args = find_value(tr, &["arguments", "input", "args", "parameters"]);
            let call_id = find_str(tr, &["toolcallid", "callid"]);
            self.record_call(name, raw_args, call_id);
        }
    }

    fn record_call(&mut self, raw_name: &str, raw_args: Option<&Value>, call_id: Option<&str>) {
        if let Some(id) = call_id.filter(|s| !s.is_empty()) {
            if !self.seen_calls.insert(id.to_string()) {
                return;
            }
        }
        let name = normalize_tool_name(raw_name);
        if name.is_empty() {
            return;
        }
        let args = raw_args.map(args_value).unwrap_or(Value::Null);
        let base = name.rsplit('.').next().unwrap_or(&name);
        match base {
            "view" | "read" | "read_file" | "readfile" | "get_file" | "open_file" => {
                self.record_read_call(&args);
            }
            "str_replace_editor" | "editor" => {
                let cmd = find_str(&args, &["command", "cmd"]).unwrap_or("view").to_ascii_lowercase();
                if cmd == "view" {
                    self.record_read_call(&args);
                } else {
                    self.record_modify_call(&args);
                }
            }
            "edit" | "write" | "create" | "write_file" | "writefile" | "edit_file" | "editfile"
            | "multi_edit" | "multiedit" | "notebook_edit" | "insert" | "delete_file"
            | "move_file" | "rename_file" | "patch" => self.record_modify_call(&args),
            "apply_patch" => self.record_patch(&args),
            "bash" | "shell" | "powershell" | "pwsh" | "sh" | "cmd" | "run_command"
            | "execute_command" | "terminal" => self.record_shell(&args),
            _ => {}
        }
    }

    fn record_read_call(&mut self, args: &Value) {
        if find_u64(args, &["limit", "count", "linecount"]) == Some(0) {
            return;
        }
        let lines = tool_lines(args);
        let mut paths = Vec::new();
        collect_strings(
            args,
            &["path", "filepath", "file", "targetfile", "filename", "file_name", "literalpath"],
            &mut paths,
        );
        for raw in paths {
            let path = normalize_path(self.cwd.as_deref(), &raw);
            self.facts.record_read(path, lines);
        }
    }

    fn record_modify_call(&mut self, args: &Value) {
        let mut paths = Vec::new();
        collect_strings(
            args,
            &[
                "path",
                "filepath",
                "file",
                "targetfile",
                "filename",
                "file_name",
                "literalpath",
                "newpath",
                "new_path",
                "destination",
                "dest",
            ],
            &mut paths,
        );
        for raw in paths {
            let path = normalize_path(self.cwd.as_deref(), &raw);
            self.facts.record_modified(path);
        }
    }

    fn record_patch(&mut self, args: &Value) {
        let mut texts = Vec::new();
        collect_strings(args, &["input", "patch", "diff", "content", "text"], &mut texts);
        for text in texts {
            for line in text.lines() {
                let t = line.trim();
                let marker = ["*** Update File:", "*** Add File:", "*** Delete File:", "*** Move to:"]
                    .iter()
                    .find_map(|m| t.strip_prefix(m));
                if let Some(rest) = marker {
                    let raw = rest.trim();
                    if !raw.is_empty() {
                        let path = normalize_path(self.cwd.as_deref(), raw);
                        self.facts.record_modified(path);
                    }
                }
            }
        }
    }

    fn record_shell(&mut self, args: &Value) {
        let mut commands = Vec::new();
        collect_strings(args, &["command", "cmd", "script"], &mut commands);
        for command in commands {
            for r in shell_reads(&command) {
                let path = normalize_path(self.cwd.as_deref(), &r.path);
                self.facts.record_read(path, r.lines);
            }
        }
    }

    fn feed_usage(&mut self, v: &Value) {
        let data = &v["data"];
        let u = if data["usage"].is_object() { &data["usage"] } else { data };
        let input = find_u64(u, &["inputtokens", "prompttokens"]);
        let output = find_u64(u, &["outputtokens", "completiontokens"]);
        if input.is_none() && output.is_none() {
            return;
        }
        self.facts.context_tokens = Some(input.unwrap_or(0).saturating_add(output.unwrap_or(0)));
    }
}

/// Nome dello strumento in minuscolo, con `-` e spazi normalizzati in `_`.
fn normalize_tool_name(raw: &str) -> String {
    raw.trim()
        .chars()
        .map(|c| if c == '-' || c.is_whitespace() { '_' } else { c.to_ascii_lowercase() })
        .collect()
}

/// Chiave di confronto dei campi JSON: solo alfanumerici in minuscolo (`file_path` ->
/// `filepath`, `viewRange` -> `viewrange`).
fn norm_key(k: &str) -> String {
    k.chars().filter(|c| c.is_ascii_alphanumeric()).map(|c| c.to_ascii_lowercase()).collect()
}

fn find_value<'a>(v: &'a Value, keys: &[&str]) -> Option<&'a Value> {
    match v {
        Value::Object(map) => {
            for (k, val) in map {
                let nk = norm_key(k);
                if keys.iter().any(|want| *want == nk) {
                    return Some(val);
                }
            }
            map.values().find_map(|val| find_value(val, keys))
        }
        Value::Array(items) => items.iter().find_map(|x| find_value(x, keys)),
        _ => None,
    }
}

fn find_str<'a>(v: &'a Value, keys: &[&str]) -> Option<&'a str> {
    match v {
        Value::Object(map) => {
            for (k, val) in map {
                if keys.iter().any(|want| *want == norm_key(k)) {
                    if let Some(s) = val.as_str() {
                        if !s.is_empty() {
                            return Some(s);
                        }
                    }
                }
            }
            map.values().find_map(|val| find_str(val, keys))
        }
        Value::Array(items) => items.iter().find_map(|x| find_str(x, keys)),
        _ => None,
    }
}

fn collect_strings(v: &Value, keys: &[&str], out: &mut Vec<String>) {
    match v {
        Value::Object(map) => {
            for (k, val) in map {
                if keys.iter().any(|want| *want == norm_key(k)) {
                    match val {
                        Value::String(s) => {
                            let s = s.trim();
                            if !s.is_empty() {
                                out.push(s.to_string());
                            }
                        }
                        Value::Array(items) => {
                            for item in items {
                                if let Some(s) = item.as_str().map(str::trim).filter(|s| !s.is_empty()) {
                                    out.push(s.to_string());
                                }
                            }
                        }
                        _ => {}
                    }
                }
                collect_strings(val, keys, out);
            }
        }
        Value::Array(items) => {
            for x in items {
                collect_strings(x, keys, out);
            }
        }
        _ => {}
    }
}

fn value_i64(v: &Value) -> Option<i64> {
    v.as_i64()
        .or_else(|| v.as_f64().map(|f| f as i64))
        .or_else(|| v.as_str().and_then(|s| s.trim().parse::<i64>().ok()))
}

fn find_u64(v: &Value, keys: &[&str]) -> Option<u64> {
    find_value(v, keys).and_then(|x| {
        x.as_u64()
            .or_else(|| x.as_i64().filter(|n| *n >= 0).map(|n| n as u64))
            .or_else(|| x.as_f64().filter(|n| *n >= 0.0).map(|n| n as u64))
            .or_else(|| x.as_str().and_then(|s| s.trim().parse::<u64>().ok()))
    })
}

/// Argomenti di una chiamata: oggetto JSON oppure stringa che contiene l'oggetto JSON.
fn args_value(raw: &Value) -> Value {
    match raw {
        Value::String(s) => serde_json::from_str::<Value>(s).unwrap_or(Value::String(s.clone())),
        other => other.clone(),
    }
}

/// Intervallo di righe letto da uno strumento di lettura: `view_range`/`range` (stile
/// `str_replace_editor`, `-1` = fine file) oppure `offset`/`limit`/`start`/`end`.
fn tool_lines(args: &Value) -> LineRange {
    if let Some(arr) = find_value(args, &["viewrange", "range", "linerange", "lines"]).and_then(Value::as_array) {
        let nums: Vec<i64> = arr.iter().filter_map(value_i64).collect();
        if nums.len() >= 2 {
            let start = nums[0].max(1).min(i64::from(u32::MAX)) as u32;
            let end = if nums[1] <= 0 {
                None
            } else {
                Some(nums[1].max(i64::from(start)).min(i64::from(u32::MAX)) as u32)
            };
            return LineRange { start, end };
        }
        if nums.len() == 1 {
            let line = nums[0].max(1).min(i64::from(u32::MAX)) as u32;
            return LineRange { start: line, end: Some(line) };
        }
    }
    let offset = find_u64(args, &["offset", "start", "startline", "firstline", "beginline"]);
    let limit = find_u64(args, &["limit", "count", "linecount", "maxlines"]);
    let end = find_u64(args, &["end", "endline", "lastline", "last_line"]);
    let start = offset.unwrap_or(1).max(1);
    if let Some(e) = end {
        let start = u32::try_from(start).unwrap_or(u32::MAX);
        let end = u32::try_from(e.max(u64::from(start))).unwrap_or(u32::MAX);
        return LineRange { start, end: Some(end) };
    }
    LineRange::from_offset_limit(offset, limit)
}

fn event_time(v: &Value) -> Option<i64> {
    let ts = v.get("timestamp").or_else(|| v.get("time"))?;
    ts.as_str()
        .and_then(|s| parse_rfc3339(s).or_else(|| s.parse::<i64>().ok()))
        .or_else(|| ts.as_i64())
        .or_else(|| ts.as_f64().map(|f| f as i64))
}

/// `events.jsonl` della sessione di GitHub Copilot CLI più recente della cartella `cwd`.
pub fn find_copilot_events(cwd: &str) -> Option<PathBuf> {
    find_copilot_events_in(&copilot_sessions_dir()?, cwd)
}

/// `events.jsonl` di GitHub Copilot CLI più recente della cartella `cwd` dentro `root`
/// (`session-state`), ordinati per ora di modifica.
pub fn find_copilot_events_in(root: &Path, cwd: &str) -> Option<PathBuf> {
    let mut files: Vec<(std::time::SystemTime, PathBuf)> = std::fs::read_dir(root)
        .ok()?
        .flatten()
        .map(|e| e.path().join("events.jsonl"))
        .filter_map(|p| Some((std::fs::metadata(&p).and_then(|m| m.modified()).ok()?, p)))
        .collect();
    files.sort_by_key(|f| std::cmp::Reverse(f.0));
    for (_, p) in files.into_iter().take(60) {
        if copilot_events_cwd(&p).as_deref().is_some_and(|c| same_dir(c, cwd)) {
            return Some(p);
        }
    }
    None
}

/// Cwd della sessione dalla testa di `events.jsonl` (prime righe, evento `session.start`).
fn copilot_events_cwd(p: &Path) -> Option<String> {
    use std::io::Read;
    let mut f = std::fs::File::open(p).ok()?;
    let mut buf = vec![0u8; 64 * 1024];
    let n = f.read(&mut buf).ok()?;
    for line in buf[..n].split(|b| *b == b'\n').take(5) {
        let Ok(l) = std::str::from_utf8(line) else { continue };
        let Ok(v) = serde_json::from_str::<Value>(l) else { continue };
        let ty = v["type"].as_str().or_else(|| v["event"].as_str()).unwrap_or_default();
        if ty.eq_ignore_ascii_case("session.start") {
            if let Some(c) = find_str(&v["data"], &["cwd", "workingdirectory", "workdir"]) {
                return Some(c.to_string());
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::prompt::session::FileRead;

    const CWD: &str = r"C:\work\app";

    fn line(v: Value) -> String {
        v.to_string()
    }

    fn case_i08_3() -> Vec<String> {
        vec![
            line(serde_json::json!({
                "type": "session.start",
                "id": "e0",
                "timestamp": "2026-12-22T10:00:00.000Z",
                "data": { "sessionId": "11111111-2222-3333-4444-555555555555", "context": { "cwd": CWD } }
            })),
            line(serde_json::json!({
                "type": "user.message",
                "id": "e1",
                "timestamp": "2026-12-22T10:00:00.500Z",
                "data": { "content": "guarda sql.rs" }
            })),
            line(serde_json::json!({
                "type": "assistant.message",
                "id": "e2",
                "timestamp": "2026-12-22T10:00:01.000Z",
                "data": {
                    "content": "",
                    "toolRequests": [
                        {
                            "toolCallId": "call-view",
                            "name": "view",
                            "arguments": { "path": r"C:\work\app\src\entity\sql.rs", "view_range": [1440, 1549] }
                        },
                        {
                            "toolCallId": "call-edit",
                            "name": "edit",
                            "arguments": { "path": r"C:\work\app\src\entity\sql.rs", "old_str": "a", "new_str": "b" }
                        },
                        {
                            "toolCallId": "call-bash",
                            "name": "bash",
                            "arguments": { "command": "sed -n '1980,2020p' src/entity/sql.rs && cat Cargo.toml" }
                        }
                    ]
                }
            })),
            // La stessa chiamata ripetuta in tool.execution_start non si conta due volte.
            line(serde_json::json!({
                "type": "tool.execution_start",
                "id": "e3",
                "timestamp": "2026-12-22T10:00:02.000Z",
                "data": {
                    "toolCallId": "call-view",
                    "toolName": "view",
                    "arguments": { "path": r"C:\work\app\src\entity\sql.rs", "view_range": [1440, 1549] }
                }
            })),
            line(serde_json::json!({
                "type": "tool.execution_complete",
                "id": "e4",
                "timestamp": "2026-12-22T10:00:03.000Z",
                "data": { "toolCallId": "call-view", "success": true, "result": { "content": "riga enorme" } }
            })),
            line(serde_json::json!({
                "type": "assistant.turn_end",
                "id": "e5",
                "timestamp": "2026-12-22T10:00:05.000Z",
                "data": {}
            })),
            line(serde_json::json!({
                "type": "session.usage_record",
                "id": "e6",
                "timestamp": "2026-12-22T10:00:06.000Z",
                "data": {
                    "usage": {
                        "model": "claude-sonnet-4.5",
                        "inputTokens": 12000,
                        "outputTokens": 300,
                        "cacheReadTokens": 9000,
                        "maxPromptTokens": 200000
                    }
                }
            })),
        ]
    }

    #[test]
    fn reads_copilot_case_i08_3() {
        let mut r = CopilotReader::new(Some(CWD.into()));
        for l in case_i08_3() {
            r.feed_line(&l);
        }
        let f = r.facts();
        assert_eq!(
            f.reads,
            vec![
                FileRead { path: "src/entity/sql.rs".into(), lines: LineRange { start: 1440, end: Some(1549) }, before_compaction: false },
                FileRead { path: "src/entity/sql.rs".into(), lines: LineRange { start: 1980, end: Some(2020) }, before_compaction: false },
                FileRead { path: "Cargo.toml".into(), lines: LineRange::whole(), before_compaction: false },
            ]
        );
        assert_eq!(f.modified, ["src/entity/sql.rs"]);
        assert_eq!(f.context_tokens, Some(12300));
        assert_eq!(f.last_response_at, parse_rfc3339("2026-12-22T10:00:05.000Z"));
        assert!(f.compactions.is_empty());
    }

    #[test]
    fn permissive_fields_and_tools() {
        let mut r = CopilotReader::new(Some(CWD.into()));
        let lines = [
            // Nomi con maiuscole/underscore, argomenti come stringa JSON, view_range aperto.
            r#"{"type":"tool.execution_start","timestamp":"2026-12-22T10:01:00Z","data":{"toolCallId":"c1","tool_name":"str_replace_editor","arguments":"{\"command\":\"view\",\"path\":\"C:\\\\work\\\\app\\\\README.md\",\"view_range\":[5,-1]}"}}"#.to_string(),
            // offset/limit di un Read, campi annidati.
            r#"{"type":"assistant.message","timestamp":"2026-12-22T10:01:01Z","data":{"toolRequests":[{"toolCallId":"c2","name":"read_file","input":{"filePath":"C:\\work\\app\\src\\lib.rs","offset":10,"limit":20}}]}}"#.to_string(),
            // create e apply_patch modificano file.
            r#"{"type":"tool.execution_start","timestamp":"2026-12-22T10:01:02Z","data":{"toolCallId":"c3","toolName":"create","arguments":{"path":"C:\\work\\app\\notes.txt","file_text":"x"}}}"#.to_string(),
            r#"{"type":"tool.execution_start","timestamp":"2026-12-22T10:01:03Z","data":{"toolCallId":"c4","toolName":"apply_patch","arguments":{"input":"*** Begin Patch\n*** Update File: src/entity/sql.rs\n@@\n*** Add File: src/new.rs\n+x\n*** End Patch"}}}"#.to_string(),
            // Shell: powershell legge un file con Get-Content, str_replace modifica.
            r#"{"type":"tool.execution_start","timestamp":"2026-12-22T10:01:04Z","data":{"toolCallId":"c5","toolName":"powershell","arguments":{"command":"Get-Content src\\entity\\sql.rs -TotalCount 50"}}}"#.to_string(),
            r#"{"type":"tool.execution_start","timestamp":"2026-12-22T10:01:05Z","data":{"toolCallId":"c6","toolName":"str_replace_editor","arguments":{"command":"str_replace","path":"C:\\work\\app\\src\\a.rs","old_str":"a","new_str":"b"}}}"#.to_string(),
            // Forma alternativa: usage piatto in data e timestamp numerico.
            r#"{"event":"session.usage_record","timestamp":1797000000,"data":{"prompt_tokens":500,"completion_tokens":50}}"#.to_string(),
        ];
        for l in lines {
            r.feed_line(&l);
        }
        let f = r.facts();
        assert_eq!(
            f.reads,
            vec![
                FileRead { path: "README.md".into(), lines: LineRange { start: 5, end: None }, before_compaction: false },
                FileRead { path: "src/lib.rs".into(), lines: LineRange { start: 10, end: Some(29) }, before_compaction: false },
                FileRead { path: "src/entity/sql.rs".into(), lines: LineRange { start: 1, end: Some(50) }, before_compaction: false },
            ]
        );
        assert_eq!(
            f.modified,
            ["notes.txt", "src/entity/sql.rs", "src/new.rs", "src/a.rs"]
        );
        assert_eq!(f.context_tokens, Some(550));
        assert_eq!(f.last_response_at, parse_rfc3339("2026-12-22T10:01:01Z"));
    }

    #[test]
    fn ignores_malformed_unrelated_and_duplicates() {
        let mut r = CopilotReader::new(Some(CWD.into()));
        r.feed_line("{non json");
        r.feed_line(r#"{"type":"assistant.turn_start","timestamp":"2026-12-22T10:00:00Z","data":{}}"#);
        r.feed_line(r#"{"type":"tool.execution_complete","timestamp":"2026-12-22T10:00:01Z","data":{"toolCallId":"x","result":{"content":"view edit bash"}}}"#);
        r.feed_line(r#"{"type":"assistant.message","timestamp":"2026-12-22T10:00:02Z","data":{"toolRequests":[{"toolCallId":"d1","name":"view","arguments":{"path":"C:\\work\\app\\a.rs"}},{"toolCallId":"d1","name":"view","arguments":{"path":"C:\\work\\app\\a.rs"}},{"name":"edit","arguments":{"path":"C:\\work\\app\\a.rs"}}]}}"#);
        r.feed_line(r#"{"type":"tool.execution_start","timestamp":"2026-12-22T10:00:03Z","data":{"toolCallId":"d1","toolName":"edit","arguments":{"path":"C:\\work\\app\\a.rs"}}}"#);
        r.feed_line(r#"{"type":"tool.execution_start","timestamp":"2026-12-22T10:00:04Z","data":{"toolCallId":"d2","toolName":"view","arguments":{"path":"C:\\work\\app\\b.rs","limit":0}}}"#);
        r.feed_line(r#"{"type":"tool.execution_start","timestamp":"2026-12-22T10:00:05Z","data":{"toolCallId":"d3","toolName":"unknown_tool","arguments":{"path":"C:\\work\\app\\c.rs"}}}"#);
        r.feed_line(r#"{"type":"session.usage_record","timestamp":"2026-12-22T10:00:06Z","data":{"usage":{}}}"#);
        let f = r.facts();
        assert_eq!(
            f.reads,
            vec![FileRead { path: "a.rs".into(), lines: LineRange::whole(), before_compaction: false }]
        );
        assert_eq!(f.modified, ["a.rs"]);
        assert_eq!(f.context_tokens, None);
        assert_eq!(f.last_response_at, parse_rfc3339("2026-12-22T10:00:02Z"));
    }

    #[test]
    fn finds_latest_copilot_events_for_cwd() {
        let root = std::env::temp_dir().join(format!("spritzer-session-facts-copilot-find-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let mine = root.join("sess-a");
        let other = root.join("sess-b");
        std::fs::create_dir_all(&mine).unwrap();
        std::fs::create_dir_all(&other).unwrap();
        let start = |cwd: &str| format!(r#"{{"type":"session.start","data":{{"context":{{"cwd":"{}"}}}}}}"#, cwd.replace('\\', "\\\\"));
        std::fs::write(mine.join("events.jsonl"), start(CWD)).unwrap();
        std::fs::write(other.join("events.jsonl"), start(r"C:\altro")).unwrap();
        assert_eq!(find_copilot_events_in(&root, r"c:/work/app/"), Some(mine.join("events.jsonl")));
        assert_eq!(find_copilot_events_in(&root, r"C:\manca"), None);
        let _ = std::fs::remove_dir_all(&root);
    }
}
