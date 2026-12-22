//! Rimozione delle sequenze di escape ANSI: colori, movimento cursore, titolo, iperlink OSC.

use super::{lines, split_ending, Kind, Recorder};

/// Toglie le sequenze di escape ANSI riga per riga; ogni riga cambiata è una voce reversibile.
pub fn compress(text: &str) -> super::Compressed {
    let mut rec = Recorder::new();
    let mut out = String::with_capacity(text.len());
    for line in lines(text) {
        let (content, ending) = split_ending(line);
        let stripped = strip_escapes(content);
        if stripped == content {
            out.push_str(line);
            continue;
        }
        let after = format!("{stripped}{ending}");
        if after.is_empty() {
            out.push_str(line);
            continue;
        }
        rec.push(Kind::Ansi, line.to_string(), after.clone(), &out);
        out.push_str(&after);
    }
    rec.finish(out)
}

/// Solo il testo senza sequenze di escape.
pub fn strip(text: &str) -> String {
    compress(text).text
}

fn strip_escapes(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == 0x1b {
            i += 1;
            if i >= bytes.len() {
                break;
            }
            match bytes[i] {
                b'[' => {
                    // CSI: parametri e intermedi fino al byte finale 0x40..=0x7e.
                    i += 1;
                    while i < bytes.len() && !(0x40..=0x7e).contains(&bytes[i]) {
                        i += 1;
                    }
                    if i < bytes.len() {
                        i += 1;
                    }
                }
                b']' => {
                    // OSC: fino a BEL o ST (ESC \).
                    i += 1;
                    while i < bytes.len() {
                        if bytes[i] == 0x07 {
                            i += 1;
                            break;
                        }
                        if bytes[i] == 0x1b && i + 1 < bytes.len() && bytes[i + 1] == b'\\' {
                            i += 2;
                            break;
                        }
                        i += 1;
                    }
                }
                b'P' | b'X' | b'^' | b'_' => {
                    // DCS, SOS, PM, APC: fino a ST.
                    i += 1;
                    while i < bytes.len() {
                        if bytes[i] == 0x1b && i + 1 < bytes.len() && bytes[i + 1] == b'\\' {
                            i += 2;
                            break;
                        }
                        i += 1;
                    }
                }
                b'(' | b')' | b'*' | b'+' => {
                    // Designazione di set di caratteri: ESC ( B.
                    i += 1;
                    if i < bytes.len() {
                        i += 1;
                    }
                }
                _ => {
                    i += 1;
                }
            }
        } else {
            let ch = s[i..].chars().next().unwrap_or('\0');
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn removes_colors_and_preserves_plain_text() {
        let colored = "\x1b[31mtest foo ... FAILED\x1b[0m\n\x1b[1;32mok\x1b[0m\n";
        let c = compress(colored);
        assert_eq!(c.text, "test foo ... FAILED\nok\n");
        assert_eq!(c.changes.len(), 2);
        assert!(c.changes.iter().all(|ch| ch.kind == Kind::Ansi));
        assert_eq!(c.undo_all().as_deref(), Some(colored));
    }

    #[test]
    fn removes_osc_hyperlinks_and_charset_escapes() {
        let input = "\x1b]8;;https://example.com\x07link\x1b]8;;\x07\t\x1b(Bplain\n";
        let c = compress(input);
        assert_eq!(c.text, "link\tplain\n");
        assert_eq!(c.undo_all().as_deref(), Some(input));
    }

    #[test]
    fn plain_text_is_unchanged() {
        let input = "nessuna sequenza\n";
        let c = compress(input);
        assert_eq!(c, super::super::Compressed::unchanged(input));
        assert!(!c.changed());
    }

    #[test]
    fn colored_log_with_ansi_gives_same_text_as_plain() {
        let plain = "running 1 test\ntest entity::sql::tests::split ... ok\nFAILED\n";
        let colored = "\x1b[32mrunning 1 test\x1b[0m\n\x1b[32mtest entity::sql::tests::split ... ok\x1b[0m\n\x1b[31mFAILED\x1b[0m\n";
        assert_eq!(compress(colored).text, plain);
    }

    #[test]
    fn crlf_line_endings_are_preserved_on_undo() {
        let input = "\x1b[31merror\x1b[0m\r\nnext\r\n";
        let c = compress(input);
        assert_eq!(c.text, "error\r\nnext\r\n");
        assert_eq!(c.undo_all().as_deref(), Some(input));
    }
}
