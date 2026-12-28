//! Struttura di una tabella nell'editor SQL (file `.sql` e console SQL): con `Ctrl` premuto il nome
//! di una tabella o vista sotto il mouse si sottolinea come un link (alias e `schema.tabella` della
//! query risolti, src/entity/sql_catalog.rs `name_at`/`resolve_name`); `Ctrl+click` apre un popup
//! con colonne, vincoli, indici e trigger (src/entity/sql_table_info.rs).
//!
//! Si sottolineano anche le tabelle non ancora nel catalogo letto (cartelle a pagine) se il nome è
//! dove va una tabella (dopo FROM/JOIN/INTO/UPDATE/TABLE, `guess_table`): il click le chiede lo
//! stesso e, se non esistono, il popup dice «tabella non trovata».
//!
//! Costi: il mouse con `Ctrl` premuto guarda solo la riga sotto il puntatore, l'istruzione attorno e
//! il catalogo già in memoria (nessuna query; si ricalcola solo quando cambia la parola); il click chiede una volta la
//! struttura ([`Branch::TableInfo`], sulla coda del catalogo, per Oracle sulla sessione del
//! catalogo) e la risposta resta in cache per la sessione. Il popup chiuso prima della risposta
//! non aspetta più niente; nessun timer.

use super::sql_complete::{clause_before, refs_at};
use super::sql_schema::SchemaView;
use super::{Drag, Explorer};
use crate::boundary::platform::clipboard;
use crate::boundary::platform::gfx::{Draw, Font, hex};
use crate::boundary::platform::window::mods;
use crate::boundary::system::sql::catalog;
use crate::boundary::ui::header::CursorKind;
use crate::boundary::ui::widgets;
use crate::entity::i18n::tr;
use crate::entity::style;
use crate::entity::style::glyph;
use crate::entity::layout::Rect;
use crate::entity::sql_catalog::{Branch, ObjKind, guess_table, name_at, resolve_name};
use crate::entity::sql_table_info::{InfoLine, LineKind, TableInfo, info_lines};
use crate::entity::text::buffer::{Pos, char_cols, vcol};
use crate::entity::theme::Theme;
use std::path::PathBuf;
use std::sync::Arc;

/// Intestazione del popup (titolo e pulsanti).
const TOP_H: f32 = 28.0;

/// Tabella o vista da mostrare.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    pub schema: String,
    pub table: String,
    pub kind: ObjKind,
}

/// Parola sotto il mouse con `Ctrl` premuto: dove sta e la tabella che indica (`None` se non è
/// una tabella nota: si ricorda lo stesso, per non ricalcolare finché il mouse resta lì).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CtrlLink {
    conn: String,
    path: PathBuf,
    /// Catalogo da cui è stata risolta (puntatore): un catalogo nuovo la fa ricalcolare.
    cat: usize,
    line: usize,
    start: usize,
    end: usize,
    pub(super) target: Option<Target>,
}

/// Byte della riga che contiene la colonna visiva `target` (per difetto; `line.len()` oltre la fine).
fn col_floor(line: &str, target: usize) -> usize {
    let mut v = 0;
    for (i, c) in line.char_indices() {
        let next = if c == '\t' { (v / 4 + 1) * 4 } else { v + char_cols(c) };
        if next > target {
            return i;
        }
        v = next;
    }
    line.len()
}

/// Carattere di un nome (anche tra virgolette, per tornare all'inizio di `schema.tabella`).
fn is_name_char(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '_' | '$' | '#' | '@' | '"' | '[' | ']' | '`')
}

/// Colonne visive del testo (i caratteri larghi contano due).
fn width(s: &str) -> usize {
    s.chars().map(char_cols).sum()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Btn {
    Back,
    Copy,
    Close,
}

/// Esito di un click nel popup.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Click {
    None,
    Close,
    Back,
    Open(Target),
    /// Inizio di una selezione: il mouse va catturato.
    Capture,
}

/// Esito di un tasto con il popup aperto.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PKey {
    Handled,
    Close,
    Back,
    /// Non è del popup: lo chiude e va all'editor (i tasti modificatori no).
    Pass,
}

pub struct TablePopup {
    conn: String,
    path: PathBuf,
    target: Target,
    /// Tabelle aperte prima (click su una chiave esterna), per tornare indietro.
    back: Vec<Target>,
    loading: bool,
    lines: Vec<InfoLine>,
    /// Parola cliccata: il popup si apre sotto (o sopra).
    anchor: Rect,
    rect: Rect,
    body: Rect,
    sy: f32,
    sx: f32,
    /// Selezione del testo: inizio e fine (riga, byte).
    sel: Option<(Pos, Pos)>,
    btns: Vec<(Rect, Btn)>,
    adv: f32,
    lh: f32,
}

impl TablePopup {
    fn new(conn: String, path: PathBuf, target: Target, anchor: Rect) -> TablePopup {
        let z = Rect::new(0.0, 0.0, 0.0, 0.0);
        TablePopup { conn, path, target, back: Vec::new(), loading: true, lines: Vec::new(), anchor, rect: z, body: z, sy: 0.0, sx: 0.0, sel: None, btns: Vec::new(), adv: 8.0, lh: 16.0 }
    }

    /// Mostra la struttura arrivata, l'errore, o «in lettura» (`None`).
    fn show(&mut self, res: Option<Result<Arc<TableInfo>, String>>) {
        self.loading = res.is_none();
        self.lines = match res {
            None => vec![InfoLine { text: tr("in lettura…").into(), kind: LineKind::Note, link: None }],
            Some(Ok(info)) => info_lines(&info),
            Some(Err(e)) => e.lines().filter(|l| !l.trim().is_empty()).map(|l| InfoLine { text: l.trim_end().to_string(), kind: LineKind::Error, link: None }).collect(),
        };
        self.sel = None;
        self.sy = 0.0;
        self.sx = 0.0;
    }

    /// Apre la tabella `t` (chiave esterna): quella di adesso resta per «Indietro».
    fn open(&mut self, t: Target) {
        let old = std::mem::replace(&mut self.target, t);
        self.back.push(old);
    }

    fn go_back(&mut self) -> bool {
        match self.back.pop() {
            Some(t) => {
                self.target = t;
                true
            }
            None => false,
        }
    }

    fn contains(&self, x: f32, y: f32) -> bool {
        self.rect.contains(x, y)
    }

    /// Riga e byte sotto il punto del corpo (arrotondato al carattere più vicino: per la selezione).
    fn pos_at(&self, x: f32, y: f32) -> Pos {
        let n = self.lines.len();
        if n == 0 {
            return Pos::new(0, 0);
        }
        let row = ((y - self.body.y + self.sy) / self.lh).floor();
        if row < 0.0 {
            return Pos::new(0, 0);
        }
        let row = row as usize;
        if row >= n {
            return Pos::new(n - 1, self.lines[n - 1].text.len());
        }
        let v = ((x - self.body.x + self.sx) / self.adv).round().max(0.0) as usize;
        Pos::new(row, crate::entity::text::buffer::col_at(&self.lines[row].text, v))
    }

    /// Tabella della chiave esterna sotto il punto.
    fn link_at(&self, x: f32, y: f32) -> Option<Target> {
        if !self.body.contains(x, y) {
            return None;
        }
        let row = ((y - self.body.y + self.sy) / self.lh).floor();
        let l = self.lines.get(row.max(0.0) as usize).filter(|_| row >= 0.0)?;
        let (r, schema, table) = l.link.as_ref()?;
        let v = ((x - self.body.x + self.sx) / self.adv).floor().max(0.0) as usize;
        let col = col_floor(&l.text, v);
        r.contains(&col).then(|| Target { schema: schema.clone(), table: table.clone(), kind: ObjKind::Table })
    }

    fn mouse_down(&mut self, x: f32, y: f32, shift: bool) -> Click {
        match self.btns.iter().find(|(r, _)| r.contains(x, y)).map(|(_, b)| *b) {
            Some(Btn::Close) => return Click::Close,
            Some(Btn::Back) => return Click::Back,
            Some(Btn::Copy) => {
                self.copy();
                return Click::None;
            }
            None => {}
        }
        if !self.body.contains(x, y) {
            return Click::None;
        }
        if let Some(t) = self.link_at(x, y) {
            return Click::Open(t);
        }
        let p = self.pos_at(x, y);
        self.sel = Some(match self.sel {
            Some((a, _)) if shift => (a, p),
            _ => (p, p),
        });
        Click::Capture
    }

    fn drag(&mut self, x: f32, y: f32) {
        // Oltre i bordi il testo scorre.
        if y < self.body.y {
            self.sy = (self.sy - self.lh).max(0.0);
        } else if y > self.body.y + self.body.h {
            self.sy += self.lh;
        }
        let p = self.pos_at(x, y);
        if let Some((_, b)) = &mut self.sel {
            *b = p;
        }
    }

    fn wheel(&mut self, delta: i32, shift: bool) {
        let d = -(delta as f32) / 120.0 * 3.0;
        if shift {
            self.sx = (self.sx + d * self.adv * 2.0).max(0.0);
        } else {
            self.sy = (self.sy + d * self.lh).max(0.0);
        }
    }

    fn key(&mut self, vk: u16, ctrl: bool, alt: bool) -> PKey {
        let page = (self.body.h - self.lh).max(self.lh);
        match vk {
            0x1B => return PKey::Close,
            0x10 | 0x11 | 0x12 | 0x5B | 0x5C => return PKey::Pass,
            0x43 if ctrl => self.copy(),
            0x41 if ctrl => {
                let n = self.lines.len();
                if n > 0 {
                    self.sel = Some((Pos::new(0, 0), Pos::new(n - 1, self.lines[n - 1].text.len())));
                }
            }
            0x08 => return if self.back.is_empty() { PKey::Handled } else { PKey::Back },
            0x25 if alt => return if self.back.is_empty() { PKey::Handled } else { PKey::Back },
            0x25 => self.sx = (self.sx - self.adv * 4.0).max(0.0),
            0x27 => self.sx += self.adv * 4.0,
            0x26 => self.sy = (self.sy - self.lh).max(0.0),
            0x28 => self.sy += self.lh,
            0x21 => self.sy = (self.sy - page).max(0.0),
            0x22 => self.sy += page,
            0x24 => self.sy = 0.0,
            0x23 => self.sy = f32::MAX,
            _ => return PKey::Pass,
        }
        PKey::Handled
    }

    /// Testo selezionato, o tutto (con il titolo) se non c'è selezione.
    fn text(&self) -> String {
        if let Some((a, b)) = self.sel.filter(|(a, b)| a != b) {
            let (a, b) = if (a.line, a.col) <= (b.line, b.col) { (a, b) } else { (b, a) };
            let mut out = String::new();
            for i in a.line..=b.line.min(self.lines.len().saturating_sub(1)) {
                let t = &self.lines[i].text;
                let s = if i == a.line { a.col.min(t.len()) } else { 0 };
                let e = if i == b.line { b.col.min(t.len()) } else { t.len() };
                if i > a.line {
                    out.push('\n');
                }
                out.push_str(t.get(s..e.max(s)).unwrap_or(""));
            }
            return out;
        }
        let mut out = format!("{}\n\n", self.title());
        for l in &self.lines {
            out.push_str(&l.text);
            out.push('\n');
        }
        out
    }

    fn copy(&self) {
        clipboard::set_text(&self.text());
    }

    fn title(&self) -> String {
        let t = &self.target;
        let name = if t.schema.is_empty() { t.table.clone() } else { format!("{}.{}", t.schema, t.table) };
        let kind = match t.kind {
            ObjKind::Table => tr("tabella"),
            ObjKind::View => tr("vista"),
            ObjKind::MatView => tr("vista materializzata"),
            k => tr(k.label()),
        };
        format!("{name} · {kind}")
    }

    fn hover_key(&self, x: f32, y: f32) -> u32 {
        if let Some(i) = self.btns.iter().position(|(r, _)| r.contains(x, y)) {
            return 1 + i as u32;
        }
        if self.link_at(x, y).is_some() {
            return 10;
        }
        20
    }

    fn cursor(&self, x: f32, y: f32) -> CursorKind {
        if self.btns.iter().any(|(r, _)| r.contains(x, y)) || self.link_at(x, y).is_some() {
            CursorKind::Hand
        } else if self.body.contains(x, y) {
            CursorKind::IBeam
        } else {
            CursorKind::Arrow
        }
    }

    /// Disegna il popup sotto la parola cliccata (sopra se sotto non c'è posto), dentro `bounds`.
    fn draw(&mut self, d: &mut Draw, t: &Theme, bounds: Rect, hover: Option<(f32, f32)>) {
        let pt = d.r.font_size();
        let (adv, ch) = d.r.mono_metrics_pt(pt);
        self.adv = adv.max(1.0);
        self.lh = (ch * 1.2).ceil().max(1.0);
        let title = self.title();
        let longest = self.lines.iter().map(|l| width(&l.text)).max().unwrap_or(0) as f32 * self.adv;
        let head = d.r.ui_text_width(&title) + 150.0;
        let max_w = (bounds.w - 16.0).max(120.0).min(960.0);
        let w = (longest + 28.0).max(head).clamp(380.0f32.min(max_w), max_w);
        let max_h = (bounds.h * 0.75).max(TOP_H + 3.0 * self.lh);
        let h = (TOP_H + self.lines.len() as f32 * self.lh + 14.0).clamp(TOP_H + 3.0 * self.lh, max_h);
        let x = self.anchor.x.min(bounds.x + bounds.w - w - 8.0).max(bounds.x + 8.0);
        let below = self.anchor.y + self.anchor.h + 2.0;
        let y = if below + h <= bounds.y + bounds.h - 8.0 {
            below
        } else if self.anchor.y - h - 2.0 >= bounds.y + 8.0 {
            self.anchor.y - h - 2.0
        } else {
            (bounds.y + bounds.h - h - 8.0).max(bounds.y + 8.0)
        };
        self.rect = Rect::new(x, y, w, h);
        // Popup: raggio 6, `raised` con bordo `borderStrong`, ombra dei popup (#101).
        widgets::surface(d, t, self.rect, style::Surface::Popup);
        let o = widgets::tones(t);
        // Intestazione: ← (se si può tornare), titolo, Copia, ✕.
        self.btns.clear();
        let hovered = |b: &Rect| hover.is_some_and(|(hx, hy)| b.contains(hx, hy));
        let close = Rect::new(x + w - 28.0, y + 4.0, 24.0, TOP_H - 8.0);
        let cw = d.r.ui_text_width(tr("Copia")) + 16.0;
        let copy = Rect::new(close.x - cw - 4.0, close.y, cw, close.h);
        let mut tx = x + 10.0;
        if !self.back.is_empty() {
            let b = Rect::new(x + 4.0, close.y, 24.0, close.h);
            self.btns.push((b, Btn::Back));
            tx = b.x + b.w + 6.0;
        }
        self.btns.push((copy, Btn::Copy));
        self.btns.push((close, Btn::Close));
        for (b, kind) in self.btns.clone() {
            if hovered(&b) {
                d.fill_round(b.x, b.y, b.w, b.h, style::RADIUS_CONTROL, hex(o.hover_raised));
            }
            match kind {
                Btn::Back => widgets::icon(d, glyph::BACK, b, glyph::Size::Header, hex(t.fg)),
                Btn::Copy => {
                    d.outline_round(b.x, b.y, b.w, b.h, style::RADIUS_CONTROL, hex(o.border_strong), 1.0);
                    d.ui_text("Copia", b.x + 8.0, b.y + 1.0, b.w, b.h, hex(t.fg));
                }
                Btn::Close => widgets::icon(d, glyph::CANCEL, b, glyph::Size::Header, hex(if hovered(&b) { t.fg } else { t.muted })),
            }
        }
        d.text(&title, tx, y + 5.0, (copy.x - tx - 8.0).max(10.0), TOP_H, hex(t.fg), Font::Ui);
        d.fill(x + 1.0, y + TOP_H - 1.0, w - 2.0, 1.0, hex(o.border));
        // Corpo a passo fisso.
        self.body = Rect::new(x + 10.0, y + TOP_H + 4.0, (w - 20.0).max(10.0), (h - TOP_H - 8.0).max(0.0));
        let b = self.body;
        let total = self.lines.len() as f32 * self.lh;
        self.sy = self.sy.clamp(0.0, (total - b.h).max(0.0));
        self.sx = self.sx.clamp(0.0, (longest - b.w + 2.0 * self.adv).max(0.0));
        let first = (self.sy / self.lh).floor() as usize;
        let last = (first + (b.h / self.lh).ceil() as usize + 1).min(self.lines.len());
        let sel = self.sel.filter(|(a, z)| a != z).map(|(a, z)| if (a.line, a.col) <= (z.line, z.col) { (a, z) } else { (z, a) });
        let link_hover = hover.and_then(|(hx, hy)| self.link_at(hx, hy));
        d.push_clip(b.x, b.y, b.w, b.h);
        for i in first..last {
            let l = &self.lines[i];
            let ly = b.y + i as f32 * self.lh - self.sy;
            let lx = b.x - self.sx;
            let colx = |byte: usize| lx + vcol(&l.text, byte.min(l.text.len())) as f32 * self.adv;
            if let Some((a, z)) = sel
                && i >= a.line
                && i <= z.line
            {
                let s = if i == a.line { a.col } else { 0 };
                let e = if i == z.line { z.col } else { l.text.len() };
                let x1 = if i < z.line { colx(e) + self.adv * 0.5 } else { colx(e) };
                d.fill(colx(s), ly, (x1 - colx(s)).max(0.0), self.lh, hex(t.accent).with_alpha(0.3));
            }
            let (color, bold, italic) = match l.kind {
                LineKind::Section => (t.accent, true, false),
                LineKind::Row | LineKind::Blank => (t.fg, false, false),
                LineKind::Note => (crate::entity::style::secondary(t), false, true),
                LineKind::Error => (t.err, false, false),
            };
            let tw = longest + 4.0 * self.adv;
            match &l.link {
                Some((r, schema, table)) if r.end <= l.text.len() => {
                    d.text_pt(&l.text[..r.start], lx, ly, tw, self.lh, hex(color), pt, bold, italic);
                    let (x0, x1) = (colx(r.start), colx(r.end));
                    let on = link_hover.as_ref().is_some_and(|h| h.schema == *schema && h.table == *table);
                    d.text_pt(&l.text[r.clone()], x0, ly, tw, self.lh, hex(t.accent), pt, false, false);
                    d.fill(x0, ly + self.lh - 2.0, x1 - x0, 1.0, hex(t.accent).with_alpha(if on { 1.0 } else { 0.5 }));
                    d.text_pt(&l.text[r.end..], x1, ly, tw, self.lh, hex(color), pt, bold, italic);
                }
                _ => d.text_pt(&l.text, lx, ly, tw, self.lh, hex(color), pt, bold, italic),
            }
        }
        d.pop_clip();
        if total > b.h && b.h > 0.0 {
            let th = (b.h * b.h / total).max(18.0);
            let ty = b.y + (b.h - th) * (self.sy / (total - b.h).max(1.0)).min(1.0);
            crate::boundary::ui::widgets::thin_thumb(d, t, x + w, ty, th);
        }
    }
}

impl Explorer {
    /// Parola sotto il punto nell'editor SQL a vista (file `.sql` o console), risolta con il
    /// catalogo già letto della connessione scelta. `None` fuori dal testo o senza catalogo.
    fn table_link_at(&self, x: f32, y: f32) -> Option<CtrlLink> {
        let e = self.editor.as_ref()?;
        let conn = e.sql.as_deref()?.conn.clone()?;
        if !e.over_text(x, y) {
            return None;
        }
        let g = &e.geo;
        if x < g.text.x + g.gutter || g.line_h <= 0.0 || g.cw <= 0.0 {
            return None;
        }
        let line = ((y - g.text.y + e.scroll_y) / g.line_h).floor();
        let text = e.buf.lines.get(line.max(0.0) as usize).filter(|_| line >= 0.0)?;
        let line = line as usize;
        let col = col_floor(text, ((x - g.text.x - g.gutter + e.scroll_x) / g.cw).floor().max(0.0) as usize);
        if col >= text.len() {
            return None;
        }
        let cat = catalog::ready(&conn)?;
        let cat_id = Arc::as_ptr(&cat) as usize;
        if let Some(l) = &self.ctrl_link
            && l.conn == conn
            && l.path == e.path
            && l.cat == cat_id
            && l.line == line
            && (l.start..l.end).contains(&col)
        {
            return Some(l.clone());
        }
        let n = name_at(text, col)?;
        let script = self.sql_cfg.find(&conn).map_or(crate::entity::sql::Script::Plain, |c| c.engine().script());
        let refs = if n.needs_refs() { refs_at(e, Pos::new(line, col), script) } else { Vec::new() };
        let target = resolve_name(&cat, &n, &refs).map(|(schema, table, kind)| Target { schema, table, kind }).or_else(|| {
            // Non nel catalogo letto (cartelle a pagine) ma scritta dove va una tabella: si chiede lo
            // stesso al click. Il punto della query si guarda prima della prima parte del nome.
            let first = text[..n.start].trim_end_matches(|c: char| c == '.' || is_name_char(c)).len();
            let (schema, table) = guess_table(&cat, &n, clause_before(e, Pos::new(line, first), script))?;
            Some(Target { schema, table, kind: ObjKind::Table })
        });
        Some(CtrlLink { conn, path: e.path.clone(), cat: cat_id, line, start: n.start, end: n.end, target })
    }

    /// Ricalcola la parola sottolineata (mouse mosso o `Ctrl` premuto/rilasciato). True se cambia
    /// ciò che si vede.
    pub(super) fn ctrl_link_update(&mut self) -> bool {
        let over_popup = |s: &Self, x: f32, y: f32| s.table_popup.as_ref().is_some_and(|p| p.contains(x, y));
        let next = match self.hover {
            Some((x, y)) if mods().ctrl && self.drag == Drag::None && !over_popup(self, x, y) => self.table_link_at(x, y),
            _ => None,
        };
        let shown = |l: &Option<CtrlLink>| l.as_ref().filter(|l| l.target.is_some()).map(|l| (l.line, l.start, l.end));
        let changed = shown(&next) != shown(&self.ctrl_link);
        self.ctrl_link = next;
        changed
    }

    /// `Ctrl` premuto o rilasciato (da `App`): true se va ridisegnato.
    pub fn ctrl_changed(&mut self) -> bool {
        self.visible && self.ctrl_link_update()
    }

    /// Rettangolo della parola sottolineata, se è una tabella nota e il testo è ancora quello.
    fn ctrl_link_rect(&self) -> Option<Rect> {
        let l = self.ctrl_link.as_ref().filter(|l| l.target.is_some())?;
        let e = self.editor.as_ref().filter(|e| e.path == l.path)?;
        let text = e.buf.lines.get(l.line)?;
        if l.end > text.len() || !text.is_char_boundary(l.start) || !text.is_char_boundary(l.end) {
            return None;
        }
        let g = &e.geo;
        let left = g.text.x + g.gutter;
        let x0 = (left - e.scroll_x + vcol(text, l.start) as f32 * g.cw).max(left);
        let x1 = left - e.scroll_x + vcol(text, l.end) as f32 * g.cw;
        let y = g.text.y + l.line as f32 * g.line_h - e.scroll_y;
        (x1 > x0 && y + g.line_h > g.text.y && y < g.text.y + g.text.h).then(|| Rect::new(x0, y, x1 - x0, g.line_h))
    }

    /// Cursore a manina sulla parola sottolineata.
    pub(super) fn ctrl_link_cursor(&self, x: f32, y: f32) -> bool {
        mods().ctrl && self.ctrl_link_rect().is_some_and(|r| r.contains(x, y))
    }

    /// `Ctrl+click` nell'editor SQL: apre il popup della tabella sotto il mouse. True se c'era.
    pub(super) fn ctrl_click(&mut self, x: f32, y: f32) -> bool {
        let m = mods();
        if !m.ctrl || m.shift || m.alt {
            return false;
        }
        let Some(link) = self.table_link_at(x, y) else { return false };
        let Some(target) = link.target.clone() else { return false };
        self.ctrl_link = Some(link);
        let anchor = self.ctrl_link_rect().unwrap_or(Rect::new(x, y, 0.0, 0.0));
        let l = self.ctrl_link.take().expect("appena messa");
        self.close_completion();
        self.table_popup = Some(TablePopup::new(l.conn, l.path, target, anchor));
        self.focus = true;
        self.table_popup_load();
        true
    }

    /// Mostra la tabella del popup: dalla cache se c'è, altrimenti la chiede (una volta).
    fn table_popup_load(&mut self) {
        let Some(p) = self.table_popup.as_mut() else { return };
        let (conn, schema, table) = (p.conn.clone(), p.target.schema.clone(), p.target.table.clone());
        if let Some(Ok(info)) = catalog::table_info(&conn, &schema, &table) {
            p.show(Some(Ok(info)));
            return;
        }
        p.show(None);
        let Some(cfg) = self.sql_cfg.find(&conn).cloned() else {
            p.show(Some(Err(tr("connessione non aperta").into())));
            return;
        };
        let ask = self.win.map(|w| (w, self.theme));
        SchemaView::load(&cfg, Branch::TableInfo { schema, table }, ask);
        // Non chiesta (password non data, connessione chiusa): il motivo arriva subito.
        self.table_popup_arrived();
    }

    /// Dati arrivati (`Wake::Sql`): se il popup aspetta la sua tabella, la mostra.
    pub(super) fn table_popup_arrived(&mut self) {
        let Some(p) = self.table_popup.as_mut().filter(|p| p.loading) else { return };
        if let Some(res) = catalog::table_info(&p.conn, &p.target.schema, &p.target.table) {
            p.show(Some(res));
        }
    }

    /// Click con il popup aperto: dentro lo gestisce (true); fuori lo chiude e il click prosegue.
    pub(super) fn table_popup_click(&mut self, x: f32, y: f32) -> bool {
        let Some(p) = self.table_popup.as_mut() else { return false };
        if !p.contains(x, y) {
            self.table_popup = None;
            return false;
        }
        match p.mouse_down(x, y, mods().shift) {
            Click::None => {}
            Click::Close => self.table_popup = None,
            Click::Back => {
                if p.go_back() {
                    self.table_popup_load();
                }
            }
            Click::Open(mut t) => {
                // Tipo vero se la tabella è nel catalogo letto.
                if let Some(cat) = catalog::ready(&p.conn)
                    && let Some((_, o)) = cat.find_table(Some(&t.schema), &t.table)
                {
                    t.kind = o.kind;
                }
                p.open(t);
                self.table_popup_load();
            }
            Click::Capture => {
                self.drag = Drag::TablePopup;
                self.capture();
            }
        }
        self.focus = true;
        true
    }

    /// Selezione trascinata nel popup.
    pub(super) fn table_popup_drag(&mut self, x: f32, y: f32) {
        if let Some(p) = self.table_popup.as_mut() {
            p.drag(x, y);
        }
    }

    pub(super) fn table_popup_over(&self, x: f32, y: f32) -> bool {
        self.table_popup.as_ref().is_some_and(|p| p.contains(x, y))
    }

    /// Tasto con il popup aperto: `Some` come per [`Explorer::key`] se l'ha gestito.
    pub(super) fn table_popup_key(&mut self, vk: u16) -> Option<bool> {
        let p = self.table_popup.as_mut()?;
        let m = mods();
        match p.key(vk, m.ctrl, m.alt) {
            PKey::Handled => Some(true),
            PKey::Close => {
                self.table_popup = None;
                Some(true)
            }
            PKey::Back => {
                if p.go_back() {
                    self.table_popup_load();
                }
                Some(true)
            }
            PKey::Pass => {
                if !matches!(vk, 0x10 | 0x11 | 0x12 | 0x5B | 0x5C) {
                    self.table_popup = None;
                }
                None
            }
        }
    }

    /// Rotella sul popup (true se il punto è suo).
    pub(super) fn table_popup_wheel(&mut self, x: f32, y: f32, delta: i32, shift: bool) -> bool {
        match self.table_popup.as_mut().filter(|p| p.contains(x, y)) {
            Some(p) => {
                p.wheel(delta, shift);
                true
            }
            None => false,
        }
    }

    pub(super) fn table_popup_cursor(&self, x: f32, y: f32) -> Option<CursorKind> {
        if self.drag == Drag::TablePopup {
            return Some(CursorKind::IBeam);
        }
        self.table_popup.as_ref().filter(|p| p.contains(x, y)).map(|p| p.cursor(x, y))
    }

    pub(super) fn table_popup_hover_key(&self, x: f32, y: f32) -> Option<u32> {
        self.table_popup.as_ref().filter(|p| p.contains(x, y)).map(|p| 5_000_000 + p.hover_key(x, y))
    }

    /// Sottolineatura della parola sotto il mouse con `Ctrl` premuto.
    pub(super) fn draw_ctrl_link(&self, d: &mut Draw, t: &Theme) {
        if !mods().ctrl {
            return;
        }
        let (Some(r), Some(e)) = (self.ctrl_link_rect(), self.editor.as_ref()) else { return };
        let g = &e.geo;
        let left = g.text.x + g.gutter;
        d.push_clip(left, g.text.y, (g.text.x + g.text.w - left).max(0.0), g.text.h);
        d.fill(r.x, r.y, r.w, r.h, hex(t.accent).with_alpha(0.12));
        d.fill(r.x, r.y + r.h - 2.0, r.w, 1.0, hex(t.accent));
        d.pop_clip();
    }

    /// Disegna il popup (chiuso se il documento o la connessione non sono più quelli).
    pub(super) fn draw_table_popup(&mut self, d: &mut Draw, t: &Theme) {
        let Some(p) = self.table_popup.as_ref() else { return };
        let same = self.editor.as_ref().is_some_and(|e| e.path == p.path && e.sql.as_deref().and_then(|s| s.conn.as_deref()) == Some(p.conn.as_str()));
        let Some(bounds) = self.doc_rect().filter(|_| same && self.focus) else {
            self.table_popup = None;
            if self.drag == Drag::TablePopup {
                self.drag = Drag::None;
            }
            return;
        };
        let hover = self.hover;
        if let Some(p) = self.table_popup.as_mut() {
            p.draw(d, t, bounds, hover);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::sql_table_info::{ColumnInfo, ConsKind, Constraint};

    fn popup() -> TablePopup {
        let t = Target { schema: "main".into(), table: "ordini".into(), kind: ObjKind::Table };
        let mut p = TablePopup::new("c".into(), PathBuf::from("q.sql"), t, Rect::new(10.0, 10.0, 40.0, 16.0));
        let info = TableInfo {
            schema: "main".into(),
            table: "ordini".into(),
            columns: Ok(vec![ColumnInfo { name: "cliente".into(), type_name: "int".into(), nullable: Some(true), default: None, pk: false }]),
            constraints: Ok(vec![Constraint {
                name: "fk".into(),
                kind: ConsKind::Foreign,
                columns: vec!["cliente".into()],
                ref_schema: String::new(),
                ref_table: "clienti".into(),
                ref_columns: vec!["id".into()],
                condition: String::new(),
            }]),
            indexes: Ok(Vec::new()),
            triggers: None,
        };
        p.show(Some(Ok(Arc::new(info))));
        // Geometria come dopo un disegno: corpo da (0, 0), 10 DIP per carattere, 20 per riga.
        p.rect = Rect::new(0.0, -30.0, 600.0, 400.0);
        p.body = Rect::new(0.0, 0.0, 600.0, 300.0);
        p.adv = 10.0;
        p.lh = 20.0;
        p
    }

    #[test]
    fn links_selection_back_and_keys() {
        let mut p = popup();
        assert!(p.loading == false && p.title() == "main.ordini · tabella");
        // Riga della chiave esterna: click sul nome della tabella a cui punta.
        let row = p.lines.iter().position(|l| l.link.is_some()).unwrap();
        let l = &p.lines[row];
        let r = l.link.as_ref().unwrap().0.clone();
        let x = vcol(&l.text, r.start) as f32 * 10.0 + 5.0;
        let y = row as f32 * 20.0 + 5.0;
        assert_eq!(p.mouse_down(x, y, false), Click::Open(Target { schema: "main".into(), table: "clienti".into(), kind: ObjKind::Table }));
        // Altrove sul testo: selezione; Ctrl+A e il testo copiato.
        assert_eq!(p.mouse_down(0.0, 5.0, false), Click::Capture);
        p.drag(70.0, 5.0);
        assert_eq!(p.text(), "Colonne");
        assert_eq!(p.key(0x41, true, false), PKey::Handled);
        assert!(p.text().starts_with("Colonne (1)\n"));
        p.sel = None;
        assert!(p.text().starts_with("main.ordini · tabella\n\nColonne (1)\n"));
        // Indietro: solo dopo aver aperto un'altra tabella.
        assert_eq!(p.key(0x08, false, false), PKey::Handled);
        p.open(Target { schema: "main".into(), table: "clienti".into(), kind: ObjKind::Table });
        assert_eq!(p.key(0x08, false, false), PKey::Back);
        assert!(p.go_back() && p.target.table == "ordini" && !p.go_back());
        assert_eq!((p.key(0x1B, false, false), p.key(0x11, false, false), p.key(0x41, false, false)), (PKey::Close, PKey::Pass, PKey::Pass));
        p.show(None);
        assert!(p.loading && p.lines.len() == 1);
        p.show(Some(Err("ORA-00942: tabella inesistente".into())));
        assert_eq!(p.lines[0].kind, LineKind::Error);
    }

    #[test]
    fn floor_columns() {
        assert_eq!(col_floor("abc", 0), 0);
        assert_eq!(col_floor("abc", 2), 2);
        assert_eq!(col_floor("abc", 3), 3);
        assert_eq!(col_floor("àbc", 1), 2);
    }
}
