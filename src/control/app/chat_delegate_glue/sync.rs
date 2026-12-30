//! Schede, richieste riportate e pane dei delegati allineati allo stato del hub (#262, #263).
//!
//! Si passa di qui a ogni risveglio delle conversazioni: con l'agente che scrive sono decine di volte
//! al secondo, quindi si rifà solo ciò che è cambiato.

use super::*;
use std::path::Path;

/// Ciò da cui dipende la scheda di una delega: revisione della sua conversazione e del resto, stato
/// e, finché è attiva, revisione della conversazione delegante (per i file in comune).
pub(super) type Stamp = (u64, u64, DelegateStatus, Option<u64>);

impl DelegateRun {
    fn stamp(&self, parent: u64) -> Stamp {
        let status = self.status_now();
        (self.conversation.changes(), self.rev, status, status.active().then_some(parent))
    }
}

impl DelegateHub {
    /// Schede delle deleghe cambiate dall'ultima chiamata, con la loro conversazione delegante.
    /// `parent` dà la revisione di quella; `None` se non c'è più.
    pub(super) fn changed_cards(&mut self, parent: impl Fn(u32) -> Option<u64>) -> Vec<(u32, DelegateCard)> {
        let mut out = Vec::new();
        for (pane, slot) in &mut self.slots {
            let Some(parent) = parent(*pane) else { continue };
            for run in &mut slot.runs {
                let stamp = run.stamp(parent);
                if run.synced != Some(stamp) {
                    run.synced = Some(stamp);
                    out.push((*pane, run_card(run)));
                }
            }
        }
        out
    }
}

impl App {
    /// Allinea le schede nelle conversazioni deleganti, le richieste in sospeso e i pane dei
    /// delegati allo stato del hub (#262, #263).
    pub(in crate::control::app) fn delegate_sync(&mut self) {
        // «Consenti tutto» nella chat delegante consente da soli anche i permessi in attesa dei delegati.
        let consenting: Vec<u32> = self.delegate.panes().into_iter().filter(|p| {
            self.panes.get(&PaneId(*p)).and_then(PaneState::chat).is_some_and(|c| c.conversation.allow_all())
        }).collect();
        let mut consented = false;
        for pane in consenting {
            consented |= self.delegate.consent_all_pending(pane);
        }
        if consented { self.invalidate(); }
        let panes = &self.panes;
        let mut cards = self
            .delegate
            .changed_cards(|pane| Some(panes.get(&PaneId(pane))?.chat()?.conversation.changes()));
        for (pane, card) in &mut cards {
            if !card.is_active() {
                continue;
            }
            let id = PaneId(*pane);
            let Some(cwd) = self.panes.get(&id).map(|p| p.cwd.clone()) else { continue };
            let Some(conv) = self.delegate.conversation(*pane, &card.id) else { continue };
            let touched = self
                .panes
                .get(&id)
                .and_then(PaneState::chat)
                .map(|c| delegation::delegator_touches(c.conversation.entries()))
                .unwrap_or_default();
            let files = delegation::touched_files(conv.entries());
            card.conflicts = delegation::common_files(Path::new(&cwd), &touched, card.started_at, &files);
        }
        for (pane, card) in cards {
            let id = PaneId(pane);
            let Some(prev) = self.panes.get(&id).and_then(PaneState::chat).map(|chat| {
                chat.conversation.entries().iter().rev().find_map(|e| match &e.kind {
                    EntryKind::Delegate(c) if c.id == card.id => Some(c.clone()),
                    _ => None,
                })
            }) else {
                continue;
            };
            if prev.as_ref() == Some(&card) {
                continue;
            }
            self.chat_act(id, |c, now| c.apply(ChatEvent::Delegate { card: card.clone() }, now));
            if delegation::delegate_alerts(prev.as_ref().map(|c| c.status), card.status) {
                self.delegate_alert(id);
            }
        }
        // Le richieste del delegato si vedono anche nella chat delegante, con lo stesso id logico:
        // rispondere in un posto chiude l'altra scheda (#263).
        let mut mirrored_changed = Vec::new();
        for pane in self.delegate.panes() {
            let id = PaneId(pane);
            let pending = self.delegate.mirrored_pending(pane);
            if let Some(chat) = self.panes.get_mut(&id).and_then(PaneState::chat_mut)
                && chat.conversation.set_mirrored(delegation::MIRROR_PREFIX, pending)
            {
                mirrored_changed.push(id);
            }
        }
        for id in mirrored_changed {
            // Lo stato cambia senza i suoni di `set_state`: l'avviso del permesso del delegato è
            // già dato da `delegate_alert` quando la scheda passa a «chiede un permesso» (#262).
            let state = self
                .panes
                .get(&id)
                .and_then(PaneState::chat)
                .and_then(|c| super::super::chat_glue::state_of(c.conversation.activity()))
                .map(str::to_string);
            if let Some(p) = self.panes.get_mut(&id) {
                p.state = state;
            }
            self.invalidate();
        }
        // I pane aperti dei delegati seguono la conversazione viva: si copia solo se è andata avanti.
        let delegate = &self.delegate;
        let mut redraw = false;
        for p in self.panes.values_mut() {
            let Some((parent, run)) = p.chat().and_then(ChatPane::delegate_link) else { continue };
            let Some(conv) = delegate.conversation(parent.0, run) else { continue };
            let state = delegate_pane_state(conv);
            if p.state != state {
                p.state = state;
                redraw = true;
            }
            if let Some(chat) = p.chat_mut()
                && chat.conversation.changes() != conv.changes()
            {
                chat.conversation = conv.clone();
                redraw = true;
            }
        }
        if redraw {
            self.invalidate();
        }
        self.delegate_resume();
    }
}
