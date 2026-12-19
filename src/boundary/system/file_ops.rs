//! Copia e spostamento di file e cartelle su un thread, per non bloccare la UI: a fine lavoro
//! sveglia il thread UI con `Wake::Files` e l'explorer ritira l'esito con [`take_done`].
//! Le regole sui nomi e sulle destinazioni vietate sono in `entity::file_ops`.

use crate::control::input::{Wake, Waker};
use crate::entity::file_ops::{Item, Step};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

/// Esito di un lavoro.
#[derive(Debug, Default)]
pub struct Done {
    /// Voci spostate con successo (da, a): chi aveva aperto quei file ne segue il nuovo percorso.
    pub moved: Vec<(PathBuf, PathBuf)>,
    /// Voci copiate con successo (da, a).
    pub copied: Vec<(PathBuf, PathBuf)>,
    /// Cartelle di destinazione (da espandere e mostrare).
    pub dests: Vec<PathBuf>,
    /// Errori incontrati (le altre voci sono state fatte comunque).
    pub errors: Vec<String>,
    /// Almeno uno spostamento riuscito (gli appunti «taglia» vanno svuotati).
    pub any_move: bool,
    /// Passi eseguiti con successo, in ordine (compresi i backup delle sovrascritture).
    pub steps: Vec<Step>,
}

static DONE: Mutex<Vec<Done>> = Mutex::new(Vec::new());

// Copie temporanee per annullare le operazioni dell'albero (sovrascritture ed eliminazioni):
// restano finché l'app è aperta e si tolgono alla chiusura (`cleanup_backups`).
static BACKUP_ROOT: OnceLock<PathBuf> = OnceLock::new();
static BACKUP_SEQ: AtomicU64 = AtomicU64::new(1);

fn backup_root() -> &'static Path {
    BACKUP_ROOT.get_or_init(|| std::env::temp_dir().join(format!("spritzer-undo-{}", std::process::id())))
}

/// Nuovo percorso (non ancora esistente) nella cartella dei backup della sessione.
fn next_backup_path(original: &Path) -> std::io::Result<PathBuf> {
    let root = backup_root();
    std::fs::create_dir_all(root)?;
    let name = original.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "voce".into());
    let n = BACKUP_SEQ.fetch_add(1, Ordering::Relaxed);
    Ok(root.join(format!("{n}-{name}")))
}

/// Vero se `path` è dentro la cartella dei backup temporanei della sessione.
pub fn is_backup_path(path: &Path) -> bool {
    BACKUP_ROOT.get().is_some_and(|root| path.starts_with(root))
}

/// Sposta `path` fra i backup della sessione (per eliminarlo restando in grado di annullare).
pub fn backup_move(path: &Path) -> std::io::Result<PathBuf> {
    let dest = next_backup_path(path)?;
    move_path(path, &dest)?;
    Ok(dest)
}

/// Toglie la cartella dei backup temporanei (alla chiusura dell'app).
pub fn cleanup_backups() {
    if let Some(root) = BACKUP_ROOT.get() {
        let _ = std::fs::remove_dir_all(root);
    }
}

/// Esiti pronti, da applicare sul thread UI.
pub fn take_done() -> Vec<Done> {
    std::mem::take(&mut *DONE.lock().unwrap_or_else(|e| e.into_inner()))
}

/// Avvia il lavoro su un thread; se non c'è un thread disponibile lo esegue subito.
pub fn spawn(items: Vec<Item>, waker: Waker) {
    let job = items.clone();
    let w = waker.clone();
    let r = std::thread::Builder::new().name("file-ops".into()).spawn(move || {
        let done = run(&job);
        DONE.lock().unwrap_or_else(|e| e.into_inner()).push(done);
        w.wake(Wake::Files);
    });
    if r.is_err() {
        let done = run(&items);
        DONE.lock().unwrap_or_else(|e| e.into_inner()).push(done);
        waker.wake(Wake::Files);
    }
}

/// Esegue le voci in ordine, raccogliendo gli errori.
pub fn run(items: &[Item]) -> Done {
    let mut done = Done::default();
    for it in items {
        match run_item(it) {
            Ok(steps) => {
                done.steps.extend(steps);
                if let Some(d) = it.target.parent() {
                    let d = d.to_path_buf();
                    if !done.dests.contains(&d) {
                        done.dests.push(d);
                    }
                }
                if it.mv {
                    done.moved.push((it.src.clone(), it.target.clone()));
                    done.any_move = true;
                } else {
                    done.copied.push((it.src.clone(), it.target.clone()));
                }
            }
            Err(e) => {
                let name = it.src.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                done.errors.push(format!("{name}: {e}"));
            }
        }
    }
    done
}

fn run_item(it: &Item) -> std::io::Result<Vec<Step>> {
    let mut steps = Vec::new();
    let mut backup = None;
    if it.overwrite && std::fs::symlink_metadata(&it.target).is_ok() {
        let b = next_backup_path(&it.target)?;
        move_path(&it.target, &b)?;
        steps.push(Step::Move { from: it.target.clone(), to: b.clone() });
        backup = Some(b);
    }
    let r = if it.mv { move_path(&it.src, &it.target) } else { copy_recursive(&it.src, &it.target) };
    match r {
        Ok(()) => {
            steps.push(if it.mv {
                Step::Move { from: it.src.clone(), to: it.target.clone() }
            } else {
                Step::Copy { from: it.src.clone(), to: it.target.clone() }
            });
            Ok(steps)
        }
        Err(e) => {
            // Se la sostituzione non è riuscita, rimette a posto quello che c'era prima.
            if let Some(b) = backup {
                let _ = move_path(&b, &it.target);
            }
            Err(e)
        }
    }
}

fn remove(p: &Path) -> std::io::Result<()> {
    if std::fs::symlink_metadata(p)?.is_dir() { std::fs::remove_dir_all(p) } else { std::fs::remove_file(p) }
}

/// Elimina definitivamente `path` (per l'inverso di una copia): un file o una cartella con tutto
/// il contenuto.
pub fn delete_path(path: &Path) -> std::io::Result<()> {
    remove(path)
}

/// Sposta con `rename`; se fallisce (volumi diversi) copia e poi elimina l'originale.
pub fn move_path(src: &Path, dst: &Path) -> std::io::Result<()> {
    if std::fs::rename(src, dst).is_ok() {
        return Ok(());
    }
    copy_recursive(src, dst)?;
    remove(src)
}

/// Copia un file o una cartella (ricorsivamente) in `dst`, che non deve esistere.
pub fn copy_recursive(src: &Path, dst: &Path) -> std::io::Result<()> {
    if std::fs::metadata(src)?.is_dir() {
        std::fs::create_dir(dst)?;
        for e in std::fs::read_dir(src)? {
            let e = e?;
            copy_recursive(&e.path(), &dst.join(e.file_name()))?;
        }
    } else {
        std::fs::copy(src, dst)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copy_and_move_tree() {
        let base = std::env::temp_dir().join(format!("spritzer-fops-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(base.join("a/sub")).unwrap();
        std::fs::create_dir_all(base.join("dest")).unwrap();
        std::fs::write(base.join("a/sub/f.txt"), "x").unwrap();
        std::fs::write(base.join("a/g.txt"), "y").unwrap();
        let copy = Item { src: base.join("a"), target: base.join("dest/a"), mv: false, overwrite: false };
        let d = run(&[copy]);
        assert!(d.errors.is_empty(), "{:?}", d.errors);
        assert_eq!(std::fs::read_to_string(base.join("dest/a/sub/f.txt")).unwrap(), "x");
        assert!(base.join("a/g.txt").exists());
        // Spostamento con sovrascrittura.
        let mv = Item { src: base.join("a"), target: base.join("dest/a"), mv: true, overwrite: true };
        let d = run(&[mv]);
        assert!(d.errors.is_empty() && d.any_move && d.moved.len() == 1);
        assert!(!base.join("a").exists());
        assert!(base.join("dest/a/g.txt").exists());
        // Errore: sorgente inesistente.
        let bad = Item { src: base.join("nope"), target: base.join("dest/nope"), mv: false, overwrite: false };
        assert_eq!(run(&[bad]).errors.len(), 1);
        let _ = std::fs::remove_dir_all(&base);
    }
}
