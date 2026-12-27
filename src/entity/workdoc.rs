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
    /// Visualizzatore PDF a pagine, in sola lettura.
    Pdf,
    /// Diff di un file toccato.
    Diff,
    /// Console momentanea (REST, SOAP o SQL, `crate::entity::console`): `path` è il suo percorso
    /// virtuale, che non esiste sul disco; si riprende fra le console tenute in memoria.
    Console,
}

/// Posizione di lettura del documento: scorrimenti in DIP e caret/selezione (editor) come
/// (riga, colonna). Si ricorda con il file e si rimette alla riapertura; i valori fuori misura
/// si limitano al contenuto reale al primo disegno (scorrimenti) o con [`clamp_pos`] (caret).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ViewState {
    /// Scorrimento verticale dell'editor, dell'immagine o del diff.
    pub scroll_y: f32,
    /// Scorrimento orizzontale dell'editor o dell'immagine.
    pub scroll_x: f32,
    /// Scorrimento dell'anteprima Markdown.
    pub preview_y: f32,
    /// Caret dell'editor (riga, colonna in byte).
    pub cursor: (usize, usize),
    /// Altro capo della selezione (= `cursor` senza selezione).
    pub anchor: (usize, usize),
    /// Pagina visibile del PDF (0-based), con lo scorrimento in DIP.
    pub page: usize,
}

/// Il file mostrato, la vista e dove si stava leggendo.
#[derive(Clone, Debug, PartialEq)]
pub struct OpenDoc {
    pub path: PathBuf,
    pub kind: DocKind,
    pub view: ViewState,
}

/// Porta (riga, colonna in byte) dentro un testo di cui si conoscono le lunghezze delle righe (in
/// byte): riga all'ultima esistente, colonna alla fine di quella riga.
pub fn clamp_pos(pos: (usize, usize), line_lens: &[usize]) -> (usize, usize) {
    let Some(last) = line_lens.len().checked_sub(1) else { return (0, 0) };
    let line = pos.0.min(last);
    (line, pos.1.min(line_lens[line]))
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
    fn caret_ricordato_si_limita_al_testo() {
        assert_eq!(clamp_pos((2, 3), &[5, 5, 5]), (2, 3));
        assert_eq!(clamp_pos((9, 9), &[5, 2, 4]), (2, 4));
        assert_eq!(clamp_pos((1, 9), &[5, 2, 4]), (1, 2));
        assert_eq!(clamp_pos((3, 1), &[]), (0, 0));
    }

    #[test]
    fn fuori_dalla_cartella() {
        assert!(!within(r"C:\Work\App", r"C:\Work\App2\a.txt"));
        assert!(!within(r"C:\Work\App", r"C:\Work\a.txt"));
        assert!(!within(r"C:\Work\App", r"D:\Work\App\a.txt"));
        assert!(!within("", r"C:\Work\App\a.txt"));
    }
}
