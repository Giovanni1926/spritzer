//! Schede e contenuto del pannello della finestra del prompt (#204): la fascia delle schede
//! (Revisione con il numero da decidere, Dopo con il risparmio, Libreria; «Scrivi» in una
//! colonna sola), l'elenco di oggi nella scheda «Revisione» con tutta l'altezza e la fascia in
//! cima al «Dopo» con «Affianca»/«Sgancia».

use super::layout::{Plan, Tab, AFTER_HEAD_H, TAB_H, TABS_H, tabs_in_order};
use super::{BTN_H, Hit, PAD, PromptView, ROW_H};
use crate::boundary::platform::gfx::{Draw, hex};
use crate::boundary::ui::widgets::{self, Style};
use crate::entity::i18n::{fill, tr};
use crate::entity::layout::Rect;
use crate::entity::style::glyph::{self, Size};
use crate::entity::style::{self, tones};
use crate::entity::theme::Theme;

/// Voce della fascia delle schede (dati puri, provabili senza disegnare).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct TabItem {
    pub tab: Tab,
    pub label: String,
    /// Numero delle cose da decidere, o `None` se non ce ne sono.
    pub badge: Option<String>,
    /// Risparmio mostrato accanto a «Dopo» (es. «−81%»).
    pub extra: Option<String>,
    /// Segno di fatto accanto a «Revisione» quando non c'è niente da decidere.
    pub ok: bool,
}

/// Contenuto delle schede per la disposizione corrente.
pub(super) fn tab_items(narrow: bool, pinned: bool, decide: usize, saving: Option<i32>) -> Vec<TabItem> {
    tabs_in_order(narrow, pinned)
        .into_iter()
        .map(|tab| TabItem {
            tab,
            label: tr(tab.label()).to_string(),
            badge: (tab == Tab::Revisione && decide > 0).then(|| decide.to_string()),
            extra: (tab == Tab::Dopo).then(|| saving.map(|p| format!("−{p}%"))).flatten(),
            ok: tab == Tab::Revisione && decide == 0,
        })
        .collect()
}

struct Piece {
    w: f32,
    label_w: f32,
    badge_w: f32,
    extra_w: f32,
    ok_w: f32,
}

fn label_width(d: &Draw, item: &TabItem) -> f32 {
    d.r.ui_text_width_sized(&item.label, style::FONT_BODY, true)
        .max(d.r.ui_text_width_sized(&item.label, style::FONT_BODY, false))
}

fn badge_text_width(d: &Draw, badge: &str) -> f32 {
    d.r.ui_text_width_sized(badge, style::FONT_SMALL, true)
}

fn measure_piece(d: &Draw, item: &TabItem, pad: f32, show_extra: bool, show_ok: bool, show_badge: bool) -> Piece {
    let lw = label_width(d, item);
    let badge_w = match (&item.badge, show_badge) {
        (Some(b), true) => (badge_text_width(d, b) + 10.0).max(16.0) + 6.0,
        _ => 0.0,
    };
    let extra_w = match (&item.extra, show_extra) {
        (Some(e), true) => d.r.ui_text_width_sized(e, style::FONT_SMALL, false) + 6.0,
        _ => 0.0,
    };
    let ok_w = if item.ok && show_ok { 6.0 + 12.0 } else { 0.0 };
    Piece { w: pad * 2.0 + lw + badge_w + extra_w + ok_w, label_w: lw, badge_w, extra_w, ok_w }
}

fn total_width(d: &Draw, items: &[TabItem], pad: f32, extra: bool, ok: bool, badge: bool) -> f32 {
    items.iter().map(|it| measure_piece(d, it, pad, extra, ok, badge).w).sum::<f32>() + 2.0 * (items.len().saturating_sub(1)) as f32
}

/// Disegna la fascia delle schede in `r`; restituisce le zone cliccabili.
pub(super) fn draw_tabs(pv: &mut PromptView, d: &mut Draw, t: &Theme, plan: &Plan, r: Rect, hover: Option<(f32, f32)>) -> Vec<(Hit, Rect)> {
    let mut hits = Vec::new();
    if r.w <= 0.0 || r.h <= 0.0 {
        return hits;
    }
    let o = tones(t);
    d.fill(r.x, r.y, r.w, r.h, hex(o.chrome));
    let items = tab_items(plan.narrow, plan.pinned, pv.analysis.decide_count(), pv.analysis.saving_pct());
    let mut pad = 10.0;
    let mut show_extra = true;
    let mut show_ok = true;
    let mut show_badge = true;
    let avail = (r.w - 16.0).max(0.0);
    while total_width(d, &items, pad, show_extra, show_ok, show_badge) > avail {
        if show_extra {
            show_extra = false;
        } else if show_ok {
            show_ok = false;
        } else if show_badge {
            show_badge = false;
        } else if pad > 6.0 {
            pad = 6.0;
        } else {
            break;
        }
    }
    let y = r.y + ((r.h.min(TABS_H) - TAB_H) / 2.0).max(0.0);
    let mut x = r.x + 8.0;
    let limit = r.x + r.w - 4.0;
    for it in &items {
        let piece = measure_piece(d, it, pad, show_extra, show_ok, show_badge);
        if x >= limit {
            break;
        }
        let w = piece.w.min(limit - x);
        if w < 12.0 {
            break;
        }
        let rect = Rect::new(x, y, w, TAB_H.min(r.h));
        let active = it.tab == plan.active;
        let hov = hover.is_some_and(|(px, py)| rect.contains(px, py));
        if piece.badge_w == 0.0 && piece.extra_w == 0.0 && piece.ok_w == 0.0 {
            widgets::pill_tab(d, t, rect, &it.label, active, hov);
        } else {
            if active {
                d.fill_round(rect.x, rect.y, rect.w, rect.h, style::RADIUS_POPUP, hex(o.selected));
            } else if hov {
                d.fill_round(rect.x, rect.y, rect.w, rect.h, style::RADIUS_POPUP, hex(o.hover_raised));
            }
            let fg = if active { t.fg } else { t.muted };
            let ty = style::center_y(rect.y, rect.h, 18.0);
            let mut tx = rect.x + pad;
            d.ui_text_sized(&it.label, tx, ty, piece.label_w + 4.0, 20.0, hex(fg), style::FONT_BODY, active);
            tx += piece.label_w;
            if let Some(extra) = &it.extra
                && show_extra
            {
                tx += 6.0;
                d.ui_text_sized(extra, tx, ty, piece.extra_w, 20.0, hex(t.muted), style::FONT_SMALL, false);
                tx += piece.extra_w - 6.0;
            }
            if let Some(badge) = &it.badge
                && show_badge
            {
                tx += 6.0;
                let bw = (piece.badge_w - 6.0).max(16.0);
                let br = Rect::new(tx, rect.y + (rect.h - 16.0) / 2.0, bw, 16.0);
                d.fill_round(br.x, br.y, br.w, br.h, br.h / 2.0, hex(t.warn));
                let bty = style::center_y(br.y, br.h, 14.0);
                let btw = badge_text_width(d, badge);
                d.ui_text_sized(badge, br.x + ((br.w - btw) / 2.0).max(2.0), bty, br.w, 16.0, hex(o.canvas), style::FONT_SMALL, true);
            } else if it.ok
                && show_ok
            {
                tx += 6.0;
                widgets::icon(d, glyph::CHECK_MARK, Rect::new(tx, rect.y, 12.0, rect.h), Size::Header, hex(t.ok));
            }
        }
        hits.push((Hit::Tab(it.tab), rect));
        x += piece.w + 2.0;
    }
    hits
}

/// Fascia in cima al «Dopo»: titolo, spiegazione e «Affianca»/«Sgancia». Restituisce l'area
/// dell'editor sotto la fascia e il rettangolo del pulsante, se c'è.
pub(super) fn draw_after_head(
    d: &mut Draw,
    t: &Theme,
    r: Rect,
    can_pin: bool,
    pinned: bool,
    hover: Option<(f32, f32)>,
) -> (Rect, Option<Rect>) {
    let h = AFTER_HEAD_H.min(r.h.max(0.0));
    let editor = Rect::new(r.x, r.y + h, r.w, (r.h - h).max(0.0));
    if h <= 0.0 || r.w <= 0.0 {
        return (editor, None);
    }
    let o = tones(t);
    d.fill(r.x, r.y + h - 1.0, r.w, 1.0, hex(o.border));
    let mut label_w = (r.w - 2.0 * PAD).max(0.0);
    let mut button = None;
    if can_pin || pinned {
        let label = if pinned { tr("Sgancia") } else { tr("Affianca") };
        let bw = (d.r.ui_text_width(label) + 24.0).max(48.0).min(label_w);
        let bh = 24.0_f32.min((h - 4.0).max(0.0));
        let br = Rect::new(r.x + r.w - PAD - bw, r.y + (h - bh) / 2.0, bw, bh);
        let hov = hover.is_some_and(|(x, y)| br.contains(x, y));
        widgets::draw_button(d, t, br, label, Style::Normal, true, hov, false);
        button = Some(br);
        label_w = (br.x - r.x - PAD - 8.0).max(0.0);
    }
    let ty = style::center_y(r.y, h, 18.0);
    let title = tr("Quello che riceve l'agente");
    let title_w = d.r.ui_text_width_sized(title, style::FONT_SMALL, true);
    d.push_clip(r.x + PAD, r.y, label_w, h);
    d.ui_text_sized(title, r.x + PAD, ty, label_w + 4.0, 20.0, hex(t.fg), style::FONT_SMALL, true);
    let sub = tr("Le modifiche fatte da Spritzer si annullano una per una.");
    let sx = r.x + PAD + title_w + 10.0;
    let room = (r.x + PAD + label_w - sx).max(0.0);
    if room >= 60.0 {
        d.ui_text_sized(sub, sx, ty, room, 20.0, hex(t.muted), style::FONT_SMALL, false);
    }
    d.pop_clip();
    (editor, button)
}

/// Elenco di oggi (note e trasformazioni) della scheda «Revisione», con tutta l'altezza del
/// pannello: la barra di controllo delle caselle fatto/ignorato e i pulsanti delle note.
pub(super) fn draw_list(pv: &mut PromptView, d: &mut Draw, t: &Theme, r: Rect, hover: Option<(f32, f32)>) {
    let o = tones(t);
    d.fill(r.x, r.y, r.w, r.h, hex(o.chrome));
    d.fill(r.x, r.y, r.w, 1.0, hex(o.border));
    let toolbar_h = pv.list_toolbar_h();
    if toolbar_h > 0.0 && r.h > toolbar_h + 1.0 {
        let tr_rect = Rect::new(r.x + PAD, r.y + 3.0, (r.w - 2.0 * PAD).max(0.0), toolbar_h - 5.0);
        let remaining = pv.analysis.remaining_checks();
        let label = fill("Note da rivedere: {}", &[&remaining.to_string()]);
        let button = tr("Inserisci come checklist nel testo");
        let bw = (d.r.ui_text_width(button) + 24.0).max(48.0).min(tr_rect.w.max(0.0));
        let bh = BTN_H.min(tr_rect.h.max(0.0));
        let br = Rect::new(tr_rect.x + tr_rect.w - bw, tr_rect.y + ((tr_rect.h - bh) / 2.0).max(0.0), bw, bh);
        let enabled = remaining > 0;
        let hov = hover.is_some_and(|(x, y)| br.contains(x, y));
        widgets::draw_button(d, t, br, button, Style::Normal, enabled, hov, false);
        if enabled {
            pv.hits.push((Hit::InsertChecklist, br));
        }
        let cw = (br.x - tr_rect.x - 8.0).max(0.0);
        if cw > 10.0 {
            d.push_clip(tr_rect.x, tr_rect.y, cw, tr_rect.h);
            d.ui_text(&label, tr_rect.x, style::center_y(tr_rect.y, tr_rect.h, 18.0), cw + 4.0, 20.0, hex(t.muted));
            d.pop_clip();
        }
    }
    let body = Rect::new(r.x, r.y + toolbar_h, r.w, (r.h - toolbar_h).max(0.0));
    d.push_clip(body.x, body.y, body.w, body.h);
    let mut y = body.y + 4.0 - pv.list_scroll;
    let row_in = |ry: f32, lr: Rect| ry >= lr.y && ry + ROW_H <= lr.y + lr.h;
    for (i, note) in pv.analysis.notes.iter().enumerate() {
        if row_in(y, body) {
            let rr = Rect::new(r.x + PAD, y, (r.w - 2.0 * PAD).max(0.0), ROW_H);
            if pv.note_cursor == Some(i) {
                d.fill_round(rr.x - 4.0, y + 1.0, rr.w + 8.0, ROW_H - 2.0, 4.0, hex(t.accent).with_alpha(0.16));
            }
            let check = pv.analysis.note_check(i);
            let checked = check.is_checked();
            let text_x = if check.is_checkable() {
                let box_r = Rect::new(rr.x, y + (ROW_H - 14.0) / 2.0, 14.0, 14.0);
                let hit_r = Rect::new(rr.x - 3.0, y + 2.0, 20.0, ROW_H - 4.0);
                let hov = hover.is_some_and(|(x, y2)| hit_r.contains(x, y2));
                draw_check_box(d, t, box_r, checked, hov);
                pv.hits.push((Hit::NoteCheck(i), hit_r));
                rr.x + 22.0
            } else {
                d.ellipse(rr.x + 5.0, y + ROW_H / 2.0, 4.0, 4.0, hex(note.severity.color(t)), None);
                rr.x + 16.0
            };
            let label = if note.title.is_empty() {
                note.message.clone()
            } else if note.message.is_empty() {
                note.title.clone()
            } else {
                format!("{}: {}", note.title, note.message)
            };
            let mut right = rr.x + rr.w;
            if let Some(action) = &note.secondary_action {
                let bw = (d.r.ui_text_width(action) + 20.0).max(48.0);
                let br = Rect::new(right - bw, y + 2.0, bw, BTN_H);
                let hov = hover.is_some_and(|(x, y2)| br.contains(x, y2));
                widgets::draw_button(d, t, br, action, Style::Normal, true, hov, false);
                pv.hits.push((Hit::NoteSecondary(i), br));
                right = br.x - 6.0;
            }
            if let Some(action) = &note.action {
                let bw = (d.r.ui_text_width(action) + 20.0).max(48.0);
                let br = Rect::new(right - bw, y + 2.0, bw, BTN_H);
                let hov = hover.is_some_and(|(x, y2)| br.contains(x, y2));
                widgets::draw_button(d, t, br, action, Style::Normal, true, hov, false);
                pv.hits.push((Hit::Note(i), br));
                right = br.x - 6.0;
            }
            let text_w = (right - text_x - 6.0).max(0.0);
            let fg = if checked { t.muted } else { t.fg };
            d.push_clip(text_x, y, text_w, ROW_H);
            d.ui_text(&label, text_x, style::center_y(y, ROW_H, 18.0), text_w + 4.0, 20.0, hex(fg));
            d.pop_clip();
            pv.note_tips.push((i, Rect::new(rr.x, y, (text_x - rr.x) + text_w, ROW_H)));
        }
        y += ROW_H;
    }
    for trn in &pv.analysis.transforms {
        if row_in(y, body) {
            let rr = Rect::new(r.x + PAD, y, (r.w - 2.0 * PAD).max(0.0), ROW_H);
            let col = hex(if trn.undone { t.muted } else { t.accent });
            if trn.undone {
                d.outline(rr.x + 5.0, y + ROW_H / 2.0 - 4.0, 8.0, 8.0, col, 1.0);
            } else {
                d.ellipse(rr.x + 5.0, y + ROW_H / 2.0, 4.0, 4.0, col, None);
            }
            let mut label = trn.label.clone();
            if let Some(p) = trn.saving_pct {
                label.push_str(&format!("  ({}%)", p));
            }
            let text_w = if trn.undone {
                let s = tr("Annullata");
                let sw = d.r.ui_text_width(s);
                d.ui_text(s, rr.x + rr.w - sw - 4.0, style::center_y(y, ROW_H, 18.0), sw + 4.0, 20.0, hex(t.muted));
                (rr.w - sw - 24.0).max(0.0)
            } else if trn.id == super::FIXED_TRANSFORM {
                (rr.w - 20.0).max(0.0)
            } else {
                let action = tr("Annulla");
                let bw = (d.r.ui_text_width(action) + 20.0).max(48.0);
                let br = Rect::new(rr.x + rr.w - bw, y + 2.0, bw, BTN_H);
                let hov = hover.is_some_and(|(x, y2)| br.contains(x, y2));
                widgets::draw_button(d, t, br, action, Style::Normal, true, hov, false);
                pv.hits.push((Hit::Transform(trn.id), br));
                (br.x - rr.x - 14.0).max(0.0)
            };
            let fg = if trn.undone { t.muted } else { t.fg };
            d.push_clip(rr.x + 16.0, y, text_w, ROW_H);
            d.ui_text(&label, rr.x + 16.0, style::center_y(y, ROW_H, 18.0), text_w + 8.0, 20.0, hex(fg));
            d.pop_clip();
        }
        y += ROW_H;
    }
    d.pop_clip();
}

fn draw_check_box(d: &mut Draw, t: &Theme, r: Rect, checked: bool, hover: bool) {
    let o = tones(t);
    if checked {
        d.fill_round(r.x, r.y, r.w, r.h, 3.0, hex(t.accent));
        widgets::icon(d, glyph::CHECK_MARK, r, Size::Header, hex(o.on_accent));
    } else {
        if hover {
            d.fill_round(r.x, r.y, r.w, r.h, 3.0, hex(o.hover_chrome));
        }
        d.outline_round(r.x, r.y, r.w, r.h, 3.0, hex(if hover { t.fg } else { o.border_strong }), 1.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tabs_show_write_only_when_narrow_and_hide_after_when_pinned() {
        let narrow: Vec<Tab> = tab_items(true, false, 0, None).into_iter().map(|i| i.tab).collect();
        assert_eq!(narrow, [Tab::Scrivi, Tab::Revisione, Tab::Dopo, Tab::Libreria]);
        let wide: Vec<Tab> = tab_items(false, false, 0, None).into_iter().map(|i| i.tab).collect();
        assert_eq!(wide, [Tab::Revisione, Tab::Dopo, Tab::Libreria]);
        let pinned: Vec<Tab> = tab_items(false, true, 0, None).into_iter().map(|i| i.tab).collect();
        assert_eq!(pinned, [Tab::Revisione, Tab::Libreria]);
    }

    #[test]
    fn review_tab_shows_the_count_or_a_check_and_after_shows_the_saving() {
        let items = tab_items(false, false, 4, Some(81));
        let review = items.iter().find(|i| i.tab == Tab::Revisione).unwrap();
        assert_eq!(review.badge.as_deref(), Some("4"));
        assert!(!review.ok);
        let after = items.iter().find(|i| i.tab == Tab::Dopo).unwrap();
        assert_eq!(after.extra.as_deref(), Some("−81%"));
        let items = tab_items(false, false, 0, None);
        let review = items.iter().find(|i| i.tab == Tab::Revisione).unwrap();
        assert!(review.badge.is_none() && review.ok);
        let after = items.iter().find(|i| i.tab == Tab::Dopo).unwrap();
        assert!(after.extra.is_none());
    }
}
