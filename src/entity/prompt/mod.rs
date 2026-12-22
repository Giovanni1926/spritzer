//! Dominio della finestra del prompt: analisi del testo e regole deterministiche.
//!
//! Qui solo logica pura, niente file system, niente UI. La feature #148 aggiunge il lint del
//! prompt: regole come dati statici con espressioni regolari italiane e inglesi, ogni nota con
//! l'intervallo nel testo e una gravità che dipende dal punto della sessione (primo prompt o
//! successivo, compattazione recente) e dall'agente di destinazione. Le regole spente per il
//! workspace arrivano dalla chiamante (vedi `WorkspaceSettings::prompt_lint_disabled`).

pub mod lint;
