//! Finestra del prompt: logica pura di analisi del testo.
//!
//! `risk` valuta la gravità delle operazioni rischiose senza vincoli secondo i permessi veri del
//! workspace (connessioni SQL e branch corrente). Tutto qui è indipendente da piattaforma, disco e
//! interfaccia.

pub mod risk;

pub use risk::{assess, classify_branch, sql_access, BranchClass, RiskContext, RiskNote, Rule, Severity, SqlAccess};
