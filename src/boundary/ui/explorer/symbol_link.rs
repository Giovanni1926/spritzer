//! `Ctrl` sopra un identificatore di codice nell'editor (docs/studi/PIANO-RICERCA-E-INDICE.md §5.C.2):
//! la parola si sottolinea, il cursore diventa la manina e `Ctrl+Click` la consegna a
//! `control/app/symbol_glue.rs` ([`SymbolClick`]), che cerca definizioni e usage nell'indice.
//!
//! Costo: senza `Ctrl` niente; con `Ctrl` il lex della sola riga sotto il mouse
//! (`Editor::symbol_at`), e solo quando il mouse lascia la parola già trovata. Nei file `.sql`
//! il link della tabella (`sql_table_popup.rs`) ha la precedenza: se il nome è una tabella nota
//! la sottolineatura e il click restano suoi.
//!
//! Ondata 3, agente 3d.

use super::{Drag, Explorer};
use crate::boundary::platform::gfx::{Draw, hex};
use crate::boundary::platform::window::mods;
use crate::entity::layout::Rect;
use crate::entity::text::buffer::vcol;
use crate::entity::text::syntax::Lang;
use crate::entity::theme::Theme;
use std::path::PathBuf;
use std::sync::Arc;

/// Ultima parola guardata con `Ctrl` premuto. `hit == false`: nessun identificatore nel
/// carattere `start..end` (si ricorda per non rifare il lex finché il mouse resta lì).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct SymbolLink {
    path: PathBuf,
    /// `Buffer::version` del testo da cui è stata calcolata.
    version: u64,
    line: usize,
    start: usize,
    end: usize,
    hit: bool,
}

/// `Ctrl+Click` su un identificatore: tutto ciò che serve per cercarlo.
#[derive(Clone, Debug)]
pub struct SymbolClick {
    pub path: PathBuf,
    pub lang: Lang,
    pub name: String,
    /// Riga 0-based e byte d'inizio del nome nella riga.
    pub line: usize,
    pub start: usize,
    /// Angolo in alto a sinistra del nome (DIP), dove aprire il popup.
    pub anchor: (f32, f32),
    /// Testo del documento (istantanea del buffer, non ricopiata se non è cambiato).
    pub text: Arc<str>,
}

impl Explorer {
    /// Il link della tabella SQL è a vista sotto il mouse: ha la precedenza sul simbolo.
    fn table_link_shown(&self) -> bool {
        self.ctrl_link.as_ref().is_some_and(|l| l.target.is_some())
    }

    /// Identificatore sotto il punto (dalla memoria se il mouse è ancora sulla stessa parola).
    fn symbol_link_at(&mut self, x: f32, y: f32) -> Option<SymbolLink> {
        if !self.editor_rect().is_some_and(|r| r.contains(x, y)) || self.table_popup_cursor(x, y).is_some() || self.prompt_card_over(x, y) {
            return None;
        }
        let e = self.editor.as_mut()?;
        let (line, col) = e.char_at(x, y)?;
        let version = e.buf.version;
        if let Some(l) = &self.sym_link
            && l.path == e.path
            && l.version == version
            && l.line == line
            && (l.start..l.end).contains(&col)
        {
            return Some(l.clone());
        }
        let link = match e.symbol_at(line, col) {
            Some((start, end)) => SymbolLink { path: e.path.clone(), version, line, start, end, hit: true },
            None => {
                let next = e.buf.lines[line][col..].chars().next().map_or(1, char::len_utf8);
                SymbolLink { path: e.path.clone(), version, line, start: col, end: col + next, hit: false }
            }
        };
        Some(link)
    }

    /// Ricalcola la parola sottolineata (mouse mosso, `Ctrl` premuto o rilasciato). `at`: punto
    /// del mouse (`None` = l'ultimo noto all'explorer). `true` se cambia ciò che si vede.
    pub fn symbol_link_update(&mut self, ctrl: bool, at: Option<(f32, f32)>) -> bool {
        let next = match at.or(self.hover) {
            Some((x, y)) if ctrl && self.visible && self.drag == Drag::None => self.symbol_link_at(x, y),
            _ => None,
        };
        let shown = |l: &Option<SymbolLink>| l.as_ref().filter(|l| l.hit).map(|l| (l.path.clone(), l.line, l.start, l.end));
        let changed = shown(&next) != shown(&self.sym_link);
        self.sym_link = next;
        changed
    }

    /// Rettangolo della parola sottolineata, se è un identificatore e il testo è ancora quello.
    fn symbol_link_rect(&self) -> Option<Rect> {
        let l = self.sym_link.as_ref().filter(|l| l.hit)?;
        let e = self.editor.as_ref().filter(|e| e.path == l.path && e.buf.version == l.version)?;
        word_rect(e, l.line, l.start, l.end)
    }

    /// Cursore a manina sull'identificatore sottolineato.
    pub fn symbol_link_cursor(&self, x: f32, y: f32) -> bool {
        self.visible && mods().ctrl && self.symbol_link_rect().is_some_and(|r| r.contains(x, y))
    }

    /// `Ctrl+Click` (il controllo dei tasti lo fa chi chiama): l'identificatore sotto il punto,
    /// se c'è e se non è una tabella SQL nota (quella la apre `ctrl_click`).
    pub fn symbol_click(&mut self, x: f32, y: f32) -> Option<SymbolClick> {
        if !self.visible || self.ctrl_link_cursor(x, y) {
            return None;
        }
        let l = self.symbol_link_at(x, y).filter(|l| l.hit)?;
        self.sym_link = None;
        let e = self.editor.as_mut()?;
        let name = e.buf.lines[l.line].get(l.start..l.end)?.to_string();
        let anchor = word_rect(e, l.line, l.start, l.end).map_or((x, y), |r| (r.x, r.y));
        let (_, text) = e.buf.snapshot();
        Some(SymbolClick { path: e.path.clone(), lang: e.lang, name, line: l.line, start: l.start, anchor, text })
    }

    /// Sottolineatura dell'identificatore sotto il mouse con `Ctrl` premuto.
    pub(super) fn draw_symbol_link(&self, d: &mut Draw, t: &Theme) {
        if !mods().ctrl || self.hover.is_none() || self.table_link_shown() {
            return;
        }
        let (Some(r), Some(e)) = (self.symbol_link_rect(), self.editor.as_ref()) else { return };
        let g = &e.geo;
        let left = g.text.x + g.gutter;
        d.push_clip(left, g.text.y, (g.text.x + g.text.w - left).max(0.0), g.text.h);
        d.fill(r.x, r.y, r.w, r.h, hex(t.accent).with_alpha(0.12));
        d.fill(r.x, r.y + r.h - 2.0, r.w, 1.0, hex(t.accent));
        d.pop_clip();
    }
}

/// Rettangolo (DIP) dei byte `start..end` della riga `line`, se in vista.
fn word_rect(e: &super::editor::Editor, line: usize, start: usize, end: usize) -> Option<Rect> {
    let text = e.buf.lines.get(line)?;
    if end > text.len() || !text.is_char_boundary(start) || !text.is_char_boundary(end) {
        return None;
    }
    let g = &e.geo;
    let left = g.text.x + g.gutter;
    let x0 = (left - e.scroll_x + vcol(text, start) as f32 * g.cw).max(left);
    let x1 = left - e.scroll_x + vcol(text, end) as f32 * g.cw;
    let y = g.text.y + line as f32 * g.line_h - e.scroll_y;
    (x1 > x0 && y + g.line_h > g.text.y && y < g.text.y + g.text.h).then(|| Rect::new(x0, y, x1 - x0, g.line_h))
}
