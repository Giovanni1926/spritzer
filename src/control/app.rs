//! Finestra Win32 di spritzer: pane disegnati con Direct2D, terminali in ConPTY locali.
//!
//! Thread: il thread UI possiede finestra, pane (libghostty-vt è `!Send`) e layout. Ogni pane
//! ha un thread lettore (output della ConPTY) e un thread che attende l'uscita del processo:
//! entrambi accodano in `Inbox` e svegliano la UI con `PostMessageW(WM_PTY)`.

use crate::boundary::platform::gfx::Renderer;
use crate::boundary::platform::pty::Job;
use crate::boundary::platform::window::Window;
use crate::boundary::platform::browser;
use crate::boundary::system::persist::{self, Saved, SavedPane};
use crate::boundary::system::usage;
use crate::boundary::ui::explorer;
use crate::boundary::ui::header::{self, HeaderBtn, MenuCmd, Rename, TabCmd};
use crate::boundary::ui::launcher::{Launcher, LauncherEvent};
use crate::boundary::ui::menu::{Menu, MenuEvent, MenuItem, OpenMenu};
use crate::control::input::{Event, Handler, Mods, Reply, Wake};
use crate::control::pty::Inbox;
use crate::control::workspace::{self, Program, Tab};
use crate::entity::config::Config;
use crate::entity::keymap::Keymap;
use crate::entity::layout::{Axis, Layout, PaneId, Rect};
use crate::entity::theme::Theme;
use libghostty_vt::key;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

mod browser_panel;
mod drop_glue;
mod conn_editor;
mod env_glue;
mod file_finder_glue;
mod finder_hooks;
mod index_glue;
mod index_queue_glue;
mod conn_transfer;
mod dock_glue;
mod general_settings;
mod git_glue;
mod ime;
mod launch_glue;
mod links;
mod selection;
mod search;
mod sessions_glue;
mod sql_settings;
mod ssh_settings;
mod ssh_upload;
mod subagent_glue;
mod symbol_glue;
mod text_finder_glue;
mod tools_glue;
mod tooltip;
mod update_glue;
mod ws_settings;
mod startup;
mod paint;
mod keys;
mod mouse;
mod panes;
use paint::{tab_close_rect, state_color};
use panes::{PaneIo, PaneState, apply_theme_to};
pub use startup::run;
use startup::{host_threads, sandbox_mount, start_failure};

/// Un programma che esce con un errore entro questo tempo non è riuscito ad avviarsi.
const START_FAIL: Duration = Duration::from_secs(5);

/// Intervallo minimo fra due frame dovuti all'output dei pane (~120 al secondo).
const MIN_FRAME: Duration = Duration::from_millis(8);
/// Con output continuo WM_PAINT (priorità bassa) può restare indietro: oltre questo tempo
/// senza frame si disegna subito.
const MAX_FRAME_GAP: Duration = Duration::from_millis(50);
/// Timer del prossimo frame quando l'output arriva più in fretta di `MIN_FRAME`.
const FRAME_TIMER: usize = 0x5F01;
/// Timer delle letture dello schermo per lo stato "attende input" (src/entity/term/prompt.rs).
const TIMER_PROMPT: usize = 0x5350;
/// Timer di auto-refresh per l'analisi delle sessioni SQL (`sql_sessions_view.rs`).
const SESSION_MON_TIMER: usize = 0x534D;
/// Timer che raggruppa le notifiche del file system prima di rileggere l'albero.
const FS_TIMER: usize = 0x5F53;
const FS_DELAY_MS: u32 = 250;
const STATUS_H: f32 = 22.0;
const TAB_H: f32 = 28.0;
/// Altezza della riga «WORKSPACE» (etichetta e pulsante «/») in cima alla colonna sinistra.
const WS_LABEL_H: f32 = 30.0;
/// Altezza del selettore del workspace (sotto l'etichetta).
const WS_SEL_H: f32 = 36.0;
/// Larghezza dei pulsanti «+» (riga WORKSPACE) e «×» (selettore del workspace).
const WS_BTN_W: f32 = 24.0;
/// Caratteri al massimo nell'etichetta di una tab (nome del terminale).
const TAB_NAME_MAX: usize = 28;
/// Spazio fra terminali e pannello browser (è anche la presa del divisore).
const BROWSER_GAP: f32 = 4.0;
/// Larghezza minima del pannello browser e dei terminali accanto (DIP).
const BROWSER_MIN_W: f32 = 320.0;
/// Larghezza dei pulsanti `+` e `▾` dopo l'ultima tab.
const PLUS_W: f32 = 24.0;
/// Dimensione minima (colonne × righe) di un terminale nuovo nella pagina: se lo split la
/// darebbe più piccola, il terminale va in una tab.
const MIN_NEW_COLS: f32 = 40.0;
const MIN_NEW_ROWS: f32 = 8.0;
/// Pulsante «» N» alla fine della barra delle tab quando i terminali non ci stanno tutti.
const MORE_W: f32 = 44.0;
/// Spazio fra due tab.
const TAB_GAP: f32 = 4.0;
/// Zona della «×» in fondo a ogni tab della barra in alto.
const TAB_CLOSE_W: f32 = 14.0;
/// Caratteri al massimo nell'etichetta di una piccola tab del riquadro in background.
const DECK_NAME_MAX: usize = 16;
const MENU_W: f32 = 20.0;
const GAP: f32 = 1.0;
/// Mezza larghezza (DIP) della zona sensibile dei divisori fra pane, oltre al gap visivo.
const DIVIDER_SLOP: f32 = 3.0;
/// Lato minimo (DIP) di un pane durante il trascinamento di un divisore.
const MIN_PANE_DIP: f32 = 60.0;
/// Griglia con cui parte un processo, prima che `relayout` gli dia quella del pane.
const INITIAL_SIZE: (u16, u16) = (80, 24);
/// Grandezza delle icone dell'interfaccia scelta nelle impostazioni: limiti e passo. Oltre il
/// 150% le icone dei menu non stanno più nella loro riga.
const ICON_SCALE_MIN: f32 = 0.8;
const ICON_SCALE_MAX: f32 = 1.5;
const ICON_SCALE_STEP: f32 = 0.1;
/// Grandezza del testo degli explorer (impostazioni): limiti e passo.
const EXPLORER_SCALE_MIN: f32 = 0.8;
const EXPLORER_SCALE_MAX: f32 = 1.5;
const EXPLORER_SCALE_STEP: f32 = 0.1;
/// Schede del pannello impostazioni (nell'intestazione; PgSu/PgGiù per cambiarle).
const SETTINGS_PAGES: [&str; 4] = ["Generali", "Linux sandbox", "SSH", "SQL"];
/// Scheda «Generali»: src/control/app/general_settings.rs.
const SETTINGS_PAGE_GENERAL: usize = 0;
/// Scheda «Linux sandbox» (`[sandbox]`, src/entity/sandbox.rs).
const SETTINGS_PAGE_SANDBOX: usize = 1;
/// Scheda «SSH»: src/control/app/ssh_settings.rs.
const SETTINGS_PAGE_SSH: usize = 2;
/// Scheda «SQL»: src/control/app/sql_settings.rs.
const SETTINGS_PAGE_SQL: usize = 3;
/// Impostazioni del workspace (ingranaggio sulla riga del workspace): non è fra le schede in
/// `SETTINGS_PAGES`, il pannello ha un suo titolo. src/control/app/ws_settings.rs.
const SETTINGS_PAGE_WORKSPACE: usize = 4;

/// Come interpretare l'id scelto nel menu a comparsa aperto.
enum MenuCtx {
    /// Menu dell'intestazione di un pane.
    Header,
    /// Menu `▾` della barra delle tab, aperto in (x, y) DIP.
    Plus((f32, f32)),
    /// Scelta del programma per un nuovo workspace nella cartella indicata.
    Program {
        folder: String,
    },
    /// Menu «» N» della barra delle tab: tutti i terminali del workspace (id = indice + 1).
    Tabs(Vec<PaneId>),
    /// Tasto destro su una tab della barra in alto: Mostra / Invia in background / Chiudi.
    TabItem(PaneId),
    /// Menu contestuale dell'explorer (tasto destro su una riga o sul vuoto).
    Explorer(explorer::ContextTarget),
    /// Menu «Strumenti» (chiave inglese) della barra delle tab.
    Tools,
    /// Menu di una sessione della sezione SESSIONI.
    Session(crate::boundary::system::sessions::SessionInfo),
    /// Menu dell'intestazione di un gruppo dell'utente nella sezione SESSIONI (nome).
    SessionGroup(String),
    /// Menu del Modulo dell'API explorer (metodo, richiesta, ambiente).
    ApiForm,
    /// Scelte di un campo dell'editor delle connessioni SSH/SQL (src/control/app/conn_editor.rs).
    ConnForm,
    /// Profilo delle variabili «$env» (src/control/app/env_glue.rs).
    EnvProfile,
}

/// Barra delle tab calcolata: tab visibili, pulsante del menu con tutti i terminali se non ci
/// stanno, e dove iniziano i pulsanti `+` e `▾`.
struct TabBar {
    tabs: Vec<(PaneId, String, Rect)>,
    /// Pulsante «» N» e numero di terminali rimasti fuori.
    more: Option<(Rect, usize)>,
    end: f32,
}

struct App {
    /// Finestra principale (servizi della piattaforma: ridisegno, timer, dialoghi).
    win: Window,
    renderer: Renderer,
    inbox: Arc<Inbox>,
    /// Job Object dei processi figli: muoiono con spritzer anche in caso di crash.
    job: Option<Job>,
    tabs: Vec<Tab>,
    active: usize,
    sidebar: workspace::SidebarState,
    /// Menu a comparsa aperto (src/boundary/ui/menu.rs) e cosa fare con la voce scelta.
    menu: Option<(OpenMenu, MenuCtx)>,
    /// Launcher di programmi e template aperto (`Ctrl+B Spazio`, src/boundary/ui/launcher.rs).
    launcher: Option<Launcher>,
    /// Popup di scelta del workspace (`Ctrl+B w`, pulsante nella barra): righe come la
    /// vecchia sidebar.
    ws_picker: Option<workspace::WsPicker>,
    /// Mouse sopra il selettore del workspace (effetto hover).
    ws_sel_hover: bool,
    /// Puntatore sul «+» della riga WORKSPACE / sulla «×» del selettore (evidenziati).
    ws_add_hover: bool,
    ws_close_hover: bool,
    /// Puntatore sull'ingranaggio del selettore (impostazioni del workspace).
    ws_gear_hover: bool,
    /// Pulsante «–»/«×» dell'intestazione di un terminale sotto il puntatore.
    header_hover: Option<(PaneId, HeaderBtn)>,
    /// «×» della tab di un terminale (barra in alto) sotto il puntatore.
    tab_close_hover: Option<PaneId>,
    /// Mappa riga del popup → indice della tab (i segnaposto non compaiono).
    ws_picker_map: Vec<usize>,
    panes: HashMap<PaneId, PaneState>,
    next_id: u32,
    prefix: bool,
    /// Modificatori dell'ultimo evento di tastiera o mouse.
    mods: Mods,
    encoder: key::Encoder<'static>,
    status_msg: String,
    config: Config,
    keymap: Keymap,
    theme: &'static Theme,
    /// Pannello impostazioni aperto: riga selezionata.
    settings: Option<usize>,
    /// Scheda del pannello impostazioni (indice in `SETTINGS_PAGES`).
    settings_page: usize,
    /// Scheda «SSH» delle impostazioni (src/control/app/ssh_settings.rs).
    general_ui: general_settings::GeneralUi,
    ssh_ui: ssh_settings::SshUi,
    /// Pannello delle impostazioni del workspace (src/control/app/ws_settings.rs).
    ws_ui: ws_settings::WsUi,
    sql_ui: sql_settings::SqlUi,
    fonts: Vec<String>,
    /// Explorer a destra, editor di file e anteprima Markdown (src/boundary/ui/explorer).
    explorer: crate::boundary::ui::explorer::Explorer,
    /// Divisore fra pane in trascinamento (con il mouse catturato).
    divider_drag: Option<crate::entity::layout::Divider>,
    /// Pannello del browser di debug visibile a destra (finestra figlia, src/boundary/platform/win32/browser).
    browser_shown: bool,
    /// Trascinamento del divisore fra terminali e browser in corso.
    browser_drag: bool,
    /// Trascinamento del bordo destro della colonna di sinistra in corso.
    left_drag: bool,
    /// Mouse sopra il bordo destro della colonna di sinistra (evidenziato).
    left_edge_hover: bool,
    /// Barra consumo agenti: thread di lettura dei transcript (src/boundary/system/usage.rs).
    usage: usage::Monitor,
    /// Pannello consumo completo (Ctrl+B u, pulsante ◔): src/usage_panel.rs.
    usage_panel: crate::boundary::ui::usage_panel::Panel,
    /// Popover «$env» delle variabili degli agenti (src/boundary/ui/env_popover.rs, src/control/app/env_glue.rs).
    env: crate::boundary::ui::env_popover::Popover,
    /// Git: branch, file toccati, worktree (src/boundary/system/git.rs, src/control/app/git_glue.rs).
    git: git_glue::GitState,
    /// Sessioni degli agenti della cartella del workspace per la sezione SESSIONI
    /// (src/boundary/system/sessions.rs, src/control/app/sessions_glue.rs).
    sessions: crate::boundary::system::sessions::Lister,
    /// Aggiornamento automatico dell'albero dei file (src/boundary/system/fswatch.rs).
    fswatch: crate::boundary::system::fswatch::Monitor,
    /// Indici di ricerca, uno per workspace (src/control/app/index_glue.rs).
    idx: index_glue::IndexUi,
    /// Cerca file, doppio Shift (src/control/app/file_finder_glue.rs).
    ff: file_finder_glue::FileFinderUi,
    /// Cerca nei file (src/control/app/text_finder_glue.rs).
    tf: text_finder_glue::TextFinderUi,
    /// Ctrl+Click sui simboli nell'editor (src/control/app/symbol_glue.rs).
    sym: symbol_glue::SymbolUi,
    /// Avviso di nuova versione (src/boundary/system/update.rs).
    updater: crate::boundary::system::update::Checker,
    /// Coda degli invii dei file trascinati sui terminali SSH (src/control/app/drop_glue.rs).
    uploads: crate::boundary::system::upload::Uploader,
    /// Gruppi delle sessioni creati dall'utente, per cartella (`%APPDATA%\spritzer\sessions.json`,
    /// src/entity/session_groups.rs).
    session_groups: crate::entity::session_groups::SessionGroups,
    /// Nomi personalizzati dei pane (intestazione).
    names: HashMap<PaneId, String>,
    /// Rinomina in linea in corso.
    rename: Option<Rename>,
    /// Metà alta di una coppia surrogata UTF-16 arrivata con WM_CHAR (emoji, IME, pannello Win+.).
    high_surrogate: Option<u16>,
    /// Trascinamento di selezione in corso (src/control/app/selection.rs).
    selecting: Option<selection::SelDrag>,
    /// Tasto del mouse premuto su un programma con mouse reporting: (pane, bottone base)
    /// per inoltrare il release e i movimenti.
    mouse_forward: Option<(PaneId, u32)>,
    /// Ricerca nel testo e nello scrollback (src/control/app/search.rs).
    search: Option<search::Search>,
    /// Pannello degli errori del browser di debug (src/control/app/browser_panel.rs).
    browser_errors: browser_panel::Panel,
    /// Conferma armata della riga "Collega Claude Code (hook attesa input)".
    hook_link_pending: Option<std::time::Instant>,
    /// Link sotto il puntatore (sottolineato e cliccabile con Ctrl+click).
    link_hover: Option<links::LinkHover>,
    /// Composizione IME in linea (src/control/app/ime.rs).
    ime: Option<ime::Composition>,
    /// Subagent di Claude Code sotto gli agenti e pannello di dettaglio (src/control/app/subagent_glue.rs).
    subs: subagent_glue::SubState,
    /// Caricamento di file su un pane SSH (src/control/app/ssh_upload.rs).
    ssh_upload: ssh_upload::UploadState,
    /// Tooltip dei pulsanti (src/control/app/tooltip.rs).
    tip: tooltip::Tip,
    /// Finestre con un documento staccato (src/control/app/dock_glue.rs).
    dock: dock_glue::Dock,
    /// Periodo corrente del timer di auto-refresh delle sessioni SQL (`None` = fermo).
    sql_mon_ms: Option<u32>,
}

impl Handler for App {
    fn shutdown(&mut self) {
        // Prima si sbloccano i lettori, poi si chiudono i pane (processi e pseudo console) e le
        // sessioni di monitoraggio SQL, infine il job (con l'App).
        self.inbox.close();
        self.panes.clear();
        crate::boundary::system::sql::sessions::close_all();
    }

    fn handle(&mut self, ev: Event) -> Reply {
        // Eventi delle finestre con un documento staccato (src/control/app/dock_glue.rs).
        if let Some(r) = self.dock_route(&ev) {
            return r;
        }
        // Eventi che possono cambiare i documenti staccati: si ridisegnano anche quelli.
        let touch_docs = matches!(
            ev,
            Event::Wake(Wake::Sql | Wake::Api | Wake::Assets | Wake::Files)
                | Event::Timer(FS_TIMER)
                | Event::KeyDown { .. }
                | Event::Char { .. }
                | Event::MouseDown { .. }
                | Event::MouseUp { .. }
                | Event::Launch(_)
        );
        let reply = self.handle_main(ev);
        self.dock_sync();
        if touch_docs {
            self.dock_invalidate();
        }
        reply
    }
}

impl App {
    fn handle_main(&mut self, ev: Event) -> Reply {
        match &ev {
            Event::KeyDown { mods, .. }
            | Event::KeyUp { mods, .. }
            | Event::MouseDown { mods, .. }
            | Event::MouseUp { mods, .. }
            | Event::MouseMove { mods, .. }
            | Event::Wheel { mods, .. }
            | Event::HWheel { mods, .. } => self.mods = *mods,
            _ => {}
        }
        if matches!(ev, Event::MouseDown { double: false, .. }) {
            self.win.take_focus();
        }
        match ev {
            Event::Wake(Wake::Pty) => self.drain_inbox(),
            Event::Wake(Wake::Browser) => {
                // Pulsante della barra del browser sotto il mouse: tooltip.
                self.tooltip_browser();
                // Il browser si è aperto/chiuso: i terminali si stringono o si allargano.
                if browser::is_open() != self.browser_shown {
                    self.browser_shown = browser::is_open();
                    self.relayout();
                }
                // "Invia all'agente" premuto nella pagina: incolla nel pane attivo.
                if let Some(text) = browser::take_forward() {
                    self.paste_text(&text);
                    let name = self.pane_name(self.tabs[self.active].layout.focus);
                    self.status_msg = crate::entity::i18n::fill("note del browser incollate in «{}»: premi Invio per mandarle", &[&name]);
                }
                self.invalidate();
            }
            Event::Wake(Wake::Usage) => {
                self.refresh_subagents();
                self.invalidate();
            }
            // Immagine o diagramma dell'anteprima Markdown pronto: si ridisegna (e reimpagina).
            Event::Wake(Wake::Assets) => self.invalidate(),
            Event::Wake(Wake::Api) => {
                self.explorer.on_api_reply();
                self.invalidate();
            }
            Event::Wake(Wake::Sql) => {
                self.explorer.on_sql_results();
                self.sql_tests_arrived();
                self.invalidate();
            }
            Event::Wake(Wake::Files) => {
                self.explorer.on_files_done();
                self.relayout();
            }
            Event::Wake(w @ (Wake::Index | Wake::Search)) => self.finders_wake(w),
            Event::Wake(Wake::Git) => self.on_git(false),
            Event::Wake(Wake::GitRemovals) => self.on_git(true),
            Event::Wake(Wake::Sessions) => self.on_sessions(),
            // File cambiati sul disco: si raggruppano le notifiche per FS_DELAY_MS.
            Event::Wake(Wake::Update) | Event::Wake(Wake::Upload) => self.invalidate(),
            Event::DropFiles { x, y, paths } => {
                let (x, y) = self.dip(x, y);
                self.on_drop(x, y, paths);
            }
            Event::Wake(Wake::Fs) => self.win.set_timer(FS_TIMER, FS_DELAY_MS),
            Event::Timer(FS_TIMER) => {
                self.win.kill_timer(FS_TIMER);
                self.index_fs_tick();
                if self.explorer.inline_busy() {
                    // Riga di creazione/rinomina aperta: si riprova più tardi.
                    self.win.set_timer(FS_TIMER, FS_DELAY_MS * 2);
                } else if self.explorer.on_fs_change(&self.fswatch.take()) {
                    self.invalidate();
                }
            }
            Event::Timer(FRAME_TIMER) => {
                self.win.kill_timer(FRAME_TIMER);
                self.invalidate();
            }
            Event::Timer(TIMER_PROMPT) => self.on_prompt_timer(),
            Event::Timer(SESSION_MON_TIMER) => {
                if self.explorer.on_sql_sessions_tick() {
                    self.invalidate();
                }
            }
            Event::Timer(ssh_upload::TICK_TIMER) => self.upload_tick(),
            Event::Timer(selection::SEL_TIMER) => self.selection_tick(),
            Event::Timer(tooltip::TIP_TIMER) => self.tooltip_timer(),
            Event::Timer(file_finder_glue::TEXT_TIMER) => self.ff_text_timer(),
            Event::Timer(_) => return Reply::Default,
            Event::Hook { pane, sig } => self.on_hook(pane, sig),
            Event::Launch(json) => self.on_launch(&json),
            Event::Paint => self.paint(),
            Event::Resize { w, h } => {
                self.tooltip_hide(false);
                self.renderer.resize(w, h);
                self.relayout();
            }
            Event::DpiChanged(dpi) => {
                self.tooltip_hide(false);
                let _ = self.renderer.set_dpi(dpi);
                self.relayout();
            }
            // Con l'editor attivo la tastiera resta all'editor (es. tornando con Alt+Tab).
            Event::Focus(true) if !self.prefix && self.explorer.focus_editor() => {
                self.explorer.caret_lost();
                self.sql_focus_back();
            }
            Event::Focus(gained) => {
                if gained {
                    self.explorer.caret_lost();
                    self.sql_focus_back();
                }
                if !gained {
                    self.menu = None;
                    self.launcher = None;
                    self.finders_close_all();
                    self.tooltip_hide(false);
                }
                if let Some(p) = self.focused() {
                    p.focus_event(gained);
                }
                self.invalidate();
            }
            // IME: composizione disegnata in linea sul cursore del pane (src/control/app/ime.rs);
            // i candidati restano nella finestra dell'IME, posizionata su `update_ime_pos`. Solo
            // quando l'input va al terminale; altrimenti comportamento predefinito (l'editor ha
            // il proprio caret di sistema).
            Event::ImeStart | Event::ImeComposition(_) | Event::ImeEnd | Event::ImeChar(_) if !self.ime_target() => return Reply::Default,
            Event::ImeStart => self.ime_start(),
            Event::ImeComposition(u) => self.ime_update(u),
            Event::ImeEnd => self.ime_end(),
            Event::ImeChar(unit) => self.ime_char(unit),
            Event::KeyDown { key, .. } => {
                self.tooltip_hide(true);
                // Ctrl premuto: il nome di tabella sotto il mouse nell'editor SQL diventa un link.
                if key == crate::entity::keys::VK_CONTROL && self.explorer.ctrl_changed() {
                    self.invalidate();
                }
                // Ctrl premuto: anche i simboli sotto il mouse diventano link (src/control/app/symbol_glue.rs).
                if key == crate::entity::keys::VK_CONTROL && self.finders_ctrl_down() {
                    self.invalidate();
                }
                self.on_key_down(key);
            }
            // Solo Ctrl interessa; il resto va al sistema (Alt per il menu, F10).
            Event::KeyUp { key, .. } => {
                if key == crate::entity::keys::VK_CONTROL && self.explorer.ctrl_changed() {
                    self.invalidate();
                }
                // Doppio Shift (Cerca file) e Ctrl rilasciato sui simboli (src/control/app/finder_hooks.rs).
                if self.finders_key_up(key) {
                    self.invalidate();
                }
                return Reply::Default;
            }
            Event::Char { unit, sys } => self.on_char(unit, sys),
            Event::MouseMove { x, y, .. } => {
                let (x, y) = self.dip(x, y);
                if self.selecting.is_some() {
                    // Selezione col mouse nei pane (src/control/app/selection.rs).
                    self.selection_move(x, y);
                } else if self.mouse_forward.is_some() {
                    // Mouse inoltrato ai programmi con mouse reporting.
                    self.forward_move(x, y);
                } else {
                    self.on_mouse_move(x, y);
                }
                // Tooltip del pulsante sotto il mouse (src/control/app/tooltip.rs).
                self.tooltip_move(x, y);
            }
            Event::MouseUp { button, x, y, .. } => {
                let (x, y) = self.dip(x, y);
                self.on_mouse_up(button, x, y);
            }
            Event::CaptureLost => {
                if self.selecting.is_some() {
                    self.selection_cancel();
                } else if self.left_drag {
                    self.left_drag_end();
                } else if self.browser_drag {
                    self.browser_drag = false;
                    let _ = self.config.save();
                    self.relayout();
                } else if self.divider_drag.is_some() {
                    // Capture perso (Alt+Tab, popup...): chiude il drag tenendo il ratio corrente.
                    self.divider_drag = None;
                    self.relayout();
                    self.save();
                } else if self.explorer.take_dragged().is_some() {
                    self.invalidate();
                }
            }
            Event::Wheel { delta, x, y, .. } => {
                self.tooltip_hide(true);
                let (x, y) = self.dip(x, y);
                self.on_wheel(delta, x, y);
            }
            Event::HWheel { delta, x, y, .. } => {
                // Solo l'explorer scorre di lato; menu, pannelli e terminali la ignorano.
                if self.menu.is_none()
                    && self.launcher.is_none()
                    && self.settings.is_none()
                    && !self.usage_panel.is_open()
                    && !self.env.open
                    && !self.browser_errors.is_open()
                    && !self.subs.panel.is_open()
                {
                    let (x, y) = self.dip(x, y);
                    if self.explorer.hwheel(x, y, delta) {
                        self.invalidate();
                    }
                }
            }
            Event::MouseLeave => {
                self.tooltip_leave();
                if self.explorer.mouse_leave() {
                    self.invalidate();
                }
                if self.header_hover.take().is_some() | self.tab_close_hover.take().is_some() {
                    self.invalidate();
                }
                if self.link_hover.take().is_some() {
                    self.invalidate();
                }
            }
            Event::MouseDown { button, x, y, double, .. } => {
                self.tooltip_hide(true);
                let (x, y) = self.dip(x, y);
                self.on_mouse_down(button, x, y, double);
            }
            Event::QueryCursor { x, y } => {
                let (x, y) = self.dip(x, y);
                return Reply::Cursor(self.cursor_at(x, y));
            }
            Event::Close => {
                if self.confirm_close() && self.explorer.confirm_quit() {
                    // Chiudere la finestra termina shell e agenti; il layout resta in layout.json.
                    self.save();
                    crate::boundary::system::sql::sessions::close_all();
                    self.win.quit();
                }
            }
            // Spostamento della finestra principale: comportamento del sistema (le zone di
            // rilascio valgono per le finestre staccate, dock_glue.rs).
            Event::MoveStart | Event::Moving { .. } | Event::MoveEnd { .. } => return Reply::Default,
        }
        self.sync_sql_sessions_timer();
        Reply::Handled
    }
}

impl App {
    fn sync_sql_sessions_timer(&mut self) {
        let want = self.explorer.sql_sessions_poll_ms();
        if want != self.sql_mon_ms {
            self.sql_mon_ms = want;
            match want {
                Some(ms) => self.win.set_timer(SESSION_MON_TIMER, ms),
                None => self.win.kill_timer(SESSION_MON_TIMER),
            }
        }
    }

    /// Scarta i caratteri che la piattaforma ha generato per il tasto appena gestito (es. 0x02
    /// di Ctrl+B), così non arrivano anche alla shell.
    fn eat_char(&self) {
        self.win.discard_pending_chars();
    }

    fn invalidate(&self) {
        self.win.invalidate();
    }

    /// Pixel fisici dell'area client → DIP.
    fn dip(&self, x: i32, y: i32) -> (f32, f32) {
        let s = 96.0 / self.renderer.dpi;
        (x as f32 * s, y as f32 * s)
    }

    /// Dimensione dell'area client in DIP.
    fn client_dip(&self) -> (f32, f32) {
        self.renderer.client_dip(self.win)
    }

    /// Larghezza della colonna di sinistra (etichetta WORKSPACE, selettore e albero): compressa
    /// resta una striscia con il pulsante »; nascosta o con l'explorer chiuso (☰) sparisce.
    fn sidebar_w(&self) -> f32 {
        if self.sidebar.hidden || !self.explorer.visible {
            0.0
        } else if self.sidebar.collapsed {
            workspace::SIDEBAR_COLLAPSED_W
        } else {
            workspace::clamp_left_w(self.config.sidebar_width, self.client_dip().0)
        }
    }

    /// Fascia trascinabile sul bordo destro della colonna di sinistra espansa (DIP); `None`
    /// se la colonna è compressa o nascosta.
    fn left_edge(&self) -> Option<Rect> {
        if self.sidebar.hidden || self.sidebar.collapsed || !self.explorer.visible {
            return None;
        }
        let sw = self.sidebar_w();
        let a = self.pane_area();
        Some(Rect::new(sw - 3.0, TAB_H, 6.0, (a.y + a.h - TAB_H).max(0.0)))
    }

    /// Larghezza della colonna di destra (agenti in alto, sezione git in fondo): come la sidebar.
    fn agents_w(&self) -> f32 {
        self.sidebar.agents_width()
    }

    fn pane_area(&self) -> Rect {
        let (w, h) = self.client_dip();
        let sw = self.sidebar_w();
        let aw = self.agents_w();
        let mut r = Rect::new(sw, TAB_H, (w - sw - aw).max(0.0), (h - STATUS_H - TAB_H).max(0.0));
        // Browser di debug a destra (prima della colonna agenti), con il suo divisore.
        if let Some(b) = self.browser_rect() {
            r.w = (b.x - BROWSER_GAP - r.x).max(0.0);
        }
        // Barra consumo agenti (src/boundary/system/usage.rs): striscia sopra la barra di stato.
        if self.usage_target().is_some() {
            r.h = (r.h - usage::BAR_H).max(0.0);
        }
        // Editor di file a sinistra, subito a destra dell'albero: stringe i terminali.
        let ed = self.explorer.editor_panel_w((w - sw - aw).max(0.0), self.free_w());
        r.x += ed;
        r.w = (r.w - ed).max(0.0);
        r
    }

    /// Larghezza libera fra le colonne (fino al browser di debug) quando nella pagina non c'è
    /// nessun terminale: la prende tutta un foglio SQL aperto.
    fn free_w(&self) -> Option<f32> {
        if self.tabs[self.active].layout.panes().iter().any(|p| self.panes.contains_key(p)) {
            return None;
        }
        let right = self.browser_rect().map_or(self.client_dip().0 - self.agents_w(), |b| b.x - BROWSER_GAP);
        Some((right - self.sidebar_w()).max(0.0))
    }

    /// Layout mostrato nella tab attiva: con il browser aperto si vede solo il terminale con il
    /// focus, affiancato al browser; gli altri restano come tab nella barra in alto.
    fn shown(&self) -> std::borrow::Cow<'_, Layout> {
        let l = &self.tabs[self.active].layout;
        if self.browser_shown && !l.zoomed {
            let mut solo = l.clone();
            solo.zoomed = true;
            std::borrow::Cow::Owned(solo)
        } else {
            std::borrow::Cow::Borrowed(l)
        }
    }

    /// Spazio del pannello browser (DIP), se è aperto: a destra, dalla barra delle tab alla
    /// barra di stato.
    fn browser_rect(&self) -> Option<Rect> {
        self.browser_shown.then(|| self.browser_slot())
    }

    /// Geometria del pannello browser (DIP), indipendente dal fatto che sia aperto.
    fn browser_slot(&self) -> Rect {
        let (w, h) = self.client_dip();
        // La colonna degli agenti, se visibile, resta sul bordo destro, a destra del browser.
        let right = (w - self.agents_w()).max(0.0);
        let avail = (right - self.sidebar_w()).max(0.0);
        let min_w = BROWSER_MIN_W.min(avail * 0.5);
        let bw = (avail * self.config.browser_width).clamp(min_w, (avail - BROWSER_MIN_W).max(min_w));
        Rect::new(right - bw, TAB_H, bw, (h - TAB_H - STATUS_H).max(0.0))
    }

    /// Fascia del divisore fra terminali e browser (DIP).
    fn browser_divider(&self) -> Option<Rect> {
        self.browser_rect().map(|b| Rect::new(b.x - BROWSER_GAP - 2.0, b.y, BROWSER_GAP + 4.0, b.h))
    }

    /// Posizione del pannello browser in pixel fisici, comunicata a src/boundary/platform/win32/browser a ogni layout.
    fn place_browser(&self) {
        let s = self.renderer.dpi / 96.0;
        let r = self.browser_slot();
        browser::set_bounds((r.x * s).round() as i32, (r.y * s).round() as i32, (r.w * s).round() as i32, (r.h * s).round() as i32);
        self.sync_browser_cutouts();
    }

    /// Aree dove l'app disegna sopra il browser (il browser è una finestra figlia e coprirebbe il
    /// disegno e i click): menu aperti, launcher; i pannelli modali (impostazioni, consumo,
    /// errori) velano tutta la finestra e nascondono il browser.
    fn sync_browser_cutouts(&self) {
        let Some(b) = self.browser_rect() else {
            browser::set_cutouts(Vec::new());
            return;
        };
        let mut cuts: Vec<Rect> = Vec::new();
        if self.settings.is_some() || self.usage_panel.is_open() || self.browser_errors.is_open() || self.subs.panel.is_open() {
            cuts.push(b);
        } else {
            // Solo il riquadro esatto: un margine scoprirebbe lo sfondo `base` della finestra sotto il
            // browser, una cornice scura attorno al menu.
            if let Some((m, _)) = &self.menu {
                cuts.extend(m.rects());
            }
            if let Some(l) = &self.launcher {
                cuts.push(l.rect(self.client_dip()));
            }
            self.finders_cutouts(&mut cuts);
            if let Some(p) = &self.ws_picker {
                cuts.push(p.rect());
            }
            if self.env.open {
                cuts.push(self.env_layout().rect);
            }
            if let Some((r, _)) = &self.tip.shown {
                cuts.push(*r);
            }
        }
        let s = self.renderer.dpi / 96.0;
        let px = |v: f32| (v * s).round() as i32;
        browser::set_cutouts(
            cuts.into_iter()
                .filter(|r| r.x < b.x + b.w && r.x + r.w > b.x && r.y < b.y + b.h && r.y + r.h > b.y)
                .map(|r| (px(r.x), px(r.y), px(r.w), px(r.h)))
                .collect(),
        );
    }

    /// Pane con il focus da osservare nella barra consumo: None se la barra è spenta
    /// o se nel pane non gira Claude Code / Codex.
    fn usage_target(&self) -> Option<usage::Target> {
        if !self.config.usage_bar {
            return None;
        }
        let id = self.tabs[self.active].layout.focus;
        let p = self.panes.get(&id)?;
        let agent = usage::detect(p.app(), &p.vt.title)?;
        let pane_session = crate::boundary::cli::statusline::pane_session_file(&self.win.id().to_string(), &id.0.to_string());
        let pid = match &p.pty {
            PaneIo::Pty(pty) => Some(pty.pid),
            PaneIo::Sandbox(_) => None,
        };
        Some(usage::Target { agent, cwd: p.cwd.clone(), pane_session, pid })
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
            .flat_map(|(t, tab)| tab.all_panes().into_iter().filter(is_agent).map(move |p| (t, p)))
            .collect()
    }

    /// Tab della barra superiore: i terminali del workspace attivo, in ordine di layout. Il
    /// workspace si sceglie solo dalla sidebar a sinistra.
    fn tab_panes(&self) -> Vec<PaneId> {
        self.tabs[self.active].all_panes().into_iter().filter(|id| self.panes.contains_key(id)).collect()
    }

    /// Etichetta della tab di un terminale (nome dell'intestazione, accorciato).
    fn tab_label(&self, id: PaneId) -> String {
        let name = self.pane_name(id);
        if name.chars().count() > TAB_NAME_MAX {
            format!("{}…", name.chars().take(TAB_NAME_MAX - 1).collect::<String>())
        } else {
            name
        }
    }

    /// Barra delle tab: le tab non vanno oltre il bordo destro (con il browser aperto il bordo
    /// del terminale, altrimenti i pulsanti ◔ ☰ ⚙); quelle che non ci stanno si scelgono dal menu «».
    fn tab_bar(&self) -> TabBar {
        let x0 = self.sidebar_w() + 6.0;
        let right = if self.browser_shown {
            let a = self.pane_area();
            a.x + a.w
        } else {
            // A sinistra del pulsante «$env».
            self.env_button_rect().x - 4.0
        };
        let avail = (right - x0 - PLUS_W - MENU_W).max(0.0);
        let panes = self.tab_panes();
        let focus = self.tabs[self.active].layout.focus;
        let labels: Vec<String> = panes.iter().map(|id| self.tab_label(*id)).collect();
        // Pallino di stato, segno del terminale (`icons::terminal_glyph`), nome e «×».
        let widths: Vec<f32> = labels.iter().map(|l| (48.0 + TAB_CLOSE_W + l.chars().count() as f32 * 7.0).min(avail.max(40.0))).collect();
        let active = panes.iter().position(|p| *p == focus).unwrap_or(0);
        let (shown, overflow) = workspace::fit_tabs(&widths, active, avail, TAB_GAP, MORE_W);
        let mut x = x0;
        let mut tabs = Vec::new();
        for i in shown.iter().copied() {
            let w = widths[i].min((avail - (x - x0) - if overflow { MORE_W } else { 0.0 }).max(40.0));
            tabs.push((panes[i], labels[i].clone(), Rect::new(x, 4.0, w, TAB_H - 4.0)));
            x += w + TAB_GAP;
        }
        let more = overflow.then(|| {
            let r = Rect::new(x, 4.0, MORE_W - TAB_GAP, TAB_H - 4.0);
            x += MORE_W;
            (r, panes.len() - shown.len())
        });
        TabBar { tabs, more, end: x - TAB_GAP }
    }

    /// Tab della barra in alto sotto il punto: (terminale, sulla sua «×»).
    fn tab_item_at(&self, x: f32, y: f32) -> Option<(PaneId, bool)> {
        if y >= TAB_H || self.settings.is_some() {
            return None;
        }
        let bar = self.tab_bar();
        let (id, _, r) = bar.tabs.iter().find(|(_, _, r)| r.contains(x, y))?;
        Some((*id, tab_close_rect(*r).contains(x, y)))
    }

    /// Pulsante «–»/«×» nell'intestazione di un terminale sotto il punto.
    fn header_button_at(&self, x: f32, y: f32) -> Option<(PaneId, HeaderBtn)> {
        self.shown()
            .rects(self.pane_area(), GAP)
            .into_iter()
            .filter(|(id, _)| self.panes.contains_key(id))
            .find_map(|(id, r)| {
                if header::restart_at(r, x, y) && self.env_pane_outdated(id) {
                    return Some((id, HeaderBtn::Restart));
                }
                header::button_at(r, x, y).map(|b| (id, b))
            })
    }

    /// Etichette delle piccole tab del riquadro dei terminali in background (accorciate) e i
    /// terminali corrispondenti.
    fn deck_labels(&self) -> (Vec<PaneId>, Vec<String>) {
        let ids: Vec<PaneId> = self.tabs[self.active].deck_tabs().into_iter().filter(|id| self.panes.contains_key(id)).collect();
        let labels = ids
            .iter()
            .map(|id| {
                let n = self.pane_name(*id);
                if n.chars().count() > DECK_NAME_MAX { format!("{}…", n.chars().take(DECK_NAME_MAX - 1).collect::<String>()) } else { n }
            })
            .collect();
        (ids, labels)
    }

    /// Piccola tab del riquadro dei terminali in background sotto il punto.
    fn deck_tab_at(&self, x: f32, y: f32) -> Option<PaneId> {
        let deck = self.tabs[self.active].deck?;
        let (_, r) = self.shown().rects(self.pane_area(), GAP).into_iter().find(|(id, _)| *id == deck)?;
        if !header::header_rect(r).contains(x, y) {
            return None;
        }
        let (ids, labels) = self.deck_labels();
        header::deck_tab_at(r, &labels, x, y).and_then(|i| ids.get(i).copied())
    }

    /// Menu con tutti i terminali del workspace attivo (pulsante «» della barra delle tab).
    fn tabs_menu(&mut self, x: f32, y: f32) {
        let focus = self.tabs[self.active].layout.focus;
        let panes = self.tab_panes();
        let items = panes
            .iter()
            .enumerate()
            .map(|(i, id)| {
                let it = MenuItem::new(i as u32 + 1, &self.tab_label(*id));
                if *id == focus { it.shortcut("attivo") } else { it }
            })
            .collect();
        self.open_menu(Menu { items }, MenuCtx::Tabs(panes), x, y);
    }

    /// Apre/chiude il popup di scelta del workspace (`Ctrl+B w` o pulsante nella barra):
    /// le righe sono quelle della vecchia sidebar (pallino, nome, cartella, shell e branch).
    fn toggle_ws_picker(&mut self) {
        if self.ws_picker.is_some() {
            self.ws_picker = None;
            self.invalidate();
            return;
        }
        let (rows, map) = self.ws_rows();
        self.ws_picker_map = map;
        let active = self.ws_picker_map.iter().position(|i| *i == self.active).unwrap_or(0);
        let mut p = workspace::WsPicker::new(rows, active);
        let (w, h) = self.client_dip();
        p.open_at(6.0, TAB_H + WS_LABEL_H + WS_SEL_H + 2.0, (w, h - STATUS_H));
        self.ws_picker = Some(p);
        self.invalidate();
    }

    /// Rettangolo del selettore del workspace (in cima alla colonna sinistra; vuoto se la
    /// colonna non c'è).
    fn ws_selector_rect(&self) -> Rect {
        let w = self.sidebar_w();
        if w > 0.0 && !self.sidebar.collapsed { Rect::new(0.0, TAB_H + WS_LABEL_H, w, WS_SEL_H) } else { Rect::new(0.0, 0.0, 0.0, 0.0) }
    }

    /// Riga «WORKSPACE» con il pulsante «/» (in cima alla colonna sinistra; in compressa resta
    /// la sola striscia col pulsante »).
    fn ws_label_rect(&self) -> Rect {
        let w = self.sidebar_w();
        if w > 0.0 { Rect::new(0.0, TAB_H, w, WS_LABEL_H) } else { Rect::new(0.0, 0.0, 0.0, 0.0) }
    }

    /// Riquadro con la lettera del workspace attivo nella striscia compressa (vuoto se la
    /// colonna non è compressa).
    fn ws_letter_rect(&self) -> Rect {
        let w = self.sidebar_w();
        if w > 0.0 && self.sidebar.collapsed && !self.empty_state() {
            Rect::new((w - 28.0) / 2.0, TAB_H + WS_LABEL_H + 8.0, 28.0, 28.0)
        } else {
            Rect::new(0.0, 0.0, 0.0, 0.0)
        }
    }

    /// Zona del pulsante «/» nella riga WORKSPACE (a destra) o dell'intera striscia compressa.
    fn ws_toggle_at(&self, x: f32, y: f32) -> bool {
        let r = self.ws_label_rect();
        if r.w <= 0.0 || !r.contains(x, y) {
            return false;
        }
        self.sidebar.collapsed || x >= r.x + r.w - 30.0
    }

    /// Pulsante «+» nella riga WORKSPACE, a sinistra del «/»: nuovo workspace.
    fn ws_add_at(&self, x: f32, y: f32) -> bool {
        let r = self.ws_label_rect();
        r.w > 0.0 && !self.sidebar.collapsed && r.contains(x, y) && x >= r.x + r.w - 30.0 - WS_BTN_W && x < r.x + r.w - 30.0
    }

    /// «×» a destra del selettore: chiude il workspace attivo (non c'è con la schermata vuota).
    fn ws_close_at(&self, x: f32, y: f32) -> bool {
        let r = self.ws_selector_rect();
        r.w > 0.0 && r.contains(x, y) && x >= r.x + r.w - WS_BTN_W - 4.0 && self.tabs[self.active].keep(|id| self.panes.contains_key(&id))
    }

    /// Ingranaggio del selettore, a sinistra della «×»: impostazioni del workspace attivo (vuoto
    /// con la schermata vuota).
    fn ws_gear_rect(&self) -> Rect {
        let r = self.ws_selector_rect();
        if r.w <= 0.0 || self.empty_state() {
            return Rect::new(0.0, 0.0, 0.0, 0.0);
        }
        Rect::new(r.x + r.w - 2.0 * WS_BTN_W - 4.0, r.y, WS_BTN_W, r.h)
    }

    fn ws_gear_at(&self, x: f32, y: f32) -> bool {
        let g = self.ws_gear_rect();
        g.w > 0.0 && g.contains(x, y)
    }

    /// Righe della scelta workspace, come nella vecchia sidebar: (righe, mappa riga → tab).
    fn ws_rows(&self) -> (Vec<workspace::WsRow>, Vec<usize>) {
        let t = self.theme;
        let home = workspace::home();
        let mut map = Vec::new();
        let rows = self
            .tabs
            .iter()
            .enumerate()
            .filter(|(_, tab)| tab.keep(|id| self.panes.contains_key(&id)))
            .map(|(i, tab)| {
                map.push(i);
                let ids: Vec<PaneId> = tab.all_panes().into_iter().filter(|id| self.panes.contains_key(id)).collect();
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
        (rows, map)
    }

    /// Esito di un evento sul popup workspace.
    fn picker_event(&mut self, ev: workspace::PickerEvent) {
        match ev {
            workspace::PickerEvent::None => self.invalidate(),
            workspace::PickerEvent::Close => {
                self.ws_picker = None;
                self.invalidate();
            }
            workspace::PickerEvent::Choose(i) => {
                self.ws_picker = None;
                if let Some(t) = self.ws_picker_map.get(i).copied() {
                    self.switch_tab(t);
                    self.reveal_workspace_tree();
                    self.save();
                }
            }
            workspace::PickerEvent::Settings(i) => {
                self.ws_picker = None;
                if let Some(t) = self.ws_picker_map.get(i).copied() {
                    self.open_ws_settings(t);
                }
            }
            workspace::PickerEvent::CloseWs(i) => {
                self.ws_picker = None;
                if let Some(t) = self.ws_picker_map.get(i).copied() {
                    self.close_workspace(t);
                }
                self.invalidate();
            }
        }
    }

    /// Alla scelta di un workspace l'albero dei suoi file deve vedersi subito: explorer acceso e
    /// colonna di sinistra visibile e non compressa (la radice segue il workspace nel `paint`).
    fn reveal_workspace_tree(&mut self) {
        if !self.explorer.visible {
            self.toggle_explorer();
        }
        self.sidebar.hidden = false;
        self.sidebar.collapsed = false;
        self.relayout();
    }

    /// Mostra/nasconde l'explorer (Ctrl+B e, pulsante ☰ nella barra delle tab).
    fn toggle_explorer(&mut self) {
        self.explorer.toggle();
        self.config.explorer = self.explorer.visible;
        let _ = self.config.save();
        self.relayout();
    }

    /// Alla chiusura: se qualche agente sta ancora lavorando chiede conferma con un popup nel
    /// tema dell'app. true = si può chiudere.
    fn confirm_close(&self) -> bool {
        let ids: Vec<PaneId> = self.panes.keys().copied().collect();
        self.confirm_busy(&ids, "Chiudere spritzer?", "Chiudi", |what| {
            crate::entity::i18n::fill("{}\n\nChiudere spritzer comunque? Le shell e gli agenti verranno chiusi.", &[what])
        })
    }

    // ---------- intestazione dei pane ----------

    /// Pane la cui intestazione contiene il punto (DIP).
    fn header_at(&self, x: f32, y: f32) -> Option<PaneId> {
        self.shown()
            .rects(self.pane_area(), GAP)
            .into_iter()
            .filter(|(id, _)| self.panes.contains_key(id))
            .find(|(_, r)| header::header_rect(*r).contains(x, y))
            .map(|(id, _)| id)
    }

    // ---------- menu a comparsa ----------

    /// Apre un menu con l'angolo in (x, y) DIP; la scelta arriva da `menu_event`.
    fn open_menu(&mut self, menu: Menu, ctx: MenuCtx, x: f32, y: f32) {
        let r = &self.renderer;
        let open = OpenMenu::open(menu, x, y, r.client_dip(self.win), &|s| r.ui_text_width(s));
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
                Some(MenuCmd::ForwardNotes) => self.forward_notes(),
                Some(MenuCmd::BrowserErrors) => {
                    self.browser_errors.toggle();
                }
                Some(MenuCmd::Background) => self.background_pane(self.tabs[self.active].layout.focus),
                Some(MenuCmd::ShowDeck) => self.open_deck(),
                Some(MenuCmd::Close) => self.close_focused(),
                None => {}
            },
            MenuCtx::TabItem(pane) => {
                if self.tabs[self.active].contains(pane) {
                    match header::tab_cmd_from_id(id) {
                        Some(TabCmd::Replace) => self.swap_pane(pane),
                        Some(TabCmd::Show) => self.show_pane(pane),
                        Some(TabCmd::Background) => self.background_pane(pane),
                        Some(TabCmd::Close) => self.close_pane(pane),
                        None => {}
                    }
                }
            }
            MenuCtx::Plus(at) => match workspace::plus_choice(id, &self.remote_launchables()) {
                Some(workspace::MenuChoice::Shell(p)) => self.new_shell(p),
                Some(workspace::MenuChoice::PickWorkspace) => self.toggle_ws_picker(),
                Some(workspace::MenuChoice::NewWorktree) => self.new_worktree(at),
                Some(workspace::MenuChoice::OpenWorktree(i)) => self.open_worktree(i, at),
                Some(workspace::MenuChoice::Workspace) => self.ask_new_workspace(),
                None => {}
            },
            MenuCtx::Program { folder } => {
                if let Some(p) = workspace::program_choice(id, &self.remote_launchables()) {
                    self.new_workspace(folder, p);
                    self.tag_new_workspace();
                }
            }
            MenuCtx::Tabs(panes) => {
                if let Some(pane) = (id as usize).checked_sub(1).and_then(|i| panes.get(i)).copied()
                    && self.tabs[self.active].contains(pane)
                {
                    self.set_focus(pane);
                    self.save();
                }
            }
            MenuCtx::Tools => self.tools_menu_action(id),
            MenuCtx::Explorer(target) => self.explorer.menu_action(&target, id, self.theme),
            MenuCtx::Session(s) => self.session_menu_action(&s, id),
            MenuCtx::SessionGroup(name) => self.session_group_menu_action(&name, id),
            MenuCtx::ApiForm => {
                self.explorer.form_menu(id);
                self.record_encoding_choice();
                self.relayout();
            }
            MenuCtx::ConnForm => self.conn_menu_chosen(id),
            MenuCtx::EnvProfile => self.env_profile_action(id),
        }
        self.invalidate();
    }

    /// Click sinistro con il menu aperto: lo gestisce il menu (fuori = chiude).
    fn menu_click(&mut self, x: f32, y: f32) {
        let Some((m, _)) = self.menu.as_mut() else { return };
        let ev = m.click(x, y);
        self.menu_event(ev);
    }

    fn focused(&self) -> Option<&PaneState> {
        self.panes.get(&self.tabs[self.active].layout.focus)
    }

    fn focused_mut(&mut self) -> Option<&mut PaneState> {
        self.panes.get_mut(&self.tabs[self.active].layout.focus)
    }

    // ---------- avvio e persistenza ----------

    /// Nessun workspace (né terminali): la finestra resta aperta vuota (schermata vuota). Un
    /// workspace senza terminali non è la schermata vuota.
    fn empty_state(&self) -> bool {
        !self.tabs.iter().any(|t| t.keep(|id| self.panes.contains_key(&id)))
    }

    /// Il workspace attivo esiste ma non ha terminali vivi.
    fn active_without_terminals(&self) -> bool {
        let tab = &self.tabs[self.active];
        tab.is_real() && !tab.has_live(|id| self.panes.contains_key(&id))
    }

    /// Tab segnaposto per la schermata vuota: nessun processo, layout con un id senza pane.
    fn new_placeholder(&mut self) {
        self.tabs.clear();
        self.active = 0;
        let id = self.alloc_id();
        self.tabs.push(Tab::new(String::new(), Layout::new(id), String::new()));
    }

    /// Ricrea workspace e layout da `layout.json`, con un processo nuovo in ogni pane.
    fn restore(&mut self) -> bool {
        let Some(saved) = persist::path().and_then(|p| persist::load_from(&p)) else { return false };
        let home = workspace::home();
        let usable = |c: &str| !c.is_empty() && std::path::Path::new(c).is_dir();
        // Prima tutti gli id, così i pane nuovi non collidono con quelli salvati.
        for tab in &saved.tabs {
            for id in tab.all_panes() {
                self.next_id = self.next_id.max(id.0 + 1);
            }
        }
        let mut restored = Vec::new();
        for mut tab in saved.tabs {
            for id in tab.all_panes() {
                // Foglia senza terminale salvato: workspace vuoto (o segnaposto), nessun processo.
                let Some(pane) = saved.panes.get(&id.0.to_string()).cloned() else { continue };
                let cwd = [pane.cwd.as_str(), tab.cwd.as_str()].into_iter().find(|c| usable(c)).unwrap_or(&home).to_string();
                if let Err(e) = self.spawn_pane(id, &cwd, pane.program) {
                    self.status_msg = crate::entity::i18n::fill("riapertura: {}", &[&e]);
                }
            }
            // Via i terminali non ripartiti; il workspace resta se è vero, anche senza terminali.
            let placeholder = self.alloc_id();
            if tab.settle_restored(|id| self.panes.contains_key(&id), placeholder) {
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
        let keep: Vec<usize> = self
            .tabs
            .iter()
            .enumerate()
            .filter(|(_, t)| t.keep(|id| self.panes.contains_key(&id)))
            .map(|(i, _)| i)
            .collect();
        let tabs: Vec<Tab> = keep.iter().map(|i| self.tabs[*i].clone()).collect();
        let active = keep.iter().position(|i| *i == self.active).unwrap_or(0);
        let saved = Saved {
            v: persist::VERSION,
            tabs,
            active,
            sidebar: !self.sidebar.hidden,
            sidebar_ui: self.sidebar,
            panes: self
                .panes
                .iter()
                .map(|(id, p)| (id.0.to_string(), SavedPane { cwd: p.cwd.clone(), program: p.program.persisted() }))
                .collect(),
            names: self.names.iter().map(|(id, n)| (id.0.to_string(), n.clone())).collect(),
        };
        if let Err(e) = persist::save_to(&path, &saved) {
            self.status_msg = crate::entity::i18n::fill("salvataggio layout: {}", &[&e.to_string()]);
        }
    }

    // ---------- pane ----------

    /// Toglie la tab `t` (i suoi terminali devono essere già chiusi): chiude i file se era
    /// l'attiva, propone la rimozione del worktree, sistema l'indice attivo; se non resta nessun
    /// workspace la finestra resta aperta, vuota (segnaposto senza pane).
    fn drop_workspace(&mut self, t: usize) {
        let was_active = t == self.active;
        let closed = self.tabs.remove(t);
        if was_active {
            self.explorer.close_documents();
        }
        self.workspace_closed(&closed);
        if !self.tabs.iter().any(|tab| tab.keep(|id| self.panes.contains_key(&id))) {
            self.new_placeholder();
        } else if self.active >= self.tabs.len() || self.active > t {
            self.active = self.active.saturating_sub(1).min(self.tabs.len() - 1);
        }
        if was_active {
            self.restore_workspace_doc();
            if let Some(p) = self.focused() {
                p.focus_event(true);
            }
            for id in self.tabs[self.active].layout.panes() {
                if let Some(p) = self.panes.get_mut(&id) {
                    p.vt.refresh();
                }
            }
        }
    }

    /// Chiude il workspace `t` con tutti i suoi terminali (× nella scelta workspace o nel
    /// selettore, Ctrl+B &). Se un agente al suo interno sta lavorando chiede conferma; se è il
    /// workspace attivo prima salva o scarta i file modificati.
    fn close_workspace(&mut self, t: usize) {
        let Some(tab) = self.tabs.get(t) else { return };
        if !tab.keep(|id| self.panes.contains_key(&id)) {
            return;
        }
        let ids = tab.all_panes();
        let name = tab.name.clone();
        let ok = self.confirm_busy(&ids, "Chiudere il workspace?", "Chiudi", |what| {
            crate::entity::i18n::fill("{}\n\nChiudere il workspace «{}» comunque? I suoi terminali verranno chiusi.", &[what, &name])
        });
        if !ok || (t == self.active && !self.explorer.confirm_all()) {
            return;
        }
        for id in ids {
            self.names.remove(&id);
            if self.rename.as_ref().is_some_and(|r| r.id == id) {
                self.rename = None;
            }
            // Il drop di PaneState termina il processo e chiude la pseudo console.
            self.panes.remove(&id);
        }
        self.drop_workspace(t);
        self.relayout();
        self.update_title();
        self.save();
    }

    /// Nuovo workspace: finestra di scelta della cartella, poi il workspace nasce subito, vuoto
    /// (il terminale si apre con il `+` della barra delle tab).
    fn ask_new_workspace(&mut self) {
        let start = Some(self.tabs[self.active].cwd.clone()).filter(|c| !c.is_empty()).unwrap_or_else(workspace::home);
        if let Some(folder) = self.win.pick_folder(crate::entity::i18n::tr("Nuovo workspace: scegli la cartella"), &start) {
            self.new_workspace(folder, None);
            self.tag_new_workspace();
            self.invalidate();
        }
    }

    // ---------- tab ----------

    /// Nuovo workspace nella cartella del pane attivo (Ctrl+B c).
    fn new_tab(&mut self) {
        let cwd = self.focused().map(|p| p.cwd.clone()).filter(|c| !c.is_empty()).unwrap_or_else(workspace::home);
        self.new_workspace(cwd, Some(Program::Shell));
    }

    /// Nuovo workspace in `cwd` con un terminale che avvia `program`, o senza terminali (`None`).
    fn new_workspace(&mut self, cwd: String, program: Option<Program>) {
        let id = self.alloc_id();
        let started = match program {
            Some(p) => self.spawn_pane(id, &cwd, p),
            None => Ok(()),
        };
        match started {
            Ok(()) => {
                self.tabs.retain(|t| t.keep(|id| self.panes.contains_key(&id)));
                let names: Vec<&str> = self.tabs.iter().map(|t| t.name.as_str()).collect();
                let name = workspace::default_name(&cwd, &names);
                self.tabs.push(Tab::new(name, Layout::new(id), cwd));
                self.switch_tab(self.tabs.len() - 1);
                self.reveal_workspace_tree();
                self.save();
            }
            Err(e) => self.status_msg = crate::entity::i18n::fill("nuovo workspace: {}", &[&e]),
        }
    }

    /// Launcher (`Ctrl+B Spazio`): programmi avviabili e template di config.toml.
    fn open_launcher(&mut self) {
        let mut entries = crate::boundary::system::programs::programs();
        entries.extend(crate::boundary::system::programs::templates_from(&self.config.templates));
        entries.extend(self.remote_launchables());
        self.menu = None;
        self.launcher = Some(Launcher::new(entries));
        self.invalidate();
    }

    /// Esito di un evento sul launcher: la voce scelta si apre come `+` (nuova shell nel workspace attivo).
    fn launcher_event(&mut self, ev: LauncherEvent) {
        match ev {
            LauncherEvent::None => {}
            LauncherEvent::Close => self.launcher = None,
            LauncherEvent::Launch(l) => {
                self.launcher = None;
                self.new_shell_at(l.program, l.cwd);
            }
        }
        self.invalidate();
    }

    /// Menu `▾` aperto sotto il punto (x, y) in DIP.
    fn plus_menu(&mut self, x: f32, y: f32) {
        let mut menu = workspace::plus_menu(&self.remote_launchables());
        menu.items.extend(self.worktree_menu_items());
        self.open_menu(menu, MenuCtx::Plus((x, y)), x, y);
    }

    /// Rende attivo il workspace `idx` (unico punto in cui cambia il workspace attivo da azione
    /// dell'utente). Le tab dei documenti aperte nell'explorer che non stanno nella cartella del
    /// nuovo workspace si chiudono (prima si chiede se salvare quelle modificate: annullando il
    /// cambio non avviene); il workspace che si lascia ricorda tutte le sue tab (con la vista e
    /// quella a vista) e quelle ricordate dal nuovo si riaprono. False se il cambio è annullato.
    fn switch_tab(&mut self, idx: usize) -> bool {
        if idx >= self.tabs.len() {
            return false;
        }
        self.explorer.release_keyboard();
        if idx != self.active {
            let docs = self.explorer.doc_set();
            let root = self.tabs[idx].cwd.clone();
            if !self.explorer.put_away_outside(std::path::Path::new(&root)) {
                return false;
            }
            if let Some(old) = self.tabs.get_mut(self.active) {
                old.remember_docs(docs);
            }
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
        self.restore_workspace_doc();
        self.relayout();
        self.update_title();
        true
    }

    /// Riapre nell'explorer le tab ricordate dal workspace attivo (quelle non già aperte e i cui
    /// file esistono ancora) e rimette a vista quella che lo era.
    fn restore_workspace_doc(&mut self) {
        // Codifica predefinita del workspace prima di riaprire i suoi documenti.
        self.apply_ws_encoding();
        let root = self.tabs[self.active].cwd.clone();
        let docs = self.tabs[self.active].take_docs();
        if !docs.is_empty() {
            self.explorer.restore_docs(&docs, std::path::Path::new(&root));
        }
    }

    fn close_tab(&mut self) {
        self.close_workspace(self.active);
    }

    /// Ricalcola la griglia di ogni pane visibile e la comunica alla sua pseudo console.
    fn relayout(&mut self) {
        let (cw, ch) = (self.renderer.cell_w, self.renderer.cell_h);
        let px = self.renderer.dpi / 96.0;
        let area = self.pane_area();
        let rects = self.shown().rects(area, GAP);
        for (id, rect) in rects {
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
        let sw = self.sidebar_w();
        let cols = crate::boundary::ui::explorer::Columns {
            left: sw,
            tree_w: if self.explorer.visible && !self.sidebar.collapsed && sw > 0.0 { sw } else { 0.0 },
            right: self.agents_w(),
            top: TAB_H,
            bottom: area.y + area.h,
            tree_top: TAB_H + WS_LABEL_H + WS_SEL_H,
            free_w: self.free_w(),
        };
        self.explorer.layout(self.win, self.renderer.dpi, cols);
        self.place_browser();
        self.invalidate();
    }

    // ---------- output dei pane ----------

    // ---------- stato "attende input" senza OSC 7501 (src/entity/term/prompt.rs, src/boundary/cli/hook.rs) ----------

    // ---------- input ----------

    // ---------- ricerca (src/control/app/search.rs) ----------

    // ---------- impostazioni ----------

    fn apply_window_theme(&self) {
        // Barra del titolo scura per i temi scuri (luminanza dello sfondo).
        self.win.set_dark_title_bar(self.theme.is_dark());
        browser::set_theme(self.theme);
    }

    fn open_settings(&mut self) {
        if self.fonts.is_empty() {
            self.fonts = self.renderer.monospace_fonts();
        }
        self.settings = Some(0);
        if self.settings_page == SETTINGS_PAGE_WORKSPACE {
            self.settings_page = SETTINGS_PAGE_GENERAL;
        }
        self.config.claude_plan_detected = crate::boundary::system::claude_plan::detect().map(str::to_string);
        self.settings_page_opened();
        self.invalidate();
    }

    /// La scheda `settings_page` diventa visibile.
    fn settings_page_opened(&mut self) {
        match self.conn_page() {
            Some(conn_editor::Page::Ssh) => self.ssh_page_opened(),
            Some(conn_editor::Page::Sql) => self.sql_page_opened(),
            Some(p) => self.general_page_opened(p),
            None => {}
        }
    }

    /// PgSu/PgGiù o click su una scheda: cambia scheda del pannello impostazioni.
    fn settings_switch_page(&mut self, page: usize) {
        self.conn_leave();
        self.settings_page = page % SETTINGS_PAGES.len();
        self.settings_page_opened();
        self.invalidate();
    }

    /// Schede nell'intestazione del pannello `r`, dopo il titolo.
    fn settings_tab_rects(&self, r: Rect) -> Vec<Rect> {
        if self.settings_page == SETTINGS_PAGE_WORKSPACE {
            return Vec::new();
        }
        let mut x = r.x + 150.0;
        SETTINGS_PAGES
            .iter()
            .map(|p| {
                let w = self.renderer.ui_text_width(crate::entity::i18n::tr_str(p)) + 24.0;
                let tab = Rect::new(x, r.y + 12.0, w, 30.0);
                x += w + 4.0;
                tab
            })
            .collect()
    }

    /// Applica la scala del testo degli explorer: formato del renderer e scala condivisa da
    /// disegno e hit test (altezze delle righe). Il chiamante fa il relayout.
    fn apply_explorer_scale(&mut self, k: f32) {
        let k = k.clamp(EXPLORER_SCALE_MIN, EXPLORER_SCALE_MAX);
        self.renderer.set_explorer_scale(k);
        crate::boundary::ui::set_explorer_scale(self.renderer.explorer_scale());
    }

    /// Tasti con il pannello aperto. Restituisce sempre true (il pannello cattura la tastiera).
    /// Ogni scheda ha elenco e modulo (src/control/app/conn_editor.rs); PgSu/PgGiù cambiano
    /// scheda solo dall'elenco; i caratteri restano per il campo o la ricerca.
    fn settings_key(&mut self, vk: u16) -> bool {
        let Some(p) = self.conn_page() else { return false };
        let pages = SETTINGS_PAGES.len();
        let ws = self.settings_page == SETTINGS_PAGE_WORKSPACE;
        match vk {
            0x21 if !ws && !self.conn_in_form(p) => self.settings_switch_page(self.settings_page + pages - 1), // PgSu
            0x22 if !ws && !self.conn_in_form(p) => self.settings_switch_page(self.settings_page + 1),         // PgGiù
            _ => {
                if !self.conn_key(p, vk) {
                    self.eat_char();
                }
                self.invalidate();
                return true;
            }
        }
        self.eat_char();
        self.invalidate();
        true
    }

    /// Pannello impostazioni: stessa grandezza per tutte le schede (elenco e modulo affiancati).
    fn settings_rect(&self) -> Rect {
        let (w, h) = self.client_dip();
        let pw = 1040.0_f32.min(w - 40.0).max(320.0);
        let ph = 760.0_f32.min(h - 20.0).max(300.0);
        Rect::new((w - pw) / 2.0, ((h - ph) / 2.0).max(10.0), pw, ph)
    }

    /// Pulsante ✕ in alto a destra del pannello impostazioni.
    fn settings_close_rect(r: Rect) -> Rect {
        Rect::new(r.x + r.w - 40.0, r.y + 12.0, 30.0, 30.0)
    }

    fn settings_click(&mut self, x: f32, y: f32, double: bool) {
        let r = self.settings_rect();
        if !r.contains(x, y) {
            self.conn_leave();
            self.settings = None;
            self.invalidate();
            return;
        }
        if Self::settings_close_rect(r).contains(x, y) {
            self.conn_leave();
            self.settings = None;
            self.invalidate();
            return;
        }
        if let Some(page) = self.settings_tab_rects(r).iter().position(|t| t.contains(x, y)) {
            self.settings_switch_page(page);
            return;
        }
        if let Some(p) = self.conn_page() {
            self.conn_click(p, x, y, double);
        }
    }

    // ---------- disegno ----------
}

