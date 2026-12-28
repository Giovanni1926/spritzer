//! Pannello «Impostazioni del workspace «nome»», aperto dall'ingranaggio sulla riga del
//! workspace (selettore della colonna WORKSPACE e righe della scelta dei workspace). Stesso
//! impianto delle schede «Generali» (src/control/app/general_settings.rs) dentro il pannello
//! impostazioni (src/control/app/conn_editor.rs): a sinistra le tab, a destra il modulo.
//!
//! ```text
//! ┌ Impostazioni del workspace «spritzer» ───────────────────────────────────────────┐
//! │ [⌕ Cerca impostazioni…] │  Editor                                                │
//! │ ▌✎ Editor               │  Impostazioni dell'editor in questo workspace          │
//! │  Codifica predefinita   │  Codifica predefinita dei file [ Come le impostaz… ▾ ] │
//! ├─────────────────────────┴────────────────────────────────────────────────────────┤
//! │ suggerimenti dei tasti · nota                                                     │
//! └───────────────────────────────────────────────────────────────────────────────────┘
//! ```
//!
//! Le impostazioni stanno in `Tab::settings` (src/entity/workspace_settings.rs) e si salvano nel
//! `layout.json` di Spritzer a ogni cambio.

use super::conn_editor::ConnUi;
use super::{App, SETTINGS_PAGE_WORKSPACE};
use crate::boundary::ui::conn_list::{self, Row};
use crate::boundary::ui::form::{Field, Id, Item, Kind};
use crate::entity::i18n::{fill, lang, tr};
use crate::entity::prompt::lint::RuleId;
use crate::entity::text::encoding::Encoding;

/// Un'impostazione del workspace (il valore è l'id del campo, diverso da quelli delle schede
/// generali per non confondersi nei menu).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum WsSetting {
    Encoding,
    /// Regola del lint del prompt, accesa o spenta.
    Rule(RuleId),
    /// `budget.max_prompt` in `layout.json` (#278).
    MaxCostPrompt,
    /// `budget.max_session` in `layout.json` (#278).
    MaxCostSession,
}

const ENCODING_ID: Id = 101;
const COST_PROMPT_ID: Id = 102;
const COST_SESSION_ID: Id = 103;
/// Id del primo interruttore delle regole; gli altri seguono l'ordine di [`RuleId::ALL`].
const RULE_ID: Id = 110;

const RULES: [WsSetting; 16] = [
    WsSetting::Rule(RuleId::VerificaAssente),
    WsSetting::Rule(RuleId::FormaRispostaAssente),
    WsSetting::Rule(RuleId::OperazioneRischiosa),
    WsSetting::Rule(RuleId::VerbiVaghi),
    WsSetting::Rule(RuleId::RiferimentiNonRisolti),
    WsSetting::Rule(RuleId::Enfasi),
    WsSetting::Rule(RuleId::RequisitiAttenuati),
    WsSetting::Rule(RuleId::Negazioni),
    WsSetting::Rule(RuleId::RichiesteSparse),
    WsSetting::Rule(RuleId::MaterialeNonDelimitato),
    WsSetting::Rule(RuleId::ContraddizioniRipetizioni),
    WsSetting::Rule(RuleId::FormuleAVuoto),
    WsSetting::Rule(RuleId::ContrastoRichieste),
    WsSetting::Rule(RuleId::RiferimentoOrfano),
    WsSetting::Rule(RuleId::RipetizioneRichieste),
    WsSetting::Rule(RuleId::FraseEstranea),
];

impl WsSetting {
    fn id(self) -> Id {
        match self {
            WsSetting::Encoding => ENCODING_ID,
            WsSetting::MaxCostPrompt => COST_PROMPT_ID,
            WsSetting::MaxCostSession => COST_SESSION_ID,
            WsSetting::Rule(r) => RULE_ID + RuleId::ALL.iter().position(|&x| x == r).unwrap_or(0) as Id,
        }
    }

    fn of(id: Id) -> Option<WsSetting> {
        TABS.iter().flat_map(|t| t.settings).copied().find(|s| s.id() == id)
    }

    fn label(self) -> &'static str {
        match self {
            WsSetting::Encoding => "Codifica predefinita dei file",
            WsSetting::MaxCostPrompt => "Costo massimo per prompt",
            WsSetting::MaxCostSession => "Costo massimo per sessione",
            // Già nella lingua dell'interfaccia: `tr` lo lascia invariato.
            WsSetting::Rule(r) => r.title(lang()),
        }
    }

    fn short(self) -> &'static str {
        match self {
            WsSetting::Encoding => "Codifica predefinita",
            WsSetting::MaxCostPrompt | WsSetting::MaxCostSession => self.label(),
            WsSetting::Rule(r) => r.title(lang()),
        }
    }
}

/// Tab dell'elenco a sinistra: nome, icona, descrizione, impostazioni.
struct WsTab {
    name: &'static str,
    icon: &'static str,
    about: &'static str,
    settings: &'static [WsSetting],
}

const TABS: [WsTab; 3] = [
    WsTab {
        name: "Editor",
        icon: "✎",
        about: "Impostazioni dell'editor in questo workspace",
        settings: &[WsSetting::Encoding],
    },
    WsTab {
        name: "Note del prompt",
        icon: "✔",
        about: "Regole del lint di Prompt Cleaner in questo workspace",
        settings: &RULES,
    },
    WsTab {
        name: "Limiti di costo",
        icon: "$",
        about: "Limiti di costo dei messaggi dalla chat in questo workspace",
        settings: &[WsSetting::MaxCostPrompt, WsSetting::MaxCostSession],
    },
];

/// Valore della scelta «Come le impostazioni generali» (nessuna codifica propria).
const GLOBAL: &str = "";

/// Stato del pannello: elenco e modulo, e il workspace (indice in `App::tabs`) che si modifica.
pub(super) struct WsUi {
    pub(super) ui: ConnUi,
    tab: usize,
}

impl Default for WsUi {
    fn default() -> Self {
        WsUi { ui: ConnUi::fixed(), tab: 0 }
    }
}

impl App {
    /// Ingranaggio: apre le impostazioni del workspace `tab`.
    pub(super) fn open_ws_settings(&mut self, tab: usize) {
        if tab >= self.tabs.len() {
            return;
        }
        self.conn_leave();
        self.ws_ui.tab = tab;
        self.ws_ui.ui.list.sel = 0;
        self.ws_ui.ui.in_form = false;
        self.ws_ui.ui.form.reset();
        self.settings = Some(0);
        self.settings_page = SETTINGS_PAGE_WORKSPACE;
        self.invalidate();
    }

    /// Titolo del pannello: «Impostazioni del workspace «nome»».
    pub(super) fn ws_settings_title(&self) -> String {
        let name = self.tabs.get(self.ws_ui.tab).map(|t| t.name.as_str()).unwrap_or_default();
        fill("Impostazioni del workspace «{}»", &[name])
    }

    pub(super) fn ws_settings_rows(&self) -> Vec<Row> {
        let q = self.ws_ui.ui.list.search.text.clone();
        TABS.iter()
            .enumerate()
            .filter(|(_, c)| {
                let mut hay: Vec<&str> = vec![tr(c.name)];
                hay.extend(c.settings.iter().map(|s| tr(s.label())));
                conn_list::matches(&q, &hay)
            })
            .map(|(i, c)| Row::Item {
                key: i,
                label: tr(c.name).to_string(),
                sub: c.settings.iter().map(|s| tr(s.short())).collect::<Vec<_>>().join(", "),
                swatch: None,
                icon: c.icon,
                badge: None,
            })
            .collect()
    }

    pub(super) fn ws_settings_items(&self) -> Vec<Item> {
        let Some(c) = TABS.get(self.ws_ui.ui.list.sel).or(TABS.first()) else { return Vec::new() };
        let mut v = vec![Item::Title { text: tr(c.name).to_string(), sub: tr(c.about).to_string(), swatch: None }];
        v.extend(c.settings.iter().map(|&s| Item::Field(self.ws_settings_field(s))));
        v
    }

    fn ws_settings_field(&self, s: WsSetting) -> Field {
        match s {
            WsSetting::Rule(r) => {
                let on = self.tabs.get(self.ws_ui.tab).is_none_or(|t| !t.settings.prompt_lint_rule_disabled(r.id()));
                Field::toggle(s.id(), s.label(), on)
            }
            WsSetting::Encoding => {
                let own = self.tabs.get(self.ws_ui.tab).and_then(|t| t.settings.default_encoding());
                let code = own.map(|e| e.name().to_string()).unwrap_or_default();
                let shown = match own {
                    Some(e) => e.label().to_string(),
                    None => self.ws_global_label(),
                };
                Field::new(s.id(), s.label(), Kind::Choice, &code)
                    .display(shown)
                    .help(tr("per i file senza BOM che non sono UTF-8 valido; «Riapri con codifica» corregge un file"))
            }
            WsSetting::MaxCostPrompt | WsSetting::MaxCostSession => {
                let limit = self.tabs.get(self.ws_ui.tab).and_then(|t| match s {
                    WsSetting::MaxCostPrompt => t.settings.prompt_max_cost_prompt(),
                    WsSetting::MaxCostSession => t.settings.prompt_max_cost_session(),
                    _ => None,
                });
                let value = limit.map(|v| format_cost(v, lang())).unwrap_or_default();
                Field::text(s.id(), s.label(), &value)
                    .placeholder(tr("nessun limite"))
                    .help(tr("Nella moneta dell'agente; vuoto = nessun limite"))
                    .check(check_cost)
            }
        }
    }

    /// «Come le impostazioni generali (Windows-1252)».
    fn ws_global_label(&self) -> String {
        fill("Come le impostazioni generali ({})", &[self.global_encoding().label()])
    }

    pub(super) fn ws_settings_choices(&self, id: Id) -> Vec<(String, String)> {
        match WsSetting::of(id) {
            Some(WsSetting::Encoding) => {
                let mut v = vec![(self.ws_global_label(), GLOBAL.to_string())];
                v.extend(Encoding::all().iter().map(|e| (e.label().to_string(), e.name().to_string())));
                v
            }
            Some(WsSetting::Rule(_) | WsSetting::MaxCostPrompt | WsSetting::MaxCostSession) | None => Vec::new(),
        }
    }

    /// Valore scelto nel menu o con ←→: si salva subito nel layout.
    pub(super) fn ws_settings_apply(&mut self, id: Id, v: &str) {
        match WsSetting::of(id) {
            Some(WsSetting::Encoding) => {}
            Some(WsSetting::Rule(r)) => {
                let tab = self.ws_ui.tab;
                let Some(t) = self.tabs.get_mut(tab) else { return };
                if t.settings.set_prompt_lint_rule_disabled(r.id(), v == "0") {
                    self.save();
                    self.prompt_analyze_now();
                    self.invalidate();
                }
                return;
            }
            Some(setting @ (WsSetting::MaxCostPrompt | WsSetting::MaxCostSession)) => {
                let Some(limit) = parse_cost(v) else { return };
                let tab = self.ws_ui.tab;
                let Some(t) = self.tabs.get_mut(tab) else { return };
                let changed = match setting {
                    WsSetting::MaxCostPrompt => t.settings.set_prompt_max_cost_prompt(limit),
                    WsSetting::MaxCostSession => t.settings.set_prompt_max_cost_session(limit),
                    _ => false,
                };
                if changed {
                    self.save();
                    self.prompt_analyze_now();
                    self.chat_monk_cost_refresh_all();
                    self.invalidate();
                }
                return;
            }
            None => return,
        }
        let enc = Encoding::from_name(v).map(|e| e.name().to_string());
        let tab = self.ws_ui.tab;
        let Some(t) = self.tabs.get_mut(tab) else { return };
        if t.settings.encoding == enc {
            return;
        }
        t.settings.encoding = enc;
        if tab == self.active {
            self.apply_ws_encoding();
        }
        self.save();
        self.invalidate();
    }

    /// Codifica predefinita globale (impostazioni generali).
    fn global_encoding(&self) -> Encoding {
        self.config.editor_encoding()
    }

    /// Passa all'explorer la codifica predefinita effettiva: quella del workspace attivo se
    /// impostata, altrimenti quella globale. All'avvio, al cambio di workspace e quando cambia.
    /// Con la predefinita passano anche le codifiche ricordate per i singoli file.
    pub(super) fn apply_ws_encoding(&mut self) {
        let global = self.global_encoding();
        let enc = self.tabs.get(self.active).map_or(global, |t| t.settings.effective_encoding(global));
        self.explorer.set_default_encoding(enc);
        let files = self.tabs.get(self.active).map(|t| t.settings.file_encodings_abs(&t.cwd)).unwrap_or_default();
        self.explorer.set_file_encodings(files);
    }

    /// Dopo una voce del menu della codifica: la scelta per il file (o il ritorno a quella
    /// rilevata) si scrive nelle impostazioni del workspace attivo e si salva il layout.
    pub(super) fn record_encoding_choice(&mut self) {
        let Some((path, enc)) = self.explorer.take_encoding_choice() else { return };
        let Some(t) = self.tabs.get_mut(self.active) else { return };
        if t.settings.set_file_encoding(&t.cwd, &path.to_string_lossy(), enc) {
            self.save();
        }
    }
}

/// Numero con al massimo tre cifre decimali, senza zeri in coda.
fn format_cost(v: f64, l: crate::entity::i18n::Lang) -> String {
    let mut s = format!("{v:.3}");
    s.truncate(s.trim_end_matches('0').trim_end_matches('.').len());
    if l == crate::entity::i18n::Lang::En { s } else { s.replace('.', ",") }
}

/// Valore di un limite di costo: vuoto = nessun limite, altrimenti un numero finito non
/// negativo (virgola o punto come separatore decimale).
fn parse_cost(raw: &str) -> Option<Option<f64>> {
    let t = raw.trim();
    if t.is_empty() {
        return Some(None);
    }
    let v = t.replace(',', ".").parse::<f64>().ok()?;
    (v.is_finite() && v >= 0.0).then_some(Some(v))
}

fn check_cost(v: &str) -> Option<&'static str> {
    if parse_cost(v).is_some() { None } else { Some(tr("serve un numero non negativo o vuoto")) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_round_trip_and_every_setting_has_a_tab() {
        for s in TABS.iter().flat_map(|t| t.settings).copied() {
            assert_eq!(WsSetting::of(s.id()), Some(s));
            assert_eq!(TABS.iter().filter(|t| t.settings.contains(&s)).count(), 1);
        }
        assert_eq!(WsSetting::of(0), None);
    }

    #[test]
    fn every_lint_rule_has_its_switch() {
        assert_eq!(RULES.map(|s| s.id()).to_vec(), (RULE_ID..).take(RuleId::ALL.len()).collect::<Vec<_>>());
        assert_eq!(RULES.to_vec(), RuleId::ALL.map(WsSetting::Rule).to_vec());
    }

    #[test]
    fn cost_limits_are_parsed_formatted_and_checked() {
        assert_eq!(parse_cost(""), Some(None));
        assert_eq!(parse_cost("  "), Some(None));
        assert_eq!(parse_cost("0,75"), Some(Some(0.75)));
        assert_eq!(parse_cost("5"), Some(Some(5.0)));
        assert_eq!(parse_cost("0"), Some(Some(0.0)));
        assert_eq!(parse_cost("-1"), None);
        assert_eq!(parse_cost("x"), None);
        assert_eq!(check_cost("1,5"), None);
        assert!(check_cost("-1").is_some());
        assert_eq!(format_cost(0.75, crate::entity::i18n::Lang::It), "0,75");
        assert_eq!(format_cost(5.0, crate::entity::i18n::Lang::En), "5");
        assert_eq!(WsSetting::of(COST_PROMPT_ID), Some(WsSetting::MaxCostPrompt));
        assert_eq!(WsSetting::of(COST_SESSION_ID), Some(WsSetting::MaxCostSession));
    }
}
