//! Matcher a salti per Cerca file (piano §5.A.2), in stile `MinusculeMatcher` di IntelliJ:
//! lettere in ordine anche non contigue (`FiTr` → `file_tree.rs`), `/` nella query vincola il
//! segmento di cartella (`exp/ed` → `explorer/editor.rs`), spazi separano più token. Bonus per
//! corrispondenze nel nome del file, inizi parola (dopo `/`, `_`, `-`, `.`), gobbe CamelCase,
//! caratteri consecutivi e percorsi più corti.
//!
//! Ondata 1, agente 1d.

/// Risultato per un candidato.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Match {
    /// Indice del candidato nella lista passata a [`rank`].
    pub index: u32,
    /// Più alto = migliore.
    pub score: i32,
    /// Byte dei caratteri trovati nel percorso, crescenti (per l'evidenziazione).
    pub positions: Vec<u32>,
}

/// Punteggio di un percorso (relativo, `/`); `None` se non corrisponde.
pub fn score(query: &str, path: &str) -> Option<(i32, Vec<u32>)> {
    let _ = (query, path);
    None
}

/// I migliori `limit` candidati per punteggio decrescente (a parità: percorso più corto, poi
/// ordine alfabetico). Query vuota: i primi `limit` nell'ordine dato.
pub fn rank<'a>(query: &str, paths: impl Iterator<Item = &'a str>, limit: usize) -> Vec<Match> {
    let _ = (query, paths, limit);
    Vec::new()
}
