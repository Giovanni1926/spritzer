//! Copia interna del prompt con i refusi corretti: la leggono le regole e il modello.

use super::Sentence;
use crate::entity::prompt::spell::{Lexicon, Spell};

/// Segnaposto da scartare al merge: la versione vera è nel ramo delle proposizioni.
pub fn normalize(s: Sentence, _spell: &Spell, _lexicon: &dyn Lexicon, _known_name: &dyn Fn(&str) -> bool) -> Sentence {
    s
}
