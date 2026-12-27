//! Testo di un agente da mostrare a chi deve decidere: com'è, con i caratteri che non si vedono o che
//! cambiano l'ordine di lettura scritti per esteso (`⟨U+202E⟩`).

/// Caratteri senza segno, o che spostano quelli vicini: quelli di formato di Unicode, i riempitivi
/// vuoti di alcune scritture, i selettori di variante.
pub fn is_invisible(c: char) -> bool {
    matches!(c,
        '\u{ad}' | '\u{34f}' | '\u{600}'..='\u{605}' | '\u{61c}' | '\u{6dd}' | '\u{70f}' | '\u{115f}' | '\u{1160}'
        | '\u{17b4}' | '\u{17b5}' | '\u{180b}'..='\u{180f}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}'
        | '\u{2060}'..='\u{206f}' | '\u{2800}' | '\u{3164}' | '\u{fe00}'..='\u{fe0f}' | '\u{feff}' | '\u{ffa0}'
        | '\u{fff0}'..='\u{fffb}' | '\u{1bca0}'..='\u{1bca3}' | '\u{1d173}'..='\u{1d17a}' | '\u{e0000}'..='\u{e0fff}')
}

/// Lettere che si leggono da destra a sinistra: vicino ad altre il testo si vede in un ordine diverso
/// da quello in cui è scritto.
pub fn is_right_to_left(c: char) -> bool {
    matches!(c, '\u{590}'..='\u{8ff}' | '\u{fb1d}'..='\u{fdff}' | '\u{fe70}'..='\u{fefe}' | '\u{10800}'..='\u{10fff}' | '\u{1e800}'..='\u{1efff}')
}

fn is_pictograph(c: char) -> bool {
    matches!(c, '\u{a9}' | '\u{ae}' | '\u{203c}'..='\u{3299}' | '\u{1f000}'..='\u{1faff}') && !is_invisible(c) && !c.is_whitespace()
}

/// Restano com'erano solo gli a capo, le tabulazioni e gli spazi normali, più ciò che serve a
/// comporre un'emoji: un selettore subito dopo il simbolo e la giunzione fra due simboli.
pub fn visible(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    // Ultimo carattere, e se finora è un'emoji a cui se ne può unire un'altra.
    let mut before = '\0';
    let mut joinable = false;
    while let Some(c) = chars.next() {
        let next = chars.peek().copied().unwrap_or('\0');
        if c == '\r' && next == '\n' {
            continue;
        }
        let selector = c == '\u{fe0f}' && (is_pictograph(before) || (next == '\u{20e3}' && matches!(before, '0'..='9' | '#' | '*')));
        let joiner = c == '\u{200d}' && joinable && is_pictograph(next);
        let hidden = is_invisible(c) || (c.is_control() && !matches!(c, '\n' | '\t')) || (c.is_whitespace() && !matches!(c, '\n' | '\t' | ' '));
        if hidden && !selector && !joiner {
            out.push_str(&format!("⟨U+{:04X}⟩", c as u32));
        } else {
            out.push(c);
        }
        // Dopo un selettore la giunzione vale ancora, un secondo selettore no.
        joinable = is_pictograph(c) || (selector && joinable);
        before = c;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_text_stays_as_it_is() {
        for t in ["", "npm test -- --reporter=dot", "perché «così»?\n\tfine", "界 ελ"] {
            assert_eq!(visible(t), t);
        }
        assert_eq!(visible("a\r\nb"), "a\nb");
    }

    #[test]
    fn hidden_characters_are_spelled_out() {
        for (t, shown) in [
            ("a\u{202e}b", "a⟨U+202E⟩b"),
            ("a\u{2066}b\u{2069}", "a⟨U+2066⟩b⟨U+2069⟩"),
            ("a\u{200b}b", "a⟨U+200B⟩b"),
            ("\u{1b}[2K", "⟨U+001B⟩[2K"),
            ("rm x\rnpm test", "rm x⟨U+000D⟩npm test"),
            ("a\u{8}\0", "a⟨U+0008⟩⟨U+0000⟩"),
            ("a\u{a0}b", "a⟨U+00A0⟩b"),
            ("a\u{2028}b\u{85}", "a⟨U+2028⟩b⟨U+0085⟩"),
            ("\u{3164}\u{2800}\u{ffa0}", "⟨U+3164⟩⟨U+2800⟩⟨U+FFA0⟩"),
            ("\u{e0041}", "⟨U+E0041⟩"),
        ] {
            assert_eq!(visible(t), shown, "{t:?}");
        }
    }

    #[test]
    fn emoji_stay_whole_but_hide_nothing() {
        for t in ["⚠\u{fe0f} attenzione", "1\u{fe0f}\u{20e3}", "👩\u{200d}💻", "🏳\u{fe0f}\u{200d}🌈"] {
            assert_eq!(visible(t), t);
        }
        assert_eq!(visible("⚠\u{fe0f}\u{fe0f}"), "⚠\u{fe0f}⟨U+FE0F⟩", "un selettore solo");
        assert_eq!(visible("a\u{fe0f}"), "a⟨U+FE0F⟩");
        assert_eq!(visible("👩\u{200d}x"), "👩⟨U+200D⟩x");
        assert_eq!(visible("a\u{200d}💻"), "a⟨U+200D⟩💻");
    }

    #[test]
    fn right_to_left_letters() {
        assert!("אب".chars().all(is_right_to_left) && is_right_to_left('ع'));
        assert!(!"aè界".chars().any(is_right_to_left));
    }
}
