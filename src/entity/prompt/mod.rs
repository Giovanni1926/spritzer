//! Analisi del prompt: moduli puri, senza UI né sistema.
//!
//! La segmentazione divide il testo in blocchi contigui con origine (scritto o incollato) e tipo
//! (prosa, codice, log, stack trace, JSON, griglia, diff). `session` tiene il modello comune dei
//! fatti della sessione di destinazione (letture, modifiche, compattazioni, contesto, ora).
//! `history` ricava dalla cronologia git il nome nuovo o il commit di cancellazione di un
//! percorso che non esiste più. Le regole dei vincoli del progetto stanno in [`constraints`];
//! `secret` oscura i segreti noti per valore esatto prima dell'analisi.

pub mod constraints;
pub mod history;
pub mod secret;
pub mod segment;
pub mod session;

pub use history::{fate_of, note, Fate, HistoryEntry};
pub use segment::{segment, Block, BlockKind, Origin};
