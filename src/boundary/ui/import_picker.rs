//! Modale in due passi per l'importazione di connessioni SQL o SSH:
//! 1. Scelta dell'applicazione installata (SQL Developer, DBeaver, WinSCP, MobaXterm) oppure
//!    accesso diretto all'importazione da file.
//! 2. Scelta puntuale delle connessioni da importare (caselle di spunta, «Seleziona tutte /
//!    Deseleziona tutte», badge della password, rotella e barra di scorrimento).

use super::scrollbar::{Bar, Hit};
use super::widgets::{self, Style};
use crate::boundary::platform::gfx::{Draw, hex};
use crate::boundary::system::conn_import::AppProbe;
use crate::entity::conn_import::Source;
use crate::entity::geom::Rect;
use crate::entity::i18n::{fill, tr};
use crate::entity::keys::{VK_DOWN, VK_END, VK_ESCAPE, VK_HOME, VK_RETURN, VK_SPACE, VK_UP};
use crate::entity::style;
use crate::entity::style::glyph::{self, Size, Zone};
use crate::entity::theme::{Theme, mix};

const W_APPS: f32 = 560.0;
const W_SELECT: f32 = 620.0;
const PAD_X: f32 = 24.0;
const HEADER_H: f32 = 66.0;
const TOOLBAR_H: f32 = 38.0;
const BODY_PAD_TOP: f32 = 16.0;
const BODY_PAD_BOTTOM: f32 = 16.0;
const CARD_H: f32 = 72.0;
const CARD_GAP: f32 = 10.0;
const ROW_H: f32 = 48.0;
const ROW_GAP: f32 = 4.0;
const FOOTER_H: f32 = 54.0;
const CLOSE_SIZE: f32 = 28.0;
const BTN_H: f32 = 30.0;
const BTN_GAP: f32 = 8.0;
const SCROLL_W: f32 = 10.0;

/// Tipo di connessione candidata (utile per file `.spritzer-connections` misti).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CandidateKind {
    Sql,
    Ssh,
}

/// Singola connessione proposta nello step di selezione prima dell'importazione.
#[derive(Clone, Debug)]
pub struct ImportCandidate {
    pub name: String,
    pub sub: String,
    pub group: String,
    pub kind: CandidateKind,
    pub has_password: bool,
    pub checked: bool,
}

/// Azione prodotta da un evento sulla modale.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ImportEvent {
    None,
    Close,
    PickApp(Source),
    FromFile,
    Back,
    /// Indici (0-based) delle connessioni spuntate da importare.
    Confirm(Vec<usize>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FooterBtn {
    File,
    Back,
    ToggleAll,
    Cancel,
    Primary,
}

enum Step {
    Apps {
        apps: Vec<AppProbe>,
        sel: Option<usize>,
    },
    Select {
        source_label: String,
        items: Vec<ImportCandidate>,
        can_back: bool,
        cursor: usize,
        scroll: f32,
        thumb: Option<f32>,
    },
}

/// Stato della modale di importazione.
pub struct ImportPicker {
    pub sql: bool,
    step: Step,
    hover_row: Option<usize>,
    hover_btn: Option<FooterBtn>,
    hover_close: bool,
}

struct AppsLayout {
    rect: Rect,
    close: Rect,
    cards: Vec<Rect>,
    btn_file: Rect,
    btn_cancel: Rect,
    btn_primary: Rect,
}

struct SelectLayout {
    rect: Rect,
    close: Rect,
    btn_toggle_all: Rect,
    view: Rect,
    rows: Vec<Rect>,
    content_h: f32,
    btn_back: Option<Rect>,
    btn_cancel: Rect,
    btn_primary: Rect,
}

impl SelectLayout {
    fn max_scroll(&self) -> f32 {
        (self.content_h - self.view.h).max(0.0)
    }

    fn bar(&self, scroll: f32) -> Option<Bar> {
        Bar::new(true, Rect::new(self.view.x + self.view.w - SCROLL_W, self.view.y, SCROLL_W, self.view.h), self.view.h, self.max_scroll(), scroll)
    }
}

impl ImportPicker {
    /// Step 1: scelta dell'applicazione installata.
    pub fn new(sql: bool, apps: Vec<AppProbe>) -> Self {
        let sel = apps.iter().position(|a| a.installed && a.connections > 0).or_else(|| apps.iter().position(|a| a.installed));
        Self { sql, step: Step::Apps { apps, sel }, hover_row: None, hover_btn: None, hover_close: false }
    }

    /// Step 2: scelta delle connessioni da importare (tutto selezionato di default).
    pub fn for_selection(sql: bool, source_label: String, items: Vec<ImportCandidate>, can_back: bool) -> Self {
        Self {
            sql,
            step: Step::Select { source_label, items, can_back, cursor: 0, scroll: 0.0, thumb: None },
            hover_row: None,
            hover_btn: None,
            hover_close: false,
        }
    }

    /// App attualmente selezionata nello Step 1.
    pub fn selected_source(&self) -> Option<Source> {
        let Step::Apps { apps, sel } = &self.step else { return None };
        sel.and_then(|i| apps.get(i)).filter(|a| a.installed).map(|a| a.source)
    }

    fn apps_layout(apps: &[AppProbe], bounds: (f32, f32)) -> AppsLayout {
        let n = apps.len().max(1);
        let cards_h = n as f32 * CARD_H + n.saturating_sub(1) as f32 * CARD_GAP;
        let w = W_APPS.min((bounds.0 - 40.0).max(340.0));
        let h = HEADER_H + BODY_PAD_TOP + cards_h + BODY_PAD_BOTTOM + FOOTER_H;
        let x = ((bounds.0 - w) / 2.0).max(16.0);
        let y = ((bounds.1 - h) / 2.0).max(16.0);
        let rect = Rect::new(x, y, w, h);

        let close = Rect::new(x + w - PAD_X - CLOSE_SIZE + 4.0, y + 14.0, CLOSE_SIZE, CLOSE_SIZE);

        let mut cards = Vec::with_capacity(apps.len());
        let mut cy = y + HEADER_H + BODY_PAD_TOP;
        let cw = (w - 2.0 * PAD_X).max(100.0);
        for _ in apps {
            cards.push(Rect::new(x + PAD_X, cy, cw, CARD_H));
            cy += CARD_H + CARD_GAP;
        }

        let fy = y + h - FOOTER_H + (FOOTER_H - BTN_H) / 2.0;
        let primary_w = 104.0;
        let cancel_w = 84.0;
        let file_w = 98.0;
        let right = x + w - PAD_X;
        let btn_primary = Rect::new(right - primary_w, fy, primary_w, BTN_H);
        let btn_cancel = Rect::new(btn_primary.x - BTN_GAP - cancel_w, fy, cancel_w, BTN_H);
        let btn_file = Rect::new(btn_cancel.x - BTN_GAP - file_w, fy, file_w, BTN_H);

        AppsLayout { rect, close, cards, btn_file, btn_cancel, btn_primary }
    }

    fn select_layout(items: &[ImportCandidate], can_back: bool, scroll: f32, bounds: (f32, f32)) -> SelectLayout {
        let w = W_SELECT.min((bounds.0 - 40.0).max(380.0));
        let max_h = (bounds.1 - 64.0).clamp(320.0, 560.0);
        let content_h = (items.len() as f32 * (ROW_H + ROW_GAP) + 8.0).max(ROW_H);
        let ideal_h = HEADER_H + TOOLBAR_H + content_h + 12.0 + FOOTER_H;
        let h = ideal_h.min(max_h);
        let x = ((bounds.0 - w) / 2.0).max(16.0);
        let y = ((bounds.1 - h) / 2.0).max(16.0);
        let rect = Rect::new(x, y, w, h);

        let close = Rect::new(x + w - PAD_X - CLOSE_SIZE + 4.0, y + 14.0, CLOSE_SIZE, CLOSE_SIZE);
        let tb_y = y + HEADER_H + (TOOLBAR_H - 24.0) / 2.0;
        let btn_toggle_all = Rect::new(x + PAD_X, tb_y, 144.0, 24.0);

        let view_y = y + HEADER_H + TOOLBAR_H + 4.0;
        let view_h = (y + h - FOOTER_H - 8.0 - view_y).max(60.0);
        let view = Rect::new(x + PAD_X, view_y, w - 2.0 * PAD_X, view_h);

        let has_bar = content_h > view_h + 0.5;
        let rw = (view.w - if has_bar { SCROLL_W + 6.0 } else { 0.0 }).max(100.0);
        let mut rows = Vec::with_capacity(items.len());
        let mut ry = view.y + 2.0 - scroll;
        for _ in items {
            rows.push(Rect::new(view.x, ry, rw, ROW_H));
            ry += ROW_H + ROW_GAP;
        }

        let fy = y + h - FOOTER_H + (FOOTER_H - BTN_H) / 2.0;
        let primary_w = 136.0;
        let cancel_w = 84.0;
        let right = x + w - PAD_X;
        let btn_primary = Rect::new(right - primary_w, fy, primary_w, BTN_H);
        let btn_cancel = Rect::new(btn_primary.x - BTN_GAP - cancel_w, fy, cancel_w, BTN_H);
        let btn_back = can_back.then(|| Rect::new(x + PAD_X, fy, 98.0, BTN_H));

        SelectLayout { rect, close, btn_toggle_all, view, rows, content_h, btn_back, btn_cancel, btn_primary }
    }

    pub fn key(&mut self, vk: u16) -> ImportEvent {
        match &mut self.step {
            Step::Apps { apps, sel } => {
                let enabled: Vec<usize> = apps.iter().enumerate().filter(|(_, a)| a.installed).map(|(i, _)| i).collect();
                match vk {
                    VK_ESCAPE => ImportEvent::Close,
                    VK_RETURN => match sel.and_then(|i| apps.get(i)).filter(|a| a.installed).map(|a| a.source) {
                        Some(s) => ImportEvent::PickApp(s),
                        None => ImportEvent::None,
                    },
                    VK_UP | VK_DOWN | VK_HOME | VK_END if !enabled.is_empty() => {
                        let pos = sel.and_then(|s| enabled.iter().position(|&k| k == s));
                        let n = enabled.len();
                        let next = match (vk, pos) {
                            (VK_HOME, _) | (VK_DOWN, None) => 0,
                            (VK_END, _) | (VK_UP, None) => n - 1,
                            (VK_DOWN, Some(p)) => (p + 1) % n,
                            (_, Some(p)) => (p + n - 1) % n,
                            _ => 0,
                        };
                        *sel = Some(enabled[next]);
                        ImportEvent::None
                    }
                    _ => ImportEvent::None,
                }
            }
            Step::Select { items, can_back, cursor, .. } => match vk {
                VK_ESCAPE => if *can_back { ImportEvent::Back } else { ImportEvent::Close },
                VK_RETURN => {
                    let chosen: Vec<usize> = items.iter().enumerate().filter(|(_, c)| c.checked).map(|(i, _)| i).collect();
                    if chosen.is_empty() { ImportEvent::None } else { ImportEvent::Confirm(chosen) }
                }
                VK_SPACE if !items.is_empty() => {
                    if let Some(it) = items.get_mut(*cursor) {
                        it.checked = !it.checked;
                    }
                    ImportEvent::None
                }
                VK_UP | VK_DOWN | VK_HOME | VK_END if !items.is_empty() => {
                    let n = items.len();
                    *cursor = match vk {
                        VK_HOME => 0,
                        VK_END => n - 1,
                        VK_DOWN => (*cursor + 1).min(n - 1),
                        _ => cursor.saturating_sub(1),
                    };
                    ImportEvent::None
                }
                _ => ImportEvent::None,
            },
        }
    }

    pub fn wheel(&mut self, delta: i32, bounds: (f32, f32)) -> bool {
        let Step::Select { items, can_back, scroll, .. } = &mut self.step else { return false };
        let lay = Self::select_layout(items, *can_back, *scroll, bounds);
        let step = if delta > 0 { -(ROW_H + ROW_GAP) * 2.0 } else { (ROW_H + ROW_GAP) * 2.0 };
        let next = (*scroll + step).clamp(0.0, lay.max_scroll());
        let changed = (next - *scroll).abs() > 0.1;
        *scroll = next;
        changed
    }

    pub fn mouse_up(&mut self) {
        if let Step::Select { thumb, .. } = &mut self.step {
            *thumb = None;
        }
    }

    pub fn mouse_move(&mut self, x: f32, y: f32, bounds: (f32, f32)) -> bool {
        match &mut self.step {
            Step::Apps { apps, sel } => {
                let lay = Self::apps_layout(apps, bounds);
                let has_sel = sel.and_then(|i| apps.get(i)).is_some_and(|a| a.installed);
                let close = lay.close.contains(x, y);
                let row = lay.cards.iter().enumerate().find(|(i, r)| apps[*i].installed && r.contains(x, y)).map(|(i, _)| i);
                let btn = if lay.btn_primary.contains(x, y) && has_sel {
                    Some(FooterBtn::Primary)
                } else if lay.btn_cancel.contains(x, y) {
                    Some(FooterBtn::Cancel)
                } else if lay.btn_file.contains(x, y) {
                    Some(FooterBtn::File)
                } else {
                    None
                };
                let changed = self.hover_close != close || self.hover_row != row || self.hover_btn != btn;
                self.hover_close = close;
                self.hover_row = row;
                self.hover_btn = btn;
                changed
            }
            Step::Select { items, can_back, scroll, thumb, .. } => {
                let lay = Self::select_layout(items, *can_back, *scroll, bounds);
                if let (Some(off), Some(bar)) = (*thumb, lay.bar(*scroll)) {
                    let v = bar.drag(off, 0.0, y);
                    let changed = (v - *scroll).abs() > 0.1;
                    *scroll = v;
                    return changed;
                }
                let close = lay.close.contains(x, y);
                let any_checked = items.iter().any(|c| c.checked);
                let row = if lay.view.contains(x, y) {
                    lay.rows.iter().enumerate().find(|(_, r)| r.contains(x, y)).map(|(i, _)| i)
                } else {
                    None
                };
                let btn = if lay.btn_primary.contains(x, y) && any_checked {
                    Some(FooterBtn::Primary)
                } else if lay.btn_cancel.contains(x, y) {
                    Some(FooterBtn::Cancel)
                } else if lay.btn_back.is_some_and(|r| r.contains(x, y)) {
                    Some(FooterBtn::Back)
                } else if lay.btn_toggle_all.contains(x, y) {
                    Some(FooterBtn::ToggleAll)
                } else {
                    None
                };
                let changed = self.hover_close != close || self.hover_row != row || self.hover_btn != btn;
                self.hover_close = close;
                self.hover_row = row;
                self.hover_btn = btn;
                changed
            }
        }
    }

    pub fn click(&mut self, x: f32, y: f32, bounds: (f32, f32)) -> ImportEvent {
        match &mut self.step {
            Step::Apps { apps, sel } => {
                let lay = Self::apps_layout(apps, bounds);
                if !lay.rect.contains(x, y) || lay.close.contains(x, y) || lay.btn_cancel.contains(x, y) {
                    return ImportEvent::Close;
                }
                if lay.btn_file.contains(x, y) {
                    return ImportEvent::FromFile;
                }
                if lay.btn_primary.contains(x, y)
                    && let Some(s) = sel.and_then(|i| apps.get(i)).filter(|a| a.installed).map(|a| a.source)
                {
                    return ImportEvent::PickApp(s);
                }
                for (i, r) in lay.cards.iter().enumerate() {
                    if apps[i].installed && r.contains(x, y) {
                        if *sel == Some(i) {
                            return ImportEvent::PickApp(apps[i].source);
                        }
                        *sel = Some(i);
                        return ImportEvent::None;
                    }
                }
                ImportEvent::None
            }
            Step::Select { items, can_back, cursor, scroll, thumb, .. } => {
                let lay = Self::select_layout(items, *can_back, *scroll, bounds);
                if !lay.rect.contains(x, y) || lay.close.contains(x, y) || lay.btn_cancel.contains(x, y) {
                    return ImportEvent::Close;
                }
                if lay.btn_back.is_some_and(|r| r.contains(x, y)) {
                    return ImportEvent::Back;
                }
                if lay.btn_toggle_all.contains(x, y) {
                    let all_on = items.iter().all(|c| c.checked);
                    for c in items.iter_mut() {
                        c.checked = !all_on;
                    }
                    return ImportEvent::None;
                }
                if lay.btn_primary.contains(x, y) {
                    let chosen: Vec<usize> = items.iter().enumerate().filter(|(_, c)| c.checked).map(|(i, _)| i).collect();
                    return if chosen.is_empty() { ImportEvent::None } else { ImportEvent::Confirm(chosen) };
                }
                if let Some(bar) = lay.bar(*scroll)
                    && let Some(hit) = bar.press(x, y)
                {
                    match hit {
                        Hit::Thumb { off } => *thumb = Some(off),
                        Hit::Track { forward } => *scroll = bar.page(forward),
                    }
                    return ImportEvent::None;
                }
                if lay.view.contains(x, y) {
                    for (i, r) in lay.rows.iter().enumerate() {
                        if r.contains(x, y) {
                            *cursor = i;
                            items[i].checked = !items[i].checked;
                            return ImportEvent::None;
                        }
                    }
                }
                ImportEvent::None
            }
        }
    }

    pub fn draw(&self, d: &mut Draw, t: &Theme, bounds: (f32, f32)) {
        match &self.step {
            Step::Apps { apps, sel } => self.draw_apps(d, t, apps, *sel, bounds),
            Step::Select { source_label, items, can_back, cursor, scroll, .. } => {
                self.draw_select(d, t, source_label, items, *can_back, *cursor, *scroll, bounds);
            }
        }
    }

    fn draw_apps(&self, d: &mut Draw, t: &Theme, apps: &[AppProbe], sel: Option<usize>, bounds: (f32, f32)) {
        let lay = Self::apps_layout(apps, bounds);
        let r = lay.rect;
        let o = widgets::tones(t);
        widgets::modal(d, t, r, bounds);

        // Intestazione: icona import + titolo + sottotitolo + chiusura.
        let icon_r = Rect::new(r.x + PAD_X, r.y + 16.0, 28.0, 28.0);
        d.fill_round(icon_r.x, icon_r.y, icon_r.w, icon_r.h, 6.0, hex(o.accent_soft));
        widgets::icon(d, glyph::IMPORT, icon_r, Size::Header, hex(t.accent));

        let title = if self.sql { tr("Importa connessioni SQL") } else { tr("Importa connessioni SSH") };
        let subtitle = tr("Scegli l'applicazione da cui importare connessioni e password salvate");
        let tx = icon_r.x + icon_r.w + 12.0;
        let tw = (lay.close.x - tx - 10.0).max(80.0);
        d.ui_text_as(title, tx, r.y + 12.0, tw, 22.0, hex(t.fg), style::FONT_TITLE, true);
        d.ui_text_as(subtitle, tx, r.y + 36.0, tw, 18.0, hex(t.muted), style::FONT_SMALL, false);

        widgets::icon_button(d, t, lay.close, glyph::CANCEL, Size::Header, Zone::Raised, self.hover_close, hex(if self.hover_close { t.fg } else { t.muted }));
        widgets::rule(d, t, r.x + 1.0, r.y + HEADER_H, r.w - 2.0, 1.0);

        // Card delle applicazioni.
        for (i, (app, cr)) in apps.iter().zip(&lay.cards).enumerate() {
            let selected = sel == Some(i) && app.installed;
            let hover = self.hover_row == Some(i) && app.installed;
            let alpha = if app.installed { 1.0 } else { 0.48 };
            let rad = 8.0;

            let bg = if selected {
                o.accent_soft
            } else if hover {
                o.hover_raised
            } else {
                o.pane
            };
            let border = if selected {
                t.accent
            } else if hover {
                mix(o.border_strong, t.accent, 0.45)
            } else {
                o.border
            };
            d.fill_round(cr.x, cr.y, cr.w, cr.h, rad, hex(bg));
            d.outline_round(cr.x, cr.y, cr.w, cr.h, rad, hex(border), if selected { 1.5 } else { 1.0 });

            // Icona vettoriale dell'applicazione (40x40).
            let is = 40.0;
            let ix = cr.x + 14.0;
            let iy = cr.y + (cr.h - is) / 2.0;
            draw_app_icon(d, app.source, ix, iy, is, alpha);

            // Badge di stato a destra.
            let (badge_text, badge_bg, badge_fg) = badge_for(app, t, &o);
            let bw = d.r.ui_text_width_as(&badge_text, style::FONT_SMALL, true) + 16.0;
            let bh = 22.0;
            let chev_space = if selected { 22.0 } else { 4.0 };
            let bx = cr.x + cr.w - 14.0 - chev_space - bw;
            let by = cr.y + 15.0;
            d.fill_round(bx, by, bw, bh, 11.0, hex(badge_bg).with_alpha(if app.installed { 1.0 } else { 0.7 }));
            d.ui_text_as(&badge_text, bx + 8.0, style::center_y(by, bh, 15.0), bw - 12.0, 16.0, hex(badge_fg).with_alpha(alpha), style::FONT_SMALL, true);

            if selected {
                widgets::icon(d, glyph::CHEVRON_RIGHT, Rect::new(cr.x + cr.w - 28.0, cr.y, 18.0, cr.h), Size::Header, hex(t.accent));
            }

            // Nome e descrizione.
            let text_x = ix + is + 14.0;
            let name_w = (bx - text_x - 10.0).max(60.0);
            let sub_w = (cr.x + cr.w - text_x - 16.0 - if selected { 20.0 } else { 0.0 }).max(60.0);
            d.ui_text_as(app.source.label(), text_x, cr.y + 15.0, name_w, 20.0, hex(t.fg).with_alpha(alpha), style::FONT_BODY + 0.5, true);
            d.ui_text_as(tr(app.source.subtitle()), text_x, cr.y + 39.0, sub_w, 18.0, hex(t.muted).with_alpha(alpha), style::FONT_SMALL, false);
        }

        // Piede con suggerimento tasti e pulsanti.
        let footer_y = r.y + r.h - FOOTER_H;
        widgets::rule(d, t, r.x + 1.0, footer_y, r.w - 2.0, 1.0);
        let hint_w = (lay.btn_file.x - (r.x + PAD_X) - 12.0).max(0.0);
        if hint_w > 60.0 {
            d.ui_text_as(tr("↑↓ scegli · Invio continua · Esc chiudi"), r.x + PAD_X, style::center_y(footer_y, FOOTER_H, 16.0), hint_w, 18.0, hex(t.muted), style::FONT_SMALL, false);
        }
        widgets::draw_button_icon(d, t, lay.btn_file, glyph::FOLDER, tr("Da file…"), Style::Normal, true, self.hover_btn == Some(FooterBtn::File), false);
        widgets::draw_button(d, t, lay.btn_cancel, tr("Annulla"), Style::Normal, true, self.hover_btn == Some(FooterBtn::Cancel), false);
        let can_next = self.selected_source().is_some();
        widgets::draw_button(d, t, lay.btn_primary, tr("Avanti →"), Style::Primary, can_next, self.hover_btn == Some(FooterBtn::Primary) && can_next, false);
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_select(&self, d: &mut Draw, t: &Theme, source_label: &str, items: &[ImportCandidate], can_back: bool, cursor: usize, scroll: f32, bounds: (f32, f32)) {
        let lay = Self::select_layout(items, can_back, scroll, bounds);
        let r = lay.rect;
        let o = widgets::tones(t);
        widgets::modal(d, t, r, bounds);

        // Intestazione.
        let icon_r = Rect::new(r.x + PAD_X, r.y + 16.0, 28.0, 28.0);
        d.fill_round(icon_r.x, icon_r.y, icon_r.w, icon_r.h, 6.0, hex(o.accent_soft));
        widgets::icon(d, glyph::IMPORT, icon_r, Size::Header, hex(t.accent));

        let checked_n = items.iter().filter(|c| c.checked).count();
        let checked_pwd = items.iter().filter(|c| c.checked && c.has_password).count();
        let mixed = items.iter().any(|c| c.kind == CandidateKind::Sql) && items.iter().any(|c| c.kind == CandidateKind::Ssh);
        let title = tr("Scegli le connessioni da importare");
        let subtitle = if checked_pwd > 0 {
            fill("{} · {} di {} selezionate · {} con password", &[source_label, &checked_n.to_string(), &items.len().to_string(), &checked_pwd.to_string()])
        } else {
            fill("{} · {} di {} selezionate", &[source_label, &checked_n.to_string(), &items.len().to_string()])
        };
        let tx = icon_r.x + icon_r.w + 12.0;
        let tw = (lay.close.x - tx - 10.0).max(80.0);
        d.ui_text_as(title, tx, r.y + 12.0, tw, 22.0, hex(t.fg), style::FONT_TITLE, true);
        d.ui_text_as(&subtitle, tx, r.y + 36.0, tw, 18.0, hex(t.muted), style::FONT_SMALL, false);

        widgets::icon_button(d, t, lay.close, glyph::CANCEL, Size::Header, Zone::Raised, self.hover_close, hex(if self.hover_close { t.fg } else { t.muted }));
        widgets::rule(d, t, r.x + 1.0, r.y + HEADER_H, r.w - 2.0, 1.0);

        // Barra strumenti: seleziona/deseleziona tutte.
        let all_on = !items.is_empty() && items.iter().all(|c| c.checked);
        let toggle_lbl = if all_on { tr("Deseleziona tutte") } else { tr("Seleziona tutte") };
        widgets::draw_button(d, t, lay.btn_toggle_all, toggle_lbl, Style::Normal, !items.is_empty(), self.hover_btn == Some(FooterBtn::ToggleAll), false);
        let h_x = lay.btn_toggle_all.x + lay.btn_toggle_all.w + 12.0;
        let h_w = (r.x + r.w - PAD_X - h_x).max(0.0);
        if h_w > 60.0 {
            d.ui_text_as(tr("Click o Spazio per selezionare"), h_x, style::center_y(lay.btn_toggle_all.y, lay.btn_toggle_all.h, 15.0), h_w, 16.0, hex(t.muted), style::FONT_SMALL, false);
        }

        // Elenco scorrevole delle connessioni candidate.
        d.push_clip(lay.view.x, lay.view.y, lay.view.w, lay.view.h);
        for (i, (item, rr)) in items.iter().zip(&lay.rows).enumerate() {
            if rr.y + rr.h < lay.view.y || rr.y > lay.view.y + lay.view.h {
                continue;
            }
            let hover = self.hover_row == Some(i);
            let focused = cursor == i;
            let bg = if item.checked {
                mix(o.pane, t.accent, 0.10)
            } else if hover {
                o.hover_raised
            } else {
                o.pane
            };
            let border = if focused { t.accent } else if item.checked { mix(o.border, t.accent, 0.45) } else { o.border };
            d.fill_round(rr.x, rr.y, rr.w, rr.h, 6.0, hex(bg));
            d.outline_round(rr.x, rr.y, rr.w, rr.h, 6.0, hex(border), if focused { 1.3 } else { 1.0 });

            // Casella di spunta 16x16.
            let cb_s = 16.0;
            let cb_x = rr.x + 12.0;
            let cb_y = rr.y + (rr.h - cb_s) / 2.0;
            draw_checkbox(d, t, &o, cb_x, cb_y, cb_s, item.checked);

            // Pill a destra (password + gruppo + tipo).
            let mut rx = rr.x + rr.w - 10.0;
            if item.has_password {
                let lbl = tr("password");
                let pw = d.r.ui_text_width_as(lbl, style::FONT_SMALL, true) + 14.0;
                rx -= pw;
                let py = rr.y + (rr.h - 20.0) / 2.0;
                d.fill_round(rx, py, pw, 20.0, 10.0, hex(mix(o.pane, t.ok, 0.22)));
                d.ui_text_as(lbl, rx + 7.0, style::center_y(py, 20.0, 14.0), pw - 10.0, 16.0, hex(t.ok), style::FONT_SMALL, true);
                rx -= 6.0;
            }
            if !item.group.is_empty() {
                let gw = (d.r.ui_text_width_as(&item.group, style::FONT_SMALL, false) + 14.0).min(130.0);
                rx -= gw;
                let py = rr.y + (rr.h - 20.0) / 2.0;
                d.fill_round(rx, py, gw, 20.0, 10.0, hex(o.raised));
                d.ui_text_as(&item.group, rx + 7.0, style::center_y(py, 20.0, 14.0), gw - 12.0, 16.0, hex(t.muted), style::FONT_SMALL, false);
                rx -= 6.0;
            }
            if mixed {
                let kl = if item.kind == CandidateKind::Sql { "SQL" } else { "SSH" };
                let kw = 36.0;
                rx -= kw;
                let py = rr.y + (rr.h - 20.0) / 2.0;
                d.fill_round(rx, py, kw, 20.0, 10.0, hex(o.accent_soft));
                d.ui_text_as(kl, rx + 6.0, style::center_y(py, 20.0, 14.0), kw - 8.0, 16.0, hex(t.accent), style::FONT_SMALL, true);
                rx -= 6.0;
            }

            let nx = cb_x + cb_s + 12.0;
            let nw = (rx - nx - 6.0).max(60.0);
            let alpha = if item.checked { 1.0 } else { 0.6 };
            d.ui_text_as(&item.name, nx, rr.y + 7.0, nw, 20.0, hex(t.fg).with_alpha(alpha), style::FONT_BODY, true);
            d.ui_text_as(&item.sub, nx, rr.y + 27.0, nw, 16.0, hex(t.muted).with_alpha(alpha), style::FONT_SMALL, false);
        }
        d.pop_clip();

        if let Some(bar) = lay.bar(scroll) {
            bar.draw(d, t, None);
        }

        // Piè di pagina.
        let fy = r.y + r.h - FOOTER_H;
        widgets::rule(d, t, r.x + 1.0, fy, r.w - 2.0, 1.0);
        if let Some(br) = lay.btn_back {
            widgets::draw_button(d, t, br, tr("← Indietro"), Style::Normal, true, self.hover_btn == Some(FooterBtn::Back), false);
        }
        widgets::draw_button(d, t, lay.btn_cancel, tr("Annulla"), Style::Normal, true, self.hover_btn == Some(FooterBtn::Cancel), false);
        let can_import = checked_n > 0;
        let primary_lbl = if checked_n > 0 {
            fill("Importa ({})", &[&checked_n.to_string()])
        } else {
            tr("Importa").to_string()
        };
        widgets::draw_button(d, t, lay.btn_primary, &primary_lbl, Style::Primary, can_import, self.hover_btn == Some(FooterBtn::Primary) && can_import, false);
    }
}

fn draw_checkbox(d: &mut Draw, t: &Theme, o: &style::Tones, x: f32, y: f32, s: f32, checked: bool) {
    if checked {
        d.fill_round(x, y, s, s, 4.0, hex(t.accent));
        d.polyline(&[(x + s * 0.22, y + s * 0.52), (x + s * 0.44, y + s * 0.74), (x + s * 0.80, y + s * 0.28)], hex(t.bg), Some(1.8));
    } else {
        d.fill_round(x, y, s, s, 4.0, hex(o.raised));
        d.outline_round(x, y, s, s, 4.0, hex(o.border_strong), 1.2);
    }
}

fn badge_for(app: &AppProbe, t: &Theme, o: &style::Tones) -> (String, u32, u32) {
    if !app.installed {
        return (tr("Non trovata").to_string(), o.raised, t.muted);
    }
    if app.connections == 0 {
        return (tr("Nessuna connessione").to_string(), o.raised, t.muted);
    }
    let conn_txt = if app.connections == 1 {
        tr("1 connessione").to_string()
    } else {
        fill("{} connessioni", &[&app.connections.to_string()])
    };
    let text = if app.passwords > 0 {
        fill("{} · {} pwd", &[&conn_txt, &app.passwords.to_string()])
    } else {
        conn_txt
    };
    (text, mix(o.pane, t.ok, 0.22), t.ok)
}

/// Icona vettoriale dedicata a ciascuna applicazione supportata (quadrato arrotondato s×s).
fn draw_app_icon(d: &mut Draw, source: Source, x: f32, y: f32, s: f32, alpha: f32) {
    let c = |v: u32| hex(v).with_alpha(alpha);
    let white = c(0xFFFFFF);
    let r = s * 0.22;
    let p = |fx: f32, fy: f32| (x + fx * s, y + fy * s);
    let sw = (s * 0.065).max(1.4);

    match source {
        Source::SqlDeveloper => {
            // Rosso Oracle con cilindro database bianco stilizzato.
            d.fill_round(x, y, s, s, r, c(0xC74634));
            d.outline_round(x + s * 0.24, y + s * 0.22, s * 0.52, s * 0.18, s * 0.09, white, sw);
            d.polyline(&[p(0.24, 0.31), p(0.24, 0.70)], white, Some(sw));
            d.polyline(&[p(0.76, 0.31), p(0.76, 0.70)], white, Some(sw));
            d.polyline(&[p(0.24, 0.51), p(0.36, 0.56), p(0.64, 0.56), p(0.76, 0.51)], white, Some(sw));
            d.polyline(&[p(0.24, 0.70), p(0.36, 0.76), p(0.64, 0.76), p(0.76, 0.70)], white, Some(sw));
        }
        Source::DBeaver => {
            // Castoro mascotte di DBeaver su fondo marrone caldo.
            d.fill_round(x, y, s, s, r, c(0x42312B));
            // Orecchie del castoro.
            d.ellipse(x + s * 0.24, y + s * 0.28, s * 0.11, s * 0.12, c(0x8D6348), None);
            d.ellipse(x + s * 0.76, y + s * 0.28, s * 0.11, s * 0.12, c(0x8D6348), None);
            d.ellipse(x + s * 0.25, y + s * 0.29, s * 0.055, s * 0.06, c(0xDFC3A5), None);
            d.ellipse(x + s * 0.75, y + s * 0.29, s * 0.055, s * 0.06, c(0xDFC3A5), None);
            // Testa tondeggiante.
            d.ellipse(x + s * 0.50, y + s * 0.52, s * 0.32, s * 0.30, c(0x9E7154), None);
            // Guance / muso chiaro.
            d.ellipse(x + s * 0.41, y + s * 0.61, s * 0.14, s * 0.11, c(0xE8D2B8), None);
            d.ellipse(x + s * 0.59, y + s * 0.61, s * 0.14, s * 0.11, c(0xE8D2B8), None);
            // Denti bianchi da castoro.
            d.fill_round(x + s * 0.41, y + s * 0.66, s * 0.18, s * 0.14, s * 0.03, white);
            d.polyline(&[p(0.50, 0.66), p(0.50, 0.80)], c(0x42312B), Some((s * 0.03).max(1.0)));
            // Naso scuro.
            d.ellipse(x + s * 0.50, y + s * 0.55, s * 0.085, s * 0.06, c(0x2B1B15), None);
            // Occhi con riflesso bianco.
            d.ellipse(x + s * 0.37, y + s * 0.43, s * 0.055, s * 0.065, c(0x221612), None);
            d.ellipse(x + s * 0.63, y + s * 0.43, s * 0.055, s * 0.065, c(0x221612), None);
            d.ellipse(x + s * 0.39, y + s * 0.41, s * 0.02, s * 0.02, white, None);
            d.ellipse(x + s * 0.65, y + s * 0.41, s * 0.02, s * 0.02, white, None);
        }
        Source::WinScp => {
            // Verde smeraldo con frecce di trasferimento bidirezionali.
            d.fill_round(x, y, s, s, r, c(0x2E7D32));
            d.polyline(&[p(0.24, 0.38), p(0.74, 0.38)], white, Some(sw));
            d.polyline(&[p(0.60, 0.26), p(0.74, 0.38), p(0.60, 0.50)], white, Some(sw));
            d.polyline(&[p(0.76, 0.64), p(0.26, 0.64)], white, Some(sw));
            d.polyline(&[p(0.40, 0.52), p(0.26, 0.64), p(0.40, 0.76)], white, Some(sw));
        }
        Source::MobaXterm => {
            // Blu intenso con prompt terminale `>_` e `X` di accento.
            d.fill_round(x, y, s, s, r, c(0x1E5AA8));
            d.polyline(&[p(0.20, 0.32), p(0.42, 0.50), p(0.20, 0.68)], white, Some(sw));
            d.polyline(&[p(0.46, 0.68), p(0.64, 0.68)], white, Some(sw));
            d.polyline(&[p(0.66, 0.26), p(0.82, 0.44)], c(0x7CC4FA), Some(sw));
            d.polyline(&[p(0.82, 0.26), p(0.66, 0.44)], c(0x7CC4FA), Some(sw));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn probes() -> Vec<AppProbe> {
        vec![
            AppProbe { source: Source::SqlDeveloper, installed: false, connections: 0, passwords: 0 },
            AppProbe { source: Source::DBeaver, installed: true, connections: 4, passwords: 3 },
        ]
    }

    #[test]
    fn seleziona_prima_installata_e_conferma_con_invio() {
        let mut p = ImportPicker::new(true, probes());
        assert_eq!(p.selected_source(), Some(Source::DBeaver));
        assert_eq!(p.key(VK_RETURN), ImportEvent::PickApp(Source::DBeaver));
        assert_eq!(p.key(VK_ESCAPE), ImportEvent::Close);
    }

    #[test]
    fn navigazione_tastiera_tra_installate() {
        let apps = vec![
            AppProbe { source: Source::WinScp, installed: true, connections: 2, passwords: 1 },
            AppProbe { source: Source::MobaXterm, installed: true, connections: 5, passwords: 2 },
        ];
        let mut p = ImportPicker::new(false, apps);
        assert_eq!(p.selected_source(), Some(Source::WinScp));
        p.key(VK_DOWN);
        assert_eq!(p.selected_source(), Some(Source::MobaXterm));
        p.key(VK_UP);
        assert_eq!(p.selected_source(), Some(Source::WinScp));
    }

    #[test]
    fn selezione_connessioni_spazio_e_conferma() {
        let items = vec![
            ImportCandidate { name: "prod".into(), sub: "db.local".into(), group: "Work".into(), kind: CandidateKind::Sql, has_password: true, checked: true },
            ImportCandidate { name: "dev".into(), sub: "dev.local".into(), group: "".into(), kind: CandidateKind::Sql, has_password: false, checked: true },
        ];
        let mut p = ImportPicker::for_selection(true, "DBeaver".into(), items, true);
        assert_eq!(p.key(VK_SPACE), ImportEvent::None);
        assert_eq!(p.key(VK_RETURN), ImportEvent::Confirm(vec![1]));
        assert_eq!(p.key(VK_ESCAPE), ImportEvent::Back);
    }
}
