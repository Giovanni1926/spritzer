//! Mouse nella parte bassa della conversazione: che cosa c'è sotto il puntatore e che cosa si
//! evidenzia. Le azioni le esegue `src/control/app/chat_input_glue.rs`.
//!
//! Gli strumenti del campo (#248, #249, #252) aggiungono qui le loro voci di [`Part`].

use super::View;
use super::agents::AgentsPart;
use super::attach::attach_rect;
use super::cards::Act;
use super::composer::{Button, button_rect, monk_rect};
use super::monk::Press;
use super::new_chat::Target;
use super::popup::Hit;
use super::queue::RowPart;
use super::spell_card::Hit as SpellHit;
use crate::entity::chat::Conversation;
use crate::entity::chat::monk::{ChoiceAct, MonkAction, NoteAct};
use crate::entity::chat::options::Setting;
use crate::entity::geom::Rect;

/// Scorrimento del testo per uno scatto della rotella.
const WHEEL: f32 = 36.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// Testo del campo.
    Text,
    /// Pulsante del campo.
    Button(Button),
    /// Monaco di SmallMonk: apre o chiude il riquadro (#270).
    Monk,
    /// Tasto «Pulisci» o «Analizza la prosa» in cima al riquadro.
    MonkAction(MonkAction),
    /// Area di riepilogo, note e costo del riquadro: scorre, il click non fa altro.
    MonkResults,
    /// Nota dell'analisi della prosa, per posizione, e che cosa se ne preme (#275).
    MonkNote(usize, NoteAct),
    /// Scelta di «Pulisci» fra più candidati, per posizione, e che cosa se ne preme.
    MonkChoice(usize, ChoiceAct),
    /// Scheda dell'ortografia (#277): forma proposta, «Ignora», «Aggiungi al dizionario».
    SpellCard(SpellHit),
    /// Tendina sotto il campo (#249).
    Option(Setting),
    /// Messaggio in coda, per posizione.
    Queue(usize, RowPart),
    /// Punto della schermata «Nuova conversazione» (#253).
    Start(Target),
    /// Pulsante od opzione della scheda.
    Card(Act),
    /// Graffetta.
    Attach,
    /// «x» di un allegato, per posizione.
    Unattach(usize),
    /// Menu `/` e `@` o proposta del terminale.
    Menu(Hit),
    /// Riga delle cose da fare.
    Todos,
    /// Riga o voce degli agenti richiamati (#290).
    Agents(AgentsPart),
}

impl View {
    /// Parte sotto il punto, con la sua zona. Un pulsante spento non conta.
    pub fn part_at(&self, x: f32, y: f32, conv: &Conversation) -> Option<(Part, Rect)> {
        let p = &self.parts;
        // Il menu sta sopra tutto il resto.
        if let Some((hit, r)) = self.menu.hit(x, y) {
            return Some((Part::Menu(hit), r));
        }
        if let Some((hit, r)) = self.spell_card.hit(x, y) {
            return Some((Part::SpellCard(hit), r));
        }
        let attach = attach_rect(p.tools);
        if attach.contains(x, y) {
            return Some((Part::Attach, attach));
        }
        if self.composer.strip_h() > 0.0
            && let Some((i, r)) = self.composer.attached.close_at(p.composer, x, y)
        {
            return Some((Part::Unattach(i), r));
        }
        let button = button_rect(p.tools);
        if button.contains(x, y) {
            let (b, enabled) = self.composer.button(conv);
            return enabled.then_some((Part::Button(b), button));
        }
        let monk = monk_rect(p.tools);
        if monk.contains(x, y) {
            // Mentre si riscrive un messaggio in coda il riquadro si apre da un altro messaggio.
            return self.composer.editing().is_none().then_some((Part::Monk, monk));
        }
        if let Some((setting, r)) = self.options.at(x, y) {
            return Some((Part::Option(setting), r));
        }
        if let Some((target, r)) = self.start.at(x, y) {
            return Some((Part::Start(target), r));
        }
        if p.monk_header.h > 0.0 {
            for (i, action) in MonkAction::ALL.into_iter().enumerate() {
                let r = self.monk_buttons[i];
                if r.contains(x, y) {
                    return Some((Part::MonkAction(action), r));
                }
            }
            if p.monk_header.contains(x, y) {
                return Some((Part::MonkResults, p.monk_header));
            }
        }
        if p.monk_results.h > 0.0 && p.monk_results.contains(x, y) {
            return Some(match self.monk_results.hit(p.monk_results, self.monk.scroll(), x, y) {
                Some((Press::Note(note, act), r)) => (Part::MonkNote(note, act), r),
                Some((Press::Choice(choice, act), r)) => (Part::MonkChoice(choice, act), r),
                None => (Part::MonkResults, p.monk_results),
            });
        }
        if p.composer.contains(x, y) {
            return Some((Part::Text, p.composer));
        }
        if p.card.contains(x, y) {
            return self.cards.act_at(x, y).map(|(act, r)| (Part::Card(act), r));
        }
        if let Some(r) = self.todos.part_at(x, y) {
            return Some((Part::Todos, r));
        }
        if let Some((part, r)) = self.agents.part_at(x, y) {
            return Some((Part::Agents(part), r));
        }
        self.queue.part_at(x, y, conv).map(|(i, part, r)| (Part::Queue(i, part), r))
    }

    /// Aggiorna la parte evidenziata; `true` se va ridisegnato.
    pub fn set_hover(&mut self, part: Option<Part>) -> bool {
        self.start.set_hover(match part {
            Some(Part::Start(t)) => Some(t),
            _ => None,
        });
        std::mem::replace(&mut self.hover, part) != part
    }

    /// Rotella sulla scheda, sulla coda, sulle cose da fare, sugli agenti o sul testo del campo; `false` se deve
    /// scorrere il registro.
    pub fn wheel_input(&mut self, x: f32, y: f32, delta: i32, conv: &Conversation) -> bool {
        if self.menu.wheel(x, y, delta < 0) {
            true
        } else if self.start.contains(x, y) {
            // Anche a fine corsa la rotella è sua: sotto non c'è il registro.
            self.start.scroll_by(delta);
            true
        } else if self.parts.card.contains(x, y) {
            self.cards.scroll_by(-(delta as f32) / 120.0 * WHEEL)
        } else if self.parts.monk_results.h > 0.0 && self.parts.monk_results.contains(x, y) {
            let max = self.monk_results.max_scroll(self.parts.monk_results.h);
            self.monk.scroll_by(-(delta as f32) / 120.0 * WHEEL, max);
            true
        } else if self.parts.composer.contains(x, y) {
            self.composer.wheel(-(delta as f32) / 120.0 * WHEEL)
        } else if self.parts.todos.contains(x, y) {
            self.todos.wheel(delta > 0, conv)
        } else if self.parts.agents.contains(x, y) {
            self.agents.wheel(delta > 0)
        } else {
            self.parts.queue.contains(x, y) && self.queue.wheel(delta > 0, conv)
        }
    }

    /// Tasto premuto sul testo del campo.
    pub fn press_text(&mut self, x: f32, y: f32, clicks: u32, extend: bool) {
        self.composer.press(x, y, clicks, extend);
    }

    /// Selezione con il mouse nel campo: `None` se non è in corso, altrimenti se il testo deve
    /// continuare a scorrere con il mouse fermo oltre il bordo.
    pub fn drag_text(&mut self, x: f32, y: f32) -> Option<bool> {
        self.composer.dragging.then(|| self.composer.drag(x, y))
    }

    pub fn end_drag(&mut self) {
        self.composer.dragging = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::boundary::platform::gfx::Renderer;
    use crate::entity::chat::UserMessage;
    use crate::entity::chat::monk::{MonkNote, NoteTone};
    use crate::entity::i18n::Lang;
    use crate::entity::prompt::choice::{Choice, Place, Report};
    use crate::entity::prompt::clean::{self, Outcome};
    use crate::entity::prompt::resolve::Candidate;

    #[test]
    fn parti_sotto_il_mouse() {
        let r = Renderer::new(96.0, "Consolas", 11.0).unwrap();
        let mut conv = Conversation::default();
        let mut v = View::default();
        let body = Rect::new(0.0, 0.0, 740.0, 600.0);
        v.layout(&r, body, &conv, None);
        let c = v.parts().composer;
        let button = (c.x + c.w - 20.0, c.y + c.h - 15.0);
        let at = |v: &View, conv: &Conversation, (x, y): (f32, f32)| v.part_at(x, y, conv).map(|(p, _)| p);
        assert_eq!(at(&v, &conv, (c.x + 20.0, c.y + 15.0)), Some(Part::Text));
        assert_eq!(at(&v, &conv, button), None, "niente da mandare");
        let t = v.parts().tools;
        let monk = monk_rect(t);
        let mid = (monk.x + monk.w / 2.0, monk.y + monk.h / 2.0);
        assert!(monk.x + monk.w < button_rect(t).x);
        assert_eq!(at(&v, &conv, mid), Some(Part::Monk), "anche a campo vuoto");
        v.composer.start_edit("u1", "in coda");
        assert_eq!(at(&v, &conv, mid), None, "nel campo c'è il messaggio in coda");
        v.composer.end_edit();
        // Riquadro aperto: i tasti in cima e l'area di riepilogo hanno la loro zona.
        v.monk.open();
        v.layout(&r, body, &conv, None);
        let b = v.monk_buttons[0];
        assert!(b.w > 0.0);
        assert_eq!(at(&v, &conv, (b.x + b.w / 2.0, b.y + b.h / 2.0)), Some(Part::MonkAction(MonkAction::Clean)));
        let res = v.parts().monk_results;
        assert_eq!(at(&v, &conv, (res.x + 10.0, res.y + 10.0)), Some(Part::MonkResults));
        // Una nota con la sua frase: l'inizio dell'area è suo.
        v.monk.set_notes(vec![MonkNote {
            title: "Verbo vago".into(),
            tone: NoteTone::Advice,
            quotes: vec!["Ottimizza".into()],
            message: "Quale aspetto?".into(),
            fix: None,
            link: None,
        }]);
        v.layout(&r, body, &conv, None);
        let res = v.parts().monk_results;
        assert_eq!(at(&v, &conv, (res.x + 30.0, res.y + 12.0)), Some(Part::MonkNote(0, NoteAct::Go(0))));
        assert_eq!(at(&v, &conv, (res.x + res.w - 2.0, res.y + 12.0)), Some(Part::MonkResults), "la barra non è della nota");
        // Una scelta fra due file: i candidati stanno sotto il suo titolo, uno per riga.
        let cite = clean::cites("sistema keys.rs", &[]).remove(0);
        let place = |p: &str| Place { candidate: Candidate::file(p), shown: p.into(), path: p.into() };
        let ask = Outcome::Ask(Choice::new(cite.clone(), vec![place("a/keys.rs"), place("b/keys.rs")], None));
        v.monk.set_notes(Vec::new());
        v.monk.set_cleaned(Report::new(Lang::It, Default::default(), vec![(cite, ask)], |s| s.to_string()), None);
        v.layout(&r, body, &conv, None);
        let res = v.parts().monk_results;
        let seen = |y: f32| at(&v, &conv, (res.x + 30.0, res.y + y));
        assert_eq!(seen(16.0), Some(Part::MonkResults), "il titolo");
        assert_eq!(seen(36.0), Some(Part::MonkChoice(0, ChoiceAct::Pick(0))));
        assert_eq!(seen(58.0), Some(Part::MonkChoice(0, ChoiceAct::Pick(1))));
        assert_eq!(seen(88.0), Some(Part::MonkChoice(0, ChoiceAct::Leave)));
        v.monk.close();
        v.layout(&r, body, &conv, None);
        assert_eq!(at(&v, &conv, (c.x + 20.0, 100.0)), None, "registro");
        conv.send(UserMessage::text("uno"), 1);
        assert_eq!(at(&v, &conv, button), Some(Part::Button(Button::Stop)));
        conv.send(UserMessage::text("due"), 2);
        v.layout(&r, body, &conv, None);
        let q = v.parts().queue;
        assert_eq!(at(&v, &conv, (q.x + 10.0, q.y + 5.0)), Some(Part::Queue(0, RowPart::Text)));
        assert!(v.set_hover(Some(Part::Text)) && !v.set_hover(Some(Part::Text)));
        assert_eq!(v.drag_text(0.0, 0.0), None);
        v.press_text(c.x + 20.0, c.y + 15.0, 1, false);
        assert_eq!(v.drag_text(c.x + 30.0, c.y + 15.0), Some(false));
        v.end_drag();
        assert_eq!(v.drag_text(0.0, 0.0), None);
    }
}
