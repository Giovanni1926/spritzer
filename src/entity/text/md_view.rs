//! Calcoli puri dell'anteprima Markdown, indipendenti dal disegno: larghezze delle colonne delle
//! tabelle, corrispondenza fra righe del sorgente e posizioni verticali (scorrimento
//! sincronizzato), ricerca nel testo impaginato, parole e testo della selezione.
//!
//! L'anteprima è fatta di «pezzi» di testo in ordine di lettura (paragrafi, celle, righe di
//! codice); le posizioni sono (pezzo, scostamento in unità UTF-16), come in DirectWrite.

/// Posizione nel testo dell'anteprima: (indice del pezzo, scostamento UTF-16).
pub type Pos = (usize, u32);

/// Larghezze delle colonne di una tabella. `mins` = larghezza minima (parola più lunga) e `nats`
/// = larghezza naturale (testo su una riga) di ogni colonna, margini interni compresi.
/// Se il testo naturale ci sta lo si usa; altrimenti lo spazio oltre il minimo si divide in
/// proporzione a quanto ogni colonna vorrebbe; se neanche i minimi ci stanno la tabella resta
/// più larga di `avail` (scorrimento orizzontale).
pub fn table_widths(mins: &[f32], nats: &[f32], avail: f32) -> Vec<f32> {
    let nats: Vec<f32> = nats.iter().zip(mins).map(|(n, m)| n.max(*m)).collect();
    let sum_nat: f32 = nats.iter().sum();
    let sum_min: f32 = mins.iter().sum();
    if sum_nat <= avail {
        return nats;
    }
    if sum_min >= avail || sum_nat <= sum_min {
        return mins.to_vec();
    }
    let k = (avail - sum_min) / (sum_nat - sum_min);
    mins.iter().zip(&nats).map(|(m, n)| m + (n - m) * k).collect()
}

/// Corrispondenza monotona fra righe del sorgente e posizioni verticali dell'anteprima, con
/// interpolazione lineare fra i punti noti.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LineMap {
    pts: Vec<(f32, f32)>,
}

impl LineMap {
    /// `points` = (riga del sorgente, y) nell'ordine di impaginazione. Si tengono solo i punti
    /// che vanno avanti in entrambe le coordinate (le note in fondo al documento, definite a
    /// metà del sorgente, si scartano); si aggiungono l'inizio (0, 0) e la fine (`lines`, `height`).
    pub fn new(points: impl IntoIterator<Item = (usize, f32)>, lines: usize, height: f32) -> Self {
        let mut pts = vec![(0.0f32, 0.0f32)];
        for (l, y) in points {
            let (pl, py) = *pts.last().unwrap();
            let l = l as f32;
            if l > pl && y >= py {
                pts.push((l, y));
            } else if l == pl && pts.len() == 1 && y > py {
                // Prima riga più in basso dell'inizio (margine): resta l'origine.
            }
        }
        let (pl, py) = *pts.last().unwrap();
        let end = (lines as f32).max(pl + 1.0);
        pts.push((end, height.max(py)));
        Self { pts }
    }

    /// Posizione verticale della riga (frazionaria) del sorgente.
    pub fn y_of(&self, line: f32) -> f32 {
        interp(&self.pts, line, |p| p.0, |p| p.1)
    }

    /// Riga (frazionaria) del sorgente alla posizione verticale.
    pub fn line_of(&self, y: f32) -> f32 {
        interp(&self.pts, y, |p| p.1, |p| p.0)
    }
}

fn interp(pts: &[(f32, f32)], v: f32, key: impl Fn(&(f32, f32)) -> f32, val: impl Fn(&(f32, f32)) -> f32) -> f32 {
    let Some(first) = pts.first() else { return 0.0 };
    if v <= key(first) {
        return val(first);
    }
    for w in pts.windows(2) {
        let (a, b) = (&w[0], &w[1]);
        if v <= key(b) {
            let span = key(b) - key(a);
            if span <= f32::EPSILON {
                return val(a);
            }
            return val(a) + (val(b) - val(a)) * (v - key(a)) / span;
        }
    }
    val(pts.last().unwrap())
}

/// Carattere ridotto per la ricerca senza distinzione fra maiuscole e minuscole (un solo carattere).
fn fold(c: char) -> char {
    let mut l = c.to_lowercase();
    match (l.next(), l.next()) {
        (Some(x), None) => x,
        _ => c,
    }
}

/// Occorrenze di `query` nei pezzi (maiuscole = minuscole): (pezzo, inizio, lunghezza) in UTF-16.
pub fn find_all(pieces: &[&str], query: &str) -> Vec<(usize, u32, u32)> {
    let q: Vec<char> = query.chars().map(fold).collect();
    let mut out = Vec::new();
    if q.is_empty() {
        return out;
    }
    for (p, text) in pieces.iter().enumerate() {
        let chars: Vec<char> = text.chars().collect();
        if chars.len() < q.len() {
            continue;
        }
        // Scostamento UTF-16 di ogni carattere.
        let mut offs = Vec::with_capacity(chars.len() + 1);
        let mut o = 0u32;
        for c in &chars {
            offs.push(o);
            o += c.len_utf16() as u32;
        }
        offs.push(o);
        let folded: Vec<char> = chars.iter().map(|&c| fold(c)).collect();
        let mut k = 0;
        while k + q.len() <= folded.len() {
            if folded[k..k + q.len()] == q[..] {
                out.push((p, offs[k], offs[k + q.len()] - offs[k]));
                k += q.len();
            } else {
                k += 1;
            }
        }
    }
    out
}

/// Byte di `text` corrispondente allo scostamento UTF-16 (limitato alla fine).
pub fn byte_at(text: &str, off: u32) -> usize {
    let mut o = 0u32;
    for (b, c) in text.char_indices() {
        if o >= off {
            return b;
        }
        o += c.len_utf16() as u32;
    }
    text.len()
}

/// Lunghezza di `text` in unità UTF-16.
pub fn utf16_len(text: &str) -> u32 {
    text.encode_utf16().count() as u32
}

/// Parola intorno allo scostamento (doppio click): (inizio, fine) in UTF-16. Fuori da una
/// parola seleziona il solo carattere.
pub fn word_at(text: &str, off: u32) -> (u32, u32) {
    let chars: Vec<(u32, char)> = {
        let mut o = 0u32;
        text.chars()
            .map(|c| {
                let r = (o, c);
                o += c.len_utf16() as u32;
                r
            })
            .collect()
    };
    if chars.is_empty() {
        return (0, 0);
    }
    let word = |c: char| c.is_alphanumeric() || c == '_';
    let mut k = chars.iter().position(|&(o, _)| o >= off).unwrap_or(chars.len());
    if k == chars.len() || (!word(chars[k].1) && k > 0 && word(chars[k - 1].1)) {
        k = k.saturating_sub(1);
    }
    let end_of = |k: usize| chars.get(k + 1).map_or(utf16_len(text), |c| c.0);
    if !word(chars[k].1) {
        return (chars[k].0, end_of(k));
    }
    let mut s = k;
    while s > 0 && word(chars[s - 1].1) {
        s -= 1;
    }
    let mut e = k;
    while e + 1 < chars.len() && word(chars[e + 1].1) {
        e += 1;
    }
    (chars[s].0, end_of(e))
}

/// Testo fra due posizioni (in qualsiasi ordine). `joins[i]` è il separatore da mettere prima
/// del pezzo `i` quando la selezione arriva da quello prima (a capo, tab fra le celle).
pub fn selection_text(pieces: &[&str], joins: &[&str], a: Pos, b: Pos) -> String {
    let (a, b) = if a <= b { (a, b) } else { (b, a) };
    let mut out = String::new();
    for p in a.0..=b.0.min(pieces.len().saturating_sub(1)) {
        let text = pieces[p];
        let s = if p == a.0 { byte_at(text, a.1) } else { 0 };
        let e = if p == b.0 { byte_at(text, b.1) } else { text.len() };
        if p > a.0 {
            out.push_str(joins.get(p).copied().unwrap_or("\n"));
        }
        if s < e {
            out.push_str(&text[s..e]);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_columns_fit_or_shrink_or_overflow() {
        assert_eq!(table_widths(&[20.0, 30.0], &[50.0, 60.0], 200.0), vec![50.0, 60.0], "ci sta: larghezza naturale");
        let w = table_widths(&[20.0, 20.0], &[120.0, 40.0], 100.0);
        assert!((w.iter().sum::<f32>() - 100.0).abs() < 0.01);
        assert!(w[0] > w[1], "la colonna più lunga prende più spazio: {w:?}");
        assert!(w[0] >= 20.0 && w[1] >= 20.0);
        assert_eq!(table_widths(&[80.0, 90.0], &[200.0, 300.0], 100.0), vec![80.0, 90.0], "troppo stretta: minimi, si scorre");
    }

    #[test]
    fn line_map_interpolates_both_ways_and_skips_backwards() {
        // Titolo alla riga 0, paragrafo alla 2 (y 40), codice alla 5 (y 100), nota (riga 3) in fondo.
        let m = LineMap::new([(0, 0.0), (2, 40.0), (5, 100.0), (3, 300.0)], 10, 200.0);
        assert_eq!(m.y_of(0.0), 0.0);
        assert_eq!(m.y_of(2.0), 40.0);
        assert_eq!(m.y_of(3.5), 70.0);
        assert_eq!(m.y_of(10.0), 200.0);
        assert_eq!(m.y_of(50.0), 200.0);
        assert_eq!(m.line_of(70.0), 3.5);
        assert_eq!(m.line_of(150.0), 7.5);
        assert_eq!(m.line_of(-5.0), 0.0);
        // Andata e ritorno.
        for l in [0.0, 1.0, 2.7, 4.2, 8.0] {
            assert!((m.line_of(m.y_of(l)) - l).abs() < 1e-4);
        }
    }

    #[test]
    fn line_map_handles_same_y_blocks() {
        let m = LineMap::new([(1, 10.0), (2, 10.0), (4, 30.0)], 4, 30.0);
        assert_eq!(m.y_of(2.0), 10.0);
        assert!(m.line_of(10.0) <= 2.0);
        assert_eq!(LineMap::new([], 0, 0.0).y_of(3.0), 0.0);
    }

    #[test]
    fn search_is_case_insensitive_and_utf16() {
        let pieces = ["Città e CITTÀ", "nulla", "😀città"];
        let m = find_all(&pieces, "città");
        assert_eq!(m, vec![(0, 0, 5), (0, 8, 5), (2, 2, 5)]);
        assert!(find_all(&pieces, "").is_empty());
        assert_eq!(find_all(&["aaaa"], "aa"), vec![(0, 0, 2), (0, 2, 2)], "occorrenze che non si sovrappongono");
    }

    #[test]
    fn word_selection() {
        let t = "ciao, mondo_bello 😀x";
        assert_eq!(word_at(t, 2), (0, 4));
        assert_eq!(word_at(t, 4), (0, 4), "subito dopo la parola");
        assert_eq!(word_at(t, 7), (6, 17));
        assert_eq!(word_at(t, 5), (5, 6), "spazio: solo il carattere");
        assert_eq!(word_at(t, 99), (20, 21));
        assert_eq!(word_at("", 0), (0, 0));
    }

    #[test]
    fn selection_across_pieces_with_cells_and_code() {
        // Paragrafo, poi una tabella 2x2 (tab fra le celle, a capo fra le righe), poi codice.
        let pieces = ["Primo paragrafo", "A", "B", "1", "2", "let x = 1;"];
        let joins = ["", "\n", "\t", "\n", "\t", "\n"];
        assert_eq!(selection_text(&pieces, &joins, (0, 6), (0, 15)), "paragrafo");
        assert_eq!(selection_text(&pieces, &joins, (1, 0), (4, 1)), "A\tB\n1\t2");
        assert_eq!(selection_text(&pieces, &joins, (5, 4), (3, 0)), "1\t2\nlet ", "ordine inverso");
        assert_eq!(selection_text(&["è😀a"], &[""], (0, 1), (0, 3)), "😀");
        assert_eq!(byte_at("è😀a", 3), "è😀".len());
    }
}
