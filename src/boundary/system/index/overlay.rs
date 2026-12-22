//! `DirtyOverlay` (piano §4): file cambiati dopo la scrittura del `.spx`, dai cambiamenti di
//! `fswatch` e dalla riconciliazione `(mtime, size)` all'apertura e al ritorno sul workspace.
//! Tiene l'insieme dei file da ignorare nella base e i `FileFacts` ricalcolati in memoria; un file
//! sporco non ancora ricalcolato resta candidato sempre (risultati esatti). Oltre le soglie
//! chiede la compattazione.
//!
//! Ondata 2, agente 2c.

use crate::boundary::system::fswatch::Changes;
use crate::entity::file_tree::HIDDEN;
use crate::entity::index::facts;
use crate::entity::index::{FileFacts, FileId, FileList, MAX_FILE_BYTES, OnDisk};
use crate::entity::text::syntax::Lang;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

/// File sporchi oltre i quali si compatta.
pub const COMPACT_FILES: usize = 64;
/// Secondi di quiete dopo l'ultimo cambiamento prima di compattare.
pub const COMPACT_IDLE_SECS: u64 = 60;

#[derive(Default)]
pub struct DirtyOverlay {
    /// File della base da non usare (cambiati o cancellati).
    pub stale: HashSet<FileId>,
    /// Fatti ricalcolati per percorso relativo (`None` = cancellato).
    pub facts: HashMap<String, Option<FileFacts>>,
    /// Percorsi cambiati ma non ancora ricalcolati (candidati sempre).
    pub pending: HashSet<String>,
    /// Le notifiche sono andate perse, o è comparsa una cartella nuova che qui non si può
    /// visitare: il registro deve fare un `discover` + `reconcile` completo e poi azzerare il flag.
    pub needs_full_reconcile: bool,
    /// Istante (secondi Unix, passato dal chiamante) dell'ultimo cambiamento registrato; 0 = mai.
    pub last_change_secs: u64,
}

fn now_secs() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// Percorso di un cambiamento relativo a `root` (`/`) e cosa c'è adesso sul disco. `None` fuori da
/// `root` e nelle cartelle mai mostrate (`.git`, `target`, `node_modules`).
fn seen(root: &Path, abs: &Path) -> Option<(String, OnDisk)> {
    let rel = abs.strip_prefix(root).ok()?;
    let comps: Vec<String> = rel.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect();
    if comps.is_empty() || comps.iter().any(|c| HIDDEN.contains(&c.as_str())) {
        return None;
    }
    Some((comps.join("/"), on_disk(abs)))
}

/// Cosa c'è sul disco a un percorso.
pub fn on_disk(abs: &Path) -> OnDisk {
    match fs::metadata(abs) {
        Ok(md) if md.is_dir() => OnDisk::Dir,
        Ok(_) => OnDisk::File,
        Err(_) => OnDisk::Gone,
    }
}

impl DirtyOverlay {
    /// Niente di sporco né riconciliazione chiesta: la base (con l'elenco riletto alla sua
    /// ultima riconciliazione) corrisponde al disco per quanto se ne sa.
    pub fn is_clean(&self) -> bool {
        self.stale.is_empty() && self.facts.is_empty() && self.pending.is_empty() && !self.needs_full_reconcile
    }

    /// Confronta l'elenco attuale con la `FileTable` della base e segna i file diversi. Entrambe
    /// le liste sono ordinate per percorso (merge lineare). Nuovi o diversi: `pending`;
    /// cancellati: `facts[path] = None`; cambiati e cancellati: `stale` col `FileId` di base
    /// (posizione nella `FileTable`).
    pub fn reconcile(&mut self, base: &FileList, now: &FileList) {
        let (mut b, mut n) = (0, 0);
        loop {
            match (base.get(b), now.get(n)) {
                (Some(x), Some(y)) if x.path == y.path => {
                    if (x.mtime, x.size) != (y.mtime, y.size) {
                        self.stale.insert(b as FileId);
                        self.mark_pending(y.path);
                    }
                    b += 1;
                    n += 1;
                }
                (Some(x), y) if y.is_none_or(|y| x.path < y.path) => {
                    self.mark_deleted(b as FileId, x.path);
                    b += 1;
                }
                (_, Some(y)) => {
                    self.mark_pending(y.path);
                    n += 1;
                }
                (None, None) => break,
                // `(Some, None)` è preso dal ramo dei cancellati.
                (Some(_), None) => unreachable!(),
            }
        }
    }

    fn mark_pending(&mut self, path: &str) {
        self.facts.remove(path);
        self.pending.insert(path.to_string());
    }

    fn mark_deleted(&mut self, id: FileId, path: &str) {
        self.stale.insert(id);
        self.pending.remove(path);
        self.facts.insert(path.to_string(), None);
    }

    /// Un percorso non in base e non più su disco: togli ogni traccia.
    fn forget(&mut self, path: &str) {
        self.pending.remove(path);
        self.facts.remove(path);
    }

    /// Cambiamenti di `fswatch` (percorsi assoluti sotto `root`; `overflow` = riconcilia tutto).
    /// Usa l'orologio di sistema per l'ultimo cambiamento; vedi [`Self::on_changes_at`].
    /// Restituisce ogni percorso relativo con ciò che c'era sul disco.
    pub fn on_changes(&mut self, root: &Path, base: &FileList, changes: &Changes) -> Vec<(String, OnDisk)> {
        self.on_changes_at(root, base, changes, now_secs())
    }

    /// Come `on_changes` con l'istante (secondi Unix) deciso dal chiamante, per i test.
    ///
    /// File esistente: base -> `stale` + `pending`, nuovo -> `pending`. File sparito: cancellato
    /// (se in base) o dimenticato. Cartella sparita o rinominata: tutti i file di base sotto il
    /// prefisso cancellati. Cartella esistente (creata o destinazione di una rinomina): i file di
    /// base sotto il prefisso diventano `pending`, ma i file nuovi al suo interno qui non si
    /// vedono: si imposta `needs_full_reconcile` e il registro fa un `reconcile` completo.
    pub fn on_changes_at(
        &mut self,
        root: &Path,
        base: &FileList,
        changes: &Changes,
        now_secs: u64,
    ) -> Vec<(String, OnDisk)> {
        if changes.overflow {
            self.needs_full_reconcile = true;
            self.last_change_secs = now_secs;
        }
        let all: Vec<(String, OnDisk)> = changes.paths.iter().filter_map(|abs| seen(root, abs)).collect();
        for (rel, disk) in &all {
            self.last_change_secs = now_secs;
            match disk {
                OnDisk::Dir => {
                    self.needs_full_reconcile = true;
                    for (i, p) in base.under(rel) {
                        self.stale.insert(i as FileId);
                        self.mark_pending(p);
                    }
                }
                OnDisk::File => {
                    if let Some(i) = base.find(rel) {
                        self.stale.insert(i as FileId);
                    }
                    self.mark_pending(rel);
                }
                OnDisk::Gone => {
                    if let Some(i) = base.find(rel) {
                        self.mark_deleted(i as FileId, rel);
                    } else {
                        self.forget(rel);
                    }
                    for (i, p) in base.under(rel) {
                        self.mark_deleted(i as FileId, p);
                    }
                    let prefix = format!("{rel}/");
                    self.pending.retain(|p| !p.starts_with(&prefix));
                    self.facts.retain(|p, v| v.is_none() || !p.starts_with(&prefix));
                }
            }
        }
        all
    }

    /// Ricalcola fino a `limit` file di `pending` leggendoli da `root`; restituisce quanti ne ha
    /// fatti. Cancellato -> `None`; illeggibile, binario o troppo grande -> fatti vuoti. Da
    /// chiamare dal thread dell'indice, non dalla UI.
    pub fn refresh(&mut self, root: &Path, limit: usize) -> usize {
        let todo: Vec<String> = self.pending.iter().take(limit).cloned().collect();
        for rel in &todo {
            self.pending.remove(rel);
            let full = root.join(rel);
            let value = match fs::metadata(&full) {
                Err(_) => None,
                Ok(md) if !md.is_file() => None,
                Ok(md) if md.len() > MAX_FILE_BYTES || facts::binary_ext(rel) => Some(FileFacts::default()),
                Ok(_) => match fs::read(&full) {
                    Ok(bytes) if !facts::is_binary(&bytes) => {
                        let text = String::from_utf8_lossy(&bytes);
                        Some(facts::extract(Lang::from_path(&full), &text))
                    }
                    _ => Some(FileFacts::default()),
                },
            };
            self.facts.insert(rel.clone(), value);
        }
        todo.len()
    }

    /// Serve una compattazione: troppi file sporchi, o qualcosa di sporco e quiete lunga
    /// (`idle_secs` = secondi dall'ultimo cambiamento, calcolati dal chiamante con
    /// `last_change_secs`).
    pub fn wants_compaction(&self, idle_secs: u64) -> bool {
        let dirty = self.facts.len() + self.pending.len();
        dirty >= COMPACT_FILES || (dirty > 0 && idle_secs >= COMPACT_IDLE_SECS)
    }

    /// Percorsi da considerare sempre candidati: in attesa di ricalcolo o con fatti propri.
    pub fn always_candidates(&self) -> impl Iterator<Item = &str> {
        self.pending.iter().map(String::as_str).chain(
            self.facts.iter().filter(|(_, f)| f.is_some()).map(|(p, _)| p.as_str()),
        )
    }

    /// Il file della base non va usato.
    #[cfg(test)]
    pub fn is_stale(&self, id: FileId) -> bool {
        self.stale.contains(&id)
    }

    /// Azzera tutto dopo la compattazione (la nuova base ingloba i cambiamenti).
    pub fn clear(&mut self) {
        *self = Self::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::index::FileEntry;
    use std::path::PathBuf;

    fn temp_dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("spritzer-ovl-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn put(root: &Path, rel: &str, body: &str) {
        let p = root.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, body).unwrap();
    }

    fn fe(path: &str, mtime: i64, size: u64) -> FileEntry {
        FileEntry { path: path.into(), mtime, size, lang: Lang::from_path(Path::new(path)) }
    }

    fn ch(root: &Path, rels: &[&str]) -> Changes {
        Changes { paths: rels.iter().map(|r| root.join(r)).collect(), overflow: false }
    }

    #[test]
    fn reconcile_new_changed_deleted() {
        let base = FileList::from(vec![fe("a.rs", 1, 10), fe("b.rs", 1, 10), fe("c.rs", 1, 10)]);
        let now = FileList::from(vec![fe("a.rs", 1, 10), fe("b.rs", 2, 10), fe("d.rs", 1, 1)]);
        let mut o = DirtyOverlay::default();
        o.reconcile(&base, &now);
        assert!(!o.is_stale(0));
        assert!(o.is_stale(1) && o.is_stale(2));
        assert_eq!(o.pending, ["b.rs", "d.rs"].iter().map(|s| s.to_string()).collect());
        assert!(matches!(o.facts.get("c.rs"), Some(None)));
    }

    #[test]
    fn changes_modify_add_delete() {
        let d = temp_dir("mad");
        put(&d, "a.rs", "fn a() {}");
        put(&d, "new.rs", "fn n() {}");
        let base = FileList::from(vec![fe("a.rs", 1, 1), fe("gone.rs", 1, 1)]);
        let mut o = DirtyOverlay::default();
        o.on_changes_at(&d, &base, &ch(&d, &["a.rs", "new.rs", "gone.rs"]), 100);
        assert!(o.is_stale(0) && o.is_stale(1));
        assert!(o.pending.contains("a.rs") && o.pending.contains("new.rs"));
        assert!(matches!(o.facts.get("gone.rs"), Some(None)));
        assert_eq!(o.last_change_secs, 100);
        assert_eq!(o.refresh(&d, 10), 2);
        assert!(o.pending.is_empty());
        assert!(matches!(o.facts.get("a.rs"), Some(Some(_))));
        let cands: HashSet<&str> = o.always_candidates().collect();
        assert_eq!(cands, ["a.rs", "new.rs"].into_iter().collect());
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn refresh_respects_limit_and_missing() {
        let d = temp_dir("lim");
        put(&d, "x.rs", "fn x() {}");
        let mut o = DirtyOverlay::default();
        o.pending.insert("x.rs".into());
        o.pending.insert("missing.rs".into());
        assert_eq!(o.refresh(&d, 1), 1);
        assert_eq!(o.pending.len(), 1);
        assert_eq!(o.refresh(&d, 5), 1);
        assert!(matches!(o.facts.get("missing.rs"), Some(None)));
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn renamed_folder_deletes_old_and_asks_full_reconcile() {
        let d = temp_dir("dir");
        put(&d, "nuova/f.rs", "fn f() {}");
        let base = FileList::from(vec![fe("a.rs", 1, 1), fe("vecchia/f.rs", 1, 1), fe("vecchia/g.rs", 1, 1)]);
        let mut o = DirtyOverlay::default();
        o.on_changes_at(&d, &base, &ch(&d, &["vecchia", "nuova"]), 5);
        assert!(!o.is_stale(0) && o.is_stale(1) && o.is_stale(2));
        assert!(matches!(o.facts.get("vecchia/f.rs"), Some(None)));
        assert!(o.needs_full_reconcile);
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn existing_folder_marks_base_files_pending() {
        let d = temp_dir("dirp");
        put(&d, "s/f.rs", "x");
        let base = FileList::from(vec![fe("s/f.rs", 1, 1)]);
        let mut o = DirtyOverlay::default();
        o.on_changes_at(&d, &base, &ch(&d, &["s"]), 5);
        assert!(o.pending.contains("s/f.rs") && o.is_stale(0));
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn overflow_outside_and_hidden() {
        let d = temp_dir("ovf");
        let other = temp_dir("ovf-other");
        put(&d, "node_modules/p/i.js", "x");
        put(&other, "z.rs", "x");
        let mut o = DirtyOverlay::default();
        let c = Changes { paths: vec![d.join("node_modules/p/i.js"), other.join("z.rs")], overflow: false };
        o.on_changes_at(&d, &FileList::default(), &c, 7);
        assert!(o.pending.is_empty() && o.facts.is_empty() && !o.needs_full_reconcile);
        assert_eq!(o.last_change_secs, 0);
        o.on_changes_at(&d, &FileList::default(), &Changes { paths: vec![], overflow: true }, 9);
        assert!(o.needs_full_reconcile);
        o.clear();
        assert!(!o.needs_full_reconcile && o.last_change_secs == 0);
        let _ = fs::remove_dir_all(&d);
        let _ = fs::remove_dir_all(&other);
    }

    #[test]
    fn clean_only_without_changes() {
        let base = FileList::from(vec![fe("a.rs", 1, 10), fe("b.rs", 1, 10)]);
        let mut o = DirtyOverlay::default();
        assert!(o.is_clean());
        o.reconcile(&base, &base.clone());
        assert!(o.is_clean(), "elenco uguale alla base: niente di sporco");
        o.reconcile(&base, &FileList::from(vec![fe("a.rs", 1, 10)]));
        assert!(!o.is_clean());
        let mut o = DirtyOverlay { needs_full_reconcile: true, ..DirtyOverlay::default() };
        assert!(!o.is_clean());
        o.clear();
        assert!(o.is_clean());
    }

    #[test]
    fn compaction_thresholds() {
        let mut o = DirtyOverlay::default();
        assert!(!o.wants_compaction(10_000));
        o.pending.insert("a".into());
        assert!(!o.wants_compaction(COMPACT_IDLE_SECS - 1));
        assert!(o.wants_compaction(COMPACT_IDLE_SECS));
        let mut o = DirtyOverlay::default();
        for i in 0..COMPACT_FILES {
            o.facts.insert(format!("f{i}"), None);
        }
        assert!(o.wants_compaction(0));
    }
}
