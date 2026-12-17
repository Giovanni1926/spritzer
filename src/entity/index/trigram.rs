//! Trigrammi per filtrare i file candidati (piano §3 e §5.B): estrazione dai file (ASCII
//! case-folded, `u24`) e formula booleana dei trigrammi obbligatori di una query semplice o di
//! un'espressione regolare (algoritmo di Russ Cox, «Regular Expression Matching with a Trigram
//! Index»). Regola d'oro: **mai falsi negativi**; nel dubbio la formula è `Query::All`.
//!
//! Ondata 1, agente 1c.

use super::SearchOpts;

/// Formula dei trigrammi richiesti.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Query {
    /// Nessun vincolo: tutti i file sono candidati.
    All,
    /// Trigramma `u24` case-folded.
    Tri(u32),
    And(Vec<Query>),
    Or(Vec<Query>),
}

/// Trigramma `u24` da tre byte (già case-folded).
pub fn tri(a: u8, b: u8, c: u8) -> u32 {
    ((a as u32) << 16) | ((b as u32) << 8) | c as u32
}

/// Trigrammi distinti e ordinati di un testo (byte ASCII ripiegati in minuscolo; i byte non
/// ASCII restano come sono).
pub fn of_text(text: &str) -> Vec<u32> {
    let _ = text;
    Vec::new()
}

/// Formula per una query con le opzioni della ricerca (sottostringa, maiuscole, parola intera,
/// regex). Query di meno di 3 byte o regex senza letterali utili → `Query::All`.
pub fn plan(query: &str, opts: SearchOpts) -> Query {
    let _ = (query, opts);
    Query::All
}

/// Valuta la formula con una funzione che dà i bucket (crescenti) di un trigramma (`None` =
/// trigramma assente nell'indice). `None` come risultato = tutti i bucket.
pub fn eval(q: &Query, lookup: &mut dyn FnMut(u32) -> Option<Vec<u32>>) -> Option<Vec<u32>> {
    let _ = (q, lookup);
    None
}
