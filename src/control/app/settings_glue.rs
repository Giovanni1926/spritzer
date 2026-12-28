//! Pannello delle impostazioni: apertura, pagine, tasti, click e geometria; tema della finestra e
//! scala dell'explorer.

use super::{App, EXPLORER_SCALE_MAX, EXPLORER_SCALE_MIN, SETTINGS_PAGES, SETTINGS_PAGE_GENERAL, SETTINGS_PAGE_WORKSPACE, conn_editor};
use super::conn_editor::Page;
use crate::boundary::platform::browser;
use crate::boundary::platform::gfx::Draw;
use crate::boundary::ui::widgets;
use crate::entity::chrome;
use crate::entity::layout::Rect;
use crate::entity::style;
use crate::entity::theme::Theme;

/// Inizio delle schede nel titolo, dopo «Impostazioni».
const TABS_X: f32 = 150.0;

/// Hover del pannello impostazioni: la «✕» o una scheda a pillola sotto il puntatore.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct SettingsHover {
    pub close: bool,
    pub tab: Option<usize>,
}

/// Parte del pannello impostazioni `r` sotto il punto (`tabs` sono i rettangoli delle schede a
/// pillola; vuoto nel workspace). La «✕» vince sulle schede.
pub(super) fn settings_hover_at(r: Rect, tabs: &[Rect], x: f32, y: f32) -> SettingsHover {
    if chrome::settings_close_rect(r).contains(x, y) {
        return SettingsHover { close: true, tab: None };
    }
    SettingsHover { close: false, tab: tabs.iter().position(|t| t.contains(x, y)) }
}

/// Larghezza per il titolo del pannello `r`: lascia spazio alle schede solo se ci sono davvero
/// (nel workspace non ci sono e il titolo usa tutta la larghezza).
pub(super) fn panel_title_w(r: Rect, tabs: Option<(usize, &[Rect])>) -> f32 {
    if tabs.is_some_and(|(_, tabs)| !tabs.is_empty()) { TABS_X - style::PANEL_PAD_TITLE } else { r.w - 70.0 }
}

/// Cornice del pannello impostazioni `r`: velo, fondo, titolo 14 DIP Semibold con il filo sotto,
/// «✕» e, tranne che per il workspace, le schede a pillola (`page` è l'attiva).
pub(super) fn draw_frame(d: &mut Draw, t: &Theme, r: Rect, client: (f32, f32), title: &str, tabs: Option<(usize, &[Rect])>, hover: SettingsHover) {
    // Modale: velo, raggio 8, `raised` con bordo `borderStrong`, ombra delle modali (#101).
    widgets::modal(d, t, r, client);
    let tabs = tabs.filter(|(_, tabs)| !tabs.is_empty());
    widgets::panel_title(d, t, r, title, panel_title_w(r, tabs));
    // «✕» centrata nella fascia del titolo (la zona del click resta `settings_close_rect`).
    let c = chrome::settings_close_rect(r);
    widgets::close_button(d, t, Rect::new(c.x, style::center_y(r.y, style::PANEL_TITLE_H, c.h), c.w, c.h), hover.close);
    if let Some((page, tabs)) = tabs {
        for (i, tab) in tabs.iter().enumerate() {
            widgets::pill_tab(d, t, *tab, SETTINGS_PAGES[i], i == page, hover.tab == Some(i));
        }
    }
}

impl App {
    pub(super) fn apply_window_theme(&self) {
        // Barra del titolo scura per i temi scuri (luminanza dello sfondo).
        self.win.set_dark_title_bar(self.theme.is_dark());
        // Filo attorno alla finestra col tono `border` (Windows 11; su Windows 10 resta quello di
        // sistema): la barra del titolo la disegna l'app (src/control/app/titlebar.rs).
        self.win.set_border_color(crate::entity::style::tones(self.theme).border);
        browser::set_theme(self.theme);
    }

    pub(super) fn open_settings(&mut self) {
        if self.fonts.is_empty() {
            self.fonts = self.renderer.monospace_fonts();
        }
        self.settings = Some(0);
        self.settings_hover_reset();
        if self.settings_page == SETTINGS_PAGE_WORKSPACE {
            self.settings_page = SETTINGS_PAGE_GENERAL;
        }
        self.config.claude_plan_detected = crate::boundary::system::claude_plan::detect().map(str::to_string);
        self.smallmonk_align();
        self.settings_page_opened();
        self.invalidate();
    }

    /// La scheda `settings_page` diventa visibile.
    pub(super) fn settings_page_opened(&mut self) {
        match self.conn_page() {
            Some(conn_editor::Page::Ssh) => self.ssh_page_opened(),
            Some(conn_editor::Page::Sql) => self.sql_page_opened(),
            Some(p) => self.general_page_opened(p),
            None => {}
        }
    }

    /// PgSu/PgGiù o click su una scheda: cambia scheda del pannello impostazioni.
    pub(super) fn settings_switch_page(&mut self, page: usize) {
        self.conn_leave();
        self.settings_page = page % SETTINGS_PAGES.len();
        self.settings_page_opened();
        self.invalidate();
    }

    /// Schede nell'intestazione del pannello `r`, dopo il titolo.
    pub(super) fn settings_tab_rects(&self, r: Rect) -> Vec<Rect> {
        if self.settings_page == SETTINGS_PAGE_WORKSPACE {
            return Vec::new();
        }
        // Pillole da 28 centrate nel titolo da 48 (src/entity/style.rs).
        let widths: Vec<f32> = SETTINGS_PAGES.iter().map(|p| self.renderer.ui_text_width(crate::entity::i18n::tr_str(p))).collect();
        style::pill_tabs(r.x + TABS_X, r.y, &widths)
    }

    /// Hover del pannello impostazioni nel punto (x, y): aggiorna lo stato e ridisegna se cambia.
    pub(super) fn settings_hover_update(&mut self, x: f32, y: f32) {
        let h = if self.settings.is_some() {
            let r = self.settings_rect();
            let tabs = self.settings_tab_rects(r);
            settings_hover_at(r, &tabs, x, y)
        } else {
            SettingsHover::default()
        };
        if h != self.settings_hover {
            self.settings_hover = h;
            self.invalidate();
        }
    }

    /// Azzera l'hover del pannello impostazioni e quello dei suoi elenchi e moduli.
    pub(super) fn settings_hover_reset(&mut self) {
        self.settings_hover = SettingsHover::default();
        for p in [Page::General, Page::Sandbox, Page::Ssh, Page::Sql, Page::Workspace] {
            let ui = self.cui_mut(p);
            ui.form.hover = None;
            ui.list.hover = None;
        }
    }

    /// Applica la scala del testo degli explorer: formato del renderer e scala condivisa da
    /// disegno e hit test (altezze delle righe). Il chiamante fa il relayout.
    pub(super) fn apply_explorer_scale(&mut self, k: f32) {
        let k = k.clamp(EXPLORER_SCALE_MIN, EXPLORER_SCALE_MAX);
        self.renderer.set_explorer_scale(k);
        crate::boundary::ui::set_explorer_scale(self.renderer.explorer_scale());
    }

    /// Tasti con il pannello aperto. Restituisce sempre true (il pannello cattura la tastiera).
    /// Ogni scheda ha elenco e modulo (src/control/app/conn_editor.rs); PgSu/PgGiù cambiano
    /// scheda solo dall'elenco; i caratteri restano per il campo o la ricerca.
    pub(super) fn settings_key(&mut self, vk: u16) -> bool {
        let Some(p) = self.conn_page() else { return false };
        let pages = SETTINGS_PAGES.len();
        let ws = self.settings_page == SETTINGS_PAGE_WORKSPACE;
        match vk {
            0x21 if !ws && !self.conn_in_form(p) => self.settings_switch_page(self.settings_page + pages - 1), // PgSu
            0x22 if !ws && !self.conn_in_form(p) => self.settings_switch_page(self.settings_page + 1),         // PgGiù
            _ => {
                if !self.conn_key(p, vk) {
                    self.eat_char();
                }
                self.invalidate();
                return true;
            }
        }
        self.eat_char();
        self.invalidate();
        true
    }

    /// Pannello impostazioni: stessa grandezza per tutte le schede (elenco e modulo affiancati).
    pub(super) fn settings_rect(&self) -> Rect {
        let (w, h) = self.client_dip();
        let pw = 1040.0_f32.min(w - 40.0).max(320.0);
        let ph = 760.0_f32.min(h - 20.0).max(300.0);
        Rect::new((w - pw) / 2.0, ((h - ph) / 2.0).max(10.0), pw, ph)
    }

    pub(super) fn settings_click(&mut self, x: f32, y: f32, double: bool) {
        let r = self.settings_rect();
        if !r.contains(x, y) {
            self.conn_leave();
            self.settings_hover_reset();
            self.settings = None;
            self.invalidate();
            return;
        }
        if chrome::settings_close_rect(r).contains(x, y) {
            self.conn_leave();
            self.settings_hover_reset();
            self.settings = None;
            self.invalidate();
            return;
        }
        if let Some(page) = self.settings_tab_rects(r).iter().position(|t| t.contains(x, y)) {
            self.settings_switch_page(page);
            return;
        }
        if let Some(p) = self.conn_page() {
            self.conn_click(p, x, y, double);
            // Pollice della scrollbar o selezione nel campo: il mouse resta catturato anche
            // uscendo dal pannello finché non si rilascia.
            let dragging = {
                let ui = self.cui(p);
                ui.list.dragging() || ui.form.dragging()
            };
            if dragging {
                self.win.capture_mouse();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_hover_hits_close_tabs_and_clears_outside() {
        let r = Rect::new(100.0, 50.0, 800.0, 600.0);
        let tabs = vec![Rect::new(250.0, 50.0, 80.0, 30.0), Rect::new(340.0, 50.0, 120.0, 30.0)];
        let close = chrome::settings_close_rect(r);
        assert_eq!(settings_hover_at(r, &tabs, close.cx(), close.cy()), SettingsHover { close: true, tab: None });
        assert_eq!(settings_hover_at(r, &tabs, tabs[1].cx(), tabs[1].cy()), SettingsHover { close: false, tab: Some(1) });
        assert_eq!(settings_hover_at(r, &tabs, r.cx(), r.y + r.h - 20.0), SettingsHover::default());
        // Nel workspace non ci sono schede a pillola: sotto il puntatore resta solo la «✕».
        assert_eq!(settings_hover_at(r, &[], tabs[0].cx(), tabs[0].cy()), SettingsHover::default());
    }

    #[test]
    fn workspace_title_uses_full_width_without_tabs() {
        let r = Rect::new(100.0, 50.0, 800.0, 600.0);
        let tabs = vec![Rect::new(250.0, 50.0, 80.0, 30.0)];
        let full = r.w - 70.0;
        assert_eq!(panel_title_w(r, Some((0, &tabs))), TABS_X - style::PANEL_PAD_TITLE);
        assert_eq!(panel_title_w(r, Some((4, &[]))), full);
        assert_eq!(panel_title_w(r, None), full);
    }
}
