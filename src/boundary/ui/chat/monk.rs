//! SmallMonk nella conversazione (#270): il monaco pixel art nella riga degli strumenti, la riga
//! dei tasti «Pulisci» e «Analizza la prosa», e l'area che scorre con riepilogo della pulizia,
//! scelte fra più candidati e note dell'analisi. Lo stato puro è in `entity::chat::monk`.

use super::super::scrollbar::{self, Bar};
use super::super::widgets;
use crate::boundary::platform::gfx::{Draw, Renderer, TextLayout, hex};
use crate::control::workspace::fit_path;
use crate::entity::chat::monk::{ChoiceAct, Monk, MonkAction, MonkChoice, MonkNote, NoteAct, NoteTone};
use crate::entity::geom::Rect;
use crate::entity::i18n::{Lang, lang, tr, tr_str};
use crate::entity::style::{self, MarkTone, glyph, tones};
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
/// Spazio fra una nota e l'altra.
const NOTE_GAP: f32 = 12.0;
/// Spazio sopra e sotto il percorso di un candidato.
const PLACE_PAD: f32 = 2.0;
/// Margine del fondo di una nota sotto il mouse.
const HOVER_PAD: f32 = 4.0;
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

/// Colore di una riga dell'area.
#[derive(Clone, Copy)]
enum Ink {
    Text,
    Soft,
    Tone(NoteTone),
}

/// Righe di testo impaginate, relative all'inizio del contenuto.
struct Line {
    at: Rect,
    ink: Ink,
    text: TextLayout,
}

/// Che cosa si preme nell'area: una nota, per posizione, o una scelta di «Pulisci».
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Press {
    Note(usize, NoteAct),
    Choice(usize, ChoiceAct),
}

/// Zona da premere: un pulsante se ha una scritta, altrimenti la nota, una sua frase o un candidato.
struct Spot {
    press: Press,
    at: Rect,
    label: Option<String>,
}

/// Da cosa dipende l'impaginazione dell'area.
#[derive(PartialEq)]
struct Shown {
    width: f32,
    lang: Lang,
    summary: Vec<String>,
    choices: Vec<MonkChoice>,
    status: Option<String>,
    notes: Vec<MonkNote>,
}

impl Shown {
    fn is(&self, m: &Monk, width: f32) -> bool {
        self.width == width
            && self.lang == lang()
            && self.summary == m.summary()
            && self.choices == m.choices()
            && self.status.as_deref() == m.status()
            && self.notes == m.notes()
    }
}

/// Contenuto dell'area che scorre: riepilogo della pulizia, scelte, stato dell'analisi e note.
#[derive(Default)]
pub(super) struct Results {
    shown: Option<Shown>,
    lines: Vec<Line>,
    /// Prima i candidati e i pulsanti, poi le frasi, poi le note intere.
    spots: Vec<Spot>,
    h: f32,
}

fn side_pad(width: f32) -> f32 {
    PAD_X.min(width * 0.1)
}

/// Larghezza di un pulsante, al massimo `max`.
fn button_w(r: &Renderer, label: &str, max: f32) -> f32 {
    (r.ui_text_width_as(label, style::FONT_BODY, false).ceil() + 2.0 * BTN_PAD).min(max)
}

/// Un testo a capo in `width`, aggiunto in fondo a `lines`; restituisce la sua zona.
fn put(r: &Renderer, lines: &mut Vec<Line>, text: &str, bold: bool, ink: Ink, y: f32, width: f32) -> Rect {
    let Some((text, h)) = r.text_layout(text, super::UI_FONT, FONT, bold, width, true, &[]) else {
        return Rect::new(0.0, y, width, 0.0);
    };
    let at = Rect::new(0.0, y, width, h.ceil().max(LINE_H));
    lines.push(Line { at, ink, text });
    at
}

/// I percorsi dei candidati su una riga larga `w`, accorciati all'inizio: il nome del file si legge
/// sempre. Dove non basta, o se due diventano uguali, restano interi e vanno a capo.
fn place_labels(r: &Renderer, places: &[String], w: f32) -> Vec<String> {
    let measure = |s: &str| r.ui_text_width_as(s, FONT, false);
    let short: Vec<String> = places
        .iter()
        .map(|p| {
            let named = p.rsplit_once('/').map_or(p.clone(), |(_, name)| format!("…/{name}"));
            if measure(&named) <= w { fit_path(p, w, measure) } else { p.clone() }
        })
        .collect();
    let twice = |s: &String| short.iter().filter(|o| *o == s).count() > 1;
    short.iter().zip(places).map(|(s, whole)| if twice(s) { whole.clone() } else { s.clone() }).collect()
}

impl Results {
    /// Impagina il contenuto di `m` in un'area larga `width`, se è cambiato; restituisce l'altezza
    /// che vorrebbe.
    pub(super) fn layout(&mut self, r: &Renderer, m: &Monk, width: f32) -> f32 {
        if self.shown.as_ref().is_some_and(|s| s.is(m, width)) {
            return self.h;
        }
        self.lines.clear();
        self.spots.clear();
        let w = (width - 2.0 * side_pad(width) - BAR_W - 8.0).max(1.0);
        let mut y = 0.0;
        for text in m.summary() {
            y += put(r, &mut self.lines, tr_str(text), false, Ink::Text, y, w).h;
        }
        for c in m.choices() {
            y += if y > 0.0 { NOTE_GAP } else { 0.0 };
            y += put(r, &mut self.lines, &c.title, true, Ink::Tone(NoteTone::Decide), y, w).h;
            for (i, label) in place_labels(r, &c.places, w).iter().enumerate() {
                let h = put(r, &mut self.lines, label, false, Ink::Text, y + PLACE_PAD, w).h + 2.0 * PLACE_PAD;
                self.spots.push(Spot { press: Press::Choice(c.id, ChoiceAct::Pick(i)), at: Rect::new(0.0, y, w, h), label: None });
                y += h;
            }
            if let Some(more) = &c.more {
                y += put(r, &mut self.lines, more, false, Ink::Soft, y, w).h;
            }
            y += BTN_GAP;
            let label = tr("Lascia com'è");
            let at = Rect::new(0.0, y, button_w(r, label, w), BTN_H);
            self.spots.push(Spot { press: Press::Choice(c.id, ChoiceAct::Leave), at, label: Some(label.to_string()) });
            y += BTN_H;
        }
        // Dopo una scelta serve lo stacco: l'ultima cosa è un pulsante.
        if let Some(status) = m.status() {
            y += if m.choices().is_empty() { 0.0 } else { NOTE_GAP };
            y += put(r, &mut self.lines, status, false, Ink::Soft, y, w).h;
        }
        let (mut quotes, mut whole) = (Vec::new(), Vec::new());
        for (i, note) in m.notes().iter().enumerate() {
            y += if y > 0.0 { NOTE_GAP } else { 0.0 };
            let top = y;
            y += put(r, &mut self.lines, &note.title, true, Ink::Tone(note.tone), y, w).h;
            for (k, quote) in note.quotes.iter().enumerate() {
                let at = put(r, &mut self.lines, &format!("«{quote}»"), false, Ink::Soft, y, w);
                y += at.h;
                quotes.push(Spot { press: Press::Note(i, NoteAct::Go(k)), at, label: None });
            }
            y += put(r, &mut self.lines, &note.message, false, Ink::Text, y, w).h + BTN_GAP;
            // Da sinistra, a capo quando non ci stanno.
            let mut x = 0.0;
            let buttons = [(NoteAct::Fix, note.fix.as_deref()), (NoteAct::Open, note.link.as_deref()), (NoteAct::Ignore, Some(tr("Ignora")))];
            for (act, label) in buttons.into_iter().filter_map(|(act, label)| Some((act, label?))) {
                let bw = button_w(r, label, w);
                if x > 0.0 && x + bw > w {
                    (x, y) = (0.0, y + BTN_H + BTN_GAP);
                }
                self.spots.push(Spot { press: Press::Note(i, act), at: Rect::new(x, y, bw, BTN_H), label: Some(label.to_string()) });
                x += bw + BTN_GAP;
            }
            y += BTN_H;
            if let Some(last) = note.quotes.len().checked_sub(1) {
                whole.push(Spot { press: Press::Note(i, NoteAct::Go(last)), at: Rect::new(0.0, top, w, y - top), label: None });
            }
        }
        self.spots.extend(quotes);
        self.spots.extend(whole);
        self.h = if y > 0.0 { y + 2.0 * BODY_PAD_Y } else { 0.0 };
        self.shown = Some(Shown {
            width,
            lang: lang(),
            summary: m.summary().to_vec(),
            choices: m.choices().to_vec(),
            status: m.status().map(str::to_string),
            notes: m.notes().to_vec(),
        });
        self.h
    }

    /// Scorrimento massimo dell'area alta `view_h`.
    pub(super) fn max_scroll(&self, view_h: f32) -> f32 {
        (self.h - view_h).max(0.0)
    }

    /// Inizio del contenuto nella finestra.
    fn origin(area: Rect, scroll: f32) -> (f32, f32) {
        (area.x + side_pad(area.w), area.y + BODY_PAD_Y - scroll)
    }

    /// Che cosa si preme nel punto, con la sua zona nella finestra.
    pub(super) fn hit(&self, area: Rect, scroll: f32, x: f32, y: f32) -> Option<(Press, Rect)> {
        if !area.contains(x, y) {
            return None;
        }
        let (ox, oy) = Self::origin(area, scroll);
        self.spots
            .iter()
            .map(|s| (s.press, Rect::new(ox + s.at.x, oy + s.at.y, s.at.w, s.at.h)))
            .find(|(_, at)| at.contains(x, y))
    }
}

/// Disegna l'area che scorre sotto il testo con riepilogo, scelte e note; `hover` è la zona sotto il mouse.
pub(super) fn draw_results(d: &mut Draw, t: &Theme, res: &Results, area: Rect, scroll: f32, hover: Option<Press>) {
    if area.h <= 0.0 {
        return;
    }
    let pad_x = side_pad(area.w);
    let inner_w = (area.w - 2.0 * pad_x).max(0.0);
    d.fill(area.x + pad_x, area.y, inner_w, 1.0, hex(tones(t).border));
    if res.h <= 0.0 || area.h <= 2.0 {
        return;
    }
    let tone = MarkTone::of(t);
    let (ox, oy) = Results::origin(area, scroll);
    let seen = |at: Rect| oy + at.y + at.h >= area.y && oy + at.y <= area.y + area.h;
    d.push_clip(area.x + pad_x - HOVER_PAD, area.y + 1.0, inner_w + HOVER_PAD, (area.h - 1.0).max(0.0));
    if let Some(s) = res.spots.iter().find(|s| s.label.is_none() && hover == Some(s.press)) {
        d.fill_round(ox + s.at.x - HOVER_PAD, oy + s.at.y, s.at.w + 2.0 * HOVER_PAD, s.at.h, style::RADIUS_CONTROL, hex(t.fg).with_alpha(0.06));
    }
    for line in res.lines.iter().filter(|l| seen(l.at)) {
        let color = match line.ink {
            Ink::Text | Ink::Tone(NoteTone::Info) => t.fg,
            Ink::Soft => style::secondary(t),
            Ink::Tone(NoteTone::Decide) => tone.decide,
            Ink::Tone(NoteTone::Advice) => tone.advice,
        };
        d.layout(&line.text, ox + line.at.x, oy + line.at.y, hex(color));
    }
    for s in res.spots.iter().filter(|s| seen(s.at)) {
        let Some(label) = &s.label else { continue };
        let at = Rect::new(ox + s.at.x, oy + s.at.y, s.at.w, s.at.h);
        widgets::draw_button(d, t, at, label, widgets::Style::Normal, true, hover == Some(s.press), false);
    }
    d.pop_clip();
    let track = Rect::new(area.x + area.w - BAR_W - 4.0, area.y + 4.0, BAR_W, (area.h - 8.0).max(0.0));
    if let Some(bar) = scrollbar::Bar::new(true, track, area.h, res.max_scroll(area.h), scroll) {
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

    fn note(fix: Option<&str>, link: Option<&str>, quotes: &[&str]) -> MonkNote {
        MonkNote {
            title: "Richieste in contrasto".into(),
            tone: NoteTone::Decide,
            quotes: quotes.iter().map(|q| q.to_string()).collect(),
            message: "Il motivo della nota.".into(),
            fix: fix.map(str::to_string),
            link: link.map(str::to_string),
        }
    }

    #[test]
    fn area_di_riepilogo_e_scorrimento() {
        let r = Renderer::new(96.0, "Consolas", 11.0).unwrap();
        let mut m = Monk::default();
        let mut res = Results::default();
        assert_eq!(res.layout(&r, &m, 600.0), 0.0);
        m.set_summary(vec!["log compattato −1.200 token".into(), "2 riferimenti".into()]);
        m.set_cost(Some("1.200 token ≈ 0,01 $".into()));
        // La stima del costo sta accanto ai tasti in cima, non nell'area che scorre.
        assert_eq!(res.layout(&r, &m, 600.0), 2.0 * LINE_H + 2.0 * BODY_PAD_Y);
        m.set_status(Some("SmallMonk sta leggendo…".into()));
        assert_eq!(res.layout(&r, &m, 600.0), 3.0 * LINE_H + 2.0 * BODY_PAD_Y);
        m.set_notes(vec![note(None, None, &["Usa i tab"])]);
        let h = res.layout(&r, &m, 600.0);
        assert!(h > 6.0 * LINE_H);
        assert_eq!((res.max_scroll(40.0), res.max_scroll(5000.0)), (h - 40.0, 0.0));
        // Più stretta il testo va a capo.
        assert!(res.layout(&r, &m, 120.0) > h);
        m.clear();
        m.set_cost(Some("1.200 token ≈ 0,01 $".into()));
        assert_eq!(res.layout(&r, &m, 600.0), 0.0, "solo la stima non allunga l'area");
    }

    #[test]
    fn ogni_nota_ha_i_suoi_pulsanti_e_le_frasi_da_premere() {
        let r = Renderer::new(96.0, "Consolas", 11.0).unwrap();
        let mut m = Monk::default();
        m.set_notes(vec![
            note(Some("Aggiungi «tranne zod»"), None, &["Non aggiungere dipendenze", "Installa zod"]),
            note(None, Some("CLAUDE.md:12"), &["Fai push"]),
        ]);
        let mut res = Results::default();
        let h = res.layout(&r, &m, 600.0);
        let acts = |note: usize| {
            let act = |s: &Spot| if let Press::Note(n, act) = s.press { (n == note && s.label.is_some()).then_some(act) } else { None };
            res.spots.iter().filter_map(act).collect::<Vec<_>>()
        };
        assert_eq!(acts(0), [NoteAct::Fix, NoteAct::Ignore], "senza file niente collegamento");
        assert_eq!(acts(1), [NoteAct::Open, NoteAct::Ignore], "senza correzione niente pulsante");
        let area = Rect::new(20.0, 300.0, 600.0, h);
        let (ox, oy) = Results::origin(area, 0.0);
        for s in &res.spots {
            let at = (ox + s.at.x + 1.0, oy + s.at.y + 1.0);
            let (press, zone) = res.hit(area, 0.0, at.0, at.1).expect("zona");
            // La nota intera porta alla frase segnata, l'ultima; il resto risponde da sé.
            assert!(press == s.press && zone.contains(at.0, at.1), "{press:?}");
        }
        // Scorrendo le zone si spostano con il testo; fuori dall'area non c'è niente.
        let b = &res.spots[0];
        let (x, y) = (ox + b.at.x + 1.0, oy + b.at.y + 1.0);
        assert_eq!(res.hit(area, 20.0, x, y - 20.0).map(|(p, _)| p), Some(Press::Note(0, NoteAct::Fix)));
        assert_eq!(res.hit(Rect::new(20.0, 300.0, 600.0, 4.0), 0.0, x, y).map(|(p, _)| p), None);
    }

    #[test]
    fn i_pulsanti_vanno_a_capo_nel_riquadro_stretto() {
        let r = Renderer::new(96.0, "Consolas", 11.0).unwrap();
        let mut m = Monk::default();
        m.set_notes(vec![note(Some("Aggiungi «tranne la libreria di validazione»"), Some("CLAUDE.md:12"), &["Fai push"])]);
        let mut res = Results::default();
        res.layout(&r, &m, 160.0);
        let w = 160.0 - 2.0 * side_pad(160.0) - BAR_W - 8.0;
        let buttons: Vec<Rect> = res.spots.iter().filter(|s| s.label.is_some()).map(|s| s.at).collect();
        assert!(buttons.iter().all(|b| b.x + b.w <= w + 0.01), "{buttons:?}");
        assert!(buttons.windows(2).all(|p| p[0].x + p[0].w <= p[1].x || p[0].y + p[0].h <= p[1].y), "{buttons:?}");
    }

    /// Una pulizia di «`keys.rs`» e «`paste_text`» con questi candidati.
    fn asking(places: &[&str]) -> Monk {
        use crate::entity::prompt::choice::{Choice, Place, Report};
        use crate::entity::prompt::clean::{Outcome, cites};
        use crate::entity::prompt::resolve::Candidate;
        let place = |p: &&str| Place { candidate: Candidate::file(*p), shown: p.to_string(), path: p.into() };
        let ask = |c| (Clone::clone(&c), Outcome::Ask(Choice::new(c, places.iter().map(place).collect(), None)));
        let mut m = Monk::default();
        let outcomes = cites("sistema keys.rs e `paste_text`", &[]).into_iter().map(ask).collect();
        m.set_cleaned(Report::new(Lang::It, Default::default(), outcomes, |s| s.to_string()), None);
        m
    }

    #[test]
    fn ogni_candidato_ha_la_sua_riga_da_premere() {
        let r = Renderer::new(96.0, "Consolas", 11.0).unwrap();
        let mut m = asking(&["src/control/app/keys.rs", "src/entity/keys.rs"]);
        m.set_notes(vec![note(None, None, &["Fai push"])]);
        let mut res = Results::default();
        let h = res.layout(&r, &m, 600.0);
        let of = |id: usize| {
            let act = |s: &Spot| if let Press::Choice(c, act) = s.press { (c == id).then_some(act) } else { None };
            res.spots.iter().filter_map(act).collect::<Vec<_>>()
        };
        for id in [0, 1] {
            assert_eq!(of(id), [ChoiceAct::Pick(0), ChoiceAct::Pick(1), ChoiceAct::Leave]);
        }
        // Tutta la riga risponde, da un bordo all'altro, e solo per il suo candidato.
        for scroll in [0.0, 30.0] {
            let area = Rect::new(20.0, 300.0, 600.0, h);
            let (ox, oy) = Results::origin(area, scroll);
            for s in &res.spots {
                for (x, y) in [(1.0, 1.0), (s.at.w - 1.0, s.at.h - 1.0)] {
                    let at = (ox + s.at.x + x, oy + s.at.y + y);
                    let want = area.contains(at.0, at.1).then_some(s.press);
                    let got = res.hit(area, scroll, at.0, at.1).map(|(p, _)| p);
                    assert!(got == want || matches!(s.press, Press::Note(..)), "{got:?} {want:?}");
                }
            }
        }
        // Il titolo non è di nessuno.
        assert_eq!(res.hit(Rect::new(0.0, 0.0, 600.0, h), 0.0, 30.0, BODY_PAD_Y + 4.0), None);
        // Scelto il primo nome, l'area si rifà e resta il secondo.
        m.edit_report(|r| r.leave(0));
        assert!(res.layout(&r, &m, 600.0) < h);
        assert!(res.spots.iter().all(|s| !matches!(s.press, Press::Choice(0, _))));
    }

    #[test]
    fn i_percorsi_lunghi_si_accorciano_senza_perdere_il_nome() {
        let r = Renderer::new(96.0, "Consolas", 11.0).unwrap();
        let places = ["src/una/cartella/molto/profonda/keys.rs", "src/un'altra/cartella/molto/annidata/keys.rs:120"].map(String::from);
        let labels = place_labels(&r, &places, 160.0);
        assert!(labels[0].starts_with('…') && labels[0].ends_with("/keys.rs"), "{labels:?}");
        assert!(labels[1].starts_with('…') && labels[1].ends_with("/keys.rs:120"), "{labels:?}");
        assert_eq!(place_labels(&r, &places, 2000.0), places);
        // Dove il nome non ci sta, e per due percorsi che diventerebbero uguali, si va a capo.
        assert_eq!(place_labels(&r, &places, 30.0), places);
        let twins = ["primo/progetto/in/una/cartella/keys.rs", "secondo/progetto/in/una/cartella/keys.rs"].map(String::from);
        assert_eq!(place_labels(&r, &twins, 170.0), twins);
        // Riquadro stretto: niente esce dalla larghezza e le righe non si sovrappongono.
        let m = asking(&["primo/progetto/in/una/cartella/keys.rs", "secondo/progetto/in/una/cartella/keys.rs"]);
        let mut res = Results::default();
        for width in [40.0, 90.0, 160.0, 300.0] {
            res.layout(&r, &m, width);
            let spots: Vec<Rect> = res.spots.iter().map(|s| s.at).collect();
            assert!(spots.iter().all(|s| s.x + s.w <= width && s.h >= LINE_H), "{width}: {spots:?}");
            assert!(spots.windows(2).all(|p| p[0].y + p[0].h <= p[1].y + 0.01), "{width}: {spots:?}");
        }
    }
}
