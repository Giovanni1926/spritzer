//! Finestra Win32 di spritzer: pane disegnati con Direct2D, terminali in ConPTY locali.
//!
//! Thread: il thread UI possiede finestra, pane (libghostty-vt è `!Send`) e layout. Ogni pane
//! ha un thread lettore (output della ConPTY) e un thread che attende l'uscita del processo:
//! entrambi accodano in `Inbox` e svegliano la UI con `PostMessageW(WM_PTY)`.

use crate::boundary::platform::gfx::Renderer;
use crate::boundary::platform::pty::Job;
use crate::boundary::platform::window::Window;
use crate::boundary::platform::browser;
use crate::boundary::system::agent_chat::ChatInbox;
use crate::boundary::system::usage;
use crate::boundary::ui::header::{self, HeaderBtn, Rename};
use crate::boundary::ui::launcher::Launcher;
use crate::boundary::ui::menu::OpenMenu;
use crate::control::input::{Event, Handler, Mods, Reply, Wake};
use crate::control::pty::Inbox;
use crate::control::workspace::{self, Tab};
use crate::entity::config::Config;
use crate::entity::keymap::Keymap;
use crate::entity::layout::PaneId;
use crate::entity::term::exit::start_failure;
use crate::entity::theme::{Theme, state_color};
use libghostty_vt::key;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

mod browser_panel;
mod chat_cards_glue;
mod chat_command_glue;
mod chat_delegate_glue;
mod chat_glue;
pub use chat_delegate_glue::{DelegateHub, Notice, ParentView};
mod chat_input_glue;
mod chat_log_glue;
mod chat_menu_glue;
mod chat_monk_glue;
mod chat_options_glue;
mod chat_prose_glue;
mod chat_spell_glue;
mod chat_store_glue;
mod chat_terminal_glue;
mod new_chat_glue;
mod project_agents_glue;
mod aim_glue;
mod anim_glue;
pub(crate) mod copy_provenance;
mod drop_glue;
mod conn_editor;
mod env_glue;
mod hints_glue;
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
mod pane_drag;
mod prompt_applied_glue;
mod prompt_attach_glue;
mod prompt_claims_glue;
mod prompt_compare_glue;
mod prompt_conflicts_glue;
mod prompt_constraints_glue;
mod prompt_controls_glue;
mod prompt_cost_glue;
mod prompt_describe_glue;
mod prompt_draft_glue;
mod prompt_file_glue;
mod prompt_impact_glue;
mod prompt_microplan_glue;
mod prompt_multi_glue;
mod prompt_queue_glue;
mod prompt_preview_glue;
mod prompt_prose_glue;
mod prompt_prose_notes;
mod prompt_prose_rules;
mod prompt_refs_glue;
mod prompt_risk_glue;
mod prompt_secrets_glue;
mod prompt_sql_glue;
mod prompt_spell_glue;
mod prompt_session_glue;
mod prompt_task_glue;
mod prompt_unsaved_glue;
mod prompt_verify_glue;
mod prompt_history_glue;
mod prompt_instructions_glue;
mod prompt_keys_glue;
mod prompt_library_glue;
mod prompt_material_glue;
mod prompt_settings_glue;
mod prompt_vars_glue;
mod prompt_terms_glue;
mod selection;
mod search;
mod chat_find_glue;
mod sessions_glue;
mod sql_settings;
mod ssh_settings;
mod session_facts_glue;
mod ssh_upload;
mod subagent_glue;
mod symbol_glue;
mod text_finder_glue;
mod tools_glue;
mod titlebar;
mod tooltip;
mod update_glue;
mod ws_settings;
mod prompt_lint_glue;
// Parti di `App` divise per argomento (mappa in docs/ARCHITETTURA.md).
mod startup;
mod paste_glue;
mod paint;
mod prompt_glue;
mod keys;
mod mouse;
mod panes;
mod prompt_chat_glue;
mod prompt_destination_glue;
mod workspaces;
mod geometry;
mod menus;
mod settings_glue;
mod smallmonk_glue;
mod start_failure_glue;
mod welcome_glue;
mod shortcuts_glue;

pub use startup::run;
use menus::MenuCtx;
use panes::{PaneIo, PaneState, TermPane, apply_theme_to};
use startup::{host_threads, sandbox_mount};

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
/// Timer del lampeggio del cursore disegnato (src/boundary/ui/blink.rs).
const BLINK_TIMER: usize = 0x5F42;
/// Barra di stato (24, src/entity/style.rs).
const STATUS_H: f32 = crate::entity::style::STATUS_H;
/// Barra del titolo unica in alto (36, src/entity/style.rs): tab dei terminali, pulsanti e
/// controlli della finestra (src/control/app/titlebar.rs).
const TAB_H: f32 = crate::entity::style::TITLE_H;
/// Altezza del selettore del workspace (sotto l'etichetta).
const WS_SEL_H: f32 = crate::entity::style::WS_SEL_H;
/// Larghezza dei pulsanti «+» (riga WORKSPACE) e «×» (selettore del workspace).
const WS_BTN_W: f32 = 24.0;
/// Caratteri al massimo nell'etichetta di una tab (nome del terminale).
const TAB_NAME_MAX: usize = 28;
/// Spazio fra terminali e pannello browser (è anche la presa del divisore).
const BROWSER_GAP: f32 = 4.0;
/// Larghezza minima del pannello browser e dei terminali accanto (DIP).
const BROWSER_MIN_W: f32 = 320.0;
/// Dimensione minima (colonne × righe) di un terminale nuovo nella pagina: se lo split la
/// darebbe più piccola, il terminale va in una tab.
const MIN_NEW_COLS: f32 = 40.0;
const MIN_NEW_ROWS: f32 = 8.0;
/// Pulsante «» N» alla fine della barra delle tab quando i terminali non ci stanno tutti.
const MORE_W: f32 = 44.0;
/// Caratteri al massimo nell'etichetta di una piccola tab del riquadro in background.
const DECK_NAME_MAX: usize = 16;
/// Spazio fra i pane (colore `canvas`, src/entity/style.rs): è anche la presa dei divisori.
const GAP: f32 = crate::entity::style::PANE_GAP;
/// Mezza larghezza (DIP) della zona sensibile dei divisori fra pane, oltre al gap visivo.
const DIVIDER_SLOP: f32 = 2.0;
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

struct App {
    /// Finestra principale (servizi della piattaforma: ridisegno, timer, dialoghi).
    win: Window,
    renderer: Renderer,
    inbox: Arc<Inbox>,
    /// Eventi delle conversazioni con gli agenti (src/control/app/chat_glue.rs).
    chat_inbox: Arc<ChatInbox>,
    /// Delega a un agente del progetto (#261): ponte MCP, token e sessioni dei delegati.
    delegate: chat_delegate_glue::DelegateHub,
    /// La barra consumo mostra i dati di una conversazione (la striscia toglie spazio ai pane).
    chat_usage_shown: bool,
    /// Campi per scrivere delle conversazioni: click, bozze (src/control/app/chat_input_glue.rs).
    chat_input: chat_input_glue::ChatInput,
    /// Ortografia nel campo delle conversazioni (#277, src/control/app/chat_spell_glue.rs).
    chat_spell: chat_spell_glue::ChatSpell,
    /// «Analizza la prosa» nel riquadro di SmallMonk (#275, src/control/app/chat_prose_glue.rs).
    chat_prose: chat_prose_glue::ChatProse,
    /// Ultimi elenchi di modelli e modalità dichiarati dagli agenti (#249).
    chat_catalog: crate::entity::chat::options::Catalog,
    /// Job Object dei processi figli: muoiono con spritzer anche in caso di crash.
    job: Option<Job>,
    tabs: Vec<Tab>,
    active: usize,
    sidebar: workspace::SidebarState,
    /// Menu a comparsa aperto (src/boundary/ui/menu.rs) e cosa fare con la voce scelta.
    menu: Option<(OpenMenu, MenuCtx)>,
    /// Stato del modello dell'analisi della prosa del Prompt Cleaner.
    prose: prompt_prose_glue::ProseState,
    /// Analista di SmallMonk (#273): CLI in background scelta nelle impostazioni.
    smallmonk: smallmonk_glue::SmallmonkState,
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
    /// Tab di un terminale (barra in alto) sotto il puntatore.
    tab_hover: Option<PaneId>,
    /// Pulsante della barra del titolo sotto il puntatore (src/control/app/titlebar.rs).
    title_hover: Option<titlebar::TitleBtn>,
    /// Mappa riga del popup → indice della tab (i segnaposto non compaiono).
    ws_picker_map: Vec<usize>,
    panes: HashMap<PaneId, PaneState>,
    /// Code dei prompt in attesa di invio, una per pane (src/control/app/prompt_queue_glue.rs).
    prompt_queues: prompt_queue_glue::QueueState,
    next_id: u32,
    prefix: bool,
    /// Modificatori dell'ultimo evento di tastiera o mouse.
    mods: Mods,
    encoder: key::Encoder<'static>,
    status_msg: String,
    /// Testo in attesa di scelta per la proposta all'incolla lungo (#139).
    paste_proposal: Option<paste_glue::PendingPaste>,
    config: Config,
    keymap: Keymap,
    /// Tema dell'app (interfaccia).
    theme: &'static Theme,
    /// Tema dei terminali: da `terminal_theme`, oppure `theme` se vuoto/sconosciuto.
    terminal_theme: &'static Theme,
    /// Tema delle conversazioni: da `chat_theme`, oppure `theme` se vuoto/sconosciuto.
    chat_theme: &'static Theme,
    /// Lettura dei modelli degli agenti, all'avvio.
    chat_models: crate::boundary::system::chat_models::Refresh,
    /// Comandi e skill di base di ogni agente, per il menu `/` prima che l'agente risponda.
    chat_known_commands: crate::boundary::system::chat_models::Commands,
    /// Il timer che spegne gli agenti a riposo è acceso.
    chat_idle_on: bool,
    /// Tema dell'editor (sintassi): da `editor_theme`, oppure `theme` se vuoto/sconosciuto.
    editor_theme: &'static Theme,
    /// Pannello impostazioni aperto: riga selezionata.
    settings: Option<usize>,
    /// Scheda del pannello impostazioni (indice in `SETTINGS_PAGES`).
    settings_page: usize,
    /// Hover su «✕» e schede a pillola del pannello impostazioni.
    settings_hover: settings_glue::SettingsHover,
    /// Scheda «SSH» delle impostazioni (src/control/app/ssh_settings.rs).
    general_ui: general_settings::GeneralUi,
    ssh_ui: ssh_settings::SshUi,
    /// Pannello delle impostazioni del workspace (src/control/app/ws_settings.rs).
    ws_ui: ws_settings::WsUi,
    sql_ui: sql_settings::SqlUi,
    fonts: Vec<String>,
    /// Explorer a destra, editor di file e anteprima Markdown (src/boundary/ui/explorer).
    explorer: crate::boundary::ui::explorer::Explorer,
    /// Finestra del prompt (#137): destinazione, debounce e trasformazioni annullate.
    prompt: prompt_glue::PromptState,
    /// Divisore fra pane in trascinamento (con il mouse catturato).
    divider_drag: Option<crate::entity::layout::Divider>,
    /// Tasto tenuto premuto: ripetuto non risponde alle schede delle conversazioni
    /// (src/control/app/chat_cards_glue.rs).
    held_key: chat_cards_glue::HeldKey,
    /// Conversazione nel cui registro è premuto il tasto sinistro, con il mouse catturato.
    chat_log_pressed: Option<PaneId>,
    /// Intestazione di un terminale premuta o trascinata su un altro per scambiarli
    /// (src/control/app/pane_drag.rs), con il mouse catturato.
    pane_drag: Option<pane_drag::PaneDrag>,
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
    /// Fatti della sessione di destinazione per i pane con un agente (src/control/app/session_facts_glue.rs).
    facts: session_facts_glue::FactsState,
    /// Caricamento di file su un pane SSH (src/control/app/ssh_upload.rs).
    ssh_upload: ssh_upload::UploadState,
    /// Tooltip dei pulsanti (src/control/app/tooltip.rs).
    tip: tooltip::Tip,
    /// Id del suggerimento una tantum mostrato ora (src/control/app/hints_glue.rs).
    hint_open: Option<&'static str>,
    /// Puntatore sulla «✕» del suggerimento aperto (hover rosso).
    hint_close_hover: bool,
    /// Ultimo input nel pane attivo: pane e istante (attesa di 3 s prima di un suggerimento).
    hint_last_input: Option<(u32, std::time::Instant)>,
    /// Finestre con un documento staccato (src/control/app/dock_glue.rs).
    dock: dock_glue::Dock,
    /// Periodo corrente del timer di auto-refresh delle sessioni SQL (`None` = fermo).
    sql_mon_ms: Option<u32>,
    /// Periodo del timer del lampeggio del cursore (`None` = fermo).
    blink_ms: Option<u32>,
    /// Micro-animazioni (#104): tracce attive, impostazione di Windows e timer dei fotogrammi.
    pub(super) anim: anim_glue::AppAnim,
    pub(super) anim_timer_on: bool,
    /// Schermata di primo avvio (src/boundary/ui/welcome.rs, src/control/app/welcome_glue.rs).
    welcome: crate::boundary::ui::welcome::Welcome,
    /// Foglio delle scorciatoie aperto (src/boundary/ui/shortcuts.rs, src/control/app/shortcuts_glue.rs).
    shortcuts: Option<crate::boundary::ui::shortcuts::Sheet>,
    /// Modale di scelta dell'applicazione per l'importazione di connessioni SQL/SSH.
    import_picker: Option<crate::boundary::ui::import_picker::ImportPicker>,
    /// Connessioni lette in attesa di selezione puntuale nello step 2 di `import_picker`.
    pending_import: Option<conn_transfer::PendingImport>,
}

impl Handler for App {
    fn shutdown(&mut self) {
        // Prima si sbloccano i lettori, poi si chiudono i pane (processi e pseudo console) e le
        // sessioni di monitoraggio SQL, infine il job (con l'App).
        self.inbox.close();
        self.delegate_shutdown();
        self.smallmonk_shutdown();
        self.panes.clear();
        crate::boundary::system::sql::sessions::close_all();
        crate::boundary::system::file_ops::cleanup_backups();
    }

    fn handle(&mut self, ev: Event) -> Reply {
        // Un tasto o un click riaccende il cursore disegnato e riparte il conteggio del lampeggio.
        if matches!(ev, Event::KeyDown { .. } | Event::Char { .. } | Event::MouseDown { .. } | Event::ImeComposition(_) | Event::ImeChar(_)) {
            self.blink_input();
        }
        let paint = matches!(ev, Event::Paint);
        let reply = self.handle_ev(ev);
        // Dopo un disegno si sa se qualche campo ha il suo cursore con il focus e se qualche
        // micro-animazione è ancora in corso: i timer seguono.
        if paint {
            self.sync_blink_timer();
            self.sync_anim_timer();
        }
        reply
    }
}

impl App {
    fn handle_ev(&mut self, ev: Event) -> Reply {
        // Eventi delle finestre con un documento staccato (src/control/app/dock_glue.rs).
        if let Some(r) = self.dock_route(&ev) {
            self.prompt_after_event();
            return r;
        }
        // Eventi che possono cambiare i documenti staccati: si ridisegnano anche quelli.
        let touch_docs = matches!(
            ev,
            Event::Wake(Wake::Sql | Wake::Api | Wake::Assets | Wake::Pdf | Wake::Files | Wake::Editor)
                | Event::Timer(FS_TIMER)
                | Event::KeyDown { .. }
                | Event::Char { .. }
                | Event::MouseDown { .. }
                | Event::MouseUp { .. }
                | Event::Launch(_)
        );
        let reply = self.handle_main(ev);
        self.dock_sync();
        self.prompt_after_event();
        if touch_docs {
            self.dock_invalidate();
        }
        reply
    }
}

impl App {
    /// Smista un evento della finestra principale al suo gestore. Dopo un evento gestito
    /// (`Reply::Handled`) il timer delle sessioni SQL si adegua all'explorer.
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
        match &ev {
            Event::KeyDown { key, .. } => {
                self.held_key.press(*key);
                self.chat_cards_hold();
            }
            Event::MouseDown { .. } => self.chat_cards_hold(),
            Event::KeyUp { key, .. } => self.held_key.release(*key),
            _ => {}
        }
        if matches!(ev, Event::MouseDown { double: false, .. }) {
            self.win.take_focus();
        }
        let reply = match ev {
            Event::Wake(w) => self.on_wake(w),
            Event::DropFiles { x, y, paths } => self.on_drop_files(x, y, paths),
            Event::Timer(id) => self.on_timer(id),
            Event::Hook { pane, sig } => self.on_hook_signal(pane, sig),
            Event::HookNotice { pane, notice } => self.on_hook_notice(pane, notice),
            Event::Launch(json) => self.on_launch_request(&json),
            Event::Paint => self.on_paint(),
            Event::Resize { w, h } => self.on_resize(w, h),
            Event::DpiChanged(dpi) => self.on_dpi_changed(dpi),
            Event::Focus(gained) => self.on_focus(gained),
            ev @ (Event::ImeStart | Event::ImeComposition(_) | Event::ImeEnd | Event::ImeChar(_)) => self.on_ime(ev),
            Event::KeyDown { key, .. } => self.on_key_event(key),
            Event::KeyUp { key, .. } => self.on_key_up(key),
            Event::Char { unit, sys } => self.on_char_event(unit, sys),
            Event::MouseMove { x, y, .. } => self.on_mouse_move_event(x, y),
            Event::MouseUp { button, x, y, .. } => self.on_mouse_up_event(button, x, y),
            Event::CaptureLost => self.on_capture_lost(),
            Event::Wheel { delta, x, y, .. } => self.on_wheel_event(delta, x, y),
            Event::HWheel { delta, x, y, .. } => self.on_hwheel(delta, x, y),
            Event::MouseLeave => self.on_mouse_leave(),
            Event::MouseDown { button, x, y, double, .. } => self.on_mouse_down_event(button, x, y, double),
            Event::QueryCursor { x, y } => self.on_query_cursor(x, y),
            Event::SettingsChanged => self.on_settings_changed(),
            Event::Close => self.on_close(),
            // Spostamento della finestra principale: comportamento del sistema (le zone di
            // rilascio valgono per le finestre staccate, dock_glue.rs).
            Event::MoveStart | Event::Moving { .. } | Event::MoveEnd { .. } => Reply::Default,
        };
        if matches!(reply, Reply::Handled) {
            self.sync_sql_sessions_timer();
        }
        reply
    }

    /// Risveglio da un thread di lavoro (PTY, browser, consumo, risorse, API, SQL, file, indici,
    /// git, sessioni, file system, aggiornamenti, invii).
    fn on_wake(&mut self, w: Wake) -> Reply {
        match w {
            Wake::Pty => self.drain_inbox(),
            Wake::Browser => self.on_browser_wake(),
            Wake::Usage => {
                self.prompt_usage_changed();
                self.prompt_refresh();
                self.refresh_subagents();
                self.invalidate();
            }
            Wake::SessionFacts => {
                self.prompt_session_changed();
                self.invalidate();
            }
            Wake::Spelling => {
                self.prompt_spell_arrived();
                self.chat_spell_arrived();
            }
            Wake::Prose => {
                self.smallmonk_arrived();
                self.prompt_prose_arrived();
                self.chat_prose_arrived();
            }
            // Immagine o diagramma dell'anteprima Markdown pronto: si ridisegna (e reimpagina).
            Wake::Assets => self.invalidate(),
            // Documento o pagina PDF pronta (o errore): si ridisegna; la vista è #268.
            Wake::Pdf => self.invalidate(),
            Wake::Api => {
                self.explorer.on_api_reply();
                self.invalidate();
            }
            Wake::Sql => {
                self.explorer.on_sql_results();
                self.sql_tests_arrived();
                self.prompt_sql_arrived();
                self.invalidate();
            }
            Wake::Files => {
                self.explorer.on_files_done();
                self.relayout();
            }
            w @ (Wake::Index | Wake::Search) => self.finders_wake(w),
            Wake::Git => self.on_git(false),
            Wake::GitRemovals => self.on_git(true),
            Wake::Sessions => self.on_sessions(),
            Wake::Update | Wake::Upload | Wake::Integrations => self.invalidate(),
            Wake::Chat => self.drain_chats(),
            Wake::Delegate => self.delegate_wake(),
            // File caricati in background (editor o diff): si applicano e si ridisegna.
            Wake::Editor => {
                self.explorer.on_file_loads();
                for w in self.explorer.floating_windows() {
                    w.invalidate();
                }
                self.invalidate();
            }
            // File cambiati sul disco: si raggruppano le notifiche per FS_DELAY_MS.
            Wake::Fs => self.win.set_timer(FS_TIMER, FS_DELAY_MS),
        }
        Reply::Handled
    }

    /// Il browser di debug è cambiato: tooltip della sua barra, apertura/chiusura del pannello,
    /// testo da «Invia all'agente».
    fn on_browser_wake(&mut self) {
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

    /// Timer dell'app; gli altri vanno al sistema (`Reply::Default`).
    fn on_timer(&mut self, id: usize) -> Reply {
        match id {
            FS_TIMER => {
                self.win.kill_timer(FS_TIMER);
                self.index_fs_tick();
                self.prompt_file_recheck();
                self.prompt_constraints_invalidate();
                if self.explorer.inline_busy() {
                    // Riga di creazione/rinomina aperta: si riprova più tardi.
                    self.win.set_timer(FS_TIMER, FS_DELAY_MS * 2);
                } else if self.explorer.on_fs_change(&self.fswatch.take()) {
                    self.invalidate();
                }
            }
            FRAME_TIMER => {
                self.win.kill_timer(FRAME_TIMER);
                self.invalidate();
            }
            BLINK_TIMER => {
                if !crate::boundary::ui::blink::tick() {
                    self.win.kill_timer(BLINK_TIMER);
                    self.blink_ms = None;
                }
                // Ridisegno del cursore (anche nelle finestre staccate); il disegno è solo
                // quello dei campi, non si ricalcola altro.
                self.invalidate();
                self.dock_invalidate();
            }
            TIMER_PROMPT => self.on_prompt_timer(),
            SESSION_MON_TIMER => {
                if self.explorer.on_sql_sessions_tick() {
                    self.invalidate();
                }
            }
            ssh_upload::TICK_TIMER => self.upload_tick(),
            selection::SEL_TIMER => self.selection_tick(),
            chat_find_glue::CHAT_SEL_TIMER => self.chat_select_tick(),
            chat_glue::IDLE_TIMER => self.chat_idle_tick(),
            tooltip::TIP_TIMER => self.tooltip_timer(),
            tooltip::CARD_TIMER => self.prompt_card_timer(),
            file_finder_glue::TEXT_TIMER => self.ff_text_timer(),
            anim_glue::ANIM_TIMER => self.anim_tick(),
            anim_glue::SPRITZ_TIMER => self.spritz_tick(),
            prompt_glue::ANALYSIS_TIMER => self.prompt_timer(),
            prompt_glue::HOLD_TIMER => self.prompt_hold_timer(),
            prompt_glue::SETTLE_TIMER => self.prompt_settle_timer(),
            prompt_session_glue::CACHE_TIMER => self.prompt_cache_tick(),
            prompt_queue_glue::QUEUE_TIMER => self.prompt_queue_tick(),
            prompt_microplan_glue::MICROPLAN_TIMER => self.prompt_microplan_tick(),
            chat_input_glue::DRAFT_TIMER => self.chat_draft_flush(),
            chat_input_glue::CLOCK_TIMER => self.invalidate(),
            chat_spell_glue::SPELL_TIMER => self.chat_spell_tick(),
            chat_monk_glue::MONK_COST_TIMER => self.chat_monk_cost_tick(),
            prompt_draft_glue::DRAFT_TIMER => self.prompt_draft_flush(),
            _ => return Reply::Default,
        }
        Reply::Handled
    }

    /// File rilasciati da Esplora risorse (pixel fisici).
    fn on_drop_files(&mut self, x: i32, y: i32, paths: Vec<std::path::PathBuf>) -> Reply {
        let (x, y) = self.dip(x, y);
        self.on_drop(x, y, paths);
        Reply::Handled
    }

    /// Segnale da `spritzer.exe hook` per il pane `pane`.
    fn on_hook_signal(&mut self, pane: u32, sig: crate::entity::term::prompt::Signal) -> Reply {
        self.on_hook(pane, sig);
        Reply::Handled
    }

    /// Avviso da `spritzer.exe hook` per il pane `pane` (es. verifica non riuscita allo `Stop`).
    fn on_hook_notice(&mut self, pane: u32, notice: crate::boundary::cli::hook::Notice) -> Reply {
        self.on_hook_notice_for_pane(pane, notice);
        Reply::Handled
    }

    /// Comando da un'altra istanza avviata da riga di comando.
    fn on_launch_request(&mut self, json: &str) -> Reply {
        self.on_launch(json);
        Reply::Handled
    }

    fn on_paint(&mut self) -> Reply {
        self.paint();
        Reply::Handled
    }

    fn on_resize(&mut self, w: u32, h: u32) -> Reply {
        self.tooltip_hide(false);
        self.renderer.resize(w, h);
        // Il layout non si anima (#104): l'indicatore della tab attiva salta alla nuova posizione.
        self.anim.snap_layout();
        self.relayout();
        Reply::Handled
    }

    fn on_dpi_changed(&mut self, dpi: f32) -> Reply {
        self.tooltip_hide(false);
        let _ = self.renderer.set_dpi(dpi);
        self.anim.snap_layout();
        self.relayout();
        Reply::Handled
    }

    /// La finestra prende o perde il focus.
    fn on_focus(&mut self, gained: bool) -> Reply {
        self.chat_cards_focus();
        // Con l'editor attivo la tastiera resta all'editor (es. tornando con Alt+Tab).
        if gained && !self.prefix && self.explorer.focus_editor() {
            self.explorer.caret_lost();
            self.sql_focus_back();
            self.invalidate();
            return Reply::Handled;
        }
        if gained {
            self.explorer.caret_lost();
            self.sql_focus_back();
        }
        if !gained {
            self.menu = None;
            self.launcher = None;
            self.shortcuts = None;
            self.import_picker = None;
            self.pending_import = None;
            self.finders_close_all();
            self.tooltip_hide(false);
            self.explorer.window_focus_lost();
        }
        if let Some(p) = self.focused() {
            p.focus_event(gained);
        }
        self.invalidate();
        Reply::Handled
    }

    /// Chiusura della finestra: conferma se un agente lavora o ci sono file da salvare.
    fn on_close(&mut self) -> Reply {
        if self.confirm_close() && self.prompt_file_confirm_quit() && self.explorer.confirm_quit() {
            self.prompt_draft_flush();
            self.prompt_terms_shutdown();
            self.prompt_controls_shutdown();
            // Chiudere la finestra termina shell e agenti; il layout resta in layout.json.
            self.save();
            self.smallmonk_shutdown();
            crate::boundary::system::sql::sessions::close_all();
            self.win.quit();
        }
        Reply::Handled
    }
}

impl App {
    /// Tasto o click: cursore acceso e, se il timer del lampeggio gira, riparte da capo.
    fn blink_input(&mut self) {
        crate::boundary::ui::blink::input();
        if let Some(ms) = self.blink_ms {
            self.win.set_timer(BLINK_TIMER, ms);
        }
    }

    /// Il timer del lampeggio gira solo se un campo di testo ha il focus (ha disegnato il suo
    /// cursore), Windows chiede di lampeggiare e l'ultimo input è recente.
    fn sync_blink_timer(&mut self) {
        use crate::boundary::ui::blink;
        blink::set_period(Window::caret_blink_ms());
        let want = if blink::wants_timer() { blink::period() } else { None };
        if want != self.blink_ms {
            self.blink_ms = want;
            match want {
                Some(ms) => self.win.set_timer(BLINK_TIMER, ms),
                None => self.win.kill_timer(BLINK_TIMER),
            }
        }
    }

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

    fn focused(&self) -> Option<&PaneState> {
        self.panes.get(&self.tabs[self.active].layout.focus)
    }

    /// Terminale del pane con il focus; `None` se è una conversazione.
    fn focused_term(&self) -> Option<&TermPane> {
        self.focused()?.term()
    }

    fn focused_term_mut(&mut self) -> Option<&mut TermPane> {
        self.focused_mut()?.term_mut()
    }

    /// Terminale del pane `id`; `None` se non c'è o è una conversazione.
    fn term(&self, id: PaneId) -> Option<&TermPane> {
        self.panes.get(&id)?.term()
    }

    fn term_mut(&mut self, id: PaneId) -> Option<&mut TermPane> {
        self.panes.get_mut(&id)?.term_mut()
    }

    fn focused_mut(&mut self) -> Option<&mut PaneState> {
        self.panes.get_mut(&self.tabs[self.active].layout.focus)
    }
}
