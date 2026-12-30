//! «Apri nel terminale» e «Torna alla conversazione» (#255): la stessa sessione passa dalla chat al
//! terminale e indietro nello stesso pane, con lo stesso id (posizione, tab e nome restano).
//!
//! L'agente gira in un solo posto alla volta: il processo che si lascia è finito prima che parta
//! l'altro. La chat riparte da sé solo con il primo messaggio.
//!
//! Finché il pane è un terminale, [`Back`] ricorda la conversazione: il file dei messaggi (che va
//! anche in `layout.json`, campo `chat`) e ciò che era scritto nel campo.

use super::App;
use super::chat_glue::{ChatPane, LEAVING, now_ms};
use super::chat_load_glue::{BackRead, Done, Found, GOING_BACK, PaneJob, Placeholder, Task, find_terminal, read_back};
use super::panes::PaneState;
use crate::boundary::cli::statusline;
use crate::boundary::system::chat_store;
use crate::boundary::system::sessions;
use crate::boundary::ui::chat::attach::Attached;
use crate::boundary::ui::chat::composer::Composer;
use crate::boundary::ui::header::Switch;
use crate::control::input::Wake;
use crate::control::workspace::Program;
use crate::entity::chat::{Draft, Engine, EntryKind};
use crate::entity::i18n::{fill, tr};
use crate::entity::layout::PaneId;

/// La conversazione da cui è nato un terminale.
pub(super) struct Back {
    pub(super) engine: Engine,
    /// File dei messaggi (`chat_store`).
    pub(super) file: Option<String>,
    /// Testo non inviato del campo.
    pub(super) draft: Draft,
    /// Allegati non inviati: restano in memoria, non sul disco.
    attached: Attached,
}

/// Programma del terminale che continua la conversazione: la ripresa della sessione, o l'agente
/// nuovo se non ce n'è una (`None` in `session`). `None` se l'agente non ha un terminale o l'id
/// non si può mettere in una riga di comando.
fn terminal_program(engine: Engine, session: Option<&str>) -> Option<Program> {
    let new = match engine {
        Engine::Claude => Program::Claude,
        Engine::Codex => Program::Codex,
        Engine::Opencode => Program::OpenCode,
        Engine::Copilot => Program::Copilot,
        Engine::Antigravity => Program::Antigravity,
    };
    match session {
        None => Some(new),
        Some(id) if sessions::valid_id(id) => Some(Program::Resume { agent: engine.id().into(), id: id.into(), fork: false }),
        Some(_) => None,
    }
}

/// Motore della conversazione da cui può essere nato un terminale con questo programma.
fn engine_of(program: &Program) -> Option<Engine> {
    match program {
        Program::Claude => Some(Engine::Claude),
        Program::Codex => Some(Engine::Codex),
        Program::OpenCode => Some(Engine::Opencode),
        Program::Copilot => Some(Engine::Copilot),
        Program::Antigravity => Some(Engine::Antigravity),
        Program::Resume { agent, .. } => Engine::from_id(agent),
        _ => None,
    }
}

impl App {
    /// Pulsante dell'intestazione del pane `id` per passare dall'altra parte.
    pub(super) fn header_switch(&self, id: PaneId) -> Option<Switch> {
        let p = self.panes.get(&id)?;
        match p.chat() {
            Some(chat) if chat.is_delegate() => None,
            Some(chat) => terminal_program(chat.engine, None).map(|_| Switch::ToTerminal),
            None => p.back.as_ref().map(|_| Switch::ToChat),
        }
    }

    pub(super) fn header_switch_click(&mut self, id: PaneId) {
        match self.header_switch(id) {
            Some(Switch::ToTerminal) => {
                self.chat_to_terminal(id);
            }
            Some(Switch::ToChat) => self.terminal_to_chat(id, true),
            None => {}
        }
    }

    // ---------- chat → terminale ----------

    /// Chiude l'agente della conversazione del pane `id` e apre lì il terminale con la stessa
    /// sessione. `true` se il terminale è aperto o si apre appena l'agente ha finito
    /// ([`Self::chat_terminal_ready`]).
    pub(super) fn chat_to_terminal(&mut self, id: PaneId) -> bool {
        if self.is_delegate_pane(id) || self.panes.get(&id).and_then(PaneState::chat).is_some_and(ChatPane::leaving) {
            return false;
        }
        // Un agente che si sta chiudendo tiene ancora la sessione, ma è il nostro.
        let closing = self.chat_mut(id).is_some_and(ChatPane::closing);
        if !closing && let Some(e) = self.chat_elsewhere(id) {
            self.status_msg = e.message;
            self.invalidate();
            return false;
        }
        let ok = self.confirm_busy(&[id], tr("Aprire nel terminale?"), tr("Apri"), |what| {
            fill("{}\n\nAprire nel terminale comunque? Il lavoro in corso si interrompe.", &[what])
        });
        if !ok {
            return false;
        }
        // Ciò che l'agente ha già detto va nei messaggi prima di chiuderlo.
        self.drain_chats();
        let Some(chat) = self.panes.get(&id).and_then(PaneState::chat) else { return false };
        let c = &chat.conversation;
        let used = c.entries().iter().any(|e| matches!(e.kind, EntryKind::User(_)));
        let Some(program) = terminal_program(chat.engine, c.session().filter(|_| used)) else {
            self.status_msg = tr("Questa sessione non si può aprire nel terminale").to_string();
            self.invalidate();
            return false;
        };
        let Some(chat) = self.chat_mut(id) else { return false };
        let wait = chat.leave(program.clone(), now_ms());
        self.chat_changed(id);
        if !wait {
            return self.chat_terminal_ready(id, program, true);
        }
        self.status_msg = tr(LEAVING).to_string();
        true
    }

    /// L'agente della conversazione ha finito (`ended`): nel suo pane si apre il terminale con
    /// `program`. `false` se la conversazione resta dov'è.
    pub(super) fn chat_terminal_ready(&mut self, id: PaneId, program: Program, ended: bool) -> bool {
        if self.status_msg == tr(LEAVING) {
            self.status_msg.clear();
        }
        // Il legame di un terminale precedente in questo pane non deve passare per il nuovo.
        let link = statusline::pane_session_file(&self.win.id().to_string(), &id.0.to_string());
        let Some(p) = self.panes.get_mut(&id) else { return false };
        let cwd = p.cwd.clone();
        let Some(chat) = p.chat_mut() else { return false };
        if !ended {
            self.status_msg = tr("L'agente della conversazione non si chiude: riprova").to_string();
            self.invalidate();
            return false;
        }
        chat.save();
        let engine = chat.engine;
        let file = chat.file.id().map(str::to_string);
        let draft = super::chat_input_glue::draft(chat);
        if let Some(f) = link {
            let _ = std::fs::remove_file(f);
        }
        // Se il terminale non parte la conversazione resta dov'è.
        let attached = std::mem::take(&mut chat.view.composer.attached);
        self.delegate_close_pane(id);
        if let Err(e) = self.spawn_pane(id, &cwd, program) {
            if let Some(chat) = self.chat_mut(id) {
                chat.view.composer.attached = attached;
            }
            self.status_msg = fill("apertura nel terminale: {}", &[&e]);
            self.invalidate();
            return false;
        }
        if let Some(p) = self.panes.get_mut(&id) {
            p.back = Some(Box::new(Back { engine, file, draft, attached }));
        }
        self.switched(id);
        true
    }

    // ---------- terminale → chat ----------

    /// Chiude il terminale del pane `id` e rimette lì la conversazione, con i messaggi scambiati
    /// nel terminale. `ask`: conferma se l'agente lavora (non serve se è già uscito).
    ///
    /// Prima un thread cerca la sessione, finché i processi del terminale sono vivi; poi il pane
    /// diventa il segnaposto della conversazione ([`Self::terminal_found`]).
    pub(super) fn terminal_to_chat(&mut self, id: PaneId, ask: bool) {
        let Some(p) = self.panes.get(&id).filter(|p| p.back.is_some() && !p.doing(Task::Back)) else { return };
        // Uscito l'agente e rimasta la shell, il suo ultimo stato non conta più.
        let agent_left = p.term().is_some_and(|t| t.vt.command_ended()) && crate::boundary::system::usage::detect(None, p.title()).is_none();
        if ask && !agent_left {
            let ok = self.confirm_busy(&[id], tr("Tornare alla conversazione?"), tr("Torna"), |what| {
                fill("{}\n\nChiudere il terminale e tornare alla conversazione? Il lavoro in corso si interrompe.", &[what])
            });
            if !ok {
                return;
            }
        }
        let Some(engine) = self.panes.get(&id).and_then(|p| p.back.as_ref()).map(|b| b.engine) else { return };
        let Some(mut query) = self.session_query(id, engine.id()) else { return };
        query.held = Some(self.held_sessions(engine.id(), id));
        let find = move || Done::Found { pane: id, found: Box::new(find_terminal(&query)) };
        let job = self.chat_jobs.start(self.win.waker(), Wake::Chat, find);
        if let Some(p) = self.panes.get_mut(&id) {
            p.job = Some(PaneJob::new(job, Task::Back));
        }
        self.status_msg = tr(GOING_BACK).to_string();
        self.invalidate();
    }

    /// Trovata la sessione del terminale `id`: lo chiude e fa leggere la conversazione.
    pub(super) fn terminal_found(&mut self, job: u64, id: PaneId, found: Found) {
        // Terminale chiuso, o riavviato, nel frattempo.
        let Some(p) = self.panes.get(&id).filter(|p| p.waits(job, Task::Back) && p.back.is_some()) else { return };
        let cwd = p.cwd.clone();
        let Some(back) = self.panes.remove(&id).and_then(|p| p.back) else { return };
        crate::boundary::cli::mcp::terminal_unbind_pane(id.0);
        // Gli eventi già in coda del terminale chiuso si scartano.
        self.inbox.discard(id.0);
        let Back { engine, file, draft, attached } = *back;
        let file = file.unwrap_or_else(chat_store::new_id);
        let title = found.info.map(|i| self.session_display_name(&i)).unwrap_or_default();
        let mut composer = Composer::default();
        composer.insert(&draft.text);
        composer.attached = attached;
        // Se l'app si chiude prima che i messaggi del terminale siano letti, si riapre il terminale.
        let program = match &found.session {
            Some(s) => Program::Resume { agent: engine.id().into(), id: s.clone(), fork: false },
            None => Program::Chat(engine),
        };
        let session = found.session.clone().map(|s| (s, title.clone()));
        let p = Placeholder { engine, cwd: cwd.clone(), program, file: file.clone(), session, composer, edit: draft.edit, restored: false };
        let read = BackRead { engine, cwd, file, session: found.session, title, transcript: found.transcript, pids: found.pids };
        self.chat_load(id, p, move || read_back(chat_store::dir(), read));
        if let Some(ws) = self.tabs.iter().find(|t| t.contains(id)).map(|t| t.key.clone()) {
            crate::boundary::cli::mcp::terminal_bind_pane(id.0, &ws);
        }
        self.switched(id);
    }

    /// Il contenuto del pane è cambiato.
    fn switched(&mut self, id: PaneId) {
        self.header_hover = None;
        self.relayout();
        self.update_title();
        self.save();
        self.chat_monk_cost_refresh(id);
        self.invalidate();
    }

    // ---------- riapertura e chiusura ----------

    /// Alla riapertura: il terminale del pane `id` era nato dalla conversazione salvata in `file`.
    pub(super) fn chat_keep_back(&mut self, id: PaneId, program: &Program, file: String) {
        let Some(engine) = engine_of(program) else { return };
        let draft = self.chat_take_restored(id);
        if let Some(p) = self.panes.get_mut(&id) {
            p.back = Some(Box::new(Back { engine, file: Some(file), draft, attached: Attached::default() }));
        }
    }

    /// Il terminale `id` si chiude: la sua conversazione resta 30 giorni da adesso.
    pub(super) fn chat_back_closed(&mut self, id: PaneId) {
        let file = self.panes.get(&id).and_then(|p| p.back.as_ref()?.file.as_deref());
        if let (Some(dir), Some(f)) = (chat_store::dir(), file) {
            chat_store::touch(&dir, f);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn con_una_sessione_si_riprende_senza_si_apre_l_agente_nuovo() {
        let resume = |agent: &str| Some(Program::Resume { agent: agent.into(), id: "ab-12".into(), fork: false });
        for (engine, new, agent) in [
            (Engine::Claude, Program::Claude, "claude"),
            (Engine::Codex, Program::Codex, "codex"),
            (Engine::Opencode, Program::OpenCode, "opencode"),
            (Engine::Copilot, Program::Copilot, "copilot"),
            (Engine::Antigravity, Program::Antigravity, "antigravity"),
        ] {
            assert_eq!(terminal_program(engine, None), Some(new.clone()));
            assert_eq!(terminal_program(engine, Some("ab-12")), resume(agent));
            assert_eq!(engine_of(&new), Some(engine));
            assert_eq!(resume(agent).as_ref().and_then(engine_of), Some(engine));
        }
        let c = crate::entity::config::Config::default();
        let line = crate::control::workspace::Program::Resume { agent: "antigravity".into(), id: "ab-12".into(), fork: false }.command_line(&c, "");
        assert!(line.ends_with(r#"/c "agy --conversation ab-12""#), "{line}");
        assert_eq!(engine_of(&Program::Shell), None);
    }

    #[test]
    fn un_id_non_valido_non_finisce_in_una_riga_di_comando() {
        for bad in ["", "x\" & calc", "a b", "..\\x"] {
            assert_eq!(terminal_program(Engine::Claude, Some(bad)), None, "{bad}");
        }
    }
}
