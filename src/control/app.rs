//! Finestra Win32 di spritzer: pane disegnati con Direct2D, terminali in ConPTY locali.
//!
//! Thread: il thread UI possiede finestra, pane (libghostty-vt è `!Send`) e layout. Ogni pane
//! ha un thread lettore (output della ConPTY) e un thread che attende l'uscita del processo:
//! entrambi accodano in `Inbox` e svegliano la UI con `PostMessageW(WM_PTY)`.

use crate::boundary::platform::gfx::{Renderer, hex, rgb};
use crate::boundary::platform::pty::{Job, Pty, Spawn};
use crate::boundary::platform::sandbox::{self, Sandbox};
use crate::boundary::platform::window::{self, MessageKind, PromptColors, Window};
use crate::boundary::platform::{browser, clipboard, sound};
use crate::boundary::system::persist::{self, Saved, SavedPane};
use crate::boundary::system::usage;
use crate::boundary::ui::explorer;
use crate::boundary::ui::header::{self, CursorKind, HeaderBtn, MenuCmd, Rename, RenameKey, TabCmd};
use crate::boundary::ui::launcher::{Launcher, LauncherEvent};
use crate::boundary::ui::menu::{Menu, MenuEvent, MenuItem, OpenMenu};
use crate::control::input::{Event, Handler, Mods, MouseButton, Reply, Wake};
use crate::control::pty::{Event as PtyEvent, Inbox};
use crate::control::workspace::{self, Program, Tab};
use crate::entity::config::Config;
use crate::entity::keymap::{Action, Chord, Keymap};
use crate::entity::layout::{Axis, Dir, Layout, PaneId, Rect};
use crate::entity::term::osc::Report;
use crate::entity::term::pane::VtPane;
use crate::entity::term::prompt::{self, Infer};
use crate::entity::theme::{self, Theme};
use libghostty_vt::key;
use libghostty_vt::style::RgbColor;
use libghostty_vt::terminal::Mode;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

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

/// Un programma che esce con un errore entro questo tempo non è riuscito ad avviarsi.
const START_FAIL: Duration = Duration::from_secs(5);

/// Messaggio per un programma uscito subito con il codice `code`, con le ultime righe che ha
/// scritto; `None` se è uscito senza errori.
fn start_failure(code: u32, rows: &[String]) -> Option<String> {
    if code == 0 {
        return None;
    }
    let text: Vec<&str> = rows.iter().map(|r| r.trim()).filter(|r| !r.is_empty()).collect();
    let tail = text[text.len().saturating_sub(12)..].join("\n");
    Some(crate::entity::i18n::fill("Il programma si è chiuso subito (codice {}).\n\n{}", &[&code.to_string(), &tail]).trim_end().to_string())
}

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

/// Da dove arriva il terminale di un pane: un processo in una ConPTY o una sandbox Linux
/// (unkernel in WebView2). L'output di entrambi arriva nell'`Inbox` con la chiave del pane.
enum PaneIo {
    Pty(Pty),
    Sandbox(Sandbox),
}

impl PaneIo {
    fn write(&self, bytes: &[u8]) -> std::io::Result<()> {
        match self {
            PaneIo::Pty(p) => p.write(bytes),
            PaneIo::Sandbox(s) => s.write(bytes),
        }
    }

    fn resize(&self, cols: u16, rows: u16) {
        match self {
            PaneIo::Pty(p) => p.resize(cols, rows),
            PaneIo::Sandbox(s) => s.resize(cols, rows),
        }
    }

    /// «pid N» per un processo, «sandbox» per una sandbox.
    fn label(&self) -> String {
        match self {
            PaneIo::Pty(p) => format!("pid {}", p.pid),
            PaneIo::Sandbox(_) => "sandbox".into(),
        }
    }
}

struct PaneState {
    vt: VtPane,
    pty: PaneIo,
    /// Programma con cui il pane è stato avviato (si riavvia uguale alla riapertura).
    program: Program,
    /// Stato agente: idle/working/done/blocked/error. Da OSC 7501 o, per Claude Code e Codex
    /// che non lo inviano, da titolo, schermo e hook (vedi `infer`).
    state: Option<String>,
    /// `app` dell'ultimo OSC 7501; `reported` = il programma ha inviato almeno un OSC 7501.
    reported_app: Option<String>,
    reported: bool,
    /// Stato ricavato senza OSC 7501 (titolo, schermo, hook): src/entity/term/prompt.rs.
    infer: Infer,
    /// Cartella corrente: quella di avvio, poi aggiornata da OSC 7 / OSC 9;9.
    cwd: String,
    /// Avvio del programma: un'uscita con errore entro [`START_FAIL`] è un avvio non riuscito.
    started: Instant,
    /// Agente e impronta delle variabili «$env» con cui è partito (None per shell e sandbox):
    /// se l'impronta attuale è diversa il pane va riavviato (src/control/app/env_glue.rs).
    env_fp: Option<(crate::entity::agent_env::Target, u64)>,
}

impl PaneState {
    /// App in esecuzione: dichiarata via OSC 7501, altrimenti dal programma avviato o dal titolo.
    fn app(&self) -> Option<&str> {
        self.reported_app.as_deref().or(self.program.app()).or_else(|| match usage::detect(None, &self.vt.title) {
            Some(usage::Agent::Claude) => Some("claude-code"),
            Some(usage::Agent::Codex) => Some("codex"),
            Some(usage::Agent::OpenCode) => Some("opencode"),
            Some(usage::Agent::Copilot) => Some("copilot"),
            None => None,
        })
    }

    fn write(&self, bytes: &[u8]) {
        let _ = self.pty.write(bytes);
    }

    /// Stato da ricavare senza OSC 7501: Claude Code o Codex che non l'hanno mai inviato.
    fn infers(&self) -> bool {
        !self.reported && matches!(self.app(), Some("claude-code" | "codex"))
    }

    /// Focus in/out al programma, solo se ha attivato la modalità 1004.
    fn focus_event(&self, gained: bool) {
        if self.vt.mode(Mode::FOCUS_EVENT) {
            self.write(if gained { b"\x1b[I" } else { b"\x1b[O" });
        }
    }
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

pub fn run(launch: Option<crate::entity::cli_launch::Launch>) -> Result<(), String> {
    window::run("Spritzer", |win| {
        crate::entity::agent_env::register_cipher(crate::boundary::platform::dpapi::seal, crate::boundary::platform::dpapi::unseal);
        let mut config = Config::load();
        config.claude_plan_detected = crate::boundary::system::claude_plan::detect().map(str::to_string);
        crate::entity::i18n::set_lang(crate::entity::i18n::Lang::from_id(&config.language));
        let (keymap, key_errs) = Keymap::from_config(&config.keys);
        // CLI degli agenti e distribuzioni WSL installate: rilevate su un thread a parte (src/boundary/system/programs.rs).
        crate::boundary::system::programs::start_detection(&config);
        let theme = theme::by_name(&config.theme);
        let dpi = win.dpi();
        let renderer = Renderer::new(dpi, &config.font_family, config.font_size)
            .or_else(|_| Renderer::new(dpi, "Consolas", config.font_size))
            .map_err(|e| e.message())?;
        let waker = win.waker();
        let config_update_check = config.update_check;
        let mut app = App {
            win,
            renderer,
            inbox: Arc::new(Inbox::new(waker.clone())),
            job: Job::new().ok(),
            tabs: vec![Tab::new("1".into(), Layout::new(PaneId(0)), String::new())],
            active: 0,
            sidebar: workspace::SidebarState::default(),
            menu: None,
            launcher: None,
            ws_picker: None,
            ws_sel_hover: false,
            ws_add_hover: false,
            ws_close_hover: false,
            ws_gear_hover: false,
            header_hover: None,
            tab_close_hover: None,
            ws_picker_map: Vec::new(),
            panes: HashMap::new(),
            next_id: 1,
            prefix: false,
            mods: Mods::default(),
            encoder: key::Encoder::new().map_err(|e| format!("{e:?}"))?,
            status_msg: if key_errs.is_empty() { String::new() } else { format!("config.toml [keys]: {}", key_errs.join(" · ")) },
            explorer: crate::boundary::ui::explorer::Explorer::new(config.explorer, config.editor_width, theme),
            divider_drag: None,
            browser_shown: false,
            browser_drag: false,
            left_drag: false,
            left_edge_hover: false,
            config,
            keymap,
            theme,
            settings: None,
            settings_page: 0,
            general_ui: general_settings::GeneralUi::default(),
            ssh_ui: ssh_settings::SshUi::default(),
            ws_ui: ws_settings::WsUi::default(),
            sql_ui: sql_settings::SqlUi::default(),
            fonts: Vec::new(),
            usage: usage::Monitor::new(waker.clone()),
            usage_panel: crate::boundary::ui::usage_panel::Panel::new(waker.clone()),
            env: crate::boundary::ui::env_popover::Popover::default(),
            git: git_glue::GitState::new(waker.clone()),
            sessions: crate::boundary::system::sessions::Lister::new(waker.clone()),
            fswatch: crate::boundary::system::fswatch::Monitor::new(waker.clone()),
            idx: index_glue::IndexUi::new(waker.clone()),
            ff: Default::default(),
            tf: Default::default(),
            sym: Default::default(),
            updater: crate::boundary::system::update::Checker::new(waker.clone(), config_update_check),
            uploads: crate::boundary::system::upload::Uploader::new(waker.clone()),
            session_groups: crate::boundary::system::session_groups::load(),
            names: HashMap::new(),
            rename: None,
            high_surrogate: None,
            selecting: None,
            mouse_forward: None,
            search: None,
            browser_errors: browser_panel::Panel::new(),
            hook_link_pending: None,
            link_hover: None,
            ime: None,
            subs: subagent_glue::SubState::default(),
            tip: tooltip::Tip::default(),
            dock: Default::default(),
            ssh_upload: ssh_upload::UploadState::default(),
            sql_mon_ms: None,
        };
        // Grandezze salvate di testo dell'editor e icone (1.0 = aspetto predefinito).
        app.explorer.set_zoom(app.config.editor_zoom);
        app.explorer.set_default_encoding(app.config.editor_encoding());
        app.explorer.set_sql_config(&app.config.sql);
        app.renderer.set_icon_scale(app.config.icon_scale.clamp(ICON_SCALE_MIN, ICON_SCALE_MAX));
        app.apply_explorer_scale(app.config.explorer_text_scale);
        app.apply_window_theme();
        app.start();
        // Comando da riga di comando: dopo il ripristino della sessione salvata.
        if let Some(l) = &launch {
            app.apply_launch(l);
        }
        // Il browser sveglia la UI quando note o errori cambiano.
        // Immagini e diagrammi dell'anteprima Markdown: il thread che li prepara sveglia la UI.
        crate::boundary::system::md_assets::init(waker.clone());
        crate::boundary::system::api_client::init(waker.clone());
        crate::boundary::system::sql::init(waker.clone());
        // Subagent di Claude Code: thread che legge i transcript dei pane osservati.
        crate::boundary::system::subagents::init(waker.clone());
        browser::set_notify(Box::new(move || waker.wake(Wake::Browser)));
        // Ponte locale per `spritzer.exe mcp` (agenti che comandano il browser).
        crate::boundary::cli::mcp::serve();
        // Il browser di debug si apre come pannello a destra dentro questa finestra.
        browser::set_host(win.id());
        app.relayout();
        Ok(app)
    })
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
    fn on_mouse_down(&mut self, button: MouseButton, x: f32, y: f32, double: bool) {
        // Popup di ricerca nel workspace e Ctrl+Click sui simboli (src/control/app/finder_hooks.rs).
        if self.menu.is_none() && self.finders_mouse_down(button, x, y, double) {
            return;
        }
        // Click fuori da editor/anteprima: la tastiera torna ai terminali, qualunque cosa faccia
        // poi il click (anche se va al programma con mouse reporting, come Claude Code).
        let overlay = self.menu.is_some() || self.launcher.is_some() || self.settings.is_some() || self.usage_panel.is_open() || self.env.open || self.browser_errors.is_open() || self.subs.panel.is_open() || self.finders_open();
        if button == MouseButton::Left && !overlay && self.explorer.release_if_outside(x, y) {
            if let Some(p) = self.focused() {
                p.focus_event(true);
            }
            self.invalidate();
        }
        match button {
            MouseButton::Middle => {
                // Click centrale su una tab dei documenti: la chiude.
                if !overlay && self.explorer.middle_click(x, y) {
                    self.relayout();
                } else {
                    self.forward_button(x, y, 1, true);
                }
            }
            MouseButton::Right => {
                if self.launcher.is_some() {
                    self.launcher = None;
                    self.invalidate();
                } else if self.menu.is_some() {
                    self.menu = None;
                    self.invalidate();
                } else if self.env.open {
                    self.env_close();
                } else if self.browser_errors.is_open() {
                    self.browser_errors.close();
                    self.invalidate();
                } else if self.subs.panel.is_open() {
                    self.subs.panel.close();
                    self.invalidate();
                } else if self.settings.is_none() && !self.usage_panel.is_open() && self.right_button(x, y) {
                } else if self.settings.is_none() && !self.usage_panel.is_open() {
                    self.on_right_click(x, y);
                }
            }
            MouseButton::Left if self.menu.is_some() => self.menu_click(x, y),
            MouseButton::Left if self.env.open => self.env_click(x, y),
            MouseButton::Left if self.ws_picker.is_some() => {
                let ev = self.ws_picker.as_mut().map(|p| p.click(x, y)).unwrap_or(workspace::PickerEvent::None);
                self.picker_event(ev);
            }
            MouseButton::Left if self.launcher.is_some() => {
                let bounds = self.client_dip();
                if let Some(ev) = self.launcher.as_mut().map(|l| l.click(x, y, bounds)) {
                    self.launcher_event(ev);
                }
            }
            MouseButton::Left
                if self.search.is_some() && search::Search::close_rect(self.client_dip()).contains(x, y) =>
            {
                self.close_search();
            }
            MouseButton::Left if self.usage_panel.is_open() => {
                let (w, h) = self.client_dip();
                self.usage_panel.click(w, h, x, y);
                self.invalidate();
            }
            MouseButton::Left if self.browser_errors.is_open() => {
                let (w, h) = self.client_dip();
                self.browser_errors.click(w, h, x, y);
                self.invalidate();
            }
            MouseButton::Left if self.subs.panel.is_open() => {
                self.sub_panel_click(x, y);
                self.invalidate();
            }
            MouseButton::Left if double => {
                if self.settings.is_none() && self.left_edge().is_some_and(|r| r.contains(x, y)) {
                    // Doppio click sul bordo della colonna di sinistra: adatta al nome più lungo.
                    self.left_fit();
                } else if self.settings.is_none() && self.explorer.double_click(x, y) {
                    self.invalidate();
                } else if self.settings.is_none()
                    && (self.header_button_at(x, y).is_some() || self.deck_tab_at(x, y).is_some() || self.tab_item_at(x, y).is_some_and(|(id, c)| c || self.tabs[self.active].parked.contains(&id)))
                {
                    // Secondo click rapido su «–»/«×», su una piccola tab o su una tab in
                    // background: ignorato, così non chiude (né rimanda indietro) il terminale
                    // che ha preso il posto del primo.
                } else if self.settings.is_none() && self.header_at(x, y).is_some() {
                    self.on_click(x, y);
                    self.begin_rename();
                } else if self.settings.is_some() {
                    self.settings_click(x, y, true);
                } else if self.forward_button(x, y, 0, true) {
                    // Inoltrato al programma con mouse reporting.
                } else {
                    self.on_click(x, y);
                    // Doppio click sul testo: selezione di parola (la gesture conta i click).
                    self.selection_press(x, y);
                }
            }
            MouseButton::Left if self.settings.is_none() && self.update_badge().is_some_and(|(r, _)| r.contains(x, y)) => self.update_click(),
            MouseButton::Left if self.settings.is_none() && self.index_badge_click(x, y) => {}
            MouseButton::Left if self.settings.is_none() && (self.upload_click(x, y) || self.upload_strip_click(x, y)) => {}
            MouseButton::Left => {
                if self.settings.is_none() && self.menu.is_none() && self.left_edge().is_some_and(|r| r.contains(x, y)) {
                    self.left_drag = true;
                    self.win.capture_mouse();
                    self.invalidate();
                    return;
                }
                if self.settings.is_none() && self.menu.is_none() && self.browser_divider().is_some_and(|d| d.contains(x, y)) {
                    self.browser_drag = true;
                    self.win.capture_mouse();
                    return;
                }
                if self.start_divider_drag(x, y) {
                    return;
                }
                if self.settings.is_some() {
                    self.settings_click(x, y, false);
                } else if self.mods.ctrl && !self.mods.shift && self.open_link(x, y) {
                    // Ctrl+click su un link: apertura, nessuna selezione.
                } else if self.forward_button(x, y, 0, true) {
                    // Inoltrato al programma con mouse reporting.
                } else {
                    self.on_click(x, y);
                    self.selection_press(x, y);
                }
            }
        }
    }

    fn on_mouse_up(&mut self, button: MouseButton, x: f32, y: f32) {
        // Popup Cerca (src/control/app/finder_hooks.rs): fine della selezione nel campo.
        if button == MouseButton::Left && self.finders_mouse_up() {
            return;
        }
        if button == MouseButton::Left
            && let Some(p) = self.conn_page()
        {
            self.conn_mouse_up(p);
            return;
        }
        if button == MouseButton::Left && self.selecting.is_some() {
            self.selection_release(x, y);
        } else if self.mouse_forward.is_some() {
            self.forward_release(x, y);
        } else if button != MouseButton::Left {
        } else if self.left_drag {
            self.win.release_mouse();
            self.left_drag_end();
        } else if self.browser_drag {
            self.browser_drag = false;
            self.win.release_mouse();
            let _ = self.config.save();
            self.relayout();
        } else if self.divider_drag.is_some() {
            self.divider_drag = None;
            self.win.release_mouse();
            self.relayout();
            self.save();
        } else if !self.tree_drop(x, y) {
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
    }

    /// Scarta i caratteri che la piattaforma ha generato per il tasto appena gestito (es. 0x02
    /// di Ctrl+B), così non arrivano anche alla shell.
    fn eat_char(&self) {
        self.win.discard_pending_chars();
    }

    /// Sposta la finestra di composizione/candidati dell'IME sul cursore del pane in primo
    /// piano (pixel fisici). Con editor, rinomina o impostazioni non fa nulla: l'editor ha il
    /// proprio caret di sistema.
    fn update_ime_pos(&self) {
        if self.rename.is_some() || self.settings.is_some() || self.explorer.focus_editor() {
            return;
        }
        let Some(p) = self.focused() else { return };
        let Some(c) = p.vt.cursor else { return };
        let focus = self.tabs[self.active].layout.focus;
        let Some(rect) = self.shown().rects(self.pane_area(), GAP).into_iter().find(|(i, _)| *i == focus).map(|(_, r)| r) else {
            return;
        };
        let b = header::body_rect(rect);
        let (cw, ch) = (self.renderer.cell_w, self.renderer.cell_h);
        let s = self.renderer.dpi / 96.0;
        let x = ((b.x + 2.0 + c.x as f32 * cw) * s) as i32;
        let y = ((b.y + 1.0 + c.y as f32 * ch) * s) as i32;
        // La composizione si disegna in linea (src/control/app/ime.rs); resta solo da posizionare
        // la finestra dei candidati subito sotto la cella del cursore.
        self.win.set_ime_candidate_pos(x, y + (ch * s) as i32);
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

    /// Fine del trascinamento del bordo della colonna di sinistra: salva la larghezza.
    fn left_drag_end(&mut self) {
        self.left_drag = false;
        let _ = self.config.save();
        self.relayout();
    }

    /// Doppio click sul bordo della colonna di sinistra: larghezza del nome più lungo visibile
    /// nell'albero (entro i limiti); se è già così torna a quella predefinita.
    fn left_fit(&mut self) {
        let r = &self.renderer;
        let needed = self.explorer.tree_fit_width(&|s| r.etext_width(s));
        let needed = if needed > 0.0 { needed } else { crate::entity::config::DEFAULT_SIDEBAR_W };
        self.config.sidebar_width = workspace::fit_left_w(needed, self.sidebar_w(), self.client_dip().0);
        let _ = self.config.save();
        self.relayout();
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

    fn on_click(&mut self, x: f32, y: f32) {
        if self.rename.is_some() && self.header_at(x, y) != self.rename.as_ref().map(|r| r.id) {
            self.commit_rename();
        }
        // Barra consumo: click sulla barra apre/fissa il riquadro di dettaglio.
        if self.usage.click(self.usage_strip(), x, y) {
            return;
        }
        if y < TAB_H && x > self.client_dip().0 - 34.0 {
            self.open_settings();
            return;
        }
        if y < TAB_H && x > self.client_dip().0 - 60.0 {
            self.open_tools_menu();
            return;
        }
        if y < TAB_H && x > self.client_dip().0 - 86.0 {
            self.toggle_explorer();
            return;
        }
        if y < TAB_H && x > self.client_dip().0 - 112.0 {
            self.usage_panel.open();
            self.invalidate();
            return;
        }
        // Pulsante «$env»: popover delle variabili degli agenti.
        if self.env_button_rect().contains(x, y) {
            self.env_toggle();
            return;
        }
        if self.explorer.click(x, y) {
            self.session_click();
            if let Some((menu, mx, my)) = self.explorer.take_menu() {
                self.open_menu(menu, MenuCtx::ApiForm, mx, my);
            }
            self.relayout();
            return;
        }
        if y < TAB_H {
            let bar = self.tab_bar();
            if let Some((id, on_close)) = self.tab_item_at(x, y) {
                if on_close {
                    // «×» della tab: chiude il terminale (conferma se l'agente lavora).
                    self.close_pane(id);
                } else if self.tabs[self.active].parked.contains(&id) {
                    // Terminale in background: prende il posto di quello con il focus.
                    self.swap_pane(id);
                } else {
                    // Tab di un terminale: prende il focus (con il browser aperto va accanto al browser).
                    self.set_focus(id);
                    self.save();
                }
            } else if let Some((r, _)) = bar.more.filter(|(r, _)| r.contains(x, y)) {
                self.tabs_menu(r.x, TAB_H);
            } else {
                let end = bar.end;
                if x > end && x < end + PLUS_W {
                    self.new_shell(Program::Shell);
                } else if x >= end + PLUS_W && x < end + PLUS_W + MENU_W {
                    self.plus_menu(end + PLUS_W, TAB_H);
                }
            }
            return;
        }
        // Pulsante «+» nella riga WORKSPACE: nuovo workspace.
        if self.ws_add_at(x, y) {
            self.ask_new_workspace();
            return;
        }
        // Pulsante «/» nella riga WORKSPACE (o striscia compressa).
        if self.ws_toggle_at(x, y) {
            self.sidebar.toggle_collapse();
            self.relayout();
            self.save();
            return;
        }
        // Ingranaggio del selettore: impostazioni del workspace attivo.
        if self.ws_gear_at(x, y) {
            self.open_ws_settings(self.active);
            return;
        }
        // «×» del selettore: chiude il workspace attivo.
        if self.ws_close_at(x, y) {
            self.close_workspace(self.active);
            return;
        }
        // Lettera del workspace nella striscia compressa: apre la scelta dei workspace.
        let letter = self.ws_letter_rect();
        if letter.w > 0.0 && letter.contains(x, y) {
            self.toggle_ws_picker();
            return;
        }
        // Selettore del workspace in cima alla colonna sinistra.
        if self.ws_selector_rect().contains(x, y) {
            self.toggle_ws_picker();
            return;
        }
        // Colonna di destra: agenti (in alto) e sezione git (in fondo, gestita da `explorer.click`).
        let (cw, _) = self.client_dip();
        if self.agents_w() > 0.0 && y >= TAB_H && x >= cw - self.agents_w() {
            let agents = self.sidebar_entries();
            let xl = x - (cw - self.agents_w());
            let shapes = self.agent_shapes(&agents);
            match workspace::agents_hit(self.sidebar, xl, y - TAB_H, &shapes) {
                Some(workspace::SidebarHit::Agent(i)) => self.reveal(agents[i].1),
                Some(workspace::SidebarHit::Fold(i)) => self.toggle_subs(agents[i].1),
                Some(workspace::SidebarHit::Sub(i, j)) => self.open_sub_panel(agents[i].1, j),
                Some(workspace::SidebarHit::SectionAgents) => {
                    self.sidebar.agents_folded = !self.sidebar.agents_folded;
                    self.save();
                }
                Some(workspace::SidebarHit::Toggle) => {
                    self.sidebar.toggle_agents_collapse();
                    self.relayout();
                    self.save();
                }
                _ => {}
            }
            self.invalidate();
            return;
        }
        // Pulsanti dell'intestazione: «–» in background, «×» chiude.
        if let Some((id, btn)) = self.header_button_at(x, y) {
            self.header_hover = None;
            match btn {
                HeaderBtn::Close => self.close_pane(id),
                HeaderBtn::Background => self.background_pane(id),
                HeaderBtn::Restart => self.env_restart_one(id),
            }
            return;
        }
        // Piccola tab del riquadro dei terminali in background: passa a quel terminale.
        if let Some(id) = self.deck_tab_at(x, y) {
            self.deck_switch(id);
            return;
        }
        if let Some(id) = self.shown().pane_at(self.pane_area(), GAP, x, y) {
            self.set_focus(id);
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

    /// Se fra i terminali `ids` qualche agente sta ancora lavorando chiede conferma con il popup
    /// nel tema dell'app: `text` compone la domanda dall'elenco degli agenti al lavoro.
    /// true = si può procedere (nessun agente al lavoro o confermato).
    fn confirm_busy(&self, ids: &[PaneId], title: &str, ok: &str, text: impl Fn(&str) -> String) -> bool {
        let mut names: Vec<String> = ids
            .iter()
            .filter(|id| self.panes.get(id).is_some_and(|p| p.state.as_deref() == Some("working")))
            .map(|id| self.pane_name(*id))
            .collect();
        if names.is_empty() {
            return true;
        }
        names.sort();
        names.dedup();
        let what = if names.len() == 1 {
            crate::entity::i18n::fill("«{}» sta ancora lavorando.", &[&names[0]])
        } else {
            crate::entity::i18n::fill("{} agenti stanno ancora lavorando:\n\n{}", &[&names.len().to_string(), &names.join("\n")])
        };
        let t = self.theme;
        let colors = PromptColors { bg: t.mantle, fg: t.fg, muted: t.muted, field: t.surface, accent: t.accent, warn: t.warn, err: t.err };
        self.win.confirm(title, &text(&what), ok, colors)
    }

    // ---------- intestazione dei pane ----------

    /// Nome mostrato nell'intestazione del pane.
    fn pane_name(&self, id: PaneId) -> String {
        let Some(p) = self.panes.get(&id) else { return "shell".into() };
        let custom = self.names.get(&id).map(String::as_str).or(p.program.label());
        header::display_name(custom, p.app(), &p.vt.title, &p.cwd)
    }

    /// Pane la cui intestazione contiene il punto (DIP).
    fn header_at(&self, x: f32, y: f32) -> Option<PaneId> {
        self.shown()
            .rects(self.pane_area(), GAP)
            .into_iter()
            .filter(|(id, _)| self.panes.contains_key(id))
            .find(|(_, r)| header::header_rect(*r).contains(x, y))
            .map(|(id, _)| id)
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

    /// Tasto destro: menu contestuale sull'explorer o sull'intestazione di un pane.
    fn on_right_click(&mut self, x: f32, y: f32) {
        if self.session_menu(x, y) {
            return;
        }
        // Explorer del database dei file `.sql`: le voci tornano a `form_menu`.
        if self.explorer.schema_context(x, y) {
            if let Some((menu, mx, my)) = self.explorer.take_menu() {
                self.open_menu(menu, MenuCtx::ApiForm, mx, my);
            }
            return;
        }
        if let Some(target) = self.explorer.context_target(x, y) {
            self.open_menu(explorer::context_menu(&target), MenuCtx::Explorer(target), x, y);
            return;
        }
        // Tab dei documenti dell'editor: Apri a lato, Chiudi (le voci tornano a `form_menu`).
        if let Some((menu, mx, my)) = self.explorer.tab_context_menu(x, y) {
            self.open_menu(menu, MenuCtx::ApiForm, mx, my);
            self.invalidate();
            return;
        }
        // Risultati SQL: copia, esportazioni, viste (le voci tornano a `form_menu`).
        if let Some((menu, mx, my)) = self.explorer.sql_context_menu(x, y) {
            self.open_menu(menu, MenuCtx::ApiForm, mx, my);
            return;
        }
        // Tab della barra in alto: Mostra / Invia in background / Chiudi.
        if let Some((id, _)) = self.tab_item_at(x, y) {
            let tab = &self.tabs[self.active];
            let menu = header::tab_menu(tab.parked.contains(&id), tab.deck == Some(id));
            self.open_menu(menu, MenuCtx::TabItem(id), x, TAB_H);
            return;
        }
        let Some(id) = self.header_at(x, y) else { return };
        if self.rename.is_some() {
            self.commit_rename();
        }
        self.set_focus(id);
        let tab = &self.tabs[self.active];
        let deck_ok = tab.deck.is_none() && tab.parked.iter().any(|p| self.panes.contains_key(p));
        self.open_menu(header::menu(deck_ok), MenuCtx::Header, x, y);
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

    /// Divisore sotto il punto (DIP), se visibile e nessun overlay lo copre.
    fn divider_at(&self, x: f32, y: f32) -> Option<crate::entity::layout::Divider> {
        if self.menu.is_some() || self.settings.is_some() || y < TAB_H || x < self.sidebar_w() {
            return None;
        }
        self.shown().divider_at(self.pane_area(), GAP, DIVIDER_SLOP, x, y)
    }

    /// Inizio trascinamento di un divisore: cattura il mouse. Restituisce true se preso.
    fn start_divider_drag(&mut self, x: f32, y: f32) -> bool {
        if self.explorer.cursor_at(x, y) == Some(CursorKind::SizeWE) {
            return false;
        }
        let Some(d) = self.divider_at(x, y) else { return false };
        if self.rename.is_some() {
            self.commit_rename();
        }
        self.divider_drag = Some(d);
        self.win.capture_mouse();
        true
    }

    /// Aggiorna il ratio dello split trascinato; `relayout` ridimensiona i PTY solo se la
    /// griglia del pane cambia davvero.
    fn drag_divider(&mut self, x: f32, y: f32) {
        let Some(d) = self.divider_drag.clone() else { return };
        let r = Layout::drag_ratio(&d, GAP, MIN_PANE_DIP, x, y);
        self.tabs[self.active].layout.set_ratio(&d.path, r);
        self.relayout();
    }

    fn on_mouse_move(&mut self, x: f32, y: f32) {
        self.win.track_mouse_leave();
        if let Some((m, _)) = self.menu.as_mut() {
            if m.mouse_move(x, y) {
                self.invalidate();
            }
            if self.link_hover.take().is_some() {
                self.invalidate();
            }
            return;
        }
        if self.env.open {
            self.env_mouse_move(x, y);
            return;
        }
        if self.divider_drag.is_some() {
            self.drag_divider(x, y);
            return;
        }
        // Editor delle connessioni: hover e trascinamento nei campi.
        if let Some(p) = self.conn_page() {
            self.conn_mouse_move(p, x, y);
            return;
        }
        if self.left_drag {
            let w = workspace::clamp_left_w(x, self.client_dip().0);
            if (w - self.config.sidebar_width).abs() >= 0.5 {
                self.config.sidebar_width = w;
                self.relayout();
            }
            return;
        }
        let edge_hover = self.settings.is_none() && self.left_edge().is_some_and(|r| r.contains(x, y));
        if edge_hover != self.left_edge_hover {
            self.left_edge_hover = edge_hover;
            self.invalidate();
        }
        if self.browser_drag {
            let right = self.client_dip().0 - self.agents_w();
            let avail = (right - self.sidebar_w()).max(1.0);
            self.config.browser_width = ((right - x - BROWSER_GAP / 2.0) / avail).clamp(0.15, 0.85);
            self.relayout();
            return;
        }
        if self.finders_mouse_move(x, y) {
            if self.link_hover.take().is_some() {
                self.invalidate();
            }
            return;
        }
        if self.launcher.is_some() {
            let bounds = self.client_dip();
            if self.launcher.as_mut().is_some_and(|l| l.mouse_move(x, y, bounds)) {
                self.invalidate();
            }
            if self.link_hover.take().is_some() {
                self.invalidate();
            }
            return;
        }
        if let Some(p) = self.ws_picker.as_mut() {
            if p.mouse_move(x, y) {
                self.invalidate();
            }
            return;
        }
        let sel_hover = self.ws_selector_rect().contains(x, y);
        let (add_hover, close_hover, gear_hover) = (self.ws_add_at(x, y), self.ws_close_at(x, y), self.ws_gear_at(x, y));
        if (sel_hover, add_hover, close_hover, gear_hover) != (self.ws_sel_hover, self.ws_add_hover, self.ws_close_hover, self.ws_gear_hover) {
            self.ws_sel_hover = sel_hover;
            self.ws_add_hover = add_hover;
            self.ws_close_hover = close_hover;
            self.ws_gear_hover = gear_hover;
            self.invalidate();
        }
        // «–»/«×» nelle intestazioni e «×» nelle tab: evidenziati sotto il puntatore.
        let hh = if self.settings.is_none() { self.header_button_at(x, y) } else { None };
        let th = self.tab_item_at(x, y).filter(|(_, c)| *c).map(|(id, _)| id);
        if (hh, th) != (self.header_hover, self.tab_close_hover) {
            self.header_hover = hh;
            self.tab_close_hover = th;
            self.invalidate();
        }
        // Editor/explorer (src/boundary/ui/explorer): selezione e trascinamenti, effetti hover.
        if self.settings.is_none() {
            match self.explorer.mouse_move(x, y) {
                Some(true) => self.relayout(),
                Some(false) => self.invalidate(),
                None => {}
            }
        }
        if self.explorer.dragging().is_some() {
            self.tree_drag_out(x, y);
            return;
        }
        // Link sotto il puntatore (sottolineato e cursore a manina).
        self.update_link_hover(x, y);
    }

    /// Aggancio per gli altri moduli (explorer a destra, barra consumo in basso): restituire
    /// `Some(cursore)` per le proprie aree; `None` lascia decidere al hit-test generale.
    fn external_cursor_at(&self, x: f32, y: f32) -> Option<CursorKind> {
        // Menu a comparsa aperto: freccia ovunque.
        if self.menu.is_some() || self.usage_panel.is_open() || self.launcher.is_some() || self.browser_errors.is_open() || self.subs.panel.is_open() {
            return Some(CursorKind::Arrow);
        }
        if let Some(c) = self.finders_cursor(x, y) {
            return Some(c);
        }
        // Popover «$env»: le sue zone; fuori freccia (il click lo chiude), sul pulsante manina.
        if self.env.open {
            if self.env_button_rect().contains(x, y) {
                return Some(CursorKind::Hand);
            }
            return Some(self.env_cursor(x, y).unwrap_or(CursorKind::Arrow));
        }
        if self.settings.is_none() && self.env_button_rect().contains(x, y) {
            return Some(CursorKind::Hand);
        }
        if let Some(p) = &self.ws_picker {
            return Some(if p.over_row(x, y) { CursorKind::Hand } else { CursorKind::Arrow });
        }
        if let Some(p) = self.conn_page() {
            return Some(self.conn_cursor(p, x, y));
        }
        if self.left_drag || (self.settings.is_none() && self.left_edge().is_some_and(|r| r.contains(x, y))) {
            return Some(CursorKind::SizeWE);
        }
        if self.settings.is_none() && (self.ws_selector_rect().contains(x, y) || self.ws_toggle_at(x, y) || self.ws_add_at(x, y)) {
            return Some(CursorKind::Hand);
        }
        // «–»/«×» nelle intestazioni e piccole tab del riquadro dei terminali in background.
        if self.settings.is_none() && (self.header_button_at(x, y).is_some() || self.deck_tab_at(x, y).is_some()) {
            return Some(CursorKind::Hand);
        }
        // Pulsante ◔ del pannello consumo (a sinistra di ☰).
        let cw = self.client_dip().0;
        if self.settings.is_none() && y < TAB_H && x > cw - 112.0 && x <= cw - 34.0 {
            return Some(CursorKind::Hand);
        }
        if self.settings.is_none() && self.usage.hover(self.usage_strip(), x, y) {
            return Some(CursorKind::Arrow);
        }
        if self.settings.is_none() && y >= TAB_H && self.agents_w() > 0.0 {
            let (cw, _) = self.client_dip();
            if x >= cw - self.agents_w() {
                // La sezione MODIFICHE in fondo alla colonna usa il cursore dell'explorer
                // (manina sulle righe cliccabili, come l'albero).
                if self.explorer.git_rect().contains(x, y)
                    && let Some(c) = self.explorer.cursor_at(x, y)
                {
                    return Some(c);
                }
                let shapes = self.agent_shapes(&self.sidebar_entries());
                let hit = workspace::agents_hit(self.sidebar, x - (cw - self.agents_w()), y - TAB_H, &shapes);
                return Some(if hit.is_some() { CursorKind::Hand } else { CursorKind::Arrow });
            }
        }
        if self.settings.is_none()
            && let Some(c) = self.explorer.cursor_at(x, y)
        {
            return Some(c);
        }
        if self.browser_drag || (self.settings.is_none() && self.browser_divider().is_some_and(|d| d.contains(x, y))) {
            return Some(CursorKind::SizeWE);
        }
        None
    }

    fn cursor_at(&self, x: f32, y: f32) -> CursorKind {
        if let Some(k) = self.external_cursor_at(x, y) {
            return k;
        }
        if let Some(d) = self.divider_drag.clone().or_else(|| self.divider_at(x, y)) {
            return if d.axis == Axis::Vertical { CursorKind::SizeWE } else { CursorKind::SizeNS };
        }
        // Manina sul link sotto il puntatore.
        if let Some(h) = self.link_hover.as_ref()
            && self.link_cell(x, y).is_some_and(|(id, _)| id == h.pane)
        {
            return CursorKind::Hand;
        }
        if self.settings.is_none()
            && (self.update_badge().is_some_and(|(r, _)| r.contains(x, y))
                || self.upload_rect().is_some_and(|(r, s)| (s.finished || x >= r.x + r.w - drop_glue::CLEAR_W) && r.contains(x, y))
                || self.index_badge_hit(x, y))
        {
            return CursorKind::Hand;
        }
        let (w, h) = self.client_dip();
        let bar = self.tab_bar();
        let tab_rects: Vec<Rect> = bar.tabs.iter().map(|(_, _, r)| *r).chain(bar.more.map(|(r, _)| r)).collect();
        let plus = Some(Rect::new(bar.end, 0.0, PLUS_W + MENU_W, TAB_H));
        let panes: Vec<(PaneId, Rect)> = self.shown().rects(self.pane_area(), GAP).into_iter().filter(|(id, _)| self.panes.contains_key(id)).collect();
        let ctx = header::HitCtx {
            settings_open: self.settings.is_some(),
            tab_h: TAB_H,
            status_top: h - STATUS_H,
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
            // Primo avvio: spritzer parte vuoto; il primo workspace si crea con + o Ctrl+B Spazio.
            self.new_placeholder();
            self.save();
        }
        self.apply_ws_encoding();
        self.relayout();
    }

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

    /// Avvia `program` in una ConPTY nella cartella `cwd` (o nella home se non esiste più).
    fn spawn_pane(&mut self, id: PaneId, cwd: &str, program: Program) -> std::result::Result<(), String> {
        let cwd = if std::path::Path::new(cwd).is_dir() { cwd.to_string() } else { workspace::home() };
        let command_line = program.command_line(&self.config, &cwd);
        let (cols, rows) = INITIAL_SIZE;
        // Per il bridge degli hook di Claude Code (src/boundary/cli/hook.rs): finestra e pane di destinazione.
        let mut env = vec![(crate::boundary::cli::hook::ENV_HWND, self.win.id().to_string()), (crate::boundary::cli::hook::ENV_PANE, id.0.to_string())];
        // Il /etc/profile di Git Bash con --login fa `cd ~` se manca CHERE_INVOKING: così resta nella cartella del pane.
        if program == Program::GitBash {
            env.push(("CHERE_INVOKING", "1".to_string()));
        }
        // Variabili «$env» solo per gli agenti (non per shell, WSL e sandbox): le proprie dell'app vincono.
        let (agent_vars, env_fp) = self.env_for_spawn(&program);
        for (k, v) in &agent_vars {
            if !env.iter().any(|(n, _)| n.eq_ignore_ascii_case(k)) {
                env.push((k.as_str(), v.clone()));
            }
        }
        let spec = Spawn { command_line: &command_line, cwd: &cwd, cols, rows, env: &env };
        let pty = if program == Program::Sandbox {
            let sb = &self.config.sandbox;
            let (mount, notice) = sandbox_mount(sb, &cwd);
            let spec = sandbox::Spec {
                mount: &mount,
                writable: sb.writable,
                memory_mib: sb.memory(),
                cpus: sb.cpu_count(host_threads()),
                cols,
                rows,
                wisp: if sb.network { crate::boundary::system::wisp::url() } else { None },
                notice,
            };
            PaneIo::Sandbox(Sandbox::spawn(&spec, self.inbox.clone(), id.0).map_err(|e| format!("Linux sandbox: {e}"))?)
        } else {
            PaneIo::Pty(Pty::spawn(&spec, self.job.as_ref(), self.inbox.clone(), id.0).map_err(|e| format!("{command_line}: {e}"))?)
        };
        let mut vt = VtPane::new(cols, rows, self.config.scrollback).map_err(|e| format!("{e:?}"))?;
        apply_theme_to(&mut vt, self.theme);
        let state = PaneState { vt, pty, program, state: None, reported_app: None, reported: false, infer: Infer::default(), cwd, started: Instant::now(), env_fp };
        self.panes.insert(id, state);
        Ok(())
    }

    fn split(&mut self, axis: Axis) {
        let cwd = self.focused().map(|p| p.cwd.clone()).unwrap_or_else(|| self.tabs[self.active].cwd.clone());
        let id = self.alloc_id();
        let target = self.tabs[self.active].layout.focus;
        match self.spawn_pane(id, &cwd, Program::Shell) {
            Ok(()) => {
                self.place_new_pane(target, axis, id);
                self.relayout();
                self.save();
            }
            Err(e) => self.status_msg = crate::entity::i18n::fill("split: {}", &[&e.to_string()]),
        }
    }

    fn close_focused(&mut self) {
        let id = self.tabs[self.active].layout.focus;
        if !self.panes.contains_key(&id) {
            return;
        }
        self.close_pane(id);
    }

    /// Chiude il terminale `id` («×» nell'intestazione o nella tab, menu, Ctrl+B x): se l'agente
    /// sta lavorando chiede conferma. Anche chiudendo l'ultimo terminale il workspace resta
    /// (vuoto), con i suoi file aperti.
    fn close_pane(&mut self, id: PaneId) {
        if !self.panes.contains_key(&id) {
            return;
        }
        let ok = self.confirm_busy(&[id], "Chiudere il terminale?", "Chiudi", |what| {
            crate::entity::i18n::fill("{}\n\nChiudere il terminale comunque?", &[what])
        });
        if ok {
            self.remove_pane(id);
        }
    }

    /// Invia in background il terminale `id` della pagina («–» nell'intestazione, menu): resta
    /// come tab nella barra in alto. Se era l'ultimo della pagina resta la foglia vuota.
    fn background_pane(&mut self, id: PaneId) {
        let Some(t) = self.tabs.iter().position(|t| t.layout.contains(id)) else { return };
        if !self.panes.contains_key(&id) {
            return;
        }
        if self.rename.as_ref().is_some_and(|r| r.id == id) {
            self.commit_rename();
        }
        let was_focus = self.tabs[t].layout.focus == id;
        let placeholder = self.alloc_id();
        if !self.tabs[t].send_to_background(id, placeholder) {
            return;
        }
        if let Some(p) = self.panes.get(&id) {
            p.focus_event(false);
        }
        if was_focus && t == self.active {
            if let Some(p) = self.focused() {
                p.focus_event(true);
            }
            // Con il browser aperto (o lo zoom) si vede solo il pane con il focus: va ridisegnato.
            let f = self.tabs[t].layout.focus;
            if let Some(p) = self.panes.get_mut(&f) {
                p.vt.refresh();
            }
        }
        self.status_msg = crate::entity::i18n::fill("«{}» è in background", &[&self.pane_name(id)]);
        self.relayout();
        self.update_title();
        self.save();
    }

    /// Riporta nella pagina, come terminale intero, il terminale in background `id` (click sulla
    /// sua tab, «Mostra»): affiancato a quello con il focus se c'è posto, altrimenti al suo posto
    /// (quello esce in background). Il terminale nel riquadro dei terminali in background diventa
    /// un terminale come gli altri.
    fn show_pane(&mut self, id: PaneId) {
        let tab = &mut self.tabs[self.active];
        if tab.deck == Some(id) {
            tab.deck = None;
            self.set_focus(id);
            self.save();
            self.invalidate();
            return;
        }
        if !tab.unpark(id) {
            return;
        }
        if let Some(p) = self.focused() {
            p.focus_event(false);
        }
        self.explorer.release_keyboard();
        let target = self.tabs[self.active].layout.focus;
        let axis = self.split_axis(target);
        self.place_new_pane(target, axis, id);
        self.tabs[self.active].layout.focus = id;
        if let Some(p) = self.panes.get_mut(&id) {
            p.vt.refresh();
        }
        if let Some(p) = self.focused() {
            p.focus_event(true);
        }
        self.relayout();
        self.update_title();
        self.save();
    }

    /// Click sulla tab di un terminale in background, «Sostituisci al terminale attivo»: prende la
    /// foglia di quello con il focus (che passa in background al suo posto fra le tab) e il
    /// focus. Se la pagina non ha terminali visibili entra come con «Mostra».
    fn swap_pane(&mut self, id: PaneId) {
        let tab = &self.tabs[self.active];
        if !tab.parked.contains(&id) {
            return;
        }
        if !self.panes.contains_key(&tab.layout.focus) {
            self.show_pane(id);
            return;
        }
        if let Some(p) = self.focused() {
            p.focus_event(false);
        }
        let Some(out) = self.tabs[self.active].swap_focused(id) else {
            if let Some(p) = self.focused() {
                p.focus_event(true);
            }
            return;
        };
        if let Some(p) = self.panes.get_mut(&id) {
            p.vt.refresh();
        }
        if let Some(p) = self.panes.get_mut(&out) {
            p.vt.refresh();
        }
        if let Some(p) = self.focused() {
            p.focus_event(true);
        }
        self.status_msg = crate::entity::i18n::fill("«{}» è in background", &[&self.pane_name(out)]);
        self.relayout();
        self.update_title();
        self.save();
    }

    /// Verso dello split per affiancare un terminale a `target`: accanto se il riquadro è più
    /// largo che alto, sotto altrimenti.
    fn split_axis(&self, target: PaneId) -> Axis {
        let rect = self.tabs[self.active].layout.rects(self.pane_area(), GAP).into_iter().find(|(p, _)| *p == target).map(|(_, r)| r);
        match rect {
            Some(r) if r.h > r.w => Axis::Horizontal,
            _ => Axis::Vertical,
        }
    }

    /// «Mostra i terminali in background»: porta nella pagina il riquadro con il primo terminale
    /// in background (piccole tab nell'intestazione per gli altri). Se c'è già, gli dà il focus.
    fn open_deck(&mut self) {
        let tab = &self.tabs[self.active];
        if let Some(d) = tab.deck {
            self.set_focus(d);
            return;
        }
        let Some(first) = tab.parked.iter().copied().find(|p| self.panes.contains_key(p)) else { return };
        self.show_pane(first);
        let tab = &mut self.tabs[self.active];
        if tab.layout.contains(first) {
            tab.deck = Some(first);
        }
        self.save();
        self.invalidate();
    }

    /// Piccola tab del riquadro: il riquadro passa al terminale in background `id`.
    fn deck_switch(&mut self, id: PaneId) {
        let tab = &mut self.tabs[self.active];
        if tab.deck == Some(id) {
            self.set_focus(id);
            return;
        }
        if !tab.parked.contains(&id) || tab.deck.is_none() {
            return;
        }
        if let Some(p) = self.focused() {
            p.focus_event(false);
        }
        self.explorer.release_keyboard();
        let tab = &mut self.tabs[self.active];
        if !tab.deck_switch(id) {
            return;
        }
        tab.layout.focus = id;
        if let Some(p) = self.panes.get_mut(&id) {
            p.vt.refresh();
        }
        if let Some(p) = self.focused() {
            p.focus_event(true);
        }
        self.relayout();
        self.update_title();
        self.save();
    }

    /// Mette un terminale nuovo nella pagina del workspace attivo: affiancato a `target` se c'è
    /// posto, cioè se nella pagina ci sono meno di `max_panes` terminali e lo split lascia a
    /// entrambi almeno `MIN_NEW_COLS` × `MIN_NEW_ROWS`. Altrimenti entra al posto di quello con il
    /// focus, che passa in una tab della barra in alto.
    fn place_new_pane(&mut self, target: PaneId, axis: Axis, id: PaneId) {
        if !self.panes.contains_key(&target) {
            // Schermata vuota o pagina senza terminali: il terminale prende il posto della foglia
            // segnaposto; quelli in background restano tali.
            let panes = &self.panes;
            let tab = &mut self.tabs[self.active];
            tab.layout = Layout::new(id);
            tab.parked.retain(|p| *p != id && panes.contains_key(p));
            tab.deck = None;
            return;
        }
        let max = self.config.max_panes.max(1);
        let count = self.tabs[self.active].layout.panes().len();
        let room = self.split_fits(target, axis);
        let tab = &mut self.tabs[self.active];
        if count < max && room {
            tab.layout.split(target, axis, id);
            return;
        }
        let out = tab.layout.focus;
        if tab.layout.replace_pane(out, id) {
            tab.parked.push(out);
            // Se usciva il terminale del riquadro, il riquadro non c'è più.
            tab.fix_deck();
            let name = self.pane_name(out);
            self.status_msg = if count >= max {
                crate::entity::i18n::fill("limite di {} terminali nella pagina: «{}» è passato in una tab", &[&max.to_string(), &name])
            } else {
                crate::entity::i18n::fill(
                    "spazio insufficiente per un altro terminale ({}×{}): «{}» è passato in una tab",
                    &[&format!("{MIN_NEW_COLS:.0}"), &format!("{MIN_NEW_ROWS:.0}"), &name],
                )
            };
        } else {
            tab.layout.split(target, axis, id);
        }
    }

    /// Lo split di `target` lungo `axis` lascia a entrambe le metà almeno la dimensione minima?
    fn split_fits(&self, target: PaneId, axis: Axis) -> bool {
        let layout = &self.tabs[self.active].layout;
        let Some((_, r)) = layout.rects(self.pane_area(), GAP).into_iter().find(|(p, _)| *p == target) else { return true };
        let min_w = MIN_NEW_COLS * self.renderer.cell_w + 4.0;
        let min_h = header::HEADER_H + MIN_NEW_ROWS * self.renderer.cell_h + 2.0;
        match axis {
            Axis::Vertical => (r.w - GAP) / 2.0 >= min_w && r.h >= min_h,
            Axis::Horizontal => r.w >= min_w && (r.h - GAP) / 2.0 >= min_h,
        }
    }

    fn remove_pane(&mut self, id: PaneId) {
        self.names.remove(&id);
        if self.rename.as_ref().is_some_and(|r| r.id == id) {
            self.rename = None;
        }
        // Il drop di PaneState termina il processo e chiude la pseudo console.
        self.panes.remove(&id);
        let Some(t) = self.tabs.iter().position(|t| t.contains(id)) else { return };
        // Terminale in tab: sparisce solo dalla barra. Nella pagina: il fratello prende il suo
        // posto; se era l'ultimo della pagina entra il primo di quelli in tab; se era l'ultimo
        // del workspace il workspace resta, vuoto (foglia senza terminale).
        let placeholder = self.alloc_id();
        if let Some(next) = self.tabs[t].drop_pane(id, placeholder)
            && let Some(p) = self.panes.get_mut(&next)
        {
            p.vt.refresh();
        }
        if !self.tabs[t].keep(|id| self.panes.contains_key(&id)) {
            // Segnaposto rimasto senza terminali (non dovrebbe capitare): via la tab.
            self.drop_workspace(t);
        }
        self.relayout();
        self.update_title();
        self.save();
    }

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

    /// `+`: nuova shell nella cartella del workspace attivo, split del pane attivo secondo la sua forma.
    fn new_shell(&mut self, program: Program) {
        self.new_shell_at(program, None);
    }

    /// Come `new_shell`, con una cartella di avvio diversa da quella del workspace (template).
    fn new_shell_at(&mut self, program: Program, cwd: Option<String>) {
        let layout = &self.tabs[self.active].layout;
        let target = layout.focus;
        let axis = layout
            .rects(self.pane_area(), GAP)
            .into_iter()
            .find(|(p, _)| *p == target)
            .map_or(Axis::Vertical, |(_, r)| workspace::split_axis(r.w, r.h));
        let ws_cwd = Some(self.tabs[self.active].cwd.clone())
            .filter(|c| !c.is_empty())
            .or_else(|| self.focused().map(|p| p.cwd.clone()))
            .unwrap_or_else(workspace::home);
        let cwd = match cwd {
            Some(c) => crate::boundary::system::programs::template_cwd(&c, &ws_cwd, &workspace::home()),
            None => ws_cwd,
        };
        let id = self.alloc_id();
        match self.spawn_pane(id, &cwd, program) {
            Ok(()) => {
                self.place_new_pane(target, axis, id);
                if self.tabs[self.active].name.is_empty() {
                    let names: Vec<String> = self.tabs.iter().map(|t| t.name.clone()).collect();
                    let refs: Vec<&str> = names.iter().map(String::as_str).collect();
                    self.tabs[self.active].name = workspace::default_name(&cwd, &refs);
                    self.tabs[self.active].cwd = cwd.clone();
                }
                self.set_focus(id);
                self.relayout();
                self.save();
            }
            Err(e) => self.status_msg = crate::entity::i18n::fill("nuova shell: {}", &[&e]),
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

    /// Porta in primo piano il pane indicato, cambiando tab se serve.
    fn reveal(&mut self, id: PaneId) {
        if let Some(t) = self.tabs.iter().position(|t| t.contains(id)) {
            if t != self.active {
                self.switch_tab(t);
            }
            self.set_focus(id);
        }
    }

    fn set_focus(&mut self, id: PaneId) {
        self.explorer.release_keyboard();
        if self.tabs[self.active].layout.focus == id {
            return;
        }
        // Terminale in background: torna nella pagina (affiancato se c'è posto).
        if self.tabs[self.active].parked.contains(&id) {
            self.show_pane(id);
            return;
        }
        if let Some(p) = self.focused() {
            p.focus_event(false);
        }
        self.tabs[self.active].layout.focus = id;
        if let Some(p) = self.focused() {
            p.focus_event(true);
        }
        // Con il browser aperto (o lo zoom) si vede solo il pane con il focus: cambia quello mostrato.
        if self.browser_shown || self.tabs[self.active].layout.zoomed {
            if let Some(p) = self.panes.get_mut(&id) {
                p.vt.refresh();
            }
            self.relayout();
            self.update_title();
        } else {
            self.invalidate();
        }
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

    fn drain_inbox(&mut self) {
        let focus = self.tabs[self.active].layout.focus;
        let mut title_dirty = false;
        let mut save = false;
        let mut prompt_due = false;
        let mut start_error = None;
        for (key, ev) in self.inbox.drain() {
            let id = PaneId(key);
            match ev {
                PtyEvent::Output(data) => {
                    // Caricamento SSH in corso su questo pane: l'output non va al VT.
                    let Some(data) = self.upload_filter(id, data) else { continue };
                    let Some(p) = self.panes.get_mut(&id) else { continue };
                    let res = p.vt.feed(&data);
                    // Risposte alle interrogazioni del programma (DA, colori, dimensioni...).
                    p.write(&res.replies);
                    let mut new_state = None;
                    let now = std::time::Instant::now();
                    for r in res.reports {
                        match r {
                            Report::Cwd(cwd) if cwd != p.cwd => {
                                p.cwd = cwd;
                                save = true;
                            }
                            Report::Cwd(_) | Report::Upload(_) => {}
                            Report::Status { state, app } => {
                                p.reported = true;
                                p.reported_app = app;
                                new_state = Some(state);
                            }
                            // Il programma (es. Claude Code con la sua selezione) copia: OSC 52.
                            Report::Clipboard(text) => {
                                if !clipboard::set_text(&text) {
                                    self.status_msg = crate::entity::i18n::tr("appunti occupati da un'altra applicazione: copia non riuscita").to_string();
                                }
                            }
                        }
                    }
                    if res.title_changed {
                        title_dirty |= id == focus;
                    }
                    if p.infers() {
                        // Schermo da rileggere (richiesta di permesso, domanda...) a breve.
                        p.infer.watch.touch(now);
                        if res.title_changed
                            && p.app() == Some("claude-code")
                            && let Some(st) = p.infer.on_title(&p.vt.title, p.state.as_deref(), now)
                        {
                            new_state = Some(st.map(str::to_string));
                        }
                        prompt_due = true;
                    }
                    if let Some(st) = new_state {
                        self.set_state(id, st);
                    }
                }
                // Il programma è uscito (es. `exit` nella shell): chiudi il pane.
                PtyEvent::Exited(code) => {
                    let Some(p) = self.panes.get(&id) else { continue };
                    // Uscito subito con un errore (es. `claude` non installato bene): il pane si
                    // chiude, quindi ciò che ha scritto si mostra in un messaggio.
                    if p.program != Program::Shell && p.started.elapsed() < START_FAIL {
                        start_error = start_failure(code, &p.vt.screen_rows()).or(start_error);
                    }
                    self.remove_pane(id);
                }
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
        if prompt_due {
            self.arm_prompt_timer();
        }
        self.upload_tick();
        self.update_ime_pos();
        // Eco di un tasto dopo una pausa: subito. Output continuo: al più un frame ogni
        // MIN_FRAME, il resto si accorpa nel frame successivo.
        let age = self.renderer.since_last_frame();
        if age >= MAX_FRAME_GAP && !self.win.is_minimized() {
            // Disegna adesso (paint convalida la finestra): niente attesa dietro altri messaggi.
            self.paint();
        } else if age >= MIN_FRAME {
            self.invalidate();
        } else {
            let ms = (MIN_FRAME - age).as_millis().max(1) as u32;
            self.win.set_timer(FRAME_TIMER, ms);
        }
        // Per ultimo: il messaggio è modale.
        if let Some(text) = start_error {
            let t = self.theme;
            let colors = PromptColors { bg: t.mantle, fg: t.fg, muted: t.muted, field: t.surface, accent: t.accent, warn: t.warn, err: t.err };
            self.win.message(&text, MessageKind::Error, colors);
        }
    }

    // ---------- stato "attende input" senza OSC 7501 (src/entity/term/prompt.rs, src/boundary/cli/hook.rs) ----------

    /// (Ri)programma il timer per la prossima lettura dello schermo, o lo ferma se non serve.
    fn arm_prompt_timer(&self) {
        let now = std::time::Instant::now();
        let next = self.panes.values().filter_map(|p| p.infer.watch.due).min();
        match next {
            Some(due) => {
                let ms = due.saturating_duration_since(now).as_millis().clamp(10, 5000) as u32;
                self.win.set_timer(TIMER_PROMPT, ms);
            }
            None => self.win.kill_timer(TIMER_PROMPT),
        }
    }

    /// Legge le ultime righe dei pane con una lettura in scadenza e aggiorna il loro stato.
    fn on_prompt_timer(&mut self) {
        let now = std::time::Instant::now();
        let mut changes = Vec::new();
        for (id, p) in self.panes.iter_mut() {
            if !p.infer.watch.is_due(now) {
                continue;
            }
            if !p.infers() {
                p.infer.watch.due = None;
                continue;
            }
            let seen = prompt::awaiting_input(&p.vt.bottom_text(prompt::SCAN_ROWS));
            if let Some(st) = p.infer.on_scan(seen, p.state.as_deref(), now) {
                changes.push((*id, st.map(str::to_string)));
            }
        }
        let any = !changes.is_empty();
        for (id, st) in changes {
            self.set_state(id, st);
        }
        self.arm_prompt_timer();
        if any {
            self.invalidate();
        }
    }

    /// Segnale da `spritzer.exe hook` (WM_COPYDATA) per il pane `pane`.
    fn on_hook(&mut self, pane: u32, sig: prompt::Signal) {
        let id = PaneId(pane);
        let Some(p) = self.panes.get_mut(&id) else { return };
        if p.reported {
            return; // il programma invia già OSC 7501
        }
        if let Some(st) = p.infer.on_hook(sig, p.state.as_deref()) {
            self.set_state(id, st.map(str::to_string));
            self.invalidate();
        }
    }

    /// Nuovo stato agente di un pane: suoni e flash della taskbar quando cambia.
    fn set_state(&mut self, id: PaneId, new_state: Option<String>) {
        let focus = self.tabs[self.active].layout.focus;
        let Some(pane) = self.panes.get_mut(&id) else { return };
        if pane.state == new_state {
            return;
        }
        pane.state = new_state;
        let watching = id == focus && self.win.is_foreground();
        let audible = !(self.config.sound_only_unfocused && watching);
        match pane.state.as_deref() {
            Some("blocked") => {
                self.win.flash_if_background();
                if audible {
                    sound::play(&self.config.sound_blocked);
                }
            }
            Some("done") if audible => sound::play(&self.config.sound_done),
            _ => {}
        }
    }

    fn update_title(&self) {
        let title = self.focused().map(|p| p.program.label().map_or_else(|| p.vt.title.clone(), str::to_string)).filter(|t| !t.is_empty());
        let text = match title {
            Some(t) => format!("{t} — Spritzer"),
            None => "Spritzer".to_string(),
        };
        self.win.set_title(&text);
    }

    // ---------- input ----------

    fn send_input(&mut self, bytes: &[u8]) {
        if bytes.is_empty() {
            return;
        }
        if let Some(p) = self.focused_mut() {
            p.vt.scroll_to_bottom();
            // Scrivere toglie la selezione (come negli altri terminali).
            p.vt.clear_selection();
            p.write(bytes);
            if p.state.as_deref() == Some("blocked") {
                p.infer.on_user_input();
            }
        }
    }

    fn on_key_down(&mut self, vk: u16) -> bool {
        if self.upload_key(vk) {
            return true;
        }
        // Esc annulla il trascinamento di una voce dell'albero.
        if vk == 0x1B && self.explorer.dragging().is_some() {
            self.explorer.take_dragged();
            self.eat_char();
            self.invalidate();
            return true;
        }
        // Esc annulla il trascinamento di una tab dei documenti (prima che si stacchi).
        if vk == 0x1B && self.explorer.cancel_tab_drag() {
            self.eat_char();
            self.invalidate();
            return true;
        }
        let Mods { ctrl, alt, shift, meta } = self.mods;
        let chord = Chord { ctrl, alt, shift, win: meta, vk };

        // Menu a comparsa aperto: la tastiera è sua (i caratteri non arrivano al terminale).
        if let Some((m, _)) = self.menu.as_mut() {
            let ev = m.key(vk);
            self.menu_event(ev);
            self.eat_char();
            return true;
        }
        // Popover «$env»: la tastiera va alle sue celle; i caratteri arrivano in on_char.
        if self.env.open {
            if !self.env_key(vk) {
                self.eat_char();
            }
            return true;
        }
        // Popup di scelta workspace: cattura la tastiera (frecce, Invio, Esc).
        if let Some(p) = self.ws_picker.as_mut() {
            let ev = p.key(vk);
            self.picker_event(ev);
            self.eat_char();
            return true;
        }
        // Launcher aperto: navigazione qui, il filtro arriva come carattere in on_char.
        if let Some(l) = self.launcher.as_mut() {
            use crate::entity::keys::{VK_DOWN, VK_END, VK_ESCAPE, VK_HOME, VK_NEXT, VK_PRIOR, VK_RETURN, VK_UP};
            if matches!(vk, VK_ESCAPE | VK_RETURN | VK_UP | VK_DOWN | VK_HOME | VK_END | VK_PRIOR | VK_NEXT) {
                let ev = l.key(vk);
                self.launcher_event(ev);
                self.eat_char();
            }
            return true;
        }
        // Ricerca nel workspace (src/control/app/finder_hooks.rs): popup aperti, doppio Shift,
        // find-file e find-in-files (anche con l'editor attivo).
        if self.finders_key_down(vk) {
            return true;
        }
        // Ricerca aperta (src/control/app/search.rs): navigazione qui, il testo arriva in on_char.
        if self.search.is_some() {
            match vk {
                0x1B => self.close_search(),
                0x0D => {
                    if let Some(s) = self.search.as_mut() {
                        s.next();
                    }
                    self.scroll_to_match();
                }
                0x26 => {
                    if let Some(s) = self.search.as_mut() {
                        s.prev();
                    }
                    self.scroll_to_match();
                }
                0x28 => {
                    if let Some(s) = self.search.as_mut() {
                        s.next();
                    }
                    self.scroll_to_match();
                }
                0x08 => {
                    if let Some(s) = self.search.as_mut() {
                        s.pop_char();
                    }
                    self.scroll_to_match();
                }
                _ => return true,
            }
            self.eat_char();
            self.invalidate();
            return true;
        }
        if self.rename.is_some() {
            // La tastiera va all'intestazione; i caratteri arrivano in on_char.
            match vk {
                0x0D => self.commit_rename(),
                0x1B => self.rename = None,
                // Frecce, Home, Fine: tolgono la selezione (il cursore resta in fondo).
                0x23 | 0x24 | 0x25 | 0x27 => {
                    if let Some(r) = self.rename.as_mut() {
                        r.deselect();
                    }
                    self.invalidate();
                    return true;
                }
                _ => return true,
            }
            self.eat_char();
            self.invalidate();
            return true;
        }
        if self.settings.is_some() {
            return self.settings_key(vk);
        }
        // Pannello consumo aperto: cattura la tastiera (Esc chiude, frecce scorrono).
        if self.usage_panel.is_open() {
            self.usage_panel.key(vk);
            self.eat_char();
            self.invalidate();
            return true;
        }
        // Dettaglio di un subagent: Esc chiude, Invio apre il transcript.
        if self.subs.panel.is_open() {
            self.sub_panel_key(vk);
            self.eat_char();
            self.invalidate();
            return true;
        }
        // Pannello errori browser: Esc chiude, Invio inoltra, frecce scorrono.
        if self.browser_errors.is_open() {
            match vk {
                0x1B => self.browser_errors.close(),
                0x0D => self.forward_errors(),
                _ => self.browser_errors.key(vk),
            }
            self.eat_char();
            self.invalidate();
            return true;
        }
        // Formattazione del documento nell'editor (`format-document`, Ctrl+Shift+L di default):
        // prima dell'editor, che altrimenti scarterebbe la scorciatoia tra i Ctrl sconosciuti.
        if !self.prefix
            && self.keymap.direct(chord) == Some(Action::FormatDocument)
            && self.explorer.focus_editor()
        {
            self.run_action(Action::FormatDocument);
            self.eat_char();
            self.invalidate();
            return true;
        }
        // Tab dei documenti del pannello dell'editor (`close-file-tab`, `next-file-tab`,
        // `prev-file-tab`, `open-to-side`: Ctrl+W, Ctrl+Tab, Ctrl+Shift+Tab, Ctrl+\ di default):
        // solo con il pannello attivo; altrimenti gli stessi tasti vanno al terminale.
        if !self.prefix
            && self.explorer.focus_editor()
            && let Some(a @ (Action::CloseFileTab | Action::NextFileTab | Action::PrevFileTab | Action::OpenToSide)) = self.keymap.direct(chord)
        {
            self.run_action(a);
            self.eat_char();
            return true;
        }
        // Editor attivo (src/boundary/ui/explorer): i tasti vanno al file, tranne il prefix e le scorciatoie dell'app.
        if !self.prefix
            && !self.keymap.is_prefix(chord)
            && let Some(eat) = self.explorer.key(vk)
        {
            if eat {
                self.eat_char();
            }
            // Menu aperto dalla tastiera (Shift+F10 sui risultati SQL).
            if let Some((menu, mx, my)) = self.explorer.take_menu() {
                self.open_menu(menu, MenuCtx::ApiForm, mx, my);
            }
            self.relayout();
            return true;
        }
        // Impostazioni (Ctrl+, di default): scorciatoia diretta valida anche col prefix attivo.
        if self.keymap.direct(chord) == Some(Action::Settings) {
            self.run_action(Action::Settings);
            self.eat_char();
            return true;
        }

        // Prefix (default Ctrl+B).
        if self.keymap.is_prefix(chord) && !self.prefix {
            self.prefix = true;
            self.eat_char();
            self.status_msg = self.keymap.hint();
            self.invalidate();
            return true;
        }
        if self.prefix {
            // Accordi dopo il prefix (frecce, Alt+frecce, Ctrl+B...); i caratteri arrivano
            // come WM_CHAR (dipendono dal layout di tastiera).
            if let Some(a) = self.keymap.prefix_chord(chord) {
                self.prefix = false;
                self.status_msg.clear();
                self.run_action(a);
                self.eat_char();
                self.explorer.focus_editor();
                self.invalidate();
                return true;
            }
            return false;
        }

        // Copy mode (src/control/app/selection.rs): i suoi tasti hanno la precedenza sulle scorciatoie.
        let sel = self.selection_key(vk);
        if sel == Some(true) {
            return true;
        }
        // Scorciatoie dirette (copia/incolla, font, scrollback...). Quelle delle tab dei documenti
        // valgono solo con il pannello dell'editor attivo (sopra): qui il tasto va al terminale.
        if let Some(a) = self.keymap.direct(chord).filter(|a| !matches!(a, Action::CloseFileTab | Action::NextFileTab | Action::PrevFileTab | Action::OpenToSide)) {
            self.run_action(a);
            self.eat_char();
            return true;
        }
        if let Some(handled) = sel {
            return handled;
        }

        // `Shift+Invio`: a capo senza inviare (opzione `shift_enter`). Con il protocollo kitty attivo
        // lo codifica l'encoder (`CSI 13;2u`), altrimenti si mandano i byte scelti (`ESC CR`).
        let shift_enter = vk == crate::entity::keys::VK_RETURN && shift && !ctrl && !alt;
        if shift_enter {
            use crate::entity::config::ShiftEnterSeq;
            let Some(p) = self.panes.get(&self.tabs[self.active].layout.focus) else { return false };
            let kitty = p.vt.terminal().kitty_keyboard_flags().is_ok_and(|f| !f.is_empty());
            if let ShiftEnterSeq::Bytes(b) = self.config.shift_enter.sequence(kitty) {
                self.send_input(b);
                self.eat_char();
                return true;
            }
        }
        // Ctrl+S e Ctrl+X in una ConPTY: da 0x13/0x18 nudi conhost non ricostruisce il tasto
        // (Claude Code li ignora), quindi si manda l'evento completo in win32-input-mode
        // (pressione e rilascio), come Windows Terminal. La sandbox Linux non è ConPTY.
        if ctrl && !alt && let Some(seq) = win32_ctrl_seq(vk, shift) {
            let focus = self.tabs[self.active].layout.focus;
            if self.panes.get(&focus).is_some_and(|p| matches!(p.pty, PaneIo::Pty(_))) {
                self.send_input(&seq);
                self.eat_char();
                return true;
            }
        }
        // Tasti speciali codificati da libghostty-vt (rispetta app-cursor, kitty, ecc.).
        let Some(k) = (if shift_enter { Some(key::Key::Enter) } else { special_key(vk, shift) }) else { return false };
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

    /// Esegue un comando della keymap (dopo il prefix o da scorciatoia diretta).
    fn run_action(&mut self, a: Action) {
        let focus = |d: Dir, app: &mut App| {
            let before = app.tabs[app.active].layout.focus;
            if app.tabs[app.active].layout.focus_dir(d) {
                let after = app.tabs[app.active].layout.focus;
                app.tabs[app.active].layout.focus = before;
                app.set_focus(after);
            }
        };
        let resize = |d: Dir, app: &mut App| {
            app.tabs[app.active].layout.resize_focused(d, 0.05);
            app.relayout();
            app.save();
        };
        match a {
            Action::SplitVertical => self.split(Axis::Vertical),
            Action::SplitHorizontal => self.split(Axis::Horizontal),
            Action::FocusLeft => focus(Dir::Left, self),
            Action::FocusRight => focus(Dir::Right, self),
            Action::FocusUp => focus(Dir::Up, self),
            Action::FocusDown => focus(Dir::Down, self),
            Action::ResizeLeft => resize(Dir::Left, self),
            Action::ResizeRight => resize(Dir::Right, self),
            Action::ResizeUp => resize(Dir::Up, self),
            Action::ResizeDown => resize(Dir::Down, self),
            Action::Zoom => {
                self.tabs[self.active].layout.toggle_zoom();
                self.relayout();
            }
            Action::ClosePane => self.close_focused(),
            Action::SwapPane => {
                self.tabs[self.active].layout.swap_focused(true);
                self.relayout();
                self.save();
            }
            Action::NewTab => self.new_tab(),
            Action::NextTab => {
                self.switch_tab((self.active + 1) % self.tabs.len());
                self.save();
            }
            Action::PrevTab => {
                self.switch_tab((self.active + self.tabs.len() - 1) % self.tabs.len());
                self.save();
            }
            Action::GotoTab(i) => {
                self.switch_tab(i as usize);
                self.save();
            }
            Action::CloseTab => self.close_tab(),
            Action::Explorer => self.toggle_explorer(),
            Action::Workspaces => self.toggle_ws_picker(),
            Action::Settings => self.open_settings(),
            Action::Usage => self.usage_panel.toggle(),
            Action::Launcher => self.open_launcher(),
            Action::CopyMode => self.enter_copy_mode(),
            // Comprime/espande la sidebar, oppure la nasconde/mostra.
            Action::SidebarCollapse | Action::SidebarHide => {
                if a == Action::SidebarCollapse {
                    self.sidebar.toggle_collapse();
                } else {
                    self.sidebar.toggle_hidden();
                }
                let hint = self.keymap.sidebar_hint();
                self.status_msg = crate::entity::i18n::fill(
                    "sidebar {}  ·  {}",
                    &[crate::entity::i18n::tr(self.sidebar.label()), &hint],
                );
                self.relayout();
                self.save();
            }
            Action::SendPrefix => {
                if let Some(b) = self.keymap.prefix_byte() {
                    self.send_input(&[b]);
                }
            }
            Action::CopySelection => {
                self.copy_selection();
            }
            Action::CopyOrInterrupt => {
                if !self.copy_selection() {
                    self.send_input(&[0x03]);
                }
            }
            Action::SelectAll => self.select_all(),
            Action::Search => self.open_search(),
            Action::Paste => self.paste(),
            Action::FontBigger | Action::FontSmaller | Action::FontReset => {
                // Col pannello dei file attivo lo zoom tocca solo il render del file (editor,
                // anteprima, immagini); il font dei terminali non cambia.
                if self.explorer.focus_editor() {
                    let z = match a {
                        Action::FontBigger => self.explorer.zoom() * 1.1,
                        Action::FontSmaller => self.explorer.zoom() / 1.1,
                        _ => 1.0,
                    };
                    self.explorer.set_zoom(z);
                    self.status_msg = format!("zoom del file: {:.0}%", self.explorer.zoom() * 100.0);
                    // È la stessa grandezza della riga «Testo dell'editor» delle impostazioni.
                    self.config.editor_zoom = self.explorer.zoom();
                    let _ = self.config.save();
                    self.invalidate();
                    return;
                }
                let size = match a {
                    Action::FontBigger => self.renderer.font_size() + 1.0,
                    Action::FontSmaller => self.renderer.font_size() - 1.0,
                    _ => 11.0,
                };
                let _ = self.renderer.set_font_size(size);
                self.config.font_size = self.renderer.font_size();
                let _ = self.config.save();
                self.relayout();
            }
            Action::ScrollPageUp | Action::ScrollPageDown => {
                if let Some(p) = self.focused_mut() {
                    let rows = p.vt.size().1 as isize;
                    p.vt.scroll(if a == Action::ScrollPageUp { -rows } else { rows });
                    p.vt.refresh();
                }
                self.invalidate();
            }
            Action::BrowserForwardNotes => self.forward_notes(),
            Action::BrowserErrors => {
                self.browser_errors.toggle();
                self.invalidate();
            }
            Action::BrowserOpenClipboard => self.browser_open_clipboard(),
            Action::BrowserAnnotate => browser::toggle_annotation(),
            Action::FormatDocument => {
                self.explorer.format_doc();
                self.invalidate();
            }
            Action::CloseFileTab => {
                self.explorer.close_active_tab();
                self.relayout();
            }
            Action::NextFileTab | Action::PrevFileTab => {
                self.explorer.cycle_tab(a == Action::NextFileTab);
                self.relayout();
            }
            Action::FindFile => self.open_file_finder(),
            Action::FindInFiles => self.open_text_finder(),
            Action::OpenToSide => {
                self.explorer.open_to_side();
                self.relayout();
            }
        }
    }

    fn on_char(&mut self, unit: u16, sys: bool) {
        if self.upload_blocks_input() {
            return;
        }
        // Popup di scelta workspace aperto: i caratteri non vanno da nessuna parte.
        if self.ws_picker.is_some() {
            return;
        }
        // Popover «$env»: i caratteri vanno alla cella con il fuoco.
        if self.env.open {
            if !sys && self.menu.is_none() && let Some(c) = char::from_u32(unit as u32) {
                self.env_char(c);
            }
            return;
        }
        // Editor delle connessioni SSH/SQL: i caratteri vanno al campo o alla ricerca.
        if let Some(p) = self.conn_page() {
            if !sys && let Some(c) = char::from_u32(unit as u32) {
                self.conn_char(p, c);
            }
            return;
        }
        // Editor attivo (src/boundary/ui/explorer): i caratteri vanno al file (anche le coppie surrogate).
        if self.rename.is_none() && self.settings.is_none() && self.menu.is_none() && self.launcher.is_none() && !self.finders_open() && !self.prefix && !sys && self.explorer.char_unit(unit) {
            self.invalidate();
            return;
        }
        // Il terminale riceve UTF-8: ricompone le coppie surrogate (emoji, caratteri CJK rari).
        let unit32 = match unit {
            0xD800..=0xDBFF => {
                self.high_surrogate = Some(unit);
                return;
            }
            0xDC00..=0xDFFF => match self.high_surrogate.take() {
                Some(hi) => 0x10000 + (((hi as u32) - 0xD800) << 10) + (unit as u32 - 0xDC00),
                None => return,
            },
            _ => {
                self.high_surrogate = None;
                unit as u32
            }
        };
        let Some(c) = char::from_u32(unit32) else { return };
        if !sys && self.finders_char(c) {
            return;
        }
        if let Some(l) = self.launcher.as_mut() {
            if !sys && l.char(c) {
                self.invalidate();
            }
            return;
        }
        // Ricerca aperta: il testo va al filtro (non al terminale).
        if self.search.is_some() {
            if !sys && !c.is_control() {
                if let Some(s) = self.search.as_mut() {
                    s.push_char(c);
                }
                self.scroll_to_match();
            }
            self.invalidate();
            return;
        }
        if let Some(r) = self.rename.as_mut() {
            if let RenameKey::None = r.on_char(c) {
                self.invalidate();
            }
            return;
        }
        if self.prefix {
            self.prefix = false;
            self.status_msg.clear();
            if let Some(a) = self.keymap.prefix_char(c) {
                self.run_action(a);
            }
            self.explorer.focus_editor();
            self.invalidate();
            return;
        }
        if self.copy_mode_char(c) {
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
    fn on_wheel(&mut self, delta: i32, x: f32, y: f32) {
        if let Some((m, _)) = self.menu.as_mut() {
            // Le liste lunghe (es. i temi) scorrono.
            if m.wheel(x, y, delta) {
                self.invalidate();
            }
            return;
        }
        if self.finders_wheel(delta) {
            return;
        }
        if let Some(l) = self.launcher.as_mut() {
            l.wheel(delta);
            self.invalidate();
            return;
        }
        if self.settings.is_some() {
            if let Some(p) = self.conn_page() {
                self.conn_wheel(p, x, y, delta);
            }
            return;
        }
        if self.env.open {
            self.env_wheel(delta);
            return;
        }
        if self.usage_panel.is_open() {
            self.usage_panel.wheel(delta);
            self.invalidate();
            return;
        }
        if self.browser_errors.is_open() {
            self.browser_errors.wheel(delta);
            self.invalidate();
            return;
        }
        if self.subs.panel.is_open() {
            return;
        }
        if self.explorer.wheel(x, y, delta) {
            self.invalidate();
            return;
        }
        let area = self.pane_area();
        let layout = self.shown().into_owned();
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
        let Some(text) = clipboard::get_text() else { return };
        self.paste_text(&text);
    }

    /// Incolla `text` nel pane con focus, con bracketed paste se il programma lo richiede.
    fn paste_text(&mut self, text: &str) {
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

    /// Inoltra le note del browser di debug all'agente della shell attiva.
    fn forward_notes(&mut self) {
        let notes = browser::notes_markdown();
        if notes.is_empty() {
            self.status_msg = "nessuna nota".to_string();
            self.invalidate();
            return;
        }
        self.paste_text(&notes);
    }

    /// Inoltra gli errori di console e rete del browser all'agente della shell attiva.
    fn forward_errors(&mut self) {
        let errors = browser::console_errors();
        if errors.is_empty() {
            self.status_msg = "nessun errore".to_string();
            self.invalidate();
            return;
        }
        let text = errors.join("\r\n");
        self.paste_text(&text);
    }

    /// Apre il browser interno sull'URL negli appunti.
    fn browser_open_clipboard(&mut self) {
        let Some(url) = clipboard::get_text() else { return };
        let url = url.trim();
        if url.is_empty() {
            return;
        }
        let cwd = self.focused().map(|p| p.cwd.clone()).unwrap_or_default();
        browser::open(url, &cwd);
    }

    // ---------- ricerca (src/control/app/search.rs) ----------

    /// `Ctrl+Shift+F`: apre la barra di ricerca sul pane con focus.
    fn open_search(&mut self) {
        let rows = self.focused().map(|p| p.vt.screen_rows()).unwrap_or_default();
        self.search = Some(search::Search::new(rows));
        self.invalidate();
    }

    fn close_search(&mut self) {
        self.search = None;
        self.invalidate();
    }

    /// Porta il viewport sull'occorrenza corrente della ricerca.
    fn scroll_to_match(&mut self) {
        let Some((row, _)) = self.search.as_ref().and_then(|s| s.current()) else { return };
        if let Some(p) = self.focused_mut() {
            p.vt.scroll_to_row(row as usize);
            p.vt.refresh();
        }
    }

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

    fn paint(&mut self) {
        // Workspace aperti e attivo → indici di ricerca (src/control/app/index_glue.rs); costa
        // pochissimo se non è cambiato nulla.
        self.index_sync();
        // Tema o font cambiati: anche le finestre dei documenti staccati (src/control/app/dock_glue.rs).
        self.dock_look_changed();
        // Anteprima del tema mentre si scorre il menu dei temi (src/control/app/general_settings.rs).
        self.general_theme_preview();
        // Scheda del pannello impostazioni (src/control/app/conn_editor.rs): prima dei prestiti del frame.
        let settings_view = self.conn_page().map(|p| self.conn_view(p));
        // Menu, launcher o pannelli aperti sopra il browser: il browser lascia libere quelle aree.
        self.sync_browser_cutouts();
        // Git: cartella del pane attivo e dei workspace al thread di aggiornamento (src/control/app/git_glue.rs).
        let git_cwd = self.focused().map(|p| p.cwd.clone()).unwrap_or_default();
        self.sync_git(&git_cwd);
        self.sync_sessions();
        // Barra consumo: aggiorna il pane osservato; se compare/sparisce, ricalcola le griglie.
        if self.usage.sync(self.usage_target()) {
            self.relayout();
        }
        // Subagent: pane con Claude Code da osservare (src/control/app/subagent_glue.rs).
        self.sync_subagents();
        let usage_bar = self.usage_strip().zip(self.usage_target()).map(|(r, tg)| self.usage.view(r, tg.agent, &self.config));
        let area = self.pane_area();
        let rects = self.shown().rects(area, GAP);
        let focus = self.tabs[self.active].layout.focus;
        let multi = rects.len() > 1;
        let (client_w, client_h) = self.client_dip();
        let status = self.status_line();
        let tab_bar = self.tab_bar();
        let agents_w = self.agents_w();
        let sidebar = self.sidebar;
        let left_edge_hi = if self.left_drag || self.left_edge_hover { self.left_edge() } else { None };
        let menu = self.menu.as_ref().map(|(m, _)| m);
        let ws_picker = self.ws_picker.as_ref();
        let ws_sel = self.ws_selector_rect();
        let ws_label = self.ws_label_rect();
        let ws_sel_hover = self.ws_sel_hover;
        let (ws_add_hover, ws_close_hover, ws_gear_hover) = (self.ws_add_hover, self.ws_close_hover, self.ws_gear_hover);
        let ws_gear = self.ws_gear_rect();
        let empty = self.empty_state();
        let ws_closable = !empty && self.tabs[self.active].keep(|id| self.panes.contains_key(&id));
        let no_terminals = !empty && self.active_without_terminals();
        let ws_letter = self.ws_letter_rect();
        let (ws_name, ws_folder, ws_dot) = if ws_sel.w > 0.0 && empty {
            (crate::entity::i18n::tr("nessun workspace").to_string(), String::new(), None)
        } else if ws_sel.w > 0.0 || ws_letter.w > 0.0 {
            let tab = &self.tabs[self.active];
            let ids = tab.all_panes();
            let urgent = workspace::urgent(ids.iter().filter_map(|id| self.panes.get(id).and_then(|p| p.state.as_deref())));
            (tab.name.clone(), workspace::short_path(&tab.cwd, &workspace::home()), state_color(self.theme, urgent))
        } else {
            (String::new(), String::new(), None)
        };
        let launcher = self.launcher.as_ref();
        let (ff, tf, sym) = (&self.ff, &self.tf, &self.sym);
        let search = self.search.as_ref();
        let link_hover = self.link_hover.as_ref();
        let ime = self.ime.as_ref();
        let agent_rows = if agents_w > 0.0 { self.agent_rows() } else { Vec::new() };
        let agents_bottom = area.y + area.h;
        let panes = &self.panes;
        let t = self.theme;
        let names: Vec<(PaneId, String)> = rects.iter().map(|(id, _)| (*id, self.pane_name(*id))).collect();
        // Il browser di debug mostra dove andrà il testo di "Invia all'agente".
        browser::set_agent_target(&self.pane_name(self.tabs[self.active].layout.focus));
        let renaming = self.rename.as_ref().map(|r| (r.id, r.text.clone(), r.selected));
        // Riquadro dei terminali in background e terminali solo in background.
        let deck = self.tabs[self.active].deck;
        let (deck_ids, deck_labels) = self.deck_labels();
        let header_hover = self.header_hover;
        let upload_view = self.upload_view();
        let tab_close_hover = self.tab_close_hover;
        let parked_now: Vec<PaneId> = self.tabs[self.active].parked.clone();
        let all_background = !empty
            && !self.tabs[self.active].layout.panes().iter().any(|p| self.panes.contains_key(p))
            && parked_now.iter().any(|p| self.panes.contains_key(p));
        let usage_panel = self.usage_panel.view(&self.config, client_w, client_h);
        let settings = self.settings.map(|_| self.settings_rect());
        let settings_tabs = settings.map(|r| (self.settings_page, self.settings_tab_rects(r)));
        let settings_title = if self.settings_page == SETTINGS_PAGE_WORKSPACE { self.ws_settings_title() } else { "Impostazioni".to_string() };
        let browser_errors_view = self.browser_errors.view(&browser::console_errors(), client_w, client_h);
        let sub_panel_view = self.sub_panel_view(client_w, client_h);
        // Radice dell'albero: cartella del pane attivo, o del workspace se non ha terminali.
        let explorer_cwd = self
            .focused()
            .map(|p| p.cwd.clone())
            .filter(|c| !c.is_empty())
            .unwrap_or_else(|| if empty { String::new() } else { self.tabs[self.active].cwd.clone() });
        self.explorer.sync(&explorer_cwd);
        self.fswatch.set_root(self.explorer.watched_root());
        let tip = self.tip.shown.clone();
        let update_badge = self.update_badge();
        let index_badge = self.index_badge();
        // Pannello della coda delle indicizzazioni (src/control/app/index_queue_glue.rs).
        let index_queue = self.iq_view();
        let queue_view = self.upload_rect();
        let drop_pane = self.tree_drop_pane();
        // Pulsante e popover «$env» (src/control/app/env_glue.rs).
        let env_btn = self.env_button_rect();
        let env_label = self.env_button_label();
        let env_outdated = self.env_outdated_panes();
        let env_in_use = self.config.agent_env.active_count() > 0;
        let env_layout = self.env.open.then(|| self.env_layout());
        let (env_dup_c, env_dup_p) = if self.env.open { self.env_dups() } else { (Vec::new(), Vec::new()) };
        let env_view = {
            let e = &self.config.agent_env;
            crate::boundary::ui::env_popover::View {
                profile: e.active_profile().map(|p| p.name.as_str()),
                common: &e.vars,
                profile_vars: e.active_profile().map(|p| p.vars.as_slice()),
                dup_common: &env_dup_c,
                dup_profile: &env_dup_p,
                outdated: env_outdated.len(),
            }
        };
        let env_pop = &self.env;
        let explorer = &mut self.explorer;
        let _ = self.renderer.frame(self.win, hex(t.base), |d| {
            // Riga «WORKSPACE» con il pulsante «/»; in compressa resta la striscia col ».
            if ws_label.w > 0.0 {
                d.fill(ws_label.x, ws_label.y, ws_label.w, ws_label.h, hex(t.mantle));
                d.fill(ws_label.x, ws_label.y + ws_label.h - 1.0, ws_label.w, 1.0, hex(t.surface));
                if sidebar.collapsed {
                    let g = "»";
                    let gw = d.r.ui_text_width(g);
                    d.icon(g, (ws_label.w - gw) / 2.0, ws_label.y + 6.0, ws_label.w, 20.0, hex(t.muted));
                } else {
                    d.ui_text(crate::entity::i18n::tr("WORKSPACE"), ws_label.x + 12.0, ws_label.y + 6.0, ws_label.w - 44.0 - WS_BTN_W, 20.0, hex(t.muted));
                    // «+»: nuovo workspace (cartella, poi programma).
                    let ax = ws_label.x + ws_label.w - 30.0 - WS_BTN_W;
                    if ws_add_hover {
                        d.fill(ax, ws_label.y + 3.0, WS_BTN_W, ws_label.h - 7.0, hex(t.surface));
                    }
                    d.icon("+", ax + 7.0, ws_label.y + 4.0, WS_BTN_W, 20.0, hex(if ws_add_hover { t.fg } else { t.muted }));
                    d.icon("«", ws_label.x + ws_label.w - 24.0, ws_label.y + 4.0, ws_label.w, 20.0, hex(t.muted));
                }
            }
            // Colonna compressa: iniziale del workspace attivo in un riquadro con l'accento e pallino di stato.
            if ws_letter.w > 0.0 {
                d.fill(ws_letter.x, ws_letter.y, ws_letter.w, ws_letter.h, hex(t.accent));
                let letter: String = ws_name.chars().next().map(|c| c.to_uppercase().collect()).unwrap_or_else(|| "?".into());
                let lw = d.r.ui_text_width(&letter);
                d.ui_text(&letter, ws_letter.x + (ws_letter.w - lw) / 2.0, ws_letter.y + 4.0, ws_letter.w, 20.0, hex(t.base));
                if let Some(c) = ws_dot {
                    d.fill(ws_letter.x + ws_letter.w - 7.0, ws_letter.y - 3.0, 9.0, 9.0, c);
                }
            }
            // Selettore del workspace sotto l'etichetta (apre il popup con la lista).
            if ws_sel.w > 0.0 {
                d.fill(ws_sel.x, ws_sel.y, ws_sel.w, ws_sel.h, hex(t.mantle));
                d.fill(ws_sel.x, ws_sel.y + ws_sel.h - 1.0, ws_sel.w, 1.0, hex(t.surface));
                if ws_sel_hover {
                    d.fill(ws_sel.x, ws_sel.y, ws_sel.w, ws_sel.h - 1.0, hex(t.surface).with_alpha(0.4));
                }
                d.icon("▾", ws_sel.x + 10.0, ws_sel.y + 8.0, 16.0, 20.0, hex(t.muted));
                d.fill(ws_sel.x + 28.0, ws_sel.y + 14.0, 8.0, 8.0, ws_dot.unwrap_or(hex(t.muted)));
                // Con la «×» il testo si ferma prima del pulsante.
                let text_end = if ws_gear.w > 0.0 { ws_gear.x - 2.0 } else { ws_sel.x + ws_sel.w - if ws_closable { WS_BTN_W + 6.0 } else { 0.0 } };
                let name_max = (text_end - ws_sel.x - 52.0).max(40.0);
                let name = workspace::fit_text(&ws_name, name_max, |s: &str| d.r.ui_text_width(s));
                let name_w = d.r.ui_text_width(&name);
                d.push_clip(ws_sel.x, ws_sel.y, text_end - ws_sel.x - 1.0, ws_sel.h - 1.0);
                d.ui_text(&name, ws_sel.x + 42.0, ws_sel.y + 8.0, name_max, 20.0, hex(if empty { t.muted } else { t.fg }));
                let fx = ws_sel.x + 42.0 + name_w + 10.0;
                // Il percorso si accorcia con «…» all'inizio; se non ci sta nemmeno così, sparisce.
                let folder = workspace::fit_path(&ws_folder, text_end - 10.0 - fx, |s: &str| d.r.ui_text_width(s));
                if fx + 24.0 < text_end - 10.0 && folder.chars().count() > 1 {
                    d.ui_text(&folder, fx, ws_sel.y + 9.0, text_end - 10.0 - fx, 18.0, hex(t.muted));
                }
                d.pop_clip();
                // Ingranaggio: impostazioni del workspace attivo.
                if ws_gear.w > 0.0 {
                    if ws_gear_hover {
                        d.fill(ws_gear.x, ws_sel.y + 6.0, WS_BTN_W, ws_sel.h - 13.0, hex(t.surface));
                    }
                    d.icon("⚙", ws_gear.x + 5.0, ws_sel.y + 8.0, WS_BTN_W, 20.0, hex(if ws_gear_hover { t.fg } else { t.muted }));
                }
                // «×»: chiude il workspace attivo (rossa sotto il puntatore).
                if ws_closable {
                    let cx = ws_sel.x + ws_sel.w - WS_BTN_W - 4.0;
                    if ws_close_hover {
                        d.fill(cx, ws_sel.y + 6.0, WS_BTN_W, ws_sel.h - 13.0, hex(t.surface));
                    }
                    d.icon("×", cx + 7.0, ws_sel.y + 8.0, WS_BTN_W, 20.0, hex(if ws_close_hover { t.err } else { t.muted }));
                }
            }
            // Barra delle tab.
            d.fill(0.0, 0.0, client_w, TAB_H, hex(t.mantle));

            // Una tab per terminale del workspace attivo; selezionata quella con il focus.
            for (id, label, r) in &tab_bar.tabs {
                let sel = *id == focus;
                // In background: fondo più scuro con un filo, per distinguerla da quelle in pagina.
                let bg = parked_now.contains(id);
                d.fill(r.x, r.y, r.w, r.h, if sel { hex(t.surface) } else if bg { hex(t.mantle) } else { hex(t.bg) });
                if bg {
                    d.outline(r.x, r.y, r.w, r.h, hex(t.surface), 1.0);
                }
                if sel {
                    d.fill(r.x, r.y + r.h - 2.0, r.w, 2.0, hex(t.accent));
                }
                // Pallino col colore dello stato dell'agente nel terminale.
                if let Some(c) = state_color(t, panes.get(id).and_then(|p| p.state.as_deref())) {
                    d.fill(r.x + 7.0, r.y + r.h / 2.0 - 3.0, 6.0, 6.0, c);
                }
                let fg = if sel { hex(t.fg) } else { hex(t.muted) };
                let cr = tab_close_rect(*r);
                d.push_clip(r.x, r.y, (cr.x - r.x).max(0.0), r.h);
                // Segno del terminale: distingue queste tab da quelle dei documenti nel pannello
                // dell'editor (che hanno il segno del tipo di file).
                crate::boundary::ui::icons::terminal_glyph(d, r.x + 17.0, r.y + (r.h - 12.0) / 2.0, 12.0, fg.with_alpha(0.8));
                d.ui_text(label, r.x + 33.0, r.y + 4.0, r.w - 33.0, r.h, fg);
                d.pop_clip();
                // «×»: chiude il terminale (rossa sotto il puntatore).
                let over = tab_close_hover == Some(*id);
                if over {
                    d.fill(cr.x, cr.y + 4.0, cr.w, cr.h - 8.0, hex(t.base));
                }
                let gw = d.r.ui_text_width("×");
                d.icon("×", cr.x + (cr.w - gw) / 2.0, r.y + 4.0, cr.w, r.h, hex(if over { t.err } else { t.muted }));
            }
            // Terminali che non ci stanno: pulsante del menu con tutti i terminali.
            if let Some((r, hidden)) = &tab_bar.more {
                d.fill(r.x, r.y, r.w, r.h, hex(t.bg));
                d.ui_text(&format!("» {hidden}"), r.x + 8.0, r.y + 4.0, r.w - 8.0, r.h, hex(t.fg));
            }
            let end = tab_bar.end;
            d.icon("+", end + 10.0, 5.0, PLUS_W, TAB_H, hex(t.muted));
            d.icon("▾", end + PLUS_W + 4.0, 5.0, MENU_W, TAB_H, hex(t.muted));

            // Colonna destra: agenti in alto (la sezione git la disegna l'explorer in fondo).
            if agents_w > 0.0 {
                let r = Rect::new(client_w - agents_w, TAB_H, agents_w, (agents_bottom - TAB_H).max(0.0));
                workspace::draw_agents(d, t, sidebar, r, &agent_rows);
            }

            for (id, r) in &rects {
                let Some(p) = panes.get(id) else { continue };
                let name = names.iter().find(|(i, _)| i == id).map_or("shell", |(_, n)| n.as_str());
                let editing = renaming.as_ref().filter(|(i, _, _)| i == id).map(|(_, t, s)| (t.as_str(), *s));
                let deck_view = (Some(*id) == deck).then(|| (deck_labels.as_slice(), deck_ids.iter().position(|p| p == id).unwrap_or(0)));
                let view = header::HeaderView {
                    name,
                    focused: *id == focus,
                    editing,
                    hover: header_hover.filter(|(p, _)| p == id).map(|(_, b)| b),
                    deck: deck_view,
                    restart: env_outdated.contains(id),
                };
                header::draw(d, t, *r, &view);
                let b = header::body_rect(*r);
                d.pane(&p.vt, b.x + 2.0, b.y + 1.0, b.w - 4.0, b.h - 2.0, *id == focus);
                if let Some((_, text, frac)) = upload_view.as_ref().filter(|(pid, _, _)| pid == id) {
                    ssh_upload::draw_strip(d, t, b, text, *frac);
                }
                // Link sotto il puntatore: sottolineato.
                if let Some(h) = link_hover.filter(|h| h.pane == *id) {
                    d.link_underline(b.x + 2.0, b.y + 1.0, h.start, h.end, h.row, hex(t.accent));
                }
                // Composizione IME in linea sul cursore del pane con focus.
                if *id == focus
                    && let (Some(comp), Some(cur)) = (ime, p.vt.cursor.filter(|_| !p.vt.in_copy_mode()))
                {
                    d.push_clip(b.x + 2.0, b.y + 1.0, (b.w - 4.0).max(0.0), (b.h - 2.0).max(0.0));
                    d.ime_composition(b.x + 2.0, b.y + 1.0, (cur.x, cur.y), &comp.text, &comp.attrs, comp.caret, hex(t.fg), rgb(p.vt.bg));
                    d.pop_clip();
                }
                if p.vt.in_copy_mode() {
                    selection::draw_copy_badge(d, t, *r, p.vt.copy_selecting());
                }
                let accent = state_color(t, p.state.as_deref());
                if let Some(c) = accent {
                    d.outline(r.x, r.y, r.w, r.h, c, 2.0);
                } else if multi && *id == focus {
                    d.outline(r.x, r.y, r.w, r.h, hex(t.accent), 1.0);
                }
                // Terminale che riceverebbe la voce trascinata dall'albero.
                if drop_pane == Some(*id) {
                    d.outline(r.x, r.y, r.w, r.h, hex(t.accent), 3.0);
                }
            }
            // Schermata vuota: nessun workspace aperto.
            if area.w <= 0.0 {
                // Il foglio SQL prende tutto lo spazio: niente invito sotto.
            } else if empty {
                let msg = crate::entity::i18n::tr("Nessun workspace aperto");
                let hint = crate::entity::i18n::tr("«+» o Ctrl+B Spazio per iniziare");
                let mw = d.r.ui_text_width(msg);
                d.ui_text(msg, area.cx() - mw / 2.0, area.cy() - 22.0, mw + 4.0, 22.0, hex(t.muted));
                let hw = d.r.ui_text_width(hint);
                d.ui_text(hint, area.cx() - hw / 2.0, area.cy() + 2.0, hw + 4.0, 22.0, hex(t.muted));
            } else if no_terminals || all_background {
                // Workspace senza terminali (invito ad aprirne uno) o con tutti in background.
                let (msg, hint) = if all_background {
                    (crate::entity::i18n::tr("Tutti i terminali sono in background"), crate::entity::i18n::tr("Clic su una tab in alto per mostrarne uno"))
                } else {
                    (crate::entity::i18n::tr("Nessun terminale in questo workspace"), crate::entity::i18n::tr("«+» o Ctrl+B Spazio per aprirne uno"))
                };
                let mw = d.r.ui_text_width(msg);
                d.ui_text(msg, area.cx() - mw / 2.0, area.cy() - 22.0, mw + 4.0, 22.0, hex(t.muted));
                let hw = d.r.ui_text_width(hint);
                d.ui_text(hint, area.cx() - hw / 2.0, area.cy() + 2.0, hw + 4.0, 22.0, hex(t.muted));
            }
            // Explorer a destra ed editor (sopra l'area dei pane).
            explorer.draw(d, t);
            // Bordo della colonna di sinistra sotto il mouse o trascinato.
            if let Some(r) = left_edge_hi {
                d.fill(r.x + 2.0, r.y, 3.0, r.h, hex(t.accent));
            }
            // Barra di stato.
            let y = client_h - STATUS_H;
            d.fill(0.0, y, 10000.0, STATUS_H, hex(t.mantle));
            d.ui_text(&status, 8.0, y + 3.0, 10000.0, STATUS_H, hex(t.fg));
            update_glue::draw(d, t, &update_badge);
            index_glue::draw(d, t, &index_badge);
            drop_glue::draw(d, t, &queue_view);
            drop_glue::draw_dragged(d, t, explorer.dragging());
            // Barra consumo agenti.
            if let Some(v) = &usage_bar {
                usage::draw(d, t, v);
            }

            // Pulsante impostazioni.
            d.icon("⚙", client_w - 26.0, 4.0, 24.0, TAB_H, hex(t.muted));
            // Pulsante esplora file: due documenti sovrapposti (src/boundary/ui/icons.rs),
            // ingrandito con la scala delle icone attorno al centro di sempre.
            let fe = 14.0 * d.icon_scale();
            crate::boundary::ui::icons::file_explorer(d, client_w - 73.0 - fe / 2.0, 13.0 - fe / 2.0, fe, hex(if explorer.visible { t.accent } else { t.muted }), hex(t.mantle));
            // Pulsante strumenti: chiave inglese (menu con richieste API e fogli SQL).
            crate::boundary::ui::icons::wrench(d, client_w - 47.0 - fe / 2.0, 13.0 - fe / 2.0, fe, hex(t.muted));
            // Pulsante pannello consumo (src/usage_panel.rs).
            d.icon("◔", client_w - 104.0, 4.0, 24.0, TAB_H, hex(if usage_panel.is_some() { t.accent } else { t.muted }));
            // Pulsante «$env»: variabili degli agenti; pallino arancione se qualche agente va riavviato.
            {
                let r = env_btn;
                if env_pop.open {
                    d.fill(r.x, r.y, r.w, r.h, hex(t.surface));
                }
                let lw = d.r.ui_text_width(&env_label);
                // Stessa riga di testo di ◔ e ⚙ (in alto a y = 4), così le scritte stanno allineate alle icone.
                d.ui_text(&env_label, r.x + (r.w - lw) / 2.0 - 2.0, r.y, lw + 4.0, r.h, hex(if env_pop.open || env_in_use { t.accent } else { t.muted }));
                if !env_outdated.is_empty() {
                    d.ellipse(r.x + r.w - 5.0, r.y + 4.0, 3.5, 3.5, hex(t.warn), None);
                }
            }
            if let Some(v) = &usage_panel {
                crate::boundary::ui::usage_panel::draw(d, t, v, client_w, client_h);
            }
            if let Some(v) = &browser_errors_view {
                browser_panel::draw(d, t, v, client_w, client_h);
            }
            if let Some(v) = &sub_panel_view {
                crate::boundary::ui::subagent_panel::draw(d, t, v, client_w, client_h);
            }

            // Pannello impostazioni.
            if let Some(r) = &settings {
                let mut veil = hex(t.base);
                veil.a = 0.6;
                d.fill(0.0, 0.0, client_w, client_h, veil);
                d.fill(r.x, r.y, r.w, r.h, hex(t.mantle));
                d.outline(r.x, r.y, r.w, r.h, hex(t.surface), 1.0);
                d.ui_text(&settings_title, r.x + 20.0, r.y + 18.0, r.w - 70.0, 24.0, hex(t.fg));
                d.icon("✕", r.x + r.w - 32.0, r.y + 16.0, 20.0, 24.0, hex(t.muted));
                d.fill(r.x + 20.0, r.y + 46.0, r.w - 40.0, 1.0, hex(t.surface));
                if let Some((page, tabs)) = &settings_tabs {
                    for (i, tab) in tabs.iter().enumerate() {
                        let on = i == *page;
                        if on {
                            d.fill(tab.x, tab.y + tab.h + 2.0, tab.w, 2.0, hex(t.accent));
                        }
                        d.ui_text(SETTINGS_PAGES[i], tab.x + 12.0, tab.y + 6.0, tab.w, 20.0, hex(if on { t.fg } else { t.muted }));
                    }
                }
            }
            if let (Some(v), Some(_)) = (&settings_view, &settings) {
                conn_editor::draw(d, t, v);
            }

            // Launcher (Ctrl+B Spazio).
            if let Some(l) = launcher {
                l.draw(d, t, (client_w, client_h));
            }

            // Coda delle indicizzazioni, sopra la barra di stato.
            index_queue_glue::draw(d, t, &index_queue);
            // Cerca file, Cerca nei file, popup dei simboli (src/control/app/finder_hooks.rs).
            finder_hooks::draw(d, t, (client_w, client_h), ff, tf, sym);

            // Barra di ricerca (Ctrl+Shift+F).
            if let Some(s) = search {
                s.draw(d, t, (client_w, client_h));
            }

            if let Some(p) = ws_picker {
                p.draw(d, t);
            }
            // Popover «$env» (sotto al menu del profilo).
            if let Some(l) = &env_layout {
                crate::boundary::ui::env_popover::draw(d, t, env_pop, &env_view, l);
            }
            // Menu a comparsa: sopra a tutto.
            if let Some(m) = menu {
                m.draw(d, t);
            }
            // Tooltip del pulsante sotto il mouse (src/control/app/tooltip.rs), anche sopra i menu.
            if let Some((r, text)) = &tip {
                crate::boundary::ui::tooltip::draw(d, t, *r, text);
            }
        });
        self.win.validate();
    }

    /// Righe della colonna agenti (la colonna sinistra è l'albero dei file).
    fn agent_rows(&self) -> Vec<workspace::AgentRow> {
        let t = self.theme;
        let focus = self.tabs[self.active].layout.focus;
        self.sidebar_entries()
            .into_iter()
            .filter_map(|(ti, id)| {
                let p = self.panes.get(&id)?;
                let title = match (p.app(), p.vt.title.is_empty()) {
                    (Some(app), _) => app.to_string(),
                    (None, false) => p.vt.title.clone(),
                    (None, true) => "shell".to_string(),
                };
                let state = p.state.as_deref().map(|s| format!(" · {s}")).unwrap_or_default();
                let (subs, open) = self.sub_rows(id);
                Some(workspace::AgentRow {
                    title: format!("{title}{state}"),
                    sub: format!("{} · {} · {}", p.pty.label(), self.tabs[ti].name, workspace::basename(&p.cwd)),
                    dot: state_color(t, p.state.as_deref()),
                    selected: ti == self.active && id == focus,
                    subs,
                    open,
                })
            })
            .collect()
    }

    fn status_line(&self) -> String {
        if !self.status_msg.is_empty() {
            return self.status_msg.clone();
        }
        let Some(p) = self.focused() else { return String::new() };
        let mut s = format!("● {}", p.pty.label());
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
            s.push_str("    ");
            s.push_str(&crate::entity::i18n::fill("agenti: {} al lavoro, {} in attesa", &[&working.to_string(), &blocked.to_string()]));
        }
        s.push_str("    ");
        s.push_str(crate::entity::i18n::tr("Ctrl+B per i comandi"));
        s
    }
}

/// Zona della «×» in fondo alla tab `r` della barra in alto.
fn tab_close_rect(r: Rect) -> Rect {
    Rect::new(r.x + r.w - TAB_CLOSE_W - 3.0, r.y, TAB_CLOSE_W, r.h)
}

fn state_color(t: &Theme, state: Option<&str>) -> Option<crate::entity::geom::Color> {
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
    vt.set_selection_color(to_rgb(t.selection()));
}

fn to_rgb(v: u32) -> RgbColor {
    RgbColor { r: (v >> 16) as u8, g: (v >> 8) as u8, b: v as u8 }
}

/// Ctrl+S / Ctrl+X come sequenze win32-input-mode `CSI Vk;Sc;Uc;Kd;Cs;Rc _` (pressione e
/// rilascio): Vk codice virtuale, Sc scan code, Uc carattere (il controllo C0), Cs stato dei
/// modificatori (0x8 Ctrl sinistro, 0x10 Shift). `None` per gli altri tasti.
fn win32_ctrl_seq(vk: u16, shift: bool) -> Option<Vec<u8>> {
    let (sc, uc) = match vk {
        0x53 => (0x1F, 0x13), // S
        0x58 => (0x2D, 0x18), // X
        _ => return None,
    };
    let cs = 0x8 | if shift { 0x10 } else { 0 };
    Some(format!("\x1b[{vk};{sc};{uc};1;{cs};1_\x1b[{vk};{sc};{uc};0;{cs};1_").into_bytes())
}

fn special_key(vk: u16, shift: bool) -> Option<key::Key> {
    use crate::entity::keys::*;
    use key::Key as K;
    const F: [K; 12] = [K::F1, K::F2, K::F3, K::F4, K::F5, K::F6, K::F7, K::F8, K::F9, K::F10, K::F11, K::F12];
    Some(match vk {
        VK_LEFT => K::ArrowLeft,
        VK_UP => K::ArrowUp,
        VK_RIGHT => K::ArrowRight,
        VK_DOWN => K::ArrowDown,
        VK_HOME => K::Home,
        VK_END => K::End,
        VK_PRIOR => K::PageUp,
        VK_NEXT => K::PageDown,
        VK_INSERT => K::Insert,
        VK_DELETE => K::Delete,
        VK_TAB if shift => K::Tab,
        VK_F1..=VK_F12 => F[(vk - VK_F1) as usize],
        _ => return None,
    })
}

/// Thread della macchina (tetto per le CPU della sandbox).
fn host_threads() -> u32 {
    std::thread::available_parallelism().map_or(1, |n| n.get() as u32)
}

/// Cartella da montare su `/work` per una sandbox aperta in `cwd` (vuota = nessuna) e l'avviso
/// da mostrare nel pane quando non viene montata.
fn sandbox_mount(sb: &crate::entity::sandbox::SandboxConfig, cwd: &str) -> (String, Option<String>) {
    use crate::entity::sandbox::{HostDirs, Mount};
    let env = |k: &str| std::env::var(k).unwrap_or_default();
    let system: Vec<String> = ["SystemRoot", "ProgramFiles", "ProgramFiles(x86)", "ProgramData"].iter().map(|k| env(k)).filter(|v| !v.is_empty()).collect();
    let home = env("USERPROFILE");
    match sb.mount_for(cwd, &HostDirs { home: &home, system: &system }) {
        Mount::Dir(d) => {
            let mode = crate::entity::i18n::tr(if sb.writable { "modificabile" } else { "sola lettura" });
            (d.clone(), Some(format!("/work = {d} ({mode})")))
        }
        Mount::Off => (String::new(), None),
        Mount::Refused(why) => {
            let hint = crate::entity::i18n::tr("/work non montata");
            let fix = crate::entity::i18n::tr("Impostazioni → Linux sandbox");
            (String::new(), Some(format!("{hint}: {why} ({fix})")))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::win32_ctrl_seq;

    /// Ctrl+S e Ctrl+X diventano pressione e rilascio in win32-input-mode; gli altri tasti no.
    #[test]
    fn ctrl_s_x_as_win32_input() {
        assert_eq!(win32_ctrl_seq(0x53, false).unwrap(), b"\x1b[83;31;19;1;8;1_\x1b[83;31;19;0;8;1_");
        assert_eq!(win32_ctrl_seq(0x58, true).unwrap(), b"\x1b[88;45;24;1;24;1_\x1b[88;45;24;0;24;1_");
        assert!(win32_ctrl_seq(0x52, false).is_none());
    }
}
