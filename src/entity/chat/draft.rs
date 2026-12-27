//! Ciò che l'utente ha scritto e non è ancora partito: testo del campo e messaggio in coda che sta
//! riscrivendo. Resta alla riapertura di Spritzer (file in `src/boundary/system/chat_drafts.rs`).
//! La coda sta fra gli eventi della conversazione (`src/boundary/system/chat_store.rs`).

use super::UserMessage;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Draft {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub text: String,
    /// Messaggio in coda che si sta riscrivendo, con il testo di adesso.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub edit: Option<UserMessage>,
}

/// Bozze di tutte le conversazioni aperte, per id del pane.
pub type Drafts = BTreeMap<u32, Draft>;

impl Draft {
    /// `edit` è l'id del messaggio in coda che si sta riscrivendo, con il testo di adesso. Svuotarlo
    /// senza salvare non lo toglie dalla coda.
    pub fn of(text: String, edit: Option<(&str, String)>) -> Self {
        let edit = edit.filter(|(_, now)| !now.trim().is_empty());
        Self { text, edit: edit.map(|(id, now)| UserMessage { id: id.into(), ..UserMessage::text(now) }) }
    }

    pub fn is_empty(&self) -> bool {
        self.text.trim().is_empty() && self.edit.is_none()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn testo_e_messaggio_in_modifica() {
        let d = Draft::of("bozza".into(), Some(("u2", "due bis".into())));
        let back: Draft = serde_json::from_str(&serde_json::to_string(&d).unwrap()).unwrap();
        assert_eq!(back, d);
        assert_eq!(back.edit.map(|m| (m.id, m.text)), Some(("u2".into(), "due bis".into())));
        assert!(Draft::of(" \n".into(), Some(("u2", " ".into()))).is_empty());
        assert!(!Draft::of(String::new(), Some(("u2", "x".into()))).is_empty());
    }
}
