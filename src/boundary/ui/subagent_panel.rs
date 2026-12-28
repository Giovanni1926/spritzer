//! Dettaglio di un subagent di Claude Code, aperto con un click sulla sua riga nella colonna
//! AGENTI: tipo, stato, durata, strumenti usati, inizio del prompt, ultima attività e il
//! pulsante «Apri transcript» (il `.jsonl` del subagent nell'editor dell'explorer). Esc o un
//! click fuori lo chiudono, Invio apre il transcript.

use crate::boundary::platform::gfx::{Draw, hex};
use crate::entity::i18n::tr;
use crate::entity::layout::Rect;
use crate::entity::subagent::{SubStatus, Subagent};
use crate::entity::theme::Theme;

const PANEL_W: f32 = 560.0;
const PANEL_H: f32 = 380.0;
const HEAD_H: f32 = 44.0;
const ROW_H: f32 = 24.0;
const LABEL_W: f32 = 150.0;
const BTN_W: f32 = 150.0;
const BTN_H: f32 = 28.0;
const PROMPT_LINES: usize = 5;

/// Pannello: quale subagent mostra (pane e `tool_use_id`), se aperto.
#[derive(Default)]
pub struct Panel {
    target: Option<(u64, String)>,
}

/// Esito di un click con il pannello aperto.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Click {
    /// Dentro il pannello, niente da fare.
    None,
    Close,
    OpenTranscript,
}

impl Panel {
    pub fn is_open(&self) -> bool {
        self.target.is_some()
    }

    pub fn open(&mut self, pane: u64, tool_use_id: String) {
        self.target = Some((pane, tool_use_id));
    }

    pub fn close(&mut self) {
        self.target = None;
    }

    /// Pane e `tool_use_id` del subagent mostrato.
    pub fn target(&self) -> Option<(u64, &str)> {
        self.target.as_ref().map(|(p, id)| (*p, id.as_str()))
    }

    /// Click: fuori o sulla ✕ chiude, sul pulsante chiede il transcript.
    pub fn click(&self, client_w: f32, client_h: f32, x: f32, y: f32) -> Click {
        let r = rect(client_w, client_h);
        if !r.contains(x, y) || (y < r.y + HEAD_H && x > r.x + r.w - 40.0) {
            Click::Close
        } else if button_rect(r).contains(x, y) {
            Click::OpenTranscript
        } else {
            Click::None
        }
    }
}

/// Riquadro del pannello, centrato nella finestra.
pub fn rect(client_w: f32, client_h: f32) -> Rect {
    let w = PANEL_W.min(client_w - 40.0).max(0.0);
    let h = PANEL_H.min(client_h - 40.0).max(0.0);
    Rect::new((client_w - w) / 2.0, ((client_h - h) / 2.0).max(10.0), w, h)
}

/// Pulsante «Apri transcript» in basso a destra.
fn button_rect(r: Rect) -> Rect {
    Rect::new(r.x + r.w - 20.0 - BTN_W, r.y + r.h - 14.0 - BTN_H, BTN_W, BTN_H)
}

/// Durata leggibile: «42 s», «3 min 05 s», «1 h 02 min».
pub fn fmt_duration(ms: u64) -> String {
    let s = ms / 1000;
    if s < 60 {
        format!("{s} s")
    } else if s < 3600 {
        format!("{} min {:02} s", s / 60, s % 60)
    } else {
        format!("{} h {:02} min", s / 3600, s % 3600 / 60)
    }
}

/// Va a capo per parole finché `measure` sta in `w`; al massimo `max_lines` righe (l'ultima
/// con «…» se il testo continua). Le parole più lunghe di una riga vengono spezzate.
pub fn wrap(text: &str, w: f32, max_lines: usize, measure: impl Fn(&str) -> f32) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    if w <= 0.0 || max_lines == 0 {
        return lines;
    }
    let mut cur = String::new();
    let mut truncated = false;
    'words: for word in text.split_whitespace() {
        let cand = if cur.is_empty() { word.to_string() } else { format!("{cur} {word}") };
        if measure(&cand) <= w {
            cur = cand;
            continue;
        }
        if !cur.is_empty() {
            lines.push(std::mem::take(&mut cur));
            if lines.len() == max_lines {
                truncated = true;
                break;
            }
        }
        // Parola da sola: se non ci sta, si spezza per caratteri.
        for ch in word.chars() {
            let mut c = cur.clone();
            c.push(ch);
            if measure(&c) > w && !cur.is_empty() {
                lines.push(std::mem::take(&mut cur));
                if lines.len() == max_lines {
                    truncated = true;
                    break 'words;
                }
                cur.push(ch);
            } else {
                cur = c;
            }
        }
    }
    if !cur.is_empty() {
        if lines.len() < max_lines {
            lines.push(cur);
        } else {
            truncated = true;
        }
    }
    if truncated && let Some(last) = lines.last_mut() {
        let mut s = format!("{last}…");
        while measure(&s) > w && last.pop().is_some() {
            s = format!("{}…", last.trim_end());
        }
        *last = s;
    }
    lines
}

/// Glifo (se c'è; `None` = pallino), etichetta e colore di uno stato.
pub fn status_look(t: &Theme, s: SubStatus) -> (Option<char>, &'static str, u32) {
    use crate::entity::style::glyph;
    match s {
        SubStatus::Running => (None, "al lavoro", t.warn),
        SubStatus::Waiting => (Some(glyph::WARNING), "chiede un permesso", t.err),
        SubStatus::Done => (Some(glyph::CHECK_MARK), "completato", t.ok),
        SubStatus::Failed => (Some(glyph::ERROR), "fallito", t.err),
        SubStatus::Stopped => (None, "interrotto", t.muted),
    }
}

/// Cosa disegnare: il subagent e l'ora corrente (per la durata di chi gira ancora).
pub struct View {
    pub rect: Rect,
    pub sub: Subagent,
    pub now_ms: u64,
}

pub fn view(sub: &Subagent, now_ms: u64, client_w: f32, client_h: f32) -> View {
    View { rect: rect(client_w, client_h), sub: sub.clone(), now_ms }
}

pub fn draw(d: &mut Draw, t: &Theme, v: &View, client_w: f32, client_h: f32) {
    let r = v.rect;
    let s = &v.sub;
    // Modale: velo, raggio 8, `raised` con bordo `borderStrong`, ombra delle modali (#101).
    super::widgets::modal(d, t, r, (client_w, client_h));
    d.push_clip(r.x, r.y, r.w, r.h);
    let title = if s.description.is_empty() { tr("Subagent").to_string() } else { format!("{} · {}", tr("Subagent"), s.description) };
    let rr = d.r;
    let measure = |x: &str| rr.ui_text_width(x);
    let title = crate::control::workspace::fit_text(&title, r.w - 80.0, measure);
    d.ui_text(&title, r.x + 20.0, r.y + 12.0, r.w - 80.0, 24.0, hex(t.fg));
    super::widgets::close_button(d, t, crate::entity::geom::Rect::new(r.x + r.w - 36.0, r.y + 10.0, 22.0, 22.0), false);
    super::widgets::rule(d, t, r.x + 20.0, r.y + HEAD_H - 4.0, r.w - 40.0, 1.0);

    let (code, label, color) = status_look(t, s.status);
    let dash = "—".to_string();
    let duration = s.duration_ms(v.now_ms).map(fmt_duration).unwrap_or_else(|| dash.clone());
    let kind = if s.kind.is_empty() { dash.clone() } else { s.kind.clone() };
    let last = if s.last_tool.is_empty() { dash.clone() } else { s.last_tool.clone() };
    let (lx, vx) = (r.x + 20.0, r.x + 20.0 + LABEL_W);
    let vw = (r.x + r.w - 20.0 - vx).max(0.0);
    let mut y = r.y + HEAD_H + 6.0;
    let row = |d: &mut Draw, label: &str, value: &str, c: u32, y: &mut f32| {
        d.ui_text(label, lx, *y, LABEL_W - 8.0, 20.0, hex(crate::entity::style::secondary(t)));
        let value = crate::control::workspace::fit_text(value, vw, |x: &str| rr.ui_text_width(x));
        d.ui_text(&value, vx, *y, vw, 20.0, hex(c));
        *y += ROW_H;
    };
    row(d, "Tipo", &kind, t.fg, &mut y);
    {
        d.ui_text("Stato", lx, y, LABEL_W - 8.0, 20.0, hex(crate::entity::style::secondary(t)));
        match code {
            Some(g) => super::widgets::icon(d, g, Rect::new(vx, y, 14.0, 20.0), crate::entity::style::glyph::Size::Header, hex(color)),
            None => d.ellipse(vx + 6.0, y + 10.0, 3.5, 3.5, hex(color), None),
        }
        d.ui_text(crate::entity::i18n::tr_str(label), vx + 18.0, y, vw - 18.0, 20.0, hex(color));
        y += ROW_H;
    }
    row(d, "Durata", &duration, t.fg, &mut y);
    row(d, "Strumenti usati", &s.tools.to_string(), t.fg, &mut y);
    row(d, "Ultima attività", &last, t.fg, &mut y);
    d.ui_text(tr("Inizio del prompt"), lx, y, LABEL_W - 8.0, 20.0, hex(crate::entity::style::secondary(t)));
    let prompt = if s.prompt_head.is_empty() { vec![dash] } else { wrap(&s.prompt_head, vw, PROMPT_LINES, measure) };
    for line in &prompt {
        d.ui_text(line, vx, y, vw, 20.0, hex(t.fg));
        y += 20.0;
    }

    // Piede: aiuto a sinistra, pulsante a destra (spento se il file non c'è ancora).
    let b = button_rect(r);
    let foot_y = b.y - 10.0;
    super::widgets::rule(d, t, r.x + 20.0, foot_y, r.w - 40.0, 1.0);
    let on = s.transcript.is_some();
    d.fill_round(b.x, b.y, b.w, b.h, crate::entity::style::RADIUS_CONTROL, hex(if on { t.accent } else { t.surface }));
    let bl = tr("Apri transcript");
    let bw = measure(bl);
    d.ui_text(bl, b.x + (b.w - bw) / 2.0, b.y + 4.0, b.w, 20.0, hex(if on { t.base } else { crate::entity::style::secondary(t) }));
    let hint = if on { tr("Esc chiudi · Invio apre il transcript") } else { tr("transcript non ancora disponibile") };
    d.ui_text(hint, r.x + 20.0, b.y + 4.0, (b.x - r.x - 30.0).max(0.0), 20.0, hex(crate::entity::style::secondary(t)));
    d.pop_clip();
}


#[cfg(test)]
mod tests {
    use super::*;

    fn m(s: &str) -> f32 {
        s.chars().count() as f32 * 10.0
    }

    #[test]
    fn wrap_by_words_and_limit() {
        assert_eq!(wrap("uno due tre", 70.0, 5, m), vec!["uno due", "tre"]);
        assert_eq!(wrap("uno due tre quattro", 70.0, 2, m), vec!["uno due", "tre…"]);
        assert_eq!(wrap("abcdefghij", 40.0, 5, m), vec!["abcd", "efgh", "ij"]);
        assert_eq!(wrap("", 40.0, 5, m), Vec::<String>::new());
        assert_eq!(wrap("a b", 0.0, 5, m), Vec::<String>::new());
        // L'ultima riga troncata resta nella larghezza.
        let l = wrap("abcd efgh ijkl", 40.0, 1, m);
        assert_eq!(l, vec!["abc…"]);
    }

    #[test]
    fn durations() {
        assert_eq!(fmt_duration(42_000), "42 s");
        assert_eq!(fmt_duration(185_000), "3 min 05 s");
        assert_eq!(fmt_duration(3_720_000), "1 h 02 min");
    }

    #[test]
    fn click_zones() {
        let mut p = Panel::default();
        assert!(!p.is_open());
        p.open(3, "tu1".into());
        assert_eq!(p.target(), Some((3, "tu1")));
        let r = rect(1000.0, 800.0);
        assert_eq!(p.click(1000.0, 800.0, 5.0, 5.0), Click::Close);
        assert_eq!(p.click(1000.0, 800.0, r.x + r.w - 20.0, r.y + 10.0), Click::Close);
        assert_eq!(p.click(1000.0, 800.0, r.x + 30.0, r.y + 80.0), Click::None);
        let b = button_rect(r);
        assert_eq!(p.click(1000.0, 800.0, b.x + 5.0, b.y + 5.0), Click::OpenTranscript);
        p.close();
        assert!(!p.is_open());
    }
}
