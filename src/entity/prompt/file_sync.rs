//! Allineamento fra il «Prima» della finestra del prompt e il file `.prompt.md` a cui è collegata
//! (#176). Regole pure, senza disco: i testi sono in forma canonica (righe separate da LF).
//!
//! `base` è l'ultimo testo su cui finestra e sorgente erano d'accordo; la sorgente è il buffer
//! dell'editor se ha modifiche non salvate, altrimenti il file sul disco.

/// Cosa fare quando si confrontano finestra e sorgente.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// La sorgente non è cambiata: la finestra resta com'è.
    Nothing,
    /// Cambiate entrambe allo stesso modo: la base diventa la sorgente.
    Agree,
    /// Cambiata solo la sorgente: la finestra la riprende.
    TakeSource,
    /// Cambiate entrambe in modo diverso: non si tocca niente finché l'utente non sceglie.
    Conflict,
}

pub fn reconcile(base: &str, window: &str, source: &str) -> Action {
    if source == base {
        Action::Nothing
    } else if window == source {
        Action::Agree
    } else if window == base {
        Action::TakeSource
    } else {
        Action::Conflict
    }
}

/// La finestra ha testo che il file non ha. `disk` è `None` se il file non c'è.
pub fn is_dirty(window: &str, disk: Option<&str>) -> bool {
    match disk {
        Some(d) => window != d,
        None => !window.is_empty(),
    }
}

/// Salvare dalla finestra coprirebbe qualcosa che la finestra non ha visto: la sorgente è cambiata,
/// o il file sul disco non è più quello visto l'ultima volta (`seen`). Un file sparito si ricrea.
pub fn save_conflicts(base: &str, window: &str, source: &str, seen: Option<&str>, now: Option<&str>) -> bool {
    let source_changed = source != base && source != window;
    let disk_changed = now.is_some_and(|n| Some(n) != seen && n != window);
    source_changed || disk_changed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn la_sorgente_ferma_non_tocca_la_finestra() {
        assert_eq!(reconcile("a", "a", "a"), Action::Nothing);
        assert_eq!(reconcile("a", "modificata", "a"), Action::Nothing);
    }

    #[test]
    fn la_finestra_riprende_la_sorgente_solo_senza_modifiche_sue() {
        assert_eq!(reconcile("a", "a", "b"), Action::TakeSource);
        assert_eq!(reconcile("a", "b", "b"), Action::Agree);
        assert_eq!(reconcile("a", "c", "b"), Action::Conflict);
        assert_eq!(reconcile("a", "c", ""), Action::Conflict);
    }

    #[test]
    fn modifiche_non_salvate() {
        assert!(!is_dirty("a", Some("a")));
        assert!(is_dirty("b", Some("a")));
        assert!(is_dirty("a", None));
        assert!(!is_dirty("", None));
    }

    #[test]
    fn salvare_chiede_se_sorgente_o_disco_sono_cambiati() {
        assert!(!save_conflicts("a", "b", "a", Some("a"), Some("a")));
        assert!(save_conflicts("a", "b", "c", Some("a"), Some("a")));
        assert!(save_conflicts("a", "b", "a", Some("a"), Some("z")));
        // Disco già uguale a ciò che si scrive: niente da chiedere.
        assert!(!save_conflicts("a", "b", "b", Some("a"), Some("b")));
        // File sparito: si ricrea.
        assert!(!save_conflicts("a", "b", "a", Some("a"), None));
    }
}
