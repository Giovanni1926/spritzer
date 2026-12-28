//! Tendine sotto il campo (#249): permessi, modello e livello di ragionamento, a sinistra nella
//! riga degli strumenti. Che cosa scegliere lo dice `entity::chat::options`; l'elenco è
//! [`super::picker`].

use crate::boundary::platform::gfx::{Draw, Renderer, hex};
use crate::entity::chat::Conversation;
use crate::entity::chat::options::{self, Catalog, Setting};
use crate::entity::chat::Engine;
use crate::entity::geom::Rect;
use crate::entity::i18n::tr;
use crate::entity::style::{self, glyph, tones};
use crate::entity::theme::Theme;

const FONT: f32 = 12.0;
const HEIGHT: f32 = 26.0;
const PAD: f32 = 12.0;
const GAP: f32 = 6.0;
/// Spazio fra testo e freccia, e larghezza della freccia.
const CHEVRON_W: f32 = 6.0 + style::CHEVRON_SIZE;
/// Più stretta di così una tendina non si legge: non si mostra.
const MIN_W: f32 = 48.0;

/// Tendina disposta.
#[derive(Clone, Debug, PartialEq)]
struct Dropdown {
    setting: Setting,
    label: String,
    rect: Rect,
}

/// Tendine dell'ultima disposizione.
#[derive(Default)]
pub struct OptionsBar {
    shown: Vec<Dropdown>,
    /// «Consenti tutto» è acceso: la tendina dei permessi si nota.
    allow_all: bool,
}

/// Etichette delle tendine da mostrare per la conversazione, in ordine.
fn labels(conv: &Conversation, cached: Option<&crate::entity::chat::AgentOptions>) -> Vec<(Setting, String)> {
    let declared = options::declared(conv, cached);
    let model = options::model(conv, declared);
    let name = model.map(|m| m.name.clone()).filter(|n| !n.is_empty()).or_else(|| conv.model().map(str::to_string));
    let mut out = vec![
        (Setting::Mode, options::permission_label(conv)),
        (Setting::Model, name.unwrap_or_else(|| tr("Modello").to_string())),
    ];
    if let Some(m) = model.filter(|m| !m.efforts.is_empty()) {
        let level = options::effort(conv, m).map(|e| e.name.clone());
        out.push((Setting::Effort, level.unwrap_or_else(|| tr("Ragionamento").to_string())));
    }
    out
}

/// Larghezze che stanno in `room`: se non ci stanno, le più lunghe si accorciano.
fn fit(natural: &[f32], room: f32) -> Vec<f32> {
    let gaps = GAP * natural.len().saturating_sub(1) as f32;
    let mut w = natural.to_vec();
    let mut over = w.iter().sum::<f32>() + gaps - room;
    while over > 0.0 {
        let Some(max) = w.iter().copied().reduce(f32::max).filter(|m| *m > MIN_W) else { break };
        let i = w.iter().position(|x| *x == max).unwrap_or(0);
        let cut = over.min(max - MIN_W).min(16.0);
        w[i] -= cut;
        over -= cut;
    }
    w
}

impl OptionsBar {
    /// Dispone le tendine da `x` fino a `right` dentro la riga `tools` (alta 0 se non c'è).
    pub fn layout(&mut self, r: &Renderer, x: f32, right: f32, tools: Rect, conv: &Conversation, engine: Engine, catalog: &Catalog) {
        self.shown.clear();
        if tools.h < HEIGHT {
            return;
        }
        self.allow_all = conv.allow_all();
        let labels = labels(conv, catalog.get(&engine));
        let natural: Vec<f32> = labels.iter().map(|(_, l)| r.ui_text_width_as(l, FONT, false).ceil() + 2.0 * PAD + CHEVRON_W).collect();
        let mut at = x;
        for ((setting, label), w) in labels.into_iter().zip(fit(&natural, right - x)) {
            let w = w.min(right - at);
            if w < MIN_W {
                break;
            }
            self.shown.push(Dropdown { setting, label, rect: Rect::new(at, tools.y + (super::composer::BUTTON_H - HEIGHT) / 2.0, w, HEIGHT) });
            at += w + GAP;
        }
    }

    /// Tendina sotto il punto, con la sua zona.
    pub fn at(&self, x: f32, y: f32) -> Option<(Setting, Rect)> {
        self.shown.iter().find(|d| d.rect.contains(x, y)).map(|d| (d.setting, d.rect))
    }

    /// Zona di una tendina, se è a vista.
    pub fn rect(&self, setting: Setting) -> Option<Rect> {
        self.shown.iter().find(|d| d.setting == setting).map(|d| d.rect)
    }

    pub fn draw(&self, d: &mut Draw, t: &Theme, hover: Option<Setting>) {
        let o = tones(t);
        for dd in &self.shown {
            let r = dd.rect;
            let over = hover == Some(dd.setting);
            // A pillola, sempre visibili: si capisce che si possono premere.
            d.fill_round(r.x, r.y, r.w, r.h, r.h / 2.0, hex(if over { o.hover_raised } else { o.pane }));
            d.outline_round(r.x, r.y, r.w, r.h, r.h / 2.0, hex(o.border), 1.0);
            let alert = self.allow_all && dd.setting == Setting::Mode;
            let color = hex(if alert { t.warn } else if over { t.fg } else { crate::entity::style::secondary(t) });
            let text_w = (r.w - 2.0 * PAD - CHEVRON_W).max(0.0);
            d.push_clip(r.x + PAD, r.y, text_w, r.h);
            d.ui_text_sized(&dd.label, r.x + PAD, r.y, text_w + 200.0, r.h, color, FONT, false);
            d.pop_clip();
            d.glyph(glyph::CHEVRON_DOWN, r.x + r.w - PAD - style::CHEVRON_SIZE, r.y, style::CHEVRON_SIZE, r.h, style::CHEVRON_SIZE, color);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::chat::{AgentOptions, ChatEvent, EffortOption, ModelOption};

    fn catalog() -> AgentOptions {
        AgentOptions {
            models: vec![
                ModelOption {
                    id: "grande".into(),
                    name: "Modello grande".into(),
                    efforts: vec![EffortOption { id: "low".into(), name: "Basso".into() }],
                    ..Default::default()
                },
                ModelOption { id: "piccolo".into(), name: "Modello piccolo".into(), ..Default::default() },
            ],
            ..Default::default()
        }
    }

    fn selected(model: &str) -> Conversation {
        let mut c = Conversation::default();
        c.apply(ChatEvent::Selected { model: Some(model.into()), effort: Some("low".into()), mode: None }, 1);
        c
    }

    fn settings(c: &Conversation) -> Vec<Setting> {
        labels(c, Some(&catalog())).into_iter().map(|(s, _)| s).collect()
    }

    #[test]
    fn il_ragionamento_solo_per_i_modelli_con_livelli() {
        assert_eq!(settings(&selected("grande")), [Setting::Mode, Setting::Model, Setting::Effort]);
        assert_eq!(settings(&selected("piccolo")), [Setting::Mode, Setting::Model]);
        assert_eq!(settings(&Conversation::default()), [Setting::Mode, Setting::Model]);
        assert_eq!(labels(&selected("grande"), Some(&catalog()))[1].1, "Modello grande");
        assert_eq!(labels(&selected("ignoto"), None)[1].1, "ignoto");
    }

    #[test]
    fn in_poco_spazio_si_accorciano_le_piu_lunghe() {
        assert_eq!(fit(&[100.0, 120.0], 400.0), [100.0, 120.0]);
        let w = fit(&[100.0, 200.0, 60.0], 260.0);
        assert!(w.iter().sum::<f32>() + 2.0 * GAP <= 260.0 + 0.01 && w[1] >= MIN_W && w[2] == 60.0, "{w:?}");
        assert_eq!(fit(&[200.0, 200.0], 10.0), [MIN_W, MIN_W]);
    }
}
