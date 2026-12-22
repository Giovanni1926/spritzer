//! Fatti dell'indice per un singolo file (`FileFacts`): definizioni, identificatori case-folded con
//! i bit di contesto uniti e trigrammi. Usato dalla costruzione iniziale e dal `DirtyOverlay`,
//! così le due strade producono esattamente gli stessi dati.
//!
//! Ondata 2, agente 2b (sopra `symbols` e `trigram` dell'ondata 1).

use super::{symbols, trigram, Def, FileFacts, CTX_DEF};
use crate::entity::text::syntax::Lang;
use std::collections::HashMap;

/// Riga 0-based del primo attributo `#[cfg(test)]` di un testo Rust, se c'è. Guarda l'inizio
/// della riga (spazi iniziali ammessi), quindi un commento di riga `//` o una stringa sulla
/// stessa riga non vengono scambiati per l'attributo.
pub fn cfg_test_line(text: &str) -> Option<u32> {
    for (i, line) in text.lines().enumerate() {
        if line.trim_start().starts_with("#[cfg(test)]") {
            return Some(i as u32);
        }
    }
    None
}

/// Fatti di un testo (già decodificato; i binari si scartano prima).
pub fn extract(lang: Lang, text: &str) -> FileFacts {
    let cfg_test = if lang == Lang::Rust { cfg_test_line(text) } else { None };
    let mut facts = FileFacts { trigrams: trigram::of_text(text), cfg_test, ..FileFacts::default() };
    if !symbols::has_symbols(lang) {
        return facts;
    }
    let mut ids: HashMap<String, u8> = HashMap::new();
    for t in symbols::extract(lang, text) {
        if let (true, Some(kind)) = (t.ctx & CTX_DEF != 0, t.kind) {
            facts.defs.push(Def { name: t.name.clone(), kind, line: t.line, col: t.col });
        }
        *ids.entry(t.name.to_lowercase()).or_insert(0) |= t.ctx;
    }
    let mut ids: Vec<(String, u8)> = ids.into_iter().collect();
    ids.sort_unstable();
    facts.ids = ids;
    facts
}

/// Il contenuto sembra binario (`\0` nei primi 8 KB).
pub fn is_binary(bytes: &[u8]) -> bool {
    bytes.iter().take(8 * 1024).any(|b| *b == 0)
}

/// Estensioni di file sicuramente binari: immagini, archivi, compilati, documenti, font, audio
/// e video, basi di dati.
const BINARY_EXT: &[&str] = &[
    "png", "jpg", "jpeg", "gif", "bmp", "ico", "webp", "tif", "tiff", "psd", "cur", "icns", //
    "zip", "jar", "war", "ear", "gz", "tgz", "bz2", "xz", "7z", "rar", "zst", "tar", "cab", "msi", //
    "class", "o", "obj", "a", "lib", "dll", "exe", "so", "dylib", "pdb", "exp", "ilk", "pyc", "pyd", //
    "wasm", "rlib", "rmeta", "jasper", "ser", "bcmap", "nupkg", //
    "pdf", "doc", "docx", "xls", "xlsx", "ppt", "pptx", "odt", "ods", "odp", //
    "ttf", "otf", "woff", "woff2", "eot", //
    "mp3", "mp4", "wav", "ogg", "avi", "mov", "mkv", "flac", "webm", "m4a", //
    "db", "sqlite", "sqlite3", "mdb", "accdb", "iso", "dmp",
];

/// Il percorso ha un'estensione di file binario: il contenuto non si legge nemmeno (resta solo
/// in «Cerca file»). Aprire un file costa caro con l'antivirus attivo (la scansione avviene
/// all'apertura, ~100 ms a file la prima volta), quindi quelli inutili non si aprono.
pub fn binary_ext(path: &str) -> bool {
    let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
    match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() && ext.len() <= 7 => BINARY_EXT.iter().any(|b| b.eq_ignore_ascii_case(ext)),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::index::{SymbolKind, CTX_CODE};

    #[test]
    fn rust_facts() {
        let f = extract(Lang::Rust, "fn Foo() { bar(); }\nfn bar() { Foo(); }\n");
        let names: Vec<_> = f.defs.iter().map(|d| (d.name.as_str(), d.kind, d.line)).collect();
        assert_eq!(names, vec![("Foo", SymbolKind::Fn, 0), ("bar", SymbolKind::Fn, 1)]);
        let foo = f.ids.iter().find(|(n, _)| n == "foo").unwrap();
        assert_eq!(foo.1, CTX_DEF | CTX_CODE);
        assert!(f.ids.windows(2).all(|w| w[0].0 < w[1].0));
        assert!(!f.trigrams.is_empty());
        assert!(f.trigrams.windows(2).all(|w| w[0] < w[1]));
    }

    #[test]
    fn plain_has_only_trigrams() {
        let f = extract(Lang::Plain, "hello world");
        assert!(f.defs.is_empty() && f.ids.is_empty());
        assert!(!f.trigrams.is_empty());
    }

    #[test]
    fn binary_detect() {
        assert!(is_binary(b"ab\0cd"));
        assert!(!is_binary(b"abcd"));
    }

    #[test]
    fn binary_by_extension() {
        assert!(binary_ext("img/Logo.PNG"));
        assert!(binary_ext("lib\\x.jar"));
        assert!(binary_ext("report.jasper"));
        assert!(!binary_ext("report.jrxml"));
        assert!(!binary_ext("src/Main.java"));
        assert!(!binary_ext(".png"), "file nascosto senza estensione");
        assert!(!binary_ext("png"));
        assert!(!binary_ext("dir.zip/readme"));
    }

    #[test]
    fn riga_di_cfg_test_per_file() {
        assert_eq!(cfg_test_line("fn a() {}\n#[cfg(test)]\nmod tests {}\n"), Some(1));
        assert_eq!(cfg_test_line("    #[cfg(test)] mod tests {}"), Some(0));
        assert_eq!(cfg_test_line("fn a() {}\n"), None);
        // Commento o riga che non inizia con l'attributo non conta.
        assert_eq!(cfg_test_line("// #[cfg(test)]\nfn a() {}\n"), None);
        assert_eq!(cfg_test_line("let s = \"#[cfg(test)]\";\n"), None);
        let f = extract(Lang::Rust, "fn a() {}\n#[cfg(test)]\nmod tests {}\n");
        assert_eq!(f.cfg_test, Some(1));
        // Negli altri linguaggi l'attributo Rust non si registra.
        assert_eq!(extract(Lang::Python, "x = 1\n#[cfg(test)]\n").cfg_test, None);
        assert_eq!(extract(Lang::Plain, "x\n#[cfg(test)]\n").cfg_test, None);
    }
}