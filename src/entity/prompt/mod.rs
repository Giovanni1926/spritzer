//! Finestra del prompt: logica pura di analisi del testo.
//!
//! La segmentazione divide il testo in blocchi contigui con origine (scritto o incollato) e tipo
//! (prosa, codice, log, stack trace, JSON, griglia, diff). L'editor della finestra registra gli
//! intervalli incollati, così l'origine è certa; i blocchi incollati vengono classificati riga per
//! riga. Tutto qui è indipendente da piattaforma e interfaccia.

pub mod segment;

pub use segment::{segment, Block, BlockKind, Origin};
