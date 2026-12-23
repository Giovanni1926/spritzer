//! Disposizione della finestra del prompt (#204): barra della destinazione da 34 DIP, corpo
//! (testo al 58% e pannello a schede fra 330 e 520 DIP, oppure una colonna sotto 720 DIP, con
//! terza colonna per il «Dopo» affiancato da 1200) e barra delle azioni da 44 DIP. È tutto puro:
//! misure in DIP e rettangoli, provabili senza disegnare.

use super::super::prompt_settings::intersect;
use crate::entity::layout::Rect;

/// Altezza della barra in cima (destinazione, cache, file collegato, ingranaggio).
pub(crate) const TOP_H: f32 = 34.0;
/// Altezza della barra delle azioni in fondo.
pub(super) const ACTIONS_H: f32 = 44.0;
/// Altezza della fascia delle schede del pannello.
pub(super) const TABS_H: f32 = 38.0;
/// Altezza di una scheda a pillola.
pub(super) const TAB_H: f32 = 26.0;
/// Altezza della fascia in cima al «Dopo» (titolo e «Affianca»/«Sgancia»).
pub(super) const AFTER_HEAD_H: f32 = 34.0;
/// Sotto questa larghezza (dell'area della finestra, anche staccata) una colonna sola.
pub(super) const NARROW_W: f32 = 720.0;
/// Da questa larghezza si può affiancare il «Dopo» come terza colonna.
pub(super) const SIDE_W: f32 = 1200.0;
/// Larghezza minima e massima del pannello laterale.
pub(super) const PANEL_MIN: f32 = 330.0;
pub(super) const PANEL_MAX: f32 = 520.0;
/// Quota del pannello laterale nella larghezza disponibile.
pub(super) const PANEL_FRAC: f32 = 0.42;
/// Quota del testo e di ciascun pannello quando il «Dopo» è affiancato.
const TEXT_SHARE: f32 = 58.0;
const SIDE_SHARE: f32 = 34.0;
/// Sotto questa altezza disponibile la barra in cima si nasconde per lasciare posto al testo.
pub(super) const TOP_KEEP: f32 = 140.0;

/// Schede del pannello. «Scrivi» esiste solo nella disposizione a una colonna (sotto 720 DIP).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Tab {
    Scrivi,
    Revisione,
    Dopo,
    Libreria,
}

impl Tab {
    /// Chiave di traduzione dell'etichetta della scheda.
    pub(super) fn label(self) -> &'static str {
        match self {
            Tab::Scrivi => "Scrivi",
            Tab::Revisione => "Revisione",
            Tab::Dopo => "Dopo",
            Tab::Libreria => "Libreria",
        }
    }
}

/// Schede mostrate, nell'ordine visivo: in una colonna «Scrivi» è davanti alle altre; con il
/// «Dopo» affiancato la sua scheda sparisce.
pub(super) fn tabs_in_order(narrow: bool, pinned: bool) -> Vec<Tab> {
    let mut tabs = Vec::with_capacity(4);
    if narrow {
        tabs.push(Tab::Scrivi);
    }
    tabs.push(Tab::Revisione);
    if !pinned {
        tabs.push(Tab::Dopo);
    }
    tabs.push(Tab::Libreria);
    tabs
}

/// Ritaglia ad `area` le zone cliccabili registrate da `from` in poi e toglie quelle fuori vista:
/// una riga che scorre sotto le schede o oltre il bordo in basso non risponde più al mouse lì.
pub(in crate::boundary::ui::explorer) fn clip_areas<T>(areas: &mut Vec<(T, Rect)>, from: usize, area: Rect) {
    let mut i = 0;
    areas.retain_mut(|(_, r)| {
        i += 1;
        if i <= from {
            return true;
        }
        let Some(seen) = intersect(*r, area) else { return false };
        *r = seen;
        true
    });
}

/// Altezza della barra in cima dati i DIP disponibili sopra la barra delle azioni.
pub(super) fn top_bar_h(avail: f32) -> f32 {
    if avail >= TOP_KEEP { TOP_H.min(avail) } else { 0.0 }
}

/// Barre fisse del riquadro della finestra: in cima la destinazione, in fondo le azioni, in mezzo
/// il corpo (prima di coda e più destinazioni, che stanno sopra la barra delle azioni).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Frame {
    pub top: Rect,
    pub actions: Rect,
    pub main: Rect,
}

pub(super) fn frame(r: Rect) -> Frame {
    let h = r.h.max(0.0);
    let w = r.w.max(0.0);
    let action_h = ACTIONS_H.min(h);
    let actions = Rect::new(r.x, r.y + h - action_h, w, action_h);
    let avail = (h - action_h).max(0.0);
    let top_h = top_bar_h(avail);
    let top = Rect::new(r.x, r.y, w, top_h);
    let main = Rect::new(r.x, r.y + top_h, w, (avail - top_h).max(0.0));
    Frame { top, actions, main }
}

/// Disposizione del corpo (sotto la barra in cima e sopra coda e più destinazioni).
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Plan {
    /// Una colonna sola (sotto 720 DIP).
    pub narrow: bool,
    /// Il «Dopo» è affiancato come terza colonna (solo da 1200 DIP e se la scelta è attiva).
    pub pinned: bool,
    /// Da 1200 DIP si può affiancare il «Dopo».
    pub can_pin: bool,
    /// Una vista temporanea (Statistiche, Confronto, Piano a passi) occupa il pannello.
    pub temporary: bool,
    /// Scheda effettivamente a vista (in largo «Scrivi» diventa «Revisione»; se il «Dopo» è
    /// affiancato la sua scheda non c'è e si torna a «Revisione»).
    pub active: Tab,
    /// Colonna del testo (editor): sempre in largo, solo con la scheda «Scrivi» in stretto.
    pub text: Option<Rect>,
    /// Zona di rilascio degli allegati: la colonna del testo quando c'è.
    pub drop: Rect,
    /// Rettangolo esterno del pannello (bordo sinistro compreso in largo; tutto il corpo in stretto).
    pub panel: Rect,
    /// Filo verticale a sinistra del pannello, se c'è.
    pub panel_border: Option<f32>,
    /// Fascia delle schede (assente con una vista temporanea).
    pub tabs: Option<Rect>,
    /// Contenuto del pannello (sotto le schede, o tutto il pannello con una vista temporanea).
    pub body: Rect,
    /// Zona dell'elenco della scheda «Revisione».
    pub list: Option<Rect>,
    /// Zona del «Dopo» (terza colonna affiancata o contenuto della scheda «Dopo»).
    pub after: Option<Rect>,
    /// Filo verticale a sinistra della terza colonna del «Dopo».
    pub after_border: Option<f32>,
}

/// Vero se la scheda «Revisione» e a vista: la scheda sospesa sulla parola resta solo per i
/// riferimenti risolti. Con una vista temporanea, la scheda «Dopo» o «Libreria» o in una
/// finestra stretta (dove il testo si vede nella scheda «Scrivi») non e a vista.
pub(super) fn review_visible(plan: &Plan) -> bool {
    !plan.temporary && plan.active == Tab::Revisione
}

/// Scheda effettiva nel largo: «Scrivi» non esiste, e con il «Dopo» affiancato non esiste la sua
/// scheda.
fn effective_tab(tab: Tab, narrow: bool, pinned: bool) -> Tab {
    if narrow {
        tab
    } else if tab == Tab::Scrivi || (pinned && tab == Tab::Dopo) {
        Tab::Revisione
    } else {
        tab
    }
}

fn inner(panel: Rect) -> Rect {
    Rect::new(panel.x + 1.0, panel.y, (panel.w - 1.0).max(0.0), panel.h)
}

fn sheet(area: Rect, temporary: bool) -> (Option<Rect>, Rect) {
    if temporary {
        (None, area)
    } else {
        let h = TABS_H.min(area.h);
        let tabs = Rect::new(area.x, area.y, area.w, h);
        let body = Rect::new(area.x, area.y + h, area.w, (area.h - h).max(0.0));
        (Some(tabs), body)
    }
}

/// Una colonna sola: sotto 720 DIP di larghezza.
pub(super) fn is_narrow(w: f32) -> bool {
    w < NARROW_W
}

/// Dispone il corpo in `r`. `pinned` è la scelta ricordata di affiancare il «Dopo»: vale solo da
/// 1200 DIP e in largo; sotto 1200 la scheda «Dopo» torna al suo posto.
pub(super) fn plan(r: Rect, tab: Tab, temporary: bool, pinned: bool) -> Plan {
    let w = r.w.max(0.0);
    let h = r.h.max(0.0);
    let narrow = is_narrow(w);
    let can_pin = !narrow && w >= SIDE_W;
    let pinned = pinned && can_pin;
    let active = effective_tab(tab, narrow, pinned);
    if narrow {
        let (tabs, body) = sheet(r, temporary);
        let text = (!temporary && active == Tab::Scrivi).then_some(body);
        let drop = text.unwrap_or(Rect::new(r.x, r.y, 0.0, 0.0));
        let list = (!temporary && active == Tab::Revisione).then_some(body);
        let after = (!temporary && active == Tab::Dopo).then_some(body);
        return Plan {
            narrow: true,
            pinned: false,
            can_pin: false,
            temporary,
            active,
            text,
            drop,
            panel: r,
            panel_border: None,
            tabs,
            body,
            list,
            after,
            after_border: None,
        };
    }
    if pinned {
        let side = ((w * SIDE_SHARE / (TEXT_SHARE + 2.0 * SIDE_SHARE)).round()).clamp(PANEL_MIN, PANEL_MAX).min(w / 2.0);
        let text_w = (w - 2.0 * side).max(0.0);
        let text = Rect::new(r.x, r.y, text_w, h);
        let panel = Rect::new(r.x + text_w, r.y, side, h);
        let after_outer = Rect::new(panel.x + panel.w, r.y, (w - text_w - panel.w).max(0.0), h);
        let (tabs, body) = sheet(inner(panel), temporary);
        let after = Rect::new(after_outer.x + 1.0, r.y, (after_outer.w - 1.0).max(0.0), h);
        return Plan {
            narrow: false,
            pinned: true,
            can_pin: true,
            temporary,
            active,
            text: Some(text),
            drop: text,
            panel,
            panel_border: Some(panel.x),
            tabs,
            body,
            list: (!temporary && active == Tab::Revisione).then_some(body),
            after: Some(after),
            after_border: Some(after_outer.x),
        };
    }
    let panel_w = (w * PANEL_FRAC).round().clamp(PANEL_MIN, PANEL_MAX).min(w);
    let text_w = (w - panel_w).max(0.0);
    let text = Rect::new(r.x, r.y, text_w, h);
    let panel = Rect::new(r.x + text_w, r.y, panel_w, h);
    let (tabs, body) = sheet(inner(panel), temporary);
    let after = (!temporary && active == Tab::Dopo).then_some(body);
    Plan {
        narrow: false,
        pinned: false,
        can_pin,
        temporary,
        active,
        text: Some(text),
        drop: text,
        panel,
        panel_border: Some(panel.x),
        tabs,
        body,
        list: (!temporary && active == Tab::Revisione).then_some(body),
        after,
        after_border: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 0.51
    }

    #[test]
    fn clickable_areas_are_clipped_to_the_visible_zone() {
        let area = Rect::new(0.0, 100.0, 200.0, 100.0);
        let mut v = vec![
            ("scheda", Rect::new(0.0, 60.0, 60.0, 26.0)),
            ("sopra", Rect::new(0.0, 60.0, 200.0, 40.0)),
            ("a metà in alto", Rect::new(0.0, 90.0, 200.0, 32.0)),
            ("dentro", Rect::new(10.0, 130.0, 50.0, 20.0)),
            ("a metà in basso", Rect::new(0.0, 190.0, 200.0, 32.0)),
            ("sotto", Rect::new(0.0, 200.0, 200.0, 32.0)),
        ];
        clip_areas(&mut v, 1, area);
        assert_eq!(
            v,
            vec![
                ("scheda", Rect::new(0.0, 60.0, 60.0, 26.0)),
                ("a metà in alto", Rect::new(0.0, 100.0, 200.0, 22.0)),
                ("dentro", Rect::new(10.0, 130.0, 50.0, 20.0)),
                ("a metà in basso", Rect::new(0.0, 190.0, 200.0, 10.0)),
            ]
        );
        // Zona vuota: non resta niente di cliccabile.
        clip_areas(&mut v, 1, Rect::new(0.0, 100.0, 200.0, 0.0));
        assert_eq!(v.len(), 1);
    }

    #[test]
    fn below_720_one_column_with_write_tab_first() {
        let r = Rect::new(0.0, 0.0, 719.0, 600.0);
        let p = plan(r, Tab::Revisione, false, false);
        assert!(p.narrow);
        assert!(!p.pinned && !p.can_pin);
        assert_eq!(p.panel, r, "una colonna sola occupa tutta la larghezza");
        assert_eq!(p.tabs.map(|t| t.w), Some(719.0));
        assert_eq!(p.list, Some(p.body));
        assert!(p.after.is_none());
        assert!(p.text.is_none());
        assert_eq!(tabs_in_order(true, false), [Tab::Scrivi, Tab::Revisione, Tab::Dopo, Tab::Libreria]);
        // La scheda «Scrivi» mostra l'editor e non il pannello.
        let p = plan(r, Tab::Scrivi, false, false);
        assert_eq!(p.text, Some(p.body));
        assert_eq!(p.drop, p.body);
        assert!(p.list.is_none() && p.after.is_none());
        // Con una vista temporanea la scheda sparisce e la vista occupa tutto.
        let p = plan(r, Tab::Scrivi, true, false);
        assert!(p.temporary && p.tabs.is_none() && p.text.is_none());
        assert_eq!(p.body, r);
    }

    #[test]
    fn at_720_text_and_panel_side_by_side() {
        let r = Rect::new(0.0, 0.0, 720.0, 600.0);
        let p = plan(r, Tab::Revisione, false, false);
        assert!(!p.narrow && !p.pinned && !p.can_pin);
        assert!(close(p.panel.w, 330.0), "{}", p.panel.w);
        let text = p.text.expect("testo");
        assert!(close(text.w, 390.0), "{}", text.w);
        assert!(close(text.w + 1.0 + p.body.w, 720.0));
        assert_eq!(p.panel_border, Some(text.w));
        assert_eq!(tabs_in_order(false, false), [Tab::Revisione, Tab::Dopo, Tab::Libreria]);
        // «Scrivi» in largo torna «Revisione».
        assert_eq!(p.active, Tab::Revisione);
        let p = plan(r, Tab::Scrivi, false, false);
        assert_eq!(p.active, Tab::Revisione);
        assert!(p.text.is_some());
        // La scheda «Dopo» usa la zona del pannello sotto le schede.
        let p = plan(r, Tab::Dopo, false, false);
        let after = p.after.expect("Dopo");
        assert_eq!(after.y, r.y + TABS_H);
        assert_eq!(after, p.body);
    }

    #[test]
    fn at_1200_panel_is_42_percent_and_can_pin_after() {
        let r = Rect::new(0.0, 0.0, 1200.0, 700.0);
        let p = plan(r, Tab::Dopo, false, false);
        assert!(p.can_pin && !p.pinned);
        assert!(close(p.panel.w, 504.0), "{}", p.panel.w);
        assert!(close(p.text.expect("testo").w, 696.0));
        // Con «Affianca» il «Dopo» diventa terza colonna e la sua scheda sparisce.
        let p = plan(r, Tab::Dopo, false, true);
        assert!(p.pinned && p.can_pin);
        let text = p.text.expect("testo");
        assert!(close(text.w, 540.0), "{}", text.w);
        assert!(close(p.panel.w, 330.0), "{}", p.panel.w);
        let after = p.after.expect("terza colonna");
        assert!(close(after.w, 329.0), "{}", after.w);
        assert_eq!(p.after_border, Some(text.w + 330.0));
        assert_eq!(p.active, Tab::Revisione);
        assert_eq!(tabs_in_order(false, true), [Tab::Revisione, Tab::Libreria]);
        assert!(p.list.is_some());
        // Sotto 1200 il «Dopo» torna una scheda anche se la scelta è attiva.
        let narrow_enough = Rect::new(0.0, 0.0, 1199.0, 700.0);
        let p = plan(narrow_enough, Tab::Dopo, false, true);
        assert!(!p.pinned && !p.can_pin);
        assert_eq!(p.active, Tab::Dopo);
        assert!(p.after.is_some());
        assert!(tabs_in_order(false, false).contains(&Tab::Dopo));
        let wide = plan(Rect::new(0.0, 0.0, 1600.0, 700.0), Tab::Revisione, false, true);
        assert!(wide.pinned && close(wide.panel.w, 432.0), "{}", wide.panel.w);
    }

    #[test]
    fn pinned_choice_returns_as_a_tab_below_1200_and_stays_pinned_above() {
        // Scelta attiva: a 1200 il «Dopo» è terza colonna, a 1199 torna scheda senza perdere la
        // scelta, a 1200 di nuovo terza colonna.
        let w = |width: f32, tab: Tab| plan(Rect::new(0.0, 0.0, width, 700.0), tab, false, true);
        let above = w(1200.0, Tab::Dopo);
        assert!(above.pinned && above.can_pin);
        assert_eq!(above.active, Tab::Revisione);
        assert!(above.after.is_some() && !tabs_in_order(above.narrow, above.pinned).contains(&Tab::Dopo));
        let below = w(1199.0, Tab::Dopo);
        assert!(!below.pinned && !below.can_pin);
        assert_eq!(below.active, Tab::Dopo);
        assert!(below.after.is_some() && tabs_in_order(below.narrow, below.pinned).contains(&Tab::Dopo));
        let back = w(1200.0, Tab::Dopo);
        assert!(back.pinned && back.after.is_some());
        // Sotto 1200 non c'è «Affianca», sopra sì.
        assert!(!w(1199.0, Tab::Dopo).can_pin);
        assert!(w(1200.0, Tab::Dopo).can_pin);
    }

    #[test]
    fn a_temporary_view_keeps_the_text_and_the_pinned_after() {
        let r = Rect::new(0.0, 0.0, 1300.0, 700.0);
        let p = plan(r, Tab::Revisione, true, false);
        assert!(p.temporary && p.text.is_some() && p.tabs.is_none());
        assert!(p.list.is_none() && p.after.is_none());
        assert_eq!(p.body, inner(p.panel));
        let pinned = plan(r, Tab::Revisione, true, true);
        assert!(pinned.pinned && pinned.tabs.is_none() && pinned.after.is_some());
        assert_eq!(pinned.body, inner(pinned.panel));
    }

    #[test]
    fn low_window_hides_the_top_bar_and_keeps_the_action_bar() {
        assert_eq!(top_bar_h(139.0), 0.0);
        assert_eq!(top_bar_h(140.0), TOP_H);
        let f = frame(Rect::new(0.0, 0.0, 800.0, 180.0));
        assert_eq!(f.actions.h, ACTIONS_H);
        assert_eq!(f.top.h, 0.0, "sotto 140 DIP di contenuto la barra in cima si nasconde");
        assert!(close(f.main.h, 180.0 - ACTIONS_H));
        let f = frame(Rect::new(0.0, 0.0, 800.0, 600.0));
        assert_eq!(f.top.h, TOP_H);
        assert_eq!(f.actions.h, ACTIONS_H);
        assert!(close(f.main.h, 600.0 - TOP_H - ACTIONS_H));
        let f = frame(Rect::new(0.0, 0.0, 800.0, 30.0));
        assert_eq!(f.actions.h, 30.0);
        assert_eq!(f.main.h, 0.0);
    }

    #[test]
    fn layout_uses_the_area_width_in_detached_and_split_panes() {
        // Finestra staccata tipica (800 DIP) → testo e pannello.
        assert!(!plan(Rect::new(0.0, 0.0, 800.0, 600.0), Tab::Revisione, false, false).narrow);
        // Pannello diviso stretto (600 DIP) → una colonna con «Scrivi».
        let p = plan(Rect::new(0.0, 0.0, 600.0, 600.0), Tab::Scrivi, false, false);
        assert!(p.narrow && p.text.is_some());
        assert_eq!(tabs_in_order(p.narrow, p.pinned)[0], Tab::Scrivi);
    }

    #[test]
    fn review_is_visible_only_when_its_tab_is_showing() {
        let wide = Rect::new(0.0, 0.0, 1000.0, 600.0);
        assert!(review_visible(&plan(wide, Tab::Revisione, false, false)));
        assert!(!review_visible(&plan(wide, Tab::Dopo, false, false)));
        assert!(!review_visible(&plan(wide, Tab::Libreria, false, false)));
        // Vista temporanea: la scheda sparisce, la scheda sospesa torna.
        assert!(!review_visible(&plan(wide, Tab::Revisione, true, false)));
        // Finestra staccata larga 800: testo e pannello, Revisione a vista; stretta: si scrive.
        assert!(review_visible(&plan(Rect::new(0.0, 0.0, 800.0, 600.0), Tab::Revisione, false, false)));
        assert!(!review_visible(&plan(Rect::new(0.0, 0.0, 600.0, 600.0), Tab::Scrivi, false, false)));
    }
}
