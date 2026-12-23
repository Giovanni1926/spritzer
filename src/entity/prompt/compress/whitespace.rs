//! Compattazione senza perdita di dati di log, JSON e griglie (#214): toglie solo spazi che non
//! portano informazione, prima delle riduzioni che invece omettono qualcosa.
//!
//! Il JSON va su una riga togliendo gli spazi fuori dalle stringhe, senza riserializzarlo: numeri,
//! chiavi ripetute e ordine restano identici. Nei log si tolgono gli spazi a fine riga e le righe
//! vuote ripetute; rientri, spazi interni e a capo restano.

use super::{lines, split_ending, Change, Compressed, Kind};

/// Compatta un JSON valido; se non è JSON valido lo lascia com'era. L'eventuale a capo finale
/// resta.
pub fn json(text: &str) -> Compressed {
    if serde_json::from_str::<serde::de::IgnoredAny>(text).is_err() {
        return Compressed::unchanged(text);
    }
    let mut out = String::with_capacity(text.len());
    let (mut in_string, mut escaped) = (false, false);
    for c in text.chars() {
        if in_string {
            out.push(c);
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == '"' {
                in_string = false;
            }
        } else if !matches!(c, ' ' | '\t' | '\n' | '\r') {
            out.push(c);
            in_string = c == '"';
        }
    }
    if text.ends_with("\r\n") {
        out.push_str("\r\n");
    } else if text.ends_with('\n') {
        out.push('\n');
    }
    finish(text, out)
}

/// Compatta un log: via spazi e tabulazioni a fine riga, e una sola riga vuota di fila.
pub fn log(text: &str) -> Compressed {
    trim_lines(text, |content| content.trim_end_matches([' ', '\t']))
}

/// Compatta una griglia: come il log, ma le tabulazioni separano le colonne, quindi le righe che
/// ne hanno restano intere.
pub fn grid(text: &str) -> Compressed {
    trim_lines(text, |content| if content.contains('\t') { content } else { content.trim_end_matches(' ') })
}

fn trim_lines(text: &str, trim: impl Fn(&str) -> &str) -> Compressed {
    let mut out = String::with_capacity(text.len());
    let mut blank = false;
    for line in lines(text) {
        let (content, ending) = split_ending(line);
        let content = trim(content);
        if content.is_empty() && blank {
            continue;
        }
        blank = content.is_empty();
        out.push_str(content);
        out.push_str(ending);
    }
    finish(text, out)
}

fn finish(before: &str, out: String) -> Compressed {
    if out == before {
        return Compressed::unchanged(before);
    }
    Compressed {
        text: out.clone(),
        changes: vec![Change { kind: Kind::Whitespace, before: before.to_string(), after: out, nth: 0 }],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_goes_on_one_line_keeping_strings_numbers_keys_and_order() {
        let input = "{\n  \"b\": 1.50,\n  \"b\": 12345678901234567890123,\n  \"a\": \"due  spazi\\n \\\" \\\\\",\n\t\"c\": [ 1e+3 , null ]\n}\n";
        let c = json(input);
        assert_eq!(
            c.text,
            "{\"b\":1.50,\"b\":12345678901234567890123,\"a\":\"due  spazi\\n \\\" \\\\\",\"c\":[1e+3,null]}\n"
        );
        assert_eq!(c.undo_all().as_deref(), Some(input));
    }

    #[test]
    fn invalid_or_already_compact_json_is_unchanged() {
        for input in ["{ non valido", "{\"a\": 1} {\"a\": 2}", "[1, 2", "{\"a\":1}", ""] {
            assert_eq!(json(input), Compressed::unchanged(input), "{input}");
        }
    }

    #[test]
    fn log_loses_trailing_spaces_and_repeated_blank_lines_only() {
        let input = "a  b   \r\n    rientro\t\r\n\r\n   \r\n\r\nfine  ";
        let c = log(input);
        assert_eq!(c.text, "a  b\r\n    rientro\r\n\r\nfine");
        assert_eq!(c.undo_all().as_deref(), Some(input));
        assert_eq!(log("a\n\nb\n"), Compressed::unchanged("a\n\nb\n"));
    }

    #[test]
    fn grid_keeps_tab_separated_cells() {
        let input = "id\tnome\t\n1\t \t\n";
        assert_eq!(grid(input), Compressed::unchanged(input));
        assert_eq!(grid("| a |   \n\n\n| 1 |\n").text, "| a |\n\n| 1 |\n");
    }
}
