//! Oscuramento delle stringhe ad alta entropia (token, chiavi, hash, segreti incollati).
//!
//! Una stringa candidata abbastanza lunga e con entropia alta diventa `<segreto>`, lasciando
//! intatto il resto della riga (per esempio `Authorization: Bearer <segreto>`). Ogni riga
//! cambiata è una voce reversibile.

use super::{lines, split_ending, Kind, Recorder};

/// Testo che sostituisce un valore ad alta entropia.
pub const REDACTED: &str = "<segreto>";

/// Lunghezza minima di una stringa candidata.
pub const MIN_LEN: usize = 20;

/// Riduce il testo oscurando le stringhe ad alta entropia, riga per riga.
pub fn compress(text: &str) -> super::Compressed {
    let mut rec = Recorder::new();
    let mut out = String::with_capacity(text.len());
    for line in lines(text) {
        let (content, ending) = split_ending(line);
        match redact_line(content) {
            Some(redacted) => {
                let after = format!("{redacted}{ending}");
                rec.push(Kind::Secret, line.to_string(), after.clone(), &out);
                out.push_str(&after);
            }
            None => out.push_str(line),
        }
    }
    rec.finish(out)
}

fn redact_line(content: &str) -> Option<String> {
    let bytes = content.as_bytes();
    let mut out = String::with_capacity(content.len());
    let mut changed = false;
    let mut i = 0;
    while i < bytes.len() {
        if is_token_byte(bytes[i]) {
            let start = i;
            while i < bytes.len() && is_token_byte(bytes[i]) {
                i += 1;
            }
            let token = &content[start..i];
            // Il nome di un segreto noto fra ‹ › resta leggibile.
            let label = content[..start].ends_with('‹') && content[i..].starts_with('›');
            if !label && is_high_entropy(token) {
                while i < bytes.len() && bytes[i] == b'=' {
                    i += 1;
                }
                out.push_str(REDACTED);
                changed = true;
            } else {
                out.push_str(token);
            }
        } else {
            let ch = content[i..].chars().next().unwrap_or('\0');
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    if changed { Some(out) } else { None }
}

fn is_token_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'_' | b'-')
}

/// Vero se la stringa sembra un segreto o un dato opaco ad alta entropia.
pub fn is_high_entropy(token: &str) -> bool {
    if token.len() < MIN_LEN {
        return false;
    }
    if looks_like_uuid(token) {
        // Un UUID che serve all'agente resta intero.
        return false;
    }
    let mut lower = false;
    let mut upper = false;
    let mut digit = false;
    let mut symbol = false;
    let mut distinct = std::collections::HashSet::new();
    for b in token.bytes() {
        if b.is_ascii_lowercase() {
            lower = true;
        } else if b.is_ascii_uppercase() {
            upper = true;
        } else if b.is_ascii_digit() {
            digit = true;
        } else {
            symbol = true;
        }
        distinct.insert(b);
    }
    if distinct.len() < 8 {
        return false;
    }
    let e = entropy(token);
    let all_hex = token
        .bytes()
        .all(|b| b.is_ascii_hexdigit() || b == b'-');
    if all_hex && !looks_like_uuid(token) {
        return token.len() >= 32 && e >= 3.2 && distinct.len() >= 10;
    }
    // Identificatori lunghi in minuscolo con underscore non sono segreti.
    if lower && !upper && !digit {
        return false;
    }
    let classes = [lower, upper, digit, symbol]
        .iter()
        .filter(|&&b| b)
        .count();
    if classes >= 3 {
        return e >= 4.0;
    }
    // Lettere più cifre o due classi con entropia alta.
    e >= 4.2 && distinct.len() >= 12
}

fn looks_like_uuid(token: &str) -> bool {
    let b = token.as_bytes();
    if b.len() != 36 {
        return false;
    }
    for (i, &c) in b.iter().enumerate() {
        let hyphen = matches!(i, 8 | 13 | 18 | 23);
        if hyphen {
            if c != b'-' {
                return false;
            }
        } else if !c.is_ascii_hexdigit() {
            return false;
        }
    }
    true
}

fn entropy(s: &str) -> f64 {
    let mut counts = [0usize; 256];
    let len = s.len();
    if len == 0 {
        return 0.0;
    }
    for b in s.bytes() {
        counts[b as usize] += 1;
    }
    let len_f = len as f64;
    let mut e = 0.0;
    for &count in &counts {
        if count > 0 {
            let p = count as f64 / len_f;
            e -= p * p.log2();
        }
    }
    e
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bearer_token_is_replaced_and_rest_of_line_stays() {
        let token = "q8X2mN7vR4tY9pL3wK6zB1cF5hJ0dS2gA8eU4iO7";
        assert_eq!(token.len(), 40);
        let input = format!("Authorization: Bearer {token}\nGET /api\n");
        let c = compress(&input);
        assert_eq!(c.text, "Authorization: Bearer <segreto>\nGET /api\n");
        assert_eq!(c.changes.len(), 1);
        assert_eq!(c.changes[0].kind, Kind::Secret);
        assert_eq!(c.undo_all().as_deref(), Some(input.as_str()));
    }

    #[test]
    fn long_identifier_and_paths_are_not_redacted() {
        let input = "test boundary::system::sql::tests::cancel_stops_a_long_query_if_text_driver_installed ... ok\nC:\\work\\spritzer\\src\\entity\\sql.rs\n";
        let c = compress(input);
        assert_eq!(c.undo_all().as_deref(), Some(input));
        assert_eq!(c.text, input);
    }

    #[test]
    fn uuid_stays_whole() {
        let input = "id: 550e8400-e29b-41d4-a716-446655440000\n";
        let c = compress(input);
        assert_eq!(c.text, input);
    }

    #[test]
    fn two_secrets_on_two_lines_undo_in_order() {
        let t1 = "q8X2mN7vR4tY9pL3wK6zB1cF5hJ0dS2gA8eU4iO7";
        let t2 = "Zz9Yy8Xx7Ww6Vv5Uu4Tt3Ss2Rr1Qq0Pp9Oo8Nn7Mm6";
        let input = format!("key1={t1}\nkey2={t2}\n");
        let c = compress(&input);
        assert_eq!(c.text, "key1=<segreto>\nkey2=<segreto>\n");
        assert_eq!(c.undo_all().as_deref(), Some(input.as_str()));
    }

    #[test]
    fn hex_hash_is_redacted_and_short_hex_is_not() {
        let hash = "9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08";
        let input = format!("sha256={hash}\nshort=deadbeef\n");
        let c = compress(&input);
        assert_eq!(c.text, "sha256=<segreto>\nshort=deadbeef\n");
        assert_eq!(c.undo_all().as_deref(), Some(input.as_str()));
    }

    #[test]
    fn line_without_secrets_is_unchanged() {
        let input = "nessun segreto qui, solo testo normale.\n";
        assert_eq!(compress(input), super::super::Compressed::unchanged(input));
    }
}
