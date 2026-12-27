//! Scheda di un file modificato dall'agente: nome, righe aggiunte e tolte, differenze.

use super::block::{Action, Builder, Fold, Look, cols, cut_cols};
use crate::boundary::ui::rich::{Body, Deco, HBAR, Paint, Piece, Region};
use crate::entity::chat::{ChangeKind, FileChange, LineKind};
use crate::entity::geom::Rect;
use crate::entity::i18n::{fill, tr};
use crate::entity::style::{RADIUS_CONTROL, glyph};
use crate::entity::text::buffer::TAB;
use crate::entity::text::syntax::Tok;

const HEAD_H: f32 = 28.0;
const LINE_H: f32 = 18.0;
/// Fine della colonna dei numeri di riga, segno e inizio del testo.
const NUM_W: f32 = 28.0;
const SIGN_X: f32 = 38.0;
const TEXT_X: f32 = 54.0;
/// Oltre queste righe la scheda nasce chiusa.
const OPEN_LINES: usize = 30;
/// Righe mostrate al massimo: il resto è in «Apri diff».
pub(super) const MAX_LINES: usize = 1000;
/// Colonne mostrate di una riga: i file minificati ne hanno milioni.
pub(super) const MAX_COLS: usize = 1000;
/// Gli stessi limiti per una modifica da approvare: lì il resto non sta da nessun'altra parte.
const MAX_LINES_WHOLE: usize = 20_000;
const MAX_COLS_WHOLE: usize = 5000;

pub(super) fn lines(f: &FileChange) -> usize {
    f.diff.hunks.iter().map(|h| h.lines.len()).sum()
}

pub(super) fn opens(f: &FileChange) -> bool {
    (1..=OPEN_LINES).contains(&lines(f))
}

pub fn guess(f: &FileChange) -> f32 {
    HEAD_H + if opens(f) { lines(f) as f32 * LINE_H + 8.0 } else { 0.0 }
}

/// Nome mostrato e percorso da aprire.
pub(super) fn title(f: &FileChange) -> (String, &str) {
    match &f.kind {
        ChangeKind::Rename(to) => (format!("{} → {to}", f.path), to),
        _ => (f.path.clone(), &f.path),
    }
}

/// Modifica già fatta; `first` è il blocco da aprire e chiudere.
pub fn card(b: &mut Builder, first: usize, f: &FileChange) {
    draw(b, Some(first), f);
}

/// Modifica da approvare: sempre aperta e intera, senza niente da premere (il file non è ancora
/// cambiato).
pub(super) fn proposal(b: &mut Builder, f: &FileChange) {
    draw(b, None, f);
}

/// In [`proposal`] ne resta fuori una parte.
pub(super) fn is_cut(f: &FileChange) -> bool {
    lines(f) > MAX_LINES_WHOLE || f.diff.hunks.iter().flat_map(|h| &h.lines).any(|l| cols(&expand_tabs(&l.text)) > MAX_COLS_WHOLE)
}

fn draw(b: &mut Builder, first: Option<usize>, f: &FileChange) {
    let (w, h) = (b.cx.width, b.z(HEAD_H));
    let can_open = lines(f) > 0;
    let open = can_open && first.is_none_or(|i| b.cx.is_open(i, opens(f)));
    b.block.open = open;
    let (name, path) = title(f);
    // Bordo intorno a tutto: l'altezza si sa alla fine.
    let border = b.block.doc.decos.len();
    b.deco(Deco::Outline { x: 0.5, y: 0.5, w: w - 1.0, h: 0.0, c: Paint::Border, r: RADIUS_CONTROL });
    if can_open && let Some(first) = first {
        b.hot(Rect::new(1.0, 1.0, w - 2.0, h - 1.0), Action::Toggle(Fold::Row(first), !open), Look::Fill);
        b.deco(Deco::Glyph { code: glyph::tree_arrow(open), x: b.z(10.0), y: 0.0, w: b.z(10.0), h, size: b.z(8.0), c: Paint::Muted });
    }

    // Da destra: conteggi, cosa è successo al file, «Apri diff». In un pane stretto resta il nome.
    let mut right = w - b.z(10.0);
    let from = b.block.doc.pieces.len();
    let (added, removed) = f.diff.counts();
    for (n, sign, ink) in [(removed, '−', Paint::Err), (added, '+', Paint::Ok)] {
        if n > 0 {
            right -= b.label(&format!("{sign}{n}"), right, 0.0, h, b.z(80.0), true, ink, " ") + b.z(8.0);
        }
    }
    let kind = match f.kind {
        ChangeKind::Add => tr("nuovo"),
        ChangeKind::Delete => tr("eliminato"),
        ChangeKind::Modify | ChangeKind::Rename(_) => "",
    };
    if !kind.is_empty() && w > b.z(300.0) {
        right -= b.label(kind, right, 0.0, h, b.z(120.0), true, Paint::Muted, " ") + b.z(8.0);
    }
    let mut diff = None;
    if first.is_some() && w > b.z(400.0) {
        let dw = b.label(tr("Apri diff"), right, 0.0, h, b.z(120.0), true, Paint::Muted, " ");
        diff = Some(Rect::new(right - dw, b.z(4.0), dw, h - b.z(8.0)));
        right -= dw + b.z(8.0);
    }
    // Nell'ordine di lettura il nome viene prima, e ciò che sta a destra da sinistra a destra.
    let mut after = b.block.doc.pieces.split_off(from);
    after.reverse();
    let x = b.z(if first.is_some() { 28.0 } else { 10.0 });
    let nw = b.mono(&name, x, 0.0, h, right - x - b.z(4.0), Paint::Fg, "\n");
    if first.is_some() && nw > 0.0 && f.kind != ChangeKind::Delete {
        b.hot(Rect::new(x, b.z(5.0), nw, h - b.z(10.0)), Action::File { path: path.to_string(), line: f.diff.first_line() }, Look::Underline);
    }
    b.block.doc.pieces.extend(after);
    if let Some(r) = diff {
        b.hot(r, Action::Diff(path.to_string()), Look::Underline);
    }
    b.y = h;
    if open {
        diff_lines(b, f, first.is_none());
    }
    if let Some((Deco::Outline { h, .. }, _)) = b.block.doc.decos.get_mut(border) {
        *h = b.y - 1.0;
    }
}

pub(super) fn expand_tabs(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut col = 0;
    for c in text.chars().filter(|c| *c == '\t' || !c.is_control()) {
        if c == '\t' {
            let n = TAB - col % TAB;
            out.extend(std::iter::repeat_n(' ', n));
            col += n;
        } else {
            out.push(c);
            col += crate::entity::text::buffer::char_cols(c);
        }
    }
    out
}

fn diff_lines(b: &mut Builder, f: &FileChange, whole: bool) {
    let (max_lines, max_cols) = if whole { (MAX_LINES_WHOLE, MAX_COLS_WHOLE) } else { (MAX_LINES, MAX_COLS) };
    let (w, lh, tx) = (b.cx.width, b.z(LINE_H), b.z(TEXT_X));
    let adv = b.block.doc.code_adv;
    b.deco(Deco::Fill { x: 1.0, y: b.y, w: w - 2.0, h: 1.0, c: Paint::Border, r: 0.0 });
    b.y += b.z(4.0);
    let top = b.y;
    let mut left = max_lines;
    let mut widest = 0;
    let mut texts: Vec<(String, f32)> = Vec::new();
    for (i, hunk) in f.diff.hunks.iter().enumerate() {
        if left == 0 {
            break;
        }
        if i > 0 {
            b.deco(Deco::Mono { text: "⋯".into(), x: b.z(SIGN_X), y: b.y, h: lh, c: Paint::Muted });
            b.y += lh;
        }
        let (mut old, mut new) = (hunk.old_start, hunk.new_start);
        for l in hunk.lines.iter().take(left) {
            let (n, sign, band, ink) = match l.kind {
                LineKind::Same => (new, "", None, Paint::Muted),
                LineKind::Added => (new, "+", Some(Paint::Added), Paint::Ok),
                LineKind::Removed => (old, "−", Some(Paint::Removed), Paint::Err),
            };
            old += u32::from(l.kind != LineKind::Added);
            new += u32::from(l.kind != LineKind::Removed);
            if let Some(c) = band {
                b.deco(Deco::Fill { x: 1.0, y: b.y, w: w - 2.0, h: lh, c, r: 0.0 });
            }
            let num = n.to_string();
            b.deco(Deco::Mono { x: b.z(NUM_W) - num.len() as f32 * adv, text: num, y: b.y, h: lh, c: Paint::Muted });
            if !sign.is_empty() {
                b.deco(Deco::Mono { text: sign.into(), x: b.z(SIGN_X), y: b.y, h: lh, c: ink });
            }
            let text = cut_cols(&expand_tabs(&l.text), max_cols);
            widest = widest.max(cols(&text));
            texts.push((text, b.y));
            b.y += lh;
        }
        left = left.saturating_sub(hunk.lines.len());
    }
    // Il testo scorre di lato, numeri e segni restano fermi.
    let view = (w - tx - 1.0).max(1.0);
    let content_w = widest as f32 * adv + b.z(10.0);
    let mut region = None;
    if content_w > view + 0.5 {
        region = Some(b.block.doc.regions.len());
        let scroll = b.old_scroll(0).min(content_w - view);
        b.block.doc.regions.push(Region { x: tx, y: top, w: view, h: b.y - top, content_w, scroll });
        b.y += HBAR;
    }
    for (text, y) in texts {
        let tw = (cols(&text) as f32 * adv).max(1.0);
        b.block.doc.pieces.push(Piece {
            body: Body::Mono(vec![(text.clone(), Tok::Text)]),
            text,
            x: tx,
            y,
            w: tw,
            h: lh,
            ink: Paint::Fg,
            join: "\n",
            region,
            code: Vec::new(),
            links: Vec::new(),
            toggle: None,
        });
    }
    let more = lines(f).saturating_sub(max_lines);
    if more > 0 {
        let y = b.y;
        b.label(&fill("altre righe: {}", &[&more.to_string()]), tx, y, lh, view, false, Paint::Muted, "\n");
        b.y += lh;
    }
    b.y += b.z(4.0);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::chat::FileDiff;

    #[test]
    fn small_changes_start_open() {
        let change = |n: usize| FileChange { path: "a.rs".into(), diff: FileDiff::from_texts("", &"x\n".repeat(n)), ..Default::default() };
        assert!(opens(&change(3)) && opens(&change(30)));
        assert!(!opens(&change(31)) && !opens(&change(0)));
        assert_eq!(guess(&change(500)), HEAD_H);
    }

    #[test]
    fn a_rename_opens_the_new_path() {
        let f = FileChange { path: "a.rs".into(), kind: ChangeKind::Rename("b.rs".into()), ..Default::default() };
        assert_eq!(title(&f), ("a.rs → b.rs".into(), "b.rs"));
    }

    #[test]
    fn tabs_become_spaces() {
        assert_eq!(expand_tabs("\tif x {\r"), format!("{}if x {{", " ".repeat(TAB)));
        assert_eq!(expand_tabs("ab\tc").len(), TAB + 1);
    }
}
