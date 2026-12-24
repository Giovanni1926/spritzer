//! Prima indicizzazione e compattazione (piano §4 e §4-quater): legge i file a lotti su più
//! worker a priorità di CPU bassa (vedi `os::set_low_priority`), estrae i `FileFacts`
//! (`entity::index::facts`), costruisce lo `SpxData` (la scrittura con `store::write_atomic` la
//! fa il chiamante). Il profilo `IndexSpeed` (`index_speed` in `config.toml`) decide quanti
//! lettori, la pausa fra un file e l'altro (in `gentle` cresce quando le letture rallentano) e
//! la priorità di I/O dei file aperti. Interrompibile in ogni momento; avanzamento con
//! `progress(fatti, totali)`.
//!
//! Con [`build_resumable`] la prima indicizzazione salva ogni tanto un checkpoint (`.spx.part`,
//! stesso formato, i file non ancora letti con dimensione [`NOT_READ`]) e alla ripartenza
//! dell'app riprende da lì: su 80 000 file con l'antivirus la prima indicizzazione dura mezz'ora
//! e ricominciarla a ogni riavvio la renderebbe infinita.
//!
//! Ondata 2, agente 2b.

use super::{file_io_priority, store};
use crate::boundary::platform::os::{set_file_io_priority, set_low_priority};
use crate::entity::config::IndexSpeed;
use crate::entity::index::spx::{self, SpxData};
use crate::entity::index::{facts, DefLoc, FileEntry, FileFacts, FileId, BUCKET_SHIFT, MAX_FILE_BYTES};
use std::collections::HashMap;
use std::io::Read;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// File presi da un worker a ogni giro del contatore.
const BATCH: usize = 16;
/// Ogni quanto un worker in pausa guarda se ripartire.
const PAUSE_POLL: Duration = Duration::from_millis(100);
/// Dimensione dei file non ancora letti in un checkpoint: nessun file vero la ha, quindi alla
/// ripresa non coincide mai con quella sul disco e il file si legge.
pub const NOT_READ: u64 = u64::MAX;
/// Intervallo minimo fra due checkpoint; si allunga se scriverli costa (al più ~1/10 del tempo).
const CHECKPOINT_GAP: Duration = Duration::from_secs(30);

/// Accumulatore a mappe: costruisce le liste di `SpxData` senza inserimenti in mezzo ai vettori.
#[derive(Default)]
struct Acc {
    defs: HashMap<String, Vec<DefLoc>>,
    ids: HashMap<String, Vec<(FileId, u8)>>,
    tris: HashMap<u32, Vec<u32>>,
    cfg_tests: Vec<(FileId, u32)>,
}

impl Acc {
    fn add(&mut self, file: FileId, f: &FileFacts) {
        for d in &f.defs {
            self.defs.entry(d.name.clone()).or_default().push(DefLoc { file, line: d.line, col: d.col, kind: d.kind });
        }
        for (name, ctx) in &f.ids {
            match self.ids.get_mut(name) {
                Some(v) => v.push((file, *ctx)),
                None => {
                    self.ids.insert(name.clone(), vec![(file, *ctx)]);
                }
            }
        }
        let bucket = file >> BUCKET_SHIFT;
        for t in &f.trigrams {
            let v = self.tris.entry(*t).or_default();
            if v.last() != Some(&bucket) {
                v.push(bucket);
            }
        }
        if let Some(line) = f.cfg_test {
            self.cfg_tests.push((file, line));
        }
    }

    /// Il contrario di [`Acc::into_data`] (le chiavi di `data` sono già uniche).
    fn from_data(data: SpxData) -> Acc {
        Acc {
            defs: data.defs.into_iter().collect(),
            ids: data.ids.into_iter().collect(),
            tris: data.trigrams.into_iter().collect(),
            cfg_tests: data.cfg_tests,
        }
    }

    fn into_data(self, root: String, files: Vec<FileEntry>) -> SpxData {
        let mut data = SpxData {
            root,
            files,
            defs: self.defs.into_iter().collect(),
            ids: self.ids.into_iter().collect(),
            trigrams: self.tris.into_iter().collect(),
            cfg_tests: self.cfg_tests,
        };
        finish(&mut data);
        data
    }
}

/// Numero di worker secondo il profilo (`IndexSpeed::builder_workers`): fra 4 e 8 in `fast` come
/// prima, al più 4 in `normal`, al più 2 in `gentle`. Il lavoro è dominato dall'apertura dei
/// file (con l'antivirus ~100 ms a file la prima volta, quasi tutto in attesa): misurato su
/// 78 000 file, 8 lettori rendono circa il doppio di 4, oltre non si guadagna (16-32 peggiorano).
fn workers(speed: IndexSpeed) -> usize {
    let cores = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4);
    speed.builder_workers(cores)
}

/// Soglie dell'adattamento dei `gentle`: sopra [`SLOW_READ`] la pausa cresce, sotto
/// [`FAST_READ`] torna verso la base; in mezzo resta com'è.
const SLOW_READ: Duration = Duration::from_millis(60);
const FAST_READ: Duration = Duration::from_millis(15);

/// Pausa fra un file e l'altro nei worker: base del profilo e, in `gentle`, adattiva (cresce se
/// le letture rallentano, torna alla base quando tornano veloci). Così quando il disco è sotto
/// pressione (antivirus, build, altro I/O) l'indicizzazione allarga i vuoti fra gli accessi e
/// lascia passare Esplora risorse e la barra di Start.
struct Pacer {
    base: Duration,
    max: Duration,
    step: Duration,
    pause: Duration,
}

impl Pacer {
    fn of(speed: IndexSpeed) -> Self {
        let base = speed.file_pause();
        Pacer { base, max: speed.max_file_pause(), step: speed.pause_step(), pause: base }
    }

    fn pause(&self) -> Duration {
        self.pause
    }

    /// Aggiorna la pausa secondo la durata dell'ultima lettura (solo per i profili adattivi).
    fn observe(&mut self, read: Duration) {
        if self.max <= self.base {
            return;
        }
        if read >= SLOW_READ {
            self.pause = (self.pause + self.step).min(self.max);
        } else if read <= FAST_READ {
            self.pause = self.pause.saturating_sub(self.step).max(self.base);
        }
    }

    /// Dorme la pausa corrente a pezzi, per rispondere subito a pausa e annullamento. `false` se
    /// annullato; la pausa vera (quando `paused` è vero) la fa il giro del worker prima del file.
    fn wait(&self, paused: &AtomicBool, cancel: &AtomicBool) -> bool {
        let pause = self.pause();
        if pause.is_zero() {
            return !cancel.load(Ordering::Relaxed);
        }
        let deadline = Instant::now() + pause;
        loop {
            if cancel.load(Ordering::Relaxed) {
                return false;
            }
            if paused.load(Ordering::Relaxed) {
                return true;
            }
            let now = Instant::now();
            if now >= deadline {
                return true;
            }
            std::thread::sleep((deadline - now).min(PAUSE_POLL));
        }
    }
}

/// Legge un file e ne estrae i fatti; `None` se troppo grande, binario o non leggibile. I file
/// binari per estensione non si aprono nemmeno. La priorità di I/O del file aperto dipende dal
/// profilo (`IndexSpeed`), prima della lettura del contenuto.
fn read_facts(path: &Path, entry: &FileEntry, buf: &mut Vec<u8>, speed: IndexSpeed) -> Option<FileFacts> {
    if entry.size > MAX_FILE_BYTES || facts::binary_ext(&entry.path) {
        return None;
    }
    buf.clear();
    let file = std::fs::File::open(path).ok()?;
    if let Some(prio) = file_io_priority(speed) {
        let _ = set_file_io_priority(&file, prio);
    }
    file.take(MAX_FILE_BYTES + 1).read_to_end(buf).ok()?;
    if buf.len() as u64 > MAX_FILE_BYTES || facts::is_binary(buf) {
        return None;
    }
    let text = String::from_utf8_lossy(buf);
    Some(facts::extract(entry.lang, &text))
}

/// Costruisce l'indice completo dei `files` (ordinati, da `discover`) alla velocità `speed`.
/// `None` se annullato. Finché `paused` è vero i worker aspettano fra un file e l'altro (senza
/// leggere né consumare CPU); l'annullamento vale anche in pausa.
pub fn build(
    root: &Path,
    files: Vec<FileEntry>,
    cancel: &AtomicBool,
    paused: &AtomicBool,
    progress: &dyn Fn(u32, u32),
    speed: IndexSpeed,
) -> Option<SpxData> {
    build_resumable(root, files, cancel, paused, progress, None, None, speed)
}

/// Come [`build`], con un checkpoint in `part`: se c'è (di una costruzione interrotta) i file
/// già letti e non cambiati (stessi dimensione e data) si prendono da lì; durante il lavoro lo si
/// riscrive ogni [`CHECKPOINT_GAP`] o più, quando si entra in pausa e all'annullamento. Il
/// chiamante lo cancella dopo aver scritto l'indice finito. `resumed` diventa vero se la
/// costruzione riparte da un checkpoint (lo mostra la coda delle indicizzazioni).
#[allow(clippy::too_many_arguments)]
pub fn build_resumable(
    root: &Path,
    files: Vec<FileEntry>,
    cancel: &AtomicBool,
    paused: &AtomicBool,
    progress: &dyn Fn(u32, u32),
    part: Option<&Path>,
    resumed: Option<&AtomicBool>,
    speed: IndexSpeed,
) -> Option<SpxData> {
    let total = files.len();
    let key = store::root_key(root);
    let from_part = part.and_then(|p| resume(p, root, &files));
    if let Some(flag) = resumed {
        flag.store(from_part.is_some(), Ordering::Relaxed);
    }
    let (mut acc, mut read) = from_part.unwrap_or_else(|| (Acc::default(), vec![false; total]));
    let todo: Vec<usize> = (0..total).filter(|&i| !read[i]).collect();
    let mut done = total - todo.len();
    if done > 0 {
        progress(done as u32, total as u32);
    }
    let next = AtomicUsize::new(0);
    let mut cancelled = false;
    let mut ck = Checkpoint { last: Instant::now(), gap: CHECKPOINT_GAP, dirty: false, saved_in_pause: false };
    {
        let files = &files;
        let todo = &todo;
        let next = &next;
        let (tx, rx) = mpsc::sync_channel::<(usize, Option<FileFacts>)>(256);
        std::thread::scope(|s| {
            for _ in 0..workers(speed) {
                let tx = tx.clone();
                s.spawn(move || {
                    set_low_priority(true);
                    let mut buf: Vec<u8> = Vec::new();
                    let mut pacer = Pacer::of(speed);
                    loop {
                        let start = next.fetch_add(BATCH, Ordering::Relaxed);
                        if start >= todo.len() {
                            return;
                        }
                        let end = (start + BATCH).min(todo.len());
                        for &i in &todo[start..end] {
                            while paused.load(Ordering::Relaxed) && !cancel.load(Ordering::Relaxed) {
                                std::thread::sleep(PAUSE_POLL);
                            }
                            if cancel.load(Ordering::Relaxed) {
                                return;
                            }
                            let entry = &files[i];
                            let t = Instant::now();
                            let f = read_facts(&root.join(&entry.path), entry, &mut buf, speed);
                            let read = t.elapsed();
                            if tx.send((i, f)).is_err() {
                                return;
                            }
                            pacer.observe(read);
                            if !pacer.wait(paused, cancel) {
                                return;
                            }
                        }
                    }
                });
            }
            drop(tx);
            let mut last = Instant::now();
            loop {
                if cancel.load(Ordering::Relaxed) {
                    cancelled = true;
                    break;
                }
                match rx.recv_timeout(Duration::from_millis(50)) {
                    Ok((i, f)) => {
                        if let Some(f) = f {
                            acc.add(i as FileId, &f);
                        }
                        read[i] = true;
                        ck.dirty = true;
                        done += 1;
                        if last.elapsed() >= Duration::from_millis(100) {
                            progress(done as u32, total as u32);
                            last = Instant::now();
                        }
                        if let Some(p) = part
                            && ck.last.elapsed() >= ck.gap
                        {
                            ck.save(&mut acc, &key, files, &read, p);
                        }
                    }
                    Err(mpsc::RecvTimeoutError::Timeout) => {
                        // In pausa: un checkpoint, così chi chiude l'app in pausa non perde niente.
                        if paused.load(Ordering::Relaxed) {
                            if let Some(p) = part
                                && ck.dirty
                                && !ck.saved_in_pause
                            {
                                ck.save(&mut acc, &key, files, &read, p);
                                ck.saved_in_pause = true;
                            }
                        } else {
                            ck.saved_in_pause = false;
                        }
                    }
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                }
            }
            // Se si esce per annullamento i worker vedono `cancel` o l'invio fallito.
            drop(rx);
        });
        if !cancelled && cancel.load(Ordering::Relaxed) {
            cancelled = true;
        }
    }
    if cancelled {
        if let Some(p) = part
            && ck.dirty
        {
            ck.save(&mut acc, &key, &files, &read, p);
        }
        return None;
    }
    progress(total as u32, total as u32);
    Some(acc.into_data(key, files))
}

/// Quando riscrivere il checkpoint.
struct Checkpoint {
    last: Instant,
    gap: Duration,
    /// File letti dopo l'ultimo checkpoint.
    dirty: bool,
    saved_in_pause: bool,
}

impl Checkpoint {
    /// Scrive in `path` i fatti raccolti finora (i file non letti con dimensione [`NOT_READ`]).
    /// Se scriverlo costa, il prossimo si allontana: al più ~1/10 del tempo va nei checkpoint
    /// (mentre si scrive i worker si fermano a canale pieno).
    fn save(&mut self, acc: &mut Acc, key: &str, files: &[FileEntry], read: &[bool], path: &Path) {
        let t = Instant::now();
        let part_files: Vec<FileEntry> =
            files.iter().zip(read).map(|(f, r)| if *r { f.clone() } else { FileEntry { size: NOT_READ, ..f.clone() } }).collect();
        let data = std::mem::take(acc).into_data(key.to_string(), part_files);
        let _ = store::write_atomic(path, &mut |w| spx::write(&data, &mut &mut *w));
        *acc = Acc::from_data(data);
        self.gap = CHECKPOINT_GAP.max(t.elapsed() * 10);
        self.last = Instant::now();
        self.dirty = false;
    }
}

/// Riprende dal checkpoint `part`: i fatti dei file letti e non cambiati, rimappati sull'elenco
/// `files`, e quali file sono già fatti. `None` se non c'è, non è leggibile o non serve a niente.
fn resume(part: &Path, root: &Path, files: &[FileEntry]) -> Option<(Acc, Vec<bool>)> {
    let old = store::open(part, root).ok()?.read_all().ok()?;
    let read: Vec<bool> = {
        let known: HashMap<&str, &FileEntry> = old.files.iter().filter(|e| e.size != NOT_READ).map(|e| (e.path.as_str(), e)).collect();
        files.iter().map(|f| known.get(f.path.as_str()).is_some_and(|o| o.size == f.size && o.mtime == f.mtime)).collect()
    };
    if !read.contains(&true) {
        return None;
    }
    // Gli altri file (mai letti o cambiati) si tolgono e si rileggono.
    let stale: Vec<(String, Option<FileFacts>)> =
        files.iter().zip(&read).filter(|(_, r)| !**r).map(|(f, _)| (f.path.clone(), None)).collect();
    let data = merge(old, files.to_vec(), stale);
    Some((Acc::from_data(data), read))
}

/// Fonde un indice esistente con i fatti ricalcolati (`changed`: per percorso, `None` = file
/// cancellato) e con l'elenco aggiornato dei file. I `FileId` cambiano: i dati della base si
/// rimappano via percorso. I trigrammi della base sono per bucket di 8 file: per i file
/// invariati si riporta ogni bucket a tutti i file del vecchio bucket ancora presenti (un
/// sovrainsieme: i candidati si verificano comunque sul testo).
pub fn merge(base: SpxData, files: Vec<FileEntry>, changed: Vec<(String, Option<FileFacts>)>) -> SpxData {
    let new_ids: HashMap<&str, FileId> = files.iter().enumerate().map(|(i, e)| (e.path.as_str(), i as FileId)).collect();
    let changed: HashMap<String, Option<FileFacts>> = changed.into_iter().collect();
    // Vecchio FileId -> nuovo FileId (None: cambiato, cancellato o sparito).
    let remap: Vec<Option<FileId>> = base
        .files
        .iter()
        .map(|e| if changed.contains_key(&e.path) { None } else { new_ids.get(e.path.as_str()).copied() })
        .collect();

    let mut acc = Acc::default();
    for (name, locs) in base.defs {
        let v: Vec<DefLoc> =
            locs.into_iter().filter_map(|l| remap.get(l.file as usize).copied().flatten().map(|f| DefLoc { file: f, ..l })).collect();
        if !v.is_empty() {
            acc.defs.insert(name, v);
        }
    }
    for (name, posts) in base.ids {
        let v: Vec<(FileId, u8)> =
            posts.into_iter().filter_map(|(f, c)| remap.get(f as usize).copied().flatten().map(|n| (n, c))).collect();
        if !v.is_empty() {
            acc.ids.insert(name, v);
        }
    }
    for (tri, buckets) in base.trigrams {
        let mut v: Vec<u32> = Vec::new();
        for b in buckets {
            let first = (b as usize) << BUCKET_SHIFT;
            for old in first..(first + (1usize << BUCKET_SHIFT)) {
                if let Some(Some(n)) = remap.get(old) {
                    v.push(*n >> BUCKET_SHIFT);
                }
            }
        }
        if !v.is_empty() {
            v.sort_unstable();
            v.dedup();
            acc.tris.insert(tri, v);
        }
    }
    for (file, line) in base.cfg_tests {
        if let Some(Some(n)) = remap.get(file as usize) {
            acc.cfg_tests.push((*n, line));
        }
    }
    for (path, f) in &changed {
        if let (Some(f), Some(id)) = (f, new_ids.get(path.as_str())) {
            acc.add(*id, f);
        }
    }
    acc.into_data(base.root, files)
}

/// Aggiunge i fatti di un file allo `SpxData` (liste in qualunque ordine: poi si chiama
/// [`finish`]). `build` e `merge` usano un accumulatore a mappe con la stessa logica, più veloce
/// su molti file.
#[cfg(test)]
pub fn add_facts(data: &mut SpxData, file: FileId, facts: &FileFacts) {
    let mut acc = Acc::default();
    acc.add(file, facts);
    for (name, locs) in acc.defs {
        data.defs.push((name, locs));
    }
    for (name, posts) in acc.ids {
        data.ids.push((name, posts));
    }
    for (tri, b) in acc.tris {
        data.trigrams.push((tri, b));
    }
    for (file, line) in acc.cfg_tests {
        data.cfg_tests.push((file, line));
    }
}

/// Ordina per chiave le liste di `data`, unisce le chiavi ripetute e toglie i doppioni
/// (definizioni per file/riga/colonna, posting per file con i contesti uniti, bucket).
pub fn finish(data: &mut SpxData) {
    data.defs.sort_by(|a, b| a.0.cmp(&b.0));
    data.defs = coalesce(std::mem::take(&mut data.defs), |v| {
        v.sort_by_key(|l| (l.file, l.line, l.col));
        v.dedup_by_key(|l| (l.file, l.line, l.col));
    });
    data.ids.sort_by(|a, b| a.0.cmp(&b.0));
    data.ids = coalesce(std::mem::take(&mut data.ids), |v| {
        v.sort_by_key(|p| p.0);
        let mut out: Vec<(FileId, u8)> = Vec::with_capacity(v.len());
        for (f, c) in v.drain(..) {
            match out.last_mut() {
                Some(last) if last.0 == f => last.1 |= c,
                _ => out.push((f, c)),
            }
        }
        *v = out;
    });
    data.trigrams.sort_by_key(|t| t.0);
    data.trigrams = coalesce(std::mem::take(&mut data.trigrams), |v| {
        v.sort_unstable();
        v.dedup();
    });
    data.cfg_tests.sort_by_key(|(f, _)| *f);
    data.cfg_tests.dedup_by_key(|(f, _)| *f);
}

/// Unisce le voci adiacenti con la stessa chiave (lista già ordinata per chiave) e normalizza
/// ogni lista con `norm`.
fn coalesce<K: PartialEq, T>(list: Vec<(K, Vec<T>)>, norm: impl Fn(&mut Vec<T>)) -> Vec<(K, Vec<T>)> {
    let mut out: Vec<(K, Vec<T>)> = Vec::with_capacity(list.len());
    for (k, mut v) in list {
        match out.last_mut() {
            Some(last) if last.0 == k => last.1.append(&mut v),
            _ => out.push((k, v)),
        }
    }
    for (_, v) in out.iter_mut() {
        norm(v);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::index::{SymbolKind, CTX_CODE, CTX_DEF};
    use crate::entity::text::syntax::Lang;

    fn entry(path: &str, lang: Lang) -> FileEntry {
        FileEntry { path: path.to_string(), mtime: 0, size: 10, lang }
    }

    fn tmpdir(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("spritzer-builder-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn ids_of<'a>(d: &'a SpxData, name: &str) -> Option<&'a Vec<(FileId, u8)>> {
        d.ids.iter().find(|(n, _)| n == name).map(|(_, v)| v)
    }

    fn sorted_ok(d: &SpxData) {
        assert!(d.defs.windows(2).all(|w| w[0].0 < w[1].0));
        assert!(d.ids.windows(2).all(|w| w[0].0 < w[1].0));
        assert!(d.trigrams.windows(2).all(|w| w[0].0 < w[1].0));
        for (_, v) in &d.ids {
            assert!(v.windows(2).all(|w| w[0].0 < w[1].0));
        }
        for (_, v) in &d.trigrams {
            assert!(v.windows(2).all(|w| w[0] < w[1]));
        }
        assert!(d.cfg_tests.windows(2).all(|w| w[0].0 < w[1].0));
    }

    fn setup(dir: &Path) -> Vec<FileEntry> {
        std::fs::write(dir.join("a.rs"), "fn Alpha() { beta(); }\n").unwrap();
        std::fs::write(dir.join("b.py"), "def beta():\n    return Alpha()\n").unwrap();
        std::fs::write(dir.join("c.txt"), "solo testo semplice\n").unwrap();
        std::fs::write(dir.join("d.bin"), b"abc\0def").unwrap();
        std::fs::write(dir.join("e.rs"), vec![b'a'; (MAX_FILE_BYTES + 1) as usize]).unwrap();
        vec![
            entry("a.rs", Lang::Rust),
            entry("b.py", Lang::Python),
            entry("c.txt", Lang::Plain),
            entry("d.bin", Lang::Plain),
            entry("e.rs", Lang::Rust),
            entry("missing.rs", Lang::Rust),
        ]
    }

    #[test]
    fn pause_waits_and_resumes() {
        let dir = tmpdir("pause");
        let files = setup(&dir);
        let (cancel, paused) = (AtomicBool::new(false), AtomicBool::new(true));
        let done = std::sync::Mutex::new(0u32);
        let t = Instant::now();
        let data = std::thread::scope(|s| {
            s.spawn(|| {
                std::thread::sleep(Duration::from_millis(400));
                // In pausa nessun file è stato fatto.
                assert_eq!(*done.lock().unwrap(), 0);
                paused.store(false, Ordering::Relaxed);
            });
            build(&dir, files, &cancel, &paused, &|d, _| *done.lock().unwrap() = d, IndexSpeed::Fast)
        });
        assert!(t.elapsed() >= Duration::from_millis(400));
        assert!(data.unwrap().defs.iter().any(|(n, _)| n == "Alpha"));
        // Annullare vale anche in pausa.
        let paused = AtomicBool::new(true);
        let cancel = AtomicBool::new(true);
        assert!(build(&dir, setup(&dir), &cancel, &paused, &|_, _| {}, IndexSpeed::Fast).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn resume_from_checkpoint_reads_only_what_is_missing() {
        let dir = tmpdir("resume");
        let files = setup(&dir);
        let part = dir.join("x.spx.part");
        let key = store::root_key(&dir);
        // Checkpoint finto: a.rs letto (con fatti diversi dal file vero, per vedere che non si
        // rilegge), b.py letto ma poi cambiato (data diversa), il resto non letto.
        let mut acc = Acc::default();
        acc.add(0, &facts::extract(Lang::Rust, "fn Ghost() {}\n"));
        acc.add(1, &facts::extract(Lang::Python, "def stale():\n    pass\n"));
        let read = [true, true, false, false, false, false];
        let mut old = files.clone();
        old[1].mtime = 99;
        let mut ck = Checkpoint { last: Instant::now(), gap: CHECKPOINT_GAP, dirty: true, saved_in_pause: false };
        ck.save(&mut acc, &key, &old, &read, &part);
        let seen = std::sync::Mutex::new(Vec::new());
        let (cancel, paused) = (AtomicBool::new(false), AtomicBool::new(false));
        let flag = AtomicBool::new(false);
        let data = build_resumable(
            &dir,
            files.clone(),
            &cancel,
            &paused,
            &|d, t| seen.lock().unwrap().push((d, t)),
            Some(&part),
            Some(&flag),
            IndexSpeed::Fast,
        )
        .unwrap();
        assert!(flag.load(Ordering::Relaxed), "ripresa dal checkpoint segnalata");
        sorted_ok(&data);
        assert_eq!(data.files, files);
        let names: Vec<&str> = data.defs.iter().map(|(n, _)| n.as_str()).collect();
        assert!(names.contains(&"Ghost") && !names.contains(&"Alpha"), "a.rs dal checkpoint: {names:?}");
        assert!(names.contains(&"beta") && !names.contains(&"stale"), "b.py riletto: {names:?}");
        // L'avanzamento parte dal file già fatto.
        assert_eq!(seen.lock().unwrap().first(), Some(&(1, 6)));
        // Annullando, il checkpoint resta con quello che c'era.
        let cancel = AtomicBool::new(true);
        assert!(build_resumable(&dir, files.clone(), &cancel, &paused, &|_, _| {}, Some(&part), None, IndexSpeed::Fast).is_none());
        assert!(resume(&part, &dir, &files).is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn checkpoint_marks_unread_files() {
        let dir = tmpdir("ckpt");
        let files = setup(&dir);
        let part = dir.join("y.spx.part");
        let mut acc = Acc::default();
        let mut ck = Checkpoint { last: Instant::now(), gap: CHECKPOINT_GAP, dirty: true, saved_in_pause: false };
        ck.save(&mut acc, &store::root_key(&dir), &files, &[false; 6], &part);
        assert!(!ck.dirty && ck.gap >= CHECKPOINT_GAP);
        let r = store::open(&part, &dir).unwrap();
        assert!(r.files().iter().all(|f| f.size == NOT_READ));
        // Niente di letto: non serve riprendere.
        assert!(resume(&part, &dir, &files).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn build_folder() {
        let dir = tmpdir("build");
        let files = setup(&dir);
        let mut files = files;
        files[4].size = MAX_FILE_BYTES + 1;
        let cancel = AtomicBool::new(false);
        let data = build(&dir, files, &cancel, &AtomicBool::new(false), &|_, _| {}, IndexSpeed::Fast).unwrap();
        sorted_ok(&data);
        assert_eq!(data.files.len(), 6);
        assert_eq!(data.root, store::root_key(&dir));
        let alpha = data.defs.iter().find(|(n, _)| n == "Alpha").unwrap();
        assert_eq!(alpha.1.len(), 1);
        assert_eq!(alpha.1[0].file, 0);
        assert_eq!(alpha.1[0].kind, SymbolKind::Fn);
        let beta = data.defs.iter().find(|(n, _)| n == "beta").unwrap();
        assert_eq!(beta.1[0].file, 1);
        let a = ids_of(&data, "alpha").unwrap();
        assert_eq!(a.iter().map(|p| p.0).collect::<Vec<_>>(), vec![0, 1]);
        assert_eq!(a[0].1, CTX_DEF);
        assert_eq!(a[1].1, CTX_CODE);
        // File di testo, binario, grande e mancante: solo c.txt nei trigrammi (bucket 0 per tutti).
        assert!(!data.trigrams.is_empty());
        assert!(ids_of(&data, "aaaaaaaa").is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn build_cancel() {
        let dir = tmpdir("cancel");
        let files = setup(&dir);
        let cancel = AtomicBool::new(true);
        assert!(build(&dir, files, &cancel, &AtomicBool::new(false), &|_, _| {}, IndexSpeed::Fast).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn build_many_files_progress() {
        let dir = tmpdir("many");
        let mut files = Vec::new();
        for i in 0..100 {
            let p = format!("f{i:03}.rs");
            std::fs::write(dir.join(&p), format!("fn func{i}() {{}}\n")).unwrap();
            files.push(entry(&p, Lang::Rust));
        }
        let last = std::sync::Mutex::new((0, 0));
        let cancel = AtomicBool::new(false);
        let data = build(&dir, files, &cancel, &AtomicBool::new(false), &|d, t| *last.lock().unwrap() = (d, t), IndexSpeed::Fast).unwrap();
        sorted_ok(&data);
        assert_eq!(*last.lock().unwrap(), (100, 100));
        assert_eq!(data.defs.len(), 100);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn pacer_adatta_la_pausa_solo_in_gentile() {
        let mut p = Pacer::of(IndexSpeed::Gentle);
        assert_eq!(p.pause(), Duration::from_millis(5));
        // Letture lente: la pausa cresce a passi fino al massimo.
        for expected in [10, 15, 20, 25] {
            p.observe(Duration::from_millis(100));
            assert_eq!(p.pause(), Duration::from_millis(expected));
        }
        p.observe(Duration::from_millis(200));
        assert_eq!(p.pause(), Duration::from_millis(25));
        // Letture veloci: torna alla base, mai sotto.
        for expected in [20, 15, 10, 5, 5] {
            p.observe(Duration::from_millis(1));
            assert_eq!(p.pause(), Duration::from_millis(expected));
        }
        // In mezzo (fra veloce e lento) resta com'è.
        p.observe(Duration::from_millis(100));
        p.observe(Duration::from_millis(30));
        assert_eq!(p.pause(), Duration::from_millis(10));
        // Annullamento e pausa rispondono senza aspettare la fine del ritmo.
        let paused = AtomicBool::new(false);
        let cancel = AtomicBool::new(false);
        assert!(p.wait(&paused, &cancel));
        paused.store(true, Ordering::Relaxed);
        let t = Instant::now();
        assert!(p.wait(&paused, &cancel));
        assert!(t.elapsed() < Duration::from_millis(100));
        cancel.store(true, Ordering::Relaxed);
        assert!(!p.wait(&paused, &cancel));
        // `normal` e `fast` non si adattano (`fast` non ha pausa).
        let mut n = Pacer::of(IndexSpeed::Normal);
        for _ in 0..5 {
            n.observe(Duration::from_millis(100));
            n.observe(Duration::from_millis(1));
        }
        assert_eq!(n.pause(), Duration::from_millis(1));
        let mut f = Pacer::of(IndexSpeed::Fast);
        f.observe(Duration::from_millis(100));
        assert_eq!(f.pause(), Duration::ZERO);
    }

    #[test]
    fn build_gentle_e_fast_stessi_fatti() {
        let dir = tmpdir("gentle");
        let files = setup(&dir);
        let cancel = AtomicBool::new(false);
        let fast = build(&dir, files.clone(), &cancel, &AtomicBool::new(false), &|_, _| {}, IndexSpeed::Fast).unwrap();
        let gentle = build(&dir, files, &cancel, &AtomicBool::new(false), &|_, _| {}, IndexSpeed::Gentle).unwrap();
        sorted_ok(&gentle);
        assert_eq!(gentle, fast);
        // Annullamento anche in gentile.
        let cancel = AtomicBool::new(true);
        assert!(build(&dir, setup(&dir), &cancel, &AtomicBool::new(false), &|_, _| {}, IndexSpeed::Gentle).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn gentle_rispetta_pausa_e_annullamento_fra_i_file() {
        let dir = tmpdir("gentle-pause");
        let mut files = Vec::new();
        for i in 0..10 {
            let p = format!("f{i:02}.rs");
            std::fs::write(dir.join(&p), format!("fn g{i}() {{}}\n")).unwrap();
            files.push(entry(&p, Lang::Rust));
        }
        let cancel = AtomicBool::new(false);
        let paused = AtomicBool::new(true);
        let done = std::sync::Mutex::new(0u32);
        let data = std::thread::scope(|s| {
            s.spawn(|| {
                std::thread::sleep(Duration::from_millis(250));
                // In pausa nessun file è stato fatto.
                assert_eq!(*done.lock().unwrap(), 0);
                paused.store(false, Ordering::Relaxed);
            });
            build(&dir, files.clone(), &cancel, &paused, &|d, _| *done.lock().unwrap() = d, IndexSpeed::Gentle)
        });
        let data = data.unwrap();
        assert_eq!(data.defs.len(), 10);
        assert_eq!(*done.lock().unwrap(), 10);
        let cancel = AtomicBool::new(true);
        assert!(build(&dir, files, &cancel, &AtomicBool::new(false), &|_, _| {}, IndexSpeed::Gentle).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn small() -> SpxData {
        let files = vec![
            entry("a.rs", Lang::Rust),
            entry("b.rs", Lang::Rust),
            entry("c.rs", Lang::Rust),
        ];
        let src = ["fn one() {}\n", "fn two() { one(); }\n", "fn three() { two(); }\n"];
        let mut d = SpxData { root: "r".into(), files, ..SpxData::default() };
        for (i, s) in src.iter().enumerate() {
            add_facts(&mut d, i as FileId, &facts::extract(Lang::Rust, s));
        }
        finish(&mut d);
        d
    }

    #[test]
    fn add_facts_and_finish() {
        let d = small();
        sorted_ok(&d);
        assert_eq!(d.defs.len(), 3);
        assert_eq!(ids_of(&d, "one").unwrap().iter().map(|p| p.0).collect::<Vec<_>>(), vec![0, 1]);
        assert_eq!(ids_of(&d, "two").unwrap().iter().map(|p| p.0).collect::<Vec<_>>(), vec![1, 2]);
    }

    #[test]
    fn merge_rename_add_delete() {
        let base = small();
        // a.rs cancellato, b.rs rinominato in bb.rs (invariato), c.rs modificato, z.rs nuovo.
        let files = vec![entry("bb.rs", Lang::Rust), entry("c.rs", Lang::Rust), entry("z.rs", Lang::Rust)];
        let changed = vec![
            ("a.rs".to_string(), None),
            ("b.rs".to_string(), None),
            ("c.rs".to_string(), Some(facts::extract(Lang::Rust, "fn four() {}\n"))),
            ("z.rs".to_string(), Some(facts::extract(Lang::Rust, "fn five() { four(); }\n"))),
        ];
        // bb.rs non è in base: resta senza fatti (la rinomina arriva come cancellazione + nuovo).
        let m = merge(base, files, changed);
        sorted_ok(&m);
        assert_eq!(m.files.len(), 3);
        let names: Vec<&str> = m.defs.iter().map(|d| d.0.as_str()).collect();
        assert_eq!(names, vec!["five", "four"]);
        assert_eq!(m.defs[0].1[0].file, 2);
        assert_eq!(m.defs[1].1[0].file, 1);
        assert_eq!(ids_of(&m, "four").unwrap().iter().map(|p| p.0).collect::<Vec<_>>(), vec![1, 2]);
        assert!(ids_of(&m, "one").is_none());
    }

    #[test]
    fn merge_keeps_unchanged_with_new_ids() {
        let base = small();
        // Si aggiunge 0_new.rs in testa: gli id degli altri scalano di uno.
        let files =
            vec![entry("0_new.rs", Lang::Rust), entry("a.rs", Lang::Rust), entry("b.rs", Lang::Rust), entry("c.rs", Lang::Rust)];
        let changed = vec![("0_new.rs".to_string(), Some(facts::extract(Lang::Rust, "fn zero() { one(); }\n")))];
        let m = merge(base, files, changed);
        sorted_ok(&m);
        let one = m.defs.iter().find(|d| d.0 == "one").unwrap();
        assert_eq!(one.1[0].file, 1);
        assert_eq!(ids_of(&m, "one").unwrap().iter().map(|p| p.0).collect::<Vec<_>>(), vec![0, 1, 2]);
        let three = m.defs.iter().find(|d| d.0 == "three").unwrap();
        assert_eq!(three.1[0].file, 3);
        // Trigrammi: ogni trigramma presente in precedenza ha un bucket coerente (tutti i file in bucket 0).
        assert!(m.trigrams.iter().all(|(_, b)| b == &vec![0]));
    }

    #[test]
    fn cfg_test_line_segue_i_file_nella_costruzione_e_nel_merge() {
        let src = |n: u32| format!("fn f{n}() {{}}\n#[cfg(test)]\nmod tests {{ fn t{n}() {{ f{n}(); }} }}\n");
        let files = vec![entry("a.rs", Lang::Rust), entry("b.rs", Lang::Rust), entry("c.rs", Lang::Rust)];
        let mut d = SpxData { root: "r".into(), files, ..SpxData::default() };
        for (i, f) in [0u32, 1, 2].iter().enumerate() {
            add_facts(&mut d, i as FileId, &facts::extract(Lang::Rust, &src(*f)));
        }
        finish(&mut d);
        sorted_ok(&d);
        assert_eq!(d.cfg_tests, vec![(0, 1), (1, 1), (2, 1)]);
        // Rinomina/aggiunta: a.rs cancellato, b.rs invariato, c.rs cambiato, z.rs nuovo.
        let files = vec![entry("b.rs", Lang::Rust), entry("c.rs", Lang::Rust), entry("z.rs", Lang::Rust)];
        let changed = vec![
            ("a.rs".to_string(), None),
            ("c.rs".to_string(), Some(facts::extract(Lang::Rust, "fn c() {}\n// niente test\n"))),
            ("z.rs".to_string(), Some(facts::extract(Lang::Rust, "fn z() {}\n\n#[cfg(test)]\nmod tests {}\n"))),
        ];
        let m = merge(d, files, changed);
        sorted_ok(&m);
        assert_eq!(m.cfg_tests, vec![(0, 1), (2, 2)]);
    }
}