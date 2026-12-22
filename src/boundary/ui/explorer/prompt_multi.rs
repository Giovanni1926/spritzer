//! Pannello delle più destinazioni nella finestra del prompt (#181): la scelta dei pane agente con
//! il loro stato e, dopo l'invio, l'esito di ognuno. Sta sopra la coda e la barra delle azioni.
//!
//! Il contenuto ([`MultiShown`]) lo prepara il control (`src/control/app/prompt_multi_glue.rs`), a
//! cui tornano le azioni. Disposizione, click e rotella si provano senza disegnare
//! ([`MultiPanel::arrange`]).

use super::Explorer;
use super::prompt_view::PromptOut;
use crate::boundary::platform::gfx::{Draw, hex};
use crate::boundary::ui::widgets::{self, Style};
use crate::entity::i18n::{fill, tr};
use crate::entity::layout::{PaneId, Rect};
use crate::entity::style::{self, tones};
use crate::entity::theme::Theme;

const PAD: f32 = 12.0;
const HEAD_H: f32 = 30.0;
const ROW_H: f32 = 26.0;
const BTN_H: f32 = 24.0;
const BOX: f32 = 12.0;
const GAP: f32 = 4.0;
/// Righe a vista: oltre si scorre.
const MAX_ROWS: usize = 4;
/// Altezza lasciata a «Prima» e «Dopo».
const KEEP: f32 = 80.0;

/// Azione chiesta dal pannello.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MultiAction {
    /// Seleziona o toglie la destinazione.
    Toggle(PaneId),
    /// «Annulla» sulla scelta o «Chiudi» sull'esito: torna la destinazione singola.
    Close,
}

/// Una destinazione da scegliere.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MultiRow {
    pub id: PaneId,
    pub name: String,
    pub state: String,
    /// Falso: all'invio si salta con una nota.
    pub valid: bool,
    pub checked: bool,
}

/// Esito di una destinazione.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MultiLine {
    pub text: String,
    pub ok: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MultiShown {
    Choose(Vec<MultiRow>),
    Report(Vec<MultiLine>),
}

impl MultiShown {
    fn len(&self) -> usize {
        match self {
            MultiShown::Choose(rows) => rows.len(),
            MultiShown::Report(lines) => lines.len(),
        }
    }

    /// Destinazioni scelte, mentre si sceglie.
    fn chosen(&self) -> Option<usize> {
        match self {
            MultiShown::Choose(rows) => Some(rows.iter().filter(|r| r.checked).count()),
            MultiShown::Report(_) => None,
        }
    }
}

/// Stato del pannello.
#[derive(Default)]
pub(super) struct MultiPanel {
    shown: Option<MultiShown>,
    rect: Rect,
    scroll: f32,
    max_scroll: f32,
    lines: Vec<(usize, Rect)>,
    close: Rect,
}

impl MultiPanel {
    /// True se è cambiato (serve ridisegnare).
    fn set(&mut self, shown: Option<MultiShown>) -> bool {
        if self.shown == shown {
            return false;
        }
        if self.shown.as_ref().map(MultiShown::chosen).map(|c| c.is_some())
            != shown.as_ref().map(MultiShown::chosen).map(|c| c.is_some())
        {
            self.scroll = 0.0;
        }
        // I rettangoli disegnati sono del contenuto di prima.
        self.lines.clear();
        self.close = Rect::default();
        self.shown = shown;
        true
    }

    /// Numero di destinazioni scelte: `Some` solo mentre la finestra le sta scegliendo.
    pub(super) fn chosen(&self) -> Option<usize> {
        self.shown.as_ref().and_then(MultiShown::chosen)
    }

    /// Altezza nella finestra con `avail` disponibili.
    pub(super) fn height(&self, avail: f32) -> f32 {
        let rows = self.shown.as_ref().map_or(0, MultiShown::len).min(MAX_ROWS);
        let fit = ((avail - KEEP - HEAD_H - GAP) / ROW_H).floor().max(0.0) as usize;
        match rows.min(fit) {
            0 => 0.0,
            n => HEAD_H + n as f32 * ROW_H + GAP,
        }
    }

    /// Dispone righe e pulsante dentro `r`; `close_w` è largo quanto l'etichetta.
    fn arrange(&mut self, r: Rect, close_w: f32) {
        self.rect = r;
        self.lines.clear();
        self.close = Rect::default();
        let Some(s) = self.shown.as_ref().filter(|_| r.h > 0.0) else { return };
        self.close = Rect::new(r.x + r.w - PAD - close_w, r.y + (HEAD_H - BTN_H) / 2.0, close_w, BTN_H);
        let body_h = (r.h - HEAD_H - GAP).max(0.0);
        self.max_scroll = (s.len() as f32 * ROW_H - body_h).max(0.0);
        self.scroll = self.scroll.clamp(0.0, self.max_scroll);
        let offset = (self.scroll / ROW_H).round() * ROW_H;
        for i in 0..s.len() {
            let y = r.y + HEAD_H + i as f32 * ROW_H - offset;
            if y >= r.y + HEAD_H - 0.5 && y + ROW_H <= r.y + HEAD_H + body_h + 0.5 {
                self.lines.push((i, Rect::new(r.x + PAD, y, (r.w - 2.0 * PAD).max(0.0), ROW_H)));
            }
        }
    }

    pub(super) fn contains(&self, x: f32, y: f32) -> bool {
        self.shown.is_some() && self.rect.contains(x, y)
    }

    /// Riga da scegliere sotto il punto.
    fn row_at(&self, x: f32, y: f32) -> Option<(usize, &MultiRow)> {
        let Some(MultiShown::Choose(rows)) = &self.shown else { return None };
        let (i, _) = self.lines.iter().find(|(_, r)| r.contains(x, y))?;
        rows.get(*i).map(|row| (*i, row))
    }

    /// Click nel pannello (consumato anche fuori dai controlli); `None` se il punto è altrove.
    pub(super) fn click(&self, x: f32, y: f32) -> Option<Vec<PromptOut>> {
        if !self.contains(x, y) {
            return None;
        }
        if self.close.contains(x, y) {
            return Some(vec![PromptOut::Multi(MultiAction::Close)]);
        }
        Some(self.row_at(x, y).map(|(_, row)| PromptOut::Multi(MultiAction::Toggle(row.id))).into_iter().collect())
    }

    /// Chiave dell'elemento sotto il punto, distinta da quelle degli altri pulsanti della finestra.
    pub(super) fn hover_key(&self, x: f32, y: f32) -> Option<u32> {
        if !self.contains(x, y) {
            return None;
        }
        if self.close.contains(x, y) {
            return Some(6_000);
        }
        self.row_at(x, y).map(|(i, _)| 6_001 + i as u32)
    }

    /// Testo intero della riga dell'esito, che può essere tagliata.
    pub(super) fn tooltip_at(&self, x: f32, y: f32) -> Option<(Rect, String)> {
        let Some(MultiShown::Report(lines)) = &self.shown else { return None };
        let (i, r) = self.lines.iter().find(|(_, r)| r.contains(x, y))?;
        Some((*r, lines.get(*i)?.text.clone()))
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
        let choosing = self.chosen();
        let close = if choosing.is_some() { tr("Annulla") } else { tr("Chiudi") };
        let close_w = (d.r.ui_text_width(close) + 20.0).max(48.0);
        self.arrange(r, close_w);
        let Some(s) = self.shown.as_ref().filter(|_| r.h > 0.0) else { return };
        let o = tones(t);
        d.fill(r.x, r.y, r.w, r.h, hex(o.chrome));
        d.fill(r.x, r.y, r.w, 1.0, hex(o.border));
        d.push_clip(r.x, r.y + 1.0, r.w, (r.h - 1.0).max(0.0));
        let title = match choosing {
            Some(n) => fill("Più destinazioni, scelte: {}", &[&n.to_string()]),
            None => tr("Esito dell'invio").to_string(),
        };
        let room = (r.w - 2.0 * PAD - close_w - GAP).max(0.0);
        let ty = style::center_y(r.y, HEAD_H, 18.0);
        d.ui_text_sized(&title, r.x + PAD, ty, room, 20.0, hex(t.fg), style::FONT_SMALL, true);
        let hov = hover.is_some_and(|(x, y)| self.close.contains(x, y));
        widgets::draw_button(d, t, self.close, close, Style::Normal, true, hov, false);
        for (i, lr) in &self.lines {
            let (label, x, color) = match s {
                MultiShown::Choose(rows) => {
                    let row = &rows[*i];
                    if hover.is_some_and(|(x, y)| lr.contains(x, y)) {
                        d.fill_round(lr.x - 4.0, lr.y + 1.0, lr.w + 8.0, ROW_H - 2.0, 4.0, hex(t.accent).with_alpha(0.12));
                    }
                    let by = lr.y + (ROW_H - BOX) / 2.0;
                    d.outline(lr.x, by, BOX, BOX, hex(if row.checked { t.accent } else { t.muted }), 1.0);
                    if row.checked {
                        d.fill(lr.x + 3.0, by + 3.0, BOX - 6.0, BOX - 6.0, hex(t.accent));
                    }
                    let color = if row.valid { t.fg } else { t.warn };
                    (format!("{} - {}", row.name, row.state), lr.x + BOX + 8.0, color)
                }
                MultiShown::Report(lines) => {
                    let line = &lines[*i];
                    (line.text.clone(), lr.x, if line.ok { t.fg } else { t.warn })
                }
            };
            let w = d.r.ui_text_width(&label) + 4.0;
            d.push_clip(x, lr.y, (lr.x + lr.w - x).max(0.0), lr.h);
            d.ui_text(&label, x, style::center_y(lr.y, lr.h, 18.0), w, 20.0, hex(color));
            d.pop_clip();
        }
        d.pop_clip();
    }
}

impl Explorer {
    /// Scelta o esito da mostrare nella finestra del prompt; true se qualche vista è cambiata.
    pub fn set_prompt_multi(&mut self, shown: Option<MultiShown>) -> bool {
        let mut changed = false;
        self.each_prompt_editor_mut(|e| {
            if let Some(p) = e.prompt.as_deref_mut() {
                changed |= p.multi.set(shown.clone());
            }
        });
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::boundary::ui::explorer::prompt_view::{PromptClick, PromptView};

    fn choose(n: u32, checked: u32) -> MultiShown {
        MultiShown::Choose(
            (1..=n)
                .map(|i| MultiRow {
                    id: PaneId(i),
                    name: format!("agente {i}"),
                    state: "pronto".into(),
                    valid: true,
                    checked: i <= checked,
                })
                .collect(),
        )
    }

    fn panel(shown: MultiShown) -> MultiPanel {
        let mut p = MultiPanel::default();
        p.set(Some(shown));
        lay(&mut p);
        p
    }

    fn lay(p: &mut MultiPanel) {
        let h = p.height(600.0);
        p.arrange(Rect::new(0.0, 300.0, 800.0, h), 80.0);
    }

    fn mid(r: Rect) -> (f32, f32) {
        (r.x + r.w / 2.0, r.y + r.h / 2.0)
    }

    #[test]
    fn a_row_toggles_its_pane_and_the_button_closes() {
        let p = panel(choose(3, 1));
        assert_eq!(p.chosen(), Some(1));
        let (x, y) = mid(p.lines[1].1);
        assert_eq!(p.click(x, y), Some(vec![PromptOut::Multi(MultiAction::Toggle(PaneId(2)))]));
        let (x, y) = mid(p.close);
        assert_eq!(p.click(x, y), Some(vec![PromptOut::Multi(MultiAction::Close)]));
        assert_eq!(p.click(20.0, 10.0), None);
    }

    #[test]
    fn a_report_has_no_toggle_and_no_choice_count() {
        let p = panel(MultiShown::Report(vec![MultiLine { text: "«a»: inviato".into(), ok: true }]));
        assert_eq!(p.chosen(), None);
        let (x, y) = mid(p.lines[0].1);
        assert_eq!(p.click(x, y), Some(Vec::new()));
        assert_eq!(p.tooltip_at(x, y).map(|t| t.1), Some("«a»: inviato".to_string()));
    }

    #[test]
    fn nothing_shown_takes_no_room() {
        let p = MultiPanel::default();
        assert_eq!(p.height(600.0), 0.0);
        assert_eq!(p.click(1.0, 1.0), None);
    }

    #[test]
    fn wheel_reaches_the_last_row() {
        let mut p = panel(choose(7, 0));
        assert_eq!(p.lines.len(), MAX_ROWS);
        assert!(p.wheel(20.0, 360.0, -1200));
        lay(&mut p);
        assert_eq!(p.lines.last().map(|l| l.0), Some(6));
    }

    #[test]
    fn the_panel_takes_its_clicks_in_the_window() {
        let mut v = PromptView::new();
        v.multi = panel(choose(2, 0));
        v.cover_for_test(Rect::new(0.0, 0.0, 800.0, 600.0));
        let (x, y) = mid(v.multi.lines[0].1);
        assert_eq!(v.interactive_at(x, y), v.multi.hover_key(x, y));
        assert_eq!(v.click(x, y), PromptClick::Handled(vec![PromptOut::Multi(MultiAction::Toggle(PaneId(1)))]));
    }
}
