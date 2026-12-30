//! Motori delle conversazioni con gli agenti: avvio del processo, righe JSON su stdin e stdout, e
//! traduzione da e verso gli eventi neutri di [`entity::chat`](crate::entity::chat).
//!
//! Ogni protocollo è un [`Adapter`]: una macchina a stati senza I/O, che riceve i messaggi
//! dell'agente e i comandi della conversazione e riempie un [`Io`] di righe da scrivere e di eventi.
//! Processo, thread e coda verso la UI sono qui, uguali per tutti ([`ChatSession`]).
//!
//! Si avvia l'eseguibile ufficiale così com'è, con l'accesso già fatto dall'utente: Spritzer non
//! legge, non copia e non chiede credenziali.
//!
//! Per ogni conversazione aperta ci sono quattro thread piccoli: lettore (stdout, sveglia la UI con
//! `Wake::Chat`), stderr, scrittore (la UI non aspetta mai un agente che non legge) e attesa della
//! fine del processo. Un quinto, solo all'avvio, chiude un agente che non si presenta.

pub mod acp;
pub mod antigravity;
mod aside;
pub mod claude;
pub mod codex;
pub mod copilot;
pub mod fake;
pub mod opencode;

use crate::boundary::platform::child::{self, Proc};
use crate::boundary::platform::pty::Job;
use crate::control::input::{Wake, Waker};
use crate::entity::chat::{ChatCommand, ChatError, ChatEvent, Engine, ErrorKind, PermissionMode, Recorded};
use serde_json::Value;
use std::collections::VecDeque;
use std::io::{self, BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::Duration;

/// Riga più lunga accettata (un'immagine in base64 ci sta): oltre si scarta.
const MAX_LINE: usize = 64 << 20;
/// Buffer di riga che il lettore tiene mentre aspetta la riga dopo: se una riga l'ha fatto
/// crescere oltre, si libera.
const KEEP_LINE: usize = 256 * 1024;
/// Quanto stderr si tiene per spiegare un errore, in byte.
const MAX_STDERR: usize = 8 * 1024;
/// Tempo massimo di un comando di [`Io::run`]: `opencode mcp list` si collega ai server.
const RUN_LIMIT: Duration = Duration::from_secs(40);
/// Tempo lasciato all'agente per chiudersi da solo dopo la fine di stdin.
const GRACE: Duration = Duration::from_millis(1500);
/// Tempo per l'ultima richiesta di un adattatore ([`Adapter::closing`]) prima di chiudere stdin.
const GOODBYE: Duration = Duration::from_millis(500);
/// Stack dei thread che copiano soltanto byte.
const SMALL_STACK: usize = 64 * 1024;
/// Stack del lettore, che interpreta il JSON (annidato) e traduce gli eventi.
const READER_STACK: usize = 1 << 20;
/// Stack di chi chiude un agente: l'ultimo saluto passa dall'adattatore.
const CLOSE_STACK: usize = 128 * 1024;

// ---------- adattatori ----------

/// Cosa produce un adattatore: messaggi per l'agente ed eventi per la conversazione, in ordine.
#[derive(Debug, Default, PartialEq)]
pub struct Io {
    pub send: Vec<Value>,
    pub events: Vec<ChatEvent>,
    /// Comandi da eseguire con il programma dell'agente, fuori dal protocollo (`mcp list`): gli
    /// argomenti di ognuno. La fine arriva in [`Adapter::ran`].
    pub run: Vec<Vec<String>>,
}

/// Traduttore di un protocollo a righe JSON. Non fa I/O: si prova dandogli messaggi e comandi.
pub trait Adapter: Send {
    /// Processo appena partito: presentazione, sessione nuova o da riprendere.
    fn start(&mut self, _io: &mut Io) {}
    /// Messaggio dell'agente. Tipi e campi sconosciuti si ignorano.
    fn message(&mut self, msg: Value, io: &mut Io);
    fn command(&mut self, cmd: ChatCommand, io: &mut Io);
    /// Fine di un comando di [`Io::run`]: ciò che ha scritto, o perché non è riuscito.
    fn ran(&mut self, _args: &[String], _result: Result<String, String>, _io: &mut Io) {}

    /// Tempo massimo entro cui [`Self::ready`] deve diventare vera; `None` per non controllare.
    fn startup_limit(&self) -> Option<Duration> {
        None
    }
    /// La presentazione è finita, bene o male.
    fn ready(&self) -> bool {
        true
    }
    /// Tempo scaduto senza presentazione: qui si dice perché, poi il processo viene chiuso.
    fn timed_out(&mut self, _io: &mut Io) {}
    /// Processo finito da solo, prima di [`ChatEvent::Exited`]: per spiegare un errore che
    /// l'agente ha scritto solo su stderr.
    fn exited(&mut self, _stderr: &str, _io: &mut Io) {}
    /// L'agente ha acceso qualcosa che vive solo con lui (comandi in secondo piano, sveglie): non va
    /// spento a riposo.
    fn holds(&self) -> bool {
        false
    }
    /// L'utente ha cambiato qualcosa che vale solo per questo processo (skill spente): a riposo
    /// non si spegne.
    fn customized(&self) -> bool {
        false
    }
    /// La sessione è nata qui e non ha ancora messaggi: chiudendo l'agente non resta niente da
    /// riprendere.
    fn unused(&self) -> bool {
        false
    }
    /// Spritzer sta per chiudere stdin: ultimo saluto. Gli eventi non li legge più nessuno.
    fn closing(&mut self, _io: &mut Io) {}
}

/// Come avviare un agente.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Launch {
    /// Riga di comando della configurazione (`claude_command`), senza passare da una shell.
    pub command: String,
    /// Argomenti da aggiungere.
    pub args: Vec<String>,
    pub cwd: PathBuf,
    /// Variabili da impostare, o da togliere con `None`.
    pub env: Vec<(String, Option<String>)>,
}

/// Server MCP consegnato alla sola sessione di una conversazione (#261), senza toccare i file di
/// configurazione dell'utente. Nei terminali e nei delegati non c'è (`None`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SessionMcp {
    pub name: String,
    pub command: PathBuf,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
    /// Tetto di attesa di una chiamata allo strumento, in secondi (usato da Codex).
    pub tool_timeout_sec: u64,
}

/// Scelte dell'utente per una conversazione, uguali per tutti i motori.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StartOptions {
    /// Riga di comando dell'agente.
    pub command: String,
    pub cwd: PathBuf,
    /// Sessione da riprendere.
    pub resume: Option<String>,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub mode: PermissionMode,
    /// L'utente si fida di questa cartella. I motori che eseguono hook e server MCP del progetto
    /// senza chiederlo non partono finché è falso ([`ErrorKind::Untrusted`]).
    pub trusted: bool,
    /// Server MCP di sessione (delega di Spritzer); `None` per i delegati (un solo livello).
    pub mcp: Option<SessionMcp>,
    /// Sessione senza le personalizzazioni dell'utente (server MCP, plugin, hook) e, dove il
    /// motore lo permette, senza strumenti: la usa solo l'analista di SmallMonk (#273).
    pub isolated: bool,
    /// Variabili «$env» dell'agente, aggiunte al suo processo.
    pub env: Vec<(String, String)>,
}

/// L'agente ha un motore per le conversazioni: solo questi si possono scegliere.
pub fn has_engine(engine: Engine) -> bool {
    matches!(engine, Engine::Claude | Engine::Codex | Engine::Copilot | Engine::Opencode | Engine::Antigravity)
}

/// Avvia il motore di un agente. Con [`fake::ENV_FILE`] impostata parte invece l'agente finto.
///
/// È l'unica strada per avviare un agente (primo messaggio, lettura dei modelli, ripresa): senza
/// la fiducia dell'utente nella cartella ([`StartOptions::trusted`], di default falso) non parte
/// nessun processo, qualunque sia il motore.
pub fn open(key: u32, engine: Engine, options: &StartOptions, job: Option<&Job>, inbox: Arc<ChatInbox>) -> Result<ChatSession, ChatError> {
    require_trust(options)?;
    let (mut launch, adapter) = match fake::from_env(&options.cwd) {
        Some(fake) => fake?,
        None if engine == Engine::Claude => claude::launch(options)?,
        None if engine == Engine::Codex => codex::launch(options)?,
        None if engine == Engine::Copilot => acp::launch(&copilot::PROFILE, options)?,
        None if engine == Engine::Opencode => acp::launch(&opencode::PROFILE, options)?,
        None if engine == Engine::Antigravity => acp::launch(&antigravity::PROFILE, options)?,
        None => return Err(ChatError::new(ErrorKind::Other, format!("{} non ha ancora un motore per le conversazioni", engine.name()))),
    };
    add_user_env(&mut launch.env, &options.env);
    ChatSession::start(key, &launch, adapter, job, inbox)
}

/// Aggiunge le variabili «$env» dell'utente. Quelle che l'adattatore imposta o toglie restano sue:
/// alcune spengono le richieste di permesso (`COPILOT_ALLOW_ALL`, le regole di opencode).
fn add_user_env(env: &mut Vec<(String, Option<String>)>, user: &[(String, String)]) {
    let own = env.len();
    for (k, v) in user {
        let reserved = k.eq_ignore_ascii_case(crate::boundary::cli::hook::ENV_PANE) || env[..own].iter().any(|(n, _)| n.eq_ignore_ascii_case(k));
        if !reserved {
            env.push((k.clone(), Some(v.clone())));
        }
    }
}

/// Come [`open`], con l'agente finto che rilegge la registrazione `file` (`examples/chat_probe.rs`).
pub fn open_recording(key: u32, file: &str, speed: f32, options: &StartOptions, job: Option<&Job>, inbox: Arc<ChatInbox>) -> Result<ChatSession, ChatError> {
    require_trust(options)?;
    let (launch, adapter) = fake::launch(file, speed, &options.cwd)?;
    ChatSession::start(key, &launch, adapter, job, inbox)
}

fn require_trust(options: &StartOptions) -> Result<(), ChatError> {
    if options.trusted {
        return Ok(());
    }
    let why = "Prima di avviare l'agente serve la tua fiducia in questa cartella";
    Err(ChatError::new(ErrorKind::Untrusted, why).detail(options.cwd.display().to_string()))
}

// ---------- sessioni nate altrove ----------

/// Parte finale di un transcript che si legge al massimo.
const MAX_TRANSCRIPT: u64 = 16 << 20;

/// L'agente ha un motore che riprende in conversazione una sessione nata nel terminale.
pub fn resumes(engine: Engine) -> bool {
    engine == Engine::Claude
}

/// Messaggi di una sessione secondo il file dell'agente, con il momento di ognuno, e se quelli più
/// vecchi sono rimasti fuori. Chi non ha un file leggibile manda la cronologia dal suo protocollo
/// quando riprende la sessione: qui è vuota.
pub fn history(engine: Engine, transcript: &Path, cwd: &str) -> io::Result<(Vec<Recorded>, bool)> {
    match engine {
        Engine::Claude => {
            let (text, cut) = tail(transcript, MAX_TRANSCRIPT)?;
            Ok((claude::history(&text, cwd), cut))
        }
        _ => Ok((Vec::new(), false)),
    }
}

/// Ultimi `max` byte di un file, da una riga intera in poi, e se manca l'inizio.
fn tail(path: &Path, max: u64) -> io::Result<(String, bool)> {
    let mut file = std::fs::File::open(path)?;
    let skip = file.metadata()?.len().saturating_sub(max);
    file.seek(SeekFrom::Start(skip))?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)?;
    let from = if skip == 0 { 0 } else { bytes.iter().position(|b| *b == b'\n').map_or(bytes.len(), |i| i + 1) };
    Ok((String::from_utf8_lossy(&bytes[from..]).into_owned(), skip > 0))
}

// ---------- coda verso la UI ----------

/// Eventi di tutte le conversazioni, in attesa del thread UI. Lo sveglia (`Wake::Chat`) quando
/// passa da vuota a non vuota.
pub struct ChatInbox {
    queue: Mutex<VecDeque<(u32, ChatEvent)>>,
    waker: Waker,
    wake: Wake,
}

impl ChatInbox {
    pub fn new(waker: Waker) -> Self {
        Self::with_wake(waker, Wake::Chat)
    }

    /// Coda che sveglia la UI con un altro segnale (per esempio `Wake::Delegate` per i delegati).
    pub fn with_wake(waker: Waker, wake: Wake) -> Self {
        Self { queue: Mutex::new(VecDeque::new()), waker, wake }
    }

    pub fn push(&self, key: u32, events: Vec<ChatEvent>) {
        if events.is_empty() {
            return;
        }
        let mut q = lock(&self.queue);
        let wake = q.is_empty();
        for ev in events {
            // I pezzi di testo arrivano a decine al secondo: se la UI è indietro si uniscono.
            match (q.back_mut(), &ev) {
                (Some((k, ChatEvent::Text { item, text })), ChatEvent::Text { item: i, text: t }) if *k == key && item == i => text.push_str(t),
                (Some((k, ChatEvent::Thinking { item, text })), ChatEvent::Thinking { item: i, text: t }) if *k == key && item == i => text.push_str(t),
                _ => q.push_back((key, ev)),
            }
        }
        drop(q);
        if wake {
            self.waker.wake(self.wake);
        }
    }

    /// Prende tutto ciò che è in coda.
    pub fn drain(&self) -> Vec<(u32, ChatEvent)> {
        lock(&self.queue).drain(..).collect()
    }

    /// Rimette davanti gli eventi presi e non ancora applicati. Non sveglia la UI: chi li rimette sa
    /// quando riprenderli.
    pub fn put_back(&self, rest: Vec<(u32, ChatEvent)>) {
        let mut q = lock(&self.queue);
        rest.into_iter().rev().for_each(|e| q.push_front(e));
    }
}

/// Un panic in un adattatore non deve fermare le altre conversazioni.
fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

// ---------- sessione ----------

/// Righe per lo scrittore; `None` chiude stdin.
type Lines = Sender<Option<Vec<u8>>>;

/// Programma dell'agente, con gli argomenti scritti dall'utente nella configurazione.
#[derive(Clone)]
struct Tool {
    program: PathBuf,
    args: Vec<String>,
    cwd: PathBuf,
    env: Vec<(String, Option<String>)>,
}

impl Tool {
    /// Esegue un comando breve e ne prende l'uscita, senza colori.
    fn output(&self, args: &[String]) -> Result<String, String> {
        let args: Vec<String> = self.args.iter().chain(args).cloned().collect();
        let spec = child::Spec { program: &self.program, args: &args, cwd: &self.cwd, env: &self.env };
        let child::Child { stdin, stdout, stderr, proc } = child::spawn(&spec, None).map_err(|e| e.to_string())?;
        drop(stdin);
        let read = |mut pipe: Box<dyn Read + Send>| {
            std::thread::spawn(move || {
                let mut bytes = Vec::new();
                let _ = pipe.read_to_end(&mut bytes);
                crate::entity::prompt::compress::ansi::strip(&String::from_utf8_lossy(&bytes)).trim().to_string()
            })
        };
        let (out, err) = (read(Box::new(stdout)), read(Box::new(stderr)));
        let code = proc.wait(Some(RUN_LIMIT));
        // Un discendente rimasto vivo terrebbe aperte le pipe.
        proc.kill_tree();
        let (out, err) = (out.join().unwrap_or_default(), err.join().unwrap_or_default());
        match code {
            Some(0) => Ok(if out.is_empty() { err } else { out }),
            Some(code) => Err([err, out].into_iter().find(|t| !t.is_empty()).unwrap_or_else(|| code.to_string())),
            None => Err(crate::entity::i18n::tr("tempo scaduto").to_string()),
        }
    }
}

/// Ciò che i thread e la UI condividono di una conversazione.
struct Shared {
    key: u32,
    /// Come è partito l'agente, senza gli argomenti del protocollo: per [`Io::run`].
    tool: Tool,
    adapter: Mutex<Box<dyn Adapter>>,
    inbox: Arc<ChatInbox>,
    /// Ultime righe di stderr (e quelle di stdout che non sono JSON).
    stderr: Mutex<Vec<u8>>,
    /// Chiusa da Spritzer: gli eventi rimasti non interessano più.
    closed: AtomicBool,
}

impl Shared {
    /// Chiama l'adattatore e smista ciò che produce. Il lucchetto resta preso fino in fondo, così
    /// righe ed eventi escono nell'ordine in cui sono nati anche con UI e lettore insieme.
    fn run(self: &Arc<Self>, lines: &Lines, f: impl FnOnce(&mut dyn Adapter, &mut Io)) {
        let mut adapter = lock(&self.adapter);
        let mut io = Io::default();
        if catch_unwind(AssertUnwindSafe(|| f(&mut **adapter, &mut io))).is_err() {
            io.events.push(ChatEvent::Error { error: ChatError::new(ErrorKind::Protocol, "Risposta dell'agente non prevista") });
        }
        for msg in &io.send {
            let mut line = msg.to_string().into_bytes();
            line.push(b'\n');
            // Scrittore già finito: il processo è morto, lo dirà il lettore.
            let _ = lines.send(Some(line));
        }
        if !self.closed.load(Ordering::Relaxed) {
            self.inbox.push(self.key, io.events);
            for args in io.run {
                self.run_tool(lines, args);
            }
        }
    }

    /// Esegue un comando di [`Io::run`] su un thread a parte e ne dà la fine all'adattatore.
    fn run_tool(self: &Arc<Self>, lines: &Lines, args: Vec<String>) {
        let (shared, lines) = (self.clone(), lines.clone());
        std::thread::spawn(move || {
            let result = shared.tool.output(&args);
            shared.run(&lines, |a, io| a.ran(&args, result, io));
        });
    }

    fn keep_stderr(&self, bytes: &[u8]) {
        let mut tail = lock(&self.stderr);
        tail.extend_from_slice(bytes);
        let extra = tail.len().saturating_sub(MAX_STDERR);
        tail.drain(..extra);
    }
}

/// Agente che si sta chiudendo su un thread a parte. La stessa sessione non può stare in due
/// processi: chi vuole riprenderla aspetta [`Self::outcome`], che arriva insieme al risveglio della
/// coda degli eventi della sessione.
pub struct Closing(Arc<OnceLock<bool>>);

impl Closing {
    /// `None` finché la chiusura è in corso, poi se il processo è finito davvero.
    pub fn outcome(&self) -> Option<bool> {
        self.0.get().copied()
    }

    /// Chiusura che finisce quando lo decide la prova.
    #[cfg(test)]
    pub fn by_hand() -> (Self, Arc<OnceLock<bool>>) {
        let outcome = Arc::new(OnceLock::new());
        (Self(outcome.clone()), outcome)
    }
}

/// Dice com'è andata una chiusura e sveglia la UI. Lo fa il drop, così la fine arriva anche se il
/// thread non parte o va in panic: chi aspetta non resta fermo per sempre.
struct Ending {
    outcome: Arc<OnceLock<bool>>,
    inbox: Arc<ChatInbox>,
}

impl Drop for Ending {
    fn drop(&mut self) {
        let _ = self.outcome.set(false);
        self.inbox.waker.wake(self.inbox.wake);
    }
}

/// Processo di un agente legato a una conversazione. Il drop lo chiude: prima stdin, così salva la
/// sua sessione, poi dopo [`GRACE`] a forza, con tutti i discendenti. La UI non aspetta.
pub struct ChatSession {
    shared: Arc<Shared>,
    lines: Lines,
    proc: Arc<Proc>,
}

impl ChatSession {
    /// Avvia il processo. Gli eventi arrivano in `inbox` con chiave `key`; l'ultimo è
    /// [`ChatEvent::Exited`] se il processo finisce senza che Spritzer lo abbia chiuso.
    fn start(key: u32, launch: &Launch, adapter: Box<dyn Adapter>, job: Option<&Job>, inbox: Arc<ChatInbox>) -> Result<Self, ChatError> {
        let Some((program, mut args)) = super::programs::resolve_program(&launch.command) else {
            return Err(ChatError::new(ErrorKind::NotInstalled, "Agente non trovato su questo computer").detail(&launch.command));
        };
        let own_args = args.clone();
        args.extend(launch.args.iter().cloned());
        // Se Spritzer gira dentro un suo terminale, gli hook dell'agente non devono credersi lì.
        let mut env = vec![(crate::boundary::cli::hook::ENV_PANE.to_string(), None)];
        env.extend(launch.env.iter().cloned());
        let error = |e: std::io::Error| ChatError::new(ErrorKind::Process, "Impossibile avviare l'agente").detail(e.to_string());
        let spec = child::Spec { program: &program, args: &args, cwd: &launch.cwd, env: &env };
        let child::Child { stdin, stdout, stderr, proc } = child::spawn(&spec, job).map_err(error)?;
        let started = proc.clone();
        let failed = |e: std::io::Error| {
            started.kill_tree();
            error(e)
        };

        let (lines, to_write) = channel();
        let shared = Arc::new(Shared {
            key,
            tool: Tool { program: program.clone(), args: own_args, cwd: launch.cwd.clone(), env: env.clone() },
            adapter: Mutex::new(adapter),
            inbox,
            stderr: Mutex::new(Vec::new()),
            closed: AtomicBool::new(false),
        });
        let thread = |name: &str, stack: usize| std::thread::Builder::new().name(format!("chat-{name}-{key}")).stack_size(stack);

        thread("write", SMALL_STACK).spawn(move || write_lines(stdin, to_write)).map_err(&failed)?;

        let p = proc.clone();
        let waiter = thread("wait", SMALL_STACK)
            .spawn(move || {
                let code = p.wait(None);
                // Un discendente rimasto vivo terrebbe aperte le pipe e il lettore non finirebbe mai.
                p.kill_tree();
                code
            })
            .map_err(&failed)?;

        let s = shared.clone();
        let errors = thread("err", SMALL_STACK)
            .spawn(move || {
                let mut stderr = stderr;
                let mut buf = [0u8; 4096];
                while let Ok(n @ 1..) = stderr.read(&mut buf) {
                    s.keep_stderr(&buf[..n]);
                }
            })
            .map_err(&failed)?;

        // Prima del lettore: la presentazione precede qualunque risposta.
        shared.run(&lines, |a, io| a.start(io));
        let limit = lock(&shared.adapter).startup_limit();
        if let Some(limit) = limit {
            let (s, p, l) = (shared.clone(), proc.clone(), lines.clone());
            let watch = move || {
                if p.wait(Some(limit)).is_some() {
                    return;
                }
                let mut late = false;
                s.run(&l, |a, io| {
                    late = !a.ready();
                    if late {
                        a.timed_out(io);
                    }
                });
                if late {
                    p.kill_tree();
                }
            };
            thread("start", READER_STACK).spawn(watch).map_err(&failed)?;
        }
        let session = Self { shared: shared.clone(), lines: lines.clone(), proc };
        thread("read", READER_STACK)
            .spawn(move || {
                read_messages(stdout, &shared, &lines);
                let _ = lines.send(None);
                let code = waiter.join().ok().flatten();
                let _ = errors.join();
                if !shared.closed.load(Ordering::Relaxed) {
                    let stderr = String::from_utf8_lossy(&lock(&shared.stderr)).trim().to_string();
                    shared.run(&lines, |a, io| a.exited(&stderr, io));
                    shared.inbox.push(shared.key, vec![ChatEvent::Exited { code: code.map(|c| c as i32), stderr }]);
                }
            })
            .map_err(&failed)?;
        Ok(session)
    }

    pub fn command(&self, cmd: ChatCommand) {
        self.shared.run(&self.lines, |a, io| a.command(cmd, io));
    }

    /// Spegnerlo a riposo farebbe perdere qualcosa ([`Adapter::holds`]).
    pub fn holds(&self) -> bool {
        lock(&self.shared.adapter).holds()
    }

    /// Vedi [`Adapter::customized`].
    pub fn customized(&self) -> bool {
        lock(&self.shared.adapter).customized()
    }

    /// Vedi [`Adapter::unused`].
    pub fn unused(&self) -> bool {
        lock(&self.shared.adapter).unused()
    }

    /// Ultimo saluto all'agente; `true` se c'è una richiesta da lasciargli finire.
    fn goodbye(&self) -> bool {
        let mut sent = false;
        self.shared.run(&self.lines, |a, io| {
            a.closing(io);
            sent = !io.send.is_empty();
        });
        sent
    }

    pub fn pid(&self) -> u32 {
        self.proc.pid
    }

    /// Chiude subito il processo e aspetta che sia finito (al più [`GRACE`]): serve quando la stessa
    /// sessione deve ripartire altrove, perché un agente gira in un solo posto alla volta.
    pub fn stop(self) {
        self.shared.closed.store(true, Ordering::Relaxed);
        self.proc.kill_tree();
        self.proc.wait(Some(GRACE));
    }

    /// Come il drop, ma aspetta: stdin chiuso, [`GRACE`] per salvare la sessione, poi a forza.
    /// `false` se il processo è ancora vivo.
    pub fn finish(self) -> bool {
        // Alcuni agenti escono appena stdin si chiude, senza finire l'ultima richiesta.
        if !self.shared.closed.swap(true, Ordering::Relaxed) && self.goodbye() {
            self.proc.wait(Some(GOODBYE));
        }
        let _ = self.lines.send(None);
        self.proc.wait(Some(GRACE));
        self.proc.kill_tree();
        self.proc.wait(Some(GRACE)).is_some()
    }

    /// Come [`Self::finish`], su un thread a parte: la UI non aspetta.
    pub fn finish_later(self) -> Closing {
        self.close_later(Self::finish)
    }

    /// Come [`Self::stop`], ma aspetta la fine su un thread a parte. Il processo muore subito.
    pub fn stop_later(self) -> Closing {
        self.shared.closed.store(true, Ordering::Relaxed);
        self.proc.kill_tree();
        self.close_later(|s| s.proc.wait(Some(GRACE)).is_some())
    }

    fn close_later(self, close: fn(Self) -> bool) -> Closing {
        let ending = Ending { outcome: Arc::default(), inbox: self.shared.inbox.clone() };
        let closing = Closing(ending.outcome.clone());
        let run = move || {
            let ended = close(self);
            let _ = ending.outcome.set(ended);
        };
        // Se il thread non parte il drop della sessione la chiude lo stesso.
        let _ = std::thread::Builder::new().name("chat-rest".into()).stack_size(CLOSE_STACK).spawn(run);
        closing
    }
}

impl Drop for ChatSession {
    fn drop(&mut self) {
        if self.shared.closed.swap(true, Ordering::Relaxed) {
            return;
        }
        let goodbye = self.goodbye();
        // Un thread a parte: lo scrittore può essere fermo su un agente che non legge.
        let (proc, lines) = (self.proc.clone(), self.lines.clone());
        let close = move || {
            // Alcuni agenti escono appena stdin si chiude, senza finire l'ultima richiesta.
            if goodbye {
                proc.wait(Some(GOODBYE));
            }
            let _ = lines.send(None);
            proc.wait(Some(GRACE));
            proc.kill_tree();
        };
        if std::thread::Builder::new().name("chat-close".into()).stack_size(SMALL_STACK).spawn(close).is_err() {
            self.proc.kill_tree();
        }
    }
}

fn write_lines(mut stdin: impl Write, lines: Receiver<Option<Vec<u8>>>) {
    while let Ok(Some(line)) = lines.recv() {
        if stdin.write_all(&line).and_then(|()| stdin.flush()).is_err() {
            return;
        }
    }
}

/// Legge stdout fino alla fine. Le righe che non sono JSON si tengono con stderr: di solito sono
/// il motivo per cui l'agente non parte.
fn read_messages(stdout: impl Read, shared: &Arc<Shared>, lines: &Lines) {
    let mut input = BufReader::new(stdout);
    let mut line = Vec::new();
    while next_line(&mut input, &mut line, MAX_LINE) {
        let text = line.trim_ascii();
        if text.is_empty() {
            continue;
        }
        // Una sequenza UTF-8 rotta rovina un carattere, non tutto il messaggio.
        match serde_json::from_str::<Value>(&String::from_utf8_lossy(text)) {
            Ok(msg @ Value::Object(_)) => shared.run(lines, |a, io| a.message(msg, io)),
            _ => shared.keep_stderr(&line),
        }
    }
}

/// Legge una riga in `line` (senza conservare quelle oltre `max` byte, che restano vuote). `false`
/// alla fine dell'input.
fn next_line(input: &mut impl BufRead, line: &mut Vec<u8>, max: usize) -> bool {
    // Prima di mettersi in attesa: una riga grande non resta allocata per tutta la conversazione.
    if line.capacity() > KEEP_LINE {
        *line = Vec::new();
    }
    line.clear();
    let (mut any, mut skip) = (false, false);
    loop {
        let buf = match input.fill_buf() {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => return any,
        };
        if buf.is_empty() {
            return any;
        }
        any = true;
        let end = buf.iter().position(|b| *b == b'\n').map(|i| i + 1);
        let n = end.unwrap_or(buf.len());
        skip |= line.len() + n > max;
        if skip {
            line.clear();
        } else {
            line.extend_from_slice(&buf[..n]);
        }
        input.consume(n);
        if end.is_some() {
            return true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::chat::UserMessage;
    use std::sync::atomic::AtomicUsize;
    use std::time::Instant;

    /// Adattatore di prova: ogni messaggio diventa testo, ogni comando una riga per l'agente.
    struct Mirror;

    impl Adapter for Mirror {
        fn start(&mut self, io: &mut Io) {
            io.send.push(serde_json::json!({ "n": 0 }));
        }

        fn message(&mut self, msg: Value, io: &mut Io) {
            assert!(msg["panic"].is_null(), "messaggio che manda in panic l'adattatore");
            io.events.push(ChatEvent::Text { item: "m".into(), text: msg["n"].to_string() });
        }

        fn command(&mut self, cmd: ChatCommand, io: &mut Io) {
            if let ChatCommand::Send { message } = cmd {
                io.send.push(serde_json::json!({ "n": message.text }));
            }
        }
    }

    /// Dopo una riga grande il lettore non tiene il suo buffer mentre aspetta la successiva.
    #[test]
    fn una_riga_grande_non_resta_allocata() {
        let big = "x".repeat(KEEP_LINE * 4);
        let mut input = std::io::Cursor::new(format!("{big}\ncorta\n"));
        let mut line = Vec::new();
        assert!(next_line(&mut input, &mut line, MAX_LINE));
        assert_eq!(line.len(), big.len() + 1);
        assert!(next_line(&mut input, &mut line, MAX_LINE));
        assert_eq!(line, b"corta\n");
        assert!(line.capacity() <= KEEP_LINE, "capacità rimasta: {}", line.capacity());
        assert!(!next_line(&mut input, &mut line, MAX_LINE));
    }

    #[test]
    fn only_agents_with_an_adapter_have_an_engine() {
        let engines = [Engine::Claude, Engine::Codex, Engine::Copilot, Engine::Opencode, Engine::Antigravity];
        assert_eq!(engines.map(has_engine), [true, true, true, true, true]);
    }

    /// Il comando esterno riceve gli argomenti dell'utente, le variabili e dice perché fallisce.
    #[test]
    fn un_comando_dell_agente_da_la_sua_uscita() {
        let (program, args) = crate::boundary::system::programs::resolve_program("cmd.exe /d /c").unwrap();
        let env = vec![("SPRITZER_PROVA".to_string(), Some("ok".to_string()))];
        let tool = Tool { program, args, cwd: std::env::temp_dir(), env };
        assert_eq!(tool.output(&["echo %SPRITZER_PROVA%".into()]), Ok("ok".to_string()));
        assert_eq!(tool.output(&["echo rotto>&2& exit 3".into()]), Err("rotto".to_string()));
    }

    /// Una variabile dell'utente non riaccende ciò che l'adattatore spegne.
    #[test]
    fn le_variabili_dell_utente_non_tolgono_le_protezioni() {
        let mut env = vec![("COPILOT_ALLOW_ALL".to_string(), None), ("REGOLE".to_string(), Some("chiedi".to_string()))];
        let user = [("copilot_allow_all", "true"), ("REGOLE", "consenti"), ("API_URL", "x")].map(|(k, v)| (k.to_string(), v.to_string()));
        add_user_env(&mut env, &user);
        assert_eq!(env.len(), 3);
        assert_eq!(env[0].1, None);
        assert_eq!(env[1].1.as_deref(), Some("chiedi"));
        assert_eq!(env[2], ("API_URL".to_string(), Some("x".to_string())));
    }

    /// Senza fiducia non parte niente, per nessun agente (nemmeno quello finto).
    #[test]
    fn senza_fiducia_nessun_processo() {
        let inbox = Arc::new(ChatInbox::new(Waker::default()));
        let options = StartOptions { command: "cmd".into(), cwd: "C:\\".into(), ..Default::default() };
        for engine in [Engine::Claude, Engine::Codex, Engine::Copilot, Engine::Opencode, Engine::Antigravity] {
            let e = open(1, engine, &options, None, inbox.clone()).err().unwrap();
            assert_eq!(e.kind, ErrorKind::Untrusted, "{engine:?}");
        }
    }

    fn launch(command: &str) -> Launch {
        // Una sola stringa dopo `/c`: `&` e `|` restano operatori di cmd.
        Launch { command: "cmd.exe /d /c".into(), args: vec![command.into()], cwd: std::env::temp_dir(), env: Vec::new() }
    }

    /// Riga di comando che scrive `text` su stdout, con il file da cui lo prende: le virgolette del
    /// JSON non passano indenni da `echo`.
    fn print(name: &str, text: &str) -> (String, PathBuf) {
        let file = format!("spritzer-chat-{name}-{}.txt", std::process::id());
        let path = std::env::temp_dir().join(&file);
        std::fs::write(&path, text).unwrap();
        (format!("type {file}"), path)
    }

    /// Aspetta gli eventi finché `until` è soddisfatta (testo ricevuto, ultimo evento).
    fn collect(inbox: &ChatInbox, until: impl Fn(&str, Option<&ChatEvent>) -> bool) -> (String, Option<ChatEvent>) {
        let (mut text, mut last) = (String::new(), None);
        let start = Instant::now();
        while !until(&text, last.as_ref()) {
            assert!(start.elapsed() < Duration::from_secs(15), "tempo scaduto: {text:?} {last:?}");
            for (key, ev) in inbox.drain() {
                assert_eq!(key, 7);
                if let ChatEvent::Text { text: t, .. } = &ev {
                    text.push_str(t);
                }
                last = Some(ev);
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        (text, last)
    }

    #[test]
    fn output_lines_become_events_and_exit_is_reported() {
        let inbox = Arc::new(ChatInbox::new(Waker::default()));
        let (print, file) = print("righe", "avviso\n{\"n\":1}\n\n[2]\n{\"n\":3}");
        let l = launch(&format!("{print}& echo guasto 1>&2& exit 4"));
        let _s = ChatSession::start(7, &l, Box::new(Mirror), None, inbox.clone()).unwrap();
        let (text, last) = collect(&inbox, |_, last| matches!(last, Some(ChatEvent::Exited { .. })));
        let _ = std::fs::remove_file(file);
        assert_eq!(text, "13", "le righe non JSON si saltano");
        let Some(ChatEvent::Exited { code, stderr }) = last else { panic!() };
        assert_eq!(code, Some(4));
        assert!(stderr.contains("avviso") && stderr.contains("guasto"), "{stderr}");
    }

    /// `findstr` rimanda indietro ogni riga che riceve: prova scrittura, lettura e chiusura.
    #[test]
    fn commands_reach_the_process_and_closing_is_silent() {
        let inbox = Arc::new(ChatInbox::new(Waker::default()));
        let s = ChatSession::start(7, &launch("findstr n"), Box::new(Mirror), None, inbox.clone()).unwrap();
        s.command(ChatCommand::Send { message: UserMessage::text("ciao") });
        // findstr scrive a blocchi: le righe escono quando stdin si chiude.
        let _ = s.lines.send(None);
        let (text, last) = collect(&inbox, |_, last| matches!(last, Some(ChatEvent::Exited { .. })));
        assert_eq!(text, "0\"ciao\"");
        assert!(matches!(last, Some(ChatEvent::Exited { code: Some(0), .. })));

        let s = ChatSession::start(7, &launch("ping -n 60 127.0.0.1"), Box::new(Mirror), None, inbox.clone()).unwrap();
        let start = Instant::now();
        let proc = s.proc.clone();
        s.stop();
        assert!(proc.wait(Some(Duration::ZERO)).is_some() && start.elapsed() < Duration::from_secs(10));
        std::thread::sleep(Duration::from_millis(200));
        assert!(inbox.drain().is_empty(), "chiusa da noi: nessun evento");
    }

    /// La chiusura su un thread a parte torna subito e sveglia la UI a processo finito, non prima.
    #[test]
    fn closing_later_does_not_wait_and_wakes_at_the_end() {
        for kill in [false, true] {
            let (tx, woken) = channel();
            let tx = Mutex::new(tx);
            let inbox = Arc::new(ChatInbox::new(Waker::new(move |k| {
                let _ = lock(&tx).send(k);
            })));
            let s = ChatSession::start(7, &launch("ping -n 60 127.0.0.1 >nul"), Box::new(Mirror), None, inbox.clone()).unwrap();
            let proc = s.proc.clone();
            let start = Instant::now();
            let closing = if kill { s.stop_later() } else { s.finish_later() };
            assert!(start.elapsed() < GRACE, "la UI non aspetta");
            if !kill {
                assert_eq!(closing.outcome(), None, "ha ancora il tempo per salvare");
            }
            assert_eq!(woken.recv_timeout(Duration::from_secs(15)), Ok(Wake::Chat));
            assert_eq!(closing.outcome(), Some(true));
            assert!(proc.wait(Some(Duration::ZERO)).is_some());
            assert!(inbox.drain().is_empty(), "chiusa da noi: nessun evento");
        }
    }

    #[test]
    fn a_panic_in_the_adapter_becomes_an_error() {
        let inbox = Arc::new(ChatInbox::new(Waker::default()));
        let (print, file) = print("panic", "{\"panic\":1}\n{\"n\":5}\n");
        let _s = ChatSession::start(7, &launch(&print), Box::new(Mirror), None, inbox.clone()).unwrap();
        let start = Instant::now();
        let mut events = Vec::new();
        while !matches!(events.last(), Some((_, ChatEvent::Exited { .. }))) {
            assert!(start.elapsed() < Duration::from_secs(15), "{events:?}");
            events.extend(inbox.drain());
            std::thread::sleep(Duration::from_millis(10));
        }
        let _ = std::fs::remove_file(file);
        assert!(matches!(&events[0].1, ChatEvent::Error { error } if error.kind == ErrorKind::Protocol));
        assert_eq!(events[1].1, ChatEvent::Text { item: "m".into(), text: "5".into() });
    }

    /// Adattatore di un agente che non si presenta mai.
    struct Silent;

    impl Adapter for Silent {
        fn message(&mut self, _msg: Value, _io: &mut Io) {}
        fn command(&mut self, _cmd: ChatCommand, _io: &mut Io) {}
        fn startup_limit(&self) -> Option<Duration> {
            Some(Duration::from_millis(300))
        }
        fn ready(&self) -> bool {
            false
        }
        fn timed_out(&mut self, io: &mut Io) {
            io.events.push(ChatEvent::Status { text: Some("tardi".into()) });
        }
        fn exited(&mut self, stderr: &str, io: &mut Io) {
            io.events.push(ChatEvent::Status { text: Some(format!("fine{stderr}")) });
        }
    }

    #[test]
    fn a_silent_agent_is_closed_after_the_startup_limit() {
        let inbox = Arc::new(ChatInbox::new(Waker::default()));
        let l = launch("ping -n 60 127.0.0.1 >nul");
        let _s = ChatSession::start(7, &l, Box::new(Silent), None, inbox.clone()).unwrap();
        let start = Instant::now();
        let mut events = Vec::new();
        while !matches!(events.last(), Some((_, ChatEvent::Exited { .. }))) {
            assert!(start.elapsed() < Duration::from_secs(15), "{events:?}");
            events.extend(inbox.drain());
            std::thread::sleep(Duration::from_millis(10));
        }
        let status = |t: &str| (7, ChatEvent::Status { text: Some(t.into()) });
        assert_eq!(events[..2], [status("tardi"), status("fine")]);
    }

    #[test]
    fn long_transcripts_are_read_from_a_whole_line() {
        let path = std::env::temp_dir().join(format!("spritzer-chat-tail-{}.txt", std::process::id()));
        std::fs::write(&path, "prima\nseconda\nterza\n").unwrap();
        assert_eq!(tail(&path, 100).unwrap(), ("prima\nseconda\nterza\n".into(), false));
        assert_eq!(tail(&path, 9).unwrap(), ("terza\n".into(), true));
        std::fs::remove_file(&path).unwrap();
        assert!(tail(&path, 9).is_err());
    }

    #[test]
    fn missing_program_is_a_readable_error() {
        let inbox = Arc::new(ChatInbox::new(Waker::default()));
        let l = Launch { command: "spritzer-agente-inesistente --x".into(), cwd: std::env::temp_dir(), ..Default::default() };
        let e = ChatSession::start(7, &l, Box::new(Mirror), None, inbox).err().unwrap();
        assert_eq!(e.kind, ErrorKind::NotInstalled);
    }

    #[test]
    fn inbox_joins_text_and_wakes_once() {
        let wakes = Arc::new(AtomicUsize::new(0));
        let w = wakes.clone();
        let inbox = ChatInbox::new(Waker::new(move |k| {
            assert_eq!(k, Wake::Chat);
            w.fetch_add(1, Ordering::Relaxed);
        }));
        let text = |item: &str, t: &str| ChatEvent::Text { item: item.into(), text: t.into() };
        inbox.push(1, vec![text("a", "x"), text("a", "y"), text("b", "z")]);
        inbox.push(1, vec![text("b", "w")]);
        inbox.push(2, vec![text("b", "!")]);
        inbox.push(2, Vec::new());
        assert_eq!(wakes.load(Ordering::Relaxed), 1);
        assert_eq!(inbox.drain(), [(1, text("a", "xy")), (1, text("b", "zw")), (2, text("b", "!"))]);
        inbox.push(1, vec![ChatEvent::TurnStarted]);
        assert_eq!(wakes.load(Ordering::Relaxed), 2);

        // Ciò che non si è fatto in tempo ad applicare torna davanti, in ordine e senza risvegli.
        let taken = inbox.drain();
        inbox.push(3, vec![ChatEvent::TurnStarted]);
        inbox.put_back([taken, vec![(1, text("c", "k"))]].concat());
        assert_eq!(wakes.load(Ordering::Relaxed), 3);
        assert_eq!(inbox.drain(), [(1, ChatEvent::TurnStarted), (1, text("c", "k")), (3, ChatEvent::TurnStarted)]);
        wakes.store(2, Ordering::Relaxed);

        // Coda dei delegati: sveglia con Wake::Delegate.
        let got = wakes.clone();
        let waker = Waker::new(move |k| {
            assert_eq!(k, Wake::Delegate);
            got.fetch_add(1, Ordering::Relaxed);
        });
        let delegates = ChatInbox::with_wake(waker, Wake::Delegate);
        delegates.push(1, vec![ChatEvent::TurnStarted]);
        assert_eq!(wakes.load(Ordering::Relaxed), 3);
    }

    #[test]
    fn long_lines_are_dropped_without_losing_the_next() {
        let mut input = BufReader::with_capacity(4, &b"corta\r\nquesta e' troppo lunga\nfine"[..]);
        let mut line = Vec::new();
        let mut got = Vec::new();
        while next_line(&mut input, &mut line, 10) {
            got.push(String::from_utf8_lossy(&line).trim().to_string());
        }
        assert_eq!(got, ["corta", "", "fine"]);
    }
}
