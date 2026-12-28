//! Riga di stato sopra il campo: che cosa fa l'agente, da quanto e con quanti token, e i tasti utili
//! in quel momento.

use crate::boundary::platform::gfx::{Draw, hex};
use crate::boundary::system::usage::fmt_tokens;
use crate::boundary::ui::subagent_panel::fmt_duration;
use crate::entity::chat::{Activity, Conversation};
use crate::entity::geom::Rect;
use crate::entity::i18n::{fill, tr, tr_str};
use crate::entity::style::{DOT, FONT_BODY, FONT_SMALL, HEADER_GAP, SP_8};
use crate::entity::theme::{Theme, state_color};

#[derive(Debug, PartialEq)]
struct Status {
    /// Stato per il colore del pallino, spento se l'agente è fermo.
    state: Option<&'static str>,
    label: String,
    detail: String,
}

/// Che cosa sta succedendo; `None` quando non c'è niente da dire. I messaggi in coda si vedono da sé:
/// si nominano solo se sono rimasti fermi.
fn status(conv: &Conversation, now: u64) -> Option<Status> {
    let (state, label) = match conv.activity() {
        Activity::Working if conv.is_interrupting() => (Some("working"), tr("Si sta fermando…").to_string()),
        Activity::Working => (Some("working"), conv.status().map_or_else(|| tr("Al lavoro").to_string(), |s| tr_str(s).to_string())),
        // Con la scheda a vista questa riga non c'è: si legge solo se la scheda non ci sta.
        Activity::Waiting => (Some("blocked"), tr("Aspetta una tua risposta: ingrandisci il pane").to_string()),
        Activity::New | Activity::Done | Activity::Interrupted | Activity::Failed => match conv.queue().len() {
            0 => return None,
            n => (None, fill("messaggi in coda: {}", &[&n.to_string()])),
        },
    };
    let mut detail = Vec::new();
    if let Some(started) = conv.turn_started().filter(|_| conv.activity() == Activity::Working) {
        detail.push(fmt_duration(now.saturating_sub(started)));
        detail.extend(conv.usage().turn_tokens.filter(|n| *n > 0).map(|n| fill("{} token", &[&fmt_tokens(n)])));
    }
    Some(Status { state, label, detail: detail.join(" · ") })
}

/// Tasti utili adesso; `typed` = nel campo c'è del testo, che Invio manda prima della coda.
fn keys(conv: &Conversation, typed: bool) -> &'static str {
    if conv.editing().is_some() {
        "Invio salva · Esc annulla"
    } else if conv.is_interrupting() {
        ""
    } else if conv.turn_started().is_some() {
        "Esc interrompe"
    } else if !typed && !conv.queue().is_empty() {
        "Invio manda il primo in coda"
    } else {
        "Invio manda · Shift+Invio va a capo"
    }
}

pub(super) fn draw(d: &mut Draw, t: &Theme, area: Rect, conv: &Conversation, typed: bool, now: u64) {
    if area.h <= 0.0 {
        return;
    }
    d.push_clip(area.x, area.y, area.w, area.h);
    let mut x = area.x;
    if let Some(s) = status(conv, now) {
        d.ellipse(x + DOT / 2.0, area.cy(), DOT / 2.0, DOT / 2.0, state_color(t, s.state).unwrap_or(hex(t.muted)), None);
        x += DOT + HEADER_GAP;
        for (text, color) in [(&s.label, t.fg), (&s.detail, crate::entity::style::secondary(t))] {
            d.ui_text_sized(text, x, area.y, (area.x + area.w - x).max(0.0), area.h, hex(color), FONT_BODY, false);
            if !text.is_empty() {
                x += d.r.ui_text_width_sized(text, FONT_BODY, false) + SP_8;
            }
        }
    }
    // In un pane stretto resta solo l'attività.
    let keys = tr(keys(conv, typed));
    let kw = d.r.ui_text_width_sized(keys, FONT_SMALL, false);
    if x + kw + HEADER_GAP <= area.x + area.w {
        d.ui_text_sized(keys, area.x + area.w - kw, area.y, kw + 2.0, area.h, hex(crate::entity::style::secondary(t)), FONT_SMALL, false);
    }
    d.pop_clip();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::chat::{ChatEvent, TurnEnd, Usage, UserMessage};

    fn text(c: &Conversation, now: u64) -> Option<(String, String)> {
        status(c, now).map(|s| (s.label, s.detail))
    }

    #[test]
    fn riga_di_stato() {
        let some = |a: &str, b: &str| Some((a.to_string(), b.to_string()));
        let mut c = Conversation::default();
        assert_eq!((status(&c, 0), keys(&c, false)), (None, "Invio manda · Shift+Invio va a capo"));
        c.send(UserMessage::text("uno"), 1000);
        assert_eq!((text(&c, 1500), keys(&c, false)), (some("Al lavoro", "0 s"), "Esc interrompe"));
        c.apply(ChatEvent::Usage { usage: Usage { turn_tokens: Some(1200), ..Usage::default() } }, 2000);
        assert_eq!(text(&c, 19_000), some("Al lavoro", "18 s · 1,2k token"));
        c.apply(ChatEvent::Status { text: Some("Riassumo la conversazione".into()) }, 2000);
        assert_eq!(text(&c, 85_000), some("Riassumo la conversazione", "1 min 24 s · 1,2k token"));
        assert_eq!(text(&c, 0).unwrap().1, "0 s · 1,2k token", "orologio spostato indietro");
        c.send(UserMessage::text("due"), 2100);
        c.interrupt();
        assert_eq!((text(&c, 2000).unwrap().0.as_str(), keys(&c, false)), ("Si sta fermando…", ""));
        c.apply(ChatEvent::TurnEnded { end: TurnEnd::Interrupted }, 2200);
        assert_eq!((text(&c, 9000), keys(&c, false)), (some("messaggi in coda: 1", ""), "Invio manda il primo in coda"));
        assert_eq!(keys(&c, true), "Invio manda · Shift+Invio va a capo");
        let id = c.queue()[0].message.id.clone();
        c.start_edit(&id);
        assert_eq!(keys(&c, false), "Invio salva · Esc annulla");
        c.remove_queued(&id, 9000);
        assert_eq!(status(&c, 9000), None);
    }
}
