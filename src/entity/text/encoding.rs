//! Codifiche dei file di testo: riconoscimento all'apertura, lettura e scrittura.
//! Le codifiche a byte singolo vengono da `encoding_rs`; UTF-8 e UTF-16 sono gestiti qui
//! (UTF-16 si scrive sempre con BOM, perché senza non si riconosce).

use encoding_rs as rs;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Encoding {
    Utf8,
    Utf8Bom,
    Utf16Le,
    Utf16Be,
    Single(&'static rs::Encoding),
}

/// Il file non si può leggere come testo.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DecodeError {
    /// Contiene byte 0 nei primi 8000 byte senza essere UTF-16 con BOM.
    Binary,
}

/// Un carattere che la codifica scelta non può rappresentare (il primo del testo).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Unmappable {
    pub ch: char,
    /// Numero di riga, da 1.
    pub line: usize,
}

/// (nome in configurazione, etichetta, codifica) delle codifiche a byte singolo. ISO-8859-1 non
/// c'è: per lo standard WHATWG di `encoding_rs` coincide con Windows-1252 (ISO-8859-9 con la
/// 1254, ISO-8859-11 con la 874); da `from_name` restano accettati come sinonimi.
static SINGLE: [(&str, &str, &rs::Encoding); 25] = [
    ("windows-1250", "Windows-1250", rs::WINDOWS_1250),
    ("windows-1251", "Windows-1251", rs::WINDOWS_1251),
    ("windows-1252", "Windows-1252", rs::WINDOWS_1252),
    ("windows-1253", "Windows-1253", rs::WINDOWS_1253),
    ("windows-1254", "Windows-1254", rs::WINDOWS_1254),
    ("windows-1255", "Windows-1255", rs::WINDOWS_1255),
    ("windows-1256", "Windows-1256", rs::WINDOWS_1256),
    ("windows-1257", "Windows-1257", rs::WINDOWS_1257),
    ("windows-1258", "Windows-1258", rs::WINDOWS_1258),
    ("iso-8859-2", "ISO-8859-2", rs::ISO_8859_2),
    ("iso-8859-3", "ISO-8859-3", rs::ISO_8859_3),
    ("iso-8859-4", "ISO-8859-4", rs::ISO_8859_4),
    ("iso-8859-5", "ISO-8859-5", rs::ISO_8859_5),
    ("iso-8859-6", "ISO-8859-6", rs::ISO_8859_6),
    ("iso-8859-7", "ISO-8859-7", rs::ISO_8859_7),
    ("iso-8859-8", "ISO-8859-8", rs::ISO_8859_8),
    ("iso-8859-10", "ISO-8859-10", rs::ISO_8859_10),
    ("iso-8859-13", "ISO-8859-13", rs::ISO_8859_13),
    ("iso-8859-14", "ISO-8859-14", rs::ISO_8859_14),
    ("iso-8859-15", "ISO-8859-15", rs::ISO_8859_15),
    ("iso-8859-16", "ISO-8859-16", rs::ISO_8859_16),
    ("koi8-r", "KOI8-R", rs::KOI8_R),
    ("koi8-u", "KOI8-U", rs::KOI8_U),
    ("windows-874", "Windows-874", rs::WINDOWS_874),
    ("macintosh", "Macintosh", rs::MACINTOSH),
];

static ALL: [Encoding; 29] = {
    let mut a = [Encoding::Utf8; 29];
    a[1] = Encoding::Utf8Bom;
    a[2] = Encoding::Utf16Le;
    a[3] = Encoding::Utf16Be;
    let mut i = 0;
    while i < SINGLE.len() {
        a[4 + i] = Encoding::Single(SINGLE[i].2);
        i += 1;
    }
    a
};

impl Encoding {
    /// Tutte le codifiche proposte dai menu.
    pub fn all() -> &'static [Encoding] {
        &ALL
    }

    /// Codifica di ripiego per i file che non sono UTF-8.
    pub fn fallback_default() -> Encoding {
        Encoding::Single(rs::WINDOWS_1252)
    }

    fn entry(self) -> Option<&'static (&'static str, &'static str, &'static rs::Encoding)> {
        match self {
            Encoding::Single(e) => SINGLE.iter().find(|s| std::ptr::eq(s.2, e)),
            _ => None,
        }
    }

    /// Nome per la barra di stato e i menu.
    pub fn label(self) -> &'static str {
        match self {
            Encoding::Utf8 => "UTF-8",
            Encoding::Utf8Bom => "UTF-8 BOM",
            Encoding::Utf16Le => "UTF-16 LE",
            Encoding::Utf16Be => "UTF-16 BE",
            Encoding::Single(e) => self.entry().map_or_else(|| e.name(), |s| s.1),
        }
    }

    /// Nome stabile per la configurazione (minuscolo).
    pub fn name(self) -> &'static str {
        match self {
            Encoding::Utf8 => "utf-8",
            Encoding::Utf8Bom => "utf-8-bom",
            Encoding::Utf16Le => "utf-16le",
            Encoding::Utf16Be => "utf-16be",
            Encoding::Single(e) => self.entry().map_or_else(|| e.name(), |s| s.0),
        }
    }

    /// Inverso di [`Encoding::name`]; accetta anche le etichette comuni (`latin1`, `cp1252`…).
    pub fn from_name(s: &str) -> Option<Encoding> {
        let n = s.trim().to_ascii_lowercase();
        if let Some(e) = ALL.iter().find(|e| e.name() == n) {
            return Some(*e);
        }
        match n.as_str() {
            "utf8" => Some(Encoding::Utf8),
            "utf8-bom" | "utf-8 bom" => Some(Encoding::Utf8Bom),
            "utf-16" | "utf16" | "utf-16 le" => Some(Encoding::Utf16Le),
            "utf-16 be" => Some(Encoding::Utf16Be),
            _ => rs::Encoding::for_label(n.as_bytes())
                .filter(|e| SINGLE.iter().any(|s| std::ptr::eq(s.2, *e)))
                .map(Encoding::Single),
        }
    }
}

impl Default for Encoding {
    fn default() -> Self {
        Encoding::fallback_default()
    }
}

/// Decodifica senza BOM. UTF-8 non valido diventa lossy (U+FFFD); le altre non falliscono mai.
fn decode_plain(bytes: &[u8], enc: Encoding) -> String {
    match enc {
        Encoding::Utf8 | Encoding::Utf8Bom => String::from_utf8_lossy(bytes).into_owned(),
        Encoding::Utf16Le => rs::UTF_16LE.decode_without_bom_handling(bytes).0.into_owned(),
        Encoding::Utf16Be => rs::UTF_16BE.decode_without_bom_handling(bytes).0.into_owned(),
        Encoding::Single(e) => e.decode_without_bom_handling(bytes).0.into_owned(),
    }
}

/// Codifica che il rilevamento sceglierebbe per `bytes`, senza decodificarli: il BOM (UTF-8,
/// UTF-16 LE/BE) decide; senza, UTF-8 se è valido, altrimenti `default`. Un file con byte 0 nei
/// primi 8000 byte è binario, salvo UTF-16 con BOM.
pub fn detect_encoding(bytes: &[u8], default: Encoding) -> Result<Encoding, DecodeError> {
    if bytes.starts_with(b"\xFF\xFE") {
        return Ok(Encoding::Utf16Le);
    }
    if bytes.starts_with(b"\xFE\xFF") {
        return Ok(Encoding::Utf16Be);
    }
    if bytes[..bytes.len().min(8000)].contains(&0) {
        return Err(DecodeError::Binary);
    }
    if bytes.starts_with(b"\xEF\xBB\xBF") {
        return Ok(Encoding::Utf8Bom);
    }
    if std::str::from_utf8(bytes).is_ok() {
        return Ok(Encoding::Utf8);
    }
    Ok(default)
}

/// Riconosce la codifica di un file e lo decodifica: il BOM (UTF-8, UTF-16 LE/BE) decide;
/// senza, UTF-8 se è valido, altrimenti `default`. Un file con byte 0 nei primi 8000 byte è
/// binario, salvo UTF-16 con BOM. Con `default` UTF-8 (o un BOM UTF-8 seguito da byte non
/// validi) la decodifica è lossy: i byte non validi diventano U+FFFD.
pub fn detect_decode(bytes: &[u8], default: Encoding) -> Result<(String, Encoding), DecodeError> {
    let enc = detect_encoding(bytes, default)?;
    let body = match enc {
        Encoding::Utf8 => bytes,
        Encoding::Utf8Bom => bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes),
        Encoding::Utf16Le => bytes.strip_prefix(b"\xFF\xFE").unwrap_or(bytes),
        Encoding::Utf16Be => bytes.strip_prefix(b"\xFE\xFF").unwrap_or(bytes),
        Encoding::Single(_) => bytes,
    };
    let text = match enc {
        Encoding::Utf8 => String::from_utf8_lossy(body).into_owned(),
        _ => decode_plain(body, enc),
    };
    Ok((text, enc))
}

/// Come [`detect_decode`], ma con una codifica ricordata per il file (`forced`) che vince sul
/// rilevamento (best effort: non fallisce mai, salvo i binari; UTF-16 ammette i byte 0).
pub fn decode_with(bytes: &[u8], default: Encoding, forced: Option<Encoding>) -> Result<(String, Encoding), DecodeError> {
    let Some(enc) = forced else { return detect_decode(bytes, default) };
    let utf16 = matches!(enc, Encoding::Utf16Le | Encoding::Utf16Be);
    if !utf16 && bytes[..bytes.len().min(8000)].contains(&0) {
        return Err(DecodeError::Binary);
    }
    Ok((decode_as(bytes, enc), enc))
}

/// Decodifica con una codifica scelta dall'utente («Riapri con codifica»): toglie il BOM
/// corrispondente. UTF-8 non valido diventa lossy; le altre codifiche non falliscono mai.
pub fn decode_as(bytes: &[u8], enc: Encoding) -> String {
    let body = match enc {
        Encoding::Utf8 | Encoding::Utf8Bom => bytes.strip_prefix(b"\xEF\xBB\xBF"),
        Encoding::Utf16Le => bytes.strip_prefix(b"\xFF\xFE"),
        Encoding::Utf16Be => bytes.strip_prefix(b"\xFE\xFF"),
        Encoding::Single(_) => None,
    };
    decode_plain(body.unwrap_or(bytes), enc)
}

/// Testo → byte nella codifica `enc` (con BOM per UTF-8 BOM e UTF-16). Se un carattere non
/// esiste nella codifica non scrive nulla e indica il primo.
pub fn encode(text: &str, enc: Encoding) -> Result<Vec<u8>, Unmappable> {
    match enc {
        Encoding::Utf8 => Ok(text.as_bytes().to_vec()),
        Encoding::Utf8Bom => Ok([b"\xEF\xBB\xBF", text.as_bytes()].concat()),
        Encoding::Utf16Le => Ok(utf16(text, b"\xFF\xFE", u16::to_le_bytes)),
        Encoding::Utf16Be => Ok(utf16(text, b"\xFE\xFF", u16::to_be_bytes)),
        Encoding::Single(e) => {
            let (out, _, bad) = e.encode(text);
            if !bad {
                return Ok(out.into_owned());
            }
            let mut buf = [0u8; 4];
            let mut line = 1;
            for ch in text.chars() {
                if ch == '\n' {
                    line += 1;
                } else if e.encode(ch.encode_utf8(&mut buf)).2 {
                    return Err(Unmappable { ch, line });
                }
            }
            Ok(out.into_owned())
        }
    }
}

fn utf16(text: &str, bom: &[u8], to_bytes: fn(u16) -> [u8; 2]) -> Vec<u8> {
    let mut out = bom.to_vec();
    out.reserve(text.len() * 2);
    for u in text.encode_utf16() {
        out.extend_from_slice(&to_bytes(u));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn w1252() -> Encoding {
        Encoding::fallback_default()
    }

    #[test]
    fn bom_decides() {
        assert_eq!(detect_decode(b"\xEF\xBB\xBFciao", w1252()).unwrap(), ("ciao".into(), Encoding::Utf8Bom));
        assert_eq!(detect_decode(b"\xFF\xFEa\0b\0", w1252()).unwrap(), ("ab".into(), Encoding::Utf16Le));
        assert_eq!(detect_decode(b"\xFE\xFF\0a\0b", w1252()).unwrap(), ("ab".into(), Encoding::Utf16Be));
    }

    #[test]
    fn valid_utf8_and_fallback() {
        assert_eq!(detect_decode("è€".as_bytes(), w1252()).unwrap(), ("è€".into(), Encoding::Utf8));
        assert_eq!(detect_decode(b"caf\xe8", w1252()).unwrap(), ("cafè".into(), w1252()));
        let (s, e) = detect_decode(b"caf\xe8", Encoding::Single(rs::ISO_8859_2)).unwrap();
        assert_eq!((s.as_str(), e.label()), ("cafč", "ISO-8859-2"));
        assert_eq!(detect_decode(b"caf\xe8", Encoding::Utf8).unwrap(), ("caf\u{FFFD}".into(), Encoding::Utf8));
        assert_eq!(detect_decode(b"\xEF\xBB\xBFcaf\xe8", w1252()).unwrap().1, Encoding::Utf8Bom);
        assert_eq!(detect_decode(b"", w1252()).unwrap(), (String::new(), Encoding::Utf8));
    }

    #[test]
    fn binary_rejected_except_utf16_bom() {
        assert_eq!(detect_decode(b"ab\0cd", w1252()), Err(DecodeError::Binary));
        assert_eq!(detect_decode(b"\xEF\xBB\xBFa\0", w1252()), Err(DecodeError::Binary));
        assert!(detect_decode(b"\xFF\xFEa\0", w1252()).is_ok());
    }

    #[test]
    fn utf16_roundtrip() {
        let t = "ciao è 😀\nfine";
        for e in [Encoding::Utf16Le, Encoding::Utf16Be] {
            let b = encode(t, e).unwrap();
            assert_eq!(&b[..2], if e == Encoding::Utf16Le { b"\xFF\xFE" } else { b"\xFE\xFF" });
            assert_eq!(detect_decode(&b, w1252()).unwrap(), (t.into(), e));
            assert_eq!(decode_as(&b, e), t);
        }
    }

    #[test]
    fn single_byte_roundtrip() {
        assert_eq!(encode("cafè €", w1252()).unwrap(), b"caf\xe8 \x80");
        assert_eq!(decode_as(b"caf\xe8 \x80", w1252()), "cafè €");
        assert_eq!(encode("x", Encoding::Utf8Bom).unwrap(), b"\xEF\xBB\xBFx");
        assert_eq!(decode_as(b"\xEF\xBB\xBFx", Encoding::Utf8Bom), "x");
        assert_eq!(decode_as(&[0xff, 0x00, 0x80], w1252()).chars().count(), 3);
        assert_eq!(decode_as(b"\xff", Encoding::Utf8), "\u{FFFD}");
    }

    #[test]
    fn unmappable_reports_char_and_line() {
        assert_eq!(encode("a\nb\nżółw", w1252()), Err(Unmappable { ch: 'ż', line: 3 }));
        assert_eq!(encode("€\nł", w1252()), Err(Unmappable { ch: 'ł', line: 2 }));
        assert_eq!(encode("ok 😀", w1252()), Err(Unmappable { ch: '😀', line: 1 }));
        assert!(encode("ł", Encoding::Single(rs::ISO_8859_2)).is_ok());
    }

    #[test]
    fn forced_encoding_wins() {
        assert_eq!(decode_with(b"caf\xe8", Encoding::Utf8, None).unwrap().1, Encoding::Utf8);
        assert_eq!(decode_with("caf\u{e9}".as_bytes(), Encoding::Utf8, Some(w1252())).unwrap(), ("caf\u{c3}\u{a9}".into(), w1252()));
        assert_eq!(decode_with(b"ab\0", w1252(), Some(w1252())), Err(DecodeError::Binary));
        assert_eq!(decode_with(b"a\0", w1252(), Some(Encoding::Utf16Le)).unwrap().0, "a");
    }

    #[test]
    fn detect_encoding_agrees_with_detection() {
        let cases: [&[u8]; 8] = [
            b"",
            b"ciao \xc3\xa8",
            b"caf\xe8",
            b"\xEF\xBB\xBFciao",
            b"\xFF\xFEa\0b\0",
            b"\xFE\xFF\0a\0b",
            b"\xEF\xBB\xBFcaf\xe8",
            b"\xFF\xFEa\0",
        ];
        for b in cases {
            let detected = detect_decode(b, w1252()).unwrap().1;
            assert_eq!(detect_encoding(b, w1252()), Ok(detected), "{b:?}");
        }
        assert_eq!(detect_encoding(b"ab\0cd", w1252()), Err(DecodeError::Binary));
        assert_eq!(detect_encoding(b"\xEF\xBB\xBFa\0", w1252()), Err(DecodeError::Binary));
    }

    #[test]
    fn names_and_labels() {
        for e in Encoding::all() {
            assert_eq!(Encoding::from_name(e.name()), Some(*e), "{}", e.name());
            assert!(!e.label().is_empty());
        }
        assert_eq!(w1252().label(), "Windows-1252");
        assert_eq!(Encoding::from_name("ISO-8859-15").unwrap().label(), "ISO-8859-15");
        assert_eq!(Encoding::from_name("latin1"), Some(w1252()));
        assert_eq!(Encoding::from_name("boh"), None);
        assert_eq!(Encoding::default(), w1252());
    }
}
