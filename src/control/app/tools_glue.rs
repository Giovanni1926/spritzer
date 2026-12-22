//! Menu «Strumenti» (chiave inglese in alto a destra): console momentanee REST, SOAP e SQL
//! (in memoria, nessun file finché non si salvano con nome: `crate::entity::console`), elenco
//! delle console aperte per riprenderle e apertura delle connessioni SQL nelle impostazioni.
//! Le richieste come file restano nel menu «Nuova richiesta API…» dell'albero.

use super::{App, MenuCtx, SETTINGS_PAGE_SQL, TAB_H};
use crate::boundary::ui::menu::{Menu, MenuItem};
use crate::boundary::ui::icons::Icon;
use crate::entity::console::{ConsoleKind, PROMPT_CLEANER};
use crate::entity::keymap::Action;

const ID_REST: u32 = 1;
const ID_SOAP: u32 = 2;
const ID_SQL_SHEET: u32 = 3;
const ID_SQL_CONNECTIONS: u32 = 4;
const ID_SHORTCUTS: u32 = 5;
/// Finestra del prompt (#137).
const ID_PROMPT: u32 = 6;
/// Voci delle console aperte: `ID_CONSOLE + indice` in [`crate::boundary::ui::explorer::Explorer::console_list`].
const ID_CONSOLE: u32 = 100;

impl App {
    /// Apre il menu sotto la chiave inglese.
    pub(super) fn open_tools_menu(&mut self) {
        let mut items = vec![
            MenuItem::new(ID_REST, "Console REST"),
            MenuItem::new(ID_SOAP, "Console SOAP"),
            MenuItem::separator(),
            MenuItem::new(ID_SQL_SHEET, "Console SQL"),
            MenuItem::new(ID_SQL_CONNECTIONS, "Connessioni SQL…"),
            MenuItem::separator(),
            MenuItem::new(ID_PROMPT, PROMPT_CLEANER).icon(Icon::Munaciello).shortcut(&self.keymap.shortcut(Action::PromptWindow).unwrap_or_default()),
            MenuItem::new(ID_SHORTCUTS, "Scorciatoie").shortcut(&self.keymap.shortcut(Action::ShowShortcuts).unwrap_or_default()),
        ];
        let open = self.explorer.console_list();
        if !open.is_empty() {
            items.push(MenuItem::separator());
            for (i, (c, modified, shown)) in open.iter().enumerate() {
                // ● = modificata, ▸ = quella a vista.
                let label = format!("{}{}{}", if *shown { "▸ " } else { "" }, c.title(), if *modified { " ●" } else { "" });
                items.push(MenuItem::new(ID_CONSOLE + i as u32, &label));
            }
        }
        // Sotto il pulsante «Strumenti» della barra del titolo.
        let x = self.title_fixed().tools.x;
        self.open_menu(Menu { items }, MenuCtx::Tools, x, TAB_H);
    }

    pub(super) fn tools_menu_action(&mut self, id: u32) {
        match id {
            ID_REST => self.open_console(ConsoleKind::Rest),
            ID_SOAP => self.open_console(ConsoleKind::Soap),
            ID_SQL_SHEET => self.open_console(ConsoleKind::Sql),
            ID_SQL_CONNECTIONS => {
                self.open_settings();
                self.settings_switch_page(SETTINGS_PAGE_SQL);
            }
            ID_SHORTCUTS => self.open_shortcuts(),
            ID_PROMPT => self.open_prompt_window(crate::control::app::prompt_glue::PromptOpen::Tools),
            n if n >= ID_CONSOLE => {
                let Some((c, _, _)) = self.explorer.console_list().get((n - ID_CONSOLE) as usize).copied() else { return };
                if !self.explorer.visible {
                    self.toggle_explorer();
                }
                self.explorer.show_console(c);
                self.relayout();
                self.invalidate();
            }
            _ => {}
        }
    }

    /// Apre una console momentanea nell'editor (nessun file creato).
    fn open_console(&mut self, kind: ConsoleKind) {
        if !self.explorer.visible {
            self.toggle_explorer();
        }
        self.explorer.open_console(kind);
        self.relayout();
        self.invalidate();
    }
}
