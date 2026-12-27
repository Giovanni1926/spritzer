//! Registro dei messaggi di una conversazione: impaginazione, scorrimento e disegno.
//!
//! Punto di innesto di #244: per ora ogni blocco è testo semplice ([`plain`]), senza Markdown,
//! schede dei file né passi che si aprono. Restano validi la cache dei blocchi (posizione
//! nell'elenco e `rev`), il disegno dei soli blocchi visibili e lo scorrimento che segue la
//! risposta solo se si è già in fondo.

use super::{UI_FONT, column};
use crate::boundary::platform::gfx::{Draw, Renderer, TextLayout, hex};
use crate::boundary::ui::scrollbar::{self, Bar};
use crate::entity::chat::{Conversation, Engine, EntryKind, StepStatus, TurnEnd};
use crate::entity::geom::Rect;
use crate::entity::i18n::{fill, tr, tr_str};
use crate::entity::style::{RADIUS_POPUP, tones};
use crate::entity::theme::Theme;

const FONT: f32 = 13.0;
const PAD_TOP: f32 = 16.0;
const PAD_BOTTOM: f32 = 20.0;
/// Spazio fra un blocco e il successivo.
const GAP: f32 = 12.0;
/// Riquadro del messaggio dell'utente.
const BOX_X: f32 = 12.0;
const BOX_Y: f32 = 8.0;
/// Distanza dal fondo entro cui lo scorrimento segue ancora la risposta.
const STICK: f32 = 4.0;
/// Larghezza della barra di scorrimento.
const BAR_W: f32 = 10.0;

/// Aspetto di un blocco.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    /// Messaggio dell'utente, nel suo riquadro.
    User,
    /// Risposta dell'agente.
    Agent,
    /// Ragionamento, passi, modifiche ai file.
    Muted,
    Error,
}

/// Testo semplice di un blocco.
pub fn plain(kind: &EntryKind) -> (Tone, String) {
    match kind {
        EntryKind::User(m) => (Tone::User, m.text.trim_end().to_string()),
        EntryKind::Text { text, .. } => (Tone::Agent, text.trim_end().to_string()),
        EntryKind::Thinking { ended, .. } => (Tone::Muted, tr(if ended.is_some() { "Ragionamento" } else { "Ragiona…" }).to_string()),
        EntryKind::Step(s) => {
            let mark = match s.status {
                StepStatus::Running => "…",
                StepStatus::Done => "✓",
                StepStatus::Failed | StepStatus::Denied => "×",
                StepStatus::Interrupted => "–",
            };
            let summary = s.summary.as_deref().map(|t| format!(" · {t}")).unwrap_or_default();
            (Tone::Muted, format!("{mark} {}{summary}", s.step.title))
        }
        EntryKind::File(f) => (Tone::Muted, fill("Modificato {}", &[&f.path])),
        EntryKind::Plan { request, .. } => (Tone::Agent, request.text.trim_end().to_string()),
        EntryKind::Question { request, .. } => (Tone::Agent, request.questions.iter().map(|q| q.text.as_str()).collect::<Vec<_>>().join("\n")),
        EntryKind::Error(e) => {
            let detail = e.detail.as_deref().map(|d| format!("\n{}", d.trim())).unwrap_or_default();
            (Tone::Error, format!("{}{detail}", tr_str(&e.message)))
        }
        EntryKind::Stopped(end) => (Tone::Muted, tr(if *end == TurnEnd::Interrupted { "Interrotto" } else { "Non completato" }).to_string()),
    }
}

/// Blocco già impaginato.
struct Block {
    rev: u32,
    tone: Tone,
    text: Option<TextLayout>,
    /// Inizio e altezza nel contenuto (che comincia da 0).
    y: f32,
    h: f32,
}

/// Posizione di scorrimento: segue il fondo finché l'utente non si sposta in su.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Scroll {
    pos: f32,
    follow: bool,
    /// Scorrimento massimo e altezza visibile dell'ultima disposizione.
    max: f32,
    view: f32,
}

impl Default for Scroll {
    fn default() -> Self {
        Self { pos: 0.0, follow: true, max: 0.0, view: 0.0 }
    }
}

impl Scroll {
    fn fit(&mut self, content: f32, view: f32) {
        self.view = view;
        self.max = (content - view).max(0.0);
        self.pos = if self.follow { self.max } else { self.pos.clamp(0.0, self.max) };
        self.follow |= self.max - self.pos <= STICK;
    }

    /// Sposta di `dy`; `true` se è cambiato qualcosa.
    fn by(&mut self, dy: f32) -> bool {
        let before = self.pos;
        self.pos = (self.pos + dy).clamp(0.0, self.max);
        self.follow = self.max - self.pos <= STICK;
        self.pos != before
    }
}

#[derive(Default)]
pub struct Log {
    blocks: Vec<Block>,
    /// Larghezza della colonna con cui sono impaginati i blocchi.
    width: f32,
    scroll: Scroll,
}

impl Log {
    pub fn layout(&mut self, r: &Renderer, area: Rect, conv: &Conversation) {
        let width = column(area).w;
        if width != self.width {
            self.width = width;
            self.blocks.clear();
        }
        self.blocks.truncate(conv.entries().len());
        let mut y = PAD_TOP;
        for (i, e) in conv.entries().iter().enumerate() {
            if self.blocks.get(i).is_none_or(|b| b.rev != e.rev) {
                let (tone, text) = plain(&e.kind);
                let (dx, dy) = if tone == Tone::User { (BOX_X, BOX_Y) } else { (0.0, 0.0) };
                let laid = r.text_layout(&text, UI_FONT, FONT, false, (width - 2.0 * dx).max(1.0), true, &[]);
                let h = laid.as_ref().map_or(0.0, |(_, h)| h + 2.0 * dy);
                let block = Block { rev: e.rev, tone, text: laid.map(|(l, _)| l), y, h };
                match self.blocks.get_mut(i) {
                    Some(b) => *b = block,
                    None => self.blocks.push(block),
                }
            }
            let b = &mut self.blocks[i];
            b.y = y;
            y += b.h + GAP;
        }
        self.scroll.fit(y - GAP + PAD_BOTTOM, area.h);
    }

    /// Sposta il registro di `dy` DIP (positivo verso il fondo); `true` se si è mosso.
    pub fn scroll_by(&mut self, dy: f32) -> bool {
        self.scroll.by(dy)
    }

    /// Una pagina in su o in giù.
    pub fn scroll_page(&mut self, up: bool) -> bool {
        let step = (self.scroll.view * 0.9).max(1.0);
        self.scroll.by(if up { -step } else { step })
    }

    /// Torna in fondo e ricomincia a seguire la risposta.
    pub fn scroll_to_end(&mut self) {
        self.scroll.follow = true;
        self.scroll.pos = self.scroll.max;
    }

    pub fn draw(&self, d: &mut Draw, t: &Theme, area: Rect, engine: Engine) {
        if area.h <= 0.0 {
            return;
        }
        let col = column(area);
        d.push_clip(area.x, area.y, area.w, area.h);
        if self.blocks.is_empty() {
            let text = fill("Scrivi il primo messaggio a {}.", &[engine.name()]);
            let w = d.r.ui_text_width_sized(&text, FONT, false).min(col.w);
            d.ui_text_sized(&text, col.x + (col.w - w) / 2.0, area.y + area.h / 2.0 - 10.0, w + 2.0, 20.0, hex(t.muted), FONT, false);
        }
        for b in &self.blocks {
            let y = area.y + b.y - self.scroll.pos;
            if y + b.h < area.y {
                continue;
            }
            if y > area.y + area.h {
                break;
            }
            let Some(text) = &b.text else { continue };
            let color = match b.tone {
                Tone::User | Tone::Agent => t.fg,
                Tone::Muted => t.muted,
                Tone::Error => t.err,
            };
            if b.tone == Tone::User {
                d.fill_round(col.x, y, col.w, b.h, RADIUS_POPUP, hex(tones(t).hover_pane));
                d.layout(text, col.x + BOX_X, y + BOX_Y, hex(color));
            } else {
                d.layout(text, col.x, y, hex(color));
            }
        }
        d.pop_clip();
        let track = Rect::new(area.x + area.w - BAR_W, area.y, BAR_W, area.h);
        if let Some(bar) = scrollbar::Bar::new(true, track, area.h, self.scroll.max, self.scroll.pos) {
            Bar::draw(&bar, d, t, None);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::chat::{ChatError, ChatEvent, ErrorKind, UserMessage};

    /// Il testo provvisorio dei blocchi viene dal modello, con il suo tono.
    #[test]
    fn testo_dei_blocchi() {
        let mut c = Conversation::default();
        c.send(UserMessage::text("Ciao\n"), 1);
        c.apply(ChatEvent::Text { item: "m1".into(), text: "Eccomi".into() }, 2);
        c.apply(ChatEvent::Error { error: ChatError::new(ErrorKind::Process, "Guasto").detail(" riga ") }, 3);
        c.apply(ChatEvent::TurnEnded { end: TurnEnd::Interrupted }, 4);
        let all: Vec<_> = c.entries().iter().map(|e| plain(&e.kind)).collect();
        assert_eq!(all[0], (Tone::User, "Ciao".into()));
        assert_eq!(all[1], (Tone::Agent, "Eccomi".into()));
        assert_eq!(all[2], (Tone::Error, "Guasto\nriga".into()));
    }

    #[test]
    fn segue_il_fondo_solo_se_ci_si_e_gia() {
        let mut s = Scroll::default();
        s.fit(100.0, 200.0);
        assert_eq!((s.pos, s.max), (0.0, 0.0), "ci sta tutto");
        s.fit(500.0, 200.0);
        assert_eq!(s.pos, 300.0, "segue la risposta");
        assert!(s.by(-100.0));
        s.fit(700.0, 200.0);
        assert_eq!(s.pos, 200.0, "chi ha scorso in su resta lì");
        assert!(s.by(9999.0) && !s.by(10.0));
        s.fit(900.0, 200.0);
        assert_eq!(s.pos, 700.0, "tornato in fondo riprende a seguire");
    }

    #[test]
    fn il_contenuto_piu_corto_riporta_in_vista() {
        let mut s = Scroll::default();
        s.fit(900.0, 200.0);
        s.by(-300.0);
        s.fit(250.0, 200.0);
        assert_eq!(s.pos, 50.0);
        assert!(s.follow);
    }
}
