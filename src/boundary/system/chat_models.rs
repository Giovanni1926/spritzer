//! Modelli e comandi di ogni agente già pronti all'avvio: gli ultimi conosciuti si leggono dal disco
//! (`chat-models.json` e `chat-commands.json` in `%LOCALAPPDATA%\spritzer`) e intanto, su thread a parte, lo si chiede di nuovo
//! agli agenti installati. Ogni agente si chiude appena ha risposto.
//!
//! Gli agenti partono in una cartella vuota di Spritzer, non in un progetto: lì non c'è niente da
//! eseguire, quindi non serve la fiducia dell'utente. Se la cartella non è vuota non parte nulla.

use super::agent_chat::{self, ChatInbox, StartOptions, fake};
use super::programs;
use crate::control::input::{Wake, Waker};
use crate::entity::chat::options::Catalog;
use crate::entity::chat::{AgentOptions, ChatEvent, Engine, SlashCommand};
use serde::{Serialize, de::DeserializeOwned};
use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

/// Agenti interrogati insieme.
const TOGETHER: usize = 2;
/// Attesa della risposta di un agente.
const ANSWER: Duration = Duration::from_secs(40);
/// Attesa del rilevamento degli agenti installati.
const DETECTION: Duration = Duration::from_secs(60);
/// Attesa di ciò che manca dopo il primo elenco (i comandi, o i modelli se il primo era vuoto).
const REST: Duration = Duration::from_millis(1500);
const POLL: Duration = Duration::from_millis(50);

/// Comandi e skill che ogni agente ha fuori da un progetto.
pub type Commands = HashMap<Engine, Vec<SlashCommand>>;

/// Ciò che ha detto un agente.
#[derive(Clone, Debug, PartialEq)]
pub struct Answer {
    pub engine: Engine,
    pub options: AgentOptions,
    pub commands: Vec<SlashCommand>,
}

fn folder() -> Option<PathBuf> {
    let base = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).filter(|p| p.is_absolute())?;
    Some(base.join("spritzer"))
}

pub fn path() -> Option<PathBuf> {
    Some(folder()?.join("chat-models.json"))
}

pub fn commands_path() -> Option<PathBuf> {
    Some(folder()?.join("chat-commands.json"))
}

/// Ultimi elenchi salvati; vuoto se il file manca o è rovinato.
pub fn load<T: DeserializeOwned + Default>(file: Option<&Path>) -> T {
    file.and_then(|f| std::fs::read(f).ok()).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

/// Modelli salvati, senza gli agenti che non ne dichiarano.
pub fn load_catalog(file: Option<&Path>) -> Catalog {
    let mut catalog: Catalog = load(file);
    catalog.retain(|_, o| !o.models.is_empty());
    catalog
}

pub fn save<T: Serialize>(file: Option<&Path>, catalog: &T) -> io::Result<()> {
    let file = file.ok_or_else(|| io::Error::other("LOCALAPPDATA"))?;
    if let Some(parent) = file.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = file.with_extension(format!("{}.tmp", std::process::id()));
    std::fs::write(&tmp, serde_json::to_vec(catalog).map_err(io::Error::other)?)?;
    std::fs::rename(tmp, file)
}

/// Letture in corso.
#[derive(Default)]
pub struct Refresh {
    found: Arc<Mutex<Vec<Answer>>>,
    left: Arc<AtomicUsize>,
    /// La fine è già stata annunciata ([`Refresh::finished`]).
    told: AtomicBool,
}

impl Refresh {
    /// Chiede i modelli a tutti gli agenti di `list` (con la loro riga di comando). La UI si
    /// sveglia (`Wake::Chat`) a ogni elenco arrivato.
    pub fn start(list: Vec<(Engine, String)>, waker: Waker) -> Self {
        let this = Self::default();
        // Con l'agente finto delle prove gli elenchi non sono quelli veri.
        let Some(cwd) = folder().map(|f| f.join("models")).filter(|_| std::env::var_os(fake::ENV_FILE).is_none()) else { return this };
        this.left.store(list.len(), Ordering::Relaxed);
        let queue = Arc::new(Mutex::new(list));
        for _ in 0..TOGETHER {
            let (queue, found, left, waker, cwd) = (queue.clone(), this.found.clone(), this.left.clone(), waker.clone(), cwd.clone());
            let work = move || {
                loop {
                    let next = queue.lock().unwrap_or_else(PoisonError::into_inner).pop();
                    let Some((engine, command)) = next else { return };
                    if installed(engine)
                        && let Some(answer) = ask(engine, command, &cwd)
                    {
                        found.lock().unwrap_or_else(PoisonError::into_inner).push(answer);
                    }
                    left.fetch_sub(1, Ordering::Relaxed);
                    waker.wake(Wake::Chat);
                }
            };
            let _ = std::thread::Builder::new().name("chat-models".into()).stack_size(256 << 10).spawn(work);
        }
        this
    }

    /// Elenchi arrivati dall'ultima volta.
    pub fn take(&self) -> Vec<Answer> {
        std::mem::take(&mut *self.found.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// `true` una volta sola, quando tutti hanno risposto.
    pub fn finished(&self) -> bool {
        !self.busy() && !self.told.swap(true, Ordering::Relaxed)
    }

    /// Qualche agente deve ancora rispondere.
    pub fn busy(&self) -> bool {
        self.left.load(Ordering::Relaxed) > 0
    }
}

fn installed(engine: Engine) -> bool {
    let until = Instant::now() + DETECTION;
    loop {
        if let Some(d) = programs::detected() {
            return d.of(engine).ok();
        }
        if Instant::now() > until {
            return false;
        }
        std::thread::sleep(POLL);
    }
}

fn is_empty(dir: &Path) -> bool {
    std::fs::read_dir(dir).is_ok_and(|mut d| d.next().is_none())
}

/// Crea la cartella se manca e dice se è vuota: è lo schema delle cartelle degli agenti di
/// Spritzer (`models` per gli elenchi, `smallmonk` per l'analista).
fn ensure_empty(dir: &Path) -> bool {
    std::fs::create_dir_all(dir).is_ok() && is_empty(dir)
}

/// Cartella vuota di Spritzer per un agente (`%LOCALAPPDATA%\spritzer\<name>`): la crea se manca
/// e restituisce `Err` con il motivo se manca la base o se contiene già qualcosa.
pub fn empty_folder(name: &str) -> Result<PathBuf, String> {
    let base = folder().ok_or_else(|| "LOCALAPPDATA non impostato".to_string())?;
    let dir = base.join(name);
    if !ensure_empty(&dir) {
        return Err(format!("la cartella {} non è vuota o non si riesce a creare", dir.display()));
    }
    Ok(dir)
}

/// `true` se la cartella esiste ed è vuota (vedi [`empty_folder`]).
pub(super) fn is_empty_dir(dir: &Path) -> bool {
    is_empty(dir)
}

/// Avvia l'agente nella cartella vuota `cwd` e lo chiude appena dichiara modelli e comandi.
fn ask(engine: Engine, command: String, cwd: &Path) -> Option<Answer> {
    if !ensure_empty(cwd) {
        return None;
    }
    let inbox = Arc::new(ChatInbox::new(Waker::default()));
    let options = StartOptions { command, cwd: cwd.to_path_buf(), trusted: true, ..Default::default() };
    // Un job suo: se Spritzer si chiude a metà lettura l'agente non resta acceso.
    let job = crate::boundary::platform::pty::Job::new().ok();
    let session = agent_chat::open(0, engine, &options, job.as_ref(), inbox.clone()).ok()?;
    let mut until = Instant::now() + ANSWER;
    let (mut found, mut listed): (Option<AgentOptions>, Option<Vec<SlashCommand>>) = (None, None);
    'wait: while Instant::now() < until {
        for (_, event) in inbox.drain() {
            match event {
                ChatEvent::Options { options } => {
                    // Il resto arriva insieme o quasi: non si aspetta oltre.
                    until = until.min(Instant::now() + REST);
                    found = Some(options);
                }
                ChatEvent::Commands { commands } => listed = Some(commands),
                ChatEvent::Exited { .. } => break 'wait,
                _ => {}
            }
        }
        if found.as_ref().is_some_and(|o| !o.models.is_empty()) && listed.is_some() {
            break;
        }
        std::thread::sleep(POLL);
    }
    session.finish();
    Some(Answer { engine, options: found?, commands: listed.unwrap_or_default() })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::chat::ModelOption;

    #[test]
    fn the_lists_survive_a_restart() {
        let dir = std::env::temp_dir().join(format!("spritzer-models-{}", std::process::id()));
        let file = dir.join("dati").join("chat-models.json");
        assert!(load_catalog(Some(&file)).is_empty());
        let models = vec![ModelOption { id: "opus".into(), name: "Opus".into(), ..Default::default() }];
        let mut catalog = Catalog::default();
        catalog.insert(Engine::Claude, AgentOptions { models, ..Default::default() });
        catalog.insert(Engine::Codex, AgentOptions::default());
        save(Some(&file), &catalog).unwrap();
        let back = load_catalog(Some(&file));
        assert_eq!(back.get(&Engine::Claude), catalog.get(&Engine::Claude));
        assert!(!back.contains_key(&Engine::Codex), "un elenco vuoto non serve");
        std::fs::write(&file, "{rotto").unwrap();
        assert!(load_catalog(Some(&file)).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Lettura vera, con gli agenti installati su questo computer.
    #[test]
    #[ignore = "avvia gli agenti installati"]
    fn every_installed_agent_answers() {
        let config = crate::entity::config::Config::default();
        programs::start_detection(&config);
        let commands = [&config.claude_command, &config.codex_command, &config.copilot_command, &config.opencode_command, &config.antigravity_command];
        let list = Engine::ALL.into_iter().zip(commands).map(|(e, c)| (e, c.clone())).collect();
        let at = Instant::now();
        let r = Refresh::start(list, Waker::default());
        while r.busy() && at.elapsed() < Duration::from_secs(90) {
            for a in r.take() {
                println!("{:>5.1} s  {}: {} modelli, {} comandi", at.elapsed().as_secs_f32(), a.engine.id(), a.options.models.len(), a.commands.len());
            }
            std::thread::sleep(POLL);
        }
        println!("{:>5.1} s  fine, in coda {}", at.elapsed().as_secs_f32(), r.take().len());
        assert!(!r.busy() && r.finished() && !r.finished());
        assert!(is_empty(&folder().unwrap().join("models")), "gli agenti non lasciano file");
    }

    #[test]
    fn nothing_starts_in_a_folder_with_files() {
        let dir = std::env::temp_dir().join(format!("spritzer-models-full-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("CLAUDE.md"), "x").unwrap();
        assert!(ask(Engine::Claude, "claude".into(), &dir).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Stesso schema della cartella vuota: una cartella creata da zero è vuota, con un file no.
    #[test]
    fn empty_folder_schema() {
        let dir = std::env::temp_dir().join(format!("spritzer-models-empty-{}", std::process::id())).join("dati");
        let _ = std::fs::remove_dir_all(&dir);
        assert!(ensure_empty(&dir));
        assert!(is_empty_dir(&dir));
        std::fs::write(dir.join("x"), "x").unwrap();
        assert!(!is_empty(&dir));
        assert!(!ensure_empty(&dir));
        assert!(!is_empty_dir(&dir));
        let _ = std::fs::remove_dir_all(dir.parent().unwrap());
    }
}
