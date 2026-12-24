//! Fatti della sessione di destinazione per ogni pane con un agente: file e intervalli di
//! righe letti, file modificati, compattazioni, contesto e ora dell'ultima risposta.
//!
//! Un thread di background legge in modo incrementale (per offset, solo righe complete) il
//! transcript di ciascun pane osservato e sveglia la UI con `Wake::SessionFacts` quando i dati
//! cambiano. I formati stanno in un file per agente: `claude.rs` (Claude Code), `codex.rs`
//! (Codex), `copilot.rs` (GitHub Copilot CLI) e `opencode.rs` (opencode, letto dal database
//! SQLite); tutti usano lo stesso modello comune in `entity::prompt::session`.

mod claude;
mod codex;
pub(crate) mod copilot;
pub(crate) mod opencode;
pub(crate) mod tail;
pub(crate) mod transcript;

pub(crate) use tail::Tail;

use super::usage::{Agent, Target};
use crate::control::input::{Wake, Waker};
use crate::entity::prompt::reply::ReplyFacts;
use crate::entity::prompt::session::SessionFacts;
use claude::ClaudeReader;
use codex::CodexReader;
use copilot::CopilotReader;
use opencode::OpencodeReader;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Condvar, Mutex, MutexGuard, OnceLock};
use std::time::Duration;
use transcript::{
    PaneSession, claude_transcript, copilot_sessions_dir, find_codex_rollout, find_copilot_events_in,
    opencode_db_path, session_transcript_in,
};

const BUSY: Duration = Duration::from_secs(1);
const IDLE: Duration = Duration::from_secs(5);

#[derive(Default)]
struct State {
    targets: HashMap<u64, Target>,
    snaps: HashMap<u64, SessionFacts>,
    /// Id della sessione letta per ogni pane (#171): `None` = l'agente è in una sessione nuova
    /// senza transcript; chiave assente = non ancora letta.
    sessions: HashMap<u64, Option<String>>,
    identities: HashMap<u64, Identity>,
    /// Ultima risposta testuale dell'agente (solo Claude Code), per la finestra del prompt (#185).
    replies: HashMap<u64, ReplyFacts>,
}

/// Modello e identificativo della sessione di un pane (#184): vuoti se non noti. Il modello si
/// conosce solo con Claude Code.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Identity {
    pub model: String,
    pub session: String,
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
        let _ = std::thread::Builder::new().name("session-facts".into()).spawn(move || worker(waker));
    }
}

/// Osserva il pane `pane_id` con il suo agente, processo e cartella corrente.
pub fn watch(pane_id: u64, target: Target) {
    let mut s = lock();
    if s.targets.get(&pane_id) != Some(&target) {
        s.targets.insert(pane_id, target);
        s.snaps.remove(&pane_id);
        s.sessions.remove(&pane_id);
        s.identities.remove(&pane_id);
        s.replies.remove(&pane_id);
        hub().cv.notify_all();
    }
}

pub fn unwatch(pane_id: u64) {
    let mut s = lock();
    s.targets.remove(&pane_id);
    s.snaps.remove(&pane_id);
    s.sessions.remove(&pane_id);
    s.identities.remove(&pane_id);
    s.replies.remove(&pane_id);
    hub().cv.notify_all();
}

/// Ultimi fatti letti per il pane (`None` se il pane non è osservato o la sessione non ha
/// ancora dati).
pub fn snapshot(pane_id: u64) -> Option<SessionFacts> {
    lock().snaps.get(&pane_id).cloned()
}

/// Id della sessione in corso nel pane (`/clear` ne apre una nuova): `None` se non ancora letto,
/// `Some(None)` se la sessione non ha ancora un transcript.
pub fn session_id(pane_id: u64) -> Option<Option<String>> {
    lock().sessions.get(&pane_id).cloned()
}

/// Ora dell'ultima risposta del pane, senza copiare tutti i fatti.
pub fn last_response_at(pane_id: u64) -> Option<i64> {
    lock().snaps.get(&pane_id)?.last_response_at
}

/// Modello e sessione del pane, dalla memoria del thread di lettura.
pub fn identity(pane_id: u64) -> Identity {
    lock().identities.get(&pane_id).cloned().unwrap_or_default()
}

/// Ultima risposta testuale del pane con il suo stato, se l'agente ha un lettore e i fatti ci
/// sono: `None` per agenti non supportati, transcript mancante o sessione ancora vuota (#185).
pub fn reply_facts(pane_id: u64) -> Option<ReplyFacts> {
    lock().replies.get(&pane_id).cloned()
}

/// Token di contesto del pane, senza copiare tutti i fatti.
pub fn context_tokens(pane_id: u64) -> Option<u64> {
    lock().snaps.get(&pane_id)?.context_tokens
}

/// Finestra di contesto del pane, senza copiare tutti i fatti; `None` se non è nota.
pub fn context_window(pane_id: u64) -> Option<u64> {
    lock().snaps.get(&pane_id)?.context_window
}

/// Identificativo della sessione dal percorso del transcript: nome del file (Claude Code),
/// uuid in coda al rollout (Codex), cartella di `events.jsonl` (Copilot).
fn session_id_from_path(agent: Agent, path: &std::path::Path) -> String {
    let part = match agent {
        Agent::Copilot => path.parent().and_then(|p| p.file_name()),
        _ => path.file_stem(),
    };
    let name = part.and_then(|n| n.to_str()).unwrap_or_default();
    match agent {
        Agent::Codex if name.starts_with("rollout-") => {
            name.len().checked_sub(36).and_then(|i| name.get(i..)).unwrap_or(name).to_string()
        }
        _ => name.to_string(),
    }
}

fn resolve_claude(target: &Target) -> Option<PathBuf> {
    let pids: Vec<u32> = if target.processes.is_empty() {
        target.pid.map(crate::boundary::platform::os::process_tree).unwrap_or_default()
    } else {
        target.processes.iter().map(|p| p.pid).collect()
    };
    match session_transcript_in(&pids) {
        Some(PaneSession::Transcript(p)) => Some(p),
        Some(PaneSession::Pending) => None,
        None => target
            .pane_session
            .as_deref()
            .and_then(crate::boundary::cli::statusline::pane_transcript)
            .or_else(|| claude_transcript(&target.cwd)),
    }
}

fn resolve_copilot(target: &Target, cache: &mut HashMap<PathBuf, Option<String>>) -> Option<PathBuf> {
    let root = copilot_sessions_dir()?;
    find_copilot_events_in(&root, &target.cwd, cache)
}

#[derive(Default)]
struct PaneReader {
    target: Option<Target>,
    agent: Option<Agent>,
    path: Option<PathBuf>,
    tail: Option<Tail>,
    claude: ClaudeReader,
    codex: CodexReader,
    codex_cache: HashMap<PathBuf, Option<String>>,
    copilot: CopilotReader,
    copilot_cwd_cache: HashMap<PathBuf, Option<String>>,
    opencode: OpencodeReader,
    opencode_db: Option<PathBuf>,
    opencode_session: Option<String>,
}

impl PaneReader {
    fn reset(&mut self, target: &Target) {
        self.agent = Some(target.agent);
        self.path = None;
        self.tail = None;
        self.claude = ClaudeReader::new(Some(target.cwd.clone()));
        self.codex = CodexReader::new(Some(target.cwd.clone()));
        self.codex_cache.clear();
        self.copilot = CopilotReader::new(Some(target.cwd.clone()));
        self.opencode = OpencodeReader::new(Some(target.cwd.clone()));
        self.opencode_db = None;
        self.opencode_session = None;
    }

    /// Legge il nuovo; restituisce `(cambiato, occupato)`.
    fn poll(&mut self, target: &Target) -> (bool, bool) {
        if self.target.as_ref() != Some(target) {
            self.target = Some(target.clone());
            self.reset(target);
        }
        if target.agent == Agent::OpenCode {
            let db = opencode_db_path();
            let session = db.as_deref().and_then(|db| opencode::resolve_session(db, &target.cwd, target.pid, &target.processes));
            let changed = match (db, session) {
                (Some(db), Some(sid)) => {
                    let switched = self.opencode_session.as_deref() != Some(sid.as_str())
                        || self.opencode_db.as_deref() != Some(db.as_path());
                    if switched {
                        self.opencode = OpencodeReader::new(Some(target.cwd.clone()));
                        self.opencode_db = Some(db.clone());
                        self.opencode_session = Some(sid.clone());
                    }
                    self.opencode.poll(&db, &sid) || switched
                }
                _ => {
                    let had = self.opencode_session.take().is_some();
                    self.opencode_db = None;
                    self.opencode = OpencodeReader::new(Some(target.cwd.clone()));
                    had
                }
            };
            return (changed, false);
        }
        let path = match target.agent {
            Agent::Claude => resolve_claude(target),
            Agent::Codex => find_codex_rollout(&target.cwd, &mut self.codex_cache),
            Agent::Copilot => resolve_copilot(target, &mut self.copilot_cwd_cache),
            _ => None,
        };
        // Sessione cambiata (`/clear`, `/new`): i fatti vanno ripubblicati anche se il file nuovo
        // è ancora vuoto, altrimenti resterebbero quelli di prima.
        let switched = self.path != path;
        if switched {
            self.path = path;
            self.agent = Some(target.agent);
            self.claude = ClaudeReader::new(Some(target.cwd.clone()));
            self.codex = CodexReader::new(Some(target.cwd.clone()));
            self.copilot = CopilotReader::new(Some(target.cwd.clone()));
            self.tail = None;
            if self.path.is_none() {
                return (true, false);
            }
        }
        if self.tail.is_none() {
            if let Some(p) = self.path.clone() {
                self.tail = Some(Tail::new(p));
            }
        }
        let Some(tail) = self.tail.as_mut() else { return (false, false) };
        let agent = target.agent;
        let (claude, codex, copilot) = (&mut self.claude, &mut self.codex, &mut self.copilot);
        match tail.read_new(|l| match agent {
            Agent::Claude => claude.feed_line(l),
            Agent::Codex => codex.feed_line(l),
            Agent::Copilot => copilot.feed_line(l),
            _ => {}
        }) {
            Some(changed) => (changed || switched, changed),
            None => {
                let exists = self.path.as_ref().is_some_and(|p| p.is_file());
                self.tail = None;
                self.claude = ClaudeReader::new(Some(target.cwd.clone()));
                self.codex = CodexReader::new(Some(target.cwd.clone()));
                self.copilot = CopilotReader::new(Some(target.cwd.clone()));
                if exists {
                    // Troncato: si riparte da capo al giro dopo.
                    (true, true)
                } else {
                    self.path = None;
                    (true, false)
                }
            }
        }
    }

    /// Id della sessione che si sta leggendo (nome del transcript; per Copilot la cartella).
    fn session_id(&self) -> Option<String> {
        if self.agent == Some(Agent::OpenCode) {
            return self.opencode_session.clone();
        }
        let path = self.path.as_deref()?;
        let name = match self.agent {
            Some(Agent::Copilot) => path.parent()?.file_name()?,
            _ => path.file_stem()?,
        };
        Some(name.to_str()?.to_string())
    }

    fn identity(&self) -> Identity {
        let Some(agent) = self.agent else { return Identity::default() };
        let session = match agent {
            Agent::OpenCode => self.opencode_session.clone().unwrap_or_default(),
            _ => self.path.as_deref().map(|p| session_id_from_path(agent, p)).unwrap_or_default(),
        };
        let model = if agent == Agent::Claude { self.claude.model().to_string() } else { String::new() };
        Identity { model, session }
    }

    fn facts(&self) -> SessionFacts {
        match self.agent {
            Some(Agent::Codex) => self.codex.facts().clone(),
            Some(Agent::Copilot) => self.copilot.facts().clone(),
            Some(Agent::OpenCode) => self.opencode.facts().clone(),
            _ => {
                let mut facts = self.claude.facts().clone();
                if facts.context_tokens.is_some() {
                    let session = self.path.as_deref().and_then(|p| p.file_stem()).and_then(|n| n.to_str());
                    facts.autocompact_window = super::usage::claude_autocompact_window(self.claude.model(), session.unwrap_or_default());
                    facts.context_window = super::usage::claude_context_window(self.claude.model(), session.unwrap_or_default());
                }
                facts
            }
        }
    }

    /// Ultima risposta testuale, solo per l'agente che ha un lettore del transcript (#185).
    fn reply_facts(&self) -> Option<ReplyFacts> {
        match self.agent {
            Some(Agent::Claude) => self.claude.reply_facts(),
            _ => None,
        }
    }
}

fn worker(waker: Waker) {
    let hub = hub();
    let mut readers: HashMap<u64, PaneReader> = HashMap::new();
    loop {
        let targets: Vec<(u64, Target)> = {
            let mut s = lock();
            if s.targets.is_empty() {
                s = hub.cv.wait_while(s, |s| s.targets.is_empty()).unwrap_or_else(|e| e.into_inner());
            }
            s.targets.iter().map(|(id, t)| (*id, t.clone())).collect()
        };
        readers.retain(|id, _| targets.iter().any(|(t, _)| t == id));
        let mut busy = false;
        let mut updates = Vec::new();
        for (id, target) in &targets {
            let r = readers.entry(*id).or_default();
            let (changed, active) = r.poll(target);
            busy |= active;
            updates.push((*id, changed));
        }
        let mut woke = false;
        {
            let mut s = lock();
            for (id, changed) in updates {
                if !s.targets.contains_key(&id) {
                    continue;
                }
                let identity = readers.get(&id).map(PaneReader::identity).unwrap_or_default();
                if s.identities.get(&id) != Some(&identity) {
                    woke |= s.identities.contains_key(&id) || identity != Identity::default();
                    s.identities.insert(id, identity);
                }
                // I fatti si copiano solo quando cambiano (o quando il pane non ne ha ancora):
                // una sessione lunga ha migliaia di letture e il giro è ogni secondo.
                let session = readers.get(&id).and_then(PaneReader::session_id);
                if s.sessions.get(&id) != Some(&session) {
                    s.sessions.insert(id, session);
                    woke = true;
                }
                // La risposta può cambiare anche senza cambi nei fatti (nuovo turno senza testo
                // ancora): la si rilegge quando il transcript è cresciuto.
                if changed || !s.replies.contains_key(&id) {
                    let reply = readers.get(&id).and_then(PaneReader::reply_facts);
                    if reply.as_ref() != s.replies.get(&id) {
                        match reply {
                            Some(r) => {
                                s.replies.insert(id, r);
                            }
                            None => {
                                s.replies.remove(&id);
                            }
                        }
                        woke = true;
                    }
                }
                if !changed && s.snaps.contains_key(&id) {
                    continue;
                }
                let facts = readers.get(&id).map(PaneReader::facts).unwrap_or_default();
                let changed = match s.snaps.get(&id) {
                    Some(old) => old != &facts,
                    None => !facts.is_empty(),
                };
                if changed {
                    if facts.is_empty() {
                        s.snaps.remove(&id);
                    } else {
                        s.snaps.insert(id, facts);
                    }
                    woke = true;
                }
            }
        }
        if woke {
            waker.wake(Wake::SessionFacts);
        }
        let wait = if busy { BUSY } else { IDLE };
        let s = lock();
        let _ = hub.cv.wait_timeout(s, wait);
    }
}

pub(crate) mod reply;
pub use reply::{read_transcript, reply_agent, ReplyReader};

#[cfg(test)]
mod identity_tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn session_id_comes_from_the_transcript_path() {
        let id = "0199f3a2-7b1c-7d40-9a11-2f3c4d5e6f70";
        assert_eq!(session_id_from_path(Agent::Claude, Path::new(&format!("p/{id}.jsonl"))), id);
        let rollout = format!("p/rollout-2026-12-22T10-00-00-{id}.jsonl");
        assert_eq!(session_id_from_path(Agent::Codex, Path::new(&rollout)), id);
        assert_eq!(session_id_from_path(Agent::Codex, Path::new("p/rollout-abc.jsonl")), "rollout-abc");
        assert_eq!(session_id_from_path(Agent::Copilot, Path::new("p/sess-1/events.jsonl")), "sess-1");
    }
}
