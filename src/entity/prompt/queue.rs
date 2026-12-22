//! Coda di invio dei prompt destinati a un agente che sta lavorando (#180).
//!
//! Un prompt che arriverebbe mentre l'agente lavora non si scrive subito nel terminale: entra
//! nella coda del pane con stato [`State::Queued`] («in coda»). Alla fine del turno parte la
//! voce in testa; il pannello della coda può riordinare, rimuovere e inviare subito una voce
//! ([`Queue::move_up`], [`Queue::move_down`], [`Queue::remove`], [`Queue::send_now`]). Alla
//! chiusura del pane la coda si svuota e [`Queue::clear`] restituisce le voci non inviate per
//! l'avviso; se l'agente esce la coda si ferma ([`Queue::stop`]) e non parte più nulla finché
//! l'utente non la riprende dal pannello ([`Queue::resume`]). Prima di ogni partenza automatica
//! [`auto_step`] rifà i controlli dell'invio a mano. Le code sono una per pane ([`Queues`]) e non
//! hanno limite di tempo, solo di numero di voci ([`MAX_ENTRIES`]): non si salvano su disco e si
//! perdono chiudendo Spritzer.

use crate::entity::layout::PaneId;
use crate::entity::prompt::send::{Refusal, SendCheck};
use std::collections::HashMap;

/// Numero massimo di prompt in attesa in un pane.
pub const MAX_ENTRIES: usize = 20;

/// Stato di una coda (e delle sue voci).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// In coda: le voci partono alla fine del turno dell'agente, una per turno.
    Queued,
    /// L'agente è uscito: la coda è ferma e le voci non partono.
    Stopped,
}

/// Una voce in attesa di invio.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub id: u64,
    pub text: String,
}

/// Perché un prompt non è entrato in coda.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reject {
    /// Testo vuoto (solo spazi o a capo).
    Empty,
    /// La coda del pane ha già [`MAX_ENTRIES`] voci.
    Full,
    /// L'agente è uscito: la coda è ferma e non accetta altro finché non si svuota.
    Stopped,
}

/// Perché «invia ora» non ha potuto togliere la voce dalla coda.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TakeError {
    /// Nessuna voce con quell'id nel pane.
    Missing,
    /// L'agente è uscito: la coda è ferma e la voce resta al suo posto.
    Stopped,
}

/// `true` se il passaggio di stato dell'agente è la fine di un turno: l'agente stava lavorando
/// (o attendeva un dialogo a metà turno) ed è passato a `done` o `idle`. Un passaggio a nessuno
/// stato (agente uscito), a `blocked` o a `error` non fa partire la coda.
pub fn turn_ended(previous: Option<&str>, next: Option<&str>) -> bool {
    matches!(previous, Some("working" | "blocked")) && matches!(next, Some("done" | "idle"))
}

/// Cosa significa per la coda un cambio di stato dell'agente.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Passage {
    /// Il turno è finito: può partire la voce in testa.
    TurnEnd,
    /// L'agente è uscito: la coda si ferma.
    Gone,
    /// Niente per la coda.
    None,
}

/// Legge il cambio di stato `previous` → `next`; `agent` = il pane riconosce ancora un agente.
/// Un dialogo aperto e chiuso a riposo (per esempio `/model`) lascia l'agente senza stato ma al suo
/// posto: per la coda vale come una fine di turno, non come un'uscita.
pub fn passage(previous: Option<&str>, next: Option<&str>, agent: bool) -> Passage {
    if turn_ended(previous, next) || (previous == Some("blocked") && next.is_none() && agent) {
        Passage::TurnEnd
    } else if previous.is_some() && next.is_none() {
        Passage::Gone
    } else {
        Passage::None
    }
}

/// Cosa fare della voce in testa quando è il momento di mandarla da sola.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AutoStep {
    Send,
    /// Dialogo aperto o terminale non pronto: si riprova fra poco, la voce resta in coda.
    Retry,
    /// L'agente ha ripreso a lavorare o è in errore: si aspetta la prossima fine di turno.
    WaitTurn,
    /// Non c'è più l'agente a cui erano destinate le voci.
    Stop,
}

/// Partenza automatica: gli stessi controlli di un invio a mano (`check`), più l'agente, che deve
/// essere quello per cui le voci erano state accodate (`same_agent`).
pub fn auto_step(check: SendCheck, same_agent: bool, state: Option<&str>) -> AutoStep {
    match check {
        SendCheck::Refused(Refusal::NotAgent) => AutoStep::Stop,
        _ if !same_agent => AutoStep::Stop,
        SendCheck::Refused(Refusal::DialogOpen | Refusal::NoBracketedPaste) => AutoStep::Retry,
        SendCheck::ConfirmQueued => AutoStep::WaitTurn,
        SendCheck::Ready if state == Some("error") => AutoStep::WaitTurn,
        SendCheck::Ready => AutoStep::Send,
    }
}

/// `true` se `now` è l'agente per cui le voci erano state accodate (`then`). Un agente che allora
/// non si era ancora fatto riconoscere vale come lo stesso.
pub fn same_agent(then: Option<&str>, now: Option<&str>) -> bool {
    then.is_none() || then == now
}

/// Coda dei prompt di un pane.
#[derive(Clone, Debug)]
pub struct Queue {
    next_id: u64,
    items: Vec<Entry>,
    state: State,
}

impl Default for Queue {
    fn default() -> Self {
        Self { next_id: 1, items: Vec::new(), state: State::Queued }
    }
}

impl Queue {
    pub fn new() -> Self {
        Self::default()
    }

    /// Stato della coda e delle sue voci.
    pub fn state(&self) -> State {
        self.state
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// Voci nell'ordine in cui partiranno.
    pub fn entries(&self) -> &[Entry] {
        &self.items
    }

    pub fn get(&self, id: u64) -> Option<&Entry> {
        self.items.iter().find(|e| e.id == id)
    }

    /// Mette `text` in fondo alla coda. Rifiuta un testo vuoto, la coda piena o ferma.
    pub fn push(&mut self, text: impl AsRef<str>) -> Result<u64, Reject> {
        let text = text.as_ref();
        if text.trim().is_empty() {
            return Err(Reject::Empty);
        }
        if self.state == State::Stopped {
            return Err(Reject::Stopped);
        }
        if self.items.len() >= MAX_ENTRIES {
            return Err(Reject::Full);
        }
        let id = self.next_id;
        self.next_id += 1;
        self.items.push(Entry { id, text: text.to_string() });
        Ok(id)
    }

    /// Toglie la voce `id` dalla coda (pannello: «Rimuovi»).
    pub fn remove(&mut self, id: u64) -> Option<Entry> {
        let i = self.items.iter().position(|e| e.id == id)?;
        let removed = self.items.remove(i);
        self.reset_if_empty();
        Some(removed)
    }

    /// Sposta la voce `id` di una posizione verso l'inizio (pannello: «Su»). Vero se si è mossa.
    pub fn move_up(&mut self, id: u64) -> bool {
        self.shift(id, -1)
    }

    /// Sposta la voce `id` di una posizione verso il fondo (pannello: «Giù»). Vero se si è mossa.
    pub fn move_down(&mut self, id: u64) -> bool {
        self.shift(id, 1)
    }

    fn shift(&mut self, id: u64, delta: isize) -> bool {
        let Some(i) = self.items.iter().position(|e| e.id == id) else { return false };
        let j = i as isize + delta;
        if j < 0 || j as usize >= self.items.len() {
            return false;
        }
        self.items.swap(i, j as usize);
        true
    }

    /// «Invia ora»: toglie `id` dalla coda e restituisce la voce da scrivere subito nel pane.
    /// Se la coda è ferma non toglie nulla e restituisce [`TakeError::Stopped`].
    pub fn send_now(&mut self, id: u64) -> Result<Entry, TakeError> {
        if self.state == State::Stopped {
            return Err(TakeError::Stopped);
        }
        let i = self.items.iter().position(|e| e.id == id).ok_or(TakeError::Missing)?;
        let entry = self.items.remove(i);
        self.reset_if_empty();
        Ok(entry)
    }

    /// Fine del turno dell'agente: parte la voce in testa, che esce dalla coda. `None` se la coda
    /// è vuota o ferma.
    pub fn turn_end(&mut self) -> Option<Entry> {
        if self.state == State::Stopped || self.items.is_empty() {
            return None;
        }
        let entry = self.items.remove(0);
        self.reset_if_empty();
        Some(entry)
    }

    /// L'agente è uscito: la coda si ferma e le voci restano in attesa senza partire.
    /// Restituisce quante voci sono rimaste ferme (per l'avviso). Una coda vuota non ha nulla da
    /// fermare e resta pronta.
    pub fn stop(&mut self) -> usize {
        if self.items.is_empty() {
            self.state = State::Queued;
            return 0;
        }
        self.state = State::Stopped;
        self.items.len()
    }

    /// Un agente è di nuovo in esecuzione nel pane: la coda riparte. Vero se era ferma.
    pub fn resume(&mut self) -> bool {
        let changed = self.state != State::Queued;
        self.state = State::Queued;
        changed
    }

    /// Chiusura del pane: svuota la coda e restituisce le voci non inviate (per l'avviso).
    pub fn clear(&mut self) -> Vec<Entry> {
        self.state = State::Queued;
        std::mem::take(&mut self.items)
    }

    /// Una coda rimasta vuota non ha più nulla da fermare: torna pronta per l'agente dopo.
    fn reset_if_empty(&mut self) {
        if self.items.is_empty() {
            self.state = State::Queued;
        }
    }
}

/// Le code dei prompt di tutti i pane: una coda per pane, indipendenti fra loro.
#[derive(Debug, Default)]
pub struct Queues {
    panes: HashMap<PaneId, Queue>,
}

impl Queues {
    pub fn queue(&self, pane: PaneId) -> Option<&Queue> {
        self.panes.get(&pane)
    }

    pub fn queue_mut(&mut self, pane: PaneId) -> Option<&mut Queue> {
        self.panes.get_mut(&pane)
    }

    /// Pane con una coda (anche vuota), in ordine arbitrario, per il pannello.
    pub fn iter(&self) -> impl Iterator<Item = (PaneId, &Queue)> {
        self.panes.iter().map(|(pane, q)| (*pane, q))
    }

    /// `true` se nessun pane ha voci in attesa.
    pub fn is_empty(&self) -> bool {
        self.panes.values().all(Queue::is_empty)
    }

    /// Mette `text` in coda nel pane `pane`.
    pub fn push(&mut self, pane: PaneId, text: impl AsRef<str>) -> Result<u64, Reject> {
        let text = text.as_ref();
        if text.trim().is_empty() {
            return Err(Reject::Empty);
        }
        self.panes.entry(pane).or_default().push(text)
    }

    /// Toglie la voce `id` dalla coda del pane.
    pub fn remove(&mut self, pane: PaneId, id: u64) -> Option<Entry> {
        self.panes.get_mut(&pane)?.remove(id)
    }

    pub fn move_up(&mut self, pane: PaneId, id: u64) -> bool {
        self.panes.get_mut(&pane).is_some_and(|q| q.move_up(id))
    }

    pub fn move_down(&mut self, pane: PaneId, id: u64) -> bool {
        self.panes.get_mut(&pane).is_some_and(|q| q.move_down(id))
    }

    /// «Invia ora» nella coda del pane.
    pub fn send_now(&mut self, pane: PaneId, id: u64) -> Result<Entry, TakeError> {
        match self.panes.get_mut(&pane) {
            Some(q) => q.send_now(id),
            None => Err(TakeError::Missing),
        }
    }

    /// Fine del turno nel pane: restituisce la voce in testa da inviare.
    pub fn turn_end(&mut self, pane: PaneId) -> Option<Entry> {
        self.panes.get_mut(&pane)?.turn_end()
    }

    /// L'agente del pane è uscito: ferma la coda e restituisce quante voci restano ferme.
    pub fn stop(&mut self, pane: PaneId) -> usize {
        self.panes.get_mut(&pane).map_or(0, |q| q.stop())
    }

    /// Un agente è tornato nel pane: la coda riparte.
    pub fn resume(&mut self, pane: PaneId) -> bool {
        self.panes.get_mut(&pane).is_some_and(|q| q.resume())
    }

    /// Chiusura del pane: svuota e toglie la sua coda, restituendo le voci non inviate.
    pub fn clear(&mut self, pane: PaneId) -> Vec<Entry> {
        self.panes.remove(&pane).map(|mut q| q.clear()).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: PaneId = PaneId(1);
    const B: PaneId = PaneId(2);

    fn texts(q: &Queue) -> Vec<&str> {
        q.entries().iter().map(|e| e.text.as_str()).collect()
    }

    #[test]
    fn push_assigns_ids_and_rejects_empty_full_and_stopped() {
        let mut q = Queue::new();
        assert_eq!(q.push("  \n\t "), Err(Reject::Empty));
        assert_eq!(q.push(""), Err(Reject::Empty));
        assert!(q.is_empty());

        let a = q.push("primo").unwrap();
        let b = q.push("secondo\nsu due righe").unwrap();
        assert_ne!(a, b);
        assert_eq!(texts(&q), ["primo", "secondo\nsu due righe"]);
        assert_eq!(q.get(b).map(|e| e.text.as_str()), Some("secondo\nsu due righe"));
        // Gli id non si riusano dopo una rimozione.
        assert_eq!(q.remove(a).map(|e| e.text), Some("primo".into()));
        let c = q.push("terzo").unwrap();
        assert!(c > b);

        // Limite: MAX_ENTRIES voci, poi Full; rimuovendo una voce si libera un posto.
        let mut full = Queue::new();
        for i in 0..MAX_ENTRIES {
            full.push(format!("voce {i}")).unwrap();
        }
        assert_eq!(full.len(), MAX_ENTRIES);
        assert_eq!(full.push("oltre"), Err(Reject::Full));
        let first = full.entries()[0].id;
        full.remove(first).unwrap();
        assert!(full.push("di nuovo").is_ok());
        assert_eq!(full.len(), MAX_ENTRIES);

        // Coda ferma: rifiuta nuove voci.
        let mut stopped = Queue::new();
        stopped.push("x").unwrap();
        assert_eq!(stopped.stop(), 1);
        assert_eq!(stopped.state(), State::Stopped);
        assert_eq!(stopped.push("y"), Err(Reject::Stopped));
        assert!(stopped.resume());
        assert!(!stopped.resume());
        assert!(stopped.push("y").is_ok());
        // Una coda vuota non resta ferma: non c'era nulla da fermare.
        let mut empty_stopped = Queue::new();
        assert_eq!(empty_stopped.stop(), 0);
        assert_eq!(empty_stopped.state(), State::Queued);
        assert!(empty_stopped.push("dopo").is_ok());
        // Togliendo l'ultima voce di una coda ferma, la coda torna pronta.
        let mut one = Queue::new();
        let id = one.push("solo").unwrap();
        assert_eq!(one.stop(), 1);
        assert!(one.remove(id).is_some());
        assert_eq!(one.state(), State::Queued);
        assert!(one.push("nuovo").is_ok());
    }

    #[test]
    fn turn_end_sends_one_voice_per_turn_in_order() {
        let mut q = Queue::new();
        let a = q.push("a").unwrap();
        let b = q.push("b").unwrap();
        let c = q.push("c").unwrap();
        assert_eq!(q.turn_end().map(|e| (e.id, e.text)), Some((a, "a".into())));
        assert_eq!(texts(&q), ["b", "c"]);
        assert_eq!(q.turn_end().map(|e| (e.id, e.text)), Some((b, "b".into())));
        assert_eq!(q.turn_end().map(|e| (e.id, e.text)), Some((c, "c".into())));
        assert_eq!(q.turn_end(), None);
        assert!(q.is_empty());
        assert_eq!(q.state(), State::Queued);
    }

    #[test]
    fn turn_end_is_recognised_from_agent_states() {
        assert!(turn_ended(Some("working"), Some("done")));
        assert!(turn_ended(Some("working"), Some("idle")));
        assert!(turn_ended(Some("blocked"), Some("done")), "dialogo chiuso e turno finito");
        assert!(!turn_ended(Some("working"), Some("working")));
        assert!(!turn_ended(Some("working"), Some("blocked")));
        assert!(!turn_ended(Some("working"), Some("error")));
        assert!(!turn_ended(Some("working"), None), "agente uscito: la coda si ferma, non parte");
        assert!(!turn_ended(None, Some("done")));
        assert!(!turn_ended(Some("done"), Some("done")));
        assert!(!turn_ended(Some("blocked"), Some("working")));
    }

    #[test]
    fn passage_tells_turn_end_from_exit() {
        assert_eq!(passage(Some("working"), Some("done"), true), Passage::TurnEnd);
        assert_eq!(passage(Some("blocked"), Some("idle"), true), Passage::TurnEnd);
        // Dialogo aperto e chiuso a riposo: l'agente c'è ancora.
        assert_eq!(passage(Some("blocked"), None, true), Passage::TurnEnd);
        assert_eq!(passage(Some("blocked"), None, false), Passage::Gone);
        assert_eq!(passage(Some("done"), None, true), Passage::Gone, "sessione finita");
        assert_eq!(passage(Some("working"), None, false), Passage::Gone);
        assert_eq!(passage(Some("working"), Some("blocked"), true), Passage::None);
        assert_eq!(passage(Some("working"), Some("error"), true), Passage::None);
        assert_eq!(passage(None, Some("working"), true), Passage::None);
        assert_eq!(passage(None, None, false), Passage::None);
    }

    #[test]
    fn automatic_send_repeats_the_manual_checks() {
        use crate::entity::prompt::send::{Target, check_send};
        let ready = Target { agent: true, bracketed_paste: true, dialog: false, working: false };
        let step = |t: Target, state| auto_step(check_send(t), true, state);
        assert_eq!(step(ready, Some("done")), AutoStep::Send);
        assert_eq!(step(ready, None), AutoStep::Send);
        assert_eq!(step(ready, Some("error")), AutoStep::WaitTurn);
        // Lo spinner sparisce prima che il dialogo sia a schermo: la voce aspetta.
        assert_eq!(step(Target { dialog: true, ..ready }, Some("done")), AutoStep::Retry);
        assert_eq!(step(Target { bracketed_paste: false, ..ready }, Some("done")), AutoStep::Retry);
        assert_eq!(step(Target { working: true, ..ready }, Some("working")), AutoStep::WaitTurn);
        // Tornato alla shell, o c'è un altro agente: non si scrive niente.
        assert_eq!(step(Target { agent: false, ..ready }, Some("done")), AutoStep::Stop);
        assert_eq!(auto_step(SendCheck::Ready, false, Some("done")), AutoStep::Stop);
        assert_eq!(auto_step(SendCheck::Refused(Refusal::DialogOpen), false, None), AutoStep::Stop);
    }

    #[test]
    fn the_agent_must_be_the_one_of_the_queue() {
        assert!(same_agent(Some("claude-code"), Some("claude-code")));
        assert!(!same_agent(Some("claude-code"), Some("codex")));
        assert!(!same_agent(Some("claude-code"), None));
        assert!(same_agent(None, None));
        assert!(same_agent(None, Some("codex")));
    }

    #[test]
    fn reorder_and_remove() {
        let mut q = Queue::new();
        let a = q.push("a").unwrap();
        let b = q.push("b").unwrap();
        let c = q.push("c").unwrap();
        assert!(!q.move_up(a), "già in testa");
        assert!(!q.move_down(c), "già in fondo");
        assert!(!q.move_up(999), "id assente");

        assert!(q.move_down(a));
        assert_eq!(texts(&q), ["b", "a", "c"]);
        assert!(q.move_up(c));
        assert_eq!(texts(&q), ["b", "c", "a"]);
        assert!(q.move_up(c));
        assert_eq!(texts(&q), ["c", "b", "a"]);
        assert!(q.move_down(c));
        assert_eq!(texts(&q), ["b", "c", "a"]);

        assert_eq!(q.remove(b).map(|e| e.text), Some("b".into()));
        assert_eq!(texts(&q), ["c", "a"]);
        assert_eq!(q.remove(b), None);
        assert_eq!(q.remove(999), None);
        assert_eq!(q.entries().iter().map(|e| e.id).collect::<Vec<_>>(), [c, a]);
    }

    #[test]
    fn send_now_removes_the_chosen_voice_only() {
        let mut q = Queue::new();
        let a = q.push("a").unwrap();
        let b = q.push("b").unwrap();
        let c = q.push("c").unwrap();
        assert_eq!(q.send_now(b), Ok(Entry { id: b, text: "b".into() }));
        assert_eq!(texts(&q), ["a", "c"]);
        assert_eq!(q.send_now(999), Err(TakeError::Missing));
        assert_eq!(q.send_now(a).map(|e| e.text), Ok("a".into()));
        let _ = c;
        assert_eq!(texts(&q), ["c"]);

        q.stop();
        assert_eq!(q.send_now(c), Err(TakeError::Stopped));
        assert_eq!(texts(&q), ["c"], "con la coda ferma la voce resta");
    }

    #[test]
    fn stop_on_agent_exit_keeps_voices_and_resume_restarts() {
        let mut q = Queue::new();
        let a = q.push("a").unwrap();
        let b = q.push("b").unwrap();
        assert_eq!(q.stop(), 2);
        assert_eq!(q.state(), State::Stopped);
        assert_eq!(q.turn_end(), None);
        assert_eq!(q.send_now(a), Err(TakeError::Stopped));
        assert_eq!(texts(&q), ["a", "b"], "la coda ferma non perde le voci");
        // Si possono ancora guardare, riordinare e rimuovere.
        assert!(q.move_down(a));
        assert_eq!(texts(&q), ["b", "a"]);
        assert!(q.resume());
        assert_eq!(q.state(), State::Queued);
        assert_eq!(q.turn_end().map(|e| e.id), Some(b));
        assert_eq!(q.send_now(a).map(|e| e.id), Ok(a));
        assert!(q.is_empty());
    }

    #[test]
    fn clear_on_pane_close_returns_unsent_voices_for_notice() {
        let mut q = Queue::new();
        q.push("a").unwrap();
        q.push("b").unwrap();
        let removed = q.clear();
        assert_eq!(removed.iter().map(|e| e.text.as_str()).collect::<Vec<_>>(), ["a", "b"]);
        assert!(q.is_empty());
        assert!(q.clear().is_empty());
        assert_eq!(q.turn_end(), None);
    }

    #[test]
    fn queues_are_independent_per_pane() {
        let mut qs = Queues::default();
        assert!(qs.is_empty());
        assert!(qs.queue(A).is_none());
        assert_eq!(qs.push(A, "per A1").unwrap(), 1);
        assert_eq!(qs.push(B, "per B1").unwrap(), 1, "id indipendenti per pane");
        let a2 = qs.push(A, "per A2").unwrap();
        assert_eq!(qs.push(A, "   "), Err(Reject::Empty));
        assert!(!qs.is_empty());
        assert_eq!(qs.queue(A).unwrap().len(), 2);
        assert_eq!(qs.queue(B).unwrap().len(), 1);

        let moved = qs.move_up(A, a2);
        assert!(moved);
        assert_eq!(texts(qs.queue(A).unwrap()), ["per A2", "per A1"]);
        assert_eq!(texts(qs.queue(B).unwrap()), ["per B1"]);

        // Fermare o svuotare un pane non tocca l'altro.
        assert_eq!(qs.stop(A), 2);
        assert_eq!(qs.queue(A).unwrap().state(), State::Stopped);
        assert_eq!(qs.queue(B).unwrap().state(), State::Queued);
        assert_eq!(qs.turn_end(A), None);
        assert_eq!(qs.turn_end(B).map(|e| e.text), Some("per B1".into()));

        let removed = qs.clear(A);
        assert_eq!(removed.len(), 2);
        assert!(qs.queue(A).is_none());
        assert_eq!(qs.remove(A, 1), None);
        assert!(!qs.move_up(A, 1));
        assert_eq!(qs.send_now(A, 1), Err(TakeError::Missing));
        assert_eq!(qs.stop(A), 0);

        // B resta al suo posto con la sua coda vuota.
        assert!(qs.queue(B).is_some());
        assert!(qs.is_empty());
    }

    #[test]
    fn resume_on_missing_or_running_queue_does_nothing() {
        let mut qs = Queues::default();
        assert!(!qs.resume(A));
        qs.push(B, "x").unwrap();
        assert!(!qs.resume(B), "già in coda");
        qs.stop(B);
        assert!(qs.resume(B));
        assert!(qs.turn_end(B).is_some());
    }
}
