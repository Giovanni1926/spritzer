//! Conversazioni che tornano: apertura di un pane con i messaggi salvati
//! (`src/boundary/system/chat_store.rs`), ripresa in conversazione di una sessione della sezione
//! SESSIONI e sessione tenuta in un solo posto alla volta.
//!
//! Aprire non avvia nulla: l'agente riparte, e riprende la sua sessione, con il primo messaggio.
//! Ogni strada passa da [`App::chat_put`], anche con l'id di un pane che c'è già: per tornare dal
//! terminale alla chat (`chat_terminal_glue.rs`) bastano i messaggi di [`session_events`] nello
//! stesso pane.

use super::App;
use super::chat_glue::{ChatPane, now_ms};
use super::panes::{PaneBody, PaneState};
use crate::boundary::system::agent_chat;
use crate::boundary::system::chat_store::{self, ChatFile};
use crate::boundary::system::sessions::{self, SessionInfo, agent_key};
use crate::boundary::system::usage::Agent;
use crate::control::workspace::Program;
use crate::entity::chat::{ChatError, ChatEvent, Engine, EntryKind, ErrorKind, Recorded, missed};
use crate::entity::i18n::{fill, tr};
use crate::entity::layout::PaneId;
use std::collections::HashSet;
use std::path::Path;
use std::time::SystemTime;

/// Motore delle conversazioni per l'agente di una sessione.
pub(super) fn chat_engine(agent: Agent) -> Option<Engine> {
    Engine::from_id(agent_key(agent))
}

/// Eventi da aggiungere a quelli salvati (`saved`) per avere tutta la sessione: i messaggi
/// scambiati fuori dalla chat e, se è nata altrove, il suo id e il titolo.
pub(super) fn session_events(saved: &[Recorded], history: Vec<Recorded>, session: &str, title: String) -> Vec<Recorded> {
    let known = saved.iter().any(|r| matches!(&r.event, ChatEvent::Session { id: Some(id), .. } if id == session));
    let mut new = missed(saved, history);
    if !known {
        let at = new.first().map_or_else(now_ms, |r| r.at);
        let event = ChatEvent::Session { id: Some(session.to_string()), title: Some(title).filter(|t| !t.is_empty()), version: None };
        new.insert(0, Recorded { at, event });
    }
    new
}

impl App {
    // ---------- apertura ----------

    /// Conversazione nel pane `id`: quella salvata in `file`, o una nuova.
    pub(super) fn chat_open_pane(&mut self, id: PaneId, cwd: String, engine: Engine, file: Option<&str>) {
        let dir = chat_store::dir();
        // Un layout modificato a mano può nominare lo stesso file due volte.
        let open = |f: &str| {
            self.panes.values().any(|p| p.chat().is_some_and(|c| c.file.id() == Some(f)) || p.back.as_ref().is_some_and(|b| b.file.as_deref() == Some(f)))
        };
        let (file, events) = match file.filter(|f| !open(f)) {
            Some(f) => ChatFile::open(dir, f, engine),
            None => (ChatFile::create(dir, engine), Vec::new()),
        };
        self.chat_put(id, cwd, engine, file, events);
    }

    /// Mette nel pane `id` la conversazione con questi eventi, già in `file`, e la sua bozza.
    pub(super) fn chat_put(&mut self, id: PaneId, cwd: String, engine: Engine, file: ChatFile, events: Vec<Recorded>) {
        let mut chat = ChatPane::open(engine, file, events);
        self.chat_restore_draft(id, &mut chat);
        // Lo stato di prima si vede subito, ma non suona: non è successo adesso.
        let state = chat.state().map(str::to_string);
        let mut pane = PaneState::new(PaneBody::Chat(Box::new(chat)), Program::Chat(engine), cwd, None);
        pane.state = state;
        self.panes.insert(id, pane);
    }

    /// «Continua in una chat nuova»: la sessione di `id` non esiste più. I messaggi restano lì; la
    /// chat nuova ha lo stesso agente e modello, e nel campo l'ultimo messaggio, rimasto senza
    /// risposta.
    pub(super) fn chat_continue_new(&mut self, id: PaneId) {
        let Some(p) = self.panes.get(&id) else { return };
        let Some(chat) = p.chat() else { return };
        let (engine, c) = (chat.engine, &chat.conversation);
        let last = c.entries().iter().rev().find_map(|e| if let EntryKind::User(m) = &e.kind { Some(m.clone()) } else { None });
        let selected = ChatEvent::Selected { model: c.model().map(Into::into), effort: c.effort().map(Into::into), mode: Some(c.mode()) };
        let (cwd, events) = (p.cwd.clone(), vec![Recorded { at: now_ms(), event: selected }]);
        let new = self.new_pane_at(Some(cwd), true, |app, id, cwd| {
            let mut file = ChatFile::create(chat_store::dir(), engine);
            file.append(events.clone());
            app.chat_put(id, cwd.to_string(), engine, file, events);
            Ok(())
        });
        // I resoconti mandati da Spritzer (#289) non sono un messaggio da riscrivere.
        if let (Some(chat), Some(m)) = (new.and_then(|id| self.chat_mut(id)), last.filter(|m| m.reports == 0)) {
            // Non passa da `chat_insert`: un messaggio che comincia con `/` avvierebbe l'agente.
            chat.view.composer.insert(&m.text);
            m.attachments.into_iter().filter(|a| Path::new(&a.path).is_file()).for_each(|a| chat.view.composer.attached.add(a));
            self.chat_draft_later();
        }
    }

    // ---------- salvataggio e chiusura ----------

    /// Scrive ciò che è in attesa in tutte le conversazioni.
    pub(super) fn chat_save_all(&mut self) {
        for chat in self.panes.values_mut().filter_map(PaneState::chat_mut) {
            chat.save();
            if let Some(e) = chat.take_unsaved() {
                self.status_msg = fill("messaggi della conversazione non salvati: {}", &[&e]);
            }
        }
    }

    /// Il pane `id` si sta chiudendo: da adesso contano i 30 giorni dei suoi messaggi.
    pub(super) fn chat_closed(&mut self, id: PaneId) {
        self.delegate_close_pane(id);
        if let Some(chat) = self.chat_mut(id) {
            chat.file.close();
        }
    }

    /// All'avvio, letto il layout: cancella i messaggi delle conversazioni chiuse da tempo. `open`
    /// sono i file dei pane da riaprire.
    pub(super) fn chat_purge(&self, open: HashSet<String>) {
        if let Some(dir) = chat_store::dir() {
            chat_store::purge(&dir, &open, SystemTime::now());
        }
    }

    // ---------- sessioni ----------

    /// Conversazione salvata che continua la sessione.
    pub(super) fn session_chat(&self, s: &SessionInfo) -> Option<String> {
        chat_store::find(&chat_store::dir()?, chat_engine(s.agent)?, &s.id)
    }

    /// Apre la sessione in una conversazione nuova. Chi chiama ha già escluso che sia aperta in un
    /// pane.
    pub(super) fn open_session_chat(&mut self, s: &SessionInfo) {
        let Some((engine, file, events, notice)) = self.session_content(s) else { return };
        self.new_pane_at(Some(s.cwd.clone()), true, |app, id, cwd| {
            app.chat_put(id, cwd.to_string(), engine, file, events);
            Ok(())
        });
        if let Some(n) = notice {
            self.status_msg = n;
        }
    }

    /// Come [`Self::open_session_chat`], ma al posto della conversazione senza messaggi del pane
    /// `id`; ciò che è scritto nel campo resta.
    pub(super) fn resume_session_here(&mut self, id: PaneId, s: &SessionInfo) {
        if self.panes.get(&id).and_then(PaneState::chat).is_none_or(|c| !c.conversation.entries().is_empty()) {
            return;
        }
        let Some((engine, file, events, notice)) = self.session_content(s) else { return };
        let Some(old) = self.chat_mut(id) else { return };
        let (text, attached) = (old.view.composer.text(), old.view.composer.attached.list());
        self.chat_closed(id);
        self.chat_put(id, s.cwd.clone(), engine, file, events);
        if let Some(chat) = self.chat_mut(id) {
            if !text.is_empty() {
                chat.view.composer.insert(&text);
            }
            attached.into_iter().for_each(|a| chat.view.composer.attached.add(a));
        }
        if let Some(n) = notice {
            self.status_msg = n;
        }
        self.update_title();
        self.save();
        self.chat_draft_later();
        self.invalidate();
    }

    /// Messaggi con cui aprire la sessione (quelli salvati, se ne ha, più quelli scambiati nel
    /// terminale), il loro file e l'eventuale avviso.
    fn session_content(&mut self, s: &SessionInfo) -> Option<(Engine, ChatFile, Vec<Recorded>, Option<String>)> {
        // I messaggi salvati da Spritzer bastano: l'agente riprende la sessione dal suo id.
        let saved = self.session_chat(s);
        let engine = chat_engine(s.agent).filter(|e| agent_chat::resumes(*e) || saved.is_some())?;
        let mut notice = None;
        let (history, cut) = agent_chat::history(engine, &s.path, &s.cwd).unwrap_or_else(|e| {
            notice = Some(fill("messaggi della sessione non letti: {}", &[&e.to_string()]));
            (Vec::new(), false)
        });
        let dir = chat_store::dir();
        let (mut file, mut events) = match saved {
            Some(id) => ChatFile::open(dir, &id, engine),
            None => (ChatFile::create(dir, engine), Vec::new()),
        };
        if cut && events.is_empty() {
            notice = Some(tr("Sessione molto lunga: qui ci sono solo gli ultimi messaggi").to_string());
        }
        let new = session_events(&events, history, &s.id, self.session_display_name(s));
        file.append(new.clone());
        events.extend(new);
        if s.active_pid.is_some() {
            notice = Some(tr("La sessione è aperta in un terminale fuori da Spritzer: chiudila lì e riprova").to_string());
        }
        Some((engine, file, events, notice))
    }

    /// La sessione è stata eliminata: via anche i messaggi che ne teneva Spritzer.
    pub(super) fn forget_session_chat(&mut self, s: &SessionInfo) {
        while let (Some(dir), Some(id)) = (chat_store::dir(), self.session_chat(s)) {
            if chat_store::remove(&dir, &id).is_err() {
                return;
            }
        }
    }

    /// Perché l'agente di `id` non può partire adesso: la sua sessione è già usata altrove, in un
    /// pane o in un terminale fuori da Spritzer.
    pub(super) fn chat_elsewhere(&self, id: PaneId) -> Option<ChatError> {
        let chat = self.panes.get(&id)?.chat().filter(|c| !c.running())?;
        let session = chat.conversation.session()?;
        let pid = if chat.engine == Engine::Claude { sessions::claude_holder(session) } else { None };
        let why = match self.session_holder(chat.engine.id(), session, pid, Some(id)) {
            Some(other) => fill("La sessione è già aperta in «{}»: chiudila lì e riprova", &[&self.pane_name(other)]),
            None => {
                pid?;
                tr("La sessione è aperta in un terminale fuori da Spritzer: chiudila lì e riprova").to_string()
            }
        };
        Some(ChatError::new(ErrorKind::Other, why))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::chat::{Conversation, TurnEnd, UserMessage};

    fn turn(at: u64, text: &str) -> Vec<Recorded> {
        let user = ChatEvent::User { message: UserMessage::text(text) };
        vec![Recorded { at, event: user }, Recorded { at: at + 1, event: ChatEvent::TurnEnded { end: TurnEnd::Completed } }]
    }

    #[test]
    fn una_sessione_nata_nel_terminale_si_apre_in_conversazione() {
        let events = session_events(&[], turn(10, "ciao"), "s-1", "Saluti".into());
        let (c, added) = Conversation::restore(events);
        assert!(added.is_empty());
        assert_eq!((c.session(), c.title().as_deref(), c.sent_texts()), (Some("s-1"), Some("Saluti"), vec!["ciao"]));
    }

    /// Chat, poi terminale, poi di nuovo chat.
    #[test]
    fn i_messaggi_del_terminale_si_aggiungono_a_quelli_della_chat() {
        let mut saved = session_events(&[], turn(10, "uno"), "s-1", "Titolo".into());
        let history: Vec<_> = turn(10, "uno").into_iter().chain(turn(20, "due")).collect();
        let new = session_events(&saved, history.clone(), "s-1", "altro".into());
        assert_eq!(new, turn(20, "due"));
        saved.extend(new);
        assert!(session_events(&saved, history, "s-1", String::new()).is_empty());
    }

    #[test]
    fn ogni_agente_delle_sessioni_ha_il_suo_motore() {
        assert_eq!([Agent::Claude, Agent::Codex, Agent::OpenCode, Agent::Copilot].map(chat_engine), [Engine::Claude, Engine::Codex, Engine::Opencode, Engine::Copilot].map(Some));
    }
}
