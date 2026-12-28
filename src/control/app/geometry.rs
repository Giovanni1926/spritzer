//! Geometria della finestra: larghezza delle colonne, area dei pane, posto del browser, deck,
//! intestazioni dei pane e `relayout` (dimensioni dei terminali). La barra del titolo con le tab
//! è in `titlebar.rs`.

use super::{App, BROWSER_GAP, BROWSER_MIN_W, DECK_NAME_MAX, GAP, STATUS_H, TAB_H, TAB_NAME_MAX, WS_SEL_H};
use crate::boundary::platform::browser;
use crate::boundary::system::usage;
use crate::boundary::ui::header::{self, HeaderBtn};
use crate::control::workspace;
use crate::entity::layout::{Layout, PaneId, Rect};
use crate::entity::style::Surface;

impl App {
    /// Larghezza della colonna di sinistra (etichetta WORKSPACE, selettore e albero): compressa
    /// resta una striscia con il pulsante »; nascosta o con l'explorer chiuso (☰) sparisce.
    pub(super) fn sidebar_w(&self) -> f32 {
        if self.sidebar.hidden || !self.explorer.visible {
            0.0
        } else if self.sidebar.collapsed {
            workspace::SIDEBAR_COLLAPSED_W
        } else {
            workspace::clamp_left_w(self.config.sidebar_width, self.client_dip().0)
        }
    }

    /// Fascia trascinabile sul bordo destro della colonna di sinistra espansa (DIP); `None`
    /// se la colonna è compressa o nascosta.
    pub(super) fn left_edge(&self) -> Option<Rect> {
        if self.sidebar.hidden || self.sidebar.collapsed || !self.explorer.visible {
            return None;
        }
        let sw = self.sidebar_w();
        let a = self.pane_slot();
        Some(Rect::new(sw - 3.0, TAB_H, 6.0, (a.y + a.h - TAB_H).max(0.0)))
    }

    /// Larghezza della colonna di destra (agenti in alto, sezione git in fondo): come la sidebar.
    pub(super) fn agents_w(&self) -> f32 {
        self.sidebar.agents_width()
    }

    /// Area dei pane: lo spazio fra le colonne ([`Self::pane_slot`]) meno il margine `canvas` di
    /// `PANE_MARGIN` su ogni lato (src/entity/style.rs).
    pub(super) fn pane_area(&self) -> Rect {
        pane_area_in(self.pane_slot())
    }

    /// Spazio fra le colonne, dalla barra delle tab alla barra di stato (o alla barra consumo),
    /// senza il margine attorno ai pane.
    pub(super) fn pane_slot(&self) -> Rect {
        let (w, h) = self.client_dip();
        let sw = self.sidebar_w();
        let aw = self.agents_w();
        let mut r = Rect::new(sw, TAB_H, (w - sw - aw).max(0.0), (h - STATUS_H - TAB_H).max(0.0));
        // Browser di debug a destra (prima della colonna agenti), con il suo divisore.
        if let Some(b) = self.browser_rect() {
            r.w = (b.x - BROWSER_GAP - r.x).max(0.0);
        }
        // Barra consumo agenti (src/boundary/system/usage.rs): striscia sopra la barra di stato.
        if self.usage_target().is_some() || self.chat_has_usage() {
            r.h = (r.h - usage::BAR_H).max(0.0);
        }
        // Editor di file a sinistra, subito a destra dell'albero: stringe i terminali.
        let ed = self.explorer.editor_panel_w((w - sw - aw).max(0.0), self.free_w());
        r.x += ed;
        r.w = (r.w - ed).max(0.0);
        r
    }

    /// Larghezza libera fra le colonne (fino al browser di debug) quando nella pagina non c'è
    /// nessun terminale: la prende tutta un foglio SQL aperto.
    pub(super) fn free_w(&self) -> Option<f32> {
        if self.tabs[self.active].layout.panes().iter().any(|p| self.panes.contains_key(p)) {
            return None;
        }
        let right = self.browser_rect().map_or(self.client_dip().0 - self.agents_w(), |b| b.x - BROWSER_GAP);
        Some((right - self.sidebar_w()).max(0.0))
    }

    /// Layout mostrato nella tab attiva: con il browser aperto si vede solo il terminale con il
    /// focus, affiancato al browser; gli altri restano come tab nella barra in alto.
    pub(super) fn shown(&self) -> std::borrow::Cow<'_, Layout> {
        let l = &self.tabs[self.active].layout;
        if self.browser_shown && !l.zoomed {
            let mut solo = l.clone();
            solo.zoomed = true;
            std::borrow::Cow::Owned(solo)
        } else {
            std::borrow::Cow::Borrowed(l)
        }
    }

    /// Spazio del pannello browser (DIP), se è aperto: a destra, dalla barra delle tab alla
    /// barra di stato.
    pub(super) fn browser_rect(&self) -> Option<Rect> {
        self.browser_shown.then(|| self.browser_slot())
    }

    /// Geometria del pannello browser (DIP), indipendente dal fatto che sia aperto.
    pub(super) fn browser_slot(&self) -> Rect {
        let (w, h) = self.client_dip();
        // La colonna degli agenti, se visibile, resta sul bordo destro, a destra del browser.
        let right = (w - self.agents_w()).max(0.0);
        let avail = (right - self.sidebar_w()).max(0.0);
        let min_w = BROWSER_MIN_W.min(avail * 0.5);
        let bw = (avail * self.config.browser_width).clamp(min_w, (avail - BROWSER_MIN_W).max(min_w));
        Rect::new(right - bw, TAB_H, bw, (h - TAB_H - STATUS_H).max(0.0))
    }

    /// Fascia del divisore fra terminali e browser (DIP).
    pub(super) fn browser_divider(&self) -> Option<Rect> {
        self.browser_rect().map(|b| Rect::new(b.x - BROWSER_GAP - 2.0, b.y, BROWSER_GAP + 4.0, b.h))
    }

    /// Posizione del pannello browser in pixel fisici, comunicata a src/boundary/platform/win32/browser a ogni layout.
    pub(super) fn place_browser(&self) {
        let s = self.renderer.dpi / 96.0;
        let r = self.browser_slot();
        browser::set_bounds((r.x * s).round() as i32, (r.y * s).round() as i32, (r.w * s).round() as i32, (r.h * s).round() as i32);
        self.sync_browser_cutouts();
    }

    /// Aree dove l'app disegna sopra il browser (il browser è una finestra figlia e coprirebbe il
    /// disegno e i click): menu aperti, launcher; i pannelli modali (impostazioni, consumo,
    /// errori) velano tutta la finestra e nascondono il browser. Ogni area ha il raggio del suo
    /// popup (`Surface`, #101), così il ritaglio segue gli angoli arrotondati.
    pub(super) fn sync_browser_cutouts(&self) {
        let Some(b) = self.browser_rect() else {
            browser::set_cutouts(Vec::new());
            return;
        };
        let (popup, modal) = (Surface::Popup.radius(), Surface::Modal.radius());
        let mut cuts: Vec<(Rect, f32)> = Vec::new();
        if self.settings.is_some() || self.shortcuts.is_some() || self.usage_panel.is_open() || self.browser_errors.is_open() || self.subs.panel.is_open() {
            cuts.push((b, 0.0));
        } else {
            // Solo il riquadro esatto, senza l'ombra: un margine scoprirebbe lo sfondo `base` della
            // finestra sotto il browser, una cornice scura attorno al menu.
            if let Some((m, _)) = &self.menu {
                cuts.extend(m.rects().into_iter().map(|r| (r, popup)));
            }
            if let Some(l) = &self.launcher {
                cuts.push((l.rect(self.client_dip()), modal));
            }
            self.finders_cutouts(&mut cuts);
            if let Some(p) = self.paste_proposal_view() {
                cuts.push((p.rect, popup));
            }
            if let Some(p) = &self.ws_picker {
                cuts.push((p.rect(), popup));
            }
            if self.env.open {
                cuts.push((self.env_layout().rect, popup));
            }
            if let Some((r, _)) = &self.tip.shown {
                cuts.push((*r, Surface::Tooltip.radius()));
            }
        }
        let s = self.renderer.dpi / 96.0;
        let px = |v: f32| (v * s).round() as i32;
        browser::set_cutouts(
            cuts.into_iter()
                .filter(|(r, _)| r.x < b.x + b.w && r.x + r.w > b.x && r.y < b.y + b.h && r.y + r.h > b.y)
                .map(|(r, rad)| (px(r.x), px(r.y), px(r.w), px(r.h), px(rad)))
                .collect(),
        );
    }

    /// Pane con il focus da osservare nella barra consumo: None se la barra è spenta
    /// o se nel pane non gira Claude Code / Codex.
    pub(super) fn usage_target(&self) -> Option<usage::Target> {
        if !self.config.usage_bar {
            return None;
        }
        let id = self.tabs[self.active].layout.focus;
        let p = self.panes.get(&id)?;
        let pid = p.pid();
        // Antigravity non ha dati di consumo: niente barra.
        let (agent, processes) = usage::detect_pane_agent(p.app(), &p.term()?.vt.title, pid).filter(|(a, _)| *a != usage::Agent::Antigravity)?;
        let pane_session = crate::boundary::cli::statusline::pane_session_file(&self.win.id().to_string(), &id.0.to_string());
        Some(usage::Target { agent, cwd: p.cwd.clone(), pane_session, pid, processes })
    }

    /// Rettangolo della barra consumo (sotto l'area dei pane), se visibile.
    pub(super) fn usage_strip(&self) -> Option<Rect> {
        self.usage_target()?;
        Some(self.usage_slot())
    }

    /// Striscia sotto i pane tolta da [`Self::pane_slot`] quando c'è una barra consumo.
    pub(super) fn usage_slot(&self) -> Rect {
        let a = self.pane_slot();
        Rect::new(a.x, a.y + a.h, a.w, usage::BAR_H)
    }

    /// Agenti nella sidebar (pane con `app` o `state`): per tab, in ordine di layout.
    pub(super) fn sidebar_entries(&self) -> Vec<(usize, PaneId)> {
        let is_agent = |p: &PaneId| {
            self.panes
                .get(p)
                .is_some_and(|s| !s.chat().is_some_and(|c| c.is_delegate()) && (s.app().is_some() || s.state.is_some()))
        };
        self.tabs
            .iter()
            .enumerate()
            .flat_map(|(t, tab)| tab.all_panes().into_iter().filter(is_agent).map(move |p| (t, p)))
            .collect()
    }

    /// Tab della barra superiore: i terminali del workspace attivo, in ordine di layout. Il
    /// workspace si sceglie solo dalla sidebar a sinistra.
    pub(super) fn tab_panes(&self) -> Vec<PaneId> {
        self.tabs[self.active].all_panes().into_iter().filter(|id| self.panes.contains_key(id)).collect()
    }

    /// Etichetta della tab di un terminale (nome dell'intestazione, accorciato).
    pub(super) fn tab_label(&self, id: PaneId) -> String {
        let name = self.pane_name(id);
        if name.chars().count() > TAB_NAME_MAX {
            format!("{}…", name.chars().take(TAB_NAME_MAX - 1).collect::<String>())
        } else {
            name
        }
    }

    /// Pulsante «–»/«×» nell'intestazione di un terminale sotto il punto.
    pub(super) fn header_button_at(&self, x: f32, y: f32) -> Option<(PaneId, HeaderBtn)> {
        self.shown()
            .rects(self.pane_area(), GAP)
            .into_iter()
            .filter(|(id, _)| self.panes.contains_key(id))
            .find_map(|(id, r)| {
                let outdated = self.env_pane_outdated(id);
                if header::restart_at(r, x, y) && outdated {
                    return Some((id, HeaderBtn::Restart));
                }
                if self.header_switch(id).is_some_and(|s| header::switch_at(r, outdated, s, x, y)) {
                    return Some((id, HeaderBtn::Switch));
                }
                header::button_at(r, x, y).map(|b| (id, b))
            })
    }

    /// Etichette delle piccole tab del riquadro dei terminali in background (accorciate) e i
    /// terminali corrispondenti.
    pub(super) fn deck_labels(&self) -> (Vec<PaneId>, Vec<String>) {
        let ids: Vec<PaneId> = self.tabs[self.active].deck_tabs().into_iter().filter(|id| self.panes.contains_key(id)).collect();
        let labels = ids
            .iter()
            .map(|id| {
                let n = self.pane_name(*id);
                if n.chars().count() > DECK_NAME_MAX { format!("{}…", n.chars().take(DECK_NAME_MAX - 1).collect::<String>()) } else { n }
            })
            .collect();
        (ids, labels)
    }

    /// Piccola tab del riquadro dei terminali in background sotto il punto.
    pub(super) fn deck_tab_at(&self, x: f32, y: f32) -> Option<PaneId> {
        let deck = self.tabs[self.active].deck?;
        let (_, r) = self.shown().rects(self.pane_area(), GAP).into_iter().find(|(id, _)| *id == deck)?;
        if !header::header_rect(r).contains(x, y) {
            return None;
        }
        let (ids, labels) = self.deck_labels();
        header::deck_tab_at(r, &labels, x, y).and_then(|i| ids.get(i).copied())
    }

    /// Pane la cui intestazione contiene il punto (DIP).
    pub(super) fn header_at(&self, x: f32, y: f32) -> Option<PaneId> {
        self.shown()
            .rects(self.pane_area(), GAP)
            .into_iter()
            .filter(|(id, _)| self.panes.contains_key(id))
            .find(|(_, r)| header::header_rect(*r).contains(x, y))
            .map(|(id, _)| id)
    }

    /// Ricalcola la griglia di ogni pane visibile e la comunica alla sua pseudo console.
    pub(super) fn relayout(&mut self) {
        let (cw, ch) = (self.renderer.cell_w, self.renderer.cell_h);
        let px = self.renderer.dpi / 96.0;
        let area = self.pane_area();
        let slot = self.pane_slot();
        let rects = self.shown().rects(area, GAP);
        for (id, rect) in rects {
            // Una conversazione si dispone da sé al disegno: niente griglia.
            let Some(p) = self.panes.get_mut(&id).and_then(|p| p.term_mut()) else { continue };
            let g = header::term_rect(rect);
            let cols = (g.w / cw).floor().max(2.0) as u16;
            let rows = (g.h / ch).floor().max(1.0) as u16;
            if p.vt.size() != (cols, rows) {
                let res = p.vt.resize(cols, rows, (cw * px).round() as u32, (ch * px).round() as u32);
                p.pty.resize(cols, rows);
                p.write(&res.replies);
                p.vt.refresh();
            }
        }
        let sw = self.sidebar_w();
        let cols = crate::boundary::ui::explorer::Columns {
            left: sw,
            tree_w: if self.explorer.visible && !self.sidebar.collapsed && sw > 0.0 { sw } else { 0.0 },
            right: self.agents_w(),
            top: TAB_H,
            bottom: slot.y + slot.h,
            tree_top: TAB_H + WS_SEL_H,
            free_w: self.free_w(),
        };
        self.explorer.layout(self.win, self.renderer.dpi, cols);
        self.place_browser();
        self.invalidate();
    }
}

/// Area dei pane dentro lo spazio `slot`: margine `PANE_MARGIN` su ogni lato (mai negativa).
fn pane_area_in(slot: Rect) -> Rect {
    let m = crate::entity::style::PANE_MARGIN;
    Rect::new(slot.x + m, slot.y + m, (slot.w - 2.0 * m).max(0.0), (slot.h - 2.0 * m).max(0.0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::layout::Axis;

    /// Margine di 4 attorno all'area e spazio di 4 fra i pane: due pane affiancati in uno spazio
    /// largo 1000 perdono 8 + 4 DIP in larghezza, e la griglia dei terminali (colonne = (w − 4) /
    /// cella) perde solo quei DIP.
    #[test]
    fn margin_and_gap_around_panes() {
        let slot = Rect::new(230.0, 28.0, 1000.0, 600.0);
        let a = pane_area_in(slot);
        assert_eq!((a.x, a.y, a.w, a.h), (234.0, 32.0, 992.0, 592.0));
        let mut l = Layout::new(PaneId(1));
        l.split(PaneId(1), Axis::Vertical, PaneId(2));
        let rs = l.rects(a, GAP);
        assert_eq!(rs.len(), 2);
        let (r1, r2) = (rs[0].1, rs[1].1);
        assert_eq!(r2.x - (r1.x + r1.w), 4.0, "spazio fra i pane");
        assert_eq!(r1.w + r2.w, 1000.0 - 8.0 - 4.0);
        assert_eq!((r1.x, r2.x + r2.w), (slot.x + 4.0, slot.x + slot.w - 4.0));
        // Uno spazio più stretto del margine non dà rettangoli negativi.
        let tiny = pane_area_in(Rect::new(0.0, 0.0, 5.0, 3.0));
        assert_eq!((tiny.w, tiny.h), (0.0, 0.0));
    }
}
