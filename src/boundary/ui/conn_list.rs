//! Elenco delle connessioni per gruppo, con la casella di ricerca in alto e i pulsanti «Nuova»,
//! «Duplica» ed «Elimina» in basso: la colonna sinistra degli editor delle connessioni SSH e
//! SQL (src/control/app/conn_editor.rs). Le righe le costruisce il chiamante (già filtrate con
//! [`matches`]); qui stanno selezione, scorrimento, tasti, click e disegno.

use super::form::{self, EditKey, LineEdit, Style};
use super::icons::Icon;
use super::scrollbar::{Bar, Hit};
use super::widgets::{self, FieldLook};
use crate::boundary::platform::gfx::{Draw, Font, hex};
use crate::entity::i18n::{fill, tr};
use crate::entity::layout::Rect;
use crate::entity::style;
use crate::entity::style::glyph;
use crate::entity::theme::Theme;

/// Le chiavi `1..1_000_000` rappresentano connessioni salvate (0 = Generali, >= 1_000_000 = host esterni).
fn is_conn_key(k: usize) -> bool {
    (1..1_000_000).contains(&k)
}

/// Riga dell'elenco.
#[derive(Clone, Debug)]
pub enum Row {
    /// Titolo di un gruppo.
    Header(String),
    /// Voce selezionabile: `key` la identifica per il chiamante.
    /// `badge`: icona disegnata (motore del database) dopo il `swatch`.
    Item { key: usize, label: String, sub: String, swatch: Option<u32>, icon: &'static str, badge: Option<Icon> },
}

impl Row {
    fn key(&self) -> Option<usize> {
        match self {
            Row::Item { key, .. } => Some(*key),
            Row::Header(_) => None,
        }
    }
}

/// `filter` (parole separate da spazi, senza maiuscole) compare tutto in uno dei testi.
pub fn matches(filter: &str, hay: &[&str]) -> bool {
    let all = hay.join(" ").to_lowercase();
    filter.split_whitespace().all(|w| all.contains(&w.to_lowercase()))
}

/// Parte cliccabile.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Search,
    /// Cancella la ricerca (×).
    Clear,
    Row(usize),
    /// Casella di spunta per la selezione multipla di una connessione.
    Check(usize),
    Add,
    Duplicate,
    Delete,
    /// «Apri un file SQLite» nella schermata vuota.
    OpenSqlite,
}

/// Cosa deve fare il chiamante.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ListAct {
    None,
    /// Il tasto scrive un carattere nella ricerca.
    Char,
    /// Selezione cambiata.
    Select(usize),
    /// Invio o doppio click: passare al modulo della voce.
    Open(usize),
    Add,
    Duplicate,
    Delete(usize),
    /// Aprire un file SQLite come connessione.
    OpenSqlite,
    /// Esc con la ricerca vuota: chiudere il pannello.
    Close,
}

/// Schermata vuota dell'elenco: che cosa serve e i pulsanti per iniziare.
#[derive(Clone, Debug)]
pub struct Empty {
    pub text: String,
    pub actions: Vec<(String, Part)>,
}

// Misure dello stile condiviso (src/entity/style.rs): ricerca alta come i campi, colonna
// rientrata di 12, righe arrotondate.
const SEARCH_H: f32 = style::INPUT_H;
const HEADER_H: f32 = style::LIST_HEADER_H;
const ITEM_H: f32 = style::LIST_ITEM_H;
const BAR_H: f32 = 42.0;
/// Altezza di ogni riga in più della descrizione di una voce.
const SUB_LINE_H: f32 = 16.0;
/// Rientro della colonna (ricerca, righe, pulsanti).
const PAD: f32 = style::PANEL_PAD_COLUMN;
/// Rientro del testo dentro la riga.
const TEXT_X: f32 = 10.0;

/// Spazio per la descrizione in una riga larga `row_w`.
fn sub_w(row_w: f32) -> f32 {
    row_w - TEXT_X - 6.0
}

/// Divide `text` in righe larghe al più `w` (a capo fra le parole; una parola più lunga di `w`
/// resta intera sulla sua riga).
fn wrap(text: &str, w: f32, measure: &dyn Fn(&str) -> f32) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    let mut cur = String::new();
    for word in text.split(' ').filter(|s| !s.is_empty()) {
        let next = if cur.is_empty() { word.to_string() } else { format!("{cur} {word}") };
        if !cur.is_empty() && measure(&next) > w {
            lines.push(std::mem::replace(&mut cur, word.to_string()));
        } else {
            cur = next;
        }
    }
    if !cur.is_empty() {
        lines.push(cur);
    }
    lines
}

/// Zona sensibile della scrollbar.
const BAR: f32 = 10.0;

/// Geometria della colonna.
#[derive(Clone, Debug, Default)]
pub struct ListLayout {
    pub search: Rect,
    /// Area delle righe (scorre).
    pub view: Rect,
    /// Riquadro di ogni riga (stesso indice delle righe), già spostato dello scorrimento.
    pub rows: Vec<Rect>,
    pub buttons: Vec<(Part, Rect)>,
    pub content_h: f32,
    /// L'elenco mostra la schermata vuota (testo e pulsanti al posto delle righe).
    pub empty: bool,
    /// Elenco modificabile con caselle di spunta per la selezione multipla.
    pub editable: bool,
}

impl ListLayout {
    pub fn hit(&self, rows: &[Row], x: f32, y: f32) -> Option<Part> {
        if let Some((p, _)) = self.buttons.iter().find(|(_, r)| r.contains(x, y)) {
            return Some(*p);
        }
        if self.search.contains(x, y) {
            let clear = Rect::new(self.search.x + self.search.w - 26.0, self.search.y, 26.0, self.search.h);
            return Some(if clear.contains(x, y) { Part::Clear } else { Part::Search });
        }
        if !self.view.contains(x, y) {
            return None;
        }
        let (r, row) = self.rows.iter().zip(rows).find(|(r, _)| r.contains(x, y))?;
        let k = row.key()?;
        if self.editable && is_conn_key(k) && x <= r.x + TEXT_X + 20.0 {
            Some(Part::Check(k))
        } else {
            Some(Part::Row(k))
        }
    }

    fn max_scroll(&self) -> f32 {
        (self.content_h - self.view.h).max(0.0)
    }

    /// Scrollbar verticale dell'elenco (se le righe eccedono l'area).
    pub fn bar(&self, scroll: f32) -> Option<Bar> {
        Bar::new(true, Rect::new(self.view.x + self.view.w - BAR, self.view.y, BAR, self.view.h), self.view.h, self.max_scroll(), scroll)
    }
}

/// `buttons`: con «Nuova», «Duplica», «Elimina» in fondo (gli editor delle connessioni; le
/// categorie delle impostazioni generali non li hanno). `empty`: schermata vuota quando non ci
/// sono voci (al posto dell'elenco e dei pulsanti in fondo).
pub fn layout(rows: &[Row], r: Rect, scroll: f32, buttons: bool, empty: Option<&Empty>, measure: &dyn Fn(&str) -> f32) -> ListLayout {
    let search = Rect::new(r.x + PAD, r.y + PAD, r.w - 2.0 * PAD, SEARCH_H);
    let active = empty.is_some() && rows.iter().all(|row| row.key().is_none());
    let bar = if buttons && !active { BAR_H } else { 0.0 };
    let view = Rect::new(r.x, search.y + SEARCH_H + 8.0, r.w, (r.h - PAD - SEARCH_H - 8.0 - bar).max(40.0));
    let mut y = view.y - scroll;
    let top = y;
    let mut out = ListLayout { search, view, empty: active, editable: buttons, ..Default::default() };
    let row_w = r.w - 2.0 * PAD;
    for row in rows {
        let h = match row {
            Row::Header(_) => HEADER_H,
            // La descrizione va a capo invece di essere tagliata: una riga in più per ogni a capo.
            Row::Item { key, sub, .. } => {
                let extra = if buttons && is_conn_key(*key) { 20.0 } else { 0.0 };
                ITEM_H + (wrap(sub, (sub_w(row_w) - extra).max(40.0), measure).len().max(1) - 1) as f32 * SUB_LINE_H
            }
        };
        out.rows.push(Rect::new(r.x + PAD, y, row_w, h));
        y += h;
    }
    out.content_h = y - top + 4.0;
    if active {
        let e = empty.unwrap();
        let tx = view.x + 14.0;
        let maxw = (view.w - 28.0 - BAR).max(60.0);
        let lines = wrap(&e.text, maxw, measure);
        let mut by = view.y + 14.0 + lines.len() as f32 * 18.0 + 14.0;
        for (label, p) in &e.actions {
            let w = form::button_w(label, measure).min(maxw);
            out.buttons.push((*p, Rect::new(tx, by, w, style::BUTTON_H)));
            by += 38.0;
        }
        return out;
    }
    if !buttons {
        return out;
    }
    // Pulsanti in basso, divisi in parti uguali (almeno la larghezza dell'etichetta).
    let labels = [(Part::Add, tr("+ Nuova")), (Part::Duplicate, tr("Duplica")), (Part::Delete, tr("Elimina"))];
    let by = style::center_y(r.y + r.h - BAR_H, BAR_H, style::BUTTON_H);
    let avail = r.w - 2.0 * PAD - 12.0;
    let natural: f32 = labels.iter().map(|(_, l)| form::button_w(l, measure)).sum();
    let mut bx = r.x + PAD;
    for (p, l) in labels {
        let w = form::button_w(l, measure) * (avail / natural).max(0.5);
        out.buttons.push((p, Rect::new(bx, by, w, style::BUTTON_H)));
        bx += w + 6.0;
    }
    out
}

/// Stato della colonna.
#[derive(Clone, Debug, Default)]
pub struct ListState {
    /// Voce selezionata (chiave del chiamante).
    pub sel: usize,
    /// Chiavi delle connessioni selezionate in selezione multipla.
    pub selected: Vec<usize>,
    pub search: LineEdit,
    pub scroll: f32,
    pub hover: Option<Part>,
    /// Le voci si aggiungono, duplicano ed eliminano (Ctrl+N, Ctrl+D, Canc).
    pub editable: bool,
    /// Pollice della scrollbar afferrato: scarto del mouse dall'inizio del pollice.
    thumb: Option<f32>,
}

impl ListState {
    /// Elenco delle connessioni (con «Nuova», «Duplica», «Elimina»).
    pub fn editable() -> Self {
        ListState { editable: true, ..Default::default() }
    }

    pub fn is_checked(&self, k: usize) -> bool {
        self.selected.contains(&k)
    }

    pub fn toggle_check(&mut self, k: usize) {
        if !self.editable || !is_conn_key(k) {
            return;
        }
        if let Some(pos) = self.selected.iter().position(|&x| x == k) {
            self.selected.remove(pos);
        } else {
            self.selected.push(k);
        }
    }

    pub fn select_range(&mut self, rows: &[Row], from: usize, to: usize) {
        let keys: Vec<usize> = rows.iter().filter_map(Row::key).filter(|&k| is_conn_key(k)).collect();
        let (Some(a), Some(b)) = (keys.iter().position(|&k| k == from), keys.iter().position(|&k| k == to)) else {
            self.toggle_check(to);
            return;
        };
        let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
        self.selected = keys[lo..=hi].to_vec();
    }

    pub fn clear_multi(&mut self) {
        self.selected.clear();
    }

    /// Chiavi delle connessioni su cui agire con Duplica/Elimina.
    pub fn multi_keys(&self) -> Vec<usize> {
        if !self.selected.is_empty() {
            self.selected.clone()
        } else if is_conn_key(self.sel) {
            vec![self.sel]
        } else {
            Vec::new()
        }
    }

    /// Indici delle voci selezionabili.
    fn items(rows: &[Row]) -> Vec<usize> {
        rows.iter().filter_map(Row::key).collect()
    }

    /// Selezione di `delta` voci più in là (frecce, PgSu/PgGiù), senza girare.
    fn step(&mut self, rows: &[Row], delta: i32) -> ListAct {
        let keys = Self::items(rows);
        if keys.is_empty() {
            return ListAct::None;
        }
        let i = keys.iter().position(|&k| k == self.sel).map_or(0, |i| (i as i32 + delta).clamp(0, keys.len() as i32 - 1) as usize);
        if keys[i] == self.sel {
            return ListAct::None;
        }
        self.sel = keys[i];
        ListAct::Select(self.sel)
    }

    /// Tasto con il fuoco nell'elenco: frecce e Invio sulle voci, il resto va alla ricerca.
    pub fn key(&mut self, rows: &[Row], vk: u16, ctrl: bool, shift: bool, alt: bool) -> ListAct {
        let shortcut = ctrl && !alt;
        match vk {
            0x26 => self.step(rows, -1),
            0x28 => self.step(rows, 1),
            0x21 => self.step(rows, -8),
            0x22 => self.step(rows, 8),
            0x0D | 0x09 if !Self::items(rows).is_empty() => {
                if !Self::items(rows).contains(&self.sel) {
                    self.step(rows, 0);
                }
                ListAct::Open(self.sel)
            }
            0x1B if !self.search.text.is_empty() => {
                self.search = LineEdit::default();
                ListAct::None
            }
            0x1B if !self.selected.is_empty() => {
                self.clear_multi();
                ListAct::None
            }
            0x1B => ListAct::Close,
            0x41 if shortcut && self.editable && self.search.text.is_empty() => {
                let all: Vec<usize> = Self::items(rows).into_iter().filter(|&k| is_conn_key(k)).collect();
                if self.selected.len() == all.len() {
                    self.selected.clear();
                } else {
                    self.selected = all;
                }
                ListAct::None
            }
            0x4E if shortcut && self.editable => ListAct::Add,
            0x44 if shortcut && self.editable => ListAct::Duplicate,
            0x2E if self.search.text.is_empty() && self.editable => ListAct::Delete(self.sel),
            _ => match self.search.key(vk, shortcut, shift) {
                EditKey::Char => ListAct::Char,
                _ => ListAct::None,
            },
        }
    }

    /// Carattere scritto nella ricerca. `true` se il filtro è cambiato.
    pub fn char(&mut self, c: char) -> bool {
        self.search.char(c)
    }

    /// Click nella colonna.
    #[allow(clippy::too_many_arguments)]
    pub fn click(&mut self, rows: &[Row], lay: &ListLayout, x: f32, y: f32, ctrl: bool, shift: bool, double: bool, measure: &dyn Fn(&str) -> f32) -> ListAct {
        // Scrollbar: sul pollice si afferra (poi `drag_to`), sulla traccia si scorre di una pagina.
        if let Some(bar) = lay.bar(self.scroll)
            && let Some(hit) = bar.press(x, y)
        {
            match hit {
                Hit::Thumb { off } => self.thumb = Some(off),
                Hit::Track { forward } => self.scroll = bar.page(forward),
            }
            return ListAct::None;
        }
        match lay.hit(rows, x, y) {
            Some(Part::Search) => {
                let p = form::caret_at(&self.search.text, x - lay.search.x - 28.0, measure);
                self.search.move_to(p, false);
                ListAct::None
            }
            Some(Part::Clear) => {
                self.search = LineEdit::default();
                ListAct::None
            }
            Some(Part::Check(k)) => {
                self.toggle_check(k);
                self.sel = k;
                ListAct::Select(k)
            }
            Some(Part::Row(k)) => {
                if self.editable && is_conn_key(k) && ctrl {
                    self.toggle_check(k);
                    self.sel = k;
                    ListAct::Select(k)
                } else if self.editable && is_conn_key(k) && shift {
                    let from = self.sel;
                    self.select_range(rows, from, k);
                    self.sel = k;
                    ListAct::Select(k)
                } else {
                    self.clear_multi();
                    self.sel = k;
                    if double { ListAct::Open(k) } else { ListAct::Select(k) }
                }
            }
            Some(Part::Add) => ListAct::Add,
            Some(Part::Duplicate) => ListAct::Duplicate,
            Some(Part::Delete) => ListAct::Delete(self.sel),
            Some(Part::OpenSqlite) => ListAct::OpenSqlite,
            None => ListAct::None,
        }
    }

    /// Trascinamento del pollice col mouse in `y`; `true` se lo scorrimento è cambiato.
    pub fn drag_to(&mut self, lay: &ListLayout, y: f32) -> bool {
        let (Some(off), Some(bar)) = (self.thumb, lay.bar(self.scroll)) else { return false };
        let v = bar.drag(off, 0.0, y);
        let changed = v != self.scroll;
        self.scroll = v;
        changed
    }

    /// Rilascio del tasto: lascia il pollice.
    pub fn mouse_up(&mut self) {
        self.thumb = None;
    }

    pub fn dragging(&self) -> bool {
        self.thumb.is_some()
    }

    pub fn wheel(&mut self, lay: &ListLayout, delta: i32) {
        let step = if delta > 0 { -ITEM_H * 2.0 } else { ITEM_H * 2.0 };
        self.scroll = (self.scroll + step).clamp(0.0, lay.max_scroll());
    }

    /// Scorre fino alla voce selezionata (con il titolo del gruppo sopra, se c'è).
    pub fn reveal(&mut self, rows: &[Row], lay: &ListLayout) {
        let Some(i) = rows.iter().position(|r| r.key() == Some(self.sel)) else { return };
        let r = lay.rows[i];
        let above = if i > 0 && matches!(rows[i - 1], Row::Header(_)) { HEADER_H } else { 0.0 };
        if r.y - above < lay.view.y {
            self.scroll -= lay.view.y - (r.y - above);
        } else if r.y + r.h > lay.view.y + lay.view.h {
            self.scroll += r.y + r.h - (lay.view.y + lay.view.h);
        }
        self.scroll = self.scroll.clamp(0.0, lay.max_scroll());
    }

    pub fn hover(&mut self, rows: &[Row], lay: &ListLayout, x: f32, y: f32) -> bool {
        let h = lay.hit(rows, x, y);
        let changed = h != self.hover;
        self.hover = h;
        changed
    }
}

/// Disegna la colonna. `focused`: la tastiera è nell'elenco (caret nella ricerca).
/// `can_edit`: la voce selezionata si può duplicare ed eliminare. `texts`: segnaposto della
/// ricerca e scritta dell'elenco vuoto (da tradurre). `empty`: schermata vuota con testo e
/// pulsanti.
#[allow(clippy::too_many_arguments)]
pub fn draw(d: &mut Draw, t: &Theme, rows: &[Row], st: &ListState, lay: &ListLayout, focused: bool, can_edit: bool, texts: (&str, &str), empty: Option<&Empty>) {
    // Ricerca.
    let s = lay.search;
    let hov = matches!(st.hover, Some(Part::Search | Part::Clear));
    widgets::field_box(d, t, s, FieldLook { focused, hover: hov, error: false });
    let ty = style::center_y(s.y, s.h, 18.0);
    widgets::icon(d, glyph::SEARCH, Rect::new(s.x + 6.0, s.y, 20.0, s.h), glyph::Size::Column, hex(t.muted));
    let tx = s.x + 28.0;
    let tw = s.w - 28.0 - 28.0;
    d.push_clip(tx - 1.0, s.y, tw + 2.0, s.h);
    if st.search.text.is_empty() {
        d.ui_text(texts.0, tx, ty, tw, 20.0, hex(t.muted).with_alpha(0.75));
    } else {
        d.text(&st.search.text, tx, ty, 2000.0, 20.0, hex(t.fg), Font::Ui);
    }
    if focused {
        let (a, b) = st.search.sel();
        if a < b {
            let (xa, xb) = (d.r.ui_text_width(&st.search.text[..a]), d.r.ui_text_width(&st.search.text[..b]));
            d.fill(tx + xa, s.y + 5.0, xb - xa, s.h - 10.0, hex(t.accent).with_alpha(0.3));
        }
        let cx = tx + d.r.ui_text_width(&st.search.text[..st.search.caret]);
        if crate::boundary::ui::blink::show(true) { d.fill(cx - 0.5, s.y + 6.0, 1.5, s.h - 12.0, hex(t.terminal.cursor)); }
    }
    d.pop_clip();
    if !st.search.text.is_empty() {
        let hot = st.hover == Some(Part::Clear);
        let c = hex(if hot { t.fg } else { t.muted });
        widgets::icon_button(d, t, Rect::new(s.x + s.w - 24.0, s.y + 2.0, 22.0, s.h - 4.0), glyph::CANCEL, glyph::Size::Header, glyph::Zone::Raised, hot, c);
    }
    // Righe (o schermata vuota).
    let v = lay.view;
    if lay.empty
        && let Some(e) = empty
    {
        let maxw = (v.w - 28.0 - BAR).max(60.0);
        let measure = |s: &str| d.r.ui_text_width(s);
        for (i, line) in wrap(&e.text, maxw, &measure).iter().enumerate() {
            d.text(line, v.x + 14.0, v.y + 14.0 + i as f32 * 18.0, maxw, 18.0, hex(t.muted), Font::Ui);
        }
        for (k, (label, p)) in e.actions.iter().enumerate() {
            let Some((_, r)) = lay.buttons.iter().find(|(q, _)| q == p) else { continue };
            let style = if k == 0 { Style::Primary } else { Style::Normal };
            form::draw_button(d, t, *r, label, style, true, st.hover == Some(*p), false);
        }
        return;
    }
    d.push_clip(v.x, v.y, v.w, v.h);
    if !rows.iter().any(|r| r.key().is_some()) {
        d.ui_text(texts.1, v.x + 14.0, v.y + 10.0, v.w - 28.0, 20.0, hex(t.muted));
    }
    for (row, r) in rows.iter().zip(&lay.rows) {
        if r.y > v.y + v.h || r.y + r.h < v.y {
            continue;
        }
        match row {
            Row::Header(g) => {
                // Titolo di gruppo: etichetta di sezione 11 DIP Semibold maiuscola.
                // Nome del gruppo scelto dall'utente: non si traduce.
                d.text_as(&g.to_uppercase(), r.x + TEXT_X, r.y + 10.0, r.w - 2.0 * TEXT_X, 18.0, hex(t.accent), style::FONT_SMALL, true);
            }
            Row::Item { key, label, sub, swatch, icon, badge } => {
                let checkable = lay.editable && is_conn_key(*key);
                let checked = checkable && st.is_checked(*key);
                let sel = *key == st.sel || checked;
                let hov = st.hover == Some(Part::Row(*key)) || st.hover == Some(Part::Check(*key));
                widgets::list_row(d, t, Rect::new(r.x, r.y + 1.0, r.w, r.h - 2.0), sel, focused, hov);
                let mut x = r.x + TEXT_X;
                let sub_x;
                if checkable {
                    let o = widgets::tones(t);
                    let cb_s = 14.0;
                    let cb_y = r.y + 6.0;
                    if checked {
                        d.fill_round(x, cb_y, cb_s, cb_s, 3.5, hex(t.accent));
                        d.polyline(
                            &[(x + cb_s * 0.22, cb_y + cb_s * 0.52), (x + cb_s * 0.44, cb_y + cb_s * 0.74), (x + cb_s * 0.80, cb_y + cb_s * 0.28)],
                            hex(t.bg),
                            Some(1.6),
                        );
                    } else {
                        let cb_hov = st.hover == Some(Part::Check(*key));
                        d.fill_round(x, cb_y, cb_s, cb_s, 3.5, hex(o.raised));
                        d.outline_round(x, cb_y, cb_s, cb_s, 3.5, hex(if cb_hov { t.accent } else { o.border_strong }), 1.1);
                    }
                    x += 20.0;
                    sub_x = x;
                } else {
                    sub_x = r.x + TEXT_X;
                }
                if let Some(c) = swatch {
                    d.fill_round(x, r.y + 8.0, 10.0, 10.0, 3.0, hex(*c));
                    x += 16.0;
                } else if let Some(code) = icon.chars().next().filter(|c| glyph::is_icon(*c)) {
                    widgets::icon(d, code, Rect::new(x, r.y + 3.0, 16.0, 20.0), glyph::Size::Column, hex(t.muted));
                    x += 18.0;
                } else if !icon.is_empty() {
                    d.ui_text(icon, x, r.y + 3.0, 16.0, 20.0, hex(t.muted));
                    x += 18.0;
                }
                if let Some(b) = badge {
                    b.draw(d, t, x, r.y + 4.0, 14.0, 1.0);
                    x += 20.0;
                }
                d.text(label, x, r.y + 3.0, r.x + r.w - x - 6.0, 20.0, hex(t.fg), Font::Ui);
                let measure = |s: &str| d.r.ui_text_width(s);
                let sw = (r.x + r.w - sub_x - 6.0).max(40.0);
                let lines = wrap(sub, sw, &measure);
                for (i, l) in lines.iter().enumerate() {
                    d.text(l, sub_x, r.y + 21.0 + i as f32 * SUB_LINE_H, sw, 18.0, hex(t.muted), Font::Ui);
                }
            }
        }
    }
    d.pop_clip();
    if let Some(bar) = lay.bar(st.scroll) {
        bar.draw(d, t, None);
    }
    // Pulsanti.
    let multi = st.selected.len();
    let multi_dup = fill("Duplica ({})", &[&multi.to_string()]);
    let multi_del = fill("Elimina ({})", &[&multi.to_string()]);
    for (p, r) in &lay.buttons {
        let (label, style, enabled): (&str, Style, bool) = match p {
            Part::Add => ("+ Nuova", Style::Primary, true),
            Part::Duplicate => (if multi > 1 { multi_dup.as_str() } else { "Duplica" }, Style::Normal, can_edit || multi > 0),
            Part::OpenSqlite => ("Apri un file SQLite", Style::Normal, can_edit),
            _ => (if multi > 1 { multi_del.as_str() } else { "Elimina" }, Style::Danger, can_edit || multi > 0),
        };
        form::draw_button(d, t, *r, label, style, enabled, st.hover == Some(*p) && enabled, false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// La descrizione lunga va a capo fra le parole e la riga si allunga.
    #[test]
    fn long_sub_wraps_and_grows_row() {
        let measure = |s: &str| s.chars().count() as f32 * 10.0;
        assert_eq!(wrap("Usage bar, Claude plan, Codex plan", 120.0, &measure), ["Usage bar,", "Claude plan,", "Codex plan"]);
        assert_eq!(wrap("", 120.0, &measure), Vec::<String>::new());
        let rows = vec![Row::Item { key: 0, label: "x".into(), sub: "aaaa bbbb cccc".into(), swatch: None, icon: "", badge: None }];
        // Colonna larga 130 → riga 106 (rientro 12 per lato) → descrizione 90: «aaaa bbbb» (90)
        // poi «cccc».
        let lay = layout(&rows, Rect::new(0.0, 0.0, 130.0, 400.0), 0.0, false, None, &measure);
        assert_eq!(lay.rows[0].w, 130.0 - 2.0 * PAD);
        assert_eq!(lay.rows[0].h, ITEM_H + SUB_LINE_H);
    }

    fn rows() -> Vec<Row> {
        let item = |key: usize, label: &str| Row::Item { key, label: label.into(), sub: String::new(), swatch: None, icon: "", badge: None };
        vec![item(0, "Generali"), Row::Header("Clienti".into()), item(1, "a"), item(2, "b"), Row::Header("Altro".into()), item(5, "c")]
    }

    /// Ricerca, righe e pulsanti rientrati di 12 nella colonna; ricerca e pulsanti alti 28.
    #[test]
    fn column_uses_panel_style() {
        let m = |s: &str| s.chars().count() as f32 * 7.0;
        let lay = layout(&rows(), Rect::new(100.0, 50.0, 240.0, 400.0), 0.0, true, None, &m);
        assert_eq!(lay.search, Rect::new(112.0, 62.0, 216.0, style::INPUT_H));
        assert!(lay.rows.iter().all(|row| row.x == 112.0 && row.w == 216.0));
        assert_eq!(lay.buttons.len(), 3);
        for (_, b) in &lay.buttons {
            assert_eq!(b.h, style::BUTTON_H);
            assert!(b.x >= 112.0 && b.x + b.w <= 328.0 + 0.01, "{b:?}");
            // Centrati nella fascia in fondo.
            assert_eq!(b.y, 50.0 + 400.0 - BAR_H + (BAR_H - style::BUTTON_H) / 2.0);
        }
    }

    #[test]
    fn filter_words() {
        assert!(matches("", &["x"]));
        assert!(matches("PROD db", &["db-prod", "Clienti"]));
        assert!(!matches("prod test", &["db-prod"]));
    }

    #[test]
    fn keys_move_over_items_only() {
        let r = rows();
        let mut st = ListState::editable();
        assert_eq!(st.key(&r, 0x28, false, false, false), ListAct::Select(1));
        assert_eq!(st.key(&r, 0x28, false, false, false), ListAct::Select(2));
        assert_eq!(st.key(&r, 0x28, false, false, false), ListAct::Select(5));
        assert_eq!(st.key(&r, 0x28, false, false, false), ListAct::None);
        assert_eq!(st.key(&r, 0x21, false, false, false), ListAct::Select(0));
        assert_eq!(st.key(&r, 0x0D, false, false, false), ListAct::Open(0));
        assert_eq!(st.key(&r, 0x4E, true, false, false), ListAct::Add);
        assert_eq!(st.key(&r, 0x2E, false, false, false), ListAct::Delete(0));
        // Le lettere vanno alla ricerca; Esc la svuota, poi chiude.
        assert_eq!(st.key(&r, 0x41, false, false, false), ListAct::Char);
        st.char('a');
        assert_eq!(st.key(&r, 0x2E, false, false, false), ListAct::None, "Canc modifica la ricerca");
        assert_eq!(st.key(&r, 0x1B, false, false, false), ListAct::None);
        assert!(st.search.text.is_empty());
        assert_eq!(st.key(&r, 0x1B, false, false, false), ListAct::Close);
        // Senza «Nuova»/«Elimina»: Ctrl+N e Canc non fanno nulla.
        let mut plain = ListState::default();
        assert_eq!(plain.key(&r, 0x4E, true, false, false), ListAct::None);
        assert_eq!(plain.key(&r, 0x2E, false, false, false), ListAct::None);
        let m = |s: &str| s.chars().count() as f32 * 7.0;
        assert!(layout(&r, Rect::new(0.0, 0.0, 240.0, 300.0), 0.0, false, None, &m).buttons.is_empty());
    }

    #[test]
    fn empty_state_has_actions() {
        let m = |s: &str| s.chars().count() as f32 * 7.0;
        let empty = Empty {
            text: "Interroga i tuoi database dall'editor".into(),
            actions: vec![("Aggiungi connessione".into(), Part::Add), ("Apri un file SQLite".into(), Part::OpenSqlite)],
        };
        let lay = layout(&[], Rect::new(0.0, 0.0, 240.0, 300.0), 0.0, true, Some(&empty), &m);
        assert!(lay.empty);
        assert_eq!(lay.buttons.len(), 2);
        assert_eq!(lay.hit(&[], lay.buttons[0].1.x + 2.0, lay.buttons[0].1.y + 2.0), Some(Part::Add));
        assert_eq!(lay.hit(&[], lay.buttons[1].1.x + 2.0, lay.buttons[1].1.y + 2.0), Some(Part::OpenSqlite));
        let mut st = ListState::editable();
        let r = &lay.buttons[1].1;
        assert_eq!(st.click(&[], &lay, r.x + 2.0, r.y + 2.0, false, false, false, &m), ListAct::OpenSqlite);
    }

    #[test]
    fn clicks_and_scroll() {
        let r = rows();
        let m = |s: &str| s.chars().count() as f32 * 7.0;
        let lay = layout(&r, Rect::new(0.0, 0.0, 240.0, 200.0), 0.0, true, None, &m);
        let mut st = ListState::default();
        // La riga 2 (voce 1) è dentro l'area visibile; la 3 cade appena sotto.
        let row = lay.rows[2];
        assert_eq!(st.click(&r, &lay, row.x + 40.0, row.y + 5.0, false, false, false, &m), ListAct::Select(1));
        assert_eq!(st.click(&r, &lay, row.x + 40.0, row.y + 5.0, false, false, true, &m), ListAct::Open(1));
        let header = lay.rows[1];
        assert_eq!(st.click(&r, &lay, header.x + 5.0, header.y + 5.0, false, false, false, &m), ListAct::None);
        let (_, add) = lay.buttons[0];
        assert_eq!(st.click(&r, &lay, add.x + 2.0, add.y + 2.0, false, false, false, &m), ListAct::Add);
        // Scrollbar: pagina sulla traccia, pollice trascinabile.
        let bar = lay.bar(0.0).expect("l'elenco eccede l'area");
        let track = bar.track;
        assert_eq!(st.click(&r, &lay, track.x + 2.0, track.y + track.h - 2.0, false, false, false, &m), ListAct::None);
        assert!(st.scroll > 0.0 && !st.dragging());
        st.scroll = 0.0;
        let th = bar.thumb();
        assert_eq!(st.click(&r, &lay, th.x + 2.0, th.y + 2.0, false, false, false, &m), ListAct::None);
        assert!(st.dragging());
        assert!(st.drag_to(&lay, th.y + 2.0 + 30.0));
        assert!(st.scroll > 0.0 && st.scroll <= lay.max_scroll());
        st.mouse_up();
        assert!(!st.dragging() && !st.drag_to(&lay, 0.0));
        st.scroll = 0.0;
        st.sel = 5;
        st.reveal(&r, &lay);
        let i = r.iter().position(|x| x.key() == Some(5)).unwrap();
        assert!(lay.rows[i].y + lay.rows[i].h - st.scroll <= lay.view.y + lay.view.h + 0.01);
    }

    #[test]
    fn multi_select_checkbox_ctrl_shift() {
        let r = rows();
        let m = |s: &str| s.chars().count() as f32 * 7.0;
        let lay = layout(&r, Rect::new(0.0, 0.0, 240.0, 400.0), 0.0, true, None, &m);
        let mut st = ListState::editable();
        // Click sul checkbox della voce 1 e della voce 2.
        let row1 = lay.rows[2];
        let row2 = lay.rows[3];
        st.click(&r, &lay, row1.x + 12.0, row1.y + 10.0, false, false, false, &m);
        st.click(&r, &lay, row2.x + 12.0, row2.y + 10.0, false, false, false, &m);
        assert_eq!(st.multi_keys(), vec![1, 2]);
        // Shift+click sulla voce 5 seleziona l'intervallo 2..=5 (voce 2 e voce 5).
        let row5 = lay.rows[5];
        st.click(&r, &lay, row5.x + 40.0, row5.y + 10.0, false, true, false, &m);
        assert_eq!(st.multi_keys(), vec![2, 5]);
        // Ctrl+A seleziona tutte le connessioni (1, 2, 5), escludendo Generali (0).
        st.key(&r, 0x41, true, false, false);
        assert_eq!(st.multi_keys(), vec![1, 2, 5]);
        // Esc svuota la selezione multipla prima di chiudere.
        assert_eq!(st.key(&r, 0x1B, false, false, false), ListAct::None);
        assert!(st.selected.is_empty());
    }
}
