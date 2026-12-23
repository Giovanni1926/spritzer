//! Finestra del prompt: libreria di prompt riutilizzabili (#178). Il modello sta in
//! `entity::prompt::snippets`, il file per workspace in `boundary::system::snippets` e il pannello
//! in `boundary/ui/explorer/prompt_library.rs`. A ogni operazione la libreria si rilegge dal
//! disco. Un file illeggibile non si sovrascrive, e i segreti noti si salvano con il loro nome al
//! posto del valore.

use super::App;
use crate::boundary::system::snippets as store;
use crate::boundary::ui::explorer::LibraryOp;
use crate::entity::i18n::{fill, tr};
use crate::entity::prompt::secret::KnownSecrets;
use crate::entity::prompt::snippets::{self, NameError, SnippetError, SnippetLibrary, TEXT_MAX};
use std::collections::BTreeMap;
use std::path::Path;

#[derive(Default)]
pub(super) struct PromptLibraryState {
    /// Cartella del workspace di cui il pannello mostra la libreria.
    root: String,
}

/// Modifica da scrivere su disco.
enum Change<'a> {
    Create { name: &'a str, text: &'a str },
    Edit { old: &'a str, name: &'a str, text: &'a str },
    Delete { name: &'a str },
}

/// Libreria scritta e nomi dei segreti oscurati nel farlo.
#[derive(Debug)]
struct Written {
    lib: SnippetLibrary,
    masked: Vec<String>,
}

fn error_message(e: &SnippetError) -> String {
    match e {
        SnippetError::Name(NameError::Empty) => tr("nome vuoto: scrivi un nome").to_string(),
        SnippetError::Name(NameError::Exists) => tr("esiste già un prompt con questo nome").to_string(),
        SnippetError::EmptyText => tr("il testo è vuoto").to_string(),
        SnippetError::TextTooLong => fill("il testo supera {} caratteri", &[&TEXT_MAX.to_string()]),
        SnippetError::Placeholder(_) => tr("segnaposto non valido: servono {{nome}} con lettere, cifre, _ - .").to_string(),
    }
}

fn read(path: &Path) -> Result<SnippetLibrary, String> {
    store::read_from(path).map_err(|e| fill("libreria illeggibile, non la modifico: {}", &[&e.to_string()]))
}

/// Oscura i segreti noti in tutta la libreria (anche nelle voci salvate prima di conoscerli).
fn mask(lib: &mut SnippetLibrary, secrets: &KnownSecrets) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for s in &mut lib.snippets {
        for field in [&mut s.name, &mut s.text] {
            let masked = secrets.obscure(field);
            *field = masked.text;
            for n in masked.names {
                if !names.contains(&n) {
                    names.push(n);
                }
            }
        }
    }
    names
}

fn apply(path: &Path, change: Change, secrets: &KnownSecrets) -> Result<Written, String> {
    let mut lib = read(path)?;
    let done = match change {
        Change::Create { name, text } => lib.create(name, text).map(|_| true),
        Change::Edit { old, name, text } => lib.edit(old, name, text),
        Change::Delete { name } => Ok(lib.remove(name)),
    }
    .map_err(|e| error_message(&e))?;
    if !done {
        return Err(tr("il prompt non c'è più nella libreria").to_string());
    }
    let masked = mask(&mut lib, secrets);
    store::save_to(path, &lib).map_err(|e| fill("libreria non salvata: {}", &[&e.to_string()]))?;
    Ok(Written { lib, masked })
}

impl App {
    fn prompt_library_root(&self) -> String {
        self.tabs.get(self.active).map(|t| t.cwd.clone()).unwrap_or_default()
    }

    /// Cambiando workspace con il pannello aperto si passa alla sua libreria.
    pub(super) fn prompt_library_sync(&mut self) {
        if self.explorer.prompt_library_open() && self.prompt.library.root != self.prompt_library_root() {
            self.prompt_library_reload();
            self.invalidate();
            self.dock_invalidate();
        }
    }

    fn prompt_library_reload(&mut self) {
        self.prompt.library.root = self.prompt_library_root();
        let (lib, error) = match store::path(&self.prompt.library.root).map(|p| read(&p)) {
            Some(Ok(lib)) => (lib, None),
            Some(Err(e)) => (SnippetLibrary::new(), Some(e)),
            None => (SnippetLibrary::new(), None),
        };
        self.explorer.set_prompt_library(&lib, error, true);
    }

    /// Operazione chiesta dal pannello.
    pub(super) fn prompt_library(&mut self, op: LibraryOp) {
        if op == LibraryOp::Open {
            self.prompt_compare_cancel();
            self.prompt_library_reload();
        } else if self.prompt.library.root != self.prompt_library_root() {
            // Il nome scelto è di un'altra libreria: non si tocca niente.
            self.prompt_library_reload();
            self.status_msg = tr("workspace cambiato: la libreria è stata ricaricata").to_string();
        } else if let Err(message) = self.prompt_library_run(op) {
            self.explorer.prompt_library_error(&message);
        }
        self.invalidate();
        self.dock_invalidate();
    }

    fn prompt_library_run(&mut self, op: LibraryOp) -> Result<(), String> {
        let Some(path) = store::path(&self.prompt.library.root) else {
            return Err(fill("libreria non salvata: {}", &["LOCALAPPDATA"]));
        };
        let Some(snap) = self.explorer.prompt_snapshot() else { return Ok(()) };
        match op {
            LibraryOp::Open => {}
            LibraryOp::SaveNew(name) => {
                let change = Change::Create { name: &name, text: snap.text.trim_end() };
                self.prompt_library_write(&path, change)?;
            }
            LibraryOp::Update { old, name, text } => {
                self.prompt_library_write(&path, Change::Edit { old: &old, name: &name, text: &text })?;
            }
            LibraryOp::Delete(name) => self.prompt_library_write(&path, Change::Delete { name: &name })?,
            LibraryOp::Insert(name) => {
                let text = prompt_library_text(&path, &name)?;
                let fields = snippets::fields(&text).map_err(|e| error_message(&e.into()))?;
                if fields.is_empty() {
                    self.prompt_library_insert(snap.console, &text, &BTreeMap::new())?;
                } else {
                    self.explorer.prompt_library_fill(&name, &fields);
                }
            }
            LibraryOp::Fill { name, values } => {
                let text = prompt_library_text(&path, &name)?;
                self.prompt_library_insert(snap.console, &text, &values)?;
            }
        }
        Ok(())
    }

    fn prompt_library_write(&mut self, path: &Path, change: Change) -> Result<(), String> {
        let written = apply(path, change, &self.prompt_known_secrets())?;
        let notice = (!written.masked.is_empty())
            .then(|| fill("segreti noti salvati con il loro nome: {}", &[&written.masked.join(", ")]));
        if let Some(n) = &notice {
            self.status_msg = n.clone();
        }
        self.explorer.prompt_library_done(&written.lib, notice);
        Ok(())
    }

    fn prompt_library_insert(
        &mut self,
        console: crate::entity::console::Console,
        text: &str,
        values: &BTreeMap<String, String>,
    ) -> Result<(), String> {
        let text = snippets::compose(text, values).map_err(|e| error_message(&e.into()))?;
        if self.explorer.insert_prompt_snippet(console, &text) {
            self.prompt_analyze_now();
        }
        Ok(())
    }
}

/// Testo dello snippet `name` del file `path`.
fn prompt_library_text(path: &Path, name: &str) -> Result<String, String> {
    read(path)?.get(name).map(|s| s.text.clone()).ok_or_else(|| tr("il prompt non c'è più nella libreria").to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn temp(name: &str) -> (PathBuf, PathBuf) {
        let dir = std::env::temp_dir().join(format!("spritzer-library-glue-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let file = dir.join("lib.json");
        (dir, file)
    }

    #[test]
    fn create_edit_delete_reach_the_disk() {
        let (dir, p) = temp("crud");
        let none = KnownSecrets::new();
        apply(&p, Change::Create { name: "Bug", text: "Correggi {{bug}}" }, &none).unwrap();
        assert!(apply(&p, Change::Create { name: "bug", text: "altro" }, &none).is_err(), "nome duplicato");
        apply(&p, Change::Edit { old: "Bug", name: "Errore", text: "x" }, &none).unwrap();
        assert_eq!(prompt_library_text(&p, "errore").unwrap(), "x");
        let w = apply(&p, Change::Delete { name: "Errore" }, &none).unwrap();
        assert!(w.lib.is_empty() && read(&p).unwrap().is_empty());
        assert!(apply(&p, Change::Delete { name: "Errore" }, &none).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn known_secrets_never_reach_the_disk() {
        let (dir, p) = temp("secrets");
        apply(&p, Change::Create { name: "vecchio", text: "pwd estate2024" }, &KnownSecrets::new()).unwrap();
        let mut secrets = KnownSecrets::new();
        secrets.push("DB_PASSWORD", "estate2024");
        let w = apply(&p, Change::Create { name: "nuovo estate2024", text: "usa estate2024" }, &secrets).unwrap();
        assert_eq!(w.masked, ["DB_PASSWORD"]);
        let disk = std::fs::read_to_string(&p).unwrap();
        assert!(!disk.contains("estate2024") && disk.contains("‹DB_PASSWORD›"), "{disk}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn unreadable_library_is_left_alone() {
        let (dir, p) = temp("corrupt");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(&p, "{ rotto").unwrap();
        assert!(apply(&p, Change::Create { name: "a", text: "b" }, &KnownSecrets::new()).is_err());
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "{ rotto");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
