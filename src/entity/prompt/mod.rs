//! Dominio della finestra del prompt: logica pura sul testo del prompt e sull'ultima
//! risposta dell'agente.
//!
//! `reply` modella l'anteprima dell'ultima risposta testuale dell'agente di destinazione:
//! estrazione dal transcript JSONL, stato in corso/pronta, copia e «Usa come nuovo Prima».
//! Niente file, niente thread, niente persistenza: i dati vivono solo in memoria.

pub mod reply;

pub use reply::{
    preview, ReplyAction, ReplyAgent, ReplyExtractor, ReplyFacts, ReplyPreview, ReplyState,
};
