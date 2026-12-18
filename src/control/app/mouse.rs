//! Mouse: pressione, rilascio e movimento, click e tasto destro per zona, rotella, forma del
//! cursore, divisori fra i pane e bordo della colonna di sinistra.

use super::{App, BROWSER_GAP, DIVIDER_SLOP, GAP, MENU_W, MIN_PANE_DIP, MenuCtx, PLUS_W, STATUS_H, TAB_H, drop_glue, search};
use crate::boundary::ui::explorer;
use crate::boundary::ui::header::{self, CursorKind, HeaderBtn};
use crate::control::input::MouseButton;
use crate::control::workspace::{self, Program};
use crate::entity::layout::{Axis, Layout, PaneId, Rect};
use libghostty_vt::terminal::Mode;

impl App {
    pub(super) fn on_mouse_down(&mut self, button: MouseButton, x: f32, y: f32, double: bool) {
        // Popup di ricerca nel workspace e Ctrl+Click sui simboli (src/control/app/finder_hooks.rs).
        if self.menu.is_none() && self.finders_mouse_down(button, x, y, double) {
            return;
        }
        // Click fuori da editor/anteprima: la tastiera torna ai terminali, qualunque cosa faccia
        // poi il click (anche se va al programma con mouse reporting, come Claude Code).
        let overlay = self.menu.is_some() || self.launcher.is_some() || self.settings.is_some() || self.usage_panel.is_open() || self.env.open || self.browser_errors.is_open() || self.subs.panel.is_open() || self.finders_open();
        if button == MouseButton::Left && !overlay && self.explorer.release_if_outside(x, y) {
            if let Some(p) = self.focused() {
                p.focus_event(true);
            }
            self.invalidate();
        }
        match button {
            MouseButton::Middle => {
                // Click centrale su una tab dei documenti: la chiude.
                if !overlay && self.explorer.middle_click(x, y) {
                    self.relayout();
                } else {
                    self.forward_button(x, y, 1, true);
                }
            }
            MouseButton::Right => {
                if self.launcher.is_some() {
                    self.launcher = None;
                    self.invalidate();
                } else if self.menu.is_some() {
                    self.menu = None;
                    self.invalidate();
                } else if self.env.open {
                    self.env_close();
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
            MouseButton::Left if self.menu.is_some() => self.menu_click(x, y),
            MouseButton::Left if self.env.open => self.env_click(x, y),
            MouseButton::Left if self.ws_picker.is_some() => {
                let ev = self.ws_picker.as_mut().map(|p| p.click(x, y)).unwrap_or(workspace::PickerEvent::None);
                self.picker_event(ev);
            }
            MouseButton::Left if self.launcher.is_some() => {
                let bounds = self.client_dip();
                if let Some(ev) = self.launcher.as_mut().map(|l| l.click(x, y, bounds)) {
                    self.launcher_event(ev);
                }
            }
            MouseButton::Left
                if self.search.is_some() && search::Search::close_rect(self.client_dip()).contains(x, y) =>
            {
                self.close_search();
            }
            MouseButton::Left if self.usage_panel.is_open() => {
                let (w, h) = self.client_dip();
                self.usage_panel.click(w, h, x, y);
                self.invalidate();
            }
            MouseButton::Left if self.browser_errors.is_open() => {
                let (w, h) = self.client_dip();
                self.browser_errors.click(w, h, x, y);
                self.invalidate();
            }
            MouseButton::Left if self.subs.panel.is_open() => {
                self.sub_panel_click(x, y);
                self.invalidate();
            }
            MouseButton::Left if double => {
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
                }
            }
            MouseButton::Left if self.settings.is_none() && self.update_badge().is_some_and(|(r, _)| r.contains(x, y)) => self.update_click(),
            MouseButton::Left if self.settings.is_none() && self.index_badge_click(x, y) => {}
            MouseButton::Left if self.settings.is_none() && (self.upload_click(x, y) || self.upload_strip_click(x, y)) => {}
            MouseButton::Left => {
                if self.settings.is_none() && self.menu.is_none() && self.left_edge().is_some_and(|r| r.contains(x, y)) {
                    self.left_drag = true;
                    self.win.capture_mouse();
                    self.invalidate();
                    return;
                }
                if self.settings.is_none() && self.menu.is_none() && self.browser_divider().is_some_and(|d| d.contains(x, y)) {
                    self.browser_drag = true;
                    self.win.capture_mouse();
                    return;
                }
                if self.start_divider_drag(x, y) {
                    return;
                }
                if self.settings.is_some() {
                    self.settings_click(x, y, false);
                } else if self.mods.ctrl && !self.mods.shift && self.open_link(x, y) {
                    // Ctrl+click su un link: apertura, nessuna selezione.
                } else if self.forward_button(x, y, 0, true) {
                    // Inoltrato al programma con mouse reporting.
                } else {
                    self.on_click(x, y);
                    self.selection_press(x, y);
                }
            }
        }
    }

    pub(super) fn on_mouse_up(&mut self, button: MouseButton, x: f32, y: f32) {
        // Popup Cerca (src/control/app/finder_hooks.rs): fine della selezione nel campo.
        if button == MouseButton::Left && self.finders_mouse_up() {
            return;
        }
        if button == MouseButton::Left
            && let Some(p) = self.conn_page()
        {
            self.conn_mouse_up(p);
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

    pub(super) fn on_click(&mut self, x: f32, y: f32) {
        if self.rename.is_some() && self.header_at(x, y) != self.rename.as_ref().map(|r| r.id) {
            self.commit_rename();
        }
        // Barra consumo: click sulla barra apre/fissa il riquadro di dettaglio.
        if self.usage.click(self.usage_strip(), x, y) {
            return;
        }
        if y < TAB_H && x > self.client_dip().0 - 34.0 {
            self.open_settings();
            return;
        }
        if y < TAB_H && x > self.client_dip().0 - 60.0 {
            self.open_tools_menu();
            return;
        }
        if y < TAB_H && x > self.client_dip().0 - 86.0 {
            self.toggle_explorer();
            return;
        }
        if y < TAB_H && x > self.client_dip().0 - 112.0 {
            self.usage_panel.open();
            self.invalidate();
            return;
        }
        // Pulsante «$env»: popover delle variabili degli agenti.
        if self.env_button_rect().contains(x, y) {
            self.env_toggle();
            return;
        }
        if self.explorer.click(x, y) {
            self.session_click();
            if let Some((menu, mx, my)) = self.explorer.take_menu() {
                self.open_menu(menu, MenuCtx::ApiForm, mx, my);
            }
            self.relayout();
            return;
        }
        if y < TAB_H {
            let bar = self.tab_bar();
            if let Some((id, on_close)) = self.tab_item_at(x, y) {
                if on_close {
                    // «×» della tab: chiude il terminale (conferma se l'agente lavora).
                    self.close_pane(id);
                } else if self.tabs[self.active].parked.contains(&id) {
                    // Terminale in background: prende il posto di quello con il focus.
                    self.swap_pane(id);
                } else {
                    // Tab di un terminale: prende il focus (con il browser aperto va accanto al browser).
                    self.set_focus(id);
                    self.save();
                }
            } else if let Some((r, _)) = bar.more.filter(|(r, _)| r.contains(x, y)) {
                self.tabs_menu(r.x, TAB_H);
            } else {
                let end = bar.end;
                if x > end && x < end + PLUS_W {
                    self.new_shell(Program::Shell);
                } else if x >= end + PLUS_W && x < end + PLUS_W + MENU_W {
                    self.plus_menu(end + PLUS_W, TAB_H);
                }
            }
            return;
        }
        // Pulsante «+» nella riga WORKSPACE: nuovo workspace.
        if self.ws_add_at(x, y) {
            self.ask_new_workspace();
            return;
        }
        // Pulsante «/» nella riga WORKSPACE (o striscia compressa).
        if self.ws_toggle_at(x, y) {
            self.sidebar.toggle_collapse();
            self.relayout();
            self.save();
            return;
        }
        // Ingranaggio del selettore: impostazioni del workspace attivo.
        if self.ws_gear_at(x, y) {
            self.open_ws_settings(self.active);
            return;
        }
        // «×» del selettore: chiude il workspace attivo.
        if self.ws_close_at(x, y) {
            self.close_workspace(self.active);
            return;
        }
        // Lettera del workspace nella striscia compressa: apre la scelta dei workspace.
        let letter = self.ws_letter_rect();
        if letter.w > 0.0 && letter.contains(x, y) {
            self.toggle_ws_picker();
            return;
        }
        // Selettore del workspace in cima alla colonna sinistra.
        if self.ws_selector_rect().contains(x, y) {
            self.toggle_ws_picker();
            return;
        }
        // Colonna di destra: agenti (in alto) e sezione git (in fondo, gestita da `explorer.click`).
        let (cw, _) = self.client_dip();
        if self.agents_w() > 0.0 && y >= TAB_H && x >= cw - self.agents_w() {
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
            return;
        }
        // Pulsanti dell'intestazione: «–» in background, «×» chiude.
        if let Some((id, btn)) = self.header_button_at(x, y) {
            self.header_hover = None;
            match btn {
                HeaderBtn::Close => self.close_pane(id),
                HeaderBtn::Background => self.background_pane(id),
                HeaderBtn::Restart => self.env_restart_one(id),
            }
            return;
        }
        // Piccola tab del riquadro dei terminali in background: passa a quel terminale.
        if let Some(id) = self.deck_tab_at(x, y) {
            self.deck_switch(id);
            return;
        }
        if let Some(id) = self.shown().pane_at(self.pane_area(), GAP, x, y) {
            self.set_focus(id);
        }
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
        let tab = &self.tabs[self.active];
        let deck_ok = tab.deck.is_none() && tab.parked.iter().any(|p| self.panes.contains_key(p));
        self.open_menu(header::menu(deck_ok), MenuCtx::Header, x, y);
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

    pub(super) fn on_mouse_move(&mut self, x: f32, y: f32) {
        self.win.track_mouse_leave();
        if let Some((m, _)) = self.menu.as_mut() {
            if m.mouse_move(x, y) {
                self.invalidate();
            }
            if self.link_hover.take().is_some() {
                self.invalidate();
            }
            return;
        }
        if self.env.open {
            self.env_mouse_move(x, y);
            return;
        }
        if self.divider_drag.is_some() {
            self.drag_divider(x, y);
            return;
        }
        // Editor delle connessioni: hover e trascinamento nei campi.
        if let Some(p) = self.conn_page() {
            self.conn_mouse_move(p, x, y);
            return;
        }
        if self.left_drag {
            let w = workspace::clamp_left_w(x, self.client_dip().0);
            if (w - self.config.sidebar_width).abs() >= 0.5 {
                self.config.sidebar_width = w;
                self.relayout();
            }
            return;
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
            return;
        }
        if self.finders_mouse_move(x, y) {
            if self.link_hover.take().is_some() {
                self.invalidate();
            }
            return;
        }
        if self.launcher.is_some() {
            let bounds = self.client_dip();
            if self.launcher.as_mut().is_some_and(|l| l.mouse_move(x, y, bounds)) {
                self.invalidate();
            }
            if self.link_hover.take().is_some() {
                self.invalidate();
            }
            return;
        }
        if let Some(p) = self.ws_picker.as_mut() {
            if p.mouse_move(x, y) {
                self.invalidate();
            }
            return;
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
        let th = self.tab_item_at(x, y).filter(|(_, c)| *c).map(|(id, _)| id);
        if (hh, th) != (self.header_hover, self.tab_close_hover) {
            self.header_hover = hh;
            self.tab_close_hover = th;
            self.invalidate();
        }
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

    /// Aggancio per gli altri moduli (explorer a destra, barra consumo in basso): restituire
    /// `Some(cursore)` per le proprie aree; `None` lascia decidere al hit-test generale.
    pub(super) fn external_cursor_at(&self, x: f32, y: f32) -> Option<CursorKind> {
        // Menu a comparsa aperto: freccia ovunque.
        if self.menu.is_some() || self.usage_panel.is_open() || self.launcher.is_some() || self.browser_errors.is_open() || self.subs.panel.is_open() {
            return Some(CursorKind::Arrow);
        }
        if let Some(c) = self.finders_cursor(x, y) {
            return Some(c);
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
        // Pulsante ◔ del pannello consumo (a sinistra di ☰).
        let cw = self.client_dip().0;
        if self.settings.is_none() && y < TAB_H && x > cw - 112.0 && x <= cw - 34.0 {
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
        let (w, h) = self.client_dip();
        let bar = self.tab_bar();
        let tab_rects: Vec<Rect> = bar.tabs.iter().map(|(_, _, r)| *r).chain(bar.more.map(|(r, _)| r)).collect();
        let plus = Some(Rect::new(bar.end, 0.0, PLUS_W + MENU_W, TAB_H));
        let panes: Vec<(PaneId, Rect)> = self.shown().rects(self.pane_area(), GAP).into_iter().filter(|(id, _)| self.panes.contains_key(id)).collect();
        let ctx = header::HitCtx {
            settings_open: self.settings.is_some(),
            tab_h: TAB_H,
            status_top: h - STATUS_H,
            tab_rects: &tab_rects,
            plus,
            gear: Rect::new(w - 34.0, 0.0, 34.0, TAB_H),
            panes: &panes,
        };
        header::cursor_kind(&ctx, x, y)
    }

    /// Rotella: scrollback, eventi mouse all'app, o frecce in alternate screen.
    pub(super) fn on_wheel(&mut self, delta: i32, x: f32, y: f32) {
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
        let Some(p) = self.panes.get_mut(&id) else { return };
        let lines = (delta.abs() / 40).max(1) as usize; // 120 = 3 righe
        let up = delta > 0;

        if p.vt.terminal().is_mouse_tracking().unwrap_or(false) {
            // Evento rotella all'applicazione (bottoni 64/65).
            let (col, row) = rect.map_or((1, 1), |r| {
                (((x - r.x - 2.0) / cw).floor().max(0.0) as u32 + 1, ((y - header::body_rect(r).y - 1.0) / ch).floor().max(0.0) as u32 + 1)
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
