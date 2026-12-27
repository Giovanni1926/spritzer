//! Schermata di primo avvio (`src/boundary/ui/welcome.rs`): click, hover e azioni dei pulsanti.
//! Aprire una cartella o avviare un agente o un terminale crea il primo workspace, e il riquadro
//! sparisce.

use super::App;
use crate::boundary::system::programs;
use crate::boundary::ui::welcome::{essential_lines, Agents, WelcomeAction, WelcomeEvent, BUTTONS};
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
        if self.welcome.link_hit(x, y, area) {
            self.run_action(crate::entity::keymap::Action::ShowShortcuts);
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
        self.welcome_shown() && (self.welcome.hit(x, y, self.pane_area()).is_some() || self.welcome.link_hit(x, y, self.pane_area()))
    }

    /// Esc/impostazioni o uscita del mouse: via l'evidenziazione.
    pub(super) fn welcome_leave(&mut self) -> bool {
        self.welcome.leave()
    }

    /// Aggiorna quali pulsanti degli agenti mostrare (il rilevamento all'avvio finisce a parte).
    pub(super) fn welcome_refresh(&mut self) {
        let agents = programs::detected().map_or(Agents::default(), |d| Agents { claude: d.claude.ok(), codex: d.codex.ok(), antigravity: d.antigravity.ok() });
        self.welcome.set_agents(agents);
        self.welcome.set_shortcuts(essential_lines(&self.keymap));
    }

    /// Tastiera sulla schermata di primo avvio (frecce, Tab, Invio, Esc). Con Ctrl, Alt o Win
    /// premuti, o con il prefisso attivo, i tasti restano alle scorciatoie.
    pub(super) fn welcome_key(&mut self, vk: u16) -> bool {
        if !self.welcome_shown() || self.prefix || self.mods.ctrl || self.mods.alt || self.mods.meta {
            return false;
        }
        self.welcome_refresh();
        let Some(ev) = self.welcome.key(vk, self.mods.shift) else { return false };
        self.eat_char();
        if let WelcomeEvent::Run(a) = ev {
            self.welcome_action(a);
        }
        self.invalidate();
        true
    }

    /// Avvia `program` nella cartella `dir` come fa il launcher (`new_shell_at` sul workspace
    /// segnaposto), poi mostra l'albero dei file.
    fn welcome_launch(&mut self, program: Program, dir: String) {
        self.new_shell_at(program, Some(dir));
        if !self.empty_state() {
            self.reveal_workspace_tree();
        }
    }

    fn welcome_action(&mut self, a: WelcomeAction) {
        self.welcome.leave();
        let home = workspace::home();
        match a {
            WelcomeAction::OpenFolder => {
                let title = BUTTONS.iter().find(|(x, _)| *x == a).map(|(_, s)| *s).unwrap_or("Apri una cartella");
                // Esc nella scelta: non succede nulla. Altrimenti workspace sulla cartella e
                // launcher per scegliere cosa avviarvi.
                if let Some(folder) = self.win.pick_folder(crate::entity::i18n::tr(title), &home) {
                    self.new_workspace(folder, None);
                    self.tag_new_workspace();
                    self.open_launcher();
                }
            }
            WelcomeAction::Claude => self.welcome_launch(Program::Claude, home),
            WelcomeAction::Codex => self.welcome_launch(Program::Codex, home),
            WelcomeAction::Antigravity => self.welcome_launch(Program::Antigravity, home),
            WelcomeAction::Terminal => self.welcome_launch(Program::Shell, home),
        }
        self.invalidate();
    }
}
