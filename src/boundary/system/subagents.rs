//! Subagent di Claude Code per pane: thread di background che legge il transcript principale
//! e `<sessione>\subagents\agent-*.jsonl` in modo incrementale (per offset, solo righe
//! complete) e alimenta un [`Tracker`] per pane. Sveglia la UI con `Wake::Usage` quando
//! l'elenco cambia. Poll ogni 1 s se qualcosa cambia o gira, ogni 5 s a riposo.

use super::usage::{PaneSession, Tail, claude_transcript, session_transcript, unix_now};
use crate::control::input::{Wake, Waker};
use crate::entity::subagent::{Subagent, Tracker};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Condvar, Mutex, MutexGuard, OnceLock};
use std::time::Duration;

const BUSY: Duration = Duration::from_secs(1);
const IDLE: Duration = Duration::from_secs(5);

#[derive(Default)]
struct State {
    targets: HashMap<u64, (u32, PathBuf)>,
    snaps: HashMap<u64, Vec<Subagent>>,
}

struct Hub {
    state: Mutex<State>,
    cv: Condvar,
}

static HUB: OnceLock<Hub> = OnceLock::new();

fn hub() -> &'static Hub {
    HUB.get_or_init(|| Hub { state: Mutex::new(State::default()), cv: Condvar::new() })
}

fn lock() -> MutexGuard<'static, State> {
    hub().state.lock().unwrap_or_else(|e| e.into_inner())
}

/// Avvia il thread (una volta sola) con il waker della finestra.
pub fn init(waker: Waker) {
    static STARTED: OnceLock<()> = OnceLock::new();
    if STARTED.set(()).is_ok() {
        let _ = std::thread::Builder::new().name("subagents".into()).spawn(move || worker(waker));
    }
}

/// Osserva il pane `pane_id`: `pid` = radice dei suoi processi, `cwd` = cartella corrente.
pub fn watch(pane_id: u64, pid: u32, cwd: PathBuf) {
    let mut s = lock();
    if s.targets.get(&pane_id) != Some(&(pid, cwd.clone())) {
        s.targets.insert(pane_id, (pid, cwd));
        hub().cv.notify_all();
    }
}

pub fn unwatch(pane_id: u64) {
    let mut s = lock();
    s.targets.remove(&pane_id);
    s.snaps.remove(&pane_id);
    hub().cv.notify_all();
}

/// Ultimo elenco letto per il pane (vuoto se non osservato).
pub fn snapshot(pane_id: u64) -> Vec<Subagent> {
    lock().snaps.get(&pane_id).cloned().unwrap_or_default()
}

#[derive(Default)]
struct Reader {
    transcript: Option<PathBuf>,
    main: Option<Tail>,
    subs: HashMap<String, Tail>,
    tracker: Tracker,
}

impl Reader {
    /// Legge il nuovo; restituisce true se è arrivato qualcosa.
    fn poll(&mut self, pid: u32, cwd: &Path) -> bool {
        let path = match session_transcript(pid) {
            Some(PaneSession::Transcript(p)) => Some(p),
            Some(PaneSession::Pending) => None,
            None => claude_transcript(&cwd.to_string_lossy()),
        };
        let Some(path) = path else {
            *self = Reader::default();
            return false;
        };
        if self.transcript.as_ref() != Some(&path) {
            *self = Reader { transcript: Some(path.clone()), main: Some(Tail::new(path.clone())), ..Reader::default() };
        }
        let mut changed = false;
        let tracker = &mut self.tracker;
        match self.main.as_mut().and_then(|t| t.read_new(|l| tracker.feed_main(l))) {
            Some(c) => changed |= c,
            None => {
                *self = Reader::default();
                return true;
            }
        }
        let dir = path.with_extension("").join("subagents");
        for e in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let p = e.path();
            let Some(id) = p.file_stem().and_then(|n| n.to_str()).filter(|n| n.starts_with("agent-") && p.extension().is_some_and(|x| x == "jsonl")) else { continue };
            let id = id.to_string();
            let tail = self.subs.entry(id.clone()).or_insert_with(|| Tail::new(p.clone()));
            let tracker = &mut self.tracker;
            match tail.read_new(|l| tracker.feed_sub(&id, l)) {
                Some(c) => changed |= c,
                None => {
                    self.subs.remove(&id); // troncato: riletto da capo al giro dopo
                }
            }
        }
        self.tracker.prune(unix_now().max(0) as u64 * 1000);
        changed
    }

    /// Elenco con il percorso del transcript di ogni subagent, se il file esiste.
    fn list(&self) -> Vec<Subagent> {
        let dir = self.transcript.as_ref().map(|p| p.with_extension("").join("subagents"));
        let mut v = self.tracker.list().to_vec();
        for s in &mut v {
            s.transcript = dir.as_ref().zip(s.file_stem()).map(|(d, f)| d.join(format!("{f}.jsonl"))).filter(|p| p.is_file());
        }
        v
    }
}

fn worker(waker: Waker) {
    let hub = hub();
    let mut readers: HashMap<u64, Reader> = HashMap::new();
    loop {
        let targets: Vec<(u64, u32, PathBuf)> = {
            let mut s = lock();
            if s.targets.is_empty() {
                s = hub.cv.wait_while(s, |s| s.targets.is_empty()).unwrap_or_else(|e| e.into_inner());
            }
            s.targets.iter().map(|(id, (pid, cwd))| (*id, *pid, cwd.clone())).collect()
        };
        readers.retain(|id, _| targets.iter().any(|(t, ..)| t == id));
        let mut busy = false;
        let mut updates = Vec::new();
        for (id, pid, cwd) in &targets {
            let r = readers.entry(*id).or_default();
            busy |= r.poll(*pid, cwd);
            busy |= r.tracker.list().iter().any(|s| s.status == crate::entity::subagent::SubStatus::Running);
            updates.push((*id, r.list()));
        }
        let mut woke = false;
        {
            let mut s = lock();
            for (id, list) in updates {
                if s.targets.contains_key(&id) && s.snaps.get(&id).map_or(!list.is_empty(), |old| *old != list) {
                    s.snaps.insert(id, list);
                    woke = true;
                }
            }
        }
        if woke {
            waker.wake(Wake::Usage);
        }
        let wait = if busy { BUSY } else { IDLE };
        // Dorme, ma un watch/unwatch sveglia subito.
        let s = lock();
        let _ = hub.cv.wait_timeout(s, wait);
    }
}
