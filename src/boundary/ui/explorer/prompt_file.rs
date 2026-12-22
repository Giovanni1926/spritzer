//! La parte della finestra del prompt che riguarda il file `.prompt.md` collegato (#176): richiesta
//! di apertura dall'albero, editor del file in ogni collocazione e nome mostrato nella finestra.
//! L'orchestrazione è in `src/control/app/prompt_file_glue.rs`.

use super::editor::Editor;
use super::prompt_view::{FileTag, PromptOut};
use super::{Doc, Explorer, rules_same};
use crate::entity::console::Console;
use crate::entity::prompt::file::is_prompt_path;
use crate::entity::prompt::instructions::is_instruction_path;
use std::path::Path;

impl Explorer {
    /// L'utente ha aperto `path`: se è un `.prompt.md` ora a vista nell'editor, il control apre
    /// anche Prompt Cleaner su quel file.
    pub fn request_prompt_window(&mut self, path: &Path) {
        let shown = self.shown_file().is_some_and(|p| rules_same(p, path));
        if shown && is_prompt_path(path) {
            self.prompt_out.push(PromptOut::OpenPromptFile(path.to_path_buf()));
        }
    }

    /// Menu «Controlla in Prompt Cleaner» su un file di istruzioni (#158): il control lo collega
    /// alla finestra come un `.prompt.md`.
    pub(super) fn check_instructions(&mut self, path: std::path::PathBuf) {
        self.prompt_out.push(PromptOut::OpenPromptFile(path));
    }

    /// La tab `i` mostra un file di istruzioni.
    pub(super) fn tab_is_instructions(&self, i: usize) -> bool {
        self.tabs.items().get(i).is_some_and(|k| !k.diff && is_instruction_path(&k.path))
    }

    /// Testo e «modificato» dell'editor che ha aperto `path`, in qualunque collocazione.
    pub fn prompt_file_editor(&mut self, path: &Path) -> Option<(String, bool)> {
        let mut found: Option<(String, bool)> = None;
        self.each_file_editor_mut(path, |e| {
            // Se più editor hanno il file vince quello con modifiche.
            if found.as_ref().is_none_or(|(_, m)| !m) {
                found = Some((e.buf.text(), e.modified()));
            }
        });
        found
    }

    /// Porta negli editor di `path` il testo appena salvato (o riletto): restano senza modifiche, e
    /// ciò che avevano prima si riprende con `Ctrl+Z`. Con `only_clean` quelli modificati restano
    /// come sono.
    pub fn prompt_file_editor_saved(&mut self, path: &Path, text: &str, only_clean: bool) {
        self.each_file_editor_mut(path, |e| {
            if only_clean && e.modified() {
                return;
            }
            e.buf.set_text(text);
            e.buf.mark_saved();
            e.refresh_disk();
        });
    }

    /// Il testo della finestra `c` è quello del file: la console non è «modificata».
    pub fn prompt_mark_saved(&mut self, c: Console) {
        self.with_console_mut(c, |e| e.buf.mark_saved());
    }

    /// Nome e stato del file collegato nella vista del prompt. True se è cambiato qualcosa.
    pub fn set_prompt_file(&mut self, tag: Option<FileTag>) -> bool {
        let mut changed = false;
        self.each_prompt_editor_mut(|e| {
            if let Some(p) = e.prompt.as_deref_mut() {
                changed |= p.set_file(tag.clone());
            }
        });
        changed
    }

    fn each_file_editor_mut(&mut self, path: &Path, mut f: impl FnMut(&mut Editor)) {
        self.each_disk_editor_mut(|e| {
            if e.file().is_some_and(|p| rules_same(p, path)) {
                f(e);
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
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::console::ConsoleKind;

    fn explorer() -> Explorer {
        Explorer::new(true, 0.45, crate::entity::theme::by_name("Dracula"))
    }

    fn temp(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("spritzer-explorer-prompt-{}-{tag}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn solo_un_prompt_md_chiede_la_finestra() {
        let dir = temp("apri");
        let (prompt, md) = (dir.join("mio prompt.prompt.md"), dir.join("note.md"));
        std::fs::write(&prompt, "ciao").unwrap();
        std::fs::write(&md, "ciao").unwrap();
        let mut ex = explorer();
        ex.open_file(&md);
        assert!(ex.take_prompt_out().is_empty());
        ex.open_file(&prompt);
        assert_eq!(ex.take_prompt_out(), [PromptOut::OpenPromptFile(prompt.clone())]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn un_file_di_istruzioni_si_controlla_dai_menu() {
        let dir = temp("istruzioni");
        let (claude, readme) = (dir.join("CLAUDE.md"), dir.join("README.md"));
        std::fs::write(&claude, "ciao").unwrap();
        std::fs::write(&readme, "ciao").unwrap();
        let has_item = |path: &Path| {
            let row = crate::boundary::ui::explorer::ContextTarget::Row { path: path.to_path_buf(), dir: false };
            crate::boundary::ui::explorer::context_menu(&row).items.iter().any(|i| i.id == 11)
        };
        assert!(has_item(&claude) && !has_item(&readme));
        let mut ex = explorer();
        ex.open_file(&claude);
        assert!(ex.take_prompt_out().is_empty(), "aprirlo non apre Prompt Cleaner");
        assert!(ex.tab_is_instructions(0));
        let row = crate::boundary::ui::explorer::ContextTarget::Row { path: claude.clone(), dir: false };
        ex.menu_action(&row, 11, crate::entity::theme::by_name("Dracula"));
        assert_eq!(ex.take_prompt_out(), [PromptOut::OpenPromptFile(claude.clone())]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn l_editor_del_file_segue_il_salvataggio_senza_coprire_le_modifiche() {
        let dir = temp("editor");
        let p = dir.join("a.prompt.md");
        std::fs::write(&p, "uno").unwrap();
        let mut ex = explorer();
        ex.open_file(&p);
        assert_eq!(ex.prompt_file_editor(&p), Some(("uno".to_string(), false)));
        ex.prompt_file_editor_saved(&p, "due", true);
        assert_eq!(ex.prompt_file_editor(&p), Some(("due".to_string(), false)));
        ex.editor.as_mut().unwrap().buf.set_text("mio");
        ex.prompt_file_editor_saved(&p, "tre", true);
        assert_eq!(ex.prompt_file_editor(&p), Some(("mio".to_string(), true)));
        ex.prompt_file_editor_saved(&p, "tre", false);
        assert_eq!(ex.prompt_file_editor(&p), Some(("tre".to_string(), false)));
        assert_eq!(ex.prompt_file_editor(&dir.join("b.prompt.md")), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn ctrl_s_sulla_finestra_del_prompt_chiede_di_salvare_il_file() {
        let mut ex = explorer();
        ex.open_console(ConsoleKind::Prompt);
        ex.save();
        assert_eq!(ex.take_prompt_out(), [PromptOut::SaveFile]);
    }
}
