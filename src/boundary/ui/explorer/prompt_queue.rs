//! Pannello della coda di invio nella finestra del prompt (#180): i prompt che aspettano la fine
//! del turno, con i pulsanti per riordinarli, toglierli e mandarli subito. Sta sopra la barra delle
//! azioni e compare solo se c'è qualcosa in coda.
//!
//! Il contenuto ([`QueueShown`]) lo prepara il control (`src/control/app/prompt_queue_glue.rs`), a
//! cui tornano le azioni. Disposizione, click e rotella sono qui e si provano senza disegnare
//! ([`QueuePanel::arrange`]).

use super::Explorer;
use super::prompt_view::PromptOut;
use crate::boundary::platform::gfx::{Draw, hex};
use crate::boundary::ui::widgets::{self, Style};
use crate::entity::i18n::{fill, tr};
use crate::entity::layout::{PaneId, Rect};
use crate::entity::style::glyph::{self, Size, Zone};
use crate::entity::style::{self, tones};
use crate::entity::theme::Theme;
use std::time::{Duration, Instant};

const PAD: f32 = 12.0;
const HEAD_H: f32 = 30.0;
const ROW_H: f32 = 28.0;
const BTN_H: f32 = 24.0;
const ICON_W: f32 = 26.0;
const GAP: f32 = 4.0;
/// Righe a vista: oltre si scorre.
const MAX_ROWS: usize = 4;
/// Altezza lasciata a «Prima» e «Dopo».
const KEEP: f32 = 80.0;
/// Dopo «Invia ora» e «Togli» la riga seguente sale sotto il mouse: un doppio click non deve
/// agire anche su quella.
const SETTLE: Duration = Duration::from_millis(500);
/// Caratteri di una voce nella riga e nel tooltip.
const LABEL_CHARS: usize = 200;
const TIP_CHARS: usize = 600;

/// Azione chiesta dal pannello, con l'id della voce.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QueueAction {
    Up(u64),
    Down(u64),
    SendNow(u64),
    Remove(u64),
    /// Fa ripartire una coda ferma.
    Resume,
}

/// Una voce: prima parte del testo su una riga e, per il tooltip, com'è scritta.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Row {
    id: u64,
    label: String,
    tip: String,
}

/// Coda mostrata nel pannello.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QueueShown {
    pane: PaneId,
    /// Nome del pane di destinazione.
    name: String,
    /// L'agente è uscito: le voci non partono.
    stopped: bool,
    rows: Vec<Row>,
}

impl QueueShown {
    /// `None` senza voci: il pannello non compare.
    pub fn new<'a>(pane: PaneId, name: String, stopped: bool, entries: impl Iterator<Item = (u64, &'a str)>) -> Option<Self> {
        let rows: Vec<Row> = entries.map(|(id, text)| Row { id, label: one_line(text, LABEL_CHARS), tip: cut(text.trim(), TIP_CHARS) }).collect();
        (!rows.is_empty()).then_some(Self { pane, name, stopped, rows })
    }
}

/// I primi `max` caratteri, con «…» se manca qualcosa.
fn cut(text: &str, max: usize) -> String {
    match text.char_indices().nth(max) {
        Some((i, _)) => format!("{}…", text[..i].trim_end()),
        None => text.to_string(),
    }
}

/// Testo su una riga, lungo al più `max` caratteri.
fn one_line(text: &str, max: usize) -> String {
    let mut out = String::new();
    let mut n = 0;
    for word in text.split_whitespace() {
        if n > 0 {
            out.push(' ');
        }
        out.push_str(word);
        n += word.chars().count() + 1;
        if n > max + 1 {
            break;
        }
    }
    cut(&out, max)
}

/// Stato del pannello.
#[derive(Default)]
pub(super) struct QueuePanel {
    shown: Option<QueueShown>,
    rect: Rect,
    scroll: f32,
    max_scroll: f32,
    /// Righe a vista (indice della voce) e pulsanti dell'ultimo disegno.
    lines: Vec<(usize, Rect)>,
    hits: Vec<(QueueAction, Rect)>,
    /// Fino a quando si ignorano i click (vedi [`SETTLE`]).
    quiet: Option<Instant>,
}

impl QueuePanel {
    /// Coda da mostrare; true se è cambiata (serve ridisegnare).
    fn set(&mut self, shown: Option<QueueShown>) -> bool {
        if self.shown == shown {
            return false;
        }
        if self.shown.as_ref().map(|s| s.pane) != shown.as_ref().map(|s| s.pane) {
            self.scroll = 0.0;
        }
        // I pulsanti disegnati sono della coda di prima.
        self.hits.clear();
        self.lines.clear();
        self.shown = shown;
        true
    }

    /// Altezza nella finestra con `avail` disponibili: le righe a vista diminuiscono, ma una resta
    /// finché c'è posto.
    pub(super) fn height(&self, avail: f32) -> f32 {
        let rows = self.shown.as_ref().map_or(0, |s| s.rows.len()).min(MAX_ROWS);
        let fit = ((avail - KEEP - HEAD_H - GAP) / ROW_H).floor().max(0.0) as usize;
        match rows.min(fit) {
            0 => 0.0,
            n => HEAD_H + n as f32 * ROW_H + GAP,
        }
    }

    /// Dispone righe e pulsanti dentro `r`; `send_w` e `resume_w` sono larghi quanto le etichette.
    fn arrange(&mut self, r: Rect, send_w: f32, resume_w: f32) {
        self.rect = r;
        self.lines.clear();
        self.hits.clear();
        let Some(s) = self.shown.as_ref().filter(|_| r.h > 0.0) else { return };
        let body = Rect::new(r.x, r.y + HEAD_H, r.w, (r.h - HEAD_H - GAP).max(0.0));
        self.max_scroll = (s.rows.len() as f32 * ROW_H - body.h).max(0.0);
        self.scroll = self.scroll.clamp(0.0, self.max_scroll);
        // Si mostrano righe intere: nessun pulsante a metà.
        let offset = (self.scroll / ROW_H).round() * ROW_H;
        let right = r.x + r.w - PAD;
        if s.stopped {
            self.hits.push((QueueAction::Resume, Rect::new(right - resume_w, r.y + (HEAD_H - BTN_H) / 2.0, resume_w, BTN_H)));
        }
        let last = s.rows.len() - 1;
        for (i, row) in s.rows.iter().enumerate() {
            let y = body.y + i as f32 * ROW_H - offset;
            if y < body.y - 0.5 || y + ROW_H > body.y + body.h + 0.5 {
                continue;
            }
            let by = y + (ROW_H - BTN_H) / 2.0;
            // Da destra: togli, invia ora, giù, su. Il posto resta anche se il pulsante manca.
            let mut x = right;
            for (action, w, enabled) in [
                (QueueAction::Remove(row.id), ICON_W, true),
                (QueueAction::SendNow(row.id), send_w, !s.stopped),
                (QueueAction::Down(row.id), ICON_W, i < last),
                (QueueAction::Up(row.id), ICON_W, i > 0),
            ] {
                x -= w;
                if enabled {
                    self.hits.push((action, Rect::new(x, by, w, BTN_H)));
                }
                x -= GAP;
            }
            self.lines.push((i, Rect::new(r.x + PAD, y, (x - r.x - PAD).max(0.0), ROW_H)));
        }
    }

    pub(super) fn contains(&self, x: f32, y: f32) -> bool {
        self.shown.is_some() && self.rect.contains(x, y)
    }

    fn hit_at(&self, x: f32, y: f32) -> Option<(usize, QueueAction, Rect)> {
        self.hits.iter().enumerate().find(|(_, (_, r))| r.contains(x, y)).map(|(i, (a, r))| (i, *a, *r))
    }

    /// Click nel pannello (consumato anche fuori dai pulsanti); `None` se il punto è altrove.
    pub(super) fn click(&mut self, x: f32, y: f32) -> Option<Vec<PromptOut>> {
        self.click_at(x, y, Instant::now())
    }

    fn click_at(&mut self, x: f32, y: f32, now: Instant) -> Option<Vec<PromptOut>> {
        if !self.contains(x, y) {
            return None;
        }
        let pane = self.shown.as_ref()?.pane;
        let Some((_, action, _)) = self.hit_at(x, y) else { return Some(Vec::new()) };
        if self.quiet.is_some_and(|q| now < q) {
            return Some(Vec::new());
        }
        self.quiet = matches!(action, QueueAction::SendNow(_) | QueueAction::Remove(_)).then(|| now + SETTLE);
        Some(vec![PromptOut::Queue(pane, action)])
    }

    /// Chiave del pulsante sotto il punto, distinta da quelle degli altri pulsanti della finestra.
    pub(super) fn hover_key(&self, x: f32, y: f32) -> Option<u32> {
        self.contains(x, y).then(|| self.hit_at(x, y)).flatten().map(|(i, ..)| 5_000 + i as u32)
    }

    /// Descrizione del pulsante, o il testo della voce.
    pub(super) fn tooltip_at(&self, x: f32, y: f32) -> Option<(Rect, String)> {
        if let Some((_, action, r)) = self.hit_at(x, y) {
            let text = match action {
                QueueAction::Up(_) => "Anticipa nella coda",
                QueueAction::Down(_) => "Posticipa nella coda",
                QueueAction::SendNow(_) => "Invia subito all'agente, senza aspettare la fine del turno",
                QueueAction::Remove(_) => "Togli dalla coda senza inviare",
                QueueAction::Resume => "Manda le voci all'agente che c'è adesso nel pane",
            };
            return Some((r, tr(text).to_string()));
        }
        let (i, r) = self.lines.iter().find(|(_, r)| r.contains(x, y))?;
        Some((*r, self.shown.as_ref()?.rows.get(*i)?.tip.clone()))
    }

    /// Rotella sul pannello; false se il punto è altrove.
    pub(super) fn wheel(&mut self, x: f32, y: f32, delta: i32) -> bool {
        if !self.contains(x, y) {
            return false;
        }
        self.scroll = (self.scroll - (delta as f32 / 120.0) * ROW_H).clamp(0.0, self.max_scroll);
        true
    }

    pub(super) fn draw(&mut self, d: &mut Draw, t: &Theme, r: Rect, hover: Option<(f32, f32)>) {
        let (send, resume) = (tr("Invia ora"), tr("Riprendi"));
        let send_w = (d.r.ui_text_width(send) + 20.0).max(48.0);
        let resume_w = (d.r.ui_text_width(resume) + 20.0).max(48.0);
        self.arrange(r, send_w, resume_w);
        let Some(s) = self.shown.as_ref().filter(|_| r.h > 0.0) else { return };
        let o = tones(t);
        d.fill(r.x, r.y, r.w, r.h, hex(o.chrome));
        d.fill(r.x, r.y, r.w, 1.0, hex(o.border));
        d.push_clip(r.x, r.y + 1.0, r.w, (r.h - 1.0).max(0.0));
        let count = s.rows.len().to_string();
        let (title, why, color) = if s.stopped {
            (fill("Coda ferma per «{}»: {}", &[&s.name, &count]), tr("l'agente è uscito o la sessione è finita"), t.warn)
        } else {
            (fill("In coda per «{}»: {}", &[&s.name, &count]), tr("uno alla fine di ogni turno"), t.muted)
        };
        let room = (r.w - 2.0 * PAD - if s.stopped { resume_w + GAP } else { 0.0 }).max(0.0);
        let ty = style::center_y(r.y, HEAD_H, 18.0);
        let title_w = d.r.ui_text_width_sized(&title, style::FONT_SMALL, true) + 8.0;
        d.push_clip(r.x + PAD, r.y, room, HEAD_H);
        d.ui_text_sized(&title, r.x + PAD, ty, title_w, 20.0, hex(t.fg), style::FONT_SMALL, true);
        let why_w = d.r.ui_text_width(why) + 4.0;
        d.ui_text_sized(why, r.x + PAD + title_w, ty, why_w, 20.0, hex(color), style::FONT_SMALL, false);
        d.pop_clip();
        for (i, lr) in &self.lines {
            let label = format!("{}. {}", i + 1, s.rows[*i].label);
            let w = d.r.ui_text_width(&label) + 4.0;
            d.push_clip(lr.x, lr.y, lr.w, lr.h);
            d.ui_text(&label, lr.x, style::center_y(lr.y, lr.h, 18.0), w, 20.0, hex(if s.stopped { t.muted } else { t.fg }));
            d.pop_clip();
        }
        for (action, br) in &self.hits {
            let hov = hover.is_some_and(|(x, y)| br.contains(x, y));
            let icon = match action {
                QueueAction::Up(_) => glyph::UP,
                QueueAction::Down(_) => glyph::DOWN,
                QueueAction::Remove(_) => glyph::CANCEL,
                QueueAction::SendNow(_) => {
                    widgets::draw_button(d, t, *br, send, Style::Normal, true, hov, false);
                    continue;
                }
                QueueAction::Resume => {
                    widgets::draw_button(d, t, *br, resume, Style::Normal, true, hov, false);
                    continue;
                }
            };
            widgets::icon_button(d, t, *br, icon, Size::Column, Zone::Chrome, hov, hex(if hov { t.fg } else { t.muted }));
        }
        d.pop_clip();
    }
}

impl Explorer {
    /// Coda da mostrare nella finestra del prompt; true se qualche vista è cambiata.
    pub fn set_prompt_queue(&mut self, shown: Option<QueueShown>) -> bool {
        let mut changed = false;
        self.each_prompt_editor_mut(|e| {
            if let Some(p) = e.prompt.as_deref_mut() {
                changed |= p.queue.set(shown.clone());
            }
        });
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::boundary::ui::explorer::prompt_view::{PromptClick, PromptView};

    const PANE: PaneId = PaneId(7);

    fn shown(n: u64, stopped: bool) -> Option<QueueShown> {
        let texts: Vec<(u64, String)> = (1..=n).map(|i| (i, format!("voce {i}\nseconda riga"))).collect();
        QueueShown::new(PANE, "claude".into(), stopped, texts.iter().map(|(i, t)| (*i, t.as_str())))
    }

    fn panel(n: u64, stopped: bool) -> QueuePanel {
        let mut p = QueuePanel::default();
        p.set(shown(n, stopped));
        lay(&mut p);
        p
    }

    fn lay(p: &mut QueuePanel) {
        let h = p.height(600.0);
        p.arrange(Rect::new(0.0, 400.0, 800.0, h), 80.0, 80.0);
    }

    fn at(p: &QueuePanel, action: QueueAction) -> (f32, f32) {
        let (_, r) = p.hits.iter().find(|(a, _)| *a == action).expect("pulsante");
        (r.x + r.w / 2.0, r.y + r.h / 2.0)
    }

    fn has(p: &QueuePanel, action: QueueAction) -> bool {
        p.hits.iter().any(|(a, _)| *a == action)
    }

    #[test]
    fn empty_queue_has_no_panel() {
        assert_eq!(shown(0, false), None);
        let mut p = panel(0, false);
        assert_eq!(p.height(600.0), 0.0);
        assert_eq!(p.click(10.0, 410.0), None);
        assert!(!p.wheel(10.0, 410.0, -120));
        assert!(p.tooltip_at(10.0, 410.0).is_none());
    }

    #[test]
    fn height_shrinks_with_the_window() {
        let p = panel(9, false);
        assert_eq!(p.height(600.0), HEAD_H + 4.0 * ROW_H + GAP);
        assert_eq!(p.height(KEEP + HEAD_H + GAP + ROW_H), HEAD_H + ROW_H + GAP);
        assert_eq!(p.height(KEEP), 0.0);
        assert_eq!(panel(1, false).height(600.0), HEAD_H + ROW_H + GAP);
    }

    #[test]
    fn buttons_follow_position_and_state() {
        let p = panel(3, false);
        assert!(!has(&p, QueueAction::Up(1)) && has(&p, QueueAction::Down(1)));
        assert!(has(&p, QueueAction::Up(2)) && has(&p, QueueAction::Down(2)));
        assert!(has(&p, QueueAction::Up(3)) && !has(&p, QueueAction::Down(3)));
        assert!(has(&p, QueueAction::SendNow(2)) && !has(&p, QueueAction::Resume));
        // Coda ferma: si riordina e si toglie, ma non si invia.
        let p = panel(2, true);
        assert!(has(&p, QueueAction::Resume) && has(&p, QueueAction::Remove(1)) && has(&p, QueueAction::Down(1)));
        assert!(!has(&p, QueueAction::SendNow(1)));
        // I pulsanti non si sovrappongono fra loro né al testo.
        for (i, (_, a)) in p.hits.iter().enumerate() {
            for (_, b) in &p.hits[i + 1..] {
                assert!(a.x + a.w <= b.x || b.x + b.w <= a.x || a.y + a.h <= b.y || b.y + b.h <= a.y);
            }
            assert!(p.lines.iter().all(|(_, l)| l.x + l.w <= a.x || !l.contains(a.x, a.y)));
        }
    }

    #[test]
    fn click_names_pane_and_entry() {
        let mut p = panel(3, false);
        let (x, y) = at(&p, QueueAction::Up(2));
        assert_eq!(p.click(x, y), Some(vec![PromptOut::Queue(PANE, QueueAction::Up(2))]));
        // Sul testo il click si ferma; fuori dal pannello va agli altri.
        assert_eq!(p.click(20.0, y), Some(Vec::new()));
        assert_eq!(p.click(20.0, 10.0), None);
    }

    #[test]
    fn a_double_click_does_not_act_on_the_next_entry() {
        let mut p = panel(3, false);
        let now = Instant::now();
        let (x, y) = at(&p, QueueAction::SendNow(1));
        assert_eq!(p.click_at(x, y, now), Some(vec![PromptOut::Queue(PANE, QueueAction::SendNow(1))]));
        // La voce 1 è partita: sotto il mouse adesso c'è la 2.
        let left = QueueShown::new(PANE, "claude".into(), false, [(2, "b"), (3, "c")].into_iter());
        assert!(p.set(left));
        assert_eq!(p.click_at(x, y, now), Some(Vec::new()), "prima del nuovo disegno");
        lay(&mut p);
        assert_eq!(p.click_at(x, y, now + Duration::from_millis(200)), Some(Vec::new()));
        assert_eq!(p.click_at(x, y, now + SETTLE), Some(vec![PromptOut::Queue(PANE, QueueAction::SendNow(2))]));
    }

    #[test]
    fn wheel_reaches_the_last_entry_by_whole_rows() {
        let mut p = panel(7, false);
        assert!(!has(&p, QueueAction::Remove(7)));
        assert!(p.wheel(20.0, 450.0, -1200));
        lay(&mut p);
        assert!(has(&p, QueueAction::Remove(7)) && !has(&p, QueueAction::Remove(3)));
        assert_eq!(p.lines.len(), MAX_ROWS);
        // I passi piccoli di un touchpad si sommano.
        for _ in 0..10 {
            p.wheel(20.0, 450.0, 12);
            lay(&mut p);
        }
        assert!(!has(&p, QueueAction::Remove(7)) && has(&p, QueueAction::Remove(3)));
        // Tolte delle voci lo scorrimento rientra; un altro pane riparte dall'inizio.
        p.set(shown(5, false));
        lay(&mut p);
        assert_eq!(p.scroll, ROW_H);
        p.set(QueueShown::new(PaneId(8), "codex".into(), false, (1..=6).map(|i| (i, "x"))));
        lay(&mut p);
        assert_eq!(p.scroll, 0.0);
    }

    #[test]
    fn previews_are_short_and_on_one_line() {
        assert_eq!(one_line("  a\r\n\tb  c ", 10), "a b c");
        assert_eq!(one_line("àèìòù àèìòù", 5), "àèìòù…");
        assert_eq!(one_line("abcdef", 3), "abc…");
        assert_eq!(cut("a\nb", 5), "a\nb");
        let p = panel(1, false);
        let line = p.lines[0].1;
        assert_eq!(p.tooltip_at(line.x + 1.0, line.y + 1.0).map(|t| t.1), Some("voce 1\nseconda riga".to_string()));
    }

    #[test]
    fn the_panel_comes_before_the_rest_of_the_window() {
        let mut v = PromptView::new();
        v.queue = panel(2, false);
        v.cover_for_test(Rect::new(0.0, 0.0, 800.0, 600.0));
        let (x, y) = at(&v.queue, QueueAction::Remove(1));
        assert_eq!(v.interactive_at(x, y), v.queue.hover_key(x, y));
        assert_eq!(v.click(x, y), PromptClick::Handled(vec![PromptOut::Queue(PANE, QueueAction::Remove(1))]));
    }
}
