//! Filo a margine fra le richieste in contrasto (#240): un filo nel margine sinistro del «Prima»,
//! a sinistra dei simboli, con un aggancio verso la prima riga di schermo di ogni frase; a nota
//! aperta, il riquadro che cita la frase fuori vista.
//!
//! Gruppi, corsie e tratti li decide [`contrast_threads`]; qui diventano rettangoli.

use super::contrast::one_line;
use super::marks::{note_marks, note_ranges};
use super::{Hit, PromptView, byte_line_col};
use crate::boundary::platform::gfx::{Draw, hex};
use crate::boundary::ui::explorer::editor::{BAR, Editor};
use crate::entity::i18n::{fill, tr};
use crate::entity::layout::Rect;
use crate::entity::prompt::contrast_threads::{self as model, Contrast, Phrase};
use crate::entity::style::{self, MarkKind, MarkTone, glyph, tones};
use crate::entity::theme::Theme;
use std::ops::Range;

/// Corsie dal bordo sinistro dell'area di testo.
const LANE_X: [f32; model::LANES] = [5.0, 11.0];
/// Fine degli agganci: il posto che i fili chiedono al margine.
const ROOM: f32 = 16.0;
const WIDTH: f32 = 1.5;
/// Spessore della coppia accesa e dello stacco del colore dello sfondo sotto.
const LIT_WIDTH: f32 = 3.0;
const GAP_WIDTH: f32 = 5.0;
/// Opacità degli altri fili quando una coppia è accesa.
const DIM: f32 = 0.45;
/// Lato dei puntini di un consiglio e passo fra uno e l'altro.
const DOT: f32 = 2.0;
const PERIOD: f32 = 4.0;

const BOX_H: f32 = 24.0;
const BOX_PAD: f32 = 4.0;
const ICON_W: f32 = 22.0;

/// Come si disegna un pezzo di filo.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Ink {
    /// Colore del contrasto: pieno se da decidere, a puntini se consiglio.
    Mark { decide: bool, alpha: f32 },
    /// Stacco del colore dello sfondo sotto la coppia accesa.
    Gap,
}

/// Aggancio (orizzontale) o tratto (verticale) del filo.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Piece {
    rect: Rect,
    vertical: bool,
    ink: Ink,
}

/// Note aperte: quella della scheda «Revisione» e quelle della scheda sulla parola.
pub(super) fn open_notes(view: &PromptView) -> Vec<usize> {
    let mut open: Vec<usize> = view.review_open_index().into_iter().collect();
    for &i in view.card.open_indices() {
        if !open.contains(&i) {
            open.push(i);
        }
    }
    open
}

/// Contrasti col segno (non ignorati né applicati): nota e «da decidere».
fn shown(view: &PromptView) -> impl Iterator<Item = (usize, bool)> {
    note_marks(view).into_iter().filter_map(|(i, kind)| match kind {
        MarkKind::Contrast { decide } => Some((i, decide)),
        _ => None,
    })
}

/// Posto che il margine deve lasciare ai fili: zero senza contrasti da mostrare.
pub(super) fn room(view: &PromptView) -> f32 {
    if shown(view).next().is_some() { ROOM } else { 0.0 }
}

/// Prima e ultima riga di schermo di `range`; `None` se sta fuori dal testo.
fn rows_of(editor: &Editor, text: &str, starts: &[usize], range: &Range<usize>) -> Option<(usize, usize)> {
    if range.start >= range.end || range.end > text.len() || !text.is_char_boundary(range.start) || !text.is_char_boundary(range.end) {
        return None;
    }
    let row_at = |at: usize, past: bool| {
        let (line, col) = byte_line_col(starts, text, at);
        let segments = editor.screen_segments(line);
        segments.iter().find(|(_, s)| s.end > col || (past && s.end == col)).or(segments.last()).map(|(row, _)| *row)
    };
    let first = row_at(range.start, false)?;
    Some((first, row_at(range.end, true)?.max(first)))
}

/// Pezzi dei fili, in ordine di disegno: a riposo, poi stacco e coppie accese.
fn pieces(view: &PromptView, editor: &Editor, text: &str, starts: &[usize]) -> Vec<Piece> {
    let contrasts: Vec<Contrast> = shown(view)
        .filter_map(|(note, decide)| {
            let mut ranges = note_ranges(&view.analysis, note);
            let phrase = |range: Range<usize>| Some(Phrase { row: rows_of(editor, text, starts, &range)?.0, range });
            let phrases = [phrase(ranges.next()?)?, phrase(ranges.next()?)?];
            Some(Contrast { note, phrases, decide })
        })
        .collect();
    if contrasts.is_empty() {
        return Vec::new();
    }
    let layout = model::layout(&contrasts, view.review.hover_note(), &open_notes(view));
    let g = editor.geo;
    let y = |row: usize| g.text.y + row as f32 * g.line_h - editor.scroll_y + g.line_h / 2.0;
    let hook = |lane: usize, row: usize, width: f32, ink: Ink| {
        let x = g.text.x + LANE_X[lane];
        let rect = Rect::new(x - width / 2.0, y(row) - width / 2.0, g.text.x + ROOM - x + width / 2.0, width);
        Piece { rect, vertical: false, ink }
    };
    let span = |lane: usize, from: usize, to: usize, width: f32, ink: Ink| {
        let x = g.text.x + LANE_X[lane];
        let rect = Rect::new(x - width / 2.0, y(from) - width / 2.0, width, y(to) - y(from) + width);
        Piece { rect, vertical: true, ink }
    };

    let alpha = if layout.lit.is_empty() { 1.0 } else { DIM };
    let mut out = Vec::new();
    for t in &layout.threads {
        out.extend(t.spans.iter().map(|s| span(t.lane, s.from, s.to, WIDTH, Ink::Mark { decide: s.decide, alpha })));
        out.extend(t.hooks.iter().map(|h| hook(t.lane, h.row, WIDTH, Ink::Mark { decide: h.decide, alpha })));
    }
    for lit in &layout.lit {
        for (width, ink) in [(GAP_WIDTH, Ink::Gap), (LIT_WIDTH, Ink::Mark { decide: lit.decide, alpha: 1.0 })] {
            let [a, b] = lit.rows;
            if a != b {
                out.push(span(lit.lane, a, b, width, ink));
                out.push(hook(lit.lane, b, width, ink));
            }
            out.push(hook(lit.lane, a, width, ink));
        }
    }
    out
}

/// Riquadro della frase fuori vista.
#[derive(Clone, Debug, PartialEq)]
struct OffBox {
    note: usize,
    /// È la frase dell'altro capo, non quella della nota.
    other: bool,
    decide: bool,
    above: bool,
    rect: Rect,
    /// Numero di riga e frase su una riga, non ancora tagliati alla larghezza.
    label: String,
}

/// A nota aperta, se una sola delle due frasi è fuori vista: in cima se è più in alto, in fondo se
/// è più in basso.
fn off_box(view: &PromptView, editor: &Editor, text: &str, starts: &[usize]) -> Option<OffBox> {
    let g = editor.geo;
    let marks: Vec<(usize, bool)> = shown(view).collect();
    let (note, decide) = open_notes(view).into_iter().find_map(|i| marks.iter().find(|(k, _)| *k == i).copied())?;
    let top = g.text.y - editor.scroll_y;
    // Per ogni frase fuori vista: se è sopra, e quale.
    let mut hidden = note_ranges(&view.analysis, note).enumerate().filter_map(|(n, range)| {
        let (first, last) = rows_of(editor, text, starts, &range)?;
        let above = top + (last + 1) as f32 * g.line_h <= g.text.y;
        let below = top + first as f32 * g.line_h >= g.text.y + g.text.h;
        (above || below).then_some((n > 0, above, range))
    });
    let (other, above, range) = hidden.next()?;
    if hidden.next().is_some() {
        return None;
    }
    let y = if above { g.text.y + BOX_PAD } else { g.text.y + g.text.h - BOX_H - BOX_PAD };
    let w = g.text.w - g.gutter - BAR - 2.0 * BOX_PAD;
    if w <= ICON_W || g.text.h < BOX_H + 2.0 * BOX_PAD {
        return None;
    }
    let line = (byte_line_col(starts, text, range.start).0 + 1).to_string();
    let quote = one_line(text.get(range)?);
    Some(OffBox {
        note,
        other,
        decide,
        above,
        rect: Rect::new(g.text.x + g.gutter + BOX_PAD, y, w, BOX_H),
        label: fill(tr("riga {} · {}"), &[&line, &quote]),
    })
}

/// `label` su una riga larga `width`, con i puntini se non ci sta.
fn ellipsize(label: &str, width: f32, measure: &dyn Fn(&str) -> f32) -> String {
    if measure(label) <= width {
        return label.to_string();
    }
    let mut cut = label.to_string();
    while !cut.is_empty() && measure(&format!("{cut}…")) > width {
        cut.pop();
    }
    format!("{}…", cut.trim_end())
}

fn draw_piece(d: &mut Draw, piece: Piece, area: Rect, color: impl Fn(bool) -> u32, bg: u32) {
    let r = piece.rect;
    let (top, bottom) = (area.y, area.y + area.h);
    if r.y > bottom || r.y + r.h < top {
        return;
    }
    let (c, dotted) = match piece.ink {
        Ink::Gap => (hex(bg), false),
        Ink::Mark { decide, alpha } => (hex(color(decide)).with_alpha(alpha), !decide),
    };
    if !dotted {
        let y = r.y.max(top);
        d.fill(r.x, y, r.w, (r.y + r.h).min(bottom) - y, c);
        return;
    }
    let len = if piece.vertical { r.h } else { r.w };
    // I puntini partono dall'inizio del pezzo, così non scivolano con lo scorrimento.
    let skip = if piece.vertical { ((top - r.y) / PERIOD).floor().max(0.0) } else { 0.0 };
    let mut at = skip * PERIOD;
    while at < len && (!piece.vertical || r.y + at <= bottom) {
        let seg = DOT.min(len - at);
        if piece.vertical {
            d.fill(r.x, r.y + at, r.w, seg, c);
        } else {
            d.fill(r.x + at, r.y, seg, r.h, c);
        }
        at += PERIOD;
    }
}

/// Fili nel margine e riquadro della frase fuori vista.
pub(super) fn draw(view: &mut PromptView, d: &mut Draw, t: &Theme, editor: &Editor, text: &str, starts: &[usize]) {
    let g = editor.geo;
    let area = g.text;
    let tone = MarkTone::of(t);
    let color = |decide: bool| tone.color(MarkKind::Contrast { decide }).unwrap_or(t.ui.warn);
    let list = pieces(view, editor, text, starts);
    if !list.is_empty() {
        d.push_clip(area.x, area.y, g.gutter.min(area.w), area.h);
        for piece in list {
            draw_piece(d, piece, area, color, t.ui.bg);
        }
        d.pop_clip();
    }
    let Some(b) = off_box(view, editor, text, starts) else { return };
    let (r, c) = (b.rect, color(b.decide));
    d.fill_round(r.x, r.y, r.w, r.h, style::RADIUS_CONTROL, hex(tones(t).chrome));
    d.outline_round(r.x, r.y, r.w, r.h, style::RADIUS_CONTROL, hex(c), 1.0);
    let icon = if b.above { glyph::CHEVRON_UP } else { glyph::CHEVRON_DOWN };
    d.glyph(icon, r.x + 2.0, r.y, ICON_W - 4.0, r.h, 10.0, hex(c));
    let w = r.w - ICON_W - BOX_PAD;
    let label = ellipsize(&b.label, w, &|s| d.r.ui_text_width_sized(s, style::FONT_SMALL, false));
    d.ui_text_sized(&label, r.x + ICON_W, r.y, w, r.h, hex(t.ui.fg), style::FONT_SMALL, false);
    // Il riquadro copre il testo: le parole sotto non rispondono più al mouse.
    let covered = |w: &Rect| w.x < r.x + r.w && r.x < w.x + w.w && w.y < r.y + r.h && r.y < w.y + w.h;
    view.note_words.retain(|(_, w)| !covered(w));
    view.other_words.retain(|(_, w)| !covered(w));
    view.hits.push((Hit::ContrastPhrase(b.note, b.other), r));
}

#[cfg(test)]
mod tests {
    use super::super::{ContrastRef, NoteCheck, NoteSeverity, PromptAnalysis, PromptClick, PromptNote, line_starts};
    use super::*;
    use crate::entity::prompt::review::Family;
    use crate::entity::text::syntax::Lang;

    const LH: f32 = 20.0;
    const CW: f32 = 10.0;

    /// Editor del «Prima» con le misure del disegno: `cols` colonne, alto `height`.
    fn editor(view: &PromptView, text: &str, cols: usize, height: f32) -> Editor {
        let mut e = Editor::scratch(text, Lang::Plain, false);
        e.enable_wrap();
        e.set_prompt_decor(Vec::new(), false, Vec::new(), Vec::new());
        e.set_thread_room(room(view));
        let gutter = e.gutter_width(CW);
        e.geo.text = Rect::new(100.0, 50.0, gutter + BAR + cols as f32 * CW, height);
        e.geo.gutter = gutter;
        e.geo.line_h = LH;
        e.geo.cw = CW;
        e.clamp_scroll();
        e
    }

    fn at(text: &str, part: &str) -> Range<usize> {
        let start = text.find(part).expect("frase nel testo");
        start..start + part.len()
    }

    /// Una nota di contrasto per coppia (prima frase, seconda frase, da decidere).
    fn view(text: &str, pairs: &[(&str, &str, bool)]) -> PromptView {
        let mut v = PromptView::new();
        v.sync_text(text);
        let mut analysis = PromptAnalysis::default();
        for (k, &(first, second, decide)) in pairs.iter().enumerate() {
            let message = format!("motivo {k}");
            analysis.notes.push(PromptNote {
                range: at(text, second),
                title: "nota".into(),
                message: message.clone(),
                severity: if decide { NoteSeverity::Warning } else { NoteSeverity::Suggestion },
                family: Family::ContrastoRichieste,
                action: None,
                secondary_action: None,
                choices: Vec::new(),
                files: Vec::new(),
            });
            analysis.contrasts.push(ContrastRef { range: at(text, second), message, other: at(text, first) });
        }
        v.analysis = analysis;
        v
    }

    const TEXT: &str = "alfa\nbeta\ngamma\ndelta\nepsilon\nzeta\neta\ntheta\niota\nkappa\nlambda";

    fn list(v: &PromptView, e: &Editor) -> Vec<Piece> {
        pieces(v, e, TEXT, &line_starts(TEXT))
    }

    /// Righe di schermo (dal testo, a riposo) degli agganci.
    fn hook_rows(pieces: &[Piece], e: &Editor) -> Vec<usize> {
        pieces
            .iter()
            .filter(|p| !p.vertical)
            .map(|p| ((p.rect.y + p.rect.h / 2.0 - LH / 2.0 - e.geo.text.y + e.scroll_y) / LH).round() as usize)
            .collect()
    }

    #[test]
    fn hooks_follow_wrap_and_scroll() {
        // La prima riga va a capo in tre righe di 4 colonne: «beta» è sulla quarta.
        let text = "abcdefghij\nbeta";
        let v = view(text, &[("efgh", "beta", true)]);
        let mut e = editor(&v, text, 4, 200.0);
        let starts = line_starts(text);
        let got = pieces(&v, &e, text, &starts);
        assert_eq!(hook_rows(&got, &e), [1, 3]);
        let hook = got.iter().find(|p| !p.vertical).unwrap().rect;
        assert_eq!(hook.y + hook.h / 2.0, 50.0 + LH + LH / 2.0);
        // Dalla corsia più a sinistra fino a prima del simbolo.
        assert_eq!((hook.x + WIDTH / 2.0, hook.x + hook.w), (105.0, 116.0));
        e.scroll_y = 30.0;
        let moved = pieces(&v, &e, text, &starts);
        assert_eq!(moved.iter().find(|p| !p.vertical).unwrap().rect.y, hook.y - 30.0);
        // Un tratto unisce i due agganci, anche quando escono dalla vista.
        let span = moved.iter().find(|p| p.vertical).unwrap().rect;
        assert_eq!((span.y + WIDTH / 2.0, span.h - WIDTH), (50.0 + LH + LH / 2.0 - 30.0, 2.0 * LH));
    }

    #[test]
    fn margin_moves_only_when_the_threads_have_no_room_beside_the_symbol() {
        let v = view(TEXT, &[("alfa", "beta", true)]);
        let mut e = editor(&v, TEXT, 20, 400.0);
        // Celle da 10: il margine è 60 e il simbolo parte a 20, oltre i fili.
        assert_eq!((e.gutter_width(10.0), e.mark_x(10.0)), (60.0, 20.0));
        // Zoom piccolo: il margine è 45, il simbolo starebbe a 12,5.
        assert_eq!((e.gutter_width(5.0), e.mark_x(5.0)), (48.5, 16.0));
        // Con i numeri di riga il simbolo sta al bordo: si sposta tutto.
        e.set_prompt_decor(Vec::new(), true, Vec::new(), Vec::new());
        assert_eq!((e.gutter_width(10.0), e.mark_x(10.0)), (75.0, 16.0));
        // Senza contrasti il margine torna quello di sempre.
        e.set_thread_room(0.0);
        assert_eq!((e.gutter_width(10.0), e.mark_x(10.0)), (60.0, 1.0));
        let mut ignored = view(TEXT, &[("alfa", "beta", true)]);
        ignored.analysis.checks = vec![NoteCheck::Checked];
        assert_eq!((room(&v), room(&ignored), room(&PromptView::new())), (ROOM, 0.0, 0.0));
        // Negli altri editor l'extra è zero.
        let normal = Editor::scratch(TEXT, Lang::Plain, false);
        assert_eq!((normal.gutter_width(5.0), normal.mark_x(5.0)), (45.0, 1.0));
    }

    #[test]
    fn ignored_contrasts_have_no_thread() {
        let mut v = view(TEXT, &[("alfa", "beta", true)]);
        v.analysis.checks = vec![NoteCheck::Checked];
        let e = editor(&v, TEXT, 20, 400.0);
        assert!(list(&v, &e).is_empty());
        // Analisi vecchia su un testo più corto: niente filo.
        v.analysis.checks.clear();
        assert!(pieces(&v, &e, "a", &line_starts("a")).is_empty());
    }

    #[test]
    fn a_lit_pair_is_thick_over_a_gap_and_dims_the_others() {
        let mut v = view(TEXT, &[("alfa", "gamma", true), ("beta", "delta", false)]);
        let e = editor(&v, TEXT, 20, 400.0);
        let rest = list(&v, &e);
        assert!(rest.iter().all(|p| matches!(p.ink, Ink::Mark { alpha: 1.0, .. })));
        v.review.set_hover_note(Some(1));
        let lit = list(&v, &e);
        assert_eq!(lit.len(), rest.len() + 6, "stacco e coppia: un tratto e due agganci ciascuno");
        assert!(lit[..rest.len()].iter().all(|p| matches!(p.ink, Ink::Mark { alpha: DIM, .. })));
        assert!(lit[rest.len()..rest.len() + 3].iter().all(|p| p.ink == Ink::Gap));
        assert!(lit[rest.len() + 3..].iter().all(|p| p.ink == Ink::Mark { decide: false, alpha: 1.0 }));
        assert_eq!(lit.last().unwrap().rect.h, LIT_WIDTH);
    }

    #[test]
    fn the_box_quotes_the_only_phrase_out_of_view() {
        let mut v = view(TEXT, &[("alfa", "lambda", true)]);
        let mut e = editor(&v, TEXT, 20, 100.0);
        let starts = line_starts(TEXT);
        // Nota chiusa: niente riquadro, nemmeno con il mouse.
        v.review.set_hover_note(Some(0));
        assert_eq!(off_box(&v, &e, TEXT, &starts), None);
        v.set_review_open(Some(0));
        // In cima al testo la seconda frase è più in basso.
        let b = off_box(&v, &e, TEXT, &starts).expect("riquadro in fondo");
        assert_eq!((b.note, b.other, b.above, b.label.as_str()), (0, false, false, "riga 11 · lambda"));
        assert_eq!(b.rect.y, 50.0 + 100.0 - BOX_H - BOX_PAD);
        assert!(b.rect.x >= 100.0 + e.geo.gutter);
        // In fondo è fuori la prima, in alto.
        e.scroll_y = 160.0;
        let b = off_box(&v, &e, TEXT, &starts).expect("riquadro in cima");
        assert_eq!((b.other, b.above, b.rect.y, b.label.as_str()), (true, true, 54.0, "riga 1 · alfa"));
        // Tutte e due fuori, o tutte e due in vista: niente.
        e.scroll_y = 60.0;
        assert_eq!(off_box(&v, &e, TEXT, &starts), None);
        let tall = editor(&v, TEXT, 20, 400.0);
        assert_eq!(off_box(&v, &tall, TEXT, &starts), None);
    }

    #[test]
    fn the_box_takes_the_click_and_brings_the_phrase_into_view() {
        let v = &mut view(TEXT, &[("alfa", "lambda", true)]);
        v.review_visible = true;
        v.hits.push((Hit::ContrastPhrase(0, false), Rect::new(0.0, 0.0, 50.0, BOX_H)));
        assert!(matches!(v.click(10.0, 10.0), PromptClick::Handled(_)));
        assert_eq!(v.take_text_jump_range(), Some(at(TEXT, "lambda")));
    }

    #[test]
    fn the_label_is_cut_with_dots() {
        let measure = |s: &str| s.chars().count() as f32 * 10.0;
        assert_eq!(ellipsize("riga 1 · alfa", 200.0, &measure), "riga 1 · alfa");
        assert_eq!(ellipsize("riga 1 · alfa", 80.0, &measure), "riga 1…");
    }
}
