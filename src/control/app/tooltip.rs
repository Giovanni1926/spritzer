//! Tooltip dei pulsanti: dopo ~500 ms di mouse fermo su un pulsante compare un riquadro con una
//! breve descrizione e la scorciatoia, se c'è (disegno in src/boundary/ui/tooltip.rs). Sparisce
//! uscendo dal pulsante, al click, alla rotella o a un tasto; dopo un click ricompare solo
//! passando su un altro pulsante. Il pulsante sotto il mouse lo dà [`App::tooltip_at`], con gli
//! stessi rettangoli dei click; quello della barra del browser di debug (finestra figlia, che
//! riceve lei il mouse) lo pubblica il browser ([`browser::hovered_tool`]). Sopra il browser il
//! tooltip è un ritaglio come i menu (`sync_browser_cutouts`).
//!
//! Con la stessa attesa si apre la scheda delle note del Prompt Cleaner sulla parola sottolineata
//! sotto il mouse (src/boundary/ui/explorer/prompt_card.rs), anche nelle finestre staccate.

use super::{App, GAP, TAB_H, WS_BTN_W, workspace};
use crate::boundary::ui::header::{self, HeaderBtn};
use crate::boundary::platform::browser;
use crate::boundary::ui::tooltip as ui_tip;
use crate::entity::keymap::Action;
use crate::entity::layout::Rect;

/// Id del timer di comparsa.
pub(super) const TIP_TIMER: usize = 0x5717;
/// Id del timer della scheda delle note del prompt.
pub(super) const CARD_TIMER: usize = 0x5718;
/// Attesa con il mouse fermo sul pulsante prima della comparsa.
const TIP_DELAY_MS: u32 = 500;

#[derive(Default)]
pub(super) struct Tip {
    /// Pulsante sotto il mouse e testo del suo tooltip.
    target: Option<(Rect, String)>,
    /// Il pulsante è della barra del browser, non dell'app.
    from_browser: bool,
    /// Ultima posizione del mouse (DIP): i movimenti senza spostamento non riarmano il timer.
    last: (f32, f32),
    /// Tooltip visibile: riquadro e testo.
    pub(super) shown: Option<(Rect, String)>,
    /// Pulsante appena cliccato: niente tooltip finché il mouse non ne esce.
    muted: Option<Rect>,
    /// Ultimo pulsante del browser visto (il browser sveglia la UI anche per altri motivi).
    browser_seen: Option<browser::ToolTip>,
}

impl App {
    /// Il punto è di un menu, di un pannello aperto o di un trascinamento, non di ciò che sta sotto.
    pub(super) fn pointer_taken(&self, x: f32, y: f32) -> bool {
        let overlay = self.menu.is_some()
            || self.launcher.is_some()
            || self.ws_picker.is_some()
            || self.settings.is_some()
            || self.usage_panel.is_open()
            || self.env.open
            || self.browser_errors.is_open()
            || self.subs.panel.is_open()
            || self.iq_rect().is_some_and(|r| r.contains(x, y));
        let dragging = self.selecting.is_some() || self.mouse_forward.is_some() || self.divider_drag.is_some() || self.browser_drag || self.left_drag;
        overlay || dragging
    }

    /// Dopo ogni evento: con il mouse in movimento su una parola sottolineata riparte l'attesa.
    pub(super) fn prompt_card_wait(&mut self) {
        if self.explorer.take_prompt_card_arm() {
            self.win.set_timer(CARD_TIMER, TIP_DELAY_MS);
        }
    }

    /// Scaduta l'attesa: apre la scheda delle note sulla parola sotto il mouse.
    pub(super) fn prompt_card_timer(&mut self) {
        self.win.kill_timer(CARD_TIMER);
        let (x, y) = self.tip.last;
        let covered = self.finders_open() || self.pointer_taken(x, y);
        if self.explorer.prompt_card_due(covered) {
            self.prompt_card_previews();
            self.invalidate();
            self.dock_invalidate();
        }
    }

    /// Pulsante sotto il punto (DIP) e testo (tradotto) del suo tooltip. `None` fuori dai
    /// pulsanti, con un menu o un pannello aperto e durante i trascinamenti.
    fn tooltip_at(&self, x: f32, y: f32) -> Option<(Rect, String)> {
        // Popup Cerca (doppio Shift): solo le levette; sotto il popup niente tooltip.
        if let Some(p) = &self.ff.popup {
            if self.menu.is_some() {
                return None;
            }
            let texts = ["Maiuscole/minuscole (Alt+C)", "Parola intera (Alt+W)", "Espressione regolare (Alt+R)"];
            return p.toggle_at(x, y, self.client_dip()).map(|(r, k)| (r, crate::entity::i18n::tr(texts[k]).to_string()));
        }
        // Ingranaggio sulle righe della scelta dei workspace (unico tooltip del popup).
        if self.menu.is_none()
            && let Some(r) = self.ws_picker.as_ref().and_then(|p| p.gear_hit(x, y))
        {
            return Some((r, crate::entity::i18n::tr("Impostazioni del workspace").to_string()));
        }
        // Icona «?» (guida) del popover $env e delle impostazioni: unico tooltip del pannello.
        if self.menu.is_none() {
            if self.env.open {
                let h = self.env_layout().help;
                return h.contains(x, y).then(|| (h, crate::entity::i18n::tr("Guida").to_string()));
            }
            if let Some(p) = self.conn_page().filter(|_| self.settings.is_some())
                && let Some(h) = self.conn_help_rect(p).filter(|h| h.contains(x, y))
            {
                return Some((h, crate::entity::i18n::tr("Guida").to_string()));
            }
        }
        if self.pointer_taken(x, y) {
            return None;
        }
        let tr = crate::entity::i18n::tr;
        let with_key = |text: &'static str, a: Action| match self.keymap.shortcut(a) {
            Some(k) => format!("{} ({k})", tr(text)),
            None => tr(text).to_string(),
        };
        let (cw, _) = self.client_dip();
        if let Some((r, _)) = self.update_badge().filter(|(r, _)| r.contains(x, y)) {
            return Some((r, self.update_tip()));
        }
        if let Some((r, _)) = self.upload_rect().filter(|(r, _)| r.contains(x, y)) {
            return Some((r, self.upload_tip()));
        }
        if let Some(b) = self.index_badge().filter(|b| b.rect.contains(x, y)) {
            // Zona del pulsante a parte, così il suggerimento cambia passando dal testo al pulsante.
            let zone = b.pause.filter(|p| p.contains(x, y)).unwrap_or(b.rect);
            return Some((zone, self.index_tip(x, y)));
        }
        if y < TAB_H && !self.ws_label_rect().contains(x, y) {
            // Pulsanti e tab della barra del titolo: stesse zone del click (src/control/app/titlebar.rs).
            return self.title_tooltip(x, y);
        }
        // Albero dei file, sessioni, editor, anteprima, API explorer, immagine e diff.
        if let Some((r, text)) = self.explorer.tooltip_at(x, y) {
            return Some((r, self.prompt_tip(x, y, text.to_string())));
        }
        // Righe dell'albero con il nome tagliato dalla larghezza della colonna: il nome intero.
        if let Some(hit) = self.explorer.tree_tooltip_at(x, y, &|s| self.renderer.etext_width(s)) {
            return Some(hit);
        }
        // Colonna sinistra: «+» e «/» nella riga WORKSPACE (o striscia compressa), selettore e «×».
        let l = self.ws_label_rect();
        if self.ws_add_at(x, y) {
            return Some((Rect::new(l.x + l.w - 30.0 - WS_BTN_W, l.y, WS_BTN_W, l.h), tr("Nuovo workspace da una cartella").to_string()));
        }
        if self.ws_toggle_at(x, y) {
            let (r, text) = if self.sidebar.collapsed {
                (l, "Espandi la colonna dei workspace")
            } else {
                (Rect::new(l.x + l.w - 30.0, l.y, 30.0, l.h), "Comprimi la colonna dei workspace")
            };
            return Some((r, with_key(text, Action::SidebarCollapse)));
        }
        let sel = self.ws_selector_rect();
        if self.ws_gear_at(x, y) {
            return Some((self.ws_gear_rect(), tr("Impostazioni del workspace").to_string()));
        }
        if self.ws_close_at(x, y) {
            let r = Rect::new(sel.x + sel.w - WS_BTN_W - 4.0, sel.y, WS_BTN_W + 4.0, sel.h);
            return Some((r, with_key("Chiudi il workspace", Action::CloseTab)));
        }
        if sel.contains(x, y) {
            return Some((sel, with_key("Scegli il workspace", Action::Workspaces)));
        }
        // Colonna destra: intestazione AGENTI, pulsante «/» e ▸/▾ dei subagent (la sezione git è
        // dell'explorer).
        let aw = self.agents_w();
        if aw > 0.0 && x >= cw - aw && !self.explorer.git_rect().contains(x, y) {
            let x0 = cw - aw;
            let agents = self.sidebar_entries();
            let shapes = self.agent_shapes(&agents);
            let (hit, r) = workspace::agents_hit_zone(self.sidebar, x - x0, y - TAB_H, &shapes)?;
            let r = Rect::new(x0 + r.x, TAB_H + r.y, r.w, r.h);
            let text = match hit {
                workspace::SidebarHit::Toggle if self.sidebar.agents_collapsed => "Espandi il pannello degli agenti",
                workspace::SidebarHit::Toggle => "Comprimi il pannello degli agenti",
                workspace::SidebarHit::SectionAgents if self.sidebar.agents_folded => "Mostra l'elenco degli agenti",
                workspace::SidebarHit::SectionAgents => "Nascondi l'elenco degli agenti",
                workspace::SidebarHit::Fold(_) => "Mostra o nascondi i subagent",
                workspace::SidebarHit::Agent(_) | workspace::SidebarHit::Sub(..) => return None,
            };
            return Some((r, tr(text).to_string()));
        }
        // Campo e coda di una conversazione.
        if let Some(hit) = self.chat_tooltip(x, y) {
            return Some(hit);
        }
        // Pulsanti «–» e «×» nell'intestazione dei terminali.
        if let Some((id, btn)) = self.header_button_at(x, y) {
            let (_, pane) = self.shown().rects(self.pane_area(), GAP).into_iter().find(|(i, _)| *i == id)?;
            return Some(match btn {
                HeaderBtn::Close => (header::close_rect(pane), with_key("Chiudi il terminale", Action::ClosePane)),
                HeaderBtn::Background => (header::bg_rect(pane), tr("Manda in background (resta come tab in alto)").to_string()),
                HeaderBtn::Restart => (header::restart_rect(pane), tr("Variabili cambiate: riavvia con resume").to_string()),
                HeaderBtn::Switch => {
                    let s = self.header_switch(id)?;
                    let text = match s {
                        header::Switch::ToTerminal => "Apri nel terminale (stessa sessione)",
                        header::Switch::ToChat => "Torna alla conversazione",
                    };
                    (header::switch_rect(pane, self.env_pane_outdated(id), s), tr(text).to_string())
                }
            });
        }
        None
    }

    /// Movimento del mouse nella finestra (DIP).
    pub(super) fn tooltip_move(&mut self, x: f32, y: f32) {
        let moved = (x, y) != self.tip.last;
        self.tip.last = (x, y);
        let hit = self.tooltip_at(x, y);
        self.tip.from_browser = false;
        self.tooltip_target(hit, moved);
    }

    /// Nuovo pulsante sotto il mouse (o lo stesso, `moved` = il mouse si è spostato): un altro
    /// pulsante nasconde il tooltip e riarma il timer; sullo stesso il timer riparte finché il
    /// mouse non sta fermo, e un tooltip già visibile resta.
    fn tooltip_target(&mut self, hit: Option<(Rect, String)>, moved: bool) {
        let rect = hit.as_ref().map(|(r, _)| *r);
        if self.tip.muted.is_some() && self.tip.muted != rect {
            self.tip.muted = None;
        }
        let same = rect == self.tip.target.as_ref().map(|(r, _)| *r);
        if same && (self.tip.shown.is_some() || !moved || rect.is_none()) {
            return;
        }
        if self.tip.shown.take().is_some() {
            self.invalidate();
        }
        self.tip.target = hit;
        if self.tip.target.is_some() && self.tip.muted.is_none() {
            self.win.set_timer(TIP_TIMER, TIP_DELAY_MS);
        } else {
            self.win.kill_timer(TIP_TIMER);
        }
    }

    /// Scaduta l'attesa: mostra il tooltip del pulsante sotto il mouse.
    pub(super) fn tooltip_timer(&mut self) {
        self.win.kill_timer(TIP_TIMER);
        let Some((anchor, text)) = self.tip.target.clone() else { return };
        if self.tip.muted.is_some() {
            return;
        }
        // Nel frattempo può essersi aperto un menu o spostato il layout.
        if !self.tip.from_browser && self.tooltip_at(self.tip.last.0, self.tip.last.1).map(|(r, _)| r) != Some(anchor) {
            return;
        }
        let (r, text) = ui_tip::layout(anchor, &text, self.client_dip(), &|s| self.renderer.ui_text_width(s));
        self.tip.shown = Some((r, text));
        // Il ridisegno aggiorna anche i ritagli del browser (`sync_browser_cutouts`).
        self.invalidate();
    }

    /// Nasconde il tooltip. `mute` (click, rotella, tasti): non ricompare finché il mouse non
    /// esce dal pulsante; altrimenti (mouse fuori, finestra ridimensionata) si dimentica il pulsante.
    pub(super) fn tooltip_hide(&mut self, mute: bool) {
        self.win.kill_timer(TIP_TIMER);
        if mute {
            self.tip.muted = self.tip.target.as_ref().map(|(r, _)| *r);
        } else {
            self.tip.target = None;
            self.tip.from_browser = false;
        }
        if self.tip.shown.take().is_some() {
            self.invalidate();
        }
    }

    /// Il mouse è uscito dalla finestra (anche verso il browser, che è una finestra figlia).
    pub(super) fn tooltip_leave(&mut self) {
        if !self.tip.from_browser {
            self.tooltip_hide(false);
        }
    }

    /// Sveglia del browser: il pulsante della sua barra sotto il mouse può essere cambiato.
    pub(super) fn tooltip_browser(&mut self) {
        let tip = browser::hovered_tool();
        if tip == self.tip.browser_seen {
            return;
        }
        self.tip.browser_seen = tip;
        match tip {
            Some(((x, y, w, h), text)) => {
                let s = 96.0 / self.renderer.dpi;
                let r = Rect::new(x as f32 * s, y as f32 * s, w as f32 * s, h as f32 * s);
                self.tip.from_browser = true;
                self.tooltip_target(Some((r, crate::entity::i18n::tr(text).to_string())), true);
            }
            None if self.tip.from_browser => self.tooltip_hide(false),
            None => {}
        }
    }
}
