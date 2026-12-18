//! Menu a comparsa e launcher: contesto del menu aperto (`MenuCtx`), apertura, scelta di una voce,
//! menu della barra delle tab (`tabs_menu`, `plus_menu`).

use super::App;
use crate::boundary::ui::explorer;
use crate::boundary::ui::header::{self, MenuCmd, TabCmd};
use crate::boundary::ui::launcher::{Launcher, LauncherEvent};
use crate::boundary::ui::menu::{Menu, MenuEvent, MenuItem, OpenMenu};
use crate::control::workspace;
use crate::entity::layout::{Axis, PaneId};

impl App {
    /// Menu con tutti i terminali del workspace attivo (pulsante «» della barra delle tab).
    pub(super) fn tabs_menu(&mut self, x: f32, y: f32) {
        let focus = self.tabs[self.active].layout.focus;
        let panes = self.tab_panes();
        let items = panes
            .iter()
            .enumerate()
            .map(|(i, id)| {
                let it = MenuItem::new(i as u32 + 1, &self.tab_label(*id));
                if *id == focus { it.shortcut("attivo") } else { it }
            })
            .collect();
        self.open_menu(Menu { items }, MenuCtx::Tabs(panes), x, y);
    }

    /// Apre un menu con l'angolo in (x, y) DIP; la scelta arriva da `menu_event`.
    pub(super) fn open_menu(&mut self, menu: Menu, ctx: MenuCtx, x: f32, y: f32) {
        let r = &self.renderer;
        let open = OpenMenu::open(menu, x, y, r.client_dip(self.win), &|s| r.ui_text_width(s));
        self.menu = Some((open, ctx));
        self.invalidate();
    }

    /// Esito di un evento sul menu aperto.
    pub(super) fn menu_event(&mut self, ev: MenuEvent) {
        match ev {
            MenuEvent::None => {}
            MenuEvent::Close => self.menu = None,
            MenuEvent::Chosen(id) => {
                if let Some((_, ctx)) = self.menu.take() {
                    self.run_menu(ctx, id);
                }
            }
        }
        self.invalidate();
    }

    pub(super) fn run_menu(&mut self, ctx: MenuCtx, id: u32) {
        match ctx {
            MenuCtx::Header => match header::cmd_from_id(id) {
                Some(MenuCmd::SplitVertical) => self.split(Axis::Vertical),
                Some(MenuCmd::SplitHorizontal) => self.split(Axis::Horizontal),
                Some(MenuCmd::Zoom) => {
                    self.tabs[self.active].layout.toggle_zoom();
                    self.relayout();
                }
                Some(MenuCmd::Swap) => {
                    self.tabs[self.active].layout.swap_focused(true);
                    self.relayout();
                    self.save();
                }
                Some(MenuCmd::Rename) => self.begin_rename(),
                Some(MenuCmd::ForwardNotes) => self.forward_notes(),
                Some(MenuCmd::BrowserErrors) => {
                    self.browser_errors.toggle();
                }
                Some(MenuCmd::Background) => self.background_pane(self.tabs[self.active].layout.focus),
                Some(MenuCmd::ShowDeck) => self.open_deck(),
                Some(MenuCmd::Close) => self.close_focused(),
                None => {}
            },
            MenuCtx::TabItem(pane) => {
                if self.tabs[self.active].contains(pane) {
                    match header::tab_cmd_from_id(id) {
                        Some(TabCmd::Replace) => self.swap_pane(pane),
                        Some(TabCmd::Show) => self.show_pane(pane),
                        Some(TabCmd::Background) => self.background_pane(pane),
                        Some(TabCmd::Close) => self.close_pane(pane),
                        None => {}
                    }
                }
            }
            MenuCtx::Plus(at) => match workspace::plus_choice(id, &self.remote_launchables()) {
                Some(workspace::MenuChoice::Shell(p)) => self.new_shell(p),
                Some(workspace::MenuChoice::PickWorkspace) => self.toggle_ws_picker(),
                Some(workspace::MenuChoice::NewWorktree) => self.new_worktree(at),
                Some(workspace::MenuChoice::OpenWorktree(i)) => self.open_worktree(i, at),
                Some(workspace::MenuChoice::Workspace) => self.ask_new_workspace(),
                None => {}
            },
            MenuCtx::Program { folder } => {
                if let Some(p) = workspace::program_choice(id, &self.remote_launchables()) {
                    self.new_workspace(folder, p);
                    self.tag_new_workspace();
                }
            }
            MenuCtx::Tabs(panes) => {
                if let Some(pane) = (id as usize).checked_sub(1).and_then(|i| panes.get(i)).copied()
                    && self.tabs[self.active].contains(pane)
                {
                    self.set_focus(pane);
                    self.save();
                }
            }
            MenuCtx::Tools => self.tools_menu_action(id),
            MenuCtx::Explorer(target) => self.explorer.menu_action(&target, id, self.theme),
            MenuCtx::Session(s) => self.session_menu_action(&s, id),
            MenuCtx::SessionGroup(name) => self.session_group_menu_action(&name, id),
            MenuCtx::ApiForm => {
                self.explorer.form_menu(id);
                self.record_encoding_choice();
                self.relayout();
            }
            MenuCtx::ConnForm => self.conn_menu_chosen(id),
            MenuCtx::EnvProfile => self.env_profile_action(id),
        }
        self.invalidate();
    }

    /// Click sinistro con il menu aperto: lo gestisce il menu (fuori = chiude).
    pub(super) fn menu_click(&mut self, x: f32, y: f32) {
        let Some((m, _)) = self.menu.as_mut() else { return };
        let ev = m.click(x, y);
        self.menu_event(ev);
    }

    /// Launcher (`Ctrl+B Spazio`): programmi avviabili e template di config.toml.
    pub(super) fn open_launcher(&mut self) {
        let mut entries = crate::boundary::system::programs::programs();
        entries.extend(crate::boundary::system::programs::templates_from(&self.config.templates));
        entries.extend(self.remote_launchables());
        self.menu = None;
        self.launcher = Some(Launcher::new(entries));
        self.invalidate();
    }

    /// Esito di un evento sul launcher: la voce scelta si apre come `+` (nuova shell nel workspace attivo).
    pub(super) fn launcher_event(&mut self, ev: LauncherEvent) {
        match ev {
            LauncherEvent::None => {}
            LauncherEvent::Close => self.launcher = None,
            LauncherEvent::Launch(l) => {
                self.launcher = None;
                self.new_shell_at(l.program, l.cwd);
            }
        }
        self.invalidate();
    }

    /// Menu `▾` aperto sotto il punto (x, y) in DIP.
    pub(super) fn plus_menu(&mut self, x: f32, y: f32) {
        let mut menu = workspace::plus_menu(&self.remote_launchables());
        menu.items.extend(self.worktree_menu_items());
        self.open_menu(menu, MenuCtx::Plus((x, y)), x, y);
    }
}

/// Come interpretare l'id scelto nel menu a comparsa aperto.
pub(super) enum MenuCtx {
    /// Menu dell'intestazione di un pane.
    Header,
    /// Menu `▾` della barra delle tab, aperto in (x, y) DIP.
    Plus((f32, f32)),
    /// Scelta del programma per un nuovo workspace nella cartella indicata.
    Program {
        folder: String,
    },
    /// Menu «» N» della barra delle tab: tutti i terminali del workspace (id = indice + 1).
    Tabs(Vec<PaneId>),
    /// Tasto destro su una tab della barra in alto: Mostra / Invia in background / Chiudi.
    TabItem(PaneId),
    /// Menu contestuale dell'explorer (tasto destro su una riga o sul vuoto).
    Explorer(explorer::ContextTarget),
    /// Menu «Strumenti» (chiave inglese) della barra delle tab.
    Tools,
    /// Menu di una sessione della sezione SESSIONI.
    Session(crate::boundary::system::sessions::SessionInfo),
    /// Menu dell'intestazione di un gruppo dell'utente nella sezione SESSIONI (nome).
    SessionGroup(String),
    /// Menu del Modulo dell'API explorer (metodo, richiesta, ambiente).
    ApiForm,
    /// Scelte di un campo dell'editor delle connessioni SSH/SQL (src/control/app/conn_editor.rs).
    ConnForm,
    /// Profilo delle variabili «$env» (src/control/app/env_glue.rs).
    EnvProfile,
}
