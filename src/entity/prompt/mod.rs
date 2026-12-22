//! Dominio della finestra del prompt: analisi dei file di istruzioni e dei testi del prompt.
//!
//! Qui solo il dominio puro (niente file system, niente thread). `destination` tiene la barra
//! della destinazione: campi mostrati in intestazione, elenco dei pane agente della tab, cambio
//! di destinazione con ricalcolo e scelta ricordata fra una finestra e l'altra.

pub mod destination;
