//! Dominio della finestra del prompt: analisi dei file di istruzioni e dei testi del prompt.
//!
//! Qui solo il dominio puro (niente file system, niente thread): le funzioni ricevono il testo e
//! i fatti del workspace attraverso un'interfaccia fornita dal chiamante. La segmentazione divide
//! il testo in blocchi contigui con origine (scritto o incollato) e tipo (prosa, codice, log,
//! stack trace, JSON, griglia, diff). `session` tiene il modello comune dei fatti della sessione
//! di destinazione e la regola del suggerimento di una sessione nuova; `history` ricava dalla
//! cronologia git il nome nuovo o il commit di cancellazione di un percorso scomparso e tiene lo
//! storico dei prompt (impronte di winnowing, passaggi ripetuti, rapporti caratteri/token,
//! co-occorrenze, correzioni); `constraints` applica le regole del progetto in
//! `.spritzer/constraints.json`; `secret` oscura i segreti noti per valore esatto; `glossary`
//! tiene l'indice momentaneo dei termini di una sessione di destinazione; `task` riconosce il
//! tipo di compito e le caselle mancanti; `material` controlla il materiale incollato;
//! `line_range` calcola gli intervalli di righe di simboli e sezioni Markdown; `estimate` calcola
//! il costo di un prompt nella moneta dell'agente di destinazione; `verify` propone la verifica
//! mancante dal terminale o dal progetto; `lint` controlla il prompt con regole deterministiche e
//! gravità secondo il punto della sessione; `resolve` estrae e risolve i riferimenti del prompt;
//! `describe` propone i file probabili dalla descrizione a parole; `instruction_conflicts`
//! segnala i conflitti fra il prompt e i file di istruzioni.

pub mod constraints;
pub mod describe;
pub mod estimate;
pub mod glossary;
pub mod history;
pub mod instruction_conflicts;
pub mod instructions;
pub mod line_range;
pub mod lint;
pub mod material;
pub mod resolve;
pub mod risk;
pub mod secret;
pub mod segment;
pub mod session;
pub mod task;
pub mod verify;

pub use estimate::{
    estimate, estimate_quota, premium_cost, provider_tokens_cost, quota_cost, usd_cost, Agent,
    ApiRates, Cost, Currency, PromptLoad, QuotaHistory, QuotaRatio, QuotaSample, Tariff,
};
pub use history::{
    cooccurrences, correction_stats, corrections_usable, fate_of, file_mentions, fingerprints,
    label_previous, model_ratios, note, repeated_passages, report, winnow, Cooccurrence,
    CorrectionLabel, CorrectionStats, Fate, HistoryEntry, HistoryReport, ModelRatio, PromptRecord,
    RepeatedPassage, TokenSample, Winnowed,
};
pub use segment::{segment, Block, BlockKind, Origin};
pub use task::{
    analyze, classify, declared_scope, detect_delivery, in_scope, is_shared_branch, Analysis,
    CheckBox, Delivery, Detector, MissingBox, Note, NoteKind, TaskKind,
};
