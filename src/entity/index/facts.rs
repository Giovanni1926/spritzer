//! Fatti dell'indice per un singolo file (`FileFacts`): definizioni, identificatori case-folded con
//! i bit di contesto uniti e trigrammi. Usato dalla costruzione iniziale e dal `DirtyOverlay`,
//! così le due strade producono esattamente gli stessi dati.
//!
//! Ondata 2, agente 2b (sopra `symbols` e `trigram` dell'ondata 1).

use super::{symbols, trigram, Def, FileFacts, CTX_DEF};
use crate::entity::text::syntax::Lang;
use std::collections::HashMap;

/// Fatti di un testo (già decodificato; i binari si scartano prima).
pub fn extract(lang: Lang, text: &str) -> FileFacts {
    let mut facts = FileFacts { trigrams: trigram::of_text(text), ..FileFacts::default() };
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
}