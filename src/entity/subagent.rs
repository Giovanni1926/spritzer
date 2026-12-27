//! Subagent di Claude Code (strumento `Task`/`Agent`) e cosa stanno facendo.
//!
//! Puro: riceve righe JSONL del transcript principale (`feed_main`) e dei transcript dei
//! subagent (`feed_sub`, file `agent-<id>.jsonl`) e mantiene l'elenco. La lettura dei file
//! sta in `boundary::system::subagents`.

use super::chat::delegation::DelegateStatus;
use serde_json::Value;
use std::collections::HashMap;
use std::path::PathBuf;

/// Massimo di subagent tenuti per tracker.
const MAX: usize = 20;
/// Dopo quanto un subagent finito esce dall'elenco.
const KEEP_FINISHED_MS: u64 = 30 * 60 * 1000;
const HEAD: usize = 120;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SubStatus {
    Running,
    /// Aspetta una risposta dell'utente (permesso di un delegato, #262).
    Waiting,
    Done,
    Failed,
    /// Interrotto o rifiutato senza errore.
    Stopped,
}

/// Stato della riga in colonna Agenti per un delegato (#262).
pub fn delegate_sub_status(status: DelegateStatus) -> SubStatus {
    match status {
        DelegateStatus::Running => SubStatus::Running,
        DelegateStatus::WaitingPermission => SubStatus::Waiting,
        DelegateStatus::Finished => SubStatus::Done,
        DelegateStatus::Error => SubStatus::Failed,
        DelegateStatus::Interrupted => SubStatus::Stopped,
        DelegateStatus::Rejected => SubStatus::Stopped,
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Subagent {
    pub tool_use_id: String,
    /// Id che dà il nome al file `agent-<id>.jsonl`, noto dal risultato dello strumento.
    pub agent_id: Option<String>,
    /// `subagent_type` (es. `Explore`), vuoto se assente.
    pub kind: String,
    pub description: String,
    /// Primi ~120 caratteri del prompt.
    pub prompt_head: String,
    pub status: SubStatus,
    /// Ultimo strumento usato dal subagent, in forma breve (vedi [`summarize_tool`]).
    pub last_tool: String,
    /// Numero di strumenti usati finora.
    pub tools: u32,
    /// Millisecondi Unix dal `timestamp` della riga.
    pub started: Option<u64>,
    pub ended: Option<u64>,
    /// Nome del file del transcript senza estensione (`agent-<id>`), quando è stato legato.
    pub file_id: Option<String>,
    /// Percorso del transcript del subagent: lo riempie chi legge i file (boundary).
    pub transcript: Option<PathBuf>,
}

impl Subagent {
    /// Nome del file del transcript (`agent-<id>`): dal legame o dall'`agentId` del risultato.
    pub fn file_stem(&self) -> Option<String> {
        self.file_id.clone().or_else(|| self.agent_id.as_ref().map(|a| format!("agent-{a}")))
    }

    /// Durata in millisecondi: fino alla fine o, se gira ancora, fino a `now_ms`.
    pub fn duration_ms(&self, now_ms: u64) -> Option<u64> {
        let s = self.started?;
        Some(self.ended.unwrap_or(now_ms).saturating_sub(s))
    }
}

#[derive(Default)]
struct Orphan {
    first_text: String,
    last_tool: String,
    tools: u32,
}

#[derive(Default)]
pub struct Tracker {
    subs: Vec<Subagent>,
    /// file_id (`agent-xyz`) → tool_use_id.
    links: HashMap<String, String>,
    /// File dei subagent non ancora legati a un `Task`.
    orphans: HashMap<String, Orphan>,
}

impl Tracker {
    /// Elenco ordinato per inizio (ordine di comparsa nel transcript).
    pub fn list(&self) -> &[Subagent] {
        &self.subs
    }

    /// Riga del transcript principale.
    pub fn feed_main(&mut self, line: &str) {
        if !(line.contains("tool_use") || line.contains("tool_result")) {
            return;
        }
        let Ok(v) = serde_json::from_str::<Value>(line) else { return };
        let ts = v["timestamp"].as_str().and_then(parse_ms);
        let Some(items) = v["message"]["content"].as_array() else { return };
        for it in items {
            match it["type"].as_str() {
                Some("tool_use") if matches!(it["name"].as_str(), Some("Task" | "Agent")) => {
                    let Some(id) = it["id"].as_str() else { continue };
                    if self.subs.iter().any(|s| s.tool_use_id == id) {
                        continue;
                    }
                    let inp = &it["input"];
                    let prompt = inp["prompt"].as_str().unwrap_or_default();
                    let mut sub = Subagent {
                        tool_use_id: id.to_string(),
                        agent_id: None,
                        kind: inp["subagent_type"].as_str().unwrap_or_default().to_string(),
                        description: inp["description"].as_str().unwrap_or_default().to_string(),
                        prompt_head: head(prompt),
                        status: SubStatus::Running,
                        last_tool: String::new(),
                        tools: 0,
                        started: ts,
                        ended: None,
                        file_id: None,
                        transcript: None,
                    };
                    // File del subagent già letto prima della riga principale.
                    if let Some(f) = self.orphans.iter().find(|(_, o)| matches_prompt(&o.first_text, &sub.prompt_head)).map(|(f, _)| f.clone()) {
                        let o = self.orphans.remove(&f).unwrap();
                        sub.last_tool = o.last_tool;
                        sub.tools = o.tools;
                        sub.file_id = Some(f.clone());
                        self.links.insert(f, sub.tool_use_id.clone());
                    }
                    self.subs.push(sub);
                }
                Some("tool_result") => {
                    let Some(id) = it["tool_use_id"].as_str() else { continue };
                    let Some(s) = self.subs.iter_mut().find(|s| s.tool_use_id == id) else { continue };
                    if let Some(a) = v["toolUseResult"]["agentId"].as_str() {
                        s.agent_id = Some(a.to_string());
                    }
                    s.status = if it["is_error"].as_bool() == Some(true) { SubStatus::Failed } else { SubStatus::Done };
                    s.ended = ts;
                }
                _ => {}
            }
        }
    }

    /// Riga del transcript di un subagent; `file_id` è il nome del file senza estensione
    /// (`agent-<agentId>`).
    pub fn feed_sub(&mut self, file_id: &str, line: &str) {
        let Ok(v) = serde_json::from_str::<Value>(line) else { return };
        let Some(items) = v["message"]["content"].as_array() else {
            // Primo messaggio utente: il prompt come stringa.
            if v["type"] == "user" && let Some(t) = v["message"]["content"].as_str() {
                self.first_text(file_id, t);
            }
            return;
        };
        if v["type"] == "user" {
            if let Some(t) = items.iter().find_map(|i| (i["type"] == "text").then(|| i["text"].as_str()).flatten()) {
                self.first_text(file_id, t);
            }
            return;
        }
        for it in items {
            if it["type"] == "tool_use" {
                let summary = summarize_tool(it["name"].as_str().unwrap_or_default(), &it["input"]);
                match self.resolve(file_id) {
                    Some(i) => {
                        self.subs[i].last_tool = summary;
                        self.subs[i].tools += 1;
                    }
                    None => {
                        let o = self.orphans.entry(file_id.to_string()).or_default();
                        o.last_tool = summary;
                        o.tools += 1;
                    }
                }
            }
        }
    }

    /// Prima riga utente di un file: serve a legarlo al `Task` per il prompt.
    fn first_text(&mut self, file_id: &str, text: &str) {
        if self.links.contains_key(file_id) || self.resolve(file_id).is_some() {
            return;
        }
        self.orphans.entry(file_id.to_string()).or_default().first_text = text.trim().to_string();
        // Il Task potrebbe essere già noto: legamo subito.
        let found = self.subs.iter().position(|s| s.agent_id.is_none() && !self.links.values().any(|l| *l == s.tool_use_id) && matches_prompt(text, &s.prompt_head));
        if let Some(i) = found {
            let o = self.orphans.remove(file_id).unwrap_or_default();
            self.links.insert(file_id.to_string(), self.subs[i].tool_use_id.clone());
            self.subs[i].file_id = Some(file_id.to_string());
            self.subs[i].tools += o.tools;
            if !o.last_tool.is_empty() {
                self.subs[i].last_tool = o.last_tool;
            }
        }
    }

    /// Indice del subagent legato al file: per agentId, poi per legame già stabilito.
    fn resolve(&mut self, file_id: &str) -> Option<usize> {
        if let Some(id) = file_id.strip_prefix("agent-")
            && let Some(i) = self.subs.iter().position(|s| s.agent_id.as_deref() == Some(id))
        {
            // L'agentId è noto: sposta i dati accumulati prima del legame.
            self.subs[i].file_id = Some(file_id.to_string());
            if self.links.insert(file_id.to_string(), self.subs[i].tool_use_id.clone()).is_none()
                && let Some(o) = self.orphans.remove(file_id)
            {
                self.subs[i].tools += o.tools;
                if !o.last_tool.is_empty() {
                    self.subs[i].last_tool = o.last_tool;
                }
            }
            return Some(i);
        }
        let tid = self.links.get(file_id)?;
        self.subs.iter().position(|s| &s.tool_use_id == tid)
    }

    /// Toglie i finiti da più di 30 minuti e tiene al massimo 20 voci (prima i finiti più
    /// vecchi). `now_ms` = millisecondi Unix correnti.
    pub fn prune(&mut self, now_ms: u64) {
        self.subs.retain(|s| s.status == SubStatus::Running || s.ended.is_none_or(|e| now_ms.saturating_sub(e) <= KEEP_FINISHED_MS));
        while self.subs.len() > MAX {
            let i = self.subs.iter().position(|s| s.status != SubStatus::Running).unwrap_or(0);
            self.subs.remove(i);
        }
        let alive: Vec<&String> = self.subs.iter().map(|s| &s.tool_use_id).collect();
        self.links.retain(|_, t| alive.contains(&&*t));
    }
}

fn head(s: &str) -> String {
    s.trim().chars().take(HEAD).collect()
}

fn matches_prompt(text: &str, prompt_head: &str) -> bool {
    !prompt_head.is_empty() && text.trim().starts_with(prompt_head)
}

/// Descrizione breve di una chiamata a uno strumento.
pub fn summarize_tool(name: &str, input: &Value) -> String {
    let s = |k: &str| input[k].as_str().unwrap_or_default();
    match name {
        "Read" | "Edit" | "Write" | "MultiEdit" | "NotebookEdit" => {
            let p = if s("file_path").is_empty() { s("notebook_path") } else { s("file_path") };
            let base = p.rsplit(['\\', '/']).next().unwrap_or(p);
            if base.is_empty() { name.to_string() } else { format!("{name} {base}") }
        }
        "Bash" => format!("Bash {}", s("command").trim().chars().take(40).collect::<String>()),
        "Grep" | "Glob" if !s("pattern").is_empty() => format!("{name} {}", s("pattern")),
        _ => name.to_string(),
    }
}

/// `2026-12-11T10:20:30.123Z` (anche `+01:00`) → millisecondi Unix.
pub fn parse_ms(s: &str) -> Option<u64> {
    let num = |r: std::ops::Range<usize>| s.get(r)?.parse::<i64>().ok();
    if s.len() < 19 {
        return None;
    }
    let (y, mo, d, h, mi, se) = (num(0..4)?, num(5..7)?, num(8..10)?, num(11..13)?, num(14..16)?, num(17..19)?);
    let y2 = if mo <= 2 { y - 1 } else { y };
    let era = y2.div_euclid(400);
    let yoe = y2 - era * 400;
    let doy = (153 * (if mo > 2 { mo - 3 } else { mo + 9 }) + 2) / 5 + d - 1;
    let days = era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468;
    let mut t = days * 86_400 + h * 3600 + mi * 60 + se;
    let tail = &s[19..];
    let (frac, tz) = match tail.strip_prefix('.') {
        Some(r) => {
            let n = r.find(|c: char| !c.is_ascii_digit()).unwrap_or(r.len());
            (&r[..n], &r[n..])
        }
        None => ("", tail),
    };
    if let Some(sign) = tz.chars().next().filter(|c| *c == '+' || *c == '-') {
        let off = tz.get(1..3)?.parse::<i64>().ok()? * 3600 + tz.get(4..6).and_then(|m| m.parse::<i64>().ok()).unwrap_or(0) * 60;
        t -= if sign == '+' { off } else { -off };
    }
    let ms: u64 = format!("{frac:0<3}").get(..3)?.parse().ok()?;
    u64::try_from(t).ok().map(|t| t * 1000 + ms)
}

#[cfg(test)]
mod tests {
    use super::*;

    const TASK: &str = r#"{"type":"assistant","timestamp":"2026-12-11T10:00:00.500Z","message":{"content":[{"type":"text","text":"ok"},{"type":"tool_use","id":"tu1","name":"Task","input":{"description":"Cerca bug","subagent_type":"Explore","prompt":"Trova il bug nel parser"}}]}}"#;

    #[test]
    fn task_creates_running() {
        let mut t = Tracker::default();
        t.feed_main(TASK);
        let s = &t.list()[0];
        assert_eq!((s.status, s.kind.as_str(), s.description.as_str()), (SubStatus::Running, "Explore", "Cerca bug"));
        assert_eq!(s.prompt_head, "Trova il bug nel parser");
        assert_eq!(s.started, parse_ms("2026-12-11T10:00:00.500Z"));
        t.feed_main(TASK); // duplicato ignorato
        assert_eq!(t.list().len(), 1);
    }

    #[test]
    fn result_sets_done_failed_and_agent_id() {
        let mut t = Tracker::default();
        t.feed_main(TASK);
        t.feed_main(&TASK.replace("tu1", "tu2"));
        t.feed_main(r#"{"type":"user","timestamp":"2026-12-11T10:01:00Z","toolUseResult":{"agentId":"abc123"},"message":{"content":[{"type":"tool_result","tool_use_id":"tu1","content":"x"}]}}"#);
        t.feed_main(r#"{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"tu2","is_error":true,"content":"x"}]}}"#);
        assert_eq!(t.list()[0].status, SubStatus::Done);
        assert_eq!(t.list()[0].agent_id.as_deref(), Some("abc123"));
        assert_eq!(t.list()[0].ended, Some(parse_ms("2026-12-11T10:01:00.000Z").unwrap()));
        assert_eq!(t.list()[1].status, SubStatus::Failed);
    }

    #[test]
    fn sub_tool_use_summaries() {
        let mut t = Tracker::default();
        t.feed_main(TASK);
        t.feed_sub("agent-zz", r#"{"type":"user","message":{"content":"Trova il bug nel parser e riferisci"}}"#);
        t.feed_sub("agent-zz", r#"{"type":"assistant","message":{"content":[{"type":"tool_use","name":"Read","input":{"file_path":"C:\\a\\b\\main.rs"}}]}}"#);
        assert_eq!((t.list()[0].last_tool.as_str(), t.list()[0].tools), ("Read main.rs", 1));
        t.feed_sub("agent-zz", r#"{"type":"assistant","message":{"content":[{"type":"tool_use","name":"Grep","input":{"pattern":"foo.*"}},{"type":"tool_use","name":"WebFetch","input":{}}]}}"#);
        assert_eq!((t.list()[0].last_tool.as_str(), t.list()[0].tools), ("WebFetch", 3));
        let long = "x".repeat(80);
        assert_eq!(summarize_tool("Bash", &serde_json::json!({"command": long})), format!("Bash {}", "x".repeat(40)));
        assert_eq!(summarize_tool("Glob", &serde_json::json!({"pattern": "*.rs"})), "Glob *.rs");
    }

    #[test]
    fn links_by_agent_id() {
        let mut t = Tracker::default();
        t.feed_main(TASK);
        t.feed_main(&TASK.replace("tu1", "tu2").replace("Trova il bug nel parser", "Altro compito"));
        t.feed_main(r#"{"type":"user","toolUseResult":{"agentId":"q9"},"message":{"content":[{"type":"tool_result","tool_use_id":"tu2","content":"x"}]}}"#);
        t.feed_sub("agent-q9", r#"{"type":"assistant","message":{"content":[{"type":"tool_use","name":"Edit","input":{"file_path":"/x/y/lib.rs"}}]}}"#);
        assert_eq!(t.list()[1].last_tool, "Edit lib.rs");
        assert_eq!(t.list()[0].tools, 0);
    }

    #[test]
    fn sub_read_before_task_is_linked_later() {
        let mut t = Tracker::default();
        t.feed_sub("agent-k", r#"{"type":"user","message":{"content":[{"type":"text","text":"Trova il bug nel parser"}]}}"#);
        t.feed_sub("agent-k", r#"{"type":"assistant","message":{"content":[{"type":"tool_use","name":"Read","input":{"file_path":"a.rs"}}]}}"#);
        t.feed_main(TASK);
        assert_eq!((t.list()[0].last_tool.as_str(), t.list()[0].tools), ("Read a.rs", 1));
        assert_eq!(t.list()[0].file_stem().as_deref(), Some("agent-k"));
    }

    #[test]
    fn file_stem_and_duration() {
        let mut t = Tracker::default();
        t.feed_main(TASK);
        let s = t.list()[0].clone();
        assert_eq!(s.file_stem(), None);
        let start = s.started.unwrap();
        assert_eq!(s.duration_ms(start + 5000), Some(5000));
        t.feed_main(r#"{"type":"user","timestamp":"2026-12-11T10:00:10.500Z","toolUseResult":{"agentId":"a1"},"message":{"content":[{"type":"tool_result","tool_use_id":"tu1","content":"x"}]}}"#);
        let s = &t.list()[0];
        assert_eq!(s.file_stem().as_deref(), Some("agent-a1"));
        assert_eq!(s.duration_ms(start + 99_000), Some(10_000));
    }

    #[test]
    fn prune_drops_old_finished_and_caps() {
        let mut t = Tracker::default();
        t.feed_main(TASK);
        t.feed_main(r#"{"type":"user","timestamp":"2026-12-11T10:01:00Z","message":{"content":[{"type":"tool_result","tool_use_id":"tu1","content":"x"}]}}"#);
        let end = t.list()[0].ended.unwrap();
        t.prune(end + 29 * 60_000);
        assert_eq!(t.list().len(), 1);
        t.prune(end + 31 * 60_000);
        assert!(t.list().is_empty());
        for i in 0..25 {
            t.feed_main(&TASK.replace("tu1", &format!("t{i}")));
        }
        t.prune(0);
        assert_eq!(t.list().len(), 20);
        assert_eq!(t.list()[0].tool_use_id, "t5");
    }

    #[test]
    fn parses_ms() {
        assert_eq!(parse_ms("1970-01-01T00:00:01.250Z"), Some(1250));
        assert_eq!(parse_ms("1970-01-01T01:00:00+01:00"), Some(0));
    }

    #[test]
    fn riga_del_delegato_in_colonna_agenti_per_stato() {
        use crate::entity::chat::delegation::DelegateStatus;
        assert_eq!(delegate_sub_status(DelegateStatus::Running), SubStatus::Running);
        assert_eq!(delegate_sub_status(DelegateStatus::WaitingPermission), SubStatus::Waiting);
        assert_eq!(delegate_sub_status(DelegateStatus::Finished), SubStatus::Done);
        assert_eq!(delegate_sub_status(DelegateStatus::Error), SubStatus::Failed);
        assert_eq!(delegate_sub_status(DelegateStatus::Interrupted), SubStatus::Stopped);
        assert_eq!(delegate_sub_status(DelegateStatus::Rejected), SubStatus::Stopped);
        assert_ne!(SubStatus::Waiting, SubStatus::Done, "il permesso non è un lavoro finito");
    }
}
