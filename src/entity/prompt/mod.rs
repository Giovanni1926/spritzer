//! Dominio della finestra del prompt: analisi del testo e correzioni delle note.
//!
//! Qui solo logica pura, niente file system, niente UI. `fix` contiene le correzioni meccaniche
//! delle regole del lint con intervallo nel testo, l'applicazione sostitutiva e la cronologia
//! per annullare (Ctrl+Z).

pub mod fix;
