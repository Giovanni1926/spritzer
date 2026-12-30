//! Controlli dei pannelli interni con lo stile condiviso (src/entity/style.rs, studio in
//! docs/studi/STUDIO-ESTETICA.md sezione 4): campi, pulsanti, interruttori, elenchi a discesa,
//! titolo e piede dei pannelli, schede a pillola, righe degli elenchi, etichette di sezione.
//! Impostazioni, SQL, SSH, consumo, scorciatoie e coda delle indicizzazioni li disegnano tutti
//! da qui, così l'app ha un solo linguaggio visivo.

use crate::boundary::platform::gfx::{Color, Draw, hex};
use crate::entity::geom::Rect;
use crate::entity::style::glyph::{self, Size, Zone};
use crate::entity::style::{self, Tones};
use crate::entity::theme::{Theme, mix};

/// Aspetto di un pulsante.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Style {
    Normal,
    /// Azione principale (fondo `accent`, testo `onAccent` Semibold).
    Primary,
    /// Azione distruttiva (testo rosso).
    Danger,
}

/// Stato di un campo.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FieldLook {
    pub focused: bool,
    pub hover: bool,
    pub error: bool,
}

/// Riquadro di un campo di testo o di un elenco a discesa: raggio dei controlli, fondo `pane`,
/// bordo `borderStrong`; con il focus bordo `accent` più l'anello sfumato [`ring`]; con un errore
/// bordo `err` (e anello `err` se ha anche il focus).
pub fn field_box(d: &mut Draw, t: &Theme, r: Rect, look: FieldLook) {
    let o = style::tones(t);
    let rad = style::RADIUS_CONTROL;
    d.fill_round(r.x, r.y, r.w, r.h, rad, hex(o.pane));
    let border = if look.error {
        t.err
    } else if look.focused {
        t.accent
    } else if look.hover {
        mix(o.border_strong, t.fg, 0.25)
    } else {
        o.border_strong
    };
    d.outline_round(r.x, r.y, r.w, r.h, rad, hex(border), 1.0);
    if look.focused {
        ring(d, r, rad, hex(border));
    }
}

/// Anello del focus attorno al riquadro `r` (fuori dal suo bordo): largo
/// [`style::FOCUS_RING_W`], del colore `c` attenuato a [`style::FOCUS_RING_ALPHA`].
pub fn ring(d: &mut Draw, r: Rect, radius: f32, c: Color) {
    let g = style::focus_ring(r);
    d.outline_round(g.x, g.y, g.w, g.h, radius + style::FOCUS_RING_W, c.with_alpha(c.a * style::FOCUS_RING_ALPHA), style::FOCUS_RING_W);
}

/// `ChevronDown` da 10 DIP centrato nella zona `r` (elenchi a discesa).
pub fn chevron(d: &mut Draw, r: Rect, c: Color) {
    icon(d, glyph::CHEVRON_DOWN, r, Size::Header, c);
}

/// Glifo `code` della grandezza `size` centrato nella zona `r` (scala delle icone compresa).
pub fn icon(d: &mut Draw, code: char, r: Rect, size: Size, c: Color) {
    d.glyph(code, r.x, r.y, r.w, r.h, size.dip(), c);
}

/// Freccia dell'albero e delle sezioni (`ChevronDownSmall` aperta, `ChevronRightSmall` chiusa)
/// da `size` DIP centrata nella zona `r`: 8 DIP, moltiplicati dal chiamante per la scala degli
/// explorer dove serve.
pub fn tree_arrow(d: &mut Draw, r: Rect, open: bool, size: f32, c: Color) {
    d.glyph(glyph::tree_arrow(open), r.x, r.y, r.w, r.h, size, c);
}

/// Pulsante d'icona, uguale in tutta l'app: sotto il mouse fondo arrotondato (raggio 4) col tono
/// hover della zona `z`, più scuro (o più chiaro) mentre è premuto; poi il glifo `code` da
/// `size` centrato in `r` col colore `c`.
#[allow(clippy::too_many_arguments)]
pub fn icon_button(d: &mut Draw, t: &Theme, r: Rect, code: char, size: Size, z: Zone, hover: bool, c: Color) {
    let pressed = hover && d.primary_down();
    let o = style::tones(t);
    let base = match z {
        Zone::Chrome => o.hover_chrome,
        Zone::Pane => o.hover_pane,
        Zone::Raised => o.hover_raised,
    };
    let bg = if pressed { glyph::button_fill(&o, t.fg, z, true, true).unwrap_or(base) } else { base };
    d.fill_hover(hover, r.x, r.y, r.w, r.h, style::RADIUS_CONTROL, hex(bg));
    icon(d, code, r, size, c);
}

/// Lato del glifo dentro un pulsante con etichetta e spazio fra glifo e testo.
pub const BUTTON_ICON: f32 = 12.0;
pub const BUTTON_ICON_GAP: f32 = 6.0;

fn button_look(d: &mut Draw, t: &Theme, r: Rect, style: Style, enabled: bool, hover: bool, focused: bool) -> (Color, bool) {
    let o = style::tones(t);
    let rad = style::RADIUS_CONTROL;
    // Principale: pieno `accent`. Normale: contorno su fondo `pane` (come i campi), che sotto il
    // mouse si riempie. Distruttiva: contorno e testo `err` su un velo `err`.
    let (bg, border, fg, semibold) = match style {
        Style::Primary if enabled => (hex(t.accent), t.accent, o.on_accent, true),
        Style::Danger if enabled => (hex(mix(o.pane, t.err, 0.10)), mix(o.border_strong, t.err, 0.45), t.err, false),
        _ if enabled => (hex(o.pane), o.border_strong, t.fg, false),
        _ => (hex(o.pane).with_alpha(0.5), o.border, o.disabled, false),
    };
    d.fill_round(r.x, r.y, r.w, r.h, rad, bg);
    if enabled {
        // Hover in dissolvenza (#104): tinta sovrapposta al fondo base.
        let tint = match style {
            Style::Primary => hex(o.on_accent).with_alpha(0.14),
            Style::Danger => hex(t.err).with_alpha(0.14),
            Style::Normal => hex(o.hover_raised),
        };
        d.fill_hover(hover, r.x, r.y, r.w, r.h, rad, tint);
    }
    if style != Style::Primary || !enabled || focused {
        d.outline_round(r.x, r.y, r.w, r.h, rad, hex(if focused { t.accent } else { border }), 1.0);
    }
    if focused {
        ring(d, r, rad, hex(t.accent));
    }
    (hex(fg), semibold)
}

/// Pulsante con hover e focus: alto quanto `r`, raggio 4, bordo `borderStrong`.
#[allow(clippy::too_many_arguments)]
pub fn draw_button(d: &mut Draw, t: &Theme, r: Rect, label: &str, style: Style, enabled: bool, hover: bool, focused: bool) {
    button_content(d, t, r, None, label, style, enabled, hover, focused);
}

/// Pulsante con un glifo `code` (`Size::Column`) a sinistra dell'etichetta: stesso aspetto di
/// [`draw_button`]. Usato dai comandi di SQL e REST/SOAP (Esegui, Invia, Formatta, …).
#[allow(clippy::too_many_arguments)]
pub fn draw_button_icon(d: &mut Draw, t: &Theme, r: Rect, code: char, label: &str, style: Style, enabled: bool, hover: bool, focused: bool) {
    button_content(d, t, r, Some(code), label, style, enabled, hover, focused);
}

/// Larghezza di un pulsante con glifo ed etichetta, con gli stessi rientri di [`draw_button_icon`].
pub fn button_icon_w(d: &Draw, label: &str, semibold: bool) -> f32 {
    d.r.ui_text_width_as(label, style::FONT_BODY, semibold) + BUTTON_ICON + BUTTON_ICON_GAP + 20.0
}

#[allow(clippy::too_many_arguments)]
fn button_content(d: &mut Draw, t: &Theme, r: Rect, glyph_code: Option<char>, label: &str, style: Style, enabled: bool, hover: bool, focused: bool) {
    let (fg, semibold) = button_look(d, t, r, style, enabled, hover, focused);
    let size = style::FONT_BODY;
    let lw = d.r.ui_text_width_as(label, size, semibold);
    let ty = style::center_y(r.y, r.h, 18.0);
    if let Some(code) = glyph_code {
        let total = BUTTON_ICON + BUTTON_ICON_GAP + lw;
        let x0 = r.x + ((r.w - total) / 2.0).max(4.0);
        icon(d, code, Rect::new(x0, r.y, BUTTON_ICON, r.h), Size::Column, fg);
        d.ui_text_as(label, x0 + BUTTON_ICON + BUTTON_ICON_GAP, ty, lw + 4.0, 20.0, fg, size, semibold);
    } else {
        d.ui_text_as(label, r.x + ((r.w - lw) / 2.0).max(4.0), ty, r.w - 4.0, 20.0, fg, size, semibold);
    }
}

/// Interruttore 36×18 con il pista in (`x`, `y`): spento pista `borderStrong` (più marcata sotto
/// il mouse) e pomello chiaro, acceso pista `accent` e pomello `onAccent`. Il focus è l'anello
/// sfumato [`ring`].
pub fn switch(d: &mut Draw, t: &Theme, x: f32, y: f32, on: bool, focused: bool, hover: bool) {
    let o = style::tones(t);
    let (w, h) = (style::SWITCH_W, style::SWITCH_H);
    let track = match (on, hover) {
        (true, false) => t.accent,
        (true, true) => mix(t.accent, o.on_accent, 0.12),
        (false, false) => o.border_strong,
        (false, true) => mix(o.border_strong, t.fg, 0.18),
    };
    d.fill_round(x, y, w, h, h / 2.0, hex(track));
    let k = style::switch_knob(x, y, on);
    // Pomello: sempre il tono più lontano dalla pista (bianco nei temi chiari, `fg` negli scuri).
    let knob = if on { o.on_accent } else if o.dark { t.fg } else { 0xffffff };
    d.fill_round(k.x, k.y, k.w, k.h, k.h / 2.0, hex(knob));
    if focused {
        ring(d, Rect::new(x, y, w, h), h / 2.0, hex(t.accent));
    }
}

/// Fascia del titolo di un pannello `r`: titolo a 24 DIP dal bordo, 14 DIP Semibold, centrato
/// nei 48 DIP, filo `border` sotto lungo tutto il pannello. `w` è lo spazio per il titolo.
pub fn panel_title(d: &mut Draw, t: &Theme, r: Rect, title: &str, w: f32) {
    let o = style::tones(t);
    let h = style::PANEL_TITLE_H;
    d.ui_text_as(title, r.x + style::PANEL_PAD_TITLE, style::center_y(r.y, h, 20.0), w, 22.0, hex(t.fg), style::FONT_TITLE, true);
    d.fill(r.x + 1.0, r.y + h - 1.0, (r.w - 2.0).max(0.0), 1.0, hex(o.border));
}

/// Chiudi (`Cancel` da 10 DIP) centrato nella zona `r` di popup e modali; sotto il mouse fondo
/// `hoverRaised` arrotondato.
pub fn close_button(d: &mut Draw, t: &Theme, r: Rect, hover: bool) {
    icon_button(d, t, r, glyph::CANCEL, Size::Header, Zone::Raised, hover, hex(if hover { t.fg } else { t.muted }));
}

/// Chiudi di una riga o di una tab nella zona `z`: `Cancel` da 10 DIP, rosso sotto il mouse.
pub fn close_glyph(d: &mut Draw, t: &Theme, r: Rect, z: Zone, hover: bool) {
    icon_button(d, t, r, glyph::CANCEL, Size::Header, z, hover, hex(if hover { t.err } else { t.muted }));
}

/// Filo `border` sopra il piede alto `foot_h` del pannello `r`.
pub fn panel_footer(d: &mut Draw, t: &Theme, r: Rect, foot_h: f32) {
    d.fill(r.x + 1.0, r.y + r.h - foot_h, (r.w - 2.0).max(0.0), 1.0, hex(style::tones(t).border));
}

/// Scheda a pillola (schede delle impostazioni): l'attiva è una piastrina `selected` col bordo
/// `border` e il testo `fg` Semibold; le altre hanno il testo secondario e `hoverRaised` sotto
/// il mouse.
pub fn pill_tab(d: &mut Draw, t: &Theme, r: Rect, label: &str, active: bool, hover: bool) {
    let o = style::tones(t);
    let rad = style::RADIUS_CONTROL;
    if active {
        d.fill_round(r.x, r.y, r.w, r.h, rad, hex(o.selected));
        d.outline_round(r.x, r.y, r.w, r.h, rad, hex(o.border_strong).with_alpha(0.6), 1.0);
    } else {
        d.fill_hover(hover, r.x, r.y, r.w, r.h, rad, hex(o.hover_raised));
    }
    let lw = d.r.ui_text_width_as(label, style::FONT_BODY, active);
    let c = hex(if active || hover { t.fg } else { style::secondary(t) });
    d.ui_text_as(label, r.x + ((r.w - lw) / 2.0).max(4.0), style::center_y(r.y, r.h, 18.0), r.w, 20.0, c, style::FONT_BODY, active);
}

/// Fondo di una riga d'elenco: raggio dei controlli; selezionata `selected` (con un filo
/// `accent` attorno se l'elenco ha la tastiera), sotto il mouse `hoverRaised`.
pub fn list_row(d: &mut Draw, t: &Theme, r: Rect, sel: bool, focused: bool, hover: bool) {
    let o = style::tones(t);
    if sel {
        d.fill_hover(false, r.x, r.y, r.w, r.h, style::RADIUS_CONTROL, hex(o.hover_raised));
        d.fill_round(r.x, r.y, r.w, r.h, style::RADIUS_CONTROL, hex(o.selected));
        if focused {
            d.outline_round(r.x, r.y, r.w, r.h, style::RADIUS_CONTROL, hex(t.accent).with_alpha(0.55), 1.0);
        }
    } else {
        d.fill_hover(hover, r.x, r.y, r.w, r.h, style::RADIUS_CONTROL, hex(o.hover_raised));
    }
}

/// Cursore orizzontale: traccia `rail` arrotondata, tratto fino al pollice in `accent`
/// (attenuato senza fuoco), pollice tondo `fg` (accent col mouse sopra o col fuoco) e anello
/// di fuoco attorno al pollice. `frac` (0..=1) è la posizione lungo la traccia.
pub fn slider(d: &mut Draw, t: &Theme, rail: Rect, frac: f32, hover: bool, focused: bool) {
    let o = style::tones(t);
    let f = if frac.is_finite() { frac.clamp(0.0, 1.0) } else { 0.0 };
    let rad = rail.h / 2.0;
    d.fill_round(rail.x, rail.y, rail.w, rail.h, rad, hex(o.border_strong));
    let tx = rail.x + rail.w * f;
    let (fill, knob) = if focused {
        (t.accent, t.accent)
    } else if hover {
        (mix(t.accent, o.border_strong, 0.5), t.accent)
    } else {
        (mix(t.accent, o.border_strong, 0.4), t.fg)
    };
    if tx > rail.x {
        d.fill_round(rail.x, rail.y, tx - rail.x, rail.h, rad, hex(fill));
    }
    let r = 5.5;
    let cy = rail.y + rail.h / 2.0;
    let thumb = Rect::new(tx - r, cy - r, 2.0 * r, 2.0 * r);
    if focused {
        let g = style::focus_ring(thumb);
        d.outline_round(g.x, g.y, g.w, g.h, r + style::FOCUS_RING_W, hex(t.accent).with_alpha(style::FOCUS_RING_ALPHA), style::FOCUS_RING_W);
    }
    d.fill_round(thumb.x, thumb.y, thumb.w, thumb.h, r, hex(knob));
}

/// Etichetta di sezione: 11 DIP Semibold maiuscola (dopo la traduzione).
#[allow(clippy::too_many_arguments)]
pub fn section_label(d: &mut Draw, text: &str, x: f32, y: f32, w: f32, h: f32, c: Color) -> f32 {
    let up = crate::entity::i18n::tr_str(text).to_uppercase();
    d.ui_text_as(&up, x, y, w, h, c, style::FONT_SMALL, true);
    d.r.ui_text_width_as(&up, style::FONT_SMALL, true)
}

/// Pulsante di una barra degli strumenti (SQL, sessioni): raggio 4, sotto il mouse fondo
/// `hoverChrome`, con `outline` il bordo `borderStrong`. Il testo lo disegna il chiamante.
pub fn tool_frame(d: &mut Draw, t: &Theme, r: Rect, hover: bool, outline: bool) {
    let o = style::tones(t);
    let rad = style::RADIUS_CONTROL;
    d.fill_hover(hover, r.x, r.y, r.w, r.h, rad, hex(o.hover_chrome));
    if outline {
        d.outline_round(r.x, r.y, r.w, r.h, rad, hex(o.border_strong), 1.0);
    }
}

/// Pulsante a interruttore di una barra (risorse del database, sessioni, pillole dei filtri):
/// raggio 4; acceso fondo `accentSoft` e bordo `accent`, sotto il mouse `hoverChrome`, altrimenti
/// solo il bordo `borderStrong` (`border` se spento).
pub fn toggle_frame(d: &mut Draw, t: &Theme, r: Rect, active: bool, hover: bool, enabled: bool) {
    let o = style::tones(t);
    let rad = style::RADIUS_CONTROL;
    if active {
        d.fill_hover(false, r.x, r.y, r.w, r.h, rad, hex(o.hover_chrome));
        d.fill_round(r.x, r.y, r.w, r.h, rad, hex(o.accent_soft));
    } else {
        d.fill_hover(hover, r.x, r.y, r.w, r.h, rad, hex(o.hover_chrome));
    }
    let border = if active { t.accent } else if enabled { o.border_strong } else { o.border };
    d.outline_round(r.x, r.y, r.w, r.h, rad, hex(border), 1.0);
}

/// Filo di separazione `border` (orizzontale o verticale).
pub fn rule(d: &mut Draw, t: &Theme, x: f32, y: f32, w: f32, h: f32) {
    d.fill(x, y, w, h, hex(style::tones(t).border));
}

/// Casella di spunta di lato `s` in (`x`, `y`): raggio 4; spuntata fondo `accent` e segno
/// `onAccent`, altrimenti bordo ben visibile (`accent` sotto il mouse).
#[allow(clippy::too_many_arguments)]
pub fn checkbox(d: &mut Draw, t: &Theme, x: f32, y: f32, s: f32, checked: bool, hover: bool, enabled: bool) {
    let o = style::tones(t);
    let rad = (s * 0.25).min(style::RADIUS_CONTROL);
    let k = if enabled { 1.0 } else { 0.45 };
    if checked {
        d.fill_round(x, y, s, s, rad, hex(t.accent).with_alpha(k));
        d.polyline(&[(x + s * 0.24, y + s * 0.52), (x + s * 0.43, y + s * 0.71), (x + s * 0.77, y + s * 0.31)], hex(o.on_accent), Some(1.6));
    } else {
        d.fill_round(x, y, s, s, rad, hex(o.pane).with_alpha(k));
        d.outline_round(x, y, s, s, rad, hex(if hover { t.accent } else { mix(o.border_strong, t.fg, 0.3) }).with_alpha(k), 1.0);
    }
}

/// Cursore sottile di scorrimento di popup, elenchi e card che non hanno la barra trascinabile
/// (scrollbar.rs): 3 DIP a 2 dal bordo destro `right`.
pub fn thin_thumb(d: &mut Draw, t: &Theme, right: f32, y: f32, h: f32) {
    d.fill_round(right - 5.0, y, 3.0, h, 1.5, hex(t.muted).with_alpha(0.55));
}

/// Etichetta di ciò che si trascina, accanto al puntatore (`x`, `y`).
pub fn drag_label(d: &mut Draw, t: &Theme, name: &str, x: f32, y: f32) {
    let w = d.r.ui_text_width(name).min(240.0) + 24.0;
    let r = Rect::new(x + 14.0, y + 12.0, w, style::BUTTON_H);
    surface_with(d, t, r, style::Surface::Popup, Some(t.accent));
    d.push_clip(r.x, r.y, r.w - 8.0, r.h);
    d.ui_text(name, r.x + 12.0, style::center_y(r.y, r.h, 18.0), r.w, 20.0, hex(t.fg));
    d.pop_clip();
}

// ---------- Popup e modali (#101, studio sezione 5) ----------

/// Ombra finta sotto il riquadro `r` della superficie `s`: pila di rettangoli arrotondati neri
/// semitrasparenti (nessun effetto Direct2D), alfa ridotte nei temi chiari.
pub fn shadow(d: &mut Draw, t: &Theme, r: Rect, s: style::Surface) {
    let o = style::tones(t);
    for l in style::shadow_rects(r, s.radius(), s.shadow(), o.shadow_k) {
        d.fill_round(l.rect.x, l.rect.y, l.rect.w, l.rect.h, l.radius, hex(o.shadow).with_alpha(l.alpha));
    }
}

/// Velo uniforme (`base` con l'alfa del tema) su tutta la finestra larga `w` e alta `h`, dietro
/// le modali.
pub fn veil(d: &mut Draw, t: &Theme, w: f32, h: f32) {
    let o = style::tones(t);
    // Un margine attorno alla finestra: durante l'apertura il velo è scostato di 4 DIP come il
    // pannello (#104) e non deve lasciare scoperto il bordo.
    d.fill(-40.0, -40.0, w + 80.0, h + 80.0, hex(o.veil).with_alpha(o.veil_alpha));
}

/// Riquadro di un popup o di una modale: ombra, fondo `raised` arrotondato e bordo
/// `borderStrong` (o `border` se dato, es. `accent` per il suggerimento). Il velo delle modali lo
/// disegna il chiamante con [`veil`], prima.
pub fn surface_with(d: &mut Draw, t: &Theme, r: Rect, s: style::Surface, border: Option<u32>) {
    let o = style::tones(t);
    shadow(d, t, r, s);
    let rad = s.radius();
    d.fill_round(r.x, r.y, r.w, r.h, rad, hex(o.raised));
    d.outline_round(r.x, r.y, r.w, r.h, rad, hex(border.unwrap_or(o.border_strong)), style::BORDER_W);
}

/// [`surface_with`] col bordo `borderStrong`.
pub fn surface(d: &mut Draw, t: &Theme, r: Rect, s: style::Surface) {
    surface_with(d, t, r, s, None);
}

/// Modale `r` sopra il velo della finestra `client` (larghezza, altezza).
pub fn modal(d: &mut Draw, t: &Theme, r: Rect, client: (f32, f32)) {
    veil(d, t, client.0, client.1);
    surface(d, t, r, style::Surface::Modal);
}

/// Toni del tema (scorciatoia per i pannelli che disegnano altro a mano).
pub fn tones(t: &Theme) -> Tones {
    style::tones(t)
}
