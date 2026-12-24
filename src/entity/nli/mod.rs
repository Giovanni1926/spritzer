//! Calcolo del modello NLI (MiniLMv2 prunato per italiano e inglese): legge due frasi e dice se si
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

/// Confronto di due frasi nei due versi.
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
    /// Cartella indicata con `prompt_nli_dir`.
    Local(String),
    /// Download o lettura non riusciti, con il motivo.
    Failed(String),
}
