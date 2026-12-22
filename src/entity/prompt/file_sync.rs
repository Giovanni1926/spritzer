//! Allineamento fra il «Prima» della finestra del prompt e il file `.prompt.md` a cui è collegata
//! (#176). Regole pure, senza disco: i testi sono in forma canonica (righe separate da LF).
//!
//! `base` è l'ultimo testo su cui finestra e sorgente erano d'accordo; la sorgente è il buffer
//! dell'editor se ha modifiche non salvate, altrimenti il file sul disco.

use super::secret::KnownSecrets;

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

/// Cosa si può scrivere su disco come copia di recupero del testo della finestra: il testo com'è,
/// oppure niente se contiene un segreto noto. Oscurarlo non va: ripresa e salvata, la copia
/// scriverebbe nel file l'etichetta `‹nome›` al posto del valore.
pub fn recovery_copy<'a>(text: &'a str, known: &KnownSecrets) -> Option<&'a str> {
    (!known.obscure(text).changed()).then_some(text)
}

/// La copia di recupero `copy` ha modifiche da riprendere: non è il file, neanche oscurato.
pub fn worth_recovering(copy: &str, disk: &str, known: &KnownSecrets) -> bool {
    copy != disk && copy != known.obscure(disk).text
}

/// La bozza su disco `stored` è quella di `text`: uguale, o uguale al testo oscurato.
pub fn same_draft(stored: &str, text: &str, known: &KnownSecrets) -> bool {
    stored == text || stored == known.obscure(text).text
}

#[cfg(test)]
mod tests {
    use super::*;

    fn known() -> KnownSecrets {
        let mut k = KnownSecrets::new();
        k.push("DB_PASSWORD", "estate2024");
        k
    }

    #[test]
    fn un_testo_con_un_segreto_non_ha_copia_di_recupero() {
        assert_eq!(recovery_copy("password estate2024", &known()), None);
        assert_eq!(recovery_copy("niente da nascondere", &known()), Some("niente da nascondere"));
        // Un'etichetta scritta dall'utente resta com'è.
        assert_eq!(recovery_copy("usa ‹DB_PASSWORD›", &known()), Some("usa ‹DB_PASSWORD›"));
    }

    #[test]
    fn la_copia_uguale_al_disco_oscurato_si_ignora() {
        let disk = "password estate2024";
        assert!(!worth_recovering(disk, disk, &known()));
        assert!(!worth_recovering("password ‹DB_PASSWORD›", disk, &known()));
        assert!(worth_recovering("password ‹DB_PASSWORD› e altro", disk, &known()));
        assert!(worth_recovering("altro", disk, &known()));
    }

    #[test]
    fn la_bozza_oscurata_e_quella_del_testo() {
        assert!(same_draft("a estate2024", "a estate2024", &known()));
        assert!(same_draft("a ‹DB_PASSWORD›", "a estate2024", &known()));
        assert!(!same_draft("altra bozza", "a estate2024", &known()));
    }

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
