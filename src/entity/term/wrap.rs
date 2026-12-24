//! Unione delle righe mandate a capo solo per la larghezza del pane quando si copia una
//! selezione. Libghostty riunisce già le righe che marca come soft-wrapped (`row.wrap`);
//! quando è la shell o il programma a spezzare la riga (es. PSReadLine con un comando lungo)
//! la riga è piena fino all'ultima colonna ma non ha il segno di wrap. Qui sta la logica che
//! riconosce quelle righe, allarga il triplo click e ricostruisce i `\n` da togliere al testo
//! del formatter.

use libghostty_vt::screen::{Cell, CellSemanticContent, CellWide, TrackedGridRef};
use libghostty_vt::selection::Selection;
use libghostty_vt::terminal::{Point, PointCoordinate, PointSpace, Terminal};

/// Estremi di una selezione in coordinate di schermo (x, y) e se è a blocco.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct SelectionEnds {
    pub a: (u16, u32),
    pub b: (u16, u32),
    pub rectangle: bool,
}

/// Estremi tracciati della selezione attiva (seguono scroll e reflow come quelli del terminale).
pub(super) struct SelSpan {
    pub a: TrackedGridRef,
    pub b: TrackedGridRef,
    pub rectangle: bool,
}

/// Meta di una riga fisica della selezione, nell'ordine in cui il formatter la visita.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Row {
    /// Nessun carattere con testo nella porzione selezionata della riga.
    pub blank: bool,
    /// L'emulatore la marca come andata a capo (soft wrap): il formatter la unisce da sola.
    pub wrapped: bool,
    /// Riga piena di input del comando (OSC 133) e continuata dalla riga successiva senza
    /// marcatura di wrap: va riunita anche lei.
    pub fake_wrap: bool,
}

/// La riga `y` dello schermo continua sulla successiva (soft wrap dell'emulatore).
pub(super) fn row_wrapped(term: &Terminal<'_, '_>, y: u32) -> bool {
    term.grid_ref(Point::Screen(PointCoordinate { x: 0, y }))
        .and_then(|g| g.row())
        .and_then(|r| r.is_wrapped())
        .unwrap_or(false)
}

fn screen_cell(term: &Terminal<'_, '_>, x: u16, y: u32) -> Option<Cell> {
    term.grid_ref(Point::Screen(PointCoordinate { x, y })).ok()?.cell().ok()
}

/// L'ultima cella della riga `y` è occupata (testo o coda di un carattere largo) ed è
/// parte dell'input del comando (OSC 133).
fn row_ends_in_input(term: &Terminal<'_, '_>, cols: u16, y: u32) -> bool {
    let last = cols.saturating_sub(1);
    let Some(cell) = screen_cell(term, last, y) else { return false };
    let wide = cell.wide().unwrap_or(CellWide::Narrow);
    let occupied = matches!(wide, CellWide::SpacerTail) || cell.has_text().unwrap_or(false);
    if !occupied {
        return false;
    }
    let semantic = if matches!(wide, CellWide::SpacerTail) && last > 0 {
        screen_cell(term, last - 1, y).and_then(|c| c.semantic_content().ok())
    } else {
        cell.semantic_content().ok()
    };
    semantic == Some(CellSemanticContent::Input)
}

/// La riga `y` è piena di input fino al bordo e la successiva comincia con input: è lo
/// stesso comando andato a capo per la larghezza del pane, con o senza marcatura di wrap
/// dell'emulatore (PSReadLine e simili spezzano le righe piene spostando il cursore).
fn input_wrap_continues(term: &Terminal<'_, '_>, cols: u16, y: u32) -> bool {
    if !row_ends_in_input(term, cols, y) {
        return false;
    }
    let Some(first) = screen_cell(term, 0, y + 1) else { return false };
    first.has_text().unwrap_or(false) && first.semantic_content().ok() == Some(CellSemanticContent::Input)
}

/// La riga `y` continua sulla successiva solo per larghezza ma l'emulatore non l'ha
/// marcata come soft wrap: il formatter da solo non la unirebbe.
pub(super) fn row_fake_wrapped(term: &Terminal<'_, '_>, cols: u16, y: u32) -> bool {
    !row_wrapped(term, y) && input_wrap_continues(term, cols, y)
}

/// Coordinate di schermo degli estremi di `sel`, per tracciarli oltre scroll e reflow.
pub(super) fn selection_ends(term: &Terminal<'_, '_>, sel: &Selection<'_>) -> Option<SelectionEnds> {
    let a = term.point_from_grid_ref(&sel.start(), PointSpace::Screen).ok().flatten()?;
    let b = term.point_from_grid_ref(&sel.end(), PointSpace::Screen).ok().flatten()?;
    Some(SelectionEnds { a: (a.x, a.y), b: (b.x, b.y), rectangle: sel.is_rectangle() })
}

pub(super) fn selection_from_ends<'t>(
    term: &'t Terminal<'_, '_>,
    ends: SelectionEnds,
) -> Option<Selection<'t>> {
    let start = term.grid_ref(Point::Screen(PointCoordinate { x: ends.a.0, y: ends.a.1 })).ok()?;
    let end = term.grid_ref(Point::Screen(PointCoordinate { x: ends.b.0, y: ends.b.1 })).ok()?;
    Some(Selection::new(start, end, ends.rectangle))
}

fn first_input_cell_x(term: &Terminal<'_, '_>, cols: u16, y: u32) -> Option<u16> {
    for x in 0..cols {
        let cell = screen_cell(term, x, y)?;
        if cell.semantic_content().ok() != Some(CellSemanticContent::Input) || !cell.has_text().unwrap_or(false) {
            continue;
        }
        if matches!(cell.codepoint().ok()?, 0 | 0x20 | 0x09) {
            continue;
        }
        return Some(x);
    }
    None
}

fn last_input_cell_x(term: &Terminal<'_, '_>, cols: u16, y: u32) -> Option<u16> {
    for x in (0..cols).rev() {
        let cell = screen_cell(term, x, y)?;
        if cell.semantic_content().ok() != Some(CellSemanticContent::Input) || !cell.has_text().unwrap_or(false) {
            continue;
        }
        if matches!(cell.codepoint().ok()?, 0 | 0x20 | 0x09) {
            continue;
        }
        return Some(x);
    }
    None
}

/// Estremi di una selezione da triplo click allargati a tutto il comando andato a capo per
/// larghezza: `selectLine` di libghostty segue solo i soft wrap marcati, non le righe piene
/// spezzate dalla shell o dal programma (PSReadLine). `None` se la selezione non va allargata.
pub(super) fn expanded_line_ends(
    term: &Terminal<'_, '_>,
    cols: u16,
    sel: &Selection<'_>,
) -> Option<SelectionEnds> {
    let ends = selection_ends(term, sel)?;
    if ends.rectangle {
        return None;
    }
    let ((mut ax, mut ay), (mut bx, mut by)) = if (ends.a.1, ends.a.0) <= (ends.b.1, ends.b.0) {
        (ends.a, ends.b)
    } else {
        (ends.b, ends.a)
    };
    let mut top = ay;
    while top > 0 && input_wrap_continues(term, cols, top - 1) {
        top -= 1;
    }
    let mut bottom = by;
    while input_wrap_continues(term, cols, bottom) {
        bottom += 1;
    }
    if top == ay && bottom == by {
        return None;
    }
    if top != ay {
        ax = first_input_cell_x(term, cols, top)?;
        ay = top;
    }
    if bottom != by {
        bx = last_input_cell_x(term, cols, bottom)?;
        by = bottom;
    }
    Some(SelectionEnds { a: (ax, ay), b: (bx, by), rectangle: false })
}

/// Fine riga da togliere al testo del formatter per unire le righe piene di input non
/// marcate come wrap dall'emulatore. `None` se non ce ne sono o se la selezione è a blocco /
/// non tracciata.
pub(super) fn fake_wrap_newlines(
    term: &Terminal<'_, '_>,
    cols: u16,
    a: &TrackedGridRef,
    b: &TrackedGridRef,
    rectangle: bool,
) -> Option<(usize, Vec<usize>)> {
    if rectangle {
        return None;
    }
    let a = a.point(PointSpace::Screen).ok().flatten()?;
    let b = b.point(PointSpace::Screen).ok().flatten()?;
    let ((x0, y0), (x1, y1)) = if (a.y, a.x) <= (b.y, b.x) {
        ((a.x, a.y), (b.x, b.y))
    } else {
        ((b.x, b.y), (a.x, a.y))
    };
    if y0 >= y1 {
        return None;
    }
    let mut rows = Vec::with_capacity((y1 - y0 + 1) as usize);
    for y in y0..=y1 {
        let mut start = if y == y0 { x0 } else { 0 };
        let end = if y == y1 { x1 } else { cols.saturating_sub(1) };
        if start >= cols || end >= cols || start > end {
            return None;
        }
        if y == y0 && start > 0 {
            match screen_cell(term, start, y)?.wide().ok()? {
                CellWide::SpacerHead => return None,
                CellWide::SpacerTail => start -= 1,
                _ => {}
            }
        }
        if y == y1 && matches!(screen_cell(term, end, y)?.wide().ok()?, CellWide::SpacerHead) {
            return None;
        }
        let mut blank = true;
        for x in start..=end {
            if screen_cell(term, x, y)?.has_text().unwrap_or(false) {
                blank = false;
                break;
            }
        }
        rows.push(Row { blank, wrapped: row_wrapped(term, y), fake_wrap: false });
    }
    let mut any_fake = false;
    for i in 0..rows.len() - 1 {
        let y = y0 + i as u32;
        let fake = !rows[i].blank && !rows[i + 1].blank && row_fake_wrapped(term, cols, y);
        rows[i].fake_wrap = fake;
        any_fake |= fake;
    }
    if !any_fake {
        return None;
    }
    Some(newlines_to_remove(&rows))
}

/// Numero totale di `\n` che il formatter (plain, `unwrap=true`, `trim=false`) emette per
/// queste righe, e indici (0-based, in ordine di comparsa) di quelli da togliere per unire le
/// righe con `fake_wrap`.
///
/// Il formatter accumula le righe vuote e i fine riga delle righe non soft-wrapped, poi li
/// emette prima della prossima riga con testo; così un confine `fake_wrap` non marcato dal
/// terminale corrisponde esattamente al `\n` subito prima del testo della riga successiva.
pub fn newlines_to_remove(rows: &[Row]) -> (usize, Vec<usize>) {
    let mut blank_rows = 0usize;
    let mut newlines = 0usize;
    let mut remove = Vec::new();
    for (i, row) in rows.iter().enumerate() {
        if row.blank {
            blank_rows += 1;
            continue;
        }
        if blank_rows > 0 {
            newlines += blank_rows;
            blank_rows = 0;
        }
        if i > 0 {
            let prev = rows[i - 1];
            if prev.fake_wrap && !prev.blank && !prev.wrapped && newlines > 0 {
                remove.push(newlines - 1);
            }
        }
        if !row.wrapped {
            blank_rows += 1;
        }
    }
    (newlines, remove)
}

/// Toglie dall'output del formatter i `\n` agli indici `remove` (contando i newline in
/// ordine). `None` se l'output non ha esattamente `expected` newline (in quel caso il
/// chiamante torna al testo del formatter senza modifiche).
pub fn drop_newlines(text: &str, expected: usize, remove: &[usize]) -> Option<String> {
    if text.bytes().filter(|&b| b == b'\n').count() != expected {
        return None;
    }
    let mut out = String::with_capacity(text.len());
    let mut seen = 0usize;
    let mut next_remove = 0usize;
    for ch in text.chars() {
        if ch == '\n' {
            if next_remove < remove.len() && remove[next_remove] == seen {
                next_remove += 1;
                seen += 1;
                continue;
            }
            seen += 1;
        }
        out.push(ch);
    }
    (next_remove == remove.len()).then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(blank: bool, wrapped: bool, fake_wrap: bool) -> Row {
        Row { blank, wrapped, fake_wrap }
    }

    #[test]
    fn real_lines_keep_their_newlines() {
        let rows = [row(false, false, false), row(false, false, false)];
        assert_eq!(newlines_to_remove(&rows), (1, vec![]));
        assert_eq!(drop_newlines("uno\ndue", 1, &[]).as_deref(), Some("uno\ndue"));
    }

    #[test]
    fn soft_wrapped_rows_have_no_newline() {
        let rows = [row(false, true, false), row(false, false, false)];
        assert_eq!(newlines_to_remove(&rows), (0, vec![]));
        assert_eq!(drop_newlines("unadue", 0, &[]).as_deref(), Some("unadue"));
    }

    #[test]
    fn fake_wrap_removes_the_newline_before_the_continuation() {
        let rows = [row(false, false, true), row(false, false, false)];
        let (expected, remove) = newlines_to_remove(&rows);
        assert_eq!((expected, remove.clone()), (1, vec![0]));
        assert_eq!(drop_newlines("prima\nseconda", expected, &remove).as_deref(), Some("primaseconda"));
    }

    #[test]
    fn fake_wrap_chain_and_real_lines() {
        // tre righe unite, poi due righe vere, poi una vuota, poi un'altra riga vera
        let rows = [
            row(false, false, true),
            row(false, false, true),
            row(false, false, false),
            row(false, false, false),
            row(true, false, false),
            row(false, false, false),
        ];
        let (expected, remove) = newlines_to_remove(&rows);
        assert_eq!(expected, 5);
        assert_eq!(remove, vec![0, 1]);
        let out = drop_newlines("a\nb\nc\nd\n\ne", expected, &remove).unwrap();
        assert_eq!(out, "abc\nd\n\ne");
    }

    #[test]
    fn blank_rows_before_a_fake_wrap_do_not_shift_the_index() {
        let rows = [
            row(true, false, false),
            row(false, false, true),
            row(false, false, false),
            row(false, false, false),
        ];
        let (expected, remove) = newlines_to_remove(&rows);
        // \n iniziale per la riga vuota, \n fra le due righe unite (da togliere), \n vero
        assert_eq!((expected, remove.clone()), (3, vec![1]));
        let out = drop_newlines("\na\nb\nc", expected, &remove).unwrap();
        assert_eq!(out, "\nab\nc");
    }

    #[test]
    fn mismatched_output_is_refused() {
        assert!(drop_newlines("senza newline", 1, &[0]).is_none());
        assert!(drop_newlines("a\nb", 1, &[1]).is_none());
    }
}
