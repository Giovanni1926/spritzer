//! Sezione "SESSIONI" in fondo alla colonna dell'albero: sessioni degli agenti della cartella
//! del workspace. Prima i gruppi creati dall'utente (`src/entity/session_groups.rs`), poi le
//! sessioni senza gruppo, divise per agente (Claude Code, Codex). Click su una sessione = la
//! riprende (o porta al terminale in cui gira già); tasto destro = menu (riprendi, fork, gruppi,
//! elimina, …) gestito da `App`.
//! I dati arrivano da [`crate::boundary::system::sessions::Lister`]; studio in
//! `docs/studi/STUDIO-SESSIONI.md`.

use crate::boundary::platform::gfx::{Draw, hex};
use crate::boundary::system::sessions::SessionInfo;
use crate::boundary::system::usage::{self, Agent};
use crate::boundary::ui::icons::Icon;
use crate::boundary::ui::es;
use crate::entity::layout::Rect;
use crate::entity::style::glyph;
use crate::entity::session_groups::FolderGroups;
use crate::entity::theme::Theme;
use std::borrow::Cow;
use std::sync::Arc;

const HEAD_H: f32 = 26.0;
const ROW_H: f32 = 22.0;

fn head_h() -> f32 {
    crate::boundary::ui::es(HEAD_H)
}

fn row_h() -> f32 {
    crate::boundary::ui::es(ROW_H)
}
/// Quota massima della colonna occupata dalla sezione aperta.
const MAX_FRAC: f32 = 0.4;
/// Ordine dei gruppi.
const AGENTS: [Agent; 4] = [Agent::Claude, Agent::Codex, Agent::OpenCode, Agent::Copilot];

/// Riga della lista: intestazione di un gruppo dell'utente (indice, numero di sessioni), di un
/// agente (agente, numero di sessioni senza gruppo) o sessione (indice; `true` = in un gruppo
/// dell'utente, con l'icona dell'agente davanti al titolo).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Row {
    UserGroup(usize, usize),
    Group(Agent, usize),
    Session(usize, bool),
}

/// Cosa c'è sotto il mouse.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Hit {
    /// Intestazione SESSIONI: apre o chiude la sezione.
    Header,
    /// Pulsante ⟳ dell'intestazione.
    Refresh,
    /// Intestazione di un gruppo per agente: lo apre o lo chiude.
    Group(Agent),
    /// Intestazione di un gruppo dell'utente (nome): lo apre o lo chiude; tasto destro = menu.
    UserGroup(String),
    Session(SessionInfo),
}

pub struct SessionsView {
    list: Arc<Vec<SessionInfo>>,
    /// Sezione aperta (chiusa = solo l'intestazione).
    pub open: bool,
    /// Gruppi per agente chiusi.
    closed: Vec<Agent>,
    /// Gruppi dell'utente della cartella corrente.
    groups: FolderGroups,
    /// Gruppi dell'utente chiusi (per nome).
    closed_groups: Vec<String>,
    /// Prima riga visibile.
    scroll: usize,
    /// Dati arrivati almeno una volta per la cartella corrente.
    loaded: bool,
}

impl Default for SessionsView {
    fn default() -> Self {
        Self { list: Arc::default(), open: true, closed: Vec::new(), groups: FolderGroups::default(), closed_groups: Vec::new(), scroll: 0, loaded: false }
    }
}

pub fn agent_label(a: Agent) -> &'static str {
    match a {
        Agent::Claude => "Claude Code",
        Agent::Codex => "Codex",
        Agent::OpenCode => "opencode",
        Agent::Copilot => "GitHub Copilot",
    }
}

/// Tempo trascorso, breve («5 min», «3 g fa», …).
fn age_text(now: i64, modified: i64) -> String {
    if now - modified > 2 * 86_400 {
        crate::entity::i18n::fill("{} g fa", &[&((now - modified) / 86_400).to_string()])
    } else {
        usage::ago((now - modified).max(0))
    }
}

/// Testo del tooltip di una sessione: titolo intero (nome personalizzato se c'è), titolo
/// originale se rinominata, poi agente e ultima attività. Le righe sono separate da `\n`.
fn session_tip(s: &SessionInfo, custom: Option<&str>, now: i64) -> String {
    let mut text = custom.unwrap_or(&s.title).to_string();
    if custom.is_some_and(|c| c != s.title) {
        text.push('\n');
        text.push_str(&crate::entity::i18n::fill("Titolo originale: {}", &[&s.title]));
    }
    text.push('\n');
    text.push_str(&format!("{} · {}", agent_label(s.agent), age_text(now, s.modified)));
    text
}

fn agent_icon(a: Agent) -> Icon {
    match a {
        Agent::Claude => Icon::Claude,
        Agent::Codex => Icon::Codex,
        Agent::OpenCode => Icon::OpenCode,
        Agent::Copilot => Icon::Copilot,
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

    /// Gruppi dell'utente della cartella. True se sono cambiati.
    pub fn set_groups(&mut self, groups: &FolderGroups) -> bool {
        if *groups == self.groups {
            return false;
        }
        self.groups = groups.clone();
        self.scroll = self.scroll.min(self.rows().len().saturating_sub(1));
        true
    }

    fn rows(&self) -> Vec<Row> {
        let mut v = Vec::new();
        if !self.open {
            return v;
        }
        // Gruppo dell'utente di ogni sessione dell'elenco.
        let group: Vec<Option<usize>> = self.list.iter().map(|s| self.groups.group_of(&s.key())).collect();
        for (gi, g) in self.groups.groups.iter().enumerate() {
            let mut idx: Vec<usize> = (0..self.list.len()).filter(|i| group[*i] == Some(gi)).collect();
            idx.sort_by_key(|i| std::cmp::Reverse(self.list[*i].modified));
            v.push(Row::UserGroup(gi, idx.len()));
            if !self.closed_groups.contains(&g.name) {
                v.extend(idx.into_iter().map(|i| Row::Session(i, true)));
            }
        }
        for a in AGENTS {
            let idx: Vec<usize> = self.list.iter().enumerate().filter(|(i, s)| s.agent == a && group[*i].is_none()).map(|(i, _)| i).collect();
            if idx.is_empty() {
                continue;
            }
            v.push(Row::Group(a, idx.len()));
            if !self.closed.contains(&a) {
                v.extend(idx.into_iter().map(|i| Row::Session(i, false)));
            }
        }
        v
    }

    /// Altezza della sezione in una colonna alta `col_h`.
    pub fn height(&self, col_h: f32) -> f32 {
        if !self.open {
            return head_h();
        }
        let rows = self.rows().len().max(1);
        (head_h() + rows as f32 * row_h() + 6.0).min(col_h * MAX_FRAC).max(head_h())
    }

    fn rows_fit(r: Rect) -> usize {
        ((r.h - head_h() - 2.0) / row_h()).floor().max(0.0) as usize
    }

    fn refresh_button(r: Rect) -> Rect {
        // Centrato nell'intestazione, che cresce con «Testo degli explorer» (a scala 1: y + 2).
        Rect::new(r.x + r.w - 30.0, r.y + 2.0 + (head_h() - HEAD_H) / 2.0, 24.0, 22.0)
    }

    /// Indice (in `rows`) della riga sotto il punto.
    fn row_at(&self, r: Rect, x: f32, y: f32) -> Option<usize> {
        if !r.contains(x, y) || y < r.y + head_h() {
            return None;
        }
        let i = self.scroll + ((y - r.y - head_h()) / row_h()).floor() as usize;
        (i < self.scroll + Self::rows_fit(r) && i < self.rows().len()).then_some(i)
    }

    pub fn hit(&self, r: Rect, x: f32, y: f32) -> Option<Hit> {
        if !r.contains(x, y) {
            return None;
        }
        if y < r.y + head_h() {
            return Some(if Self::refresh_button(r).contains(x, y) { Hit::Refresh } else { Hit::Header });
        }
        Some(match self.rows()[self.row_at(r, x, y)?] {
            Row::UserGroup(gi, _) => Hit::UserGroup(self.groups.groups[gi].name.clone()),
            Row::Group(a, _) => Hit::Group(a),
            Row::Session(i, _) => Hit::Session(self.list[i].clone()),
        })
    }

    /// Tooltip sotto il punto: pulsante dell'intestazione o riga di una sessione (titolo intero,
    /// titolo originale se rinominata, agente e ultima attività). Rettangolo e indice della riga
    /// sono quelli di `row_at`, quindi seguono la scala «Testo degli explorer».
    pub fn tooltip_at(&self, r: Rect, x: f32, y: f32) -> Option<(Rect, Cow<'static, str>)> {
        if !r.contains(x, y) {
            return None;
        }
        let tr = crate::entity::i18n::tr;
        if y < r.y + head_h() {
            let rb = Self::refresh_button(r);
            if rb.contains(x, y) {
                return Some((rb, tr("Aggiorna l'elenco delle sessioni").into()));
            }
            let text = if self.open { "Nascondi le sessioni" } else { "Mostra le sessioni degli agenti in questa cartella" };
            return Some((Rect::new(r.x, r.y, r.w, head_h()), tr(text).into()));
        }
        let i = self.row_at(r, x, y)?;
        let Row::Session(si, _) = self.rows()[i] else { return None };
        let s = &self.list[si];
        let row = Rect::new(r.x, r.y + head_h() + (i - self.scroll) as f32 * row_h(), r.w - 1.0, row_h());
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
        Some((row, session_tip(s, self.groups.custom_name(&s.key()), now).into()))
    }

    /// Chiave per l'effetto hover (0 = niente).
    pub fn hover_key(&self, r: Rect, x: f32, y: f32) -> u32 {
        if !r.contains(x, y) {
            return 0;
        }
        if y < r.y + head_h() {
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
            Hit::UserGroup(name) => {
                if let Some(i) = self.closed_groups.iter().position(|c| c == name) {
                    self.closed_groups.remove(i);
                } else {
                    self.closed_groups.push(name.clone());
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
        // Livello `chrome` della colonna, filo `border` sopra e verso l'area dei pane.
        let o = crate::entity::style::tones(t);
        d.fill(r.x, r.y, r.w, r.h, hex(o.chrome));
        d.fill(r.x, r.y, r.w - 1.0, 1.0, hex(o.border));
        d.fill(r.x + r.w - 1.0, r.y, 1.0, r.h, hex(o.border));
        let hov = |y: f32, h: f32| hover.is_some_and(|(hx, hy)| hx >= r.x && hx < r.x + r.w && hy >= y && hy < y + h);
        if hov(r.y, head_h()) && !hover.is_some_and(|(x, y)| Self::refresh_button(r).contains(x, y)) {
            crate::boundary::ui::structure::row_hover(d, t, r.x, r.w, r.y + 1.0, head_h() - 1.0);
        }
        let n = self.list.len();
        // Freccia (ChevronSmall da 8) ed etichetta di sezione Semibold 11, senza maiuscolo forzato.
        crate::boundary::ui::widgets::tree_arrow(d, Rect::new(r.x + 10.0, r.y + 1.0, es(12.0), head_h() - 1.0), self.open, es(crate::entity::style::ICON_XS), hex(t.muted));
        let head = if n > 0 { format!("{} · {n}", crate::entity::i18n::tr("Sessioni")) } else { crate::entity::i18n::tr("Sessioni").to_string() };
        crate::boundary::ui::structure::section_label(d, t, &head, r.x + 12.0 + es(14.0), r.y + 1.0, r.w - 46.0 - es(14.0), head_h() - 1.0, crate::boundary::ui::explorer_scale());
        let rb = Self::refresh_button(r);
        let over = hover.is_some_and(|(x, y)| rb.contains(x, y));
        crate::boundary::ui::widgets::icon_button(d, t, rb, glyph::SYNC, glyph::Size::Column, glyph::Zone::Chrome, over, hex(if over { t.fg } else { t.muted }));
        if !self.open {
            d.pop_clip();
            return;
        }
        let top = r.y + head_h();
        let rows = self.rows();
        if rows.is_empty() {
            let msg = if self.loaded { "nessuna sessione in questa cartella" } else { "lettura delle sessioni…" };
            d.etext(crate::entity::i18n::tr(msg), r.x + 12.0, top, r.w - 24.0, row_h(), hex(t.muted));
        }
        let fit = Self::rows_fit(r);
        for (k, row) in rows.iter().skip(self.scroll).take(fit).enumerate() {
            let y = top + k as f32 * row_h();
            if hov(y, row_h()) {
                crate::boundary::ui::structure::row_hover(d, t, r.x, r.w, y, row_h());
            }
            match *row {
                Row::UserGroup(gi, count) => {
                    let name = &self.groups.groups[gi].name;
                    let open = !self.closed_groups.contains(name);
                    crate::boundary::ui::widgets::tree_arrow(d, Rect::new(r.x + 6.0, y, es(12.0), row_h()), open, es(crate::entity::style::ICON_XS), hex(t.muted));
                    d.fill_round(r.x + es(25.0), y + es(6.0), es(10.0), es(10.0), 2.0, hex(t.accent));
                    d.etext(&format!("{name}  {count}"), r.x + es(44.0), y + es(2.0), r.w - es(44.0) - 8.0, row_h(), hex(t.fg));
                }
                Row::Group(a, count) => {
                    let open = !self.closed.contains(&a);
                    crate::boundary::ui::widgets::tree_arrow(d, Rect::new(r.x + 6.0, y, es(12.0), row_h()), open, es(crate::entity::style::ICON_XS), hex(t.muted));
                    agent_icon(a).draw(d, t, r.x + es(22.0), y + es(3.0), es(16.0), 1.0);
                    d.etext(&format!("{}  {count}", agent_label(a)), r.x + es(44.0), y + es(2.0), r.w - es(44.0) - 8.0, row_h(), hex(t.fg));
                }
                Row::Session(i, grouped) => {
                    let s = &self.list[i];
                    let mut x0 = r.x + es(30.0);
                    if s.active_pid.is_some() {
                        d.fill_round(r.x + es(18.0), y + row_h() / 2.0 - es(3.0), es(6.0), es(6.0), es(3.0), hex(t.ok));
                    }
                    if grouped {
                        agent_icon(s.agent).draw(d, t, x0, y + es(4.0), es(14.0), 1.0);
                        x0 += es(20.0);
                    }
                    let age = age_text(now, s.modified);
                    let aw = d.r.etext_width(&age);
                    let right = r.x + r.w - 8.0;
                    let room = (right - x0 - aw - 8.0).max(0.0);
                    let title = self.groups.custom_name(&s.key()).unwrap_or(&s.title);
                    d.etext(title, x0, y + es(2.0), room, row_h(), hex(t.fg));
                    if right - aw > x0 + 40.0 {
                        d.etext(&age, right - aw, y + es(2.0), aw + 2.0, row_h(), hex(t.muted));
                    }
                }
            }
        }
        if rows.len() > fit && fit > 0 {
            let track = fit as f32 * row_h();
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
        SessionInfo { agent, id: id.into(), title: id.into(), cwd: "C:\\p".into(), modified: 0, active_pid: None, path: Default::default() }
    }

    fn view() -> SessionsView {
        let mut v = SessionsView::default();
        v.set(Some(Arc::new(vec![s(Agent::Claude, "a"), s(Agent::Codex, "x"), s(Agent::Claude, "b")])));
        v
    }

    #[test]
    fn rows_are_grouped_by_agent() {
        let v = view();
        assert_eq!(v.rows(), [Row::Group(Agent::Claude, 2), Row::Session(0, false), Row::Session(2, false), Row::Group(Agent::Codex, 1), Row::Session(1, false)]);
    }

    #[test]
    fn groups_and_section_collapse() {
        let mut v = view();
        assert!(v.toggle(&Hit::Group(Agent::Claude)));
        assert_eq!(v.rows(), [Row::Group(Agent::Claude, 2), Row::Group(Agent::Codex, 1), Row::Session(1, false)]);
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

    fn grouped() -> SessionsView {
        let mut v = view();
        let mut g = FolderGroups::default();
        g.create("Lavoro").unwrap();
        g.create("Vuoto").unwrap();
        g.assign("codex:x", "Lavoro");
        g.assign("claude:b", "Lavoro");
        assert!(v.set_groups(&g));
        assert!(!v.set_groups(&g));
        v
    }

    #[test]
    fn user_groups_come_first() {
        let v = grouped();
        assert_eq!(
            v.rows(),
            [
                Row::UserGroup(0, 2),
                Row::Session(1, true),
                Row::Session(2, true),
                Row::UserGroup(1, 0),
                Row::Group(Agent::Claude, 1),
                Row::Session(0, false),
            ]
        );
        let r = Rect::new(0.0, 0.0, 200.0, 400.0);
        assert_eq!(v.hit(r, 50.0, HEAD_H + 1.0), Some(Hit::UserGroup("Lavoro".into())));
        assert_eq!(v.hit(r, 50.0, HEAD_H + 3.0 * ROW_H + 1.0), Some(Hit::UserGroup("Vuoto".into())));
    }

    #[test]
    fn user_groups_collapse() {
        let mut v = grouped();
        assert!(v.toggle(&Hit::UserGroup("Lavoro".into())));
        assert_eq!(v.rows()[..3], [Row::UserGroup(0, 2), Row::UserGroup(1, 0), Row::Group(Agent::Claude, 1)]);
        assert!(v.toggle(&Hit::UserGroup("Lavoro".into())));
        assert_eq!(v.rows().len(), 6);
    }

    #[test]
    fn session_tooltip_rows_and_text() {
        let mut v = view();
        let r = Rect::new(0.0, 100.0, 200.0, 400.0);
        // Intestazione di gruppo: nessun tooltip; riga sessione: tutta la riga.
        assert!(v.tooltip_at(r, 50.0, 100.0 + HEAD_H + 1.0).is_none());
        let (row, text) = v.tooltip_at(r, 50.0, 100.0 + HEAD_H + ROW_H + 1.0).unwrap();
        assert_eq!((row.x, row.y, row.h), (0.0, 100.0 + HEAD_H + ROW_H, ROW_H));
        assert!(text.starts_with("a\nClaude Code"));
        // Rinominata: seconda riga con il titolo originale.
        let mut g = FolderGroups::default();
        g.rename_session("claude:a", "Nuovo", "a");
        v.set_groups(&g);
        let s0 = &v.list[0];
        let t = session_tip(s0, v.groups.custom_name(&s0.key()), 0);
        assert_eq!(t.lines().next(), Some("Nuovo"));
        assert!(t.lines().nth(1).unwrap().contains('a'));
        assert_eq!(t.lines().count(), 3);
    }

    #[test]
    fn height_is_bounded() {
        let v = view();
        assert_eq!(v.height(1000.0), HEAD_H + 5.0 * ROW_H + 6.0);
        assert!(v.height(100.0) <= 40.0 + 0.01);
    }
}
