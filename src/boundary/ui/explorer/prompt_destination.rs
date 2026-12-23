//! Barra in cima alla finestra del prompt (#184, #204): una sola barra da 34 DIP con la
//! destinazione (agente, stato, modello, sessione, cartella e token di contesto), la scadenza
//! della cache, il file collegato con ● e l'ingranaggio delle impostazioni. Un click sulla
//! destinazione apre il menu dei pane agente della tab.
//!
//! Il contenuto ([`BarShown`]) lo prepara il control (`src/control/app/prompt_destination_glue.rs`)
//! con i soli campi noti. In una finestra stretta la destinazione lascia cadere i campi meno utili
//! ([`fit`]); il tooltip li dà sempre tutti.

use super::prompt_view::FileTag;
use super::prompt_view::layout::TOP_H;
use crate::boundary::platform::gfx::{Draw, hex};
use crate::boundary::ui::widgets;
use crate::entity::i18n::{fill, tr};
use crate::entity::layout::Rect;
use crate::entity::prompt::destination::Field;
use crate::entity::style::glyph::{self, Size, Zone};
use crate::entity::style::{self, tones};
use crate::entity::theme::Theme;

const PAD: f32 = 12.0;
const BAR_H: f32 = TOP_H;
/// Sotto questa altezza la barra si toglie per lasciare posto a «Prima» e «Dopo».
const KEEP: f32 = 140.0;
const ARROW_W: f32 = 20.0;
const GEAR_W: f32 = 24.0;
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

/// Rettangoli cliccabili della barra in cima: destinazione e ingranaggio.
#[derive(Default)]
pub struct TopHits {
    pub pick: Option<Rect>,
    pub gear: Option<Rect>,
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

    /// Disegna la barra in `r` con cache, file collegato e ingranaggio; restituisce le zone
    /// cliccabili (destinazione e ingranaggio).
    pub fn draw(
        &self,
        d: &mut Draw,
        t: &Theme,
        r: Rect,
        hover: Option<(f32, f32)>,
        cache: Option<&(String, bool)>,
        file: Option<&FileTag>,
    ) -> TopHits {
        let mut hits = TopHits::default();
        let Some(shown) = self.shown.as_ref().filter(|_| r.h > 0.0 && r.w > 0.0) else { return hits };
        let o = tones(t);
        d.fill(r.x, r.y, r.w, r.h, hex(o.chrome));
        d.fill(r.x, r.y + r.h - 1.0, r.w, 1.0, hex(o.border));
        let can_choose = !matches!(shown, BarShown::Notice { can_choose: false, .. });
        let gear = (r.w >= 120.0).then(|| {
            Rect::new(r.x + r.w - PAD - GEAR_W, r.y + (r.h - GEAR_W) / 2.0, GEAR_W, GEAR_W)
        });
        let mut right_limit = gear.map_or(r.x + r.w - PAD, |g| g.x - 8.0);
        let file_label = file.map(|f| (f.bar_label(), f.conflict));
        let file_rect = file_label.as_ref().and_then(|(label, conflict)| {
            let lw = d.r.ui_text_width_sized(label, style::FONT_SMALL, false);
            let avail = (right_limit - (r.x + PAD)).max(0.0);
            let fw = lw.min(avail * 0.5);
            (fw >= 24.0).then(|| {
                let fr = Rect::new(right_limit - fw, r.y, fw, r.h);
                right_limit = fr.x - 8.0;
                (fr, *conflict)
            })
        });
        let left_area_w = (right_limit - (r.x + PAD)).max(0.0);
        let cache_text = cache.map(|(s, expired)| (s.as_str(), *expired));
        let cache_w = cache_text.map_or(0.0, |(s, _)| d.r.ui_text_width_sized(s, style::FONT_SMALL, false));
        let reserve_cache = cache_text.is_some() && left_area_w > 170.0;
        let arrow_room = if can_choose { ARROW_W + 10.0 } else { 0.0 };
        let dest_room = if reserve_cache {
            (left_area_w - cache_w - 12.0 - arrow_room).max(60.0).min(left_area_w)
        } else if can_choose {
            (left_area_w - ARROW_W - 4.0).max(0.0)
        } else {
            left_area_w
        };
        let (text, color) = match shown {
            BarShown::Destination(fields) => (
                fit(fields, dest_room, |s| d.r.ui_text_width_sized(s, style::FONT_SMALL, false)),
                t.fg,
            ),
            BarShown::Multi(n) => (fill("Più destinazioni, scelte: {}", &[&n.to_string()]), t.fg),
            BarShown::Notice { text, .. } => (tr(text).to_string(), t.warn),
        };
        let pick = can_choose.then(|| Rect::new(r.x, r.y, (right_limit - r.x).max(0.0), r.h));
        if let Some(p) = pick
            && hover.is_some_and(|(x, y)| p.contains(x, y))
        {
            d.fill(p.x, p.y, p.w, p.h - 1.0, hex(t.accent).with_alpha(0.08));
        }
        let used = d.r.ui_text_width_sized(&text, style::FONT_SMALL, false).min(dest_room);
        d.push_clip(r.x + PAD, r.y, dest_room, r.h);
        let ty = style::center_y(r.y, r.h, 18.0);
        d.ui_text_sized(&text, r.x + PAD, ty, dest_room, 20.0, hex(color), style::FONT_SMALL, false);
        d.pop_clip();
        if can_choose && dest_room > 4.0 {
            let a = Rect::new(r.x + PAD + used + 2.0, r.y + 2.0, ARROW_W, r.h - 4.0);
            widgets::icon_button(d, t, a, glyph::CHEVRON_DOWN, Size::Header, Zone::Chrome, false, hex(t.muted));
        }
        if reserve_cache
            && let Some((ctext, expired)) = cache_text
        {
            let cx = r.x + PAD + used + (if can_choose { ARROW_W + 2.0 } else { 0.0 }) + 10.0;
            let room = (right_limit - cx).max(0.0);
            if room >= 40.0 {
                let color = if expired { t.warn } else { t.muted };
                d.push_clip(cx, r.y, room, r.h);
                d.ui_text_sized(ctext, cx, ty, room + 8.0, 20.0, hex(color), style::FONT_SMALL, false);
                d.pop_clip();
            }
        }
        if let Some((fr, conflict)) = file_rect {
            let label = file_label.as_ref().map(|(l, _)| l.as_str()).unwrap_or("");
            let color = if conflict { t.warn } else { t.fg };
            d.push_clip(fr.x, fr.y, fr.w, fr.h);
            d.ui_text_sized(label, fr.x, ty, fr.w + 8.0, 20.0, hex(color), style::FONT_SMALL, false);
            d.pop_clip();
        }
        if let Some(g) = gear {
            let hov = hover.is_some_and(|(x, y)| g.contains(x, y));
            widgets::icon_button(
                d,
                t,
                g,
                glyph::SETTINGS,
                Size::Header,
                Zone::Chrome,
                hov,
                hex(if hov { t.fg } else { t.muted }),
            );
            hits.gear = Some(g);
        }
        hits.pick = pick;
        hits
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
        assert_eq!(BAR_H, 34.0);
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
