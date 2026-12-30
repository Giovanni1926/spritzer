//! Albero di file dell'explorer come lista piatta di righe visibili: espandere una cartella
//! inserisce i figli subito dopo (lettura pigra), comprimerla li toglie. L'albero tiene anche la
//! selezione (una o più voci, stile Esplora risorse): contiene solo righe visibili, quindi le voci
//! sparite dal disco o nascoste da una cartella chiusa ne escono da sole.
//!
//! [`Tree`] non legge il disco: chi lo usa prepara una [`Request`], la fa eseguire a [`read`] su
//! un thread (`boundary::ui::explorer::tree_load`) e consegna il risultato a [`Tree::apply`], che
//! lo concilia con quello che l'utente ha aperto, chiuso o selezionato nel frattempo.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

/// Cartelle mai mostrate.
pub const HIDDEN: [&str; 3] = [".git", "target", "node_modules"];
/// Limite di voci lette per cartella.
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

/// Cosa leggere dal disco per l'albero.
#[derive(Clone, Debug, Default)]
pub struct Request {
    pub root: PathBuf,
    /// Cartelle da leggere (compresa la radice, se va riletta).
    pub dirs: Vec<PathBuf>,
    /// Legge anche la radice con tutte le sottocartelle, fino a `MAX_EXPAND_ALL` righe.
    pub all: bool,
}

/// Contenuto delle cartelle lette da [`read`].
#[derive(Debug, Default)]
pub struct Listing {
    pub root: PathBuf,
    pub dirs: HashMap<PathBuf, Result<Vec<Entry>, String>>,
}

/// Cosa ha fatto [`Tree::press`] su una riga.
#[derive(Debug, PartialEq)]
pub enum Press {
    /// È un file: da aprire.
    File(PathBuf),
    /// Cartella aperta: i figli sono da leggere.
    Opened(PathBuf),
    /// Cartella chiusa.
    Closed(PathBuf),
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

    /// Cambia la cartella radice: le righe di quella di prima spariscono. Vero se è cambiata, e
    /// allora la radice nuova va letta.
    pub fn begin_root(&mut self, root: &Path) -> bool {
        if self.root == root {
            return false;
        }
        self.clear();
        self.root = root.to_path_buf();
        true
    }

    /// Mette nell'albero le cartelle lette. Restano espanse le cartelle che lo sono adesso (non
    /// quando è partita la lettura) e si aprono quelle indicate da `open`, se sono state lette.
    /// Le cartelle non lette tengono i figli di prima. Una lettura di un'altra radice si scarta.
    pub fn apply(&mut self, read: Listing, open: impl Fn(&Path) -> bool) {
        if read.root != self.root {
            return;
        }
        if let Some(Err(e)) = read.dirs.get(&self.root) {
            self.error = Some(format!("cartella non leggibile: {e}"));
            self.entries.clear();
            self.scroll = 0;
            self.prune_selection();
            return;
        }
        self.error = None;
        // Figli attuali di ogni cartella espansa: le righe sono in profondità, quindi basta una
        // pila con gli antenati della riga corrente.
        let mut kids: HashMap<PathBuf, Vec<Entry>> = HashMap::new();
        let mut expanded: HashSet<PathBuf> = HashSet::new();
        let mut path: Vec<(PathBuf, Vec<Entry>)> = vec![(self.root.clone(), Vec::new())];
        for e in std::mem::take(&mut self.entries) {
            while path.len() > e.depth + 1 {
                kids.extend(path.pop());
            }
            let sub = e.expanded.then(|| e.path.clone());
            if let Some((_, list)) = path.last_mut() {
                list.push(e);
            }
            if let Some(p) = sub {
                expanded.insert(p.clone());
                path.push((p, Vec::new()));
            }
        }
        kids.extend(path);
        kids.extend(read.dirs.into_iter().map(|(d, r)| (d, r.unwrap_or_default())));
        // Righe nuove, scendendo nelle cartelle espanse.
        let mut stack = vec![kids.remove(&self.root).unwrap_or_default().into_iter()];
        loop {
            let depth = stack.len().saturating_sub(1);
            let Some(top) = stack.last_mut() else { break };
            let Some(mut e) = top.next() else {
                stack.pop();
                continue;
            };
            e.depth = depth;
            e.expanded = e.dir && (expanded.contains(&e.path) || (kids.contains_key(&e.path) && open(&e.path)));
            let sub = if e.expanded { kids.remove(&e.path) } else { None };
            self.entries.push(e);
            stack.extend(sub.map(Vec::into_iter));
        }
        self.scroll = self.scroll.min(self.entries.len().saturating_sub(1));
        self.prune_selection();
    }

    /// Cartelle espanse, in ordine di riga (i genitori prima dei figli).
    pub fn expanded_dirs(&self) -> Vec<PathBuf> {
        self.entries.iter().filter(|e| e.expanded).map(|e| e.path.clone()).collect()
    }

    /// Riga di `path`.
    pub fn row_of(&self, path: &Path) -> Option<usize> {
        self.entries.iter().position(|e| e.path == path)
    }

    /// Click su una riga: una cartella si apre (i figli arrivano con la lettura) o si chiude.
    pub fn press(&mut self, i: usize) -> Option<Press> {
        let e = self.entries.get_mut(i)?;
        let path = e.path.clone();
        if !e.dir {
            return Some(Press::File(path));
        }
        if e.expanded {
            self.collapse(i);
            return Some(Press::Closed(path));
        }
        e.expanded = true;
        Some(Press::Opened(path))
    }

    fn collapse(&mut self, i: usize) {
        let depth = self.entries[i].depth;
        self.entries[i].expanded = false;
        let end = self.entries[i + 1..].iter().position(|e| e.depth <= depth).map_or(self.entries.len(), |p| i + 1 + p);
        self.entries.drain(i + 1..end);
        self.prune_selection();
    }

    /// Toglie le righe di `paths` (voci eliminate) con quello che contengono.
    pub fn remove_rows(&mut self, paths: &[PathBuf]) {
        let mut inside: Option<usize> = None;
        self.entries.retain(|e| {
            if inside.is_some_and(|d| e.depth > d) {
                return false;
            }
            inside = paths.contains(&e.path).then_some(e.depth);
            inside.is_none()
        });
        self.prune_selection();
    }

    pub fn scroll_by(&mut self, rows: isize, visible: usize) {
        let max = self.entries.len().saturating_sub(visible.max(1));
        self.scroll = (self.scroll as isize + rows).clamp(0, max as isize) as usize;
    }

    /// Vero se fra i percorsi toccati (creati, eliminati, rinominati) ce n'è uno in una cartella
    /// visibile: la radice o una cartella espansa. Le modifiche nelle cartelle chiuse non
    /// cambiano le righe mostrate.
    pub fn affected(&self, paths: &[PathBuf]) -> bool {
        if self.root.as_os_str().is_empty() {
            return false;
        }
        let open: HashSet<&Path> = self.entries.iter().filter(|e| e.expanded).map(|e| e.path.as_path()).collect();
        paths.iter().any(|p| p.parent().is_some_and(|parent| parent == self.root || open.contains(parent)))
    }

    /// Segna espansa la cartella `path` se è una riga chiusa: vero se i figli sono da leggere.
    pub fn mark_expanded(&mut self, path: &Path) -> bool {
        match self.entries.iter_mut().find(|e| e.dir && !e.expanded && e.path == path) {
            Some(e) => {
                e.expanded = true;
                true
            }
            None => false,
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

    /// Cartelle da aprire, dalla più esterna, perché `path` diventi una riga. `None` se `path` è
    /// la radice o ne è fuori.
    pub fn ancestors_of(&self, path: &Path) -> Option<Vec<PathBuf>> {
        let rel = path.strip_prefix(&self.root).ok()?;
        let mut comps: Vec<_> = rel.components().collect();
        comps.pop()?;
        let mut cur = self.root.clone();
        Some(
            comps
                .into_iter()
                .map(|c| {
                    cur.push(c);
                    cur.clone()
                })
                .collect(),
        )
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

/// Crea un file vuoto `dir/name`. Errore se il nome non è valido o se esiste già.
pub fn create_file(dir: &Path, name: &str) -> Result<PathBuf, String> {
    let path = dir.join(valid_name(name)?);
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
        .map_err(|e| crate::entity::i18n::fill("Impossibile creare il file:\n{}", &[&e.to_string()]))?;
    Ok(path)
}

/// Crea la cartella `dir/name`. Errore se il nome non è valido o se esiste già.
pub fn create_dir(dir: &Path, name: &str) -> Result<PathBuf, String> {
    let path = dir.join(valid_name(name)?);
    std::fs::create_dir(&path).map_err(|e| crate::entity::i18n::fill("Impossibile creare la cartella:\n{}", &[&e.to_string()]))?;
    Ok(path)
}

/// Rinomina `path` dentro la stessa cartella. Errore se il nome non è valido o se la
/// destinazione esiste (a parte il cambio di sole maiuscole/minuscole).
pub fn rename(path: &Path, name: &str) -> Result<PathBuf, String> {
    let name = valid_name(name)?;
    let parent = path.parent().ok_or("cartella sconosciuta")?;
    let target = parent.join(name);
    let same = target.to_string_lossy().to_lowercase() == path.to_string_lossy().to_lowercase();
    if target.as_path() != path && !same && target.exists() {
        return Err(crate::entity::i18n::fill("Esiste già «{}».", &[name]));
    }
    std::fs::rename(path, &target).map_err(|e| crate::entity::i18n::fill("Impossibile rinominare:\n{}", &[&e.to_string()]))?;
    Ok(target)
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

/// Legge le cartelle di `req` (bloccante: va chiamata da un thread di lavoro). `go_on` falso
/// interrompe la lettura, quando il risultato non serve più.
pub fn read(req: &Request, go_on: &dyn Fn() -> bool) -> Listing {
    let mut out = Listing { root: req.root.clone(), dirs: HashMap::new() };
    if req.all {
        // Dall'alto in basso come le righe: oltre il limite restano chiuse le ultime.
        let mut rows = 0;
        let mut todo = vec![req.root.clone()];
        while let Some(d) = todo.pop() {
            if !go_on() || rows >= MAX_EXPAND_ALL {
                break;
            }
            let list = read_children(&d);
            if let Ok(l) = &list {
                rows += l.len();
                todo.extend(l.iter().rev().filter(|e| e.dir).map(|e| e.path.clone()));
            }
            out.dirs.insert(d, list);
        }
    }
    for d in &req.dirs {
        // Con la radice non leggibile (condivisione sparita) le altre farebbero solo perdere tempo.
        if !go_on() || matches!(out.dirs.get(&req.root), Some(Err(_))) {
            break;
        }
        if !out.dirs.contains_key(d) {
            out.dirs.insert(d.clone(), read_children(d));
        }
    }
    out
}

/// Figli di una cartella: prima le cartelle, poi i file, in ordine alfabetico (senza maiuscole).
/// La profondità la mette [`Tree::apply`].
fn read_children(dir: &Path) -> Result<Vec<Entry>, String> {
    let mut out: Vec<Entry> = std::fs::read_dir(dir)
        .map_err(|e| e.to_string())?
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
            Some(Entry { path: e.path(), name, depth: 0, dir: is_dir, expanded: false })
        })
        .collect();
    out.sort_by_cached_key(|e| (!e.dir, e.name.to_lowercase()));
    Ok(out)
}

/// Letture immediate per i test: nell'app passano sempre da un thread.
#[cfg(test)]
impl Tree {
    fn load(&mut self, dirs: Vec<PathBuf>, all: bool, open: impl Fn(&Path) -> bool) {
        let listing = read(&Request { root: self.root.clone(), dirs, all }, &|| true);
        self.apply(listing, open);
    }

    pub fn set_root(&mut self, root: &Path) {
        if self.begin_root(root) {
            self.refresh();
        }
    }

    pub fn refresh(&mut self) {
        let mut dirs = vec![self.root.clone()];
        dirs.extend(self.expanded_dirs());
        self.load(dirs, false, |_| false);
    }

    pub fn activate(&mut self, i: usize) -> Option<PathBuf> {
        match self.press(i)? {
            Press::File(p) => return Some(p),
            Press::Opened(p) => self.load(vec![p], false, |_| false),
            Press::Closed(_) => {}
        }
        None
    }

    pub fn expand_path(&mut self, path: &Path) {
        if self.mark_expanded(path) {
            self.load(vec![path.to_path_buf()], false, |_| false);
        }
    }

    pub fn expand_all(&mut self) {
        self.load(Vec::new(), true, |_| true);
    }

    pub fn reveal(&mut self, path: &Path) -> Option<usize> {
        let dirs = self.ancestors_of(path)?;
        self.load(dirs.clone(), false, |p| dirs.iter().any(|d| d == p));
        self.row_of(path)
    }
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
    fn create_and_rename() {
        let base = temp_tree();
        let f = create_file(&base, " nuovo.txt ").unwrap();
        assert_eq!(f, base.join("nuovo.txt"));
        assert!(f.is_file());
        // Nomi non validi o già esistenti: rifiutati.
        assert!(create_file(&base, "a/b.txt").is_err());
        assert!(create_file(&base, "nuovo.txt").is_err());
        assert!(create_file(&base, "CON").is_err());
        assert!(create_file(&base, "x.").is_err());
        let d = create_dir(&base, "nuova").unwrap();
        assert!(d.is_dir());
        assert!(create_dir(&base, "nuova").is_err());
        let inner = create_file(&d, "dentro.txt").unwrap();
        let r = rename(&inner, "rinominato.txt").unwrap();
        assert_eq!(r, d.join("rinominato.txt"));
        assert!(r.exists() && !inner.exists());
        // La destinazione esistente non viene sovrascritta.
        create_file(&d, "altro.txt").unwrap();
        assert!(rename(&r, "altro.txt").is_err());
        assert!(r.exists());
        let _ = std::fs::remove_dir_all(&base);
    }

    fn names(t: &Tree) -> Vec<&str> {
        t.entries.iter().map(|e| e.name.as_str()).collect()
    }

    /// Lettura partita con `dirs` e non ancora applicata.
    fn reading(t: &Tree, dirs: Vec<PathBuf>, all: bool) -> Listing {
        read(&Request { root: t.root.clone(), dirs, all }, &|| true)
    }

    /// Mentre si leggeva, l'utente ha chiuso, aperto e selezionato: vince quello che vede.
    #[test]
    fn late_listing_respects_what_the_user_did_meanwhile() {
        let base = temp_tree();
        std::fs::write(base.join("A_dir").join("dentro.txt"), "x").unwrap();
        let (a, b) = (base.join("A_dir"), base.join("b_dir"));
        let mut t = Tree::default();
        t.set_root(&base);
        t.activate(1); // apre b_dir
        std::fs::write(base.join("nuovo.txt"), "x").unwrap();
        let late = reading(&t, vec![base.clone(), b.clone()], false);
        // Nel frattempo: chiude b_dir, apre A_dir (figli ancora da leggere), seleziona e scorre.
        assert_eq!(t.press(1), Some(Press::Closed(b.clone())));
        assert_eq!(t.press(0), Some(Press::Opened(a.clone())));
        assert!(t.entries[0].expanded && names(&t) == ["A_dir", "b_dir", "a.md", "B.rs", "z.txt"]);
        t.select_path(&base.join("z.txt"));
        t.scroll = 2;
        t.apply(late, |_| false);
        assert_eq!(names(&t), ["A_dir", "b_dir", "a.md", "B.rs", "nuovo.txt", "z.txt"]);
        assert!(t.entries[0].expanded && !t.entries[1].expanded);
        assert_eq!((t.scroll, names_of(&t)), (2, vec!["z.txt".to_string()]));
        // Arrivano i figli di A_dir: solo quella cartella cambia.
        let l = reading(&t, vec![a], false);
        t.apply(l, |_| false);
        assert_eq!(names(&t), ["A_dir", "dentro.txt", "b_dir", "a.md", "B.rs", "nuovo.txt", "z.txt"]);
        assert_eq!(t.entries[1].depth, 1);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn listing_of_another_root_is_discarded() {
        let base = temp_tree();
        let mut t = Tree::default();
        t.set_root(&base);
        let late = reading(&t, vec![base.clone()], false);
        assert!(!t.begin_root(&base), "stessa radice: niente da rileggere");
        assert!(t.begin_root(&base.join("b_dir")));
        assert!(t.entries.is_empty() && t.error.is_none());
        t.apply(late, |_| true);
        assert!(t.entries.is_empty());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn expand_all_can_skip_folders_and_stop() {
        let base = temp_tree();
        let mut t = Tree::default();
        t.set_root(&base);
        // b_dir chiusa dall'utente mentre si leggeva tutto: resta chiusa.
        let l = reading(&t, Vec::new(), true);
        t.apply(l, |p| p != base.join("b_dir"));
        assert_eq!(names(&t), ["A_dir", "b_dir", "a.md", "B.rs", "z.txt"]);
        assert!(t.entries[0].expanded && !t.entries[1].expanded);
        // Lavoro abbandonato: non legge più niente.
        assert!(read(&Request { root: base.clone(), dirs: vec![base.clone()], all: true }, &|| false).dirs.is_empty());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn removed_rows_take_their_content_away() {
        let base = temp_tree();
        let mut t = Tree::default();
        t.set_root(&base);
        t.expand_all();
        t.select_all();
        t.remove_rows(&[base.join("b_dir"), base.join("a.md")]);
        assert_eq!(names(&t), ["A_dir", "B.rs", "z.txt"]);
        assert_eq!(t.selection_len(), 3);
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
