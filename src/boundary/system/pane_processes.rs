//! Processi dei pane (radice e discendenti), letti da un thread a parte.
//!
//! Servono a riconoscere un agente avviato dentro una shell e a legargli la sua sessione. L'elenco
//! dei processi di Windows costa diversi millisecondi e il disegno lo chiede per ogni pane più volte
//! al secondo: qui [`of`] risponde sempre subito con l'ultima lettura, e il thread rifà una lettura
//! sola per tutti i pane al massimo ogni [`EVERY`]. Se qualcosa è cambiato sveglia la finestra.

use crate::boundary::platform::os::{self, ProcessInfo};
use crate::control::input::{Wake, Waker};
use std::collections::HashMap;
use std::sync::{Condvar, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

/// Intervallo minimo fra due letture.
const EVERY: Duration = Duration::from_millis(500);
/// Un pane che nessuno chiede più da così tanto si dimentica.
const FORGET: Duration = Duration::from_secs(30);

struct Pane {
    asked: Instant,
    list: Vec<ProcessInfo>,
}

#[derive(Default)]
struct State {
    panes: HashMap<u32, Pane>,
    /// Qualcuno ha chiesto dopo l'ultima lettura.
    wanted: bool,
}

impl State {
    /// Ultimi processi noti di `pid` (vuoto finché non sono stati letti) e la richiesta di rileggerli.
    fn ask(&mut self, pid: u32, now: Instant) -> Vec<ProcessInfo> {
        self.wanted = true;
        let pane = self.panes.entry(pid).or_insert_with(|| Pane { asked: now, list: Vec::new() });
        pane.asked = now;
        pane.list.clone()
    }

    /// Pane da leggere adesso, senza quelli dimenticati.
    fn begin(&mut self, now: Instant) -> Vec<u32> {
        self.wanted = false;
        self.panes.retain(|_, p| now.saturating_duration_since(p.asked) < FORGET);
        self.panes.keys().copied().collect()
    }

    /// Mette le liste lette; `true` se almeno una è cambiata.
    fn done(&mut self, read: Vec<(u32, Vec<ProcessInfo>)>) -> bool {
        let mut changed = false;
        for (pid, list) in read {
            if let Some(p) = self.panes.get_mut(&pid)
                && p.list != list
            {
                p.list = list;
                changed = true;
            }
        }
        changed
    }
}

struct Hub {
    state: Mutex<State>,
    ring: Condvar,
}

static HUB: OnceLock<Hub> = OnceLock::new();
static STARTED: OnceLock<()> = OnceLock::new();

fn hub() -> &'static Hub {
    HUB.get_or_init(|| Hub { state: Mutex::default(), ring: Condvar::new() })
}

fn lock() -> MutexGuard<'static, State> {
    hub().state.lock().unwrap_or_else(|e| e.into_inner())
}

/// Avvia il thread (una volta sola) con il waker della finestra.
pub fn init(waker: Waker) {
    if STARTED.set(()).is_ok() {
        let _ = std::thread::Builder::new().name("pane-processes".into()).stack_size(256 * 1024).spawn(move || worker(&waker));
    }
}

/// Processi del pane con radice `pid`, secondo l'ultima lettura. Non aspetta mai.
pub fn of(pid: Option<u32>) -> Vec<ProcessInfo> {
    let Some(pid) = pid else { return Vec::new() };
    let list = lock().ask(pid, Instant::now());
    hub().ring.notify_one();
    list
}

fn worker(waker: &Waker) {
    loop {
        let mut s = lock();
        while !s.wanted {
            s = hub().ring.wait(s).unwrap_or_else(|e| e.into_inner());
        }
        let pids = s.begin(Instant::now());
        drop(s);
        let lists = os::process_trees_info(&pids);
        if lock().done(pids.into_iter().zip(lists).collect()) {
            waker.wake(Wake::Usage);
        }
        // Una richiesta arrivata nel frattempo si serve alla fine dell'intervallo.
        std::thread::sleep(EVERY);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn process(pid: u32, name: &str) -> ProcessInfo {
        ProcessInfo { pid, parent: 0, name: name.into(), cmdline: String::new() }
    }

    #[test]
    fn answers_at_once_and_reports_only_changes() {
        let now = Instant::now();
        let mut s = State::default();
        assert!(s.ask(10, now).is_empty(), "prima della lettura non si sa niente");
        assert!(s.wanted);
        assert_eq!(s.begin(now), [10]);
        assert!(!s.wanted);
        assert!(s.done(vec![(10, vec![process(10, "pwsh.exe")])]));
        assert_eq!(s.ask(10, now).len(), 1);
        // La stessa lettura non risveglia la finestra: niente ridisegni a vuoto.
        assert!(!s.done(vec![(10, vec![process(10, "pwsh.exe")])]));
        assert!(s.done(vec![(10, vec![process(10, "pwsh.exe"), process(11, "claude.exe")])]));
        // Una lettura per un pane già dimenticato non lo riporta.
        assert!(!s.done(vec![(99, vec![process(99, "x")])]));
        assert!(s.begin(now + FORGET).is_empty());
    }
}
