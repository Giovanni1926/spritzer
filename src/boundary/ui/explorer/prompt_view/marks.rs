//! Segni delle note nel «Prima» del Prompt Cleaner (#205): forma e colore per gruppo, contorno
//! della nota aperta, simboli nel margine sinistro e blocchi incollati. Le note ignorate o
//! applicate perdono il segno (#208).
//!
//! I colori vengono da [`crate::entity::style::MarkTone`], già corretti per il contrasto.
//! Il disegno ha due passate: i fondi ([`underlays`]) li disegna l'editor sotto il testo, i segni
//! (righe, puntini, onde, contorni) li disegna [`draw_marks`] sopra.

use super::{PromptAnalysis, PromptView, byte_line_col, line_starts};
use crate::boundary::platform::gfx::{Draw, hex};
use crate::boundary::ui::explorer::editor::{Editor, FillStyle, MarginMark, Underlay};
use crate::control::app::copy_provenance::Origin;
use crate::entity::layout::Rect;
use crate::entity::prompt::snippets;
use crate::entity::prompt::review::Severity;
use crate::entity::style::glyph;
use crate::entity::style::{MarkKind, MarkTone};
use crate::entity::text::buffer::vcol;
use crate::entity::theme::Theme;
use std::ops::Range;

/// Porzione di una riga di schermo coperta da una nota: rettangolo assoluto.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct MarkSpan {
    /// Riga di testo (0-based).
    pub line: usize,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

/// Righe di testo e didascalie dei blocchi incollati per l'editor.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct PastedDecor {
    pub lines: Vec<usize>,
    pub captions: Vec<(usize, String)>,
}

/// Intervallo limitato al testo e ai confini di carattere; `None` se vuoto.
fn clamped(text: &str, range: &Range<usize>) -> Option<(usize, usize)> {
    let mut rs = range.start.min(text.len());
    let mut re = range.end.min(text.len());
    while rs < text.len() && !text.is_char_boundary(rs) {
        rs += 1;
    }
    while re > rs && !text.is_char_boundary(re) {
        re -= 1;
    }
    (re > rs).then_some((rs, re))
}

/// Pezzi di riga di schermo coperti dall'intervallo `range` nel testo dell'editor.
pub(super) fn range_spans(editor: &Editor, text: &str, starts: &[usize], range: &Range<usize>) -> Vec<MarkSpan> {
    let g = editor.geo;
    let Some((rs, re)) = clamped(text, range) else { return Vec::new() };
    if g.line_h <= 0.0 || g.cw <= 0.0 || g.text.w <= 0.0 || g.text.h <= 0.0 || editor.buf.lines.is_empty() {
        return Vec::new();
    }
    let area = g.text;
    let (l0, c0) = byte_line_col(starts, text, rs);
    let (l1, c1) = byte_line_col(starts, text, re);
    let mut out = Vec::new();
    for line in l0..=l1.min(editor.buf.lines.len().saturating_sub(1)) {
        let line_text = editor.buf.lines.get(line).map(String::as_str).unwrap_or("");
        let s = if line == l0 { c0.min(line_text.len()) } else { 0 };
        let e = if line == l1 { c1.min(line_text.len()) } else { line_text.len() };
        if e <= s {
            continue;
        }
        for (row, seg) in editor.screen_segments(line) {
            let a = s.max(seg.start);
            let b = e.min(seg.end);
            if b <= a {
                continue;
            }
            let v0 = vcol(line_text, seg.start);
            let x = area.x + g.gutter - editor.scroll_x + vcol(line_text, a).saturating_sub(v0) as f32 * g.cw;
            let w = ((vcol(line_text, b) as f32 - vcol(line_text, a) as f32) * g.cw).max(2.0);
            let y = area.y + row as f32 * g.line_h - editor.scroll_y;
            if y + g.line_h < area.y || y > area.y + area.h {
                continue;
            }
            out.push(MarkSpan { line, x, y, w, h: g.line_h });
        }
    }
    out
}

/// Intervalli di una nota nel «Prima»: il suo e, per le note su due frasi, quello dell'altra.
pub(super) fn note_ranges(analysis: &PromptAnalysis, i: usize) -> impl Iterator<Item = Range<usize>> + use<> {
    [analysis.notes.get(i).map(|n| n.range.clone()), analysis.other_range(i)].into_iter().flatten()
}

/// Intervalli col segno `kind`: tutte e due le frasi di un contrasto, altrimenti solo quello della
/// nota (la prima frase di una ripetizione si contorna soltanto, con il mouse o a nota aperta).
fn marked_ranges(analysis: &PromptAnalysis, i: usize, kind: MarkKind) -> impl Iterator<Item = Range<usize>> + use<> {
    let count = if matches!(kind, MarkKind::Contrast { .. }) { 2 } else { 1 };
    note_ranges(analysis, i).take(count)
}

/// Note con un segno (indice e tipo), nell'ordine dell'analisi: ignorate e informazioni restano
/// fuori.
pub(super) fn note_marks(view: &PromptView) -> Vec<(usize, MarkKind)> {
    view.analysis
        .notes
        .iter()
        .enumerate()
        .filter_map(|(i, n)| {
            let ignored = view.analysis.note_check(i).is_done();
            let sev = match n.severity {
                super::NoteSeverity::Info => Severity::Info,
                super::NoteSeverity::Suggestion => Severity::Suggestion,
                super::NoteSeverity::Warning => Severity::Warning,
            };
            let kind = MarkKind::for_note(n.family, sev, ignored);
            (kind != MarkKind::None).then_some((i, kind))
        })
        .collect()
}

/// Colore e simbolo del segno nel margine: traccia solo «Da decidere» (avviso, o errore per il
/// rischio) e «Consigli» (lampadina); il rischio batte l'avviso, che batte il consiglio.
fn margin_glyph(kind: MarkKind) -> Option<(char, u8)> {
    match kind {
        MarkKind::Decide { risk: true } => Some((glyph::WARNING, 3)),
        MarkKind::Decide { risk: false } | MarkKind::Contrast { decide: true } => Some((glyph::WARNING, 2)),
        MarkKind::Advice | MarkKind::Contrast { decide: false } => Some((glyph::LIGHTBULB, 1)),
        _ => None,
    }
}

/// Un solo simbolo per riga di testo, quello della nota più importante fra «Da decidere» e
/// «Consigli».
pub(super) fn margin_marks(view: &PromptView, t: &Theme, text: &str) -> Vec<MarginMark> {
    let starts = line_starts(text);
    let lines = text.split('\n').count().max(1);
    let tone = MarkTone::of(t);
    let mut best: Vec<Option<(u8, MarginMark)>> = vec![None; lines];
    for (i, kind) in note_marks(view) {
        let Some((code, priority)) = margin_glyph(kind) else { continue };
        let color = tone.color(kind).unwrap_or(t.ui.warn);
        for range in marked_ranges(&view.analysis, i, kind) {
            let Some((rs, re)) = clamped(text, &range) else { continue };
            let (l0, _) = byte_line_col(&starts, text, rs);
            let (l1, _) = byte_line_col(&starts, text, re);
            for line in l0..=l1.min(lines.saturating_sub(1)) {
                let slot = &mut best[line];
                if slot.is_none_or(|(p, _)| priority > p) {
                    *slot = Some((priority, MarginMark { line, glyph: code, color }));
                }
            }
        }
    }
    best.into_iter().flatten().map(|(_, m)| m).collect()
}

/// Vero se il margine del «Prima» mostra i numeri di riga: solo con un file collegato.
pub(super) fn line_numbers(view: &PromptView) -> bool {
    view.file.is_some()
}

/// Didascalia della provenienza di un blocco incollato.
pub(super) fn caption(origin: &Origin) -> String {
    match origin {
        Origin::Terminal { pane, command, exit_code } => {
            let mut s = format!("Incollato da “{pane}”");
            if let Some(command) = command.as_deref().filter(|c| !c.is_empty()) {
                s.push_str(" · ");
                s.push_str(command);
            }
            if let Some(code) = exit_code {
                s.push_str(&format!(" · uscita {code}"));
            }
            s
        }
        Origin::Editor { path, start_line, end_line } => {
            format!("Codice da {path}:{start_line}-{end_line}")
        }
        Origin::SqlGrid { connection, query } => {
            let query = query.split_whitespace().collect::<Vec<_>>().join(" ");
            if query.is_empty() {
                format!("Righe da “{connection}”")
            } else {
                format!("Righe da “{connection}” · {query}")
            }
        }
        Origin::HttpResponse { request, status } => match status {
            Some(code) => format!("Risposta di {request} · stato {code}"),
            None => format!("Risposta di {request}"),
        },
        Origin::BrowserError { page } => format!("Errore da {page}"),
    }
}

/// Righe dei blocchi incollati e didascalia con la provenienza quando la copia è nota.
pub(super) fn pasted_decor(text: &str, pasted: &[Range<usize>], copies: &[(String, Origin)]) -> PastedDecor {
    let starts = line_starts(text);
    let lines = text.split('\n').count().max(1);
    let mut out = PastedDecor::default();
    for range in pasted {
        let Some((rs, re)) = clamped(text, range) else { continue };
        let (l0, _) = byte_line_col(&starts, text, rs);
        let (l1, _) = byte_line_col(&starts, text, re.saturating_sub(1).max(rs));
        for line in l0..=l1.min(lines.saturating_sub(1)) {
            if out.lines.last() != Some(&line) && !out.lines.contains(&line) {
                out.lines.push(line);
            }
        }
        let slice = text.get(rs..re).unwrap_or("");
        let trimmed = slice.trim_matches(['\n', '\r']);
        if let Some((_, origin)) = copies.iter().rev().find(|(copy, _)| copy.trim_matches(['\n', '\r']) == trimmed) {
            if !out.captions.iter().any(|(line, _)| *line == l0) {
                out.captions.push((l0, caption(origin)));
            }
        }
    }
    out.lines.sort_unstable();
    out.lines.dedup();
    out.captions.sort_by_key(|(line, _)| *line);
    out
}

/// Prepara le decorazioni del «Prima» per l'editor: margine, numeri di riga e incollati.
pub(super) fn decor_for_editor(view: &PromptView, t: &Theme, text: &str) -> (Vec<MarginMark>, bool, PastedDecor) {
    (
        margin_marks(view, t, text),
        line_numbers(view),
        pasted_decor(text, &view.pasted, &view.copies),
    )
}

fn draw_dotted(d: &mut Draw, x: f32, y: f32, w: f32, thick: f32, dot: f32, gap: f32, color: u32) {
    let period = dot + gap;
    let mut at = 0.0;
    while at < w {
        let seg = dot.min(w - at).max(1.0);
        d.fill(x + at, y, seg, thick, hex(color));
        at += period;
    }
}

fn draw_wavy(d: &mut Draw, x: f32, y: f32, w: f32, color: u32) {
    const STEP: f32 = 3.0;
    const AMP: f32 = 1.2;
    let n = ((w / STEP).ceil() as usize).max(2);
    let pts: Vec<(f32, f32)> = (0..=n)
        .map(|k| {
            let px = x + (k as f32 * STEP).min(w);
            let py = if k % 2 == 0 { y - AMP } else { y + AMP };
            (px, py)
        })
        .collect();
    d.polyline(&pts, hex(color), Some(1.0));
}

/// Intervalli illuminati dal collegamento parola ↔ nota (mouse su una nota del pannello, o sulla
/// parola di una nota): la parola, oppure tutte e due le frasi.
pub(super) fn hover_ranges(view: &PromptView) -> Vec<Range<usize>> {
    let Some(i) = view.review.hover_note() else { return Vec::new() };
    note_ranges(&view.analysis, i).filter(|r| r.start < r.end).collect()
}

/// Fondo di un segno: «Da decidere», contrasti e variabile; gli altri gruppi non ne hanno.
fn mark_fill(kind: MarkKind, tone: MarkTone) -> Option<FillStyle> {
    let color = tone.fill(kind)?;
    let (pad_x, inset_y) = if kind == MarkKind::Variable { (1.0, 2.0) } else { (0.0, 1.0) };
    Some(FillStyle { color, alpha: 1.0, pad_x, inset_y })
}

/// Aggiunge un fondo per ogni riga di testo toccata da `range`.
fn push_underlays(out: &mut Vec<Underlay>, text: &str, starts: &[usize], range: &Range<usize>, fill: FillStyle) {
    let Some((rs, re)) = clamped(text, range) else { return };
    let (l0, c0) = byte_line_col(starts, text, rs);
    let (l1, c1) = byte_line_col(starts, text, re);
    for (line, line_text) in text.split('\n').enumerate().take(l1 + 1).skip(l0) {
        let start = if line == l0 { c0.min(line_text.len()) } else { 0 };
        let end = if line == l1 { c1.min(line_text.len()) } else { line_text.len() };
        if end > start {
            out.push(Underlay { line, start, end, fill });
        }
    }
}

/// Fondi delle note: i contrasti (`sentences`) oppure tutte le altre.
fn note_underlays(out: &mut Vec<Underlay>, view: &PromptView, tone: MarkTone, text: &str, starts: &[usize], sentences: bool) {
    for (i, kind) in note_marks(view) {
        if matches!(kind, MarkKind::Contrast { .. }) == sentences
            && let Some(fill) = mark_fill(kind, tone)
        {
            for range in marked_ranges(&view.analysis, i, kind) {
                push_underlays(out, text, starts, &range, fill);
            }
        }
    }
}

/// Fondi da disegnare sotto il testo del «Prima»: segnaposto da compilare (fuori dal materiale
/// incollato), parola illuminata dal collegamento con una nota e note con un fondo.
pub(super) fn underlays(view: &PromptView, t: &Theme, text: &str) -> Vec<Underlay> {
    let starts = line_starts(text);
    let tone = MarkTone::of(t);
    let mut out = Vec::new();
    // Le frasi in contrasto per prime: i fondi delle parole che contengono restano sopra.
    note_underlays(&mut out, view, tone, text, &starts, true);
    if text.contains("{{")
        && let Some(fill) = mark_fill(MarkKind::Variable, tone)
    {
        for range in snippets::unfilled(text) {
            if !view.pasted.iter().any(|p| p.start < range.end && range.start < p.end) {
                push_underlays(&mut out, text, &starts, &range, fill);
            }
        }
    }
    for range in hover_ranges(view) {
        let fill = FillStyle { color: t.accent, alpha: 0.14, pad_x: 1.5, inset_y: 1.0 };
        push_underlays(&mut out, text, &starts, &range, fill);
    }
    note_underlays(&mut out, view, tone, text, &starts, false);
    out
}

/// Pezzi di `text` con il fondo delle note di `analysis`, per i test di chi le scrive.
#[cfg(test)]
pub fn filled_texts(analysis: &PromptAnalysis, text: &str) -> Vec<String> {
    let mut v = PromptView::new();
    v.sync_text(text);
    v.analysis = analysis.clone();
    let lines: Vec<&str> = text.split('\n').collect();
    underlays(&v, &crate::entity::theme::THEMES[0], text).iter().map(|u| lines[u.line][u.start..u.end].to_string()).collect()
}

/// Segni sopra il testo delle note e delle menzioni nel «Prima», con il contorno della nota aperta.
pub(super) fn draw_marks(view: &mut PromptView, d: &mut Draw, t: &Theme, editor: &Editor) {
    if view.analysis.notes.is_empty() && view.analysis.mentions.is_empty() {
        return;
    }
    let g = editor.geo;
    if g.line_h <= 0.0 || g.cw <= 0.0 || editor.buf.lines.is_empty() {
        return;
    }
    let text = editor.buf.text();
    let starts = line_starts(&text);
    let area = g.text;
    if area.w <= 0.0 || area.h <= 0.0 {
        return;
    }
    let tone = MarkTone::of(t);
    let mut open: Vec<usize> = view.card.open_indices().to_vec();
    if let Some(i) = view.review_open_index()
        && !open.contains(&i)
    {
        open.push(i);
    }
    d.push_clip(area.x + g.gutter, area.y, (area.w - g.gutter).max(0.0), area.h);
    for range in hover_ranges(view) {
        for s in range_spans(editor, &text, &starts, &range) {
            d.outline_round(s.x - 1.5, s.y + 1.0, s.w + 3.0, (s.h - 2.0).max(4.0), 3.0, hex(t.accent), 1.0);
        }
    }

    // Prima le frasi intere: le righe e le onde delle parole che contengono restano sopra.
    let mut items = draw_items(view);
    items.sort_by_key(|item| (!item.sentence, item.kind.is_none()));
    for item in items {
        let color = item.kind.and_then(|k| tone.color(k));
        let is_open = open.contains(&item.note);
        for s in range_spans(editor, &text, &starts, &item.range) {
            let uy = (s.y + s.h - 3.0).max(area.y).min((area.y + area.h - 2.0).max(area.y));
            if let (Some(kind), Some(c)) = (item.kind, color) {
                match kind {
                    MarkKind::Decide { .. } | MarkKind::Contrast { decide: true } => {
                        d.fill(s.x, s.y + s.h - 2.0, s.w, 2.0, hex(c));
                    }
                    MarkKind::Advice | MarkKind::Contrast { decide: false } => {
                        draw_dotted(d, s.x, uy - 1.0, s.w, 2.0, 2.0, 2.0, c);
                    }
                    MarkKind::Spelling => draw_wavy(d, s.x, uy + 0.5, s.w, c),
                    MarkKind::Mention => draw_dotted(d, s.x, uy - 1.0, s.w, 1.0, 1.0, 2.0, c),
                    // La variabile ha solo il fondo.
                    MarkKind::Variable | MarkKind::Outline | MarkKind::None => {}
                }
            }
            // Le note senza segno (informazioni, ignorate, consigli di stile) hanno il contorno
            // come ogni nota aperta.
            if is_open {
                let c = tone.outline;
                d.outline_round(s.x - 1.5, s.y + 1.0, s.w + 3.0, (s.h - 2.0).max(4.0), 3.0, hex(c), 1.5);
            }
        }
    }
    register_words(view, editor, &text, &starts);
    d.pop_clip();
}

/// Registra le zone del mouse di note e menzioni: le parole prima delle frasi che le contengono.
fn register_words(view: &mut PromptView, editor: &Editor, text: &str, starts: &[usize]) {
    let g = editor.geo;
    let area = g.text;
    let mut items = draw_items(view);
    items.sort_by_key(|item| (item.sentence, item.kind.is_none()));
    for item in items {
        // Le frasi di una nota ignorata non rubano il click al testo.
        if item.sentence && view.analysis.note_check(item.note).is_done() {
            continue;
        }
        for s in range_spans(editor, text, starts, &item.range) {
            // Solo la parte a vista risponde al mouse.
            let (x0, x1) = (s.x.max(area.x + g.gutter), (s.x + s.w).min(area.x + area.w));
            let (y0, y1) = (s.y.max(area.y), (s.y + s.h).min(area.y + area.h));
            if x1 > x0 && y1 > y0 {
                let rect = Rect::new(x0, y0, x1 - x0, y1 - y0);
                view.note_words.push((item.note, rect));
                if item.other {
                    view.other_words.push((item.note, rect));
                }
            }
        }
    }
}

/// Un intervallo del «Prima» che riguarda una nota o una menzione.
#[derive(Clone, Debug, PartialEq)]
struct DrawItem {
    note: usize,
    /// Segno da disegnare; `None` se l'intervallo ha solo contorno e click.
    kind: Option<MarkKind>,
    range: Range<usize>,
    /// Nota su due frasi.
    sentence: bool,
    /// È la frase dell'altro capo, non quella della nota.
    other: bool,
}

/// Menzioni (indici dopo le note) e intervalli di tutte le note.
fn draw_items(view: &PromptView) -> Vec<DrawItem> {
    let analysis = &view.analysis;
    let count = analysis.notes.len();
    let mut items: Vec<DrawItem> = analysis
        .mentions
        .iter()
        .enumerate()
        .map(|(k, m)| DrawItem {
            note: count + k,
            kind: Some(MarkKind::Mention),
            range: m.range.clone(),
            sentence: false,
            other: false,
        })
        .collect();
    let marks = note_marks(view);
    for i in 0..count {
        let kind = marks.iter().find(|(k, _)| *k == i).map(|(_, kind)| *kind);
        let sentence = analysis.other_range(i).is_some();
        for (n, range) in note_ranges(analysis, i).enumerate() {
            let kind = kind.filter(|k| n == 0 || matches!(k, MarkKind::Contrast { .. }));
            items.push(DrawItem { note: i, kind, range, sentence, other: n > 0 });
        }
    }
    items
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::boundary::ui::explorer::prompt_view::{ContrastRef, NoteCheck, NoteSeverity, PromptAnalysis, PromptNote};
    use crate::entity::prompt::review::Family;
    use crate::entity::style::glyph;
    use crate::entity::text::syntax::Lang as SyntaxLang;
    use crate::entity::theme::THEMES;

    fn note(family: Family, severity: NoteSeverity, range: Range<usize>) -> PromptNote {
        PromptNote {
            range,
            title: "nota".into(),
            message: "motivo".into(),
            severity,
            family,
            action: None,
            secondary_action: None,
            choices: Vec::new(),
            files: Vec::new(),
        }
    }

    fn wrapped_editor(text: &str, cols: usize) -> Editor {
        let mut e = Editor::scratch(text, SyntaxLang::Plain, false);
        e.enable_wrap();
        // `clamp_scroll` ricalcola la larghezza utile col margine vero (3 cifre e 30 DIP = 60),
        // non con il `gutter` di comodo lasciato qui per le posizioni attese dal test.
        e.geo.text = Rect::new(0.0, 0.0, 60.0 + 10.0 + cols as f32 * 10.0, 400.0);
        e.geo.gutter = 20.0;
        e.geo.line_h = 20.0;
        e.geo.cw = 10.0;
        e.clamp_scroll();
        e
    }

    #[test]
    fn note_mark_spans_follow_a_wrapped_note() {
        let text = "abcdefghij";
        let e = wrapped_editor(text, 4);
        let starts = line_starts(text);
        let spans = range_spans(&e, text, &starts, &(0..10));
        // Tre righe di schermo, ognuna riparte dal margine con la sua larghezza.
        assert_eq!(spans.len(), 3);
        assert_eq!(spans.iter().map(|s| s.w as u32).collect::<Vec<_>>(), vec![40, 40, 20]);
        assert_eq!(spans.iter().map(|s| s.y as u32).collect::<Vec<_>>(), vec![0, 20, 40]);
        assert!(spans.iter().all(|s| s.x == 20.0 && s.h == 20.0));
        // Un tratto solo sulla seconda riga di schermo.
        let part = range_spans(&e, text, &starts, &(5..7));
        assert_eq!(part.len(), 1);
        assert_eq!((part[0].x, part[0].y, part[0].w), (30.0, 20.0, 20.0));
    }

    #[test]
    fn overlapping_notes_keep_their_own_marks_and_ignored_ones_have_none() {
        let mut v = PromptView::new();
        v.analysis = PromptAnalysis {
            notes: vec![
                note(Family::Contraddizioni, NoteSeverity::Suggestion, 0..6),
                note(Family::FileRiferimento, NoteSeverity::Warning, 3..8),
                note(Family::Enfasi, NoteSeverity::Suggestion, 4..8),
                note(Family::OperazioneRischiosa, NoteSeverity::Warning, 0..4),
                note(Family::ConnessioneUsata, NoteSeverity::Info, 0..4),
            ],
            checks: vec![NoteCheck::None, NoteCheck::None, NoteCheck::Checked, NoteCheck::None, NoteCheck::None],
            ..Default::default()
        };
        assert_eq!(
            note_marks(&v),
            vec![
                (0, MarkKind::Advice),
                (1, MarkKind::Decide { risk: false }),
                (3, MarkKind::Decide { risk: true }),
            ]
        );
    }

    #[test]
    fn style_families_have_no_mark_while_other_advice_keeps_it() {
        let style = [
            Family::VerbiVaghi,
            Family::RequisitiAttenuati,
            Family::Enfasi,
            Family::Negazioni,
            Family::FormuleAVuoto,
            Family::RichiesteSparse,
        ];
        let mut notes: Vec<PromptNote> = style
            .iter()
            .enumerate()
            .map(|(i, &f)| note(f, NoteSeverity::Suggestion, i * 10..i * 10 + 4))
            .collect();
        notes.push(note(Family::Contraddizioni, NoteSeverity::Suggestion, 70..74));
        notes.push(note(Family::Link, NoteSeverity::Warning, 80..84));
        notes.push(note(Family::OperazioneRischiosa, NoteSeverity::Suggestion, 90..94));
        notes.push(note(Family::ParolaSconosciuta, NoteSeverity::Suggestion, 100..104));
        let mut v = PromptView::new();
        v.analysis = PromptAnalysis { notes, ..Default::default() };
        let marks = note_marks(&v);
        assert!(marks.iter().all(|(i, _)| *i >= style.len()), "le famiglie di stile non hanno segno: {marks:?}");
        assert_eq!(marks, vec![(6, MarkKind::Advice), (7, MarkKind::Advice), (8, MarkKind::Advice), (9, MarkKind::Spelling)]);
    }

    #[test]
    fn margin_has_one_symbol_per_line_the_most_important() {
        let text = "uno\ndue\ntre\nquattro";
        let mut v = PromptView::new();
        v.analysis = PromptAnalysis {
            notes: vec![
                note(Family::VerbiVaghi, NoteSeverity::Suggestion, 0..3),
                note(Family::FileRiferimento, NoteSeverity::Warning, 0..3),
                note(Family::ParolaSconosciuta, NoteSeverity::Suggestion, 4..7),
                note(Family::ConnessioneUsata, NoteSeverity::Info, 4..7),
                note(Family::OperazioneRischiosa, NoteSeverity::Warning, 8..11),
                note(Family::Enfasi, NoteSeverity::Suggestion, 12..19),
            ],
            checks: vec![
                NoteCheck::None,
                NoteCheck::None,
                NoteCheck::None,
                NoteCheck::None,
                NoteCheck::None,
                NoteCheck::Checked,
            ],
            ..Default::default()
        };
        let t = &THEMES[0];
        let tone = MarkTone::of(t);
        let marks = margin_marks(&v, t, text);
        // Riga 0: avviso batte il consiglio. Riga 1: ortografia/informazione senza simbolo.
        // Riga 2: rischio. Riga 3: nota ignorata, nessun simbolo.
        assert_eq!(marks.len(), 2);
        assert_eq!(marks[0], MarginMark { line: 0, glyph: glyph::WARNING, color: tone.decide });
        assert_eq!(marks[1], MarginMark { line: 2, glyph: glyph::WARNING, color: tone.risk });
        // Una riga con soli consigli mostra la lampadina blu.
        let adv = PromptAnalysis {
            notes: vec![note(Family::Contraddizioni, NoteSeverity::Suggestion, 4..7)],
            ..Default::default()
        };
        v.analysis = adv;
        assert_eq!(margin_marks(&v, t, text), vec![MarginMark { line: 1, glyph: glyph::LIGHTBULB, color: tone.advice }]);
        // Un consiglio di stile non lascia simboli nel margine.
        v.analysis = PromptAnalysis {
            notes: vec![
                note(Family::VerbiVaghi, NoteSeverity::Suggestion, 4..7),
                note(Family::Enfasi, NoteSeverity::Suggestion, 12..19),
                note(Family::FormuleAVuoto, NoteSeverity::Suggestion, 8..11),
            ],
            ..Default::default()
        };
        assert!(margin_marks(&v, t, text).is_empty());
    }

    #[test]
    fn only_decide_and_variable_have_a_fill_under_the_text() {
        for t in THEMES.iter() {
            let tone = MarkTone::of(t);
            for kind in [MarkKind::Decide { risk: false }, MarkKind::Decide { risk: true }, MarkKind::Variable] {
                let fill = mark_fill(kind, tone).expect("fondo");
                assert_eq!((Some(fill.color), fill.alpha), (tone.fill(kind), 1.0));
            }
            for kind in [MarkKind::Advice, MarkKind::Spelling, MarkKind::Mention, MarkKind::Outline, MarkKind::None] {
                assert_eq!(mark_fill(kind, tone), None);
            }
        }
    }

    #[test]
    fn underlays_hold_decide_words_and_unfilled_placeholders_per_line() {
        let text = "uno due\ntre {{nome}}\n{{x}}";
        let mut v = PromptView::new();
        v.analysis = PromptAnalysis {
            notes: vec![
                note(Family::VerbiVaghi, NoteSeverity::Suggestion, 0..3),
                // A cavallo di due righe: un fondo per riga.
                note(Family::FileRiferimento, NoteSeverity::Warning, 4..11),
            ],
            ..Default::default()
        };
        // Il segnaposto dentro il materiale incollato non si evidenzia.
        let last = text.find("{{x}}").unwrap();
        v.pasted = vec![last..text.len()];
        let t = &THEMES[0];
        let tone = MarkTone::of(t);
        let got: Vec<_> = underlays(&v, t, text).iter().map(|u| (u.line, u.start, u.end, u.fill.color)).collect();
        assert_eq!(
            got,
            vec![(1, 4, 12, tone.variable_fill), (0, 4, 7, tone.decide_fill), (1, 0, 3, tone.decide_fill)]
        );
        assert!(underlays(&PromptView::new(), t, "senza note").is_empty());
    }

    #[test]
    fn line_numbers_only_with_a_linked_file() {
        let mut v = PromptView::new();
        assert!(!line_numbers(&v));
        v.set_file(Some(super::super::FileTag { name: "a.prompt.md".into(), dirty: false, conflict: false, instructions: false }));
        assert!(line_numbers(&v));
        // Gli editor normali tengono i numeri di riga accesi di default.
        let normal = Editor::scratch("ciao", SyntaxLang::Plain, false);
        assert!(normal.shows_line_numbers());
        let mut prompt = Editor::scratch("ciao", SyntaxLang::Plain, false);
        prompt.set_prompt_decor(Vec::new(), false, Vec::new(), Vec::new());
        assert!(!prompt.shows_line_numbers());
        prompt.set_prompt_decor(Vec::new(), true, Vec::new(), Vec::new());
        assert!(prompt.shows_line_numbers());
    }

    #[test]
    fn pasted_blocks_have_lines_and_provenance_caption() {
        let text = "scrivi\nlog di test\nfine\ncodice";
        let log = 7..18; // "log di test"
        let code = 24..30; // "codice"
        let origin = Origin::Terminal {
            pane: "pwsh".into(),
            command: Some("cargo test".into()),
            exit_code: Some(101),
        };
        let copies = vec![("log di test".to_string(), origin), ("codice".to_string(), Origin::Editor {
            path: "src/a.rs".into(),
            start_line: 3,
            end_line: 4,
        })];
        let decor = pasted_decor(text, &[log.clone(), code.clone()], &copies);
        assert_eq!(decor.lines, vec![1, 3]);
        assert_eq!(decor.captions.len(), 2);
        assert_eq!(decor.captions[0].0, 1);
        assert!(decor.captions[0].1.contains("pwsh") && decor.captions[0].1.contains("cargo test"));
        assert!(decor.captions[0].1.contains("uscita 101"), "{}", decor.captions[0].1);
        assert_eq!(decor.captions[1], (3, "Codice da src/a.rs:3-4".to_string()));
        // Senza una copia nota resta il fondo e la riga verticale, senza didascalia.
        let bare = pasted_decor(text, &[log.clone()], &[]);
        assert_eq!(bare.lines, vec![1]);
        assert!(bare.captions.is_empty());
        // Un blocco su più righe copre tutte le righe e ha la didascalia sulla prima.
        let multi = pasted_decor(text, &[0..text.find("fine").unwrap()], &[]);
        assert_eq!(multi.lines, vec![0, 1]);
    }

    #[test]
    fn caption_describes_every_origin() {
        assert_eq!(
            caption(&Origin::Terminal { pane: "pwsh".into(), command: None, exit_code: None }),
            "Incollato da “pwsh”"
        );
        assert!(caption(&Origin::SqlGrid { connection: "db".into(), query: "select 1".into() }).contains("db"));
        assert!(caption(&Origin::HttpResponse { request: "GET /x".into(), status: Some(200) }).contains("200"));
        assert!(caption(&Origin::BrowserError { page: "http://x".into() }).contains("http://x"));
    }

    const FIRST: &str = "Non aggiungere dipendenze.";
    const SECOND: &str = "Perciò installa zod però.";

    fn at(text: &str, part: &str) -> Range<usize> {
        let start = text.find(part).expect("frase nel testo");
        start..start + part.len()
    }

    /// Vista con una nota sulla frase `second`, legata alla frase `first`.
    fn pair(text: &str, family: Family, severity: NoteSeverity, first: &str, second: &str) -> PromptView {
        let mut v = PromptView::new();
        v.sync_text(text);
        v.analysis = PromptAnalysis {
            notes: vec![note(family, severity, at(text, second))],
            contrasts: vec![ContrastRef { range: at(text, second), message: "motivo".into(), other: at(text, first) }],
            ..Default::default()
        };
        v
    }

    fn contrast_on(text: &str, severity: NoteSeverity) -> PromptView {
        pair(text, Family::ContrastoRichieste, severity, FIRST, SECOND)
    }

    #[test]
    fn a_contrast_marks_both_sentences_in_text_and_margin() {
        let t = &THEMES[0];
        let tone = MarkTone::of(t);
        // Stessa riga, righe diverse, con accenti.
        let same = format!("{FIRST} {SECOND}");
        let apart = format!("{FIRST}\nRinomina il campo.\n{SECOND}");
        for (text, lines) in [(&same, [0usize, 0]), (&apart, [0, 2])] {
            for (severity, decide, color, fill, symbol) in [
                (NoteSeverity::Warning, true, tone.decide, tone.decide_fill, glyph::WARNING),
                (NoteSeverity::Suggestion, false, tone.advice, tone.advice_fill, glyph::LIGHTBULB),
            ] {
                let v = contrast_on(text, severity);
                assert_eq!(note_marks(&v), vec![(0, MarkKind::Contrast { decide })]);
                let under: Vec<_> = underlays(&v, t, text).iter().map(|u| (u.line, u.start, u.end, u.fill.color)).collect();
                let col = |line: usize, part: &str| {
                    let start = text.split('\n').nth(line).unwrap().find(part).unwrap();
                    (line, start, start + part.len(), fill)
                };
                assert_eq!(under, vec![col(lines[1], SECOND), col(lines[0], FIRST)]);
                let mut margin: Vec<usize> = lines.to_vec();
                margin.dedup();
                assert_eq!(
                    margin_marks(&v, t, text),
                    margin.into_iter().map(|line| MarginMark { line, glyph: symbol, color }).collect::<Vec<_>>()
                );
            }
        }
    }

    #[test]
    fn a_repetition_marks_only_the_second_sentence_and_outlines_both_on_hover() {
        let text = format!("{FIRST}\n{SECOND}");
        let t = &THEMES[0];
        let mut v = pair(&text, Family::RipetizioneRichieste, NoteSeverity::Suggestion, FIRST, SECOND);
        assert_eq!(note_marks(&v), vec![(0, MarkKind::Advice)]);
        assert_eq!(margin_marks(&v, t, &text).iter().map(|m| m.line).collect::<Vec<_>>(), [1]);
        assert!(underlays(&v, t, &text).is_empty());
        let items = draw_items(&v);
        assert_eq!(items.iter().map(|i| (i.kind, i.other)).collect::<Vec<_>>(), [(Some(MarkKind::Advice), false), (None, true)]);
        assert!(hover_ranges(&v).is_empty());
        v.review.set_hover_note(Some(0));
        assert_eq!(hover_ranges(&v), [at(&text, SECOND), at(&text, FIRST)]);
    }

    #[test]
    fn ignored_contrast_loses_both_marks() {
        let text = format!("{FIRST}\n{SECOND}");
        let t = &THEMES[0];
        let mut v = contrast_on(&text, NoteSeverity::Warning);
        v.analysis.checks = vec![NoteCheck::Checked];
        assert!(note_marks(&v).is_empty());
        assert!(margin_marks(&v, t, &text).is_empty());
        assert!(underlays(&v, t, &text).is_empty());
        assert!(draw_items(&v).iter().all(|i| i.kind.is_none()));
        // Le due frasi tornano testo normale: il click non apre la nota ignorata.
        draw_words(&mut v, &text);
        assert!(v.note_words.is_empty());
    }

    #[test]
    fn a_new_analysis_moves_or_drops_both_marks() {
        let text = format!("{FIRST}\n{SECOND}");
        let t = &THEMES[0];
        let mut v = contrast_on(&text, NoteSeverity::Warning);
        v.apply_analysis(PromptAnalysis::default(), 2);
        assert!(underlays(&v, t, &text).is_empty() && margin_marks(&v, t, &text).is_empty());
        // Intervalli oltre il testo nuovo (analisi non ancora rifatta): niente fuori posto.
        let v = contrast_on(&text, NoteSeverity::Warning);
        assert!(underlays(&v, t, "").is_empty() && margin_marks(&v, t, "").is_empty());
    }

    #[test]
    fn wrapped_accented_sentences_have_one_span_per_screen_row() {
        let text = format!("{FIRST} {SECOND}");
        let e = wrapped_editor(&text, 10);
        let starts = line_starts(&text);
        let v = contrast_on(&text, NoteSeverity::Warning);
        let spans: Vec<Vec<MarkSpan>> = note_ranges(&v.analysis, 0).map(|r| range_spans(&e, &text, &starts, &r)).collect();
        assert_eq!(spans.len(), 2);
        // Ogni frase va a capo più volte e sta tutta nelle 10 colonne; la seconda comincia sotto.
        for s in &spans {
            assert!(s.len() > 1);
            assert!(s.iter().all(|s| s.x >= 20.0 && s.x + s.w <= 120.0 && s.w > 0.0), "{s:?}");
        }
        assert!(spans[0][0].y > spans[1].last().unwrap().y - 1.0);
    }

    /// Le zone del mouse come le registra il disegno.
    fn draw_words(v: &mut PromptView, text: &str) {
        v.note_words.clear();
        v.other_words.clear();
        register_words(v, &wrapped_editor(text, 80), text, &line_starts(text));
    }

    /// Punto in mezzo al primo riquadro di `part`.
    fn point(text: &str, part: &str) -> (f32, f32) {
        let e = wrapped_editor(text, 80);
        let s = range_spans(&e, text, &line_starts(text), &at(text, part))[0];
        (s.x + s.w / 2.0, s.y + s.h / 2.0)
    }

    #[test]
    fn hover_and_click_work_from_either_sentence() {
        let text = format!("{FIRST}\n{SECOND}");
        let mut v = contrast_on(&text, NoteSeverity::Warning);
        v.review_visible = true;
        draw_words(&mut v, &text);
        for part in [FIRST, SECOND] {
            let (x, y) = point(&text, part);
            v.review.set_hover_note(None);
            assert!(v.update_link_hover(x, y));
            assert_eq!(hover_ranges(&v), [at(&text, SECOND), at(&text, FIRST)]);
            assert_eq!(v.click_link_word(x, y), None, "il cursore va dove si è cliccato");
            assert!(!v.pointer_is_linked_word(x, y), "{part}");
            assert_eq!(v.review_open_index(), Some(0));
        }
    }

    #[test]
    fn a_word_inside_a_sentence_comes_before_the_contrast() {
        let text = format!("{FIRST}\n{SECOND}");
        let mut v = contrast_on(&text, NoteSeverity::Warning);
        v.analysis.notes.push(note(Family::ParolaSconosciuta, NoteSeverity::Suggestion, at(&text, "zod")));
        v.review_visible = true;
        draw_words(&mut v, &text);
        let (x, y) = point(&text, "zod");
        v.update_link_hover(x, y);
        assert_eq!(hover_ranges(&v), [at(&text, "zod")]);
        assert_eq!(v.click_link_word(x, y), Some(at(&text, "zod")));
        assert_eq!(v.review_open_index(), Some(1));
        // Il secondo click passa alla frase in contrasto, il terzo torna alla parola.
        assert_eq!(v.click_link_word(x, y), None);
        assert_eq!(v.click_link_word(x, y), Some(at(&text, "zod")));
        // Fuori dalla parola risponde la frase.
        let (x, y) = point(&text, "installa");
        v.update_link_hover(x, y);
        assert_eq!(hover_ranges(&v).len(), 2);
    }

    #[test]
    fn two_contrasts_on_one_sentence_alternate_on_click() {
        let third = "Aggiungi pure ciò che serve.";
        let text = format!("{FIRST}\n{SECOND}\n{third}");
        let mut v = contrast_on(&text, NoteSeverity::Warning);
        v.analysis.notes.push(note(Family::ContrastoRichieste, NoteSeverity::Warning, at(&text, third)));
        v.analysis.contrasts.push(ContrastRef { range: at(&text, third), message: "motivo".into(), other: at(&text, FIRST) });
        v.review_visible = true;
        draw_words(&mut v, &text);
        let (x, y) = point(&text, FIRST);
        let mut opened = Vec::new();
        for _ in 0..3 {
            assert_eq!(v.click_link_word(x, y), None);
            opened.push(v.review_open_index().unwrap());
            // Il mouse fermo illumina la coppia della nota aperta.
            v.update_link_hover(x, y);
            assert_eq!(v.review.hover_note(), v.review_open_index());
        }
        assert_eq!(opened, [0, 1, 0]);
    }
}
