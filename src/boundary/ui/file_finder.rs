//! Popup centrato «Cerca» (doppio `Shift` o `find-file`, docs/studi/PIANO-RICERCA-E-INDICE.md §5.A.3),
//! sul modello di `launcher.rs`: un campo di ricerca e un'unica lista in due sezioni.
//! - **File**: nomi dei file del workspace (fuzzy), con icona del tipo, caratteri trovati
//!   evidenziati, cartella attenuata, etichetta «non salvato». Con la sezione del testo se ne
//!   mostrano i primi [`FILES_COLLAPSED`] e una riga «altri N file» che apre il resto.
//! - **Testo nei file**: una riga per file che contiene il testo cercato, con il numero di
//!   occorrenze e la prima riga trovata; si riempie man mano che la ricerca procede. Compare
//!   solo quando chi lo usa avvia la ricerca nel testo (`set_texts` con uno stato diverso da
//!   `Off`).
//!
//! `↑`/`↓`/PgSu/PgGiù (e `Ctrl+Home`/`Ctrl+Fine`) scelgono, `Tab` salta all'altra sezione, `Invio`
//! o doppio click aprono, `Esc` chiude. Il campo è un [`LineEdit`] come quelli dei moduli: cursore e
//! selezione (`Shift`+frecce/`Home`/`Fine`, `Ctrl`+frecce a parole, `Ctrl+A`, click e
//! trascinamento, doppio click sulla parola); gli appunti (`Ctrl+C`/`Ctrl+X`/`Ctrl+V`, tasto destro)
//! li gestisce chi lo usa con [`FileFinder::selection`], [`FileFinder::cut`] e
//! [`FileFinder::paste`]. Piè di pagina: percorso della voce scelta e nota «indicizzazione…» mentre l'elenco dei
//! file è ancora parziale.
//!
//! Snippet su più righe: `Ctrl+V` (e il tasto destro) incollano tutto il testo (`\r\n` → `\n`),
//! `Maiusc+Invio` va a capo, `Invio` apre sempre la voce scelta. Il campo cresce di una riga alla
//! volta fino a [`MAX_FIELD_LINES`], poi scorre; il popup si allunga e risale. Frecce su/giù: se la
//! query ha più righe e il cursore non è sulla prima (su) o sull'ultima (giù) muovono il cursore
//! nel campo, altrimenti la scelta nella lista; `Home`/`Fine` vanno a inizio/fine della riga.
//! Con una query su più righe chi lo usa non mostra file (la sezione sparisce) e cerca il blocco
//! nel testo.
//!
//! A destra del campo le levette «Aa» maiuscole/minuscole, «ab» parola intera, «.*» regex
//! (`Alt+C`/`Alt+W`/`Alt+R`, disegno di `text_finder.rs`): valgono solo per la sezione del testo
//! (i nomi dei file restano fuzzy) e cambiandole il popup dà [`FinderEvent::OptsChanged`].
//!
//! Larghezza: segue la più larga fra la query e le righe visibili, da [`MIN_W`] fino al
//! [`MAX_FRAC`] della finestra (oltre, il testo si taglia con «…»). Si allarga subito; si
//! restringe solo quando cambia l'elenco, così non salta a ogni tasto ([`FileFinder::prepare`]).
//!
//! Solo disegno e input: i risultati li calcola chi lo usa (`control/app/file_finder_glue.rs`).
//! Ondata 1, agente 1g; sezione del testo aggiunta dopo l'ondata 4.

use std::cell::{Cell, RefCell};

use crate::boundary::platform::gfx::{Draw, hex};
use crate::boundary::ui::form::{EditKey, LineEdit, caret_at};
use crate::boundary::ui::icons::{DocGlyph, doc_glyph, doc_glyph_color};
use crate::boundary::ui::text_finder::{TOGGLE_W, draw_marked, draw_toggles, flip, toggle_key};
use crate::boundary::ui::widgets;
use crate::entity::i18n::{fill, tr};
use crate::entity::index::SearchOpts;
use crate::entity::keys::{VK_DOWN, VK_END, VK_ESCAPE, VK_HOME, VK_NEXT, VK_PRIOR, VK_RETURN, VK_TAB, VK_UP};
use crate::entity::layout::Rect;
use crate::entity::theme::Theme;

/// Larghezza minima (e di partenza) del popup.
const MIN_W: f32 = 760.0;
/// Frazione massima della larghezza della finestra.
const MAX_FRAC: f32 = 0.9;
const ROW_H: f32 = 28.0;
const SEARCH_H: f32 = 48.0;
const FOOTER_H: f32 = 32.0;
const MAX_ROWS: usize = 14;
/// Altezza di una riga in più del campo (query su più righe).
const LINE_H: f32 = 20.0;
/// Righe del campo visibili al massimo: oltre, il campo scorre.
pub const MAX_FIELD_LINES: usize = 8;
/// File mostrati prima della riga «altri N file» quando c'è anche la sezione del testo.
pub const FILES_COLLAPSED: usize = 6;
/// Larghezza del pulsante ✕ a destra del campo di ricerca.
const CLOSE_W: f32 = 30.0;
/// Margine del testo dentro il campo.
const FIELD_PAD: f32 = 12.0;
/// Lettere delle scorciatoie degli appunti (`Ctrl+C`/`Ctrl+V`/`Ctrl+X`).
pub const VK_C: u16 = 0x43;
pub const VK_V: u16 = 0x56;
pub const VK_X: u16 = 0x58;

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
    /// Opzioni della ricerca nel testo cambiate (`opts`): rilanciarla.
    OptsChanged,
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
    /// Query in modifica (testo, cursore, selezione).
    edit: LineEdit,
    /// Opzioni della ricerca nel testo (levette).
    opts: SearchOpts,
    /// Selezione col mouse in corso nel campo.
    dragging: bool,
    /// Ascisse (DIP, dall'inizio del testo) dei confini di carattere della query, misurate
    /// all'ultimo disegno: servono ai click nel campo, che non hanno il renderer.
    carets: RefCell<Vec<(usize, f32)>>,
    /// Scorrimento orizzontale del campo (il cursore resta visibile).
    field_scroll: Cell<f32>,
    /// Prima riga visibile del campo (query su più righe oltre [`MAX_FIELD_LINES`]).
    field_top: Cell<usize>,
    /// Larghezza che il contenuto chiede (DIP), aggiornata a ogni disegno.
    want_w: Cell<f32>,
    /// Generazione dell'elenco (cresce a ogni elenco nuovo) e quella su cui si è misurato
    /// `want_w`: solo quando differiscono il popup può restringersi.
    list_gen: u64,
    fitted_gen: Cell<u64>,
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
    if crate::entity::prompt::file::is_prompt_path(std::path::Path::new(name)) {
        return DocGlyph::Prompt;
    }
    let ext = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    match ext.as_str() {
        "md" | "markdown" => DocGlyph::Markdown,
        "http" | "rest" => DocGlyph::Http,
        "sql" => DocGlyph::Sql,
        "png" | "jpg" | "jpeg" | "gif" | "bmp" | "webp" | "ico" | "svg" => DocGlyph::Image,
        "pdf" => DocGlyph::Pdf,
        "diff" | "patch" => DocGlyph::Diff,
        _ => DocGlyph::Text,
    }
}

/// Inizio e fine (senza `\n`) di ogni riga di `text`, in byte.
fn line_spans(text: &str) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut start = 0;
    for (i, _) in text.match_indices('\n') {
        out.push((start, i));
        start = i + 1;
    }
    out.push((start, text.len()));
    out
}

/// Riga (0-based) che contiene la posizione `p`.
fn line_of(text: &str, p: usize) -> usize {
    text.as_bytes()[..p.min(text.len())].iter().filter(|&&b| b == b'\n').count()
}

/// Nome del file e cartella di un percorso con `/`.
fn split_label(label: &str) -> (usize, &str, &str) {
    match label.rfind('/') {
        Some(p) => (p + 1, &label[p + 1..], &label[..p]),
        None => (0, label, ""),
    }
}

impl FileFinder {
    /// Con le opzioni della ricerca nel testo ricordate (condivise con Cerca nei file).
    pub fn with_opts(opts: SearchOpts) -> Self {
        Self { opts, ..Self::default() }
    }

    pub fn opts(&self) -> SearchOpts {
        self.opts
    }

    pub fn query(&self) -> &str {
        &self.edit.text
    }

    /// La query ha più righe (snippet).
    pub fn multiline(&self) -> bool {
        self.edit.text.contains('\n')
    }

    /// Righe del campo visibili insieme.
    fn shown_lines(&self) -> usize {
        line_spans(&self.edit.text).len().clamp(1, MAX_FIELD_LINES)
    }

    /// Altezza della zona del campo (cresce con le righe della query).
    fn search_h(&self) -> f32 {
        SEARCH_H + (self.shown_lines() - 1) as f32 * LINE_H
    }

    /// Cursore sulla riga sopra (`up`) o sotto, alla stessa colonna (in caratteri); `false` se è
    /// già sulla prima o sull'ultima riga.
    fn caret_line_move(&mut self, up: bool, shift: bool) -> bool {
        let spans = line_spans(&self.edit.text);
        let cur = line_of(&self.edit.text, self.edit.caret);
        let to = if up { cur.checked_sub(1) } else { Some(cur + 1).filter(|&l| l < spans.len()) };
        let Some(to) = to else { return false };
        let col = self.edit.text[spans[cur].0..self.edit.caret].chars().count();
        let (s, e) = spans[to];
        let p = self.edit.text[s..e].char_indices().nth(col).map_or(e, |(i, _)| s + i);
        self.edit.move_to(p, shift);
        true
    }

    /// Testo selezionato nel campo (per `Ctrl+C`/`Ctrl+X`).
    pub fn selection(&self) -> Option<&str> {
        let (a, b) = self.edit.sel();
        (a < b).then(|| &self.edit.text[a..b])
    }

    /// Toglie la selezione (`Ctrl+X`, dopo averla copiata).
    pub fn cut(&mut self) -> FinderEvent {
        if !self.edit.has_sel() {
            return FinderEvent::None;
        }
        self.edit.insert("");
        FinderEvent::QueryChanged
    }

    /// Incolla `text` al posto della selezione, anche su più righe (a capo ridotti a `\n`, senza
    /// quelli in fondo).
    pub fn paste(&mut self, text: &str) -> FinderEvent {
        let text = text.replace("\r\n", "\n").replace('\r', "\n");
        let text = text.trim_end_matches('\n');
        if text.is_empty() && !self.edit.has_sel() {
            return FinderEvent::None;
        }
        let before = self.edit.text.clone();
        self.edit.insert_raw(text);
        if self.edit.text != before { FinderEvent::QueryChanged } else { FinderEvent::Redraw }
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
        self.list_gen += 1;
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
        // Una ricerca che riparte da zero non restringe il popup (i risultati arrivano subito
        // dopo): solo i risultati veri o la sezione che sparisce.
        if !texts.is_empty() || !matches!(state, TextState::Searching { .. }) {
            self.list_gen += 1;
        }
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
        if self.edit.char(c) { FinderEvent::QueryChanged } else { FinderEvent::None }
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

    /// Tasto: Esc, Invio, Tab, `↑`/`↓`, PgSu/PgGiù e `Ctrl+Home`/`Ctrl+Fine` per la lista,
    /// `Alt+C`/`Alt+W`/`Alt+R` per le levette; `Maiusc+Invio` va a capo; il resto al campo (frecce,
    /// `Home`/`Fine` della riga, Backspace/Canc, `Ctrl+A`, `Ctrl+Z`). Con una query su più righe
    /// `↑`/`↓` muovono prima il cursore fra le righe del campo. `ctrl` è il Ctrl di una scorciatoia
    /// (non quello di AltGr). `Ctrl+C`/`Ctrl+X`/`Ctrl+V` li gestisce chi lo usa.
    pub fn key(&mut self, vk: u16, ctrl: bool, alt: bool, shift: bool) -> FinderEvent {
        if alt && !ctrl {
            return match toggle_key(vk) {
                Some(k) => self.toggle(k),
                None => FinderEvent::None,
            };
        }
        if vk == VK_RETURN && shift && !ctrl {
            self.edit.insert_raw("\n");
            return FinderEvent::QueryChanged;
        }
        if matches!(vk, VK_UP | VK_DOWN) && !ctrl && self.multiline() && self.caret_line_move(vk == VK_UP, shift) {
            return FinderEvent::Redraw;
        }
        if matches!(vk, VK_HOME | VK_END) && !ctrl && self.multiline() {
            let spans = line_spans(&self.edit.text);
            let (s, e) = spans[line_of(&self.edit.text, self.edit.caret)];
            let before = self.edit.caret;
            self.edit.move_to(if vk == VK_HOME { s } else { e }, shift);
            return if self.edit.caret != before || !shift { FinderEvent::Redraw } else { FinderEvent::None };
        }
        let sels = self.selectables();
        let n = sels.len();
        let list_key = matches!(vk, VK_UP | VK_DOWN | VK_PRIOR | VK_NEXT) || (ctrl && matches!(vk, VK_HOME | VK_END));
        match vk {
            VK_ESCAPE => FinderEvent::Close,
            VK_RETURN => match self.sel {
                Some(r) => self.activate(r),
                None => FinderEvent::None,
            },
            VK_TAB => {
                // All'altra sezione: dai file (o «altri N file») al testo e viceversa.
                let in_text = self.sel.is_some_and(Row::in_text);
                let Some(&to) = sels.iter().find(|r| r.in_text() != in_text) else { return FinderEvent::None };
                self.sel = Some(to);
                self.scroll_to_sel();
                FinderEvent::Redraw
            }
            _ if list_key && n == 0 => FinderEvent::None,
            _ if list_key => {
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
                FinderEvent::Redraw
            }
            VK_C | VK_V | VK_X if ctrl => FinderEvent::None,
            _ => {
                let before = (self.edit.text.clone(), self.edit.caret, self.edit.anchor);
                if self.edit.key(vk, ctrl, shift) != EditKey::Done {
                    return FinderEvent::None;
                }
                if self.edit.text != before.0 {
                    FinderEvent::QueryChanged
                } else if (self.edit.caret, self.edit.anchor) != (before.1, before.2) {
                    FinderEvent::Redraw
                } else {
                    FinderEvent::None
                }
            }
        }
    }

    /// Accende o spegne la levetta `which` (0 = «Aa», 1 = «ab», 2 = «.*»).
    fn toggle(&mut self, which: usize) -> FinderEvent {
        flip(&mut self.opts, which);
        FinderEvent::OptsChanged
    }

    /// Rettangolo del popup nella finestra `bounds` (DIP).
    pub fn rect(&self, bounds: (f32, f32)) -> Rect {
        let base = MIN_W.min(bounds.0 * 0.8);
        let w = self.want_w.get().min(bounds.0 * MAX_FRAC).max(base).max(200.0).min(bounds.0);
        let h = self.search_h() + self.rows() as f32 * ROW_H + 8.0 + FOOTER_H;
        let y = (bounds.1 * 0.15).min((bounds.1 - h).max(0.0)).max(10.0);
        Rect::new((bounds.0 - w) / 2.0, y, w, h)
    }

    fn close_rect(&self, bounds: (f32, f32)) -> Rect {
        let r = self.rect(bounds);
        Rect::new(r.x + r.w - 10.0 - CLOSE_W, r.y + 10.0, CLOSE_W, SEARCH_H - 18.0)
    }

    /// Levette «Aa», «ab», «.*» fra il campo e il pulsante ✕.
    fn toggle_rects(&self, bounds: (f32, f32)) -> [Rect; 3] {
        let c = self.close_rect(bounds);
        let t2 = Rect::new(c.x - 4.0 - TOGGLE_W, c.y, TOGGLE_W, c.h);
        let t1 = Rect::new(t2.x - TOGGLE_W, c.y, TOGGLE_W, c.h);
        let t0 = Rect::new(t1.x - TOGGLE_W, c.y, TOGGLE_W, c.h);
        [t0, t1, t2]
    }

    /// Levetta sotto il punto (per il tooltip): rettangolo e indice (0 = «Aa», 1 = «ab», 2 = «.*»).
    pub fn toggle_at(&self, x: f32, y: f32, bounds: (f32, f32)) -> Option<(Rect, usize)> {
        self.toggle_rects(bounds).into_iter().enumerate().find(|(_, r)| r.contains(x, y)).map(|(k, r)| (r, k))
    }

    /// Campo di ricerca (a sinistra delle levette).
    fn field_rect(&self, bounds: (f32, f32)) -> Rect {
        let r = self.rect(bounds);
        let t0 = self.toggle_rects(bounds)[0];
        Rect::new(r.x + 10.0, r.y + 10.0, (t0.x - 6.0 - r.x - 10.0).max(0.0), self.search_h() - 18.0)
    }

    /// Zona del testo dentro il campo.
    fn text_rect(&self, bounds: (f32, f32)) -> Rect {
        let f = self.field_rect(bounds);
        Rect::new(f.x + FIELD_PAD, f.y, (f.w - 2.0 * FIELD_PAD).max(0.0), f.h)
    }

    /// Il punto è nel campo di ricerca (il tasto destro lì incolla).
    pub fn field_hit(&self, x: f32, y: f32, bounds: (f32, f32)) -> bool {
        self.field_rect(bounds).contains(x, y)
    }

    /// Posizione nella query sotto il punto (x, y) (con le misure dell'ultimo disegno): riga
    /// dall'ordinata, colonna dall'ascissa.
    fn caret_under(&self, x: f32, y: f32, bounds: (f32, f32)) -> usize {
        let tr_ = self.text_rect(bounds);
        let rel = x - tr_.x + self.field_scroll.get();
        let spans = line_spans(&self.edit.text);
        let k = ((y - tr_.y - 6.0) / LINE_H).floor().max(0.0) as usize;
        let (s, e) = spans[(self.field_top.get() + k).min(spans.len() - 1)];
        let carets = self.carets.borrow();
        let at = |p: &str| carets.iter().find(|(i, _)| *i == s + p.len()).map_or(0.0, |(_, w)| *w);
        s + caret_at(&self.edit.text[s..e], rel, &at)
    }

    /// Larghezza che chiede il contenuto: la query e le righe visibili (con margini, icona,
    /// cartella, «non salvato», occorrenze e riga trovata, come le disegna `draw`).
    fn natural_width(&self, m: &dyn Fn(&str) -> f32) -> f32 {
        let query_w = self.edit.text.split('\n').map(m).fold(0.0, f32::max);
        let mut w = 2.0 * 10.0 + 2.0 * FIELD_PAD + CLOSE_W + 4.0 + 3.0 * TOGGLE_W + 6.0 + query_w + 8.0;
        for row in self.layout().into_iter().skip(self.scroll).take(MAX_ROWS) {
            let rw = match row {
                Row::File(i) => {
                    let e = &self.items[i];
                    let (_, name, dir) = split_label(&e.label);
                    let dir_w = if dir.is_empty() { 0.0 } else { 10.0 + m(dir) };
                    let tag_w = if e.unsaved { m(tr("non salvato")) + 16.0 } else { 0.0 };
                    44.0 + m(name) + dir_w + tag_w + 14.0 + 8.0
                }
                Row::Text(i) => {
                    let e = &self.texts[i];
                    let (_, name, _) = split_label(&e.label);
                    44.0 + m(name) + 6.0 + m(&format!("({})", e.count)) + 14.0 + m(&e.line_text) + 14.0 + 8.0
                }
                _ => 0.0,
            };
            w = w.max(rw);
        }
        w.ceil()
    }

    /// Misure che servono fra un disegno e l'altro (`measure` = larghezza di un testo in DIP):
    /// larghezza del popup (si allarga subito, si restringe solo con un elenco nuovo), confini di
    /// carattere della query per i click e scorrimento del campo.
    pub fn prepare(&self, measure: &dyn Fn(&str) -> f32, bounds: (f32, f32)) {
        let natural = self.natural_width(measure);
        if self.fitted_gen.get() != self.list_gen || natural > self.want_w.get() {
            self.want_w.set(natural);
            self.fitted_gen.set(self.list_gen);
        }
        // Confini di carattere con l'ascissa dall'inizio della loro riga.
        let text = &self.edit.text;
        let spans = line_spans(text);
        let mut carets = Vec::with_capacity(text.len() + 1);
        let mut full: f32 = 0.0;
        for &(s, e) in &spans {
            carets.push((s, 0.0));
            let line = &text[s..e];
            carets.extend(line.char_indices().map(|(i, c)| i + c.len_utf8()).map(|k| (s + k, measure(&line[..k]))));
            full = full.max(carets.last().map_or(0.0, |c| c.1));
        }
        let x_of = |p: usize| carets.iter().find(|(i, _)| *i == p).map_or(0.0, |(_, w)| *w);
        let view = (self.text_rect(bounds).w - 2.0).max(1.0);
        let cx = x_of(self.edit.caret);
        // Righe: la riga del cursore resta fra quelle visibili.
        let (cl, shown) = (line_of(text, self.edit.caret), self.shown_lines());
        let mut top = self.field_top.get();
        if cl < top {
            top = cl;
        } else if cl >= top + shown {
            top = cl + 1 - shown;
        }
        self.field_top.set(top.min(spans.len() - shown));
        let mut sc = self.field_scroll.get();
        if cx - sc > view {
            sc = cx - view;
        } else if cx < sc {
            sc = cx;
        }
        self.field_scroll.set(sc.min((full - view).max(0.0)).max(0.0));
        *self.carets.borrow_mut() = carets;
    }

    /// Riga sotto (x, y).
    fn row_at(&self, x: f32, y: f32, bounds: (f32, f32)) -> Option<Row> {
        let r = self.rect(bounds);
        let top = r.y + self.search_h();
        if !r.contains(x, y) || y < top {
            return None;
        }
        let k = ((y - top) / ROW_H) as usize;
        if k >= self.rows() {
            return None;
        }
        self.layout().get(self.scroll + k).copied()
    }

    /// Movimento del mouse: hover delle righe o, durante un trascinamento nel campo, selezione.
    /// Vero se è da ridisegnare.
    pub fn mouse_move(&mut self, x: f32, y: f32, bounds: (f32, f32)) -> bool {
        if self.dragging {
            let before = self.edit.caret;
            let p = self.caret_under(x, y, bounds);
            self.edit.move_to(p, true);
            return self.edit.caret != before;
        }
        let h = self.row_at(x, y, bounds).filter(|r| r.selectable());
        if h != self.hover {
            self.hover = h;
            return true;
        }
        false
    }

    /// Selezione col mouse in corso nel campo.
    pub fn dragging(&self) -> bool {
        self.dragging
    }

    /// Fine del trascinamento nel campo. Vero se ce n'era uno.
    pub fn mouse_up(&mut self) -> bool {
        std::mem::take(&mut self.dragging)
    }

    /// Click (fuori dal popup = `Close`). Nel campo posiziona il cursore (con `shift` estende la
    /// selezione) e comincia il trascinamento; il doppio click sceglie la parola.
    pub fn click(&mut self, x: f32, y: f32, bounds: (f32, f32), double: bool, shift: bool) -> FinderEvent {
        self.dragging = false;
        if !self.rect(bounds).contains(x, y) || self.close_rect(bounds).contains(x, y) {
            return FinderEvent::Close;
        }
        if let Some((_, k)) = self.toggle_at(x, y, bounds) {
            return self.toggle(k);
        }
        if self.field_hit(x, y, bounds) {
            let p = self.caret_under(x, y, bounds);
            if double {
                self.edit.select_word(p);
            } else {
                self.edit.move_to(p, shift);
                self.dragging = true;
            }
            return FinderEvent::Redraw;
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
        self.prepare(&|s: &str| d.r.ui_text_width(s), bounds);
        let r = self.rect(bounds);
        // Modale: velo, raggio 8, `raised` con bordo `borderStrong`, ombra delle modali (#101).
        widgets::modal(d, t, r, bounds);

        // Campo di ricerca (con la tastiera): testo scorrevole, selezione, cursore.
        let f = self.field_rect(bounds);
        widgets::field_box(d, t, f, widgets::FieldLook { focused: true, ..Default::default() });
        let tr_ = self.text_rect(bounds);
        let ty = f.y + 6.0;
        if self.edit.text.is_empty() {
            d.ui_text(tr("Cerca file e testo…"), tr_.x, ty, tr_.w, f.h, hex(crate::entity::style::secondary(t)));
            if crate::boundary::ui::blink::show(true) { d.fill(tr_.x, f.y + 7.0, 1.0, 16.0, hex(t.fg)); }
        } else {
            // Una riga alla volta (query su più righe: le visibili da `field_top`).
            let carets = self.carets.borrow();
            let x_of = |p: usize| carets.iter().find(|(i, _)| *i == p).map_or(0.0, |(_, w)| *w);
            let x0 = tr_.x - self.field_scroll.get();
            d.push_clip(tr_.x - 1.0, f.y, tr_.w + 2.0, f.h);
            let (a, b) = self.edit.sel();
            let top = self.field_top.get();
            for (k, &(s, e)) in line_spans(&self.edit.text).iter().enumerate().skip(top).take(self.shown_lines()) {
                let dy = (k - top) as f32 * LINE_H;
                let (sa, sb) = (a.max(s), b.min(e));
                if a < b && sa <= sb && (sa < sb || b > e) {
                    // Selezione che continua oltre l'a capo: un poco oltre la fine della riga.
                    let extra = if b > e { 6.0 } else { 0.0 };
                    d.fill(x0 + x_of(sa), f.y + 6.0 + dy, x_of(sb) - x_of(sa) + extra, 18.0, hex(t.accent).with_alpha(0.35));
                }
                d.ui_text(&self.edit.text[s..e], x0, ty + dy, x_of(e) + 4.0, LINE_H + 10.0, hex(t.fg));
                let c = self.edit.caret;
                if c >= s && c <= e {
                    if crate::boundary::ui::blink::show(true) { d.fill(x0 + x_of(c), f.y + 7.0 + dy, 1.0, 16.0, hex(t.fg)); }
                }
            }
            d.pop_clip();
        }
        draw_toggles(d, t, &self.toggle_rects(bounds), self.opts);
        let cr = self.close_rect(bounds);
        super::widgets::close_button(d, t, cr, false);

        // Righe.
        let top = r.y + self.search_h();
        let layout = self.layout();
        if layout.is_empty() {
            d.ui_text(tr("Nessun risultato"), r.x + 20.0, top + 5.0, r.w - 40.0, ROW_H, hex(crate::entity::style::secondary(t)));
        }
        let lx = r.x + 44.0;
        for (k, row) in layout.iter().copied().enumerate().skip(self.scroll).take(MAX_ROWS) {
            let y = top + (k - self.scroll) as f32 * ROW_H;
            let (sel, hover) = (self.sel == Some(row), self.hover == Some(row));
            if sel || hover {
                widgets::list_row(d, t, Rect::new(r.x + 6.0, y, r.w - 12.0, ROW_H), sel, true, hover);
            }
            match row {
                Row::FilesHeader => {
                    d.ui_text(tr("FILE"), r.x + 16.0, y + 7.0, 200.0, ROW_H, hex(crate::entity::style::secondary(t)));
                    let n = self.total.max(self.items.len()).to_string();
                    let w = d.r.ui_text_width(&n);
                    d.ui_text(&n, r.x + r.w - 16.0 - w, y + 7.0, w + 2.0, ROW_H, hex(crate::entity::style::secondary(t)));
                }
                Row::TextHeader => {
                    if k > 0 {
                        widgets::rule(d, t, r.x + 10.0, y + 2.0, r.w - 20.0, 1.0);
                    }
                    d.ui_text(tr("TESTO NEI FILE"), r.x + 16.0, y + 7.0, 260.0, ROW_H, hex(crate::entity::style::secondary(t)));
                    let (s, err) = self.text_status();
                    let w = d.r.ui_text_width(&s).min(r.w - 300.0).max(0.0);
                    d.ui_text(&s, r.x + r.w - 16.0 - w, y + 7.0, w + 2.0, ROW_H, hex(if err { t.err } else { crate::entity::style::secondary(t) }));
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
            crate::boundary::ui::widgets::thin_thumb(d, t, r.x + r.w, ty, th);
        }

        // Piè di pagina: percorso della voce scelta, nota di indicizzazione o aiuto.
        let fy = r.y + r.h - FOOTER_H;
        widgets::rule(d, t, r.x + 10.0, fy, r.w - 20.0, 1.0);
        let (note, warn) = if self.partial && !self.multiline() {
            (tr("indicizzazione in corso: elenco parziale"), true)
        } else if self.multiline() {
            (tr("Maiusc+Invio va a capo"), false)
        } else if self.text_state != TextState::Off {
            (tr("Tab cambia sezione"), false)
        } else {
            ("", false)
        };
        let nw = if note.is_empty() { 0.0 } else { d.r.ui_text_width(note) + 8.0 };
        if !note.is_empty() {
            d.ui_text(note, r.x + r.w - 14.0 - nw, fy + 7.0, nw, 18.0, hex(if warn { t.warn } else { crate::entity::style::secondary(t) }));
        }
        let path = match self.sel {
            Some(Row::File(i)) => self.items.get(i).map(|e| e.label.as_str()),
            Some(Row::Text(i)) => self.texts.get(i).map(|e| e.label.as_str()),
            _ => None,
        };
        if let Some(p) = path {
            d.ui_text(p, r.x + 14.0, fy + 7.0, (r.w - 40.0 - nw).max(0.0), 18.0, hex(crate::entity::style::secondary(t)));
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
            d.ui_text(dir, x + 10.0, y + 5.0, right - x - 10.0, ROW_H, hex(crate::entity::style::secondary(t)));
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
            d.ui_text(&count, x, y + 5.0, cw + 2.0, ROW_H, hex(crate::entity::style::secondary(t)));
        }
        x += cw + 14.0;
        if right - x > 30.0 {
            let (a, b) = (e.span.0 as usize, e.span.1 as usize);
            let ok = a <= b && b <= e.line_text.len() && e.line_text.is_char_boundary(a) && e.line_text.is_char_boundary(b);
            let span = ok.then_some((a, b));
            draw_marked(d, &e.line_text, span, x, y + 5.0, right - x, 18.0, hex(crate::entity::style::secondary(t)), hex(t.warn).with_alpha(0.4), hex(t.fg), true);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::keys::{VK_LEFT, VK_RIGHT};

    const VK_BACK: u16 = 0x08;
    const VK_A: u16 = 0x41;

    /// Misura finta: 10 DIP per carattere.
    fn mono(s: &str) -> f32 {
        s.chars().count() as f32 * 10.0
    }

    fn typed(f: &mut FileFinder, s: &str) {
        for c in s.chars() {
            f.char(c);
        }
    }

    fn items(n: usize) -> Vec<FinderItem> {
        (0..n).map(|i| FinderItem { label: format!("src/f{i}.rs"), unsaved: false, positions: vec![4] }).collect()
    }

    fn texts(n: usize) -> Vec<TextItem> {
        (0..n).map(|i| TextItem { label: format!("src/t{i}.rs"), count: 1, line_text: "let x = foo;".into(), span: (8, 11), ..TextItem::default() }).collect()
    }

    fn finder(n: usize) -> FileFinder {
        let mut f = FileFinder::default();
        f.set_items(items(n), n, false);
        f
    }

    fn searching() -> TextState {
        TextState::Searching { scanned: 0, total: 10 }
    }

    #[test]
    fn query_editing() {
        let mut f = FileFinder::default();
        assert_eq!(f.char('a'), FinderEvent::QueryChanged);
        f.char('b');
        f.char(' ');
        f.char('c');
        assert_eq!(f.char('\u{8}'), FinderEvent::None, "i controlli non entrano nella query");
        assert_eq!(f.query(), "ab c");
        assert_eq!(f.key(VK_BACK, false, false, false), FinderEvent::QueryChanged);
        assert_eq!(f.query(), "ab ");
        f.char('x');
        assert_eq!(f.key(VK_BACK, true, false, false), FinderEvent::QueryChanged);
        assert_eq!(f.query(), "ab ");
        assert_eq!(f.key(VK_BACK, true, false, false), FinderEvent::QueryChanged);
        assert_eq!(f.query(), "");
        assert_eq!(f.key(VK_BACK, false, false, false), FinderEvent::None);
    }

    #[test]
    fn keyboard_selection_and_open() {
        let mut f = finder(30);
        assert_eq!(f.key(VK_RETURN, false, false, false), FinderEvent::Open(Pick::File(0)));
        f.key(VK_DOWN, false, false, false);
        assert_eq!(f.key(VK_RETURN, false, false, false), FinderEvent::Open(Pick::File(1)));
        f.key(VK_UP, false, false, false);
        f.key(VK_UP, false, false, false);
        assert_eq!(f.sel, Some(Row::File(29)), "giro dall'inizio alla fine");
        assert_eq!(f.scroll, 30 - MAX_ROWS);
        assert_eq!(f.key(VK_HOME, false, false, false), FinderEvent::None, "Home senza Ctrl è del campo");
        f.key(VK_HOME, true, false, false);
        assert_eq!((f.sel, f.scroll), (Some(Row::File(0)), 0));
        f.key(VK_NEXT, false, false, false);
        assert_eq!(f.sel, Some(Row::File(MAX_ROWS)));
        assert_eq!(f.scroll, 1);
        f.key(VK_PRIOR, false, false, false);
        assert_eq!(f.sel, Some(Row::File(0)));
        assert_eq!(f.key(VK_ESCAPE, false, false, false), FinderEvent::Close);
        assert_eq!(f.key(VK_TAB, false, false, false), FinderEvent::None, "senza la sezione del testo Tab non fa niente");
        let mut e = finder(0);
        assert_eq!(e.key(VK_RETURN, false, false, false), FinderEvent::None);
        assert_eq!(e.key(VK_DOWN, false, false, false), FinderEvent::None);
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
        assert_eq!(f.key(VK_TAB, false, false, false), FinderEvent::Redraw);
        assert_eq!(f.sel, Some(Row::Text(0)));
        assert_eq!(f.key(VK_RETURN, false, false, false), FinderEvent::Open(Pick::Text(0)));
        f.key(VK_TAB, false, false, false);
        assert_eq!(f.sel, Some(Row::File(0)));
        // «altri N file» apre il resto e sceglie il primo prima nascosto.
        f.key(VK_UP, false, false, false);
        f.key(VK_UP, false, false, false);
        f.key(VK_UP, false, false, false);
        f.key(VK_UP, false, false, false);
        assert_eq!(f.sel, Some(Row::More(4)));
        assert_eq!(f.key(VK_RETURN, false, false, false), FinderEvent::Redraw);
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
        f.key(VK_DOWN, false, false, false);
        f.set_texts(texts(1), searching());
        f.key(VK_DOWN, false, false, false);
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
        assert_eq!(f.click(5.0, 5.0, b, false, false), FinderEvent::Close);
        let row = |k: f32| r.y + SEARCH_H + k * ROW_H + 5.0;
        assert_eq!(f.click(r.x + 50.0, row(2.0), b, false, false), FinderEvent::Redraw);
        assert_eq!(f.sel, Some(Row::File(2)));
        assert_eq!(f.click(r.x + 50.0, row(2.0), b, false, false), FinderEvent::Open(Pick::File(2)), "riga già selezionata");
        assert_eq!(f.click(r.x + 50.0, row(4.0), b, true, false), FinderEvent::Open(Pick::File(4)), "doppio click");
        assert_eq!(f.click(r.x + 50.0, r.y + 15.0, b, false, false), FinderEvent::Redraw, "campo di ricerca");
        assert_eq!(f.click(r.x + r.w - 25.0, r.y + 20.0, b, false, false), FinderEvent::Close, "pulsante x");
        assert!(f.mouse_move(r.x + 50.0, row(1.0), b));
        assert!(!f.mouse_move(r.x + 50.0, row(1.0), b));
        // Con le sezioni: l'intestazione non si sceglie, «altri N file» si apre con un click.
        let mut g = finder(10);
        g.set_texts(texts(2), searching());
        let r = g.rect(b);
        let row = |k: f32| r.y + SEARCH_H + k * ROW_H + 5.0;
        assert_eq!(g.click(r.x + 50.0, row(0.0), b, false, false), FinderEvent::None);
        assert_eq!(g.click(r.x + 50.0, row((FILES_COLLAPSED + 1) as f32), b, false, false), FinderEvent::Redraw);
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
        assert_eq!(glyph_for("mio prompt.PROMPT.MD"), DocGlyph::Prompt);
        assert_eq!(glyph_for("Makefile"), DocGlyph::Text);
        assert_eq!(split_label("src/a/b.rs"), (6, "b.rs", "src/a"));
        assert_eq!(split_label("Console SQL 1"), (0, "Console SQL 1", ""));
    }

    #[test]
    fn field_selection_cut_and_paste() {
        let mut f = FileFinder::default();
        typed(&mut f, "foo bar");
        assert_eq!(f.selection(), None);
        // Shift+Home seleziona fino all'inizio, Ctrl+A tutto.
        assert_eq!(f.key(VK_HOME, false, false, true), FinderEvent::Redraw);
        assert_eq!(f.selection(), Some("foo bar"));
        f.key(VK_END, false, false, false);
        assert_eq!(f.selection(), None);
        // Ctrl+Shift+← seleziona l'ultima parola; la si taglia.
        f.key(VK_LEFT, true, false, true);
        assert_eq!(f.selection(), Some("bar"));
        assert_eq!(f.cut(), FinderEvent::QueryChanged);
        assert_eq!(f.query(), "foo ");
        assert_eq!(f.cut(), FinderEvent::None, "niente da tagliare");
        // Incolla al cursore.
        assert_eq!(f.paste("baz"), FinderEvent::QueryChanged);
        assert_eq!(f.query(), "foo baz");
        assert_eq!(f.paste(""), FinderEvent::None);
        // Incolla sopra la selezione.
        f.key(VK_A, true, false, false);
        assert_eq!(f.paste("x"), FinderEvent::QueryChanged);
        assert_eq!(f.query(), "x");
        // Ctrl+←/→ a parole, Canc, Ctrl+Z.
        typed(&mut f, " uno due");
        f.key(VK_LEFT, true, false, false);
        assert_eq!(f.key(VK_RIGHT, false, false, true), FinderEvent::Redraw);
        assert_eq!(f.selection(), Some("d"));
        assert_eq!(f.key(0x2E, false, false, false), FinderEvent::QueryChanged);
        assert_eq!(f.query(), "x uno ue");
        assert_eq!(f.key(0x5A, true, false, false), FinderEvent::QueryChanged);
        assert_eq!(f.query(), "x uno due");
        // Gli appunti non li tocca il popup.
        assert_eq!(f.key(VK_V, true, false, false), FinderEvent::None);
        assert_eq!(f.key(VK_C, true, false, false), FinderEvent::None);
        assert_eq!(f.query(), "x uno due");
    }

    #[test]
    fn field_click_and_drag() {
        let b = (1000.0, 800.0);
        let mut f = finder(3);
        typed(&mut f, "abcdef");
        f.prepare(&mono, b);
        let t = f.text_rect(b);
        let y = t.y + 5.0;
        // Click fra «b» e «c»: cursore lì, poi trascinamento fino a dopo «e».
        assert_eq!(f.click(t.x + 21.0, y, b, false, false), FinderEvent::Redraw);
        assert_eq!(f.edit.caret, 2);
        assert!(f.mouse_move(t.x + 49.0, y, b));
        assert_eq!(f.selection(), Some("cde"));
        assert!(f.mouse_up());
        f.mouse_move(t.x + 5.0, y, b);
        assert_eq!(f.selection(), Some("cde"), "finito il trascinamento la selezione resta");
        // Oltre la fine: in fondo; Shift+click estende.
        f.click(t.x + 500.0, y, b, false, false);
        assert_eq!((f.edit.caret, f.selection()), (6, None));
        f.click(t.x + 1.0, y, b, false, true);
        assert_eq!(f.selection(), Some("abcdef"));
        // Doppio click: la parola.
        f.edit.text = "foo bar".into();
        f.edit.move_to(0, false);
        f.prepare(&mono, b);
        f.click(t.x + 55.0, y, b, true, false);
        assert_eq!(f.selection(), Some("bar"));
        assert!(f.field_hit(t.x + 5.0, y, b));
        assert!(!f.field_hit(t.x + 5.0, y + 60.0, b));
        // Testo più largo del campo: il cursore in fondo resta visibile.
        f.edit = LineEdit::new(&"x".repeat(200), false);
        f.prepare(&mono, b);
        assert!(f.field_scroll.get() > 0.0);
        f.key(VK_HOME, false, false, false);
        f.prepare(&mono, b);
        assert_eq!(f.field_scroll.get(), 0.0);
    }

    #[test]
    fn width_grows_with_text_and_shrinks_with_a_new_list() {
        let b = (2000.0, 900.0);
        let mut f = finder(2);
        f.prepare(&mono, b);
        assert_eq!(f.rect(b).w, MIN_W, "testo corto: larghezza minima");
        // Un percorso lungo nell'elenco: si allarga.
        let long = format!("src/{}/main.rs", "cartella".repeat(12));
        f.set_items(vec![FinderItem { label: long.clone(), unsaved: false, positions: Vec::new() }], 1, false);
        f.prepare(&mono, b);
        let wide = f.rect(b).w;
        assert!(wide > MIN_W && wide < b.0 * MAX_FRAC, "{wide}");
        // La query si allarga subito, accorciandola non si restringe (stesso elenco).
        typed(&mut f, &"q".repeat(150));
        f.prepare(&mono, b);
        let wider = f.rect(b).w;
        assert!(wider > wide, "{wider}");
        for _ in 0..150 {
            f.key(0x08, false, false, false);
        }
        f.prepare(&mono, b);
        assert_eq!(f.rect(b).w, wider, "niente salti a ogni tasto");
        // Elenco nuovo con testi corti: si restringe.
        f.set_items(items(3), 3, false);
        f.prepare(&mono, b);
        assert_eq!(f.rect(b).w, MIN_W);
        // Una ricerca nel testo che riparte non restringe; la riga trovata conta.
        let mut t = texts(1);
        t[0].line_text = "x".repeat(120);
        f.set_texts(t, searching());
        f.prepare(&mono, b);
        let w_text = f.rect(b).w;
        assert!(w_text > MIN_W);
        f.set_texts(Vec::new(), searching());
        f.prepare(&mono, b);
        assert_eq!(f.rect(b).w, w_text);
        // Oltre il massimo: 90% della finestra.
        f.set_items(vec![FinderItem { label: "x".repeat(400), unsaved: false, positions: Vec::new() }], 1, false);
        f.prepare(&mono, b);
        assert_eq!(f.rect(b).w, b.0 * MAX_FRAC);
        // Finestra stretta: come prima, l'80%.
        let small = (500.0, 400.0);
        let g = finder(1);
        g.prepare(&mono, small);
        assert_eq!(g.rect(small).w, 400.0);
    }

    #[test]
    fn multiline_paste_and_shift_enter() {
        let mut f = finder(3);
        typed(&mut f, "x");
        // Incolla tutto, a capo ridotti a \n e senza quelli in coda.
        assert_eq!(f.paste("fn a() {\r\n    b();\r\n}\r\n"), FinderEvent::QueryChanged);
        assert_eq!(f.query(), "xfn a() {\n    b();\n}");
        assert!(f.multiline());
        // Maiusc+Invio va a capo, Invio apre la voce scelta.
        assert_eq!(f.key(VK_RETURN, false, false, true), FinderEvent::QueryChanged);
        assert_eq!(f.query(), "xfn a() {\n    b();\n}\n");
        typed(&mut f, "z");
        assert_eq!(f.key(VK_RETURN, false, false, false), FinderEvent::Open(Pick::File(0)));
        // Ctrl+Z toglie l'ultimo pezzo.
        f.key(0x5A, true, false, false);
        assert_eq!(f.query(), "xfn a() {\n    b();\n}\n");
    }

    #[test]
    fn multiline_field_grows_and_scrolls() {
        let b = (1200.0, 900.0);
        let mut f = finder(3);
        typed(&mut f, "uno");
        f.prepare(&mono, b);
        let (h1, y1) = (f.rect(b).h, f.rect(b).y);
        assert_eq!(f.search_h(), SEARCH_H);
        f.paste("\ndue\ntre");
        f.prepare(&mono, b);
        assert_eq!(f.search_h(), SEARCH_H + 2.0 * LINE_H);
        assert_eq!(f.rect(b).h, h1 + 2.0 * LINE_H, "il popup si allunga");
        assert_eq!(f.field_rect(b).h, f.search_h() - 18.0);
        assert!(f.rect(b).y <= y1);
        // Le righe della lista partono sotto il campo più alto.
        let r = f.rect(b);
        assert_eq!(f.row_at(r.x + 50.0, r.y + f.search_h() + 5.0, b), Some(Row::File(0)));
        // Oltre il massimo il campo non cresce più e scorre col cursore.
        let many: String = (0..20).map(|i| format!("\nriga {i}")).collect();
        f.paste(&many);
        f.prepare(&mono, b);
        assert_eq!(f.search_h(), SEARCH_H + (MAX_FIELD_LINES - 1) as f32 * LINE_H);
        assert_eq!(f.field_top.get(), 23 - MAX_FIELD_LINES, "il cursore (ultima riga) resta visibile");
        f.key(VK_HOME, true, false, false);
        assert_eq!(f.sel, Some(Row::File(0)), "Ctrl+Home resta della lista");
        // Click su una riga del campo: cursore lì.
        let t = f.text_rect(b);
        f.click(t.x + 1.0, t.y + 6.0 + LINE_H + 5.0, b, false, false);
        assert_eq!(line_of(f.query(), f.edit.caret), f.field_top.get() + 1);
        assert_eq!(f.edit.caret, line_spans(f.query())[f.field_top.get() + 1].0);
    }

    #[test]
    fn arrows_in_a_multiline_field() {
        let mut f = finder(5);
        f.paste("abcd\nxy\nlunga riga");
        // Cursore in fondo (ultima riga): ↓ va alla lista, ↑ sale nel campo alla stessa colonna
        // (o a fine riga se più corta).
        assert_eq!(f.key(VK_DOWN, false, false, false), FinderEvent::Redraw);
        assert_eq!(f.sel, Some(Row::File(1)), "dall'ultima riga ↓ muove la lista");
        assert_eq!(f.key(VK_UP, false, false, false), FinderEvent::Redraw);
        assert_eq!(f.edit.caret, "abcd\nxy".len(), "sulla riga sopra, a fine riga");
        assert_eq!(f.sel, Some(Row::File(1)), "la lista non si muove");
        f.key(VK_UP, false, false, false);
        assert_eq!(f.edit.caret, 2, "stessa colonna");
        // Dalla prima riga ↑ muove la lista; con Maiusc seleziona nel campo.
        f.key(VK_UP, false, false, false);
        assert_eq!(f.sel, Some(Row::File(0)));
        f.key(VK_DOWN, false, false, true);
        assert_eq!(f.selection(), Some("cd\nxy"));
        // Home/Fine: inizio e fine della riga del cursore.
        f.key(VK_HOME, false, false, false);
        assert_eq!(f.edit.caret, "abcd\n".len());
        f.key(VK_END, false, false, false);
        assert_eq!(f.edit.caret, "abcd\nxy".len());
        // Su una riga sola ↑/↓ sono sempre della lista.
        let mut g = finder(5);
        typed(&mut g, "abc");
        g.key(VK_DOWN, false, false, false);
        assert_eq!(g.sel, Some(Row::File(1)));
    }

    #[test]
    fn mode_toggles_by_click_and_alt_keys() {
        let b = (1000.0, 800.0);
        let mut f = FileFinder::with_opts(SearchOpts { whole_word: true, ..SearchOpts::default() });
        typed(&mut f, "foo");
        assert!(f.opts().whole_word, "opzioni ricordate");
        // Alt+C/Alt+W/Alt+R: la query non cambia, la ricerca nel testo riparte.
        assert_eq!(f.key(0x43, false, true, false), FinderEvent::OptsChanged);
        assert_eq!(f.key(0x57, false, true, false), FinderEvent::OptsChanged);
        assert_eq!(f.key(0x52, false, true, false), FinderEvent::OptsChanged);
        assert_eq!(f.opts(), SearchOpts { case_sensitive: true, whole_word: false, regex: true });
        assert_eq!(f.query(), "foo");
        assert_eq!(f.key(0x41, false, true, false), FinderEvent::None, "altri Alt+tasto: niente");
        assert_eq!(f.key(0x43, true, true, false), FinderEvent::None, "AltGr+C non è una levetta");
        // Click: le levette stanno fra il campo e la ✕, in ordine Aa, ab, .*.
        let [t0, t1, t2] = f.toggle_rects(b);
        let (fr, cr) = (f.field_rect(b), f.close_rect(b));
        assert!(fr.x + fr.w < t0.x && t0.x < t1.x && t1.x < t2.x && t2.x + t2.w < cr.x);
        assert_eq!(f.click(t2.x + 3.0, t2.y + 5.0, b, false, false), FinderEvent::OptsChanged);
        assert!(!f.opts().regex);
        assert_eq!(f.toggle_at(t1.x + 3.0, t1.y + 5.0, b).map(|(_, k)| k), Some(1));
        assert_eq!(f.toggle_at(fr.x + 3.0, fr.y + 5.0, b), None);
        assert_eq!(f.click(t1.x + 3.0, t1.y + 5.0, b, false, false), FinderEvent::OptsChanged);
        assert!(f.opts().whole_word);
        assert!(!f.dragging(), "un click sulle levette non seleziona testo");
    }
}
