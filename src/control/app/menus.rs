//! Menu a comparsa e launcher: contesto del menu aperto (`MenuCtx`), apertura, scelta di una voce,
//! menu della barra delle tab (`tabs_menu`, `plus_menu`).

use super::App;
use crate::boundary::system::programs::Group;
use crate::boundary::ui::explorer;
use crate::boundary::ui::header::{self, MenuCmd, TabCmd};
use crate::boundary::ui::launcher::{Launcher, LauncherEvent};
use crate::boundary::ui::menu::{Menu, MenuEvent, MenuItem, OpenMenu};
use crate::control::workspace;
use crate::entity::layout::{Axis, PaneId};

/// Voce in più nel menu dell'intestazione di una conversazione in una cartella fidata; fuori dagli
/// id di `header::menu`.
const ID_UNTRUST: u32 = 900;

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

    /// Menu del tasto destro dell'intestazione del terminale `pane` nella pagina attiva.
    pub(super) fn open_header_menu(&mut self, pane: PaneId, x: f32, y: f32) {
        let tab = &self.tabs[self.active];
        let deck_ok = tab.deck.is_none() && tab.parked.iter().any(|p| self.panes.contains_key(p));
        let page = page_names(tab, |p| self.pane_name(p));
        let prompt_ok = self.is_prompt_target(pane);
        let mut menu = header::menu(deck_ok, pane, &page, tab.layout.zoomed, prompt_ok);
        if self.chat_folder_trusted(pane) {
            menu.items.push(MenuItem::separator());
            menu.items.push(MenuItem::new(ID_UNTRUST, "Non fidarti più di questa cartella"));
        }
        self.open_menu(menu, MenuCtx::Header(pane), x, y);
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
            MenuCtx::Header(pane) if id == ID_UNTRUST => self.chat_untrust(pane),
            MenuCtx::Header(pane) => match header::cmd_from_id(id) {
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
                Some(MenuCmd::SwapWith(other)) => self.swap_panes(pane, other),
                Some(MenuCmd::Rename) => self.begin_rename(),
                Some(MenuCmd::ForwardNotes) => self.forward_notes(),
                Some(MenuCmd::BrowserErrors) => {
                    self.browser_errors.toggle();
                }
                Some(MenuCmd::Background) => self.background_pane(self.tabs[self.active].layout.focus),
                Some(MenuCmd::ShowDeck) => self.open_deck(),
                Some(MenuCmd::Close) => self.close_focused(),
                Some(MenuCmd::PromptWindow) => self.open_prompt_window(super::prompt_glue::PromptOpen::Pane(pane)),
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
                Some(workspace::MenuChoice::NewChat) => self.new_chat(),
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
            MenuCtx::PromptDest(panes) => {
                if id == super::prompt_multi_glue::MULTI_MENU_ID {
                    self.prompt_multi_open();
                } else if id == super::prompt_compare_glue::COMPARE_MENU_ID {
                    self.prompt_compare_open();
                } else if let Some(id) = (id as usize).checked_sub(1).and_then(|i| panes.get(i)).copied() {
                    self.choose_prompt_destination(id);
                }
            }
            MenuCtx::PromptActions => {
                if let Some(action) = explorer::HeaderAction::from_menu_id(id) {
                    self.explorer.prompt_header_action(action);
                }
            }
            MenuCtx::PromptRef(mention, candidates, note) => {
                if let Some(c) = (id as usize).checked_sub(1).and_then(|i| candidates.get(i)).cloned() {
                    if let Some(i) = note {
                        if let Some(note) = self.explorer.prompt_note(i) {
                            self.prompt_record_applied_choice(note, mention.clone(), candidates.clone());
                        }
                        if let Some(snap) = self.explorer.prompt_snapshot() {
                            self.explorer.prompt_review_mark_advance(snap.console, i);
                        }
                    }
                    self.prompt_choose_reference(mention, c);
                }
            }
            MenuCtx::PromptNote(actions) => {
                if let Some(action) = (id as usize).checked_sub(1).and_then(|i| actions.get(i)).cloned() {
                    match action {
                        super::prompt_applied_glue::NoteMenuAction::MuteRule(rule) => self.prompt_lint_mute(rule),
                        super::prompt_applied_glue::NoteMenuAction::SpellAdd(word) => self.prompt_spell_add(&word),
                    }
                }
            }
            MenuCtx::PromptSplit(plan, at) => {
                if let Some(i) = (id as usize).checked_sub(1)
                    && let Some(workspace) = plan.workspaces.get(i)
                {
                    self.prompt_split_create(i, workspace, at);
                }
            }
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
            MenuCtx::ChatOption(picked) => self.chat_option_chosen(picked, id),
            MenuCtx::ChatResume(pane, list) => self.chat_resume_chosen(pane, &list, id),
            MenuCtx::AgentField(picked) => self.agent_form_chosen(picked, id),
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
        // Dopo shell, agenti e sandbox, prima delle distribuzioni WSL.
        let base = entries.iter().take_while(|e| e.group == Group::Base).count();
        entries.insert(base, workspace::chat_launchable(super::chat_glue::DEFAULT_ENGINE));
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

/// Terminali della pagina di un tab in ordine di lettura con il loro nome dell'intestazione: i
/// terminali in background restano esclusi (per loro c'è «Sostituisci al terminale attivo»).
fn page_names(tab: &workspace::Tab, mut name: impl FnMut(PaneId) -> String) -> Vec<(PaneId, String)> {
    tab.layout.panes().into_iter().map(|p| (p, name(p))).collect()
}

/// Come interpretare l'id scelto nel menu a comparsa aperto.
pub(super) enum MenuCtx {
    /// Menu dell'intestazione del terminale indicato.
    Header(PaneId),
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
    /// Scelta della destinazione della finestra del prompt (menu delle destinazioni).
    PromptDest(Vec<PaneId>),
    /// Menu «⋯» dell'intestazione del «Prima»: azione scelta in [`explorer::HeaderAction`].
    PromptActions,
    /// Nota «Scegli» della finestra del prompt: menzione, possibili bersagli (id = indice + 1) e
    /// indice della nota nella vista.
    PromptRef(String, Vec<crate::entity::prompt::resolve::Candidate>, Option<usize>),
    /// Menu «⋯» della nota aperta della finestra del prompt (#208).
    PromptNote(Vec<super::prompt_applied_glue::NoteMenuAction>),
    /// Menu della proposta di divisione del lavoro della finestra del prompt: piano e angolo in
    /// cui aprire la scelta del programma del worktree (id = indice del workspace + 1).
    PromptSplit(crate::entity::prompt::impact::SplitPlan, (f32, f32)),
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
    /// Tendina sotto il campo di una conversazione (src/control/app/chat_options_glue.rs).
    ChatOption(super::chat_options_glue::Picked),
    /// `/resume` di una conversazione: pane e sessioni proposte (id = indice + 1).
    ChatResume(PaneId, Vec<crate::boundary::system::sessions::SessionInfo>),
    /// Elenco di un campo del modulo di un agente del progetto (#260).
    AgentField(super::project_agents_glue::Picked),
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::layout::Layout;

    fn three_pane_tab() -> workspace::Tab {
        let mut layout = Layout::new(PaneId(1));
        assert!(layout.split(PaneId(1), Axis::Vertical, PaneId(2)));
        assert!(layout.split(PaneId(2), Axis::Horizontal, PaneId(3)));
        let mut tab = workspace::Tab::new("1".into(), layout, String::new());
        // Terminali in background: non devono entrare in «Scambia con…».
        tab.parked = vec![PaneId(4), PaneId(5)];
        tab
    }

    #[test]
    fn page_names_keeps_only_page_panes_in_reading_order() {
        let tab = three_pane_tab();
        let got = page_names(&tab, |p| format!("term{}", p.0));
        assert_eq!(
            got,
            vec![
                (PaneId(1), "term1".to_string()),
                (PaneId(2), "term2".to_string()),
                (PaneId(3), "term3".to_string()),
            ],
            "i terminali in background (4, 5) restano esclusi"
        );
    }

    #[test]
    fn swap_choice_moves_chosen_pane_in_the_menu_pane_spot() {
        let tab = three_pane_tab();
        let page = page_names(&tab, |p| format!("term{}", p.0));
        let menu = header::menu(true, PaneId(2), &page, tab.layout.zoomed, false);
        let sub = menu.items.iter().find(|i| !i.submenu.is_empty()).unwrap();
        assert_eq!(sub.submenu.len(), 2, "se stesso e i terminali in background esclusi");
        let chosen = sub.submenu.iter().find(|i| i.label.contains("term3")).unwrap().id;
        // La scelta del sottomenu arriva come id e diventa il comando sul terminale scelto.
        let cmd = header::cmd_from_id(chosen);
        assert_eq!(cmd, Some(MenuCmd::SwapWith(PaneId(3))));
        let mut layout = tab.layout.clone();
        layout.focus = PaneId(2);
        let Some(MenuCmd::SwapWith(other)) = cmd else { unreachable!() };
        assert!(layout.swap_panes(layout.focus, other));
        assert_eq!(layout.panes(), vec![PaneId(1), PaneId(3), PaneId(2)]);
        assert_eq!(layout.focus, PaneId(2), "il terminale del menu tiene il focus");
    }
}
