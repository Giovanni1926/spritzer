//! Disegno della barra del titolo unica (#103, docs/studi/STUDIO-ESTETICA.md sezione 7): tab
//! dei terminali, pulsanti dell'app e controlli della finestra.
//!
//! La geometria è in `src/entity/titlebar.rs`, le misure in `src/entity/style.rs`; qui c'è solo
//! il disegno. La composizione della barra (quali tab, quali pulsanti accesi) la fa
//! `src/control/app/titlebar.rs`.

use crate::boundary::platform::gfx::{Draw, hex};
use crate::entity::geom::{Color, Rect};
use crate::entity::style::{self, TabLook, Tones};
use crate::entity::style::glyph;
use crate::entity::theme::Theme;
use crate::entity::titlebar::{self as tb, CaptionBtn, CaptionState, Fixed};

/// Una tab dei terminali nella barra: pillola con raggio 6 (`selected` l'attiva con
/// l'indicatore d'accento, `hover_chrome` sotto il mouse), pallino di stato, glifo
/// (terminale o conversazione), nome e «×» (solo sull'attiva e su quella sotto il mouse; rossa sotto il mouse).
#[allow(clippy::too_many_arguments)]
pub fn tab(
    d: &mut Draw,
    t: &Theme,
    o: &Tones,
    r: Rect,
    look: TabLook,
    indicator: Option<Rect>,
    glyph_code: char,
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
    d.glyph(glyph_code, p.glyph.x, p.glyph.y, p.glyph.w, p.glyph.h, tb::TERMINAL_GLYPH_SIZE, fg.with_alpha(0.8));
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
