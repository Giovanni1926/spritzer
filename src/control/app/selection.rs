//! Selezione col mouse, copia negli appunti (`Ctrl+Shift+C`, tasto destro sulla selezione)
//! e copy mode stile tmux (`Ctrl+B [`). Lo stato della selezione vive nel `VtPane`
//! (src/entity/term/pane.rs), la logica pura dei movimenti in src/entity/term/copy.rs.

use super::{App, GAP};
use super::copy_provenance::{self, Origin};
use crate::entity::term::pane::command_of_selection;
use super::panes::PaneState;
use crate::entity::layout::{PaneId, Rect};
use crate::boundary::platform::gfx::{Draw, hex};
use crate::entity::term::copy::Motion;
use crate::entity::theme::Theme;
use crate::boundary::ui::header;
use libghostty_vt::selection::gesture::{Autoscroll, Geometry};
use libghostty_vt::terminal::Mode;
use std::sync::OnceLock;
use std::time::{Duration, Instant};
use crate::boundary::platform::clipboard;

/// Id del timer di autoscroll durante il trascinamento oltre il bordo del pane.
pub(super) const SEL_TIMER: usize = 0x5e1;
const SEL_TIMER_MS: u32 = 40;

/// Trascinamento di selezione in corso.
pub(super) struct SelDrag {
    id: PaneId,
    /// Ultima posizione del mouse (DIP), per i passi di autoscroll.
    last: (f32, f32),
    autoscroll: bool,
    /// Alt+trascinamento = selezione a blocco (rettangolare).
    block: bool,
    /// Shift+click = estende la selezione esistente (ancora del gesto invariata).
    extend: bool,
}

/// Posizione del mouse rispetto alla griglia di un pane.
struct GridPos {
    /// Cella nel viewport (limitata alla griglia).
    cell: (u16, u16),
    /// Pixel fisici relativi all'angolo della griglia (non limitati: servono per l'autoscroll).
    px: (f64, f64),
    geom: Geometry,
}

/// Tempo monotono dall'avvio, per il conteggio dei click della gesture.
fn now() -> Duration {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed()
}

impl App {
    /// Area del testo di un pane (come la disegna `Draw::pane`).
    fn text_rect(&self, id: PaneId) -> Option<Rect> {
        let (_, r) = self.shown().rects(self.pane_area(), GAP).into_iter().find(|(p, _)| *p == id)?;
        let b = header::body_rect(r);
        Some(Rect::new(b.x + 2.0, b.y + 1.0, (b.w - 4.0).max(0.0), (b.h - 2.0).max(0.0)))
    }

    fn grid_pos(&self, id: PaneId, x: f32, y: f32) -> Option<GridPos> {
        let r = self.text_rect(id)?;
        let p = self.term(id)?;
        let (cols, rows) = p.vt.size();
        let (cw, ch) = (self.renderer.cell_w, self.renderer.cell_h);
        let px = self.renderer.dpi / 96.0;
        let (rx, ry) = (x - r.x, y - r.y);
        let col = (rx / cw).floor().clamp(0.0, cols.saturating_sub(1) as f32) as u16;
        let row = (ry / ch).floor().clamp(0.0, rows.saturating_sub(1) as f32) as u16;
        let cell_px = (cw * px).round().max(1.0) as u32;
        let geom = Geometry {
            columns: cols as u32,
            cell_width: cell_px,
            padding_left: 0,
            screen_height: ((ch * px).round().max(1.0) as u32) * rows as u32,
        };
        let pxx = (rx * px).clamp(0.0, (cols as u32 * cell_px).saturating_sub(1) as f32);
        Some(GridPos { cell: (col, row), px: (pxx as f64, (ry * px) as f64), geom })
    }

    /// Terminale la cui area di testo contiene il punto (niente intestazione né bordi). Una
    /// conversazione non ha griglia: il mouse lo gestisce src/control/app/chat_glue.rs.
    fn text_pane_at(&self, x: f32, y: f32) -> Option<PaneId> {
        let id = self.shown().pane_at(self.pane_area(), GAP, x, y)?;
        self.term(id)?;
        self.text_rect(id).filter(|r| r.contains(x, y)).map(|_| id)
    }

    /// Tasto sinistro (anche doppio click) sul testo di un pane: inizia la selezione.
    /// Shift estende la selezione esistente, Alt attiva la selezione a blocco. Con il mouse
    /// reporting attivo serve Shift (senza, il click resta al programma).
    pub(super) fn selection_press(&mut self, x: f32, y: f32) {
        if self.menu.is_some() || self.settings.is_some() || self.rename.is_some() {
            return;
        }
        // Campo e coda di una conversazione (src/control/app/chat_input_glue.rs).
        if let Some(drag) = self.chat_press(x, y) {
            if let Some(id) = drag {
                self.selecting = Some(SelDrag { id, last: (x, y), autoscroll: false, block: false, extend: false });
                self.win.capture_mouse();
            }
            return;
        }
        let Some(id) = self.text_pane_at(x, y) else { return };
        let Some(gp) = self.grid_pos(id, x, y) else { return };
        let (shift, alt) = (self.mods.shift, self.mods.alt);
        let Some(p) = self.panes.get_mut(&id).and_then(PaneState::term_mut) else { return };
        if !shift && p.vt.terminal().is_mouse_tracking().unwrap_or(false) {
            return;
        }
        if p.vt.in_copy_mode() {
            p.vt.exit_copy_mode();
            self.status_msg.clear();
        }
        // Shift+click: estende dall'ancora esistente (se c'è); altrimenti seleziona da zero.
        if shift && !alt && p.vt.extend_selection(gp.cell) {
            p.vt.refresh();
            self.selecting = Some(SelDrag { id, last: (x, y), autoscroll: false, block: false, extend: true });
            self.win.capture_mouse();
            self.invalidate();
            return;
        }
        let (interval, distance) = self.win.double_click();
        if alt {
            // La selezione a blocco riparte sempre da un singolo click.
            p.vt.reset_selection_gesture();
        }
        p.vt.mouse_press(gp.cell, gp.px, now(), interval, distance);
        p.vt.refresh();
        self.selecting = Some(SelDrag { id, last: (x, y), autoscroll: false, block: alt, extend: false });
        self.win.capture_mouse();
        self.invalidate();
    }

    /// WM_MOUSEMOVE durante il trascinamento.
    pub(super) fn selection_move(&mut self, x: f32, y: f32) {
        let Some(drag) = self.selecting.as_mut() else { return };
        drag.last = (x, y);
        let id = drag.id;
        let (block, extend) = (drag.block, drag.extend);
        if let Some(auto) = self.chat_drag(id, x, y) {
            self.set_autoscroll(auto);
            return;
        }
        let Some(gp) = self.grid_pos(id, x, y) else { return };
        let Some(p) = self.panes.get_mut(&id).and_then(PaneState::term_mut) else { return };
        let auto = if extend {
            p.vt.extend_selection(gp.cell);
            Autoscroll::None
        } else {
            p.vt.mouse_drag(gp.cell, gp.px, gp.geom, block)
        };
        p.vt.refresh();
        self.set_autoscroll(auto != Autoscroll::None);
        self.invalidate();
    }

    /// Timer di autoscroll: una riga per passo finché il mouse resta oltre il bordo.
    pub(super) fn selection_tick(&mut self) {
        let Some(drag) = self.selecting.as_ref() else {
            self.set_autoscroll(false);
            return;
        };
        let (id, (x, y)) = (drag.id, drag.last);
        let (block, extend) = (drag.block, drag.extend);
        if let Some(auto) = self.chat_drag(id, x, y) {
            self.set_autoscroll(auto);
            return;
        }
        let Some(gp) = self.grid_pos(id, x, y) else { return };
        let Some(p) = self.panes.get_mut(&id).and_then(PaneState::term_mut) else { return };
        let auto = if extend {
            p.vt.extend_selection(gp.cell);
            Autoscroll::None
        } else {
            p.vt.mouse_autoscroll(gp.cell, gp.px, gp.geom, block)
        };
        p.vt.refresh();
        self.set_autoscroll(auto != Autoscroll::None);
        self.invalidate();
    }

    fn set_autoscroll(&mut self, on: bool) {
        let Some(drag) = self.selecting.as_mut() else {
            self.win.kill_timer(SEL_TIMER);
            return;
        };
        if on != drag.autoscroll {
            drag.autoscroll = on;
            if on {
                self.win.set_timer(SEL_TIMER, SEL_TIMER_MS);
            } else {
                self.win.kill_timer(SEL_TIMER);
            }
        }
    }

    /// WM_LBUTTONUP: fine del trascinamento.
    pub(super) fn selection_release(&mut self, x: f32, y: f32) {
        let Some(drag) = self.selecting.take() else { return };
        self.win.kill_timer(SEL_TIMER);
        self.win.release_mouse();
        self.chat_drag_end(drag.id);
        let cell = self.grid_pos(drag.id, x, y).map(|g| g.cell);
        if let (Some(p), Some(cell)) = (self.term_mut(drag.id), cell) {
            // L'estensione con Shift non passa dal gesto: nessun release da registrare.
            if !drag.extend {
                p.vt.mouse_release(cell);
            }
        }
        self.invalidate();
    }

    /// Cattura del mouse persa (es. Alt+Tab durante il trascinamento).
    pub(super) fn selection_cancel(&mut self) {
        if let Some(drag) = self.selecting.take() {
            self.win.kill_timer(SEL_TIMER);
            self.chat_drag_end(drag.id);
        }
    }

    /// Origine di una copia dal pane `p`: nome del pane, più il comando che ha stampato `text`
    /// (dalle marcature OSC 133, o dalla riga del prompt senza codice di uscita).
    fn terminal_copy_origin(p: &PaneState, text: &str) -> Origin {
        let pane = p
            .program
            .label()
            .filter(|l| !l.is_empty())
            .map(str::to_string)
            .or_else(|| (!p.title().is_empty()).then(|| p.title().to_string()))
            .unwrap_or_else(|| "terminale".to_string());
        let commands = p.term().map(|t| t.vt.commands()).unwrap_or_default();
        let found = command_of_selection(&commands, text);
        Origin::Terminal { pane, command: found.map(|c| c.command.clone()), exit_code: found.and_then(|c| c.exit_code) }
    }

    pub(super) fn copy_selection(&mut self) -> bool {
        if let Some(copied) = self.chat_copy() {
            return copied;
        }
        let Some(text) = self.focused_term().and_then(|p| p.vt.selection_text()) else { return false };
        let origin = self.focused().map(|p| Self::terminal_copy_origin(p, &text));
        if !clipboard::set_text(&text) {
            self.status_msg = crate::entity::i18n::tr("appunti occupati da un'altra applicazione: copia non riuscita").to_string();
            self.invalidate();
        } else if let Some(origin) = origin {
            copy_provenance::record(&text, origin);
        }
        true
    }

    /// `Ctrl+Shift+A`: seleziona tutto lo schermo del pane con focus (scrollback compreso).
    pub(super) fn select_all(&mut self) {
        if !self.chat_select_all()
            && let Some(p) = self.focused_term_mut()
        {
            p.vt.select_all();
            p.vt.refresh();
        }
        self.invalidate();
    }

    /// Tasto destro sul testo di un pane: inoltra al programma se c'è mouse reporting,
    /// altrimenti copia se c'è una selezione, altrimenti incolla. Altrove (intestazione
    /// compresa) non fa niente e lascia fare al menu contestuale.
    /// Un testo lungo da incollare in un pane agente passa comunque dalla proposta di Prompt
    /// Cleaner, anche se l'agente cattura il mouse (#139).
    pub(super) fn right_button(&mut self, x: f32, y: f32) -> bool {
        if self.chat_right(x, y) || self.chat_log_right(x, y) {
            return true;
        }
        if let Some(id) = self.mouse_forward_target(x, y)
            && self.panes.get(&id).is_some_and(|p| p.app().is_some())
            && let Some(text) = clipboard::get_text()
            && self.config.proposes_paste(true, &text)
        {
            self.set_focus(id);
            self.paste_text(&text);
            return true;
        }
        if self.forward_button(x, y, 2, true) {
            return true;
        }
        let Some(id) = self.text_pane_at(x, y) else { return false };
        let copied = self.panes.get(&id).and_then(|p| p.term()?.vt.selection_text().map(|text| {
            let origin = Self::terminal_copy_origin(p, &text);
            (text, origin)
        }));
        if let Some((text, origin)) = copied {
            if clipboard::set_text(&text) {
                copy_provenance::record(&text, origin);
                if let Some(p) = self.term_mut(id) {
                    p.vt.clear_selection();
                    p.vt.refresh();
                }
            } else {
                // La selezione resta, così si può riprovare.
                self.status_msg = crate::entity::i18n::tr("appunti occupati da un'altra applicazione: copia non riuscita").to_string();
            }
            self.invalidate();
            return true;
        }
        self.set_focus(id);
        self.paste();
        true
    }

    // ---------- mouse reporting (SGR/X10) ----------

    /// Bottone SGR per il mouse, con i modificatori attuali (Shift/Alt/Ctrl).
    fn mouse_button(&self, base: u32) -> u32 {
        let mut b = base;
        if self.mods.shift {
            b += 4;
        }
        if self.mods.alt {
            b += 8;
        }
        if self.mods.ctrl {
            b += 16;
        }
        b
    }

    /// True se il punto è sul testo di un pane con mouse reporting attivo e senza Shift: il
    /// click va inoltrato al programma (invece di iniziare una selezione).
    fn mouse_forward_target(&self, x: f32, y: f32) -> Option<PaneId> {
        if self.mods.shift {
            return None;
        }
        let id = self.text_pane_at(x, y)?;
        self.term(id).and_then(|p| p.vt.terminal().is_mouse_tracking().ok().and_then(|t| t.then_some(id)))
    }

    /// Invia un evento mouse al programma nel pane `id`. `button` è il codice SGR (senza il
    /// bit di movimento 32, che va aggiunto da chi chiama).
    fn forward_mouse(&mut self, id: PaneId, x: f32, y: f32, button: u32, pressed: bool) {
        let area = self.pane_area();
        let Some(rect) = self.shown().rects(area, GAP).into_iter().find(|(p, _)| *p == id).map(|(_, r)| r) else {
            return;
        };
        let (cw, ch) = (self.renderer.cell_w, self.renderer.cell_h);
        let col = ((x - rect.x - 2.0) / cw).floor().max(0.0) as u32 + 1;
        let row = ((y - header::body_rect(rect).y - 1.0) / ch).floor().max(0.0) as u32 + 1;
        let Some(p) = self.term(id) else { return };
        let mut bytes = Vec::new();
        if p.vt.mode(Mode::SGR_MOUSE) {
            let m = if pressed { 'M' } else { 'm' };
            bytes.extend_from_slice(format!("\x1b[<{button};{col};{row}{m}").as_bytes());
        } else if pressed {
            bytes.extend_from_slice(&[0x1b, b'[', b'M', (32 + button.min(223)) as u8, (32 + col.min(223)) as u8, (32 + row.min(223)) as u8]);
        }
        p.write(&bytes);
    }

    /// Inoltra il tasto `base` (0=sinistro, 1=centrale, 2=destro) al programma se serve.
    /// True se gestito (il chiamante non deve fare selezione/menu).
    pub(super) fn forward_button(&mut self, x: f32, y: f32, base: u32, pressed: bool) -> bool {
        let Some(id) = self.mouse_forward_target(x, y) else { return false };
        if pressed {
            self.set_focus(id);
        }
        let button = self.mouse_button(base);
        self.forward_mouse(id, x, y, button, pressed);
        self.mouse_forward = if pressed { Some((id, base)) } else { None };
        true
    }

    /// WM_LBUTTONUP/RBUTTONUP/MBUTTONUP dopo un press inoltrato: invia il release.
    pub(super) fn forward_release(&mut self, x: f32, y: f32) {
        let Some((id, base)) = self.mouse_forward.take() else { return };
        let button = self.mouse_button(base);
        self.forward_mouse(id, x, y, button, false);
    }

    /// WM_MOUSEMOVE con un tasto premuto in un programma con mouse reporting a trascinamento
    /// (1002/1003): invia il movimento.
    pub(super) fn forward_move(&mut self, x: f32, y: f32) {
        let Some((id, base)) = self.mouse_forward else { return };
        let Some(p) = self.term(id) else { return };
        let motion = p.vt.mode(Mode::BUTTON_MOUSE) || p.vt.mode(Mode::ANY_MOUSE);
        if !motion {
            return;
        }
        let button = self.mouse_button(base) + 32;
        self.forward_mouse(id, x, y, button, true);
    }

    // ---------- copy mode ----------

    /// `Ctrl+B [`: copy mode nel pane con focus.
    pub(super) fn enter_copy_mode(&mut self) {
        let Some(p) = self.focused_term_mut() else { return };
        if p.vt.in_copy_mode() || !p.vt.enter_copy_mode() {
            return;
        }
        p.vt.refresh();
        self.status_msg =
            "copy mode: frecce/hjkl muovi · w b parole · 0 $ riga · PgSu PgGiù g G · v/Spazio seleziona · y/Invio copia · Esc/q esci".into();
        self.invalidate();
    }

    fn exit_copy_mode(&mut self) {
        if let Some(p) = self.focused_term_mut() {
            p.vt.exit_copy_mode();
            p.vt.refresh();
        }
        self.status_msg.clear();
        self.invalidate();
    }

    fn copy_motion(&mut self, m: Motion) {
        if let Some(p) = self.focused_term_mut() {
            p.vt.copy_move(m);
            let gone = !p.vt.in_copy_mode();
            p.vt.refresh();
            if gone {
                self.status_msg.clear();
            }
        }
        self.invalidate();
    }

    fn copy_and_exit(&mut self) {
        self.copy_selection();
        self.exit_copy_mode();
    }

    fn in_copy_mode(&self) -> bool {
        self.focused_term().is_some_and(|p| p.vt.in_copy_mode())
    }

    /// Tasti per selezione e copy mode, dopo il prefix. `Some(gestito)` chiude `on_key_down`;
    /// `None` = non riguarda questo modulo.
    pub(super) fn selection_key(&mut self, vk: u16) -> Option<bool> {
        // Ctrl+Shift+C (copia) è una scorciatoia diretta della keymap (src/entity/keymap.rs).
        if !self.in_copy_mode() {
            // In una conversazione gli stessi tasti sono del registro (chat_log_glue.rs).
            return self.chat_log_key(vk);
        }
        let motion = match vk {
            0x25 => Some(Motion::Left),
            0x26 => Some(Motion::Up),
            0x27 => Some(Motion::Right),
            0x28 => Some(Motion::Down),
            0x21 => Some(Motion::PageUp),
            0x22 => Some(Motion::PageDown),
            0x24 => Some(Motion::LineStart),
            0x23 => Some(Motion::LineEnd),
            _ => None,
        };
        match (motion, vk) {
            (Some(m), _) => self.copy_motion(m),
            (None, 0x1B) => self.exit_copy_mode(),
            (None, 0x0D) => self.copy_and_exit(),
            // Gli altri tasti arrivano come carattere a `copy_mode_char`.
            _ => return Some(false),
        }
        self.eat_char();
        Some(true)
    }

    /// Caratteri in copy mode (dipendono dal layout di tastiera, es. `$`). True = consumato:
    /// in copy mode nessun carattere arriva al programma.
    pub(super) fn copy_mode_char(&mut self, c: char) -> bool {
        if !self.in_copy_mode() {
            return false;
        }
        let motion = match c {
            'h' => Some(Motion::Left),
            'j' => Some(Motion::Down),
            'k' => Some(Motion::Up),
            'l' => Some(Motion::Right),
            'w' => Some(Motion::WordNext),
            'b' => Some(Motion::WordPrev),
            '0' => Some(Motion::LineStart),
            '$' => Some(Motion::LineEnd),
            'g' => Some(Motion::Top),
            'G' => Some(Motion::Bottom),
            _ => None,
        };
        match (motion, c) {
            (Some(m), _) => self.copy_motion(m),
            (None, 'v' | ' ') => {
                if let Some(p) = self.focused_term_mut() {
                    p.vt.copy_toggle_selection();
                    p.vt.refresh();
                }
                self.invalidate();
            }
            (None, 'y') => self.copy_and_exit(),
            (None, 'q') => self.exit_copy_mode(),
            _ => {}
        }
        true
    }
}

/// Indicatore "COPY" a destra nell'intestazione di un pane in copy mode.
pub(super) fn draw_copy_badge(d: &mut Draw, t: &Theme, pane: Rect, selecting: bool) {
    let h = header::header_rect(pane);
    let label = if selecting { "COPY · SEL" } else { "COPY" };
    let w = d.r.ui_text_width(label) + 12.0;
    // A sinistra dei pulsanti «–» e «×».
    let x = header::text_end(pane) - w;
    if x <= h.x {
        return;
    }
    d.fill_round(x, h.y + 3.0, w, h.h - 6.0, crate::entity::style::RADIUS_CONTROL, hex(t.accent));
    d.ui_text(label, x + 6.0, h.y + 2.0, w, h.h - 2.0, hex(t.base));
}

