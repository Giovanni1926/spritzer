//! Albero di file dell'explorer come lista piatta di righe visibili: espandere una cartella
//! inserisce i figli subito dopo (lettura pigra), comprimerla li toglie.

use std::path::{Path, PathBuf};

/// Cartelle mai mostrate.
const HIDDEN: [&str; 3] = [".git", "target", "node_modules"];
/// Limite di voci lette per cartella (cartelle enormi non bloccano la UI).
const MAX_ENTRIES: usize = 5000;

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub path: PathBuf,
    pub name: String,
    pub depth: usize,
    pub dir: bool,
    pub expanded: bool,
}

#[derive(Default)]
pub struct Tree {
    pub root: PathBuf,
    pub entries: Vec<Entry>,
    /// Prima riga visibile.
    pub scroll: usize,
    pub error: Option<String>,
}

impl Tree {
    /// Imposta la cartella radice (non fa nulla se è già quella).
    pub fn set_root(&mut self, root: &Path) {
        if self.root == root && (!self.entries.is_empty() || self.error.is_some()) {
            return;
        }
        self.root = root.to_path_buf();
        self.scroll = 0;
        self.reload(&[]);
    }

    /// Rilegge la radice mantenendo espanse le cartelle che lo erano.
    pub fn refresh(&mut self) {
        let expanded: Vec<PathBuf> = self.entries.iter().filter(|e| e.expanded).map(|e| e.path.clone()).collect();
        self.reload(&expanded);
    }

    fn reload(&mut self, expanded: &[PathBuf]) {
        self.entries.clear();
        self.error = None;
        if self.root.as_os_str().is_empty() {
            self.error = Some("nessuna cartella".into());
            return;
        }
        match read_children(&self.root, 0) {
            Ok(children) => self.entries = children,
            Err(e) => {
                self.error = Some(format!("cartella non leggibile: {e}"));
                return;
            }
        }
        // Riapre le cartelle espanse in ordine (i genitori vengono prima dei figli).
        let mut i = 0;
        while i < self.entries.len() {
            if self.entries[i].dir && expanded.contains(&self.entries[i].path) {
                self.expand(i);
            }
            i += 1;
        }
        self.scroll = self.scroll.min(self.entries.len().saturating_sub(1));
    }

    /// Click su una riga: espande/comprime le cartelle. Restituisce il file se la riga è un file.
    pub fn activate(&mut self, i: usize) -> Option<PathBuf> {
        let e = self.entries.get(i)?;
        if !e.dir {
            return Some(e.path.clone());
        }
        if e.expanded {
            self.collapse(i);
        } else {
            self.expand(i);
        }
        None
    }

    fn expand(&mut self, i: usize) {
        let (path, depth) = (self.entries[i].path.clone(), self.entries[i].depth);
        let children = read_children(&path, depth + 1).unwrap_or_default();
        self.entries[i].expanded = true;
        self.entries.splice(i + 1..i + 1, children);
    }

    fn collapse(&mut self, i: usize) {
        let depth = self.entries[i].depth;
        self.entries[i].expanded = false;
        let end = self.entries[i + 1..].iter().position(|e| e.depth <= depth).map_or(self.entries.len(), |p| i + 1 + p);
        self.entries.drain(i + 1..end);
    }

    pub fn scroll_by(&mut self, rows: isize, visible: usize) {
        let max = self.entries.len().saturating_sub(visible.max(1));
        self.scroll = (self.scroll as isize + rows).clamp(0, max as isize) as usize;
    }
}

/// Figli di una cartella: prima le cartelle, poi i file, in ordine alfabetico (senza maiuscole).
fn read_children(dir: &Path, depth: usize) -> std::io::Result<Vec<Entry>> {
    let mut out: Vec<Entry> = std::fs::read_dir(dir)?
        .filter_map(|e| e.ok())
        .take(MAX_ENTRIES)
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            // file_type non segue i link: per i link a cartelle si guarda la destinazione.
            let ft = e.file_type().ok()?;
            let is_dir = ft.is_dir() || (ft.is_symlink() && e.path().is_dir());
            if is_dir && HIDDEN.contains(&name.as_str()) {
                return None;
            }
            Some(Entry { path: e.path(), name, depth, dir: is_dir, expanded: false })
        })
        .collect();
    out.sort_by(|a, b| b.dir.cmp(&a.dir).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())));
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_tree() -> PathBuf {
        let base = std::env::temp_dir().join(format!("spritzer-tree-{}-{:?}", std::process::id(), std::thread::current().id()));
        let _ = std::fs::remove_dir_all(&base);
        for d in ["b_dir/inner", "A_dir", ".git", "target", "node_modules"] {
            std::fs::create_dir_all(base.join(d)).unwrap();
        }
        for f in ["z.txt", "a.md", "B.rs", "b_dir/inner/deep.txt", "b_dir/x.txt"] {
            std::fs::write(base.join(f), "x").unwrap();
        }
        base
    }

    #[test]
    fn order_hidden_expand_collapse_refresh() {
        let base = temp_tree();
        let mut t = Tree::default();
        t.set_root(&base);
        let names: Vec<&str> = t.entries.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["A_dir", "b_dir", "a.md", "B.rs", "z.txt"]);

        assert_eq!(t.activate(1), None); // espande b_dir
        let names: Vec<&str> = t.entries.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["A_dir", "b_dir", "inner", "x.txt", "a.md", "B.rs", "z.txt"]);
        assert_eq!(t.entries[2].depth, 1);
        t.activate(2); // espande inner
        assert_eq!(t.entries[3].name, "deep.txt");
        assert_eq!(t.entries[3].depth, 2);

        std::fs::write(base.join("new.txt"), "x").unwrap();
        t.refresh();
        assert!(t.entries.iter().any(|e| e.name == "new.txt"));
        assert!(t.entries.iter().any(|e| e.name == "deep.txt"), "le cartelle espanse restano espanse");

        t.activate(1); // comprime b_dir con tutto il sottoalbero
        let names: Vec<&str> = t.entries.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["A_dir", "b_dir", "a.md", "B.rs", "new.txt", "z.txt"]);
        assert_eq!(t.activate(2), Some(base.join("a.md")));
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn missing_root_reports_error() {
        let mut t = Tree::default();
        t.set_root(Path::new("Z:\\non\\esiste\\davvero"));
        assert!(t.entries.is_empty());
        assert!(t.error.is_some());
    }
}
