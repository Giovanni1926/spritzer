//! File del modello: dove stanno, download con controllo SHA-256, eliminazione.
//!
//! Il modello scaricato sta in `%LOCALAPPDATA%\spritzer\prose\<nome>\`. Ogni file si scrive a parte
//! (`.part`), si controlla e poi prende il suo nome; `.ready`, scritto per ultimo, dice che ci sono
//! tutti e sono quelli attesi. Solo pesi e testo: niente archivi, exe o DLL.
//!
//! Ogni versione di Spritzer scarica un modello preciso: uno nuovo arriva con la versione che lo sa
//! leggere. Per cambiarlo: `scripts/publish-model.ps1` crea la release con i quattro file e stampa
//! [`NAME`], [`BASE_URL`] e [`FILES`]; il nome di prima passa in [`PREVIOUS`].

use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::{Duration, SystemTime};

use sha2::{Digest, Sha256};

use crate::boundary::platform::http;
use crate::entity::i18n::{fill, tr};

/// Nome del modello e della sua cartella.
pub const NAME: &str = "smallmonk-nli-v6";
/// Release GitHub con i file del modello (stesso repository di `update.rs`), con il nome del modello.
pub const BASE_URL: &str = "https://github.com/Giovanni1926/spritzer/releases/download/smallmonk-nli-v6";
/// Modelli delle versioni di prima, dal più recente. Se ce n'è uno su disco si usa finché non si
/// scarica quello nuovo, poi si elimina. Un nome che non è qui (una versione dopo) non si tocca.
pub const PREVIOUS: &[&str] = &[];
/// Attesa massima di ogni passo della rete.
const TIMEOUT_MS: u32 = 30_000;
const READY: &str = ".ready";
/// I `.part` più vecchi sono di un download interrotto.
const STALE: Duration = Duration::from_secs(60 * 60);

pub const WEIGHTS: &str = "model.safetensors";
pub const CONFIG: &str = "config.json";
pub const TOKENIZER: &str = "tokenizer.json";
pub const PROFILE: &str = "model.json";

/// File da scaricare, con quello che ci si aspetta di ricevere.
#[derive(Clone, Copy, Debug)]
pub struct Item {
    pub name: &'static str,
    pub bytes: u64,
    pub sha256: &'static str,
}

/// I piccoli prima: se la release non c'è lo si scopre subito.
pub const FILES: &[Item] = &[
    Item { name: PROFILE, bytes: 153, sha256: "2ae6fb498d4924cda1abe98db5973be2e6317358dc05dbc1014e2cb812c214f9" },
    Item { name: CONFIG, bytes: 1_142, sha256: "f044092ba88cf7401feab65c3e4d50911bb83c6b3b715caca584a965e39ec574" },
    Item { name: TOKENIZER, bytes: 1_372_713, sha256: "42bc0f94030f42ded2eaebb53b7450d30e7fd78a026a36f87150202fbe7d3fbd" },
    Item { name: WEIGHTS, bytes: 93_378_808, sha256: "97afa982a0a2c5f0d4de70e441f61f45ab76b799921cda02d27b727cc27b3c4b" },
];

/// Byte da scaricare in tutto.
pub fn total(files: &[Item]) -> u64 {
    files.iter().map(|f| f.bytes).sum()
}

/// Megabyte come li conta Windows, arrotondati.
pub fn megabytes(bytes: u64) -> u64 {
    (bytes + (1 << 19)) >> 20
}

/// Cartella del modello `name` scaricato; `None` se `%LOCALAPPDATA%` non c'è. Non la crea.
pub fn dir(name: &str) -> Option<PathBuf> {
    let base = std::env::var_os("LOCALAPPDATA").filter(|v| !v.is_empty())?;
    Some(PathBuf::from(base).join("spritzer").join("prose").join(name))
}

/// `true` se in `dir` c'è per intero un modello di [`PREVIOUS`]: i nomi dei file sono sempre quelli.
pub fn complete(dir: &Path) -> bool {
    dir.join(READY).is_file() && FILES.iter().all(|f| dir.join(f.name).is_file())
}

/// Contenuto di `.ready`: gli SHA-256 dei file, uno per riga.
fn receipt(files: &[Item]) -> String {
    files.iter().map(|f| format!("{}  {}\n", f.sha256, f.name)).collect()
}

/// Byte occupati, se i file ci sono tutti e sono quelli di `files`.
pub fn installed(dir: &Path, files: &[Item]) -> Option<u64> {
    let ready = fs::read_to_string(dir.join(READY)).ok()?;
    let whole = ready == receipt(files) && files.iter().all(|f| fs::metadata(dir.join(f.name)).is_ok_and(|m| m.len() == f.bytes));
    whole.then(|| total(files))
}

/// Elimina il modello scaricato: solo i file dell'elenco, poi la cartella se resta vuota.
pub fn delete(dir: &Path, files: &[Item]) -> io::Result<()> {
    let gone = |r: io::Result<()>| r.or_else(|e| if e.kind() == io::ErrorKind::NotFound { Ok(()) } else { Err(e) });
    gone(fs::remove_file(dir.join(READY)))?;
    for f in files {
        gone(fs::remove_file(dir.join(f.name)))?;
    }
    remove_parts(dir, files, Duration::ZERO);
    let _ = fs::remove_dir(dir);
    Ok(())
}

/// Toglie i `.part` dei file dell'elenco fermi da almeno `age`.
fn remove_parts(dir: &Path, files: &[Item], age: Duration) {
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str().filter(|n| n.ends_with(".part")) else { continue };
        let ours = files.iter().any(|f| name.strip_prefix(f.name).is_some_and(|r| r.starts_with('.')));
        let modified = entry.metadata().and_then(|m| m.modified()).ok();
        let old = modified.and_then(|t| SystemTime::now().duration_since(t).ok()).is_some_and(|d| d >= age);
        if ours && (old || age.is_zero()) {
            let _ = fs::remove_file(entry.path());
        }
    }
}

/// Perché il download non è riuscito.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failure {
    /// Annullato da chi l'ha chiesto.
    Canceled,
    /// Rete assente, server irraggiungibile o connessione caduta.
    Network(String),
    /// Il server ha risposto con un errore.
    Status(u32),
    DiskFull,
    /// Cartella o file non scrivibili.
    Disk(String),
    /// Dimensione o SHA-256 diversi da quelli attesi.
    Unexpected(&'static str),
}

impl Failure {
    /// Spiegazione nella lingua dell'interfaccia.
    pub fn message(&self) -> String {
        match self {
            Failure::Canceled => tr("Download annullato").to_string(),
            Failure::Network(why) => fill("Rete assente o server non raggiungibile ({})", &[why]),
            Failure::Status(404) => tr("Il modello non è disponibile sul server (HTTP 404)").to_string(),
            Failure::Status(code) => fill("Il server ha risposto con un errore (HTTP {})", &[&code.to_string()]),
            Failure::DiskFull => fill("Spazio su disco insufficiente: servono {} MB", &[&megabytes(total(FILES)).to_string()]),
            Failure::Disk(why) => fill("Non riesco a scrivere il modello ({})", &[why]),
            Failure::Unexpected(name) => fill("Il file scaricato {} è diverso da quello atteso", &[name]),
        }
    }
}

impl From<io::Error> for Failure {
    fn from(e: io::Error) -> Self {
        match e.kind() {
            io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => Failure::DiskFull,
            _ => Failure::Disk(e.to_string()),
        }
    }
}

/// Chi scarica: indirizzo e ricevitore dei pezzi, come [`http::download`].
pub type Get<'a> = &'a dyn Fn(&str, &mut dyn FnMut(&[u8]) -> bool) -> Result<http::Download, String>;

/// Scarica da GitHub; vedi [`fetch`].
pub fn get(url: &str, chunk: &mut dyn FnMut(&[u8]) -> bool) -> Result<http::Download, String> {
    http::download(url, TIMEOUT_MS, chunk)
}

/// Scarica in `dir` i file che mancano. `progress` riceve i byte già a posto; `cancel` ferma tutto
/// al prossimo pezzo. Bloccante. Se non riesce, in `dir` non resta niente di incompleto con il nome
/// vero e senza `.ready` il modello non vale.
pub fn fetch(dir: &Path, base_url: &str, files: &[Item], get: Get, cancel: &AtomicBool, progress: &mut dyn FnMut(u64)) -> Result<(), Failure> {
    fs::create_dir_all(dir)?;
    remove_parts(dir, files, STALE);
    match fs::remove_file(dir.join(READY)) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e.into()),
        _ => {}
    }
    let mut done = 0;
    for file in files {
        if cancel.load(Ordering::Relaxed) {
            return Err(Failure::Canceled);
        }
        if !already_there(&dir.join(file.name), file) {
            fetch_one(dir, base_url, file, get, cancel, &mut |n| progress(done + n))?;
        }
        done += file.bytes;
        progress(done);
    }
    if cancel.load(Ordering::Relaxed) {
        return Err(Failure::Canceled);
    }
    let part = part_path(dir, READY);
    fs::write(&part, receipt(files)).and_then(|()| fs::rename(&part, dir.join(READY))).map_err(|e| {
        let _ = fs::remove_file(&part);
        e.into()
    })
}

/// Nome provvisorio, diverso a ogni tentativo: un download annullato può finire dopo il successivo.
fn part_path(dir: &Path, name: &str) -> PathBuf {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    dir.join(format!("{name}.{}-{}.part", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)))
}

fn fetch_one(dir: &Path, base_url: &str, file: &Item, get: Get, cancel: &AtomicBool, progress: &mut dyn FnMut(u64)) -> Result<(), Failure> {
    let part = part_path(dir, file.name);
    let written = write_part(&part, &format!("{base_url}/{}", file.name), file, get, cancel, progress);
    let moved = written.and_then(|()| fs::rename(&part, dir.join(file.name)).map_err(Failure::from));
    if moved.is_err() {
        let _ = fs::remove_file(&part);
    }
    moved
}

fn write_part(part: &Path, url: &str, file: &Item, get: Get, cancel: &AtomicBool, progress: &mut dyn FnMut(u64)) -> Result<(), Failure> {
    let mut out = File::create(part)?;
    // Lo spazio si riserva subito: se il disco è pieno lo si sa prima di scaricare.
    out.set_len(file.bytes)?;
    let (mut hash, mut done, mut trouble) = (Sha256::new(), 0u64, None);
    let end = get(url, &mut |bytes| {
        if cancel.load(Ordering::Relaxed) {
            trouble = Some(Failure::Canceled);
        } else if done + bytes.len() as u64 > file.bytes {
            trouble = Some(Failure::Unexpected(file.name));
        } else if let Err(e) = out.write_all(bytes) {
            trouble = Some(e.into());
        } else {
            hash.update(bytes);
            done += bytes.len() as u64;
            progress(done);
        }
        trouble.is_none()
    });
    if let Some(trouble) = trouble {
        return Err(trouble);
    }
    match end {
        Ok(http::Download::Done) => {}
        Ok(http::Download::Stopped) => return Err(Failure::Canceled),
        Ok(http::Download::Status(code)) => return Err(Failure::Status(code)),
        Err(why) => return Err(Failure::Network(why)),
    }
    if done != file.bytes || hex(&hash.finalize()) != file.sha256 {
        return Err(Failure::Unexpected(file.name));
    }
    out.sync_all()?;
    Ok(())
}

/// `true` se il file è già quello atteso (un download precedente si è fermato dopo).
fn already_there(path: &Path, file: &Item) -> bool {
    let same = || -> io::Result<bool> {
        let mut input = File::open(path)?;
        if input.metadata()?.len() != file.bytes {
            return Ok(false);
        }
        let (mut hash, mut buf) = (Sha256::new(), vec![0u8; 256 * 1024]);
        loop {
            match input.read(&mut buf)? {
                0 => return Ok(hex(&hash.finalize()) == file.sha256),
                n => hash.update(&buf[..n]),
            }
        }
    };
    same().unwrap_or(false)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// File finti per i test, con lo SHA-256 giusto.
#[cfg(test)]
pub fn sample(contents: &[(&'static str, Vec<u8>)]) -> Vec<Item> {
    let sha = |bytes: &[u8]| -> &'static str { hex(&Sha256::digest(bytes)).leak() };
    contents.iter().map(|(name, bytes)| Item { name, bytes: bytes.len() as u64, sha256: sha(bytes) }).collect()
}

/// Cartella temporanea vuota, tolta alla fine del test.
#[cfg(test)]
pub struct TempDir(pub PathBuf);

#[cfg(test)]
impl TempDir {
    pub fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("spritzer-prose-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

#[cfg(test)]
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    fn contents() -> Vec<(&'static str, Vec<u8>)> {
        vec![(PROFILE, b"{}".to_vec()), (WEIGHTS, (0..50_000u32).map(|i| (i % 251) as u8).collect())]
    }

    fn names(dir: &Path) -> Vec<String> {
        let mut all: Vec<String> = fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        all.sort();
        all
    }

    /// Serve i contenuti a pezzi di 4096 byte, segnando gli indirizzi chiesti.
    fn source(contents: Vec<(&'static str, Vec<u8>)>, asked: &RefCell<Vec<String>>) -> impl Fn(&str, &mut dyn FnMut(&[u8]) -> bool) -> Result<http::Download, String> {
        move |url, chunk| {
            asked.borrow_mut().push(url.to_string());
            let Some((_, bytes)) = contents.iter().find(|(n, _)| url.ends_with(&format!("/{n}"))) else { return Ok(http::Download::Status(404)) };
            for part in bytes.chunks(4096) {
                if !chunk(part) {
                    return Ok(http::Download::Stopped);
                }
            }
            Ok(http::Download::Done)
        }
    }

    #[test]
    fn list_matches_the_folder_layout() {
        assert_eq!(FILES.len(), 4);
        assert_eq!(total(FILES), 94_752_816);
        assert!(FILES.iter().all(|f| f.sha256.len() == 64 && f.bytes > 0));
        assert!(BASE_URL.starts_with("https://") && BASE_URL.ends_with(&format!("/{NAME}")));
        // Un tag che comincia per «v» farebbe partire la pipeline di rilascio dell'app.
        assert!(!NAME.starts_with('v') && !PREVIOUS.contains(&NAME));
        if let Some(dir) = dir(NAME) {
            assert!(dir.ends_with(format!("spritzer/prose/{NAME}")));
        }
    }

    #[test]
    fn fetch_verifies_renames_and_marks_ready() {
        let tmp = TempDir::new("ok");
        let dir = tmp.0.join("nuova");
        let (files, asked) = (sample(&contents()), RefCell::default());
        let mut steps = Vec::new();
        fetch(&dir, "http://x", &files, &source(contents(), &asked), &AtomicBool::new(false), &mut |n| steps.push(n)).unwrap();
        assert_eq!(names(&dir), [READY, PROFILE, WEIGHTS]);
        assert_eq!(fs::read(dir.join(WEIGHTS)).unwrap(), contents()[1].1);
        assert_eq!(installed(&dir, &files), Some(50_002));
        assert!(steps.is_sorted() && steps.last() == Some(&50_002) && steps.len() > 10);
        assert_eq!(*asked.borrow(), ["http://x/model.json", "http://x/model.safetensors"]);
        // Con un elenco nuovo quello scaricato non vale più.
        assert_eq!(installed(&dir, &sample(&[(PROFILE, b"[]".to_vec())])), None);
        // I file già giusti non si riscaricano.
        fs::remove_file(dir.join(PROFILE)).unwrap();
        assert_eq!(installed(&dir, &files), None);
        asked.borrow_mut().clear();
        fetch(&dir, "http://x", &files, &source(contents(), &asked), &AtomicBool::new(false), &mut |_| {}).unwrap();
        assert_eq!(*asked.borrow(), ["http://x/model.json"]);
        // L'eliminazione lascia stare il resto.
        fs::write(dir.join("mio.txt"), "x").unwrap();
        delete(&dir, &files).unwrap();
        assert_eq!(names(&dir), ["mio.txt"]);
        fs::remove_file(dir.join("mio.txt")).unwrap();
        delete(&dir, &files).unwrap();
        assert!(!dir.exists());
        delete(&dir, &files).unwrap();
    }

    #[test]
    fn wrong_or_partial_files_are_refused() {
        let files = sample(&contents());
        let mut changed = contents();
        changed[1].1[40_000] ^= 1;
        let mut long = contents();
        long[1].1.push(0);
        let mut short = contents();
        short[1].1.truncate(30_000);
        for (what, served) in [("cambiato", changed), ("lungo", long), ("corto", short)] {
            let tmp = TempDir::new(what);
            let asked = RefCell::default();
            let end = fetch(&tmp.0, "http://x", &files, &source(served, &asked), &AtomicBool::new(false), &mut |_| {});
            assert_eq!(end, Err(Failure::Unexpected(WEIGHTS)), "{what}");
            assert_eq!(names(&tmp.0), [PROFILE], "{what}");
            assert_eq!(installed(&tmp.0, &files), None);
        }
    }

    #[test]
    fn network_status_and_cancel_leave_nothing_behind() {
        let files = sample(&contents());
        let tmp = TempDir::new("stop");
        // Un `.part` appena scritto può essere di un'altra finestra; uno altrui non si tocca.
        fs::write(tmp.0.join("altro.part"), "x").unwrap();
        let missing = |_: &str, _: &mut dyn FnMut(&[u8]) -> bool| Ok(http::Download::Status(404));
        assert_eq!(fetch(&tmp.0, "http://x", &files, &missing, &AtomicBool::new(false), &mut |_| {}), Err(Failure::Status(404)));
        let dropped = |_: &str, chunk: &mut dyn FnMut(&[u8]) -> bool| {
            chunk(b"{");
            Err("connessione interrotta".to_string())
        };
        assert_eq!(fetch(&tmp.0, "http://x", &files, &dropped, &AtomicBool::new(false), &mut |_| {}), Err(Failure::Network("connessione interrotta".into())));
        let (cancel, asked) = (AtomicBool::new(false), RefCell::default());
        let mut last = 0;
        let end = fetch(&tmp.0, "http://x", &files, &source(contents(), &asked), &cancel, &mut |n| {
            last = n;
            if n > 20_000 {
                cancel.store(true, Ordering::Relaxed);
            }
        });
        assert_eq!(end, Err(Failure::Canceled));
        assert!(last < 30_000, "si ferma al pezzo dopo: {last}");
        assert_eq!(names(&tmp.0), ["altro.part", PROFILE]);
        fs::write(tmp.0.join("model.json.1-1.part"), "x").unwrap();
        remove_parts(&tmp.0, &files, STALE);
        assert_eq!(names(&tmp.0).len(), 3, "un .part recente resta");
        delete(&tmp.0, &files).unwrap();
        assert_eq!(names(&tmp.0), ["altro.part"]);
    }

    #[test]
    fn disk_errors_are_told_apart() {
        assert_eq!(Failure::from(io::Error::from(io::ErrorKind::StorageFull)), Failure::DiskFull);
        // 112 = ERROR_DISK_FULL
        assert_eq!(Failure::from(io::Error::from_raw_os_error(112)), Failure::DiskFull);
        assert!(matches!(Failure::from(io::Error::from(io::ErrorKind::PermissionDenied)), Failure::Disk(_)));
        assert!(Failure::DiskFull.message().contains("90 MB"));
        let tmp = TempDir::new("disk");
        let file = tmp.0.join("occupato");
        fs::write(&file, "x").unwrap();
        let end = fetch(&file, "http://x", &sample(&contents()), &|_, _| Ok(http::Download::Done), &AtomicBool::new(false), &mut |_| {});
        assert!(matches!(end, Err(Failure::Disk(_))), "{end:?}");
    }

    /// Download vero da un server locale, con WinHTTP.
    #[test]
    fn fetch_works_over_http() {
        let served = contents();
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://127.0.0.1:{}/rel", listener.local_addr().unwrap().port());
        let files = sample(&served);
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
                let body = served.iter().find(|(n, _)| line.contains(&format!("/rel/{n} "))).map(|(_, b)| b.as_slice());
                let status = if body.is_some() { "200 OK" } else { "404 Not Found" };
                let body = body.unwrap_or_default();
                let _ = sock.write_all(format!("HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()).as_bytes());
                let _ = sock.write_all(body);
            }
        });
        let tmp = TempDir::new("http");
        let never = AtomicBool::new(false);
        fetch(&tmp.0, &base, &files, &get, &never, &mut |_| {}).unwrap();
        assert_eq!(installed(&tmp.0, &files), Some(50_002));
        let other = sample(&[("nonce.bin", vec![1])]);
        assert_eq!(fetch(&tmp.0, &base, &other, &get, &never, &mut |_| {}), Err(Failure::Status(404)));
    }
}
