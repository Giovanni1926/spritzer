//! Ricerca nel testo e nello scrollback (`Ctrl+Shift+F`): barra di ricerca disegnata
//! dall'app con i colori del tema. Digita per filtrare, Invio/frecce per navigare fra le
//! occorrenze (quella corrente viene evidenziata), Esc per chiudere.
//!
//! La ricerca lavora su uno snapshot delle righe del pane (scrollback compreso) preso
//! all'apertura: è una ricerca "minima", senza aggiornamento in tempo reale mentre il
//! programma scrive. Le occorrenze sono coordinate di schermo (riga dall'inizio dello
//! scrollback, colonna) e il viewport viene portato sulla occorrenza corrente.

use crate::boundary::platform::gfx::{Draw, hex};
use crate::entity::layout::PaneId;
use crate::entity::theme::Theme;

const BAR_W: f32 = 420.0;
const BAR_H: f32 = 28.0;
/// Larghezza riservata al pulsante ✕ in fondo alla barra.
const CLOSE_W: f32 = 28.0;

pub struct Search {
    query: String,
    /// Snapshot delle righe (scrollback compreso) su cui si cerca.
    rows: Vec<String>,
    /// Occorrenze `(riga di schermo, colonna)` in ordine.
    matches: Vec<(u32, u16)>,
    /// Indice della occorrenza corrente in `matches`.
    cur: usize,
    /// Conversazione in cui si cerca: le occorrenze le trova il suo registro (#246).
    chat: Option<PaneId>,
}

impl Search {
    pub fn new(rows: Vec<String>) -> Self {
        Self { query: String::new(), rows, matches: Vec::new(), cur: 0, chat: None }
    }

    /// Ricerca in una conversazione: qui restano testo, conto e occorrenza corrente.
    pub fn in_chat(pane: PaneId) -> Self {
        Self { chat: Some(pane), ..Self::new(Vec::new()) }
    }

    pub fn chat(&self) -> Option<PaneId> {
        self.chat
    }

    pub fn query(&self) -> &str {
        &self.query
    }

    /// Numero dell'occorrenza corrente.
    pub fn index(&self) -> usize {
        self.cur
    }

    /// Conto e occorrenza corrente trovati dal registro di una conversazione.
    pub fn set_count(&mut self, count: usize, cur: usize) {
        self.matches = vec![(0, 0); count];
        self.cur = cur.min(count.saturating_sub(1));
    }

    /// Aggiunge un carattere alla query e ricalcola le occorrenze.
    pub fn push_char(&mut self, c: char) {
        if !c.is_control() && c != '\u{1b}' {
            self.query.push(c);
            self.recompute();
        }
    }

    /// Backspace.
    pub fn pop_char(&mut self) {
        if self.query.pop().is_some() {
            self.recompute();
        }
    }

    fn recompute(&mut self) {
        self.matches.clear();
        self.cur = 0;
        if self.query.is_empty() {
            return;
        }
        let q = self.query.to_lowercase();
        for (y, row) in self.rows.iter().enumerate() {
            let lower = row.to_lowercase();
            let mut start = 0usize;
            while let Some(pos) = lower[start..].find(&q) {
                let abs = start + pos;
                self.matches.push((y as u32, lower[..abs].chars().count() as u16));
                start = abs + q.chars().count();
            }
        }
    }

    pub fn count(&self) -> usize {
        self.matches.len()
    }

    pub fn next(&mut self) {
        if !self.matches.is_empty() {
            self.cur = (self.cur + 1) % self.matches.len();
        }
    }

    pub fn prev(&mut self) {
        if !self.matches.is_empty() {
            self.cur = (self.cur + self.matches.len() - 1) % self.matches.len();
        }
    }

    /// Occorrenza corrente (riga, colonna).
    pub fn current(&self) -> Option<(u32, u16)> {
        self.matches.get(self.cur).copied()
    }

    /// Pulsante ✕ (chiude la ricerca) all'estremità destra della barra.
    pub fn close_rect(bounds: (f32, f32)) -> crate::entity::layout::Rect {
        crate::entity::layout::Rect::new(bounds.0 - 12.0 - CLOSE_W, 34.0, CLOSE_W, BAR_H)
    }

    /// Disegna la barra di ricerca in alto a destra dell'area client.
    pub fn draw(&self, d: &mut Draw, t: &Theme, bounds: (f32, f32)) {
        let x = bounds.0 - BAR_W - 12.0;
        let y = 34.0;
        let mut shadow = hex(0x000000);
        shadow.a = 0.25;
        d.fill(x + 3.0, y + 3.0, BAR_W, BAR_H, shadow);
        d.fill(x, y, BAR_W, BAR_H, hex(t.mantle));
        d.outline(x, y, BAR_W, BAR_H, hex(t.surface), 1.0);
        // Contatore, a destra del campo.
        let status = if self.query.is_empty() {
            String::new()
        } else if self.matches.is_empty() {
            "nessuna occorrenza".into()
        } else {
            format!("{}/{}", self.cur + 1, self.count())
        };
        let sw = d.r.ui_text_width(&status);
        d.ui_text(&status, x + BAR_W - CLOSE_W - sw - 6.0, y + 6.0, sw + 4.0, BAR_H - 8.0, hex(t.accent));
        // Campo di testo (con cursore) a sinistra del contatore.
        let mut prompt = self.query.clone();
        if prompt.is_empty() {
            prompt.push_str("cerca…");
        } else {
            prompt.push('|');
        }
        let fg = if self.query.is_empty() { hex(t.muted) } else { hex(t.fg) };
        let pw = (BAR_W - CLOSE_W - sw - 30.0).max(60.0);
        d.ui_text(&prompt, x + 10.0, y + 6.0, pw, BAR_H - 8.0, fg);
        crate::boundary::ui::widgets::close_button(d, t, crate::entity::geom::Rect::new(x + BAR_W - CLOSE_W, y, CLOSE_W, BAR_H), false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_case_insensitive_and_navigates() {
        let rows = vec!["Hello world".into(), "hello again".into(), "nothing".into()];
        let mut s = Search::new(rows);
        s.push_char('h');
        s.push_char('e');
        s.push_char('l');
        s.push_char('l');
        s.push_char('o');
        assert_eq!(s.count(), 2);
        assert_eq!(s.current(), Some((0, 0)));
        s.next();
        assert_eq!(s.current(), Some((1, 0)));
        s.next();
        assert_eq!(s.current(), Some((0, 0)));
        s.prev();
        assert_eq!(s.current(), Some((1, 0)));
    }

    #[test]
    fn in_a_chat_the_count_comes_from_the_log() {
        let mut s = Search::in_chat(PaneId(7));
        s.push_char('a');
        assert_eq!((s.chat(), s.query(), s.count()), (Some(PaneId(7)), "a", 0));
        s.set_count(3, 1);
        s.next();
        s.next();
        assert_eq!(s.index(), 0, "gira");
        s.set_count(2, 9);
        assert_eq!(s.index(), 1);
    }

    #[test]
    fn backspace_and_empty_query() {
        let mut s = Search::new(vec!["abc".into()]);
        s.push_char('a');
        assert_eq!(s.count(), 1);
        s.pop_char();
        assert_eq!(s.count(), 0);
        assert_eq!(s.current(), None);
    }
}
