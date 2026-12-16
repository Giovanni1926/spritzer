//! Completamento di tabelle e colonne nell'editor dei file `.sql`, dai rami già letti del catalogo
//! della connessione scelta (src/boundary/system/sql_catalog.rs; quelli che mancano si chiedono e
//! la lista si aggiorna quando arrivano): lista sotto il cursore dopo
//! un prefisso di identificatore o dopo `alias.`; frecce per scegliere, Tab o Invio per
//! accettare, Esc per chiudere. La logica (contesto, alias, voci) è in src/entity/sql_catalog.rs.

use super::editor::Editor;
use crate::boundary::platform::gfx::{Draw, hex};
use crate::boundary::ui::es;
use crate::entity::layout::Rect;
use crate::entity::sql::{Script, split, statement_at};
use crate::boundary::ui::icons::object_color;
use crate::entity::sql_catalog::{CandKind, Candidate, Catalog, Wanted, candidates, context, table_refs};
use crate::entity::text::buffer::{Kind as EditKind, Pos, vcol};
use crate::entity::theme::Theme;

/// Righe mostrate al massimo.
const SHOWN: usize = 10;
/// Righe del file attorno al cursore in cui cercare l'istruzione (per gli alias).
const AROUND: usize = 150;

fn row_h() -> f32 {
    es(20.0)
}

/// Esito di un tasto con la lista aperta.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    /// Gestito (selezione spostata).
    Moved,
    Accept,
    Close,
    /// Non è della lista: va all'editor.
    Other,
}

pub struct Popup {
    items: Vec<Candidate>,
    sel: usize,
    top: usize,
    /// Riga e byte di inizio del prefisso da sostituire.
    line: usize,
    start: usize,
    /// Rettangolo dell'ultimo disegno (per il mouse).
    rect: Rect,
}

impl Popup {
    /// Lista per la posizione del cursore di `e`, se ci sono voci. `go` = separatore `GO`. In
    /// `wanted` i rami del catalogo che servirebbero e non sono ancora letti.
    pub fn compute(e: &Editor, cat: &Catalog, quote: (char, char), script: Script, wanted: &mut Wanted) -> Option<Popup> {
        if !e.editing() || e.buf.has_sel() {
            return None;
        }
        let c = e.buf.cursor;
        let line = e.buf.lines.get(c.line)?;
        let ctx = context(line.get(..c.col)?)?;
        // Istruzione attorno al cursore (solo una finestra di righe: file grandi restano veloci).
        let from = c.line.saturating_sub(AROUND);
        let to = (c.line + AROUND + 1).min(e.buf.lines.len());
        let text = e.buf.lines[from..to].join("\n");
        let pos: usize = e.buf.lines[from..c.line].iter().map(|l| l.len() + 1).sum::<usize>() + c.col;
        let stmts = split(&text, script);
        let refs = statement_at(&stmts, pos).map(|s| table_refs(&text[s.range.start..s.span_end.min(text.len())])).unwrap_or_default();
        *wanted = cat.wanted(&ctx, &refs);
        let items = candidates(cat, &ctx, &refs, quote);
        if items.is_empty() {
            return None;
        }
        Some(Popup { items, sel: 0, top: 0, line: c.line, start: ctx.start, rect: Rect::new(0.0, 0.0, 0.0, 0.0) })
    }

    /// Lista ricalcolata perché sono arrivati altri dati: resta scelta la voce che lo era in `old`.
    pub fn keep_selection(&mut self, old: &Popup) {
        let Some(o) = old.items.get(old.sel) else { return };
        if let Some(i) = self.items.iter().position(|c| c.kind == o.kind && c.text == o.text) {
            self.sel = i;
            self.top = i.saturating_sub(old.sel - old.top).min(i);
        }
    }

    /// Tasto con la lista aperta (senza Ctrl e Alt).
    pub fn key(&mut self, vk: u16) -> Key {
        let n = self.items.len();
        let to = match vk {
            0x26 => (self.sel + n - 1) % n,
            0x28 => (self.sel + 1) % n,
            0x21 => self.sel.saturating_sub(SHOWN),
            0x22 => (self.sel + SHOWN).min(n - 1),
            0x09 | 0x0D => return Key::Accept,
            0x1B => return Key::Close,
            _ => return Key::Other,
        };
        self.sel = to;
        if self.sel < self.top {
            self.top = self.sel;
        } else if self.sel >= self.top + SHOWN {
            self.top = self.sel + 1 - SHOWN;
        }
        Key::Moved
    }

    /// Sostituisce il prefisso con la voce scelta.
    pub fn accept(&self, e: &mut Editor) {
        let Some(item) = self.items.get(self.sel) else { return };
        let c = e.buf.cursor;
        if c.line != self.line || c.col < self.start {
            return;
        }
        e.buf.edit(Pos::new(self.line, self.start), c, &item.text, EditKind::Other);
        e.buf.goal = None;
        e.ensure_visible();
    }

    /// Click su una voce: la seleziona (true se era una voce).
    pub fn click(&mut self, x: f32, y: f32) -> bool {
        if !self.rect.contains(x, y) {
            return false;
        }
        let i = self.top + ((y - self.rect.y - 2.0) / row_h()).floor().max(0.0) as usize;
        if i < self.items.len() {
            self.sel = i;
            return true;
        }
        false
    }

    /// Disegna la lista sotto l'inizio della parola nell'editor `e` (sopra se sotto non c'è
    /// posto), dentro `bounds`; niente se la parola non è a vista.
    pub fn draw(&mut self, d: &mut Draw, t: &Theme, bounds: Rect, e: &Editor) {
        self.rect = Rect::new(0.0, 0.0, 0.0, 0.0);
        let g = &e.geo;
        let Some(line) = e.buf.lines.get(self.line) else { return };
        if g.line_h <= 0.0 || self.start > line.len() || !line.is_char_boundary(self.start) {
            return;
        }
        let ax = g.text.x + g.gutter - e.scroll_x + vcol(line, self.start) as f32 * g.cw;
        let ay = g.text.y + self.line as f32 * g.line_h - e.scroll_y;
        if !g.text.contains(ax.max(g.text.x), ay) {
            return;
        }
        let lh = g.line_h;
        let shown = self.items.len().min(SHOWN);
        let h = shown as f32 * row_h() + 4.0;
        let label_w = self.items.iter().take(200).map(|c| d.r.etext_width(&c.label)).fold(0.0, f32::max);
        let detail_w = self.items.iter().take(200).map(|c| d.r.etext_width(&c.detail)).fold(0.0, f32::max).min(220.0);
        let w = (es(18.0) + label_w + 24.0 + detail_w + 12.0).clamp(180.0, 520.0).min(bounds.w);
        let x =ax.min(bounds.x + bounds.w - w).max(bounds.x);
        let below = ay + lh;
        let y = if below + h > bounds.y + bounds.h && ay - h >= bounds.y { ay - h } else { below };
        self.rect = Rect::new(x, y, w, h);
        d.fill(x + 2.0, y + 3.0, w, h, hex(0x000000).with_alpha(0.25));
        d.fill(x, y, w, h, hex(t.mantle));
        d.outline(x, y, w, h, hex(t.surface), 1.0);
        d.push_clip(x, y, w, h);
        for (k, c) in self.items.iter().enumerate().skip(self.top).take(shown) {
            let ry = y + 2.0 + (k - self.top) as f32 * row_h();
            if k == self.sel {
                d.fill(x + 1.0, ry, w - 2.0, row_h(), hex(t.accent).with_alpha(0.3));
            }
            let (letter, color) = match c.kind {
                CandKind::Column => ("c", t.muted),
                CandKind::Table(k) => (k.badge(), object_color(k, t)),
                CandKind::Schema => ("S", t.warn),
            };
            let lw = d.r.etext_width(letter);
            d.etext(letter, x + 6.0 + (es(12.0) - lw) / 2.0, ry + es(2.0), es(14.0), row_h(), hex(color));
            let lx = x + 6.0 + es(18.0);
            let dw = d.r.etext_width(&c.detail).min(detail_w);
            d.etext(&c.label, lx, ry + es(2.0), (x + w - dw - 18.0 - lx).max(0.0), row_h(), hex(t.fg));
            if !c.detail.is_empty() {
                d.etext(&c.detail, x + w - dw - 8.0, ry + es(2.0), dw + 2.0, row_h(), hex(t.muted));
            }
        }
        if self.items.len() > SHOWN {
            let track = h - 4.0;
            let th = (track * SHOWN as f32 / self.items.len() as f32).max(12.0);
            let ty = y + 2.0 + (track - th) * self.top as f32 / (self.items.len() - SHOWN) as f32;
            d.fill(x + w - 4.0, ty, 2.0, th, hex(t.muted).with_alpha(0.4));
        }
        d.pop_clip();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::sql::Engine;
    use crate::entity::sql_catalog::{Answer, Branch, Obj, ObjKind, Page, Schemas};
    use crate::entity::text::syntax::Lang;

    #[test]
    fn keys_move_and_accept_replaces_prefix() {
        let mut cat = Catalog::new(Schemas { names: vec!["main".into()], default: "main".into(), engine: Engine::Sqlite });
        let mut e = Editor::scratch("select * from cl", Lang::Sql, false);
        e.buf.cursor = Pos::new(0, 16);
        e.buf.anchor = e.buf.cursor;
        // Nomi non ancora letti: niente lista, ma si sa cosa chiedere (quelli che iniziano con «cl»).
        let mut wanted = Wanted::default();
        assert!(Popup::compute(&e, &cat, ('"', '"'), Script::Plain, &mut wanted).is_none());
        let look = Branch::Lookup { schema: "main".into(), prefix: "cl".into() };
        assert_eq!(wanted.unread, std::slice::from_ref(&look));
        cat.set_loading(&look);
        cat.apply(&look, Answer::Page(Page { rows: vec![Obj::new("clienti", ObjKind::Table)], more: false }));
        let mut p = Popup::compute(&e, &cat, ('"', '"'), Script::Plain, &mut wanted).expect("voci");
        // La tabella citata prima del cursore non c'è («cl»): niente colonne da chiedere.
        assert_eq!(wanted, Wanted::default());
        assert_eq!((p.items.len(), p.start), (1, 14));
        // Tutte le tabelle e le viste lette: la lista viene da lì.
        for (k, rows) in [(ObjKind::Table, vec![Obj::new("clienti", ObjKind::Table), Obj::new("conti", ObjKind::Table)]), (ObjKind::View, Vec::new())] {
            let b = Branch::first("main", k, "");
            cat.set_loading(&b);
            cat.apply(&b, Answer::Page(Page { rows, more: false }));
        }
        // Dopo `alias.` le colonne della tabella citata con l'alias.
        let mut e2 = Editor::scratch("select c. from clienti c", Lang::Sql, false);
        e2.buf.cursor = Pos::new(0, 9);
        e2.buf.anchor = e2.buf.cursor;
        assert!(Popup::compute(&e2, &cat, ('"', '"'), Script::Plain, &mut wanted).is_none());
        assert_eq!(wanted.unread, [Branch::Columns { schema: "main".into(), table: "clienti".into() }]);
        cat.set_columns("main", "clienti", vec![("nome".into(), "text".into())]);
        let p2 = Popup::compute(&e2, &cat, ('"', '"'), Script::Plain, &mut wanted).expect("colonne");
        assert_eq!(p2.items.iter().map(|c| c.label.as_str()).collect::<Vec<_>>(), ["nome"]);
        assert_eq!(p.key(0x28), Key::Moved);
        assert_eq!(p.key(0x28), Key::Moved);
        assert_eq!(p.sel, 0);
        assert_eq!(p.key(0x41), Key::Other);
        assert_eq!(p.key(0x09), Key::Accept);
        p.accept(&mut e);
        assert_eq!(e.buf.text(), "select * from clienti");
        assert_eq!(e.buf.cursor, Pos::new(0, 21));
        // Arrivano altre voci: la scelta non cambia sotto le dita.
        let mut e3 = Editor::scratch("select c from clienti", Lang::Sql, false);
        e3.buf.cursor = Pos::new(0, 8);
        e3.buf.anchor = e3.buf.cursor;
        let mut old = Popup::compute(&e3, &cat, ('"', '"'), Script::Plain, &mut wanted).expect("tabelle");
        assert_eq!(old.key(0x28), Key::Moved);
        assert_eq!(old.items[old.sel].label, "conti");
        cat.set_columns("main", "clienti", vec![("codice".into(), "text".into())]);
        let mut new = Popup::compute(&e3, &cat, ('"', '"'), Script::Plain, &mut wanted).expect("colonne e tabelle");
        new.keep_selection(&old);
        assert_eq!((new.items.len(), new.items[new.sel].label.as_str()), (3, "conti"));
    }
}
