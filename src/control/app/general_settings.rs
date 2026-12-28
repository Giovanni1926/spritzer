//! Schede «Generali» e «Linux sandbox» del pannello impostazioni, con lo stesso impianto delle
//! schede delle connessioni (src/control/app/conn_editor.rs): a sinistra le categorie (la
//! ricerca filtra anche per nome dell'impostazione), a destra le impostazioni della categoria.
//!
//! ```text
//! ┌ Impostazioni  Generali │ Linux sandbox │ SSH │ SQL ────────────────────────────────┐
//! │ [⌕ Cerca impostazioni…] │  Aspetto                                               │
//! │ ▌◐ Aspetto              │  Temi di app, terminale ed editor, font e lingua       │
//! │  Tema, Font, Lingua     │  Tema dell'app [■ Catppuccin Mocha              ]      │
//! │  A Dimensioni del testo │  Font       [ Cascadia Mono                     ]      │
//! │  ♪ Suoni                │  Lingua     [ Italiano                          ]      │
//! │  …                      │                                                        │
//! ├─────────────────────────┴────────────────────────────────────────────────────────┤
//! │ suggerimenti dei tasti · nota                                                     │
//! └───────────────────────────────────────────────────────────────────────────────────┘
//! ```
//!
//! Ogni impostazione è un [`Setting`] (non l'indice di una riga): valore mostrato, scelte del
//! menu, ←→ e valore scelto passano tutti di qui.

use super::conn_editor::{ConnUi, Page};
use super::smallmonk_glue;
use super::{App, EXPLORER_SCALE_MAX, EXPLORER_SCALE_MIN, EXPLORER_SCALE_STEP, ICON_SCALE_MAX, ICON_SCALE_MIN, ICON_SCALE_STEP, MenuCtx, apply_theme_to, host_threads};
use crate::boundary::platform::sound;
use crate::boundary::system::{integrations, usage};
use crate::boundary::ui::conn_list::{self, Row};
use crate::boundary::ui::form::{Button, Field, Id, Item, Kind, Section, Style, Tone};
use crate::boundary::ui::menu::MenuItem;
use crate::entity::chat::Engine;
use crate::entity::config::{Config, IndexSpeed, ShiftEnter};
use crate::entity::guide::{self, Topic};
use crate::entity::integrations::{Agent, Check, Fix, State, What};
use crate::entity::i18n::{self, fill, tr};
use crate::entity::sandbox::{MEMORY_CHOICES, MAX_CPUS, MountMode};
use crate::entity::text::encoding::Encoding;
use crate::entity::theme::{self, Theme};

/// Un'impostazione delle schede «Generali» e «Linux sandbox» (il valore è l'id del campo).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Setting {
    Theme = 1,
    TerminalTheme,
    EditorTheme,
    Font,
    TerminalText,
    EditorText,
    IconScale,
    ExplorerText,
    SoundDone,
    SoundBlocked,
    SoundOnlyUnfocused,
    UsageBar,
    ClaudePlan,
    CodexPlan,
    LinkRouting,
    MaxPanes,
    Language,
    UpdateCheck,
    IndexSpeed,
    SbMemory,
    SbCpu,
    SbNetwork,
    SbMount,
    SbWritable,
    EditorEncoding,
    Scrollback,
    ShiftEnter,
    ShellIntegration,
    ShellCommand,
    ClaudeCommand,
    CodexCommand,
    OpenCodeCommand,
    CopilotCommand,
    AntigravityCommand,
    Hints,
    HintsReset,
    ChatTheme,
    ChatText,
    SmallmonkEngine,
    SmallmonkModel,
    SmallmonkEffort,
}

use Setting as S;

const ALL: [Setting; 41] = [
    S::Theme,
    S::TerminalTheme,
    S::EditorTheme,
    S::Font,
    S::TerminalText,
    S::EditorText,
    S::IconScale,
    S::ExplorerText,
    S::SoundDone,
    S::SoundBlocked,
    S::SoundOnlyUnfocused,
    S::UsageBar,
    S::ClaudePlan,
    S::CodexPlan,
    S::LinkRouting,
    S::MaxPanes,
    S::Language,
    S::UpdateCheck,
    S::IndexSpeed,
    S::SbMemory,
    S::SbCpu,
    S::SbNetwork,
    S::SbMount,
    S::SbWritable,
    S::EditorEncoding,
    S::Scrollback,
    S::ShiftEnter,
    S::ShellIntegration,
    S::ShellCommand,
    S::ClaudeCommand,
    S::CodexCommand,
    S::OpenCodeCommand,
    S::CopilotCommand,
    S::AntigravityCommand,
    S::Hints,
    S::HintsReset,
    S::ChatTheme,
    S::ChatText,
    S::SmallmonkEngine,
    S::SmallmonkModel,
    S::SmallmonkEffort,
];

/// Scelte proposte per lo scrollback (righe di storico del terminale).
const SCROLLBACK_CHOICES: [usize; 8] = [500, 1000, 2500, 5000, 10000, 25000, 50000, 100000];
const SHIFT_ENTERS: [ShiftEnter; 4] = [ShiftEnter::Auto, ShiftEnter::EscCr, ShiftEnter::Lf, ShiftEnter::Cr];

impl Setting {
    fn id(self) -> Id {
        self as Id
    }

    fn of(id: Id) -> Option<Setting> {
        ALL.iter().copied().find(|s| s.id() == id)
    }

    /// Etichetta (italiana, tradotta al disegno).
    fn label(self) -> &'static str {
        match self {
            S::Theme => "Tema dell'app",
            S::TerminalTheme => "Tema del terminale",
            S::EditorTheme => "Tema dell'editor",
            S::Font => "Font",
            S::TerminalText => "Testo dei terminali",
            S::EditorText => "Testo dell'editor",
            S::ChatTheme => "Tema delle conversazioni",
            S::ChatText => "Testo delle conversazioni",
            S::IconScale => "Icone dell'interfaccia",
            S::ExplorerText => "Testo degli explorer",
            S::SoundDone => "Agente ha finito",
            S::SoundBlocked => "Agente attende il tuo input",
            S::SoundOnlyUnfocused => "Suona solo se non stai guardando l'agente",
            S::UsageBar => "Barra consumo agenti",
            S::ClaudePlan => "Piano Claude",
            S::CodexPlan => "Piano Codex",
            S::LinkRouting => "Apertura dei link",
            S::MaxPanes => "Terminali affiancati nella pagina",
            S::Language => "Lingua",
            S::UpdateCheck => "Controlla aggiornamenti",
            S::IndexSpeed => "Velocità dell'indicizzazione",
            S::SbMemory => "Memoria",
            S::SbCpu => "CPU",
            S::SbNetwork => "Rete",
            S::SbMount => "Cartella su /work",
            S::SbWritable => "/work modificabile",
            S::EditorEncoding => "Codifica predefinita dei file",
            S::Scrollback => "Scrollback",
            S::ShiftEnter => "Shift+Invio",
            S::ShellIntegration => "Marcature dei comandi (OSC 133)",
            S::ShellCommand => "Comando della shell",
            S::ClaudeCommand => "Comando di Claude Code",
            S::CodexCommand => "Comando di Codex",
            S::OpenCodeCommand => "Comando di opencode",
            S::CopilotCommand => "Comando di GitHub Copilot",
            S::AntigravityCommand => "Comando di Antigravity",
            S::Hints => "Suggerimenti",
            S::HintsReset => "Mostra di nuovo i suggerimenti",
            S::SmallmonkEngine => "Motore",
            S::SmallmonkModel => "Modello",
            S::SmallmonkEffort => "Ragionamento",
        }
    }

    /// Interruttore Sì/No (gli altri sono scelte: menu con Invio o click, ←→ per scorrere).
    fn toggle(self) -> bool {
        matches!(
            self,
            S::SoundOnlyUnfocused | S::UsageBar | S::UpdateCheck | S::SbNetwork | S::SbWritable | S::Hints | S::ShellIntegration
        )
    }

    /// Riga che sceglie un tema (app, terminale, editor o conversazioni): menu con anteprima e ripristino.
    fn is_theme(self) -> bool {
        matches!(self, S::Theme | S::TerminalTheme | S::EditorTheme | S::ChatTheme)
    }
}

/// Nome della categoria «Integrazioni»: ha una checklist al posto delle impostazioni.
const INTEGRATIONS: &str = "Integrazioni";
/// Pulsanti di riparazione della checklist (fuori dagli id delle impostazioni).
const B_FIX_STATUSLINE: Id = 500;
const B_FIX_HOOK: Id = 501;

/// Categoria dell'elenco a sinistra: nome, icona, descrizione, impostazioni (e quelle avanzate,
/// raccolte in fondo nella sezione ripiegabile «Avanzate»).
struct Category {
    name: &'static str,
    icon: &'static str,
    about: &'static str,
    settings: &'static [Setting],
    advanced: &'static [Setting],
}

const TERMINAL_ADVANCED: [Setting; 8] = [
    S::Scrollback,
    S::ShiftEnter,
    S::ShellCommand,
    S::ClaudeCommand,
    S::CodexCommand,
    S::OpenCodeCommand,
    S::CopilotCommand,
    S::AntigravityCommand,
];

const GENERAL: [Category; 10] = [
    // Icone: glifi di Segoe Fluent Icons (`entity::style::glyph`), disegnati con `widgets::icon`.
    Category {
        name: "Aspetto",
        icon: "\u{E790}",
        about: "Temi di app, terminale, editor e conversazioni, font e lingua",
        settings: &[S::Theme, S::TerminalTheme, S::EditorTheme, S::ChatTheme, S::Font, S::Language],
        advanced: &[],
    },
    Category {
        name: "Dimensioni del testo",
        icon: "\u{E8D2}",
        about: "Grandezza di testo e icone (Ctrl+= / Ctrl+- cambiano quella dove sei)",
        settings: &[S::TerminalText, S::EditorText, S::ChatText, S::IconScale, S::ExplorerText],
        advanced: &[],
    },
    Category { name: "Editor", icon: "\u{E70F}", about: "Apertura dei file nell'editor", settings: &[S::EditorEncoding], advanced: &[] },
    Category { name: "Suoni", icon: "\u{E767}", about: "Avvisi sonori degli agenti (si sentono mentre scegli)", settings: &[S::SoundDone, S::SoundBlocked, S::SoundOnlyUnfocused], advanced: &[] },
    Category {
        name: "Agenti e consumo",
        icon: "\u{E9D9}",
        about: "Barra del consumo e piani degli abbonamenti",
        settings: &[S::UsageBar, S::ClaudePlan, S::CodexPlan],
        advanced: &[],
    },
    Category {
        name: "SmallMonk",
        icon: "\u{E8BD}",
        about: "Analista della prosa: motore, modello e ragionamento. I testi da analizzare vanno al fornitore dell'agente scelto",
        settings: &[S::SmallmonkEngine, S::SmallmonkModel, S::SmallmonkEffort],
        advanced: &[],
    },
    Category {
        name: INTEGRATIONS,
        icon: "\u{E8AB}",
        about: "Controlla e ripara il collegamento con gli agenti (Claude Code, Codex)",
        settings: &[],
        advanced: &[],
    },
    Category {
        name: "Terminali e finestre",
        icon: "\u{E8A9}",
        about: "Terminali affiancati, storico e comandi di shell e agenti",
        settings: &[S::MaxPanes, S::ShellIntegration],
        advanced: &TERMINAL_ADVANCED,
    },
    Category { name: "Link e browser", icon: "\u{E774}", about: "Dove si aprono i link cliccati nei terminali", settings: &[S::LinkRouting], advanced: &[] },
    Category {
        name: "Sistema",
        icon: "\u{E713}",
        about: "Aggiornamenti, indicizzazione e suggerimenti di Spritzer",
        settings: &[S::UpdateCheck, S::IndexSpeed, S::Hints, S::HintsReset],
        advanced: &[],
    },
];

const SANDBOX: [Category; 1] = [Category {
    name: "Sandbox",
    icon: "\u{E72E}",
    about: "Macchina Linux isolata: valgono per le nuove sandbox",
    settings: &[S::SbMemory, S::SbCpu, S::SbNetwork, S::SbMount, S::SbWritable],
    advanced: &[],
}];

fn categories(p: Page) -> &'static [Category] {
    if p == Page::Sandbox { &SANDBOX } else { &GENERAL }
}

/// Fotografia dei tre temi risolti prima dell'anteprima di un menu dei temi (Esc la rimette).
#[derive(Clone, Copy, Debug)]
struct ThemePreview {
    field: Setting,
    themes: theme::ResolvedThemes,
}

/// Stato delle due schede.
pub(super) struct GeneralUi {
    pub(super) general: ConnUi,
    pub(super) sandbox: ConnUi,
    /// Riga e temi di prima mentre il menu di una riga dei temi mostra l'anteprima (Esc li rimette).
    theme_preview: Option<ThemePreview>,
}

impl Default for GeneralUi {
    fn default() -> Self {
        GeneralUi { general: ConnUi::fixed(), sandbox: ConnUi::fixed(), theme_preview: None }
    }
}

/// Valori in percentuale proposti per una grandezza (da `min` a `max` a passi di `step`).
fn percents(min: f32, max: f32, step: f32) -> Vec<u32> {
    let (a, b, s) = ((min * 100.0).round() as u32, (max * 100.0).round() as u32, (step * 100.0).round() as u32);
    (a..=b).step_by(s.max(1) as usize).collect()
}

impl App {
    /// La scheda «Generali» o «Linux sandbox» diventa visibile.
    pub(super) fn general_page_opened(&mut self, p: Page) {
        let ui = self.cui_mut(p);
        if !ui.opened {
            ui.opened = true;
            ui.list.sel = 0;
        }
        ui.in_form = false;
        self.general_open_for_search(p);
        self.integrations_refresh(p);
    }

    /// Apre le impostazioni sulla categoria «Integrazioni» (dal suggerimento «stato non arriva»).
    pub(super) fn open_settings_integrations(&mut self) {
        self.conn_leave();
        self.settings_page = super::SETTINGS_PAGE_GENERAL;
        self.open_settings();
        let idx = GENERAL.iter().position(is_integrations).unwrap_or(0);
        let ui = self.cui_mut(Page::General);
        ui.list.sel = idx;
        ui.list.search = Default::default();
        ui.in_form = false;
        self.integrations_refresh(Page::General);
    }

    /// Guida del sito della categoria scelta (`None` = nessuna guida, nessuna icona «?»).
    pub(super) fn general_topic(&self, p: Page) -> Option<Topic> {
        let cats = categories(p);
        let c = cats.get(self.cui(p).list.sel).or(cats.first())?;
        if p == Page::Sandbox { Some(Topic::Sandbox) } else { guide::topic_of_category(c.name) }
    }

    /// Se la categoria scelta è «Integrazioni», rifà i controlli (in background).
    pub(super) fn integrations_refresh(&self, p: Page) {
        let cats = categories(p);
        if cats.get(self.cui(p).list.sel).is_some_and(is_integrations) {
            recheck(&self.config);
        }
    }

    /// Pulsante «Installa»/«Aggiungi» della checklist: ripara e rifà il controllo.
    pub(super) fn general_button(&mut self, id: Id) {
        let Some(fix) = fix_of_button(id) else { return };
        self.status_msg = self.repair(fix);
        recheck(&self.config);
    }

    /// Esegue la riparazione con le funzioni di collegamento esistenti (`statusline::toggle`,
    /// `hook::toggle`). Il pulsante è già la conferma: si arma e si conferma in un colpo solo, ma
    /// solo se il collegamento non c'è (mai scollegare da qui).
    fn repair(&mut self, fix: Fix) -> String {
        use crate::boundary::cli::{hook, statusline};
        let Some(path) = statusline::claude_settings_path() else { return tr("USERPROFILE non impostato").to_string() };
        match fix {
            Fix::StatusLine => {
                if statusline::link_state(&path) == statusline::LinkState::Linked {
                    return tr("statusLine già collegata").to_string();
                }
                self.usage.link_pending = None;
                statusline::toggle(&mut self.config, &mut self.usage.link_pending);
                let msg = statusline::toggle(&mut self.config, &mut self.usage.link_pending);
                self.general_saved(S::UsageBar);
                msg
            }
            Fix::Hook => {
                if hook::link_state(&path) == statusline::LinkState::Linked {
                    return tr("Hook già collegati").to_string();
                }
                self.hook_link_pending = None;
                hook::toggle(&mut self.hook_link_pending);
                hook::toggle(&mut self.hook_link_pending)
            }
            Fix::Mcp => tr("La registrazione del server MCP si fa a mano").to_string(),
        }
    }

    /// Categorie che contengono la ricerca (nel nome, nella descrizione, in quello o nell'aiuto
    /// di un'impostazione).
    pub(super) fn general_rows(&self, p: Page) -> Vec<Row> {
        let q = self.cui(p).list.search.text.clone();
        categories(p)
            .iter()
            .enumerate()
            .filter(|(_, c)| self.category_matches(c, &q))
            .map(|(i, c)| Row::Item {
                key: i,
                label: tr(c.name).to_string(),
                sub: if is_integrations(c) {
                    Agent::ALL.iter().map(|a| a.label()).collect::<Vec<_>>().join(", ")
                } else {
                    c.settings.iter().map(|s| tr(short_label(*s))).collect::<Vec<_>>().join(", ")
                },
                swatch: None,
                icon: c.icon,
                badge: None,
            })
            .collect()
    }

    fn category_matches(&self, c: &Category, q: &str) -> bool {
        let hay = category_hay(c, &|s| self.general_help(s));
        let refs: Vec<&str> = hay.iter().map(String::as_str).collect();
        conn_list::matches(q, &refs)
    }

    fn setting_matches(&self, s: Setting, q: &str) -> bool {
        let help = self.general_help(s);
        conn_list::matches(q, &[tr(s.label()), help.as_str()])
    }

    /// Una ricerca che trova un'impostazione avanzata apre la sua sezione per mostrarla.
    pub(super) fn general_open_for_search(&mut self, p: Page) {
        let q = self.cui(p).list.search.text.clone();
        if q.trim().is_empty() {
            return;
        }
        let cats = categories(p);
        let Some(c) = cats.get(self.cui(p).list.sel).or(cats.first()) else { return };
        if c.advanced.iter().any(|s| self.setting_matches(*s, &q)) {
            let key = advanced_key(c);
            self.cui_mut(p).form.set_section_open(&key, true);
        }
    }

    /// Aiuto dell'impostazione (mostrato sotto il campo e cercato dalla ricerca).
    fn general_help(&self, s: Setting) -> String {
        match s {
            S::Theme => tr(if self.theme.is_dark() { "tema scuro · l'elenco mostra l'anteprima mentre ti sposti" } else { "tema chiaro · l'elenco mostra l'anteprima mentre ti sposti" }).to_string(),
            S::TerminalTheme | S::EditorTheme | S::ChatTheme => tr("«Segui il tema dell'app» lo eredita dall'app · anteprima mentre ti sposti").to_string(),
            S::Font => tr("font monospazio dei terminali e dell'editor").to_string(),
            S::EditorEncoding => tr("Per i file senza BOM che non sono UTF-8 valido").to_string(),
            S::Hints => tr("No = nessun riquadro con consigli alla prima occasione").to_string(),
            S::HintsReset => tr("Invio o click: i suggerimenti già visti ricompaiono").to_string(),
            S::SoundOnlyUnfocused => tr("No = suona sempre, anche se stai guardando l'agente").to_string(),
            S::SbNetwork => tr(if self.config.sandbox.network { "internet tramite spritzer" } else { "sandbox isolata" }).to_string(),
            S::SbWritable => tr(if self.config.sandbox.writable { "la sandbox può scrivere nella cartella" } else { "sola lettura" }).to_string(),
            S::SbMount if self.config.sandbox.mount == MountMode::Folder => tr("la cartella fissa è mount_dir in [sandbox] di config.toml").to_string(),
            S::Scrollback => tr("righe di storico del terminale (scorrimento); vale per i nuovi terminali").to_string(),
            S::ShiftEnter => tr("cosa invia Shift+Invio nel terminale; si applica subito").to_string(),
            S::IndexSpeed => tr("gentile lascia reattivi Esplora risorse e Start").to_string(),
            S::ShellIntegration => tr("comando, output e codice di uscita dei comandi eseguiti; vale per le nuove shell").to_string(),
            S::ShellCommand => tr("riga di comando della shell; vuoto = pwsh.exe se c'è, altrimenti powershell.exe").to_string(),
            S::ClaudeCommand | S::CodexCommand | S::OpenCodeCommand | S::CopilotCommand | S::AntigravityCommand => tr("riga di comando dell'agente (con cmd /c)").to_string(),
            S::SmallmonkEngine => tr("L'agente CLI che analizza la prosa: i testi da analizzare vanno al fornitore dell'agente scelto").to_string(),
            S::SmallmonkModel => tr("modello dell'agente scelto, fra quelli letti all'avvio (chat-models.json)").to_string(),
            S::SmallmonkEffort => tr("livello di ragionamento del modello scelto").to_string(),
            _ => String::new(),
        }
    }

    /// Impostazioni della categoria scelta, con in fondo la sezione «Avanzate» ripiegabile.
    pub(super) fn general_items(&self, p: Page) -> Vec<Item> {
        let cats = categories(p);
        let Some(c) = cats.get(self.cui(p).list.sel).or(cats.first()) else { return Vec::new() };
        let mut v = vec![Item::Title { text: tr(c.name).to_string(), sub: tr(c.about).to_string(), swatch: None }];
        if is_integrations(c) {
            v.extend(check_items(integrations::checks().as_deref()));
            return v;
        }
        v.extend(c.settings.iter().map(|&s| Item::Field(self.general_field(s))));
        if !c.advanced.is_empty() {
            let key = advanced_key(c);
            let open = self.cui(p).form.section_open(&key, false);
            v.push(Item::Section(Section::collapsible(key, "Avanzate", open)));
            v.extend(c.advanced.iter().map(|&s| Item::Field(self.general_field(s))));
        }
        v
    }

    fn general_field(&self, s: Setting) -> Field {
        let help = self.general_help(s);
        if s.toggle() {
            let on = match s {
                S::SoundOnlyUnfocused => self.config.sound_only_unfocused,
                S::UsageBar => self.config.usage_bar,
                S::UpdateCheck => self.config.update_check,
                S::Hints => self.config.hints,
                S::ShellIntegration => self.config.shell_integration,
                S::SbNetwork => self.config.sandbox.network,
                _ => self.config.sandbox.writable,
            };
            return Field::toggle(s.id(), s.label(), on).help(help);
        }
        let text = matches!(
            s,
            S::ShellCommand | S::ClaudeCommand | S::CodexCommand | S::OpenCodeCommand | S::CopilotCommand | S::AntigravityCommand
        );
        let kind = if text { Kind::Text } else { Kind::Choice };
        let mut f = Field::new(s.id(), s.label(), kind, &self.general_code(s)).help(help);
        if !text {
            f = f.display(self.general_value(s));
        }
        f = match s {
            S::ShellCommand => f.placeholder(tr("pwsh.exe se nel PATH, altrimenti powershell.exe")),
            S::ClaudeCommand => f.placeholder("claude"),
            S::CodexCommand => f.placeholder("codex"),
            S::OpenCodeCommand => f.placeholder("opencode"),
            S::CopilotCommand => f.placeholder("copilot"),
            S::AntigravityCommand => f.placeholder("agy"),
            _ => f,
        };
        let accent = match s {
            S::Theme => Some(self.theme.accent),
            S::TerminalTheme => Some(self.terminal_theme.accent),
            S::EditorTheme => Some(self.editor_theme.accent),
            S::ChatTheme => Some(self.chat_theme.accent),
            _ => None,
        };
        if let Some(accent) = accent { f.swatch(Some(accent)) } else { f }
    }

    /// Codice del valore attuale (confrontato con le scelte del menu).
    fn general_code(&self, s: Setting) -> String {
        let c = &self.config;
        match s {
            S::Theme => self.theme.name.to_string(),
            S::TerminalTheme => theme::find(&c.terminal_theme).map(|t| t.name).unwrap_or("").to_string(),
            S::EditorTheme => theme::find(&c.editor_theme).map(|t| t.name).unwrap_or("").to_string(),
            S::ChatTheme => theme::find(&c.chat_theme).map(|t| t.name).unwrap_or("").to_string(),
            S::ChatText => format!("{:.0}", c.chat_font_size),
            S::Font => self.renderer.font_family().to_string(),
            S::TerminalText => format!("{:.0}", self.renderer.font_size()),
            S::EditorText => format!("{:.0}", self.explorer.zoom() * 100.0),
            S::IconScale => format!("{:.0}", self.renderer.icon_scale() * 100.0),
            S::ExplorerText => format!("{:.0}", self.renderer.explorer_scale() * 100.0),
            S::SoundDone => c.sound_done.clone(),
            S::SoundBlocked => c.sound_blocked.clone(),
            S::ClaudePlan => c.claude_plan.clone(),
            S::CodexPlan => c.codex_plan.clone(),
            S::LinkRouting => c.link_routing.clone(),
            S::MaxPanes => c.max_panes.max(1).to_string(),
            S::Language => i18n::lang().id().to_string(),
            S::IndexSpeed => c.index_speed.id().to_string(),
            S::SbMemory => c.sandbox.memory().to_string(),
            S::SbCpu => c.sandbox.cpu_count(host_threads()).to_string(),
            S::SbMount => format!("{:?}", c.sandbox.mount),
            S::EditorEncoding => c.editor_encoding().name().to_string(),
            S::Scrollback => c.scrollback.to_string(),
            S::ShiftEnter => shift_enter_code(c.shift_enter).to_string(),
            S::ShellCommand => c.shell_command.clone(),
            S::ClaudeCommand => c.claude_command.clone(),
            S::CodexCommand => c.codex_command.clone(),
            S::OpenCodeCommand => c.opencode_command.clone(),
            S::CopilotCommand => c.copilot_command.clone(),
            S::AntigravityCommand => c.antigravity_command.clone(),
            S::SmallmonkEngine => c.smallmonk_engine_value().id().to_string(),
            S::SmallmonkModel => c.smallmonk_model.clone(),
            S::SmallmonkEffort => c.smallmonk_effort.clone(),
            _ => String::new(),
        }
    }

    /// Valore mostrato nel campo.
    fn general_value(&self, s: Setting) -> String {
        let c = &self.config;
        match s {
            S::Theme => self.theme.name.to_string(),
            S::TerminalTheme => theme_display_value(&c.terminal_theme),
            S::EditorTheme => theme_display_value(&c.editor_theme),
            S::ChatTheme => theme_display_value(&c.chat_theme),
            S::ChatText if c.chat_font_size <= 0.0 => tr("Come i terminali").to_string(),
            S::ChatText => format!("{:.0} pt", c.chat_font_size),
            S::Font => self.renderer.font_family().to_string(),
            S::TerminalText => format!("{:.0} pt", self.renderer.font_size()),
            S::EditorText | S::IconScale | S::ExplorerText => format!("{}%", self.general_code(s)),
            S::SoundDone => tr_owned(&sound::label(&c.sound_done)),
            S::SoundBlocked => tr_owned(&sound::label(&c.sound_blocked)),
            S::ClaudePlan if c.claude_plan.is_empty() => match c.claude_plan_detected.as_deref() {
                Some(id) => format!("{} · {}", tr("Automatico"), usage::plan_label(usage::Agent::Claude, id)),
                None => tr("Automatico (non rilevato)").to_string(),
            },
            S::ClaudePlan => usage::plan_label(usage::Agent::Claude, &c.claude_plan).to_string(),
            S::CodexPlan => usage::plan_label(usage::Agent::Codex, &c.codex_plan).to_string(),
            S::LinkRouting => tr(routing_label(&c.link_routing)).to_string(),
            S::MaxPanes => fill("{} (gli altri in tab)", &[&c.max_panes.max(1).to_string()]),
            S::Language => i18n::lang().label().to_string(),
            S::IndexSpeed => tr(index_speed_label(c.index_speed)).to_string(),
            S::SbMemory => format!("{} MB", c.sandbox.memory()),
            S::SbCpu => c.sandbox.cpu_count(host_threads()).to_string(),
            S::SbMount => match c.sandbox.mount {
                MountMode::Folder if !c.sandbox.mount_dir.trim().is_empty() => c.sandbox.mount_dir.trim().to_string(),
                m => tr(mount_label(m)).to_string(),
            },
            S::EditorEncoding => c.editor_encoding().label().to_string(),
            S::Scrollback => fill("{} righe di storico", &[&c.scrollback.to_string()]),
            S::ShiftEnter => tr(shift_enter_label(c.shift_enter)).to_string(),
            S::ShellCommand => c.shell_command.clone(),
            S::ClaudeCommand => c.claude_command.clone(),
            S::CodexCommand => c.codex_command.clone(),
            S::OpenCodeCommand => c.opencode_command.clone(),
            S::CopilotCommand => c.copilot_command.clone(),
            S::AntigravityCommand => c.antigravity_command.clone(),
            S::SmallmonkEngine => c.smallmonk_engine_value().name().to_string(),
            S::SmallmonkModel => smallmonk_glue::model_label(&self.chat_catalog, c.smallmonk_engine_value(), &c.smallmonk_model),
            S::SmallmonkEffort => smallmonk_glue::effort_label(&self.chat_catalog, c.smallmonk_engine_value(), &c.smallmonk_model, &c.smallmonk_effort),
            S::HintsReset => fill("{} già visti", &[&c.hints_seen.len().to_string()]),
            _ => String::new(),
        }
    }

    /// Scelte del menu (etichetta, codice); i titoli dei gruppi hanno il codice [`HEADER`].
    /// Vuoto: Invio e click cambiano subito il valore (collegamenti a Claude Code).
    pub(super) fn general_choices(&self, id: Id) -> Vec<(String, String)> {
        let Some(s) = Setting::of(id) else { return Vec::new() };
        let pct = |min: f32, max: f32, step: f32| -> Vec<(String, String)> { percents(min, max, step).into_iter().map(|p| (format!("{p}%"), p.to_string())).collect() };
        match s {
            S::Theme | S::TerminalTheme | S::EditorTheme | S::ChatTheme => theme_choices_for(s).unwrap_or_default(),
            S::Font => self.fonts.iter().map(|f| (f.clone(), f.clone())).collect(),
            S::TerminalText => (6..=36).map(|p| (format!("{p} pt"), p.to_string())).collect(),
            S::EditorText => pct(0.5, 3.0, 0.1),
            S::ChatText => std::iter::once((tr("Come i terminali").to_string(), "0".to_string())).chain((6..=36).map(|p| (format!("{p} pt"), p.to_string()))).collect(),
            S::IconScale => pct(ICON_SCALE_MIN, ICON_SCALE_MAX, ICON_SCALE_STEP),
            S::ExplorerText => pct(EXPLORER_SCALE_MIN, EXPLORER_SCALE_MAX, EXPLORER_SCALE_STEP),
            S::SoundDone | S::SoundBlocked => sound::CHOICES.iter().map(|(v, l)| (tr(l).to_string(), v.to_string())).collect(),
            S::ClaudePlan => usage::CLAUDE_PLANS
                .iter()
                .map(|(v, l)| (if v.is_empty() { tr("Automatico (piano rilevato)") } else { tr(l) }.to_string(), v.to_string()))
                .collect(),
            S::CodexPlan => usage::CODEX_PLANS.iter().map(|(v, l)| (tr(l).to_string(), v.to_string())).collect(),
            S::LinkRouting => ["auto", "internal", "external"].iter().map(|v| (tr(routing_label(v)).to_string(), v.to_string())).collect(),
            S::MaxPanes => (1..=12).map(|n| (n.to_string(), n.to_string())).collect(),
            S::Language => [i18n::Lang::It, i18n::Lang::En].iter().map(|l| (l.label().to_string(), l.id().to_string())).collect(),
            S::IndexSpeed => IndexSpeed::ALL.iter().map(|s| (tr(index_speed_label(*s)).to_string(), s.id().to_string())).collect(),
            S::SbMemory => MEMORY_CHOICES.iter().map(|m| (format!("{m} MB"), m.to_string())).collect(),
            S::SbCpu => (1..=MAX_CPUS.min(host_threads().max(1))).map(|n| (n.to_string(), n.to_string())).collect(),
            S::SbMount => MountMode::ALL.iter().map(|m| (tr(mount_label(*m)).to_string(), format!("{m:?}"))).collect(),
            S::EditorEncoding => Encoding::all().iter().map(|e| (e.label().to_string(), e.name().to_string())).collect(),
            S::Scrollback => SCROLLBACK_CHOICES.iter().map(|n| (fill("{} righe di storico", &[&n.to_string()]), n.to_string())).collect(),
            S::ShiftEnter => SHIFT_ENTERS.iter().map(|e| (tr(shift_enter_label(*e)).to_string(), shift_enter_code(*e).to_string())).collect(),
            S::SmallmonkEngine => smallmonk_glue::engine_choices(),
            S::SmallmonkModel => smallmonk_glue::model_choices(&self.chat_catalog, self.config.smallmonk_engine_value()),
            S::SmallmonkEffort => {
                smallmonk_glue::effort_choices(&self.chat_catalog, self.config.smallmonk_engine_value(), &self.config.smallmonk_model)
            }
            _ => Vec::new(),
        }
    }

    /// Voce del menu di un campo: i temi col quadratino dei colori, i titoli dei gruppi.
    pub(super) fn general_menu_item(&self, id: Id, n: u32, label: &str, value: &str) -> MenuItem {
        general_menu_item_for(id, n, label, value, self.theme)
    }

    /// Valore scelto nel menu o con l'interruttore.
    pub(super) fn general_apply(&mut self, id: Id, v: &str) {
        let Some(s) = Setting::of(id) else { return };
        let on = v == "1";
        let num = v.trim().parse::<f32>().ok();
        match s {
            S::Theme | S::TerminalTheme | S::EditorTheme | S::ChatTheme => {
                if !write_theme_key(&mut self.config, s, v) {
                    return;
                }
                self.apply_theme_setting(s);
            }
            S::Font => {
                let _ = self.renderer.set_font_family(v);
                self.config.font_family = v.to_string();
                self.relayout();
            }
            S::TerminalText => {
                let Some(pt) = num else { return };
                let _ = self.renderer.set_font_size(pt);
                self.config.font_size = self.renderer.font_size();
                self.relayout();
            }
            S::ChatText => {
                let Some(pt) = num else { return };
                self.set_chat_text(pt);
            }
            S::EditorText => {
                let Some(p) = num else { return };
                self.explorer.set_zoom(p / 100.0);
                self.config.editor_zoom = self.explorer.zoom();
            }
            S::IconScale => {
                let Some(p) = num else { return };
                self.renderer.set_icon_scale((p / 100.0).clamp(ICON_SCALE_MIN, ICON_SCALE_MAX));
                self.config.icon_scale = self.renderer.icon_scale();
            }
            S::ExplorerText => {
                let Some(p) = num else { return };
                self.apply_explorer_scale(p / 100.0);
                self.config.explorer_text_scale = self.renderer.explorer_scale();
                self.relayout();
            }
            S::SoundDone | S::SoundBlocked => {
                sound::play(v); // anteprima
                if s == S::SoundDone { self.config.sound_done = v.to_string() } else { self.config.sound_blocked = v.to_string() }
            }
            S::ClaudePlan => self.config.claude_plan = v.to_string(),
            S::CodexPlan => self.config.codex_plan = v.to_string(),
            S::LinkRouting => self.config.link_routing = v.to_string(),
            S::MaxPanes => self.config.max_panes = v.parse::<usize>().unwrap_or(1).clamp(1, 12),
            S::Language => self.set_language(i18n::Lang::from_id(v)),
            S::IndexSpeed => {
                let Some(speed) = IndexSpeed::from_id(v) else { return };
                self.config.set_index_speed(speed);
                self.idx.registry.set_speed(speed);
            }
            S::EditorEncoding => {
                let Some(e) = Encoding::from_name(v) else { return };
                self.set_editor_encoding(e);
            }
            S::SbMemory => self.config.sandbox.memory_mib = v.parse().unwrap_or(1024),
            S::SbCpu => self.config.sandbox.cpus = v.parse().unwrap_or(1),
            S::SbMount => {
                if let Some(m) = MountMode::ALL.iter().find(|m| format!("{m:?}") == v) {
                    self.config.sandbox.mount = *m;
                }
            }
            S::Scrollback => self.config.scrollback = v.parse::<usize>().unwrap_or(5000).max(100),
            S::ShiftEnter => self.config.shift_enter = shift_enter_from_code(v),
            S::ShellCommand => self.config.shell_command = v.trim().to_string(),
            S::ClaudeCommand => self.config.claude_command = v.trim().to_string(),
            S::CodexCommand => self.config.codex_command = v.trim().to_string(),
            S::OpenCodeCommand => self.config.opencode_command = v.trim().to_string(),
            S::CopilotCommand => self.config.copilot_command = v.trim().to_string(),
            S::AntigravityCommand => self.config.antigravity_command = v.trim().to_string(),
            S::SmallmonkEngine => {
                let Some(engine) = Engine::from_id(v) else { return };
                smallmonk_glue::set_engine(&mut self.config, engine);
                self.smallmonk_align();
            }
            S::SmallmonkModel => {
                smallmonk_glue::set_model(&mut self.config, &self.chat_catalog, v);
                self.smallmonk_align();
            }
            S::SmallmonkEffort => {
                self.config.smallmonk_effort = v.trim().to_string();
                self.smallmonk_align();
            }
            // Interruttori: si cambia solo se il valore è davvero diverso.
            S::SoundOnlyUnfocused if on != self.config.sound_only_unfocused => return self.general_cycle(id, 1),
            S::UsageBar if on != self.config.usage_bar => return self.general_cycle(id, 1),
            S::UpdateCheck if on != self.config.update_check => return self.general_cycle(id, 1),
            S::Hints if on != self.config.hints => return self.general_cycle(id, 1),
            S::ShellIntegration if on != self.config.shell_integration => return self.general_cycle(id, 1),
            S::SbNetwork if on != self.config.sandbox.network => return self.general_cycle(id, 1),
            S::SbWritable if on != self.config.sandbox.writable => return self.general_cycle(id, 1),
            _ => return,
        }
        self.general_saved(s);
    }

    /// ←→ su un'impostazione (e Invio su quelle senza menu): valore precedente o successivo.
    pub(super) fn general_cycle(&mut self, id: Id, delta: i32) {
        let Some(s) = Setting::of(id) else { return };
        let cycle = |i: usize, n: usize| ((i as i32 + delta).rem_euclid(n as i32)) as usize;
        match s {
            S::Theme => {
                let t = &theme::THEMES[cycle(theme::index_of(self.theme.name), theme::THEMES.len())];
                self.config.theme = t.name.to_string();
                self.set_theme(t);
            }
            S::TerminalTheme | S::EditorTheme | S::ChatTheme => {
                let key = match s {
                    S::TerminalTheme => &mut self.config.terminal_theme,
                    S::ChatTheme => &mut self.config.chat_theme,
                    _ => &mut self.config.editor_theme,
                };
                let current = key.as_str();
                let i = theme::find(current).map(|t| theme::index_of(t.name) + 1).unwrap_or(0);
                let next = cycle(i, theme::THEMES.len() + 1);
                let value = if next == 0 { String::new() } else { theme::THEMES[next - 1].name.to_string() };
                *key = value;
                self.apply_theme_setting(s);
            }
            S::Font => {
                if self.fonts.is_empty() {
                    return;
                }
                let cur = self.fonts.iter().position(|f| f.eq_ignore_ascii_case(self.renderer.font_family())).unwrap_or(0);
                let family = self.fonts[cycle(cur, self.fonts.len())].clone();
                let _ = self.renderer.set_font_family(&family);
                self.config.font_family = family;
                self.relayout();
            }
            S::TerminalText => {
                let _ = self.renderer.set_font_size(self.renderer.font_size() + delta as f32);
                self.config.font_size = self.renderer.font_size();
                self.relayout();
            }
            S::ChatText => self.set_chat_text(self.chat_text() + delta as f32),
            S::EditorText => {
                // A passi del 10%, partendo dal valore arrotondato (Ctrl+= / Ctrl+- vanno per 1,1×).
                let z = ((self.explorer.zoom() * 10.0).round() + delta as f32) / 10.0;
                self.explorer.set_zoom(z);
                self.config.editor_zoom = self.explorer.zoom();
            }
            S::IconScale => {
                let k = ((self.renderer.icon_scale() / ICON_SCALE_STEP).round() + delta as f32) * ICON_SCALE_STEP;
                self.renderer.set_icon_scale(k.clamp(ICON_SCALE_MIN, ICON_SCALE_MAX));
                self.config.icon_scale = self.renderer.icon_scale();
            }
            S::ExplorerText => {
                let k = ((self.renderer.explorer_scale() / EXPLORER_SCALE_STEP).round() + delta as f32) * EXPLORER_SCALE_STEP;
                self.apply_explorer_scale(k);
                self.config.explorer_text_scale = self.renderer.explorer_scale();
                self.relayout();
            }
            S::SoundDone | S::SoundBlocked => {
                let current = if s == S::SoundDone { &self.config.sound_done } else { &self.config.sound_blocked };
                let next = sound::index_of(current).map_or(0, |i| cycle(i, sound::CHOICES.len()));
                let value = sound::CHOICES[next].0.to_string();
                sound::play(&value); // anteprima
                if s == S::SoundDone { self.config.sound_done = value } else { self.config.sound_blocked = value }
            }
            S::SoundOnlyUnfocused => self.config.sound_only_unfocused = !self.config.sound_only_unfocused,
            S::UsageBar => {
                self.config.usage_bar = !self.config.usage_bar;
                self.relayout();
            }
            S::ClaudePlan => self.config.claude_plan = usage::next_plan(usage::Agent::Claude, &self.config.claude_plan, delta),
            S::CodexPlan => self.config.codex_plan = usage::next_plan(usage::Agent::Codex, &self.config.codex_plan, delta),
            S::LinkRouting => {
                let all = ["auto", "internal", "external"];
                let i = all.iter().position(|v| *v == self.config.link_routing).unwrap_or(0);
                self.config.link_routing = all[cycle(i, all.len())].to_string();
            }
            S::MaxPanes => self.config.max_panes = (self.config.max_panes.max(1) as i32 + delta).clamp(1, 12) as usize,
            S::Language => {
                let next = if i18n::lang() == i18n::Lang::It { i18n::Lang::En } else { i18n::Lang::It };
                self.set_language(next);
            }
            S::IndexSpeed => {
                let all = IndexSpeed::ALL;
                let i = all.iter().position(|s| *s == self.config.index_speed).unwrap_or(0);
                let next = all[cycle(i, all.len())];
                self.config.set_index_speed(next);
                self.idx.registry.set_speed(next);
            }
            S::UpdateCheck => {
                self.config.update_check = !self.config.update_check;
                self.updater.set_enabled(self.config.update_check);
            }
            S::Hints => {
                self.config.hints = !self.config.hints;
                if !self.config.hints {
                    self.close_hint(false);
                }
            }
            S::ShellIntegration => self.config.shell_integration = !self.config.shell_integration,
            S::HintsReset => {
                self.config.reset_hints_seen();
                self.status_msg = tr("i suggerimenti già visti ricompariranno").to_string();
            }
            S::SbMemory => self.config.sandbox.step_memory(delta),
            S::SbCpu => self.config.sandbox.step_cpus(delta, host_threads()),
            S::SbNetwork => self.config.sandbox.network = !self.config.sandbox.network,
            S::SbMount => self.config.sandbox.step_mount(delta),
            S::SbWritable => self.config.sandbox.writable = !self.config.sandbox.writable,
            S::EditorEncoding => {
                let all = Encoding::all();
                let i = all.iter().position(|e| *e == self.config.editor_encoding()).unwrap_or(0);
                self.set_editor_encoding(all[cycle(i, all.len())]);
            }
            S::Scrollback => {
                let cur = self.config.scrollback;
                let i = SCROLLBACK_CHOICES
                    .iter()
                    .position(|&n| n == cur)
                    .or_else(|| SCROLLBACK_CHOICES.iter().position(|&n| n > cur))
                    .unwrap_or(SCROLLBACK_CHOICES.len() - 1);
                self.config.scrollback = SCROLLBACK_CHOICES[cycle(i, SCROLLBACK_CHOICES.len())];
            }
            S::ShiftEnter => {
                let i = SHIFT_ENTERS.iter().position(|e| *e == self.config.shift_enter).unwrap_or(0);
                self.config.shift_enter = SHIFT_ENTERS[cycle(i, SHIFT_ENTERS.len())];
            }
            S::ShellCommand | S::ClaudeCommand | S::CodexCommand | S::OpenCodeCommand | S::CopilotCommand | S::AntigravityCommand => {}
            S::SmallmonkEngine => {
                let choices = smallmonk_glue::engine_choices();
                if choices.is_empty() {
                    return;
                }
                let cur = self.config.smallmonk_engine_value().id();
                let i = choices.iter().position(|(_, v)| v == cur).unwrap_or(0);
                if let Some(engine) = Engine::from_id(&choices[cycle(i, choices.len())].1) {
                    smallmonk_glue::set_engine(&mut self.config, engine);
                }
                self.smallmonk_align();
            }
            S::SmallmonkModel => {
                let engine = self.config.smallmonk_engine_value();
                let choices = smallmonk_glue::model_choices(&self.chat_catalog, engine);
                if choices.is_empty() {
                    return;
                }
                let i = choices.iter().position(|(_, v)| v == &self.config.smallmonk_model).unwrap_or(0);
                let next = choices[cycle(i, choices.len())].1.clone();
                smallmonk_glue::set_model(&mut self.config, &self.chat_catalog, &next);
                self.smallmonk_align();
            }
            S::SmallmonkEffort => {
                let engine = self.config.smallmonk_engine_value();
                let choices = smallmonk_glue::effort_choices(&self.chat_catalog, engine, &self.config.smallmonk_model);
                let i = choices.iter().position(|(_, v)| v == &self.config.smallmonk_effort).unwrap_or(0);
                self.config.smallmonk_effort = choices[cycle(i, choices.len())].1.clone();
                self.smallmonk_align();
            }
        }
        self.general_saved(s);
    }

    /// Dopo una modifica: salva `config.toml` e ridisegna.
    fn general_saved(&mut self, s: Setting) {
        if matches!(s, S::SbMemory | S::SbCpu | S::SbNetwork | S::SbMount | S::SbWritable) {
            self.status_msg = tr("vale per le nuove sandbox").to_string();
        }
        if let Err(e) = self.config.save() {
            self.status_msg = fill("salvataggio impostazioni: {}", &[&e.to_string()]);
        }
        self.invalidate();
    }

    /// Grandezza del testo delle conversazioni, in punti.
    pub(super) fn chat_text(&self) -> f32 {
        if self.config.chat_font_size > 0.0 { self.config.chat_font_size } else { self.renderer.font_size() }
    }

    /// Cambia la grandezza del testo delle conversazioni (senza salvarla); 0 = come i terminali.
    pub(super) fn set_chat_text(&mut self, pt: f32) {
        self.config.chat_font_size = if pt <= 0.0 { 0.0 } else { pt.clamp(6.0, 36.0) };
        self.relayout();
    }

    /// Applica i temi risolti (senza cambiarne le chiavi): l'app con la barra del titolo e
    /// il browser, i terminali aperti se cambia il loro tema, l'editor; poi ridisegna tutto.
    fn set_resolved_themes(&mut self, themes: theme::ResolvedThemes) {
        let app_changed = !std::ptr::eq(self.theme, themes.app);
        let terminal_changed = !std::ptr::eq(self.terminal_theme, themes.terminal);
        let editor_changed = !std::ptr::eq(self.editor_theme, themes.editor);
        let chat_changed = !std::ptr::eq(self.chat_theme, themes.chat);
        if !app_changed && !terminal_changed && !editor_changed && !chat_changed {
            return;
        }
        self.theme = themes.app;
        self.terminal_theme = themes.terminal;
        self.editor_theme = themes.editor;
        self.chat_theme = themes.chat;
        if chat_changed {
            // I diagrammi hanno i colori del tema.
            self.relayout();
        }
        if terminal_changed {
            for p in self.panes.values_mut().filter_map(|p| p.term_mut()) {
                apply_theme_to(&mut p.vt, themes.terminal);
                p.vt.refresh();
            }
        }
        if app_changed {
            // Le interrogazioni dei colori (OSC 10/11), la barra del titolo e il browser
            // ora rispondono col nuovo tema dell'app.
            self.apply_window_theme();
        }
        self.invalidate();
    }

    /// Applica un tema all'app: terminale ed editor restano quelli configurati, o seguono `t`
    /// se vuoti/sconosciuti (senza salvarlo).
    fn set_theme(&mut self, t: &'static Theme) {
        let themes = theme::ResolvedThemes {
            app: t,
            terminal: theme::resolve_terminal(&self.config, t),
            editor: theme::resolve_editor(&self.config, t),
            chat: theme::resolve_chat(&self.config, t),
        };
        self.set_resolved_themes(themes);
    }

    /// Temi in uso.
    fn themes(&self) -> theme::ResolvedThemes {
        theme::ResolvedThemes { app: self.theme, terminal: self.terminal_theme, editor: self.editor_theme, chat: self.chat_theme }
    }

    /// Applica solo il tema dei terminali aperti (senza salvarlo).
    fn apply_terminal_theme(&mut self, t: &'static Theme) {
        let themes = theme::ResolvedThemes { terminal: t, ..self.themes() };
        self.set_resolved_themes(themes);
    }

    /// Applica solo il tema dell'editor (senza salvarlo).
    fn apply_editor_theme(&mut self, t: &'static Theme) {
        let themes = theme::ResolvedThemes { editor: t, ..self.themes() };
        self.set_resolved_themes(themes);
    }

    /// Applica i temi risolti dalle chiavi di `config` per la riga scelta (dopo una conferma).
    fn apply_theme_setting(&mut self, s: Setting) {
        let app = self.theme;
        match s {
            S::Theme => {
                let t = theme::by_name(&self.config.theme);
                self.set_theme(t);
            }
            S::TerminalTheme => {
                let t = theme::resolve_terminal(&self.config, app);
                self.apply_terminal_theme(t);
            }
            S::EditorTheme => {
                let t = theme::resolve_editor(&self.config, app);
                self.apply_editor_theme(t);
            }
            S::ChatTheme => {
                let chat = theme::resolve_chat(&self.config, app);
                self.set_resolved_themes(theme::ResolvedThemes { chat, ..self.themes() });
            }
            _ => {}
        }
    }

    /// Codifica predefinita dei file nell'editor (config ed explorer).
    fn set_editor_encoding(&mut self, e: Encoding) {
        self.config.editor_encoding = e.name().to_string();
        // Il workspace attivo può avere una codifica sua, che vince su questa.
        self.apply_ws_encoding();
    }

    fn set_language(&mut self, l: i18n::Lang) {
        i18n::set_lang(l);
        self.config.language = l.id().to_string();
        // Anche la barra del browser e l'overlay seguono la lingua.
        self.apply_window_theme();
    }

    // ---------- anteprima dei temi nel menu ----------

    /// Si è aperto il menu di un campo: per una riga dei temi si ricorda la situazione di prima.
    pub(super) fn general_menu_opened(&mut self, id: Id) {
        if let Some(field) = Setting::of(id).filter(|s| s.is_theme()) {
            self.general_ui.theme_preview = Some(ThemePreview {
                field,
                themes: self.themes(),
            });
        }
    }

    /// Scelta fatta nel menu: si torna ai temi di prima; `general_apply` applica il valore scelto.
    pub(super) fn general_menu_done(&mut self) {
        if let Some(preview) = self.general_ui.theme_preview.take() {
            // Si riparte dalla situazione di prima: `general_apply` del valore scelto vede il cambio.
            self.set_resolved_themes(preview.themes);
        }
    }

    /// Prima di ogni disegno: col menu di una riga dei temi aperto il tema sotto la selezione si
    /// applica subito; chiuso il menu senza scelta (Esc, click fuori) torna quello di prima.
    pub(super) fn general_theme_preview(&mut self) {
        let Some(preview) = self.general_ui.theme_preview else { return };
        let theme_menu = matches!(self.menu, Some((_, MenuCtx::ConnForm)))
            && self.conn_page().is_some_and(|p| self.cui(p).menu_field() == Some(preview.field.id()));
        if !theme_menu {
            self.general_ui.theme_preview = None;
            self.conn_menu_closed();
            self.set_resolved_themes(preview.themes);
            return;
        }
        let Some(n) = self.menu.as_ref().and_then(|(m, _)| m.highlighted()) else { return };
        let choices = self.general_choices(preview.field.id());
        let Some((_, value)) = (n as usize).checked_sub(1).and_then(|i| choices.get(i)) else { return };
        if value == HEADER {
            return;
        }
        if let Some(themes) = preview_themes(&self.config, preview.themes, preview.field, value) {
            self.set_resolved_themes(themes);
        }
    }
}

/// Scelte del menu di una riga dei temi: sezioni «Scuri» e «Chiari» con tutto il catalogo,
/// indipendentemente dal tema dell'app; per terminale ed editor in cima «Segui il tema
/// dell'app» (codice vuoto).
fn theme_menu_choices(follow: bool) -> Vec<(String, String)> {
    let mut v = Vec::new();
    if follow {
        v.push((tr("Segui il tema dell'app").to_string(), String::new()));
    }
    for (title, dark) in [("Scuri", true), ("Chiari", false)] {
        v.push((tr(title).to_string(), HEADER.to_string()));
        v.extend(theme::THEMES.iter().filter(|t| t.is_dark() == dark).map(|t| (t.name.to_string(), t.name.to_string())));
    }
    v
}

/// Scelte del menu di una riga dei temi (solo per le tre righe dei temi).
fn theme_choices_for(field: Setting) -> Option<Vec<(String, String)>> {
    match field {
        S::Theme => Some(theme_menu_choices(false)),
        S::TerminalTheme | S::EditorTheme | S::ChatTheme => Some(theme_menu_choices(true)),
        _ => None,
    }
}

/// Testo mostrato nel campo di una riga dei temi di terminale/editor: il nome scelto, oppure
/// «Segui il tema dell'app» se la chiave è vuota o sconosciuta.
fn theme_display_value(key: &str) -> String {
    match theme::find(key) {
        Some(t) => t.name.to_string(),
        None => tr("Segui il tema dell'app").to_string(),
    }
}

/// Scrive in `config` la chiave della riga scelta: tema esplicito → nome del catalogo;
/// «Segui il tema dell'app» (valore vuoto, solo terminale/editor) → chiave vuota.
/// `false` se il campo non è una riga dei temi o il nome non esiste.
fn write_theme_key(config: &mut Config, field: Setting, value: &str) -> bool {
    if !field.is_theme() {
        return false;
    }
    let value = value.trim();
    let name = if value.is_empty() && field != S::Theme {
        String::new()
    } else {
        match theme::find(value) {
            Some(t) => t.name.to_string(),
            None => return false,
        }
    };
    match field {
        S::Theme => config.theme = name,
        S::TerminalTheme => config.terminal_theme = name,
        S::ChatTheme => config.chat_theme = name,
        _ => config.editor_theme = name,
    }
    true
}

/// Temi risolti per l'anteprima di una scelta, senza toccare `config`: per il tema dell'app
/// cambia l'app e chi la segue; per terminale ed editor cambia solo il loro tema (o torna
/// all'app col valore vuoto). `None` se il valore non è una scelta valida per il campo.
fn preview_themes(config: &Config, before: theme::ResolvedThemes, field: Setting, value: &str) -> Option<theme::ResolvedThemes> {
    let value = value.trim();
    match field {
        S::Theme => {
            let app = theme::find(value)?;
            Some(theme::ResolvedThemes {
                app,
                terminal: theme::resolve_terminal(config, app),
                editor: theme::resolve_editor(config, app),
                chat: theme::resolve_chat(config, app),
            })
        }
        S::TerminalTheme => {
            let terminal = if value.is_empty() { before.app } else { theme::find(value)? };
            Some(theme::ResolvedThemes { terminal, ..before })
        }
        S::EditorTheme => {
            let editor = if value.is_empty() { before.app } else { theme::find(value)? };
            Some(theme::ResolvedThemes { editor, ..before })
        }
        S::ChatTheme => {
            let chat = if value.is_empty() { before.app } else { theme::find(value)? };
            Some(theme::ResolvedThemes { chat, ..before })
        }
        _ => None,
    }
}

/// Voce del menu di un campo: i temi col quadratino dei colori, i titoli dei gruppi.
/// Nella riga terminale/editor «Segui il tema dell'app» mostra il quadratino del tema dell'app.
fn general_menu_item_for(id: Id, n: u32, label: &str, value: &str, app: &Theme) -> MenuItem {
    if value == HEADER {
        return MenuItem::header(label);
    }
    let it = MenuItem::new(n, label);
    let Some(field) = Setting::of(id).filter(|s| s.is_theme()) else { return it };
    if let Some(t) = theme::find(value) {
        return it.swatch(t.bg, t.accent);
    }
    if field != S::Theme && value.is_empty() {
        return it.swatch(app.bg, app.accent);
    }
    it
}

fn is_integrations(c: &Category) -> bool {
    c.name == INTEGRATIONS
}

/// Rifà i controlli delle integrazioni (l'esito arriva con `Wake::Integrations`).
fn recheck(config: &Config) {
    integrations::refresh(config);
}

fn button_of_fix(fix: Fix) -> Option<(Id, &'static str)> {
    match fix {
        Fix::StatusLine => Some((B_FIX_STATUSLINE, "Installa")),
        Fix::Hook => Some((B_FIX_HOOK, "Aggiungi")),
        Fix::Mcp => None,
    }
}

fn fix_of_button(id: Id) -> Option<Fix> {
    [Fix::StatusLine, Fix::Hook].into_iter().find(|f| button_of_fix(*f).is_some_and(|(b, _)| b == id))
}

/// Testo di una riga della checklist (la nota mostra già ✓, ✕ o ⓘ secondo il tono).
fn check_text(c: &Check) -> String {
    let ok = c.state == State::Ok;
    match c.what {
        What::Command if ok && c.detail.is_empty() => tr("Comando trovato").to_string(),
        What::Command if ok => fill("Comando trovato · versione {}", &[&c.detail]),
        What::Command => fill("Non trovato: {}", &[&c.detail]),
        What::SpritzerPath if ok => tr("spritzer.exe è nel PATH").to_string(),
        What::SpritzerPath => tr("spritzer.exe non è nel PATH: gli agenti non possono richiamarlo").to_string(),
        What::StatusLine if ok => tr("statusLine collegata (limiti di consumo)").to_string(),
        What::StatusLine => tr("statusLine non collegata: i limiti di consumo non arrivano").to_string(),
        What::Hooks if ok => tr("Hook collegati (stato e attesa input)").to_string(),
        What::Hooks => tr("Hook non collegati: lo stato dell'agente non arriva").to_string(),
        What::Mcp if ok => tr("Server MCP del browser registrato").to_string(),
        What::Mcp => tr("Server MCP del browser non registrato (facoltativo)").to_string(),
    }
}

/// Righe della checklist: una sezione per agente, per ogni controllo una nota col tono
/// (✓ `Ok`, ✕ `Err`, ⓘ `Muted` per il facoltativo assente) e, solo sulle ✕ riparabili, il
/// pulsante di riparazione. `None`: controlli non ancora finiti.
fn check_items(checks: Option<&[Check]>) -> Vec<Item> {
    let Some(checks) = checks else {
        return vec![Item::Note { text: tr("Controllo in corso…").to_string(), tone: Tone::Busy, copy: None }];
    };
    let mut v = Vec::new();
    for agent in Agent::ALL {
        let rows: Vec<&Check> = checks.iter().filter(|c| c.agent == agent).collect();
        if rows.is_empty() {
            continue;
        }
        v.push(Item::Section(Section::from(agent.label())));
        for c in rows {
            let tone = match c.state {
                State::Ok => Tone::Ok,
                State::Missing => Tone::Err,
                State::Optional => Tone::Muted,
            };
            v.push(Item::Note { text: check_text(c), tone, copy: None });
            if c.state == State::Missing
                && let Some((id, label)) = c.fix.and_then(button_of_fix)
            {
                v.push(Item::Buttons(vec![Button::new(id, tr(label), Style::Primary)]));
            }
        }
    }
    v
}

/// Chiave della sezione «Avanzate» di una categoria (stato aperto/chiuso ricordato per schermata).
fn advanced_key(c: &Category) -> String {
    format!("{}::avanzate", c.name)
}

/// Testi in cui cerca la ricerca per una categoria: nome, descrizione e, per ogni impostazione
/// (anche avanzata), nome e aiuto.
fn category_hay(c: &Category, help: &dyn Fn(Setting) -> String) -> Vec<String> {
    let mut hay: Vec<String> = vec![tr(c.name).to_string(), tr(c.about).to_string()];
    for s in c.settings.iter().chain(c.advanced.iter()) {
        hay.push(tr(s.label()).to_string());
        hay.push(help(*s));
    }
    hay
}

/// Codice di `ShiftEnter` per `config.toml` e le scelte delle impostazioni.
fn shift_enter_code(e: ShiftEnter) -> &'static str {
    match e {
        ShiftEnter::Auto => "auto",
        ShiftEnter::EscCr => "esc-cr",
        ShiftEnter::Lf => "lf",
        ShiftEnter::Cr => "cr",
    }
}

/// Etichetta italiana (tradotta al disegno) di una velocità dell'indicizzazione.
fn index_speed_label(s: IndexSpeed) -> &'static str {
    match s {
        IndexSpeed::Gentle => "Gentile",
        IndexSpeed::Normal => "Normale",
        IndexSpeed::Fast => "Veloce",
    }
}

fn shift_enter_from_code(v: &str) -> ShiftEnter {
    match v {
        "esc-cr" => ShiftEnter::EscCr,
        "lf" => ShiftEnter::Lf,
        "cr" => ShiftEnter::Cr,
        _ => ShiftEnter::Auto,
    }
}

/// Etichetta italiana (tradotta al disegno) di una scelta di `Shift+Invio`.
fn shift_enter_label(e: ShiftEnter) -> &'static str {
    match e {
        ShiftEnter::Auto => "Automatico (ESC+Invio, kitty dove attivo)",
        ShiftEnter::EscCr => "ESC+Invio (a capo negli agenti)",
        ShiftEnter::Lf => "Solo LF",
        ShiftEnter::Cr => "CR (come Invio)",
    }
}

/// Codice dei titoli dei gruppi nelle scelte del menu (non si scelgono).
pub(super) const HEADER: &str = "\u{2}titolo";

/// Nome breve nell'elenco delle categorie.
fn short_label(s: Setting) -> &'static str {
    match s {
        S::SoundDone => "Agente ha finito",
        S::SoundBlocked => "Attesa input",
        S::SoundOnlyUnfocused => "Solo se non guardi",
        S::UsageBar => "Barra consumo",
        S::MaxPanes => "Terminali affiancati",
        S::EditorEncoding => "Codifica",
        S::Scrollback => "Scrollback",
        S::ShiftEnter => "Shift+Invio",
        S::IndexSpeed => "Indicizzazione",
        S::ShellIntegration => "Marcature comandi",
        S::ShellCommand => "Comando shell",
        S::ClaudeCommand => "Comando Claude",
        S::CodexCommand => "Comando Codex",
        S::OpenCodeCommand => "Comando opencode",
        S::CopilotCommand => "Comando Copilot",
        S::AntigravityCommand => "Comando Antigravity",
        _ => s.label(),
    }
}

fn routing_label(v: &str) -> &'static str {
    match v {
        "internal" => "browser interno",
        "external" => "browser di sistema",
        _ => "auto (localhost interno)",
    }
}

fn mount_label(m: MountMode) -> &'static str {
    match m {
        MountMode::Project => "cartella del pane, se è un progetto",
        MountMode::Pane => "cartella del pane, sempre",
        MountMode::Folder => "cartella fissa (manca mount_dir)",
        MountMode::None => "nessuna",
    }
}

/// Traduzione di un testo calcolato (es. le etichette dei suoni).
fn tr_owned(s: &str) -> String {
    i18n::tr_str(s).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_round_trip_and_every_setting_has_a_category() {
        for s in ALL {
            assert_eq!(Setting::of(s.id()), Some(s));
            let n = GENERAL
                .iter()
                .chain(SANDBOX.iter())
                .filter(|c| c.settings.contains(&s) || c.advanced.contains(&s))
                .count();
            assert_eq!(n, 1, "{s:?} deve stare in una sola categoria");
        }
        assert_eq!(Setting::of(0), None);
        // Le impostazioni avanzate stanno tutte nella sezione ripiegabile della loro categoria.
        let all_adv: Vec<Setting> = GENERAL.iter().chain(SANDBOX.iter()).flat_map(|c| c.advanced.iter().copied()).collect();
        assert!(all_adv.contains(&S::Scrollback) && all_adv.contains(&S::ShiftEnter) && all_adv.contains(&S::ShellCommand));
    }

    #[test]
    fn hints_settings_are_in_system_category_and_toggle() {
        let sys = GENERAL.iter().find(|c| c.name == "Sistema").unwrap();
        assert!(sys.settings.contains(&S::Hints) && sys.settings.contains(&S::HintsReset));
        assert!(S::Hints.toggle());
        assert!(!S::HintsReset.toggle());
        assert_eq!(S::Hints.label(), "Suggerimenti");
        assert_eq!(S::HintsReset.label(), "Mostra di nuovo i suggerimenti");
    }

    #[test]
    fn index_speed_setting_is_in_system_category_and_cycles() {
        let sys = GENERAL.iter().find(|c| c.name == "Sistema").unwrap();
        assert!(sys.settings.contains(&S::IndexSpeed));
        assert!(!S::IndexSpeed.toggle());
        assert_eq!(S::IndexSpeed.label(), "Velocità dell'indicizzazione");
        assert_eq!(
            IndexSpeed::ALL.iter().map(|s| index_speed_label(*s)).collect::<Vec<_>>(),
            ["Gentile", "Normale", "Veloce"]
        );
        // I codici del menu sono quelli letti e scritti in config.toml.
        assert_eq!(
            IndexSpeed::ALL.iter().map(|s| s.id()).collect::<Vec<_>>(),
            ["gentle", "normal", "fast"]
        );
        assert_eq!(short_label(S::IndexSpeed), "Indicizzazione");
    }

    #[test]
    fn shell_integration_setting_is_in_terminals_category_and_toggles() {
        let cat = GENERAL.iter().find(|c| c.name == "Terminali e finestre").unwrap();
        assert!(cat.settings.contains(&S::ShellIntegration));
        assert!(S::ShellIntegration.toggle());
        assert_eq!(S::ShellIntegration.label(), "Marcature dei comandi (OSC 133)");
    }

    #[test]
    fn shift_enter_codes_round_trip() {
        for e in SHIFT_ENTERS {
            assert_eq!(shift_enter_from_code(shift_enter_code(e)), e);
        }
        assert_eq!(shift_enter_from_code("sconosciuto"), ShiftEnter::Auto);
    }

    #[test]
    fn percent_steps() {
        assert_eq!(percents(0.8, 1.5, 0.1), vec![80, 90, 100, 110, 120, 130, 140, 150]);
        assert_eq!(percents(0.5, 3.0, 0.1).len(), 26);
    }

    #[test]
    fn search_looks_at_category_description_and_setting_help() {
        let c = Category {
            name: "Terminali e finestre",
            icon: "",
            about: "Quanti terminali stanno affiancati",
            settings: &[S::MaxPanes],
            advanced: &[S::Scrollback],
        };
        let help = |s: Setting| {
            if s == S::Scrollback { "righe di storico (scorrimento)".to_string() } else { String::new() }
        };
        let hay = category_hay(&c, &help);
        let refs: Vec<&str> = hay.iter().map(String::as_str).collect();
        assert!(conn_list::matches("scorrimento", &refs));
        assert!(conn_list::matches("affiancati", &refs));
        assert!(conn_list::matches("scrollback", &refs));
        assert!(!conn_list::matches("inesistente", &refs));
        assert_eq!(advanced_key(&c), "Terminali e finestre::avanzate");
    }

    fn chk(agent: Agent, what: What, state: State, fix: Option<Fix>, detail: &str) -> Check {
        Check { agent, what, state, fix, detail: detail.into() }
    }

    fn buttons(items: &[Item]) -> Vec<Id> {
        items
            .iter()
            .filter_map(|it| if let Item::Buttons(bs) = it { Some(bs.iter().map(|b| b.id).collect::<Vec<_>>()) } else { None })
            .flatten()
            .collect()
    }

    fn tones(items: &[Item]) -> Vec<Tone> {
        items.iter().filter_map(|it| if let Item::Note { tone, .. } = it { Some(*tone) } else { None }).collect()
    }

    #[test]
    fn checklist_rows_follow_state_and_button_only_on_missing() {
        let checks = vec![
            chk(Agent::Claude, What::Command, State::Ok, None, "2.1.341"),
            chk(Agent::Claude, What::SpritzerPath, State::Missing, None, ""),
            chk(Agent::Claude, What::StatusLine, State::Missing, Some(Fix::StatusLine), ""),
            chk(Agent::Claude, What::Hooks, State::Ok, Some(Fix::Hook), ""),
            chk(Agent::Claude, What::Mcp, State::Optional, Some(Fix::Mcp), ""),
        ];
        let items = check_items(Some(&checks));
        assert!(matches!(&items[0], Item::Section(s) if s.title == "Claude Code"));
        assert_eq!(tones(&items), [Tone::Ok, Tone::Err, Tone::Err, Tone::Ok, Tone::Muted]);
        // Pulsante solo sulla statusLine mancante: non su ✓, né su –, né su ✗ senza riparazione.
        assert_eq!(buttons(&items), [B_FIX_STATUSLINE]);
        // Il pulsante segue la nota della riga a cui si riferisce.
        let pos = items.iter().position(|it| matches!(it, Item::Buttons(_))).unwrap();
        assert!(matches!(&items[pos - 1], Item::Note { text, tone: Tone::Err, .. } if text.contains("statusLine")));

        let hooks_missing = vec![chk(Agent::Claude, What::Hooks, State::Missing, Some(Fix::Hook), "")];
        assert_eq!(buttons(&check_items(Some(&hooks_missing))), [B_FIX_HOOK]);
    }

    #[test]
    fn missing_agent_is_a_single_row_with_its_command_and_sections_are_per_agent() {
        let checks = vec![
            chk(Agent::Claude, What::Command, State::Missing, None, "claude --continue"),
            chk(Agent::Codex, What::Command, State::Ok, None, "0.44.0"),
            chk(Agent::Codex, What::SpritzerPath, State::Ok, None, ""),
        ];
        let items = check_items(Some(&checks));
        let sections: Vec<&str> = items.iter().filter_map(|it| if let Item::Section(s) = it { Some(s.title.as_str()) } else { None }).collect();
        assert_eq!(sections, ["Claude Code", "Codex"]);
        assert!(matches!(&items[1], Item::Note { text, tone: Tone::Err, .. } if text == "Non trovato: claude --continue"));
        assert!(matches!(&items[2], Item::Section(_)), "una sola riga per l'agente non installato");
        assert!(buttons(&items).is_empty());
    }

    #[test]
    fn checklist_waits_for_the_first_result() {
        let items = check_items(None);
        assert_eq!(items.len(), 1);
        assert_eq!(tones(&items), [Tone::Busy]);
    }

    #[test]
    fn repair_buttons_map_to_fixes() {
        assert_eq!(fix_of_button(B_FIX_STATUSLINE), Some(Fix::StatusLine));
        assert_eq!(fix_of_button(B_FIX_HOOK), Some(Fix::Hook));
        assert_eq!(fix_of_button(1), None);
        assert_eq!(button_of_fix(Fix::Mcp), None);
        // Gli id dei pulsanti non coincidono con quelli delle impostazioni.
        assert!(ALL.iter().all(|s| s.id() != B_FIX_STATUSLINE && s.id() != B_FIX_HOOK));
    }

    #[test]
    fn smallmonk_category_has_engine_model_and_reasoning() {
        let c = GENERAL.iter().find(|c| c.name == "SmallMonk").unwrap();
        assert_eq!(c.settings, [S::SmallmonkEngine, S::SmallmonkModel, S::SmallmonkEffort]);
        assert!(c.about.contains("fornitore dell'agente scelto"));
        assert_eq!(
            (S::SmallmonkEngine.label(), S::SmallmonkModel.label(), S::SmallmonkEffort.label()),
            ("Motore", "Modello", "Ragionamento")
        );
    }

    #[test]
    fn integrations_category_exists_once_and_has_no_settings() {
        let c: Vec<&Category> = GENERAL.iter().filter(|c| is_integrations(c)).collect();
        assert_eq!(c.len(), 1);
        assert!(c[0].settings.is_empty() && c[0].advanced.is_empty());
    }

    #[test]
    fn repair_requests_a_new_check() {
        // Nei test il thread dei controlli non c'è: la richiesta resta «in corso».
        assert!(!integrations::is_running());
        recheck(&Config::default());
        assert!(integrations::is_running());
    }

    #[test]
    fn appearance_category_has_the_theme_rows() {
        let appearance = GENERAL.iter().find(|c| c.name == "Aspetto").unwrap();
        assert_eq!(
            &appearance.settings[..6],
            &[S::Theme, S::TerminalTheme, S::EditorTheme, S::ChatTheme, S::Font, S::Language]
        );
        assert_eq!(S::Theme.label(), "Tema dell'app");
        assert_eq!(S::TerminalTheme.label(), "Tema del terminale");
        assert_eq!(S::EditorTheme.label(), "Tema dell'editor");
        assert!(S::Theme.is_theme() && S::TerminalTheme.is_theme() && S::EditorTheme.is_theme());
        assert!(!S::Font.is_theme());
    }

    #[test]
    fn theme_choices_have_dark_and_light_sections_with_the_whole_catalog() {
        for (field, follow) in [(S::Theme, false), (S::TerminalTheme, true), (S::EditorTheme, true), (S::ChatTheme, true)] {
            let choices = theme_choices_for(field).unwrap();
            let mut i = 0;
            if follow {
                assert_eq!(choices[0], ("Segui il tema dell'app".to_string(), String::new()));
                i = 1;
            }
            assert_eq!(choices[i], ("Scuri".to_string(), HEADER.to_string()));
            i += 1;
            let dark_start = i;
            while i < choices.len() && choices[i].1 != HEADER {
                let t = theme::find(&choices[i].1).unwrap();
                assert!(t.is_dark(), "{} deve stare tra gli scuri", t.name);
                assert_eq!(choices[i].0, t.name);
                i += 1;
            }
            assert_eq!(i - dark_start, theme::THEMES.iter().filter(|t| t.is_dark()).count());
            assert_eq!(choices[i], ("Chiari".to_string(), HEADER.to_string()));
            i += 1;
            let light_start = i;
            while i < choices.len() {
                let t = theme::find(&choices[i].1).unwrap();
                assert!(!t.is_dark(), "{} deve stare tra i chiari", t.name);
                i += 1;
            }
            assert_eq!(i - light_start, theme::THEMES.iter().filter(|t| !t.is_dark()).count());
            assert_eq!(choices.len(), theme::THEMES.len() + if follow { 3 } else { 2 });
            // Tutto il catalogo, una volta sola, senza filtri legati al tema dell'app.
            for t in theme::THEMES {
                assert_eq!(choices.iter().filter(|(_, v)| v == t.name).count(), 1, "{}", t.name);
            }
        }
        assert!(theme_choices_for(S::Font).is_none());
    }

    #[test]
    fn theme_menu_items_show_swatches_and_follow_on_top() {
        let app = theme::by_name("Dracula");
        let choices = theme_choices_for(S::TerminalTheme).unwrap();
        let items: Vec<MenuItem> = choices
            .iter()
            .enumerate()
            .map(|(i, (label, value))| general_menu_item_for(S::TerminalTheme.id(), i as u32 + 1, label, value, app))
            .collect();
        assert_eq!(items[0].label, "Segui il tema dell'app");
        assert_eq!(items[0].id, 1);
        assert!(!items[0].header);
        assert_eq!(items[0].swatch, Some((app.bg, app.accent)));
        assert!(items[1].header);
        let nord_i = choices.iter().position(|(_, v)| v == "Nord").unwrap();
        let nord = theme::find("Nord").unwrap();
        assert_eq!(items[nord_i].id, nord_i as u32 + 1);
        assert_eq!(items[nord_i].swatch, Some((nord.bg, nord.accent)));
        // Per il tema dell'app la prima voce è direttamente il titolo «Scuri».
        let choices = theme_choices_for(S::Theme).unwrap();
        assert_eq!(choices[0].1, HEADER);
        let first = general_menu_item_for(S::Theme.id(), 1, &choices[0].0, &choices[0].1, app);
        assert!(first.header && first.swatch.is_none());
    }

    #[test]
    fn theme_keys_change_only_the_chosen_row_follow_clears_and_unknown_is_ignored() {
        let mut c = Config::default();
        // Tema dell'app: scrive `theme`; terminale ed editor vuoti restano vuoti e lo seguono.
        assert!(write_theme_key(&mut c, S::Theme, "dracula"));
        assert_eq!((c.theme.as_str(), c.terminal_theme.as_str(), c.editor_theme.as_str()), ("Dracula", "", ""));
        let t = theme::resolve_themes(&c);
        assert_eq!((t.app.name, t.terminal.name, t.editor.name), ("Dracula", "Dracula", "Dracula"));
        // Tema del terminale esplicito: solo `terminal_theme`.
        assert!(write_theme_key(&mut c, S::TerminalTheme, "Nord"));
        assert_eq!((c.theme.as_str(), c.terminal_theme.as_str(), c.editor_theme.as_str()), ("Dracula", "Nord", ""));
        assert!(toml::to_string_pretty(&c).unwrap().contains("terminal_theme = \"Nord\""));
        let t = theme::resolve_themes(&c);
        assert_eq!((t.app.name, t.terminal.name, t.editor.name), ("Dracula", "Nord", "Dracula"));
        // Tema dell'editor esplicito: solo `editor_theme`.
        assert!(write_theme_key(&mut c, S::EditorTheme, "GitHub Light"));
        let t = theme::resolve_themes(&c);
        assert_eq!((t.app.name, t.terminal.name, t.editor.name), ("Dracula", "Nord", "GitHub Light"));
        // «Segui il tema dell'app»: chiave vuota, torna a ereditare dall'app.
        assert!(write_theme_key(&mut c, S::TerminalTheme, ""));
        assert!(write_theme_key(&mut c, S::EditorTheme, "  "));
        assert!(c.terminal_theme.is_empty() && c.editor_theme.is_empty());
        let saved = toml::to_string_pretty(&c).unwrap();
        assert!(saved.contains("terminal_theme = \"\"") && saved.contains("editor_theme = \"\""));
        let t = theme::resolve_themes(&c);
        assert_eq!((t.app.name, t.terminal.name, t.editor.name), ("Dracula", "Dracula", "Dracula"));
        // Cambiare il tema dell'app aggiorna chi lo segue, non chi ha un tema esplicito.
        let mut c = Config { theme: "Dracula".into(), terminal_theme: "Nord".into(), ..Default::default() };
        assert!(write_theme_key(&mut c, S::Theme, "GitHub Light"));
        let t = theme::resolve_themes(&c);
        assert_eq!((t.app.name, t.terminal.name, t.editor.name), ("GitHub Light", "Nord", "GitHub Light"));
        // Nome sconosciuto (o vuoto per il tema dell'app): la chiave resta com'era.
        let before = c.clone();
        assert!(!write_theme_key(&mut c, S::TerminalTheme, "Tema Rimosso"));
        assert!(!write_theme_key(&mut c, S::Theme, ""));
        assert!(!write_theme_key(&mut c, S::Theme, "Sconosciuto"));
        assert!(!write_theme_key(&mut c, S::Font, "Nord"));
        assert_eq!(c, before);
        // Chiave di terminale/editor sconosciuta nel file: mostra «Segui il tema dell'app» e
        // nell'anteprima eredita dall'app.
        assert_eq!(theme_display_value("Nord"), "Nord");
        assert_eq!(theme_display_value("Tema Rimosso"), tr("Segui il tema dell'app"));
        let broken = Config {
            theme: "Dracula".into(),
            terminal_theme: "Tema Rimosso".into(),
            editor_theme: "klingon".into(),
            ..Default::default()
        };
        let t = theme::resolve_themes(&broken);
        assert_eq!((t.app.name, t.terminal.name, t.editor.name), ("Dracula", "Dracula", "Dracula"));
    }

    #[test]
    fn theme_preview_changes_only_its_part_and_restore_returns_before() {
        let c = Config { theme: "Dracula".into(), ..Default::default() };
        let before = theme::resolve_themes(&c);
        // Tema dell'app: cambia l'app e terminale/editor che la seguono.
        let p = preview_themes(&c, before, S::Theme, "Nord").unwrap();
        assert_eq!((p.app.name, p.terminal.name, p.editor.name), ("Nord", "Nord", "Nord"));
        // Con un tema esplicito il terminale resta il suo.
        let c2 = Config { terminal_theme: "Gruvbox Dark".into(), ..c.clone() };
        let b2 = theme::resolve_themes(&c2);
        let p = preview_themes(&c2, b2, S::Theme, "Nord").unwrap();
        assert_eq!((p.app.name, p.terminal.name, p.editor.name), ("Nord", "Gruvbox Dark", "Nord"));
        // Tema del terminale: cambia solo il terminale; «Segui» (vuoto) lo riporta all'app.
        let p = preview_themes(&c, before, S::TerminalTheme, "Nord").unwrap();
        assert_eq!((p.app.name, p.terminal.name, p.editor.name), ("Dracula", "Nord", "Dracula"));
        let p = preview_themes(&c, before, S::TerminalTheme, "").unwrap();
        assert_eq!((p.app.name, p.terminal.name, p.editor.name), ("Dracula", "Dracula", "Dracula"));
        // Tema dell'editor: cambia solo l'editor; «Segui» lo riporta all'app.
        let p = preview_themes(&c, before, S::EditorTheme, "One Dark").unwrap();
        assert_eq!((p.app.name, p.terminal.name, p.editor.name), ("Dracula", "Dracula", "One Dark"));
        let p = preview_themes(&c, before, S::EditorTheme, "").unwrap();
        assert_eq!((p.app.name, p.terminal.name, p.editor.name), ("Dracula", "Dracula", "Dracula"));
        // L'anteprima non tocca `config`; Esc/uscita ripristina la fotografia di prima.
        assert_eq!(c.theme, "Dracula");
        assert!(c.terminal_theme.is_empty() && c.editor_theme.is_empty());
        assert_eq!(before, theme::resolve_themes(&c));
        // Valori sconosciuti, titoli o campi di altro tipo non producono anteprime.
        assert!(preview_themes(&c, before, S::TerminalTheme, "Sconosciuto").is_none());
        // Le conversazioni cambiano da sole.
        let p = preview_themes(&c, before, S::ChatTheme, "Nord").unwrap();
        assert_eq!((p.chat.name, p.app.name, p.terminal.name, p.editor.name), ("Nord", before.app.name, before.terminal.name, before.editor.name));
        assert!(preview_themes(&c, before, S::EditorTheme, "klingon").is_none());
        assert!(preview_themes(&c, before, S::Theme, HEADER).is_none());
        assert!(preview_themes(&c, before, S::Font, "Nord").is_none());
    }
}
