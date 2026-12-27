//! Conversazione dentro un pane (#243): stato ([`ChatPane`]), processo dell'agente, eventi in
//! arrivo (`Wake::Chat`), stato mostrato in pane, tab e colonna Agenti, disposizione e scorrimento.
//!
//! Il modello è [`Conversation`] (`src/entity/chat`), il motore [`ChatSession`]
//! (`src/boundary/system/agent_chat`), la vista [`View`] (`src/boundary/ui/chat`). I tasti del
//! campo per scrivere sono in `chat_input_glue.rs`, mouse e tasti del registro in
//! `chat_log_glue.rs`.
//!
//! Apertura, salvataggio dei messaggi e ripresa delle sessioni sono in `chat_store_glue.rs`.
//!
//! Il processo dell'agente parte al primo messaggio, non all'apertura del pane: riaprire l'app con
//! molte conversazioni non avvia nulla. Prima lo avviano solo gesti dell'utente che hanno bisogno
//! dei suoi elenchi ([`App::chat_warm`]).

use super::panes::PaneState;
use super::{App, GAP};
use crate::boundary::system::agent_chat::{self, ChatSession, StartOptions};
use crate::boundary::system::chat_store::{ChatFile, Unsaved};
use crate::boundary::ui::chat::View;
use crate::boundary::ui::chat::composer::Composing;
use crate::boundary::ui::chat::usage::{UsageBar, has_usage};
use crate::boundary::ui::header;
use crate::control::workspace::Program;
use crate::entity::chat::options;
use crate::entity::chat::{Activity, ChatCommand, ChatError, ChatEvent, Conversation, Engine, ErrorKind, Outcome, Recorded, TurnEnd, UserMessage};
use crate::entity::config::Config;
use crate::entity::i18n::{fill, tr};
use crate::entity::layout::{PaneId, Rect};
use std::path::PathBuf;

/// Agente di una conversazione nuova, finché non lo si sceglie all'apertura (#253).
pub(super) const DEFAULT_ENGINE: Engine = Engine::Claude;
const TAKEN: &str = "Questa conversazione è aperta in un'altra finestra di Spritzer: continua lì";
/// Scorrimento per uno scatto della rotella (120 unità), in DIP.
const WHEEL_STEP: f32 = 60.0;

/// Conversazione aperta in un pane.
pub(super) struct ChatPane {
    pub(super) engine: Engine,
    pub(super) conversation: Conversation,
    /// Processo dell'agente: c'è dal primo messaggio finché non si chiude da solo. Il drop lo
    /// chiude.
    pub(super) session: Option<ChatSession>,
    pub(super) view: View,
    /// Messaggi sul disco.
    pub(super) file: ChatFile,
    /// Ultimo errore di scrittura, da mostrare.
    unsaved: Option<String>,
}

impl ChatPane {
    /// Conversazione con questi eventi, salvata in `file`: tutto è fermo finché l'utente non
    /// scrive.
    pub(super) fn open(engine: Engine, mut file: ChatFile, events: Vec<Recorded>) -> Self {
        let (conversation, added) = Conversation::restore(events);
        file.hold(added);
        Self { engine, conversation, session: None, view: View::default(), file, unsaved: None }
    }

    /// Conversazione vuota che non si salva.
    #[cfg(test)]
    pub(super) fn new(engine: Engine) -> Self {
        Self::open(engine, ChatFile::default(), Vec::new())
    }

    /// Nome del pane: quello dato dall'utente, il titolo della conversazione o l'agente.
    pub(super) fn name(&self, custom: Option<&str>) -> String {
        custom.map(str::to_string).or_else(|| self.conversation.title()).unwrap_or_else(|| self.engine.name().to_string())
    }

    /// Stato per intestazione, tab, colonna Agenti e suoni, con i nomi degli stati dei terminali.
    pub(super) fn state(&self) -> Option<&'static str> {
        state_of(self.conversation.activity())
    }

    /// Il turno è aperto: l'agente lavora o aspetta una risposta.
    pub(super) fn turn_open(&self) -> bool {
        self.conversation.turn_started().is_some()
    }

    /// L'agente è acceso, e tiene lui la sua sessione.
    pub(super) fn running(&self) -> bool {
        self.session.is_some()
    }

    /// Chiude l'agente e aspetta che sia finito (#255). `false` se è ancora vivo.
    pub(super) fn stop_agent(&mut self) -> bool {
        self.session.take().is_none_or(ChatSession::finish)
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
    /// nel registro e il turno si chiude.
    fn settle(&mut self, outcome: Outcome, now: u64, open: impl Fn(&Conversation) -> Result<ChatSession, ChatError>) {
        self.file.append(outcome.events);
        let mut commands = outcome.commands;
        while self.session.is_none() && commands.iter().any(|c| matches!(c, ChatCommand::Send { .. })) {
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
        // I pezzi di testo arrivano a decine al secondo: li scrive il timer delle bozze.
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
fn state_of(a: Activity) -> Option<&'static str> {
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
fn command_of(engine: Engine, config: &Config) -> String {
    match engine {
        Engine::Claude => config.claude_command.trim(),
        Engine::Codex => config.codex_command.trim(),
        Engine::Copilot => config.copilot_command.trim(),
        Engine::Opencode => config.opencode_command.trim(),
        Engine::Antigravity => "agy",
    }
    .to_string()
}

fn start_options(engine: Engine, conv: &Conversation, config: &Config, cwd: &str) -> StartOptions {
    StartOptions {
        // La fiducia la chiede la schermata «Nuova conversazione» (#253): fino ad allora no.
        trusted: false,
        command: command_of(engine, config),
        cwd: PathBuf::from(cwd),
        resume: conv.session().map(str::to_string),
        model: conv.model().map(str::to_string),
        effort: options::start_effort(conv),
        mode: conv.mode(),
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

impl App {
    /// `Ctrl+B g`, menu `▾` e launcher: conversazione nuova nella cartella del workspace.
    pub(super) fn new_chat(&mut self) {
        self.new_shell(Program::Chat(DEFAULT_ENGINE));
    }

    /// Conversazione del pane con il focus.
    pub(super) fn focused_chat(&self) -> Option<&ChatPane> {
        self.focused()?.chat()
    }

    pub(super) fn chat_mut(&mut self, id: PaneId) -> Option<&mut ChatPane> {
        self.panes.get_mut(&id)?.chat_mut()
    }

    /// Eventi dei motori (`Wake::Chat`).
    pub(super) fn drain_chats(&mut self) {
        let now = now_ms();
        let mut touched: Vec<PaneId> = Vec::new();
        let mut touched_commands: Vec<PaneId> = Vec::new();
        for (key, event) in self.chat_inbox.drain() {
            let id = PaneId(key);
            // Pane chiuso nel frattempo: non interessa più a nessuno.
            let Some(chat) = self.chat_mut(id) else { continue };
            if matches!(event, ChatEvent::Exited { .. }) {
                // Al prossimo messaggio il processo riparte e riprende la sessione.
                chat.session = None;
            }
            let declared = matches!(event, ChatEvent::Options { .. });
            let commands = matches!(event, ChatEvent::Commands { .. });
            let outcome = chat.conversation.apply(event, now);
            // I comandi appena arrivati aprono anche un menu che non c'era.
            if commands && !touched_commands.contains(&id) {
                touched_commands.push(id);
            }
            self.chat_settle(id, outcome);
            if declared {
                self.chat_options_declared(id);
            }
            if !touched.contains(&id) {
                touched.push(id);
            }
        }
        for id in touched {
            // Comandi e capacità arrivati mentre il menu è aperto.
            if touched_commands.contains(&id) || self.chat_mut(id).is_some_and(|c| c.view.menu.popup.is_some()) {
                self.chat_menu_sync(id);
            }
            self.chat_changed(id);
        }
    }

    /// Manda al motore i comandi di `outcome`, avviandolo se serve.
    fn chat_settle(&mut self, id: PaneId, outcome: Outcome) {
        let sends = outcome.commands.iter().any(|c| matches!(c, ChatCommand::Send { .. }));
        let elsewhere = if sends { self.chat_elsewhere(id) } else { None };
        let (config, job, inbox) = (&self.config, self.job.as_ref(), &self.chat_inbox);
        let Some(p) = self.panes.get_mut(&id) else { return };
        let cwd = p.cwd.clone();
        let Some(chat) = p.chat_mut() else { return };
        let engine = chat.engine;
        chat.settle(outcome, now_ms(), |conv| match &elsewhere {
            Some(e) => Err(e.clone()),
            None => agent_chat::open(id.0, engine, &start_options(engine, conv, config, &cwd), job, inbox.clone()),
        });
        if let Some(e) = chat.take_unsaved() {
            self.status_msg = fill("messaggi della conversazione non salvati: {}", &[&e]);
        }
    }

    /// Avvia l'agente del pane `id` senza mandare niente, per conoscere modelli, comandi e capacità
    /// (#248, #249). Solo per un gesto dell'utente, mai all'apertura del pane. `false`, con il
    /// motivo nella barra di stato, se la sessione è già aperta altrove.
    pub(super) fn chat_warm(&mut self, id: PaneId) -> bool {
        if let Some(e) = self.chat_elsewhere(id) {
            self.status_msg = e.message;
            return false;
        }
        let (config, job, inbox) = (&self.config, self.job.as_ref(), &self.chat_inbox);
        let Some(p) = self.panes.get_mut(&id) else { return true };
        let cwd = p.cwd.clone();
        let Some(chat) = p.chat_mut() else { return true };
        let engine = chat.engine;
        let ours = chat.warm(|conv| agent_chat::open(id.0, engine, &start_options(engine, conv, config, &cwd), job, inbox.clone()));
        if !ours {
            self.status_msg = tr(TAKEN).to_string();
        }
        ours
    }

    /// Azione dell'utente sulla conversazione del pane `id` (messaggio, interruzione, risposta a
    /// una richiesta, modello…): la applica, la manda al motore e aggiorna ciò che si vede.
    pub(super) fn chat_act(&mut self, id: PaneId, act: impl FnOnce(&mut Conversation, u64) -> Outcome) {
        let Some(chat) = self.chat_mut(id) else { return };
        let outcome = act(&mut chat.conversation, now_ms());
        self.chat_settle(id, outcome);
        self.chat_changed(id);
    }

    /// Manda un messaggio (in coda se l'agente lavora) e riporta il registro in fondo.
    pub(super) fn chat_send(&mut self, id: PaneId, message: UserMessage) {
        self.chat_act(id, |c, now| c.send(message, now));
        if let Some(chat) = self.chat_mut(id) {
            chat.view.log.scroll_to_end();
        }
    }

    /// Ferma il turno in corso. `false` se l'agente non sta lavorando.
    pub(super) fn chat_interrupt(&mut self, id: PaneId) -> bool {
        if self.panes.get(&id).and_then(PaneState::chat).is_none_or(|c| c.conversation.turn_started().is_none()) {
            return false;
        }
        self.chat_act(id, |c, _| c.interrupt());
        true
    }

    /// La conversazione è cambiata: stato (con suoni e lampeggio della taskbar), titolo, barra
    /// consumo e ridisegno.
    fn chat_changed(&mut self, id: PaneId) {
        let Some(state) = self.panes.get(&id).and_then(PaneState::chat).map(ChatPane::state) else { return };
        self.set_state(id, state.map(str::to_string));
        self.chat_draft_later();
        self.prompt_chat_changed(id);
        if self.tabs[self.active].layout.focus == id {
            self.update_title();
            self.chat_usage_changed();
        }
        self.invalidate();
    }

    // ---------- disposizione e scorrimento ----------

    /// Dispone le conversazioni a vista, prima del disegno.
    pub(super) fn layout_chats(&mut self) {
        let focus = self.tabs[self.active].layout.focus;
        self.chat_sync_clock();
        let composing = self.ime.as_ref().map(|c| Composing { text: &c.text, caret: c.caret });
        for (id, rect) in self.shown().rects(self.pane_area(), GAP) {
            if let Some(chat) = self.panes.get_mut(&id).and_then(PaneState::chat_mut) {
                chat.view.layout(&self.renderer, body(rect), &chat.conversation, composing.filter(|_| id == focus));
                chat.view.layout_options(&self.renderer, &chat.conversation, chat.engine, &self.chat_catalog);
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

    /// La barra consumo ha qualcosa da mostrare per la conversazione con il focus.
    pub(super) fn chat_has_usage(&self) -> bool {
        self.config.usage_bar && self.focused_chat().is_some_and(|c| has_usage(&c.conversation))
    }

    /// Barra consumo della conversazione con il focus.
    pub(super) fn chat_usage_bar(&self) -> Option<UsageBar> {
        if !self.chat_has_usage() {
            return None;
        }
        let chat = self.focused_chat()?;
        Some(UsageBar::new(self.usage_slot(), chat.engine, &chat.conversation, now_ms()))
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
        let config = Config { codex_command: " codex --x ".into(), ..Default::default() };
        let mut c = Conversation::new(PermissionMode::Plan);
        let o = start_options(Engine::Codex, &c, &config, "C:\\p");
        assert_eq!((o.command.as_str(), o.cwd, o.resume, o.mode), ("codex --x", PathBuf::from("C:\\p"), None, PermissionMode::Plan));
        c.apply(ChatEvent::Session { id: Some("s1".into()), title: None, version: None }, 1);
        c.set_model("grande", 2);
        let o = start_options(Engine::Claude, &c, &config, "");
        assert_eq!((o.command.as_str(), o.resume.as_deref(), o.model.as_deref()), ("claude", Some("s1"), Some("grande")));
    }
}
