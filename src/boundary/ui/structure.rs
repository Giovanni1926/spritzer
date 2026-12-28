//! Elementi della struttura della finestra (#99, docs/studi/STUDIO-ESTETICA.md sezione 3):
//! etichette di sezione delle colonne, righe selezionate arrotondate e tab (terminali in alto e
//! documenti del pannello dell'editor) con lo stesso disegno.
//!
//! Le misure e i toni sono in `src/entity/style.rs`; qui c'è solo il disegno.

use crate::boundary::platform::gfx::{Draw, hex};
use crate::boundary::ui::{es, widgets};
use crate::entity::geom::Color;
use crate::entity::layout::Rect;
use crate::entity::style::{self, TabLook, Tones};
use crate::entity::theme::Theme;

/// Etichetta di sezione delle colonne (Workspace, File, Sessioni, Agenti, Modifiche): Segoe UI
/// Semibold a 11 DIP per `scale` (la scala del testo degli explorer, 1 fuori di lì), tono
/// `section`, centrata in verticale nella fascia (`top`, `h`) e tagliata a `w`. Il testo si
/// scrive com'è (tradotto dal chiamante): niente maiuscolo forzato.
#[allow(clippy::too_many_arguments)]
pub fn section_label(d: &mut Draw, t: &Theme, text: &str, x: f32, top: f32, w: f32, h: f32, scale: f32) {
    let o = style::tones(t);
    // 1 DIP sopra il centro della riga del font: è lì che stanno le lettere rispetto alle icone.
    d.ui_text_sized(text, x, top - 1.0, w.max(0.0), h, hex(o.section), style::FONT_SMALL * scale, true);
}

/// Ordinata del testo degli explorer (12 DIP, riga da 16) centrato nella riga (`y`, `h`).
pub fn row_text_y(y: f32, h: f32) -> f32 {
    y + (h - es(style::ROW_LINE_H)) / 2.0
}

/// Ascissa di titoli e nomi nella colonna che comincia a `col_x`: la stessa in ogni sezione.
pub fn column_text_x(col_x: f32) -> f32 {
    col_x + style::COLUMN_PAD_X + es(style::COLUMN_TEXT_X - style::COLUMN_PAD_X)
}

/// Centro della fascia di frecce e pallini della colonna che comincia a `col_x`.
pub fn column_mark_x(col_x: f32) -> f32 {
    col_x + style::COLUMN_PAD_X + es(style::COLUMN_ARROW_W) / 2.0
}

/// Freccia di una riga o di una sezione (`y`, `h`) nella sua fascia della colonna, spostata di
/// `indent` (livello dell'albero).
#[allow(clippy::too_many_arguments)]
pub fn column_arrow(d: &mut Draw, t: &Theme, col_x: f32, indent: f32, y: f32, h: f32, open: bool) {
    let r = Rect::new(col_x + style::COLUMN_PAD_X + indent, y, es(style::COLUMN_ARROW_W), h);
    widgets::tree_arrow(d, r, open, es(style::glyph::Size::Arrow.dip()), hex(t.muted));
}

/// Cursore della barra di scorrimento sottile al bordo destro di una colonna.
pub fn column_thumb(d: &mut Draw, t: &Theme, col_x: f32, col_w: f32, y: f32, h: f32) {
    d.fill_round(col_x + col_w - 5.0, y, 3.0, h, 1.5, hex(t.muted).with_alpha(0.35));
}

/// Riga di colonna evidenziata (selezionata o sotto il mouse) nella colonna (`col_x`, `col_w`):
/// riquadro rientrato di 4 con raggio 4.
pub fn row_fill(d: &mut Draw, col_x: f32, col_w: f32, y: f32, h: f32, c: Color) {
    let r = style::row_rect(col_x, col_w, y, h);
    d.fill_round(r.x, r.y, r.w, r.h, style::RADIUS_CONTROL, c);
}

/// Riga selezionata: fondo `selected`; con `accent` anche la barretta d'accento a sinistra
/// (riga del file aperto nell'albero e nelle modifiche git).
pub fn row_selected(d: &mut Draw, t: &Theme, col_x: f32, col_w: f32, y: f32, h: f32, accent: bool) {
    let o = style::tones(t);
    row_fill(d, col_x, col_w, y, h, hex(o.selected));
    if accent {
        let a = style::list_accent(style::row_rect(col_x, col_w, y, h));
        d.fill_round(a.x, a.y, a.w, a.h, a.w / 2.0, hex(t.accent));
    }
}

/// Riga sotto il mouse in dissolvenza (#104): `on` = il puntatore è lì in questo frame (`false`
/// disegna la coda della dissolvenza in uscita). Va chiamata a ogni frame per ogni riga che può
/// andare sotto il mouse.
pub fn row_hover(d: &mut Draw, t: &Theme, col_x: f32, col_w: f32, y: f32, h: f32, on: bool) {
    let r = style::row_rect(col_x, col_w, y, h);
    d.fill_hover(on, r.x, r.y, r.w, r.h, style::RADIUS_CONTROL, hex(style::tones(t).hover_chrome));
}

/// Fondo di una tab con l'aspetto `look`: pillola con raggio 4 (`selected` l'attiva,
/// `hover_chrome` sotto il mouse, in dissolvenza) e indicatore d'accento in fondo alla tab attiva
/// (`accent_on` falso: spento in `muted`, per il gruppo non attivo del pannello diviso; `indicator`
/// lo sostituisce quando scorre da una tab all'altra, #104). Restituisce il colore del testo.
pub fn tab_face(d: &mut Draw, t: &Theme, o: &Tones, r: Rect, look: TabLook, accent_on: bool, indicator: Option<Rect>) -> Color {
    match look {
        TabLook::Active => {
            d.fill_hover(false, r.x, r.y, r.w, r.h, style::RADIUS_CONTROL, hex(o.hover_chrome));
            d.fill_round(r.x, r.y, r.w, r.h, style::RADIUS_CONTROL, hex(o.selected));
        }
        TabLook::Hover => d.fill_hover(true, r.x, r.y, r.w, r.h, style::RADIUS_CONTROL, hex(o.hover_chrome)),
        TabLook::Shown | TabLook::Background => d.fill_hover(false, r.x, r.y, r.w, r.h, style::RADIUS_CONTROL, hex(o.hover_chrome)),
    }
    if look == TabLook::Active {
        let i = indicator.unwrap_or_else(|| style::tab_indicator(r));
        d.fill_round(i.x, i.y, i.w, i.h, i.h / 2.0, hex(if accent_on { t.accent } else { t.muted }));
    }
    hex(look.text(t))
}

/// Fondo del pulsante «×» di una tab sotto il mouse: riquadro con raggio 4 in `border`, che si
/// vede sia sul fondo della tab attiva sia su quello di hover.
pub fn tab_close_hover(d: &mut Draw, o: &Tones, cr: Rect) {
    let r = Rect::new(cr.x + 2.0, cr.y + (cr.h - 18.0).max(0.0) / 2.0, (cr.w - 4.0).max(0.0), cr.h.min(18.0));
    d.fill_round(r.x, r.y, r.w, r.h, style::RADIUS_CONTROL, hex(o.border));
}
