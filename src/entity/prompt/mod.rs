//! Finestra del prompt: logica pura di analisi del testo e dei riferimenti.
//!
//! Qui vive la parte indipendente da piattaforma e interfaccia: segmentazione del testo,
//! fatti della sessione, risoluzione dei riferimenti. Per i percorsi che non esistono più,
//! [`history`] ricava dalla cronologia git il nome nuovo o il commit di cancellazione.

pub mod history;

pub use history::{fate_of, note, Fate, HistoryEntry};
