//! Dominio della finestra del prompt: variabili dinamiche del prompt.
//!
//! `variables` risolve ed espande `{{file}}`, `{{selection}}`, `{{branch}}`, `{{cwd}}` e
//! `{{date}}` fuori dai blocchi di codice, con le note per variabili sconosciute o senza valore.

pub mod variables;
