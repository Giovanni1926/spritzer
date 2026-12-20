//! Disegno della finestra principale: barra delle tab, colonna di sinistra, pane, colonna AGENTI,
//! barra di stato, pannelli e menu sopra tutto.
//!
//! `paint` prepara prima tutto ciò che serve (in viste per zona, nello stesso ordine di sempre
//! rispetto alle sincronizzazioni che cambiano lo stato), poi disegna le zone una dopo l'altra:
//! colonna di sinistra, barra delle tab, colonna AGENTI, pane, explorer, barra di stato, pulsanti
//! in alto, pannelli e infine popup e menu sopra tutto.

use super::file_finder_glue::FileFinderUi;
use super::geometry::TabBar;
use super::ime::Composition;
use super::links::LinkHover;
use super::symbol_glue::SymbolUi;
use super::text_finder_glue::TextFinderUi;
use super::{App, GAP, MENU_W, PLUS_W, PaneState, SETTINGS_PAGES, SETTINGS_PAGE_WORKSPACE, STATUS_H, TAB_H, WS_BTN_W, browser_panel, conn_editor, drop_glue, finder_hooks, pane_drag, index_glue, index_queue_glue, search, selection, ssh_upload, update_glue};
use crate::boundary::platform::browser;
use crate::boundary::platform::gfx::{Draw, hex, rgb};
use crate::boundary::system::usage;
use crate::boundary::ui::env_popover;
use crate::boundary::ui::header::{self, HeaderBtn};
use crate::boundary::ui::launcher::Launcher;
use crate::boundary::ui::menu::OpenMenu;
use crate::control::workspace::{self, SidebarState};
use crate::entity::agent_env::AgentEnv;
use crate::entity::chrome::tab_close_rect;
use crate::entity::geom::Color;
use crate::entity::layout::{PaneId, Rect};
use crate::entity::style::{self, tones};
use crate::entity::theme::{Theme, state_color};
use std::collections::HashMap;

/// Colonna di sinistra: riga «WORKSPACE», lettera della striscia compressa, selettore.
struct LeftColumn {
    ws_label: Rect,
    ws_letter: Rect,
    ws_sel: Rect,
    ws_gear: Rect,
    sidebar: SidebarState,
    ws_sel_hover: bool,
    ws_add_hover: bool,
    ws_close_hover: bool,
    ws_gear_hover: bool,
    empty: bool,
    ws_closable: bool,
    ws_name: String,
    ws_folder: String,
    ws_dot: Option<Color>,
}

/// Barra delle tab in alto: una tab per terminale del workspace attivo.
struct TabsView {
    tab_bar: TabBar,
    focus: PaneId,
    parked_now: Vec<PaneId>,
    tab_close_hover: Option<PaneId>,
    /// Tab in background su cui si rilascerebbe il terminale trascinato per l'intestazione.
    swap_tab: Option<PaneId>,
    client_w: f32,
}

/// Colonna AGENTI a destra.
struct AgentsView {
    agents_w: f32,
    agents_bottom: f32,
    client_w: f32,
    sidebar: SidebarState,
    agent_rows: Vec<workspace::AgentRow>,
}

/// Pane visibili con le loro intestazioni, e l'invito della pagina senza terminali.
struct PanesView {
    area: Rect,
    rects: Vec<(PaneId, Rect)>,
    focus: PaneId,
    multi: bool,
    names: Vec<(PaneId, String)>,
    renaming: Option<(PaneId, String, bool)>,
    deck: Option<PaneId>,
    deck_ids: Vec<PaneId>,
    deck_labels: Vec<String>,
    header_hover: Option<(PaneId, HeaderBtn)>,
    upload_view: Option<(PaneId, String, f32)>,
    env_outdated: Vec<PaneId>,
    drop_pane: Option<PaneId>,
    /// Terminale su cui si rilascerebbe quello trascinato per l'intestazione (scambio).
    swap_target: Option<PaneId>,
    empty: bool,
    no_terminals: bool,
    all_background: bool,
}

/// Barra di stato in fondo, con indicatori e barra consumo agenti.
struct StatusView {
    client_h: f32,
    status: String,
    update_badge: Option<(Rect, String)>,
    index_badge: Option<index_glue::IndexBadge>,
    queue_view: Option<(Rect, crate::entity::upload::Summary)>,
    usage_bar: Option<usage::View>,
}

/// Pulsanti in alto a destra: ⚙, explorer, strumenti, ◔ e «$env».
struct TopButtons {
    client_w: f32,
    usage_open: bool,
    env_btn: Rect,
    env_label: String,
    env_open: bool,
    env_in_use: bool,
    env_warn: bool,
}

/// Pannelli che velano la finestra: consumo, errori del browser, subagent, impostazioni.
struct Panels {
    client_w: f32,
    client_h: f32,
    usage_panel: Option<crate::boundary::ui::usage_panel::View>,
    browser_errors_view: Option<browser_panel::View>,
    sub_panel_view: Option<crate::boundary::ui::subagent_panel::View>,
    settings: Option<Rect>,
    settings_tabs: Option<(usize, Vec<Rect>)>,
    settings_title: String,
    settings_view: Option<conn_editor::ConnView>,
}

/// Popup e menu disegnati sopra tutto, nell'ordine dei campi.
struct Overlays<'a> {
    client: (f32, f32),
    launcher: Option<&'a Launcher>,
    index_queue: Option<(crate::boundary::ui::index_queue::View, crate::boundary::ui::index_queue::Layout)>,
    finders: (&'a FileFinderUi, &'a TextFinderUi, &'a SymbolUi),
    search: Option<&'a search::Search>,
    ws_picker: Option<&'a workspace::WsPicker>,
    env_pop: &'a env_popover::Popover,
    env_view: env_popover::View<'a>,
    env_layout: Option<env_popover::Layout>,
    menu: Option<&'a OpenMenu>,
    /// Foglio delle scorciatoie aperto (src/boundary/ui/shortcuts.rs).
    shortcuts: Option<&'a crate::boundary::ui::shortcuts::Sheet>,
    tip: Option<(Rect, String)>,
    /// Riquadro del suggerimento una tantum (src/control/app/hints_glue.rs).
    hint: Option<crate::boundary::ui::tooltip::Bubble>,
}

impl App {
    /// Un menu o pannello dell'app copre l'editor o ha la tastiera: il caret di sistema
    /// dell'editor si distrugge, così non compare sopra e l'IME non lo usa.
    fn editor_covered(&self) -> bool {
        self.menu.is_some()
            || self.launcher.is_some()
            || self.ws_picker.is_some()
            || self.settings.is_some()
            || self.usage_panel.is_open()
            || self.env.open
            || self.browser_errors.is_open()
            || self.subs.panel.is_open()
            || self.search.is_some()
            || self.rename.is_some()
            || self.finders_open()
            || self.idx.queue.open
    }

    pub(super) fn paint(&mut self) {
        // Il suggerimento il cui punto di ancoraggio è sparito si chiude.
        self.hint_sync();
        // Scheda del pannello impostazioni (src/control/app/conn_editor.rs): prima dei prestiti del frame.
        let settings_view = self.paint_sync();
        self.welcome_refresh();
        let covered = self.editor_covered();
        let usage_bar = self.usage_strip().zip(self.usage_target()).map(|(r, tg)| self.usage.view(r, tg.agent, &self.config));
        let (client_w, client_h) = self.client_dip();
        let mut panes_view = self.panes_view();
        let left = self.left_column_view();
        let swap_tab = self.pane_drag.as_ref().filter(|d| d.active).and_then(|d| d.target).and_then(pane_drag::DropTarget::tab);
        let tabs = TabsView { tab_bar: self.tab_bar(), focus: panes_view.focus, parked_now: self.tabs[self.active].parked.clone(), tab_close_hover: self.tab_close_hover, swap_tab, client_w };
        let agents = self.agents_view(self.pane_slot(), client_w);
        let status = self.status_line();
        let left_edge_hi = if self.left_drag || self.left_edge_hover { self.left_edge() } else { None };
        // Il browser di debug mostra dove andrà il testo di "Invia all'agente".
        browser::set_agent_target(&self.pane_name(self.tabs[self.active].layout.focus));
        let panels = self.panels_view(settings_view, client_w, client_h);
        self.sync_explorer_root(left.empty);
        let status = StatusView {
            client_h,
            status,
            update_badge: self.update_badge(),
            index_badge: self.index_badge(),
            queue_view: self.upload_rect(),
            usage_bar,
        };
        panes_view.drop_pane = self.tree_drop_pane();
        // Pulsante e popover «$env» (src/control/app/env_glue.rs).
        panes_view.env_outdated = self.env_outdated_panes();
        let top = self.top_buttons_view(client_w, panels.usage_panel.is_some(), !panes_view.env_outdated.is_empty());
        let (env_dup_c, env_dup_p) = if self.env.open { self.env_dups() } else { (Vec::new(), Vec::new()) };
        let overlays = Overlays {
            client: (client_w, client_h),
            launcher: self.launcher.as_ref(),
            // Pannello della coda delle indicizzazioni (src/control/app/index_queue_glue.rs).
            index_queue: self.iq_view(),
            finders: (&self.ff, &self.tf, &self.sym),
            search: self.search.as_ref(),
            ws_picker: self.ws_picker.as_ref(),
            env_pop: &self.env,
            env_view: env_view(&self.config.agent_env, &env_dup_c, &env_dup_p, panes_view.env_outdated.len()),
            env_layout: self.env.open.then(|| self.env_layout()),
            menu: self.menu.as_ref().map(|(m, _)| m),
            shortcuts: self.shortcuts.as_ref(),
            tip: self.tip.shown.clone(),
            hint: self.hint_view(),
        };
        // Etichetta col nome del terminale trascinato per l'intestazione, accanto al mouse.
        let drag_label = self.pane_drag.as_ref().filter(|d| d.active).map(|d| (self.pane_name(d.id), d.pos.0, d.pos.1));
        let (link_hover, ime) = (self.link_hover.as_ref(), self.ime.as_ref());
        let panes = &self.panes;
        let welcome = &self.welcome;
        let t = self.theme;
        let explorer = &mut self.explorer;
        explorer.set_caret_covered(covered);
        // Fondo della finestra fra pane e colonne: livello `canvas` (src/entity/style.rs).
        let _ = self.renderer.frame(self.win, hex(tones(t).canvas), |d| {
            draw_left_column(d, t, &left);
            draw_tab_bar(d, t, &tabs, panes);
            draw_agents_column(d, t, &agents);
            draw_panes(d, t, &panes_view, panes, link_hover, ime);
            draw_empty_hint(d, t, &panes_view, welcome);
            // Explorer a destra ed editor (sopra l'area dei pane).
            explorer.draw(d, t);
            // Bordo della colonna di sinistra sotto il mouse o trascinato.
            if let Some(r) = left_edge_hi {
                d.fill(r.x + 2.0, r.y, 3.0, r.h, hex(t.accent));
            }
            draw_status_bar(d, t, &status, explorer.dragging());
            draw_top_buttons(d, t, &top, explorer.visible);
            draw_panels(d, t, &panels);
            if let Some((name, x, y)) = &drag_label {
                header::draw_drag_label(d, t, name, *x, *y);
            }
            draw_overlays(d, t, &overlays);
        });
        self.win.validate();
    }

    /// Sincronizzazioni prima del disegno (indici, documenti staccati, anteprima del tema,
    /// browser, git, sessioni, barra consumo, subagent). Restituisce la vista della scheda del
    /// pannello impostazioni, presa prima dei prestiti del frame.
    fn paint_sync(&mut self) -> Option<conn_editor::ConnView> {
        // Workspace aperti e attivo → indici di ricerca (src/control/app/index_glue.rs); costa
        // pochissimo se non è cambiato nulla.
        self.index_sync();
        // Tema o font cambiati: anche le finestre dei documenti staccati (src/control/app/dock_glue.rs).
        self.dock_look_changed();
        // Anteprima del tema mentre si scorre il menu dei temi (src/control/app/general_settings.rs).
        self.general_theme_preview();
        let settings_view = self.conn_page().map(|p| self.conn_view(p));
        // Menu, launcher o pannelli aperti sopra il browser: il browser lascia libere quelle aree.
        self.sync_browser_cutouts();
        // Git: cartella del pane attivo e dei workspace al thread di aggiornamento (src/control/app/git_glue.rs).
        let git_cwd = self.focused().map(|p| p.cwd.clone()).unwrap_or_default();
        self.sync_git(&git_cwd);
        self.sync_sessions();
        // Barra consumo: aggiorna il pane osservato; se compare/sparisce, ricalcola le griglie.
        if self.usage.sync(self.usage_target()) {
            self.relayout();
        }
        // Subagent: pane con Claude Code da osservare (src/control/app/subagent_glue.rs).
        self.sync_subagents();
        settings_view
    }

    /// Radice dell'albero: cartella del pane attivo, o del workspace se non ha terminali.
    fn sync_explorer_root(&mut self, empty: bool) {
        let explorer_cwd = self
            .focused()
            .map(|p| p.cwd.clone())
            .filter(|c| !c.is_empty())
            .unwrap_or_else(|| if empty { String::new() } else { self.tabs[self.active].cwd.clone() });
        self.explorer.sync(&explorer_cwd);
        self.fswatch.set_root(self.explorer.watched_root());
    }

    /// Riga WORKSPACE, striscia compressa e selettore del workspace attivo.
    fn left_column_view(&self) -> LeftColumn {
        let ws_sel = self.ws_selector_rect();
        let empty = self.empty_state();
        let ws_letter = self.ws_letter_rect();
        let (ws_name, ws_folder, ws_dot) = if ws_sel.w > 0.0 && empty {
            (crate::entity::i18n::tr("nessun workspace").to_string(), String::new(), None)
        } else if ws_sel.w > 0.0 || ws_letter.w > 0.0 {
            let tab = &self.tabs[self.active];
            let ids = tab.all_panes();
            let urgent = workspace::urgent(ids.iter().filter_map(|id| self.panes.get(id).and_then(|p| p.state.as_deref())));
            (tab.name.clone(), workspace::short_path(&tab.cwd, &workspace::home()), state_color(self.theme, urgent))
        } else {
            (String::new(), String::new(), None)
        };
        LeftColumn {
            ws_label: self.ws_label_rect(),
            ws_letter,
            ws_sel,
            ws_gear: self.ws_gear_rect(),
            sidebar: self.sidebar,
            ws_sel_hover: self.ws_sel_hover,
            ws_add_hover: self.ws_add_hover,
            ws_close_hover: self.ws_close_hover,
            ws_gear_hover: self.ws_gear_hover,
            empty,
            ws_closable: !empty && self.tabs[self.active].keep(|id| self.panes.contains_key(&id)),
            ws_name,
            ws_folder,
            ws_dot,
        }
    }

    /// Pane visibili, intestazioni e riquadro dei terminali in background. `drop_pane` e
    /// `env_outdated` si leggono dopo la sincronizzazione dell'explorer.
    fn panes_view(&self) -> PanesView {
        let area = self.pane_area();
        let rects = self.shown().rects(area, GAP);
        let empty = self.empty_state();
        let names: Vec<(PaneId, String)> = rects.iter().map(|(id, _)| (*id, self.pane_name(*id))).collect();
        // Riquadro dei terminali in background e terminali solo in background.
        let (deck_ids, deck_labels) = self.deck_labels();
        let tab = &self.tabs[self.active];
        let all_background = !empty && !tab.layout.panes().iter().any(|p| self.panes.contains_key(p)) && tab.parked.iter().any(|p| self.panes.contains_key(p));
        PanesView {
            area,
            focus: tab.layout.focus,
            multi: rects.len() > 1,
            rects,
            names,
            renaming: self.rename.as_ref().map(|r| (r.id, r.text.clone(), r.selected)),
            deck: tab.deck,
            deck_ids,
            deck_labels,
            header_hover: self.header_hover,
            upload_view: self.upload_view(),
            env_outdated: Vec::new(),
            drop_pane: None,
            swap_target: self.pane_drag.as_ref().filter(|d| d.active).and_then(|d| d.target).and_then(pane_drag::DropTarget::pane),
            empty,
            no_terminals: !empty && self.active_without_terminals(),
            all_background,
        }
    }

    /// Colonna AGENTI: dalla barra delle tab al fondo dell'area dei pane.
    fn agents_view(&self, area: Rect, client_w: f32) -> AgentsView {
        let agents_w = self.agents_w();
        AgentsView {
            agents_w,
            agents_bottom: area.y + area.h,
            client_w,
            sidebar: self.sidebar,
            agent_rows: if agents_w > 0.0 { self.agent_rows() } else { Vec::new() },
        }
    }

    /// Pulsanti in alto a destra; `env_warn` se qualche agente va riavviato per le variabili.
    fn top_buttons_view(&self, client_w: f32, usage_open: bool, env_warn: bool) -> TopButtons {
        TopButtons {
            client_w,
            usage_open,
            env_btn: self.env_button_rect(),
            env_label: self.env_button_label(),
            env_open: self.env.open,
            env_in_use: self.config.agent_env.active_count() > 0,
            env_warn,
        }
    }

    /// Pannelli che velano la finestra e pannello impostazioni.
    fn panels_view(&self, settings_view: Option<conn_editor::ConnView>, client_w: f32, client_h: f32) -> Panels {
        let settings = self.settings.map(|_| self.settings_rect());
        Panels {
            client_w,
            client_h,
            usage_panel: self.usage_panel.view(&self.config, client_w, client_h),
            browser_errors_view: self.browser_errors.view(&browser::console_errors(), client_w, client_h),
            sub_panel_view: self.sub_panel_view(client_w, client_h),
            settings,
            settings_tabs: settings.map(|r| (self.settings_page, self.settings_tab_rects(r))),
            settings_title: if self.settings_page == SETTINGS_PAGE_WORKSPACE { self.ws_settings_title() } else { "Impostazioni".to_string() },
            settings_view,
        }
    }

    /// Righe della colonna agenti (la colonna sinistra è l'albero dei file).
    pub(super) fn agent_rows(&self) -> Vec<workspace::AgentRow> {
        let t = self.theme;
        let focus = self.tabs[self.active].layout.focus;
        self.sidebar_entries()
            .into_iter()
            .filter_map(|(ti, id)| {
                let p = self.panes.get(&id)?;
                let title = match (p.app(), p.vt.title.is_empty()) {
                    (Some(app), _) => app.to_string(),
                    (None, false) => p.vt.title.clone(),
                    (None, true) => "shell".to_string(),
                };
                let state = p.state.as_deref().map(|s| format!(" · {s}")).unwrap_or_default();
                let (subs, open) = self.sub_rows(id);
                Some(workspace::AgentRow {
                    title: format!("{title}{state}"),
                    sub: format!("{} · {} · {}", p.pty.label(), self.tabs[ti].name, workspace::basename(&p.cwd)),
                    dot: state_color(t, p.state.as_deref()),
                    selected: ti == self.active && id == focus,
                    subs,
                    open,
                })
            })
            .collect()
    }

    pub(super) fn status_line(&self) -> String {
        if !self.status_msg.is_empty() {
            return self.status_msg.clone();
        }
        let Some(p) = self.focused() else { return String::new() };
        let mut s = format!("● {}", p.pty.label());
        if let Some(app) = p.app() {
            s.push_str(&format!("  ·  {app}"));
        }
        if let Some(st) = &p.state {
            s.push_str(&format!(" [{st}]"));
        }
        if !p.cwd.is_empty() {
            s.push_str(&format!("  ·  {}", p.cwd));
        }
        let working = self.panes.values().filter(|p| p.state.as_deref() == Some("working")).count();
        let blocked = self.panes.values().filter(|p| p.state.as_deref() == Some("blocked")).count();
        if working + blocked > 0 {
            s.push_str("    ");
            s.push_str(&crate::entity::i18n::fill("agenti: {} al lavoro, {} in attesa", &[&working.to_string(), &blocked.to_string()]));
        }
        s.push_str("    ");
        s.push_str(crate::entity::i18n::tr("Ctrl+B per i comandi"));
        s
    }
}

/// Contenuto del popover «$env».
fn env_view<'a>(e: &'a AgentEnv, dup_common: &'a [String], dup_profile: &'a [String], outdated: usize) -> env_popover::View<'a> {
    env_popover::View {
        profile: e.active_profile().map(|p| p.name.as_str()),
        common: &e.vars,
        profile_vars: e.active_profile().map(|p| p.vars.as_slice()),
        dup_common,
        dup_profile,
        outdated,
    }
}

/// Colonna di sinistra: riga «WORKSPACE» con «+» e «/», lettera della striscia compressa e
/// selettore del workspace attivo con ingranaggio e «×».
fn draw_left_column(d: &mut Draw, t: &Theme, v: &LeftColumn) {
    let &LeftColumn { ws_label, ws_letter, sidebar, ws_add_hover, ref ws_name, ws_dot, .. } = v;
    let o = tones(t);
    // Riga «WORKSPACE» con il pulsante «/»; in compressa resta la striscia col ».
    if ws_label.w > 0.0 {
        d.fill(ws_label.x, ws_label.y, ws_label.w, ws_label.h, hex(o.chrome));
        d.fill(ws_label.x, ws_label.y + ws_label.h - 1.0, ws_label.w, 1.0, hex(o.border));
        if sidebar.collapsed {
            let g = "»";
            let gw = d.r.ui_text_width(g);
            d.icon(g, (ws_label.w - gw) / 2.0, ws_label.y + 6.0, ws_label.w, 20.0, hex(t.muted));
        } else {
            d.ui_text(crate::entity::i18n::tr("WORKSPACE"), ws_label.x + 12.0, ws_label.y + 6.0, ws_label.w - 44.0 - WS_BTN_W, 20.0, hex(t.muted));
            // «+»: nuovo workspace (cartella, poi programma).
            let ax = ws_label.x + ws_label.w - 30.0 - WS_BTN_W;
            if ws_add_hover {
                d.fill(ax, ws_label.y + 3.0, WS_BTN_W, ws_label.h - 7.0, hex(t.surface));
            }
            d.icon("+", ax + 7.0, ws_label.y + 4.0, WS_BTN_W, 20.0, hex(if ws_add_hover { t.fg } else { t.muted }));
            d.icon("«", ws_label.x + ws_label.w - 24.0, ws_label.y + 4.0, ws_label.w, 20.0, hex(t.muted));
        }
    }
    // Colonna compressa: iniziale del workspace attivo in un riquadro con l'accento e pallino di stato.
    if ws_letter.w > 0.0 {
        d.fill(ws_letter.x, ws_letter.y, ws_letter.w, ws_letter.h, hex(t.accent));
        let letter: String = ws_name.chars().next().map(|c| c.to_uppercase().collect()).unwrap_or_else(|| "?".into());
        let lw = d.r.ui_text_width(&letter);
        d.ui_text(&letter, ws_letter.x + (ws_letter.w - lw) / 2.0, ws_letter.y + 4.0, ws_letter.w, 20.0, hex(t.base));
        if let Some(c) = ws_dot {
            d.fill(ws_letter.x + ws_letter.w - 7.0, ws_letter.y - 3.0, 9.0, 9.0, c);
        }
    }
    draw_ws_selector(d, t, v);
}

/// Selettore del workspace sotto l'etichetta (apre il popup con la lista).
fn draw_ws_selector(d: &mut Draw, t: &Theme, v: &LeftColumn) {
    let &LeftColumn { ws_sel, ws_gear, ws_sel_hover, ws_close_hover, ws_gear_hover, empty, ws_closable, ref ws_name, ref ws_folder, ws_dot, .. } = v;
    if ws_sel.w <= 0.0 {
        return;
    }
    let o = tones(t);
    d.fill(ws_sel.x, ws_sel.y, ws_sel.w, ws_sel.h, hex(o.chrome));
    d.fill(ws_sel.x, ws_sel.y + ws_sel.h - 1.0, ws_sel.w, 1.0, hex(o.border));
    if ws_sel_hover {
        d.fill(ws_sel.x, ws_sel.y, ws_sel.w, ws_sel.h - 1.0, hex(o.hover_chrome));
    }
    d.icon("▾", ws_sel.x + 10.0, ws_sel.y + 8.0, 16.0, 20.0, hex(t.muted));
    d.fill(ws_sel.x + 28.0, ws_sel.y + 14.0, 8.0, 8.0, ws_dot.unwrap_or(hex(t.muted)));
    // Con la «×» il testo si ferma prima del pulsante.
    let text_end = if ws_gear.w > 0.0 { ws_gear.x - 2.0 } else { ws_sel.x + ws_sel.w - if ws_closable { WS_BTN_W + 6.0 } else { 0.0 } };
    let name_max = (text_end - ws_sel.x - 52.0).max(40.0);
    let name = workspace::fit_text(ws_name, name_max, |s: &str| d.r.ui_text_width(s));
    let name_w = d.r.ui_text_width(&name);
    d.push_clip(ws_sel.x, ws_sel.y, text_end - ws_sel.x - 1.0, ws_sel.h - 1.0);
    d.ui_text(&name, ws_sel.x + 42.0, ws_sel.y + 8.0, name_max, 20.0, hex(if empty { t.muted } else { t.fg }));
    let fx = ws_sel.x + 42.0 + name_w + 10.0;
    // Il percorso si accorcia con «…» all'inizio; se non ci sta nemmeno così, sparisce.
    let folder = workspace::fit_path(ws_folder, text_end - 10.0 - fx, |s: &str| d.r.ui_text_width(s));
    if fx + 24.0 < text_end - 10.0 && folder.chars().count() > 1 {
        d.ui_text(&folder, fx, ws_sel.y + 9.0, text_end - 10.0 - fx, 18.0, hex(t.muted));
    }
    d.pop_clip();
    // Ingranaggio: impostazioni del workspace attivo.
    if ws_gear.w > 0.0 {
        if ws_gear_hover {
            d.fill(ws_gear.x, ws_sel.y + 6.0, WS_BTN_W, ws_sel.h - 13.0, hex(t.surface));
        }
        d.icon("⚙", ws_gear.x + 5.0, ws_sel.y + 8.0, WS_BTN_W, 20.0, hex(if ws_gear_hover { t.fg } else { t.muted }));
    }
    // «×»: chiude il workspace attivo (rossa sotto il puntatore).
    if ws_closable {
        let cx = ws_sel.x + ws_sel.w - WS_BTN_W - 4.0;
        if ws_close_hover {
            d.fill(cx, ws_sel.y + 6.0, WS_BTN_W, ws_sel.h - 13.0, hex(t.surface));
        }
        d.icon("×", cx + 7.0, ws_sel.y + 8.0, WS_BTN_W, 20.0, hex(if ws_close_hover { t.err } else { t.muted }));
    }
}

/// Barra delle tab: una tab per terminale del workspace attivo, «» N» e i pulsanti `+` e `▾`.
fn draw_tab_bar(d: &mut Draw, t: &Theme, v: &TabsView, panes: &HashMap<PaneId, PaneState>) {
    let TabsView { tab_bar, focus, parked_now, tab_close_hover, swap_tab, client_w } = v;
    let (focus, tab_close_hover, swap_tab) = (*focus, *tab_close_hover, *swap_tab);
    let o = tones(t);
    // Barra delle tab: livello `chrome`, come colonne e barra di stato.
    d.fill(0.0, 0.0, *client_w, TAB_H, hex(o.chrome));

    // Una tab per terminale del workspace attivo; selezionata quella con il focus.
    for (id, label, r) in &tab_bar.tabs {
        let sel = *id == focus;
        // In background: fondo della barra con un filo, per distinguerla da quelle in pagina
        // (che hanno il fondo dei pane).
        let bg = parked_now.contains(id);
        d.fill(r.x, r.y, r.w, r.h, hex(if sel { o.selected } else if bg { o.chrome } else { o.pane }));
        if bg {
            d.outline(r.x, r.y, r.w, r.h, hex(o.border_strong), 1.0);
        }
        if sel {
            d.fill(r.x, r.y + r.h - 2.0, r.w, 2.0, hex(t.accent));
        }
        // Pallino col colore dello stato dell'agente nel terminale.
        if let Some(c) = state_color(t, panes.get(id).and_then(|p| p.state.as_deref())) {
            d.fill(r.x + 7.0, r.y + r.h / 2.0 - 3.0, 6.0, 6.0, c);
        }
        let fg = if sel { hex(t.fg) } else { hex(t.muted) };
        let cr = tab_close_rect(*r);
        d.push_clip(r.x, r.y, (cr.x - r.x).max(0.0), r.h);
        // Segno del terminale: distingue queste tab da quelle dei documenti nel pannello
        // dell'editor (che hanno il segno del tipo di file).
        crate::boundary::ui::icons::terminal_glyph(d, r.x + 17.0, r.y + (r.h - 12.0) / 2.0, 12.0, fg.with_alpha(0.8));
        d.ui_text(label, r.x + 33.0, r.y + 4.0, r.w - 33.0, r.h, fg);
        d.pop_clip();
        // «×»: chiude il terminale (rossa sotto il puntatore).
        let over = tab_close_hover == Some(*id);
        if over {
            d.fill(cr.x, cr.y + 4.0, cr.w, cr.h - 8.0, hex(o.canvas));
        }
        let gw = d.r.ui_text_width("×");
        d.icon("×", cr.x + (cr.w - gw) / 2.0, r.y + 4.0, cr.w, r.h, hex(if over { t.err } else { t.muted }));
        // Tab in background su cui si rilascerebbe il terminale trascinato per l'intestazione.
        if swap_tab == Some(*id) {
            header::draw_drop_target(d, t, *r, 0.0);
        }
    }
    // Terminali che non ci stanno: pulsante del menu con tutti i terminali.
    if let Some((r, hidden)) = &tab_bar.more {
        d.fill(r.x, r.y, r.w, r.h, hex(o.pane));
        d.ui_text(&format!("» {hidden}"), r.x + 8.0, r.y + 4.0, r.w - 8.0, r.h, hex(t.fg));
    }
    let end = tab_bar.end;
    d.icon("+", end + 10.0, 5.0, PLUS_W, TAB_H, hex(t.muted));
    d.icon("▾", end + PLUS_W + 4.0, 5.0, MENU_W, TAB_H, hex(t.muted));
}

/// Colonna destra: agenti in alto (la sezione git la disegna l'explorer in fondo).
fn draw_agents_column(d: &mut Draw, t: &Theme, v: &AgentsView) {
    if v.agents_w > 0.0 {
        let r = Rect::new(v.client_w - v.agents_w, TAB_H, v.agents_w, (v.agents_bottom - TAB_H).max(0.0));
        workspace::draw_agents(d, t, v.sidebar, r, &v.agent_rows);
    }
}

/// Pane visibili: cornice arrotondata (bordo neutro, accento sul pane attivo, barretta dello
/// stato dell'agente), intestazione, terminale, striscia del caricamento SSH, link sotto il
/// puntatore, composizione IME, copy mode e contorni di rilascio.
fn draw_panes(d: &mut Draw, t: &Theme, v: &PanesView, panes: &HashMap<PaneId, PaneState>, link_hover: Option<&LinkHover>, ime: Option<&Composition>) {
    let PanesView { rects, names, renaming, deck, deck_ids, deck_labels, header_hover, upload_view, env_outdated, .. } = v;
    let (focus, multi, drop_pane) = (v.focus, v.multi, v.drop_pane);
    for (id, r) in rects {
        let Some(p) = panes.get(id) else { continue };
        let name = names.iter().find(|(i, _)| i == id).map_or("shell", |(_, n)| n.as_str());
        let editing = renaming.as_ref().filter(|(i, _, _)| i == id).map(|(_, t, s)| (t.as_str(), *s));
        let deck_view = (Some(*id) == *deck).then(|| (deck_labels.as_slice(), deck_ids.iter().position(|p| p == id).unwrap_or(0)));
        // Stato dell'agente: pallino ed etichetta nell'intestazione, barretta in cima al pane.
        let state = state_color(t, p.state.as_deref());
        header::draw_frame(d, t, *r, style::pane_accent(*id == focus, multi), state);
        let view = header::HeaderView {
            name,
            focused: *id == focus,
            state: state.zip(style::state_label(p.state.as_deref())),
            editing,
            hover: header_hover.filter(|(p, _)| p == id).map(|(_, b)| b),
            deck: deck_view,
            restart: env_outdated.contains(id),
        };
        header::draw(d, t, *r, &view);
        let b = header::body_rect(*r);
        d.pane(&p.vt, b.x + 2.0, b.y + 1.0, b.w - 4.0, b.h - 2.0, *id == focus);
        if let Some((_, text, frac)) = upload_view.as_ref().filter(|(pid, _, _)| pid == id) {
            ssh_upload::draw_strip(d, t, b, text, *frac);
        }
        // Link sotto il puntatore: sottolineato.
        if let Some(h) = link_hover.filter(|h| h.pane == *id) {
            d.link_underline(b.x + 2.0, b.y + 1.0, h.start, h.end, h.row, hex(t.accent));
        }
        // Composizione IME in linea sul cursore del pane con focus.
        if *id == focus
            && let (Some(comp), Some(cur)) = (ime, p.vt.cursor.filter(|_| !p.vt.in_copy_mode()))
        {
            d.push_clip(b.x + 2.0, b.y + 1.0, (b.w - 4.0).max(0.0), (b.h - 2.0).max(0.0));
            d.ime_composition(b.x + 2.0, b.y + 1.0, (cur.x, cur.y), &comp.text, &comp.attrs, comp.caret, hex(t.fg), rgb(p.vt.bg));
            d.pop_clip();
        }
        if p.vt.in_copy_mode() {
            selection::draw_copy_badge(d, t, *r, p.vt.copy_selecting());
        }
        // Terminale che riceverebbe la voce trascinata dall'albero.
        if drop_pane == Some(*id) {
            d.outline_round(r.x, r.y, r.w, r.h, style::RADIUS_PANE, hex(t.accent), style::DROP_OUTLINE_W);
        }
        // Terminale con cui si scambierebbe quello trascinato per l'intestazione.
        if v.swap_target == Some(*id) {
            header::draw_drop_target(d, t, *r, style::RADIUS_PANE);
        }
    }
}

/// Schermata vuota (nessun workspace aperto: riquadro di primo avvio), workspace senza terminali
/// o con tutti in background: invito al centro dell'area dei pane.
fn draw_empty_hint(d: &mut Draw, t: &Theme, v: &PanesView, welcome: &crate::boundary::ui::welcome::Welcome) {
    let &PanesView { area, empty, no_terminals, all_background, .. } = v;
    if area.w <= 0.0 {
        // Il foglio SQL prende tutto lo spazio: niente invito sotto.
    } else if empty {
        welcome.draw(d, t, area);
    } else if no_terminals || all_background {
        // Workspace senza terminali (invito ad aprirne uno) o con tutti in background.
        let (msg, hint) = if all_background {
            (crate::entity::i18n::tr("Tutti i terminali sono in background"), crate::entity::i18n::tr("Clic su una tab in alto per mostrarne uno"))
        } else {
            (crate::entity::i18n::tr("Nessun terminale in questo workspace"), crate::entity::i18n::tr("«+» o Ctrl+B Spazio per aprirne uno"))
        };
        let mw = d.r.ui_text_width(msg);
        d.ui_text(msg, area.cx() - mw / 2.0, area.cy() - 22.0, mw + 4.0, 22.0, hex(t.muted));
        let hw = d.r.ui_text_width(hint);
        d.ui_text(hint, area.cx() - hw / 2.0, area.cy() + 2.0, hw + 4.0, 22.0, hex(t.muted));
    }
}

/// Barra di stato: testo, indicatori (aggiornamento, indici, coda degli invii), voce trascinata
/// dall'albero e barra consumo agenti.
fn draw_status_bar(d: &mut Draw, t: &Theme, v: &StatusView, dragging: Option<(&[std::path::PathBuf], f32, f32)>) {
    let y = v.client_h - STATUS_H;
    let o = tones(t);
    // Livello `chrome` con il filo `border` sopra, verso l'area dei pane.
    d.fill(0.0, y, 10000.0, STATUS_H, hex(o.chrome));
    d.fill(0.0, y, 10000.0, 1.0, hex(o.border));
    d.ui_text(&v.status, 8.0, y + 3.0, 10000.0, STATUS_H, hex(t.fg));
    update_glue::draw(d, t, &v.update_badge);
    index_glue::draw(d, t, &v.index_badge);
    drop_glue::draw(d, t, &v.queue_view);
    drop_glue::draw_dragged(d, t, dragging);
    // Barra consumo agenti.
    if let Some(v) = &v.usage_bar {
        usage::draw(d, t, v);
    }
}

/// Pulsanti in alto a destra: impostazioni, explorer, strumenti, consumo e «$env».
fn draw_top_buttons(d: &mut Draw, t: &Theme, v: &TopButtons, explorer_visible: bool) {
    let client_w = v.client_w;
    // Pulsante impostazioni.
    d.icon("⚙", client_w - 26.0, 4.0, 24.0, TAB_H, hex(t.muted));
    // Pulsante esplora file: due documenti sovrapposti (src/boundary/ui/icons.rs),
    // ingrandito con la scala delle icone attorno al centro di sempre.
    let fe = 14.0 * d.icon_scale();
    crate::boundary::ui::icons::file_explorer(d, client_w - 73.0 - fe / 2.0, 13.0 - fe / 2.0, fe, hex(if explorer_visible { t.accent } else { t.muted }), hex(tones(t).chrome));
    // Pulsante strumenti: chiave inglese (menu con richieste API e fogli SQL).
    crate::boundary::ui::icons::wrench(d, client_w - 47.0 - fe / 2.0, 13.0 - fe / 2.0, fe, hex(t.muted));
    // Pulsante pannello consumo (src/usage_panel.rs).
    d.icon("◔", client_w - 104.0, 4.0, 24.0, TAB_H, hex(if v.usage_open { t.accent } else { t.muted }));
    // Pulsante «$env»: variabili degli agenti; pallino arancione se qualche agente va riavviato.
    let r = v.env_btn;
    if v.env_open {
        d.fill(r.x, r.y, r.w, r.h, hex(t.surface));
    }
    let lw = d.r.ui_text_width(&v.env_label);
    // Stessa riga di testo di ◔ e ⚙ (in alto a y = 4), così le scritte stanno allineate alle icone.
    d.ui_text(&v.env_label, r.x + (r.w - lw) / 2.0 - 2.0, r.y, lw + 4.0, r.h, hex(if v.env_open || v.env_in_use { t.accent } else { t.muted }));
    if v.env_warn {
        d.ellipse(r.x + r.w - 5.0, r.y + 4.0, 3.5, 3.5, hex(t.warn), None);
    }
}

/// Pannelli consumo, errori del browser e subagent, poi il pannello impostazioni con la scheda.
fn draw_panels(d: &mut Draw, t: &Theme, v: &Panels) {
    let (client_w, client_h) = (v.client_w, v.client_h);
    if let Some(v) = &v.usage_panel {
        crate::boundary::ui::usage_panel::draw(d, t, v, client_w, client_h);
    }
    if let Some(v) = &v.browser_errors_view {
        browser_panel::draw(d, t, v, client_w, client_h);
    }
    if let Some(v) = &v.sub_panel_view {
        crate::boundary::ui::subagent_panel::draw(d, t, v, client_w, client_h);
    }

    // Pannello impostazioni.
    if let Some(r) = &v.settings {
        let mut veil = hex(t.base);
        veil.a = 0.6;
        d.fill(0.0, 0.0, client_w, client_h, veil);
        d.fill(r.x, r.y, r.w, r.h, hex(t.mantle));
        d.outline(r.x, r.y, r.w, r.h, hex(t.surface), 1.0);
        d.ui_text(&v.settings_title, r.x + 20.0, r.y + 18.0, r.w - 70.0, 24.0, hex(t.fg));
        d.icon("✕", r.x + r.w - 32.0, r.y + 16.0, 20.0, 24.0, hex(t.muted));
        d.fill(r.x + 20.0, r.y + 46.0, r.w - 40.0, 1.0, hex(t.surface));
        if let Some((page, tabs)) = &v.settings_tabs {
            for (i, tab) in tabs.iter().enumerate() {
                let on = i == *page;
                if on {
                    d.fill(tab.x, tab.y + tab.h + 2.0, tab.w, 2.0, hex(t.accent));
                }
                d.ui_text(SETTINGS_PAGES[i], tab.x + 12.0, tab.y + 6.0, tab.w, 20.0, hex(if on { t.fg } else { t.muted }));
            }
        }
    }
    if let (Some(v), Some(_)) = (&v.settings_view, &v.settings) {
        conn_editor::draw(d, t, v);
    }
}

/// Sopra tutto: launcher, coda delle indicizzazioni, popup Cerca, ricerca nel terminale, scelta
/// del workspace, popover «$env», menu a comparsa e tooltip.
fn draw_overlays(d: &mut Draw, t: &Theme, v: &Overlays) {
    let (client_w, client_h) = v.client;
    // Launcher (Ctrl+B Spazio).
    if let Some(l) = v.launcher {
        l.draw(d, t, (client_w, client_h));
    }

    // Coda delle indicizzazioni, sopra la barra di stato.
    index_queue_glue::draw(d, t, &v.index_queue);
    // Cerca file, Cerca nei file, popup dei simboli (src/control/app/finder_hooks.rs).
    let (ff, tf, sym) = v.finders;
    finder_hooks::draw(d, t, (client_w, client_h), ff, tf, sym);

    // Barra di ricerca (Ctrl+Shift+F).
    if let Some(s) = v.search {
        s.draw(d, t, (client_w, client_h));
    }

    if let Some(p) = v.ws_picker {
        p.draw(d, t);
    }
    // Popover «$env» (sotto al menu del profilo).
    if let Some(l) = &v.env_layout {
        env_popover::draw(d, t, v.env_pop, &v.env_view, l);
    }
    // Menu a comparsa: sopra a tutto.
    if let Some(m) = v.menu {
        m.draw(d, t);
    }
    // Foglio delle scorciatoie (Ctrl+B ?, F1): overlay modale sopra tutto.
    if let Some(s) = v.shortcuts {
        s.draw(d, t, v.client);
    }
    // Tooltip del pulsante sotto il mouse (src/control/app/tooltip.rs), anche sopra i menu.
    if let Some((r, text)) = &v.tip {
        crate::boundary::ui::tooltip::draw(d, t, *r, text);
    }
    // Suggerimento una tantum: sopra a tutto.
    if let Some(b) = &v.hint {
        crate::boundary::ui::tooltip::draw_bubble(d, t, b);
    }
}
