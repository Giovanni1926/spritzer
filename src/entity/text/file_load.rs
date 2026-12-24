//! Preparazione del testo di un file per l'editor: decodifica secondo la codifica rilevata o
//! scelta, fine riga, rientro, impronta dei byte e buffer. Nessun I/O: i byte li legge il thread
//! di caricamento in boundary, così la decodifica e la costruzione del buffer non toccano il
//! thread UI.

use super::buffer::{Buffer, TAB, vcol};
use super::encoding::{self, DecodeError, Encoding};

/// Testo decodificato e codifica usata (prima di costruire il buffer).
pub struct Decoded {
    pub text: String,
    pub encoding: Encoding,
}

/// Testo pronto per l'editor.
pub struct LoadedText {
    pub buf: Buffer,
    pub crlf: bool,
    pub encoding: Encoding,
    pub unit: String,
    /// Impronta dell'ultima lettura o scrittura ([`crate::boundary::ui::explorer::editor::Editor::changed_on_disk`]).
    pub disk: u64,
    /// Lunghezza (in colonne) della riga più lunga, per lo scorrimento orizzontale.
    pub max_cols: usize,
}

/// Decodifica i byte con la codifica rilevata (`default` se non c'è BOM e non è UTF-8 valido) o
/// `forced` (la codifica ricordata per il file, che vince sul rilevamento).
pub fn decode(bytes: &[u8], default: Encoding, forced: Option<Encoding>) -> Result<Decoded, DecodeError> {
    let (text, encoding) = encoding::decode_with(bytes, default, forced)?;
    Ok(Decoded { text, encoding })
}

/// Decodifica con una codifica scelta («Riapri con codifica»).
pub fn decode_as(bytes: &[u8], encoding: Encoding) -> Decoded {
    Decoded { text: encoding::decode_as(bytes, encoding), encoding }
}

impl LoadedText {
    /// Prepara buffer, fine riga, rientro e impronta da un testo già decodificato.
    pub fn from_decoded(decoded: Decoded, bytes: &[u8]) -> Self {
        let crlf = decoded.text.contains("\r\n");
        let unit = indent_unit(&decoded.text);
        let buf = Buffer::from_owned(decoded.text);
        let max_cols = buf.lines.iter().map(|l| if l.is_ascii() && !l.contains('\t') { l.len() } else { vcol(l, l.len()) }).max().unwrap_or(0);
        Self { buf, crlf, encoding: decoded.encoding, unit, disk: bytes_hash(bytes), max_cols }
    }

    /// Come [`LoadedText::from_decoded`], ma decodificando prima i byte.
    pub fn load(bytes: &[u8], default: Encoding, forced: Option<Encoding>) -> Result<Self, DecodeError> {
        Ok(Self::from_decoded(decode(bytes, default, forced)?, bytes))
    }

    /// Come [`LoadedText::load`], con la codifica scelta («Riapri con codifica»).
    pub fn load_as(bytes: &[u8], encoding: Encoding) -> Self {
        Self::from_decoded(decode_as(bytes, encoding), bytes)
    }
}

/// Impronta del contenuto di un file (stessi byte → stessa impronta).
pub fn bytes_hash(bytes: &[u8]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    bytes.hash(&mut h);
    h.finish()
}

/// Rientro usato dal file: tab se la maggioranza delle righe rientrate usa i tab.
pub fn indent_unit(text: &str) -> String {
    let (mut tabs, mut spaces) = (0, 0);
    for l in text.lines().take(500) {
        if l.starts_with('\t') {
            tabs += 1;
        } else if l.starts_with("  ") {
            spaces += 1;
        }
    }
    if tabs > spaces { "\t".into() } else { " ".repeat(TAB) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_and_prepares_buffer() {
        let text = "riga uno\r\nriga due";
        let bytes = text.as_bytes();
        let loaded = LoadedText::load(bytes, Encoding::fallback_default(), None).unwrap();
        assert!(loaded.crlf);
        assert_eq!(loaded.encoding, Encoding::Utf8);
        assert_eq!(loaded.buf.lines, vec!["riga uno", "riga due"]);
        assert_eq!(loaded.unit, "    ");
        assert_eq!(loaded.max_cols, "riga uno".len());
        assert_eq!(loaded.disk, bytes_hash(bytes));
    }

    #[test]
    fn detects_encoding_forced_and_reopen() {
        let default = Encoding::fallback_default();
        let latin = b"caf\xe8";
        let loaded = LoadedText::load(latin, default, None).unwrap();
        assert_eq!((loaded.encoding, loaded.buf.text()), (default, "caf\u{e8}".into()));
        assert_eq!(LoadedText::load(latin, default, Some(Encoding::Utf8)).unwrap().encoding, Encoding::Utf8);
        assert!(LoadedText::load(b"ab\0cd", default, None).is_err());
        let reopened = LoadedText::load_as(latin, Encoding::Utf8);
        assert_eq!((reopened.encoding, reopened.buf.text()), (Encoding::Utf8, "caf\u{FFFD}".into()));
        let utf16 = encoding::encode("ciao", Encoding::Utf16Le).unwrap();
        let reopened = LoadedText::load_as(&utf16, Encoding::Utf16Le);
        assert_eq!(reopened.buf.text(), "ciao");
    }

    #[test]
    fn indent_follows_majority_of_first_lines() {
        assert_eq!(indent_unit("\tuno\n\tdue\n  tre"), "\t");
        assert_eq!(indent_unit("  uno\n    due\n\tx"), "    ");
        assert_eq!(indent_unit(""), "    ");
    }

    #[test]
    fn computes_longest_visual_line() {
        let loaded = LoadedText::load(b"a\tb\n12345\n\xc3\xa8", Encoding::fallback_default(), None).unwrap();
        assert_eq!(loaded.max_cols, 5);
        let wide = LoadedText::load("ciao".as_bytes(), Encoding::fallback_default(), None).unwrap();
        assert_eq!(wide.max_cols, 4);
    }

    #[test]
    fn accepts_files_beyond_the_old_five_mb_limit() {
        let mut bytes = b"prima line\n".to_vec();
        let payload = "x".repeat(5 * 1024 * 1024 + 100);
        bytes.extend_from_slice(payload.as_bytes());
        bytes.push(b'\n');
        bytes.extend_from_slice(b"ultima line\n");
        let loaded = LoadedText::load(&bytes, Encoding::fallback_default(), None).unwrap();
        assert_eq!(loaded.buf.lines.len(), 4);
        assert_eq!(loaded.buf.lines[1].len(), payload.len());
        assert_eq!(loaded.buf.lines[2], "ultima line");
        assert_eq!(loaded.buf.lines[3], "");
        assert_eq!(loaded.max_cols, payload.len());
    }
}
