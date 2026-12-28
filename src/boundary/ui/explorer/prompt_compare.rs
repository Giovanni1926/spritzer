//! Pannello del confronto del «Dopo» fra destinazioni nella finestra del prompt (#194):
//! una colonna per ogni agente abilitato della tab, con peso, costo e righe evidenziate dove il
//! «Dopo» cambia rispetto alle altre destinazioni. Le destinazioni non disponibili mostrano il
//! motivo e non si possono scegliere. Da qui si sceglie la colonna; «Chiudi» torna alla vista
//! singola.
//!
//! Il contenuto ([`CompareShown`]) lo prepara il control (`src/control/app/prompt_compare_glue.rs`),
//! cui tornano le azioni. Disposizione, click e rotella si provano senza disegnare
//! ([`ComparePanel::arrange`]).

use super::Explorer;
use super::prompt_view::{PromptOut, format_count};
use crate::boundary::platform::gfx::{Draw, hex};
use crate::boundary::ui::widgets;
use crate::entity::i18n::{fill, lang, tr};
use crate::entity::layout::Rect;
use crate::entity::style::glyph::Zone;
use crate::entity::style::{self, tones};
use crate::entity::theme::Theme;

const PAD: f32 = 12.0;
const HEAD_H: f32 = 32.0;
const COL_HEAD_H: f32 = 50.0;
const LINE_H: f32 = 18.0;
const GAP: f32 = 8.0;
const BTN_H: f32 = 24.0;

/// Azione chiesta dal pannello.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CompareAction {
    /// Sceglie la destinazione con questo id.
    Select(String),
    /// «Chiudi»: torna alla vista singola con la destinazione scelta.
    Close,
}

/// Una destinazione nel confronto, già pronta per il disegno.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CompareColumn {
    pub id: String,
    pub label: String,
    pub tokens: Option<u64>,
    pub cost: Option<String>,
    pub lines: Vec<String>,
    /// Una voce per riga del «Dopo»: `true` se la riga differisce dalle altre destinazioni.
    pub changed: Vec<bool>,
    pub selected: bool,
    pub available: bool,
    /// Motivo dell'indisponibilità (solo se `!available`).
    pub reason: Option<String>,
}

/// Contenuto del confronto da mostrare.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CompareShown {
    pub columns: Vec<CompareColumn>,
    pub differences: bool,
}

/// Stato del pannello.
#[derive(Default)]
pub(super) struct ComparePanel {
    shown: Option<CompareShown>,
    rect: Rect,
    close: Rect,
    /// Intestazioni delle colonne cliccabili: id della destinazione e rettangolo.
    cols: Vec<(String, Rect)>,
    body: Rect,
    scroll: f32,
    max_scroll: f32,
}

impl ComparePanel {
    /// True se è cambiato (serve ridisegnare).
    pub(super) fn set(&mut self, shown: Option<CompareShown>) -> bool {
        if self.shown == shown {
            return false;
        }
        if self.shown.is_none() || shown.is_none() {
            self.scroll = 0.0;
        }
        self.rect = Rect::default();
        self.close = Rect::default();
        self.cols.clear();
        self.body = Rect::default();
        self.shown = shown;
        true
    }

    pub(super) fn is_open(&self) -> bool {
        self.shown.is_some()
    }

    pub(super) fn contains(&self, x: f32, y: f32) -> bool {
        self.shown.is_some() && self.rect.contains(x, y)
    }

    /// Dispone intestazioni, pulsante e corpo dentro `r`; `close_w` è largo quanto «Chiudi».
    fn arrange(&mut self, r: Rect, close_w: f32) {
        self.rect = r;
        self.close = Rect::default();
        self.cols.clear();
        self.body = Rect::default();
        let Some(s) = self.shown.as_ref().filter(|_| r.w > 0.0 && r.h > 0.0) else { return };
        self.close = Rect::new(r.x + r.w - PAD - close_w, r.y + (HEAD_H - BTN_H) / 2.0, close_w, BTN_H);
        let area = Rect::new(r.x + PAD, r.y + HEAD_H + GAP, (r.w - 2.0 * PAD).max(0.0), (r.h - HEAD_H - GAP - PAD).max(0.0));
        let n = s.columns.len();
        if n == 0 {
            self.body = area;
            self.max_scroll = 0.0;
            self.scroll = 0.0;
            return;
        }
        let col_w = ((area.w - GAP * (n - 1) as f32) / n as f32).max(0.0);
        let text_top = area.y + COL_HEAD_H + 2.0;
        self.body = Rect::new(area.x, text_top, area.w, (area.y + area.h - text_top).max(0.0));
        let mut x = area.x;
        for col in &s.columns {
            self.cols.push((col.id.clone(), Rect::new(x, area.y, col_w, COL_HEAD_H)));
            x += col_w + GAP;
        }
        let max_lines = s.columns.iter().filter(|c| c.available).map(|c| c.lines.len()).max().unwrap_or(0);
        self.max_scroll = (max_lines as f32 * LINE_H - self.body.h).max(0.0);
        self.scroll = self.scroll.clamp(0.0, self.max_scroll);
    }

    /// Click nel pannello (consumato anche fuori dai controlli); `None` se il punto è altrove.
    pub(super) fn click(&self, x: f32, y: f32) -> Option<Vec<PromptOut>> {
        if !self.contains(x, y) {
            return None;
        }
        if self.close.contains(x, y) {
            return Some(vec![PromptOut::Compare(CompareAction::Close)]);
        }
        for (id, r) in &self.cols {
            if r.contains(x, y) {
                let available = self.shown.as_ref().is_some_and(|s| s.columns.iter().any(|c| c.id == *id && c.available));
                if available {
                    return Some(vec![PromptOut::Compare(CompareAction::Select(id.clone()))]);
                }
                return Some(Vec::new());
            }
        }
        Some(Vec::new())
    }

    /// Chiave dell'elemento sotto il punto, distinta da quelle degli altri pulsanti della finestra.
    pub(super) fn hover_key(&self, x: f32, y: f32) -> Option<u32> {
        if !self.contains(x, y) {
            return None;
        }
        if self.close.contains(x, y) {
            return Some(7_000);
        }
        for (i, (id, r)) in self.cols.iter().enumerate() {
            if r.contains(x, y)
                && self.shown.as_ref().is_some_and(|s| s.columns.iter().any(|c| c.id == *id && c.available))
            {
                return Some(7_001 + i as u32);
            }
        }
        None
    }

    /// Testo intero dell'intestazione della colonna sotto il punto.
    pub(super) fn tooltip_at(&self, x: f32, y: f32) -> Option<(Rect, String)> {
        let s = self.shown.as_ref()?;
        let (id, r) = self.cols.iter().find(|(_, r)| r.contains(x, y))?;
        let col = s.columns.iter().find(|c| c.id == *id)?;
        let mut lines = vec![col.label.clone()];
        if let Some(n) = col.tokens {
            lines.push(fill("{} token", &[&format_count(n, lang())]));
        }
        if let Some(cost) = &col.cost {
            lines.push(cost.clone());
        }
        if let Some(reason) = &col.reason {
            lines.push(reason.clone());
        }
        Some((*r, lines.join("\n")))
    }

    /// Rotella sul pannello: scorre le righe di tutte le colonne; false se il punto è altrove.
    pub(super) fn wheel(&mut self, x: f32, y: f32, delta: i32) -> bool {
        if !self.contains(x, y) {
            return false;
        }
        self.scroll = (self.scroll - (delta as f32 / 120.0) * LINE_H * 3.0).clamp(0.0, self.max_scroll);
        true
    }

    pub(super) fn draw(&mut self, d: &mut Draw, t: &Theme, r: Rect, hover: Option<(f32, f32)>) {
        let close_w = 22.0;
        self.arrange(r, close_w);
        let Some(s) = self.shown.as_ref().filter(|_| r.w > 0.0 && r.h > 0.0) else { return };
        let o = tones(t);
        d.fill(r.x, r.y, r.w, r.h, hex(o.chrome));
        d.push_clip(r.x, r.y + 1.0, r.w, (r.h - 1.0).max(0.0));
        let title = if s.differences {
            tr("Confronto destinazioni").to_string()
        } else {
            format!("{} · {}", tr("Confronto destinazioni"), tr("nessuna differenza"))
        };
        let room = (r.w - 2.0 * PAD - close_w - GAP).max(0.0);
        let ty = style::center_y(r.y, HEAD_H, 18.0);
        d.ui_text_sized(&title, r.x + PAD, ty, room, 16.0, hex(t.fg), style::FONT_SMALL, true);
        let hov = hover.is_some_and(|(x, y)| self.close.contains(x, y));
        widgets::close_glyph(d, t, self.close, Zone::Chrome, hov);
        d.fill(r.x, r.y + HEAD_H, r.w, 1.0, hex(o.border));

        if s.columns.is_empty() {
            let msg = tr("Nessuna destinazione da confrontare");
            d.ui_text(msg, r.x + PAD, ty + HEAD_H + GAP, (r.w - 2.0 * PAD).max(0.0), 20.0, hex(crate::entity::style::secondary(t)));
            d.pop_clip();
            return;
        }

        for (i, (id, cr)) in self.cols.clone().iter().enumerate() {
            let Some(col) = s.columns.iter().find(|c| c.id == *id) else { continue };
            let hovered = hover.is_some_and(|(x, y)| cr.contains(x, y)) && col.available;
            if !col.available {
                d.fill_round(cr.x, cr.y, cr.w, cr.h, crate::entity::style::RADIUS_POPUP, hex(t.warn).with_alpha(0.08));
            } else if col.selected {
                d.fill_round(cr.x, cr.y, cr.w, cr.h, crate::entity::style::RADIUS_POPUP, hex(t.accent).with_alpha(0.18));
            } else if hovered {
                d.fill_round(cr.x, cr.y, cr.w, cr.h, crate::entity::style::RADIUS_POPUP, hex(t.accent).with_alpha(0.08));
            }
            let accent = if !col.available {
                t.warn
            } else if col.selected {
                t.accent
            } else {
                t.fg
            };
            if col.selected {
                d.fill(cr.x, cr.y + 4.0, 2.0, cr.h - 8.0, hex(t.accent));
            }
            let label = if col.selected { format!("● {}", col.label) } else { col.label.clone() };
            d.push_clip(cr.x + 6.0, cr.y, (cr.w - 12.0).max(0.0), cr.h);
            d.ui_text_sized(&label, cr.x + 6.0, cr.y + 4.0, (cr.w - 10.0).max(0.0), 20.0, hex(accent), style::FONT_SMALL, true);
            let mut parts = Vec::new();
            if let Some(n) = col.tokens {
                parts.push(fill("{} token", &[&format_count(n, lang())]));
            }
            if let Some(cost) = &col.cost {
                parts.push(cost.clone());
            }
            let detail = if !col.available {
                col.reason.clone().unwrap_or_default()
            } else if parts.is_empty() {
                String::new()
            } else {
                parts.join(" · ")
            };
            let detail_color = if col.available { crate::entity::style::secondary(t) } else { t.warn };
            d.ui_text_sized(&detail, cr.x + 6.0, cr.y + 26.0, (cr.w - 10.0).max(0.0), 18.0, hex(detail_color), style::FONT_SMALL, false);
            d.pop_clip();
            if i + 1 < self.cols.len() {
                let sx = cr.x + cr.w + GAP / 2.0;
                d.fill(sx, cr.y + 2.0, 1.0, self.body.h + COL_HEAD_H - 4.0, hex(o.border));
            }
        }

        let first = (self.scroll / LINE_H).floor() as usize;
        let offset = self.scroll - first as f32 * LINE_H;
        for (i, (id, cr)) in self.cols.clone().iter().enumerate() {
            let Some(col) = s.columns.iter().find(|c| c.id == *id) else { continue };
            if col.available && self.body.w > 0.0 && self.body.h > 0.0 {
                d.push_clip(cr.x, self.body.y, cr.w, self.body.h);
                if col.lines.is_empty() {
                    d.ui_text("—", cr.x + 6.0, self.body.y, cr.w, 20.0, hex(crate::entity::style::secondary(t)));
                }
                for (li, line) in col.lines.iter().enumerate().skip(first) {
                    let y = self.body.y + (li - first) as f32 * LINE_H - offset;
                    if y >= self.body.y + self.body.h {
                        break;
                    }
                    if col.changed.get(li).copied().unwrap_or(false) {
                        d.fill(cr.x, y, cr.w, LINE_H, hex(t.warn).with_alpha(0.16));
                        d.fill(cr.x, y, 2.0, LINE_H, hex(t.warn));
                    }
                    let ty = style::center_y(y, LINE_H, 14.0);
                    d.ui_text_sized(line, cr.x + 5.0, ty, (cr.w - 8.0).max(0.0), 16.0, hex(t.fg), style::FONT_SMALL, false);
                }
                d.pop_clip();
            }
            if i + 1 < self.cols.len() {
                let sx = cr.x + cr.w + GAP / 2.0;
                if self.body.h > 0.0 {
                    d.fill(sx, self.body.y, 1.0, self.body.h, hex(o.border));
                }
            }
        }
        d.pop_clip();
    }
}

impl Explorer {
    /// Confronto delle destinazioni da mostrare nella finestra del prompt; true se è cambiato.
    pub fn set_prompt_compare(&mut self, shown: Option<CompareShown>) -> bool {
        let mut changed = false;
        self.each_prompt_editor_mut(|e| {
            if let Some(p) = e.prompt.as_deref_mut() {
                changed |= p.compare.set(shown.clone());
            }
        });
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn col(id: &str, available: bool, selected: bool, changed: bool) -> CompareColumn {
        CompareColumn {
            id: id.into(),
            label: format!("{id} · spritzer"),
            tokens: Some(120),
            cost: Some("circa 1 $".into()),
            lines: vec!["uno".into(), "due".into(), "tre".into()],
            changed: vec![false, changed, false],
            selected,
            available,
            reason: (!available).then(|| "agente uscito".into()),
        }
    }

    fn panel(columns: Vec<CompareColumn>) -> ComparePanel {
        let mut p = ComparePanel::default();
        assert!(p.set(Some(CompareShown { differences: columns.iter().any(|c| c.changed.contains(&true)), columns })));
        assert!(!p.set(p.shown.clone()));
        p.arrange(Rect::new(0.0, 0.0, 800.0, 400.0), 60.0);
        p
    }

    fn mid(r: Rect) -> (f32, f32) {
        (r.x + r.w / 2.0, r.y + r.h / 2.0)
    }

    #[test]
    fn two_or_three_columns_are_side_by_side_and_selectable() {
        let p = panel(vec![
            col("a", true, true, false),
            col("b", true, false, true),
            col("c", true, false, false),
        ]);
        assert_eq!(p.cols.len(), 3);
        let r0 = p.cols[0].1;
        let r1 = p.cols[1].1;
        let r2 = p.cols[2].1;
        assert!(r0.x < r1.x && r1.x < r2.x);
        assert_eq!(r0.y, r1.y);
        assert_eq!(r1.y, r2.y);
        let (x, y) = mid(r1);
        assert_eq!(p.click(x, y), Some(vec![PromptOut::Compare(CompareAction::Select("b".into()))]));
        let (x, y) = mid(p.close);
        assert_eq!(p.click(x, y), Some(vec![PromptOut::Compare(CompareAction::Close)]));
        assert_eq!(p.click(-10.0, -10.0), None);
    }

    #[test]
    fn unavailable_column_shows_reason_and_cannot_be_selected() {
        let p = panel(vec![col("a", true, false, false), col("dead", false, false, false)]);
        let r = p.cols[1].1;
        let (x, y) = mid(r);
        assert_eq!(p.click(x, y), Some(Vec::new()));
        let (_, tip) = p.tooltip_at(x, y).expect("motivo nella scheda");
        assert!(tip.contains("agente uscito"), "{tip}");
        assert_eq!(p.hover_key(x, y), None);
        assert_eq!(p.hover_key(1.0, 1.0), None);
    }

    #[test]
    fn wheel_scrolls_the_longest_column_and_clamps() {
        let mut long = col("a", true, false, false);
        long.lines = (0..100).map(|i| format!("riga {i}")).collect();
        long.changed = vec![false; 100];
        let mut p = panel(vec![long]);
        let (x, y) = mid(p.cols[0].1);
        assert!(p.wheel(x, y, -1200));
        assert!(p.scroll > 0.0 && p.scroll <= p.max_scroll);
        p.wheel(x, y, -100_000);
        assert_eq!(p.scroll, p.max_scroll);
        p.wheel(x, y, 100_000);
        assert_eq!(p.scroll, 0.0);
        assert!(!p.wheel(-10.0, -10.0, -120));
    }

    #[test]
    fn closing_clears_the_panel_and_resets_scroll() {
        let mut p = panel(vec![col("a", true, false, true)]);
        p.scroll = 20.0;
        assert!(p.is_open());
        assert!(p.set(None));
        assert!(!p.is_open());
        assert_eq!(p.click(10.0, 10.0), None);
        assert!(!p.set(None));
        p.set(Some(CompareShown { columns: vec![col("a", true, false, false)], differences: false }));
        assert_eq!(p.scroll, 0.0);
    }

    #[test]
    fn shown_reports_selection_and_differences() {
        let shown = CompareShown {
            columns: vec![col("a", true, true, false), col("b", true, false, true)],
            differences: true,
        };
        let mut p = ComparePanel::default();
        assert!(p.set(Some(shown.clone())));
        assert_eq!(p.shown, Some(shown));
        assert!(!p.set(Some(CompareShown { columns: vec![col("a", true, true, false), col("b", true, false, true)], differences: true })));
    }
}
