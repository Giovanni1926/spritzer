//! Messaggi scritti mentre l'agente lavora: partono uno per volta a turno finito. Dopo
//! un'interruzione o un errore quelli in coda restano fermi e li fa partire solo l'utente.

use super::UserMessage;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Queued {
    pub message: UserMessage,
    /// Non parte da solo: aspetta l'utente.
    pub held: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Queue(Vec<Queued>);

impl Queue {
    pub fn items(&self) -> &[Queued] {
        &self.0
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn get(&self, id: &str) -> Option<&UserMessage> {
        self.0.iter().find(|q| q.message.id == id).map(|q| &q.message)
    }

    /// Aggiunge in fondo, o sostituisce il testo di quello con lo stesso id senza spostarlo.
    pub(super) fn put(&mut self, message: UserMessage) {
        match self.0.iter_mut().find(|q| q.message.id == message.id) {
            Some(q) => q.message = message,
            None => self.0.push(Queued { message, held: false }),
        }
    }

    pub(super) fn remove(&mut self, id: &str) {
        self.0.retain(|q| q.message.id != id);
    }

    pub(super) fn hold_all(&mut self) {
        self.0.iter_mut().for_each(|q| q.held = true);
    }

    /// Prossimo messaggio che può partire da solo. Se è quello che l'utente sta riscrivendo
    /// (`editing`) aspettano tutti: l'ordine non cambia.
    pub(super) fn next(&self, editing: Option<&str>) -> Option<&UserMessage> {
        self.0.iter().find(|q| !q.held).map(|q| &q.message).filter(|m| Some(m.id.as_str()) != editing)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn msg(id: &str, text: &str) -> UserMessage {
        UserMessage { id: id.into(), ..UserMessage::text(text) }
    }

    #[test]
    fn editing_keeps_the_place_and_held_messages_wait() {
        let mut q = Queue::default();
        q.put(msg("1", "a"));
        q.put(msg("2", "b"));
        q.put(msg("1", "a2"));
        assert_eq!(q.next(None).map(|m| m.text.as_str()), Some("a2"));
        q.hold_all();
        assert_eq!(q.next(None), None);
        q.put(msg("3", "c"));
        q.put(msg("2", "b2"));
        assert_eq!(q.next(None).map(|m| m.id.as_str()), Some("3"), "modificare un messaggio fermo non lo fa partire");
        assert_eq!(q.next(Some("3")), None, "quello in modifica aspetta");
        assert_eq!(q.next(Some("2")).map(|m| m.id.as_str()), Some("3"));
        q.remove("3");
        assert_eq!(q.items().len(), 2);
        assert_eq!(q.get("2").map(|m| m.text.as_str()), Some("b2"));
    }
}
