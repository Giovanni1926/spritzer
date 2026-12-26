//! Freccia da «Invia» al terminale di destinazione: con il mouse sul pulsante una curva
//! tratteggiata arriva alla riga dove finirà il prompt. Qui la sola geometria e la ricerca della
//! riga; il disegno è in `boundary/ui/aim.rs`.

use crate::entity::geom::Rect;

pub type Pt = (f32, f32);

/// Tratto e spazio del tratteggio, in DIP.
const DASH: f32 = 7.0;
const SPACE: f32 = 5.0;
/// Velocità dei trattini verso il terminale, in DIP al secondo.
const SPEED: f32 = 25.0;
const STEPS: usize = 64;

/// Curva da `from` (bordo alto del pulsante) a `to` (inizio della riga del prompt): sale dal
/// pulsante e scende sulla riga. Nessun punto sta sopra `top`.
pub fn curve(from: Pt, to: Pt, top: f32) -> Vec<Pt> {
    let dx = to.0 - from.0;
    let dir = if dx < 0.0 { -1.0 } else { 1.0 };
    let reach = (dx.abs() * 0.35).clamp(30.0, 110.0);
    let lift = (dx.abs() * 0.4).clamp(50.0, 180.0);
    let c1 = (from.0, (from.1 - lift).min(to.1 - 20.0).max(top));
    let c2 = (to.0 - dir * reach, (to.1 - reach).max(top));
    (0..=STEPS)
        .map(|i| {
            let t = i as f32 / STEPS as f32;
            let u = 1.0 - t;
            let (a, b, c, d) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
            (a * from.0 + b * c1.0 + c * c2.0 + d * to.0, a * from.1 + b * c1.1 + c * c2.1 + d * to.1)
        })
        .collect()
}

/// Rettangolo che contiene tutte le linee con `pad` di margine; `None` senza punti.
pub fn bounds<'a>(lines: impl Iterator<Item = &'a [Pt]>, pad: f32) -> Option<Rect> {
    let edges = lines.flatten().fold(None, |acc: Option<(Pt, Pt)>, &p| {
        let (a, b) = acc.unwrap_or((p, p));
        Some(((a.0.min(p.0), a.1.min(p.1)), (b.0.max(p.0), b.1.max(p.1))))
    });
    edges.map(|(a, b)| Rect::new(a.0 - pad, a.1 - pad, b.0 - a.0 + 2.0 * pad, b.1 - a.1 + 2.0 * pad))
}

/// Scorrimento del tratteggio dopo `secs` secondi.
pub fn phase(secs: f32) -> f32 {
    (secs * SPEED) % (DASH + SPACE)
}

/// Spezza la linea in trattini, spostati in avanti di `phase` DIP.
pub fn dashes(pts: &[Pt], phase: f32) -> Vec<Vec<Pt>> {
    let period = DASH + SPACE;
    let mut out = Vec::new();
    let mut cur: Vec<Pt> = Vec::new();
    // Posizione nel ciclo tratto/spazio dell'inizio della linea.
    let mut at = (period - phase.rem_euclid(period)) % period;
    for w in pts.windows(2) {
        let (a, b) = (w[0], w[1]);
        let len = (b.0 - a.0).hypot(b.1 - a.1);
        let mut done = 0.0;
        while len - done > 1e-3 {
            let on = at < DASH;
            let step = (if on { DASH - at } else { period - at }).min(len - done);
            let p = |d: f32| (a.0 + (b.0 - a.0) * d / len, a.1 + (b.1 - a.1) * d / len);
            if on {
                if cur.is_empty() {
                    cur.push(p(done));
                }
                cur.push(p(done + step));
            }
            done += step;
            at += step;
            if on && at >= DASH - 1e-3 {
                out.push(std::mem::take(&mut cur));
                at = DASH;
            } else if at >= period - 1e-3 {
                at = 0.0;
            }
        }
    }
    if cur.len() > 1 {
        out.push(cur);
    }
    out
}

/// Punta della freccia in fondo alla linea, lunga `size`.
pub fn head(pts: &[Pt], size: f32) -> Option<[Pt; 3]> {
    let &tip = pts.last()?;
    let back = pts.iter().rev().find(|p| (p.0 - tip.0).hypot(p.1 - tip.1) >= size * 0.5)?;
    let len = (tip.0 - back.0).hypot(tip.1 - back.1);
    let (ux, uy) = ((tip.0 - back.0) / len, (tip.1 - back.1) / len);
    let base = (tip.0 - ux * size, tip.1 - uy * size);
    let half = size * 0.6;
    Some([tip, (base.0 - uy * half, base.1 + ux * half), (base.0 + uy * half, base.1 - ux * half)])
}

/// Riga dove l'agente aspetta il testo: l'ultima che comincia col segno del prompt (`>`, `❯`,
/// `›`, anche dentro un riquadro); altrimenti quella del cursore, altrimenti l'ultima.
pub fn prompt_row<'a>(rows: impl DoubleEndedIterator<Item = &'a str> + ExactSizeIterator, cursor: Option<usize>) -> usize {
    let last = rows.len().saturating_sub(1);
    let found = rows.enumerate().rev().find(|(_, s)| {
        let s = s.trim_start_matches([' ', '│', '┃', '|']);
        let mut c = s.chars();
        matches!(c.next(), Some('>' | '❯' | '›')) && c.next().is_none_or(char::is_whitespace)
    });
    found.map(|(i, _)| i).or(cursor).unwrap_or(last).min(last)
}

/// Piantina dei pane per il selettore: i rettangoli e l'indice di quello scelto.
#[derive(Clone, Debug, PartialEq)]
pub struct PaneMap {
    pub rects: Vec<Rect>,
    pub chosen: usize,
}

/// Misure della piantina, in DIP.
pub const MAP_W: f32 = 30.0;
pub const MAP_H: f32 = 18.0;

#[cfg(test)]
mod tests {
    use super::*;

    fn length(p: &[Pt]) -> f32 {
        p.windows(2).map(|w| (w[1].0 - w[0].0).hypot(w[1].1 - w[0].1)).sum()
    }

    #[test]
    fn curve_joins_button_and_row_without_leaving_the_window() {
        for to in [(690.0, 486.0), (690.0, 912.0), (1030.0, 60.0), (100.0, 500.0)] {
            let c = curve((300.0, 930.0), to, 4.0);
            assert_eq!(c[0], (300.0, 930.0));
            let end = c[c.len() - 1];
            assert!((end.0 - to.0).abs() < 0.01 && (end.1 - to.1).abs() < 0.01);
            assert!(c.iter().all(|p| p.1 >= 4.0), "{to:?}");
            // Arriva dall'alto, dal lato del pulsante.
            let before = c[c.len() - 2];
            assert!(before.1 < end.1);
            assert_eq!(before.0 < end.0, to.0 > 300.0);
        }
    }

    #[test]
    fn dashes_cover_their_share_and_move_forward() {
        let line = [(0.0, 0.0), (120.0, 0.0)];
        let d = dashes(&line, 0.0);
        assert_eq!(d.len(), 10);
        assert!((d.iter().map(|s| length(s)).sum::<f32>() - 70.0).abs() < 0.1);
        assert_eq!(d[0][0].0, 0.0);
        // Con la fase i trattini avanzano verso la fine della linea.
        let moved = dashes(&line, 3.0);
        assert!((moved[0][0].0 - 3.0).abs() < 0.01, "{moved:?}");
        assert!(phase(100.0) < DASH + SPACE);
    }

    #[test]
    fn bounds_hold_every_line_with_the_margin() {
        let lines: [&[Pt]; 2] = [&[(10.0, 50.0), (20.0, 30.0)], &[(-5.0, 40.0)]];
        assert_eq!(bounds(lines.into_iter(), 2.0), Some(Rect::new(-7.0, 28.0, 29.0, 24.0)));
        assert_eq!(bounds(std::iter::empty(), 2.0), None);
    }

    #[test]
    fn head_points_where_the_line_goes() {
        let [tip, a, b] = head(&[(0.0, 0.0), (50.0, 0.0)], 10.0).unwrap();
        assert_eq!(tip, (50.0, 0.0));
        assert_eq!((a.0, b.0), (40.0, 40.0));
        assert_eq!(a.1, -b.1);
        assert!(head(&[(1.0, 1.0)], 10.0).is_none());
    }

    #[test]
    fn prompt_row_finds_the_input_line() {
        let find = |rows: &[&str], cur| prompt_row(rows.iter().copied(), cur);
        assert_eq!(find(&["> vecchio", "● fatto", "────", "> ", "────", "  ? for shortcuts"], Some(5)), 3);
        assert_eq!(find(&["│ > testo │", "╰──╯"], None), 0);
        assert_eq!(find(&["› Chiedi a Codex", "", "send"], Some(2)), 0);
        assert_eq!(find(&["a >b", ">>> python", "x"], Some(1)), 1, "senza segno vale il cursore");
        assert_eq!(find(&["a", "b"], None), 1);
        assert_eq!(find(&["a"], Some(9)), 0);
    }
}
