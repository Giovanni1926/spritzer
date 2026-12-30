//! Messaggi delle conversazioni su disco: `%LOCALAPPDATA%\spritzer\chats\<id>.jsonl`, un
//! [`Recorded`] per riga, solo in aggiunta. Il file sta solo su questo computer.
//!
//! - L'id lo sceglie Spritzer e sta in `layout.json` accanto al pane. Accanto ai messaggi c'è
//!   `<id>.json` con la sessione dell'agente ([`known`]): dalla sezione Sessioni si torna alla chat.
//! - Un'ultima riga tronca (app chiusa di colpo) si ignora, e la riga dopo comincia da capo.
//! - Scrive uno solo alla volta: dal primo evento il file resta aperto e gli altri possono solo
//!   leggerlo. Se intanto l'ha scritto un'altra finestra di Spritzer ([`Unsaved::Taken`]) la
//!   conversazione non può continuare qui.
//! - Aprire una conversazione non tocca il file: l'età ([`purge`]) resta quella vera.

use crate::boundary::platform::os::open_exclusive;
use crate::entity::chat::{AgentOptions, ChatEvent, Engine, Recorded, SlashCommand};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::hash::{BuildHasher, Hasher, RandomState};
use std::io::{self, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex, MutexGuard};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Quanto restano i messaggi di una conversazione chiusa.
const KEEP: Duration = Duration::from_secs(30 * 24 * 60 * 60);
const VERSION: u32 = 1;

pub fn dir() -> Option<PathBuf> {
    let base = std::env::var_os("LOCALAPPDATA").filter(|v| !v.is_empty())?;
    Some(PathBuf::from(base).join("spritzer").join("chats"))
}

/// Id accettabile come nome di file: due numeri esadecimali minuscoli uniti da un trattino. Niente
/// percorsi, estensioni o nomi riservati, da qualunque file venga.
fn valid_id(id: &str) -> bool {
    let hex = |s: &str| (1..=16).contains(&s.len()) && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
    id.split_once('-').is_some_and(|(a, b)| hex(a) && hex(b))
}

/// Id di una conversazione nuova.
pub fn new_id() -> String {
    let ms = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
    // Le chiavi di `RandomState` sono casuali e diverse a ogni chiamata.
    let mut h = RandomState::new().build_hasher();
    h.write_u32(std::process::id());
    format!("{ms:x}-{:x}", h.finish())
}

fn messages(dir: &Path, id: &str) -> PathBuf {
    dir.join(format!("{id}.jsonl"))
}

/// Contenuto di `<id>.json`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Meta {
    v: u32,
    engine: String,
    /// Sessione con cui l'agente riprende la conversazione.
    session: String,
}

fn read_meta(dir: &Path, id: &str) -> Option<Meta> {
    serde_json::from_slice(&std::fs::read(dir.join(format!("{id}.json"))).ok()?).ok()
}

/// Perché gli eventi non sono sul disco. Restano in memoria e si riprova alla scrittura dopo.
#[derive(Debug)]
pub enum Unsaved {
    /// La stessa conversazione è aperta, o è andata avanti, in un'altra finestra di Spritzer.
    Taken,
    Io(io::Error),
}

impl From<io::Error> for Unsaved {
    fn from(e: io::Error) -> Self {
        if e.kind() == io::ErrorKind::WouldBlock { Unsaved::Taken } else { Unsaved::Io(e) }
    }
}

/// File di una conversazione aperta.
#[derive(Default)]
pub struct ChatFile {
    /// Cartella e id; `None` = non si salva.
    at: Option<(PathBuf, String)>,
    engine: &'static str,
    session: Option<String>,
    /// `<id>.json` è da riscrivere.
    meta_due: bool,
    /// Aperto dal primo evento da scrivere.
    file: Option<File>,
    /// Lunghezza conosciuta del file.
    len: u64,
    /// L'ultima riga è tronca.
    torn: bool,
    waiting: Vec<Recorded>,
    /// C'è qualcosa di nuovo da scrivere: gli eventi di [`Self::hold`] da soli non contano.
    due: bool,
    /// Ultimi elenchi salvati: ogni avvio dell'agente li rimanda uguali.
    options: Option<AgentOptions>,
    commands: Option<Vec<SlashCommand>>,
}

impl ChatFile {
    /// File di una conversazione nuova. Nasce con il primo evento.
    pub fn create(dir: Option<PathBuf>, engine: Engine) -> Self {
        Self { at: dir.map(|d| (d, new_id())), engine: engine.id(), ..Self::default() }
    }

    /// La conversazione, ancora senza messaggi, ricomincia con un altro agente: ciò che ha detto
    /// quello di prima non c'entra più.
    pub fn restart(&mut self, engine: Engine) {
        *self = Self::create(self.at.take().map(|(dir, _)| dir), engine);
    }

    /// File di una conversazione salvata, con i suoi eventi. Se l'id non è valido è una
    /// conversazione nuova.
    pub fn open(dir: Option<PathBuf>, id: &str, engine: Engine) -> (Self, Vec<Recorded>) {
        let Some(dir) = dir.clone().filter(|_| valid_id(id)) else { return (Self::create(dir, engine), Vec::new()) };
        let bytes = std::fs::read(messages(&dir, id)).unwrap_or_default();
        let events = Recorded::parse(&String::from_utf8_lossy(&bytes));
        let mut file = Self {
            engine: engine.id(),
            len: bytes.len() as u64,
            torn: bytes.last().is_some_and(|b| *b != b'\n'),
            ..Self::default()
        };
        events.iter().for_each(|r| {
            file.keep(&r.event);
        });
        file.meta_due = file.session.is_some() && read_meta(&dir, id).map(|m| m.session) != file.session;
        file.at = Some((dir, id.to_string()));
        (file, events)
    }

    /// File di una conversazione salvata che si sta ancora leggendo altrove: se ne sa solo l'id.
    /// Non ci si deve scrivere.
    pub fn unread(dir: Option<PathBuf>, id: &str, engine: Engine) -> Self {
        Self { at: dir.filter(|_| valid_id(id)).map(|d| (d, id.to_string())), engine: engine.id(), ..Self::default() }
    }

    /// Id da salvare in `layout.json`.
    pub fn id(&self) -> Option<&str> {
        self.at.as_ref().map(|(_, id)| id.as_str())
    }

    /// Ricorda ciò che serve di un evento; `false` se non è da salvare.
    fn keep(&mut self, event: &ChatEvent) -> bool {
        match event {
            ChatEvent::Status { .. } => false,
            ChatEvent::Options { options } => self.options.replace(options.clone()).as_ref() != Some(options),
            ChatEvent::Commands { commands } => self.commands.replace(commands.clone()).as_ref() != Some(commands),
            ChatEvent::Session { id: Some(id), .. } => {
                self.meta_due |= self.session.as_ref() != Some(id);
                self.session = Some(id.clone());
                true
            }
            _ => true,
        }
    }

    /// Aggiunge eventi da scrivere con [`Self::flush`]. I pezzi di testo si uniscono e, se arriva
    /// il testo intero, si scrive solo quello. Le regole «sempre» non finiscono sul disco.
    pub fn append(&mut self, events: impl IntoIterator<Item = Recorded>) {
        if self.at.is_none() {
            return;
        }
        for mut r in events {
            if !self.keep(&r.event) {
                continue;
            }
            self.due = true;
            if let ChatEvent::Answered { rule, .. } = &mut r.event {
                *rule = None;
            }
            match (self.waiting.last_mut().map(|l| &mut l.event), &r.event) {
                (Some(ChatEvent::Text { item, text }), ChatEvent::Text { item: i, text: t })
                | (Some(ChatEvent::Thinking { item, text }), ChatEvent::Thinking { item: i, text: t })
                    if item == i =>
                {
                    text.push_str(t);
                    continue;
                }
                (Some(ChatEvent::Text { item, .. }), ChatEvent::TextDone { item: i, text: Some(_) }) if item == i => {
                    self.waiting.pop();
                }
                _ => {}
            }
            self.waiting.push(r);
        }
    }

    /// Eventi da scrivere solo insieme ai prossimi: riaprire una conversazione non cambia il file.
    pub fn hold(&mut self, events: Vec<Recorded>) {
        if self.at.is_some() {
            self.waiting.extend(events);
        }
    }

    /// In attesa ci sono solo pezzi di testo: li scrive il timer, o l'evento dopo.
    pub fn only_pieces(&self) -> bool {
        matches!(self.waiting.as_slice(), [Recorded { event: ChatEvent::Text { .. } | ChatEvent::Thinking { .. }, .. }])
    }

    /// Scrive ciò che è in attesa.
    pub fn flush(&mut self) -> Result<(), Unsaved> {
        if !self.due {
            return Ok(());
        }
        self.claim()?;
        let Some(file) = &mut self.file else { return Ok(()) };
        let mut text = String::new();
        if self.torn {
            text.push('\n');
        }
        for line in self.waiting.iter().map(Recorded::to_line).filter(|l| !l.is_empty()) {
            text.push_str(&line);
            text.push('\n');
        }
        if let Err(e) = file.write_all(text.as_bytes()) {
            // Via il pezzo scritto a metà: si riscrive tutto la prossima volta.
            let _ = file.set_len(self.len);
            let _ = file.seek(SeekFrom::Start(self.len));
            return Err(Unsaved::Io(e));
        }
        self.len += text.len() as u64;
        (self.torn, self.due) = (false, false);
        self.waiting.clear();
        if self.meta_due && self.write_meta().is_ok() {
            self.meta_due = false;
        }
        Ok(())
    }

    /// Prende il file senza scriverci, prima di avviare l'agente a conversazione ferma. Una
    /// conversazione che non ha ancora un file non è di nessun altro.
    pub fn hold_open(&mut self) -> Result<(), Unsaved> {
        if self.len == 0 { Ok(()) } else { self.claim() }
    }

    /// Apre il file in scrittura, se è ancora com'era quando lo si è letto.
    fn claim(&mut self) -> Result<(), Unsaved> {
        let Some((dir, id)) = self.at.as_ref().filter(|_| self.file.is_none()) else { return Ok(()) };
        std::fs::create_dir_all(dir)?;
        let mut file = open_exclusive(&messages(dir, id))?;
        let now = file.metadata()?.len();
        // Cancellato a mano nel frattempo: si ricomincia da vuoto.
        if now != 0 && now != self.len {
            return Err(Unsaved::Taken);
        }
        file.seek(SeekFrom::End(0))?;
        (self.len, self.torn) = (now, self.torn && now > 0);
        self.file = Some(file);
        Ok(())
    }

    fn write_meta(&self) -> io::Result<()> {
        let (Some((dir, id)), Some(session)) = (&self.at, &self.session) else { return Ok(()) };
        let meta = Meta { v: VERSION, engine: self.engine.to_string(), session: session.clone() };
        let tmp = dir.join(format!("{id}.json.tmp"));
        std::fs::write(&tmp, serde_json::to_vec(&meta).map_err(io::Error::other)?)?;
        std::fs::rename(tmp, dir.join(format!("{id}.json")))?;
        if self::dir().as_deref() == Some(dir) {
            index().put(id, meta);
        }
        Ok(())
    }

    /// La conversazione si chiude: i 30 giorni cominciano adesso.
    pub fn close(&mut self) {
        let _ = self.flush();
        let Some((dir, id)) = &self.at else { return };
        match self.file.take() {
            Some(f) => {
                let _ = f.set_modified(SystemTime::now());
            }
            None => touch(dir, id),
        }
    }
}

/// La conversazione `id`, non aperta, si chiude adesso: ricominciano i suoi 30 giorni.
pub fn touch(dir: &Path, id: &str) {
    if valid_id(id)
        && let Ok(f) = File::options().write(true).open(messages(dir, id))
    {
        let _ = f.set_modified(SystemTime::now());
    }
}

// ---------- sessione → conversazione ----------

/// Una conversazione salvata, per sapere quale sessione continua.
#[derive(Clone, Debug)]
struct Saved {
    /// Ultima modifica di `<id>.json` quando lo si è letto; `None` = da rileggere.
    read: Option<SystemTime>,
    meta: Meta,
    /// Ultima modifica dei messaggi; `None` = non ci sono.
    modified: Option<SystemTime>,
}

type Chats = HashMap<String, Saved>;

/// Conversazioni salvate, in memoria: rileggere la cartella a ogni domanda fermerebbe la finestra.
#[derive(Default)]
struct Index {
    chats: Chats,
    /// Cresce a ogni modifica fatta da qui: una lettura cominciata prima è superata.
    changes: u64,
}

impl Index {
    fn put(&mut self, id: &str, meta: Meta) {
        self.chats.insert(id.to_string(), Saved { read: None, meta, modified: Some(SystemTime::now()) });
        self.changes += 1;
    }

    fn remove(&mut self, id: &str) {
        self.chats.remove(id);
        self.changes += 1;
    }
}

static INDEX: LazyLock<Mutex<Index>> = LazyLock::new(Mutex::default);

fn index() -> MutexGuard<'static, Index> {
    INDEX.lock().unwrap_or_else(|e| e.into_inner())
}

/// Legge la cartella; dei file già in `old` e non cambiati non riapre `<id>.json`.
fn scan(dir: &Path, old: &Chats) -> Chats {
    let Ok(list) = std::fs::read_dir(dir) else { return Chats::new() };
    let (mut metas, mut messages) = (Vec::new(), HashMap::new());
    for e in list.flatten() {
        let name = e.file_name();
        let Some((id, ext)) = name.to_str().and_then(|n| n.split_once('.')).filter(|(id, _)| valid_id(id)) else { continue };
        let modified = e.metadata().ok().and_then(|m| m.modified().ok());
        match (ext, modified) {
            ("json", at) => metas.push((id.to_string(), at)),
            ("jsonl", Some(at)) => {
                messages.insert(id.to_string(), at);
            }
            _ => {}
        }
    }
    metas
        .into_iter()
        .filter_map(|(id, read)| {
            let meta = match old.get(&id) {
                Some(o) if read.is_some() && o.read == read => o.meta.clone(),
                _ => read_meta(dir, &id)?,
            };
            let modified = messages.get(&id).copied();
            Some((id, Saved { read, meta, modified }))
        })
        .collect()
}

/// Conversazione che continua la sessione `session` dell'agente; la più recente, se ce n'è più di
/// una.
fn best(chats: &Chats, engine: Engine, session: &str) -> Option<String> {
    chats
        .iter()
        .filter(|(_, s)| s.meta.engine == engine.id() && s.meta.session == session)
        .filter_map(|(id, s)| Some((s.modified?, id)))
        .max()
        .map(|(_, id)| id.clone())
}

/// Aggiorna l'elenco in memoria con ciò che c'è in `dir`. Legge il disco: non dal thread UI.
pub fn refresh_index(dir: &Path) {
    // Se intanto una conversazione è cambiata da qui si rilegge: poche volte, poi ci pensa la
    // scansione dopo.
    for _ in 0..3 {
        let (old, changes) = {
            let i = index();
            (i.chats.clone(), i.changes)
        };
        let new = scan(dir, &old);
        let mut i = index();
        if i.changes == changes {
            i.chats = new;
            return;
        }
    }
}

/// Conversazione salvata che continua la sessione `session` dell'agente, secondo l'ultima lettura
/// della cartella ([`refresh_index`]) e ciò che si è scritto dopo. Non tocca il disco.
pub fn known(engine: Engine, session: &str) -> Option<String> {
    best(&index().chats, engine, session)
}

/// Cancella tutte le conversazioni che continuano la sessione, che non esiste più. Legge il disco:
/// non dal thread UI.
pub fn forget(dir: &Path, engine: Engine, session: &str) {
    let chats = scan(dir, &Chats::new());
    for (id, _) in chats.iter().filter(|(_, s)| s.meta.engine == engine.id() && s.meta.session == session) {
        let _ = remove(dir, id);
    }
}

/// Cancella i messaggi di una conversazione chiusa.
pub fn remove(dir: &Path, id: &str) -> io::Result<()> {
    if !valid_id(id) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    if self::dir().as_deref() == Some(dir) {
        index().remove(id);
    }
    let _ = std::fs::remove_file(dir.join(format!("{id}.json")));
    std::fs::remove_file(messages(dir, id))
}

/// Cancella i file delle conversazioni chiuse da più di [`KEEP`]. Tocca solo file di `dir` con un
/// nome dato da Spritzer, mai cartelle o collegamenti; `open` sono gli id ancora in un pane.
pub fn purge(dir: &Path, open: &HashSet<String>, now: SystemTime) {
    let Ok(list) = std::fs::read_dir(dir) else { return };
    for e in list.flatten() {
        let name = e.file_name();
        let Some((id, ext)) = name.to_str().and_then(|n| n.split_once('.')) else { continue };
        let ours = valid_id(id) && matches!(ext, "jsonl" | "json" | "json.tmp") && e.file_type().is_ok_and(|t| t.is_file());
        if !ours || open.contains(id) {
            continue;
        }
        // I file di una conversazione hanno l'età dei suoi messaggi.
        let old = modified(&messages(dir, id)).or_else(|| modified(&e.path())).and_then(|t| now.duration_since(t).ok());
        if old.is_some_and(|age| age > KEEP) {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

fn modified(p: &Path) -> Option<SystemTime> {
    std::fs::metadata(p).ok()?.modified().ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::chat::{Attachment, Conversation, EntryKind, PermissionMode, Reply, Rule, TurnEnd, UserMessage};

    /// Cartella di prova, cancellata alla fine.
    struct Temp(PathBuf);

    impl Temp {
        fn new(name: &str) -> Self {
            let d = std::env::temp_dir().join(format!("spritzer-chat-store-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&d);
            Self(d.join("chats"))
        }

        fn create(&self) -> ChatFile {
            ChatFile::create(Some(self.0.clone()), Engine::Claude)
        }

        fn open(&self, id: &str) -> (ChatFile, Vec<Recorded>) {
            ChatFile::open(Some(self.0.clone()), id, Engine::Claude)
        }

        fn text(&self, id: &str) -> String {
            std::fs::read_to_string(messages(&self.0, id)).unwrap()
        }
    }

    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(self.0.parent().unwrap());
        }
    }

    fn find(dir: &Path, engine: Engine, session: &str) -> Option<String> {
        best(&scan(dir, &Chats::new()), engine, session)
    }

    #[test]
    fn cambiando_agente_si_salva_quello_nuovo() {
        let dir = Temp::new("restart");
        let session = |id: &str| at(1, ChatEvent::Session { id: Some(id.into()), title: None, version: None });
        let mut f = dir.create();
        f.append(vec![session("vecchia")]);
        f.restart(Engine::Opencode);
        f.append(vec![session("nuova"), piece("ciao")]);
        f.flush().unwrap();
        assert_eq!(find(&dir.0, Engine::Opencode, "nuova").as_deref(), f.id());
        assert_eq!(find(&dir.0, Engine::Claude, "nuova"), None);
        assert!(!dir.text(f.id().unwrap()).contains("vecchia"));
    }

    fn at(at: u64, event: ChatEvent) -> Recorded {
        Recorded { at, event }
    }

    fn piece(t: &str) -> Recorded {
        at(2, ChatEvent::Text { item: "m".into(), text: t.into() })
    }

    fn user(t: &str) -> Recorded {
        at(1, ChatEvent::User { message: UserMessage::text(t) })
    }

    fn session(id: &str) -> Recorded {
        at(1, ChatEvent::Session { id: Some(id.into()), title: None, version: None })
    }

    #[test]
    fn ids_never_become_a_path() {
        let id = new_id();
        assert!(valid_id(&id), "{id}");
        assert_ne!(id, new_id());
        for bad in ["", "-", "1a", "1a-", "../1-2", "1-2/..", "1-2.json", "C:1-2", "con-1", "1A-2", "1-2-3", "1-12345678901234567"] {
            assert!(!valid_id(bad), "{bad}");
        }
        let t = Temp::new("id");
        let (f, events) = t.open("..\\..\\layout");
        assert!(events.is_empty() && f.id().is_none_or(valid_id));
        assert!(remove(&t.0, "..\\x").is_err());
    }

    #[test]
    fn events_come_back_and_pieces_are_joined() {
        let t = Temp::new("eventi");
        let mut f = t.create();
        let id = f.id().unwrap().to_string();
        f.flush().unwrap();
        f.hold_open().unwrap();
        assert!(!t.0.exists(), "una conversazione mai usata non lascia file");
        f.append([user("ciao"), piece("Ec")]);
        f.flush().unwrap();
        f.append([piece("co"), piece(" qui")]);
        assert!(f.only_pieces());
        let whole = at(3, ChatEvent::TextDone { item: "m".into(), text: Some("Ecco qui.".into()) });
        f.append([whole.clone(), at(3, ChatEvent::Status { text: Some("passa".into()) })]);
        assert!(!f.only_pieces());
        f.flush().unwrap();
        drop(f);
        let (mut f, events) = t.open(&id);
        assert_eq!(events, [user("ciao"), piece("Ec"), whole]);
        f.append([user("ancora")]);
        f.flush().unwrap();
        assert_eq!(t.text(&id).lines().count(), 4);
    }

    #[test]
    fn a_torn_last_line_is_ignored_and_does_not_spoil_the_next() {
        let t = Temp::new("tronca");
        std::fs::create_dir_all(&t.0).unwrap();
        std::fs::write(messages(&t.0, "1-2"), format!("{}\n{{\"at\":2,\"event\":{{\"ty\u{e8}", user("uno").to_line())).unwrap();
        let (mut f, events) = t.open("1-2");
        assert_eq!(events, [user("uno")]);
        f.append([user("due")]);
        f.flush().unwrap();
        drop(f);
        assert_eq!(t.open("1-2").1, [user("uno"), user("due")]);
    }

    /// Chiudere Spritzer a metà di un turno e riaprirlo due volte.
    #[test]
    fn reopening_does_not_write_until_something_happens() {
        let t = Temp::new("riapre");
        let mut f = t.create();
        let id = f.id().unwrap().to_string();
        f.append([user("uno"), piece("Ec")]);
        f.flush().unwrap();
        drop(f);
        let before = t.text(&id);
        for _ in 0..2 {
            let (mut f, events) = t.open(&id);
            let (_, added) = Conversation::restore(events);
            assert_eq!(added.len(), 1);
            f.hold(added);
            f.flush().unwrap();
            assert_eq!(t.text(&id), before);
        }
        let (mut f, events) = t.open(&id);
        f.hold(Conversation::restore(events).1);
        f.append([user("due")]);
        f.flush().unwrap();
        drop(f);
        let events = t.open(&id).1;
        assert_eq!(events[2].event, ChatEvent::TurnEnded { end: TurnEnd::Interrupted });
        assert_eq!(events[3], user("due"));
    }

    #[test]
    fn always_rules_stay_out_of_the_disk_and_lists_are_written_once() {
        let t = Temp::new("regole");
        let mut f = t.create();
        let id = f.id().unwrap().to_string();
        let answer = ChatEvent::Answered { id: "p".into(), reply: Some(Reply::Allow), rule: Some(Rule::Tool { name: "segreto".into() }), auto: false };
        let options = ChatEvent::Options { options: AgentOptions { modes: vec![PermissionMode::Plan], ..Default::default() } };
        f.append([at(1, answer), at(1, options.clone()), at(2, options.clone())]);
        f.flush().unwrap();
        assert!(!t.text(&id).contains("segreto"));
        assert_eq!(t.text(&id).lines().count(), 2);
        drop(f);
        let (mut f, _) = t.open(&id);
        f.append([at(3, options)]);
        f.flush().unwrap();
        assert_eq!(t.text(&id).lines().count(), 2, "uguali a quelli già salvati");
    }

    #[test]
    fn two_windows_do_not_write_the_same_conversation() {
        let t = Temp::new("due");
        let mut first = t.create();
        let id = first.id().unwrap().to_string();
        first.append([user("uno")]);
        first.flush().unwrap();
        let (mut second, events) = t.open(&id);
        assert_eq!(events.len(), 1, "leggerla si può");
        assert!(matches!(second.hold_open(), Err(Unsaved::Taken)));
        second.append([user("due")]);
        assert!(matches!(second.flush(), Err(Unsaved::Taken)));
        first.append([user("tre")]);
        first.flush().unwrap();
        drop(first);
        assert!(matches!(second.flush(), Err(Unsaved::Taken)), "l'altra è andata avanti: qui mancano dei messaggi");
        assert_eq!(t.open(&id).1, [user("uno"), user("tre")]);
    }

    /// Gli allegati di un messaggio mandato e di uno in coda, e le scelte delle tendine.
    #[test]
    fn attachments_and_choices_come_back() {
        let t = Temp::new("allegati");
        let mut f = t.create();
        let id = f.id().unwrap().to_string();
        let image = |name: &str| Attachment { path: format!("C:\\manca\\{name}.png"), mime: "image/png".into() };
        let mut c = Conversation::default();
        f.append(c.set_model("grande", 1).events);
        f.append(c.set_effort("high", 1).events);
        f.append(c.set_mode(PermissionMode::AcceptEdits, 1).events);
        f.append(c.send(UserMessage { attachments: vec![image("a")], ..UserMessage::text("guarda") }, 2).events);
        f.append(c.send(UserMessage { attachments: vec![image("b")], ..UserMessage::text("") }, 3).events);
        f.flush().unwrap();
        drop(f);
        let (c, _) = Conversation::restore(t.open(&id).1);
        assert_eq!((c.model(), c.effort(), c.mode()), (Some("grande"), Some("high"), PermissionMode::Ask));
        assert!(c.entries().iter().any(|e| matches!(&e.kind, EntryKind::User(m) if m.attachments == [image("a")])));
        assert_eq!((&c.queue()[0].message.attachments, c.queue()[0].held), (&vec![image("b")], true));
    }

    #[test]
    fn a_session_finds_its_conversation() {
        let t = Temp::new("sessione");
        let mut f = t.create();
        let id = f.id().unwrap().to_string();
        f.append([session("s-1"), user("uno")]);
        f.flush().unwrap();
        assert_eq!(find(&t.0, Engine::Claude, "s-1"), Some(id.clone()));
        assert_eq!(find(&t.0, Engine::Codex, "s-1"), None);
        // La sessione può cambiare id (`/clear`): vale l'ultima.
        f.append([session("s-2")]);
        f.flush().unwrap();
        assert_eq!((find(&t.0, Engine::Claude, "s-1"), find(&t.0, Engine::Claude, "s-2")), (None, Some(id.clone())));
        f.close();
        remove(&t.0, &id).unwrap();
        assert_eq!(std::fs::read_dir(&t.0).unwrap().count(), 0);
    }

    #[test]
    fn rileggendo_la_cartella_si_aprono_solo_i_file_cambiati() {
        let t = Temp::new("indice");
        let mut f = t.create();
        let id = f.id().unwrap().to_string();
        f.append([session("s-1"), user("uno")]);
        f.flush().unwrap();
        let mut old = scan(&t.0, &Chats::new());
        // Un contenuto diverso in memoria resta: il file non è stato riaperto.
        old.get_mut(&id).unwrap().meta.session = "in-memoria".into();
        let new = scan(&t.0, &old);
        assert_eq!((best(&new, Engine::Claude, "in-memoria"), best(&new, Engine::Claude, "s-1")), (Some(id.clone()), None));
        // Scritta da qui dopo la lettura: si riapre.
        let mut index = Index { chats: new, changes: 0 };
        index.put(&id, Meta { v: VERSION, engine: "claude".into(), session: "s-2".into() });
        assert_eq!((best(&index.chats, Engine::Claude, "s-2"), index.changes), (Some(id.clone()), 1));
        assert_eq!(best(&scan(&t.0, &index.chats), Engine::Claude, "s-1"), Some(id.clone()));
        index.remove(&id);
        assert_eq!(best(&index.chats, Engine::Claude, "s-2"), None);
    }

    #[test]
    fn eliminata_la_sessione_spariscono_tutte_le_sue_conversazioni() {
        let t = Temp::new("dimentica");
        for s in ["s-1", "s-1", "s-2"] {
            let mut f = t.create();
            f.append([session(s), user("uno")]);
            f.flush().unwrap();
        }
        forget(&t.0, Engine::Claude, "s-1");
        assert_eq!(find(&t.0, Engine::Claude, "s-1"), None);
        assert!(find(&t.0, Engine::Claude, "s-2").is_some());
        assert_eq!(std::fs::read_dir(&t.0).unwrap().count(), 2);
    }

    /// Il segnaposto di una conversazione che si sta leggendo non deve poter rovinare il file.
    #[test]
    fn un_file_non_ancora_letto_non_si_sovrascrive() {
        let t = Temp::new("segnaposto");
        let mut f = t.create();
        let id = f.id().unwrap().to_string();
        f.append([user("uno")]);
        f.flush().unwrap();
        drop(f);
        let before = t.text(&id);
        let mut u = ChatFile::unread(Some(t.0.clone()), &id, Engine::Claude);
        assert_eq!(u.id(), Some(id.as_str()));
        u.append([user("due")]);
        assert!(matches!(u.flush(), Err(Unsaved::Taken)));
        u.close();
        assert_eq!(t.text(&id), before);
        assert!(ChatFile::unread(Some(t.0.clone()), "..\\x", Engine::Claude).id().is_none());
    }

    #[test]
    fn purge_removes_only_old_closed_conversations() {
        let t = Temp::new("vecchie");
        std::fs::create_dir_all(t.0.join("5-5.jsonl")).unwrap();
        let old = SystemTime::now() - KEEP - Duration::from_secs(60);
        for name in ["1-1.jsonl", "1-1.json", "2-2.jsonl", "3-3.jsonl", "4-4.json.tmp", "note.jsonl", "6-6.txt"] {
            std::fs::write(t.0.join(name), "x").unwrap();
            File::options().write(true).open(t.0.join(name)).unwrap().set_modified(old).unwrap();
        }
        let outside = t.0.parent().unwrap().join("7-7.jsonl");
        std::fs::write(&outside, "x").unwrap();
        File::options().write(true).open(&outside).unwrap().set_modified(old).unwrap();
        // Chiusa adesso: i 30 giorni ricominciano.
        t.open("3-3").0.close();
        purge(&t.0, &HashSet::from(["2-2".to_string()]), SystemTime::now());
        let mut left: Vec<String> = std::fs::read_dir(&t.0).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        left.sort();
        assert_eq!(left, ["2-2.jsonl", "3-3.jsonl", "5-5.jsonl", "6-6.txt", "note.jsonl"]);
        assert!(outside.exists());
    }

    #[test]
    fn without_a_folder_nothing_is_kept() {
        let mut f = ChatFile::create(None, Engine::Claude);
        f.append([user("uno")]);
        assert!(f.flush().is_ok() && f.id().is_none() && f.waiting.is_empty());
    }
}
