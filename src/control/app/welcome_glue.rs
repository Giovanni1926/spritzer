//! Schermata di primo avvio (`src/boundary/ui/welcome.rs`): click, hover e azioni dei pulsanti.
//! Aprire una cartella o avviare un agente o un terminale crea il primo workspace, e il riquadro
//! sparisce.

use super::App;
use crate::boundary::ui::welcome::{WelcomeAction, BUTTONS};
use crate::control::workspace::{self, Program};

impl App {
    /// La schermata di primo avvio si vede solo senza workspace (e senza pannelli che la coprono).
    fn welcome_shown(&self) -> bool {
        self.empty_state()
    }

    /// Click sulla schermata di primo avvio: un pulsante esegue la sua azione; un click sul
    /// riquadro (fuori dai pulsanti) viene comunque consumato.
    pub(super) fn welcome_click(&mut self, x: f32, y: f32) -> bool {
        if !self.welcome_shown() {
            return false;
        }
        let area = self.pane_area();
        if let Some(a) = self.welcome.click(x, y, area) {
            self.welcome_action(a);
            return true;
        }
        self.welcome.inside(x, y, area)
    }

    /// Movimento del mouse sulla schermata di primo avvio: evidenzia il pulsante sotto il puntatore.
    pub(super) fn welcome_mouse_move(&mut self, x: f32, y: f32) -> bool {
        if !self.welcome_shown() {
            return self.welcome.leave();
        }
        self.welcome.mouse_move(x, y, self.pane_area())
    }

    /// La freccia diventa manina sopra un pulsante della schermata di primo avvio.
    pub(super) fn welcome_cursor_at(&self, x: f32, y: f32) -> bool {
        self.welcome_shown() && self.welcome.hit(x, y, self.pane_area()).is_some()
    }

    /// Esc/impostazioni o uscita del mouse: via l'evidenziazione.
    pub(super) fn welcome_leave(&mut self) -> bool {
        self.welcome.leave()
    }

    fn welcome_action(&mut self, a: WelcomeAction) {
        self.welcome.leave();
        let home = workspace::home();
        match a {
            WelcomeAction::OpenFolder => {
                let title = BUTTONS.iter().find(|(x, _)| *x == a).map(|(_, s)| *s).unwrap_or("Apri una cartella");
                if let Some(folder) = self.win.pick_folder(crate::entity::i18n::tr(title), &home) {
                    self.new_workspace(folder, Some(Program::Shell));
                }
            }
            WelcomeAction::Claude => self.new_workspace(home, Some(Program::Claude)),
            WelcomeAction::Codex => self.new_workspace(home, Some(Program::Codex)),
            WelcomeAction::Terminal => self.new_workspace(home, Some(Program::Shell)),
        }
        self.invalidate();
    }
}
