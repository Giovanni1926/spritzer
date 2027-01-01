//! Contesto e limiti di una conversazione nella barra consumo. Li dice l'agente con i suoi eventi:
//! niente lettura dei transcript, che serve solo per gli agenti nei terminali.

use std::collections::HashMap;

use crate::boundary::system::usage::{self, Agent, Limit, Snapshot};
use crate::boundary::platform::gfx::{Draw, hex};
use crate::entity::chat::{AgentOptions, Conversation, Engine, UsageLimit};
use crate::entity::geom::Rect;
use crate::entity::theme::Theme;

/// Cosa mostrare nella striscia.
pub struct UsageBar {
    pub strip: Rect,
    summary: String,
    snap: Snapshot,
    now: i64,
}

/// Consumo saputo da tutte le conversazioni: serve a quelle che non hanno ancora una risposta, e i
/// limiti sono dell'account, non di una conversazione.
#[derive(Default)]
pub struct Known {
    /// I limiti più recenti di ogni agente, con quando li ha detti (millisecondi Unix).
    limits: HashMap<Engine, (u64, Vec<UsageLimit>)>,
    windows: HashMap<(Engine, String), u64>,
}

impl Known {
    /// Impara dalla conversazione `conv`, i cui limiti sono stati detti in `at`.
    pub fn learn(&mut self, engine: Engine, conv: &Conversation, at: u64) {
        let u = conv.usage();
        if !u.limits.is_empty() && self.limits.get(&engine).is_none_or(|(t, _)| *t <= at) {
            self.limits.insert(engine, (at, u.limits.clone()));
        }
        if let (Some(model), Some(window)) = (conv.model(), u.context_window) {
            self.windows.insert((engine, model.to_string()), window);
        }
    }

    /// Aggiunge a `snap` ciò che la conversazione non sa da sé. `options`: le scelte dette
    /// dall'agente l'ultima volta, per il nome vero di un modello come `opus`.
    fn complete(&self, engine: Engine, conv: &Conversation, options: Option<&AgentOptions>, snap: &mut Snapshot, now: i64) {
        if let Some((_, limits)) = self.limits.get(&engine) {
            (snap.primary, snap.secondary) = account(limits);
        }
        // Di una finestra già ricominciata non si sa il consumo.
        for l in [&mut snap.primary, &mut snap.secondary] {
            l.take_if(|l| l.resets_at.is_some_and(|t| t <= now));
        }
        if snap.context_window.is_none() {
            let learned = conv.model().and_then(|m| self.windows.get(&(engine, m.to_string())).copied());
            snap.context_window = learned.or_else(|| {
                let chosen = conv.model_resolved().unwrap_or("default");
                let known = options.and_then(|o| o.models.iter().find(|m| m.id == chosen)).and_then(|m| m.resolved.as_deref());
                // `opus` da solo non dice quale: nel listino sarebbe uno vecchio.
                let model = Some(known.unwrap_or(chosen)).filter(|m| engine == Engine::Claude && m.starts_with("claude-"))?;
                usage::claude_price(model).map(|p| p.context)
            });
        }
    }
}

/// Limite della finestra lunga `minutes`, con i nomi usati dagli eventi (`5h`, `7d`).
fn limit(limits: &[UsageLimit], name: &str, minutes: u64) -> Option<Limit> {
    let l = limits.iter().find(|l| l.name == name)?;
    Some(Limit { used_percent: l.used_percent, window_minutes: Some(minutes), resets_at: l.resets_at.map(|ms| (ms / 1000) as i64) })
}

/// I limiti mostrati: 5 ore e settimana.
fn account(limits: &[UsageLimit]) -> (Option<Limit>, Option<Limit>) {
    (limit(limits, "5h", 5 * 60), limit(limits, "7d", 7 * 24 * 60))
}

/// Consumo nella forma di quello letto dai terminali (anche per la stima del costo del messaggio).
pub fn snapshot(conv: &Conversation) -> Snapshot {
    let u = conv.usage();
    let (primary, secondary) = account(&u.limits);
    Snapshot {
        model: conv.model().unwrap_or_default().to_string(),
        context_tokens: u.context_used.unwrap_or(0),
        context_window: u.context_window,
        cost_usd: u.cost_usd,
        primary,
        secondary,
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
    pub fn new(strip: Rect, engine: Engine, conv: &Conversation, known: &Known, options: Option<&AgentOptions>, now_ms: u64) -> Self {
        let now = (now_ms / 1000) as i64;
        let mut snap = snapshot(conv);
        known.complete(engine, conv, options, &mut snap, now);
        Self { strip, summary: summary(engine, &snap), snap, now }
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
    use crate::entity::chat::{ChatEvent, ModelOption, Usage};

    #[test]
    fn contesto_e_limiti_dagli_eventi() {
        let mut c = Conversation::default();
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
        let s = snapshot(&c);
        assert_eq!((s.context_tokens, s.context_window), (50_000, Some(200_000)));
        assert_eq!(s.primary, Some(Limit { used_percent: 42.0, window_minutes: Some(300), resets_at: Some(1_798_362_000) }));
        assert_eq!(s.secondary.as_ref().map(|l| l.used_percent), Some(10.0));
        assert!(summary(Engine::Claude, &s).starts_with("Claude Code · grande · ~"));
        assert_eq!(usage::meters(Agent::Codex, &s, 0).len(), 3);
    }

    fn said(model: &str, usage: Usage) -> Conversation {
        let mut c = Conversation::default();
        c.apply(ChatEvent::Selected { model: Some(model.into()), effort: None, mode: None }, 1);
        c.apply(ChatEvent::Usage { usage }, 1);
        c
    }

    fn five_hours(used_percent: f64, resets_at: u64) -> Vec<UsageLimit> {
        vec![UsageLimit { name: "5h".into(), used_percent, resets_at: Some(resets_at) }]
    }

    fn bar(engine: Engine, conv: &Conversation, known: &Known, now: u64) -> Vec<String> {
        let b = UsageBar::new(Rect::default(), engine, conv, known, None, now);
        usage::meters(Agent::Codex, &b.snap, b.now).into_iter().map(|m| m.text).collect()
    }

    #[test]
    fn una_conversazione_nuova_mostra_il_contesto_vuoto_e_i_limiti_dell_account() {
        let mut known = Known::default();
        let old = said("gpt", Usage { context_used: Some(90_000), context_window: Some(272_000), limits: five_hours(42.0, 9_000_000), ..Usage::default() });
        known.learn(Engine::Codex, &old, 10);
        let new = said("gpt", Usage::default());
        let text = bar(Engine::Codex, &new, &known, 1_000_000);
        assert!(text[0].starts_with("0/272") && text[0].ends_with(" 0%"), "{text:?}");
        assert!(text[1].starts_with("42%"), "{text:?}");
        // Limite già ricominciato; un altro agente non c'entra.
        assert_eq!(bar(Engine::Codex, &new, &known, 9_000_000).len(), 1);
        assert!(bar(Engine::Copilot, &new, &known, 1_000_000).is_empty());
        // Claude: la finestra del listino, anche senza averla mai sentita.
        let text = bar(Engine::Claude, &said("claude-opus-5-5", Usage::default()), &known, 0);
        assert!(text[0].starts_with("0/1"), "{text:?}");
        let alias = said("opus", Usage::default());
        assert!(bar(Engine::Claude, &alias, &known, 0).is_empty());
        let option = ModelOption { id: "opus".into(), resolved: Some("claude-opus-5-5".into()), ..ModelOption::default() };
        let options = AgentOptions { models: vec![option], ..AgentOptions::default() };
        assert_eq!(UsageBar::new(Rect::default(), Engine::Claude, &alias, &known, Some(&options), 0).snap.context_window, Some(1_000_000));
    }

    #[test]
    fn valgono_i_limiti_detti_per_ultimi_da_qualunque_conversazione() {
        let mut known = Known::default();
        let of = |percent| said("m", Usage { limits: five_hours(percent, 9_000_000), ..Usage::default() });
        known.learn(Engine::Claude, &of(60.0), 20);
        known.learn(Engine::Claude, &of(10.0), 5);
        assert!(bar(Engine::Claude, &of(10.0), &known, 0)[0].starts_with("60%"));
    }
}
