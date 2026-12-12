//! Logica pura di selezione e copy mode: movimenti del cursore (stile vi/tmux) su una
//! griglia di righe, confini di parola e preparazione del testo per gli appunti.
//!
//! Le coordinate sono "di schermo": `y` conta le righe dall'inizio dello scrollback,
//! `x` le colonne. Il contenuto delle righe arriva da una closure, così i test non
//! hanno bisogno di un terminale.

/// Movimento del cursore in copy mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Motion {
    Left,
    Right,
    Up,
    Down,
    /// `w`: inizio della parola successiva (anche sulle righe seguenti).
    WordNext,
    /// `b`: inizio della parola corrente o precedente.
    WordPrev,
    /// `0`
    LineStart,
    /// `$`: ultimo carattere non vuoto della riga.
    LineEnd,
    PageUp,
    PageDown,
    /// `g`: inizio dello scrollback.
    Top,
    /// `G`: ultima riga.
    Bottom,
}

/// Classe di un carattere per i confini di parola: 0 spazio, 1 parola, 2 punteggiatura.
pub fn class(c: char) -> u8 {
    if c == '\0' || c.is_whitespace() {
        0
    } else if c.is_alphanumeric() || c == '_' {
        1
    } else {
        2
    }
}

/// Griglia su cui si muove il cursore: dimensioni e contenuto delle righe (un `char` per
/// cella; celle vuote = `' '`).
pub struct Grid<'a> {
    pub cols: u16,
    /// Righe totali (scrollback + schermo).
    pub rows: u32,
    /// Altezza del viewport, per PgSu/PgGiù.
    pub page: u32,
    pub row: &'a dyn Fn(u32) -> Vec<char>,
}

impl Grid<'_> {
    fn char_at(&self, line: &[char], x: u16) -> char {
        line.get(x as usize).copied().unwrap_or(' ')
    }
}

/// Nuova posizione del cursore dopo `m`.
pub fn apply(m: Motion, (x, y): (u16, u32), g: &Grid) -> (u16, u32) {
    let last_col = g.cols.saturating_sub(1);
    let last_row = g.rows.saturating_sub(1);
    let (x, y) = (x.min(last_col), y.min(last_row));
    match m {
        Motion::Left => (x.saturating_sub(1), y),
        Motion::Right => ((x + 1).min(last_col), y),
        Motion::Up => (x, y.saturating_sub(1)),
        Motion::Down => (x, (y + 1).min(last_row)),
        Motion::PageUp => (x, y.saturating_sub(g.page.max(1))),
        Motion::PageDown => (x, (y + g.page.max(1)).min(last_row)),
        Motion::Top => (0, 0),
        Motion::Bottom => (0, last_row),
        Motion::LineStart => (0, y),
        Motion::LineEnd => {
            let line = (g.row)(y);
            let end = line.iter().rposition(|c| class(*c) != 0).unwrap_or(0);
            ((end as u16).min(last_col), y)
        }
        Motion::WordNext => word_next((x, y), g),
        Motion::WordPrev => word_prev((x, y), g),
    }
}

/// `w` di vi: salta il resto della parola corrente e gli spazi (a capo compreso).
fn word_next((x, y): (u16, u32), g: &Grid) -> (u16, u32) {
    let last_row = g.rows.saturating_sub(1);
    let mut line = (g.row)(y);
    let start_class = class(g.char_at(&line, x));
    let (mut cx, mut cy) = (x, y);
    // Fine della parola corrente.
    let mut in_word = start_class != 0;
    loop {
        // Avanza di una cella.
        if cx + 1 >= g.cols {
            if cy >= last_row {
                return (cx, cy);
            }
            cy += 1;
            cx = 0;
            line = (g.row)(cy);
            // Il fine riga separa sempre le parole.
            in_word = false;
        } else {
            cx += 1;
        }
        let c = class(g.char_at(&line, cx));
        if in_word && c == start_class {
            continue;
        }
        in_word = false;
        if c != 0 {
            return (cx, cy);
        }
    }
}

/// `b` di vi: torna all'inizio della parola corrente (o della precedente se già all'inizio).
fn word_prev((x, y): (u16, u32), g: &Grid) -> (u16, u32) {
    let mut line = (g.row)(y);
    let (mut cx, mut cy) = (x, y);
    // Indietro di una cella, saltando gli spazi (anche fra le righe).
    loop {
        if cx == 0 {
            if cy == 0 {
                return (0, 0);
            }
            cy -= 1;
            line = (g.row)(cy);
            cx = g.cols.saturating_sub(1);
        } else {
            cx -= 1;
        }
        if class(g.char_at(&line, cx)) != 0 {
            break;
        }
    }
    // Inizio della parola su cui si è atterrati.
    let c = class(g.char_at(&line, cx));
    while cx > 0 && class(g.char_at(&line, cx - 1)) == c {
        cx -= 1;
    }
    (cx, cy)
}

/// Testo per gli appunti di Windows: spazi finali tolti da ogni riga, righe vuote in coda
/// eliminate, fine riga CRLF.
pub fn clipboard_text(raw: &str) -> String {
    let normalized = raw.replace("\r\n", "\n");
    let mut lines: Vec<&str> = normalized.split('\n').map(|l| l.trim_end_matches([' ', '\t', '\0'])).collect();
    while lines.len() > 1 && lines.last().is_some_and(|l| l.is_empty()) {
        lines.pop();
    }
    lines.join("\r\n")
}

/// Prima riga visibile perché il viewport (alto `page` righe, in cima a `top`) contenga `y`.
pub fn follow(top: u32, page: u32, y: u32) -> u32 {
    let page = page.max(1);
    if y < top {
        y
    } else if y >= top + page {
        y + 1 - page
    } else {
        top
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grid<'a>(lines: &'a [&'a str], f: &'a dyn Fn(u32) -> Vec<char>) -> Grid<'a> {
        Grid { cols: 20, rows: lines.len() as u32, page: 2, row: f }
    }

    fn rows(lines: &'static [&'static str]) -> impl Fn(u32) -> Vec<char> {
        move |y| lines.get(y as usize).map(|l| l.chars().collect()).unwrap_or_default()
    }

    const TEXT: &[&str] = &["git status --short", "", "  foo.bar(baz)  "];

    #[test]
    fn word_motions() {
        let f = rows(TEXT);
        let g = grid(TEXT, &f);
        assert_eq!(apply(Motion::WordNext, (0, 0), &g), (4, 0));
        assert_eq!(apply(Motion::WordNext, (4, 0), &g), (11, 0));
        // "--" è punteggiatura, poi "short".
        assert_eq!(apply(Motion::WordNext, (11, 0), &g), (13, 0));
        // Dalla fine della riga salta la riga vuota.
        assert_eq!(apply(Motion::WordNext, (13, 0), &g), (2, 2));
        assert_eq!(apply(Motion::WordNext, (2, 2), &g), (5, 2));
        assert_eq!(apply(Motion::WordPrev, (5, 2), &g), (2, 2));
        assert_eq!(apply(Motion::WordPrev, (2, 2), &g), (13, 0));
        assert_eq!(apply(Motion::WordPrev, (15, 0), &g), (13, 0));
        assert_eq!(apply(Motion::WordPrev, (0, 0), &g), (0, 0));
    }

    #[test]
    fn line_and_page_motions() {
        let f = rows(TEXT);
        let g = grid(TEXT, &f);
        assert_eq!(apply(Motion::LineEnd, (0, 0), &g), (17, 0));
        assert_eq!(apply(Motion::LineEnd, (3, 2), &g), (13, 2));
        assert_eq!(apply(Motion::LineEnd, (3, 1), &g), (0, 1));
        assert_eq!(apply(Motion::LineStart, (7, 2), &g), (0, 2));
        assert_eq!(apply(Motion::Bottom, (7, 0), &g), (0, 2));
        assert_eq!(apply(Motion::Top, (7, 2), &g), (0, 0));
        assert_eq!(apply(Motion::PageDown, (1, 0), &g), (1, 2));
        assert_eq!(apply(Motion::PageUp, (1, 1), &g), (1, 0));
        assert_eq!(apply(Motion::Right, (19, 0), &g), (19, 0));
        assert_eq!(apply(Motion::Left, (0, 0), &g), (0, 0));
        assert_eq!(apply(Motion::Down, (5, 2), &g), (5, 2));
    }

    #[test]
    fn word_classes() {
        assert_eq!(class(' '), 0);
        assert_eq!(class('\0'), 0);
        assert_eq!(class('a'), 1);
        assert_eq!(class('è'), 1);
        assert_eq!(class('_'), 1);
        assert_eq!(class('.'), 2);
    }

    #[test]
    fn clipboard_trims_and_uses_crlf() {
        assert_eq!(clipboard_text("abc   \nde \t\n\n"), "abc\r\nde");
        assert_eq!(clipboard_text("x\r\ny"), "x\r\ny");
        assert_eq!(clipboard_text("  indent  "), "  indent");
        assert_eq!(clipboard_text(""), "");
    }

    #[test]
    fn viewport_follows_cursor() {
        assert_eq!(follow(10, 5, 12), 10);
        assert_eq!(follow(10, 5, 3), 3);
        assert_eq!(follow(10, 5, 15), 11);
    }
}
