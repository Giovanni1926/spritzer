//! Caricamento in background dei documenti dell'editor (testo e diff).
//!
//! Apertura di un file, «Riapri con codifica» e diff leggono e decodificano fuori dal thread UI:
//! la tab compare subito con l'indicatore di caricamento, poi il lavoro finito torna in coda
//! ([`Loader`]), viene applicato da [`Explorer::on_file_loads`] (svegliato da `Wake::Editor`) e
//! reso visibile. Le modifiche sono identificate da un id: un esito arrivato per una tab chiusa
//! o riaperta nel frattempo si scarta. La lettura di un file non ha limiti di dimensione.

use super::diff::{self, DiffView};
use super::editor::Editor;
use super::preview::{self, Parsed};
use super::{Doc, Explorer, message};
use crate::boundary::platform::window::MessageKind;
use crate::control::input::{Wake, Waker};
use crate::entity::doc_tabs::TabKey;
use crate::entity::text::encoding::{self, Encoding};
use crate::entity::text::file_load::{self as text_load, LoadedText};
use crate::entity::text::syntax::Lang;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};

/// Lavoro di caricamento di un editor (apertura o «Riapri con codifica»).
#[derive(Clone)]
pub(super) struct EditorJob {
    pub id: u64,
    pub path: PathBuf,
    pub default: Encoding,
    pub forced: Option<Encoding>,
    /// Codifica scelta per «Riapri con codifica» (`None` = apertura normale).
    pub reopen: Option<Encoding>,
    pub lang: Lang,
}

/// Lavoro di caricamento di un diff.
#[derive(Clone)]
pub(super) struct DiffJob {
    pub id: u64,
    pub path: PathBuf,
    pub default: Encoding,
    pub forced: Option<Encoding>,
}

/// Errore di caricamento di un file di testo.
#[derive(Debug)]
pub(super) enum LoadError {
    Io(String),
    /// Il file non esiste (o non è un file), con l'errore di lettura.
    Missing(String),
    Binary,
}

/// Testo caricato pronto per la tab.
pub(super) struct EditorContent {
    pub loaded: LoadedText,
    pub preview: Option<Parsed>,
    /// Codifica che il rilevamento avrebbe scelto (per «Riapri con codifica»).
    pub auto: Option<Encoding>,
}

/// Esito di un lavoro finito, in attesa sul thread UI.
pub(super) enum Done {
    Editor { id: u64, result: Result<EditorContent, LoadError> },
    Diff { id: u64, data: diff::Data },
}

#[derive(Default)]
struct Queue {
    done: Vec<Done>,
    active: usize,
}

struct Shared {
    queue: Mutex<Queue>,
    cv: Condvar,
}

/// Coda dei caricamenti di un `Explorer` (separata per istanza: niente stato condiviso fra
/// finestre o test).
pub(super) struct Loader {
    shared: Arc<Shared>,
    next: AtomicU64,
}

impl Default for Loader {
    fn default() -> Self {
        Self {
            shared: Arc::new(Shared { queue: Mutex::new(Queue::default()), cv: Condvar::new() }),
            next: AtomicU64::new(1),
        }
    }
}

fn finish(shared: &Arc<Shared>, done: Done, waker: &Waker) {
    {
        let mut q = shared.queue.lock().unwrap_or_else(|e| e.into_inner());
        q.done.push(done);
        q.active = q.active.saturating_sub(1);
        shared.cv.notify_all();
    }
    waker.wake(Wake::Editor);
}

impl Loader {
    pub fn next_id(&self) -> u64 {
        self.next.fetch_add(1, Ordering::Relaxed)
    }

    fn begin(&self) {
        let mut q = self.shared.queue.lock().unwrap_or_else(|e| e.into_inner());
        q.active += 1;
    }

    pub fn start_editor(&self, job: EditorJob, waker: Waker) {
        self.begin();
        let shared = self.shared.clone();
        let j = job.clone();
        let w = waker.clone();
        let spawned = std::thread::Builder::new().name("editor-load".into()).spawn(move || {
            let id = j.id;
            let done = Done::Editor { id, result: run_editor(j) };
            finish(&shared, done, &w);
        });
        if spawned.is_err() {
            // Thread non disponibile: si fa qui, senza perdere il risultato.
            let done = Done::Editor { id: job.id, result: run_editor(job) };
            finish(&self.shared, done, &waker);
        }
    }

    pub fn start_diff(&self, job: DiffJob, waker: Waker) {
        self.begin();
        let shared = self.shared.clone();
        let j = job.clone();
        let w = waker.clone();
        let spawned = std::thread::Builder::new().name("diff-load".into()).spawn(move || {
            let id = j.id;
            let data = run_diff(j);
            finish(&shared, Done::Diff { id, data }, &w);
        });
        if spawned.is_err() {
            let id = job.id;
            let data = run_diff(job);
            finish(&self.shared, Done::Diff { id, data }, &waker);
        }
    }

    pub fn take(&self) -> Vec<Done> {
        std::mem::take(&mut self.shared.queue.lock().unwrap_or_else(|e| e.into_inner()).done)
    }

    #[cfg(test)]
    pub fn wait_idle(&self) {
        let mut q = self.shared.queue.lock().unwrap_or_else(|e| e.into_inner());
        while q.active > 0 {
            q = self.shared.cv.wait(q).unwrap_or_else(|e| e.into_inner());
        }
    }
}

fn run_editor(job: EditorJob) -> Result<EditorContent, LoadError> {
    let bytes = std::fs::read(&job.path).map_err(|e| if job.path.is_file() { LoadError::Io(e.to_string()) } else { LoadError::Missing(e.to_string()) })?;
    let (decoded, auto) = match job.reopen {
        Some(enc) => {
            let auto = encoding::detect_encoding(&bytes, job.default).ok();
            (text_load::decode_as(&bytes, enc), auto)
        }
        None => (text_load::decode(&bytes, job.default, job.forced).map_err(|_| LoadError::Binary)?, None),
    };
    let preview = (job.lang == Lang::Markdown).then(|| preview::parse_source(&decoded.text));
    let loaded = LoadedText::from_decoded(decoded);
    Ok(EditorContent { loaded, preview, auto })
}

fn run_diff(job: DiffJob) -> diff::Data {
    diff::load_data(&job.path, job.default, job.forced)
}

fn load_error_message(err: &LoadError) -> String {
    match err {
        LoadError::Io(e) | LoadError::Missing(e) => crate::entity::i18n::fill("Impossibile leggere il file:\n{}", &[e]),
        LoadError::Binary => crate::entity::i18n::tr("Il file sembra binario: non può essere aperto nell'editor.").to_string(),
    }
}

enum EditorOutcome {
    Applied { reopen: Option<(PathBuf, Encoding, Option<Encoding>)> },
    ReopenFailed(LoadError),
    OpenFailed(LoadError),
}

impl Explorer {
    /// Maniglia per svegliare il thread UI: la finestra principale se c'è, altrimenti quella
    /// fissata all'avvio.
    pub(super) fn wake_handle(&self) -> Waker {
        self.win.map(|w| w.waker()).unwrap_or_else(|| self.waker.clone())
    }

    pub(super) fn spawn_editor_load(&mut self, job: EditorJob) {
        let waker = self.wake_handle();
        self.loads.start_editor(job, waker);
    }

    pub(super) fn spawn_diff_load(&mut self, job: DiffJob) {
        let waker = self.wake_handle();
        self.loads.start_diff(job, waker);
    }

    /// Esiti dei caricamenti in background arrivati (`Wake::Editor`). True se qualcosa è cambiato.
    pub fn on_file_loads(&mut self) -> bool {
        let done = self.loads.take();
        if done.is_empty() {
            return false;
        }
        self.apply_load_done(done);
        true
    }

    fn apply_load_done(&mut self, done: Vec<Done>) {
        for d in done {
            match d {
                Done::Editor { id, result } => self.apply_editor_load(id, result),
                Done::Diff { id, data } => self.apply_diff_load(id, data),
            }
        }
    }

    /// In test il caricamento è reale (thread e coda), ma si aspetta la fine per avere lo stato
    /// deterministico che i test esistenti si aspettano da `open`.
    #[cfg(test)]
    pub(super) fn wait_loads(&mut self) {
        loop {
            self.loads.wait_idle();
            let done = self.loads.take();
            if done.is_empty() {
                break;
            }
            self.apply_load_done(done);
        }
    }

    fn apply_editor_load(&mut self, id: u64, result: Result<EditorContent, LoadError>) {
        let mut slot = Some(result);
        let mut outcome: Option<EditorOutcome> = None;
        self.each_disk_editor_mut(|e| {
            if outcome.is_some() || e.load_id() != Some(id) {
                return;
            }
            let reopen = e.is_reopen_loading();
            match slot.take().expect("un solo esito per id") {
                Ok(content) => {
                    let enc = content.loaded.encoding;
                    let auto = content.auto;
                    let path = e.path.clone();
                    e.complete_load(content.loaded, content.preview);
                    outcome = Some(EditorOutcome::Applied { reopen: reopen.then_some((path, enc, auto)) });
                }
                Err(err) => {
                    if reopen {
                        e.cancel_load();
                        outcome = Some(EditorOutcome::ReopenFailed(err));
                    } else {
                        outcome = Some(EditorOutcome::OpenFailed(err));
                    }
                }
            }
        });
        // Tab ricordata dal workspace il cui file non c'è più: si chiude senza dire niente.
        let restored = self.restored.iter().position(|r| *r == id).map(|i| self.restored.swap_remove(i)).is_some();
        match outcome {
            Some(EditorOutcome::Applied { reopen: Some((path, enc, auto)) }) => {
                // Si ricorda solo se diversa da quella che il rilevamento darebbe al file.
                let keep = (auto != Some(enc)).then_some(enc);
                let key = crate::entity::workspace_settings::norm_path(&path.to_string_lossy());
                match keep {
                    Some(k) => self.file_encodings.insert(key, k),
                    None => self.file_encodings.remove(&key),
                };
                self.encoding_choice = Some((path, keep));
            }
            Some(EditorOutcome::Applied { reopen: None }) | None => {}
            Some(EditorOutcome::ReopenFailed(err)) => {
                message(self.win, self.theme, &load_error_message(&err), MessageKind::Error);
            }
            Some(EditorOutcome::OpenFailed(err)) => {
                // La tab era un segnaposto del caricamento: si toglie, come prima quando
                // l'apertura falliva subito.
                if self.remove_editor_by_load(id) {
                    if !self.editor_open() {
                        self.blur();
                        self.drag = super::Drag::None;
                    }
                    if !(restored && matches!(err, LoadError::Missing(_))) {
                        message(self.win, self.theme, &load_error_message(&err), MessageKind::Error);
                    }
                }
            }
        }
    }

    fn apply_diff_load(&mut self, id: u64, data: diff::Data) {
        let mut slot = Some(data);
        self.each_diff_view_mut(|d| {
            if d.load_id() == Some(id) && let Some(data) = slot.take() {
                d.finish(id, data);
            }
        });
    }

    /// Ogni editor di documento in ogni collocazione: colonne, tab e finestre staccate.
    pub(super) fn each_disk_editor_mut(&mut self, mut run: impl FnMut(&mut Editor)) {
        let groups = self.other.as_deref_mut().into_iter().chain(self.floats.iter_mut().map(|fl| &mut fl.group));
        for e in self.editor.iter_mut() {
            run(e);
        }
        for p in &mut self.parked {
            if let Doc::Editor(e) = &mut p.doc {
                run(e);
            }
        }
        for g in groups {
            if let Some(e) = g.editor.as_mut() {
                run(e);
            }
            for p in &mut g.parked {
                if let Doc::Editor(e) = &mut p.doc {
                    run(e);
                }
            }
        }
    }

    /// Toglie la tab dell'editor in caricamento `id` (errore di apertura).
    fn remove_editor_by_load(&mut self, id: u64) -> bool {
        let mut key: Option<TabKey> = None;
        self.each_disk_editor_mut(|e| {
            if key.is_none() && e.load_id() == Some(id) {
                key = Some(TabKey::file(&e.path));
            }
        });
        let Some(key) = key else { return false };
        self.remove_keys(&[key]);
        true
    }

    fn each_diff_view_mut(&mut self, mut f: impl FnMut(&mut DiffView)) {
        if let Some(d) = self.diff.as_mut() {
            f(d);
        }
        for p in &mut self.parked {
            if let Doc::Diff(d) = &mut p.doc {
                f(d);
            }
        }
        if let Some(g) = self.other.as_deref_mut() {
            if let Some(d) = g.diff.as_mut() {
                f(d);
            }
            for p in &mut g.parked {
                if let Doc::Diff(d) = &mut p.doc {
                    f(d);
                }
            }
        }
        for fl in &mut self.floats {
            if let Some(d) = fl.group.diff.as_mut() {
                f(d);
            }
            for p in &mut fl.group.parked {
                if let Doc::Diff(d) = &mut p.doc {
                    f(d);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::editor::Editor;
    use crate::control::input::Waker;
    use crate::entity::theme;
    use std::path::{Path, PathBuf};

    fn temp(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("spritzer-file-load-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn explorer() -> Explorer {
        Explorer::new(true, 0.45, theme::by_name("Dracula"))
    }

    fn editor_job(id: u64, path: &Path, lang: Lang) -> EditorJob {
        EditorJob { id, path: path.to_path_buf(), default: Encoding::fallback_default(), forced: None, reopen: None, lang }
    }

    #[test]
    fn carica_testo_e_anteprima_in_background() {
        let dir = temp("ok");
        let txt = dir.join("a.txt");
        let md = dir.join("b.md");
        std::fs::write(&txt, "ciao\r\nmondo").unwrap();
        std::fs::write(&md, "# Titolo\n\ncorpo").unwrap();
        let loader = Loader::default();
        let id = loader.next_id();
        loader.start_editor(editor_job(id, &txt, Lang::Plain), Waker::default());
        loader.wait_idle();
        let done = loader.take();
        let Done::Editor { id: got, result } = done.into_iter().next().unwrap() else { panic!("esito editor") };
        assert_eq!(got, id);
        let content = result.unwrap();
        assert_eq!(content.loaded.buf.lines, vec!["ciao", "mondo"]);
        assert!(content.loaded.crlf && content.preview.is_none() && content.auto.is_none());
        loader.start_editor(editor_job(loader.next_id(), &md, Lang::Markdown), Waker::default());
        loader.wait_idle();
        let done = loader.take();
        let Done::Editor { result, .. } = done.into_iter().next().unwrap() else { panic!("esito editor") };
        assert!(result.unwrap().preview.is_some(), "anteprima già analizzata fuori dal thread UI");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn errori_file_sparito_e_binario() {
        let dir = temp("err");
        let missing = dir.join("non-ce.txt");
        let bin = dir.join("x.bin");
        std::fs::write(&bin, b"ab\0cd").unwrap();
        let loader = Loader::default();
        loader.start_editor(editor_job(loader.next_id(), &missing, Lang::Plain), Waker::default());
        loader.start_editor(editor_job(loader.next_id(), &bin, Lang::Plain), Waker::default());
        loader.wait_idle();
        let done = loader.take();
        assert_eq!(done.len(), 2);
        let errs: Vec<String> = done
            .into_iter()
            .map(|d| match d {
                Done::Editor { result: Err(LoadError::Missing(e)), .. } => format!("manca:{e}"),
                Done::Editor { result: Err(LoadError::Binary), .. } => "binary".into(),
                _ => "ok".into(),
            })
            .collect();
        assert!(errs.iter().any(|e| e.starts_with("manca:")));
        assert!(errs.iter().any(|e| e == "binary"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn riapertura_rileva_la_codifica_per_ricordarla() {
        let dir = temp("reopen");
        let p = dir.join("u.txt");
        std::fs::write(&p, "caf\u{e9}".as_bytes()).unwrap();
        let loader = Loader::default();
        let id = loader.next_id();
        let mut job = editor_job(id, &p, Lang::Plain);
        job.reopen = Some(Encoding::fallback_default());
        loader.start_editor(job, Waker::default());
        loader.wait_idle();
        let done = loader.take();
        let Done::Editor { result: Ok(content), .. } = done.into_iter().next().unwrap() else { panic!("esito") };
        assert_eq!(content.loaded.encoding, Encoding::fallback_default());
        assert_eq!(content.auto, Some(Encoding::Utf8));
        assert_eq!(content.loaded.buf.text(), "caf\u{c3}\u{a9}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn apre_file_oltre_cinque_mb_scambiando_la_tab_in_caricamento() {
        let dir = temp("grande");
        let p = dir.join("grande.txt");
        let payload = "a".repeat(5 * 1024 * 1024 + 2048);
        std::fs::write(&p, format!("{payload}\nfine")).unwrap();
        let mut ex = explorer();
        ex.open_start(&p);
        assert_eq!(ex.tab_infos()[0].loading, true, "indicatore nella tab durante il caricamento");
        assert!(ex.editor.as_ref().is_some_and(Editor::is_initial_loading));
        ex.wait_loads();
        let e = ex.editor.as_ref().unwrap();
        assert!(!e.is_loading());
        assert_eq!(e.buf.lines.len(), 2);
        assert_eq!(e.buf.lines[0].len(), payload.len());
        assert_eq!(e.buf.lines[1], "fine");
        assert!(!ex.tab_infos()[0].loading);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn chiusura_e_riapertura_durante_il_caricamento() {
        let dir = temp("ciclo");
        let p = dir.join("a.txt");
        std::fs::write(&p, "prima\nseconda").unwrap();
        let mut ex = explorer();
        // Aperta e chiusa prima che l'esito venga applicato.
        ex.open_start(&p);
        let first_id = ex.editor.as_ref().unwrap().load_id().unwrap();
        ex.close_active_tab();
        assert!(ex.editor.is_none() && ex.tabs.is_empty());
        // Riaperta con un id nuovo: l'esito vecchio non tocca la tab nuova.
        ex.open_start(&p);
        let second_id = ex.editor.as_ref().unwrap().load_id().unwrap();
        assert_ne!(first_id, second_id);
        // Un esito con un id sconosciuto si scarta.
        let loaded = LoadedText::load(b"altro", Encoding::fallback_default(), None).unwrap();
        ex.apply_editor_load(999_999, Ok(EditorContent { loaded, preview: None, auto: None }));
        assert!(ex.editor.as_ref().is_some_and(Editor::is_initial_loading));
        ex.wait_loads();
        assert_eq!(ex.editor.as_ref().unwrap().buf.text(), "prima\nseconda");
        assert!(!ex.editor.as_ref().unwrap().is_loading());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn errore_di_apertura_toglie_la_tab_e_di_riapertura_tiene_il_testo() {
        let dir = temp("errori");
        let bin = dir.join("x.bin");
        std::fs::write(&bin, b"ab\0cd").unwrap();
        let mut ex = explorer();
        ex.open_start(&bin);
        assert_eq!(ex.tabs.len(), 1);
        ex.wait_loads();
        assert!(ex.editor.is_none() && ex.tabs.is_empty(), "la tab segnaposto si chiude in caso di errore");
        // Riapertura fallita: resta il testo di prima e le modifiche non sono perse.
        let p = dir.join("a.txt");
        std::fs::write(&p, "uno").unwrap();
        ex.open_start(&p);
        ex.wait_loads();
        let e = ex.editor.as_mut().unwrap();
        e.buf.insert("x", crate::entity::text::buffer::Kind::Other);
        let id = ex.loads.next_id();
        assert!(e.start_reopen(id));
        assert!(!e.modified(), "mentre si riapre non risulta modificato");
        ex.apply_editor_load(id, Err(LoadError::Io("sparito".into())));
        let e = ex.editor.as_ref().unwrap();
        assert_eq!(e.buf.text(), "xuno");
        assert!(!e.is_loading() && e.modified());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn diff_arriva_in_background() {
        let dir = temp("diff");
        let p = dir.join("a.txt");
        std::fs::write(&p, "uno").unwrap();
        let mut ex = explorer();
        ex.open_diff_start(&p);
        assert!(ex.diff.as_ref().is_some_and(DiffView::is_loading));
        assert!(ex.tab_infos()[0].loading);
        ex.wait_loads();
        assert!(ex.diff.as_ref().is_some_and(|d| !d.is_loading()));
        assert!(!ex.tab_infos()[0].loading);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
