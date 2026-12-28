//! Popup «Cerca nei file» (`find-in-files`, docs/studi/PIANO-RICERCA-E-INDICE.md §5.B.3) in stile «Find
//! in Path»: campo di ricerca, levette «Aa» maiuscole/minuscole (`Alt+C`), «ab» parola intera
//! (`Alt+W`), «.*» espressione regolare (`Alt+R`) come la barra `Ctrl+F` dell'editor, campo filtro
//! dei file (`*.rs, src/`, `Tab` per passarci), risultati raggruppati per file (riga, testo con
//! l'occorrenza evidenziata, «non salvato» per i documenti in memoria), riquadro di anteprima in
//! basso, riga di stato (file verificati, «indice in costruzione: ricerca completa ma più lenta»,
//! «regex non valida» in rosso). `Invio` o doppio click aprono il risultato, `Esc` chiude.
//! Snippet su più righe: [`TextFinder::paste`] incolla nella query tutto il testo, `Maiusc+Invio`
//! aggiunge un a capo; il campo resta di una riga e mostra gli a capo come «↵».
//!
//! Solo disegno e input: la ricerca la fa `control/app/text_finder_glue.rs`.
//! Ondata 1, agente 1h.

use std::cell::Cell;
use std::collections::HashMap;

use crate::boundary::platform::gfx::{hex, Draw};
use crate::boundary::system::index::{Batch, Found};
use crate::boundary::ui::icons::{doc_glyph, doc_glyph_color, DocGlyph};
use crate::boundary::ui::widgets;
use crate::entity::i18n::{fill, tr};
use crate::entity::index::{Hit, Origin, SearchOpts};
use crate::entity::keys::{VK_DOWN, VK_END, VK_ESCAPE, VK_HOME, VK_NEXT, VK_PRIOR, VK_RETURN, VK_TAB, VK_UP};
use crate::entity::layout::Rect;
use crate::entity::theme::Theme;

const MAX_W: f32 = 1000.0;
const PAD: f32 = 12.0;
const QUERY_H: f32 = 28.0;
const FILTER_H: f32 = 28.0;
const STATUS_H: f32 = 28.0;
const ROW_H: f32 = 24.0;
/// Larghezza di una levetta «Aa»/«ab»/«.*».
pub(crate) const TOGGLE_W: f32 = 28.0;
const CLOSE_W: f32 = 30.0;
/// Frazione dell'altezza del popup occupata dall'anteprima.
const PREVIEW_FRAC: f32 = 0.4;
const WHEEL_ROWS: usize = 3;

/// Esito di un evento.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextFinderEvent {
    None,
    Redraw,
    /// Query, opzioni o filtro cambiati: rilanciare la ricerca.
    Search,
    /// Scelta cambiata: serve l'anteprima del risultato con questo indice (`set_preview`).
    Preview(usize),
    /// Aprire il risultato con questo indice.
    Open(usize),
    Close,
}

/// Campo che riceve la tastiera.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
enum Field {
    #[default]
    Query,
    Filter,
}

/// Riga dell'elenco: intestazione di un file (indice del gruppo) o risultato (indice in `found`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Row {
    Header(usize),
    Item(usize),
}

/// Risultati di uno stesso file, nell'ordine di arrivo.
struct Group {
    origin: Origin,
    items: Vec<usize>,
}

/// Zone del popup, in DIP.
struct Geo {
    popup: Rect,
    query: Rect,
    /// `Aa`, `ab`, `.*`.
    toggles: [Rect; 3],
    close: Rect,
    filter: Rect,
    list: Rect,
    preview: Rect,
    status: Rect,
}

#[derive(Default)]
pub struct TextFinder {
    query: String,
    filter: String,
    focus: Field,
    opts: SearchOpts,
    found: Vec<Found>,
    groups: Vec<Group>,
    group_of: HashMap<String, usize>,
    rows: Vec<Row>,
    /// Indici in `found` nell'ordine mostrato (raggruppato).
    order: Vec<usize>,
    status: Batch,
    /// Righe dell'anteprima e numero (0-based) della prima.
    preview: (Vec<String>, u32),
    /// Risultato (indice in `found`) di cui `preview` è l'anteprima.
    preview_of: Option<usize>,
    sel: Option<usize>,
    /// Prima riga (di `rows`) visibile.
    scroll: usize,
    /// Righe visibili nell'ultimo disegno (serve a PgSu/PgGiù e allo scorrimento).
    view_rows: Cell<usize>,
}

fn origin_key(o: &Origin) -> String {
    match o {
        Origin::Disk(p) => p.clone(),
        Origin::Unsaved(p) => format!("\u{0}{}", p.display()),
    }
}

/// Nome e cartella (attenuata) di un'origine.
fn name_and_dir(o: &Origin) -> (String, String) {
    match o {
        Origin::Disk(p) => match p.rfind('/') {
            Some(i) => (p[i + 1..].to_string(), p[..i].to_string()),
            None => (p.clone(), String::new()),
        },
        Origin::Unsaved(p) => (
            p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| p.display().to_string()),
            p.parent().map(|d| d.display().to_string()).unwrap_or_default(),
        ),
    }
}

fn glyph_for(name: &str) -> DocGlyph {
    if crate::entity::prompt::file::is_prompt_path(std::path::Path::new(name)) {
        return DocGlyph::Prompt;
    }
    let ext = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    match ext.as_str() {
        "md" | "markdown" => DocGlyph::Markdown,
        "http" | "rest" => DocGlyph::Http,
        "sql" => DocGlyph::Sql,
        "png" | "jpg" | "jpeg" | "gif" | "bmp" | "webp" | "ico" => DocGlyph::Image,
        "pdf" => DocGlyph::Pdf,
        "diff" | "patch" => DocGlyph::Diff,
        _ => DocGlyph::Text,
    }
}

/// Porta `i` al confine di carattere più vicino (verso sinistra) dentro `s`.
fn floor_boundary(s: &str, mut i: usize) -> usize {
    i = i.min(s.len());
    while !s.is_char_boundary(i) {
        i -= 1;
    }
    i
}

/// Intervallo in byte dell'occorrenza dentro `hit.line_text` (che può essere accorciato: vedi
/// `line_offset`), limitato ai confini di carattere.
pub fn hit_span(hit: &Hit) -> (usize, usize) {
    let text = &hit.line_text;
    let a = floor_boundary(text, hit.start.saturating_sub(hit.line_offset) as usize);
    let b = floor_boundary(text, hit.end.saturating_sub(hit.line_offset) as usize).max(a);
    (a, b)
}

/// Disegna `text` con `span` evidenziato dal colore `mark` dietro e scritto in `strong`, così si
/// legge anche quando il resto della riga è in tono secondario; `mono` sceglie il carattere.
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_marked(d: &mut Draw, text: &str, span: Option<(usize, usize)>, x: f32, y: f32, w: f32, h: f32, fg: crate::boundary::platform::gfx::Color, mark: crate::boundary::platform::gfx::Color, strong: crate::boundary::platform::gfx::Color, mono: bool) {
    let width = |d: &Draw, s: &str| if mono { d.r.etext_width(s) } else { d.r.ui_text_width(s) };
    let mut marked = None;
    if let Some((a, b)) = span.filter(|(a, b)| b > a) {
        let x0 = x + width(d, &text[..a]);
        let x1 = x + width(d, &text[..b]);
        if x0 < x + w {
            let x1 = x1.min(x + w);
            d.fill_round(x0, y, x1 - x0, h, 2.0, mark);
            marked = Some((x0, x1));
        }
    }
    if mono {
        d.etext(text, x, y, w, h, fg);
    } else {
        d.ui_text(text, x, y, w, h, fg);
    }
    if let Some((x0, x1)) = marked {
        d.push_clip(x0, y, x1 - x0, h);
        if mono {
            d.etext(text, x, y, w, h, strong);
        } else {
            d.ui_text(text, x, y, w, h, strong);
        }
        d.pop_clip();
    }
}

/// Levette «Aa» maiuscole/minuscole, «ab» parola intera (sottolineata a staffa), «.*» regex
/// nei rettangoli `rects`, accese secondo `opts` (anche il popup Cerca, `file_finder.rs`).
pub(crate) fn draw_toggles(d: &mut Draw, t: &Theme, rects: &[Rect; 3], opts: SearchOpts) {
    let on = [opts.case_sensitive, opts.whole_word, opts.regex];
    for (k, (r, label)) in rects.iter().zip(["Aa", "ab", ".*"]).enumerate() {
        if on[k] {
            // Acceso: `accentSoft` arrotondato (studio sezione 1).
            let soft = widgets::tones(t).accent_soft;
            d.fill_round(r.x + 1.0, r.y + 3.0, r.w - 2.0, r.h - 6.0, crate::entity::style::RADIUS_CONTROL, hex(soft));
        }
        let color = hex(if on[k] { t.fg } else { t.muted });
        let lw = d.r.ui_text_width(label);
        let ty = r.y + (r.h - 18.0) / 2.0;
        d.ui_text(label, r.x + (r.w - lw) / 2.0, ty, r.w, r.h, color);
        if k == 1 {
            let (x0, x1, y) = (r.x + (r.w - lw) / 2.0, r.x + (r.w + lw) / 2.0, ty + 16.0);
            d.fill(x0, y, x1 - x0, 1.0, color);
            d.fill(x0, y - 2.0, 1.0, 3.0, color);
            d.fill(x1 - 1.0, y - 2.0, 1.0, 3.0, color);
        }
    }
}

/// Cambia l'opzione `which` (0 = maiuscole/minuscole, 1 = parola intera, 2 = regex).
pub(crate) fn flip(opts: &mut SearchOpts, which: usize) {
    match which {
        0 => opts.case_sensitive = !opts.case_sensitive,
        1 => opts.whole_word = !opts.whole_word,
        _ => opts.regex = !opts.regex,
    }
}

/// Levetta di una scorciatoia `Alt+C`/`Alt+W`/`Alt+R` (codice del tasto).
pub(crate) fn toggle_key(vk: u16) -> Option<usize> {
    match vk {
        0x43 => Some(0),
        0x57 => Some(1),
        0x52 => Some(2),
        _ => None,
    }
}

impl TextFinder {
    /// Con le opzioni ricordate nella sessione e, se c'è, il testo selezionato nell'editor.
    pub fn new(opts: SearchOpts, query: String) -> Self {
        Self { opts, query, view_rows: Cell::new(12), ..Self::default() }
    }

    pub fn query(&self) -> &str {
        &self.query
    }

    pub fn filter(&self) -> &str {
        &self.filter
    }

    pub fn opts(&self) -> SearchOpts {
        self.opts
    }

    /// Nuova ricerca: toglie i risultati.
    pub fn clear(&mut self) {
        self.found.clear();
        self.groups.clear();
        self.group_of.clear();
        self.rows.clear();
        self.order.clear();
        self.status = Batch::default();
        self.preview = (Vec::new(), 0);
        self.preview_of = None;
        self.sel = None;
        self.scroll = 0;
    }

    /// Lotto arrivato (risultati da aggiungere e contatori).
    pub fn push(&mut self, batch: Batch) {
        let Batch { found, done, scanned, total, dumb, error } = batch;
        self.status = Batch { found: Vec::new(), done, scanned, total, dumb, error };
        if !found.is_empty() {
            for f in found {
                let idx = self.found.len();
                let key = origin_key(&f.hit.origin);
                let g = match self.group_of.get(&key) {
                    Some(&g) => g,
                    None => {
                        self.groups.push(Group { origin: f.hit.origin.clone(), items: Vec::new() });
                        self.group_of.insert(key, self.groups.len() - 1);
                        self.groups.len() - 1
                    }
                };
                self.groups[g].items.push(idx);
                self.found.push(f);
            }
            self.rebuild_rows();
            if self.sel.is_none() {
                self.sel = self.order.first().copied();
            }
        }
    }

    fn rebuild_rows(&mut self) {
        self.rows.clear();
        self.order.clear();
        for (g, grp) in self.groups.iter().enumerate() {
            self.rows.push(Row::Header(g));
            for &i in &grp.items {
                self.rows.push(Row::Item(i));
                self.order.push(i);
            }
        }
    }

    pub fn found(&self) -> &[Found] {
        &self.found
    }

    /// Selezione la cui anteprima non è ancora caricata (il glue la chiede e risponde con
    /// [`TextFinder::set_preview`]).
    pub fn wants_preview(&self) -> Option<usize> {
        self.sel.filter(|&s| self.preview_of != Some(s))
    }

    /// Anteprima del risultato selezionato: righe e numero (0-based) della prima.
    pub fn set_preview(&mut self, lines: Vec<String>, first: u32) {
        self.preview = (lines, first);
        self.preview_of = self.sel;
    }

    fn field_mut(&mut self) -> &mut String {
        match self.focus {
            Field::Query => &mut self.query,
            Field::Filter => &mut self.filter,
        }
    }

    pub fn char(&mut self, c: char) -> TextFinderEvent {
        match c {
            '\u{8}' => {
                if self.field_mut().pop().is_none() {
                    return TextFinderEvent::None;
                }
            }
            // Ctrl+Backspace: toglie l'ultima parola.
            '\u{7f}' => {
                let f = self.field_mut();
                if f.is_empty() {
                    return TextFinderEvent::None;
                }
                let t = f.trim_end().len();
                f.truncate(t);
                let cut = f.rfind(|ch: char| ch.is_whitespace() || "/\\.,;:()".contains(ch)).map(|i| i + 1).unwrap_or(0);
                f.truncate(cut);
            }
            c if c.is_control() => return TextFinderEvent::None,
            c => self.field_mut().push(c),
        }
        TextFinderEvent::Search
    }

    /// Incolla in fondo al campo con la tastiera: nella query tutto il testo (a capo ridotti a
    /// `\n`, senza quelli in coda), nel filtro la prima riga.
    pub fn paste(&mut self, text: &str) -> TextFinderEvent {
        let text = text.replace("\r\n", "\n").replace('\r', "\n");
        let text = text.trim_end_matches('\n');
        let add: String = match self.focus {
            Field::Query => text.chars().filter(|c| *c == '\n' || !c.is_control()).collect(),
            Field::Filter => text.lines().next().unwrap_or("").chars().filter(|c| !c.is_control()).collect(),
        };
        if add.is_empty() {
            return TextFinderEvent::None;
        }
        self.field_mut().push_str(&add);
        TextFinderEvent::Search
    }

    /// Tasto (anche `Alt+C`/`Alt+W`/`Alt+R`, `Tab` fra i campi, `Maiusc+Invio` a capo nella query).
    pub fn key(&mut self, vk: u16, ctrl: bool, alt: bool, shift: bool) -> TextFinderEvent {
        if alt && !ctrl && let Some(k) = toggle_key(vk) {
            return self.toggle(k);
        }
        if vk == VK_RETURN && shift && !ctrl && self.focus == Field::Query {
            self.query.push('\n');
            return TextFinderEvent::Search;
        }
        match vk {
            VK_ESCAPE => TextFinderEvent::Close,
            VK_TAB => {
                self.focus = match self.focus {
                    Field::Query => Field::Filter,
                    Field::Filter => Field::Query,
                };
                TextFinderEvent::Redraw
            }
            VK_RETURN => self.sel.map(TextFinderEvent::Open).unwrap_or(TextFinderEvent::None),
            VK_UP | VK_DOWN | VK_HOME | VK_END | VK_PRIOR | VK_NEXT => self.navigate(vk),
            _ => TextFinderEvent::None,
        }
    }

    fn toggle(&mut self, which: usize) -> TextFinderEvent {
        flip(&mut self.opts, which);
        TextFinderEvent::Search
    }

    /// Sposta la selezione fra i risultati (le intestazioni si saltano).
    fn navigate(&mut self, vk: u16) -> TextFinderEvent {
        let n = self.order.len();
        if n == 0 {
            return TextFinderEvent::None;
        }
        let cur = self.sel.and_then(|s| self.order.iter().position(|&i| i == s));
        let page = self.view_rows.get().max(2) - 1;
        let next = match (vk, cur) {
            (VK_HOME, _) | (VK_DOWN, None) | (VK_NEXT, None) => 0,
            (VK_END, _) | (VK_UP, None) | (VK_PRIOR, None) => n - 1,
            (VK_DOWN, Some(p)) => (p + 1).min(n - 1),
            (VK_UP, Some(p)) => p.saturating_sub(1),
            (VK_NEXT, Some(p)) => (p + page).min(n - 1),
            (_, Some(p)) => p.saturating_sub(page),
            (_, None) => 0,
        };
        self.select(self.order[next])
    }

    /// Seleziona il risultato `i`: `Preview(i)` se è cambiato.
    fn select(&mut self, i: usize) -> TextFinderEvent {
        let changed = self.sel != Some(i);
        self.sel = Some(i);
        self.scroll_to_sel();
        if changed {
            TextFinderEvent::Preview(i)
        } else {
            TextFinderEvent::Redraw
        }
    }

    fn scroll_to_sel(&mut self) {
        let Some(s) = self.sel else { return };
        let Some(mut row) = self.rows.iter().position(|r| *r == Row::Item(s)) else { return };
        // Se sopra c'è l'intestazione del file, resta visibile insieme al primo risultato.
        if row > 0 && matches!(self.rows[row - 1], Row::Header(_)) {
            row -= 1;
        }
        let vis = self.view_rows.get().max(1);
        if row < self.scroll {
            self.scroll = row;
        } else if row >= self.scroll + vis {
            self.scroll = row + 1 - vis;
        }
    }

    fn geo(&self, bounds: (f32, f32)) -> Geo {
        let w = (bounds.0 * 0.85).clamp(200.0, MAX_W).min(bounds.0);
        let h = (bounds.1 * 0.75).max(200.0).min(bounds.1);
        let popup = Rect::new((bounds.0 - w) / 2.0, (bounds.1 - h) / 2.0, w, h);
        let ix = popup.x + PAD;
        let iw = popup.w - 2.0 * PAD;
        let qy = popup.y + PAD;
        let close = Rect::new(ix + iw - CLOSE_W, qy, CLOSE_W, QUERY_H);
        let t2 = Rect::new(close.x - 4.0 - TOGGLE_W, qy, TOGGLE_W, QUERY_H);
        let t1 = Rect::new(t2.x - TOGGLE_W, qy, TOGGLE_W, QUERY_H);
        let t0 = Rect::new(t1.x - TOGGLE_W, qy, TOGGLE_W, QUERY_H);
        let query = Rect::new(ix, qy, t0.x - 6.0 - ix, QUERY_H);
        let filter = Rect::new(ix, qy + QUERY_H + 6.0, iw, FILTER_H);
        let status = Rect::new(popup.x, popup.y + popup.h - STATUS_H, popup.w, STATUS_H);
        let ph = (popup.h * PREVIEW_FRAC).floor();
        let preview = Rect::new(popup.x, status.y - ph, popup.w, ph);
        let ly = filter.y + FILTER_H + 8.0;
        let list = Rect::new(popup.x, ly, popup.w, (preview.y - 4.0 - ly).max(ROW_H));
        Geo { popup, query, toggles: [t0, t1, t2], close, filter, list, preview, status }
    }

    pub fn rect(&self, bounds: (f32, f32)) -> Rect {
        self.geo(bounds).popup
    }

    pub fn mouse_move(&mut self, _x: f32, _y: f32, _bounds: (f32, f32)) -> bool {
        false
    }

    pub fn click(&mut self, x: f32, y: f32, bounds: (f32, f32), double: bool) -> TextFinderEvent {
        let g = self.geo(bounds);
        if !g.popup.contains(x, y) || g.close.contains(x, y) {
            return TextFinderEvent::Close;
        }
        if let Some(k) = g.toggles.iter().position(|r| r.contains(x, y)) {
            return self.toggle(k);
        }
        if g.query.contains(x, y) {
            self.focus = Field::Query;
            return TextFinderEvent::Redraw;
        }
        if g.filter.contains(x, y) {
            self.focus = Field::Filter;
            return TextFinderEvent::Redraw;
        }
        if g.list.contains(x, y) {
            let k = self.scroll + ((y - g.list.y) / ROW_H) as usize;
            if let Some(Row::Item(i)) = self.rows.get(k).copied() {
                let ev = self.select(i);
                return if double { TextFinderEvent::Open(i) } else { ev };
            }
        }
        TextFinderEvent::None
    }

    /// Rotella: scorre l'elenco (`delta > 0` verso l'alto).
    pub fn wheel(&mut self, delta: i32) {
        let max = self.rows.len().saturating_sub(self.view_rows.get().max(1));
        self.scroll = if delta > 0 { self.scroll.saturating_sub(WHEEL_ROWS) } else { (self.scroll + WHEEL_ROWS).min(max) };
    }

    /// Testo della riga di stato e se è un errore.
    fn status_line(&self) -> (String, bool) {
        if let Some(e) = &self.status.error {
            let msg = if self.opts.regex { tr("regex non valida").to_string() } else { e.clone() };
            return (msg, true);
        }
        let mut parts = vec![fill("{} risultati in {} file", &[&self.found.len().to_string(), &self.groups.len().to_string()])];
        if self.status.total > 0 {
            parts.push(fill("{}/{} file", &[&self.status.scanned.to_string(), &self.status.total.to_string()]));
        }
        if self.status.dumb {
            parts.push(tr("indice in costruzione: ricerca completa ma più lenta").to_string());
        }
        if !self.status.done {
            parts.push(tr("ricerca…").to_string());
        }
        (parts.join(" · "), false)
    }

    pub fn draw(&self, d: &mut Draw, t: &Theme, bounds: (f32, f32)) {
        let g = self.geo(bounds);
        let p = g.popup;
        // Modale: velo, raggio 8, `raised` con bordo `borderStrong`, ombra delle modali (#101).
        widgets::modal(d, t, p, bounds);

        // Campi.
        self.draw_field(d, t, g.query, &self.query.replace('\n', " ↵ "), tr("Cerca nei file…"), self.focus == Field::Query);
        self.draw_field(d, t, g.filter, &self.filter, tr("Filtro file (*.rs, src/)"), self.focus == Field::Filter);
        draw_toggles(d, t, &g.toggles, self.opts);
        widgets::close_button(d, t, g.close, false);

        self.draw_list(d, t, g.list);
        self.draw_preview(d, t, g.preview);

        // Stato.
        let s = g.status;
        widgets::rule(d, t, s.x + PAD, s.y, s.w - 2.0 * PAD, 1.0);
        let (text, err) = self.status_line();
        d.ui_text(&text, s.x + PAD, s.y + 5.0, s.w - 2.0 * PAD, 18.0, hex(if err { t.err } else { crate::entity::style::secondary(t) }));
    }

    fn draw_field(&self, d: &mut Draw, t: &Theme, r: Rect, text: &str, placeholder: &str, focused: bool) {
        widgets::field_box(d, t, r, widgets::FieldLook { focused, ..Default::default() });
        let ty = r.y + (r.h - 18.0) / 2.0;
        let tx = r.x + 10.0;
        if text.is_empty() {
            d.ui_text(placeholder, tx, ty, r.w - 20.0, 20.0, hex(crate::entity::style::secondary(t)));
            if focused {
                if crate::boundary::ui::blink::show(true) { d.fill(tx, ty + 1.0, 1.0, 16.0, hex(t.fg)); }
            }
        } else {
            d.ui_text(text, tx, ty, r.w - 20.0, 20.0, hex(t.fg));
            if focused {
                let cw = d.r.ui_text_width(text).min(r.w - 22.0);
                if crate::boundary::ui::blink::show(true) { d.fill(tx + cw + 1.0, ty + 1.0, 1.0, 16.0, hex(t.fg)); }
            }
        }
    }

    fn draw_list(&self, d: &mut Draw, t: &Theme, r: Rect) {
        let vis = ((r.h / ROW_H) as usize).max(1);
        self.view_rows.set(vis);
        d.push_clip(r.x, r.y, r.w, r.h);
        for (k, row) in self.rows.iter().enumerate().skip(self.scroll).take(vis) {
            let y = r.y + (k - self.scroll) as f32 * ROW_H;
            match *row {
                Row::Header(gi) => {
                    let grp = &self.groups[gi];
                    let (name, dir) = name_and_dir(&grp.origin);
                    d.fill_round(r.x + 6.0, y, r.w - 12.0, ROW_H, crate::entity::style::RADIUS_CONTROL, hex(widgets::tones(t).hover_raised));
                    let gl = glyph_for(&name);
                    let s = 14.0;
                    doc_glyph(d, gl, r.x + 14.0, y + (ROW_H - s) / 2.0, s, hex(doc_glyph_color(gl, t)));
                    let nx = r.x + 36.0;
                    let nw = d.r.ui_text_width(&name);
                    d.ui_text(&name, nx, y + 3.0, r.w - 80.0, ROW_H, hex(t.fg));
                    let mut right = fill("{}", &[&grp.items.len().to_string()]);
                    if matches!(grp.origin, Origin::Unsaved(_)) {
                        right = format!("{} · {}", tr("non salvato"), right);
                    }
                    let rw = d.r.ui_text_width(&right);
                    d.ui_text(&right, r.x + r.w - rw - 16.0, y + 3.0, rw + 4.0, ROW_H, hex(crate::entity::style::secondary(t)));
                    let avail = r.w - 36.0 - nw - 12.0 - rw - 28.0;
                    if !dir.is_empty() && avail > 30.0 {
                        d.ui_text(&dir, nx + nw + 10.0, y + 3.0, avail, ROW_H, hex(crate::entity::style::secondary(t)));
                    }
                }
                Row::Item(i) => {
                    let hit = &self.found[i].hit;
                    if self.sel == Some(i) {
                        widgets::list_row(d, t, Rect::new(r.x + 6.0, y, r.w - 12.0, ROW_H), true, true, false);
                    }
                    let num = (hit.line + 1).to_string();
                    d.ui_text(&num, r.x + 24.0, y + 3.0, 50.0, ROW_H, hex(crate::entity::style::secondary(t)));
                    // Testo senza i bianchi iniziali, con l'occorrenza evidenziata.
                    let (a, b) = hit_span(hit);
                    let lead = hit.line_text.len() - hit.line_text.trim_start().len();
                    let lead = lead.min(a);
                    let text = &hit.line_text[lead..];
                    draw_marked(
                        d,
                        text,
                        Some((a - lead, b - lead)),
                        r.x + 84.0,
                        y + 3.0,
                        r.w - 100.0,
                        ROW_H - 4.0,
                        hex(t.fg),
                        hex(t.warn).with_alpha(0.35),
                        hex(t.fg),
                        false,
                    );
                }
            }
        }
        d.pop_clip();
        if self.rows.len() > vis {
            let th = (r.h * vis as f32 / self.rows.len() as f32).max(12.0);
            let ty = r.y + (r.h - th) * self.scroll as f32 / (self.rows.len() - vis) as f32;
            crate::boundary::ui::widgets::thin_thumb(d, t, r.x + r.w, ty, th);
        }
    }

    fn draw_preview(&self, d: &mut Draw, t: &Theme, r: Rect) {
        widgets::rule(d, t, r.x + PAD, r.y, r.w - 2.0 * PAD, 1.0);
        let Some(i) = self.sel.filter(|&s| self.preview_of == Some(s)) else { return };
        let hit = &self.found[i].hit;
        let (lines, first) = (&self.preview.0, self.preview.1);
        let lh = 18.0;
        let n = ((r.h - 8.0) / lh) as usize;
        d.push_clip(r.x, r.y + 2.0, r.w, r.h - 2.0);
        for (k, line) in lines.iter().enumerate().take(n) {
            let y = r.y + 6.0 + k as f32 * lh;
            let ln = first + k as u32;
            let is_hit = ln == hit.line;
            if is_hit {
                d.fill_round(r.x + 6.0, y, r.w - 12.0, lh, crate::entity::style::RADIUS_CONTROL, hex(t.surface));
            }
            d.etext(&(ln + 1).to_string(), r.x + 16.0, y, 50.0, lh, hex(crate::entity::style::secondary(t)));
            // Le colonne dell'occorrenza sono della riga intera; se l'anteprima ripiega
            // sulla riga accorciata del risultato, vanno spostate di `line_offset`.
            let span = is_hit.then(|| {
                if *line == hit.line_text {
                    return hit_span(hit);
                }
                let a = floor_boundary(line, hit.start as usize);
                (a, floor_boundary(line, hit.end as usize).max(a))
            });
            draw_marked(d, line, span, r.x + 66.0, y, r.w - 80.0, lh, hex(t.fg), hex(t.warn).with_alpha(0.4), hex(t.fg), true);
        }
        d.pop_clip();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn found(path: &str, line: u32, text: &str, start: u32, end: u32) -> Found {
        Found {
            hit: Hit { origin: Origin::Disk(path.into()), line, start, end, line_text: text.into(), line_offset: 0, block_end: None },
            def: None,
            cfg_test_line: None,
        }
    }

    fn batch(found: Vec<Found>) -> Batch {
        Batch { found, done: false, scanned: 1, total: 5, ..Batch::default() }
    }

    fn sample() -> TextFinder {
        let mut f = TextFinder::new(SearchOpts::default(), String::new());
        f.push(batch(vec![
            found("src/a.rs", 0, "let foo = 1;", 4, 7),
            found("src/a.rs", 4, "foo()", 0, 3),
            found("src/b.rs", 9, "  foo", 2, 5),
        ]));
        f
    }

    #[test]
    fn grouping_and_incremental_push() {
        let mut f = sample();
        assert_eq!(f.found().len(), 3);
        assert_eq!(f.rows, vec![Row::Header(0), Row::Item(0), Row::Item(1), Row::Header(1), Row::Item(2)]);
        // Un file già visto riceve altri risultati: restano raggruppati, `found` mantiene l'ordine di arrivo.
        f.push(batch(vec![found("src/a.rs", 7, "foo", 0, 3), found("src/c.rs", 1, "foo", 0, 3)]));
        assert_eq!(f.order, vec![0, 1, 3, 2, 4]);
        assert_eq!(f.groups.len(), 3);
        assert_eq!(f.rows.iter().filter(|r| matches!(r, Row::Header(_))).count(), 3);
        // Stesso nome ma documento non salvato: gruppo distinto.
        f.push(batch(vec![Found {
            hit: Hit { origin: Origin::Unsaved(PathBuf::from("src/a.rs")), line: 0, start: 0, end: 1, line_text: "x".into(), line_offset: 0, block_end: None },
            def: None,
            cfg_test_line: None,
        }]));
        assert_eq!(f.groups.len(), 4);
        let (text, err) = f.status_line();
        assert!(!err);
        assert!(text.contains("6") && text.contains("4"), "{text}");
    }

    #[test]
    fn first_result_wants_preview() {
        let mut f = TextFinder::new(SearchOpts::default(), String::new());
        assert_eq!(f.wants_preview(), None);
        f.push(batch(vec![found("a.rs", 0, "x", 0, 1)]));
        assert_eq!(f.wants_preview(), Some(0));
        f.set_preview(vec!["x".into()], 0);
        assert_eq!(f.wants_preview(), None);
        f.push(batch(vec![found("a.rs", 1, "x", 0, 1)]));
        assert_eq!(f.wants_preview(), None, "la selezione non cambia con nuovi lotti");
        f.clear();
        assert_eq!(f.wants_preview(), None);
        assert!(f.found().is_empty());
    }

    #[test]
    fn navigation_skips_headers() {
        let mut f = sample();
        assert_eq!(f.sel, Some(0));
        assert_eq!(f.key(VK_DOWN, false, false, false), TextFinderEvent::Preview(1));
        assert_eq!(f.key(VK_DOWN, false, false, false), TextFinderEvent::Preview(2), "salta l'intestazione di b.rs");
        assert_eq!(f.key(VK_DOWN, false, false, false), TextFinderEvent::Redraw, "in fondo");
        assert_eq!(f.key(VK_UP, false, false, false), TextFinderEvent::Preview(1));
        assert_eq!(f.key(VK_HOME, false, false, false), TextFinderEvent::Preview(0));
        assert_eq!(f.key(VK_END, false, false, false), TextFinderEvent::Preview(2));
        assert_eq!(f.key(VK_PRIOR, false, false, false), TextFinderEvent::Preview(0));
        assert_eq!(f.key(VK_NEXT, false, false, false), TextFinderEvent::Preview(2));
        assert_eq!(f.key(VK_RETURN, false, false, false), TextFinderEvent::Open(2));
        assert_eq!(f.key(VK_ESCAPE, false, false, false), TextFinderEvent::Close);
        let mut vuoto = TextFinder::default();
        assert_eq!(vuoto.key(VK_DOWN, false, false, false), TextFinderEvent::None);
        assert_eq!(vuoto.key(VK_RETURN, false, false, false), TextFinderEvent::None);
    }

    #[test]
    fn typing_toggles_and_focus() {
        let mut f = TextFinder::new(SearchOpts::default(), "ab".into());
        assert_eq!(f.char('c'), TextFinderEvent::Search);
        assert_eq!(f.query(), "abc");
        assert_eq!(f.char('\u{8}'), TextFinderEvent::Search);
        assert_eq!(f.query(), "ab");
        assert_eq!(f.char('\n'), TextFinderEvent::None);
        // Snippet: incolla tutto nella query, Maiusc+Invio va a capo, Invio resta «apri».
        assert_eq!(f.paste("cd\r\nef\r\n"), TextFinderEvent::Search);
        assert_eq!(f.query(), "abcd\nef");
        assert_eq!(f.key(VK_RETURN, false, false, true), TextFinderEvent::Search);
        assert_eq!(f.query(), "abcd\nef\n");
        assert_eq!(f.key(VK_RETURN, false, false, false), TextFinderEvent::None, "nessun risultato da aprire");
        assert_eq!(f.paste(""), TextFinderEvent::None);
        f.query = "ab".into();
        assert_eq!(f.key(VK_TAB, false, false, false), TextFinderEvent::Redraw);
        assert_eq!(f.paste("*.rs\nsrc/"), TextFinderEvent::Search);
        assert_eq!(f.filter(), "*.rs", "nel filtro solo la prima riga");
        f.filter.clear();
        f.char('*');
        f.char('.');
        f.char('r');
        f.char('s');
        assert_eq!(f.filter(), "*.rs");
        assert_eq!(f.query(), "ab");
        f.char('\u{7f}');
        assert_eq!(f.filter(), "*.", "Ctrl+Backspace toglie la parola");
        f.key(VK_TAB, false, false, true);
        f.char('\u{7f}');
        assert_eq!(f.query(), "");
        assert_eq!(f.char('\u{8}'), TextFinderEvent::None);
        assert_eq!(f.key(0x43, false, true, false), TextFinderEvent::Search);
        assert_eq!(f.key(0x57, false, true, false), TextFinderEvent::Search);
        assert_eq!(f.key(0x52, false, true, false), TextFinderEvent::Search);
        let o = f.opts();
        assert!(o.case_sensitive && o.whole_word && o.regex);
        f.key(0x52, false, true, false);
        assert!(!f.opts().regex);
    }

    #[test]
    fn mouse() {
        let b = (1400.0, 900.0);
        let mut f = sample();
        let g = f.geo(b);
        assert_eq!(g.popup.w, 1000.0);
        assert_eq!(f.click(2.0, 2.0, b, false), TextFinderEvent::Close, "fuori");
        assert_eq!(f.click(g.close.x + 3.0, g.close.y + 3.0, b, false), TextFinderEvent::Close);
        let t = g.toggles[0];
        assert_eq!(f.click(t.x + 3.0, t.y + 3.0, b, false), TextFinderEvent::Search);
        assert!(f.opts().case_sensitive);
        let fl = g.filter;
        f.click(fl.x + 3.0, fl.y + 3.0, b, false);
        f.char('x');
        assert_eq!(f.filter(), "x");
        let row = |k: usize| g.list.y + k as f32 * ROW_H + 3.0;
        assert_eq!(f.click(g.list.x + 50.0, row(0), b, false), TextFinderEvent::None, "intestazione");
        assert_eq!(f.click(g.list.x + 50.0, row(2), b, false), TextFinderEvent::Preview(1));
        assert_eq!(f.click(g.list.x + 50.0, row(4), b, true), TextFinderEvent::Open(2));
        assert_eq!(f.click(g.list.x + 50.0, row(4), b, false), TextFinderEvent::Redraw, "già selezionato");
    }

    #[test]
    fn spans_follow_line_offset() {
        let mut h = Hit { origin: Origin::Disk("a".into()), line: 0, start: 10, end: 13, line_text: "xx foo yy".into(), line_offset: 7, block_end: None };
        assert_eq!(hit_span(&h), (3, 6));
        // Fuori limiti: si limita al testo.
        h.start = 100;
        h.end = 120;
        assert_eq!(hit_span(&h), (9, 9));
        h.line_text = "àè".into();
        h.line_offset = 0;
        h.start = 1;
        h.end = 3;
        let (a, b) = hit_span(&h);
        assert!(h.line_text.is_char_boundary(a) && h.line_text.is_char_boundary(b));
    }

    #[test]
    fn status_flags() {
        let mut f = TextFinder::default();
        f.push(Batch { dumb: true, scanned: 2, total: 9, error: Some("x".into()), ..Batch::default() });
        assert!(f.status_line().1);
        f.push(Batch { dumb: true, done: true, scanned: 9, total: 9, ..Batch::default() });
        let (s, err) = f.status_line();
        assert!(!err && s.contains("9/9") && s.contains("più lenta") && !s.contains("ricerca…"), "{s}");
    }

    #[test]
    fn scrolling_keeps_selection_visible() {
        let mut f = TextFinder::new(SearchOpts::default(), String::new());
        f.view_rows.set(5);
        f.push(batch((0..30).map(|i| found("a.rs", i, "foo", 0, 3)).collect()));
        f.key(VK_END, false, false, false);
        assert_eq!(f.sel, Some(29));
        assert_eq!(f.scroll, f.rows.len() - 5);
        f.key(VK_HOME, false, false, false);
        assert_eq!(f.scroll, 0);
        f.wheel(-120);
        assert_eq!(f.scroll, WHEEL_ROWS);
        f.wheel(120);
        assert_eq!(f.scroll, 0);
    }
}
