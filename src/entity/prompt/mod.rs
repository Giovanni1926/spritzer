//! Finestra del prompt: logica pura di analisi del testo e dei riferimenti.
//!
//! La segmentazione divide il testo in blocchi contigui con origine (scritto o incollato) e tipo
//! (prosa, codice, log, stack trace, JSON, griglia, diff). L'editor della finestra registra gli
//! intervalli incollati, così l'origine è certa; i blocchi incollati vengono classificati riga per
//! riga. `session` tiene il modello comune dei fatti della sessione di destinazione (letture,
//! modifiche, compattazioni, contesto, ora). Per i percorsi che non esistono più, [`history`]
//! ricava dalla cronologia git il nome nuovo o il commit di cancellazione. Tutto qui è indipendente
//! da piattaforma e interfaccia.

pub mod history;
pub mod segment;
pub mod session;

pub use history::{fate_of, note, Fate, HistoryEntry};
pub use segment::{segment, Block, BlockKind, Origin};
