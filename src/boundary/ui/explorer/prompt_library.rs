//! Pannello «Libreria» della finestra del prompt (#178), al posto del «Dopo»: elenco con ricerca,
//! salvataggio del «Prima» con un nome, modifica, eliminazione e modulo dei segnaposto. Il modello
//! sta in `entity::prompt::snippets`, lettura e scrittura in `control/app/prompt_library_glue.rs`:
//! qui si disegna, si raccolgono tasti e click e si chiedono le operazioni con [`LibraryOp`].

use super::editor::{Editor, KeyOut, TextDrag};
use super::prompt_view::layout::clip_areas;
use super::prompt_view::{PromptOut, pos_to_byte};
use super::Explorer;
use crate::boundary::platform::gfx::{Draw, hex};
use crate::boundary::ui::form::LineEdit;
use crate::boundary::ui::widgets::{self, FieldLook, Style};
use crate::entity::console::Console;
use crate::entity::i18n::{fill, tr};
use crate::entity::layout::Rect;
use crate::entity::prompt::snippets::{self, SnippetLibrary};
use crate::entity::style::glyph::Zone;
use crate::entity::style::{self, tones};
use crate::entity::text::buffer::{Kind as EditKind, vcol};
use crate::entity::text::syntax::Lang as SyntaxLang;
use crate::entity::theme::Theme;
use std::collections::BTreeMap;
use std::ops::Range;

const PAD: f32 = 12.0;
const HEAD_H: f32 = 28.0;
const FIELD_H: f32 = 26.0;
const BTN_H: f32 = 26.0;
const ROW_H: f32 = 44.0;
const LABEL_H: f32 = 18.0;
const GAP: f32 = 8.0;

const VK_TAB: u16 = 0x09;
const VK_RETURN: u16 = 0x0D;
const VK_ESCAPE: u16 = 0x1B;
const VK_UP: u16 = 0x26;
const VK_DOWN: u16 = 0x28;

/// Operazione chiesta dal pannello al control.
#[derive(Clone, Debug, PartialEq)]
pub enum LibraryOp {
    /// Il pannello si è aperto: serve l'elenco del workspace.
    Open,
    /// Salvare il testo del «Prima» con questo nome.
    SaveNew(String),
    Update { old: String, name: String, text: String },
    Delete(String),
    /// Inserire lo snippet (il control decide se servono i segnaposto).
    Insert(String),
    /// Modulo compilato: inserire con questi valori.
    Fill { name: String, values: BTreeMap<String, String> },
}

/// Elemento cliccabile del pannello. Gli indici di riga sono nella libreria.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum LibHit {
    /// Pulsante «Libreria» nell'intestazione del «Prima».
    Toggle,
    Close,
    Search,
    SaveCurrent,
    Row(usize),
    Edit(usize),
    Delete(usize),
    ConfirmDelete(usize),
    CancelDelete,
    /// Campo del modulo: 0 = nome (o primo segnaposto), 1 = testo (o secondo segnaposto), …
    Field(usize),
    Submit,
    Cancel,
}

enum Mode {
    List,
    /// Nome per il testo del «Prima».
    Save { name: LineEdit },
    Edit { old: String, name: LineEdit, text: Box<Editor>, field: usize },
    Fill { name: String, fields: Vec<(String, LineEdit)>, at: usize },
}

/// Stato del pannello.
pub(super) struct LibraryView {
    open: bool,
    /// I tasti vanno al pannello.
    focus: bool,
    lib: SnippetLibrary,
    mode: Mode,
    search: LineEdit,
    /// Posizione nell'elenco filtrato.
    selected: usize,
    /// Riga in attesa di conferma dell'eliminazione (nome).
    deleting: Option<String>,
    error: Option<String>,
    notice: Option<String>,
    scroll: f32,
    max_scroll: f32,
    rect: Rect,
    /// Area del testo in modifica (vuota fuori da quel modulo).
    text_rect: Rect,
    dragging: bool,
    /// Primo surrogato in attesa del secondo.
    high: Option<u16>,
    caret: Option<(f32, f32, f32)>,
}

impl Default for LibraryView {
    fn default() -> Self {
        Self {
            open: false,
            focus: false,
            lib: SnippetLibrary::new(),
            mode: Mode::List,
            search: LineEdit::default(),
            selected: 0,
            deleting: None,
            error: None,
            notice: None,
            scroll: 0.0,
            max_scroll: 0.0,
            rect: Rect::default(),
            text_rect: Rect::default(),
            dragging: false,
            high: None,
            caret: None,
        }
    }
}

impl LibraryView {
    pub(super) fn is_open(&self) -> bool {
        self.open
    }

    /// Apre la scheda «Libreria» (#204): se era chiusa chiede l'elenco del workspace.
    pub(super) fn activate(&mut self) -> Option<PromptOut> {
        self.focus = true;
        if self.open {
            return None;
        }
        self.open = true;
        Some(PromptOut::Library(LibraryOp::Open))
    }

    /// Toglie il fuoco alla libreria senza chiuderla (es. vista temporanea aperta sopra).
    pub(super) fn blur(&mut self) {
        self.focus = false;
    }

    pub(super) fn has_focus(&self) -> bool {
        self.open && self.focus
    }

    pub(super) fn contains(&self, x: f32, y: f32) -> bool {
        self.open && self.rect.contains(x, y)
    }

    pub(super) fn caret_point(&self) -> Option<(f32, f32, f32)> {
        self.caret
    }

    /// Fuoco secondo il punto cliccato (il pulsante dell'intestazione lo decide da sé).
    pub(super) fn click_at(&mut self, x: f32, y: f32) {
        self.focus = self.contains(x, y);
    }

    pub(super) fn close(&mut self) {
        self.open = false;
        self.focus = false;
        self.to_list();
        self.rect = Rect::default();
        self.text_rect = Rect::default();
    }

    fn to_list(&mut self) {
        self.mode = Mode::List;
        self.deleting = None;
        self.error = None;
        self.scroll = 0.0;
        self.text_rect = Rect::default();
    }

    fn set_list(&mut self, lib: SnippetLibrary, error: Option<String>, reset: bool) {
        self.lib = lib;
        if reset {
            self.to_list();
            self.notice = None;
            self.search = LineEdit::default();
            self.selected = 0;
        }
        self.error = error;
        self.selected = self.selected.min(self.lib.search(&self.search.text).len().saturating_sub(1));
    }

    fn save_form(&mut self) {
        self.to_list();
        self.notice = None;
        self.mode = Mode::Save { name: LineEdit::default() };
    }

    fn edit_form(&mut self, i: usize) {
        let Some(s) = self.lib.snippets.get(i) else { return };
        let (name, text) = (s.name.clone(), s.text.clone());
        self.to_list();
        self.notice = None;
        self.mode = Mode::Edit {
            old: name.clone(),
            name: LineEdit::new(&name, false),
            text: Box::new(Editor::scratch(&text, SyntaxLang::Plain, false)),
            field: 1,
        };
    }

    fn fill_form(&mut self, name: &str, fields: &[String]) {
        self.to_list();
        self.open = true;
        self.focus = true;
        self.mode = Mode::Fill {
            name: name.to_string(),
            fields: fields.iter().map(|f| (f.clone(), LineEdit::default())).collect(),
            at: 0,
        };
    }

    fn name_at(&self, i: usize) -> Option<String> {
        self.lib.snippets.get(i).map(|s| s.name.clone())
    }

    /// Operazione del modulo aperto.
    fn submit(&self) -> Option<LibraryOp> {
        match &self.mode {
            Mode::List => None,
            Mode::Save { name } => Some(LibraryOp::SaveNew(name.text.clone())),
            Mode::Edit { old, name, text, .. } => {
                Some(LibraryOp::Update { old: old.clone(), name: name.text.clone(), text: text.buf.text() })
            }
            Mode::Fill { name, fields, .. } => Some(LibraryOp::Fill {
                name: name.clone(),
                values: fields.iter().map(|(f, v)| (f.clone(), v.text.clone())).collect(),
            }),
        }
    }

    pub(super) fn hit(&mut self, h: LibHit) -> Option<PromptOut> {
        self.focus = true;
        let op = match h {
            LibHit::Toggle if self.open => {
                self.close();
                None
            }
            LibHit::Toggle => {
                self.open = true;
                Some(LibraryOp::Open)
            }
            LibHit::Close => {
                self.close();
                None
            }
            LibHit::Search => None,
            LibHit::SaveCurrent => {
                self.save_form();
                None
            }
            LibHit::Row(i) => self.name_at(i).map(LibraryOp::Insert),
            LibHit::Edit(i) => {
                self.edit_form(i);
                None
            }
            LibHit::Delete(i) => {
                self.deleting = self.name_at(i);
                None
            }
            LibHit::ConfirmDelete(i) => {
                self.deleting = None;
                self.name_at(i).map(LibraryOp::Delete)
            }
            LibHit::CancelDelete => {
                self.deleting = None;
                None
            }
            LibHit::Field(n) => {
                match &mut self.mode {
                    Mode::Edit { field, .. } => *field = n.min(1),
                    Mode::Fill { fields, at, .. } => *at = n.min(fields.len().saturating_sub(1)),
                    _ => {}
                }
                None
            }
            LibHit::Submit => self.submit(),
            LibHit::Cancel => {
                self.to_list();
                None
            }
        };
        op.map(PromptOut::Library)
    }

    /// Tasto con il fuoco sul pannello. `None`: non è suo (scorciatoie dell'app e dell'editor).
    pub(super) fn key(&mut self, vk: u16, ctrl: bool, shift: bool, alt: bool) -> Option<(KeyOut, Vec<PromptOut>)> {
        if !self.has_focus() {
            return None;
        }
        // AltGr (= Ctrl+Alt) produce caratteri.
        if ctrl && alt {
            return Some((KeyOut::Char, Vec::new()));
        }
        // Prefix, chiusura della tab e zoom restano dell'app.
        if alt || (ctrl && matches!(vk, 0x42 | 0x57 | 0xBC | 0xBB | 0xBD | 0x30)) {
            return None;
        }
        let mut ops = Vec::new();
        let out = match &mut self.mode {
            Mode::List => self.list_key(vk, ctrl, shift, &mut ops),
            Mode::Save { name } => match vk {
                VK_ESCAPE => {
                    self.to_list();
                    KeyOut::Done
                }
                VK_RETURN => {
                    ops.extend(self.submit());
                    KeyOut::Done
                }
                0x53 if ctrl => {
                    ops.extend(self.submit());
                    KeyOut::Done
                }
                _ => line_key(name, vk, ctrl, shift),
            },
            Mode::Edit { name, text, field, .. } => match vk {
                VK_ESCAPE => {
                    self.to_list();
                    KeyOut::Done
                }
                VK_RETURN | 0x53 if ctrl => {
                    ops.extend(self.submit());
                    KeyOut::Done
                }
                VK_TAB | VK_RETURN if *field == 0 => {
                    *field = 1;
                    KeyOut::Done
                }
                VK_TAB if shift => {
                    *field = 0;
                    KeyOut::Done
                }
                _ if *field == 0 => line_key(name, vk, ctrl, shift),
                _ => match text.key(vk, ctrl, shift, false) {
                    KeyOut::Char => KeyOut::Char,
                    _ => KeyOut::Done,
                },
            },
            Mode::Fill { fields, at, .. } => {
                let n = fields.len().max(1);
                match vk {
                    VK_ESCAPE => {
                        self.to_list();
                        KeyOut::Done
                    }
                    VK_RETURN if ctrl || *at + 1 >= n => {
                        ops.extend(self.submit());
                        KeyOut::Done
                    }
                    VK_TAB if shift => {
                        *at = (*at + n - 1) % n;
                        KeyOut::Done
                    }
                    VK_TAB | VK_RETURN => {
                        *at = (*at + 1) % n;
                        KeyOut::Done
                    }
                    VK_UP => {
                        *at = at.saturating_sub(1);
                        KeyOut::Done
                    }
                    VK_DOWN => {
                        *at = (*at + 1).min(n - 1);
                        KeyOut::Done
                    }
                    _ => fields.get_mut(*at).map_or(KeyOut::Done, |(_, e)| line_key(e, vk, ctrl, shift)),
                }
            }
        };
        Some((out, ops.into_iter().map(PromptOut::Library).collect()))
    }

    fn list_key(&mut self, vk: u16, ctrl: bool, shift: bool, ops: &mut Vec<LibraryOp>) -> KeyOut {
        let found = self.lib.search(&self.search.text);
        match vk {
            VK_ESCAPE if self.deleting.is_some() => self.deleting = None,
            VK_ESCAPE => self.close(),
            VK_UP => self.select(self.selected.saturating_sub(1)),
            VK_DOWN => self.select((self.selected + 1).min(found.len().saturating_sub(1))),
            VK_RETURN => ops.extend(found.get(self.selected).and_then(|&i| self.name_at(i)).map(LibraryOp::Insert)),
            0x53 if ctrl => self.save_form(),
            _ => {
                let before = self.search.text.clone();
                let out = line_key(&mut self.search, vk, ctrl, shift);
                if self.search.text != before {
                    self.search_changed();
                }
                return out;
            }
        }
        KeyOut::Done
    }

    fn select(&mut self, i: usize) {
        self.selected = i;
        // La riga scelta resta a vista.
        let top = i as f32 * ROW_H;
        let view = (self.rect.h - list_top()).max(ROW_H);
        self.scroll = self.scroll.clamp((top + ROW_H - view).max(0.0), top);
    }

    fn search_changed(&mut self) {
        self.selected = 0;
        self.scroll = 0.0;
        self.deleting = None;
    }

    /// Carattere scritto con il fuoco sul pannello; false se non è suo.
    pub(super) fn char_unit(&mut self, unit: u16) -> bool {
        if !self.has_focus() {
            return false;
        }
        if let Mode::Edit { text, field: 1, .. } = &mut self.mode {
            text.char_unit(unit);
            return true;
        }
        let c = match unit {
            0xD800..=0xDBFF => {
                self.high = Some(unit);
                return true;
            }
            0xDC00..=0xDFFF => {
                self.high.take().and_then(|h| char::decode_utf16([h, unit]).next().and_then(Result::ok))
            }
            _ => char::from_u32(unit as u32),
        };
        let Some(c) = c else { return true };
        match &mut self.mode {
            Mode::List => {
                if self.search.char(c) {
                    self.search_changed();
                }
            }
            Mode::Save { name } | Mode::Edit { name, .. } => {
                name.char(c);
            }
            Mode::Fill { fields, at, .. } => {
                if let Some((_, e)) = fields.get_mut(*at) {
                    e.char(c);
                }
            }
        }
        true
    }

    /// Pressione sul testo in modifica: selezione o barra di scorrimento.
    pub(super) fn text_press(&mut self, x: f32, y: f32) -> Option<TextDrag> {
        if !self.text_rect.contains(x, y) {
            return None;
        }
        let Mode::Edit { text, field, .. } = &mut self.mode else { return None };
        *field = 1;
        let drag = text.text_mouse_down(x, y, false);
        self.dragging = drag.is_some();
        drag
    }

    /// Trascinamento iniziato da [`LibraryView::text_press`]; false se è di qualcun altro.
    pub(super) fn drag(&mut self, drag: TextDrag, x: f32, y: f32) -> bool {
        if !self.dragging || !self.open {
            return false;
        }
        if let Mode::Edit { text, .. } = &mut self.mode {
            text.text_mouse_drag(drag, x, y);
        }
        true
    }

    pub(super) fn wheel(&mut self, x: f32, y: f32, delta: i32, horizontal: bool) -> bool {
        if !self.contains(x, y) {
            return false;
        }
        if self.text_rect.contains(x, y)
            && let Mode::Edit { text, .. } = &mut self.mode
        {
            text.wheel(x, y, delta, horizontal);
        } else {
            self.scroll = (self.scroll - delta as f32 / 120.0 * ROW_H).clamp(0.0, self.max_scroll);
        }
        true
    }

    /// Disegna il pannello in `r` e restituisce le zone cliccabili.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw(
        &mut self,
        d: &mut Draw,
        t: &Theme,
        et: &Theme,
        r: Rect,
        focused: bool,
        hover: Option<(f32, f32)>,
        zoom: f32,
    ) -> Vec<(LibHit, Rect)> {
        let mut hits = Vec::new();
        self.caret = None;
        if !self.open || r.w <= 0.0 || r.h <= 0.0 {
            self.rect = Rect::default();
            return hits;
        }
        self.rect = r;
        self.text_rect = Rect::default();
        let o = tones(t);
        d.push_clip(r.x, r.y, r.w, r.h);
        d.fill(r.x, r.y, r.w, r.h, hex(t.bg));
        d.fill(r.x, r.y, r.w, HEAD_H, hex(o.chrome));
        d.fill(r.x, r.y + HEAD_H - 1.0, r.w, 1.0, hex(o.border));
        let title = match &self.mode {
            Mode::List => tr("Libreria").to_string(),
            Mode::Save { .. } => tr("Nuovo prompt nella libreria").to_string(),
            Mode::Edit { old, .. } => fill("Modifica «{}»", &[old]),
            Mode::Fill { name, .. } => fill("Compila i segnaposto di «{}»", &[name]),
        };
        let close = Rect::new(r.x + r.w - PAD - 22.0, r.y + 2.0, 22.0, HEAD_H - 4.0);
        d.push_clip(r.x, r.y, (close.x - r.x - 4.0).max(0.0), HEAD_H);
        d.ui_text_sized(&title, r.x + PAD, style::center_y(r.y, HEAD_H, 18.0), r.w, 20.0, hex(t.fg), style::FONT_SMALL, true);
        d.pop_clip();
        widgets::close_glyph(d, t, close, Zone::Chrome, hover.is_some_and(|(x, y)| close.contains(x, y)));
        hits.push((LibHit::Close, close));

        let x = r.x + PAD;
        let w = (r.w - 2.0 * PAD).max(0.0);
        let mut y = r.y + HEAD_H + GAP;
        let focus = focused && self.focus;
        let mut caret = None;
        let button = |d: &mut Draw, br: Rect, label: &str, style: Style| {
            let hov = hover.is_some_and(|(x, y)| br.contains(x, y));
            widgets::draw_button(d, t, br, label, style, true, hov, false);
        };
        match &mut self.mode {
            Mode::List => {
                let sr = Rect::new(x, y, w, FIELD_H);
                if let Some(c) = text_field(d, t, sr, &mut self.search, focus, hover, tr("Cerca nella libreria")) {
                    caret = Some(c);
                }
                hits.push((LibHit::Search, sr));
                y += FIELD_H + GAP;
                let label = tr("Salva il testo corrente");
                let br = Rect::new(x, y, (d.r.ui_text_width(label) + 24.0).min(w), BTN_H);
                button(d, br, label, Style::Primary);
                hits.push((LibHit::SaveCurrent, br));
                y += BTN_H + GAP;
                for (text, color) in [(&self.error, t.err), (&self.notice, t.warn)] {
                    if let Some(text) = text {
                        y += wrapped(d, text, x, y, w, color);
                    }
                }
                let area = Rect::new(r.x, y, r.w, (r.y + r.h - y).max(0.0));
                let found = self.lib.search(&self.search.text);
                self.max_scroll = (found.len() as f32 * ROW_H - area.h).max(0.0);
                self.scroll = self.scroll.clamp(0.0, self.max_scroll);
                if found.is_empty() {
                    let msg = if self.lib.is_empty() {
                        tr("La libreria è vuota: scrivi un prompt nel «Prima» e salvalo con un nome.")
                    } else {
                        tr("Nessun prompt corrisponde alla ricerca.")
                    };
                    wrapped(d, msg, x, y, w, t.muted);
                }
                d.push_clip(area.x, area.y, area.w, area.h);
                for (k, &i) in found.iter().enumerate() {
                    let ry = area.y + k as f32 * ROW_H - self.scroll;
                    if ry + ROW_H <= area.y || ry >= area.y + area.h {
                        continue;
                    }
                    let s = &self.lib.snippets[i];
                    let row = Rect::new(area.x, ry, area.w, ROW_H);
                    let hov = hover.is_some_and(|(x, y)| area.contains(x, y) && row.contains(x, y));
                    if k == self.selected || hov {
                        d.fill(row.x, row.y, row.w, row.h, hex(t.accent).with_alpha(if hov { 0.14 } else { 0.08 }));
                    }
                    let asking = self.deleting.as_deref() == Some(s.name.as_str());
                    // I pulsanti e la riga rispondono solo se interamente a vista.
                    let whole = ry >= area.y && ry + ROW_H <= area.y + area.h;
                    let buttons = if asking {
                        [(LibHit::CancelDelete, tr("Annulla"), Style::Normal), (LibHit::ConfirmDelete(i), tr("Elimina"), Style::Primary)]
                    } else {
                        [(LibHit::Delete(i), tr("Elimina"), Style::Normal), (LibHit::Edit(i), tr("Modifica"), Style::Normal)]
                    };
                    if whole {
                        hits.push((LibHit::Row(i), row));
                    }
                    let mut right = row.x + row.w - PAD;
                    for (hit, label, style) in buttons {
                        let bw = d.r.ui_text_width(label) + 16.0;
                        let br = Rect::new(right - bw, ry + (ROW_H - BTN_H) / 2.0, bw, BTN_H);
                        button(d, br, label, style);
                        if whole {
                            hits.push((hit, br));
                        }
                        right = br.x - 4.0;
                    }
                    let tw = (right - x - 4.0).max(0.0);
                    let first = if asking {
                        fill("Eliminare «{}»?", &[&s.name])
                    } else {
                        s.text.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("").chars().take(200).collect()
                    };
                    d.push_clip(x, ry, tw, ROW_H);
                    d.ui_text_sized(&s.name, x, ry + 4.0, tw + 8.0, 20.0, hex(t.fg), style::FONT_BODY, true);
                    d.ui_text_sized(&first, x, ry + 23.0, tw + 800.0, 18.0, hex(if asking { t.warn } else { t.muted }), style::FONT_SMALL, false);
                    d.pop_clip();
                }
                d.pop_clip();
            }
            Mode::Save { name } => {
                y += label(d, t, tr("Nome"), x, y, w);
                let fr = Rect::new(x, y, w, FIELD_H);
                caret = text_field(d, t, fr, name, focus, hover, "");
                hits.push((LibHit::Field(0), fr));
                y += FIELD_H + GAP;
                if let Some(e) = &self.error {
                    y += wrapped(d, e, x, y, w, t.err);
                }
                form_buttons(d, t, x, y, tr("Salva"), hover, &mut hits);
            }
            Mode::Edit { name, text, field, .. } => {
                y += label(d, t, tr("Nome"), x, y, w);
                let fr = Rect::new(x, y, w, FIELD_H);
                caret = text_field(d, t, fr, name, focus && *field == 0, hover, "");
                hits.push((LibHit::Field(0), fr));
                y += FIELD_H + GAP;
                y += label(d, t, tr("Testo"), x, y, w);
                let error_h = if self.error.is_some() { 2.0 * LABEL_H } else { 0.0 };
                let below = error_h + BTN_H + 2.0 * GAP;
                let area = Rect::new(x, y, w, (r.y + r.h - y - below).max(0.0));
                self.text_rect = area;
                text.draw_area(d, area, t, et, focus && *field == 1, hover, zoom);
                d.outline(area.x, area.y, area.w, area.h, hex(if *field == 1 { t.accent } else { o.border_strong }), 1.0);
                if focus && *field == 1 {
                    caret = text.text_caret();
                }
                y += area.h + GAP;
                if let Some(e) = &self.error {
                    y += wrapped(d, e, x, y, w, t.err);
                }
                form_buttons(d, t, x, y, tr("Salva"), hover, &mut hits);
            }
            Mode::Fill { fields, at, .. } => {
                y += wrapped(d, tr("Un campo vuoto lascia il segnaposto nel testo."), x, y, w, t.muted);
                let area = Rect::new(r.x, y, r.w, (r.y + r.h - y - BTN_H - 2.0 * GAP).max(0.0));
                let step = LABEL_H + FIELD_H + GAP;
                self.max_scroll = (fields.len() as f32 * step - area.h).max(0.0);
                // Il campo con il fuoco resta a vista.
                let top = *at as f32 * step;
                self.scroll = self.scroll.clamp((top + step - area.h).min(top).max(0.0), top).min(self.max_scroll);
                d.push_clip(area.x, area.y, area.w, area.h);
                for (n, (field, edit)) in fields.iter_mut().enumerate() {
                    let fy = area.y + n as f32 * step - self.scroll;
                    if fy + step <= area.y || fy >= area.y + area.h {
                        continue;
                    }
                    label(d, t, field, x, fy, w);
                    let fr = Rect::new(x, fy + LABEL_H, w, FIELD_H);
                    if let Some(c) = text_field(d, t, fr, edit, focus && n == *at, hover, "") {
                        caret = Some(c);
                    }
                    if fr.y >= area.y && fr.y + fr.h <= area.y + area.h {
                        hits.push((LibHit::Field(n), fr));
                    }
                }
                d.pop_clip();
                y = area.y + area.h + GAP;
                form_buttons(d, t, x, y, tr("Inserisci"), hover, &mut hits);
            }
        }
        self.caret = caret;
        d.pop_clip();
        clip_areas(&mut hits, 0, r);
        hits
    }
}

/// Altezza sopra l'elenco: intestazione, ricerca e «Salva il testo corrente».
fn list_top() -> f32 {
    HEAD_H + GAP + FIELD_H + GAP + BTN_H + GAP
}

fn line_key(edit: &mut LineEdit, vk: u16, ctrl: bool, shift: bool) -> KeyOut {
    match edit.key(vk, ctrl, shift) {
        crate::boundary::ui::form::EditKey::Char => KeyOut::Char,
        _ => KeyOut::Done,
    }
}

fn label(d: &mut Draw, t: &Theme, text: &str, x: f32, y: f32, w: f32) -> f32 {
    d.push_clip(x, y, w, LABEL_H);
    d.ui_text_sized(text, x, y, w + 8.0, 18.0, hex(t.muted), style::FONT_SMALL, false);
    d.pop_clip();
    LABEL_H
}

/// Messaggio su più righe, andando a capo fra le parole; restituisce l'altezza usata.
fn wrapped(d: &mut Draw, text: &str, x: f32, y: f32, w: f32, color: u32) -> f32 {
    let mut lines: Vec<String> = Vec::new();
    for word in text.split_whitespace() {
        match lines.last_mut() {
            Some(l) if d.r.ui_text_width(&format!("{l} {word}")) <= w => {
                l.push(' ');
                l.push_str(word);
            }
            _ => lines.push(word.to_string()),
        }
    }
    d.push_clip(x, y, w, lines.len() as f32 * LABEL_H);
    for (n, line) in lines.iter().enumerate() {
        d.ui_text(line, x, y + n as f32 * LABEL_H, w + 8.0, 18.0, hex(color));
    }
    d.pop_clip();
    lines.len() as f32 * LABEL_H + 4.0
}

/// Campo a una riga con caret e selezione; restituisce il caret se ha il fuoco.
fn text_field(
    d: &mut Draw,
    t: &Theme,
    r: Rect,
    edit: &mut LineEdit,
    focused: bool,
    hover: Option<(f32, f32)>,
    placeholder: &str,
) -> Option<(f32, f32, f32)> {
    let hov = hover.is_some_and(|(x, y)| r.contains(x, y));
    widgets::field_box(d, t, r, FieldLook { focused, hover: hov, error: false });
    let view = (r.w - 12.0).max(0.0);
    edit.keep_visible(view, &|s| d.r.ui_text_width(s));
    let tx = r.x + 6.0 - edit.scroll;
    let ty = style::center_y(r.y, r.h, 18.0);
    d.push_clip(r.x + 2.0, r.y, (r.w - 4.0).max(0.0), r.h);
    if edit.text.is_empty() && !focused {
        d.ui_text(placeholder, r.x + 6.0, ty, view, 20.0, hex(t.muted));
    }
    let (a, b) = edit.sel();
    if focused && a < b {
        let xa = d.r.ui_text_width(&edit.text[..a]);
        let xb = d.r.ui_text_width(&edit.text[..b]);
        d.fill(tx + xa, r.y + 4.0, xb - xa, r.h - 8.0, hex(t.accent).with_alpha(0.35));
    }
    d.ui_text(&edit.text, tx, ty, 8000.0, 20.0, hex(t.fg));
    let caret = focused.then(|| {
        let cx = tx + d.r.ui_text_width(&edit.text[..edit.caret]);
        d.fill(cx, r.y + 5.0, 1.0, r.h - 10.0, hex(t.fg));
        (cx, r.y + 5.0, r.h - 10.0)
    });
    d.pop_clip();
    caret
}

fn form_buttons(d: &mut Draw, t: &Theme, x: f32, y: f32, ok: &str, hover: Option<(f32, f32)>, hits: &mut Vec<(LibHit, Rect)>) {
    let mut x = x;
    for (hit, label, style) in [(LibHit::Submit, ok, Style::Primary), (LibHit::Cancel, tr("Annulla"), Style::Normal)] {
        let br = Rect::new(x, y, d.r.ui_text_width(label) + 24.0, BTN_H);
        let hov = hover.is_some_and(|(x, y)| br.contains(x, y));
        widgets::draw_button(d, t, br, label, style, true, hov, false);
        hits.push((hit, br));
        x += br.w + GAP;
    }
}

/// Evidenzia nel «Prima» i segnaposto ancora da compilare, fuori dal materiale incollato.
pub(super) fn draw_unfilled(d: &mut Draw, t: &Theme, editor: &Editor, pasted: &[Range<usize>]) {
    let g = editor.geo;
    if g.line_h <= 0.0 || g.cw <= 0.0 || g.text.w <= 0.0 {
        return;
    }
    let text = editor.buf.text();
    if !text.contains("{{") {
        return;
    }
    let fill = crate::entity::style::MarkTone::of(t).variable_fill;
    d.push_clip(g.text.x + g.gutter, g.text.y, (g.text.w - g.gutter).max(0.0), g.text.h);
    for range in snippets::unfilled(&text) {
        if pasted.iter().any(|p| p.start < range.end && range.start < p.end) {
            continue;
        }
        let line = text[..range.start].matches('\n').count();
        let start = text[..range.start].rfind('\n').map_or(0, |i| i + 1);
        let Some(line_text) = editor.buf.lines.get(line) else { continue };
        // Un segnaposto a cavallo di due righe si evidenzia sulla prima.
        let (s, e) = ((range.start - start).min(line_text.len()), (range.end - start).min(line_text.len()));
        for (row, seg) in editor.screen_segments(line) {
            let a = s.max(seg.start);
            let b = e.min(seg.end);
            if b <= a {
                continue;
            }
            let y = g.text.y + row as f32 * g.line_h - editor.scroll_y;
            if y + g.line_h < g.text.y || y > g.text.y + g.text.h {
                continue;
            }
            let v0 = vcol(line_text, seg.start);
            let x = g.text.x + g.gutter - editor.scroll_x + vcol(line_text, a).saturating_sub(v0) as f32 * g.cw;
            let w = (vcol(line_text, b) - vcol(line_text, a)) as f32 * g.cw;
            // Variabile: pillola `accentSoft` (#205).
            d.fill_round(x - 1.0, y + 2.0, w + 2.0, (g.line_h - 4.0).max(4.0), 3.0, hex(fill));
        }
    }
    d.pop_clip();
}

/// Il testo da inserire fra `before` e `after`, andando a capo se sono attaccati ad altro testo.
fn separated(before: Option<char>, text: &str, after: Option<char>) -> String {
    let mut out = String::new();
    if before.is_some_and(|c| !c.is_whitespace()) && !text.starts_with('\n') {
        out.push('\n');
    }
    out.push_str(text);
    if after.is_some_and(|c| !c.is_whitespace()) && !text.ends_with('\n') {
        out.push('\n');
    }
    out
}

impl Editor {
    pub(super) fn prompt_library_key(&mut self, vk: u16, ctrl: bool, shift: bool, alt: bool) -> Option<(KeyOut, Vec<PromptOut>)> {
        self.prompt.as_deref_mut()?.library.key(vk, ctrl, shift, alt)
    }

    pub(super) fn prompt_library_char(&mut self, unit: u16) -> bool {
        self.prompt.as_deref_mut().is_some_and(|p| p.library.char_unit(unit))
    }

    /// Inserisce `text` al cursore del «Prima» in un solo passo di annulla, senza cancellare la
    /// selezione; il testo conta come scritto a mano (le variabili si espandono).
    fn insert_prompt_snippet(&mut self, text: &str) {
        let text = text.replace("\r\n", "\n").replace('\r', "\n");
        let old = self.buf.text();
        let (_, at) = self.buf.sel();
        let byte = pos_to_byte(&old, at);
        let text = separated(old[..byte].chars().next_back(), &text, old[byte..].chars().next());
        if let Some(p) = self.prompt.as_deref_mut() {
            p.sync_text(&old);
        }
        self.buf.edit(at, at, &text, EditKind::Other);
        let new = self.buf.text();
        if let Some(p) = self.prompt.as_deref_mut() {
            p.sync_text(&new);
        }
        self.ensure_visible();
    }
}

impl Explorer {
    /// Chiude il pannello della libreria nella finestra del prompt, se era aperto.
    pub fn close_prompt_library(&mut self) {
        self.each_library(|v| v.close());
    }

    /// Il pannello della libreria è aperto nella finestra del prompt.
    pub fn prompt_library_open(&mut self) -> bool {
        let mut open = false;
        self.each_prompt_editor_mut(|e| open |= e.prompt.as_deref().is_some_and(|p| p.library.is_open()));
        open
    }

    fn each_library(&mut self, mut f: impl FnMut(&mut LibraryView)) {
        self.each_prompt_editor_mut(|e| {
            if let Some(p) = e.prompt.as_deref_mut() {
                f(&mut p.library);
            }
        });
    }

    /// Elenco del workspace; con `reset` il pannello torna all'elenco con la ricerca vuota.
    pub fn set_prompt_library(&mut self, lib: &SnippetLibrary, error: Option<String>, reset: bool) {
        self.each_library(|v| v.set_list(lib.clone(), error.clone(), reset));
    }

    /// Operazione riuscita: torna all'elenco aggiornato, con un eventuale avviso.
    pub fn prompt_library_done(&mut self, lib: &SnippetLibrary, notice: Option<String>) {
        self.each_library(|v| {
            v.to_list();
            v.set_list(lib.clone(), None, false);
            v.notice = notice.clone();
        });
    }

    /// Operazione rifiutata: il modulo resta com'è, con il motivo.
    pub fn prompt_library_error(&mut self, message: &str) {
        self.each_library(|v| v.error = Some(message.to_string()));
    }

    /// Chiede i valori dei segnaposto di `name`.
    pub fn prompt_library_fill(&mut self, name: &str, fields: &[String]) {
        self.each_library(|v| v.fill_form(name, fields));
    }

    /// Inserisce il testo nel «Prima» della finestra `c` e chiude il pannello.
    pub fn insert_prompt_snippet(&mut self, c: Console, text: &str) -> bool {
        self.with_console_mut(c, |e| {
            if e.prompt.is_none() {
                return false;
            }
            e.insert_prompt_snippet(text);
            if let Some(p) = e.prompt.as_deref_mut() {
                p.library.close();
            }
            true
        })
        .unwrap_or(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view() -> LibraryView {
        let mut lib = SnippetLibrary::new();
        lib.create("Bug", "Correggi {{bug}}").unwrap();
        lib.create("Test", "Scrivi i test").unwrap();
        let mut v = LibraryView::default();
        assert_eq!(v.hit(LibHit::Toggle), Some(PromptOut::Library(LibraryOp::Open)));
        v.set_list(lib, None, true);
        v
    }

    fn press(v: &mut LibraryView, vk: u16) -> Vec<PromptOut> {
        v.key(vk, false, false, false).expect("tasto del pannello").1
    }

    fn type_text(v: &mut LibraryView, s: &str) {
        for u in s.encode_utf16() {
            assert!(v.char_unit(u));
        }
    }

    fn op(o: LibraryOp) -> Vec<PromptOut> {
        vec![PromptOut::Library(o)]
    }

    #[test]
    fn closed_or_unfocused_panel_takes_no_keys() {
        let mut v = LibraryView::default();
        assert!(v.key(VK_RETURN, false, false, false).is_none() && !v.char_unit(u16::from(b'a')));
        let mut v = view();
        v.click_at(-10.0, -10.0);
        assert!(!v.has_focus() && v.key(VK_DOWN, false, false, false).is_none());
    }

    #[test]
    fn search_arrows_and_enter_insert_the_chosen_snippet() {
        let mut v = view();
        assert!(press(&mut v, VK_RETURN) == op(LibraryOp::Insert("Bug".into())));
        press(&mut v, VK_DOWN);
        press(&mut v, VK_DOWN);
        assert_eq!(press(&mut v, VK_RETURN), op(LibraryOp::Insert("Test".into())));
        type_text(&mut v, "bug");
        assert_eq!(press(&mut v, VK_RETURN), op(LibraryOp::Insert("Bug".into())));
        type_text(&mut v, "zzz");
        assert!(press(&mut v, VK_RETURN).is_empty(), "nessun risultato: non si inserisce niente");
        press(&mut v, VK_ESCAPE);
        assert!(!v.is_open());
    }

    #[test]
    fn save_form_asks_for_a_name_and_keeps_it_on_error() {
        let mut v = view();
        v.hit(LibHit::SaveCurrent);
        type_text(&mut v, "Mio");
        assert_eq!(press(&mut v, VK_RETURN), op(LibraryOp::SaveNew("Mio".into())));
        v.error = Some("x".into());
        assert_eq!(v.hit(LibHit::Submit), Some(PromptOut::Library(LibraryOp::SaveNew("Mio".into()))));
        press(&mut v, VK_ESCAPE);
        assert!(matches!(v.mode, Mode::List) && v.error.is_none() && v.is_open());
    }

    #[test]
    fn edit_form_updates_name_and_text() {
        let mut v = view();
        v.hit(LibHit::Edit(0));
        type_text(&mut v, "> ");
        v.hit(LibHit::Field(0));
        type_text(&mut v, "2");
        assert_eq!(
            v.hit(LibHit::Submit),
            Some(PromptOut::Library(LibraryOp::Update { old: "Bug".into(), name: "Bug2".into(), text: "> Correggi {{bug}}".into() }))
        );
    }

    #[test]
    fn delete_needs_confirmation() {
        let mut v = view();
        assert_eq!(v.hit(LibHit::Delete(1)), None);
        assert_eq!(v.deleting.as_deref(), Some("Test"));
        assert_eq!(v.hit(LibHit::CancelDelete), None);
        assert!(v.deleting.is_none());
        v.hit(LibHit::Delete(1));
        assert_eq!(v.hit(LibHit::ConfirmDelete(1)), Some(PromptOut::Library(LibraryOp::Delete("Test".into()))));
    }

    #[test]
    fn fill_form_moves_between_fields_and_submits_on_the_last() {
        let mut v = view();
        v.fill_form("Bug", &["a".into(), "b".into()]);
        type_text(&mut v, "1");
        assert!(press(&mut v, VK_RETURN).is_empty());
        type_text(&mut v, "2");
        let values = BTreeMap::from([("a".to_string(), "1".to_string()), ("b".to_string(), "2".to_string())]);
        assert_eq!(press(&mut v, VK_RETURN), op(LibraryOp::Fill { name: "Bug".into(), values }));
    }

    #[test]
    fn app_shortcuts_are_not_swallowed() {
        let mut v = view();
        for vk in [0x42, 0x57] {
            assert!(v.key(vk, true, false, false).is_none());
        }
        assert!(v.key(VK_UP, false, false, true).is_none());
    }

    #[test]
    fn separators_only_when_touching_other_text() {
        assert_eq!(separated(None, "x", None), "x");
        assert_eq!(separated(Some('\n'), "x", Some(' ')), "x");
        assert_eq!(separated(Some('a'), "x", Some('b')), "\nx\n");
    }

    #[test]
    fn insertion_is_one_undo_step_and_keeps_the_selection_text() {
        let mut e = Editor::scratch("prima dopo", SyntaxLang::Plain, false);
        e.buf.select_all();
        e.insert_prompt_snippet("uno\r\ndue");
        assert_eq!(e.buf.text(), "prima dopo\nuno\ndue");
        assert!(e.buf.undo());
        assert_eq!(e.buf.text(), "prima dopo");
    }
}
