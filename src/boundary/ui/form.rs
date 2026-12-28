//! Modulo a campi riusabile, disegnato dall'app nei colori del tema: lo usano gli editor delle
//! connessioni SSH e SQL del pannello impostazioni (src/control/app/conn_editor.rs).
//!
//! ```text
//!  Produzione                                   ← titolo e riassunto
//!  [Prova connessione] [Apri nel terminale] [Elimina]
//!  ✓ connessione riuscita                [Copia]
//!  GENERALE ──────────────────────────────────────
//!  Nome            [ produzione            ]
//!                    es. db-produzione
//!  Gruppo          [ Clienti             ▾ ]
//!  Porta           [ 5433                  ]
//!                    porta non valida (1-65535)   ← validazione in linea
//!  File chiave     [ ~/.ssh/id_ed25519   ▾ ] [Sfoglia…]
//! ```
//!
//! Il modulo è descritto a ogni evento da una lista di [`Item`] costruita dal chiamante (così i
//! campi che compaiono solo quando servono seguono subito i dati); lo stato che deve
//! sopravvivere fra un evento e l'altro (fuoco, campo in modifica, scorrimento, hover) sta in
//! [`FormState`]. Le modifiche si confermano con una funzione `apply(id, testo)` del chiamante,
//! che può rifiutarle con un messaggio mostrato sotto il campo. Interruttori e scelte usano la
//! stessa funzione (valori `"1"`/`"0"` e codici delle scelte).
//!
//! La logica (modifica del testo, fuoco, validazione, impaginazione) è pura e provata dai test;
//! il disegno è in [`draw`].

use std::collections::BTreeMap;

use crate::boundary::platform::clipboard;
use crate::boundary::platform::gfx::{Draw, Font, hex};
use super::scrollbar::{Bar, Hit};
use crate::entity::i18n::tr;
use super::widgets::{self, FieldLook};
use crate::entity::layout::Rect;
use crate::entity::style;
use crate::entity::style::glyph;
use crate::entity::theme::Theme;

/// Identificatore di un campo o di un pulsante, scelto dal chiamante.
pub type Id = u32;
/// Il pulsante «Sfoglia…» di un campo ha l'id del campo più `BROWSE`.
pub const BROWSE: Id = 0x10_0000;

/// Validazione del testo in modifica: `Some(messaggio)` se non è accettabile.
pub type Check = fn(&str) -> Option<&'static str>;

// Codici dei tasti (src/entity/keys.rs usa gli stessi valori di Windows).
const VK_BACK: u16 = 0x08;
const VK_TAB: u16 = 0x09;
const VK_RETURN: u16 = 0x0D;
const VK_ESCAPE: u16 = 0x1B;
const VK_SPACE: u16 = 0x20;
const VK_END: u16 = 0x23;
const VK_HOME: u16 = 0x24;
const VK_LEFT: u16 = 0x25;
const VK_UP: u16 = 0x26;
const VK_RIGHT: u16 = 0x27;
const VK_DOWN: u16 = 0x28;
const VK_DELETE: u16 = 0x2E;
const VK_F2: u16 = 0x71;
const VK_F4: u16 = 0x73;

/// Il tasto produce un carattere (arriva poi come `WM_CHAR`).
pub fn printable(vk: u16) -> bool {
    matches!(vk, 0x20 | 0x30..=0x5A | 0x60..=0x6F | 0xBA..=0xE2)
}

// ---------- campo di testo a una riga ----------

/// Testo a una riga in modifica: caret e ancora della selezione in byte.
#[derive(Clone, Debug, Default)]
pub struct LineEdit {
    pub text: String,
    pub caret: usize,
    pub anchor: usize,
    /// Scorrimento orizzontale in DIP (il caret resta visibile).
    pub scroll: f32,
    /// Stati precedenti per `Ctrl+Z`.
    history: Vec<(String, usize)>,
}

/// Esito di un tasto su un [`LineEdit`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditKey {
    /// Gestito (il testo o il caret possono essere cambiati).
    Done,
    /// Il tasto scrive un carattere: arriverà con [`LineEdit::char`].
    Char,
    /// Non è un tasto del campo.
    Ignored,
}

impl LineEdit {
    /// Campo con `text`, tutto selezionato (si scrive sopra) se `select_all`.
    pub fn new(text: &str, select_all: bool) -> Self {
        let n = text.len();
        LineEdit { text: text.to_string(), caret: n, anchor: if select_all { 0 } else { n }, scroll: 0.0, history: Vec::new() }
    }

    pub fn sel(&self) -> (usize, usize) {
        (self.caret.min(self.anchor), self.caret.max(self.anchor))
    }

    pub fn has_sel(&self) -> bool {
        self.caret != self.anchor
    }

    fn snapshot(&mut self) {
        if self.history.last().is_none_or(|(t, _)| *t != self.text) {
            self.history.push((self.text.clone(), self.caret));
        }
    }

    /// Sostituisce la selezione con `s` (senza a capo).
    pub fn insert(&mut self, s: &str) {
        let s: String = s.chars().filter(|c| *c != '\n' && *c != '\r').collect();
        self.insert_raw(&s);
    }

    /// Sostituisce la selezione con `s` così com'è, a capo compresi (campi su più righe, come la
    /// ricerca di uno snippet nel doppio `Shift`).
    pub fn insert_raw(&mut self, s: &str) {
        self.snapshot();
        let (a, b) = self.sel();
        self.text.replace_range(a..b, s);
        self.caret = a + s.len();
        self.anchor = self.caret;
    }

    /// Carattere scritto (i caratteri di controllo si ignorano).
    pub fn char(&mut self, c: char) -> bool {
        if c.is_control() {
            return false;
        }
        self.insert(c.encode_utf8(&mut [0; 4]));
        true
    }

    pub fn select_all(&mut self) {
        self.anchor = 0;
        self.caret = self.text.len();
    }

    /// Posizione a sinistra di `p` (di un carattere o di una parola).
    pub fn left(&self, p: usize, word: bool) -> usize {
        let t = &self.text[..p];
        if !word {
            return t.char_indices().next_back().map_or(0, |(i, _)| i);
        }
        let trimmed = t.trim_end_matches(|c: char| !c.is_alphanumeric());
        trimmed.rfind(|c: char| !c.is_alphanumeric()).map_or(0, |i| i + trimmed[i..].chars().next().map_or(1, char::len_utf8))
    }

    /// Posizione a destra di `p` (di un carattere o di una parola).
    pub fn right(&self, p: usize, word: bool) -> usize {
        let t = &self.text[p..];
        if !word {
            return p + t.chars().next().map_or(0, char::len_utf8);
        }
        let skip = t.len() - t.trim_start_matches(|c: char| !c.is_alphanumeric()).len();
        let rest = &t[skip..];
        p + skip + rest.find(|c: char| !c.is_alphanumeric()).unwrap_or(rest.len())
    }

    /// Seleziona la parola attorno a `p` (doppio click).
    pub fn select_word(&mut self, p: usize) {
        let p = p.min(self.text.len());
        let is_w = |c: char| c.is_alphanumeric() || c == '_' || c == '-' || c == '.';
        let a = self.text[..p].char_indices().rev().take_while(|(_, c)| is_w(*c)).last().map_or(p, |(i, _)| i);
        let b = p + self.text[p..].char_indices().take_while(|(_, c)| is_w(*c)).last().map_or(0, |(i, c)| i + c.len_utf8());
        self.anchor = a;
        self.caret = b;
    }

    /// Sposta il caret in `p` (estende la selezione con `extend`).
    pub fn move_to(&mut self, p: usize, extend: bool) {
        self.caret = p.min(self.text.len());
        if !extend {
            self.anchor = self.caret;
        }
    }

    /// Tasti di modifica: frecce, Home/Fine, Backspace/Canc, `Ctrl+A/C/X/V/Z`, `Ctrl+Ins` e
    /// `Maiusc+Ins`. `ctrl` è il Ctrl di una scorciatoia (non quello di AltGr).
    pub fn key(&mut self, vk: u16, ctrl: bool, shift: bool) -> EditKey {
        match vk {
            VK_LEFT => {
                let p = if self.has_sel() && !shift && !ctrl { self.sel().0 } else { self.left(self.caret, ctrl) };
                self.move_to(p, shift);
            }
            VK_RIGHT => {
                let p = if self.has_sel() && !shift && !ctrl { self.sel().1 } else { self.right(self.caret, ctrl) };
                self.move_to(p, shift);
            }
            VK_HOME => self.move_to(0, shift),
            VK_END => self.move_to(self.text.len(), shift),
            VK_BACK => {
                if !self.has_sel() {
                    self.anchor = self.left(self.caret, ctrl);
                }
                self.insert("");
            }
            VK_DELETE => {
                if !self.has_sel() {
                    self.anchor = self.right(self.caret, ctrl);
                }
                self.insert("");
            }
            0x41 if ctrl => self.select_all(),
            // Ctrl+C / Ctrl+X / Ctrl+Ins: copia (e taglia) la selezione.
            0x43 | 0x58 | 0x2D if ctrl => {
                let (a, b) = self.sel();
                if a < b {
                    clipboard::set_text(&self.text[a..b]);
                    if vk == 0x58 {
                        self.insert("");
                    }
                }
            }
            // Ctrl+V / Maiusc+Ins: incolla sulla riga, senza a capo finali.
            0x56 | 0x2D if ctrl || shift => {
                if let Some(t) = clipboard::get_text() {
                    self.insert(t.trim_end_matches(['\r', '\n']));
                }
            }
            0x5A if ctrl => {
                if let Some((t, c)) = self.history.pop() {
                    self.text = t;
                    self.move_to(c, false);
                }
            }
            _ if ctrl => return EditKey::Ignored,
            _ if printable(vk) => return EditKey::Char,
            _ => return EditKey::Ignored,
        }
        EditKey::Done
    }

    /// Tiene il caret dentro la larghezza visibile `view` (DIP).
    pub fn keep_visible(&mut self, view: f32, measure: &dyn Fn(&str) -> f32) {
        let cx = measure(&self.text[..self.caret]);
        if cx - self.scroll > view {
            self.scroll = cx - view;
        } else if cx < self.scroll {
            self.scroll = cx;
        }
        let full = measure(&self.text);
        self.scroll = self.scroll.min((full - view).max(0.0)).max(0.0);
    }
}

/// Posizione nel testo più vicina all'ascissa `x` (relativa all'inizio del testo).
pub fn caret_at(text: &str, x: f32, measure: &dyn Fn(&str) -> f32) -> usize {
    if x <= 0.0 {
        return 0;
    }
    let mut prev = (0usize, 0.0f32);
    for (i, c) in text.char_indices() {
        let end = i + c.len_utf8();
        let w = measure(&text[..end]);
        if w >= x {
            return if x - prev.1 < w - x { prev.0 } else { end };
        }
        prev = (end, w);
    }
    text.len()
}

// ---------- descrizione del modulo ----------

/// Come si modifica un campo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Testo libero.
    Text,
    /// Testo libero con ▾ per scegliere fra valori proposti.
    Combo,
    /// Solo scelta da menu (▾); ←→ cambia valore. `value` è il codice, `display` l'etichetta.
    Choice,
    /// Interruttore (valore `"1"` o `"0"`).
    Toggle,
    /// Percorso di un file: testo con «Sfoglia…» e, con `drop`, ▾ con i file proposti.
    Path { drop: bool },
}

impl Kind {
    pub fn editable(self) -> bool {
        matches!(self, Kind::Text | Kind::Combo | Kind::Path { .. })
    }

    pub fn has_drop(self) -> bool {
        matches!(self, Kind::Combo | Kind::Choice | Kind::Path { drop: true })
    }
}

/// Campo con etichetta.
#[derive(Clone, Debug)]
pub struct Field {
    pub id: Id,
    pub label: String,
    pub kind: Kind,
    /// Valore da modificare (testo, codice della scelta, `"1"`/`"0"`).
    pub value: String,
    /// Testo mostrato al posto del valore (etichetta della scelta).
    pub display: Option<String>,
    /// Testo attenuato nel campo vuoto.
    pub placeholder: String,
    /// Riga d'aiuto sotto il campo (es. un esempio).
    pub help: String,
    /// Avviso sul valore salvato (non blocca), mostrato sotto il campo.
    pub warn: Option<String>,
    /// Validazione del testo in modifica (blocca la conferma).
    pub check: Option<Check>,
    /// Quadratino colorato accanto al valore (`0xrrggbb`).
    pub swatch: Option<u32>,
}

impl Field {
    pub fn new(id: Id, label: &str, kind: Kind, value: &str) -> Self {
        Field {
            id,
            label: label.to_string(),
            kind,
            value: value.to_string(),
            display: None,
            placeholder: String::new(),
            help: String::new(),
            warn: None,
            check: None,
            swatch: None,
        }
    }

    pub fn text(id: Id, label: &str, value: &str) -> Self {
        Self::new(id, label, Kind::Text, value)
    }

    pub fn toggle(id: Id, label: &str, on: bool) -> Self {
        Self::new(id, label, Kind::Toggle, if on { "1" } else { "0" })
    }

    pub fn placeholder(mut self, s: impl Into<String>) -> Self {
        self.placeholder = s.into();
        self
    }

    pub fn help(mut self, s: impl Into<String>) -> Self {
        self.help = s.into();
        self
    }

    pub fn warn(mut self, w: Option<String>) -> Self {
        self.warn = w;
        self
    }

    pub fn check(mut self, c: Check) -> Self {
        self.check = Some(c);
        self
    }

    pub fn display(mut self, s: impl Into<String>) -> Self {
        self.display = Some(s.into());
        self
    }

    pub fn swatch(mut self, c: Option<u32>) -> Self {
        self.swatch = c;
        self
    }

    /// Spazio sotto il campo per aiuto, avviso o errore di validazione.
    fn has_sub(&self) -> bool {
        !self.help.is_empty() || self.warn.is_some() || self.check.is_some()
    }

    pub fn on(&self) -> bool {
        self.value == "1"
    }
}

/// Aspetto e disegno dei pulsanti: comuni a tutti i pannelli (src/boundary/ui/widgets.rs).
pub use super::widgets::{Style, draw_button};

#[derive(Clone, Debug)]
pub struct Button {
    pub id: Id,
    pub label: String,
    pub style: Style,
    pub enabled: bool,
}

impl Button {
    pub fn new(id: Id, label: &str, style: Style) -> Self {
        Button { id, label: label.to_string(), style, enabled: true }
    }

    pub fn enabled(mut self, on: bool) -> Self {
        self.enabled = on;
        self
    }
}

/// Tono di una nota (esito di una prova, stato della password).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Muted,
    Ok,
    Err,
    Busy,
}

/// Titolo di una sezione del modulo. Con `open: Some(_)` è ripiegabile (▾ aperta, ▸ chiusa).
#[derive(Clone, Debug)]
pub struct Section {
    pub title: String,
    /// `None`: sempre aperta; `Some(open)`: ripiegabile, con lo stato aperto/chiuso mostrato.
    pub open: Option<bool>,
    /// Chiave dello stato aperto/chiuso (se vuota vale il titolo).
    pub key: String,
}

impl From<&str> for Section {
    fn from(s: &str) -> Self {
        Section { title: s.to_string(), open: None, key: String::new() }
    }
}

impl From<String> for Section {
    fn from(s: String) -> Self {
        Section { title: s, open: None, key: String::new() }
    }
}

impl Section {
    /// Sezione ripiegabile con il suo stato e la chiave con cui si ricorda.
    pub fn collapsible(key: impl Into<String>, title: impl Into<String>, open: bool) -> Self {
        Section { title: title.into(), open: Some(open), key: key.into() }
    }

    pub fn collapsible_section(&self) -> bool {
        self.open.is_some()
    }

    pub fn is_open(&self) -> bool {
        self.open.unwrap_or(true)
    }

    pub fn key(&self) -> &str {
        if self.key.is_empty() { &self.title } else { &self.key }
    }
}

/// Elemento del modulo, dall'alto in basso.
#[derive(Clone, Debug)]
pub enum Item {
    /// Titolo (nome della connessione) con il riassunto sotto.
    Title { text: String, sub: String, swatch: Option<u32> },
    /// Icona «?» (guida) in alto a destra nel titolo che la precede; il click dà `Act::Button(id)`.
    /// Non ha altezza propria.
    Help { id: Id },
    /// Titolo di una sezione (Generale, Server, …), anche ripiegabile.
    Section(Section),
    Field(Field),
    /// Riga di pulsanti.
    Buttons(Vec<Button>),
    /// Testo su più righe, con un pulsante «Copia» se `copy`.
    Note { text: String, tone: Tone, copy: Option<Id> },
    /// Anteprima da leggere (riga di comando, stringa di connessione) con «Copia».
    Preview { label: String, text: String, copy: Id },
}

/// Elementi nascosti perché dentro una sezione ripiegabile chiusa.
fn hidden_flags(items: &[Item]) -> Vec<bool> {
    let mut out = Vec::with_capacity(items.len());
    let mut hidden = false;
    for it in items {
        if let Item::Section(sec) = it {
            hidden = sec.collapsible_section() && !sec.is_open();
        }
        out.push(hidden && !matches!(it, Item::Section(_)));
    }
    out
}

/// Fermate del fuoco (Tab) in ordine: campi, «Sfoglia…», pulsanti, «Copia».
pub fn stops(items: &[Item]) -> Vec<Id> {
    let hidden = hidden_flags(items);
    let mut v = Vec::new();
    for (i, it) in items.iter().enumerate() {
        if hidden[i] {
            continue;
        }
        match it {
            Item::Field(f) => {
                v.push(f.id);
                if matches!(f.kind, Kind::Path { .. }) {
                    v.push(f.id + BROWSE);
                }
            }
            Item::Buttons(bs) => v.extend(bs.iter().filter(|b| b.enabled).map(|b| b.id)),
            Item::Note { copy: Some(c), .. } => v.push(*c),
            Item::Preview { copy, .. } => v.push(*copy),
            _ => {}
        }
    }
    v
}

pub fn field(items: &[Item], id: Id) -> Option<&Field> {
    let hidden = hidden_flags(items);
    items.iter().enumerate().find_map(|(i, it)| match it {
        Item::Field(f) if !hidden[i] && f.id == id => Some(f),
        _ => None,
    })
}

/// Il pulsante `id` è acceso: i pulsanti spenti non hanno hover né manina.
pub fn button_enabled(items: &[Item], id: Id) -> bool {
    items.iter().any(|it| match it {
        Item::Buttons(bs) => bs.iter().any(|b| b.id == id && b.enabled),
        Item::Field(f) => id == f.id + BROWSE,
        Item::Note { copy: Some(c), .. } => *c == id,
        Item::Preview { copy, .. } => *copy == id,
        Item::Help { id: h } => *h == id,
        _ => false,
    })
}

// ---------- validazioni comuni ----------

/// Porta: vuoto (predefinita) o 1-65535.
pub fn check_port(v: &str) -> Option<&'static str> {
    let v = v.trim();
    if v.is_empty() || v.parse::<u16>().is_ok_and(|p| p > 0) { None } else { Some("porta non valida: un numero da 1 a 65535") }
}

/// Testo obbligatorio.
pub fn check_required(v: &str) -> Option<&'static str> {
    if v.trim().is_empty() { Some("campo obbligatorio") } else { None }
}

/// Numero intero non negativo.
pub fn check_number(v: &str) -> Option<&'static str> {
    if v.trim().parse::<u32>().is_ok() { None } else { Some("serve un numero intero") }
}

/// Colore `#rrggbb` o vuoto.
pub fn check_color(v: &str) -> Option<&'static str> {
    if parse_color(v).is_some() || v.trim().is_empty() { None } else { Some("colore non valido: scrivilo come #rrggbb (es. #c0392b)") }
}

/// `#rrggbb` → `0xrrggbb`.
pub fn parse_color(v: &str) -> Option<u32> {
    let v = v.trim();
    let h = v.strip_prefix('#')?;
    if h.len() != 6 || !h.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    u32::from_str_radix(h, 16).ok()
}

// ---------- impaginazione ----------

/// Parte cliccabile di un elemento.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// Riquadro del valore di un campo (testo, scelta, interruttore).
    Input(Id),
    /// ▾ di un campo con valori proposti.
    Drop(Id),
    /// Pulsante, «Sfoglia…» o «Copia».
    Button(Id),
    /// Titolo di una sezione ripiegabile (indice in `items`): il click la apre o la chiude.
    Section(usize),
}

// Misure dello stile condiviso (src/entity/style.rs): campi e pulsanti da 28, titolo da 48,
// contenuto rientrato di 24.
pub const INPUT_H: f32 = style::INPUT_H;
const SUB_H: f32 = 20.0;
const GAP: f32 = style::SP_12;
const SECTION_H: f32 = 40.0;
const BTN_H: f32 = style::BUTTON_H;
const LINE_H: f32 = 19.0;
/// Titolo e riassunto, con 16 DIP prima della prima riga.
const TITLE_H: f32 = 60.0;
/// Lato dell'icona «?» del titolo.
const HELP_W: f32 = 24.0;
const DROP_W: f32 = style::DROP_W;
const PAD: f32 = style::PANEL_PAD_CONTENT;

/// Geometria del modulo nell'area `view`, già spostata dello scorrimento.
#[derive(Clone, Debug, Default)]
pub struct Layout {
    pub view: Rect,
    /// Riquadro di ogni elemento (stesso indice di `items`).
    pub rows: Vec<Rect>,
    pub parts: Vec<(Part, Rect)>,
    /// Righe già spezzate di etichette dei campi, note e anteprime (stesso indice di `items`).
    pub lines: Vec<Vec<String>>,
    /// Ascissa dei riquadri dei campi.
    pub input_x: f32,
    pub content_h: f32,
}

impl Layout {
    pub fn hit(&self, x: f32, y: f32) -> Option<Part> {
        if !self.view.contains(x, y) {
            return None;
        }
        // Il ▾ sta dentro il riquadro del campo: vince la parte più piccola, cioè l'ultima.
        self.parts.iter().rev().find(|(_, r)| r.contains(x, y)).map(|(p, _)| *p)
    }

    pub fn rect(&self, p: Part) -> Option<Rect> {
        self.parts.iter().find(|(q, _)| *q == p).map(|(_, r)| *r)
    }

    /// Riquadro della fermata `id` (campo o pulsante).
    pub fn stop_rect(&self, id: Id) -> Option<Rect> {
        self.rect(Part::Input(id)).or_else(|| self.rect(Part::Button(id)))
    }

    pub fn max_scroll(&self) -> f32 {
        (self.content_h - self.view.h).max(0.0)
    }

    /// Scrollbar verticale del modulo (se il contenuto eccede l'area).
    pub fn bar(&self, scroll: f32) -> Option<Bar> {
        Bar::new(true, Rect::new(self.view.x + self.view.w - 10.0, self.view.y, 10.0, self.view.h), self.view.h, self.max_scroll(), scroll)
    }
}

/// Larghezza di un pulsante con l'etichetta.
pub fn button_w(label: &str, measure: &dyn Fn(&str) -> f32) -> f32 {
    measure(label) + 24.0
}

/// Spezza `text` in righe larghe al più `w`, preferendo andare a capo dopo `;`, spazi e `,`.
pub fn wrap(text: &str, w: f32, measure: &dyn Fn(&str) -> f32) -> Vec<String> {
    let mut out = Vec::new();
    for para in text.split('\n') {
        let mut rest = para;
        while !rest.is_empty() {
            if measure(rest) <= w {
                out.push(rest.to_string());
                break;
            }
            // Ricerca binaria del prefisso più lungo che entra.
            let bounds: Vec<usize> = rest.char_indices().map(|(i, _)| i).skip(1).chain([rest.len()]).collect();
            let (mut lo, mut hi) = (0usize, bounds.len());
            while lo < hi {
                let mid = (lo + hi).div_ceil(2);
                if measure(&rest[..bounds[mid - 1]]) <= w { lo = mid } else { hi = mid - 1 }
            }
            let mut cut = bounds[lo.max(1) - 1];
            if let Some(k) = rest[..cut].rfind([';', ' ', ',']).filter(|&k| k + 1 > cut / 2) {
                cut = k + 1;
            }
            out.push(rest[..cut].trim_end().to_string());
            rest = rest[cut..].trim_start();
        }
        if para.is_empty() {
            out.push(String::new());
        }
    }
    out
}

/// Impagina `items` nell'area `view` con lo scorrimento `scroll`.
pub fn layout(items: &[Item], view: Rect, scroll: f32, measure: &dyn Fn(&str) -> f32) -> Layout {
    let x = view.x + PAD;
    let w = (view.w - 2.0 * PAD - 8.0).max(120.0);
    let label_w = (w * 0.3).clamp(110.0, 190.0);
    let input_x = x + label_w;
    let input_w = (w - label_w).max(80.0);
    let mut lay = Layout { view, input_x, ..Default::default() };
    let mut y = view.y + style::SP_16 - scroll;
    let top = y;
    let hidden = hidden_flags(items);
    for (k, it) in items.iter().enumerate() {
        if hidden[k] {
            lay.rows.push(Rect::new(x, y, w, 0.0));
            lay.lines.push(Vec::new());
            continue;
        }
        let mut lines = Vec::new();
        let h = match it {
            Item::Title { .. } => TITLE_H,
            Item::Help { id } => {
                if let Some(prev) = lay.rows.last() {
                    lay.parts.push((Part::Button(*id), Rect::new(prev.x + prev.w - HELP_W, prev.y + 2.0, HELP_W, HELP_W)));
                }
                0.0
            }
            Item::Section(sec) => {
                if sec.collapsible_section() {
                    lay.parts.push((Part::Section(k), Rect::new(x, y, w, SECTION_H)));
                }
                SECTION_H
            }
            Item::Field(f) => {
                let label = crate::entity::i18n::tr_str(&f.label);
                lines = wrap(label, (label_w - 12.0).max(1.0), measure);
                let label_h = lines.len() as f32 * LINE_H;
                let content_h = label_h.max(INPUT_H);
                let by = y + (content_h - INPUT_H) / 2.0;
                let browse_w = if matches!(f.kind, Kind::Path { .. }) { button_w(tr("Sfoglia…"), measure) + 8.0 } else { 0.0 };
                let bw = match f.kind {
                    Kind::Toggle => 46.0 + measure(tr("No")).max(measure(tr("Sì"))) + 16.0,
                    _ => (input_w - browse_w).max(60.0),
                };
                let b = Rect::new(input_x, by, bw, INPUT_H);
                lay.parts.push((Part::Input(f.id), b));
                if f.kind.has_drop() && f.kind != Kind::Choice {
                    lay.parts.push((Part::Drop(f.id), Rect::new(b.x + b.w - DROP_W, b.y, DROP_W, b.h)));
                }
                if browse_w > 0.0 {
                    lay.parts.push((Part::Button(f.id + BROWSE), Rect::new(b.x + b.w + 8.0, by, browse_w - 8.0, INPUT_H)));
                }
                content_h + if f.has_sub() { SUB_H } else { 0.0 } + GAP
            }
            Item::Buttons(bs) => {
                let (mut bx, mut by) = (x, y);
                for b in bs {
                    let bw = button_w(&b.label, measure);
                    if bx > x && bx + bw > x + w {
                        bx = x;
                        by += BTN_H + 8.0;
                    }
                    lay.parts.push((Part::Button(b.id), Rect::new(bx, by, bw, BTN_H)));
                    bx += bw + 8.0;
                }
                by - y + BTN_H + GAP + 2.0
            }
            Item::Note { text, copy, .. } => {
                let cw = copy.map_or(0.0, |_| button_w(tr("Copia"), measure) + 8.0 + widgets::BUTTON_ICON + widgets::BUTTON_ICON_GAP);
                lines = wrap(text, w - cw - 22.0, measure);
                if let Some(c) = copy {
                    lay.parts.push((Part::Button(*c), Rect::new(x + w - cw + 8.0, y, cw - 8.0, 24.0)));
                }
                (lines.len() as f32 * LINE_H).max(24.0) + GAP
            }
            Item::Preview { text, copy, .. } => {
                lines = wrap(text, w - 20.0, measure);
                let cw = button_w(tr("Copia"), measure) + widgets::BUTTON_ICON + widgets::BUTTON_ICON_GAP;
                lay.parts.push((Part::Button(*copy), Rect::new(x + w - cw, y, cw, 24.0)));
                28.0 + lines.len() as f32 * LINE_H + 12.0 + GAP
            }
        };
        lay.rows.push(Rect::new(x, y, w, h));
        lay.lines.push(lines);
        y += h;
    }
    lay.content_h = y - top + 24.0;
    lay
}

// ---------- stato e interazione ----------

/// Campo in modifica.
#[derive(Clone, Debug)]
pub struct Edit {
    pub id: Id,
    pub line: LineEdit,
    /// Errore della conferma rifiutata (es. nome già usato).
    pub error: Option<String>,
}

/// Cosa deve fare il chiamante dopo un evento.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    None,
    /// Il tasto scrive un carattere: non scartare il `WM_CHAR`.
    Char,
    /// Aprire il menu delle scelte del campo.
    Drop(Id),
    /// ←→ su una scelta: valore precedente (-1) o successivo (+1).
    Cycle(Id, i32),
    /// Pulsante premuto (anche «Sfoglia…» = id + [`BROWSE`], «Copia»).
    Button(Id),
    /// Il fuoco esce dal modulo (Esc, Maiusc+Tab dal primo campo).
    Leave,
}

/// Conferma di un valore: `Err(messaggio)` lo rifiuta.
pub type Apply<'a> = dyn FnMut(Id, &str) -> Result<(), String> + 'a;

/// Stato del modulo fra un evento e l'altro.
#[derive(Clone, Debug, Default)]
pub struct FormState {
    pub focus: Option<Id>,
    pub edit: Option<Edit>,
    pub scroll: f32,
    pub hover: Option<Part>,
    /// Query di ricerca della schermata: le parole trovate si evidenziano in nome e aiuto.
    pub highlight: String,
    /// Stato aperto/chiuso delle sezioni ripiegabili, per chiave.
    sections: BTreeMap<String, bool>,
    drag: bool,
    /// Pollice della scrollbar afferrato: scarto del mouse dall'inizio del pollice.
    thumb: Option<f32>,
}

impl FormState {
    /// Torna allo stato iniziale (altra connessione). Lo stato aperto/chiuso delle sezioni
    /// resta: vale per la schermata finché l'app è aperta.
    pub fn reset(&mut self) {
        let sections = std::mem::take(&mut self.sections);
        *self = FormState { sections, ..FormState::default() };
    }

    /// La sezione ripiegabile `key` è aperta (altrimenti vale `default`).
    pub fn section_open(&self, key: &str, default: bool) -> bool {
        self.sections.get(key).copied().unwrap_or(default)
    }

    pub fn set_section_open(&mut self, key: &str, open: bool) {
        self.sections.insert(key.to_string(), open);
    }

    pub fn editing(&self) -> bool {
        self.edit.is_some()
    }

    /// Inizia a modificare il campo `f`.
    pub fn begin_edit(&mut self, f: &Field, select_all: bool) {
        self.focus = Some(f.id);
        self.edit = Some(Edit { id: f.id, line: LineEdit::new(&f.value, select_all), error: None });
    }

    /// Errore da mostrare sotto il campo in modifica: validazione o conferma rifiutata.
    pub fn edit_error(&self, items: &[Item]) -> Option<String> {
        let e = self.edit.as_ref()?;
        if let Some(msg) = field(items, e.id).and_then(|f| f.check).and_then(|c| c(&e.line.text)) {
            return Some(tr(msg).to_string());
        }
        e.error.clone()
    }

    /// Conferma il campo in modifica. `false` se la validazione o `apply` lo rifiutano (il
    /// campo resta in modifica con l'errore).
    pub fn commit(&mut self, items: &[Item], apply: &mut Apply) -> bool {
        let Some(mut e) = self.edit.take() else { return true };
        let Some(f) = field(items, e.id) else { return true };
        if let Some(msg) = f.check.and_then(|c| c(&e.line.text)) {
            e.error = Some(tr(msg).to_string());
            self.edit = Some(e);
            return false;
        }
        if e.line.text == f.value {
            return true;
        }
        match apply(e.id, &e.line.text) {
            Ok(()) => true,
            Err(msg) => {
                e.error = Some(msg);
                self.edit = Some(e);
                false
            }
        }
    }

    /// Il fuoco lascia il modulo: conferma se valido, altrimenti scarta la modifica.
    pub fn blur(&mut self, items: &[Item], apply: &mut Apply) {
        if !self.commit(items, apply) {
            self.edit = None;
        }
        self.drag = false;
    }

    /// Fuoco sulla fermata `id`; i campi di testo entrano subito in modifica, tutto selezionato.
    pub fn focus_on(&mut self, items: &[Item], id: Id) {
        self.focus = Some(id);
        self.edit = None;
        if let Some(f) = field(items, id).filter(|f| f.kind.editable()) {
            self.begin_edit(f, true);
        }
    }

    /// Fuoco sul primo campo (i pulsanti in cima restano a Maiusc+Tab), o sulla prima fermata.
    pub fn focus_first(&mut self, items: &[Item]) {
        let hidden = hidden_flags(items);
        let first_field = items.iter().enumerate().find_map(|(i, it)| match it {
            Item::Field(f) if !hidden[i] => Some(f.id),
            _ => None,
        });
        if let Some(id) = first_field.or_else(|| stops(items).first().copied()) {
            self.focus_on(items, id);
        }
    }

    /// Fuoco sulla fermata precedente o successiva. `false` se si esce prima della prima.
    fn move_focus(&mut self, items: &[Item], dir: i32) -> bool {
        let s = stops(items);
        if s.is_empty() {
            return false;
        }
        let next = match self.focus.and_then(|f| s.iter().position(|&x| x == f)) {
            Some(0) if dir < 0 => return false,
            Some(i) if dir < 0 => i - 1,
            Some(i) => (i + 1) % s.len(),
            None if dir < 0 => s.len() - 1,
            None => 0,
        };
        self.focus_on(items, s[next]);
        true
    }

    /// Tasto con il fuoco nel modulo. `alt` è Alt senza Ctrl (con Ctrl è AltGr).
    pub fn key(&mut self, items: &[Item], vk: u16, ctrl: bool, shift: bool, alt: bool, apply: &mut Apply) -> Act {
        let shortcut = ctrl && !alt;
        let alt = alt && !ctrl;
        if let Some(e) = self.edit.as_mut() {
            let id = e.id;
            let drop = field(items, id).is_some_and(|f| f.kind.has_drop());
            match vk {
                VK_ESCAPE => self.edit = None,
                VK_RETURN => {
                    self.commit(items, apply);
                }
                VK_TAB => {
                    if self.commit(items, apply) && !self.move_focus(items, if shift { -1 } else { 1 }) {
                        return Act::Leave;
                    }
                }
                VK_DOWN | VK_F4 if drop && (alt || vk == VK_F4) => {
                    if self.commit(items, apply) {
                        return Act::Drop(id);
                    }
                }
                VK_UP | VK_DOWN if !alt => {
                    if self.commit(items, apply) && !self.move_focus(items, if vk == VK_UP { -1 } else { 1 }) {
                        return Act::Leave;
                    }
                }
                _ => {
                    e.error = None;
                    return match e.line.key(vk, shortcut, shift) {
                        EditKey::Char => Act::Char,
                        _ => Act::None,
                    };
                }
            }
            return Act::None;
        }
        let Some(id) = self.focus else {
            match vk {
                VK_TAB | VK_DOWN => self.focus_first(items),
                VK_ESCAPE => return Act::Leave,
                _ => {}
            }
            return Act::None;
        };
        let f = field(items, id);
        let kind = f.map(|f| f.kind);
        match vk {
            VK_TAB | VK_UP | VK_DOWN if !(alt && vk == VK_DOWN) => {
                let dir = if vk == VK_UP || (vk == VK_TAB && shift) { -1 } else { 1 };
                if !self.move_focus(items, dir) {
                    return Act::Leave;
                }
            }
            VK_ESCAPE => return Act::Leave,
            VK_F4 | VK_DOWN if kind.is_some_and(|k| k.has_drop()) => return Act::Drop(id),
            VK_RETURN | VK_F2 | VK_SPACE => match (f, kind) {
                (Some(f), Some(k)) if k.editable() => {
                    self.begin_edit(f, vk != VK_SPACE);
                    return if vk == VK_SPACE { Act::Char } else { Act::None };
                }
                (Some(f), Some(Kind::Toggle)) => {
                    let v = if f.on() { "0" } else { "1" };
                    let _ = apply(id, v);
                }
                (_, Some(Kind::Choice)) => return Act::Drop(id),
                _ => return Act::Button(id),
            },
            VK_LEFT | VK_RIGHT => match (f, kind) {
                (Some(f), Some(Kind::Toggle)) => {
                    if f.on() != (vk == VK_RIGHT) {
                        let _ = apply(id, if vk == VK_RIGHT { "1" } else { "0" });
                    }
                }
                (_, Some(Kind::Choice)) => return Act::Cycle(id, if vk == VK_LEFT { -1 } else { 1 }),
                (Some(f), Some(k)) if k.editable() => {
                    self.begin_edit(f, false);
                    if vk == VK_LEFT
                        && let Some(e) = self.edit.as_mut()
                    {
                        e.line.move_to(0, false);
                    }
                }
                _ => {
                    self.move_focus(items, if vk == VK_LEFT { -1 } else { 1 });
                }
            },
            _ if printable(vk) && !shortcut => {
                if let Some(f) = f.filter(|f| f.kind.editable()) {
                    self.begin_edit(f, true);
                    return Act::Char;
                }
            }
            _ => {}
        }
        Act::None
    }

    /// Carattere scritto (`WM_CHAR`): va al campo in modifica.
    pub fn char(&mut self, c: char) -> bool {
        match self.edit.as_mut() {
            Some(e) => {
                let done = e.line.char(c);
                if done {
                    e.error = None;
                }
                done
            }
            None => false,
        }
    }

    /// Ascissa del testo del campo in modifica (per caret e click).
    fn text_x(&self, lay: &Layout) -> Option<(Id, f32)> {
        let e = self.edit.as_ref()?;
        let r = lay.rect(Part::Input(e.id))?;
        Some((e.id, r.x + 8.0 - e.line.scroll))
    }

    /// Click sinistro nel modulo.
    #[allow(clippy::too_many_arguments)]
    pub fn click(&mut self, items: &[Item], lay: &Layout, x: f32, y: f32, shift: bool, double: bool, apply: &mut Apply, measure: &dyn Fn(&str) -> f32) -> Act {
        // Scrollbar: sul pollice si trascina (nel `hover` dei movimenti), sulla traccia si scorre
        // di una pagina; il campo in modifica resta com'è.
        if let Some(bar) = lay.bar(self.scroll)
            && let Some(hit) = bar.press(x, y)
        {
            match hit {
                Hit::Thumb { off } => self.thumb = Some(off),
                Hit::Track { forward } => self.scroll = bar.page(forward),
            }
            return Act::None;
        }
        let hit = lay.hit(x, y);
        // Click nel campo già in modifica: caret, selezione, parola.
        if let (Some((id, x0)), Some(Part::Input(h))) = (self.text_x(lay), hit)
            && id == h
            && let Some(e) = self.edit.as_mut()
        {
            let p = caret_at(&e.line.text, x - x0, measure);
            if double {
                e.line.select_word(p);
            } else {
                e.line.move_to(p, shift);
                self.drag = true;
            }
            return Act::None;
        }
        if self.edit.is_some() && !self.commit(items, apply) {
            // Valore non valido: resta in modifica con l'errore in vista.
            return Act::None;
        }
        let Some(hit) = hit else { return Act::None };
        match hit {
            Part::Input(id) => {
                let Some(f) = field(items, id) else { return Act::None };
                self.focus = Some(id);
                match f.kind {
                    Kind::Toggle => {
                        let _ = apply(id, if f.on() { "0" } else { "1" });
                    }
                    Kind::Choice => return Act::Drop(id),
                    _ => {
                        self.begin_edit(f, false);
                        if let (Some((_, x0)), Some(e)) = (self.text_x(lay), self.edit.as_mut()) {
                            let p = caret_at(&e.line.text, x - x0, measure);
                            if double {
                                e.line.select_word(p);
                            } else {
                                e.line.move_to(p, false);
                                self.drag = true;
                            }
                        }
                    }
                }
                Act::None
            }
            Part::Drop(id) => {
                self.focus = Some(id);
                Act::Drop(id)
            }
            Part::Button(id) => {
                self.focus = Some(id);
                Act::Button(id)
            }
            Part::Section(k) => {
                let Some(Item::Section(sec)) = items.get(k) else { return Act::None };
                if sec.collapsible_section() {
                    let key = sec.key().to_string();
                    let open = self.section_open(&key, sec.is_open());
                    self.set_section_open(&key, !open);
                    if open {
                        let mut inside = false;
                        for it in items.iter().skip(k + 1) {
                            if matches!(it, Item::Section(_)) {
                                break;
                            }
                            match it {
                                Item::Field(f) => {
                                    inside |= self.focus == Some(f.id) || self.edit.as_ref().is_some_and(|e| e.id == f.id)
                                }
                                Item::Buttons(bs) => inside |= bs.iter().any(|b| self.focus == Some(b.id)),
                                Item::Note { copy: Some(c), .. } => inside |= self.focus == Some(*c),
                                Item::Preview { copy, .. } => inside |= self.focus == Some(*copy),
                                _ => {}
                            }
                        }
                        if inside {
                            self.focus = None;
                            self.edit = None;
                        }
                    }
                }
                Act::None
            }
        }
    }

    /// Trascinamento col tasto premuto: estende la selezione del campo in modifica.
    pub fn drag_to(&mut self, lay: &Layout, x: f32, measure: &dyn Fn(&str) -> f32) -> bool {
        if !self.drag {
            return false;
        }
        let Some((_, x0)) = self.text_x(lay) else { return false };
        let Some(e) = self.edit.as_mut() else { return false };
        let p = caret_at(&e.line.text, x - x0, measure);
        e.line.move_to(p, true);
        true
    }

    pub fn mouse_up(&mut self) {
        self.drag = false;
        self.thumb = None;
    }

    pub fn dragging(&self) -> bool {
        self.drag || self.thumb.is_some()
    }

    /// Rotella: scorre il modulo.
    pub fn wheel(&mut self, lay: &Layout, delta: i32) {
        let step = if delta > 0 { -60.0 } else { 60.0 };
        self.scroll = (self.scroll + step).clamp(0.0, lay.max_scroll());
    }

    /// Scorre fino a mostrare la fermata col fuoco (dopo un tasto).
    pub fn reveal(&mut self, lay: &Layout) {
        let Some(r) = self.focus.and_then(|id| lay.stop_rect(id)) else {
            self.scroll = self.scroll.min(lay.max_scroll());
            return;
        };
        let v = lay.view;
        if r.y < v.y + 8.0 {
            self.scroll -= v.y + 8.0 - r.y + 30.0;
        } else if r.y + r.h + SUB_H > v.y + v.h - 8.0 {
            self.scroll += r.y + r.h + SUB_H - (v.y + v.h - 8.0);
        }
        self.scroll = self.scroll.clamp(0.0, lay.max_scroll());
    }

    /// Parte sotto il mouse; `true` se è cambiata.
    pub fn hover(&mut self, lay: &Layout, x: f32, y: f32) -> bool {
        // Pollice afferrato: i movimenti scorrono il modulo.
        if let (Some(off), Some(bar)) = (self.thumb, lay.bar(self.scroll)) {
            let v = bar.drag(off, x, y);
            let changed = v != self.scroll;
            self.scroll = v;
            return changed;
        }
        let h = lay.hit(x, y);
        let changed = h != self.hover;
        self.hover = h;
        changed
    }

    /// Prima del disegno: tiene visibile il caret del campo in modifica.
    pub fn prepare(&mut self, lay: &Layout, measure: &dyn Fn(&str) -> f32) {
        let Some(e) = self.edit.as_mut() else { return };
        let Some(r) = lay.rect(Part::Input(e.id)) else { return };
        let drop = lay.rect(Part::Drop(e.id)).map_or(0.0, |d| d.w);
        e.line.keep_visible((r.w - 16.0 - drop).max(10.0), measure);
    }
}

/// Valore successivo (o precedente) di `cur` fra i codici `values`; uno sconosciuto riparte
/// dal primo (o dall'ultimo).
pub fn cycle_value<'a>(values: &'a [String], cur: &str, delta: i32) -> Option<&'a String> {
    if values.is_empty() {
        return None;
    }
    let n = values.len() as i32;
    let i = match values.iter().position(|v| v.eq_ignore_ascii_case(cur.trim())) {
        Some(i) => (i as i32 + delta).rem_euclid(n),
        None if delta > 0 => 0,
        None => n - 1,
    };
    values.get(i as usize)
}

// ---------- disegno ----------

/// Disegna il modulo. `focused`: la tastiera è nel modulo (il fuoco si vede).
pub fn draw(d: &mut Draw, t: &Theme, items: &[Item], st: &FormState, lay: &Layout, focused: bool) {
    let v = lay.view;
    d.push_clip(v.x, v.y, v.w, v.h);
    let hover = st.hover;
    let focus = if focused { st.focus } else { None };
    let edit_error = st.edit_error(items);
    for (k, it) in items.iter().enumerate() {
        let r = lay.rows[k];
        if r.y > v.y + v.h || r.y + r.h < v.y {
            continue;
        }
        match it {
            Item::Title { text, sub, swatch } => {
                let mut x = r.x;
                if let Some(c) = swatch {
                    d.fill_round(x, r.y + 6.0, 12.0, 12.0, 3.0, hex(*c));
                    x += 20.0;
                }
                let mark = hex(t.warn).with_alpha(0.4);
                // Titolo 14 DIP Semibold, riassunto sotto nel corpo `muted`.
                draw_marked_words(d, text, &st.highlight, x, r.y + 2.0, r.w - (x - r.x), 22.0, hex(t.fg), mark, true);
                draw_marked_words(d, sub, &st.highlight, r.x, r.y + 24.0, r.w, 20.0, hex(crate::entity::style::secondary(t)), mark, false);
            }
            Item::Help { id } => {
                if let Some(br) = lay.rect(Part::Button(*id)) {
                    let over = hover == Some(Part::Button(*id));
                    widgets::icon_button(d, t, br, glyph::HELP, glyph::Size::Column, glyph::Zone::Raised, over, hex(if over { t.fg } else { t.muted }));
                }
            }
            Item::Section(sec) => {
                // Etichetta 11 DIP Semibold maiuscola con il filo `border` fino al bordo.
                let tx = if sec.collapsible_section() {
                    let over = hover == Some(Part::Section(k));
                    if over {
                        d.fill_round(r.x, r.y + 10.0, r.w, 24.0, style::RADIUS_CONTROL, hex(widgets::tones(t).hover_raised));
                    }
                    widgets::tree_arrow(d, Rect::new(r.x, r.y + 14.0, 16.0, 20.0), sec.is_open(), glyph::Size::Arrow.dip(), hex(if over { t.fg } else { t.accent }));
                    r.x + 16.0
                } else {
                    r.x
                };
                let lw = widgets::section_label(d, &sec.title, tx, r.y + 16.0, r.w - (tx - r.x), 18.0, hex(t.accent));
                let line_x = tx + lw + 10.0;
                widgets::rule(d, t, line_x, r.y + 24.0, (r.x + r.w - line_x).max(0.0), 1.0);
            }
            Item::Field(f) => draw_field(d, t, f, st, lay, k, r, hover, focus, edit_error.as_deref()),
            Item::Buttons(bs) => {
                for b in bs {
                    if let Some(br) = lay.rect(Part::Button(b.id)) {
                        draw_button(d, t, br, &b.label, b.style, b.enabled, hover == Some(Part::Button(b.id)), focus == Some(b.id));
                    }
                }
            }
            Item::Note { tone, copy, .. } => {
                let (code, c) = match tone {
                    Tone::Ok => (glyph::CHECK_MARK, t.ok),
                    Tone::Err => (glyph::ERROR, t.err),
                    Tone::Busy => (glyph::SYNC, t.warn),
                    Tone::Muted => (glyph::INFO, t.muted),
                };
                widgets::icon(d, code, Rect::new(r.x, r.y + 2.0, 18.0, LINE_H), glyph::Size::Column, hex(c));
                let fg = if *tone == Tone::Muted { crate::entity::style::secondary(t) } else { c };
                for (i, line) in lay.lines[k].iter().enumerate() {
                    d.text(line, r.x + 20.0, r.y + 2.0 + i as f32 * LINE_H, r.w - 20.0, LINE_H, hex(fg), Font::Ui);
                }
                if let Some(c) = copy
                    && let Some(br) = lay.rect(Part::Button(*c))
                {
                    widgets::draw_button_icon(d, t, br, glyph::COPY, "Copia", Style::Normal, true, hover == Some(Part::Button(*c)), focus == Some(*c));
                }
            }
            Item::Preview { label, copy, .. } => {
                d.ui_text(label, r.x, r.y + 3.0, r.w, 20.0, hex(crate::entity::style::secondary(t)));
                if let Some(br) = lay.rect(Part::Button(*copy)) {
                    widgets::draw_button_icon(d, t, br, glyph::COPY, "Copia", Style::Normal, true, hover == Some(Part::Button(*copy)), focus == Some(*copy));
                }
                let lines = &lay.lines[k];
                let bh = lines.len() as f32 * LINE_H + 12.0;
                let o = widgets::tones(t);
                d.fill_round(r.x, r.y + 28.0, r.w, bh, style::RADIUS_CONTROL, hex(o.pane));
                d.outline_round(r.x, r.y + 28.0, r.w, bh, style::RADIUS_CONTROL, hex(o.border_strong), 1.0);
                for (i, line) in lines.iter().enumerate() {
                    d.text(line, r.x + 10.0, r.y + 34.0 + i as f32 * LINE_H, r.w - 20.0, LINE_H, hex(t.fg), Font::Ui);
                }
            }
        }
    }
    d.pop_clip();
    // Barra di scorrimento.
    if let Some(bar) = lay.bar(st.scroll) {
        bar.draw(d, t, None);
    }
}

/// Intervalli orizzontali (relativi all'inizio della riga) delle parole di `query` trovate in
/// `text`, misurati con `measure`.
fn marked_ranges(text: &str, query: &str, measure: &dyn Fn(&str) -> f32) -> Vec<(f32, f32)> {
    if query.trim().is_empty() {
        return Vec::new();
    }
    crate::entity::text::mark::spans(text, query)
        .into_iter()
        .map(|(a, b)| (measure(&text[..a]), measure(&text[..b])))
        .collect()
}

/// Testo con le parole della ricerca evidenziate dietro: nel corpo dell'interfaccia o, con
/// `title`, 14 DIP Semibold (titolo del modulo).
#[allow(clippy::too_many_arguments)]
fn draw_marked_words(d: &mut Draw, text: &str, query: &str, x: f32, y: f32, w: f32, h: f32, fg: crate::boundary::platform::gfx::Color, mark: crate::boundary::platform::gfx::Color, title: bool) {
    let measure = |s: &str| if title { d.r.ui_text_width_as(s, style::FONT_TITLE, true) } else { d.r.ui_text_width(s) };
    for (x0, x1) in marked_ranges(text, query, &measure) {
        let x0 = x + x0;
        let x1 = x + x1;
        if x0 < x + w {
            d.fill(x0, y, (x1 - x0).min(x + w - x0), h, mark);
        }
    }
    if title {
        d.text_as(text, x, y, w, h, fg, style::FONT_TITLE, true);
    } else {
        d.text(text, x, y, w, h, fg, Font::Ui);
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_field(d: &mut Draw, t: &Theme, f: &Field, st: &FormState, lay: &Layout, k: usize, r: Rect, hover: Option<Part>, focus: Option<Id>, edit_error: Option<&str>) {
    let Some(b) = lay.rect(Part::Input(f.id)) else { return };
    let focused = focus == Some(f.id);
    let editing = st.edit.as_ref().filter(|e| e.id == f.id);
    let mark = hex(t.warn).with_alpha(0.4);
    let lines = &lay.lines[k];
    let label_h = lines.len() as f32 * LINE_H;
    let content_h = label_h.max(INPUT_H);
    let label_y = if lines.len() <= 1 { r.y + (INPUT_H - 18.0) / 2.0 } else { r.y + (content_h - label_h) / 2.0 };
    for (i, line) in lines.iter().enumerate() {
        draw_marked_words(d, line, &st.highlight, r.x, label_y + i as f32 * LINE_H, lay.input_x - r.x - 12.0, 20.0, hex(if focused { t.fg } else { crate::entity::style::secondary(t) }), mark, false);
    }
    let hov = hover == Some(Part::Input(f.id)) || hover == Some(Part::Drop(f.id));
    let ty = b.y + (INPUT_H - 18.0) / 2.0;
    if f.kind == Kind::Toggle {
        // Interruttore 36×18 centrato nella riga, «Sì»/«No» accanto.
        let on = f.on();
        widgets::switch(d, t, b.x, style::center_y(b.y, INPUT_H, style::SWITCH_H), on, focused, hov);
        d.ui_text(if on { "Sì" } else { "No" }, b.x + style::SWITCH_W + style::SWITCH_LABEL_GAP, ty, 60.0, 20.0, hex(t.fg));
    } else {
        let error = editing.and(edit_error).is_some();
        widgets::field_box(d, t, b, FieldLook { focused: focused || editing.is_some(), hover: hov, error });
        let drop_w = if f.kind.has_drop() { DROP_W } else { 0.0 };
        let mut tx = b.x + 8.0;
        if let Some(c) = f.swatch {
            d.fill_round(tx, b.y + 8.0, 12.0, 12.0, 3.0, hex(c));
            tx += 18.0;
        }
        let tw = (b.x + b.w - drop_w - 6.0 - tx).max(0.0);
        d.push_clip(tx - 1.0, b.y, tw + 2.0, b.h);
        if let Some(e) = editing {
            let x0 = b.x + 8.0 - e.line.scroll;
            let text = &e.line.text;
            let (a, z) = e.line.sel();
            if a < z {
                let (xa, xz) = (d.r.ui_text_width(&text[..a]), d.r.ui_text_width(&text[..z]));
                d.fill(x0 + xa, b.y + 5.0, xz - xa, b.h - 10.0, hex(t.accent).with_alpha(0.3));
            }
            d.text(text, x0, ty, 4000.0, 20.0, hex(t.fg), Font::Ui);
            let cx = x0 + d.r.ui_text_width(&text[..e.line.caret]);
            if crate::boundary::ui::blink::show(true) { d.fill(cx - 0.5, b.y + 5.0, 1.5, b.h - 10.0, hex(t.terminal.cursor)); }
        } else {
            let shown = f.display.as_deref().unwrap_or(&f.value);
            if shown.is_empty() {
                d.ui_text(&f.placeholder, tx, ty, tw, 20.0, hex(crate::entity::style::secondary(t)));
            } else {
                d.text(shown, tx, ty, tw, 20.0, hex(t.fg), Font::Ui);
            }
        }
        d.pop_clip();
        if f.kind.has_drop() {
            // Elenco a discesa: `ChevronDown` da 10 DIP, `accent` sotto il mouse o col focus.
            let dh = hover == Some(Part::Drop(f.id)) || (f.kind == Kind::Choice && hov);
            widgets::chevron(d, Rect::new(b.x + b.w - DROP_W, b.y, DROP_W, b.h), hex(if dh || focused { t.accent } else { t.muted }));
        }
    }
    if let Some(br) = lay.rect(Part::Button(f.id + BROWSE)) {
        draw_button(d, t, br, "Sfoglia…", Style::Normal, true, hover == Some(Part::Button(f.id + BROWSE)), focus == Some(f.id + BROWSE));
    }
    // Riga sotto il campo: errore della modifica, avviso, aiuto.
    let sy = r.y + content_h + 3.0;
    let sw = r.x + r.w - lay.input_x;
    if let (Some(msg), Some(_)) = (edit_error, editing) {
        d.text(msg, lay.input_x, sy, sw, SUB_H, hex(t.err), Font::Ui);
    } else if let Some(w) = &f.warn {
        d.text(w, lay.input_x, sy, sw, SUB_H, hex(t.warn), Font::Ui);
    } else if !f.help.is_empty() {
        let help = crate::entity::i18n::tr_str(&f.help);
        let help = &crate::control::workspace::fit_text(help, sw, |s: &str| d.r.ui_text_width(s));
        draw_marked_words(d, help, &st.highlight, lay.input_x, sy, sw, SUB_H, hex(crate::entity::style::secondary(t)), mark, false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Misura finta: 7 DIP per carattere.
    fn m(s: &str) -> f32 {
        s.chars().count() as f32 * 7.0
    }

    fn items() -> Vec<Item> {
        vec![
            Item::Title { text: "db".into(), sub: String::new(), swatch: None },
            Item::Section("Generale".into()),
            Item::Field(Field::text(1, "Nome", "db").check(check_required)),
            Item::Field(Field::text(2, "Porta", "").check(check_port)),
            Item::Field(Field::new(3, "Motore", Kind::Choice, "pg").display("PostgreSQL")),
            Item::Field(Field::toggle(4, "Sola lettura", false)),
            Item::Field(Field::new(5, "File", Kind::Path { drop: false }, "")),
            Item::Buttons(vec![Button::new(10, "Prova", Style::Primary), Button::new(11, "Off", Style::Normal).enabled(false)]),
            Item::Preview { label: "Riga".into(), text: "ssh db".into(), copy: 12 },
        ]
    }

    #[test]
    fn line_edit_keys() {
        let mut e = LineEdit::new("utente@host", false);
        assert_eq!(e.caret, 11);
        assert_eq!(e.key(VK_LEFT, true, false), EditKey::Done);
        assert_eq!(e.caret, 7);
        e.key(VK_BACK, false, false);
        assert_eq!(e.text, "utentehost");
        e.char('@');
        assert_eq!(e.text, "utente@host");
        e.key(VK_HOME, false, true);
        assert_eq!(e.sel(), (0, 7));
        e.char('x');
        assert_eq!(e.text, "xhost");
        assert_eq!(e.key(0x5A, true, false), EditKey::Done);
        assert_eq!(e.text, "utente@host");
        assert_eq!(e.key(0x41, false, false), EditKey::Char);
        assert_eq!(e.key(0x70, false, false), EditKey::Ignored);
        assert!(!e.char('\u{8}'));
        let mut w = LineEdit::new("a.b-c d", false);
        w.select_word(2);
        assert_eq!(&w.text[w.sel().0..w.sel().1], "a.b-c");
        let mut all = LineEdit::new("abc", true);
        all.char('z');
        assert_eq!(all.text, "z");
    }

    #[test]
    fn caret_from_x_and_scroll() {
        assert_eq!(caret_at("abcd", 0.0, &m), 0);
        assert_eq!(caret_at("abcd", 10.0, &m), 1);
        assert_eq!(caret_at("abcd", 11.0, &m), 2);
        assert_eq!(caret_at("abcd", 100.0, &m), 4);
        let mut e = LineEdit::new(&"x".repeat(20), false);
        e.keep_visible(70.0, &m);
        assert_eq!(e.scroll, 70.0);
        e.move_to(0, false);
        e.keep_visible(70.0, &m);
        assert_eq!(e.scroll, 0.0);
    }

    #[test]
    fn validations() {
        assert!(check_port("").is_none());
        assert!(check_port("5432").is_none());
        assert!(check_port("0").is_some());
        assert!(check_port("70000").is_some());
        assert!(check_port("abc").is_some());
        assert!(check_required(" ").is_some());
        assert!(check_number("12").is_none() && check_number("-1").is_some());
        assert!(check_color("").is_none() && check_color("#C0392b").is_none());
        assert!(check_color("c0392b").is_some() && check_color("#c0392").is_some());
        assert_eq!(parse_color("#c0392b"), Some(0xc0392b));
    }

    #[test]
    fn stops_and_tab_order() {
        let it = items();
        assert_eq!(stops(&it), vec![1, 2, 3, 4, 5, 5 + BROWSE, 10, 12]);
        let mut st = FormState::default();
        let mut ok = |_: Id, _: &str| Ok(());
        st.focus_first(&it);
        assert_eq!(st.focus, Some(1));
        assert!(st.editing());
        assert_eq!(st.key(&it, VK_TAB, false, false, false, &mut ok), Act::None);
        assert_eq!(st.focus, Some(2));
        assert_eq!(st.key(&it, VK_TAB, false, false, false, &mut ok), Act::None);
        assert_eq!(st.focus, Some(3));
        assert!(!st.editing(), "una scelta non entra in modifica");
        assert_eq!(st.key(&it, VK_RETURN, false, false, false, &mut ok), Act::Drop(3));
        assert_eq!(st.key(&it, VK_RIGHT, false, false, false, &mut ok), Act::Cycle(3, 1));
        assert_eq!(st.key(&it, VK_LEFT, false, false, false, &mut ok), Act::Cycle(3, -1));
        st.key(&it, VK_TAB, false, true, false, &mut ok);
        assert_eq!(st.focus, Some(2));
        st.focus_on(&it, 1);
        assert_eq!(st.key(&it, VK_TAB, false, true, false, &mut ok), Act::Leave);
        st.focus_on(&it, 12);
        st.key(&it, VK_TAB, false, false, false, &mut ok);
        assert_eq!(st.focus, Some(1), "dopo l'ultima fermata si torna alla prima");
        st.edit = None;
        st.focus = Some(10);
        assert_eq!(st.key(&it, VK_SPACE, false, false, false, &mut ok), Act::Button(10));
        assert_eq!(st.key(&it, VK_ESCAPE, false, false, false, &mut ok), Act::Leave);
    }

    #[test]
    fn commit_validates_and_applies() {
        let it = items();
        let mut st = FormState::default();
        let mut log: Vec<(Id, String)> = Vec::new();
        st.focus_on(&it, 2);
        for c in "99999".chars() {
            st.char(c);
        }
        assert!(st.edit_error(&it).is_some());
        let mut apply = |id: Id, v: &str| {
            log.push((id, v.to_string()));
            Ok(())
        };
        assert!(!st.commit(&it, &mut apply), "porta fuori intervallo");
        assert!(st.editing());
        st.key(&it, VK_BACK, false, false, false, &mut apply);
        st.key(&it, VK_RETURN, false, false, false, &mut apply);
        assert!(!st.editing());
        assert_eq!(st.focus, Some(2));
        drop(apply);
        assert_eq!(log, vec![(2, "9999".to_string())]);
        // Conferma rifiutata dal chiamante: l'errore resta sotto il campo.
        st.focus_on(&it, 1);
        st.char('x');
        let mut refuse = |_: Id, _: &str| Err("esiste già".to_string());
        st.key(&it, VK_RETURN, false, false, false, &mut refuse);
        assert_eq!(st.edit_error(&it).as_deref(), Some("esiste già"));
        // Esc annulla senza confermare.
        let mut never = |_: Id, _: &str| -> Result<(), String> { panic!("non deve confermare") };
        st.key(&it, VK_ESCAPE, false, false, false, &mut never);
        assert!(!st.editing());
        // Un valore uguale non chiama apply; il blur scarta un valore non valido.
        st.focus_on(&it, 1);
        assert!(st.commit(&it, &mut never));
        st.focus_on(&it, 2);
        st.char('0');
        st.blur(&it, &mut never);
        assert!(!st.editing());
    }

    #[test]
    fn disabled_buttons_are_not_enabled() {
        let it = items();
        assert!(button_enabled(&it, 10));
        assert!(!button_enabled(&it, 11));
        assert!(button_enabled(&it, 12));
        assert!(button_enabled(&it, 5 + BROWSE));
        assert!(!button_enabled(&it, 999));
    }

    #[test]
    fn toggles_and_typing_on_focus() {
        let it = items();
        let mut st = FormState::default();
        let mut got = Vec::new();
        let mut apply = |id: Id, v: &str| {
            got.push((id, v.to_string()));
            Ok(())
        };
        st.focus = Some(4);
        st.key(&it, VK_SPACE, false, false, false, &mut apply);
        st.focus = Some(1);
        assert_eq!(st.key(&it, 0x41, false, false, false, &mut apply), Act::Char);
        assert!(st.editing());
        st.char('a');
        assert_eq!(st.edit.as_ref().unwrap().line.text, "a", "si scrive sopra al valore");
        drop(apply);
        assert_eq!(got, vec![(4, "1".to_string())]);
    }

    #[test]
    fn help_icon_sits_in_the_title_row_and_clicks_as_a_button() {
        let it = vec![Item::Title { text: "t".into(), sub: String::new(), swatch: None }, Item::Help { id: 9000 }, Item::Section("S".into())];
        let view = Rect::new(0.0, 0.0, 600.0, 300.0);
        let lay = layout(&it, view, 0.0, &m);
        let h = lay.rect(Part::Button(9000)).unwrap();
        assert!(h.y < lay.rows[0].y + lay.rows[0].h && h.x > lay.rows[0].x + lay.rows[0].w - 40.0);
        assert_eq!(lay.rows[1].h, 0.0);
        let mut st = FormState::default();
        let mut ok = |_: Id, _: &str| Ok(());
        assert_eq!(st.click(&it, &lay, h.x + 2.0, h.y + 2.0, false, false, &mut ok, &m), Act::Button(9000));
    }

    #[test]
    fn layout_and_clicks() {
        let it = items();
        let view = Rect::new(0.0, 0.0, 600.0, 340.0);
        let lay = layout(&it, view, 0.0, &m);
        assert_eq!(lay.rows.len(), it.len());
        let name = lay.rect(Part::Input(1)).unwrap();
        let browse = lay.rect(Part::Button(5 + BROWSE)).unwrap();
        assert!(browse.x > name.x);
        assert!(lay.content_h > view.h);
        let mut st = FormState::default();
        let mut ok = |_: Id, _: &str| Ok(());
        // Click nel campo: modifica con il caret sotto il mouse.
        let act = st.click(&it, &lay, name.x + 8.0 + 8.0, name.y + 5.0, false, false, &mut ok, &m);
        assert_eq!(act, Act::None);
        assert_eq!(st.edit.as_ref().map(|e| (e.id, e.line.caret)), Some((1, 1)));
        assert!(st.dragging());
        assert!(st.drag_to(&lay, name.x + 8.0 + 14.0, &m));
        assert_eq!(st.edit.as_ref().unwrap().line.sel(), (1, 2));
        st.mouse_up();
        let motore = lay.rect(Part::Input(3)).unwrap();
        assert_eq!(st.click(&it, &lay, motore.x + 5.0, motore.y + 5.0, false, false, &mut ok, &m), Act::Drop(3));
        assert_eq!(st.click(&it, &lay, browse.x + 2.0, browse.y + 2.0, false, false, &mut ok, &m), Act::Button(5 + BROWSE));
        // Scorrimento e fuoco fuori vista.
        st.focus = Some(12);
        st.reveal(&lay);
        assert!(st.scroll > 0.0);
        st.wheel(&lay, -1000);
        assert!(st.scroll <= lay.max_scroll());
        // Scrollbar: il pollice afferrato segue i movimenti (il tasto non seleziona nei campi).
        st.scroll = 0.0;
        let bar = lay.bar(0.0).expect("il modulo eccede l'area");
        let th = bar.thumb();
        assert_eq!(st.click(&it, &lay, th.x + 2.0, th.y + 2.0, false, false, &mut ok, &m), Act::None);
        assert!(st.dragging());
        assert!(st.hover(&lay, th.x + 2.0, th.y + 2.0 + 40.0));
        assert!(st.scroll > 0.0 && st.scroll <= lay.max_scroll());
        st.mouse_up();
        assert!(!st.dragging());
        let before = st.scroll;
        assert!(!st.hover(&lay, 500.0, 500.0) || st.scroll == before);
        // Click sulla traccia sotto il pollice: una pagina avanti.
        st.scroll = 0.0;
        let tr = bar.track;
        st.click(&it, &lay, tr.x + 2.0, tr.y + tr.h - 2.0, false, false, &mut ok, &m);
        assert!(st.scroll > 0.0 && !st.dragging());
    }

    #[test]
    fn collapsible_section_hides_items_and_keeps_state() {
        let make = |open: bool| {
            vec![
                Item::Title { text: "t".into(), sub: String::new(), swatch: None },
                Item::Field(Field::text(1, "Base", "x")),
                Item::Section(Section::collapsible("adv", "Avanzate", open)),
                Item::Field(Field::text(2, "Avanzata", "y")),
                Item::Buttons(vec![Button::new(3, "B", Style::Primary)]),
            ]
        };
        let closed = make(false);
        assert_eq!(stops(&closed), vec![1], "i campi chiusi non sono fermate");
        let view = Rect::new(0.0, 0.0, 600.0, 400.0);
        let lay = layout(&closed, view, 0.0, &m);
        assert_eq!(lay.rows[3].h, 0.0);
        assert!(lay.rect(Part::Input(2)).is_none());
        let sec = lay.rect(Part::Section(2)).unwrap();
        let mut st = FormState::default();
        let mut ok = |_: Id, _: &str| Ok(());
        assert_eq!(st.click(&closed, &lay, sec.x + 2.0, sec.y + 2.0, false, false, &mut ok, &m), Act::None);
        assert!(st.section_open("adv", false));
        st.reset();
        assert!(st.section_open("adv", false), "reset ricorda le sezioni della schermata");
        let opened = make(st.section_open("adv", false));
        assert_eq!(stops(&opened), vec![1, 2, 3]);
        let lay = layout(&opened, view, 0.0, &m);
        assert!(lay.rect(Part::Input(2)).is_some());
        // Chiudendo con il fuoco dentro, il fuoco esce dai campi nascosti.
        st.focus_on(&opened, 2);
        assert!(st.editing());
        let sec = lay.rect(Part::Section(2)).unwrap();
        st.click(&opened, &lay, sec.x + 2.0, sec.y + 2.0, false, false, &mut ok, &m);
        assert!(!st.section_open("adv", false));
        assert!(st.focus.is_none() && !st.editing());
    }

    #[test]
    fn field_labels_wrap_and_grow_rows() {
        let view = Rect::new(0.0, 0.0, 700.0, 400.0);
        let short = vec![Item::Field(Field::text(1, "Nome", "db"))];
        let lay = layout(&short, view, 0.0, &m);
        assert_eq!(lay.lines[0], vec!["Nome".to_string()]);
        let r = lay.rows[0];
        assert_eq!(r.h, INPUT_H + GAP, "etichetta corta: riga invariata");
        let inp = lay.rect(Part::Input(1)).unwrap();
        assert_eq!(inp.y, r.y);

        let label = "Consenti modifiche dalla CLI e da MCP";
        let long = vec![
            Item::Field(Field::toggle(1, label, true)),
            Item::Field(Field::text(2, "Dopo", "x")),
        ];
        let lay = layout(&long, view, 0.0, &m);
        let lines = &lay.lines[0];
        assert!(lines.len() >= 2, "etichetta lunga su più righe: {lines:?}");
        let lw = lay.input_x - lay.rows[0].x - 12.0;
        assert!(lines.iter().all(|l| m(l) <= lw));
        assert_eq!(lines.join(" "), label);
        let r = lay.rows[0];
        let content_h = lines.len() as f32 * LINE_H;
        assert_eq!(r.h, content_h + GAP, "la riga cresce per le righe dell'etichetta");
        let b = lay.rect(Part::Input(1)).unwrap();
        assert!((b.y - (r.y + (content_h - INPUT_H) / 2.0)).abs() < 0.01, "campo centrato rispetto all'etichetta");
        assert!(lay.rows[1].y >= r.y + content_h, "la riga dopo non si sovrappone all'etichetta");
    }

    #[test]
    fn field_label_highlight_follows_wrapped_lines() {
        let view = Rect::new(0.0, 0.0, 700.0, 400.0);
        let label = "Consenti modifiche dalla CLI e da MCP";
        let it = vec![Item::Field(Field::toggle(1, label, false))];
        let lay = layout(&it, view, 0.0, &m);
        let lines = &lay.lines[0];
        assert!(lines.len() >= 2);
        let lw = lay.input_x - lay.rows[0].x - 12.0;
        let first = &lines[0];
        let last = lines.last().unwrap();
        // «modifiche» sta nella prima riga, non nell'ultima.
        let r = marked_ranges(first, "modifiche", &m);
        assert_eq!(r.len(), 1);
        assert_eq!((r[0].0 / 7.0) as usize, first.find("modifiche").unwrap());
        assert!(r[0].1 <= lw);
        assert!(marked_ranges(last, "modifiche", &m).is_empty());
        // «MCP» sta nell'ultima riga.
        let r = marked_ranges(last, "MCP", &m);
        assert_eq!(r.len(), 1);
        assert_eq!((r[0].0 / 7.0) as usize, last.find("MCP").unwrap());
        assert!(r[0].0 >= 0.0 && r[0].1 <= lw && r[0].1 > r[0].0);
        // Query vuota: nessuna evidenziazione.
        assert!(marked_ranges(first, "  ", &m).is_empty());
    }

    #[test]
    fn wrapping() {
        let lines = wrap("Driver={x};Server=a;Database=b", 84.0, &m);
        assert!(lines.iter().all(|l| m(l) <= 84.0));
        assert_eq!(lines.concat(), "Driver={x};Server=a;Database=b");
        assert_eq!(lines[0], "Driver={x};");
        assert_eq!(wrap("", 50.0, &m), vec![String::new()]);
        let values: Vec<String> = ["a", "b"].iter().map(|s| s.to_string()).collect();
        assert_eq!(cycle_value(&values, "b", 1).map(String::as_str), Some("a"));
        assert_eq!(cycle_value(&values, "zz", -1).map(String::as_str), Some("b"));
    }
}
