//! Schede di una conversazione (permesso, domanda, piano): tasti, click e risposta al motore.
//!
//! Che cosa si vede e quando si può rispondere lo decide la vista (`src/boundary/ui/chat/cards.rs`).
//! Qui si aggiunge ciò che la vista non sa: un tasto tenuto premuto, che da solo risponderebbe anche
//! alle schede successive, non conta; quando la finestra riprende la tastiera, o una conversazione
//! torna a vista, la scheda aspetta di nuovo prima di accettare risposte.
//!
//! Le risposte alle richieste di un delegato (#263) si smistano in [`App::chat_card_settle`].

use super::App;
use super::panes::PaneState;
use crate::boundary::ui::chat::cards::{Act, By, Taken};
use crate::entity::chat::{Conversation, Pending, Reply};
use crate::entity::i18n::tr;
use crate::entity::layout::PaneId;
use std::time::Instant;

/// Tasto premuto e non ancora rilasciato.
#[derive(Default)]
pub(super) struct HeldKey {
    down: Option<u16>,
    repeated: bool,
}

impl HeldKey {
    /// Da chiamare per ogni tasto premuto, anche quando lo ripete la tastiera.
    pub(super) fn press(&mut self, vk: u16) {
        self.repeated = self.down == Some(vk);
        self.down = Some(vk);
    }

    pub(super) fn release(&mut self, vk: u16) {
        if self.down == Some(vk) {
            *self = Self::default();
        }
    }

    /// Il tasto in corso è la ripetizione di uno tenuto premuto.
    fn is_repeat(&self) -> bool {
        self.repeated
    }
}

impl App {
    /// La finestra ha preso o perso la tastiera: i rilasci possono essersi persi, e chi arriva
    /// scrivendo non ha ancora visto le schede.
    pub(super) fn chat_cards_focus(&mut self) {
        self.held_key = HeldKey::default();
        for p in self.panes.values_mut() {
            if let Some(chat) = p.chat_mut() {
                chat.view.cards.rearm();
            }
        }
        // Il tempo riparte dal prossimo disegno.
        self.invalidate();
    }

    /// Le conversazioni fuori vista ricominciano ad aspettare quando si rivedono.
    pub(super) fn chat_cards_hidden(&mut self, shown: &[PaneId]) {
        for (id, p) in &mut self.panes {
            if let Some(chat) = p.chat_mut().filter(|_| !shown.contains(id)) {
                chat.view.cards.rearm();
            }
        }
    }

    /// I tasti vanno a un menu, a una finestra dell'app o alla ricerca, non alla conversazione.
    pub(super) fn keys_elsewhere(&self) -> bool {
        self.menu.is_some()
            || self.search.is_some()
            || self.rename.is_some()
            || self.settings.is_some()
            || self.launcher.is_some()
            || self.shortcuts.is_some()
            || self.import_picker.is_some()
            || self.ws_picker.is_some()
            || self.env.open
            || self.finders_open()
            || self.usage_panel.is_open()
            || self.browser_errors.is_open()
            || self.subs.panel.is_open()
    }

    /// Prima di ogni tasto e click: finché un menu o la ricerca è aperto le schede non contano il
    /// tempo, anche se si apre e si chiude fra due disegni.
    pub(super) fn chat_cards_hold(&mut self) {
        let elsewhere = self.keys_elsewhere();
        for p in self.panes.values_mut() {
            if let Some(chat) = p.chat_mut() {
                chat.view.covered = elsewhere;
                if chat.view.keys_covered() {
                    chat.view.cards.hold();
                }
            }
        }
    }

    /// Un tasto per la scheda; `true` se ha avuto effetto.
    fn chat_card_key(&mut self, id: PaneId, act: Act) -> bool {
        if self.held_key.is_repeat() || self.ime.is_some() {
            return false;
        }
        let elsewhere = self.keys_elsewhere();
        let Some(chat) = self.chat_mut(id) else { return false };
        chat.view.covered = elsewhere;
        let taken = chat.view.card_key(act, &chat.conversation, Instant::now());
        self.chat_card_settle(id, taken)
    }

    /// Click su un pulsante o un'opzione della scheda.
    pub(super) fn chat_card_click(&mut self, id: PaneId, act: Act) {
        let Some(chat) = self.chat_mut(id) else { return };
        let taken = chat.view.cards.press(act, By::Mouse, &chat.conversation, Instant::now());
        self.chat_card_settle(id, taken);
    }

    /// Dà alla conversazione la risposta della scheda, se ce n'è una; `true` se la scheda ha usato
    /// ciò che le è stato dato.
    fn chat_card_settle(&mut self, id: PaneId, taken: Taken) -> bool {
        match taken {
            Taken::No => return false,
            Taken::Kept => self.invalidate(),
            Taken::Decided(d) => {
                let allow_all = d.reply == Reply::AllowAll;
                // La stessa richiesta del delegato vive nella chat delegante e nel suo pane: la
                // risposta si smista alla delega, che chiude entrambe le schede (#263).
                if let Some((parent, run)) = self.delegate_pane_link(id) {
                    self.delegate_card_answer(parent, Some(&run), &d.id, d.reply, d.always);
                } else if allow_all && self.is_mirrored_request(id, &d.id) {
                    // Permesso di un delegato riportato nella chat delegante: «Consenti tutto» vale
                    // per questa conversazione (anche per le sue richieste riportate), mentre la
                    // richiesta corrente la risponde la delega (#263).
                    self.chat_act(id, |c, now| c.allow_all_permissions(now));
                    self.delegate_card_answer(id, None, &d.id, Reply::Allow, None);
                } else if !self.delegate_card_answer(id, None, &d.id, d.reply.clone(), d.always.clone()) {
                    self.chat_act(id, |c, now| c.answer(&d.id, d.reply, d.always, now));
                }
                if allow_all {
                    // Una delega già aperta può avere permessi in attesa: ora passano da soli.
                    self.delegate_sync();
                }
            }
        }
        true
    }

    /// La richiesta `request` è un permesso di un delegato riportato in questa conversazione (#263)?
    fn is_mirrored_request(&self, id: PaneId, request: &str) -> bool {
        self.panes
            .get(&id)
            .and_then(PaneState::chat)
            .is_some_and(|chat| mirrored_permission(&chat.conversation, request))
    }

    /// Carattere scritto con il focus su una conversazione: una cifra può rispondere alla scheda,
    /// altrimenti va nel campo.
    pub(super) fn chat_card_char(&mut self, c: char) -> bool {
        let id = self.tabs[self.active].layout.focus;
        let act = self.panes.get(&id).and_then(PaneState::chat).and_then(|chat| chat.view.cards.digit(c));
        act.is_some_and(|act| self.chat_card_key(id, act))
    }

    /// `Invio` con una scheda aperta: manda il testo del campo come risposta o, a campo vuoto,
    /// conferma la domanda. `now` = `Ctrl+Invio`, che a campo vuoto manda il primo messaggio in coda
    /// anche con una scheda; `Invio` da solo no, perché chiuderebbe la richiesta. `false` se `Invio`
    /// deve fare ciò che fa di solito.
    pub(super) fn chat_card_enter(&mut self, id: PaneId, now: bool) -> bool {
        // La ripetizione di un Invio che ha già risposto non deve mandare avanti altro.
        let repeat = self.held_key.is_repeat();
        let Some(chat) = self.chat_mut(id) else { return false };
        if !chat.view.cards.is_visible() {
            return false;
        }
        if repeat {
            return true;
        }
        if chat.view.composer.is_empty() {
            return self.chat_card_key(id, Act::Next) || !now;
        }
        // Solo allegati, o solo spazi: non è una risposta.
        let taken = chat.view.card_say(&chat.conversation, Instant::now());
        if taken != Taken::No && !chat.view.composer.is_empty() {
            self.status_msg = tr("La risposta non può portare immagini: restano nel campo.").to_string();
        }
        self.chat_card_settle(id, taken)
    }

    /// `Esc` con una scheda aperta e il campo vuoto: rifiuta. Nel primo mezzo secondo non fa nulla:
    /// interrompere l'agente chiuderebbe una scheda appena comparsa. `false` se `Esc` deve fare ciò
    /// che fa di solito.
    pub(super) fn chat_card_escape(&mut self, id: PaneId) -> bool {
        if self.held_key.is_repeat() {
            return true;
        }
        let Some(chat) = self.chat_mut(id) else { return false };
        if !chat.view.cards.is_visible() || !chat.view.composer.is_empty() {
            return false;
        }
        self.chat_card_key(id, Act::Deny);
        true
    }

    /// `PgSu` e `PgGiù` scorrono la scheda, se non ci sta tutta.
    pub(super) fn chat_card_page(&mut self, id: PaneId, up: bool) -> bool {
        self.chat_mut(id).is_some_and(|c| c.view.cards.scroll_page(up))
    }

    /// Rotella di lato sulla scheda; `true` se il punto è suo.
    pub(super) fn chat_card_side_wheel(&mut self, x: f32, y: f32, dx: f32) -> bool {
        let Some(id) = self.shown().pane_at(self.pane_area(), super::GAP, x, y) else { return false };
        let used = self.chat_mut(id).is_some_and(|c| c.view.cards.scroll_side(x, y, dx));
        if used {
            self.invalidate();
        }
        used
    }
}

/// La richiesta è un permesso di un delegato riportato in questa conversazione (#263)?
fn mirrored_permission(conv: &Conversation, request: &str) -> bool {
    matches!(conv.pending().iter().find(|p| p.id() == request), Some(Pending::Permission(r)) if r.delegate.is_some())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::chat::{ChatCommand, ChatEvent, PermissionKind, PermissionMode, PermissionRequest, UserMessage};

    #[test]
    fn a_held_key_counts_once() {
        let mut k = HeldKey::default();
        k.press(0x31);
        assert!(!k.is_repeat());
        k.press(0x31);
        assert!(k.is_repeat(), "ripetuto dalla tastiera");
        k.release(0x10);
        k.press(0x31);
        assert!(k.is_repeat(), "rilasciato un altro tasto");
        k.release(0x31);
        k.press(0x31);
        assert!(!k.is_repeat(), "premuto di nuovo");
        k.press(0x32);
        assert!(!k.is_repeat());
    }

    #[test]
    fn consenti_tutto_imposta_lo_stato_e_risponde_consenti() {
        let mut c = Conversation::new(PermissionMode::Ask);
        c.send(UserMessage::text("vai"), 0);
        c.apply(
            ChatEvent::Permission {
                request: PermissionRequest {
                    id: "p1".into(),
                    what: PermissionKind::Command { command: "npm test".into() },
                    cwd: Some("C:\\p".into()),
                    ..Default::default()
                },
            },
            1,
        );
        let out = c.answer("p1", Reply::AllowAll, None, 2);
        assert!(c.allow_all());
        assert_eq!(out.commands, [ChatCommand::Answer { id: "p1".into(), reply: Reply::Allow }]);
        assert!(c.pending().is_empty());
        assert!(c.rules().is_empty());
    }

    #[test]
    fn un_permesso_rispecchiato_del_delegato_si_riconosce() {
        let mut c = Conversation::new(PermissionMode::Ask);
        let request = |id: &str, delegate: Option<&str>| PermissionRequest {
            id: id.into(),
            what: PermissionKind::Command { command: "cargo test".into() },
            cwd: Some("C:\\p".into()),
            asker: delegate.map(|_| "documentatore (GitHub Copilot)".into()),
            delegate: delegate.map(str::to_string),
            ..Default::default()
        };
        c.set_mirrored("delegate-", vec![Pending::Permission(request("delegate-d1-p1", Some("d1")))]);
        assert!(mirrored_permission(&c, "delegate-d1-p1"));
        assert!(!mirrored_permission(&c, "assente"));
        // Con «Consenti tutto» la richiesta rispecchiata resta alla delega, che la smista.
        c.allow_all_permissions(1);
        assert!(mirrored_permission(&c, "delegate-d1-p1"));
        assert_eq!(c.pending().len(), 1);
        let own = ChatEvent::Permission { request: request("own", None) };
        let out = c.apply(own, 2);
        assert_eq!(out.commands, [ChatCommand::Answer { id: "own".into(), reply: Reply::Allow }]);
    }
}
