//! Formule scritte come testo, cercate nelle parole di una proposizione.
//!
//! In una formula ogni parola vale com'è. `committ*` vale per tutte le parole che cominciano così,
//! `crea/apri` per una delle due (`pub//sub` è una parola con la barra), `il?` può mancare, `..`
//! lascia passare fino a tre parole. Le formule di un elenco sono separate da `|`.

use std::collections::HashMap;
use std::ops::Range;

use super::super::cards::Word;

/// Parole che `..` può saltare.
const GAP: usize = 3;
/// Lettere minime di un inizio di parola: `ap*` prenderebbe troppo.
const STEM: usize = 3;

enum Piece {
    Words { any: Vec<String>, optional: bool },
    Gap,
}

/// Formule con il valore a cui portano, pronte da cercare.
pub struct Phrases<T> {
    list: Vec<(Vec<Piece>, T)>,
    /// Formule per prima parola intera.
    whole: HashMap<String, Vec<usize>>,
    /// Formule per inizio della prima parola.
    stems: HashMap<String, Vec<usize>>,
}

impl<T: Clone> Phrases<T> {
    pub fn new(lists: impl IntoIterator<Item = (&'static str, T)>) -> Self {
        let mut out = Phrases { list: Vec::new(), whole: HashMap::new(), stems: HashMap::new() };
        for (text, value) in lists {
            for phrase in text.split('|').map(str::trim).filter(|p| !p.is_empty()) {
                out.add(phrase, value.clone());
            }
        }
        out
    }

    fn add(&mut self, phrase: &'static str, value: T) {
        let pieces: Vec<Piece> = phrase
            .split_whitespace()
            .map(|word| match word {
                ".." => Piece::Gap,
                _ => {
                    let optional = word.ends_with('?');
                    Piece::Words { any: choices(word.trim_end_matches('?')), optional }
                }
            })
            .collect();
        let at = self.list.len();
        let Some(Piece::Words { any, optional: false }) = pieces.first() else { panic!("formula senza inizio: {phrase}") };
        for word in any {
            match word.strip_suffix('*') {
                Some(stem) => {
                    assert!(stem.chars().count() >= STEM, "inizio troppo corto: {phrase}");
                    self.stems.entry(stem.to_string()).or_default().push(at);
                }
                None => self.whole.entry(word.clone()).or_default().push(at),
            }
        }
        self.list.push((pieces, value));
    }

    /// Tutte le formule che cominciano in un punto qualsiasi: parole coperte e valore. Di due
    /// formule una dentro l'altra resta la più lunga solo se `same` dice che si escludono.
    pub fn find(&self, words: &[Word], same: impl Fn(&T, &T) -> bool) -> Vec<(Range<usize>, &T)> {
        let mut out: Vec<(Range<usize>, &T)> = Vec::new();
        for at in 0..words.len() {
            let text = words[at].text.as_str();
            let mut try_all = |list: &[usize]| {
                for i in list {
                    let (pieces, value) = &self.list[*i];
                    if let Some(end) = reach(&pieces[1..], words, at + 1, &mut Vec::new()) {
                        out.push((at..end, value));
                    }
                }
            };
            if let Some(list) = self.whole.get(text) {
                try_all(list);
            }
            for (cut, _) in text.char_indices().skip(STEM).chain([(text.len(), ' ')]) {
                if let Some(list) = self.stems.get(&text[..cut]) {
                    try_all(list);
                }
            }
        }
        let covered: Vec<bool> = out
            .iter()
            .enumerate()
            .map(|(i, (r, v))| {
                out.iter().enumerate().any(|(j, (s, w))| {
                    i != j && same(v, w) && s.start <= r.start && r.end <= s.end && (s.len() > r.len() || s.len() == r.len() && j < i)
                })
            })
            .collect();
        let mut keep = covered.iter().map(|c| !c);
        out.retain(|_| keep.next().unwrap());
        out
    }
}

impl<T> Phrases<T> {
    /// Parole dentro `span` che la formula trovata lì ha saltato: non fanno parte del valore.
    pub fn skipped(&self, words: &[Word], span: &Range<usize>) -> Vec<usize> {
        let text = words[span.start].text.as_str();
        let stems = text.char_indices().map(|(cut, _)| cut).skip(STEM).chain([text.len()]).filter_map(|cut| self.stems.get(&text[..cut]));
        let mut best: Option<Vec<usize>> = None;
        for i in self.whole.get(text).into_iter().chain(stems).flatten() {
            let mut skipped = Vec::new();
            if reach(&self.list[*i].0[1..], words, span.start + 1, &mut skipped) == Some(span.end) && best.as_ref().is_none_or(|b| skipped.len() < b.len()) {
                best = Some(skipped);
            }
        }
        best.unwrap_or_default()
    }
}

fn choices(word: &str) -> Vec<String> {
    word.replace("//", "\u{1}").split('/').map(|w| w.replace('\u{1}', "/")).collect()
}

/// Fine della formula se il resto delle sue parole comincia da `at`; in `skipped` le parole saltate
/// da `..`.
fn reach(pieces: &[Piece], words: &[Word], at: usize, skipped: &mut Vec<usize>) -> Option<usize> {
    let Some(piece) = pieces.first() else { return Some(at) };
    match piece {
        Piece::Gap => (0..=GAP).find_map(|skip| {
            let kept = skipped.len();
            skipped.extend(at..at + skip);
            let end = reach(&pieces[1..], words, at + skip, skipped);
            if end.is_none() {
                skipped.truncate(kept);
            }
            end
        }),
        Piece::Words { any, optional } => {
            let hit = words.get(at).is_some_and(|w| any.iter().any(|p| fits(p, &w.text)));
            let kept = skipped.len();
            let end = hit.then(|| reach(&pieces[1..], words, at + 1, skipped)).flatten();
            if end.is_none() {
                skipped.truncate(kept);
            }
            end.or_else(|| optional.then(|| reach(&pieces[1..], words, at, skipped)).flatten())
        }
    }
}

fn fits(pattern: &str, word: &str) -> bool {
    match pattern.strip_suffix('*') {
        Some(stem) => word.starts_with(stem),
        None => pattern == word,
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::cards::words;
    use super::*;

    #[test]
    fn phrases_match_stems_choices_optional_words_and_gaps() {
        let p = Phrases::new([("apri/crea* una? pr | committ*", 1), ("test .. saltat*", 2), ("main | a//b", 3)]);
        let find = |text: &str| p.find(&words(text), |a, b| a == b).into_iter().map(|(r, v)| (r, *v)).collect::<Vec<_>>();
        assert_eq!(find("Creare una PR"), [(0..3, 1)]);
        assert_eq!(find("apri PR e committala"), [(0..2, 1), (3..4, 1)]);
        assert_eq!(find("i test non vanno saltati"), [(1..5, 2)]);
        assert_eq!(find("i test li hai già quasi tutti saltati"), []);
        assert_eq!(find("mainframe, main, a/b, a"), [(1..2, 3), (2..3, 3)]);
    }

    #[test]
    fn the_longest_phrase_wins_among_alternatives() {
        let p = Phrases::new([("cached", "sì"), ("not cached", "no"), ("cached file", "altro")]);
        let found = |same: fn(&&str, &&str) -> bool| p.find(&words("it is not cached"), same).len();
        assert_eq!(found(|_, _| true), 1);
        assert_eq!(found(|_, _| false), 2);
    }
}
