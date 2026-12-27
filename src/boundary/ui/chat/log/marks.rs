//! Selezione, copia e pulsante «Copia» del registro (#246).
//!
//! Una posizione è (riga, pezzo, scostamento UTF-16): la riga è il primo blocco della
//! conversazione che mostra e i pezzi già scritti non cambiano posto, quindi la selezione regge
//! mentre arriva altro testo. Il testo da copiare viene da [`plain`], che conosce anche le righe mai
//! impaginate.

use super::super::block::{Action, Block};
use super::super::plain::{self, Measure};
use super::find::Find;
use super::{Log, Press};
use crate::boundary::platform::gfx::{Draw, Renderer, hex};
use crate::boundary::ui::chat::column;
use crate::boundary::ui::rich::Paper;
use crate::entity::chat::Conversation;
use crate::entity::chat::items::Item;
use crate::entity::geom::Rect;
use crate::entity::i18n::tr;
use crate::entity::style::{FONT_BODY, RADIUS_CONTROL, tones};
use crate::entity::text::md_view::{byte_at, utf16_len, word_at};
use crate::entity::theme::Theme;

/// Posizione nel registro: (riga, pezzo, scostamento UTF-16). L'ordine è quello di lettura.
pub type Point = (usize, usize, u32);

/// Pulsante «Copia».
const BTN_W: f32 = 56.0;
const BTN_H: f32 = 22.0;
/// Passo minimo e massimo dello scorrimento durante una selezione oltre il bordo.
const AUTO_MIN: f32 = 6.0;
const AUTO_MAX: f32 = 60.0;

#[derive(Default)]
pub struct Marks {
    /// Ancora e testa della selezione; uguali = niente selezionato.
    pub(super) sel: Option<(Point, Point)>,
    pub(super) find: Option<Find>,
    /// Pulsante «Copia» da mostrare: (riga, riquadro).
    pub(super) over: Option<(usize, usize)>,
}

/// Parte di un pezzo dentro l'intervallo `a..b` (già in ordine); `None` se il pezzo ne è fuori.
fn span(first: usize, piece: usize, len: u32, a: Point, b: Point) -> Option<(u32, u32)> {
    if (first, piece) < (a.0, a.1) || (first, piece) > (b.0, b.1) {
        return None;
    }
    let s = if (first, piece) == (a.0, a.1) { a.2.min(len) } else { 0 };
    let e = if (first, piece) == (b.0, b.1) { b.2.min(len) } else { len };
    Some((s, e.max(s)))
}

impl Log {
    /// Intervallo selezionato, in ordine di lettura.
    fn range(&self) -> Option<(Point, Point)> {
        let (a, b) = self.marks.sel?;
        (a != b).then(|| if a <= b { (a, b) } else { (b, a) })
    }

    pub fn has_selection(&self) -> bool {
        self.range().is_some()
    }

    /// Toglie la selezione; `true` se ce n'era una.
    pub fn clear_selection(&mut self) -> bool {
        let had = self.has_selection();
        self.marks.sel = None;
        had
    }

    /// Posizione nel testo più vicina al punto della finestra, anche fuori dal registro.
    pub(super) fn point_at(&self, x: f32, y: f32) -> Option<Point> {
        let y = y.clamp(self.area.y, self.area.y + self.area.h);
        let cy = y - self.area.y + self.track.scroll.pos;
        let slots = self.track.slots();
        let i = slots.partition_point(|s| s.y + s.h < cy).min(slots.len().checked_sub(1)?);
        let s = &slots[i];
        let (ox, oy) = self.origin(s.y);
        let at = s.block.as_ref().and_then(|b| b.doc.hit(x - ox, y - oy));
        let (piece, off) = at.unwrap_or((0, 0));
        Some((s.item.first, piece, off))
    }

    /// Il punto è sul testo (cursore a barra).
    pub fn text_at(&self, x: f32, y: f32) -> bool {
        let Some((first, bx, by)) = self.block_at(x, y) else { return false };
        let Some(b) = self.block(first) else { return false };
        b.doc.pieces.iter().any(|p| {
            let px = p.x - b.doc.rscroll(p.region);
            bx >= px && bx <= px + p.w && by >= p.y && by <= p.y + p.h
        })
    }

    pub(super) fn select_from(&mut self, anchor: Point, x: f32, y: f32) {
        if let Some(head) = self.point_at(x, y) {
            self.marks.sel = Some((anchor, head));
        }
    }

    /// `Shift+click`: estende la selezione; `false` se non ce n'è una.
    pub fn extend_selection(&mut self, x: f32, y: f32) -> bool {
        let Some((a, _)) = self.marks.sel.filter(|_| self.has_selection()) else { return false };
        self.press = Some(Press::Select { anchor: a });
        self.select_from(a, x, y);
        true
    }

    /// Doppio click: seleziona la parola sotto il punto; `false` se lì non c'è testo.
    pub fn select_word(&mut self, x: f32, y: f32) -> bool {
        if !self.text_at(x, y) || self.spot_at(x, y).is_some() {
            return false;
        }
        let Some((first, piece, off)) = self.point_at(x, y) else { return false };
        let Some(text) = self.block(first).and_then(|b| b.doc.pieces.get(piece)).map(|p| &p.text) else { return false };
        let (s, e) = word_at(text, off);
        self.marks.sel = Some(((first, piece, s), (first, piece, e)));
        self.press = None;
        true
    }

    /// Si sta selezionando e il mouse è sopra o sotto il registro: va fatto scorrere.
    pub fn selecting_outside(&self) -> bool {
        matches!(self.press, Some(Press::Select { .. })) && self.mouse.is_some_and(|(_, y)| y < self.area.y || y > self.area.y + self.area.h)
    }

    /// Passo di scorrimento durante una selezione oltre il bordo; `true` se c'è da ridisegnare.
    pub fn autoscroll(&mut self) -> bool {
        let (Some(Press::Select { anchor }), Some((x, y))) = (self.press, self.mouse) else { return false };
        let over = if y < self.area.y { y - self.area.y } else { y - (self.area.y + self.area.h) };
        if over == 0.0 {
            return false;
        }
        self.select_from(anchor, x, y);
        self.scroll_by(over.signum() * over.abs().clamp(AUTO_MIN, AUTO_MAX))
    }

    // ---------- testo ----------

    fn measure<'a>(&self, r: &'a Renderer) -> Option<Measure<'a>> {
        self.key.as_ref().map(|k| Measure { r, width: k.width, zoom: k.zoom })
    }

    /// La riga è mostrata aperta (scelta dell'utente, ricerca o regola del suo genere).
    fn row_open(&self, entries: &[crate::entity::chat::Entry], item: &Item) -> bool {
        let chosen = self.open_rows().get(&item.first).copied();
        plain::openable(entries, item).is_some_and(|default| chosen.unwrap_or(default))
    }

    /// Seleziona tutta la conversazione, anche le righe mai impaginate.
    pub fn select_all(&mut self, r: &Renderer, conv: &Conversation) {
        let entries = conv.entries();
        let items = self.items.list();
        let (Some(m), Some(head), Some(last)) = (self.measure(r), items.first(), items.last()) else { return };
        if last.end > entries.len() {
            return;
        }
        let parts = plain::parts(&m, entries, last, self.row_open(entries, last));
        let end = (last.first, parts.len().saturating_sub(1), parts.last().map_or(0, |p| utf16_len(&p.text)));
        self.marks.sel = Some(((head.first, 0, 0), end));
    }

    /// Testo selezionato: fra i messaggi una riga vuota, fra i passi un a capo.
    pub fn selected_text(&self, r: &Renderer, conv: &Conversation) -> Option<String> {
        let (a, b) = self.range()?;
        let m = self.measure(r)?;
        let entries = conv.entries();
        let items = self.items.list();
        let from = items.partition_point(|i| i.first < a.0);
        let mut out = String::new();
        let mut before: Option<&Item> = None;
        for item in items[from..].iter().take_while(|i| i.first <= b.0 && i.end <= entries.len()) {
            let shown = self.block(item.first);
            for (n, part) in plain::parts(&m, entries, item, self.row_open(entries, item)).iter().enumerate() {
                let len = utf16_len(&part.text);
                // Un nome accorciato a schermo si copia intero.
                let mut b = b;
                if let Some(p) = shown.and_then(|s| s.doc.pieces.get(n))
                    && (b.0, b.1) == (item.first, n)
                    && p.text.ends_with('…')
                    && p.text != part.text
                    && b.2 >= utf16_len(&p.text)
                {
                    b.2 = len;
                }
                let Some((s, e)) = span(item.first, n, len, a, b) else { continue };
                // Agli estremi niente separatori per un pezzo da cui non si prende niente; le righe
                // vuote in mezzo (codice) invece restano.
                let edge = (item.first, n) == (a.0, a.1) || (item.first, n) == (b.0, b.1);
                if s == e && edge {
                    continue;
                }
                if let Some(prev) = before {
                    if prev.first == item.first {
                        out.push_str(part.join);
                    } else {
                        out.push_str(if prev.slim && item.slim { "\n" } else { "\n\n" });
                    }
                }
                before = Some(item);
                out.push_str(&part.text[byte_at(&part.text, s)..byte_at(&part.text, e)]);
            }
        }
        (!out.is_empty()).then_some(out)
    }

    // ---------- pulsante «Copia» ----------

    /// Dove sta il pulsante del riquadro `index` della riga `first`.
    pub(super) fn copy_rect(&self, first: usize, index: usize) -> Option<Rect> {
        let s = &self.track.slots()[self.track.index(first)?];
        let c = s.block.as_ref()?.copies.get(index)?;
        let (ox, oy) = self.origin(s.y);
        let (x, y) = if c.reply {
            (ox + column(self.area).w - BTN_W, oy + c.rect.y - BTN_H / 2.0)
        } else {
            (ox + c.rect.x + c.rect.w - BTN_W - 4.0, oy + c.rect.y + 4.0)
        };
        // Se l'inizio è scorso via il pulsante resta in vista finché c'è il riquadro.
        let y = y.max(self.area.y + 2.0).min(oy + c.rect.y + c.rect.h - BTN_H / 2.0);
        Some(Rect::new(x, y, BTN_W, BTN_H))
    }

    /// Pulsante da mostrare con il mouse in (`x`, `y`).
    pub(super) fn copy_at(&self, x: f32, y: f32) -> Option<(usize, usize)> {
        if let Some((first, i)) = self.marks.over
            && self.area.contains(x, y)
            && self.copy_rect(first, i).is_some_and(|r| r.contains(x, y))
        {
            return Some((first, i));
        }
        let (first, bx, by) = self.block_at(x, y)?;
        let i = self.block(first)?.copies.iter().rposition(|c| c.rect.contains(bx, by))?;
        Some((first, i))
    }

    /// Il pulsante «Copia» sotto il punto.
    pub(super) fn copy_hit(&self, x: f32, y: f32) -> Option<(usize, usize)> {
        let (first, i) = self.marks.over?;
        self.copy_rect(first, i)?.contains(x, y).then_some((first, i))
    }

    pub(super) fn copy_action(&self, (first, i): (usize, usize)) -> Option<Action> {
        Some(Action::Copy(self.block(first)?.copies.get(i)?.text.clone()))
    }

    // ---------- disegno ----------

    /// Occorrenze trovate e selezione di una riga, fra gli sfondi e il testo.
    pub(super) fn draw_marks(&self, paper: &mut Paper, d: &mut Draw, t: &Theme, first: usize, b: &Block, focused: bool) {
        self.draw_found(paper, d, t, first, b);
        let Some((a, z)) = self.range().filter(|(a, z)| (a.0..=z.0).contains(&first)) else { return };
        let fill = hex(t.accent).with_alpha(if focused { 0.32 } else { 0.18 });
        for (i, p) in b.doc.pieces.iter().enumerate() {
            if let Some((s, e)) = span(first, i, utf16_len(&p.text), a, z) {
                paper.mark(d, i, s, e, |d, r| d.fill(r.x, r.y, r.w, r.h, fill));
            }
        }
    }

    pub(super) fn draw_copy(&self, d: &mut Draw, t: &Theme) {
        let Some(r) = self.marks.over.and_then(|(first, i)| self.copy_rect(first, i)) else { return };
        let o = tones(t);
        let hover = self.mouse.is_some_and(|(x, y)| r.contains(x, y));
        d.fill_round(r.x, r.y, r.w, r.h, RADIUS_CONTROL, hex(if hover { o.hover_raised } else { o.raised }));
        d.outline_round(r.x + 0.5, r.y + 0.5, r.w - 1.0, r.h - 1.0, RADIUS_CONTROL, hex(o.border_strong), 1.0);
        let label = tr("Copia");
        let w = d.r.ui_text_width_sized(label, FONT_BODY, false).min(r.w);
        d.ui_text_sized(label, r.x + (r.w - w) / 2.0, r.y, w + 2.0, r.h, hex(t.fg), FONT_BODY, false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::chat::{ChatEvent, Step, StepKind, StepStatus, UserMessage};

    const AREA: Rect = Rect { x: 0.0, y: 0.0, w: 760.0, h: 500.0 };

    fn renderer() -> Renderer {
        Renderer::new(96.0, "Consolas", 11.0).unwrap()
    }

    /// `turns` turni con un passo richiuso, la cui uscita contiene «ago», e una risposta.
    fn chat(turns: usize) -> Conversation {
        let mut c = Conversation::default();
        for n in 0..turns {
            c.send(UserMessage::text(format!("domanda {n}")), 1);
            let id = format!("s{n}");
            c.apply(ChatEvent::Step { step: Step { id: id.clone(), kind: StepKind::Execute, title: "npm test".into(), ..Default::default() } }, 2);
            c.apply(ChatEvent::StepDone { id, status: StepStatus::Done, summary: None, output: Some(format!("paglia ago {n}")), exit_code: Some(0) }, 3);
            c.apply(ChatEvent::Text { item: "m".into(), text: format!("risposta {n}\n\n```\nlet x = {n};\n```\n") }, 4);
            c.apply(ChatEvent::TurnEnded { end: crate::entity::chat::TurnEnd::Completed }, 5);
        }
        c
    }

    fn shown(log: &Log) -> String {
        let texts = log.track.slots().iter().filter_map(|s| s.block.as_ref()).flat_map(|b| b.doc.pieces.iter().map(|p| p.text.as_str()));
        texts.collect::<Vec<_>>().join("|")
    }

    #[test]
    fn a_search_opens_the_rows_that_hide_a_match_and_closes_them_again() {
        let (r, c) = (renderer(), chat(1));
        let mut log = Log::default();
        log.layout(&r, AREA, &c);
        assert!(!shown(&log).contains("ago"));
        log.find("AGO");
        log.layout(&r, AREA, &c);
        assert_eq!(log.find_status(), Some((1, 0)));
        assert!(shown(&log).contains("paglia ago 0"));
        log.find_close();
        log.layout(&r, AREA, &c);
        assert!(log.find_status().is_none() && !shown(&log).contains("ago"));
    }

    /// Ciò che non si legge nel registro (un piano ancora nella scheda, un commento HTML) non si trova
    /// e non finisce nella selezione.
    #[test]
    fn only_what_is_shown_is_found_and_copied() {
        use crate::entity::chat::{PermissionMode, PlanRequest, Reply};
        let (r, mut c) = (renderer(), chat(1));
        let text = "Primo passo\n\n<!-- ago nascosto -->\n\nago in chiaro";
        c.send(UserMessage::text("pianifica"), 6);
        c.apply(ChatEvent::Plan { request: PlanRequest { id: "p".into(), text: text.into() } }, 7);
        let mut log = Log::default();
        log.find("in chiaro");
        log.layout(&r, AREA, &c);
        assert_eq!(log.find_status(), Some((0, 0)), "sta nella scheda");
        log.select_all(&r, &c);
        let copied = log.selected_text(&r, &c).unwrap();
        assert!(copied.contains("pianifica") && !copied.contains("in chiaro"), "{copied}");

        c.answer("p", Reply::Approve { mode: PermissionMode::Ask }, None, 8);
        for (query, count) in [("in chiaro", 1), ("nascosto", 0)] {
            log.find(query);
            log.layout(&r, AREA, &c);
            assert_eq!(log.find_status(), Some((count, 0)), "{query}");
        }
        log.find_close();
        log.layout(&r, AREA, &c);
        log.select_all(&r, &c);
        let copied = log.selected_text(&r, &c).unwrap();
        assert!(copied.contains("ago in chiaro") && !copied.contains("nascosto"), "{copied}");
    }

    #[test]
    fn search_and_select_all_reach_rows_never_laid_out() {
        let (r, c) = (renderer(), chat(1000));
        let mut log = Log::default();
        log.layout(&r, AREA, &c);
        log.find("ago");
        log.layout(&r, AREA, &c);
        assert_eq!(log.find_status().map(|(n, _)| n), Some(1000));
        log.find_goto(500);
        log.layout(&r, AREA, &c);
        assert!(shown(&log).contains("ago 500"));
        log.find_close();
        log.select_all(&r, &c);
        let text = log.selected_text(&r, &c).unwrap();
        assert!(text.starts_with("domanda 0\n\n") && text.ends_with("let x = 999;"), "{}", &text[..40]);
        assert!(text.contains("domanda 321") && !text.contains("```"));
        assert!(log.built < 200, "{}", log.built);
    }

    #[test]
    fn the_selection_holds_while_text_arrives() {
        let r = renderer();
        let mut c = Conversation::default();
        c.send(UserMessage::text("ciao"), 1);
        c.apply(ChatEvent::Text { item: "m".into(), text: "Prima parte".into() }, 2);
        let mut log = Log::default();
        log.layout(&r, AREA, &c);
        log.select_all(&r, &c);
        let before = log.selected_text(&r, &c);
        assert_eq!(before.as_deref(), Some("ciao\n\nPrima parte"));
        c.apply(ChatEvent::Text { item: "m".into(), text: " e seconda".into() }, 3);
        log.layout(&r, AREA, &c);
        assert_eq!(log.selected_text(&r, &c), before);
        assert!(log.clear_selection() && !log.has_selection());
    }

    #[test]
    fn the_copy_button_gives_markdown_or_bare_code() {
        let (r, c) = (renderer(), chat(1));
        let mut log = Log::default();
        log.layout(&r, AREA, &c);
        let first = log.track.slots().last().unwrap().item.first;
        let boxes = &log.block(first).unwrap().copies;
        assert_eq!(boxes.len(), 2);
        assert!(boxes[0].reply && boxes[0].text.contains("```"));
        assert_eq!(boxes[1].text.trim_end(), "let x = 0;");
        let inside = boxes[1].rect;
        let y = log.track.slots().last().unwrap().y;
        let (ox, oy) = log.origin(y);
        log.mouse_move(ox + inside.x + 2.0, oy + inside.y + 2.0);
        let button = log.copy_rect(first, 1).unwrap();
        assert!(log.mouse_down(button.x + 2.0, button.y + 2.0));
        assert!(matches!(log.mouse_up(button.x + 2.0, button.y + 2.0), Some(Action::Copy(t)) if t.trim_end() == "let x = 0;"));
    }

    #[test]
    fn a_span_covers_the_pieces_between_the_ends() {
        let (a, b) = ((2, 1, 3), (5, 0, 4));
        assert_eq!(span(2, 0, 10, a, b), None);
        assert_eq!(span(2, 1, 10, a, b), Some((3, 10)));
        assert_eq!(span(3, 7, 10, a, b), Some((0, 10)));
        assert_eq!(span(5, 0, 2, a, b), Some((0, 2)), "oltre la fine del pezzo");
        assert_eq!(span(5, 1, 10, a, b), None);
    }
}
