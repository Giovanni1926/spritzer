//! Anteprima Markdown disegnata con Direct2D/DirectWrite. I blocchi di codice usano lo stesso
//! evidenziatore dell'editor (linguaggio dall'etichetta dopo ```).

use super::buffer::{TAB, char_cols};
use super::markdown::{self, Block, Inline};
use super::syntax::{self, Lang, State, Tok};
use crate::layout::tree::Rect;
use crate::render::text::{Draw, Renderer, TextRun, hex, range_rects};
use crate::theme::Theme;
use windows::Win32::Graphics::DirectWrite::IDWriteTextLayout;

const PAD: f32 = 24.0;
const BODY: f32 = 14.5;
const UI_FONT: &str = "Segoe UI";

enum Kind {
    Heading(u8),
    Text,
    Item(String),
    Quote,
    /// Righe del blocco di codice come tratti (testo con tab espansi, categoria).
    Code(Vec<Vec<(String, Tok)>>),
    Rule,
}

struct Laid {
    kind: Kind,
    layout: Option<IDWriteTextLayout>,
    x: f32,
    y: f32,
    h: f32,
    /// Tratti `codice` in linea (UTF-16), per disegnarne lo sfondo.
    code: Vec<(u32, u32)>,
}

pub struct Preview {
    blocks: Vec<Block>,
    laid: Vec<Laid>,
    /// (larghezza, font monospazio, dimensione*10) con cui è stato calcolato `laid`.
    key: Option<(i32, String, i32)>,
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
    pub fn new(text: &str) -> Self {
        Self { blocks: markdown::parse(text), laid: Vec::new(), key: None, height: 0.0, scroll: 0.0, view_h: 0.0 }
    }

    /// Nuovo testo mantenendo lo scorrimento.
    pub fn update(&mut self, text: &str) {
        self.blocks = markdown::parse(text);
        self.key = None;
    }

    pub fn scroll_by(&mut self, dy: f32) {
        self.scroll = (self.scroll + dy).max(0.0);
    }

    fn relayout(&mut self, r: &Renderer, width: f32) {
        self.laid.clear();
        let mut y = 0.0;
        let mut prev_item = false;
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
                    let size = [26.0, 21.0, 18.0, 16.0, BODY, 13.5][lv - 1];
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
                    let (layout, h) = r.text_layout(&text, UI_FONT, BODY, false, width - x, true, &runs).unzip();
                    let h = h.unwrap_or(BODY);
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
                    let (layout, h) = r.text_layout(&text, UI_FONT, BODY, false, width - x, true, &runs).unzip();
                    let h = h.unwrap_or(BODY);
                    self.laid.push(Laid { kind: Kind::Item(marker), layout, x, y, h, code });
                    y += h + 4.0;
                }
                Block::Code { lang, text } => {
                    let lines = code_lines(Lang::from_name(lang), text);
                    let h = lines.len() as f32 * r.cell_h + 20.0;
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

    pub fn draw(&mut self, d: &mut Draw, area: Rect, t: &Theme) {
        self.view_h = area.h;
        let width = (area.w - 2.0 * PAD).clamp(50.0, 900.0);
        let key = (width as i32, d.r.font_family().to_string(), (d.r.font_size() * 10.0) as i32);
        if self.key.as_ref() != Some(&key) {
            self.relayout(d.r, width);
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
        let (cw, ch) = (d.r.cell_w, d.r.cell_h);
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
                        let ly = y + 10.0 + i as f32 * ch;
                        if ly > bottom || ly + ch < area.y {
                            continue;
                        }
                        let mut col = 0usize;
                        for (s, tok) in runs {
                            let cols: usize = s.chars().map(char_cols).sum();
                            if !s.trim().is_empty() {
                                let (bold, italic) = syntax::style(*tok);
                                let f = d.r.mono_format(bold, italic);
                                let rx = x + 12.0 + col as f32 * cw;
                                d.text(s, rx, ly, (cols + 2) as f32 * cw, ch, hex(syntax::color(t, *tok)), &f);
                            }
                            col += cols;
                        }
                    }
                    d.pop_clip();
                }
                Kind::Rule => d.fill(x, y + 8.0, width, 1.0, hex(t.surface)),
            }
        }
        // Barra di scorrimento sottile.
        let total = self.height + 2.0 * PAD;
        if total > area.h {
            let h = (area.h * area.h / total).max(24.0);
            let ty = area.y + (area.h - h) * self.scroll / max_scroll.max(1.0);
            let mut c = hex(t.muted);
            c.a = 0.35;
            d.fill(area.x + area.w - 6.0, ty, 4.0, h, c);
        }
        d.pop_clip();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
