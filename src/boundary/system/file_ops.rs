//! Operazioni sui file dell'albero (copia, spostamento, eliminazione, annulla e ripeti) su un
//! thread, per non bloccare la UI: a fine lavoro sveglia il thread UI con `Wake::Files` e
//! l'explorer ritira l'esito con [`take_done`]. Anche guardare sul disco prima di copiare è un
//! lavoro ([`Job::Plan`]): su una condivisione che non risponde ogni domanda costa secondi.
//! Le regole sui nomi e sulle destinazioni vietate sono in `entity::file_ops`.

use crate::control::input::{Wake, Waker};
use crate::entity::file_ops::{self as rules, Item, OpKind, Step, UndoEntry, Verdict};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Condvar, Mutex, OnceLock};
use std::time::Duration;

/// Quanto aspetta l'uscita dall'app la cancellazione dei backup.
const CLEANUP_WAIT: Duration = Duration::from_millis(300);
/// Inizio del nome della cartella dei backup di una sessione (segue il pid).
const BACKUP_PREFIX: &str = "spritzer-undo-";

/// Lavoro da eseguire fuori dal thread UI.
#[derive(Clone, Debug)]
pub enum Job {
    /// Cosa serve per copiare (`mv` = false) o spostare `srcs` nella cartella `dest`. `cut` =
    /// vengono da «Taglia».
    Plan { srcs: Vec<PathBuf>, dest: PathBuf, mv: bool, cut: bool },
    /// Copia o sposta le voci pianificate.
    Transfer { items: Vec<Item>, cut: bool },
    /// Sposta `paths` nei backup della sessione.
    Delete { id: u64, paths: Vec<PathBuf> },
    /// Annulla (`redo` = false) o rifà un'operazione.
    History { redo: bool, entry: UndoEntry },
    /// Quali di questi file non esistono.
    Missing { paths: Vec<PathBuf> },
}

/// Esito di un [`Job`].
#[derive(Debug)]
pub enum Outcome {
    Planned(Plan),
    Transferred { done: Done, cut: bool },
    Deleted(Deleted),
    History { redo: bool, entry: UndoEntry, done: Replayed },
    Missing(Vec<PathBuf>),
}

/// Copia o spostamento pianificato: mancano le risposte dell'utente sui nomi già presi.
#[derive(Debug, Default)]
pub struct Plan {
    pub entries: Vec<Planned>,
    /// Almeno una voce saltata perché finirebbe dentro sé stessa.
    pub forbidden: bool,
    pub mv: bool,
    pub cut: bool,
}

#[derive(Debug, PartialEq)]
pub struct Planned {
    pub src: PathBuf,
    pub name: String,
    pub target: PathBuf,
    /// Il target esiste già: percorso alternativo se si tengono entrambi.
    pub both: Option<PathBuf>,
}

/// Esito di una copia o di uno spostamento.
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

/// Esito di un'eliminazione.
#[derive(Debug, Default)]
pub struct Deleted {
    pub id: u64,
    /// Voci eliminate, con il loro backup.
    pub done: Vec<(PathBuf, PathBuf)>,
    pub errors: Vec<String>,
}

/// Esito di un annullamento o di un rifacimento.
#[derive(Debug, Default)]
pub struct Replayed {
    /// Voci tornate o andate altrove (da, a).
    pub moved: Vec<(PathBuf, PathBuf)>,
    /// Voci sparite dall'albero.
    pub removed: Vec<PathBuf>,
    /// Voci ricomparse nell'albero.
    pub added: Vec<PathBuf>,
    pub errors: Vec<String>,
}

static DONE: Mutex<Vec<Outcome>> = Mutex::new(Vec::new());

// Copie temporanee per annullare le operazioni dell'albero (sovrascritture ed eliminazioni):
// restano finché l'app è aperta e si tolgono alla chiusura (`cleanup_backups`).
static BACKUP_ROOT: OnceLock<PathBuf> = OnceLock::new();
static BACKUP_SEQ: AtomicU64 = AtomicU64::new(1);

// Lavori in corso che scrivono o leggono i backup: alla chiusura si aspettano, perché un file
// eliminato o in via di ripristino può trovarsi solo lì.
static USERS: Mutex<usize> = Mutex::new(0);
static USERS_CV: Condvar = Condvar::new();

struct BackupUse;

impl BackupUse {
    fn new() -> Self {
        *USERS.lock().unwrap_or_else(|e| e.into_inner()) += 1;
        Self
    }
}

impl Drop for BackupUse {
    fn drop(&mut self) {
        let mut n = USERS.lock().unwrap_or_else(|e| e.into_inner());
        *n = n.saturating_sub(1);
        USERS_CV.notify_all();
    }
}

fn backup_root() -> &'static Path {
    BACKUP_ROOT.get_or_init(|| std::env::temp_dir().join(format!("{BACKUP_PREFIX}{}", std::process::id())))
}

/// Nuovo percorso (non ancora esistente) nella cartella dei backup della sessione.
fn next_backup_path(original: &Path) -> std::io::Result<PathBuf> {
    let root = backup_root();
    std::fs::create_dir_all(root)?;
    let name = original.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "voce".into());
    loop {
        let n = BACKUP_SEQ.fetch_add(1, Ordering::Relaxed);
        let path = root.join(format!("{n}-{name}"));
        // Può esserci già: la cartella di un processo vecchio con lo stesso pid.
        if std::fs::symlink_metadata(&path).is_err() {
            return Ok(path);
        }
    }
}

/// Vero se `path` è dentro la cartella dei backup temporanei della sessione.
fn is_backup_path(path: &Path) -> bool {
    BACKUP_ROOT.get().is_some_and(|root| path.starts_with(root))
}

/// Sposta `path` fra i backup della sessione (per eliminarlo restando in grado di annullare).
fn backup_move(path: &Path) -> std::io::Result<PathBuf> {
    let dest = next_backup_path(path)?;
    move_path(path, &dest)?;
    Ok(dest)
}

/// Toglie la cartella dei backup temporanei (alla chiusura dell'app). Attende le eliminazioni e i
/// ripristini in corso, che altrimenti perderebbero dati; la cancellazione invece si aspetta
/// poco: quello che resta lo toglie l'avvio successivo ([`cleanup_stale_backups`]).
pub fn cleanup_backups() {
    let mut n = USERS.lock().unwrap_or_else(|e| e.into_inner());
    while *n > 0 {
        n = USERS_CV.wait(n).unwrap_or_else(|e| e.into_inner());
    }
    drop(n);
    let Some(root) = BACKUP_ROOT.get() else { return };
    let (tx, rx) = std::sync::mpsc::channel();
    let spawned = std::thread::Builder::new().name("undo-cleanup".into()).spawn(move || {
        let _ = std::fs::remove_dir_all(root);
        let _ = tx.send(());
    });
    if spawned.is_ok() {
        let _ = rx.recv_timeout(CLEANUP_WAIT);
    }
}

/// All'avvio, su un thread: toglie i backup rimasti di sessioni finite.
pub fn cleanup_stale_backups() {
    let _ = std::thread::Builder::new().name("undo-cleanup".into()).spawn(|| {
        let alive = crate::boundary::platform::os::running_pids();
        // Elenco dei processi non leggibile: nel dubbio non si tocca niente.
        if !alive.is_empty() {
            remove_stale(&std::env::temp_dir(), &alive);
        }
    });
}

fn remove_stale(temp: &Path, alive: &HashSet<u32>) {
    let Ok(dir) = std::fs::read_dir(temp) else { return };
    for e in dir.flatten() {
        if stale_backup(&e.file_name().to_string_lossy(), alive) {
            let _ = std::fs::remove_dir_all(e.path());
        }
    }
}

/// `name` è la cartella dei backup di un processo che non c'è più.
fn stale_backup(name: &str, alive: &HashSet<u32>) -> bool {
    name.strip_prefix(BACKUP_PREFIX).and_then(|pid| pid.parse::<u32>().ok()).is_some_and(|pid| !alive.contains(&pid))
}

/// Esiti pronti, da applicare sul thread UI.
pub fn take_done() -> Vec<Outcome> {
    std::mem::take(&mut *DONE.lock().unwrap_or_else(|e| e.into_inner()))
}

fn finish(out: Outcome, waker: &Waker) {
    DONE.lock().unwrap_or_else(|e| e.into_inner()).push(out);
    waker.wake(Wake::Files);
}

/// Avvia il lavoro su un thread; se non c'è un thread disponibile lo esegue subito.
pub fn spawn(job: Job, waker: Waker) {
    let backups = match &job {
        Job::Delete { .. } | Job::History { .. } => true,
        Job::Transfer { items, .. } => items.iter().any(|i| i.overwrite),
        Job::Plan { .. } | Job::Missing { .. } => false,
    };
    let guard = backups.then(BackupUse::new);
    let (j, w) = (job.clone(), waker.clone());
    let r = std::thread::Builder::new().name("file-ops".into()).spawn(move || {
        let out = execute(j);
        drop(guard);
        finish(out, &w);
    });
    if r.is_err() {
        finish(execute(job), &waker);
    }
}

/// Esegue il lavoro (bloccante).
pub fn execute(job: Job) -> Outcome {
    match job {
        Job::Plan { srcs, dest, mv, cut } => Outcome::Planned(Plan { cut, ..plan(&srcs, &dest, mv) }),
        Job::Transfer { items, cut } => Outcome::Transferred { done: run(&items), cut },
        Job::Delete { id, paths } => Outcome::Deleted(delete(id, &paths)),
        Job::History { redo, entry } => {
            let done = replay(entry.kind, if redo { &entry.forward } else { &entry.undo });
            Outcome::History { redo, entry, done }
        }
        Job::Missing { paths } => Outcome::Missing(paths.into_iter().filter(|p| !p.is_file()).collect()),
    }
}

/// Guarda sul disco le voci da copiare o spostare: quelle sparite e quelle già al loro posto si
/// saltano, nella stessa cartella la copia prende il nome «- copia».
fn plan(srcs: &[PathBuf], dest: &Path, mv: bool) -> Plan {
    let mut out = Plan { mv, ..Default::default() };
    for src in srcs {
        let Some(name) = src.file_name().map(|n| n.to_string_lossy().into_owned()) else { continue };
        if !src.exists() {
            continue;
        }
        match rules::verdict(src, dest, mv) {
            Verdict::Noop => continue,
            Verdict::Forbidden => {
                out.forbidden = true;
                continue;
            }
            Verdict::Ok => {}
        }
        let is_dir = src.is_dir();
        let free = || dest.join(rules::unique_copy_name(&name, is_dir, |c| dest.join(c).exists()));
        let same_dir = src.parent().is_some_and(|p| rules::same_path(p, dest));
        let target = dest.join(&name);
        let taken = target.exists();
        let (target, both) = if same_dir || (taken && rules::same_path(&target, src)) {
            (free(), None)
        } else if taken {
            // Sostituire una cartella che contiene la sorgente la distruggerebbe.
            if rules::is_inside(src, &target) {
                out.forbidden = true;
                continue;
            }
            (target, Some(free()))
        } else {
            (target, None)
        };
        out.entries.push(Planned { src: src.clone(), name, target, both });
    }
    out
}

/// Elimina `paths` spostandoli nei backup; le voci riuscite restano eliminate.
fn delete(id: u64, paths: &[PathBuf]) -> Deleted {
    let mut out = Deleted { id, ..Default::default() };
    for p in paths {
        match backup_move(p) {
            Ok(backup) => out.done.push((p.clone(), backup)),
            Err(err) => out.errors.push(crate::entity::i18n::fill("Impossibile eliminare:\n{}", &[&err.to_string()])),
        }
    }
    out
}

/// Esegue i passi di un annullamento o di un rifacimento.
fn replay(kind: OpKind, steps: &[Step]) -> Replayed {
    let mut out = Replayed::default();
    for step in steps {
        match step {
            Step::Move { from, to } => match move_path(from, to) {
                Ok(()) if is_backup_path(to) => {
                    if kind == OpKind::Delete {
                        out.removed.push(from.clone());
                    }
                }
                Ok(()) if is_backup_path(from) => out.added.push(to.clone()),
                Ok(()) => out.moved.push((from.clone(), to.clone())),
                Err(err) => out.errors.push(step_error(from, &err)),
            },
            Step::Copy { from, to } => match copy_recursive(from, to) {
                Ok(()) => out.added.push(to.clone()),
                Err(err) => out.errors.push(step_error(from, &err)),
            },
            Step::Remove { path } => match remove(path) {
                Ok(()) => out.removed.push(path.clone()),
                Err(err) => out.errors.push(step_error(path, &err)),
            },
        }
    }
    out
}

/// Errore di un passo, col nome della voce coinvolta.
fn step_error(p: &Path, err: &std::io::Error) -> String {
    let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| p.display().to_string());
    format!("{name}: {err}")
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

/// Elimina definitivamente un file o una cartella con tutto il contenuto.
fn remove(p: &Path) -> std::io::Result<()> {
    if std::fs::symlink_metadata(p)?.is_dir() { std::fs::remove_dir_all(p) } else { std::fs::remove_file(p) }
}

/// Sposta con `rename`; se fallisce (volumi diversi) copia e poi elimina l'originale.
fn move_path(src: &Path, dst: &Path) -> std::io::Result<()> {
    if std::fs::rename(src, dst).is_ok() {
        return Ok(());
    }
    copy_recursive(src, dst)?;
    remove(src)
}

/// Copia un file o una cartella (ricorsivamente) in `dst`, che non deve esistere.
fn copy_recursive(src: &Path, dst: &Path) -> std::io::Result<()> {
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

    #[test]
    fn plan_names_conflicts_and_forbidden() {
        let base = std::env::temp_dir().join(format!("spritzer-fops-plan-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(base.join("d/sub")).unwrap();
        for f in ["a.txt", "b.txt", "d/a.txt"] {
            std::fs::write(base.join(f), "x").unwrap();
        }
        let d = base.join("d");
        let p = plan(&[base.join("a.txt"), base.join("b.txt"), base.join("sparito.txt")], &d, true);
        assert!(p.mv && !p.forbidden);
        assert_eq!(p.entries.len(), 2, "la voce sparita si salta");
        assert_eq!(p.entries[0].both, Some(d.join("a - copia.txt")), "nome già preso: lo decide l'utente");
        assert_eq!((&p.entries[1].target, &p.entries[1].both), (&d.join("b.txt"), &None));
        // Nella stessa cartella: la copia cambia nome, lo spostamento non fa nulla.
        assert_eq!(plan(&[base.join("a.txt")], &base, false).entries[0].target, base.join("a - copia.txt"));
        assert!(plan(&[base.join("a.txt")], &base, true).entries.is_empty());
        // Una cartella dentro sé stessa.
        let p = plan(&[d.clone()], &d.join("sub"), true);
        assert!(p.forbidden && p.entries.is_empty());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn delete_and_replay_report_what_changed() {
        let base = std::env::temp_dir().join(format!("spritzer-fops-del-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        let (a, gone) = (base.join("a.txt"), base.join("non-ce.txt"));
        std::fs::write(&a, "x").unwrap();
        let d = delete(7, &[a.clone(), gone]);
        assert_eq!((d.id, d.done.len(), d.errors.len()), (7, 1, 1));
        assert!(!a.exists() && is_backup_path(&d.done[0].1));
        let steps = [Step::Move { from: a.clone(), to: d.done[0].1.clone() }];
        let back = replay(OpKind::Delete, &rules::inverse_steps(&steps));
        assert_eq!((back.added, back.errors.len()), (vec![a.clone()], 0));
        assert!(a.is_file());
        assert_eq!(replay(OpKind::Delete, &steps).removed, vec![a.clone()]);
        // Rifarlo due volte: il file non c'è più, resta l'errore.
        assert_eq!(replay(OpKind::Delete, &steps).errors.len(), 1);
        let _ = std::fs::remove_dir_all(&base);
    }

    /// Lavoro vero su un thread: sveglia la UI a esito pronto e libera i backup prima.
    #[test]
    fn spawned_job_wakes_with_its_outcome() {
        let f = std::env::temp_dir().join(format!("spritzer-fops-spawn-{}.txt", std::process::id()));
        std::fs::write(&f, "x").unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        let waker = Waker::new(move |w| {
            let _ = tx.send((w, *USERS.lock().unwrap()));
        });
        spawn(Job::Delete { id: 3, paths: vec![f.clone()] }, waker);
        assert_eq!(rx.recv_timeout(Duration::from_secs(20)).unwrap(), (Wake::Files, 0));
        let out = take_done();
        assert!(matches!(&out[..], [Outcome::Deleted(d)] if d.id == 3 && d.done.len() == 1));
        assert!(!f.exists());
    }

    #[test]
    fn only_backups_of_dead_processes_are_stale() {
        let alive = HashSet::from([10, 20]);
        assert!(stale_backup("spritzer-undo-30", &alive));
        for keep in ["spritzer-undo-10", "spritzer-undo-", "spritzer-undo-30x", "altro-30"] {
            assert!(!stale_backup(keep, &alive), "{keep}");
        }
        let base = std::env::temp_dir().join(format!("spritzer-fops-stale-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        for d in ["spritzer-undo-10", "spritzer-undo-30/1-cartella", "altro"] {
            std::fs::create_dir_all(base.join(d)).unwrap();
        }
        remove_stale(&base, &alive);
        assert!(base.join("spritzer-undo-10").is_dir() && base.join("altro").is_dir());
        assert!(!base.join("spritzer-undo-30").exists());
        let _ = std::fs::remove_dir_all(&base);
    }
}
