//! Agente finto: rilegge una conversazione registrata, per i test e per provare l'interfaccia senza
//! un agente vero (e senza consumo).
//!
//! La registrazione è un file di [`Recorded`], una riga JSON per evento: lo stesso formato con cui
//! si salvano le conversazioni, quindi una chat vera si può rivedere così com'è. Gli eventi che
//! nascono dall'utente non si riproducono: il finto si ferma lì e aspetta che l'utente faccia la
//! stessa cosa (un messaggio, la risposta a una scheda).
//!
//! È un processo come gli altri agenti (`spritzer chat-fake <file> [velocità]`), così passa dalla
//! stessa strada: su stdout manda [`ChatEvent`], su stdin riceve [`ChatCommand`]. Impostando
//! [`ENV_FILE`] prende il posto di qualunque motore aperto con [`super::open`].

use super::{Adapter, Io, Launch};
#[cfg(test)]
use super::ChatInbox;
use crate::entity::chat::{ChatCommand, ChatError, ChatEvent, ErrorKind, Recorded, Reply, TurnEnd};
use serde_json::Value;
use std::io::Write;
use std::path::Path;
use std::sync::mpsc::{RecvTimeoutError, channel};
#[cfg(test)]
use std::sync::atomic::{AtomicBool, Ordering};
#[cfg(test)]
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Sottocomando nascosto di `spritzer`.
pub const SUBCOMMAND: &str = "chat-fake";
/// File da riprodurre al posto degli agenti veri.
pub const ENV_FILE: &str = "SPRITZER_CHAT_FAKE";
/// Velocità della riproduzione: 1 come registrata, 0 senza attese.
pub const ENV_SPEED: &str = "SPRITZER_CHAT_FAKE_SPEED";

/// Attesa più lunga fra due eventi: nelle registrazioni vere ci sono pause di minuti.
const MAX_WAIT: u64 = 3000;

/// Agente finto chiesto con le variabili d'ambiente.
pub(super) fn from_env(cwd: &Path) -> Option<Result<(Launch, Box<dyn Adapter>), ChatError>> {
    let file = std::env::var(ENV_FILE).ok().filter(|f| !f.trim().is_empty())?;
    let speed = std::env::var(ENV_SPEED).ok().and_then(|s| s.parse().ok()).unwrap_or(1.0);
    Some(launch(&file, speed, cwd))
}

/// Avvio di questo stesso eseguibile come agente finto.
pub fn launch(file: &str, speed: f32, cwd: &Path) -> Result<(Launch, Box<dyn Adapter>), ChatError> {
    let error = |detail: String| ChatError::new(ErrorKind::Process, "Impossibile avviare l'agente").detail(detail);
    let exe = std::env::current_exe().map_err(|e| error(e.to_string()))?;
    let file = std::path::absolute(file).map_err(|e| error(e.to_string()))?;
    let launch = Launch {
        command: format!("\"{}\"", exe.display()),
        args: vec![SUBCOMMAND.into(), file.display().to_string(), speed.to_string()],
        cwd: cwd.to_path_buf(),
        env: Vec::new(),
    };
    Ok((launch, Box::new(Neutral)))
}

/// Protocollo dell'agente finto: eventi e comandi neutri, senza traduzione.
struct Neutral;

impl Adapter for Neutral {
    fn message(&mut self, msg: Value, io: &mut Io) {
        io.events.extend(serde_json::from_value(msg));
    }

    fn command(&mut self, cmd: ChatCommand, io: &mut Io) {
        io.send.extend(serde_json::to_value(cmd));
    }
}

/// Prossima mossa dell'agente finto.
#[derive(Debug, PartialEq)]
enum Next {
    /// Manda l'evento dopo tanti millisecondi.
    Emit(u64, ChatEvent),
    /// Aspetta un comando.
    Wait,
    /// Il processo registrato era finito qui, con questo codice e queste righe di stderr.
    Exit(i32, String),
}

/// Riproduzione di una registrazione, senza I/O né orologio.
struct Player {
    script: Vec<Recorded>,
    pos: usize,
    in_turn: bool,
    /// Turni inventati dopo la fine della registrazione.
    extra: u32,
}

impl Player {
    fn new(script: Vec<Recorded>) -> Self {
        Self { script, pos: 0, in_turn: false, extra: 0 }
    }

    /// Evento registrato a cui si è arrivati, saltando quelli che riguardano solo la coda.
    fn current(&mut self) -> Option<&Recorded> {
        while matches!(self.script.get(self.pos)?.event, ChatEvent::Queued { .. } | ChatEvent::Unqueued { .. }) {
            self.pos += 1;
        }
        self.script.get(self.pos)
    }

    fn next(&mut self) -> Next {
        let before = self.pos.checked_sub(1).and_then(|i| self.script.get(i)).map(|r| r.at);
        let Some(r) = self.current() else { return Next::Wait };
        let wait = before.map_or(0, |b| r.at.saturating_sub(b)).min(MAX_WAIT);
        match r.event.clone() {
            ChatEvent::User { .. } | ChatEvent::Answered { reply: Some(_), .. } => Next::Wait,
            ChatEvent::Exited { code, stderr } => Next::Exit(code.unwrap_or(1), stderr),
            ev => Next::Emit(wait, ev),
        }
    }

    /// L'evento di [`Self::next`] è stato mandato.
    fn sent(&mut self) {
        if matches!(self.current().map(|r| &r.event), Some(ChatEvent::TurnEnded { .. })) {
            self.in_turn = false;
        }
        self.pos += 1;
    }

    /// Comando della conversazione; restituisce gli eventi da mandare subito.
    fn command(&mut self, cmd: ChatCommand) -> Vec<ChatEvent> {
        match cmd {
            ChatCommand::Send { message } => {
                // Un messaggio arrivato prima del suo punto porta avanti la registrazione.
                self.skip_to(|ev| matches!(ev, ChatEvent::User { .. }));
                if self.current().is_some() {
                    self.pos += 1;
                    self.in_turn = true;
                    return Vec::new();
                }
                self.extra += 1;
                let text = format!("Risposta finta a «{}»: la registrazione è finita.", message.text.trim());
                vec![
                    ChatEvent::TextDone { item: format!("finto-{}", self.extra), text: Some(text) },
                    ChatEvent::TurnEnded { end: TurnEnd::Completed },
                ]
            }
            ChatCommand::Interrupt if self.in_turn => {
                self.end_turn();
                vec![ChatEvent::TurnEnded { end: TurnEnd::Interrupted }]
            }
            ChatCommand::Answer { id, reply } => {
                let Some(ChatEvent::Answered { id: expected, reply: Some(recorded), .. }) = self.current().map(|r| r.event.clone()) else {
                    return Vec::new();
                };
                if id != expected {
                    return Vec::new();
                }
                let denied = |r: &Reply| matches!(r, Reply::Deny { .. });
                if denied(&reply) == denied(&recorded) {
                    self.pos += 1;
                    return Vec::new();
                }
                // Risposta diversa da quella registrata: il seguito non avrebbe senso.
                self.end_turn();
                vec![
                    ChatEvent::TextDone { item: format!("finto-{id}"), text: Some("Va bene, mi fermo qui.".into()) },
                    ChatEvent::TurnEnded { end: TurnEnd::Completed },
                ]
            }
            _ => Vec::new(),
        }
    }

    /// Salta il resto del turno registrato.
    fn end_turn(&mut self) {
        self.in_turn = false;
        self.skip_to(|ev| matches!(ev, ChatEvent::User { .. }));
    }

    fn skip_to(&mut self, stop: impl Fn(&ChatEvent) -> bool) {
        let ahead = self.script.get(self.pos..).unwrap_or_default();
        self.pos += ahead.iter().position(|r| stop(&r.event)).unwrap_or(ahead.len());
    }
}

/// Agente finto in-process per le prove che non possono avviare un processo figlio (la sessione
/// nascosta di SmallMonk): stessa [`Player`] e stesso protocollo del sottocomando, senza I/O.
#[cfg(test)]
pub(crate) struct Local {
    player: Mutex<Player>,
    inbox: Arc<ChatInbox>,
    exited: AtomicBool,
}

#[cfg(test)]
impl Local {
    pub(crate) fn start(text: &str, inbox: Arc<ChatInbox>) -> Self {
        let mut player = Player::new(Recorded::parse(text));
        let mut events = Vec::new();
        let exited = drain_next(&mut player, &mut events);
        let local = Self { player: Mutex::new(player), inbox, exited: AtomicBool::new(exited) };
        local.inbox.push(0, events);
        local
    }

    pub(crate) fn command(&self, cmd: ChatCommand) {
        if self.exited.load(Ordering::Relaxed) {
            return;
        }
        let mut player = self.player.lock().unwrap_or_else(|e| e.into_inner());
        let mut events = player.command(cmd);
        let exited = drain_next(&mut player, &mut events);
        if exited {
            self.exited.store(true, Ordering::Relaxed);
        }
        drop(player);
        self.inbox.push(0, events);
    }

    pub(crate) fn stop(self) {
        self.exited.store(true, Ordering::Relaxed);
    }
}

#[cfg(test)]
fn drain_next(player: &mut Player, events: &mut Vec<ChatEvent>) -> bool {
    loop {
        match player.next() {
            Next::Emit(_, event) => {
                player.sent();
                events.push(event);
            }
            Next::Wait => return false,
            Next::Exit(code, stderr) => {
                events.push(ChatEvent::Exited { code: Some(code), stderr });
                return true;
            }
        }
    }
}

/// Esegue il sottocomando; restituisce il codice di uscita.
pub fn run(args: &[String]) -> i32 {
    let Some(file) = args.first() else {
        eprintln!("uso: spritzer {SUBCOMMAND} <file.jsonl> [velocità, 0 = senza attese]");
        return 2;
    };
    let text = match std::fs::read_to_string(file) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("{file}: {e}");
            return 2;
        }
    };
    let speed: f32 = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(1.0);
    let mut player = Player::new(Recorded::parse(&text));

    let (tx, commands) = channel();
    std::thread::spawn(move || {
        for line in std::io::stdin().lines().map_while(Result::ok) {
            if let Ok(cmd) = serde_json::from_str::<ChatCommand>(&line)
                && tx.send(cmd).is_err()
            {
                return;
            }
        }
    });
    loop {
        let next = player.next();
        let received = match &next {
            Next::Emit(ms, _) if speed > 0.0 => commands.recv_timeout(Duration::from_millis((*ms as f32 / speed) as u64)),
            Next::Emit(..) => commands.try_recv().map_err(|e| match e {
                std::sync::mpsc::TryRecvError::Empty => RecvTimeoutError::Timeout,
                std::sync::mpsc::TryRecvError::Disconnected => RecvTimeoutError::Disconnected,
            }),
            Next::Wait => commands.recv().map_err(|_| RecvTimeoutError::Disconnected),
            Next::Exit(code, stderr) => {
                eprint!("{stderr}");
                return *code;
            }
        };
        let events = match (received, next) {
            (Ok(cmd), _) => player.command(cmd),
            // Stdin chiuso: come un agente vero, finisce.
            (Err(RecvTimeoutError::Disconnected), _) => return 0,
            (Err(RecvTimeoutError::Timeout), Next::Emit(_, ev)) => {
                player.sent();
                vec![ev]
            }
            (Err(RecvTimeoutError::Timeout), _) => Vec::new(),
        };
        let mut out = std::io::stdout().lock();
        for ev in events {
            let line = serde_json::to_string(&ev).unwrap_or_default();
            if writeln!(out, "{line}").and_then(|()| out.flush()).is_err() {
                return 0;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::chat::{Activity, Answer, Conversation, EntryKind, Outcome, Pending, PermissionMode, Rule, StepStatus, UserMessage};

    const TURNO: &str = include_str!("../../../../tests/fixtures/chat/turno.jsonl");
    const DOMANDE: &str = include_str!("../../../../tests/fixtures/chat/domande.jsonl");

    fn player(text: &str) -> Player {
        let script = Recorded::parse(text);
        assert_eq!(script.len(), text.lines().count(), "righe non valide nella registrazione");
        Player::new(script)
    }

    /// Fa parlare finto e conversazione finché il finto aspetta l'utente.
    fn play(p: &mut Player, c: &mut Conversation, first: Outcome) {
        let mut commands = first.commands;
        loop {
            for cmd in std::mem::take(&mut commands) {
                for ev in p.command(cmd) {
                    commands.extend(c.apply(ev, 0).commands);
                }
            }
            if !commands.is_empty() {
                continue;
            }
            let Next::Emit(_, ev) = p.next() else { return };
            p.sent();
            commands = c.apply(ev, 0).commands;
        }
    }

    fn start() -> (Player, Conversation) {
        let (mut p, mut c) = (player(TURNO), Conversation::new(PermissionMode::Ask));
        play(&mut p, &mut c, Outcome::default());
        assert!(c.session().is_some() && !c.options().models.is_empty(), "dati della sessione prima del primo messaggio");
        assert_eq!(c.activity(), Activity::New);
        let out = c.send(UserMessage::text("collega gli sconti"), 0);
        play(&mut p, &mut c, out);
        (p, c)
    }

    #[test]
    fn recording_plays_to_the_end_with_the_users_answers() {
        let (mut p, mut c) = start();
        assert_eq!(c.activity(), Activity::Waiting);
        let Pending::Permission(req) = c.pending()[0].clone() else { panic!() };
        let out = c.answer(&req.id, Reply::Allow, Rule::for_request(&req), 0);
        play(&mut p, &mut c, out);
        assert_eq!(c.activity(), Activity::Done);
        let count = |f: fn(&EntryKind) -> bool| c.entries().iter().filter(|e| f(&e.kind)).count();
        assert_eq!(count(|k| matches!(k, EntryKind::File(_))), 2);
        assert!(count(|k| matches!(k, EntryKind::Step(s) if s.status == StepStatus::Done)) >= 3);
        assert!(!c.todos().is_empty() && c.usage().context_used.is_some());
        // Finita la registrazione risponde comunque.
        let out = c.send(UserMessage::text("e poi?"), 0);
        play(&mut p, &mut c, out);
        assert_eq!(c.activity(), Activity::Done);
        assert!(matches!(&c.entries().last().unwrap().kind, EntryKind::Text { text, .. } if text.contains("e poi?")));
    }

    #[test]
    fn questions_plan_and_error_are_played() {
        let (mut p, mut c) = (player(DOMANDE), Conversation::new(PermissionMode::Ask));
        play(&mut p, &mut c, Outcome::default());
        let out = c.send(UserMessage::text("esporta"), 0);
        play(&mut p, &mut c, out);
        let pick = |s: &str| Answer { choices: vec![s.into()], text: None };
        let out = c.answer("q1", Reply::Answers { answers: vec![pick("JSON"), pick("Sconto")] }, None, 0);
        play(&mut p, &mut c, out);
        assert!(matches!(c.pending(), [Pending::Plan(_)]));
        let out = c.answer("pl1", Reply::Approve { mode: PermissionMode::AcceptEdits }, None, 0);
        play(&mut p, &mut c, out);
        assert_eq!((c.activity(), c.mode()), (Activity::Done, PermissionMode::AcceptEdits));
        let out = c.send(UserMessage::text("sì"), 0);
        play(&mut p, &mut c, out);
        assert_eq!(c.activity(), Activity::Failed);
    }

    #[test]
    fn denying_or_interrupting_ends_the_turn() {
        let (mut p, mut c) = start();
        let id = c.pending()[0].id().to_string();
        let out = c.answer(&id, Reply::Deny { message: None }, None, 0);
        play(&mut p, &mut c, out);
        assert_eq!(c.activity(), Activity::Done);

        let (mut p, mut c) = start();
        let out = c.interrupt();
        play(&mut p, &mut c, out);
        assert_eq!((c.activity(), c.pending().len()), (Activity::Interrupted, 0));
    }

    #[test]
    fn waits_are_the_recorded_ones_with_a_limit() {
        let at = |at, event| Recorded { at, event };
        let mut p = Player::new(vec![
            at(1000, ChatEvent::TurnStarted),
            at(1250, ChatEvent::Status { text: None }),
            at(900_000, ChatEvent::TurnEnded { end: TurnEnd::Completed }),
            at(900_001, ChatEvent::Exited { code: Some(3), stderr: "x".into() }),
        ]);
        let mut waits = Vec::new();
        while let Next::Emit(ms, _) = p.next() {
            waits.push(ms);
            p.sent();
        }
        assert_eq!(waits, [0, 250, MAX_WAIT]);
        assert_eq!(p.next(), Next::Exit(3, "x".into()));
    }

    #[test]
    fn neutral_protocol_ignores_unknown_events() {
        let mut io = Io::default();
        Neutral.message(serde_json::json!({ "type": "ologramma" }), &mut io);
        Neutral.message(serde_json::json!({ "type": "turn_started" }), &mut io);
        Neutral.command(ChatCommand::Interrupt, &mut io);
        assert_eq!(io, Io { send: vec![serde_json::json!({ "type": "interrupt" })], events: vec![ChatEvent::TurnStarted], ..Io::default() });
    }
}
