//! Bozze delle conversazioni su disco: `%LOCALAPPDATA%\spritzer\chat-drafts.json`, un solo file con
//! il testo non inviato di ogni pane conversazione. Scrittura atomica; senza bozze il file si
//! cancella; un file mancante o illeggibile vale «nessuna bozza». Modello in
//! `src/entity/chat/draft.rs`.

use crate::entity::chat::Drafts;
use serde::{Deserialize, Serialize};
use std::io;
use std::path::{Path, PathBuf};

const VERSION: u32 = 1;

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct File {
    v: u32,
    /// Chiave: id del pane, come in `layout.json`.
    panes: Drafts,
}

pub fn path() -> Option<PathBuf> {
    let base = std::env::var_os("LOCALAPPDATA").filter(|v| !v.is_empty())?;
    Some(PathBuf::from(base).join("spritzer").join("chat-drafts.json"))
}

pub fn load_from(p: &Path) -> Drafts {
    let file: File = std::fs::read(p).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    file.panes
}

pub fn save_to(p: &Path, drafts: &Drafts) -> io::Result<()> {
    if drafts.is_empty() {
        return match std::fs::remove_file(p) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        };
    }
    if let Some(dir) = p.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let text = serde_json::to_vec_pretty(&File { v: VERSION, panes: drafts.clone() }).map_err(io::Error::other)?;
    let tmp = p.with_extension("json.tmp");
    std::fs::write(&tmp, text)?;
    std::fs::rename(tmp, p)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::chat::{Draft, UserMessage};

    #[test]
    fn andata_e_ritorno_e_file_rovinato() {
        let dir = std::env::temp_dir().join(format!("spritzer-chat-drafts-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let p = dir.join("spritzer").join("chat-drafts.json");
        assert!(load_from(&p).is_empty());
        let queue = vec![UserMessage { id: "u2".into(), ..UserMessage::text("in coda") }];
        let drafts = Drafts::from([(1, Draft { text: "ciao\n«è» 😀".into(), queue: Vec::new() }), (12, Draft { text: String::new(), queue })]);
        save_to(&p, &drafts).unwrap();
        assert_eq!(load_from(&p), drafts);
        assert!(!p.with_extension("json.tmp").exists());
        save_to(&p, &Drafts::new()).unwrap();
        assert!(!p.exists(), "niente bozze, niente file");
        save_to(&p, &Drafts::new()).unwrap();
        std::fs::write(&p, "{\"v\":1,\"panes\":{\"1\":").unwrap();
        assert!(load_from(&p).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
