//! Finestra del prompt: logica pura di analisi del testo.
//!
//! Il tipo di compito e le caselle mancanti riconoscono che cosa chiede il prompt (bug, feature,
//! refactor, domanda, revisione, documentazione), segnalano le caselle mancanti, la consegna su
//! un branch condiviso e il perimetro dei refactor (anche per l'hook). Tutto qui e' indipendente
//! da piattaforma e interfaccia.

pub mod task;

pub use task::{
    analyze, classify, declared_scope, detect_delivery, in_scope, is_shared_branch, Analysis,
    CheckBox, Delivery, Detector, MissingBox, Note, NoteKind, TaskKind,
};
