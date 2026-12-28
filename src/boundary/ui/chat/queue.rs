//! Messaggi che aspettano la fine del turno, fra la riga di stato e il campo: una riga ciascuno, da
//! modificare, togliere o mandare subito. Modello in `src/entity/chat/queue.rs`.

use super::block::file_name;
use crate::boundary::platform::gfx::{Draw, Renderer, hex};
use crate::boundary::ui::scrollbar::{self, Bar};
use crate::entity::chat::{Conversation, Queued, UserMessage};
use crate::entity::geom::Rect;
use crate::entity::i18n::{fill, tr};
use crate::entity::style::{FONT_BODY, ICON_M, RADIUS_CONTROL, glyph, text_top, tones};
use crate::entity::theme::Theme;

/// Altezza di una riga e spazio sotto.
const ROW_H: f32 = 28.0;
const GAP: f32 = 4.0;
pub const STEP: f32 = ROW_H + GAP;
/// Righe visibili al massimo: le altre si raggiungono con la rotella.
const MAX_ROWS: usize = 4;
const PAD_X: f32 = 12.0;
const ICON_W: f32 = 24.0;
/// Sotto questa larghezza «Invia ora» diventa un'icona.
const TEXT_FROM: f32 = 340.0;
/// Caratteri misurati al massimo per l'anteprima.
const PREVIEW: usize = 200;
const BAR_W: f32 = 8.0;

/// Parte di una riga.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowPart {
    /// Il testo, che si comporta come la matita.
    Text,
    SendNow,
    Edit,
    Remove,
}

#[derive(Default)]
pub struct QueueView {
    /// Prima riga visibile.
    first: usize,
    /// Larghezza di «Invia ora».
    now_w: f32,
    area: Rect,
}

/// Prima riga del testo, con «…» se ce ne sono altre.
fn preview(text: &str) -> String {
    let mut lines = text.lines().map(str::trim).filter(|l| !l.is_empty());
    let first = lines.next().unwrap_or("");
    let mut s: String = first.chars().take(PREVIEW).collect();
    if lines.next().is_some() || first.chars().nth(PREVIEW).is_some() {
        s.push('…');
    }
    s
}

/// Testo della riga; un messaggio di sole immagini mostra i nomi. Se un file non c'è più lo dice il
/// registro quando parte: qui si passa a ogni disegno.
fn label(m: &UserMessage) -> String {
    if !m.text.trim().is_empty() || m.attachments.is_empty() {
        return preview(&m.text);
    }
    let names: Vec<&str> = m.attachments.iter().map(|a| file_name(&a.path)).collect();
    fill("Allegati: {}", &[&names.join(", ")])
}

/// `text` accorciato con «…» perché stia in `room`.
pub(super) fn shorten(text: &str, room: f32, measure: impl Fn(&str) -> f32) -> String {
    if measure(text) <= room {
        return text.to_string();
    }
    let chars: Vec<char> = text.chars().collect();
    let cut = |n: usize| format!("{}…", chars[..n].iter().collect::<String>().trim_end());
    let (mut lo, mut hi) = (0, chars.len());
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        if measure(&cut(mid)) <= room { lo = mid } else { hi = mid - 1 }
    }
    cut(lo)
}

/// Altezza che servirebbe per `n` messaggi.
pub fn wanted(n: usize) -> f32 {
    n.min(MAX_ROWS) as f32 * STEP
}

impl QueueView {
    pub(super) fn layout(&mut self, r: &Renderer, area: Rect, conv: &Conversation) {
        self.area = area;
        self.now_w = r.ui_text_width_as(tr("Invia ora"), FONT_BODY, false) + 2.0 * 8.0;
        self.first = self.first.min(conv.queue().len().saturating_sub(self.rows()));
    }

    /// Righe che stanno nell'area.
    fn rows(&self) -> usize {
        (self.area.h / STEP).round() as usize
    }

    fn row(&self, i: usize) -> Rect {
        let a = self.area;
        Rect::new(a.x, a.y + (i - self.first) as f32 * STEP, a.w, ROW_H)
    }

    fn visible<'a>(&self, conv: &'a Conversation) -> impl Iterator<Item = (usize, &'a Queued)> + use<'a> {
        conv.queue().iter().enumerate().skip(self.first).take(self.rows())
    }

    /// Pulsanti della riga `r`, da sinistra.
    fn buttons(&self, r: Rect) -> [(RowPart, Rect); 3] {
        let now_w = if r.w < TEXT_FROM { ICON_W } else { self.now_w };
        let y = r.y + 2.0;
        let h = r.h - 4.0;
        let remove = Rect::new(r.x + r.w - 2.0 - ICON_W, y, ICON_W, h);
        let edit = Rect::new(remove.x - ICON_W, y, ICON_W, h);
        [(RowPart::SendNow, Rect::new(edit.x - now_w, y, now_w, h)), (RowPart::Edit, edit), (RowPart::Remove, remove)]
    }

    /// Riga e parte sotto il punto, con la sua zona.
    pub(super) fn part_at(&self, x: f32, y: f32, conv: &Conversation) -> Option<(usize, RowPart, Rect)> {
        let (i, r) = self.visible(conv).map(|(i, _)| (i, self.row(i))).find(|(_, r)| r.contains(x, y))?;
        let hit = self.buttons(r).into_iter().find(|(_, b)| b.contains(x, y));
        Some(hit.map_or((i, RowPart::Text, r), |(p, b)| (i, p, b)))
    }

    /// Rotella: una riga per volta; `false` se ci stanno tutte.
    pub(super) fn wheel(&mut self, up: bool, conv: &Conversation) -> bool {
        let max = conv.queue().len().saturating_sub(self.rows());
        self.first = if up { self.first.saturating_sub(1) } else { (self.first + 1).min(max) };
        max > 0
    }

    pub(super) fn draw(&self, d: &mut Draw, t: &Theme, conv: &Conversation, hover: Option<(usize, RowPart)>) {
        let a = self.area;
        if a.h <= 0.0 {
            return;
        }
        let o = tones(t);
        for (i, q) in self.visible(conv) {
            let r = self.row(i);
            let editing = conv.editing() == Some(q.message.id.as_str());
            d.fill_round(r.x, r.y, r.w, r.h, RADIUS_CONTROL, hex(o.raised));
            if editing {
                d.outline_round(r.x, r.y, r.w, r.h, RADIUS_CONTROL, hex(t.accent), 1.0);
            }
            let buttons = self.buttons(r);
            for (part, b) in buttons {
                let over = hover == Some((i, part));
                if let Some(bg) = glyph::button_fill(&o, t.fg, glyph::Zone::Raised, over, over && d.primary_down()) {
                    d.fill_round(b.x, b.y, b.w, b.h, RADIUS_CONTROL, hex(bg));
                }
                let color = hex(if over { t.fg } else { t.muted });
                match part {
                    RowPart::SendNow if b.w > ICON_W => d.ui_text_as("Invia ora", b.x + 8.0, text_top(b.y, b.h), b.w, b.h, color, FONT_BODY, false),
                    RowPart::SendNow => d.glyph(glyph::UP, b.x, b.y, b.w, b.h, ICON_M, color),
                    RowPart::Remove => d.glyph(glyph::CANCEL, b.x, b.y, b.w, b.h, ICON_M, color),
                    RowPart::Edit | RowPart::Text => d.glyph(glyph::EDIT, b.x, b.y, b.w, b.h, ICON_M, color),
                }
            }
            let room = (buttons[0].1.x - r.x - PAD_X - 4.0).max(0.0);
            let text = if editing { tr("In modifica nel campo").to_string() } else { label(&q.message) };
            let text = shorten(&text, room, |s| d.r.ui_text_width_as(s, FONT_BODY, false));
            let color = if editing || q.held { crate::entity::style::secondary(t) } else { t.fg };
            d.text_as(&text, r.x + PAD_X, text_top(r.y, r.h), room + 2.0, r.h, hex(color), FONT_BODY, false);
        }
        let extra = conv.queue().len().saturating_sub(self.rows());
        let track = Rect::new(a.x + a.w + 1.0, a.y, BAR_W, a.h - GAP);
        if let Some(bar) = scrollbar::Bar::new(true, track, a.h, extra as f32 * STEP, self.first as f32 * STEP) {
            Bar::draw(&bar, d, t, None);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::chat::Attachment;

    fn conv(n: usize) -> Conversation {
        let mut c = Conversation::default();
        (0..=n).for_each(|i| drop(c.send(UserMessage::text(format!("messaggio {i}")), 1)));
        c
    }

    #[test]
    fn un_messaggio_di_sole_immagini_si_riconosce() {
        let image = |path: &str| Attachment { path: path.into(), mime: "image/png".into() };
        let m = UserMessage { attachments: vec![image("C:\\manca-davvero\\a.png"), image("image.png")], ..UserMessage::text("") };
        assert!(label(&m).ends_with("a.png, image.png"), "{}", label(&m));
        assert_eq!(label(&UserMessage { text: "guarda".into(), ..m }), "guarda");
    }

    #[test]
    fn anteprima_di_una_riga() {
        assert_eq!(preview("\n  ciao \n\n"), "ciao");
        assert_eq!(preview("ciao\na tutti"), "ciao…");
        assert_eq!(preview(&"è".repeat(300)).chars().count(), PREVIEW + 1);
        let m = |s: &str| s.chars().count() as f32;
        assert_eq!(shorten("abcdef", 6.0, m), "abcdef");
        assert_eq!(shorten("ab cdef", 4.0, m), "ab…");
        assert_eq!(shorten("abcdef", 0.0, m), "…");
    }

    #[test]
    fn zone_e_scorrimento() {
        let c = conv(6);
        let mut v = QueueView { first: 0, now_w: 70.0, area: Rect::new(10.0, 100.0, 500.0, wanted(6)) };
        assert_eq!(v.rows(), MAX_ROWS);
        let at = |v: &QueueView, x: f32, y: f32| v.part_at(x, y, &c).map(|(i, p, _)| (i, p));
        assert_eq!(at(&v, 20.0, 105.0), Some((0, RowPart::Text)));
        assert_eq!(at(&v, 500.0, 105.0 + STEP), Some((1, RowPart::Remove)));
        assert_eq!(at(&v, 470.0, 105.0), Some((0, RowPart::Edit)));
        assert_eq!(at(&v, 420.0, 105.0), Some((0, RowPart::SendNow)));
        assert_eq!(at(&v, 20.0, 100.0 + ROW_H + 1.0), None, "fra due righe");
        assert!(v.wheel(false, &c) && v.wheel(false, &c) && v.wheel(false, &c));
        assert_eq!(v.first, 2, "non oltre l'ultimo");
        assert_eq!(at(&v, 20.0, 105.0), Some((2, RowPart::Text)));
        assert!(!v.wheel(true, &conv(2)), "ci stanno tutti");
    }
}
