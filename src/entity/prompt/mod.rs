//! Finestra del prompt: logica pura di analisi del testo.
//!
//! Per ora contiene le statistiche aggregate dei prompt scritti a mano (`stats`), che non
//! dipendono dall'interfaccia né dallo storico.

pub mod stats;

pub use stats::{
    aggregate, AgentStats, Cooccurrence, LintCount, ModelRatio, Period, PromptEntry, PromptStats,
    RepeatedStep, StatsFilter,
};
