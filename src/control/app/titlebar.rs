//! Barra del titolo unica (#103): icona e titolo, tab dei terminali con «» N», «+» e menu,
//! pulsanti dell'app (`$env`, consumo, esplora file, strumenti, impostazioni) e i controlli
//! della finestra disegnati dall'app.
//!
//! Geometria pura in `src/entity/titlebar.rs`, disegno in `src/boundary/ui/titlebar.rs`. Dopo
//! ogni disegno l'app pubblica alla finestra le zone del titolo (`Window::set_title_zones`):
//! gli spazi vuoti trascinano la finestra, l'icona apre il menu di sistema, i controlli li
//! gestisce la finestra (hover e click arrivano come messaggi della cornice, non come eventi).

use super::{App, MORE_W, PaneState, TAB_H, pane_drag};
use crate::boundary::platform::gfx::{Draw, hex};
use crate::boundary::ui::header;
use crate::boundary::ui::titlebar as ui;
use crate::control::workspace::{self, Program};
use crate::entity::layout::{PaneId, Rect};
use crate::entity::style::{self, TITLE_TAB_GAP, tones};
use crate::entity::theme::{Theme, state_color};
use crate::entity::titlebar::{self as tb, CaptionState, Fixed};
use std::collections::HashMap;

/// Pulsante della barra del titolo (non le tab né i controlli della finestra).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum TitleBtn {
    Env,
    Usage,
    Explorer,
    Tools,
    Settings,
    /// «» N»: menu con tutti i terminali.
    More,
    /// «+»: nuovo terminale nel workspace.
    Plus,
    /// Menu dei terminali (`ChevronDown`): altri programmi, workspace e worktree.
    Menu,
}

/// Tab della barra calcolate: tab visibili, pulsante «» N» con il numero di terminali rimasti
/// fuori, «+» e menu.
pub(super) struct TabBar {
    pub(super) tabs: Vec<(PaneId, String, Rect)>,
    pub(super) more: Option<(Rect, usize)>,
    pub(super) plus: Rect,
    pub(super) menu: Rect,
}

/// Cosa serve per disegnare la barra, preso prima dei prestiti del frame.
pub(super) struct TitleView {
    fixed: Fixed,
    title: String,
    bar: TabBar,
    focus: PaneId,
    parked: Vec<PaneId>,
    tab_close_hover: Option<PaneId>,
    tab_hover: Option<PaneId>,
    /// Rettangolo attuale dell'indicatore della tab attiva (scorre cambiando tab, #104).
    indicator: Option<Rect>,
    /// Colore dello stato di ogni pane per i pallini delle tab (in transizione fra stati, #104).
    dots: HashMap<PaneId, Option<crate::boundary::platform::gfx::Color>>,
    /// Tab in background su cui si rilascerebbe il terminale trascinato per l'intestazione.
    swap_tab: Option<PaneId>,
    hover: Option<TitleBtn>,
    client_w: f32,
    px_per_dip: f32,
    usage_open: bool,
    explorer_visible: bool,
    env_label: String,
    env_open: bool,
    env_in_use: bool,
    env_warn: bool,
    caption: CaptionState,
}

impl App {
    /// Parti fisse della barra (icona, titolo, pulsanti dell'app, controlli).
    pub(super) fn title_fixed(&self) -> Fixed {
        let label_w = self.renderer.ui_text_width(&self.env_button_label());
        tb::fixed(self.client_dip().0, self.sidebar_w(), label_w)
    }

    /// Tab della barra: dall'inizio dell'area dei pane fino a «$env» (con il browser aperto fino
    /// al bordo del terminale); quelle che non ci stanno si scelgono dal menu «» N».
    pub(super) fn tab_bar(&self) -> TabBar {
        let f = self.title_fixed();
        let x0 = f.tabs_x;
        let right = if self.browser_shown {
            let a = self.pane_area();
            (a.x + a.w).min(f.env.x - 4.0)
        } else {
            f.env.x - 4.0
        };
        let avail = (right - x0 - tb::PLUS_GAP - 2.0 * style::TITLE_TAB_BTN).max(0.0);
        let panes = self.tab_panes();
        let focus = self.tabs[self.active].layout.focus;
        let labels: Vec<String> = panes.iter().map(|id| self.tab_label(*id)).collect();
        let widths: Vec<f32> = labels.iter().map(|l| tb::tab_width(self.renderer.ui_text_width(l)).min(avail.max(40.0))).collect();
        let active = panes.iter().position(|p| *p == focus).unwrap_or(0);
        let (shown, overflow) = workspace::fit_tabs(&widths, active, avail, TITLE_TAB_GAP, MORE_W);
        let mut x = x0;
        let mut tabs = Vec::new();
        for i in shown.iter().copied() {
            let w = widths[i].min((avail - (x - x0) - if overflow { MORE_W } else { 0.0 }).max(40.0));
            tabs.push((panes[i], labels[i].clone(), tb::tab_rect(x, w)));
            x += w + TITLE_TAB_GAP;
        }
        let more = overflow.then(|| {
            let r = tb::tab_rect(x, MORE_W - TITLE_TAB_GAP);
            x += MORE_W;
            (r, panes.len() - shown.len())
        });
        let end = if tabs.is_empty() && more.is_none() { x0 } else { x - TITLE_TAB_GAP };
        let (plus, menu) = tb::plus_menu(end);
        TabBar { tabs, more, plus, menu }
    }

    /// Pulsante della barra sotto il punto.
    pub(super) fn title_btn_at(&self, x: f32, y: f32) -> Option<TitleBtn> {
        if !(0.0..TAB_H).contains(&y) {
            return None;
        }
        self.title_buttons().into_iter().find(|(_, r)| r.contains(x, y)).map(|(b, _)| b)
    }

    /// Pulsanti della barra con i loro riquadri.
    fn title_buttons(&self) -> Vec<(TitleBtn, Rect)> {
        let f = self.title_fixed();
        let bar = self.tab_bar();
        let mut out = vec![
            (TitleBtn::Env, f.env),
            (TitleBtn::Usage, f.usage),
            (TitleBtn::Explorer, f.explorer),
            (TitleBtn::Tools, f.tools),
            (TitleBtn::Settings, f.settings),
            (TitleBtn::Plus, bar.plus),
            (TitleBtn::Menu, bar.menu),
        ];
        if let Some((r, _)) = bar.more {
            out.push((TitleBtn::More, r));
        }
        out
    }

    /// Click nella barra del titolo (`y` < [`TAB_H`]): pulsanti, poi tab. Gli spazi vuoti e i
    /// controlli della finestra non arrivano qui (li gestisce la finestra).
    pub(super) fn click_title_bar(&mut self, x: f32, y: f32) {
        if let Some(b) = self.title_btn_at(x, y) {
            self.title_hover = None;
            match b {
                TitleBtn::Settings => self.open_settings(),
                TitleBtn::Tools => self.open_tools_menu(),
                TitleBtn::Explorer => self.toggle_explorer(),
                TitleBtn::Usage => {
                    self.usage_panel.open();
                    self.invalidate();
                }
                TitleBtn::Env => self.env_toggle(),
                TitleBtn::More => {
                    let x = self.tab_bar().more.map_or(x, |(r, _)| r.x);
                    self.tabs_menu(x, TAB_H);
                }
                TitleBtn::Plus => self.new_shell(Program::Shell),
                TitleBtn::Menu => {
                    let x = self.tab_bar().menu.x;
                    self.plus_menu(x, TAB_H);
                }
            }
            return;
        }
        let Some((id, on_close)) = self.tab_item_at(x, y) else { return };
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
    }

    /// Tab della barra sotto il punto: (terminale, sulla sua «×»).
    pub(super) fn tab_item_at(&self, x: f32, y: f32) -> Option<(PaneId, bool)> {
        if y >= TAB_H || self.settings.is_some() {
            return None;
        }
        let bar = self.tab_bar();
        let (id, _, r) = bar.tabs.iter().find(|(_, _, r)| r.contains(x, y))?;
        Some((*id, tb::tab_close(*r).contains(x, y)))
    }

    /// Pulsante «$env»: anche ancora del popover delle variabili.
    pub(super) fn env_button_rect(&self) -> Rect {
        self.title_fixed().env
    }

    /// Pubblica alla finestra le zone della barra. Con un menu o un popup aperto gli spazi
    /// vuoti non trascinano: il click arriva all'app, che chiude il popup come prima.
    pub(super) fn publish_title_zones(&self) {
        let f = self.title_fixed();
        let bar = self.tab_bar();
        let popup = self.menu.is_some() || self.launcher.is_some() || self.ws_picker.is_some() || self.env.open || self.finders_open() || self.shortcuts.is_some();
        let mut zones = tb::zones(&f, bar.menu.x + bar.menu.w, !popup);
        // Con le impostazioni aperte i controlli della finestra non si vedono e non si premono.
        if self.settings.is_some() {
            zones.minimize = Rect::new(0.0, 0.0, 0.0, 0.0);
            zones.maximize = Rect::new(0.0, 0.0, 0.0, 0.0);
            zones.close = Rect::new(0.0, 0.0, 0.0, 0.0);
        }
        self.win.set_title_zones(zones);
    }

    /// Suggerimento dei pulsanti e delle tab della barra (stesse zone del click).
    pub(super) fn title_tooltip(&self, x: f32, y: f32) -> Option<(Rect, String)> {
        use crate::entity::keymap::Action;
        let tr = crate::entity::i18n::tr;
        let with_key = |text: &'static str, a: Action| match self.keymap.shortcut(a) {
            Some(k) => format!("{} ({k})", tr(text)),
            None => tr(text).to_string(),
        };
        if let Some(b) = self.title_btn_at(x, y) {
            let r = self.title_buttons().into_iter().find(|(k, _)| *k == b).map(|(_, r)| r)?;
            let text = match b {
                TitleBtn::Settings => with_key("Impostazioni", Action::Settings),
                TitleBtn::Tools => tr("Strumenti").to_string(),
                TitleBtn::Explorer => with_key("Esplora file", Action::Explorer),
                TitleBtn::Usage => with_key("Consumo degli agenti", Action::Usage),
                TitleBtn::Env => {
                    let n = self.env_outdated_panes().len();
                    if n > 0 {
                        crate::entity::i18n::fill("Variabili d'ambiente degli agenti · {} da riavviare", &[&n.to_string()])
                    } else {
                        tr("Variabili d'ambiente degli agenti").to_string()
                    }
                }
                TitleBtn::More => tr("Tutti i terminali del workspace").to_string(),
                TitleBtn::Plus => tr("Nuovo terminale nel workspace").to_string(),
                TitleBtn::Menu => tr("Altri programmi, workspace e worktree").to_string(),
            };
            return Some((r, text));
        }
        // «×» di una tab.
        let bar = self.tab_bar();
        let (_, _, r) = bar.tabs.iter().find(|(_, _, r)| r.contains(x, y))?;
        let c = tb::tab_close(*r);
        c.contains(x, y).then(|| (c, tr("Chiudi il terminale").to_string()))
    }

    /// Vista della barra per il disegno.
    pub(super) fn title_view(&self, usage_open: bool, env_warn: bool) -> TitleView {
        let swap_tab = self.pane_drag.as_ref().filter(|d| d.active).and_then(|d| d.target).and_then(pane_drag::DropTarget::tab);
        let dots = self
            .panes
            .iter()
            .map(|(id, p)| (*id, self.pane_state_color(self.theme, *id, p.state.as_deref())))
            .collect();
        TitleView {
            fixed: self.title_fixed(),
            title: self.win.title(),
            bar: self.tab_bar(),
            focus: self.tabs[self.active].layout.focus,
            parked: self.tabs[self.active].parked.clone(),
            tab_close_hover: self.tab_close_hover,
            tab_hover: self.tab_hover,
            indicator: self.anim.indicator_rect(),
            dots,
            swap_tab,
            hover: self.title_hover,
            client_w: self.client_dip().0,
            px_per_dip: self.renderer.dpi / 96.0,
            usage_open,
            explorer_visible: self.explorer.visible,
            env_label: self.env_button_label(),
            env_open: self.env.open,
            env_in_use: self.config.agent_env.active_count() > 0,
            env_warn,
            caption: self.win.caption_state(),
        }
    }
}

/// Barra del titolo: fondo `chrome` con il filo `border` sotto, icona e titolo, tab, «» N»,
/// «+», menu, pulsanti dell'app e separatore. I controlli della finestra li disegna
/// [`draw_caption`], sopra i pannelli.
pub(super) fn draw_title_bar(d: &mut Draw, t: &Theme, v: &TitleView, panes: &HashMap<PaneId, PaneState>) {
    let o = tones(t);
    let f = &v.fixed;
    let active = v.caption.active;
    d.fill(0.0, 0.0, v.client_w, TAB_H, hex(o.chrome));
    d.fill(0.0, TAB_H - 1.0, v.client_w, 1.0, hex(o.border));
    ui::app_icon(d, f.icon, v.px_per_dip);
    ui::title_text(d, t, f.title, &v.title, active);

    for (id, label, r) in &v.bar.tabs {
        let hover = v.tab_hover == Some(*id);
        let look = style::TabLook::of(*id == v.focus, hover, v.parked.contains(id));
        let dot = v.dots.get(id).copied().flatten().or_else(|| state_color(t, panes.get(id).and_then(|p| p.state.as_deref())));
        let close = (*id == v.focus || hover).then_some(v.tab_close_hover == Some(*id));
        let ind = (*id == v.focus).then(|| v.indicator).flatten();
        ui::tab(d, t, &o, *r, look, ind, label, dot, close);
        if v.swap_tab == Some(*id) {
            header::draw_drop_target(d, t, *r, style::RADIUS_POPUP);
        }
    }
    let hover = |b: TitleBtn| v.hover == Some(b);
    // Terminali che non ci stanno: pulsante del menu con tutti i terminali.
    if let Some((r, hidden)) = &v.bar.more {
        let c = if hover(TitleBtn::More) { o.selected } else { o.hover_chrome };
        d.fill_round(r.x, r.y, r.w, r.h, style::RADIUS_POPUP, hex(c));
        d.ui_text(&format!("» {hidden}"), r.x + 8.0, style::text_top(r.y, r.h), r.w - 8.0, r.h, hex(t.fg));
    }
    let p = v.bar.plus;
    let c = ui::button(d, t, &o, p, hover(TitleBtn::Plus), false, active);
    crate::boundary::ui::widgets::icon(d, crate::entity::style::glyph::ADD, p, crate::entity::style::glyph::Size::Title, c);
    let m = v.bar.menu;
    let c = ui::button(d, t, &o, m, hover(TitleBtn::Menu), false, active);
    crate::boundary::ui::widgets::icon(d, crate::entity::style::glyph::CHEVRON_DOWN, m, crate::entity::style::glyph::Size::Header, c);
    draw_app_buttons(d, t, v);
    ui::separator(d, &o, f.sep);
}

/// Pulsanti dell'app: «$env» (pallino `warn` se un agente va riavviato per le variabili),
/// consumo, esplora file, strumenti, impostazioni.
fn draw_app_buttons(d: &mut Draw, t: &Theme, v: &TitleView) {
    let o = tones(t);
    let f = &v.fixed;
    let active = v.caption.active;
    let hover = |b: TitleBtn| v.hover == Some(b);
    let r = f.env;
    let c = ui::button(d, t, &o, r, hover(TitleBtn::Env) || v.env_open, v.env_open || v.env_in_use, active);
    d.ui_text(&v.env_label, tb::env_text_x(r), style::text_top(r.y, r.h), r.w, r.h, c);
    if v.env_warn {
        d.ellipse(r.x + r.w - 6.0, r.y + 8.0, 3.0, 3.0, hex(t.warn), None);
    }
    // Glifi di Segoe Fluent Icons a 14 DIP centrati nei pulsanti (con la scala delle icone).
    let app_icon = |d: &mut Draw, code: char, r: Rect, c| {
        crate::boundary::ui::widgets::icon(d, code, r, crate::entity::style::glyph::Size::Title, c);
    };
    use crate::entity::style::glyph;
    let r = f.usage;
    let c = ui::button(d, t, &o, r, hover(TitleBtn::Usage), v.usage_open, active);
    app_icon(d, glyph::DIAGNOSTIC, r, c);
    let r = f.explorer;
    let h = hover(TitleBtn::Explorer);
    let c = ui::button(d, t, &o, r, h, v.explorer_visible, active);
    app_icon(d, glyph::FOLDER, r, c);
    let r = f.tools;
    let c = ui::button(d, t, &o, r, hover(TitleBtn::Tools), false, active);
    app_icon(d, glyph::REPAIR, r, c);
    let r = f.settings;
    let c = ui::button(d, t, &o, r, hover(TitleBtn::Settings), false, active);
    app_icon(d, glyph::SETTINGS, r, c);
}

/// Controlli della finestra (riduci, ingrandisci/ripristina, chiudi), sopra tutto il resto
/// della barra.
pub(super) fn draw_caption(d: &mut Draw, t: &Theme, v: &TitleView) {
    ui::caption_buttons(d, t, &tones(t), &v.fixed, v.caption);
}
