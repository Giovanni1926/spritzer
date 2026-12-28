//! File delle sessioni degli agenti aperti nei terminali, per il consumo e i subagent: dove stanno i
//! transcript (`transcript.rs`), lettura delle sole righe nuove (`tail.rs`) e sessione di opencode
//! dalla riga di comando (`opencode.rs`).

pub(crate) mod opencode;
pub(crate) mod tail;
pub(crate) mod transcript;
