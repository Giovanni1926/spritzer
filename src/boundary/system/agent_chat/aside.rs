//! `/btw`, `/mcp` e `/skills`: comandi che un motore esegue fuori dai turni, anche mentre l'agente
//! lavora ([`ChatCommand::Aside`](crate::entity::chat::ChatCommand::Aside)). Qui c'è ciò che è
//! uguale per tutti: come si leggono, come si dichiarano nel menu, come compare la risposta. Il
//! resto sta in `claude_aside.rs`, `codex_aside.rs` e `acp_aside.rs`.

use super::Io;
use crate::entity::chat::commands::asides;
use crate::entity::chat::{ChatEvent, Engine, SlashCommand};
use crate::entity::i18n::{fill, tr};
use std::sync::atomic::{AtomicU64, Ordering};

/// Lunghezza massima della descrizione di una skill nell'elenco.
const SHORT: usize = 90;

/// Cosa chiede la riga scritta dall'utente.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Order<'a> {
    Side(&'a str),
    Mcp,
    McpSet(&'a str, bool),
    McpReconnect(&'a str),
    /// `/mcp` scritto male.
    McpUsage,
    Skills,
    SkillSet(&'a str, bool),
    SkillsUsage,
    Nothing,
}

/// Legge la riga, barra compresa. `enable` e `disable` sono i nomi di Claude Code nel terminale.
pub(super) fn order(line: &str) -> Order<'_> {
    let line = line.trim().trim_start_matches('/');
    let split = |s: &'_ str| -> (usize, usize) {
        let end = s.find(char::is_whitespace).unwrap_or(s.len());
        (end, s.len() - s[end..].trim_start().len())
    };
    let (end, next) = split(line);
    let (word, rest) = (&line[..end], &line[next..]);
    let (end, next) = split(rest);
    let (verb, name) = (&rest[..end], &rest[next..]);
    let set = match verb {
        "on" | "enable" => Some(true),
        "off" | "disable" => Some(false),
        _ => None,
    };
    match (word, verb, set) {
        ("btw", ..) if !rest.is_empty() => Order::Side(rest),
        ("mcp", "", _) => Order::Mcp,
        ("mcp", _, Some(on)) if !name.is_empty() => Order::McpSet(name, on),
        ("mcp", "reconnect", _) if !name.is_empty() => Order::McpReconnect(name),
        ("mcp", ..) => Order::McpUsage,
        ("skills", "", _) => Order::Skills,
        ("skills", _, Some(on)) if !name.is_empty() => Order::SkillSet(name, on),
        ("skills", ..) => Order::SkillsUsage,
        _ => Order::Nothing,
    }
}

/// Mette nel menu i comandi che `engine` sa eseguire, al posto di quelli dell'agente con lo stesso
/// nome. Una skill dell'utente vince; gli agenti ACP non dicono quali sono skill, quindi lì vince
/// tutto ciò che dichiarano.
pub(super) fn declare(commands: &mut Vec<SlashCommand>, engine: Engine) {
    let acp = !matches!(engine, Engine::Claude | Engine::Codex);
    for name in asides(engine) {
        if let Some(c) = commands.iter_mut().find(|c| c.name == *name && (c.skill || acp && !c.terminal)) {
            c.skill = true;
            continue;
        }
        let (description, hint) = match (*name, engine) {
            ("btw", _) => ("Domanda a margine: non entra nella conversazione", "[domanda]"),
            ("mcp", Engine::Claude) => ("Server MCP: stato, accensione, riconnessione", "[on|off|reconnect server]"),
            ("mcp", Engine::Opencode) => ("Server MCP: elenco e stato", ""),
            ("mcp", _) => ("Server MCP: stato, accensione", "[on|off server]"),
            _ => ("Skill dell'agente: elenco, accensione", "[on|off skill]"),
        };
        commands.retain(|c| c.name != *name);
        let hint = Some(tr(hint).to_string()).filter(|h| !h.is_empty());
        commands.push(SlashCommand { name: name.to_string(), description: tr(description).into(), hint, ..SlashCommand::default() });
    }
}

/// Domanda di `/btw` per una copia della conversazione. Senza la premessa l'agente riprende anche
/// il lavoro che la copia ha a metà.
pub(super) fn side_prompt(question: &str) -> String {
    format!(
        "[Side question] This is a throwaway copy of the conversation, opened only to answer the question below. \
         Do not continue, resume or repeat any earlier request, even if it looks unfinished: that work goes on elsewhere. \
         Do not use tools and do not change anything. Answer only this question, in its own language:\n\n{question}"
    )
}

pub(super) fn say_answer(question: &str, answer: &str, io: &mut Io) {
    let answer = Some(answer.trim()).filter(|a| !a.is_empty()).unwrap_or(tr("Nessuna risposta."));
    say(&format!("> /btw {}\n\n{answer}", question.replace('\n', "\n> ")), io);
}

pub(super) fn say_error(error: &str, io: &mut Io) {
    say(&fill("L'agente ha risposto con un errore: {}", &[error]), io);
}

/// Riga di una skill nell'elenco: la prima frase della descrizione.
pub(super) fn skill_line(name: &str, description: &str) -> String {
    let first = description.split(['.', '\n']).next().unwrap_or_default();
    let short: String = first.chars().take(SHORT).collect();
    let more = if first.chars().count() > SHORT { "…" } else { "" };
    format!("- `{name}`: {short}{more}")
}

/// Blocco di testo a sé nel registro. L'id non si ripete neanche fra un avvio e l'altro, perché i
/// messaggi si salvano.
pub(super) fn say(body: &str, io: &mut Io) {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis());
    let item = format!("aside-{now}-{}", SEQ.fetch_add(1, Ordering::Relaxed));
    io.events.push(ChatEvent::TextDone { item, text: Some(body.to_string()) });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lettura_dei_comandi() {
        assert_eq!(order("/btw  che ora è? "), Order::Side("che ora è?"));
        assert_eq!((order("/btw"), order("/mcp")), (Order::Nothing, Order::Mcp));
        assert_eq!(order("/mcp disable  mio server"), Order::McpSet("mio server", false));
        assert_eq!(order("/mcp reconnect x"), Order::McpReconnect("x"));
        assert_eq!((order("/mcp off"), order("/mcp boh x")), (Order::McpUsage, Order::McpUsage));
        assert_eq!((order("/skills"), order("/skills on tdd")), (Order::Skills, Order::SkillSet("tdd", true)));
        assert_eq!(order("/skills tdd"), Order::SkillsUsage);
    }

    #[test]
    fn dichiarati_solo_dove_si_possono_eseguire() {
        let cmd = |name: &str, skill: bool| SlashCommand { name: name.into(), skill, ..SlashCommand::default() };
        let names = |engine, mut list: Vec<SlashCommand>| {
            declare(&mut list, engine);
            list.into_iter().map(|c| (c.name, c.skill)).collect::<Vec<_>>()
        };
        let of = |list: &[(&str, bool)]| list.iter().map(|(n, s)| (n.to_string(), *s)).collect::<Vec<_>>();
        assert_eq!(names(Engine::Codex, vec![]), of(&[("btw", false), ("mcp", false), ("skills", false)]));
        assert_eq!(names(Engine::Codex, vec![cmd("btw", true), cmd("mcp", false)]), of(&[("btw", true), ("mcp", false), ("skills", false)]));
        assert_eq!(names(Engine::Opencode, vec![cmd("mcp", false)]), of(&[("mcp", true), ("btw", false)]), "resta quello dell'agente");
        assert_eq!(names(Engine::Copilot, vec![cmd("mcp", false)]), of(&[("mcp", false)]));
    }
}
