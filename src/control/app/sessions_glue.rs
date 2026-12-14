//! Innesti della sezione SESSIONI in `App` (lettura in `src/boundary/system/sessions.rs`, UI in
//! `src/boundary/ui/explorer/sessions_section.rs`): thread di scansione, click e menu contestuale
//! di una sessione, apertura del terminale che la riprende o ne fa un fork.

use super::{App, MenuCtx, PaneIo};
use crate::boundary::platform::clipboard;
use crate::boundary::system::sessions::SessionInfo;
use crate::boundary::system::usage::Agent;
use crate::boundary::ui::explorer::SessionEvent;
use crate::boundary::ui::menu::{Menu, MenuItem};
use crate::control::workspace::Program;
use crate::entity::layout::PaneId;

const ID_RESUME: u32 = 1;
const ID_FORK: u32 = 2;
const ID_REVEAL: u32 = 3;
const ID_COPY: u32 = 4;

fn agent_key(a: Agent) -> &'static str {
    match a {
        Agent::Claude => "claude",
        Agent::Codex => "codex",
    }
}

impl App {
    /// Cartella di cui elencare le sessioni: quella del workspace attivo, altrimenti del pane.
    fn sessions_cwd(&self) -> String {
        let ws = &self.tabs[self.active].cwd;
        if !ws.is_empty() {
            return ws.clone();
        }
        self.focused().map(|p| p.cwd.clone()).unwrap_or_default()
    }

    /// A ogni disegno: allinea il thread alla cartella e passa all'explorer l'ultimo elenco.
    pub(super) fn sync_sessions(&mut self) {
        let cwd = self.sessions_cwd();
        self.sessions.sync(&cwd, self.explorer.sessions_wanted());
        self.explorer.set_sessions(self.sessions.sessions(&cwd));
    }

    /// Risultati nuovi dal thread delle sessioni.
    pub(super) fn on_sessions(&mut self) {
        let cwd = self.sessions_cwd();
        if self.explorer.set_sessions(self.sessions.sessions(&cwd)) {
            self.invalidate();
        }
    }

    /// Dopo un click sull'explorer: esegue l'azione della sezione SESSIONI, se c'è.
    pub(super) fn session_click(&mut self) {
        match self.explorer.take_session_event() {
            Some(SessionEvent::Open(s)) => match self.session_pane(&s) {
                Some(id) => self.reveal(id),
                None => self.open_session(&s, false),
            },
            Some(SessionEvent::Refresh) => self.sessions.kick(),
            None => {}
        }
    }

    /// Tasto destro su una sessione: menu. False se il punto non è su una sessione.
    pub(super) fn session_menu(&mut self, x: f32, y: f32) -> bool {
        let Some(s) = self.explorer.session_at(x, y) else { return false };
        let mut reveal = MenuItem::new(ID_REVEAL, "Vai al terminale");
        if self.session_pane(&s).is_none() {
            reveal = reveal.disabled();
        }
        let menu = Menu {
            items: vec![
                MenuItem::new(ID_RESUME, "Riprendi la sessione"),
                MenuItem::new(ID_FORK, "Fork della sessione"),
                reveal,
                MenuItem::separator(),
                MenuItem::new(ID_COPY, "Copia l'id della sessione"),
            ],
        };
        self.open_menu(menu, MenuCtx::Session(s), x, y);
        true
    }

    /// Voce `id` scelta nel menu di una sessione.
    pub(super) fn session_menu_action(&mut self, s: &SessionInfo, id: u32) {
        match id {
            ID_RESUME => match self.session_pane(s) {
                Some(p) => self.reveal(p),
                None => self.open_session(s, false),
            },
            ID_FORK => self.open_session(s, true),
            ID_REVEAL => {
                if let Some(p) = self.session_pane(s) {
                    self.reveal(p);
                }
            }
            ID_COPY => {
                clipboard::set_text(&s.id);
            }
            _ => {}
        }
    }

    /// Nuovo terminale che riprende la sessione (o ne fa un fork) nella sua cartella.
    fn open_session(&mut self, s: &SessionInfo, fork: bool) {
        if !fork && s.active_pid.is_some() {
            self.status_msg = crate::entity::i18n::tr("sessione attiva in un terminale fuori da spritzer: ripresa in un nuovo terminale").to_string();
        }
        let program = Program::Resume { agent: agent_key(s.agent).into(), id: s.id.clone(), fork };
        self.new_shell_at(program, Some(s.cwd.clone()));
    }

    /// Pane in cui gira già la sessione: per Claude Code quello fra i cui processi c'è il pid
    /// della sessione; per tutti, un pane avviato da spritzer per riprendere proprio quella.
    fn session_pane(&self, s: &SessionInfo) -> Option<PaneId> {
        if let Some(pid) = s.active_pid {
            let found = self.panes.iter().find(|(_, p)| match &p.pty {
                PaneIo::Pty(pty) => crate::boundary::platform::os::process_tree(pty.pid).contains(&pid),
                _ => false,
            });
            if let Some((id, _)) = found {
                return Some(*id);
            }
            // Il pid è di un terminale esterno: il pane avviato per riprenderla non la usa più.
            return None;
        }
        let key = agent_key(s.agent);
        self.panes
            .iter()
            .find(|(_, p)| matches!(&p.program, Program::Resume { agent, id, fork: false } if agent == key && *id == s.id))
            .map(|(id, _)| *id)
    }
}
