//! Ordine delle forme proposte per una parola sbagliata.
//!
//! I dizionari danno le forme vicine, ma non sempre la più probabile per prima: qui si pesano gli
//! errori che si fanno davvero scrivendo (accento dimenticato, doppia mancante o di troppo, due
//! lettere scambiate, tasto accanto) meno di una lettera qualsiasi, e si preferiscono le parole
//! comuni ([`super::words_it`], [`super::words_en`]) a quelle rare. Funzioni pure.

use std::borrow::Borrow;

use crate::entity::i18n::Lang;

use super::spell_lang::is_technical;
use super::words_en::WORDS as WORDS_EN;
use super::words_it::WORDS as WORDS_IT;

/// Vantaggio di una parola comune.
const COMMON: f32 = 0.45;
/// Peso della posizione nell'elenco del dizionario.
const PLACE: f32 = 0.13;
/// Svantaggio di una forma spezzata in due parole.
const SPLIT: f32 = 0.55;
/// Svantaggio di una prima lettera diversa: chi scrive raramente sbaglia la prima.
const FIRST: f32 = 0.35;
/// Svantaggio di una forma con la maiuscola (nome proprio) per una parola scritta in minuscolo.
const PROPER: f32 = 0.6;

/// Distanza massima di una parola comune da aggiungere alle forme del dizionario.
const NEAR: f32 = 0.9;

const ROWS: [&str; 3] = ["qwertyuiopè+", "asdfghjklòàù", "zxcvbnm,.-"];

/// Lettera senza accento.
pub(super) fn plain(c: char) -> char {
    match c {
        'à' | 'á' => 'a',
        'è' | 'é' => 'e',
        'ì' | 'í' => 'i',
        'ò' | 'ó' => 'o',
        'ù' | 'ú' => 'u',
        _ => c,
    }
}

/// Vero se i due tasti sono vicini sulla tastiera italiana (stessa riga o riga accanto).
fn neighbours(a: char, b: char) -> bool {
    let at = |c: char| ROWS.iter().enumerate().find_map(|(r, row)| row.chars().position(|k| k == c).map(|p| (r, p)));
    match (at(a), at(b)) {
        (Some((ra, pa)), Some((rb, pb))) => ra.abs_diff(rb) <= 1 && pa.abs_diff(pb) <= 1,
        _ => false,
    }
}

fn swap_cost(a: char, b: char) -> f32 {
    if a == b {
        0.0
    } else if plain(a) == plain(b) {
        0.15
    } else if neighbours(a, b) {
        0.8
    } else {
        1.0
    }
}

/// Distanza pesata fra la parola scritta e una forma: più è bassa, più l'errore è comune.
pub fn typing_distance(typed: &str, form: &str) -> f32 {
    let a: Vec<char> = typed.chars().collect();
    let b: Vec<char> = form.chars().collect();
    let width = b.len() + 1;
    let mut dp = vec![0.0f32; (a.len() + 1) * width];
    // Una lettera uguale alla precedente è una doppia: mancante o di troppo pesa meno.
    let gap = |s: &[char], i: usize| if i > 0 && s[i] == s[i - 1] { 0.5 } else { 0.9 };
    for i in 1..=a.len() {
        dp[i * width] = dp[(i - 1) * width] + gap(&a, i - 1);
    }
    for j in 1..=b.len() {
        dp[j] = dp[j - 1] + gap(&b, j - 1);
    }
    for i in 1..=a.len() {
        for j in 1..=b.len() {
            let mut v = (dp[(i - 1) * width + j] + gap(&a, i - 1))
                .min(dp[i * width + j - 1] + gap(&b, j - 1))
                .min(dp[(i - 1) * width + j - 1] + swap_cost(a[i - 1], b[j - 1]));
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                v = v.min(dp[(i - 2) * width + j - 2] + 0.6);
            }
            dp[i * width + j] = v;
        }
    }
    dp[a.len() * width + b.len()]
}

/// Costo di una forma che chi chiama già si aspetta: solo l'errore, senza contare quanto è comune.
/// Nelle parole corte la prima lettera si sbaglia come le altre.
pub fn cost(typed: &str, form: &str) -> f32 {
    let first = form.chars().next().map(plain) != typed.chars().next().map(plain);
    let away = if !first { 0.0 } else if typed.chars().count() < 5 { 0.1 } else { FIRST };
    typing_distance(typed, form) + away + if form.contains([' ', '-']) { SPLIT } else { 0.0 }
}

/// Vero se `word` (in minuscolo) è fra le parole comuni di una delle due lingue o del mestiere.
pub fn is_common(word: &str) -> bool {
    WORDS_IT.binary_search(&word).is_ok() || WORDS_EN.binary_search(&word).is_ok() || is_technical(word)
}

/// Parole comuni di una lingua.
pub fn common(lang: Lang) -> &'static [&'static str] {
    match lang {
        Lang::It => WORDS_IT,
        Lang::En => WORDS_EN,
    }
}

/// Parole dell'elenco a circa un errore da `typed`: completano le forme del dizionario.
pub fn near<'a>(typed: &str, words: impl IntoIterator<Item = impl Borrow<&'a str>>) -> Vec<String> {
    let len = typed.chars().count();
    words
        .into_iter()
        .map(|w| *w.borrow())
        .filter(|w| w.chars().count().abs_diff(len) <= 1 && typing_distance(typed, w) <= NEAR)
        .map(str::to_string)
        .collect()
}

/// Ordina le forme proposte (`forms`, nell'ordine del dizionario) dalla più probabile, senza
/// doppioni, ognuna con il suo costo.
pub fn rank(typed: &str, forms: &[String]) -> Vec<(f32, String)> {
    let lower = typed.to_lowercase();
    let mut scored: Vec<(f32, &String)> = Vec::new();
    for (place, form) in forms.iter().enumerate() {
        let f = form.to_lowercase();
        // Fra due forme che differiscono per la maiuscola resta quella minuscola.
        let doubled = |s: &String| s != form && s.to_lowercase() == f;
        if f == lower
            || scored.iter().any(|(_, s)| *s == form || doubled(s))
            || (*form != f && forms[place + 1..].contains(&f))
        {
            continue;
        }
        let mut cost = typing_distance(&lower, &f) + PLACE * place.min(8) as f32;
        if is_common(&f) {
            cost -= COMMON;
        }
        if f.contains([' ', '-']) {
            cost += SPLIT;
        }
        if f.chars().next().map(plain) != lower.chars().next().map(plain) {
            cost += FIRST;
        }
        if form.chars().next().is_some_and(char::is_uppercase) && !typed.chars().next().is_some_and(char::is_uppercase) {
            cost += PROPER;
        }
        scored.push((cost, form));
    }
    scored.sort_by(|a, b| a.0.total_cmp(&b.0));
    scored.into_iter().map(|(c, f)| (c, f.clone())).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn common_typing_errors_cost_less_than_a_random_letter() {
        assert!(typing_distance("piu", "più") < typing_distance("piu", "pio"));
        assert!(typing_distance("controlo", "controllo") < typing_distance("controlo", "controlso"));
        assert!(typing_distance("tetso", "testo") < typing_distance("tetso", "tetro"));
        assert!(typing_distance("casa", "cada") < typing_distance("casa", "capa"), "s e d sono vicine");
        assert_eq!(typing_distance("casa", "casa"), 0.0);
        assert!(typing_distance("", "ab") > 1.0);
    }

    fn order(typed: &str, forms: &[&str]) -> Vec<String> {
        let forms: Vec<String> = forms.iter().map(|w| w.to_string()).collect();
        rank(typed, &forms).into_iter().map(|(_, f)| f).collect()
    }

    #[test]
    fn the_likely_form_comes_first() {
        assert_eq!(order("piu", &["Piu", "pie", "piè", "più"])[0], "più");
        assert_eq!(order("messagio", &["messaggi", "Messaggio", "messapio", "messaggio"])[0], "messaggio");
        assert_eq!(order("teh", &["tech", "the"])[0], "the");
        assert_eq!(order("Teh", &["The", "the"]).len(), 1, "niente doppioni che differiscono per la maiuscola");
        assert!(order("casa", &["casa"]).is_empty());
    }

    #[test]
    fn common_words_complete_the_dictionary_forms() {
        assert!(near("finstra", common(Lang::It)).contains(&"finestra".to_string()));
        assert!(near("fles", common(Lang::En)).contains(&"files".to_string()));
        assert!(near("zzzzzz", common(Lang::It)).is_empty());
    }
}
