//! Avvio di spritzer: `run` (finestra, configurazione, thread, ciclo dei messaggi), primo avvio dei
//! pane, thread dell'host e cartelle della sandbox.

use super::{App, ICON_SCALE_MAX, ICON_SCALE_MIN, anim_glue, browser_panel, chat_input_glue, general_settings, git_glue, index_glue, prompt_queue_glue, session_facts_glue, sql_settings, ssh_settings, ssh_upload, subagent_glue, tooltip, ws_settings};
use crate::boundary::platform::browser;
use crate::boundary::platform::gfx::Renderer;
use crate::boundary::platform::pty::Job;
use crate::boundary::platform::window;
use crate::boundary::system::agent_chat::ChatInbox;
use crate::boundary::system::usage;
use crate::control::input::{Mods, Wake};
use crate::control::pty::Inbox;
use crate::control::workspace::{self, Tab};
use crate::entity::config::Config;
use crate::entity::keymap::Keymap;
use crate::entity::layout::{Layout, PaneId};
use crate::entity::theme;
use libghostty_vt::key;
use std::collections::HashMap;
use std::sync::Arc;

impl App {
    pub(super) fn start(&mut self) {
        if !self.restore() {
            // Primo avvio: spritzer parte vuoto; il primo workspace si crea con + o Ctrl+B Spazio.
            self.new_placeholder();
            self.save();
        }
        self.apply_ws_encoding();
        self.relayout();
    }
}

use crate::boundary::system::chat_models;

pub fn run(launch: Option<crate::entity::cli_launch::Launch>) -> Result<(), String> {
    window::run("Spritzer", |win| {
        crate::entity::agent_env::register_cipher(crate::boundary::platform::dpapi::seal, crate::boundary::platform::dpapi::unseal);
        let mut config = Config::load();
        crate::boundary::system::prose::forget_downloaded_model();
        config.claude_plan_detected = crate::boundary::system::claude_plan::detect().map(str::to_string);
        crate::entity::i18n::set_lang(crate::entity::i18n::Lang::from_id(&config.language));
        let (keymap, key_errs) = Keymap::from_config(&config.keys);
        // CLI degli agenti e distribuzioni WSL installate: rilevate su un thread a parte (src/boundary/system/programs.rs).
        crate::boundary::system::programs::start_detection(&config);
        let themes = theme::resolve_themes(&config);
        let theme = themes.app;
        let dpi = win.dpi();
        let renderer = Renderer::new(dpi, &config.font_family, config.font_size)
            .or_else(|_| Renderer::new(dpi, "Consolas", config.font_size))
            .map_err(|e| e.message())?;
        let waker = win.waker();
        let config_update_check = config.update_check;
        let index_speed = config.index_speed;
        let mut app = App {
            win,
            renderer,
            inbox: Arc::new(Inbox::new(waker.clone())),
            chat_inbox: Arc::new(ChatInbox::new(waker.clone())),
            delegate: super::chat_delegate_glue::DelegateHub::new(waker.clone()),
            chat_usage_shown: false,
            chat_input: chat_input_glue::ChatInput::load(),
            chat_spell: Default::default(),
            chat_prose: Default::default(),
            chat_catalog: chat_models::load_catalog(chat_models::path().as_deref()),
            chat_models: Default::default(),
            chat_known_commands: chat_models::load(chat_models::commands_path().as_deref()),
            chat_idle_on: false,
            chat_theme: themes.chat,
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
            tab_hover: None,
            title_hover: None,
            ws_picker_map: Vec::new(),
            panes: HashMap::new(),
            prompt_queues: prompt_queue_glue::QueueState::default(),
            next_id: 1,
            prefix: false,
            mods: Mods::default(),
            encoder: key::Encoder::new().map_err(|e| format!("{e:?}"))?,
            status_msg: if key_errs.is_empty() { String::new() } else { format!("config.toml [keys]: {}", key_errs.join(" · ")) },
            explorer: crate::boundary::ui::explorer::Explorer::new(config.explorer, config.editor_width, theme),
            prompt: Default::default(),
            prose: Default::default(),
            smallmonk: Default::default(),
            divider_drag: None,
            held_key: Default::default(),
            chat_log_pressed: None,
            pane_drag: None,
            browser_shown: false,
            browser_drag: false,
            left_drag: false,
            left_edge_hover: false,
            config,
            keymap,
            theme,
            terminal_theme: themes.terminal,
            editor_theme: themes.editor,
            settings: None,
            settings_page: 0,
            settings_hover: Default::default(),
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
            idx: index_glue::IndexUi::new(waker.clone(), index_speed),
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
            facts: session_facts_glue::FactsState::default(),
            tip: tooltip::Tip::default(),
            hint_open: None,
            hint_close_hover: false,
            hint_last_input: None,
            dock: Default::default(),
            ssh_upload: ssh_upload::UploadState::default(),
            sql_mon_ms: None,
            blink_ms: None,
            anim: anim_glue::AppAnim::new(),
            anim_timer_on: false,
            welcome: crate::boundary::ui::welcome::Welcome::default(),
            shortcuts: None,
            import_picker: None,
            pending_import: None,
        };
        // Grandezze salvate di testo dell'editor e icone (1.0 = aspetto predefinito).
        app.explorer.set_zoom(app.config.editor_zoom);
        app.explorer.set_default_encoding(app.config.editor_encoding());
        app.explorer.set_sql_config(&app.config.sql);
        app.renderer.set_icon_scale(app.config.icon_scale.clamp(ICON_SCALE_MIN, ICON_SCALE_MAX));
        app.apply_explorer_scale(app.config.explorer_text_scale);
        app.apply_window_theme();
        app.explorer.set_waker(waker.clone());
        app.start();
        // Comando da riga di comando: dopo il ripristino della sessione salvata.
        if let Some(l) = &launch {
            app.apply_launch(l);
        }
        // Il browser sveglia la UI quando note o errori cambiano.
        // Immagini e diagrammi dell'anteprima Markdown: il thread che li prepara sveglia la UI.
        crate::boundary::system::md_assets::init(waker.clone());
        // Modelli di ogni agente installato, pronti prima che si apra una tendina.
        let agents = crate::entity::chat::Engine::ALL.map(|e| (e, super::chat_glue::command_of(e, &app.config)));
        app.chat_models = chat_models::Refresh::start(agents.to_vec(), waker.clone());
        crate::boundary::system::api_client::init(waker.clone());
        crate::boundary::system::sql::init(waker.clone());
        // Processi dei pane: thread che riconosce gli agenti avviati dentro una shell.
        crate::boundary::system::pane_processes::init(waker.clone());
        // Subagent di Claude Code: thread che legge i transcript dei pane osservati.
        crate::boundary::system::subagents::init(waker.clone());
        // Fatti della sessione di destinazione: thread che legge i transcript dei pane con un agente.
        crate::boundary::system::session_facts::init(waker.clone());
        // Indice momentaneo dei termini per l'hook UserPromptSubmit (#172).
        app.prompt.terms.set_glossary_dir(crate::boundary::cli::hook::glossary_dir());
        // Controlli per sessione dell'hook della finestra del prompt (#161).
        app.prompt.controls.set_controls_dir(crate::boundary::cli::hook::controls_dir());
        // Controlli dello stato delle integrazioni (categoria «Integrazioni», #31).
        crate::boundary::system::integrations::init(waker.clone());
        browser::set_notify(Box::new(move || waker.wake(Wake::Browser)));
        // Ponte locale per `spritzer.exe mcp` (agenti che comandano il browser).
        crate::boundary::cli::mcp::serve();
        // Il browser di debug si apre come pannello a destra dentro questa finestra.
        browser::set_host(win.id());
        app.relayout();
        Ok(app)
    })
}

/// Thread della macchina (tetto per le CPU della sandbox).
pub(super) fn host_threads() -> u32 {
    std::thread::available_parallelism().map_or(1, |n| n.get() as u32)
}

/// Cartella da montare su `/work` per una sandbox aperta in `cwd` (vuota = nessuna) e l'avviso
/// da mostrare nel pane quando non viene montata.
pub(super) fn sandbox_mount(sb: &crate::entity::sandbox::SandboxConfig, cwd: &str) -> (String, Option<String>) {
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
