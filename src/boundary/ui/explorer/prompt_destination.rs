//! Barra della destinazione in cima alla finestra del prompt (#184): agente, stato, modello,
//! sessione, cartella e token di contesto del pane di destinazione. Un click apre il menu delle
//! destinazioni, lo stesso della freccia accanto a «Invia».
//!
//! Il contenuto ([`BarShown`]) lo prepara il control (`src/control/app/prompt_destination_glue.rs`)
//! con i soli campi noti. In una finestra stretta la barra lascia cadere i campi meno utili
//! ([`fit`]); il tooltip li dà sempre tutti.

use crate::boundary::platform::gfx::{Draw, hex};
use crate::entity::i18n::{fill, tr};
use crate::entity::layout::Rect;
use crate::entity::prompt::destination::Field;
use crate::entity::style::glyph::{self, Size, Zone};
use crate::entity::style::{self, tones};
use crate::entity::theme::Theme;
use crate::boundary::ui::widgets;

const PAD: f32 = 12.0;
const BAR_H: f32 = 24.0;
/// Sotto questa altezza la barra si toglie per lasciare posto a «Prima» e «Dopo».
const KEEP: f32 = 140.0;
const ARROW_W: f32 = 20.0;
const SEP: &str = "  ·  ";
/// Caratteri dell'identificativo di sessione mostrati nella barra.
const SESSION_CHARS: usize = 8;

/// Cosa mostra la barra.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BarShown {
    /// La destinazione scelta, con i campi noti nell'ordine dell'intestazione.
    Destination(Vec<(Field, String)>),
    /// Si stanno scegliendo più destinazioni: quante sono spuntate.
    Multi(usize),
    /// Avviso: nessuna destinazione; `can_choose` se l'elenco ha qualcosa.
    Notice { text: &'static str, can_choose: bool },
}

/// Testo di un campo nella barra.
fn segment(field: Field, value: &str) -> String {
    match field {
        Field::Session => fill("sessione {}", &[&value.chars().take(SESSION_CHARS).collect::<String>()]),
        _ => value.to_string(),
    }
}

/// Più alto il numero, prima il campo lascia il posto.
fn drop_order(field: Field) -> u8 {
    match field {
        Field::Agent => 0,
        Field::State => 1,
        Field::Context => 2,
        Field::Model => 3,
        Field::Cwd => 4,
        Field::Session => 5,
    }
}

/// Cartella accorciata al solo ultimo nome.
fn short_dir(path: &str) -> String {
    let name = path.trim_end_matches(['/', '\\']).rsplit(['/', '\\']).next().unwrap_or(path);
    if name.len() < path.len() { format!("…\\{name}") } else { path.to_string() }
}

/// Testo della barra che sta in `room`: prima si accorcia la cartella, poi cadono i campi meno
/// utili. Resta sempre il primo (l'agente), che il disegno taglia.
fn fit(fields: &[(Field, String)], room: f32, width: impl Fn(&str) -> f32) -> String {
    let mut parts: Vec<(Field, String)> = fields.iter().map(|(f, v)| (*f, segment(*f, v))).collect();
    let join = |p: &[(Field, String)]| p.iter().map(|(_, s)| s.as_str()).collect::<Vec<_>>().join(SEP);
    if width(&join(&parts)) > room
        && let Some(cwd) = parts.iter_mut().find(|(f, _)| *f == Field::Cwd)
    {
        cwd.1 = short_dir(&cwd.1);
    }
    while parts.len() > 1 && width(&join(&parts)) > room {
        let Some(i) = (0..parts.len()).max_by_key(|i| drop_order(parts[*i].0)) else { break };
        parts.remove(i);
    }
    join(&parts)
}

#[derive(Default)]
pub struct DestinationPanel {
    shown: Option<BarShown>,
}

impl DestinationPanel {
    /// True se è cambiato qualcosa (serve ridisegnare).
    pub fn set(&mut self, shown: Option<BarShown>) -> bool {
        let changed = self.shown != shown;
        self.shown = shown;
        changed
    }

    /// Altezza occupata, data quella disponibile per il contenuto.
    pub fn height(&self, avail: f32) -> f32 {
        if self.shown.is_some() && avail >= KEEP { BAR_H } else { 0.0 }
    }

    /// Tutti i campi noti, uno per riga.
    pub fn tooltip(&self) -> String {
        let mut lines = Vec::new();
        if let Some(BarShown::Destination(fields)) = &self.shown {
            for (field, value) in fields {
                lines.push(format!("{}: {value}", tr(field.label())));
            }
        }
        lines.push(tr("Scegli la destinazione dell'invio").to_string());
        lines.join("\n")
    }

    /// Disegna in `r`; restituisce il rettangolo cliccabile, se si può scegliere.
    pub fn draw(&self, d: &mut Draw, t: &Theme, r: Rect, hover: Option<(f32, f32)>) -> Option<Rect> {
        let shown = self.shown.as_ref().filter(|_| r.h > 0.0 && r.w > 0.0)?;
        let o = tones(t);
        d.fill(r.x, r.y, r.w, r.h, hex(o.chrome));
        d.fill(r.x, r.y + r.h - 1.0, r.w, 1.0, hex(o.border));
        let can_choose = !matches!(shown, BarShown::Notice { can_choose: false, .. });
        if can_choose && hover.is_some_and(|(x, y)| r.contains(x, y)) {
            d.fill(r.x, r.y, r.w, r.h - 1.0, hex(t.accent).with_alpha(0.08));
        }
        let arrow = if can_choose { ARROW_W } else { 0.0 };
        let room = (r.w - 2.0 * PAD - arrow).max(0.0);
        let (text, color) = match shown {
            BarShown::Destination(fields) => (
                fit(fields, room, |s| d.r.ui_text_width_sized(s, style::FONT_SMALL, false)),
                t.fg,
            ),
            BarShown::Multi(n) => (fill("Più destinazioni, scelte: {}", &[&n.to_string()]), t.fg),
            BarShown::Notice { text, .. } => (tr(text).to_string(), t.warn),
        };
        let used = d.r.ui_text_width_sized(&text, style::FONT_SMALL, false).min(room);
        d.push_clip(r.x + PAD, r.y, room, r.h);
        let ty = style::center_y(r.y, r.h, 18.0);
        d.ui_text_sized(&text, r.x + PAD, ty, room, 20.0, hex(color), style::FONT_SMALL, false);
        d.pop_clip();
        if can_choose {
            let a = Rect::new(r.x + PAD + used + 2.0, r.y + 2.0, ARROW_W, r.h - 4.0);
            widgets::icon_button(d, t, a, glyph::CHEVRON_DOWN, Size::Header, Zone::Chrome, false, hex(t.muted));
        }
        can_choose.then_some(r)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fields() -> Vec<(Field, String)> {
        [
            (Field::Agent, "Claude Code"),
            (Field::State, "al lavoro"),
            (Field::Model, "claude-opus-5-5"),
            (Field::Session, "0199f3a2-7b1c-7d40"),
            (Field::Cwd, "C:\\work\\spritzer"),
            (Field::Context, "150k token"),
        ]
        .map(|(f, v)| (f, v.to_string()))
        .to_vec()
    }

    /// Larghezza finta: un'unità per carattere.
    fn chars(s: &str) -> f32 {
        s.chars().count() as f32
    }

    #[test]
    fn a_wide_bar_shows_every_known_field() {
        let text = fit(&fields(), 1000.0, chars);
        for part in ["Claude Code", "claude-opus-5-5", "0199f3a2", "C:\\work\\spritzer", "150k token"] {
            assert!(text.contains(part), "{part}: {text}");
        }
        assert!(!text.contains("7b1c"), "{text}");
    }

    #[test]
    fn a_narrow_bar_shortens_then_drops_fields() {
        let full = chars(&fit(&fields(), 1000.0, chars));
        let shorter = fit(&fields(), full - 1.0, chars);
        assert!(shorter.contains("…\\spritzer") && shorter.contains("0199f3a2"), "{shorter}");
        let narrow = fit(&fields(), 45.0, chars);
        assert!(chars(&narrow) <= 45.0, "{narrow}");
        assert!(narrow.starts_with("Claude Code") && !narrow.contains("0199f3a2"), "{narrow}");
        assert_eq!(fit(&fields(), 0.0, chars), "Claude Code");
    }

    #[test]
    fn short_dir_keeps_the_last_name() {
        assert_eq!(short_dir("C:\\work\\spritzer\\"), "…\\spritzer");
        assert_eq!(short_dir("spritzer"), "spritzer");
    }

    #[test]
    fn panel_reports_changes_and_hides_when_low() {
        let mut p = DestinationPanel::default();
        assert_eq!(p.height(500.0), 0.0);
        let shown = Some(BarShown::Destination(fields()));
        assert!(p.set(shown.clone()));
        assert!(!p.set(shown));
        assert_eq!(p.height(500.0), BAR_H);
        assert_eq!(p.height(100.0), 0.0);
        let tip = p.tooltip();
        for part in ["Claude Code", "claude-opus-5-5", "0199f3a2-7b1c-7d40", "C:\\work\\spritzer", "150k token"] {
            assert!(tip.contains(part), "{part}: {tip}");
        }
        assert!(p.set(Some(BarShown::Multi(2))));
        assert!(p.set(Some(BarShown::Notice { text: "Scegli una destinazione dall'elenco.", can_choose: true })));
        assert_eq!(p.tooltip(), tr("Scegli la destinazione dell'invio"));
    }
}
