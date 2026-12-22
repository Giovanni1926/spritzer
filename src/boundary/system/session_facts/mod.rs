//! Fatti della sessione di destinazione per ogni pane con un agente: file e intervalli di
//! righe letti, file modificati, compattazioni, contesto e ora dell'ultima risposta.
//!
//! I formati stanno in un file per agente; per ora `copilot.rs` (GitHub Copilot CLI), sullo
//! stesso modello comune in `entity::prompt::session` del lettore di Claude Code. Il cablaggio
//! nel thread di lettura incrementale arriva con il modello comune (feature #140).

pub mod copilot;
