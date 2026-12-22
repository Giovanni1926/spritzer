//! Avviso sui file citati dal prompt che nell'editor hanno modifiche non salvate.
//!
//! L'agente legge i file dal disco: se il prompt cita un file aperto nell'editor con modifiche non
//! salvate, l'agente lavorerebbe sulla versione vecchia senza saperlo. Qui solo la logica pura del
//! confronto fra i documenti modificati dell'editor e i file risolti dal prompt, con la nota e
//! l'azione «Salva e invia». I file non citati non producono note.
//!
//! I percorsi citati possono essere relativi alla cartella del workspace (come nell'indice) o
//! assoluti; il confronto ignora maiuscole, tipo di separatore, prefisso `\\?\` e segmenti `.`/`..`.

use crate::entity::i18n::{self, Lang};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// Etichetta del pulsante che salva i documenti citati e poi invia il prompt (chiave i18n).
pub const SAVE_AND_SEND: &str = "Salva e invia";

/// Nota pronta da mostrare nella finestra del prompt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnsavedNote {
    /// Documenti da salvare, nell'ordine in cui il prompt li cita (percorsi dell'editor).
    pub files: Vec<PathBuf>,
    /// Testo della nota, già tradotto nella lingua dell'interfaccia.
    pub message: String,
    /// Etichetta dell'azione «Salva e invia», già tradotta.
    pub action: &'static str,
}

/// Toglie il prefisso verbatim `\\?\` di Windows, se c'è.
fn strip_verbatim(path: &Path) -> PathBuf {
    let s = path.to_string_lossy();
    let s = s.strip_prefix(r"\\?\").unwrap_or(&s);
    PathBuf::from(s)
}

/// Componenti del percorso con `/` come separatore, senza vuoti, `.` e `..` risolti lessicalmente.
fn components(path: &Path) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for part in path.to_string_lossy().replace('\\', "/").split('/') {
        match part {
            "" | "." => {}
            ".." => {
                let at_root = out.is_empty() || (out.len() == 1 && out[0].ends_with(':'));
                if !at_root {
                    out.pop();
                }
            }
            _ => out.push(part.to_string()),
        }
    }
    out
}

/// Percorso completo del documento: i percorsi relativi si risolvono sulla radice del workspace.
fn full(root: &Path, path: &Path) -> Vec<String> {
    let path = strip_verbatim(path);
    let joined = if path.is_absolute() {
        path
    } else {
        strip_verbatim(root).join(path)
    };
    components(&joined)
}

/// Chiave di confronto: componenti unite con `/`, minuscole (i percorsi di Windows non
/// distinguono le maiuscole).
fn key(root: &Path, path: &Path) -> String {
    full(root, path).join("/").to_lowercase()
}

fn same_component(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

/// Percorso da mostrare nella nota: relativo alla radice del workspace se sta dentro, altrimenti
/// completo; sempre con `/` come separatore.
fn label(root: &Path, path: &Path) -> String {
    let full = full(root, path);
    let root_parts = components(&strip_verbatim(root));
    let inside =
        root_parts.len() < full.len() && root_parts.iter().zip(&full).all(|(a, b)| same_component(a, b));
    let parts = if inside { &full[root_parts.len()..] } else { &full[..] };
    parts.join("/")
}

/// Coppie `(documento dell'editor da salvare, nome da mostrare)` dei file citati che hanno
/// modifiche non salvate, nell'ordine dei file citati e senza doppioni.
fn matched(root: &Path, modified_docs: &[PathBuf], cited_files: &[PathBuf]) -> Vec<(PathBuf, String)> {
    let modified: Vec<(String, &PathBuf)> =
        modified_docs.iter().map(|p| (key(root, p), p)).collect();
    let mut seen_key = HashSet::new();
    let mut out = Vec::new();
    for cited in cited_files {
        let k = key(root, cited);
        if !seen_key.insert(k.clone()) {
            continue;
        }
        let Some((_, doc)) = modified.iter().find(|(mk, _)| *mk == k) else {
            continue;
        };
        out.push(((*doc).clone(), label(root, cited)));
    }
    out
}

/// Documenti dell'editor con modifiche non salvate che il prompt cita, nell'ordine dei file
/// citati e senza doppioni. I percorsi restituiti sono quelli passati in `modified_docs`.
pub fn cited_modified(root: &Path, modified_docs: &[PathBuf], cited_files: &[PathBuf]) -> Vec<PathBuf> {
    matched(root, modified_docs, cited_files).into_iter().map(|(p, _)| p).collect()
}

fn note_with(
    lang: Lang,
    root: &Path,
    modified_docs: &[PathBuf],
    cited_files: &[PathBuf],
) -> Option<UnsavedNote> {
    let matched = matched(root, modified_docs, cited_files);
    if matched.is_empty() {
        return None;
    }
    let files: Vec<PathBuf> = matched.iter().map(|(p, _)| p.clone()).collect();
    let labels: Vec<&str> = matched.iter().map(|(_, l)| l.as_str()).collect();
    let joined = labels.join(", ");
    let template = if files.len() == 1 {
        "{} ha modifiche non salvate: l'agente leggerà la versione su disco."
    } else {
        "{} hanno modifiche non salvate: l'agente leggerà la versione su disco."
    };
    Some(UnsavedNote {
        files,
        message: i18n::fill_lang(lang, template, &[&joined]),
        action: i18n::t(lang, SAVE_AND_SEND),
    })
}

/// Se il prompt cita almeno un documento dell'editor con modifiche non salvate, restituisce la
/// nota con i file da salvare e l'azione «Salva e invia»; altrimenti `None`.
pub fn unsaved_note(
    root: &Path,
    modified_docs: &[PathBuf],
    cited_files: &[PathBuf],
) -> Option<UnsavedNote> {
    note_with(i18n::lang(), root, modified_docs, cited_files)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(s: &str) -> PathBuf {
        PathBuf::from(s)
    }

    const ROOT: &str = r"C:\work";

    #[test]
    fn file_citato_modificato_produce_nota_e_azione() {
        let modified = vec![p(r"C:\work\src\entity\sql.rs")];
        let cited = vec![p("src/entity/sql.rs")];
        let note = note_with(Lang::It, Path::new(ROOT), &modified, &cited).unwrap();
        assert_eq!(note.files, modified);
        assert_eq!(
            note.message,
            "src/entity/sql.rs ha modifiche non salvate: l'agente leggerà la versione su disco."
        );
        assert_eq!(note.action, "Salva e invia");
    }

    #[test]
    fn nota_in_inglese() {
        let modified = vec![p(r"C:\work\src\entity\sql.rs")];
        let cited = vec![p("src/entity/sql.rs")];
        let note = note_with(Lang::En, Path::new(ROOT), &modified, &cited).unwrap();
        assert_eq!(
            note.message,
            "src/entity/sql.rs has unsaved changes: the agent will read the version on disk."
        );
        assert_eq!(note.action, "Save and send");
    }

    #[test]
    fn file_salvato_nessuna_nota() {
        let cited = vec![p("src/entity/sql.rs")];
        assert!(note_with(Lang::It, Path::new(ROOT), &[], &cited).is_none());
        let other = vec![p(r"C:\work\src\entity\layout.rs")];
        assert!(note_with(Lang::It, Path::new(ROOT), &other, &cited).is_none());
    }

    #[test]
    fn file_non_citato_nessuna_nota() {
        let modified = vec![p(r"C:\work\src\entity\sql.rs")];
        let cited = vec![p("src/entity/layout.rs")];
        assert!(note_with(Lang::It, Path::new(ROOT), &modified, &cited).is_none());
        assert!(note_with(Lang::It, Path::new(ROOT), &modified, &[]).is_none());
    }

    #[test]
    fn confronto_senza_maiuscole_e_con_barre_diverse() {
        let modified = vec![p(r"C:\Work\Src\Entity\SQL.RS")];
        let cited = vec![p("src/entity/sql.rs")];
        assert_eq!(cited_modified(Path::new(ROOT), &modified, &cited), modified);

        let cited_abs = vec![p("c:/work/SRC/entity/sql.rs")];
        assert_eq!(cited_modified(Path::new(ROOT), &modified, &cited_abs), modified);
    }

    #[test]
    fn prefisso_verbatim_e_punti_risolti() {
        let modified = vec![p(r"\\?\C:\work\src\a.rs")];
        let cited = vec![p("./src/entity/../a.rs")];
        assert_eq!(cited_modified(Path::new(ROOT), &modified, &cited), modified);
    }

    #[test]
    fn piu_file_citati_senza_doppioni_e_in_ordine_di_citazione() {
        let a = p(r"C:\work\src\a.rs");
        let b = p(r"C:\work\src\b.rs");
        let modified = vec![b.clone(), a.clone()];
        let cited = vec![p("src/a.rs"), p("src/b.rs"), p("SRC/A.RS")];
        let note = note_with(Lang::It, Path::new(ROOT), &modified, &cited).unwrap();
        assert_eq!(note.files, vec![a, b]);
        assert_eq!(
            note.message,
            "src/a.rs, src/b.rs hanno modifiche non salvate: l'agente leggerà la versione su disco."
        );
    }

    #[test]
    fn solo_i_citati_modificati_entrano_nella_nota() {
        let b = p(r"C:\work\src\b.rs");
        let modified = vec![b.clone()];
        let cited = vec![p("src/a.rs"), p("src/b.rs")];
        let note = note_with(Lang::It, Path::new(ROOT), &modified, &cited).unwrap();
        assert_eq!(note.files, vec![b]);
        assert!(note.message.starts_with("src/b.rs ha modifiche"));
    }

    #[test]
    fn percorso_fuori_dalla_cartella_mostrato_completo() {
        let outside = p(r"C:\elsewhere\notes.md");
        let modified = vec![outside.clone()];
        let cited = vec![outside.clone()];
        let note = note_with(Lang::It, Path::new(ROOT), &modified, &cited).unwrap();
        assert_eq!(
            note.message,
            "C:/elsewhere/notes.md ha modifiche non salvate: l'agente leggerà la versione su disco."
        );
    }

    #[test]
    fn punto_di_ingresso_pubblico() {
        let modified = vec![p(r"C:\work\src\entity\sql.rs")];
        let cited = vec![p("src/entity/sql.rs")];
        let note = unsaved_note(Path::new(ROOT), &modified, &cited).unwrap();
        assert_eq!(note.files, modified);
        assert!(note.action == "Salva e invia" || note.action == "Save and send");
    }
}
