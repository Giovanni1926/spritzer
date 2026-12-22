//! Dominio della finestra del prompt: analisi dei file di istruzioni e dei testi del prompt.
//!
//! Qui solo il dominio puro (niente file system, niente thread): le funzioni ricevono il testo e
//! i fatti del workspace attraverso un'interfaccia fornita dal chiamante. La segmentazione divide
//! il testo in blocchi contigui con origine (scritto o incollato) e tipo (prosa, codice, log,
//! stack trace, JSON, griglia, diff). `session` tiene il modello comune dei fatti della sessione
//! di destinazione; `history` ricava dalla cronologia git il nome nuovo o il commit di
//! cancellazione di un percorso scomparso; `constraints` applica le regole del progetto in
//! `.spritzer/constraints.json`; `secret` oscura i segreti noti per valore esatto; `glossary`
//! tiene l'indice momentaneo dei termini di una sessione di destinazione; `task` riconosce il
//! tipo di compito e le caselle mancanti.

pub mod constraints;
pub mod glossary;
pub mod history;
pub mod instructions;
pub mod secret;
pub mod segment;
pub mod session;
pub mod task;

pub use history::{fate_of, note, Fate, HistoryEntry};
pub use segment::{segment, Block, BlockKind, Origin};
pub use task::{
    analyze, classify, declared_scope, detect_delivery, in_scope, is_shared_branch, Analysis,
    CheckBox, Delivery, Detector, MissingBox, Note, NoteKind, TaskKind,
};
