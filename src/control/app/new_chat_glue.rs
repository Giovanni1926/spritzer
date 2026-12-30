//! Schermata «Nuova conversazione» (#253): dati da mostrare, predefiniti dall'ultima chat del
//! workspace, risposta a «Ti fidi di questa cartella?», scelta dell'agente.
//!
//! La vista è `src/boundary/ui/chat/new_chat.rs`, la fiducia `src/boundary/system/trust.rs`. Il
//! divieto di avviare processi senza fiducia non sta qui ma in `agent_chat::open`, da cui passano
//! tutti gli avvii.

use super::chat_glue::{ChatPane, DEFAULT_ENGINE, now_ms};
use super::panes::{PaneBody, PaneState};
use super::project_agents_glue::{self, Project};
use super::App;
use crate::boundary::system::sessions::{self, SessionInfo};
use crate::boundary::system::{agent_chat, programs, trust, usage};
use crate::boundary::ui::chat::new_chat::{Agent, Data, Installed, ProjectTarget, Recent, Target, Trust};
use crate::boundary::ui::explorer::sessions_section::age_text;
use crate::control::workspace::Program;
use crate::entity::chat::options::{self, Setting};
use crate::entity::chat::start::{LastChat, ModelCheck, check_model};
use crate::entity::chat::{AgentOptions, ChatEvent, Conversation, Engine};
use crate::entity::i18n::{fill, tr};
use crate::entity::keymap::Chord;
use crate::entity::keys::{VK_ESCAPE, VK_RETURN};
use crate::entity::layout::PaneId;
use std::path::Path;
use std::time::Instant;

const VK_TAB: u16 = 0x09;
/// Conversazioni note mostrate al massimo.
const RECENT: usize = 5;
const ENGINES: [Engine; 5] = [Engine::Claude, Engine::Codex, Engine::Copilot, Engine::Opencode, Engine::Antigravity];

/// Stato della schermata per un pane.
#[derive(Default)]
pub(super) struct Start {
    /// Predefiniti, fiducia ed elenco già letti.
    prepared: bool,
    trust: Trust,
    /// L'utente ha provato a usare l'agente in una conversazione cominciata, senza fiducia: la
    /// domanda compare sotto i messaggi.
    ask: bool,
    /// Modello e livello dell'ultima chat, finché l'elenco dell'agente non dice se ci sono ancora.
    pending: Option<(String, Option<String>)>,
    notice: Option<String>,
    recent: Vec<SessionInfo>,
    /// Quando si è chiesto l'elenco delle conversazioni note, finché non arriva.
    recent_asked: Option<Instant>,
    /// Agenti del progetto (#260).
    pub(super) project: Project,
}

fn trust_of(file: Option<&Path>, cwd: &str) -> Trust {
    let dir = Path::new(cwd);
    if trust::folder_key(dir).is_none() {
        return Trust::Unverifiable;
    }
    match trust::answer(file, dir) {
        Some(true) => Trust::Yes,
        Some(false) => Trust::No,
        None => Trust::Unasked,
    }
}

/// Che cosa mostrare sopra il campo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Screen {
    /// Schermata intera, finché non ci sono messaggi.
    Full,
    /// Domanda di fiducia sotto i messaggi.
    Banner,
    None,
}

fn screen(chat: &ChatPane) -> Screen {
    if chat.conversation.entries().is_empty() {
        Screen::Full
    } else if chat.start.ask && chat.start.trust != Trust::Yes && !chat.running() {
        Screen::Banner
    } else {
        Screen::None
    }
}

/// L'agente si può usare: è già acceso, o la cartella è fidata.
fn may_start(running: bool, file: Option<&Path>, cwd: &str) -> bool {
    running || trust::is_trusted(file, Path::new(cwd))
}

/// Predefiniti dell'ultima chat in una conversazione senza messaggi. Modalità e livello senza
/// modello valgono subito; il modello aspetta di sapere se c'è ancora.
fn preset(conv: &mut Conversation, start: &mut Start, last: &LastChat) {
    if !conv.entries().is_empty() || conv.model().is_some() {
        return;
    }
    let effort = match &last.model {
        Some(model) => {
            start.pending = Some((model.clone(), last.effort.clone()));
            None
        }
        None => last.effort.clone(),
    };
    conv.apply(ChatEvent::Selected { model: None, effort, mode: Some(last.mode) }, now_ms());
}

/// Il modello in attesa, confrontato con l'elenco: `Some` se va messo nella conversazione; se non
/// c'è più resta l'avviso.
fn resolve(start: &mut Start, engine: Engine, declared: Option<&AgentOptions>) -> Option<(String, Option<String>)> {
    let (model, _) = start.pending.as_ref()?;
    match check_model(model, declared) {
        ModelCheck::Waiting => None,
        ModelCheck::Available => start.pending.take(),
        ModelCheck::Gone => {
            let (model, _) = start.pending.take()?;
            start.notice = Some(fill(
                "Il modello «{}» dell'ultima chat non c'è più: si usa quello predefinito di {}. Scegline un altro se vuoi.",
                &[&model, engine.name()],
            ));
            None
        }
    }
}

fn set_choice(conv: &mut Conversation, (model, effort): (String, Option<String>)) {
    conv.apply(ChatEvent::Selected { model: Some(model), effort, mode: None }, now_ms());
}

/// Agente di una conversazione appena aperta: quello dell'ultima chat del workspace, se ha ancora
/// un motore; altrimenti Claude Code.
pub(super) fn start_engine(last: Option<&LastChat>) -> Engine {
    last.map(|l| l.engine).filter(|e| agent_chat::has_engine(*e)).unwrap_or(DEFAULT_ENGINE)
}

/// Se l'agente è installato su questo computer.
fn installed(engine: Engine, detected: Option<&programs::Detected>) -> Installed {
    let Some(d) = detected else { return Installed::Checking };
    if d.of(engine).ok() { Installed::Yes } else { Installed::No }
}

/// Ultime [`RECENT`] sessioni di Claude Code dell'elenco, dalla più recente.
fn recent_claude(list: &[SessionInfo]) -> Vec<SessionInfo> {
    let mut v: Vec<SessionInfo> = list.iter().filter(|s| s.agent == usage::Agent::Claude).cloned().collect();
    v.sort_by_key(|s| std::cmp::Reverse(s.modified));
    v.truncate(RECENT);
    v
}

/// Dati della schermata per una conversazione senza messaggi.
fn data(chat: &ChatPane, cwd: &str, cached: Option<&AgentOptions>, detected: Option<&programs::Detected>) -> Data {
    let conv = &chat.conversation;
    let declared = options::declared(conv, cached);
    let found = options::model(conv, declared);
    let pending = chat.start.pending.as_ref().map(|(m, _)| m.clone());
    let model = found
        .map(|m| m.name.clone())
        .filter(|n| !n.is_empty())
        .or_else(|| conv.model().map(str::to_string))
        .or(pending)
        .unwrap_or_else(|| tr("Predefinito").to_string());
    let effort = found.and_then(|m| options::effort(conv, m).map(|e| e.name.clone()).or_else(|| (!m.efforts.is_empty()).then(|| tr("Ragionamento").to_string())));
    let now = sessions::now_secs();
    Data {
        banner: screen(chat) == Screen::Banner,
        folder: Path::new(cwd).file_name().map_or_else(|| cwd.to_string(), |n| n.to_string_lossy().into_owned()),
        path: cwd.to_string(),
        agents: ENGINES
            .into_iter()
            .filter(|e| agent_chat::has_engine(*e))
            .map(|engine| Agent { engine, selected: engine == chat.engine, installed: installed(engine, detected) })
            .collect(),
        trust: chat.start.trust,
        model,
        effort,
        notice: chat.start.notice.clone(),
        project: project_agents_glue::panel(&chat.start.project),
        recent: chat.start.recent.iter().map(|s| Recent { title: s.title.clone(), age: age_text(now, s.modified) }).collect(),
    }
}

impl App {
    fn chat_tab(&self, id: PaneId) -> Option<usize> {
        self.tabs.iter().position(|t| t.layout.contains(id) || t.parked.contains(&id))
    }

    /// Legge una volta sola fiducia e predefiniti del pane e chiede le conversazioni note: intanto si
    /// vedono quelle dell'ultima lettura della cartella, se c'è stata.
    fn chat_prepare_start(&mut self, id: PaneId) {
        let last = self.chat_tab(id).map_or(self.active, |i| i);
        let off = self.tabs[last].settings.agents_off.clone();
        let last = self.tabs[last].settings.last_chat.clone();
        let file = trust::path();
        let Some(p) = self.panes.get_mut(&id) else { return };
        let cwd = p.cwd.clone();
        let Some(chat) = p.chat_mut() else { return };
        if chat.start.prepared || !chat.conversation.entries().is_empty() {
            return;
        }
        chat.start.prepared = true;
        chat.start.project.off = off;
        chat.start.trust = trust_of(file.as_deref(), &cwd);
        chat.start.recent = self.sessions.sessions(&cwd).map(|l| recent_claude(&l)).unwrap_or_default();
        chat.start.recent_asked = Some(Instant::now());
        self.sessions.ask(&cwd);
        if let Some(last) = last.filter(|l| l.engine == chat.engine) {
            preset(&mut chat.conversation, &mut chat.start, &last);
            if let Some(choice) = resolve(&mut chat.start, chat.engine, self.chat_catalog.get(&chat.engine)) {
                set_choice(&mut chat.conversation, choice);
            }
        }
    }

    /// Sessioni nuove (`Wake::Sessions`): riempie le «Ultime conversazioni» che le aspettavano. Una
    /// volta sola: l'elenco non si muove sotto il mouse.
    pub(super) fn chat_recent_arrived(&mut self) {
        for p in self.panes.values_mut() {
            let PaneBody::Chat(chat) = &mut p.body else { continue };
            if let Some(list) = chat.start.recent_asked.and_then(|at| self.sessions.scanned_since(&p.cwd, at)) {
                chat.start.recent = recent_claude(&list);
                chat.start.recent_asked = None;
                self.win.invalidate();
            }
        }
    }

    /// Aggiorna la schermata del pane prima del disegno.
    pub(super) fn chat_sync_start(&mut self, id: PaneId) {
        self.chat_prepare_start(id);
        let detected = programs::detected();
        let Some(p) = self.panes.get_mut(&id) else { return };
        let cwd = p.cwd.clone();
        let Some(chat) = p.chat_mut() else { return };
        let shown = screen(chat) != Screen::None;
        if shown && chat.start.trust == Trust::Yes {
            chat.start.project.refresh(Path::new(&cwd));
        }
        let data = shown.then(|| data(chat, &cwd, self.chat_catalog.get(&chat.engine), detected));
        chat.view.start.set(data);
    }

    /// Conversazione appena aperta dall'utente: in una cartella fidata si avvia subito l'agente, se
    /// non se ne conoscono i modelli nemmeno dopo la lettura fatta all'avvio di Spritzer.
    pub(super) fn chat_opened(&mut self, id: PaneId) {
        self.chat_prepare_start(id);
        let Some(chat) = self.panes.get(&id).and_then(PaneState::chat) else { return };
        // Una conversazione cominciata riparte solo con un gesto che ha bisogno dell'agente.
        if screen(chat) == Screen::Full && chat.start.trust == Trust::Yes && !self.chat_catalog.contains_key(&chat.engine) && !self.chat_models.busy() {
            self.chat_warm(id);
        }
    }

    /// Si può usare l'agente del pane `id` ([`may_start`]). Altrimenti compare la domanda e ciò che
    /// è scritto resta nel campo.
    pub(super) fn chat_may_send(&mut self, id: PaneId) -> bool {
        if self.chat_wait(id) {
            return false;
        }
        let Some(p) = self.panes.get(&id) else { return false };
        let Some(chat) = p.chat() else { return false };
        // Il pane sta per diventare un terminale: ciò che è scritto resta nel campo, e nella bozza.
        if chat.leaving() {
            self.status_msg = tr(super::chat_glue::LEAVING).to_string();
            self.invalidate();
            return false;
        }
        let file = trust::path();
        if may_start(chat.running(), file.as_deref(), &p.cwd) {
            return true;
        }
        let trust = trust_of(file.as_deref(), &p.cwd);
        if let Some(chat) = self.chat_mut(id) {
            chat.start.trust = trust;
            chat.start.ask = true;
        }
        self.status_msg = tr("Prima rispondi a «Ti fidi di questa cartella?»").to_string();
        self.invalidate();
        false
    }

    /// La cartella del pane `id` è fidata (per la voce del menu dell'intestazione).
    pub(super) fn chat_folder_trusted(&self, id: PaneId) -> bool {
        self.panes.get(&id).filter(|p| p.chat().is_some()).is_some_and(|p| trust::is_trusted(trust::path().as_deref(), Path::new(&p.cwd)))
    }

    /// «Non fidarti più di questa cartella»: ricorda il «no» e ferma gli agenti delle
    /// conversazioni aperte lì.
    pub(super) fn chat_untrust(&mut self, id: PaneId) {
        let file = trust::path();
        let Some(cwd) = self.panes.get(&id).map(|p| p.cwd.clone()) else { return };
        let Some(key) = trust::folder_key(Path::new(&cwd)) else { return };
        let saved = trust::set(file.as_deref(), Path::new(&cwd), false);
        // Gli agenti si fermano anche se la risposta non si è potuta salvare.
        let same: Vec<PaneId> = self
            .panes
            .iter()
            .filter(|(_, p)| {
                p.chat().is_some_and(|c| !c.is_delegate()) && trust::folder_key(Path::new(&p.cwd)).as_ref() == Some(&key)
            })
            .map(|(id, _)| *id)
            .collect();
        for id in same {
            self.delegate_close_pane(id);
            if let Some(chat) = self.chat_mut(id) {
                chat.shut(now_ms());
                chat.start.trust = Trust::No;
                chat.view.menu.popup = None;
                let state = chat.state().map(str::to_string);
                self.set_state(id, state);
            }
        }
        if let Err(e) = saved {
            self.status_msg = fill("Non riesco a salvare la risposta: {}", &[&e.to_string()]);
        }
        self.update_title();
        self.relayout();
        self.invalidate();
    }

    /// Il modello in attesa passa nella conversazione prima del messaggio: se non esiste più lo
    /// dirà l'agente.
    pub(super) fn chat_apply_pending(&mut self, id: PaneId) {
        if let Some((model, effort)) = self.chat_mut(id).and_then(|c| c.start.pending.take()) {
            self.chat_use_model(id, model, effort);
        }
    }

    fn chat_use_model(&mut self, id: PaneId, model: String, effort: Option<String>) {
        self.chat_act(id, |c, now| c.set_model(&model, now));
        if let Some(effort) = effort {
            self.chat_act(id, |c, now| c.set_effort(&effort, now));
        }
    }

    /// L'agente ha dichiarato i modelli: si decide quello in attesa.
    pub(super) fn chat_resolve_preset(&mut self, id: PaneId) {
        let Some(chat) = self.panes.get(&id).and_then(PaneState::chat) else { return };
        let Some(declared) = options::declared(&chat.conversation, self.chat_catalog.get(&chat.engine)).cloned() else { return };
        let Some(chat) = self.chat_mut(id) else { return };
        if let Some((model, effort)) = resolve(&mut chat.start, chat.engine, Some(&declared)) {
            self.chat_use_model(id, model, effort);
        }
    }

    /// L'utente ha scelto da una tendina: il predefinito non serve più.
    pub(super) fn chat_drop_preset(&mut self, id: PaneId) {
        if let Some(chat) = self.chat_mut(id) {
            chat.start.pending = None;
            chat.start.notice = None;
        }
    }

    /// Ricorda le scelte di questa conversazione per le prossime del suo workspace.
    pub(super) fn chat_remember(&mut self, id: PaneId) {
        let Some(chat) = self.panes.get(&id).and_then(PaneState::chat) else { return };
        let conv = &chat.conversation;
        let (model, effort) = match &chat.start.pending {
            Some((m, e)) => (Some(m.clone()), e.clone()),
            None => (conv.model().map(str::to_string), conv.effort().map(str::to_string)),
        };
        let last = LastChat { engine: chat.engine, model, effort, mode: conv.mode() };
        let Some(i) = self.chat_tab(id) else { return };
        if self.tabs[i].settings.last_chat.as_ref() != Some(&last) {
            self.tabs[i].settings.last_chat = Some(last);
            self.save();
        }
    }

    /// Punto premuto sulla schermata, con il mouse o con `Invio`.
    pub(super) fn chat_start_press(&mut self, id: PaneId, target: Target) {
        match target {
            Target::Trust(yes) => self.chat_answer_trust(id, yes),
            Target::Setting(setting) => self.chat_start_options(id, setting),
            Target::Agent(engine) => self.chat_choose_engine(id, engine),
            Target::Recent(i) => self.chat_resume_known(id, i),
            Target::Project(ProjectTarget::Form) => {}
            Target::Project(target) => self.project_press(id, target),
        }
        self.invalidate();
    }

    fn chat_start_options(&mut self, id: PaneId, setting: Setting) {
        if let Some(chat) = self.chat_mut(id) {
            chat.view.start.set_anchor(Some(setting));
        }
        self.chat_open_options(id, setting);
    }

    fn chat_answer_trust(&mut self, id: PaneId, yes: bool) {
        let file = trust::path();
        let Some(cwd) = self.panes.get(&id).map(|p| p.cwd.clone()) else { return };
        if let Err(e) = trust::set(file.as_deref(), Path::new(&cwd), yes) {
            self.status_msg = fill("Non riesco a salvare la risposta: {}", &[&e.to_string()]);
            return;
        }
        // La stessa cartella può essere aperta in altre conversazioni.
        for p in self.panes.values_mut() {
            let trust = trust_of(file.as_deref(), &p.cwd);
            if let Some(chat) = p.chat_mut() {
                chat.start.trust = trust;
                chat.start.ask &= trust != Trust::Yes;
            }
        }
        if yes {
            self.chat_opened(id);
        }
    }

    fn chat_choose_engine(&mut self, id: PaneId, engine: Engine) {
        if !agent_chat::has_engine(engine) {
            return;
        }
        let Some(p) = self.panes.get_mut(&id) else { return };
        if p.chat_mut().is_some_and(|c| c.choose(engine)) {
            p.program = Program::Chat(engine);
            self.save();
            self.chat_opened(id);
        }
    }

    /// Riprende una delle «Ultime conversazioni» in questo pane: la chat salvata, se c'è, o il
    /// transcript. Se la sessione è già in un pane si va lì. Non avvia nulla.
    fn chat_resume_known(&mut self, id: PaneId, index: usize) {
        let Some(mut s) = self.chat_mut(id).and_then(|c| c.start.recent.get(index).cloned()) else { return };
        s.active_pid = sessions::claude_holder(&s.id);
        match self.session_pane(&s) {
            Some(other) => self.reveal(other),
            None => self.resume_session_here(id, &s),
        }
    }

    /// `Tab`, `Shift+Tab`, `Invio` ed `Esc` sulla schermata, con il campo vuoto. `true` se il tasto
    /// è suo.
    pub(super) fn chat_start_key(&mut self, id: PaneId, chord: Chord) -> bool {
        let Some(chat) = self.chat_mut(id) else { return false };
        // Sotto i messaggi la domanda si raggiunge anche con il testo rimasto nel campo.
        let busy = chat.view.start.full() && chat.view.composer.has_content();
        let start = &mut chat.view.start;
        // Con il modulo aperto i punti della schermata non si vedono.
        if start.form.is_some() || !start.shown() || chord.ctrl || chord.alt || chord.win || busy {
            start.blur();
            return false;
        }
        match chord.vk {
            VK_TAB => start.step_focus(chord.shift),
            VK_RETURN if !chord.shift => {
                let Some(target) = start.focus() else { return false };
                self.chat_start_press(id, target);
            }
            VK_ESCAPE => return start.blur(),
            vk => {
                // Scrivere toglie il punto scelto; i soli modificatori no.
                if !(0x10..=0x12).contains(&vk) {
                    start.blur();
                }
                return false;
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::chat::{ModelOption, PermissionMode, UserMessage};

    fn last(model: Option<&str>) -> LastChat {
        LastChat { engine: Engine::Claude, model: model.map(Into::into), effort: Some("high".into()), mode: PermissionMode::Plan }
    }

    fn declared(ids: &[&str]) -> AgentOptions {
        AgentOptions { models: ids.iter().map(|i| ModelOption { id: i.to_string(), ..Default::default() }).collect(), ..Default::default() }
    }

    fn detected(claude: bool, codex: bool) -> programs::Detected {
        let found = |ok: bool| if ok { programs::Found::InPath } else { programs::Found::Missing };
        programs::Detected {
            claude: found(claude),
            codex: found(codex),
            opencode: programs::Found::Missing,
            copilot: programs::Found::Missing,
            antigravity: programs::Found::Missing,
            git_bash: None,
            wsl: Vec::new(),
        }
    }

    #[test]
    fn predefiniti_dall_ultima_chat() {
        let (mut conv, mut start) = (Conversation::default(), Start::default());
        preset(&mut conv, &mut start, &last(Some("grande")));
        assert_eq!((conv.mode(), conv.model(), conv.effort()), (PermissionMode::Plan, None, None));
        assert_eq!(resolve(&mut start, Engine::Claude, None), None);
        assert!(start.pending.is_some(), "senza elenco si aspetta");
        let choice = resolve(&mut start, Engine::Claude, Some(&declared(&["grande"]))).unwrap();
        set_choice(&mut conv, choice);
        assert_eq!((conv.model(), conv.effort()), (Some("grande"), Some("high")));
        assert!(start.pending.is_none() && start.notice.is_none());
        let mut conv = Conversation::default();
        preset(&mut conv, &mut start, &last(None));
        assert_eq!((conv.effort(), start.pending.as_ref()), (Some("high"), None));
    }

    #[test]
    fn ultime_conversazioni_solo_di_claude_dalla_piu_recente() {
        let info = |agent, id: &str, modified| SessionInfo { agent, id: id.into(), title: id.into(), cwd: String::new(), modified, active_pid: None, path: Default::default() };
        let mut list: Vec<SessionInfo> = (0..7).map(|i| info(usage::Agent::Claude, &format!("c{i}"), i)).collect();
        list.push(info(usage::Agent::Codex, "x", 99));
        assert_eq!(recent_claude(&list).iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), ["c6", "c5", "c4", "c3", "c2"]);
    }

    #[test]
    fn un_modello_sparito_si_dice_e_non_si_usa() {
        let (mut conv, mut start) = (Conversation::default(), Start::default());
        preset(&mut conv, &mut start, &last(Some("vecchio")));
        assert_eq!(resolve(&mut start, Engine::Claude, Some(&declared(&["nuovo"]))), None);
        assert!(start.pending.is_none() && start.notice.as_deref().is_some_and(|n| n.contains("vecchio")));
        assert_eq!(conv.model(), None);
    }

    #[test]
    fn a_conversazione_cominciata_niente_predefiniti() {
        let (mut conv, mut start) = (Conversation::default(), Start::default());
        conv.send(UserMessage::text("ciao"), 1);
        preset(&mut conv, &mut start, &last(Some("grande")));
        assert_eq!((conv.mode(), start.pending), (PermissionMode::Ask, None));
    }

    #[test]
    fn compaiono_solo_gli_agenti_con_un_motore() {
        let chat = ChatPane::new(Engine::Claude);
        let det = detected(true, true);
        let d = data(&chat, r"W:\lavoro\acme", None, Some(&det));
        let list: Vec<_> = d.agents.iter().map(|a| (a.engine, a.selected, a.installed)).collect();
        assert_eq!(
            list,
            [
                (Engine::Claude, true, Installed::Yes),
                (Engine::Codex, false, Installed::Yes),
                (Engine::Copilot, false, Installed::No),
                (Engine::Opencode, false, Installed::No),
                (Engine::Antigravity, false, Installed::No),
            ]
        );
        assert_eq!((d.folder.as_str(), d.trust, d.model.as_str(), d.effort), ("acme", Trust::Unasked, "Predefinito", None));
        let chat = ChatPane::new(Engine::Codex);
        let d = data(&chat, r"W:\lavoro\acme", None, Some(&det));
        assert!(d.agents.iter().any(|a| a.engine == Engine::Codex && a.selected));
        assert!(d.agents.iter().any(|a| a.engine == Engine::Claude && !a.selected));
        let chat = ChatPane::new(Engine::Copilot);
        let d = data(&chat, r"W:\lavoro\acme", None, Some(&det));
        assert!(d.agents.iter().any(|a| a.engine == Engine::Copilot && a.selected));
        let chat = ChatPane::new(Engine::Opencode);
        let d = data(&chat, r"W:\lavoro\acme", None, Some(&det));
        assert!(d.agents.iter().any(|a| a.engine == Engine::Opencode && a.selected));
        let chat = ChatPane::new(Engine::Antigravity);
        let d = data(&chat, r"W:\lavoro\acme", None, Some(&det));
        assert!(d.agents.iter().any(|a| a.engine == Engine::Antigravity && a.selected));
    }

    #[test]
    fn ogni_agente_ha_il_suo_installato() {
        let claude_only = detected(true, false);
        assert_eq!(installed(Engine::Claude, Some(&claude_only)), Installed::Yes);
        assert_eq!(installed(Engine::Codex, Some(&claude_only)), Installed::No);
        let codex_only = detected(false, true);
        assert_eq!(installed(Engine::Claude, Some(&codex_only)), Installed::No);
        assert_eq!(installed(Engine::Codex, Some(&codex_only)), Installed::Yes);
        let opencode_only = programs::Detected { opencode: programs::Found::InPath, ..detected(false, false) };
        assert_eq!(installed(Engine::Opencode, Some(&opencode_only)), Installed::Yes);
        assert_eq!(installed(Engine::Claude, Some(&opencode_only)), Installed::No);
        let agy_only = programs::Detected { antigravity: programs::Found::At(r"C:\agy\bin\agy.exe".into()), ..detected(false, false) };
        assert_eq!(installed(Engine::Antigravity, Some(&agy_only)), Installed::Yes);
        assert_eq!(installed(Engine::Opencode, Some(&agy_only)), Installed::No);
        assert_eq!(installed(Engine::Antigravity, Some(&opencode_only)), Installed::No);
        let copilot_only = programs::Detected { copilot: programs::Found::InPath, ..detected(false, false) };
        assert_eq!(installed(Engine::Copilot, Some(&copilot_only)), Installed::Yes);
        assert_eq!(installed(Engine::Copilot, Some(&opencode_only)), Installed::No);
        assert_eq!(installed(Engine::Claude, None), Installed::Checking);
    }

    #[test]
    fn l_agente_di_partenza_e_quello_dell_ultima_chat() {
        let codex = LastChat { engine: Engine::Codex, ..last(None) };
        assert_eq!(start_engine(Some(&codex)), Engine::Codex);
        let opencode = LastChat { engine: Engine::Opencode, ..last(None) };
        assert_eq!(start_engine(Some(&opencode)), Engine::Opencode);
        let antigravity = LastChat { engine: Engine::Antigravity, ..last(None) };
        assert_eq!(start_engine(Some(&antigravity)), Engine::Antigravity);
        let copilot = LastChat { engine: Engine::Copilot, ..last(None) };
        assert_eq!(start_engine(Some(&copilot)), Engine::Copilot);
        assert_eq!(start_engine(None), Engine::Claude);
    }

    #[test]
    fn la_domanda_in_una_conversazione_cominciata() {
        let mut chat = ChatPane::new(Engine::Claude);
        assert_eq!(screen(&chat), Screen::Full);
        chat.conversation.send(UserMessage::text("ciao"), 1);
        assert_eq!(screen(&chat), Screen::None, "riaperta: finché non si prova a mandare niente domande");
        chat.start.ask = true;
        assert_eq!(screen(&chat), Screen::Banner);
        let d = data(&chat, r"W:\lavoro\acme", None, Some(&detected(true, true)));
        assert!(d.banner);
        chat.start.trust = Trust::Yes;
        assert_eq!(screen(&chat), Screen::None);
    }

    #[test]
    fn senza_fiducia_non_si_usa_l_agente() {
        let dir = std::env::temp_dir().join(format!("spritzer-may-start-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (file, cwd) = (dir.join("trust.json"), dir.display().to_string());
        assert!(!may_start(false, Some(&file), &cwd) && !may_start(false, None, &cwd));
        assert!(may_start(true, None, &cwd), "già acceso");
        trust::set(Some(&file), &dir, true).unwrap();
        assert!(may_start(false, Some(&file), &cwd));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn fiducia_di_una_cartella_non_verificabile() {
        assert_eq!(trust_of(None, ""), Trust::Unverifiable);
        assert_eq!(trust_of(None, &std::env::temp_dir().display().to_string()), Trust::Unasked);
    }
}
