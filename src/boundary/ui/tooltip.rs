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
    super::drop_shadow(d, r, 2.0);
    d.fill(r.x, r.y, r.w, r.h, hex(t.surface));
    d.outline(r.x, r.y, r.w, r.h, hex(t.muted).with_alpha(0.5), 1.0);
    d.push_clip(r.x, r.y, r.w, r.h);
    for (i, line) in text.split('\n').enumerate() {
        d.ui_text(line, r.x + PAD_X, r.y + 3.0 + i as f32 * LINE_H, (r.w - PAD_X).max(0.0), LINE_H + 3.0, hex(t.fg));
    }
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
}
