//! Finestra del prompt collegata a un file `.prompt.md` del workspace (#176): apertura, «Salva»
//! (`Ctrl+S`), allineamento con l'editor e il disco, «Chiudi file» e uscita dall'app.
//!
//! Regole in `entity/prompt/file_sync.rs`, formato in `entity/prompt/file.rs`. Mentre un file è
//! collegato la bozza (`prompt_draft_glue.rs`) è la copia di recupero delle modifiche non salvate
//! di quel file, e la bozza della finestra senza file resta dov'è.

use super::App;
use crate::boundary::platform::window::PromptColors;
use crate::boundary::system::prompt_drafts;
use crate::boundary::ui::explorer::PromptFileTag;
use crate::entity::console::Console;
use crate::entity::i18n::{fill, tr};
use crate::entity::prompt::file::{PromptFile, is_prompt_path};
use crate::entity::prompt::file_sync::{
    Action, is_dirty, reconcile, recovery_copy, same_draft, save_conflicts, worth_recovering,
};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

/// Ogni quanto al massimo si ricontrolla il file sul disco.
const STAT_EVERY: Duration = Duration::from_millis(300);

pub(super) struct FileLink {
    pub(super) path: PathBuf,
    /// Ultima lettura del file: fine riga e BOM con cui riscriverlo se nel frattempo sparisce.
    format: PromptFile,
    /// Ultimo testo su cui finestra e sorgente (editor o disco) erano d'accordo.
    base: String,
    /// Testo del disco di cui la finestra tiene già conto.
    seen: Option<String>,
    /// Testo del disco all'ultimo controllo; `None` se il file non c'è.
    now: Option<String>,
    stamp: Option<(SystemTime, u64)>,
    checked: Option<Instant>,
    conflict: bool,
    /// Esiste una copia di recupero da cancellare quando la finestra torna pulita.
    recovery: bool,
}

/// Inizio delle chiavi delle copie di recupero, fra quelle delle bozze.
pub(super) const RECOVERY_PREFIX: &str = "prompt-file:";

/// Chiave della copia di recupero di un file.
pub(super) fn recovery_key(path: &Path) -> String {
    format!("{RECOVERY_PREFIX}{}", path.display())
}

fn file_name(path: &Path) -> String {
    path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

fn stamp(path: &Path) -> Option<(SystemTime, u64)> {
    let m = std::fs::metadata(path).ok()?;
    Some((m.modified().ok()?, m.len()))
}

/// Il file com'è adesso: `Ok(None)` se non c'è, errore se non si legge o non è UTF-8.
fn read_now(path: &Path) -> Result<Option<PromptFile>, String> {
    match std::fs::metadata(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        _ => PromptFile::read(path).map(Some),
    }
}

/// Scelta dell'utente davanti a modifiche non salvate.
#[derive(PartialEq)]
enum Unsaved {
    Save,
    Discard,
    Cancel,
}

impl App {
    /// File collegato alla finestra del prompt.
    pub(super) fn prompt_file_path(&self) -> Option<&Path> {
        self.prompt.file.as_ref().map(|f| f.path.as_path())
    }

    /// Il `.prompt.md` a vista nell'editor, per le aperture da menu quando non c'è un file
    /// collegato.
    pub(super) fn prompt_file_shown(&self) -> Option<PathBuf> {
        if self.prompt.file.is_some() {
            return None;
        }
        self.explorer.shown_file().filter(|p| is_prompt_path(p)).map(Path::to_path_buf)
    }

    /// Collega la finestra (già aperta) a `path`.
    pub(super) fn prompt_file_bind(&mut self, path: &Path) {
        if self.prompt_file_path() == Some(path) || self.prompt_instructions_too_big(path) {
            return;
        }
        let file = match PromptFile::read(path) {
            Ok(f) => f,
            Err(e) => {
                self.status_msg = e;
                return;
            }
        };
        let Some(snap) = self.explorer.prompt_snapshot() else { return };
        let unbound = self.prompt.file.is_none();
        if !unbound {
            if !self.prompt_file_release() {
                return;
            }
        } else if !snap.text.trim().is_empty() && snap.text != file.text() && !self.prompt_file_keep_draft(&snap.text) {
            return;
        }
        // La bozza senza file va sul disco prima che la chiave diventi quella del file.
        self.prompt_draft_flush();
        // Passando da un file all'altro resta il testo di quando non c'era nessun file.
        if unbound {
            self.prompt.before_file = Some(snap.text.clone()).filter(|t| !t.trim().is_empty());
        }
        let disk = file.text().to_string();
        self.prompt.file = Some(FileLink {
            path: path.to_path_buf(),
            base: disk.clone(),
            seen: Some(disk.clone()),
            now: Some(disk.clone()),
            format: file,
            stamp: stamp(path),
            checked: Some(Instant::now()),
            conflict: false,
            recovery: false,
        });
        self.prompt.undone.clear();
        self.prompt.pending_version = None;
        self.explorer.set_prompt_text(snap.console, &disk, false);
        let known = self.prompt_known_secrets();
        let copy = prompt_drafts::load_draft(&recovery_key(path), 0);
        // Un segreto diventato noto dopo la scrittura della copia non resta sul disco.
        if copy.as_deref().is_some_and(|c| recovery_copy(c, &known).is_none()) {
            let _ = prompt_drafts::delete_draft(&recovery_key(path), 0);
        }
        let recovered = copy.filter(|c| worth_recovering(c, &disk, &known));
        if let Some(text) = recovered
            && self.explorer.edit_prompt_text(snap.console, &text)
        {
            self.status_msg = tr("modifiche non salvate riprese: Ctrl+Z torna al testo del file").to_string();
            if let Some(f) = self.prompt.file.as_mut() {
                f.recovery = true;
            }
        }
        if let Some(s) = self.explorer.prompt_snapshot() {
            self.prompt_draft_track(&s.text);
        }
        self.prompt.refs.forget_results();
        self.prompt_file_show();
    }

    /// Il testo senza file resta in memoria per «Chiudi file» e come bozza della destinazione,
    /// con i segreti noti oscurati. Se la bozza non si può aggiornare (salvataggio non riuscito,
    /// o la destinazione ne ha già un'altra) chiede prima di aprire. False = non aprire il file.
    fn prompt_file_keep_draft(&mut self, text: &str) -> bool {
        self.prompt_draft_flush();
        let root = self.tabs.get(self.active).map(|t| t.cwd.clone()).unwrap_or_default();
        let dest = self.prompt.destination.map_or(0, |d| d.0);
        let known = self.prompt_known_secrets();
        let free = prompt_drafts::load_draft(&root, dest).is_none_or(|d| same_draft(&d, text, &known));
        if free && prompt_drafts::save_draft(&root, dest, &known.obscure(text).text).is_ok() {
            self.status_msg = tr("il testo che c'era resta come bozza: «Chiudi file» lo riporta").to_string();
            return true;
        }
        let colors = self.prompt_file_colors();
        let ask = tr("Il testo «Prima» non si può salvare come bozza: resta solo fino alla chiusura di Spritzer («Chiudi file» lo riporta).");
        self.win.confirm(tr("Aprire il file?"), ask, tr("Apri"), colors)
    }

    fn prompt_file_colors(&self) -> PromptColors {
        let t = self.theme;
        PromptColors { bg: t.mantle, fg: t.fg, muted: t.muted, field: t.surface, accent: t.accent, warn: t.warn, err: t.err }
    }

    /// Modifiche della finestra non ancora nel file.
    fn prompt_file_dirty(&mut self) -> bool {
        let Some(snap) = self.explorer.prompt_snapshot() else { return false };
        self.prompt.file.as_ref().is_some_and(|f| is_dirty(&snap.text, f.now.as_deref()))
    }

    fn prompt_file_ask_unsaved(&mut self) -> Unsaved {
        let name = self.prompt_file_path().map(file_name).unwrap_or_default();
        let text = fill("«{}» ha modifiche non salvate in Prompt Cleaner.", &[&name]);
        match self.win.choose(&text, &["Salva", "Scarta", "Annulla"], self.prompt_file_colors()) {
            Some(0) => Unsaved::Save,
            Some(1) => Unsaved::Discard,
            _ => Unsaved::Cancel,
        }
    }

    /// Lascia il file collegato dopo aver chiesto delle modifiche non salvate. False = annullato.
    fn prompt_file_release(&mut self) -> bool {
        self.prompt_file_recheck();
        self.prompt_file_sync();
        if self.prompt_file_dirty() {
            match self.prompt_file_ask_unsaved() {
                Unsaved::Save => {
                    if !self.prompt_file_save() {
                        return false;
                    }
                }
                Unsaved::Discard => {}
                Unsaved::Cancel => return false,
            }
        }
        self.prompt_draft_sent("");
        self.prompt.file = None;
        self.explorer.set_prompt_file(None);
        true
    }

    /// «Chiudi file»: torna la finestra senza file, con la sua bozza.
    pub(super) fn prompt_file_close(&mut self) {
        let Some(snap) = self.explorer.prompt_snapshot() else { return };
        if !self.prompt_file_release() {
            return;
        }
        // Il testo di prima torna identico dalla memoria; senza, la bozza della destinazione
        // (con i suoi template: un `.prompt.md` non li ricorda, la bozza sì).
        let (text, templates) = match self.prompt.before_file.take() {
            Some(t) => (t, None),
            None => self.prompt_draft_restore().unwrap_or_default(),
        };
        self.explorer.set_prompt_text(snap.console, &text, false);
        if let Some(templates) = templates {
            self.explorer.set_prompt_templates(snap.console, &templates);
        }
        // La chiave torna quella senza file: il testo ripreso non è una modifica.
        self.prompt_draft_track(&text);
        self.prompt.undone.clear();
        self.prompt.pending_version = None;
        self.prompt_analyze_now();
    }

    /// Al prossimo allineamento il disco si rilegge comunque.
    pub(super) fn prompt_file_recheck(&mut self) {
        if let Some(f) = self.prompt.file.as_mut() {
            f.checked = None;
        }
    }

    /// Rilegge il disco se il file è cambiato (non più spesso di [`STAT_EVERY`]).
    fn prompt_file_poll(&mut self) {
        let Some(f) = self.prompt.file.as_mut() else { return };
        if f.checked.is_some_and(|t| t.elapsed() < STAT_EVERY) {
            return;
        }
        f.checked = Some(Instant::now());
        let st = stamp(&f.path);
        if st == f.stamp {
            return;
        }
        match read_now(&f.path) {
            Ok(Some(file)) => {
                f.stamp = st;
                f.now = Some(file.text().to_string());
                f.format = file;
                // Gli editor senza modifiche seguono il disco: salvandoli non lo riportano indietro.
                let (path, text) = (f.path.clone(), f.now.clone().unwrap_or_default());
                self.explorer.prompt_file_editor_saved(&path, &text, true);
            }
            Ok(None) => {
                f.stamp = st;
                f.now = None;
            }
            // Illeggibile (scrittura a metà, altra codifica): si rilegge quando cambia ancora.
            Err(e) => {
                f.stamp = st;
                self.status_msg = e;
            }
        }
    }

    /// Porta nella finestra le modifiche fatte al file nell'editor o sul disco, senza coprire
    /// quelle della finestra.
    pub(super) fn prompt_file_sync(&mut self) {
        if self.prompt.file.is_none() {
            return;
        }
        self.prompt_file_poll();
        let Some(snap) = self.explorer.prompt_snapshot() else { return };
        let Some(path) = self.prompt_file_path().map(Path::to_path_buf) else { return };
        let editor = self.explorer.prompt_file_editor(&path);
        let Some(f) = self.prompt.file.as_mut() else { return };
        let source = match editor {
            Some((text, true)) => text,
            _ => f.now.clone().unwrap_or_else(|| f.base.clone()),
        };
        let mut take = false;
        match reconcile(&f.base, &snap.text, &source) {
            Action::Nothing => {
                // Sorgente di nuovo quella di partenza: il conflitto non c'è più.
                f.conflict = false;
            }
            Action::Agree => {
                f.base = source.clone();
                f.conflict = false;
            }
            Action::TakeSource => {
                f.base = source.clone();
                f.conflict = false;
                take = true;
            }
            Action::Conflict => {
                if !f.conflict {
                    f.conflict = true;
                    self.status_msg = tr("il file è cambiato e la finestra ha modifiche: «Salva» chiede cosa tenere").to_string();
                }
            }
        }
        if f.now.as_deref() == Some(f.base.as_str()) {
            f.seen = f.now.clone();
        }
        if take {
            self.explorer.edit_prompt_text(snap.console, &source);
        }
        self.prompt_file_show();
    }

    /// Dopo il salvataggio della bozza: finestra pulita = console salvata e niente copia di
    /// recupero.
    pub(super) fn prompt_file_after_track(&mut self, console: Console, text: &str) {
        let Some(f) = self.prompt.file.as_mut() else { return };
        let dirty = is_dirty(text, f.now.as_deref());
        let drop_copy = !dirty && f.recovery;
        f.recovery = dirty;
        if drop_copy {
            self.prompt_draft_sent(text);
        }
        if !dirty {
            self.explorer.prompt_mark_saved(console);
        }
        self.prompt_file_show();
    }

    /// Nome, modifiche e conflitto nell'intestazione del «Prima».
    fn prompt_file_show(&mut self) {
        let dirty = self.prompt_file_dirty();
        let tag = self.prompt.file.as_ref().map(|f| PromptFileTag { name: file_name(&f.path), dirty, conflict: f.conflict, instructions: crate::entity::prompt::instructions::is_instruction_path(&f.path) });
        if self.explorer.set_prompt_file(tag) {
            self.invalidate();
            self.dock_invalidate();
        }
    }

    /// «Salva» (`Ctrl+S`): scrive nel file il solo «Prima», con il fine riga e il BOM del file.
    /// True se il file è stato scritto. Senza file collegato non fa nulla.
    pub(super) fn prompt_file_save(&mut self) -> bool {
        let Some(snap) = self.explorer.prompt_snapshot() else { return false };
        let Some(path) = self.prompt_file_path().map(Path::to_path_buf) else { return false };
        let disk = match read_now(&path) {
            Ok(d) => d,
            Err(e) => {
                self.status_msg = e;
                return false;
            }
        };
        let editor = self.explorer.prompt_file_editor(&path);
        let Some(f) = self.prompt.file.as_ref() else { return false };
        let now = disk.as_ref().map(|d| d.text().to_string());
        let source = match editor {
            Some((text, true)) => text,
            _ => now.clone().unwrap_or_else(|| f.base.clone()),
        };
        if save_conflicts(&f.base, &snap.text, &source, f.seen.as_deref(), now.as_deref()) {
            let name = file_name(&path);
            let ask = fill("«{}» è cambiato fuori da questa finestra.", &[&name]);
            let labels = ["Sovrascrivi il file", "Ricarica dal file", "Annulla"];
            match self.win.choose(&ask, &labels, self.prompt_file_colors()) {
                Some(0) => {}
                Some(1) => {
                    if let Some(f) = self.prompt.file.as_mut() {
                        f.base = source.clone();
                        f.now = now.clone();
                        f.seen = now;
                        f.conflict = false;
                    }
                    self.explorer.edit_prompt_text(snap.console, &source);
                    self.prompt_analyze_now();
                    self.prompt_file_show();
                    return false;
                }
                _ => return false,
            }
        }
        let Some(f) = self.prompt.file.as_mut() else { return false };
        let mut out = disk.unwrap_or_else(|| f.format.clone());
        out.set_text(&snap.text);
        if let Err(e) = out.save(&path) {
            self.status_msg = e;
            self.invalidate();
            return false;
        }
        f.format = PromptFile::parse(&out.serialize());
        f.base = snap.text.clone();
        f.seen = Some(snap.text.clone());
        f.now = Some(snap.text.clone());
        f.stamp = stamp(&path);
        f.conflict = false;
        f.recovery = false;
        self.explorer.prompt_file_editor_saved(&path, &snap.text, false);
        self.explorer.prompt_mark_saved(snap.console);
        if crate::entity::prompt::instructions::is_instruction_path(&path) {
            self.prompt_conflicts_invalidate();
        }
        self.prompt_draft_sent(&snap.text);
        self.status_msg = fill("salvato in «{}»", &[&file_name(&path)]);
        self.prompt_file_show();
        self.invalidate();
        true
    }

    /// Prima di uscire dall'app: salva o scarta le modifiche della finestra al file collegato.
    /// False = annullato.
    pub(super) fn prompt_file_confirm_quit(&mut self) -> bool {
        self.prompt_file_recheck();
        self.prompt_file_sync();
        if !self.prompt_file_dirty() {
            return true;
        }
        match self.prompt_file_ask_unsaved() {
            Unsaved::Save => self.prompt_file_save(),
            Unsaved::Discard => {
                let Some(snap) = self.explorer.prompt_snapshot() else { return true };
                let text = self.prompt.file.as_ref().and_then(|f| f.now.clone()).unwrap_or_default();
                self.explorer.set_prompt_text(snap.console, &text, false);
                self.prompt_draft_sent(&text);
                true
            }
            Unsaved::Cancel => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn read_now_distingue_file_mancante_e_illeggibile() {
        let dir = std::env::temp_dir().join(format!("spritzer-prompt-link-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("con spazi.prompt.md");
        assert_eq!(read_now(&p), Ok(None));
        std::fs::write(&p, "a\r\nb").unwrap();
        assert_eq!(read_now(&p).unwrap().unwrap().text(), "a\nb");
        assert!(stamp(&p).is_some());
        std::fs::write(&p, [0xFF, 0xFE, 0x00]).unwrap();
        assert!(read_now(&p).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn la_copia_di_recupero_ha_una_chiave_per_file() {
        assert_ne!(recovery_key(Path::new(r"C:\a\x.prompt.md")), recovery_key(Path::new(r"C:\b\x.prompt.md")));
        assert!(recovery_key(Path::new("x.prompt.md")).starts_with("prompt-file:"));
    }
}
