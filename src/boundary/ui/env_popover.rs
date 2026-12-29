//! Popover «$env» della barra delle tab: variabili d'ambiente passate solo agli agenti
//! (src/entity/agent_env.rs). La logica (cosa si modifica, salvataggio, riavvii) sta in
//! src/control/app/env_glue.rs; qui ci sono stato, impaginazione, hit-test e disegno.
//!
//! ```text
//!  Variabili d'ambiente degli agenti                         ✕
//!  Profilo [ nessuno           ▾ ]
//!  NOME           VALORE                 AGENTE  SEGRETO ATTIVA
//!  COMUNI                                                     +
//!  [API_URL     ] [https://…          ]  Tutti     ☐      ☑   ×
//!  [TOKEN       ] [••••••••        👁 ]  Claude    ☑      ☑   ×
//!  PROFILO «dev»                                              +
//!  ─────────────────────────────────────────────────────────────
//!  Riga [A=1;B=2                                          ] ↵
//!  [Copia come riga] [Importa .env…] [Riavvia tutti (2)]
//! ```

use crate::boundary::platform::gfx::{Draw, hex};
use crate::boundary::ui::form::{LineEdit, caret_at};
use crate::boundary::ui::widgets;
use crate::entity::style;
use crate::entity::style::glyph::{self, Size, Zone};
use crate::entity::agent_env::EnvVar;
use crate::entity::i18n::{fill, tr};
use crate::entity::layout::Rect;
use crate::entity::theme::Theme;

pub const W: f32 = 664.0;
const PAD: f32 = 12.0;
const TITLE_H: f32 = 32.0;
const PROFILE_H: f32 = 32.0;
const COLS_H: f32 = 24.0;
pub const ROW_H: f32 = 28.0;
const LINE_H: f32 = 36.0;
const BTNS_H: f32 = 36.0;
const MSG_H: f32 = 24.0;
const BTN_H: f32 = 24.0;
const EMPTY_H: f32 = 74.0;

/// Testo dell'esempio cliccabile nello stato vuoto.
const EXAMPLE_TEXT: &str = "ANTHROPIC_MODEL=…";
/// Riga inserita premendo l'esempio: manca solo il valore.
pub const EXAMPLE_LINE: &str = "ANTHROPIC_MODEL=";

// Colonne (scostamento dal bordo sinistro interno, larghezza).
const NAME: (f32, f32) = (0.0, 170.0);
const VALUE: (f32, f32) = (176.0, 250.0);
const TARGET: (f32, f32) = (434.0, 80.0);
const SECRET: (f32, f32) = (520.0, 54.0);
const ENABLED: (f32, f32) = (578.0, 44.0);
const REMOVE: (f32, f32) = (622.0, 18.0);
const EYE_W: f32 = 22.0;

/// Elenco di variabili: le comuni o quelle del profilo attivo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    Common,
    Profile,
}

/// Cella di testo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Col {
    Name,
    Value,
}

/// Riga della tabella: intestazione di un elenco (con il «+») o variabile.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Entry {
    Header(Scope),
    Var(Scope, usize),
}

/// Righe della tabella: le comuni e, con un profilo attivo, quelle del profilo.
pub fn entries(n_common: usize, n_profile: Option<usize>) -> Vec<Entry> {
    let mut v = vec![Entry::Header(Scope::Common)];
    v.extend((0..n_common).map(|i| Entry::Var(Scope::Common, i)));
    if let Some(n) = n_profile {
        v.push(Entry::Header(Scope::Profile));
        v.extend((0..n).map(|i| Entry::Var(Scope::Profile, i)));
    }
    v
}

/// Dove va la tastiera.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Focus {
    #[default]
    None,
    Cell(Scope, usize, Col),
    Line,
}

/// Zona sotto il puntatore.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hit {
    Close,
    /// Icona «?» del titolo: apre la guida delle variabili d'ambiente.
    Help,
    Profile,
    Add(Scope),
    Cell(Scope, usize, Col),
    Eye(Scope, usize),
    Target(Scope, usize),
    Secret(Scope, usize),
    Enabled(Scope, usize),
    Remove(Scope, usize),
    Line,
    Apply,
    CopyLine,
    Import,
    Example,
    RestartAll,
    /// Dentro il popover, su niente di cliccabile.
    Inside,
}

impl Hit {
    /// Zona cliccabile (cursore a manina).
    pub fn clickable(self) -> bool {
        !matches!(self, Hit::Inside | Hit::Cell(..) | Hit::Line)
    }

    /// Campo di testo (cursore a I).
    pub fn text(self) -> bool {
        matches!(self, Hit::Cell(..) | Hit::Line)
    }
}

/// Stato del popover fra un evento e l'altro.
#[derive(Default)]
pub struct Popover {
    pub open: bool,
    pub focus: Focus,
    /// Selezione col mouse in corso nel campo con il fuoco.
    pub drag: bool,
    /// Testo della cella con il fuoco (riscritto nella variabile a ogni modifica).
    pub edit: LineEdit,
    /// Campo «Riga» stile IntelliJ (`A=1;B=2`).
    pub line: LineEdit,
    /// Segreti mostrati in chiaro (occhio).
    pub reveal: Vec<(Scope, usize)>,
    /// Prima riga visibile della tabella.
    pub scroll: usize,
    /// Esito dell'ultima azione: (testo, è un errore).
    pub msg: Option<(String, bool)>,
    pub hover: Option<Hit>,
}

/// Dati da mostrare, raccolti dal chiamante a ogni evento.
pub struct View<'a> {
    pub profile: Option<&'a str>,
    pub common: &'a [EnvVar],
    pub profile_vars: Option<&'a [EnvVar]>,
    /// Nomi doppi (senza badare alle maiuscole) nei due elenchi.
    pub dup_common: &'a [String],
    pub dup_profile: &'a [String],
    /// Pannelli di agenti partiti con variabili diverse da quelle attuali.
    pub outdated: usize,
}

impl View<'_> {
    pub fn list(&self, s: Scope) -> &[EnvVar] {
        match s {
            Scope::Common => self.common,
            Scope::Profile => self.profile_vars.unwrap_or(&[]),
        }
    }

    pub fn entries(&self) -> Vec<Entry> {
        entries(self.common.len(), self.profile_vars.map(<[EnvVar]>::len))
    }

    /// Nessuna variabile, né comuni né del profilo attivo.
    pub fn is_empty(&self) -> bool {
        self.common.is_empty() && self.profile_vars.is_none_or(|v| v.is_empty())
    }

    fn bad_name(&self, s: Scope, v: &EnvVar) -> bool {
        let dups = if s == Scope::Common { self.dup_common } else { self.dup_profile };
        !crate::entity::agent_env::valid_name(&v.name) || dups.iter().any(|d| d.eq_ignore_ascii_case(&v.name))
    }
}

/// Impaginazione calcolata.
pub struct Layout {
    pub rect: Rect,
    /// Righe visibili della tabella: (riga, rettangolo).
    pub rows: Vec<(Entry, Rect)>,
    /// Righe che stanno nel popover.
    pub max_rows: usize,
    pub profile: Rect,
    /// Zona dello stato vuoto (al posto della tabella) e riquadro dell'esempio cliccabile.
    pub empty: Option<Rect>,
    pub example: Option<Rect>,
    pub line: Rect,
    pub apply: Rect,
    pub copy: Rect,
    pub import: Rect,
    pub restart: Option<Rect>,
    pub close: Rect,
    /// Icona «?» (guida) accanto alla ✕.
    pub help: Rect,
}

fn col(row: Rect, c: (f32, f32)) -> Rect {
    Rect::new(row.x + c.0, row.y + 2.0, c.1, row.h - 4.0)
}

/// Rettangolo di una colonna in una riga di variabile.
pub fn cell_rect(row: Rect, c: Col) -> Rect {
    col(row, if c == Col::Name { NAME } else { VALUE })
}

/// Margine del testo dentro un campo, a sinistra e a destra.
pub const TEXT_PAD: f32 = 5.0;

impl Popover {
    /// Riquadro di testo del campo con il fuoco (senza l'occhio dei segreti).
    pub fn field_rect(&self, l: &Layout, v: &View) -> Option<Rect> {
        match self.focus {
            Focus::None => None,
            Focus::Line => Some(l.line),
            Focus::Cell(s, i, c) => {
                let (_, row) = l.rows.iter().find(|(e, _)| *e == Entry::Var(s, i))?;
                let mut r = cell_rect(*row, c);
                if c == Col::Value && v.list(s).get(i).is_some_and(|v| v.secret) {
                    r.w -= EYE_W;
                }
                Some(r)
            }
        }
    }

    /// Il campo con il fuoco è un segreto mostrato a `•`.
    pub fn masked_focus(&self, v: &View) -> bool {
        matches!(self.focus, Focus::Cell(s, i, Col::Value) if v.list(s).get(i).is_some_and(|v| v.secret) && !self.revealed(s, i))
    }

    /// Scorre il campo con il fuoco quanto serve a tenere il cursore in vista.
    pub fn keep_caret_visible(&mut self, field: Rect, masked: bool, measure: &dyn Fn(&str) -> f32) {
        let view = (field.w - 2.0 * TEXT_PAD).max(1.0);
        match self.focus {
            Focus::None => {}
            Focus::Line => self.line.keep_visible(view, measure),
            Focus::Cell(..) if masked => {
                let mut m = masked_edit(&self.edit);
                m.keep_visible(view, measure);
                self.edit.scroll = m.scroll;
            }
            Focus::Cell(..) => self.edit.keep_visible(view, measure),
        }
    }

    /// Posizione nel testo del campo con il fuoco sotto l'ascissa `x`.
    pub fn caret_under(&self, field: Rect, masked: bool, x: f32, measure: &dyn Fn(&str) -> f32) -> usize {
        let e = if self.focus == Focus::Line { &self.line } else { &self.edit };
        let at = x - field.x - TEXT_PAD + e.scroll;
        if !masked {
            return caret_at(&e.text, at, measure);
        }
        // Un `•` per carattere: si conta in caratteri.
        let dots = "•".repeat(e.text.chars().count());
        let n = caret_at(&dots, at, measure) / '•'.len_utf8();
        e.text.char_indices().nth(n).map_or(e.text.len(), |(b, _)| b)
    }

    /// Impaginazione sotto il pulsante `anchor`, dentro la finestra `bounds` (larghezza, altezza
    /// utile). `measure` misura il testo dei pulsanti.
    pub fn layout(&self, v: &View, anchor: Rect, bounds: (f32, f32), measure: &dyn Fn(&str) -> f32) -> Layout {
        let all = v.entries();
        let empty_state = v.is_empty();
        let table_fixed = if empty_state { ROW_H + EMPTY_H } else { COLS_H };
        let fixed = TITLE_H + PROFILE_H + table_fixed + LINE_H + BTNS_H + if self.msg.is_some() { MSG_H } else { 0.0 } + PAD;
        let top = anchor.y + anchor.h + 2.0;
        let room = (bounds.1 - top - 8.0 - fixed).max(ROW_H * 3.0);
        let max_rows = if empty_state { 0 } else { ((room / ROW_H).floor() as usize).max(3) };
        let shown = if empty_state { 0 } else { all.len().min(max_rows) };
        let scroll = self.scroll.min(all.len().saturating_sub(shown));
        let h = fixed + shown as f32 * ROW_H;
        let x = (anchor.x + anchor.w - W).min(bounds.0 - W - 4.0).max(4.0);
        let rect = Rect::new(x, top, W, h);
        let ix = x + PAD;
        let mut y = top + TITLE_H;
        let profile = Rect::new(ix + 60.0, y + 4.0, 220.0, BTN_H);
        y += PROFILE_H;
        let mut empty = None;
        let mut example = None;
        let rows = if empty_state {
            let header = (Entry::Header(Scope::Common), Rect::new(ix, y, W - 2.0 * PAD, ROW_H));
            y += ROW_H;
            let er = Rect::new(ix, y, W - 2.0 * PAD, EMPTY_H);
            let prefix_w = measure(tr("Esempio:")) + 8.0;
            let ew = measure(tr(EXAMPLE_TEXT)) + 16.0;
            example = Some(Rect::new(er.x + 2.0 + prefix_w, er.y + 34.0, ew, BTN_H));
            empty = Some(er);
            y += EMPTY_H + 6.0;
            vec![header]
        } else {
            y += COLS_H;
            let rows = all[scroll..scroll + shown]
                .iter()
                .enumerate()
                .map(|(i, e)| (*e, Rect::new(ix, y + i as f32 * ROW_H, W - 2.0 * PAD, ROW_H)))
                .collect();
            y += shown as f32 * ROW_H + 6.0;
            rows
        };
        let line = Rect::new(ix + 44.0, y + 4.0, W - 2.0 * PAD - 44.0 - 30.0, BTN_H);
        let apply = Rect::new(line.x + line.w + 4.0, line.y, 26.0, BTN_H);
        y += LINE_H;
        let bw = |s: &str| measure(s) + 20.0;
        let copy = Rect::new(ix, y + 4.0, bw(tr("Copia come riga")), BTN_H);
        let import = Rect::new(copy.x + copy.w + 8.0, copy.y, bw(tr("Importa .env")), BTN_H);
        let restart = (v.outdated > 0).then(|| {
            let label = restart_label(v.outdated);
            let w = bw(&label);
            Rect::new(x + W - PAD - w, copy.y, w, BTN_H)
        });
        let close = Rect::new(x + W - 32.0, top + 4.0, 26.0, 24.0);
        let help = Rect::new(close.x - 28.0, close.y, 26.0, 24.0);
        Layout { rect, rows, max_rows, profile, empty, example, line, apply, copy, import, restart, close, help }
    }

    /// Zona sotto il punto, `None` fuori dal popover.
    pub fn hit(&self, l: &Layout, v: &View, x: f32, y: f32) -> Option<Hit> {
        if !l.rect.contains(x, y) {
            return None;
        }
        let simple = [(l.close, Hit::Close), (l.help, Hit::Help), (l.profile, Hit::Profile), (l.line, Hit::Line), (l.apply, Hit::Apply), (l.copy, Hit::CopyLine), (l.import, Hit::Import)];
        if let Some((_, h)) = simple.iter().find(|(r, _)| r.contains(x, y)) {
            return Some(*h);
        }
        if l.restart.is_some_and(|r| r.contains(x, y)) {
            return Some(Hit::RestartAll);
        }
        if l.example.is_some_and(|r| r.contains(x, y)) {
            return Some(Hit::Example);
        }
        for (e, r) in &l.rows {
            if !r.contains(x, y) {
                continue;
            }
            return Some(match *e {
                Entry::Header(s) if col(*r, REMOVE).contains(x, y) || x >= r.x + r.w - 40.0 => Hit::Add(s),
                Entry::Header(_) => Hit::Inside,
                Entry::Var(s, i) => {
                    let secret = v.list(s).get(i).is_some_and(|v| v.secret);
                    let value = col(*r, VALUE);
                    if secret && value.contains(x, y) && x >= value.x + value.w - EYE_W {
                        Hit::Eye(s, i)
                    } else if value.contains(x, y) {
                        Hit::Cell(s, i, Col::Value)
                    } else if col(*r, NAME).contains(x, y) {
                        Hit::Cell(s, i, Col::Name)
                    } else if col(*r, TARGET).contains(x, y) {
                        Hit::Target(s, i)
                    } else if col(*r, SECRET).contains(x, y) {
                        Hit::Secret(s, i)
                    } else if col(*r, ENABLED).contains(x, y) {
                        Hit::Enabled(s, i)
                    } else if col(*r, REMOVE).contains(x, y) {
                        Hit::Remove(s, i)
                    } else {
                        Hit::Inside
                    }
                }
            });
        }
        Some(Hit::Inside)
    }

    /// Tiene visibile la riga `index` (in [`entries`]) con `max_rows` righe a vista.
    pub fn ensure_visible(&mut self, index: usize, max_rows: usize) {
        if index < self.scroll {
            self.scroll = index;
        } else if index >= self.scroll + max_rows {
            self.scroll = index + 1 - max_rows;
        }
    }

    pub fn revealed(&self, s: Scope, i: usize) -> bool {
        self.reveal.contains(&(s, i))
    }
}

/// Testo del pulsante dei riavvii.
pub fn restart_label(n: usize) -> String {
    fill("Riavvia tutti ({})", &[&n.to_string()])
}

/// Testo di un valore segreto nascosto.
fn dots(n: usize) -> String {
    "•".repeat(n.clamp(4, 12))
}

fn button(d: &mut Draw, t: &Theme, r: Rect, label: &str, hover: bool, accent: bool) {
    let o = widgets::tones(t);
    d.fill_round(r.x, r.y, r.w, r.h, style::RADIUS_CONTROL, hex(if hover { o.hover_raised } else { o.raised }));
    d.outline_round(r.x, r.y, r.w, r.h, style::RADIUS_CONTROL, hex(if accent { t.warn } else { o.border_strong }), 1.0);
    d.ui_text(label, r.x + 10.0, r.y + 3.0, r.w - 10.0, r.h, hex(if accent { t.warn } else { t.fg }));
}

fn checkbox(d: &mut Draw, t: &Theme, cell: Rect, on: bool, enabled: bool) {
    let s = 14.0;
    let (x, y) = (cell.x + (cell.w - s) / 2.0, cell.y + (cell.h - s) / 2.0);
    widgets::checkbox(d, t, x, y, s, on, false, enabled);
}

/// Occhio (mostra/nascondi un segreto); barrato quando il valore è nascosto.
fn eye(d: &mut Draw, t: &Theme, cx: f32, cy: f32, open: bool, hover: bool) {
    let c = hex(if hover { t.fg } else { t.muted });
    d.ellipse(cx, cy, 6.5, 4.0, c, Some(1.2));
    d.ellipse(cx, cy, 1.8, 1.8, c, None);
    if !open {
        d.polyline(&[(cx - 6.0, cy + 5.0), (cx + 6.0, cy - 5.0)], c, Some(1.2));
    }
}

/// Campo di testo con il caret (se ha il fuoco) e lo scorrimento del [`LineEdit`].
fn text_field(d: &mut Draw, t: &Theme, r: Rect, shown: &str, edit: Option<&LineEdit>, fg: u32, placeholder: &str) {
    let o = widgets::tones(t);
    d.fill_round(r.x, r.y, r.w, r.h, style::RADIUS_CONTROL, hex(o.pane));
    d.outline_round(r.x, r.y, r.w, r.h, style::RADIUS_CONTROL, hex(if edit.is_some() { t.accent } else { o.border_strong }), 1.0);
    d.push_clip(r.x + 1.0, r.y, (r.w - 2.0).max(0.0), r.h);
    let scroll = edit.map_or(0.0, |e| e.scroll);
    let tx = r.x + 5.0 - scroll;
    if shown.is_empty() && edit.is_none() && !placeholder.is_empty() {
        d.ui_text(placeholder, r.x + 5.0, r.y + 3.0, r.w - 8.0, r.h, hex(crate::entity::style::secondary(t)));
    }
    if let Some(e) = edit
        && e.has_sel()
    {
        let (a, b) = e.sel();
        let (a, b) = (a.min(shown.len()), b.min(shown.len()));
        if shown.is_char_boundary(a) && shown.is_char_boundary(b) {
            let xa = d.r.ui_text_width(&shown[..a]);
            let xb = d.r.ui_text_width(&shown[..b]);
            d.fill(tx + xa, r.y + 3.0, xb - xa, r.h - 6.0, hex(t.accent).with_alpha(0.35));
        }
    }
    let full = d.r.ui_text_width(shown) + 16.0;
    d.ui_text(shown, tx, r.y + 3.0, full.max(r.w), r.h, hex(fg));
    if let Some(e) = edit {
        let c = e.caret.min(shown.len());
        let cx = if shown.is_char_boundary(c) { d.r.ui_text_width(&shown[..c]) } else { d.r.ui_text_width(shown) };
        if crate::boundary::ui::blink::show(true) { d.fill(tx + cx, r.y + 4.0, 1.0, r.h - 8.0, hex(t.fg)); }
    }
    d.pop_clip();
}

/// Testo mostrato al posto di `text` quando è un segreto nascosto: un `•` per carattere, così il
/// caret del [`LineEdit`] (in byte) va riportato con [`masked_edit`].
fn masked(text: &str) -> String {
    "•".repeat(text.chars().count())
}

/// Il [`LineEdit`] riportato sul testo mascherato (posizioni in byte dei `•`).
fn masked_edit(e: &LineEdit) -> LineEdit {
    let conv = |p: usize| e.text[..p.min(e.text.len())].chars().count() * '•'.len_utf8();
    let mut m = LineEdit::new(&masked(&e.text), false);
    m.caret = conv(e.caret);
    m.anchor = conv(e.anchor);
    m.scroll = e.scroll;
    m
}

pub fn draw(d: &mut Draw, t: &Theme, p: &Popover, v: &View, l: &Layout) {
    let r = l.rect;
    let o = widgets::tones(t);
    // Popover: raggio 6, `raised` con bordo `borderStrong`, ombra dei popup (#101).
    widgets::surface(d, t, r, style::Surface::Popup);
    let ix = r.x + PAD;
    let hover = p.hover;
    // Titolo e ✕.
    d.ui_text(tr("Variabili d'ambiente degli agenti"), ix, r.y + 8.0, W - 60.0, 20.0, hex(t.fg));
    widgets::icon_button(d, t, l.help, glyph::HELP, Size::Column, Zone::Raised, hover == Some(Hit::Help), hex(if hover == Some(Hit::Help) { t.fg } else { t.muted }));
    widgets::close_glyph(d, t, l.close, Zone::Raised, hover == Some(Hit::Close));
    // Profilo.
    d.ui_text(tr("Profilo"), ix, l.profile.y + 3.0, 60.0, 20.0, hex(crate::entity::style::secondary(t)));
    let pr = l.profile;
    widgets::field_box(d, t, pr, widgets::FieldLook { hover: hover == Some(Hit::Profile), ..Default::default() });
    let pname = v.profile.unwrap_or(tr("nessuno (solo comuni)"));
    d.push_clip(pr.x, pr.y, pr.w - 20.0, pr.h);
    d.ui_text(pname, pr.x + 8.0, pr.y + 3.0, pr.w - 28.0, pr.h, hex(if v.profile.is_some() { t.fg } else { crate::entity::style::secondary(t) }));
    d.pop_clip();
    widgets::chevron(d, style::drop_zone(pr), hex(t.muted));
    // Intestazioni delle colonne (nello stato vuoto c'è il riquadro con l'esempio).
    if l.empty.is_none() {
        let hy = r.y + TITLE_H + PROFILE_H;
        for (label, c) in [("NOME", NAME), ("VALORE", VALUE), ("AGENTE", TARGET), ("SEGRETO", SECRET), ("ATTIVA", ENABLED)] {
            widgets::section_label(d, label, ix + c.0 + 2.0, hy + 4.0, c.1 + 10.0, COLS_H, hex(style::secondary(t)));
        }
        d.fill(ix, hy + COLS_H - 1.0, W - 2.0 * PAD, 1.0, hex(o.border));
    }
    if let Some(er) = l.empty {
        d.ui_text(tr("Variabili passate solo agli agenti, non alle shell."), er.x + 2.0, er.y + 8.0, er.w - 4.0, 20.0, hex(t.fg));
        if let Some(ex) = l.example {
            let over = hover == Some(Hit::Example);
            d.ui_text(tr("Esempio:"), er.x + 2.0, ex.y + 3.0, er.w, 20.0, hex(crate::entity::style::secondary(t)));
            d.fill_round(ex.x, ex.y, ex.w, ex.h, crate::entity::style::RADIUS_CONTROL, hex(if over { o.hover_raised } else { o.pane }));
            d.outline_round(ex.x, ex.y, ex.w, ex.h, crate::entity::style::RADIUS_CONTROL, hex(if over { t.accent } else { o.border_strong }), 1.0);
            d.ui_text(tr(EXAMPLE_TEXT), ex.x + 8.0, ex.y + 3.0, ex.w - 16.0, 20.0, hex(if over { t.fg } else { t.accent }));
        }
    }
    // Righe.
    for (e, row) in &l.rows {
        match *e {
            Entry::Header(s) => {
                let label = match (s, v.profile) {
                    (Scope::Common, _) => tr("COMUNI (tutti i profili)").to_string(),
                    (Scope::Profile, Some(n)) => fill("PROFILO «{}»", &[n]),
                    (Scope::Profile, None) => String::new(),
                };
                d.text_as(&label, row.x + 2.0, row.y + 6.0, W - 80.0, ROW_H, hex(t.accent), style::FONT_SMALL, true);
                if v.list(s).is_empty() {
                    let lw = d.r.ui_text_width_as(&label, style::FONT_SMALL, true);
                    d.ui_text(tr("vuoto: «+» per aggiungere"), row.x + lw + 14.0, row.y + 5.0, 300.0, ROW_H, hex(crate::entity::style::secondary(t)));
                }
                let over = hover == Some(Hit::Add(s));
                let a = col(*row, REMOVE);
                let a = Rect::new(a.x - 2.0, a.y, a.w + 4.0, a.h);
                widgets::icon_button(d, t, a, glyph::ADD, Size::Column, Zone::Raised, over, hex(if over { t.fg } else { t.accent }));
            }
            Entry::Var(s, i) => {
                let Some(var) = v.list(s).get(i) else { continue };
                let dim = !var.enabled || var.broken;
                let fg = if dim { t.muted } else { t.fg };
                // Nome (rosso se non valido o doppio).
                let focus_name = p.focus == Focus::Cell(s, i, Col::Name);
                let name_fg = if v.bad_name(s, var) { t.err } else { fg };
                text_field(d, t, col(*row, NAME), &var.name, focus_name.then_some(&p.edit), name_fg, tr("NOME"));
                // Valore (nascosto se segreto, con l'occhio).
                let vr = col(*row, VALUE);
                let focus_value = p.focus == Focus::Cell(s, i, Col::Value);
                let hidden = var.secret && !p.revealed(s, i);
                let field = if var.secret { Rect::new(vr.x, vr.y, vr.w - EYE_W, vr.h) } else { vr };
                if var.broken {
                    text_field(d, t, field, "", focus_value.then_some(&p.edit), t.err, tr("non decifrabile: reinserisci"));
                } else if hidden && focus_value {
                    let m = masked_edit(&p.edit);
                    text_field(d, t, field, &m.text, Some(&m), fg, "");
                } else if hidden {
                    text_field(d, t, field, &if var.value.is_empty() { String::new() } else { dots(var.value.chars().count()) }, None, fg, tr("valore"));
                } else {
                    text_field(d, t, field, &var.value, focus_value.then_some(&p.edit), fg, tr("valore"));
                }
                if var.secret {
                    eye(d, t, vr.x + vr.w - EYE_W / 2.0, vr.y + vr.h / 2.0, !hidden, hover == Some(Hit::Eye(s, i)));
                }
                // Agente.
                let tg = col(*row, TARGET);
                if hover == Some(Hit::Target(s, i)) {
                    d.fill_round(tg.x, tg.y, tg.w, tg.h, style::RADIUS_CONTROL, hex(o.hover_raised));
                }
                d.ui_text(tr(var.target.label()), tg.x + 2.0, tg.y + 3.0, tg.w - 6.0, tg.h, hex(if var.target == crate::entity::agent_env::Target::All { crate::entity::style::secondary(t) } else { t.accent }));
                checkbox(d, t, col(*row, SECRET), var.secret, true);
                checkbox(d, t, col(*row, ENABLED), var.enabled, !var.broken);
                let x = col(*row, REMOVE);
                let over = hover == Some(Hit::Remove(s, i));
                widgets::close_glyph(d, t, Rect::new(x.x, row.y, x.w, ROW_H), Zone::Raised, over);
            }
        }
    }
    // Barra di scorrimento se le righe non stanno.
    let total = v.entries().len();
    if total > l.rows.len() && !l.rows.is_empty() {
        let top = l.rows[0].1.y;
        let h = l.rows.len() as f32 * ROW_H;
        let th = (h * l.rows.len() as f32 / total as f32).max(12.0);
        let ty = top + (h - th) * (p.scroll as f32 / (total - l.rows.len()) as f32).min(1.0);
        widgets::thin_thumb(d, t, r.x + r.w, ty, th);
    }
    // Riga stile IntelliJ.
    let sep = l.line.y - 10.0;
    d.fill(ix, sep, W - 2.0 * PAD, 1.0, hex(o.border));
    d.ui_text(tr("Riga"), ix, l.line.y + 3.0, 44.0, 20.0, hex(crate::entity::style::secondary(t)));
    let focus_line = p.focus == Focus::Line;
    text_field(d, t, l.line, &p.line.text, focus_line.then_some(&p.line), t.fg, tr("NOME=valore;ALTRO=valore  (Invio per dividere in righe)"));
    button(d, t, l.apply, "↵", hover == Some(Hit::Apply), false);
    // Pulsanti.
    button(d, t, l.copy, tr("Copia come riga"), hover == Some(Hit::CopyLine), false);
    button(d, t, l.import, tr("Importa .env"), hover == Some(Hit::Import), false);
    if let Some(rr) = l.restart {
        button(d, t, rr, &restart_label(v.outdated), hover == Some(Hit::RestartAll), true);
    }
    // Esito dell'ultima azione.
    if let Some((text, err)) = &p.msg {
        d.push_clip(ix, l.copy.y + BTN_H + 4.0, W - 2.0 * PAD, MSG_H);
        d.ui_text(text, ix, l.copy.y + BTN_H + 5.0, W - 2.0 * PAD, MSG_H, hex(if *err { t.err } else { crate::entity::style::secondary(t) }));
        d.pop_clip();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::agent_env::EnvVar;

    fn view<'a>(common: &'a [EnvVar], prof: Option<&'a [EnvVar]>) -> View<'a> {
        View { profile: prof.map(|_| "dev"), common, profile_vars: prof, dup_common: &[], dup_profile: &[], outdated: 2 }
    }

    #[test]
    fn entries_with_and_without_profile() {
        assert_eq!(entries(1, None), vec![Entry::Header(Scope::Common), Entry::Var(Scope::Common, 0)]);
        assert_eq!(
            entries(0, Some(1)),
            vec![Entry::Header(Scope::Common), Entry::Header(Scope::Profile), Entry::Var(Scope::Profile, 0)]
        );
    }

    #[test]
    fn layout_and_hits() {
        let common = vec![EnvVar::new("A", "1"), EnvVar { secret: true, ..EnvVar::new("S", "pw") }];
        let v = view(&common, None);
        let p = Popover { open: true, ..Popover::default() };
        let anchor = Rect::new(900.0, 4.0, 60.0, 24.0);
        let l = p.layout(&v, anchor, (1200.0, 800.0), &|s| s.len() as f32 * 7.0);
        assert!(l.rect.x + l.rect.w <= 1200.0 && l.rect.y > anchor.y + anchor.h);
        assert_eq!(l.rows.len(), 3);
        let row = l.rows[1].1;
        let name = cell_rect(row, Col::Name);
        assert_eq!(p.hit(&l, &v, name.x + 5.0, name.y + 5.0), Some(Hit::Cell(Scope::Common, 0, Col::Name)));
        let secret_row = l.rows[2].1;
        let val = cell_rect(secret_row, Col::Value);
        assert_eq!(p.hit(&l, &v, val.x + val.w - 5.0, val.y + 5.0), Some(Hit::Eye(Scope::Common, 1)));
        assert_eq!(p.hit(&l, &v, val.x + 5.0, val.y + 5.0), Some(Hit::Cell(Scope::Common, 1, Col::Value)));
        let head = l.rows[0].1;
        assert_eq!(p.hit(&l, &v, head.x + head.w - 8.0, head.y + 5.0), Some(Hit::Add(Scope::Common)));
        assert!(l.restart.is_some());
        assert_eq!(p.hit(&l, &v, 1.0, 1.0), None);
        // Stato vuoto: messaggio, esempio cliccabile e campo riga sempre raggiungibile.
        let empty = view(&[], None);
        assert!(empty.is_empty());
        let l = p.layout(&empty, anchor, (1200.0, 800.0), &|s| s.len() as f32 * 7.0);
        assert!(l.empty.is_some());
        assert_eq!(l.rows.len(), 1);
        assert_eq!(l.rows[0].0, Entry::Header(Scope::Common));
        let header = l.rows[0].1;
        assert_eq!(p.hit(&l, &empty, header.x + header.w - 8.0, header.y + 5.0), Some(Hit::Add(Scope::Common)));
        let ex = l.example.expect("esempio cliccabile");
        assert_eq!(p.hit(&l, &empty, ex.x + 2.0, ex.y + 2.0), Some(Hit::Example));
        assert_eq!(p.hit(&l, &empty, l.line.x + 2.0, l.line.y + 2.0), Some(Hit::Line));
        assert!(Hit::Example.clickable());
        assert_eq!(EXAMPLE_LINE, "ANTHROPIC_MODEL=");
        // Finestra bassa: la tabella scorre.
        let many: Vec<EnvVar> = (0..40).map(|i| EnvVar::new(&format!("V{i}"), "x")).collect();
        let v = view(&many, None);
        let l = p.layout(&v, anchor, (1200.0, 500.0), &|s| s.len() as f32 * 7.0);
        assert!(l.rows.len() < 41 && l.rows.len() == l.max_rows);
        assert!(l.rect.y + l.rect.h <= 500.0);
    }

    #[test]
    fn long_values_scroll_with_the_caret() {
        let m = |s: &str| s.chars().count() as f32 * 7.0;
        let long = "x".repeat(100);
        let vars = vec![EnvVar::new("A", &long)];
        let v = view(&vars, None);
        let mut p = Popover { open: true, focus: Focus::Cell(Scope::Common, 0, Col::Value), edit: LineEdit::new(&long, false), ..Popover::default() };
        let l = p.layout(&v, Rect::new(900.0, 4.0, 60.0, 24.0), (1200.0, 800.0), &m);
        let r = p.field_rect(&l, &v).unwrap();
        p.keep_caret_visible(r, false, &m);
        assert_eq!(p.edit.scroll, 700.0 - (r.w - 2.0 * TEXT_PAD), "in fondo si vede la coda");
        assert_eq!(p.caret_under(r, false, r.x + r.w - TEXT_PAD, &m), 100);
        p.edit.move_to(0, false);
        p.keep_caret_visible(r, false, &m);
        assert_eq!(p.edit.scroll, 0.0);
        assert_eq!(p.caret_under(r, false, r.x + TEXT_PAD + 14.0, &m), 2);
        assert_eq!(p.caret_under(r, true, r.x + TEXT_PAD + 14.0, &m), 2);
    }

    #[test]
    fn scroll_follows_focus_and_masking_keeps_caret() {
        let mut p = Popover::default();
        p.ensure_visible(10, 4);
        assert_eq!(p.scroll, 7);
        p.ensure_visible(2, 4);
        assert_eq!(p.scroll, 2);
        let mut e = LineEdit::new("pàss", false);
        e.caret = 3; // dopo «pà»
        let m = masked_edit(&e);
        assert_eq!(m.text.chars().count(), 4);
        assert_eq!(&m.text[..m.caret], "••");
    }
}
