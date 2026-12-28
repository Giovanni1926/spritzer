//! Frase che contiene un punto del testo. Punti in percorsi (`sql.rs`), versioni, ellissi e
//! abbreviazioni non la chiudono.

use std::ops::Range;

/// Caratteri che chiudono una frase.
fn is_terminator(c: char) -> bool {
    matches!(c, '.' | '!' | '?' | '\n' | '\r')
}

/// Abbreviazioni comuni che finiscono con il punto: il punto non chiude la frase.
fn is_abbreviation(word: &str) -> bool {
    let w = word.trim_matches(|c: char| !c.is_alphanumeric() && c != '.');
    if w.is_empty() {
        return false;
    }
    // Iniziale singola: «G. Rossi», «v. 3».
    if w.chars().count() == 1 && w.chars().all(|c| c.is_alphabetic()) {
        return true;
    }
    matches!(
        w.to_lowercase().as_str(),
        "es" | "ecc"
            | "sig"
            | "sigg"
            | "dott"
            | "ing"
            | "prof"
            | "avv"
            | "art"
            | "vol"
            | "pag"
            | "pagg"
            | "fig"
            | "tab"
            | "cfr"
            | "vs"
            | "etc"
            | "e.g"
            | "i.e"
            | "n"
            | "num"
            | "tel"
            | "ca"
            | "min"
            | "max"
            | "al"
            | "circ"
            | "sez"
            | "cap"
            | "par"
            | "ord"
            | "ed"
            | "ediz"
            | "trad"
            | "sec"
            | "sen"
            | "on"
    )
}

/// Vero se il punto in `i` chiude davvero una frase: no dentro percorsi, versioni, numeri,
/// ellissi o abbreviazioni come `es.` e `sig.`.
fn is_sentence_dot(text: &str, i: usize) -> bool {
    let after = text[i + 1..].chars().next();
    if after.is_some_and(|c| c.is_alphanumeric() || matches!(c, '_' | '.' | '-' | '/' | '\\' | '@' | ':')) {
        return false;
    }
    if text[..i].chars().next_back() == Some('.') {
        return false;
    }
    let start = text[..i]
        .char_indices()
        .rev()
        .take_while(|(_, c)| !c.is_whitespace() && !matches!(c, '(' | '[' | '"' | '\'' | '«' | '“'))
        .map(|(j, _)| j)
        .last()
        .unwrap_or(i);
    !is_abbreviation(&text[start..i])
}

/// Vero se il carattere in `i` separa due frasi.
fn is_sentence_boundary(text: &str, i: usize, c: char) -> bool {
    match c {
        '.' => is_sentence_dot(text, i),
        '!' | '?' | '\n' => true,
        // In CRLF il confine è il \n, non il \r.
        '\r' => text[i + 1..].chars().next() != Some('\n'),
        _ => false,
    }
}

/// Frase che contiene il cursore (byte): dall'ultimo `.`, `!`, `?` o a capo prima
/// del cursore fino al successivo (o alla fine del testo). Punti in percorsi (`sql.rs`),
/// versioni, ellissi e abbreviazioni non chiudono la frase. L'intervallo include il
/// terminatore finale quando c'è.
pub fn current_sentence(text: &str, cursor: usize) -> Range<usize> {
    let mut cursor = cursor.min(text.len());
    while cursor > 0 && !text.is_char_boundary(cursor) {
        cursor -= 1;
    }
    let mut start = 0;
    let mut end = text.len();
    for (i, c) in text.char_indices() {
        if !is_terminator(c) || !is_sentence_boundary(text, i, c) {
            continue;
        }
        let after = i + c.len_utf8();
        if after <= cursor {
            start = after;
        } else {
            end = after;
            break;
        }
    }
    // Gli spazi subito dopo il terminatore non fanno parte della frase nuova.
    while start < cursor {
        match text[start..].chars().next() {
            Some(c @ (' ' | '\t')) => start += c.len_utf8(),
            _ => break,
        }
    }
    start..end
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn current_sentence_starts_ends_and_clamps_the_cursor() {
        let text = "Fai una cosa";
        assert_eq!(current_sentence(text, 0), 0..text.len());
        assert_eq!(current_sentence(text, text.len()), 0..text.len());
        assert_eq!(current_sentence(text, 5), 0..text.len());
        // Cursore oltre la fine o dentro un carattere multibyte: resta nel testo.
        assert_eq!(current_sentence(text, text.len() + 10), 0..text.len());
        let utf8 = "Perché sì";
        let mid = utf8.find('é').unwrap() + 1;
        assert!(!utf8.is_char_boundary(mid), "il cursore deve stare dentro il carattere multibyte");
        assert_eq!(current_sentence(utf8, mid), 0..utf8.len());
        assert_eq!(current_sentence("", 0), 0..0);
    }

    #[test]
    fn current_sentence_follows_newlines_and_punctuation() {
        let text = "prima riga\nseconda riga";
        assert_eq!(current_sentence(text, 3), 0..11);
        assert_eq!(current_sentence(text, 12), 11..text.len());
        // Dopo un a capo il cursore è nella riga nuova.
        assert_eq!(current_sentence(text, 11), 11..text.len());

        let text = "Uno. Due! Tre? Quattro";
        assert_eq!(current_sentence(text, 0), 0..4);
        assert_eq!(current_sentence(text, 6), 5..9);
        assert_eq!(current_sentence(text, 11), 10..14);
        assert_eq!(current_sentence(text, text.len()), 15..text.len());
    }

    #[test]
    fn dots_in_paths_versions_and_abbreviations_do_not_end_the_sentence() {
        let text = "Vedi sql.rs e apri es. il file. Poi chiudi subito";
        let first = current_sentence(text, 8);
        assert_eq!(&text[first.clone()], "Vedi sql.rs e apri es. il file.");
        assert!(first.end < text.len());
        let second = current_sentence(text, text.len());
        assert_eq!(text[second.clone()].trim(), "Poi chiudi subito");
        assert!(second.start >= first.end);

        // Abbreviazioni, iniziali, versioni ed ellissi non chiudono la frase.
        for text in [
            "Vedi sig. Rossi domani.",
            "Versione 1.2 pronta.",
            "Aspetta... forse oggi.",
            "Come dice G. Bianchi, va bene.",
            "Fai ecc. e poi dimmi.",
        ] {
            assert_eq!(current_sentence(text, 3), 0..text.len(), "{text}");
        }
    }
}
