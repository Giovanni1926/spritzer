//! Workspace (tab legata a una cartella), programmi da avviare nelle nuove shell, voci del menu `▾`
//! della barra delle tab, selettore di cartelle di Windows e sidebar (espansa/compressa).

use crate::config::Config;
use crate::layout::tree::{Axis, Layout};
use crate::render::text::{Draw, hex};
use crate::theme::Theme;
use crate::ui::menu::{Menu, MenuItem};
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F;
use windows::core::PCWSTR;

/// Un workspace: una tab con il suo layout di pane e la sua cartella.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct Tab {
    pub name: String,
    pub layout: Layout,
    /// Cartella del workspace: le nuove shell aperte con `+` partono da qui.
    #[serde(default)]
    pub cwd: String,
    /// Workspace aperto in un worktree git (vedi `src/git.rs`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree: Option<crate::git::WorktreeTag>,
}

impl Tab {
    pub fn new(name: String, layout: Layout, cwd: String) -> Self {
        Self { name, layout, cwd, worktree: None }
    }
}

/// Programma da avviare in una nuova shell (salvato per pane in `layout.json`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Program {
    #[default]
    Shell,
    Claude,
    Codex,
}

impl Program {
    /// Riga di comando da avviare nella ConPTY. Claude e Codex passano da
    /// `cmd.exe /d /s /c`, così funzionano anche gli shim `.cmd` di npm; con un comando
    /// vuoto in config si apre la shell.
    pub fn command_line(self, config: &Config) -> String {
        let cmd = match self {
            Program::Shell => "",
            Program::Claude => config.claude_command.trim(),
            Program::Codex => config.codex_command.trim(),
        };
        if !cmd.is_empty() {
            return crate::pty::cmd_line(cmd);
        }
        match config.shell_command.trim() {
            "" => crate::pty::default_shell(),
            s => s.to_string(),
        }
    }

    /// Nome dell'app per il riconoscimento degli agenti quando il programma non invia OSC 7501.
    pub fn app(self) -> Option<&'static str> {
        match self {
            Program::Shell => None,
            Program::Claude => Some("claude-code"),
            Program::Codex => Some("codex"),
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

// ---------- menu `▾` ----------

/// Scelta fatta nel menu `▾`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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

const PROGRAMS: [(Program, &str); 3] =
    [(Program::Shell, "PowerShell"), (Program::Claude, "Claude Code"), (Program::Codex, "Codex")];

const ID_WORKSPACE: u32 = 1;
const ID_PROGRAM: u32 = 10;
const ID_NEW_WORKTREE: u32 = 2;
const ID_WORKTREE: u32 = 100;

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

fn program_items() -> Vec<MenuItem> {
    PROGRAMS.iter().enumerate().map(|(i, (_, label))| MenuItem::new(ID_PROGRAM + i as u32, label)).collect()
}

fn program_from_id(id: u32) -> Option<Program> {
    PROGRAMS.get(id.checked_sub(ID_PROGRAM)? as usize).map(|(p, _)| *p)
}

/// Menu `▾`: nuova shell (sottomenu con il programma) e nuovo workspace da cartella.
pub fn plus_menu() -> Menu {
    Menu {
        items: vec![MenuItem::sub("Nuova shell qui", program_items()), MenuItem::new(ID_WORKSPACE, "Nuovo workspace da cartella…")],
    }
}

/// Voci worktree da aggiungere in fondo a `plus_menu` quando la cartella del workspace attivo
/// è in un repository git (`worktrees` = `git worktree list`, vuota se non è un repository).
pub fn worktree_items(worktrees: &[crate::git::Worktree]) -> Vec<MenuItem> {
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

// ---------- selettore di cartelle ----------

thread_local! {
    static COM_READY: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Inizializza COM (STA) sul thread UI, una volta sola e solo quando serve.
fn ensure_com() {
    use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
    COM_READY.with(|ready| {
        if !ready.get() {
            // S_FALSE (già inizializzato) va bene; con RPC_E_CHANGED_MODE l'apartment esiste già.
            let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
            ready.set(true);
        }
    });
}

/// Finestra di selezione cartella di Windows (`IFileOpenDialog` + `FOS_PICKFOLDERS`).
/// `start` è la cartella iniziale. `None` se annullata.
pub fn pick_folder(hwnd: HWND, start: &str) -> Option<String> {
    use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree};
    use windows::Win32::UI::Shell::{
        FOS_FORCEFILESYSTEM, FOS_PICKFOLDERS, FileOpenDialog, IFileOpenDialog, IShellItem, SHCreateItemFromParsingName,
        SIGDN_FILESYSPATH,
    };
    ensure_com();
    unsafe {
        let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let opts = dialog.GetOptions().ok()?;
        dialog.SetOptions(opts | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM).ok()?;
        let title = wide("Nuovo workspace: scegli la cartella");
        let _ = dialog.SetTitle(PCWSTR(title.as_ptr()));
        if !start.is_empty() {
            let s = wide(start);
            if let Ok(item) = SHCreateItemFromParsingName::<_, _, IShellItem>(PCWSTR(s.as_ptr()), None) {
                let _ = dialog.SetFolder(&item);
            }
        }
        dialog.Show(Some(hwnd)).ok()?;
        let item = dialog.GetResult().ok()?;
        let p = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let path = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as _));
        path
    }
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
    pub dot: Option<D2D1_COLOR_F>,
    pub active: bool,
    /// Branch git della cartella (`main`, `feat/x · worktree`); vuoto se non è un repository.
    pub branch: String,
}

/// Riga di un agente nella sidebar.
pub struct AgentRow {
    pub title: String,
    pub sub: String,
    pub dot: Option<D2D1_COLOR_F>,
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
    use crate::layout::tree::PaneId;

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
        assert!(Program::Shell.command_line(&c).contains("powershell.exe") || Program::Shell.command_line(&c).contains("pwsh.exe"));
        assert!(Program::Claude.command_line(&c).ends_with("/d /s /c \"claude\""));
        assert!(Program::Codex.command_line(&c).ends_with("/c \"codex\""));
        c.claude_command = "claude --continue".into();
        assert!(Program::Claude.command_line(&c).ends_with("/c \"claude --continue\""));
        c.shell_command = "cmd.exe /k".into();
        assert_eq!(Program::Shell.command_line(&c), "cmd.exe /k");
        c.codex_command = " ".into();
        assert_eq!(Program::Codex.command_line(&c), "cmd.exe /k");
        assert_eq!(serde_json::to_value(Program::Claude).unwrap(), "claude");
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
        use crate::git::Worktree;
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
