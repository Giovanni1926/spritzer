//! Tooltip dei pulsanti: riquadro con una breve descrizione (e la scorciatoia) sotto o sopra il
//! pulsante, nei colori del tema, disegnato sopra a tutto. Quando mostrarlo lo decide
//! `control::app` (src/control/app/tooltip.rs).

use crate::boundary::platform::gfx::{Draw, hex};
use crate::entity::layout::Rect;
use crate::entity::theme::Theme;

/// Altezza di una riga di testo (DIP).
const LINE_H: f32 = 18.0;
/// Margine verticale del riquadro (sopra + sotto).
const PAD_Y: f32 = 6.0;
/// Margine orizzontale del testo.
const PAD_X: f32 = 8.0;
/// Distanza dal pulsante.
const GAP: f32 = 4.0;
/// Distanza minima dai bordi della finestra.
const EDGE: f32 = 2.0;
/// Larghezza massima del riquadro (DIP): oltre, il testo va a capo.
pub const MAX_W: f32 = 420.0;

/// Altezza di un riquadro di `lines` righe.
fn height(lines: usize) -> f32 {
    lines.max(1) as f32 * LINE_H + PAD_Y
}

/// Va a capo sulle parole in modo che ogni riga sia larga al più `max_w` secondo `measure`
/// (parole più lunghe di una riga: spezzate per caratteri). Gli `\n` del testo sono a capo
/// obbligati. Restituisce sempre almeno una riga.
pub fn wrap(text: &str, max_w: f32, measure: &dyn Fn(&str) -> f32) -> Vec<String> {
    let mut out = Vec::new();
    for para in text.split('\n') {
        let mut line = String::new();
        for word in para.split_whitespace() {
            let cand = if line.is_empty() { word.to_string() } else { format!("{line} {word}") };
            if measure(&cand) <= max_w {
                line = cand;
                continue;
            }
            if !line.is_empty() {
                out.push(std::mem::take(&mut line));
            }
            // La parola da sola: se non entra, la si spezza per caratteri.
            let mut part = String::new();
            for c in word.chars() {
                part.push(c);
                if measure(&part) > max_w && part.chars().count() > 1 {
                    part.pop();
                    out.push(std::mem::take(&mut part));
                    part.push(c);
                }
            }
            line = part;
        }
        out.push(line);
    }
    out
}

/// Riquadro del tooltip per il pulsante `anchor`, con `lines` righe di cui la più larga è
/// `text_w`: centrato sotto il pulsante, sopra se sotto non c'è posto, sempre dentro la
/// finestra (`bounds` = larghezza e altezza in DIP).
pub fn place(anchor: Rect, text_w: f32, lines: usize, bounds: (f32, f32)) -> Rect {
    let (bw, bh) = bounds;
    let (w, h) = ((text_w + 2.0 * PAD_X).min((bw - 2.0 * EDGE).max(0.0)), height(lines));
    let x = (anchor.cx() - w / 2.0).min(bw - EDGE - w).max(EDGE);
    let below = anchor.y + anchor.h + GAP;
    let y = if below + h <= bh - EDGE { below } else { (anchor.y - GAP - h).max(EDGE) };
    Rect::new(x, y, w, h)
}

/// Riquadro e testo (con `\n` tra le righe già a capo) del tooltip di `anchor`: il testo va a
/// capo a [`MAX_W`] o alla larghezza della finestra, se minore.
pub fn layout(anchor: Rect, text: &str, bounds: (f32, f32), measure: &dyn Fn(&str) -> f32) -> (Rect, String) {
    let max_w = (MAX_W.min(bounds.0 - 2.0 * EDGE) - 2.0 * PAD_X).max(20.0);
    let lines = wrap(text, max_w, measure);
    let tw = lines.iter().map(|l| measure(l)).fold(0.0, f32::max);
    (place(anchor, tw, lines.len(), bounds), lines.join("\n"))
}

/// Disegna il tooltip nel riquadro calcolato da [`layout`]; `text` ha una riga per `\n`.
pub fn draw(d: &mut Draw, t: &Theme, r: Rect, text: &str) {
    // Raggio 4, `raised` con bordo `borderStrong`, ombra dei popup (#101).
    super::widgets::surface(d, t, r, crate::entity::style::Surface::Tooltip);
    d.push_clip(r.x, r.y, r.w, r.h);
    for (i, line) in text.split('\n').enumerate() {
        d.ui_text(line, r.x + PAD_X, r.y + 3.0 + i as f32 * LINE_H, (r.w - PAD_X).max(0.0), LINE_H + 3.0, hex(t.fg));
    }
    d.pop_clip();
}

// ---------- Riquadro dei suggerimenti (onboarding) ----------

/// Righe al massimo del testo di un suggerimento.
pub const BUBBLE_MAX_LINES: usize = 3;
/// Larghezza massima del riquadro del suggerimento (DIP).
const BUBBLE_W: f32 = 300.0;
/// Lato del pulsante «✕» in alto a destra.
const CLOSE_W: f32 = 16.0;
/// Altezza e mezza base della freccia.
const ARROW_H: f32 = 8.0;
const ARROW_HALF: f32 = 7.0;

/// Da che parte dell'ancora sta il riquadro.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Below,
    Above,
    RightOf,
    LeftOf,
}

/// Riquadro del suggerimento calcolato: rettangolo, righe di testo, freccia e «✕».
#[derive(Clone, Debug, PartialEq)]
pub struct Bubble {
    pub rect: Rect,
    pub lines: Vec<String>,
    pub side: Side,
    /// Punta della freccia (sul bordo dell'ancora) e i due vertici sul bordo del riquadro.
    pub tip: (f32, f32),
    pub base: [(f32, f32); 2],
    pub close: Rect,
}

/// Testo a capo su al massimo [`BUBBLE_MAX_LINES`] righe: se non ci sta, l'ultima finisce con «…».
fn bubble_lines(text: &str, max_w: f32, measure: &dyn Fn(&str) -> f32) -> Vec<String> {
    let mut lines = wrap(text, max_w, measure);
    if lines.len() > BUBBLE_MAX_LINES {
        lines.truncate(BUBBLE_MAX_LINES);
        let mut last = format!("{}…", lines[BUBBLE_MAX_LINES - 1].trim_end());
        while measure(&last) > max_w && last.chars().count() > 1 {
            last.pop(); // «…»
            last.pop();
            last.push('…');
        }
        lines[BUBBLE_MAX_LINES - 1] = last;
    }
    lines
}

/// Posiziona il riquadro del suggerimento vicino a `anchor`: sotto, altrimenti sopra, a destra o
/// a sinistra, la prima posizione che sta intera nella finestra (`bounds`, DIP); se nessuna ci
/// sta, sotto ma riportato dentro la finestra. La freccia punta al centro dell'ancora (tenuto
/// dentro il riquadro).
pub fn bubble(anchor: Rect, text: &str, bounds: (f32, f32), measure: &dyn Fn(&str) -> f32) -> Bubble {
    let (bw, bh) = bounds;
    let outer = BUBBLE_W.min((bw - 2.0 * EDGE).max(0.0));
    let max_w = (outer - 2.0 * PAD_X - CLOSE_W).max(40.0);
    let lines = bubble_lines(text, max_w, measure);
    let tw = lines.iter().map(|l| measure(l)).fold(0.0, f32::max);
    let w = (tw + 2.0 * PAD_X + CLOSE_W).min(outer);
    let h = lines.len() as f32 * LINE_H + 2.0 * PAD_Y;
    let cx = |x: f32| x.min(bw - EDGE - w).max(EDGE);
    let cy = |y: f32| y.min(bh - EDGE - h).max(EDGE);
    let fits = |r: &Rect| r.x >= EDGE && r.y >= EDGE && r.x + r.w <= bw - EDGE && r.y + r.h <= bh - EDGE;
    let gap = GAP + ARROW_H;
    let cands = [
        (Side::Below, Rect::new(cx(anchor.cx() - w / 2.0), anchor.y + anchor.h + gap, w, h)),
        (Side::Above, Rect::new(cx(anchor.cx() - w / 2.0), anchor.y - gap - h, w, h)),
        (Side::RightOf, Rect::new(anchor.x + anchor.w + gap, cy(anchor.cy() - h / 2.0), w, h)),
        (Side::LeftOf, Rect::new(anchor.x - gap - w, cy(anchor.cy() - h / 2.0), w, h)),
    ];
    let (side, mut rect) = cands.iter().copied().find(|(_, r)| fits(r)).unwrap_or((Side::Below, cands[0].1));
    rect.x = cx(rect.x);
    rect.y = cy(rect.y);
    let (tip, base) = match side {
        Side::Below | Side::Above => {
            let tx = anchor.cx().clamp(rect.x + ARROW_HALF + 4.0, (rect.x + rect.w - ARROW_HALF - 4.0).max(rect.x + ARROW_HALF + 4.0));
            let (by, ty) = if side == Side::Below { (rect.y, rect.y - ARROW_H) } else { (rect.y + rect.h, rect.y + rect.h + ARROW_H) };
            ((tx, ty), [(tx - ARROW_HALF, by), (tx + ARROW_HALF, by)])
        }
        Side::RightOf | Side::LeftOf => {
            let ty = anchor.cy().clamp(rect.y + ARROW_HALF + 4.0, (rect.y + rect.h - ARROW_HALF - 4.0).max(rect.y + ARROW_HALF + 4.0));
            let (bx, tx) = if side == Side::RightOf { (rect.x, rect.x - ARROW_H) } else { (rect.x + rect.w, rect.x + rect.w + ARROW_H) };
            ((tx, ty), [(bx, ty - ARROW_HALF), (bx, ty + ARROW_HALF)])
        }
    };
    let close = Rect::new(rect.x + rect.w - CLOSE_W - 4.0, rect.y + 4.0, CLOSE_W, CLOSE_W);
    Bubble { rect, lines, side, tip, base, close }
}

/// Disegna il riquadro del suggerimento: sfondo, freccia, testo e «✕» (rossa sotto il mouse).
pub fn draw_bubble(d: &mut Draw, t: &Theme, b: &Bubble, close_hover: bool) {
    let r = b.rect;
    // Come il tooltip, ma col bordo e la freccia `accent` (#101).
    super::widgets::surface_with(d, t, r, crate::entity::style::Surface::Tooltip, Some(t.accent));
    d.polyline(&[b.tip, b.base[0], b.base[1]], hex(t.accent), None);
    d.push_clip(r.x, r.y, r.w, r.h);
    for (i, line) in b.lines.iter().enumerate() {
        d.ui_text(line, r.x + PAD_X, r.y + PAD_Y + i as f32 * LINE_H, (r.w - PAD_X - CLOSE_W).max(0.0), LINE_H + 3.0, hex(t.fg));
    }
    super::widgets::close_glyph(d, t, b.close, crate::entity::style::glyph::Zone::Raised, close_hover);
    d.pop_clip();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn below_centered_and_inside_the_window() {
        let a = Rect::new(100.0, 0.0, 24.0, 28.0);
        let r = place(a, 60.0, 1, (800.0, 600.0));
        assert_eq!((r.x, r.y, r.w, r.h), (112.0 - 38.0, 32.0, 76.0, 24.0));
        // Pulsante sul bordo destro: il riquadro rientra.
        let r = place(Rect::new(780.0, 0.0, 20.0, 28.0), 100.0, 1, (800.0, 600.0));
        assert_eq!(r.x + r.w, 800.0 - EDGE);
        // Sul bordo sinistro.
        assert_eq!(place(Rect::new(0.0, 0.0, 10.0, 28.0), 100.0, 1, (800.0, 600.0)).x, EDGE);
    }

    #[test]
    fn above_when_no_room_below() {
        let a = Rect::new(100.0, 570.0, 24.0, 24.0);
        let r = place(a, 60.0, 1, (800.0, 600.0));
        assert_eq!(r.y, 570.0 - GAP - 24.0);
        // Testo più largo della finestra: si stringe alla finestra.
        let r = place(a, 2000.0, 1, (300.0, 600.0));
        assert_eq!((r.x, r.w), (EDGE, 300.0 - 2.0 * EDGE));
    }

    /// Larghezza finta: 10 DIP per carattere.
    fn m(s: &str) -> f32 {
        s.chars().count() as f32 * 10.0
    }

    #[test]
    fn wraps_on_words_and_breaks_long_ones() {
        assert_eq!(wrap("ciao a tutti", 1000.0, &m), ["ciao a tutti"]);
        assert_eq!(wrap("uno due tre", 70.0, &m), ["uno due", "tre"]);
        assert_eq!(wrap("a\nb", 1000.0, &m), ["a", "b"]);
        assert_eq!(wrap("abcdefghij", 40.0, &m), ["abcd", "efgh", "ij"]);
        assert_eq!(wrap("", 40.0, &m), [""]);
        assert!(wrap("x y z w", 30.0, &m).iter().all(|l| m(l) <= 30.0));
    }

    #[test]
    fn layout_wraps_and_stays_inside() {
        let long = "parola ".repeat(100);
        let anchor = Rect::new(10.0, 570.0, 180.0, 22.0);
        let (r, text) = layout(anchor, &long, (800.0, 600.0), &m);
        assert!(r.w <= MAX_W);
        assert!(text.lines().count() > 3);
        assert_eq!(r.h, height(text.lines().count()));
        assert!(r.x >= EDGE && r.y >= EDGE && r.y + r.h <= 600.0);
        // Finestra stretta: il riquadro non esce.
        let (r, _) = layout(anchor, &long, (200.0, 600.0), &m);
        assert!(r.x >= EDGE && r.x + r.w <= 200.0 - EDGE + 0.01);
    }

    fn bub(anchor: Rect, text: &str, bounds: (f32, f32)) -> Bubble {
        bubble(anchor, text, bounds, &m)
    }

    fn inside(r: Rect, bounds: (f32, f32)) -> bool {
        r.x >= EDGE && r.y >= EDGE && r.x + r.w <= bounds.0 - EDGE + 0.01 && r.y + r.h <= bounds.1 - EDGE + 0.01
    }

    #[test]
    fn bubble_sits_below_anchor_with_arrow_up() {
        let a = Rect::new(300.0, 40.0, 100.0, 30.0);
        let b = bub(a, "ciao a tutti", (800.0, 600.0));
        assert_eq!(b.side, Side::Below);
        assert!(b.rect.y >= a.y + a.h + ARROW_H);
        // La punta tocca il centro dell'ancora, vicino al suo bordo inferiore; la base e' sul riquadro.
        assert_eq!(b.tip.0, a.cx());
        assert!(b.tip.1 < b.rect.y && b.tip.1 >= a.y + a.h);
        assert!(b.base.iter().all(|p| p.1 == b.rect.y));
        assert_eq!(b.lines, ["ciao a tutti"]);
    }

    #[test]
    fn bubble_goes_above_when_no_room_below() {
        let a = Rect::new(300.0, 560.0, 100.0, 30.0);
        let b = bub(a, "ciao", (800.0, 600.0));
        assert_eq!(b.side, Side::Above);
        assert!(b.rect.y + b.rect.h + ARROW_H <= a.y);
        assert!(b.base.iter().all(|p| p.1 == b.rect.y + b.rect.h));
        assert!(inside(b.rect, (800.0, 600.0)));
    }

    #[test]
    fn bubble_goes_beside_tall_anchor_on_the_right_edge() {
        // Colonna alta a tutta altezza sul bordo destro: ne' sotto ne' sopra: a sinistra.
        let a = Rect::new(700.0, 28.0, 100.0, 550.0);
        let b = bub(a, "ciao", (800.0, 600.0));
        assert_eq!(b.side, Side::LeftOf);
        assert!(b.rect.x + b.rect.w + ARROW_H <= a.x);
        assert!(b.base.iter().all(|p| p.0 == b.rect.x + b.rect.w));
        assert!(b.tip.1 >= b.rect.y && b.tip.1 <= b.rect.y + b.rect.h);
        // Colonna a sinistra: a destra.
        let b = bub(Rect::new(0.0, 28.0, 100.0, 550.0), "ciao", (800.0, 600.0));
        assert_eq!(b.side, Side::RightOf);
        assert!(b.rect.x >= 100.0 + ARROW_H);
    }

    #[test]
    fn bubble_stays_inside_window_edges() {
        let bounds = (800.0, 600.0);
        for a in [Rect::new(0.0, 0.0, 10.0, 28.0), Rect::new(790.0, 0.0, 10.0, 28.0), Rect::new(0.0, 580.0, 10.0, 20.0), Rect::new(790.0, 580.0, 10.0, 20.0)] {
            let b = bub(a, "uno due tre quattro cinque sei sette otto nove dieci", bounds);
            assert!(inside(b.rect, bounds), "{a:?} -> {:?}", b.rect);
            // La freccia resta dentro il lato del riquadro.
            assert!(b.base.iter().all(|p| p.0 >= b.rect.x - 0.01 && p.0 <= b.rect.x + b.rect.w + 0.01));
        }
        // Finestra stretta: il riquadro si restringe.
        let b = bub(Rect::new(10.0, 10.0, 20.0, 20.0), "uno due tre quattro", (150.0, 600.0));
        assert!(b.rect.w <= 150.0 - 2.0 * EDGE);
        assert!(inside(b.rect, (150.0, 600.0)));
    }

    #[test]
    fn bubble_text_wraps_to_at_most_three_lines() {
        let long = "parola ".repeat(80);
        let b = bub(Rect::new(300.0, 40.0, 100.0, 30.0), &long, (800.0, 600.0));
        assert_eq!(b.lines.len(), BUBBLE_MAX_LINES);
        assert!(b.lines.last().unwrap().ends_with('…'));
        assert!(b.lines.iter().all(|l| m(l) <= BUBBLE_W - 2.0 * PAD_X - CLOSE_W + 0.01));
        assert_eq!(b.rect.h, 3.0 * LINE_H + 2.0 * PAD_Y);
        // Testo breve: una riga sola e senza «…».
        let b = bub(Rect::new(300.0, 40.0, 100.0, 30.0), "breve", (800.0, 600.0));
        assert_eq!(b.lines, ["breve"]);
        // Testo che occupa esattamente 3 righe non viene troncato.
        let b = bub(Rect::new(300.0, 40.0, 100.0, 30.0), "uno due\ntre quattro\ncinque", (800.0, 600.0));
        assert_eq!(b.lines, ["uno due", "tre quattro", "cinque"]);
    }

    #[test]
    fn bubble_close_button_is_top_right_inside_the_box() {
        let b = bub(Rect::new(300.0, 40.0, 100.0, 30.0), "ciao a tutti", (800.0, 600.0));
        assert!(b.close.x + b.close.w <= b.rect.x + b.rect.w);
        assert!(b.close.y >= b.rect.y && b.close.y < b.rect.y + b.rect.h / 2.0);
        assert!(b.close.x > b.rect.cx());
        // Il testo non finisce sotto la X.
        assert!(b.lines.iter().all(|l| m(l) + PAD_X <= b.close.x - b.rect.x + 0.01 + PAD_X));
    }
}
