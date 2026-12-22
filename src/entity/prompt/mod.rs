//! Analisi del prompt: moduli puri, senza UI né sistema.
//!
//! Le regole dei vincoli del progetto stanno in [`constraints`]; questo modulo li rende
//! raggiungibili come `entity::prompt::constraints` anche quando entrano gli altri moduli di
//! `entity::prompt` (lint, claims, …).

pub mod constraints;
