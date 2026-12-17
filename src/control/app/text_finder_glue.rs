//! Cerca nei file (docs/PIANO-RICERCA-E-INDICE.md §5.B): `find-in-files` apre
//! `boundary::ui::text_finder`; a ogni cambio di query, opzioni o filtro si annulla la ricerca
//! precedente e se ne avvia una nuova con `IndexRegistry::search`, passando l'`UnsavedSet` dei
//! documenti del workspace (`Buffer::snapshot`, piano §4-bis); i lotti arrivano con `Wake::Search`.
//! `Invio` apre il risultato alla riga e colonna (tab già aperta per i non salvati). Le opzioni
//! restano per la sessione.
//!
//! Niente ritardo sui tasti: avviare una ricerca costa microsecondi alla UI (il lavoro va al pool
//! dell'indice) e sostituire la maniglia annulla la precedente.
//!
//! Anteprima: per i non salvati dal testo in memoria passato alla ricerca (stesse righe dei
//! risultati); per i file su disco il testo si legge **in un thread** (un file su un disco di rete
//! o su OneDrive può tardare: la UI non aspetta mai), al più uno alla volta, e torna con
//! `Wake::Search`; l'ultimo file letto resta in memoria, così scorrere i risultati dello stesso
//! file non rilegge il disco.
//!
//! Agganci chiamati da `finder_hooks.rs`. Ondata 3, agente 3c.

use super::App;
use crate::boundary::platform::clipboard;
use crate::boundary::system::index::{SearchHandle, SearchRequest};
use crate::boundary::ui::text_finder::{TextFinder, TextFinderEvent};
use crate::control::input::{CursorKind, MouseButton, Wake};
use crate::entity::i18n::tr;
use crate::entity::index::{MAX_FILE_BYTES, Origin, SearchOpts, UnsavedDoc};
use crate::entity::keys::{VK_DOWN, VK_END, VK_ESCAPE, VK_HOME, VK_NEXT, VK_PRIOR, VK_RETURN, VK_TAB, VK_UP};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};

/// Tetto ai risultati di una ricerca.
const MAX_HITS: usize = 5_000;
/// Righe dell'anteprima e quante stanno sopra quella del risultato.
const PREVIEW_LINES: usize = 10;
const PREVIEW_BEFORE: usize = 4;
/// Byte massimi di una riga dell'anteprima (righe enormi, es. file minimizzati).
const PREVIEW_LINE_MAX: usize = 1_000;
/// `V` (Ctrl+V incolla nel campo).
const VK_V: u16 = 0x56;

/// Testo di un file letto per l'anteprima (`None` = illeggibile, binario o troppo grande).
type FileText = (PathBuf, Option<Arc<str>>);

#[derive(Default)]
pub(super) struct TextFinderUi {
    pub popup: Option<TextFinder>,
    pub handle: Option<SearchHandle>,
    /// Opzioni ricordate per la sessione.
    pub opts: SearchOpts,
    /// Cartella del workspace della ricerca aperta.
    root: PathBuf,
    /// Documenti non salvati passati all'ultima ricerca (per l'anteprima: stesse righe).
    unsaved: Vec<UnsavedDoc>,
    /// Ultimo file letto per l'anteprima.
    cache: Option<FileText>,
    /// Lettura in corso in un thread (al più una).
    reading: Option<Receiver<FileText>>,
}

/// Percorso di un risultato: `Disk` è relativo al workspace con `/`, `Unsaved` è già completo.
fn hit_path(root: &Path, origin: &Origin) -> PathBuf {
    match origin {
        Origin::Disk(rel) => root.join(rel.replace('/', "\\")),
        Origin::Unsaved(p) => p.clone(),
    }
}

/// Riga accorciata a `PREVIEW_LINE_MAX` byte, su un confine di carattere.
fn clip_line(s: &str) -> String {
    let mut end = s.len().min(PREVIEW_LINE_MAX);
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    s[..end].to_string()
}

/// Finestra di anteprima: fino a `PREVIEW_LINES` righe attorno a `line` (0-based), con
/// `PREVIEW_BEFORE` righe sopra quando ci sono; restituisce le righe (senza `\r`) e il numero
/// della prima. Se il testo è più corto (file cambiato dopo la ricerca) si parte dall'ultima.
fn preview_window(text: &str, line: u32) -> (Vec<String>, u32) {
    let total = text.split('\n').count();
    let line = (line as usize).min(total.saturating_sub(1));
    let first = line.saturating_sub(PREVIEW_BEFORE);
    let lines = text.split('\n').skip(first).take(PREVIEW_LINES).map(|l| clip_line(l.strip_suffix('\r').unwrap_or(l))).collect();
    (lines, first as u32)
}

/// Legge il testo di un file per l'anteprima (gira in un thread): niente file oltre
/// `MAX_FILE_BYTES` né binari (`\0` nei primi 8 KB, come la ricerca).
fn read_text(path: &Path) -> Option<Arc<str>> {
    if std::fs::metadata(path).ok()?.len() > MAX_FILE_BYTES {
        return None;
    }
    let bytes = std::fs::read(path).ok()?;
    if bytes[..bytes.len().min(8192)].contains(&0) {
        return None;
    }
    Some(Arc::from(String::from_utf8_lossy(&bytes).as_ref()))
}

impl App {
    /// `find-in-files`: apre il popup sul workspace attivo, con le opzioni ricordate e come query
    /// il testo selezionato nell'editor (se su una riga sola); con una query cerca subito.
    pub(super) fn open_text_finder(&mut self) {
        let cwd = self.tabs[self.active].cwd.clone();
        if cwd.is_empty() {
            self.status_msg = tr("Cerca nei file: nessun workspace attivo").to_string();
            self.invalidate();
            return;
        }
        let query = self.explorer.selected_line().unwrap_or_default();
        self.tf_close();
        self.tf.root = PathBuf::from(cwd);
        self.tf.popup = Some(TextFinder::new(self.tf.opts, query));
        self.tf_search();
        self.invalidate();
    }

    /// Chiude il popup e annulla ricerca e letture.
    fn tf_close(&mut self) {
        self.tf.popup = None;
        self.tf.handle = None;
        self.tf.unsaved.clear();
        self.tf.cache = None;
        self.tf.reading = None;
    }

    /// Annulla la ricerca in corso e ne avvia una con query, opzioni e filtro del popup.
    fn tf_search(&mut self) {
        self.tf.handle = None;
        let Some(p) = self.tf.popup.as_mut() else { return };
        p.clear();
        self.tf.opts = p.opts();
        let (query, filter) = (p.query().to_string(), p.filter().to_string());
        if query.is_empty() {
            self.tf.unsaved.clear();
            return;
        }
        let root = self.tf.root.clone();
        let unsaved = self.explorer.unsaved_docs(&root);
        self.tf.unsaved = unsaved.clone();
        let req = SearchRequest { root, query, opts: self.tf.opts, filter, unsaved, max_hits: MAX_HITS };
        self.tf.handle = Some(self.idx.registry.search(req));
    }

    /// Esito di un evento del popup.
    fn tf_event(&mut self, ev: TextFinderEvent) {
        match ev {
            TextFinderEvent::None => return,
            TextFinderEvent::Redraw => {}
            TextFinderEvent::Search => self.tf_search(),
            TextFinderEvent::Preview(_) => self.tf_preview(),
            TextFinderEvent::Open(i) => self.tf_open(i),
            TextFinderEvent::Close => self.tf_close(),
        }
        self.invalidate();
    }

    /// Carica l'anteprima chiesta dal popup, se il testo è disponibile; altrimenti avvia la
    /// lettura del file in un thread (risposta con `Wake::Search`).
    fn tf_preview(&mut self) {
        let Some(p) = self.tf.popup.as_ref() else { return };
        let Some(i) = p.wants_preview() else { return };
        let hit = &p.found()[i].hit;
        let text = match &hit.origin {
            Origin::Unsaved(path) => self.tf.unsaved.iter().find(|d| &d.path == path).map(|d| d.text.clone()),
            Origin::Disk(_) => {
                let path = hit_path(&self.tf.root, &hit.origin);
                match &self.tf.cache {
                    Some((p, t)) if *p == path => t.clone(),
                    _ => {
                        if self.tf.reading.is_none() {
                            let (tx, rx) = channel();
                            let waker = self.win.waker();
                            std::thread::spawn(move || {
                                let text = read_text(&path);
                                let _ = tx.send((path, text));
                                waker.wake(Wake::Search);
                            });
                            self.tf.reading = Some(rx);
                        }
                        return;
                    }
                }
            }
        };
        let (lines, first) = match text {
            Some(t) => preview_window(&t, hit.line),
            // Illeggibile o troppo grande: la sola riga del risultato (accorciata come nell'elenco).
            None => (vec![hit.line_text.clone()], hit.line),
        };
        if let Some(p) = self.tf.popup.as_mut() {
            p.set_preview(lines, first);
        }
    }

    /// Apre il risultato `i` nell'editor alla riga e colonna (tab già aperta per i non salvati).
    fn tf_open(&mut self, i: usize) {
        let Some(f) = self.tf.popup.as_ref().and_then(|p| p.found().get(i)) else { return };
        let path = hit_path(&self.tf.root, &f.hit.origin);
        let (line, start, end) = (f.hit.line as usize, f.hit.start as usize, f.hit.end as usize);
        self.tf_close();
        if !self.explorer.visible {
            self.toggle_explorer();
        }
        self.explorer.open_at(&path, line, start, end);
        self.relayout();
    }

    /// Con il popup aperto la tastiera è sua (`true` sempre). I tasti che generano un carattere
    /// per il campo (lettere, `Backspace`, `Ctrl+Backspace`) non si mangiano: il testo arriva in
    /// `tf_char`. Con `Alt` si mangia sempre (il carattere di sistema andrebbe al terminale).
    pub(super) fn tf_key_down(&mut self, vk: u16) -> bool {
        if self.tf.popup.is_none() {
            return false;
        }
        let m = self.mods;
        if m.alt || matches!(vk, VK_ESCAPE | VK_RETURN | VK_TAB | VK_UP | VK_DOWN | VK_HOME | VK_END | VK_PRIOR | VK_NEXT) || (m.ctrl && vk == VK_V) {
            self.eat_char();
        }
        let Some(p) = self.tf.popup.as_mut() else { return false };
        let ev = if m.ctrl && !m.alt && vk == VK_V {
            // Incolla nel campo la prima riga degli appunti.
            let text = clipboard::get_text().unwrap_or_default();
            let mut ev = TextFinderEvent::None;
            for c in text.lines().next().unwrap_or("").chars() {
                if p.char(c) == TextFinderEvent::Search {
                    ev = TextFinderEvent::Search;
                }
            }
            ev
        } else {
            p.key(vk, m.ctrl, m.alt, m.shift)
        };
        self.tf_event(ev);
        true
    }

    pub(super) fn tf_char(&mut self, c: char) -> bool {
        let Some(p) = self.tf.popup.as_mut() else { return false };
        let ev = p.char(c);
        self.tf_event(ev);
        true
    }

    /// Click: dentro il popup ai suoi controlli, fuori lo chiude (annullando la ricerca).
    pub(super) fn tf_mouse_down(&mut self, button: MouseButton, x: f32, y: f32, double: bool) -> bool {
        let b = self.client_dip();
        let Some(p) = self.tf.popup.as_mut() else { return false };
        let ev = if button == MouseButton::Left || !p.rect(b).contains(x, y) { p.click(x, y, b, double) } else { TextFinderEvent::None };
        self.tf_event(ev);
        true
    }

    pub(super) fn tf_mouse_move(&mut self, x: f32, y: f32) -> bool {
        let b = self.client_dip();
        let Some(p) = self.tf.popup.as_mut() else { return false };
        if p.mouse_move(x, y, b) {
            self.invalidate();
        }
        true
    }

    pub(super) fn tf_wheel(&mut self, delta: i32) -> bool {
        let Some(p) = self.tf.popup.as_mut() else { return false };
        p.wheel(delta);
        self.invalidate();
        true
    }

    pub(super) fn tf_cursor(&self, _x: f32, _y: f32) -> Option<CursorKind> {
        self.tf.popup.as_ref().map(|_| CursorKind::Arrow)
    }

    /// `Wake::Search`: lotti nuovi della ricerca in corso e file letti per l'anteprima.
    pub(super) fn tf_search_wake(&mut self) {
        if let Some(rx) = &self.tf.reading
            && let Ok(read) = rx.try_recv()
        {
            self.tf.cache = Some(read);
            self.tf.reading = None;
        }
        let Some(p) = self.tf.popup.as_mut() else { return };
        if let Some(h) = &self.tf.handle {
            let batch = h.take();
            let done = batch.done;
            p.push(batch);
            if done {
                self.tf.handle = None;
            }
        }
        self.tf_preview();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hit_path_from_origin() {
        let root = Path::new(r"C:\ws");
        assert_eq!(hit_path(root, &Origin::Disk("src/a/b.rs".into())), PathBuf::from(r"C:\ws\src\a\b.rs"));
        let p = PathBuf::from(r"C:\ws\console-sql-1");
        assert_eq!(hit_path(root, &Origin::Unsaved(p.clone())), p);
    }

    #[test]
    fn preview_window_around_line() {
        let text: String = (0..30).map(|i| format!("r{i}\r\n")).collect();
        let (lines, first) = preview_window(&text, 10);
        assert_eq!(first, 6);
        assert_eq!(lines.len(), PREVIEW_LINES);
        assert_eq!(lines[4], "r10");
        // In cima al file.
        let (lines, first) = preview_window(&text, 1);
        assert_eq!((first, lines[0].as_str(), lines[1].as_str()), (0, "r0", "r1"));
        // In fondo: le righe che restano.
        let (lines, first) = preview_window("a\nb\nc", 2);
        assert_eq!((first, lines), (0, vec!["a".to_string(), "b".into(), "c".into()]));
        // Riga oltre il testo (file accorciato dopo la ricerca): si parte dall'ultima.
        let (lines, first) = preview_window("a\nb", 99);
        assert_eq!((first, lines.last().map(String::as_str)), (0, Some("b")));
    }

    #[test]
    fn preview_lines_are_clipped_on_char_boundary() {
        let long = "è".repeat(PREVIEW_LINE_MAX);
        let (lines, _) = preview_window(&long, 0);
        assert!(lines[0].len() <= PREVIEW_LINE_MAX && lines[0].chars().all(|c| c == 'è'));
    }
}
