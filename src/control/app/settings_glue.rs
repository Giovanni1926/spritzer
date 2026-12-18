//! Pannello delle impostazioni: apertura, pagine, tasti, click e geometria; tema della finestra e
//! scala dell'explorer.

use super::{App, EXPLORER_SCALE_MAX, EXPLORER_SCALE_MIN, SETTINGS_PAGES, SETTINGS_PAGE_GENERAL, SETTINGS_PAGE_WORKSPACE, conn_editor};
use crate::boundary::platform::browser;
use crate::entity::chrome;
use crate::entity::layout::Rect;

impl App {
    pub(super) fn apply_window_theme(&self) {
        // Barra del titolo scura per i temi scuri (luminanza dello sfondo).
        self.win.set_dark_title_bar(self.theme.is_dark());
        browser::set_theme(self.theme);
    }

    pub(super) fn open_settings(&mut self) {
        if self.fonts.is_empty() {
            self.fonts = self.renderer.monospace_fonts();
        }
        self.settings = Some(0);
        if self.settings_page == SETTINGS_PAGE_WORKSPACE {
            self.settings_page = SETTINGS_PAGE_GENERAL;
        }
        self.config.claude_plan_detected = crate::boundary::system::claude_plan::detect().map(str::to_string);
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
        let mut x = r.x + 150.0;
        SETTINGS_PAGES
            .iter()
            .map(|p| {
                let w = self.renderer.ui_text_width(crate::entity::i18n::tr_str(p)) + 24.0;
                let tab = Rect::new(x, r.y + 12.0, w, 30.0);
                x += w + 4.0;
                tab
            })
            .collect()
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
            self.settings = None;
            self.invalidate();
            return;
        }
        if chrome::settings_close_rect(r).contains(x, y) {
            self.conn_leave();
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
