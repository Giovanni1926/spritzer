//! Registro dei messaggi di una conversazione: mouse, tastiera e apertura di file, diff e link.
//!
//! Cosa c'è sotto il mouse e cosa si può raggiungere con la tastiera lo sa la vista
//! (`src/boundary/ui/chat/log.rs`); qui le si passano gli eventi e si esegue ciò che chiede
//! ([`Action`]).

use super::links::resolve_pane_path;
use super::{App, GAP};
use crate::control::input::CursorKind;
use crate::boundary::ui::chat::agents::AgentsPart;
use crate::boundary::ui::chat::block::Action;
use crate::entity::chat::agents::AgentId;
use crate::entity::i18n::tr;
use crate::entity::keymap::Chord;
use crate::entity::keys::{VK_DOWN, VK_END, VK_ESCAPE, VK_RETURN, VK_TAB, VK_UP};
use crate::entity::layout::PaneId;
use crate::entity::text::md_link;
use std::path::Path;

/// Scorrimento di lato per uno scatto della rotella (120 unità), in DIP.
const SIDE_STEP: f32 = 60.0;

/// Tasti del registro.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Key {
    /// Punto precedente (`true`) o successivo.
    Step(bool),
    Press,
    Leave,
    End,
}

/// `inside`: la tastiera è su un punto del registro e il campo non ha niente da fare con i suoi
/// tasti ([`View::log_has_keys`](crate::boundary::ui::chat::View::log_has_keys)).
fn key(c: Chord, inside: bool) -> Option<Key> {
    match (c.vk, c.ctrl, c.alt, c.shift) {
        (VK_UP, false, true, false) => Some(Key::Step(true)),
        (VK_DOWN, false, true, false) => Some(Key::Step(false)),
        (VK_END, false, true, false) => Some(Key::End),
        (VK_RETURN, false, true, false) => Some(Key::Press),
        (VK_TAB, false, false, back) if inside => Some(Key::Step(back)),
        (VK_RETURN, false, false, false) if inside => Some(Key::Press),
        (VK_ESCAPE, false, false, false) if inside => Some(Key::Leave),
        _ => None,
    }
}

/// A cosa porta un link scritto dall'agente.
#[derive(Debug, PartialEq)]
enum Target {
    Web(String),
    /// Percorso e riga (da 1).
    Local(String, Option<u32>),
}

/// Fuori dall'app si aprono solo pagine web e posta: il testo lo scrive l'agente, e un altro
/// protocollo potrebbe avviare un programma.
fn target(link: &str) -> Target {
    let link = link.trim();
    let low = link.to_ascii_lowercase();
    if ["http://", "https://", "mailto:"].iter().any(|s| low.starts_with(s)) {
        return Target::Web(link.to_string());
    }
    // `src/a.rs:12` e `src/a.rs:12:5`.
    let number = |s: &str| s.parse::<u32>().ok().filter(|n| *n > 0);
    if let Some((rest, last)) = link.rsplit_once(':')
        && let Some(n) = number(last)
    {
        return match rest.rsplit_once(':').and_then(|(p, l)| Some((p, number(l)?))) {
            Some((path, line)) => Target::Local(path.to_string(), Some(line)),
            None => Target::Local(rest.to_string(), Some(n)),
        };
    }
    // `src/a.rs#L12` e `src/a.rs#L12-L20`.
    let line = link.split_once('#').and_then(|(_, a)| {
        let digits: String = a.strip_prefix(['L', 'l'])?.chars().take_while(char::is_ascii_digit).collect();
        number(&digits)
    });
    Target::Local(link.to_string(), line)
}

impl App {
    /// Conversazione sotto il punto, se è sul suo registro e niente lo copre.
    pub(super) fn chat_log_at(&self, x: f32, y: f32) -> Option<PaneId> {
        if self.pointer_taken(x, y) || self.rename.is_some() {
            return None;
        }
        let id = self.shown().pane_at(self.pane_area(), GAP, x, y)?;
        let chat = self.panes.get(&id)?.chat()?;
        chat.view.parts().log.contains(x, y).then_some(id)
    }

    /// Tasto sinistro premuto su un pane (dopo il cambio di focus). Campo e coda sono di
    /// [`App::chat_press`]: qui la tastiera lascia solo il punto scelto nel registro.
    pub(super) fn chat_log_press(&mut self, x: f32, y: f32) {
        let Some(id) = self.chat_log_at(x, y) else {
            let focus = self.tabs[self.active].layout.focus;
            if self.chat_mut(focus).is_some_and(|c| c.view.log.blur()) {
                self.invalidate();
            }
            return;
        };
        let shift = self.mods.shift;
        let Some(chat) = self.chat_mut(id) else { return };
        // La selezione è una sola: cominciandone una qui, quella del campo sparisce.
        chat.view.composer.deselect();
        if (shift && chat.view.log.extend_selection(x, y)) || chat.view.log.mouse_down(x, y) {
            self.chat_log_pressed = Some(id);
            self.win.capture_mouse();
        }
        self.invalidate();
    }

    /// Tasto rilasciato; `true` se la pressione era del registro.
    pub(super) fn chat_log_release(&mut self, x: f32, y: f32) -> bool {
        let Some(id) = self.chat_log_pressed.take() else { return false };
        self.win.release_mouse();
        self.win.kill_timer(super::chat_find_glue::CHAT_SEL_TIMER);
        let action = self.chat_mut(id).and_then(|c| c.view.log.mouse_up(x, y));
        self.chat_log_do(id, action);
        self.invalidate();
        true
    }

    /// Mouse catturato perso; `true` se la pressione era del registro.
    pub(super) fn chat_log_press_cancel(&mut self) -> bool {
        let Some(id) = self.chat_log_pressed.take() else { return false };
        self.win.kill_timer(super::chat_find_glue::CHAT_SEL_TIMER);
        if let Some(c) = self.chat_mut(id) {
            c.view.log.mouse_cancel();
        }
        self.invalidate();
        true
    }

    /// Movimento con il tasto premuto nel registro; `true` se è suo.
    pub(super) fn chat_log_drag(&mut self, x: f32, y: f32) -> bool {
        let Some(id) = self.chat_log_pressed else { return false };
        if self.chat_mut(id).is_some_and(|c| c.view.log.mouse_move(x, y)) {
            self.invalidate();
        }
        self.chat_select_autoscroll(id);
        true
    }

    /// Mouse in (`x`, `y`) senza tasti premuti: si evidenzia solo il registro che ha sotto. `None` =
    /// fuori dalla finestra, o preso da un menu, un pannello o un trascinamento.
    pub(super) fn chat_log_hover(&mut self, at: Option<(f32, f32)>) {
        let over = at.and_then(|(x, y)| Some((self.chat_log_at(x, y)?, x, y)));
        let mut changed = false;
        for (id, p) in &mut self.panes {
            let Some(log) = p.chat_mut().map(|c| &mut c.view.log) else { continue };
            changed |= match over {
                Some((o, x, y)) if o == *id => log.mouse_move(x, y),
                _ => log.mouse_leave(),
            };
        }
        if changed {
            self.invalidate();
        }
    }

    pub(super) fn chat_log_cursor(&self, x: f32, y: f32) -> Option<CursorKind> {
        let id = self.chat_log_at(x, y)?;
        let log = &self.panes.get(&id)?.chat()?.view.log;
        Some(if log.hand_at(x, y) {
            CursorKind::Hand
        } else if log.text_at(x, y) {
            CursorKind::IBeam
        } else {
            CursorKind::Arrow
        })
    }

    /// Rotella orizzontale, o `Shift` con quella verticale: scorre di lato ciò che è più largo
    /// della colonna. `delta` è positivo verso sinistra.
    pub(super) fn chat_log_side_wheel(&mut self, delta: i32, x: f32, y: f32) {
        let dx = -(delta as f32) / 120.0 * SIDE_STEP;
        if self.chat_card_side_wheel(x, y, dx) {
            return;
        }
        let Some(id) = self.chat_log_at(x, y) else { return };
        if self.chat_mut(id).is_some_and(|c| c.view.log.scroll_side(x, y, dx)) {
            self.invalidate();
        }
    }

    /// Tasti del registro, prima delle scorciatoie dirette e di [`App::chat_key`]. `Some(true)` =
    /// consumato. Quelli con `Alt` valgono sempre; `Invio`, `Esc` e `Tab` solo con un punto scelto e
    /// il campo vuoto, ed `Esc` non se l'agente lavora: lì interrompe. Ogni altro tasto toglie il
    /// punto scelto e va al campo.
    pub(super) fn chat_log_key(&mut self, vk: u16) -> Option<bool> {
        let id = self.tabs[self.active].layout.focus;
        if self.explorer.focus_editor() {
            return None;
        }
        let chord = Chord { ctrl: self.mods.ctrl, alt: self.mods.alt, shift: self.mods.shift, win: false, vk };
        // Una scorciatoia scelta dall'utente vale più di queste.
        let taken = self.keymap.direct(chord).is_some();
        let chat = self.panes.get_mut(&id)?.chat_mut()?;
        let working = chat.conversation.turn_started().is_some();
        let inside = chat.view.log_has_keys() && !(vk == VK_ESCAPE && working);
        let log = &mut chat.view.log;
        let Some(k) = key(chord, inside).filter(|k| !taken && (*k != Key::Press || log.has_focus())) else {
            // I soli modificatori non sono ancora un tasto.
            if !(0x10..=0x12).contains(&vk) && log.blur() {
                self.invalidate();
            }
            return None;
        };
        let action = match k {
            Key::Step(back) => {
                log.focus_step(&self.renderer, &chat.conversation, back);
                None
            }
            Key::Press => log.press_focus(),
            Key::Leave => {
                log.blur();
                None
            }
            Key::End => {
                log.blur();
                log.scroll_to_end();
                None
            }
        };
        self.chat_log_do(id, action);
        self.eat_char();
        self.invalidate();
        Some(true)
    }

    fn chat_log_do(&mut self, id: PaneId, action: Option<Action>) {
        let cwd = self.panes.get(&id).map(|p| p.cwd.clone()).unwrap_or_default();
        match action {
            Some(Action::File { path, line }) => self.chat_log_open_file(resolve_pane_path(&cwd, &path), line),
            Some(Action::Diff(path)) => {
                // Il file può non esserci più: la vista diff mostra ciò che è stato tolto.
                let path = resolve_pane_path(&cwd, &path).unwrap_or_else(|| Path::new(&cwd).join(path));
                self.chat_show_explorer();
                self.explorer.show_diff(&path);
                self.relayout();
            }
            Some(Action::Link(link)) => match target(&link) {
                Target::Web(url) => self.open_url(&url, &cwd),
                Target::Local(path, line) => {
                    // Un'ancora a una sezione non è un file.
                    if !path.starts_with('#') {
                        self.chat_log_open_file(md_link::resolve(Path::new(&cwd), &path).map(|t| t.path), line);
                    }
                }
            },
            Some(Action::Copy(text)) => self.chat_copy_text(&text),
            Some(Action::NewChat) => self.chat_continue_new(id),
            Some(Action::DelegateOpen(run)) => self.delegate_open_pane(id, &run),
            Some(Action::SubagentOpen(step)) => self.subagent_open_pane(id, &step),
            Some(Action::DelegateStop(run)) => self.delegate_stop_card(id, &run),
            // Li ha già eseguiti il registro.
            Some(Action::Picture(req, name)) => self.chat_show_picture(&req, &name),
            Some(Action::Toggle(..) | Action::End) | None => {}
        }
    }

    /// Click sulla riga degli agenti richiamati (#290): la apre, porta a una scheda, la apre in un
    /// pane o ferma una delega.
    pub(super) fn chat_agents_press(&mut self, id: PaneId, part: AgentsPart) {
        let Some(chat) = self.chat_mut(id) else { return };
        match part {
            AgentsPart::Header => {
                chat.view.toggle_agents();
            }
            AgentsPart::Row(i) => {
                if let Some(agent) = chat.view.agent_id(i) {
                    chat.view.log.reveal_agent(&chat.conversation, &agent);
                }
            }
            AgentsPart::Open(i) => match chat.view.agent_id(i) {
                Some(AgentId::Delegate(run)) => self.delegate_open_pane(id, &run),
                Some(AgentId::Step(step)) => self.subagent_open_pane(id, &step),
                None => {}
            },
            AgentsPart::Stop(i) => {
                if let Some(AgentId::Delegate(run)) = chat.view.agent_id(i) {
                    self.delegate_stop_card(id, &run);
                }
            }
        }
        self.invalidate();
    }

    /// Chiude l'elenco degli agenti; `false` se era già chiuso.
    pub(super) fn chat_agents_close(&mut self, id: PaneId) -> bool {
        let closed = self.chat_mut(id).is_some_and(|c| c.view.close_agents());
        if closed {
            self.invalidate();
        }
        closed
    }

    fn chat_show_explorer(&mut self) {
        if !self.explorer.visible {
            self.toggle_explorer();
        }
    }

    /// Un'immagine o un diagramma della conversazione nel visore dell'explorer.
    fn chat_show_picture(&mut self, req: &crate::boundary::system::md_assets::Request, name: &str) {
        self.chat_show_explorer();
        self.explorer.open_picture(req, name);
        self.relayout();
    }

    pub(super) fn chat_log_open_file(&mut self, path: Option<std::path::PathBuf>, line: Option<u32>) {
        let Some(path) = path else {
            self.status_msg = tr("File non trovato").to_string();
            return;
        };
        self.chat_show_explorer();
        match line {
            _ if path.is_dir() => self.explorer.select_path(&path),
            Some(n) => self.explorer.open_at(&path, n.saturating_sub(1) as usize, 0, 0),
            None => self.explorer.open_file(&path),
        }
        self.relayout();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chord(vk: u16, alt: bool, shift: bool) -> Chord {
        Chord { ctrl: false, alt, shift, win: false, vk }
    }

    #[test]
    fn keys_of_the_log() {
        for inside in [false, true] {
            assert_eq!(key(chord(VK_UP, true, false), inside), Some(Key::Step(true)));
            assert_eq!(key(chord(VK_DOWN, true, false), inside), Some(Key::Step(false)));
            assert_eq!(key(chord(VK_END, true, false), inside), Some(Key::End));
            assert_eq!(key(chord(VK_RETURN, true, false), inside), Some(Key::Press), "anche con del testo nel campo");
            assert_eq!(key(chord(VK_UP, false, false), inside), None, "le frecce sono del campo");
        }
        // Senza un punto scelto Invio manda il messaggio, Esc interrompe, Tab resta al campo.
        for (vk, k) in [(VK_RETURN, Key::Press), (VK_ESCAPE, Key::Leave), (VK_TAB, Key::Step(false))] {
            assert_eq!(key(chord(vk, false, false), false), None);
            assert_eq!(key(chord(vk, false, false), true), Some(k));
        }
        assert_eq!(key(chord(VK_TAB, false, true), true), Some(Key::Step(true)));
        assert_eq!(key(chord(VK_RETURN, false, true), true), None, "Shift+Invio va a capo");
    }

    #[test]
    fn links_go_to_the_web_or_to_a_line() {
        let local = |p: &str, l| Target::Local(p.into(), l);
        assert_eq!(target("https://example.com:80"), Target::Web("https://example.com:80".into()));
        assert_eq!(target("MAILTO:a@b.c"), Target::Web("MAILTO:a@b.c".into()));
        assert_eq!(target("src/a.rs"), local("src/a.rs", None));
        assert_eq!(target("src/a.rs:12"), local("src/a.rs", Some(12)));
        assert_eq!(target("src/a.rs:12:5"), local("src/a.rs", Some(12)));
        assert_eq!(target("C:\\p\\a.rs:3"), local("C:\\p\\a.rs", Some(3)));
        assert_eq!(target("C:\\p\\a.rs"), local("C:\\p\\a.rs", None));
        assert_eq!(target("src/a.rs#L7-L9"), local("src/a.rs#L7-L9", Some(7)));
        assert_eq!(target("guida.md#uso"), local("guida.md#uso", None));
        // Un protocollo sconosciuto non esce dall'app: come percorso non esiste.
        let Target::Local(p, _) = target("ms-settings:display") else { panic!() };
        assert_eq!(md_link::resolve(Path::new("."), &p), None);
    }
}
