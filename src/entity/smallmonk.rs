//! Regole pure dell'analista di SmallMonk (#273): stato, coda delle richieste e tempi.
//!
//! Il processo della CLI vive in `boundary::system::smallmonk`; qui stanno le decisioni che non
//! dipendono dal processo né dal tempo reale: quale richiesta parte (una alla volta, in ordine),
//! quando scade, quando l'analista si spegne per inattività e con quali scelte predefinite.
//!
//! I tempi si provano passando un `Instant` esplicito: nessun test aspetta cinque minuti.

use crate::entity::chat::Engine;
use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// Nome della cartella vuota di Spritzer in cui gira l'analista (`%LOCALAPPDATA%\spritzer\smallmonk`).
pub const FOLDER: &str = "smallmonk";
/// Dopo questo tempo senza richieste l'analista si spegne.
pub const IDLE: Duration = Duration::from_secs(5 * 60);
/// Tempo massimo di una richiesta, dall'invio alla risposta.
pub const REQUEST: Duration = Duration::from_secs(120);
/// Motore e modello predefiniti: Claude Code con Haiku.
pub const DEFAULT_ENGINE: Engine = Engine::Claude;
pub const DEFAULT_MODEL: &str = "haiku";

/// Motori che possono fare da analista: quelli da cui si possono escludere server MCP, plugin e
/// hook dell'utente. Antigravity non lo permette. È la sola regola, per impostazioni e avvio.
pub const ENGINES: [Engine; 4] = [Engine::Claude, Engine::Codex, Engine::Opencode, Engine::Copilot];

pub fn can_analyze(engine: Engine) -> bool {
    ENGINES.contains(&engine)
}

/// Perché l'analista non è disponibile quando fra i motori installati (`installed`) non ce n'è
/// nessuno che possa farlo.
pub fn no_engine_reason(installed: &[Engine]) -> Option<&'static str> {
    (!installed.is_empty() && !installed.iter().any(|e| can_analyze(*e)))
        .then_some("nessun motore adatto: Antigravity non permette di escludere MCP, plugin e hook")
}

/// Tempi dell'analista (predefiniti: 5 minuti di riposo, 2 minuti per richiesta).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Timings {
    pub request: Duration,
    pub idle: Duration,
}

impl Default for Timings {
    fn default() -> Self {
        Self { request: REQUEST, idle: IDLE }
    }
}

/// Scelte con cui avviare l'agente dell'analista.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settings {
    pub engine: Engine,
    /// Riga di comando della configurazione (`claude_command` e simili); vuota = predefinita.
    pub command: String,
    /// Modello scelto; vuoto = predefinito dell'agente.
    pub model: String,
    /// Livello di ragionamento; vuoto = predefinito dell'agente.
    pub effort: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            engine: DEFAULT_ENGINE,
            command: String::new(),
            model: DEFAULT_MODEL.to_string(),
            effort: String::new(),
        }
    }
}

impl Settings {
    /// Modello predefinito di un motore: Haiku per Claude Code, vuoto (scelta dell'agente) per gli altri.
    pub fn default_model(engine: Engine) -> &'static str {
        if engine == DEFAULT_ENGINE { DEFAULT_MODEL } else { "" }
    }
}

/// Stato del processo dell'analista.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum State {
    /// Nessun processo acceso.
    #[default]
    Stopped,
    /// Processo avviato, non ancora pronto.
    Starting,
    /// Processo pronto e senza richieste in corso.
    Ready,
    /// Una richiesta è in corso.
    Busy,
}

impl State {
    /// C'è un processo acceso (in avvio, pronto o al lavoro).
    pub fn is_on(self) -> bool {
        self != State::Stopped
    }
}

/// Una richiesta dell'analista: id restituito a chi aspetta l'esito e testo da mandare.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Request {
    pub id: u64,
    pub text: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Active {
    id: u64,
    deadline: Instant,
}

/// Coda e tempi dell'analista: stato del processo, richieste in attesa, richiesta in corso con
/// la sua scadenza e il momento da cui si conta il riposo.
#[derive(Clone, Debug)]
pub struct Scheduler {
    timings: Timings,
    state: State,
    waiting: VecDeque<Request>,
    active: Option<Active>,
    idle_since: Option<Instant>,
}

impl Default for Scheduler {
    fn default() -> Self {
        Self::new(Timings::default())
    }
}

impl Scheduler {
    pub fn new(timings: Timings) -> Self {
        Self { timings, state: State::Stopped, waiting: VecDeque::new(), active: None, idle_since: None }
    }

    pub fn timings(&self) -> Timings {
        self.timings
    }

    pub fn state(&self) -> State {
        self.state
    }

    /// Richieste in attesa (senza quella in corso).
    pub fn waiting(&self) -> usize {
        self.waiting.len()
    }

    /// Id della richiesta in corso.
    pub fn active(&self) -> Option<u64> {
        self.active.map(|a| a.id)
    }

    /// Mette una richiesta in coda; l'ordine è quello di arrivo.
    pub fn enqueue(&mut self, id: u64, text: impl Into<String>) {
        self.waiting.push_back(Request { id, text: text.into() });
    }

    /// Comincia l'avvio del processo (da fermo).
    pub fn begin(&mut self) {
        if self.state == State::Stopped {
            self.state = State::Starting;
            self.idle_since = None;
        }
    }

    /// Il processo è pronto: comincia il conto alla rovescia del riposo finché non arriva una richiesta.
    pub fn ready(&mut self, now: Instant) {
        if self.state == State::Starting || (self.state == State::Ready && self.active.is_none() && self.waiting.is_empty()) {
            self.state = State::Ready;
            self.idle_since = Some(now);
        }
    }

    /// Fa partire la prima richiesta in coda, se non ce n'è già una in corso e il processo è pronto
    /// (o in avvio). Restituisce la richiesta e ne segna la scadenza.
    pub fn start_request(&mut self, now: Instant) -> Option<Request> {
        if self.active.is_some() || !matches!(self.state, State::Ready | State::Starting) {
            return None;
        }
        let request = self.waiting.pop_front()?;
        self.active = Some(Active { id: request.id, deadline: now + self.timings.request });
        self.state = State::Busy;
        self.idle_since = None;
        Some(request)
    }

    /// La richiesta `id` è finita (bene o male): il processo va spento o riavviato pulito.
    pub fn finish(&mut self, id: u64) -> bool {
        if self.active.is_some_and(|a| a.id == id) {
            self.active = None;
            self.state = State::Stopped;
            self.idle_since = None;
            true
        } else {
            false
        }
    }

    /// La richiesta `id` non serve più: la toglie dalla coda, o la finisce se è in corso. `true` se
    /// era in corso, e allora il processo va spento o riavviato pulito.
    pub fn cancel(&mut self, id: u64) -> bool {
        self.waiting.retain(|r| r.id != id);
        self.finish(id)
    }

    /// Richiesta in corso scaduta: la toglie e restituisce il suo id.
    pub fn expire(&mut self, now: Instant) -> Option<u64> {
        let active = self.active.filter(|a| a.deadline <= now)?;
        self.active = None;
        self.state = State::Stopped;
        self.idle_since = None;
        Some(active.id)
    }

    /// Scadenza della richiesta in corso.
    pub fn deadline(&self) -> Option<Instant> {
        self.active.map(|a| a.deadline)
    }

    /// Quando il processo pronto e senza richieste si spegne per riposo.
    pub fn idle_deadline(&self) -> Option<Instant> {
        if self.state != State::Ready || self.active.is_some() || !self.waiting.is_empty() {
            return None;
        }
        self.idle_since.map(|s| s + self.timings.idle)
    }

    pub fn idle_due(&self, now: Instant) -> bool {
        self.idle_deadline().is_some_and(|d| d <= now)
    }

    /// Ferma lo stato e la richiesta in corso, se c'è: ne restituisce l'id.
    pub fn stop(&mut self) -> Option<u64> {
        let id = self.active.take().map(|a| a.id);
        self.state = State::Stopped;
        self.idle_since = None;
        id
    }

    /// Ferma tutto e svuota la coda: restituisce le richieste rimaste in attesa.
    pub fn shutdown(&mut self) -> Vec<Request> {
        self.stop();
        self.waiting.drain(..).collect()
    }

    /// Svuota la coda senza toccare la richiesta in corso (per esempio quando l'avvio del
    /// processo fallisce prima di mandarle).
    pub fn take_waiting(&mut self) -> Vec<Request> {
        self.waiting.drain(..).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t0() -> Instant {
        Instant::now()
    }

    #[test]
    fn default_settings_and_timings() {
        assert_eq!(Settings::default().engine, Engine::Claude);
        assert_eq!(Settings::default().model, "haiku");
        assert_eq!(Settings::default().effort, "");
        assert_eq!(Settings::default_model(Engine::Claude), "haiku");
        assert_eq!(Settings::default_model(Engine::Codex), "");
        let timings = Timings::default();
        assert_eq!(timings.idle, Duration::from_secs(300));
        assert!(timings.request > Duration::ZERO && timings.request <= Duration::from_secs(300));
        assert_eq!(IDLE, Duration::from_secs(5 * 60));
        assert_eq!(FOLDER, "smallmonk");
    }

    #[test]
    fn state_follows_start_ready_busy_stop() {
        let now = t0();
        let mut s = Scheduler::default();
        assert_eq!(s.state(), State::Stopped);
        assert!(!s.state().is_on());
        s.begin();
        assert_eq!(s.state(), State::Starting);
        s.ready(now);
        assert_eq!(s.state(), State::Ready);
        s.enqueue(1, "prima");
        let req = s.start_request(now).unwrap();
        assert_eq!(req, Request { id: 1, text: "prima".into() });
        assert_eq!((s.state(), s.active()), (State::Busy, Some(1)));
        assert!(s.finish(1));
        assert_eq!(s.state(), State::Stopped);
        assert!(!s.state().is_on());
        assert!(!s.finish(1), "già finita");
    }

    #[test]
    fn requests_run_one_at_a_time_in_order() {
        let mut s = Scheduler::default();
        let now = t0();
        s.begin();
        s.ready(now);
        s.enqueue(10, "a");
        s.enqueue(11, "b");
        s.enqueue(12, "c");
        assert_eq!(s.waiting(), 3);
        assert_eq!(s.start_request(now).unwrap().id, 10);
        assert!(s.start_request(now).is_none(), "una alla volta");
        assert_eq!(s.waiting(), 2);
        assert!(s.finish(10));
        s.begin();
        s.ready(now);
        assert_eq!(s.start_request(now).unwrap().id, 11);
        assert!(s.finish(11));
        s.begin();
        s.ready(now);
        assert_eq!(s.start_request(now).unwrap().text, "c");
    }

    #[test]
    fn a_cancelled_request_leaves_its_place() {
        let now = t0();
        let mut s = Scheduler::default();
        s.begin();
        s.ready(now);
        for (id, text) in [(1, "a"), (2, "b"), (3, "c")] {
            s.enqueue(id, text);
        }
        assert_eq!(s.start_request(now).unwrap().id, 1);
        // In coda: la richiesta in corso non si tocca.
        assert!(!s.cancel(2));
        assert_eq!((s.active(), s.waiting()), (Some(1), 1));
        // In corso: il processo si chiude e tocca a quella dopo.
        assert!(s.cancel(1));
        assert_eq!((s.state(), s.active()), (State::Stopped, None));
        s.begin();
        s.ready(now);
        assert_eq!(s.start_request(now).unwrap().id, 3);
        assert!(!s.cancel(9), "mai chiesta");
    }

    #[test]
    fn a_request_has_a_deadline() {
        let timings = Timings { request: Duration::from_secs(10), idle: Duration::from_secs(60) };
        let now = t0();
        let mut s = Scheduler::new(timings);
        s.enqueue(1, "lenta");
        s.begin();
        assert_eq!(s.start_request(now).unwrap().id, 1);
        assert_eq!(s.deadline(), Some(now + Duration::from_secs(10)));
        assert_eq!(s.expire(now + Duration::from_millis(9_999)), None);
        assert_eq!(s.expire(now + Duration::from_secs(10)), Some(1));
        assert_eq!((s.state(), s.active()), (State::Stopped, None));
    }

    #[test]
    fn idle_timeout_counts_only_when_ready_and_without_work() {
        let now = t0();
        let mut s = Scheduler::default();
        s.begin();
        s.ready(now);
        assert_eq!(s.idle_deadline(), Some(now + IDLE));
        assert!(!s.idle_due(now + IDLE - Duration::from_millis(1)));
        assert!(s.idle_due(now + IDLE));
        // Con una richiesta in coda o in corso il riposo non conta.
        s.enqueue(1, "x");
        assert_eq!(s.idle_deadline(), None);
        assert!(!s.idle_due(now + IDLE * 2));
        s.start_request(now);
        assert_eq!(s.idle_deadline(), None);
        s.finish(1);
        assert_eq!(s.idle_deadline(), None, "spento");
    }

    #[test]
    fn stop_and_shutdown_clear_state() {
        let now = t0();
        let mut s = Scheduler::default();
        s.begin();
        s.ready(now);
        s.enqueue(1, "in corso");
        s.enqueue(2, "in attesa");
        assert_eq!(s.start_request(now).unwrap().id, 1);
        assert_eq!(s.stop(), Some(1));
        assert_eq!((s.state(), s.active(), s.waiting()), (State::Stopped, None, 1));
        s.begin();
        s.ready(now);
        assert_eq!(s.start_request(now).unwrap().id, 2);
        assert_eq!(s.shutdown().len(), 0);
        assert_eq!((s.state(), s.active(), s.waiting()), (State::Stopped, None, 0));
    }
}
