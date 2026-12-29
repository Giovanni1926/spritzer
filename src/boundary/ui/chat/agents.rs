//! Agenti attivi nella conversazione (#290): una riga sopra le cose da fare, «2 agenti al
//! lavoro», che si apre nell'elenco. Chi ha finito resta solo nella sua scheda fra i messaggi. Stile di [`super::todos`]: l'elenco sta sopra la riga, che così
//! resta ferma sotto il mouse, e oltre [`MAX_ROWS`] voci scorre con la rotella. Una voce porta alla
//! sua scheda e in fondo ha il tastino che la apre in un pane; «Ferma» c'è solo sulle deleghe.

use super::queue::shorten;
use super::steps::ROW_H;
use crate::boundary::platform::gfx::{Draw, Renderer, hex};
use crate::boundary::system::usage::fmt_tokens;
use crate::entity::chat::agents::{self, AgentId, AgentItem, AgentKind, AgentState};
use crate::entity::chat::{Conversation, items, visible};
use crate::entity::geom::Rect;
use crate::entity::i18n::{fill, tr};
use crate::entity::style::{FONT_BODY, ICON_M, RADIUS_CONTROL, glyph, secondary, text_top, tones};
use crate::entity::theme::Theme;

/// Voci mostrate al massimo nell'elenco aperto.
const MAX_ROWS: usize = 8;
const INDENT: f32 = 22.0;
const ICON_W: f32 = 14.0;
/// Margine attorno alla scritta di «Ferma».
const STOP_PAD: f32 = 8.0;
const GAP: f32 = 8.0;
/// Lato del tastino che apre la voce in un pane.
const OPEN_W: f32 = 22.0;

/// Punto dell'elenco sotto il mouse. Il numero è la posizione fra le voci disposte.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AgentsPart {
    /// La riga con il conto.
    Header,
    Row(usize),
    /// Il tastino che apre una voce in un pane.
    Open(usize),
    /// «Ferma» di una voce.
    Stop(usize),
}

#[derive(Default)]
pub struct AgentsView {
    open: bool,
    /// Prima voce visibile dell'elenco.
    first: usize,
    area: Rect,
    /// Voci dell'ultima disposizione: un click vale per ciò che si vede.
    list: Vec<AgentItem>,
    /// Larghezza di «Ferma», misurata alla disposizione.
    stop_w: f32,
    /// Il pane mostra la conversazione di un delegato: l'elenco non c'è.
    pub hidden: bool,
}

/// «1 agente al lavoro», «2 agenti al lavoro».
fn summary(list: &[AgentItem]) -> String {
    match list.len() {
        1 => tr("1 agente al lavoro").to_string(),
        n => fill("{} agenti al lavoro", &[&n.to_string()]),
    }
}

/// «delega Codex · modello», «Explore · modello», o «subagente» se non si sa chi è.
fn kind_text(a: &AgentItem) -> String {
    match a.kind {
        AgentKind::Delegate(engine) => {
            let engine = format!("{} {}", tr("delega"), engine.name());
            a.who.as_ref().map_or_else(|| engine.clone(), |who| format!("{engine} · {who}"))
        }
        AgentKind::Subagent => a.who.clone().unwrap_or_else(|| tr("subagente").to_string()),
    }
}

/// «al lavoro · 12 s · 2,1k token».
fn state_text(a: &AgentItem, now: u64) -> String {
    let mut parts = vec![tr(a.state.label()).to_string()];
    let ms = a.duration_ms(now);
    if a.started > 0 && ms >= 1000 {
        parts.push(items::duration(ms));
    }
    if let Some(n) = a.tokens {
        parts.push(fill("{} token", &[&fmt_tokens(n)]));
    }
    parts.join(" · ")
}

fn name(a: &AgentItem) -> String {
    if a.name.is_empty() { tr("Subagente").to_string() } else { visible(&a.name) }
}

impl AgentsView {
    /// Rilegge l'elenco dalla conversazione: va fatto prima di [`Self::wanted`].
    pub(super) fn update(&mut self, conv: &Conversation) {
        self.list = if self.hidden { Vec::new() } else { agents::list(conv) };
        // Sopra il campo stanno solo quelli attivi, anche in attesa di un permesso.
        self.list.retain(|a| a.state.busy());
        // Un elenco nuovo nasce chiuso.
        self.open &= !self.list.is_empty();
    }

    /// Altezza che servirebbe.
    pub(super) fn wanted(&self) -> f32 {
        if self.list.is_empty() {
            return 0.0;
        }
        let rows = if self.open { self.list.len().min(MAX_ROWS) } else { 0 };
        (1 + rows) as f32 * ROW_H
    }

    pub(super) fn layout(&mut self, r: &Renderer, area: Rect) {
        self.stop_w = r.ui_text_width_as(tr("Ferma"), FONT_BODY, false) + 2.0 * STOP_PAD;
        self.place(area);
    }

    fn place(&mut self, area: Rect) {
        self.area = area;
        self.first = self.first.min(self.list.len().saturating_sub(self.rows()));
    }

    /// Voci che stanno nell'area, sopra la riga.
    fn rows(&self) -> usize {
        if !self.open {
            return 0;
        }
        ((self.area.h / ROW_H).round() as usize).saturating_sub(1)
    }

    fn header(&self) -> Rect {
        let a = self.area;
        Rect::new(a.x, a.y + a.h - ROW_H.min(a.h), a.w, ROW_H.min(a.h))
    }

    /// Voci visibili, con la loro posizione e la zona.
    fn visible_rows(&self) -> impl Iterator<Item = (usize, Rect)> + '_ {
        let a = self.area;
        (self.first..self.list.len().min(self.first + self.rows())).map(move |i| (i, Rect::new(a.x, a.y + (i - self.first) as f32 * ROW_H, a.w, ROW_H)))
    }

    fn open_rect(row: Rect) -> Rect {
        let w = OPEN_W.min(row.w);
        Rect::new(row.x + row.w - w, row.y + 2.0, w, row.h - 4.0)
    }

    /// «Ferma» sta a sinistra del tastino, che così è sempre nello stesso posto.
    fn stop_rect(&self, row: Rect) -> Rect {
        let w = self.stop_w.min((row.w - OPEN_W).max(0.0));
        Rect::new(row.x + row.w - OPEN_W - w, row.y + 2.0, w, row.h - 4.0)
    }

    pub(super) fn part_at(&self, x: f32, y: f32) -> Option<(AgentsPart, Rect)> {
        if self.area.h <= 0.0 || self.list.is_empty() {
            return None;
        }
        let head = self.header();
        if head.contains(x, y) {
            return Some((AgentsPart::Header, head));
        }
        let (i, row) = self.visible_rows().find(|(_, r)| r.contains(x, y))?;
        let open = Self::open_rect(row);
        if open.contains(x, y) {
            return Some((AgentsPart::Open(i), open));
        }
        let stop = self.stop_rect(row);
        if self.list[i].can_stop() && stop.contains(x, y) {
            return Some((AgentsPart::Stop(i), stop));
        }
        Some((AgentsPart::Row(i), row))
    }

    /// Id della voce disposta in posizione `i`.
    pub(super) fn id(&self, i: usize) -> Option<AgentId> {
        self.list.get(i).map(|a| a.id.clone())
    }

    /// Apre o chiude l'elenco; `false` se la riga non c'è.
    pub(super) fn toggle(&mut self) -> bool {
        if self.list.is_empty() || self.area.h <= 0.0 {
            return false;
        }
        self.open = !self.open;
        self.first = 0;
        true
    }

    /// Chiude l'elenco; `false` se era già chiuso.
    pub(super) fn close(&mut self) -> bool {
        std::mem::take(&mut self.open)
    }

    /// Rotella: una voce per volta; `false` se l'elenco ci sta tutto.
    pub(super) fn wheel(&mut self, up: bool) -> bool {
        let max = self.list.len().saturating_sub(self.rows());
        if self.rows() == 0 || max == 0 {
            return false;
        }
        self.first = if up { self.first.saturating_sub(1) } else { (self.first + 1).min(max) };
        true
    }

    pub(super) fn draw(&self, d: &mut Draw, t: &Theme, hover: Option<AgentsPart>, now: u64) {
        let a = self.area;
        if a.h <= 0.0 || self.list.is_empty() {
            return;
        }
        d.push_clip(a.x, a.y, a.w, a.h);
        let head = self.header();
        if hover == Some(AgentsPart::Header) {
            d.fill_round(head.x, head.y, head.w, head.h, RADIUS_CONTROL, hex(tones(t).raised));
        }
        d.glyph(glyph::PEOPLE, head.x, head.y, ICON_W, head.h, ICON_M, hex(t.accent));
        text(d, &summary(&self.list), Rect::new(head.x + INDENT, head.y, (head.w - 2.0 * INDENT).max(0.0), head.h), t.fg);
        // La freccia punta in su quando aprire vuol dire salire.
        let arrow = if self.open { glyph::CHEVRON_DOWN_SMALL } else { glyph::CHEVRON_UP };
        d.glyph(arrow, head.x + head.w - 14.0, head.y, 12.0, head.h, 8.0, hex(t.muted));
        for (i, row) in self.visible_rows() {
            self.row(d, t, &self.list[i], row, i, hover, now);
        }
        d.pop_clip();
    }

    #[allow(clippy::too_many_arguments)]
    fn row(&self, d: &mut Draw, t: &Theme, a: &AgentItem, row: Rect, i: usize, hover: Option<AgentsPart>, now: u64) {
        if matches!(hover, Some(AgentsPart::Row(h) | AgentsPart::Open(h) | AgentsPart::Stop(h)) if h == i) {
            d.fill_round(row.x, row.y, row.w, row.h, RADIUS_CONTROL, hex(tones(t).raised));
        }
        let (code, tint) = if a.state == AgentState::Waiting { (glyph::WARNING, t.err) } else { (glyph::PLAY, t.warn) };
        d.glyph(code, row.x, row.y, ICON_W, row.h, ICON_M, hex(tint));
        let open = Self::open_rect(row);
        let over = hover == Some(AgentsPart::Open(i));
        if over {
            d.fill_round(open.x, open.y, open.w, open.h, RADIUS_CONTROL, hex(tones(t).border));
        }
        d.glyph(glyph::OPEN_IN_WINDOW, open.x, open.y, open.w, open.h, ICON_M, hex(if over { t.fg } else { t.accent }));
        let mut right = open.x - GAP;
        if a.can_stop() {
            let stop = self.stop_rect(row);
            if hover == Some(AgentsPart::Stop(i)) {
                d.fill_round(stop.x, stop.y, stop.w, stop.h, RADIUS_CONTROL, hex(tones(t).border));
            }
            text(d, tr("Ferma"), Rect::new(stop.x + STOP_PAD, row.y, stop.w - STOP_PAD, row.h), t.err);
            right = stop.x - GAP;
        }
        let x = row.x + INDENT;
        let state = state_text(a, now);
        let sw = d.r.ui_text_width_as(&state, FONT_BODY, false).min((right - x) * 0.5).max(0.0);
        text(d, &state, Rect::new(right - sw, row.y, sw, row.h), secondary(t));
        right -= sw + GAP;
        let mut x = x;
        for (value, share, color) in [(name(a), 0.5, t.fg), (kind_text(a), 0.7, secondary(t)), (visible(&a.task), 1.0, secondary(t))] {
            let room = (right - x).max(0.0);
            if value.is_empty() || room < 16.0 {
                continue;
            }
            let w = d.r.ui_text_width_as(&value, FONT_BODY, false).min(room * share);
            text(d, &value, Rect::new(x, row.y, w, row.h), color);
            x += w + GAP;
        }
    }
}

/// Testo su una riga, accorciato con «…».
fn text(d: &mut Draw, value: &str, r: Rect, color: u32) {
    if r.w <= 0.0 {
        return;
    }
    let shown = shorten(value, r.w, |s| d.r.ui_text_width_as(s, FONT_BODY, false));
    d.text_as(&shown, r.x, text_top(r.y, r.h), r.w + 2.0, r.h, hex(color), FONT_BODY, false);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::chat::delegation::{DelegateCard, DelegateStatus};
    use crate::entity::chat::{ChatEvent, Engine, Step, StepKind, UserMessage};

    /// `n` deleghe al lavoro.
    fn conv(n: usize) -> Conversation {
        mixed(n, 0)
    }

    /// `busy` deleghe al lavoro, poi `done` finite.
    fn mixed(busy: usize, done: usize) -> Conversation {
        let mut c = Conversation::default();
        c.send(UserMessage::text("vai"), 1);
        for i in 0..busy + done {
            let mut card = DelegateCard::new(&format!("d{i}"), "documentatore", Engine::Claude, "fai", 100 + i as u64);
            if i >= busy {
                card.status = DelegateStatus::Finished;
                card.ended_at = Some(200 + i as u64);
            }
            c.apply(ChatEvent::Delegate { card }, 2);
        }
        c
    }

    fn view(c: &Conversation) -> AgentsView {
        let mut v = AgentsView { stop_w: 50.0, ..AgentsView::default() };
        v.update(c);
        v.place(Rect::new(0.0, 0.0, 400.0, v.wanted()));
        v
    }

    fn open(v: &mut AgentsView) {
        assert!(v.toggle());
        v.place(Rect::new(0.0, 100.0, 400.0, v.wanted()));
    }

    #[test]
    fn la_riga_c_e_solo_con_degli_agenti() {
        let mut v = view(&Conversation::default());
        assert_eq!(v.wanted(), 0.0);
        assert!(!v.toggle());
        assert_eq!(v.part_at(1.0, 1.0), None);
        assert_eq!(view(&conv(3)).wanted(), ROW_H);
        let mut hidden = AgentsView { hidden: true, ..AgentsView::default() };
        hidden.update(&conv(3));
        assert_eq!(hidden.wanted(), 0.0, "nel pane di un delegato non c'è");
    }

    #[test]
    fn testo_della_riga() {
        assert_eq!(summary(&view(&mixed(1, 4)).list), "1 agente al lavoro");
        let mut c = conv(1);
        let step = Step { id: "t".into(), kind: StepKind::Task, title: "cerca".into(), ..Default::default() };
        c.apply(ChatEvent::Step { step }, 3);
        assert_eq!(summary(&view(&c).list), "2 agenti al lavoro");
    }

    #[test]
    fn chi_ha_finito_esce_dall_elenco() {
        let mut v = view(&mixed(1, 2));
        open(&mut v);
        assert_eq!((v.wanted(), v.id(0), v.id(1)), (2.0 * ROW_H, Some(AgentId::Delegate("d0".into())), None));
        // Finito anche l'ultimo, la riga sparisce e l'elenco si richiude.
        v.update(&mixed(0, 3));
        assert_eq!((v.wanted(), v.open), (0.0, false));
    }

    #[test]
    fn click_su_righe_e_ferma() {
        let mut c = conv(2);
        let step = Step { id: "t".into(), kind: StepKind::Task, title: "cerca".into(), ..Default::default() };
        c.apply(ChatEvent::Step { step }, 3);
        let mut v = view(&c);
        assert_eq!(v.part_at(10.0, 5.0).map(|p| p.0), Some(AgentsPart::Header));
        open(&mut v);
        assert_eq!(v.wanted(), 4.0 * ROW_H);
        let at = |v: &AgentsView, x, row: usize| v.part_at(x, 100.0 + row as f32 * ROW_H + ROW_H / 2.0).map(|p| p.0);
        assert_eq!(at(&v, 10.0, 0), Some(AgentsPart::Row(0)));
        assert_eq!(at(&v, 350.0, 0), Some(AgentsPart::Stop(0)), "delega al lavoro");
        assert_eq!(at(&v, 350.0, 2), Some(AgentsPart::Row(2)), "un subagente non si ferma: niente «Ferma»");
        for row in [0, 2] {
            assert_eq!(at(&v, 390.0, row), Some(AgentsPart::Open(row)), "ogni voce si apre in un pane");
        }
        assert_eq!(at(&v, 10.0, 3), Some(AgentsPart::Header));
        assert_eq!(v.id(0), Some(AgentId::Delegate("d0".into())));
        assert_eq!(v.id(2), Some(AgentId::Step("t".into())));
        assert!(v.close() && !v.close());
        assert_eq!(v.rows(), 0);
    }

    #[test]
    fn oltre_otto_voci_si_scorre() {
        let c = conv(11);
        let mut v = view(&c);
        assert!(!v.wheel(false), "chiuso non scorre");
        open(&mut v);
        assert_eq!((v.wanted(), v.rows()), ((MAX_ROWS + 1) as f32 * ROW_H, MAX_ROWS));
        assert!(v.wheel(false) && v.wheel(false) && v.wheel(false) && v.wheel(false));
        assert_eq!(v.first, 3, "non oltre l'ultima");
        assert_eq!(v.part_at(10.0, 101.0).map(|p| p.0), Some(AgentsPart::Row(3)));
        assert!(v.wheel(true));
        v.update(&c);
        v.place(v.area);
        assert_eq!(v.first, 2, "resta dov'è");
        let mut all = view(&conv(3));
        assert_eq!(all.list.len(), 3);
        open(&mut all);
        assert!(!all.wheel(false), "ci sta tutto");
    }

    #[test]
    fn la_scheda_di_un_subagente_si_raggiunge_dalla_voce() {
        let mut c = conv(1);
        let step = Step { id: "t".into(), kind: StepKind::Task, title: "cerca".into(), ..Default::default() };
        c.apply(ChatEvent::Step { step }, 3);
        let mut log = crate::boundary::ui::chat::log::Log::default();
        assert!(log.reveal_agent(&c, &AgentId::Step("t".into())));
        assert!(log.reveal_agent(&c, &AgentId::Delegate("d0".into())));
        assert!(!log.reveal_agent(&c, &AgentId::Step("manca".into())));
    }
}
