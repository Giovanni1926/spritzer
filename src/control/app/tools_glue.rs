//! Menu «Strumenti» (chiave inglese in alto a destra): nuove richieste REST e SOAP, nuovo foglio
//! SQL e apertura delle connessioni SQL nelle impostazioni. Le richieste riusano il flusso del
//! menu «Nuova richiesta API…» dell'explorer (nome chiesto nella riga in linea dell'albero).

use super::{App, MenuCtx, SETTINGS_PAGE_SQL, TAB_H};
use crate::boundary::ui::explorer::ContextTarget;
use crate::boundary::ui::menu::{Menu, MenuItem};
use crate::entity::i18n::tr;
use std::path::{Path, PathBuf};

const ID_REST: u32 = 1;
const ID_SOAP: u32 = 2;
const ID_SQL_SHEET: u32 = 3;
const ID_SQL_CONNECTIONS: u32 = 4;

/// Modello di un foglio SQL nuovo: vuoto (la connessione si sceglie nella barra SQL).
const SQL_TEMPLATE: &str = "";

/// Cartella dei fogli SQL senza workspace: `%APPDATA%\spritzer\sql`.
fn default_sql_dir() -> Option<PathBuf> {
    let base = std::env::var_os("APPDATA")?;
    Some(PathBuf::from(base).join("spritzer").join("sql"))
}

/// Primo nome libero `query.sql`, `query-2.sql`, … in `dir`.
fn free_sql_name(dir: &Path) -> PathBuf {
    let first = dir.join("query.sql");
    if !first.exists() {
        return first;
    }
    (2..)
        .map(|n| dir.join(format!("query-{n}.sql")))
        .find(|p| !p.exists())
        .unwrap_or(first)
}

impl App {
    /// Apre il menu sotto la chiave inglese.
    pub(super) fn open_tools_menu(&mut self) {
        let menu = Menu {
            items: vec![
                MenuItem::new(ID_REST, "Nuova richiesta REST…"),
                MenuItem::new(ID_SOAP, "Nuova richiesta SOAP…"),
                MenuItem::separator(),
                MenuItem::new(ID_SQL_SHEET, "Nuovo foglio SQL…"),
                MenuItem::new(ID_SQL_CONNECTIONS, "Connessioni SQL…"),
            ],
        };
        let (cw, _) = self.client_dip();
        self.open_menu(menu, MenuCtx::Tools, cw - 60.0, TAB_H);
    }

    pub(super) fn tools_menu_action(&mut self, id: u32) {
        match id {
            ID_REST | ID_SOAP => {
                if self.explorer.root().as_os_str().is_empty() {
                    self.tools_warn(tr("Apri un workspace: la richiesta si crea nella cartella radice dell'albero."));
                    return;
                }
                // La riga in linea per il nome è nell'albero: va reso visibile.
                if !self.explorer.visible {
                    self.toggle_explorer();
                }
                let which = if id == ID_SOAP { 6 } else { 5 };
                self.explorer.menu_action(&ContextTarget::Root, which, self.theme);
            }
            ID_SQL_SHEET => self.new_sql_sheet(),
            ID_SQL_CONNECTIONS => {
                self.open_settings();
                self.settings_switch_page(SETTINGS_PAGE_SQL);
            }
            _ => {}
        }
    }

    /// Crea un `.sql` nella radice dell'albero (o in `%APPDATA%\spritzer\sql` senza workspace) e
    /// lo apre nell'editor.
    fn new_sql_sheet(&mut self) {
        let dir = if self.explorer.root().as_os_str().is_empty() { default_sql_dir() } else { Some(self.explorer.root().to_path_buf()) };
        let Some(dir) = dir else {
            self.tools_warn("APPDATA non impostata");
            return;
        };
        let path = free_sql_name(&dir);
        if let Err(e) = std::fs::create_dir_all(&dir).and_then(|_| std::fs::write(&path, SQL_TEMPLATE)) {
            self.tools_warn(&e.to_string());
            return;
        }
        if !self.explorer.visible {
            self.toggle_explorer();
        }
        self.explorer.open_file(&path);
        self.relayout();
        self.invalidate();
    }

    fn tools_warn(&self, text: &str) {
        use crate::boundary::platform::window::{MessageKind, PromptColors};
        let t = self.theme;
        let colors = PromptColors { bg: t.mantle, fg: t.fg, muted: t.muted, field: t.surface, accent: t.accent, warn: t.warn, err: t.err };
        self.win.message(text, MessageKind::Warning, colors);
    }
}
