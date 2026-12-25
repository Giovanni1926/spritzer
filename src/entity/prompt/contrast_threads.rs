//! Filo a margine fra le richieste in contrasto (#240): quali contrasti stanno sullo stesso filo,
//! in quale corsia e con quali tratti. Niente pixel: le righe sono quelle di schermo, contate
//! dall'inizio del testo, le disegna il boundary.

use std::ops::Range;

/// Corsie del margine: la 0 è la più a sinistra, la 1 è quella accanto ai simboli.
pub const LANES: usize = 2;

/// Una frase di un contrasto: il suo intervallo nel testo (due contrasti con la stessa frase
/// stanno sullo stesso filo) e la sua prima riga di schermo.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Phrase {
    pub range: Range<usize>,
    pub row: usize,
}

/// Un contrasto da mostrare: la nota e le sue due frasi.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Contrast {
    pub note: usize,
    pub phrases: [Phrase; 2],
    /// Da decidere; altrimenti è un consiglio.
    pub decide: bool,
}

/// Aggancio del filo verso la riga di una frase.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hook {
    pub row: usize,
    pub decide: bool,
}

/// Tratto verticale del filo, fra due righe agganciate consecutive.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Span {
    pub from: usize,
    pub to: usize,
    pub decide: bool,
}

/// Il filo di un gruppo di contrasti, nella sua corsia.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Thread {
    pub lane: usize,
    pub hooks: Vec<Hook>,
    pub spans: Vec<Span>,
}

/// La coppia accesa (mouse o nota aperta), da ridisegnare sopra il suo filo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lit {
    pub note: usize,
    pub lane: usize,
    /// Righe delle due frasi, dall'alto.
    pub rows: [usize; 2],
    pub decide: bool,
}

/// I fili da disegnare.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Threads {
    pub threads: Vec<Thread>,
    /// In ordine di disegno: quella del mouse per ultima, quindi sopra. Se non è vuoto, i fili si
    /// attenuano.
    pub lit: Vec<Lit>,
}

/// Componenti connesse: indici dei contrasti che, direttamente o no, hanno frasi in comune.
/// Prima i gruppi con almeno un «da decidere», poi nell'ordine del testo.
fn groups(contrasts: &[Contrast]) -> Vec<Vec<usize>> {
    let shares = |a: &Contrast, b: &Contrast| a.phrases.iter().any(|p| b.phrases.iter().any(|q| p.range == q.range));
    let mut groups: Vec<Vec<usize>> = Vec::new();
    for (i, c) in contrasts.iter().enumerate() {
        // Un contrasto che tocca più gruppi li unisce tutti.
        let (linked, rest): (Vec<_>, Vec<_>) =
            groups.into_iter().partition(|g| g.iter().any(|&k| shares(&contrasts[k], c)));
        let mut merged: Vec<usize> = linked.into_iter().flatten().collect();
        merged.push(i);
        groups = rest;
        groups.push(merged);
    }
    groups.sort_by_key(|g| {
        let advice_only = g.iter().all(|&i| !contrasts[i].decide);
        let start = g.iter().flat_map(|&i| contrasts[i].phrases.iter().map(|p| p.range.start)).min();
        (advice_only, start)
    });
    groups
}

/// Agganci e tratti di un gruppo: ognuno ha il colore del contrasto più grave che ci passa.
fn thread(lane: usize, group: &[usize], contrasts: &[Contrast]) -> Thread {
    let mut rows: Vec<usize> = group.iter().flat_map(|&i| contrasts[i].phrases.iter().map(|p| p.row)).collect();
    rows.sort_unstable();
    rows.dedup();
    let hooks = rows
        .iter()
        .map(|&row| Hook {
            row,
            decide: group.iter().any(|&i| contrasts[i].decide && contrasts[i].phrases.iter().any(|p| p.row == row)),
        })
        .collect();
    let spans = rows
        .windows(2)
        .map(|w| {
            let (from, to) = (w[0], w[1]);
            let covers = |c: &Contrast| {
                let [a, b] = [c.phrases[0].row, c.phrases[1].row];
                a.min(b) <= from && a.max(b) >= to
            };
            let decide = group.iter().any(|&i| contrasts[i].decide && covers(&contrasts[i]));
            Span { from, to, decide }
        })
        .collect();
    Thread { lane, hooks, spans }
}

/// I fili di `contrasts`. `hover` è la nota sotto il mouse, `open` le note aperte: il loro gruppo,
/// se non ha una corsia, prende la seconda (il mouse ha la precedenza). La prima non si cede.
pub fn layout(contrasts: &[Contrast], hover: Option<usize>, open: &[usize]) -> Threads {
    let groups = groups(contrasts);
    let group_of = |note: usize| groups.iter().position(|g| g.iter().any(|&i| contrasts[i].note == note));
    let mut visible: Vec<usize> = (0..groups.len().min(LANES)).collect();
    let hovered = hover.and_then(group_of);
    let opened = open.iter().copied().find_map(group_of);
    // Con meno di due gruppi le corsie bastano per tutti: qui le due corsie sono già piene.
    for g in [hovered, opened].into_iter().flatten() {
        if !visible.contains(&g) && hovered.is_none_or(|h| h == g || visible[1] != h) {
            visible[1] = g;
        }
    }

    let threads = visible.iter().enumerate().map(|(lane, &g)| thread(lane, &groups[g], contrasts)).collect();
    let mut notes: Vec<usize> = open.iter().copied().filter(|&n| Some(n) != hover).collect();
    notes.extend(hover);
    let lit = notes
        .into_iter()
        .filter_map(|note| {
            let lane = visible.iter().position(|&g| Some(g) == group_of(note))?;
            let c = contrasts.iter().find(|c| c.note == note)?;
            let mut rows = [c.phrases[0].row, c.phrases[1].row];
            rows.sort_unstable();
            Some(Lit { note, lane, rows, decide: c.decide })
        })
        .collect();
    Threads { threads, lit }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Contrasto fra due frasi indicate dalla riga (l'intervallo è dieci volte la riga).
    fn c(note: usize, a: usize, b: usize, decide: bool) -> Contrast {
        let phrase = |row: usize| Phrase { range: row * 10..row * 10 + 5, row };
        Contrast { note, phrases: [phrase(a), phrase(b)], decide }
    }

    fn hooks(t: &Thread) -> Vec<(usize, bool)> {
        t.hooks.iter().map(|h| (h.row, h.decide)).collect()
    }

    fn spans(t: &Thread) -> Vec<(usize, usize, bool)> {
        t.spans.iter().map(|s| (s.from, s.to, s.decide)).collect()
    }

    #[test]
    fn one_contrast_is_one_thread_with_two_hooks() {
        // L'ordine delle due frasi non conta.
        let out = layout(&[c(3, 7, 2, true)], None, &[]);
        assert_eq!(out.threads.len(), 1);
        assert_eq!(out.threads[0].lane, 0);
        assert_eq!(hooks(&out.threads[0]), [(2, true), (7, true)]);
        assert_eq!(spans(&out.threads[0]), [(2, 7, true)]);
        assert!(out.lit.is_empty());
        assert_eq!(layout(&[], Some(1), &[2]), Threads::default());
    }

    #[test]
    fn a_shared_phrase_joins_the_threads_and_each_stretch_takes_the_worst() {
        // Tre contrasti: due condividono la riga 0 (uno da decidere, uno consiglio).
        let list = [c(0, 0, 4, true), c(1, 1, 6, true), c(2, 0, 5, false)];
        let out = layout(&list, None, &[]);
        assert_eq!(out.threads.len(), 2);
        assert_eq!(hooks(&out.threads[0]), [(0, true), (4, true), (5, false)]);
        assert_eq!(spans(&out.threads[0]), [(0, 4, true), (4, 5, false)]);
        assert_eq!((out.threads[1].lane, spans(&out.threads[1])), (1, vec![(1, 6, true)]));
    }

    #[test]
    fn a_contrast_joining_two_groups_merges_them() {
        let list = [c(0, 0, 1, true), c(1, 5, 6, true), c(2, 1, 5, false)];
        let out = layout(&list, None, &[]);
        assert_eq!(out.threads.len(), 1);
        assert_eq!(spans(&out.threads[0]), [(0, 1, true), (1, 5, false), (5, 6, true)]);
    }

    /// Cinque contrasti in quattro gruppi: (0,1) è quello di righe 0-8.
    fn five() -> Vec<Contrast> {
        vec![c(0, 0, 4, true), c(1, 0, 8, false), c(2, 1, 6, true), c(3, 2, 3, false), c(4, 5, 7, true)]
    }

    #[test]
    fn at_rest_only_two_threads_decide_first_then_text_order() {
        let out = layout(&five(), None, &[]);
        assert_eq!(out.threads.len(), LANES);
        assert_eq!(hooks(&out.threads[0]).first(), Some(&(0, true)));
        assert_eq!(spans(&out.threads[1]), [(1, 6, true)]);
    }

    #[test]
    fn a_hidden_group_takes_the_second_lane_when_lit() {
        let list = five();
        for (hover, open) in [(Some(4), vec![]), (None, vec![4])] {
            let out = layout(&list, hover, &open);
            assert_eq!(hooks(&out.threads[0]).first(), Some(&(0, true)), "la prima resta");
            assert_eq!(spans(&out.threads[1]), [(5, 7, true)]);
            assert_eq!(out.lit, [Lit { note: 4, lane: 1, rows: [5, 7], decide: true }]);
        }
        // Mouse e nota aperta su gruppi nascosti: la seconda corsia è del mouse.
        let out = layout(&list, Some(3), &[4]);
        assert_eq!(spans(&out.threads[1]), [(2, 3, false)]);
        assert_eq!(out.lit.iter().map(|l| l.note).collect::<Vec<_>>(), [3]);
        // Se ci stanno si accendono entrambe, con quella del mouse sopra.
        let out = layout(&list, Some(1), &[4]);
        assert_eq!(out.lit.iter().map(|l| (l.note, l.lane)).collect::<Vec<_>>(), [(4, 1), (1, 0)]);
        // La nota aperta non toglie la corsia a quella del mouse.
        let out = layout(&list, Some(2), &[4]);
        assert_eq!(out.lit.iter().map(|l| l.note).collect::<Vec<_>>(), [2]);
    }

    #[test]
    fn advice_only_and_missing_ignored_notes() {
        // Solo consigli: nell'ordine del testo, tutto consiglio.
        let out = layout(&[c(0, 5, 9, false), c(1, 1, 2, false)], None, &[]);
        assert_eq!(spans(&out.threads[0]), [(1, 2, false)]);
        assert!(out.threads.iter().flat_map(|t| &t.hooks).all(|h| !h.decide));
        // Una nota ignorata non è nell'elenco: se è la nota aperta non accende niente.
        assert!(layout(&[c(0, 5, 9, false)], Some(7), &[8]).lit.is_empty());
    }

    #[test]
    fn two_phrases_on_one_row_have_one_hook() {
        let phrase = |range: Range<usize>| Phrase { range, row: 3 };
        let one = Contrast { note: 0, phrases: [phrase(0..5), phrase(6..9)], decide: true };
        let out = layout(&[one], Some(0), &[]);
        assert_eq!(hooks(&out.threads[0]), [(3, true)]);
        assert!(out.threads[0].spans.is_empty());
        assert_eq!(out.lit[0].rows, [3, 3]);
    }
}
