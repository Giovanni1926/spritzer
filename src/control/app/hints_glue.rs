//! Suggerimenti una tantum (onboarding): riquadro con freccia vicino al punto giusto, chiuso da
//! clic o Esc (chiuderlo lo segna visto in `config.hints_seen`). Il riquadro segue l'ancora a ogni
//! frame, quindi si sposta con la finestra; se l'ancora sparisce (es. pane chiuso) si chiude
//! senza segnare visto. Il disegno è in src/boundary/ui/tooltip.rs, il modello in
//! src/entity/onboarding.rs. Chi decide *quando* aprirne uno (gli eventi) usa [`App::open_hint`].

use super::{App, GAP, TAB_H};
use crate::boundary::ui::header;
use crate::boundary::ui::tooltip::{self as ui_tip, Bubble};
use crate::control::workspace;
use crate::entity::i18n::tr;
use crate::entity::layout::Rect;
use crate::boundary::system::integrations;
use crate::entity::integrations::{Agent, has_missing};
use crate::entity::layout::PaneId;
use crate::entity::onboarding::{ActiveHints, Hint, HintEvent, INTEGRATION_SILENT, LastInput, SILENCE_AFTER, SILENCE_RETRY, next_hint, state_is_silent};
use std::time::Instant;

/// Testo (italiano, tradotto da `tr`) di un suggerimento, per id.
pub(super) fn hint_text(id: &str) -> &'static str {
    match id {
        "first-agent" => tr("Qui vedi i tuoi agenti e cosa stanno facendo. Clicca una riga per andare al suo terminale."),
        "first-blocked" => tr("Questo agente attende una tua risposta: Spritzer avvisa con un suono e una notifica."),
        "first-split" => tr("Trascina il divisore per cambiare la dimensione dei terminali."),
        "second-workspace" => tr("Ogni cartella ha il suo workspace, con il suo layout di terminali."),
        "env-restart" => tr("Le variabili d'ambiente sono cambiate: clicca ⟳ nell'intestazione per riavviare l'agente."),
        INTEGRATION_SILENT => tr("Lo stato di Claude non arriva. Clicca qui per controllare l'integrazione."),
        _ => "",
    }
}

/// Aggiunge `id` ai suggerimenti visti, senza doppioni. Restituisce se è cambiato qualcosa.
pub(super) fn mark_seen(seen: &mut Vec<String>, id: &str) -> bool {
    if seen.iter().any(|s| s == id) {
        return false;
    }
    seen.push(id.to_string());
    true
}

/// Il pane è un Claude Code in esecuzione da 30 s o più senza OSC 7501 né hook.
fn pane_is_silent(p: &super::panes::PaneState) -> bool {
    state_is_silent(p.app() == Some("claude-code"), p.reported, p.hooked, p.started.elapsed())
}

/// L'ancora non c'è più (nessun rettangolo, o vuoto): il riquadro va chiuso senza segnare visto.
pub(super) fn anchor_gone(anchor: Option<Rect>) -> bool {
    anchor.is_none_or(|r| r.w <= 0.0 || r.h <= 0.0 || !r.x.is_finite() || !r.y.is_finite())
}

/// Ultimo input come lo vuole il modello: pane e tempo trascorso fino a `now`.
pub(super) fn last_input_at(last: Option<(u32, Instant)>, now: Instant) -> Option<LastInput> {
    last.map(|(pane, at)| LastInput::new(pane, now.saturating_duration_since(at)))
}

impl App {
    /// Registra un input dell'utente nel pane attivo (per l'attesa prima di un suggerimento).
    pub(super) fn note_input(&mut self) {
        let focus = self.tabs[self.active].layout.focus;
        self.hint_last_input = Some((focus.0, Instant::now()));
    }

    /// Suggerimenti disponibili ora: l'ancora c'è e la condizione dell'evento è vera.
    fn hints_available(&self) -> Vec<&'static str> {
        crate::entity::onboarding::HINTS
            .iter()
            .map(|h| h.id)
            .filter(|id| {
                self.hint_anchor(id).is_some()
                    && match *id {
                        "first-agent" => !self.sidebar_entries().is_empty(),
                        "first-blocked" => self.panes.values().any(|p| p.state.as_deref() == Some("blocked")),
                        "second-workspace" => self.tabs.len() >= 2,
                        INTEGRATION_SILENT => self.silent_pane().is_some() && integrations::checks().is_some_and(|c| has_missing(&c, Agent::Claude)),
                        _ => true,
                    }
            })
            .collect()
    }

    /// Un evento che può far comparire un suggerimento: lo mostra se il modello lo consente
    /// (interruttore, uno alla volta, non visto, nessun input recente nel pane attivo).
    pub(super) fn fire_hint(&mut self, event: HintEvent) {
        let available = self.hints_available();
        let active = ActiveHints { enabled: self.config.hints, open: self.hint_open, available: &available, active_pane: Some(self.tabs[self.active].layout.focus.0) };
        let last = last_input_at(self.hint_last_input, Instant::now());
        if let Some(h) = next_hint(event, &self.config.hints_seen, &active, last) {
            self.open_hint(h);
        }
    }

    /// Rettangolo (DIP) a cui punta il suggerimento `id`, `None` se in questo momento non c'è
    /// (colonna nascosta, nessun divisore, pane chiuso...).
    pub(super) fn hint_anchor(&self, id: &str) -> Option<Rect> {
        let nonempty = |r: Rect| (r.w > 0.0 && r.h > 0.0).then_some(r);
        match id {
            // Colonna AGENTI: l'intestazione della sezione.
            "first-agent" => self.agents_item_rect(None),
            // Riga dell'agente in attesa (altrimenti l'intestazione della colonna).
            "first-blocked" => {
                let entries = self.sidebar_entries();
                let blocked = entries.iter().position(|(_, p)| self.panes.get(p).is_some_and(|s| s.state.as_deref() == Some("blocked")));
                blocked.and_then(|i| self.agents_item_rect(Some(i))).or_else(|| self.agents_item_rect(None))
            }
            // Primo divisore dello split.
            "first-split" => self.shown().dividers(self.pane_area(), GAP).first().map(|d| d.rect).and_then(nonempty),
            // Selettore del workspace (o la riga WORKSPACE se la colonna è compressa).
            "second-workspace" => nonempty(self.ws_selector_rect()).or_else(|| nonempty(self.ws_label_rect())),
            // Intestazione del primo pane con le variabili da riavviare.
            "env-restart" => {
                let id = *self.env_outdated_panes().iter().find(|id| self.shown().contains(**id))?;
                let rects = self.shown().rects(self.pane_area(), GAP);
                rects.into_iter().find(|(p, _)| *p == id).map(|(_, r)| header::header_rect(r)).and_then(nonempty)
            }
            // Intestazione del primo pane Claude Code il cui stato non arriva.
            INTEGRATION_SILENT => {
                let id = self.silent_pane()?;
                let rects = self.shown().rects(self.pane_area(), GAP);
                rects.into_iter().find(|(p, _)| *p == id).map(|(_, r)| header::header_rect(r)).and_then(nonempty)
            }
            _ => None,
        }
    }

    /// Pane Claude Code visibile il cui stato non arriva (né OSC 7501 né hook) da 30 s.
    fn silent_pane(&self) -> Option<PaneId> {
        self.panes.iter().filter(|(id, p)| self.shown().contains(**id) && pane_is_silent(p)).map(|(id, _)| *id).min()
    }

    /// Quando guardare di nuovo se serve il suggerimento «stato non arriva»: alla scadenza dei 30 s
    /// del primo pane Claude Code ancora senza segnali, poi ogni [`SILENCE_RETRY`] finché il
    /// suggerimento non compare. `None` se non serve (suggerimenti spenti, già visto, integrazione a
    /// posto, nessun pane da guardare). Usa il timer dei pane (`TIMER_PROMPT`).
    pub(super) fn integration_silence_due(&self, now: Instant) -> Option<Instant> {
        if !self.config.hints || self.config.hints_seen.iter().any(|s| s == INTEGRATION_SILENT) {
            return None;
        }
        if integrations::checks().is_some_and(|c| !has_missing(&c, Agent::Claude)) {
            return None;
        }
        self.panes
            .values()
            .filter(|p| !p.reported && !p.hooked && p.app() == Some("claude-code"))
            .map(|p| p.started + SILENCE_AFTER)
            .map(|d| if d <= now { now + SILENCE_RETRY } else { d })
            .min()
    }

    /// Alla scadenza del timer: se c'è un pane muto controlla l'integrazione (la prima volta fa
    /// partire i controlli in background) e prova a mostrare il suggerimento.
    pub(super) fn integration_silence_tick(&mut self) {
        if self.integration_silence_due(Instant::now()).is_none() || !self.panes.values().any(pane_is_silent) {
            return;
        }
        if integrations::checks().is_none() {
            if !integrations::is_running() {
                integrations::refresh(&self.config);
            }
            return; // riprova al prossimo giro, a controlli finiti
        }
        self.fire_hint(HintEvent::IntegrationSilent);
    }

    /// Rettangolo (DIP) di un elemento della colonna AGENTI: l'intestazione (`None`) o la riga
    /// dell'agente `i` (indice in `sidebar_entries`).
    fn agents_item_rect(&self, agent: Option<usize>) -> Option<Rect> {
        let aw = self.agents_w();
        if aw <= 0.0 {
            return None;
        }
        let cw = self.client_dip().0;
        let entries = self.sidebar_entries();
        let shapes = self.agent_shapes(&entries);
        let items = workspace::agent_items(self.sidebar, &shapes);
        let it = items.into_iter().find(|it| match (agent, it.hit) {
            (None, workspace::SidebarHit::SectionAgents | workspace::SidebarHit::Toggle) => true,
            (Some(i), workspace::SidebarHit::Agent(j)) => i == j,
            _ => false,
        })?;
        Some(Rect::new(cw - aw, TAB_H + it.y, aw, it.h))
    }

    /// Apre il riquadro del suggerimento `hint` se c'è posto per l'ancora; altrimenti nulla (non
    /// lo segna visto: riproverà al prossimo evento). Un solo riquadro alla volta.
    pub(super) fn open_hint(&mut self, hint: Hint) {
        if self.hint_open.is_some() || self.hint_anchor(hint.id).is_none() {
            return;
        }
        self.hint_open = Some(hint.id);
        self.invalidate();
    }

    /// Chiude il riquadro aperto; con `seen` lo segna visto e salva la configurazione.
    pub(super) fn close_hint(&mut self, seen: bool) {
        let Some(id) = self.hint_open.take() else { return };
        if seen && mark_seen(&mut self.config.hints_seen, id) {
            let _ = self.config.save();
        }
        self.invalidate();
    }

    /// Prima di ogni frame: se l'ancora del riquadro aperto è sparita lo chiude senza segnarlo visto.
    pub(super) fn hint_sync(&mut self) {
        if let Some(id) = self.hint_open
            && anchor_gone(self.hint_anchor(id))
        {
            self.close_hint(false);
        }
    }

    /// Riquadro da disegnare ora (posizionato sull'ancora corrente).
    pub(super) fn hint_view(&self) -> Option<Bubble> {
        let id = self.hint_open?;
        let anchor = self.hint_anchor(id)?;
        Some(ui_tip::bubble(anchor, hint_text(id), self.client_dip(), &|s| self.renderer.ui_text_width(s)))
    }

    /// Click sul riquadro (o sulla sua «✕»): lo chiude segnandolo visto. Restituisce se il click
    /// è stato consumato.
    pub(super) fn hint_click(&mut self, x: f32, y: f32) -> bool {
        if self.hint_open.is_none() || !self.hint_view().is_some_and(|b| b.rect.contains(x, y)) {
            return false;
        }
        let id = self.hint_open;
        self.close_hint(true);
        if id == Some(INTEGRATION_SILENT) {
            self.open_settings_integrations();
        }
        true
    }

    /// Esc con un riquadro aperto: lo chiude segnandolo visto. Restituisce se il tasto è stato consumato.
    pub(super) fn hint_key(&mut self, vk: u16) -> bool {
        if vk != crate::entity::keys::VK_ESCAPE || self.hint_open.is_none() {
            return false;
        }
        self.close_hint(true);
        self.eat_char();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::onboarding::HINTS;

    #[test]
    fn every_hint_has_a_text_up_to_three_lines_worth() {
        for h in HINTS {
            let t = hint_text(h.id);
            assert!(!t.is_empty(), "{}", h.id);
            // Con ~7 DIP per carattere e ~260 DIP di testo: al massimo ~37 caratteri per riga.
            assert!(t.chars().count() <= 3 * 37 + 20, "{} troppo lungo: {}", h.id, t.chars().count());
        }
        assert_eq!(hint_text("sconosciuto"), "");
    }

    #[test]
    fn last_input_age_is_measured_from_now() {
        use std::time::Duration;
        let t0 = Instant::now();
        assert_eq!(last_input_at(None, t0), None);
        let li = last_input_at(Some((4, t0)), t0 + Duration::from_secs(2)).unwrap();
        assert_eq!((li.pane, li.age), (Some(4), Duration::from_secs(2)));
        assert!(li.is_writing_in(Some(4)));
        let li = last_input_at(Some((4, t0)), t0 + Duration::from_secs(3)).unwrap();
        assert!(!li.is_writing_in(Some(4)));
        // Orologio che torna indietro: eta' zero, non panico.
        assert_eq!(last_input_at(Some((4, t0 + Duration::from_secs(1))), t0).unwrap().age, Duration::ZERO);
    }

    #[test]
    fn mark_seen_adds_once() {
        let mut seen = Vec::new();
        assert!(mark_seen(&mut seen, "first-agent"));
        assert!(!mark_seen(&mut seen, "first-agent"));
        assert!(mark_seen(&mut seen, "first-split"));
        assert_eq!(seen, ["first-agent", "first-split"]);
    }

    #[test]
    fn missing_or_empty_anchor_means_gone() {
        assert!(anchor_gone(None));
        assert!(anchor_gone(Some(Rect::new(0.0, 0.0, 0.0, 10.0))));
        assert!(anchor_gone(Some(Rect::new(0.0, 0.0, 10.0, 0.0))));
        assert!(!anchor_gone(Some(Rect::new(5.0, 5.0, 10.0, 10.0))));
    }
}
