//! Vista diff in sola lettura per i file toccati (click sulla sezione MODIFICHE dell'explorer):
//! righe aggiunte su fondo verde, righe tolte su fondo rosso, intestazioni delle differenze in
//! accento. Non è l'editor: niente cursore, niente modifica (`Ctrl+S`/`Ctrl+W` non fanno nulla).

use super::editor::{Btn, KeyOut, HEADER_H, STATUS_H};
use crate::boundary::platform::gfx::{Draw, hex};
use crate::boundary::system::git;
use crate::entity::layout::Rect;
use crate::entity::text::encoding::Encoding;
use crate::entity::theme::Theme;
use std::path::{Path, PathBuf};

/// Tipo di riga del diff unificato.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    /// `@@ … @@` (inizio di un blocco di modifiche).
    Hunk,
    /// Riga aggiunta (`+`).
    Add,
    /// Riga tolta (`-`).
    Del,
    /// Riga di contesto.
    Context,
    /// Intestazione git (`diff --git`, `index`, `---`, `+++`, `Binary files…`).
    Meta,
}

pub struct DiffView {
    pub path: PathBuf,
    lines: Vec<(Kind, String)>,
    error: Option<String>,
    adds: usize,
    dels: usize,
    scroll: f32,
    /// Corpo all'ultimo disegno (per pagina su/giù e scrollbar).
    body: Rect,
}

impl DiffView {
    /// Scorrimento attuale (si limita al contenuto al prossimo disegno).
    pub fn scroll(&self) -> f32 {
        self.scroll
    }

    pub fn set_scroll(&mut self, y: f32) {
        self.scroll = y.max(0.0);
    }

    /// `forced`: codifica ricordata per il file (vince sul rilevamento).
    pub fn open(path: &Path, default: Encoding, forced: Option<Encoding>) -> Self {
        let (lines, error) = match git::file_diff(path, default, forced) {
            Ok(text) => (parse(&text), None),
            Err(e) => (Vec::new(), Some(e)),
        };
        let adds = lines.iter().filter(|(k, _)| *k == Kind::Add).count();
        let dels = lines.iter().filter(|(k, _)| *k == Kind::Del).count();
        Self { path: path.to_path_buf(), lines, error, adds, dels, scroll: 0.0, body: Rect::new(0.0, 0.0, 0.0, 0.0) }
    }

    /// Pulsante sotto il punto (solo ✕ nell'intestazione).
    pub fn button_at(&self, r: Rect, x: f32, y: f32) -> Option<Btn> {
        self.button_rect_at(r, x, y).map(|(b, _)| b)
    }

    /// Come [`DiffView::button_at`], con il rettangolo del pulsante (per il tooltip).
    pub fn button_rect_at(&self, r: Rect, x: f32, y: f32) -> Option<(Btn, Rect)> {
        let (header, _, _) = self.areas(r);
        let b = self.close_btn(header);
        b.contains(x, y).then_some((Btn::Close, b))
    }

    fn areas(&self, r: Rect) -> (Rect, Rect, Rect) {
        let header = Rect::new(r.x, r.y, r.w, HEADER_H);
        let status = Rect::new(r.x, r.y + r.h - STATUS_H, r.w, STATUS_H);
        let body = Rect::new(r.x, r.y + HEADER_H, r.w, (status.y - r.y - HEADER_H).max(0.0));
        (header, body, status)
    }

    fn close_btn(&self, header: Rect) -> Rect {
        Rect::new(header.x + header.w - 32.0, header.y + 6.0, 26.0, header.h - 12.0)
    }

    /// Tasto premuto con la vista diff attiva.
    pub fn key(&mut self, vk: u16, ctrl: bool, _shift: bool, _alt: bool) -> KeyOut {
        if vk == 0x1B {
            return KeyOut::Blur;
        }
        if ctrl {
            // B , = - 0 restano all'app (prefix, impostazioni, zoom del file). Il resto viene
            // scartato: questa vista è in sola lettura.
            return match vk {
                0x42 | 0xBC | 0xBB | 0xBD | 0x30 => KeyOut::Pass,
                _ => KeyOut::Done,
            };
        }
        let page = (self.body.h * 0.9).max(40.0);
        match vk {
            0x21 => self.scroll -= page,
            0x22 => self.scroll += page,
            0x26 => self.scroll -= 40.0,
            0x28 => self.scroll += 40.0,
            0x24 => self.scroll = f32::MIN,
            0x23 => self.scroll = f32::MAX,
            _ => {}
        }
        KeyOut::Done
    }

    /// Rotella: scorre.
    pub fn wheel(&mut self, delta: i32, _horizontal: bool) {
        self.scroll += -(delta as f32) / 120.0 * 60.0;
    }

    pub fn draw(&mut self, d: &mut Draw, r: Rect, t: &Theme, zoom: f32, focused: bool, hover: Option<(f32, f32)>) {
        let (header, body, status) = self.areas(r);
        self.body = body;
        d.push_clip(r.x, r.y, r.w, r.h);
        d.fill(r.x, r.y, r.w, r.h, hex(t.bg));
        // Intestazione: nome del file, conteggi, ✕.
        d.fill(header.x, header.y, header.w, header.h, hex(t.mantle));
        d.fill(header.x, header.y + header.h - 1.0, header.w, 1.0, hex(t.surface));
        if focused {
            d.fill(header.x, header.y + header.h - 2.0, header.w, 2.0, hex(t.accent));
        }
        let name = self.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        d.ui_text(&name, header.x + 14.0, header.y + 9.0, (header.w * 0.5).max(40.0), 18.0, hex(t.fg));
        let counts = format!("+{} −{}", self.adds, self.dels);
        let cw = d.r.ui_text_width(&counts);
        d.ui_text(&counts, header.x + header.w - 44.0 - cw, header.y + 9.0, cw + 4.0, 18.0, hex(t.muted));
        let close = self.close_btn(header);
        let hovered = hover.is_some_and(|(x, y)| close.contains(x, y));
        let c = hex(if hovered { t.fg } else { t.muted });
        crate::boundary::ui::widgets::icon_button(d, t, close, crate::entity::style::glyph::CANCEL, crate::entity::style::glyph::Size::Header, crate::entity::style::glyph::Zone::Chrome, hovered, c);

        // Corpo: righe del diff, aggiunte su fondo verde e tolte su fondo rosso.
        d.push_clip(body.x, body.y, body.w, body.h);
        d.fill(body.x, body.y, body.w, body.h, hex(t.bg));
        let pt = d.r.font_size() * zoom;
        let (adv, ch) = d.r.mono_metrics_pt(pt);
        let cw = adv.max(1.0);
        let px = d.r.dpi / 96.0;
        let lh = ((ch * 1.3) * px).round() / px;
        let total = self.lines.len() as f32 * lh;
        let max_scroll = (total - body.h + lh).max(0.0);
        self.scroll = self.scroll.clamp(0.0, max_scroll);
        if let Some(e) = &self.error {
            d.ui_text(e, body.x + 14.0, body.y + 10.0, body.w - 28.0, 20.0, hex(t.err));
        } else if self.lines.is_empty() {
            let label = crate::entity::i18n::tr("(nessuna differenza)");
            d.ui_text(label, body.x + 14.0, body.y + 10.0, body.w - 28.0, 20.0, hex(t.muted));
        }
        let first = (self.scroll / lh).floor().max(0.0) as usize;
        let last = (first + (body.h / lh).ceil() as usize + 1).min(self.lines.len());
        for (i, (kind, text)) in self.lines.iter().enumerate().take(last).skip(first) {
            let y = body.y + i as f32 * lh - self.scroll;
            if y > body.y + body.h {
                break;
            }
            if y + lh < body.y {
                continue;
            }
            let (fg, band) = match kind {
                Kind::Add => (t.ok, Some(hex(t.ok).with_alpha(0.18))),
                Kind::Del => (t.err, Some(hex(t.err).with_alpha(0.18))),
                Kind::Hunk => (t.accent, Some(hex(t.surface).with_alpha(0.7))),
                Kind::Meta => (t.muted, None),
                Kind::Context => (t.fg, None),
            };
            if let Some(bg) = band {
                d.fill(body.x, y, body.w, lh, bg);
            }
            let ty = y + (lh - ch) / 2.0;
            d.text_pt(text, body.x + 12.0, ty, (text.chars().count() + 2) as f32 * cw, ch, hex(fg), pt, false, false);
        }
        // Barra di scorrimento sottile.
        if total > body.h {
            let h = (body.h * body.h / total).max(28.0);
            let ty = body.y + (body.h - h) * self.scroll / max_scroll.max(1.0);
            d.fill(body.x + body.w - 6.0, ty, 4.0, h, hex(t.muted).with_alpha(0.35));
        }
        d.pop_clip();
        // Barra di stato.
        d.fill(status.x, status.y, status.w, status.h, hex(t.mantle));
        d.fill(status.x, status.y, status.w, 1.0, hex(t.surface));
        let left = format!("diff · {} righe · +{} −{}", self.lines.len(), self.adds, self.dels);
        d.ui_text(&left, status.x + 12.0, status.y + 3.0, status.w * 0.6, status.h, hex(t.muted));
        d.pop_clip();
    }
}

/// Riconosce le righe di un diff unificato (incluse quelle sintetiche dei file non tracciati).
fn parse(text: &str) -> Vec<(Kind, String)> {
    let mut out = Vec::new();
    for line in text.lines().map(|l| l.trim_end_matches('\r')) {
        let kind = if line.starts_with("@@") {
            Kind::Hunk
        } else if line.starts_with('+') {
            Kind::Add
        } else if line.starts_with('-') {
            Kind::Del
        } else if line.starts_with("diff ")
            || line.starts_with("index ")
            || line.starts_with("new file")
            || line.starts_with("deleted file")
            || line.starts_with("old mode")
            || line.starts_with("new mode")
            || line.starts_with("similarity")
            || line.starts_with("rename ")
            || line.starts_with("Binary files")
            || line.starts_with("\\ No newline")
        {
            Kind::Meta
        } else {
            Kind::Context
        };
        // `--- a/x` e `+++ b/x` sono intestazioni, non righe tolte/aggiunte.
        let kind = if line.starts_with("--- ") || line.starts_with("+++ ") { Kind::Meta } else { kind };
        out.push((kind, line.to_string()));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_unified_diff() {
        let d = parse("diff --git a/x b/x\nindex 1..2\n--- a/x\n+++ b/x\n@@ -1,2 +1,2 @@\n context\n-old\n+new\n");
        let kinds: Vec<Kind> = d.iter().map(|(k, _)| *k).collect();
        assert_eq!(
            kinds,
            vec![Kind::Meta, Kind::Meta, Kind::Meta, Kind::Meta, Kind::Hunk, Kind::Context, Kind::Del, Kind::Add]
        );
        assert_eq!(d[6].1, "-old");
        assert_eq!(d[7].1, "+new");
    }
}
