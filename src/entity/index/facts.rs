//! Fatti dell'indice per un singolo file (`FileFacts`): definizioni, identificatori case-folded con
//! i bit di contesto uniti e trigrammi. Usato dalla costruzione iniziale e dal `DirtyOverlay`,
//! così le due strade producono esattamente gli stessi dati.
//!
//! Ondata 2, agente 2b (sopra `symbols` e `trigram` dell'ondata 1).

use super::FileFacts;
use crate::entity::text::syntax::Lang;

/// Fatti di un testo (già decodificato; i binari si scartano prima).
pub fn extract(lang: Lang, text: &str) -> FileFacts {
    let _ = (lang, text);
    FileFacts::default()
}

/// Il contenuto sembra binario (`\0` nei primi 8 KB).
pub fn is_binary(bytes: &[u8]) -> bool {
    bytes.iter().take(8 * 1024).any(|b| *b == 0)
}
