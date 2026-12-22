//! Finestra del prompt: avviso sui file citati non salvati (#153, I-18). La regola pura e il testo
//! della nota sono in `entity::prompt_unsaved`; qui si confrontano i file a cui porta il prompt con
//! i documenti modificati dell'editor, si mette la nota sulla menzione e si esegue «Salva e invia».
//!
//! Il `.prompt.md` collegato alla finestra (#176) non conta: ha il suo «Salva».

use super::App;
use super::prompt_refs_glue::Found;
use crate::boundary::ui::explorer::{NoteSeverity, PromptNote};
use crate::entity::i18n::tr;
use crate::entity::prompt_unsaved::{cited_modified, unsaved_note};
use crate::entity::prompt::review::Family;
use std::ops::Range;
use std::path::{Path, PathBuf};

#[derive(Default)]
pub(super) struct UnsavedState {
    /// File a cui porta il prompt dell'ultima analisi.
    cited: Vec<PathBuf>,
    /// Documenti della nota mostrata: se cambiano si rifà l'analisi.
    shown: Vec<PathBuf>,
}

impl App {
    fn prompt_unsaved_root(&self) -> PathBuf {
        self.tabs.get(self.active).map(|t| PathBuf::from(&t.cwd)).unwrap_or_default()
    }

    /// Documenti citati con modifiche non salvate.
    fn prompt_unsaved_docs(&mut self) -> Vec<PathBuf> {
        if self.prompt.unsaved.cited.is_empty() {
            return Vec::new();
        }
        let root = self.prompt_unsaved_root();
        let mut modified = self.explorer.modified_files();
        without_linked(&root, &mut modified, self.prompt_file_path());
        cited_modified(&root, &modified, &self.prompt.unsaved.cited)
    }

    /// Nota dell'analisi in corso.
    pub(super) fn prompt_unsaved_analyzed(&mut self, found: &Found) -> Option<PromptNote> {
        self.prompt.unsaved.cited = found.files.iter().map(PathBuf::from).collect();
        let docs = self.prompt_unsaved_docs();
        self.prompt.unsaved.shown = docs.clone();
        let root = self.prompt_unsaved_root();
        let note = unsaved_note(&root, &docs, &self.prompt.unsaved.cited)?;
        let mentions = found.mentions.iter().chain(found.notes.iter().map(|(n, _)| n));
        Some(PromptNote {
            range: note_range(&root, &note.files, mentions),
            title: String::new(),
            message: note.message,
            severity: NoteSeverity::Warning,
            family: Family::FileNonSalvato,
            action: Some(note.action.to_string()),
            secondary_action: None,
            choices: Vec::new(),
            files: Vec::new(),
        })
    }

    /// Dopo ogni evento: un documento citato salvato o modificato cambia la nota.
    pub(super) fn prompt_unsaved_changed(&mut self) {
        if self.prompt_unsaved_docs() != self.prompt.unsaved.shown && self.explorer.prompt_snapshot().is_some() {
            self.prompt_analyze_data();
        }
    }

    /// «Salva e invia»: salva i file citati e poi invia con i controlli di «Invia». Se uno è in
    /// conflitto col disco o non si salva non si invia niente e il motivo va nella barra di stato.
    pub(super) fn prompt_save_and_send(&mut self) {
        if !self.prompt_has_destination() {
            self.status_msg = tr("scegli la destinazione: nessun file salvato e niente inviato").to_string();
            return;
        }
        let docs = self.prompt_unsaved_docs();
        // Prima si controllano tutti: un conflitto non lascia un salvataggio a metà.
        let blocked = docs.iter().find_map(|d| self.explorer.save_blocker(d));
        let saved = match blocked {
            Some(why) => Err(why),
            None => docs.iter().try_for_each(|d| self.explorer.save_file_doc(d)),
        };
        // Titoli delle finestre staccate.
        self.dock_sync();
        self.dock_invalidate();
        match saved {
            Ok(()) => self.prompt_send(true),
            Err(why) => {
                self.status_msg = why;
                self.prompt_analyze_now();
            }
        }
        self.invalidate();
    }
}

/// Toglie dai modificati il `.prompt.md` collegato alla finestra.
fn without_linked(root: &Path, modified: &mut Vec<PathBuf>, linked: Option<&Path>) {
    if let Some(linked) = linked {
        let linked = [linked.to_path_buf()];
        modified.retain(|m| cited_modified(root, std::slice::from_ref(m), &linked).is_empty());
    }
}

/// Dove sta la nota: la prima menzione (in ordine di testo) che porta a uno dei documenti `docs`;
/// senza, nessun tratto e la nota sta solo nell'elenco.
fn note_range<'a>(root: &Path, docs: &[PathBuf], mentions: impl Iterator<Item = &'a PromptNote>) -> Range<usize> {
    mentions
        .filter(|n| {
            let cited: Vec<PathBuf> = n.files.iter().flatten().map(|l| PathBuf::from(&l.spot.path)).collect();
            !cited_modified(root, docs, &cited).is_empty()
        })
        .map(|n| n.range.clone())
        .min_by_key(|r| r.start)
        .unwrap_or(0..0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::boundary::ui::explorer::FileLink;
    use crate::entity::prompt::preview::CodeSpot;

    fn mention(range: Range<usize>, path: &str) -> PromptNote {
        let spot = CodeSpot { path: path.to_string(), line: None, col: 0, name: String::new() };
        PromptNote {
            range,
            title: String::new(),
            message: String::new(),
            severity: NoteSeverity::Info,
            family: Family::Menzione,
            action: None,
            secondary_action: None,
            choices: Vec::new(),
            files: vec![Some(FileLink { label: path.to_string(), spot })],
        }
    }

    #[test]
    fn il_file_collegato_alla_finestra_non_conta() {
        let root = Path::new(r"C:\work");
        let other = PathBuf::from(r"C:\work\a.rs");
        let mut modified = vec![PathBuf::from(r"C:\Work\P.prompt.md"), other.clone()];
        without_linked(root, &mut modified, Some(Path::new(r"C:\work\p.prompt.md")));
        assert_eq!(modified, [other.clone()]);
        without_linked(root, &mut modified, None);
        assert_eq!(modified, [other]);
    }

    #[test]
    fn la_nota_sta_sulla_prima_menzione_di_un_file_non_salvato() {
        let root = Path::new(r"C:\work");
        let docs = [PathBuf::from(r"C:\work\src\sql.rs")];
        let notes = [mention(20..25, "src/sql.rs"), mention(0..4, "src/altro.rs"), mention(8..13, "src/sql.rs")];
        assert_eq!(note_range(root, &docs, notes.iter()), 8..13);
        assert_eq!(note_range(root, &docs, notes[1..2].iter()), 0..0);
    }
}
