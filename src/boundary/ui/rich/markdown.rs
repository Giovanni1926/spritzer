//! Impaginazione del Markdown ([`markdown::parse`]) in un [`Doc`]. I blocchi di codice usano lo
//! stesso evidenziatore dell'editor (linguaggio dall'etichetta dopo ```).
//!
//! Tabelle e blocchi di codice più larghi della colonna scorrono in orizzontale dentro il loro
//! riquadro. Immagini (nell'anteprima anche remote, in una conversazione solo quelle sul disco) e
//! diagrammi ```mermaid si preparano in background ([`md_assets`]): finché non sono pronti si vede un
//! segnaposto, poi si reimpagina. Se non si possono mostrare restano il testo alternativo
//! (immagini) o il sorgente (diagrammi).

use super::{Body, Deco, Doc, HBAR, InlineCode, PLACEHOLDER_H, Paint, Pic, Piece, Region, UI_FONT, code_lines, flatten};
use crate::boundary::platform::gfx::{Renderer, TextLayout};
use crate::boundary::system::md_assets::{self, Request, State as Asset};
use crate::entity::geom::{Raster, Rect};
use crate::entity::i18n::tr;
use crate::entity::style::{RADIUS_CONTROL, glyph};
use crate::entity::text::buffer::char_cols;
use crate::entity::text::markdown::{AlertKind, Align, Block, Img, Inline, Node, Table};
use crate::entity::text::md_view;
use crate::entity::text::syntax::Lang;
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

/// Spazio fra immagini affiancate.
const PIC_GAP: f32 = 4.0;

/// Aspetto di un documento, a zoom 1.
#[derive(Clone, Copy, Debug)]
pub struct Style {
    /// Anteprima dell'editor: immagini e diagrammi, griglia nelle tabelle, bordo attorno al codice,
    /// `<details>` che si aprono con un click. Altrimenti messaggio di una conversazione.
    preview: bool,
    /// Diagrammi, immagini e `<details>` che si aprono. Senza, si legge tutto il testo e non si
    /// carica niente (la scheda che chiede di approvare un piano).
    live: bool,
    /// Tema scuro (per i diagrammi).
    dark: bool,
    pub body: f32,
    /// Interlinea rispetto al corpo.
    pub line: f32,
    /// L'interlinea vale per ogni riga (altrimenti è quella naturale del font).
    fixed_line: bool,
    heads: [f32; 6],
    head_gap: f32,
    /// Spazio dopo un paragrafo.
    pub gap: f32,
    /// Corpo del codice in punti e altezza delle sue righe (`None` = naturale).
    pub code_pt: f32,
    pub code_line: Option<f32>,
    code_pad_y: f32,
}

impl Style {
    pub fn preview(dark: bool) -> Self {
        Self {
            preview: true,
            live: true,
            dark,
            body: 14.5,
            line: 1.33,
            fixed_line: false,
            heads: [26.0, 21.0, 18.0, 16.0, 14.5, 13.5],
            head_gap: 8.0,
            gap: 10.0,
            // 9,75 pt ≈ 13 DIP, poco meno del corpo dell'anteprima.
            code_pt: 9.75,
            code_line: None,
            code_pad_y: 12.0,
        }
    }

    /// Messaggi di una conversazione: più fitti, senza niente che si scarica da solo.
    pub fn message() -> Self {
        Self {
            preview: false,
            live: false,
            dark: false,
            body: 13.0,
            line: 20.0 / 13.0,
            fixed_line: true,
            heads: [18.0, 16.0, 14.5, 13.0, 13.0, 13.0],
            head_gap: 6.0,
            gap: 8.0,
            code_pt: 9.0,
            code_line: Some(18.0),
            code_pad_y: 8.0,
        }
    }

    /// Messaggi nel registro: con diagrammi, immagini sul disco e sezioni da aprire.
    pub fn drawn(dark: bool) -> Self {
        Self { live: true, dark, ..Self::message() }
    }
}

/// Altezza massima di un'immagine in una conversazione, a zoom 1: per i dettagli c'è il visore.
const MESSAGE_PIC_H: f32 = 420.0;

/// L'immagine da mostrare in una conversazione: solo dal disco, perché l'indirizzo lo sceglie
/// l'agente. `None` se resta un link (remota, o non si può leggere).
pub fn shown_image(img: &Img, base: &Path) -> Option<Request> {
    let req = md_assets::on_disk(&img.src, base)?;
    (!matches!(md_assets::get(&req), Asset::Failed(_))).then_some(req)
}

/// Dove e come va impaginato un testo Markdown dentro un documento.
pub struct Place<'a> {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub zoom: f32,
    pub ink: Paint,
    /// Cartella del file (percorsi relativi delle immagini).
    pub base: &'a Path,
    /// `<details>` aperti, nell'ordine dell'impaginazione.
    pub open: &'a [bool],
    /// Scorrimento dei riquadri nell'impaginazione precedente.
    pub scroll: &'a [f32],
    /// Dalla riga `hold` del sorgente in poi niente diagrammi né immagini: il testo sta ancora
    /// arrivando e il blocco può essere a metà.
    pub hold: usize,
}

impl Doc {
    /// Aggiunge al documento il Markdown `nodes`; restituisce la y a cui finisce. Il documento va
    /// creato con il corpo del codice di `style` allo stesso zoom.
    pub fn markdown(&mut self, r: &Renderer, nodes: &[Node], style: &Style, at: Place) -> f32 {
        self.inline_code = if style.preview {
            InlineCode { fill: Paint::Surface(1.0), inset: 0.0 }
        } else {
            InlineCode { fill: Paint::Hover, inset: 1.5 * at.zoom }
        };
        let mut lay = Lay {
            r,
            base: at.base,
            zoom: at.zoom,
            style,
            code_adv: self.code_adv,
            code_lh: style.code_line.map_or(self.code_h, |h| h * at.zoom),
            pieces: std::mem::take(&mut self.pieces),
            decos: std::mem::take(&mut self.decos),
            regions: std::mem::take(&mut self.regions),
            points: std::mem::take(&mut self.points),
            anchors: std::mem::take(&mut self.anchors),
            codes: std::mem::take(&mut self.codes),
            hold: at.hold,
            open: at.open,
            old_scroll: at.scroll,
            details: 0,
            ink: at.ink,
            scale: 1.0,
            depth: 0,
            gap: 0.0,
        };
        let end = lay.blocks(nodes, at.x, at.w, at.y) - lay.gap;
        let Lay { pieces, decos, regions, points, anchors, codes, .. } = lay;
        (self.pieces, self.decos, self.regions, self.points, self.anchors, self.codes) = (pieces, decos, regions, points, anchors, codes);
        end
    }
}

/// `<details>` contenuti (anche annidati), nell'ordine in cui li incontra l'impaginazione.
pub fn details_open(nodes: &[Node], out: &mut Vec<bool>) {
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

/// Impaginazione in corso.
struct Lay<'a> {
    r: &'a Renderer,
    base: &'a Path,
    zoom: f32,
    style: &'a Style,
    code_adv: f32,
    /// Altezza delle righe di codice.
    code_lh: f32,
    pieces: Vec<Piece>,
    decos: Vec<(Deco, Option<usize>)>,
    regions: Vec<Region>,
    /// (riga del sorgente, y) per lo scorrimento sincronizzato.
    points: Vec<(usize, f32)>,
    /// Ancore dei titoli (`titolo`) e delle note (`^etichetta`), minuscole → y.
    anchors: HashMap<String, f32>,
    codes: Vec<(Rect, String)>,
    hold: usize,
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
        self.style.body * self.zoom * self.scale
    }

    /// Altezza di una riga di testo di corpo `size`.
    fn line(&self, size: f32) -> f32 {
        size * self.style.line
    }

    /// Mette l'interlinea dello stile su un testo appena impaginato; restituisce la sua altezza.
    fn lead(&self, layout: &TextLayout, h: f32, size: f32) -> f32 {
        if self.style.fixed_line { layout.line_spacing(self.line(size)) } else { h }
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
        let line_h = self.line(size);
        if text.is_empty() {
            return line_h;
        }
        let Some((layout, h)) = self.r.text_layout(&text, UI_FONT, size, bold, w.max(1.0), true, &runs) else { return line_h };
        let h = self.lead(&layout, h, size);
        self.pieces.push(Piece { text, body: Body::Text(layout), x, y, w, h, ink, join: "\n", region: None, code, links, toggle });
        h
    }

    /// Etichetta non selezionabile allineata a destra in `right`.
    fn marker(&mut self, label: &str, right: f32, y: f32, size: f32, c: Paint) {
        if let Some((layout, h)) = self.r.text_layout(label, UI_FONT, size, false, 400.0, false, &[]) {
            let h = self.lead(&layout, h, size);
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
                let size = self.style.heads[lv - 1] * z;
                let rule = self.style.preview && lv <= 2;
                self.anchors.insert(anchor.to_lowercase(), y);
                let h = self.text(content, x, y, w, size, true, if lv <= 2 || !self.style.preview { Paint::Fg } else { Paint::Accent }, None);
                y += h;
                if rule {
                    self.decos.push((Deco::Fill { x, y: y + 5.0 * z, w, h: 1.0, c: Paint::Surface(1.0), r: 0.0 }, None));
                    y += 6.0 * z;
                }
                self.end(y, if rule { 12.0 } else { self.style.head_gap })
            }
            Block::Paragraph(inl) => {
                let h = self.text(inl, x, y, w, body, false, self.ink, None);
                self.end(y + h, self.style.gap)
            }
            Block::List { start, items } => {
                let indent = 26.0 * z;
                self.depth += 1;
                let depth = self.depth;
                let line_h = self.line(body);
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
                self.end(y - 4.0 * z, self.style.gap)
            }
            Block::Code { lang, text } if md_assets::MERMAID && self.style.live && node.line < self.hold && lang.eq_ignore_ascii_case("mermaid") && !text.trim().is_empty() => {
                let req = Request::Mermaid { code: text.clone(), dark: self.style.dark };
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
                    Some(i) => self.fit_h(pic_size(Some(i.size_dip()), None, None, w, w)),
                    None => (w, 80.0),
                };
                let alt = tr("Diagramma Mermaid in preparazione…").to_string();
                let mut pics = vec![Pic { req, img, failed, alt, link: None, x: 0.0, y: 0.0, w: pw, h: ph }];
                let h = flow(&mut pics, w, true);
                self.codes.push((Rect::new(x, y, w, h), text.clone()));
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
            // In una conversazione niente immagini scaricate da sole: l'indirizzo lo sceglie
            // l'agente. Resta un link.
            Block::Images { items, .. } if !self.style.preview => {
                let link = |i: &Img| Inline { text: if i.alt.is_empty() { i.src.clone() } else { i.alt.clone() }, link: Some(i.src.clone()), ..Inline::default() };
                let draw = self.style.live && node.line < self.hold;
                let (pics, links): (Vec<&Img>, Vec<&Img>) = items.iter().partition(|i| draw && shown_image(i, self.base).is_some());
                if !pics.is_empty() {
                    let pics: Vec<Img> = pics.into_iter().cloned().collect();
                    let mut pics = self.image_pics(&pics, w);
                    let h = flow(&mut pics, w, false);
                    self.push_pics(pics, x, y);
                    y = self.end(y + h, self.style.gap);
                    if links.is_empty() {
                        return y;
                    }
                }
                let mut inl: Vec<Inline> = Vec::new();
                for i in links {
                    if !inl.is_empty() {
                        inl.push(Inline { text: " ".into(), ..Inline::default() });
                    }
                    inl.push(link(i));
                }
                let h = self.text(&inl, x, y, w, body, false, self.ink, None);
                self.end(y + h, self.style.gap)
            }
            Block::Images { items, center } => {
                let mut pics = self.image_pics(items, w);
                let h = flow(&mut pics, w, *center);
                self.push_pics(pics, x, y);
                self.end(y + h, 12.0)
            }
            Block::Details { summary, body: inner, .. } => {
                let idx = self.details;
                self.details += 1;
                let open = self.open.get(idx).copied().unwrap_or(!self.style.live);
                let tx = x + 18.0 * z;
                self.decos.push((
                    Deco::Glyph { code: glyph::tree_arrow(open), x: tx - 17.0 * z, y, w: 12.0 * z, h: self.line(body), size: 8.0 * z, c: Paint::Accent },
                    None,
                ));
                let label = if summary.is_empty() { vec![Inline { text: tr("Dettagli").to_string(), ..Inline::default() }] } else { summary.clone() };
                let ink = self.ink;
                let h = self.text(&label, tx, y, w - 18.0 * z, body, false, ink, self.style.live.then_some(idx));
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
                    let y1 = if f.body.is_empty() { y + self.line(size) } else { self.blocks(&f.body, x + 32.0 * z, w - 32.0 * z, y) - self.gap };
                    y = y1 + 4.0 * z;
                }
                self.scale = old;
                self.end(y, 10.0)
            }
        }
    }

    /// In una conversazione un'immagine alta si rimpicciolisce: il resto si guarda nel visore.
    fn fit_h(&self, (w, h): (f32, f32)) -> (f32, f32) {
        let max = MESSAGE_PIC_H * self.zoom;
        if self.style.preview || h <= max { (w, h) } else { (w * max / h, max) }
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
                let (w, h) = if failed { (label_w, PLACEHOLDER_H) } else { self.fit_h(pic_size(img.as_ref().map(|i| i.size_dip()), it.width, it.height, label_w, width)) };
                Pic { req, img, failed, alt: it.alt.clone(), link: it.link.clone(), x: 0.0, y: 0.0, w, h }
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
        let (pad, pad_y) = (12.0 * z, self.style.code_pad_y * z);
        let lines = code_lines(Lang::from_name(lang), text);
        let cols = lines.iter().map(|l| l.iter().map(|(s, _)| s.chars().map(char_cols).sum::<usize>()).sum::<usize>()).max().unwrap_or(0);
        let text_w = cols as f32 * self.code_adv;
        let content_w = text_w + 2.0 * pad;
        let scrolls = content_w > w + 0.5;
        let inner_h = lines.len() as f32 * self.code_lh;
        let box_h = inner_h + 2.0 * pad_y + if scrolls { HBAR } else { 0.0 };
        if self.style.preview {
            self.decos.push((Deco::Fill { x, y, w, h: box_h, c: Paint::Mantle, r: 6.0 }, None));
            self.decos.push((Deco::Outline { x, y, w, h: box_h, c: Paint::Surface(1.0), r: 0.0 }, None));
        } else {
            self.decos.push((Deco::Fill { x, y, w, h: box_h, c: Paint::Hover, r: RADIUS_CONTROL }, None));
        }
        self.codes.push((Rect::new(x, y, w, box_h), text.to_string()));
        let region = scrolls.then(|| self.region(x + 1.0, y + 1.0, w - 2.0, box_h - 2.0 - HBAR, content_w));
        for (k, runs) in lines.into_iter().enumerate() {
            let text: String = runs.iter().map(|(s, _)| s.as_str()).collect();
            let py = y + pad_y + k as f32 * self.code_lh;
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
        let grid = self.style.preview;
        // Margini delle celle: a sinistra, a destra, sopra e sotto.
        let (pl, pr, py) = if grid { (10.0 * z, 10.0 * z, 6.0 * z) } else { (0.0, 20.0 * z, 4.0 * z) };
        let px = pl + pr;
        let cols = t.align.len();
        if cols == 0 {
            return y;
        }
        let rows: Vec<(&Vec<Vec<Inline>>, bool)> = std::iter::once((&t.head, true)).chain(t.rows.iter().map(|r| (r, false))).collect();
        // Layout di ogni cella su una riga, per misurare le colonne.
        let mut cells: Vec<Vec<Option<(TextLayout, String, Vec<(u32, u32)>, Vec<(u32, u32, String)>)>>> = Vec::with_capacity(rows.len());
        let mut mins = vec![px + 8.0 * z; cols];
        let mut nats = mins.clone();
        for (row, head) in &rows {
            let mut out = Vec::with_capacity(cols);
            for c in 0..cols {
                let cell = row.get(c).map(Vec::as_slice).unwrap_or(&[]);
                let (text, runs, code, links) = flatten(cell);
                let laid = if text.is_empty() { None } else { self.r.text_layout(&text, UI_FONT, body, *head, 100_000.0, true, &runs) };
                if let Some((layout, h)) = &laid {
                    self.lead(layout, *h, body);
                    let (mn, nt) = layout.widths();
                    // Una parola lunghissima (URL) non allarga la colonna oltre un limite: va a capo.
                    mins[c] = mins[c].max(mn.min(220.0 * z) + px + 1.0);
                    nats[c] = nats[c].max(nt + px + 1.0);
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
        let min_row = self.line(body) + 2.0 * py;
        let mut heights = Vec::with_capacity(rows.len());
        for row in &cells {
            let mut h = min_row;
            for (c, cell) in row.iter().enumerate() {
                if let Some((layout, ..)) = cell {
                    h = h.max(layout.reflow(widths[c] - px, align[c]) + 2.0 * py);
                }
            }
            heights.push(h);
        }
        let table_h: f32 = heights.iter().sum();
        let scrolls = total_w > w + 0.5;
        let region = scrolls.then(|| self.region(x, y, w, table_h + 1.0, total_w + 1.0));
        if grid {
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
            self.decos.push((Deco::Outline { x, y, w: total_w, h: table_h, c: Paint::Surface(1.0), r: 0.0 }, region));
        } else {
            // Solo una riga sotto ogni riga.
            let mut ry = y;
            for h in &heights {
                ry += h;
                self.decos.push((Deco::Fill { x, y: ry - 1.0, w: total_w, h: 1.0, c: Paint::Border, r: 0.0 }, region));
            }
        }
        // Celle come pezzi selezionabili (anche vuote, per i tab nel testo copiato).
        let mut ry = y;
        for (k, row) in cells.into_iter().enumerate() {
            if k == 0 {
                self.points.push((line, ry));
            } else if let Some(&l) = t.row_lines.get(k - 1) {
                self.points.push((l, ry));
            }
            for (c, cell) in row.into_iter().enumerate() {
                let (cx, cw) = (x + col_x[c] + pl, widths[c] - px);
                let join = if c == 0 { "\n" } else { "\t" };
                let (text, body, code, links) = match cell {
                    Some((layout, text, code, links)) => (text, Body::Text(layout), code, links),
                    None => (String::new(), Body::Mono(Vec::new()), Vec::new(), Vec::new()),
                };
                let h = match &body {
                    Body::Text(l) => l.reflow(cw, align[c]),
                    Body::Mono(_) => self.line(self.body()),
                };
                self.pieces.push(Piece { text, body, x: cx, y: ry + py, w: cw, h, ink: self.ink, join, region, code, links, toggle: None });
            }
            ry += heights[k];
        }
        self.end(y + table_h + if scrolls { HBAR } else { 0.0 }, 12.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::text::markdown;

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
        let pic = |w: f32, h: f32| Pic { req: Request::Mermaid { code: String::new(), dark: true }, img: None, failed: false, alt: String::new(), link: None, x: 0.0, y: 0.0, w, h };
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
    fn details_are_counted_in_layout_order() {
        let nodes = markdown::parse("<details open><summary>A</summary>\n\n<details><summary>B</summary>x</details>\n</details>\n\n- <details><summary>C</summary>y</details>");
        let mut open = Vec::new();
        details_open(&nodes, &mut open);
        assert_eq!(open.len(), 3, "{nodes:?}");
        assert_eq!(open[0], true);
        assert_eq!(count_details(&nodes), 3);
    }
}
