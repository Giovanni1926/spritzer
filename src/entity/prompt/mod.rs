//! Finestra del prompt: logica pura di analisi del testo.
//!
//! `history` tiene lo storico dei prompt scritti a mano: impronte di winnowing, passaggi
//! ripetuti, rapporti caratteri/token per modello, co-occorrenze parole/file e correzioni
//! etichettate dal prompt successivo o dall'interruzione. Tutto qui è indipendente da
//! piattaforma, disco e interfaccia.

pub mod history;

pub use history::{
    cooccurrences, correction_stats, corrections_usable, file_mentions, fingerprints, label_previous,
    model_ratios, repeated_passages, report, winnow, Cooccurrence, CorrectionLabel,
    CorrectionStats, HistoryReport, ModelRatio, PromptRecord, RepeatedPassage, TokenSample,
    Winnowed,
};
