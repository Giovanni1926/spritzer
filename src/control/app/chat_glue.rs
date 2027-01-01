//! Conversazione dentro un pane (#243): stato ([`ChatPane`]), processo dell'agente, eventi in
//! arrivo (`Wake::Chat`), stato mostrato in pane, tab e colonna Agenti, disposizione e scorrimento.
//!
//! Il modello è [`Conversation`] (`src/entity/chat`), il motore [`ChatSession`]
//! (`src/boundary/system/agent_chat`), la vista [`View`] (`src/boundary/ui/chat`). I tasti del
//! campo per scrivere sono in `chat_input_glue.rs`, mouse e tasti del registro in
//! `chat_log_glue.rs`, le risposte a permessi, domande e piani in `chat_cards_glue.rs`.
//!
//! Apertura, salvataggio dei messaggi e ripresa delle sessioni sono in `chat_store_glue.rs`.
//!
//! Il processo dell'agente parte al primo messaggio, non all'apertura del pane: riaprire l'app con
//! molte conversazioni non avvia nulla. Prima lo avviano solo gesti dell'utente che hanno bisogno
//! dei suoi elenchi ([`App::chat_warm`]).
//!
//! Chiudere un agente può durare qualche secondo e la stessa sessione non può stare in due processi.
//! La UI non aspetta: ciò che ha bisogno della fine resta in [`After`] e riparte al risveglio che la
//! segnala ([`App::chat_rested`]).

use super::panes::{PaneBody, PaneState};
use super::{App, GAP};
use crate::boundary::system::agent_chat::{self, ChatSession, Closing, SessionMcp, StartOptions};
use crate::boundary::system::chat_store::{ChatFile, Unsaved};
use crate::boundary::system::trust;
use crate::boundary::ui::chat::View;
use crate::boundary::ui::chat::log::Scene;
use crate::boundary::ui::chat::composer::Composing;
use crate::boundary::ui::chat::usage::UsageBar;
use crate::boundary::ui::header;
use crate::control::workspace::Program;
use crate::entity::agent_env::{self, Target};
use crate::entity::chat::options;
use crate::entity::chat::{Activity, ChatCommand, ChatError, ChatEvent, Conversation, Engine, EntryKind, ErrorKind, Outcome, Recorded, StepStatus, TurnEnd, UserMessage};
use crate::entity::config::Config;
use crate::entity::i18n::{fill, tr};
use crate::entity::layout::{PaneId, Rect};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// Agente di una conversazione nuova, finché non lo si sceglie all'apertura (#253).
pub(super) const DEFAULT_ENGINE: Engine = Engine::Claude;
const TAKEN: &str = "Questa conversazione è aperta in un'altra finestra di Spritzer: continua lì";
/// Il pane passa al terminale appena l'agente si è chiuso (#255).
pub(super) const LEAVING: &str = "L'agente si sta chiudendo: fra poco qui si apre il terminale";
/// Riprende gli eventi rimasti dopo un giro troppo lungo ([`App::chat_wake`]). Un timer lascia passare
/// tastiera e mouse; un altro risveglio no, perché i messaggi della finestra passano davanti.
pub(super) const DRAIN_TIMER: usize = 0x4348;
const DRAIN_PAUSE_MS: u32 = 10;
/// Quanto può durare un giro di eventi.
const DRAIN_BUDGET: Duration = Duration::from_millis(8);
/// Scorrimento per uno scatto della rotella (120 unità), in DIP.
const WHEEL_STEP: f32 = 60.0;

/// Chi è il soggetto di una conversazione: una chat normale o il pane di un delegato (#262).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum ChatLink {
    Normal,
    Delegate { parent: PaneId, run: String, agent: String, task: String },
    /// Pane che segue un subagente della conversazione `parent`: `step` è il passo che l'ha avviato.
    Subagent { parent: PaneId, step: String },
}

/// Ciò che aspetta la fine dell'agente che si sta chiudendo.
#[derive(Default)]
struct After {
    /// Per l'agente nuovo: il messaggio del turno già aperto e i comandi fuori turno.
    commands: Vec<ChatCommand>,
    /// L'agente nuovo parte anche senza niente da mandare ([`App::chat_warm`]).
    warm: bool,
    /// Il pane diventa il terminale con questo programma.
    terminal: Option<Program>,
}

impl After {
    fn is_empty(&self) -> bool {
        self.commands.is_empty() && !self.warm && self.terminal.is_none()
    }
}

fn is_send(c: &ChatCommand) -> bool {
    matches!(c, ChatCommand::Send { .. })
}

/// Conversazione aperta in un pane.
pub(super) struct ChatPane {
    pub(super) engine: Engine,
    pub(super) conversation: Conversation,
    /// Processo dell'agente: c'è dal primo messaggio finché non si chiude da solo. Il drop lo
    /// chiude.
    pub(super) session: Option<ChatSession>,
    pub(super) view: View,
    /// Schermata «Nuova conversazione» (#253).
    pub(super) start: super::new_chat_glue::Start,
    /// Messaggi sul disco.
    pub(super) file: ChatFile,
    /// Chat normale o pane che mostra la conversazione di un delegato.
    pub(super) link: ChatLink,
    /// Eventi visti all'ultimo controllo e da quando non ne arrivano: per spegnere l'agente a riposo.
    quiet: Option<(u64, Instant)>,
    /// Agente che si sta ancora chiudendo.
    resting: Option<Closing>,
    after: After,
    /// Ultimo errore di scrittura, da mostrare.
    unsaved: Option<String>,
    /// Impronta delle variabili «$env» con cui è partito l'agente.
    env_fp: u64,
    /// Impronta delle variabili di cui il modello ha già l'elenco.
    env_told: u64,
}

impl ChatPane {
    /// Conversazione con questi eventi, salvata in `file`: tutto è fermo finché l'utente non
    /// scrive.
    pub(super) fn open(engine: Engine, mut file: ChatFile, events: Vec<Recorded>) -> Self {
        let (conversation, added) = Conversation::restore(events);
        file.hold(added);
        Self { engine, conversation, session: None, view: View::default(), start: Default::default(), file, link: ChatLink::Normal, quiet: None, resting: None, after: After::default(), unsaved: None, env_fp: 0, env_told: 0 }
    }

    /// Pane che mostra la conversazione di un delegato: il processo e i messaggi stanno nel hub
    /// (`chat_delegate_glue.rs`), qui se ne tiene solo l'istantanea da disegnare e il campo.
    pub(super) fn open_delegate(
        engine: Engine,
        conversation: Conversation,
        parent: PaneId,
        run: String,
        agent: String,
        task: String,
    ) -> Self {
        let mut view = View::default();
        // L'elenco degli agenti richiamati è della conversazione delegante (#290).
        view.agents.hidden = true;
        Self {
            engine,
            conversation,
            session: None,
            view,
            start: Default::default(),
            file: ChatFile::default(),
            link: ChatLink::Delegate { parent, run, agent, task },
            quiet: None,
            resting: None,
            after: After::default(),
            env_fp: 0,
            env_told: 0,
            unsaved: None,
        }
    }

    /// Pane che segue un subagente: si legge soltanto, gli messaggia chi l'ha avviato.
    pub(super) fn open_subagent(engine: Engine, conversation: Conversation, parent: PaneId, step: String) -> Self {
        let mut chat = Self::open(engine, ChatFile::default(), Vec::new());
        chat.view.read_only = true;
        Self { conversation, link: ChatLink::Subagent { parent, step }, ..chat }
    }

    /// Il pane mostra la conversazione di qualcun altro (un delegato o un subagente): non ha un
    /// agente suo e non si salva.
    pub(super) fn is_delegate(&self) -> bool {
        self.link != ChatLink::Normal
    }

    /// Subagente seguito da questo pane: conversazione che l'ha avviato e id del passo.
    pub(super) fn subagent_link(&self) -> Option<(PaneId, &str)> {
        match &self.link {
            ChatLink::Subagent { parent, step } => Some((*parent, step.as_str())),
            _ => None,
        }
    }

    /// Conversazione delegante e id della delega, se questo è il pane di un delegato.
    pub(super) fn delegate_link(&self) -> Option<(PaneId, &str)> {
        match &self.link {
            ChatLink::Delegate { parent, run, .. } => Some((*parent, run.as_str())),
            ChatLink::Normal | ChatLink::Subagent { .. } => None,
        }
    }

    /// Conversazione vuota che non si salva.
    #[cfg(test)]
    pub(super) fn new(engine: Engine) -> Self {
        Self::open(engine, ChatFile::default(), Vec::new())
    }

    /// Cambia agente a una conversazione senza messaggi. `false` se non cambia niente.
    pub(super) fn choose(&mut self, engine: Engine) -> bool {
        if engine == self.engine || !self.conversation.entries().is_empty() || self.leaving() {
            return false;
        }
        self.engine = engine;
        self.file.restart(engine);
        // La conversazione nuova non riprende la sessione di quella di prima: niente da aspettare.
        self.session = None;
        self.resting = None;
        self.after = After::default();
        self.conversation = Conversation::default();
        self.start = Default::default();
        true
    }

    /// Ferma l'agente senza mandargli altro: il turno in corso risulta interrotto e la coda resta
    /// ferma (la cartella non è più fidata).
    pub(super) fn shut(&mut self, now: u64) {
        self.cut_turn(now);
        if let Some(s) = self.session.take() {
            self.resting = Some(s.stop_later());
        }
    }

    /// Chiude come interrotto il turno in corso, senza aspettare l'agente: ciò che era pronto per lui
    /// non parte e la coda resta ferma.
    fn cut_turn(&mut self, now: u64) {
        self.after.commands.clear();
        self.after.warm = false;
        if self.turn_open() {
            let stop = self.conversation.interrupt();
            self.file.append(stop.events);
            let ended = self.conversation.apply(ChatEvent::TurnEnded { end: TurnEnd::Interrupted }, now);
            self.file.append(ended.events);
            self.save();
        }
    }

    /// Nome del pane: quello dato dall'utente, il titolo della conversazione o l'agente. Nel pane
    /// di un delegato è il nome dell'agente del progetto.
    pub(super) fn name(&self, custom: Option<&str>) -> String {
        if let Some(custom) = custom {
            return custom.to_string();
        }
        if let ChatLink::Delegate { agent, .. } = &self.link {
            return agent.clone();
        }
        self.conversation.title().unwrap_or_else(|| self.engine.name().to_string())
    }

    /// Stato per intestazione, tab, colonna Agenti e suoni, con i nomi degli stati dei terminali.
    pub(super) fn state(&self) -> Option<&'static str> {
        state_of(self.conversation.activity())
    }

    /// Il turno è aperto: l'agente lavora o aspetta una risposta.
    pub(super) fn turn_open(&self) -> bool {
        self.conversation.turn_started().is_some()
    }

    /// Chiudere adesso farebbe perdere del lavoro: il turno è aperto, o l'agente l'ha chiuso
    /// lasciando deleghe in corso (#286).
    pub(super) fn at_work(&self) -> bool {
        self.turn_open() || self.conversation.entries().iter().any(|e| matches!(&e.kind, EntryKind::Delegate(c) if c.is_active()))
    }

    /// L'agente è acceso, e tiene lui la sua sessione.
    pub(super) fn running(&self) -> bool {
        self.session.is_some()
    }

    /// Spegne l'agente se non serve da [`IDLE`]: riparte da solo, e riprende la sessione, al
    /// prossimo messaggio. `true` se l'ha spento.
    fn rest(&mut self, now: Instant) -> bool {
        let changes = self.conversation.changes();
        let since = match self.quiet {
            Some((seen, at)) if seen == changes => at,
            _ => now,
        };
        self.quiet = Some((changes, since));
        let Some(session) = &self.session else { return false };
        // Chi sta scrivendo sta per averne bisogno.
        let wanted = self.view.composer.has_content();
        if wanted || now.duration_since(since) < IDLE || !can_rest(&self.conversation) || session.holds() || session.customized() {
            return false;
        }
        self.close_session();
        true
    }

    /// Spegne l'agente in un thread a parte; [`Self::closing`] dice se ha finito.
    fn close_session(&mut self) {
        let Some(session) = self.session.take() else { return };
        // Una sessione senza messaggi finisce con il suo agente.
        if session.unused() {
            self.conversation.forget_session();
        }
        self.resting = Some(session.finish_later());
    }

    /// Le variabili sono cambiate da quando l'agente è partito: lo spegne, così riparte con quelle
    /// nuove riprendendo la sessione. Resta acceso se tiene comandi che si perderebbero.
    fn retire_stale_env(&mut self, fp: u64) {
        if self.env_fp != fp && self.session.as_ref().is_some_and(|s| !s.holds()) {
            self.close_session();
        }
    }

    /// L'agente di prima si sta ancora chiudendo, o ciò che ne aspettava la fine non è ancora
    /// ripartito: per adesso non se ne può avviare un altro.
    pub(super) fn closing(&mut self) -> bool {
        if self.after.is_empty() && self.resting.as_ref().is_some_and(|c| c.outcome().is_some()) {
            self.resting = None;
        }
        self.resting.is_some()
    }

    /// Il pane sta per diventare un terminale.
    pub(super) fn leaving(&self) -> bool {
        self.after.terminal.is_some()
    }

    /// Chiude l'agente per continuare nel terminale con `program` (#255). Il lavoro in corso si
    /// interrompe subito. `false` se non c'è nessun agente da aspettare: il terminale può partire.
    pub(super) fn leave(&mut self, program: Program, now: u64) -> bool {
        self.cut_turn(now);
        self.close_session();
        if !self.closing() {
            return false;
        }
        self.after.terminal = Some(program);
        true
    }

    /// Tiene da parte ciò che è per l'agente nuovo finché quello di prima non ha finito. Modello,
    /// livello e modalità non servono: l'agente nuovo parte con quelli della conversazione.
    fn hold(&mut self, outcome: Outcome, now: u64) {
        self.file.append(outcome.events);
        let mut commands = outcome.commands;
        if commands.contains(&ChatCommand::Interrupt) {
            // Il messaggio non è ancora partito e nessun agente può confermare: il turno si chiude
            // qui. Con «Invia ora» ne comincia subito un altro.
            self.after.commands.retain(|c| !is_send(c));
            let ended = self.conversation.apply(ChatEvent::TurnEnded { end: TurnEnd::Interrupted }, now);
            self.file.append(ended.events);
            commands = ended.commands;
        }
        self.after.commands.extend(commands.into_iter().filter(is_send));
    }

    /// Chiusura finita: ciò che l'aspettava, e se il processo è finito davvero.
    fn take_rested(&mut self) -> Option<(After, bool)> {
        let ended = self.resting.as_ref()?.outcome()?;
        self.resting = None;
        Some((std::mem::take(&mut self.after), ended))
    }

    /// Comando fuori turno per il motore acceso, o per quello che sta per partire. `false` se non
    /// c'è.
    pub(super) fn aside(&mut self, text: String) -> bool {
        let command = ChatCommand::Aside { text };
        if let Some(session) = &self.session {
            session.command(command);
            return true;
        }
        let waits = self.closing();
        if waits {
            self.after.commands.push(command);
        }
        waits
    }

    /// Avvia l'agente senza mandare niente, perché dichiari i suoi elenchi. Se non parte l'errore
    /// non si mostra: lo dirà il primo messaggio. `false` se la conversazione è di un'altra
    /// finestra.
    fn warm(&mut self, open: impl FnOnce(&Conversation) -> Result<ChatSession, ChatError>) -> bool {
        if self.session.is_none() {
            if matches!(self.file.hold_open(), Err(Unsaved::Taken)) {
                return false;
            }
            self.session = open(&self.conversation).ok();
        }
        true
    }

    /// Unico punto da cui passa ciò che succede nella conversazione: `outcome.events` si salvano,
    /// `outcome.commands` vanno al motore, che `open` avvia se serve. Se non parte, l'errore resta
    /// nel registro e il turno si chiude. Gli eventi restano da scrivere con [`Self::save_due`].
    fn run(&mut self, outcome: Outcome, now: u64, open: impl Fn(&Conversation) -> Result<ChatSession, ChatError>) {
        self.file.append(outcome.events);
        let mut commands = outcome.commands;
        while self.session.is_none() && commands.iter().any(is_send) {
            // Prima il file: se la conversazione va avanti altrove l'agente non deve ripartire qui.
            let taken = !self.save();
            let opened = if taken {
                Err(ChatError::new(ErrorKind::Other, TAKEN))
            } else {
                open(&self.conversation)
            };
            match opened {
                Ok(s) => self.session = Some(s),
                Err(error) => {
                    self.file.append(self.conversation.apply(ChatEvent::Error { error }, now).events);
                    // Può far partire il messaggio in coda: si riprova con quello, che esce dalla
                    // coda, quindi il giro finisce.
                    let ended = self.conversation.apply(ChatEvent::TurnEnded { end: TurnEnd::Failed }, now);
                    self.file.append(ended.events);
                    commands = ended.commands;
                }
            }
        }
        if let Some(s) = &self.session {
            commands.into_iter().for_each(|c| s.command(c));
        }
    }

    /// [`Self::run`] e la scrittura di ciò che è successo.
    #[cfg(test)]
    fn settle(&mut self, outcome: Outcome, now: u64, open: impl Fn(&Conversation) -> Result<ChatSession, ChatError>) {
        self.run(outcome, now, open);
        self.save_due();
    }

    /// Scrive i messaggi in attesa, se non sono solo pezzi di testo: quelli arrivano a decine al
    /// secondo e li scrive il timer delle bozze.
    fn save_due(&mut self) {
        if !self.file.only_pieces() {
            self.save();
        }
    }

    /// Scrive i messaggi in attesa. `false` se la conversazione è di un'altra finestra; un errore
    /// del disco invece non la ferma, e si riprova alla scrittura dopo.
    pub(super) fn save(&mut self) -> bool {
        match self.file.flush() {
            Ok(()) => true,
            Err(Unsaved::Taken) => false,
            Err(Unsaved::Io(e)) => {
                self.unsaved = Some(e.to_string());
                true
            }
        }
    }

    /// Errore di scrittura da mostrare, una volta sola.
    pub(super) fn take_unsaved(&mut self) -> Option<String> {
        self.unsaved.take()
    }
}

/// Stato di un pane dall'attività della conversazione.
pub(super) fn state_of(a: Activity) -> Option<&'static str> {
    match a {
        Activity::New => None,
        Activity::Working => Some("working"),
        Activity::Waiting => Some("blocked"),
        Activity::Done => Some("done"),
        Activity::Interrupted => Some("idle"),
        Activity::Failed => Some("error"),
    }
}

/// Riga di comando con cui avviare l'agente.
/// Ogni quanto si guarda se un agente è a riposo, e dopo quanto lo si spegne: è lui che occupa la
/// memoria (centinaia di MB), non la conversazione.
pub(super) const IDLE_TIMER: usize = 0x4346;
const IDLE_CHECK_MS: u32 = 30_000;
pub(super) const IDLE: Duration = Duration::from_secs(5 * 60);

/// Niente in corso né in attesa, e la sessione si può riprendere (o non è ancora cominciata).
pub(super) fn can_rest(conv: &Conversation) -> bool {
    let running = |e: &crate::entity::chat::Entry| match &e.kind {
        EntryKind::Step(s) => s.status == StepStatus::Running,
        EntryKind::Delegate(c) => c.is_active(),
        _ => false,
    };
    conv.turn_started().is_none()
        && conv.pending().is_empty()
        && (conv.entries().is_empty() || (conv.options().resume && conv.session().is_some()))
        && !conv.entries().iter().any(running)
}

pub(super) fn command_of(engine: Engine, config: &Config) -> String {
    match engine {
        Engine::Claude => config.claude_command.trim(),
        Engine::Codex => config.codex_command.trim(),
        Engine::Copilot => config.copilot_command.trim(),
        Engine::Opencode => config.opencode_command.trim(),
        Engine::Antigravity => config.antigravity_command.trim(),
    }
    .to_string()
}

/// Con che cosa avviare l'agente. La fiducia si legge qui, a ogni avvio, dal file delle risposte
/// `trust_file`: senza un «sì» per la cartella `cwd`, `agent_chat::open` non avvia nulla.
fn start_options(
    engine: Engine,
    conv: &Conversation,
    config: &Config,
    cwd: &str,
    trust_file: Option<&Path>,
    mcp: Option<SessionMcp>,
) -> StartOptions {
    StartOptions {
        trusted: trust::is_trusted(trust_file, Path::new(cwd)),
        command: command_of(engine, config),
        cwd: PathBuf::from(cwd),
        resume: conv.session().map(str::to_string),
        model: conv.model().map(str::to_string),
        effort: options::start_effort(conv),
        mode: conv.mode(),
        mcp,
        isolated: false,
        env: config.agent_env.resolve(Target::of_engine(engine), &agent_env::process_env),
    }
}

/// Millisecondi Unix, il tempo degli eventi.
pub(super) fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

/// Corpo del pane in cui sta la conversazione (dentro la cornice, come il testo di un terminale).
fn body(pane: Rect) -> Rect {
    let b = header::body_rect(pane);
    Rect::new(b.x + 2.0, b.y + 1.0, (b.w - 4.0).max(0.0), (b.h - 2.0).max(0.0))
}

/// Un turno chiuso come interrotto ferma anche le deleghe in corso, tranne quando
/// l'interruzione è quella chiesta da «Invia ora» (il messaggio in coda deve partire).
pub(super) fn stops_delegates(event: &ChatEvent, sending_now: bool) -> bool {
    matches!(event, ChatEvent::TurnEnded { end: TurnEnd::Interrupted }) && !sending_now
}

impl App {
    /// `Ctrl+B g`, menu `▾` e launcher: conversazione nuova nella cartella del workspace, con
    /// l'agente dell'ultima chat del workspace se ha ancora un motore.
    pub(super) fn new_chat(&mut self) {
        let engine = super::new_chat_glue::start_engine(self.tabs[self.active].settings.last_chat.as_ref());
        self.new_shell(Program::Chat(engine));
    }

    /// Conversazione del pane con il focus.
    pub(super) fn focused_chat(&self) -> Option<&ChatPane> {
        self.focused()?.chat()
    }

    pub(super) fn chat_mut(&mut self, id: PaneId) -> Option<&mut ChatPane> {
        self.panes.get_mut(&id)?.chat_mut()
    }

    /// Eventi dei motori (`Wake::Chat`), un giro breve alla volta: tastiera e mouse non aspettano.
    pub(super) fn chat_wake(&mut self) {
        // Fra un giro e l'altro riprende il timer, non i risvegli arrivati intanto.
        if !self.chat_paused {
            self.chat_drain(Some(DRAIN_BUDGET));
        }
    }

    /// Fine della pausa fra due giri ([`DRAIN_TIMER`]).
    pub(super) fn chat_drain_tick(&mut self) {
        self.win.kill_timer(DRAIN_TIMER);
        self.chat_paused = false;
        self.chat_drain(Some(DRAIN_BUDGET));
    }

    /// Applica tutti gli eventi arrivati: per chi sta per chiudere un agente.
    pub(super) fn drain_chats(&mut self) {
        self.chat_drain(None);
    }

    /// Applica gli eventi arrivati, al più per `limit`; gli altri tornano in coda per il timer.
    fn chat_drain(&mut self, limit: Option<Duration>) {
        let (start, now) = (Instant::now(), now_ms());
        let mut touched: Vec<PaneId> = Vec::new();
        let mut touched_commands: Vec<PaneId> = Vec::new();
        let mut events = self.chat_inbox.drain().into_iter();
        while limit.is_none_or(|l| start.elapsed() < l)
            && let Some((key, event)) = events.next()
        {
            let id = PaneId(key);
            // Pane chiuso nel frattempo: non interessa più a nessuno.
            let Some(chat) = self.chat_mut(id) else { continue };
            if matches!(event, ChatEvent::Exited { .. }) {
                // È quello che si sta chiudendo, uscito da solo un attimo prima: il messaggio che
                // aspetta la sua fine è per il prossimo.
                if chat.resting.is_some() {
                    continue;
                }
                // Al prossimo messaggio il processo riparte e riprende la sessione.
                chat.session = None;
            }
            let declared = matches!(event, ChatEvent::Options { .. });
            let commands = matches!(event, ChatEvent::Commands { .. });
            // Prima di applicarlo: `apply` consuma `send_next` quando «Invia ora» fa partire il
            // messaggio in coda.
            let stop_delegates = stops_delegates(&event, chat.conversation.sending_now());
            // I limiti valgono da quando sono detti; un altro consumo non rende attuali i suoi.
            let usage_at = match &event {
                ChatEvent::Usage { usage } => Some(if usage.limits.is_empty() { 0 } else { now }),
                _ => None,
            };
            let outcome = chat.conversation.apply(event, now);
            if let (Some(at), Some(chat)) = (usage_at, self.panes.get(&id).and_then(PaneState::chat)) {
                self.chat_usage.learn(chat.engine, &chat.conversation, at);
            }
            // I comandi appena arrivati aprono anche un menu che non c'era.
            if commands && !touched_commands.contains(&id) {
                touched_commands.push(id);
            }
            // Sul disco si va una volta sola, a fine giro.
            self.chat_settle(id, outcome, false);
            if stop_delegates {
                self.delegate_interrupt_pane(id);
            }
            if declared {
                self.chat_options_declared(id);
            }
            if !touched.contains(&id) {
                touched.push(id);
            }
        }
        let rest: Vec<(u32, ChatEvent)> = events.collect();
        let more = !rest.is_empty();
        if more {
            self.chat_inbox.put_back(rest);
            self.chat_paused = true;
            self.win.set_timer(DRAIN_TIMER, DRAIN_PAUSE_MS);
        }
        for id in touched {
            self.chat_save_due(id);
            // Comandi e capacità arrivati mentre il menu è aperto.
            if touched_commands.contains(&id) || self.chat_mut(id).is_some_and(|c| c.view.menu.popup.is_some()) {
                self.chat_menu_sync(id);
            }
            self.chat_changed(id);
        }
        // Prima tutti gli eventi dell'agente che si è chiuso: non sono di quello che parte adesso.
        if !more {
            self.chat_rested();
        }
        self.chat_models_arrived();
        self.chat_watch_idle();
        // Un file toccato dal delegante può essere in comune con il delegato (#263).
        self.delegate_sync();
        self.subagents_follow();
    }

    /// Gli agenti che si stavano chiudendo hanno finito: riparte ciò che li aspettava. Un pane chiuso
    /// nel frattempo non è più qui.
    fn chat_rested(&mut self) {
        let ready: Vec<(PaneId, After, bool)> = self
            .panes
            .iter_mut()
            .filter_map(|(id, p)| {
                let (after, ended) = p.chat_mut()?.take_rested()?;
                (!after.is_empty()).then_some((*id, after, ended))
            })
            .collect();
        for (id, after, ended) in ready {
            if let Some(program) = after.terminal {
                self.chat_terminal_ready(id, program, ended);
                continue;
            }
            if after.commands.iter().any(is_send) {
                self.chat_settle(id, Outcome { commands: after.commands, ..Default::default() }, true);
            } else {
                self.chat_warm_rested(id, after.commands);
            }
            self.chat_changed(id);
        }
    }

    /// Avvio rimandato di [`Self::chat_warm`], con i comandi fuori turno che lo aspettavano.
    fn chat_warm_rested(&mut self, id: PaneId, asides: Vec<ChatCommand>) {
        let ours = self.chat_warm(id);
        let Some(chat) = self.chat_mut(id) else { return };
        if let Some(session) = &chat.session {
            asides.into_iter().for_each(|c| session.command(c));
        } else {
            // Ciò che non è partito torna nel campo, se intanto non ci si è scritto altro.
            let text = asides.into_iter().find_map(|c| if let ChatCommand::Aside { text } = c { Some(text) } else { None });
            if let Some(text) = text {
                if !chat.view.composer.has_content() {
                    chat.view.composer.insert(&text);
                }
                if ours {
                    self.status_msg = tr("L'agente non è partito").to_string();
                }
            }
        }
        // Il menu `/` può ora aspettare i comandi di questo agente.
        self.chat_menu_forget(id);
        self.chat_menu_sync(id);
    }

    /// Il timer del riposo gira solo se c'è un agente acceso, anche un delegato (#288).
    pub(super) fn chat_watch_idle(&mut self) {
        let on = self.panes.values().any(|p| p.chat().is_some_and(ChatPane::running)) || self.delegate.awake();
        if on != self.chat_idle_on {
            self.chat_idle_on = on;
            if on {
                self.win.set_timer(IDLE_TIMER, IDLE_CHECK_MS);
            } else {
                self.win.kill_timer(IDLE_TIMER);
            }
        }
    }

    /// Spegne gli agenti delle conversazioni a riposo.
    pub(super) fn chat_idle_tick(&mut self) {
        let now = Instant::now();
        for p in self.panes.values_mut() {
            if let Some(chat) = p.chat_mut() {
                chat.rest(now);
            }
        }
        self.delegate.rest(now);
        self.chat_watch_idle();
    }

    /// I pane dei subagenti seguono la conversazione che li ha avviati.
    fn subagents_follow(&mut self) {
        let fresh: Vec<(PaneId, Conversation)> = self
            .panes
            .iter()
            .filter_map(|(id, p)| {
                let chat = p.chat()?;
                let (parent, step) = chat.subagent_link()?;
                let parent = self.panes.get(&parent)?.chat()?;
                Some((*id, parent.conversation.task_conversation(step, parent.engine.name(), Some(chat.conversation.changes()))?))
            })
            .collect();
        for (id, conversation) in fresh {
            let state = state_of(conversation.activity()).map(str::to_string);
            let Some(p) = self.panes.get_mut(&id) else { continue };
            p.state = state;
            if let Some(chat) = p.chat_mut() {
                chat.conversation = conversation;
            }
            self.invalidate();
        }
    }

    /// «Apri in un pane» dalla scheda di un subagente: lo segue accanto, o va al pane già aperto.
    pub(super) fn subagent_open_pane(&mut self, parent: PaneId, step: &str) {
        // Dal pane di un subagente: quelli avviati da lui stanno nella stessa conversazione.
        let parent = self.panes.get(&parent).and_then(PaneState::chat).and_then(ChatPane::subagent_link).map_or(parent, |(p, _)| p);
        let open = |p: &PaneState| p.chat().and_then(ChatPane::subagent_link) == Some((parent, step));
        if let Some(id) = self.panes.iter().find(|(_, p)| open(p)).map(|(id, _)| *id) {
            self.reveal(id);
            return;
        }
        let Some(p) = self.panes.get(&parent) else { return };
        let Some(chat) = p.chat() else { return };
        let (engine, cwd) = (chat.engine, p.cwd.clone());
        let Some(conversation) = chat.conversation.task_conversation(step, engine.name(), None) else { return };
        let state = state_of(conversation.activity()).map(str::to_string);
        let chat = ChatPane::open_subagent(engine, conversation, parent, step.to_string());
        let mut pane = PaneState::new(PaneBody::Chat(Box::new(chat)), Program::Chat(engine), cwd, None);
        pane.state = state;
        let id = self.alloc_id();
        self.panes.insert(id, pane);
        let axis = self.split_axis(parent);
        self.place_new_pane(parent, axis, id);
        self.set_focus(id);
        self.relayout();
        self.save();
        self.invalidate();
    }

    /// Manda al motore i comandi di `outcome`, avviandolo se serve; se quello di prima si sta ancora
    /// chiudendo aspettano la sua fine. Senza `save` la scrittura tocca a chi chiama
    /// ([`Self::chat_save_due`]).
    fn chat_settle(&mut self, id: PaneId, mut outcome: Outcome, save: bool) {
        let sends = outcome.commands.iter().any(is_send);
        // L'impronta costa e serve solo a chi manda qualcosa.
        let env = self.panes.get(&id).and_then(PaneState::chat).filter(|_| sends).map(|c| {
            let t = Target::of_engine(c.engine);
            (t, self.config.agent_env.fingerprint(t, &agent_env::process_env))
        });
        if let Some((_, fp)) = env
            && let Some(chat) = self.chat_mut(id)
        {
            chat.retire_stale_env(fp);
        }
        if let Some(chat) = self.chat_mut(id).filter(|c| c.session.is_none())
            && chat.closing()
        {
            // Alla fine si ripassa di qui: variabili, contesto e sessione aperta altrove si guardano
            // allora.
            chat.hold(outcome, now_ms());
            if save {
                self.chat_save_due(id);
            }
            return;
        }
        // Il modello riceve l'elenco delle variabili col primo messaggio della conversazione e
        // quando cambiano. Un comando con la barra resta com'è: lo riceverà il messaggio dopo.
        let mut told = None;
        if let Some((target, fp)) = env && let Some(chat) = self.panes.get_mut(&id).and_then(PaneState::chat_mut) {
            let first = chat.conversation.entries().iter().filter(|e| matches!(e.kind, EntryKind::User(_))).count() <= 1;
            if first || chat.env_told != fp {
                let message = outcome.commands.iter_mut().find_map(|c| match c {
                    ChatCommand::Send { message } if !message.text.trim_start().starts_with('/') => Some(message),
                    _ => None,
                });
                if let Some(message) = message {
                    message.context = self.config.agent_env.context_for(target, &agent_env::process_env);
                    told = Some(fp);
                }
            }
        }
        let starts = sends && self.panes.get(&id).and_then(PaneState::chat).is_some_and(|c| c.session.is_none());
        let mcp = if starts { self.delegate_session_mcp(id) } else { None };
        let elsewhere = if sends { self.chat_elsewhere(id) } else { None };
        let (config, job, inbox) = (&self.config, self.job.as_ref(), &self.chat_inbox);
        let Some(p) = self.panes.get_mut(&id) else { return };
        let cwd = p.cwd.clone();
        let Some(chat) = p.chat_mut() else { return };
        let engine = chat.engine;
        let fresh = chat.session.is_none();
        chat.run(outcome, now_ms(), |conv| match &elsewhere {
            Some(e) => Err(e.clone()),
            None => {
                let options = start_options(engine, conv, config, &cwd, trust::path().as_deref(), mcp.clone());
                agent_chat::open(id.0, engine, &options, job, inbox.clone())
            }
        });
        if chat.session.is_some() {
            if fresh && let Some((_, fp)) = env {
                chat.env_fp = fp;
            }
            if let Some(fp) = told {
                chat.env_told = fp;
            }
        }
        if save {
            self.chat_save_due(id);
        }
    }

    /// Scrive ciò che è successo nella conversazione e dice se non ci riesce.
    fn chat_save_due(&mut self, id: PaneId) {
        let Some(chat) = self.chat_mut(id) else { return };
        chat.save_due();
        if let Some(e) = chat.take_unsaved() {
            self.status_msg = fill("messaggi della conversazione non salvati: {}", &[&e]);
        }
    }

    /// Avvia l'agente del pane `id` senza mandare niente, per conoscere modelli, comandi e capacità
    /// (#248, #249). Solo per un gesto dell'utente, mai all'apertura del pane. `false`, con il
    /// motivo nella barra di stato, se la sessione è già aperta altrove. Se quello di prima si sta
    /// ancora chiudendo parte appena ha finito.
    pub(super) fn chat_warm(&mut self, id: PaneId) -> bool {
        if self.panes.get(&id).and_then(PaneState::chat).is_some_and(ChatPane::is_delegate) {
            return false;
        }
        if self.chat_mut(id).is_some_and(ChatPane::closing) {
            if !self.chat_may_send(id) {
                return false;
            }
            if let Some(chat) = self.chat_mut(id) {
                chat.after.warm = true;
            }
            return true;
        }
        if let Some(e) = self.chat_elsewhere(id) {
            self.status_msg = e.message;
            return false;
        }
        // Senza fiducia non si avvia e non si resta ad aspettare: si fa la domanda (#253).
        if !self.chat_may_send(id) {
            return false;
        }
        let mcp = self.delegate_session_mcp(id);
        let (config, job, inbox) = (&self.config, self.job.as_ref(), &self.chat_inbox);
        let Some(p) = self.panes.get_mut(&id) else { return true };
        let cwd = p.cwd.clone();
        let Some(chat) = p.chat_mut() else { return true };
        let engine = chat.engine;
        let fresh = chat.session.is_none();
        let ours = chat.warm(|conv| {
            let options = start_options(engine, conv, config, &cwd, trust::path().as_deref(), mcp.clone());
            agent_chat::open(id.0, engine, &options, job, inbox.clone())
        });
        if fresh && chat.session.is_some() {
            chat.env_fp = config.agent_env.fingerprint(Target::of_engine(engine), &agent_env::process_env);
        }
        if !ours {
            self.status_msg = tr(TAKEN).to_string();
        }
        ours
    }

    /// Azione dell'utente sulla conversazione del pane `id` (messaggio, interruzione, risposta a
    /// una richiesta, modello…): la applica, la manda al motore e aggiorna ciò che si vede.
    pub(super) fn chat_act(&mut self, id: PaneId, act: impl FnOnce(&mut Conversation, u64) -> Outcome) {
        if self.is_delegate_pane(id) || self.chat_wait(id) {
            return;
        }
        let Some(chat) = self.chat_mut(id) else { return };
        let outcome = act(&mut chat.conversation, now_ms());
        self.chat_settle(id, outcome, true);
        self.chat_changed(id);
    }

    /// Manda un messaggio (in coda se l'agente lavora) e riporta il registro in fondo.
    pub(super) fn chat_send(&mut self, id: PaneId, message: UserMessage) {
        if self.delegate_pane_link(id).is_some() {
            self.delegate_send_from_pane(id, &message.text);
            return;
        }
        self.chat_act(id, |c, now| c.send(message, now));
        if let Some(chat) = self.chat_mut(id) {
            chat.view.log.scroll_to_end();
        }
    }

    /// Ferma il turno in corso. `false` se l'agente non sta lavorando.
    pub(super) fn chat_interrupt(&mut self, id: PaneId) -> bool {
        if self.delegate_pane_link(id).is_some() {
            return self.delegate_stop_from_pane(id);
        }
        if self.panes.get(&id).and_then(PaneState::chat).is_none_or(|c| c.conversation.turn_started().is_none()) {
            return false;
        }
        self.delegate_interrupt_pane(id);
        self.chat_act(id, |c, _| c.interrupt());
        true
    }

    /// Un pane che mostra la conversazione di un delegato: (delegante, id della delega).
    pub(super) fn delegate_pane_link(&self, id: PaneId) -> Option<(PaneId, String)> {
        self.panes.get(&id)?.chat()?.delegate_link().map(|(p, r)| (p, r.to_string()))
    }

    pub(super) fn is_delegate_pane(&self, id: PaneId) -> bool {
        self.panes.get(&id).and_then(PaneState::chat).is_some_and(ChatPane::is_delegate)
    }

    /// La conversazione è cambiata: stato (con suoni e lampeggio della taskbar), titolo, barra
    /// consumo e ridisegno.
    pub(super) fn chat_changed(&mut self, id: PaneId) {
        if self.is_delegate_pane(id) {
            self.invalidate();
            return;
        }
        let Some(state) = self.panes.get(&id).and_then(PaneState::chat).map(ChatPane::state) else { return };
        self.set_state(id, state.map(str::to_string));
        self.chat_draft_later();
        self.chat_monk_cost_refresh(id);
        if self.tabs[self.active].layout.focus == id {
            self.update_title();
            self.chat_usage_changed();
        }
        self.invalidate();
    }

    // ---------- disposizione e scorrimento ----------

    /// Dispone le conversazioni a vista, prima del disegno.
    pub(super) fn layout_chats(&mut self) {
        let covered = self.keys_elsewhere();
        let shown = self.shown().rects(self.pane_area(), GAP);
        let shown_ids: Vec<PaneId> = shown.iter().map(|(id, _)| *id).collect();
        self.chat_cards_hidden(&shown_ids);
        self.chat_spell_sync(&shown_ids);
        self.chat_clean_sync();
        self.chat_prose_sync();
        let focus = self.tabs[self.active].layout.focus;
        self.chat_sync_clock();
        let (dark, text) = (self.chat_theme.is_dark(), Some(self.config.chat_font_size).filter(|p| *p > 0.0));
        for (id, rect) in shown {
            self.chat_sync_start(id);
            let composing = self.ime.as_ref().map(|c| Composing { text: &c.text, caret: c.caret });
            let Some(p) = self.panes.get_mut(&id) else { continue };
            let cwd = p.cwd.clone();
            if let Some(chat) = p.chat_mut() {
                chat.view.covered = covered;
                chat.view.log.scene = Scene { base: PathBuf::from(&cwd), dark, text };
                chat.view.layout(&self.renderer, body(rect), &chat.conversation, composing.filter(|_| id == focus));
                if !chat.is_delegate() {
                    chat.view.layout_options(&self.renderer, &chat.conversation, chat.engine, &self.chat_catalog);
                }
            }
        }
        self.chat_search_sync();
    }

    /// Finestra dei candidati dell'IME sotto il cursore del campo.
    pub(super) fn chat_update_ime_pos(&self, id: PaneId) {
        let Some(view) = self.panes.get(&id).and_then(PaneState::chat).map(|c| &c.view) else { return };
        let Some(c) = view.composer.caret() else { return };
        let s = self.renderer.dpi / 96.0;
        self.win.set_ime_candidate_pos((c.x * s) as i32, ((c.y + c.h) * s) as i32);
    }

    /// Rotella su un pane: `true` se è una conversazione (scorre il registro, di
    /// lato con `Shift`).
    pub(super) fn chat_wheel(&mut self, id: PaneId, delta: i32, x: f32, y: f32) -> bool {
        let shift = self.mods.shift;
        let Some(chat) = self.chat_mut(id) else { return false };
        if shift {
            self.chat_log_side_wheel(delta, x, y);
            return true;
        }
        if chat.view.log.scroll_by(-(delta as f32) / 120.0 * WHEEL_STEP) {
            self.invalidate();
        }
        true
    }

    /// `Shift+PgSu`/`Shift+PgGiù` sul pane con il focus: `true` se è una conversazione.
    pub(super) fn chat_scroll_page(&mut self, up: bool) -> bool {
        let id = self.tabs[self.active].layout.focus;
        let Some(chat) = self.chat_mut(id) else { return false };
        if chat.view.log.scroll_page(up) {
            self.invalidate();
        }
        true
    }

    // ---------- barra consumo ----------

    /// La barra consumo è di una conversazione: c'è anche prima della prima risposta, a zero.
    pub(super) fn chat_has_usage(&self) -> bool {
        self.config.usage_bar && self.focused_chat().is_some()
    }

    /// Barra consumo della conversazione con il focus.
    pub(super) fn chat_usage_bar(&self) -> Option<UsageBar> {
        if !self.chat_has_usage() {
            return None;
        }
        let chat = self.focused_chat()?;
        Some(UsageBar::new(self.usage_slot(), chat.engine, &chat.conversation, &self.chat_usage, self.chat_catalog.get(&chat.engine), now_ms()))
    }

    /// La striscia compare o sparisce: gli altri terminali della pagina cambiano altezza.
    fn chat_usage_changed(&mut self) {
        let shown = self.chat_has_usage();
        if shown != self.chat_usage_shown {
            self.chat_usage_shown = shown;
            self.relayout();
        }
    }

    /// Da chiamare a ogni frame: il focus può essere passato da o a una conversazione.
    pub(super) fn sync_chat_usage(&mut self) {
        self.chat_usage_changed();
    }

    /// Titolo e testo della conferma di chiusura del pane `id`.
    pub(super) fn close_texts(&self, id: PaneId) -> (&'static str, &'static str) {
        if self.panes.get(&id).is_some_and(|p| p.chat().is_some()) {
            (tr("Chiudere la conversazione?"), "{}\n\nChiudere la conversazione comunque?")
        } else {
            (tr("Chiudere il terminale?"), "{}\n\nChiudere il terminale comunque?")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::chat::{EntryKind, ErrorKind, PermissionMode, QuestionRequest};
    use crate::entity::style::state_label;

    fn chat() -> ChatPane {
        ChatPane::new(Engine::Claude)
    }

    fn event(c: &mut ChatPane, e: ChatEvent) {
        c.conversation.apply(e, 1);
    }

    #[test]
    fn stato_del_pane_dagli_eventi() {
        let mut c = chat();
        assert_eq!(c.state(), None, "conversazione nuova: nessuno stato");
        c.conversation.send(UserMessage::text("ciao"), 1);
        assert_eq!((c.state(), state_label(c.state())), (Some("working"), Some("al lavoro")));
        event(&mut c, ChatEvent::Question { request: QuestionRequest { id: "q".into(), ..Default::default() } });
        assert_eq!((c.state(), state_label(c.state())), (Some("blocked"), Some("in attesa")));
        event(&mut c, ChatEvent::Answered { id: "q".into(), reply: None, rule: None, auto: false });
        event(&mut c, ChatEvent::TurnEnded { end: TurnEnd::Completed });
        assert_eq!((c.state(), state_label(c.state())), (Some("done"), Some("finito")));
        event(&mut c, ChatEvent::TurnStarted);
        event(&mut c, ChatEvent::TurnEnded { end: TurnEnd::Failed });
        assert_eq!((c.state(), state_label(c.state())), (Some("error"), Some("errore")));
        assert_eq!(state_label(state_of(Activity::Interrupted)), None);
    }

    #[test]
    fn nome_dal_titolo_o_dall_agente() {
        let mut c = chat();
        assert_eq!(c.name(None), "Claude Code");
        c.conversation.send(UserMessage::text("Sistema il carrello\ne i test"), 1);
        assert_eq!(c.name(None), "Sistema il carrello");
        event(&mut c, ChatEvent::Session { id: None, title: Some("Carrello".into()), version: None });
        assert_eq!(c.name(None), "Carrello");
        assert_eq!(c.name(Some("mio")), "mio");
    }

    /// L'agente si spegne solo se non c'è niente in corso e la sessione si può riprendere.
    #[test]
    fn a_riposo_solo_se_non_si_perde_niente() {
        let mut c = chat();
        assert!(can_rest(&c.conversation), "acceso solo per gli elenchi");
        c.conversation.send(UserMessage::text("ciao"), 1);
        assert!(!can_rest(&c.conversation), "sta lavorando");
        event(&mut c, ChatEvent::TurnEnded { end: TurnEnd::Completed });
        assert!(!can_rest(&c.conversation), "non si sa se riprende");
        event(&mut c, ChatEvent::Session { id: Some("s1".into()), title: None, version: None });
        event(&mut c, ChatEvent::Options { options: crate::entity::chat::AgentOptions { resume: true, ..Default::default() } });
        assert!(can_rest(&c.conversation));
        event(&mut c, ChatEvent::Step { step: crate::entity::chat::Step { id: "t".into(), ..Default::default() } });
        assert!(!can_rest(&c.conversation), "un passo in secondo piano è ancora in corso");
        assert!(!c.rest(Instant::now()), "senza agente non c'è niente da spegnere");
    }

    /// L'agente non parte: l'errore si legge nel registro, il turno si chiude e si può riscrivere.
    #[test]
    fn avvio_non_riuscito() {
        let mut c = chat();
        let out = c.conversation.send(UserMessage::text("ciao"), 1);
        c.settle(out, 2, |_| Err(ChatError::new(ErrorKind::NotInstalled, "manca")));
        assert_eq!(c.state(), Some("error"));
        assert!(c.conversation.entries().iter().any(|e| matches!(&e.kind, EntryKind::Error(e) if e.message == "manca")));
        assert_eq!(c.conversation.turn_started(), None);
    }

    /// Anche gli eventi nati qui, e non dal motore, tornano alla riapertura.
    #[test]
    fn l_avvio_non_riuscito_si_salva() {
        let dir = std::env::temp_dir().join(format!("spritzer-chat-settle-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut c = ChatPane::open(Engine::Claude, ChatFile::create(Some(dir.clone()), Engine::Claude), Vec::new());
        let out = c.conversation.send(UserMessage::text("ciao"), 1);
        c.settle(out, 2, |_| Err(ChatError::new(ErrorKind::NotInstalled, "manca")));
        let id = c.file.id().unwrap().to_string();
        // Un'altra finestra con la stessa conversazione la legge ma non avvia l'agente.
        let (file, events) = ChatFile::open(Some(dir.clone()), &id, Engine::Claude);
        let mut other = ChatPane::open(Engine::Claude, file, events);
        assert_eq!((other.state(), other.conversation.entries()), (Some("error"), c.conversation.entries()));
        let out = other.conversation.send(UserMessage::text("due"), 3);
        assert!(!other.warm(|_| panic!("aperta altrove")));
        other.settle(out, 4, |_| panic!("aperta altrove"));
        assert_eq!(other.state(), Some("error"));
        drop((c, other));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Riaprire non avvia nulla; un gesto che vuole gli elenchi avvia una volta sola, senza errori
    /// nel registro.
    #[test]
    fn a_conversazione_riaperta_l_agente_resta_spento() {
        let mut c = chat();
        let events = c.conversation.send(UserMessage::text("ciao"), 1).events;
        let mut back = ChatPane::open(Engine::Claude, ChatFile::default(), events);
        assert!(!back.running() && !back.turn_open());
        let before = back.conversation.entries().len();
        assert!(back.warm(|_| Err(ChatError::new(ErrorKind::NotInstalled, "manca"))));
        assert_eq!((back.running(), back.conversation.entries().len()), (false, before));
    }

    /// Senza messaggi da mandare il processo non parte.
    #[test]
    fn il_processo_parte_solo_con_un_messaggio() {
        let mut c = chat();
        let out = c.conversation.set_mode(PermissionMode::Plan, 1);
        c.settle(out, 2, |_| panic!("non deve partire"));
        assert_eq!(c.state(), None);
    }

    #[test]
    fn opzioni_di_avvio() {
        let config = Config {
            codex_command: " codex --x ".into(),
            copilot_command: " copilot --x ".into(),
            opencode_command: " opencode -x ".into(),
            antigravity_command: " agy --sandbox ".into(),
            ..Default::default()
        };
        let mut c = Conversation::new(PermissionMode::Plan);
        let o = start_options(Engine::Codex, &c, &config, "C:\\p", None, None);
        assert!(!o.trusted, "senza risposta non c'è fiducia");
        assert_eq!((o.command.as_str(), o.cwd, o.resume, o.mode), ("codex --x", PathBuf::from("C:\\p"), None, PermissionMode::Plan));
        assert_eq!(o.mcp, None);
        let o = start_options(Engine::Opencode, &c, &config, "C:\\p", None, None);
        assert_eq!((o.command.as_str(), o.mode), ("opencode -x", PermissionMode::Plan));
        let o = start_options(Engine::Copilot, &c, &config, "C:\\p", None, None);
        assert_eq!((o.command.as_str(), o.mode), ("copilot --x", PermissionMode::Plan));
        let o = start_options(Engine::Antigravity, &c, &config, "C:\\p", None, None);
        assert_eq!((o.command.as_str(), o.mode), ("agy --sandbox", PermissionMode::Plan));
        let empty = Config { antigravity_command: "   ".into(), ..Default::default() };
        assert_eq!(command_of(Engine::Antigravity, &empty), "", "vuoto: usa il comando predefinito «agy»");
        c.apply(ChatEvent::Session { id: Some("s1".into()), title: None, version: None }, 1);
        c.set_model("grande", 2);
        let o = start_options(Engine::Claude, &c, &config, "", None, None);
        assert_eq!((o.command.as_str(), o.resume.as_deref(), o.model.as_deref()), ("claude", Some("s1"), Some("grande")));
        let mcp = SessionMcp { name: "spritzer_delegate".into(), command: PathBuf::from("spritzer.exe"), ..Default::default() };
        let o = start_options(Engine::Claude, &c, &config, "C:\\p", None, Some(mcp.clone()));
        assert_eq!(o.mcp, Some(mcp), "il server MCP di delega arriva alla sola sessione della chat");
    }

    /// Avvio come in `chat_settle` e `chat_warm`: `start_options` e `agent_chat::open`. Il comando
    /// non esiste: con la fiducia l'errore è «non installato», cioè si è passato il controllo.
    fn real_open(dir: &Path, file: &Path) -> impl Fn(&Conversation) -> Result<ChatSession, ChatError> {
        let (cwd, file) = (dir.display().to_string(), file.to_path_buf());
        let config = Config { claude_command: "spritzer-agente-che-non-esiste".into(), ..Default::default() };
        let inbox = std::sync::Arc::new(agent_chat::ChatInbox::new(crate::control::input::Waker::default()));
        move |conv| {
            let options = start_options(Engine::Claude, conv, &config, &cwd, Some(&file), None);
            agent_chat::open(1, Engine::Claude, &options, None, inbox.clone())
        }
    }

    fn temp_folder(name: &str) -> (PathBuf, PathBuf) {
        let dir = std::env::temp_dir().join(format!("spritzer-chat-trust-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("trusted-folders.json");
        let _ = std::fs::remove_file(&file);
        (dir, file)
    }

    fn errors(c: &ChatPane) -> Vec<ErrorKind> {
        c.conversation.entries().iter().filter_map(|e| match &e.kind {
            EntryKind::Error(e) => Some(e.kind),
            _ => None,
        }).collect()
    }

    /// Primo messaggio, lettura degli elenchi (`/`, immagine, tendine: tutti da `warm`) e
    /// conversazione riaperta o ripresa.
    #[test]
    fn senza_fiducia_nessuna_strada_avvia_l_agente() {
        // Con l'agente finto richiesto dall'ambiente l'errore dopo la fiducia sarebbe un altro.
        let (dir, file) = temp_folder("strade");
        let open = real_open(&dir, &file);
        let mut warm = chat();
        assert!(warm.warm(&open));
        assert!(!warm.running());
        let mut new = chat();
        let out = new.conversation.send(UserMessage::text("ciao"), 1);
        new.settle(out, 2, &open);
        assert!(!new.running() && errors(&new) == [ErrorKind::Untrusted]);
        // Riaperta (o ripresa da una sessione): ha messaggi e una sessione da riprendere.
        let past = |event| Recorded { at: 1, event };
        let mut back = ChatPane::open(Engine::Claude, ChatFile::default(), vec![
            past(ChatEvent::Session { id: Some("s-1".into()), title: None, version: None }),
            past(ChatEvent::User { message: UserMessage::text("prima") }),
            past(ChatEvent::TurnEnded { end: TurnEnd::Completed }),
        ]);
        assert!(!back.running(), "aprire non avvia");
        let out = back.conversation.send(UserMessage::text("ancora"), 2);
        back.settle(out, 3, &open);
        assert!(!back.running() && errors(&back) == [ErrorKind::Untrusted]);
        // Con il «sì» si passa il controllo.
        trust::set(Some(&file), &dir, true).unwrap();
        let out = back.conversation.send(UserMessage::text("di nuovo"), 4);
        back.settle(out, 5, &open);
        assert_eq!(errors(&back).last(), Some(&ErrorKind::NotInstalled));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Ritirata la fiducia il turno si chiude, la coda resta ferma e non parte niente.
    #[test]
    fn fermare_l_agente_non_fa_partire_la_coda() {
        let mut c = chat();
        c.conversation.send(UserMessage::text("uno"), 1);
        c.conversation.send(UserMessage::text("due"), 2);
        c.shut(3);
        assert!(!c.turn_open() && !c.running());
        assert_eq!(c.conversation.queue().iter().map(|q| q.message.text.as_str()).collect::<Vec<_>>(), ["due"]);
    }

    type End = std::sync::Arc<std::sync::OnceLock<bool>>;

    /// Conversazione il cui agente si sta chiudendo; la fine la decide la prova.
    fn resting() -> (ChatPane, End) {
        let (closing, end) = Closing::by_hand();
        let mut c = chat();
        c.resting = Some(closing);
        (c, end)
    }

    fn waiting(after: &After) -> Vec<&str> {
        after.commands.iter().map(|c| match c {
            ChatCommand::Send { message } => message.text.as_str(),
            ChatCommand::Aside { text } => text.as_str(),
            c => panic!("comando inutile per l'agente nuovo: {c:?}"),
        }).collect()
    }

    /// Il messaggio mandato mentre l'agente di prima si chiude aspetta la sua fine; il secondo va in
    /// coda come con un agente al lavoro.
    #[test]
    fn il_messaggio_aspetta_la_fine_dell_agente_di_prima() {
        let (mut c, end) = resting();
        assert!(c.closing());
        let out = c.conversation.send(UserMessage::text("uno"), 1);
        c.hold(out, 1);
        let out = c.conversation.set_model("grande", 2);
        c.hold(out, 2);
        let out = c.conversation.send(UserMessage::text("due"), 3);
        c.hold(out, 3);
        assert!(c.aside("/btw e allora?".into()));
        assert_eq!((c.state(), c.conversation.queue().len()), (Some("working"), 1));
        assert!(c.take_rested().is_none(), "non ha ancora finito");
        end.set(true).unwrap();
        assert!(c.closing(), "finito, ma chi aspettava non è ancora ripartito");
        let (after, ended) = c.take_rested().unwrap();
        assert!(ended && !after.warm && after.terminal.is_none());
        assert_eq!(waiting(&after), ["uno", "/btw e allora?"]);
        assert!(!c.closing() && c.take_rested().is_none(), "si riparte una volta sola");
    }

    /// Fermato prima di partire: nessun agente può confermare, il turno si chiude da sé.
    #[test]
    fn interrompere_un_messaggio_che_aspetta() {
        let (mut c, end) = resting();
        let out = c.conversation.send(UserMessage::text("uno"), 1);
        c.hold(out, 1);
        let out = c.conversation.send(UserMessage::text("due"), 2);
        c.hold(out, 2);
        let next = c.conversation.queue()[0].message.id.clone();
        // «Invia ora»: il secondo prende il posto del primo.
        let out = c.conversation.send_queued_now(&next, 3);
        c.hold(out, 3);
        assert!(c.turn_open());
        assert_eq!(waiting(&c.after), ["due"]);
        let out = c.conversation.interrupt();
        c.hold(out, 4);
        assert!(!c.turn_open() && c.after.is_empty());
        end.set(true).unwrap();
        assert!(!c.closing());
    }

    /// Verso il terminale: il lavoro si interrompe subito, il terminale aspetta la fine dell'agente.
    #[test]
    fn il_terminale_aspetta_la_fine_dell_agente() {
        assert!(!chat().leave(Program::Claude, 1), "senza agente non c'è niente da aspettare");
        let (mut c, end) = resting();
        let out = c.conversation.send(UserMessage::text("uno"), 1);
        c.hold(out, 1);
        assert!(c.leave(Program::Claude, 2));
        assert!(c.leaving() && !c.turn_open());
        assert!(!c.choose(Engine::Codex));
        // La fiducia ritirata ferma l'agente, non il passaggio.
        c.shut(3);
        end.set(false).unwrap();
        let (after, ended) = c.take_rested().unwrap();
        assert!(!ended && after.commands.is_empty(), "l'agente non si è chiuso: lo si dice");
        assert_eq!(after.terminal, Some(Program::Claude));
        assert!(!c.leaving());
    }

    /// Senza fiducia, o con un altro agente, ciò che aspettava non parte più.
    #[test]
    fn cio_che_aspettava_si_scarta() {
        let (mut c, _end) = resting();
        let out = c.conversation.send(UserMessage::text("uno"), 1);
        c.hold(out, 1);
        c.after.warm = true;
        c.shut(2);
        assert!(!c.turn_open() && c.after.is_empty() && c.closing());

        let (mut c, _end) = resting();
        c.after.warm = true;
        assert!(c.choose(Engine::Codex));
        assert!(!c.closing() && c.after.is_empty(), "la conversazione nuova non riprende quella sessione");
    }

    /// Il delegante ha chiuso il turno lasciando deleghe in corso (#286): chiudere la chat chiede
    /// conferma lo stesso.
    #[test]
    fn una_delega_in_corso_conta_come_lavoro() {
        use crate::entity::chat::delegation::{DelegateCard, DelegateOutcome};
        let mut c = chat();
        assert!(!c.at_work());
        c.conversation.send(UserMessage::text("delega"), 1);
        let mut card = DelegateCard::new("d1", "documentatore", Engine::Copilot, "Commenta", 1);
        event(&mut c, ChatEvent::Delegate { card: card.clone() });
        event(&mut c, ChatEvent::TurnEnded { end: TurnEnd::Completed });
        assert!(!c.turn_open() && c.at_work());
        card.finish(DelegateOutcome::Finished, None, None, Vec::new(), 2);
        event(&mut c, ChatEvent::Delegate { card });
        assert!(!c.at_work());
    }

    /// «Invia ora» manda il messaggio senza fermare le deleghe: il `TurnEnded` interrotto che ne
    /// segue non è un gesto esplicito. Se dopo «Invia ora» si preme Esc, Esc vince e le ferma.
    #[test]
    fn invia_ora_distingue_l_interruzione_da_esc_per_le_deleghe() {
        let mut c = chat();
        c.conversation.send(UserMessage::text("uno"), 1);
        c.conversation.send(UserMessage::text("due"), 2);
        let id = c.conversation.queue()[0].message.id.clone();
        let out = c.conversation.send_queued_now(&id, 3);
        assert_eq!(out.commands, [ChatCommand::Interrupt]);
        assert!(c.conversation.sending_now());
        let event = ChatEvent::TurnEnded { end: TurnEnd::Interrupted };
        assert!(!stops_delegates(&event, c.conversation.sending_now()));
        let out = c.conversation.apply(event, 4);
        assert!(out.commands.iter().any(|cmd| matches!(cmd, ChatCommand::Send { message } if message.text == "due")));
        assert!(!c.conversation.sending_now(), "consumato da apply");

        // Dopo «Invia ora» Esc azzera l'attesa del messaggio: il TurnEnded interrotto ferma tutto.
        let mut c = chat();
        c.conversation.send(UserMessage::text("uno"), 1);
        c.conversation.send(UserMessage::text("due"), 2);
        let id = c.conversation.queue()[0].message.id.clone();
        c.conversation.send_queued_now(&id, 3);
        c.conversation.interrupt();
        assert!(!c.conversation.sending_now());
        let event = ChatEvent::TurnEnded { end: TurnEnd::Interrupted };
        assert!(stops_delegates(&event, c.conversation.sending_now()));
        let out = c.conversation.apply(event, 4);
        assert!(!out.commands.iter().any(|cmd| matches!(cmd, ChatCommand::Send { .. })));
        assert!(c.conversation.queue()[0].held, "il messaggio resta in coda");

        // Esc o Stop senza «Invia ora» ferma le deleghe.
        let mut c = chat();
        c.conversation.send(UserMessage::text("uno"), 1);
        c.conversation.interrupt();
        let event = ChatEvent::TurnEnded { end: TurnEnd::Interrupted };
        assert!(stops_delegates(&event, c.conversation.sending_now()));
    }

    #[test]
    fn il_pane_del_delegato_e_una_vista_senza_processo() {
        use crate::entity::chat::delegation::{DelegateCard, DelegateOutcome, card_conversation};
        let mut card = DelegateCard::new("d1", "documentatore", Engine::Copilot, "Commenta orders.ts", 1_000);
        card.finish(DelegateOutcome::Finished, Some("Fatto.".into()), None, Vec::new(), 5_000);
        let conv = card_conversation(&card, "Claude Code");
        let pane = ChatPane::open_delegate(Engine::Copilot, conv, PaneId(3), "d1".into(), "documentatore".into(), "Commenta orders.ts".into());
        assert!(pane.is_delegate());
        assert_eq!(pane.delegate_link(), Some((PaneId(3), "d1")));
        assert_eq!(pane.name(None), "documentatore");
        assert_eq!(pane.name(Some("mio")), "mio");
        assert!(pane.session.is_none() && pane.file.id().is_none(), "nessun processo né file dei messaggi");
        assert!(pane.conversation.entries().iter().any(|e| matches!(&e.kind, EntryKind::User(m) if m.from.as_deref() == Some("Claude Code"))));
    }
}
