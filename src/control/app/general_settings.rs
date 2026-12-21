//! Schede «Generali» e «Linux sandbox» del pannello impostazioni, con lo stesso impianto delle
//! schede delle connessioni (src/control/app/conn_editor.rs): a sinistra le categorie (la
//! ricerca filtra anche per nome dell'impostazione), a destra le impostazioni della categoria.
//!
//! ```text
//! ┌ Impostazioni  Generali │ Linux sandbox │ SSH │ SQL ────────────────────────────────┐
//! │ [⌕ Cerca impostazioni…] │  Aspetto                                               │
//! │ ▌◐ Aspetto              │  Tema, font e lingua dell'interfaccia                  │
//! │  Tema, Font, Lingua     │  Tema       [■ Catppuccin Mocha                 ]      │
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
use super::{App, EXPLORER_SCALE_MAX, EXPLORER_SCALE_MIN, EXPLORER_SCALE_STEP, ICON_SCALE_MAX, ICON_SCALE_MIN, ICON_SCALE_STEP, MenuCtx, apply_theme_to, host_threads};
use crate::boundary::platform::sound;
use crate::boundary::system::{integrations, usage};
use crate::boundary::ui::conn_list::{self, Row};
use crate::boundary::ui::form::{Button, Field, Id, Item, Kind, Section, Style, Tone};
use crate::boundary::ui::menu::MenuItem;
use crate::entity::config::{Config, ShiftEnter};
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
    SbMemory,
    SbCpu,
    SbNetwork,
    SbMount,
    SbWritable,
    EditorEncoding,
    Scrollback,
    ShiftEnter,
    ShellCommand,
    ClaudeCommand,
    CodexCommand,
    OpenCodeCommand,
    CopilotCommand,
    Hints,
    HintsReset,
}

use Setting as S;

const ALL: [Setting; 31] = [
    S::Theme,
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
    S::SbMemory,
    S::SbCpu,
    S::SbNetwork,
    S::SbMount,
    S::SbWritable,
    S::EditorEncoding,
    S::Scrollback,
    S::ShiftEnter,
    S::ShellCommand,
    S::ClaudeCommand,
    S::CodexCommand,
    S::OpenCodeCommand,
    S::CopilotCommand,
    S::Hints,
    S::HintsReset,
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
            S::Theme => "Tema",
            S::Font => "Font",
            S::TerminalText => "Testo dei terminali",
            S::EditorText => "Testo dell'editor",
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
            S::SbMemory => "Memoria",
            S::SbCpu => "CPU",
            S::SbNetwork => "Rete",
            S::SbMount => "Cartella su /work",
            S::SbWritable => "/work modificabile",
            S::EditorEncoding => "Codifica predefinita dei file",
            S::Scrollback => "Scrollback",
            S::ShiftEnter => "Shift+Invio",
            S::ShellCommand => "Comando della shell",
            S::ClaudeCommand => "Comando di Claude Code",
            S::CodexCommand => "Comando di Codex",
            S::OpenCodeCommand => "Comando di opencode",
            S::CopilotCommand => "Comando di GitHub Copilot",
            S::Hints => "Suggerimenti",
            S::HintsReset => "Mostra di nuovo i suggerimenti",
        }
    }

    /// Interruttore Sì/No (gli altri sono scelte: menu con Invio o click, ←→ per scorrere).
    fn toggle(self) -> bool {
        matches!(self, S::SoundOnlyUnfocused | S::UsageBar | S::UpdateCheck | S::SbNetwork | S::SbWritable | S::Hints)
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

const TERMINAL_ADVANCED: [Setting; 7] = [
    S::Scrollback,
    S::ShiftEnter,
    S::ShellCommand,
    S::ClaudeCommand,
    S::CodexCommand,
    S::OpenCodeCommand,
    S::CopilotCommand,
];

const GENERAL: [Category; 9] = [
    // Icone: glifi di Segoe Fluent Icons (`entity::style::glyph`), disegnati con `widgets::icon`.
    Category { name: "Aspetto", icon: "\u{E790}", about: "Tema, font e lingua dell'interfaccia", settings: &[S::Theme, S::Font, S::Language], advanced: &[] },
    Category {
        name: "Dimensioni del testo",
        icon: "\u{E8D2}",
        about: "Grandezza di testo e icone (Ctrl+= / Ctrl+- cambiano quella dove sei)",
        settings: &[S::TerminalText, S::EditorText, S::IconScale, S::ExplorerText],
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
        settings: &[S::MaxPanes],
        advanced: &TERMINAL_ADVANCED,
    },
    Category { name: "Link e browser", icon: "\u{E774}", about: "Dove si aprono i link cliccati nei terminali", settings: &[S::LinkRouting], advanced: &[] },
    Category { name: "Sistema", icon: "\u{E713}", about: "Aggiornamenti e suggerimenti di Spritzer", settings: &[S::UpdateCheck, S::Hints, S::HintsReset], advanced: &[] },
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

/// Stato delle due schede.
pub(super) struct GeneralUi {
    pub(super) general: ConnUi,
    pub(super) sandbox: ConnUi,
    /// Tema di prima mentre il menu dei temi mostra l'anteprima (Esc lo rimette).
    theme_before: Option<&'static Theme>,
}

impl Default for GeneralUi {
    fn default() -> Self {
        GeneralUi { general: ConnUi::fixed(), sandbox: ConnUi::fixed(), theme_before: None }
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
            S::ShellCommand => tr("riga di comando della shell; vuoto = pwsh.exe se c'è, altrimenti powershell.exe").to_string(),
            S::ClaudeCommand | S::CodexCommand | S::OpenCodeCommand | S::CopilotCommand => tr("riga di comando dell'agente (con cmd /c)").to_string(),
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
                S::SbNetwork => self.config.sandbox.network,
                _ => self.config.sandbox.writable,
            };
            return Field::toggle(s.id(), s.label(), on).help(help);
        }
        let text = matches!(s, S::ShellCommand | S::ClaudeCommand | S::CodexCommand | S::OpenCodeCommand | S::CopilotCommand);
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
            _ => f,
        };
        if s == S::Theme { f.swatch(Some(self.theme.accent)) } else { f }
    }

    /// Codice del valore attuale (confrontato con le scelte del menu).
    fn general_code(&self, s: Setting) -> String {
        let c = &self.config;
        match s {
            S::Theme => self.theme.name.to_string(),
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
            _ => String::new(),
        }
    }

    /// Valore mostrato nel campo.
    fn general_value(&self, s: Setting) -> String {
        let c = &self.config;
        match s {
            S::Theme => self.theme.name.to_string(),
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
            S::Theme => {
                let mut v = Vec::new();
                for (title, dark) in [("Scuri", true), ("Chiari", false)] {
                    v.push((tr(title).to_string(), HEADER.to_string()));
                    v.extend(theme::THEMES.iter().filter(|t| t.is_dark() == dark).map(|t| (t.name.to_string(), t.name.to_string())));
                }
                v
            }
            S::Font => self.fonts.iter().map(|f| (f.clone(), f.clone())).collect(),
            S::TerminalText => (6..=36).map(|p| (format!("{p} pt"), p.to_string())).collect(),
            S::EditorText => pct(0.5, 3.0, 0.1),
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
            S::SbMemory => MEMORY_CHOICES.iter().map(|m| (format!("{m} MB"), m.to_string())).collect(),
            S::SbCpu => (1..=MAX_CPUS.min(host_threads().max(1))).map(|n| (n.to_string(), n.to_string())).collect(),
            S::SbMount => MountMode::ALL.iter().map(|m| (tr(mount_label(*m)).to_string(), format!("{m:?}"))).collect(),
            S::EditorEncoding => Encoding::all().iter().map(|e| (e.label().to_string(), e.name().to_string())).collect(),
            S::Scrollback => SCROLLBACK_CHOICES.iter().map(|n| (fill("{} righe di storico", &[&n.to_string()]), n.to_string())).collect(),
            S::ShiftEnter => SHIFT_ENTERS.iter().map(|e| (tr(shift_enter_label(*e)).to_string(), shift_enter_code(*e).to_string())).collect(),
            _ => Vec::new(),
        }
    }

    /// Voce del menu di un campo: i temi col quadratino dei colori, i titoli dei gruppi.
    pub(super) fn general_menu_item(&self, id: Id, n: u32, label: &str, value: &str) -> MenuItem {
        if value == HEADER {
            return MenuItem::header(label);
        }
        let it = MenuItem::new(n, label);
        match find_theme(value) {
            Some(t) if id == S::Theme.id() => it.swatch(t.bg, t.accent),
            _ => it,
        }
    }

    /// Valore scelto nel menu o con l'interruttore.
    pub(super) fn general_apply(&mut self, id: Id, v: &str) {
        let Some(s) = Setting::of(id) else { return };
        let on = v == "1";
        let num = v.trim().parse::<f32>().ok();
        match s {
            S::Theme => {
                if let Some(t) = find_theme(v) {
                    self.set_theme(t);
                    self.config.theme = t.name.to_string();
                }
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
            // Interruttori: si cambia solo se il valore è davvero diverso.
            S::SoundOnlyUnfocused if on != self.config.sound_only_unfocused => return self.general_cycle(id, 1),
            S::UsageBar if on != self.config.usage_bar => return self.general_cycle(id, 1),
            S::UpdateCheck if on != self.config.update_check => return self.general_cycle(id, 1),
            S::Hints if on != self.config.hints => return self.general_cycle(id, 1),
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
                self.set_theme(t);
                self.config.theme = t.name.to_string();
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
            S::ShellCommand | S::ClaudeCommand | S::CodexCommand | S::OpenCodeCommand | S::CopilotCommand => {}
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

    /// Applica un tema a interfaccia, terminali e barra del titolo (senza salvarlo).
    /// I temi di terminale ed editor restano quelli configurati, o seguono `t` se vuoti.
    fn set_theme(&mut self, t: &'static Theme) {
        let terminal = theme::resolve_terminal(&self.config, t);
        let editor = theme::resolve_editor(&self.config, t);
        if std::ptr::eq(self.theme, t) && std::ptr::eq(self.terminal_theme, terminal) && std::ptr::eq(self.editor_theme, editor) {
            return;
        }
        self.theme = t;
        self.terminal_theme = terminal;
        self.editor_theme = editor;
        for p in self.panes.values_mut() {
            apply_theme_to(&mut p.vt, terminal);
            p.vt.refresh();
        }
        // Le interrogazioni dei colori (OSC 10/11) ora rispondono col nuovo tema.
        self.apply_window_theme();
        self.invalidate();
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

    // ---------- anteprima del tema nel menu ----------

    /// Si è aperto il menu di un campo: per il tema si ricorda quello attuale.
    pub(super) fn general_menu_opened(&mut self, id: Id) {
        if id == S::Theme.id() {
            self.general_ui.theme_before = Some(self.theme);
        }
    }

    /// Scelta fatta nel menu: l'anteprima diventa il valore (lo applica `general_apply`).
    pub(super) fn general_menu_done(&mut self) {
        if let Some(t) = self.general_ui.theme_before.take() {
            // Si riparte dal tema di prima: `set_theme` del valore scelto vede il cambio.
            self.theme = t;
            self.terminal_theme = theme::resolve_terminal(&self.config, t);
            self.editor_theme = theme::resolve_editor(&self.config, t);
        }
    }

    /// Prima di ogni disegno: col menu dei temi aperto il tema sotto la selezione si vede subito;
    /// chiuso il menu senza scelta (Esc, click fuori) torna quello di prima.
    pub(super) fn general_theme_preview(&mut self) {
        let Some(before) = self.general_ui.theme_before else { return };
        let theme_menu = matches!(self.menu, Some((_, MenuCtx::ConnForm)))
            && self.conn_page().is_some_and(|p| self.cui(p).menu_field() == Some(S::Theme.id()));
        if !theme_menu {
            self.general_ui.theme_before = None;
            self.conn_menu_closed();
            self.set_theme(before);
            return;
        }
        let Some(n) = self.menu.as_ref().and_then(|(m, _)| m.highlighted()) else { return };
        let choices = self.general_choices(S::Theme.id());
        if let Some(t) = (n as usize).checked_sub(1).and_then(|i| choices.get(i)).and_then(|(_, v)| find_theme(v)) {
            self.set_theme(t);
        }
    }
}

/// Tema con questo nome (senza ripiego sul predefinito).
fn find_theme(name: &str) -> Option<&'static Theme> {
    theme::THEMES.iter().find(|t| t.name == name)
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
        S::ShellCommand => "Comando shell",
        S::ClaudeCommand => "Comando Claude",
        S::CodexCommand => "Comando Codex",
        S::OpenCodeCommand => "Comando opencode",
        S::CopilotCommand => "Comando Copilot",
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
}
