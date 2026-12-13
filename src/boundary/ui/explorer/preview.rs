//! Anteprima Markdown disegnata con Direct2D/DirectWrite. I blocchi di codice usano lo stesso
//! evidenziatore dell'editor (linguaggio dall'etichetta dopo ```).
//!
//! Immagini (locali, remote, SVG dei badge) e diagrammi ```mermaid si preparano in background
//! ([`md_assets`]): finché non sono pronti si vede un segnaposto, poi si reimpagina. Se non si
//! possono mostrare restano il testo alternativo (immagini) o il sorgente (diagrammi).

use crate::entity::text::buffer::{TAB, char_cols};
use crate::boundary::system::md_assets::{self, Request, State as Asset};
use crate::entity::geom::Raster;
use crate::entity::text::markdown::{self, Block, Img, Inline};
use std::path::PathBuf;
use std::sync::Arc;
use crate::entity::text::syntax::{self, Lang, State, Tok};
use crate::entity::layout::Rect;
use crate::boundary::platform::gfx::{Draw, Renderer, TextRun, hex, range_rects};
use crate::entity::theme::Theme;

const PAD: f32 = 24.0;
const BODY: f32 = 14.5;
const UI_FONT: &str = "Segoe UI";
/// Corpo del testo del codice in punti, indipendente dalla dimensione del font del terminale.
/// (mono a 9,75 pt ≈ 13 DIP, poco meno del corpo dell'anteprima.)
const CODE_PT: f32 = 9.75;

enum Kind {
    Heading(u8),
    Text,
    Item(String),
    Quote,
    /// Righe del blocco di codice come tratti (testo con tab espansi, categoria).
    Code(Vec<Vec<(String, Tok)>>),
    Rule,
    /// Immagini o diagramma, già posizionati (coordinate relative al blocco).
    Pics(Vec<Pic>),
    /// Nota in piccolo (diagramma non disegnabile).
    Note,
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

/// Altezza dei segnaposto (e dei riquadri d'errore) senza dimensioni note.
const PLACEHOLDER_H: f32 = 22.0;
/// Spazio fra immagini affiancate.
const PIC_GAP: f32 = 4.0;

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

struct Laid {
    kind: Kind,
    layout: Option<crate::boundary::platform::gfx::TextLayout>,
    x: f32,
    y: f32,
    h: f32,
    /// Tratti `codice` in linea (UTF-16), per disegnarne lo sfondo.
    code: Vec<(u32, u32)>,
}

pub struct Preview {
    blocks: Vec<Block>,
    /// Cartella del file (percorsi relativi delle immagini).
    base: PathBuf,
    laid: Vec<Laid>,
    /// (larghezza, font monospazio, avanzamento*100, altezza riga*100 del codice, tema scuro,
    /// zoom*100) con cui è stato calcolato `laid`.
    key: Option<(i32, String, i32, i32, bool, i32)>,
    height: f32,
    pub scroll: f32,
    /// Altezza dell'ultima area disegnata (per pagina su/giù e scrollbar).
    pub view_h: f32,
}

/// Testo di un paragrafo con gli stili in linea come tratti UTF-16.
pub fn flatten(inl: &[Inline]) -> (String, Vec<TextRun>, Vec<(u32, u32)>) {
    let mut text = String::new();
    let mut runs = Vec::new();
    let mut code = Vec::new();
    let mut pos = 0u32;
    for i in inl {
        let len = i.text.encode_utf16().count() as u32;
        text.push_str(&i.text);
        if i.bold || i.italic || i.link || i.code {
            runs.push(TextRun { start: pos, len, bold: i.bold, italic: i.italic, underline: i.link, mono: i.code });
        }
        if i.code {
            code.push((pos, len));
        }
        pos += len;
    }
    (text, runs, code)
}

/// Righe di un blocco di codice evidenziate, con i tab espansi.
pub fn code_lines(lang: Lang, text: &str) -> Vec<Vec<(String, Tok)>> {
    let mut st = State::Normal;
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

impl Preview {
    pub fn new(text: &str, base: PathBuf) -> Self {
        Self { blocks: markdown::parse(text), base, laid: Vec::new(), key: None, height: 0.0, scroll: 0.0, view_h: 0.0 }
    }

    /// Qualche immagine in caricamento è diventata pronta (o è fallita)? Allora va reimpaginato.
    fn assets_changed(&self) -> bool {
        self.laid.iter().any(|l| match &l.kind {
            Kind::Pics(pics) => pics.iter().any(|p| p.img.is_none() && !p.failed && !matches!(md_assets::get(&p.req), Asset::Loading)),
            _ => false,
        })
    }

    fn image_pics(&self, items: &[Img], width: f32, r: &Renderer) -> Vec<Pic> {
        items
            .iter()
            .map(|it| {
                let req = Request::Image { src: it.src.clone(), base: self.base.clone() };
                let (img, failed) = asset(&req);
                let label_w = r.ui_text_width(&it.alt).min(width) + 24.0;
                let (w, h) = if failed {
                    (label_w, PLACEHOLDER_H)
                } else {
                    pic_size(img.as_ref().map(|i| i.size_dip()), it.width, it.height, label_w, width)
                };
                Pic { req, img, failed, alt: it.alt.clone(), x: 0.0, y: 0.0, w, h }
            })
            .collect()
    }

    /// Nuovo testo mantenendo lo scorrimento.
    pub fn update(&mut self, text: &str) {
        self.blocks = markdown::parse(text);
        self.key = None;
    }

    pub fn scroll_by(&mut self, dy: f32) {
        self.scroll = (self.scroll + dy).max(0.0);
    }

    fn relayout(&mut self, r: &Renderer, width: f32, dark: bool, zoom: f32) {
        self.laid.clear();
        let mut y = 0.0;
        let mut prev_item = false;
        let body = BODY * zoom;
        let code_lh = r.mono_metrics_pt(CODE_PT * zoom).1;
        for (n, b) in self.blocks.iter().enumerate() {
            let is_item = matches!(b, Block::ListItem { .. });
            if prev_item && !is_item {
                y += 6.0;
            }
            prev_item = is_item;
            match b {
                Block::Heading(level, inl) => {
                    let lv = (*level).clamp(1, 6) as usize;
                    if n > 0 {
                        y += [18.0, 16.0, 14.0, 12.0, 10.0, 10.0][lv - 1];
                    }
                    let size = [26.0, 21.0, 18.0, 16.0, BODY, 13.5][lv - 1] * zoom;
                    let (text, runs, code) = flatten(inl);
                    let (layout, h) = r.text_layout(&text, UI_FONT, size, true, width, true, &runs).unzip();
                    let h = h.unwrap_or(size);
                    self.laid.push(Laid { kind: Kind::Heading(*level), layout, x: 0.0, y, h, code });
                    y += h + if lv <= 2 { 14.0 } else { 8.0 };
                }
                Block::Paragraph(inl) | Block::Quote(inl) => {
                    let quote = matches!(b, Block::Quote(_));
                    let x = if quote { 16.0 } else { 0.0 };
                    let (text, runs, code) = flatten(inl);
                    let (layout, h) = r.text_layout(&text, UI_FONT, body, false, width - x, true, &runs).unzip();
                    let h = h.unwrap_or(body);
                    self.laid.push(Laid { kind: if quote { Kind::Quote } else { Kind::Text }, layout, x, y, h, code });
                    y += h + 10.0;
                }
                Block::ListItem { ordered, depth, content } => {
                    let x = 22.0 + *depth as f32 * 20.0;
                    let marker = match ordered {
                        Some(k) => format!("{k}."),
                        None => if depth % 2 == 0 { "•" } else { "◦" }.to_string(),
                    };
                    let (text, runs, code) = flatten(content);
                    let (layout, h) = r.text_layout(&text, UI_FONT, body, false, width - x, true, &runs).unzip();
                    let h = h.unwrap_or(body);
                    self.laid.push(Laid { kind: Kind::Item(marker), layout, x, y, h, code });
                    y += h + 4.0;
                }
                Block::Images { items, center } => {
                    let mut pics = self.image_pics(items, width, r);
                    let h = flow(&mut pics, width, *center);
                    self.laid.push(Laid { kind: Kind::Pics(pics), layout: None, x: 0.0, y, h, code: Vec::new() });
                    y += h + 12.0;
                }
                Block::Code { lang, text } if md_assets::MERMAID && lang.eq_ignore_ascii_case("mermaid") && !text.trim().is_empty() => {
                    let req = Request::Mermaid { code: text.clone(), dark };
                    let (img, failed) = asset(&req);
                    if failed {
                        // Non disegnabile: nota e sorgente.
                        let msg = match md_assets::get(&req) {
                            Asset::Failed(e) => crate::entity::i18n::fill("Diagramma non disegnabile: {}", &[&e]),
                            _ => String::new(),
                        };
                        let (layout, h) = r.text_layout(&msg, UI_FONT, 12.5 * zoom, false, width, true, &[]).unzip();
                        let h = h.unwrap_or(12.5 * zoom);
                        self.laid.push(Laid { kind: Kind::Note, layout, x: 0.0, y, h, code: Vec::new() });
                        y += h + 4.0;
                        let lines = code_lines(Lang::from_name(lang), text);
                        let h = lines.len() as f32 * code_lh + 20.0;
                        self.laid.push(Laid { kind: Kind::Code(lines), layout: None, x: 0.0, y, h, code: Vec::new() });
                        y += h + 10.0;
                    } else {
                        let (w, h) = match &img {
                            Some(i) => pic_size(Some(i.size_dip()), None, None, width, width),
                            None => (width, 80.0),
                        };
                        let alt = "Diagramma Mermaid in preparazione…".to_string();
                        let mut pics = vec![Pic { req, img, failed, alt, x: 0.0, y: 0.0, w, h }];
                        let h = flow(&mut pics, width, true);
                        self.laid.push(Laid { kind: Kind::Pics(pics), layout: None, x: 0.0, y, h, code: Vec::new() });
                        y += h + 12.0;
                    }
                }
                Block::Code { lang, text } => {
                    let lines = code_lines(Lang::from_name(lang), text);
                    let h = lines.len() as f32 * code_lh + 20.0;
                    self.laid.push(Laid { kind: Kind::Code(lines), layout: None, x: 0.0, y, h, code: Vec::new() });
                    y += h + 10.0;
                }
                Block::Rule => {
                    self.laid.push(Laid { kind: Kind::Rule, layout: None, x: 0.0, y, h: 17.0, code: Vec::new() });
                    y += 17.0;
                }
            }
        }
        self.height = y;
    }

    pub fn draw(&mut self, d: &mut Draw, area: Rect, t: &Theme, zoom: f32) {
        self.view_h = area.h;
        let width = (area.w - 2.0 * PAD).clamp(50.0, 900.0);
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
        let max_scroll = (self.height + 2.0 * PAD - area.h).max(0.0);
        self.scroll = self.scroll.min(max_scroll);
        d.push_clip(area.x, area.y, area.w, area.h);
        d.fill(area.x, area.y, area.w, area.h, hex(t.bg));
        let ox = area.x + PAD;
        let oy = area.y + PAD - self.scroll;
        let bottom = area.y + area.h;
        if self.blocks.is_empty() {
            d.ui_text("(documento vuoto)", ox, oy, width, 20.0, hex(t.muted));
        }
        for l in &self.laid {
            let y = oy + l.y;
            if y > bottom {
                break;
            }
            if y + l.h < area.y {
                continue;
            }
            let x = ox + l.x;
            // Sfondo del `codice` in linea.
            if let Some(layout) = &l.layout {
                for &(s, n) in &l.code {
                    for (rx, ry, rw, rh) in range_rects(layout, s, n) {
                        d.fill(x + rx - 2.0, y + ry, rw + 4.0, rh, hex(t.surface));
                    }
                }
            }
            match &l.kind {
                Kind::Heading(level) => {
                    if let Some(layout) = &l.layout {
                        d.layout(layout, x, y, hex(if *level <= 2 { t.fg } else { t.accent }));
                    }
                    if *level <= 2 {
                        d.fill(x, y + l.h + 5.0, width, 1.0, hex(t.surface));
                    }
                }
                Kind::Text | Kind::Item(_) | Kind::Quote => {
                    if let Kind::Item(marker) = &l.kind {
                        let mw = d.r.ui_text_width(marker);
                        d.ui_text(marker, x - 8.0 - mw, y + 2.0, mw + 4.0, 20.0, hex(t.accent));
                    }
                    if matches!(l.kind, Kind::Quote) {
                        d.fill(ox, y, 3.0, l.h, hex(t.muted));
                    }
                    let color = if matches!(l.kind, Kind::Quote) { t.muted } else { t.fg };
                    if let Some(layout) = &l.layout {
                        d.layout(layout, x, y, hex(color));
                    }
                }
                Kind::Code(lines) => {
                    d.fill(x, y, width, l.h, hex(t.mantle));
                    d.outline(x, y, width, l.h, hex(t.surface), 1.0);
                    d.push_clip(x + 1.0, y + 1.0, width - 2.0, l.h - 2.0);
                    for (i, runs) in lines.iter().enumerate() {
                        let ly = y + 10.0 + i as f32 * code_lh;
                        if ly > bottom || ly + code_lh < area.y {
                            continue;
                        }
                        let mut col = 0usize;
                        for (s, tok) in runs {
                            let cols: usize = s.chars().map(char_cols).sum();
                            if !s.trim().is_empty() {
                                let (bold, italic) = syntax::style(*tok);
                                let rx = x + 12.0 + col as f32 * code_adv;
                                d.text_pt(s, rx, ly, ((cols + 2) as f32) * code_adv, code_lh, hex(syntax::color(t, *tok)), code_pt, bold, italic);
                            }
                            col += cols;
                        }
                    }
                    d.pop_clip();
                }
                Kind::Rule => d.fill(x, y + 8.0, width, 1.0, hex(t.surface)),
                Kind::Note => {
                    if let Some(layout) = &l.layout {
                        d.layout(layout, x, y, hex(t.muted));
                    }
                }
                Kind::Pics(pics) => {
                    for p in pics {
                        let (px, py) = (x + p.x, y + p.y);
                        if py > bottom || py + p.h < area.y {
                            continue;
                        }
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
        }
        // Barra di scorrimento sottile.
        let total = self.height + 2.0 * PAD;
        if total > area.h {
            let h = (area.h * area.h / total).max(24.0);
            let ty = area.y + (area.h - h) * self.scroll / max_scroll.max(1.0);
            d.fill(area.x + area.w - 6.0, ty, 4.0, h, hex(t.muted).with_alpha(0.35));
        }
        d.pop_clip();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn flatten_offsets_are_utf16() {
        let (text, runs, code) = flatten(&markdown::inline("è **b** `c`"));
        assert_eq!(text, "è b c");
        assert_eq!(runs[0], TextRun { start: 2, len: 1, bold: true, ..Default::default() });
        assert_eq!(code, vec![(4, 1)]);
    }

    #[test]
    fn code_blocks_are_highlighted_and_tabs_expanded() {
        let lines = code_lines(Lang::Rust, "fn x() {\n\tlet a = 1; /* c\n*/ }");
        assert_eq!(lines.len(), 3);
        assert!(lines[0].contains(&("fn".to_string(), Tok::Keyword)));
        assert_eq!(lines[1][0], ("    ".to_string(), Tok::Text));
        assert_eq!(lines[2][0], ("*/".to_string(), Tok::Comment), "stato del commento portato alla riga dopo");
    }
}
