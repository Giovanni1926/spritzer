//! Fatti della sessione di destinazione letti dai transcript degli agenti.
//!
//! Per ora contiene l'ultima risposta testuale dell'agente (#185): [`ReplyReader`] consuma le
//! righe JSONL già lette del transcript (Claude Code) e [`read_transcript`] legge un transcript
//! esistente per le prove o per un uso diretto. Il hub dei fatti di sessione (#140) alimenterà
//! lo stesso lettore con le righe che già legge in background. Nessuna scrittura su disco.

pub(crate) mod reply;

pub use reply::{read_transcript, reply_agent, ReplyReader};
