//! Antigravity CLI (`agy acp`) come agente ACP, provato con la [`Profile::min_version`].
//!
//! `agy acp` usa l'accesso già fatto dall'utente e i suoi strumenti, con le regole di permesso
//! del suo `settings.json`: Spritzer non tocca la configurazione, non legge credenziali e non fa
//! da proxy. Le modalità e le regole sui permessi sono quelle dichiarate da `agy`; le opzioni
//! `--dangerously-skip-permissions` nel comando dell'utente non partono.
//!
//! Termini e FAQ di Google ammettono l'esecuzione di `agy` non modificato dentro un'interfaccia
//! di terzi via Agent Client Protocol, e vietano di usarne credenziali o di farne un proxy del
//! modello: <https://antigravity.google/terms>, <https://antigravity.google/docs/faq>,
//! <https://antigravity.google/docs/ide/extensions/acp/>.

use super::acp::{Profile, Special};
use crate::entity::chat::{Engine, PermissionMode};

pub static PROFILE: Profile = Profile {
    engine: Engine::Antigravity,
    program: "agy",
    args: &["acp"],
    refused_args: &["--dangerously-skip-permissions"],
    min_version: (1, 6, 3),
    untrusted: "Conferma di fidarti di questa cartella prima di avviare Antigravity: esegue gli hook e i server MCP del progetto",
    too_old: "Antigravity è troppo vecchio per le conversazioni: aggiornalo con «agy update»",
    sign_in: "Accesso di Antigravity mancante o scaduto: aprilo nel terminale e usa «agy login»",
    env: || Ok(Vec::new()),
    modes: &[
        (PermissionMode::Ask, "default"),
        (PermissionMode::AcceptEdits, "accept-edits"),
        (PermissionMode::Auto, "auto"),
        (PermissionMode::Plan, "plan"),
    ],
    any_mode: false,
    // Le modifiche le accetta `agy` stesso nella modalità «Accept edits»; le sue regole
    // `settings.json` (allow, deny, ask) restano valide.
    edits_ask: false,
    protected: &[],
    provider_in_name: false,
    tools: &[("ask_question", Special::Hidden)],
    terminal_commands: &[],
    mcp_switch: true,
    child_meta: "",
    retry_meta: "",
};

#[cfg(test)]
mod tests {
    use super::super::acp::{Acp, launch};
    use super::super::StartOptions;
    use super::*;
    use crate::boundary::system::agent_chat::{Adapter, Io};
    use crate::entity::chat::{AgentOptions, ChatCommand, ChatEvent, ErrorKind};
    use serde_json::{Value, json};

    const SESSION: &str = "92152ca5-693e-4016-b819-80dab0dbb0f9";

    fn options() -> StartOptions {
        StartOptions { cwd: "C:\\prova".into(), trusted: true, ..Default::default() }
    }

    fn hello() -> Value {
        json!({
            "jsonrpc": "2.0",
            "id": 1,
            "result": {
                "protocolVersion": 1,
                "agentCapabilities": {
                    "loadSession": true,
                    "promptCapabilities": { "image": true, "embeddedContext": true },
                    "sessionCapabilities": { "resume": {}, "close": {}, "load": {}, "fork": {} },
                },
                "agentInfo": { "name": "Antigravity ACP Server", "version": "1.6.3" },
                "authMethods": [{ "id": "oauth-personal", "name": "Continue with Google" }],
            },
        })
    }

    fn config(current_mode: &str, current_model: &str) -> Value {
        json!([
            {
                "id": "model",
                "name": "Model",
                "category": "model",
                "type": "select",
                "currentValue": current_model,
                "options": [
                    { "value": "gemini-4-neon", "name": "Gemini Neon" },
                    { "value": "gemini-4-carbon", "name": "Gemini Carbon" },
                    { "value": "claude-opus-5-5", "name": "Claude Opus 5.5" },
                ],
            },
            {
                "id": "thought_level",
                "name": "Thinking Level",
                "category": "thought_level",
                "type": "select",
                "currentValue": "high",
                "options": [
                    { "value": "low", "name": "Low" },
                    { "value": "medium", "name": "Medium" },
                    { "value": "high", "name": "High" },
                    { "value": "xhigh", "name": "Extra" },
                ],
            },
            {
                "id": "mode",
                "name": "Mode",
                "category": "mode",
                "type": "select",
                "currentValue": current_mode,
                "options": [
                    { "value": "default", "name": "Default" },
                    { "value": "accept-edits", "name": "Accept edits" },
                    { "value": "auto", "name": "Auto" },
                    { "value": "plan", "name": "Plan" },
                ],
            },
        ])
    }

    fn session_result(current_mode: &str) -> Value {
        json!({
            "sessionId": SESSION,
            "models": {
                "availableModels": [{ "modelId": "gemini-4-neon-high", "name": "Gemini Neon (High)" }],
                "currentModelId": "gemini-4-neon-high",
            },
            "modes": {
                "currentModeId": current_mode,
                "availableModes": [
                    { "id": "default", "name": "Default" },
                    { "id": "accept-edits", "name": "Accept edits" },
                    { "id": "auto", "name": "Auto" },
                    { "id": "plan", "name": "Plan" },
                ],
            },
            "configOptions": config(current_mode, "gemini-4-neon"),
        })
    }

    fn opened(o: &StartOptions) -> (Acp, Vec<Value>, Vec<ChatEvent>) {
        let mut acp = Acp::new(&PROFILE, o);
        let mut io = Io::default();
        acp.start(&mut io);
        let mut sent = std::mem::take(&mut io.send);
        let mut events = std::mem::take(&mut io.events);
        acp.message(hello(), &mut io);
        sent.extend(std::mem::take(&mut io.send));
        events.extend(std::mem::take(&mut io.events));
        let mode = match o.mode {
            PermissionMode::Ask => "default",
            PermissionMode::AcceptEdits => "accept-edits",
            PermissionMode::Auto => "auto",
            PermissionMode::Plan => "plan",
        };
        acp.message(json!({ "id": 2, "result": session_result(mode) }), &mut io);
        sent.extend(std::mem::take(&mut io.send));
        events.extend(io.events);
        (acp, sent, events)
    }

    fn declared(events: &[ChatEvent]) -> AgentOptions {
        events
            .iter()
            .rev()
            .find_map(|e| match e {
                ChatEvent::Options { options } => Some(options.clone()),
                _ => None,
            })
            .expect("nessuna ChatEvent::Options")
    }

    #[test]
    fn avvio_usa_agy_acp_e_il_comando_delle_impostazioni() {
        let (l, _) = launch(&PROFILE, &options()).unwrap();
        assert_eq!((l.command.as_str(), l.args), ("agy", vec!["acp".to_string()]));
        assert!(l.env.is_empty(), "Antigravity usa la sua configurazione, Spritzer non la modifica");
        let (l, _) = launch(&PROFILE, &StartOptions { command: "C:\\agy\\bin\\agy.exe".into(), ..options() }).unwrap();
        assert_eq!(l.command, "C:\\agy\\bin\\agy.exe");
        assert_eq!(l.args, vec!["acp".to_string()]);
    }

    #[test]
    fn cartella_non_fidata_e_opzioni_che_saltano_i_permessi_non_partono() {
        let kind = |o: StartOptions| launch(&PROFILE, &o).err().map(|e| e.kind);
        assert_eq!(kind(StartOptions { trusted: false, ..options() }), Some(ErrorKind::Untrusted));
        for command in [
            "agy --dangerously-skip-permissions",
            "agy \"--dangerously-skip-permissions\"",
            "agy --dangerously-skip-permissions=true",
        ] {
            assert_eq!(kind(StartOptions { command: command.into(), ..options() }), Some(ErrorKind::Other), "{command}");
        }
    }

    #[test]
    fn dichiara_modelli_ragionamento_e_le_quattro_modalita() {
        let (_, sent, events) = opened(&options());
        assert_eq!(sent[0]["method"], "initialize");
        assert_eq!(sent[1]["method"], "session/new");
        assert_eq!(sent[1]["params"], json!({ "cwd": "C:\\prova", "mcpServers": [] }));
        let o = declared(&events);
        assert_eq!(o.modes, [PermissionMode::Ask, PermissionMode::AcceptEdits, PermissionMode::Plan, PermissionMode::Auto]);
        assert!(o.images && o.interrupt && o.resume, "{o:?}");
        assert_eq!(o.models.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), ["gemini-4-neon", "gemini-4-carbon", "claude-opus-5-5"]);
        let neon = &o.models[0];
        assert_eq!((neon.name.as_str(), neon.provider.as_deref()), ("Gemini Neon", None));
        assert_eq!(neon.efforts.iter().map(|e| e.id.as_str()).collect::<Vec<_>>(), ["low", "medium", "high", "xhigh"]);
    }

    #[test]
    fn ogni_modalita_di_spritzer_ha_il_suo_id_in_agy() {
        let start = StartOptions { mode: PermissionMode::Ask, ..options() };
        let (mut acp, sent, _) = opened(&start);
        assert!(sent.iter().all(|m| m["method"] != "session/set_config_option"), "«default» è già in uso");
        let mut id = 2;
        for (mode, value) in [
            (PermissionMode::AcceptEdits, "accept-edits"),
            (PermissionMode::Auto, "auto"),
            (PermissionMode::Plan, "plan"),
            (PermissionMode::Ask, "default"),
        ] {
            let mut io = Io::default();
            acp.command(ChatCommand::SetMode { mode }, &mut io);
            assert_eq!(io.send.len(), 1, "{mode:?}");
            assert_eq!(io.send[0]["method"], "session/set_config_option");
            assert_eq!((&io.send[0]["params"]["configId"], &io.send[0]["params"]["value"]), (&json!("mode"), &json!(value)), "{mode:?}");
            id += 1;
            assert_eq!(io.send[0]["id"], id);
            acp.message(json!({ "id": id, "result": { "configOptions": config(value, "gemini-4-neon") } }), &mut io);
        }
    }

    #[test]
    fn nasconde_le_opzioni_che_agy_non_dichiara() {
        let mut acp = Acp::new(&PROFILE, &options());
        let mut io = Io::default();
        acp.start(&mut io);
        io.send.clear();
        acp.message(hello(), &mut io);
        io.send.clear();
        io.events.clear();
        let only_mode = json!({
            "sessionId": SESSION,
            "configOptions": [{
                "id": "mode",
                "category": "mode",
                "currentValue": "default",
                "options": [{ "value": "default", "name": "Default" }],
            }],
        });
        acp.message(json!({ "id": 2, "result": only_mode }), &mut io);
        let o = declared(&io.events);
        assert!(o.models.is_empty(), "senza opzione modello non se ne offre nessuno");
        assert_eq!(o.modes, [PermissionMode::Ask], "solo la modalità che agy dichiara");
        assert!(io.send.iter().all(|m| m["method"] != "session/set_config_option"));
    }

    #[test]
    fn riprende_con_session_resume_o_load_secondo_quello_che_dichiara() {
        let resume = StartOptions { resume: Some(SESSION.into()), ..options() };
        let (_, sent, events) = opened(&resume);
        assert_eq!((sent[1]["method"].as_str(), &sent[1]["params"]["sessionId"]), (Some("session/resume"), &json!(SESSION)));
        assert_eq!(events.iter().filter(|e| matches!(e, ChatEvent::Session { id: Some(_), .. })).count(), 1);

        let mut acp = Acp::new(&PROFILE, &resume);
        let mut io = Io::default();
        acp.start(&mut io);
        io.send.clear();
        let mut without_resume = hello();
        without_resume["result"]["agentCapabilities"]["sessionCapabilities"] = json!({ "load": {}, "close": {} });
        acp.message(without_resume, &mut io);
        assert_eq!(io.send.last().unwrap()["method"], "session/load");
    }

    #[test]
    fn una_sessione_sparita_dice_che_non_esiste_piu() {
        let resume = StartOptions { resume: Some(SESSION.into()), ..options() };
        let mut acp = Acp::new(&PROFILE, &resume);
        let mut io = Io::default();
        acp.start(&mut io);
        io.events.clear();
        acp.message(hello(), &mut io);
        acp.message(
            json!({ "id": 2, "error": { "code": -32002, "message": format!("Session not found: {SESSION}") } }),
            &mut io,
        );
        assert!(io.events.iter().any(|e| matches!(e, ChatEvent::Error { error } if error.kind == ErrorKind::SessionLost)));
    }

    #[test]
    fn versione_vecchia_non_parte() {
        let mut acp = Acp::new(&PROFILE, &options());
        let mut io = Io::default();
        acp.start(&mut io);
        let mut old = hello();
        old["result"]["agentInfo"]["version"] = json!("1.6.2");
        acp.message(old, &mut io);
        assert!(io.events.iter().any(|e| matches!(e, ChatEvent::Error { error } if error.kind == ErrorKind::Version)));
    }
}
