//! Note su due frasi (contrasto, ripetizione): le frasi citate una sotto l'altra nella nota aperta
//! e l'altra frase citata nella scheda sospesa sulla parola.

use super::{Hit, PromptAnalysis, PromptNote, PromptView};
use crate::boundary::platform::gfx::{Draw, hex};
use crate::boundary::ui::tooltip::wrap;
use crate::entity::i18n::{fill, tr};
use crate::entity::layout::Rect;
use crate::entity::prompt::review::Family;
use crate::entity::style::{self, tones};
use crate::entity::theme::Theme;

const LINE_H: f32 = 18.0;
const PAD_X: f32 = 10.0;
const PAD_Y: f32 = 4.0;
/// Spazio fra le due frasi e sotto la seconda.
const GAP: f32 = 4.0;
const AFTER: f32 = 8.0;
const MAX_LINES: usize = 2;
/// Caratteri della frase citata nella scheda sospesa.
const QUOTE_CHARS: usize = 120;

/// Una frase citata nella nota aperta.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct PhraseLayout {
    /// È quella dell'altro capo, non quella della nota.
    pub other: bool,
    /// Al più due righe, l'ultima con i puntini se la frase continua.
    pub lines: Vec<String>,
}

impl PhraseLayout {
    fn height(&self) -> f32 {
        self.lines.len() as f32 * LINE_H + 2.0 * PAD_Y
    }
}

pub(super) fn one_line(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// `text` su al più [`MAX_LINES`] righe larghe `width`.
fn short_lines(text: &str, width: f32, measure: &dyn Fn(&str) -> f32) -> Vec<String> {
    let mut lines = wrap(text, width, measure);
    if lines.len() > MAX_LINES {
        lines.truncate(MAX_LINES);
        if let Some(last) = lines.last_mut() {
            while !last.is_empty() && measure(&format!("{last}…")) > width {
                last.pop();
            }
            last.push('…');
        }
    }
    lines
}

/// Le due frasi della nota `note`, nell'ordine del testo; vuoto se la nota ne riguarda una sola.
pub(super) fn layout(
    analysis: &PromptAnalysis,
    note: usize,
    text: &str,
    width: f32,
    measure: &dyn Fn(&str) -> f32,
) -> Vec<PhraseLayout> {
    let (Some(other), Some(n)) = (analysis.other_range(note), analysis.notes.get(note)) else { return Vec::new() };
    let mut both = [(false, n.range.clone()), (true, other)];
    both.sort_by_key(|(_, r)| r.start);
    let width = (width - 2.0 * PAD_X).max(20.0);
    both.into_iter()
        .map(|(other, range)| {
            let phrase = one_line(text.get(range).unwrap_or_default());
            PhraseLayout { other, lines: short_lines(&phrase, width, measure) }
        })
        .collect()
}

/// Spazio che le frasi occupano nella nota aperta, compreso quello sotto.
pub(super) fn height(phrases: &[PhraseLayout]) -> f32 {
    if phrases.is_empty() {
        return 0.0;
    }
    phrases.iter().map(PhraseLayout::height).sum::<f32>() + (phrases.len() - 1) as f32 * GAP + AFTER
}

/// Riquadri delle frasi a partire dall'angolo di `area`.
fn rects(area: Rect, phrases: &[PhraseLayout]) -> Vec<Rect> {
    let mut y = area.y;
    phrases
        .iter()
        .map(|p| {
            let r = Rect::new(area.x, y, area.w, p.height());
            y += r.h + GAP;
            r
        })
        .collect()
}

/// Disegna le frasi in `area`: il click su una la porta in vista nel «Prima».
#[allow(clippy::too_many_arguments)]
pub(super) fn draw(
    pv: &mut PromptView,
    d: &mut Draw,
    t: &Theme,
    area: Rect,
    note: usize,
    phrases: &[PhraseLayout],
    color: u32,
    hover: Option<(f32, f32)>,
) {
    let o = tones(t);
    for (phrase, r) in phrases.iter().zip(rects(area, phrases)) {
        let over = hover.is_some_and(|(x, y)| r.contains(x, y));
        let bg = if over { o.hover_raised } else { t.bg };
        d.fill_round(r.x, r.y, r.w, r.h, style::RADIUS_CONTROL, hex(bg));
        d.outline_round(r.x, r.y, r.w, r.h, style::RADIUS_CONTROL, hex(o.border), 1.0);
        d.fill(r.x + 2.0, r.y + PAD_Y, 2.0, (r.h - 2.0 * PAD_Y).max(0.0), hex(color));
        let w = (r.w - PAD_X).max(0.0);
        for (k, line) in phrase.lines.iter().enumerate() {
            let y = r.y + PAD_Y + k as f32 * LINE_H;
            d.ui_text_sized(line, r.x + PAD_X, y, w, LINE_H, hex(t.fg), style::FONT_BODY, false);
        }
        pv.hits.push((Hit::ContrastPhrase(note, phrase.other), r));
    }
}

/// «In contrasto con: …» per la frase che non è quella sotto il mouse (`on_other`: il mouse è sulla
/// frase dell'altro capo, quindi si cita quella della nota).
fn quote(analysis: &PromptAnalysis, note: usize, text: &str, on_other: bool) -> Option<String> {
    let other = analysis.other_range(note)?;
    let n = analysis.notes.get(note)?;
    let range = if on_other { n.range.clone() } else { other };
    let mut phrase = one_line(text.get(range)?);
    if phrase.is_empty() {
        return None;
    }
    if let Some((cut, _)) = phrase.char_indices().nth(QUOTE_CHARS) {
        phrase.truncate(cut);
        phrase.push('…');
    }
    let label = match n.family {
        Family::ContrastoRichieste => tr("In contrasto con: «{}»"),
        Family::RipetizioneRichieste => tr("Stessa richiesta: «{}»"),
        _ => tr("Altra frase: «{}»"),
    };
    Some(fill(label, &[&phrase]))
}

impl PromptView {
    /// Aggiunge alle note della scheda sospesa aperta la citazione dell'altra frase.
    pub(in crate::boundary::ui::explorer) fn quote_other(&self, notes: &mut [PromptNote]) {
        let Some(anchor) = self.card.anchor() else { return };
        // La parola o frase su cui sta la scheda è dentro la frase dell'altro capo.
        let inside = |r: &Rect| r.y == anchor.y && r.x <= anchor.x && anchor.x + anchor.w <= r.x + r.w;
        for &i in self.card.open_indices() {
            let on_other = self.other_words.iter().any(|(k, r)| *k == i && inside(r));
            if let Some(line) = quote(&self.analysis, i, &self.last_text, on_other)
                && let Some(n) = notes.get_mut(i)
            {
                n.message = format!("{}\n{line}", n.message);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{ContrastRef, NoteSeverity};
    use super::*;

    fn measure(s: &str) -> f32 {
        s.chars().count() as f32 * 10.0
    }

    fn analysis(text: &str, first: &str, second: &str) -> PromptAnalysis {
        let at = |part: &str| {
            let start = text.find(part).unwrap();
            start..start + part.len()
        };
        PromptAnalysis {
            notes: vec![PromptNote {
                range: at(second),
                title: "Richieste in contrasto".into(),
                message: "motivo".into(),
                severity: NoteSeverity::Warning,
                family: Family::ContrastoRichieste,
                action: None,
                secondary_action: None,
                choices: Vec::new(),
                files: Vec::new(),
            }],
            contrasts: vec![ContrastRef { range: at(second), message: "motivo".into(), other: at(first) }],
            ..Default::default()
        }
    }

    #[test]
    fn phrases_follow_the_text_order_and_are_cut_after_two_lines() {
        let long = "Però installa zod per la validazione di tutti gli ingressi del servizio.";
        let text = format!("Non aggiungere dipendenze.\n{long}");
        let a = analysis(&text, "Non aggiungere dipendenze.", long);
        let p = layout(&a, 0, &text, 220.0, &measure);
        // Prima quella che nel testo viene prima, anche se è l'altra rispetto alla nota.
        assert_eq!(p.iter().map(|p| p.other).collect::<Vec<_>>(), [true, false]);
        assert_eq!(p[0].lines, ["Non aggiungere", "dipendenze."]);
        assert_eq!(p[1].lines.len(), 2);
        assert!(p[1].lines[1].ends_with('…'), "{:?}", p[1].lines);
        assert!(p[1].lines.iter().all(|l| measure(l) <= 200.0));
        assert_eq!(height(&p), 2.0 * (2.0 * LINE_H + 2.0 * PAD_Y) + GAP + AFTER);
        let r = rects(Rect::new(5.0, 100.0, 220.0, height(&p)), &p);
        assert_eq!((r[0].y, r[1].y), (100.0, 100.0 + r[0].h + GAP));
        assert!(layout(&PromptAnalysis::default(), 0, &text, 220.0, &measure).is_empty());
        assert_eq!(height(&[]), 0.0);
    }

    #[test]
    fn the_hover_card_quotes_the_other_phrase() {
        let text = "Non aggiungere dipendenze.\nInstalla zod.";
        let a = analysis(text, "Non aggiungere dipendenze.", "Installa zod.");
        assert_eq!(quote(&a, 0, text, false).unwrap(), "In contrasto con: «Non aggiungere dipendenze.»");
        assert_eq!(quote(&a, 0, text, true).unwrap(), "In contrasto con: «Installa zod.»");
        // Testo cambiato prima della nuova analisi: nessuna citazione a caso oltre la fine.
        assert_eq!(quote(&a, 0, "Ciao", true), None);

        let mut pv = PromptView::new();
        pv.sync_text(text);
        pv.analysis = a;
        let phrase = Rect::new(0.0, 0.0, 260.0, 18.0);
        let second = Rect::new(0.0, 20.0, 130.0, 18.0);
        pv.note_words = vec![(0, second), (0, phrase)];
        pv.other_words = vec![(0, phrase)];
        for (y, quoted) in [(9.0, "Installa zod."), (29.0, "Non aggiungere dipendenze.")] {
            pv.card.close();
            pv.card.press(&pv.note_words.clone(), 50.0, y);
            let mut notes = pv.analysis.notes.clone();
            pv.quote_other(&mut notes);
            assert_eq!(notes[0].message, format!("motivo\nIn contrasto con: «{quoted}»"));
        }
    }
}
