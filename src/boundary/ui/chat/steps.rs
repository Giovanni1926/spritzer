//! Passi dell'agente (strumenti) e ragionamento: una riga ciascuno, il dettaglio si apre sotto.

use super::block::{Action, Builder, Fold, Look, cols, file_name};
use crate::boundary::ui::rich::{Body, Deco, Paint};
use crate::entity::chat::items::{Tone, clean_output, duration, mixed, result, step_result, tail_lines, tally, verb};
use crate::entity::chat::{Entry, EntryKind, FileRef, StepKind, StepState, StepStatus};
use crate::entity::geom::Rect;
use crate::entity::i18n::tr;
use crate::entity::style::glyph;
use crate::entity::text::markdown;

/// Altezza di una riga.
pub const ROW_H: f32 = 24.0;
/// Inizio del testo dopo l'icona, e rientro di ciò che si apre sotto.
pub(super) const INDENT: f32 = 22.0;
/// Uscita di un comando mostrata: le ultime righe, al massimo tanti byte.
pub(super) const MAX_LINES: usize = 200;
pub(super) const MAX_BYTES: usize = 16 * 1024;

pub(super) fn icon(kind: StepKind) -> char {
    match kind {
        StepKind::Read | StepKind::Other => glyph::DOCUMENT,
        StepKind::Search => glyph::SEARCH,
        StepKind::Execute => glyph::COMMAND_PROMPT,
        StepKind::Edit => glyph::EDIT,
        StepKind::Delete => glyph::DELETE,
        StepKind::Move => glyph::SWITCH,
        StepKind::Fetch => glyph::GLOBE,
        StepKind::Task => glyph::PEOPLE,
        StepKind::Tool => glyph::REPAIR,
    }
}

/// Riga da disegnare.
struct Row<'a> {
    /// Rientro della riga.
    x: f32,
    icon: Option<char>,
    verb: &'a str,
    /// Su cosa lavora, con il file da aprire se è un file.
    names: Vec<(String, Option<Action>)>,
    result: (String, Tone),
    /// Cosa apre o chiude e com'è adesso.
    toggle: Option<(Fold, bool)>,
}

/// Disegna la riga in `b.y`, che avanza; `true` se i nomi non ci stanno per intero.
fn row(b: &mut Builder, row: Row) -> bool {
    let (y, h, w, gap) = (b.y, b.z(ROW_H), b.cx.width, b.z(8.0));
    if let Some((fold, open)) = row.toggle {
        b.hot(Rect::new(row.x, y, w - row.x, h), Action::Toggle(fold, !open), Look::Fill);
        b.deco(Deco::Glyph { code: glyph::tree_arrow(open), x: w - b.z(14.0), y, w: b.z(12.0), h, size: b.z(8.0), c: Paint::Muted });
    }
    b.block.open |= matches!(row.toggle, Some((Fold::Row(_), true)));
    let mut x = row.x;
    if let Some(code) = row.icon {
        b.deco(Deco::Glyph { code, x, y, w: b.z(14.0), h, size: b.z(13.0), c: Paint::Muted });
        x += b.z(INDENT);
    }
    // Un testo che non ha posto conta lo stesso fra i pezzi della riga, vuoto.
    let blank = |b: &mut Builder, mark: usize, text: &str, join| {
        if b.block.doc.pieces.len() == mark && !text.is_empty() {
            b.piece(String::new(), Body::Mono(Vec::new()), Rect::new(x, y, 0.0, h), Paint::Muted, join);
        }
    };
    let mark = b.block.doc.pieces.len();
    let verb_w = if row.verb.is_empty() { 0.0 } else { b.label(row.verb, x, y, h, w - x - b.z(20.0), false, Paint::Muted, "\n") + gap };
    blank(b, mark, row.verb, "\n");
    let x = x + verb_w;
    // L'esito sta a destra, ma in un pane stretto lascia il posto al nome.
    let right = w - b.z(22.0);
    let (text, tone) = &row.result;
    let ink = match tone {
        Tone::Plain => Paint::Muted,
        Tone::Good => Paint::Ok,
        Tone::Bad => Paint::Err,
    };
    let room = right - x;
    let result_w = if row.names.is_empty() { room } else { (room * 0.45).min(room - b.z(80.0)) };
    let mark = b.block.doc.pieces.len();
    let used = b.label(text, right, y, h, result_w, true, ink, " ");
    blank(b, mark, text, " ");
    // Nell'ordine di lettura l'esito viene dopo i nomi.
    let result = (b.block.doc.pieces.len() > mark).then(|| b.block.doc.pieces.pop()).flatten();

    let all = row.names.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>().join(", ");
    let max_w = right - x - if used > 0.0 { used + b.z(12.0) } else { 0.0 };
    let join = if row.verb.is_empty() { "\n" } else { " " };
    let mark = b.block.doc.pieces.len();
    let shown = b.mono(&all, x, y, h, max_w, Paint::Fg, join);
    blank(b, mark, &all, join);
    let adv = b.block.doc.code_adv;
    let mut nx = x;
    for (name, action) in row.names {
        let nw = cols(&name) as f32 * adv;
        if let Some(action) = action.filter(|_| nx < x + shown) {
            b.hot(Rect::new(nx, y + b.z(3.0), nw.min(x + shown - nx), h - b.z(6.0)), action, Look::Underline);
        }
        nx += nw + 2.0 * adv;
    }
    b.block.doc.pieces.extend(result);
    b.y += h;
    shown + 0.5 < cols(&all) as f32 * adv
}

fn open_file(f: &FileRef) -> Action {
    Action::File { path: f.path.clone(), line: f.line }
}

/// Nomi da mostrare nella riga: i file per nome, il resto con la prima riga del titolo.
pub(super) fn names(s: &StepState) -> Vec<(String, Option<Action>)> {
    if !s.step.files.is_empty() {
        return s.step.files.iter().map(|f| (file_name(&f.path).to_string(), Some(open_file(f)))).collect();
    }
    let mut lines = s.step.title.lines().map(str::trim).filter(|l| !l.is_empty());
    let Some(first) = lines.next() else { return Vec::new() };
    let first = clean_output(first);
    vec![(if lines.next().is_some() { format!("{first} …") } else { first }, None)]
}

/// Riga che riassume dei passi vicini.
pub(super) struct Head {
    icon: char,
    pub verb: String,
    pub names: Vec<(String, Option<Action>)>,
}

/// Passi che un verbo riassume: cosa hanno fatto e su cosa. Altrimenti quanti per tipo, e quello in
/// corso.
pub(super) fn head(steps: &[(&StepState, u64)]) -> Head {
    if mixed(steps) {
        let now = steps.iter().rev().find(|(s, _)| s.status == StepStatus::Running);
        let kind = steps[0].0.step.kind;
        let icon = if steps.iter().all(|(s, _)| s.step.kind == kind) { icon(kind) } else { glyph::REPAIR };
        return Head { icon, verb: tally(steps), names: now.map_or(Vec::new(), |(s, _)| names(s)) };
    }
    let mut all: Vec<(String, Option<Action>)> = Vec::new();
    for n in steps.iter().flat_map(|(s, _)| names(s)) {
        if !all.contains(&n) {
            all.push(n);
        }
    }
    let kind = steps.first().map_or(StepKind::Other, |(s, _)| s.step.kind);
    Head { icon: icon(kind), verb: verb(kind, all.len() > 1).to_string(), names: all }
}

/// Riga di un passo dentro un gruppo aperto: come [`head`], con i percorsi interi.
pub(super) fn inner(s: &StepState) -> Head {
    let mut names = names(s);
    for (n, f) in names.iter_mut().zip(&s.step.files) {
        n.0 = located(f);
    }
    Head { icon: icon(s.step.kind), verb: verb(s.step.kind, names.len() > 1).to_string(), names }
}

/// Passi vicini: una riga per tutti e, aperta, una riga per ciascuno che si apre a sua volta. Un
/// passo da solo mostra subito il suo dettaglio.
pub fn group(b: &mut Builder, first: usize, entries: &[Entry]) {
    let steps: Vec<(&StepState, u64)> = steps_of(entries).map(|(_, s, at)| (s, at)).collect();
    let Some(&(one, _)) = steps.first() else { return };
    let many = parts_of(entries).count() > 1;
    // I passi di un subagente stanno rientrati sotto il suo.
    let x = if one.step.parent.is_some() { b.z(INDENT) } else { 0.0 };
    let can_open = many || has_detail(one);
    let open = can_open && b.cx.is_open(first, false);
    let h = head(&steps);
    let toggle = can_open.then_some((Fold::Row(first), open));
    let cut = row(b, Row { x, icon: Some(h.icon), verb: &h.verb, names: h.names, result: result(&steps), toggle });
    if !open {
        return;
    }
    let x = x + b.z(INDENT);
    if !many {
        files(b, one, x);
        detail(b, one, x, cut);
    } else {
        for (i, part) in parts_of(entries) {
            match part {
                Part::Step(s, at) => inner_row(b, first, first + i, s, at, x),
                Part::Thought(text, ms) => thought(b, Fold::Step(first, first + i), text, ms, x),
            }
        }
    }
    b.y += b.z(6.0);
}

/// Riga del passo `index` dentro la riga `first`, con il suo dettaglio se è aperto.
pub(super) fn inner_row(b: &mut Builder, first: usize, index: usize, s: &StepState, at: u64, x: f32) {
    let fold = Fold::Step(first, index);
    let open = has_more(s) && b.cx.open.is(fold, false);
    let h = inner(s);
    let toggle = has_more(s).then_some((fold, open));
    let cut = row(b, Row { x, icon: Some(h.icon), verb: &h.verb, names: h.names, result: step_result(s, at), toggle });
    if open {
        detail(b, s, x + b.z(INDENT), cut);
        b.y += b.z(6.0);
    }
}

/// Passi di una riga: posto fra i suoi blocchi, passo, inizio.
pub(super) fn steps_of(entries: &[Entry]) -> impl Iterator<Item = (usize, &StepState, u64)> {
    entries.iter().enumerate().filter_map(|(i, e)| match &e.kind {
        EntryKind::Step(s) => Some((i, s, e.at)),
        _ => None,
    })
}

/// Riga dentro un gruppo aperto.
pub(super) enum Part<'a> {
    /// Passo e quando è cominciato.
    Step(&'a StepState, u64),
    /// Ragionamento e quanto è durato, in millisecondi.
    Thought(&'a str, u64),
}

/// Righe di un gruppo aperto, con il posto fra i suoi blocchi. Un ragionamento di cui l'agente non
/// dà il testo non serve.
pub(super) fn parts_of(entries: &[Entry]) -> impl Iterator<Item = (usize, Part<'_>)> {
    entries.iter().enumerate().filter_map(|(i, e)| match &e.kind {
        EntryKind::Step(s) => Some((i, Part::Step(s, e.at))),
        EntryKind::Thinking { text, ended: Some(end), .. } if !text.trim().is_empty() => Some((i, Part::Thought(text, end.saturating_sub(e.at)))),
        _ => None,
    })
}

/// C'è altro da leggere oltre ai file.
pub(super) fn has_more(s: &StepState) -> bool {
    !s.output.trim().is_empty() || s.step.detail.as_deref().is_some_and(|d| !d.trim().is_empty()) || s.step.title.trim().contains('\n')
}

pub(super) fn has_detail(s: &StepState) -> bool {
    has_more(s) || !s.step.files.is_empty()
}

/// Percorso con la riga, se c'è.
pub(super) fn located(f: &FileRef) -> String {
    f.line.map_or(f.path.clone(), |l| format!("{}:{l}", f.path))
}

/// Percorsi interi dei file di un passo.
fn files(b: &mut Builder, s: &StepState, x: f32) {
    let w = b.cx.width - x;
    for f in &s.step.files {
        let text = located(f);
        let (y, h) = (b.y, b.z(20.0));
        let shown = b.mono(&text, x, y, h, w, Paint::Muted, "\n");
        if shown > 0.0 {
            b.hot(Rect::new(x, y, shown, h), open_file(f), Look::Underline);
        }
        b.y += h;
    }
}

/// Ciò che si apre sotto un passo: comando intero se nella riga non ci stava (`cut`), descrizione
/// o parametri, uscita.
fn detail(b: &mut Builder, s: &StepState, x: f32, cut: bool) {
    let w = b.cx.width - x;
    let title = s.step.title.trim();
    if s.step.files.is_empty() && (cut || title.contains('\n')) && !title.is_empty() {
        b.y += b.z(2.0);
        terminal(b, title, x, w, Paint::Fg);
        b.y += b.z(4.0);
    }
    if let Some(d) = s.step.detail.as_deref().map(str::trim).filter(|d| !d.is_empty()) {
        if s.step.kind == StepKind::Tool {
            b.y += b.z(2.0);
            terminal(b, d, x, w, Paint::Muted);
        } else {
            b.y += b.para(d, x, w, b.z(b.style.body), false, Paint::Muted);
        }
        b.y += b.z(4.0);
    }
    if !s.output.trim().is_empty() {
        b.y += b.z(2.0);
        let (_, long) = tail_lines(&s.output, MAX_LINES, MAX_BYTES);
        if long || s.truncated {
            b.y += b.para(tr("Solo le ultime righe"), x, w, b.z(11.0), false, Paint::Muted);
        }
        terminal(b, &s.output, x, w, Paint::Fg);
    }
}

/// Riquadro con il testo di un programma, senza i codici del terminale.
pub fn terminal(b: &mut Builder, text: &str, x: f32, w: f32, ink: Paint) {
    let (text, _) = tail_lines(text, MAX_LINES, MAX_BYTES);
    let text = clean_output(text);
    let text = text.trim_matches('\n').trim_end();
    if !text.is_empty() {
        b.output(text, x, w, ink);
    }
}

/// Ragionamento finito, durato `ms`.
pub fn thinking(b: &mut Builder, first: usize, text: &str, ms: u64) {
    thought(b, Fold::Row(first), text, ms, 0.0);
}

fn thought(b: &mut Builder, fold: Fold, text: &str, ms: u64, x: f32) {
    let can_open = !text.trim().is_empty();
    let open = can_open && b.cx.open.is(fold, false);
    let time = if ms < 1000 { String::new() } else { duration(ms) };
    row(b, Row { x, icon: Some(glyph::THOUGHT), verb: tr("Ragionamento"), names: Vec::new(), result: (time, Tone::Plain), toggle: can_open.then_some((fold, open)) });
    if open {
        let x = x + b.z(INDENT);
        b.y += b.z(2.0);
        b.markdown(&markdown::parse(text.trim()), x, b.cx.width - x, Paint::Muted);
        b.y += b.z(6.0);
    }
}
