//! Frasi della prosa del prompt, con gli intervalli in byte nel testo di partenza.

use std::ops::Range;

use super::Sentence;
use crate::entity::i18n::Lang;

/// Segnaposto da scartare al merge: la versione vera è nel ramo delle proposizioni.
pub fn sentences(_text: &str, _skip: &[Range<usize>], _default_lang: Lang) -> Vec<Sentence> {
    Vec::new()
}
