//! Documenti con modifiche non salvate, per l'avviso di Prompt Cleaner sui file citati (#153):
//! elenco in ogni collocazione (colonne, tab, finestre staccate) e salvataggio di un file senza
//! coprire ciò che è cambiato sul disco. L'orchestrazione è in
//! `src/control/app/prompt_unsaved_glue.rs`.

use super::{Explorer, rules_same};
use crate::entity::i18n::fill;
use std::path::{Path, PathBuf};

fn name(path: &Path) -> String {
    path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

impl Explorer {
    /// File sul disco aperti con modifiche non salvate, senza doppioni (le console no).
    pub fn modified_files(&mut self) -> Vec<PathBuf> {
        let mut out: Vec<PathBuf> = Vec::new();
        self.each_disk_editor_mut(|e| {
            if e.modified()
                && let Some(p) = e.file()
                && !out.iter().any(|o| rules_same(o, p))
            {
                out.push(p.to_path_buf());
            }
        });
        out
    }

    /// Perché il file `path` non si può salvare senza perdere qualcosa: cambiato (o sparito) sul
    /// disco dall'ultima lettura, o modificato in due editor. `None` = si può salvare.
    pub fn save_blocker(&mut self, path: &Path) -> Option<String> {
        let (mut modified, mut changed) = (0, false);
        self.each_disk_editor_mut(|e| {
            if e.modified() && e.file().is_some_and(|p| rules_same(p, path)) {
                modified += 1;
                changed |= e.changed_on_disk();
            }
        });
        if changed {
            Some(fill(
                "«{}» è cambiato sul disco: non salvato e non inviato. Con Ctrl+S nell'editor lo sovrascrivi, poi invia.",
                &[&name(path)],
            ))
        } else if modified > 1 {
            Some(fill("«{}» è aperto in due editor con modifiche diverse: salvalo dall'editor, poi invia.", &[&name(path)]))
        } else {
            None
        }
    }

    /// Salva le modifiche del file `path` (come `Ctrl+S`); l'errore è il motivo da mostrare.
    /// Senza editor modificati non fa nulla.
    pub fn save_file_doc(&mut self, path: &Path) -> Result<(), String> {
        let mut result = Ok(());
        self.each_disk_editor_mut(|e| {
            if result.is_ok() && e.modified() && e.file().is_some_and(|p| rules_same(p, path)) {
                result = e.save().map_err(|err| {
                    // Errore vuoto: il motivo è nella barra dell'editor (carattere non codificabile).
                    let why = if err.is_empty() { e.note.as_ref().map(|n| n.0.clone()).unwrap_or_default() } else { err };
                    fill("«{}» non salvato e non inviato: {}", &[&name(path), &why.replace('\n', " ")])
                });
            }
        });
        // Il segno di modifica nel titolo delle finestre staccate.
        self.prune_floating();
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn explorer() -> Explorer {
        Explorer::new(true, 0.45, crate::entity::theme::by_name("Dracula"))
    }

    fn temp(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("spritzer-explorer-unsaved-{}-{tag}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn open_modified(ex: &mut Explorer, path: &Path, text: &str) {
        ex.open_file(path);
        ex.editor.as_mut().unwrap().buf.set_text(text);
    }

    #[test]
    fn elenca_e_salva_solo_il_file_chiesto() {
        let dir = temp("salva");
        let (a, b) = (dir.join("a.rs"), dir.join("b.rs"));
        std::fs::write(&a, "uno").unwrap();
        std::fs::write(&b, "due").unwrap();
        let mut ex = explorer();
        open_modified(&mut ex, &a, "UNO");
        open_modified(&mut ex, &b, "DUE");
        assert_eq!(ex.modified_files().len(), 2);
        assert_eq!(ex.save_blocker(&a), None);
        ex.save_file_doc(&a).unwrap();
        assert_eq!(std::fs::read_to_string(&a).unwrap(), "UNO");
        assert_eq!(std::fs::read_to_string(&b).unwrap(), "due");
        assert_eq!(ex.modified_files(), [b]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn un_file_cambiato_o_sparito_sul_disco_blocca_il_salvataggio() {
        let dir = temp("conflitto");
        let a = dir.join("a.rs");
        std::fs::write(&a, "uno").unwrap();
        let mut ex = explorer();
        open_modified(&mut ex, &a, "mio");
        // Riscritto uguale: nessun conflitto.
        std::fs::write(&a, "uno").unwrap();
        assert_eq!(ex.save_blocker(&a), None);
        std::fs::write(&a, "di un altro").unwrap();
        assert!(ex.save_blocker(&a).is_some_and(|m| m.contains("a.rs")));
        std::fs::remove_file(&a).unwrap();
        assert!(ex.save_blocker(&a).is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn dopo_un_salvataggio_il_disco_di_riferimento_si_aggiorna() {
        let dir = temp("riferimento");
        let a = dir.join("a.rs");
        std::fs::write(&a, "uno").unwrap();
        let mut ex = explorer();
        open_modified(&mut ex, &a, "due");
        ex.save_file_doc(&a).unwrap();
        ex.editor.as_mut().unwrap().buf.set_text("tre");
        assert_eq!(ex.save_blocker(&a), None);
        assert_eq!(ex.modified_files(), [a]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn il_salvataggio_non_riuscito_dice_il_motivo() {
        let dir = temp("errore");
        let a = dir.join("a.rs");
        std::fs::write(&a, "uno").unwrap();
        let mut ex = explorer();
        open_modified(&mut ex, &a, "due");
        // Al posto del file temporaneo della scrittura atomica c'è una cartella.
        std::fs::create_dir(dir.join(".a.rs.spritzer-tmp")).unwrap();
        assert!(ex.save_file_doc(&a).is_err_and(|m| m.contains("a.rs")));
        assert_eq!(ex.modified_files(), [a]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
