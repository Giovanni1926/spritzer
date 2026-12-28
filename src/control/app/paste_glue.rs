//! Proposta all'incolla lungo in un pane agente (#139, I-07): un incolla di molte righe, da
//! tastiera o con il tasto destro, aspetta la scelta in un popup sopra il pane: «Apri in Prompt
//! Cleaner» o «Incolla com'è» (anche con Esc).

use super::{App, GAP};
use crate::boundary::platform::gfx::{Draw, hex};
use crate::boundary::ui::header;
use crate::boundary::ui::icons;
use crate::boundary::ui::widgets::{self, Style};
use crate::entity::config::paste_line_count;
use crate::entity::i18n::{fill, tr};
use crate::entity::layout::{PaneId, Rect};
use crate::entity::style::{self, Surface};
use crate::entity::theme::Theme;

const PAD: f32 = 12.0;
const ICON: f32 = 36.0;
const BTN_H: f32 = 28.0;
const BTN_GAP: f32 = 8.0;
const HEIGHT: f32 = PAD + 40.0 + 12.0 + BTN_H + PAD;
/// Distanza dal bordo basso del pane.
const MARGIN: f32 = 12.0;

/// Testo incollato in un pane agente in attesa che l'utente scelga se aprirlo in Prompt Cleaner o
/// incollarlo com'è.
pub(super) struct PendingPaste {
    pub(super) pane: PaneId,
    pub(super) text: String,
}

/// Scelta fatta nella proposta all'incolla lungo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Choice {
    /// Apri il blocco in Prompt Cleaner (I-05, #137).
    OpenInWindow,
    /// Incolla il testo invariato nel pane.
    PasteAsIs,
}

/// Popup della proposta: riquadro, testi e i due pulsanti.
pub(super) struct View {
    pub(super) rect: Rect,
    title: String,
    text: &'static str,
    open: (Rect, &'static str),
    paste: (Rect, &'static str),
}

impl View {
    /// Pulsante sotto `(x, y)`.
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

/// Riquadro largo `w` centrato in basso nel corpo del pane, tenuto dentro la finestra `client`.
fn place(body: Rect, w: f32, client: (f32, f32)) -> Rect {
    let x = (body.x + (body.w - w) / 2.0).min(client.0 - w - 4.0).max(4.0);
    let y = (body.y + body.h - HEIGHT - MARGIN).max(body.y + 4.0);
    Rect::new(x.round(), y.round(), w, HEIGHT)
}

impl App {
    /// Popup della proposta; `None` se non c'è un incolla in attesa o il suo pane non è a vista.
    pub(super) fn paste_proposal_view(&self) -> Option<View> {
        let pending = self.paste_proposal.as_ref()?;
        let pane = self.shown().rects(self.pane_area(), GAP).into_iter().find(|(p, _)| *p == pending.pane).map(|(_, r)| r)?;
        let title = fill("Incolla lungo ({} righe)", &[&paste_line_count(&pending.text).to_string()]);
        let text = tr("Vuoi ripulirlo prima di mandarlo all'agente?");
        let (open, paste) = (tr("Apri in Prompt Cleaner"), tr("Incolla com'è (Esc)"));
        let width = |s: &str, bold: bool| self.renderer.ui_text_width_as(s, style::FONT_BODY, bold);
        let (ow, pw) = (width(open, true) + 28.0, width(paste, false) + 28.0);
        let texts = ICON + 12.0 + width(&title, true).max(width(text, false));
        let w = (texts.max(ow + BTN_GAP + pw) + 2.0 * PAD).ceil();
        let rect = place(header::body_rect(pane), w, self.client_dip());
        let by = rect.y + rect.h - PAD - BTN_H;
        let bx = rect.x + rect.w - PAD - ow;
        Some(View {
            rect,
            title,
            text,
            open: (Rect::new(bx, by, ow, BTN_H), open),
            paste: (Rect::new(bx - BTN_GAP - pw, by, pw, BTN_H), paste),
        })
    }

    /// Vero se `(x, y)` cade sui pulsanti della proposta (manina del cursore).
    pub(super) fn paste_proposal_hit(&self, x: f32, y: f32) -> bool {
        self.paste_proposal_view().is_some_and(|v| v.hit(x, y).is_some())
    }

    /// Click sul popup: esegue il pulsante; vero se il click è stato suo (anche fuori dai pulsanti).
    pub(super) fn paste_proposal_click(&mut self, x: f32, y: f32) -> bool {
        let Some(v) = self.paste_proposal_view() else { return false };
        if let Some(choice) = v.hit(x, y) {
            self.resolve_paste_proposal(choice);
        }
        v.rect.contains(x, y)
    }
}

/// Disegna il popup sopra i pane.
pub(super) fn draw(d: &mut Draw, t: &Theme, v: &View) {
    let r = v.rect;
    widgets::surface(d, t, r, Surface::Popup);
    icons::munaciello(d, r.x + PAD, r.y + PAD + 2.0, ICON, 1.0);
    let (tx, tw) = (r.x + PAD + ICON + 12.0, r.w - 2.0 * PAD - ICON);
    d.ui_text_as(&v.title, tx, r.y + PAD, tw, 20.0, hex(t.fg), style::FONT_BODY, true);
    d.ui_text_as(v.text, tx, r.y + PAD + 20.0, tw, 20.0, hex(crate::entity::style::secondary(t)), style::FONT_BODY, false);
    widgets::draw_button(d, t, v.paste.0, v.paste.1, Style::Normal, true, false, false);
    widgets::draw_button(d, t, v.open.0, v.open.1, Style::Primary, true, false, false);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn popup_sits_at_the_bottom_of_its_pane_and_inside_the_window() {
        let r = place(Rect::new(500.0, 40.0, 600.0, 700.0), 360.0, (1200.0, 800.0));
        assert_eq!((r.x, r.y + r.h), (620.0, 740.0 - MARGIN));
        // Pane stretto sul bordo destro: il popup sporge a sinistra, non fuori dalla finestra.
        let r = place(Rect::new(1000.0, 40.0, 200.0, 700.0), 360.0, (1200.0, 800.0));
        assert!(r.x + r.w <= 1200.0);
        // Pane basso: mai sopra il suo bordo alto.
        assert!(place(Rect::new(0.0, 300.0, 600.0, 50.0), 360.0, (1200.0, 800.0)).y >= 300.0);
    }
}
