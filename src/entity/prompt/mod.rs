//! Dominio della finestra del prompt: analisi dei file di istruzioni, dei testi del prompt e
//! allegati (riferimenti dal workspace e screenshot di una regione dello schermo).
//!
//! Qui solo il dominio puro (niente file system, niente thread): le funzioni ricevono il testo e
//! i fatti del workspace attraverso un'interfaccia fornita dal chiamante. La cattura interattiva
//! e la scrittura su disco degli screenshot stanno in `boundary::platform::capture`.

pub mod aim;
pub mod attachments;
pub mod budget;
pub mod claims;
pub mod clean;
pub mod compare;
pub mod compress;
pub mod constraints;
pub mod contrast_threads;
pub mod describe;
pub mod destination;
pub mod draft;
pub mod emit;
pub mod estimate;
pub mod file;
pub mod file_sync;
pub mod fix;
pub mod glossary;
pub mod history;
pub mod impact;
pub mod instruction_conflicts;
pub mod instructions;
pub mod line_range;
pub mod lint;
pub mod local_names;
pub mod material;
pub mod microplan;
pub mod multi;
pub mod notes_checklist;
pub mod pipeline;
pub mod preview;
pub mod prose;
pub mod queue;
pub mod reply;
pub mod resolve;
pub mod review;
pub mod risk;
pub mod secret;
pub mod segment;
pub mod known;
pub mod send;
pub mod session;
pub mod snippets;
pub mod spell;
pub mod spell_lang;
pub mod spell_rank;
pub mod stats;
pub mod task;
pub mod templates;
pub mod variables;
pub mod verify;
mod why;
pub mod window_quota;
pub mod words_en;
pub mod words_it;
pub mod words_tech;

pub use attachments::{
    Crop, Screenshot, ScreenshotError, capture_path, captures_dir, check_raster, crop, drag_crop,
    encode_png, ensure_can_add, screenshot_reference, screenshot_thumbnail, thumbnail, thumbnail_size,
};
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