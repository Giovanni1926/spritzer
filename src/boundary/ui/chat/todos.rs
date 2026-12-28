//! Cose da fare dell'agente (#251): una riga sopra lo stato, «2 di 5 · Aggiungo i test», che si
//! apre nell'elenco completo. Stile delle righe dei passi ([`super::steps`]). L'elenco sta sopra la
//! riga, che così resta ferma sotto il mouse; oltre [`MAX_ROWS`] voci scorre con la rotella.

use super::queue::shorten;
use super::steps::ROW_H;
use crate::boundary::platform::gfx::{Draw, hex};
use crate::entity::chat::{Conversation, Todo, TodoStatus};
use crate::entity::geom::Rect;
use crate::entity::i18n::fill;
use crate::entity::style::{FONT_BODY, ICON_M, RADIUS_CONTROL, glyph, text_top, tones};
use crate::entity::theme::Theme;

/// Voci mostrate al massimo nell'elenco aperto.
const MAX_ROWS: usize = 8;
/// Inizio del testo dopo l'icona, come nelle righe dei passi.
const INDENT: f32 = 22.0;
const ICON_W: f32 = 14.0;

#[derive(Default)]
pub struct TodoView {
    open: bool,
    /// Prima voce visibile dell'elenco.
    first: usize,
    /// L'elenco tiene in vista la voce corrente, finché non lo si scorre.
    follow: bool,
    area: Rect,
}

/// La riga c'è se l'agente ha un elenco e sta lavorando, o se qualcosa è rimasto da fare.
fn visible(conv: &Conversation) -> bool {
    let todos = conv.todos();
    !todos.is_empty() && (conv.turn_started().is_some() || todos.iter().any(|t| t.status != TodoStatus::Done))
}

/// Voce della riga chiusa: quella in corso, altrimenti la prima da fare, altrimenti l'ultima.
fn current(todos: &[Todo]) -> usize {
    let find = |s: TodoStatus| todos.iter().position(|t| t.status == s);
    find(TodoStatus::Active).or_else(|| find(TodoStatus::Pending)).unwrap_or(todos.len().saturating_sub(1))
}

impl TodoView {
    /// Altezza che servirebbe.
    pub(super) fn wanted(&self, conv: &Conversation) -> f32 {
        if !visible(conv) {
            return 0.0;
        }
        let list = if self.open { conv.todos().len().min(MAX_ROWS) } else { 0 };
        (1 + list) as f32 * ROW_H
    }

    pub(super) fn layout(&mut self, area: Rect, conv: &Conversation) {
        self.area = area;
        // Un elenco nuovo nasce chiuso.
        self.open &= visible(conv);
        let max = conv.todos().len().saturating_sub(self.rows());
        if self.follow {
            self.first = (current(conv.todos()) + 1).saturating_sub(self.rows());
        }
        self.first = self.first.min(max);
    }

    /// Voci dell'elenco che stanno nell'area, sopra la riga. A elenco chiuso nessuna, anche finché
    /// l'area è ancora quella di quando era aperto.
    fn rows(&self) -> usize {
        if !self.open {
            return 0;
        }
        ((self.area.h / ROW_H).round() as usize).saturating_sub(1)
    }

    /// La riga «2 di 5 · …», in fondo alla fascia.
    fn header(&self) -> Rect {
        let a = self.area;
        Rect::new(a.x, a.y + a.h - ROW_H.min(a.h), a.w, ROW_H.min(a.h))
    }

    /// La zona della riga, se il punto è lì.
    pub(super) fn part_at(&self, x: f32, y: f32) -> Option<Rect> {
        let r = self.header();
        r.contains(x, y).then_some(r)
    }

    /// Apre o chiude l'elenco; `false` se la riga non c'è.
    pub(super) fn toggle(&mut self, conv: &Conversation) -> bool {
        if !visible(conv) || self.area.h <= 0.0 {
            return false;
        }
        self.open = !self.open;
        self.follow = true;
        true
    }

    /// Chiude l'elenco; `false` se era già chiuso.
    pub(super) fn close(&mut self) -> bool {
        std::mem::take(&mut self.open)
    }

    /// Rotella: una voce per volta; `false` se l'elenco ci sta tutto.
    pub(super) fn wheel(&mut self, up: bool, conv: &Conversation) -> bool {
        let max = conv.todos().len().saturating_sub(self.rows());
        if self.rows() == 0 || max == 0 {
            return false;
        }
        self.follow = false;
        self.first = if up { self.first.saturating_sub(1) } else { (self.first + 1).min(max) };
        true
    }

    pub(super) fn draw(&self, d: &mut Draw, t: &Theme, conv: &Conversation, hover: bool) {
        let a = self.area;
        if a.h <= 0.0 || !visible(conv) {
            return;
        }
        d.push_clip(a.x, a.y, a.w, a.h);
        let todos = conv.todos();
        let head = self.header();
        if hover {
            d.fill_round(head.x, head.y, head.w, head.h, RADIUS_CONTROL, hex(tones(t).raised));
        }
        let now = current(todos);
        if let Some(item) = todos.get(now) {
            icon(d, t, head, item.status);
            let count = format!("{} · ", fill("{} di {}", &[&(now + 1).to_string(), &todos.len().to_string()]));
            let x = head.x + INDENT;
            let right = head.x + head.w - INDENT;
            let cw = d.r.ui_text_width_as(&count, FONT_BODY, false);
            d.text_as(&count, x, text_top(head.y, head.h), (right - x).max(0.0), head.h, hex(crate::entity::style::secondary(t)), FONT_BODY, false);
            line(d, &item.text, Rect::new(x + cw, head.y, (right - x - cw).max(0.0), head.h), t.fg);
            // La freccia punta in su quando aprire vuol dire salire.
            let arrow = if self.open { glyph::CHEVRON_DOWN_SMALL } else { glyph::CHEVRON_UP };
            d.glyph(arrow, head.x + head.w - 14.0, head.y, 12.0, head.h, 8.0, hex(t.muted));
        }
        for (row, item) in todos.iter().skip(self.first).take(self.rows()).enumerate() {
            let r = Rect::new(a.x, a.y + row as f32 * ROW_H, a.w, ROW_H);
            icon(d, t, r, item.status);
            let color = if item.status == TodoStatus::Done { crate::entity::style::secondary(t) } else { t.fg };
            line(d, &item.text, Rect::new(r.x + INDENT, r.y, (r.w - INDENT).max(0.0), r.h), color);
        }
        d.pop_clip();
    }
}

/// Fatta: spunta; in corso: pallino pieno; da fare: cerchio vuoto.
fn icon(d: &mut Draw, t: &Theme, row: Rect, status: TodoStatus) {
    let (cx, cy) = (row.x + ICON_W / 2.0, row.cy());
    match status {
        TodoStatus::Done => d.glyph(glyph::CHECK_MARK, row.x, row.y, ICON_W, row.h, ICON_M, hex(t.ok)),
        TodoStatus::Active => d.ellipse(cx, cy, 4.0, 4.0, hex(t.accent), None),
        TodoStatus::Pending => d.ellipse(cx, cy, 4.0, 4.0, hex(t.muted), Some(1.0)),
    }
}

/// Testo di una voce su una riga, accorciato con «…».
fn line(d: &mut Draw, text: &str, r: Rect, color: u32) {
    let first = text.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("");
    let shown = shorten(first, r.w, |s| d.r.ui_text_width_as(s, FONT_BODY, false));
    d.text_as(&shown, r.x, text_top(r.y, r.h), r.w + 2.0, r.h, hex(color), FONT_BODY, false);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::chat::{ChatEvent, Recorded, TurnEnd, UserMessage};

    fn todo(text: &str, status: TodoStatus) -> Todo {
        Todo { text: text.into(), status }
    }

    fn conv(statuses: &[TodoStatus]) -> Conversation {
        let mut c = Conversation::default();
        c.send(UserMessage::text("vai"), 1);
        let items = statuses.iter().enumerate().map(|(i, s)| todo(&format!("voce {i}"), *s)).collect();
        c.apply(ChatEvent::Todos { items }, 2);
        c
    }

    fn end(c: &mut Conversation) {
        c.apply(ChatEvent::TurnEnded { end: TurnEnd::Completed }, 3);
    }

    #[test]
    fn la_riga_resta_solo_se_serve() {
        use TodoStatus::{Active, Done, Pending};
        let v = TodoView::default();
        assert_eq!(v.wanted(&Conversation::default()), 0.0, "senza elenco non compare");
        let mut c = conv(&[Done, Done]);
        assert_eq!(v.wanted(&c), ROW_H, "mentre lavora c'è anche se è tutto fatto");
        end(&mut c);
        assert_eq!(v.wanted(&c), 0.0);
        let mut c = conv(&[Done, Active, Pending]);
        end(&mut c);
        assert_eq!(v.wanted(&c), ROW_H, "qualcosa è rimasto da fare");
    }

    #[test]
    fn la_registrazione_lascia_un_elenco_a_meta() {
        let file = include_str!("../../../../tests/fixtures/chat/cose-da-fare.jsonl");
        let events = file.lines().map(|l| serde_json::from_str::<Recorded>(l).expect("riga valida"));
        let (c, _) = Conversation::restore(events);
        assert_eq!((current(c.todos()), c.todos().len()), (2, 5));
        assert_eq!(TodoView::default().wanted(&c), ROW_H);
    }

    #[test]
    fn voce_corrente() {
        use TodoStatus::{Active, Done, Pending};
        let list = |s: &[TodoStatus]| s.iter().map(|s| todo("x", *s)).collect::<Vec<_>>();
        assert_eq!(current(&list(&[Done, Pending, Active])), 2);
        assert_eq!(current(&list(&[Done, Pending, Pending])), 1);
        assert_eq!(current(&list(&[Done, Done])), 1);
        assert_eq!(current(&[]), 0);
    }

    #[test]
    fn apertura_e_scorrimento() {
        let mut statuses = [TodoStatus::Done; 12];
        statuses[10] = TodoStatus::Active;
        let c = conv(&statuses);
        let mut v = TodoView::default();
        assert!(!v.toggle(&c), "senza disposizione non c'è riga");
        v.layout(Rect::new(0.0, 0.0, 400.0, ROW_H), &c);
        assert!(v.toggle(&c) && v.open);
        assert_eq!(v.wanted(&c), (MAX_ROWS + 1) as f32 * ROW_H);
        let area = Rect::new(0.0, 100.0, 400.0, v.wanted(&c));
        v.layout(area, &c);
        assert_eq!((v.rows(), v.first), (MAX_ROWS, 3), "la voce in corso è in vista");
        assert_eq!(v.part_at(10.0, area.y + area.h - 1.0), Some(v.header()));
        assert_eq!(v.part_at(10.0, area.y + 1.0), None, "le voci non si cliccano");
        assert!(v.wheel(false, &c) && v.wheel(false, &c));
        assert_eq!(v.first, 4, "non oltre l'ultima");
        assert!(v.wheel(true, &c));
        v.layout(area, &c);
        assert_eq!(v.first, 3, "dopo la rotella resta dov'è");
        assert!(v.close() && !v.close());
        assert_eq!(v.rows(), 0, "nessuna voce prima ancora della disposizione");
        assert!(!v.wheel(false, &c) && !v.wheel(true, &c));
        assert_eq!(v.wanted(&c), ROW_H);
        assert!(!v.wheel(false, &c));
    }

    #[test]
    fn un_elenco_finito_sparisce_al_messaggio_dopo() {
        let mut c = conv(&[TodoStatus::Done]);
        end(&mut c);
        c.send(UserMessage::text("altro"), 4);
        assert!(c.todos().is_empty());
        let mut c = conv(&[TodoStatus::Pending]);
        end(&mut c);
        c.send(UserMessage::text("altro"), 4);
        assert_eq!(c.todos().len(), 1);
    }
}
