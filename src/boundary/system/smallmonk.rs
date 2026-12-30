//! L'analista di SmallMonk (#273): una sessione nascosta con una CLI pronta in background.
//!
//! Un solo [`Analyst`] per tutta l'app, creato al primo uso (il click sul monaco o la prima
//! richiesta). Il processo parte in una cartella vuota di Spritzer (`%LOCALAPPDATA%\spritzer\smallmonk`),
//! senza progetto, MCP né delega, e con i permessi a chiedere sempre: ogni richiesta di permesso
//! viene rifiutata da sola. Le richieste vanno in coda, una alla volta; ognuna usa una sessione
//! pulita (un processo nuovo), così il costo non cresce con l'uso. Dopo [`IDLE`] senza richieste
//! il processo si spegne; cambiarne motore, modello o ragionamento lo riavvia.
//!
//! Il thread dell'analista sveglia la UI con `Wake::Prose` quando un esito è pronto; l'esito si
//! ritira con [`Analyst::take_results`]. Le decisioni pure su stato, coda e tempi stanno in
//! [`crate::entity::smallmonk`].

use super::agent_chat::{self, ChatInbox, ChatSession, StartOptions};
use super::chat_models;
use super::programs;
use crate::boundary::platform::pty::Job;
use crate::control::input::{Wake, Waker};
use crate::entity::chat::{ChatCommand, ChatError, ChatEvent, Engine, PermissionMode, Reply, TurnEnd, UserMessage};
use crate::entity::i18n::{fill, tr, tr_str};
use crate::entity::smallmonk::{self, Scheduler, Settings, State, Timings};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Instant;

/// Messaggio che manda il testo al processo e i messaggi dell'analista al motore.
const DENY: &str = "SmallMonk non usa strumenti.";

/// Sessione dell'analista: il processo vero, oppure l'agente finto in-process per le prove.
enum Session {
    Real(ChatSession),
    #[cfg(test)]
    Fake(agent_chat::fake::Local),
}

impl Session {
    fn command(&self, command: ChatCommand) {
        match self {
            Session::Real(session) => session.command(command),
            #[cfg(test)]
            Session::Fake(fake) => fake.command(command),
        }
    }

    fn stop(self) {
        match self {
            Session::Real(session) => session.stop(),
            #[cfg(test)]
            Session::Fake(fake) => fake.stop(),
        }
    }
}

/// Come aprire la sessione nascosta: in produzione [`agent_chat::open`], nelle prove l'agente finto.
type Opener = Arc<
    dyn for<'a, 'b> Fn(u32, Engine, &'a StartOptions, Option<&'b Job>, Arc<ChatInbox>) -> Result<Session, ChatError> + Send + Sync,
>;

struct InFlight {
    id: u64,
    response: Response,
    error: Option<ChatError>,
}

/// Testo della risposta dell'agente, per blocchi: i pezzi si sommano, il blocco intero sostituisce
/// i pezzi.
#[derive(Default)]
struct Response {
    order: Vec<String>,
    blocks: HashMap<String, String>,
}

impl Response {
    fn push(&mut self, item: String, part: &str) {
        if !self.blocks.contains_key(&item) {
            self.order.push(item.clone());
        }
        self.blocks.entry(item).or_default().push_str(part);
    }

    fn done(&mut self, item: String, whole: Option<String>) {
        if !self.blocks.contains_key(&item) {
            self.order.push(item.clone());
        }
        match whole {
            Some(text) => {
                self.blocks.insert(item, text);
            }
            None => {
                self.blocks.entry(item).or_default();
            }
        }
    }

    fn text(&self) -> String {
        self.order
            .iter()
            .filter_map(|item| self.blocks.get(item))
            .map(String::as_str)
            .map(str::trim)
            .filter(|text| !text.is_empty())
            .collect::<Vec<_>>()
            .join("\n")
    }
}

/// Sessione nascosta con il suo processo, il suo canale di eventi e il lavoro che la tiene viva.
struct Run {
    session: Session,
    inbox: Arc<ChatInbox>,
    _job: Option<Job>,
    startup_error: Option<ChatError>,
}

enum Message {
    Command(Command),
    /// Eventi nuovi nella coda della sessione.
    Inbox,
}

enum Command {
    Warm,
    Ask { id: u64, text: String },
    Cancel(u64),
    Configure(Settings),
    Shutdown,
}

struct Worker {
    rx: Receiver<Message>,
    inbox_waker: Waker,
    ui_waker: Waker,
    results: Arc<Mutex<Vec<(u64, Result<String, String>)>>>,
    state: Arc<Mutex<State>>,
    settings: Settings,
    folder: Result<PathBuf, String>,
    timings: Timings,
    opener: Opener,
    sched: Scheduler,
    run: Option<Run>,
    active: Option<InFlight>,
    want_warm: bool,
}

/// Unico punto da cui passa l'analista di SmallMonk.
pub struct Analyst {
    tx: Sender<Message>,
    results: Arc<Mutex<Vec<(u64, Result<String, String>)>>>,
    state: Arc<Mutex<State>>,
    next_id: AtomicU64,
}

impl Analyst {
    /// Crea l'analista per il processo dell'app: il processo della CLI parte solo al primo uso.
    pub fn new(waker: Waker, settings: Settings) -> Self {
        let folder = chat_models::empty_folder(smallmonk::FOLDER);
        Self::with_parts(waker, folder, settings, Timings::default(), Arc::new(open_real))
    }

    fn with_parts(waker: Waker, folder: Result<PathBuf, String>, settings: Settings, timings: Timings, opener: Opener) -> Self {
        let (tx, rx) = mpsc::channel();
        let results = Arc::new(Mutex::new(Vec::new()));
        let state = Arc::new(Mutex::new(State::Stopped));
        let inbox_tx = tx.clone();
        let inbox_waker = Waker::new(move |_| {
            let _ = inbox_tx.send(Message::Inbox);
        });
        let worker = Worker {
            rx,
            inbox_waker,
            ui_waker: waker,
            results: results.clone(),
            state: state.clone(),
            settings,
            folder,
            timings,
            opener,
            sched: Scheduler::new(timings),
            run: None,
            active: None,
            want_warm: false,
        };
        // Se il thread non parte le richieste falliscono da sole: il canale non ha più chi riceve.
        let _ = std::thread::Builder::new().name("smallmonk".into()).stack_size(256 << 10).spawn(move || worker.run());
        Self { tx, results, state, next_id: AtomicU64::new(1) }
    }

    /// Chiede di tenere pronto il processo (primo click sul monaco).
    pub fn warm(&mut self) {
        let _ = self.tx.send(Message::Command(Command::Warm));
    }

    /// Allinea le scelte: se cambiano, il processo viene riavviato.
    pub fn configure(&mut self, settings: Settings) {
        let _ = self.tx.send(Message::Command(Command::Configure(settings)));
    }

    /// Mette in coda una richiesta testuale; l'esito arriverà con `Wake::Prose` e si ritira con
    /// [`Self::take_results`].
    pub fn ask(&mut self, text: impl Into<String>) -> u64 {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        if self.tx.send(Message::Command(Command::Ask { id, text: text.into() })).is_err() {
            self.push_failure(id, tr("SmallMonk non è disponibile").to_string());
        }
        id
    }

    /// Butta una richiesta che non serve più: se è in corso il suo processo si chiude e ne parte uno
    /// pulito. Il suo esito può essere già in viaggio: chi l'ha chiesta lo ignora.
    pub fn cancel(&mut self, id: u64) {
        let _ = self.tx.send(Message::Command(Command::Cancel(id)));
        lock(&self.results).retain(|(done, _)| *done != id);
    }

    /// Esiti pronti, in ordine di arrivo.
    pub fn take_results(&mut self) -> Vec<(u64, Result<String, String>)> {
        std::mem::take(&mut *lock(&self.results))
    }

    /// Stato del processo dell'analista.
    pub fn state(&self) -> State {
        *lock(&self.state)
    }

    /// Spegne il processo e il thread dell'analista, senza aspettarli: alla chiusura di Spritzer la
    /// finestra è ancora a vista. Se l'app finisce prima, il processo muore lo stesso: è in un Job
    /// Object che si chiude con l'app ([`Job`]).
    pub fn shutdown(&mut self) {
        let _ = self.tx.send(Message::Command(Command::Shutdown));
    }

    fn push_failure(&self, id: u64, why: String) {
        lock(&self.results).push((id, Err(why)));
    }
}

impl Drop for Analyst {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn open_real(key: u32, engine: Engine, options: &StartOptions, job: Option<&Job>, inbox: Arc<ChatInbox>) -> Result<Session, ChatError> {
    agent_chat::open(key, engine, options, job, inbox).map(Session::Real)
}

/// Il motivo da dire al posto dell'errore di avvio se nessun motore installato può fare da
/// analista.
fn unavailable() -> Option<String> {
    let found = programs::detected()?;
    let installed: Vec<Engine> = Engine::ALL.into_iter().filter(|e| found.of(*e).ok()).collect();
    smallmonk::no_engine_reason(&installed).map(|why| tr(why).to_string())
}

fn error_text(error: &ChatError) -> String {
    let message = tr_str(&error.message);
    match error.detail.as_deref().map(str::trim).filter(|d| !d.is_empty()) {
        Some(detail) => format!("{message} ({detail})"),
        None => message.to_string(),
    }
}

fn exit_text(code: Option<i32>, stderr: &str) -> String {
    let tail = stderr.trim();
    if tail.is_empty() {
        let code = code.map_or_else(|| "?".to_string(), |c| c.to_string());
        return fill("SmallMonk si è chiuso senza risposta (codice {})", &[&code]);
    }
    let short: String = tail.chars().take(400).collect();
    fill("SmallMonk si è chiuso senza risposta: {}", &[&short])
}

impl Worker {
    fn run(mut self) {
        loop {
            while let Ok(msg) = self.rx.try_recv() {
                if !self.on_message(msg) {
                    self.shutdown();
                    return;
                }
            }
            self.drain_events();
            self.tick(Instant::now());
            self.publish();
            let Some(deadline) = self.next_deadline() else {
                match self.rx.recv() {
                    Ok(msg) => {
                        if !self.on_message(msg) {
                            self.shutdown();
                            return;
                        }
                    }
                    Err(_) => {
                        self.shutdown();
                        return;
                    }
                }
                continue;
            };
            let wait = deadline.saturating_duration_since(Instant::now());
            if wait.is_zero() {
                continue;
            }
            match self.rx.recv_timeout(wait) {
                Ok(msg) => {
                    if !self.on_message(msg) {
                        self.shutdown();
                        return;
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => {
                    self.shutdown();
                    return;
                }
            }
        }
    }

    fn on_message(&mut self, msg: Message) -> bool {
        match msg {
            Message::Inbox => true,
            Message::Command(Command::Warm) => {
                self.want_warm = true;
                true
            }
            Message::Command(Command::Ask { id, text }) => {
                self.want_warm = true;
                self.sched.enqueue(id, text);
                true
            }
            Message::Command(Command::Cancel(id)) => {
                if self.sched.cancel(id) {
                    self.active = None;
                    self.stop_run();
                }
                true
            }
            Message::Command(Command::Configure(settings)) => {
                self.configure(settings);
                true
            }
            Message::Command(Command::Shutdown) => false,
        }
    }

    fn publish(&self) {
        *lock(&self.state) = self.sched.state();
    }

    fn next_deadline(&self) -> Option<Instant> {
        self.sched.deadline().or_else(|| self.sched.idle_deadline())
    }

    fn configure(&mut self, settings: Settings) {
        if settings == self.settings {
            return;
        }
        self.settings = settings;
        let was_on = self.run.is_some() || self.want_warm;
        let active_id = self.sched.stop();
        let active = self.active.take();
        let id = active_id.or(active.as_ref().map(|a| a.id));
        if let Some(id) = id {
            self.push_result(id, Err(tr("Le impostazioni di SmallMonk sono cambiate: la richiesta è stata interrotta").to_string()));
        }
        self.stop_run();
        self.want_warm = was_on;
    }

    fn tick(&mut self, now: Instant) {
        if self.run.is_none() && self.want_warm {
            self.open_session(now);
        }
        if self.run.is_some() && matches!(self.sched.state(), State::Ready | State::Starting) {
            if let Some(request) = self.sched.start_request(now) {
                let startup_error = self.run.as_mut().and_then(|run| run.startup_error.take());
                if let Some(run) = &self.run {
                    run.session.command(ChatCommand::Send { message: UserMessage::text(request.text) });
                }
                self.active = Some(InFlight { id: request.id, response: Response::default(), error: startup_error });
            } else if self.sched.state() == State::Starting {
                self.sched.ready(now);
            }
        }
        if let Some(id) = self.sched.expire(now) {
            let active = self.active.take();
            let secs = self.timings.request.as_secs().max(1);
            let error = active
                .and_then(|active| active.error)
                .map(|error| error_text(&error))
                .unwrap_or_else(|| fill("SmallMonk non ha risposto entro {} secondi", &[&secs.to_string()]));
            self.stop_run();
            self.push_result(id, Err(error));
        }
        if self.sched.idle_due(now) {
            self.stop_run();
            self.sched.stop();
            self.want_warm = false;
        }
    }

    fn open_session(&mut self, now: Instant) {
        match self.try_open() {
            Ok(run) => {
                self.run = Some(run);
                self.sched.begin();
                self.sched.ready(now);
            }
            Err(why) => {
                self.want_warm = false;
                self.sched.stop();
                let waiting = self.sched.take_waiting();
                for request in waiting {
                    self.push_result(request.id, Err(why.clone()));
                }
                if let Some(active) = self.active.take() {
                    self.push_result(active.id, Err(why));
                }
            }
        }
    }

    fn try_open(&self) -> Result<Run, String> {
        let dir = self.folder.clone()?;
        if !chat_models::is_empty_dir(&dir) {
            return Err(format!("{}: {}", tr("La cartella di SmallMonk non è vuota"), dir.display()));
        }
        let inbox = Arc::new(ChatInbox::with_wake(self.inbox_waker.clone(), Wake::Prose));
        let job = Job::new().ok();
        let options = StartOptions {
            command: self.settings.command.clone(),
            cwd: dir,
            resume: None,
            model: Some(self.settings.model.clone()).filter(|m| !m.is_empty()),
            effort: Some(self.settings.effort.clone()).filter(|e| !e.is_empty()),
            mode: PermissionMode::Ask,
            // Cartella vuota di Spritzer: niente progetto da cui leggere istruzioni o MCP.
            trusted: true,
            mcp: None,
            isolated: true,
            env: Vec::new(),
        };
        let session = (self.opener)(0, self.settings.engine, &options, job.as_ref(), inbox.clone())
            .map_err(|error| unavailable().unwrap_or_else(|| error_text(&error)))?;
        Ok(Run { session, inbox, _job: job, startup_error: None })
    }

    fn stop_run(&mut self) {
        if let Some(run) = self.run.take() {
            let Run { session, .. } = run;
            session.stop();
        }
    }

    fn drain_events(&mut self) {
        let events = match &self.run {
            Some(run) => run.inbox.drain(),
            None => return,
        };
        for (_, event) in events {
            self.on_event(event);
        }
    }

    fn on_event(&mut self, event: ChatEvent) {
        match event {
            ChatEvent::Text { item, text } => {
                if let Some(active) = &mut self.active {
                    active.response.push(item, &text);
                }
            }
            ChatEvent::TextDone { item, text } => {
                if let Some(active) = &mut self.active {
                    active.response.done(item, text);
                }
            }
            ChatEvent::Permission { request } => self.deny(&request.id),
            ChatEvent::Question { request } => self.deny(&request.id),
            ChatEvent::Plan { request } => self.deny(&request.id),
            ChatEvent::Error { error } => {
                if let Some(active) = &mut self.active {
                    if active.error.is_none() {
                        active.error = Some(error);
                    }
                } else if let Some(run) = &mut self.run {
                    if run.startup_error.is_none() {
                        run.startup_error = Some(error);
                    }
                }
            }
            ChatEvent::TurnEnded { end } => {
                if self.active.is_some() {
                    self.finish_turn(end);
                }
            }
            ChatEvent::Exited { code, stderr } => self.on_exited(code, stderr),
            _ => {}
        }
    }

    fn deny(&self, id: &str) {
        if let Some(run) = &self.run {
            run.session.command(ChatCommand::Answer {
                id: id.to_string(),
                reply: Reply::Deny { message: Some(DENY.to_string()) },
            });
        }
    }

    fn finish_turn(&mut self, end: TurnEnd) {
        let Some(active) = self.active.take() else { return };
        let id = active.id;
        self.stop_run();
        self.sched.finish(id);
        let result = match end {
            TurnEnd::Completed => {
                let text = active.response.text();
                if !text.is_empty() {
                    Ok(text)
                } else if let Some(error) = active.error {
                    Err(error_text(&error))
                } else {
                    Err(tr("SmallMonk non ha dato risposta").to_string())
                }
            }
            TurnEnd::Interrupted | TurnEnd::Failed => Err(active
                .error
                .as_ref()
                .map(error_text)
                .unwrap_or_else(|| tr("SmallMonk non ha completato la richiesta").to_string())),
        };
        self.push_result(id, result);
    }

    fn on_exited(&mut self, code: Option<i32>, stderr: String) {
        if let Some(active) = self.active.take() {
            let id = active.id;
            self.stop_run();
            self.sched.finish(id);
            let error = active.error.as_ref().map(error_text).unwrap_or_else(|| exit_text(code, &stderr));
            self.push_result(id, Err(error));
        } else {
            self.stop_run();
            self.sched.stop();
            // Se c'era una richiesta in coda si riprova col processo nuovo; altrimenti si spegne
            // per non riavviare all'infinito un agente che esce da solo.
            self.want_warm = self.sched.waiting() > 0;
        }
    }

    fn push_result(&self, id: u64, result: Result<String, String>) {
        lock(&self.results).push((id, result));
        self.ui_waker.wake(Wake::Prose);
    }

    fn shutdown(&mut self) {
        self.active = None;
        self.sched.shutdown();
        self.stop_run();
        self.want_warm = false;
        self.publish();
    }
}

/// Cartella vuota dell'analista, per le prove.
#[cfg(test)]
fn temp_folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("spritzer-smallmonk-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::chat::{ErrorKind, PermissionRequest, Recorded};
    use std::time::Duration;

    fn write_recording(name: &str, events: &[ChatEvent]) -> PathBuf {
        let path = std::env::temp_dir().join(format!("spritzer-smallmonk-{}-{name}.jsonl", std::process::id()));
        let text: Vec<String> = events.iter().enumerate().map(|(i, event)| Recorded { at: i as u64, event: event.clone() }.to_line()).collect();
        std::fs::write(&path, text.join("\n")).unwrap();
        path
    }

    fn fake_opener(file: PathBuf) -> Opener {
        Arc::new(
            move |_key: u32, _engine: Engine, _options: &StartOptions, _job: Option<&Job>, inbox: Arc<ChatInbox>| {
                let text = std::fs::read_to_string(&file).map_err(|e| ChatError::new(ErrorKind::Process, e.to_string()))?;
                Ok(Session::Fake(agent_chat::fake::Local::start(&text, inbox)))
            },
        )
    }

    fn counting_opener(file: PathBuf) -> (Opener, Arc<AtomicU64>) {
        let count = Arc::new(AtomicU64::new(0));
        let counter = count.clone();
        let opener = Arc::new(
            move |_key: u32, _engine: Engine, _options: &StartOptions, _job: Option<&Job>, inbox: Arc<ChatInbox>| {
                counter.fetch_add(1, Ordering::Relaxed);
                let text = std::fs::read_to_string(&file).map_err(|e| ChatError::new(ErrorKind::Process, e.to_string()))?;
                Ok(Session::Fake(agent_chat::fake::Local::start(&text, inbox)))
            },
        );
        (opener, count)
    }

    fn hello_recording(tag: &str, response: &str) -> Vec<ChatEvent> {
        vec![
            ChatEvent::Session { id: Some(tag.into()), title: None, version: Some("1.0".into()) },
            // Il finto si ferma qui e aspetta il comando Send.
            ChatEvent::User { message: UserMessage { id: "u1".into(), text: "x".into(), ..Default::default() } },
            ChatEvent::TextDone { item: "m1".into(), text: Some(response.into()) },
            ChatEvent::TurnEnded { end: TurnEnd::Completed },
        ]
    }

    fn wait_results(a: &mut Analyst, count: usize, timeout: Duration) -> Vec<(u64, Result<String, String>)> {
        let start = Instant::now();
        let mut got: Vec<(u64, Result<String, String>)> = Vec::new();
        while got.len() < count {
            got.extend(a.take_results());
            if got.len() < count {
                assert!(start.elapsed() < timeout, "nessun esito in {timeout:?}");
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        got
    }

    fn wait_result(a: &mut Analyst, timeout: Duration) -> (u64, Result<String, String>) {
        wait_results(a, 1, timeout).into_iter().next().unwrap()
    }

    fn wait_state(a: &Analyst, want: State, timeout: Duration) {
        let start = Instant::now();
        while a.state() != want {
            assert!(start.elapsed() < timeout, "stato {:?}, atteso {want:?}", a.state());
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn requests_are_answered_in_order_and_from_a_clean_context() {
        let folder = temp_folder("risposta");
        let file = write_recording("risposta", &hello_recording("s1", "{\"ok\":true}"));
        let mut a = Analyst::with_parts(Waker::default(), Ok(folder.clone()), Settings::default(), Timings::default(), fake_opener(file.clone()));
        a.warm();
        assert_eq!(a.ask("prima"), 1);
        assert_eq!(a.ask("seconda"), 2);
        let got = wait_results(&mut a, 2, Duration::from_secs(10));
        assert_eq!(
            got,
            vec![(1, Ok("{\"ok\":true}".into())), (2, Ok("{\"ok\":true}".into()))],
            "ogni richiesta riparte dal finto pulito"
        );
        a.shutdown();
        let _ = std::fs::remove_dir_all(folder);
        let _ = std::fs::remove_file(file);
    }

    /// Una richiesta annullata non dà esito e lascia il posto a quella dopo.
    #[test]
    fn a_cancelled_request_gives_no_result() {
        let folder = temp_folder("annulla");
        // Il primo processo non risponde mai, il secondo sì.
        let silent = write_recording("annulla-muto", &hello_recording("s1", "{}")[..2]);
        let good = write_recording("annulla-buono", &hello_recording("s2", "{\"ok\":1}"));
        let (first, second, count) = (silent.clone(), good.clone(), AtomicU64::new(0));
        let opener: Opener = Arc::new(
            move |_key: u32, _engine: Engine, _options: &StartOptions, _job: Option<&Job>, inbox: Arc<ChatInbox>| {
                let file = if count.fetch_add(1, Ordering::Relaxed) == 0 { &first } else { &second };
                let text = std::fs::read_to_string(file).map_err(|e| ChatError::new(ErrorKind::Process, e.to_string()))?;
                Ok(Session::Fake(agent_chat::fake::Local::start(&text, inbox)))
            },
        );
        let mut a = Analyst::with_parts(Waker::default(), Ok(folder.clone()), Settings::default(), Timings::default(), opener);
        let (old, queued, new) = (a.ask("vecchia"), a.ask("in coda"), a.ask("nuova"));
        wait_state(&a, State::Busy, Duration::from_secs(10));
        a.cancel(queued);
        a.cancel(old);
        assert_eq!(wait_results(&mut a, 1, Duration::from_secs(10)), vec![(new, Ok("{\"ok\":1}".into()))]);
        a.shutdown();
        assert!(a.take_results().is_empty());
        let _ = std::fs::remove_dir_all(folder);
        let _ = std::fs::remove_file(silent);
        let _ = std::fs::remove_file(good);
    }

    /// Dalla richiesta dell'analisi al verdetto, con una risposta registrata.
    #[test]
    fn a_recorded_answer_reaches_the_judge() {
        use crate::entity::prompt::prose::ask::{CliJudge, Next};
        use crate::entity::prompt::prose::{Answer, Judge, Opinion};
        let folder = temp_folder("giudice");
        let reply = "```json\n{\"coppie\":[{\"id\":1,\"esito\":\"contrasto\"}],\"vaghe\":[{\"id\":3,\"precisa\":true}]}\n```";
        let file = write_recording("giudice", &hello_recording("s1", reply));
        let mut a = Analyst::with_parts(Waker::default(), Ok(folder.clone()), Settings::default(), Timings::default(), fake_opener(file.clone()));
        let mut judge = CliJudge::default();
        judge.begin(Instant::now());
        assert_eq!(judge.compare("Usa i tab", "Usa gli spazi"), Answer::Pending);
        assert_eq!(judge.is_precise("Migliora il codice"), Answer::Pending);
        let Next::Ask { questions, cancel: None } = judge.next() else { panic!("niente da chiedere") };
        judge.sent(a.ask(questions.request(&|t| t.to_string())), questions);
        let (id, result) = wait_result(&mut a, Duration::from_secs(10));
        assert!(judge.arrived(id, result, Instant::now()));
        assert_eq!(judge.compare("Usa gli spazi", "Usa i tab"), Answer::Ready(Opinion::Contrast));
        assert_eq!(judge.is_precise("Migliora il codice"), Answer::Ready(true));
        a.shutdown();
        let _ = std::fs::remove_dir_all(folder);
        let _ = std::fs::remove_file(file);
    }

    /// Una richiesta di permesso dell'agente viene rifiutata da sola e la risposta arriva lo stesso.
    #[test]
    fn permissions_are_denied_automatically() {
        let folder = temp_folder("permessi");
        let events = vec![
            ChatEvent::Session { id: Some("s1".into()), title: None, version: None },
            ChatEvent::User { message: UserMessage { id: "u1".into(), text: "x".into(), ..Default::default() } },
            ChatEvent::Permission { request: PermissionRequest { id: "p1".into(), ..Default::default() } },
            ChatEvent::Answered { id: "p1".into(), reply: Some(Reply::Deny { message: None }), rule: None, auto: false },
            ChatEvent::TextDone { item: "m1".into(), text: Some("{\"esito\":\"negato\"}".into()) },
            ChatEvent::TurnEnded { end: TurnEnd::Completed },
        ];
        let file = write_recording("permessi", &events);
        let mut a = Analyst::with_parts(Waker::default(), Ok(folder.clone()), Settings::default(), Timings::default(), fake_opener(file.clone()));
        assert_eq!(a.ask("prova"), 1);
        let (id, result) = wait_result(&mut a, Duration::from_secs(10));
        assert_eq!((id, result), (1, Ok("{\"esito\":\"negato\"}".into())));
        a.shutdown();
        let _ = std::fs::remove_dir_all(folder);
        let _ = std::fs::remove_file(file);
    }

    #[test]
    fn errors_are_readable() {
        let folder = temp_folder("errore");
        let events = vec![
            ChatEvent::Session { id: Some("s1".into()), title: None, version: None },
            ChatEvent::User { message: UserMessage { id: "u1".into(), text: "x".into(), ..Default::default() } },
            ChatEvent::Error { error: ChatError::new(ErrorKind::Auth, "Accesso mancante").detail("login") },
            ChatEvent::TurnEnded { end: TurnEnd::Failed },
        ];
        let file = write_recording("errore", &events);
        let mut a = Analyst::with_parts(Waker::default(), Ok(folder.clone()), Settings::default(), Timings::default(), fake_opener(file.clone()));
        a.ask("prova");
        let (_, result) = wait_result(&mut a, Duration::from_secs(10));
        let Err(why) = result else { panic!("atteso errore") };
        assert!(why.contains("Accesso mancante"), "{why}");
        a.shutdown();
        let _ = std::fs::remove_dir_all(folder);
        let _ = std::fs::remove_file(file);
    }

    #[test]
    fn missing_cli_and_empty_response_are_readable_errors() {
        // CLI non installata: l'apertura fallisce con un errore leggibile.
        let folder = temp_folder("mancante");
        let settings = Settings { command: "spritzer-agente-non-esiste-273".into(), ..Default::default() };
        let mut a = Analyst::with_parts(Waker::default(), Ok(folder.clone()), settings, Timings::default(), Arc::new(open_real));
        a.ask("prova");
        let (_, result) = wait_result(&mut a, Duration::from_secs(10));
        let Err(why) = result else { panic!("atteso errore") };
        assert!(why.contains("non trovato"), "{why}");
        a.shutdown();
        let _ = std::fs::remove_dir_all(folder);

        // Nessuna risposta: il turno finisce senza testo.
        let folder = temp_folder("vuoto");
        let events = vec![
            ChatEvent::Session { id: Some("s1".into()), title: None, version: None },
            ChatEvent::User { message: UserMessage { id: "u1".into(), text: "x".into(), ..Default::default() } },
            ChatEvent::TurnEnded { end: TurnEnd::Completed },
        ];
        let file = write_recording("vuoto", &events);
        let mut a = Analyst::with_parts(Waker::default(), Ok(folder.clone()), Settings::default(), Timings::default(), fake_opener(file.clone()));
        a.ask("prova");
        let (_, result) = wait_result(&mut a, Duration::from_secs(10));
        let Err(why) = result else { panic!("atteso errore") };
        assert!(why.contains("risposta"), "{why}");
        a.shutdown();
        let _ = std::fs::remove_dir_all(folder);
        let _ = std::fs::remove_file(file);
    }

    #[test]
    fn a_silent_agent_times_out_with_a_readable_error() {
        let folder = temp_folder("tempo");
        let events = vec![
            ChatEvent::Session { id: Some("s1".into()), title: None, version: None },
            ChatEvent::User { message: UserMessage { id: "u1".into(), text: "x".into(), ..Default::default() } },
        ];
        let file = write_recording("tempo", &events);
        let timings = Timings { request: Duration::from_millis(120), idle: Duration::from_secs(60) };
        let mut a = Analyst::with_parts(Waker::default(), Ok(folder.clone()), Settings::default(), timings, fake_opener(file.clone()));
        a.ask("prova");
        let (_, result) = wait_result(&mut a, Duration::from_secs(10));
        let Err(why) = result else { panic!("atteso errore") };
        assert!(why.contains("non ha risposto"), "{why}");
        a.shutdown();
        let _ = std::fs::remove_dir_all(folder);
        let _ = std::fs::remove_file(file);
    }

    #[test]
    fn the_process_starts_on_warm_and_stops_after_idle() {
        let folder = temp_folder("riposo");
        let file = write_recording("riposo", &hello_recording("s1", "{}"));
        let (opener, count) = counting_opener(file.clone());
        let timings = Timings { request: Duration::from_secs(5), idle: Duration::from_millis(300) };
        let mut a = Analyst::with_parts(Waker::default(), Ok(folder.clone()), Settings::default(), timings, opener);
        assert_eq!(a.state(), State::Stopped);
        a.warm();
        wait_state(&a, State::Ready, Duration::from_secs(5));
        assert_eq!(count.load(Ordering::Relaxed), 1);
        wait_state(&a, State::Stopped, Duration::from_secs(5));
        // Una richiesta dopo lo spegnimento riaccende il processo.
        a.ask("di nuovo");
        let (_, result) = wait_result(&mut a, Duration::from_secs(10));
        assert_eq!(result, Ok("{}".into()));
        assert!(count.load(Ordering::Relaxed) >= 2, "processo nuovo dopo lo spegnimento");
        a.shutdown();
        let _ = std::fs::remove_dir_all(folder);
        let _ = std::fs::remove_file(file);
    }

    #[test]
    fn changing_settings_restarts_the_process() {
        let folder = temp_folder("cambio");
        let file = write_recording("cambio", &hello_recording("s1", "{}"));
        let (opener, count) = counting_opener(file.clone());
        let timings = Timings { request: Duration::from_secs(5), idle: Duration::from_secs(60) };
        let mut a = Analyst::with_parts(Waker::default(), Ok(folder.clone()), Settings::default(), timings, opener);
        a.warm();
        wait_state(&a, State::Ready, Duration::from_secs(5));
        assert_eq!(count.load(Ordering::Relaxed), 1);
        a.configure(Settings { model: "sonnet".into(), ..Default::default() });
        wait_state(&a, State::Ready, Duration::from_secs(5));
        let start = Instant::now();
        while count.load(Ordering::Relaxed) < 2 {
            assert!(start.elapsed() < Duration::from_secs(5), "il processo non è stato riavviato");
            std::thread::sleep(Duration::from_millis(5));
        }
        a.configure(Settings { model: "sonnet".into(), ..Default::default() });
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(count.load(Ordering::Relaxed), 2, "stesse scelte: nessun riavvio");
        a.shutdown();
        let _ = std::fs::remove_dir_all(folder);
        let _ = std::fs::remove_file(file);
    }

    /// Chi spegne l'analista non aspetta il suo thread, nemmeno se è fermo ad avviare il processo.
    #[test]
    fn shutdown_does_not_wait_for_the_process() {
        let folder = temp_folder("spegnimento");
        let (entered, wait_open) = mpsc::channel();
        let (release, held) = mpsc::channel::<()>();
        let (entered, held) = (Mutex::new(entered), Mutex::new(held));
        let opener: Opener = Arc::new(
            move |_key: u32, _engine: Engine, _options: &StartOptions, _job: Option<&Job>, _inbox: Arc<ChatInbox>| {
                let _ = lock(&entered).send(());
                let _ = lock(&held).recv();
                Err(ChatError::new(ErrorKind::Process, "spento"))
            },
        );
        let mut a = Analyst::with_parts(Waker::default(), Ok(folder.clone()), Settings::default(), Timings::default(), opener);
        a.warm();
        wait_open.recv_timeout(Duration::from_secs(10)).unwrap();
        // Con il thread fermo un'attesa non finirebbe mai.
        a.shutdown();
        drop(a);
        drop(release);
        let _ = std::fs::remove_dir_all(folder);
    }

    #[test]
    fn non_empty_folder_is_a_readable_error() {
        let folder = temp_folder("piena");
        std::fs::write(folder.join("CLAUDE.md"), "x").unwrap();
        let mut a = Analyst::with_parts(Waker::default(), Ok(folder.clone()), Settings::default(), Timings::default(), fake_opener(PathBuf::from("non-usato")));
        a.ask("prova");
        let (_, result) = wait_result(&mut a, Duration::from_secs(5));
        let Err(why) = result else { panic!("atteso errore") };
        assert!(why.contains("non è vuota"), "{why}");
        a.shutdown();
        let _ = std::fs::remove_dir_all(folder);
    }
}
