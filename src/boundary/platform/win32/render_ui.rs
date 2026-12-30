//! Primitive dei controlli dei pannelli (#100, docs/studi/STUDIO-ESTETICA.md sezione 4): contorno
//! arrotondato, testo Segoe UI a una dimensione e un peso dati (titoli 14 DIP Semibold, etichette
//! 11 DIP) e glifi di Segoe Fluent Icons (con ripiego su Segoe MDL2 Assets su Windows 10).
//!
//! I formati DirectWrite si creano una volta e restano in una cache del thread dell'interfaccia
//! (si disegna solo da lì), indicizzata per dimensione e tipo.

use super::{Color, Draw, Font, Renderer, font_face};
use crate::entity::geom::Rect;
use crate::entity::style::glyph;
use std::cell::RefCell;
use std::collections::HashMap;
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
    /// Famiglia del testo dell'interfaccia risolta una volta.
    static UI_FAMILY: RefCell<Option<&'static str>> = const { RefCell::new(None) };
}

/// Nome con cui il resto dell'app chiede il font dell'interfaccia.
const UI_FAMILY_NAME: &str = "Segoe UI";

/// Font dell'interfaccia: Segoe UI Variable (Windows 11, taglio «Text», disegnato per i corpi
/// piccoli e più nitido di Segoe UI) se c'è, altrimenti Segoe UI.
pub(super) fn ui_family(dw: &IDWriteFactory) -> &'static str {
    UI_FAMILY.with(|f| {
        *f.borrow_mut().get_or_insert_with(|| {
            if font_face(dw, "Segoe UI Variable Text", DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_STYLE_NORMAL).is_some() {
                "Segoe UI Variable Text"
            } else {
                UI_FAMILY_NAME
            }
        })
    })
}

/// Famiglia da usare per `family`: chi chiede «Segoe UI» riceve il font dell'interfaccia.
pub(super) fn resolve_family<'a>(dw: &IDWriteFactory, family: &'a str) -> &'a str {
    if family == UI_FAMILY_NAME { ui_family(dw) } else { family }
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
        Kind::Regular => (ui_family(dw), DWRITE_FONT_WEIGHT_NORMAL),
        Kind::Semibold => (ui_family(dw), DWRITE_FONT_WEIGHT_SEMI_BOLD),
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

    /// Unica primitiva delle icone dell'interfaccia: glifo di Segoe Fluent Icons (codici in
    /// `entity::style::glyph`) a `size` DIP (14, 12, 10 o 8 secondo la zona), moltiplicato per la
    /// scala delle icone e centrato nella zona (`x`, `y`, `w`, `h`) con lo spigolo su un DIP
    /// intero ([`glyph::glyph_box`]). La zona è quella cliccabile, che non cambia con la scala.
    #[allow(clippy::too_many_arguments)]
    pub fn glyph(&mut self, code: char, x: f32, y: f32, w: f32, h: f32, size: f32, c: Color) {
        let b = glyph::glyph_box(Rect::new(x, y, w, h), size, self.r.icon_scale);
        let Some(f) = format(&self.r.dwrite, b.w, Kind::Icon) else { return };
        let mut buf = [0u8; 4];
        // Riquadro del testo largo il triplo, con lo stesso centro: il formato centra il glifo
        // in orizzontale e in verticale e nessun tratto viene tagliato.
        self.draw_text(code.encode_utf8(&mut buf), b.x - b.w, b.y - b.h, 3.0 * b.w, 3.0 * b.h, c, &f);
    }

    /// Vero se il tasto principale del mouse è giù (stato della coda dei messaggi): con il
    /// puntatore sopra, il pulsante d'icona si disegna premuto.
    pub fn primary_down(&self) -> bool {
        use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VK_LBUTTON};
        // SAFETY: lettura dello stato dei tasti del thread, senza puntatori.
        unsafe { GetKeyState(VK_LBUTTON.0 as i32) < 0 }
    }
}
