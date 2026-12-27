//! Messaggi scambiati con la stessa sessione fuori dalla chat (nel terminale): si riconoscono
//! confrontando ciò che è salvato con la cronologia tenuta dall'agente.

use super::{ChatEvent, Recorded};

/// Parte di `history`, la cronologia intera dell'agente, che manca a `saved`: i turni cominciati
/// dopo l'ultima cosa successa nella chat. Se la chat si è fermata a metà di un turno, il messaggio
/// che lo apriva non si ripete.
pub fn missed(saved: &[Recorded], history: Vec<Recorded>) -> Vec<Recorded> {
    let user = |r: &Recorded| match &r.event {
        ChatEvent::User { message } => Some(message.text.trim().to_string()),
        _ => None,
    };
    let Some(last_user) = saved.iter().rev().find_map(user) else { return history };
    let Some(last) = saved.iter().rev().find(|r| in_turn(&r.event)) else { return history };
    let Some(first) = history.iter().position(|r| r.at > last.at && user(r).is_some()) else { return Vec::new() };
    let open = !matches!(last.event, ChatEvent::TurnEnded { .. } | ChatEvent::Exited { .. });
    let same = open && user(&history[first]).is_some_and(|t| t == last_user);
    history.into_iter().skip(first + usize::from(same)).collect()
}

/// L'evento fa parte di un turno: gli altri (scelte, coda) possono arrivare anche a chat ferma.
fn in_turn(e: &ChatEvent) -> bool {
    !matches!(
        e,
        ChatEvent::Session { .. }
            | ChatEvent::Options { .. }
            | ChatEvent::Commands { .. }
            | ChatEvent::Selected { .. }
            | ChatEvent::Queued { .. }
            | ChatEvent::Unqueued { .. }
            | ChatEvent::Usage { .. }
            | ChatEvent::Status { .. }
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::chat::{TurnEnd, UserMessage};

    fn user(at: u64, text: &str) -> Recorded {
        Recorded { at, event: ChatEvent::User { message: UserMessage::text(text) } }
    }

    fn text(at: u64, t: &str) -> Recorded {
        Recorded { at, event: ChatEvent::TextDone { item: format!("m{at}"), text: Some(t.into()) } }
    }

    fn end(at: u64) -> Recorded {
        Recorded { at, event: ChatEvent::TurnEnded { end: TurnEnd::Completed } }
    }

    #[test]
    fn only_the_turns_after_the_last_one_are_missing() {
        let saved = [user(10, "uno"), text(12, "Ecco"), end(15)];
        // L'orologio dell'agente non coincide al millisecondo con quello della chat.
        let mut history = vec![user(11, "uno"), text(13, "Ecco"), end(14)];
        assert!(missed(&saved, history.clone()).is_empty());
        let new = [user(100, "due"), text(110, "Fatto"), end(110)];
        history.extend(new.clone());
        assert_eq!(missed(&saved, history.clone()), new);
        assert_eq!(missed(&[], history.clone()), history, "sessione nata altrove");
        // Una scelta fatta a chat ferma non nasconde i messaggi del terminale.
        let later = Recorded { at: 500, event: ChatEvent::Selected { model: Some("x".into()), effort: None, mode: None } };
        let saved: Vec<_> = saved.into_iter().chain([later]).collect();
        assert_eq!(missed(&saved, history), new);
    }

    #[test]
    fn the_message_of_a_broken_turn_is_not_repeated() {
        let saved = [user(10, "uno")];
        let history = vec![user(11, "uno"), text(13, "Ecco"), end(14)];
        assert_eq!(missed(&saved, history.clone()), history[1..]);
        // A turno chiuso lo stesso testo è un messaggio nuovo.
        let saved = [user(10, "uno"), end(10)];
        assert_eq!(missed(&saved, history.clone()), history);
    }
}
