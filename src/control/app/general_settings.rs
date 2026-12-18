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
use crate::boundary::system::usage;
use crate::boundary::ui::conn_list::{self, Row};
use crate::boundary::ui::form::{Field, Id, Item, Kind};
use crate::boundary::ui::menu::MenuItem;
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
    LinkStatusLine,
    LinkHook,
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
}

use Setting as S;

const ALL: [Setting; 24] = [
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
    S::LinkStatusLine,
    S::LinkHook,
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
];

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
            S::LinkStatusLine => "Collega Claude Code (statusLine)",
            S::LinkHook => "Collega Claude Code (hook attesa input)",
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
        }
    }

    /// Interruttore Sì/No (gli altri sono scelte: menu con Invio o click, ←→ per scorrere).
    fn toggle(self) -> bool {
        matches!(self, S::SoundOnlyUnfocused | S::UsageBar | S::UpdateCheck | S::SbNetwork | S::SbWritable)
    }
}

/// Categoria dell'elenco a sinistra: nome, icona, descrizione, impostazioni.
struct Category {
    name: &'static str,
    icon: &'static str,
    about: &'static str,
    settings: &'static [Setting],
}

const GENERAL: [Category; 8] = [
    Category { name: "Aspetto", icon: "◐", about: "Tema, font e lingua dell'interfaccia", settings: &[S::Theme, S::Font, S::Language] },
    Category {
        name: "Dimensioni del testo",
        icon: "A",
        about: "Grandezza di testo e icone (Ctrl+= / Ctrl+- cambiano quella dove sei)",
        settings: &[S::TerminalText, S::EditorText, S::IconScale, S::ExplorerText],
    },
    Category { name: "Editor", icon: "✎", about: "Apertura dei file nell'editor", settings: &[S::EditorEncoding] },
    Category { name: "Suoni", icon: "♪", about: "Avvisi sonori degli agenti (si sentono mentre scegli)", settings: &[S::SoundDone, S::SoundBlocked, S::SoundOnlyUnfocused] },
    Category {
        name: "Agenti e consumo",
        icon: "◔",
        about: "Barra del consumo, piani e collegamento con Claude Code",
        settings: &[S::UsageBar, S::ClaudePlan, S::CodexPlan, S::LinkStatusLine, S::LinkHook],
    },
    Category { name: "Terminali e finestre", icon: "▤", about: "Quanti terminali stanno affiancati nella pagina", settings: &[S::MaxPanes] },
    Category { name: "Link e browser", icon: "↗", about: "Dove si aprono i link cliccati nei terminali", settings: &[S::LinkRouting] },
    Category { name: "Sistema", icon: "⚙", about: "Aggiornamenti di Spritzer", settings: &[S::UpdateCheck] },
];

const SANDBOX: [Category; 1] = [Category {
    name: "Sandbox",
    icon: "▣",
    about: "Macchina Linux isolata: valgono per le nuove sandbox",
    settings: &[S::SbMemory, S::SbCpu, S::SbNetwork, S::SbMount, S::SbWritable],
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
                sub: c.settings.iter().map(|s| tr(short_label(*s))).collect::<Vec<_>>().join(", "),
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

    /// Aiuto dell'impostazione (mostrato sotto il campo e cercato dalla ricerca).
    fn general_help(&self, s: Setting) -> String {
        match s {
            S::Theme => tr(if self.theme.is_dark() { "tema scuro · l'elenco mostra l'anteprima mentre ti sposti" } else { "tema chiaro · l'elenco mostra l'anteprima mentre ti sposti" }).to_string(),
            S::LinkStatusLine | S::LinkHook => tr("Invio o click due volte: modifica ~/.claude/settings.json").to_string(),
            S::Font => tr("font monospazio dei terminali e dell'editor").to_string(),
            S::EditorEncoding => tr("Per i file senza BOM che non sono UTF-8 valido").to_string(),
            S::SoundOnlyUnfocused => tr("No = suona sempre, anche se stai guardando l'agente").to_string(),
            S::SbNetwork => tr(if self.config.sandbox.network { "internet tramite spritzer" } else { "sandbox isolata" }).to_string(),
            S::SbWritable => tr(if self.config.sandbox.writable { "la sandbox può scrivere nella cartella" } else { "sola lettura" }).to_string(),
            S::SbMount if self.config.sandbox.mount == MountMode::Folder => tr("la cartella fissa è mount_dir in [sandbox] di config.toml").to_string(),
            _ => String::new(),
        }
    }

    /// Impostazioni della categoria scelta.
    pub(super) fn general_items(&self, p: Page) -> Vec<Item> {
        let cats = categories(p);
        let Some(c) = cats.get(self.cui(p).list.sel).or(cats.first()) else { return Vec::new() };
        let mut v = vec![Item::Title { text: tr(c.name).to_string(), sub: tr(c.about).to_string(), swatch: None }];
        v.extend(c.settings.iter().map(|&s| Item::Field(self.general_field(s))));
        v
    }

    fn general_field(&self, s: Setting) -> Field {
        let help = self.general_help(s);
        if s.toggle() {
            let on = match s {
                S::SoundOnlyUnfocused => self.config.sound_only_unfocused,
                S::UsageBar => self.config.usage_bar,
                S::UpdateCheck => self.config.update_check,
                S::SbNetwork => self.config.sandbox.network,
                _ => self.config.sandbox.writable,
            };
            return Field::toggle(s.id(), s.label(), on).help(help);
        }
        let f = Field::new(s.id(), s.label(), Kind::Choice, &self.general_code(s)).display(self.general_value(s)).help(help);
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
            S::LinkStatusLine => tr_owned(&crate::boundary::cli::statusline::row_value(self.usage.link_pending)),
            S::LinkHook => tr_owned(&crate::boundary::cli::hook::row_value(self.hook_link_pending)),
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
            // Interruttori: si cambia solo se il valore è davvero diverso.
            S::SoundOnlyUnfocused if on != self.config.sound_only_unfocused => return self.general_cycle(id, 1),
            S::UsageBar if on != self.config.usage_bar => return self.general_cycle(id, 1),
            S::UpdateCheck if on != self.config.update_check => return self.general_cycle(id, 1),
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
            S::LinkStatusLine => self.status_msg = crate::boundary::cli::statusline::toggle(&mut self.config, &mut self.usage.link_pending),
            S::LinkHook => self.status_msg = crate::boundary::cli::hook::toggle(&mut self.hook_link_pending),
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
    fn set_theme(&mut self, t: &'static Theme) {
        if std::ptr::eq(self.theme, t) {
            return;
        }
        self.theme = t;
        for p in self.panes.values_mut() {
            apply_theme_to(&mut p.vt, t);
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

/// Testi in cui cerca la ricerca per una categoria: nome, descrizione e, per ogni impostazione,
/// nome e aiuto.
fn category_hay(c: &Category, help: &dyn Fn(Setting) -> String) -> Vec<String> {
    let mut hay: Vec<String> = vec![tr(c.name).to_string(), tr(c.about).to_string()];
    for s in c.settings {
        hay.push(tr(s.label()).to_string());
        hay.push(help(*s));
    }
    hay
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
        S::LinkStatusLine => "statusLine",
        S::LinkHook => "Hook",
        S::MaxPanes => "Terminali affiancati",
        S::EditorEncoding => "Codifica",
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
            let n = GENERAL.iter().chain(SANDBOX.iter()).filter(|c| c.settings.contains(&s)).count();
            assert_eq!(n, 1, "{s:?} deve stare in una sola categoria");
        }
        assert_eq!(Setting::of(0), None);
    }

    #[test]
    fn percent_steps() {
        assert_eq!(percents(0.8, 1.5, 0.1), vec![80, 90, 100, 110, 120, 130, 140, 150]);
        assert_eq!(percents(0.5, 3.0, 0.1).len(), 26);
    }

    #[test]
    fn search_looks_at_category_description_and_setting_help() {
        let c = Category { name: "Terminali e finestre", icon: "", about: "Quanti terminali stanno affiancati", settings: &[S::MaxPanes] };
        let help = |s: Setting| if s == S::MaxPanes { "righe di storico (scorrimento)".to_string() } else { String::new() };
        let hay = category_hay(&c, &help);
        let refs: Vec<&str> = hay.iter().map(String::as_str).collect();
        assert!(conn_list::matches("scorrimento", &refs));
        assert!(conn_list::matches("affiancati", &refs));
        assert!(!conn_list::matches("inesistente", &refs));
    }
}
