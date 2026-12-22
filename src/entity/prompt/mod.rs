//! Dominio della finestra del prompt: raggio d'azione e divisione del lavoro.
//!
//! Qui solo funzioni pure (niente file system, niente thread): l'analisi dei testi del prompt e
//! delle sue richieste sta qui, i fatti del workspace arrivano dal chiamante (indice, storico,
//! git). `impact` raggruppa gli usi di un simbolo per file e test, stima la dimensione del
//! compito dallo storico e propone di dividere richieste indipendenti su file disgiunti.

pub mod impact;
