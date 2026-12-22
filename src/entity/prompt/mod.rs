//! Finestra del prompt: analisi del testo prima dell'invio (I-02, I-30, ...).
//!
//! Qui il dominio puro: le regole non dipendono dalla UI nǸ dai sistemi esterni. Le verifiche
//! che leggono indice, git o catalogo SQL raccolgono i fatti nel boundary e li passano a questi
//! tipi.

pub mod claims;
