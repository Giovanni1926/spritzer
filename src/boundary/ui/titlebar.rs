//! Disegno della barra del titolo unica (#103, docs/studi/STUDIO-ESTETICA.md sezione 7): icona
//! dell'app, tab dei terminali, pulsanti dell'app e controlli della finestra.
//!
//! La geometria è in `src/entity/titlebar.rs`, le misure in `src/entity/style.rs`; qui c'è solo
//! il disegno. La composizione della barra (quali tab, quali pulsanti accesi) la fa
//! `src/control/app/titlebar.rs`.

use crate::boundary::platform::gfx::{Draw, decode_image, hex};
use crate::entity::geom::{Color, Raster, Rect};
use crate::entity::style::{self, TabLook, Tones};
use crate::entity::style::glyph;
use crate::entity::theme::Theme;
use crate::entity::titlebar::{self as tb, CaptionBtn, CaptionState, Fixed};
use std::sync::Arc;

/// Icona dell'app (la stessa dell'eseguibile, 256×256), ridotta una volta per grandezza.
const APP_PNG: &[u8] = include_bytes!("../../../assets/spritzer-256.png");

/// Icona decodificata a piena grandezza: `None` finché non serve, `Some(None)` se la
/// decodifica è fallita.
type FullIcon = Option<Option<Raster>>;

thread_local! {
    static ICON_FULL: std::cell::RefCell<FullIcon> = const { std::cell::RefCell::new(None) };
    /// Copie ridotte, per lato in pixel.
    static ICON_SMALL: std::cell::RefCell<Vec<(u32, Arc<Raster>)>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Icona dell'app nel riquadro `r` (DIP), ridotta con la media dei pixel alla grandezza fisica
/// del riquadro (`px_per_dip` = DPI / 96): nitida a ogni DPI.
pub fn app_icon(d: &mut Draw, r: Rect, px_per_dip: f32) {
    let side = (r.w * px_per_dip).round().max(1.0) as u32;
    let img = ICON_SMALL.with(|cache| {
        let mut cache = cache.borrow_mut();
        if let Some((_, img)) = cache.iter().find(|(s, _)| *s == side) {
            return Some(img.clone());
        }
        let small = ICON_FULL.with(|full| {
            let mut full = full.borrow_mut();
            // La decodifica (WIC) usa COM in modalità libera: su un thread a parte, così il thread
            // dell'interfaccia resta a thread singolo per i dialoghi e il trascinamento OLE.
            let full = full.get_or_insert_with(|| std::thread::spawn(|| decode_image(APP_PNG).ok()).join().ok().flatten());
            Some(Arc::new(downscale(full.as_ref()?, side, px_per_dip)))
        })?;
        cache.push((side, small.clone()));
        Some(small)
    });
    if let Some(img) = img {
        d.image(&img, r.x, r.y, r.w, r.h, 1.0);
    }
}

/// Riduce `src` (quadrata o no) a `side`×`side` pixel con la media dei pixel di ogni cella:
/// niente aliasing come con l'interpolazione lineare di una riduzione forte.
pub fn downscale(src: &Raster, side: u32, scale: f32) -> Raster {
    let side = side.max(1);
    let mut pixels = vec![0u8; (side * side * 4) as usize];
    for oy in 0..side {
        let (y0, y1) = cell(oy, side, src.h);
        for ox in 0..side {
            let (x0, x1) = cell(ox, side, src.w);
            let mut acc = [0u32; 4];
            for y in y0..y1 {
                for x in x0..x1 {
                    let i = ((y * src.w + x) * 4) as usize;
                    for (k, a) in acc.iter_mut().enumerate() {
                        *a += src.pixels.get(i + k).copied().unwrap_or(0) as u32;
                    }
                }
            }
            let n = ((y1 - y0) * (x1 - x0)).max(1);
            let o = ((oy * side + ox) * 4) as usize;
            for k in 0..4 {
                pixels[o + k] = (acc[k] / n) as u8;
            }
        }
    }
    Raster { w: side, h: side, pixels, scale }
}

/// Celle sorgenti `[a, b)` della cella `i` di `n` su `len` pixel (almeno una).
fn cell(i: u32, n: u32, len: u32) -> (u32, u32) {
    let a = (i as u64 * len as u64 / n as u64) as u32;
    let b = ((i as u64 + 1) * len as u64 / n as u64) as u32;
    (a.min(len.saturating_sub(1)), b.max(a + 1).min(len))
}

/// Titolo della finestra in `muted` (`disabled` con la finestra inattiva) nello spazio `r`,
/// accorciato con «…».
pub fn title_text(d: &mut Draw, t: &Theme, r: Rect, text: &str, active: bool) {
    if r.w < 24.0 || text.is_empty() {
        return;
    }
    let o = style::tones(t);
    let fit = crate::control::workspace::fit_text(text, r.w, |s: &str| d.r.ui_text_width(s));
    d.text(&fit, r.x, style::text_top(r.y, r.h), r.w, r.h, hex(if active { t.muted } else { o.disabled }), crate::boundary::platform::gfx::Font::Ui);
}

/// Una tab dei terminali nella barra: pillola con raggio 6 (`selected` l'attiva con
/// l'indicatore d'accento, `hover_chrome` sotto il mouse), pallino di stato, glifo del
/// terminale, nome e «×» (solo sull'attiva e su quella sotto il mouse; rossa sotto il mouse).
#[allow(clippy::too_many_arguments)]
pub fn tab(
    d: &mut Draw,
    t: &Theme,
    o: &Tones,
    r: Rect,
    look: TabLook,
    indicator: Option<Rect>,
    label: &str,
    dot: Option<Color>,
    close: Option<bool>,
) {
    // Fondo in dissolvenza (#104); sull'attiva l'eventuale coda dell'hover resta sotto la pillola.
    match look {
        TabLook::Active => {
            d.fill_hover(false, r.x, r.y, r.w, r.h, style::RADIUS_POPUP, hex(o.hover_chrome));
            d.fill_round(r.x, r.y, r.w, r.h, style::RADIUS_POPUP, hex(o.selected));
        }
        TabLook::Hover => d.fill_hover(true, r.x, r.y, r.w, r.h, style::RADIUS_POPUP, hex(o.hover_chrome)),
        TabLook::Shown | TabLook::Background => d.fill_hover(false, r.x, r.y, r.w, r.h, style::RADIUS_POPUP, hex(o.hover_chrome)),
    }
    if look == TabLook::Active {
        let i = indicator.unwrap_or_else(|| style::tab_indicator(r));
        d.fill_round(i.x, i.y, i.w, i.h, i.h / 2.0, hex(t.accent));
    }
    let fg = hex(look.text(t, o));
    let p = tb::tab_parts(r);
    if let Some(c) = dot {
        d.ellipse(p.dot.0, p.dot.1, style::TAB_DOT / 2.0, style::TAB_DOT / 2.0, c, None);
    }
    d.glyph(tb::GLYPH_TERMINAL, p.glyph.x, p.glyph.y, p.glyph.w, p.glyph.h, tb::TERMINAL_GLYPH_SIZE, fg.with_alpha(0.8));
    let fit = crate::control::workspace::fit_text(label, p.label.w, |s: &str| d.r.ui_text_width(s));
    d.push_clip(p.label.x, r.y, p.label.w, r.h);
    d.text(&fit, p.label.x, style::text_top(r.y, r.h), p.label.w + 4.0, r.h, fg, crate::boundary::platform::gfx::Font::Ui);
    d.pop_clip();
    if let Some(over) = close {
        let c = p.close;
        if over {
            let bg = if d.primary_down() { crate::entity::theme::mix(o.border, t.fg, glyph::PRESS_K) } else { o.border };
            d.fill_round(c.x, c.y, c.w, c.h, style::RADIUS_CONTROL, hex(bg));
        }
        d.glyph(glyph::CANCEL, c.x, c.y, c.w, c.h, style::ICON_S, hex(if over { t.err } else { fg_of(t, look) }));
    }
}

fn fg_of(t: &Theme, look: TabLook) -> u32 {
    if look == TabLook::Active { t.fg } else { t.muted }
}

/// Pulsante della barra (pulsanti dell'app, «+», menu, «» N»): fondo `hover_chrome` con raggio
/// 4 sotto il mouse o aperto. Restituisce il colore del contenuto: `accent` se acceso, `fg`
/// sotto il mouse, `muted` altrimenti (`disabled` con la finestra inattiva).
pub fn button(d: &mut Draw, t: &Theme, o: &Tones, r: Rect, hover: bool, on: bool, active: bool) -> Color {
    let pressed = hover && d.primary_down();
    let bg = glyph::button_fill(o, t.fg, glyph::Zone::Chrome, true, pressed).unwrap_or(o.hover_chrome);
    d.fill_hover(hover, r.x, r.y, r.w, r.h, style::RADIUS_CONTROL, hex(bg));
    hex(if on {
        t.accent
    } else if hover {
        t.fg
    } else if active {
        t.muted
    } else {
        o.disabled
    })
}

/// Separatore `border` da 1×16 fra pulsanti dell'app e controlli della finestra.
pub fn separator(d: &mut Draw, o: &Tones, r: Rect) {
    d.fill(r.x, r.y, r.w, r.h, hex(o.border));
}

/// I tre controlli della finestra (46×36): riduci, ingrandisci o ripristina, chiudi. Sotto il
/// mouse `hover_chrome` («Chiudi» `#c42b1c` con glifo bianco), premuto `selected`; con la
/// finestra inattiva i glifi sono `disabled`.
pub fn caption_buttons(d: &mut Draw, t: &Theme, o: &Tones, f: &Fixed, s: CaptionState) {
    let max_glyph = if s.maximized { tb::GLYPH_RESTORE } else { tb::GLYPH_MAXIMIZE };
    for (b, r, g) in [(CaptionBtn::Minimize, f.minimize, tb::GLYPH_MINIMIZE), (CaptionBtn::Maximize, f.maximize, max_glyph), (CaptionBtn::Close, f.close, tb::GLYPH_CLOSE)] {
        let hover = s.hover == Some(b);
        let pressed = hover && s.pressed == Some(b);
        let hover_col = if b == CaptionBtn::Close { o.close_hover } else { o.hover_chrome };
        if pressed {
            d.fill_hover(false, r.x, r.y, r.w, r.h, 0.0, hex(hover_col));
            let c = match b {
                CaptionBtn::Close => hex(o.close_hover).with_alpha(0.8),
                _ => hex(o.selected),
            };
            d.fill(r.x, r.y, r.w, r.h, c);
        } else {
            d.fill_hover(hover, r.x, r.y, r.w, r.h, 0.0, hex(hover_col));
        }
        let glyph = if b == CaptionBtn::Close && hover {
            hex(o.close_hover_glyph)
        } else if hover {
            hex(t.fg)
        } else {
            hex(if s.active { t.fg } else { o.disabled })
        };
        d.glyph(g, r.x, r.y, r.w, r.h, style::ICON_S, glyph);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// La media dei pixel: un'immagine 4×4 a quadranti ridotta a 2×2 tiene i quattro colori,
    /// ridotta a 1×1 ne fa la media; mai celle vuote anche ingrandendo.
    #[test]
    fn downscale_averages_cells() {
        let mut px = Vec::new();
        for y in 0..4u32 {
            for x in 0..4u32 {
                let v = match (x < 2, y < 2) {
                    (true, true) => 0,
                    (false, true) => 40,
                    (true, false) => 80,
                    (false, false) => 120,
                };
                px.extend_from_slice(&[v, v, v, 255]);
            }
        }
        let src = Raster { w: 4, h: 4, pixels: px, scale: 1.0 };
        let half = downscale(&src, 2, 1.0);
        assert_eq!((half.w, half.h), (2, 2));
        assert_eq!([half.pixels[0], half.pixels[4], half.pixels[8], half.pixels[12]], [0, 40, 80, 120]);
        let one = downscale(&src, 1, 1.0);
        assert_eq!(&one.pixels, &[60, 60, 60, 255]);
        let big = downscale(&src, 8, 2.0);
        assert_eq!((big.w, big.pixels[3], big.scale), (8, 255, 2.0));
    }
}
