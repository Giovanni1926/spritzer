//! Proposta all'incolla lungo in un pane agente (#139, I-07): un incolla di molte righe aspetta
//! la scelta e la barra di stato propone «Apri nella finestra» o «Incolla com'è» (anche con Esc).

use super::{App, STATUS_H};
use crate::boundary::platform::gfx::{Draw, hex};
use crate::entity::layout::Rect;
use crate::entity::style;
use crate::entity::theme::Theme;

/// Testo incollato in un pane agente in attesa che l'utente scelga se aprirlo nella finestra del
/// prompt o incollarlo com'è.
pub(super) struct PendingPaste {
    pub(super) text: String,
}

/// Scelta fatta nella proposta all'incolla lungo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Choice {
    /// Apri il blocco nella finestra del prompt (I-05, #137).
    OpenInWindow,
    /// Incolla il testo invariato nel pane.
    PasteAsIs,
}

/// Vista della proposta: messaggio e i due pulsanti della barra di stato.
pub(super) struct View {
    pub(super) msg: String,
    pub(super) open: (Rect, String),
    pub(super) paste: (Rect, String),
}

impl View {
    /// Vero se `(x, y)` cade su uno dei due pulsanti.
    fn hit(&self, x: f32, y: f32) -> Option<Choice> {
        if self.open.0.contains(x, y) {
            Some(Choice::OpenInWindow)
        } else if self.paste.0.contains(x, y) {
            Some(Choice::PasteAsIs)
        } else {
            None
        }
    }
}

impl App {
    /// Vista della proposta nella barra di stato; `None` se non c'è un incolla in attesa.
    pub(super) fn paste_proposal_view(&self) -> Option<View> {
        let pending = self.paste_proposal.as_ref()?;
        let (_, h) = self.client_dip();
        let bar_y = h - STATUS_H;
        let lines = crate::entity::config::paste_line_count(&pending.text).to_string();
        let msg = crate::entity::i18n::fill("Incolla lungo ({} righe):", &[&lines]);
        let open_label = crate::entity::i18n::tr("Apri nella finestra").to_string();
        let paste_label = crate::entity::i18n::tr("Incolla com'è").to_string();
        let mw = self.renderer.ui_text_width(&msg);
        let ow = self.renderer.ui_text_width(&open_label) + 20.0;
        let pw = self.renderer.ui_text_width(&paste_label) + 20.0;
        let bx = style::STATUS_PAD_X + mw + 12.0;
        let by = bar_y + 4.0;
        let bh = STATUS_H - 8.0;
        Some(View {
            msg,
            open: (Rect::new(bx, by, ow, bh), open_label),
            paste: (Rect::new(bx + ow + 6.0, by, pw, bh), paste_label),
        })
    }

    /// Vero se `(x, y)` cade sui pulsanti della proposta (manina del cursore).
    pub(super) fn paste_proposal_hit(&self, x: f32, y: f32) -> bool {
        self.paste_proposal_view().is_some_and(|v| v.hit(x, y).is_some())
    }

    /// Click sui pulsanti della proposta; vero se il click è stato suo.
    pub(super) fn paste_proposal_click(&mut self, x: f32, y: f32) -> bool {
        let Some(v) = self.paste_proposal_view() else { return false };
        let Some(choice) = v.hit(x, y) else { return false };
        self.resolve_paste_proposal(choice);
        true
    }
}

/// Disegna messaggio e pulsanti della proposta al posto del testo normale della barra di stato.
pub(super) fn draw(d: &mut Draw, t: &Theme, v: &View, client_h: f32) {
    let y = client_h - STATUS_H;
    d.ui_text(&v.msg, style::STATUS_PAD_X, style::text_top(y, STATUS_H), 10000.0, STATUS_H, hex(t.fg));
    draw_button(d, t, v.open.0, &v.open.1, true);
    draw_button(d, t, v.paste.0, &v.paste.1, false);
}

/// Pulsante della proposta: pillola piena d'accento per «Apri nella finestra», bordo neutro per
/// «Incolla com'è».
fn draw_button(d: &mut Draw, t: &Theme, r: Rect, label: &str, primary: bool) {
    if primary {
        d.fill(r.x, r.y, r.w, r.h, hex(t.accent));
        d.ui_text(label, r.x + 10.0, style::text_top(r.y, r.h), r.w - 20.0, r.h, hex(t.base));
    } else {
        d.fill(r.x, r.y, r.w, r.h, hex(t.surface));
        d.outline(r.x, r.y, r.w, r.h, hex(style::tones(t).border_strong), 1.0);
        d.ui_text(label, r.x + 10.0, style::text_top(r.y, r.h), r.w - 20.0, r.h, hex(t.fg));
    }
}
