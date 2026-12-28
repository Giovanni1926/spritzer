//! Scheda dell'ortografia nel campo della conversazione (#277): si apre con un click su una
//! parola con l'onda e mostra le forme proposte, «Ignora» (nel workspace) e «Aggiungi al
//! dizionario» (per tutti). Stato, disposizione, mouse e disegno; le azioni le esegue
//! `src/control/app/chat_spell_glue.rs`.

use std::ops::Range;

use super::composer::Composer;
use crate::boundary::platform::gfx::{Draw, Renderer};
use crate::boundary::ui::widgets::{self, Style};
use crate::entity::geom::Rect;
use crate::entity::i18n::tr;
use crate::entity::style::Surface;
use crate::entity::theme::Theme;

const PAD_X: f32 = 12.0;
const PAD_Y: f32 = 8.0;
const ROW_H: f32 = 28.0;
const BTN_H: f32 = 24.0;
const BTN_PAD: f32 = 10.0;
const FONT: f32 = 12.0;
const MAX_W: f32 = 300.0;
const GAP_Y: f32 = 6.0;

/// Che cosa c'è sotto il punto nella scheda.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hit {
    Suggestion(usize),
    Ignore,
    AddDictionary,
    /// Dentro la scheda, senza azione.
    Panel,
}

#[derive(Clone, Debug)]
struct Row {
    hit: Hit,
    label: String,
    rect: Rect,
}

#[derive(Clone, Debug)]
struct Open {
    word: String,
    /// Intervallo in byte nel testo del campo.
    range: Range<usize>,
    suggestions: Vec<String>,
    rect: Rect,
    rows: Vec<Row>,
}

/// Scheda aperta su una parola del campo.
#[derive(Clone, Debug, Default)]
pub struct SpellCard {
    open: Option<Open>,
}

impl SpellCard {
    pub fn is_open(&self) -> bool {
        self.open.is_some()
    }

    pub fn open(&mut self, word: &str, range: Range<usize>, suggestions: Vec<String>) {
        self.open = Some(Open {
            word: word.to_string(),
            range,
            suggestions,
            rect: Rect::default(),
            rows: Vec::new(),
        });
    }

    pub fn close(&mut self) {
        self.open = None;
    }

    pub fn word(&self) -> Option<&str> {
        self.open.as_ref().map(|o| o.word.as_str())
    }

    pub fn range(&self) -> Option<Range<usize>> {
        self.open.as_ref().map(|o| o.range.clone())
    }

    pub fn suggestions(&self) -> &[String] {
        self.open.as_ref().map_or(&[], |o| o.suggestions.as_slice())
    }

    pub fn suggestion(&self, i: usize) -> Option<&str> {
        self.open.as_ref()?.suggestions.get(i).map(String::as_str)
    }

    /// Dispone la scheda sopra o sotto la parola, dentro `body`.
    pub fn layout(&mut self, r: &Renderer, body: Rect, composer: &Composer) {
        let Some(o) = &mut self.open else { return };
        let mut rows = Vec::new();
        for (i, label) in o.suggestions.iter().enumerate() {
            rows.push((Hit::Suggestion(i), label.clone()));
        }
        rows.push((Hit::Ignore, tr("Ignora").to_string()));
        rows.push((Hit::AddDictionary, tr("Aggiungi al dizionario").to_string()));
        let text_w = rows
            .iter()
            .enumerate()
            .map(|(i, (_, label))| r.ui_text_width_as(label, FONT, i == 0))
            .fold(0.0_f32, f32::max);
        let max_w = (body.w - 8.0).clamp(80.0, MAX_W);
        let w = (text_w + 2.0 * BTN_PAD + 2.0 * PAD_X).clamp(80.0, max_w);
        let h = rows.len() as f32 * ROW_H + 2.0 * PAD_Y;
        let anchor = composer
            .range_rect_bytes(o.range.clone())
            .unwrap_or_else(|| Rect::new(body.x + (body.w - w) / 2.0, body.y + body.h, w, 0.0));
        let x = (anchor.x + (anchor.w - w) / 2.0)
            .min(body.x + body.w - w - 4.0)
            .max(body.x + 4.0);
        let below = anchor.y + anchor.h + GAP_Y;
        let above = anchor.y - GAP_Y - h;
        let y = if above >= body.y + 4.0 {
            above
        } else if below + h <= body.y + body.h - 4.0 {
            below
        } else {
            (body.y + body.h - h - 4.0).max(body.y + 4.0)
        };
        let rect = Rect::new(x, y, w, h);
        o.rect = rect;
        o.rows = rows
            .into_iter()
            .enumerate()
            .map(|(i, (hit, label))| {
                let bw = (r.ui_text_width_as(&label, FONT, i == 0) + 2.0 * BTN_PAD).min(w - 2.0 * PAD_X).max(0.0);
                Row {
                    hit,
                    label,
                    rect: Rect::new(rect.x + PAD_X, rect.y + PAD_Y + i as f32 * ROW_H + (ROW_H - BTN_H) / 2.0, bw, BTN_H),
                }
            })
            .collect();
    }

    /// Che cosa c'è sotto il punto; `None` fuori dalla scheda.
    pub fn hit(&self, x: f32, y: f32) -> Option<(Hit, Rect)> {
        let o = self.open.as_ref()?;
        if o.rect.w <= 0.0 || o.rect.h <= 0.0 || !o.rect.contains(x, y) {
            return None;
        }
        Some(
            o.rows
                .iter()
                .find(|row| row.rect.contains(x, y))
                .map_or((Hit::Panel, o.rect), |row| (row.hit, row.rect)),
        )
    }

    pub fn draw(&self, d: &mut Draw, t: &Theme, hover: Option<Hit>) {
        let Some(o) = &self.open else { return };
        if o.rect.w <= 0.0 || o.rect.h <= 0.0 {
            return;
        }
        widgets::surface(d, t, o.rect, Surface::Popup);
        for (i, row) in o.rows.iter().enumerate() {
            let style = if i == 0 && matches!(row.hit, Hit::Suggestion(0)) {
                Style::Primary
            } else {
                Style::Normal
            };
            widgets::draw_button(d, t, row.rect, &row.label, style, true, hover == Some(row.hit), false);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::boundary::platform::gfx::Renderer;

    fn composer_with(text: &str) -> Composer {
        let r = Renderer::new(96.0, "Consolas", 11.0).unwrap();
        let mut c = Composer::default();
        c.insert(text);
        c.layout(&r, 400.0, 1.0, None);
        c.place(Rect::new(10.0, 100.0, 400.0, 80.0), 0.0, 0.0);
        c
    }

    #[test]
    fn scheda_con_forme_ignore_e_dizionario() {
        let r = Renderer::new(96.0, "Consolas", 11.0).unwrap();
        let c = composer_with("il carello è qui");
        let mut card = SpellCard::default();
        assert!(!card.is_open());
        card.open("carello", 3..10, vec!["carrello".into(), "carelli".into()]);
        assert!(card.is_open());
        assert_eq!((card.word(), card.range()), (Some("carello"), Some(3..10)));
        assert_eq!(card.suggestion(0), Some("carrello"));
        card.layout(&r, Rect::new(0.0, 0.0, 600.0, 400.0), &c);
        assert_eq!(card.hit(0.0, 0.0), None, "fuori dalla scheda");
        // Ogni pulsante è dentro la scheda e risponde al suo hit.
        for hit in [Hit::Suggestion(0), Hit::Suggestion(1), Hit::Ignore, Hit::AddDictionary] {
            let row = card.rows_for_test(hit).unwrap_or_else(|| panic!("{hit:?} manca"));
            assert_eq!(card.hit(row.x + 1.0, row.y + 1.0).map(|(h, _)| h), Some(hit));
            assert!(row.x >= 0.0 && row.y >= 0.0 && row.x + row.w <= 600.0 && row.y + row.h <= 400.0);
        }
        card.close();
        assert!(!card.is_open());
    }

    impl SpellCard {
        fn rows_for_test(&self, hit: Hit) -> Option<Rect> {
            let o = self.open.as_ref()?;
            o.rows.iter().find(|r| r.hit == hit).map(|r| r.rect)
        }
    }
}
