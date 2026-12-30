//! Innesti di «$env» in `App`: variabili d'ambiente solo per gli agenti (modello in
//! src/entity/agent_env.rs, popover in src/boundary/ui/env_popover.rs). Pulsante nella barra
//! delle tab, tastiera, mouse e menu dei profili del popover, salvataggio in config.toml, variabili
//! all'avvio di un agente e riavvio con resume dei pannelli partiti con valori vecchi.

use super::chat_load_glue::{Done, PaneJob, SessionQuery, Task};
use super::{App, MenuCtx, PaneState, STATUS_H};
use crate::boundary::platform::clipboard;
use crate::boundary::platform::os::process_trees;
use crate::boundary::platform::window::PromptColors;
use crate::boundary::system::sessions::Finder;
use crate::boundary::ui::env_popover::{self, Col, Entry, Focus, Hit, Layout, Scope, View};
use crate::boundary::ui::form::{EditKey, LineEdit};
use crate::boundary::ui::menu::{Menu, MenuItem};
use crate::control::input::Wake;
use crate::control::workspace::Program;
use crate::entity::agent_env::{self, AgentEnv, EnvVar, ErrorKind, ParseError, Target};
use crate::entity::onboarding::HintEvent;
use crate::entity::i18n::{fill, tr};
use crate::entity::layout::PaneId;
use crate::entity::theme::Theme;
use std::collections::VecDeque;

const RESTARTING: &str = "riavvio in corso…";

/// Menu del profilo: «nessuno», un profilo (base + indice), nuovo, rinomina, elimina.
const ID_NONE: u32 = 1;
const ID_NEW: u32 = 2;
const ID_RENAME: u32 = 3;
const ID_DELETE: u32 = 4;
const ID_PROFILE: u32 = 100;

/// Menu del tasto destro su un campo di testo.
const ID_CUT: u32 = 1;
const ID_COPY: u32 = 2;
const ID_PASTE: u32 = 3;
const ID_ALL: u32 = 4;

fn colors(t: &Theme) -> PromptColors {
    PromptColors { bg: t.mantle, fg: t.fg, muted: t.muted, field: t.surface, accent: t.accent, warn: t.warn, err: t.err }
}

/// Agente di un programma, se è un agente a cui passare le variabili (non shell né sandbox).
pub(super) fn program_target(p: &Program) -> Option<Target> {
    if matches!(p, Program::Chat(_)) {
        return None;
    }
    p.app().and_then(Target::from_app)
}

fn list(env: &AgentEnv, s: Scope) -> &[EnvVar] {
    match s {
        Scope::Common => &env.vars,
        Scope::Profile => env.active_profile().map_or(&[][..], |p| &p.vars),
    }
}

fn list_mut(env: &mut AgentEnv, s: Scope) -> Option<&mut Vec<EnvVar>> {
    match s {
        Scope::Common => Some(&mut env.vars),
        Scope::Profile => env.active_profile_mut().map(|p| &mut p.vars),
    }
}

/// Terminali da riavviare con le variabili nuove, con il programma che ne riprende la sessione.
pub(super) struct Restart {
    /// Lavoro che i pane aspettano (`chat_load_glue.rs`).
    job: u64,
    /// Chiesto dall'intestazione di un pane, non da «Riavvia tutti».
    one: bool,
    left: VecDeque<(PaneId, Program)>,
    done: usize,
    skipped: usize,
}

impl Restart {
    fn summary(&self) -> String {
        let msg = fill("{} riavviati", &[&self.done.to_string()]);
        if self.skipped == 0 {
            return msg;
        }
        format!("{msg} · {}", fill("{} al lavoro saltati (restano segnati)", &[&self.skipped.to_string()]))
    }
}

/// Programmi che riprendono le sessioni dei pane: quella del pane se si trova, altrimenti l'ultima
/// della cartella (id vuoto, `--continue`/`resume --last`). Processi e cartelle si leggono una volta
/// sola per tutti.
fn resume_programs(queries: &[(PaneId, SessionQuery)]) -> VecDeque<(PaneId, Program)> {
    // Un pane senza processo (pid 0) ha un albero che non serve a nessuno.
    let trees = process_trees(&queries.iter().map(|(_, q)| q.pid.unwrap_or(0)).collect::<Vec<_>>());
    let mut finder = Finder::default();
    let program = |((id, q), tree): (&(PaneId, SessionQuery), Vec<u32>)| {
        let tree = if q.pid.is_some() { tree } else { Vec::new() };
        let session = q.resolve(&mut finder, &tree).0.unwrap_or_default();
        (*id, Program::Resume { agent: q.agent.into(), id: session, fork: false })
    };
    queries.iter().zip(trees).map(program).collect()
}

/// Riassunto degli elementi scartati di una riga o di un `.env`.
fn errors_text(errs: &[ParseError]) -> String {
    errs.iter()
        .take(3)
        .map(|e| {
            let why = match e.kind {
                ErrorKind::NoEquals => tr("manca «=»"),
                ErrorKind::EmptyName => tr("nome vuoto"),
                ErrorKind::InvalidName => tr("nome non valido"),
                ErrorKind::Unterminated => tr("virgolette non chiuse"),
            };
            format!("{} {}: {why}", e.pos, e.text.chars().take(24).collect::<String>())
        })
        .collect::<Vec<_>>()
        .join(" · ")
}

impl App {
    // ---------- avvio e impronte ----------

    /// Variabili da aggiungere all'avvio di `program` e impronta con cui parte: solo per gli agenti.
    pub(super) fn env_for_spawn(&self, program: &Program) -> (Vec<(String, String)>, Option<(Target, u64)>) {
        let Some(t) = program_target(program) else { return (Vec::new(), None) };
        let vars = self.config.agent_env.resolve(t, &agent_env::process_env);
        let fp = agent_env::fingerprint_of(&vars);
        (vars, Some((t, fp)))
    }

    /// Impronte attuali per ogni agente (indice in `Target::AGENTS`).
    fn env_current(&self) -> [u64; 5] {
        Target::AGENTS.map(|t| self.config.agent_env.fingerprint(t, &agent_env::process_env))
    }

    fn env_is_outdated(p: &PaneState, cur: &[u64; 5]) -> bool {
        agent_env::outdated(p.env_fp, |t| Target::AGENTS.iter().position(|a| *a == t).map_or(0, |i| cur[i]))
    }

    /// Terminali di agenti partiti con variabili diverse da quelle attuali.
    pub(super) fn env_outdated_panes(&self) -> Vec<PaneId> {
        let cur = self.env_current();
        let mut v: Vec<PaneId> = self.panes.iter().filter(|(_, p)| Self::env_is_outdated(p, &cur)).map(|(id, _)| *id).collect();
        v.sort_by_key(|id| id.0);
        v
    }

    pub(super) fn env_pane_outdated(&self, id: PaneId) -> bool {
        let cur = self.env_current();
        self.panes.get(&id).is_some_and(|p| Self::env_is_outdated(p, &cur))
    }

    // ---------- pulsante nella barra delle tab ----------

    /// Testo del pulsante «$env».
    pub(super) fn env_button_label(&self) -> String {
        self.config.agent_env.button_label()
    }

    // Il riquadro del pulsante è nella barra del titolo: `env_button_rect` in titlebar.rs.

    pub(super) fn env_toggle(&mut self) {
        if self.env.open {
            self.env_close();
        } else {
            self.env.open = true;
            self.env.focus = Focus::None;
            self.env.msg = None;
            self.env.reveal.clear();
            self.tooltip_hide(false);
            self.invalidate();
        }
    }

    /// Chiude il popover salvando le modifiche.
    pub(super) fn env_close(&mut self) {
        self.env_mouse_up();
        self.env.open = false;
        self.env.focus = Focus::None;
        self.env.reveal.clear();
        self.env_save();
        self.invalidate();
        self.fire_hint(HintEvent::EnvRestart);
    }

    fn env_save(&mut self) {
        if let Err(e) = self.config.save() {
            self.status_msg = fill("salvataggio di config.toml: {}", &[&e.to_string()]);
        }
    }

    // ---------- impaginazione ----------

    pub(super) fn env_dups(&self) -> (Vec<String>, Vec<String>) {
        let e = &self.config.agent_env;
        (agent_env::duplicates(&e.vars), e.active_profile().map(|p| agent_env::duplicates(&p.vars)).unwrap_or_default())
    }

    /// Vista e impaginazione del popover (chiamata a ogni evento: costa poco).
    pub(super) fn env_layout(&self) -> Layout {
        let (dc, dp) = self.env_dups();
        let v = self.env_view(&dc, &dp, self.env_outdated_panes().len());
        let (w, h) = self.client_dip();
        self.env.layout(&v, self.env_button_rect(), (w, h - STATUS_H), &|s| self.renderer.ui_text_width(s))
    }

    pub(super) fn env_view<'a>(&'a self, dup_common: &'a [String], dup_profile: &'a [String], outdated: usize) -> View<'a> {
        let e = &self.config.agent_env;
        View {
            profile: e.active_profile().map(|p| p.name.as_str()),
            common: &e.vars,
            profile_vars: e.active_profile().map(|p| p.vars.as_slice()),
            dup_common,
            dup_profile,
            outdated,
        }
    }

    fn env_hit(&self, x: f32, y: f32) -> Option<Hit> {
        let l = self.env_layout();
        let (dc, dp) = self.env_dups();
        let v = self.env_view(&dc, &dp, 0);
        self.env.hit(&l, &v, x, y)
    }

    /// Cursore sopra il popover (o `None` fuori).
    pub(super) fn env_cursor(&self, x: f32, y: f32) -> Option<crate::control::input::CursorKind> {
        use crate::control::input::CursorKind;
        let h = self.env_hit(x, y)?;
        Some(if h.clickable() {
            CursorKind::Hand
        } else if h.text() {
            CursorKind::IBeam
        } else {
            CursorKind::Arrow
        })
    }

    pub(super) fn env_mouse_move(&mut self, x: f32, y: f32) {
        if self.env.drag {
            // Oltre il bordo del campo la selezione continua e il testo scorre.
            self.env_place_caret(x, true);
            self.invalidate();
            return;
        }
        let h = self.env_hit(x, y);
        if h != self.env.hover {
            self.env.hover = h;
            self.invalidate();
        }
    }

    pub(super) fn env_wheel(&mut self, delta: i32) {
        let l = self.env_layout();
        if l.empty.is_some() {
            return;
        }
        let total = self.env_entries().len();
        let max = total.saturating_sub(l.rows.len());
        self.env.scroll = if delta > 0 { self.env.scroll.saturating_sub(2) } else { (self.env.scroll + 2).min(max) };
        self.invalidate();
    }

    fn env_entries(&self) -> Vec<Entry> {
        let e = &self.config.agent_env;
        env_popover::entries(e.vars.len(), e.active_profile().map(|p| p.vars.len()))
    }

    // ---------- fuoco e modifica ----------

    fn env_cell_text(&self, s: Scope, i: usize, c: Col) -> Option<String> {
        let v = list(&self.config.agent_env, s).get(i)?;
        Some(if c == Col::Name { v.name.clone() } else { v.value.clone() })
    }

    /// Porta il fuoco su una cella (o sul campo riga), con il testo nel campo in modifica.
    fn env_focus(&mut self, f: Focus) {
        self.env.focus = f;
        if let Focus::Cell(s, i, c) = f {
            let text = self.env_cell_text(s, i, c).unwrap_or_default();
            self.env.edit = LineEdit::new(&text, false);
            if let Some(idx) = self.env_entries().iter().position(|e| *e == Entry::Var(s, i)) {
                let max = self.env_layout().max_rows;
                self.env.ensure_visible(idx, max);
            }
        }
        self.env_keep_caret();
        self.invalidate();
    }

    /// Riscrive il testo in modifica nella cella con il fuoco.
    fn env_write_back(&mut self) {
        let Focus::Cell(s, i, c) = self.env.focus else { return };
        let text = self.env.edit.text.clone();
        let Some(v) = list_mut(&mut self.config.agent_env, s).and_then(|l| l.get_mut(i)) else { return };
        match c {
            Col::Name => v.name = text,
            Col::Value => {
                if v.value != text {
                    v.value = text;
                    // Valore nuovo: il blob cifrato vecchio non vale più (lo rifà il salvataggio).
                    v.sealed = None;
                    if v.broken {
                        v.broken = false;
                        v.enabled = true;
                    }
                }
            }
        }
    }

    /// Celle di testo in ordine di tabulazione.
    fn env_cells(&self) -> Vec<(Scope, usize, Col)> {
        self.env_entries()
            .into_iter()
            .filter_map(|e| match e {
                Entry::Var(s, i) => Some([(s, i, Col::Name), (s, i, Col::Value)]),
                Entry::Header(_) => None,
            })
            .flatten()
            .collect()
    }

    fn env_tab(&mut self, back: bool) {
        let cells = self.env_cells();
        let next = match self.env.focus {
            Focus::Cell(s, i, c) => {
                let pos = cells.iter().position(|x| *x == (s, i, c));
                match (pos, back) {
                    (Some(0), true) => Focus::Line,
                    (Some(p), true) => Focus::Cell(cells[p - 1].0, cells[p - 1].1, cells[p - 1].2),
                    (Some(p), false) if p + 1 < cells.len() => Focus::Cell(cells[p + 1].0, cells[p + 1].1, cells[p + 1].2),
                    _ => Focus::Line,
                }
            }
            Focus::Line | Focus::None => match (back, cells.first(), cells.last()) {
                (false, Some(&(s, i, c)), _) => Focus::Cell(s, i, c),
                (true, _, Some(&(s, i, c))) => Focus::Cell(s, i, c),
                _ => Focus::Line,
            },
        };
        self.env_focus(next);
    }

    /// Freccia su/giù: stessa colonna nella variabile prima/dopo.
    fn env_vertical(&mut self, up: bool) {
        let cells = self.env_cells();
        let col = match self.env.focus {
            Focus::Cell(_, _, c) => c,
            _ => Col::Name,
        };
        let rows: Vec<(Scope, usize)> = cells.iter().filter(|c| c.2 == col).map(|c| (c.0, c.1)).collect();
        let cur = match self.env.focus {
            Focus::Cell(s, i, _) => rows.iter().position(|r| *r == (s, i)),
            _ => None,
        };
        let next = match (cur, up) {
            (Some(p), true) if p > 0 => Some(rows[p - 1]),
            (Some(p), false) if p + 1 < rows.len() => Some(rows[p + 1]),
            (None, _) => rows.first().copied(),
            _ => None,
        };
        if let Some((s, i)) = next {
            self.env_focus(Focus::Cell(s, i, col));
        }
    }

    /// Elenco a cui vanno nuove righe, riga incollata e `.env`: quello della cella con il fuoco,
    /// altrimenti il profilo attivo, altrimenti le comuni.
    fn env_scope(&self) -> Scope {
        match self.env.focus {
            Focus::Cell(s, _, _) => s,
            _ if self.config.agent_env.active_profile().is_some() => Scope::Profile,
            _ => Scope::Common,
        }
    }

    // ---------- tastiera ----------

    /// Tasto con il popover aperto. Ritorna true se arriverà un carattere da scrivere (non va
    /// scartato).
    pub(super) fn env_key(&mut self, vk: u16) -> bool {
        use crate::entity::keys::{VK_DOWN, VK_ESCAPE, VK_RETURN, VK_TAB, VK_UP};
        let (ctrl, shift) = (self.mods.ctrl && !self.mods.alt, self.mods.shift);
        match vk {
            VK_ESCAPE => {
                self.env_close();
                return false;
            }
            VK_TAB => {
                self.env_tab(shift);
                return false;
            }
            VK_RETURN if self.env.focus == Focus::Line => {
                self.env_apply_line();
                return false;
            }
            VK_RETURN | VK_DOWN => {
                self.env_vertical(false);
                return false;
            }
            VK_UP => {
                self.env_vertical(true);
                return false;
            }
            _ => {}
        }
        let res = match self.env.focus {
            Focus::Line => self.env.line.key(vk, ctrl, shift),
            Focus::Cell(..) => {
                let r = self.env.edit.key(vk, ctrl, shift);
                if r == EditKey::Done {
                    self.env_write_back();
                }
                r
            }
            Focus::None => EditKey::Ignored,
        };
        self.env_keep_caret();
        self.invalidate();
        res == EditKey::Char
    }

    pub(super) fn env_char(&mut self, c: char) {
        match self.env.focus {
            Focus::Line => {
                self.env.line.char(c);
            }
            Focus::Cell(..) => {
                if self.env.edit.char(c) {
                    self.env_write_back();
                }
            }
            Focus::None => return,
        }
        self.env_keep_caret();
        self.invalidate();
    }

    // ---------- mouse ----------

    /// Click sinistro con il popover aperto: fuori lo chiude (e il click finisce lì).
    pub(super) fn env_click(&mut self, x: f32, y: f32, double: bool) {
        let Some(hit) = self.env_hit(x, y) else {
            self.env_close();
            return;
        };
        self.env.msg = None;
        let env = &mut self.config.agent_env;
        match hit {
            Hit::Close => self.env_close(),
            Hit::Help => crate::boundary::platform::browser::open_external(&crate::entity::guide::topic_url(crate::entity::i18n::lang(), crate::entity::guide::Topic::EnvVariables)),
            Hit::Profile => {
                let r = self.env_layout().profile;
                self.env_profile_menu(r.x, r.y + r.h);
            }
            Hit::Add(s) => {
                if let Some(l) = list_mut(env, s) {
                    l.push(EnvVar::new("", ""));
                    let i = l.len() - 1;
                    self.env_focus(Focus::Cell(s, i, Col::Name));
                    self.env_save();
                }
            }
            Hit::Cell(s, i, c) => {
                if self.env.focus != Focus::Cell(s, i, c) {
                    self.env_focus(Focus::Cell(s, i, c));
                }
                self.env_press_text(x, double);
            }
            Hit::Line => {
                self.env.focus = Focus::Line;
                self.env_press_text(x, double);
            }
            Hit::Eye(s, i) => {
                if let Some(p) = self.env.reveal.iter().position(|r| *r == (s, i)) {
                    self.env.reveal.remove(p);
                } else {
                    self.env.reveal.push((s, i));
                }
            }
            Hit::Target(s, i) => {
                if let Some(v) = list_mut(env, s).and_then(|l| l.get_mut(i)) {
                    v.target = v.target.next();
                    self.env_save();
                }
            }
            Hit::Secret(s, i) => {
                if let Some(v) = list_mut(env, s).and_then(|l| l.get_mut(i)) {
                    v.secret = !v.secret;
                    if !v.secret {
                        v.sealed = None;
                        v.broken = false;
                    }
                    self.env_save();
                }
            }
            Hit::Enabled(s, i) => {
                if let Some(v) = list_mut(env, s).and_then(|l| l.get_mut(i)).filter(|v| !v.broken) {
                    v.enabled = !v.enabled;
                    self.env_save();
                }
            }
            Hit::Remove(s, i) => {
                if let Some(l) = list_mut(env, s).filter(|l| i < l.len()) {
                    l.remove(i);
                    self.env.focus = Focus::None;
                    self.env.reveal.clear();
                    self.env_save();
                }
            }
            Hit::Apply => self.env_apply_line(),
            Hit::CopyLine => self.env_copy_line(),
            Hit::Import => self.env_import(),
            Hit::Example => {
                self.env.line = LineEdit::new(env_popover::EXAMPLE_LINE, false);
                self.env.focus = Focus::Line;
                self.env_keep_caret();
            }
            Hit::RestartAll => self.env_restart_all(),
            Hit::Inside => {}
        }
        self.invalidate();
    }

    /// Pressione nel campo con il fuoco: cursore e inizio della selezione, o parola intera.
    fn env_press_text(&mut self, x: f32, double: bool) {
        self.env_place_caret(x, self.mods.shift);
        if double {
            let e = self.env_focused_edit();
            let p = e.caret;
            e.select_word(p);
            self.env_keep_caret();
        } else {
            self.env.drag = true;
            self.win.capture_mouse();
        }
    }

    pub(super) fn env_mouse_up(&mut self) {
        if std::mem::take(&mut self.env.drag) {
            self.win.release_mouse();
        }
    }

    fn env_focused_edit(&mut self) -> &mut LineEdit {
        if self.env.focus == Focus::Line { &mut self.env.line } else { &mut self.env.edit }
    }

    /// Riquadro del campo con il fuoco e se mostra i `•`.
    fn env_field(&self) -> Option<(crate::entity::layout::Rect, bool)> {
        let l = self.env_layout();
        let (dc, dp) = self.env_dups();
        let v = self.env_view(&dc, &dp, 0);
        Some((self.env.field_rect(&l, &v)?, self.env.masked_focus(&v)))
    }

    /// Porta il cursore sotto l'ascissa `x` (con `extend` estende la selezione).
    fn env_place_caret(&mut self, x: f32, extend: bool) {
        let Some((r, masked)) = self.env_field() else { return };
        let p = self.env.caret_under(r, masked, x, &|s| self.renderer.ui_text_width(s));
        self.env_focused_edit().move_to(p, extend);
        self.env_keep_caret();
    }

    fn env_keep_caret(&mut self) {
        let Some((r, masked)) = self.env_field() else { return };
        let renderer = &self.renderer;
        self.env.keep_caret_visible(r, masked, &|s| renderer.ui_text_width(s));
    }

    // ---------- menu del tasto destro ----------

    /// Tasto destro con il popover aperto: su un campo il menu di taglia/copia/incolla, fuori dal
    /// popover lo chiude.
    pub(super) fn env_right_click(&mut self, x: f32, y: f32) {
        let focus = match self.env_hit(x, y) {
            None => return self.env_close(),
            Some(Hit::Cell(s, i, c)) => Focus::Cell(s, i, c),
            Some(Hit::Line) => Focus::Line,
            Some(_) => return,
        };
        let same = self.env.focus == focus;
        if !same {
            self.env_focus(focus);
        }
        // Un click dentro la selezione la tiene; altrove il cursore va sotto il mouse.
        if let Some((r, masked)) = self.env_field() {
            let p = self.env.caret_under(r, masked, x, &|s| self.renderer.ui_text_width(s));
            let e = self.env_focused_edit();
            let (a, b) = e.sel();
            if !(same && a < b && (a..=b).contains(&p)) {
                e.move_to(p, false);
            }
        }
        let selected = self.env_focused_edit().has_sel();
        let item = |id, label: &str, keys: &str, on: bool| {
            let it = MenuItem::new(id, label).shortcut(keys);
            if on { it } else { it.disabled() }
        };
        let items = vec![
            item(ID_CUT, tr("Taglia"), "Ctrl+X", selected),
            item(ID_COPY, tr("Copia"), "Ctrl+C", selected),
            item(ID_PASTE, tr("Incolla"), "Ctrl+V", clipboard::get_text().is_some()),
            MenuItem::separator(),
            item(ID_ALL, tr("Seleziona tutto"), "Ctrl+A", true),
        ];
        self.open_menu(Menu { items }, MenuCtx::EnvEdit, x, y);
    }

    pub(super) fn env_edit_action(&mut self, id: u32) {
        // Le stesse vie dei tasti: Ctrl+X, Ctrl+C, Ctrl+V, Ctrl+A.
        let vk = match id {
            ID_CUT => 0x58,
            ID_COPY => 0x43,
            ID_PASTE => 0x56,
            ID_ALL => 0x41,
            _ => return,
        };
        if self.env.focus == Focus::None {
            return;
        }
        self.env_focused_edit().key(vk, true, false);
        if matches!(self.env.focus, Focus::Cell(..)) {
            self.env_write_back();
        }
        self.env_keep_caret();
        self.invalidate();
    }

    // ---------- azioni ----------

    /// Campo riga: `A=1;B=2` diventa righe (aggiunte o aggiornate per nome) dell'elenco corrente.
    fn env_apply_line(&mut self) {
        let text = self.env.line.text.clone();
        if text.trim().is_empty() {
            return;
        }
        let (ok, errs) = agent_env::parse_line(&text);
        let scope = self.env_scope();
        let Some(l) = list_mut(&mut self.config.agent_env, scope) else { return };
        let (added, updated) = agent_env::merge_by_name(l, &ok);
        let mut msg = fill("{} aggiunte, {} aggiornate", &[&added.to_string(), &updated.to_string()]);
        if !errs.is_empty() {
            msg = format!("{msg} · {} {}", tr("scartati:"), errors_text(&errs));
        } else {
            self.env.line = LineEdit::default();
        }
        self.env.msg = Some((msg, !errs.is_empty()));
        self.env_save();
        self.invalidate();
    }

    /// «Copia come riga»: le variabili non segrete dell'elenco corrente negli appunti.
    fn env_copy_line(&mut self) {
        let scope = self.env_scope();
        let vars = list(&self.config.agent_env, scope);
        let line = agent_env::to_line(vars);
        let secrets = vars.iter().filter(|v| v.secret).count();
        clipboard::set_text(&line);
        let mut msg = fill("riga copiata ({} caratteri)", &[&line.chars().count().to_string()]);
        if secrets > 0 {
            msg = format!("{msg} · {}", fill("{} segreti esclusi", &[&secrets.to_string()]));
        }
        self.env.msg = Some((msg, false));
    }

    /// «Importa .env…»: file scelto dall'utente, righe aggiunte o aggiornate nell'elenco corrente.
    fn env_import(&mut self) {
        let start = self.focused().map(|p| p.cwd.clone()).unwrap_or_default();
        let Some(path) = self.win.pick_file(tr("Importa variabili da un file .env"), &start) else { return };
        let text = match std::fs::read_to_string(&path) {
            Ok(t) => t,
            Err(e) => {
                self.env.msg = Some((fill("lettura di {}: {}", &[&path, &e.to_string()]), true));
                return;
            }
        };
        let (ok, errs) = agent_env::parse_dotenv(&text);
        let scope = self.env_scope();
        let Some(l) = list_mut(&mut self.config.agent_env, scope) else { return };
        let (added, updated) = agent_env::merge_by_name(l, &ok);
        let mut msg = fill("{}: {} aggiunte, {} aggiornate", &[
            std::path::Path::new(&path).file_name().map_or(path.as_str(), |n| n.to_str().unwrap_or("")),
            &added.to_string(),
            &updated.to_string(),
        ]);
        if !errs.is_empty() {
            msg = format!("{msg} · {} {}", tr("righe scartate:"), errors_text(&errs));
        }
        self.env.msg = Some((msg, !errs.is_empty()));
        self.env_save();
    }

    // ---------- profili ----------

    fn env_profile_menu(&mut self, x: f32, y: f32) {
        let e = &self.config.agent_env;
        let mut items = vec![{
            let it = MenuItem::new(ID_NONE, tr("nessuno (solo comuni)"));
            if e.active.is_none() { it.shortcut(tr("attivo")) } else { it }
        }];
        for (i, p) in e.profiles.iter().enumerate() {
            let it = MenuItem::new(ID_PROFILE + i as u32, &p.name);
            items.push(if e.active.as_deref() == Some(p.name.as_str()) { it.shortcut(tr("attivo")) } else { it });
        }
        items.push(MenuItem::separator());
        items.push(MenuItem::new(ID_NEW, tr("Nuovo profilo…")));
        let active = e.active_profile().is_some();
        let rename = MenuItem::new(ID_RENAME, tr("Rinomina profilo…"));
        let delete = MenuItem::new(ID_DELETE, tr("Elimina profilo"));
        items.push(if active { rename } else { rename.disabled() });
        items.push(if active { delete } else { delete.disabled() });
        self.open_menu(Menu { items }, MenuCtx::EnvProfile, x, y);
    }

    pub(super) fn env_profile_action(&mut self, id: u32) {
        let c = colors(self.theme);
        self.env.focus = Focus::None;
        self.env.reveal.clear();
        self.env.scroll = 0;
        let e = &mut self.config.agent_env;
        match id {
            ID_NONE => e.active = None,
            ID_NEW => {
                let suggested = e.free_profile_name(tr("profilo"));
                let Some(name) = self.win.prompt(tr("Nuovo profilo"), tr("Nome del profilo"), &suggested, c) else { return };
                let name = name.trim().to_string();
                let e = &mut self.config.agent_env;
                if name.is_empty() || e.profile(&name).is_some() {
                    self.env.msg = Some((tr("nome vuoto o già usato").to_string(), true));
                    return;
                }
                e.profiles.push(agent_env::Profile { name: name.clone(), vars: Vec::new() });
                e.active = Some(name);
            }
            ID_RENAME => {
                let Some(old) = e.active.clone() else { return };
                let Some(name) = self.win.prompt(tr("Rinomina profilo"), tr("Nome del profilo"), &old, c) else { return };
                let name = name.trim().to_string();
                let e = &mut self.config.agent_env;
                if name.is_empty() || (name != old && e.profile(&name).is_some()) {
                    self.env.msg = Some((tr("nome vuoto o già usato").to_string(), true));
                    return;
                }
                if let Some(p) = e.active_profile_mut() {
                    p.name = name.clone();
                }
                e.active = Some(name);
            }
            ID_DELETE => {
                let Some(old) = e.active.clone() else { return };
                let text = fill("Eliminare il profilo «{}» e le sue variabili?", &[&old]);
                if !self.win.confirm(tr("Elimina profilo"), &text, tr("Elimina"), c) {
                    return;
                }
                let e = &mut self.config.agent_env;
                e.profiles.retain(|p| p.name != old);
                e.active = None;
            }
            n if n >= ID_PROFILE => {
                if let Some(p) = e.profiles.get((n - ID_PROFILE) as usize) {
                    e.active = Some(p.name.clone());
                }
            }
            _ => return,
        }
        self.env_save();
        self.invalidate();
    }

    // ---------- riavvio con resume ----------

    /// Cerca in un thread la sessione di ognuno dei pane `ids`, poi li riavvia uno per risveglio
    /// ([`Self::env_restart_step`]). `one`: un pane solo, già confermato anche se l'agente lavora;
    /// `skipped`: quelli già saltati.
    fn env_restart(&mut self, ids: Vec<PaneId>, one: bool, skipped: usize) {
        let asked = !ids.is_empty();
        let agent = |id: &PaneId| self.panes.get(id).filter(|p| p.job.is_none()).and_then(|p| p.env_fp).map(|(t, _)| t.agent_key());
        let queries: Vec<(PaneId, SessionQuery)> = ids.into_iter().filter_map(|id| Some((id, self.session_query(id, agent(&id)?)?))).collect();
        // Già tutti in riavvio: l'esito lo dà il lavoro in corso.
        if queries.is_empty() && (one || asked) {
            return;
        }
        let panes: Vec<PaneId> = queries.iter().map(|(id, _)| *id).collect();
        let find = move || Done::Restart(Restart { job: 0, one, left: resume_programs(&queries), done: 0, skipped });
        let job = self.chat_jobs.start(self.win.waker(), Wake::Chat, find);
        for id in panes {
            if let Some(p) = self.panes.get_mut(&id) {
                p.job = Some(PaneJob::new(job, Task::Restart));
            }
        }
        let msg = tr(RESTARTING).to_string();
        if one {
            self.status_msg = msg;
        } else {
            self.env.msg = Some((msg, false));
        }
        self.invalidate();
    }

    /// Trovate le sessioni dei pane da riavviare.
    pub(super) fn env_restart_found(&mut self, job: u64, r: Restart) {
        self.chat_jobs.restarts.push_back(Restart { job, ..r });
    }

    /// Riavvia un pane di quelli in attesa e chiede un altro risveglio se ce ne sono ancora: fra uno
    /// e l'altro la finestra risponde.
    pub(super) fn env_restart_step(&mut self) {
        let Some(mut r) = self.chat_jobs.restarts.pop_front() else { return };
        if let Some((id, program)) = r.left.pop_front() {
            // Un pane chiuso, o tornato conversazione, nel frattempo non si riavvia.
            let busy = match self.panes.get_mut(&id).filter(|p| p.waits(r.job, Task::Restart)) {
                Some(p) => {
                    p.job = None;
                    Some(p.state.as_deref() == Some("working"))
                }
                None => None,
            };
            match busy {
                Some(true) if !r.one => r.skipped += 1,
                Some(_) if self.env_restart_pane(id, program) => {
                    r.done += 1;
                    if r.one {
                        self.status_msg = fill("«{}» riavviato con le nuove variabili", &[&self.pane_name(id)]);
                    }
                }
                _ => {}
            }
        }
        if !r.left.is_empty() {
            self.chat_jobs.restarts.push_front(r);
        } else {
            self.env_restart_end(&r);
        }
        if !self.chat_jobs.restarts.is_empty() {
            self.win.waker().wake(Wake::Chat);
        }
    }

    fn env_restart_end(&mut self, r: &Restart) {
        if !r.one {
            self.env.msg = Some((r.summary(), false));
        } else if self.status_msg == tr(RESTARTING) {
            self.status_msg.clear();
        }
        self.relayout();
        self.save();
        self.invalidate();
    }

    /// Chiude il processo del pane `id` e lo riapre nello stesso pane con `program` (variabili nuove).
    fn env_restart_pane(&mut self, id: PaneId, program: Program) -> bool {
        let cwd = self.panes.get(&id).map(|p| p.cwd.clone()).unwrap_or_default();
        let ws_key = self.tabs.iter().find(|tab| tab.contains(id)).map(|tab| tab.key.clone());
        // Il drop termina il processo; gli eventi già in coda del vecchio processo (uscita
        // compresa) si scartano qui, prima che lo stesso id torni in uso.
        let back = self.panes.remove(&id).and_then(|p| p.back);
        crate::boundary::cli::mcp::terminal_unbind_pane(id.0);
        self.inbox.discard(id.0);
        match self.spawn_pane(id, &cwd, program) {
            Ok(()) => {
                if let Some(p) = self.panes.get_mut(&id) {
                    p.back = back;
                }
                if let Some(key) = ws_key {
                    crate::boundary::cli::mcp::terminal_bind_pane(id.0, &key);
                }
                true
            }
            Err(e) => {
                self.status_msg = fill("riavvio: {}", &[&e]);
                self.remove_pane(id);
                false
            }
        }
    }

    /// «⟳» nell'intestazione: riavvia il pane (con conferma se l'agente sta lavorando).
    pub(super) fn env_restart_one(&mut self, id: PaneId) {
        let ok = self.confirm_busy(&[id], "Riavviare il terminale?", "Riavvia", |what| {
            fill("{}\n\nRiavviarlo comunque con le nuove variabili? Il lavoro in corso si interrompe.", &[what])
        });
        if ok {
            self.env_restart(vec![id], true, 0);
        }
    }

    /// «Riavvia tutti»: i pannelli fermi con variabili vecchie; quelli al lavoro restano segnati.
    fn env_restart_all(&mut self) {
        let working = |id: &PaneId| self.panes.get(id).is_some_and(|p| p.state.as_deref() == Some("working"));
        let (busy, idle): (Vec<PaneId>, Vec<PaneId>) = self.env_outdated_panes().into_iter().partition(working);
        self.env_restart(idle, false, busy.len());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_agents_get_variables() {
        assert_eq!(program_target(&Program::Claude), Some(Target::Claude));
        assert_eq!(program_target(&Program::Antigravity), Some(Target::Antigravity));
        assert_eq!(program_target(&Program::Template { name: "t".into(), command: "agy --mode plan".into() }), Some(Target::Antigravity));
        assert_eq!(program_target(&Program::Resume { agent: "codex".into(), id: "x".into(), fork: false }), Some(Target::Codex));
        assert_eq!(program_target(&Program::Template { name: "t".into(), command: "opencode --x".into() }), Some(Target::OpenCode));
        for p in [Program::Shell, Program::GitBash, Program::Wsl("Ubuntu".into()), Program::Sandbox, Program::Ssh("h".into()), Program::Chat(crate::entity::chat::Engine::Claude)] {
            assert_eq!(program_target(&p), None, "{p:?}");
        }
    }

    #[test]
    fn parse_errors_are_summarised() {
        let (_, errs) = agent_env::parse_line("A;=1;B=2");
        let s = errors_text(&errs);
        assert!(s.contains("1 A") && s.contains("2 =1"), "{s}");
    }

    #[test]
    fn example_line_is_valid() {
        let (ok, errs) = agent_env::parse_line(env_popover::EXAMPLE_LINE);
        assert!(errs.is_empty());
        assert_eq!(ok, vec![("ANTHROPIC_MODEL".to_string(), String::new())]);
    }
}
