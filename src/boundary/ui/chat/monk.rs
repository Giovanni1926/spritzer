//! SmallMonk nella conversazione (#270): il monaco pixel art nella riga degli strumenti, la riga
//! dei tasti «Pulisci» e «Analizza la prosa», e l'area che scorre con riepilogo della pulizia,
//! note dell'analisi e stima del costo. Lo stato puro è in `entity::chat::monk`.

use super::super::scrollbar::{self, Bar};
use crate::boundary::platform::gfx::{Draw, Renderer, hex};
use crate::entity::chat::monk::{Monk, MonkAction};
use crate::entity::geom::Rect;
use crate::entity::i18n::tr;
use crate::entity::style::{self, glyph, tones};
use crate::entity::theme::{Theme, mix};

/// Altezza della riga dei tasti in cima al riquadro.
pub const HEADER_H: f32 = 34.0;
/// Altezza minima dell'area sotto il testo quando il riquadro è vuoto.
pub const RESULTS_MIN_H: f32 = 52.0;
const PAD_X: f32 = 16.0;
const BTN_H: f32 = 24.0;
const BTN_PAD: f32 = 10.0;
const BTN_GAP: f32 = 6.0;
const FONT: f32 = 12.0;
const LINE_H: f32 = 18.0;
const BODY_PAD_Y: f32 = 8.0;
const BAR_W: f32 = 8.0;
/// Lato del disegno in DIP a scala 100%.
const ART: f32 = 16.0;
/// Pixel art 16×16 del monaco (`docs/studi/smallmonk/icona/smallmonk.svg`); 0 è trasparente.
const ICON: [[u32; 16]; 16] = [
    [0, 0, 0, 0, 0, 0, 0, 0x9A765A, 0x9A765A, 0, 0, 0, 0, 0, 0, 0],
    [0, 0, 0, 0, 0, 0, 0x9A765A, 0x56392A, 0x56392A, 0x9A765A, 0, 0, 0, 0, 0, 0],
    [0, 0, 0, 0, 0, 0x9A765A, 0x56392A, 0x56392A, 0x56392A, 0x56392A, 0x9A765A, 0, 0, 0, 0, 0],
    [0, 0, 0, 0, 0x9A765A, 0x56392A, 0x56392A, 0x56392A, 0x56392A, 0x56392A, 0x56392A, 0x9A765A, 0, 0, 0, 0],
    [0, 0, 0, 0x9A765A, 0x56392A, 0x56392A, 0x56392A, 0x56392A, 0x56392A, 0x56392A, 0x56392A, 0x56392A, 0x9A765A, 0, 0, 0],
    [0, 0, 0x9A765A, 0x56392A, 0x56392A, 0x56392A, 0x56392A, 0x56392A, 0x56392A, 0x56392A, 0x56392A, 0x56392A, 0x56392A, 0x9A765A, 0, 0],
    [0, 0, 0x9A765A, 0x56392A, 0x24170F, 0x24170F, 0x24170F, 0x24170F, 0x24170F, 0x24170F, 0x24170F, 0x24170F, 0x56392A, 0x9A765A, 0, 0],
    [0, 0, 0x9A765A, 0x24170F, 0x24170F, 0x24170F, 0x24170F, 0x24170F, 0x24170F, 0x24170F, 0x24170F, 0x24170F, 0x24170F, 0x9A765A, 0, 0],
    [0, 0, 0x9A765A, 0x56392A, 0x24170F, 0xF2C4A0, 0xF2C4A0, 0xF2C4A0, 0xF2C4A0, 0xF2C4A0, 0xF2C4A0, 0x24170F, 0x56392A, 0x9A765A, 0, 0],
    [0, 0, 0, 0x9A765A, 0x56392A, 0x24170F, 0xF2C4A0, 0xF2C4A0, 0xF2C4A0, 0xF2C4A0, 0x24170F, 0x56392A, 0x9A765A, 0, 0, 0],
    [0, 0, 0, 0, 0x9A765A, 0x56392A, 0x56392A, 0x24170F, 0x24170F, 0x56392A, 0x56392A, 0x9A765A, 0, 0, 0, 0],
    [0, 0, 0x9A765A, 0x56392A, 0x56392A, 0x56392A, 0x56392A, 0xF0B429, 0xF0B429, 0x56392A, 0x56392A, 0x56392A, 0x56392A, 0x9A765A, 0, 0],
    [0, 0x9A765A, 0x56392A, 0x56392A, 0x56392A, 0x56392A, 0x56392A, 0xE0261C, 0xE0261C, 0x56392A, 0x56392A, 0x56392A, 0x56392A, 0x56392A, 0x9A765A, 0],
    [0, 0x9A765A, 0x56392A, 0x56392A, 0x56392A, 0x56392A, 0x56392A, 0x56392A, 0xE0261C, 0xE0261C, 0x56392A, 0x56392A, 0x56392A, 0x56392A, 0x9A765A, 0],
    [0, 0x9A765A, 0x56392A, 0x56392A, 0x56392A, 0x56392A, 0x56392A, 0x56392A, 0x56392A, 0xE0261C, 0x56392A, 0x56392A, 0x56392A, 0x56392A, 0x9A765A, 0],
    [0, 0x9A765A, 0x56392A, 0x56392A, 0x56392A, 0x56392A, 0x56392A, 0x56392A, 0xE0261C, 0x56392A, 0x56392A, 0x56392A, 0x56392A, 0x56392A, 0x9A765A, 0],
];

/// Etichetta di un tasto del riquadro.
pub fn action_label(action: MonkAction) -> &'static str {
    match action {
        MonkAction::Clean => tr("Pulisci"),
        MonkAction::Analyze => tr("Analizza la prosa"),
    }
}

/// Disegna il monaco 16×16 nella zona `r`; spento mentre si modifica un messaggio in coda.
pub(super) fn draw_icon(d: &mut Draw, t: &Theme, r: Rect, enabled: bool, open: bool, hover: bool) {
    if r.w <= 0.0 || r.h <= 0.0 {
        return;
    }
    let o = tones(t);
    if open && enabled {
        d.fill_round(r.x, r.y, r.w, r.h, r.h / 2.0, hex(o.selected));
    }
    if let Some(bg) = glyph::button_fill(&o, t.fg, glyph::Zone::Raised, enabled && hover, enabled && hover && d.primary_down()) {
        d.fill_round(r.x, r.y, r.w, r.h, r.h / 2.0, hex(bg));
    }
    let scale = (d.r.dpi / 96.0).max(0.5);
    let cell_px = (ART * scale / 16.0).round().max(1.0);
    let cell = cell_px / scale;
    let art = cell * 16.0;
    let snap = |v: f32| (v * scale).round() / scale;
    let (ox, oy) = (snap(r.x + (r.w - art) / 2.0), snap(r.y + (r.h - art) / 2.0));
    for (y, row) in ICON.iter().enumerate() {
        let mut x = 0usize;
        while x < 16 {
            let c = row[x];
            if c == 0 {
                x += 1;
                continue;
            }
            let mut n = 1;
            while x + n < 16 && row[x + n] == c {
                n += 1;
            }
            let color = if enabled { c } else { mix(c, o.raised, 0.65) };
            d.fill(ox + x as f32 * cell, oy + y as f32 * cell, n as f32 * cell, cell, hex(color));
            x += n;
        }
    }
}

/// Zone dei tasti «Pulisci» e «Analizza la prosa» nella riga `header`, nello stesso ordine di
/// [`MonkAction::ALL`]; vuote se la riga non c'è.
pub(super) fn button_rects(r: &Renderer, header: Rect) -> [Rect; 2] {
    let pad_x = PAD_X.min(header.w * 0.1);
    let avail = (header.w - 2.0 * pad_x).max(0.0);
    if header.h <= 0.0 || avail <= 0.0 {
        return [Rect::default(); 2];
    }
    let h = BTN_H.min(header.h);
    let y = header.y + (header.h - h) / 2.0;
    let natural: Vec<f32> = MonkAction::ALL
        .into_iter()
        .map(|a| r.ui_text_width_as(action_label(a), FONT, false).ceil() + 2.0 * BTN_PAD)
        .collect();
    let gap = BTN_GAP;
    let total = natural[0] + natural[1];
    let k = if total > (avail - gap).max(0.0) && total > 0.0 { ((avail - gap).max(0.0)) / total } else { 1.0 };
    let x = header.x + pad_x;
    let w0 = (natural[0] * k).max(0.0);
    let w1 = (natural[1] * k).max(0.0);
    let first = Rect::new(x, y, w0, h);
    let second_x = x + w0 + gap;
    let second = Rect::new(second_x, y, w1.min((x + avail - second_x).max(0.0)), h);
    [first, second]
}

/// Disegna la riga dei tasti in cima al riquadro e, accanto ai tasti, la stima del costo (#278).
pub(super) fn draw_header(d: &mut Draw, t: &Theme, header: Rect, rects: [Rect; 2], hover: Option<MonkAction>, cost: Option<&str>) {
    if header.h <= 0.0 {
        return;
    }
    let o = tones(t);
    for (i, action) in MonkAction::ALL.into_iter().enumerate() {
        let r = rects[i];
        if r.w <= 0.0 || r.h <= 0.0 {
            continue;
        }
        let over = hover == Some(action);
        d.fill_round(r.x, r.y, r.w, r.h, r.h / 2.0, hex(if over { o.hover_pane } else { o.pane }));
        d.outline_round(r.x, r.y, r.w, r.h, r.h / 2.0, hex(if over { o.border_strong } else { o.border }), 1.0);
        let label = action_label(action);
        let text_w = d.r.ui_text_width_as(label, FONT, false);
        let x = r.x + ((r.w - text_w) / 2.0).max(4.0);
        let color = if over { t.fg } else { crate::entity::style::secondary(t) };
        d.push_clip(r.x + 4.0, r.y, (r.w - 8.0).max(0.0), r.h);
        d.ui_text_sized(label, x, r.y, text_w.max(1.0), r.h, hex(color), FONT, false);
        d.pop_clip();
    }
    if let Some(cost) = cost.filter(|c| !c.is_empty()) {
        let pad_x = PAD_X.min(header.w * 0.1);
        let start = rects
            .iter()
            .rfind(|r| r.w > 0.0)
            .map_or(header.x + pad_x, |r| r.x + r.w + BTN_GAP * 2.0);
        let right = header.x + header.w - pad_x;
        let avail = (right - start).max(0.0);
        if avail > 4.0 {
            let w = d.r.ui_text_width_as(cost, FONT, false).max(1.0);
            d.push_clip(start, header.y, avail, header.h);
            d.ui_text_sized(cost, start, header.y, w, header.h, hex(style::secondary(t)), FONT, false);
            d.pop_clip();
        }
    }
}

/// Altezza che il contenuto dell'area vorrebbe (righe del riepilogo e delle note).
pub(super) fn wanted_height(m: &Monk) -> f32 {
    let lines = m.summary().len() + m.notes().len();
    if lines == 0 { 0.0 } else { lines as f32 * LINE_H + 2.0 * BODY_PAD_Y }
}

/// Scorrimento massimo dell'area alta `view_h`.
pub(super) fn max_scroll(m: &Monk, view_h: f32) -> f32 {
    (wanted_height(m) - view_h).max(0.0)
}

/// Disegna l'area che scorre sotto il testo con riepilogo, note e stima del costo.
pub(super) fn draw_results(d: &mut Draw, t: &Theme, m: &Monk, area: Rect) {
    if area.h <= 0.0 {
        return;
    }
    let o = tones(t);
    let pad_x = PAD_X.min(area.w * 0.1);
    let sep_x = area.x + pad_x;
    let sep_w = (area.w - 2.0 * pad_x).max(0.0);
    d.fill(sep_x, area.y, sep_w, 1.0, hex(o.border));
    if m.is_empty() || area.h <= 2.0 {
        return;
    }
    let clip_x = area.x + pad_x;
    let bar_room = BAR_W + 8.0;
    let clip_w = (area.w - 2.0 * pad_x - bar_room).max(0.0);
    d.push_clip(clip_x, area.y + 1.0, (area.w - 2.0 * pad_x).max(0.0), (area.h - 1.0).max(0.0));
    let mut y = area.y + BODY_PAD_Y - m.scroll();
    let mut line = |text: &str, color: u32, y: f32| {
        if y + LINE_H >= area.y && y <= area.y + area.h {
            d.ui_text_sized(text, clip_x, y, clip_w, LINE_H, hex(color), FONT, false);
        }
    };
    for text in m.summary() {
        line(text, t.fg, y);
        y += LINE_H;
    }
    for text in m.notes() {
        line(text, t.fg, y);
        y += LINE_H;
    }
    drop(line);
    d.pop_clip();
    let max = max_scroll(m, area.h);
    if let Some(bar) = scrollbar::Bar::new(true, Rect::new(area.x + area.w - BAR_W - 4.0, area.y + 4.0, BAR_W, (area.h - 8.0).max(0.0)), area.h, max, m.scroll()) {
        Bar::draw(&bar, d, t, None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icona_16x16_nel_riquadro_del_pulsante() {
        assert_eq!(ICON.len(), 16);
        assert!(ICON.iter().all(|r| r.len() == 16));
        assert_eq!(ICON[0][7], 0x9A765A);
        assert_eq!(ICON[8][5], 0xF2C4A0, "la faccia del monaco");
        assert!(ICON.iter().flatten().any(|&c| c == 0xE0261C), "la veste rossa");
        assert_eq!(ICON.len() * 16, 256);
    }

    #[test]
    fn tasti_nella_riga_in_cima() {
        let r = Renderer::new(96.0, "Consolas", 11.0).unwrap();
        let header = Rect::new(100.0, 50.0, 700.0, HEADER_H);
        let [clean, analyze] = button_rects(&r, header);
        assert!(clean.w > 0.0 && analyze.w > 0.0);
        assert!(clean.x >= header.x && analyze.x + analyze.w <= header.x + header.w + 0.01);
        assert!(clean.x + clean.w <= analyze.x);
        assert_eq!(action_label(MonkAction::Clean), tr("Pulisci"));
        assert_eq!(action_label(MonkAction::Analyze), tr("Analizza la prosa"));
        // Pane stretto: le pillole restano dentro e non si sovrappongono.
        for w in [300.0, 120.0, 40.0, 0.0] {
            let h = Rect::new(0.0, 0.0, w, HEADER_H);
            let [a, b] = button_rects(&r, h);
            assert!(a.x + a.w <= h.x + h.w + 0.01, "{w}");
            assert!(a.x + a.w <= b.x + 0.01 || a.w == 0.0, "{w}");
        }
        assert_eq!(button_rects(&r, Rect::default()), [Rect::default(); 2]);
    }

    #[test]
    fn area_di_riepilogo_e_scorrimento() {
        let mut m = Monk::default();
        assert_eq!(wanted_height(&m), 0.0);
        m.set_summary(vec!["log compattato −1.200 token".into(), "2 riferimenti".into()]);
        m.set_notes(vec!["richiesta in contrasto".into()]);
        m.set_cost(Some("1.200 token ≈ 0,01 $".into()));
        // La stima del costo sta accanto ai tasti in cima, non nell'area che scorre.
        let h = wanted_height(&m);
        assert_eq!(h, 3.0 * LINE_H + 2.0 * BODY_PAD_Y);
        assert_eq!(max_scroll(&m, 40.0), h - 40.0);
        assert_eq!(max_scroll(&m, 500.0), 0.0);
        m.set_summary(Vec::new());
        m.set_notes(Vec::new());
        assert_eq!(wanted_height(&m), 0.0, "solo la stima non allunga l'area");
    }
}
