//! Libreria dei prompt riutilizzabili per workspace (modello in
//! `src/entity/prompt/snippets.rs`): un file per workspace in
//! `%LOCALAPPDATA%\spritzer\prompt-snippets\<hash16>.json`, dove `hash16` è il prefisso dello
//! SHA-256 della cartella normalizzata del workspace ([`folder_key`]). Scrittura atomica
//! (`.json.tmp` + rename). File mancante o corrotto = libreria vuota.

use crate::entity::prompt::snippets::{SnippetLibrary, VERSION};
use crate::entity::session_groups::folder_key;
use sha2::{Digest, Sha256};
use std::io;
use std::path::{Path, PathBuf};

/// Cartella delle librerie (`None` se `%LOCALAPPDATA%` non c'è); creata al salvataggio.
pub fn dir() -> Option<PathBuf> {
    let base = std::env::var_os("LOCALAPPDATA").filter(|v| !v.is_empty())?;
    Some(PathBuf::from(base).join("spritzer").join("prompt-snippets"))
}

/// Nome del file della libreria di un workspace.
pub fn file_name(root: &str) -> String {
    let digest = Sha256::digest(folder_key(root).as_bytes());
    let mut name = String::with_capacity(21);
    for b in &digest[..8] {
        use std::fmt::Write as _;
        let _ = write!(name, "{b:02x}");
    }
    name.push_str(".json");
    name
}

/// Percorso della libreria di un workspace dentro la cartella `dir`.
pub fn path_in(dir: &Path, root: &str) -> PathBuf {
    dir.join(file_name(root))
}

/// Percorso della libreria di un workspace nella cartella dell'app.
pub fn path(root: &str) -> Option<PathBuf> {
    Some(path_in(&dir()?, root))
}

/// Libreria salvata in `p`; vuota se il file manca o è corrotto.
pub fn load_from(p: &Path) -> SnippetLibrary {
    std::fs::read(p).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

/// Come [`load_from`], ma distingue il file assente (libreria vuota) da quello che non si può
/// leggere o capire, o scritto da una versione più nuova: in quel caso non va sovrascritto.
pub fn read_from(p: &Path) -> io::Result<SnippetLibrary> {
    let bytes = match std::fs::read(p) {
        Ok(b) => b,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(SnippetLibrary::new()),
        Err(e) => return Err(e),
    };
    let lib: SnippetLibrary = serde_json::from_slice(&bytes).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    if lib.v > VERSION {
        return Err(io::Error::new(io::ErrorKind::InvalidData, format!("versione {} non supportata", lib.v)));
    }
    Ok(lib)
}

/// Scrittura atomica: file temporaneo nella stessa cartella + rename. Scrive sempre la versione
/// corrente del formato.
pub fn save_to(p: &Path, lib: &SnippetLibrary) -> io::Result<()> {
    if let Some(dir) = p.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let lib = SnippetLibrary { v: VERSION, snippets: lib.snippets.clone() };
    let text = serde_json::to_vec_pretty(&lib).map_err(io::Error::other)?;
    let tmp = p.with_extension("json.tmp");
    std::fs::write(&tmp, text)?;
    std::fs::rename(tmp, p)
}

/// Libreria del workspace `root` (la cartella del workspace); vuota se manca il file.
pub fn load(root: &str) -> SnippetLibrary {
    path(root).map(|p| load_from(&p)).unwrap_or_default()
}

/// Salva la libreria del workspace `root`.
pub fn save(root: &str, lib: &SnippetLibrary) -> io::Result<()> {
    match path(root) {
        Some(p) => save_to(&p, lib),
        None => Err(io::Error::other("LOCALAPPDATA non impostata")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("spritzer-snippets-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    fn sample() -> SnippetLibrary {
        let mut lib = SnippetLibrary::new();
        lib.create("Riepilogo", "Riassumi {{file}} modificato in {{branch}}").unwrap();
        lib.create("Bug", "Correggi {{bug}} con un test").unwrap();
        lib
    }

    #[test]
    fn file_names_follow_normalized_workspace() {
        let a = file_name(r"C:\Work\Proj");
        assert_eq!(a, file_name("c:/work/proj/"), "stesso workspace con altre barre e maiuscole");
        assert_eq!(a, file_name(r"\\?\C:\Work\Proj"));
        assert_ne!(a, file_name(r"C:\Work\Altro"));
        assert_eq!(a.len(), 21);
        assert!(a.ends_with(".json") && a[..16].chars().all(|c| c.is_ascii_hexdigit()));
    }

    #[test]
    fn roundtrip_on_disk() {
        let dir = temp_dir("roundtrip");
        let p = path_in(&dir, r"C:\Proj");
        let lib = sample();
        save_to(&p, &lib).unwrap();
        assert!(p.exists());
        assert!(!p.with_extension("json.tmp").exists(), "il temporaneo sparisce col rename");
        let back = load_from(&p);
        assert_eq!(back.v, VERSION);
        assert_eq!(back, lib);
        let text = std::fs::read_to_string(&p).unwrap();
        assert!(text.contains(r#""v": 1"#) && text.contains("{{file}}"), "{text}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn libraries_are_separate_per_workspace() {
        let dir = temp_dir("workspaces");
        let pa = path_in(&dir, r"C:\Work\A");
        let pb = path_in(&dir, r"C:\Work\B");
        assert_ne!(pa, pb);
        let mut a = SnippetLibrary::new();
        a.create("Solo A", "testo A").unwrap();
        let mut b = SnippetLibrary::new();
        b.create("Solo B", "testo B").unwrap();
        save_to(&pa, &a).unwrap();
        save_to(&pb, &b).unwrap();
        assert_eq!(load_from(&pa), a);
        assert_eq!(load_from(&pb), b);
        assert!(load_from(&path_in(&dir, r"C:\Work\C")).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn read_tells_missing_from_unreadable() {
        let dir = temp_dir("read");
        let p = path_in(&dir, r"C:\Proj");
        assert!(read_from(&p).unwrap().is_empty());
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(&p, b"{ non json").unwrap();
        assert!(read_from(&p).is_err());
        std::fs::write(&p, br#"{"v":99,"snippets":[]}"#).unwrap();
        assert!(read_from(&p).is_err());
        save_to(&p, &sample()).unwrap();
        assert_eq!(read_from(&p).unwrap(), sample());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn missing_or_corrupt_file_gives_empty_library() {
        let dir = temp_dir("bad");
        let p = path_in(&dir, r"C:\Proj");
        assert_eq!(load_from(&p), SnippetLibrary::default());
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(&p, b"{ non json").unwrap();
        assert_eq!(load_from(&p), SnippetLibrary::default());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
