//! Workspace (tab legata a una cartella), programmi da avviare nelle nuove shell, voci del menu `▾`
//! della barra delle tab e sidebar (espansa/compressa).

use crate::entity::config::Config;
use crate::entity::layout::{Axis, Layout, PaneId};
use crate::boundary::platform::gfx::{Draw, hex};
use crate::entity::theme::Theme;
use crate::boundary::ui::menu::{Menu, MenuItem};
use crate::entity::geom::Color;

/// Un workspace: una tab con il suo layout di pane e la sua cartella.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct Tab {
    pub name: String,
    pub layout: Layout,
    /// Cartella del workspace: le nuove shell aperte con `+` partono da qui.
    #[serde(default)]
    pub cwd: String,
    /// Workspace aperto in un worktree git (vedi `src/boundary/system/git.rs`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree: Option<crate::boundary::system::git::WorktreeTag>,
    /// Terminali del workspace fuori dalla pagina (oltre il limite `max_panes`): restano come tab
    /// nella barra in alto e un click li porta nella pagina al posto del terminale con il focus.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub parked: Vec<PaneId>,
}

impl Tab {
    pub fn new(name: String, layout: Layout, cwd: String) -> Self {
        Self { name, layout, cwd, worktree: None, parked: Vec::new() }
    }

    /// Tutti i terminali del workspace: quelli nella pagina (ordine di layout), poi quelli in tab.
    pub fn all_panes(&self) -> Vec<PaneId> {
        let mut v = self.layout.panes();
        v.extend(self.parked.iter().copied());
        v
    }

    pub fn contains(&self, id: PaneId) -> bool {
        self.layout.contains(id) || self.parked.contains(&id)
    }

    /// Porta nella pagina il terminale in tab `id`, al posto di quello con il focus (che passa in
    /// tab nella stessa posizione). True se `id` era in tab.
    pub fn bring_in(&mut self, id: PaneId) -> bool {
        let Some(i) = self.parked.iter().position(|p| *p == id) else { return false };
        let out = self.layout.focus;
        if !self.layout.replace_pane(out, id) {
            return false;
        }
        self.parked[i] = out;
        self.layout.focus = id;
        true
    }

    /// Toglie un terminale in tab. True se c'era.
    pub fn unpark(&mut self, id: PaneId) -> bool {
        let n = self.parked.len();
        self.parked.retain(|p| *p != id);
        self.parked.len() != n
    }
}

/// Programma da avviare in una nuova shell (salvato per pane in `layout.json`).
/// Le varianti senza dati si salvano come stringa (`"claude"`), le altre come oggetto
/// (`{"wsl":"Ubuntu"}`): i layout salvati prima di WSL e template si leggono uguali.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Program {
    #[default]
    Shell,
    Claude,
    Codex,
    /// Shell WSL nella distribuzione indicata.
    Wsl(String),
    /// Template del launcher (src/entity/config.rs): comando eseguito con cmd /c.
    Template { name: String, command: String },
}

impl Program {
    /// Riga di comando da avviare nella ConPTY nella cartella `cwd`. Claude, Codex e i template
    /// passano da `cmd.exe /d /s /c`, così funzionano anche gli shim `.cmd` di npm; con un
    /// comando vuoto si apre la shell.
    pub fn command_line(&self, config: &Config, cwd: &str) -> String {
        let cmd = match self {
            Program::Shell => String::new(),
            Program::Claude => crate::boundary::system::programs::agent_command(config.claude_command.trim(), true),
            Program::Codex => crate::boundary::system::programs::agent_command(config.codex_command.trim(), false),
            Program::Wsl(distro) => return crate::boundary::system::programs::wsl_command(distro, cwd),
            Program::Template { command, .. } => command.trim().to_string(),
        };
        if !cmd.is_empty() {
            return crate::control::pty::cmd_line(&cmd);
        }
        match config.shell_command.trim() {
            "" => crate::control::pty::default_shell(),
            s => s.to_string(),
        }
    }

    /// Nome dell'app per il riconoscimento degli agenti quando il programma non invia OSC 7501.
    pub fn app(&self) -> Option<&'static str> {
        match self {
            Program::Shell | Program::Wsl(_) => None,
            Program::Claude => Some("claude-code"),
            Program::Codex => Some("codex"),
            Program::Template { command, .. } => crate::boundary::system::programs::app_from_command(command),
        }
    }
}

/// Nome di default di un workspace: il nome della cartella, altrimenti il primo numero libero.
pub fn default_name(cwd: &str, existing: &[&str]) -> String {
    let base = basename(cwd);
    if !base.is_empty() {
        return base.to_string();
    }
    (1..).map(|n: u32| n.to_string()).find(|n| !existing.contains(&n.as_str())).unwrap_or_default()
}

/// Asse dello split per una nuova shell: pane più largo che alto → affiancati (verticale).
pub fn split_axis(w: f32, h: f32) -> Axis {
    if w > h { Axis::Vertical } else { Axis::Horizontal }
}

/// Migrazione: cartella mancante = cartella del primo pane, altrimenti la home.
pub fn fill_cwd(tab: &mut Tab, first_pane_cwd: Option<&str>, home: &str) {
    if tab.cwd.is_empty() {
        tab.cwd = first_pane_cwd.filter(|c| !c.is_empty()).unwrap_or(home).to_string();
    }
}

pub fn home() -> String {
    std::env::var("USERPROFILE").unwrap_or_else(|_| "C:\\".into())
}

pub fn basename(path: &str) -> &str {
    let p = path.trim_end_matches(['\\', '/']);
    p.rsplit(['\\', '/']).next().unwrap_or(p)
}

/// Cartella abbreviata per la sidebar: home → `~`, percorsi lunghi → `…\penultima\ultima`.
pub fn short_path(path: &str, home: &str) -> String {
    let path = path.trim_end_matches(['\\', '/']);
    let mut s = path.to_string();
    if !home.is_empty() && path.len() >= home.len() && path[..home.len()].eq_ignore_ascii_case(home) {
        let rest = &path[home.len()..];
        if rest.is_empty() || rest.starts_with(['\\', '/']) {
            s = format!("~{rest}");
        }
    }
    let parts: Vec<&str> = s.split(['\\', '/']).collect();
    if parts.len() > 3 {
        s = format!("…\\{}\\{}", parts[parts.len() - 2], parts[parts.len() - 1]);
    }
    s
}

/// Stato più urgente tra quelli dei pane (blocked > working > done > altri).
pub fn urgent<'a>(states: impl Iterator<Item = &'a str>) -> Option<&'a str> {
    states.max_by_key(|s| match *s {
        "blocked" => 3,
        "working" => 2,
        "done" => 1,
        _ => 0,
    })
}

/// Tab della barra superiore che stanno in `avail` DIP (larghezze `widths`, `gap` fra una e
/// l'altra): restituisce gli indici da mostrare, in ordine, e se qualcuna resta fuori. In quel
/// caso si riserva `more_w` per il pulsante del menu con tutti i terminali, e la tab `active`
/// resta sempre visibile (al posto delle ultime, se serve).
pub fn fit_tabs(widths: &[f32], active: usize, avail: f32, gap: f32, more_w: f32) -> (Vec<usize>, bool) {
    let total: f32 = widths.iter().map(|w| w + gap).sum();
    if total <= avail {
        return ((0..widths.len()).collect(), false);
    }
    let room = avail - more_w;
    let mut shown = Vec::new();
    let mut used = 0.0;
    for (i, w) in widths.iter().enumerate() {
        if used + w + gap > room {
            break;
        }
        used += w + gap;
        shown.push(i);
    }
    if active < widths.len() && !shown.contains(&active) {
        while let Some(&last) = shown.last() {
            if used + widths[active] + gap <= room {
                break;
            }
            used -= widths[last] + gap;
            shown.pop();
        }
        shown.push(active);
    }
    (shown, true)
}

// ---------- menu `▾` ----------

/// Scelta fatta nel menu `▾`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MenuChoice {
    /// Nuova shell nel workspace attivo.
    Shell(Program),
    /// Nuovo workspace: si sceglie prima la cartella, poi il programma.
    Workspace,
    /// Nuovo workspace in un worktree git nuovo (si chiede il nome del branch).
    NewWorktree,
    /// Nuovo workspace in un worktree esistente: indice nella lista passata a [`worktree_items`].
    OpenWorktree(usize),
}

const ID_WORKSPACE: u32 = 1;
const ID_PROGRAM: u32 = 10;
const ID_NEW_WORKTREE: u32 = 2;
const ID_WORKTREE: u32 = 100;
/// Voci di programma al massimo (gli id da `ID_PROGRAM` non devono arrivare a `ID_WORKTREE`).
const MAX_PROGRAMS: usize = (ID_WORKTREE - ID_PROGRAM) as usize;

/// Voci dei programmi avviabili (src/boundary/system/programs.rs) con icona; quelle non installate sono
/// disattivate con la nota «non installato». Più distribuzioni WSL vanno in un sottomenu.
/// L'id è `ID_PROGRAM` + indice nell'elenco di `programs::programs()`.
fn program_items() -> Vec<MenuItem> {
    items_for(&crate::boundary::system::programs::programs())
}

fn items_for(list: &[crate::boundary::system::programs::Launchable]) -> Vec<MenuItem> {
    use crate::boundary::system::programs::Group;
    let item = |i: usize, l: &crate::boundary::system::programs::Launchable, label: &str| {
        let it = MenuItem::new(ID_PROGRAM + i as u32, label).shortcut(&l.note).icon(l.icon.clone());
        if l.enabled { it } else { it.disabled() }
    };
    let list = &list[..list.len().min(MAX_PROGRAMS)];
    let wsl: Vec<usize> = (0..list.len()).filter(|&i| list[i].group == Group::Wsl).collect();
    let mut items: Vec<MenuItem> =
        list.iter().enumerate().filter(|(_, l)| l.group != Group::Wsl).map(|(i, l)| item(i, l, &l.label)).collect();
    match wsl.as_slice() {
        [] => {}
        [i] => items.push(item(*i, &list[*i], &crate::boundary::system::programs::full_label(&list[*i]))),
        many => {
            let sub = many.iter().map(|&i| item(i, &list[i], &list[i].label)).collect();
            items.push(MenuItem::sub("WSL", sub).icon(crate::boundary::ui::icons::Icon::Distro(String::new())));
        }
    }
    items
}

fn program_from_id(id: u32) -> Option<Program> {
    let i = id.checked_sub(ID_PROGRAM)? as usize;
    if i >= MAX_PROGRAMS {
        return None;
    }
    crate::boundary::system::programs::programs().into_iter().nth(i).filter(|l| l.enabled).map(|l| l.program)
}

/// Menu `▾`: nuova shell (sottomenu con il programma) e nuovo workspace da cartella.
pub fn plus_menu() -> Menu {
    Menu {
        items: vec![MenuItem::sub("Nuova shell qui", program_items()), MenuItem::new(ID_WORKSPACE, "Nuovo workspace da cartella…")],
    }
}

/// Voci worktree da aggiungere in fondo a `plus_menu` quando la cartella del workspace attivo
/// è in un repository git (`worktrees` = `git worktree list`, vuota se non è un repository).
pub fn worktree_items(worktrees: &[crate::boundary::system::git::Worktree]) -> Vec<MenuItem> {
    if worktrees.is_empty() {
        return Vec::new();
    }
    let list: Vec<MenuItem> = worktrees
        .iter()
        .enumerate()
        .map(|(i, w)| {
            let item = MenuItem::new(ID_WORKTREE + i as u32, &w.label());
            if w.bare || w.prunable || !w.path.is_dir() { item.disabled() } else { item }
        })
        .collect();
    vec![
        MenuItem::separator(),
        MenuItem::new(ID_NEW_WORKTREE, "Nuovo workspace in un worktree…"),
        MenuItem::sub("Apri worktree esistente", list),
    ]
}

/// Traduce l'id scelto in `plus_menu` (con le eventuali `worktree_items`).
pub fn plus_choice(id: u32) -> Option<MenuChoice> {
    if id == ID_WORKSPACE {
        return Some(MenuChoice::Workspace);
    }
    if id == ID_NEW_WORKTREE {
        return Some(MenuChoice::NewWorktree);
    }
    if id >= ID_WORKTREE {
        return Some(MenuChoice::OpenWorktree((id - ID_WORKTREE) as usize));
    }
    program_from_id(id).map(MenuChoice::Shell)
}

/// Seconda scelta dopo la cartella: quale programma avviare nel nuovo workspace.
pub fn program_menu(folder: &str) -> Menu {
    let mut items = vec![MenuItem::new(0, &format!("Avvia in {}", basename(folder))).disabled(), MenuItem::separator()];
    items.extend(program_items());
    Menu { items }
}

/// Traduce l'id scelto in `program_menu`.
pub fn program_choice(id: u32) -> Option<Program> {
    program_from_id(id)
}

// ---------- sidebar ----------

pub const SIDEBAR_W: f32 = 230.0;
pub const SIDEBAR_COLLAPSED_W: f32 = 44.0;
const HEADER_H: f32 = 30.0;
/// Riga workspace espansa: nome, cartella, shell (la terza riga ospita anche il branch git).
pub const WS_ROW_H: f32 = 54.0;
pub const AGENT_ROW_H: f32 = 40.0;
const COL_WS_H: f32 = 36.0;
const COL_AGENT_H: f32 = 28.0;
const SECTION_GAP: f32 = 14.0;
/// Larghezza della zona del pulsante «/» a destra dell'intestazione WORKSPACE.
const TOGGLE_W: f32 = 30.0;

/// Stato della colonna workspace. `collapsed` e le sezioni ripiegate sono salvati nel layout
/// (`persist::Saved::sidebar_ui`); `hidden` resta in `Saved::sidebar` per compatibilità.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct SidebarState {
    /// Compressa: solo iniziali, pallino di stato e numero di shell.
    pub collapsed: bool,
    pub ws_folded: bool,
    pub agents_folded: bool,
    #[serde(skip)]
    pub hidden: bool,
}

impl SidebarState {
    pub fn width(self) -> f32 {
        if self.hidden {
            0.0
        } else if self.collapsed {
            SIDEBAR_COLLAPSED_W
        } else {
            SIDEBAR_W
        }
    }

    /// `Ctrl+B s` e pulsante «/»: espansa <-> compressa; se era nascosta la mostra.
    pub fn toggle_collapse(&mut self) {
        if self.hidden {
            self.hidden = false;
        } else {
            self.collapsed = !self.collapsed;
        }
    }

    /// `Ctrl+B S`: nasconde/mostra del tutto (ricorda se era espansa o compressa).
    pub fn toggle_hidden(&mut self) {
        self.hidden = !self.hidden;
    }

    pub fn label(self) -> &'static str {
        if self.hidden {
            "nascosta"
        } else if self.collapsed {
            "compressa"
        } else {
            "espansa"
        }
    }
}

/// Riga di un workspace nella sidebar.
pub struct WsRow {
    pub name: String,
    pub folder: String,
    pub shells: usize,
    pub dot: Option<Color>,
    pub active: bool,
    /// Branch git della cartella (`main`, `feat/x · worktree`); vuoto se non è un repository.
    pub branch: String,
}

/// Riga di un agente nella sidebar.
pub struct AgentRow {
    pub title: String,
    pub sub: String,
    pub dot: Option<Color>,
    pub selected: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SidebarHit {
    /// Pulsante «/» che comprime/espande.
    Toggle,
    /// Titolo della sezione WORKSPACE (ripiega/apre).
    SectionWs,
    /// Titolo della sezione AGENTI.
    SectionAgents,
    Workspace(usize),
    Agent(usize),
}

/// Zona cliccabile della sidebar: ordinata `y` relativa alla cima e altezza.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SidebarItem {
    pub hit: SidebarHit,
    pub y: f32,
    pub h: f32,
}

/// Geometria unica per disegno e hit-test.
pub fn sidebar_items(st: SidebarState, n_ws: usize, n_agents: usize) -> Vec<SidebarItem> {
    let mut v = Vec::new();
    let mut y = 0.0;
    let mut push = |hit, y: &mut f32, h: f32| {
        v.push(SidebarItem { hit, y: *y, h });
        *y += h;
    };
    if st.collapsed {
        push(SidebarHit::Toggle, &mut y, HEADER_H);
        for i in 0..n_ws {
            push(SidebarHit::Workspace(i), &mut y, COL_WS_H);
        }
        y += SECTION_GAP;
        for i in 0..n_agents {
            push(SidebarHit::Agent(i), &mut y, COL_AGENT_H);
        }
        return v;
    }
    push(SidebarHit::SectionWs, &mut y, HEADER_H);
    if !st.ws_folded {
        for i in 0..n_ws {
            push(SidebarHit::Workspace(i), &mut y, WS_ROW_H);
        }
    }
    y += SECTION_GAP;
    push(SidebarHit::SectionAgents, &mut y, HEADER_H);
    if !st.agents_folded {
        for i in 0..n_agents {
            push(SidebarHit::Agent(i), &mut y, AGENT_ROW_H);
        }
    }
    v
}

/// Cosa c'è in (x, y); `y` è relativa alla cima della sidebar.
pub fn sidebar_hit(st: SidebarState, x: f32, y: f32, n_ws: usize, n_agents: usize) -> Option<SidebarHit> {
    if st.hidden || x < 0.0 || x >= st.width() {
        return None;
    }
    let it = sidebar_items(st, n_ws, n_agents).into_iter().find(|i| y >= i.y && y < i.y + i.h)?;
    if it.hit == SidebarHit::SectionWs && x >= st.width() - TOGGLE_W {
        return Some(SidebarHit::Toggle);
    }
    Some(it.hit)
}

fn initial(name: &str) -> String {
    name.chars().find(|c| !c.is_whitespace()).map(|c| c.to_uppercase().collect()).unwrap_or_else(|| "?".into())
}

/// Disegna la sidebar (espansa o compressa): workspace in alto, agenti in basso.
pub fn draw_sidebar(d: &mut Draw, t: &Theme, st: SidebarState, top: f32, bottom: f32, ws: &[WsRow], agents: &[AgentRow]) {
    let w = st.width();
    d.fill(0.0, top, w, bottom - top, hex(t.mantle));
    d.fill(w - 1.0, top, 1.0, bottom - top, hex(t.surface));
    d.push_clip(0.0, top, w - 1.0, bottom - top);
    let items = sidebar_items(st, ws.len(), agents.len());
    let text_w = w - 34.0;
    for it in &items {
        let y = top + it.y;
        match it.hit {
            SidebarHit::Toggle => {
                let g = if st.collapsed { "»" } else { "«" };
                let tw = d.r.ui_text_width(g);
                d.ui_text(g, (w - tw) / 2.0, y + 6.0, 24.0, 20.0, hex(t.muted));
            }
            SidebarHit::SectionWs => {
                let arrow = if st.ws_folded { "▸" } else { "▾" };
                d.ui_text(&format!("{arrow} WORKSPACE"), 12.0, y + 8.0, w, 20.0, hex(t.muted));
                d.ui_text("«", w - 24.0, y + 6.0, 20.0, 20.0, hex(t.muted));
            }
            SidebarHit::SectionAgents => {
                d.fill(12.0, y - SECTION_GAP / 2.0, w - 24.0, 1.0, hex(t.surface));
                let arrow = if st.agents_folded { "▸" } else { "▾" };
                d.ui_text(&format!("{arrow} AGENTI"), 12.0, y + 8.0, w, 20.0, hex(t.muted));
                if agents.is_empty() && !st.agents_folded {
                    d.ui_text("Nessun agente attivo", 28.0, y + HEADER_H + 4.0, text_w, 18.0, hex(t.muted));
                }
            }
            SidebarHit::Workspace(i) => {
                let Some(r) = ws.get(i) else { continue };
                if r.active {
                    d.fill(0.0, y, w - 1.0, it.h, hex(t.surface));
                    d.fill(0.0, y, 3.0, it.h, hex(t.accent));
                }
                if st.collapsed {
                    let letter = initial(&r.name);
                    let lw = d.r.ui_text_width(&letter);
                    d.fill(5.0, y + 7.0, 22.0, 22.0, hex(if r.active { t.bg } else { t.surface }));
                    d.ui_text(&letter, 5.0 + (22.0 - lw) / 2.0, y + 9.0, 22.0, 18.0, hex(t.fg));
                    if let Some(c) = r.dot {
                        d.fill(22.0, y + 3.0, 8.0, 8.0, c);
                    }
                    d.ui_text(&r.shells.to_string(), 31.0, y + 10.0, 12.0, 16.0, hex(t.muted));
                } else {
                    d.fill(12.0, y + 10.0, 8.0, 8.0, r.dot.unwrap_or(hex(t.muted)));
                    let mut shells = if r.shells == 1 { "1 shell".to_string() } else { format!("{} shell", r.shells) };
                    if !r.branch.is_empty() {
                        shells = format!("{shells} · ⎇ {}", r.branch);
                    }
                    d.ui_text(&r.name, 28.0, y + 4.0, text_w, 18.0, hex(t.fg));
                    d.ui_text(&r.folder, 28.0, y + 21.0, text_w, 16.0, hex(t.muted));
                    d.ui_text(&shells, 28.0, y + 37.0, text_w, 16.0, hex(t.muted));
                }
            }
            SidebarHit::Agent(i) => {
                let Some(r) = agents.get(i) else { continue };
                if st.collapsed {
                    if i == 0 {
                        d.fill(8.0, y - SECTION_GAP / 2.0, w - 16.0, 1.0, hex(t.surface));
                    }
                    if r.selected {
                        d.fill(0.0, y, w - 1.0, it.h, hex(t.surface));
                    }
                    d.fill(8.0, y + 10.0, 8.0, 8.0, r.dot.unwrap_or(hex(t.muted)));
                    d.ui_text(&initial(&r.title), 22.0, y + 5.0, 16.0, 18.0, hex(t.fg));
                } else {
                    if r.selected {
                        d.fill(0.0, y, w - 1.0, it.h, hex(t.surface));
                    }
                    d.fill(12.0, y + 10.0, 8.0, 8.0, r.dot.unwrap_or(hex(t.muted)));
                    d.ui_text(&r.title, 28.0, y + 4.0, text_w, 18.0, hex(t.fg));
                    d.ui_text(&r.sub, 28.0, y + 21.0, text_w, 16.0, hex(t.muted));
                }
            }
        }
    }
    d.pop_clip();
}

/// Etichetta con nome e cartella accanto all'icona sotto il mouse (sidebar compressa).
pub fn draw_sidebar_tip(d: &mut Draw, t: &Theme, st: SidebarState, top: f32, ws: &[WsRow], hover: usize) {
    let (Some(r), true) = (ws.get(hover), st.collapsed && !st.hidden) else { return };
    let Some(it) = sidebar_items(st, ws.len(), 0).into_iter().find(|i| i.hit == SidebarHit::Workspace(hover)) else { return };
    let w = d.r.ui_text_width(&r.name).max(d.r.ui_text_width(&r.folder)) + 20.0;
    let (x, y) = (st.width() + 2.0, top + it.y);
    d.fill(x, y, w, 40.0, hex(t.mantle));
    d.outline(x, y, w, 40.0, hex(t.surface), 1.0);
    d.ui_text(&r.name, x + 10.0, y + 3.0, w - 12.0, 18.0, hex(t.fg));
    d.ui_text(&r.folder, x + 10.0, y + 20.0, w - 12.0, 16.0, hex(t.muted));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::layout::PaneId;

    #[test]
    fn name_is_folder_basename_or_first_free_number() {
        assert_eq!(default_name("C:\\Users\\me\\proj\\", &[]), "proj");
        assert_eq!(default_name("C:/src/spritzer", &[]), "spritzer");
        assert_eq!(default_name("", &["1", "2"]), "3");
    }

    #[test]
    fn axis_follows_pane_shape() {
        assert_eq!(split_axis(800.0, 400.0), Axis::Vertical);
        assert_eq!(split_axis(400.0, 800.0), Axis::Horizontal);
        assert_eq!(split_axis(500.0, 500.0), Axis::Horizontal);
    }

    #[test]
    fn fill_cwd_prefers_first_pane_then_home() {
        let mut t = Tab::new("1".into(), Layout::new(PaneId(1)), String::new());
        fill_cwd(&mut t, Some("C:\\work"), "C:\\Users\\me");
        assert_eq!(t.cwd, "C:\\work");
        let mut t = Tab::new("1".into(), Layout::new(PaneId(1)), String::new());
        fill_cwd(&mut t, Some(""), "C:\\Users\\me");
        assert_eq!(t.cwd, "C:\\Users\\me");
        let mut t = Tab::new("1".into(), Layout::new(PaneId(1)), "E:\\keep".into());
        fill_cwd(&mut t, Some("C:\\work"), "C:\\Users\\me");
        assert_eq!(t.cwd, "E:\\keep");
    }

    #[test]
    fn program_lines_come_from_config() {
        let mut c = Config::default();
        let shell = Program::Shell.command_line(&c, "");
        assert!(shell.contains("powershell.exe") || shell.contains("pwsh.exe"));
        assert!(Program::Claude.command_line(&c, "").ends_with("/d /s /c \"claude\""));
        assert!(Program::Codex.command_line(&c, "").ends_with("/c \"codex\""));
        c.claude_command = "claude --continue".into();
        assert!(Program::Claude.command_line(&c, "").ends_with("/c \"claude --continue\""));
        c.shell_command = "cmd.exe /k".into();
        assert_eq!(Program::Shell.command_line(&c, ""), "cmd.exe /k");
        c.codex_command = " ".into();
        assert_eq!(Program::Codex.command_line(&c, ""), "cmd.exe /k");
        assert_eq!(Program::Wsl("Ubuntu".into()).command_line(&c, "C:\\src"), "wsl.exe -d Ubuntu --cd C:\\src");
        let tpl = Program::Template { name: "Dev".into(), command: "npm run dev".into() };
        assert!(tpl.command_line(&c, "").ends_with("/c \"npm run dev\""));
        assert_eq!(tpl.app(), None);
        assert_eq!(Program::Template { name: "R".into(), command: "claude /review".into() }.app(), Some("claude-code"));
        assert_eq!(serde_json::to_value(Program::Claude).unwrap(), "claude");
    }

    #[test]
    fn program_serde_is_compatible() {
        // Formato dei layout salvati prima di WSL e template.
        for (json, p) in [("\"shell\"", Program::Shell), ("\"claude\"", Program::Claude), ("\"codex\"", Program::Codex)] {
            assert_eq!(serde_json::from_str::<Program>(json).unwrap(), p);
            assert_eq!(serde_json::to_string(&p).unwrap(), json);
        }
        let wsl = Program::Wsl("Ubuntu-22.04".into());
        let s = serde_json::to_string(&wsl).unwrap();
        assert_eq!(s, r#"{"wsl":"Ubuntu-22.04"}"#);
        assert_eq!(serde_json::from_str::<Program>(&s).unwrap(), wsl);
        let tpl = Program::Template { name: "Dev".into(), command: "npm run dev".into() };
        let s = serde_json::to_string(&tpl).unwrap();
        assert_eq!(serde_json::from_str::<Program>(&s).unwrap(), tpl);
    }

    #[test]
    fn wsl_entries_grouped_in_menu() {
        use crate::boundary::system::programs::{Detected, Distro, Found, programs_from};
        let d = |n: &str| Distro { name: n.into(), default: false };
        let one = Detected { claude: Found::Missing, codex: Found::InPath, wsl: vec![d("Ubuntu")] };
        let items = items_for(&programs_from(Some(&one)));
        assert_eq!(items.len(), 4);
        assert!(!items[1].enabled);
        assert_eq!(items[1].shortcut, crate::boundary::system::programs::NOT_INSTALLED);
        assert_eq!((items[3].label.as_str(), items[3].id), ("WSL · Ubuntu", ID_PROGRAM + 3));
        let two = Detected { wsl: vec![d("Debian"), d("Ubuntu")], ..one };
        let items = items_for(&programs_from(Some(&two)));
        assert_eq!(items.len(), 4);
        assert_eq!(items[3].label, "WSL");
        assert_eq!(items[3].submenu.iter().map(|i| i.id).collect::<Vec<_>>(), [ID_PROGRAM + 3, ID_PROGRAM + 4]);
    }

    #[test]
    fn short_path_abbreviates() {
        assert_eq!(short_path("C:\\Users\\me", "C:\\Users\\me"), "~");
        assert_eq!(short_path("c:\\users\\me\\src", "C:\\Users\\me"), "~\\src");
        assert_eq!(short_path("C:\\Users\\meX", "C:\\Users\\me"), "C:\\Users\\meX");
        assert_eq!(short_path("D:\\a\\b\\c\\d", ""), "…\\c\\d");
    }

    #[test]
    fn urgent_state() {
        assert_eq!(urgent(["done", "blocked", "working"].into_iter()), Some("blocked"));
        assert_eq!(urgent(std::iter::empty()), None);
    }

    #[test]
    fn sidebar_state_cycle() {
        let mut s = SidebarState::default();
        assert_eq!((s.width(), s.label()), (SIDEBAR_W, "espansa"));
        s.toggle_collapse();
        assert_eq!((s.width(), s.label()), (SIDEBAR_COLLAPSED_W, "compressa"));
        s.toggle_hidden();
        assert_eq!((s.width(), s.label()), (0.0, "nascosta"));
        // `s` da nascosta la mostra com'era (compressa); `S` di nuovo la nasconde.
        s.toggle_collapse();
        assert_eq!(s.label(), "compressa");
        s.toggle_collapse();
        assert_eq!(s.label(), "espansa");
        s.toggle_hidden();
        s.toggle_hidden();
        assert_eq!(s.label(), "espansa");
    }

    #[test]
    fn sidebar_state_serde_is_compatible() {
        let s: SidebarState = serde_json::from_str("{}").unwrap();
        assert_eq!(s, SidebarState::default());
        let s: SidebarState = serde_json::from_str(r#"{"collapsed":true,"agents_folded":true}"#).unwrap();
        assert!(s.collapsed && s.agents_folded && !s.ws_folded && !s.hidden);
    }

    #[test]
    fn parked_pane_swaps_with_focus() {
        use crate::entity::layout::PaneId as P;
        let mut layout = Layout::new(P(1));
        layout.split(P(1), Axis::Vertical, P(2));
        let mut t = Tab::new("w".into(), layout, String::new());
        t.parked = vec![P(3), P(4)];
        assert_eq!(t.all_panes(), vec![P(1), P(2), P(3), P(4)]);
        // Focus su 2: 4 entra nella pagina al suo posto, 2 va in tab dove stava 4.
        assert!(t.bring_in(P(4)));
        assert_eq!(t.layout.panes(), vec![P(1), P(4)]);
        assert_eq!(t.layout.focus, P(4));
        assert_eq!(t.parked, vec![P(3), P(2)]);
        assert!(!t.bring_in(P(1)), "già nella pagina");
        assert!(t.unpark(P(3)) && !t.unpark(P(3)));
    }

    #[test]
    fn tabs_fit_or_overflow_keeping_active() {
        // Ci stanno tutte: nessun menu.
        assert_eq!(fit_tabs(&[50.0, 50.0], 1, 200.0, 4.0, 30.0), (vec![0, 1], false));
        // Troppe: le prime che stanno, più il pulsante del menu.
        assert_eq!(fit_tabs(&[50.0; 5], 0, 200.0, 4.0, 30.0), (vec![0, 1, 2], true));
        // L'attiva oltre il bordo prende il posto dell'ultima visibile.
        assert_eq!(fit_tabs(&[50.0; 5], 4, 200.0, 4.0, 30.0), (vec![0, 1, 4], true));
        // Anche se da sola non ci sta, l'attiva resta visibile.
        assert_eq!(fit_tabs(&[50.0, 300.0], 1, 100.0, 4.0, 30.0), (vec![1], true));
    }

    #[test]
    fn sidebar_hits_expanded() {
        let st = SidebarState::default();
        // 2 workspace, 1 agente.
        assert_eq!(sidebar_hit(st, 10.0, 5.0, 2, 1), Some(SidebarHit::SectionWs));
        assert_eq!(sidebar_hit(st, SIDEBAR_W - 10.0, 5.0, 2, 1), Some(SidebarHit::Toggle));
        assert_eq!(sidebar_hit(st, 10.0, HEADER_H + 1.0, 2, 1), Some(SidebarHit::Workspace(0)));
        assert_eq!(sidebar_hit(st, 10.0, HEADER_H + WS_ROW_H + 1.0, 2, 1), Some(SidebarHit::Workspace(1)));
        let ag = HEADER_H + 2.0 * WS_ROW_H + SECTION_GAP;
        assert_eq!(sidebar_hit(st, 10.0, ag + 1.0, 2, 1), Some(SidebarHit::SectionAgents));
        assert_eq!(sidebar_hit(st, 10.0, ag + HEADER_H + 1.0, 2, 1), Some(SidebarHit::Agent(0)));
        assert_eq!(sidebar_hit(st, 10.0, ag + HEADER_H + AGENT_ROW_H + 1.0, 2, 1), None);
        assert_eq!(sidebar_hit(st, 10.0, HEADER_H + 2.0 * WS_ROW_H + 1.0, 2, 1), None); // spazio fra le sezioni
        assert_eq!(sidebar_hit(st, SIDEBAR_W + 1.0, 5.0, 2, 1), None);
    }

    #[test]
    fn sidebar_hits_folded_collapsed_hidden() {
        // Sezione WORKSPACE ripiegata: gli agenti salgono.
        let st = SidebarState { ws_folded: true, ..Default::default() };
        assert_eq!(sidebar_hit(st, 10.0, HEADER_H + 1.0, 2, 1), None);
        assert_eq!(sidebar_hit(st, 10.0, HEADER_H + SECTION_GAP + 1.0, 2, 1), Some(SidebarHit::SectionAgents));
        // AGENTI ripiegata: nessuna riga agente.
        let st = SidebarState { agents_folded: true, ..Default::default() };
        let ag = HEADER_H + 2.0 * WS_ROW_H + SECTION_GAP;
        assert_eq!(sidebar_hit(st, 10.0, ag + HEADER_H + 1.0, 2, 1), None);
        // Compressa: pulsante in cima, righe da 36, agenti dopo il gap.
        let st = SidebarState { collapsed: true, ..Default::default() };
        assert_eq!(sidebar_hit(st, 10.0, 5.0, 2, 1), Some(SidebarHit::Toggle));
        assert_eq!(sidebar_hit(st, 10.0, HEADER_H + COL_WS_H + 1.0, 2, 1), Some(SidebarHit::Workspace(1)));
        assert_eq!(sidebar_hit(st, 10.0, HEADER_H + 2.0 * COL_WS_H + SECTION_GAP + 1.0, 2, 1), Some(SidebarHit::Agent(0)));
        assert_eq!(sidebar_hit(st, 60.0, 5.0, 2, 1), None);
        // Nascosta: niente.
        let st = SidebarState { hidden: true, ..Default::default() };
        assert_eq!(sidebar_hit(st, 10.0, 5.0, 2, 1), None);
    }

    #[test]
    fn menu_ids_map_to_choices() {
        assert_eq!(plus_choice(1), Some(MenuChoice::Workspace));
        assert_eq!(plus_choice(11), Some(MenuChoice::Shell(Program::Claude)));
        assert_eq!(plus_choice(13), None);
        assert_eq!(plus_choice(0), None);
        assert_eq!(program_choice(12), Some(Program::Codex));
        assert_eq!(program_choice(0), None); // titolo disabilitato
        assert_eq!(program_menu("C:\\x\\proj").items[0].label, "Avvia in proj");
        assert_eq!(plus_menu().items.len(), 2);
    }

    #[test]
    fn worktree_menu_items_and_ids() {
        use crate::boundary::system::git::Worktree;
        assert!(worktree_items(&[]).is_empty());
        let here = std::env::temp_dir();
        let w = |p: &std::path::Path, b: &str| Worktree { path: p.to_path_buf(), branch: Some(b.into()), head: "abc".into(), ..Default::default() };
        let items = worktree_items(&[w(&here, "main"), w(std::path::Path::new("Z:\\manca"), "feat")]);
        assert_eq!(items.len(), 3);
        assert_eq!(items[1].label, "Nuovo workspace in un worktree…");
        assert_eq!(items[2].submenu.len(), 2);
        assert!(items[2].submenu[0].enabled);
        assert!(!items[2].submenu[1].enabled, "cartella mancante: voce disattivata");
        assert_eq!(plus_choice(items[1].id), Some(MenuChoice::NewWorktree));
        assert_eq!(plus_choice(items[2].submenu[1].id), Some(MenuChoice::OpenWorktree(1)));
    }
}
