//! Testo ricco impaginato con DirectWrite e disegnato con Direct2D: lo usano l'anteprima Markdown
//! dell'editor e i messaggi delle conversazioni con gli agenti.
//!
//! Un [`Doc`] è fatto di «pezzi» di testo in ordine di lettura (paragrafi, celle, righe di codice o
//! di un diff) e di decorazioni (sfondi, bordi, marcatori, immagini). I pezzi sono anche ciò su cui
//! lavorano ricerca, selezione e copia: le posizioni sono (pezzo, scostamento UTF-16), vedi
//! [`crate::entity::text::md_view`]. Le coordinate sono del documento: chi disegna passa l'origine.
//! I colori sono nomi ([`Paint`]) risolti al disegno, così cambiare tema non fa reimpaginare.
//!
//! Il Markdown lo impagina [`Doc::markdown`] (`markdown.rs`), con l'aspetto scelto da [`Style`].

mod markdown;

pub use markdown::{Place, Style, details_open, shown_image};

use crate::boundary::platform::gfx::{Draw, Renderer, TextLayout, TextRun, hex, range_rects};
use crate::boundary::system::md_assets::{self, Request};
use crate::entity::geom::{Color, Raster, Rect};
use crate::entity::style::tones;
use crate::entity::text::buffer::{TAB, char_cols};
use crate::entity::text::markdown::{AlertKind, Inline};
use crate::entity::text::md_view::{self, Pos};
use crate::entity::text::syntax::{self, Lang, State, Tok};
use crate::entity::theme::Theme;
use std::collections::HashMap;
use std::sync::Arc;

pub const UI_FONT: &str = "Segoe UI";
/// Altezza dei segnaposto (e dei riquadri d'errore) senza dimensioni note.
pub const PLACEHOLDER_H: f32 = 22.0;
/// Spazio per la barra di scorrimento orizzontale sotto tabelle e codice troppo larghi.
pub const HBAR: f32 = 10.0;

/// Colore a tema, risolto al disegno (il tema può cambiare senza reimpaginare).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Paint {
    Fg,
    Muted,
    Accent,
    Surface(f32),
    Mantle,
    /// Fondo dei pane, per un riquadro dentro una superficie rialzata (`tones().pane`).
    Pane,
    Alert(AlertKind, f32),
    /// Riquadri dentro una conversazione (`tones().hover_pane`).
    Hover,
    /// Bordi e separatori (`tones().border`).
    Border,
    Warn,
    Ok,
    Err,
    /// Fondo delle righe aggiunte e tolte di un diff.
    Added,
    Removed,
}

pub fn alert_color(k: AlertKind, t: &Theme) -> u32 {
    match k {
        AlertKind::Note => t.terminal.ansi[4],
        AlertKind::Tip => t.terminal.ansi[2],
        AlertKind::Important => t.terminal.ansi[5],
        AlertKind::Warning => t.terminal.ansi[3],
        AlertKind::Caution => t.terminal.ansi[1],
    }
}

pub fn paint(p: Paint, t: &Theme) -> Color {
    match p {
        Paint::Fg => hex(t.fg),
        Paint::Muted => hex(t.muted),
        Paint::Accent => hex(t.accent),
        Paint::Surface(a) => hex(t.surface).with_alpha(a),
        Paint::Mantle => hex(t.mantle),
        Paint::Pane => hex(tones(t).pane),
        Paint::Alert(k, a) => hex(alert_color(k, t)).with_alpha(a),
        Paint::Hover => hex(tones(t).hover_pane),
        Paint::Border => hex(tones(t).border),
        Paint::Warn => hex(t.warn),
        Paint::Ok => hex(t.ok),
        Paint::Err => hex(t.err),
        Paint::Added => hex(t.ok).with_alpha(0.15),
        Paint::Removed => hex(t.err).with_alpha(0.15),
    }
}

/// Contenuto di un pezzo di testo.
pub enum Body {
    /// Testo impaginato da DirectWrite (a capo automatico, stili in linea).
    Text(TextLayout),
    /// Riga di codice a passo fisso: tratti evidenziati, tab già espansi.
    Mono(Vec<(String, Tok)>),
}

/// Pezzo di testo impaginato, selezionabile e cercabile. Coordinate del documento (origine in
/// alto a sinistra del testo, prima dello scorrimento).
pub struct Piece {
    pub text: String,
    pub body: Body,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub ink: Paint,
    /// Separatore prima del pezzo nel testo copiato (a capo; tab fra le celle di una riga).
    pub join: &'static str,
    /// Riquadro a scorrimento orizzontale che lo contiene.
    pub region: Option<usize>,
    /// Tratti `codice` in linea (UTF-16), per lo sfondo.
    pub code: Vec<(u32, u32)>,
    /// Link: inizio, lunghezza (UTF-16), destinazione.
    pub links: Vec<(u32, u32, String)>,
    /// Click = apre/chiude il `<details>` con questo indice.
    pub toggle: Option<usize>,
}

/// Un'immagine impaginata.
pub struct Pic {
    pub req: Request,
    /// `None` = in caricamento o non disponibile (vedi `failed`).
    pub img: Option<Arc<Raster>>,
    pub failed: bool,
    pub alt: String,
    /// Destinazione di un'immagine dentro un link: il click va lì invece che nel visore.
    pub link: Option<String>,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

/// Decorazione (disegnata sotto il testo).
pub enum Deco {
    Fill { x: f32, y: f32, w: f32, h: f32, c: Paint, r: f32 },
    /// Contorno; `r` = raggio degli angoli.
    Outline { x: f32, y: f32, w: f32, h: f32, c: Paint, r: f32 },
    /// Testo a passo fisso non selezionabile (numeri di riga e segni di un diff), nel corpo del
    /// codice del documento.
    Mono { text: String, x: f32, y: f32, h: f32, c: Paint },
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
    pub fn span(&self) -> (f32, f32) {
        match self {
            Deco::Fill { y, h, .. } | Deco::Outline { y, h, .. } | Deco::Label { y, h, .. } | Deco::Mono { y, h, .. } | Deco::Glyph { y, h, .. } => (*y, *h),
            Deco::Check { y, s, .. } => (*y, *s),
            Deco::Pic(p) => (p.y, p.h),
        }
    }
}

/// Riquadro che scorre in orizzontale (tabella o codice più largo dell'anteprima).
pub struct Region {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub content_w: f32,
    pub scroll: f32,
}

impl Region {
    pub fn max_scroll(&self) -> f32 {
        (self.content_w - self.w).max(0.0)
    }

    /// Larghezza del pollice della barra orizzontale.
    pub fn thumb_w(&self) -> f32 {
        (self.w * self.w / self.content_w.max(1.0)).max(24.0).min(self.w)
    }

    /// Ascissa del pollice rispetto al bordo sinistro del riquadro.
    pub fn thumb_x(&self) -> f32 {
        let m = self.max_scroll();
        if m <= 0.0 { 0.0 } else { (self.w - self.thumb_w()) * self.scroll / m }
    }

    /// Scorrimento corrispondente a un pollice con il bordo sinistro in `x` (relativo al riquadro).
    pub fn scroll_for_thumb(&self, x: f32) -> f32 {
        let track = (self.w - self.thumb_w()).max(1.0);
        (x / track * self.max_scroll()).clamp(0.0, self.max_scroll())
    }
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
pub fn mono_col(text: &str, off: u32) -> usize {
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
pub fn mono_hit(text: &str, col: f32) -> u32 {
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

/// Sfondo dei tratti `codice` in linea.
#[derive(Clone, Copy, Debug)]
pub struct InlineCode {
    pub fill: Paint,
    /// Quanto il riquadro è più basso della riga, sopra e sotto.
    pub inset: f32,
}

/// Documento impaginato.
pub struct Doc {
    pub pieces: Vec<Piece>,
    /// Decorazioni, con il riquadro che scorre in cui stanno.
    pub decos: Vec<(Deco, Option<usize>)>,
    pub regions: Vec<Region>,
    /// (riga del sorgente, y) per lo scorrimento sincronizzato.
    pub points: Vec<(usize, f32)>,
    /// Ancore dei titoli (`titolo`) e delle note (`^etichetta`), minuscole → y.
    pub anchors: HashMap<String, f32>,
    pub height: f32,
    /// Corpo del codice in punti, avanzamento di un carattere e altezza naturale della riga.
    pub code_pt: f32,
    pub code_adv: f32,
    pub code_h: f32,
    pub inline_code: InlineCode,
    /// Blocchi di codice e diagrammi: dove stanno e il loro sorgente.
    pub codes: Vec<(Rect, String)>,
}

impl Default for Doc {
    fn default() -> Self {
        Self {
            pieces: Vec::new(),
            decos: Vec::new(),
            regions: Vec::new(),
            points: Vec::new(),
            anchors: HashMap::new(),
            height: 0.0,
            code_pt: 9.0,
            code_adv: 8.0,
            code_h: 16.0,
            inline_code: InlineCode { fill: Paint::Surface(1.0), inset: 0.0 },
            codes: Vec::new(),
        }
    }
}

impl Doc {
    /// Documento vuoto con il codice a `code_pt` punti.
    pub fn new(r: &Renderer, code_pt: f32) -> Self {
        let (code_adv, code_h) = r.mono_metrics_pt(code_pt);
        Self { code_pt, code_adv: code_adv.max(1.0), code_h, ..Self::default() }
    }

    pub fn rscroll(&self, region: Option<usize>) -> f32 {
        region.and_then(|r| self.regions.get(r)).map_or(0.0, |g| g.scroll)
    }

    /// Rettangoli (coordinate del documento, scorrimento orizzontale compreso) del tratto
    /// `[s, e)` di un pezzo.
    pub fn piece_rects(&self, p: &Piece, s: u32, e: u32) -> Vec<(f32, f32, f32, f32)> {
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

    /// Posizione nel testo più vicina al punto.
    pub fn hit(&self, dx: f32, dy: f32) -> Option<Pos> {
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

    /// Immagine o diagramma già disegnato sotto il punto.
    pub fn pic_at(&self, dx: f32, dy: f32) -> Option<&Pic> {
        self.pics().find(|p| p.img.is_some() && dx >= p.x && dx <= p.x + p.w && dy >= p.y && dy <= p.y + p.h)
    }

    /// Immagini e diagrammi, pronti o no.
    pub fn pics(&self) -> impl Iterator<Item = &Pic> {
        self.decos.iter().filter_map(|(d, _)| match d {
            Deco::Pic(p) => Some(p),
            _ => None,
        })
    }

    /// Un'immagine che era in preparazione è pronta o è fallita: va reimpaginato.
    pub fn assets_changed(&self) -> bool {
        self.pics().any(|p| p.img.is_none() && !p.failed && !matches!(md_assets::get(&p.req), md_assets::State::Loading))
    }

    /// Link o `<details>` sotto il punto (solo se il punto è proprio sul testo).
    pub fn target_at(&self, dx: f32, dy: f32) -> (Option<String>, Option<usize>) {
        let Some((i, off)) = self.hit(dx, dy) else { return (None, None) };
        let p = &self.pieces[i];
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
    pub fn hbar_at(&self, dx: f32, dy: f32) -> Option<usize> {
        self.regions.iter().position(|g| g.max_scroll() > 0.0 && dx >= g.x && dx <= g.x + g.w && dy >= g.y + g.h && dy <= g.y + g.h + HBAR)
    }

    /// Riquadro che scorre sotto il punto, barra compresa.
    pub fn region_at(&self, dx: f32, dy: f32) -> Option<usize> {
        self.regions.iter().position(|g| dx >= g.x && dx <= g.x + g.w && dy >= g.y && dy <= g.y + g.h + HBAR)
    }

    /// Prepara il disegno con l'origine del documento in (`ox`, `oy`) e la sola parte visibile fra
    /// `v0` e `v1` (coordinate del documento). L'ordine è [`Paper::under`], i segni di chi chiama
    /// (ricerca, selezione) con [`Paper::mark`], [`Paper::text`], [`Paper::bars`].
    pub fn paper(&self, ox: f32, oy: f32, v0: f32, v1: f32) -> Paper<'_> {
        Paper { doc: self, ox, oy, v0, v1, clip: None }
    }
}

/// Disegno di un [`Doc`] in corso: origine, parte visibile e ritaglio aperto.
pub struct Paper<'a> {
    doc: &'a Doc,
    ox: f32,
    oy: f32,
    v0: f32,
    v1: f32,
    clip: Option<usize>,
}

impl Paper<'_> {
    pub fn visible(&self, y: f32, h: f32) -> bool {
        y + h >= self.v0 && y <= self.v1
    }

    fn set_clip(&mut self, d: &mut Draw, want: Option<usize>) {
        if self.clip == want {
            return;
        }
        if self.clip.is_some() {
            d.pop_clip();
        }
        let region = want.and_then(|r| self.doc.regions.get(r));
        if let Some(g) = region {
            d.push_clip(self.ox + g.x, self.oy + g.y, g.w, g.h);
        }
        self.clip = want.filter(|_| region.is_some());
    }

    /// Decorazioni e sfondi del codice in linea.
    pub fn under(&mut self, d: &mut Draw, t: &Theme) {
        let doc = self.doc;
        let (ox, oy) = (self.ox, self.oy);
        for (deco, region) in &doc.decos {
            let (y, h) = deco.span();
            if !self.visible(y, h) {
                continue;
            }
            self.set_clip(d, *region);
            draw_deco(d, t, doc, deco, ox - doc.rscroll(*region), oy);
        }
        let InlineCode { fill, inset } = doc.inline_code;
        for p in &doc.pieces {
            if p.code.is_empty() || !self.visible(p.y, p.h) {
                continue;
            }
            self.set_clip(d, p.region);
            for &(s, n) in &p.code {
                for (rx, ry, rw, rh) in doc.piece_rects(p, s, s + n) {
                    d.fill_round(ox + rx - 2.0, oy + ry + inset, rw + 4.0, rh - 2.0 * inset, 3.0, paint(fill, t));
                }
            }
        }
    }

    /// Chiama `f` con i rettangoli dello schermo del tratto `[s, e)` del pezzo `i`, se è in vista.
    pub fn mark(&mut self, d: &mut Draw, i: usize, s: u32, e: u32, mut f: impl FnMut(&mut Draw, Rect)) {
        let doc = self.doc;
        let Some(p) = doc.pieces.get(i).filter(|p| self.visible(p.y, p.h)) else { return };
        self.set_clip(d, p.region);
        for (rx, ry, rw, rh) in doc.piece_rects(p, s, e) {
            f(d, Rect::new(self.ox + rx, self.oy + ry, rw, rh));
        }
    }

    /// Testo dei pezzi. `et` è il tema da cui viene la palette di sintassi.
    pub fn text(&mut self, d: &mut Draw, t: &Theme, et: &Theme) {
        let doc = self.doc;
        for p in &doc.pieces {
            if !self.visible(p.y, p.h) {
                continue;
            }
            self.set_clip(d, p.region);
            let (x, y) = (self.ox + p.x - doc.rscroll(p.region), self.oy + p.y);
            let ink = paint(p.ink, t);
            match &p.body {
                Body::Text(layout) => d.layout(layout, x, y, ink),
                Body::Mono(runs) => {
                    let y = y + (p.h - doc.code_h) / 2.0;
                    let mut col = 0usize;
                    for (s, tok) in runs {
                        let cols: usize = s.chars().map(char_cols).sum();
                        if !s.trim().is_empty() {
                            let (bold, italic) = syntax::style(*tok);
                            let c = if *tok == Tok::Text { ink } else { hex(syntax::palette_color(&et.syntax, t.fg, *tok)) };
                            let rx = x + col as f32 * doc.code_adv;
                            d.text_pt(s, rx, y, ((cols + 2) as f32) * doc.code_adv, doc.code_h, c, doc.code_pt, bold, italic);
                        }
                        col += cols;
                    }
                }
            }
        }
    }

    /// Chiude il ritaglio e disegna le barre orizzontali dei riquadri che scorrono; `hot` è quello
    /// con la barra trascinata.
    pub fn bars(mut self, d: &mut Draw, t: &Theme, hot: Option<usize>) {
        self.set_clip(d, None);
        for (i, g) in self.doc.regions.iter().enumerate() {
            if g.max_scroll() <= 0.0 || !self.visible(g.y, g.h + HBAR) {
                continue;
            }
            let alpha = if hot == Some(i) { 0.7 } else { 0.45 };
            d.fill_round(self.ox + g.x + g.thumb_x(), self.oy + g.y + g.h + 3.0, g.thumb_w(), 4.0, 2.0, hex(t.muted).with_alpha(alpha));
        }
    }
}

fn draw_deco(d: &mut Draw, t: &Theme, doc: &Doc, deco: &Deco, bx: f32, oy: f32) {
    match deco {
        Deco::Fill { x, y, w, h, c, r } => {
            if *r > 0.0 {
                d.fill_round(bx + x, oy + y, *w, *h, *r, paint(*c, t));
            } else {
                d.fill(bx + x, oy + y, *w, *h, paint(*c, t));
            }
        }
        Deco::Outline { x, y, w, h, c, r } => {
            if *r > 0.0 {
                d.outline_round(bx + x, oy + y, *w, *h, *r, paint(*c, t), 1.0);
            } else {
                d.outline(bx + x, oy + y, *w, *h, paint(*c, t), 1.0);
            }
        }
        Deco::Label { layout, x, y, c, .. } => d.layout(layout, bx + x, oy + y, paint(*c, t)),
        Deco::Mono { text, x, y, h, c } => {
            let w = (text.chars().map(char_cols).sum::<usize>() + 2) as f32 * doc.code_adv;
            d.text_pt(text, bx + x, oy + y + (h - doc.code_h) / 2.0, w, doc.code_h, paint(*c, t), doc.code_pt, false, false);
        }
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
                    d.fill_round(px, py, p.w, p.h, crate::entity::style::RADIUS_CONTROL, hex(t.surface).with_alpha(if p.failed { 0.5 } else { 0.8 }));
                    if p.failed {
                        d.outline(px, py, p.w, p.h, hex(t.muted).with_alpha(0.5), 1.0);
                    }
                    let label = if p.alt.is_empty() { "immagine" } else { p.alt.as_str() };
                    d.push_clip(px, py, p.w, p.h);
                    d.ui_text(label, px + 12.0, py + (p.h - 16.0).max(0.0) / 2.0, (p.w - 16.0).max(1.0), 18.0, hex(crate::entity::style::secondary(t)));
                    d.pop_clip();
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::text::markdown;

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
}
