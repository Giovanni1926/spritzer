//! Ciò che l'utente ha scritto e non è ancora partito: testo del campo e messaggi in coda. Resta
//! alla riapertura di Spritzer (file in `src/boundary/system/chat_drafts.rs`).

use super::{ChatEvent, Conversation, Recorded, UserMessage};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Draft {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub text: String,
    /// Provvisorio: quando gli eventi della conversazione si salveranno (#254) la coda verrà da lì.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub queue: Vec<UserMessage>,
}

/// Bozze di tutte le conversazioni aperte, per id del pane.
pub type Drafts = BTreeMap<u32, Draft>;

impl Draft {
    /// Bozza di una conversazione. `edit` è il messaggio in coda che si sta riscrivendo, con il
    /// testo di adesso: si salva quello.
    pub fn of(text: String, conv: &Conversation, edit: Option<(&str, String)>) -> Self {
        let mut queue: Vec<UserMessage> = conv.queue().iter().map(|q| q.message.clone()).collect();
        if let Some((id, now)) = edit.filter(|(_, now)| !now.trim().is_empty())
            && let Some(m) = queue.iter_mut().find(|m| m.id == id)
        {
            m.text = now;
        }
        Self { text, queue }
    }

    pub fn is_empty(&self) -> bool {
        self.text.trim().is_empty() && self.queue.is_empty()
    }

    /// Conversazione vuota con i messaggi rimasti in coda, fermi: li fa partire l'utente.
    pub fn conversation(&self) -> Conversation {
        let queued = |m: &UserMessage| Recorded { at: 0, event: ChatEvent::Queued { message: m.clone() } };
        Conversation::restore(self.queue.iter().map(queued)).0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::chat::Activity;

    #[test]
    fn la_coda_torna_ferma_con_il_testo_in_modifica() {
        let mut c = Conversation::default();
        for t in ["uno", "due", "tre"] {
            c.send(UserMessage::text(t), 1);
        }
        let id = c.queue()[0].message.id.clone();
        let d = Draft::of("bozza".into(), &c, Some((&id, "due bis".into())));
        assert!(!d.is_empty());
        let d: Draft = serde_json::from_str(&serde_json::to_string(&d).unwrap()).unwrap();
        assert_eq!(d.text, "bozza");
        let mut back = d.conversation();
        assert_eq!(back.queue().iter().map(|q| (q.message.text.as_str(), q.held)).collect::<Vec<_>>(), [("due bis", true), ("tre", true)]);
        assert_eq!(back.activity(), Activity::New);
        // I messaggi nuovi non riusano gli id di quelli in coda.
        back.send(UserMessage::text("nuovo"), 2);
        back.send(UserMessage::text("altro"), 3);
        assert_eq!(back.queue().len(), 3);
    }

    #[test]
    fn svuotare_il_testo_in_modifica_non_perde_il_messaggio() {
        let mut c = Conversation::default();
        c.send(UserMessage::text("uno"), 1);
        c.send(UserMessage::text("due"), 1);
        let id = c.queue()[0].message.id.clone();
        assert_eq!(Draft::of(String::new(), &c, Some((&id, " ".into()))).queue[0].text, "due");
        assert!(Draft { text: " \n".into(), queue: Vec::new() }.is_empty());
    }
}
