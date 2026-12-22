//! Finestra del prompt: logica pura di analisi del testo.
//!
//! La segmentazione divide il testo in blocchi contigui con origine (scritto o incollato) e tipo
//! (prosa, codice, log, stack trace, JSON, griglia, diff). L'editor della finestra registra gli
//! intervalli incollati, così l'origine è certa; i blocchi incollati vengono classificati riga per
//! riga. `estimate` calcola il costo di un prompt nella moneta dell'agente di destinazione
//! (percentuale del limite di 5 ore, dollari, richieste premium, token del provider), con la
//! rilettura del contesto dalla cache e il rapporto percentuale/token stimato dallo storico.
//! Tutto qui è indipendente da piattaforma e interfaccia.

pub mod estimate;
pub mod segment;

pub use estimate::{
    estimate, estimate_quota, premium_cost, provider_tokens_cost, quota_cost, usd_cost, Agent, ApiRates, Cost, Currency,
    PromptLoad, QuotaHistory, QuotaRatio, QuotaSample, Tariff,
};
pub use segment::{segment, Block, BlockKind, Origin};
