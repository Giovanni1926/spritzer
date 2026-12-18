//! Avvio di un pane non riuscito: mostra il messaggio (con «Apri config.toml» quando il comando
//! non è stato trovato) e apre `config.toml` nell'editor dell'explorer.

use super::App;
use crate::boundary::platform::window::PromptColors;
use crate::entity::term::exit::StartFailure;

impl App {
    /// Mostra il messaggio di avvio non riuscito. Se il comando non è stato trovato, il pulsante
    /// «Apri config.toml» apre il file nell'editor (creandolo con le impostazioni correnti se non
    /// esiste ancora).
    pub(super) fn show_start_failure(&mut self, failure: StartFailure) {
        let t = self.theme;
        let colors = PromptColors { bg: t.mantle, fg: t.fg, muted: t.muted, field: t.surface, accent: t.accent, warn: t.warn, err: t.err };
        if !failure.command_not_found {
            self.win.message(&failure.text, crate::boundary::platform::window::MessageKind::Error, colors);
            return;
        }
        let action = crate::entity::i18n::tr("Apri config.toml");
        if self.win.message_action(&failure.text, action, colors) {
            self.open_config_toml();
        }
    }

    /// Apre `%APPDATA%\spritzer\config.toml` nell'editor dell'explorer.
    pub(super) fn open_config_toml(&mut self) {
        let Some(path) = crate::entity::config::path() else { return };
        if !path.exists() {
            let _ = self.config.save();
        }
        if !self.explorer.visible {
            self.toggle_explorer();
        }
        self.explorer.open_file(&path);
        self.relayout();
        self.invalidate();
    }
}
