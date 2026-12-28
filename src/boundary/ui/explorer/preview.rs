//! Anteprima Markdown di un file.
//!
//! Il testo ([`markdown::parse`]) si analizza solo quando cambia e si impagina solo quando cambiano
//! larghezza, zoom, font o tema, in un [`Doc`] (`src/boundary/ui/rich`): i suoi pezzi servono anche
//! alla ricerca, alla selezione col mouse e alla copia; le righe del sorgente di ogni blocco danno
//! la corrispondenza per lo scorrimento sincronizzato con il testo (modalità affiancata).
//!
//! Tabelle e blocchi di codice più larghi dell'anteprima scorrono in orizzontale (Shift+rotella)
//! dentro il loro riquadro. Immagini e diagrammi si preparano in background: quando sono pronti si
//! reimpagina.

use crate::boundary::platform::gfx::{Draw, Renderer, hex};
use crate::boundary::system::md_assets::Request;
use crate::boundary::ui::rich::{Doc, Paint, Piece, Place, Style, details_open};
use crate::entity::layout::Rect;
use crate::entity::text::markdown::{self, Node};
use crate::entity::text::md_link;
use crate::entity::text::md_view::{self, LineMap, Pos};
use crate::entity::text::search::Searcher;
use crate::entity::theme::Theme;
use std::path::PathBuf;

const PAD: f32 = 24.0;
/// Larghezza massima del testo.
const MAX_W: f32 = 900.0;
/// Larghezza sensibile della barra di scorrimento verticale.
const VBAR: f32 = 10.0;

/// Anteprima Markdown analizzata fuori dal thread UI: l'albero e lo stato dei `<details>`
/// (niente risorse DirectWrite, quindi si può preparare in un thread di caricamento).
pub(super) struct Parsed {
    nodes: Vec<Node>,
    lines: usize,
    open: Vec<bool>,
}

/// Analizza il testo Markdown senza costruire risorse grafiche.
pub(super) fn parse_source(text: &str) -> Parsed {
    let nodes = markdown::parse(text);
    let mut open = Vec::new();
    details_open(&nodes, &mut open);
    Parsed { nodes, lines: text.split('\n').count(), open }
}

/// Ricerca nell'anteprima.
struct Find {
    query: String,
    /// Generazione della ricerca compilata (query + opzioni): cambia se cambia una delle due.
    generation: u64,
    searcher: Option<Searcher>,
    hits: Vec<(usize, u32, u32)>,
    cur: usize,
    /// Generazione dell'impaginazione su cui sono calcolate le occorrenze.
    stamp: u64,
}

/// Pressione del mouse in corso.
#[derive(Clone, Debug, PartialEq)]
enum Press {
    /// Selezione col trascinamento; click senza movimento = segue il link o apre il `<details>`.
    Select { x: f32, y: f32, moved: bool, link: Option<String>, toggle: Option<usize>, picture: Option<(Request, String)> },
    /// Pollice della barra verticale: scarto dal bordo del pollice.
    Thumb { off: f32 },
    /// Pollice della barra orizzontale di un riquadro: indice del riquadro e scarto dal bordo sinistro.
    HThumb { region: usize, off: f32 },
}

/// Esito di un click su un link dell'anteprima.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Follow {
    /// URL esterno (http, https, mailto).
    Url(String),
    /// File o cartella locale esistente.
    Local(md_link::LocalTarget),
    /// Immagine o diagramma da guardare nel visore, con il suo testo alternativo.
    Picture(Request, String),
}

pub struct Preview {
    nodes: Vec<Node>,
    /// Righe del sorgente.
    lines: usize,
    /// Cartella del file (percorsi relativi delle immagini).
    base: PathBuf,
    doc: Doc,
    map: LineMap,
    /// Stato aperto/chiuso dei `<details>`.
    open: Vec<bool>,
    /// (larghezza, font monospazio, avanzamento*100, altezza riga*100 del codice, tema scuro,
    /// zoom*100) con cui è stato impaginato.
    key: Option<(i32, String, i32, i32, bool, i32)>,
    /// Generazione dell'impaginazione (cresce a ogni reimpaginazione).
    stamp: u64,
    pub scroll: f32,
    /// Altezza dell'ultima area disegnata (per pagina su/giù e scrollbar).
    pub view_h: f32,
    /// Area dell'ultimo disegno.
    area: Rect,
    /// Selezione: (ancora, cursore).
    sel: Option<(Pos, Pos)>,
    find: Option<Find>,
    press: Option<Press>,
}

impl Preview {
    pub fn new(text: &str, base: PathBuf) -> Self {
        Self::from_parsed(parse_source(text), base)
    }

    /// Costruisce l'anteprima dall'albero già analizzato in background.
    pub(super) fn from_parsed(parsed: Parsed, base: PathBuf) -> Self {
        Self {
            nodes: parsed.nodes,
            lines: parsed.lines,
            base,
            doc: Doc::default(),
            map: LineMap::default(),
            open: parsed.open,
            key: None,
            stamp: 0,
            scroll: 0.0,
            view_h: 0.0,
            area: Rect::new(0.0, 0.0, 0.0, 0.0),
            sel: None,
            find: None,
            press: None,
        }
    }

    /// Nuovo testo mantenendo lo scorrimento (e i `<details>` aperti, se sono gli stessi).
    pub fn update(&mut self, text: &str) {
        let parsed = parse_source(text);
        self.nodes = parsed.nodes;
        self.lines = parsed.lines;
        if parsed.open.len() != self.open.len() {
            self.open = parsed.open;
        }
        self.key = None;
    }

    pub fn scroll_by(&mut self, dy: f32) {
        self.scroll = (self.scroll + dy).max(0.0);
    }

    fn max_scroll(&self) -> f32 {
        (self.doc.height + 2.0 * PAD - self.view_h).max(0.0)
    }

    /// Impaginata almeno una volta?
    pub fn laid(&self) -> bool {
        self.key.is_some()
    }

    pub fn generation(&self) -> u64 {
        self.stamp
    }

    /// Posizione verticale (scorrimento) che corrisponde alla riga frazionaria del sorgente.
    pub fn y_for_line(&self, line: f32) -> f32 {
        self.map.y_of(line)
    }

    /// Riga frazionaria del sorgente in cima alla vista, dato uno scorrimento.
    pub fn line_for_y(&self, y: f32) -> f32 {
        self.map.line_of(y)
    }

    /// Immagine sotto il punto: dove porta se è dentro un link, altrimenti cosa mostrare nel visore.
    fn picture_at(&self, sx: f32, sy: f32) -> (Option<String>, Option<(Request, String)>) {
        let (ox, oy) = self.origin();
        match self.doc.pic_at(sx - ox, sy - oy) {
            Some(p) if p.link.is_some() => (p.link.clone(), None),
            Some(p) => (None, Some((p.req.clone(), p.alt.clone()))),
            None => (None, None),
        }
    }

    fn relayout(&mut self, r: &Renderer, width: f32, dark: bool, zoom: f32) {
        let old_scroll: Vec<f32> = self.doc.regions.iter().map(|g| g.scroll).collect();
        let old_count = self.doc.pieces.len();
        let style = Style::preview(dark);
        let mut doc = Doc::new(r, style.code_pt * zoom);
        let at = Place { x: 0.0, y: 0.0, w: width, zoom, ink: Paint::Fg, base: &self.base, open: &self.open, scroll: &old_scroll, hold: usize::MAX };
        doc.height = doc.markdown(r, &self.nodes, &style, at).max(0.0);
        self.map = LineMap::new(std::mem::take(&mut doc.points), self.lines, doc.height);
        self.doc = doc;
        self.stamp += 1;
        if self.doc.pieces.len() != old_count {
            self.sel = None;
        }
    }

    /// Origine del contenuto sullo schermo (prima dello scorrimento orizzontale dei riquadri).
    fn origin(&self) -> (f32, f32) {
        (self.area.x + PAD, self.area.y + PAD - self.scroll)
    }

    fn piece_rects(&self, p: &Piece, s: u32, e: u32) -> Vec<(f32, f32, f32, f32)> {
        self.doc.piece_rects(p, s, e)
    }

    /// Posizione nel testo più vicina al punto (coordinate dello schermo).
    fn hit(&self, sx: f32, sy: f32) -> Option<Pos> {
        let (ox, oy) = self.origin();
        self.doc.hit(sx - ox, sy - oy)
    }

    /// Link o `<details>` sotto il punto (solo se il punto è proprio sul testo).
    fn target_at(&self, sx: f32, sy: f32) -> (Option<String>, Option<usize>) {
        let (ox, oy) = self.origin();
        self.doc.target_at(sx - ox, sy - oy)
    }

    /// Riquadro la cui barra orizzontale (sotto il riquadro) sta sotto il punto.
    fn hbar_at(&self, sx: f32, sy: f32) -> Option<usize> {
        if !self.area.contains(sx, sy) || self.over_vbar(sx) {
            return None;
        }
        let (ox, oy) = self.origin();
        self.doc.hbar_at(sx - ox, sy - oy)
    }

    fn over_vbar(&self, x: f32) -> bool {
        self.max_scroll() > 0.0 && x >= self.area.x + self.area.w - VBAR
    }

    /// Puntatore sul punto: `Some(true)` = mano (link, `<details>`), `Some(false)` = testo.
    pub fn pointer(&self, x: f32, y: f32) -> Option<bool> {
        if !self.area.contains(x, y) || self.over_vbar(x) {
            return None;
        }
        let (link, toggle) = self.target_at(x, y);
        let (pic_link, picture) = self.picture_at(x, y);
        if link.is_some() || toggle.is_some() || pic_link.is_some() || picture.is_some() {
            return Some(true);
        }
        let (ox, oy) = self.origin();
        let (dx, dy) = (x - ox, y - oy);
        self.doc.pieces.iter().any(|p| {
            let px = p.x - self.doc.rscroll(p.region);
            dx >= px && dx <= px + p.w.max(4.0) && dy >= p.y && dy <= p.y + p.h
        }).then_some(false)
    }

    fn drag_thumb(&mut self, y: f32, off: f32) {
        let total = self.doc.height + 2.0 * PAD;
        let h = (self.area.h * self.area.h / total.max(1.0)).max(24.0);
        let track = (self.area.h - h).max(1.0);
        self.scroll = ((y - off - self.area.y) / track * self.max_scroll()).clamp(0.0, self.max_scroll());
    }

    /// Pressione del tasto sinistro nell'anteprima.
    pub fn mouse_down(&mut self, x: f32, y: f32, shift: bool) {
        if self.over_vbar(x) {
            let total = self.doc.height + 2.0 * PAD;
            let h = (self.area.h * self.area.h / total.max(1.0)).max(24.0);
            let ty = self.area.y + (self.area.h - h) * self.scroll / self.max_scroll().max(1.0);
            let off = if y >= ty && y <= ty + h { y - ty } else { h / 2.0 };
            self.drag_thumb(y, off);
            self.press = Some(Press::Thumb { off });
            return;
        }
        if let Some(i) = self.hbar_at(x, y) {
            let (ox, _) = self.origin();
            let g = &mut self.doc.regions[i];
            let rel = x - ox - g.x;
            let (tx, tw) = (g.thumb_x(), g.thumb_w());
            if rel >= tx && rel <= tx + tw {
                self.press = Some(Press::HThumb { region: i, off: rel - tx });
            } else {
                // Click sulla guida: una pagina verso il click, poi il pollice si può trascinare.
                let page = g.w * 0.9;
                g.scroll = (g.scroll + if rel < tx { -page } else { page }).clamp(0.0, g.max_scroll());
                self.press = None;
            }
            return;
        }
        let (link, toggle) = self.target_at(x, y);
        let (pic_link, picture) = self.picture_at(x, y);
        let link = link.or(pic_link);
        if let Some(p) = self.hit(x, y) {
            self.sel = match (shift, self.sel) {
                (true, Some((a, _))) => Some((a, p)),
                _ => Some((p, p)),
            };
        }
        self.press = Some(Press::Select { x, y, moved: false, link, toggle, picture });
    }

    /// Mouse trascinato: estende la selezione (scorrendo se si esce dall'area) o il pollice.
    pub fn mouse_drag(&mut self, x: f32, y: f32) {
        match self.press.clone() {
            Some(Press::Thumb { off }) => self.drag_thumb(y, off),
            Some(Press::HThumb { region, off }) => {
                let (ox, _) = self.origin();
                if let Some(g) = self.doc.regions.get_mut(region) {
                    g.scroll = g.scroll_for_thumb(x - ox - g.x - off);
                }
            }
            Some(Press::Select { x: x0, y: y0, moved, link, toggle, picture }) => {
                let moved = moved || (x - x0).abs() + (y - y0).abs() > 4.0;
                self.press = Some(Press::Select { x: x0, y: y0, moved, link, toggle, picture });
                if !moved {
                    return;
                }
                let a = self.area;
                if y < a.y {
                    self.scroll_by(-(a.y - y).min(60.0));
                } else if y > a.y + a.h {
                    self.scroll = (self.scroll + (y - a.y - a.h).min(60.0)).min(self.max_scroll());
                }
                if let (Some((anchor, _)), Some(p)) = (self.sel, self.hit(x, y.clamp(a.y, a.y + a.h))) {
                    self.sel = Some((anchor, p));
                }
            }
            None => {}
        }
    }

    /// Fine della pressione: un click senza trascinamento segue il link o apre/chiude il
    /// `<details>`. Restituisce l'URL esterno da aprire.
    pub fn mouse_up(&mut self) -> Option<Follow> {
        let press = self.press.take();
        if self.sel.is_some_and(|(a, b)| a == b) {
            self.sel = None;
        }
        let Some(Press::Select { moved: false, link, toggle, picture, .. }) = press else { return None };
        if let Some(l) = link {
            return self.follow(&l);
        }
        if let Some(i) = toggle
            && let Some(o) = self.open.get_mut(i)
        {
            *o = !*o;
            self.key = None;
            return None;
        }
        picture.map(|(req, name)| Follow::Picture(req, name))
    }

    /// Segue un link: ancora interna (scorre lì) o URL esterno (restituito).
    fn follow(&mut self, link: &str) -> Option<Follow> {
        let key = link.strip_prefix('#').map(|a| a.to_lowercase()).or_else(|| link.starts_with('^').then(|| link.to_lowercase()));
        if let Some(k) = key {
            if let Some(&y) = self.doc.anchors.get(&k).or_else(|| self.doc.anchors.get(&markdown::slug(&k))) {
                self.scroll = (y - 4.0).clamp(0.0, self.max_scroll());
            }
            return None;
        }
        let low = link.to_ascii_lowercase();
        if low.starts_with("http://") || low.starts_with("https://") || low.starts_with("mailto:") {
            return Some(Follow::Url(link.to_string()));
        }
        md_link::resolve(&self.base, link).map(Follow::Local)
    }

    /// Scorre all'ancora `anchor` (come un link `#ancora`); se non esiste non fa nulla.
    pub fn scroll_to_anchor(&mut self, anchor: &str) {
        self.follow(&format!("#{anchor}"));
    }

    /// Doppio click: seleziona la parola.
    pub fn double_click(&mut self, x: f32, y: f32) {
        if let Some((i, off)) = self.hit(x, y) {
            let (s, e) = md_view::word_at(&self.doc.pieces[i].text, off);
            self.sel = Some(((i, s), (i, e)));
        }
        self.press = None;
    }

    pub fn has_sel(&self) -> bool {
        self.sel.is_some_and(|(a, b)| a != b)
    }

    pub fn clear_sel(&mut self) {
        self.sel = None;
    }

    pub fn select_all(&mut self) {
        if let Some(last) = self.doc.pieces.len().checked_sub(1) {
            self.sel = Some(((0, 0), (last, md_view::utf16_len(&self.doc.pieces[last].text))));
        }
    }

    /// Testo selezionato (celle separate da tab, righe e blocchi da a capo).
    pub fn selected_text(&self) -> String {
        let Some((a, b)) = self.sel else { return String::new() };
        let texts: Vec<&str> = self.doc.pieces.iter().map(|p| p.text.as_str()).collect();
        let joins: Vec<&str> = self.doc.pieces.iter().map(|p| p.join).collect();
        md_view::selection_text(&texts, &joins, a, b)
    }

    /// Rotella: verticale, oppure orizzontale (Shift) dentro una tabella o un codice largo.
    pub fn wheel(&mut self, x: f32, y: f32, delta: i32, horizontal: bool) {
        let step = -(delta as f32) / 120.0 * 60.0;
        if horizontal {
            let (ox, oy) = self.origin();
            let (dx, dy) = (x - ox, y - oy);
            if let Some(g) = self.doc.region_at(dx, dy).and_then(|i| self.doc.regions.get_mut(i)) {
                g.scroll = (g.scroll + step).clamp(0.0, g.max_scroll());
                return;
            }
            // Fuori da tabelle e codice il testo va a capo: niente da scorrere di lato.
            return;
        }
        self.scroll_by(step);
    }

    // ---------- ricerca ----------

    /// Nuova query (ricerca incrementale): va alla prima occorrenza dalla cima della vista.
    pub fn set_query(&mut self, q: &str, searcher: Option<&Searcher>, generation: u64) {
        if self.find.as_ref().is_some_and(|f| f.query == q && f.generation == generation) {
            return;
        }
        let texts: Vec<&str> = self.doc.pieces.iter().map(|p| p.text.as_str()).collect();
        let hits = searcher.map_or_else(Vec::new, |s| md_view::find_all(&texts, s));
        let top = self.scroll - PAD;
        let cur = hits.iter().position(|h| self.doc.pieces[h.0].y >= top).unwrap_or(0);
        self.find = Some(Find { query: q.to_string(), generation, searcher: searcher.cloned(), hits, cur, stamp: self.stamp });
        self.reveal_current();
    }

    pub fn clear_find(&mut self) {
        self.find = None;
    }

    /// Occorrenza successiva o precedente (circolare).
    pub fn find_step(&mut self, forward: bool) {
        self.refresh_find();
        let Some(f) = &mut self.find else { return };
        let n = f.hits.len();
        if n == 0 {
            return;
        }
        f.cur = if forward { (f.cur + 1) % n } else { (f.cur + n - 1) % n };
        self.reveal_current();
    }

    /// (indice dell'occorrenza corrente, totale).
    pub fn find_count(&self) -> (usize, usize) {
        self.find.as_ref().map_or((0, 0), |f| (f.cur, f.hits.len()))
    }

    fn refresh_find(&mut self) {
        let stamp = self.stamp;
        let Some(f) = &self.find else { return };
        if f.stamp == stamp {
            return;
        }
        let texts: Vec<&str> = self.doc.pieces.iter().map(|p| p.text.as_str()).collect();
        let hits = f.searcher.as_ref().map_or_else(Vec::new, |s| md_view::find_all(&texts, s));
        let cur = f.cur.min(hits.len().saturating_sub(1));
        self.find = Some(Find { query: f.query.clone(), generation: f.generation, searcher: f.searcher.clone(), hits, cur, stamp });
    }

    /// Porta in vista l'occorrenza corrente (anche dentro un riquadro che scorre).
    fn reveal_current(&mut self) {
        let Some(&(i, s, n)) = self.find.as_ref().and_then(|f| f.hits.get(f.cur)) else { return };
        let Some(p) = self.doc.pieces.get(i) else { return };
        let rects = self.piece_rects(p, s, s + n);
        let (rx, ry, rw, rh) = rects.first().copied().unwrap_or((p.x, p.y, 0.0, p.h));
        if let Some(g) = p.region.and_then(|r| self.doc.regions.get_mut(r)) {
            let left = rx + g.scroll - g.x;
            if left < g.scroll || left + rw > g.scroll + g.w {
                g.scroll = (left - g.w / 3.0).clamp(0.0, g.max_scroll());
            }
        }
        let top = ry + PAD;
        let view = self.view_h.max(1.0);
        if top < self.scroll + PAD || top + rh > self.scroll + view - PAD {
            self.scroll = (top - view / 3.0).clamp(0.0, self.max_scroll());
        }
    }

    // ---------- disegno ----------

    /// Disegna l'anteprima in `area`. `t` è il tema dell'app ed `et` il tema dell'editor
    /// (palette di sintassi dei blocchi di codice). `focused` = l'anteprima ha la tastiera
    /// (colore della selezione).
    #[allow(clippy::too_many_arguments)]
    pub fn draw(&mut self, d: &mut Draw, area: Rect, t: &Theme, et: &Theme, zoom: f32, focused: bool) {
        self.view_h = area.h;
        self.area = area;
        let width = (area.w - 2.0 * PAD).clamp(50.0, MAX_W);
        let bg = hex(t.bg);
        let dark = 0.2126 * bg.r + 0.7152 * bg.g + 0.0722 * bg.b < 0.5;
        // Metriche del codice allo zoom corrente (famiglia, DPI, dimensione): se cambiano, reimpagina.
        let code_pt = Style::preview(dark).code_pt * zoom;
        let (code_adv, code_lh) = d.r.mono_metrics_pt(code_pt);
        let key = (width as i32, d.r.font_family().to_string(), (code_adv * 100.0) as i32, (code_lh * 100.0) as i32, dark, (zoom * 100.0) as i32);
        if self.key.as_ref() != Some(&key) || self.doc.assets_changed() {
            self.relayout(d.r, width, dark, zoom);
            self.key = Some(key);
        }
        self.refresh_find();
        self.scroll = self.scroll.min(self.max_scroll());
        d.push_clip(area.x, area.y, area.w, area.h);
        d.fill(area.x, area.y, area.w, area.h, hex(t.bg));
        let (ox, oy) = self.origin();
        if self.nodes.is_empty() {
            d.ui_text("(documento vuoto)", ox, oy, width, 20.0, hex(crate::entity::style::secondary(t)));
        }
        let mut paper = self.doc.paper(ox, oy, self.scroll - PAD - 4.0, self.scroll - PAD + area.h + 4.0);
        paper.under(d, t);
        if let Some(f) = &self.find {
            for (k, &(i, s, n)) in f.hits.iter().enumerate() {
                let current = k == f.cur;
                paper.mark(d, i, s, s + n, |d, r| {
                    d.fill(r.x, r.y, r.w, r.h, hex(t.warn).with_alpha(if current { 0.55 } else { 0.25 }));
                    if current {
                        d.outline(r.x, r.y, r.w, r.h, hex(t.warn), 1.0);
                    }
                });
            }
        }
        if let Some((a, b)) = self.sel.filter(|(a, b)| a != b) {
            let (a, b) = if a <= b { (a, b) } else { (b, a) };
            for i in a.0..=b.0.min(self.doc.pieces.len().saturating_sub(1)) {
                let s = if i == a.0 { a.1 } else { 0 };
                let e = if i == b.0 { b.1 } else { md_view::utf16_len(&self.doc.pieces[i].text) };
                paper.mark(d, i, s, e, |d, r| d.fill(r.x, r.y, r.w, r.h, hex(t.accent).with_alpha(if focused { 0.32 } else { 0.18 })));
            }
        }
        paper.text(d, t, et);
        let hot = match self.press {
            Some(Press::HThumb { region, .. }) => Some(region),
            _ => None,
        };
        paper.bars(d, t, hot);
        // Barra di scorrimento verticale sottile.
        let total = self.doc.height + 2.0 * PAD;
        if total > area.h {
            let h = (area.h * area.h / total).max(24.0);
            let ty = area.y + (area.h - h) * self.scroll / self.max_scroll().max(1.0);
            let hot = matches!(self.press, Some(Press::Thumb { .. }));
            d.fill(area.x + area.w - 6.0, ty, 4.0, h, hex(t.muted).with_alpha(if hot { 0.6 } else { 0.35 }));
        }
        d.pop_clip();
    }
}
