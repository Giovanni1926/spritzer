//! Permessi chiesti dall'agente e regole «Consenti sempre».
//!
//! Una regola vale per la sola conversazione e copre solo ciò che la sua etichetta mostra. Nel
//! dubbio non copre: l'utente risponde una volta in più.

use super::{FileChange, FileRef};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PermissionRequest {
    pub id: String,
    /// Passo che lo richiede, se è già nell'elenco.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub step: Option<String>,
    pub what: PermissionKind,
    /// Cartella in cui avviene.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cwd: Option<String>,
    /// Spiegazione data dall'agente.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// Cosa vuole fare l'agente, per intero.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PermissionKind {
    Command { command: String },
    /// Modifiche a file; `changes` è vuoto se l'agente dice solo quali.
    Edit {
        #[serde(default)]
        changes: Vec<FileChange>,
        #[serde(default)]
        files: Vec<FileRef>,
    },
    Fetch { url: String },
    /// Strumento con un nome suo (MCP), con i parametri come testo.
    Tool {
        name: String,
        #[serde(default)]
        input: String,
    },
    /// Altro, con le parole dell'agente.
    Other {
        #[serde(default)]
        title: String,
        #[serde(default)]
        detail: String,
    },
}

impl Default for PermissionKind {
    fn default() -> Self {
        PermissionKind::Other { title: String::new(), detail: String::new() }
    }
}

/// «Consenti sempre» in questa conversazione.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "allow", rename_all = "snake_case")]
pub enum Rule {
    /// Questo comando, nella stessa cartella. Con `prefix` anche seguito da altri argomenti.
    Command {
        command: String,
        #[serde(default)]
        prefix: bool,
        #[serde(default)]
        cwd: Option<String>,
    },
    /// Modifiche a questi file.
    Edit { files: Vec<String> },
    /// Indirizzi di questo host.
    Host { host: String },
    /// Questo strumento, con qualsiasi parametro.
    Tool { name: String },
}

impl Rule {
    /// Regola da proporre per una richiesta; `None` se si può solo consentire una volta.
    pub fn for_request(req: &PermissionRequest) -> Option<Rule> {
        match &req.what {
            PermissionKind::Command { command } => {
                let command = command.trim();
                if !is_single_command(command) {
                    return None;
                }
                let prefix = safe_prefix(command);
                Some(Rule::Command {
                    command: prefix.unwrap_or(command).to_string(),
                    prefix: prefix.is_some(),
                    cwd: req.cwd.clone(),
                })
            }
            PermissionKind::Edit { changes, files } => {
                let mut files: Vec<String> = edited(changes, files).map(Into::into).collect();
                files.sort();
                files.dedup();
                (!files.is_empty()).then_some(Rule::Edit { files })
            }
            PermissionKind::Fetch { url } => host(url).map(|host| Rule::Host { host }),
            PermissionKind::Tool { name, .. } => (!name.is_empty()).then(|| Rule::Tool { name: name.clone() }),
            PermissionKind::Other { .. } => None,
        }
    }

    /// Cosa copre, com'è scritto sul pulsante: «npm test», `src/cart.ts`, `example.com`.
    pub fn label(&self) -> String {
        match self {
            Rule::Command { command, .. } => command.clone(),
            Rule::Edit { files } => files.join(", "),
            Rule::Host { host } => host.clone(),
            Rule::Tool { name } => name.clone(),
        }
    }

    pub fn covers(&self, req: &PermissionRequest) -> bool {
        match (self, &req.what) {
            (Rule::Command { command: allowed, prefix, cwd }, PermissionKind::Command { command }) => {
                let command = command.trim();
                let rest = command.strip_prefix(allowed.as_str());
                !allowed.is_empty()
                    && *cwd == req.cwd
                    && is_single_command(command)
                    && rest.is_some_and(|r| r.is_empty() || (*prefix && r.starts_with(' ')))
            }
            (Rule::Edit { files: allowed }, PermissionKind::Edit { changes, files }) => {
                let mut asked = edited(changes, files).peekable();
                asked.peek().is_some() && asked.all(|p| allowed.iter().any(|a| a == p))
            }
            (Rule::Host { host: allowed }, PermissionKind::Fetch { url }) => host(url).is_some_and(|h| h == *allowed),
            (Rule::Tool { name: allowed }, PermissionKind::Tool { name, .. }) => name == allowed,
            _ => false,
        }
    }
}

/// Percorsi toccati da una richiesta di modifica, compresa la destinazione di uno spostamento.
fn edited<'a>(changes: &'a [FileChange], files: &'a [FileRef]) -> impl Iterator<Item = &'a str> {
    let moved = changes.iter().filter_map(|c| match &c.kind {
        super::ChangeKind::Rename(to) => Some(to.as_str()),
        _ => None,
    });
    changes.iter().map(|c| c.path.as_str()).chain(moved).chain(files.iter().map(|f| f.path.as_str()))
}

/// Un solo comando, senza concatenazioni, sostituzioni, redirezioni o caratteri che non si vedono:
/// vale per cmd, PowerShell e bash, quindi esclude ogni carattere speciale di uno dei tre.
fn is_single_command(command: &str) -> bool {
    !command.is_empty()
        && !command.chars().any(|c| "&|;<>`$(){}^".contains(c) || c.is_control() || (c.is_whitespace() && c != ' ') || is_invisible(c))
}

/// Caratteri che non si vedono o cambiano l'ordine di lettura del testo.
fn is_invisible(c: char) -> bool {
    matches!(c, '\u{ad}' | '\u{61c}' | '\u{180e}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}' | '\u{e0000}'..='\u{e007f}')
}

/// Inizio del comando che si può consentire con qualsiasi argomento: solo per compilare e provare
/// con gli strumenti di progetto più comuni. Per tutto il resto la regola è il comando intero.
fn safe_prefix(command: &str) -> Option<&str> {
    let mut words = command.split(' ');
    let (program, sub) = (words.next()?, words.next()?);
    let len = match (program, sub) {
        ("npm" | "pnpm" | "yarn" | "bun", "run") => {
            let script = words.next().filter(|s| !s.is_empty() && !s.starts_with('-'))?;
            program.len() + sub.len() + script.len() + 2
        }
        ("npm" | "pnpm" | "yarn" | "bun", "test")
        | ("cargo", "build" | "check" | "clippy" | "test")
        | ("dotnet", "build" | "test")
        | ("go", "build" | "test" | "vet") => program.len() + sub.len() + 1,
        _ => return None,
    };
    command.get(..len)
}

/// Host di un indirizzo http(s), in minuscolo e con la porta se c'è.
fn host(url: &str) -> Option<String> {
    let rest = url.strip_prefix("https://").or_else(|| url.strip_prefix("http://"))?;
    let authority = rest.split(['/', '?', '#', '\\']).next()?;
    // `utente@host`: chi legge può scambiare il primo pezzo per l'host.
    let clean = !authority.is_empty() && authority.chars().all(|c| c.is_ascii_alphanumeric() || ".-:[]".contains(c));
    clean.then(|| authority.to_ascii_lowercase())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::chat::ChangeKind;

    fn cmd(command: &str) -> PermissionRequest {
        PermissionRequest { what: PermissionKind::Command { command: command.into() }, cwd: Some("W:\\shop".into()), ..Default::default() }
    }

    fn edit(paths: &[&str]) -> PermissionRequest {
        let files = paths.iter().map(|p| FileRef { path: p.to_string(), line: None }).collect();
        PermissionRequest { what: PermissionKind::Edit { changes: Vec::new(), files }, ..Default::default() }
    }

    #[test]
    fn test_runners_are_allowed_with_any_argument() {
        let rule = Rule::for_request(&cmd("npm test -- --reporter=dot")).unwrap();
        assert_eq!(rule.label(), "npm test");
        assert!(rule.covers(&cmd("npm test")));
        assert!(rule.covers(&cmd(" npm test -- cart ")));
        assert!(!rule.covers(&cmd("npm testa")));
        assert!(!rule.covers(&cmd("npm install")));
        assert_eq!(Rule::for_request(&cmd("pnpm run build --watch")).unwrap().label(), "pnpm run build");
    }

    #[test]
    fn other_commands_are_allowed_only_as_they_are() {
        let rule = Rule::for_request(&cmd("git push origin main")).unwrap();
        assert_eq!(rule.label(), "git push origin main");
        assert!(rule.covers(&cmd("git push origin main")));
        assert!(!rule.covers(&cmd("git push origin main --force")));
        assert_eq!(Rule::for_request(&cmd("npm run")).unwrap().label(), "npm run");
        assert!(!Rule::for_request(&cmd("npm run")).unwrap().covers(&cmd("npm run deploy")));
    }

    #[test]
    fn chained_or_hidden_commands_are_never_covered() {
        let rule = Rule::for_request(&cmd("npm test")).unwrap();
        for tail in ["&& del x", "; rm x", "| sh", "$(rm x)", "`rm x`", "> f", "\nrm x", "\trm", "& calc", "\u{202e}x", "(x)"] {
            let c = cmd(&format!("npm test {tail}"));
            assert!(!rule.covers(&c), "{tail:?}");
            assert_eq!(Rule::for_request(&c), None, "{tail:?}");
        }
        assert_eq!(Rule::for_request(&cmd("  ")), None);
    }

    #[test]
    fn a_command_rule_holds_in_its_folder() {
        let rule = Rule::for_request(&cmd("npm test")).unwrap();
        let elsewhere = PermissionRequest { cwd: Some("C:\\altro".into()), ..cmd("npm test") };
        assert!(!rule.covers(&elsewhere));
    }

    #[test]
    fn edit_rules_need_every_file() {
        let rule = Rule::for_request(&edit(&["b.rs", "a.rs", "a.rs"])).unwrap();
        assert_eq!(rule.label(), "a.rs, b.rs");
        assert!(rule.covers(&edit(&["a.rs"])));
        assert!(!rule.covers(&edit(&["a.rs", "c.rs"])));
        assert!(!rule.covers(&edit(&[])), "file non dichiarati");
        assert_eq!(Rule::for_request(&edit(&[])), None);
        let change = FileChange { path: "a.rs".into(), kind: ChangeKind::Rename("c.rs".into()), ..Default::default() };
        let moved = PermissionRequest { what: PermissionKind::Edit { changes: vec![change], files: Vec::new() }, ..Default::default() };
        assert!(!rule.covers(&moved), "la destinazione conta");
    }

    #[test]
    fn hosts_and_tools() {
        let fetch = |u: &str| PermissionRequest { what: PermissionKind::Fetch { url: u.into() }, ..Default::default() };
        let rule = Rule::for_request(&fetch("https://Docs.rs/serde?x")).unwrap();
        assert_eq!(rule.label(), "docs.rs");
        assert!(rule.covers(&fetch("https://docs.rs")));
        assert!(!rule.covers(&fetch("https://docs.rs.evil.com/")));
        assert_eq!(Rule::for_request(&fetch("https://docs.rs@evil.com/")), None);
        assert_eq!(Rule::for_request(&fetch("file:///c:/x")), None);
        let tool = |n: &str| PermissionRequest { what: PermissionKind::Tool { name: n.into(), input: "{}".into() }, ..Default::default() };
        let rule = Rule::for_request(&tool("db/query")).unwrap();
        assert!(rule.covers(&tool("db/query")) && !rule.covers(&tool("db/drop")) && !rule.covers(&cmd("db/query")));
        assert_eq!(Rule::for_request(&PermissionRequest::default()), None);
    }
}
