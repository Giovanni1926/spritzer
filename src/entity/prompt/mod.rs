//! Dominio della finestra del prompt: analisi dei file di istruzioni e dei testi del prompt.
//!
//! Qui solo il dominio puro (niente file system, niente thread): le funzioni ricevono il testo e
//! i fatti del workspace attraverso un'interfaccia fornita dal chiamante.

pub mod instructions;
