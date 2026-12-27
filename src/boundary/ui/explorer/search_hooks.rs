//! Agganci dell'explorer per la ricerca nel workspace (docs/studi/PIANO-RICERCA-E-INDICE.md): aprire un
//! risultato alla riga e colonna giuste (Cerca file, Cerca nei file, `Ctrl+Click` sui simboli) e
//! raccogliere i documenti non salvati da cercare in memoria al posto del disco (§4-bis).

use super::{Doc, Explorer};
use crate::entity::index::UnsavedDoc;
use crate::entity::workdoc::path_within;
use std::path::Path;

/// Stesso percorso, senza distinguere maiuscole (Windows).
fn same_path(a: &Path, b: &Path) -> bool {
    a.as_os_str().to_string_lossy().eq_ignore_ascii_case(&b.as_os_str().to_string_lossy())
}

impl Explorer {
    /// Apre `path` o ne attiva la tab; per il percorso virtuale di una console messa via (cambio
    /// di workspace) la riprende in una tab, come il menu «Strumenti», invece di cercarla sul disco.
    pub fn open_doc(&mut self, path: &Path) {
        if let Some(i) = self.consoles.iter().position(|e| same_path(&e.path, path)) {
            let e = self.consoles.remove(i);
            self.push_tab(Doc::Editor(Box::new(e)));
            self.focus = true;
            return;
        }
        self.open(path);
    }

    /// Apre `path` (o ne attiva la tab, anche di una console) e seleziona i byte `start..end` della
    /// riga `line` (0-based), portandoli in vista. La tastiera va all'editor; il pannello va reso
    /// visibile da chi chiama.
    pub fn open_at(&mut self, path: &Path, line: usize, start: usize, end: usize) {
        self.open_block(path, line, start, line, end.max(start));
    }

    /// Come [`Explorer::open_at`] per un blocco su più righe: da `start` della riga `line` a
    /// `end` della riga `end_line` (ricerca di uno snippet).
    pub fn open_block(&mut self, path: &Path, line: usize, start: usize, end_line: usize, end: usize) {
        self.open_doc(path);
        if let Some(e) = self.editor.as_mut().filter(|e| same_path(&e.path, path)) {
            e.reveal_block(line, start, end_line, end);
            self.focus = true;
        }
    }

    /// Vista diff di `path` in una tab sua (o la tab che c'è già), con la tastiera.
    pub fn show_diff(&mut self, path: &Path) {
        self.open_diff(path);
        self.focus = true;
    }

    /// Documenti non salvati dentro la cartella `root` del workspace: file modificati (a vista o
    /// in altre tab) e console momentanee (in tab o messe via). Il testo è l'istantanea del buffer
    /// (`Buffer::snapshot`: non si ricopia se non è cambiato).
    pub fn unsaved_docs(&mut self, root: &Path) -> Vec<UnsavedDoc> {
        let mut out = Vec::new();
        let mut take = |e: &mut super::editor::Editor| {
            let console = e.console.as_ref().map(|c| c.title());
            if (console.is_none() && !e.modified()) || !path_within(root, &e.path) {
                return;
            }
            let (_, text) = e.buf.snapshot();
            out.push(UnsavedDoc { path: e.path.clone(), title: console.unwrap_or_default(), lang: e.lang, text });
        };
        if let Some(e) = self.editor.as_mut() {
            take(e);
        }
        for p in self.parked.iter_mut() {
            if let Doc::Editor(e) = &mut p.doc {
                take(e);
            }
        }
        for e in self.consoles.iter_mut() {
            take(e);
        }
        out
    }
}

impl Explorer {
    /// Testo selezionato nell'editor che ha la tastiera, se sta su una riga sola e non è vuoto:
    /// query iniziale di Cerca nei file.
    pub fn selected_line(&self) -> Option<String> {
        let e = self.editor.as_ref().filter(|_| self.focus_editor())?;
        let (a, b) = e.buf.sel();
        if a.line != b.line || a == b {
            return None;
        }
        Some(e.buf.selected_text()).filter(|s| !s.trim().is_empty())
    }
}
