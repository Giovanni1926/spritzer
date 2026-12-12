//! Intestazione dei pane (striscia in cima a ogni pane), rinomina in linea, voci del menu contestuale e scelta del cursore del mouse.

use crate::entity::layout::{PaneId, Rect};
use crate::boundary::platform::gfx::{Draw, hex};
use crate::entity::theme::Theme;
use crate::boundary::ui::menu::{Menu, MenuItem};

/// Altezza dell'intestazione in DIP.
pub const HEADER_H: f32 = 20.0;

/// Rettangolo dell'intestazione dentro il rettangolo del pane.
pub fn header_rect(pane: Rect) -> Rect {
    Rect::new(pane.x, pane.y, pane.w, HEADER_H.min(pane.h))
}

/// Rettangolo riservato al terminale (sotto l'intestazione).
pub fn body_rect(pane: Rect) -> Rect {
    let h = HEADER_H.min(pane.h);
    Rect::new(pane.x, pane.y + h, pane.w, pane.h - h)
}

/// Nome mostrato: nome personalizzato, poi app dell'agente, poi titolo VT, poi cartella, poi "shell".
pub fn display_name(custom: Option<&str>, app: Option<&str>, vt_title: &str, cwd: &str) -> String {
    let folder = cwd.trim_end_matches(['\\', '/']).rsplit(['\\', '/']).next().unwrap_or("");
    [custom.unwrap_or(""), app.unwrap_or(""), vt_title, folder]
        .into_iter()
        .map(str::trim)
        .find(|s| !s.is_empty())
        .unwrap_or("shell")
        .to_string()
}

/// Rinomina in corso.
pub struct Rename {
    pub id: PaneId,
    pub text: String,
    /// Tutto il nome selezionato (all'inizio della modifica): il primo carattere lo sostituisce.
    pub selected: bool,
}

pub enum RenameKey {
    Commit,
    Cancel,
    None,
}

impl Rename {
    pub fn new(id: PaneId, current: &str) -> Self {
        Self { id, text: current.to_string(), selected: !current.is_empty() }
    }

    /// Tasti di spostamento (frecce, Home, Fine): tolgono la selezione, il cursore resta in fondo.
    pub fn deselect(&mut self) {
        self.selected = false;
    }

    /// Carattere digitato (WM_CHAR). Restituisce Commit/Cancel per Invio/Esc.
    pub fn on_char(&mut self, c: char) -> RenameKey {
        match c {
            '\r' | '\n' => return RenameKey::Commit,
            '\u{1b}' => return RenameKey::Cancel,
            // Ctrl+A: seleziona tutto.
            '\u{1}' => self.selected = !self.text.is_empty(),
            '\u{8}' => {
                if std::mem::take(&mut self.selected) {
                    self.text.clear();
                } else {
                    self.text.pop();
                }
            }
            c if c.is_control() => {}
            c => {
                if std::mem::take(&mut self.selected) {
                    self.text.clear();
                }
                if self.text.chars().count() < 60 {
                    self.text.push(c);
                }
            }
        }
        RenameKey::None
    }

    /// Nome finale: `None` se vuoto (torna automatico).
    pub fn result(&self) -> Option<String> {
        let t = self.text.trim();
        (!t.is_empty()).then(|| t.to_string())
    }
}

/// Disegna l'intestazione. `editing` = testo in modifica e se è tutto selezionato.
pub fn draw(d: &mut Draw, t: &Theme, pane: Rect, name: &str, focused: bool, editing: Option<(&str, bool)>) {
    let h = header_rect(pane);
    d.fill(h.x, h.y, h.w, h.h, hex(if focused { t.surface } else { t.mantle }));
    if focused {
        d.fill(h.x, h.y + h.h - 1.0, h.w, 1.0, hex(t.accent));
    }
    let fg = hex(if focused { t.fg } else { t.muted });
    match editing {
        Some((text, selected)) => {
            d.fill(h.x + 4.0, h.y + 2.0, h.w - 8.0, h.h - 4.0, hex(t.base));
            d.outline(h.x + 4.0, h.y + 2.0, h.w - 8.0, h.h - 4.0, hex(t.accent), 1.0);
            if selected {
                // Selezione come in un campo di testo: sfondo accento, testo in contrasto.
                let w = d.r.ui_text_width(text).min(h.w - 14.0);
                d.fill(h.x + 7.0, h.y + 4.0, w + 2.0, h.h - 8.0, hex(t.accent));
                d.ui_text(text, h.x + 8.0, h.y + 2.0, h.w - 16.0, h.h - 2.0, hex(t.base));
            } else {
                d.ui_text(&format!("{text}|"), h.x + 8.0, h.y + 2.0, h.w - 16.0, h.h - 2.0, hex(t.fg));
            }
        }
        None => d.ui_text(name, h.x + 8.0, h.y + 2.0, h.w - 12.0, h.h - 2.0, fg),
    }
}

// ---------- menu contestuale ----------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuCmd {
    SplitVertical,
    SplitHorizontal,
    Zoom,
    Swap,
    Rename,
    ForwardNotes,
    BrowserErrors,
    Close,
}

const MENU: [(MenuCmd, &str, &str); 8] = [
    (MenuCmd::SplitVertical, "Split verticale", "Ctrl+B %"),
    (MenuCmd::SplitHorizontal, "Split orizzontale", "Ctrl+B \""),
    (MenuCmd::Zoom, "Zoom", "Ctrl+B z"),
    (MenuCmd::Swap, "Scambia", "Ctrl+B o"),
    (MenuCmd::Rename, "Rinomina", "Doppio click"),
    (MenuCmd::ForwardNotes, "Inoltra note all'agente", "Ctrl+B N"),
    (MenuCmd::BrowserErrors, "Errori browser", "Ctrl+B E"),
    (MenuCmd::Close, "Chiudi", "Ctrl+B x"),
];

/// Menu contestuale dell'intestazione (disegnato da `ui::menu`); l'id di ogni voce è l'indice + 1.
pub fn menu() -> Menu {
    let mut items = Vec::new();
    for (i, (_, label, shortcut)) in MENU.iter().enumerate() {
        if i == 7 {
            items.push(MenuItem::separator());
        }
        items.push(MenuItem::new(i as u32 + 1, label).shortcut(shortcut));
    }
    Menu { items }
}

/// Comando corrispondente all'id di una voce di `menu()`.
pub fn cmd_from_id(id: u32) -> Option<MenuCmd> {
    (1..=MENU.len() as u32).contains(&id).then(|| MENU[id as usize - 1].0)
}

// ---------- cursore ----------

pub use crate::control::input::CursorKind;

/// Zone note per il hit-test del cursore (coordinate DIP). Il pannello impostazioni, se aperto,
/// ha sempre la freccia.
pub struct HitCtx<'a> {
    pub settings_open: bool,
    pub tab_h: f32,
    pub status_top: f32,
    pub sidebar_w: f32,
    /// Y della prima riga della sidebar, altezza riga e numero di righe.
    pub sidebar_rows: (f32, f32, usize),
    pub tab_rects: &'a [Rect],
    pub plus: Option<Rect>,
    pub gear: Rect,
    pub panes: &'a [(PaneId, Rect)],
}

pub fn cursor_kind(c: &HitCtx, x: f32, y: f32) -> CursorKind {
    if c.settings_open || y >= c.status_top {
        return CursorKind::Arrow;
    }
    if y < c.tab_h {
        let hand = c.gear.contains(x, y) || c.plus.is_some_and(|r| r.contains(x, y)) || c.tab_rects.iter().any(|r| r.contains(x, y));
        return if hand { CursorKind::Hand } else { CursorKind::Arrow };
    }
    if x < c.sidebar_w {
        let (y0, rh, n) = c.sidebar_rows;
        let row = ((y - y0) / rh).floor();
        return if row >= 0.0 && (row as usize) < n { CursorKind::Hand } else { CursorKind::Arrow };
    }
    for (_, r) in c.panes {
        if body_rect(*r).contains(x, y) {
            return CursorKind::IBeam;
        }
    }
    CursorKind::Arrow
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn name_priority() {
        assert_eq!(display_name(Some("mio"), Some("claude"), "t", "C:\\a\\b"), "mio");
        assert_eq!(display_name(Some("  "), Some("claude"), "t", "C:\\a\\b"), "claude");
        assert_eq!(display_name(None, None, "titolo", "C:\\a\\b"), "titolo");
        assert_eq!(display_name(None, None, "", "C:\\a\\b\\"), "b");
        assert_eq!(display_name(None, None, "", ""), "shell");
    }

    #[test]
    fn menu_ids_map_to_commands() {
        let m = menu();
        assert_eq!(m.items.len(), 9); // 8 voci + separatore
        assert_eq!(cmd_from_id(1), Some(MenuCmd::SplitVertical));
        assert_eq!(cmd_from_id(6), Some(MenuCmd::ForwardNotes));
        assert_eq!(cmd_from_id(8), Some(MenuCmd::Close));
        assert_eq!(cmd_from_id(0), None);
        assert_eq!(cmd_from_id(9), None);
    }

    #[test]
    fn rename_editing() {
        let mut r = Rename::new(PaneId(1), "ab");
        r.deselect();
        r.on_char('c');
        r.on_char('\u{8}');
        r.on_char('\u{8}');
        assert_eq!(r.text, "a");
        assert!(matches!(r.on_char('\r'), RenameKey::Commit));
        assert!(matches!(r.on_char('\u{1b}'), RenameKey::Cancel));
        r.on_char('\u{8}');
        assert_eq!(r.result(), None);
    }

    #[test]
    fn rename_starts_with_everything_selected() {
        // Il primo carattere sostituisce tutto il nome.
        let mut r = Rename::new(PaneId(1), "claude-code");
        assert!(r.selected);
        r.on_char('a');
        r.on_char('p');
        r.on_char('i');
        assert_eq!(r.text, "api");
        assert!(!r.selected);
        // Ctrl+A e Backspace: svuota.
        r.on_char('\u{1}');
        r.on_char('\u{8}');
        assert_eq!(r.text, "");
        // Dopo uno spostamento si aggiunge in fondo.
        let mut r = Rename::new(PaneId(1), "shell");
        r.deselect();
        r.on_char('2');
        assert_eq!(r.text, "shell2");
    }

    #[test]
    fn cursor_zones() {
        let tabs = [Rect::new(236.0, 4.0, 50.0, 24.0)];
        let panes = [(PaneId(0), Rect::new(230.0, 28.0, 400.0, 300.0))];
        let c = HitCtx {
            settings_open: false, tab_h: 28.0, status_top: 400.0, sidebar_w: 230.0,
            sidebar_rows: (58.0, 40.0, 2), tab_rects: &tabs, plus: Some(Rect::new(290.0, 0.0, 28.0, 28.0)),
            gear: Rect::new(900.0, 0.0, 34.0, 28.0), panes: &panes,
        };
        assert_eq!(cursor_kind(&c, 240.0, 10.0), CursorKind::Hand);
        assert_eq!(cursor_kind(&c, 300.0, 10.0), CursorKind::Hand);
        assert_eq!(cursor_kind(&c, 500.0, 10.0), CursorKind::Arrow);
        assert_eq!(cursor_kind(&c, 10.0, 60.0), CursorKind::Hand);
        assert_eq!(cursor_kind(&c, 10.0, 200.0), CursorKind::Arrow);
        assert_eq!(cursor_kind(&c, 400.0, 35.0), CursorKind::Arrow); // intestazione
        assert_eq!(cursor_kind(&c, 400.0, 100.0), CursorKind::IBeam);
        assert_eq!(cursor_kind(&c, 400.0, 405.0), CursorKind::Arrow);
    }
}
