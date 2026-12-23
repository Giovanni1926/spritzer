//! Indicatore «⬆ x.y.z» in fondo a destra nella barra di stato quando c'è una versione nuova di
//! spritzer (src/boundary/system/update.rs); un click chiede conferma, avvia l'installazione in
//! una finestra PowerShell e chiude spritzer, che si riapre aggiornato.

use super::{App, STATUS_H};
use crate::boundary::platform::gfx::{Draw, hex};
use crate::boundary::platform::window::PromptColors;
use crate::boundary::system::update;
use crate::entity::layout::Rect;
use crate::entity::theme::Theme;

impl App {
    /// Rettangolo (DIP) e testo dell'indicatore; `None` se non c'è una versione nuova.
    pub(super) fn update_badge(&self) -> Option<(Rect, String)> {
        let v = self.updater.available()?;
        let label = format!("⬆ {v}");
        let (w, h) = self.client_dip();
        let bw = self.renderer.ui_text_width(&label) + 16.0;
        Some((Rect::new(w - bw - 4.0, h - STATUS_H, bw, STATUS_H), label))
    }

    /// Testo del tooltip dell'indicatore.
    pub(super) fn update_tip(&self) -> String {
        let v = self.updater.available().unwrap_or_default();
        crate::entity::i18n::fill("Nuova versione di spritzer: {} (in uso {}). Clic per aggiornare", &[&v, update::CURRENT])
    }

    /// Click sull'indicatore: conferma, installazione e chiusura.
    pub(super) fn update_click(&mut self) {
        let Some(v) = self.updater.available() else { return };
        let t = self.theme;
        let colors = PromptColors { bg: t.mantle, fg: t.fg, muted: t.muted, field: t.surface, accent: t.accent, warn: t.warn, err: t.err };
        let text = crate::entity::i18n::fill(
            "È disponibile spritzer {} (in uso {}).\n\nSpritzer si chiuderà: una finestra PowerShell scaricherà e verificherà la nuova versione, la installerà e riaprirà spritzer. Shell e agenti aperti verranno chiusi; il layout resta salvato.",
            &[&v, update::CURRENT],
        );
        if !self.win.confirm(crate::entity::i18n::tr("Aggiornare spritzer?"), &text, crate::entity::i18n::tr("Aggiorna"), colors) {
            return;
        }
        if !self.confirm_close() || !self.prompt_file_confirm_quit() || !self.explorer.confirm_quit() {
            return;
        }
        match update::start_install(&v) {
            Ok(()) => {
                self.save();
                self.win.quit();
            }
            Err(e) => {
                self.status_msg = crate::entity::i18n::fill("aggiornamento: {}", &[&e]);
                self.invalidate();
            }
        }
    }
}

/// Disegna l'indicatore (pillola con l'accento del tema).
pub(super) fn draw(d: &mut Draw, t: &Theme, badge: &Option<(Rect, String)>) {
    if let Some((r, label)) = badge {
        d.fill(r.x, r.y + 2.0, r.w, r.h - 4.0, hex(t.accent));
        d.ui_text(label, r.x + 8.0, crate::entity::style::text_top(r.y, r.h), r.w, r.h, hex(t.base));
    }
}
