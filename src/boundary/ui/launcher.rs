//! Launcher (`Ctrl+B Spazio`): riquadro al centro della finestra con i programmi avviabili
//! (PowerShell, agenti, distribuzioni WSL) e i template dell'utente. Si scrive per filtrare,
//! frecce per scegliere, Invio avvia, Esc chiude. Disegnato come overlay come i menu
//! (src/boundary/ui/menu.rs) e con gli stessi colori del tema.

use crate::entity::layout::Rect;
use crate::boundary::system::programs::Launchable;
use crate::boundary::platform::gfx::{Draw, hex};
use crate::boundary::ui::widgets;
use crate::entity::theme::Theme;
use crate::entity::keys::{VK_DOWN, VK_END, VK_ESCAPE, VK_HOME, VK_NEXT, VK_PRIOR, VK_RETURN, VK_UP};

const W: f32 = 500.0;
const ROW_H: f32 = 32.0;
const SEARCH_H: f32 = 48.0;
const FOOTER_H: f32 = 32.0;
const MAX_ROWS: usize = 10;
/// Larghezza del pulsante ✕ a destra del campo di ricerca.
const CLOSE_W: f32 = 30.0;

/// Esito di un evento sul launcher.
#[derive(Clone, Debug, PartialEq)]
pub enum LauncherEvent {
    None,
    Close,
    Launch(Launchable),
}

pub struct Launcher {
    entries: Vec<Launchable>,
    pub query: String,
    /// Voce selezionata: indice in `visible()`.
    sel: Option<usize>,
    /// Prima riga visibile (scorrimento).
    top: usize,
}

/// `true` se ogni parola di `query` compare (senza distinguere maiuscole) in `hay`.
pub fn matches(hay: &str, query: &str) -> bool {
    let hay = hay.to_lowercase();
    query.split_whitespace().all(|w| hay.contains(&w.to_lowercase()))
}

impl Launcher {
    pub fn new(entries: Vec<Launchable>) -> Self {
        let mut l = Self { entries, query: String::new(), sel: None, top: 0 };
        l.reset_sel();
        l
    }

    /// Indici delle voci che corrispondono al filtro (cerca in etichetta, comando e nota).
    pub fn visible(&self) -> Vec<usize> {
        (0..self.entries.len())
            .filter(|&i| {
                let e = &self.entries[i];
                matches(&format!("{} {} {}", crate::boundary::system::programs::full_label(e), e.detail, e.note), &self.query)
            })
            .collect()
    }

    fn reset_sel(&mut self) {
        let vis = self.visible();
        self.sel = vis.iter().position(|&i| self.entries[i].enabled);
        self.top = 0;
    }

    pub fn selected(&self) -> Option<&Launchable> {
        let vis = self.visible();
        self.sel.and_then(|s| vis.get(s)).map(|&i| &self.entries[i])
    }

    /// Carattere digitato: filtro (Backspace cancella). Restituisce true se è cambiato qualcosa.
    pub fn char(&mut self, c: char) -> bool {
        match c {
            '\u{8}' => {
                if self.query.pop().is_none() {
                    return false;
                }
            }
            '\u{7f}' => self.query.clear(),
            c if c.is_control() => return false,
            c => self.query.push(c),
        }
        self.reset_sel();
        true
    }

    /// Tastiera (codici VK).
    pub fn key(&mut self, vk: u16) -> LauncherEvent {
        let vis = self.visible();
        let enabled: Vec<usize> = (0..vis.len()).filter(|&k| self.entries[vis[k]].enabled).collect();
        match vk {
            VK_ESCAPE => return LauncherEvent::Close,
            VK_RETURN => {
                return match self.selected() {
                    Some(e) if e.enabled => LauncherEvent::Launch(e.clone()),
                    _ => LauncherEvent::None,
                };
            }
            VK_UP | VK_DOWN | VK_HOME | VK_END | VK_PRIOR | VK_NEXT if !enabled.is_empty() => {
                let pos = self.sel.and_then(|s| enabled.iter().position(|&k| k == s));
                let n = enabled.len();
                let next = match (vk, pos) {
                    (VK_HOME, _) | (VK_DOWN, None) => 0,
                    (VK_END, _) | (VK_UP, None) => n - 1,
                    (VK_DOWN, Some(p)) => (p + 1) % n,
                    (VK_UP, Some(p)) => (p + n - 1) % n,
                    (VK_NEXT, p) => (p.unwrap_or(0) + MAX_ROWS).min(n - 1),
                    (_, p) => p.unwrap_or(0).saturating_sub(MAX_ROWS),
                };
                self.sel = Some(enabled[next]);
                self.scroll_to_sel();
            }
            _ => {}
        }
        LauncherEvent::None
    }

    fn scroll_to_sel(&mut self) {
        if let Some(s) = self.sel {
            if s < self.top {
                self.top = s;
            } else if s >= self.top + MAX_ROWS {
                self.top = s + 1 - MAX_ROWS;
            }
        }
    }

    /// Righe mostrate (almeno una: «Nessun risultato»).
    fn rows(&self) -> usize {
        self.visible().len().clamp(1, MAX_ROWS)
    }

    /// Riquadro del launcher nell'area client `bounds` (DIP).
    pub fn rect(&self, bounds: (f32, f32)) -> Rect {
        let w = W.min(bounds.0 - 40.0).max(200.0);
        let h = SEARCH_H + self.rows() as f32 * ROW_H + 8.0 + FOOTER_H;
        Rect::new((bounds.0 - w) / 2.0, (bounds.1 * 0.18).min((bounds.1 - h).max(0.0)).max(10.0), w, h)
    }

    /// Indice in `visible()` della riga sotto (x, y).
    fn row_at(&self, x: f32, y: f32, bounds: (f32, f32)) -> Option<usize> {
        let r = self.rect(bounds);
        let top = r.y + SEARCH_H;
        if !r.contains(x, y) || y < top {
            return None;
        }
        let k = ((y - top) / ROW_H) as usize;
        (k < self.rows()).then_some(self.top + k).filter(|&k| k < self.visible().len())
    }

    /// Movimento del mouse: evidenzia la riga. True se serve ridisegnare.
    pub fn mouse_move(&mut self, x: f32, y: f32, bounds: (f32, f32)) -> bool {
        let vis = self.visible();
        match self.row_at(x, y, bounds) {
            Some(k) if self.entries[vis[k]].enabled && self.sel != Some(k) => {
                self.sel = Some(k);
                true
            }
            _ => false,
        }
    }

    /// Pulsante ✕ a destra del campo di ricerca.
    fn close_rect(&self, bounds: (f32, f32)) -> Rect {
        let r = self.rect(bounds);
        Rect::new(r.x + r.w - 10.0 - CLOSE_W, r.y + 10.0, CLOSE_W, SEARCH_H - 18.0)
    }

    /// Click: su una riga avvia, sul ✕ o fuori dal riquadro chiude.
    pub fn click(&mut self, x: f32, y: f32, bounds: (f32, f32)) -> LauncherEvent {
        if !self.rect(bounds).contains(x, y) {
            return LauncherEvent::Close;
        }
        if self.close_rect(bounds).contains(x, y) {
            return LauncherEvent::Close;
        }
        let vis = self.visible();
        match self.row_at(x, y, bounds) {
            Some(k) if self.entries[vis[k]].enabled => LauncherEvent::Launch(self.entries[vis[k]].clone()),
            _ => LauncherEvent::None,
        }
    }

    /// Rotella: scorre l'elenco.
    pub fn wheel(&mut self, delta: i32) {
        let n = self.visible().len();
        let max_top = n.saturating_sub(MAX_ROWS);
        self.top = if delta > 0 { self.top.saturating_sub(1) } else { (self.top + 1).min(max_top) };
    }

    pub fn draw(&self, d: &mut Draw, t: &Theme, bounds: (f32, f32)) {
        let r = self.rect(bounds);
        // Modale: velo, raggio 8, `raised` con bordo `borderStrong`, ombra delle modali (#101).
        widgets::modal(d, t, r, bounds);

        // Campo di ricerca (sempre con la tastiera).
        let (fx, fy, fw, fh) = (r.x + 10.0, r.y + 10.0, r.w - 20.0 - CLOSE_W, SEARCH_H - 18.0);
        widgets::field_box(d, t, Rect::new(fx, fy, fw, fh), widgets::FieldLook { focused: true, ..Default::default() });
        let tx = fx + 10.0;
        if self.query.is_empty() {
            d.ui_text("Avvia programma o template…", tx, fy + 6.0, fw - 20.0, fh, hex(crate::entity::style::secondary(t)));
            if crate::boundary::ui::blink::show(true) { d.fill(tx, fy + 7.0, 1.0, 16.0, hex(t.fg)); }
        } else {
            d.ui_text(&self.query, tx, fy + 6.0, fw - 20.0, fh, hex(t.fg));
            let cw = d.r.ui_text_width(&self.query).min(fw - 22.0);
            if crate::boundary::ui::blink::show(true) { d.fill(tx + cw + 1.0, fy + 7.0, 1.0, 16.0, hex(t.fg)); }
        }

        let cr = self.close_rect(bounds);
        super::widgets::close_button(d, t, cr, false);

        // Righe.
        let vis = self.visible();
        let top = r.y + SEARCH_H;
        if vis.is_empty() {
            d.ui_text("Nessun risultato", r.x + 20.0, top + 7.0, r.w - 40.0, ROW_H, hex(crate::entity::style::secondary(t)));
        }
        for (row, k) in (self.top..vis.len()).take(MAX_ROWS).enumerate() {
            let e = &self.entries[vis[k]];
            let y = top + row as f32 * ROW_H;
            if self.sel == Some(k) && e.enabled {
                widgets::list_row(d, t, Rect::new(r.x + 6.0, y, r.w - 12.0, ROW_H), true, true, false);
            }
            let alpha = if e.enabled { 1.0 } else { 0.45 };
            let s = 16.0 * d.r.icon_scale();
            e.icon.draw(d, t, r.x + 18.0 + (16.0 - s) / 2.0, y + (ROW_H - s) / 2.0, s, alpha);
            let (fg, muted) = super::item_colors(t, e.enabled);
            let label = crate::boundary::system::programs::full_label(e);
            let lx = r.x + 44.0;
            let note_w = if e.note.is_empty() { 0.0 } else { d.r.ui_text_width(&e.note) + 16.0 };
            let avail = r.w - 44.0 - 14.0 - note_w;
            let lw = d.r.ui_text_width(&label).min(avail);
            d.ui_text(&label, lx, y + 7.0, avail, ROW_H, fg);
            if !e.detail.is_empty() && avail - lw > 30.0 {
                d.ui_text(&e.detail, lx + lw + 10.0, y + 7.0, avail - lw - 10.0, ROW_H, muted);
            }
            if !e.note.is_empty() {
                d.ui_text(&e.note, r.x + r.w - note_w, y + 7.0, note_w, ROW_H, muted);
            }
        }
        if vis.len() > MAX_ROWS {
            // Indicatore di scorrimento.
            let track = MAX_ROWS as f32 * ROW_H;
            let th = (track * MAX_ROWS as f32 / vis.len() as f32).max(12.0);
            let ty = top + (track - th) * self.top as f32 / (vis.len() - MAX_ROWS) as f32;
            crate::boundary::ui::widgets::thin_thumb(d, t, r.x + r.w, ty, th);
        }

        // Piè di pagina.
        let fy = r.y + r.h - FOOTER_H;
        widgets::rule(d, t, r.x + 10.0, fy, r.w - 20.0, 1.0);
        d.ui_text(
            "↑↓ scegli · Invio avvia · Esc chiudi · template in config.toml ([[templates]])",
            r.x + 14.0,
            fy + 7.0,
            r.w - 28.0,
            18.0,
            hex(crate::entity::style::secondary(t)),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::boundary::system::programs::{Group, Launchable};
    use crate::boundary::ui::icons::Icon;
    use crate::control::workspace::Program;

    fn entry(label: &str, enabled: bool, group: Group) -> Launchable {
        Launchable {
            program: Program::Shell,
            label: label.into(),
            detail: String::new(),
            icon: Icon::PowerShell,
            enabled,
            note: if enabled { String::new() } else { "non installato".into() },
            cwd: None,
            group,
        }
    }

    fn sample() -> Launcher {
        Launcher::new(vec![
            entry("PowerShell", true, Group::Base),
            entry("Claude Code", false, Group::Base),
            entry("Codex", true, Group::Base),
            entry("Ubuntu", true, Group::Wsl),
        ])
    }

    #[test]
    fn filter_matching() {
        assert!(matches("Claude Code", "cla"));
        assert!(matches("Claude Code", "code CLAUDE"));
        assert!(!matches("Claude Code", "codex"));
        assert!(matches("qualsiasi", ""));
        let mut l = sample();
        assert_eq!(l.visible().len(), 4);
        "wsl".chars().for_each(|c| {
            l.char(c);
        });
        assert_eq!(l.visible(), vec![3]);
        assert_eq!(l.selected().map(|e| e.label.as_str()), Some("Ubuntu"));
        l.char('\u{8}');
        assert_eq!(l.query, "ws");
        // «non installato» è cercabile.
        l.char('\u{7f}');
        "installato".chars().for_each(|c| {
            l.char(c);
        });
        assert_eq!(l.visible(), vec![1]);
        assert_eq!(l.selected().map(|e| e.label.as_str()), None, "voce disattivata: nessuna selezione");
        assert_eq!(l.key(VK_RETURN), LauncherEvent::None);
    }

    #[test]
    fn keyboard_skips_disabled_and_launches() {
        let mut l = sample();
        assert_eq!(l.selected().map(|e| e.label.as_str()), Some("PowerShell"));
        l.key(VK_DOWN);
        assert_eq!(l.selected().map(|e| e.label.as_str()), Some("Codex"));
        l.key(VK_DOWN);
        l.key(VK_DOWN);
        assert_eq!(l.selected().map(|e| e.label.as_str()), Some("PowerShell"), "giro dal fondo");
        l.key(VK_UP);
        assert_eq!(l.selected().map(|e| e.label.as_str()), Some("Ubuntu"));
        match l.key(VK_RETURN) {
            LauncherEvent::Launch(e) => assert_eq!(e.label, "Ubuntu"),
            other => panic!("{other:?}"),
        }
        assert_eq!(l.key(VK_ESCAPE), LauncherEvent::Close);
    }

    #[test]
    fn mouse_rows_and_outside_click() {
        let b = (1000.0, 800.0);
        let mut l = sample();
        let r = l.rect(b);
        assert_eq!(l.click(5.0, 5.0, b), LauncherEvent::Close);
        let row = |k: f32| r.y + SEARCH_H + k * ROW_H + 5.0;
        assert_eq!(l.click(r.x + 50.0, row(1.0), b), LauncherEvent::None, "voce disattivata");
        assert!(matches!(l.click(r.x + 50.0, row(2.0), b), LauncherEvent::Launch(e) if e.label == "Codex"));
        assert!(l.mouse_move(r.x + 50.0, row(3.0), b));
        assert_eq!(l.selected().map(|e| e.label.as_str()), Some("Ubuntu"));
        assert!(!l.mouse_move(r.x + 50.0, row(1.0), b));
        assert_eq!(l.click(r.x + 50.0, r.y + 15.0, b), LauncherEvent::None, "campo di ricerca");
        assert_eq!(l.click(r.x + r.w - 25.0, r.y + 20.0, b), LauncherEvent::Close, "pulsante ✕");
    }

    #[test]
    fn scrolling_keeps_selection_visible() {
        let entries = (0..25).map(|i| entry(&format!("T{i}"), true, Group::Template)).collect();
        let mut l = Launcher::new(entries);
        l.key(VK_END);
        assert_eq!(l.sel, Some(24));
        assert_eq!(l.top, 25 - MAX_ROWS);
        l.key(VK_HOME);
        assert_eq!(l.top, 0);
        l.key(VK_NEXT);
        assert_eq!(l.sel, Some(MAX_ROWS));
        assert_eq!(l.top, 1);
        l.wheel(-120);
        assert_eq!(l.top, 2);
        l.wheel(120);
        assert_eq!(l.top, 1);
    }
}
