//! Primitive dei controlli dei pannelli (#100, docs/studi/STUDIO-ESTETICA.md sezione 4): contorno
//! arrotondato, testo Segoe UI a una dimensione e un peso dati (titoli 14 DIP Semibold, etichette
//! 11 DIP) e glifi di Segoe Fluent Icons (con ripiego su Segoe MDL2 Assets su Windows 10).
//!
//! I formati DirectWrite si creano una volta e restano in una cache del thread dell'interfaccia
//! (si disegna solo da lì), indicizzata per dimensione e tipo.

use super::{Color, Draw, Font, Renderer, d2d, font_face};
use std::cell::RefCell;
use std::collections::HashMap;
use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
use windows::Win32::Graphics::Direct2D::D2D1_ROUNDED_RECT;
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD,
    DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_WORD_WRAPPING_NO_WRAP, IDWriteFactory,
    IDWriteTextFormat,
};
use windows::core::HSTRING;

/// Tipo di formato in cache.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Kind {
    Regular,
    Semibold,
    /// Glifi delle icone, centrati nel riquadro.
    Icon,
}

thread_local! {
    /// Formati per (dimensione in quarti di DIP, tipo).
    static FORMATS: RefCell<HashMap<(u32, Kind), IDWriteTextFormat>> = RefCell::default();
    /// Famiglia delle icone risolta una volta: Segoe Fluent Icons se c'è, altrimenti MDL2.
    static ICON_FAMILY: RefCell<Option<&'static str>> = const { RefCell::new(None) };
}

fn icon_family(dw: &IDWriteFactory) -> &'static str {
    ICON_FAMILY.with(|f| {
        *f.borrow_mut().get_or_insert_with(|| {
            if font_face(dw, "Segoe Fluent Icons", DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_STYLE_NORMAL).is_some() {
                "Segoe Fluent Icons"
            } else {
                "Segoe MDL2 Assets"
            }
        })
    })
}

fn format(dw: &IDWriteFactory, size: f32, kind: Kind) -> Option<IDWriteTextFormat> {
    let key = ((size * 4.0).round().max(1.0) as u32, kind);
    if let Some(f) = FORMATS.with(|c| c.borrow().get(&key).cloned()) {
        return Some(f);
    }
    let (family, weight) = match kind {
        Kind::Regular => ("Segoe UI", DWRITE_FONT_WEIGHT_NORMAL),
        Kind::Semibold => ("Segoe UI", DWRITE_FONT_WEIGHT_SEMI_BOLD),
        Kind::Icon => (icon_family(dw), DWRITE_FONT_WEIGHT_NORMAL),
    };
    // SAFETY: creazione di un formato DirectWrite con stringhe locali alla chiamata.
    let f = unsafe {
        let f = dw
            .CreateTextFormat(&HSTRING::from(family), None, weight, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, size.max(1.0), &HSTRING::from("en-us"))
            .ok()?;
        f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP).ok()?;
        if kind == Kind::Icon {
            f.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER).ok()?;
            f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER).ok()?;
        }
        f
    };
    FORMATS.with(|c| c.borrow_mut().insert(key, f.clone()));
    Some(f)
}

impl Renderer {
    /// Larghezza di `text` (tradotto) in Segoe UI a `size` DIP, Semibold se `semibold`.
    pub fn ui_text_width_as(&self, text: &str, size: f32, semibold: bool) -> f32 {
        match format(&self.dwrite, size, if semibold { Kind::Semibold } else { Kind::Regular }) {
            Some(f) => self.width_with(text, &f),
            None => self.ui_text_width(text),
        }
    }
}

impl Draw<'_> {
    /// Contorno di un rettangolo arrotondato, tutto dentro il riquadro dato.
    #[allow(clippy::too_many_arguments)]
    pub fn outline_round(&mut self, x: f32, y: f32, w: f32, h: f32, radius: f32, c: Color, width: f32) {
        let half = width / 2.0;
        let rr = D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F { left: x + half, top: y + half, right: x + w - half, bottom: y + h - half },
            radiusX: (radius - half).max(0.0),
            radiusY: (radius - half).max(0.0),
        };
        // SAFETY: pennello e target validi per tutta la durata di `Draw`.
        unsafe {
            self.brush.SetColor(&d2d(c));
            self.target.DrawRoundedRectangle(&rr, self.brush, width, None);
        }
    }

    /// Testo dell'interfaccia (tradotto) in Segoe UI a `size` DIP, Semibold se `semibold`.
    #[allow(clippy::too_many_arguments)]
    pub fn ui_text_as(&mut self, s: &str, x: f32, y: f32, w: f32, h: f32, c: Color, size: f32, semibold: bool) {
        self.text_as(crate::entity::i18n::tr_str(s), x, y, w, h, c, size, semibold);
    }

    /// Come [`Draw::ui_text_as`] ma senza tradurre (nomi scelti dall'utente).
    #[allow(clippy::too_many_arguments)]
    pub fn text_as(&mut self, s: &str, x: f32, y: f32, w: f32, h: f32, c: Color, size: f32, semibold: bool) {
        match format(&self.r.dwrite, size, if semibold { Kind::Semibold } else { Kind::Regular }) {
            Some(f) => self.draw_text(s, x, y, w, h, c, &f),
            None => self.text(s, x, y, w, h, c, Font::Ui),
        }
    }

    /// Glifo di Segoe Fluent Icons (`ChevronDown` = `'\u{E70D}'`, …) a `size` DIP, moltiplicato
    /// per la scala delle icone dell'interfaccia e centrato nel riquadro: le zone cliccabili non
    /// cambiano con la scala.
    #[allow(clippy::too_many_arguments)]
    pub fn glyph(&mut self, code: char, x: f32, y: f32, w: f32, h: f32, size: f32, c: Color) {
        let Some(f) = format(&self.r.dwrite, size * self.r.icon_scale, Kind::Icon) else { return };
        let mut buf = [0u8; 4];
        // Margine attorno al riquadro: un glifo più grande del riquadro resta centrato.
        let m = size;
        self.draw_text(code.encode_utf8(&mut buf), x - m, y - m, w + 2.0 * m, h + 2.0 * m, c, &f);
    }
}
