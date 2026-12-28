//! Thread del modello: caricamento pigro, risposte in memoria, scarico quando non serve.
//!
//! Come il controllo ortografico ([`crate::boundary::system::spell`]) non fa mai aspettare la
//! finestra: [`ProseModel`] risponde con quello che sa già, segna quello che manca e
//! [`ProseModel::flush`] lo chiede al thread, che avvisa quando le risposte ci sono. Conta solo
//! l'ultima analisi: le richieste di quella prima non ancora servite si scartano.
//!
//! Il modello si carica alla prima richiesta e si libera dopo [`IDLE`] senza lavoro; le risposte
//! restano, finché il modello è lo stesso.

use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::fs;
use std::hash::Hash;
use std::io::Read;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime};

use super::models::{self, Failure, Item};
use crate::boundary::platform::os::set_low_priority;
use crate::entity::i18n::{fill, tr};
use crate::entity::nli::encoder::Scratch;
use crate::entity::nli::model::Model;
use crate::entity::nli::profile::Profile;
use crate::entity::nli::{Judgement, ModelState, Quality};
use crate::entity::prompt::prose::Answer;

/// Dopo questo tempo senza richieste il modello si libera.
const IDLE: Duration = Duration::from_secs(60);
/// Ogni quanto si avvisa la finestra durante un lavoro lungo.
const REPORT: Duration = Duration::from_millis(250);
/// Ogni quanto si avvisa la finestra durante il download.
const PROGRESS: Duration = Duration::from_millis(100);
/// Coppie calcolate insieme: più sono, meno costa ognuna, ma più si aspetta per scartare il lavoro
/// vecchio.
const BATCH: usize = 4;
/// Risposte tenute in memoria: oltre, si dimenticano quelle non usate da più tempo.
const MAX_ANSWERS: usize = 2_000;
/// Pesi più grandi di così non sono di un modello previsto.
const MAX_WEIGHTS: u64 = 1 << 30;

/// Cosa chiedere al thread. Una coppia sta sempre in ordine alfabetico: il confronto vale nei due
/// versi.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Ask {
    Pair(String, String),
    Quality(String),
}

/// Risposte con un tetto: due mezze memorie, quella vecchia si butta quando la nuova è piena.
struct Memory<K, V> {
    fresh: HashMap<K, V>,
    old: HashMap<K, V>,
}

impl<K, V> Default for Memory<K, V> {
    fn default() -> Self {
        Self { fresh: HashMap::new(), old: HashMap::new() }
    }
}

impl<K: Hash + Eq, V: Copy> Memory<K, V> {
    fn get(&mut self, key: &K) -> Option<V> {
        if let Some(v) = self.fresh.get(key) {
            return Some(*v);
        }
        let (key, v) = self.old.remove_entry(key)?;
        self.put(key, v);
        Some(v)
    }

    fn put(&mut self, key: K, value: V) {
        if self.fresh.len() >= MAX_ANSWERS / 2 {
            self.old = std::mem::take(&mut self.fresh);
        }
        self.fresh.insert(key, value);
    }
}

/// Segno di un file: dimensione e data.
type Stamp = (u64, Option<SystemTime>);

/// Cartella del modello in uso, con quello che si legge senza caricare i pesi.
struct Source {
    dir: PathBuf,
    /// Le risposte valgono finché i file sono questi.
    identity: [Stamp; 4],
    profile: Arc<Profile>,
    bytes: u64,
    /// Se c'è la testa che giudica una frase sola; `None` finché nessuno l'ha chiesto.
    quality: Option<bool>,
}

impl Source {
    fn open(dir: &Path) -> Result<Self, String> {
        let stamp = |name: &str| fs::metadata(dir.join(name)).ok().filter(|m| m.is_file()).map(|m| (m.len(), m.modified().ok()));
        let need = |name: &str| stamp(name).ok_or_else(|| fill("In {} manca {}", &[&dir.display().to_string(), name]));
        let profile_stamp = stamp(models::PROFILE);
        let identity = [need(models::WEIGHTS)?, need(models::CONFIG)?, need(models::TOKENIZER)?, profile_stamp.unwrap_or_default()];
        if identity[0].0 > MAX_WEIGHTS {
            return Err(fill("{} è troppo grande", &[models::WEIGHTS]));
        }
        // Senza profilo valgono i valori predefiniti; uno scritto male si dice, non si indovina.
        let profile = match profile_stamp {
            Some(_) => read_text(dir, models::PROFILE).and_then(|t| Profile::parse(&t).map_err(|e| fill("model.json non valido ({})", &[&e])))?,
            None => Profile::default(),
        };
        Ok(Self { dir: dir.to_path_buf(), bytes: identity.iter().map(|s| s.0).sum(), identity, profile: Arc::new(profile), quality: None })
    }
}

fn read_text(dir: &Path, name: &str) -> Result<String, String> {
    fs::read_to_string(dir.join(name)).map_err(|e| fill("Non riesco a leggere {} ({})", &[name, &e.to_string()]))
}

/// `true` se i pesi hanno la seconda testa: si guarda solo l'intestazione.
fn has_quality_head(dir: &Path) -> bool {
    let header = || -> std::io::Result<Vec<u8>> {
        let mut file = fs::File::open(dir.join(models::WEIGHTS))?;
        let mut len = [0u8; 8];
        file.read_exact(&mut len)?;
        let mut header = Vec::new();
        file.take(u64::from_le_bytes(len).min(1 << 20)).read_to_end(&mut header)?;
        Ok(header)
    };
    header().is_ok_and(|h| String::from_utf8_lossy(&h).contains("\"head_prompt.weight\""))
}

struct Progress {
    done: u64,
    total: u64,
    cancel: Arc<AtomicBool>,
}

#[derive(Default)]
struct Shared {
    source: Option<Source>,
    /// La sorgente è la cartella scelta in `config.toml`, non quella scaricata.
    local: bool,
    /// La sorgente c'è ma non si legge.
    failed: Option<String>,
    download: Option<Progress>,
    download_failed: Option<String>,
    /// Cambia con la sorgente: un lavoro cominciato con un altro numero si butta.
    epoch: u64,
    /// Numero del thread in servizio; un thread con un altro numero finisce.
    worker: Option<u64>,
    workers: u64,
    queue: VecDeque<Ask>,
    pairs: Memory<(String, String), Judgement>,
    quality: Memory<String, Quality>,
    /// Risposte o file nuovi non ancora ritirati.
    news: bool,
    /// Copie dei pesi in memoria: una, o due per un momento se un thread finisce mentre un altro
    /// comincia.
    loaded: usize,
}

impl Shared {
    /// Passa alla sorgente letta da disco. Se è la stessa di prima le risposte restano.
    fn set(&mut self, opened: Option<Result<Source, String>>, local: bool) {
        let same = |new: &Source| self.failed.is_none() && self.source.as_ref().is_some_and(|s| s.dir == new.dir && s.identity == new.identity);
        let nothing = opened.is_none() && self.source.is_none() && self.failed.is_none();
        if nothing || matches!(&opened, Some(Ok(new)) if same(new)) {
            self.local = local;
            return;
        }
        self.local = local;
        (self.source, self.failed) = match opened {
            Some(Ok(source)) => (Some(source), None),
            Some(Err(why)) => (None, Some(why)),
            None => (None, None),
        };
        self.epoch += 1;
        self.forget();
        self.news = true;
    }

    fn forget(&mut self) {
        self.queue.clear();
        self.pairs = Memory::default();
        self.quality = Memory::default();
    }

    /// Prossimo gruppo di richieste dello stesso tipo, senza quelle che nel frattempo hanno già
    /// una risposta.
    fn take_job(&mut self) -> Option<Job> {
        let source = self.source.as_ref()?;
        let mut job = Job { epoch: self.epoch, dir: source.dir.clone(), profile: source.profile.clone(), pairs: Vec::new(), texts: Vec::new() };
        let no_quality = source.quality == Some(false);
        while job.pairs.len() + job.texts.len() < BATCH {
            match self.queue.front() {
                Some(Ask::Pair(..)) if !job.texts.is_empty() => break,
                Some(Ask::Quality(_)) if !job.pairs.is_empty() => break,
                _ => {}
            }
            match self.queue.pop_front() {
                None => break,
                Some(Ask::Pair(a, b)) => {
                    let key = (a, b);
                    if self.pairs.get(&key).is_none() {
                        job.pairs.push(key);
                    }
                }
                Some(Ask::Quality(text)) => {
                    if !no_quality && self.quality.get(&text).is_none() {
                        job.texts.push(text);
                    }
                }
            }
        }
        (!job.pairs.is_empty() || !job.texts.is_empty()).then_some(job)
    }
}

/// Gruppo di richieste con la sorgente con cui vanno servite: o coppie o frasi sole.
struct Job {
    epoch: u64,
    dir: PathBuf,
    profile: Arc<Profile>,
    pairs: Vec<(String, String)>,
    texts: Vec<String>,
}

struct Hub {
    shared: Mutex<Shared>,
    ring: Condvar,
    idle: Duration,
}

impl Hub {
    fn lock(&self) -> MutexGuard<'_, Shared> {
        self.shared.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// Dove sta e da dove arriva il modello scaricato.
#[derive(Clone)]
struct Place {
    dir: Option<PathBuf>,
    base_url: String,
    files: Vec<Item>,
    /// Cartelle dei modelli delle versioni di prima.
    previous: Vec<PathBuf>,
}

impl Place {
    /// Il modello scaricato, se c'è per intero; altrimenti quello di una versione di prima.
    fn open(&self) -> Option<Result<Source, String>> {
        let dir = self.dir.as_deref()?;
        if models::installed(dir, &self.files).is_some() {
            return Some(Source::open(dir));
        }
        self.previous.iter().filter(|d| models::complete(d)).find_map(|d| Source::open(d).ok()).map(Ok)
    }

    /// Toglie i modelli delle versioni di prima. Se uno non si riesce, pazienza: non si usa più.
    fn drop_previous(&self) {
        for dir in &self.previous {
            let _ = models::delete(dir, models::FILES);
        }
    }
}

/// Richieste senza risposta dell'analisi in corso.
#[derive(Default)]
struct Round {
    asks: Vec<Ask>,
    /// L'analisi ha chiesto qualcosa dall'ultimo [`ProseModel::flush`].
    asked: bool,
}

/// Modello con memoria e calcolo in sottofondo. Appena creato non guarda il disco e risponde
/// [`Answer::Missing`]: comincia da [`ProseModel::set_source`].
pub struct ProseModel {
    hub: Arc<Hub>,
    round: RefCell<Round>,
    place: Place,
}

impl Default for ProseModel {
    fn default() -> Self {
        let previous = models::PREVIOUS.iter().filter_map(|name| models::dir(name)).collect();
        Self::at(Place { dir: models::dir(models::NAME), base_url: models::BASE_URL.into(), files: models::FILES.to_vec(), previous }, IDLE)
    }
}

impl Drop for ProseModel {
    fn drop(&mut self) {
        self.cancel_download();
        self.unload();
    }
}

impl ProseModel {
    pub fn new() -> Self {
        Self::default()
    }

    fn at(place: Place, idle: Duration) -> Self {
        Self { hub: Arc::new(Hub { shared: Mutex::default(), ring: Condvar::new(), idle }), round: RefCell::default(), place }
    }

    /// Sceglie il modello: la cartella di `prompt_nli_dir`, oppure quello scaricato. Legge solo
    /// `model.json` e le date dei file. Da chiamare all'accensione della funzione e quando cambia
    /// la configurazione; con la stessa cartella e gli stessi file non succede niente.
    pub fn set_source(&mut self, dir: Option<PathBuf>) {
        let local = dir.filter(|d| !d.as_os_str().is_empty());
        let opened = match &local {
            Some(dir) => Some(Source::open(dir)),
            None => self.place.open(),
        };
        let mut shared = self.hub.lock();
        if local.is_some() {
            shared.download_failed = None;
        }
        shared.set(opened, local.is_some());
        drop(shared);
        self.hub.ring.notify_all();
    }

    /// Stato da mostrare nelle impostazioni.
    pub fn state(&self) -> ModelState {
        let s = self.hub.lock();
        if let Some(d) = &s.download {
            return ModelState::Downloading { done: d.done, total: d.total };
        }
        if let Some(why) = s.download_failed.as_ref().or(s.failed.as_ref()) {
            return ModelState::Failed(why.clone());
        }
        match &s.source {
            Some(source) if s.local => ModelState::Local(source.dir.display().to_string()),
            Some(source) if self.place.previous.contains(&source.dir) => ModelState::Outdated,
            Some(source) => ModelState::Ready { bytes: source.bytes },
            None => ModelState::Absent,
        }
    }

    /// Profilo del modello in uso, senza caricare i pesi; quello predefinito se non c'è.
    pub fn profile(&self) -> Profile {
        self.hub.lock().source.as_ref().map(|s| Profile::clone(&s.profile)).unwrap_or_default()
    }

    /// Manda al thread quello che mancava nell'ultima analisi, al posto di quello che aspettava
    /// ancora; `wake` si chiama dal thread quando arrivano risposte. Se dall'ultima volta nessuna
    /// analisi ha chiesto niente, il lavoro in corso continua.
    pub fn flush(&mut self, wake: impl Fn() + Send + 'static) {
        let round = std::mem::take(self.round.get_mut());
        if !round.asked {
            return;
        }
        let mut shared = self.hub.lock();
        shared.queue = round.asks.into();
        if shared.queue.is_empty() || shared.source.is_none() {
            return;
        }
        if shared.worker.is_none() {
            shared.workers += 1;
            let (hub, me) = (self.hub.clone(), shared.workers);
            let started = std::thread::Builder::new().name("prose-nli".into()).spawn(move || serve(&hub, me, &wake));
            shared.worker = started.is_ok().then_some(me);
        }
        drop(shared);
        self.hub.ring.notify_all();
    }

    /// Butta le domande dell'ultima analisi e quelle ancora in coda; `true` se ce n'era qualcuna, e
    /// allora l'analisi va rifatta per farle di nuovo.
    pub fn pause(&mut self) -> bool {
        let round = std::mem::take(self.round.get_mut());
        let waiting = std::mem::take(&mut self.hub.lock().queue);
        !round.asks.is_empty() || !waiting.is_empty()
    }

    /// `true` se dall'ultima volta sono arrivate risposte o è cambiato il modello: l'analisi va
    /// rifatta.
    pub fn take_news(&mut self) -> bool {
        std::mem::take(&mut self.hub.lock().news)
    }

    /// Libera modello, thread e risposte (funzione spenta). Una nuova richiesta riparte da capo.
    pub fn unload(&mut self) {
        *self.round.get_mut() = Round::default();
        let mut shared = self.hub.lock();
        shared.worker = None;
        shared.forget();
        drop(shared);
        self.hub.ring.notify_all();
    }

    /// `true` se i pesi sono in memoria.
    pub fn is_loaded(&self) -> bool {
        self.hub.lock().loaded > 0
    }

    /// Scarica il modello in sottofondo; `wake` si chiama durante l'avanzamento e alla fine. Se un
    /// download è già in corso non fa niente.
    pub fn download(&mut self, wake: impl Fn() + Send + 'static) {
        let mut shared = self.hub.lock();
        if shared.download.is_some() {
            return;
        }
        let Some(dir) = self.place.dir.clone() else {
            shared.download_failed = Some(Failure::Disk("%LOCALAPPDATA%".into()).message());
            return;
        };
        let cancel = Arc::new(AtomicBool::new(false));
        let (hub, place) = (self.hub.clone(), self.place.clone());
        let total = models::total(&place.files);
        let token = cancel.clone();
        let started = std::thread::Builder::new().name("prose-download".into()).spawn(move || download(&hub, &dir, &place, &token, &wake));
        match started {
            Ok(_) => {
                shared.download_failed = None;
                shared.download = Some(Progress { done: 0, total, cancel });
            }
            Err(e) => shared.download_failed = Some(e.to_string()),
        }
    }

    /// Ferma il download in corso; quello già scaricato a metà si butta.
    pub fn cancel_download(&mut self) {
        if let Some(d) = self.hub.lock().download.take() {
            d.cancel.store(true, Ordering::Relaxed);
        }
    }

    /// Elimina il modello scaricato e ne ferma il download. Non tocca la cartella di
    /// `prompt_nli_dir`.
    pub fn delete(&mut self) -> Result<(), String> {
        self.cancel_download();
        let Some(dir) = &self.place.dir else { return Ok(()) };
        self.place.drop_previous();
        let deleted = models::delete(dir, &self.place.files).map_err(|e| fill("Non riesco a eliminare il modello ({})", &[&e.to_string()]));
        let mut shared = self.hub.lock();
        shared.download_failed = None;
        if !shared.local {
            shared.set(None, false);
        }
        drop(shared);
        self.hub.ring.notify_all();
        deleted
    }

    fn miss(&self, ask: Ask) {
        let mut round = self.round.borrow_mut();
        if !round.asks.contains(&ask) {
            round.asks.push(ask);
        }
    }
}

/// Le domande al modello. L'analisi della prosa non le fa più: giudica l'analista di SmallMonk (#274),
/// e il modello si toglie con #276.
impl ProseModel {
    pub fn compare(&self, a: &str, b: &str) -> Answer<Judgement> {
        self.round.borrow_mut().asked = true;
        let swapped = a > b;
        let (first, second) = if swapped { (b, a) } else { (a, b) };
        let key = (first.to_string(), second.to_string());
        let mut shared = self.hub.lock();
        if shared.source.is_none() || shared.failed.is_some() {
            return Answer::Missing;
        }
        if let Some(j) = shared.pairs.get(&key) {
            return Answer::Ready(if swapped { Judgement { forward: j.backward, backward: j.forward } } else { j });
        }
        drop(shared);
        self.miss(Ask::Pair(key.0, key.1));
        Answer::Pending
    }

    pub fn quality(&self, text: &str) -> Answer<Quality> {
        self.round.borrow_mut().asked = true;
        let mut shared = self.hub.lock();
        if shared.failed.is_some() || shared.source.as_ref().is_none_or(|s| s.quality == Some(false)) {
            return Answer::Missing;
        }
        let text = text.to_string();
        if let Some(q) = shared.quality.get(&text) {
            return Answer::Ready(q);
        }
        drop(shared);
        self.miss(Ask::Quality(text));
        Answer::Pending
    }
}

/// Thread del download.
fn download(hub: &Hub, dir: &Path, place: &Place, cancel: &Arc<AtomicBool>, wake: &dyn Fn()) {
    let _ = set_low_priority(true);
    // Un download annullato può finire quando ne è già cominciato un altro.
    let mine = |s: &Shared| s.download.as_ref().is_some_and(|d| Arc::ptr_eq(&d.cancel, cancel));
    let mut reported = Instant::now();
    let end = models::fetch(dir, &place.base_url, &place.files, &models::get, cancel, &mut |done| {
        let mut shared = hub.lock();
        if mine(&shared)
            && let Some(d) = &mut shared.download
        {
            d.done = done;
        }
        drop(shared);
        if reported.elapsed() >= PROGRESS {
            reported = Instant::now();
            wake();
        }
    });
    let fetched = end.is_ok();
    let opened = if fetched { place.open() } else { None };
    let mut shared = hub.lock();
    if !mine(&shared) {
        return;
    }
    shared.download = None;
    match end {
        Ok(()) if !shared.local => shared.set(opened, false),
        Ok(()) | Err(Failure::Canceled) => {}
        Err(why) => shared.download_failed = Some(why.message()),
    }
    drop(shared);
    hub.ring.notify_all();
    if fetched {
        place.drop_previous();
    }
    wake();
}

/// Modello in memoria con il suo spazio di lavoro, uno per ognuno dei due thread di calcolo.
struct Engine {
    epoch: u64,
    model: Model,
    scratch: [Scratch; 2],
}

/// Cosa è uscito da un gruppo di richieste.
enum Outcome {
    Pairs(Vec<Judgement>),
    Texts(Vec<Quality>),
    /// Il modello non ha la seconda testa.
    NoQuality,
    /// I file sono cambiati da quando la sorgente è stata letta.
    Changed(Result<Source, String>),
}

/// Thread del modello: finisce quando non è più quello in servizio.
fn serve(hub: &Hub, me: u64, wake: &dyn Fn()) {
    let _ = set_low_priority(true);
    let mut engine: Option<Engine> = None;
    let mut reported = Instant::now();
    // Risposte di cui la finestra non è stata avvisata.
    let mut due = false;
    loop {
        let mut shared = hub.lock();
        let leaving = shared.worker != Some(me);
        if leaving || engine.as_ref().is_some_and(|e| e.epoch != shared.epoch) {
            // I pesi si liberano senza far aspettare chi vuole il lucchetto.
            shared.loaded -= engine.is_some() as usize;
            drop(shared);
            engine = None;
            if leaving {
                return;
            }
            continue;
        }
        let Some(job) = shared.take_job() else {
            if due {
                drop(shared);
                due = false;
                reported = Instant::now();
                wake();
            } else if engine.is_none() {
                drop(hub.ring.wait(shared).unwrap_or_else(|e| e.into_inner()));
            } else {
                let (mut shared, wait) = hub.ring.wait_timeout(shared, hub.idle).unwrap_or_else(|e| e.into_inner());
                if wait.timed_out() && shared.queue.is_empty() {
                    shared.loaded -= 1;
                    drop(shared);
                    engine = None;
                }
            }
            continue;
        };
        drop(shared);
        let outcome = catch_unwind(AssertUnwindSafe(|| work(hub, &job, &mut engine))).unwrap_or_else(|_| Err(tr("Errore nel calcolo del modello").to_string()));
        let mut shared = hub.lock();
        if shared.epoch != job.epoch || shared.worker != Some(me) {
            continue;
        }
        due = true;
        shared.news = true;
        match outcome {
            Ok(Outcome::Pairs(all)) => job.pairs.into_iter().zip(all).for_each(|(key, j)| shared.pairs.put(key, j)),
            Ok(Outcome::Texts(all)) => job.texts.into_iter().zip(all).for_each(|(key, q)| shared.quality.put(key, q)),
            Ok(Outcome::NoQuality) => {
                if let Some(s) = &mut shared.source {
                    s.quality = Some(false);
                }
            }
            Ok(Outcome::Changed(opened)) => {
                let local = shared.local;
                shared.set(Some(opened), local);
            }
            Err(why) => {
                shared.failed = Some(why);
                shared.queue.clear();
            }
        }
        drop(shared);
        if reported.elapsed() >= REPORT {
            due = false;
            reported = Instant::now();
            wake();
        }
    }
}

/// Serve un gruppo di richieste, caricando il modello se serve.
fn work(hub: &Hub, job: &Job, engine: &mut Option<Engine>) -> Result<Outcome, String> {
    if engine.is_none() {
        // Per sapere che la seconda testa non c'è basta l'intestazione dei pesi.
        if job.pairs.is_empty() && !has_quality_head(&job.dir) {
            return Ok(Outcome::NoQuality);
        }
        let known = hub.lock().source.as_ref().map(|s| s.identity);
        let now = Source::open(&job.dir);
        if now.as_ref().map_or(true, |s| Some(s.identity) != known) {
            return Ok(Outcome::Changed(now));
        }
        let unreadable = |why: String| fill("Modello non leggibile: {}", &[&why]);
        let weights = fs::read(job.dir.join(models::WEIGHTS)).map_err(|e| unreadable(e.to_string()))?;
        let model = Model::load(weights, &read_text(&job.dir, models::CONFIG)?, &read_text(&job.dir, models::TOKENIZER)?).map_err(unreadable)?;
        hub.lock().loaded += 1;
        *engine = Some(Engine { epoch: job.epoch, model, scratch: Default::default() });
    }
    let Some(engine) = engine else { return Ok(Outcome::NoQuality) };
    if !job.pairs.is_empty() {
        let framed = job.pairs.iter().map(|(a, b)| (job.profile.framed(a), job.profile.framed(b)));
        let pairs: Vec<_> = framed.map(|(a, b)| engine.model.both_ways(&a, &b)).collect();
        return Ok(Outcome::Pairs(side_by_side(&engine.model, &pairs, &mut engine.scratch)));
    }
    // Senza la cornice delle coppie: la seconda testa è addestrata sulle frasi così come sono.
    let judged = job.texts.iter().map(|t| engine.model.quality(t, &mut engine.scratch[0]));
    Ok(judged.collect::<Option<Vec<_>>>().map_or(Outcome::NoQuality, Outcome::Texts))
}

/// Divide le coppie fra questo thread e un secondo, alternandole dalla più lunga.
fn side_by_side(model: &Model, pairs: &[[Vec<u32>; 2]], scratch: &mut [Scratch; 2]) -> Vec<Judgement> {
    let [here, there] = scratch;
    let mut order: Vec<usize> = (0..pairs.len()).collect();
    // Con pochi core il secondo thread toglierebbe tempo alla finestra.
    if pairs.len() < 2 || std::thread::available_parallelism().map_or(1, |n| n.get()) < 4 {
        return model.judge(&pairs.iter().collect::<Vec<_>>(), here);
    }
    order.sort_by_key(|i| std::cmp::Reverse(pairs[*i][0].len()));
    let half = |rest: usize| order.iter().skip(rest).step_by(2).map(|i| &pairs[*i]).collect::<Vec<_>>();
    let (mine, theirs) = (half(0), half(1));
    let (mine, theirs) = std::thread::scope(|scope| {
        let other = scope.spawn(|| {
            let _ = set_low_priority(true);
            model.judge(&theirs, there)
        });
        let mine = model.judge(&mine, here);
        (mine, other.join().unwrap_or_else(|panic| resume_unwind(panic)))
    });
    let mut out = vec![Judgement::default(); pairs.len()];
    for (rank, i) in order.iter().enumerate() {
        out[*i] = if rank % 2 == 0 { mine[rank / 2] } else { theirs[rank / 2] };
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::boundary::platform::os::private_bytes;
    use crate::entity::nli::model::mini;
    use std::io::Write;
    use std::sync::mpsc::{Receiver, channel};

    use super::models::TempDir;

    /// I quattro file del mini modello.
    fn mini_files(distilled: bool) -> Vec<(&'static str, Vec<u8>)> {
        vec![
            (models::PROFILE, br#"{"name": "mini", "frame": "usare {}"}"#.to_vec()),
            (models::CONFIG, mini::CONFIG.into()),
            (models::TOKENIZER, mini::tokenizer().into()),
            (models::WEIGHTS, mini::weights(&mini::tensors(distilled))),
        ]
    }

    fn write_mini(dir: &Path, distilled: bool) {
        for (name, bytes) in mini_files(distilled) {
            fs::write(dir.join(name), bytes).unwrap();
        }
    }

    /// Modello senza niente di scaricato, con la cartella del download in `dir`.
    fn at(dir: &Path, idle: Duration) -> ProseModel {
        ProseModel::at(Place { dir: Some(dir.join("scaricato")), base_url: "http://127.0.0.1:9".into(), files: models::sample(&mini_files(false)), previous: Vec::new() }, idle)
    }

    fn ring(m: &mut ProseModel) -> Receiver<()> {
        let (tx, rx) = channel();
        m.flush(move || {
            let _ = tx.send(());
        });
        rx
    }

    fn wait(what: &str, done: impl Fn() -> bool) {
        let started = Instant::now();
        while !done() {
            assert!(started.elapsed() < Duration::from_secs(20), "{what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Ripete l'analisi finché ci sono risposte in arrivo, come fa la finestra.
    fn settle<T>(m: &mut ProseModel, ask: impl Fn(&ProseModel) -> Answer<T>) -> Answer<T> {
        let started = Instant::now();
        loop {
            match ask(m) {
                Answer::Pending => {}
                end => return end,
            }
            m.flush(|| {});
            assert!(started.elapsed() < Duration::from_secs(20), "nessuna risposta");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn pause_drops_the_questions_and_says_if_there_were_any() {
        let tmp = TempDir::new("w-pausa");
        write_mini(&tmp.0, false);
        let mut m = at(&tmp.0, IDLE);
        m.set_source(Some(tmp.0.clone()));
        assert!(!m.pause(), "nessuna domanda");
        assert_eq!(m.compare("non", "zod"), Answer::Pending);
        assert!(m.pause());
        assert!(m.round.borrow().asks.is_empty() && !m.pause());
        // Rifatta l'analisi, la risposta arriva come prima.
        assert!(settle(&mut m, |m| m.compare("non", "zod")).ready().is_some());
    }

    #[test]
    fn without_a_source_nothing_is_asked() {
        let tmp = TempDir::new("w-vuoto");
        let mut m = at(&tmp.0, IDLE);
        assert_eq!(m.compare("a", "b"), Answer::Missing);
        assert_eq!(m.quality("a"), Answer::Missing);
        m.set_source(None);
        assert_eq!((m.state(), m.compare("a", "b")), (ModelState::Absent, Answer::Missing));
        assert!(!m.take_news(), "niente è cambiato");
        assert_eq!(m.profile(), Profile::default());
        m.flush(|| {});
        assert!(m.hub.lock().worker.is_none());
    }

    #[test]
    fn answers_arrive_in_background_and_hold_both_ways() {
        let tmp = TempDir::new("w-coppie");
        write_mini(&tmp.0, false);
        let mut m = at(&tmp.0, IDLE);
        m.set_source(Some(tmp.0.clone()));
        assert_eq!(m.state(), ModelState::Local(tmp.0.display().to_string()));
        assert!(m.take_news() && !m.is_loaded());
        assert_eq!(m.profile().name, "mini");
        assert_eq!(m.compare("zod", "non"), Answer::Pending);
        assert_eq!(m.compare("non", "zod"), Answer::Pending);
        assert_eq!(m.round.borrow().asks, [Ask::Pair("non".into(), "zod".into())], "una coppia sola");
        let rx = ring(&mut m);
        rx.recv_timeout(Duration::from_secs(20)).unwrap();
        assert!(m.take_news() && !m.take_news());
        let Answer::Ready(j) = m.compare("non", "zod") else { panic!() };
        assert_eq!(m.compare("zod", "non"), Answer::Ready(Judgement { forward: j.backward, backward: j.forward }));
        // Con la cornice del profilo.
        let model = Model::load(mini::weights(&mini::tensors(false)), mini::CONFIG, &mini::tokenizer()).unwrap();
        let want = model.compare("usare non.", "usare zod.", &mut Scratch::default());
        assert!((want.forward.contradiction - j.forward.contradiction).abs() < 1e-6 && (want.backward.entailment - j.backward.entailment).abs() < 1e-6);
        // La stessa cartella non fa perdere niente.
        m.set_source(Some(tmp.0.clone()));
        assert!(!m.take_news() && m.compare("non", "zod").ready().is_some());
        m.unload();
        assert_eq!(m.compare("non", "zod"), Answer::Pending, "spenta: si dimentica tutto");
        wait("il modello si libera", || !m.is_loaded());
    }

    #[test]
    fn many_pairs_match_one_at_a_time() {
        let tmp = TempDir::new("w-tante");
        write_mini(&tmp.0, false);
        let mut m = at(&tmp.0, IDLE);
        m.set_source(Some(tmp.0.clone()));
        let texts: Vec<String> = (0..9).map(|i| ["non", "usare", "zod"].iter().cycle().skip(i).take(i % 4 + 1).copied().collect::<Vec<_>>().join(" ") + &".".repeat(i)).collect();
        let model = Model::load(mini::weights(&mini::tensors(false)), mini::CONFIG, &mini::tokenizer()).unwrap();
        for a in &texts {
            for b in &texts {
                let j = settle(&mut m, |m| {
                    for t in &texts {
                        let _ = m.compare(a, t);
                    }
                    m.compare(a, b)
                });
                let want = model.compare(&m.profile().framed(a), &m.profile().framed(b), &mut Scratch::default());
                assert!((j.ready().unwrap().forward.neutral - want.forward.neutral).abs() < 1e-6, "{a} | {b}");
            }
        }
    }

    #[test]
    fn idle_model_is_freed_and_answers_stay() {
        let tmp = TempDir::new("w-riposo");
        write_mini(&tmp.0, false);
        let mut m = at(&tmp.0, Duration::from_millis(60));
        m.set_source(Some(tmp.0.clone()));
        assert!(settle(&mut m, |m| m.compare("non", "zod")).ready().is_some());
        wait("il modello si libera da solo", || !m.is_loaded());
        assert!(m.compare("non", "zod").ready().is_some());
        assert!(settle(&mut m, |m| m.compare("usare", "zod")).ready().is_some(), "si ricarica");
    }

    #[test]
    fn only_the_last_round_counts() {
        let tmp = TempDir::new("w-giro");
        write_mini(&tmp.0, false);
        let mut m = at(&tmp.0, IDLE);
        m.set_source(Some(tmp.0.clone()));
        // Un thread finto, che non prende niente.
        m.hub.lock().worker = Some(77);
        let queue = |m: &ProseModel| m.hub.lock().queue.iter().cloned().collect::<Vec<_>>();
        let pair = |a: &str, b: &str| Ask::Pair(a.into(), b.into());
        let _asked = (m.compare("a", "b"), m.compare("a", "c"));
        m.flush(|| {});
        assert_eq!(queue(&m), [pair("a", "b"), pair("a", "c")]);
        m.flush(|| {});
        assert_eq!(queue(&m).len(), 2, "senza una nuova analisi il lavoro resta");
        let _asked = (m.compare("a", "c"), m.compare("a", "d"));
        m.flush(|| {});
        assert_eq!(queue(&m), [pair("a", "c"), pair("a", "d")]);
        // Un gruppo è di un tipo solo e salta quello che ha già una risposta.
        let _asked = (m.compare("a", "c"), m.compare("a", "d"), m.quality("a"), m.quality("b"), m.compare("a", "e"));
        m.flush(|| {});
        let mut shared = m.hub.lock();
        shared.pairs.put(("a".into(), "c".into()), Judgement::default());
        let job = shared.take_job().unwrap();
        assert_eq!((job.pairs, job.texts.len()), (vec![("a".to_string(), "d".to_string())], 0));
        let job = shared.take_job().unwrap();
        assert_eq!((job.pairs.len(), job.texts), (0, vec!["a".to_string(), "b".to_string()]));
        assert_eq!(shared.take_job().unwrap().pairs.len(), 1);
        assert!(shared.take_job().is_none());
    }

    #[test]
    fn answers_belong_to_one_model() {
        let tmp = TempDir::new("w-cambio");
        write_mini(&tmp.0, false);
        let mut m = at(&tmp.0, IDLE);
        m.set_source(Some(tmp.0.clone()));
        let first = settle(&mut m, |m| m.compare("non", "zod")).ready().unwrap();
        // Pesi nuovi nella stessa cartella.
        write_mini(&tmp.0, true);
        m.set_source(Some(tmp.0.clone()));
        assert!(m.take_news());
        let second = settle(&mut m, |m| m.compare("non", "zod")).ready().unwrap();
        assert_ne!(first, second);
        // Senza cartella si torna a quello scaricato, che qui non c'è.
        m.set_source(None);
        assert_eq!((m.state(), m.compare("non", "zod")), (ModelState::Absent, Answer::Missing));
        wait("il modello si libera", || !m.is_loaded());
    }

    #[test]
    fn unreadable_models_say_why_and_recover() {
        let tmp = TempDir::new("w-rotto");
        let mut m = at(&tmp.0, IDLE);
        m.set_source(Some(tmp.0.clone()));
        assert!(matches!(m.state(), ModelState::Failed(why) if why.contains(models::WEIGHTS)));
        assert_eq!(m.compare("a", "b"), Answer::Missing);
        write_mini(&tmp.0, false);
        fs::write(tmp.0.join(models::PROFILE), r#"{"frame": "senza posto"}"#).unwrap();
        m.set_source(Some(tmp.0.clone()));
        assert!(matches!(m.state(), ModelState::Failed(why) if why.contains("model.json")));
        // Pesi troncati: si scopre caricandoli.
        write_mini(&tmp.0, false);
        let weights = tmp.0.join(models::WEIGHTS);
        fs::write(&weights, &fs::read(&weights).unwrap()[..500]).unwrap();
        m.set_source(Some(tmp.0.clone()));
        assert!(matches!(m.state(), ModelState::Local(_)));
        assert_eq!(settle(&mut m, |m| m.compare("a", "b")), Answer::Missing);
        assert!(matches!(m.state(), ModelState::Failed(_)) && m.take_news() && !m.is_loaded());
        write_mini(&tmp.0, false);
        m.set_source(Some(tmp.0.clone()));
        assert!(settle(&mut m, |m| m.compare("a", "b")).ready().is_some());
        // Senza `model.json` valgono i valori predefiniti.
        fs::remove_file(tmp.0.join(models::PROFILE)).unwrap();
        m.set_source(Some(tmp.0.clone()));
        assert_eq!(m.profile(), Profile::default());
        assert!(matches!(m.state(), ModelState::Local(_)));
    }

    #[test]
    fn quality_needs_the_second_head() {
        let tmp = TempDir::new("w-qualita");
        write_mini(&tmp.0, false);
        let mut m = at(&tmp.0, IDLE);
        m.set_source(Some(tmp.0.clone()));
        assert_eq!(settle(&mut m, |m| m.quality("non")), Answer::Missing);
        assert!(!m.is_loaded(), "per saperlo non serve caricare i pesi");
        write_mini(&tmp.0, true);
        m.set_source(Some(tmp.0.clone()));
        let q = settle(&mut m, |m| m.quality("non")).ready().unwrap();
        assert!(q.hedging > 0.0 && q.hedging < 1.0);
    }

    #[test]
    fn memory_forgets_the_oldest() {
        let mut memory = Memory::default();
        for i in 0..MAX_ANSWERS * 2 {
            memory.put(i, i);
            assert_eq!(memory.get(&0), Some(0), "usata sempre, resta");
        }
        assert!(memory.fresh.len() + memory.old.len() <= MAX_ANSWERS);
        assert_eq!(memory.get(&1), None);
        assert_eq!(memory.get(&(MAX_ANSWERS * 2 - 1)), Some(MAX_ANSWERS * 2 - 1));
    }

    /// Server locale con i file del mini modello; con `gate` aspetta il via prima dei pesi.
    fn serve_files(files: Vec<(&'static str, Vec<u8>)>, gate: Option<Receiver<()>>) -> String {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
        std::thread::spawn(move || {
            for sock in listener.incoming() {
                let mut sock = sock.unwrap();
                let mut request = Vec::new();
                let mut buf = [0u8; 1024];
                while !request.windows(4).any(|w| w == b"\r\n\r\n") {
                    let n = sock.read(&mut buf).unwrap();
                    request.extend_from_slice(&buf[..n]);
                }
                let line = String::from_utf8_lossy(&request).lines().next().unwrap_or_default().to_string();
                let Some((name, body)) = files.iter().find(|(n, _)| line.contains(&format!("/{n} "))) else {
                    let _ = sock.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                    continue;
                };
                let _ = sock.write_all(format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()).as_bytes());
                let (head, tail) = body.split_at(body.len() / 2);
                let _ = sock.write_all(head);
                if let Some(gate) = gate.as_ref().filter(|_| *name == models::WEIGHTS) {
                    let _ = sock.flush();
                    let _ = gate.recv_timeout(Duration::from_secs(20));
                }
                let _ = sock.write_all(tail);
            }
        });
        base
    }

    #[test]
    fn download_goes_from_absent_to_ready() {
        let tmp = TempDir::new("w-scarica");
        let (go, gate) = channel();
        let mut m = at(&tmp.0, IDLE);
        m.place.base_url = serve_files(mini_files(false), Some(gate));
        m.set_source(None);
        assert_eq!(m.state(), ModelState::Absent);
        let total = models::total(&m.place.files);
        let (tx, rx) = channel();
        m.download(move || {
            let _ = tx.send(());
        });
        m.download(|| panic!("ce n'è già uno"));
        let half = |m: &ProseModel| matches!(m.state(), ModelState::Downloading { done, total: t } if t == total && done > 0 && done < total);
        wait("avanzamento", || half(&m));
        go.send(()).unwrap();
        wait("fine", || !matches!(m.state(), ModelState::Downloading { .. }));
        assert_eq!(m.state(), ModelState::Ready { bytes: total });
        rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(m.take_news());
        assert_eq!(m.profile().name, "mini");
        assert!(settle(&mut m, |m| m.compare("non", "zod")).ready().is_some());
        // Un'altra finestra lo trova già lì.
        let mut other = at(&tmp.0, IDLE);
        other.set_source(None);
        assert_eq!(other.state(), ModelState::Ready { bytes: total });
        m.delete().unwrap();
        assert_eq!((m.state(), m.compare("non", "zod")), (ModelState::Absent, Answer::Missing));
        assert!(!tmp.0.join("scaricato").exists());
    }

    #[test]
    fn download_can_be_canceled_and_failures_explained() {
        let tmp = TempDir::new("w-annulla");
        let (go, gate) = channel();
        let mut m = at(&tmp.0, IDLE);
        m.place.base_url = serve_files(mini_files(false), Some(gate));
        m.set_source(None);
        m.download(|| {});
        wait("pesi a metà", || matches!(m.state(), ModelState::Downloading { done, .. } if done > models::total(&m.place.files) - m.place.files[3].bytes));
        m.cancel_download();
        assert_eq!(m.state(), ModelState::Absent);
        go.send(()).unwrap();
        let parts = || fs::read_dir(tmp.0.join("scaricato")).unwrap().any(|e| e.unwrap().file_name().to_string_lossy().ends_with(".part"));
        wait("il file a metà sparisce", || !parts());
        assert_eq!(m.state(), ModelState::Absent);
        // La release non c'è.
        m.place.base_url = serve_files(Vec::new(), None);
        m.place.files = models::sample(&[(models::PROFILE, b"altro".to_vec())]);
        m.download(|| {});
        wait("errore", || matches!(m.state(), ModelState::Failed(_)));
        assert!(matches!(m.state(), ModelState::Failed(why) if why.contains("404")));
        // Niente in ascolto su quella porta.
        m.place.base_url = "http://127.0.0.1:9".into();
        m.download(|| {});
        assert!(matches!(m.state(), ModelState::Downloading { .. }), "l'errore di prima sparisce");
        wait("errore", || matches!(m.state(), ModelState::Failed(_)));
        assert!(matches!(m.state(), ModelState::Failed(why) if why.contains("Rete assente")));
    }

    #[test]
    fn a_previous_model_works_until_the_new_one_arrives() {
        let tmp = TempDir::new("w-vecchio");
        let (old, half) = (tmp.0.join("vecchio"), tmp.0.join("a-meta"));
        for dir in [&old, &half] {
            fs::create_dir(dir).unwrap();
            write_mini(dir, false);
        }
        fs::write(old.join(models::PROFILE), r#"{"name": "vecchio", "frame": "usare {}"}"#).unwrap();
        fs::write(old.join(".ready"), "").unwrap();
        fs::write(old.join("mio.txt"), "x").unwrap();
        let mut m = at(&tmp.0, IDLE);
        // Senza `.ready` il download di allora non era finito.
        m.place.previous = vec![half.clone(), old.clone()];
        m.set_source(None);
        assert_eq!((m.state(), m.profile().name.as_str()), (ModelState::Outdated, "vecchio"));
        assert!(settle(&mut m, |m| m.compare("non", "zod")).ready().is_some());
        // Se l'aggiornamento non riesce resta in uso quello di prima.
        m.download(|| {});
        wait("errore", || matches!(m.state(), ModelState::Failed(_)));
        assert!(m.compare("non", "zod").ready().is_some() && old.join(models::WEIGHTS).exists());
        m.place.base_url = serve_files(mini_files(false), None);
        let (tx, rx) = channel();
        m.download(move || {
            let _ = tx.send(());
        });
        wait("fine", || matches!(m.state(), ModelState::Ready { .. }));
        wait("il vecchio sparisce", || !old.join(models::WEIGHTS).exists() && !half.exists());
        rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(m.profile().name, "mini");
        assert!(settle(&mut m, |m| m.compare("non", "zod")).ready().is_some());
        // Di una cartella di prima si tolgono solo i file del modello.
        assert!(old.join("mio.txt").exists());
        m.delete().unwrap();
        assert_eq!(m.state(), ModelState::Absent);
    }

    /// Il modello pubblicato si scarica e giudica, come dopo «Scarica». Da rifare per ogni modello:
    /// `cargo test --release --lib -- prose::worker::tests::published --ignored --nocapture`
    #[test]
    #[ignore = "scarica 90 MB da GitHub"]
    fn published_model_downloads_and_answers() {
        let tmp = TempDir::new("w-github");
        let place = Place { dir: Some(tmp.0.join(models::NAME)), base_url: models::BASE_URL.into(), files: models::FILES.to_vec(), previous: Vec::new() };
        let mut m = ProseModel::at(place, IDLE);
        m.set_source(None);
        assert_eq!(m.state(), ModelState::Absent);
        let started = Instant::now();
        m.download(|| {});
        while matches!(m.state(), ModelState::Downloading { .. }) {
            assert!(started.elapsed() < Duration::from_secs(600), "download troppo lento");
            std::thread::sleep(Duration::from_millis(100));
        }
        assert_eq!(m.state(), ModelState::Ready { bytes: models::total(models::FILES) });
        assert_eq!(m.profile().name, models::NAME);
        println!("scaricato in {:.1} s", started.elapsed().as_secs_f32());
        let (a, b) = ("Indenta la query con i tab", "Indenta la query con quattro spazi");
        let judged = settle(&mut m, |m| m.compare(a, b)).ready().expect("il modello risponde");
        println!("contraddizione: {:.3} e {:.3}", judged.forward.contradiction, judged.backward.contradiction);
        assert!(judged.forward.contradiction.max(judged.backward.contradiction) > 0.5);
    }

    /// Tempi e memoria con i pesi veri, dalla richiesta alla risposta:
    /// `cargo test --release --lib -- prose::worker --ignored --nocapture`
    #[test]
    #[ignore = "servono i pesi veri (SPRITZER_NLI_DIR)"]
    fn real_model_time_and_memory() {
        #[derive(serde::Deserialize)]
        struct Pair {
            a: String,
            b: String,
        }
        let dir = PathBuf::from(std::env::var("SPRITZER_NLI_DIR").expect("SPRITZER_NLI_DIR"));
        let text = fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/prose/nli_parity.json")).unwrap();
        // La cornice la mette il thread, e senza molte coppie sono uguali: contarle due volte
        // falserebbe i tempi. Quella oltre il limite di lunghezza non è un caso normale.
        let mut pairs: Vec<Pair> = serde_json::from_str(&text.replace("Il sistema deve rispettare questa regola: ", "")).unwrap();
        let mut seen = std::collections::HashSet::new();
        pairs.retain(|p| p.a.len() < 500 && seen.insert((p.a.clone().min(p.b.clone()), p.a.clone().max(p.b.clone()))));
        let mb = |bytes: usize| bytes as f64 / (1024.0 * 1024.0);
        let tmp = TempDir::new("w-vero");
        let mut m = at(&tmp.0, Duration::from_millis(1500));
        let before = private_bytes();
        m.set_source(Some(dir));
        let round = |m: &mut ProseModel, tail: &str| {
            let started = Instant::now();
            for p in &pairs {
                let b = format!("{}{tail}", p.b);
                assert!(settle(m, |m| {
                    for p in &pairs {
                        let _ = m.compare(&p.a, &format!("{}{tail}", p.b));
                    }
                    m.compare(&p.a, &b)
                })
                .ready()
                .is_some());
            }
            started.elapsed().as_secs_f64() * 1000.0
        };
        println!("a freddo: {:.0} ms per {} coppie", round(&mut m, ""), pairs.len());
        println!("memoria privata: {:.1} MB prima, {:.1} MB col modello", mb(before), mb(private_bytes()));
        for i in 0..4 {
            let ms = round(&mut m, &format!(" Punto {i}."));
            println!("a caldo: {ms:.0} ms per {} coppie, {:.2} ms per direzione", pairs.len(), ms / pairs.len() as f64 / 2.0);
        }
        println!("memoria privata: {:.1} MB dopo il lavoro", mb(private_bytes()));
        wait("si libera", || !m.is_loaded());
        std::thread::sleep(Duration::from_millis(200));
        println!("memoria privata: {:.1} MB a riposo", mb(private_bytes()));
    }
}
