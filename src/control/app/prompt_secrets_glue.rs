//! Finestra del prompt: segreti noti a Spritzer da oscurare per valore (#154). Si leggono a ogni
//! analisi e non si tengono da parte; l'oscuramento sta in `entity::prompt::secret`.

use super::App;
use crate::boundary::platform::secrets;
use crate::boundary::system::sql::secret_key;
use crate::boundary::ui::explorer::PromptNote;
use crate::entity::prompt::secret::KnownSecrets;

impl App {
    /// Variabili `$env` segrete degli agenti e password salvate delle connessioni SQL. La lettura
    /// dalla Gestione credenziali costa meno di un millisecondo per connessione: resta sul thread
    /// dell'interfaccia.
    pub(super) fn prompt_known_secrets(&self) -> KnownSecrets {
        KnownSecrets::collect(&self.config.agent_env, &self.config.sql.connections, &|name| secrets::get(&secret_key(name)))
    }
}

/// Le note citano pezzi del testo: titolo, motivo e pulsante non devono riportare un valore.
pub(super) fn mask_notes(notes: &mut [PromptNote], known: &KnownSecrets) {
    for n in notes {
        n.title = known.obscure(&n.title).text;
        n.message = known.obscure(&n.message).text;
        n.action = n.action.take().map(|a| known.obscure(&a).text);
        for c in &mut n.choices {
            *c = known.obscure(c).text;
        }
        // Solo l'etichetta: il punto del file serve ad aprirlo.
        for f in n.files.iter_mut().flatten() {
            f.label = known.obscure(&f.label).text;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::boundary::ui::explorer::{FileLink, NoteSeverity};
    use crate::entity::prompt::preview::CodeSpot;

    #[test]
    fn notes_do_not_repeat_secret_values() {
        let mut known = KnownSecrets::new();
        known.push("DB_PASSWORD", "estate2024");
        let mut notes = vec![PromptNote {
            range: 0..1,
            title: "Forse «estate2024»".into(),
            message: "«estate2024» non esiste".into(),
            severity: NoteSeverity::Info,
            family: crate::entity::prompt::review::Family::FileRiferimento,
            action: Some("estate2024".into()),
            secondary_action: None,
            choices: vec!["estate2024.rs:1".into()],
            files: Vec::new(),
        }];
        mask_notes(&mut notes, &known);
        assert_eq!(notes[0].title, "Forse «‹DB_PASSWORD›»");
        assert!(!format!("{notes:?}").contains("estate2024"));
    }

    #[test]
    fn link_labels_are_masked_but_the_position_is_kept() {
        let mut known = KnownSecrets::new();
        known.push("DB_PASSWORD", "estate2024");
        let spot = CodeSpot { path: "estate2024.rs".into(), line: None, col: 0, name: String::new() };
        let mut notes = vec![PromptNote {
            range: 0..1,
            title: String::new(),
            message: String::new(),
            severity: NoteSeverity::Info,
            family: crate::entity::prompt::review::Family::Menzione,
            action: None,
            secondary_action: None,
            choices: Vec::new(),
            files: vec![Some(FileLink { label: "estate2024.rs".into(), spot: spot.clone() })],
        }];
        mask_notes(&mut notes, &known);
        let link = notes[0].files[0].as_ref().unwrap();
        assert_eq!(link.label, "‹DB_PASSWORD›.rs");
        assert_eq!(link.spot, spot);
    }
}
