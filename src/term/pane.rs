//! Stato VT di un pane: un `Terminal` libghostty-vt alimentato dall'output della ConPTY,
//! e una cache di righe già pronte per il disegno (span di stile uniforme).
//!
//! I tipi libghostty-vt sono `!Send`: tutti i pane vivono sul thread UI.

use libghostty_vt::render::{CellIterator, CursorVisualStyle, Dirty, RowIterator};
use libghostty_vt::screen::CellWide;
use super::osc::{OscScanner, Report};
use libghostty_vt::style::{RgbColor, Underline};
use libghostty_vt::terminal::{ColorScheme, SizeReportSize};
use libghostty_vt::{RenderState, Terminal, TerminalOptions};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

pub const FLAG_BOLD: u8 = 1;
pub const FLAG_ITALIC: u8 = 2;
pub const FLAG_UNDERLINE: u8 = 4;
pub const FLAG_STRIKE: u8 = 8;
pub const FLAG_FAINT: u8 = 16;

/// Sequenza di celle contigue con lo stesso stile.
#[derive(Clone, Debug, PartialEq)]
pub struct Span {
    pub col: u16,
    /// Larghezza in celle (2 per caratteri larghi).
    pub cols: u16,
    pub text: String,
    pub fg: RgbColor,
    /// `None` = sfondo predefinito del terminale (non serve disegnarlo).
    pub bg: Option<RgbColor>,
    pub flags: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CursorShape {
    Block,
    BlockHollow,
    Bar,
    Underline,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CursorInfo {
    pub x: u16,
    pub y: u16,
    pub shape: CursorShape,
    pub color: Option<RgbColor>,
    pub wide: bool,
}

pub struct VtPane {
    term: Terminal<'static, 'static>,
    render: RenderState<'static>,
    rows_it: RowIterator<'static>,
    cells_it: CellIterator<'static>,
    replies: Rc<RefCell<Vec<u8>>>,
    title_changed: Rc<Cell<bool>>,
    bell: Rc<Cell<bool>>,
    /// Griglia e dimensione della cella in pixel, per le risposte a `CSI 14/16/18 t`.
    size_report: Rc<Cell<SizeReportSize>>,
    /// Tema scuro, per la risposta a `CSI ? 996 n`.
    dark: Rc<Cell<bool>>,
    osc: OscScanner,
    /// Righe pronte per il disegno, aggiornate solo dove sporche.
    pub lines: Vec<Vec<Span>>,
    pub cursor: Option<CursorInfo>,
    pub fg: RgbColor,
    pub bg: RgbColor,
    pub title: String,
    cols: u16,
    rows: u16,
    /// Coda di `\x1b[?9001` spezzata a cavallo di due chunk.
    pending_tail: Vec<u8>,
    scratch: String,
    force_full: bool,
}

/// Esito di un `feed`.
#[derive(Default, Debug)]
pub struct FeedResult {
    /// Risposte del terminale (DA, DSR, colori, dimensioni...) da scrivere nell'input del pane.
    pub replies: Vec<u8>,
    pub title_changed: bool,
    pub bell: bool,
    /// Cartella corrente (OSC 7 / 9;9) e stato agente (OSC 7501) trovati nell'output.
    pub reports: Vec<Report>,
}

impl VtPane {
    pub fn new(cols: u16, rows: u16, scrollback: usize) -> libghostty_vt::error::Result<Self> {
        let cols = cols.max(1);
        let rows = rows.max(1);
        let mut term = Terminal::new(TerminalOptions { cols, rows, max_scrollback: scrollback })?;
        let replies: Rc<RefCell<Vec<u8>>> = Rc::default();
        let title_changed: Rc<Cell<bool>> = Rc::default();
        let bell: Rc<Cell<bool>> = Rc::default();
        let size_report = Rc::new(Cell::new(SizeReportSize { rows, columns: cols, cell_width: 8, cell_height: 16 }));
        let dark = Rc::new(Cell::new(true));
        {
            let r = replies.clone();
            term.on_pty_write(move |_, data: &[u8]| r.borrow_mut().extend_from_slice(data))?;
            let t = title_changed.clone();
            term.on_title_changed(move |_| t.set(true))?;
            let b = bell.clone();
            term.on_bell(move |_| b.set(true))?;
            term.on_xtversion(|_| Some(concat!("spritzer ", env!("CARGO_PKG_VERSION"))))?;
            let s = size_report.clone();
            term.on_size(move |_| Some(s.get()))?;
            let d = dark.clone();
            term.on_color_scheme(move |_| Some(if d.get() { ColorScheme::Dark } else { ColorScheme::Light }))?;
        }
        Ok(Self {
            term,
            render: RenderState::new()?,
            rows_it: RowIterator::new()?,
            cells_it: CellIterator::new()?,
            replies,
            title_changed,
            bell,
            size_report,
            dark,
            osc: OscScanner::default(),
            lines: vec![Vec::new(); rows as usize],
            cursor: None,
            fg: RgbColor { r: 0xdd, g: 0xdd, b: 0xdd },
            bg: RgbColor { r: 0x1e, g: 0x1e, b: 0x2e },
            title: String::new(),
            cols,
            rows,
            pending_tail: Vec::new(),
            scratch: String::new(),
            force_full: false,
        })
    }

    pub fn size(&self) -> (u16, u16) {
        (self.cols, self.rows)
    }

    pub fn set_default_colors(&mut self, fg: RgbColor, bg: RgbColor) {
        let _ = self.term.set_default_fg_color(Some(fg));
        let _ = self.term.set_default_bg_color(Some(bg));
    }

    /// Applica tema: colori predefiniti, cursore e i 16 colori ANSI (gli altri 240 restano standard).
    pub fn apply_theme(&mut self, fg: RgbColor, bg: RgbColor, cursor: RgbColor, ansi: &[RgbColor; 16]) {
        self.set_default_colors(fg, bg);
        self.dark.set((fg.r as u32 * 299 + fg.g as u32 * 587 + fg.b as u32 * 114) > (bg.r as u32 * 299 + bg.g as u32 * 587 + bg.b as u32 * 114));
        let _ = self.term.set_default_cursor_color(Some(cursor));
        if let Ok(mut palette) = self.term.default_color_palette() {
            palette.0[..16].copy_from_slice(ansi);
            let _ = self.term.set_default_color_palette(Some(palette));
        }
        // Forza il ridisegno completo con i nuovi colori.
        self.lines.iter_mut().for_each(Vec::clear);
        self.force_full = true;
    }

    /// Alimenta il terminale con byte dello stream (output del programma).
    pub fn feed(&mut self, data: &[u8]) -> FeedResult {
        let mut reports = Vec::new();
        self.osc.feed(data, &mut reports);
        let mut buf = std::mem::take(&mut self.pending_tail);
        buf.extend_from_slice(data);
        let keep = strip_win32_input_mode(&mut buf);
        let split = buf.len() - keep;
        self.term.vt_write(&buf[..split]);
        self.pending_tail = buf[split..].to_vec();

        let res = FeedResult {
            replies: std::mem::take(&mut *self.replies.borrow_mut()),
            title_changed: self.title_changed.replace(false),
            bell: self.bell.replace(false),
            reports,
        };
        if res.title_changed {
            self.title = self.term.title().unwrap_or_default().to_string();
        }
        res
    }

    pub fn resize(&mut self, cols: u16, rows: u16, cell_w: u32, cell_h: u32) -> FeedResult {
        let cols = cols.max(1);
        let rows = rows.max(1);
        self.size_report.set(SizeReportSize { rows, columns: cols, cell_width: cell_w, cell_height: cell_h });
        if (cols, rows) != (self.cols, self.rows) {
            let _ = self.term.resize(cols, rows, cell_w, cell_h);
            self.cols = cols;
            self.rows = rows;
            self.lines.resize(rows as usize, Vec::new());
        }
        FeedResult { replies: std::mem::take(&mut *self.replies.borrow_mut()), ..Default::default() }
    }

    /// Scorre lo scrollback. Lo spostamento del viewport non marca le righe come sporche
    /// nel render state, quindi forziamo un ridisegno completo.
    pub fn scroll(&mut self, delta_rows: isize) {
        self.term.scroll_viewport(libghostty_vt::terminal::ScrollViewport::Delta(delta_rows));
        self.force_full = true;
    }

    pub fn scroll_to_bottom(&mut self) {
        if self.is_scrolled() {
            self.term.scroll_viewport(libghostty_vt::terminal::ScrollViewport::Bottom);
            self.force_full = true;
        }
    }

    /// True se il viewport non è in fondo (si sta guardando lo scrollback).
    pub fn is_scrolled(&self) -> bool {
        self.term.scrollbar().is_ok_and(|s| s.offset + s.len < s.total)
    }

    pub fn is_alt_screen(&self) -> bool {
        matches!(self.term.active_screen(), Ok(libghostty_vt::screen::Screen::Alternate))
    }

    pub fn mode(&self, m: libghostty_vt::terminal::Mode) -> bool {
        self.term.mode(m).unwrap_or(false)
    }

    pub fn terminal(&self) -> &Terminal<'static, 'static> {
        &self.term
    }

    /// Aggiorna `lines`/`cursor` dalle righe sporche. Restituisce le righe ridisegnate
    /// (vuoto se niente è cambiato).
    pub fn refresh(&mut self) -> Vec<u16> {
        let mut changed = Vec::new();
        let Ok(snap) = self.render.update(&self.term) else { return changed };
        let forced = std::mem::take(&mut self.force_full);
        let dirty = if forced { Dirty::Full } else { snap.dirty().unwrap_or(Dirty::Full) };
        if dirty == Dirty::Clean {
            return changed;
        }
        if let Ok(c) = snap.colors() {
            self.fg = c.foreground;
            self.bg = c.background;
        }
        let (fg_def, bg_def) = (self.fg, self.bg);

        self.cursor = None;
        if snap.cursor_visible().unwrap_or(false) {
            if let Ok(Some(v)) = snap.cursor_viewport() {
                let shape = match snap.cursor_visual_style() {
                    Ok(CursorVisualStyle::Bar) => CursorShape::Bar,
                    Ok(CursorVisualStyle::Underline) => CursorShape::Underline,
                    Ok(CursorVisualStyle::BlockHollow) => CursorShape::BlockHollow,
                    _ => CursorShape::Block,
                };
                let color = snap.cursor_color().ok().flatten();
                self.cursor = Some(CursorInfo { x: v.x, y: v.y, shape, color, wide: v.at_wide_tail });
            }
        }

        let full = dirty == Dirty::Full;
        let Ok(mut rows) = self.rows_it.update(&snap) else { return changed };
        let mut y: u16 = 0;
        while let Some(row) = rows.next() {
            if full || row.dirty().unwrap_or(true) {
                let mut spans = Vec::new();
                if let Ok(mut cells) = self.cells_it.update(row) {
                    let mut x: u16 = 0;
                    let mut builder = SpanBuilder::default();
                    while let Some(cell) = cells.next() {
                        let col = x;
                        x += 1;
                        let wide = cell.raw_cell().and_then(|c| c.wide()).unwrap_or(CellWide::Narrow);
                        if matches!(wide, CellWide::SpacerTail | CellWide::SpacerHead) {
                            continue;
                        }
                        self.scratch.clear();
                        let _ = cell.graphemes_utf8(&mut self.scratch);
                        let style = if cell.has_styling().unwrap_or(false) { cell.style().ok() } else { None };
                        let mut fg = cell.fg_color().ok().flatten().unwrap_or(fg_def);
                        let mut bg = cell.bg_color().ok().flatten();
                        let mut flags = 0u8;
                        let mut invisible = false;
                        if let Some(s) = style {
                            if s.inverse {
                                let old_bg = bg.unwrap_or(bg_def);
                                bg = Some(fg);
                                fg = old_bg;
                            }
                            if s.bold {
                                flags |= FLAG_BOLD;
                            }
                            if s.italic {
                                flags |= FLAG_ITALIC;
                            }
                            if s.faint {
                                flags |= FLAG_FAINT;
                            }
                            if s.strikethrough {
                                flags |= FLAG_STRIKE;
                            }
                            if s.underline != Underline::None {
                                flags |= FLAG_UNDERLINE;
                            }
                            invisible = s.invisible;
                        }
                        if bg == Some(bg_def) {
                            bg = None;
                        }
                        let text: &str = if self.scratch.is_empty() || invisible { " " } else { &self.scratch };
                        let width = if wide == CellWide::Wide { 2 } else { 1 };
                        builder.push(&mut spans, col, width, text, fg, bg, flags);
                    }
                    builder.finish(&mut spans);
                }
                if let Some(line) = self.lines.get_mut(y as usize) {
                    *line = spans;
                }
                let _ = row.set_dirty(false);
                changed.push(y);
            }
            y += 1;
        }
        let _ = snap.set_dirty(Dirty::Clean);
        changed
    }
}

/// Accorpa celle con lo stesso stile; le celle non ASCII o larghe restano isolate così
/// il renderer le posiziona esattamente sulla griglia (font fallback, emoji).
#[derive(Default)]
struct SpanBuilder {
    cur: Option<Span>,
}

impl SpanBuilder {
    #[allow(clippy::too_many_arguments)]
    fn push(
        &mut self,
        out: &mut Vec<Span>,
        col: u16,
        width: u16,
        text: &str,
        fg: RgbColor,
        bg: Option<RgbColor>,
        flags: u8,
    ) {
        let simple = width == 1 && text.len() == 1 && text.is_ascii();
        if let Some(cur) = &mut self.cur {
            let contiguous = cur.col + cur.cols == col;
            let cur_simple = cur.text.is_ascii() && cur.text.len() == cur.cols as usize;
            if simple && cur_simple && contiguous && cur.fg == fg && cur.bg == bg && cur.flags == flags {
                cur.text.push_str(text);
                cur.cols += 1;
                return;
            }
        }
        self.finish(out);
        self.cur = Some(Span { col, cols: width, text: text.to_string(), fg, bg, flags });
    }

    fn finish(&mut self, out: &mut Vec<Span>) {
        if let Some(mut s) = self.cur.take() {
            // Spazi su sfondo predefinito senza decorazioni: niente da disegnare.
            let decorated = s.flags & (FLAG_UNDERLINE | FLAG_STRIKE) != 0;
            if s.bg.is_none() && !decorated {
                let trimmed = s.text.trim_end_matches(' ');
                if trimmed.is_empty() {
                    return;
                }
                if s.text.is_ascii() && trimmed.len() < s.text.len() {
                    s.cols = trimmed.len() as u16;
                    s.text.truncate(trimmed.len());
                }
            }
            out.push(s);
        }
    }
}

/// ConPTY chiede `CSI ?9001 h/l` (win32-input-mode). Li rimuoviamo e inviamo VT standard,
/// che ConPTY accetta comunque. Restituisce quanti byte finali vanno trattenuti
/// perché potrebbero essere l'inizio di una sequenza spezzata.
fn strip_win32_input_mode(buf: &mut Vec<u8>) -> usize {
    const SEQ: &[u8] = b"\x1b[?9001";
    let mut out = Vec::with_capacity(buf.len());
    let mut i = 0;
    while i < buf.len() {
        if buf[i] == 0x1b {
            let rest = &buf[i..];
            if rest.len() >= SEQ.len() + 1 && rest.starts_with(SEQ) && matches!(rest[SEQ.len()], b'h' | b'l') {
                i += SEQ.len() + 1;
                continue;
            }
            if rest.len() < SEQ.len() + 1 && SEQ.starts_with(&rest[..rest.len().min(SEQ.len())]) {
                // Possibile sequenza incompleta in coda.
                let keep = rest.len();
                out.extend_from_slice(rest);
                *buf = out;
                return keep;
            }
        }
        out.push(buf[i]);
        i += 1;
    }
    *buf = out;
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text_of(p: &VtPane, y: usize) -> String {
        let mut s = String::new();
        for sp in &p.lines[y] {
            while s.chars().count() < sp.col as usize {
                s.push(' ');
            }
            s.push_str(&sp.text);
        }
        s
    }

    #[test]
    fn strips_9001_even_across_chunks() {
        let mut b = b"a\x1b[?9001hb\x1b[?9001lc".to_vec();
        assert_eq!(strip_win32_input_mode(&mut b), 0);
        assert_eq!(b, b"abc");
        let mut b = b"x\x1b[?90".to_vec();
        assert_eq!(strip_win32_input_mode(&mut b), 5);
        let mut b = b"\x1b[1mok".to_vec();
        assert_eq!(strip_win32_input_mode(&mut b), 0);
        assert_eq!(b, b"\x1b[1mok");
    }

    #[test]
    fn renders_styled_spans() {
        let mut p = VtPane::new(20, 3, 100).unwrap();
        p.feed(b"\x1b[?9001hHi \x1b[1;31mred\x1b[0m!\r\n\x1b[?90");
        p.feed(b"01lnext");
        let changed = p.refresh();
        assert!(changed.contains(&0));
        assert_eq!(text_of(&p, 0), "Hi red!");
        assert_eq!(text_of(&p, 1), "next");
        let red = p.lines[0].iter().find(|s| s.text == "red").expect("span red");
        assert!(red.flags & FLAG_BOLD != 0);
        assert!(red.fg.r > red.fg.g);
        let c = p.cursor.unwrap();
        assert_eq!((c.x, c.y), (4, 1));
        // Nessun cambiamento -> nessuna riga da ridisegnare.
        assert!(p.refresh().is_empty());
    }

    #[test]
    fn wide_chars_are_isolated() {
        let mut p = VtPane::new(10, 1, 0).unwrap();
        p.feed("a中b".as_bytes());
        p.refresh();
        let spans = &p.lines[0];
        let wide = spans.iter().find(|s| s.text == "中").unwrap();
        assert_eq!((wide.col, wide.cols), (1, 2));
        assert!(spans.iter().any(|s| s.text == "b" && s.col == 3));
    }

    #[test]
    fn answers_device_attributes() {
        let mut p = VtPane::new(10, 2, 0).unwrap();
        let r = p.feed(b"\x1b[c");
        assert!(r.replies.starts_with(b"\x1b[?"), "{:?}", r.replies);
    }

    #[test]
    fn tracks_title_and_cwd() {
        let mut p = VtPane::new(10, 2, 0).unwrap();
        let r = p.feed(b"\x1b]2;hello\x07\x1b]7;file://host/C:/work\x07");
        assert!(r.title_changed);
        assert_eq!(p.title, "hello");
        assert_eq!(r.reports, [Report::Cwd("C:\\work".into())]);
    }

    #[test]
    fn answers_color_and_size_queries() {
        let mut p = VtPane::new(10, 2, 0).unwrap();
        p.apply_theme(
            RgbColor { r: 0xcd, g: 0xd6, b: 0xf4 },
            RgbColor { r: 0x1e, g: 0x1e, b: 0x2e },
            RgbColor { r: 0xf5, g: 0xe0, b: 0xdc },
            &[RgbColor { r: 0, g: 0, b: 0 }; 16],
        );
        let r = p.feed(b"\x1b]11;?\x07");
        let s = String::from_utf8_lossy(&r.replies);
        assert!(s.starts_with("\x1b]11;rgb:1e1e/1e1e/2e2e"), "{s:?}");
        let r = p.feed(b"\x1b]10;?\x1b\\");
        assert!(String::from_utf8_lossy(&r.replies).contains("cdcd/d6d6/f4f4"), "{:?}", r.replies);
        p.resize(30, 5, 9, 18);
        let r = p.feed(b"\x1b[16t\x1b[18t");
        let s = String::from_utf8_lossy(&r.replies);
        assert!(s.contains("\x1b[6;18;9t") && s.contains("\x1b[8;5;30t"), "{s:?}");
        let r = p.feed(b"\x1b[?996n");
        assert_eq!(r.replies, b"\x1b[?997;1n");
    }

    #[test]
    fn inverse_and_resize() {
        let mut p = VtPane::new(10, 2, 0).unwrap();
        p.feed(b"\x1b[7mX\x1b[0m");
        p.refresh();
        let x = &p.lines[0][0];
        assert_eq!(x.text, "X");
        assert!(x.bg.is_some());
        p.resize(30, 5, 8, 16);
        assert_eq!(p.size(), (30, 5));
        assert_eq!(p.lines.len(), 5);
    }
}
