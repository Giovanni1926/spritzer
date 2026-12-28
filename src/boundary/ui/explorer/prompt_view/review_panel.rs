//! Scheda «Revisione» del Prompt Cleaner (#206): frase di riepilogo, gruppi richiudibili
//! (Da decidere, Consigli, Ortografia, Informazioni, Fatte e ignorate) e una sola nota aperta
//! alla volta.
//!
//! La disposizione è calcolata da [`build_layout`], pura e provabile con una misura finta: ogni
//! voce ha la sua altezza (una nota chiusa ha il titolo e, sotto, il motivo) e le zone dei click nascono
//! dal disegno. Lo stato di presentazione ([`ReviewPanel`]: nota aperta, gruppi, «Mostra altri»,
//! scorrimento, anteprime) resta lo stesso quando arriva una nuova analisi.

use super::super::prompt_card::{self, CODE_LH, CODE_PAD};
use super::contrast::{self, PhraseLayout};
use super::layout::clip_areas;
use super::{FileLink, Hit, PAD, PromptAnalysis, PromptNote, PromptView};
use crate::boundary::platform::gfx::{Draw, hex};
use crate::boundary::ui::tooltip::wrap;
use crate::boundary::ui::widgets::{self, Style};
use crate::entity::i18n::{fill, lang, tr};
use crate::entity::layout::Rect;
use crate::entity::prompt::preview::{CodeLines, CodeSpot, LINES};
use crate::entity::prompt::review::{self, Family, Group, MAX_ADVICE, Meta};
use crate::entity::style::glyph::{self, Size};
use crate::entity::style::{self, MarkTone, tones};
use crate::entity::theme::Theme;
use std::cmp::Ordering;
use std::ops::Range;

/// Altezza della riga di una nota chiusa (simbolo, titolo ed estratto), senza il motivo.
pub(super) const NOTE_ROW_H: f32 = 32.0;
/// Riga del motivo sotto il titolo di una nota chiusa.
const WHY_LINE_H: f32 = 17.0;
/// Il motivo comincia un po' dentro la riga del titolo, che ha aria sotto il testo.
const WHY_RAISE: f32 = 4.0;
/// Altezza di una voce di gruppo (freccia, titolo, numero).
pub(super) const GROUP_H: f32 = 28.0;
/// Spazio sopra ogni gruppo.
pub(super) const GROUP_GAP: f32 = 8.0;
/// Altezza della riga «Mostra altri N».
pub(super) const MORE_H: f32 = 28.0;
/// Altezza dello spazio fra una nota chiusa e l'altra.
const ROW_GAP: f32 = 2.0;
/// Margine sotto la scheda della nota aperta.
const CARD_GAP: f32 = 8.0;
/// Margine del contenuto del pannello.
const TOP_PAD: f32 = 4.0;
const BOTTOM_PAD: f32 = 16.0;
/// Rientro del corpo della nota aperta (simbolo e intestazione a sinistra).
const CARD_INDENT: f32 = 32.0;
const CARD_RIGHT_PAD: f32 = 12.0;
const OPEN_HEAD_H: f32 = 36.0;
const BODY_LINE_H: f32 = 18.0;
const PROP_H: f32 = 28.0;
const CHOICE_H: f32 = 38.0;
const CHOICE_GAP: f32 = 2.0;
const FILE_LINK_H: f32 = 20.0;
const OPEN_BTN_H: f32 = 28.0;
const BTN_GAP: f32 = 8.0;
const SECTION_GAP: f32 = 8.0;
const SUMMARY_TOP: f32 = 6.0;
const SUMMARY_BOTTOM: f32 = 12.0;
const SUMMARY_TITLE_LINE: f32 = 20.0;
const SUMMARY_SUB_LINE: f32 = 18.0;
const ICON_W: f32 = 16.0;
const CARD_PAD_X: f32 = 8.0;

/// Gruppi richiudibili del pannello, nell'ordine in cui compaiono.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PanelGroup {
    Decide,
    Advice,
    Spelling,
    Info,
    Done,
}

impl PanelGroup {
    fn index(self) -> usize {
        match self {
            PanelGroup::Decide => 0,
            PanelGroup::Advice => 1,
            PanelGroup::Spelling => 2,
            PanelGroup::Info => 3,
            PanelGroup::Done => 4,
        }
    }

    pub(super) fn from_group(group: Group) -> Self {
        match group {
            Group::Decide => PanelGroup::Decide,
            Group::Advice => PanelGroup::Advice,
            Group::Spelling => PanelGroup::Spelling,
            Group::Info => PanelGroup::Info,
        }
    }

    pub(super) fn label(self) -> &'static str {
        match self {
            PanelGroup::Decide => Group::Decide.label(lang()),
            PanelGroup::Advice => Group::Advice.label(lang()),
            PanelGroup::Spelling => Group::Spelling.label(lang()),
            PanelGroup::Info => Group::Info.label(lang()),
            PanelGroup::Done => tr("Fatte e ignorate"),
        }
    }
}

/// Stato di presentazione della scheda «Revisione» (resta fra un'analisi e l'altra).
pub(crate) struct ReviewPanel {
    open: Option<usize>,
    open_groups: [bool; 5],
    show_all_advice: bool,
    scroll: f32,
    max_scroll: f32,
    /// Candidato della nota aperta sotto il mouse, per l'anteprima del codice.
    preview_focus: Option<(usize, usize)>,
    previews: Vec<(CodeSpot, Option<CodeLines>)>,
    /// Nota appena risolta dal pulsante: la prossima analisi apre quella successiva.
    pending_after: Option<Meta>,
    /// Nota da portare a vista al prossimo disegno.
    pending_reveal: Option<usize>,
    /// Nota illuminata dal collegamento parola ↔ nota nell'ultimo movimento del mouse.
    hover_note: Option<usize>,
    /// Riquadri delle note del pannello nell'ultimo disegno (per l'hover dal pannello).
    hover_rects: Vec<(usize, Rect)>,
}

impl Default for ReviewPanel {
    fn default() -> Self {
        Self {
            open: None,
            // All'apertura «Da decidere» è aperto; «Consigli» parte chiuso con il solo numero.
            open_groups: [true, false, false, false, false],
            show_all_advice: false,
            scroll: 0.0,
            max_scroll: 0.0,
            preview_focus: None,
            previews: Vec::new(),
            pending_after: None,
            pending_reveal: None,
            hover_note: None,
            hover_rects: Vec::new(),
        }
    }
}

impl ReviewPanel {
    pub(super) fn open(&self) -> Option<usize> {
        self.open
    }

    pub(super) fn set_open(&mut self, open: Option<usize>) {
        if self.open != open {
            self.preview_focus = None;
        }
        self.open = open;
    }

    pub(super) fn is_group_open(&self, group: PanelGroup) -> bool {
        self.open_groups[group.index()]
    }

    pub(super) fn toggle_group(&mut self, group: PanelGroup) {
        let slot = &mut self.open_groups[group.index()];
        *slot = !*slot;
    }

    pub(super) fn ensure_group(&mut self, group: PanelGroup) {
        self.open_groups[group.index()] = true;
    }

    pub(super) fn show_all_advice(&mut self) {
        self.show_all_advice = true;
    }

    pub(super) fn showing_all_advice(&self) -> bool {
        self.show_all_advice
    }

    #[cfg(test)]
    pub(super) fn scroll(&self) -> f32 {
        self.scroll
    }

    pub(super) fn scroll_by(&mut self, delta: f32) {
        self.scroll = (self.scroll + delta).clamp(0.0, self.max_scroll.max(0.0));
    }

    pub(super) fn mark_advance(&mut self, meta: Meta) {
        self.pending_after = Some(meta);
    }

    pub(super) fn take_pending_after(&mut self) -> Option<Meta> {
        self.pending_after.take()
    }

    pub(super) fn request_reveal(&mut self, note: usize) {
        self.pending_reveal = Some(note);
    }

    #[cfg(test)]
    fn reveal_pending(&self) -> Option<usize> {
        self.pending_reveal
    }

    pub(super) fn hover_note(&self) -> Option<usize> {
        self.hover_note
    }

    pub(super) fn set_hover_note(&mut self, note: Option<usize>) -> bool {
        let changed = self.hover_note != note;
        self.hover_note = note;
        changed
    }

    pub(super) fn note_at(&self, x: f32, y: f32) -> Option<usize> {
        self.hover_rects.iter().find(|(_, r)| r.contains(x, y)).map(|(i, _)| *i)
    }

    fn record_hover_rect(&mut self, note: usize, rect: Rect) {
        self.hover_rects.push((note, rect));
    }

    fn preview(&self, spot: &CodeSpot) -> Option<&CodeLines> {
        self.previews.iter().find(|(s, _)| s == spot)?.1.as_ref()
    }

    /// File di cui la nota aperta aspetta l'anteprima, se non è ancora arrivata.
    pub(crate) fn preview_wanted(&self, analysis: &PromptAnalysis) -> Option<CodeSpot> {
        let note = analysis.notes.get(self.open?)?;
        let k = self.focus_file_index(note)?;
        let spot = note.files.get(k)?.as_ref()?.spot.clone();
        (!self.previews.iter().any(|(s, _)| *s == spot)).then_some(spot)
    }

    pub(crate) fn set_preview(&mut self, spot: &CodeSpot, lines: &Option<CodeLines>) {
        if !self.previews.iter().any(|(s, _)| s == spot) {
            self.previews.push((spot.clone(), lines.clone()));
        }
    }

    fn focus_file_index(&self, note: &PromptNote) -> Option<usize> {
        if note.choices.is_empty() {
            return (!note.files.is_empty()).then_some(0);
        }
        if let Some((_, k)) = self.preview_focus
            && note.files.get(k).is_some_and(Option::is_some)
        {
            return Some(k);
        }
        (0..note.choices.len()).find(|&k| note.files.get(k).is_some_and(Option::is_some))
    }

    pub(super) fn reset(&mut self) {
        *self = Self::default();
    }
}

/// Voce del pannello dopo la disposizione.
#[derive(Clone, Debug, PartialEq)]
struct Entry {
    /// Inizio rispetto all'inizio del contenuto (compresi i margini).
    y: f32,
    /// Altezza cliccabile della voce.
    h: f32,
    kind: EntryKind,
}

impl Entry {
    fn contains_note(&self, note: usize) -> bool {
        match &self.kind {
            EntryKind::Closed { note: i, members, .. } => *i == note || members.contains(&note),
            EntryKind::Open(open) => open.note == note || open.members.contains(&note),
            EntryKind::Spelling(row) => row.members.contains(&note),
            _ => false,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
enum EntryKind {
    Summary {
        title_lines: Vec<String>,
        subtitle_lines: Vec<String>,
    },
    Group {
        group: PanelGroup,
        count: usize,
        open: bool,
        fix_all: bool,
    },
    Closed {
        note: usize,
        members: Vec<usize>,
        title: String,
        count: usize,
        excerpt: String,
        /// Perché la nota c'è: per esteso, così si legge senza aprirla. Vuoto se è fatta o ignorata.
        why_lines: Vec<String>,
    },
    Open(OpenLayout),
    /// Riga di una nota ortografica: parola, forme proposte, «Ignora» e dizionario in una riga.
    Spelling(SpellingRow),
    More {
        hidden: usize,
    },
}

#[derive(Clone, Debug, PartialEq)]
struct SpellingRow {
    /// Prima nota della riga (le sue forme proposte e le sue azioni valgono per tutta la riga).
    first: usize,
    members: Vec<usize>,
    /// Parola (o segno) nel testo, con le stesse maiuscole della prima occorrenza.
    word: String,
    count: usize,
}

#[derive(Clone, Debug, PartialEq)]
struct PanelLayout {
    entries: Vec<Entry>,
    content_h: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum OpenButton {
    Action,
    Toggle,
    Menu,
}

#[derive(Clone, Debug, PartialEq)]
struct ButtonLayout {
    kind: OpenButton,
    label: String,
    x: f32,
    row: usize,
    w: f32,
}

#[derive(Clone, Debug, PartialEq)]
struct ChoiceLayout {
    k: usize,
    name: String,
    detail: String,
    link: bool,
}

#[derive(Clone, Debug, PartialEq)]
struct OpenLayout {
    note: usize,
    members: Vec<usize>,
    title: String,
    /// Le due frasi di una nota su due frasi, nell'ordine del testo.
    phrases: Vec<PhraseLayout>,
    message_lines: Vec<String>,
    /// Il motivo della nota, sotto la voce «Perché».
    why_lines: Vec<String>,
    correction: Option<(String, String)>,
    choices: Vec<ChoiceLayout>,
    file_link: Option<String>,
    preview_k: Option<usize>,
    buttons: Vec<ButtonLayout>,
    preview_h: f32,
    buttons_rows: usize,
    height: f32,
}

/// Riordino per lo scorrimento a vista: la nota chiusa o aperta che la contiene.
fn entry_for_note(layout: &PanelLayout, note: usize) -> Option<&Entry> {
    layout.entries.iter().find(|e| e.contains_note(note))
}

/// Dispone la scheda «Revisione» nella larghezza `width` (DIP del pannello). `measure(testo,
/// grandezza, semibold)` dà la larghezza del testo: nei test è finta, nel disegno è quella vera.
fn build_layout(
    analysis: &PromptAnalysis,
    state: &ReviewPanel,
    text: &str,
    width: f32,
    measure: &dyn Fn(&str, f32, bool) -> f32,
) -> PanelLayout {
    let inner_w = (width - 2.0 * PAD).max(0.0);
    let mut entries = Vec::new();
    let mut y = TOP_PAD;
    let (title, subtitle) = summary_text(analysis);
    let title_lines = wrap(&title, (inner_w - 4.0).max(20.0), &|s| measure(s, style::FONT_TITLE, true));
    let subtitle_lines = subtitle
        .as_deref()
        .map(|s| wrap(s, (inner_w - 4.0).max(20.0), &|s| measure(s, style::FONT_BODY, false)))
        .unwrap_or_default();
    let summary_h = summary_height(&title_lines, &subtitle_lines);
    entries.push(Entry {
        y,
        h: summary_h,
        kind: EntryKind::Summary { title_lines, subtitle_lines },
    });
    y += summary_h;

    let mut original = Vec::new();
    let mut metas = Vec::new();
    for (i, note) in analysis.notes.iter().enumerate() {
        if analysis.note_check(i).is_done() {
            continue;
        }
        original.push(i);
        metas.push(note.review_meta());
    }
    let arrangement = review::arrange(&metas);
    let rows: Vec<(PanelGroup, Vec<usize>)> = arrangement
        .rows
        .iter()
        .map(|row| {
            let members = row.indices.iter().map(|&p| original[p]).collect();
            (PanelGroup::from_group(row.group), members)
        })
        .collect();

    for group in [PanelGroup::Decide, PanelGroup::Advice, PanelGroup::Spelling, PanelGroup::Info] {
        let group_rows: Vec<Vec<usize>> = rows
            .iter()
            .filter(|(g, _)| *g == group)
            .map(|(_, members)| members.clone())
            .collect();
        if group_rows.is_empty() {
            continue;
        }
        let count: usize = group_rows.iter().map(Vec::len).sum();
        let display_rows = if group == PanelGroup::Spelling {
            merge_spelling_rows(analysis, &group_rows, text)
        } else {
            group_rows.clone()
        };
        let fix_all = group == PanelGroup::Spelling
            && count > 1
            && display_rows.iter().any(|members| {
                members
                    .first()
                    .and_then(|&i| analysis.notes.get(i))
                    .is_some_and(|n| !n.choices.is_empty())
            });
        let open = state.is_group_open(group);
        y += GROUP_GAP;
        entries.push(Entry {
            y,
            h: GROUP_H,
            kind: EntryKind::Group { group, count, open, fix_all },
        });
        y += GROUP_H;
        if !open {
            continue;
        }
        let mut shown = vec![true; display_rows.len()];
        if group == PanelGroup::Advice && !state.showing_all_advice() {
            for slot in shown.iter_mut().skip(MAX_ADVICE) {
                *slot = false;
            }
            if let Some(current) = state.open()
                && let Some(k) = display_rows.iter().position(|members| members.contains(&current))
            {
                shown[k] = true;
            }
        }
        let hidden = shown.iter().filter(|s| !**s).count();
        for (k, members) in display_rows.iter().enumerate() {
            if !shown[k] {
                continue;
            }
            if group == PanelGroup::Spelling {
                push_spelling_entry(&mut entries, &mut y, analysis, members, text);
            } else {
                push_row_entry(
                    &mut entries,
                    &mut y,
                    analysis,
                    state,
                    text,
                    inner_w,
                    members,
                    measure,
                );
            }
        }
        if group == PanelGroup::Advice && hidden > 0 && !state.showing_all_advice() {
            entries.push(Entry {
                y,
                h: MORE_H,
                kind: EntryKind::More { hidden },
            });
            y += MORE_H + ROW_GAP;
        }
    }

    let done: Vec<usize> = (0..analysis.notes.len()).filter(|&i| analysis.note_check(i).is_done()).collect();
    if !done.is_empty() {
        let open = state.is_group_open(PanelGroup::Done);
        y += GROUP_GAP;
        entries.push(Entry {
            y,
            h: GROUP_H,
            kind: EntryKind::Group { group: PanelGroup::Done, count: done.len(), open, fix_all: false },
        });
        y += GROUP_H;
        if open {
            for i in done {
                let members = vec![i];
                push_row_entry(&mut entries, &mut y, analysis, state, text, inner_w, &members, measure);
            }
        }
    }

    let content_h = y + BOTTOM_PAD;
    PanelLayout { entries, content_h }
}

/// Intervallo mostrato nella riga ortografica: per spazio prima della punteggiatura e apostrofo
/// spaziato include la parola attorno, così « ,» si legge «ciao ,» e «' » «l' acqua».
fn spelling_display_range(note: &PromptNote, text: &str) -> Range<usize> {
    let mut start = note.range.start.min(text.len());
    let mut end = note.range.end.min(text.len());
    while start > 0 && !text.is_char_boundary(start) {
        start -= 1;
    }
    while end > start && !text.is_char_boundary(end) {
        end -= 1;
    }
    if matches!(note.family, Family::SpazioPunteggiatura | Family::Apostrofo) {
        let word_char = |c: char| c.is_alphabetic() || c == '\'' || c == '’';
        while start > 0 {
            let prev = text[..start].chars().next_back().unwrap();
            if word_char(prev) {
                start -= prev.len_utf8();
            } else {
                break;
            }
        }
        while end < text.len() {
            let next = text[end..].chars().next().unwrap();
            if word_char(next) {
                end += next.len_utf8();
            } else {
                break;
            }
        }
    }
    start..end
}

fn spelling_word(note: &PromptNote, text: &str) -> String {
    let raw = text.get(spelling_display_range(note, text)).unwrap_or("");
    let word = one_line(raw.trim());
    if word.is_empty() { note_title(note) } else { word }
}

/// Testo di una forma proposta nella riga: fuori dall'intervallo della correzione mostra la
/// parola attorno (per esempio «l' acqua» → «l'acqua»).
fn spelling_choice(note: &PromptNote, text: &str, choice: &str) -> String {
    let range = spelling_display_range(note, text);
    let Some(raw) = text.get(range.clone()) else { return choice.to_string() };
    let rel = (note.range.start - range.start)..(note.range.end - range.start);
    if rel.end <= raw.len() && raw.is_char_boundary(rel.start) && raw.is_char_boundary(rel.end) {
        let mut out = raw.to_string();
        out.replace_range(rel, choice);
        one_line(&out)
    } else {
        choice.to_string()
    }
}

/// Righe del gruppo «Ortografia»: la stessa parola ripetuta (stessa famiglia e stesse lettere
/// senza badare alle maiuscole) diventa una riga sola con il numero.
fn merge_spelling_rows(analysis: &PromptAnalysis, rows: &[Vec<usize>], text: &str) -> Vec<Vec<usize>> {
    let mut out: Vec<(Family, String, Vec<usize>)> = Vec::new();
    for members in rows {
        let Some(&first) = members.first() else { continue };
        let Some(note) = analysis.notes.get(first) else { continue };
        let key = spelling_word(note, text).to_lowercase();
        if !key.is_empty()
            && let Some(slot) = out.iter_mut().find(|(f, k, _)| *f == note.family && *k == key)
        {
            slot.2.extend(members.iter().copied());
            continue;
        }
        out.push((note.family, key, members.clone()));
    }
    out.into_iter().map(|(_, _, members)| members).collect()
}

/// Tutte le note della riga ortografica di `note` (le ripetizioni della stessa parola).
pub(super) fn spelling_members(analysis: &PromptAnalysis, note: usize, text: &str) -> Vec<usize> {
    let Some(n) = analysis.notes.get(note) else { return Vec::new() };
    let key = spelling_word(n, text).to_lowercase();
    if key.is_empty() {
        return vec![note];
    }
    analysis
        .notes
        .iter()
        .enumerate()
        .filter(|(_, m)| m.family == n.family && spelling_word(m, text).to_lowercase() == key)
        .map(|(i, _)| i)
        .collect()
}

fn push_spelling_entry(entries: &mut Vec<Entry>, y: &mut f32, analysis: &PromptAnalysis, members: &[usize], text: &str) {
    let Some(&first) = members.first() else { return };
    let Some(note) = analysis.notes.get(first) else { return };
    entries.push(Entry {
        y: *y,
        h: NOTE_ROW_H,
        kind: EntryKind::Spelling(SpellingRow {
            first,
            members: members.to_vec(),
            word: spelling_word(note, text),
            count: members.len(),
        }),
    });
    *y += NOTE_ROW_H + ROW_GAP;
}

#[allow(clippy::too_many_arguments)]
fn push_row_entry(
    entries: &mut Vec<Entry>,
    y: &mut f32,
    analysis: &PromptAnalysis,
    state: &ReviewPanel,
    text: &str,
    inner_w: f32,
    members: &[usize],
    measure: &dyn Fn(&str, f32, bool) -> f32,
) {
    if let Some(current) = state.open()
        && members.contains(&current)
    {
        let open = build_open(analysis, state, text, current, members, inner_w, measure);
        let h = open.height;
        entries.push(Entry {
            y: *y,
            h,
            kind: EntryKind::Open(open),
        });
        *y += h + CARD_GAP;
        return;
    }
    let Some(&first) = members.first() else { return };
    let Some(note) = analysis.notes.get(first) else { return };
    let mut title = note_title(note);
    if members.len() > 1 {
        title = format!("{title} ×{}", members.len());
    }
    let excerpt = excerpt(note, text);
    let excerpt = if excerpt.is_empty() && !note.title.trim().is_empty() { messages(analysis, members) } else { excerpt };
    let why_lines = if analysis.note_check(first).is_done() {
        Vec::new()
    } else {
        let why_w = (inner_w - CARD_PAD_X - ICON_W - 8.0 - 8.0).max(20.0);
        wrap(note.family.why(lang()), why_w, &|s| measure(s, style::FONT_BODY, false))
    };
    let h = NOTE_ROW_H + why_lines.len() as f32 * WHY_LINE_H;
    entries.push(Entry {
        y: *y,
        h,
        kind: EntryKind::Closed {
            note: first,
            members: members.to_vec(),
            title,
            count: members.len(),
            excerpt,
            why_lines,
        },
    });
    *y += h + ROW_GAP;
}

fn summary_text(analysis: &PromptAnalysis) -> (String, Option<String>) {
    let decide = analysis.decide_count();
    let others = analysis
        .notes
        .iter()
        .enumerate()
        .filter(|(i, n)| {
            !analysis.note_check(*i).is_done()
                && matches!(n.review_meta().group(), Group::Advice | Group::Spelling)
        })
        .count();
    if decide > 0 {
        let title = if decide == 1 {
            fill("{} cosa da decidere prima di inviare", &[&decide.to_string()])
        } else {
            fill("{} cose da decidere prima di inviare", &[&decide.to_string()])
        };
        let subtitle = (others > 0).then(|| tr("Il resto sono consigli: puoi inviare anche così.").to_string());
        (title, subtitle)
    } else {
        let title = tr("Pronto da inviare").to_string();
        let subtitle = if others == 1 {
            Some(fill("Resta {} consiglio, se vuoi.", &[&others.to_string()]))
        } else if others > 0 {
            Some(fill("Restano {} consigli, se vuoi.", &[&others.to_string()]))
        } else {
            Some(tr("Niente da sistemare.").to_string())
        };
        (title, subtitle)
    }
}

fn summary_height(title_lines: &[String], subtitle_lines: &[String]) -> f32 {
    let title = title_lines.len().max(1) as f32 * SUMMARY_TITLE_LINE;
    let sub = subtitle_lines.len() as f32 * SUMMARY_SUB_LINE;
    SUMMARY_TOP + title + sub + SUMMARY_BOTTOM
}

fn note_title(note: &PromptNote) -> String {
    if !note.title.trim().is_empty() {
        return note.title.clone();
    }
    note.message.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("").to_string()
}

fn one_line(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn excerpt(note: &PromptNote, text: &str) -> String {
    text.get(note.range.clone()).map(one_line).unwrap_or_default()
}

/// Per una nota che non sta su una parola del testo, al posto dell'estratto: che cosa dice.
fn messages(analysis: &PromptAnalysis, members: &[usize]) -> String {
    let mut out: Vec<String> = Vec::new();
    for note in members.iter().filter_map(|&i| analysis.notes.get(i)) {
        let line = one_line(&note.message);
        if !out.contains(&line) {
            out.push(line);
        }
    }
    out.join(" ")
}

fn file_parts(link: &FileLink) -> (String, String) {
    let path = link.spot.path.replace('\\', "/");
    let file = path.rsplit('/').next().unwrap_or(&path);
    let name = match link.spot.line {
        Some(line) => format!("{file}:{}", line.saturating_add(1)),
        None => file.to_string(),
    };
    let folder = path.rsplit_once('/').map(|(dir, _)| dir.to_string()).unwrap_or_default();
    let detail = match (folder.is_empty(), link.spot.name.is_empty()) {
        (true, true) => String::new(),
        (true, false) => link.spot.name.clone(),
        (false, true) => folder,
        (false, false) => format!("{folder} · {}", link.spot.name),
    };
    (name, detail)
}

fn suggestion_name(link: &FileLink) -> String {
    if !link.spot.name.is_empty() {
        return link.spot.name.clone();
    }
    file_parts(link).0
}

/// Correzione «prima → dopo»: il tratto nel testo e il suo rimpiazzo quando la nota lo conosce
/// (regola meccanica del lint, oppure il nome proposto da una nota «Usa»).
fn correction_for(analysis: &PromptAnalysis, note: &PromptNote, text: &str) -> Option<(String, String)> {
    let before = one_line(text.get(note.range.clone())?);
    if before.is_empty() {
        return None;
    }
    let after = if let Some(rule) = prompt_card::lint_rule(analysis, note) {
        let suggestion = crate::entity::prompt::fix::suggest(rule.id(), text, note.range.clone(), lang())?;
        suggestion.replacement
    } else if note.choices.is_empty() && note.action.as_deref() == Some(tr("Usa")) {
        let link = note.files.first().and_then(Option::as_ref)?;
        suggestion_name(link)
    } else {
        return None;
    };
    let after = one_line(&after);
    (after != before).then_some((before, after))
}

/// La nota ha voci nel menu «⋯»: «Spegni regola» per il lint e «Aggiungi al dizionario» per
/// una parola sconosciuta dell'ortografia.
pub(super) fn has_note_menu(analysis: &PromptAnalysis, note: &PromptNote) -> bool {
    prompt_card::lint_rule(analysis, note).is_some()
        || (note.family == Family::ParolaSconosciuta && note.secondary_action.is_some())
}

fn layout_buttons(analysis: &PromptAnalysis, note: &PromptNote, index: usize, max_w: f32, measure: &dyn Fn(&str, f32, bool) -> f32) -> (Vec<ButtonLayout>, usize) {
    let mut specs: Vec<(OpenButton, String)> = Vec::new();
    let done = analysis.note_check(index).is_done();
    if !done
        && note.choices.is_empty()
        && let Some(action) = &note.action
    {
        specs.push((OpenButton::Action, action.clone()));
    }
    let label = if done {
        tr("Ripristina").to_string()
    } else {
        tr("Ignora").to_string()
    };
    specs.push((OpenButton::Toggle, label));
    if has_note_menu(analysis, note) {
        specs.push((OpenButton::Menu, "⋯".to_string()));
    }
    let mut out = Vec::new();
    let mut row = 0usize;
    let mut x = 0.0f32;
    for (kind, label) in specs {
        let w = (measure(&label, style::FONT_BODY, false) + 20.0).max(48.0).min(max_w.max(20.0));
        if x > 0.0 && x + w > max_w {
            row += 1;
            x = 0.0;
        }
        out.push(ButtonLayout { kind, label, x, row, w });
        x += w + BTN_GAP;
    }
    let rows = out.last().map_or(0, |b| b.row + 1);
    (out, rows)
}

fn build_open(
    analysis: &PromptAnalysis,
    state: &ReviewPanel,
    text: &str,
    note: usize,
    members: &[usize],
    card_w: f32,
    measure: &dyn Fn(&str, f32, bool) -> f32,
) -> OpenLayout {
    let Some(n) = analysis.notes.get(note) else {
        return OpenLayout {
            note,
            members: members.to_vec(),
            title: String::new(),
            phrases: Vec::new(),
            message_lines: Vec::new(),
            why_lines: Vec::new(),
            correction: None,
            choices: Vec::new(),
            file_link: None,
            preview_k: None,
            buttons: Vec::new(),
            preview_h: 0.0,
            buttons_rows: 0,
            height: OPEN_HEAD_H,
        };
    };
    let body_w = (card_w - CARD_INDENT - CARD_RIGHT_PAD).max(20.0);
    let mut title = note_title(n);
    if members.len() > 1 {
        title = format!("{title} ×{}", members.len());
    }
    let phrases = contrast::layout(analysis, note, text, body_w, &|s| measure(s, style::FONT_BODY, false));
    let message_lines = if n.message.trim().is_empty() {
        Vec::new()
    } else {
        wrap(&n.message, body_w, &|s| measure(s, style::FONT_BODY, false))
    };
    let why_lines = wrap(n.family.why(lang()), body_w, &|s| measure(s, style::FONT_BODY, false));
    let correction = correction_for(analysis, n, text);
    let mut choices = Vec::new();
    if !n.choices.is_empty() {
        let new_w = (measure(tr("Usa"), style::FONT_BODY, false) + 20.0).max(48.0);
        let max_name = (body_w - new_w - 12.0).max(20.0);
        for k in 0..n.choices.len() {
            let (name, detail, link) = match n.files.get(k).and_then(Option::as_ref) {
                Some(link) => {
                    let (name, detail) = file_parts(link);
                    (elide(&name, max_name, &|s| measure(s, style::FONT_BODY, false)), detail, true)
                }
                None => (
                    elide(&n.choices[k], max_name, &|s| measure(s, style::FONT_BODY, false)),
                    String::new(),
                    false,
                ),
            };
            choices.push(ChoiceLayout { k, name, detail, link });
        }
    }
    let file_link = if n.choices.is_empty() {
        n.files
            .first()
            .and_then(Option::as_ref)
            .map(|link| elide(&link.label, body_w, &|s| measure(s, style::FONT_BODY, false)))
    } else {
        None
    };
    let preview_k = state.focus_file_index(n);
    let preview_h = if preview_k.is_some() {
        LINES as f32 * CODE_LH + 2.0 * CODE_PAD
    } else {
        0.0
    };
    let (buttons, buttons_rows) = layout_buttons(analysis, n, note, body_w, measure);
    let mut height = OPEN_HEAD_H + contrast::height(&phrases);
    if !message_lines.is_empty() {
        height += message_lines.len() as f32 * BODY_LINE_H + SECTION_GAP;
    }
    height += WHY_LINE_H + why_lines.len() as f32 * BODY_LINE_H + SECTION_GAP;
    if correction.is_some() {
        height += PROP_H + SECTION_GAP;
    }
    if !choices.is_empty() {
        height += choices.len() as f32 * (CHOICE_H + CHOICE_GAP);
    }
    if file_link.is_some() {
        height += FILE_LINK_H + 4.0;
    }
    if preview_k.is_some() {
        height += preview_h + SECTION_GAP;
    }
    if buttons_rows > 0 {
        height += buttons_rows as f32 * OPEN_BTN_H + buttons_rows.saturating_sub(1) as f32 * BTN_GAP + SECTION_GAP;
    }
    height += 10.0;
    OpenLayout {
        note,
        members: members.to_vec(),
        title,
        phrases,
        message_lines,
        why_lines,
        correction,
        choices,
        file_link,
        preview_k,
        buttons,
        preview_h,
        buttons_rows,
        height,
    }
}

fn elide(text: &str, max_w: f32, measure: &dyn Fn(&str) -> f32) -> String {
    if measure(text) <= max_w {
        return text.to_string();
    }
    let mut out = text.to_string();
    while out.chars().count() > 1 && measure(&out) > max_w {
        let mut chars: Vec<char> = out.chars().collect();
        chars.pop();
        out = chars.into_iter().collect();
    }
    out
}

/// Ordine delle note del pannello (non ignorate, senza i consigli coperti e nell'ordine delle
/// righe unite), per `Alt+Su`, `Alt+Giù` e l'avanzamento dopo «Applica»/«Usa».
pub(super) fn review_order(analysis: &PromptAnalysis) -> Vec<usize> {
    let mut original = Vec::new();
    let mut metas = Vec::new();
    for (i, note) in analysis.notes.iter().enumerate() {
        if analysis.note_check(i).is_done() {
            continue;
        }
        original.push(i);
        metas.push(note.review_meta());
    }
    let arrangement = review::arrange(&metas);
    arrangement
        .rows
        .iter()
        .flat_map(|r| r.indices.iter().map(|&p| original[p]))
        .collect()
}

/// Prima nota dell'ordine del pannello che viene dopo `anchor` (uscita da «Applica»/«Usa»).
pub(super) fn next_note_after(analysis: &PromptAnalysis, anchor: &Meta) -> Option<usize> {
    let mut original = Vec::new();
    let mut metas = Vec::new();
    for (i, note) in analysis.notes.iter().enumerate() {
        if analysis.note_check(i).is_done() {
            continue;
        }
        original.push(i);
        metas.push(note.review_meta());
    }
    let arrangement = review::arrange(&metas);
    arrangement
        .rows
        .iter()
        .flat_map(|r| r.indices.iter().copied())
        .find(|&pos| review::compare(&metas[pos], anchor) == Ordering::Greater)
        .map(|pos| original[pos])
}

/// Righe della stessa famiglia unite in una sola riga (per «Verbo vago ×3»); vuoto se la nota
/// non sta in una riga.
pub(super) fn row_members(analysis: &PromptAnalysis, note: usize) -> Vec<usize> {
    if analysis.notes.get(note).is_none() {
        return Vec::new();
    }
    let mut original = Vec::new();
    let mut metas = Vec::new();
    for (i, n) in analysis.notes.iter().enumerate() {
        if analysis.note_check(i).is_done() {
            continue;
        }
        original.push(i);
        metas.push(n.review_meta());
    }
    let Some(pos) = original.iter().position(|&i| i == note) else { return Vec::new() };
    let arrangement = review::arrange(&metas);
    arrangement
        .rows
        .iter()
        .find(|r| r.indices.contains(&pos))
        .map(|r| r.indices.iter().map(|&k| original[k]).collect())
        .unwrap_or_default()
}

struct RowStyle {
    glyph: char,
    color: u32,
}

fn note_style(t: &Theme, note: &PromptNote) -> RowStyle {
    let meta = note.review_meta();
    let tone = MarkTone::of(t);
    match meta.group() {
        Group::Decide => {
            let risk = matches!(note.family, Family::OperazioneRischiosa);
            RowStyle {
                glyph: glyph::WARNING,
                color: if risk { tone.risk } else { tone.decide },
            }
        }
        Group::Advice => RowStyle { glyph: glyph::LIGHTBULB, color: tone.advice },
        Group::Spelling => RowStyle { glyph: glyph::FONT, color: tone.spelling },
        Group::Info => RowStyle { glyph: glyph::INFO, color: t.muted },
    }
}

/// Disegna la scheda «Revisione» in `r` e registra le zone cliccabili.
pub(super) fn draw(pv: &mut PromptView, d: &mut Draw, t: &Theme, et: &Theme, r: Rect, hover: Option<(f32, f32)>) {
    let o = tones(t);
    d.fill(r.x, r.y, r.w, r.h, hex(o.chrome));
    pv.review.hover_rects.clear();
    if r.w <= 0.0 || r.h <= 0.0 {
        return;
    }
    // Il mouse sulle schede o sulla barra delle azioni non illumina la riga che ci scorre sotto.
    let hover = hover.filter(|&(x, y)| r.contains(x, y));
    let (first_hit, first_tip) = (pv.hits.len(), pv.note_tips.len());
    let measure = |s: &str, size: f32, bold: bool| d.r.ui_text_width_as(s, size, bold);
    let layout = build_layout(&pv.analysis, &pv.review, &pv.last_text, r.w, &measure);
    let max_scroll = (layout.content_h - r.h).max(0.0);
    pv.review.max_scroll = max_scroll;
    pv.review.scroll = pv.review.scroll.clamp(0.0, max_scroll);
    if let Some(target) = pv.review.pending_reveal.take()
        && let Some(entry) = entry_for_note(&layout, target)
    {
        let top = entry.y;
        let bottom = entry.y + entry.h;
        let cur = pv.review.scroll;
        let want = if top < cur {
            top
        } else if bottom > cur + r.h {
            bottom - r.h
        } else {
            cur
        };
        pv.review.scroll = want.clamp(0.0, max_scroll);
    }
    d.push_clip(r.x, r.y, r.w, r.h);
    let scroll = pv.review.scroll;
    for entry in &layout.entries {
        let y = r.y + entry.y - scroll;
        if y + entry.h <= r.y || y >= r.y + r.h {
            continue;
        }
        match &entry.kind {
            EntryKind::Summary { title_lines, subtitle_lines } => draw_summary(d, t, r, y, title_lines, subtitle_lines),
            EntryKind::Group { group, count, open, fix_all } => {
                draw_group(pv, d, t, r, y, *group, *count, *open, *fix_all, hover)
            }
            EntryKind::Closed { note, members, title, excerpt, why_lines, .. } => {
                draw_closed(pv, d, t, Rect::new(r.x + PAD, y, (r.w - 2.0 * PAD).max(0.0), entry.h), *note, members, title, excerpt, why_lines, hover)
            }
            EntryKind::Open(open) => draw_open(pv, d, t, et, r, y, open, hover),
            EntryKind::Spelling(row) => draw_spelling(pv, d, t, r, y, row, hover),
            EntryKind::More { hidden } => draw_more(pv, d, t, r, y, *hidden, hover),
        }
    }
    clip_to_view(pv, first_hit, first_tip, r);
    if max_scroll > 0.0 {
        let th = (r.h * r.h / layout.content_h.max(r.h)).max(18.0).min(r.h);
        let ty = r.y + (r.h - th) * scroll / max_scroll;
        crate::boundary::ui::widgets::thin_thumb(d, t, r.x + r.w - 2.0, ty, th);
    }
    d.pop_clip();
}

/// Righe e pulsanti del pannello rispondono al mouse (click, hover, suggerimenti) solo nella parte
/// a vista in `r`: quella che scorre sotto le schede o oltre il bordo in basso si scarta.
fn clip_to_view(pv: &mut PromptView, first_hit: usize, first_tip: usize, r: Rect) {
    clip_areas(&mut pv.hits, first_hit, r);
    clip_areas(&mut pv.note_tips, first_tip, r);
    clip_areas(&mut pv.review.hover_rects, 0, r);
}

fn draw_summary(d: &mut Draw, t: &Theme, r: Rect, y: f32, title_lines: &[String], subtitle_lines: &[String]) {
    let x = r.x + PAD + 2.0;
    let w = (r.w - 2.0 * PAD - 4.0).max(0.0);
    let mut ly = y + SUMMARY_TOP;
    for line in title_lines {
        d.ui_text_sized(line, x, ly, w + 4.0, SUMMARY_TITLE_LINE, hex(t.fg), style::FONT_TITLE, true);
        ly += SUMMARY_TITLE_LINE;
    }
    for line in subtitle_lines {
        d.ui_text_sized(line, x, ly, w + 4.0, SUMMARY_SUB_LINE, hex(crate::entity::style::secondary(t)), style::FONT_BODY, false);
        ly += SUMMARY_SUB_LINE;
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_group(
    pv: &mut PromptView,
    d: &mut Draw,
    t: &Theme,
    r: Rect,
    y: f32,
    group: PanelGroup,
    count: usize,
    open: bool,
    fix_all: bool,
    hover: Option<(f32, f32)>,
) {
    let rect = Rect::new(r.x + PAD, y, (r.w - 2.0 * PAD).max(0.0), GROUP_H);
    let hov = hover.is_some_and(|(x, hy)| rect.contains(x, hy));
    d.fill_hover(hov, rect.x, rect.y, rect.w, rect.h, style::RADIUS_CONTROL, hex(tones(t).hover_chrome));
    pv.hits.push((Hit::ReviewGroup(group), rect));
    let fg = if hov { t.fg } else { crate::entity::style::secondary(t) };
    let arrow = Rect::new(rect.x + 8.0, rect.y, 10.0, rect.h);
    widgets::tree_arrow(d, arrow, open, 8.0, hex(fg));
    let label = group.label();
    let lx = rect.x + 26.0;
    let mut right = rect.x + rect.w;
    if fix_all {
        let label = tr("Correggi tutte");
        let bw = (d.r.ui_text_width_as(label, style::FONT_BODY, false) + 20.0).max(48.0).min((rect.w * 0.5).max(48.0));
        let br = Rect::new(right - bw - 4.0, rect.y + (rect.h - 22.0) / 2.0, bw, 22.0);
        let bh = hover.is_some_and(|(x, hy)| br.contains(x, hy));
        widgets::draw_button(d, t, br, label, Style::Normal, true, bh, false);
        pv.hits.push((Hit::ReviewFixAll, br));
        right = br.x - 6.0;
    }
    d.push_clip(lx, rect.y, (right - lx).max(0.0), rect.h);
    d.ui_text_sized(label, lx, style::center_y(rect.y, rect.h, 18.0), (right - lx).max(0.0), 16.0, hex(fg), style::FONT_BODY, false);
    let lw = d.r.ui_text_width_as(label, style::FONT_BODY, false);
    let cx = (lx + lw + 8.0).min(right);
    d.ui_text_sized(&count.to_string(), cx, style::center_y(rect.y, rect.h, 18.0), (right - cx).max(0.0), 16.0, hex(crate::entity::style::secondary(t)), style::FONT_SMALL, false);
    d.pop_clip();
}

#[allow(clippy::too_many_arguments)]
fn draw_closed(
    pv: &mut PromptView,
    d: &mut Draw,
    t: &Theme,
    rect: Rect,
    note: usize,
    members: &[usize],
    title: &str,
    excerpt: &str,
    why_lines: &[String],
    hover: Option<(f32, f32)>,
) {
    let hov = hover.is_some_and(|(x, hy)| rect.contains(x, hy));
    let linked = pv.review.hover_note().is_some_and(|h| h == note || members.contains(&h));
    let bg = if linked { tones(t).selected } else { tones(t).hover_chrome };
    d.fill_hover(hov || linked, rect.x, rect.y, rect.w, rect.h, style::RADIUS_CONTROL, hex(bg));
    pv.review.record_hover_rect(note, rect);
    // La riga apre la nota; il pulsante rapido, registrato dopo, vince quando il mouse � sopra.
    pv.hits.push((Hit::ReviewOpen(note), rect));
    let Some(n) = pv.analysis.notes.get(note) else { return };
    let done = pv.analysis.note_check(note).is_done();
    let st = note_style(t, n);
    let icon_rect = Rect::new(rect.x + CARD_PAD_X, rect.y, ICON_W, NOTE_ROW_H);
    widgets::icon(d, st.glyph, icon_rect, Size::Header, hex(st.color));
    let text_x = icon_rect.x + ICON_W + 8.0;
    let mut right = rect.x + rect.w - 8.0;
    let why_w = (right - text_x).max(0.0) + 4.0;
    for (k, line) in why_lines.iter().enumerate() {
        let ly = rect.y + NOTE_ROW_H - WHY_RAISE + k as f32 * WHY_LINE_H;
        d.ui_text_sized(line, text_x, ly, why_w, WHY_LINE_H + 1.0, hex(crate::entity::style::secondary(t)), style::FONT_BODY, false);
    }
    if let Some(action) = quick_action(pv, note)
        && hov
    {
        let bw = (d.r.ui_text_width(&action) + 20.0).max(48.0).min((rect.w * 0.5).max(48.0));
        let br = Rect::new(right - bw, rect.y + (NOTE_ROW_H - 22.0) / 2.0, bw, 22.0);
        let bh = hover.is_some_and(|(x, hy)| br.contains(x, hy));
        widgets::draw_button(d, t, br, &action, Style::Normal, true, bh, false);
        if done {
            pv.hits.push((Hit::NoteCheck(note), br));
        } else {
            pv.hits.push((Hit::Note(note), br));
        }
        right = br.x - 6.0;
    }
    let title_w = d.r.ui_text_width_as(title, style::FONT_BODY, false).min((right - text_x).max(0.0));
    let fg = if done { crate::entity::style::secondary(t) } else { t.fg };
    d.push_clip(text_x, rect.y, (right - text_x).max(0.0), NOTE_ROW_H);
    d.ui_text_sized(title, text_x, style::center_y(rect.y, NOTE_ROW_H, 18.0), title_w + 4.0, 16.0, hex(fg), style::FONT_BODY, false);
    let ex_x = text_x + title_w + 8.0;
    if ex_x < right && !excerpt.is_empty() {
        d.ui_text_sized(excerpt, ex_x, style::center_y(rect.y, NOTE_ROW_H, 18.0), (right - ex_x).max(0.0), 16.0, hex(crate::entity::style::secondary(t)), style::FONT_BODY, false);
    }
    d.pop_clip();
    for &i in members.iter().take(1) {
        pv.note_tips.push((i, Rect::new(text_x, rect.y, (right - text_x).max(0.0), rect.h)));
    }
}

fn quick_action(pv: &PromptView, note: usize) -> Option<String> {
    let n = pv.analysis.notes.get(note)?;
    if pv.analysis.note_check(note).is_done() {
        return Some(tr("Ripristina").to_string());
    }
    if !n.choices.is_empty() {
        return None;
    }
    n.action.clone()
}

/// Una riga del gruppo «Ortografia»: parola, freccia, forme proposte (la prima in evidenza),
/// «Ignora» e «Aggiungi al dizionario». Senza forme proposte restano parola, «Ignora» e
/// dizionario.
#[allow(clippy::too_many_arguments)]
fn draw_spelling(
    pv: &mut PromptView,
    d: &mut Draw,
    t: &Theme,
    r: Rect,
    y: f32,
    row: &SpellingRow,
    hover: Option<(f32, f32)>,
) {
    let rect = Rect::new(r.x + PAD, y, (r.w - 2.0 * PAD).max(0.0), NOTE_ROW_H);
    let hov = hover.is_some_and(|(x, hy)| rect.contains(x, hy));
    d.fill_hover(hov, rect.x, rect.y, rect.w, rect.h, style::RADIUS_CONTROL, hex(tones(t).hover_chrome));
    let Some(note) = pv.analysis.notes.get(row.first).cloned() else { return };
    let st = note_style(t, &note);
    let icon_rect = Rect::new(rect.x + CARD_PAD_X, rect.y, ICON_W, rect.h);
    widgets::icon(d, st.glyph, icon_rect, Size::Header, hex(st.color));
    let text_x = icon_rect.x + ICON_W + 8.0;
    let btn_y = rect.y + (NOTE_ROW_H - 22.0) / 2.0;
    let mut right = rect.x + rect.w - 6.0;
    if note.secondary_action.is_some() {
        let br = Rect::new(right - 24.0, btn_y, 24.0, 22.0);
        let bh = hover.is_some_and(|(x, hy)| br.contains(x, hy));
        widgets::draw_button(d, t, br, "", Style::Normal, true, bh, false);
        widgets::icon(d, glyph::ADD, Rect::new(br.x + 6.0, br.y, 12.0, br.h), Size::Column, hex(if bh { t.fg } else { t.muted }));
        pv.hits.push((Hit::SpellAdd(row.first), br));
        right = br.x - 4.0;
    }
    if let Some(label) = &note.action {
        let bw = (d.r.ui_text_width_as(label, style::FONT_BODY, false) + 16.0)
            .max(44.0)
            .min((rect.w * 0.35).max(44.0));
        let br = Rect::new(right - bw, btn_y, bw, 22.0);
        let bh = hover.is_some_and(|(x, hy)| br.contains(x, hy));
        widgets::draw_button(d, t, br, label, Style::Normal, true, bh, false);
        pv.hits.push((Hit::Note(row.first), br));
        right = br.x - 6.0;
    }
    let min_left = text_x + 44.0;
    let mut suggestions: Vec<(usize, Rect, String)> = Vec::new();
    if !note.choices.is_empty() && right > min_left {
        let available = (right - min_left - 4.0).max(0.0);
        let n = note.choices.len();
        let gap = 4.0;
        let cap = ((available - gap * n.saturating_sub(1) as f32) / n as f32).max(24.0);
        let mut x = right;
        for (k, choice) in note.choices.iter().enumerate().rev() {
            let label = spelling_choice(&note, pv.last_text.as_str(), choice);
            let natural = (d.r.ui_text_width_as(&label, style::FONT_BODY, false) + 14.0).max(36.0);
            let w = natural.min(cap);
            x -= w;
            let elided = elide(&label, (w - 10.0).max(8.0), &|s| d.r.ui_text_width_as(s, style::FONT_BODY, false));
            suggestions.push((k, Rect::new(x, btn_y, w, 22.0), elided));
            x -= gap;
        }
        suggestions.reverse();
        if let Some((_, first, _)) = suggestions.first() {
            right = first.x - 4.0;
        }
    }
    let word = if row.count > 1 { format!("{} ×{}", row.word, row.count) } else { row.word.clone() };
    let arrow_w = d.r.ui_text_width_as("→", style::FONT_BODY, false);
    let word_max = (right - text_x - arrow_w - 4.0).max(0.0);
    let word_shown = elide(&word, word_max, &|s| d.r.ui_text_width_as(s, style::FONT_BODY, false));
    d.push_clip(text_x, rect.y, (right - text_x).max(0.0), rect.h);
    let ty = style::center_y(rect.y, rect.h, 18.0);
    d.ui_text_sized(&word_shown, text_x, ty, word_max + 4.0, 16.0, hex(t.fg), style::FONT_BODY, false);
    if !note.choices.is_empty() {
        let ww = d.r.ui_text_width_as(&word_shown, style::FONT_BODY, false);
        let ax = (text_x + ww + 4.0).min(right);
        d.ui_text_sized("→", ax, ty, (right - ax).max(0.0), 16.0, hex(crate::entity::style::secondary(t)), style::FONT_BODY, false);
    }
    d.pop_clip();
    for (k, br, label) in &suggestions {
        let bh = hover.is_some_and(|(x, hy)| br.contains(x, hy));
        let style = if *k == 0 { Style::Primary } else { Style::Normal };
        widgets::draw_button(d, t, *br, label, style, true, bh, false);
        pv.hits.push((Hit::SpellFix(row.first, *k), *br));
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_more(pv: &mut PromptView, d: &mut Draw, t: &Theme, r: Rect, y: f32, hidden: usize, hover: Option<(f32, f32)>) {
    let rect = Rect::new(r.x + PAD, y, (r.w - 2.0 * PAD).max(0.0), MORE_H);
    let hov = hover.is_some_and(|(x, hy)| rect.contains(x, hy));
    d.fill_hover(hov, rect.x, rect.y, rect.w, rect.h, style::RADIUS_CONTROL, hex(tones(t).hover_chrome));
    let label = if hidden == 1 {
        tr("Mostra un altro").to_string()
    } else {
        fill("Mostra altri {}", &[&hidden.to_string()])
    };
    let fg = if hov { t.fg } else { crate::entity::style::secondary(t) };
    d.ui_text_sized(&label, rect.x + CARD_INDENT, style::center_y(rect.y, rect.h, 18.0), (rect.w - CARD_INDENT - 4.0).max(0.0), 16.0, hex(fg), style::FONT_BODY, false);
    pv.hits.push((Hit::ReviewMore, rect));
    let _ = pv;
}

#[allow(clippy::too_many_arguments)]
fn draw_open(
    pv: &mut PromptView,
    d: &mut Draw,
    t: &Theme,
    et: &Theme,
    r: Rect,
    y: f32,
    open: &OpenLayout,
    hover: Option<(f32, f32)>,
) {
    let o = tones(t);
    let card = Rect::new(r.x + PAD, y, (r.w - 2.0 * PAD).max(0.0), open.height);
    let linked = pv.review.hover_note().is_some_and(|h| h == open.note || open.members.contains(&h));
    d.fill_round(card.x, card.y, card.w, card.h, crate::entity::style::RADIUS_POPUP, hex(o.raised));
    d.outline_round(card.x, card.y, card.w, card.h, crate::entity::style::RADIUS_POPUP, hex(if linked { t.accent } else { o.border_strong }), if linked { 1.5 } else { 1.0 });
    pv.review.record_hover_rect(open.note, card);
    d.fill_round(card.x + 1.0, card.y + 6.0, 3.0, (card.h - 12.0).max(0.0), 1.5, hex(t.accent));
    let Some(note) = pv.analysis.notes.get(open.note) else { return };
    let st = note_style(t, note);
    let files = note.files.clone();
    let head = Rect::new(card.x, card.y, card.w, OPEN_HEAD_H);
    let icon_rect = Rect::new(card.x + 12.0, card.y, ICON_W, OPEN_HEAD_H);
    widgets::icon(d, st.glyph, icon_rect, Size::Header, hex(st.color));
    let title_x = icon_rect.x + ICON_W + 8.0;
    d.push_clip(title_x, card.y, (card.x + card.w - title_x - 8.0).max(0.0), OPEN_HEAD_H);
    d.ui_text_sized(&open.title, title_x, style::center_y(card.y, OPEN_HEAD_H, 18.0), (card.x + card.w - title_x).max(0.0), 16.0, hex(t.fg), style::FONT_BODY, true);
    d.pop_clip();
    pv.hits.push((Hit::ReviewOpen(open.note), head));

    let body_x = card.x + CARD_INDENT;
    let body_w = (card.w - CARD_INDENT - CARD_RIGHT_PAD).max(20.0);
    let mut cy = card.y + OPEN_HEAD_H;
    let area = Rect::new(body_x, cy, body_w, contrast::height(&open.phrases));
    contrast::draw(pv, d, t, area, open.note, &open.phrases, st.color, hover);
    cy += area.h;
    for line in &open.message_lines {
        d.ui_text_sized(line, body_x, cy, body_w + 4.0, BODY_LINE_H, hex(t.fg), style::FONT_BODY, false);
        cy += BODY_LINE_H;
    }
    if !open.message_lines.is_empty() {
        cy += SECTION_GAP;
    }
    d.ui_text_sized(tr("Perché"), body_x, cy, body_w, WHY_LINE_H, hex(crate::entity::style::secondary(t)), style::FONT_SMALL, true);
    cy += WHY_LINE_H;
    for line in &open.why_lines {
        d.ui_text_sized(line, body_x, cy, body_w + 4.0, BODY_LINE_H, hex(t.fg), style::FONT_BODY, false);
        cy += BODY_LINE_H;
    }
    cy += SECTION_GAP;
    if let Some((before, after)) = &open.correction {
        let box_r = Rect::new(body_x, cy, body_w, PROP_H);
        d.fill_round(box_r.x, box_r.y, box_r.w, box_r.h, style::RADIUS_CONTROL, hex(t.bg));
        d.outline_round(box_r.x, box_r.y, box_r.w, box_r.h, style::RADIUS_CONTROL, hex(o.border), 1.0);
        d.push_clip(box_r.x + CARD_PAD_X, box_r.y, (box_r.w - 2.0 * CARD_PAD_X).max(0.0), box_r.h);
        let ty = style::center_y(box_r.y, box_r.h, 18.0);
        let mut x = box_r.x + CARD_PAD_X;
        d.ui_text_sized(before, x, ty, body_w, 16.0, hex(t.err), style::FONT_BODY, false);
        x += d.r.ui_text_width_as(before, style::FONT_BODY, false);
        let arrow = " → ";
        d.ui_text_sized(arrow, x, ty, 24.0, 16.0, hex(crate::entity::style::secondary(t)), style::FONT_BODY, false);
        x += d.r.ui_text_width_as(arrow, style::FONT_BODY, false);
        if after.is_empty() {
            let removed = tr("(tolto)");
            d.ui_text_sized(removed, x, ty, 80.0, 16.0, hex(crate::entity::style::secondary(t)), style::FONT_BODY, false);
        } else {
            d.ui_text_sized(after, x, ty, (box_r.x + box_r.w - x).max(0.0), 16.0, hex(t.ok), style::FONT_BODY, false);
        }
        d.pop_clip();
        cy += PROP_H + SECTION_GAP;
    }
    let usa = tr("Usa");
    let usa_w = (d.r.ui_text_width_as(usa, style::FONT_BODY, false) + 20.0).max(48.0);
    for choice in &open.choices {
        let row = Rect::new(body_x, cy, body_w, CHOICE_H);
        let row_hov = hover.is_some_and(|(x, hy)| row.contains(x, hy));
        d.fill_hover(row_hov, row.x, row.y, row.w, row.h, style::RADIUS_CONTROL, hex(o.hover_raised));
        let btn = Rect::new(row.x + row.w - usa_w, row.y + (CHOICE_H - 24.0) / 2.0, usa_w, 24.0);
        let btn_hov = hover.is_some_and(|(x, hy)| btn.contains(x, hy));
        let text_w = (btn.x - row.x - 8.0).max(0.0);
        let name_color = if choice.link { t.accent } else { t.fg };
        if choice.detail.is_empty() {
            d.ui_text_sized(&choice.name, row.x, style::center_y(row.y, row.h, 18.0), text_w + 4.0, 16.0, hex(name_color), style::FONT_BODY, false);
        } else {
            d.ui_text_sized(&choice.name, row.x, row.y + 4.0, text_w + 4.0, 18.0, hex(name_color), style::FONT_BODY, false);
            d.ui_text_sized(&choice.detail, row.x, row.y + 20.0, text_w + 4.0, 16.0, hex(crate::entity::style::secondary(t)), style::FONT_SMALL, false);
        }
        widgets::draw_button(d, t, btn, usa, Style::Normal, true, btn_hov, false);
        pv.hits.push((Hit::NoteChoice(open.note, choice.k), btn));
        if choice.link {
            pv.hits.push((Hit::NoteFile(open.note, choice.k), Rect::new(row.x, row.y, text_w, row.h)));
        }
        if row_hov {
            pv.review.preview_focus = Some((open.note, choice.k));
        }
        cy += CHOICE_H + CHOICE_GAP;
    }
    if let Some(label) = &open.file_link {
        let row = Rect::new(body_x, cy, body_w, FILE_LINK_H);
        let link = files.first().and_then(Option::as_ref);
        let hov = hover.is_some_and(|(x, hy)| row.contains(x, hy));
        d.ui_text_sized(label, row.x, style::center_y(row.y, row.h, 18.0), row.w + 4.0, 16.0, hex(t.accent), style::FONT_BODY, false);
        if hov {
            d.fill(row.x, row.y + row.h - 2.0, d.r.ui_text_width_as(label, style::FONT_BODY, false), 1.0, hex(t.accent));
        }
        if link.is_some() {
            pv.hits.push((Hit::NoteFile(open.note, 0), row));
        }
        cy += FILE_LINK_H + 4.0;
    }
    if let Some(k) = open.preview_k
        && let Some(link) = files.get(k).and_then(Option::as_ref)
    {
        let area = Rect::new(body_x, cy, body_w, open.preview_h);
        d.fill_round(area.x, area.y, area.w, area.h, crate::entity::style::RADIUS_CONTROL, hex(o.hover_chrome));
        if let Some(p) = pv.review.preview(&link.spot).cloned() {
            prompt_card::draw_code(d, t, et, area, &p);
        }
        cy += open.preview_h + SECTION_GAP;
    }
    for button in &open.buttons {
        let br = Rect::new(
            body_x + button.x,
            cy + button.row as f32 * (OPEN_BTN_H + BTN_GAP),
            button.w,
            OPEN_BTN_H,
        );
        let hov = hover.is_some_and(|(x, hy)| br.contains(x, hy));
        let kind = match button.kind {
            OpenButton::Action => Style::Primary,
            OpenButton::Toggle | OpenButton::Menu => Style::Normal,
        };
        widgets::draw_button(d, t, br, &button.label, kind, true, hov, false);
        let hit = match button.kind {
            OpenButton::Action => Hit::Note(open.note),
            OpenButton::Toggle => Hit::NoteCheck(open.note),
            OpenButton::Menu => Hit::NoteMenu(open.note),
        };
        pv.hits.push((hit, br));
    }
}

// ---------- azioni della vista sulla scheda ----------

impl PromptView {
    /// Click su una riga di nota: apre la nota; riclic sulla stessa la chiude; su una riga unita
    /// passa all'esemplare successivo della stessa famiglia.
    pub(super) fn open_review_row(&mut self, note: usize) {
        if self.analysis.note_check(note).is_done() {
            if self.review.open() == Some(note) {
                self.set_review_open(None);
            } else {
                self.set_review_open(Some(note));
            }
            return;
        }
        if let Some(current) = self.review.open() {
            let members = row_members(&self.analysis, current);
            if members.len() > 1 && members.contains(&note) {
                let pos = members.iter().position(|&i| i == current).unwrap_or(0);
                let next = members[(pos + 1) % members.len()];
                self.set_review_open(Some(next));
                return;
            }
            if current == note {
                self.set_review_open(None);
                return;
            }
        }
        self.set_review_open(Some(note));
    }

    /// Apre (o chiude) la nota `note` nella scheda «Revisione», tenendo cursor e gruppo allineati.
    pub(super) fn set_review_open(&mut self, note: Option<usize>) {
        let group = note.and_then(|i| {
            let n = self.analysis.notes.get(i)?;
            Some(if self.analysis.note_check(i).is_done() {
                PanelGroup::Done
            } else {
                PanelGroup::from_group(n.review_meta().group())
            })
        });
        self.review.set_open(note);
        self.note_cursor = note;
        if let Some(group) = group {
            self.review.ensure_group(group);
        }
    }

    /// Come [`Self::set_review_open`] ma guarda `analysis`, quella che sta per sostituire le note
    /// correnti (usato durante una nuova analisi).
    pub(super) fn set_review_open_from(&mut self, note: Option<usize>, analysis: &PromptAnalysis) {
        let group = note.and_then(|i| {
            let n = analysis.notes.get(i)?;
            Some(if analysis.note_check(i).is_done() {
                PanelGroup::Done
            } else {
                PanelGroup::from_group(n.review_meta().group())
            })
        });
        self.review.set_open(note);
        self.note_cursor = note;
        if let Some(group) = group {
            self.review.ensure_group(group);
        }
    }

    /// Dopo aver risolto la nota `anchor`, apre la successiva nell'ordine del pannello solo se il
    /// suo gruppo è già aperto: con un gruppo chiuso (per esempio «Consigli») non lo apre da sé.
    pub(super) fn advance_review_after(&mut self, anchor: &Meta, new: &PromptAnalysis) {
        let target = next_note_after(new, anchor).filter(|&i| {
            new.notes.get(i).is_some_and(|n| {
                let group = if new.note_check(i).is_done() {
                    PanelGroup::Done
                } else {
                    PanelGroup::from_group(n.review_meta().group())
                };
                self.review.is_group_open(group)
            })
        });
        match target {
            Some(i) => {
                self.set_review_open_from(Some(i), new);
                self.review.request_reveal(i);
            }
            None => self.set_review_open_from(None, new),
        }
    }

    pub(super) fn toggle_review_group(&mut self, group: PanelGroup) {
        self.review.toggle_group(group);
    }

    /// Segna che la nota `i` è stata appena risolta: alla prossima analisi si apre la successiva
    /// nell'ordine del pannello.
    pub(super) fn mark_review_advance(&mut self, i: usize) {
        if let Some(meta) = self.analysis.notes.get(i).map(PromptNote::review_meta) {
            self.review.mark_advance(meta);
        }
    }

    pub(super) fn review_open_index(&self) -> Option<usize> {
        self.review.open()
    }

    pub(super) fn review_scroll_by(&mut self, delta: f32) {
        self.review.scroll_by(delta);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::layout::Tab;
    use crate::boundary::ui::explorer::prompt_view::{ContrastRef, LintRef, NoteSeverity, PromptClick, PromptOut, PromptTransform};
    use crate::entity::prompt::lint::RuleId;

    fn measure(s: &str, _size: f32, _bold: bool) -> f32 {
        s.chars().count() as f32 * 8.0
    }

    fn note(title: &str, family: Family, severity: NoteSeverity, start: usize) -> PromptNote {
        PromptNote {
            range: start..start + 5,
            title: title.into(),
            message: "motivo della nota".into(),
            severity,
            family,
            action: None,
            secondary_action: None,
            choices: Vec::new(),
            files: Vec::new(),
        }
    }

    fn analysis_with(notes: Vec<PromptNote>) -> PromptAnalysis {
        PromptAnalysis {
            notes,
            transforms: Vec::<PromptTransform>::new(),
            ..Default::default()
        }
    }

    fn build(pv: &PromptView, width: f32) -> PanelLayout {
        build_layout(&pv.analysis, &pv.review, &pv.last_text, width, &measure)
    }

    fn text(n: usize) -> String {
        (0..n).map(|i| format!("parola{i:02} ")).collect()
    }

    #[test]
    fn summary_groups_and_closed_row_height() {
        let notes = vec![
            note("Quale file intendi?", Family::FileRiferimento, NoteSeverity::Warning, 0),
            note("File non salvato", Family::FileNonSalvato, NoteSeverity::Warning, 20),
            note("Manca la verifica", Family::VerificaAssente, NoteSeverity::Suggestion, 40),
            note("Enfasi", Family::Enfasi, NoteSeverity::Suggestion, 50),
            note("Verbo vago", Family::VerbiVaghi, NoteSeverity::Suggestion, 60),
            note("Forma della risposta", Family::FormaRisposta, NoteSeverity::Suggestion, 70),
            note("Negazioni", Family::Negazioni, NoteSeverity::Suggestion, 80),
            note("Richieste sparse", Family::RichiesteSparse, NoteSeverity::Suggestion, 90),
            note("Materiale non delimitato", Family::MaterialeNonDelimitato, NoteSeverity::Suggestion, 100),
            note("Formule a vuoto", Family::FormuleAVuoto, NoteSeverity::Suggestion, 110),
            note("Parola sconosciuta", Family::ParolaSconosciuta, NoteSeverity::Suggestion, 120),
            note("{{branch}}", Family::Variabile, NoteSeverity::Info, 130),
        ];
        let mut pv = PromptView::new();
        pv.analysis = analysis_with(notes);
        pv.last_text = text(200);
        let layout = build(&pv, 400.0);
        let EntryKind::Summary { title_lines, .. } = &layout.entries[0].kind else {
            panic!("riepilogo in cima");
        };
        assert_eq!(title_lines.join(" "), "2 cose da decidere prima di inviare");
        let groups: Vec<(PanelGroup, usize, bool)> = layout
            .entries
            .iter()
            .filter_map(|e| match &e.kind {
                EntryKind::Group { group, count, open, .. } => Some((*group, *count, *open)),
                _ => None,
            })
            .collect();
        // All'apertura solo «Da decidere» è aperto; «Consigli» parte chiuso con il solo numero.
        assert_eq!(
            groups,
            vec![
                (PanelGroup::Decide, 2, true),
                (PanelGroup::Advice, 8, false),
                (PanelGroup::Spelling, 1, false),
                (PanelGroup::Info, 1, false),
            ]
        );
        // Chiuso, «Consigli» non mostra righe né «Mostra altri».
        let closed_count = layout
            .entries
            .iter()
            .filter(|e| matches!(e.kind, EntryKind::Closed { .. }))
            .count();
        assert_eq!(closed_count, 2, "solo le due cose da decidere");
        assert!(layout.entries.iter().all(|e| !matches!(e.kind, EntryKind::More { .. })));
        // Aperto, mostra i primi cinque consigli e «Mostra altri 3».
        pv.review.ensure_group(PanelGroup::Advice);
        let layout = build(&pv, 400.0);
        let groups: Vec<(PanelGroup, usize, bool)> = layout
            .entries
            .iter()
            .filter_map(|e| match &e.kind {
                EntryKind::Group { group, count, open, .. } => Some((*group, *count, *open)),
                _ => None,
            })
            .collect();
        assert_eq!(groups[1], (PanelGroup::Advice, 8, true));
        // Ogni riga chiusa dice il motivo per esteso; Ortografia e Informazioni chiusi non hanno righe.
        let closed: Vec<&Entry> = layout
            .entries
            .iter()
            .filter(|e| matches!(e.kind, EntryKind::Closed { .. }))
            .collect();
        assert_eq!(closed.len(), 2 + 5, "2 da decidere e i primi 5 consigli");
        for e in &closed {
            let EntryKind::Closed { note, why_lines, .. } = &e.kind else { unreachable!() };
            assert_eq!(why_lines.join(" "), pv.analysis.notes[*note].family.why(lang()));
            assert_eq!(e.h, NOTE_ROW_H + why_lines.len() as f32 * WHY_LINE_H);
        }
        // «Mostra altri 3» per i tre consigli oltre il quinto.
        assert!(layout.entries.iter().any(|e| matches!(e.kind, EntryKind::More { hidden: 3 })));
        // Un gruppo vuoto non si disegna.
        let mut only_advice = PromptView::new();
        only_advice.analysis = analysis_with(vec![note("Enfasi", Family::Enfasi, NoteSeverity::Suggestion, 0)]);
        let layout = build(&only_advice, 400.0);
        let groups: Vec<PanelGroup> = layout
            .entries
            .iter()
            .filter_map(|e| match &e.kind {
                EntryKind::Group { group, .. } => Some(*group),
                _ => None,
            })
            .collect();
        assert_eq!(groups, vec![PanelGroup::Advice]);
    }

    #[test]
    fn summary_when_ready_and_advice_count() {
        let mut pv = PromptView::new();
        pv.analysis = analysis_with(vec![note("Enfasi", Family::Enfasi, NoteSeverity::Suggestion, 0)]);
        let (title, sub) = summary_text(&pv.analysis);
        assert_eq!(title, "Pronto da inviare");
        assert_eq!(sub.as_deref(), Some("Resta 1 consiglio, se vuoi."));
        pv.analysis = analysis_with(vec![
            note("Enfasi", Family::Enfasi, NoteSeverity::Suggestion, 0),
            note("Enfasi", Family::Enfasi, NoteSeverity::Suggestion, 40),
        ]);
        assert_eq!(summary_text(&pv.analysis).1.as_deref(), Some("Restano 2 consigli, se vuoi."));
        pv.analysis.notes.clear();
        let (title, sub) = summary_text(&pv.analysis);
        assert_eq!(title, "Pronto da inviare");
        assert_eq!(sub.as_deref(), Some("Niente da sistemare."));
    }

    #[test]
    fn rows_scrolled_under_the_tabs_do_not_take_their_clicks() {
        let mut pv = PromptView::new();
        pv.analysis = analysis_with(vec![note("Enfasi", Family::Enfasi, NoteSeverity::Suggestion, 0)]);
        pv.review_visible = true;
        // Schede fra 0 e 38, pannello fra 38 e 138; una riga scorsa a metà sotto le schede con il
        // suo pulsante coperto, e una oltre il bordo in basso.
        let view = Rect::new(0.0, 38.0, 200.0, 100.0);
        pv.hits.push((Hit::Tab(Tab::Dopo), Rect::new(70.0, 6.0, 60.0, 26.0)));
        pv.hits.push((Hit::ReviewOpen(0), Rect::new(0.0, 10.0, 200.0, 40.0)));
        pv.hits.push((Hit::NoteMenu(0), Rect::new(80.0, 8.0, 28.0, 26.0)));
        pv.hits.push((Hit::ReviewMore, Rect::new(0.0, 130.0, 200.0, 28.0)));
        pv.note_tips.push((0, Rect::new(0.0, 10.0, 200.0, 40.0)));
        pv.review.record_hover_rect(0, Rect::new(0.0, 10.0, 200.0, 40.0));
        clip_to_view(&mut pv, 1, 0, view);
        assert_eq!(pv.hits.len(), 3, "il pulsante del tutto coperto non risponde");
        assert_eq!(pv.hits[1], (Hit::ReviewOpen(0), Rect::new(0.0, 38.0, 200.0, 12.0)));
        assert_eq!(pv.hits[2], (Hit::ReviewMore, Rect::new(0.0, 130.0, 200.0, 8.0)));
        assert!(pv.note_tip_at(90.0, 20.0).is_none() && pv.note_tip_at(90.0, 45.0).is_some());
        assert!(!pv.update_link_hover(90.0, 20.0), "sulle schede nessuna nota si illumina");
        assert!(pv.update_link_hover(90.0, 45.0));
        assert_eq!(pv.interactive_at(90.0, 150.0), None, "sotto il bordo in basso niente");
        // Il click su «Dopo» cambia scheda e non apre la nota né il suo menu.
        assert_eq!(pv.click(90.0, 20.0), PromptClick::Handled(Vec::new()));
        assert_eq!(pv.tab, Tab::Dopo);
        assert_eq!(pv.review_open_index(), None);
    }

    #[test]
    fn click_on_a_closed_row_and_its_quick_button_are_distinct_hits() {
        // La riga chiude/ apre la nota; il pulsante rapido, registrato dopo nel disegno, vince
        // sopra il suo rettangolo. Qui si verifica l'ordine dei rettangoli con due hit finti.
        let mut pv = PromptView::new();
        pv.analysis = analysis_with(vec![note("Enfasi", Family::Enfasi, NoteSeverity::Suggestion, 0)]);
        let r = Rect::new(0.0, 0.0, 200.0, 32.0);
        pv.hits.push((Hit::ReviewOpen(0), r));
        pv.hits.push((Hit::Note(0), Rect::new(140.0, 5.0, 48.0, 22.0)));
        assert_eq!(pv.click(160.0, 10.0), PromptClick::Handled(vec![PromptOut::NoteAction(0, 140.0, 27.0)]));
        assert_eq!(pv.click(20.0, 10.0), PromptClick::Handled(Vec::new()));
        assert_eq!(pv.review_open_index(), Some(0));
    }

    #[test]
    fn only_one_note_is_open_and_its_height_has_all_sections() {
        let mut notes = vec![
            note("Quale file intendi?", Family::FileRiferimento, NoteSeverity::Warning, 0),
            note("Quale file intendi?", Family::FileRiferimento, NoteSeverity::Warning, 20),
        ];
        notes[0].choices = vec!["a.rs:1".into(), "b.rs:2".into()];
        notes[0].files = vec![
            Some(FileLink {
                label: "src/a.rs:1".into(),
                spot: CodeSpot { path: "src/a.rs".into(), line: Some(0), col: 0, name: "draw".into() },
            }),
            Some(FileLink {
                label: "src/b.rs:2".into(),
                spot: CodeSpot { path: "src/b.rs".into(), line: Some(1), col: 0, name: "draw".into() },
            }),
        ];
        let mut pv = PromptView::new();
        pv.analysis = analysis_with(notes);
        pv.last_text = text(40);
        let closed = build(&pv, 400.0);
        let closed_h = closed
            .entries
            .iter()
            .find(|e| matches!(e.kind, EntryKind::Closed { .. }))
            .unwrap()
            .h;
        assert!(closed_h > NOTE_ROW_H, "sotto il titolo c'è il motivo");
        pv.set_review_open(Some(0));
        let open = build(&pv, 400.0);
        let opens: Vec<&OpenLayout> = open
            .entries
            .iter()
            .filter_map(|e| match &e.kind {
                EntryKind::Open(o) => Some(o),
                _ => None,
            })
            .collect();
        assert_eq!(opens.len(), 1, "una sola nota aperta");
        assert_eq!(opens[0].note, 0);
        assert!(opens[0].height > 32.0 + 38.0, "motivo, candidati e anteprima");
        assert_eq!(opens[0].why_lines.join(" "), Family::FileRiferimento.why(lang()));
        assert_eq!(opens[0].choices.len(), 2);
        assert_eq!(opens[0].choices[0].name, "a.rs:1");
        assert!(opens[0].choices[0].detail.contains("src"));
        assert!(opens[0].choices[0].detail.contains("draw"));
        assert!(opens[0].preview_k.is_some());
        // La seconda nota resta chiusa.
        assert!(open.entries.iter().any(|e| matches!(&e.kind, EntryKind::Closed { note: 1, .. })));
        // Aprire la seconda chiude la prima.
        pv.set_review_open(Some(1));
        let open = build(&pv, 400.0);
        let opens: Vec<&OpenLayout> = open
            .entries
            .iter()
            .filter_map(|e| match &e.kind {
                EntryKind::Open(o) => Some(o),
                _ => None,
            })
            .collect();
        assert_eq!(opens.len(), 1);
        assert_eq!(opens[0].note, 1);
    }

    #[test]
    fn a_note_without_a_word_in_the_text_shows_what_it_says() {
        let mut notes = vec![
            note("Compito (feature)", Family::CaselleMancanti, NoteSeverity::Suggestion, 0),
            note("Compito (feature)", Family::CaselleMancanti, NoteSeverity::Suggestion, 0),
        ];
        for (n, message) in notes.iter_mut().zip(["Manca: perimetro.", "Manca: verifica."]) {
            n.range = 0..0;
            n.message = message.into();
        }
        let mut pv = PromptView::new();
        pv.analysis = analysis_with(notes);
        pv.last_text = text(40);
        pv.review.ensure_group(PanelGroup::Advice);
        let shown = build(&pv, 400.0).entries.iter().find_map(|e| match &e.kind {
            EntryKind::Closed { excerpt, .. } => Some(excerpt.clone()),
            _ => None,
        });
        assert_eq!(shown.as_deref(), Some("Manca: perimetro. Manca: verifica."));
    }

    #[test]
    fn correction_is_before_arrow_after_for_mechanical_lint_notes() {
        let mut pv = PromptView::new();
        let mut n = note("Enfasi", Family::Enfasi, NoteSeverity::Suggestion, 0);
        n.range = 0..5;
        pv.analysis = PromptAnalysis {
            notes: vec![n],
            rules: vec![LintRef { range: 0..5, title: "Enfasi", rule: RuleId::Enfasi }],
            ..Default::default()
        };
        pv.last_text = "ASSOLUTAMENTE fatto".into();
        let correction = correction_for(&pv.analysis, &pv.analysis.notes[0], &pv.last_text).unwrap();
        assert_eq!(correction.0, "ASSOL");
        assert_eq!(correction.1, "assol");
    }

    #[test]
    fn merged_advice_rows_show_the_count_and_cycle_between_members() {
        let mut pv = PromptView::new();
        pv.analysis = analysis_with(vec![
            note("Verbo vago", Family::VerbiVaghi, NoteSeverity::Suggestion, 0),
            note("Verbo vago", Family::VerbiVaghi, NoteSeverity::Suggestion, 10),
            note("Verbo vago", Family::VerbiVaghi, NoteSeverity::Suggestion, 20),
        ]);
        pv.last_text = text(40);
        pv.review.ensure_group(PanelGroup::Advice);
        let layout = build(&pv, 400.0);
        let EntryKind::Closed { title, count, note: first, .. } = layout
            .entries
            .iter()
            .find(|e| matches!(e.kind, EntryKind::Closed { .. }))
            .map(|e| &e.kind)
            .unwrap()
        else {
            panic!("riga unita");
        };
        assert_eq!(title, "Verbo vago ×3");
        assert_eq!(*count, 3);
        assert_eq!(*first, 0);
        // Clic sulla riga unita: primo esemplare, poi il successivo a ogni click.
        pv.open_review_row(0);
        assert_eq!(pv.review_open_index(), Some(0));
        pv.open_review_row(0);
        assert_eq!(pv.review_open_index(), Some(1));
        pv.open_review_row(0);
        assert_eq!(pv.review_open_index(), Some(2));
        pv.open_review_row(0);
        assert_eq!(pv.review_open_index(), Some(0));
        // Con una sola nota, ricliccare chiude.
        let mut single = PromptView::new();
        single.analysis = analysis_with(vec![note("Enfasi", Family::Enfasi, NoteSeverity::Suggestion, 0)]);
        single.open_review_row(0);
        assert_eq!(single.review_open_index(), Some(0));
        single.open_review_row(0);
        assert_eq!(single.review_open_index(), None);
    }

    #[test]
    fn clicks_toggle_groups_show_more_and_open_rows() {
        let mut pv = PromptView::new();
        let families = [
            Family::VerificaAssente,
            Family::Enfasi,
            Family::Negazioni,
            Family::VerbiVaghi,
            Family::RichiesteSparse,
            Family::FormaRisposta,
            Family::MaterialeNonDelimitato,
        ];
        let notes: Vec<PromptNote> = families
            .iter()
            .enumerate()
            .map(|(i, family)| note(&format!("Consiglio {i}"), *family, NoteSeverity::Suggestion, i * 10))
            .collect();
        pv.analysis = analysis_with(notes);
        pv.last_text = text(200);
        let r = Rect::new(0.0, 0.0, 100.0, 32.0);
        pv.hits.push((Hit::ReviewGroup(PanelGroup::Spelling), r));
        assert_eq!(pv.click(10.0, 10.0), PromptClick::Handled(Vec::new()));
        assert!(pv.review.is_group_open(PanelGroup::Spelling));
        pv.hits.push((Hit::ReviewMore, Rect::new(0.0, 40.0, 100.0, 28.0)));
        assert_eq!(pv.click(10.0, 50.0), PromptClick::Handled(Vec::new()));
        assert!(pv.review.showing_all_advice());
        pv.hits.push((Hit::ReviewOpen(2), Rect::new(0.0, 80.0, 100.0, 32.0)));
        assert_eq!(pv.click(10.0, 90.0), PromptClick::Handled(Vec::new()));
        assert_eq!(pv.review_open_index(), Some(2));
        assert_eq!(pv.note_cursor, Some(2));
        pv.hits.push((Hit::ReviewOpen(4), Rect::new(0.0, 120.0, 100.0, 32.0)));
        assert_eq!(pv.click(10.0, 130.0), PromptClick::Handled(Vec::new()));
        assert_eq!(pv.review_open_index(), Some(4));
        // I pulsanti della nota aperta tornano come azioni.
        pv.hits.push((Hit::Note(4), Rect::new(0.0, 160.0, 60.0, 26.0)));
        let PromptClick::Handled(outs) = pv.click(10.0, 170.0) else { panic!("click") };
        assert_eq!(outs, vec![PromptOut::NoteAction(4, 0.0, 186.0)]);
        pv.hits.push((Hit::NoteChoice(4, 1), Rect::new(80.0, 160.0, 48.0, 24.0)));
        assert_eq!(pv.click(90.0, 170.0), PromptClick::Handled(vec![PromptOut::NoteChoice(4, 1)]));
    }

    #[test]
    fn new_analysis_keeps_open_note_groups_and_scroll() {
        let mut pv = PromptView::new();
        let a = note("Quale file intendi?", Family::FileRiferimento, NoteSeverity::Warning, 0);
        let b = note("Enfasi", Family::Enfasi, NoteSeverity::Suggestion, 10);
        let info = note("{{branch}}", Family::Variabile, NoteSeverity::Info, 20);
        pv.analysis = analysis_with(vec![a.clone(), b.clone(), info.clone()]);
        pv.set_review_open(Some(1));
        // «Consigli» parte chiuso e resta chiuso; il set_review_open lo apre per la nota aperta.
        pv.review.toggle_group(PanelGroup::Info);
        pv.review.ensure_group(PanelGroup::Spelling);
        pv.review.show_all_advice();
        pv.review.scroll = 42.0;
        let c = note("File non salvato", Family::FileNonSalvato, NoteSeverity::Warning, 30);
        pv.apply_analysis(PromptAnalysis {
            notes: vec![c, a.clone(), b.clone(), info],
            ..Default::default()
        }, 2);
        assert_eq!(pv.review_open_index(), Some(2), "la nota aperta segue il nuovo indice");
        assert_eq!(pv.note_cursor, Some(2));
        assert!(pv.review.is_group_open(PanelGroup::Advice), "un gruppo aperto resta aperto");
        assert!(pv.review.is_group_open(PanelGroup::Spelling));
        assert!(pv.review.is_group_open(PanelGroup::Info));
        assert!(pv.review.showing_all_advice());
        assert_eq!(pv.review.scroll(), 42.0);
    }

    #[test]
    fn after_apply_or_use_the_next_note_opens_across_groups_and_stops_at_the_end() {
        let d1 = note("Quale file intendi?", Family::FileRiferimento, NoteSeverity::Warning, 0);
        let d2 = note("File non salvato", Family::FileNonSalvato, NoteSeverity::Warning, 10);
        let adv = note("Manca la verifica", Family::VerificaAssente, NoteSeverity::Suggestion, 0);
        let mut pv = PromptView::new();
        pv.analysis = analysis_with(vec![d1.clone(), d2.clone(), adv.clone()]);
        pv.review.ensure_group(PanelGroup::Advice);
        // Applico d1: la successiva è d2, ancora fra le cose da decidere.
        pv.set_review_open(Some(0));
        pv.mark_review_advance(0);
        pv.apply_analysis(PromptAnalysis { notes: vec![d2.clone(), adv.clone()], ..Default::default() }, 2);
        assert_eq!(pv.review_open_index(), Some(0));
        assert_eq!(pv.analysis.notes[0].title, "File non salvato");
        // Fine gruppo «Da decidere» → primo «Consigli».
        pv.mark_review_advance(0);
        pv.apply_analysis(PromptAnalysis { notes: vec![adv.clone()], ..Default::default() }, 3);
        assert_eq!(pv.review_open_index(), Some(0));
        assert_eq!(pv.analysis.notes[0].title, "Manca la verifica");
        // Fine elenco: nessuna nota aperta.
        pv.mark_review_advance(0);
        pv.apply_analysis(PromptAnalysis::default(), 4);
        assert_eq!(pv.review_open_index(), None);
        assert_eq!(pv.note_cursor, None);
    }

    #[test]
    fn hidden_advice_is_skipped_in_the_panel_order_and_unmasked_after_the_decision() {
        let mut decision = note("Quale file intendi?", Family::FileRiferimento, NoteSeverity::Warning, 0);
        decision.range = 0..10;
        let mut inside = note("Verbo vago", Family::VerbiVaghi, NoteSeverity::Suggestion, 2);
        inside.range = 2..6;
        let outside = note("Enfasi", Family::Enfasi, NoteSeverity::Suggestion, 20);
        let mut pv = PromptView::new();
        pv.analysis = analysis_with(vec![decision.clone(), inside.clone(), outside.clone()]);
        pv.review.ensure_group(PanelGroup::Advice);
        assert_eq!(review_order(&pv.analysis), vec![0, 2], "il consiglio coperto non sta nell'ordine");
        pv.mark_review_advance(0);
        pv.apply_analysis(PromptAnalysis { notes: vec![inside, outside], ..Default::default() }, 2);
        assert_eq!(pv.review_open_index(), Some(0), "smascherato, il consiglio è il successivo");
    }

    #[test]
    fn last_decision_resolved_with_advice_closed_opens_nothing_and_word_click_opens_the_group() {
        let mut decision = note("Quale file intendi?", Family::FileRiferimento, NoteSeverity::Warning, 0);
        decision.range = 0..10;
        let advice = note("Contraddizioni", Family::Contraddizioni, NoteSeverity::Suggestion, 20);
        let mut pv = PromptView::new();
        pv.last_text = text(40);
        pv.review_visible = true;
        pv.analysis = analysis_with(vec![decision, advice]);
        assert!(!pv.review.is_group_open(PanelGroup::Advice), "«Consigli» parte chiuso");
        pv.set_review_open(Some(0));
        pv.mark_review_advance(0);
        pv.apply_analysis(
            PromptAnalysis {
                notes: vec![note("Contraddizioni", Family::Contraddizioni, NoteSeverity::Suggestion, 20)],
                ..Default::default()
            },
            2,
        );
        assert!(!pv.review.is_group_open(PanelGroup::Advice), "il gruppo chiuso resta chiuso");
        assert_eq!(pv.review_open_index(), None, "con «Consigli» chiuso non si apre la nota successiva");
        assert_eq!(pv.note_cursor, None);
        let (title, subtitle) = summary_text(&pv.analysis);
        assert_eq!(title, "Pronto da inviare");
        assert_eq!(subtitle.as_deref(), Some("Resta 1 consiglio, se vuoi."));
        // Il click su una parola segnata apre ancora il suo gruppo, anche quello chiuso.
        let mut style = note("Enfasi", Family::Enfasi, NoteSeverity::Suggestion, 10);
        style.range = 10..15;
        pv.analysis = analysis_with(vec![style]);
        pv.last_text = text(40);
        pv.note_words = vec![(0, word_rect(10.0, 10.0))];
        assert!(!pv.review.is_group_open(PanelGroup::Advice));
        assert_eq!(pv.click_link_word(20.0, 15.0), Some(10..15));
        assert!(pv.review.is_group_open(PanelGroup::Advice));
        assert_eq!(pv.review_open_index(), Some(0));
    }

    #[test]
    fn shifted_text_keeps_the_open_note_and_its_action_index() {
        let mut pv = PromptView::new();
        let mut a = note("Quale file intendi?", Family::FileRiferimento, NoteSeverity::Warning, 0);
        a.action = Some("Applica".into());
        let b = note("Enfasi", Family::Enfasi, NoteSeverity::Suggestion, 10);
        pv.analysis = analysis_with(vec![a.clone(), b.clone()]);
        pv.set_review_open(Some(0));
        // Una nota nuova in cima e il testo spostato: la nota aperta resta la stessa.
        let mut moved = a;
        moved.range = 20..25;
        let mut moved_b = b;
        moved_b.range = 30..35;
        let c = note("File non salvato", Family::FileNonSalvato, NoteSeverity::Warning, 0);
        pv.apply_analysis(analysis_with(vec![c, moved, moved_b]), 2);
        let open = pv.review_open_index().expect("nota aperta");
        assert_eq!(pv.analysis.notes[open].title, "Quale file intendi?");
        // L'azione colpisce quell'indice, non il vecchio 0 (ora «File non salvato»).
        pv.hits.push((Hit::Note(open), Rect::new(0.0, 0.0, 60.0, 26.0)));
        assert_eq!(
            pv.click(10.0, 10.0),
            PromptClick::Handled(vec![PromptOut::NoteAction(open, 0.0, 26.0)])
        );
    }

    #[test]
    fn preview_is_requested_for_the_open_file_once() {
        let mut pv = PromptView::new();
        let mut n = note("Quale file intendi?", Family::FileRiferimento, NoteSeverity::Warning, 0);
        n.files = vec![Some(FileLink {
            label: "src/a.rs:1".into(),
            spot: CodeSpot { path: "src/a.rs".into(), line: Some(0), col: 0, name: "draw".into() },
        })];
        pv.analysis = analysis_with(vec![n]);
        assert!(pv.review.preview_wanted(&pv.analysis).is_none());
        pv.set_review_open(Some(0));
        let spot = pv.review.preview_wanted(&pv.analysis).unwrap();
        assert_eq!(spot.path, "src/a.rs");
        pv.review.set_preview(&spot, &None);
        assert!(pv.review.preview_wanted(&pv.analysis).is_none());
    }

    #[test]
    fn every_open_note_has_ignore_and_the_menu_when_needed() {
        let mut lint = note("Enfasi", Family::Enfasi, NoteSeverity::Suggestion, 0);
        lint.action = Some("Applica".into());
        let mut pv = PromptView::new();
        pv.analysis = PromptAnalysis {
            notes: vec![lint],
            rules: vec![LintRef { range: 0..5, title: "Enfasi", rule: RuleId::Enfasi }],
            ..Default::default()
        };
        pv.last_text = text(40);
        pv.set_review_open(Some(0));
        let layout = build(&pv, 400.0);
        let open = layout.entries.iter().find_map(|e| match &e.kind {
            EntryKind::Open(o) => Some(o),
            _ => None,
        }).unwrap();
        let buttons: Vec<(OpenButton, String)> = open.buttons.iter().map(|b| (b.kind, b.label.clone())).collect();
        assert_eq!(buttons[0], (OpenButton::Action, "Applica".into()));
        assert_eq!(buttons[1], (OpenButton::Toggle, "Ignora".into()));
        assert_eq!(buttons[2].0, OpenButton::Menu);

        // Nota non del lint: niente menu, ma «Ignora» c'è sempre.
        let info = note("Informazione", Family::ConnessioneUsata, NoteSeverity::Info, 0);
        let mut pv = PromptView::new();
        pv.analysis = analysis_with(vec![info]);
        pv.last_text = text(40);
        pv.set_review_open(Some(0));
        let layout = build(&pv, 400.0);
        let open = layout.entries.iter().find_map(|e| match &e.kind {
            EntryKind::Open(o) => Some(o),
            _ => None,
        }).unwrap();
        assert_eq!(open.buttons.iter().map(|b| b.kind).collect::<Vec<_>>(), vec![OpenButton::Toggle]);
    }

    #[test]
    fn spelling_note_menu_offers_the_dictionary() {
        let mut n = note("Parola sconosciuta", Family::ParolaSconosciuta, NoteSeverity::Suggestion, 0);
        n.secondary_action = Some("Aggiungi al dizionario".into());
        let mut pv = PromptView::new();
        pv.analysis = analysis_with(vec![n]);
        pv.last_text = text(40);
        let a = &pv.analysis;
        assert!(has_note_menu(a, &a.notes[0]));
        // Con #209 la nota ortografica è una riga del gruppo «Ortografia»: il dizionario è il
        // pulsante della riga, non una voce della nota aperta.
        pv.review.ensure_group(PanelGroup::Spelling);
        let layout = build(&pv, 400.0);
        let row = layout
            .entries
            .iter()
            .find_map(|e| match &e.kind {
                EntryKind::Spelling(row) => Some(row),
                _ => None,
            })
            .expect("riga ortografica");
        assert_eq!(row.first, 0);
        pv.hits.push((Hit::SpellAdd(0), Rect::new(0.0, 0.0, 24.0, 22.0)));
        let PromptClick::Handled(outs) = pv.click(10.0, 10.0) else { panic!("click sul dizionario") };
        assert!(
            matches!(outs.as_slice(), [PromptOut::SpellAdd(word)] if word == "parol"),
            "{outs:?}"
        );
        // Una nota normale non ha il menu.
        let plain = note("Enfasi", Family::Enfasi, NoteSeverity::Suggestion, 0);
        let mut pv = PromptView::new();
        pv.analysis = analysis_with(vec![plain]);
        let a = &pv.analysis;
        assert!(!has_note_menu(a, &a.notes[0]));
    }

    #[test]
    fn done_group_lists_ignored_and_applied_notes_with_restore() {
        let ignored = note("Enfasi", Family::Enfasi, NoteSeverity::Suggestion, 0);
        let applied = note("Applicata", Family::VerbiVaghi, NoteSeverity::Suggestion, 10);
        let open = note("Verbo vago", Family::VerbiVaghi, NoteSeverity::Suggestion, 20);
        let mut pv = PromptView::new();
        pv.analysis = PromptAnalysis {
            notes: vec![ignored, applied, open],
            checks: vec![
                crate::boundary::ui::explorer::NoteCheck::Checked,
                crate::boundary::ui::explorer::NoteCheck::Applied,
                crate::boundary::ui::explorer::NoteCheck::Unchecked,
            ],
            ..Default::default()
        };
        pv.last_text = text(40);
        pv.review.ensure_group(PanelGroup::Advice);
        let layout = build(&pv, 400.0);
        let done = layout.entries.iter().find_map(|e| match &e.kind {
            EntryKind::Group { group: PanelGroup::Done, count, open, .. } => Some((*count, *open)),
            _ => None,
        });
        assert_eq!(done, Some((2, false)), "chiuso all'apertura");
        assert_eq!(quick_action(&pv, 0).as_deref(), Some("Ripristina"));
        assert_eq!(quick_action(&pv, 1).as_deref(), Some("Ripristina"));
        // Le note chiuse non stanno nei gruppi aperti.
        let closed: Vec<usize> = layout.entries.iter().filter_map(|e| match &e.kind {
            EntryKind::Closed { note, .. } => Some(*note),
            _ => None,
        }).collect();
        assert_eq!(closed, vec![2]);
        // Il gruppo si apre e mostra le due righe con «Ripristina».
        pv.review.ensure_group(PanelGroup::Done);
        let layout = build(&pv, 400.0);
        let rows: Vec<usize> = layout.entries.iter().filter_map(|e| match &e.kind {
            EntryKind::Closed { note, .. } => Some(*note),
            _ => None,
        }).collect();
        assert_eq!(rows, vec![2, 0, 1]);
    }

    fn spelling_note(word: &str, family: Family, start: usize, suggestions: &[&str]) -> PromptNote {
        let mut n = note(word, family, NoteSeverity::Suggestion, start);
        n.range = start..start + word.len();
        n.action = Some("Ignora".into());
        n.secondary_action = Some("Aggiungi al dizionario".into());
        n.choices = suggestions.iter().map(|s| s.to_string()).collect();
        n
    }

    #[test]
    fn spelling_rows_group_repeated_words_and_offer_fix_all_only_with_proposals() {
        let mut pv = PromptView::new();
        pv.last_text = "qesta qesta vecchie".into();
        pv.analysis = analysis_with(vec![
            spelling_note("qesta", Family::ParolaSconosciuta, 0, &["questa"]),
            spelling_note("qesta", Family::ParolaSconosciuta, 6, &["questa"]),
            spelling_note("vecchie", Family::ParolaSconosciuta, 12, &[]),
        ]);
        pv.review.ensure_group(PanelGroup::Spelling);
        let layout = build(&pv, 400.0);
        let group = layout.entries.iter().find_map(|e| match &e.kind {
            EntryKind::Group { group: PanelGroup::Spelling, count, fix_all, open } => Some((*count, *fix_all, *open)),
            _ => None,
        });
        assert_eq!(group, Some((3, true, true)));
        let rows: Vec<(String, usize, Vec<usize>)> = layout
            .entries
            .iter()
            .filter_map(|e| match &e.kind {
                EntryKind::Spelling(row) => Some((row.word.clone(), row.count, row.members.clone())),
                _ => None,
            })
            .collect();
        assert_eq!(
            rows,
            vec![("qesta".to_string(), 2, vec![0, 1]), ("vecchie".to_string(), 1, vec![2])]
        );
        // Senza forme proposte in tutto il gruppo non compare «Correggi tutte».
        let mut lone = PromptView::new();
        lone.last_text = "qqqqqq".into();
        lone.analysis = analysis_with(vec![spelling_note("qqqqqq", Family::ParolaSconosciuta, 0, &[])]);
        lone.review.ensure_group(PanelGroup::Spelling);
        let layout = build(&lone, 400.0);
        assert!(layout.entries.iter().all(|e| !matches!(&e.kind, EntryKind::Group { fix_all: true, .. })));
    }

    #[test]
    fn spelling_row_buttons_fix_all_occurrences_and_fix_all_group_action() {
        let mut pv = PromptView::new();
        pv.last_text = "qesta qesta".into();
        pv.analysis = analysis_with(vec![
            spelling_note("qesta", Family::ParolaSconosciuta, 0, &["questa", "gesta"]),
            spelling_note("qesta", Family::ParolaSconosciuta, 6, &["questa", "gesta"]),
        ]);
        pv.hits.push((Hit::SpellFix(0, 1), Rect::new(0.0, 0.0, 50.0, 22.0)));
        assert_eq!(
            pv.click(10.0, 10.0),
            PromptClick::Handled(vec![PromptOut::SpellFix { notes: vec![0, 1], choice: 1 }])
        );
        pv.hits.push((Hit::ReviewFixAll, Rect::new(0.0, 40.0, 80.0, 22.0)));
        assert_eq!(pv.click(10.0, 50.0), PromptClick::Handled(vec![PromptOut::SpellFixAll]));
    }

    fn word_rect(x: f32, y: f32) -> Rect {
        Rect::new(x, y, 60.0, 18.0)
    }

    #[test]
    fn hover_links_word_and_note_both_ways() {
        let mut pv = PromptView::new();
        pv.analysis = analysis_with(vec![
            note("Quale file intendi?", Family::FileRiferimento, NoteSeverity::Warning, 0),
            note("Enfasi", Family::Enfasi, NoteSeverity::Suggestion, 20),
        ]);
        pv.last_text = text(40);
        pv.review_visible = true;
        pv.note_words = vec![(0, word_rect(10.0, 10.0)), (1, word_rect(100.0, 10.0))];
        pv.review.hover_rects.push((1, Rect::new(300.0, 50.0, 200.0, 32.0)));
        // Mouse sulla parola: si illumina la sua nota nel pannello e la parola nel testo.
        assert!(pv.update_link_hover(20.0, 15.0));
        assert_eq!(pv.review.hover_note(), Some(0));
        assert_eq!(super::super::marks::hover_ranges(&pv), [0..5]);
        // Mouse sulla nota: si illumina la sua parola nel testo.
        assert!(pv.update_link_hover(350.0, 60.0));
        assert_eq!(pv.review.hover_note(), Some(1));
        assert_eq!(super::super::marks::hover_ranges(&pv), [20..25]);
        // Fuori da parole e note niente collegamento; senza Revisione a vista nemmeno sulla parola.
        assert!(pv.update_link_hover(500.0, 500.0));
        assert_eq!(pv.review.hover_note(), None);
        pv.review_visible = false;
        assert!(!pv.update_link_hover(20.0, 15.0));
        assert_eq!(pv.review.hover_note(), None);
    }

    #[test]
    fn click_on_a_word_opens_the_most_important_note_and_cycles_the_others() {
        let mut pv = PromptView::new();
        pv.analysis = analysis_with(vec![
            note("Enfasi", Family::Enfasi, NoteSeverity::Suggestion, 0),
            note("Quale file intendi?", Family::FileRiferimento, NoteSeverity::Warning, 0),
            note("Parola sconosciuta", Family::ParolaSconosciuta, NoteSeverity::Suggestion, 10),
        ]);
        pv.last_text = text(40);
        pv.review_visible = true;
        let shared = word_rect(10.0, 10.0);
        pv.note_words = vec![(0, shared), (1, shared), (2, word_rect(100.0, 10.0))];
        // Prima la cosa da decidere, poi il consiglio sulla stessa parola, poi di nuovo la prima.
        assert_eq!(pv.click_link_word(20.0, 15.0), Some(0..5));
        assert_eq!(pv.review_open_index(), Some(1));
        assert_eq!(pv.note_cursor, Some(1));
        assert_eq!(pv.review.reveal_pending(), Some(1));
        assert_eq!(pv.click_link_word(20.0, 15.0), Some(0..5));
        assert_eq!(pv.review_open_index(), Some(0));
        assert_eq!(pv.click_link_word(20.0, 15.0), Some(0..5));
        assert_eq!(pv.review_open_index(), Some(1));
        // Un gruppo chiuso (Ortografia) si apre da solo e la nota chiede di essere portata a vista.
        assert!(!pv.review.is_group_open(PanelGroup::Spelling));
        assert_eq!(pv.click_link_word(110.0, 15.0), Some(10..15));
        assert!(pv.review.is_group_open(PanelGroup::Spelling));
        assert_eq!(pv.review_open_index(), Some(2));
        assert_eq!(pv.review.reveal_pending(), Some(2));
        // Senza Revisione a vista il click sulla parola non apre il pannello.
        pv.review_visible = false;
        pv.set_review_open(None);
        assert!(pv.click_link_word(20.0, 15.0).is_none());
        assert_eq!(pv.review_open_index(), None);
    }

    #[test]
    fn click_on_a_note_asks_the_text_to_move_to_its_word() {
        let mut pv = PromptView::new();
        pv.analysis = analysis_with(vec![
            note("Enfasi", Family::Enfasi, NoteSeverity::Suggestion, 10),
            note("Quale file intendi?", Family::FileRiferimento, NoteSeverity::Warning, 30),
        ]);
        pv.last_text = text(60);
        pv.review_visible = true;
        pv.hits.push((Hit::ReviewOpen(1), Rect::new(0.0, 0.0, 100.0, 32.0)));
        assert_eq!(pv.click(10.0, 10.0), PromptClick::Handled(Vec::new()));
        assert_eq!(pv.review_open_index(), Some(1));
        assert_eq!(pv.note_cursor, Some(1));
        assert_eq!(pv.take_text_jump_range(), Some(30..35));
        // Ricliccare la stessa nota la richiude, ma il testo va comunque alla sua parola.
        pv.hits.push((Hit::ReviewOpen(1), Rect::new(0.0, 0.0, 100.0, 32.0)));
        assert_eq!(pv.click(10.0, 10.0), PromptClick::Handled(Vec::new()));
        assert_eq!(pv.review_open_index(), None);
        assert_eq!(pv.take_text_jump_range(), Some(30..35));
    }

    #[test]
    fn an_open_contrast_shows_both_phrases_and_either_one_can_be_reached() {
        let mut pv = PromptView::new();
        pv.sync_text(&text(20));
        let n = note("Contrasto", Family::ContrastoRichieste, NoteSeverity::Warning, 40);
        let contrasts = vec![ContrastRef { range: n.range.clone(), message: n.message.clone(), other: 10..15 }];
        pv.analysis = analysis_with(vec![n]);
        let plain = {
            pv.set_review_open(Some(0));
            let layout = build(&pv, 360.0);
            layout.entries.iter().find(|e| matches!(e.kind, EntryKind::Open(_))).unwrap().h
        };
        pv.analysis.contrasts = contrasts;
        let layout = build(&pv, 360.0);
        let entry = layout.entries.iter().find(|e| matches!(e.kind, EntryKind::Open(_))).unwrap();
        let EntryKind::Open(open) = &entry.kind else { unreachable!() };
        assert_eq!(open.phrases.iter().map(|p| p.other).collect::<Vec<_>>(), [true, false]);
        assert_eq!(entry.h, plain + contrast::height(&open.phrases));
        for (other, range) in [(true, 10..15), (false, 40..45)] {
            pv.hits = vec![(Hit::ContrastPhrase(0, other), word_rect(10.0, 10.0))];
            pv.click(20.0, 15.0);
            assert_eq!(pv.take_text_jump_range(), Some(range));
        }
    }
}
