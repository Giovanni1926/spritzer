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
        let p = self.panes.get(&id)?;
        let (cols, rows) = p.vt.size();
        let (cw, ch) = (self.renderer.cell_w, self.renderer.cell_h);
        let col = ((x - tx) / cw).floor().clamp(0.0, cols.saturating_sub(1) as f32) as u16;
        let row = ((y - ty) / ch).floor().clamp(0.0, rows.saturating_sub(1) as f32) as u16;
        Some((id, (col, row)))
    }

    /// Link sotto il punto (DIP), se c'è.
    pub(super) fn link_under(&self, x: f32, y: f32) -> Option<LinkHover> {
        let (id, cell) = self.link_cell(x, y)?;
        let p = self.panes.get(&id)?;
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
            // L'apertura dei percorsi e' in open_path (feature successiva).
            return true;
        }
        let url = h.url.clone();
        let cwd = self.panes.get(&h.pane).map(|p| p.cwd.clone()).unwrap_or_default();
        self.set_focus(h.pane);
        match self.config.link_routing.as_str() {
            "internal" => crate::boundary::platform::browser::open(&url, &cwd),
            "external" => crate::boundary::platform::browser::open_external(&url),
            _ => {
                if crate::boundary::platform::browser::should_open_internal(&url) {
                    crate::boundary::platform::browser::open(&url, &cwd);
                } else {
                    crate::boundary::platform::browser::open_external(&url);
                }
            }
        }
        true
    }
}
