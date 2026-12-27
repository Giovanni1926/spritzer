//! Fiducia nelle cartelle su disco: `%APPDATA%\spritzer\trusted-folders.json`, nei dati
//! dell'utente e mai nel progetto, che altrimenti potrebbe darsi fiducia da solo. Modello in
//! `src/entity/trust.rs`. La configurazione degli agenti non si tocca.

use crate::entity::trust::Book;
use std::io;
use std::path::{Path, PathBuf};

pub fn path() -> Option<PathBuf> {
    let base = std::env::var_os("APPDATA").map(PathBuf::from).filter(|p| p.is_absolute())?;
    Some(base.join("spritzer").join("trusted-folders.json"))
}

/// Chiave di una cartella: il percorso vero sul disco (collegamenti, giunzioni e `..` risolti,
/// maiuscole come sono scritte sul disco), senza `\\?\`. `None` se il percorso è relativo, non
/// esiste, non è una cartella o non si può risolvere: in quel caso non c'è fiducia.
///
/// Le maiuscole non si abbassano: Windows può distinguerle cartella per cartella, e due cartelle
/// diverse non devono avere la stessa chiave.
pub fn folder_key(dir: &Path) -> Option<String> {
    if !dir.is_absolute() {
        return None;
    }
    let real = std::fs::canonicalize(dir).ok().filter(|p| p.is_dir())?;
    let text = real.to_str()?;
    Some(match text.strip_prefix(r"\\?\UNC\") {
        Some(share) => format!(r"\\{share}"),
        None => text.strip_prefix(r"\\?\").unwrap_or(text).to_string(),
    })
}

fn load(file: &Path) -> Book {
    std::fs::read(file).map(|b| Book::parse(&b)).unwrap_or_default()
}

/// Risposta data per la cartella `dir`; `None` se non c'è, se il file non si legge o se la
/// cartella non si può verificare.
pub fn answer(file: Option<&Path>, dir: &Path) -> Option<bool> {
    let key = folder_key(dir)?;
    load(file?).answer(&key)
}

/// Il solo «sì»: tutto il resto è «no».
pub fn is_trusted(file: Option<&Path>, dir: &Path) -> bool {
    answer(file, dir) == Some(true)
}

/// Ricorda la risposta per la cartella `dir`. Un file rovinato si riscrive (le altre cartelle
/// verranno richieste).
pub fn set(file: Option<&Path>, dir: &Path, trusted: bool) -> io::Result<()> {
    let file = file.ok_or_else(|| io::Error::other("APPDATA"))?;
    let key = folder_key(dir).ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, dir.display().to_string()))?;
    let mut book = load(file);
    book.set(key, trusted);
    if let Some(parent) = file.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let text = serde_json::to_vec_pretty(&book).map_err(io::Error::other)?;
    let tmp = file.with_extension(format!("{}.tmp", std::process::id()));
    std::fs::write(&tmp, text)?;
    std::fs::rename(tmp, file)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Cartella temporanea di un test, con dentro il progetto e il file delle risposte.
    fn temp(name: &str) -> (PathBuf, PathBuf, PathBuf) {
        let root = std::env::temp_dir().join(format!("spritzer-trust-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let project = root.join("Progetto");
        std::fs::create_dir_all(project.join("sotto")).unwrap();
        let file = root.join("dati").join("spritzer").join("trusted-folders.json");
        (root, project, file)
    }

    #[test]
    fn di_default_no_e_si_ricorda_la_risposta() {
        let (root, project, file) = temp("base");
        let f = Some(file.as_path());
        assert_eq!(answer(f, &project), None);
        assert!(!is_trusted(f, &project));
        set(f, &project, false).unwrap();
        assert_eq!((answer(f, &project), is_trusted(f, &project)), (Some(false), false));
        set(f, &project, true).unwrap();
        assert!(is_trusted(f, &project), "si può cambiare idea");
        assert!(!is_trusted(f, &project.join("sotto")), "le sottocartelle no");
        assert!(!is_trusted(f, &root), "quelle che la contengono no");
        assert!(!is_trusted(None, &project));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn scritture_diverse_della_stessa_cartella() {
        let (root, project, file) = temp("forme");
        let f = Some(file.as_path());
        set(f, &project, true).unwrap();
        let text = project.to_str().unwrap();
        for same in [
            text.to_uppercase(),
            text.to_lowercase(),
            format!("{text}\\"),
            format!("{text}\\sotto\\.."),
            text.replace('\\', "/"),
            std::fs::canonicalize(&project).unwrap().display().to_string(),
        ] {
            assert!(is_trusted(f, Path::new(&same)), "{same}");
        }
        assert!(!folder_key(&project).unwrap().starts_with(r"\\?\"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn un_collegamento_vale_per_dove_porta() {
        let (root, project, file) = temp("giunzione");
        let f = Some(file.as_path());
        let other = root.join("altrove");
        std::fs::create_dir_all(&other).unwrap();
        let link = root.join("giunzione");
        // Le giunzioni non chiedono permessi particolari, a differenza dei collegamenti simbolici.
        let made = std::process::Command::new("cmd").args(["/c", "mklink", "/J"]).arg(&link).arg(&project).output().unwrap();
        assert!(made.status.success(), "{}", String::from_utf8_lossy(&made.stdout));
        set(f, &link, true).unwrap();
        assert!(is_trusted(f, &project) && is_trusted(f, &link));
        // La giunzione viene spostata su un'altra cartella: la fiducia non la segue.
        std::fs::remove_dir(&link).unwrap();
        std::process::Command::new("cmd").args(["/c", "mklink", "/J"]).arg(&link).arg(&other).output().unwrap();
        assert!(!is_trusted(f, &link));
        let _ = std::fs::remove_dir(&link);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn percorsi_non_verificabili_e_file_illeggibile() {
        let (root, project, file) = temp("errori");
        let f = Some(file.as_path());
        for bad in ["", ".", "Progetto", "C:", r"C:\spritzer-non-esiste-253"] {
            assert_eq!(folder_key(Path::new(bad)), None, "{bad}");
        }
        assert!(set(f, Path::new("."), true).is_err() && set(None, &project, true).is_err());
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, "{\"v\":1,\"folders\":{").unwrap();
        assert!(!is_trusted(f, &project), "file rovinato");
        set(f, &project, true).unwrap();
        assert!(is_trusted(f, &project));
        std::fs::remove_file(&file).unwrap();
        std::fs::create_dir(&file).unwrap();
        assert!(!is_trusted(f, &project), "file che non si legge");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Un file delle risposte messo nel progetto non conta: si legge solo quello dell'utente.
    #[test]
    fn il_progetto_non_si_da_fiducia_da_solo() {
        let (root, project, file) = temp("progetto");
        let inside = project.join("trusted-folders.json");
        set(Some(&inside), &project, true).unwrap();
        assert!(!is_trusted(Some(&file), &project));
        let _ = std::fs::remove_dir_all(&root);
    }
}
