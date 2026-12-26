//! Finestre con un documento staccato («Stacca in una finestra» / «Riattacca»): gli eventi
//! che vengono da una finestra secondaria ([`window::event_window`]) vanno all'explorer dentro
//! [`Explorer::with_floating`](crate::boundary::ui::explorer::Explorer::with_floating), che mette
//! il documento di quella finestra al posto del pannello. Qui si creano e distruggono le finestre
//! e i loro render target (src/boundary/ui/explorer/dock.rs per il resto).
//!
//! Docking col mouse. Strappo: una tab portata lontano dalla barra si stacca in una finestra
//! creata sotto il mouse (il mouse sta sulla sua barra delle tab) e `Window::begin_move_drag`
//! passa il trascinamento allo spostamento del sistema, come se l'utente avesse preso la barra
//! del titolo: da lì in poi è lo stesso caso di una finestra staccata spostata a mano. Ritorno:
//! mentre una finestra staccata si sposta (`Event::MoveStart`/`Moving`/`MoveEnd`, ciclo modale
//! del sistema) con il mouse sul pannello della finestra principale, questa disegna le zone di
//! rilascio (sinistra, destra, come tab) e la finestra spostata diventa semitrasparente; al
//! rilascio su una zona il documento rientra lì. Durante il ciclo modale nessun gestore è in
//! corso (il ciclo gira dentro `DefWindowProcW`), quindi i ridisegni della principale passano
//! normalmente (niente modalità finestra, `dock_route` non li rimanda).

use super::App;
use super::aim_glue::FloatAim;
use super::menus::MenuCtx;
use crate::boundary::platform::gfx::hex;
use crate::boundary::platform::window::{self, Window};
use crate::boundary::ui::explorer::FloatOp;
use crate::boundary::ui::header::CursorKind;
use crate::boundary::ui::menu::{Menu, MenuEvent, OpenMenu};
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
    /// Temi (app ed editor), font, zoom e DPI dell'ultimo ridisegno: se cambiano si ridisegnano
    /// anche le finestre staccate.
    look: (usize, usize, u32, u32, u32),
    /// Finestra appena creata da uno strappo, il cui spostamento col mouse sta per cominciare.
    pending_tear: Option<Window>,
    /// Lo spostamento in corso è quello di uno strappo (Esc rimette la tab dov'era).
    tearing: bool,
    /// Menu aperto in una finestra staccata (quelli della finestra del prompt).
    menu: Option<(Window, OpenMenu, MenuCtx)>,
    /// Freccia da «Invia» di una finestra staccata (src/control/app/aim_glue.rs).
    pub(super) aim: FloatAim,
}

/// Opacità della finestra staccata trascinata sopra una zona di rilascio.
const DRAG_OPACITY: f32 = 0.6;
/// Punto della barra delle tab della finestra nuova (DIP dall'angolo dell'area client) che sta
/// sotto il mouse dopo uno strappo.
const TEAR_GRAB: (f32, f32) = (60.0, 15.0);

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
        if self.explorer.take_tear_request() {
            self.tear_off();
        }
        if self.explorer.take_detach_request() {
            self.detach();
        }
        for op in self.explorer.take_float_ops() {
            match op {
                FloatOp::Destroy(w) => {
                    self.renderer.drop_window(w);
                    self.dock.menu.take_if(|(at, ..)| *at == w);
                    self.aim_float_close(w);
                    w.destroy();
                    self.relayout();
                    self.invalidate();
                }
                FloatOp::Raise(w) => w.bring_to_front(),
                FloatOp::Title(w, title) => w.set_title(&title),
            }
        }
    }

    /// Tema (dell'app o dell'editor) o font cambiati dall'ultimo ridisegno della finestra
    /// principale: si ridisegnano anche le finestre staccate (con la barra del titolo scura o
    /// chiara).
    pub(super) fn dock_look_changed(&mut self) {
        let look = (
            self.theme as *const _ as usize,
            self.editor_theme as *const _ as usize,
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

    /// Tab strappata dalla barra: il documento esce in una finestra nuova con il mouse sulla sua
    /// barra delle tab, che poi segue il mouse finché il tasto resta premuto.
    fn tear_off(&mut self) {
        let Some(d) = self.explorer.detach_active() else {
            self.win.release_mouse();
            return;
        };
        let k = self.renderer.dpi / 96.0;
        let (w, h) = ((d.size.0.clamp(480.0, 1100.0) * k) as i32, (d.size.1.clamp(360.0, 800.0) * k) as i32);
        let (mx, my) = window::cursor_screen_pos();
        let (gx, gy) = ((TEAR_GRAB.0 * k) as i32, (TEAR_GRAB.1 * k) as i32);
        // Prima posizione stimata (bordo e barra del titolo), poi esatta con `move_client_to`.
        match Window::create_secondary(&d.title(), mx - gx - (8.0 * k) as i32, my - gy - (31.0 * k) as i32, w, h) {
            Ok(win) => {
                win.move_client_to(mx - gx, my - gy);
                win.set_dark_title_bar(self.theme.is_dark());
                self.explorer.add_floating(win, d);
                win.invalidate();
                win.begin_move_drag();
                self.dock.pending_tear = Some(win);
            }
            Err(err) => {
                self.win.release_mouse();
                self.explorer.attach(d);
                self.win.message(&err, window::MessageKind::Error, super::ssh_settings::colors(self.theme));
            }
        }
        self.relayout();
        self.invalidate();
    }

    /// La finestra staccata `win` si sta spostando con il mouse nel punto (`x`, `y`) dello
    /// schermo: zona di rilascio della finestra principale sotto il mouse (solo dentro la sua
    /// area client), evidenziata; la finestra spostata diventa semitrasparente sopra una zona.
    fn dock_moving(&mut self, win: Window, x: i32, y: i32) {
        let (cx, cy) = self.win.screen_to_client_dip(x, y);
        let (w, h) = self.client_dip();
        let inside = !self.win.is_minimized() && crate::entity::layout::Rect::new(0.0, 0.0, w, h).contains(cx, cy);
        let zone = if inside { self.explorer.dock_zone_at(cx, cy) } else { None };
        if self.explorer.set_dock_target(zone) {
            win.set_opacity(if zone.is_some() { DRAG_OPACITY } else { 1.0 });
            self.invalidate();
        }
    }

    /// Fine dello spostamento della finestra staccata `i`: rilasciata su una zona il documento
    /// rientra lì; Esc durante uno strappo lo rimette dov'era; altrimenti la finestra resta.
    fn dock_move_end(&mut self, i: usize, win: Window, canceled: bool) {
        let tearing = std::mem::take(&mut self.dock.tearing);
        let zone = self.explorer.dock_zone_target();
        if self.explorer.set_dock_target(None) {
            self.invalidate();
        }
        win.set_opacity(1.0);
        if canceled {
            if tearing {
                self.explorer.return_floating(i);
                self.win.bring_to_front();
            }
        } else if let Some(z) = zone {
            self.explorer.drop_floating(i, z);
            self.win.bring_to_front();
        }
    }

    /// Menu chiesto dalla finestra del prompt in (`x`, `y`): si apre dov'è lei, anche staccata.
    pub(super) fn open_prompt_menu(&mut self, menu: Menu, ctx: MenuCtx, x: f32, y: f32) {
        let Some(win) = self.explorer.prompt_floating_window() else {
            self.open_menu(menu, ctx, x, y);
            return;
        };
        let r = &self.renderer;
        let open = OpenMenu::open(menu, x, y, r.client_dip(win), &|s| r.ui_text_width(s));
        self.dock.menu = Some((win, open, ctx));
        win.invalidate();
    }

    /// Evento della finestra staccata `win` con un menu aperto lì. Mouse e tastiera sono del menu;
    /// `None` = l'evento prosegue (e il menu si chiude se la finestra perde il fuoco, si sposta, …).
    fn float_menu_event(&mut self, win: Window, ev: &Event, dip: impl Fn(i32, i32) -> (f32, f32)) -> Option<Reply> {
        let (_, menu, _) = self.dock.menu.as_mut().filter(|(at, ..)| *at == win)?;
        let mut out = MenuEvent::None;
        let reply = Reply::Handled;
        match *ev {
            Event::MouseDown { button: MouseButton::Left, x, y, .. } => {
                let (x, y) = dip(x, y);
                out = menu.click(x, y);
            }
            Event::MouseDown { .. } => out = MenuEvent::Close,
            Event::MouseMove { x, y, .. } => {
                let (x, y) = dip(x, y);
                win.track_mouse_leave();
                if !menu.mouse_move(x, y) {
                    return Some(reply);
                }
            }
            Event::Wheel { delta, x, y, .. } => {
                let (x, y) = dip(x, y);
                menu.wheel(x, y, delta);
            }
            Event::HWheel { .. } | Event::Char { .. } => return Some(reply),
            Event::QueryCursor { .. } => return Some(Reply::Cursor(CursorKind::Arrow)),
            // Alt+F4 e gli altri tasti di sistema chiudono il menu e proseguono.
            Event::KeyDown { key, mods } if !mods.alt => {
                out = menu.key(key);
                win.discard_pending_chars();
            }
            Event::KeyDown { .. } | Event::Focus(false) | Event::Resize { .. } | Event::MoveStart | Event::Close => {
                self.dock.menu = None;
                win.invalidate();
                return None;
            }
            _ => return None,
        }
        match out {
            MenuEvent::None => {}
            MenuEvent::Close => self.dock.menu = None,
            MenuEvent::Chosen(id) => {
                if let Some((.., ctx)) = self.dock.menu.take() {
                    self.run_menu(ctx, id);
                    self.invalidate();
                }
            }
        }
        win.invalidate();
        Some(reply)
    }

    /// Evento della finestra staccata `i` (`win`).
    fn floating_event(&mut self, i: usize, win: Window, ev: Event) -> Reply {
        let s = 96.0 / self.renderer.dpi;
        let dip = |x: i32, y: i32| (x as f32 * s, y as f32 * s);
        if let Some(reply) = self.float_menu_event(win, &ev, dip) {
            return reply;
        }
        let mut repaint = true;
        let reply = match ev {
            Event::Paint => {
                let t = self.theme;
                let et = self.editor_theme;
                let ex = &mut self.explorer;
                let menu = self.dock.menu.as_ref().filter(|(at, ..)| *at == win).map(|(_, m, _)| m);
                let mut aim = None;
                let _ = self.renderer.frame(win, hex(t.bg), |d| {
                    aim = ex
                        .with_floating(i, |ex| {
                            ex.set_caret_covered(menu.is_some());
                            ex.draw(d, t, et);
                            ex.prompt_send_aim()
                        })
                        .flatten();
                    if let Some(m) = menu {
                        m.draw(d, t);
                    }
                });
                let covered = menu.is_some();
                self.aim_from_float(win, aim.filter(|_| !covered));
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
                    } else {
                        ex.window_focus_lost();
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
                // Tasto rilasciato prima che lo spostamento dello strappo cominciasse.
                if matches!(ev, Event::MouseUp { .. }) && self.dock.pending_tear == Some(win) {
                    self.dock.pending_tear = None;
                }
                self.explorer.with_floating(i, |ex| ex.mouse_up());
                Reply::Handled
            }
            // Spostamento col ciclo del sistema (barra del titolo o strappo): zone di rilascio
            // nella finestra principale; il sistema sposta la finestra.
            Event::MoveStart => {
                self.dock.tearing = self.dock.pending_tear.take() == Some(win);
                repaint = false;
                Reply::Default
            }
            Event::Moving { x, y } => {
                self.dock_moving(win, x, y);
                repaint = false;
                Reply::Default
            }
            Event::MoveEnd { canceled } => {
                self.dock_move_end(i, win, canceled);
                repaint = false;
                Reply::Default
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
            Event::DropFiles { x, y, paths } => {
                let (x, y) = dip(x, y);
                if self.explorer.with_floating(i, |ex| ex.prompt_drop_zone(x, y)) == Some(true) {
                    self.prompt_attach_paths(paths);
                }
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
        // Finestra del prompt staccata: i suoi tasti valgono anche qui.
        if self.explorer.with_floating(i, |ex| ex.prompt_focused()) == Some(true) && self.prompt_window_key(chord) {
            win.discard_pending_chars();
            return Reply::Handled;
        }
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
        let reply = match self.explorer.with_floating(i, |ex| ex.key(vk)).flatten() {
            Some(true) => {
                win.discard_pending_chars();
                Reply::Handled
            }
            Some(false) => Reply::Handled,
            None => Reply::Default,
        };
        if let Some(msg) = self.explorer.take_status() {
            self.status_msg = msg;
            self.invalidate();
        }
        reply
    }
}
