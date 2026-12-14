//! Documento aperto nell'explorer e legato a un workspace: quale file e con quale vista, per
//! richiuderlo e riaprirlo al cambio di workspace. Solo logica pura sui percorsi.

use std::path::{Path, PathBuf};

/// Vista con cui il documento è aperto.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DocKind {
    /// Editor di testo (sorgente).
    Edit,
    /// Editor con anteprima affiancata.
    Split,
    /// Solo anteprima (Markdown).
    Preview,
    /// Modulo dell'API explorer (`.http`).
    Form,
    /// Visualizzatore di immagini.
    Image,
    /// Diff di un file toccato.
    Diff,
}

/// Il file mostrato e la vista.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpenDoc {
    pub path: PathBuf,
    pub kind: DocKind,
}

/// Forma normalizzata per il confronto: niente prefisso `\\?\`, separatori `\`, senza `\` finale,
/// minuscola (i file system di Windows non distinguono le maiuscole).
fn norm(p: &Path) -> String {
    let s = p.to_string_lossy();
    s.trim_start_matches(r"\\?\").replace('/', "\\").trim_end_matches('\\').to_lowercase()
}

/// `path` sta dentro `root` (o è `root`)? Una radice vuota non contiene nulla.
pub fn path_within(root: &Path, path: &Path) -> bool {
    let root = norm(root);
    if root.is_empty() {
        return false;
    }
    let path = norm(path);
    path == root || path.strip_prefix(&root).is_some_and(|rest| rest.starts_with('\\'))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn within(root: &str, path: &str) -> bool {
        path_within(Path::new(root), Path::new(path))
    }

    #[test]
    fn dentro_la_cartella() {
        assert!(within(r"C:\Work\App", r"C:\Work\App\src\main.rs"));
        assert!(within(r"C:\Work\App", r"c:/work/app/README.md"));
        assert!(within(r"C:\Work\App\", r"C:\Work\App\a.txt"));
        assert!(within(r"\\?\C:\Work\App", r"C:\work\app\a.txt"));
        assert!(within(r"C:\Work\App", r"C:\Work\App"));
    }

    #[test]
    fn fuori_dalla_cartella() {
        assert!(!within(r"C:\Work\App", r"C:\Work\App2\a.txt"));
        assert!(!within(r"C:\Work\App", r"C:\Work\a.txt"));
        assert!(!within(r"C:\Work\App", r"D:\Work\App\a.txt"));
        assert!(!within("", r"C:\Work\App\a.txt"));
    }
}
