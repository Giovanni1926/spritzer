//! Modello dei controlli dello stato delle integrazioni con gli agenti (Claude Code, Codex).
//!
//! Puro e indipendente dalla piattaforma: l'adattatore `src/boundary/system/integrations.rs`
//! osserva file e processi, riempie i [`Facts`] di ogni agente e chiama [`evaluate`]; qui stanno
//! le regole della checklist e i parser dei file di configurazione (`~/.claude.json`,
//! `~/.codex/config.toml`, output di `--version`).
//!
//! Controlli:
//! - comando dell'agente trovato (con la versione se `--version` risponde);
//! - `spritzer` nel PATH (serve ai collegamenti con hook, statusLine e server MCP);
//! - Claude Code: statusLine e hook di spritzer in `~/.claude/settings.json`;
//! - server MCP del browser per l'agente (facoltativo).

use serde_json::Value;

/// Strumenti che fanno una domanda all'utente (scelte, approvazione del piano).
pub const QUESTION_TOOLS: &str = "AskUserQuestion|ExitPlanMode";
/// Strumenti ascoltati in `PreToolUse`: domande e shell (avviso sulle build).
pub const PRETOOLUSE_TOOLS: &str = "AskUserQuestion|ExitPlanMode|Bash|PowerShell";
/// Eventi hook di Claude Code collegati dal bridge `spritzer hook` e loro `matcher`
/// (`None` = evento senza matcher, tutti gli strumenti).
pub const HOOK_EVENTS: [(&str, Option<&str>); 7] = [
    ("PermissionRequest", None),
    ("Notification", None),
    ("PreToolUse", Some(PRETOOLUSE_TOOLS)),
    ("PostToolUse", Some(QUESTION_TOOLS)),
    ("UserPromptSubmit", None),
    ("Stop", None),
    ("SessionEnd", None),
];

/// Vero se fra i gruppi `hooks` di un evento in `settings.json` c'è il bridge atteso: un hook
/// il cui comando è riconosciuto da `is_bridge` e il `matcher` comprende tutti gli strumenti attesi
/// (`None` = gruppo senza matcher). Uno strumento in più, dei collegamenti di versioni precedenti,
/// non conta.
pub fn hook_group_matches(groups: &Value, matcher: Option<&str>, is_bridge: &dyn Fn(&str) -> bool) -> bool {
    let Some(gs) = groups.as_array() else { return false };
    gs.iter().any(|g| {
        let matcher_ok = match matcher {
            Some(m) => g.get("matcher").and_then(Value::as_str).is_some_and(|have| m.split('|').all(|t| have.split('|').any(|h| h == t))),
            None => g.get("matcher").is_none_or(Value::is_null),
        };
        matcher_ok
            && g["hooks"]
                .as_array()
                .is_some_and(|hs| hs.iter().any(|h| h["command"].as_str().is_some_and(is_bridge)))
    })
}

/// Agente i cui collegamenti con spritzer vengono controllati.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Agent {
    Claude,
    Codex,
}

impl Agent {
    pub const ALL: [Agent; 2] = [Agent::Claude, Agent::Codex];

    /// Nome breve e stabile dell'agente (chiavi e identificativi).
    pub fn id(self) -> &'static str {
        match self {
            Agent::Claude => "claude",
            Agent::Codex => "codex",
        }
    }

    /// Nome mostrato nell'interfaccia.
    pub fn label(self) -> &'static str {
        match self {
            Agent::Claude => "Claude Code",
            Agent::Codex => "Codex",
        }
    }
}

/// Cosa controlla una riga della checklist.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum What {
    /// Comando dell'agente trovato (PATH o cartelle note).
    Command,
    /// `spritzer` (spritzer.exe) nel PATH.
    SpritzerPath,
    /// Bridge statusLine presente in `~/.claude/settings.json`.
    StatusLine,
    /// Hook di spritzer presenti in `~/.claude/settings.json`.
    Hooks,
    /// Server MCP "spritzer" configurato per l'agente.
    Mcp,
}

/// Esito di un controllo: ✓ (`Ok`), ✗ (`Missing`) o – (`Optional`, facoltativo assente).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Ok,
    Missing,
    Optional,
}

/// Riparazione disponibile per una riga che non è a posto.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Fix {
    /// Collega o scollega la statusLine di Claude Code (`statusline::toggle`).
    StatusLine,
    /// Collega o scollega gli hook di Claude Code (`hook::toggle`).
    Hook,
    /// Registra il server MCP "spritzer" per l'agente (`agent` dice quale).
    Mcp,
}

/// Una riga della checklist delle integrazioni.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Check {
    pub agent: Agent,
    pub what: What,
    pub state: State,
    pub fix: Option<Fix>,
    /// Dettaglio mostrato accanto alla riga: versione del comando, comando configurato.
    pub detail: String,
}

/// Esito del controllo del comando di un agente.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CommandStatus {
    /// Comando non trovato; `configured` è il comando configurato in `config.toml`.
    Missing { configured: String },
    /// Comando trovato; `version` è la versione de `--version`, se ha risposto entro il timeout.
    Found { version: Option<String> },
}

/// Fatti osservati dall'esterno per un agente (file e PATH).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Facts {
    pub command: CommandStatus,
    pub spritzer_in_path: bool,
    /// Solo Claude Code: statusLine di spritzer in `settings.json`.
    pub statusline: bool,
    /// Solo Claude Code: hook di spritzer in `settings.json`.
    pub hooks: bool,
    /// Server MCP "spritzer" configurato per l'agente.
    pub mcp: bool,
}

/// Valuta la checklist di un agente.
///
/// Se il comando non è trovato si mostra una sola riga (comando mancante con il comando
/// configurato), come previsto per un agente non installato. Altrimenti: comando, `spritzer` nel
/// PATH, per Claude Code statusLine e hook, poi il server MCP (facoltativo: assente = `Optional`).
pub fn evaluate(agent: Agent, facts: &Facts) -> Vec<Check> {
    let mut out = Vec::new();
    match &facts.command {
        CommandStatus::Missing { configured } => {
            out.push(Check {
                agent,
                what: What::Command,
                state: State::Missing,
                fix: None,
                detail: configured.trim().to_string(),
            });
            return out;
        }
        CommandStatus::Found { version } => {
            out.push(Check {
                agent,
                what: What::Command,
                state: State::Ok,
                fix: None,
                detail: version.clone().unwrap_or_default(),
            });
        }
    }
    let ok_missing = |ok: bool| if ok { State::Ok } else { State::Missing };
    out.push(Check {
        agent,
        what: What::SpritzerPath,
        state: ok_missing(facts.spritzer_in_path),
        fix: None,
        detail: String::new(),
    });
    if agent == Agent::Claude {
        out.push(Check {
            agent,
            what: What::StatusLine,
            state: ok_missing(facts.statusline),
            fix: Some(Fix::StatusLine),
            detail: String::new(),
        });
        out.push(Check {
            agent,
            what: What::Hooks,
            state: ok_missing(facts.hooks),
            fix: Some(Fix::Hook),
            detail: String::new(),
        });
    }
    out.push(Check {
        agent,
        what: What::Mcp,
        state: if facts.mcp { State::Ok } else { State::Optional },
        fix: Some(Fix::Mcp),
        detail: String::new(),
    });
    out
}

/// Vero se la checklist di `agent` ha almeno una riga ✗ (`Missing`): l'integrazione non è tutta
/// a posto. Le righe facoltative (–) non contano.
pub fn has_missing(checks: &[Check], agent: Agent) -> bool {
    checks.iter().any(|c| c.agent == agent && c.state == State::Missing)
}

/// Versione semver-like dall'output di `--version` (prima riga: `2.1.341 (Claude Code)` o
/// `codex-cli 0.44.0`). `None` se non c'è un numero di versione riconoscibile.
pub fn version_from_output(text: &str) -> Option<String> {
    for raw in text.split_whitespace() {
        let t = raw.trim_matches(|c: char| matches!(c, '(' | ')' | ',' | ';' | ':'));
        let t = match t.strip_prefix('v').or_else(|| t.strip_prefix('V')) {
            Some(rest) if rest.starts_with(|c: char| c.is_ascii_digit()) => rest,
            _ => t,
        };
        if t.starts_with(|c: char| c.is_ascii_digit())
            && t.contains('.')
            && t.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '+'))
        {
            return Some(t.to_string());
        }
    }
    None
}

/// Server MCP "spritzer" registrato per l'utente in `~/.claude.json` (`mcpServers.spritzer`).
pub fn claude_mcp_configured(text: &str) -> bool {
    serde_json::from_str::<Value>(text)
        .ok()
        .and_then(|v| v.get("mcpServers").and_then(|m| m.get("spritzer")).map(|s| !s.is_null()))
        .unwrap_or(false)
}

/// Server MCP "spritzer" registrato in `~/.codex/config.toml` (`[mcp_servers.spritzer]`).
pub fn codex_mcp_configured(text: &str) -> bool {
    toml::from_str::<toml::Value>(text)
        .ok()
        .and_then(|v| v.get("mcp_servers").and_then(|m| m.as_table()).and_then(|t| t.get("spritzer")).cloned())
        .is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(version: &str) -> CommandStatus {
        CommandStatus::Found { version: Some(version.into()) }
    }

    fn claude_facts() -> Facts {
        Facts { command: found("2.1.341"), spritzer_in_path: true, statusline: true, hooks: true, mcp: true }
    }

    fn codex_facts() -> Facts {
        Facts { command: found("0.44.0"), spritzer_in_path: true, statusline: false, hooks: false, mcp: true }
    }

    #[test]
    fn claude_all_ok() {
        let v = evaluate(Agent::Claude, &claude_facts());
        let whats: Vec<What> = v.iter().map(|c| c.what).collect();
        assert_eq!(whats, [What::Command, What::SpritzerPath, What::StatusLine, What::Hooks, What::Mcp]);
        assert!(v.iter().all(|c| c.state == State::Ok && c.agent == Agent::Claude));
        assert_eq!(v[0].detail, "2.1.341");
        assert_eq!(v[0].fix, None);
        assert_eq!(v[1].fix, None);
        assert_eq!(v[2].fix, Some(Fix::StatusLine));
        assert_eq!(v[3].fix, Some(Fix::Hook));
        assert_eq!(v[4].fix, Some(Fix::Mcp));
    }

    #[test]
    fn claude_missing_links_and_optional_mcp() {
        let f = Facts { command: CommandStatus::Found { version: None }, spritzer_in_path: false, statusline: false, hooks: false, mcp: false };
        let v = evaluate(Agent::Claude, &f);
        assert_eq!(v.len(), 5);
        assert_eq!(v[0].state, State::Ok);
        assert_eq!(v[0].detail, "");
        assert_eq!(v[1].state, State::Missing);
        assert_eq!(v[1].fix, None);
        assert_eq!(v[2].state, State::Missing);
        assert_eq!(v[2].fix, Some(Fix::StatusLine));
        assert_eq!(v[3].state, State::Missing);
        assert_eq!(v[3].fix, Some(Fix::Hook));
        assert_eq!(v[4].state, State::Optional);
        assert_eq!(v[4].fix, Some(Fix::Mcp));
    }

    #[test]
    fn missing_command_shows_only_one_row_with_configured_command() {
        let f = Facts {
            command: CommandStatus::Missing { configured: "  claude --continue ".into() },
            spritzer_in_path: true,
            statusline: true,
            hooks: true,
            mcp: true,
        };
        let v = evaluate(Agent::Claude, &f);
        assert_eq!(v.len(), 1);
        assert_eq!(v[0], Check { agent: Agent::Claude, what: What::Command, state: State::Missing, fix: None, detail: "claude --continue".into() });
        let f = Facts { command: CommandStatus::Missing { configured: "codex".into() }, ..f };
        let v = evaluate(Agent::Codex, &f);
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].agent, Agent::Codex);
        assert_eq!(v[0].detail, "codex");
    }

    #[test]
    fn codex_has_command_path_and_optional_mcp_only() {
        let v = evaluate(Agent::Codex, &codex_facts());
        let whats: Vec<What> = v.iter().map(|c| c.what).collect();
        assert_eq!(whats, [What::Command, What::SpritzerPath, What::Mcp]);
        assert!(v.iter().all(|c| c.agent == Agent::Codex));
        assert_eq!(v[0].state, State::Ok);
        assert_eq!(v[0].detail, "0.44.0");
        assert_eq!(v[1].state, State::Ok);
        assert_eq!(v[2].state, State::Ok);
        assert_eq!(v[2].fix, Some(Fix::Mcp));
        // Per Codex statusline e hook non contano.
        let f = Facts { statusline: true, hooks: true, ..codex_facts() };
        assert_eq!(evaluate(Agent::Codex, &f), v);
        let f = Facts { spritzer_in_path: false, mcp: false, ..codex_facts() };
        let v = evaluate(Agent::Codex, &f);
        assert_eq!(v[1].state, State::Missing);
        assert_eq!(v[2].state, State::Optional);
    }

    #[test]
    fn agent_ids_and_labels_are_stable() {
        assert_eq!(Agent::ALL, [Agent::Claude, Agent::Codex]);
        assert_eq!(Agent::Claude.id(), "claude");
        assert_eq!(Agent::Codex.id(), "codex");
        assert_eq!(Agent::Claude.label(), "Claude Code");
        assert_eq!(Agent::Codex.label(), "Codex");
    }

    #[test]
    fn parses_version_output() {
        assert_eq!(version_from_output("2.1.341 (Claude Code)\n").as_deref(), Some("2.1.341"));
        assert_eq!(version_from_output("codex-cli 0.44.0").as_deref(), Some("0.44.0"));
        assert_eq!(version_from_output("v1.2.3").as_deref(), Some("1.2.3"));
        assert_eq!(version_from_output("versione 2.0.14-beta.1, pronta").as_deref(), Some("2.0.14-beta.1"));
        assert_eq!(version_from_output("(2.1.341)").as_deref(), Some("2.1.341"));
        assert_eq!(version_from_output("1.2").as_deref(), Some("1.2"));
        assert_eq!(version_from_output("0.1.2+meta").as_deref(), Some("0.1.2+meta"));
        assert_eq!(version_from_output(""), None);
        assert_eq!(version_from_output("nessuna versione\n2"), None);
        assert_eq!(version_from_output("build 1234"), None);
    }

    #[test]
    fn claude_mcp_detection() {
        assert!(claude_mcp_configured(r#"{"mcpServers":{"spritzer":{"command":"spritzer","args":["mcp"]}}}"#));
        assert!(claude_mcp_configured(r#"{"projects":{},"mcpServers":{"spritzer":{}}}"#));
        assert!(!claude_mcp_configured(r#"{"mcpServers":{}}"#));
        assert!(!claude_mcp_configured(r#"{"mcpServers":{"altro":{}}}"#));
        assert!(!claude_mcp_configured(r#"{"mcpServers":{"spritzer":null}}"#));
        assert!(!claude_mcp_configured("{}"));
        assert!(!claude_mcp_configured(""));
        assert!(!claude_mcp_configured("{non json"));
        assert!(!claude_mcp_configured("[]"));
    }

    #[test]
    fn codex_mcp_detection() {
        assert!(codex_mcp_configured("[mcp_servers.spritzer]\ncommand = \"spritzer\"\nargs = [\"mcp\"]\n"));
        assert!(codex_mcp_configured("[mcp_servers]\nspritzer = { command = \"spritzer\", args = [\"mcp\"] }\n"));
        assert!(!codex_mcp_configured("[mcp_servers.altro]\ncommand = \"x\"\n"));
        assert!(!codex_mcp_configured("model = \"x\"\n"));
        assert!(!codex_mcp_configured(""));
        assert!(!codex_mcp_configured("[mcp_servers.spritzer\nnon toml"));
    }

    #[test]
    fn has_missing_ignores_optional_and_other_agents() {
        let all_ok = evaluate(Agent::Claude, &claude_facts());
        assert!(!has_missing(&all_ok, Agent::Claude));
        let mut f = claude_facts();
        f.mcp = false; // facoltativo: non conta
        assert!(!has_missing(&evaluate(Agent::Claude, &f), Agent::Claude));
        f.hooks = false;
        let checks = evaluate(Agent::Claude, &f);
        assert!(has_missing(&checks, Agent::Claude));
        assert!(!has_missing(&checks, Agent::Codex));
        assert!(!has_missing(&[], Agent::Claude));
    }

    #[test]
    fn hook_events_cover_questions_and_shell() {
        let matcher = |event: &str| HOOK_EVENTS.iter().find(|(e, _)| *e == event).and_then(|(_, m)| *m);
        let pre = matcher("PreToolUse").unwrap();
        for tool in ["AskUserQuestion", "ExitPlanMode", "Bash", "PowerShell"] {
            assert!(pre.split('|').any(|t| t == tool), "PreToolUse senza {tool}: {pre}");
        }
        assert_eq!(matcher("PostToolUse"), Some(QUESTION_TOOLS));
        for event in ["PermissionRequest", "Notification", "UserPromptSubmit", "Stop", "SessionEnd"] {
            assert_eq!(matcher(event), None, "{event}");
        }
        assert!(HOOK_EVENTS.iter().any(|(e, _)| *e == "PreToolUse"));
        assert!(HOOK_EVENTS.iter().any(|(e, _)| *e == "Stop"));
    }

    #[test]
    fn hook_group_matches_checks_matcher_and_bridge() {
        let bridge = |c: &str| c.contains("spritzer") && c.ends_with("hook");
        let groups = serde_json::json!([
            { "matcher": "Read", "hooks": [{ "type": "command", "command": "C:/spritzer.exe hook" }] },
            { "matcher": QUESTION_TOOLS, "hooks": [{ "type": "command", "command": "~/.claude/other.sh" }] }
        ]);
        assert!(!hook_group_matches(&groups, Some(QUESTION_TOOLS), &bridge));
        let groups = serde_json::json!([
            { "matcher": "Read", "hooks": [{ "type": "command", "command": "C:/spritzer.exe hook" }] },
            { "matcher": QUESTION_TOOLS, "hooks": [{ "type": "command", "command": "C:/spritzer.exe hook" }] }
        ]);
        assert!(hook_group_matches(&groups, Some(QUESTION_TOOLS), &bridge));
        assert!(!hook_group_matches(&groups, Some(PRETOOLUSE_TOOLS), &bridge));
        let wider = serde_json::json!([
            { "matcher": format!("Edit|{PRETOOLUSE_TOOLS}|Write"), "hooks": [{ "type": "command", "command": "C:/spritzer.exe hook" }] }
        ]);
        assert!(hook_group_matches(&wider, Some(PRETOOLUSE_TOOLS), &bridge), "strumenti in più");
        assert!(!hook_group_matches(&groups, None, &bridge));
        let no_matcher = serde_json::json!([
            { "hooks": [{ "type": "command", "command": "C:/spritzer.exe hook" }] }
        ]);
        assert!(hook_group_matches(&no_matcher, None, &bridge));
        assert!(!hook_group_matches(&no_matcher, Some(QUESTION_TOOLS), &bridge));
        let with_null = serde_json::json!([
            { "matcher": null, "hooks": [{ "type": "command", "command": "C:/spritzer.exe hook" }] }
        ]);
        assert!(hook_group_matches(&with_null, None, &bridge));
        assert!(!hook_group_matches(&serde_json::json!({}), Some(QUESTION_TOOLS), &bridge));
        assert!(!hook_group_matches(&serde_json::json!([]), None, &bridge));
    }
}
