//! Sezione "SESSIONI" in fondo alla colonna dell'albero: sessioni degli agenti della cartella
//! del workspace, raggruppate per agente (Claude Code, Codex). Click su una sessione = la riprende
//! (o porta al terminale in cui gira già); tasto destro = menu (riprendi, fork, …), gestito da `App`.
//! I dati arrivano da [`crate::boundary::system::sessions::Lister`]; studio in
//! `docs/STUDIO-SESSIONI.md`.

use crate::boundary::platform::gfx::{Draw, hex};
use crate::boundary::system::sessions::SessionInfo;
use crate::boundary::system::usage::{self, Agent};
use crate::boundary::ui::icons::Icon;
use crate::entity::layout::Rect;
use crate::entity::theme::Theme;
use std::sync::Arc;

const HEAD_H: f32 = 26.0;
const ROW_H: f32 = 22.0;
/// Quota massima della colonna occupata dalla sezione aperta.
const MAX_FRAC: f32 = 0.4;
/// Ordine dei gruppi.
const AGENTS: [Agent; 2] = [Agent::Claude, Agent::Codex];

/// Riga della lista: intestazione di un gruppo (agente, numero di sessioni) o sessione (indice).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Row {
    Group(Agent, usize),
    Session(usize),
}

/// Cosa c'è sotto il mouse.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Hit {
    /// Intestazione SESSIONI: apre o chiude la sezione.
    Header,
    /// Pulsante ⟳ dell'intestazione.
    Refresh,
    /// Intestazione di un gruppo: lo apre o lo chiude.
    Group(Agent),
    Session(SessionInfo),
}

pub struct SessionsView {
    list: Arc<Vec<SessionInfo>>,
    /// Sezione aperta (chiusa = solo l'intestazione).
    pub open: bool,
    /// Gruppi chiusi.
    closed: Vec<Agent>,
    /// Prima riga visibile.
    scroll: usize,
    /// Dati arrivati almeno una volta per la cartella corrente.
    loaded: bool,
}

impl Default for SessionsView {
    fn default() -> Self {
        Self { list: Arc::default(), open: true, closed: Vec::new(), scroll: 0, loaded: false }
    }
}

pub fn agent_label(a: Agent) -> &'static str {
    match a {
        Agent::Claude => "Claude Code",
        Agent::Codex => "Codex",
    }
}

fn agent_icon(a: Agent) -> Icon {
    match a {
        Agent::Claude => Icon::Claude,
        Agent::Codex => Icon::Codex,
    }
}

impl SessionsView {
    /// Nuovo elenco (`None` = scansione della cartella non ancora pronta).
    pub fn set(&mut self, list: Option<Arc<Vec<SessionInfo>>>) -> bool {
        let loaded = list.is_some();
        let list = list.unwrap_or_default();
        if loaded == self.loaded && (Arc::ptr_eq(&list, &self.list) || *list == *self.list) {
            return false;
        }
        self.list = list;
        self.loaded = loaded;
        self.scroll = self.scroll.min(self.rows().len().saturating_sub(1));
        true
    }

    fn rows(&self) -> Vec<Row> {
        let mut v = Vec::new();
        if !self.open {
            return v;
        }
        for a in AGENTS {
            let idx: Vec<usize> = self.list.iter().enumerate().filter(|(_, s)| s.agent == a).map(|(i, _)| i).collect();
            if idx.is_empty() {
                continue;
            }
            v.push(Row::Group(a, idx.len()));
            if !self.closed.contains(&a) {
                v.extend(idx.into_iter().map(Row::Session));
            }
        }
        v
    }

    /// Altezza della sezione in una colonna alta `col_h`.
    pub fn height(&self, col_h: f32) -> f32 {
        if !self.open {
            return HEAD_H;
        }
        let rows = self.rows().len().max(1);
        (HEAD_H + rows as f32 * ROW_H + 6.0).min(col_h * MAX_FRAC).max(HEAD_H)
    }

    fn rows_fit(r: Rect) -> usize {
        ((r.h - HEAD_H - 2.0) / ROW_H).floor().max(0.0) as usize
    }

    fn refresh_button(r: Rect) -> Rect {
        Rect::new(r.x + r.w - 30.0, r.y + 2.0, 24.0, 22.0)
    }

    /// Indice (in `rows`) della riga sotto il punto.
    fn row_at(&self, r: Rect, x: f32, y: f32) -> Option<usize> {
        if !r.contains(x, y) || y < r.y + HEAD_H {
            return None;
        }
        let i = self.scroll + ((y - r.y - HEAD_H) / ROW_H).floor() as usize;
        (i < self.scroll + Self::rows_fit(r) && i < self.rows().len()).then_some(i)
    }

    pub fn hit(&self, r: Rect, x: f32, y: f32) -> Option<Hit> {
        if !r.contains(x, y) {
            return None;
        }
        if y < r.y + HEAD_H {
            return Some(if Self::refresh_button(r).contains(x, y) { Hit::Refresh } else { Hit::Header });
        }
        Some(match self.rows()[self.row_at(r, x, y)?] {
            Row::Group(a, _) => Hit::Group(a),
            Row::Session(i) => Hit::Session(self.list[i].clone()),
        })
    }

    /// Chiave per l'effetto hover (0 = niente).
    pub fn hover_key(&self, r: Rect, x: f32, y: f32) -> u32 {
        if !r.contains(x, y) {
            return 0;
        }
        if y < r.y + HEAD_H {
            return if Self::refresh_button(r).contains(x, y) { 2 } else { 1 };
        }
        self.row_at(r, x, y).map_or(3, |i| 10 + i as u32)
    }

    /// Apre/chiude la sezione o un gruppo. True se è cambiato qualcosa.
    pub fn toggle(&mut self, hit: &Hit) -> bool {
        match hit {
            Hit::Header => self.open = !self.open,
            Hit::Group(a) => {
                if let Some(i) = self.closed.iter().position(|c| c == a) {
                    self.closed.remove(i);
                } else {
                    self.closed.push(*a);
                }
            }
            _ => return false,
        }
        self.scroll = self.scroll.min(self.rows().len().saturating_sub(1));
        true
    }

    pub fn wheel(&mut self, r: Rect, delta: i32) {
        let max = self.rows().len().saturating_sub(Self::rows_fit(r).max(1));
        self.scroll = (self.scroll as isize - delta as isize / 40).clamp(0, max as isize) as usize;
    }

    pub fn draw(&self, d: &mut Draw, t: &Theme, r: Rect, hover: Option<(f32, f32)>, now: i64) {
        if r.h <= 0.0 || r.w <= 0.0 {
            return;
        }
        d.push_clip(r.x, r.y, r.w, r.h);
        d.fill(r.x, r.y, r.w, r.h, hex(t.mantle));
        d.fill(r.x, r.y, r.w - 1.0, 1.0, hex(t.surface));
        d.fill(r.x + r.w - 1.0, r.y, 1.0, r.h, hex(t.surface));
        let hov = |y: f32, h: f32| hover.is_some_and(|(hx, hy)| hx >= r.x && hx < r.x + r.w && hy >= y && hy < y + h);
        if hov(r.y, HEAD_H) && !hover.is_some_and(|(x, y)| Self::refresh_button(r).contains(x, y)) {
            d.fill(r.x, r.y + 1.0, r.w - 1.0, HEAD_H - 1.0, hex(t.surface).with_alpha(0.5));
        }
        let arrow = if self.open { "▾" } else { "▸" };
        let n = self.list.len();
        let head = if n > 0 { format!("{arrow} {} · {n}", crate::entity::i18n::tr("SESSIONI")) } else { format!("{arrow} {}", crate::entity::i18n::tr("SESSIONI")) };
        d.ui_text(&head, r.x + 12.0, r.y + 5.0, r.w - 46.0, 20.0, hex(t.muted));
        let rb = Self::refresh_button(r);
        if hover.is_some_and(|(x, y)| rb.contains(x, y)) {
            d.fill(rb.x, rb.y, rb.w, rb.h, hex(t.surface));
        }
        d.ui_text("⟳", rb.x + 6.0, rb.y + 2.0, rb.w, rb.h, hex(t.muted));
        if !self.open {
            d.pop_clip();
            return;
        }
        let top = r.y + HEAD_H;
        let rows = self.rows();
        if rows.is_empty() {
            let msg = if self.loaded { "nessuna sessione in questa cartella" } else { "lettura delle sessioni…" };
            d.ui_text(crate::entity::i18n::tr(msg), r.x + 12.0, top, r.w - 24.0, ROW_H, hex(t.muted));
        }
        let fit = Self::rows_fit(r);
        for (k, row) in rows.iter().skip(self.scroll).take(fit).enumerate() {
            let y = top + k as f32 * ROW_H;
            if hov(y, ROW_H) {
                d.fill(r.x, y, r.w - 1.0, ROW_H, hex(t.surface).with_alpha(0.5));
            }
            match *row {
                Row::Group(a, count) => {
                    let arrow = if self.closed.contains(&a) { "▸" } else { "▾" };
                    d.ui_text(arrow, r.x + 8.0, y + 2.0, 12.0, ROW_H, hex(t.muted));
                    agent_icon(a).draw(d, t, r.x + 22.0, y + 3.0, 16.0, 1.0);
                    d.ui_text(&format!("{}  {count}", agent_label(a)), r.x + 44.0, y + 2.0, r.w - 52.0, ROW_H, hex(t.fg));
                }
                Row::Session(i) => {
                    let s = &self.list[i];
                    let x0 = r.x + 30.0;
                    if s.active_pid.is_some() {
                        d.fill_round(r.x + 18.0, y + ROW_H / 2.0 - 3.0, 6.0, 6.0, 3.0, hex(t.ok));
                    }
                    let age = usage::ago((now - s.modified).max(0));
                    let age = if now - s.modified > 2 * 86_400 { crate::entity::i18n::fill("{} g fa", &[&((now - s.modified) / 86_400).to_string()]) } else { age };
                    let aw = d.r.ui_text_width(&age);
                    let right = r.x + r.w - 8.0;
                    let room = (right - x0 - aw - 8.0).max(0.0);
                    d.ui_text(&s.title, x0, y + 2.0, room, ROW_H, hex(t.fg));
                    if right - aw > x0 + 40.0 {
                        d.ui_text(&age, right - aw, y + 2.0, aw + 2.0, ROW_H, hex(t.muted));
                    }
                }
            }
        }
        if rows.len() > fit && fit > 0 {
            let track = fit as f32 * ROW_H;
            let h = (track * fit as f32 / rows.len() as f32).max(10.0);
            let y = top + (track - h) * self.scroll as f32 / (rows.len() - fit) as f32;
            d.fill(r.x + r.w - 5.0, y, 3.0, h, hex(t.surface));
        }
        d.pop_clip();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(agent: Agent, id: &str) -> SessionInfo {
        SessionInfo { agent, id: id.into(), title: id.into(), cwd: "C:\\p".into(), modified: 0, active_pid: None }
    }

    fn view() -> SessionsView {
        let mut v = SessionsView::default();
        v.set(Some(Arc::new(vec![s(Agent::Claude, "a"), s(Agent::Codex, "x"), s(Agent::Claude, "b")])));
        v
    }

    #[test]
    fn rows_are_grouped_by_agent() {
        let v = view();
        assert_eq!(v.rows(), [Row::Group(Agent::Claude, 2), Row::Session(0), Row::Session(2), Row::Group(Agent::Codex, 1), Row::Session(1)]);
    }

    #[test]
    fn groups_and_section_collapse() {
        let mut v = view();
        assert!(v.toggle(&Hit::Group(Agent::Claude)));
        assert_eq!(v.rows(), [Row::Group(Agent::Claude, 2), Row::Group(Agent::Codex, 1), Row::Session(1)]);
        assert!(v.toggle(&Hit::Header));
        assert!(v.rows().is_empty());
        assert_eq!(v.height(1000.0), HEAD_H);
    }

    #[test]
    fn hit_finds_sessions() {
        let v = view();
        let r = Rect::new(0.0, 100.0, 200.0, 400.0);
        assert_eq!(v.hit(r, 50.0, 105.0), Some(Hit::Header));
        assert_eq!(v.hit(r, 185.0, 105.0), Some(Hit::Refresh));
        assert_eq!(v.hit(r, 50.0, 100.0 + HEAD_H + 1.0), Some(Hit::Group(Agent::Claude)));
        assert_eq!(v.hit(r, 50.0, 100.0 + HEAD_H + ROW_H + 1.0), Some(Hit::Session(s(Agent::Claude, "a"))));
        assert_eq!(v.hit(r, 50.0, 100.0 + HEAD_H + 4.0 * ROW_H + 1.0), Some(Hit::Session(s(Agent::Codex, "x"))));
        assert_eq!(v.hit(r, 50.0, 100.0 + HEAD_H + 6.0 * ROW_H), None);
    }

    #[test]
    fn height_is_bounded() {
        let v = view();
        assert_eq!(v.height(1000.0), HEAD_H + 5.0 * ROW_H + 6.0);
        assert!(v.height(100.0) <= 40.0 + 0.01);
    }
}
