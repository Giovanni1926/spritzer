//! Template del Prompt Cleaner sotto il testo (#222).
//!
//! Disegno, tasti e mouse delle domande e sezioni di #221: la richiesta vuota si vede in grigio
//! sulla prima riga («Richiesta · …»), le sezioni mancanti stanno sotto il testo (anche per più
//! template insieme, senza doppioni), con la prima evidenziata quando la richiesta è scritta.
//! `Tab` o il click scrivono il titolo della sezione scelta al suo posto nell'ordine dei
//! template, `Giù`/`Su` cambiano sezione con il cursore sull'ultima riga, `Backspace` toglie un
//! titolo vuoto, `Esc` chiude i template. Le righe grigie sono disegnate fuori dal testo: non si
//! selezionano, non si copiano e non arrivano all'agente.

use super::super::editor::{BAR, Editor};
use super::template_tip::PLACEHOLDER;
use super::{PromptClick, PromptView, byte_line_col, line_starts};
use crate::boundary::platform::gfx::{Draw, hex};
use crate::boundary::ui::tooltip;
use crate::entity::i18n::{Lang, fill_lang, lang, t};
use crate::entity::layout::Rect;
use crate::entity::prompt::templates::{self, Template};
use crate::entity::style::{self, tones};
use crate::entity::text::buffer::{Pos, char_cols};
use crate::entity::theme::Theme;

/// Spazio sopra le sezioni, sotto l'ultima riga di testo.
const FOOTER_GAP: f32 = 10.0;
/// Spazio fra una sezione e l'altra.
const SECTION_GAP: f32 = 4.0;
/// Spazio fra le sezioni e la riga dei tasti.
const HELP_GAP: f32 = 8.0;
/// Altezza di una riga dei tasti.
const HELP_LINE_H: f32 = 18.0;
/// Rientro orizzontale del riquadro della sezione scelta.
const SELECT_PAD: f32 = 4.0;

/// Misure del testo del «Prima» per disegnare le righe grigie con lo stesso passo.
#[derive(Clone, Copy, Debug)]
pub(super) struct Metrics {
    pub text_w: f32,
    pub cols: usize,
    pub lh: f32,
}

impl Metrics {
    pub(super) fn for_editor(d: &Draw, area: Rect, editor: &Editor, zoom: f32) -> Self {
        let pt = d.r.font_size() * zoom;
        let (adv, ch) = d.r.mono_metrics_pt(pt);
        let px = d.r.dpi / 96.0;
        let cw = adv.max(1.0);
        let lh = ((ch * 1.3) * px).round() / px;
        let n = editor.buf.lines.len().max(1);
        let digits = n.to_string().len().max(3);
        let gutter = digits as f32 * cw + 30.0;
        let text_w = (area.w - gutter - BAR).max(cw);
        let cols = ((text_w / cw).floor() as usize).max(1);
        Self { text_w, cols, lh }
    }
}

/// Geometria cliccabile dell'ultimo disegno: righe delle sezioni e zona sotto il testo.
#[derive(Default)]
pub(in crate::boundary::ui::explorer) struct SectionsView {
    rows: Vec<(usize, Rect)>,
    footer: Option<Rect>,
}

impl SectionsView {
    pub(super) fn clear(&mut self) {
        self.rows.clear();
        self.footer = None;
    }

    pub(super) fn hit(&self, x: f32, y: f32) -> Option<SectionHit> {
        if let Some((i, _)) = self.rows.iter().rev().find(|(_, r)| r.contains(x, y)) {
            return Some(SectionHit::Row(*i));
        }
        self.footer.filter(|r| r.contains(x, y)).map(|_| SectionHit::Footer)
    }

    pub(super) fn hover_key(&self, x: f32, y: f32) -> Option<u32> {
        match self.hit(x, y)? {
            SectionHit::Row(i) => Some(4_100_000 + i as u32),
            SectionHit::Footer => Some(4_199_999),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SectionHit {
    Row(usize),
    Footer,
}

/// Testo grigio in linea nel «Prima»: domanda della richiesta sulla prima riga vuota, domanda
/// dopo un titolo di sezione ancora vuoto, invito ai template quando non ce n'è aperto nessuno.
pub(super) fn inline_ghosts(text: &str, view: &PromptView, lang: Lang) -> Vec<(usize, String)> {
    let open = view.templates.open();
    let request = templates::request_present(text);
    let templates_on = !view.file.as_ref().is_some_and(|f| f.instructions);
    let placeholders_on = view.settings.templates_enabled();
    let mut out = Vec::new();
    for (i, line) in text.split('\n').enumerate() {
        if let Some(section) = templates_on.then(|| templates::empty_section_line(line)).flatten() {
            let q = templates::question_for_section(section, open, lang);
            let suffix = if line.ends_with(' ') { q.to_string() } else { format!(" {q}") };
            out.push((i, suffix));
        } else if i == 0 && line.is_empty() {
            if open.is_empty() {
                if text.is_empty() && placeholders_on {
                    out.push((0, t(lang, PLACEHOLDER).to_string()));
                }
            } else if !request && placeholders_on {
                let q = templates::request_question(open, lang).unwrap_or("");
                out.push((0, fill_lang(lang, "Richiesta · {}", &[q])));
            }
        }
    }
    out
}

/// Una riga visiva di una sezione: titolo e domanda, già andati a capo.
#[derive(Clone, Debug, PartialEq, Eq)]
struct SectionLine {
    title: String,
    question: String,
}

/// Disposizione delle sezioni e della riga dei tasti, in coordinate relative all'inizio del
/// contenuto sotto il testo (già scalate in altezza).
#[derive(Clone, Debug, Default)]
pub(super) struct FooterLayout {
    entries: Vec<FooterEntry>,
    help_y: f32,
    help_lines: Vec<String>,
    height: f32,
    title_cols: usize,
    enabled: bool,
    selected: Option<usize>,
}

#[derive(Clone, Debug)]
struct FooterEntry {
    index: usize,
    y: f32,
    height: f32,
    lines: Vec<SectionLine>,
}

impl FooterLayout {
    /// Altezza da aggiungere sotto l'ultima riga di testo (spazio, sezioni e riga dei tasti).
    pub(super) fn extra_height(&self) -> f32 {
        if self.entries.is_empty() && self.help_lines.is_empty() { 0.0 } else { FOOTER_GAP + self.height }
    }
}

/// Grandezza in colonne di un testo a spaziatura fissa.
fn text_cols(text: &str) -> usize {
    text.chars().map(char_cols).sum()
}

/// Va a capo un testo di una riga in righe larghe al più `first_width` (poi `width`) colonne,
/// spezzando sugli spazi e, solo se una parola non entra, a metà parola. Gli spazi iniziali
/// restano nella prima riga.
pub(in crate::boundary::ui::explorer) fn wrap_mono(text: &str, first_width: usize, next_width: usize) -> Vec<String> {
    wrap_cols(text, first_width, next_width)
}

fn wrap_cols(text: &str, first_width: usize, next_width: usize) -> Vec<String> {
    if text.is_empty() {
        return vec![String::new()];
    }
    let mut out = Vec::new();
    let mut remaining = text;
    let mut width = first_width.max(1);
    while !remaining.is_empty() {
        let mut used = 0usize;
        let mut end = 0usize;
        let mut last_space: Option<(usize, usize)> = None;
        for (i, c) in remaining.char_indices() {
            let w = char_cols(c);
            if used + w > width && end > 0 {
                break;
            }
            used += w;
            end = i + c.len_utf8();
            if c == ' ' {
                last_space = Some((end, used));
            }
            if used >= width {
                break;
            }
        }
        if end == 0 {
            let (i, c) = remaining.char_indices().next().unwrap_or((0, ' '));
            end = i + c.len_utf8();
        }
        let cut = if end < remaining.len() && last_space.is_some() {
            last_space.map_or(end, |(e, _)| e)
        } else {
            end
        };
        if cut == 0 {
            break;
        }
        out.push(remaining[..cut].to_string());
        remaining = &remaining[cut..];
        width = next_width.max(1);
    }
    if out.is_empty() {
        out.push(String::new());
    }
    out
}

/// Disposizione del piè di pagina del «Prima»: sezioni mancanti di tutti i template aperti e riga
/// che ricorda i tasti. Vuota se non ci sono template aperti.
pub(super) fn layout_footer(
    view: &PromptView,
    text: &str,
    m: &Metrics,
    ui_measure: &dyn Fn(&str) -> f32,
) -> FooterLayout {
    let open = view.templates.open();
    if open.is_empty()
        || view.completion_open
        || !view.settings.templates_enabled()
        || view.file.as_ref().is_some_and(|f| f.instructions)
    {
        return FooterLayout::default();
    }
    let missing = templates::missing_sections(open, text);
    let enabled = templates::request_present(text);
    let selected = enabled.then(|| view.templates.selected_in(missing.len()));
    let lang = lang();
    let max_title = missing.iter().map(|s| text_cols(s.title(lang))).max().unwrap_or(1);
    let title_cols = (max_title + 2)
        .min((m.cols * 55 / 100).max(8))
        .min(m.cols.saturating_sub(4).max(1))
        .max(4);
    let question_cols = m.cols.saturating_sub(title_cols).max(1);
    let mut entries = Vec::with_capacity(missing.len());
    let mut y = 0.0f32;
    for (index, section) in missing.iter().enumerate() {
        let title_lines = wrap_cols(section.title(lang), title_cols, title_cols);
        let question_lines = wrap_cols(section.question(lang), question_cols, question_cols);
        let n = title_lines.len().max(question_lines.len()).max(1);
        let lines: Vec<SectionLine> = (0..n)
            .map(|k| SectionLine {
                title: title_lines.get(k).cloned().unwrap_or_default(),
                question: question_lines.get(k).cloned().unwrap_or_default(),
            })
            .collect();
        let height = n as f32 * m.lh;
        entries.push(FooterEntry { index, y, height, lines });
        y += height;
        if index + 1 < missing.len() {
            y += SECTION_GAP;
        }
    }

    let help = help_text(open.len(), missing.len(), enabled, lang);
    let help_w = m.text_w.max(20.0);
    let help_lines = tooltip::wrap(&help, help_w, ui_measure);
    let help_y = if entries.is_empty() { 0.0 } else { y + HELP_GAP };
    let mut height = y;
    if !help_lines.is_empty() {
        height = help_y + help_lines.len() as f32 * HELP_LINE_H;
    }
    FooterLayout { entries, help_y, help_lines, height, title_cols, enabled, selected }
}

fn help_text(open: usize, missing: usize, request: bool, lang: Lang) -> String {
    let close = if open > 1 {
        t(lang, "Esc chiudi i template")
    } else {
        t(lang, "Esc chiudi il template")
    };
    if !request {
        return format!("{} · {close}", t(lang, "Prima scrivi la richiesta"));
    }
    let mut parts = Vec::new();
    if missing > 0 {
        parts.push(t(lang, "Tab compila").to_string());
        if missing > 1 {
            parts.push(t(lang, "↓ salta").to_string());
        }
    }
    parts.push(close.to_string());
    parts.join(" · ")
}

/// Disegna sezioni e riga dei tasti sotto il testo, dentro l'area scorrevole dell'editor, e
/// aggiorna i rettangoli cliccabili.
#[allow(clippy::too_many_arguments)]
pub(super) fn draw_footer(
    view: &mut PromptView,
    d: &mut Draw,
    t: &Theme,
    editor: &Editor,
    layout: &FooterLayout,
) {
    view.sections.clear();
    if layout.entries.is_empty() && layout.help_lines.is_empty() {
        return;
    }
    let g = editor.geo;
    let area = g.text;
    if area.w <= 0.0 || area.h <= 0.0 || g.line_h <= 0.0 {
        return;
    }
    let x_text = area.x + g.gutter;
    let text_w = (area.w - g.gutter - BAR).max(0.0);
    let y0 = area.y + editor.prompt_text_rows() as f32 * g.line_h - editor.scroll_y + FOOTER_GAP;
    let gray = style::hint_color(t.fg, t.muted, t.bg);
    let o = tones(t);
    let ty = (g.line_h - g.ch) / 2.0;
    d.push_clip(x_text, area.y, text_w, area.h);

    let mut rows = Vec::new();
    for entry in &layout.entries {
        let y = y0 + entry.y;
        let selected = layout.enabled && layout.selected == Some(entry.index);
        let bg = if selected { Some(o.hover_pane) } else { None };
        if let Some(bg) = bg {
            let x0 = (x_text - SELECT_PAD).max(area.x);
            let w = (text_w + SELECT_PAD).min(area.x + area.w - BAR - x0).max(0.0);
            d.fill_round(x0, y - 1.0, w, entry.height + 2.0, 4.0, hex(bg));
            d.fill(x0, y + 1.0, 2.0, (entry.height - 2.0).max(0.0), hex(t.accent));
        }
        let muted = if selected {
            style::hint_color(t.fg, t.muted, bg.unwrap_or(t.bg))
        } else {
            gray
        };
        let title_color = if selected { t.fg } else { gray };
        for (k, line) in entry.lines.iter().enumerate() {
            let ly = y + k as f32 * g.line_h;
            if ly + g.line_h < area.y || ly > area.y + area.h {
                continue;
            }
            if !line.title.is_empty() {
                let w = layout.title_cols as f32 * g.cw + g.cw * 2.0;
                d.text_pt(&line.title, x_text, ly + ty, w, g.ch, hex(title_color), g.pt, false, false);
            }
            if !line.question.is_empty() {
                let qx = x_text + layout.title_cols as f32 * g.cw;
                let w = (x_text + text_w - qx).max(g.cw) + g.cw * 2.0;
                d.text_pt(&line.question, qx, ly + ty, w, g.ch, hex(muted), g.pt, false, false);
            }
        }
        let full = Rect::new(x_text, y, text_w, entry.height);
        let y_a = (y - 1.0).max(area.y);
        let y_b = (y + entry.height + 1.0).min(area.y + area.h);
        if y_b > y_a {
            rows.push((entry.index, Rect::new(full.x, y_a, full.w, y_b - y_a)));
        }
    }
    let help_y = y0 + layout.help_y;
    for (k, line) in layout.help_lines.iter().enumerate() {
        let ly = help_y + k as f32 * HELP_LINE_H;
        if ly + HELP_LINE_H < area.y || ly > area.y + area.h {
            continue;
        }
        d.ui_text_sized(line, x_text, ly, text_w, HELP_LINE_H, hex(gray), style::FONT_SMALL, false);
    }
    d.pop_clip();

    let footer_y0 = y0.max(area.y);
    let footer_y1 = (y0 + layout.height).min(area.y + area.h);
    let footer = (footer_y1 > footer_y0).then(|| Rect::new(x_text, footer_y0, text_w, footer_y1 - footer_y0));
    view.sections.rows = rows;
    view.sections.footer = footer;
}

/// Tasti dei template: `Tab` compila, `Giù`/`Su` cambiano sezione sull'ultima riga, `Backspace`
/// toglie un titolo vuoto, `Esc` chiude i template. `true` se il tasto è stato consumato.
pub(in crate::boundary::ui::explorer) fn prompt_key(e: &mut Editor, vk: u16, ctrl: bool, shift: bool, alt: bool) -> bool {
    if ctrl || shift || alt || !e.editing() {
        return false;
    }
    let Some(pv) = e.prompt.as_deref() else { return false };
    if pv.file.as_ref().is_some_and(|f| f.instructions) {
        return false;
    }
    let text = e.buf.text();
    let cursor = e.buf.cursor;
    let collapsed = !e.buf.has_sel();
    let at_line_end = collapsed && e.buf.lines.get(cursor.line).is_some_and(|line| cursor.col == line.len());
    // Backspace su un titolo ancora vuoto lo toglie intero, anche dopo `Esc`.
    if vk == 0x08 && collapsed && at_line_end {
        let Some((new_text, cursor)) = templates::remove_empty_title_line(&text, cursor.line) else {
            return false;
        };
        apply_text(e, &new_text, cursor);
        return true;
    }
    let open: Vec<&'static Template> = pv.templates.open().to_vec();
    if open.is_empty() || !pv.settings.templates_enabled() {
        return false;
    }
    let missing = pv.templates.missing_sections(&text);
    let request = templates::request_present(&text);
    let selected = pv.templates.selected_in(missing.len());
    let on_last_line = collapsed && cursor.line + 1 == e.buf.lines.len();

    match vk {
        // Tab: con il cursore a fine riga compila la sezione scelta; a richiesta vuota non fa
        // niente; altrove resta il rientro di sempre.
        0x09 if !missing.is_empty() => {
            if !request {
                return true;
            }
            if at_line_end {
                compile_section_index(e, selected);
                return true;
            }
            false
        }
        0x28 if request && !missing.is_empty() && on_last_line => {
            let n = missing.len();
            if n > 1 {
                if let Some(p) = e.prompt.as_deref_mut() {
                    p.templates.set_selected((selected + 1) % n);
                }
                return true;
            }
            false
        }
        0x26 if request && !missing.is_empty() && on_last_line => {
            if selected > 0 {
                if let Some(p) = e.prompt.as_deref_mut() {
                    p.templates.set_selected(selected - 1);
                }
                return true;
            }
            false
        }
        0x1B => {
            if let Some(p) = e.prompt.as_deref_mut() {
                p.templates.close_all();
                p.sections.clear();
            }
            true
        }
        _ => false,
    }
}

/// Scrive nel testo il titolo della sezione mancante `index` (al suo posto nell'ordine dei
/// template) con il cursore subito dopo, in un solo passo di annulla.
pub(in crate::boundary::ui::explorer) fn compile_section_index(e: &mut Editor, index: usize) -> bool {
    let Some(pv) = e.prompt.as_deref() else { return false };
    let text = e.buf.text();
    let open: Vec<&'static Template> = pv.templates.open().to_vec();
    let missing = pv.templates.missing_sections(&text);
    let Some(section) = missing.get(index).copied() else { return false };
    let insertion = templates::compile_section(&text, &open, section, lang());
    apply_text(e, &insertion.text, insertion.cursor);
    if let Some(p) = e.prompt.as_deref_mut() {
        p.templates.set_selected(0);
    }
    true
}

/// Sostituisce il testo (un solo passo di annulla, se cambiato), porta il cursore al byte
/// `cursor`, allinea gli incollati e lo scorrimento.
fn apply_text(e: &mut Editor, new_text: &str, cursor: usize) {
    let old = e.buf.text();
    if old != new_text {
        e.buf.set_text(new_text);
    }
    let starts = line_starts(new_text);
    let (line, col) = byte_line_col(&starts, new_text, cursor.min(new_text.len()));
    e.buf.move_to(Pos::new(line, col), false);
    e.buf.goal = None;
    if let Some(p) = e.prompt.as_deref_mut() {
        p.sync_text(new_text);
    }
    e.ensure_visible();
}

/// Click su una riga di sezione: con la richiesta scritta la compila; con la richiesta vuota
/// (sezioni spente) lo consume soltanto. `Some(None)` = click nel piè di pagina consumato.
pub(super) fn click_section(view: &PromptView, x: f32, y: f32) -> Option<Option<usize>> {
    match view.sections.hit(x, y)? {
        SectionHit::Row(i) => Some(templates::request_present(&view.last_text).then_some(i)),
        SectionHit::Footer => Some(None),
    }
}

/// Click del mouse gestito dalla vista del prompt (da `PromptView::click`): sezioni e piè di
/// pagina non sono testo e non spostano la selezione.
pub(super) fn prompt_click(view: &PromptView, x: f32, y: f32) -> Option<PromptClick> {
    match click_section(view, x, y)? {
        Some(i) => Some(PromptClick::Section(i)),
        None => Some(PromptClick::Handled(Vec::new())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::console::{Console, ConsoleKind};
    use crate::entity::theme::THEMES;
    use std::path::Path;

    fn editor(text: &str) -> Editor {
        let c = Console { kind: ConsoleKind::Prompt, n: 1 };
        let mut e = Editor::console(c, Path::new(r"C:\ws"), text);
        let initial = e.buf.text();
        if let Some(p) = e.prompt.as_deref_mut() {
            p.sync_text(&initial);
        }
        let last = e.buf.lines.len() - 1;
        let len = e.buf.lines[last].len();
        e.buf.cursor = Pos::new(last, len);
        e.buf.anchor = e.buf.cursor;
        e
    }

    fn open(e: &mut Editor, id: &str) {
        let tpl = crate::entity::prompt::templates::by_id(id).unwrap();
        let old = e.buf.text();
        let named = if old.is_empty() { id.to_string() } else { format!("{old}\n{id}") };
        e.buf.set_text(&named);
        let last = e.buf.lines.len() - 1;
        let len = e.buf.lines[last].len();
        e.buf.cursor = Pos::new(last, len);
        e.buf.anchor = e.buf.cursor;
        e.prompt.as_deref_mut().unwrap().sync_text(&named);
        assert!(super::super::template_tip::open_in_editor(e, tpl));
    }

    fn key(e: &mut Editor, vk: u16) -> bool {
        prompt_key(e, vk, false, false, false)
    }

    #[test]
    fn empty_request_ghost_uses_last_open_template_question() {
        let mut e = editor("");
        open(&mut e, "bug");
        let view = e.prompt.as_ref().unwrap();
        let ghosts = inline_ghosts("", view, Lang::It);
        assert_eq!(ghosts.len(), 1);
        assert_eq!(ghosts[0].0, 0);
        assert!(ghosts[0].1.starts_with("Richiesta · Cosa non funziona?"));
        // Secondo template: la domanda è quella dell'ultimo aperto.
        open(&mut e, "feature");
        let view = e.prompt.as_ref().unwrap();
        let ghosts = inline_ghosts("", view, Lang::It);
        assert!(ghosts[0].1.starts_with("Richiesta · Cosa vuoi aggiungere?"));
    }

    #[test]
    fn ghost_after_empty_title_has_question_and_no_leading_space_duplicate() {
        let mut e = editor("Richiesta\n\nVerifica: ");
        open(&mut e, "bug");
        let view = e.prompt.as_ref().unwrap();
        let ghosts = inline_ghosts("Richiesta\n\nVerifica: ", view, Lang::It);
        assert_eq!(ghosts, vec![(2, "come ti accorgi che è a posto?".to_string())]);
        let view = e.prompt.as_ref().unwrap();
        let ghosts = inline_ghosts("Richiesta\n\nVerifica:", view, Lang::It);
        assert_eq!(ghosts, vec![(2, " come ti accorgi che è a posto?".to_string())]);
    }

    #[test]
    fn empty_request_sections_are_off_and_tab_does_nothing() {
        let mut e = editor("");
        open(&mut e, "bug");
        assert!(key(&mut e, 0x09));
        assert_eq!(e.buf.text(), "", "a richiesta vuota Tab non scrive niente");
        assert_eq!(e.prompt.as_ref().unwrap().templates.open_ids(), vec!["bug"]);
        // Le sezioni si vedono ma spente: niente evidenziata.
        let view = e.prompt.as_ref().unwrap();
        let m = Metrics { text_w: 400.0, cols: 50, lh: 21.0 };
        let layout = layout_footer(view, "", &m, &|s| s.chars().count() as f32 * 6.0);
        assert_eq!(layout.entries.len(), 3);
        assert!(layout.entries.iter().all(|en| Some(en.index) != layout.selected));
        assert!(!layout.enabled);
    }

    #[test]
    fn tab_compiles_first_missing_section_at_line_end_and_moves_cursor() {
        let mut e = editor("Richiesta");
        open(&mut e, "bug");
        assert!(key(&mut e, 0x09));
        assert_eq!(e.buf.text(), "Richiesta\n\nCosa succede: ");
        assert_eq!(e.buf.cursor, Pos::new(2, "Cosa succede: ".len()));
        // Tab successivo (stessa riga) passa alla sezione seguente: il titolo rimasto vuoto
        // sparisce come nel mockup.
        assert!(key(&mut e, 0x09));
        assert_eq!(e.buf.text(), "Richiesta\n\nCome riprodurlo: ");
        assert_eq!(e.prompt.as_ref().unwrap().templates.open_ids(), vec!["bug"]);
    }

    #[test]
    fn tab_with_cursor_not_at_line_end_leaves_editor_tab() {
        let mut e = editor("Richiesta");
        open(&mut e, "bug");
        e.buf.cursor = Pos::new(0, 2);
        e.buf.anchor = e.buf.cursor;
        // Il cursore non è a fine riga: il tasto resta all'editor (rientro).
        assert!(!key(&mut e, 0x09));
    }

    #[test]
    fn click_compiles_selected_section_and_does_nothing_when_request_empty() {
        let mut e = editor("Richiesta");
        open(&mut e, "bug");
        let mut view = PromptView::new();
        view.last_text = "Richiesta".into();
        view.sections.rows = vec![(0, Rect::new(10.0, 100.0, 200.0, 20.0))];
        assert_eq!(prompt_click(&view, 20.0, 105.0), Some(PromptClick::Section(0)));
        view.last_text.clear();
        assert_eq!(prompt_click(&view, 20.0, 105.0), Some(PromptClick::Handled(Vec::new())));
        assert!(compile_section_index(&mut e, 1));
        assert_eq!(e.buf.text(), "Richiesta\n\nCome riprodurlo: ");
    }

    #[test]
    fn order_places_section_between_two_written_ones() {
        let mut e = editor("Richiesta\n\nCosa succede: x\nVerifica: y");
        open(&mut e, "bug");
        // Manca «Come riprodurlo»: nella lista è l'unica sezione mancante.
        assert!(compile_section_index(&mut e, 0));
        assert_eq!(e.buf.text(), "Richiesta\n\nCosa succede: x\nCome riprodurlo: \nVerifica: y");
        assert_eq!(e.buf.cursor, Pos::new(3, "Come riprodurlo: ".len()));
    }

    #[test]
    fn two_templates_share_sections_without_duplicates_and_keep_order() {
        let mut e = editor("Richiesta\n\nVerifica: cargo test");
        open(&mut e, "bug");
        open(&mut e, "feature");
        let text = "Richiesta\n\nVerifica: cargo test";
        let missing = e.prompt.as_ref().unwrap().templates.missing_sections(text);
        let titles: Vec<&str> = missing.iter().map(|s| s.title_it).collect();
        assert_eq!(
            titles,
            vec!["Cosa succede", "Come riprodurlo", "Da imitare", "Accettazione"]
        );
        assert!(compile_section_index(&mut e, 3)); // Accettazione
        assert_eq!(
            e.buf.text(),
            "Richiesta\n\nVerifica: cargo test\nAccettazione: "
        );
    }

    #[test]
    fn arrows_change_section_only_on_last_line() {
        let mut e = editor("Richiesta");
        open(&mut e, "bug");
        // Cursore sull'unica riga (ultima): Giù passa alla seconda sezione.
        assert!(key(&mut e, 0x28));
        let sel = e.prompt.as_ref().unwrap().templates.selected();
        assert_eq!(sel, 1);
        assert!(key(&mut e, 0x26));
        assert_eq!(e.prompt.as_ref().unwrap().templates.selected(), 0);
        // A inizio lista Su non è gestito: muove il cursore come prima.
        assert!(!key(&mut e, 0x26));
        // Fuori dall'ultima riga le frecce restano del cursore.
        let mut e2 = editor("Richiesta\nseconda");
        open(&mut e2, "bug");
        e2.buf.cursor = Pos::new(0, 3);
        e2.buf.anchor = e2.buf.cursor;
        assert!(!key(&mut e2, 0x28));
        assert_eq!(e2.prompt.as_ref().unwrap().templates.selected(), 0);
    }

    #[test]
    fn arrows_do_nothing_as_sections_when_request_empty() {
        let mut e = editor("");
        open(&mut e, "bug");
        assert!(!key(&mut e, 0x28));
        assert_eq!(e.prompt.as_ref().unwrap().templates.selected(), 0);
        // A richiesta vuota Tab non fa niente (già consumato dalla vista); nessun titolo.
        assert!(key(&mut e, 0x09));
        assert_eq!(e.buf.text(), "");
    }

    #[test]
    fn backspace_removes_empty_title_line_whole_and_undo_restores_it() {
        let mut e = editor("Richiesta");
        open(&mut e, "bug");
        e.buf.set_text("Richiesta\n\nCosa succede: x\nVerifica: ");
        let last = e.buf.lines.len() - 1;
        let len = e.buf.lines[last].len();
        e.buf.cursor = Pos::new(last, len);
        e.buf.anchor = e.buf.cursor;
        // Cursore in fondo al titolo vuoto.
        assert!(key(&mut e, 0x08));
        assert_eq!(e.buf.text(), "Richiesta\n\nCosa succede: x");
        assert_eq!(e.buf.cursor, Pos::new(2, "Cosa succede: x".len()));
        // Un solo Ctrl+Z rimette il titolo.
        e.key(0x5A, true, false, false);
        assert_eq!(e.buf.text(), "Richiesta\n\nCosa succede: x\nVerifica: ");
        // Su un titolo con testo Backspace non lo toglie intero.
        let mut e2 = editor("Richiesta");
        open(&mut e2, "bug");
        e2.buf.set_text("Richiesta\n\nVerifica: cargo test");
        let last = e2.buf.lines.len() - 1;
        let len = e2.buf.lines[last].len();
        e2.buf.cursor = Pos::new(last, len);
        e2.buf.anchor = e2.buf.cursor;
        assert!(!key(&mut e2, 0x08));
        assert_eq!(e2.buf.text(), "Richiesta\n\nVerifica: cargo test");
    }

    #[test]
    fn escape_closes_all_open_templates_leaving_text() {
        let mut e = editor("Richiesta");
        open(&mut e, "bug");
        open(&mut e, "feature");
        assert!(key(&mut e, 0x1B));
        assert_eq!(e.buf.text(), "Richiesta");
        assert!(e.prompt.as_ref().unwrap().templates.open_ids().is_empty());
        // Dopo Esc Tab torna quello di sempre (rientro dell'editor).
        assert!(!key(&mut e, 0x09));
    }

    #[test]
    fn compile_is_one_undo_and_keeps_template_open() {
        let mut e = editor("Richiesta");
        open(&mut e, "bug");
        assert!(key(&mut e, 0x09));
        assert_eq!(e.buf.text(), "Richiesta\n\nCosa succede: ");
        e.key(0x5A, true, false, false);
        assert_eq!(e.buf.text(), "Richiesta");
        assert_eq!(e.prompt.as_ref().unwrap().templates.open_ids(), vec!["bug"]);
    }

    #[test]
    fn empty_sections_are_dropped_from_ids_and_kept_out_of_request() {
        assert!(!templates::request_present(""));
        assert!(!templates::request_present("\nÈ uno studio: non modificare i file del progetto."));
        assert!(templates::request_present("Richiesta"));
        assert!(!templates::request_present("Cosa succede: x"));
        assert!(templates::request_present("Richiesta\nCosa succede: x"));
        assert!(!templates::request_present("Verifica: "));
    }

    #[test]
    fn wrapping_text_breaks_on_words_and_keeps_first_capacity() {
        assert_eq!(wrap_cols("ciao mondo", 5, 20), vec!["ciao ", "mondo"]);
        assert_eq!(wrap_cols("uno due tre", 5, 5), vec!["uno ", "due ", "tre"]);
        assert_eq!(wrap_cols("supercalifragilistico", 10, 10).len(), 3);
    }

    #[test]
    fn footer_and_ghosts_follow_the_language_and_wrap() {
        let mut e = editor("Richiesta");
        open(&mut e, "bug");
        let view = e.prompt.as_ref().unwrap();
        let m = Metrics { text_w: 120.0, cols: 15, lh: 21.0 };
        let layout = layout_footer(view, "Richiesta", &m, &|s| s.chars().count() as f32 * 6.0);
        assert_eq!(layout.entries.len(), 3);
        // Tutte le righe restano dentro la larghezza in colonne.
        for en in &layout.entries {
            for line in &en.lines {
                assert!(text_cols(&line.title) <= layout.title_cols);
                assert!(text_cols(&line.question) <= m.cols - layout.title_cols || line.question.is_empty());
            }
        }
        assert!(layout.help_lines.iter().all(|l| l.chars().count() <= 20));
        assert!(layout.extra_height() > 0.0);
    }

    #[test]
    fn hint_color_is_readable_in_every_theme() {
        for th in THEMES {
            let c = style::hint_color(th.fg, th.muted, th.bg);
            assert!(
                crate::entity::theme::contrast(c, th.bg) >= style::MIN_HINT_CONTRAST,
                "{}",
                th.name
            );
        }
        let selected_bg = tones(&THEMES[0]).hover_pane;
        let c = style::hint_color(THEMES[0].fg, THEMES[0].muted, selected_bg);
        assert!(crate::entity::theme::contrast(c, selected_bg) >= style::MIN_HINT_CONTRAST);
    }

    #[test]
    fn templates_off_hides_placeholder_but_keeps_section_questions() {
        use crate::entity::config::Config;
        use crate::entity::workspace_settings::{PromptWindowSettings, WorkspaceSettings};

        let mut config = Config::default();
        assert!(config.set_prompt_templates(false));
        let snapshot = PromptWindowSettings::from_parts(&config, &WorkspaceSettings::default());
        let mut e = editor("");
        assert!(e.prompt.as_deref_mut().unwrap().settings.sync(snapshot));
        let view = e.prompt.as_ref().unwrap();
        assert!(inline_ghosts("", view, Lang::It).is_empty(), "niente segnaposto a template spenti");

        let mut e = editor("Richiesta\n\nVerifica: ");
        open(&mut e, "bug");
        e.prompt.as_deref_mut().unwrap().clear_templates();
        let view = e.prompt.as_ref().unwrap();
        let ghosts = inline_ghosts("Richiesta\n\nVerifica: ", view, Lang::It);
        assert_eq!(ghosts.len(), 1, "la domanda della sezione resta");
        assert!(ghosts[0].1.contains("come ti accorgi"));
    }

    #[test]
    fn click_section_routes_hit_to_section_index_or_footer() {
        let mut view = PromptView::new();
        view.last_text = "Richiesta".into();
        view.sections.rows = vec![(0, Rect::new(10.0, 100.0, 200.0, 20.0))];
        view.sections.footer = Some(Rect::new(10.0, 90.0, 200.0, 80.0));
        assert_eq!(click_section(&view, 20.0, 105.0), Some(Some(0)));
        assert_eq!(click_section(&view, 20.0, 95.0), Some(None));
        assert_eq!(click_section(&view, 2.0, 2.0), None);
        view.last_text.clear();
        assert_eq!(click_section(&view, 20.0, 105.0), Some(None));
    }
}
