//! A capo automatico: mappa pura fra posizioni del testo (riga, byte) e righe di schermo.
//!
//! Il font è a larghezza fissa, quindi bastano le colonne visive (`vcol`): si va a capo
//! sull'ultimo spazio che ci sta, a metà parola solo se la parola è più larga della riga.
//! La mappa si ricalcola per le sole righe cambiate (timbri di `Buffer::line_stamps`) e tutta
//! quando cambia la larghezza. Non tocca mai il testo: gli a capo esistono solo a schermo.

use super::buffer::{Pos, TAB, char_cols, col_at, vcol};

/// Un pezzo di una riga di testo che si disegna in una riga di schermo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Segment {
    /// Byte iniziale nella riga di testo.
    pub start: usize,
    /// Byte finale (escluso) nella riga di testo.
    pub end: usize,
    /// Larghezza in colonne visive del segmento.
    pub cols: usize,
}

/// Prossima colonna visiva dopo il carattere `c`, partendo da `v`.
fn next_col(v: usize, c: char) -> usize {
    if c == '\t' { (v / TAB + 1) * TAB } else { v + char_cols(c) }
}

/// Spezza una riga di testo in righe di schermo larghe al più `width` colonne (minimo 1).
/// Ogni segmento contiene almeno un carattere, anche quando un carattere largo supera la
/// larghezza minima.
pub fn wrap_line(line: &str, width: usize) -> Vec<Segment> {
    let width = width.max(1);
    if line.is_empty() {
        return vec![Segment { start: 0, end: 0, cols: 0 }];
    }
    let mut out = Vec::new();
    let mut start = 0usize;
    let mut v_start = 0usize;
    while start < line.len() {
        let mut i = start;
        let mut v = v_start;
        let mut end = start;
        let mut end_v = v;
        let mut last_space: Option<(usize, usize)> = None;
        let mut consumed = false;
        while i < line.len() {
            let c = line[i..].chars().next().unwrap();
            let nv = next_col(v, c);
            let w = nv - v;
            let rel = nv - v_start;
            if consumed && rel > width && w > 0 {
                break;
            }
            i += c.len_utf8();
            v = nv;
            end = i;
            end_v = v;
            consumed = true;
            if c.is_whitespace() {
                last_space = Some((i, v));
            }
        }
        let (seg_end, seg_v) = if i >= line.len() {
            (line.len(), v)
        } else if let Some(space) = last_space {
            space
        } else {
            (end, end_v)
        };
        out.push(Segment { start, end: seg_end, cols: seg_v - v_start });
        if seg_end <= start {
            // Non deve succedere (ogni giro consuma almeno un carattere), ma evita un ciclo
            // infinito se il testo o le misure fossero incoerenti.
            break;
        }
        start = seg_end;
        v_start = seg_v;
    }
    out
}

/// Indice del segmento che contiene il byte `col`: un confine appartiene al segmento dopo
/// (tranne la fine dell'ultimo segmento, che resta nell'ultimo).
fn find_segment(segs: &[Segment], col: usize) -> usize {
    let mut idx = segs.len().saturating_sub(1);
    for (k, s) in segs.iter().enumerate() {
        if col < s.end {
            idx = k;
            break;
        }
    }
    idx
}

/// Mappa aggiornabile delle righe di schermo di un testo.
pub struct Wrap {
    /// Larghezza in colonne dell'ultimo ricalcolo (0 = mai calcolata).
    width: usize,
    /// Segmenti di ogni riga di testo, nello stesso ordine di `Buffer::lines`.
    segs: Vec<Vec<Segment>>,
    /// Timbri delle righe su cui `segs` è stata calcolata.
    stamps: Vec<u64>,
    /// Riga di schermo iniziale di ogni riga di testo, più il totale in coda.
    starts: Vec<usize>,
    /// Righe ricalcolate dall'ultimo `update`: serve ai test del ricalcolo incrementale.
    _recomputed: usize,
}

impl Default for Wrap {
    fn default() -> Self {
        Self::new()
    }
}

impl Wrap {
    pub fn new() -> Self {
        Self { width: 0, segs: Vec::new(), stamps: Vec::new(), starts: vec![0], _recomputed: 0 }
    }

    /// Dimentica tutto: al prossimo `update` ricalcola ogni riga.
    pub fn reset(&mut self) {
        self.width = 0;
        self.segs.clear();
        self.stamps.clear();
        self.starts.clear();
        self.starts.push(0);
        self._recomputed = 0;
    }

    /// Larghezza in colonne usata nell'ultimo ricalcolo.
    pub fn width(&self) -> usize {
        self.width
    }

    /// Numero totale di righe di schermo.
    pub fn rows(&self) -> usize {
        self.starts.last().copied().unwrap_or(0)
    }

    /// Riga di schermo in cui comincia la riga di testo `line`.
    pub fn line_start_row(&self, line: usize) -> usize {
        self.starts.get(line).copied().unwrap_or(0)
    }

    /// Segmenti di schermo della riga di testo `line` (`&[]` se la mappa non è pronta).
    pub fn segments(&self, line: usize) -> &[Segment] {
        self.segs.get(line).map_or(&[], Vec::as_slice)
    }

    /// (Riga di testo, indice del segmento) della riga di schermo `row`.
    pub fn line_of_row(&self, row: usize) -> Option<(usize, usize)> {
        if self.starts.len() < 2 || row >= self.rows() {
            return None;
        }
        let line = self.starts.partition_point(|&s| s <= row) - 1;
        Some((line, row - self.starts[line]))
    }

    /// Segmento che contiene la posizione `pos` nel testo.
    pub fn segment_of(&self, pos: Pos) -> Option<Segment> {
        let segs = self.segs.get(pos.line)?;
        if segs.is_empty() {
            return None;
        }
        Some(segs[find_segment(segs, pos.col)])
    }

    /// Riga di schermo e colonna visiva (relativa all'inizio del segmento) di `pos`.
    pub fn screen_of(&self, lines: &[String], pos: Pos) -> (usize, usize) {
        let line = pos.line.min(lines.len().saturating_sub(1));
        let text = lines.get(line).map_or("", String::as_str);
        let col = pos.col.min(text.len());
        if self.segs.len() != lines.len() {
            return (line, vcol(text, col));
        }
        let Some(segs) = self.segs.get(line).filter(|s| !s.is_empty()) else {
            return (line, vcol(text, col));
        };
        let idx = find_segment(segs, col);
        let seg = segs[idx];
        let row = self.starts.get(line).copied().unwrap_or(line) + idx;
        let v0 = vcol(text, seg.start);
        (row, vcol(text, col).saturating_sub(v0))
    }

    /// Posizione nel testo (riga, byte) più vicina alla colonna visiva `col` della riga di
    /// schermo `row` (arrotonda al carattere più vicino, come `col_at`).
    pub fn pos_at(&self, lines: &[String], row: usize, col: usize) -> Pos {
        let Some((line, idx)) = self.line_of_row(row) else {
            let line = row.min(lines.len().saturating_sub(1));
            let text = lines.get(line).map_or("", String::as_str);
            return Pos::new(line, col_at(text, col));
        };
        let text = lines.get(line).map_or("", String::as_str);
        let Some(seg) = self.segs.get(line).and_then(|s| s.get(idx)).copied() else {
            return Pos::new(line, col.min(text.len()));
        };
        let v0 = vcol(text, seg.start);
        let mut v = 0usize;
        for (i, c) in text[seg.start..seg.end].char_indices() {
            let next = next_col(v0 + v, c) - v0;
            if next > col {
                let abs = seg.start + i;
                return Pos::new(line, if col - v > (next - v) / 2 { abs + c.len_utf8() } else { abs });
            }
            v = next;
        }
        Pos::new(line, seg.end)
    }

    /// Carattere (riga di testo, byte iniziale) sotto la colonna visiva `col` della riga di
    /// schermo `row`; `None` oltre la fine del segmento o fuori mappa.
    pub fn char_at(&self, lines: &[String], row: usize, col: usize) -> Option<(usize, usize)> {
        let (line, idx) = self.line_of_row(row)?;
        let text = lines.get(line)?;
        let seg = self.segs.get(line)?.get(idx).copied()?;
        let v0 = vcol(text, seg.start);
        let mut v = 0usize;
        for (i, c) in text[seg.start..seg.end].char_indices() {
            let next = next_col(v0 + v, c) - v0;
            if col >= v && col < next {
                return Some((line, seg.start + i));
            }
            v = next;
        }
        None
    }

    /// Aggiorna la mappa per `lines` alla larghezza `width` (colonne). `stamps` è un timbro per
    /// riga (cresce quando la riga cambia): a parità di larghezza si ricalcolano solo le righe
    /// con timbro diverso; se la larghezza cambia si ricalcola tutto.
    pub fn update(&mut self, lines: &[String], stamps: &[u64], width: usize) {
        let width = width.max(1);
        self._recomputed = 0;
        if self.width != width || self.segs.len() != self.stamps.len() || lines.len() != stamps.len() {
            self.width = width;
            self.segs = lines.iter().map(|l| wrap_line(l, width)).collect();
            self.stamps = stamps.to_vec();
            self._recomputed = lines.len();
            self.rebuild_starts();
            return;
        }
        let old_n = self.stamps.len();
        let new_n = stamps.len();
        let mut pre = 0usize;
        while pre < old_n && pre < new_n && self.stamps[pre] == stamps[pre] {
            pre += 1;
        }
        let mut suf = 0usize;
        while suf < old_n.saturating_sub(pre)
            && suf < new_n.saturating_sub(pre)
            && self.stamps[old_n - 1 - suf] == stamps[new_n - 1 - suf]
        {
            suf += 1;
        }
        let old_end = old_n - suf;
        let new_end = new_n - suf;
        if pre >= old_end && pre >= new_end {
            return;
        }
        let fresh: Vec<Vec<Segment>> = lines[pre..new_end].iter().map(|l| wrap_line(l, width)).collect();
        self._recomputed = fresh.len();
        self.segs.splice(pre..old_end, fresh);
        self.stamps.splice(pre..old_end, stamps[pre..new_end].iter().copied());
        self.rebuild_starts();
    }

    fn rebuild_starts(&mut self) {
        self.starts.clear();
        let mut row = 0usize;
        for segs in &self.segs {
            self.starts.push(row);
            row += segs.len().max(1);
        }
        self.starts.push(row);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn segs(line: &str, width: usize) -> Vec<(usize, usize)> {
        wrap_line(line, width).into_iter().map(|s| (s.start, s.end)).collect()
    }

    fn build(lines: &[&str], width: usize) -> (Vec<String>, Vec<u64>, Wrap) {
        let owned: Vec<String> = lines.iter().map(|s| (*s).to_string()).collect();
        let stamps: Vec<u64> = (1..=owned.len() as u64).collect();
        let mut w = Wrap::new();
        w.update(&owned, &stamps, width);
        (owned, stamps, w)
    }

    #[test]
    fn breaks_on_the_last_space_that_fits() {
        assert_eq!(segs("hello world", 8), vec![(0, 6), (6, 11)]);
        assert_eq!(segs("ciao mondo bello", 8), vec![(0, 5), (5, 11), (11, 16)]);
        // Tutto in una riga se ci sta.
        assert_eq!(segs("hello world", 11), vec![(0, 11)]);
        // Lo spazio resta in fondo alla riga prima, non all'inizio della successiva.
        let w = wrap_line("hello world", 8);
        assert_eq!(w[0].cols, 6);
        assert_eq!(w[1].cols, 5);
    }

    #[test]
    fn long_word_breaks_in_the_middle() {
        assert_eq!(segs("abcdefghij", 4), vec![(0, 4), (4, 8), (8, 10)]);
        assert_eq!(segs("ab abcdefghij cd", 5), vec![(0, 3), (3, 8), (8, 13), (13, 16)]);
        let w = wrap_line("abcdefghij", 4);
        assert_eq!(w.iter().map(|s| s.cols).collect::<Vec<_>>(), vec![4, 4, 2]);
    }

    #[test]
    fn tabs_and_wide_chars_count_in_columns() {
        // Tab fino alla colonna 4; la riga larga 4 contiene solo il tab.
        assert_eq!(segs("\tab", 4), vec![(0, 1), (1, 3)]);
        let w = wrap_line("\tab", 4);
        assert_eq!(w[0].cols, 4);
        assert_eq!(w[1].cols, 2);
        assert_eq!(segs("a\tb", 5), vec![(0, 3)]);
        // Caratteri larghi 2 colonne.
        assert_eq!(segs("漢字ab", 4), vec![(0, 6), (6, 8)]);
        let w = wrap_line("漢字ab", 4);
        assert_eq!(w[0].cols, 4);
        assert_eq!(segs("漢字ab", 3), vec![(0, 3), (3, 7), (7, 8)]);
    }

    #[test]
    fn utf8_byte_boundaries_and_columns() {
        // «città »: 6 byte per «città», 7 con lo spazio; larga 6 colonne.
        assert_eq!(segs("città ok", 6), vec![(0, 7), (7, 9)]);
        let (lines, _, w) = build(&["città ok"], 6);
        assert_eq!(w.screen_of(&lines, Pos::new(0, 6)), (0, 5));
        assert_eq!(w.pos_at(&lines, 0, 5), Pos::new(0, 6));
        assert_eq!(w.screen_of(&lines, Pos::new(0, 7)), (1, 0));
        assert_eq!(w.pos_at(&lines, 1, 0), Pos::new(0, 7));
        // Emoji larga 2.
        assert_eq!(segs("😀😀", 2), vec![(0, 4), (4, 8)]);
    }

    #[test]
    fn empty_line_has_one_screen_row() {
        assert_eq!(wrap_line("", 5), vec![Segment { start: 0, end: 0, cols: 0 }]);
        let (lines, _, w) = build(&["", "a"], 5);
        assert_eq!(w.rows(), 2);
        assert_eq!(w.line_of_row(0), Some((0, 0)));
        assert_eq!(w.line_of_row(1), Some((1, 0)));
        assert_eq!(w.screen_of(&lines, Pos::new(0, 0)), (0, 0));
        assert_eq!(w.pos_at(&lines, 0, 99), Pos::new(0, 0));
        assert_eq!(w.char_at(&lines, 0, 0), None);
    }

    #[test]
    fn minimum_width_still_advances() {
        assert_eq!(segs("abc", 1), vec![(0, 1), (1, 2), (2, 3)]);
        assert_eq!(segs("abc", 0), vec![(0, 1), (1, 2), (2, 3)]);
        // Un carattere largo in una riga larga 1 occupa da solo una riga di schermo.
        let w = wrap_line("漢x", 1);
        assert_eq!(w, vec![Segment { start: 0, end: 3, cols: 2 }, Segment { start: 3, end: 4, cols: 1 }]);
    }

    #[test]
    fn position_to_screen_and_back_roundtrip() {
        let texts = ["hello world bello", "abcdefghijklmnopqrstuvwxyz", "città 😀 fine", "", "ab\tcd", "x"];
        for width in [1, 2, 3, 5, 8, 13, 40] {
            let lines: Vec<String> = texts.iter().map(|s| (*s).to_string()).collect();
            let stamps: Vec<u64> = (1..=lines.len() as u64).collect();
            let mut w = Wrap::new();
            w.update(&lines, &stamps, width);
            for (line, text) in texts.iter().enumerate() {
                let mut col = 0usize;
                loop {
                    let p = Pos::new(line, col);
                    let (row, x) = w.screen_of(&lines, p);
                    assert_eq!(w.pos_at(&lines, row, x), p, "width {width} line {line} col {col}");
                    if col == text.len() {
                        break;
                    }
                    col += text[col..].chars().next().unwrap().len_utf8();
                }
            }
        }
    }

    #[test]
    fn char_at_maps_columns_to_character_starts() {
        let (lines, _, w) = build(&["漢a"], 10);
        assert_eq!(w.char_at(&lines, 0, 0), Some((0, 0)));
        assert_eq!(w.char_at(&lines, 0, 1), Some((0, 0)), "seconda colonna del carattere largo");
        assert_eq!(w.char_at(&lines, 0, 2), Some((0, 3)));
        assert_eq!(w.char_at(&lines, 0, 3), None, "oltre la fine");
    }

    #[test]
    fn update_recomputes_only_changed_lines_and_width_changes_recompute_all() {
        let lines = vec!["uno".to_string(), "due lunghissimo".to_string(), "tre".to_string()];
        let stamps = vec![1u64, 2, 3];
        let mut w = Wrap::new();
        w.update(&lines, &stamps, 5);
        assert_eq!(w._recomputed, 3);
        assert_eq!(w.rows(), 1 + 4 + 1);
        // Stessi timbri e stessa larghezza: niente da ricalcolare.
        w.update(&lines, &stamps, 5);
        assert_eq!(w._recomputed, 0);
        // Una sola riga cambiata.
        let mut edited = lines.clone();
        edited[1] = "due".to_string();
        let stamps2 = vec![1u64, 4, 3];
        w.update(&edited, &stamps2, 5);
        assert_eq!(w._recomputed, 1);
        assert_eq!(w.rows(), 3);
        // Larghezza diversa: tutte le righe.
        w.update(&edited, &stamps2, 3);
        assert_eq!(w._recomputed, 3);
        // Inserimento di una riga: la coda con gli stessi timbri si riusa.
        let mut inserted = edited.clone();
        inserted.insert(1, "nuova".to_string());
        let stamps3 = vec![1u64, 5, 4, 3];
        w.update(&inserted, &stamps3, 3);
        assert_eq!(w._recomputed, 1);
        assert_eq!(w.rows(), 1 + 2 + 1 + 1);
        // Cancellazione: si toglie il segmento cachato, nessuna riga nuova da calcolare.
        let mut removed = inserted.clone();
        removed.remove(1);
        let stamps4 = vec![1u64, 4, 3];
        w.update(&removed, &stamps4, 3);
        assert_eq!(w._recomputed, 0);
        assert_eq!(w.rows(), 3);
    }

    #[test]
    fn large_text_updates_only_the_edited_line() {
        // Circa 200 KB: 2.000 righe da 100 caratteri.
        let line = "parola ".repeat(14) + "fine";
        let lines: Vec<String> = (0..2000).map(|_| line.clone()).collect();
        let mut stamps: Vec<u64> = (1..=lines.len() as u64).collect();
        let mut w = Wrap::new();
        w.update(&lines, &stamps, 60);
        assert!(w.rows() > lines.len());
        let mut edited = lines.clone();
        edited[1000] = "riga cambiata".to_string();
        stamps[1000] = 9999;
        w.update(&edited, &stamps, 60);
        assert_eq!(w._recomputed, 1);
    }
}
