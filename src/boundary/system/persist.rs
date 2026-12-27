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
    pub program: Program,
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
                ("1".into(), SavedPane { cwd: "C:\\proj".into(), program: Program::Shell }),
                ("2".into(), SavedPane { cwd: "C:\\proj\\src".into(), program: Program::Chat(crate::entity::chat::Engine::Codex) }),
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
        assert_eq!(s.panes["3"], SavedPane { cwd: "D:\\x".into(), program: Program::Shell });
        let _ = std::fs::remove_dir_all(p.parent().unwrap());
    }
}
