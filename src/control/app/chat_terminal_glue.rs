//! «Apri nel terminale» e «Torna alla conversazione» (#255): la stessa sessione passa dalla chat al
//! terminale e indietro nello stesso pane, con lo stesso id (posizione, tab e nome restano).
//!
//! L'agente gira in un solo posto alla volta: il processo che si lascia è finito prima che parta
//! l'altro. La chat riparte da sé solo con il primo messaggio.
//!
//! Finché il pane è un terminale, [`Back`] ricorda la conversazione: il file dei messaggi (che va
//! anche in `layout.json`, campo `chat`) e ciò che era scritto nel campo.

use super::App;
use super::chat_store_glue::session_events;
use super::panes::PaneState;
use crate::boundary::cli::statusline;
use crate::boundary::platform::os;
use crate::boundary::system::agent_chat;
use crate::boundary::system::chat_store::{self, ChatFile};
use crate::boundary::system::sessions::{self, SessionInfo};
use crate::boundary::ui::chat::attach::Attached;
use crate::boundary::ui::header::Switch;
use crate::control::workspace::Program;
use crate::entity::chat::{ChatEvent, Draft, Engine, EntryKind, Recorded};
use crate::entity::i18n::{fill, tr};
use crate::entity::layout::PaneId;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// Quanto si aspetta che i processi del terminale finiscano prima di tornare alla chat.
const EXIT_WAIT: Duration = Duration::from_secs(3);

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

fn has_messages(events: &[Recorded]) -> bool {
    events.iter().any(|r| matches!(r.event, ChatEvent::User { .. }))
}

/// Al ritorno non c'è niente da riprendere: nessun messaggio né in chat né nel terminale. La
/// sessione che la chat ricorda (l'agente avviato per i suoi elenchi) non esiste sul disco, e
/// riprenderla darebbe un errore. Per chi non ha una cronologia leggibile basta una sessione
/// trovata.
fn start_over(saved: &[Recorded], history: &[Recorded], session: Option<&str>, readable: bool) -> bool {
    !has_messages(saved) && history.is_empty() && (readable || session.is_none())
}

/// Scelte dell'utente (modello, ragionamento, permessi) da portare in una conversazione rifatta.
fn choices(saved: &[Recorded]) -> Vec<Recorded> {
    saved.iter().filter(|r| matches!(r.event, ChatEvent::Selected { .. })).cloned().collect()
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
    /// sessione. `true` se il terminale è aperto.
    pub(super) fn chat_to_terminal(&mut self, id: PaneId) -> bool {
        if self.is_delegate_pane(id) {
            return false;
        }
        if let Some(e) = self.chat_elsewhere(id) {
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
        let Some(p) = self.panes.get(&id) else { return false };
        let Some(chat) = p.chat() else { return false };
        let cwd = p.cwd.clone();
        let c = &chat.conversation;
        let used = c.entries().iter().any(|e| matches!(e.kind, EntryKind::User(_)));
        let Some(program) = terminal_program(chat.engine, c.session().filter(|_| used)) else {
            self.status_msg = tr("Questa sessione non si può aprire nel terminale").to_string();
            self.invalidate();
            return false;
        };
        // Il legame di un terminale precedente in questo pane non deve passare per il nuovo.
        let link = statusline::pane_session_file(&self.win.id().to_string(), &id.0.to_string());
        let Some(chat) = self.chat_mut(id) else { return false };
        if !chat.stop_agent() {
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
    pub(super) fn terminal_to_chat(&mut self, id: PaneId, ask: bool) {
        let Some(p) = self.panes.get(&id).filter(|p| p.back.is_some()) else { return };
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
        let Some(p) = self.panes.get(&id) else { return };
        let Some(engine) = p.back.as_ref().map(|b| b.engine) else { return };
        let cwd = p.cwd.clone();
        // La sessione si cerca finché i processi del terminale sono vivi.
        let (session, info, transcript) = self.terminal_session(id, engine);
        let pids = self.panes.get(&id).and_then(PaneState::pid).map(os::process_tree).unwrap_or_default();
        let Some(back) = self.panes.remove(&id).and_then(|p| p.back) else { return };
        crate::boundary::cli::mcp::terminal_unbind_pane(id.0);
        self.prompt_queue_stop(id);
        self.prompt_terms_forget(id);
        self.prompt_controls_forget(id);
        self.prompt_verify_forget_pane(id);
        self.prompt_microplan_pane_gone(id);
        // Gli eventi già in coda del terminale chiuso si scartano.
        self.drain_inbox();
        let gone = wait_exit(&pids);

        let mut notice = (!gone).then(|| tr("Il terminale non si è ancora chiuso: aspetta prima di scrivere").to_string());
        let readable = agent_chat::resumes(engine);
        let history = transcript.map(|t| agent_chat::history(engine, &t, &cwd)).transpose().unwrap_or_else(|e| {
            notice = Some(fill("messaggi della sessione non letti: {}", &[&e.to_string()]));
            None
        });
        let history = history.map(|(h, _)| h).unwrap_or_default();
        let dir = chat_store::dir();
        let (mut file, mut events) = match &back.file {
            Some(f) => ChatFile::open(dir.clone(), f, engine),
            None => (ChatFile::create(dir.clone(), engine), Vec::new()),
        };
        if start_over(&events, &history, session.as_deref(), readable) {
            let kept = choices(&events);
            drop(file);
            if let (Some(d), Some(f)) = (&dir, &back.file) {
                let _ = chat_store::remove(d, f);
            }
            file = ChatFile::create(dir, engine);
            file.append(kept.clone());
            events = kept;
        } else if let Some(s) = &session {
            let title = info.map(|i| self.session_display_name(&i)).unwrap_or_default();
            let new = session_events(&events, history, s, title);
            file.append(new.clone());
            events.extend(new);
        }
        let draft = back.draft;
        self.chat_keep_restored(id, draft);
        self.chat_put(id, cwd, engine, file, events);
        if let Some(chat) = self.chat_mut(id) {
            chat.view.composer.attached = back.attached;
            chat.save();
        }
        self.chat_menu_forget(id);
        if let Some(ws) = self.tabs.iter().find(|t| t.contains(id)).map(|t| t.key.clone()) {
            crate::boundary::cli::mcp::terminal_bind_pane(id.0, &ws);
        }
        if let Some(n) = notice {
            self.status_msg = n;
        }
        self.switched(id);
    }

    /// Sessione che il terminale del pane sta usando (dopo un `/clear` non è più quella di
    /// partenza), la sua scheda e il file della cronologia.
    fn terminal_session(&self, id: PaneId, engine: Engine) -> (Option<String>, Option<SessionInfo>, Option<PathBuf>) {
        let Some(p) = self.panes.get(&id) else { return (None, None, None) };
        let agent = engine.id();
        let mut sid = None;
        let mut transcript = None;
        if engine == Engine::Claude {
            // Legata al pane dalla statusLine o dagli hook, poi dal processo.
            transcript = statusline::pane_session_file(&self.win.id().to_string(), &id.0.to_string()).and_then(|f| statusline::pane_transcript(&f));
            sid = transcript.as_deref().and_then(Path::file_stem).map(|s| s.to_string_lossy().into_owned());
            if sid.is_none() {
                sid = p.pid().and_then(|pid| sessions::claude_session_of(&os::process_tree(pid)));
            }
        }
        if sid.is_none()
            && let Program::Resume { id: rid, fork: false, .. } = &p.program
        {
            sid = Some(rid.clone());
        }
        if sid.is_none() {
            // Agente nuovo già uscito: la sessione più recente della cartella, se non è di altri.
            let since = sessions::now_secs() - p.started.elapsed().as_secs() as i64 - 5;
            sid = sessions::latest_session(agent, &p.cwd, since).filter(|s| {
                let other = (engine == Engine::Claude).then(|| sessions::claude_holder(s)).flatten();
                other.is_none() && self.session_holder(agent, s, None, Some(id)).is_none()
            });
        }
        let sid = sid.filter(|s| sessions::valid_id(s));
        let info = sid.as_deref().and_then(|s| sessions::find(agent, s, &p.cwd));
        let transcript = transcript.or_else(|| info.as_ref().map(|i| i.path.clone()));
        (sid, info, transcript)
    }

    /// Il contenuto del pane è cambiato.
    fn switched(&mut self, id: PaneId) {
        self.header_hover = None;
        self.relayout();
        self.update_title();
        self.save();
        self.prompt_chat_changed(id);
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
        let Some(back) = self.panes.get(&id).and_then(|p| p.back.as_ref()) else { return };
        if let Some(f) = &back.file {
            ChatFile::open(chat_store::dir(), f, back.engine).0.close();
        }
    }
}

/// Aspetta che i processi `pids` finiscano. `false` se qualcuno è ancora vivo.
fn wait_exit(pids: &[u32]) -> bool {
    let start = Instant::now();
    loop {
        let running = os::running_pids();
        if pids.iter().all(|p| !running.contains(p)) {
            return true;
        }
        if start.elapsed() > EXIT_WAIT {
            return false;
        }
        std::thread::sleep(Duration::from_millis(30));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::control::app::chat_glue::now_ms;
    use crate::entity::chat::{PermissionMode, UserMessage};

    fn at(event: ChatEvent) -> Recorded {
        Recorded { at: now_ms(), event }
    }

    fn user() -> Recorded {
        at(ChatEvent::User { message: UserMessage::text("ciao") })
    }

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

    #[test]
    fn si_ricomincia_solo_se_non_c_e_niente_da_riprendere() {
        let warm = [at(ChatEvent::Session { id: Some("s".into()), title: None, version: None })];
        // Claude: la sessione senza messaggi non è sul disco.
        assert!(start_over(&warm, &[], Some("s"), true));
        assert!(start_over(&warm, &[], None, true));
        // Chi non ha una cronologia leggibile: la sessione trovata si tiene.
        assert!(!start_over(&warm, &[], Some("s"), false));
        assert!(!start_over(&[user()], &[], None, true));
        assert!(!start_over(&[], &[user()], Some("s"), true));
    }

    #[test]
    fn di_una_conversazione_rifatta_restano_le_scelte() {
        let chosen = at(ChatEvent::Selected { model: Some("m".into()), effort: None, mode: Some(PermissionMode::Plan) });
        let session = at(ChatEvent::Session { id: Some("s".into()), title: None, version: None });
        assert_eq!(choices(&[session, chosen.clone()]), vec![chosen]);
    }
}
