//! Modello dei suggerimenti una tantum (onboarding): eventi che li fanno comparire, id stabili
//! salvati in `config.hints_seen` e la regola pura che decide se mostrarne uno.
//!
//! Un suggerimento compare alla prima occasione (un evento), una volta sola, uno alla volta e
//! mai mentre l'utente sta scrivendo nel pane attivo: in quel caso resta in attesa e riprova al
//! prossimo evento. La UI (riquadro con freccia, ancoraggio, chiusura) sta nelle sotto-feature.

#![allow(dead_code)] // usato dalle sotto-feature #26/#27/#28 e dall'app

use std::time::Duration;

/// Quanto dura la "scrittura": un input nel pane attivo più recente di così rimanda il
/// suggerimento (e lo farà riprovare al prossimo evento).
pub const WRITING_WINDOW: Duration = Duration::from_secs(3);

/// Evento che può far comparire un suggerimento.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum HintEvent {
    /// Primo agente avviato in un pane (colonna AGENTI).
    FirstAgent,
    /// Primo agente che passa allo stato "attende input" (`blocked`).
    FirstBlocked,
    /// Primo split della pagina (trascina il divisore).
    FirstSplit,
    /// Secondo workspace (ogni cartella ha il suo layout).
    SecondWorkspace,
    /// Primo cambio di `$env` con agenti da riavviare (icona ⟳).
    EnvRestart,
    /// Un agente Claude Code gira da un po' ma il suo stato non arriva (né OSC 7501 né hook).
    IntegrationSilent,
}

/// Suggerimento definito: id stabile (chiave in `config.hints_seen`) e evento che lo fa nascere.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hint {
    pub id: &'static str,
    pub event: HintEvent,
}

/// Elenco dei suggerimenti definiti. Gli id sono stabili: cambiarli farebbe ricomparire i
/// suggerimenti già visti.
pub const HINTS: &[Hint] = &[
    Hint { id: "first-agent", event: HintEvent::FirstAgent },
    Hint { id: "first-blocked", event: HintEvent::FirstBlocked },
    Hint { id: "first-split", event: HintEvent::FirstSplit },
    Hint { id: "second-workspace", event: HintEvent::SecondWorkspace },
    Hint { id: "env-restart", event: HintEvent::EnvRestart },
    Hint { id: INTEGRATION_SILENT, event: HintEvent::IntegrationSilent },
];

/// Id del suggerimento «Lo stato di Claude non arriva» (apre la categoria «Integrazioni»).
pub const INTEGRATION_SILENT: &str = "integration-silent";

/// Da quanto gira un pane Claude Code senza segnali di stato prima del suggerimento.
pub const SILENCE_AFTER: Duration = Duration::from_secs(30);

/// Quando riprovare, a suggerimento ancora in attesa (input recente, controlli non pronti...).
pub const SILENCE_RETRY: Duration = Duration::from_secs(5);

/// Vero se un pane è un Claude Code il cui stato non arriva: gira da almeno [`SILENCE_AFTER`]
/// senza aver mai inviato OSC 7501 (`reported`) né ricevuto un hook (`hooked`).
pub fn state_is_silent(is_claude: bool, reported: bool, hooked: bool, running: Duration) -> bool {
    is_claude && !reported && !hooked && running >= SILENCE_AFTER
}

/// Suggerimento associato a un evento, se esiste.
pub fn hint_for(event: HintEvent) -> Option<Hint> {
    HINTS.iter().copied().find(|h| h.event == event)
}

/// Ultimo input dell'utente: pane che l'ha ricevuto e tempo trascorso da allora.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LastInput {
    /// Pane che ha ricevuto il testo, il click o la scorciatoia.
    pub pane: Option<u32>,
    /// Quanto tempo è passato dall'input.
    pub age: Duration,
}

impl LastInput {
    /// Input nel pane `pane`, avvenuto `age` fa.
    pub fn new(pane: u32, age: Duration) -> Self {
        Self { pane: Some(pane), age }
    }

    /// Vero se l'utente sta scrivendo nel pane attivo (input recente nello stesso pane).
    pub fn is_writing_in(&self, active_pane: Option<u32>) -> bool {
        self.pane.is_some() && self.pane == active_pane && self.age < WRITING_WINDOW
    }
}

/// Condizioni correnti dei suggerimenti, fornite dall'app.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ActiveHints<'a> {
    /// Interruttore generale (`config.hints`).
    pub enabled: bool,
    /// Id del suggerimento già aperto, se c'è (uno solo alla volta).
    pub open: Option<&'a str>,
    /// Id dei suggerimenti disponibili ora (ancora presente e condizione vera).
    pub available: &'a [&'static str],
    /// Pane attivo: se ha ricevuto input da meno di [`WRITING_WINDOW`] non si suggerisce nulla.
    pub active_pane: Option<u32>,
}

impl Default for ActiveHints<'_> {
    fn default() -> Self {
        Self { enabled: true, open: None, available: &[], active_pane: None }
    }
}

/// Decide se mostrare un suggerimento per `event`.
///
/// Restituisce `None` se:
/// - i suggerimenti sono spenti (`active.enabled` falso);
/// - ce n'è già uno aperto (`active.open`);
/// - l'utente sta scrivendo nel pane attivo (utente recente): il chiamante riproverà al
///   prossimo evento, perché questa funzione non tiene stato;
/// - il suggerimento è già stato visto (`seen`);
/// - il suggerimento non è disponibile ora (`active.available`).
pub fn next_hint(
    event: HintEvent,
    seen: &[String],
    active: &ActiveHints<'_>,
    last_input: Option<LastInput>,
) -> Option<Hint> {
    if !active.enabled || active.open.is_some() {
        return None;
    }
    if last_input.is_some_and(|li| li.is_writing_in(active.active_pane)) {
        return None;
    }
    let hint = hint_for(event)?;
    if seen.iter().any(|id| id == hint.id) || !active.available.contains(&hint.id) {
        return None;
    }
    Some(hint)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seen(ids: &[&str]) -> Vec<String> {
        ids.iter().map(|s| s.to_string()).collect()
    }

    fn none() -> Vec<String> {
        Vec::new()
    }

    fn all_available() -> Vec<&'static str> {
        HINTS.iter().map(|h| h.id).collect()
    }

    fn active<'a>(available: &'a [&'static str]) -> ActiveHints<'a> {
        ActiveHints { enabled: true, open: None, available, active_pane: Some(1) }
    }

    #[test]
    fn hints_have_unique_stable_ids_and_every_event_maps() {
        let mut ids: Vec<&str> = HINTS.iter().map(|h| h.id).collect();
        let n = ids.len();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), n, "id dei suggerimenti duplicati");
        assert_eq!(n, 6);
        for h in HINTS {
            assert!(!h.id.is_empty());
            assert_eq!(hint_for(h.event), Some(*h));
        }
        assert_eq!(hint_for(HintEvent::FirstAgent).unwrap().id, "first-agent");
        assert_eq!(hint_for(HintEvent::FirstBlocked).unwrap().id, "first-blocked");
        assert_eq!(hint_for(HintEvent::FirstSplit).unwrap().id, "first-split");
        assert_eq!(hint_for(HintEvent::SecondWorkspace).unwrap().id, "second-workspace");
        assert_eq!(hint_for(HintEvent::EnvRestart).unwrap().id, "env-restart");
        assert_eq!(hint_for(HintEvent::IntegrationSilent).unwrap().id, INTEGRATION_SILENT);
    }

    #[test]
    fn silent_state_needs_thirty_seconds_without_osc_or_hook() {
        let s = |claude, reported, hooked, secs| state_is_silent(claude, reported, hooked, Duration::from_secs(secs));
        assert!(s(true, false, false, 30));
        assert!(s(true, false, false, 600));
        assert!(!s(true, false, false, 29));
        assert!(!s(true, true, false, 60)); // OSC 7501 arrivato
        assert!(!s(true, false, true, 60)); // hook arrivato
        assert!(!s(false, false, false, 60)); // non è Claude Code
    }

    #[test]
    fn silent_hint_shows_once_and_respects_the_switch() {
        let a = all_available();
        let ev = HintEvent::IntegrationSilent;
        assert_eq!(next_hint(ev, &none(), &active(&a), None).unwrap().id, INTEGRATION_SILENT);
        // Una volta sola: visto, non ricompare.
        assert_eq!(next_hint(ev, &seen(&[INTEGRATION_SILENT]), &active(&a), None), None);
        // Interruttore «Suggerimenti» spento.
        let mut off = active(&a);
        off.enabled = false;
        assert_eq!(next_hint(ev, &none(), &off, None), None);
        // Non disponibile (integrazione a posto o nessun pane muto).
        assert_eq!(next_hint(ev, &none(), &active(&[]), None), None);
    }

    #[test]
    fn returns_hint_for_available_unseen_event() {
        let a = all_available();
        let h = next_hint(HintEvent::FirstAgent, &none(), &active(&a), None).unwrap();
        assert_eq!(h.id, "first-agent");
        let h = next_hint(HintEvent::FirstSplit, &none(), &active(&a), None).unwrap();
        assert_eq!(h.id, "first-split");
    }

    #[test]
    fn off_returns_nothing() {
        let a = all_available();
        let mut st = active(&a);
        st.enabled = false;
        assert_eq!(next_hint(HintEvent::FirstAgent, &none(), &st, None), None);
    }

    #[test]
    fn already_seen_returns_nothing() {
        let a = all_available();
        assert_eq!(next_hint(HintEvent::FirstAgent, &seen(&["first-agent"]), &active(&a), None), None);
        // Visto un altro suggerimento: questo può ancora comparire.
        assert!(next_hint(HintEvent::FirstSplit, &seen(&["first-agent"]), &active(&a), None).is_some());
    }

    #[test]
    fn another_open_hint_blocks_all() {
        let a = all_available();
        let mut st = active(&a);
        st.open = Some("first-split");
        assert_eq!(next_hint(HintEvent::FirstAgent, &none(), &st, None), None);
        // Anche lo stesso evento non riapre un secondo riquadro.
        assert_eq!(next_hint(HintEvent::FirstSplit, &none(), &st, None), None);
    }

    #[test]
    fn not_available_returns_nothing() {
        let a = ["first-split"];
        assert_eq!(next_hint(HintEvent::FirstAgent, &none(), &active(&a), None), None);
        assert!(next_hint(HintEvent::FirstSplit, &none(), &active(&a), None).is_some());
        assert_eq!(next_hint(HintEvent::FirstAgent, &none(), &active(&[]), None), None);
    }

    #[test]
    fn writing_in_active_pane_postpones_until_next_event() {
        let a = all_available();
        // Input di 500 ms fa nel pane attivo: sta scrivendo -> niente, e non segna visto.
        let recent = Some(LastInput::new(1, Duration::from_millis(500)));
        assert_eq!(next_hint(HintEvent::FirstAgent, &none(), &active(&a), recent), None);
        // Al prossimo evento, passata la finestra di scrittura, compare.
        let old = Some(LastInput::new(1, WRITING_WINDOW));
        assert_eq!(next_hint(HintEvent::FirstAgent, &none(), &active(&a), old).unwrap().id, "first-agent");
    }

    #[test]
    fn writing_in_another_pane_does_not_block() {
        let a = all_available();
        // Input recente ma in un altro pane.
        let other = Some(LastInput::new(2, Duration::from_millis(100)));
        assert!(next_hint(HintEvent::FirstAgent, &none(), &active(&a), other).is_some());
        // Nessun pane attivo: l'input non blocca.
        let mut st = active(&a);
        st.active_pane = None;
        let recent = Some(LastInput::new(1, Duration::from_millis(100)));
        assert!(next_hint(HintEvent::FirstAgent, &none(), &st, recent).is_some());
        // Input senza pane non blocca.
        let no_pane = Some(LastInput { pane: None, age: Duration::ZERO });
        assert!(next_hint(HintEvent::FirstAgent, &none(), &active(&a), no_pane).is_some());
    }

    #[test]
    fn boundary_of_writing_window() {
        let a = all_available();
        let just_inside = Some(LastInput::new(1, WRITING_WINDOW - Duration::from_millis(1)));
        assert_eq!(next_hint(HintEvent::FirstAgent, &none(), &active(&a), just_inside), None);
        let at_edge = Some(LastInput::new(1, WRITING_WINDOW));
        assert!(next_hint(HintEvent::FirstAgent, &none(), &active(&a), at_edge).is_some());
    }

    #[test]
    fn disabled_or_open_beats_writing_check() {
        let a = all_available();
        let mut off = active(&a);
        off.enabled = false;
        let recent = Some(LastInput::new(1, Duration::ZERO));
        assert_eq!(next_hint(HintEvent::FirstAgent, &none(), &off, recent), None);
    }
}
