//! Resti del modello NLI locale delle versioni di prima (#276): i pesi scaricati si cancellano.

use std::fs;
use std::io;
use std::path::Path;

#[cfg(test)]
mod eval;

/// Cancella `%LOCALAPPDATA%\spritzer\prose\` in sottofondo: all'avvio non si aspetta e un errore
/// non conta (si riprova al prossimo).
pub fn forget_downloaded_model() {
    let Some(base) = std::env::var_os("LOCALAPPDATA").filter(|v| !v.is_empty()) else { return };
    let _ = std::thread::Builder::new()
        .name("prose-cleanup".into())
        .spawn(move || remove_downloaded_model(Path::new(&base)));
}

/// Cancella `<base>\spritzer\prose\` con quello che contiene; `true` se non c'era o non c'è più una
/// cartella da togliere. Se `prose` è un collegamento, una giunzione o un file non si tocca; quelli
/// dentro si tolgono senza seguirli (`remove_dir_all`).
fn remove_downloaded_model(base: &Path) -> bool {
    let dir = base.join("spritzer").join("prose");
    match fs::symlink_metadata(&dir) {
        // Per un collegamento o una giunzione `is_dir` è falso.
        Ok(m) if m.is_dir() => fs::remove_dir_all(&dir).is_ok(),
        Ok(_) => false,
        Err(e) => e.kind() == io::ErrorKind::NotFound,
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::process::Command;

    use super::*;

    /// Cartella temporanea che fa da `%LOCALAPPDATA%`.
    struct Base(PathBuf);

    impl Base {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("spritzer-prose-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        fn file(&self, path: &str) -> PathBuf {
            let path = self.0.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, "x").unwrap();
            path
        }

        /// Giunzione `link` verso `target`, entrambi dentro la base.
        fn junction(&self, link: &str, target: &str) {
            let native = |p: &str| self.0.join(p.replace('/', "\\"));
            fs::create_dir_all(native(link).parent().unwrap()).unwrap();
            let made = Command::new("cmd").args(["/C", "mklink", "/J"]).arg(native(link)).arg(native(target)).output().unwrap();
            assert!(made.status.success(), "{made:?}");
        }
    }

    impl Drop for Base {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn the_downloaded_model_goes_away_and_nothing_else() {
        let base = Base::new("toglie");
        base.file("spritzer/prose/smallmonk-nli-v6/model.safetensors");
        base.file("spritzer/prose/smallmonk-nli-v6/.ready");
        let kept = [base.file("spritzer/hook.log"), base.file("spritzer/glossary/a.json"), base.file("prose/altro.txt")];
        assert!(remove_downloaded_model(&base.0));
        assert!(!base.0.join("spritzer/prose").exists());
        assert!(kept.iter().all(|f| f.is_file()));
        // La seconda volta non c'è niente da fare.
        assert!(remove_downloaded_model(&base.0));
    }

    #[test]
    fn links_are_not_followed() {
        let base = Base::new("giunzioni");
        let outside = base.file("fuori/importante.txt");
        // Una giunzione dentro la cartella si toglie, quello a cui porta resta.
        base.junction("spritzer/prose/modello/collegata", "fuori");
        assert!(remove_downloaded_model(&base.0));
        assert!(outside.is_file() && !base.0.join("spritzer/prose").exists());
        // La cartella stessa sostituita da una giunzione non si tocca.
        base.junction("spritzer/prose", "fuori");
        assert!(!remove_downloaded_model(&base.0));
        assert!(outside.is_file() && base.0.join("spritzer/prose/importante.txt").is_file());
    }

    #[test]
    fn a_file_or_a_missing_base_is_left_alone() {
        let base = Base::new("file");
        let file = base.file("spritzer/prose");
        assert!(!remove_downloaded_model(&base.0));
        assert!(file.is_file());
        assert!(remove_downloaded_model(&base.0.join("non-esiste")));
    }
}
