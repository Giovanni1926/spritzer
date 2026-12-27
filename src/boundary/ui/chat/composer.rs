//! Campo per scrivere all'agente e riga di stato che gli sta sopra.
//!
//! Punto di innesto di #247: per ora il campo è minimo, con il cursore sempre in fondo al testo,
//! senza selezione, annulla, cronologia né coda modificabile. I tasti li smista
//! `src/control/app/chat_input_glue.rs`.

use super::UI_FONT;
use crate::boundary::platform::gfx::{Draw, Renderer, TextLayout, TextRun, hex, range_rects};
use crate::boundary::ui::blink;
use crate::entity::chat::{Activity, Conversation, Engine};
use crate::entity::geom::Rect;
use crate::entity::i18n::{fill, tr, tr_str};
use crate::entity::style::{DOT, FONT_BODY, FONT_SMALL, HEADER_GAP, RADIUS_POPUP, tones};
use crate::entity::theme::{Theme, state_color};

const FONT: f32 = 13.0;
const PAD_X: f32 = 12.0;
const PAD_Y: f32 = 9.0;
/// Altezza del campo con una riga sola.
pub const MIN_H: f32 = 38.0;

/// Segnaposto dopo il testo: dà una posizione al cursore anche dopo un a capo finale.
const TAIL: char = '\u{200b}';

/// Testo impaginato con la posizione del cursore, relativa all'origine del testo.
struct Laid {
    text: TextLayout,
    h: f32,
    caret: (f32, f32, f32),
}

#[derive(Default)]
pub struct Composer {
    text: String,
    laid: Option<Laid>,
}

impl Composer {
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Aggiunge testo scritto o incollato: a capo uniformati, senza caratteri di controllo.
    pub fn insert(&mut self, text: &str) {
        let text = text.replace("\r\n", "\n").replace('\r', "\n");
        self.text.extend(text.chars().filter(|c| !c.is_control() || matches!(c, '\n' | '\t')));
    }

    pub fn backspace(&mut self) {
        self.text.pop();
    }

    /// Prende il messaggio da mandare e svuota il campo; `None` (e il campo resta com'è) se è
    /// vuoto.
    pub fn take(&mut self) -> Option<String> {
        if self.text.trim().is_empty() {
            return None;
        }
        Some(std::mem::take(&mut self.text).trim_end().to_string())
    }

    /// Impagina il testo (e quello in composizione dall'IME, sottolineato) per un campo largo
    /// `width`; restituisce l'altezza che servirebbe al campo.
    pub fn layout(&mut self, r: &Renderer, width: f32, composing: Option<&str>) -> f32 {
        let composing = composing.unwrap_or("");
        let start = self.text.encode_utf16().count() as u32;
        let len = composing.encode_utf16().count() as u32;
        let run = TextRun { start, len, underline: true, ..TextRun::default() };
        let runs = if len > 0 { std::slice::from_ref(&run) } else { &[] };
        let shown = format!("{}{composing}{TAIL}", self.text);
        self.laid = r.text_layout(&shown, UI_FONT, FONT, false, (width - 2.0 * PAD_X).max(1.0), true, runs).map(|(text, h)| {
            let caret = range_rects(&text, start + len, 1).last().map_or((0.0, 0.0, h), |&(x, y, _, h)| (x, y, h));
            Laid { text, h, caret }
        });
        self.laid.as_ref().map_or(MIN_H, |l| (l.h + 2.0 * PAD_Y).max(MIN_H))
    }

    /// Origine del testo nel campo `area`: se non ci sta tutto si vede la fine, dove si scrive.
    fn origin(&self, area: Rect) -> (f32, f32) {
        let h = self.laid.as_ref().map_or(0.0, |l| l.h);
        (area.x + PAD_X, area.y + PAD_Y + (area.h - 2.0 * PAD_Y - h).min(0.0))
    }

    /// Cursore nella finestra (DIP): lì sotto va la finestra dei candidati dell'IME.
    pub fn caret(&self, area: Rect) -> Option<Rect> {
        let (x, y) = self.origin(area);
        self.laid.as_ref().map(|l| Rect::new(x + l.caret.0, y + l.caret.1, 1.0, l.caret.2))
    }

    pub fn draw(&self, d: &mut Draw, t: &Theme, area: Rect, engine: Engine, conv: &Conversation, focused: bool) {
        if area.h <= 0.0 {
            return;
        }
        let o = tones(t);
        d.fill_round(area.x, area.y, area.w, area.h, RADIUS_POPUP, hex(o.raised));
        d.outline_round(area.x, area.y, area.w, area.h, RADIUS_POPUP, hex(if focused { t.accent } else { o.border_strong }), 1.0);
        let (x, y) = self.origin(area);
        d.push_clip(area.x + 1.0, area.y + 1.0, (area.w - 2.0).max(0.0), (area.h - 2.0).max(0.0));
        let empty = self.text.is_empty() && self.laid.as_ref().is_none_or(|l| l.caret.0 == 0.0);
        if empty {
            let hint = if conv.turn_started().is_some() { tr("Scrivi ancora: parte quando ha finito").to_string() } else { fill("Scrivi a {}", &[engine.name()]) };
            d.ui_text_sized(&hint, x + 1.0, area.y, (area.w - 2.0 * PAD_X).max(0.0), area.h, hex(t.muted), FONT, false);
        } else if let Some(l) = &self.laid {
            d.layout(&l.text, x, y, hex(t.fg));
        }
        if focused
            && blink::show(true)
            && let Some(c) = self.caret(area)
        {
            d.fill(c.x, c.y, 1.5, c.h, hex(t.accent));
        }
        d.pop_clip();
    }
}

/// Che cosa sta succedendo, per la riga sopra il campo; `None` quando non c'è niente da dire.
fn status_text(conv: &Conversation) -> Option<String> {
    let mut text = match conv.activity() {
        Activity::Working if conv.is_interrupting() => tr("Si sta fermando…").to_string(),
        Activity::Working => conv.status().map_or_else(|| tr("Al lavoro").to_string(), |s| tr_str(s).to_string()),
        Activity::Waiting => tr("In attesa di una tua risposta").to_string(),
        Activity::New | Activity::Done | Activity::Interrupted | Activity::Failed => String::new(),
    };
    let queued = conv.queue().len();
    if queued > 0 {
        if !text.is_empty() {
            text.push_str(" · ");
        }
        text.push_str(&fill("messaggi in coda: {}", &[&queued.to_string()]));
    }
    (!text.is_empty()).then_some(text)
}

/// Riga di stato: attività a sinistra, tasti utili a destra.
pub fn draw_status(d: &mut Draw, t: &Theme, area: Rect, conv: &Conversation) {
    if area.h <= 0.0 {
        return;
    }
    let busy = conv.turn_started().is_some();
    let keys = tr(if busy { "Esc interrompe" } else { "Invio manda · Shift+Invio va a capo" });
    let kw = d.r.ui_text_width_sized(keys, FONT_SMALL, false);
    let text = status_text(conv);
    let left = text.as_ref().map_or(0.0, |s| DOT + HEADER_GAP + d.r.ui_text_width_sized(s, FONT_BODY, false));
    d.push_clip(area.x, area.y, area.w, area.h);
    if let Some(s) = text {
        // A turno fermo il pallino è spento: resta solo l'avviso dei messaggi in coda.
        let state = match conv.activity() {
            Activity::Working => Some("working"),
            Activity::Waiting => Some("blocked"),
            _ => None,
        };
        d.ellipse(area.x + DOT / 2.0, area.cy(), DOT / 2.0, DOT / 2.0, state_color(t, state).unwrap_or(hex(t.muted)), None);
        let x = area.x + DOT + HEADER_GAP;
        d.ui_text_sized(&s, x, area.y, (area.x + area.w - x).max(0.0), area.h, hex(t.fg), FONT_BODY, false);
    }
    // In un pane stretto resta solo l'attività.
    if left + kw + 2.0 * HEADER_GAP <= area.w {
        d.ui_text_sized(keys, area.x + area.w - kw, area.y, kw + 2.0, area.h, hex(t.muted), FONT_SMALL, false);
    }
    d.pop_clip();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::chat::{ChatEvent, TurnEnd, UserMessage};

    #[test]
    fn scrittura_e_invio() {
        let mut c = Composer::default();
        assert_eq!(c.take(), None);
        c.insert("ciao\r\na tutti\u{7}");
        assert_eq!(c.text(), "ciao\na tutti");
        c.backspace();
        c.insert("è😀");
        c.backspace();
        assert_eq!(c.text(), "ciao\na tuttè");
        c.insert("\n");
        assert_eq!(c.take().as_deref(), Some("ciao\na tuttè"));
        assert_eq!(c.text(), "");
    }

    #[test]
    fn solo_spazi_non_e_un_messaggio() {
        let mut c = Composer::default();
        c.insert(" \n ");
        assert_eq!(c.take(), None);
        assert_eq!(c.text(), " \n ", "il campo resta com'è");
    }

    #[test]
    fn riga_di_stato() {
        let mut c = Conversation::default();
        assert_eq!(status_text(&c), None);
        c.send(UserMessage::text("uno"), 1);
        assert_eq!(status_text(&c).as_deref(), Some("Al lavoro"));
        c.send(UserMessage::text("due"), 2);
        assert_eq!(status_text(&c).as_deref(), Some("Al lavoro · messaggi in coda: 1"));
        c.interrupt();
        assert!(status_text(&c).unwrap().starts_with("Si sta fermando…"));
        let mut c = Conversation::default();
        c.send(UserMessage::text("uno"), 1);
        c.apply(ChatEvent::TurnEnded { end: TurnEnd::Completed }, 2);
        assert_eq!(status_text(&c), None);
    }
}
