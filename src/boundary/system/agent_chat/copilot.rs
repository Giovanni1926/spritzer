//! GitHub Copilot CLI come agente ACP (`copilot --acp --stdio`), provato con la
//! [`Profile::min_version`]. Il supporto ACP di Copilot è in anteprima pubblica.
//!
//! I modelli e i livelli di ragionamento si mostrano solo se Copilot li dichiara in `configOptions`
//! (categorie `model` e `thought_level`): alcune versioni/account con un solo modello non li
//! espongono, e in quel caso restano nascosti. Le modalità offerte sono «Agent» (chiede i permessi
//! in modalità Manual) e «Plan»; «Autopilot» di Copilot non si usa perché accende l'accesso
//! completo. «Accetta le modifiche» resta in «Agent» e accetta Spritzer le modifiche dentro la
//! cartella, come con opencode.
//!
//! I comandi interattivi che non passano da ACP (`/diff`, `/resume`, `/login`…) non vengono
//! dichiarati: chi li scrive a mano nel campo riceve «Apri nel terminale». Per il processo della
//! conversazione si tolgono le variabili che accendono l'accesso completo (`COPILOT_ALLOW_ALL`) e
//! quelle che cambiano come Copilot tratta i permessi (`COPILOT_ASSISTED_APPROVAL`).

use super::acp::{Profile, Special};
use crate::entity::chat::{ChatError, Engine, PermissionMode};
use std::path::PathBuf;

/// Modalità «Agent» di Copilot: chiede i permessi in modalità Manual.
const AGENT: &str = "https://agentclientprotocol.com/protocol/session-modes#agent";
/// Modalità «Plan» di Copilot.
const PLAN: &str = "https://agentclientprotocol.com/protocol/session-modes#plan";

/// Comandi di Copilot che esistono solo nel terminale (menu interattivo, picker, configurazione):
/// non passano da ACP e chi li scrive nella chat va mandato nel terminale. Quelli che Copilot
/// dichiara in `available_commands_update` restano normali comandi (vedi [`super::claude::add_terminal`]).
const TERMINAL_ONLY: [&str; 49] = [
    "agent",
    "ahp",
    "app",
    "ask",
    "changelog",
    "clear",
    "collect-debug-logs",
    "computer",
    "config",
    "copy",
    "delegate",
    "diagnose",
    "diff",
    "environments",
    "exit",
    "experimental",
    "feedback",
    "footer",
    "fork",
    "help",
    "ide",
    "instructions",
    "keep-alive",
    "limits",
    "login",
    "logout",
    "lsp",
    "move",
    "new",
    "pr",
    "quit",
    "refine",
    "restart",
    "resume",
    "rewind",
    "search",
    "settings",
    "statusline",
    "subagents",
    "tasks",
    "terminal-setup",
    "theme",
    "undo",
    "update",
    "user",
    "version",
    "vim",
    "voice",
    "worktree",
];

pub static PROFILE: Profile = Profile {
    engine: Engine::Copilot,
    program: "copilot",
    args: &["--acp", "--stdio"],
    refused_args: &[
        "--allow-all",
        "--allow-all-paths",
        "--allow-all-tools",
        "--allow-all-urls",
        "--allow-tool",
        "--allow-url",
        "--assisted-approval",
        "--autopilot",
        "--yolo",
    ],
    min_version: (1, 0, 129),
    untrusted: "Conferma di fidarti di questa cartella prima di avviare GitHub Copilot: può eseguire gli hook e i server MCP del progetto",
    too_old: "GitHub Copilot CLI è troppo vecchio per le conversazioni: aggiornalo con «copilot update»",
    sign_in: "Accesso a GitHub Copilot mancante o scaduto: aprilo nel terminale e usa «copilot login»",
    env,
    // «Accetta le modifiche» resta in «Agent» e le modifiche le accetta Spritzer; «Autopilot» no:
    // accende l'accesso completo.
    modes: &[(PermissionMode::Ask, AGENT), (PermissionMode::Plan, PLAN)],
    any_mode: false,
    edits_ask: true,
    protected: &[],
    provider_in_name: false,
    tools: &[("task", Special::Task), ("ask_user", Special::Hidden), ("skill", Special::Harmless)],
    terminal_commands: &TERMINAL_ONLY,
    mcp_switch: false,
    child_meta: "",
    retry_meta: "",
};

fn env() -> Result<Vec<(String, Option<String>)>, ChatError> {
    // `COPILOT_ALLOW_ALL` salta ogni domanda sui permessi; l'approvazione assistita decide da sé.
    Ok(vec![
        ("COPILOT_ALLOW_ALL".to_string(), None),
        ("COPILOT_ASSISTED_APPROVAL".to_string(), None),
    ])
}

/// Analista di SmallMonk (#273): senza server MCP (integrati e dell'utente), plugin,
/// istruzioni personali né strumenti. Copilot non ha un'opzione per escludere gli hook personali.
pub(super) fn isolate(args: &mut Vec<String>, env: &mut Vec<(String, Option<String>)>) {
    args.extend(isolation_args(&user_mcp_config()));
    env.push(("COPILOT_PLUGIN_DIR_ONLY".to_string(), Some("true".to_string())));
}

/// `mcp-config.json` dell'utente (`COPILOT_HOME` o `~/.copilot`); vuoto se non c'è.
fn user_mcp_config() -> String {
    let home = std::env::var_os("COPILOT_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("USERPROFILE").map(|h| PathBuf::from(h).join(".copilot")));
    home.and_then(|h| std::fs::read_to_string(h.join("mcp-config.json")).ok()).unwrap_or_default()
}

/// Opzioni dell'analista, con un `--disable-mcp-server` per ogni server scritto in `config`.
fn isolation_args(config: &str) -> Vec<String> {
    let mut args: Vec<String> =
        ["--disable-builtin-mcps", "--no-custom-instructions", "--available-tools="].map(String::from).to_vec();
    let config: serde_json::Value = serde_json::from_str(config).unwrap_or_default();
    if let Some(servers) = config["mcpServers"].as_object() {
        for name in servers.keys() {
            args.extend(["--disable-mcp-server".to_string(), name.clone()]);
        }
    }
    args
}

#[cfg(test)]
#[path = "copilot_tests.rs"]
mod tests;
