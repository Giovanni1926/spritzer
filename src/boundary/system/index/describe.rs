//! Ricerca nel workspace per la risoluzione dalla descrizione a parole (#147, I-12).
//!
//! Implementa [`describe::Workspace`] sopra l'indice del workspace (`.spx`, overlay e scoperta)
//! su un thread del pool delle ricerche, senza mai bloccare il thread della UI. Le corrispondenze
//! fuori dai blocchi `#[cfg(test)]` vengono prima di quelle nei test, così le etichette reali
//! dell'interfaccia non sono coperte dalle stringhe dei test.

use super::discover;
use super::search::{gather, read_text, settle, workers, Cand, Pick, Pre, SpxLookup};
use super::{rel_file, Published, Slot};
use crate::boundary::platform::os::set_low_priority;
use crate::control::input::{Wake, Waker};
use crate::entity::config::IndexSpeed;
use crate::entity::index::plan::{self, Candidates};
use crate::entity::index::{facts, SearchOpts};
use crate::entity::prompt::describe::{self, FileHit, HistoryEntry, Proposal, Workspace};
use crate::entity::text::search::Searcher;
use crate::entity::text::syntax::Lang;
use std::collections::HashSet;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};

const READ_BUF: usize = 64 * 1024;

/// Richiesta asincrona di file probabili dalla descrizione a parole.
#[derive(Clone, Debug)]
pub struct DescribeRequest {
    pub root: PathBuf,
    pub prompt: String,
    pub history: Vec<HistoryEntry>,
}

/// Maniglia di una ricerca descrittiva in corso. Distrutta o annullata, ferma i worker.
pub struct DescribeHandle {
    cancel: Arc<AtomicBool>,
    result: Arc<Mutex<Option<Vec<Proposal>>>>,
}

impl DescribeHandle {
    /// Ritira i risultati quando la ricerca ha finito (`None` se è ancora in corso).
    pub fn take(&self) -> Option<Vec<Proposal>> {
        self.result.lock().unwrap().take()
    }

    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

impl Drop for DescribeHandle {
    fn drop(&mut self) {
        self.cancel();
    }
}

/// Accesso in sola lettura al workspace tramite l'indice e il disco (su thread di background).
struct IndexWorkspace {
    root: PathBuf,
    pubd: Option<Arc<Published>>,
    cancel: Arc<AtomicBool>,
    paths: Vec<String>,
    paths_set: HashSet<String>,
    speed: IndexSpeed,
}

impl IndexWorkspace {
    fn new(root: PathBuf, pubd: Option<Arc<Published>>, cancel: Arc<AtomicBool>, speed: IndexSpeed) -> Self {
        let mut paths: Vec<String> = match &pubd {
            Some(p) if p.complete => {
                let mut v: Vec<String> = p
                    .snap
                    .files
                    .iter()
                    .map(|f| rel_file(f.path))
                    .filter(|rel| !p.dirty.deleted.contains(rel))
                    .collect();
                v.extend(p.dirty.always.iter().map(|rel| rel_file(rel)));
                v
            }
            _ => discover::discover(&root, &cancel, &mut |_| {})
                .into_iter()
                .map(|e| rel_file(&e.path))
                .collect(),
        };
        paths.sort();
        paths.dedup();
        let paths_set = paths.iter().cloned().collect();
        Self { root, pubd, cancel, paths, paths_set, speed }
    }

    fn scan_one(&self, c: &Cand, searcher: &Searcher, pre: Option<&Pre>, buf: &mut Vec<u8>) -> (Vec<FileHit>, Vec<FileHit>) {
        let mut prod = Vec::new();
        let mut test = Vec::new();
        let Some(text) = read_text(&self.root.join(&c.rel), buf, self.speed) else {
            return (prod, test);
        };
        if pre.is_some_and(|p| !p.found_in(&text)) {
            return (prod, test);
        }
        let cfg_test = if c.lang == Lang::Rust { facts::cfg_test_line(&text) } else { None };
        for (idx, raw) in text.split('\n').enumerate() {
            let line = raw.strip_suffix('\r').unwrap_or(raw);
            if searcher.find_in(line, 1).is_empty() {
                continue;
            }
            let hit = FileHit { path: c.rel.clone(), line: idx as u32 + 1, text: line.to_string() };
            if cfg_test.is_some_and(|t| idx >= t as usize) {
                test.push(hit);
            } else {
                prod.push(hit);
            }
        }
        (prod, test)
    }
}

impl Workspace for IndexWorkspace {
    fn paths(&self) -> Vec<String> {
        self.paths.clone()
    }

    fn find(&self, needle: &str, limit: usize) -> Vec<FileHit> {
        if limit == 0 || needle.trim().is_empty() || self.cancel.load(Ordering::Relaxed) {
            return Vec::new();
        }
        let opts = SearchOpts { case_sensitive: false, whole_word: false, regex: false };
        let Ok(Some(searcher)) = Searcher::new(needle, opts) else {
            return Vec::new();
        };
        let query = needle.to_string();
        let (cands, _) = gather(&self.root, self.pubd.as_deref(), &self.cancel, &mut |r| {
            let none = HashSet::new();
            let pr = plan::Request { query: &query, opts, dumb: false, dirty: &none, unsaved: &none };
            let mut lk = SpxLookup { r, err: None };
            let c = plan::candidates(&pr, &mut lk);
            match (lk.err, c) {
                (Some(e), _) => Err(e),
                (None, Candidates::All { .. }) => Ok(Pick::All),
                (None, Candidates::Some(v)) => Ok(Pick::Ids(v)),
            }
        });
        if self.cancel.load(Ordering::Relaxed) || cands.is_empty() {
            return Vec::new();
        }
        let pre = Pre::of(needle, false);
        let mut prod_hits: Vec<FileHit> = Vec::new();
        let mut test_hits: Vec<FileHit> = Vec::new();

        if cands.len() <= 32 {
            let mut buf = Vec::with_capacity(READ_BUF);
            for c in &cands {
                if self.cancel.load(Ordering::Relaxed) || prod_hits.len() >= limit {
                    break;
                }
                let (p, t) = self.scan_one(c, &searcher, pre.as_ref(), &mut buf);
                prod_hits.extend(p);
                if test_hits.len() < limit {
                    test_hits.extend(t);
                }
            }
        } else {
            let next = AtomicUsize::new(0);
            let n = workers(self.speed).min(cands.len());
            let shared_prod = Mutex::new(Vec::new());
            let shared_test = Mutex::new(Vec::new());
            std::thread::scope(|s| {
                for _ in 0..n {
                    s.spawn(|| {
                        set_low_priority(true);
                        let mut buf = Vec::with_capacity(READ_BUF);
                        let mut local_prod = Vec::new();
                        let mut local_test = Vec::new();
                        loop {
                            if self.cancel.load(Ordering::Relaxed) {
                                break;
                            }
                            let i = next.fetch_add(1, Ordering::Relaxed);
                            let Some(c) = cands.get(i) else { break };
                            let (p, t) = self.scan_one(c, &searcher, pre.as_ref(), &mut buf);
                            local_prod.extend(p);
                            if local_test.len() < limit {
                                local_test.extend(t);
                            }
                        }
                        if !local_prod.is_empty() {
                            shared_prod.lock().unwrap().extend(local_prod);
                        }
                        if !local_test.is_empty() {
                            shared_test.lock().unwrap().extend(local_test);
                        }
                    });
                }
            });
            prod_hits = shared_prod.into_inner().unwrap();
            test_hits = shared_test.into_inner().unwrap();
        }

        if !prod_hits.is_empty() {
            prod_hits.sort_by(|a, b| a.path.cmp(&b.path).then(a.line.cmp(&b.line)));
            prod_hits.truncate(limit);
            prod_hits
        } else {
            test_hits.sort_by(|a, b| a.path.cmp(&b.path).then(a.line.cmp(&b.line)));
            test_hits.truncate(limit);
            test_hits
        }
    }

    fn read(&self, path: &str) -> Option<String> {
        if self.cancel.load(Ordering::Relaxed) {
            return None;
        }
        let norm = rel_file(path);
        if norm.is_empty() || !self.paths_set.contains(&norm) {
            return None;
        }
        let rel = Path::new(&norm);
        if rel.is_absolute()
            || rel.components().any(|c| matches!(c, Component::ParentDir | Component::RootDir | Component::Prefix(_)))
        {
            return None;
        }
        let mut buf = Vec::with_capacity(READ_BUF);
        read_text(&self.root.join(rel), &mut buf, self.speed).map(|s| s.into_owned())
    }
}

/// Avvia la ricerca descrittiva sul pool di ricerca e sveglia con [`Wake::Search`] alla fine.
pub(super) fn start(
    req: DescribeRequest,
    slot: Option<Arc<Slot>>,
    waker: Waker,
    pool: Option<&Sender<super::search::Job>>,
    speed: IndexSpeed,
) -> DescribeHandle {
    let cancel = Arc::new(AtomicBool::new(false));
    let result = Arc::new(Mutex::new(None));
    if req.prompt.trim().is_empty() || !req.root.is_dir() {
        *result.lock().unwrap() = Some(Vec::new());
        return DescribeHandle { cancel, result };
    }
    let c2 = cancel.clone();
    let r2 = result.clone();
    let run: super::search::Job = Box::new(move || {
        let pubd = settle(slot.as_deref(), &c2);
        if c2.load(Ordering::Relaxed) {
            return;
        }
        let ws = IndexWorkspace::new(req.root, pubd, c2.clone(), speed);
        let proposals = describe::resolve(&req.prompt, &ws, &req.history);
        if !c2.load(Ordering::Relaxed) {
            *r2.lock().unwrap() = Some(proposals);
            waker.wake(Wake::Search);
        }
    });
    let fallback = match pool {
        Some(tx) => tx.send(run).err().map(|e| e.0),
        None => Some(run),
    };
    if let Some(run) = fallback {
        let _ = std::thread::Builder::new().name("index-describe".into()).spawn(move || {
            set_low_priority(true);
            run();
        });
    }
    DescribeHandle { cancel, result }
}

/// Esecuzione sincrona su una cartella senza registro (usata nei test).
#[cfg(test)]
pub(super) fn resolve_dir(root: &Path, prompt: &str, history: &[HistoryEntry]) -> Vec<Proposal> {
    let ws = IndexWorkspace::new(root.to_path_buf(), None, Arc::new(AtomicBool::new(false)), IndexSpeed::Fast);
    describe::resolve(prompt, &ws, history)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::prompt::describe::Provenance;

    fn temp_dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("spritzer-idx-describe-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn put(root: &Path, rel: &str, body: &str) {
        let p = root.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, body).unwrap();
    }

    #[test]
    fn web_workspace_without_translation_tables_finds_literal_label() {
        let dir = temp_dir("web");
        put(&dir, "package.json", r#"{"scripts":{"test":"vitest run"}}"#);
        put(
            &dir,
            "src/components/Editor.tsx",
            "export function Editor() {\n  return <button>Salva bozza</button>;\n}\n",
        );
        let got = resolve_dir(&dir, "il pulsante Salva bozza non salva", &[]);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].path, "src/components/Editor.tsx");
        assert_eq!(got[0].line, Some(2));
        assert_eq!(got[0].provenance, Provenance::Label);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn translation_tables_and_docs_work_on_disk_and_prefer_non_test_code() {
        let dir = temp_dir("i18n-doc");
        put(
            &dir,
            "src/entity/i18n.rs",
            "static EN: &[(&str, &str)] = &[\n    (\"Stacca in una finestra\", \"Detach into a window\"),\n];\n",
        );
        put(
            &dir,
            "src/boundary/ui/explorer/mod.rs",
            "fn draw() {\n    let a = \"Stacca in una finestra\";\n}\n#[cfg(test)]\nmod tests {\n    fn t() { let _ = \"Stacca in una finestra\"; }\n}\n",
        );
        put(&dir, "docs/kb/consumo.md", "# Consumo\n\n## Pannello consumo\n");
        put(&dir, "src/boundary/ui/usage_panel.rs", "//! Pannello consumo completo.\nfn draw() {}\n");

        let en = resolve_dir(&dir, "the Detach into a window item", &[]);
        assert_eq!(en.len(), 1);
        assert_eq!(en[0].path, "src/boundary/ui/explorer/mod.rs");
        assert_eq!(en[0].line, Some(2));
        assert_eq!(en[0].provenance, Provenance::Translation);

        let doc = resolve_dir(&dir, "il pannello del consumo", &[]);
        assert!(doc.iter().any(|p| p.path == "src/boundary/ui/usage_panel.rs" && p.provenance == Provenance::Documentation));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
