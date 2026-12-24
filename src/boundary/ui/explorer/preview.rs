//! Anteprima Markdown disegnata con Direct2D/DirectWrite. I blocchi di codice usano lo stesso
//! evidenziatore dell'editor (linguaggio dall'etichetta dopo ```).
//!
//! Il documento ([`markdown::parse`]) si analizza solo quando il testo cambia e si impagina
//! solo quando cambiano larghezza, zoom, font o tema: l'impaginazione produce «pezzi» di testo
//! in ordine di lettura (paragrafi, celle, righe di codice) e decorazioni (sfondi, bordi,
//! marcatori, immagini). I pezzi servono anche alla ricerca, alla selezione col mouse e alla
//! copia; le righe del sorgente di ogni blocco danno la corrispondenza per lo scorrimento
//! sincronizzato con il testo (modalità affiancata). I calcoli puri sono in
//! [`crate::entity::text::md_view`].
//!
//! Tabelle e blocchi di codice più larghi dell'anteprima scorrono in orizzontale (Shift+rotella)
//! dentro il loro riquadro.
//!
//! Immagini (locali, remote, SVG dei badge) e diagrammi ```mermaid si preparano in background
//! ([`md_assets`]): finché non sono pronti si vede un segnaposto, poi si reimpagina. Se non si
//! possono mostrare restano il testo alternativo (immagini) o il sorgente (diagrammi).

use crate::boundary::platform::gfx::{Draw, Renderer, TextLayout, TextRun, hex, range_rects};
use crate::boundary::system::md_assets::{self, Request, State as Asset};
use crate::entity::geom::{Color, Raster};
use crate::entity::i18n::tr;
use crate::entity::layout::Rect;
use crate::entity::text::buffer::{TAB, char_cols};
use crate::entity::text::markdown::{self, AlertKind, Align, Block, Img, Inline, Node, Table};
use crate::entity::text::md_link;
use crate::entity::text::md_view::{self, LineMap, Pos};
use crate::entity::text::search::Searcher;
use crate::entity::text::syntax::{self, Lang, State, Tok};
use crate::entity::style::glyph;
use crate::entity::theme::Theme;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

const PAD: f32 = 24.0;
const BODY: f32 = 14.5;
const UI_FONT: &str = "Segoe UI";
/// Corpo del testo del codice in punti, indipendente dalla dimensione del font del terminale.
/// (mono a 9,75 pt ≈ 13 DIP, poco meno del corpo dell'anteprima.)
const CODE_PT: f32 = 9.75;
/// Larghezza massima del testo.
const MAX_W: f32 = 900.0;
/// Altezza dei segnaposto (e dei riquadri d'errore) senza dimensioni note.
const PLACEHOLDER_H: f32 = 22.0;
/// Spazio fra immagini affiancate.
const PIC_GAP: f32 = 4.0;
/// Spazio per la barra di scorrimento orizzontale sotto tabelle e codice troppo larghi.
const HBAR: f32 = 10.0;
/// Larghezza sensibile della barra di scorrimento verticale.
const VBAR: f32 = 10.0;

/// Colore a tema, risolto al disegno (il tema può cambiare senza reimpaginare).
#[derive(Clone, Copy, Debug, PartialEq)]
enum Paint {
    Fg,
    Muted,
    Accent,
    Surface(f32),
    Mantle,
    Alert(AlertKind, f32),
}

fn alert_color(k: AlertKind, t: &Theme) -> u32 {
    match k {
        AlertKind::Note => t.terminal.ansi[4],
        AlertKind::Tip => t.terminal.ansi[2],
        AlertKind::Important => t.terminal.ansi[5],
        AlertKind::Warning => t.terminal.ansi[3],
        AlertKind::Caution => t.terminal.ansi[1],
    }
}

fn paint(p: Paint, t: &Theme) -> Color {
    match p {
        Paint::Fg => hex(t.fg),
        Paint::Muted => hex(t.muted),
        Paint::Accent => hex(t.accent),
        Paint::Surface(a) => hex(t.surface).with_alpha(a),
        Paint::Mantle => hex(t.mantle),
        Paint::Alert(k, a) => hex(alert_color(k, t)).with_alpha(a),
    }
}

/// Contenuto di un pezzo di testo.
enum Body {
    /// Testo impaginato da DirectWrite (a capo automatico, stili in linea).
    Text(TextLayout),
    /// Riga di codice a passo fisso: tratti evidenziati, tab già espansi.
    Mono(Vec<(String, Tok)>),
}

/// Pezzo di testo impaginato, selezionabile e cercabile. Coordinate del documento (origine in
/// alto a sinistra del testo, prima dello scorrimento).
struct Piece {
    text: String,
    body: Body,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    ink: Paint,
    /// Separatore prima del pezzo nel testo copiato (a capo; tab fra le celle di una riga).
    join: &'static str,
    /// Riquadro a scorrimento orizzontale che lo contiene.
    region: Option<usize>,
    /// Tratti `codice` in linea (UTF-16), per lo sfondo.
    code: Vec<(u32, u32)>,
    /// Link: inizio, lunghezza (UTF-16), destinazione.
    links: Vec<(u32, u32, String)>,
    /// Click = apre/chiude il `<details>` con questo indice.
    toggle: Option<usize>,
}

/// Un'immagine impaginata.
struct Pic {
    req: Request,
    /// `None` = in caricamento o non disponibile (vedi `failed`).
    img: Option<Arc<Raster>>,
    failed: bool,
    alt: String,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
}

/// Decorazione (disegnata sotto il testo).
enum Deco {
    Fill { x: f32, y: f32, w: f32, h: f32, c: Paint, r: f32 },
    Outline { x: f32, y: f32, w: f32, h: f32, c: Paint },
    /// Testo non selezionabile: marcatori degli elenchi, titoli degli avvisi.
    Label { layout: TextLayout, x: f32, y: f32, h: f32, c: Paint },
    /// Glifo di Segoe Fluent Icons (`entity::style::glyph`): frecce dei `<details>`, icone
    /// degli avvisi.
    Glyph { code: char, x: f32, y: f32, w: f32, h: f32, size: f32, c: Paint },
    /// Casella di una lista di attività.
    Check { x: f32, y: f32, s: f32, done: bool },
    Pic(Pic),
}

impl Deco {
    /// (y, altezza) per scartare ciò che è fuori vista.
    fn span(&self) -> (f32, f32) {
        match self {
            Deco::Fill { y, h, .. } | Deco::Outline { y, h, .. } | Deco::Label { y, h, .. } | Deco::Glyph { y, h, .. } => (*y, *h),
            Deco::Check { y, s, .. } => (*y, *s),
            Deco::Pic(p) => (p.y, p.h),
        }
    }
}

/// Riquadro che scorre in orizzontale (tabella o codice più largo dell'anteprima).
struct Region {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    content_w: f32,
    scroll: f32,
}

impl Region {
    fn max_scroll(&self) -> f32 {
        (self.content_w - self.w).max(0.0)
    }

    /// Larghezza del pollice della barra orizzontale.
    fn thumb_w(&self) -> f32 {
        (self.w * self.w / self.content_w.max(1.0)).max(24.0).min(self.w)
    }

    /// Ascissa del pollice rispetto al bordo sinistro del riquadro.
    fn thumb_x(&self) -> f32 {
        let m = self.max_scroll();
        if m <= 0.0 { 0.0 } else { (self.w - self.thumb_w()) * self.scroll / m }
    }

    /// Scorrimento corrispondente a un pollice con il bordo sinistro in `x` (relativo al riquadro).
    fn scroll_for_thumb(&self, x: f32) -> f32 {
        let track = (self.w - self.thumb_w()).max(1.0);
        (x / track * self.max_scroll()).clamp(0.0, self.max_scroll())
    }
}

/// Stato attuale di un asset, per l'impaginazione.
fn asset(req: &Request) -> (Option<Arc<Raster>>, bool) {
    match md_assets::get(req) {
        Asset::Ready(r) => (Some(r), false),
        Asset::Loading => (None, false),
        Asset::Failed(_) => (None, true),
    }
}

/// Dimensioni di un'immagine in DIP: quelle chieste da `width`/`height` (mantenendo le
/// proporzioni se ne manca una), altrimenti quelle naturali; mai più larga di `max_w`.
fn pic_size(natural: Option<(f32, f32)>, want_w: Option<f32>, want_h: Option<f32>, fallback_w: f32, max_w: f32) -> (f32, f32) {
    let (w, h) = match (natural, want_w, want_h) {
        (_, Some(w), Some(h)) => (w, h),
        (Some((nw, nh)), Some(w), None) if nw > 0.0 => (w, nh * w / nw),
        (Some((nw, nh)), None, Some(h)) if nh > 0.0 => (nw * h / nh, h),
        (Some(n), _, _) => n,
        (None, w, h) => (w.unwrap_or(fallback_w), h.unwrap_or(PLACEHOLDER_H)),
    };
    let (w, h) = (w.max(1.0), h.max(1.0));
    if w > max_w { (max_w, h * max_w / w) } else { (w, h) }
}

/// Dispone le immagini a righe (a capo quando non stanno nella larghezza), centrate se
/// richiesto. Ritorna l'altezza totale.
fn flow(pics: &mut [Pic], width: f32, center: bool) -> f32 {
    let mut y = 0.0;
    let mut start = 0;
    while start < pics.len() {
        let mut end = start;
        let mut row_w = 0.0;
        while end < pics.len() {
            let add = pics[end].w + if end > start { PIC_GAP } else { 0.0 };
            if end > start && row_w + add > width {
                break;
            }
            row_w += add;
            end += 1;
        }
        let row_h = pics[start..end].iter().map(|p| p.h).fold(0.0, f32::max);
        let mut x = if center { ((width - row_w) / 2.0).max(0.0) } else { 0.0 };
        for p in &mut pics[start..end] {
            p.x = x;
            p.y = y + (row_h - p.h) / 2.0;
            x += p.w + PIC_GAP;
        }
        y += row_h + PIC_GAP;
        start = end;
    }
    (y - PIC_GAP).max(0.0)
}

/// Testo con gli stili in linea come tratti UTF-16: (testo, stili, tratti di codice, link).
pub fn flatten(inl: &[Inline]) -> (String, Vec<TextRun>, Vec<(u32, u32)>, Vec<(u32, u32, String)>) {
    let mut text = String::new();
    let mut runs = Vec::new();
    let mut code = Vec::new();
    let mut links = Vec::new();
    let mut pos = 0u32;
    for i in inl {
        let len = i.text.encode_utf16().count() as u32;
        text.push_str(&i.text);
        let link = i.link.is_some();
        if i.bold || i.italic || link || i.code || i.strike {
            runs.push(TextRun { start: pos, len, bold: i.bold, italic: i.italic, underline: link, mono: i.code, strike: i.strike });
        }
        if i.code {
            code.push((pos, len));
        }
        if let Some(l) = &i.link {
            match links.last_mut() {
                Some((s, n, prev)) if *prev == *l && *s + *n == pos => *n += len,
                _ => links.push((pos, len, l.clone())),
            }
        }
        pos += len;
    }
    (text, runs, code, links)
}

/// Righe di un blocco di codice evidenziate, con i tab espansi.
pub fn code_lines(lang: Lang, text: &str) -> Vec<Vec<(String, Tok)>> {
    code_lines_from(lang, text, State::Normal)
}

/// Come [`code_lines`] per un pezzo di file, con lo stato dell'evidenziatore alla sua prima riga.
pub fn code_lines_from(lang: Lang, text: &str, mut st: State) -> Vec<Vec<(String, Tok)>> {
    text.split('\n')
        .map(|line| {
            let (spans, next) = syntax::highlight(lang, line, st);
            st = next;
            let mut col = 0;
            syntax::runs(line, &spans)
                .into_iter()
                .map(|(s, e, tok)| {
                    let mut out = String::new();
                    for c in line[s..e].chars() {
                        if c == '\t' {
                            let n = TAB - col % TAB;
                            out.extend(std::iter::repeat_n(' ', n));
                            col += n;
                        } else {
                            out.push(c);
                            col += char_cols(c);
                        }
                    }
                    (out, tok)
                })
                .collect()
        })
        .collect()
}

/// Colonna (a passo fisso) dello scostamento UTF-16 in una riga di codice.
fn mono_col(text: &str, off: u32) -> usize {
    let mut o = 0u32;
    let mut col = 0;
    for c in text.chars() {
        if o >= off {
            break;
        }
        o += c.len_utf16() as u32;
        col += char_cols(c);
    }
    col
}

/// Scostamento UTF-16 più vicino alla colonna (frazionaria) `col`.
fn mono_hit(text: &str, col: f32) -> u32 {
    let mut o = 0u32;
    let mut c0 = 0.0f32;
    for c in text.chars() {
        let w = char_cols(c) as f32;
        if col < c0 + w / 2.0 {
            return o;
        }
        c0 += w;
        o += c.len_utf16() as u32;
    }
    o
}

/// `<details>` contenuti (anche annidati), nell'ordine in cui li incontra l'impaginazione.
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

fn details_open(nodes: &[Node], out: &mut Vec<bool>) {
    for n in nodes {
        match &n.block {
            Block::Details { open, body, .. } => {
                out.push(*open);
                details_open(body, out);
            }
            Block::Quote(b) | Block::Alert { body: b, .. } => details_open(b, out),
            Block::List { items, .. } => items.iter().for_each(|i| details_open(&i.body, out)),
            Block::Footnotes(notes) => notes.iter().for_each(|f| details_open(&f.body, out)),
            _ => {}
        }
    }
}

fn count_details(nodes: &[Node]) -> usize {
    let mut v = Vec::new();
    details_open(nodes, &mut v);
    v.len()
}

/// Impaginazione in corso.
struct Lay<'a> {
    r: &'a Renderer,
    base: &'a Path,
    zoom: f32,
    dark: bool,
    code_adv: f32,
    code_lh: f32,
    pieces: Vec<Piece>,
    decos: Vec<(Deco, Option<usize>)>,
    regions: Vec<Region>,
    /// (riga del sorgente, y) per lo scorrimento sincronizzato.
    points: Vec<(usize, f32)>,
    /// Ancore dei titoli (`titolo`) e delle note (`^etichetta`), minuscole → y.
    anchors: HashMap<String, f32>,
    open: &'a [bool],
    old_scroll: &'a [f32],
    details: usize,
    ink: Paint,
    /// Scala del corpo del testo (note a piè di pagina più piccole).
    scale: f32,
    depth: usize,
    /// Spazio aggiunto dopo l'ultimo blocco (tolto in fondo a elementi e riquadri).
    gap: f32,
}

impl Lay<'_> {
    fn body(&self) -> f32 {
        BODY * self.zoom * self.scale
    }

    fn end(&mut self, y: f32, gap: f32) -> f32 {
        self.gap = gap * self.zoom;
        y + self.gap
    }

    fn region(&mut self, x: f32, y: f32, w: f32, h: f32, content_w: f32) -> usize {
        let i = self.regions.len();
        let scroll = self.old_scroll.get(i).copied().unwrap_or(0.0).min((content_w - w).max(0.0));
        self.regions.push(Region { x, y, w, h, content_w, scroll });
        i
    }

    /// Pezzo di testo a capo automatico; restituisce l'altezza.
    #[allow(clippy::too_many_arguments)]
    fn text(&mut self, inl: &[Inline], x: f32, y: f32, w: f32, size: f32, bold: bool, ink: Paint, toggle: Option<usize>) -> f32 {
        let (text, runs, code, links) = flatten(inl);
        let line_h = size * 1.33;
        if text.is_empty() {
            return line_h;
        }
        let Some((layout, h)) = self.r.text_layout(&text, UI_FONT, size, bold, w.max(1.0), true, &runs) else { return line_h };
        self.pieces.push(Piece { text, body: Body::Text(layout), x, y, w, h, ink, join: "\n", region: None, code, links, toggle });
        h
    }

    /// Etichetta non selezionabile allineata a destra in `right`.
    fn marker(&mut self, label: &str, right: f32, y: f32, size: f32, c: Paint) {
        if let Some((layout, h)) = self.r.text_layout(label, UI_FONT, size, false, 400.0, false, &[]) {
            let (_, w) = layout.widths();
            self.decos.push((Deco::Label { layout, x: right - w, y, h, c }, None));
        }
    }

    fn blocks(&mut self, nodes: &[Node], x: f32, w: f32, mut y: f32) -> f32 {
        self.gap = 0.0;
        for (k, node) in nodes.iter().enumerate() {
            self.points.push((node.line, y));
            y = self.block(node, k == 0, x, w, y);
        }
        y
    }

    fn block(&mut self, node: &Node, first: bool, x: f32, w: f32, mut y: f32) -> f32 {
        let z = self.zoom;
        let body = self.body();
        match &node.block {
            Block::Heading { level, content, anchor } => {
                let lv = (*level).clamp(1, 6) as usize;
                if !first {
                    y += [14.0, 12.0, 10.0, 8.0, 6.0, 6.0][lv - 1] * z;
                }
                let size = [26.0, 21.0, 18.0, 16.0, BODY, 13.5][lv - 1] * z;
                self.anchors.insert(anchor.to_lowercase(), y);
                let h = self.text(content, x, y, w, size, true, if lv <= 2 { Paint::Fg } else { Paint::Accent }, None);
                y += h;
                if lv <= 2 {
                    self.decos.push((Deco::Fill { x, y: y + 5.0 * z, w, h: 1.0, c: Paint::Surface(1.0), r: 0.0 }, None));
                    y += 6.0 * z;
                }
                self.end(y, if lv <= 2 { 12.0 } else { 8.0 })
            }
            Block::Paragraph(inl) => {
                let h = self.text(inl, x, y, w, body, false, self.ink, None);
                self.end(y + h, 10.0)
            }
            Block::List { start, items } => {
                let indent = 26.0 * z;
                self.depth += 1;
                let depth = self.depth;
                let line_h = body * 1.33;
                for (k, it) in items.iter().enumerate() {
                    self.points.push((it.line, y));
                    let cx = x + indent;
                    let y0 = y;
                    let y1 = if it.body.is_empty() { y + line_h } else { self.blocks(&it.body, cx, (w - indent).max(20.0), y) - self.gap };
                    match (it.task, start) {
                        (Some(done), _) => {
                            let s = (body * 0.95).round();
                            self.decos.push((Deco::Check { x: cx - s - 7.0 * z, y: y0 + (line_h - s) / 2.0, s, done }, None));
                        }
                        (None, Some(n)) => self.marker(&format!("{}.", n.saturating_add(k as u32)), cx - 7.0 * z, y0, body, Paint::Muted),
                        (None, None) => self.marker(["•", "◦", "▪"][(depth - 1) % 3], cx - 9.0 * z, y0, body, Paint::Accent),
                    }
                    y = y1.max(y0 + line_h) + 4.0 * z;
                }
                self.depth -= 1;
                self.end(y - 4.0 * z, 10.0)
            }
            Block::Code { lang, text } if md_assets::MERMAID && lang.eq_ignore_ascii_case("mermaid") && !text.trim().is_empty() => {
                let req = Request::Mermaid { code: text.clone(), dark: self.dark };
                let (img, failed) = asset(&req);
                if failed {
                    // Non disegnabile: nota e sorgente.
                    let msg = match md_assets::get(&req) {
                        Asset::Failed(e) => crate::entity::i18n::fill("Diagramma non disegnabile: {}", &[&e]),
                        _ => String::new(),
                    };
                    let note = vec![Inline { text: msg, ..Inline::default() }];
                    let h = self.text(&note, x, y, w, 12.5 * z, false, Paint::Muted, None);
                    y += h + 4.0 * z;
                    return self.code(lang, text, x, w, y);
                }
                let (pw, ph) = match &img {
                    Some(i) => pic_size(Some(i.size_dip()), None, None, w, w),
                    None => (w, 80.0),
                };
                let alt = tr("Diagramma Mermaid in preparazione…").to_string();
                let mut pics = vec![Pic { req, img, failed, alt, x: 0.0, y: 0.0, w: pw, h: ph }];
                let h = flow(&mut pics, w, true);
                self.push_pics(pics, x, y);
                self.end(y + h, 12.0)
            }
            Block::Code { lang, text } => self.code(lang, text, x, w, y),
            Block::Quote(inner) => {
                let old = self.ink;
                self.ink = Paint::Muted;
                let y1 = self.boxed(inner, None, x, w, y);
                self.ink = old;
                y1
            }
            Block::Alert { kind, body: inner } => self.boxed(inner, Some(*kind), x, w, y),
            Block::Rule => {
                self.decos.push((Deco::Fill { x, y: y + 8.0 * z, w, h: 2.0, c: Paint::Surface(1.0), r: 1.0 }, None));
                self.end(y + 18.0 * z, 0.0)
            }
            Block::Table(t) => self.table(t, node.line, x, w, y),
            Block::Images { items, center } => {
                let mut pics = self.image_pics(items, w);
                let h = flow(&mut pics, w, *center);
                self.push_pics(pics, x, y);
                self.end(y + h, 12.0)
            }
            Block::Details { summary, body: inner, .. } => {
                let idx = self.details;
                self.details += 1;
                let open = self.open.get(idx).copied().unwrap_or(false);
                let tx = x + 18.0 * z;
                self.decos.push((
                    Deco::Glyph { code: glyph::tree_arrow(open), x: tx - 17.0 * z, y, w: 12.0 * z, h: body * 1.33, size: 8.0 * z, c: Paint::Accent },
                    None,
                ));
                let label = if summary.is_empty() { vec![Inline { text: tr("Dettagli").to_string(), ..Inline::default() }] } else { summary.clone() };
                let ink = self.ink;
                let h = self.text(&label, tx, y, w - 18.0 * z, body, false, ink, Some(idx));
                y += h;
                if open {
                    y += 6.0 * z;
                    y = self.blocks(inner, tx, w - 18.0 * z, y) - self.gap;
                } else {
                    self.details += count_details(inner);
                }
                self.end(y, 10.0)
            }
            Block::Footnotes(notes) => {
                y += 8.0 * z;
                self.decos.push((Deco::Fill { x, y, w, h: 1.0, c: Paint::Surface(1.0), r: 0.0 }, None));
                y += 12.0 * z;
                let old = self.scale;
                self.scale = 0.88;
                let size = self.body();
                for f in notes {
                    self.anchors.insert(format!("^{}", f.label.to_lowercase()), y);
                    self.marker(&format!("{}.", f.number), x + 26.0 * z, y, size, Paint::Muted);
                    let y1 = if f.body.is_empty() { y + size * 1.33 } else { self.blocks(&f.body, x + 32.0 * z, w - 32.0 * z, y) - self.gap };
                    y = y1 + 4.0 * z;
                }
                self.scale = old;
                self.end(y, 10.0)
            }
        }
    }

    fn push_pics(&mut self, pics: Vec<Pic>, x: f32, y: f32) {
        for mut p in pics {
            p.x += x;
            p.y += y;
            self.decos.push((Deco::Pic(p), None));
        }
    }

    fn image_pics(&self, items: &[Img], width: f32) -> Vec<Pic> {
        items
            .iter()
            .map(|it| {
                let req = Request::Image { src: it.src.clone(), base: self.base.to_path_buf() };
                let (img, failed) = asset(&req);
                let label_w = self.r.ui_text_width(&it.alt).min(width) + 24.0;
                let (w, h) = if failed { (label_w, PLACEHOLDER_H) } else { pic_size(img.as_ref().map(|i| i.size_dip()), it.width, it.height, label_w, width) };
                Pic { req, img, failed, alt: it.alt.clone(), x: 0.0, y: 0.0, w, h }
            })
            .collect()
    }

    /// Riquadro con sfondo e barra a sinistra: citazione (`kind` = None) o avviso GitHub.
    fn boxed(&mut self, inner: &[Node], kind: Option<AlertKind>, x: f32, w: f32, y: f32) -> f32 {
        let z = self.zoom;
        let body = self.body();
        let pad = 10.0 * z;
        let bar = 4.0 * z;
        let di = self.decos.len();
        let ix = x + bar + 12.0 * z;
        let iw = (w - bar - 24.0 * z).max(20.0);
        let mut cy = y + pad;
        if let Some(k) = kind {
            let (code, label) = match k {
                AlertKind::Note => (glyph::INFO, "Nota"),
                AlertKind::Tip => (glyph::LIGHTBULB, "Suggerimento"),
                AlertKind::Important => (glyph::INFO, "Importante"),
                AlertKind::Warning => (glyph::WARNING, "Avvertenza"),
                AlertKind::Caution => (glyph::ERROR, "Attenzione"),
            };
            let title = tr(label);
            let gw = 14.0 * z;
            let x_title = ix + gw + 6.0 * z;
            if let Some((layout, h)) = self.r.text_layout(&title, UI_FONT, body, true, (iw - gw - 6.0 * z).max(1.0), false, &[]) {
                self.decos.push((Deco::Glyph { code, x: ix, y: cy + (h - gw).max(0.0) / 2.0, w: gw, h: gw, size: 12.0 * z, c: Paint::Alert(k, 1.0) }, None));
                self.decos.push((Deco::Label { layout, x: x_title, y: cy, h, c: Paint::Alert(k, 1.0) }, None));
                cy += h + 4.0 * z;
            }
        }
        let end = if inner.is_empty() { cy } else { self.blocks(inner, ix, iw, cy) - self.gap };
        let h = end + pad - y;
        let (bg, line) = match kind {
            Some(k) => (Paint::Alert(k, 0.08), Paint::Alert(k, 1.0)),
            None => (Paint::Surface(0.28), Paint::Muted),
        };
        self.decos.insert(di, (Deco::Fill { x, y, w, h, c: bg, r: 4.0 }, None));
        self.decos.insert(di + 1, (Deco::Fill { x, y, w: bar, h, c: line, r: 2.0 }, None));
        self.end(y + h, 12.0)
    }

    /// Blocco di codice: riquadro con margini, righe a passo fisso, scorrimento orizzontale.
    fn code(&mut self, lang: &str, text: &str, x: f32, w: f32, y: f32) -> f32 {
        let z = self.zoom;
        let pad = 12.0 * z;
        let lines = code_lines(Lang::from_name(lang), text);
        let cols = lines.iter().map(|l| l.iter().map(|(s, _)| s.chars().map(char_cols).sum::<usize>()).sum::<usize>()).max().unwrap_or(0);
        let text_w = cols as f32 * self.code_adv;
        let content_w = text_w + 2.0 * pad;
        let scrolls = content_w > w + 0.5;
        let inner_h = lines.len() as f32 * self.code_lh;
        let box_h = inner_h + 2.0 * pad + if scrolls { HBAR } else { 0.0 };
        self.decos.push((Deco::Fill { x, y, w, h: box_h, c: Paint::Mantle, r: 6.0 }, None));
        self.decos.push((Deco::Outline { x, y, w, h: box_h, c: Paint::Surface(1.0) }, None));
        let region = scrolls.then(|| self.region(x + 1.0, y + 1.0, w - 2.0, box_h - 2.0 - HBAR, content_w));
        for (k, runs) in lines.into_iter().enumerate() {
            let text: String = runs.iter().map(|(s, _)| s.as_str()).collect();
            let py = y + pad + k as f32 * self.code_lh;
            self.pieces.push(Piece {
                text,
                body: Body::Mono(runs),
                x: x + pad,
                y: py,
                w: text_w,
                h: self.code_lh,
                ink: Paint::Fg,
                join: "\n",
                region,
                code: Vec::new(),
                links: Vec::new(),
                toggle: None,
            });
        }
        self.end(y + box_h, 12.0)
    }

    /// Tabella: colonne dimensionate sul contenuto, intestazione distinta, bordi, a capo nelle
    /// celle, scorrimento orizzontale se neanche le larghezze minime ci stanno.
    fn table(&mut self, t: &Table, line: usize, x: f32, w: f32, y: f32) -> f32 {
        let z = self.zoom;
        let body = self.body();
        let (px, py) = (10.0 * z, 6.0 * z);
        let cols = t.align.len();
        if cols == 0 {
            return y;
        }
        let rows: Vec<(&Vec<Vec<Inline>>, bool)> = std::iter::once((&t.head, true)).chain(t.rows.iter().map(|r| (r, false))).collect();
        // Layout di ogni cella su una riga, per misurare le colonne.
        let mut cells: Vec<Vec<Option<(TextLayout, String, Vec<(u32, u32)>, Vec<(u32, u32, String)>)>>> = Vec::with_capacity(rows.len());
        let mut mins = vec![2.0 * px + 8.0 * z; cols];
        let mut nats = mins.clone();
        for (row, head) in &rows {
            let mut out = Vec::with_capacity(cols);
            for c in 0..cols {
                let cell = row.get(c).map(Vec::as_slice).unwrap_or(&[]);
                let (text, runs, code, links) = flatten(cell);
                let laid = if text.is_empty() { None } else { self.r.text_layout(&text, UI_FONT, body, *head, 100_000.0, true, &runs) };
                if let Some((layout, _)) = &laid {
                    let (mn, nt) = layout.widths();
                    // Una parola lunghissima (URL) non allarga la colonna oltre un limite: va a capo.
                    mins[c] = mins[c].max(mn.min(220.0 * z) + 2.0 * px + 1.0);
                    nats[c] = nats[c].max(nt + 2.0 * px + 1.0);
                }
                out.push(laid.map(|(l, _)| (l, text, code, links)));
            }
            cells.push(out);
        }
        let widths = md_view::table_widths(&mins, &nats, w);
        let total_w: f32 = widths.iter().sum();
        let col_x: Vec<f32> = widths.iter().scan(0.0, |acc, cw| {
            let x0 = *acc;
            *acc += cw;
            Some(x0)
        }).collect();
        let align: Vec<u8> = t.align.iter().map(|a| match a {
            Align::Center => 1,
            Align::Right => 2,
            _ => 0,
        }).collect();
        // Altezze delle righe con le celle a capo alla larghezza della colonna.
        let min_row = body * 1.33 + 2.0 * py;
        let mut heights = Vec::with_capacity(rows.len());
        for row in &cells {
            let mut h = min_row;
            for (c, cell) in row.iter().enumerate() {
                if let Some((layout, ..)) = cell {
                    h = h.max(layout.reflow(widths[c] - 2.0 * px, align[c]) + 2.0 * py);
                }
            }
            heights.push(h);
        }
        let table_h: f32 = heights.iter().sum();
        let scrolls = total_w > w + 0.5;
        let region = scrolls.then(|| self.region(x, y, w, table_h + 1.0, total_w + 1.0));
        // Sfondi: intestazione e righe alterne; poi la griglia.
        let mut ry = y;
        for (k, h) in heights.iter().enumerate() {
            let bg = if k == 0 { Some(Paint::Surface(0.55)) } else if k % 2 == 0 { Some(Paint::Surface(0.16)) } else { None };
            if let Some(c) = bg {
                self.decos.push((Deco::Fill { x, y: ry, w: total_w, h: *h, c, r: 0.0 }, region));
            }
            if k > 0 {
                self.decos.push((Deco::Fill { x, y: ry, w: total_w, h: 1.0, c: Paint::Surface(1.0), r: 0.0 }, region));
            }
            ry += h;
        }
        for cx in col_x.iter().skip(1) {
            self.decos.push((Deco::Fill { x: x + cx, y, w: 1.0, h: table_h, c: Paint::Surface(1.0), r: 0.0 }, region));
        }
        self.decos.push((Deco::Outline { x, y, w: total_w, h: table_h, c: Paint::Surface(1.0) }, region));
        // Celle come pezzi selezionabili (anche vuote, per i tab nel testo copiato).
        let mut ry = y;
        for (k, row) in cells.into_iter().enumerate() {
            if k == 0 {
                self.points.push((line, ry));
            } else if let Some(&l) = t.row_lines.get(k - 1) {
                self.points.push((l, ry));
            }
            for (c, cell) in row.into_iter().enumerate() {
                let (cx, cw) = (x + col_x[c] + px, widths[c] - 2.0 * px);
                let join = if c == 0 { "\n" } else { "\t" };
                let (text, body, code, links) = match cell {
                    Some((layout, text, code, links)) => (text, Body::Text(layout), code, links),
                    None => (String::new(), Body::Mono(Vec::new()), Vec::new(), Vec::new()),
                };
                let h = match &body {
                    Body::Text(l) => l.reflow(cw, align[c]),
                    Body::Mono(_) => body_h(self.body()),
                };
                self.pieces.push(Piece { text, body, x: cx, y: ry + py, w: cw, h, ink: self.ink, join, region, code, links, toggle: None });
            }
            ry += heights[k];
        }
        self.end(y + table_h + if scrolls { HBAR } else { 0.0 }, 12.0)
    }
}

fn body_h(size: f32) -> f32 {
    size * 1.33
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
    Select { x: f32, y: f32, moved: bool, link: Option<String>, toggle: Option<usize> },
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
}

pub struct Preview {
    nodes: Vec<Node>,
    /// Righe del sorgente.
    lines: usize,
    /// Cartella del file (percorsi relativi delle immagini).
    base: PathBuf,
    pieces: Vec<Piece>,
    decos: Vec<(Deco, Option<usize>)>,
    regions: Vec<Region>,
    map: LineMap,
    anchors: HashMap<String, f32>,
    /// Stato aperto/chiuso dei `<details>`.
    open: Vec<bool>,
    /// (larghezza, font monospazio, avanzamento*100, altezza riga*100 del codice, tema scuro,
    /// zoom*100) con cui è stato impaginato.
    key: Option<(i32, String, i32, i32, bool, i32)>,
    /// Generazione dell'impaginazione (cresce a ogni reimpaginazione).
    stamp: u64,
    height: f32,
    pub scroll: f32,
    /// Altezza dell'ultima area disegnata (per pagina su/giù e scrollbar).
    pub view_h: f32,
    /// Area dell'ultimo disegno.
    area: Rect,
    code_adv: f32,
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
            pieces: Vec::new(),
            decos: Vec::new(),
            regions: Vec::new(),
            map: LineMap::default(),
            anchors: HashMap::new(),
            open: parsed.open,
            key: None,
            stamp: 0,
            height: 0.0,
            scroll: 0.0,
            view_h: 0.0,
            area: Rect::new(0.0, 0.0, 0.0, 0.0),
            code_adv: 8.0,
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
        (self.height + 2.0 * PAD - self.view_h).max(0.0)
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

    /// Qualche immagine in caricamento è diventata pronta (o è fallita)? Allora va reimpaginato.
    fn assets_changed(&self) -> bool {
        self.decos.iter().any(|(d, _)| match d {
            Deco::Pic(p) => p.img.is_none() && !p.failed && !matches!(md_assets::get(&p.req), Asset::Loading),
            _ => false,
        })
    }

    fn relayout(&mut self, r: &Renderer, width: f32, dark: bool, zoom: f32) {
        let old_scroll: Vec<f32> = self.regions.iter().map(|g| g.scroll).collect();
        let old_count = self.pieces.len();
        let (code_adv, code_lh) = r.mono_metrics_pt(CODE_PT * zoom);
        let mut lay = Lay {
            r,
            base: &self.base,
            zoom,
            dark,
            code_adv,
            code_lh,
            pieces: Vec::new(),
            decos: Vec::new(),
            regions: Vec::new(),
            points: Vec::new(),
            anchors: HashMap::new(),
            open: &self.open,
            old_scroll: &old_scroll,
            details: 0,
            ink: Paint::Fg,
            scale: 1.0,
            depth: 0,
            gap: 0.0,
        };
        let end = lay.blocks(&self.nodes, 0.0, width, 0.0) - lay.gap;
        let Lay { pieces, decos, regions, points, anchors, .. } = lay;
        self.height = end.max(0.0);
        self.map = LineMap::new(points, self.lines, self.height);
        self.pieces = pieces;
        self.decos = decos;
        self.regions = regions;
        self.anchors = anchors;
        self.code_adv = code_adv;
        self.stamp += 1;
        if self.pieces.len() != old_count {
            self.sel = None;
        }
    }

    /// Origine del contenuto sullo schermo (prima dello scorrimento orizzontale dei riquadri).
    fn origin(&self) -> (f32, f32) {
        (self.area.x + PAD, self.area.y + PAD - self.scroll)
    }

    fn rscroll(&self, region: Option<usize>) -> f32 {
        region.and_then(|r| self.regions.get(r)).map_or(0.0, |g| g.scroll)
    }

    /// Rettangoli (coordinate del documento, scorrimento orizzontale compreso) del tratto
    /// `[s, e)` di un pezzo.
    fn piece_rects(&self, p: &Piece, s: u32, e: u32) -> Vec<(f32, f32, f32, f32)> {
        if e <= s {
            return Vec::new();
        }
        let x = p.x - self.rscroll(p.region);
        match &p.body {
            Body::Text(layout) => range_rects(layout, s, e - s).into_iter().map(|(rx, ry, rw, rh)| (x + rx, p.y + ry, rw, rh)).collect(),
            Body::Mono(_) => {
                let (c0, c1) = (mono_col(&p.text, s), mono_col(&p.text, e));
                vec![(x + c0 as f32 * self.code_adv, p.y, (c1 - c0) as f32 * self.code_adv, p.h)]
            }
        }
    }

    /// Posizione nel testo più vicina al punto (coordinate dello schermo).
    fn hit(&self, sx: f32, sy: f32) -> Option<Pos> {
        let (ox, oy) = self.origin();
        let (dx, dy) = (sx - ox, sy - oy);
        let mut best: Option<(usize, f32, f32)> = None;
        for (i, p) in self.pieces.iter().enumerate() {
            let px = p.x - self.rscroll(p.region);
            let vd = if dy < p.y { p.y - dy } else if dy > p.y + p.h { dy - p.y - p.h } else { 0.0 };
            let hd = if dx < px { px - dx } else if dx > px + p.w { dx - px - p.w } else { 0.0 };
            if best.is_none_or(|(_, bv, bh)| vd < bv - 0.01 || (vd <= bv + 0.01 && hd < bh)) {
                best = Some((i, vd, hd));
            }
        }
        let (i, _, _) = best?;
        let p = &self.pieces[i];
        let len = md_view::utf16_len(&p.text);
        let px = p.x - self.rscroll(p.region);
        let off = if dy < p.y {
            0
        } else if dy > p.y + p.h {
            len
        } else {
            match &p.body {
                Body::Text(layout) => layout.hit(dx - px, dy - p.y),
                Body::Mono(_) => mono_hit(&p.text, (dx - px) / self.code_adv.max(1.0)),
            }
        };
        Some((i, off.min(len)))
    }

    /// Link o `<details>` sotto il punto (solo se il punto è proprio sul testo).
    fn target_at(&self, sx: f32, sy: f32) -> (Option<String>, Option<usize>) {
        let Some((i, off)) = self.hit(sx, sy) else { return (None, None) };
        let p = &self.pieces[i];
        let (ox, oy) = self.origin();
        let (dx, dy) = (sx - ox, sy - oy);
        let px = p.x - self.rscroll(p.region);
        if dx < px || dy < p.y || dy > p.y + p.h {
            return (None, None);
        }
        let on_text = self.piece_rects(p, 0, md_view::utf16_len(&p.text)).iter().any(|&(rx, ry, rw, rh)| dx >= rx && dx <= rx + rw && dy >= ry && dy <= ry + rh);
        if !on_text {
            return (None, None);
        }
        let link = p.links.iter().find(|(s, n, _)| off >= *s && off <= s + n && (off > *s || dx >= px)).map(|(_, _, l)| l.clone());
        // `off` è il bordo più vicino: controlla anche il carattere prima.
        let link = link.or_else(|| p.links.iter().find(|(s, n, _)| off > *s && off <= s + n).map(|(_, _, l)| l.clone()));
        (link, p.toggle)
    }

    /// Riquadro la cui barra orizzontale (sotto il riquadro) sta sotto il punto.
    fn hbar_at(&self, sx: f32, sy: f32) -> Option<usize> {
        if !self.area.contains(sx, sy) || self.over_vbar(sx) {
            return None;
        }
        let (ox, oy) = self.origin();
        let (dx, dy) = (sx - ox, sy - oy);
        self.regions.iter().position(|g| g.max_scroll() > 0.0 && dx >= g.x && dx <= g.x + g.w && dy >= g.y + g.h && dy <= g.y + g.h + HBAR)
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
        if link.is_some() || toggle.is_some() {
            return Some(true);
        }
        let (ox, oy) = self.origin();
        let (dx, dy) = (x - ox, y - oy);
        self.pieces.iter().any(|p| {
            let px = p.x - self.rscroll(p.region);
            dx >= px && dx <= px + p.w.max(4.0) && dy >= p.y && dy <= p.y + p.h
        }).then_some(false)
    }

    fn drag_thumb(&mut self, y: f32, off: f32) {
        let total = self.height + 2.0 * PAD;
        let h = (self.area.h * self.area.h / total.max(1.0)).max(24.0);
        let track = (self.area.h - h).max(1.0);
        self.scroll = ((y - off - self.area.y) / track * self.max_scroll()).clamp(0.0, self.max_scroll());
    }

    /// Pressione del tasto sinistro nell'anteprima.
    pub fn mouse_down(&mut self, x: f32, y: f32, shift: bool) {
        if self.over_vbar(x) {
            let total = self.height + 2.0 * PAD;
            let h = (self.area.h * self.area.h / total.max(1.0)).max(24.0);
            let ty = self.area.y + (self.area.h - h) * self.scroll / self.max_scroll().max(1.0);
            let off = if y >= ty && y <= ty + h { y - ty } else { h / 2.0 };
            self.drag_thumb(y, off);
            self.press = Some(Press::Thumb { off });
            return;
        }
        if let Some(i) = self.hbar_at(x, y) {
            let (ox, _) = self.origin();
            let g = &mut self.regions[i];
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
        if let Some(p) = self.hit(x, y) {
            self.sel = match (shift, self.sel) {
                (true, Some((a, _))) => Some((a, p)),
                _ => Some((p, p)),
            };
        }
        self.press = Some(Press::Select { x, y, moved: false, link, toggle });
    }

    /// Mouse trascinato: estende la selezione (scorrendo se si esce dall'area) o il pollice.
    pub fn mouse_drag(&mut self, x: f32, y: f32) {
        match self.press.clone() {
            Some(Press::Thumb { off }) => self.drag_thumb(y, off),
            Some(Press::HThumb { region, off }) => {
                let (ox, _) = self.origin();
                if let Some(g) = self.regions.get_mut(region) {
                    g.scroll = g.scroll_for_thumb(x - ox - g.x - off);
                }
            }
            Some(Press::Select { x: x0, y: y0, moved, link, toggle }) => {
                let moved = moved || (x - x0).abs() + (y - y0).abs() > 4.0;
                self.press = Some(Press::Select { x: x0, y: y0, moved, link, toggle });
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
        let Some(Press::Select { moved: false, link, toggle, .. }) = press else { return None };
        if let Some(l) = link {
            return self.follow(&l);
        }
        if let Some(i) = toggle
            && let Some(o) = self.open.get_mut(i)
        {
            *o = !*o;
            self.key = None;
        }
        None
    }

    /// Segue un link: ancora interna (scorre lì) o URL esterno (restituito).
    fn follow(&mut self, link: &str) -> Option<Follow> {
        let key = link.strip_prefix('#').map(|a| a.to_lowercase()).or_else(|| link.starts_with('^').then(|| link.to_lowercase()));
        if let Some(k) = key {
            if let Some(&y) = self.anchors.get(&k).or_else(|| self.anchors.get(&markdown::slug(&k))) {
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
            let (s, e) = md_view::word_at(&self.pieces[i].text, off);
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
        if let Some(last) = self.pieces.len().checked_sub(1) {
            self.sel = Some(((0, 0), (last, md_view::utf16_len(&self.pieces[last].text))));
        }
    }

    /// Testo selezionato (celle separate da tab, righe e blocchi da a capo).
    pub fn selected_text(&self) -> String {
        let Some((a, b)) = self.sel else { return String::new() };
        let texts: Vec<&str> = self.pieces.iter().map(|p| p.text.as_str()).collect();
        let joins: Vec<&str> = self.pieces.iter().map(|p| p.join).collect();
        md_view::selection_text(&texts, &joins, a, b)
    }

    /// Rotella: verticale, oppure orizzontale (Shift) dentro una tabella o un codice largo.
    pub fn wheel(&mut self, x: f32, y: f32, delta: i32, horizontal: bool) {
        let step = -(delta as f32) / 120.0 * 60.0;
        if horizontal {
            let (ox, oy) = self.origin();
            let (dx, dy) = (x - ox, y - oy);
            if let Some(g) = self.regions.iter_mut().find(|g| dx >= g.x && dx <= g.x + g.w && dy >= g.y && dy <= g.y + g.h + HBAR) {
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
        let texts: Vec<&str> = self.pieces.iter().map(|p| p.text.as_str()).collect();
        let hits = searcher.map_or_else(Vec::new, |s| md_view::find_all(&texts, s));
        let top = self.scroll - PAD;
        let cur = hits.iter().position(|h| self.pieces[h.0].y >= top).unwrap_or(0);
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
        let texts: Vec<&str> = self.pieces.iter().map(|p| p.text.as_str()).collect();
        let hits = f.searcher.as_ref().map_or_else(Vec::new, |s| md_view::find_all(&texts, s));
        let cur = f.cur.min(hits.len().saturating_sub(1));
        self.find = Some(Find { query: f.query.clone(), generation: f.generation, searcher: f.searcher.clone(), hits, cur, stamp });
    }

    /// Porta in vista l'occorrenza corrente (anche dentro un riquadro che scorre).
    fn reveal_current(&mut self) {
        let Some(&(i, s, n)) = self.find.as_ref().and_then(|f| f.hits.get(f.cur)) else { return };
        let Some(p) = self.pieces.get(i) else { return };
        let rects = self.piece_rects(p, s, s + n);
        let (rx, ry, rw, rh) = rects.first().copied().unwrap_or((p.x, p.y, 0.0, p.h));
        if let Some(g) = p.region.and_then(|r| self.regions.get_mut(r)) {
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
        let code_pt = CODE_PT * zoom;
        let (code_adv, code_lh) = d.r.mono_metrics_pt(code_pt);
        let key = (width as i32, d.r.font_family().to_string(), (code_adv * 100.0) as i32, (code_lh * 100.0) as i32, dark, (zoom * 100.0) as i32);
        if self.key.as_ref() != Some(&key) || self.assets_changed() {
            self.relayout(d.r, width, dark, zoom);
            self.key = Some(key);
        }
        self.refresh_find();
        self.scroll = self.scroll.min(self.max_scroll());
        d.push_clip(area.x, area.y, area.w, area.h);
        d.fill(area.x, area.y, area.w, area.h, hex(t.bg));
        let (ox, oy) = self.origin();
        if self.nodes.is_empty() {
            d.ui_text("(documento vuoto)", ox, oy, width, 20.0, hex(t.muted));
        }
        // Parte visibile del documento.
        let (v0, v1) = (self.scroll - PAD - 4.0, self.scroll - PAD + area.h + 4.0);
        let visible = |y: f32, h: f32| y + h >= v0 && y <= v1;
        let mut clip: Option<usize> = None;
        let regions = &self.regions;
        let set_clip = |d: &mut Draw, clip: &mut Option<usize>, want: Option<usize>| {
            if *clip != want {
                if clip.is_some() {
                    d.pop_clip();
                }
                if let Some(g) = want.and_then(|r| regions.get(r)) {
                    d.push_clip(ox + g.x, oy + g.y, g.w, g.h);
                }
                *clip = want;
            }
        };
        let rs = |r: Option<usize>| r.and_then(|r| regions.get(r)).map_or(0.0, |g| g.scroll);

        // 1. Decorazioni.
        for (deco, region) in &self.decos {
            let (y, h) = deco.span();
            if !visible(y, h) {
                continue;
            }
            set_clip(d, &mut clip, *region);
            let bx = ox - rs(*region);
            match deco {
                Deco::Fill { x, y, w, h, c, r } => {
                    if *r > 0.0 {
                        d.fill_round(bx + x, oy + y, *w, *h, *r, paint(*c, t));
                    } else {
                        d.fill(bx + x, oy + y, *w, *h, paint(*c, t));
                    }
                }
                Deco::Outline { x, y, w, h, c } => d.outline(bx + x, oy + y, *w, *h, paint(*c, t), 1.0),
                Deco::Label { layout, x, y, c, .. } => d.layout(layout, bx + x, oy + y, paint(*c, t)),
                Deco::Glyph { code, x, y, w, h, size, c } => d.glyph(*code, bx + x, oy + y, *w, *h, *size, paint(*c, t)),
                Deco::Check { x, y, s, done } => {
                    let (cx, cy) = (bx + x, oy + y);
                    if *done {
                        d.fill_round(cx, cy, *s, *s, 3.0, hex(t.accent));
                        let pts = [(cx + s * 0.22, cy + s * 0.52), (cx + s * 0.42, cy + s * 0.72), (cx + s * 0.78, cy + s * 0.3)];
                        d.polyline(&pts, hex(t.bg), Some(2.0));
                    } else {
                        d.fill_round(cx, cy, *s, *s, 3.0, hex(t.bg));
                        d.outline(cx, cy, *s, *s, hex(t.muted), 1.2);
                    }
                }
                Deco::Pic(p) => {
                    let (px, py) = (bx + p.x, oy + p.y);
                    match &p.img {
                        Some(img) => d.image(img, px, py, p.w, p.h, 1.0),
                        None => {
                            d.fill_round(px, py, p.w, p.h, 4.0, hex(t.surface).with_alpha(if p.failed { 0.5 } else { 0.8 }));
                            if p.failed {
                                d.outline(px, py, p.w, p.h, hex(t.muted).with_alpha(0.5), 1.0);
                            }
                            let label = if p.alt.is_empty() { "immagine" } else { p.alt.as_str() };
                            d.push_clip(px, py, p.w, p.h);
                            d.ui_text(label, px + 12.0, py + (p.h - 16.0).max(0.0) / 2.0, (p.w - 16.0).max(1.0), 18.0, hex(t.muted));
                            d.pop_clip();
                        }
                    }
                }
            }
        }
        // 2. Sfondi del testo: codice in linea, occorrenze della ricerca, selezione.
        for p in &self.pieces {
            if !visible(p.y, p.h) || p.code.is_empty() {
                continue;
            }
            set_clip(d, &mut clip, p.region);
            for &(s, n) in &p.code {
                for (rx, ry, rw, rh) in self.piece_rects(p, s, s + n) {
                    d.fill_round(ox + rx - 2.0, oy + ry, rw + 4.0, rh, 3.0, hex(t.surface));
                }
            }
        }
        if let Some(f) = &self.find {
            for (k, &(i, s, n)) in f.hits.iter().enumerate() {
                let Some(p) = self.pieces.get(i) else { continue };
                if !visible(p.y, p.h) {
                    continue;
                }
                set_clip(d, &mut clip, p.region);
                let current = k == f.cur;
                for (rx, ry, rw, rh) in self.piece_rects(p, s, s + n) {
                    d.fill(ox + rx, oy + ry, rw, rh, hex(t.warn).with_alpha(if current { 0.55 } else { 0.25 }));
                    if current {
                        d.outline(ox + rx, oy + ry, rw, rh, hex(t.warn), 1.0);
                    }
                }
            }
        }
        if let Some((a, b)) = self.sel.filter(|(a, b)| a != b) {
            let (a, b) = if a <= b { (a, b) } else { (b, a) };
            for i in a.0..=b.0.min(self.pieces.len().saturating_sub(1)) {
                let p = &self.pieces[i];
                if !visible(p.y, p.h) {
                    continue;
                }
                let s = if i == a.0 { a.1 } else { 0 };
                let e = if i == b.0 { b.1 } else { md_view::utf16_len(&p.text) };
                set_clip(d, &mut clip, p.region);
                for (rx, ry, rw, rh) in self.piece_rects(p, s, e) {
                    d.fill(ox + rx, oy + ry, rw, rh, hex(t.accent).with_alpha(if focused { 0.32 } else { 0.18 }));
                }
            }
        }
        // 3. Testo.
        let code_pt = CODE_PT * zoom;
        for p in &self.pieces {
            if !visible(p.y, p.h) {
                continue;
            }
            set_clip(d, &mut clip, p.region);
            let x = ox + p.x - rs(p.region);
            let y = oy + p.y;
            match &p.body {
                Body::Text(layout) => d.layout(layout, x, y, paint(p.ink, t)),
                Body::Mono(runs) => {
                    let mut col = 0usize;
                    for (s, tok) in runs {
                        let cols: usize = s.chars().map(char_cols).sum();
                        if !s.trim().is_empty() {
                            let (bold, italic) = syntax::style(*tok);
                            let rx = x + col as f32 * code_adv;
                            d.text_pt(s, rx, y, ((cols + 2) as f32) * code_adv, code_lh, hex(syntax::palette_color(&et.syntax, t.fg, *tok)), code_pt, bold, italic);
                        }
                        col += cols;
                    }
                }
            }
        }
        set_clip(d, &mut clip, None);
        // Barre orizzontali dei riquadri che scorrono.
        for g in &self.regions {
            if g.max_scroll() <= 0.0 || !visible(g.y, g.h + HBAR) {
                continue;
            }
            let hot = matches!(self.press, Some(Press::HThumb { region, .. }) if self.regions.get(region).is_some_and(|r| std::ptr::eq(r, g)));
            d.fill_round(ox + g.x + g.thumb_x(), oy + g.y + g.h + 3.0, g.thumb_w(), 4.0, 2.0, hex(t.muted).with_alpha(if hot { 0.7 } else { 0.45 }));
        }
        // Barra di scorrimento verticale sottile.
        let total = self.height + 2.0 * PAD;
        if total > area.h {
            let h = (area.h * area.h / total).max(24.0);
            let ty = area.y + (area.h - h) * self.scroll / self.max_scroll().max(1.0);
            let hot = matches!(self.press, Some(Press::Thumb { .. }));
            d.fill(area.x + area.w - 6.0, ty, 4.0, h, hex(t.muted).with_alpha(if hot { 0.6 } else { 0.35 }));
        }
        d.pop_clip();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn region_thumb_maps_to_scroll() {
        let g = Region { x: 0.0, y: 0.0, w: 200.0, h: 50.0, content_w: 400.0, scroll: 0.0 };
        assert_eq!(g.max_scroll(), 200.0);
        assert_eq!(g.thumb_w(), 100.0);
        assert_eq!(g.thumb_x(), 0.0);
        assert_eq!(g.scroll_for_thumb(50.0), 100.0, "metà corsa");
        assert_eq!(g.scroll_for_thumb(500.0), 200.0, "fine corsa");
        assert_eq!(g.scroll_for_thumb(-5.0), 0.0);
        let g = Region { scroll: 200.0, ..g };
        assert_eq!(g.thumb_x(), 100.0);
    }

    #[test]
    fn picture_sizes_keep_ratio_and_fit() {
        assert_eq!(pic_size(Some((200.0, 100.0)), None, None, 50.0, 900.0), (200.0, 100.0));
        assert_eq!(pic_size(Some((200.0, 100.0)), Some(100.0), None, 50.0, 900.0), (100.0, 50.0));
        assert_eq!(pic_size(Some((200.0, 100.0)), None, None, 50.0, 100.0), (100.0, 50.0), "ridotta alla larghezza");
        assert_eq!(pic_size(None, Some(680.0), None, 50.0, 900.0), (680.0, PLACEHOLDER_H), "segnaposto");
        assert_eq!(pic_size(None, None, None, 50.0, 900.0), (50.0, PLACEHOLDER_H));
    }

    #[test]
    fn pictures_flow_in_rows() {
        let pic = |w: f32, h: f32| Pic { req: Request::Mermaid { code: String::new(), dark: true }, img: None, failed: false, alt: String::new(), x: 0.0, y: 0.0, w, h };
        let mut pics = vec![pic(60.0, 20.0), pic(60.0, 20.0), pic(60.0, 30.0)];
        let h = flow(&mut pics, 130.0, false);
        assert_eq!((pics[1].x, pics[1].y), (64.0, 0.0));
        assert_eq!((pics[2].x, pics[2].y), (0.0, 24.0), "a capo");
        assert_eq!(h, 54.0);
        let mut one = vec![pic(100.0, 10.0)];
        flow(&mut one, 300.0, true);
        assert_eq!(one[0].x, 100.0, "centrata");
    }

    #[test]
    fn flatten_offsets_are_utf16_and_links_merge() {
        let (text, runs, code, links) = flatten(&markdown::inline("è **b** `c` [**d**e](#x) ~~s~~"));
        assert_eq!(text, "è b c de s");
        assert_eq!(runs[0], TextRun { start: 2, len: 1, bold: true, ..Default::default() });
        assert_eq!(code, vec![(4, 1)]);
        assert_eq!(links, vec![(6, 2, "#x".to_string())], "tratti dello stesso link uniti");
        assert!(runs.last().unwrap().strike);
    }

    #[test]
    fn code_blocks_are_highlighted_and_tabs_expanded() {
        let lines = code_lines(Lang::Rust, "fn x() {\n\tlet a = 1; /* c\n*/ }");
        assert_eq!(lines.len(), 3);
        assert!(lines[0].contains(&("fn".to_string(), Tok::Keyword)));
        assert_eq!(lines[1][0], ("    ".to_string(), Tok::Text));
        assert_eq!(lines[2][0], ("*/".to_string(), Tok::Comment), "stato del commento portato alla riga dopo");
    }

    #[test]
    fn mono_columns_and_hits() {
        // "a界b": il carattere largo occupa due colonne.
        assert_eq!(mono_col("a界b", 0), 0);
        assert_eq!(mono_col("a界b", 2), 3);
        assert_eq!(mono_hit("a界b", 0.4), 0);
        assert_eq!(mono_hit("a界b", 1.2), 1);
        assert_eq!(mono_hit("a界b", 2.2), 2);
        assert_eq!(mono_hit("a界b", 9.0), 3);
    }

    #[test]
    fn details_are_counted_in_layout_order() {
        let nodes = markdown::parse("<details open><summary>A</summary>\n\n<details><summary>B</summary>x</details>\n</details>\n\n- <details><summary>C</summary>y</details>");
        let mut open = Vec::new();
        details_open(&nodes, &mut open);
        assert_eq!(open.len(), 3, "{nodes:?}");
        assert_eq!(open[0], true);
        assert_eq!(count_details(&nodes), 3);
    }
}
