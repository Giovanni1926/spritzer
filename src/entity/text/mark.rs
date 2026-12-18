//! Intervalli da evidenziare in un testo quando si cerca: ogni parola della query (divisa
//! dagli spazi, senza distinguere maiuscole e minuscole) è cercata in tutte le sue occorrenze.
//! Logica pura: intervalli in byte del testo originale, già ordinati, uniti se vicini e sempre
//! sui confini dei caratteri.

/// Intervalli `(inizio, fine)` di `text` occupati dalle parole di `query`.
pub fn spans(text: &str, query: &str) -> Vec<(usize, usize)> {
    let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).filter(|w| !w.is_empty()).collect();
    if words.is_empty() || text.is_empty() {
        return Vec::new();
    }
    let mut lower = String::with_capacity(text.len());
    // Per ogni carattere minuscolo: offset in `lower` e intervallo nel testo originale.
    let mut chars: Vec<(usize, usize, usize)> = Vec::new();
    for (start, ch) in text.char_indices() {
        let end = start + ch.len_utf8();
        for lc in ch.to_lowercase() {
            chars.push((lower.len(), start, end));
            lower.push(lc);
        }
    }
    let at = |pos: usize| -> Option<usize> {
        if pos == lower.len() {
            Some(chars.len())
        } else {
            chars.binary_search_by_key(&pos, |&(p, _, _)| p).ok()
        }
    };
    let mut out: Vec<(usize, usize)> = Vec::new();
    for w in &words {
        for (i, _) in lower.match_indices(w.as_str()) {
            let (Some(a), Some(b)) = (at(i), at(i + w.len())) else { continue };
            if a >= b {
                continue;
            }
            let (s, e) = (chars[a].1, chars[b - 1].2);
            if e > s {
                out.push((s, e));
            }
        }
    }
    out.sort_unstable();
    let mut merged: Vec<(usize, usize)> = Vec::new();
    for (a, b) in out {
        match merged.last_mut() {
            Some((_, last)) if a <= *last => *last = (*last).max(b),
            _ => merged.push((a, b)),
        }
    }
    merged
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn case_insensitive_and_multiple_words() {
        let t = "Tema, font e lingua";
        assert_eq!(spans(t, "tema"), [(0, 4)]);
        assert_eq!(spans(t, "FONT"), [(6, 10)]);
        assert_eq!(spans(t, "lingua tema"), [(0, 4), (13, 19)]);
        assert_eq!(spans("aaa", "a"), [(0, 3)]);
        assert!(spans(t, "").is_empty());
        assert!(spans(t, "   ").is_empty());
        assert!(spans("", "x").is_empty());
    }

    #[test]
    fn accented_and_repeated() {
        assert_eq!(spans("Più righe, più spazio", "PIÙ"), [(0, 4), (12, 16)]);
        assert_eq!(spans("perché", "perché"), [(0, 7)]);
        assert_eq!(spans("Scrollback (righe)", "scorrimento"), Vec::new());
        assert_eq!(spans("Un tema e un tema", "tema"), [(3, 7), (13, 17)]);
    }
}
