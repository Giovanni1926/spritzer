//! Differenze fra l'elenco dei file pubblicato (l'ultima scoperta completa) e il disco: i file
//! creati, cancellati e rinominati dopo, visti dal monitor (#165). L'elenco non si copia né si
//! riscopre a ogni evento: chi lo legge applica queste poche voci sopra.
//!
//! Un file cancellato esce subito. Uno nuovo entra solo dopo che la scoperta ha detto se fa parte
//! del progetto (`.gitignore`): intanto sta fra quelli da verificare.

use super::FileList;
use std::collections::BTreeSet;
use std::sync::Arc;

/// Cosa c'è sul disco a un percorso segnalato dal monitor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OnDisk {
    File,
    Dir,
    Gone,
}

/// File da aggiungere e da togliere all'elenco (percorsi relativi con `/`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ListChange {
    pub added: BTreeSet<String>,
    pub removed: BTreeSet<String>,
}

impl ListChange {
    /// Percorsi di `files` con i cambiamenti applicati, ordinati come l'elenco.
    pub fn apply(&self, files: &FileList) -> Vec<String> {
        let mut out: Vec<String> =
            files.iter().map(|f| f.path).filter(|p| !self.removed.contains(*p)).map(str::to_string).collect();
        let old = out.len();
        out.extend(self.added.iter().filter(|p| files.find(p).is_none()).cloned());
        if out.len() > old {
            out.sort_unstable();
        }
        out
    }
}

/// Cambiamenti seguiti dal coordinatore per una cartella.
#[derive(Debug, Default)]
pub struct ListTracker {
    /// Cambiamenti da pubblicare: l'`Arc` è nuovo solo se il contenuto è cambiato.
    change: Arc<ListChange>,
    /// File nuovi ancora da verificare.
    waiting: BTreeSet<String>,
    /// File della verifica in corso; quelli spariti nel frattempo escono.
    asked: BTreeSet<String>,
    running: bool,
}

impl ListTracker {
    pub fn change(&self) -> &Arc<ListChange> {
        &self.change
    }

    /// Un percorso segnalato dal monitor. Le cartelle comparse le visita una riconciliazione.
    pub fn note(&mut self, files: &FileList, rel: &str, disk: OnDisk) {
        match disk {
            OnDisk::Dir => {}
            OnDisk::File => {
                if self.change.removed.contains(rel) {
                    Arc::make_mut(&mut self.change).removed.remove(rel);
                }
                if files.find(rel).is_none() && !self.change.added.contains(rel) {
                    self.waiting.insert(rel.to_string());
                }
            }
            OnDisk::Gone => {
                let dir = format!("{rel}/");
                let hit = |p: &str| p == rel || p.starts_with(&dir);
                self.waiting.retain(|p| !hit(p));
                self.asked.retain(|p| !hit(p));
                if self.change.added.iter().any(|p| hit(p)) {
                    Arc::make_mut(&mut self.change).added.retain(|p| !hit(p));
                }
                let gone = files.find(rel).into_iter().map(|i| files.path(i));
                let gone: Vec<&str> = gone
                    .chain(files.under(rel).map(|(_, p)| p))
                    .filter(|p| !self.change.removed.contains(*p))
                    .collect();
                if !gone.is_empty() {
                    Arc::make_mut(&mut self.change).removed.extend(gone.into_iter().map(str::to_string));
                }
            }
        }
    }

    /// File nuovi in attesa di verifica.
    pub fn waiting(&self) -> usize {
        self.waiting.len()
    }

    /// Rinuncia alla verifica dei file in attesa (li troverà una riconciliazione).
    pub fn drop_waiting(&mut self) {
        self.waiting.clear();
    }

    /// File da verificare adesso, uno scaglione per volta; `None` se non ce ne sono o se una
    /// verifica è già in corso.
    pub fn request(&mut self) -> Option<Vec<String>> {
        if self.running || self.waiting.is_empty() {
            return None;
        }
        self.running = true;
        self.asked = std::mem::take(&mut self.waiting);
        Some(self.asked.iter().cloned().collect())
    }

    /// Fine della verifica: entrano i file di `known` che esistono ancora. Vero se l'elenco cambia.
    pub fn answer(&mut self, files: &FileList, known: &[String]) -> bool {
        self.running = false;
        let asked = std::mem::take(&mut self.asked);
        let new: Vec<&String> = known.iter().filter(|p| asked.contains(*p) && files.find(p).is_none()).collect();
        if new.is_empty() {
            return false;
        }
        // Rinomina di sole maiuscole: per il file system il nome vecchio esiste ancora.
        let twins: Vec<String> = files
            .iter()
            .map(|f| f.path)
            .chain(self.change.added.iter().map(String::as_str))
            .filter(|p| new.iter().any(|n| n.as_str() != *p && n.eq_ignore_ascii_case(p)))
            .map(str::to_string)
            .collect();
        let change = Arc::make_mut(&mut self.change);
        for twin in twins {
            if !change.added.remove(&twin) {
                change.removed.insert(twin);
            }
        }
        change.added.extend(new.into_iter().cloned());
        true
    }

    /// L'elenco è stato riletto dal disco (`files`): restano solo i cambiamenti visti durante la
    /// lettura (`recent`), che può averli mancati. I file già verificati non si riverificano.
    pub fn relist(&mut self, files: &FileList, recent: &[(String, OnDisk)]) {
        let old = std::mem::take(&mut self.change);
        self.waiting.clear();
        self.asked.clear();
        let kept: BTreeSet<String> = recent
            .iter()
            .filter(|(p, disk)| *disk == OnDisk::File && old.added.contains(p) && files.find(p).is_none())
            .map(|(p, _)| p.clone())
            .collect();
        if !kept.is_empty() {
            Arc::make_mut(&mut self.change).added = kept;
        }
        for (rel, disk) in recent {
            self.note(files, rel, *disk);
        }
        if *self.change == *old {
            self.change = old;
        }
    }

    /// Cartella scaricata dalla RAM: niente elenco, niente cambiamenti.
    pub fn clear(&mut self) {
        self.relist(&FileList::default(), &[]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::index::FileEntry;
    use crate::entity::text::syntax::Lang;

    fn list(paths: &[&str]) -> FileList {
        let v: Vec<FileEntry> =
            paths.iter().map(|p| FileEntry { path: (*p).into(), mtime: 1, size: 1, lang: Lang::Plain }).collect();
        FileList::from(v)
    }

    fn all(t: &ListTracker, files: &FileList) -> Vec<String> {
        t.change().apply(files)
    }

    #[test]
    fn un_file_nuovo_entra_solo_se_fa_parte_del_progetto() {
        let files = list(&["a.rs", "src/b.rs"]);
        let mut t = ListTracker::default();
        t.note(&files, "nuovo.rs", OnDisk::File);
        t.note(&files, "ignorato.log", OnDisk::File);
        t.note(&files, "a.rs", OnDisk::File);
        assert_eq!(all(&t, &files), ["a.rs", "src/b.rs"], "prima della verifica non cambia niente");
        assert_eq!(t.request().unwrap(), ["ignorato.log", "nuovo.rs"], "i file già in elenco non si verificano");
        assert!(t.request().is_none(), "una verifica per volta");
        let before = t.change().clone();
        assert!(t.answer(&files, &["nuovo.rs".into()]));
        assert!(!Arc::ptr_eq(&before, t.change()));
        assert_eq!(all(&t, &files), ["a.rs", "nuovo.rs", "src/b.rs"], "in ordine");
        // Salvato di nuovo: niente verifica e niente cambiamento.
        let before = t.change().clone();
        t.note(&files, "nuovo.rs", OnDisk::File);
        assert!(t.request().is_none() && Arc::ptr_eq(&before, t.change()));
    }

    #[test]
    fn cancellazione_rinomina_e_ritorno() {
        let files = list(&["a.rs", "src/b.rs", "src/c.rs", "srcx.rs"]);
        let mut t = ListTracker::default();
        t.note(&files, "a.rs", OnDisk::Gone);
        assert_eq!(all(&t, &files), ["src/b.rs", "src/c.rs", "srcx.rs"]);
        t.note(&files, "a.rs", OnDisk::File);
        assert_eq!(all(&t, &files).len(), 4, "ricreato: già del progetto, senza verifica");
        assert_eq!(t.waiting(), 0);
        // Rinomina: stesso numero di file, elenco diverso.
        t.note(&files, "a.rs", OnDisk::Gone);
        t.note(&files, "z.rs", OnDisk::File);
        let ask = t.request().unwrap();
        assert!(t.answer(&files, &ask));
        assert_eq!(all(&t, &files), ["src/b.rs", "src/c.rs", "srcx.rs", "z.rs"]);
        // Cartella cancellata: tutti i suoi file, non quelli con lo stesso inizio.
        t.note(&files, "src", OnDisk::Gone);
        assert_eq!(all(&t, &files), ["srcx.rs", "z.rs"]);
        // Un file sconosciuto sparito non cambia niente.
        let before = t.change().clone();
        t.note(&files, "mai-visto.tmp", OnDisk::Gone);
        assert!(Arc::ptr_eq(&before, t.change()));
        t.note(&files, "z.rs", OnDisk::Gone);
        assert_eq!(all(&t, &files), ["srcx.rs"]);
    }

    #[test]
    fn cancellato_durante_la_verifica() {
        let files = list(&["a.rs"]);
        let mut t = ListTracker::default();
        t.note(&files, "tmp.rs", OnDisk::File);
        let ask = t.request().unwrap();
        t.note(&files, "tmp.rs", OnDisk::Gone);
        assert!(!t.answer(&files, &ask));
        assert_eq!(all(&t, &files), ["a.rs"]);
        assert!(t.request().is_none());
    }

    #[test]
    fn rinomina_di_sole_maiuscole() {
        let files = list(&["Utils.ts"]);
        let mut t = ListTracker::default();
        t.note(&files, "Utils.ts", OnDisk::File);
        t.note(&files, "utils.ts", OnDisk::File);
        let ask = t.request().unwrap();
        assert!(t.answer(&files, &ask));
        assert_eq!(all(&t, &files), ["utils.ts"]);
    }

    #[test]
    fn elenco_riletto_dal_disco() {
        let files = list(&["a.rs"]);
        let mut t = ListTracker::default();
        for p in ["durante.rs", "prima.rs"] {
            t.note(&files, p, OnDisk::File);
        }
        let ask = t.request().unwrap();
        t.answer(&files, &ask);
        // La rilettura ha visto `prima.rs` ma non `durante.rs`, e nel frattempo `a.rs` è sparito.
        let now = list(&["a.rs", "prima.rs"]);
        t.relist(&now, &[("durante.rs".into(), OnDisk::File), ("a.rs".into(), OnDisk::Gone)]);
        assert_eq!(all(&t, &now), ["durante.rs", "prima.rs"], "senza passare da una nuova verifica");
        assert_eq!(t.waiting(), 0);
        t.relist(&list(&["durante.rs", "prima.rs"]), &[]);
        assert_eq!(**t.change(), ListChange::default());
        // Niente da cambiare: lo stesso `Arc`, chi guarda non rifà il lavoro.
        let before = t.change().clone();
        t.clear();
        assert!(Arc::ptr_eq(&before, t.change()));
    }
}
