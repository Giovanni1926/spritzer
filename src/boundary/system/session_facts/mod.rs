//! Fatti della sessione di destinazione per ogni pane con un agente: file e intervalli di
//! righe letti, file modificati, compattazioni, contesto e ora dell'ultima risposta.
//!
//! I formati stanno in un file per agente: `claude.rs` (Claude Code, nella feature #140),
//! `codex.rs` (rollout di Codex), e gli altri agenti aggiungono i loro lettori sullo stesso
//! modello comune in `entity::prompt::session`. La lettura incrementale e' in `tail.rs`, la
//! ricerca del file per pane in `transcript.rs`. In questo branch, staccato da main, manca il
//! thread di background che collega i lettori ai pane e alla UI (feature #140): si allinea al
//! merge con `mod.rs` di #140, aggiungendo `CodexReader` per `Agent::Codex` e la risoluzione
//! del rollout con `transcript::find_codex_rollout`.

#[allow(dead_code)]
pub(crate) mod codex;
#[allow(dead_code)]
pub(crate) mod tail;
#[allow(dead_code)]
pub(crate) mod transcript;
