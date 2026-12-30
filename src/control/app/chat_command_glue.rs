//! Comandi `/` che esegue Spritzer e non l'agente, uguali per tutti (`/new`, `/clear`, `/resume`,
//! `/model`…). Quali sono lo dice `src/entity/chat/commands.rs`.

use super::App;
use super::chat_glue::now_ms;
use super::chat_load_glue::ResumeWait;
use super::chat_store_glue::chat_engine;
use super::menus::MenuCtx;
use super::panes::PaneState;
use crate::boundary::system::agent_chat;
use crate::boundary::system::chat_store::{self, ChatFile};
use crate::boundary::system::sessions::{self, SessionInfo};
use crate::boundary::ui::chat::picker::{self, Entry};
use crate::boundary::ui::explorer::sessions_section::age_text;
use crate::entity::chat::commands::{self, Local};
use crate::entity::chat::options::Setting;
use crate::entity::chat::{ChatEvent, Recorded, SlashCommand};
use crate::entity::i18n::{fill, tr};
use crate::entity::layout::PaneId;
use std::time::Instant;

/// Conversazioni proposte da `/resume`.
const SESSIONS: usize = 40;

impl App {
    /// Comandi del pane `id`: quelli di Spritzer e quelli dell'agente. Finché l'agente non li ha
    /// detti valgono gli ultimi conosciuti.
    pub(super) fn chat_commands(&self, id: PaneId) -> Vec<SlashCommand> {
        let Some(chat) = self.panes.get(&id).and_then(PaneState::chat) else { return Vec::new() };
        let own = chat.conversation.slash_commands();
        let known = if own.is_empty() && chat.conversation.awaiting_commands() {
            self.chat_known_commands.get(&chat.engine).map_or(own, Vec::as_slice)
        } else {
            own
        };
        // In un pane di delegato i messaggi vanno a chi lavora: niente comandi di Spritzer.
        if chat.is_delegate() { known.to_vec() } else { commands::with_local(known) }
    }

    /// Esegue il comando di Spritzer scritto nel campo, se ce n'è uno.
    pub(super) fn chat_run_local(&mut self, id: PaneId) -> bool {
        if self.is_delegate_pane(id) {
            return false;
        }
        // Finché si leggono i messaggi ciò che è scritto resta nel campo.
        if self.chat_wait(id) {
            return true;
        }
        let all = self.chat_commands(id);
        let Some(chat) = self.chat_mut(id) else { return false };
        let text = chat.view.composer.text();
        if let Some((name, rest)) = commands::aside(&text, chat.engine, &all) {
            let side = name == "btw";
            self.chat_run_aside(id, side, !side || !rest.is_empty());
            return true;
        }
        let Some((command, rest)) = commands::local(&text, &all) else { return false };
        chat.view.composer.take();
        chat.view.menu.popup = None;
        self.chat_menu_sync(id);
        self.chat_draft_later();
        match command {
            Local::New => {
                if self.chat_reset(id) {
                    if let Some(chat) = self.chat_mut(id) {
                        // Non passa da `chat_insert`: `/` avvierebbe l'agente.
                        chat.view.composer.insert(rest);
                    }
                    self.chat_opened(id);
                }
            }
            Local::Resume => self.chat_resume_menu(id, rest),
            Local::Model => self.chat_command_options(id, Setting::Model, rest),
            Local::Effort => self.chat_command_options(id, Setting::Effort, rest),
            Local::Mode => self.chat_command_options(id, Setting::Mode, rest),
            Local::Usage => self.usage_panel.open(),
            Local::Rename if rest.is_empty() => self.begin_rename(),
            Local::Rename => {
                self.names.insert(id, rest.to_string());
                self.update_title();
                self.save();
            }
            Local::Terminal => {
                self.chat_to_terminal(id);
            }
            Local::Exit => self.close_pane(id),
        }
        self.relayout();
        self.invalidate();
        true
    }

    /// `/btw`, `/mcp`, `/skills`: vanno subito al motore, avviandolo se serve, anche a turno in
    /// corso. Il testo resta nel campo finché non può partire.
    fn chat_run_aside(&mut self, id: PaneId, side: bool, ready: bool) {
        if !ready {
            self.status_msg = tr("Scrivi la domanda dopo /btw").to_string();
        } else if self.chat_warm(id)
            && let Some(chat) = self.chat_mut(id)
        {
            let text = chat.view.composer.text();
            if chat.aside(text) {
                chat.view.composer.take();
                chat.view.menu.popup = None;
                chat.view.log.scroll_to_end();
                self.chat_menu_sync(id);
                self.chat_draft_later();
                if side {
                    self.status_msg = tr("Domanda a margine mandata: la risposta compare qui").to_string();
                }
            } else {
                self.status_msg = tr("L'agente non è partito").to_string();
            }
        }
        self.invalidate();
    }

    fn chat_command_options(&mut self, id: PaneId, setting: Setting, query: &str) {
        self.chat_show_options(id, setting, query);
        if self.menu.is_none() {
            self.status_msg = tr(if setting == Setting::Effort { "Questo modello non ha livelli di ragionamento" } else { "Il pane è troppo stretto per mostrare le scelte" }).to_string();
        }
    }

    /// Conversazione nuova al posto di quella del pane `id`, con lo stesso agente e le stesse scelte.
    /// Quella di prima resta fra le sessioni. `false` se l'utente ci ripensa.
    fn chat_reset(&mut self, id: PaneId) -> bool {
        if self.panes.get(&id).and_then(PaneState::chat).is_none_or(|c| c.conversation.entries().is_empty()) {
            self.chat_budget_reset(id);
            return true;
        }
        let ok = self.confirm_busy(&[id], tr("Cominciare una conversazione nuova?"), tr("Comincia"), |what| {
            fill("{}\n\nCominciarne una nuova comunque? Il lavoro in corso si interrompe.", &[what])
        });
        if !ok {
            return false;
        }
        // Ciò che l'agente ha già detto va nei messaggi prima di chiuderlo.
        self.drain_chats();
        let Some(p) = self.panes.get_mut(&id) else { return false };
        let cwd = p.cwd.clone();
        let Some(chat) = p.chat_mut() else { return false };
        chat.save();
        let (engine, c) = (chat.engine, &chat.conversation);
        let mode = c.mode();
        let selected = ChatEvent::Selected { model: c.model().map(Into::into), effort: c.effort().map(Into::into), mode: Some(mode) };
        let events = vec![Recorded { at: now_ms(), event: selected }];
        let mut file = ChatFile::create(chat_store::dir(), engine);
        file.append(events.clone());
        self.chat_closed(id);
        self.chat_put(id, cwd, engine, file, events);
        // La sessione nuova della chat riparte da zero nel contatore dei costi (#278).
        self.chat_budget_reset(id);
        self.chat_menu_forget(id);
        // Riaprendo una conversazione le modalità larghe tornano a «Chiede sempre»: questa non si
        // riapre, continua con la scelta di adesso.
        self.chat_act(id, |c, now| if c.mode() == mode { Default::default() } else { c.set_mode(mode, now) });
        self.update_title();
        self.save();
        true
    }

    /// `/resume`: le conversazioni di questa cartella con lo stesso agente. Se l'elenco va letto, il
    /// menu si riempie quando arriva ([`Self::chat_resume_arrived`]).
    fn chat_resume_menu(&mut self, id: PaneId, query: &str) {
        let Some(cwd) = self.panes.get(&id).map(|p| p.cwd.clone()) else { return };
        self.chat_jobs.resume = None;
        if let Some(list) = self.sessions.fresh(&cwd) {
            return self.chat_resume_show(id, query, &list);
        }
        let Some(anchor) = self.chat_mut(id).map(|c| c.view.parts().composer) else { return };
        self.chat_jobs.resume = Some(ResumeWait { pane: id, cwd: cwd.clone(), query: query.to_string(), at: Instant::now() });
        self.sessions.ask(&cwd);
        self.open_menu(picker::menu(&[], "", "Caricamento…"), MenuCtx::ChatResume(id, Vec::new()), anchor.x, anchor.y);
        if let Some((open, _)) = self.menu.as_mut() {
            open.place_above(anchor);
        }
    }

    /// Sessioni nuove (`Wake::Sessions`): riempie il menu di `/resume` che le aspettava, se è ancora
    /// aperto.
    pub(super) fn chat_resume_arrived(&mut self) {
        let Some(wait) = self.chat_jobs.resume.take() else { return };
        let open = matches!(&self.menu, Some((_, MenuCtx::ChatResume(id, list))) if *id == wait.pane && list.is_empty());
        if !open {
            return;
        }
        match self.sessions.scanned_since(&wait.cwd, wait.at) {
            Some(list) => {
                self.menu = None;
                self.chat_resume_show(wait.pane, &wait.query, &list);
                self.invalidate();
            }
            None => self.chat_jobs.resume = Some(wait),
        }
    }

    fn chat_resume_show(&mut self, id: PaneId, query: &str, known: &[SessionInfo]) {
        let Some(chat) = self.panes.get(&id).and_then(PaneState::chat) else { return };
        let (engine, anchor) = (chat.engine, chat.view.parts().composer);
        let current = chat.conversation.session().map(str::to_string);
        let mut list: Vec<SessionInfo> = known.iter().filter(|s| chat_engine(s.agent) == Some(engine) && Some(&s.id) != current.as_ref()).cloned().collect();
        list.sort_by_key(|s| std::cmp::Reverse(s.modified));
        list.truncate(SESSIONS);
        let entries: Vec<Entry> = list
            .iter()
            .map(|s| {
                let age = age_text(now_ms() as i64 / 1000, s.modified);
                let detail = if self.session_in_chat(s) { age } else { format!("{age} · {}", tr("nel terminale")) };
                Entry { label: self.session_display_name(s), detail, current: false }
            })
            .collect();
        let menu = picker::menu(&entries, "Cerca una conversazione", "Nessuna conversazione da riprendere");
        self.open_menu(menu, MenuCtx::ChatResume(id, list), anchor.x, anchor.y);
        if let Some((open, _)) = self.menu.as_mut() {
            open.place_above(anchor);
            open.set_query(query);
        }
    }

    /// La sessione si può riprendere in conversazione, e non solo nel terminale.
    fn session_in_chat(&self, s: &SessionInfo) -> bool {
        chat_engine(s.agent).is_some_and(agent_chat::resumes) || self.session_chat(s).is_some()
    }

    /// Voce scelta in `/resume` (`index` = posizione più uno).
    pub(super) fn chat_resume_chosen(&mut self, id: PaneId, list: &[SessionInfo], index: u32) {
        let Some(mut s) = (index as usize).checked_sub(1).and_then(|i| list.get(i)).cloned() else { return };
        if self.session_deleting(&s) {
            return;
        }
        s.active_pid = sessions::claude_holder(&s.id);
        if let Some(other) = self.session_pane(&s) {
            self.reveal(other);
        } else if !self.session_in_chat(&s) {
            self.open_session(&s, false);
        } else if self.chat_reset(id) {
            self.resume_session_here(id, &s);
            self.relayout();
        }
    }
}
