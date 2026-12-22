//! Dominio della finestra del prompt.
//!
//! Qui solo il dominio puro (niente file system, niente thread): la finestra, il controllo e i
//! lettori dei fatti restano fuori. `multi` tiene la scelta delle destinazioni, il ricalcolo del
//! «Dopo» per ciascuna destinazione con il proprio contesto e l'invio sequenziale con esito per
//! destinazione.

pub mod multi;
