//! Viste del pannello «Risultati» oltre la griglia: visualizzatore di valore (pannello a destra:
//! JSON/XML indentati ed evidenziati, testo con a capo, binari in esadecimale), vista record (la
//! riga corrente in verticale «colonna → valore») e modalità testo (tabella a passo fisso).
//! La formattazione è in src/entity/sql_view.rs, l'evidenziazione in src/entity/text/syntax.rs.

use super::{BAR, Out, ROW_H, Scroll, SqlPanel};
use crate::boundary::ui::scrollbar::Bar;
use crate::boundary::ui::widgets;
use crate::entity::style;
use crate::boundary::platform::gfx::{Draw, Font, hex};
use crate::entity::i18n::{fill, tr};
use crate::entity::layout::Rect;
use crate::entity::sql::{Column, cell_display};
use crate::entity::sql_view::{self as sv, ValueKind};
use crate::entity::text::buffer::char_cols;
use crate::entity::text::syntax::{self, Lang, State};
use crate::entity::theme::Theme;
use std::ops::Range;

/// Intestazione del visualizzatore e della vista record.
pub(super) const TOP_H: f32 = 26.0;

/// Pulsanti del visualizzatore.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum VBtn {
    Copy,
    Close,
}

/// Visualizzatore di valore: il valore della cella corrente, formattato una volta e spezzato
/// in righe secondo la larghezza.
#[derive(Default)]
pub(super) struct Viewer {
    /// Cella mostrata: (scheda, riga nel risultato, colonna).
    key: Option<(usize, usize, usize)>,
    kind: Option<ValueKind>,
    /// Valore originale (per la copia).
    raw: Option<String>,
    title: String,
    lines: Vec<String>,
    /// Stato dell'evidenziazione all'inizio di ogni riga.
    states: Vec<State>,
    /// Righe a video: (riga, byte) per una larghezza in colonne.
    wrapped: (usize, Vec<(usize, Range<usize>)>),
    scroll: f32,
    btns: Vec<(Rect, VBtn)>,
}

/// Cella del visualizzatore: (scheda, riga, colonna), colonna, valore (`Some(None)` = NULL).
type ViewerCell<'a> = (Option<(usize, usize, usize)>, Option<&'a Column>, Option<Option<&'a str>>);

impl Viewer {
    pub(super) fn scroll(&mut self, dy: f32) {
        self.scroll = (self.scroll + dy).max(0.0);
    }

    pub(super) fn set_scroll(&mut self, v: f32) {
        self.scroll = v.max(0.0);
    }

    pub(super) fn hover_key(&self, x: f32, y: f32) -> u32 {
        self.btns.iter().position(|(r, _)| r.contains(x, y)).map_or(0, |k| k as u32 + 1)
    }

    fn lang(&self) -> Lang {
        match self.kind {
            Some(ValueKind::Json) => Lang::Json,
            Some(ValueKind::Xml) => Lang::Html,
            _ => Lang::Plain,
        }
    }

    /// Prepara il valore della cella `key` (se è cambiata).
    fn load(&mut self, key: Option<(usize, usize, usize)>, col: Option<&Column>, value: Option<Option<&str>>) {
        if key == self.key && self.kind.is_some() {
            return;
        }
        self.key = key;
        self.scroll = 0.0;
        self.wrapped = (0, Vec::new());
        let (Some(col), Some(value)) = (col, value) else {
            self.kind = Some(ValueKind::Null);
            self.raw = None;
            self.title = String::new();
            self.lines = vec![tr("Seleziona una cella").to_string()];
            self.states = vec![State::Normal];
            return;
        };
        let kind = sv::value_kind(value, col.class);
        let text = value.map_or_else(|| "NULL".to_string(), |v| sv::value_text(v, kind));
        let what = match kind {
            ValueKind::Null => "NULL",
            ValueKind::Json => "JSON",
            ValueKind::Xml => "XML",
            ValueKind::Binary => tr("binario"),
            ValueKind::Text => tr("testo"),
        };
        let chars = value.map_or(0, |v| v.chars().count());
        let cut = value.is_some_and(|v| v.ends_with('…'));
        self.title = format!("{} · {} · {what} · {}{}", col.name, col.type_name, fill("{} caratteri", &[&chars.to_string()]), if cut { tr(" (troncato dal limite per cella)") } else { "" });
        self.kind = Some(kind);
        self.raw = value.map(str::to_string);
        self.lines = text.split('\n').map(|l| l.replace('\t', "    ")).collect();
        let lang = self.lang();
        let mut st = State::Normal;
        self.states = Vec::with_capacity(self.lines.len());
        for l in &self.lines {
            self.states.push(st);
            st = syntax::highlight(lang, l, st).1;
        }
    }

    /// Disegna il visualizzatore in `r` per la cella `key` (colonna e valore originale).
    /// `t` è il tema dell'app ed `et` il tema dell'editor (palette di sintassi).
    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw(&mut self, d: &mut Draw, r: Rect, t: &Theme, et: &Theme, hover: Option<(f32, f32)>, key: Option<(usize, usize, usize)>, col: Option<&Column>, value: Option<Option<&str>>) -> Option<Bar> {
        self.load(key, col, value);
        self.btns.clear();
        d.push_clip(r.x, r.y, r.w, r.h);
        let o = widgets::tones(t);
        d.fill(r.x, r.y, r.w, r.h, hex(t.bg));
        // Intestazione in tono `raised` come quella della griglia: titolo, Copia, ✕.
        d.fill(r.x + 1.0, r.y, r.w - 1.0, TOP_H, hex(o.raised));
        widgets::rule(d, t, r.x + 1.0, r.y + TOP_H - 1.0, r.w - 1.0, 1.0);
        widgets::rule(d, t, r.x, r.y, 1.0, r.h);
        let hovered = |b: &Rect| hover.is_some_and(|(x, y)| b.contains(x, y));
        let close = Rect::new(r.x + r.w - 28.0, r.y + 3.0, 24.0, TOP_H - 6.0);
        let cw = widgets::button_icon_w(d, "Copia", false).max(64.0);
        let copy = Rect::new(close.x - cw - 4.0, close.y, cw, close.h);
        for (b, kind) in [(copy, VBtn::Copy), (close, VBtn::Close)] {
            match kind {
                VBtn::Copy => {
                    widgets::draw_button_icon(d, t, b, crate::entity::style::glyph::COPY, "Copia", widgets::Style::Normal, true, hovered(&b), false);
                }
                VBtn::Close => widgets::close_button(d, t, b, hovered(&b)),
            }
            self.btns.push((b, kind));
        }
        d.text(&self.title, r.x + 10.0, r.y + 4.0, (copy.x - r.x - 14.0).max(10.0), TOP_H, hex(crate::entity::style::secondary(t)), Font::Ui);
        // Corpo a passo fisso, con a capo.
        let pt = d.r.font_size();
        let (adv, ch) = d.r.mono_metrics_pt(pt);
        let adv = adv.max(1.0);
        let lh = (ch * 1.2).ceil();
        let body = Rect::new(r.x + 10.0, r.y + TOP_H + 4.0, (r.w - 20.0).max(10.0), (r.h - TOP_H - 6.0).max(0.0));
        let cols = ((body.w - 8.0) / adv).floor().max(8.0) as usize;
        if self.wrapped.0 != cols {
            let rows: Vec<(usize, Range<usize>)> = self.lines.iter().enumerate().flat_map(|(i, l)| sv::wrap_line(l, cols).into_iter().map(move |r| (i, r))).collect();
            self.wrapped = (cols, rows);
        }
        let total = self.wrapped.1.len();
        let max = (total as f32 * lh - body.h + lh).max(0.0);
        self.scroll = self.scroll.clamp(0.0, max);
        let first = (self.scroll / lh).floor() as usize;
        let last = (first + (body.h / lh).ceil() as usize + 1).min(total);
        let lang = self.lang();
        let muted = self.kind == Some(ValueKind::Null);
        d.push_clip(body.x, body.y, body.w, body.h);
        for vi in first..last {
            let (li, range) = self.wrapped.1[vi].clone();
            let line = &self.lines[li];
            let y = body.y + vi as f32 * lh - self.scroll;
            if muted {
                d.text_pt(&line[range], body.x, y, body.w, lh, hex(crate::entity::style::secondary(t)), pt, false, true);
                continue;
            }
            let (spans, _) = syntax::highlight(lang, line, self.states[li]);
            for (s, e, tok) in syntax::runs(line, &spans) {
                let (s, e) = (s.max(range.start), e.min(range.end));
                if s >= e {
                    continue;
                }
                let x = body.x + line[range.start..s].chars().map(char_cols).sum::<usize>() as f32 * adv;
                let (bold, italic) = syntax::style(tok);
                d.text_pt(&line[s..e], x, y, body.w, lh, hex(syntax::palette_color(&et.syntax, t.fg, tok)), pt, bold, italic);
            }
        }
        d.pop_clip();
        d.pop_clip();
        Bar::new(true, Rect::new(r.x + r.w - BAR, body.y, BAR, body.h), body.h, max, self.scroll)
    }
}

impl SqlPanel {
    /// Click nel visualizzatore: Copia (valore originale intero) o chiudi.
    pub(super) fn viewer_click(&mut self, x: f32, y: f32) -> Out {
        match self.viewer.btns.iter().find(|(r, _)| r.contains(x, y)).map(|(_, b)| *b) {
            Some(VBtn::Copy) => {
                self.clipboard_copy(self.viewer.raw.as_deref().unwrap_or(""));
            }
            Some(VBtn::Close) => self.viewer_open = false,
            None => {}
        }
        Out::None
    }

    /// Cella del visualizzatore: (scheda, riga nel risultato, colonna), colonna e valore.
    pub(super) fn viewer_cell(&self) -> ViewerCell<'_> {
        let Some(tb) = self.current() else { return (None, None, None) };
        let Some(s) = tb.sel.filter(|s| s.cur.0 < tb.n()) else { return (None, None, None) };
        let row = tb.view.row(s.cur.0);
        let col = tb.rs.columns.get(s.cur.1);
        let value = tb.rs.rows.get(row).and_then(|r| r.get(s.cur.1)).map(|v| v.as_deref());
        (Some((self.tab, row, s.cur.1)), col, value)
    }

    /// Larghezza della colonna dei nomi nella vista record.
    fn record_name_w(&self, d: &Draw, g: Rect) -> f32 {
        let Some(tb) = self.current() else { return 0.0 };
        let longest = tb.rs.columns.iter().map(|c| d.r.ui_text_width(&c.name)).fold(0.0f32, f32::max);
        (longest + 24.0).clamp(100.0, (g.w * 0.4).max(100.0))
    }

    /// Vista record: la riga corrente in verticale, un campo per riga (intestazione `raised`,
    /// fili `border`, campo scelto `selected`, `hoverPane` sotto il mouse).
    pub(super) fn draw_record(&mut self, d: &mut Draw, g: Rect, t: &Theme, hover: Option<(f32, f32)>, focused: bool) {
        self.geo.num_w = 0.0;
        let name_w = self.record_name_w(d, g);
        let cw = (d.r.ui_text_width("0000000000") / 10.0).max(4.0);
        let hot = hover.and_then(|(x, y)| self.hover_row(x, y));
        let keys = focused && self.grid_focus;
        let o = widgets::tones(t);
        let line = hex(o.border);
        let tab = self.tab;
        let tb = &mut self.tabs[tab];
        let n = tb.n();
        let m = tb.rs.columns.len();
        d.fill(g.x, g.y, g.w, TOP_H, hex(o.raised));
        d.fill(g.x, g.y + TOP_H - 1.0, g.w, 1.0, line);
        if n == 0 || m == 0 {
            d.ui_text("Nessuna riga", g.x + 12.0, g.y + 4.0, 300.0, 18.0, hex(crate::entity::style::secondary(t)));
            return;
        }
        let s = tb.sel.unwrap_or_default();
        let r = s.cur.0.min(n - 1);
        let field = s.cur.1.min(m - 1);
        let head = fill("Record {} di {}", &[&(r + 1).to_string(), &n.to_string()]);
        d.text(&head, g.x + 12.0, g.y + 4.0, 200.0, 18.0, hex(t.fg), Font::Ui);
        let hint = "← → record  ·  ↑ ↓ campo  ·  Invio valore  ·  Esc griglia";
        let hw = d.r.ui_text_width(hint);
        d.ui_text(hint, (g.x + g.w - hw - 12.0).max(g.x + 180.0), g.y + 4.0, hw + 4.0, 18.0, hex(crate::entity::style::secondary(t)));
        let body = Rect::new(g.x, g.y + TOP_H, g.w, (g.h - TOP_H).max(0.0));
        let max = (m as f32 * ROW_H - body.h + 4.0).max(0.0);
        tb.rec_y = tb.rec_y.clamp(0.0, max);
        let bar = Bar::new(true, Rect::new(body.x + body.w - BAR, body.y, BAR, body.h), body.h, max, tb.rec_y);
        let row = &tb.rs.rows[tb.view.row(r)];
        d.push_clip(body.x, body.y, body.w, body.h);
        let first = (tb.rec_y / ROW_H).floor() as usize;
        let last = (first + (body.h / ROW_H).ceil() as usize + 1).min(m);
        for k in first..last {
            let y = body.y + k as f32 * ROW_H - tb.rec_y;
            if k == field {
                d.fill(body.x, y, body.w, ROW_H, hex(o.selected));
                if keys {
                    // Barretta d'accento come nelle righe d'elenco: i risultati hanno la tastiera.
                    let a = style::list_accent(Rect::new(body.x, y, body.w, ROW_H));
                    d.fill_round(a.x, a.y, a.w, a.h, a.w / 2.0, hex(t.accent));
                }
            } else if hot == Some(k) {
                d.fill(body.x, y, body.w, ROW_H, hex(o.hover_pane));
            } else if k % 2 == 1 {
                d.fill(body.x, y, body.w, ROW_H, hex(t.surface).with_alpha(0.25));
            }
            let c = &tb.rs.columns[k];
            d.text(&c.name, body.x + 12.0, y + 2.0, name_w - 16.0, ROW_H, hex(t.fg), Font::Ui);
            let vx = body.x + name_w;
            let vw = (body.w - name_w - 12.0).max(10.0);
            match row.get(k).and_then(|v| v.as_deref()) {
                None => d.text("NULL", vx, y + 2.0, vw, ROW_H, hex(crate::entity::style::secondary(t)).with_alpha(0.8), Font::Ui),
                Some(v) => {
                    let max_chars = (vw / cw).floor().max(1.0) as usize;
                    d.text(&cell_display(v, max_chars), vx, y + 2.0, vw, ROW_H, hex(t.fg), Font::Ui);
                }
            }
            d.fill(body.x + name_w - 8.0, y, 1.0, ROW_H, line);
            d.fill(body.x, y + ROW_H - 1.0, body.w, 1.0, line);
        }
        d.pop_clip();
        self.bars.extend(bar.map(|b| (Scroll::Record, true, b)));
    }

    /// Click nella vista record: sceglie il campo.
    pub(super) fn record_click(&mut self, _x: f32, y: f32) {
        let g = self.geo.grid;
        let tab = self.tab;
        let Some(tb) = self.tabs.get_mut(tab) else { return };
        let m = tb.rs.columns.len();
        if y < g.y + TOP_H || m == 0 || tb.n() == 0 {
            return;
        }
        let k = (((y - g.y - TOP_H + tb.rec_y) / ROW_H).floor().max(0.0) as usize).min(m - 1);
        let mut s = tb.sel.unwrap_or_default();
        s.cur.1 = k;
        s.anchor = s.cur;
        s.kind = super::SelKind::Cells;
        tb.sel = Some(s);
    }

    /// Tasti della vista record: ←/→ record precedente/successivo, ↑/↓ campo, Home/Fine.
    pub(super) fn record_key(&mut self, vk: u16) -> bool {
        let g = self.geo.grid;
        let tab = self.tab;
        let Some(tb) = self.tabs.get_mut(tab) else { return false };
        let (n, m) = (tb.n(), tb.rs.columns.len());
        if n == 0 || m == 0 {
            return true;
        }
        let s = tb.sel.unwrap_or_default();
        let (r, c) = (s.cur.0.min(n - 1), s.cur.1.min(m - 1));
        let to = match vk {
            0x25 | 0x21 => (r.saturating_sub(1), c),
            0x27 | 0x22 => ((r + 1).min(n - 1), c),
            0x26 => (r, c.saturating_sub(1)),
            0x28 => (r, (c + 1).min(m - 1)),
            0x24 => (r, 0),
            0x23 => (r, m - 1),
            _ => return false,
        };
        tb.sel = Some(super::Sel { kind: super::SelKind::Cells, anchor: to, cur: to });
        // Campo visibile.
        let view_h = (g.h - TOP_H).max(ROW_H);
        let top = to.1 as f32 * ROW_H;
        if top < tb.rec_y {
            tb.rec_y = top;
        } else if top + ROW_H > tb.rec_y + view_h {
            tb.rec_y = top + ROW_H - view_h;
        }
        true
    }

    /// Modalità testo: il risultato (righe caricate, nell'ordine mostrato) come tabella di testo.
    pub(super) fn draw_text_mode(&mut self, d: &mut Draw, g: Rect, t: &Theme) {
        self.geo.num_w = 0.0;
        let tab = self.tab;
        let tb = &mut self.tabs[tab];
        let key = (tb.rs.rows.len(), tb.view_gen);
        if tb.text.as_ref().is_none_or(|(k, _)| *k != key) {
            let rows = tb.view.rows(0..tb.n());
            let text = sv::text_table(&tb.rs, &rows, 0..tb.rs.columns.len());
            tb.text = Some((key, text.lines().map(str::to_string).collect()));
        }
        let Some((_, lines)) = &tb.text else { return };
        let pt = d.r.font_size();
        let (adv, ch) = d.r.mono_metrics_pt(pt);
        let lh = (ch * 1.15).ceil();
        let longest = lines.iter().map(|l| l.chars().count()).max().unwrap_or(0);
        let max_y = (lines.len() as f32 * lh - g.h + lh).max(0.0);
        let max_x = (longest as f32 * adv - g.w + 40.0).max(0.0);
        tb.text_y = tb.text_y.clamp(0.0, max_y);
        tb.text_x = tb.text_x.clamp(0.0, max_x);
        let vbar = Bar::new(true, Rect::new(g.x + g.w - BAR, g.y, BAR, g.h), g.h, max_y, tb.text_y);
        let hbar = Bar::new(false, Rect::new(g.x, g.y + g.h - BAR, g.w, BAR), g.w, max_x, tb.text_x);
        d.push_clip(g.x, g.y, g.w, g.h);
        let first = (tb.text_y / lh).floor() as usize;
        let last = (first + (g.h / lh).ceil() as usize + 1).min(lines.len());
        // Si disegnano solo le colonne visibili (righe lunghe con molte colonne).
        let skip = (tb.text_x / adv).floor() as usize;
        let take = (g.w / adv).ceil() as usize + 2;
        for (i, line) in lines.iter().enumerate().take(last).skip(first) {
            let y = g.y + 6.0 + i as f32 * lh - tb.text_y;
            let part: String = line.chars().skip(skip).take(take).collect();
            let x = g.x + 10.0 - (tb.text_x - skip as f32 * adv);
            d.text_pt(&part, x, y, g.w + 2.0 * adv, lh, hex(t.fg), pt, false, false);
        }
        d.pop_clip();
        self.bars.extend(vbar.map(|b| (Scroll::Text, true, b)));
        self.bars.extend(hbar.map(|b| (Scroll::Text, false, b)));
    }
}
