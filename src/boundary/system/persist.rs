//! Layout salvato in `%APPDATA%\spritzer\layout.json`: workspace con i loro layout, cartella e
//! programma di ogni pane, nomi dei pane e sidebar. I processi non sopravvivono alla chiusura:
//! al riavvio ogni pane riparte con una shell nuova nella sua cartella.

use crate::control::workspace::{Program, SidebarState, Tab};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// Versione del formato scritto da questa versione di spritzer.
pub const VERSION: u64 = 1;

/// Cosa serve per ricreare un pane.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SavedPane {
    pub cwd: String,
    #[serde(flatten, with = "compat")]
    pub program: Program,
    /// File dei messaggi di una conversazione (`chat_store`); in un terminale, della
    /// conversazione da cui è stato aperto. La 0.2.3 ignora i campi che non conosce.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub chat: Option<String>,
}

/// Programma di un pane, scritto in modo che anche le versioni vecchie leggano il file: la 0.2.3
/// scarta l'intero layout se in `program` trova un valore che non conosce, ma ignora i campi in
/// più. Un programma nuovo si scrive quindi in `program_ext`, con una shell in `program`.
mod compat {
    use super::Program;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};
    use serde_json::Value;

    /// Programmi e agenti che la 0.2.3 sa leggere. Elenco chiuso: quelli nuovi non si aggiungono.
    const KNOWN: [&str; 12] =
        ["shell", "gitbash", "claude", "codex", "opencode", "copilot", "wsl", "sandbox", "template", "ssh", "sql", "resume"];
    const KNOWN_AGENTS: [&str; 4] = ["claude", "codex", "opencode", "copilot"];

    #[derive(Default, Serialize, Deserialize)]
    #[serde(default)]
    struct Fields {
        program: Value,
        #[serde(skip_serializing_if = "Option::is_none")]
        program_ext: Option<Value>,
    }

    /// `program` è la forma JSON di [`Program`]: una stringa o un oggetto con una sola chiave.
    fn known(program: &Value) -> bool {
        let name = program.as_str().or_else(|| program.as_object()?.keys().next().map(String::as_str));
        let agent = program.pointer("/resume/agent").and_then(Value::as_str);
        name.is_some_and(|n| KNOWN.contains(&n)) && agent.is_none_or(|a| KNOWN_AGENTS.contains(&a))
    }

    pub fn serialize<S: Serializer>(p: &Program, s: S) -> Result<S::Ok, S::Error> {
        let program = serde_json::to_value(p).map_err(serde::ser::Error::custom)?;
        let fields = if known(&program) {
            Fields { program, program_ext: None }
        } else {
            Fields { program: "shell".into(), program_ext: Some(program) }
        };
        fields.serialize(s)
    }

    /// Un valore sconosciuto o rotto (scritto da una versione più nuova) non fa perdere il file:
    /// vale `program`, o una shell.
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Program, D::Error> {
        let f = Fields::deserialize(d)?;
        let read = |v: Value| serde_json::from_value(v).ok();
        Ok(f.program_ext.and_then(read).or_else(|| read(f.program)).unwrap_or_default())
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Saved {
    #[serde(default)]
    pub v: u64,
    pub tabs: Vec<Tab>,
    #[serde(default)]
    pub active: usize,
    #[serde(default = "yes")]
    pub sidebar: bool,
    /// Sidebar compressa e sezioni ripiegate (assente nei file vecchi: tutto aperto).
    #[serde(default)]
    pub sidebar_ui: SidebarState,
    /// Chiave: id del pane.
    #[serde(default)]
    pub panes: HashMap<String, SavedPane>,
    #[serde(default)]
    pub names: HashMap<String, String>,
}

fn yes() -> bool {
    true
}

pub fn path() -> Option<PathBuf> {
    let base = std::env::var_os("APPDATA")?;
    Some(PathBuf::from(base).join("spritzer").join("layout.json"))
}

/// `None` se il file manca, è corrotto o non contiene workspace.
pub fn load_from(p: &Path) -> Option<Saved> {
    let text = std::fs::read(p).ok()?;
    let saved: Saved = serde_json::from_slice(&text).ok()?;
    (!saved.tabs.is_empty()).then_some(saved)
}

/// Scrittura atomica: file temporaneo nella stessa cartella + rename.
pub fn save_to(p: &Path, saved: &Saved) -> std::io::Result<()> {
    if let Some(dir) = p.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let text = serde_json::to_vec_pretty(saved).map_err(std::io::Error::other)?;
    let tmp = p.with_extension("json.tmp");
    std::fs::write(&tmp, text)?;
    std::fs::rename(tmp, p)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::layout::{Axis, Layout, PaneId};

    fn temp_file(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("spritzer-test-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir.join("layout.json")
    }

    #[test]
    fn roundtrip() {
        let p = temp_file("roundtrip");
        let mut layout = Layout::new(PaneId(1));
        layout.split(PaneId(1), Axis::Vertical, PaneId(2));
        let mut tab = Tab::new("proj".into(), layout, "C:\\proj".into());
        tab.settings.encoding = Some("windows-1250".into());
        tab.settings.file_encodings.insert("src/a.txt".into(), "utf-16le".into());
        let saved = Saved {
            v: VERSION,
            tabs: vec![tab],
            active: 0,
            sidebar: false,
            sidebar_ui: SidebarState { collapsed: true, ws_folded: false, agents_folded: true, agents_collapsed: true, hidden: false },
            panes: HashMap::from([
                ("1".into(), SavedPane { cwd: "C:\\proj".into(), ..Default::default() }),
                ("2".into(), SavedPane { cwd: "C:\\proj\\src".into(), program: Program::Chat(crate::entity::chat::Engine::Codex), chat: Some("1a-2b".into()) }),
            ]),
            names: HashMap::from([("2".into(), "agente".into())]),
        };
        save_to(&p, &saved).unwrap();
        assert!(!p.with_extension("json.tmp").exists());
        let back = load_from(&p).unwrap();
        assert_eq!(back.tabs.len(), 1);
        assert_eq!(back.tabs[0].layout.panes(), vec![PaneId(1), PaneId(2)]);
        assert_eq!((back.tabs[0].name.as_str(), back.tabs[0].cwd.as_str()), ("proj", "C:\\proj"));
        assert_eq!(back.tabs[0].settings, saved.tabs[0].settings);
        assert!(!back.sidebar);
        assert_eq!(back.sidebar_ui, saved.sidebar_ui);
        assert_eq!(back.panes, saved.panes);
        assert_eq!(back.names, saved.names);
        // Una seconda scrittura sostituisce la prima.
        save_to(&p, &Saved { sidebar: true, ..saved }).unwrap();
        assert!(load_from(&p).unwrap().sidebar);
        let _ = std::fs::remove_dir_all(p.parent().unwrap());
    }

    #[test]
    fn missing_corrupt_or_empty_file_gives_none() {
        let p = temp_file("bad");
        assert!(load_from(&p).is_none());
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, b"{ non json").unwrap();
        assert!(load_from(&p).is_none());
        std::fs::write(&p, br#"{"tabs":[]}"#).unwrap();
        assert!(load_from(&p).is_none());
        // Campi mancanti: valori predefiniti.
        let layout = serde_json::to_string(&Layout::new(PaneId(3))).unwrap();
        std::fs::write(&p, format!(r#"{{"tabs":[{{"name":"a","layout":{layout}}}],"panes":{{"3":{{"cwd":"D:\\x"}}}}}}"#)).unwrap();
        let s = load_from(&p).unwrap();
        assert!(s.sidebar);
        assert!(s.tabs[0].settings.is_empty(), "layout vecchio senza impostazioni del workspace");
        assert_eq!(s.sidebar_ui, SidebarState::default());
        assert_eq!(s.panes["3"], SavedPane { cwd: "D:\\x".into(), ..Default::default() });
        let _ = std::fs::remove_dir_all(p.parent().unwrap());
    }

    /// Layout scritto quando c'era la finestra Prompt Cleaner, con le sue impostazioni e la sua tab
    /// aperta: si riapre senza, e al salvataggio le chiavi vecchie non ci sono più.
    #[test]
    fn a_layout_saved_with_the_prompt_window_opens_without_it() {
        let p = temp_file("prompt-window");
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        let layout = serde_json::to_string(&Layout::new(PaneId(3))).unwrap();
        let old = format!(
            r#"{{"v":1,"active":0,"prompt_window":{{"open":true}},"tabs":[{{
                "name":"proj","cwd":"C:\\proj","layout":{layout},
                "docs":{{"docs":[{{"path":"Prompt-1.txt","kind":"Console"}}],"active":0}},
                "settings":{{"encoding":"windows-1250","prompt_lint_disabled":["verbi_vaghi"],
                    "prompt_notes_ignored":[{{"rule":"enfasi","text":"SUBITO"}}],
                    "budget":{{"max_prompt":2.5}},"spell_ignored":["munaciello"]}}
            }}],"panes":{{"3":{{"cwd":"C:\\proj","program":"claude"}}}}}}"#
        );
        std::fs::write(&p, old).unwrap();
        let s = load_from(&p).expect("il layout si legge");
        let tab = &s.tabs[0];
        assert_eq!((tab.name.as_str(), tab.layout.panes()), ("proj", vec![PaneId(3)]));
        assert!(tab.docs.docs.is_empty(), "nessuna tab da riaprire");
        assert_eq!(tab.settings.encoding.as_deref(), Some("windows-1250"));
        assert_eq!(tab.settings.budget.max_prompt, Some(2.5));
        assert!(tab.settings.spell_ignored.contains("munaciello"));
        assert_eq!(s.panes["3"].program, Program::Claude);
        save_to(&p, &s).unwrap();
        let text = std::fs::read_to_string(&p).unwrap();
        for key in ["prompt_window", "prompt_lint_disabled", "prompt_notes_ignored", "docs"] {
            assert!(!text.contains(key), "{key}");
        }
        let _ = std::fs::remove_dir_all(p.parent().unwrap());
    }

    /// `SavedPane` e `Program` come nella 0.2.3.
    mod v023 {
        use serde::Deserialize;

        #[derive(Debug, Default, PartialEq, Deserialize)]
        #[serde(default)]
        pub struct SavedPane {
            pub cwd: String,
            pub program: Program,
        }

        #[derive(Debug, Default, PartialEq, Deserialize)]
        #[serde(rename_all = "lowercase")]
        pub enum Program {
            #[default]
            Shell,
            GitBash,
            Claude,
            Codex,
            OpenCode,
            Copilot,
            Wsl(String),
            Sandbox,
            Template { name: String, command: String },
            Ssh(String),
            Sql(String),
            Resume { agent: String, id: String, fork: bool },
        }
    }

    fn pane(program: Program) -> SavedPane {
        SavedPane { cwd: "C:\\p".into(), program, chat: None }
    }

    #[test]
    fn programma_nuovo_leggibile_dalla_0_2_3() {
        let resume = |agent: &str| Program::Resume { agent: agent.into(), id: "s".into(), fork: false };
        for program in [Program::Chat(crate::entity::chat::Engine::Claude), resume("antigravity")] {
            let json = serde_json::to_value(pane(program.clone())).unwrap();
            assert_eq!(json["program"], "shell");
            assert_eq!(json["program_ext"], serde_json::to_value(&program).unwrap());
            let old: v023::SavedPane = serde_json::from_value(json.clone()).unwrap();
            assert_eq!(old, v023::SavedPane { cwd: "C:\\p".into(), program: v023::Program::Shell });
            assert_eq!(serde_json::from_value::<SavedPane>(json).unwrap(), pane(program));
        }
    }

    /// Il file dei messaggi è un campo in più: la 0.2.3 lo salta e tiene il resto del layout.
    #[test]
    fn file_della_chat_ignorato_dalla_0_2_3() {
        let saved = SavedPane { chat: Some("1a-2b".into()), ..pane(Program::Chat(crate::entity::chat::Engine::Claude)) };
        let json = serde_json::to_value(&saved).unwrap();
        assert_eq!(json["chat"], "1a-2b");
        let old: v023::SavedPane = serde_json::from_value(json.clone()).unwrap();
        assert_eq!(old, v023::SavedPane { cwd: "C:\\p".into(), program: v023::Program::Shell });
        assert_eq!(serde_json::from_value::<SavedPane>(json).unwrap(), saved);
    }

    /// I programmi della 0.2.3 si scrivono come prima, senza il campo aggiuntivo.
    #[test]
    fn programmi_noti_scritti_come_prima() {
        let s = || "x".to_string();
        let all = [
            Program::Shell,
            Program::GitBash,
            Program::Claude,
            Program::Codex,
            Program::OpenCode,
            Program::Copilot,
            Program::Wsl(s()),
            Program::Sandbox,
            Program::Template { name: s(), command: s() },
            Program::Ssh(s()),
            Program::Sql(s()),
            Program::Resume { agent: "codex".into(), id: s(), fork: false },
        ];
        for program in all {
            let json = serde_json::to_value(pane(program.clone())).unwrap();
            assert_eq!(json, serde_json::json!({ "cwd": "C:\\p", "program": program }));
            assert!(serde_json::from_value::<v023::SavedPane>(json.clone()).is_ok(), "{json}");
            assert_eq!(serde_json::from_value::<SavedPane>(json).unwrap(), pane(program));
        }
    }

    #[test]
    fn programma_sconosciuto_o_rotto() {
        let read = |json: &str| serde_json::from_str::<SavedPane>(json).unwrap().program;
        assert_eq!(read(r#"{"program":"codex","program_ext":{"futuro":1}}"#), Program::Codex);
        assert_eq!(read(r#"{"program":"codex","program_ext":{"chat":7}}"#), Program::Codex);
        assert_eq!(read(r#"{"program":"codex","program_ext":null}"#), Program::Codex);
        assert_eq!(read(r#"{"program":"futuro"}"#), Program::Shell);
        assert_eq!(read(r#"{"cwd":"C:\\p"}"#), Program::Shell);
        // Forma di prima del campo aggiuntivo.
        assert_eq!(read(r#"{"program":{"chat":"claude"}}"#), Program::Chat(crate::entity::chat::Engine::Claude));
        assert_eq!(read(r#"{"program":{"wsl":"Ubuntu"}}"#), Program::Wsl("Ubuntu".into()));
    }
}
