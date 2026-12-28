//! Disegno della finestra principale: barra del titolo, colonna di sinistra, pane, colonna
//! AGENTI, barra di stato, pannelli e menu sopra tutto.
//!
//! `paint` prepara prima tutto ciò che serve (in viste per zona, nello stesso ordine di sempre
//! rispetto alle sincronizzazioni che cambiano lo stato), poi disegna le zone una dopo l'altra:
//! colonna di sinistra, colonna AGENTI, pane, explorer, barra di stato, barra del titolo (tab e
//! pulsanti, src/control/app/titlebar.rs), pannelli, controlli della finestra e infine popup e
//! menu sopra tutto.

use super::file_finder_glue::FileFinderUi;
use super::ime::Composition;
use super::links::LinkHover;
use super::panes::PaneBody;
use super::symbol_glue::SymbolUi;
use super::text_finder_glue::TextFinderUi;
use super::{App, GAP, PaneState, SETTINGS_PAGE_WORKSPACE, STATUS_H, TAB_H, WS_BTN_W, anim_glue, browser_panel, conn_editor, drop_glue, finder_hooks, pane_drag, index_glue, index_queue_glue, paste_glue, search, selection, ssh_upload, titlebar, update_glue};
use super::anim_glue::Overlay;
use crate::boundary::platform::browser;
use crate::boundary::platform::gfx::{Draw, hex, rgb};
use crate::boundary::system::usage;
use crate::boundary::ui::aim;
use crate::boundary::ui::chat::usage::UsageBar;
use crate::boundary::ui::env_popover;
use crate::boundary::ui::header::{self, HeaderBtn};
use crate::boundary::ui::launcher::Launcher;
use crate::boundary::ui::menu::OpenMenu;
use crate::boundary::ui::structure;
use crate::boundary::ui::widgets;
use crate::control::workspace::{self, SidebarState};
use crate::entity::agent_env::AgentEnv;
use crate::entity::anim::OpenFx;
use crate::entity::geom::Color;
use crate::entity::i18n::tr;
use crate::entity::layout::{PaneId, Rect};
use crate::entity::style::glyph::{self, Size, Zone};
use crate::entity::style::{self, tones};
use crate::entity::theme::{Theme, state_color};
use std::collections::HashMap;
use std::time::Instant;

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
    /// Tema delle conversazioni.
    chat_theme: &'static Theme,
    /// La tastiera è del pane con il focus, non dell'editor o di un pannello.
    keyboard: bool,
    multi: bool,
    names: Vec<(PaneId, String)>,
    renaming: Option<(PaneId, String, bool)>,
    deck: Option<PaneId>,
    deck_ids: Vec<PaneId>,
    deck_labels: Vec<String>,
    header_hover: Option<(PaneId, HeaderBtn)>,
    /// Pane con il pulsante per passare fra conversazione e terminale.
    switches: Vec<(PaneId, header::Switch)>,
    /// Colore dello stato di ogni pane visibile (#104: può essere in transizione).
    states: Vec<(PaneId, Option<Color>)>,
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
    /// Consumo della conversazione con il focus, al posto di `usage_bar`.
    chat_usage: Option<UsageBar>,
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
    settings_hover: super::settings_glue::SettingsHover,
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
    /// Modale di scelta dell'app da cui importare connessioni SQL/SSH.
    import_picker: Option<&'a crate::boundary::ui::import_picker::ImportPicker>,
    tip: Option<(Rect, String)>,
    /// Riquadro del suggerimento una tantum (src/control/app/hints_glue.rs).
    hint: Option<crate::boundary::ui::tooltip::Bubble>,
    hint_close_hover: bool,
    fx: OverlayFx,
}

/// Effetti di comparsa delle superfici (opacità e scostamento) di questo frame.
struct OverlayFx {
    launcher: OpenFx,
    index_queue: OpenFx,
    finders: OpenFx,
    search: OpenFx,
    ws_picker: OpenFx,
    env: OpenFx,
    menu: OpenFx,
    shortcuts: OpenFx,
    import_picker: OpenFx,
    tooltip: OpenFx,
    hint: OpenFx,
    settings: OpenFx,
    usage: OpenFx,
    browser_errors: OpenFx,
    sub_agent: OpenFx,
}

/// Disegna `f` con l'effetto di apertura `fx` (opacità e scostamento verticale).
fn with_open_fx(d: &mut Draw, fx: OpenFx, f: impl FnOnce(&mut Draw)) {
    d.with_opacity(fx.alpha, |d| d.with_offset(0.0, fx.dy, f));
}

impl App {
    /// Effetti di comparsa delle superfici di questo frame (#104).
    fn overlay_fx(&self) -> OverlayFx {
        let finder = if self.ff.popup.is_some() {
            Some(Overlay::FileFinder)
        } else if self.tf.popup.is_some() {
            Some(Overlay::TextFinder)
        } else if self.sym.popup.is_some() {
            Some(Overlay::SymbolPopup)
        } else {
            None
        };
        let menu_up = self.menu.as_ref().is_some_and(|(m, _)| m.opens_up());
        OverlayFx {
            launcher: self.anim.overlay_fx(Overlay::Launcher, false),
            index_queue: self.anim.overlay_fx(Overlay::IndexQueue, false),
            finders: finder.map_or(OpenFx::NONE, |o| self.anim.overlay_fx(o, false)),
            search: self.anim.overlay_fx(Overlay::Search, false),
            ws_picker: self.anim.overlay_fx(Overlay::WsPicker, false),
            env: self.anim.overlay_fx(Overlay::Env, false),
            menu: self.anim.overlay_fx(Overlay::Menu, menu_up),
            shortcuts: self.anim.overlay_fx(Overlay::Shortcuts, false),
            import_picker: self.anim.overlay_fx(Overlay::ImportPicker, false),
            tooltip: self.anim.overlay_fx(Overlay::Tooltip, false),
            hint: self.anim.overlay_fx(Overlay::Hint, false),
            settings: self.anim.overlay_fx(Overlay::Settings, false),
            usage: self.anim.overlay_fx(Overlay::UsagePanel, false),
            browser_errors: self.anim.overlay_fx(Overlay::BrowserErrors, false),
            sub_agent: self.anim.overlay_fx(Overlay::SubAgent, false),
        }
    }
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
        // Micro-animazioni (#104): prima il tempo trascorso, poi le tracce nuove (superfici
        // appena aperte, cambio di stato degli agenti, tab attiva). Gli hover si aggiornano
        // dopo il disegno con i riquadri visti nel frame.
        let now = Instant::now();
        self.anim.advance(now);
        // Scheda del pannello impostazioni (src/control/app/conn_editor.rs): prima dei prestiti del frame.
        let settings_view = self.paint_sync();
        self.welcome_refresh();
        let flags = self.overlay_flags();
        self.anim.sync_overlays(&flags);
        self.anim.sync_states(self.theme, &self.panes);
        let ind_target = anim_glue::title_indicator_target(self);
        self.anim.sync_indicator(ind_target);
        let fx = self.overlay_fx();
        let covered = self.editor_covered();
        let usage_bar = self.usage_strip().zip(self.usage_target()).map(|(r, tg)| self.usage.view(r, tg.agent, &self.config));
        let (client_w, client_h) = self.client_dip();
        self.layout_chats();
        let mut panes_view = self.panes_view();
        let left = self.left_column_view();
        let agents = self.agents_view(self.pane_slot(), client_w);
        let status = self.status_line();
        let paste = self.paste_proposal_view();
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
            chat_usage: self.chat_usage_bar(),
        };
        panes_view.drop_pane = self.tree_drop_pane();
        // Pulsante e popover «$env» (src/control/app/env_glue.rs).
        panes_view.env_outdated = self.env_outdated_panes();
        // Barra del titolo unica (src/control/app/titlebar.rs): zone alla finestra e vista.
        self.publish_title_zones();
        let title = self.title_view(panels.usage_panel.is_some(), !panes_view.env_outdated.is_empty());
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
            import_picker: self.import_picker.as_ref(),
            tip: self.tip.shown.clone(),
            hint: self.hint_view(),
            hint_close_hover: self.hint_close_hover,
            fx: OverlayFx {
                launcher: fx.launcher,
                index_queue: fx.index_queue,
                finders: fx.finders,
                search: fx.search,
                ws_picker: fx.ws_picker,
                env: fx.env,
                menu: fx.menu,
                shortcuts: fx.shortcuts,
                import_picker: fx.import_picker,
                tooltip: fx.tooltip,
                hint: fx.hint,
                settings: fx.settings,
                usage: fx.usage,
                browser_errors: fx.browser_errors,
                sub_agent: fx.sub_agent,
            },
        };
        // Etichetta col nome del terminale trascinato per l'intestazione, accanto al mouse.
        let drag_label = self.pane_drag.as_ref().filter(|d| d.active).map(|d| (self.pane_name(d.id), d.pos.0, d.pos.1));
        let (link_hover, ime) = (self.link_hover.as_ref(), self.ime.as_ref());
        let aim_float = self.aim_float_on();
        let aim_targets = if covered || !(aim_float || self.explorer.prompt_shown()) { Vec::new() } else { self.prompt_aim_targets() };
        let aim_secs = self.anim.aim_secs(now);
        let mut aim_from = None;
        let panes = &self.panes;
        let welcome = &self.welcome;
        let t = self.theme;
        let et = self.editor_theme;
        let explorer = &mut self.explorer;
        explorer.set_caret_covered(covered);
        // Sfondi sotto il mouse in dissolvenza: alfa del frame corrente e riquadri da registrare.
        self.renderer.set_anim_hover(self.anim.enabled, self.anim.hover_alphas());
        // Fondo della finestra fra pane e colonne: livello `canvas` (src/entity/style.rs).
        let _ = self.renderer.frame(self.win, hex(tones(t).canvas), |d| {
            draw_left_column(d, t, &left);
            draw_agents_column(d, t, &agents);
            draw_panes(d, t, &panes_view, panes, link_hover, ime);
            draw_empty_hint(d, t, &panes_view, welcome);
            // Explorer a destra ed editor (sopra l'area dei pane).
            explorer.draw(d, t, et);
            // Con il mouse su «Invia» la freccia indica dove arriverà il prompt.
            aim_from = explorer.prompt_send_aim().filter(|_| explorer.dragging().is_none());
            if aim_from.is_some() || aim_float {
                aim::light(d, t, &aim_targets);
            }
            if let Some(b) = aim_from {
                let routes: Vec<_> = aim_targets.iter().map(|g| aim::Route::new(b, *g, 4.0)).collect();
                aim::arrows(d, t, &routes, (0.0, 0.0), aim_secs);
            }
            // Bordo della colonna di sinistra sotto il mouse o trascinato.
            if let Some(r) = left_edge_hi {
                d.fill(r.x + 2.0, r.y, 3.0, r.h, hex(t.accent));
            }
            if let Some(p) = &paste {
                paste_glue::draw(d, t, p);
            }
            draw_status_bar(d, t, &status, explorer.dragging());
            titlebar::draw_title_bar(d, t, &title, panes);
            draw_panels(d, t, &panels, &fx);
            // Controlli della finestra sopra i pannelli: restano sempre utilizzabili, tranne con
            // il pannello impostazioni aperto, che li copre.
            if panels.settings.is_none() {
                titlebar::draw_caption(d, t, &title);
            }
            if let Some((name, x, y)) = &drag_label {
                header::draw_drag_label(d, t, name, *x, *y);
            }
            draw_overlays(d, t, &overlays);
        });
        let seen = self.renderer.take_hover_seen();
        self.anim.sync_hover(&seen);
        // Dalla finestra staccata la freccia passa sopra le due finestre.
        let across = self.aim_float_draw(&aim_targets, aim_secs);
        self.anim.sync_aim(across || (aim_from.is_some() && !aim_targets.is_empty()), now);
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
        self.sync_chat_usage();
        // Subagent: pane con Claude Code da osservare (src/control/app/subagent_glue.rs).
        self.sync_subagents();
        // Fatti della sessione di destinazione: pane con un agente da osservare (src/control/app/session_facts_glue.rs).
        self.sync_session_facts();
        // Finestra del prompt: etichetta della destinazione (src/control/app/prompt_glue.rs).
        self.prompt_sync_view();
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
        let states = rects
            .iter()
            .map(|(id, _)| (*id, self.pane_state_color(self.theme, *id, self.panes.get(id).and_then(|p| p.state.as_deref()))))
            .collect();
        PanesView {
            chat_theme: self.chat_theme,
            area,
            focus: tab.layout.focus,
            keyboard: self.ime_target(),
            multi: rects.len() > 1,
            switches: rects.iter().filter_map(|(id, _)| Some((*id, self.header_switch(*id)?))).collect(),
            rects,
            names,
            renaming: self.rename.as_ref().map(|r| (r.id, r.text.clone(), r.selected)),
            deck: tab.deck,
            deck_ids,
            deck_labels,
            header_hover: self.header_hover,
            states,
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
            settings_tabs: settings
                .filter(|_| self.settings_page != SETTINGS_PAGE_WORKSPACE)
                .map(|r| (self.settings_page, self.settings_tab_rects(r))),
            settings_title: if self.settings_page == SETTINGS_PAGE_WORKSPACE { self.ws_settings_title() } else { "Impostazioni".to_string() },
            settings_hover: self.settings_hover,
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
                let title = match (p.chat(), p.app(), p.title()) {
                    (Some(chat), _, _) => chat.engine.name().to_string(),
                    (None, Some(app), _) => app.to_string(),
                    (None, None, "") => "shell".to_string(),
                    (None, None, title) => title.to_string(),
                };
                let state = shown_state(p).map(|s| format!(" · {s}")).unwrap_or_default();
                let (subs, open) = self.sub_rows(id);
                Some(workspace::AgentRow {
                    title: format!("{title}{state}"),
                    sub: format!("{} · {} · {}", p.label(), self.tabs[ti].name, workspace::basename(&p.cwd)),
                    dot: self.pane_state_color(t, id, p.state.as_deref()),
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
        let mut s = format!("● {}", p.label());
        if let Some(app) = p.chat().map(|c| c.engine.name()).or(p.app()) {
            s.push_str(&format!("  ·  {app}"));
        }
        if let Some(st) = shown_state(p) {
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

/// Stato in colonna Agenti e barra di stato: per i terminali quello dichiarato dall'agente, per una
/// conversazione l'etichetta dell'intestazione («al lavoro»), assente a riposo.
fn shown_state(p: &PaneState) -> Option<&str> {
    match p.chat() {
        Some(_) => style::state_label(p.state.as_deref()).map(tr),
        None => p.state.as_deref(),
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
    // Riga «Workspace» con il pulsante «/»; in compressa resta la striscia col ».
    if ws_label.w > 0.0 {
        d.fill(ws_label.x, ws_label.y, ws_label.w, ws_label.h, hex(o.chrome));
        if sidebar.collapsed {
            widgets::icon(d, glyph::OPEN_PANE, Rect::new(ws_label.x, ws_label.y, ws_label.w, ws_label.h), Size::Header, hex(t.muted));
        } else {
            // Etichetta di sezione: Semibold 11, senza maiuscolo forzato (src/boundary/ui/structure.rs).
            structure::section_label(d, t, crate::entity::i18n::tr("Workspace"), ws_label.x + style::COLUMN_PAD_X, ws_label.y, ws_label.w - 44.0 - WS_BTN_W, ws_label.h, 1.0);
            // «+»: nuovo workspace (cartella, poi programma).
            let ax = ws_label.x + ws_label.w - 30.0 - WS_BTN_W;
            widgets::icon_button(
                d,
                t,
                Rect::new(ax, ws_label.y + 3.0, WS_BTN_W, ws_label.h - 6.0),
                glyph::ADD,
                Size::Column,
                Zone::Chrome,
                ws_add_hover,
                hex(if ws_add_hover { t.fg } else { t.muted }),
            );
            widgets::icon(
                d,
                glyph::CLOSE_PANE,
                Rect::new(ws_label.x + ws_label.w - 30.0, ws_label.y, 30.0, ws_label.h),
                Size::Header,
                hex(t.muted),
            );
        }
    }
    // Colonna compressa: iniziale del workspace attivo in un riquadro con l'accento e pallino di stato.
    if ws_letter.w > 0.0 {
        d.fill(ws_letter.x, ws_letter.y, ws_letter.w, ws_letter.h, hex(t.accent));
        let letter: String = ws_name.chars().next().map(|c| c.to_uppercase().collect()).unwrap_or_else(|| "?".into());
        let lw = d.r.ui_text_width(&letter);
        d.ui_text(&letter, ws_letter.x + (ws_letter.w - lw) / 2.0, ws_letter.y + 4.0, ws_letter.w, 20.0, hex(t.base));
        if let Some(c) = ws_dot {
            d.ellipse(ws_letter.x + ws_letter.w - 2.5, ws_letter.y + 1.5, 4.5, 4.5, c, None);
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
    // Riquadro arrotondato rientrato di 4, come le righe, con fondo `hover_chrome` (`selected` sotto il mouse, in
    // dissolvenza #104).
    let b = style::ws_box(ws_sel);
    d.fill_round(b.x, b.y, b.w, b.h, style::RADIUS_POPUP, hex(o.hover_chrome));
    d.fill_hover(ws_sel_hover, b.x, b.y, b.w, b.h, style::RADIUS_POPUP, hex(o.selected));
    widgets::icon(d, glyph::CHEVRON_DOWN, Rect::new(ws_sel.x + 9.0, ws_sel.y, 18.0, ws_sel.h), Size::Header, hex(t.muted));
    d.ellipse(ws_sel.x + 32.0, ws_sel.y + 18.0, style::DOT / 2.0, style::DOT / 2.0, ws_dot.unwrap_or(hex(t.muted)), None);
    // Con la «×» il testo si ferma prima del pulsante.
    let text_end = if ws_gear.w > 0.0 { ws_gear.x - 2.0 } else { ws_sel.x + ws_sel.w - if ws_closable { WS_BTN_W + 6.0 } else { 0.0 } };
    let name_max = (text_end - ws_sel.x - 54.0).max(40.0);
    // Nome del workspace in Semibold, come nel mockup.
    let name = workspace::fit_text(ws_name, name_max, |s: &str| d.r.ui_text_width_sized(s, style::FONT_BODY, true));
    let name_w = d.r.ui_text_width_sized(&name, style::FONT_BODY, true);
    d.push_clip(ws_sel.x, ws_sel.y, text_end - ws_sel.x - 1.0, ws_sel.h - 1.0);
    d.ui_text_sized(&name, ws_sel.x + 44.0, ws_sel.y - 1.0, name_max, ws_sel.h, hex(if empty { crate::entity::style::secondary(t) } else { t.fg }), style::FONT_BODY, true);
    let fx = ws_sel.x + 44.0 + name_w + 10.0;
    // Il percorso si accorcia con «…» all'inizio; se non ci sta nemmeno così, sparisce.
    let folder = workspace::fit_path(ws_folder, text_end - 10.0 - fx, |s: &str| d.r.ui_text_width(s));
    if fx + 24.0 < text_end - 10.0 && folder.chars().count() > 1 {
        d.ui_text(&folder, fx, style::center_y(ws_sel.y, ws_sel.h, 18.0), text_end - 10.0 - fx, 18.0, hex(crate::entity::style::secondary(t)));
    }
    d.pop_clip();
    // Ingranaggio: impostazioni del workspace attivo (hover `border`, visibile sul riquadro).
    if ws_gear.w > 0.0 {
        let pressed = ws_gear_hover && d.primary_down();
        let bg = if pressed { crate::entity::theme::mix(o.border, t.fg, glyph::PRESS_K) } else { o.border };
        d.fill_hover(ws_gear_hover, ws_gear.x, ws_sel.y + 6.0, WS_BTN_W, ws_sel.h - 12.0, style::RADIUS_CONTROL, hex(bg));
        widgets::icon(d, glyph::SETTINGS, Rect::new(ws_gear.x, ws_sel.y + 6.0, WS_BTN_W, ws_sel.h - 12.0), Size::Column, hex(if ws_gear_hover { t.fg } else { t.muted }));
    }
    // «×»: chiude il workspace attivo (rossa sotto il puntatore).
    if ws_closable {
        let cx = ws_sel.x + ws_sel.w - WS_BTN_W - 4.0;
        let pressed = ws_close_hover && d.primary_down();
        let bg = if pressed { crate::entity::theme::mix(o.border, t.fg, glyph::PRESS_K) } else { o.border };
        d.fill_hover(ws_close_hover, cx, ws_sel.y + 6.0, WS_BTN_W - 2.0, ws_sel.h - 12.0, style::RADIUS_CONTROL, hex(bg));
        widgets::icon(d, glyph::CANCEL, Rect::new(cx, ws_sel.y + 6.0, WS_BTN_W - 2.0, ws_sel.h - 12.0), Size::Header, hex(if ws_close_hover { t.err } else { t.muted }));
    }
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
        // Le conversazioni hanno un tema loro, cornice e intestazione comprese.
        let t = if p.chat().is_some() { v.chat_theme } else { t };
        let name = names.iter().find(|(i, _)| i == id).map_or("shell", |(_, n)| n.as_str());
        let editing = renaming.as_ref().filter(|(i, _, _)| i == id).map(|(_, t, s)| (t.as_str(), *s));
        let deck_view = (Some(*id) == *deck).then(|| (deck_labels.as_slice(), deck_ids.iter().position(|p| p == id).unwrap_or(0)));
        // Stato dell'agente: pallino ed etichetta nell'intestazione, barretta in cima al pane.
        let state = v.states.iter().find(|(pid, _)| pid == id).and_then(|(_, c)| *c);
        header::draw_frame(d, t, *r, style::pane_accent(*id == focus, multi), state);
        // Conversazione: agente, poi titolo.
        let (name, title) = match p.chat() {
            Some(chat) => (chat.engine.name(), Some(name).filter(|n| *n != chat.engine.name())),
            None => (name, None),
        };
        let view = header::HeaderView {
            name,
            title,
            focused: *id == focus,
            state: state.zip(style::state_label(p.state.as_deref())),
            editing,
            hover: header_hover.filter(|(p, _)| p == id).map(|(_, b)| b),
            deck: deck_view,
            restart: env_outdated.contains(id),
            switch: v.switches.iter().find(|(pid, _)| pid == id).map(|(_, s)| *s),
        };
        header::draw(d, t, *r, &view);
        let b = header::body_rect(*r);
        let g = header::term_rect(*r);
        match &p.body {
            PaneBody::Term(p) => d.pane(&p.vt, g.x, g.y, g.w, g.h, *id == focus),
            PaneBody::Chat(c) => c.view.draw(d, t, c.engine, &c.conversation, *id == focus && v.keyboard),
        }
        if let Some((_, text, frac)) = upload_view.as_ref().filter(|(pid, _, _)| pid == id) {
            ssh_upload::draw_strip(d, t, b, text, *frac);
        }
        // Link sotto il puntatore: sottolineato.
        if let Some(h) = link_hover.filter(|h| h.pane == *id) {
            d.link_underline(g.x, g.y, h.start, h.end, h.row, hex(t.accent));
        }
        // Composizione IME in linea sul cursore del pane con focus (una conversazione la disegna
        // nel suo campo).
        if *id == focus
            && let Some(p) = p.term()
            && let (Some(comp), Some(cur)) = (ime, p.vt.cursor.filter(|_| !p.vt.in_copy_mode()))
        {
            d.push_clip(g.x, g.y, g.w, g.h);
            d.ime_composition(g.x, g.y, (cur.x, cur.y), &comp.text, &comp.attrs, comp.caret, rgb(p.vt.fg), rgb(p.vt.bg));
            d.pop_clip();
        }
        if let Some(p) = p.term().filter(|p| p.vt.in_copy_mode()) {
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
        d.ui_text(msg, area.cx() - mw / 2.0, area.cy() - 22.0, mw + 4.0, 22.0, hex(crate::entity::style::secondary(t)));
        let hw = d.r.ui_text_width(hint);
        d.ui_text(hint, area.cx() - hw / 2.0, area.cy() + 2.0, hw + 4.0, 22.0, hex(crate::entity::style::secondary(t)));
    }
}

/// Barra di stato: testo, indicatori (aggiornamento, indici, coda degli invii), voce trascinata
/// dall'albero e barra consumo agenti.
fn draw_status_bar(d: &mut Draw, t: &Theme, v: &StatusView, dragging: Option<(&[std::path::PathBuf], f32, f32)>) {
    let y = v.client_h - STATUS_H;
    let o = tones(t);
    d.fill(0.0, y, 10000.0, STATUS_H, hex(o.chrome));
    d.ui_text(&v.status, style::STATUS_PAD_X, style::text_top(y, STATUS_H), 10000.0, STATUS_H, hex(t.fg));
    update_glue::draw(d, t, &v.update_badge);
    index_glue::draw(d, t, &v.index_badge);
    drop_glue::draw(d, t, &v.queue_view);
    drop_glue::draw_dragged(d, t, dragging);
    // Barra consumo agenti.
    if let Some(v) = &v.usage_bar {
        usage::draw(d, t, v);
    }
    if let Some(u) = &v.chat_usage {
        u.draw(d, t);
    }
}

/// Pannelli consumo, errori del browser e subagent, poi il pannello impostazioni con la scheda.
fn draw_panels(d: &mut Draw, t: &Theme, v: &Panels, fx: &OverlayFx) {
    let (client_w, client_h) = (v.client_w, v.client_h);
    if let Some(v) = &v.usage_panel {
        with_open_fx(d, fx.usage, |d| crate::boundary::ui::usage_panel::draw(d, t, v, client_w, client_h));
    }
    if let Some(v) = &v.browser_errors_view {
        with_open_fx(d, fx.browser_errors, |d| browser_panel::draw(d, t, v, client_w, client_h));
    }
    if let Some(v) = &v.sub_panel_view {
        with_open_fx(d, fx.sub_agent, |d| crate::boundary::ui::subagent_panel::draw(d, t, v, client_w, client_h));
    }

    // Pannello impostazioni (src/control/app/settings_glue.rs).
    if let Some(r) = &v.settings {
        let tabs = v.settings_tabs.as_ref().map(|(page, tabs)| (*page, tabs.as_slice()));
        with_open_fx(d, fx.settings, |d| {
            super::settings_glue::draw_frame(d, t, *r, (client_w, client_h), &v.settings_title, tabs, v.settings_hover);
            if let Some(sv) = &v.settings_view {
                conn_editor::draw(d, t, sv);
            }
        });
    }
}

/// Sopra tutto: launcher, coda delle indicizzazioni, popup Cerca, ricerca nel terminale, scelta
/// del workspace, popover «$env», menu a comparsa e tooltip.
fn draw_overlays(d: &mut Draw, t: &Theme, v: &Overlays) {
    let (client_w, client_h) = v.client;
    // Launcher (Ctrl+B Spazio).
    if let Some(l) = &v.launcher {
        with_open_fx(d, v.fx.launcher, |d| l.draw(d, t, (client_w, client_h)));
    }

    // Coda delle indicizzazioni, sopra la barra di stato.
    with_open_fx(d, v.fx.index_queue, |d| index_queue_glue::draw(d, t, &v.index_queue, v.client));
    // Cerca file, Cerca nei file, popup dei simboli (src/control/app/finder_hooks.rs).
    let (ff, tf, sym) = v.finders;
    with_open_fx(d, v.fx.finders, |d| finder_hooks::draw(d, t, (client_w, client_h), ff, tf, sym));

    // Barra di ricerca (Ctrl+Shift+F).
    if let Some(s) = v.search {
        with_open_fx(d, v.fx.search, |d| s.draw(d, t, (client_w, client_h)));
    }

    if let Some(p) = v.ws_picker {
        with_open_fx(d, v.fx.ws_picker, |d| p.draw(d, t));
    }
    // Popover «$env» (sotto al menu del profilo).
    if let Some(l) = &v.env_layout {
        with_open_fx(d, v.fx.env, |d| env_popover::draw(d, t, v.env_pop, &v.env_view, l));
    }
    // Menu a comparsa: sopra a tutto.
    if let Some(m) = v.menu {
        with_open_fx(d, v.fx.menu, |d| m.draw(d, t));
    }
    // Foglio delle scorciatoie (Ctrl+B ?, F1): overlay modale sopra tutto.
    if let Some(s) = v.shortcuts {
        with_open_fx(d, v.fx.shortcuts, |d| s.draw(d, t, v.client));
    }
    // Modale di scelta dell'applicazione per l'importazione di connessioni SQL/SSH.
    if let Some(p) = v.import_picker {
        with_open_fx(d, v.fx.import_picker, |d| p.draw(d, t, v.client));
    }
    // Tooltip del pulsante sotto il mouse (src/control/app/tooltip.rs), anche sopra i menu.
    if let Some((r, text)) = &v.tip {
        with_open_fx(d, v.fx.tooltip, |d| crate::boundary::ui::tooltip::draw(d, t, *r, text));
    }
    // Suggerimento una tantum: sopra a tutto.
    if let Some(b) = &v.hint {
        with_open_fx(d, v.fx.hint, |d| crate::boundary::ui::tooltip::draw_bubble(d, t, b, v.hint_close_hover));
    }
}
