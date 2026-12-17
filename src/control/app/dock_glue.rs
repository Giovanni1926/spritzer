//! Finestre con un documento staccato («Stacca in una finestra» / «Riattacca»): gli eventi
//! che vengono da una finestra secondaria ([`window::event_window`]) vanno all'explorer dentro
//! [`Explorer::with_floating`](crate::boundary::ui::explorer::Explorer::with_floating), che mette
//! il documento di quella finestra al posto del pannello. Qui si creano e distruggono le finestre
//! e i loro render target (src/boundary/ui/explorer/dock.rs per il resto).

use super::App;
use crate::boundary::platform::gfx::hex;
use crate::boundary::platform::window::{self, Window};
use crate::boundary::ui::explorer::FloatOp;
use crate::boundary::ui::header::CursorKind;
use crate::control::input::{Event, MouseButton, Reply};
use crate::entity::keymap::{Action, Chord};

/// Stato delle finestre staccate tenuto dall'`App`.
#[derive(Default)]
pub(super) struct Dock {
    /// Eventi della finestra principale arrivati mentre l'explorer era in modalità finestra
    /// (dialogo modale di una finestra staccata): si rigiocano dopo.
    deferred: Vec<Event>,
    /// Un ridisegno della finestra principale saltato per lo stesso motivo.
    missed_paint: bool,
    /// Tema, font, zoom e DPI dell'ultimo ridisegno: se cambiano si ridisegnano anche le
    /// finestre staccate.
    look: (usize, u32, u32, u32),
}

impl App {
    /// Evento da gestire altrove: da una finestra staccata (`Some(risposta)`), oppure della
    /// finestra principale arrivato durante un evento di una finestra staccata (rimandato).
    pub(super) fn dock_route(&mut self, ev: &Event) -> Option<Reply> {
        let ew = window::event_window().unwrap_or(self.win);
        if ew != self.win {
            let Some(i) = self.explorer.floating_index(ew) else { return Some(Reply::Default) };
            if self.explorer.in_floating_mode() {
                // Rientro durante un dialogo della stessa o di un'altra finestra staccata.
                if *ev == Event::Paint {
                    self.dock.missed_paint = true;
                }
                return Some(if matches!(ev, Event::QueryCursor { .. }) { Reply::Cursor(CursorKind::Arrow) } else { Reply::Default });
            }
            let r = self.floating_event(i, ew, ev.clone());
            self.dock_sync();
            self.dock_replay();
            return Some(r);
        }
        if self.explorer.in_floating_mode() {
            match ev {
                Event::Wake(_) | Event::Timer(_) | Event::Hook { .. } | Event::Launch(_) => self.dock.deferred.push(ev.clone()),
                Event::Paint => self.dock.missed_paint = true,
                _ => {}
            }
            return Some(if matches!(ev, Event::QueryCursor { .. }) { Reply::Cursor(CursorKind::Arrow) } else { Reply::Handled });
        }
        None
    }

    /// Rigioca gli eventi della finestra principale rimandati e ridisegna tutto.
    fn dock_replay(&mut self) {
        if std::mem::take(&mut self.dock.missed_paint) {
            self.invalidate();
            self.dock_invalidate();
        }
        for ev in std::mem::take(&mut self.dock.deferred) {
            use crate::control::input::Handler;
            self.handle(ev);
        }
    }

    /// Ridisegna tutte le finestre staccate.
    pub(super) fn dock_invalidate(&self) {
        for w in self.explorer.floating_windows() {
            w.invalidate();
        }
    }

    /// Dopo ogni evento: «Stacca» chiesto (si crea la finestra), finestre da chiudere, da
    /// portare davanti o da rinominare.
    pub(super) fn dock_sync(&mut self) {
        if self.explorer.take_detach_request() {
            self.detach();
        }
        for op in self.explorer.take_float_ops() {
            match op {
                FloatOp::Destroy(w) => {
                    self.renderer.drop_window(w);
                    w.destroy();
                    self.relayout();
                    self.invalidate();
                }
                FloatOp::Raise(w) => w.bring_to_front(),
                FloatOp::Title(w, title) => w.set_title(&title),
            }
        }
    }

    /// Tema o font cambiati dall'ultimo ridisegno della finestra principale: si ridisegnano
    /// anche le finestre staccate (con la barra del titolo scura o chiara).
    pub(super) fn dock_look_changed(&mut self) {
        let look = (
            self.theme as *const _ as usize,
            self.renderer.font_size().to_bits(),
            self.explorer.zoom().to_bits(),
            self.renderer.dpi.to_bits(),
        );
        if look != self.dock.look {
            self.dock.look = look;
            for w in self.explorer.floating_windows() {
                w.set_dark_title_bar(self.theme.is_dark());
                w.invalidate();
            }
        }
    }

    /// «Stacca in una finestra»: il documento a vista esce dal pannello in una finestra nuova,
    /// grande come il pannello e spostata in basso a destra rispetto alla principale.
    fn detach(&mut self) {
        let Some(d) = self.explorer.detach_active() else { return };
        let k = self.renderer.dpi / 96.0;
        let (w, h) = ((d.size.0.max(480.0) * k) as i32, (d.size.1.max(360.0) * k) as i32);
        let (x, y) = self.win.screen_pos();
        let off = (40.0 * k) as i32 * (1 + self.explorer.floating_windows().len() as i32);
        match Window::create_secondary(&d.title(), x + off, y + off, w, h) {
            Ok(win) => {
                win.set_dark_title_bar(self.theme.is_dark());
                self.explorer.add_floating(win, d);
                win.invalidate();
            }
            Err(err) => {
                self.explorer.attach(d);
                self.win.message(&err, window::MessageKind::Error, super::ssh_settings::colors(self.theme));
            }
        }
        self.relayout();
        self.invalidate();
    }

    /// Evento della finestra staccata `i` (`win`).
    fn floating_event(&mut self, i: usize, win: Window, ev: Event) -> Reply {
        let s = 96.0 / self.renderer.dpi;
        let dip = |x: i32, y: i32| (x as f32 * s, y as f32 * s);
        let mut repaint = true;
        let reply = match ev {
            Event::Paint => {
                let t = self.theme;
                let ex = &mut self.explorer;
                let _ = self.renderer.frame(win, hex(t.base), |d| {
                    ex.with_floating(i, |ex| ex.draw(d, t));
                });
                repaint = false;
                Reply::Handled
            }
            Event::Resize { w, h } => {
                self.renderer.resize_window(win, w, h);
                Reply::Handled
            }
            Event::Focus(gained) => {
                self.explorer.with_floating(i, |ex| {
                    if gained {
                        ex.caret_lost();
                    }
                    ex.set_floating_focus(gained);
                });
                Reply::Handled
            }
            Event::KeyDown { key, mods } => self.floating_key(i, win, key, Chord { ctrl: mods.ctrl, alt: mods.alt, shift: mods.shift, win: mods.meta, vk: key }),
            Event::KeyUp { key, .. } => {
                if key == crate::entity::keys::VK_CONTROL {
                    self.explorer.with_floating(i, |ex| ex.ctrl_changed());
                }
                Reply::Default
            }
            Event::Char { unit, sys: false } => {
                self.explorer.with_floating(i, |ex| ex.char_unit(unit));
                Reply::Handled
            }
            Event::MouseDown { button, x, y, double, .. } => {
                let (x, y) = dip(x, y);
                self.explorer.with_floating(i, |ex| match button {
                    MouseButton::Left if double => {
                        ex.double_click(x, y);
                    }
                    MouseButton::Left => {
                        ex.click(x, y);
                    }
                    MouseButton::Middle => {
                        ex.middle_click(x, y);
                    }
                    MouseButton::Right => {}
                });
                Reply::Handled
            }
            Event::MouseUp { .. } | Event::CaptureLost => {
                self.explorer.with_floating(i, |ex| ex.mouse_up());
                Reply::Handled
            }
            Event::MouseMove { x, y, .. } => {
                let (x, y) = dip(x, y);
                win.track_mouse_leave();
                repaint = self.explorer.with_floating(i, |ex| ex.mouse_move(x, y)).flatten().is_some();
                Reply::Handled
            }
            Event::MouseLeave => {
                repaint = self.explorer.with_floating(i, |ex| ex.mouse_leave()).unwrap_or(false);
                Reply::Handled
            }
            Event::Wheel { delta, x, y, .. } => {
                let (x, y) = dip(x, y);
                self.explorer.with_floating(i, |ex| ex.wheel(x, y, delta));
                Reply::Handled
            }
            Event::HWheel { delta, x, y, .. } => {
                let (x, y) = dip(x, y);
                self.explorer.with_floating(i, |ex| ex.hwheel(x, y, delta));
                Reply::Handled
            }
            Event::QueryCursor { x, y } => {
                let (x, y) = dip(x, y);
                repaint = false;
                Reply::Cursor(self.explorer.with_floating(i, |ex| ex.cursor_at(x, y)).flatten().unwrap_or(CursorKind::Arrow))
            }
            // X o Alt+F4: il documento torna nella finestra principale (modifiche comprese).
            Event::Close => {
                self.explorer.reattach_floating(i);
                repaint = false;
                Reply::Handled
            }
            // IME (l'editor ha il caret di sistema: composizione dell'IME), DPI (stesso DPI
            // della principale), caratteri con Alt: comportamento predefinito.
            _ => {
                repaint = false;
                Reply::Default
            }
        };
        if repaint {
            win.invalidate();
        }
        reply
    }

    /// Tasto nella finestra staccata `i`: le scorciatoie delle tab dei documenti, poi l'editor.
    /// Gli altri tasti (Alt+F4, F10) vanno al sistema.
    fn floating_key(&mut self, i: usize, win: Window, vk: u16, chord: Chord) -> Reply {
        let action = self.keymap.direct(chord);
        let done = match action {
            Some(Action::CloseFileTab) => self.explorer.with_floating(i, |ex| ex.close_active_tab()).is_some(),
            Some(Action::NextFileTab) => self.explorer.with_floating(i, |ex| ex.cycle_tab(true)).is_some(),
            Some(Action::PrevFileTab) => self.explorer.with_floating(i, |ex| ex.cycle_tab(false)).is_some(),
            Some(Action::FormatDocument) => self.explorer.with_floating(i, |ex| ex.format_doc()).is_some(),
            _ => false,
        };
        if done {
            win.discard_pending_chars();
            return Reply::Handled;
        }
        match self.explorer.with_floating(i, |ex| ex.key(vk)).flatten() {
            Some(true) => {
                win.discard_pending_chars();
                Reply::Handled
            }
            Some(false) => Reply::Handled,
            None => Reply::Default,
        }
    }
}
