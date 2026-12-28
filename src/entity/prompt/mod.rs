//! Testi per gli agenti: pipeline e riduzioni, riferimenti, segreti, ortografia, prosa, costo e
//! limiti dei messaggi della conversazione, e immagini incollate.
//!
//! Qui solo il dominio puro (niente file system, niente thread): le funzioni ricevono il testo e
//! i fatti del workspace attraverso un'interfaccia fornita dal chiamante.

pub mod attachments;
pub mod budget;
pub mod choice;
pub mod clean;
pub mod compress;
pub mod emit;
pub mod estimate;
pub mod file;
pub mod instructions;
pub mod line_range;
pub mod material;
pub mod pipeline;
pub mod prose;
pub mod resolve;
pub mod secret;
pub mod segment;
pub mod known;
pub mod spell;
pub mod spell_lang;
pub mod spell_rank;
pub mod window_quota;
pub mod words_en;
pub mod words_it;
pub mod words_tech;
