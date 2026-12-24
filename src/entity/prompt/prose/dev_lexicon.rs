//! Lessico del mestiere: git e consegna, ambienti, versioni, tecnologie alternative.

use super::cards::Fact;
use super::Clause;

/// Fatti di una proposizione sugli assi del lavoro di sviluppo. Li chiama [`super::cards::card`],
/// dopo le soglie numeriche ([`super::cards::bounds`]); il confronto è lo stesso per tutti gli assi
/// ([`super::cards::disagree`]). Gli intervalli sono in [`super::Sentence::text`].
pub fn facts(_clause: &Clause) -> Vec<Fact> {
    Vec::new()
}
