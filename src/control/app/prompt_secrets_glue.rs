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
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::boundary::ui::explorer::NoteSeverity;

    #[test]
    fn notes_do_not_repeat_secret_values() {
        let mut known = KnownSecrets::new();
        known.push("DB_PASSWORD", "estate2024");
        let mut notes = vec![PromptNote {
            range: 0..1,
            title: "Forse «estate2024»".into(),
            message: "«estate2024» non esiste".into(),
            severity: NoteSeverity::Info,
            action: Some("estate2024".into()),
            choices: vec!["estate2024.rs:1".into()],
        }];
        mask_notes(&mut notes, &known);
        assert_eq!(notes[0].title, "Forse «‹DB_PASSWORD›»");
        assert!(!format!("{notes:?}").contains("estate2024"));
    }
}
