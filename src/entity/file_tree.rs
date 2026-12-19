//! Albero di file dell'explorer come lista piatta di righe visibili: espandere una cartella
//! inserisce i figli subito dopo (lettura pigra), comprimerla li toglie. L'albero tiene anche la
//! selezione (una o più voci, stile Esplora risorse): contiene solo righe visibili, quindi le voci
//! sparite dal disco o nascoste da una cartella chiusa ne escono da sole.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// Cartelle mai mostrate.
pub const HIDDEN: [&str; 3] = [".git", "target", "node_modules"];
/// Limite di voci lette per cartella (cartelle enormi non bloccano la UI).
const MAX_ENTRIES: usize = 5000;
/// Limite di righe totali raggiunto il quale «Espandi tutto» smette di aprire cartelle.
const MAX_EXPAND_ALL: usize = 20_000;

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
    /// Voci selezionate (sempre righe di `entries`).
    selected: HashSet<PathBuf>,
    /// Voce attiva: l'ultima cliccata, da cui parte l'intervallo di Shift+click.
    active: Option<PathBuf>,
}

impl Tree {
    /// Svuota l'albero (nessun workspace aperto).
    pub fn clear(&mut self) {
        self.root = PathBuf::new();
        self.entries.clear();
        self.scroll = 0;
        self.error = None;
        self.clear_selection();
    }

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
        self.prune_selection();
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
        self.prune_selection();
    }

    pub fn scroll_by(&mut self, rows: isize, visible: usize) {
        let max = self.entries.len().saturating_sub(visible.max(1));
        self.scroll = (self.scroll as isize + rows).clamp(0, max as isize) as usize;
    }

    // ---------- operazioni su file e cartelle ----------

    /// Crea un file vuoto `dir/name`. Errore se il nome non è valido o se esiste già.
    pub fn create_file(&mut self, dir: &Path, name: &str) -> Result<PathBuf, String> {
        let name = valid_name(name)?;
        let path = dir.join(name);
        std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .map_err(|e| crate::entity::i18n::fill("Impossibile creare il file:\n{}", &[&e.to_string()]))?;
        self.refresh();
        self.expand_path(dir);
        Ok(path)
    }

    /// Crea la cartella `dir/name` e la espande. Errore se il nome non è valido o se esiste già.
    pub fn create_dir(&mut self, dir: &Path, name: &str) -> Result<PathBuf, String> {
        let name = valid_name(name)?;
        let path = dir.join(name);
        std::fs::create_dir(&path).map_err(|e| crate::entity::i18n::fill("Impossibile creare la cartella:\n{}", &[&e.to_string()]))?;
        self.refresh();
        self.expand_path(dir);
        self.expand_path(&path);
        Ok(path)
    }

    /// Rinomina `path` dentro la stessa cartella. Errore se il nome non è valido o se la
    /// destinazione esiste (a parte il cambio di sole maiuscole/minuscole).
    pub fn rename(&mut self, path: &Path, name: &str) -> Result<PathBuf, String> {
        let name = valid_name(name)?;
        let parent = path.parent().ok_or("cartella sconosciuta")?;
        let target = parent.join(name);
        let same = target.to_string_lossy().to_lowercase() == path.to_string_lossy().to_lowercase();
        if target.as_path() != path && !same && target.exists() {
            return Err(crate::entity::i18n::fill("Esiste già «{}».", &[name]));
        }
        std::fs::rename(path, &target).map_err(|e| crate::entity::i18n::fill("Impossibile rinominare:\n{}", &[&e.to_string()]))?;
        self.refresh();
        Ok(target)
    }

    /// Elimina `path`; le cartelle con tutto il loro contenuto.
    pub fn delete(&mut self, path: &Path) -> Result<(), String> {
        let meta = std::fs::symlink_metadata(path).map_err(|e| crate::entity::i18n::fill("Impossibile eliminare:\n{}", &[&e.to_string()]))?;
        let r = if meta.is_dir() { std::fs::remove_dir_all(path) } else { std::fs::remove_file(path) };
        r.map_err(|e| crate::entity::i18n::fill("Impossibile eliminare:\n{}", &[&e.to_string()]))?;
        self.refresh();
        Ok(())
    }

    /// Vero se fra i percorsi toccati (creati, eliminati, rinominati) ce n'è uno in una cartella
    /// visibile: la radice o una cartella espansa. Le modifiche nelle cartelle chiuse non
    /// cambiano le righe mostrate.
    pub fn affected(&self, paths: &[PathBuf]) -> bool {
        if self.root.as_os_str().is_empty() {
            return false;
        }
        paths.iter().any(|p| {
            p.parent().is_some_and(|parent| parent == self.root || self.entries.iter().any(|e| e.expanded && e.path == parent))
        })
    }

    /// Espande la cartella `path` se è già nell'albero ed è chiusa.
    pub fn expand_path(&mut self, path: &Path) {
        if let Some(i) = self.entries.iter().position(|e| e.path == path && e.dir && !e.expanded) {
            self.expand(i);
        }
    }

    /// Espande ricorsivamente tutte le cartelle sotto la radice (le `HIDDEN` non compaiono mai
    /// nell'albero, quindi restano escluse). Si ferma quando l'albero raggiunge `MAX_EXPAND_ALL`
    /// righe, per non bloccare la UI su alberi enormi.
    pub fn expand_all(&mut self) {
        let mut i = 0;
        while i < self.entries.len() && self.entries.len() < MAX_EXPAND_ALL {
            if self.entries[i].dir && !self.entries[i].expanded {
                self.expand(i);
            }
            i += 1;
        }
    }

    /// Comprime tutte le cartelle: restano le righe della radice; scorrimento in cima.
    pub fn collapse_all(&mut self) {
        self.entries.retain(|e| e.depth == 0);
        for e in &mut self.entries {
            e.expanded = false;
        }
        self.scroll = 0;
        self.prune_selection();
    }

    /// Rende visibile `path`: espande le cartelle antenate e restituisce l'indice della riga.
    /// `None` se `path` è fuori dalla radice o non è raggiungibile (es. dentro una cartella nascosta).
    pub fn reveal(&mut self, path: &Path) -> Option<usize> {
        let rel = path.strip_prefix(&self.root).ok()?;
        let mut cur = self.root.clone();
        let mut comps: Vec<_> = rel.components().collect();
        comps.pop();
        for c in comps {
            cur.push(c);
            self.expand_path(&cur);
        }
        self.entries.iter().position(|e| e.path == path)
    }

    // ---------- selezione ----------

    /// Click semplice sulla riga `i`: la selezione diventa solo quella voce, che è anche attiva.
    pub fn select_only(&mut self, i: usize) {
        let Some(p) = self.entries.get(i).map(|e| e.path.clone()) else { return };
        self.selected.clear();
        self.selected.insert(p.clone());
        self.active = Some(p);
    }

    /// Come [`Tree::select_only`] per percorso; niente se `path` non è una riga dell'albero.
    pub fn select_path(&mut self, path: &Path) {
        if let Some(i) = self.entries.iter().position(|e| e.path == path) {
            self.select_only(i);
        }
    }

    /// Ctrl+click sulla riga `i`: la aggiunge o la toglie dalla selezione; diventa la voce attiva.
    pub fn toggle_selected(&mut self, i: usize) {
        let Some(p) = self.entries.get(i).map(|e| e.path.clone()) else { return };
        if !self.selected.remove(&p) {
            self.selected.insert(p.clone());
        }
        self.active = Some(p);
    }

    /// Shift+click sulla riga `i`: seleziona le righe dalla voce attiva a `i` (in su o in giù).
    /// Con `add` (Ctrl+Shift) l'intervallo si aggiunge alla selezione, altrimenti la sostituisce.
    /// La voce attiva resta quella di partenza; senza voce attiva vale come click semplice.
    pub fn extend_selection(&mut self, i: usize, add: bool) {
        if i >= self.entries.len() {
            return;
        }
        let Some(a) = self.active.as_ref().and_then(|a| self.entries.iter().position(|e| &e.path == a)) else {
            self.select_only(i);
            return;
        };
        if !add {
            self.selected.clear();
        }
        let (lo, hi) = (a.min(i), a.max(i));
        self.selected.extend(self.entries[lo..=hi].iter().map(|e| e.path.clone()));
    }

    /// Ctrl+A: seleziona tutte le righe (la voce attiva non cambia; se non c'è diventa la prima).
    pub fn select_all(&mut self) {
        self.selected = self.entries.iter().map(|e| e.path.clone()).collect();
        if self.active.is_none() {
            self.active = self.entries.first().map(|e| e.path.clone());
        }
    }

    /// Esc o click nel vuoto: nessuna voce selezionata né attiva.
    pub fn clear_selection(&mut self) {
        self.selected.clear();
        self.active = None;
    }

    pub fn is_selected(&self, path: &Path) -> bool {
        self.selected.contains(path)
    }

    /// Voce attiva (l'ultima cliccata).
    pub fn active(&self) -> Option<&Path> {
        self.active.as_deref()
    }

    /// Voci selezionate nell'ordine delle righe.
    pub fn selection(&self) -> Vec<PathBuf> {
        if self.selected.is_empty() {
            return Vec::new();
        }
        self.entries.iter().filter(|e| self.selected.contains(&e.path)).map(|e| e.path.clone()).collect()
    }

    pub fn selection_len(&self) -> usize {
        self.selected.len()
    }

    /// Aggiunge `path` alla selezione (e lo rende attivo con `active`) se è una riga dell'albero:
    /// una voce selezionata spostata resta selezionata nella posizione nuova.
    pub fn add_selected(&mut self, path: &Path, active: bool) {
        if self.entries.iter().any(|e| e.path == path) {
            self.selected.insert(path.to_path_buf());
            if active {
                self.active = Some(path.to_path_buf());
            }
        }
    }

    /// Toglie dalla selezione le voci che non sono più righe dell'albero (sparite dal disco,
    /// rinominate fuori da Spritzer, dentro una cartella chiusa).
    fn prune_selection(&mut self) {
        if self.selected.is_empty() && self.active.is_none() {
            return;
        }
        let rows: HashSet<&Path> = self.entries.iter().map(|e| e.path.as_path()).collect();
        self.selected.retain(|p| rows.contains(p.as_path()));
        if self.active.as_deref().is_some_and(|a| !rows.contains(a)) {
            self.active = None;
        }
    }
}

/// Nome di file/cartella valido (solo nome, niente percorso): restituisce il nome senza spazi
/// ai lati.
pub fn valid_name(name: &str) -> Result<&str, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("Il nome è vuoto.".into());
    }
    if name == "." || name == ".." {
        return Err("Nome non valido.".into());
    }
    if let Some(c) = name.chars().find(|&c| matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') || (c as u32) < 0x20) {
        return Err(crate::entity::i18n::fill("Il nome non può contenere «{}».", &[&c.to_string()]));
    }
    if name.ends_with([' ', '.']) {
        return Err("Il nome non può finire con uno spazio o un punto.".into());
    }
    let stem = name.split('.').next().unwrap_or_default().to_ascii_uppercase();
    let reserved = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (stem.len() == 4
            && (stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.as_bytes()[3].is_ascii_digit()
            && stem.as_bytes()[3] != b'0');
    if reserved {
        return Err(crate::entity::i18n::fill("«{}» è un nome riservato di Windows.", &[name]));
    }
    Ok(name)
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

        // Solo le cartelle visibili (radice ed espanse) contano.
        assert!(t.affected(&[base.join("altro.txt")]));
        assert!(t.affected(&[base.join("b_dir").join("inner").join("nuovo.txt")]));
        assert!(!t.affected(&[base.join("A_dir").join("x.txt")]), "A_dir è chiusa");
        assert!(!t.affected(&[base.join("..").join("fuori.txt")]));

        t.activate(1); // comprime b_dir con tutto il sottoalbero
        let names: Vec<&str> = t.entries.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["A_dir", "b_dir", "a.md", "B.rs", "new.txt", "z.txt"]);
        assert_eq!(t.activate(2), Some(base.join("a.md")));
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn expand_all_collapse_all_reveal() {
        let base = temp_tree();
        std::fs::write(base.join("node_modules").join("m.js"), "x").unwrap();
        let mut t = Tree::default();
        t.set_root(&base);
        t.expand_all();
        let names: Vec<&str> = t.entries.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["A_dir", "b_dir", "inner", "deep.txt", "x.txt", "a.md", "B.rs", "z.txt"]);
        assert!(!names.contains(&"node_modules") && !names.contains(&"m.js"));
        t.scroll = 3;
        t.collapse_all();
        let names: Vec<&str> = t.entries.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["A_dir", "b_dir", "a.md", "B.rs", "z.txt"]);
        assert!(t.entries.iter().all(|e| !e.expanded));
        assert_eq!(t.scroll, 0);
        let deep = base.join("b_dir").join("inner").join("deep.txt");
        assert_eq!(t.reveal(&deep), Some(3));
        assert_eq!(t.entries[3].path, deep);
        assert_eq!(t.reveal(Path::new("Z:\\fuori\\x.txt")), None);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn missing_root_reports_error() {
        let mut t = Tree::default();
        t.set_root(Path::new("Z:\\non\\esiste\\davvero"));
        assert!(t.entries.is_empty());
        assert!(t.error.is_some());
    }

    #[test]
    fn create_rename_delete() {
        let base = temp_tree();
        let mut t = Tree::default();
        t.set_root(&base);
        let f = t.create_file(&base, " nuovo.txt ").unwrap();
        assert_eq!(f, base.join("nuovo.txt"));
        assert!(t.entries.iter().any(|e| e.name == "nuovo.txt"));
        // Nomi non validi o già esistenti: rifiutati.
        assert!(t.create_file(&base, "a/b.txt").is_err());
        assert!(t.create_file(&base, "nuovo.txt").is_err());
        assert!(t.create_file(&base, "CON").is_err());
        assert!(t.create_file(&base, "x.").is_err());
        let d = t.create_dir(&base, "nuova").unwrap();
        assert!(d.is_dir());
        assert!(t.entries.iter().any(|e| e.name == "nuova" && e.expanded), "la cartella nuova si espande");
        // Dentro una cartella espansa.
        let inner = t.create_file(&d, "dentro.txt").unwrap();
        assert!(t.entries.iter().any(|e| e.name == "dentro.txt"));
        let r = t.rename(&inner, "rinominato.txt").unwrap();
        assert_eq!(r, d.join("rinominato.txt"));
        assert!(r.exists() && !inner.exists());
        assert!(t.entries.iter().any(|e| e.name == "rinominato.txt"));
        // La destinazione esistente non viene sovrascritta.
        t.create_file(&d, "altro.txt").unwrap();
        assert!(t.rename(&r, "altro.txt").is_err());
        assert!(r.exists());
        t.delete(&d).unwrap();
        assert!(!d.exists() && !r.exists());
        t.delete(&f).unwrap();
        assert!(!f.exists());
        let _ = std::fs::remove_dir_all(&base);
    }

    fn names_of(t: &Tree) -> Vec<String> {
        t.selection().iter().map(|p| p.file_name().unwrap().to_string_lossy().into_owned()).collect()
    }

    #[test]
    fn selection_toggle_range_all_clear() {
        let base = temp_tree();
        let mut t = Tree::default();
        t.set_root(&base);
        // Righe: A_dir, b_dir, a.md, B.rs, z.txt.
        t.select_only(2);
        assert_eq!(names_of(&t), ["a.md"]);
        assert_eq!(t.active(), Some(base.join("a.md").as_path()));
        // Ctrl+click aggiunge e toglie; una cartella si seleziona senza aprirsi.
        t.toggle_selected(4);
        t.toggle_selected(1);
        assert_eq!(names_of(&t), ["b_dir", "a.md", "z.txt"], "in ordine di riga");
        assert!(!t.entries[1].expanded);
        assert_eq!(t.entries.len(), 5);
        t.toggle_selected(2);
        assert_eq!(names_of(&t), ["b_dir", "z.txt"]);
        assert_eq!(t.active(), Some(base.join("a.md").as_path()), "anche togliendo diventa attiva");
        // Shift+click: intervallo dalla voce attiva (a.md) che sostituisce la selezione, in giù...
        t.extend_selection(4, false);
        assert_eq!(names_of(&t), ["a.md", "B.rs", "z.txt"]);
        // ...e in su; la voce attiva resta quella di partenza.
        t.extend_selection(0, false);
        assert_eq!(names_of(&t), ["A_dir", "b_dir", "a.md"]);
        assert_eq!(t.active(), Some(base.join("a.md").as_path()));
        // Ctrl+Shift: l'intervallo si aggiunge.
        t.select_only(0);
        t.toggle_selected(4);
        t.extend_selection(3, true);
        assert_eq!(names_of(&t), ["A_dir", "B.rs", "z.txt"]);
        // Ctrl+A e Esc.
        t.select_all();
        assert_eq!(t.selection_len(), 5);
        t.clear_selection();
        assert!(t.selection().is_empty() && t.active().is_none());
        // Shift+click senza voce attiva: come un click semplice.
        t.extend_selection(3, false);
        assert_eq!(names_of(&t), ["B.rs"]);
        // Righe inesistenti: niente.
        t.toggle_selected(99);
        t.extend_selection(99, false);
        t.select_only(99);
        assert_eq!(names_of(&t), ["B.rs"]);
        // Ctrl+A senza voce attiva: la prima diventa attiva.
        t.clear_selection();
        t.select_all();
        assert_eq!(t.active(), Some(base.join("A_dir").as_path()));
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn selection_prunes_vanished_and_hidden_rows() {
        let base = temp_tree();
        let mut t = Tree::default();
        t.set_root(&base);
        t.activate(1); // espande b_dir: A_dir, b_dir, inner, x.txt, a.md, B.rs, z.txt
        t.select_all();
        assert_eq!(t.selection_len(), 7);
        // Voci sparite fuori da Spritzer: escono dalla selezione all'aggiornamento.
        std::fs::remove_file(base.join("z.txt")).unwrap();
        std::fs::rename(base.join("a.md"), base.join("c.md")).unwrap();
        t.refresh();
        assert_eq!(names_of(&t), ["A_dir", "b_dir", "inner", "x.txt", "B.rs"]);
        // Cartella chiusa: i figli nascosti escono dalla selezione, la cartella resta.
        t.select_only(3); // x.txt, attiva
        t.toggle_selected(1);
        t.activate(1); // comprime b_dir
        assert_eq!(names_of(&t), ["b_dir"]);
        assert_eq!(t.active(), Some(base.join("b_dir").as_path()));
        t.activate(1); // riapre b_dir
        t.select_only(2); // inner
        t.activate(1); // comprime
        t.activate(1); // riapre
        assert!(t.selection().is_empty(), "riaprendo, i figli non tornano selezionati");
        assert!(t.active().is_none());
        // Comprimi tutto e svuota l'albero.
        t.expand_all();
        t.select_all();
        t.collapse_all();
        assert_eq!(names_of(&t), ["A_dir", "b_dir", "B.rs", "c.md"]);
        t.clear();
        assert!(t.selection().is_empty());
        // Voce spostata: add_selected solo se è una riga.
        t.set_root(&base);
        t.add_selected(&base.join("B.rs"), true);
        t.add_selected(&base.join("b_dir").join("x.txt"), false);
        assert_eq!(names_of(&t), ["B.rs"]);
        assert_eq!(t.active(), Some(base.join("B.rs").as_path()));
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn valid_names() {
        assert_eq!(valid_name(" ok.txt "), Ok("ok.txt"));
        assert_eq!(valid_name("fine "), Ok("fine"), "gli spazi ai lati si tolgono");
        for bad in ["", ".", "..", "a/b", "a\\b", "a:b", "a*b", "a?", "a\"b", "a<b", "a>b", "a|b", "fine.", "COM1", "lpt9.txt", "NUL"] {
            assert!(valid_name(bad).is_err(), "«{bad}» doveva essere rifiutato");
        }
        for ok in ["a.txt", "COM0", "LPT10", "lpt9x", ".gitignore", "con-figlio"] {
            assert!(valid_name(ok).is_ok(), "«{ok}» doveva essere accettato");
        }
    }
}
