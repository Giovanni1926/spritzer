//! Proposizioni di una frase: verbo, oggetto, negazione, forza, condizioni e ambito.

use super::{Clause, Sentence};

/// Segnaposto da scartare al merge: la versione vera è nel ramo delle proposizioni.
pub fn clauses(_index: usize, _sentence: &Sentence) -> Vec<Clause> {
    Vec::new()
}
