//! Finestra del prompt: allegati e riferimenti dal workspace (#182). Il modello sta in
//! `entity::prompt::attachments` e l'elenco in `boundary/ui/explorer/prompt_attach.rs`; qui si
//! leggono i file in un thread (la finestra non si blocca, i byte letti sono limitati), si
//! rileggono quelli cambiati dopo l'allegato e si aggiungono riferimenti e blocchi al «Dopo»,
//! con il contenuto oscurato e ridotto dalla pipeline.

use super::App;
use super::prompt_refs_glue::relative;
use crate::boundary::platform::window;
use crate::boundary::ui::explorer::{AttachRow, FIXED_TRANSFORM, PromptAnalysis, PromptTransform};
use crate::control::input::Wake;
use crate::entity::i18n::{fill, tr};
use crate::entity::prompt::attachments::{Attachments, Candidate, Kind, Lines, Screenshot, ScreenshotError};
use crate::entity::tokens::{TextKind, estimate};
use crate::entity::prompt::pipeline;
use crate::entity::prompt::secret::KnownSecrets;
use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

/// Byte al massimo di un contenuto incluso; oltre, il file resta un riferimento.
const CONTENT_LIMIT: usize = 200 * 1024;
/// Byte letti per riconoscere un binario quando basta il riferimento.
const PROBE: usize = 8192;
/// Note mostrate al massimo (le ultime).
const SHOWN_NOTES: usize = 3;

/// Data e dimensione di un file: se cambiano, il contenuto allegato è vecchio.
type Stamp = Option<(SystemTime, u64)>;

struct Source {
    full: PathBuf,
    stamp: Stamp,
}

/// File letto dal thread.
struct Loaded {
    candidate: Candidate,
    source: Source,
    /// Contenuto richiesto ma oltre [`CONTENT_LIMIT`].
    too_big: bool,
}

enum Done {
    Added { items: Vec<Loaded>, include: bool },
    Reloaded { path: String, loaded: Box<Loaded> },
}

#[derive(Default)]
pub(super) struct PromptAttachState {
    pub(super) list: Attachments,
    /// File di ogni voce, per percorso mostrato.
    sources: HashMap<String, Source>,
    /// Note oltre a quelle del modello (file cambiato, troppo grande).
    notes: Vec<String>,
    /// Letture in corso.
    pending: usize,
    /// Risultati dei thread.
    inbox: Arc<Mutex<Vec<Done>>>,
}

impl PromptAttachState {
    /// Svuota tutto; le letture in corso scrivono in una casella che nessuno legge più.
    pub(super) fn clear(&mut self) {
        *self = Self::default();
    }

    fn dismiss_notes(&mut self) {
        self.list.clear_notes();
        self.notes.clear();
    }

    /// Aggiunge i file letti, saltando quelli già allegati allo stesso modo.
    fn add(&mut self, items: Vec<Loaded>, include: bool) {
        self.dismiss_notes();
        for Loaded { candidate, source, too_big } in items {
            let include = include && !too_big;
            if is_attached(&self.list, &candidate, include) {
                continue;
            }
            let path = candidate.path.clone();
            if self.list.add(candidate, include).is_some() {
                if too_big {
                    let kb = (CONTENT_LIMIT / 1024).to_string();
                    self.notes.push(fill("{} è troppo grande (oltre {} KB): aggiunto come riferimento", &[&path, &kb]));
                }
                self.sources.insert(path, source);
            }
        }
    }

    /// Contenuto riletto di un file cambiato.
    fn reloaded(&mut self, path: &str, loaded: Loaded) {
        let c = loaded.candidate;
        match c.text {
            Some(text) if !loaded.too_big => {
                self.list.update_content(path, &text);
                self.notes.push(fill("{} è cambiato dopo l'allegato: contenuto aggiornato", &[path]));
            }
            // Sparito, diventato binario o troppo grande: resta quello allegato.
            _ => self.notes.push(fill("{} non esiste più: resta il contenuto allegato", &[path])),
        }
    }

    /// Mostra un errore nella finestra (al posto delle note precedenti).
    pub(super) fn push_error(&mut self, message: String) {
        self.dismiss_notes();
        self.notes.push(message);
    }

    /// Aggiunge uno screenshot già salvato: lo stesso limite degli altri allegati. Il rifiuto
    /// resta fra le note da mostrare.
    pub(super) fn add_screenshot(&mut self, shot: Screenshot) -> Result<usize, ScreenshotError> {
        self.dismiss_notes();
        let added = self.list.add_screenshot(shot);
        if let Err(err) = &added
            && !matches!(err, ScreenshotError::TooManyAttachments)
        {
            // Per il limite `add_screenshot` ha già messo la sua nota.
            self.notes.push(err.message());
        }
        added
    }

    /// Righe dell'elenco e note da mostrare.
    fn view(&self) -> (Vec<AttachRow>, Vec<String>) {
        let rows = self
            .list
            .items()
            .iter()
            .map(|i| AttachRow {
                label: i.label(),
                thumb: i.screenshot().map(|s| std::sync::Arc::clone(&s.thumb)),
            })
            .collect();
        let mut notes: Vec<String> = self.list.notes().iter().map(|n| n.message()).chain(self.notes.iter().cloned()).collect();
        if notes.len() > SHOWN_NOTES {
            let hidden = notes.len() - SHOWN_NOTES;
            notes.drain(..hidden);
            notes.push(fill("altre note: {}", &[&hidden.to_string()]));
        }
        if self.pending > 0 {
            notes.push(tr("lettura degli allegati…").to_string());
        }
        (rows, notes)
    }
}

/// Lo stesso file è già nell'elenco nello stesso modo (riferimento, righe o contenuto).
fn is_attached(list: &Attachments, c: &Candidate, include: bool) -> bool {
    let kind = if c.is_dir {
        Kind::Folder
    } else if include {
        Kind::Content
    } else if c.lines.is_some() {
        Kind::Range
    } else {
        Kind::File
    };
    let lines = if c.is_dir { None } else { c.lines };
    list.items().iter().any(|i| i.path == c.path && i.kind == kind && i.lines == lines)
}

fn stamp(path: &Path) -> Stamp {
    let meta = std::fs::metadata(path).ok()?;
    Some((meta.modified().ok()?, meta.len()))
}

/// Taglia un carattere UTF-8 rimasto a metà in fondo a una lettura parziale.
fn whole_chars(bytes: &[u8]) -> &[u8] {
    match std::str::from_utf8(bytes) {
        Err(e) if e.error_len().is_none() => &bytes[..e.valid_up_to()],
        _ => bytes,
    }
}

/// Legge `path` (mostrato come `display`): di un riferimento solo l'inizio, di un contenuto al
/// più [`CONTENT_LIMIT`] byte.
fn load(full: PathBuf, display: String, include: bool, lines: Option<Lines>) -> Loaded {
    let mut too_big = false;
    let stamp = stamp(&full);
    let candidate = match std::fs::metadata(&full) {
        Err(_) => Candidate::missing(display),
        Ok(meta) if meta.is_dir() => Candidate::folder(display),
        Ok(_) => {
            let max = if include { CONTENT_LIMIT + 1 } else { PROBE };
            let mut bytes = Vec::new();
            match std::fs::File::open(&full).and_then(|f| f.take(max as u64).read_to_end(&mut bytes)) {
                Err(_) => Candidate::missing(display),
                Ok(n) => {
                    too_big = include && n > CONTENT_LIMIT;
                    let bytes = if n == max { whole_chars(&bytes) } else { &bytes };
                    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
                    let mut c = Candidate::from_bytes(display, bytes);
                    c.text = c.text.filter(|_| include && !too_big).map(|t| t.replace("\r\n", "\n"));
                    match lines {
                        Some(lines) => c.with_lines(lines),
                        None => c,
                    }
                }
            }
        }
    };
    Loaded { candidate, source: Source { full, stamp }, too_big }
}

/// Aggiunge al «Dopo» riferimenti e blocchi: i contenuti passano da segreti noti e riduzioni, e
/// il peso e l'elenco delle trasformazioni ne tengono conto.
pub(super) fn append(analysis: &mut PromptAnalysis, list: &Attachments, undone: &[usize], files: &[String], secrets: &KnownSecrets, min_tokens: u64) {
    if list.is_empty() {
        return;
    }
    let mut obscured: Vec<String> = Vec::new();
    let mut by_item: Vec<(usize, Vec<pipeline::Reduction>)> = Vec::new();
    let reduced = list.map_content_indexed(|i, content| {
        let out = pipeline::reduce_attached(content, undone, files, secrets, min_tokens);
        obscured.extend(out.obscured);
        by_item.push((i, out.reductions));
        out.after
    });
    // Anche i percorsi possono contenere un valore noto.
    let masked = secrets.obscure(&reduced.prompt_text());
    obscured.extend(masked.names);
    analysis.tokens_after += estimate(&masked.text, TextKind::Code);
    let prefix = analysis.after.clone();
    let base = if prefix.is_empty() {
        0
    } else if prefix.ends_with('\n') {
        prefix.len()
    } else {
        prefix.len() + 2
    };
    analysis.after = secrets.obscure(&reduced.append_to(&analysis.after)).text;
    // Posizione di ogni blocco allegato nel «Dopo»: le voci sono unite da un a capo.
    let mut item_start = base;
    let item_ranges: Vec<(usize, usize, usize)> = reduced
        .items()
        .iter()
        .map(|item| {
            let text = item.prompt_text();
            let header = match item.kind {
                Kind::Content => format!("--- {} ---\n", item.path).len(),
                _ => 0,
            };
            let range = (item_start, item_start + header, item_start + text.len());
            item_start = range.2 + 1;
            range
        })
        .collect();
    let mut reductions: Vec<(usize, pipeline::Reduction)> = by_item
        .into_iter()
        .flat_map(|(i, list)| list.into_iter().map(move |r| (i, r)))
        .collect();
    for (i, r) in &mut reductions {
        if let Some((start, content_start, end)) = item_ranges.get(*i) {
            let len = reduced.items().get(*i).and_then(|it| it.content.as_deref()).map(str::len).unwrap_or(0);
            let rel = r.range.clone().unwrap_or(0..len);
            let a = (*content_start + rel.start).min(*end);
            let b = (*content_start + rel.end).min(*end).max(a);
            r.range = (a < b).then_some(a..b);
            let _ = start;
        }
    }
    for r in reductions.into_iter().map(|(_, r)| r) {
        if !analysis.transforms.iter().any(|t| t.id == r.id) {
            let label = tr(r.step.label()).to_string();
            analysis.transforms.push(PromptTransform {
                id: r.id,
                label,
                saving_pct: r.saving_pct,
                undone: r.undone,
                block: r.range,
            });
        }
    }
    obscured.sort();
    obscured.dedup();
    if let Some(t) = analysis.transforms.iter_mut().find(|t| t.id == FIXED_TRANSFORM) {
        for name in obscured {
            if !t.label.contains(&name) {
                t.label.push_str(", ");
                t.label.push_str(&name);
            }
        }
    } else if !obscured.is_empty() {
        let label = fill("segreti noti oscurati: {}", &[&obscured.join(", ")]);
        analysis.transforms.insert(
            0,
            PromptTransform { id: FIXED_TRANSFORM, label, saving_pct: None, undone: false, block: None },
        );
    }
}

impl App {
    /// File, cartelle o voci dell'albero rilasciati sul «Prima»; con `Ctrl` si include il
    /// contenuto.
    pub(super) fn prompt_attach_paths(&mut self, paths: Vec<PathBuf>) {
        let include = window::ctrl_held();
        let root = self.tabs.get(self.active).map(|t| PathBuf::from(&t.cwd)).unwrap_or_default();
        // Le righe valgono per un file solo, con una selezione nel suo documento aperto.
        let lines = match paths.as_slice() {
            [one] => self.explorer.document_selection_lines(one).map(|(a, b)| Lines::new(a, b)),
            _ => None,
        };
        let max = self.config.effective_prompt_max_attachments();
        self.prompt.attach.list.set_limit(max);
        self.prompt_attach_spawn(move || {
            let items = paths
                .into_iter()
                .enumerate()
                .map(|(i, full)| {
                    let display = relative(&root, &full).unwrap_or_else(|| full.to_string_lossy().replace('\\', "/"));
                    // Oltre il limite il file si rifiuta: non serve leggerne il contenuto.
                    load(full, display, include && i < max, lines)
                })
                .collect();
            Done::Added { items, include }
        });
        self.prompt_attach_sync();
        self.invalidate();
        self.dock_invalidate();
    }

    fn prompt_attach_spawn(&mut self, job: impl FnOnce() -> Done + Send + 'static) {
        let (inbox, waker) = (self.prompt.attach.inbox.clone(), self.win.waker());
        let spawned = std::thread::Builder::new().name("prompt-attach".into()).spawn(move || {
            let done = job();
            inbox.lock().unwrap_or_else(|e| e.into_inner()).push(done);
            waker.wake(Wake::Usage);
        });
        if spawned.is_ok() {
            self.prompt.attach.pending += 1;
        }
    }

    /// Applica le letture arrivate; vero se il «Dopo» va rifatto.
    pub(super) fn prompt_attach_arrived(&mut self) -> bool {
        let state = &mut self.prompt.attach;
        let arrived = std::mem::take(&mut *state.inbox.lock().unwrap_or_else(|e| e.into_inner()));
        let news = !arrived.is_empty();
        for done in arrived {
            state.pending = state.pending.saturating_sub(1);
            match done {
                Done::Added { items, include } => state.add(items, include),
                Done::Reloaded { path, loaded } => state.reloaded(&path, *loaded),
            }
        }
        news
    }

    /// Prima di un'analisi: i contenuti di file cambiati si rileggono.
    pub(super) fn prompt_attach_check(&mut self) {
        let state = &mut self.prompt.attach;
        let mut changed: Vec<(String, PathBuf)> = Vec::new();
        for item in state.list.items().iter().filter(|i| i.kind == Kind::Content) {
            let Some(source) = state.sources.get_mut(&item.path) else { continue };
            let now = stamp(&source.full);
            if now != source.stamp {
                source.stamp = now;
                changed.push((item.path.clone(), source.full.clone()));
            }
        }
        for (path, full) in changed {
            self.prompt_attach_spawn(move || {
                let loaded = Box::new(load(full, path.clone(), true, None));
                Done::Reloaded { path, loaded }
            });
        }
    }

    /// Con una lettura in corso il «Dopo» non è completo: non si invia.
    pub(super) fn prompt_attach_block_send(&mut self) -> bool {
        let busy = self.prompt.attach.pending > 0;
        if busy {
            self.status_msg = tr("allegati ancora in lettura: riprova").to_string();
            self.invalidate();
        }
        busy
    }

    pub(super) fn prompt_attach_remove(&mut self, index: usize) {
        if self.prompt.attach.list.remove(index).is_some() {
            self.prompt.attach.dismiss_notes();
            self.prompt_analyze_now();
        }
    }

    pub(super) fn prompt_attach_dismiss(&mut self) {
        self.prompt.attach.dismiss_notes();
        self.prompt_attach_sync();
        self.invalidate();
        self.dock_invalidate();
    }

    /// Allinea l'elenco mostrato nella finestra.
    pub(super) fn prompt_attach_sync(&mut self) {
        let (rows, notes) = self.prompt.attach.view();
        self.explorer.set_prompt_attachments(&rows, &notes);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str, bytes: &[u8]) -> PathBuf {
        let path = std::env::temp_dir().join(format!("spritzer-attach-{}-{name}", std::process::id()));
        std::fs::write(&path, bytes).unwrap();
        path
    }

    fn loaded(candidate: Candidate) -> Loaded {
        Loaded { candidate, source: Source { full: PathBuf::new(), stamp: None }, too_big: false }
    }

    #[test]
    fn load_reads_text_and_refuses_binary_and_missing() {
        let text = temp("a.txt", b"\xEF\xBB\xBFuno\r\ndue");
        let c = load(text.clone(), "a.txt".into(), true, Some(Lines::line(2))).candidate;
        assert_eq!(c.text.as_deref(), Some("uno\ndue"));
        assert_eq!(c.lines, Some(Lines::line(2)));
        assert_eq!(load(text.clone(), "a.txt".into(), false, None).candidate.text, None);
        let bin = temp("b.bin", &[1, 0, 2]);
        assert!(load(bin.clone(), "b.bin".into(), false, None).candidate.binary);
        assert!(!load(PathBuf::from("non/esiste"), "x".into(), true, None).candidate.exists);
        assert!(load(std::env::temp_dir(), "t".into(), true, None).candidate.is_dir);
        let _ = (std::fs::remove_file(text), std::fs::remove_file(bin));
    }

    #[test]
    fn large_files_stay_references_and_a_cut_character_is_not_binary() {
        let big = temp("big.txt", "è".repeat(CONTENT_LIMIT).as_bytes());
        let l = load(big.clone(), "big.txt".into(), true, None);
        assert!(l.too_big && !l.candidate.binary && l.candidate.text.is_none());
        let r = load(big.clone(), "big.txt".into(), false, None);
        assert!(!r.too_big && !r.candidate.binary);
        let mut state = PromptAttachState::default();
        state.add(vec![l], true);
        assert_eq!(state.list.items()[0].kind, Kind::File);
        assert_eq!(state.notes.len(), 1);
        let _ = std::fs::remove_file(big);
    }

    #[test]
    fn duplicates_are_skipped_and_clear_empties() {
        let mut state = PromptAttachState::default();
        state.add(vec![loaded(Candidate::file("a.rs", "x")), loaded(Candidate::file("a.rs", "x"))], false);
        assert_eq!(state.list.len(), 1);
        state.add(vec![loaded(Candidate::file("a.rs", "x"))], true);
        assert_eq!(state.list.len(), 2);
        state.clear();
        assert!(state.list.is_empty() && state.sources.is_empty());
    }

    #[test]
    fn only_the_last_notes_are_shown() {
        let mut state = PromptAttachState::default();
        state.add((0..6).map(|i| loaded(Candidate::missing(format!("m{i}")))).collect(), false);
        let (rows, notes) = state.view();
        assert!(rows.is_empty());
        assert_eq!(notes.len(), SHOWN_NOTES + 1);
        assert!(notes[0].contains("m3"), "{notes:?}");
    }

    #[test]
    fn content_is_reduced_and_known_secrets_are_hidden_in_after() {
        let mut secrets = KnownSecrets::new();
        secrets.push("DB_PASSWORD", "estate2024");
        let mut list = Attachments::new();
        list.add(Candidate::file("conf.txt", "password=estate2024"), true);
        list.add(Candidate::folder("src"), false);
        let mut a = PromptAnalysis { after: "Controlla.".into(), ..PromptAnalysis::default() };
        append(&mut a, &list, &[], &[], &secrets, 0);
        assert!(a.after.starts_with("Controlla.\n\n--- conf.txt ---\n"), "{}", a.after);
        assert!(a.after.ends_with("src/"), "{}", a.after);
        assert!(!a.after.contains("estate2024"), "{}", a.after);
        assert!(a.after.contains("DB_PASSWORD"));
        assert!(a.tokens_after > 0);
        assert_eq!(a.transforms[0].id, FIXED_TRANSFORM);
    }

    #[test]
    fn attached_reductions_have_a_block_range_and_can_be_undone_and_redone() {
        let content = "test a ... ok\ntest b ... ok\nerror: test failed\n".repeat(12);
        let mut list = Attachments::new();
        list.add(Candidate::file("log.txt", content), true);
        let mut a = PromptAnalysis { after: "Controlla.".into(), ..PromptAnalysis::default() };
        append(&mut a, &list, &[], &[], &KnownSecrets::new(), 0);
        let trn = a
            .transforms
            .iter()
            .find(|t| t.id != FIXED_TRANSFORM)
            .expect("riduzione dell'allegato");
        let range = trn.block.clone().expect("posizione nel Dopo");
        // Il blocco parte dopo l'intestazione dell'allegato e contiene il log compresso.
        assert_eq!(&a.after[..range.start], "Controlla.\n\n--- log.txt ---\n");
        assert!(a.after[range.clone()].starts_with("[x24] test"), "{:?}", &a.after[range.clone()]);
        // Il range include il contenuto ridotto; subito dopo c'è la chiusura del blocco allegato.
        assert!(a.after[range.end..].starts_with("--- fine log.txt ---"), "{:?}", &a.after[range.end..]);
        assert!(!trn.undone);
        let id = trn.id;
        // Annullata: resta con la sua posizione e il testo torna intero.
        let mut b = PromptAnalysis { after: "Controlla.".into(), ..PromptAnalysis::default() };
        append(&mut b, &list, &[id], &[], &KnownSecrets::new(), 0);
        let off = b.transforms.iter().find(|t| t.id == id).unwrap();
        assert!(off.undone);
        assert!(off.block.is_some());
        // Rifatta: di nuovo attiva e segnata.
        let mut c = PromptAnalysis { after: "Controlla.".into(), ..PromptAnalysis::default() };
        append(&mut c, &list, &[], &[], &KnownSecrets::new(), 0);
        let again = c.transforms.iter().find(|t| t.id == id).unwrap();
        assert!(!again.undone && again.block.is_some());
    }

    #[test]
    fn without_attachments_the_analysis_is_untouched() {
        let mut a = PromptAnalysis { after: "x".into(), ..PromptAnalysis::default() };
        append(&mut a, &Attachments::new(), &[], &[], &KnownSecrets::new(), 0);
        assert_eq!(a, PromptAnalysis { after: "x".into(), ..PromptAnalysis::default() });
    }

    #[test]
    fn screenshot_reaches_the_after_with_its_path_and_has_a_thumbnail_row() {
        let img = crate::entity::geom::Raster { w: 4, h: 2, pixels: vec![10; 4 * 2 * 4], scale: 1.0 };
        let path = PathBuf::from(r"C:\Users\prova\AppData\Local\spritzer\captures\screenshot-77.png");
        let shot = Screenshot::new(path.clone(), &img, 123).unwrap();
        let mut state = PromptAttachState::default();
        assert_eq!(state.add_screenshot(shot.clone()), Ok(0));
        let (rows, notes) = state.view();
        assert!(notes.is_empty());
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].label, shot.reference());
        assert!(rows[0].thumb.as_ref().is_some_and(|t| std::sync::Arc::ptr_eq(t, &shot.thumb)));
        let mut a = PromptAnalysis { after: "Guarda.".into(), ..PromptAnalysis::default() };
        append(&mut a, &state.list, &[], &[], &KnownSecrets::new(), 0);
        assert!(a.after.contains(&format!("Screenshot: `{}`", path.display())), "{}", a.after);
        // Toglierlo lo toglie anche dal «Dopo».
        state.list.remove(0);
        let mut b = PromptAnalysis { after: "Guarda.".into(), ..PromptAnalysis::default() };
        append(&mut b, &state.list, &[], &[], &KnownSecrets::new(), 0);
        assert_eq!(b.after, "Guarda.");
    }

    #[test]
    fn screenshot_refusals_leave_a_note_without_adding_it() {
        let img = crate::entity::geom::Raster { w: 9, h: 9, pixels: vec![0; 9 * 9 * 4], scale: 1.0 };
        let shot = Screenshot::new(PathBuf::from("x.png"), &img, 10).unwrap();
        let mut state = PromptAttachState::default();
        state.list.set_limit(1);
        state.list.add(Candidate::file("a.rs", "x"), false);
        assert_eq!(state.add_screenshot(shot), Err(ScreenshotError::TooManyAttachments));
        let (rows, notes) = state.view();
        assert_eq!(rows.len(), 1);
        assert_eq!(notes.len(), 1);
        assert!(notes[0].contains("massimo 1") || notes[0].contains("1"));
        state.push_error("Cattura non riuscita: prova".into());
        let (_, notes) = state.view();
        assert_eq!(notes, vec!["Cattura non riuscita: prova"]);
    }
}
