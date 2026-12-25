//! Calcolo del modello NLI (XLM-RoBERTa o DeBERTa-v2, per italiano e inglese): legge due frasi e dice se si
//! contraddicono, se una implica l'altra o se non c'entrano.
//!
//! Solo calcolo, senza file né rete: pesi, tokenizer e profilo arrivano come byte da
//! `boundary::system::prose`.

#![allow(dead_code)]

pub mod encoder;
pub mod model;
pub mod profile;
pub mod safetensors;
pub mod unigram;

/// Probabilità di una direzione (premessa → ipotesi); la somma fa 1.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Scores {
    pub entailment: f32,
    pub neutral: f32,
    pub contradiction: f32,
}

impl Scores {
    /// `true` se per decidere serve anche il verso opposto. Con una contraddizione quasi certa o
    /// quasi esclusa, e senza un'implicazione, il secondo verso non sposta la decisione: misurato
    /// su 5.888 coppie, vedi `docs/studi/STUDIO-ANALISI-PROSA.md`.
    pub fn needs_other_way(&self) -> bool {
        (0.10..=0.90).contains(&self.contradiction) || self.entailment >= 0.50
    }
}

/// Confronto di due frasi nei due versi. Il secondo ripete il primo quando non serve calcolarlo
/// ([`Scores::needs_other_way`]).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Judgement {
    pub forward: Scores,
    pub backward: Scores,
}

impl Judgement {
    pub fn min_contradiction(&self) -> f32 {
        self.forward.contradiction.min(self.backward.contradiction)
    }

    pub fn max_contradiction(&self) -> f32 {
        self.forward.contradiction.max(self.backward.contradiction)
    }

    pub fn min_entailment(&self) -> f32 {
        self.forward.entailment.min(self.backward.entailment)
    }

    pub fn max_entailment(&self) -> f32 {
        self.forward.entailment.max(self.backward.entailment)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_other_way_is_read_only_in_doubt() {
        let needs = |contradiction, entailment| Scores { entailment, neutral: 0.0, contradiction }.needs_other_way();
        assert!(needs(0.10, 0.0) && needs(0.5, 0.0) && needs(0.90, 0.0) && needs(0.01, 0.50));
        assert!(!needs(0.09, 0.49) && !needs(0.91, 0.05));
    }
}

/// Qualità di una frase sola: probabilità della seconda testa del modello distillato.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Quality {
    pub specific_aspect: f32,
    pub verifiable_condition: f32,
    pub hedging: f32,
}

/// Dove si trova il modello, per le impostazioni.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum ModelState {
    /// Non scaricato: valgono le sole regole.
    #[default]
    Absent,
    /// Byte scaricati e totali.
    Downloading { done: u64, total: u64 },
    /// Pronto su disco, con i byte occupati.
    Ready { bytes: u64 },
    /// In uso c'è quello di una versione di prima: si può scaricare quello nuovo.
    Outdated,
    /// Cartella indicata con `prompt_nli_dir`.
    Local(String),
    /// Download o lettura non riusciti, con il motivo.
    Failed(String),
}
