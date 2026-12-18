//! Composizione IME disegnata in linea nel terminale, al posto della finestra di
//! composizione dell'IME. La piattaforma legge dall'IME `GCS_COMPSTR` (testo),
//! `GCS_COMPATTR` (attributi per sotto-segmenti) e `GCS_CURSORPOS` (caret IME) e si
//! disegnano sul cursore del pane; `GCS_RESULTSTR` viene scritto al PTY come UTF-8.
//! La finestra dei candidati resta dell'IME, posizionata da `App::update_ime_pos`.

use super::App;
use crate::control::input::{Event, ImeUpdate, Reply};

/// Stato della composizione in corso, pronto per il disegno.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Composition {
    pub text: String,
    /// Attributi IME allineati ai caratteri (ATTR_INPUT=0, ATTR_TARGET_CONVERTED=1, ...).
    pub attrs: Vec<u8>,
    /// Posizione del caret IME, in caratteri.
    pub caret: usize,
}

impl App {
    /// IME: composizione disegnata in linea sul cursore del pane; i candidati restano nella
    /// finestra dell'IME, posizionata su `update_ime_pos`. Solo quando l'input va al terminale;
    /// altrimenti comportamento predefinito (l'editor ha il proprio caret di sistema).
    pub(super) fn on_ime(&mut self, ev: Event) -> Reply {
        if !self.ime_target() {
            return Reply::Default;
        }
        match ev {
            Event::ImeStart => self.ime_start(),
            Event::ImeComposition(u) => self.ime_update(u),
            Event::ImeEnd => self.ime_end(),
            Event::ImeChar(unit) => self.ime_char(unit),
            _ => {}
        }
        Reply::Handled
    }

    /// True se l'input IME va al terminale (non a editor, rinomina, impostazioni, menu...).
    pub(super) fn ime_target(&self) -> bool {
        self.menu.is_none()
            && self.launcher.is_none()
            && self.search.is_none()
            && self.rename.is_none()
            && self.settings.is_none()
            && !self.env.open
            && !self.explorer.focus_editor()
    }

    /// Inizio della composizione: composizione appena iniziata.
    pub(super) fn ime_start(&mut self) {
        self.ime = Some(Composition::default());
        self.update_ime_pos();
        self.invalidate();
    }

    /// Fine della composizione: composizione finita.
    pub(super) fn ime_end(&mut self) {
        self.ime = None;
        self.invalidate();
    }

    /// Composizione aggiornata: scrive il testo confermato e aggiorna quello da disegnare.
    pub(super) fn ime_update(&mut self, u: ImeUpdate) {
        if let Some(text) = u.result {
            self.high_surrogate = None;
            self.send_input(text.as_bytes());
        }
        self.ime = Some(Composition { text: u.text, attrs: u.attrs, caret: u.caret });
        self.update_ime_pos();
        self.invalidate();
    }

    /// Carattere singolo dall'IME risultato consegnato come singolo carattere (IME senza GCS_RESULTSTR).
    /// Ricompone le coppie surrogate come `App::on_char`.
    pub(super) fn ime_char(&mut self, unit: u16) {
        let unit32 = match unit {
            0xD800..=0xDBFF => {
                self.high_surrogate = Some(unit);
                return;
            }
            0xDC00..=0xDFFF => match self.high_surrogate.take() {
                Some(hi) => 0x10000 + (((hi as u32) - 0xD800) << 10) + (unit as u32 - 0xDC00),
                None => return,
            },
            _ => {
                self.high_surrogate = None;
                unit as u32
            }
        };
        let Some(c) = char::from_u32(unit32) else { return };
        let mut buf = [0u8; 4];
        self.send_input(c.encode_utf8(&mut buf).as_bytes());
    }
}
