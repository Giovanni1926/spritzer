//! Gruppi delle sessioni (modello in `src/entity/session_groups.rs`) salvati in
//! `%APPDATA%\spritzer\sessions.json`, accanto a `layout.json`. File a parte: il layout si riscrive
//! spesso e non deve conoscere le sessioni.

use crate::entity::session_groups::{SessionGroups, VERSION};
use std::path::{Path, PathBuf};

pub fn path() -> Option<PathBuf> {
    let base = std::env::var_os("APPDATA")?;
    Some(PathBuf::from(base).join("spritzer").join("sessions.json"))
}

/// Gruppi salvati; vuoti se il file manca o è corrotto.
pub fn load_from(p: &Path) -> SessionGroups {
    std::fs::read(p).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

/// Scrittura atomica: file temporaneo nella stessa cartella + rename.
pub fn save_to(p: &Path, g: &SessionGroups) -> std::io::Result<()> {
    if let Some(dir) = p.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let g = SessionGroups { v: VERSION, ..g.clone() };
    let text = serde_json::to_vec_pretty(&g).map_err(std::io::Error::other)?;
    let tmp = p.with_extension("json.tmp");
    std::fs::write(&tmp, text)?;
    std::fs::rename(tmp, p)
}

pub fn load() -> SessionGroups {
    path().map(|p| load_from(&p)).unwrap_or_default()
}

pub fn save(g: &SessionGroups) -> std::io::Result<()> {
    match path() {
        Some(p) => save_to(&p, g),
        None => Err(std::io::Error::other("APPDATA non impostata")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_file(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("spritzer-test-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir.join("sessions.json")
    }

    #[test]
    fn roundtrip() {
        let p = temp_file("session-groups");
        let mut g = SessionGroups::default();
        g.edit(r"C:\Proj", |f| {
            f.create("Bug").unwrap();
            f.assign("claude:a", "Bug");
        });
        save_to(&p, &g).unwrap();
        assert!(!p.with_extension("json.tmp").exists());
        let back = load_from(&p);
        assert_eq!(back.v, VERSION);
        assert_eq!(back.folders, g.folders);
        assert_eq!(back.folder("c:/proj").group_of("claude:a"), Some(0));
        let _ = std::fs::remove_dir_all(p.parent().unwrap());
    }

    #[test]
    fn missing_or_corrupt_file_gives_empty() {
        let p = temp_file("session-groups-bad");
        assert_eq!(load_from(&p), SessionGroups::default());
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, b"{ non json").unwrap();
        assert_eq!(load_from(&p), SessionGroups::default());
        let _ = std::fs::remove_dir_all(p.parent().unwrap());
    }
}
