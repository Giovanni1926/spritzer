//! Aggiornamento automatico dell'albero dei file: osserva la cartella radice dell'albero
//! ([`crate::boundary::platform::watch`]) e accumula i percorsi creati, eliminati o rinominati.
//! Al primo cambiamento sveglia la UI (`Wake::Fs`); la UI raggruppa i risvegli con un timer e
//! legge tutto con [`Monitor::take`]. Le cartelle mai mostrate (`.git`, `target`,
//! `node_modules`) non contano: build e git non fanno rileggere l'albero.

use crate::boundary::platform::watch::{self, Watch};
use crate::control::input::{Wake, Waker};
use crate::entity::file_tree::HIDDEN;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex};

/// Oltre questo numero di percorsi in attesa si smette di accumulare e si rilegge tutto.
const MAX_PENDING: usize = 512;

/// Cambiamenti accumulati dall'ultima lettura.
#[derive(Default, Debug)]
pub struct Changes {
    pub paths: Vec<PathBuf>,
    /// Notifiche perse o troppe: va riletto tutto l'albero.
    pub overflow: bool,
}

#[derive(Default)]
struct Pending {
    changes: Changes,
    /// UI già svegliata e non ancora passata da `take`.
    woken: bool,
}

pub struct Monitor {
    waker: Waker,
    root: PathBuf,
    watch: Option<Watch>,
    pending: Arc<Mutex<Pending>>,
}

impl Monitor {
    pub fn new(waker: Waker) -> Self {
        Self { waker, root: PathBuf::new(), watch: None, pending: Arc::default() }
    }

    /// Cartella da osservare (`None` = nessuna, per esempio con l'explorer nascosto). Non fa
    /// nulla se è già quella. Non blocca: la cartella si apre nel thread dell'osservatore.
    pub fn set_root(&mut self, root: Option<&Path>) {
        let root = root.filter(|r| !r.as_os_str().is_empty());
        if root == Some(self.root.as_path()) || (root.is_none() && self.root.as_os_str().is_empty()) {
            return;
        }
        self.watch = None;
        self.root = root.map(Path::to_path_buf).unwrap_or_default();
        // Accumulo nuovo: l'osservatore di prima può finire dopo, e consegna in quello vecchio.
        self.pending = Arc::default();
        let Some(root) = root else { return };
        let (pending, waker, base) = (self.pending.clone(), self.waker.clone(), root.to_path_buf());
        self.watch = watch::watch(
            root,
            Box::new(move |paths| {
                let mut p = pending.lock().unwrap();
                match paths {
                    None => p.changes.overflow = true,
                    Some(list) => {
                        for path in list.into_iter().filter(|x| !hidden(x, &base)) {
                            if p.changes.paths.len() >= MAX_PENDING {
                                p.changes.overflow = true;
                                break;
                            }
                            if !p.changes.paths.contains(&path) {
                                p.changes.paths.push(path);
                            }
                        }
                    }
                }
                let wake = !p.woken && (p.changes.overflow || !p.changes.paths.is_empty());
                p.woken |= wake;
                drop(p);
                if wake {
                    waker.wake(Wake::Fs);
                }
            }),
        );
    }

    /// Cambiamenti accumulati, che vengono svuotati.
    pub fn take(&self) -> Changes {
        let mut p = self.pending.lock().unwrap();
        p.woken = false;
        std::mem::take(&mut p.changes)
    }
}

/// Vero se `path` sta (o è) in una cartella mai mostrata dall'albero.
fn hidden(path: &Path, root: &Path) -> bool {
    path.strip_prefix(root)
        .unwrap_or(path)
        .components()
        .any(|c| matches!(c, Component::Normal(n) if HIDDEN.iter().any(|h| n.eq_ignore_ascii_case(h))))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn hidden_folders_are_ignored() {
        let root = Path::new("C:\\progetto");
        assert!(hidden(&root.join(".git").join("index.lock"), root));
        assert!(hidden(&root.join("target").join("debug").join("x.o"), root));
        assert!(hidden(&root.join("web").join("node_modules"), root));
        assert!(!hidden(&root.join("src").join("nuovo.rs"), root));
        assert!(!hidden(&root.join("targets.txt"), root));
    }

    #[test]
    fn reports_new_files_and_folders() {
        let base = std::env::temp_dir().join(format!("spritzer-fswatch-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(base.join("target")).unwrap();
        let mut m = Monitor::new(Waker::default());
        m.set_root(Some(&base));
        assert!(m.watch.is_some());
        let deadline = Instant::now() + Duration::from_secs(10);
        let mut seen: Vec<PathBuf> = Vec::new();
        // L'osservatore parte nel suo thread: si ripetono le modifiche finché non le vede.
        while Instant::now() < deadline && !(seen.contains(&base.join("nuovo.txt")) && seen.contains(&base.join("cartella"))) {
            let _ = std::fs::remove_file(base.join("nuovo.txt"));
            let _ = std::fs::remove_dir(base.join("cartella"));
            std::fs::write(base.join("target").join("ignorato.o"), "x").unwrap();
            std::fs::write(base.join("nuovo.txt"), "x").unwrap();
            std::fs::create_dir(base.join("cartella")).unwrap();
            std::thread::sleep(Duration::from_millis(20));
            seen.extend(m.take().paths);
        }
        assert!(seen.contains(&base.join("nuovo.txt")), "{seen:?}");
        assert!(seen.contains(&base.join("cartella")), "{seen:?}");
        assert!(!seen.iter().any(|p| p.starts_with(base.join("target"))), "{seen:?}");
        m.set_root(None);
        assert!(m.watch.is_none());
        let _ = std::fs::remove_dir_all(&base);
    }

    /// Cambio di cartella: le notifiche in ritardo dell'osservatore di prima non arrivano più.
    #[test]
    fn changing_folder_drops_late_notifications() {
        let base = std::env::temp_dir().join(format!("spritzer-fswatch-late-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        for d in ["a", "b"] {
            std::fs::create_dir_all(base.join(d)).unwrap();
        }
        let mut m = Monitor::new(Waker::default());
        m.set_root(Some(&base.join("a")));
        let old = m.pending.clone();
        m.set_root(Some(&base.join("b")));
        old.lock().unwrap().changes.paths.push(base.join("a").join("tardi.txt"));
        assert!(m.take().paths.is_empty());
        // Una cartella che non esiste non dà notifiche e non blocca chi la chiede.
        m.set_root(Some(&base.join("non-esiste")));
        assert!(m.take().paths.is_empty());
        let _ = std::fs::remove_dir_all(&base);
    }
}
