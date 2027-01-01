//! Mouse: pressione, rilascio, movimento, click, tasto destro e rotella smistati per zona, cursore
//! sotto il puntatore, trascinamento dei divisori e delle intestazioni dei terminali (scambio,
//! regole in `pane_drag.rs`).

use super::pane_drag::{self, DropAction, PaneDrag, TabHit};
use super::{App, BROWSER_GAP, DIVIDER_SLOP, GAP, MIN_PANE_DIP, MenuCtx, STATUS_H, TAB_H, drop_glue, search};
use crate::boundary::ui::explorer;
use crate::boundary::ui::header::{self, CursorKind, HeaderBtn};
use crate::control::input::{MouseButton, Reply};
use crate::control::workspace;
use crate::entity::layout::{Axis, Layout, PaneId, Rect};
use libghostty_vt::terminal::Mode;

impl App {
    /// Movimento del mouse (pixel fisici): selezione in corso, mouse inoltrato al programma o
    /// movimento normale; poi il tooltip del pulsante sotto il mouse.
    pub(super) fn on_mouse_move_event(&mut self, x: i32, y: i32) -> Reply {
        let (x, y) = self.dip(x, y);
        if self.selecting.is_some() {
            // Selezione col mouse nei pane (src/control/app/selection.rs).
            self.selection_move(x, y);
        } else if self.mouse_forward.is_some() {
            // Mouse inoltrato ai programmi con mouse reporting.
            self.forward_move(x, y);
        } else if self.chat_log_drag(x, y) {
            // Tasto premuto nel registro di una conversazione (src/control/app/chat_log_glue.rs).
        } else {
            self.on_mouse_move(x, y);
        }
        // Tooltip del pulsante sotto il mouse (src/control/app/tooltip.rs).
        self.tooltip_move(x, y);
        Reply::Handled
    }

    pub(super) fn on_mouse_down_event(&mut self, button: MouseButton, x: i32, y: i32, double: bool) -> Reply {
        self.tooltip_hide(true);
        let (x, y) = self.dip(x, y);
        self.on_mouse_down(button, x, y, double);
        Reply::Handled
    }

    pub(super) fn on_mouse_up_event(&mut self, button: MouseButton, x: i32, y: i32) -> Reply {
        let (x, y) = self.dip(x, y);
        self.on_mouse_up(button, x, y);
        Reply::Handled
    }

    /// Mouse catturato perso (Alt+Tab, popup...): chiude il trascinamento in corso.
    pub(super) fn on_capture_lost(&mut self) -> Reply {
        if self.pane_drag_cancel() || self.chat_log_press_cancel() {
        } else if self.selecting.is_some() {
            self.selection_cancel();
        } else if self.left_drag {
            self.left_drag_end();
        } else if self.browser_drag {
            self.browser_drag = false;
            let _ = self.config.save();
            self.relayout();
        } else if self.divider_drag.is_some() {
            // Capture perso (Alt+Tab, popup...): chiude il drag tenendo il ratio corrente.
            self.divider_drag = None;
            self.relayout();
            self.save();
        } else if self.explorer.take_dragged().is_some() {
            self.invalidate();
        } else if let Some(p) = self.conn_page()
            && self.conn_mouse_up(p)
        {
            self.invalidate();
        }
        Reply::Handled
    }

    pub(super) fn on_wheel_event(&mut self, delta: i32, x: i32, y: i32) -> Reply {
        self.tooltip_hide(true);
        let (x, y) = self.dip(x, y);
        self.on_wheel(delta, x, y);
        Reply::Handled
    }

    /// Rotella orizzontale: scorrono di lato l'explorer e i riquadri larghi delle conversazioni; menu,
    /// pannelli e terminali la ignorano.
    pub(super) fn on_hwheel(&mut self, delta: i32, x: i32, y: i32) -> Reply {
        if self.menu.is_none()
            && self.launcher.is_none()
            && self.shortcuts.is_none()
            && self.import_picker.is_none()
            && self.settings.is_none()
            && !self.usage_panel.is_open()
            && !self.env.open
            && !self.browser_errors.is_open()
            && !self.subs.panel.is_open()
        {
            let (x, y) = self.dip(x, y);
            if self.explorer.hwheel(x, y, delta) {
                self.invalidate();
            } else {
                self.chat_log_side_wheel(delta, x, y);
            }
        }
        Reply::Handled
    }

    /// Il mouse esce dalla finestra: via tooltip ed effetti hover.
    pub(super) fn on_mouse_leave(&mut self) -> Reply {
        self.tooltip_leave();
        self.chat_log_hover(None);
        self.chat_hover(None);
        if self.explorer.mouse_leave() {
            self.invalidate();
        }
        if self.header_hover.take().is_some() | self.tab_close_hover.take().is_some() | self.tab_hover.take().is_some() | self.title_hover.take().is_some() {
            self.invalidate();
        }
        if self.link_hover.take().is_some() || self.welcome_leave() {
            self.invalidate();
        }
        if self.settings.is_some() {
            self.settings_hover_reset();
            self.invalidate();
        }
        if self.hint_close_hover {
            self.hint_close_hover = false;
            self.invalidate();
        }
        Reply::Handled
    }

    /// Cursore da mostrare nel punto (pixel fisici).
    pub(super) fn on_query_cursor(&self, x: i32, y: i32) -> Reply {
        let (x, y) = self.dip(x, y);
        Reply::Cursor(self.cursor_at(x, y))
    }

    /// Tasto del mouse premuto: popup Cerca e simboli, poi la tastiera torna ai terminali se il
    /// click cade fuori dall'editor, poi il tasto (centrale, destro, sinistro).
    pub(super) fn on_mouse_down(&mut self, button: MouseButton, x: f32, y: f32, double: bool) {
        // Il suggerimento una tantum è sopra a tutto: il click sul riquadro o sulla «✕» lo
        // chiude sempre, prima di impostazioni, menu, popup e altri pannelli.
        if self.hint_left_down(button, x, y) {
            return;
        }
        // Popup di ricerca nel workspace e Ctrl+Click sui simboli (src/control/app/finder_hooks.rs).
        if self.menu.is_none() && self.finders_mouse_down(button, x, y, double) {
            return;
        }
        // Click fuori da editor/anteprima: la tastiera torna ai terminali, qualunque cosa faccia
        // poi il click (anche se va al programma con mouse reporting, come Claude Code).
        let overlay = self.menu.is_some() || self.launcher.is_some() || self.shortcuts.is_some() || self.import_picker.is_some() || self.settings.is_some() || self.usage_panel.is_open() || self.env.open || self.browser_errors.is_open() || self.subs.panel.is_open() || self.finders_open();
        if button == MouseButton::Left && !overlay && self.explorer.release_if_outside(x, y) {
            if let Some(p) = self.focused() {
                p.focus_event(true);
            }
            self.invalidate();
        }
        match button {
            MouseButton::Middle => self.middle_down(x, y, overlay),
            MouseButton::Right => self.right_down(x, y),
            MouseButton::Left => self.left_down(x, y, double),
        }
    }

    /// Tasto centrale: chiude una tab dei documenti, altrimenti va al programma con mouse reporting.
    fn middle_down(&mut self, x: f32, y: f32, overlay: bool) {
        // Click centrale su una tab dei documenti: la chiude.
        if !overlay && self.explorer.middle_click(x, y) {
            self.relayout();
        } else {
            self.forward_button(x, y, 1, true);
        }
    }

    /// Tasto destro: chiude il popup o pannello aperto, altrimenti menu contestuale.
    fn right_down(&mut self, x: f32, y: f32) {
        if self.import_picker.is_some() {
            self.import_picker = None;
            self.invalidate();
        } else if self.shortcuts.is_some() {
            self.close_shortcuts();
        } else if self.launcher.is_some() {
            self.launcher = None;
            self.invalidate();
        } else if self.menu.is_some() {
            self.menu = None;
            self.invalidate();
        } else if self.env.open {
            self.env_right_click(x, y);
        } else if self.browser_errors.is_open() {
            self.browser_errors.close();
            self.invalidate();
        } else if self.subs.panel.is_open() {
            self.subs.panel.close();
            self.invalidate();
        } else if self.settings.is_none() && !self.usage_panel.is_open() && self.right_button(x, y) {
        } else if self.settings.is_none() && !self.usage_panel.is_open() {
            self.on_right_click(x, y);
        }
    }

    /// Tasto sinistro, per zona: popup e pannelli aperti, doppio click, indicatori della barra
    /// di stato, divisori, infine impostazioni, link, programma con mouse reporting o pane.
    fn left_down(&mut self, x: f32, y: f32, double: bool) {
        if self.left_down_overlay(x, y, double) {
            return;
        }
        if double {
            self.double_click(x, y);
            return;
        }
        if self.left_down_badge(x, y) || self.left_down_divider(x, y) {
            return;
        }
        if self.settings.is_some() {
            self.settings_click(x, y, false);
        } else if self.pane_drag_press(x, y) {
            // Intestazione di un terminale: click e, muovendo, trascinamento per scambiarlo.
        } else if self.mods.ctrl && !self.mods.shift && self.open_link(x, y) {
            // Ctrl+click su un link: apertura, nessuna selezione.
        } else if self.forward_button(x, y, 0, true) {
            // Inoltrato al programma con mouse reporting.
        } else {
            self.on_click(x, y);
            self.selection_press(x, y);
            self.chat_log_press(x, y);
        }
    }

    /// Click sinistro con un popup o un pannello aperto: lo gestisce lui.
    fn left_down_overlay(&mut self, x: f32, y: f32, double: bool) -> bool {
        if self.import_picker_click(x, y) {
        } else if self.shortcuts_click(x, y) {
        } else if self.menu.is_some() {
            self.menu_click(x, y);
        } else if self.env.open {
            self.env_click(x, y, double);
        } else if self.ws_picker.is_some() {
            let ev = self.ws_picker.as_mut().map(|p| p.click(x, y)).unwrap_or(workspace::PickerEvent::None);
            self.picker_event(ev);
        } else if self.launcher.is_some() {
            let bounds = self.client_dip();
            if let Some(ev) = self.launcher.as_mut().map(|l| l.click(x, y, bounds)) {
                self.launcher_event(ev);
            }
        } else if self.search.is_some() && search::Search::close_rect(self.client_dip()).contains(x, y) {
            self.close_search();
        } else if self.usage_panel.is_open() {
            let (w, h) = self.client_dip();
            self.usage_panel.click(w, h, x, y);
            self.invalidate();
        } else if self.browser_errors.is_open() {
            let (w, h) = self.client_dip();
            self.browser_errors.click(w, h, x, y);
            self.invalidate();
        } else if self.subs.panel.is_open() {
            self.sub_panel_click(x, y);
            self.invalidate();
        } else if self.settings.is_none() && self.chat_popup_click(x, y) {
        } else {
            return false;
        }
        true
    }

    /// Doppio click sinistro: bordo della colonna di sinistra, explorer, pulsanti e tab (ignorato),
    /// intestazione (rinomina), impostazioni, programma con mouse reporting o selezione di parola.
    fn double_click(&mut self, x: f32, y: f32) {
        if self.settings.is_none() && self.left_edge().is_some_and(|r| r.contains(x, y)) {
            // Doppio click sul bordo della colonna di sinistra: adatta al nome più lungo.
            self.left_fit();
        } else if self.settings.is_none() && self.explorer.double_click(x, y) {
            self.invalidate();
        } else if self.settings.is_none()
            && (self.header_button_at(x, y).is_some() || self.deck_tab_at(x, y).is_some() || self.tab_item_at(x, y).is_some_and(|(id, c)| c || self.tabs[self.active].parked.contains(&id)))
        {
            // Secondo click rapido su «–»/«×», su una piccola tab o su una tab in
            // background: ignorato, così non chiude (né rimanda indietro) il terminale
            // che ha preso il posto del primo.
        } else if self.settings.is_none() && self.header_at(x, y).is_some() {
            self.on_click(x, y);
            self.begin_rename();
        } else if self.settings.is_some() {
            self.settings_click(x, y, true);
        } else if self.forward_button(x, y, 0, true) {
            // Inoltrato al programma con mouse reporting.
        } else {
            self.on_click(x, y);
            // Doppio click sul testo: selezione di parola (la gesture conta i click).
            self.selection_press(x, y);
            self.chat_log_press(x, y);
            self.chat_log_word(x, y);
        }
    }

    /// Indicatori della barra di stato: aggiornamento, indici, coda
    /// degli invii.
    fn left_down_badge(&mut self, x: f32, y: f32) -> bool {
        if self.settings.is_none() && self.update_badge().is_some_and(|(r, _)| r.contains(x, y)) {
            self.update_click();
            return true;
        }
        self.settings.is_none() && (self.index_badge_click(x, y) || self.upload_click(x, y) || self.upload_strip_click(x, y))
    }

    /// Divisori: bordo della colonna di sinistra, divisore del browser, divisori fra i pane.
    fn left_down_divider(&mut self, x: f32, y: f32) -> bool {
        if self.settings.is_none() && self.menu.is_none() && self.left_edge().is_some_and(|r| r.contains(x, y)) {
            self.left_drag = true;
            self.win.capture_mouse();
            self.invalidate();
            return true;
        }
        if self.settings.is_none() && self.menu.is_none() && self.browser_divider().is_some_and(|d| d.contains(x, y)) {
            self.browser_drag = true;
            self.win.capture_mouse();
            return true;
        }
        self.start_divider_drag(x, y)
    }

    pub(super) fn on_mouse_up(&mut self, button: MouseButton, x: f32, y: f32) {
        if let Some(p) = self.import_picker.as_mut() {
            p.mouse_up();
            return;
        }
        if button == MouseButton::Left && self.env.drag {
            self.env_mouse_up();
            return;
        }
        // Popup Cerca (src/control/app/finder_hooks.rs): fine della selezione nel campo.
        if button == MouseButton::Left && self.finders_mouse_up() {
            return;
        }
        if button == MouseButton::Left
            && let Some(p) = self.conn_page()
        {
            if self.conn_mouse_up(p) {
                self.win.release_mouse();
            }
            return;
        }
        if button == MouseButton::Left && self.pane_drag.is_some() {
            self.pane_drag_release(x, y);
            return;
        }
        if button == MouseButton::Left && self.chat_log_release(x, y) {
            return;
        }
        if button == MouseButton::Left && self.selecting.is_some() {
            self.selection_release(x, y);
        } else if self.mouse_forward.is_some() {
            self.forward_release(x, y);
        } else if button != MouseButton::Left {
        } else if self.left_drag {
            self.win.release_mouse();
            self.left_drag_end();
        } else if self.browser_drag {
            self.browser_drag = false;
            self.win.release_mouse();
            let _ = self.config.save();
            self.relayout();
        } else if self.divider_drag.is_some() {
            self.divider_drag = None;
            self.win.release_mouse();
            self.relayout();
            self.save();
        } else if !self.tree_drop(x, y) {
            // Fine trascinamento nell'editor/explorer (selezione, scrollbar, bordo del pannello).
            match self.explorer.mouse_up() {
                Some(true) => {
                    self.config.editor_width = self.explorer.editor_frac;
                    let _ = self.config.save();
                    self.relayout();
                }
                Some(false) => self.invalidate(),
                None => {}
            }
        }
    }

    /// Fine del trascinamento del bordo della colonna di sinistra: salva la larghezza.
    pub(super) fn left_drag_end(&mut self) {
        self.left_drag = false;
        let _ = self.config.save();
        self.relayout();
    }

    /// Doppio click sul bordo della colonna di sinistra: larghezza del nome più lungo visibile
    /// nell'albero (entro i limiti); se è già così torna a quella predefinita.
    pub(super) fn left_fit(&mut self) {
        let r = &self.renderer;
        let needed = self.explorer.tree_fit_width(&|s| r.etext_width(s));
        let needed = if needed > 0.0 { needed } else { crate::entity::config::DEFAULT_SIDEBAR_W };
        self.config.sidebar_width = workspace::fit_left_w(needed, self.sidebar_w(), self.client_dip().0);
        let _ = self.config.save();
        self.relayout();
    }

    /// Click sinistro (senza popup aperti), per zona: barra consumo, pulsanti in alto,
    /// explorer, barra delle tab, colonna di sinistra, colonna AGENTI, intestazioni dei pane,
    /// pane.
    pub(super) fn on_click(&mut self, x: f32, y: f32) {
        if self.hint_click(x, y) {
            return;
        }
        if self.rename.is_some() && self.header_at(x, y) != self.rename.as_ref().map(|r| r.id) {
            self.commit_rename();
        }
        if self.welcome_click(x, y) {
            return;
        }
        // Barra consumo: click sulla barra apre/fissa il riquadro di dettaglio.
        if self.usage.click(self.usage_strip(), x, y) {
            return;
        }
        // Barra del titolo (src/control/app/titlebar.rs): pulsanti e tab.
        // La riga «Workspace» a sinistra è della colonna (`click_ws_column`).
        if y < TAB_H && !self.ws_label_rect().contains(x, y) {
            self.click_title_bar(x, y);
            return;
        }
        if self.click_explorer(x, y) {
            return;
        }
        if self.click_ws_column(x, y) || self.click_agents(x, y) || self.click_headers(x, y) {
            return;
        }
        if let Some(id) = self.shown().pane_at(self.pane_area(), GAP, x, y) {
            self.set_focus(id);
        }
    }

    /// Explorer, editor e sezione SESSIONI (src/boundary/ui/explorer).
    fn click_explorer(&mut self, x: f32, y: f32) -> bool {
        if !self.explorer.click(x, y) {
            return false;
        }
        self.session_click();
        if let Some((menu, mx, my)) = self.explorer.take_menu() {
            self.open_menu(menu, MenuCtx::ApiForm, mx, my);
        }
        self.relayout();
        true
    }

    /// Colonna di sinistra: «+» e «/» della riga WORKSPACE, ingranaggio e «×» del selettore,
    /// lettera della striscia compressa, selettore.
    fn click_ws_column(&mut self, x: f32, y: f32) -> bool {
        // Pulsante «+» nella riga WORKSPACE: nuovo workspace.
        if self.ws_add_at(x, y) {
            self.ask_new_workspace();
            return true;
        }
        // Pulsante «/» nella riga WORKSPACE (o striscia compressa).
        if self.ws_toggle_at(x, y) {
            self.sidebar.toggle_collapse();
            self.relayout();
            self.save();
            return true;
        }
        // Ingranaggio del selettore: impostazioni del workspace attivo.
        if self.ws_gear_at(x, y) {
            self.open_ws_settings(self.active);
            return true;
        }
        // «×» del selettore: chiude il workspace attivo.
        if self.ws_close_at(x, y) {
            self.close_workspace(self.active);
            return true;
        }
        // Lettera del workspace nella striscia compressa: apre la scelta dei workspace.
        let letter = self.ws_letter_rect();
        if letter.w > 0.0 && letter.contains(x, y) {
            self.toggle_ws_picker();
            return true;
        }
        // Selettore del workspace in cima alla colonna sinistra.
        if self.ws_selector_rect().contains(x, y) {
            self.toggle_ws_picker();
            return true;
        }
        false
    }

    /// Colonna di destra: agenti (in alto) e sezione git (in fondo, gestita da `explorer.click`).
    fn click_agents(&mut self, x: f32, y: f32) -> bool {
        let (cw, _) = self.client_dip();
        if !(self.agents_w() > 0.0 && y >= TAB_H && x >= cw - self.agents_w()) {
            return false;
        }
        let agents = self.sidebar_entries();
        let xl = x - (cw - self.agents_w());
        let shapes = self.agent_shapes(&agents);
        match workspace::agents_hit(self.sidebar, xl, y - TAB_H, &shapes) {
            Some(workspace::SidebarHit::Agent(i)) => self.reveal(agents[i].1),
            Some(workspace::SidebarHit::Fold(i)) => self.toggle_subs(agents[i].1),
            Some(workspace::SidebarHit::Sub(i, j)) => self.open_sub_panel(agents[i].1, j),
            Some(workspace::SidebarHit::SectionAgents) => {
                self.sidebar.agents_folded = !self.sidebar.agents_folded;
                self.save();
            }
            Some(workspace::SidebarHit::Toggle) => {
                self.sidebar.toggle_agents_collapse();
                self.relayout();
                self.save();
            }
            _ => {}
        }
        self.invalidate();
        true
    }

    /// Intestazioni dei pane: «–» in background, «×» chiude, riavvio; piccole tab del riquadro
    /// dei terminali in background.
    fn click_headers(&mut self, x: f32, y: f32) -> bool {
        // Pulsanti dell'intestazione: «–» in background, «×» chiude.
        if let Some((id, btn)) = self.header_button_at(x, y) {
            self.header_hover = None;
            match btn {
                HeaderBtn::Close => self.close_pane(id),
                HeaderBtn::Background => self.background_pane(id),
                HeaderBtn::Restart => self.env_restart_one(id),
                HeaderBtn::Switch => self.header_switch_click(id),
            }
            return true;
        }
        // Piccola tab del riquadro dei terminali in background: passa a quel terminale.
        if let Some(id) = self.deck_tab_at(x, y) {
            self.deck_switch(id);
            return true;
        }
        false
    }

    /// Tasto destro: menu contestuale sull'explorer o sull'intestazione di un pane.
    pub(super) fn on_right_click(&mut self, x: f32, y: f32) {
        if self.session_menu(x, y) {
            return;
        }
        // Explorer del database dei file `.sql`: le voci tornano a `form_menu`.
        if self.explorer.schema_context(x, y) {
            if let Some((menu, mx, my)) = self.explorer.take_menu() {
                self.open_menu(menu, MenuCtx::ApiForm, mx, my);
            }
            return;
        }
        if let Some(target) = self.explorer.context_target(x, y) {
            self.open_menu(explorer::context_menu(&target), MenuCtx::Explorer(target), x, y);
            return;
        }
        // Tab dei documenti dell'editor: Apri a lato, Chiudi (le voci tornano a `form_menu`).
        if let Some((menu, mx, my)) = self.explorer.tab_context_menu(x, y) {
            self.open_menu(menu, MenuCtx::ApiForm, mx, my);
            self.invalidate();
            return;
        }
        // Risultati SQL: copia, esportazioni, viste (le voci tornano a `form_menu`).
        if let Some((menu, mx, my)) = self.explorer.sql_context_menu(x, y) {
            self.open_menu(menu, MenuCtx::ApiForm, mx, my);
            return;
        }
        // Tab della barra in alto: Mostra / Invia in background / Chiudi.
        if let Some((id, _)) = self.tab_item_at(x, y) {
            let tab = &self.tabs[self.active];
            let menu = header::tab_menu(tab.parked.contains(&id), tab.deck == Some(id));
            self.open_menu(menu, MenuCtx::TabItem(id), x, TAB_H);
            return;
        }
        let Some(id) = self.header_at(x, y) else { return };
        if self.rename.is_some() {
            self.commit_rename();
        }
        self.set_focus(id);
        self.open_header_menu(id, x, y);
    }

    /// Divisore sotto il punto (DIP), se visibile e nessun overlay lo copre.
    pub(super) fn divider_at(&self, x: f32, y: f32) -> Option<crate::entity::layout::Divider> {
        if self.menu.is_some() || self.settings.is_some() || y < TAB_H || x < self.sidebar_w() {
            return None;
        }
        self.shown().divider_at(self.pane_area(), GAP, DIVIDER_SLOP, x, y)
    }

    /// Inizio trascinamento di un divisore: cattura il mouse. Restituisce true se preso.
    pub(super) fn start_divider_drag(&mut self, x: f32, y: f32) -> bool {
        if self.explorer.cursor_at(x, y) == Some(CursorKind::SizeWE) {
            return false;
        }
        let Some(d) = self.divider_at(x, y) else { return false };
        if self.rename.is_some() {
            self.commit_rename();
        }
        self.divider_drag = Some(d);
        self.win.capture_mouse();
        true
    }

    /// Aggiorna il ratio dello split trascinato; `relayout` ridimensiona i PTY solo se la
    /// griglia del pane cambia davvero.
    pub(super) fn drag_divider(&mut self, x: f32, y: f32) {
        let Some(d) = self.divider_drag.clone() else { return };
        let r = Layout::drag_ratio(&d, GAP, MIN_PANE_DIP, x, y);
        self.tabs[self.active].layout.set_ratio(&d.path, r);
        self.relayout();
    }

    /// Pressione sull'intestazione di un terminale (non sui suoi pulsanti né sulle piccole tab del
    /// riquadro dei terminali in background): il click di sempre (focus, fine della rinomina di
    /// un altro) e il trascinamento in attesa della soglia, con il mouse catturato. False se il
    /// punto non è su un'intestazione.
    fn pane_drag_press(&mut self, x: f32, y: f32) -> bool {
        let Some(id) = self.header_at(x, y) else { return false };
        if self.header_button_at(x, y).is_some() || self.deck_tab_at(x, y).is_some() {
            return false;
        }
        self.on_click(x, y);
        // Il click è arrivato all'intestazione (il terminale ha il focus: nessun popup o pannello
        // sopra l'ha preso) e non è nel campo della rinomina.
        if self.tabs[self.active].layout.focus == id && self.rename.as_ref().is_none_or(|r| r.id != id) {
            self.pane_drag = Some(PaneDrag::press(id, x, y));
            self.win.capture_mouse();
        }
        true
    }

    /// Terminali visibili nella pagina con i loro riquadri: le destinazioni del trascinamento.
    fn pane_drag_rects(&self) -> Vec<(PaneId, Rect)> {
        self.shown().rects(self.pane_area(), GAP).into_iter().filter(|(id, _)| self.panes.contains_key(id)).collect()
    }

    /// Tab visibili della barra in alto (solo terminali; quelle dei documenti non sono qui), con
    /// l'indicazione se il terminale è in background: le destinazioni del trascinamento in barra.
    fn pane_drag_tabs(&self) -> Vec<(TabHit, Rect)> {
        let parked = &self.tabs[self.active].parked;
        self.tab_bar()
            .tabs
            .into_iter()
            .map(|(id, _, r)| (TabHit { id, background: parked.contains(&id) }, r))
            .collect()
    }

    /// Il trascinamento può partire: almeno due terminali nella pagina, nessuno in zoom (anche
    /// quello implicito del browser aperto).
    fn pane_drag_can_start(&self) -> bool {
        let shown = self.shown();
        pane_drag::can_start(shown.zoomed, shown.panes().iter().filter(|p| self.panes.contains_key(p)).count())
    }

    /// Movimento con l'intestazione premuta: oltre la soglia parte il trascinamento (cursore di
    /// spostamento), poi destinazione ed etichetta seguono il mouse.
    fn pane_drag_move(&mut self, x: f32, y: f32) {
        let (can, rects, tabs) = (self.pane_drag_can_start(), self.pane_drag_rects(), self.pane_drag_tabs());
        let Some(mut d) = self.pane_drag.take() else { return };
        let (was, id) = (d.active, d.id);
        let redraw = d.moved(x, y, can, &rects, &tabs, &|target, side| self.move_preview(id, target, side).is_some());
        self.pane_drag = Some(d);
        if redraw {
            if !was {
                self.header_hover = None;
                self.win.show_cursor(CursorKind::Move);
            }
            self.invalidate();
        }
    }

    /// Rilascio: se il trascinamento era partito e il mouse è su un altro terminale della pagina,
    /// al centro (o sulla sua tab) i due si scambiano e vicino a un bordo il trascinato si mette
    /// da quel lato; su una tab in background il trascinato va in
    /// background al suo posto e il terminale della tab prende il suo riquadro, col focus.
    /// Altrimenti non succede nulla.
    fn pane_drag_release(&mut self, x: f32, y: f32) {
        let (rects, tabs) = (self.pane_drag_rects(), self.pane_drag_tabs());
        let Some(mut d) = self.pane_drag.take() else { return };
        self.win.release_mouse();
        if !d.active {
            return;
        }
        let id = d.id;
        d.moved(x, y, true, &rects, &tabs, &|target, side| self.move_preview(id, target, side).is_some());
        match d.release() {
            Some(DropAction::SwapPane(a, b)) => self.swap_panes(a, b),
            Some(DropAction::MovePane { dragged, target, side }) => self.move_pane(dragged, target, side),
            Some(DropAction::BackgroundTab { dragged, tab }) => self.swap_pane_with(dragged, tab),
            None => {}
        }
        self.win.show_cursor(self.cursor_at(x, y));
        self.invalidate();
    }

    /// Annulla il trascinamento di un'intestazione (`Esc`, mouse catturato perso). True se
    /// c'era.
    pub(super) fn pane_drag_cancel(&mut self) -> bool {
        let Some(d) = self.pane_drag.take() else { return false };
        self.win.release_mouse();
        if d.active {
            self.win.show_cursor(CursorKind::Arrow);
            self.invalidate();
        }
        true
    }

    /// Movimento del mouse, per zona: menu e «$env», trascinamenti in corso, popup, effetti hover
    /// della colonna di sinistra e delle intestazioni, explorer, link sotto il puntatore.
    pub(super) fn on_mouse_move(&mut self, x: f32, y: f32) {
        self.win.track_mouse_leave();
        // Il suggerimento sta sopra a tutto: l'hover sulla sua «✕» si aggiorna sempre.
        self.hint_hover_move(x, y);
        if self.import_picker.is_some() {
            self.import_picker_move(x, y);
            return;
        }
        self.settings_hover_update(x, y);
        if self.shortcuts.is_some() {
            return;
        }
        if self.move_menu(x, y) || self.move_drags(x, y) || self.move_popups(x, y) {
            // Il mouse è di ciò che sta sopra: sotto non resta acceso niente.
            self.chat_log_hover(None);
            self.chat_hover(None);
            return;
        }
        self.move_hovers(x, y);
        // Conversazioni: il registro e, sotto, coda e campo.
        self.chat_log_hover(Some((x, y)));
        self.chat_hover(Some((x, y)));
        // Editor/explorer (src/boundary/ui/explorer): selezione e trascinamenti, effetti hover.
        if self.settings.is_none() {
            match self.explorer.mouse_move(x, y) {
                Some(true) => self.relayout(),
                Some(false) => self.invalidate(),
                None => {}
            }
        }
        if self.explorer.dragging().is_some() {
            self.tree_drag_out(x, y);
            return;
        }
        // Link sotto il puntatore (sottolineato e cursore a manina).
        self.update_link_hover(x, y);
    }

    /// Menu a comparsa e popover «$env» aperti: il movimento è loro.
    fn move_menu(&mut self, x: f32, y: f32) -> bool {
        if let Some((m, _)) = self.menu.as_mut() {
            if m.mouse_move(x, y) {
                self.invalidate();
            }
            if self.link_hover.take().is_some() {
                self.invalidate();
            }
            return true;
        }
        if self.env.open {
            self.env_mouse_move(x, y);
            return true;
        }
        false
    }

    /// Trascinamenti: divisore fra pane, campi dell'editor delle connessioni, bordo della
    /// colonna di sinistra (anche solo l'evidenziazione), divisore del browser.
    fn move_drags(&mut self, x: f32, y: f32) -> bool {
        if self.pane_drag.is_some() {
            self.pane_drag_move(x, y);
            return true;
        }
        if self.divider_drag.is_some() {
            self.drag_divider(x, y);
            return true;
        }
        // Editor delle connessioni: hover e trascinamento nei campi.
        if let Some(p) = self.conn_page() {
            self.conn_mouse_move(p, x, y);
            return true;
        }
        if self.left_drag {
            let w = workspace::clamp_left_w(x, self.client_dip().0);
            if (w - self.config.sidebar_width).abs() >= 0.5 {
                self.config.sidebar_width = w;
                self.relayout();
            }
            return true;
        }
        let edge_hover = self.settings.is_none() && self.left_edge().is_some_and(|r| r.contains(x, y));
        if edge_hover != self.left_edge_hover {
            self.left_edge_hover = edge_hover;
            self.invalidate();
        }
        if self.browser_drag {
            let right = self.client_dip().0 - self.agents_w();
            let avail = (right - self.sidebar_w()).max(1.0);
            self.config.browser_width = ((right - x - BROWSER_GAP / 2.0) / avail).clamp(0.15, 0.85);
            self.relayout();
            return true;
        }
        false
    }

    /// Popup Cerca, launcher e scelta del workspace.
    fn move_popups(&mut self, x: f32, y: f32) -> bool {
        if self.finders_mouse_move(x, y) {
            if self.link_hover.take().is_some() {
                self.invalidate();
            }
            return true;
        }
        if self.launcher.is_some() {
            let bounds = self.client_dip();
            if self.launcher.as_mut().is_some_and(|l| l.mouse_move(x, y, bounds)) {
                self.invalidate();
            }
            if self.link_hover.take().is_some() {
                self.invalidate();
            }
            return true;
        }
        if let Some(p) = self.ws_picker.as_mut() {
            if p.mouse_move(x, y) {
                self.invalidate();
            }
            return true;
        }
        false
    }

    /// Effetti hover: selettore, «+», «×» e ingranaggio della colonna di sinistra; «–»/«×» nelle
    /// intestazioni e «×» nelle tab.
    fn move_hovers(&mut self, x: f32, y: f32) {
        if self.settings.is_none() && self.welcome_mouse_move(x, y) {
            self.invalidate();
        }
        let sel_hover = self.ws_selector_rect().contains(x, y);
        let (add_hover, close_hover, gear_hover) = (self.ws_add_at(x, y), self.ws_close_at(x, y), self.ws_gear_at(x, y));
        if (sel_hover, add_hover, close_hover, gear_hover) != (self.ws_sel_hover, self.ws_add_hover, self.ws_close_hover, self.ws_gear_hover) {
            self.ws_sel_hover = sel_hover;
            self.ws_add_hover = add_hover;
            self.ws_close_hover = close_hover;
            self.ws_gear_hover = gear_hover;
            self.invalidate();
        }
        // «–»/«×» nelle intestazioni e «×» nelle tab: evidenziati sotto il puntatore.
        let hh = if self.settings.is_none() { self.header_button_at(x, y) } else { None };
        let tab = if self.settings.is_none() { self.tab_item_at(x, y) } else { None };
        let th = tab.filter(|(_, c)| *c).map(|(id, _)| id);
        let tab = tab.map(|(id, _)| id);
        // Pulsanti della barra del titolo (src/control/app/titlebar.rs).
        let tb = if self.settings.is_none() { self.title_btn_at(x, y) } else { None };
        if (hh, th, tab, tb) != (self.header_hover, self.tab_close_hover, self.tab_hover, self.title_hover) {
            self.header_hover = hh;
            self.tab_close_hover = th;
            self.tab_hover = tab;
            self.title_hover = tb;
            self.invalidate();
        }
    }

    /// Aggancio per gli altri moduli (explorer a destra, barra consumo in basso): restituire
    /// `Some(cursore)` per le proprie aree; `None` lascia decidere al hit-test generale.
    pub(super) fn external_cursor_at(&self, x: f32, y: f32) -> Option<CursorKind> {
        // Menu a comparsa aperto: freccia ovunque.
        if self.menu.is_some() || self.usage_panel.is_open() || self.launcher.is_some() || self.shortcuts.is_some() || self.import_picker.is_some() || self.browser_errors.is_open() || self.subs.panel.is_open() {
            return Some(CursorKind::Arrow);
        }
        if let Some(c) = self.finders_cursor(x, y) {
            return Some(c);
        }
        // Schermata di primo avvio: manina sui pulsanti.
        if self.settings.is_none() && self.welcome_cursor_at(x, y) {
            return Some(CursorKind::Hand);
        }
        // Popover «$env»: le sue zone; fuori freccia (il click lo chiude), sul pulsante manina.
        if self.env.open {
            if self.env_button_rect().contains(x, y) {
                return Some(CursorKind::Hand);
            }
            return Some(self.env_cursor(x, y).unwrap_or(CursorKind::Arrow));
        }
        if self.settings.is_none() && self.env_button_rect().contains(x, y) {
            return Some(CursorKind::Hand);
        }
        if let Some(p) = &self.ws_picker {
            return Some(if p.over_row(x, y) { CursorKind::Hand } else { CursorKind::Arrow });
        }
        if let Some(p) = self.conn_page() {
            return Some(self.conn_cursor(p, x, y));
        }
        if self.left_drag || (self.settings.is_none() && self.left_edge().is_some_and(|r| r.contains(x, y))) {
            return Some(CursorKind::SizeWE);
        }
        if self.settings.is_none() && (self.ws_selector_rect().contains(x, y) || self.ws_toggle_at(x, y) || self.ws_add_at(x, y)) {
            return Some(CursorKind::Hand);
        }
        // «–»/«×» nelle intestazioni e piccole tab del riquadro dei terminali in background.
        if self.settings.is_none() && (self.header_button_at(x, y).is_some() || self.deck_tab_at(x, y).is_some()) {
            return Some(CursorKind::Hand);
        }
        // Pulsanti della barra del titolo.
        if self.settings.is_none() && self.title_btn_at(x, y).is_some() {
            return Some(CursorKind::Hand);
        }
        if self.settings.is_none() && self.usage.hover(self.usage_strip(), x, y) {
            return Some(CursorKind::Arrow);
        }
        if self.settings.is_none() && y >= TAB_H && self.agents_w() > 0.0 {
            let (cw, _) = self.client_dip();
            if x >= cw - self.agents_w() {
                // La sezione MODIFICHE in fondo alla colonna usa il cursore dell'explorer
                // (manina sulle righe cliccabili, come l'albero).
                if self.explorer.git_rect().contains(x, y)
                    && let Some(c) = self.explorer.cursor_at(x, y)
                {
                    return Some(c);
                }
                let shapes = self.agent_shapes(&self.sidebar_entries());
                let hit = workspace::agents_hit(self.sidebar, x - (cw - self.agents_w()), y - TAB_H, &shapes);
                return Some(if hit.is_some() { CursorKind::Hand } else { CursorKind::Arrow });
            }
        }
        if self.settings.is_none()
            && let Some(c) = self.explorer.cursor_at(x, y)
        {
            return Some(c);
        }
        if self.browser_drag || (self.settings.is_none() && self.browser_divider().is_some_and(|d| d.contains(x, y))) {
            return Some(CursorKind::SizeWE);
        }
        None
    }

    pub(super) fn cursor_at(&self, x: f32, y: f32) -> CursorKind {
        // Manina sul riquadro e sulla «✕» del suggerimento, anche sopra altri overlay.
        if self.hint_view().is_some_and(|b| b.rect.contains(x, y)) {
            return CursorKind::Hand;
        }
        if self.pane_drag.as_ref().is_some_and(|d| d.active) {
            return CursorKind::Move;
        }
        if let Some(k) = self.external_cursor_at(x, y) {
            return k;
        }
        if let Some(d) = self.divider_drag.clone().or_else(|| self.divider_at(x, y)) {
            return if d.axis == Axis::Vertical { CursorKind::SizeWE } else { CursorKind::SizeNS };
        }
        // Manina sul link sotto il puntatore.
        if let Some(h) = self.link_hover.as_ref()
            && self.link_cell(x, y).is_some_and(|(id, _)| id == h.pane)
        {
            return CursorKind::Hand;
        }
        if self.settings.is_none()
            && (self.update_badge().is_some_and(|(r, _)| r.contains(x, y))
                || self.upload_rect().is_some_and(|(r, s)| (s.finished || x >= r.x + r.w - drop_glue::CLEAR_W) && r.contains(x, y))
                || self.index_badge_hit(x, y))
        {
            return CursorKind::Hand;
        }
        if let Some(k) = self.chat_log_cursor(x, y).or_else(|| self.chat_cursor(x, y)) {
            return k;
        }
        let (_, h) = self.client_dip();
        let bar = self.tab_bar();
        let f = self.title_fixed();
        let tab_rects: Vec<Rect> = bar.tabs.iter().map(|(_, _, r)| *r).chain(bar.more.map(|(r, _)| r)).collect();
        let plus = Some(Rect::new(bar.plus.x, bar.plus.y, bar.menu.x + bar.menu.w - bar.plus.x, bar.plus.h));
        let panes: Vec<(PaneId, Rect)> = self.shown().rects(self.pane_area(), GAP).into_iter().filter(|(id, _)| self.panes.contains_key(id)).collect();
        let ctx = header::HitCtx {
            settings_open: self.settings.is_some(),
            tab_h: TAB_H,
            status_top: h - STATUS_H,
            tab_rects: &tab_rects,
            plus,
            // Pulsanti dell'app, da «$env» a impostazioni.
            gear: Rect::new(f.env.x, f.env.y, f.settings.x + f.settings.w - f.env.x, f.env.h),
            panes: &panes,
        };
        header::cursor_kind(&ctx, x, y)
    }

    /// Rotella: scrollback, eventi mouse all'app, o frecce in alternate screen.
    pub(super) fn on_wheel(&mut self, delta: i32, x: f32, y: f32) {
        if self.import_picker.is_some() {
            self.import_picker_wheel(delta);
            return;
        }
        if self.shortcuts_wheel(delta) {
            return;
        }
        if let Some((m, _)) = self.menu.as_mut() {
            // Le liste lunghe (es. i temi) scorrono.
            if m.wheel(x, y, delta) {
                self.invalidate();
            }
            return;
        }
        if self.finders_wheel(delta) {
            return;
        }
        if let Some(l) = self.launcher.as_mut() {
            l.wheel(delta);
            self.invalidate();
            return;
        }
        if self.settings.is_some() {
            if let Some(p) = self.conn_page() {
                self.conn_wheel(p, x, y, delta);
            }
            return;
        }
        if self.env.open {
            self.env_wheel(delta);
            return;
        }
        if self.usage_panel.is_open() {
            self.usage_panel.wheel(delta);
            self.invalidate();
            return;
        }
        if self.browser_errors.is_open() {
            self.browser_errors.wheel(delta);
            self.invalidate();
            return;
        }
        if self.subs.panel.is_open() {
            return;
        }
        if self.explorer.wheel(x, y, delta) {
            self.invalidate();
            return;
        }
        let area = self.pane_area();
        let layout = self.shown().into_owned();
        let Some(id) = layout.pane_at(area, GAP, x, y).or(Some(layout.focus)) else { return };
        let rect = layout.rects(area, GAP).into_iter().find(|(p, _)| *p == id).map(|(_, r)| r);
        let (cw, ch) = (self.renderer.cell_w, self.renderer.cell_h);
        if self.chat_input_wheel(id, x, y, delta) || self.chat_wheel(id, delta, x, y) {
            return;
        }
        let Some(p) = self.panes.get_mut(&id).and_then(|p| p.term_mut()) else { return };
        let lines = (delta.abs() / 40).max(1) as usize; // 120 = 3 righe
        let up = delta > 0;

        if p.vt.terminal().is_mouse_tracking().unwrap_or(false) {
            // Evento rotella all'applicazione (bottoni 64/65).
            let (col, row) = rect.map_or((1, 1), |r| {
                let g = header::term_rect(r);
                (((x - g.x) / cw).floor().max(0.0) as u32 + 1, ((y - g.y) / ch).floor().max(0.0) as u32 + 1)
            });
            let button = if up { 64 } else { 65 };
            let mut bytes = Vec::new();
            for _ in 0..lines {
                if p.vt.mode(Mode::SGR_MOUSE) {
                    bytes.extend_from_slice(format!("\x1b[<{button};{col};{row}M").as_bytes());
                } else {
                    bytes.extend_from_slice(&[0x1b, b'[', b'M', 32 + button as u8, (32 + col.min(223)) as u8, (32 + row.min(223)) as u8]);
                }
            }
            p.write(&bytes);
        } else if p.vt.is_alt_screen() {
            // less, man, ecc.: la rotella diventa frecce (come "alternate scroll" di xterm).
            let seq: &[u8] = match (up, p.vt.mode(Mode::DECCKM)) {
                (true, true) => b"\x1bOA",
                (true, false) => b"\x1b[A",
                (false, true) => b"\x1bOB",
                (false, false) => b"\x1b[B",
            };
            p.write(&seq.repeat(lines));
        } else {
            p.vt.scroll(if up { -(lines as isize) } else { lines as isize });
            p.vt.refresh();
            self.invalidate();
        }
    }
}
