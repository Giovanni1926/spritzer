//! Prima indicizzazione e compattazione (piano §4 e §4-quater): legge i file a lotti su più
//! worker a priorità di CPU bassa (I/O normale, vedi `os::set_low_priority`), estrae i `FileFacts` (`entity::index::facts`), costruisce lo
//! `SpxData` (la scrittura con `store::write_atomic` la fa il chiamante). Interrompibile in ogni
//! momento; avanzamento con `progress(fatti, totali)`.
//!
//! Ondata 2, agente 2b.

use super::store;
use crate::boundary::platform::os::set_low_priority;
use crate::entity::index::spx::SpxData;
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

/// Accumulatore a mappe: costruisce le liste di `SpxData` senza inserimenti in mezzo ai vettori.
#[derive(Default)]
struct Acc {
    defs: HashMap<String, Vec<DefLoc>>,
    ids: HashMap<String, Vec<(FileId, u8)>>,
    tris: HashMap<u32, Vec<u32>>,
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
    }

    fn into_data(self, root: String, files: Vec<FileEntry>) -> SpxData {
        let mut data = SpxData {
            root,
            files,
            defs: self.defs.into_iter().collect(),
            ids: self.ids.into_iter().collect(),
            trigrams: self.tris.into_iter().collect(),
        };
        finish(&mut data);
        data
    }
}

/// Numero di worker: fra 4 e 8 secondo i core. Il lavoro è dominato dall'apertura dei file
/// (con l'antivirus ~100 ms a file la prima volta, quasi tutto in attesa): misurato su 78 000
/// file, 8 lettori rendono circa il doppio di 4, oltre non si guadagna (16-32 peggiorano).
fn workers() -> usize {
    let cores = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4);
    cores.clamp(4, 8)
}

/// Legge un file e ne estrae i fatti; `None` se troppo grande, binario o non leggibile. I file
/// binari per estensione non si aprono nemmeno.
fn read_facts(path: &Path, entry: &FileEntry, buf: &mut Vec<u8>) -> Option<FileFacts> {
    if entry.size > MAX_FILE_BYTES || facts::binary_ext(&entry.path) {
        return None;
    }
    buf.clear();
    let file = std::fs::File::open(path).ok()?;
    file.take(MAX_FILE_BYTES + 1).read_to_end(buf).ok()?;
    if buf.len() as u64 > MAX_FILE_BYTES || facts::is_binary(buf) {
        return None;
    }
    let text = String::from_utf8_lossy(buf);
    Some(facts::extract(entry.lang, &text))
}

/// Costruisce l'indice completo dei `files` (ordinati, da `discover`). `None` se annullato.
/// Finché `paused` è vero i worker aspettano fra un file e l'altro (senza leggere né consumare
/// CPU); l'annullamento vale anche in pausa.
pub fn build(root: &Path, files: Vec<FileEntry>, cancel: &AtomicBool, paused: &AtomicBool, progress: &dyn Fn(u32, u32)) -> Option<SpxData> {
    let total = files.len();
    let next = AtomicUsize::new(0);
    let mut acc = Acc::default();
    let mut cancelled = false;
    {
        let files = &files;
        let next = &next;
        let (tx, rx) = mpsc::sync_channel::<(usize, Option<FileFacts>)>(256);
        std::thread::scope(|s| {
            for _ in 0..workers() {
                let tx = tx.clone();
                s.spawn(move || {
                    set_low_priority(true);
                    let mut buf: Vec<u8> = Vec::new();
                    loop {
                        let start = next.fetch_add(BATCH, Ordering::Relaxed);
                        if start >= files.len() {
                            return;
                        }
                        let end = (start + BATCH).min(files.len());
                        for (i, entry) in files.iter().enumerate().take(end).skip(start) {
                            while paused.load(Ordering::Relaxed) && !cancel.load(Ordering::Relaxed) {
                                std::thread::sleep(PAUSE_POLL);
                            }
                            if cancel.load(Ordering::Relaxed) {
                                return;
                            }
                            let f = read_facts(&root.join(&entry.path), entry, &mut buf);
                            if tx.send((i, f)).is_err() {
                                return;
                            }
                        }
                    }
                });
            }
            drop(tx);
            let mut done = 0usize;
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
                        done += 1;
                        if last.elapsed() >= Duration::from_millis(100) {
                            progress(done as u32, total as u32);
                            last = Instant::now();
                        }
                    }
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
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
        return None;
    }
    progress(total as u32, total as u32);
    Some(acc.into_data(store::root_key(root), files))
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
            build(&dir, files, &cancel, &paused, &|d, _| *done.lock().unwrap() = d)
        });
        assert!(t.elapsed() >= Duration::from_millis(400));
        assert!(data.unwrap().defs.iter().any(|(n, _)| n == "Alpha"));
        // Annullare vale anche in pausa.
        let paused = AtomicBool::new(true);
        let cancel = AtomicBool::new(true);
        assert!(build(&dir, setup(&dir), &cancel, &paused, &|_, _| {}).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn build_folder() {
        let dir = tmpdir("build");
        let files = setup(&dir);
        let mut files = files;
        files[4].size = MAX_FILE_BYTES + 1;
        let cancel = AtomicBool::new(false);
        let data = build(&dir, files, &cancel, &AtomicBool::new(false), &|_, _| {}).unwrap();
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
        assert!(build(&dir, files, &cancel, &AtomicBool::new(false), &|_, _| {}).is_none());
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
        let data = build(&dir, files, &cancel, &AtomicBool::new(false), &|d, t| *last.lock().unwrap() = (d, t)).unwrap();
        sorted_ok(&data);
        assert_eq!(*last.lock().unwrap(), (100, 100));
        assert_eq!(data.defs.len(), 100);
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
}