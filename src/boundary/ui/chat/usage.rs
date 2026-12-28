//! Contesto e limiti di una conversazione nella barra consumo. Li dice l'agente con i suoi eventi:
//! niente lettura dei transcript, che serve solo per gli agenti nei terminali.

use crate::boundary::system::usage::{self, Agent, Limit, Snapshot};
use crate::boundary::platform::gfx::{Draw, hex};
use crate::entity::chat::{Conversation, Engine, UsageLimit};
use crate::entity::geom::Rect;
use crate::entity::theme::Theme;

/// Cosa mostrare nella striscia.
pub struct UsageBar {
    pub strip: Rect,
    summary: String,
    snap: Snapshot,
    now: i64,
}

/// La conversazione ha dati di consumo da mostrare.
pub fn has_usage(conv: &Conversation) -> bool {
    let u = conv.usage();
    u.context_used.is_some() || u.cost_usd.is_some() || !u.limits.is_empty()
}

/// Limite della finestra lunga `minutes`, con i nomi usati dagli eventi (`5h`, `7d`).
fn limit(limits: &[UsageLimit], name: &str, minutes: u64) -> Option<Limit> {
    let l = limits.iter().find(|l| l.name == name)?;
    Some(Limit { used_percent: l.used_percent, window_minutes: Some(minutes), resets_at: l.resets_at.map(|ms| (ms / 1000) as i64) })
}

/// Consumo nella forma di quello letto dai terminali (anche per la stima del costo del messaggio).
pub fn snapshot(conv: &Conversation) -> Snapshot {
    let u = conv.usage();
    Snapshot {
        model: conv.model().unwrap_or_default().to_string(),
        context_tokens: u.context_used.unwrap_or(0),
        context_window: u.context_window,
        cost_usd: u.cost_usd,
        primary: limit(&u.limits, "5h", 5 * 60),
        secondary: limit(&u.limits, "7d", 7 * 24 * 60),
        ..Snapshot::default()
    }
}

/// «Claude Code · modello · ~$0,12».
fn summary(engine: Engine, s: &Snapshot) -> String {
    let mut out = engine.name().to_string();
    if !s.model.is_empty() {
        out.push_str(&format!(" · {}", s.model));
    }
    if let Some(c) = s.cost_usd {
        out.push_str(&format!(" · ~{}", usage::fmt_usd(c)));
    }
    out
}

impl UsageBar {
    pub fn new(strip: Rect, engine: Engine, conv: &Conversation, now_ms: u64) -> Self {
        let snap = snapshot(conv);
        Self { strip, summary: summary(engine, &snap), snap, now: (now_ms / 1000) as i64 }
    }

    pub fn draw(&self, d: &mut Draw, t: &Theme) {
        let r = self.strip;
        d.fill(r.x, r.y, r.w, r.h, hex(t.bg));
        // I misuratori di contesto e limiti sono uguali per tutti: `Codex` è l'agente senza la
        // ripartizione del contesto, che qui non c'è.
        usage::draw_strip(d, t, r, &self.summary, &usage::meters(Agent::Codex, &self.snap, self.now));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::chat::{ChatEvent, Usage};

    #[test]
    fn contesto_e_limiti_dagli_eventi() {
        let mut c = Conversation::default();
        assert!(!has_usage(&c));
        let limit = |name: &str, used_percent| UsageLimit { name: name.into(), used_percent, resets_at: Some(1_798_362_000_500) };
        let usage = Usage {
            context_used: Some(50_000),
            context_window: Some(200_000),
            cost_usd: Some(0.5),
            limits: vec![limit("7d", 10.0), limit("5h", 42.0), limit("mese", 1.0)],
            ..Usage::default()
        };
        c.apply(ChatEvent::Usage { usage }, 1);
        c.apply(ChatEvent::Selected { model: Some("grande".into()), effort: None, mode: None }, 2);
        assert!(has_usage(&c));
        let s = snapshot(&c);
        assert_eq!((s.context_tokens, s.context_window), (50_000, Some(200_000)));
        assert_eq!(s.primary, Some(Limit { used_percent: 42.0, window_minutes: Some(300), resets_at: Some(1_798_362_000) }));
        assert_eq!(s.secondary.as_ref().map(|l| l.used_percent), Some(10.0));
        assert!(summary(Engine::Claude, &s).starts_with("Claude Code · grande · ~"));
        assert_eq!(usage::meters(Agent::Codex, &s, 0).len(), 3);
    }
}
