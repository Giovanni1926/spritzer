//! Tratti incollati nel campo della conversazione (#271).
//!
//! Intervalli in byte del testo del campo (righe separate da `\n`). Seguono le modifiche come i
//! segni di SmallMonk: si spostano se la modifica sta prima o dopo, spariscono se la modifica li
//! attraversa. Un tratto riscritto a mano smette cos├¼ di contare come incollato.

use std::ops::Range;

/// Intervalli dei tratti incollati nel campo, ordinati e non sovrapposti.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Pasted {
    spans: Vec<Range<usize>>,
}

impl Pasted {
    pub fn new() -> Self {
        Self::default()
    }

    /// Intervalli (byte) dei tratti incollati.
    pub fn spans(&self) -> &[Range<usize>] {
        &self.spans
    }

    pub fn is_empty(&self) -> bool {
        self.spans.is_empty()
    }

    /// Dimentica tutti i tratti incollati.
    pub fn clear(&mut self) {
        self.spans.clear();
    }

    /// Registra un tratto incollato `range` (byte nel testo attuale). Un tratto vuoto non si segna;
    /// i tratti che si toccano o si sovrappongono si uniscono.
    pub fn add(&mut self, range: Range<usize>) {
        let Some((start, end)) = valid(range) else { return };
        self.spans.push(start..end);
        self.spans.sort_by_key(|s| s.start);
        let mut merged: Vec<Range<usize>> = Vec::with_capacity(self.spans.len());
        for span in self.spans.drain(..) {
            if let Some(last) = merged.last_mut()
                && span.start <= last.end
            {
                last.end = last.end.max(span.end);
            } else {
                merged.push(span);
            }
        }
        self.spans = merged;
    }

    /// Allinea i tratti al passaggio da `old` a `new` (modifica, annulla o ripeti).
    pub fn remap(&mut self, old: &str, new: &str) {
        if old == new || self.spans.is_empty() {
            return;
        }
        let (ob, nb) = (old.as_bytes(), new.as_bytes());
        let mut pre = ob.iter().zip(nb).take_while(|(a, b)| a == b).count();
        while pre > 0 && (!old.is_char_boundary(pre) || !new.is_char_boundary(pre)) {
            pre -= 1;
        }
        let max_suf = (ob.len() - pre).min(nb.len() - pre);
        let mut suf = ob[ob.len() - max_suf..]
            .iter()
            .rev()
            .zip(nb[nb.len() - max_suf..].iter().rev())
            .take_while(|(a, b)| a == b)
            .count();
        while suf > 0 && (!old.is_char_boundary(ob.len() - suf) || !new.is_char_boundary(nb.len() - suf)) {
            suf -= 1;
        }
        let old_end = ob.len() - suf;
        let new_end = nb.len() - suf;
        let delta = new_end as isize - old_end as isize;
        let mut out = Vec::with_capacity(self.spans.len());
        for span in self.spans.drain(..) {
            let moved = if span.end <= pre {
                Some(span)
            } else if span.start >= old_end {
                let s = span.start as isize + delta;
                let e = span.end as isize + delta;
                if s < 0 {
                    None
                } else {
                    let s = (s as usize).min(new.len());
                    let e = (e as usize).min(new.len());
                    Some(s..e)
                }
            } else {
                // La modifica attraversa il tratto: riscritto a mano, non conta più come incollato.
                None
            };
            if let Some(span) = moved
                && !span.is_empty()
            {
                out.push(span);
            }
        }
        self.spans = out;
    }
}

fn valid(range: Range<usize>) -> Option<(usize, usize)> {
    (range.start < range.end).then_some((range.start, range.end))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aggiunge_e_unisce_i_tratti_vicini() {
        let mut p = Pasted::default();
        assert!(p.is_empty());
        p.add(0..3);
        p.add(3..6);
        p.add(10..12);
        p.add(4..5);
        p.add(5..5);
        p.add(12..10);
        assert_eq!(p.spans(), &[0..6, 10..12]);
        p.clear();
        assert!(p.is_empty());
    }

    #[test]
    fn i_tratti_seguono_le_modifiche_prima_e_dopo() {
        let old = "ciao bellezza fine";
        let mut p = Pasted::default();
        p.add(5..13);
        // Inserimento prima del tratto: slitta.
        let mut with = old.to_string();
        with.insert_str(0, "X ");
        let mut q = p.clone();
        q.remap(old, &with);
        assert_eq!(q.spans(), &[7..15]);
        // Inserimento dopo: resta com'era.
        let mut with = old.to_string();
        with.push('!');
        let mut q = p.clone();
        q.remap(old, &with);
        assert_eq!(q.spans(), &[5..13]);
        // Cancellazione prima: si sposta a sinistra.
        let new = old.replacen("ciao ", "", 1);
        let mut q = p.clone();
        q.remap(old, &new);
        assert_eq!(q.spans(), &[0..8]);
        // Inserimento proprio all'inizio lo sposta senza allargarlo; alla fine lo lascia.
        let mut with = old.to_string();
        with.insert(5, 'X');
        let mut q = p.clone();
        q.remap(old, &with);
        assert_eq!(q.spans(), &[6..14]);
        let mut with = old.to_string();
        with.insert(13, 'X');
        let mut q = p.clone();
        q.remap(old, &with);
        assert_eq!(q.spans(), &[5..13]);
        // Niente modifiche: resta com'era.
        let mut q = p.clone();
        q.remap(old, old);
        assert_eq!(q, p);
    }

    #[test]
    fn un_tratto_riscritto_a_mano_non_conta_piu_come_incollato() {
        let old = "scrivi\nlog lungo\n";
        let mut p = Pasted::default();
        p.add(7..16);
        // Inserimento dentro il tratto: sparisce.
        let mut with = old.to_string();
        with.insert(9, 'X');
        let mut q = p.clone();
        q.remap(old, &with);
        assert!(q.is_empty());
        // Cancellazione di parte del tratto: sparisce.
        let new = old.replacen("log lungo", "log", 1);
        let mut q = p.clone();
        q.remap(old, &new);
        assert!(q.is_empty());
        // Cancellazione che termina proprio all'inizio del tratto: resta.
        let new = old.replacen("scrivi\n", "", 1);
        let mut q = p.clone();
        q.remap(old, &new);
        assert_eq!(q.spans(), &[0..9]);
        // Sostituzione che copre il tratto: sparisce.
        let mut q = p.clone();
        q.remap(old, "tutto nuovo\n");
        assert!(q.is_empty());
    }

    #[test]
    fn i_caratteri_multibyte_non_spezzano_gli_intervalli() {
        let old = "città è bella";
        let mut p = Pasted::default();
        let at = old.find("è").unwrap();
        p.add(at..at + "è".len());
        let with = format!("X{old}");
        let mut q = p.clone();
        q.remap(old, &with);
        assert_eq!(q.spans(), &[at + 1..at + 1 + "è".len()]);
        let with = format!("{old}!");
        let mut q = p.clone();
        q.remap(old, &with);
        assert_eq!(q.spans(), &[at..at + "è".len()]);
    }
}
