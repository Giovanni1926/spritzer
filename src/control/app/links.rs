//! Link cliccabili nel terminale: hover (sottolineato + cursore a manina) e apertura con
//! `Ctrl+click`. La rilevazione di URL e hyperlink OSC 8 vive in `VtPane::link_at`
//! (src/entity/term/pane.rs); qui si mappa la posizione del mouse sulla griglia di un pane e si
//! smista l'apertura fra browser interno e browser di sistema (src/boundary/platform/win32/browser).

use super::{App, GAP};
use crate::entity::layout::PaneId;
use crate::entity::term::pane::LinkKind;
use crate::boundary::ui::header;

/// Link sotto il puntatore, con il pane e l'intervallo di celle da sottolineare.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct LinkHover {
    pub pane: PaneId,
    pub row: u16,
    pub start: u16,
    pub end: u16,
    pub url: String,
    pub kind: LinkKind,
}

impl App {
    /// `Ctrl+click` su un percorso: lo risolve dalla cartella del pane. File: si apre nell'editor
    /// (pannello mostrato se nascosto); cartella: si espande e si seleziona nell'albero;
    /// inesistente: niente. Riga e colonna del testo non vengono usate.
    fn open_path_link(&mut self, cwd: &str, text: &str) {
        let Some(path) = resolve_pane_path(cwd, text) else { return };
        let is_dir = path.is_dir();
        if !self.explorer.visible {
            self.toggle_explorer();
        }
        if is_dir {
            self.explorer.select_path(&path);
        } else {
            self.explorer.open_file(&path);
        }
        self.relayout();
    }

    /// Pane e cella del viewport sotto il punto (DIP), se sul testo di un pane.
    pub(super) fn link_cell(&self, x: f32, y: f32) -> Option<(PaneId, (u16, u16))> {
        let area = self.pane_area();
        let shown = self.shown();
        let id = shown.pane_at(area, GAP, x, y)?;
        let (_, r) = shown.rects(area, GAP).into_iter().find(|(p, _)| *p == id)?;
        let b = header::body_rect(r);
        let (tx, ty, tw, th) = (b.x + 2.0, b.y + 1.0, (b.w - 4.0).max(0.0), (b.h - 2.0).max(0.0));
        if x < tx || x >= tx + tw || y < ty || y >= ty + th {
            return None;
        }
        let p = self.term(id)?;
        let (cols, rows) = p.vt.size();
        let (cw, ch) = (self.renderer.cell_w, self.renderer.cell_h);
        let col = ((x - tx) / cw).floor().clamp(0.0, cols.saturating_sub(1) as f32) as u16;
        let row = ((y - ty) / ch).floor().clamp(0.0, rows.saturating_sub(1) as f32) as u16;
        Some((id, (col, row)))
    }

    /// Link sotto il punto (DIP), se c'è.
    pub(super) fn link_under(&self, x: f32, y: f32) -> Option<LinkHover> {
        let (id, cell) = self.link_cell(x, y)?;
        let p = self.term(id)?;
        let hit = p.vt.link_at(cell)?;
        Some(LinkHover { pane: id, row: hit.row, start: hit.start, end: hit.end, url: hit.url, kind: hit.kind })
    }

    /// Aggiorna lo stato di hover (per la sottolineatura e il cursore a manina).
    pub(super) fn update_link_hover(&mut self, x: f32, y: f32) {
        let next = self.link_under(x, y);
        if next != self.link_hover {
            self.link_hover = next;
            self.invalidate();
        }
    }

    /// `Ctrl+click` su un link: lo apre. True se c'era un link (il click non avvia selezione).
    pub(super) fn open_link(&mut self, x: f32, y: f32) -> bool {
        let Some(h) = self.link_under(x, y) else { return false };
        if matches!(h.kind, LinkKind::Path { .. }) {
            self.set_focus(h.pane);
            let cwd = self.panes.get(&h.pane).map(|p| p.cwd.clone()).unwrap_or_default();
            self.open_path_link(&cwd, &h.url);
            return true;
        }
        let url = h.url.clone();
        let cwd = self.panes.get(&h.pane).map(|p| p.cwd.clone()).unwrap_or_default();
        self.set_focus(h.pane);
        self.open_url(&url, &cwd);
        true
    }

    /// Apre una pagina nel browser interno o in quello di sistema, secondo le impostazioni.
    pub(super) fn open_url(&self, url: &str, cwd: &str) {
        match self.config.link_routing.as_str() {
            "internal" => crate::boundary::platform::browser::open(url, cwd),
            "external" => crate::boundary::platform::browser::open_external(url),
            _ => {
                if crate::boundary::platform::browser::should_open_internal(url) {
                    crate::boundary::platform::browser::open(url, cwd);
                } else {
                    crate::boundary::platform::browser::open_external(url);
                }
            }
        }
    }
}

/// Percorso esistente indicato da `text` nel terminale con cartella corrente `cwd`: assoluto
/// così com'è, relativo dalla cartella del pane (`.` e `..` risolti). `None` se non esiste.
pub(super) fn resolve_pane_path(cwd: &str, text: &str) -> Option<std::path::PathBuf> {
    use std::path::{Component, Path, PathBuf};
    let p = Path::new(text);
    let joined = if p.is_absolute() || p.has_root() && cwd.is_empty() { p.to_path_buf() } else { Path::new(cwd).join(p) };
    let mut out = PathBuf::new();
    for c in joined.components() {
        match c {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            other => out.push(other.as_os_str()),
        }
    }
    out.exists().then_some(out)
}

#[cfg(test)]
mod tests {
    use super::resolve_pane_path;

    #[test]
    fn resolves_file_dir_missing_relative_and_absolute() {
        let root = std::env::temp_dir().join(format!("spritzer-links-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("a/b")).unwrap();
        std::fs::write(root.join("a/f.txt"), "x").unwrap();
        std::fs::write(root.join("top.txt"), "x").unwrap();
        let cwd = root.join("a").to_string_lossy().into_owned();

        assert_eq!(resolve_pane_path(&cwd, "f.txt"), Some(root.join("a").join("f.txt")));
        assert_eq!(resolve_pane_path(&cwd, "./f.txt"), Some(root.join("a").join("f.txt")));
        assert!(resolve_pane_path(&cwd, "b").unwrap().is_dir());
        assert!(resolve_pane_path(&cwd, "b/").unwrap().is_dir());
        assert_eq!(resolve_pane_path(&cwd, "../top.txt"), Some(root.join("top.txt")));
        assert_eq!(resolve_pane_path(&cwd, "b/../f.txt"), Some(root.join("a").join("f.txt")));
        assert!(resolve_pane_path(&cwd, "nope.txt").is_none());
        let abs = root.join("top.txt").to_string_lossy().into_owned();
        assert_eq!(resolve_pane_path("", &abs), Some(root.join("top.txt")));
        assert_eq!(resolve_pane_path(&cwd, &abs), Some(root.join("top.txt")));
        let _ = std::fs::remove_dir_all(&root);
    }
}