//! Popup centrato «Cerca» (doppio `Shift` o `find-file`, docs/PIANO-RICERCA-E-INDICE.md §5.A.3),
//! sul modello di `launcher.rs`: un campo di ricerca e un'unica lista in due sezioni.
//! - **File**: nomi dei file del workspace (fuzzy), con icona del tipo, caratteri trovati
//!   evidenziati, cartella attenuata, etichetta «non salvato». Con la sezione del testo se ne
//!   mostrano i primi [`FILES_COLLAPSED`] e una riga «altri N file» che apre il resto.
//! - **Testo nei file**: una riga per file che contiene il testo cercato, con il numero di
//!   occorrenze e la prima riga trovata; si riempie man mano che la ricerca procede. Compare
//!   solo quando chi lo usa avvia la ricerca nel testo (`set_texts` con uno stato diverso da
//!   `Off`).
//!
//! `↑`/`↓`/PgSu/PgGiù scelgono, `Tab` salta all'altra sezione, `Invio` o doppio click aprono, `Esc`
//! chiude. Piè di pagina: percorso della voce scelta e nota «indicizzazione…» mentre l'elenco dei
//! file è ancora parziale.
//!
//! Solo disegno e input: i risultati li calcola chi lo usa (`control/app/file_finder_glue.rs`).
//! Ondata 1, agente 1g; sezione del testo aggiunta dopo l'ondata 4.

use crate::boundary::platform::gfx::{Draw, hex};
use crate::boundary::ui::icons::{DocGlyph, doc_glyph, doc_glyph_color};
use crate::boundary::ui::text_finder::draw_marked;
use crate::entity::i18n::{fill, tr};
use crate::entity::keys::{VK_DOWN, VK_END, VK_ESCAPE, VK_HOME, VK_NEXT, VK_PRIOR, VK_RETURN, VK_TAB, VK_UP};
use crate::entity::layout::Rect;
use crate::entity::theme::Theme;

const VK_BACK: u16 = 0x08;
const MAX_W: f32 = 760.0;
const ROW_H: f32 = 28.0;
const SEARCH_H: f32 = 48.0;
const FOOTER_H: f32 = 30.0;
const MAX_ROWS: usize = 14;
/// File mostrati prima della riga «altri N file» quando c'è anche la sezione del testo.
pub const FILES_COLLAPSED: usize = 6;
/// Larghezza del pulsante ✕ a destra del campo di ricerca.
const CLOSE_W: f32 = 30.0;

/// Voce della sezione dei file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FinderItem {
    /// Percorso relativo al workspace (`/`), o titolo per i documenti senza file.
    pub label: String,
    /// Documento non salvato (modificato o senza file).
    pub unsaved: bool,
    /// Byte di `label` da evidenziare (crescenti).
    pub positions: Vec<u32>,
}

/// Voce della sezione del testo: un file con il testo cercato.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TextItem {
    /// Percorso relativo al workspace (`/`), o titolo per i documenti senza file.
    pub label: String,
    /// Documento non salvato (cercato in memoria).
    pub unsaved: bool,
    /// Occorrenze trovate nel file.
    pub count: u32,
    /// Prima riga con l'occorrenza (accorciata) e byte da evidenziare.
    pub line_text: String,
    pub span: (u32, u32),
}

/// Stato della ricerca nel testo.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum TextState {
    /// Nessuna ricerca nel testo (query troppo corta): solo la sezione dei file.
    #[default]
    Off,
    /// In corso: file verificati su quelli da verificare.
    Searching { scanned: u32, total: u32 },
    /// Finita: occorrenze trovate (`capped` = tetto raggiunto, ce ne possono essere altre).
    Done { hits: usize, capped: bool },
    Error(String),
}

/// Voce scelta: indice in `items` o in `texts`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pick {
    File(usize),
    Text(usize),
}

/// Esito di un evento.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FinderEvent {
    None,
    /// Solo da ridisegnare.
    Redraw,
    /// Testo cambiato: ricalcolare l'elenco (`set_items`) e la ricerca nel testo (`set_texts`).
    QueryChanged,
    Open(Pick),
    Close,
}

/// Riga della lista.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Row {
    FilesHeader,
    File(usize),
    /// «altri N file» (sezione dei file chiusa).
    More(usize),
    TextHeader,
    Text(usize),
}

impl Row {
    fn selectable(self) -> bool {
        !matches!(self, Row::FilesHeader | Row::TextHeader)
    }

    fn in_text(self) -> bool {
        matches!(self, Row::TextHeader | Row::Text(_))
    }
}

#[derive(Default)]
pub struct FileFinder {
    query: String,
    items: Vec<FinderItem>,
    /// Voci che corrispondono in tutto (l'elenco ne mostra al più ~100).
    total: usize,
    /// L'elenco dei file è ancora incompleto (scoperta in corso).
    partial: bool,
    texts: Vec<TextItem>,
    text_state: TextState,
    /// Sezione dei file aperta per intero («altri N file» scelto).
    expanded: bool,
    sel: Option<Row>,
    /// Prima riga visibile (indice in `layout`).
    scroll: usize,
    hover: Option<Row>,
}

/// Divide `name` (che inizia al byte `offset` di `label`) in tratti (testo, evidenziato).
fn runs(name: &str, offset: usize, positions: &[u32]) -> Vec<(String, bool)> {
    let mut out: Vec<(String, bool)> = Vec::new();
    for (i, ch) in name.char_indices() {
        let hit = positions.contains(&((offset + i) as u32));
        match out.last_mut() {
            Some((s, h)) if *h == hit => s.push(ch),
            _ => out.push((ch.to_string(), hit)),
        }
    }
    out
}

/// Segno del tipo di file dall'estensione.
fn glyph_for(name: &str) -> DocGlyph {
    let ext = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    match ext.as_str() {
        "md" | "markdown" => DocGlyph::Markdown,
        "http" | "rest" => DocGlyph::Http,
        "sql" => DocGlyph::Sql,
        "png" | "jpg" | "jpeg" | "gif" | "bmp" | "webp" | "ico" | "svg" => DocGlyph::Image,
        "diff" | "patch" => DocGlyph::Diff,
        _ => DocGlyph::Text,
    }
}

/// Elimina l'ultima parola (e gli spazi che la precedono) di `s`.
fn pop_word(s: &mut String) {
    while s.ends_with(char::is_whitespace) {
        s.pop();
    }
    while s.chars().last().is_some_and(|c| !c.is_whitespace()) {
        s.pop();
    }
}

/// Nome del file e cartella di un percorso con `/`.
fn split_label(label: &str) -> (usize, &str, &str) {
    match label.rfind('/') {
        Some(p) => (p + 1, &label[p + 1..], &label[..p]),
        None => (0, label, ""),
    }
}

impl FileFinder {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn query(&self) -> &str {
        &self.query
    }

    /// Righe della lista nell'ordine in cui si disegnano.
    fn layout(&self) -> Vec<Row> {
        let mut rows = Vec::with_capacity(self.items.len() + self.texts.len() + 3);
        if self.text_state == TextState::Off {
            rows.extend((0..self.items.len()).map(Row::File));
            return rows;
        }
        if !self.items.is_empty() {
            rows.push(Row::FilesHeader);
            let shown = if self.expanded { self.items.len() } else { self.items.len().min(FILES_COLLAPSED) };
            rows.extend((0..shown).map(Row::File));
            if shown < self.items.len() {
                rows.push(Row::More(self.items.len() - shown));
            }
        }
        rows.push(Row::TextHeader);
        rows.extend((0..self.texts.len()).map(Row::Text));
        rows
    }

    fn selectables(&self) -> Vec<Row> {
        self.layout().into_iter().filter(|r| r.selectable()).collect()
    }

    /// Nuovo elenco dei file (la scelta torna in cima, la sezione dei file si richiude).
    pub fn set_items(&mut self, items: Vec<FinderItem>, total: usize, partial: bool) {
        self.items = items;
        self.total = total;
        self.partial = partial;
        self.expanded = false;
        self.scroll = 0;
        self.hover = None;
        self.sel = self.selectables().first().copied();
    }

    /// Risultati della ricerca nel testo (una voce per file, nell'ordine di arrivo: le voci già
    /// mostrate non si spostano). La scelta resta dov'è se la voce c'è ancora.
    pub fn set_texts(&mut self, texts: Vec<TextItem>, state: TextState) {
        self.texts = texts;
        self.text_state = state;
        let sels = self.selectables();
        if !self.sel.is_some_and(|s| sels.contains(&s)) {
            self.sel = sels.first().copied();
        }
        let max = self.layout().len().saturating_sub(MAX_ROWS);
        self.scroll = self.scroll.min(max);
        if self.hover.is_some_and(|h| !sels.contains(&h)) {
            self.hover = None;
        }
    }

    pub fn char(&mut self, c: char) -> FinderEvent {
        if c.is_control() {
            return FinderEvent::None;
        }
        self.query.push(c);
        FinderEvent::QueryChanged
    }

    fn rows(&self) -> usize {
        self.layout().len().clamp(1, MAX_ROWS)
    }

    /// Porta la scelta in vista (con l'intestazione della sezione se è la sua prima voce).
    fn scroll_to_sel(&mut self) {
        let layout = self.layout();
        let Some(i) = self.sel.and_then(|s| layout.iter().position(|r| *r == s)) else { return };
        let top = if i > 0 && !layout[i - 1].selectable() { i - 1 } else { i };
        if top < self.scroll {
            self.scroll = top;
        } else if i >= self.scroll + MAX_ROWS {
            self.scroll = i + 1 - MAX_ROWS;
        }
    }

    /// Apre la sezione dei file per intero e sceglie la prima voce prima nascosta.
    fn expand(&mut self) -> FinderEvent {
        self.expanded = true;
        self.sel = Some(Row::File(FILES_COLLAPSED.min(self.items.len().saturating_sub(1))));
        self.scroll_to_sel();
        FinderEvent::Redraw
    }

    /// Effetto di `Invio` (o click) sulla riga.
    fn activate(&mut self, row: Row) -> FinderEvent {
        match row {
            Row::File(i) => FinderEvent::Open(Pick::File(i)),
            Row::Text(i) => FinderEvent::Open(Pick::Text(i)),
            Row::More(_) => self.expand(),
            Row::FilesHeader | Row::TextHeader => FinderEvent::None,
        }
    }

    /// Tasto (Esc, Invio, Tab, frecce, PgSu/PgGiù, Home/Fine, Backspace, Ctrl+Backspace).
    pub fn key(&mut self, vk: u16, ctrl: bool, _shift: bool) -> FinderEvent {
        let sels = self.selectables();
        let n = sels.len();
        match vk {
            VK_ESCAPE => return FinderEvent::Close,
            VK_RETURN => {
                return match self.sel {
                    Some(r) => self.activate(r),
                    None => FinderEvent::None,
                };
            }
            VK_BACK => {
                if self.query.is_empty() {
                    return FinderEvent::None;
                }
                if ctrl {
                    pop_word(&mut self.query);
                } else {
                    self.query.pop();
                }
                return FinderEvent::QueryChanged;
            }
            VK_TAB => {
                // All'altra sezione: dai file (o «altri N file») al testo e viceversa.
                let in_text = self.sel.is_some_and(Row::in_text);
                let Some(&to) = sels.iter().find(|r| r.in_text() != in_text) else { return FinderEvent::None };
                self.sel = Some(to);
                self.scroll_to_sel();
                return FinderEvent::Redraw;
            }
            VK_UP | VK_DOWN | VK_HOME | VK_END | VK_PRIOR | VK_NEXT if n > 0 => {
                let pos = self.sel.and_then(|s| sels.iter().position(|r| *r == s)).unwrap_or(0);
                let to = match vk {
                    VK_HOME => 0,
                    VK_END => n - 1,
                    VK_DOWN => (pos + 1) % n,
                    VK_UP => (pos + n - 1) % n,
                    VK_NEXT => (pos + MAX_ROWS).min(n - 1),
                    _ => pos.saturating_sub(MAX_ROWS),
                };
                self.sel = Some(sels[to]);
                self.scroll_to_sel();
                return FinderEvent::Redraw;
            }
            _ => {}
        }
        FinderEvent::None
    }

    /// Rettangolo del popup nella finestra `bounds` (DIP).
    pub fn rect(&self, bounds: (f32, f32)) -> Rect {
        let w = MAX_W.min(bounds.0 * 0.8).max(200.0).min(bounds.0);
        let h = SEARCH_H + self.rows() as f32 * ROW_H + 8.0 + FOOTER_H;
        let y = (bounds.1 * 0.15).min((bounds.1 - h).max(0.0)).max(10.0);
        Rect::new((bounds.0 - w) / 2.0, y, w, h)
    }

    fn close_rect(&self, bounds: (f32, f32)) -> Rect {
        let r = self.rect(bounds);
        Rect::new(r.x + r.w - 10.0 - CLOSE_W, r.y + 10.0, CLOSE_W, SEARCH_H - 18.0)
    }

    /// Riga sotto (x, y).
    fn row_at(&self, x: f32, y: f32, bounds: (f32, f32)) -> Option<Row> {
        let r = self.rect(bounds);
        let top = r.y + SEARCH_H;
        if !r.contains(x, y) || y < top {
            return None;
        }
        let k = ((y - top) / ROW_H) as usize;
        if k >= self.rows() {
            return None;
        }
        self.layout().get(self.scroll + k).copied()
    }

    pub fn mouse_move(&mut self, x: f32, y: f32, bounds: (f32, f32)) -> bool {
        let h = self.row_at(x, y, bounds).filter(|r| r.selectable());
        if h != self.hover {
            self.hover = h;
            return true;
        }
        false
    }

    /// Click (fuori dal popup = `Close`).
    pub fn click(&mut self, x: f32, y: f32, bounds: (f32, f32), double: bool) -> FinderEvent {
        if !self.rect(bounds).contains(x, y) || self.close_rect(bounds).contains(x, y) {
            return FinderEvent::Close;
        }
        match self.row_at(x, y, bounds) {
            Some(r @ Row::More(_)) => self.activate(r),
            Some(r) if r.selectable() && (double || self.sel == Some(r)) => self.activate(r),
            Some(r) if r.selectable() => {
                self.sel = Some(r);
                FinderEvent::Redraw
            }
            _ => FinderEvent::None,
        }
    }

    pub fn wheel(&mut self, delta: i32) {
        let max = self.layout().len().saturating_sub(MAX_ROWS);
        self.scroll = if delta > 0 { self.scroll.saturating_sub(3) } else { (self.scroll + 3).min(max) };
        self.hover = None;
    }

    /// Testo a destra dell'intestazione «Testo nei file».
    fn text_status(&self) -> (String, bool) {
        match &self.text_state {
            TextState::Off => (String::new(), false),
            TextState::Searching { total: 0, .. } => (tr("ricerca…").to_string(), false),
            TextState::Searching { scanned, total } => (fill("ricerca… {}/{}", &[&scanned.to_string(), &total.to_string()]), false),
            TextState::Done { .. } if self.texts.is_empty() => (tr("nessun risultato").to_string(), false),
            TextState::Done { hits, capped: false } => (fill("{} file · {} risultati", &[&self.texts.len().to_string(), &hits.to_string()]), false),
            TextState::Done { hits, capped: true } => (fill("{} file · primi {} risultati", &[&self.texts.len().to_string(), &hits.to_string()]), false),
            TextState::Error(e) => (e.clone(), true),
        }
    }

    pub fn draw(&self, d: &mut Draw, t: &Theme, bounds: (f32, f32)) {
        super::veil(d, t, bounds.0, bounds.1, 0.5);
        let r = self.rect(bounds);
        super::drop_shadow(d, r, 4.0);
        d.fill(r.x, r.y, r.w, r.h, hex(t.mantle));
        d.outline(r.x, r.y, r.w, r.h, hex(t.surface), 1.0);

        // Campo di ricerca.
        let (fx, fy, fw, fh) = (r.x + 10.0, r.y + 10.0, r.w - 20.0 - CLOSE_W, SEARCH_H - 18.0);
        d.fill(fx, fy, fw, fh, hex(t.surface));
        d.fill(fx, fy + fh - 2.0, fw, 2.0, hex(t.accent));
        let tx = fx + 10.0;
        if self.query.is_empty() {
            d.ui_text(tr("Cerca file e testo…"), tx, fy + 6.0, fw - 20.0, fh, hex(t.muted));
            d.fill(tx, fy + 7.0, 1.0, 16.0, hex(t.fg));
        } else {
            d.ui_text(&self.query, tx, fy + 6.0, fw - 20.0, fh, hex(t.fg));
            let cw = d.r.ui_text_width(&self.query).min(fw - 22.0);
            d.fill(tx + cw + 1.0, fy + 7.0, 1.0, 16.0, hex(t.fg));
        }
        let cr = self.close_rect(bounds);
        d.icon("✕", cr.x + 5.0, cr.y + 3.0, 20.0, 24.0, hex(t.muted));

        // Righe.
        let top = r.y + SEARCH_H;
        let layout = self.layout();
        if layout.is_empty() {
            d.ui_text(tr("Nessun risultato"), r.x + 20.0, top + 5.0, r.w - 40.0, ROW_H, hex(t.muted));
        }
        let lx = r.x + 44.0;
        for (k, row) in layout.iter().copied().enumerate().skip(self.scroll).take(MAX_ROWS) {
            let y = top + (k - self.scroll) as f32 * ROW_H;
            if self.sel == Some(row) {
                d.fill(r.x + 6.0, y, r.w - 12.0, ROW_H, hex(t.surface));
                d.fill(r.x + 6.0, y, 3.0, ROW_H, hex(t.accent));
            } else if self.hover == Some(row) {
                d.fill(r.x + 6.0, y, r.w - 12.0, ROW_H, hex(t.surface).with_alpha(0.5));
            }
            match row {
                Row::FilesHeader => {
                    d.ui_text(tr("FILE"), r.x + 16.0, y + 7.0, 200.0, ROW_H, hex(t.muted));
                    let n = self.total.max(self.items.len()).to_string();
                    let w = d.r.ui_text_width(&n);
                    d.ui_text(&n, r.x + r.w - 16.0 - w, y + 7.0, w + 2.0, ROW_H, hex(t.muted));
                }
                Row::TextHeader => {
                    if k > 0 {
                        d.fill(r.x + 10.0, y + 2.0, r.w - 20.0, 1.0, hex(t.surface));
                    }
                    d.ui_text(tr("TESTO NEI FILE"), r.x + 16.0, y + 7.0, 260.0, ROW_H, hex(t.muted));
                    let (s, err) = self.text_status();
                    let w = d.r.ui_text_width(&s).min(r.w - 300.0).max(0.0);
                    d.ui_text(&s, r.x + r.w - 16.0 - w, y + 7.0, w + 2.0, ROW_H, hex(if err { t.err } else { t.muted }));
                }
                Row::More(n) => {
                    d.ui_text(&fill("altri {} file…", &[&n.to_string()]), lx, y + 5.0, r.w - 60.0, ROW_H, hex(t.accent));
                }
                Row::File(i) => self.draw_file(d, t, r, y, &self.items[i]),
                Row::Text(i) => self.draw_text(d, t, r, y, &self.texts[i]),
            }
        }
        if layout.len() > MAX_ROWS {
            let track = MAX_ROWS as f32 * ROW_H;
            let th = (track * MAX_ROWS as f32 / layout.len() as f32).max(12.0);
            let ty = top + (track - th) * self.scroll as f32 / (layout.len() - MAX_ROWS) as f32;
            d.fill(r.x + r.w - 5.0, ty, 2.0, th, hex(t.surface));
        }

        // Piè di pagina: percorso della voce scelta, nota di indicizzazione o aiuto.
        let fy = r.y + r.h - FOOTER_H;
        d.fill(r.x + 10.0, fy, r.w - 20.0, 1.0, hex(t.surface));
        let (note, warn) = if self.partial {
            (tr("indicizzazione in corso: elenco parziale"), true)
        } else if self.text_state != TextState::Off {
            (tr("Tab cambia sezione"), false)
        } else {
            ("", false)
        };
        let nw = if note.is_empty() { 0.0 } else { d.r.ui_text_width(note) + 8.0 };
        if !note.is_empty() {
            d.ui_text(note, r.x + r.w - 14.0 - nw, fy + 7.0, nw, 18.0, hex(if warn { t.warn } else { t.muted }));
        }
        let path = match self.sel {
            Some(Row::File(i)) => self.items.get(i).map(|e| e.label.as_str()),
            Some(Row::Text(i)) => self.texts.get(i).map(|e| e.label.as_str()),
            _ => None,
        };
        if let Some(p) = path {
            d.ui_text(p, r.x + 14.0, fy + 7.0, (r.w - 40.0 - nw).max(0.0), 18.0, hex(t.muted));
        }
    }

    /// Riga della sezione dei file: icona, nome con i caratteri trovati, cartella, «non salvato».
    fn draw_file(&self, d: &mut Draw, t: &Theme, r: Rect, y: f32, e: &FinderItem) {
        let (name_off, name, dir) = split_label(&e.label);
        let s = 16.0 * d.r.icon_scale();
        doc_glyph(d, glyph_for(name), r.x + 18.0 + (16.0 - s) / 2.0, y + (ROW_H - s) / 2.0, s, hex(doc_glyph_color(glyph_for(name), t)));
        let lx = r.x + 44.0;
        let tag = if e.unsaved { tr("non salvato") } else { "" };
        let tag_w = if tag.is_empty() { 0.0 } else { d.r.ui_text_width(tag) + 16.0 };
        let right = r.x + r.w - 14.0 - tag_w;
        let mut x = lx;
        for (txt, hit) in runs(name, name_off, &e.positions) {
            let w = d.r.ui_text_width(&txt);
            if x + w > right {
                d.ui_text(&txt, x, y + 5.0, (right - x).max(0.0), ROW_H, hex(if hit { t.accent } else { t.fg }));
                x = right;
                break;
            }
            d.ui_text(&txt, x, y + 5.0, w + 2.0, ROW_H, hex(if hit { t.accent } else { t.fg }));
            x += w;
        }
        if !dir.is_empty() && right - x > 40.0 {
            d.ui_text(dir, x + 10.0, y + 5.0, right - x - 10.0, ROW_H, hex(t.muted));
        }
        if !tag.is_empty() {
            d.ui_text(tag, r.x + r.w - 14.0 - tag_w + 8.0, y + 5.0, tag_w, ROW_H, hex(t.warn));
        }
    }

    /// Riga della sezione del testo: icona, nome del file, occorrenze, prima riga trovata con il
    /// testo evidenziato (la cartella è nel piè di pagina quando la riga è scelta).
    fn draw_text(&self, d: &mut Draw, t: &Theme, r: Rect, y: f32, e: &TextItem) {
        let (_, name, _) = split_label(&e.label);
        let s = 16.0 * d.r.icon_scale();
        doc_glyph(d, glyph_for(name), r.x + 18.0 + (16.0 - s) / 2.0, y + (ROW_H - s) / 2.0, s, hex(doc_glyph_color(glyph_for(name), t)));
        let right = r.x + r.w - 14.0;
        let mut x = r.x + 44.0;
        let nw = d.r.ui_text_width(name).min(right - x);
        d.ui_text(name, x, y + 5.0, nw + 2.0, ROW_H, hex(if e.unsaved { t.warn } else { t.fg }));
        x += nw + 6.0;
        let count = format!("({})", e.count);
        let cw = d.r.ui_text_width(&count);
        if x + cw < right {
            d.ui_text(&count, x, y + 5.0, cw + 2.0, ROW_H, hex(t.muted));
        }
        x += cw + 14.0;
        if right - x > 30.0 {
            let (a, b) = (e.span.0 as usize, e.span.1 as usize);
            let ok = a <= b && b <= e.line_text.len() && e.line_text.is_char_boundary(a) && e.line_text.is_char_boundary(b);
            let span = ok.then_some((a, b));
            draw_marked(d, &e.line_text, span, x, y + 5.0, right - x, 18.0, hex(t.muted), hex(t.warn).with_alpha(0.4), true);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn items(n: usize) -> Vec<FinderItem> {
        (0..n).map(|i| FinderItem { label: format!("src/f{i}.rs"), unsaved: false, positions: vec![4] }).collect()
    }

    fn texts(n: usize) -> Vec<TextItem> {
        (0..n).map(|i| TextItem { label: format!("src/t{i}.rs"), count: 1, line_text: "let x = foo;".into(), span: (8, 11), ..TextItem::default() }).collect()
    }

    fn finder(n: usize) -> FileFinder {
        let mut f = FileFinder::new();
        f.set_items(items(n), n, false);
        f
    }

    fn searching() -> TextState {
        TextState::Searching { scanned: 0, total: 10 }
    }

    #[test]
    fn query_editing() {
        let mut f = FileFinder::new();
        assert_eq!(f.char('a'), FinderEvent::QueryChanged);
        f.char('b');
        f.char(' ');
        f.char('c');
        assert_eq!(f.char('\u{8}'), FinderEvent::None, "i controlli non entrano nella query");
        assert_eq!(f.query(), "ab c");
        assert_eq!(f.key(VK_BACK, false, false), FinderEvent::QueryChanged);
        assert_eq!(f.query(), "ab ");
        f.char('x');
        assert_eq!(f.key(VK_BACK, true, false), FinderEvent::QueryChanged);
        assert_eq!(f.query(), "ab ");
        assert_eq!(f.key(VK_BACK, true, false), FinderEvent::QueryChanged);
        assert_eq!(f.query(), "");
        assert_eq!(f.key(VK_BACK, false, false), FinderEvent::None);
    }

    #[test]
    fn keyboard_selection_and_open() {
        let mut f = finder(30);
        assert_eq!(f.key(VK_RETURN, false, false), FinderEvent::Open(Pick::File(0)));
        f.key(VK_DOWN, false, false);
        assert_eq!(f.key(VK_RETURN, false, false), FinderEvent::Open(Pick::File(1)));
        f.key(VK_UP, false, false);
        f.key(VK_UP, false, false);
        assert_eq!(f.sel, Some(Row::File(29)), "giro dall'inizio alla fine");
        assert_eq!(f.scroll, 30 - MAX_ROWS);
        f.key(VK_HOME, false, false);
        assert_eq!((f.sel, f.scroll), (Some(Row::File(0)), 0));
        f.key(VK_NEXT, false, false);
        assert_eq!(f.sel, Some(Row::File(MAX_ROWS)));
        assert_eq!(f.scroll, 1);
        f.key(VK_PRIOR, false, false);
        assert_eq!(f.sel, Some(Row::File(0)));
        assert_eq!(f.key(VK_ESCAPE, false, false), FinderEvent::Close);
        assert_eq!(f.key(VK_TAB, false, false), FinderEvent::None, "senza la sezione del testo Tab non fa niente");
        let mut e = finder(0);
        assert_eq!(e.key(VK_RETURN, false, false), FinderEvent::None);
        assert_eq!(e.key(VK_DOWN, false, false), FinderEvent::None);
    }

    #[test]
    fn two_sections_with_more_and_tab() {
        let mut f = finder(10);
        f.set_texts(texts(3), searching());
        let l = f.layout();
        assert_eq!(l[0], Row::FilesHeader);
        assert_eq!(l[FILES_COLLAPSED + 1], Row::More(10 - FILES_COLLAPSED));
        assert_eq!(l[FILES_COLLAPSED + 2], Row::TextHeader);
        assert_eq!(l.len(), FILES_COLLAPSED + 3 + 3);
        assert_eq!(f.sel, Some(Row::File(0)), "le intestazioni non si scelgono");
        // Tab: al testo e ritorno.
        assert_eq!(f.key(VK_TAB, false, false), FinderEvent::Redraw);
        assert_eq!(f.sel, Some(Row::Text(0)));
        assert_eq!(f.key(VK_RETURN, false, false), FinderEvent::Open(Pick::Text(0)));
        f.key(VK_TAB, false, false);
        assert_eq!(f.sel, Some(Row::File(0)));
        // «altri N file» apre il resto e sceglie il primo prima nascosto.
        f.key(VK_UP, false, false);
        f.key(VK_UP, false, false);
        f.key(VK_UP, false, false);
        f.key(VK_UP, false, false);
        assert_eq!(f.sel, Some(Row::More(4)));
        assert_eq!(f.key(VK_RETURN, false, false), FinderEvent::Redraw);
        assert_eq!(f.sel, Some(Row::File(FILES_COLLAPSED)));
        assert!(!f.layout().iter().any(|r| matches!(r, Row::More(_))));
        // Nuova query: la sezione si richiude.
        f.set_items(items(10), 10, false);
        assert!(f.layout().contains(&Row::More(4)));
    }

    #[test]
    fn texts_arriving_keep_the_selection() {
        let mut f = finder(2);
        f.set_texts(Vec::new(), searching());
        assert_eq!(f.sel, Some(Row::File(0)));
        f.key(VK_DOWN, false, false);
        f.set_texts(texts(1), searching());
        f.key(VK_DOWN, false, false);
        assert_eq!(f.sel, Some(Row::Text(0)));
        f.set_texts(texts(5), TextState::Done { hits: 5, capped: false });
        assert_eq!(f.sel, Some(Row::Text(0)), "le voci nuove vanno in fondo");
        // Senza file: la scelta va al primo risultato del testo appena arriva.
        let mut g = finder(0);
        g.set_texts(Vec::new(), searching());
        assert_eq!(g.sel, None);
        g.set_texts(texts(2), searching());
        assert_eq!(g.sel, Some(Row::Text(0)));
        // La ricerca nel testo si spegne (query corta): torna l'elenco semplice.
        g.set_texts(Vec::new(), TextState::Off);
        assert!(g.layout().is_empty() && g.sel.is_none());
    }

    #[test]
    fn status_of_the_text_section() {
        let mut f = finder(0);
        f.set_texts(Vec::new(), TextState::Searching { scanned: 0, total: 0 });
        assert_eq!(f.text_status().0, tr("ricerca…"));
        f.set_texts(Vec::new(), TextState::Done { hits: 0, capped: false });
        assert_eq!(f.text_status().0, tr("nessun risultato"));
        f.set_texts(texts(2), TextState::Done { hits: 7, capped: true });
        assert!(f.text_status().0.contains('7'));
        f.set_texts(Vec::new(), TextState::Error("regex".into()));
        assert_eq!(f.text_status(), ("regex".to_string(), true));
    }

    #[test]
    fn wheel_is_clamped() {
        let mut f = finder(30);
        f.wheel(-120);
        assert_eq!(f.scroll, 3);
        for _ in 0..20 {
            f.wheel(-120);
        }
        assert_eq!(f.scroll, 30 - MAX_ROWS);
        f.wheel(120);
        assert_eq!(f.scroll, 30 - MAX_ROWS - 3);
    }

    #[test]
    fn click_hit_testing() {
        let b = (1000.0, 800.0);
        let mut f = finder(5);
        let r = f.rect(b);
        assert_eq!(r.w, 760.0);
        assert_eq!(f.click(5.0, 5.0, b, false), FinderEvent::Close);
        let row = |k: f32| r.y + SEARCH_H + k * ROW_H + 5.0;
        assert_eq!(f.click(r.x + 50.0, row(2.0), b, false), FinderEvent::Redraw);
        assert_eq!(f.sel, Some(Row::File(2)));
        assert_eq!(f.click(r.x + 50.0, row(2.0), b, false), FinderEvent::Open(Pick::File(2)), "riga già selezionata");
        assert_eq!(f.click(r.x + 50.0, row(4.0), b, true), FinderEvent::Open(Pick::File(4)), "doppio click");
        assert_eq!(f.click(r.x + 50.0, r.y + 15.0, b, false), FinderEvent::None, "campo di ricerca");
        assert_eq!(f.click(r.x + r.w - 25.0, r.y + 20.0, b, false), FinderEvent::Close, "pulsante x");
        assert!(f.mouse_move(r.x + 50.0, row(1.0), b));
        assert!(!f.mouse_move(r.x + 50.0, row(1.0), b));
        // Con le sezioni: l'intestazione non si sceglie, «altri N file» si apre con un click.
        let mut g = finder(10);
        g.set_texts(texts(2), searching());
        let r = g.rect(b);
        let row = |k: f32| r.y + SEARCH_H + k * ROW_H + 5.0;
        assert_eq!(g.click(r.x + 50.0, row(0.0), b, false), FinderEvent::None);
        assert_eq!(g.click(r.x + 50.0, row((FILES_COLLAPSED + 1) as f32), b, false), FinderEvent::Redraw);
        assert!(g.expanded);
    }

    #[test]
    fn narrow_window_and_runs() {
        let f = finder(1);
        let r = f.rect((500.0, 400.0));
        assert_eq!(r.w, 400.0);
        assert!(r.y >= 10.0);
        let v = runs("main.rs", 4, &[4, 5, 9]);
        assert_eq!(v, vec![("ma".to_string(), true), ("in.".to_string(), false), ("r".to_string(), true), ("s".to_string(), false)]);
        assert_eq!(glyph_for("A.MD"), DocGlyph::Markdown);
        assert_eq!(glyph_for("Makefile"), DocGlyph::Text);
        assert_eq!(split_label("src/a/b.rs"), (6, "b.rs", "src/a"));
        assert_eq!(split_label("Console SQL 1"), (0, "Console SQL 1", ""));
    }
}
