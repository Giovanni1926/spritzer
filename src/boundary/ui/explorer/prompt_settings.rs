//! Pannello impostazioni della finestra del prompt (#191): ingranaggio nell'intestazione del
//! «Prima», pannello modale dentro il corpo della finestra con le soglie e gli interruttori
//! raccolti in `PromptWindowSettings` (entity `workspace_settings.rs` e `config.rs`).
//!
//! Qui si disegna, si tiene il fuoco e si raccolgono click, rotella e tasti; le modifiche vanno al
//! control con [`SettingsOp`] (che scrive `config.toml` o il `layout.json` del workspace e fa
//! ricalcolare l'anteprima). I valori mostrati arrivano dal control con
//! [`super::Explorer::set_prompt_settings`].

use super::editor::{Editor, KeyOut};
use super::prompt_view::{PromptOut, PromptView};
use super::Explorer;
use crate::boundary::platform::gfx::{Draw, hex};
use crate::boundary::system::prose::models::{FILES, megabytes, total};
use crate::boundary::ui::form::{EditKey, LineEdit, wrap};
use crate::boundary::ui::widgets::{self, FieldLook, Style};
use crate::entity::chrome;
use crate::entity::config::{Config, PROMPT_MAX_ATTACHMENTS_LIMIT};
use crate::entity::i18n::{fill, lang, tr, tr_str};
use crate::entity::layout::Rect;
use crate::entity::nli::ModelState;
use crate::entity::prompt::lint::RuleId;
use crate::entity::style::{self, tones};
use crate::entity::theme::Theme;
use crate::entity::workspace_settings::{PromptWindowSettings, WorkspaceSettings};

const PAD: f32 = 12.0;
const TITLE_H: f32 = style::PANEL_TITLE_H;
const FOOTER_H: f32 = style::PANEL_FOOTER_H;
const SEC_H: f32 = 28.0;
const TOGGLE_H: f32 = 32.0;
const TEXT_H: f32 = 52.0;
const NOTE_H: f32 = 24.0;
const HELP_H: f32 = 40.0;
const STATUS_H: f32 = 44.0;
const STATUS_BTN_W: f32 = 150.0;
const LINE_H: f32 = 18.0;
const INPUT_H: f32 = 28.0;
const RESET_W: f32 = 180.0;
const BTN_H: f32 = 28.0;
const MAX_PANEL_W: f32 = 620.0;
const MAX_PANEL_H: f32 = 680.0;

/// Una voce del pannello impostazioni della finestra del prompt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PromptSetting {
    /// `prompt_new_session_tokens` in `config.toml`.
    NewSessionTokens,
    /// `prompt_reduce_min_tokens` in `config.toml`.
    ReduceMinTokens,
    /// `prompt_cache_timer` in `config.toml`.
    CacheTimer,
    /// `paste_proposal` in `config.toml`.
    PasteProposal,
    /// `paste_proposal_lines` in `config.toml`.
    PasteProposalLines,
    /// Regola del lint del workspace (`prompt_lint_disabled` in `layout.json`), acceso = attiva.
    LintRule(RuleId),
    /// `budget.max_prompt` in `layout.json`.
    MaxCostPrompt,
    /// `budget.max_session` in `layout.json`.
    MaxCostSession,
    /// `prompt_max_attachments` in `config.toml`.
    MaxAttachments,
    /// `max_parallel_agents` in `config.toml` (divisione del lavoro, #168).
    MaxParallelAgents,
    /// `prompt_spell_check` (e `spell_check`) in `config.toml`.
    SpellCheck,
    /// `prompt_templates` in `config.toml` (#225).
    Templates,
    /// `prompt_prose` in `config.toml`.
    Prose,
    /// Il pulsante nella riga di stato del modello dell'analisi della prosa (solo fuoco e click).
    ProseModel,
    /// Parola ignorata dal controllo ortografico in questo workspace (`spell_ignored`).
    SpellIgnored(String),
}

/// Cosa chiede il pulsante nella riga del modello.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProseAction {
    /// «Scarica» o «Riprova».
    Download,
    /// «Annulla» il download in corso.
    Cancel,
    /// «Elimina modello».
    Delete,
}

/// Operazione chiesta dal pannello al control.
#[derive(Clone, Debug, PartialEq)]
pub enum SettingsOp {
    /// Il pannello si è aperto.
    Open,
    /// Il pannello si è chiuso.
    Close,
    /// Impostare `key` al valore grezzo `value` (numero, `"1"`/`"0"`, costo, parola).
    Set(PromptSetting, String),
    /// «Ripristina predefiniti»: `config.toml` e `layout.json` del workspace.
    Reset,
    /// Pulsante della riga del modello.
    Prose(ProseAction),
}

#[derive(Clone, Debug)]
enum RowKind {
    Section(&'static str),
    Toggle { label: String, key: PromptSetting },
    Text { label: &'static str, key: PromptSetting, placeholder: &'static str, help: &'static str },
    Note(&'static str),
    /// Descrizione su due righe.
    Help(&'static str),
    /// Stato del modello, con l'eventuale pulsante a destra (testo già tradotto).
    Status { text: String, button: Option<(String, ProseAction)> },
}

#[derive(Clone, Debug)]
struct Row {
    kind: RowKind,
}

#[derive(Clone, Debug, PartialEq)]
enum SHit {
    Close,
    Reset,
    Toggle(PromptSetting),
    Field(PromptSetting),
    Action(ProseAction),
}

struct Edit {
    key: PromptSetting,
    line: LineEdit,
    error: Option<String>,
}

/// Stato del pannello nella vista della finestra del prompt.
pub(super) struct PromptSettingsView {
    open: bool,
    snapshot: PromptWindowSettings,
    rows: Vec<Row>,
    field_keys: Vec<PromptSetting>,
    focus: Option<PromptSetting>,
    edit: Option<Edit>,
    high: Option<u16>,
    body: Rect,
    panel: Rect,
    inner: Rect,
    row_rects: Vec<Rect>,
    input_rects: Vec<Option<Rect>>,
    hits: Vec<(SHit, Rect)>,
    scroll: f32,
    max_scroll: f32,
}

impl Default for PromptSettingsView {
    fn default() -> Self {
        let snapshot = PromptWindowSettings::from_parts(&Config::default(), &WorkspaceSettings::default());
        let rows = build_rows(&snapshot);
        let field_keys = field_keys_of(&rows);
        Self {
            open: false,
            snapshot,
            rows,
            field_keys,
            focus: None,
            edit: None,
            high: None,
            body: Rect::default(),
            panel: Rect::default(),
            inner: Rect::default(),
            row_rects: Vec::new(),
            input_rects: Vec::new(),
            hits: Vec::new(),
            scroll: 0.0,
            max_scroll: 0.0,
        }
    }
}

fn field_keys_of(rows: &[Row]) -> Vec<PromptSetting> {
    rows.iter()
        .filter_map(|r| match &r.kind {
            RowKind::Toggle { key, .. } | RowKind::Text { key, .. } => Some(key.clone()),
            RowKind::Status { button: Some(_), .. } => Some(PromptSetting::ProseModel),
            _ => None,
        })
        .collect()
}

fn row_height(row: &Row) -> f32 {
    match row.kind {
        RowKind::Section(_) => SEC_H,
        RowKind::Toggle { .. } => TOGGLE_H,
        RowKind::Text { .. } => TEXT_H,
        RowKind::Note(_) => NOTE_H,
        RowKind::Help(_) => HELP_H,
        RowKind::Status { .. } => STATUS_H,
    }
}

/// Testo e pulsante della riga del modello secondo il suo stato.
fn prose_status(state: &ModelState) -> RowKind {
    let button = |label: &'static str, action| Some((tr(label).to_string(), action));
    let (text, button) = match state {
        ModelState::Absent => (
            tr("Modello non scaricato: funzionano le sole regole").to_string(),
            Some((fill("Scarica ({} MB)", &[&megabytes(total(FILES)).to_string()]), ProseAction::Download)),
        ),
        ModelState::Downloading { done, total } => (
            fill("Scaricamento: {} di {} MB", &[&megabytes(*done).to_string(), &megabytes(*total).to_string()]),
            button("Annulla", ProseAction::Cancel),
        ),
        ModelState::Ready { bytes } => (
            fill("Modello pronto · {} MB", &[&megabytes(*bytes).to_string()]),
            button("Elimina modello", ProseAction::Delete),
        ),
        ModelState::Outdated => (
            tr("Modello pronto, ma ce n'è uno più recente").to_string(),
            Some((fill("Aggiorna ({} MB)", &[&megabytes(total(FILES)).to_string()]), ProseAction::Download)),
        ),
        ModelState::Local(dir) => (fill("Modello locale: {}", &[dir]), None),
        ModelState::Failed(reason) => {
            (fill("Modello non disponibile: {}", &[tr_str(reason)]), button("Riprova", ProseAction::Download))
        }
    };
    RowKind::Status { text, button }
}

/// Tutte le voci del pannello, nell'ordine in cui compaiono.
fn build_rows(s: &PromptWindowSettings) -> Vec<Row> {
    let mut v = Vec::new();
    let section = |v: &mut Vec<Row>, label: &'static str| v.push(Row { kind: RowKind::Section(label) });
    let toggle = |label: String, key: PromptSetting| Row { kind: RowKind::Toggle { label, key } };

    section(&mut v, "Sessione nuova");
    v.push(Row {
        kind: RowKind::Text {
            label: "Contesto minimo (token)",
            key: PromptSetting::NewSessionTokens,
            placeholder: "",
            help: "Sopra questa soglia, con file nuovi, suggerisce una sessione nuova",
        },
    });
    section(&mut v, "Riduzioni");
    v.push(Row {
        kind: RowKind::Text {
            label: "Soglia minima (token)",
            key: PromptSetting::ReduceMinTokens,
            placeholder: "",
            help: "Fino a qui log, JSON e griglie restano interi; 0 riduce sempre",
        },
    });
    section(&mut v, "Cache");
    v.push(toggle(tr("Mostra la scadenza della cache").to_string(), PromptSetting::CacheTimer));
    section(&mut v, "Incolla lungo");
    v.push(toggle(tr("Proponi la finestra per un incolla lungo").to_string(), PromptSetting::PasteProposal));
    v.push(Row {
        kind: RowKind::Text {
            label: "Righe minime",
            key: PromptSetting::PasteProposalLines,
            placeholder: "",
            help: "Minimo 1",
        },
    });
    section(&mut v, "Regole del lint");
    for rule in RuleId::ALL.into_iter().filter(|r| !r.is_prose()) {
        v.push(toggle(rule.title(lang()).to_string(), PromptSetting::LintRule(rule)));
    }
    section(&mut v, "Limiti di costo");
    for (label, key) in [
        ("Costo massimo per prompt", PromptSetting::MaxCostPrompt),
        ("Costo massimo per sessione", PromptSetting::MaxCostSession),
    ] {
        v.push(Row {
            kind: RowKind::Text {
                label,
                key,
                placeholder: "nessun limite",
                help: "Nella moneta dell'agente; vuoto = nessun limite",
            },
        });
    }
    section(&mut v, "Allegati");
    v.push(Row {
        kind: RowKind::Text {
            label: "Allegati massimi",
            key: PromptSetting::MaxAttachments,
            placeholder: "",
            help: "Fra 1 e 50",
        },
    });
    section(&mut v, "Divisione del lavoro");
    v.push(Row {
        kind: RowKind::Text {
            label: "Agenti paralleli massimi",
            key: PromptSetting::MaxParallelAgents,
            placeholder: "",
            help: "Minimo 1; predefinito 4",
        },
    });
    section(&mut v, "Ortografia");
    v.push(toggle(tr("Controllo ortografico nel «Prima»").to_string(), PromptSetting::SpellCheck));
    if s.spell_ignored.is_empty() {
        v.push(Row { kind: RowKind::Note("Nessuna parola ignorata in questo workspace") });
    } else {
        section(&mut v, "Parole ignorate");
        for word in &s.spell_ignored {
            v.push(toggle(word.clone(), PromptSetting::SpellIgnored(word.clone())));
        }
    }
    section(&mut v, "Template");
    v.push(toggle(tr("Template nel «Prima»").to_string(), PromptSetting::Templates));
    section(&mut v, "Analisi della prosa");
    v.push(Row {
        kind: RowKind::Help(
            "Segnala nel testo le frasi che si contraddicono, i pronomi senza riferimento e le ripetizioni",
        ),
    });
    v.push(Row {
        kind: RowKind::Help("Le frasi dubbie vanno al fornitore dell'agente scelto in Impostazioni › SmallMonk"),
    });
    v.push(toggle(tr("Analizza le frasi del «Prima»").to_string(), PromptSetting::Prose));
    if s.prose {
        // Il modello locale non giudica più (#274): la riga serve solo a chi ce l'ha ancora su disco.
        if s.prose_model != ModelState::Absent {
            v.push(Row { kind: prose_status(&s.prose_model) });
        }
        // Le sue regole si spengono e si riaccendono come quelle del lint.
        for rule in RuleId::PROSE {
            v.push(toggle(rule.title(lang()).to_string(), PromptSetting::LintRule(rule)));
        }
    }
    v
}

/// Valore corrente di `key` come testo mostrato nel campo.
fn value_of(s: &PromptWindowSettings, key: &PromptSetting) -> String {
    match key {
        PromptSetting::NewSessionTokens => s.new_session_tokens.to_string(),
        PromptSetting::ReduceMinTokens => s.reduce_min_tokens.to_string(),
        PromptSetting::CacheTimer => bool_value(s.cache_timer),
        PromptSetting::PasteProposal => bool_value(s.paste_proposal),
        PromptSetting::PasteProposalLines => s.paste_proposal_lines.to_string(),
        PromptSetting::LintRule(rule) => bool_value(s.lint_rule_enabled(rule.id())),
        PromptSetting::MaxCostPrompt => s.max_cost_prompt.map(|v| format_number(v, lang())).unwrap_or_default(),
        PromptSetting::MaxCostSession => s.max_cost_session.map(|v| format_number(v, lang())).unwrap_or_default(),
        PromptSetting::MaxAttachments => s.max_attachments.to_string(),
        PromptSetting::MaxParallelAgents => s.max_parallel_agents.to_string(),
        PromptSetting::SpellCheck => bool_value(s.spell_check),
        PromptSetting::Templates => bool_value(s.templates),
        PromptSetting::Prose => bool_value(s.prose),
        PromptSetting::ProseModel => String::new(),
        PromptSetting::SpellIgnored(word) => bool_value(s.spell_word_ignored(word)),
    }
}

fn bool_value(on: bool) -> String {
    if on { "1".into() } else { "0".into() }
}

/// Numero con al più tre decimali, senza zeri in coda, col separatore della lingua.
pub(super) fn format_number(v: f64, l: crate::entity::i18n::Lang) -> String {
    let mut s = format!("{v:.3}");
    s.truncate(s.trim_end_matches('0').trim_end_matches('.').len());
    if l == crate::entity::i18n::Lang::En { s } else { s.replace('.', ",") }
}

/// Valore normalizzato da mandare al control; `Err` se non è accettabile.
fn validate_value(key: &PromptSetting, raw: &str) -> Result<String, String> {
    match key {
        PromptSetting::NewSessionTokens => {
            let n = parse_count(raw)?;
            Ok(n.max(1).to_string())
        }
        PromptSetting::ReduceMinTokens => Ok(parse_count(raw)?.to_string()),
        PromptSetting::PasteProposalLines => {
            let n = parse_count(raw)?;
            Ok(n.max(1).to_string())
        }
        PromptSetting::MaxAttachments => {
            let n = parse_count(raw)?;
            Ok(n.clamp(1, PROMPT_MAX_ATTACHMENTS_LIMIT as u64).to_string())
        }
        PromptSetting::MaxParallelAgents => {
            let n = parse_count(raw)?;
            Ok(n.max(1).to_string())
        }
        PromptSetting::MaxCostPrompt | PromptSetting::MaxCostSession => {
            let v = parse_cost(raw)?;
            Ok(v.map(|n| format_number(n, crate::entity::i18n::Lang::En)).unwrap_or_default())
        }
        PromptSetting::CacheTimer
        | PromptSetting::PasteProposal
        | PromptSetting::SpellCheck
        | PromptSetting::Templates
        | PromptSetting::Prose
        | PromptSetting::LintRule(_)
        | PromptSetting::SpellIgnored(_) => Ok(bool_value(raw == "1")),
        PromptSetting::ProseModel => Ok(String::new()),
    }
}

fn parse_count(raw: &str) -> Result<u64, String> {
    let t = raw.trim();
    t.parse::<u64>().map_err(|_| tr("serve un numero intero").to_string())
}

fn parse_cost(raw: &str) -> Result<Option<f64>, String> {
    let t = raw.trim();
    if t.is_empty() {
        return Ok(None);
    }
    let v = t
        .replace(',', ".")
        .parse::<f64>()
        .map_err(|_| tr("serve un numero non negativo o vuoto").to_string())?;
    if !v.is_finite() || v < 0.0 {
        return Err(tr("serve un numero non negativo o vuoto").to_string());
    }
    Ok(Some(v))
}

fn panel_rect(body: Rect) -> Rect {
    let w = (body.w - 24.0).min(MAX_PANEL_W).max(0.0);
    let h = (body.h - 24.0).min(MAX_PANEL_H).max(0.0);
    Rect::new(body.x + ((body.w - w) / 2.0).max(0.0), body.y + ((body.h - h) / 2.0).max(0.0), w, h)
}

fn inner_rect(panel: Rect) -> Rect {
    let h = (panel.h - TITLE_H - FOOTER_H).max(0.0);
    Rect::new(panel.x, panel.y + TITLE_H, panel.w, h)
}

fn reset_rect(panel: Rect) -> Rect {
    Rect::new(panel.x + PAD, panel.y + panel.h - FOOTER_H + (FOOTER_H - BTN_H) / 2.0, RESET_W, BTN_H)
}

/// La parte comune a due rettangoli, `None` se è vuota.
pub(super) fn intersect(a: Rect, b: Rect) -> Option<Rect> {
    let x = a.x.max(b.x);
    let y = a.y.max(b.y);
    let right = (a.x + a.w).min(b.x + b.w);
    let bottom = (a.y + a.h).min(b.y + b.h);
    (right > x && bottom > y).then(|| Rect::new(x, y, right - x, bottom - y))
}

/// Il pulsante della riga del modello, a destra.
fn status_button_rect(row: Rect) -> Rect {
    let w = STATUS_BTN_W.min(row.w);
    Rect::new(row.x + row.w - w, row.y + (row.h - BTN_H) / 2.0, w, BTN_H)
}

/// Testo su al più due righe, centrato in altezza nella riga.
fn draw_lines(d: &mut Draw, text: &str, r: Rect, color: crate::boundary::platform::gfx::Color) {
    let lines = wrap(text, r.w, &|s| d.r.ui_text_width(s));
    let shown = lines.len().min(2);
    let y = r.y + ((r.h - LINE_H * shown as f32) / 2.0).max(0.0);
    d.push_clip(r.x, r.y, r.w, r.h);
    for (i, line) in lines.iter().take(shown).enumerate() {
        d.ui_text(line, r.x, y + LINE_H * i as f32, r.w + 8.0, LINE_H, color);
    }
    d.pop_clip();
}

fn printable(vk: u16) -> bool {
    matches!(vk, 0x20 | 0x30..=0x5A | 0x60..=0x6F | 0xBA..=0xE2)
}

impl PromptSettingsView {
    pub(super) fn is_open(&self) -> bool {
        self.open
    }

    /// I template del Prompt Cleaner sono accesi nel «Prima» (#225).
    pub(in crate::boundary::ui::explorer) fn templates_enabled(&self) -> bool {
        self.snapshot.templates
    }

    pub(super) fn set_body(&mut self, body: Rect) {
        if self.body != body {
            self.body = body;
            if self.open {
                self.relayout();
            }
        }
    }

    pub(super) fn open(&mut self, body: Rect) {
        self.open = true;
        self.body = body;
        self.edit = None;
        self.high = None;
        self.scroll = 0.0;
        self.rows = build_rows(&self.snapshot);
        self.field_keys = field_keys_of(&self.rows);
        self.focus = self.field_keys.first().cloned();
        self.relayout();
    }

    pub(super) fn close(&mut self) {
        self.open = false;
        self.edit = None;
        self.focus = None;
        self.high = None;
        self.hits.clear();
        self.panel = Rect::default();
        self.inner = Rect::default();
    }

    /// Nuova fotografia delle impostazioni dal control; true se è cambiato qualcosa.
    pub(super) fn sync(&mut self, snapshot: PromptWindowSettings) -> bool {
        if self.snapshot == snapshot {
            return false;
        }
        self.snapshot = snapshot;
        self.rows = build_rows(&self.snapshot);
        self.field_keys = field_keys_of(&self.rows);
        if let Some(f) = &self.focus
            && !self.field_keys.contains(f)
        {
            self.focus = self.field_keys.first().cloned();
        }
        if let Some(e) = &self.edit
            && !self.field_keys.contains(&e.key)
        {
            self.edit = None;
        }
        if self.open {
            self.relayout();
        }
        true
    }

    fn value(&self, key: &PromptSetting) -> String {
        value_of(&self.snapshot, key)
    }

    fn kind_of(&self, key: &PromptSetting) -> Option<&RowKind> {
        self.rows.iter().find_map(|r| match &r.kind {
            k @ (RowKind::Toggle { key: k2, .. } | RowKind::Text { key: k2, .. }) if k2 == key => Some(k),
            k @ RowKind::Status { button: Some(_), .. } if *key == PromptSetting::ProseModel => Some(k),
            _ => None,
        })
    }

    fn relayout(&mut self) {
        self.row_rects.clear();
        self.input_rects.clear();
        self.hits.clear();
        if !self.open || self.body.w <= 0.0 || self.body.h <= 0.0 {
            return;
        }
        self.panel = panel_rect(self.body);
        self.inner = inner_rect(self.panel);
        let content_h: f32 = self.rows.iter().map(row_height).sum::<f32>() + 16.0;
        self.max_scroll = (content_h - self.inner.h).max(0.0);
        self.scroll = self.scroll.clamp(0.0, self.max_scroll);
        let x = self.panel.x + PAD;
        let w = (self.panel.w - 2.0 * PAD).max(0.0);
        let mut y = self.inner.y + 8.0 - self.scroll;
        for row in &self.rows {
            let h = row_height(row);
            let r = Rect::new(x, y, w, h);
            self.row_rects.push(r);
            let mut input = None;
            match &row.kind {
                RowKind::Toggle { key, .. } => {
                    if let Some(c) = intersect(r, self.inner) {
                        self.hits.push((SHit::Toggle(key.clone()), c));
                    }
                }
                RowKind::Text { key, .. } => {
                    let label_w = (w * 0.48).clamp(110.0, 260.0).min((w - 90.0).max(60.0));
                    let input_w = (w - label_w).clamp(80.0, 160.0);
                    let fr = Rect::new(x + label_w, y + 6.0, input_w, INPUT_H);
                    input = Some(fr);
                    if let Some(c) = intersect(fr, self.inner) {
                        self.hits.push((SHit::Field(key.clone()), c));
                    }
                }
                RowKind::Status { button: Some((_, action)), .. } => {
                    let br = status_button_rect(r);
                    input = Some(br);
                    if let Some(c) = intersect(br, self.inner) {
                        self.hits.push((SHit::Action(*action), c));
                    }
                }
                _ => {}
            }
            self.input_rects.push(input);
            y += h;
        }
        self.hits.push((SHit::Close, chrome::settings_close_rect(self.panel)));
        self.hits.push((SHit::Reset, reset_rect(self.panel)));
    }

    fn move_focus(&mut self, dir: i32) {
        if self.field_keys.is_empty() {
            self.focus = None;
            return;
        }
        let n = self.field_keys.len() as i32;
        let next = match self.focus.as_ref().and_then(|f| self.field_keys.iter().position(|k| k == f)) {
            Some(i) => (i as i32 + dir).rem_euclid(n) as usize,
            None if dir >= 0 => 0,
            None => (n - 1) as usize,
        };
        self.focus = Some(self.field_keys[next].clone());
        self.ensure_focus_visible();
    }

    fn ensure_focus_visible(&mut self) {
        self.relayout();
        let Some(key) = self.focus.as_ref() else { return };
        let Some((i, _)) = self.rows.iter().enumerate().find(|(_, r)| match &r.kind {
            RowKind::Toggle { key: k, .. } | RowKind::Text { key: k, .. } => k == key,
            RowKind::Status { button: Some(_), .. } => *key == PromptSetting::ProseModel,
            _ => false,
        }) else {
            return;
        };
        let Some(r) = self.row_rects.get(i).copied() else { return };
        if r.y < self.inner.y + 4.0 {
            self.scroll -= self.inner.y + 4.0 - r.y;
        } else if r.y + r.h > self.inner.y + self.inner.h - 4.0 {
            self.scroll += r.y + r.h - (self.inner.y + self.inner.h - 4.0);
        }
        self.scroll = self.scroll.clamp(0.0, self.max_scroll);
        self.relayout();
    }

    fn begin_edit(&mut self, key: &PromptSetting, select_all: bool) {
        let value = self.value(key);
        self.focus = Some(key.clone());
        self.edit = Some(Edit { key: key.clone(), line: LineEdit::new(&value, select_all), error: None });
    }

    /// Conferma il campo in modifica: `false` se il valore non va bene (resta in modifica con
    /// l'errore).
    fn commit_current(&mut self, ops: &mut Vec<SettingsOp>) -> bool {
        let Some(mut e) = self.edit.take() else { return true };
        match validate_value(&e.key, &e.line.text) {
            Ok(value) => {
                if value != self.value(&e.key) {
                    ops.push(SettingsOp::Set(e.key, value));
                }
                true
            }
            Err(msg) => {
                e.error = Some(msg);
                self.edit = Some(e);
                false
            }
        }
    }

    fn toggle_key(&self, key: &PromptSetting) -> String {
        let on = self.value(key) == "1";
        bool_value(!on)
    }

    pub(super) fn click(&mut self, x: f32, y: f32) -> Vec<PromptOut> {
        if !self.open {
            return Vec::new();
        }
        let mut ops: Vec<SettingsOp> = Vec::new();
        if !self.panel.contains(x, y) {
            self.close();
            return vec![PromptOut::Settings(SettingsOp::Close)];
        }
        let hit = self.hits.iter().rev().find(|(_, r)| r.contains(x, y)).map(|(h, _)| h.clone());
        match hit {
            Some(SHit::Close) => {
                self.close();
                return vec![PromptOut::Settings(SettingsOp::Close)];
            }
            Some(SHit::Reset) => {
                if self.commit_current(&mut ops) {
                    ops.push(SettingsOp::Reset);
                }
            }
            Some(SHit::Toggle(key)) => {
                if self.commit_current(&mut ops) {
                    let next = self.toggle_key(&key);
                    ops.push(SettingsOp::Set(key, next));
                }
            }
            Some(SHit::Field(key)) => {
                if !self.edit.as_ref().is_some_and(|e| e.key == key) && self.commit_current(&mut ops) {
                    self.begin_edit(&key, true);
                }
            }
            Some(SHit::Action(action)) => {
                if self.commit_current(&mut ops) {
                    self.focus = Some(PromptSetting::ProseModel);
                    ops.push(SettingsOp::Prose(action));
                }
            }
            None => {
                let _ = self.commit_current(&mut ops);
            }
        }
        self.relayout();
        ops.into_iter().map(PromptOut::Settings).collect()
    }

    pub(super) fn wheel(&mut self, x: f32, y: f32, delta: i32) -> bool {
        if !self.open {
            return false;
        }
        if self.inner.contains(x, y) {
            self.scroll = (self.scroll - delta as f32 / 120.0 * 48.0).clamp(0.0, self.max_scroll);
            self.relayout();
        }
        true
    }

    pub(super) fn clickable_at(&self, x: f32, y: f32) -> bool {
        self.open && self.hits.iter().any(|(_, r)| r.contains(x, y))
    }

    /// Tasto con il pannello aperto; `None` per le scorciatoie dell'app (prefix, chiusura tab,
    /// zoom, Alt).
    pub(super) fn key(&mut self, vk: u16, ctrl: bool, shift: bool, alt: bool) -> Option<(KeyOut, Vec<PromptOut>)> {
        if !self.open {
            return None;
        }
        if ctrl && alt {
            return Some((KeyOut::Char, Vec::new()));
        }
        if alt || (ctrl && matches!(vk, 0x42 | 0x57 | 0xBC | 0xBB | 0xBD | 0x30)) {
            return None;
        }
        let mut ops: Vec<SettingsOp> = Vec::new();
        let out = if vk == 0x1B {
            self.close();
            ops.push(SettingsOp::Close);
            KeyOut::Done
        } else if self.edit.is_some() {
            match vk {
                0x0D => {
                    self.commit_current(&mut ops);
                    KeyOut::Done
                }
                0x09 => {
                    if self.commit_current(&mut ops) {
                        self.move_focus(if shift { -1 } else { 1 });
                    }
                    KeyOut::Done
                }
                0x26 => {
                    if self.commit_current(&mut ops) {
                        self.move_focus(-1);
                    }
                    KeyOut::Done
                }
                0x28 => {
                    if self.commit_current(&mut ops) {
                        self.move_focus(1);
                    }
                    KeyOut::Done
                }
                _ => {
                    let Some(e) = self.edit.as_mut() else { return Some((KeyOut::Done, Vec::new())) };
                    e.error = None;
                    match e.line.key(vk, ctrl && !alt, shift) {
                        EditKey::Char => KeyOut::Char,
                        EditKey::Done | EditKey::Ignored => KeyOut::Done,
                    }
                }
            }
        } else {
            match vk {
                0x09 => {
                    self.move_focus(if shift { -1 } else { 1 });
                    KeyOut::Done
                }
                0x26 => {
                    self.move_focus(-1);
                    KeyOut::Done
                }
                0x28 => {
                    self.move_focus(1);
                    KeyOut::Done
                }
                0x0D | 0x20 | 0x71 => {
                    if let Some(key) = self.focus.clone() {
                        match self.kind_of(&key) {
                            Some(RowKind::Toggle { .. }) => {
                                if vk == 0x0D || vk == 0x20 {
                                    let next = self.toggle_key(&key);
                                    ops.push(SettingsOp::Set(key, next));
                                }
                            }
                            Some(RowKind::Text { .. }) => {
                                if vk == 0x20 {
                                    self.begin_edit(&key, true);
                                    self.relayout();
                                    return Some((KeyOut::Char, ops.into_iter().map(PromptOut::Settings).collect()));
                                }
                                self.begin_edit(&key, true);
                            }
                            Some(RowKind::Status { button: Some((_, action)), .. }) => {
                                if vk == 0x0D || vk == 0x20 {
                                    ops.push(SettingsOp::Prose(*action));
                                }
                            }
                            _ => {}
                        }
                    }
                    KeyOut::Done
                }
                0x25 | 0x27 => {
                    if let Some(key) = self.focus.clone() {
                        match self.kind_of(&key) {
                            Some(RowKind::Toggle { .. }) => {
                                let want = vk == 0x27;
                                if (self.value(&key) == "1") != want {
                                    ops.push(SettingsOp::Set(key, bool_value(want)));
                                }
                            }
                            Some(RowKind::Text { .. }) if vk == 0x27 => self.begin_edit(&key, false),
                            _ => {}
                        }
                    }
                    KeyOut::Done
                }
                _ if printable(vk) && !ctrl => {
                    if let Some(key) = self.focus.clone()
                        && matches!(self.kind_of(&key), Some(RowKind::Text { .. }))
                    {
                        self.begin_edit(&key, true);
                        self.relayout();
                        return Some((KeyOut::Char, ops.into_iter().map(PromptOut::Settings).collect()));
                    }
                    KeyOut::Done
                }
                _ => KeyOut::Done,
            }
        };
        self.relayout();
        Some((out, ops.into_iter().map(PromptOut::Settings).collect()))
    }

    /// Carattere scritto con il pannello aperto: va al campo in modifica, altrimenti si consuma.
    pub(super) fn char_unit(&mut self, unit: u16) -> bool {
        if !self.open {
            return false;
        }
        let c = match unit {
            0xD800..=0xDBFF => {
                self.high = Some(unit);
                return true;
            }
            0xDC00..=0xDFFF => self.high.take().and_then(|h| char::decode_utf16([h, unit]).next().and_then(Result::ok)),
            _ => char::from_u32(unit as u32),
        };
        if let Some(c) = c
            && let Some(e) = self.edit.as_mut()
        {
            if e.line.char(c) {
                e.error = None;
            }
        }
        true
    }

    /// Disegna il pannello sopra il corpo della finestra del prompt.
    pub(super) fn draw(&mut self, d: &mut Draw, t: &Theme, body: Rect, hover: Option<(f32, f32)>) {
        if !self.open {
            return;
        }
        self.set_body(body);
        self.relayout();
        if self.panel.w <= 0.0 || self.panel.h <= 0.0 {
            return;
        }
        let o = tones(t);
        widgets::veil(d, t, body.x + body.w, body.y + body.h);
        widgets::surface(d, t, self.panel, style::Surface::Modal);
        let title = tr("Impostazioni della finestra del prompt");
        widgets::panel_title(d, t, self.panel, title, (self.panel.w - 70.0).max(0.0));
        let close = chrome::settings_close_rect(self.panel);
        widgets::close_button(d, t, close, hover.is_some_and(|(x, y)| close.contains(x, y)));

        let inner = self.inner;
        let rows = self.rows.clone();
        d.push_clip(inner.x, inner.y, inner.w, inner.h);
        for (i, row) in rows.iter().enumerate() {
            let Some(&r) = self.row_rects.get(i) else { continue };
            if r.y + r.h < inner.y || r.y > inner.y + inner.h {
                continue;
            }
            let hov = hover.is_some_and(|(x, y)| r.contains(x, y) && inner.contains(x, y));
            match &row.kind {
                RowKind::Section(label) => {
                    let lw = widgets::section_label(d, label, r.x, r.y + 8.0, r.w, 16.0, hex(t.accent));
                    widgets::rule(d, t, r.x + lw + 10.0, r.y + 18.0, (r.w - lw - 10.0).max(0.0), 1.0);
                }
                RowKind::Note(text) => {
                    d.push_clip(r.x, r.y, r.w, r.h);
                    d.ui_text(tr(text), r.x, style::center_y(r.y, r.h, 18.0), r.w + 8.0, 18.0, hex(crate::entity::style::secondary(t)));
                    d.pop_clip();
                }
                RowKind::Help(text) => {
                    draw_lines(d, tr(text), r, hex(crate::entity::style::secondary(t)));
                }
                RowKind::Status { text, button } => {
                    let btn = button.as_ref().map(|_| status_button_rect(r));
                    let tw = btn.map_or(r.w, |b| (b.x - r.x - 8.0).max(0.0));
                    draw_lines(d, text, Rect::new(r.x, r.y, tw, r.h), hex(t.fg));
                    if let (Some(b), Some((label, _))) = (btn, button) {
                        let over = hover.is_some_and(|(x, y)| b.contains(x, y) && inner.contains(x, y));
                        let focused = self.focus == Some(PromptSetting::ProseModel);
                        widgets::draw_button(d, t, b, label, Style::Normal, true, over, focused);
                    }
                }
                RowKind::Toggle { label, key } => {
                    if hov {
                        d.fill_round(r.x, r.y, r.w, r.h, style::RADIUS_CONTROL, hex(o.hover_raised));
                    }
                    let on = self.value(key) == "1";
                    let state_w = 32.0;
                    let text_x = r.x + r.w - state_w;
                    let sx = text_x - 8.0 - style::SWITCH_W;
                    let lw = (sx - r.x - 8.0).max(0.0);
                    d.push_clip(r.x, r.y, lw, r.h);
                    d.ui_text(label, r.x, style::center_y(r.y, r.h, 18.0), lw + 8.0, 20.0, hex(t.fg));
                    d.pop_clip();
                    let focused = self.focus.as_ref() == Some(key);
                    widgets::switch(d, t, sx, style::center_y(r.y, r.h, style::SWITCH_H), on, focused, hov);
                    d.ui_text(if on { tr("Sì") } else { tr("No") }, text_x, style::center_y(r.y, r.h, 18.0), state_w, 20.0, hex(t.fg));
                }
                RowKind::Text { label, key, placeholder, help } => {
                    let input = self.input_rects.get(i).and_then(|r| *r).unwrap_or(r);
                    let editing_here = self.edit.as_ref().is_some_and(|e| &e.key == key);
                    let focused = self.focus.as_ref() == Some(key) || editing_here;
                    let error = self.edit.as_ref().is_some_and(|e| &e.key == key && e.error.is_some());
                    let lw = (input.x - r.x - 8.0).max(0.0);
                    d.push_clip(r.x, r.y + 4.0, lw, r.h - 8.0);
                    d.ui_text(label, r.x, r.y + 8.0, lw + 8.0, 20.0, hex(t.fg));
                    d.pop_clip();
                    let input_hov = hover.is_some_and(|(x, y)| input.contains(x, y));
                    widgets::field_box(d, t, input, FieldLook { focused, hover: input_hov, error });
                    let ty = style::center_y(input.y, input.h, 18.0);
                    if editing_here {
                        if let Some(e) = self.edit.as_mut() {
                            let view_w = (input.w - 12.0).max(0.0);
                            e.line.keep_visible(view_w, &|s| d.r.ui_text_width(s));
                            let (a, b) = e.line.sel();
                            let x0 = input.x + 6.0 - e.line.scroll;
                            d.push_clip(input.x + 2.0, input.y, (input.w - 4.0).max(0.0), input.h);
                            if a < b {
                                let xa = d.r.ui_text_width(&e.line.text[..a]);
                                let xb = d.r.ui_text_width(&e.line.text[..b]);
                                d.fill(x0 + xa, input.y + 5.0, xb - xa, input.h - 10.0, hex(t.accent).with_alpha(0.35));
                            }
                            d.ui_text(&e.line.text, x0, ty, 8000.0, 20.0, hex(t.fg));
                            if crate::boundary::ui::blink::show(true) {
                                let cx = x0 + d.r.ui_text_width(&e.line.text[..e.line.caret]);
                                d.fill(cx, input.y + 5.0, 1.0, input.h - 10.0, hex(t.fg));
                            }
                            d.pop_clip();
                        }
                    } else {
                        let value = self.value(key);
                        d.push_clip(input.x + 2.0, input.y, (input.w - 4.0).max(0.0), input.h);
                        if value.is_empty() {
                            d.ui_text(tr(placeholder), input.x + 6.0, ty, input.w - 8.0, 20.0, hex(crate::entity::style::secondary(t)).with_alpha(0.75));
                        } else {
                            d.ui_text(&value, input.x + 6.0, ty, input.w - 8.0, 20.0, hex(t.fg));
                        }
                        d.pop_clip();
                    }
                    let sy = input.y + input.h + 2.0;
                    let sw = (r.x + r.w - input.x).max(0.0);
                    let (text, color) = self
                        .edit
                        .as_ref()
                        .filter(|e| &e.key == key)
                        .and_then(|e| e.error.as_deref())
                        .map_or((tr(help), crate::entity::style::secondary(t)), |err| (err, t.err));
                    d.push_clip(input.x, sy, sw, 16.0);
                    d.ui_text_sized(text, input.x, sy, sw + 8.0, 18.0, hex(color), style::FONT_SMALL, false);
                    d.pop_clip();
                }
            }
        }
        d.pop_clip();

        let footer = Rect::new(self.panel.x, self.panel.y + self.panel.h - FOOTER_H, self.panel.w, FOOTER_H);
        widgets::panel_footer(d, t, self.panel, FOOTER_H);
        let reset = reset_rect(self.panel);
        let reset_hov = hover.is_some_and(|(x, y)| reset.contains(x, y));
        widgets::draw_button(d, t, reset, tr("Ripristina predefiniti"), Style::Normal, true, reset_hov, false);
        let hint = tr("Esc chiude");
        let hw = d.r.ui_text_width(hint);
        if reset.x + reset.w + 12.0 + hw < self.panel.x + self.panel.w - PAD {
            d.ui_text(hint, self.panel.x + self.panel.w - PAD - hw, style::center_y(footer.y, footer.h, 18.0), hw + 4.0, 20.0, hex(crate::entity::style::secondary(t)));
        }
    }
}

impl Editor {
    pub(super) fn prompt_settings_key(&mut self, vk: u16, ctrl: bool, shift: bool, alt: bool) -> Option<(KeyOut, Vec<PromptOut>)> {
        self.prompt.as_deref_mut()?.settings.key(vk, ctrl, shift, alt)
    }

    pub(super) fn prompt_settings_char(&mut self, unit: u16) -> bool {
        self.prompt.as_deref_mut().is_some_and(|p| p.settings.char_unit(unit))
    }
}

impl Explorer {
    /// Nuova fotografia delle impostazioni della finestra del prompt; true se è cambiato qualcosa.
    pub fn set_prompt_settings(&mut self, snapshot: PromptWindowSettings) -> bool {
        let mut changed = false;
        let mut templates_turned_off = false;
        let templates_off = !snapshot.templates;
        self.each_prompt_editor_mut(|e| {
            if let Some(p) = e.prompt.as_deref_mut() {
                let was_enabled = p.settings.templates_enabled();
                let editor_changed = p.settings.sync(snapshot.clone());
                changed |= editor_changed;
                // Spegnendo i template, quelli aperti si chiudono e il testo resta (#225).
                if templates_off && (editor_changed || was_enabled) {
                    p.clear_templates();
                    if was_enabled {
                        templates_turned_off = true;
                    }
                }
            }
        });
        if templates_turned_off {
            self.close_completion();
        }
        changed
    }

    /// Il pannello impostazioni della finestra del prompt è aperto.
    pub fn prompt_settings_open(&mut self) -> bool {
        let mut open = false;
        self.each_prompt_editor_mut(|e| open |= e.prompt.as_deref().is_some_and(|p| p.settings.is_open()));
        open
    }
}

impl PromptView {
    /// Apre il pannello impostazioni nella vista.
    pub(super) fn open_settings(&mut self, body: Rect) {
        self.card.close();
        self.settings.open(body);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snapshot() -> PromptWindowSettings {
        let mut config = Config::default();
        let mut ws = WorkspaceSettings::default();
        config.set_prompt_new_session_tokens(42_000);
        config.set_prompt_reduce_min_tokens(250);
        config.set_prompt_cache_timer(false);
        config.set_paste_proposal_lines(15);
        config.set_prompt_max_attachments(7);
        config.set_max_parallel_agents(3);
        config.set_prompt_spell_check(false);
        config.set_prompt_templates(false);
        ws.set_prompt_lint_rule_disabled("verbi_vaghi", true);
        ws.set_prompt_max_cost_prompt(Some(0.75));
        ws.set_prompt_max_cost_session(Some(5.0));
        ws.set_prompt_spell_word_ignored("Sccache", true);
        PromptWindowSettings::from_parts(&config, &ws)
    }

    fn opened(body: Rect) -> PromptSettingsView {
        let mut v = PromptSettingsView::default();
        v.sync(snapshot());
        v.open(body);
        v
    }

    fn hit_center(v: &PromptSettingsView, wanted: &SHit) -> (f32, f32) {
        let r = v.hits.iter().find(|(h, _)| h == wanted).map(|(_, r)| *r).expect("voce a vista");
        (r.cx(), r.cy())
    }

    #[test]
    fn rows_cover_every_setting_with_its_current_value() {
        let s = snapshot();
        let rows = build_rows(&s);
        let keys = field_keys_of(&rows);
        for key in [
            PromptSetting::NewSessionTokens,
            PromptSetting::ReduceMinTokens,
            PromptSetting::CacheTimer,
            PromptSetting::PasteProposal,
            PromptSetting::PasteProposalLines,
            PromptSetting::MaxAttachments,
            PromptSetting::MaxParallelAgents,
            PromptSetting::SpellCheck,
            PromptSetting::Templates,
            PromptSetting::Prose,
            PromptSetting::MaxCostPrompt,
            PromptSetting::MaxCostSession,
            PromptSetting::SpellIgnored("sccache".into()),
        ] {
            assert!(keys.contains(&key), "manca {key:?}");
        }
        for rule in RuleId::ALL {
            // Quelle dell'analisi della prosa compaiono quando è accesa.
            assert_eq!(keys.contains(&PromptSetting::LintRule(rule)), !rule.is_prose(), "{rule:?}");
        }
        let on = field_keys_of(&build_rows(&prose_snapshot(ModelState::Absent)));
        for rule in RuleId::ALL {
            assert_eq!(on.iter().filter(|k| **k == PromptSetting::LintRule(rule)).count(), 1, "{rule:?}");
        }
        assert_eq!(value_of(&s, &PromptSetting::NewSessionTokens), "42000");
        assert_eq!(value_of(&s, &PromptSetting::ReduceMinTokens), "250");
        assert_eq!(value_of(&s, &PromptSetting::CacheTimer), "0");
        assert_eq!(value_of(&s, &PromptSetting::PasteProposal), "1");
        assert_eq!(value_of(&s, &PromptSetting::PasteProposalLines), "15");
        assert_eq!(value_of(&s, &PromptSetting::MaxAttachments), "7");
        assert_eq!(value_of(&s, &PromptSetting::MaxParallelAgents), "3");
        assert_eq!(value_of(&s, &PromptSetting::SpellCheck), "0");
        assert_eq!(value_of(&s, &PromptSetting::Templates), "0");
        assert_eq!(value_of(&s, &PromptSetting::LintRule(RuleId::VerbiVaghi)), "0");
        assert_eq!(value_of(&s, &PromptSetting::LintRule(RuleId::Enfasi)), "1");
        let cost = value_of(&s, &PromptSetting::MaxCostPrompt);
        assert!(cost == "0,75" || cost == "0.75", "{cost}");
        assert_eq!(value_of(&s, &PromptSetting::MaxCostSession), "5");
        assert_eq!(value_of(&s, &PromptSetting::SpellIgnored("sccache".into())), "1");
    }

    #[test]
    fn values_validate_and_normalize_numbers_and_costs() {
        assert_eq!(validate_value(&PromptSetting::NewSessionTokens, "0"), Ok("1".into()));
        assert_eq!(validate_value(&PromptSetting::PasteProposalLines, " 8 "), Ok("8".into()));
        assert_eq!(validate_value(&PromptSetting::MaxAttachments, "999"), Ok("50".into()));
        assert_eq!(validate_value(&PromptSetting::MaxParallelAgents, "0"), Ok("1".into()));
        assert_eq!(validate_value(&PromptSetting::MaxParallelAgents, " 6 "), Ok("6".into()));
        assert!(validate_value(&PromptSetting::MaxParallelAgents, "tre").is_err());
        assert!(validate_value(&PromptSetting::NewSessionTokens, "abc").is_err());
        assert_eq!(validate_value(&PromptSetting::ReduceMinTokens, "0"), Ok("0".into()));
        assert!(validate_value(&PromptSetting::ReduceMinTokens, "abc").is_err());
        assert_eq!(validate_value(&PromptSetting::MaxCostPrompt, "1,25"), Ok("1.25".into()));
        assert_eq!(validate_value(&PromptSetting::MaxCostPrompt, "  "), Ok(String::new()));
        assert!(validate_value(&PromptSetting::MaxCostSession, "-1").is_err());
        assert!(validate_value(&PromptSetting::MaxCostSession, "x").is_err());
        assert_eq!(validate_value(&PromptSetting::CacheTimer, "1"), Ok("1".into()));
        assert_eq!(validate_value(&PromptSetting::Templates, "0"), Ok("0".into()));
        assert_eq!(validate_value(&PromptSetting::Templates, "1"), Ok("1".into()));
        assert_eq!(format_number(0.75, crate::entity::i18n::Lang::It), "0,75");
    }

    #[test]
    fn clicking_toggles_fields_and_reset_sends_the_right_operations() {
        let body = Rect::new(0.0, 0.0, 700.0, 600.0);
        let mut v = opened(body);
        let (x, y) = hit_center(&v, &SHit::Toggle(PromptSetting::CacheTimer));
        assert_eq!(v.click(x, y), [PromptOut::Settings(SettingsOp::Set(PromptSetting::CacheTimer, "1".into()))]);
        // La voce «Template» sta in fondo al pannello: si porta a vista col fuoco e si clicca.
        v.focus = Some(PromptSetting::Templates);
        v.ensure_focus_visible();
        let (x, y) = hit_center(&v, &SHit::Toggle(PromptSetting::Templates));
        assert_eq!(v.click(x, y), [PromptOut::Settings(SettingsOp::Set(PromptSetting::Templates, "1".into()))]);
        // Le voci più in basso si raggiungono da tastiera con il fuoco.
        v.focus = Some(PromptSetting::LintRule(RuleId::Enfasi));
        let (_, ops) = v.key(0x0D, false, false, false).unwrap();
        assert_eq!(ops, [PromptOut::Settings(SettingsOp::Set(PromptSetting::LintRule(RuleId::Enfasi), "0".into()))]);
        v.focus = Some(PromptSetting::SpellIgnored("sccache".into()));
        let (_, ops) = v.key(0x0D, false, false, false).unwrap();
        assert_eq!(
            ops,
            [PromptOut::Settings(SettingsOp::Set(PromptSetting::SpellIgnored("sccache".into()), "0".into()))]
        );
        let (x, y) = hit_center(&v, &SHit::Reset);
        assert_eq!(v.click(x, y), [PromptOut::Settings(SettingsOp::Reset)]);
    }

    #[test]
    fn editing_a_number_commits_on_enter_and_keeps_invalid_values() {
        let body = Rect::new(0.0, 0.0, 700.0, 600.0);
        let mut v = opened(body);
        let (x, y) = hit_center(&v, &SHit::Field(PromptSetting::NewSessionTokens));
        assert_eq!(v.click(x, y), Vec::<PromptOut>::new());
        assert!(v.edit.is_some());
        for c in "50".encode_utf16() {
            assert!(v.char_unit(c));
        }
        let (out, ops) = v.key(0x0D, false, false, false).expect("Invio del pannello");
        assert_eq!(out, KeyOut::Done);
        assert_eq!(ops, [PromptOut::Settings(SettingsOp::Set(PromptSetting::NewSessionTokens, "50".into()))]);
        assert!(v.edit.is_none());
        // Valore non numerico: resta in modifica con l'errore, nessuna operazione.
        v.edit = Some(Edit { key: PromptSetting::NewSessionTokens, line: LineEdit::new("x", true), error: None });
        let (_, ops) = v.key(0x0D, false, false, false).unwrap();
        assert!(ops.is_empty() && v.edit.as_ref().is_some_and(|e| e.error.is_some()));
    }

    #[test]
    fn escape_and_close_button_close_the_panel() {
        let body = Rect::new(0.0, 0.0, 700.0, 600.0);
        let mut v = opened(body);
        let (out, ops) = v.key(0x1B, false, false, false).expect("Esc del pannello");
        assert_eq!(out, KeyOut::Done);
        assert_eq!(ops, [PromptOut::Settings(SettingsOp::Close)]);
        assert!(!v.is_open());
        let mut v = opened(body);
        let (x, y) = hit_center(&v, &SHit::Close);
        let out = v.click(x, y);
        assert_eq!(out, [PromptOut::Settings(SettingsOp::Close)]);
        assert!(!v.is_open());
        // Click fuori dal pannello: chiude.
        let mut v = opened(body);
        let out = v.click(1.0, body.h - 1.0);
        assert_eq!(out, [PromptOut::Settings(SettingsOp::Close)]);
        assert!(!v.is_open());
    }

    #[test]
    fn disabling_templates_closes_open_ones_and_keeps_the_text() {
        use crate::entity::console::ConsoleKind;
        use crate::entity::prompt::templates::by_id;
        use crate::entity::workspace_settings::PromptWindowSettings;

        let dir = std::env::temp_dir().join(format!("spritzer-prompt-settings-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut ex = Explorer::new(true, 0.45, crate::entity::theme::by_name("Dracula"));
        ex.tree.set_root(&dir);
        ex.visible = true;
        ex.open_console(ConsoleKind::Prompt);
        let c = ex.find_console_kind(ConsoleKind::Prompt).expect("console del prompt");
        assert!(ex.set_prompt_text(c, "Richiesta\nbug", false));
        let e = ex.editor.as_mut().unwrap();
        assert!(super::super::prompt_view::template_tip::open_in_editor(e, by_id("bug").unwrap()));
        assert_eq!(e.buf.text(), "Richiesta");
        let p = e.prompt.as_deref().unwrap();
        assert_eq!(p.templates.open_ids(), vec!["bug"]);
        assert!(p.settings.templates_enabled());

        // Spegnere i template dai settings chiude quelli aperti senza toccare il testo.
        let mut config = Config::default();
        assert!(config.set_prompt_templates(false));
        let snapshot = PromptWindowSettings::from_parts(&config, &WorkspaceSettings::default());
        assert!(ex.set_prompt_settings(snapshot.clone()));
        let e = ex.editor.as_ref().unwrap();
        assert_eq!(e.buf.text(), "Richiesta");
        assert!(e.prompt.as_deref().unwrap().templates.open_ids().is_empty());
        assert!(e.prompt.as_deref().unwrap().templates.used_ids().is_empty());
        assert!(!e.prompt.as_deref().unwrap().settings.templates_enabled());
        assert!(super::super::prompt_view::template_tip::completion(e).is_none());
        assert_eq!(super::super::prompt_view::template_tip::placeholder(e), None);
        // Stessa fotografia: niente cambia.
        assert!(!ex.set_prompt_settings(snapshot));

        // Riaccenderli non riapre nulla da solo.
        let mut config = Config::default();
        assert!(config.set_prompt_templates(false));
        assert!(config.set_prompt_templates(true));
        let snapshot = PromptWindowSettings::from_parts(&config, &WorkspaceSettings::default());
        assert!(ex.set_prompt_settings(snapshot));
        let e = ex.editor.as_ref().unwrap();
        assert!(e.prompt.as_deref().unwrap().settings.templates_enabled());
        assert!(e.prompt.as_deref().unwrap().templates.open_ids().is_empty());
        assert_eq!(e.buf.text(), "Richiesta");
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn prose_snapshot(model: ModelState) -> PromptWindowSettings {
        let mut s = snapshot();
        s.prose = true;
        s.prose_model = model;
        s
    }

    fn status_of(s: &PromptWindowSettings) -> Option<(String, Option<(String, ProseAction)>)> {
        build_rows(s).into_iter().find_map(|r| match r.kind {
            RowKind::Status { text, button } => Some((text, button)),
            _ => None,
        })
    }

    #[test]
    fn prose_row_is_off_by_default_and_hides_the_model_state() {
        let s = snapshot();
        assert!(!s.prose);
        assert_eq!(value_of(&s, &PromptSetting::Prose), "0");
        assert!(status_of(&s).is_none());
        assert!(!field_keys_of(&build_rows(&s)).contains(&PromptSetting::ProseModel));
        assert_eq!(validate_value(&PromptSetting::Prose, "1"), Ok("1".into()));
    }

    #[test]
    fn prose_model_row_follows_every_state() {
        let row = |m| status_of(&prose_snapshot(m)).expect("riga del modello");
        let button = |l: &str, a| Some((l.to_string(), a));
        assert!(status_of(&prose_snapshot(ModelState::Absent)).is_none(), "non si propone più di scaricarlo");
        let (text, b) = row(ModelState::Downloading { done: 31 << 20, total: total(FILES) });
        assert_eq!(text, "Scaricamento: 31 di 90 MB");
        assert_eq!(b, button("Annulla", ProseAction::Cancel));
        let (text, b) = row(ModelState::Ready { bytes: total(FILES) });
        assert_eq!(text, "Modello pronto · 90 MB");
        assert_eq!(b, button("Elimina modello", ProseAction::Delete));
        let (text, b) = row(ModelState::Outdated);
        assert_eq!(text, "Modello pronto, ma ce n'è uno più recente");
        assert_eq!(b, button("Aggiorna (90 MB)", ProseAction::Download));
        let (text, b) = row(ModelState::Local("C:/modelli".into()));
        assert_eq!(text, "Modello locale: C:/modelli");
        assert_eq!(b, None);
        assert!(!field_keys_of(&build_rows(&prose_snapshot(ModelState::Local("x".into()))))
            .contains(&PromptSetting::ProseModel));
        let (text, b) = row(ModelState::Failed("rete assente".into()));
        assert_eq!(text, "Modello non disponibile: rete assente");
        assert_eq!(b, button("Riprova", ProseAction::Download));
    }

    #[test]
    fn prose_switch_and_model_button_send_operations() {
        let body = Rect::new(0.0, 0.0, 700.0, 600.0);
        let mut v = opened(body);
        v.focus = Some(PromptSetting::Prose);
        v.ensure_focus_visible();
        let (x, y) = hit_center(&v, &SHit::Toggle(PromptSetting::Prose));
        assert_eq!(v.click(x, y), [PromptOut::Settings(SettingsOp::Set(PromptSetting::Prose, "1".into()))]);
        assert!(v.sync(prose_snapshot(ModelState::Failed("rete assente".into()))));
        v.focus = Some(PromptSetting::ProseModel);
        v.ensure_focus_visible();
        let (x, y) = hit_center(&v, &SHit::Action(ProseAction::Download));
        assert_eq!(v.click(x, y), [PromptOut::Settings(SettingsOp::Prose(ProseAction::Download))]);
        // Da tastiera: stessa operazione; il fuoco resta sul pulsante quando lo stato cambia.
        let (_, ops) = v.key(0x0D, false, false, false).unwrap();
        assert_eq!(ops, [PromptOut::Settings(SettingsOp::Prose(ProseAction::Download))]);
        assert!(v.sync(prose_snapshot(ModelState::Downloading { done: 0, total: total(FILES) })));
        assert_eq!(v.focus, Some(PromptSetting::ProseModel));
        let (_, ops) = v.key(0x20, false, false, false).unwrap();
        assert_eq!(ops, [PromptOut::Settings(SettingsOp::Prose(ProseAction::Cancel))]);
    }

    #[test]
    fn sync_updates_shown_values_and_keeps_focus() {
        let body = Rect::new(0.0, 0.0, 700.0, 600.0);
        let mut v = opened(body);
        v.focus = Some(PromptSetting::MaxAttachments);
        let mut s = snapshot();
        s.max_attachments = 3;
        assert!(v.sync(s));
        assert_eq!(v.value(&PromptSetting::MaxAttachments), "3");
        assert_eq!(v.focus, Some(PromptSetting::MaxAttachments));
        let same = v.snapshot.clone();
        assert!(!v.sync(same));
    }
}
