//! Finestra Win32 di spritzer: pane disegnati con Direct2D, terminali in ConPTY locali.
//!
//! Thread: il thread UI possiede finestra, pane (libghostty-vt è `!Send`) e layout. Ogni pane
//! ha un thread lettore (output della ConPTY) e un thread che attende l'uscita del processo:
//! entrambi accodano in `Inbox` e svegliano la UI con `PostMessageW(WM_PTY)`.

use crate::config::Config;
use crate::persist::{self, Saved, SavedPane};
use crate::pty::conpty::{Job, Pty, Spawn};
use crate::pty::{Event, Inbox};
use crate::sound;
use crate::theme::{self, Theme};
use crate::layout::tree::{Axis, Dir, Layout, PaneId, Rect};
use crate::render::text::{Renderer, hex};
use crate::term::osc::Report;
use crate::term::pane::VtPane;
use crate::usage;
use crate::workspace::{self, Program, Tab};
use crate::ui::header::{self, CursorKind, MenuCmd, Rename, RenameKey};
use crate::ui::menu::{Menu, MenuEvent, OpenMenu};
use libghostty_vt::key;
use libghostty_vt::style::RgbColor;
use libghostty_vt::terminal::Mode;
use std::collections::HashMap;
use std::sync::Arc;
use windows::Win32::Foundation::{HANDLE, HGLOBAL, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute};
use windows::Win32::Graphics::Gdi::{BeginPaint, EndPaint, InvalidateRect, PAINTSTRUCT};
use windows::Win32::System::DataExchange::{CloseClipboard, GetClipboardData, OpenClipboard};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Memory::{GlobalLock, GlobalUnlock};
use windows::Win32::System::Ole::CF_UNICODETEXT;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VIRTUAL_KEY, VK_CONTROL, VK_MENU, VK_SHIFT};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, Result, w};

mod git_glue;

/// I thread dei pane svegliano la UI con questo messaggio.
const WM_PTY: u32 = WM_APP + 1;
const STATUS_H: f32 = 22.0;
const TAB_H: f32 = 28.0;
const SIDEBAR_ROW_H: f32 = 40.0;
/// Larghezza dei pulsanti `+` e `▾` dopo l'ultima tab.
const PLUS_W: f32 = 24.0;
const MENU_W: f32 = 20.0;
const GAP: f32 = 1.0;
/// Griglia con cui parte un processo, prima che `relayout` gli dia quella del pane.
const INITIAL_SIZE: (u16, u16) = (80, 24);
const SETTINGS_ROWS: [&str; 10] = [
    "Tema",
    "Font",
    "Dimensione font",
    "Suono: agente ha finito",
    "Suono: agente attende il tuo input",
    "Suona solo se non stai guardando l'agente",
    "Barra consumo agenti",
    // Righe 7-9: barra consumo (src/usage.rs, src/statusline.rs).
    "Piano Claude",
    "Piano Codex",
    "Collega Claude Code (statusLine)",
];

/// Come interpretare l'id scelto nel menu a comparsa aperto.
enum MenuCtx {
    /// Menu dell'intestazione di un pane.
    Header,
    /// Menu `▾` della barra delle tab, aperto in (x, y) DIP.
    Plus((f32, f32)),
    /// Scelta del programma per un nuovo workspace nella cartella indicata.
    Program {
        folder: String,
        /// Punto di apertura (usato da chi riapre il menu, es. worktree).
        #[allow(dead_code)]
        at: (f32, f32),
    },
}

struct PaneState {
    vt: VtPane,
    pty: Pty,
    /// Programma con cui il pane è stato avviato (si riavvia uguale alla riapertura).
    program: Program,
    /// Stato agente: idle/working/done/blocked/error. Da OSC 7501 o, per Claude Code che
    /// non lo invia, dal titolo (vedi [`title_state`]).
    state: Option<String>,
    /// `app` dell'ultimo OSC 7501; `reported` = il programma ha inviato almeno un OSC 7501.
    reported_app: Option<String>,
    reported: bool,
    /// Cartella corrente: quella di avvio, poi aggiornata da OSC 7 / OSC 9;9.
    cwd: String,
}

impl PaneState {
    /// App in esecuzione: dichiarata via OSC 7501, altrimenti dal programma avviato o dal titolo.
    fn app(&self) -> Option<&str> {
        self.reported_app.as_deref().or(self.program.app()).or_else(|| match usage::detect(None, &self.vt.title) {
            Some(usage::Agent::Claude) => Some("claude-code"),
            Some(usage::Agent::Codex) => Some("codex"),
            None => None,
        })
    }

    fn write(&self, bytes: &[u8]) {
        let _ = self.pty.write(bytes);
    }

    /// Focus in/out al programma, solo se ha attivato la modalità 1004.
    fn focus_event(&self, gained: bool) {
        if self.vt.mode(Mode::FOCUS_EVENT) {
            self.write(if gained { b"\x1b[I" } else { b"\x1b[O" });
        }
    }
}

struct App {
    hwnd: HWND,
    renderer: Renderer,
    inbox: Arc<Inbox>,
    /// Job Object dei processi figli: muoiono con spritzer anche in caso di crash.
    job: Option<Job>,
    tabs: Vec<Tab>,
    active: usize,
    sidebar: workspace::SidebarState,
    /// Menu a comparsa aperto (src/ui/menu.rs) e cosa fare con la voce scelta.
    menu: Option<(OpenMenu, MenuCtx)>,
    /// Workspace sotto il mouse nella sidebar compressa (etichetta con il nome).
    sidebar_hover: Option<usize>,
    panes: HashMap<PaneId, PaneState>,
    next_id: u32,
    prefix: bool,
    encoder: key::Encoder<'static>,
    status_msg: String,
    config: Config,
    theme: &'static Theme,
    /// Pannello impostazioni aperto: riga selezionata.
    settings: Option<usize>,
    fonts: Vec<String>,
    /// Explorer a destra, editor di file e anteprima Markdown (src/explorer).
    explorer: crate::explorer::Explorer,
    /// Barra consumo agenti: thread di lettura dei transcript (src/usage.rs).
    usage: usage::Monitor,
    /// Git: branch, file toccati, worktree (src/git.rs, src/app/git_glue.rs).
    git: git_glue::GitState,
    /// Nomi personalizzati dei pane (intestazione).
    names: HashMap<PaneId, String>,
    /// Rinomina in linea in corso.
    rename: Option<Rename>,
}

pub fn run() -> Result<()> {
    unsafe {
        let instance = GetModuleHandleW(None)?;
        let icon = LoadIconW(Some(instance.into()), PCWSTR(1 as _)).unwrap_or_default();
        let wc = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW | CS_DBLCLKS,
            lpfnWndProc: Some(wndproc),
            hInstance: instance.into(),
            hIcon: icon,
            hIconSm: icon,
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            lpszClassName: w!("SpritzerWindow"),
            ..Default::default()
        };
        RegisterClassExW(&wc);
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            w!("SpritzerWindow"),
            w!("spritzer"),
            WS_OVERLAPPEDWINDOW,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            1200,
            760,
            None,
            None,
            Some(instance.into()),
            None,
        )?;

        let inbox = Arc::new(Inbox::new(Some(hwnd), WM_PTY));
        let config = Config::load();
        let theme = theme::by_name(&config.theme);
        let dpi = GetDpiForWindow(hwnd) as f32;
        let renderer = Renderer::new(dpi, &config.font_family, config.font_size)
            .or_else(|_| Renderer::new(dpi, "Consolas", config.font_size))?;
        let app = Box::new(App {
            hwnd,
            renderer,
            inbox,
            job: Job::new().ok(),
            tabs: vec![Tab::new("1".into(), Layout::new(PaneId(0)), String::new())],
            active: 0,
            sidebar: workspace::SidebarState::default(),
            menu: None,
            sidebar_hover: None,
            panes: HashMap::new(),
            next_id: 1,
            prefix: false,
            encoder: key::Encoder::new().map_err(|e| windows::core::Error::new(windows::core::HRESULT(-1), format!("{e:?}")))?,
            status_msg: String::new(),
            explorer: crate::explorer::Explorer::new(config.explorer, config.editor_width),
            config,
            theme,
            settings: None,
            fonts: Vec::new(),
            usage: usage::Monitor::new(hwnd),
            git: git_glue::GitState::new(hwnd),
            names: HashMap::new(),
            rename: None,
        });
        let app_ptr = Box::into_raw(app);
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, app_ptr as isize);
        (*app_ptr).apply_window_theme();
        (*app_ptr).start();
        let _ = ShowWindow(hwnd, SW_SHOW);

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
        let mut app = Box::from_raw(app_ptr);
        // Prima si sbloccano i lettori, poi si chiudono i pane (processi e pseudo console),
        // infine il job: termina anche eventuali processi nipoti rimasti.
        app.inbox.close();
        app.panes.clear();
        drop(app);
    }
    Ok(())
}

extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut App;
    if ptr.is_null() {
        return unsafe { DefWindowProcW(hwnd, msg, wp, lp) };
    }
    let app = unsafe { &mut *ptr };
    match app.handle(msg, wp, lp) {
        Some(r) => r,
        None => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}

fn key_down(vk: VIRTUAL_KEY) -> bool {
    let state = unsafe { GetKeyState(vk.0 as i32) };
    state < 0
}

impl App {
    fn handle(&mut self, msg: u32, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
        match msg {
            WM_PTY => self.drain_inbox(),
            usage::WM_USAGE => self.invalidate(),
            crate::git::WM_GIT => self.on_git(wp),
            WM_PAINT => {
                let mut ps = PAINTSTRUCT::default();
                unsafe { BeginPaint(self.hwnd, &mut ps) };
                self.paint();
                let _ = unsafe { EndPaint(self.hwnd, &ps) };
            }
            WM_ERASEBKGND => return Some(LRESULT(1)),
            WM_SIZE => {
                let w = (lp.0 & 0xffff) as u32;
                let h = ((lp.0 >> 16) & 0xffff) as u32;
                self.renderer.resize(w, h);
                self.relayout();
            }
            WM_DPICHANGED => {
                let dpi = (wp.0 & 0xffff) as f32;
                let _ = self.renderer.set_dpi(dpi);
                let rc = unsafe { &*(lp.0 as *const RECT) };
                let _ = unsafe {
                    SetWindowPos(self.hwnd, None, rc.left, rc.top, rc.right - rc.left, rc.bottom - rc.top, SWP_NOZORDER | SWP_NOACTIVATE)
                };
                self.relayout();
            }
            // Con l'editor attivo la tastiera resta all'editor (es. tornando con Alt+Tab).
            WM_SETFOCUS if !self.prefix && self.explorer.focus_editor() => {}
            WM_SETFOCUS | WM_KILLFOCUS => {
                if msg == WM_KILLFOCUS {
                    self.menu = None;
                }
                if let Some(p) = self.focused() {
                    p.focus_event(msg == WM_SETFOCUS);
                }
                self.invalidate();
            }
            WM_KEYDOWN | WM_SYSKEYDOWN => {
                if self.on_key_down(VIRTUAL_KEY(wp.0 as u16)) {
                    return Some(LRESULT(0));
                }
            }
            WM_CHAR | WM_SYSCHAR => {
                self.on_char(wp.0 as u16, msg == WM_SYSCHAR);
                return Some(LRESULT(0));
            }
            WM_MOUSEWHEEL => {
                let delta = ((wp.0 >> 16) & 0xffff) as i16 as i32;
                self.on_wheel(delta, lp);
            }
            WM_MOUSEMOVE => self.on_mouse_move(lp),
            windows::Win32::UI::Controls::WM_MOUSELEAVE => {
                if self.sidebar_hover.take().is_some() {
                    self.invalidate();
                }
                if self.explorer.mouse_leave() {
                    self.invalidate();
                }
            }
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK if self.menu.is_some() => {
                self.menu_click(lp);
            }
            WM_RBUTTONDOWN if self.menu.is_some() => {
                self.menu = None;
                self.invalidate();
            }
            WM_LBUTTONDOWN => {
                let (x, y) = self.mouse_dip(lp);
                if self.settings.is_some() {
                    self.settings_click(x, y);
                } else {
                    self.on_click(x, y);
                }
            }
            WM_LBUTTONUP => {
                // Fine trascinamento nell'editor/explorer (selezione, scrollbar, bordo del pannello).
                match self.explorer.mouse_up() {
                    Some(true) => {
                        self.config.editor_width = self.explorer.editor_frac;
                        let _ = self.config.save();
                        self.relayout();
                    }
                    Some(false) => self.invalidate(),
                    None => {}
                }
            }
            WM_LBUTTONDBLCLK => {
                let (x, y) = self.mouse_dip(lp);
                if self.settings.is_none() && self.explorer.double_click(x, y) {
                    self.invalidate();
                } else if self.settings.is_none() && self.header_at(x, y).is_some() {
                    self.on_click(x, y);
                    self.begin_rename();
                } else if self.settings.is_some() {
                    self.settings_click(x, y);
                } else {
                    self.on_click(x, y);
                }
            }
            WM_RBUTTONDOWN => {
                let (x, y) = self.mouse_dip(lp);
                if self.settings.is_none() {
                    self.on_right_click(x, y);
                }
            }
            WM_SETCURSOR if (lp.0 & 0xffff) as u32 == HTCLIENT => {
                let mut pt = windows::Win32::Foundation::POINT::default();
                unsafe {
                    let _ = GetCursorPos(&mut pt);
                    let _ = windows::Win32::Graphics::Gdi::ScreenToClient(self.hwnd, &mut pt);
                }
                let s = 96.0 / self.renderer.dpi;
                header::set_cursor(self.cursor_at(pt.x as f32 * s, pt.y as f32 * s));
                return Some(LRESULT(1));
            }
            WM_CLOSE => {
                if !self.explorer.confirm_discard() {
                    return Some(LRESULT(0));
                }
                // Chiudere la finestra termina shell e agenti; il layout resta in layout.json.
                self.save();
                unsafe { PostQuitMessage(0) };
                return Some(LRESULT(0));
            }
            _ => return None,
        }
        Some(LRESULT(0))
    }

    /// Rimuove dalla coda il WM_CHAR/WM_SYSCHAR che TranslateMessage ha generato per il tasto
    /// appena gestito in WM_KEYDOWN (es. 0x02 di Ctrl+B), così non arriva anche alla shell.
    fn eat_char(&self) {
        let mut msg = MSG::default();
        unsafe {
            while PeekMessageW(&mut msg, Some(self.hwnd), WM_CHAR, WM_CHAR, PM_REMOVE).as_bool() {}
            while PeekMessageW(&mut msg, Some(self.hwnd), WM_SYSCHAR, WM_SYSCHAR, PM_REMOVE).as_bool() {}
        }
    }

    fn invalidate(&self) {
        let _ = unsafe { InvalidateRect(Some(self.hwnd), None, false) };
    }

    fn mouse_dip(&self, lp: LPARAM) -> (f32, f32) {
        let x = (lp.0 & 0xffff) as i16 as f32;
        let y = ((lp.0 >> 16) & 0xffff) as i16 as f32;
        let s = 96.0 / self.renderer.dpi;
        (x * s, y * s)
    }

    fn sidebar_w(&self) -> f32 {
        self.sidebar.width()
    }

    fn pane_area(&self) -> Rect {
        let (w, h) = self.renderer.client_dip(self.hwnd);
        let sw = self.sidebar_w();
        let mut r = Rect::new(sw, TAB_H, (w - sw).max(0.0), (h - STATUS_H - TAB_H).max(0.0));
        // Barra consumo agenti (src/usage.rs): striscia sopra la barra di stato.
        if self.usage_target().is_some() {
            r.h = (r.h - usage::BAR_H).max(0.0);
        }
        // Explorer a destra (src/explorer).
        r.w = (r.w - self.explorer.width(r.w)).max(0.0);
        r
    }

    /// Pane con il focus da osservare nella barra consumo: None se la barra è spenta
    /// o se nel pane non gira Claude Code / Codex.
    fn usage_target(&self) -> Option<usage::Target> {
        if !self.config.usage_bar {
            return None;
        }
        let p = self.focused()?;
        let agent = usage::detect(p.app(), &p.vt.title)?;
        Some(usage::Target { agent, cwd: p.cwd.clone() })
    }

    /// Rettangolo della barra consumo (sotto l'area dei pane), se visibile.
    fn usage_strip(&self) -> Option<Rect> {
        self.usage_target()?;
        let a = self.pane_area();
        Some(Rect::new(a.x, a.y + a.h, a.w, usage::BAR_H))
    }

    /// Agenti nella sidebar (pane con `app` o `state`): per tab, in ordine di layout.
    fn sidebar_entries(&self) -> Vec<(usize, PaneId)> {
        let is_agent = |p: &PaneId| self.panes.get(p).is_some_and(|s| s.app().is_some() || s.state.is_some());
        self.tabs
            .iter()
            .enumerate()
            .flat_map(|(t, tab)| tab.layout.panes().into_iter().filter(is_agent).map(move |p| (t, p)))
            .collect()
    }

    /// Rettangoli delle tab nella barra superiore.
    fn tab_rects(&self) -> Vec<Rect> {
        let mut x = self.sidebar_w() + 6.0;
        self.tabs
            .iter()
            .map(|t| {
                let w = 34.0 + t.name.chars().count() as f32 * 7.0;
                let r = Rect::new(x, 4.0, w, TAB_H - 4.0);
                x += w + 4.0;
                r
            })
            .collect()
    }

    fn on_click(&mut self, x: f32, y: f32) {
        if self.rename.is_some() && self.header_at(x, y) != self.rename.as_ref().map(|r| r.id) {
            self.commit_rename();
        }
        // Barra consumo: click sulla barra apre/fissa il riquadro di dettaglio.
        if self.usage.click(self.usage_strip(), x, y) {
            return;
        }
        if y < TAB_H && x > self.renderer.client_dip(self.hwnd).0 - 34.0 {
            self.open_settings();
            return;
        }
        if y < TAB_H && x > self.renderer.client_dip(self.hwnd).0 - 60.0 {
            self.toggle_explorer();
            return;
        }
        if self.explorer.click(x, y) {
            self.relayout();
            return;
        }
        if y < TAB_H {
            if let Some(i) = self.tab_rects().iter().position(|r| r.contains(x, y)) {
                self.switch_tab(i);
                self.save();
            } else if let Some(end) = self.tab_rects().last().map(|r| r.x + r.w) {
                if x > end && x < end + PLUS_W {
                    self.new_shell(Program::Shell);
                } else if x >= end + PLUS_W && x < end + PLUS_W + MENU_W {
                    self.plus_menu(end + PLUS_W, TAB_H);
                }
            }
            return;
        }
        if x < self.sidebar_w() {
            let agents = self.sidebar_entries();
            match workspace::sidebar_hit(self.sidebar, x, y - TAB_H, self.tabs.len(), agents.len()) {
                Some(workspace::SidebarHit::Workspace(i)) => {
                    self.switch_tab(i);
                    self.save();
                }
                Some(workspace::SidebarHit::Agent(i)) => self.reveal(agents[i].1),
                Some(workspace::SidebarHit::Toggle) => {
                    self.sidebar.toggle_collapse();
                    self.sidebar_hover = None;
                    self.relayout();
                    self.save();
                }
                Some(workspace::SidebarHit::SectionWs) => {
                    self.sidebar.ws_folded = !self.sidebar.ws_folded;
                    self.save();
                }
                Some(workspace::SidebarHit::SectionAgents) => {
                    self.sidebar.agents_folded = !self.sidebar.agents_folded;
                    self.save();
                }
                None => {}
            }
            self.invalidate();
            return;
        }
        if let Some(id) = self.tabs[self.active].layout.pane_at(self.pane_area(), GAP, x, y) {
            self.set_focus(id);
        }
    }

    /// Mostra/nasconde l'explorer (Ctrl+B e, pulsante ☰ nella barra delle tab).
    fn toggle_explorer(&mut self) {
        self.explorer.toggle();
        self.config.explorer = self.explorer.visible;
        let _ = self.config.save();
        self.relayout();
    }

    // ---------- intestazione dei pane ----------

    /// Nome mostrato nell'intestazione del pane.
    fn pane_name(&self, id: PaneId) -> String {
        let Some(p) = self.panes.get(&id) else { return "shell".into() };
        header::display_name(self.names.get(&id).map(String::as_str), p.app(), &p.vt.title, &p.cwd)
    }

    /// Pane la cui intestazione contiene il punto (DIP).
    fn header_at(&self, x: f32, y: f32) -> Option<PaneId> {
        let layout = &self.tabs[self.active].layout;
        layout.rects(self.pane_area(), GAP).into_iter().find(|(_, r)| header::header_rect(*r).contains(x, y)).map(|(id, _)| id)
    }

    /// Avvia la rinomina in linea del pane con focus.
    fn begin_rename(&mut self) {
        let id = self.tabs[self.active].layout.focus;
        if self.panes.contains_key(&id) {
            self.rename = Some(Rename::new(id, &self.pane_name(id)));
            self.invalidate();
        }
    }

    fn commit_rename(&mut self) {
        if let Some(r) = self.rename.take() {
            match r.result() {
                Some(n) => self.names.insert(r.id, n),
                None => self.names.remove(&r.id),
            };
            self.save();
            self.invalidate();
        }
    }

    /// Tasto destro: menu contestuale sull'intestazione.
    fn on_right_click(&mut self, x: f32, y: f32) {
        let Some(id) = self.header_at(x, y) else { return };
        if self.rename.is_some() {
            self.commit_rename();
        }
        self.set_focus(id);
        self.open_menu(header::menu(), MenuCtx::Header, x, y);
    }

    // ---------- menu a comparsa ----------

    /// Apre un menu con l'angolo in (x, y) DIP; la scelta arriva da `menu_event`.
    fn open_menu(&mut self, menu: Menu, ctx: MenuCtx, x: f32, y: f32) {
        let r = &self.renderer;
        let open = OpenMenu::open(menu, x, y, r.client_dip(self.hwnd), &|s| r.ui_text_width(s));
        self.menu = Some((open, ctx));
        self.invalidate();
    }

    /// Esito di un evento sul menu aperto.
    fn menu_event(&mut self, ev: MenuEvent) {
        match ev {
            MenuEvent::None => {}
            MenuEvent::Close => self.menu = None,
            MenuEvent::Chosen(id) => {
                if let Some((_, ctx)) = self.menu.take() {
                    self.run_menu(ctx, id);
                }
            }
        }
        self.invalidate();
    }

    fn run_menu(&mut self, ctx: MenuCtx, id: u32) {
        match ctx {
            MenuCtx::Header => match header::cmd_from_id(id) {
                Some(MenuCmd::SplitVertical) => self.split(Axis::Vertical),
                Some(MenuCmd::SplitHorizontal) => self.split(Axis::Horizontal),
                Some(MenuCmd::Zoom) => {
                    self.tabs[self.active].layout.toggle_zoom();
                    self.relayout();
                }
                Some(MenuCmd::Swap) => {
                    self.tabs[self.active].layout.swap_focused(true);
                    self.relayout();
                    self.save();
                }
                Some(MenuCmd::Rename) => self.begin_rename(),
                Some(MenuCmd::Close) => self.close_focused(),
                None => {}
            },
            MenuCtx::Plus(at) => match workspace::plus_choice(id) {
                Some(workspace::MenuChoice::Shell(p)) => self.new_shell(p),
                Some(workspace::MenuChoice::NewWorktree) => self.new_worktree(at),
                Some(workspace::MenuChoice::OpenWorktree(i)) => self.open_worktree(i, at),
                Some(workspace::MenuChoice::Workspace) => {
                    let start = self.tabs[self.active].cwd.clone();
                    if let Some(folder) = workspace::pick_folder(self.hwnd, &start) {
                        self.open_menu(workspace::program_menu(&folder), MenuCtx::Program { folder, at }, at.0, at.1);
                    }
                }
                None => {}
            },
            MenuCtx::Program { folder, .. } => {
                if let Some(p) = workspace::program_choice(id) {
                    self.new_workspace(folder, p);
                    self.tag_new_workspace();
                }
            }
        }
        self.invalidate();
    }

    /// Click sinistro con il menu aperto: lo gestisce il menu (fuori = chiude).
    fn menu_click(&mut self, lp: LPARAM) -> bool {
        let (x, y) = self.mouse_dip(lp);
        let Some((m, _)) = self.menu.as_mut() else { return false };
        let ev = m.click(x, y);
        self.menu_event(ev);
        true
    }

    fn on_mouse_move(&mut self, lp: LPARAM) {
        use windows::Win32::UI::Input::KeyboardAndMouse::{TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent};
        let mut tme = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: self.hwnd, dwHoverTime: 0 };
        let _ = unsafe { TrackMouseEvent(&mut tme) };
        let (x, y) = self.mouse_dip(lp);
        if let Some((m, _)) = self.menu.as_mut() {
            if m.mouse_move(x, y) {
                self.invalidate();
            }
            return;
        }
        // Editor/explorer (src/explorer): selezione e trascinamenti, effetti hover.
        if self.settings.is_none() {
            match self.explorer.mouse_move(x, y) {
                Some(true) => self.relayout(),
                Some(false) => self.invalidate(),
                None => {}
            }
        }
        let hover = if self.sidebar.collapsed && self.settings.is_none() && y >= TAB_H {
            match workspace::sidebar_hit(self.sidebar, x, y - TAB_H, self.tabs.len(), self.sidebar_entries().len()) {
                Some(workspace::SidebarHit::Workspace(i)) => Some(i),
                _ => None,
            }
        } else {
            None
        };
        if hover != self.sidebar_hover {
            self.sidebar_hover = hover;
            self.invalidate();
        }
    }

    /// Aggancio per gli altri moduli (explorer a destra, barra consumo in basso): restituire
    /// `Some(cursore)` per le proprie aree; `None` lascia decidere al hit-test generale.
    fn external_cursor_at(&self, x: f32, y: f32) -> Option<CursorKind> {
        // Menu a comparsa aperto: freccia ovunque.
        if self.menu.is_some() {
            return Some(CursorKind::Arrow);
        }
        if self.settings.is_none() && self.usage.hover(self.usage_strip(), x, y) {
            return Some(CursorKind::Arrow);
        }
        if self.settings.is_none() && x < self.sidebar_w() && y >= TAB_H {
            let hit = workspace::sidebar_hit(self.sidebar, x, y - TAB_H, self.tabs.len(), self.sidebar_entries().len());
            return Some(if hit.is_some() { CursorKind::Hand } else { CursorKind::Arrow });
        }
        if self.settings.is_none() {
            if let Some(c) = self.explorer.cursor_at(x, y) {
                return Some(c);
            }
        }
        None
    }

    fn cursor_at(&self, x: f32, y: f32) -> CursorKind {
        if let Some(k) = self.external_cursor_at(x, y) {
            return k;
        }
        let (w, h) = self.renderer.client_dip(self.hwnd);
        let tab_rects = self.tab_rects();
        let plus = tab_rects.last().map(|r| Rect::new(r.x + r.w, 0.0, PLUS_W + MENU_W, TAB_H));
        let panes = self.tabs[self.active].layout.rects(self.pane_area(), GAP);
        let ctx = header::HitCtx {
            settings_open: self.settings.is_some(),
            tab_h: TAB_H,
            status_top: h - STATUS_H,
            sidebar_w: self.sidebar_w(),
            sidebar_rows: (TAB_H + 30.0, SIDEBAR_ROW_H, self.sidebar_entries().len()),
            tab_rects: &tab_rects,
            plus,
            gear: Rect::new(w - 34.0, 0.0, 34.0, TAB_H),
            panes: &panes,
        };
        header::cursor_kind(&ctx, x, y)
    }

    fn focused(&self) -> Option<&PaneState> {
        self.panes.get(&self.tabs[self.active].layout.focus)
    }

    fn focused_mut(&mut self) -> Option<&mut PaneState> {
        self.panes.get_mut(&self.tabs[self.active].layout.focus)
    }

    // ---------- avvio e persistenza ----------

    fn start(&mut self) {
        if !self.restore() {
            let id = self.alloc_id();
            self.tabs[self.active].layout = Layout::new(id);
            let cwd = workspace::home();
            self.tabs[self.active].name = workspace::default_name(&cwd, &[]);
            self.tabs[self.active].cwd = cwd.clone();
            if let Err(e) = self.spawn_pane(id, &cwd, Program::Shell) {
                self.status_msg = format!("impossibile avviare il terminale: {e}");
            }
            self.save();
        }
        self.relayout();
    }

    fn alloc_id(&mut self) -> PaneId {
        let id = PaneId(self.next_id);
        self.next_id += 1;
        id
    }

    /// Ricrea workspace e layout da `layout.json`, con un processo nuovo in ogni pane.
    fn restore(&mut self) -> bool {
        let Some(saved) = persist::path().and_then(|p| persist::load_from(&p)) else { return false };
        let home = workspace::home();
        let usable = |c: &str| !c.is_empty() && std::path::Path::new(c).is_dir();
        // Prima tutti gli id, così i pane nuovi non collidono con quelli salvati.
        for tab in &saved.tabs {
            for id in tab.layout.panes() {
                self.next_id = self.next_id.max(id.0 + 1);
            }
        }
        let mut restored = Vec::new();
        for mut tab in saved.tabs {
            for id in tab.layout.panes() {
                let pane = saved.panes.get(&id.0.to_string()).cloned().unwrap_or_default();
                let cwd = [pane.cwd.as_str(), tab.cwd.as_str()].into_iter().find(|c| usable(c)).unwrap_or(&home).to_string();
                if let Err(e) = self.spawn_pane(id, &cwd, pane.program) {
                    self.status_msg = format!("riapertura: {e}");
                    if !tab.layout.close(id) {
                        // Era l'unico pane della tab: la tab viene scartata.
                        tab.layout.root = crate::layout::tree::Node::Leaf(PaneId(u32::MAX));
                    }
                }
            }
            if tab.layout.panes().iter().all(|p| self.panes.contains_key(p)) {
                if !tab.layout.contains(tab.layout.focus) {
                    tab.layout.focus = tab.layout.panes()[0];
                }
                let first = self.panes.get(&tab.layout.panes()[0]).map(|p| p.cwd.clone());
                workspace::fill_cwd(&mut tab, first.as_deref(), &home);
                restored.push(tab);
            }
        }
        if restored.is_empty() {
            return false;
        }
        self.active = saved.active.min(restored.len() - 1);
        self.sidebar = workspace::SidebarState { hidden: !saved.sidebar, ..saved.sidebar_ui };
        self.tabs = restored;
        self.names = saved
            .names
            .into_iter()
            .filter_map(|(k, n)| k.parse::<u32>().ok().map(|i| (PaneId(i), n)))
            .filter(|(id, _)| self.panes.contains_key(id))
            .collect();
        self.save();
        true
    }

    fn save(&mut self) {
        let Some(path) = persist::path() else { return };
        let saved = Saved {
            v: persist::VERSION,
            tabs: self.tabs.clone(),
            active: self.active,
            sidebar: !self.sidebar.hidden,
            sidebar_ui: self.sidebar,
            panes: self
                .panes
                .iter()
                .map(|(id, p)| (id.0.to_string(), SavedPane { cwd: p.cwd.clone(), program: p.program }))
                .collect(),
            names: self.names.iter().map(|(id, n)| (id.0.to_string(), n.clone())).collect(),
        };
        if let Err(e) = persist::save_to(&path, &saved) {
            self.status_msg = format!("salvataggio layout: {e}");
        }
    }

    // ---------- pane ----------

    /// Avvia `program` in una ConPTY nella cartella `cwd` (o nella home se non esiste più).
    fn spawn_pane(&mut self, id: PaneId, cwd: &str, program: Program) -> std::result::Result<(), String> {
        let cwd = if std::path::Path::new(cwd).is_dir() { cwd.to_string() } else { workspace::home() };
        let command_line = program.command_line(&self.config);
        let (cols, rows) = INITIAL_SIZE;
        let spec = Spawn { command_line: &command_line, cwd: &cwd, cols, rows };
        let pty = Pty::spawn(&spec, self.job.as_ref(), self.inbox.clone(), id.0).map_err(|e| format!("{command_line}: {e}"))?;
        let mut vt = VtPane::new(cols, rows, self.config.scrollback).map_err(|e| format!("{e:?}"))?;
        apply_theme_to(&mut vt, self.theme);
        let state = PaneState { vt, pty, program, state: None, reported_app: None, reported: false, cwd };
        self.panes.insert(id, state);
        Ok(())
    }

    fn split(&mut self, axis: Axis) {
        let cwd = self.focused().map(|p| p.cwd.clone()).unwrap_or_default();
        let id = self.alloc_id();
        let target = self.tabs[self.active].layout.focus;
        match self.spawn_pane(id, &cwd, Program::Shell) {
            Ok(()) => {
                self.tabs[self.active].layout.split(target, axis, id);
                self.relayout();
                self.save();
            }
            Err(e) => self.status_msg = format!("split: {e}"),
        }
    }

    fn close_focused(&mut self) {
        let id = self.tabs[self.active].layout.focus;
        if self.panes.contains_key(&id) {
            self.remove_pane(id);
        }
    }

    fn remove_pane(&mut self, id: PaneId) {
        self.names.remove(&id);
        if self.rename.as_ref().is_some_and(|r| r.id == id) {
            self.rename = None;
        }
        // Il drop di PaneState termina il processo e chiude la pseudo console.
        self.panes.remove(&id);
        let Some(t) = self.tabs.iter().position(|t| t.layout.contains(id)) else { return };
        if !self.tabs[t].layout.close(id) {
            // Ultimo pane della tab: si chiude la tab (spritzer non resta mai vuoto).
            if self.tabs.len() > 1 {
                let closed = self.tabs.remove(t);
                self.workspace_closed(&closed);
                if self.active >= self.tabs.len() || self.active > t {
                    self.active = self.active.saturating_sub(1).min(self.tabs.len() - 1);
                }
            } else {
                let cwd = Some(self.tabs[0].cwd.clone()).filter(|c| !c.is_empty()).unwrap_or_else(workspace::home);
                let new = self.alloc_id();
                if self.spawn_pane(new, &cwd, Program::Shell).is_ok() {
                    self.tabs[0].layout = Layout::new(new);
                }
            }
        }
        self.relayout();
        self.update_title();
        self.save();
    }

    // ---------- tab ----------

    /// Nuovo workspace nella cartella del pane attivo (Ctrl+B c).
    fn new_tab(&mut self) {
        let cwd = self.focused().map(|p| p.cwd.clone()).filter(|c| !c.is_empty()).unwrap_or_else(workspace::home);
        self.new_workspace(cwd, Program::Shell);
    }

    fn new_workspace(&mut self, cwd: String, program: Program) {
        let id = self.alloc_id();
        match self.spawn_pane(id, &cwd, program) {
            Ok(()) => {
                let names: Vec<&str> = self.tabs.iter().map(|t| t.name.as_str()).collect();
                let name = workspace::default_name(&cwd, &names);
                self.tabs.push(Tab::new(name, Layout::new(id), cwd));
                self.switch_tab(self.tabs.len() - 1);
                self.save();
            }
            Err(e) => self.status_msg = format!("nuovo workspace: {e}"),
        }
    }

    /// `+`: nuova shell nella cartella del workspace attivo, split del pane attivo secondo la sua forma.
    fn new_shell(&mut self, program: Program) {
        let layout = &self.tabs[self.active].layout;
        let target = layout.focus;
        let axis = layout
            .rects(self.pane_area(), GAP)
            .into_iter()
            .find(|(p, _)| *p == target)
            .map_or(Axis::Vertical, |(_, r)| workspace::split_axis(r.w, r.h));
        let cwd = Some(self.tabs[self.active].cwd.clone())
            .filter(|c| !c.is_empty())
            .or_else(|| self.focused().map(|p| p.cwd.clone()))
            .unwrap_or_else(workspace::home);
        let id = self.alloc_id();
        match self.spawn_pane(id, &cwd, program) {
            Ok(()) => {
                self.tabs[self.active].layout.split(target, axis, id);
                self.set_focus(id);
                self.relayout();
                self.save();
            }
            Err(e) => self.status_msg = format!("nuova shell: {e}"),
        }
    }

    /// Menu `▾` aperto sotto il punto (x, y) in DIP.
    fn plus_menu(&mut self, x: f32, y: f32) {
        let mut menu = workspace::plus_menu();
        menu.items.extend(self.worktree_menu_items());
        self.open_menu(menu, MenuCtx::Plus((x, y)), x, y);
    }

    fn switch_tab(&mut self, idx: usize) {
        if idx >= self.tabs.len() {
            return;
        }
        if let Some(p) = self.focused() {
            p.focus_event(false);
        }
        self.active = idx;
        if let Some(p) = self.focused() {
            p.focus_event(true);
        }
        for id in self.tabs[idx].layout.panes() {
            if let Some(p) = self.panes.get_mut(&id) {
                p.vt.refresh();
            }
        }
        self.relayout();
        self.update_title();
    }

    fn close_tab(&mut self) {
        for id in self.tabs[self.active].layout.panes() {
            self.remove_pane(id);
        }
    }

    /// Porta in primo piano il pane indicato, cambiando tab se serve.
    fn reveal(&mut self, id: PaneId) {
        if let Some(t) = self.tabs.iter().position(|t| t.layout.contains(id)) {
            if t != self.active {
                self.switch_tab(t);
            }
            self.set_focus(id);
        }
    }

    fn set_focus(&mut self, id: PaneId) {
        if self.tabs[self.active].layout.focus == id {
            return;
        }
        if let Some(p) = self.focused() {
            p.focus_event(false);
        }
        self.tabs[self.active].layout.focus = id;
        if let Some(p) = self.focused() {
            p.focus_event(true);
        }
        self.invalidate();
    }

    /// Ricalcola la griglia di ogni pane visibile e la comunica alla sua pseudo console.
    fn relayout(&mut self) {
        let (cw, ch) = (self.renderer.cell_w, self.renderer.cell_h);
        let px = self.renderer.dpi / 96.0;
        for (id, rect) in self.tabs[self.active].layout.rects(self.pane_area(), GAP) {
            let Some(p) = self.panes.get_mut(&id) else { continue };
            let cols = ((rect.w - 4.0) / cw).floor().max(2.0) as u16;
            let rows = ((header::body_rect(rect).h - 2.0) / ch).floor().max(1.0) as u16;
            if p.vt.size() != (cols, rows) {
                let res = p.vt.resize(cols, rows, (cw * px).round() as u32, (ch * px).round() as u32);
                p.pty.resize(cols, rows);
                p.write(&res.replies);
                p.vt.refresh();
            }
        }
        self.explorer.layout(self.hwnd, self.renderer.dpi, self.pane_area());
        self.invalidate();
    }

    // ---------- output dei pane ----------

    fn drain_inbox(&mut self) {
        let focus = self.tabs[self.active].layout.focus;
        let mut title_dirty = false;
        let mut save = false;
        for (key, ev) in self.inbox.drain() {
            let id = PaneId(key);
            match ev {
                Event::Output(data) => {
                    let Some(p) = self.panes.get_mut(&id) else { continue };
                    let res = p.vt.feed(&data);
                    // Risposte alle interrogazioni del programma (DA, colori, dimensioni...).
                    p.write(&res.replies);
                    let mut new_state = None;
                    for r in res.reports {
                        match r {
                            Report::Cwd(cwd) if cwd != p.cwd => {
                                p.cwd = cwd;
                                save = true;
                            }
                            Report::Cwd(_) => {}
                            Report::Status { state, app } => {
                                p.reported = true;
                                p.reported_app = app;
                                new_state = Some(state);
                            }
                        }
                    }
                    if res.title_changed {
                        title_dirty |= id == focus;
                        if !p.reported && p.app() == Some("claude-code") {
                            new_state = Some(title_state(&p.vt.title, p.state.as_deref()));
                        }
                    }
                    if let Some(st) = new_state {
                        self.set_state(id, st);
                    }
                }
                // Il programma è uscito (es. `exit` nella shell): chiudi il pane.
                Event::Exited(_) if self.panes.contains_key(&id) => self.remove_pane(id),
                Event::Exited(_) => {}
            }
        }
        // Solo i pane visibili preparano le righe da disegnare; gli altri al cambio tab.
        for id in self.tabs[self.active].layout.panes() {
            if let Some(p) = self.panes.get_mut(&id) {
                p.vt.refresh();
            }
        }
        if title_dirty {
            self.update_title();
        }
        if save {
            self.save();
        }
        self.invalidate();
    }

    /// Nuovo stato agente di un pane: suoni e flash della taskbar quando cambia.
    fn set_state(&mut self, id: PaneId, new_state: Option<String>) {
        let focus = self.tabs[self.active].layout.focus;
        let Some(pane) = self.panes.get_mut(&id) else { return };
        if pane.state == new_state {
            return;
        }
        pane.state = new_state;
        let watching = id == focus && unsafe { GetForegroundWindow() } == self.hwnd;
        let audible = !(self.config.sound_only_unfocused && watching);
        match pane.state.as_deref() {
            Some("blocked") => {
                flash_if_background(self.hwnd);
                if audible {
                    sound::play(&self.config.sound_blocked);
                }
            }
            Some("done") if audible => sound::play(&self.config.sound_done),
            _ => {}
        }
    }

    fn update_title(&self) {
        let title = self.focused().map(|p| p.vt.title.clone()).filter(|t| !t.is_empty());
        let text = match title {
            Some(t) => format!("{t} — spritzer"),
            None => "spritzer".to_string(),
        };
        let wide: Vec<u16> = text.encode_utf16().chain(Some(0)).collect();
        let _ = unsafe { SetWindowTextW(self.hwnd, PCWSTR(wide.as_ptr())) };
    }

    // ---------- input ----------

    fn send_input(&mut self, bytes: &[u8]) {
        if bytes.is_empty() {
            return;
        }
        if let Some(p) = self.focused_mut() {
            p.vt.scroll_to_bottom();
            p.write(bytes);
        }
    }

    fn on_key_down(&mut self, vk: VIRTUAL_KEY) -> bool {
        let ctrl = key_down(VK_CONTROL);
        let shift = key_down(VK_SHIFT);
        let alt = key_down(VK_MENU);

        // Menu a comparsa aperto: la tastiera è sua (i caratteri non arrivano al terminale).
        if let Some((m, _)) = self.menu.as_mut() {
            let ev = m.key(vk.0);
            self.menu_event(ev);
            self.eat_char();
            return true;
        }
        if self.rename.is_some() {
            // La tastiera va all'intestazione; i caratteri arrivano in on_char.
            match vk.0 {
                0x0D => self.commit_rename(),
                0x1B => self.rename = None,
                _ => return true,
            }
            self.eat_char();
            self.invalidate();
            return true;
        }
        if self.settings.is_some() {
            return self.settings_key(vk.0);
        }
        // Editor attivo (src/explorer): i tasti vanno al file, tranne Ctrl+B e le scorciatoie dell'app.
        if !self.prefix {
            if let Some(eat) = self.explorer.key(vk.0) {
                if eat {
                    self.eat_char();
                }
                self.relayout();
                return true;
            }
        }
        // Ctrl+, : impostazioni.
        if ctrl && !alt && vk.0 == 0xBC {
            self.open_settings();
            self.eat_char();
            return true;
        }

        // Prefix tmux: Ctrl+B.
        if ctrl && !alt && !shift && vk.0 == b'B' as u16 && !self.prefix {
            self.prefix = true;
            self.eat_char();
            self.status_msg = "prefix: % \" split · frecce focus · z zoom · x chiudi · o swap · s sidebar compr./espandi · S nascondi".into();
            self.invalidate();
            return true;
        }
        if self.prefix {
            let dir = match vk.0 {
                0x25 => Some(Dir::Left),
                0x26 => Some(Dir::Up),
                0x27 => Some(Dir::Right),
                0x28 => Some(Dir::Down),
                _ => None,
            };
            if let Some(d) = dir {
                self.prefix = false;
                self.status_msg.clear();
                if alt || ctrl {
                    self.tabs[self.active].layout.resize_focused(d, 0.05);
                    self.relayout();
                    self.save();
                } else {
                    let before = self.tabs[self.active].layout.focus;
                    if self.tabs[self.active].layout.focus_dir(d) {
                        let after = self.tabs[self.active].layout.focus;
                        self.tabs[self.active].layout.focus = before;
                        self.set_focus(after);
                    }
                }
                self.invalidate();
                return true;
            }
            // Gli altri comandi arrivano come carattere (dipendono dal layout di tastiera).
            return false;
        }

        // Scorciatoie native.
        if ctrl && shift && vk.0 == b'V' as u16 {
            self.paste();
            self.eat_char();
            return true;
        }
        if ctrl && !shift && !alt && (vk.0 == 0xBB || vk.0 == 0xBD || vk.0 == b'0' as u16) {
            let size = match vk.0 {
                0xBB => self.renderer.font_size() + 1.0,
                0xBD => self.renderer.font_size() - 1.0,
                _ => 11.0,
            };
            let _ = self.renderer.set_font_size(size);
            self.config.font_size = self.renderer.font_size();
            let _ = self.config.save();
            self.relayout();
            self.eat_char();
            return true;
        }
        if shift && (vk.0 == 0x21 || vk.0 == 0x22) {
            // Shift+PgUp/PgDn: scrollback.
            if let Some(p) = self.focused_mut() {
                let rows = p.vt.size().1 as isize;
                p.vt.scroll(if vk.0 == 0x21 { -rows } else { rows });
                p.vt.refresh();
            }
            self.invalidate();
            return true;
        }

        // Tasti speciali codificati da libghostty-vt (rispetta app-cursor, kitty, ecc.).
        let Some(k) = special_key(vk) else { return false };
        let mut mods = key::Mods::empty();
        if ctrl {
            mods |= key::Mods::CTRL;
        }
        if shift {
            mods |= key::Mods::SHIFT;
        }
        if alt {
            mods |= key::Mods::ALT;
        }
        let Some(p) = self.panes.get(&self.tabs[self.active].layout.focus) else { return false };
        let Ok(mut ev) = key::Event::new() else { return false };
        ev.set_action(key::Action::Press).set_key(k).set_mods(mods);
        self.encoder.set_options_from_terminal(p.vt.terminal());
        let mut out = Vec::new();
        if self.encoder.encode_to_vec(&ev, &mut out).is_ok() && !out.is_empty() {
            self.send_input(&out);
            // Il WM_CHAR generato (es. Tab, Esc, Enter) non va inviato due volte.
            self.eat_char();
            return true;
        }
        false
    }

    fn on_char(&mut self, unit: u16, sys: bool) {
        // Editor attivo (src/explorer): i caratteri vanno al file (anche le coppie surrogate).
        if self.rename.is_none() && self.settings.is_none() && self.menu.is_none() && !self.prefix && !sys && self.explorer.char_unit(unit) {
            self.invalidate();
            return;
        }
        let Some(c) = char::from_u32(unit as u32) else { return };
        if let Some(r) = self.rename.as_mut() {
            if let RenameKey::None = r.on_char(c) {
                self.invalidate();
            }
            return;
        }
        if self.prefix {
            self.prefix = false;
            self.status_msg.clear();
            match c {
                '%' | '|' => self.split(Axis::Vertical),
                '"' | '-' => self.split(Axis::Horizontal),
                'z' => {
                    self.tabs[self.active].layout.toggle_zoom();
                    self.relayout();
                }
                'x' => self.close_focused(),
                'o' => {
                    self.tabs[self.active].layout.swap_focused(true);
                    self.relayout();
                    self.save();
                }
                '\u{2}' => self.send_input(&[0x02]), // Ctrl+B Ctrl+B: invia Ctrl+B
                'c' => self.new_tab(),
                'n' => {
                    self.switch_tab((self.active + 1) % self.tabs.len());
                    self.save();
                }
                'p' => {
                    self.switch_tab((self.active + self.tabs.len() - 1) % self.tabs.len());
                    self.save();
                }
                '1'..='9' => {
                    self.switch_tab(c as usize - '1' as usize);
                    self.save();
                }
                '&' => self.close_tab(),
                'e' => self.toggle_explorer(),
                ',' => self.open_settings(),
                // `s` comprime/espande la sidebar, `S` la nasconde/mostra.
                's' | 'S' => {
                    if c == 's' {
                        self.sidebar.toggle_collapse();
                    } else {
                        self.sidebar.toggle_hidden();
                    }
                    self.sidebar_hover = None;
                    self.status_msg = format!("sidebar {}  ·  Ctrl+B s comprimi/espandi, Ctrl+B S nascondi/mostra", self.sidebar.label());
                    self.relayout();
                    self.save();
                }
                _ => {}
            }
            self.explorer.focus_editor();
            self.invalidate();
            return;
        }
        let mut bytes = Vec::with_capacity(4);
        if sys {
            bytes.push(0x1b); // Alt+tasto
        }
        match c {
            '\u{8}' => bytes.push(0x7f), // Backspace
            _ => {
                let mut buf = [0u8; 4];
                bytes.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
            }
        }
        self.send_input(&bytes);
    }

    /// Rotella: scrollback, eventi mouse all'app, o frecce in alternate screen.
    fn on_wheel(&mut self, delta: i32, lp: LPARAM) {
        if self.menu.is_some() {
            return;
        }
        // WM_MOUSEWHEEL porta coordinate schermo.
        let mut pt = windows::Win32::Foundation::POINT { x: (lp.0 & 0xffff) as i16 as i32, y: ((lp.0 >> 16) & 0xffff) as i16 as i32 };
        let _ = unsafe { windows::Win32::Graphics::Gdi::ScreenToClient(self.hwnd, &mut pt) };
        let s = 96.0 / self.renderer.dpi;
        let (x, y) = (pt.x as f32 * s, pt.y as f32 * s);
        if self.settings.is_some() {
            return;
        }
        if self.explorer.wheel(x, y, delta) {
            self.invalidate();
            return;
        }
        let area = self.pane_area();
        let layout = &self.tabs[self.active].layout;
        let Some(id) = layout.pane_at(area, GAP, x, y).or(Some(layout.focus)) else { return };
        let rect = layout.rects(area, GAP).into_iter().find(|(p, _)| *p == id).map(|(_, r)| r);
        let (cw, ch) = (self.renderer.cell_w, self.renderer.cell_h);
        let Some(p) = self.panes.get_mut(&id) else { return };
        let lines = (delta.abs() / 40).max(1) as usize; // 120 = 3 righe
        let up = delta > 0;

        if p.vt.terminal().is_mouse_tracking().unwrap_or(false) {
            // Evento rotella all'applicazione (bottoni 64/65).
            let (col, row) = rect.map_or((1, 1), |r| {
                (((x - r.x - 2.0) / cw).floor().max(0.0) as u32 + 1, ((y - header::body_rect(r).y - 1.0) / ch).floor().max(0.0) as u32 + 1)
            });
            let button = if up { 64 } else { 65 };
            let mut bytes = Vec::new();
            for _ in 0..lines {
                if p.vt.mode(Mode::SGR_MOUSE) {
                    bytes.extend_from_slice(format!("\x1b[<{button};{col};{row}M").as_bytes());
                } else {
                    bytes.extend_from_slice(&[0x1b, b'[', b'M', 32 + button as u8, (32 + col.min(223)) as u8, (32 + row.min(223)) as u8]);
                }
            }
            p.write(&bytes);
        } else if p.vt.is_alt_screen() {
            // less, man, ecc.: la rotella diventa frecce (come "alternate scroll" di xterm).
            let seq: &[u8] = match (up, p.vt.mode(Mode::DECCKM)) {
                (true, true) => b"\x1bOA",
                (true, false) => b"\x1b[A",
                (false, true) => b"\x1bOB",
                (false, false) => b"\x1b[B",
            };
            p.write(&seq.repeat(lines));
        } else {
            p.vt.scroll(if up { -(lines as isize) } else { lines as isize });
            p.vt.refresh();
            self.invalidate();
        }
    }

    fn paste(&mut self) {
        let Some(text) = clipboard_text() else { return };
        let text = text.replace("\r\n", "\r").replace('\n', "\r");
        let bracketed = self.focused().is_some_and(|p| p.vt.terminal().mode(Mode::BRACKETED_PASTE).unwrap_or(false));
        let mut bytes = Vec::with_capacity(text.len() + 12);
        if bracketed {
            bytes.extend_from_slice(b"\x1b[200~");
        }
        bytes.extend_from_slice(text.replace('\x1b', "").as_bytes());
        if bracketed {
            bytes.extend_from_slice(b"\x1b[201~");
        }
        self.send_input(&bytes);
    }

    // ---------- impostazioni ----------

    fn apply_window_theme(&self) {
        // Barra del titolo scura per i temi scuri (luminanza dello sfondo).
        let (r, g, b) = ((self.theme.bg >> 16) & 0xff, (self.theme.bg >> 8) & 0xff, self.theme.bg & 0xff);
        let dark: i32 = ((r * 299 + g * 587 + b * 114) / 1000 < 128) as i32;
        let _ = unsafe { DwmSetWindowAttribute(self.hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, &dark as *const i32 as _, 4) };
    }

    fn open_settings(&mut self) {
        if self.fonts.is_empty() {
            self.fonts = self.renderer.monospace_fonts();
        }
        self.settings = Some(0);
        self.invalidate();
    }

    fn settings_value(&self, row: usize) -> String {
        match row {
            0 => self.theme.name.to_string(),
            1 => self.renderer.font_family().to_string(),
            2 => format!("{:.0} pt", self.renderer.font_size()),
            3 => sound::label(&self.config.sound_done),
            4 => sound::label(&self.config.sound_blocked),
            6 => if self.config.usage_bar { "Sì" } else { "No" }.to_string(),
            7 => usage::plan_label(usage::Agent::Claude, &self.config.claude_plan).to_string(),
            8 => usage::plan_label(usage::Agent::Codex, &self.config.codex_plan).to_string(),
            9 => crate::statusline::row_value(self.usage.link_pending),
            _ => if self.config.sound_only_unfocused { "Sì" } else { "No (sempre)" }.to_string(),
        }
    }

    fn settings_change(&mut self, row: usize, delta: i32) {
        let cycle = |i: usize, n: usize| ((i as i32 + delta).rem_euclid(n as i32)) as usize;
        match row {
            0 => {
                let i = cycle(theme::index_of(self.theme.name), theme::THEMES.len());
                self.theme = &theme::THEMES[i];
                self.config.theme = self.theme.name.to_string();
                for p in self.panes.values_mut() {
                    apply_theme_to(&mut p.vt, self.theme);
                    p.vt.refresh();
                }
                // Le interrogazioni dei colori (OSC 10/11) ora rispondono col nuovo tema.
                self.apply_window_theme();
            }
            1 if !self.fonts.is_empty() => {
                let cur = self.fonts.iter().position(|f| f.eq_ignore_ascii_case(self.renderer.font_family())).unwrap_or(0);
                let family = self.fonts[cycle(cur, self.fonts.len())].clone();
                let _ = self.renderer.set_font_family(&family);
                self.config.font_family = family;
                self.relayout();
            }
            2 => {
                let _ = self.renderer.set_font_size(self.renderer.font_size() + delta as f32);
                self.config.font_size = self.renderer.font_size();
                self.relayout();
            }
            3 | 4 => {
                let current = if row == 3 { &self.config.sound_done } else { &self.config.sound_blocked };
                let next = match sound::index_of(current) {
                    Some(i) => cycle(i, sound::CHOICES.len()),
                    None => 0,
                };
                let value = sound::CHOICES[next].0.to_string();
                sound::play(&value); // anteprima
                if row == 3 {
                    self.config.sound_done = value;
                } else {
                    self.config.sound_blocked = value;
                }
            }
            5 => self.config.sound_only_unfocused = !self.config.sound_only_unfocused,
            6 => {
                self.config.usage_bar = !self.config.usage_bar;
                self.relayout();
            }
            7 => self.config.claude_plan = usage::next_plan(usage::Agent::Claude, &self.config.claude_plan, delta),
            8 => self.config.codex_plan = usage::next_plan(usage::Agent::Codex, &self.config.codex_plan, delta),
            9 => self.status_msg = crate::statusline::toggle(&mut self.config, &mut self.usage.link_pending),
            _ => {}
        }
        if let Err(e) = self.config.save() {
            self.status_msg = format!("salvataggio impostazioni: {e}");
        }
        self.invalidate();
    }

    /// Tasti con il pannello aperto. Restituisce sempre true (il pannello cattura la tastiera).
    fn settings_key(&mut self, vk: u16) -> bool {
        let Some(row) = self.settings else { return false };
        match vk {
            0x1B | 0x0D => self.settings = None, // Esc, Invio
            0x26 => self.settings = Some((row + SETTINGS_ROWS.len() - 1) % SETTINGS_ROWS.len()),
            0x28 | 0x09 => self.settings = Some((row + 1) % SETTINGS_ROWS.len()),
            0x25 => self.settings_change(row, -1),
            0x27 | 0x20 => self.settings_change(row, 1),
            _ => {}
        }
        self.eat_char();
        self.invalidate();
        true
    }

    fn settings_rect(&self) -> Rect {
        let (w, h) = self.renderer.client_dip(self.hwnd);
        let pw = 560.0_f32.min(w - 40.0);
        let ph = 70.0 + SETTINGS_ROWS.len() as f32 * 44.0 + 54.0;
        Rect::new((w - pw) / 2.0, ((h - ph) / 2.0).max(10.0), pw, ph)
    }

    fn settings_click(&mut self, x: f32, y: f32) {
        let r = self.settings_rect();
        if !r.contains(x, y) {
            self.settings = None;
            self.invalidate();
            return;
        }
        let row = ((y - r.y - 60.0) / 44.0).floor();
        if row < 0.0 || row as usize >= SETTINGS_ROWS.len() {
            return;
        }
        let row = row as usize;
        self.settings = Some(row);
        let value_x = r.x + r.w * 0.52;
        if x >= value_x {
            let delta = if x < value_x + 24.0 { -1 } else { 1 };
            self.settings_change(row, delta);
        }
        self.invalidate();
    }

    // ---------- disegno ----------

    fn paint(&mut self) {
        // Git: cartella del pane attivo e dei workspace al thread di aggiornamento (src/app/git_glue.rs).
        let git_cwd = self.focused().map(|p| p.cwd.clone()).unwrap_or_default();
        self.sync_git(&git_cwd);
        // Barra consumo: aggiorna il pane osservato; se compare/sparisce, ricalcola le griglie.
        if self.usage.sync(self.usage_target()) {
            self.relayout();
        }
        let usage_bar = self.usage_strip().zip(self.usage_target()).map(|(r, tg)| self.usage.view(r, tg.agent, &self.config));
        let area = self.pane_area();
        let rects = self.tabs[self.active].layout.rects(area, GAP);
        let focus = self.tabs[self.active].layout.focus;
        let multi = rects.len() > 1;
        let (client_w, client_h) = self.renderer.client_dip(self.hwnd);
        let status = self.status_line();
        let tab_rects = self.tab_rects();
        let sidebar_w = self.sidebar_w();
        let sidebar = self.sidebar;
        let sidebar_hover = self.sidebar_hover;
        let menu = self.menu.as_ref().map(|(m, _)| m);
        let (ws_rows, agent_rows) = if sidebar_w > 0.0 { self.sidebar_rows() } else { Default::default() };
        let active = self.active;
        let tabs = &self.tabs;
        let panes = &self.panes;
        let t = self.theme;
        let names: Vec<(PaneId, String)> = rects.iter().map(|(id, _)| (*id, self.pane_name(*id))).collect();
        let renaming = self.rename.as_ref().map(|r| (r.id, r.text.clone()));
        let settings = self.settings.map(|row| (row, self.settings_rect(), (0..SETTINGS_ROWS.len()).map(|i| self.settings_value(i)).collect::<Vec<_>>()));
        let explorer_cwd = self.focused().map(|p| p.cwd.clone()).unwrap_or_default();
        self.explorer.sync(&explorer_cwd);
        let explorer = &mut self.explorer;
        let _ = self.renderer.frame(self.hwnd, hex(t.base), |d| {
            // Barra delle tab.
            d.fill(0.0, 0.0, client_w, TAB_H, hex(t.mantle));
            for (i, (tab, r)) in tabs.iter().zip(&tab_rects).enumerate() {
                let sel = i == active;
                d.fill(r.x, r.y, r.w, r.h, if sel { hex(t.surface) } else { hex(t.bg) });
                if sel {
                    d.fill(r.x, r.y + r.h - 2.0, r.w, 2.0, hex(t.accent));
                }
                // Pallino col colore dello stato "più urgente" della tab.
                let urgent = workspace::urgent(tab.layout.panes().iter().filter_map(|id| panes.get(id).and_then(|p| p.state.as_deref())));
                if let Some(c) = state_color(t, urgent) {
                    d.fill(r.x + 7.0, r.y + r.h / 2.0 - 3.0, 6.0, 6.0, c);
                }
                let fg = if sel { hex(t.fg) } else { hex(t.muted) };
                d.ui_text(&tab.name, r.x + 18.0, r.y + 4.0, r.w - 18.0, r.h, fg);
            }
            if let Some(last) = tab_rects.last() {
                d.ui_text("+", last.x + last.w + 10.0, 5.0, PLUS_W, TAB_H, hex(t.muted));
                d.ui_text("▾", last.x + last.w + PLUS_W + 4.0, 5.0, MENU_W, TAB_H, hex(t.muted));
            }

            // Sidebar: workspace in alto, agenti in basso.
            if sidebar_w > 0.0 {
                workspace::draw_sidebar(d, t, sidebar, TAB_H, client_h - STATUS_H, &ws_rows, &agent_rows);
            }

            for (id, r) in &rects {
                let Some(p) = panes.get(id) else { continue };
                let name = names.iter().find(|(i, _)| i == id).map_or("shell", |(_, n)| n.as_str());
                let editing = renaming.as_ref().filter(|(i, _)| i == id).map(|(_, t)| t.as_str());
                header::draw(d, t, *r, name, *id == focus, editing);
                let b = header::body_rect(*r);
                d.pane(&p.vt, b.x + 2.0, b.y + 1.0, b.w - 4.0, b.h - 2.0, *id == focus);
                let accent = state_color(t, p.state.as_deref());
                if let Some(c) = accent {
                    d.outline(r.x, r.y, r.w, r.h, c, 2.0);
                } else if multi && *id == focus {
                    d.outline(r.x, r.y, r.w, r.h, hex(t.accent), 1.0);
                }
            }
            // Explorer a destra ed editor (sopra l'area dei pane).
            explorer.draw(d, t);
            // Barra di stato.
            let y = client_h - STATUS_H;
            d.fill(0.0, y, 10000.0, STATUS_H, hex(t.mantle));
            d.ui_text(&status, 8.0, y + 3.0, 10000.0, STATUS_H, hex(t.fg));
            // Barra consumo agenti.
            if let Some(v) = &usage_bar {
                usage::draw(d, t, v);
            }

            // Etichetta del workspace sotto il mouse nella sidebar compressa.
            if let Some(i) = sidebar_hover {
                workspace::draw_sidebar_tip(d, t, sidebar, TAB_H, &ws_rows, i);
            }

            // Pulsante impostazioni.
            d.ui_text("⚙", client_w - 26.0, 4.0, 24.0, TAB_H, hex(t.muted));
            // Pulsante explorer.
            d.ui_text("☰", client_w - 52.0, 4.0, 24.0, TAB_H, hex(if explorer.visible { t.accent } else { t.muted }));

            // Pannello impostazioni.
            if let Some((sel, r, values)) = &settings {
                let mut veil = hex(t.base);
                veil.a = 0.6;
                d.fill(0.0, 0.0, client_w, client_h, veil);
                d.fill(r.x, r.y, r.w, r.h, hex(t.mantle));
                d.outline(r.x, r.y, r.w, r.h, hex(t.surface), 1.0);
                d.ui_text("Impostazioni", r.x + 20.0, r.y + 18.0, r.w, 24.0, hex(t.fg));
                d.fill(r.x + 20.0, r.y + 46.0, r.w - 40.0, 1.0, hex(t.surface));
                for (i, label) in SETTINGS_ROWS.iter().enumerate() {
                    let ry = r.y + 60.0 + i as f32 * 44.0;
                    if i == *sel {
                        d.fill(r.x + 8.0, ry, r.w - 16.0, 40.0, hex(t.surface));
                        d.fill(r.x + 8.0, ry, 3.0, 40.0, hex(t.accent));
                    }
                    d.ui_text(label, r.x + 22.0, ry + 11.0, r.w * 0.5 - 22.0, 20.0, hex(t.fg));
                    let vx = r.x + r.w * 0.52;
                    let arrows = hex(if i == *sel { t.accent } else { t.muted });
                    d.ui_text("◀", vx, ry + 11.0, 20.0, 20.0, arrows);
                    d.ui_text(&values[i], vx + 26.0, ry + 11.0, r.w * 0.48 - 70.0, 20.0, hex(t.fg));
                    d.ui_text("▶", r.x + r.w - 34.0, ry + 11.0, 20.0, 20.0, arrows);
                }
                let fy = r.y + r.h - 40.0;
                d.ui_text(
                    "↑↓ scegli · ←→ cambia (con anteprima del suono) · Esc chiudi",
                    r.x + 20.0, fy, r.w - 40.0, 18.0, hex(t.muted),
                );
                d.ui_text(
                    "Suono da file .wav: imposta il percorso in %APPDATA%\\spritzer\\config.toml",
                    r.x + 20.0, fy + 18.0, r.w - 40.0, 18.0, hex(t.muted),
                );
            }

            // Menu a comparsa: sopra a tutto.
            if let Some(m) = menu {
                m.draw(d, t);
            }
        });
        let _ = unsafe { windows::Win32::Graphics::Gdi::ValidateRect(Some(self.hwnd), None) };
    }

    /// Righe della sidebar: workspace e agenti.
    fn sidebar_rows(&self) -> (Vec<workspace::WsRow>, Vec<workspace::AgentRow>) {
        let t = self.theme;
        let home = workspace::home();
        let focus = self.tabs[self.active].layout.focus;
        let ws = self
            .tabs
            .iter()
            .enumerate()
            .map(|(i, tab)| {
                let ids = tab.layout.panes();
                let urgent = workspace::urgent(ids.iter().filter_map(|id| self.panes.get(id).and_then(|p| p.state.as_deref())));
                workspace::WsRow {
                    name: tab.name.clone(),
                    folder: workspace::short_path(&tab.cwd, &home),
                    shells: ids.len(),
                    dot: state_color(t, urgent),
                    active: i == self.active,
                    branch: self.ws_branch(tab),
                }
            })
            .collect();
        let agents = self
            .sidebar_entries()
            .into_iter()
            .filter_map(|(ti, id)| {
                let p = self.panes.get(&id)?;
                let title = match (p.app(), p.vt.title.is_empty()) {
                    (Some(app), _) => app.to_string(),
                    (None, false) => p.vt.title.clone(),
                    (None, true) => "shell".to_string(),
                };
                let state = p.state.as_deref().map(|s| format!(" · {s}")).unwrap_or_default();
                Some(workspace::AgentRow {
                    title: format!("{title}{state}"),
                    sub: format!("pid {} · {} · {}", p.pty.pid, self.tabs[ti].name, workspace::basename(&p.cwd)),
                    dot: state_color(t, p.state.as_deref()),
                    selected: ti == self.active && id == focus,
                })
            })
            .collect();
        (ws, agents)
    }

    fn status_line(&self) -> String {
        if !self.status_msg.is_empty() {
            return self.status_msg.clone();
        }
        let Some(p) = self.focused() else { return String::new() };
        let mut s = format!("● pid {}", p.pty.pid);
        if let Some(app) = p.app() {
            s.push_str(&format!("  ·  {app}"));
        }
        if let Some(st) = &p.state {
            s.push_str(&format!(" [{st}]"));
        }
        if !p.cwd.is_empty() {
            s.push_str(&format!("  ·  {}", p.cwd));
        }
        let working = self.panes.values().filter(|p| p.state.as_deref() == Some("working")).count();
        let blocked = self.panes.values().filter(|p| p.state.as_deref() == Some("blocked")).count();
        if working + blocked > 0 {
            s.push_str(&format!("    agenti: {working} al lavoro, {blocked} in attesa"));
        }
        s.push_str("    Ctrl+B per i comandi");
        s
    }
}

/// Lampeggia l'icona nella taskbar finché l'utente non torna sulla finestra.
fn flash_if_background(hwnd: HWND) {
    unsafe {
        if GetForegroundWindow() == hwnd {
            return;
        }
        let info = FLASHWINFO {
            cbSize: size_of::<FLASHWINFO>() as u32,
            hwnd,
            dwFlags: FLASHW_ALL | FLASHW_TIMERNOFG,
            uCount: 0,
            dwTimeout: 0,
        };
        let _ = FlashWindowEx(&info);
    }
}

fn state_color(t: &Theme, state: Option<&str>) -> Option<windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F> {
    match state {
        Some("blocked") => Some(hex(t.err)),
        Some("working") => Some(hex(t.warn)),
        Some("done") => Some(hex(t.ok)),
        Some("error") => Some(hex(t.err)),
        _ => None,
    }
}

fn apply_theme_to(vt: &mut VtPane, t: &Theme) {
    let ansi: [RgbColor; 16] = std::array::from_fn(|i| to_rgb(t.ansi[i]));
    vt.apply_theme(to_rgb(t.fg), to_rgb(t.bg), to_rgb(t.cursor), &ansi);
}

/// Stato di Claude Code ricavato dal titolo, quando non invia OSC 7501: mentre lavora il
/// titolo inizia con uno spinner (caratteri Braille U+2800–U+28FF); quando lo spinner sparisce
/// dopo aver lavorato il turno è finito. `blocked` non è riconoscibile dal titolo.
fn title_state(title: &str, current: Option<&str>) -> Option<String> {
    let spinning = title.chars().next().is_some_and(|c| ('\u{2800}'..='\u{28FF}').contains(&c));
    match (spinning, current) {
        (true, _) => Some("working".into()),
        (false, Some("working")) => Some("done".into()),
        (false, cur) => cur.map(str::to_string),
    }
}

fn to_rgb(v: u32) -> RgbColor {
    RgbColor { r: (v >> 16) as u8, g: (v >> 8) as u8, b: v as u8 }
}

fn special_key(vk: VIRTUAL_KEY) -> Option<key::Key> {
    use key::Key as K;
    Some(match vk.0 {
        0x25 => K::ArrowLeft,
        0x26 => K::ArrowUp,
        0x27 => K::ArrowRight,
        0x28 => K::ArrowDown,
        0x24 => K::Home,
        0x23 => K::End,
        0x21 => K::PageUp,
        0x22 => K::PageDown,
        0x2D => K::Insert,
        0x2E => K::Delete,
        0x09 if key_down(VK_SHIFT) => K::Tab,
        0x70..=0x7B => match vk.0 - 0x70 {
            0 => K::F1,
            1 => K::F2,
            2 => K::F3,
            3 => K::F4,
            4 => K::F5,
            5 => K::F6,
            6 => K::F7,
            7 => K::F8,
            8 => K::F9,
            9 => K::F10,
            10 => K::F11,
            _ => K::F12,
        },
        _ => return None,
    })
}

fn clipboard_text() -> Option<String> {
    unsafe {
        OpenClipboard(None).ok()?;
        let text = (|| {
            let h: HANDLE = GetClipboardData(CF_UNICODETEXT.0 as u32).ok()?;
            let g = HGLOBAL(h.0);
            let ptr = GlobalLock(g) as *const u16;
            if ptr.is_null() {
                return None;
            }
            let mut len = 0;
            while *ptr.add(len) != 0 {
                len += 1;
            }
            let s = String::from_utf16_lossy(std::slice::from_raw_parts(ptr, len));
            let _ = GlobalUnlock(g);
            Some(s)
        })();
        let _ = CloseClipboard();
        text
    }
}

#[cfg(test)]
mod tests {
    use super::title_state;

    #[test]
    fn claude_state_from_title() {
        assert_eq!(title_state("⠂ Refactor", None).as_deref(), Some("working"));
        assert_eq!(title_state("✳ Refactor", Some("working")).as_deref(), Some("done"));
        assert_eq!(title_state("✳ Refactor", Some("done")).as_deref(), Some("done"));
        assert_eq!(title_state("✳ Claude Code", None), None);
    }
}
