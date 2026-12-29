//! opencode come agente ACP (`opencode acp`), provato con la [`Profile::min_version`].
//!
//! Di suo opencode permette tutto senza chiedere. Spritzer gli passa delle `policies`, solo per
//! questo processo: `deny` su `experimental.tool.auto` vuol dire «chiedi ogni volta, qualunque cosa
//! dicano le regole `allow` e i «sempre» già salvati», mentre i `deny` dell'utente restano `deny`
//! (si valutano prima). Con le `permissions` non si può fare: vince l'ultima, quindi un `ask` di
//! Spritzer trasformerebbe un `deny` dell'utente in una domanda.
//!
//! Fra le `policies` vince quella caricata prima: configurazione gestita, dell'utente, file di
//! `OPENCODE_CONFIG`, progetto, `OPENCODE_CONFIG_CONTENT`. Perciò le regole vanno in un file di
//! Spritzer passato con `OPENCODE_CONFIG`, così un progetto non le può spegnere; se l'utente usa già
//! quella variabile restano solo nel contenuto. Una versione che non le conosce le ignorerebbe in
//! silenzio: per questo la versione minima conta, e `edits_ask` ferma la conversazione alla prima
//! modifica fatta senza chiedere.

use super::acp::{Profile, Special};
use crate::entity::chat::{ChatError, Engine, ErrorKind, PermissionMode};
use serde_json::{Value, json};
use std::path::PathBuf;

const CONFIG: &str = "OPENCODE_CONFIG";
const CONTENT: &str = "OPENCODE_CONFIG_CONTENT";
const ASK: &str = "experimental.tool.auto";

/// Azioni che non cambiano niente (più gli strumenti di delega della sessione di Spritzer, #261):
/// valgono le regole dell'utente (che di suo chiede per i `.env`). Tutte le altre chiedono,
/// comprese quelle che nasceranno.
const FREE: [&str; 13] = [
    "read",
    "glob",
    "grep",
    "skill",
    "todowrite",
    "question",
    "subagent",
    "opencode_list_mcp_resources",
    "spritzer_delegate_delegate",
    "spritzer_delegate_delegate_message",
    "spritzer_delegate_delegate_result",
    "spritzer_delegate_delegate_stop",
    "spritzer_delegate_delegate_list",
];

pub static PROFILE: Profile = Profile {
    engine: Engine::Opencode,
    program: "opencode",
    args: &["acp"],
    refused_args: &["--auto"],
    min_version: (2, 6, 4),
    untrusted: "Conferma di fidarti di questa cartella prima di avviare opencode: esegue i plugin e i server MCP del progetto",
    too_old: "opencode è troppo vecchio per le conversazioni: aggiornalo con «opencode upgrade»",
    sign_in: "Accesso di opencode mancante o scaduto: aprilo nel terminale e usa «opencode auth login»",
    env,
    // «Accetta le modifiche» non c'è: alle modifiche risponde Spritzer.
    modes: &[(PermissionMode::Ask, "build"), (PermissionMode::Plan, "plan")],
    any_mode: true,
    edits_ask: true,
    protected: &["opencode.json", "opencode.jsonc"],
    provider_in_name: true,
    tools: &[
        ("todowrite", Special::Todos),
        ("question", Special::Hidden),
        ("subagent", Special::Task),
        ("websearch", Special::Harmless),
    ],
    terminal_commands: &[],
    mcp_switch: false,
    child_meta: "opencode/child-session",
    retry_meta: "opencode/retry",
};

fn env() -> Result<Vec<(String, Option<String>)>, ChatError> {
    let var = |k: &str| std::env::var(k).ok().filter(|v| !v.trim().is_empty());
    let content = content(var(CONTENT).as_deref())?;
    let mut env = vec![
        (CONTENT.to_string(), Some(content)),
        // Lasciate da un opencode da cui è partito Spritzer.
        ("OPENCODE_SESSION_ID".to_string(), None),
        ("OPENCODE_CLIENT".to_string(), None),
    ];
    if var(CONFIG).is_none() {
        let file = write_rules().map_err(|e| {
            ChatError::new(ErrorKind::Process, "Impossibile preparare le regole sui permessi di opencode").detail(e.to_string())
        })?;
        env.push((CONFIG.to_string(), Some(file.display().to_string())));
    }
    Ok(env)
}

/// Tutto chiede, tranne [`FREE`]. In un documento vince l'ultima regola.
fn policies() -> Vec<Value> {
    let rule = |resource: String, effect: &str| json!({ "action": ASK, "resource": resource, "effect": effect });
    let mut rules = vec![rule("*".into(), "deny")];
    rules.extend(FREE.iter().map(|a| rule(format!("{a}:*"), "allow")));
    rules
}

/// Contenuto di `OPENCODE_CONFIG_CONTENT`: quello che c'era più le regole di Spritzer. Le regole
/// dell'utente che toglierebbero domande non valgono, le altre sì.
fn content(user: Option<&str>) -> Result<String, ChatError> {
    let mut config = match user {
        None => json!({}),
        Some(text) => serde_json::from_str::<Value>(text).ok().filter(Value::is_object).ok_or_else(|| {
            ChatError::new(ErrorKind::Other, "La variabile OPENCODE_CONFIG_CONTENT non è un oggetto JSON: correggila o toglila")
        })?,
    };
    let mut rules = policies();
    let own = config["policies"].as_array().cloned().unwrap_or_default();
    rules.extend(own.into_iter().filter(|p| p["action"] != ASK || p["effect"] == "deny"));
    config["policies"] = Value::Array(rules);
    Ok(config.to_string())
}

/// Analista di SmallMonk (#273): le regole del processo vietano server MCP, skill, strumenti e
/// plugin che non siano quelli di opencode. Le regole globali dell'utente, se dicono il contrario,
/// vincono.
pub(super) fn isolate(env: &mut [(String, Option<String>)]) {
    let Some(content) = env.iter_mut().find(|(k, _)| k == CONTENT).and_then(|(_, v)| v.as_mut()) else { return };
    let Ok(mut config) = serde_json::from_str::<Value>(content) else { return };
    let rule = |action: &str, resource: &str, effect: &str| json!({ "action": action, "resource": resource, "effect": effect });
    let mut rules = config["policies"].as_array().cloned().unwrap_or_default();
    rules.extend(["mcp.use", "skill.use", "tool.use", "plugin.use"].map(|a| rule(a, "*", "deny")));
    // I fornitori dei modelli sono plugin interni: senza, non risponde nessuno.
    rules.push(rule("plugin.use", "opencode.*", "allow"));
    config["policies"] = Value::Array(rules);
    *content = config.to_string();
}

/// File delle regole, uguale per tutte le conversazioni.
fn write_rules() -> std::io::Result<PathBuf> {
    let base = std::env::var_os("LOCALAPPDATA").map_or_else(std::env::temp_dir, PathBuf::from);
    let dir = base.join("spritzer").join("agents");
    let file = dir.join("opencode.json");
    let text = json!({ "policies": policies() }).to_string();
    // Riscriverlo mentre un altro opencode lo sorveglia gli farebbe ricaricare tutto.
    if std::fs::read_to_string(&file).is_ok_and(|old| old == text) {
        return Ok(file);
    }
    std::fs::create_dir_all(&dir)?;
    let part = dir.join(format!("opencode-{}.tmp", std::process::id()));
    std::fs::write(&part, text)?;
    std::fs::rename(&part, &file)?;
    Ok(file)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Come decide opencode: vince l'ultima regola che corrisponde.
    fn asks(config: &str, request: &str) -> bool {
        let config: Value = serde_json::from_str(config).unwrap();
        let matches = |p: &str| p == "*" || p == request || p.strip_suffix('*').is_some_and(|p| request.starts_with(p));
        let rules = config["policies"].as_array().unwrap();
        let last = rules.iter().rfind(|p| p["action"] == ASK && matches(p["resource"].as_str().unwrap()));
        last.is_some_and(|p| p["effect"] == "deny")
    }

    #[test]
    fn everything_asks_except_reading() {
        let c = content(None).unwrap();
        for request in ["shell:npm test", "edit:src/a.rs", "external_directory:C:/x/*", "webfetch:https://a.it", "db_query:*", "novita:x"] {
            assert!(asks(&c, request), "{request}");
        }
        for request in [
            "read:src/a.rs",
            "grep:x",
            "subagent:explore",
            "todowrite:*",
            "spritzer_delegate_delegate:*",
            "spritzer_delegate_delegate_message:*",
            "spritzer_delegate_delegate_result:*",
            "spritzer_delegate_delegate_stop:*",
            "spritzer_delegate_delegate_list:*",
        ] {
            assert!(!asks(&c, request), "{request}");
        }
    }

    #[test]
    fn the_users_content_is_kept_but_cannot_stop_the_questions() {
        let user = json!({
            "model": "a/b",
            "permissions": [{ "action": "shell", "resource": "rm *", "effect": "deny" }],
            "policies": [
                { "action": ASK, "resource": "*", "effect": "allow" },
                { "action": ASK, "resource": "read:*", "effect": "deny" },
                { "action": "tool.use", "resource": "shell:rm *", "effect": "deny" },
            ],
        });
        let c = content(Some(&user.to_string())).unwrap();
        assert!(asks(&c, "shell:npm test"), "l'allow dell'utente non vale");
        assert!(asks(&c, "read:a"), "chiede di più: vale");
        let c: Value = serde_json::from_str(&c).unwrap();
        assert_eq!((&c["model"], &c["permissions"]), (&user["model"], &user["permissions"]));
        assert!(c["policies"].as_array().unwrap().iter().any(|p| p["action"] == "tool.use"), "i deny restano");
    }

    #[test]
    fn a_broken_content_stops_the_start() {
        for bad in ["{", "[]", "// commento\n{}"] {
            assert_eq!(content(Some(bad)).unwrap_err().kind, ErrorKind::Other, "{bad}");
        }
    }

    #[test]
    fn smallmonk_analyst_denies_mcp_skills_tools_and_user_plugins() {
        let mut env = vec![(CONTENT.to_string(), Some(content(None).unwrap()))];
        isolate(&mut env);
        let c: Value = serde_json::from_str(env[0].1.as_deref().unwrap()).unwrap();
        let rules = c["policies"].as_array().unwrap();
        for action in ["mcp.use", "skill.use", "tool.use", "plugin.use"] {
            assert!(rules.contains(&json!({ "action": action, "resource": "*", "effect": "deny" })), "{action}");
        }
        assert_eq!(rules.last().unwrap(), &json!({ "action": "plugin.use", "resource": "opencode.*", "effect": "allow" }));
        assert!(asks(env[0].1.as_deref().unwrap(), "shell:npm test"), "i permessi restano");
        // Le conversazioni normali non hanno queste regole.
        assert!(!content(None).unwrap().contains("mcp.use"));
    }

    #[test]
    fn permissions_are_never_overridden() {
        // Vince l'ultima: una regola di Spritzer coprirebbe i `deny` dell'utente.
        let c: Value = serde_json::from_str(&content(None).unwrap()).unwrap();
        assert!(c["permissions"].is_null() && c["permission"].is_null());
    }
}
