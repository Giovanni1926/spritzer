//! Copia e spostamento di file e cartelle su un thread, per non bloccare la UI: a fine lavoro
//! sveglia il thread UI con `Wake::Files` e l'explorer ritira l'esito con [`take_done`].
//! Le regole sui nomi e sulle destinazioni vietate sono in `entity::file_ops`.

use crate::control::input::{Wake, Waker};
use crate::entity::file_ops::Item;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// Esito di un lavoro.
#[derive(Debug, Default)]
pub struct Done {
    /// Voci spostate con successo (da, a): chi aveva aperto quei file ne segue il nuovo percorso.
    pub moved: Vec<(PathBuf, PathBuf)>,
    /// Cartelle di destinazione (da espandere e mostrare).
    pub dests: Vec<PathBuf>,
    /// Errori incontrati (le altre voci sono state fatte comunque).
    pub errors: Vec<String>,
    /// Almeno uno spostamento riuscito (gli appunti «taglia» vanno svuotati).
    pub any_move: bool,
}

static DONE: Mutex<Vec<Done>> = Mutex::new(Vec::new());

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
            Ok(()) => {
                if let Some(d) = it.target.parent() {
                    let d = d.to_path_buf();
                    if !done.dests.contains(&d) {
                        done.dests.push(d);
                    }
                }
                if it.mv {
                    done.moved.push((it.src.clone(), it.target.clone()));
                    done.any_move = true;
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

fn run_item(it: &Item) -> std::io::Result<()> {
    if it.overwrite && std::fs::symlink_metadata(&it.target).is_ok() {
        remove(&it.target)?;
    }
    if it.mv { move_path(&it.src, &it.target) } else { copy_recursive(&it.src, &it.target) }
}

fn remove(p: &Path) -> std::io::Result<()> {
    if std::fs::symlink_metadata(p)?.is_dir() { std::fs::remove_dir_all(p) } else { std::fs::remove_file(p) }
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
