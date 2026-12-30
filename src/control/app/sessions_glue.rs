//! Innesti della sezione SESSIONI in `App` (lettura in `src/boundary/system/sessions.rs`, UI in
//! `src/boundary/ui/explorer/sessions_section.rs`): thread di scansione, click e menu contestuale
//! di una sessione, apertura del terminale che la riprende o ne fa un fork, eliminazione del
//! transcript, gruppi dell'utente (modello in `src/entity/session_groups.rs`, salvati da
//! `src/boundary/system/session_groups.rs`).

use super::chat_load_glue::Done;
use super::chat_store_glue::chat_engine;
use super::{App, MenuCtx};
use crate::boundary::platform::clipboard;
use crate::boundary::platform::window::{MessageKind, PromptColors};
use crate::boundary::system::agent_chat;
use crate::boundary::system::chat_store;
use crate::boundary::system::sessions::{self, SessionInfo, agent_key};
use crate::boundary::ui::explorer::SessionEvent;
use crate::boundary::ui::menu::{Menu, MenuItem};
use crate::control::input::Wake;
use crate::control::workspace::Program;
use crate::entity::layout::PaneId;
use crate::entity::i18n::{fill, tr};
use crate::entity::session_groups::{FolderGroups, NameError};
use crate::entity::theme::Theme;
use std::collections::HashSet;

const ID_RESUME: u32 = 1;
const ID_FORK: u32 = 2;
const ID_REVEAL: u32 = 3;
const ID_COPY: u32 = 4;
const ID_DELETE: u32 = 5;
const ID_NEW_GROUP: u32 = 6;
const ID_UNGROUP: u32 = 7;
const ID_RENAME: u32 = 8;
const ID_RESET_NAME: u32 = 9;
const ID_CHAT: u32 = 10;
/// «Sposta nel gruppo»: id = base + indice del gruppo nella cartella.
const ID_MOVE_BASE: u32 = 100;

/// Menu dell'intestazione di un gruppo dell'utente.
const ID_GROUP_RENAME: u32 = 1;
const ID_GROUP_DELETE: u32 = 2;

fn colors(t: &Theme) -> PromptColors {
    PromptColors { bg: t.mantle, fg: t.fg, muted: t.muted, field: t.surface, accent: t.accent, warn: t.warn, err: t.err }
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
        self.explorer.set_session_groups(&self.session_groups.folder(&cwd));
    }

    /// Risultati nuovi dal thread delle sessioni.
    pub(super) fn on_sessions(&mut self) {
        let cwd = self.sessions_cwd();
        if self.explorer.set_sessions(self.sessions.sessions(&cwd)) {
            self.invalidate();
        }
        self.chat_jobs_arrived();
        self.chat_recent_arrived();
        self.chat_resume_arrived();
    }

    /// Dopo un click sull'explorer: esegue l'azione della sezione SESSIONI, se c'è.
    pub(super) fn session_click(&mut self) {
        match self.explorer.take_session_event() {
            Some(SessionEvent::Open(s)) => match self.session_pane(&s) {
                Some(id) => self.reveal(id),
                // Si torna dove si era: nella chat, se la sessione ne ha una.
                None if self.session_chat(&s).is_some() => self.open_session_chat(&s),
                None => self.open_session(&s, false),
            },
            Some(SessionEvent::Refresh) => self.sessions.kick(),
            None => {}
        }
    }

    /// Tasto destro su una sessione o sull'intestazione di un gruppo dell'utente: menu. False se
    /// il punto non è su nessuna delle due.
    pub(super) fn session_menu(&mut self, x: f32, y: f32) -> bool {
        if let Some(name) = self.explorer.session_group_at(x, y) {
            let menu = Menu { items: vec![MenuItem::new(ID_GROUP_RENAME, "Rinomina gruppo…"), MenuItem::new(ID_GROUP_DELETE, "Elimina gruppo")] };
            self.open_menu(menu, MenuCtx::SessionGroup(name), x, y);
            return true;
        }
        let Some(s) = self.explorer.session_at(x, y) else { return false };
        let open = self.session_pane(&s);
        let in_chat = open.and_then(|id| self.panes.get(&id)).is_some_and(|p| p.chat().is_some());
        let mut reveal = MenuItem::new(ID_REVEAL, if in_chat { "Vai alla conversazione" } else { "Vai al terminale" });
        if open.is_none() {
            reveal = reveal.disabled();
        }
        let mut chat = MenuItem::new(ID_CHAT, "Riprendi in conversazione");
        if !chat_engine(s.agent).is_some_and(agent_chat::resumes) {
            chat = chat.disabled();
        }
        let groups = self.session_groups.folder(&self.sessions_cwd());
        let current = groups.group_of(&s.key());
        let mut reset_name = MenuItem::new(ID_RESET_NAME, "Ripristina il titolo originale");
        if groups.custom_name(&s.key()).is_none() {
            reset_name = reset_name.disabled();
        }
        let mut moves: Vec<MenuItem> = groups
            .groups
            .iter()
            .enumerate()
            .map(|(i, g)| {
                // Il nome è dell'utente: niente traduzione.
                let mut it = MenuItem::new(ID_MOVE_BASE + i as u32, "");
                it.label = g.name.clone();
                if current == Some(i) { it.disabled() } else { it }
            })
            .collect();
        if !moves.is_empty() {
            moves.push(MenuItem::separator());
        }
        moves.push(MenuItem::new(ID_NEW_GROUP, "Nuovo gruppo…"));
        let mut ungroup = MenuItem::new(ID_UNGROUP, "Togli dal gruppo");
        if current.is_none() {
            ungroup = ungroup.disabled();
        }
        let mut fork = MenuItem::new(ID_FORK, "Fork della sessione");
        if s.agent == crate::boundary::system::usage::Agent::Copilot {
            fork = fork.disabled();
        }
        let menu = Menu {
            items: vec![
                chat,
                MenuItem::new(ID_RESUME, "Riprendi nel terminale"),
                fork,
                reveal,
                MenuItem::separator(),
                MenuItem::new(ID_RENAME, "Rinomina…"),
                reset_name,
                MenuItem::separator(),
                MenuItem::sub("Sposta nel gruppo", moves),
                ungroup,
                MenuItem::separator(),
                MenuItem::new(ID_COPY, "Copia l'id della sessione"),
                MenuItem::separator(),
                MenuItem::new(ID_DELETE, "Elimina sessione"),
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
            ID_CHAT => match self.session_pane(s) {
                Some(p) => self.reveal(p),
                None => self.open_session_chat(s),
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
            ID_DELETE => self.delete_session(s),
            ID_RENAME => self.rename_session(s),
            ID_RESET_NAME => {
                let key = s.key();
                self.edit_session_groups(|f| f.clear_session_name(&key));
            }
            ID_NEW_GROUP => self.new_session_group(s),
            ID_UNGROUP => {
                let key = s.key();
                self.edit_session_groups(|f| f.unassign(&key));
            }
            _ => {
                let i = id.saturating_sub(ID_MOVE_BASE) as usize;
                let name = self.session_groups.folder(&self.sessions_cwd()).groups.get(i).map(|g| g.name.clone());
                if let Some(name) = name.filter(|_| id >= ID_MOVE_BASE) {
                    let key = s.key();
                    self.edit_session_groups(|f| f.assign(&key, &name));
                }
            }
        }
    }

    /// Voce `id` scelta nel menu dell'intestazione del gruppo `name`.
    pub(super) fn session_group_menu_action(&mut self, name: &str, id: u32) {
        match id {
            ID_GROUP_RENAME => {
                let Some(new) = self.ask_group_name("Rinomina gruppo", name) else { return };
                if let Err(e) = self.edit_session_groups(|f| f.rename(name, &new)) {
                    self.group_name_error(e, &new);
                }
            }
            ID_GROUP_DELETE => {
                let text = fill("Eliminare il gruppo «{}»? Le sessioni tornano senza gruppo, nessun file viene cancellato.", &[name]);
                if self.win.confirm("Elimina gruppo", &text, "Elimina", colors(self.theme)) {
                    self.edit_session_groups(|f| f.remove(name));
                }
            }
            _ => {}
        }
    }

    /// Nome della sessione mostrato all'utente: quello personalizzato o il titolo originale.
    pub(super) fn session_display_name(&self, s: &SessionInfo) -> String {
        let groups = self.session_groups.folder(&self.sessions_cwd());
        groups.custom_name(&s.key()).map_or_else(|| s.title.clone(), str::to_string)
    }

    /// Rinomina la sessione (solo in spritzer, il transcript non si tocca). Il campo parte con il
    /// nome attuale; vuoto o uguale al titolo originale ripristina il titolo.
    fn rename_session(&mut self, s: &SessionInfo) {
        let current = self.session_display_name(s);
        let v = self.win.prompt("Rinomina sessione", "Nome della sessione", &current, colors(self.theme));
        self.eat_char();
        let Some(new) = v else { return };
        let key = s.key();
        self.edit_session_groups(|f| f.rename_session(&key, &new, &s.title));
    }

    /// Chiede il nome di un nuovo gruppo e ci mette la sessione.
    fn new_session_group(&mut self, s: &SessionInfo) {
        let Some(name) = self.ask_group_name("Nuovo gruppo", "") else { return };
        let key = s.key();
        let r = self.edit_session_groups(|f| {
            let i = f.create(&name)?;
            let n = f.groups[i].name.clone();
            f.assign(&key, &n);
            Ok(())
        });
        if let Err(e) = r {
            self.group_name_error(e, &name);
        }
    }

    /// Nome di un gruppo chiesto con il campo modale nel tema dell'app. `None` se annullato.
    fn ask_group_name(&mut self, title: &str, initial: &str) -> Option<String> {
        let v = self.win.prompt(title, "Nome del gruppo", initial, colors(self.theme));
        // Il campo modale può lasciare caratteri in coda (Invio): non devono arrivare al terminale.
        self.eat_char();
        v
    }

    fn group_name_error(&self, e: NameError, name: &str) {
        // Un nome vuoto vale come annullare.
        if e == NameError::Exists {
            let text = fill("Esiste già un gruppo «{}».", &[name.trim()]);
            self.win.message(&text, MessageKind::Warning, colors(self.theme));
        }
    }

    /// Modifica i gruppi della cartella del workspace e li salva.
    fn edit_session_groups<R>(&mut self, f: impl FnOnce(&mut FolderGroups) -> R) -> R {
        let cwd = self.sessions_cwd();
        let r = self.session_groups.edit(&cwd, f);
        self.save_session_groups();
        r
    }

    fn save_session_groups(&mut self) {
        if let Err(e) = crate::boundary::system::session_groups::save(&self.session_groups) {
            self.status_msg = fill("salvataggio dei gruppi delle sessioni: {}", &[&e.to_string()]);
        }
        self.invalidate();
    }

    /// Elimina il transcript della sessione, dopo conferma. Non si elimina una sessione aperta in
    /// un terminale o ancora attiva.
    fn delete_session(&mut self, s: &SessionInfo) {
        if s.active_pid.is_some() || self.session_pane(s).is_some() {
            let text = tr("La sessione è aperta in un terminale o è ancora attiva: chiudila prima di eliminarla.");
            self.win.message(text, MessageKind::Warning, colors(self.theme));
            return;
        }
        let text = fill("Eliminare definitivamente la sessione «{}»?\n\nIl transcript viene cancellato dal disco e la sessione non si potrà più riprendere.", &[&self.session_display_name(s)]);
        if !self.win.confirm("Elimina sessione", &text, "Elimina", colors(self.theme)) {
            return;
        }
        if !self.chat_jobs.deleting.insert(s.key()) {
            return;
        }
        let session = s.clone();
        let delete = move || {
            let result = sessions::delete(&session);
            // Via anche i messaggi che ne teneva Spritzer.
            if result.is_ok() && let (Some(dir), Some(engine)) = (chat_store::dir(), chat_engine(session.agent)) {
                chat_store::forget(&dir, engine, &session.id);
            }
            Done::Deleted { session, result }
        };
        self.chat_jobs.start(self.win.waker(), Wake::Sessions, delete);
    }

    /// La sessione si sta eliminando: non si apre più.
    pub(super) fn session_deleting(&self, s: &SessionInfo) -> bool {
        self.chat_jobs.deleting.contains(&s.key())
    }

    /// Esito dell'eliminazione.
    pub(super) fn session_deleted(&mut self, s: &SessionInfo, result: std::io::Result<()>) {
        self.chat_jobs.deleting.remove(&s.key());
        match result {
            Ok(()) => {
                if self.session_groups.forget(&s.key()) {
                    self.save_session_groups();
                }
                self.sessions.kick();
            }
            Err(e) => {
                let text = fill("Eliminazione non riuscita:\n{}", &[&e.to_string()]);
                self.win.message(&text, MessageKind::Error, colors(self.theme));
            }
        }
    }

    /// Nuovo terminale che riprende la sessione (o ne fa un fork) nella sua cartella.
    pub(super) fn open_session(&mut self, s: &SessionInfo, fork: bool) {
        if self.session_deleting(s) {
            return;
        }
        if !fork && s.active_pid.is_some() {
            self.status_msg = crate::entity::i18n::tr("sessione attiva in un terminale fuori da spritzer: ripresa in un nuovo terminale").to_string();
        }
        let program = Program::Resume { agent: agent_key(s.agent).into(), id: s.id.clone(), fork };
        self.new_shell_at(program, Some(s.cwd.clone()));
    }

    /// Pane in cui è già aperta la sessione, in conversazione o in un terminale.
    pub(super) fn session_pane(&self, s: &SessionInfo) -> Option<PaneId> {
        self.session_holder(agent_key(s.agent), &s.id, s.active_pid, None)
    }

    /// Pane, diverso da `except`, che ha la sessione `session` di `agent`: una conversazione, anche
    /// con l'agente spento; per Claude Code quello fra i cui processi c'è `pid`, il processo della
    /// sessione; per tutti, un pane avviato da spritzer per riprendere proprio quella.
    pub(super) fn session_holder(&self, agent: &str, session: &str, pid: Option<u32>, except: Option<PaneId>) -> Option<PaneId> {
        let mut others = self.panes.iter().filter(|(id, _)| Some(**id) != except);
        let chat = others.clone().find(|(_, p)| p.chat().is_some_and(|c| c.engine.id() == agent && c.conversation.session() == Some(session)));
        if let Some((id, _)) = chat {
            return Some(*id);
        }
        if let Some(pid) = pid {
            // Se il pid è di un terminale esterno, il pane avviato per riprenderla non la usa più.
            let (ids, roots): (Vec<PaneId>, Vec<u32>) = others.filter_map(|(id, p)| Some((*id, p.pid()?))).unzip();
            // Una sola istantanea dei processi per tutti i pane.
            let trees = crate::boundary::platform::os::process_trees(&roots);
            return ids.into_iter().zip(trees).find(|(_, tree)| tree.contains(&pid)).map(|(id, _)| id);
        }
        others.find(|(_, p)| matches!(&p.program, Program::Resume { agent: a, id, fork: false } if a == agent && id == session)).map(|(id, _)| *id)
    }

    /// Sessioni di `agent` che hanno i pane diversi da `except`, come in [`Self::session_holder`].
    pub(super) fn held_sessions(&self, agent: &str, except: PaneId) -> HashSet<String> {
        let others = self.panes.iter().filter(|(id, _)| **id != except);
        others
            .flat_map(|(_, p)| {
                let chat = p.chat().filter(|c| c.engine.id() == agent).and_then(|c| c.conversation.session());
                let resumed = match &p.program {
                    Program::Resume { agent: a, id, fork: false } if a == agent => Some(id.as_str()),
                    _ => None,
                };
                chat.into_iter().chain(resumed).map(str::to_string)
            })
            .collect()
    }
}
