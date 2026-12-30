//! Letture delle conversazioni fuori dal thread UI: messaggi salvati, transcript degli agenti,
//! sessione di un terminale. Il thread UI mette subito un segnaposto nel pane ([`App::chat_load`]) e
//! installa il risultato al risveglio ([`App::chat_jobs_arrived`]).
//!
//! Ogni lavoro ha un id, ricordato dal suo pane in [`PaneJob`]: se intanto il pane è stato chiuso o
//! ha cominciato altro, l'esito si scarta. Finché legge, il pane non manda niente
//! ([`App::chat_wait`]) e ciò che si scrive nel campo resta.

use super::App;
use super::chat_glue::{ChatPane, now_ms};
use super::chat_store_glue::session_events;
use super::env_glue::Restart;
use super::panes::{PaneBody, PaneState};
use crate::boundary::cli::statusline;
use crate::boundary::platform::os;
use crate::boundary::system::agent_chat;
use crate::boundary::system::chat_store::{self, ChatFile};
use crate::boundary::system::sessions::{self, Finder, SessionInfo};
use crate::boundary::ui::chat::composer::Composer;
use crate::control::input::{Wake, Waker};
use crate::control::workspace::Program;
use crate::entity::chat::{ChatEvent, Conversation, Draft, Engine, Recorded, UserMessage};
use crate::entity::i18n::{fill, tr};
use crate::entity::layout::PaneId;
use std::collections::{HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// Quanto si aspetta che i processi del terminale finiscano prima di tornare alla chat.
const EXIT_WAIT: Duration = Duration::from_secs(3);
const LOADING: &str = "Caricamento…";
pub(super) const GOING_BACK: &str = "Torno alla conversazione…";

/// Che cosa si sta facendo per un pane.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Task {
    /// Il pane è un segnaposto: si leggono i messaggi.
    Load,
    /// Terminale che torna conversazione: si cerca la sua sessione.
    Back,
    /// Si cerca la sessione con cui riavviare il terminale.
    Restart,
}

/// Lavoro in corso per un pane.
pub(super) struct PaneJob {
    id: u64,
    task: Task,
    /// Messaggio in coda che si stava riscrivendo, da rimettere a lettura finita.
    pub(super) edit: Option<UserMessage>,
    /// Il pane si riapre da `layout.json`, dove non c'è niente da cambiare.
    restored: bool,
}

impl PaneJob {
    pub(super) fn new(id: u64, task: Task) -> Self {
        Self { id, task, edit: None, restored: false }
    }
}

impl PaneState {
    /// Il lavoro `job` è ancora quello che il pane aspetta.
    pub(super) fn waits(&self, job: u64, task: Task) -> bool {
        self.job.as_ref().is_some_and(|j| j.id == job && j.task == task)
    }

    pub(super) fn doing(&self, task: Task) -> bool {
        self.job.as_ref().is_some_and(|j| j.task == task)
    }
}

/// Conversazione letta, pronta per il pane.
pub(super) struct Loaded {
    engine: Engine,
    file: ChatFile,
    conversation: Conversation,
    notice: Option<String>,
}

impl Loaded {
    fn new(engine: Engine, mut file: ChatFile, events: Vec<Recorded>, notice: Option<String>) -> Self {
        let (conversation, added) = Conversation::restore(events);
        file.hold(added);
        Self { engine, file, conversation, notice }
    }
}

/// Sessione trovata per un terminale che torna conversazione.
pub(super) struct Found {
    pub(super) session: Option<String>,
    pub(super) info: Option<SessionInfo>,
    /// File della cronologia.
    pub(super) transcript: Option<PathBuf>,
    /// Processi del terminale, da aspettare dopo averlo chiuso.
    pub(super) pids: Vec<u32>,
}

/// Esito di un lavoro.
pub(super) enum Done {
    Loaded { pane: PaneId, loaded: Box<Loaded> },
    Found { pane: PaneId, found: Box<Found> },
    Restart(Restart),
    Deleted { session: SessionInfo, result: std::io::Result<()> },
}

/// `/resume` aperto prima di avere l'elenco delle sessioni.
pub(super) struct ResumeWait {
    pub(super) pane: PaneId,
    pub(super) cwd: String,
    pub(super) query: String,
    pub(super) at: Instant,
}

/// Lavori in corso e finiti.
#[derive(Default)]
pub(super) struct ChatJobs {
    last: u64,
    done: Arc<Mutex<Vec<(u64, Done)>>>,
    /// Terminali da riavviare, uno per risveglio.
    pub(super) restarts: VecDeque<Restart>,
    /// Sessioni che si stanno eliminando ([`SessionInfo::key`]).
    pub(super) deleting: HashSet<String>,
    pub(super) resume: Option<ResumeWait>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl ChatJobs {
    /// Fa `work` in un thread e poi sveglia la UI con `wake`. Restituisce l'id del lavoro.
    pub(super) fn start(&mut self, waker: Waker, wake: Wake, work: impl FnOnce() -> Done + Send + 'static) -> u64 {
        self.last += 1;
        let (id, done) = (self.last, self.done.clone());
        let run = move || {
            let result = work();
            lock(&done).push((id, result));
            waker.wake(wake);
        };
        // Se il thread non parte il lavoro si fa qui: il pane non deve aspettare per sempre.
        let slot = Arc::new(Mutex::new(Some(run)));
        let mine = slot.clone();
        let spawned = std::thread::Builder::new().name("chat-load".into()).spawn(move || {
            let run = lock(&mine).take();
            if let Some(run) = run {
                run();
            }
        });
        if spawned.is_err() {
            let run = lock(&slot).take();
            if let Some(run) = run {
                run();
            }
        }
        id
    }

    fn take(&self) -> Vec<(u64, Done)> {
        std::mem::take(&mut *lock(&self.done))
    }
}

// ---------- letture (nel thread di lavoro) ----------

/// La conversazione salvata in `file`.
pub(super) fn read_saved(dir: Option<PathBuf>, file: &str, engine: Engine) -> Loaded {
    let (file, events) = ChatFile::open(dir, file, engine);
    Loaded::new(engine, file, events, None)
}

/// Una sessione dell'agente da aprire in conversazione.
pub(super) struct SessionRead {
    pub(super) engine: Engine,
    /// File dei messaggi, anche se non c'è ancora.
    pub(super) file: String,
    pub(super) session: SessionInfo,
    pub(super) title: String,
}

/// Messaggi con cui aprire la sessione: quelli salvati, se ne ha, più quelli scambiati nel terminale.
pub(super) fn read_session(dir: Option<PathBuf>, r: SessionRead) -> Loaded {
    let (engine, s) = (r.engine, r.session);
    let mut notice = None;
    let (history, cut) = agent_chat::history(engine, &s.path, &s.cwd).unwrap_or_else(|e| {
        notice = Some(fill("messaggi della sessione non letti: {}", &[&e.to_string()]));
        (Vec::new(), false)
    });
    let (mut file, mut events) = ChatFile::open(dir, &r.file, engine);
    if cut && events.is_empty() {
        notice = Some(tr("Sessione molto lunga: qui ci sono solo gli ultimi messaggi").to_string());
    }
    let new = session_events(&events, history, &s.id, r.title);
    file.append(new.clone());
    events.extend(new);
    if s.active_pid.is_some() {
        notice = Some(tr("La sessione è aperta in un terminale fuori da Spritzer: chiudila lì e riprova").to_string());
    }
    Loaded::new(engine, file, events, notice)
}

/// Un terminale chiuso che torna conversazione.
pub(super) struct BackRead {
    pub(super) engine: Engine,
    pub(super) cwd: String,
    pub(super) file: String,
    pub(super) session: Option<String>,
    pub(super) title: String,
    pub(super) transcript: Option<PathBuf>,
    pub(super) pids: Vec<u32>,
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

/// Aspetta la fine dei processi del terminale, poi legge i messaggi scambiati lì.
pub(super) fn read_back(dir: Option<PathBuf>, r: BackRead) -> Loaded {
    let gone = wait_exit(&r.pids);
    let mut notice = (!gone).then(|| tr("Il terminale non si è ancora chiuso: aspetta prima di scrivere").to_string());
    let history = r.transcript.map(|t| agent_chat::history(r.engine, &t, &r.cwd)).transpose().unwrap_or_else(|e| {
        notice = Some(fill("messaggi della sessione non letti: {}", &[&e.to_string()]));
        None
    });
    let history = history.map(|(h, _)| h).unwrap_or_default();
    let (mut file, mut events) = ChatFile::open(dir.clone(), &r.file, r.engine);
    if start_over(&events, &history, r.session.as_deref(), agent_chat::resumes(r.engine)) {
        let kept = choices(&events);
        drop(file);
        if let Some(d) = &dir {
            let _ = chat_store::remove(d, &r.file);
        }
        file = ChatFile::create(dir, r.engine);
        file.append(kept.clone());
        events = kept;
    } else if let Some(s) = &r.session {
        let new = session_events(&events, history, s, r.title);
        file.append(new.clone());
        events.extend(new);
    }
    Loaded::new(r.engine, file, events, notice)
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

/// Ciò che serve per sapere quale sessione sta usando un terminale (dopo un `/clear` non è più
/// quella di partenza).
pub(super) struct SessionQuery {
    pub(super) agent: &'static str,
    /// Legame scritto dalla statusLine o dagli hook (solo Claude Code).
    link: Option<PathBuf>,
    pub(super) pid: Option<u32>,
    /// Sessione con cui il terminale è partito.
    resume: Option<String>,
    pub(super) cwd: String,
    /// Avvio del terminale, in secondi Unix.
    since: i64,
    /// Sessioni di altri pane: quella trovata solo perché è la più recente non deve essere fra
    /// queste né di un altro processo. `None` = non importa.
    pub(super) held: Option<HashSet<String>>,
}

impl SessionQuery {
    /// Sessione e, se si conosce già, file della cronologia. `tree` sono i processi del terminale:
    /// vanno presi finché è vivo.
    pub(super) fn resolve(&self, finder: &mut Finder, tree: &[u32]) -> (Option<String>, Option<PathBuf>) {
        let claude = self.agent == Engine::Claude.id();
        let transcript = self.link.as_deref().and_then(statusline::pane_transcript);
        let linked = transcript.as_deref().and_then(Path::file_stem).map(|s| s.to_string_lossy().into_owned());
        let id = linked
            .or_else(|| if claude { sessions::claude_session_of(tree) } else { None })
            .or_else(|| self.resume.clone())
            // Agente nuovo già uscito: la sessione più recente della cartella, se non è di altri.
            .or_else(|| {
                finder.latest(self.agent, &self.cwd, self.since).filter(|s| {
                    self.held.as_ref().is_none_or(|h| !h.contains(s) && !(claude && sessions::claude_holder(s).is_some()))
                })
            });
        (id.filter(|s| sessions::valid_id(s)), transcript)
    }
}

/// Cerca la sessione del terminale e la sua scheda.
pub(super) fn find_terminal(q: &SessionQuery) -> Found {
    let tree = || q.pid.map(os::process_tree).unwrap_or_default();
    let mut finder = Finder::default();
    let (session, transcript) = q.resolve(&mut finder, &tree());
    let info = session.as_deref().and_then(|s| finder.find(q.agent, s, &q.cwd));
    let transcript = transcript.or_else(|| info.as_ref().map(|i| i.path.clone()));
    // Intanto l'agente può averne avviati altri.
    Found { session, info, transcript, pids: tree() }
}

// ---------- thread UI ----------

/// Che cosa mostrare in un pane mentre si leggono i suoi messaggi.
pub(super) struct Placeholder {
    pub(super) engine: Engine,
    pub(super) cwd: String,
    /// Programma da riaprire se l'app si chiude prima della fine.
    pub(super) program: Program,
    /// File dei messaggi, già quello giusto per `layout.json`.
    pub(super) file: String,
    /// Sessione e titolo, se si conoscono.
    pub(super) session: Option<(String, String)>,
    pub(super) composer: Composer,
    pub(super) edit: Option<UserMessage>,
    pub(super) restored: bool,
}

/// Conversazione del segnaposto: la sessione, così la si trova già, e una riga che dice di aspettare.
fn placeholder_events(session: Option<(String, String)>) -> Vec<Recorded> {
    let at = now_ms();
    let session = session.map(|(id, title)| ChatEvent::Session { id: Some(id), title: Some(title), version: None });
    let line = ChatEvent::TextDone { item: "loading".into(), text: Some(tr(LOADING).to_string()) };
    session.into_iter().chain([line]).map(|event| Recorded { at, event }).collect()
}

impl App {
    /// Mette nel pane `id` il segnaposto `p` e fa leggere la conversazione a `read`.
    pub(super) fn chat_load(&mut self, id: PaneId, p: Placeholder, read: impl FnOnce() -> Loaded + Send + 'static) {
        let work = move || Done::Loaded { pane: id, loaded: Box::new(read()) };
        let job = self.chat_jobs.start(self.win.waker(), Wake::Chat, work);
        let file = ChatFile::unread(chat_store::dir(), &p.file, p.engine);
        let mut chat = ChatPane::open(p.engine, file, placeholder_events(p.session));
        chat.view.composer = p.composer;
        let mut pane = PaneState::new(PaneBody::Chat(Box::new(chat)), p.program, p.cwd, None);
        pane.job = Some(PaneJob { edit: p.edit, restored: p.restored, ..PaneJob::new(job, Task::Load) });
        self.panes.insert(id, pane);
    }

    /// Nel pane `id` si stanno ancora leggendo i messaggi.
    pub(super) fn chat_loading(&self, id: PaneId) -> bool {
        self.panes.get(&id).is_some_and(|p| p.doing(Task::Load))
    }

    /// Come [`Self::chat_loading`], per un gesto che deve aspettare: lo dice nella barra di stato.
    pub(super) fn chat_wait(&mut self, id: PaneId) -> bool {
        let loading = self.chat_loading(id);
        if loading {
            self.status_msg = tr(LOADING).to_string();
            self.invalidate();
        }
        loading
    }

    /// Lavori finiti (`Wake::Chat` e `Wake::Sessions`).
    pub(super) fn chat_jobs_arrived(&mut self) {
        let mut save = false;
        for (job, done) in self.chat_jobs.take() {
            match done {
                Done::Loaded { pane, loaded } => save |= self.chat_install(job, pane, *loaded),
                Done::Found { pane, found } => self.terminal_found(job, pane, *found),
                Done::Restart(r) => self.env_restart_found(job, r),
                Done::Deleted { session, result } => self.session_deleted(&session, result),
            }
        }
        self.env_restart_step();
        if save {
            self.save();
        }
    }

    /// La conversazione letta prende il posto del segnaposto, con ciò che intanto si è scritto nel
    /// campo. `true` se il layout va salvato.
    fn chat_install(&mut self, job: u64, id: PaneId, l: Loaded) -> bool {
        // Pane chiuso, o che intanto legge altro.
        let Some(p) = self.panes.get_mut(&id).filter(|p| p.waits(job, Task::Load)) else { return false };
        let (edit, restored) = p.job.take().map_or((None, false), |j| (j.edit, j.restored));
        let Some(old) = p.chat_mut() else { return false };
        let composer = std::mem::take(&mut old.view.composer);
        let moved = old.file.id() != l.file.id();
        let mut chat = ChatPane::open(l.engine, l.file, Vec::new());
        chat.conversation = l.conversation;
        self.chat_keep_restored(id, Draft { text: String::new(), edit });
        self.chat_restore_draft(id, &mut chat);
        chat.view.composer = composer;
        // Lo stato di prima si vede subito, ma non suona: non è successo adesso.
        let state = chat.state().map(str::to_string);
        if let Some(p) = self.panes.get_mut(&id) {
            p.body = PaneBody::Chat(Box::new(chat));
            p.program = Program::Chat(l.engine);
            p.state = state;
        }
        if let Some(n) = l.notice {
            self.status_msg = n;
        } else if self.status_msg == tr(LOADING) || self.status_msg == tr(GOING_BACK) {
            self.status_msg.clear();
        }
        self.chat_menu_forget(id);
        self.relayout();
        self.update_title();
        self.chat_draft_later();
        self.chat_monk_cost_refresh(id);
        self.invalidate();
        !restored || moved
    }

    /// Che cosa cercare per sapere quale sessione di `agent` sta usando il terminale `id`.
    pub(super) fn session_query(&self, id: PaneId, agent: &'static str) -> Option<SessionQuery> {
        let p = self.panes.get(&id)?;
        let link = if agent == Engine::Claude.id() { statusline::pane_session_file(&self.win.id().to_string(), &id.0.to_string()) } else { None };
        let resume = match &p.program {
            Program::Resume { agent: a, id, fork: false } if a == agent && !id.is_empty() => Some(id.clone()),
            _ => None,
        };
        let since = sessions::now_secs() - p.started.elapsed().as_secs() as i64 - 5;
        Some(SessionQuery { agent, link, pid: p.pid(), resume, cwd: p.cwd.clone(), since, held: None })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::boundary::system::usage::Agent;
    use crate::entity::chat::{EntryKind, PermissionMode, TurnEnd};

    fn at(event: ChatEvent) -> Recorded {
        Recorded { at: now_ms(), event }
    }

    fn user() -> Recorded {
        at(ChatEvent::User { message: UserMessage::text("ciao") })
    }

    fn session(id: &str) -> Recorded {
        at(ChatEvent::Session { id: Some(id.into()), title: None, version: None })
    }

    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("spritzer-chat-load-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn query(agent: &'static str, link: Option<PathBuf>, resume: Option<&str>) -> SessionQuery {
        SessionQuery { agent, link, pid: None, resume: resume.map(Into::into), cwd: String::new(), since: i64::MAX, held: None }
    }

    #[test]
    fn si_ricomincia_solo_se_non_c_e_niente_da_riprendere() {
        let warm = [session("s")];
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
        assert_eq!(choices(&[session("s"), chosen.clone()]), vec![chosen]);
    }

    /// Il lavoro si fa altrove e l'esito aspetta, con il suo id, il thread UI.
    #[test]
    fn i_lavori_finiti_si_prendono_una_volta() {
        let (tx, rx) = std::sync::mpsc::channel();
        let tx = Mutex::new(tx);
        let waker = Waker::new(move |w| {
            let _ = lock(&tx).send(w);
        });
        let mut jobs = ChatJobs::default();
        let ui = std::thread::current().id();
        let load = move |n: u32| {
            assert_ne!(std::thread::current().id(), ui);
            Done::Loaded { pane: PaneId(n), loaded: Box::new(read_saved(None, "1-2", Engine::Claude)) }
        };
        let first = jobs.start(waker.clone(), Wake::Chat, move || load(1));
        let second = jobs.start(waker, Wake::Sessions, move || load(2));
        assert_ne!(first, second);
        let woken = [rx.recv().unwrap(), rx.recv().unwrap()];
        assert_eq!(woken.iter().filter(|w| **w == Wake::Chat).count(), 1);
        let mut got: Vec<(u64, u32)> = jobs.take().into_iter().filter_map(|(id, d)| if let Done::Loaded { pane, .. } = d { Some((id, pane.0)) } else { None }).collect();
        got.sort();
        assert_eq!(got, [(first, 1), (second, 2)]);
        assert!(jobs.take().is_empty());
    }

    /// L'esito di un lavoro vecchio, o di un altro tipo, non riguarda più il pane.
    #[test]
    fn un_esito_superato_si_scarta() {
        let chat = ChatPane::new(Engine::Claude);
        let mut p = PaneState::new(PaneBody::Chat(Box::new(chat)), Program::Chat(Engine::Claude), String::new(), None);
        assert!(!p.waits(1, Task::Load) && !p.doing(Task::Load));
        p.job = Some(PaneJob::new(2, Task::Load));
        assert!(p.waits(2, Task::Load) && p.doing(Task::Load));
        assert!(!p.waits(1, Task::Load) && !p.waits(2, Task::Back));
    }

    #[test]
    fn il_segnaposto_ha_gia_la_sessione_e_non_e_al_lavoro() {
        let c = ChatPane::open(Engine::Claude, ChatFile::default(), placeholder_events(Some(("s-1".into(), "Titolo".into()))));
        assert_eq!((c.conversation.session(), c.name(None).as_str(), c.state()), (Some("s-1"), "Titolo", None));
        assert!(!c.at_work());
        assert!(matches!(&c.conversation.entries()[0].kind, EntryKind::Text { text, done: true, .. } if text == tr(LOADING)));
    }

    /// Chat, terminale e di nuovo chat: i messaggi salvati non si perdono e il turno si chiude.
    #[test]
    fn i_messaggi_salvati_tornano_da_ogni_strada() {
        let dir = temp("salvati");
        let mut f = ChatFile::create(Some(dir.clone()), Engine::Codex);
        let id = f.id().unwrap().to_string();
        f.append([session("s-1"), user(), at(ChatEvent::TurnEnded { end: TurnEnd::Completed })]);
        f.flush().unwrap();
        drop(f);
        let texts = |l: &Loaded| l.conversation.sent_texts().iter().map(|t| t.to_string()).collect::<Vec<_>>();
        let l = read_saved(Some(dir.clone()), &id, Engine::Codex);
        assert_eq!((texts(&l), l.file.id(), l.notice.is_none()), (vec!["ciao".to_string()], Some(id.as_str()), true));
        let info = SessionInfo { agent: Agent::Codex, id: "s-1".into(), title: "T".into(), cwd: String::new(), modified: 0, active_pid: Some(1), path: PathBuf::new() };
        let l = read_session(Some(dir.clone()), SessionRead { engine: Engine::Codex, file: id.clone(), session: info, title: "T".into() });
        assert_eq!((texts(&l).len(), l.conversation.session()), (1, Some("s-1")));
        assert!(l.notice.is_some(), "aperta altrove");
        let back = |file: String, session: Option<&str>| BackRead { engine: Engine::Codex, cwd: String::new(), file, session: session.map(Into::into), title: String::new(), transcript: None, pids: Vec::new() };
        let l = read_back(Some(dir.clone()), back(id.clone(), Some("s-2")));
        assert_eq!((texts(&l).len(), l.conversation.session(), l.file.id()), (1, Some("s-2"), Some(id.as_str())));
        // Mai usata: si ricomincia con un file nuovo.
        let l = read_back(Some(dir.clone()), back("1-2".into(), None));
        assert!(l.conversation.entries().is_empty() && l.file.id().is_some_and(|f| f != "1-2"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn la_sessione_del_terminale_dal_legame_poi_dalla_ripresa() {
        let dir = temp("sessione");
        let (link, transcript) = (dir.join("1-1.txt"), dir.join("ab-12.jsonl"));
        std::fs::write(&transcript, "").unwrap();
        std::fs::write(&link, transcript.display().to_string()).unwrap();
        let mut finder = Finder::default();
        let q = query("claude", Some(link), Some("cd-34"));
        assert_eq!(q.resolve(&mut finder, &[]), (Some("ab-12".into()), Some(transcript)));
        assert_eq!(query("codex", None, Some("cd-34")).resolve(&mut finder, &[]), (Some("cd-34".into()), None));
        assert_eq!(query("codex", None, Some("x\" & calc")).resolve(&mut finder, &[]).0, None, "non finisce in una riga di comando");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn senza_processi_non_si_aspetta() {
        let start = Instant::now();
        assert!(wait_exit(&[]) && wait_exit(&[u32::MAX - 2]));
        assert!(start.elapsed() < EXIT_WAIT);
    }
}
