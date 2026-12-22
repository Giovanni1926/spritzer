//! Completamento nell'editor dei file `.sql`: tabelle e colonne dai rami già letti del catalogo
//! della connessione scelta (src/boundary/system/sql_catalog.rs; quelli che mancano si chiedono e
//! la lista si aggiorna quando arrivano), parole chiave e funzioni del dialetto (anche senza
//! connessione). Lista sotto il cursore dopo un prefisso di identificatore o dopo `alias.`, con le
//! voci secondo il punto della query; la voce scelta, se inizia con lo scritto e il cursore è a fine
//! riga, si vede anche in grigio dopo il cursore (suggerimento in linea). Frecce per scegliere, Tab
//! per accettare, Invio solo dopo aver scelto con le frecce (altrimenti va a capo), Esc per chiudere.
//! La logica (contesto, alias, punto della query, voci e ordine) è in src/entity/sql_catalog.rs e
//! src/entity/sql_assist.rs.
//!
//! Costi: a ogni tasto si guardano una finestra di righe attorno al cursore, il catalogo in memoria
//! e le liste statiche; il testo in grigio si calcola qui, non a ogni disegno.

use super::editor::Editor;
use crate::boundary::platform::gfx::{Draw, hex};
use crate::boundary::ui::{es, widgets};
use crate::entity::layout::Rect;
use crate::entity::style;
use crate::entity::sql::{Script, split, statement_at};
use crate::boundary::ui::icons::object_color;
use crate::entity::sql_assist::{Clause, clause_at, ghost, used_words};
use crate::entity::sql_catalog::{CandKind, Candidate, Catalog, Hints, TableRef, Wanted, context, suggest, table_refs};
use crate::entity::text::buffer::{Kind as EditKind, Pos};
use crate::entity::theme::Theme;

/// Righe mostrate al massimo.
const SHOWN: usize = 10;
/// Righe del file attorno al cursore in cui cercare l'istruzione (per gli alias).
const AROUND: usize = 150;

fn row_h() -> f32 {
    es(20.0)
}

/// Finestra di righe attorno alla posizione `c` di `e` (così i file grandi restano veloci): il
/// testo e il byte di `c` nel testo.
fn window(e: &Editor, c: Pos) -> Option<(String, usize)> {
    let lines = &e.buf.lines;
    if c.line >= lines.len() || c.col > lines[c.line].len() {
        return None;
    }
    let from = c.line.saturating_sub(AROUND);
    let to = (c.line + AROUND + 1).min(lines.len());
    let text = lines[from..to].join("\n");
    let pos: usize = lines[from..c.line].iter().map(|l| l.len() + 1).sum::<usize>() + c.col;
    Some((text, pos))
}

/// Istruzione del testo che contiene il byte `pos`: (inizio, fine).
fn stmt_range(text: &str, pos: usize, script: Script) -> Option<(usize, usize)> {
    let stmts = split(text, script);
    statement_at(&stmts, pos).map(|s| (s.range.start, s.span_end.min(text.len())))
}

/// Tabelle citate (con gli alias) nell'istruzione che contiene la posizione `c` di `e`.
pub fn refs_at(e: &Editor, c: Pos, script: Script) -> Vec<TableRef> {
    let Some((text, pos)) = window(e, c) else { return Vec::new() };
    stmt_range(&text, pos, script).map(|(a, b)| table_refs(&text[a..b])).unwrap_or_default()
}

/// Punto della query subito prima della posizione `c` di `e`, nella sua istruzione.
pub fn clause_before(e: &Editor, c: Pos, script: Script) -> Clause {
    let Some((text, pos)) = window(e, c) else { return Clause::Any };
    let a = stmt_range(&text, pos, script).map_or(0, |r| r.0).min(pos);
    clause_at(&text[a..pos])
}

/// Caratteri scritti al minimo perché si proponga un termine.
const TERM_MIN: usize = 3;
/// Parole al massimo, prima del cursore, che possono essere l'inizio di un termine.
const TERM_WORDS: usize = 6;

/// Il tratto più lungo di `before` (da un inizio di parola fino al cursore) che è l'inizio di
/// qualche termine non ancora scritto per intero: byte di partenza e indici dei termini.
fn term_prefix(before: &str, terms: &[(String, String)]) -> Option<(usize, Vec<usize>)> {
    if before.ends_with(char::is_whitespace) {
        return None;
    }
    let mut prev = ' ';
    let mut starts: Vec<usize> = Vec::new();
    for (i, ch) in before.char_indices() {
        if ch.is_alphanumeric() && !prev.is_alphanumeric() && prev != '_' {
            starts.push(i);
        }
        prev = ch;
    }
    let from = starts.len().saturating_sub(TERM_WORDS);
    for &start in &starts[from..] {
        let typed = before[start..].to_lowercase();
        if typed.chars().count() < TERM_MIN {
            continue;
        }
        let hits: Vec<usize> = terms
            .iter()
            .enumerate()
            .filter(|(_, (t, _))| {
                let t = t.to_lowercase();
                t.len() > typed.len() && t.starts_with(&typed)
            })
            .map(|(i, _)| i)
            .collect();
        if !hits.is_empty() {
            return Some((start, hits));
        }
    }
    None
}

/// Esito di un tasto con la lista aperta.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    /// Gestito (selezione spostata).
    Moved,
    Accept,
    Close,
    /// Chiude la lista e il tasto va all'editor (Invio senza aver scelto con le frecce).
    Dismiss,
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
    /// Parola che si sta scrivendo.
    prefix: String,
    /// Dopo il cursore la riga è vuota: il suggerimento in linea non copre altro testo.
    at_end: bool,
    /// Resto della voce scelta da mostrare in grigio dopo il cursore.
    ghost: Option<String>,
    /// La scelta è stata spostata con le frecce: Invio accetta.
    moved: bool,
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
        let (text, pos) = window(e, c)?;
        let pstart = pos - (c.col - ctx.start);
        let range = stmt_range(&text, pos, script);
        let refs = range.map(|(a, b)| table_refs(&text[a..b])).unwrap_or_default();
        let clause = match ctx.qualifier {
            Some(_) => Clause::Any,
            None => clause_at(&text[range.map_or(0, |r| r.0).min(pstart)..pstart]),
        };
        // A inizio istruzione si propongono solo i comandi: nessun nome da chiedere.
        *wanted = if clause == Clause::Start { Wanted::default() } else { cat.wanted(&ctx, &refs) };
        let used = used_words(&text, pstart..pos);
        let items = suggest(cat, &ctx, &refs, quote, &Hints { clause, keywords: true, used: Some(&used) });
        if items.is_empty() {
            return None;
        }
        let at_end = line[c.col..].trim().is_empty();
        let mut p = Popup { items, sel: 0, top: 0, line: c.line, start: ctx.start, rect: Rect::new(0.0, 0.0, 0.0, 0.0), prefix: ctx.prefix, at_end, ghost: None, moved: false };
        p.update_ghost();
        Some(p)
    }

    /// Lista dei termini della sessione (#171) per lo scritto prima del cursore di `e`; le voci
    /// sono `(termine, destinazione)` e si sostituisce il tratto che è inizio di un termine.
    pub fn terms(e: &Editor, terms: &[(String, String)]) -> Option<Popup> {
        if terms.is_empty() || !e.editing() || e.buf.has_sel() {
            return None;
        }
        let c = e.buf.cursor;
        let line = e.buf.lines.get(c.line)?;
        let (before, after) = (line.get(..c.col)?, line.get(c.col..)?);
        if after.starts_with(char::is_alphanumeric) {
            return None;
        }
        let (start, hits) = term_prefix(before, terms)?;
        let items = hits
            .into_iter()
            .map(|i| {
                let (term, detail) = &terms[i];
                Candidate { text: term.clone(), label: term.clone(), detail: detail.clone(), kind: CandKind::Term }
            })
            .collect();
        let mut p = Popup {
            items,
            sel: 0,
            top: 0,
            line: c.line,
            start,
            rect: Rect::new(0.0, 0.0, 0.0, 0.0),
            prefix: before[start..].to_string(),
            at_end: after.trim().is_empty(),
            ghost: None,
            moved: false,
        };
        p.update_ghost();
        Some(p)
    }

    /// Testo in grigio dopo il cursore per la voce scelta (calcolato quando cambia la scelta).
    fn update_ghost(&mut self) {
        self.ghost = if self.at_end { self.items.get(self.sel).and_then(|c| ghost(&self.prefix, &c.text)) } else { None };
    }

    /// Lista ricalcolata perché sono arrivati altri dati: resta scelta la voce che lo era in `old`.
    pub fn keep_selection(&mut self, old: &Popup) {
        let Some(o) = old.items.get(old.sel) else { return };
        if let Some(i) = self.items.iter().position(|c| c.kind == o.kind && c.text == o.text) {
            self.sel = i;
            self.top = i.saturating_sub(old.sel - old.top).min(i);
            self.moved = old.moved;
            self.update_ghost();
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
            0x09 => return Key::Accept,
            0x0D if self.moved => return Key::Accept,
            0x0D => return Key::Dismiss,
            0x1B => return Key::Close,
            _ => return Key::Other,
        };
        self.sel = to;
        self.moved = true;
        self.update_ghost();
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
        // Funzione: il cursore fra le parentesi.
        let c = e.buf.cursor;
        if item.kind == CandKind::Function && item.text.ends_with("()") && c.col > 0 {
            e.buf.move_to(Pos::new(c.line, c.col - 1), false);
        }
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
            self.update_ghost();
            return true;
        }
        false
    }

    /// Suggerimento in linea: il resto della voce scelta, in grigio dopo il cursore, con il font e
    /// la misura del testo dell'editor.
    fn draw_ghost(&self, d: &mut Draw, t: &Theme, e: &Editor) {
        let Some(text) = &self.ghost else { return };
        let g = &e.geo;
        let c = e.buf.cursor;
        let Some(line) = e.buf.lines.get(c.line) else { return };
        if c.line != self.line || c.col != self.start + self.prefix.len() || c.col > line.len() || g.line_h <= 0.0 || g.pt <= 0.0 {
            return;
        }
        let left = g.text.x + g.gutter;
        let right = g.text.x + g.text.w;
        let (row, col) = e.screen_pos(c);
        let x = left - e.scroll_x + col as f32 * g.cw;
        let y = g.text.y + row as f32 * g.line_h - e.scroll_y;
        if x < left || x >= right || y + g.line_h <= g.text.y || y >= g.text.y + g.text.h {
            return;
        }
        d.push_clip(left, g.text.y, (right - left).max(0.0), g.text.h);
        let w = (text.chars().count() + 2) as f32 * g.cw * 2.0;
        d.text_pt(text, x, y + (g.line_h - g.ch) / 2.0, w, g.ch, hex(t.muted), g.pt, false, true);
        d.pop_clip();
    }

    /// Disegna la lista sotto l'inizio della parola nell'editor `e` (sopra se sotto non c'è
    /// posto), dentro `bounds`; niente se la parola non è a vista.
    pub fn draw(&mut self, d: &mut Draw, t: &Theme, bounds: Rect, e: &Editor) {
        self.rect = Rect::new(0.0, 0.0, 0.0, 0.0);
        self.draw_ghost(d, t, e);
        let g = &e.geo;
        let Some(line) = e.buf.lines.get(self.line) else { return };
        if g.line_h <= 0.0 || self.start > line.len() || !line.is_char_boundary(self.start) {
            return;
        }
        let (row, xcol) = e.screen_pos(Pos::new(self.line, self.start));
        let ax = g.text.x + g.gutter - e.scroll_x + xcol as f32 * g.cw;
        let ay = g.text.y + row as f32 * g.line_h - e.scroll_y;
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
        // Popup: raggio 6, `raised` con bordo `borderStrong`, ombra dei popup (#101).
        widgets::surface(d, t, self.rect, style::Surface::Popup);
        let o = widgets::tones(t);
        d.push_clip(x, y, w, h);
        for (k, c) in self.items.iter().enumerate().skip(self.top).take(shown) {
            let ry = y + 2.0 + (k - self.top) as f32 * row_h();
            if k == self.sel {
                let b = style::menu_item_box(Rect::new(x, ry, w, row_h()));
                d.fill_round(b.x, b.y, b.w, b.h, style::RADIUS_CONTROL, hex(o.selected));
            }
            let (letter, color) = match c.kind {
                CandKind::Column => ("c", t.muted),
                CandKind::Table(k) => (k.badge(), object_color(k, t)),
                CandKind::Schema => ("S", t.warn),
                CandKind::Keyword => ("K", t.terminal.ansi[5]),
                CandKind::Function => ("fx", t.terminal.ansi[6]),
                CandKind::Term => ("T", t.accent),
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
            d.fill_round(x + w - 4.0, ty, 2.0, th, 1.0, hex(o.border_strong));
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
        let i = old.items.iter().position(|c| c.label == "conti").expect("conti");
        for _ in 0..i {
            assert_eq!(old.key(0x28), Key::Moved);
        }
        assert_eq!(old.items[old.sel].label, "conti");
        cat.set_columns("main", "clienti", vec![("codice".into(), "text".into())]);
        let mut new = Popup::compute(&e3, &cat, ('"', '"'), Script::Plain, &mut wanted).expect("colonne e tabelle");
        new.keep_selection(&old);
        // Dopo SELECT la colonna viene prima di tutto.
        assert_eq!((new.items.len(), new.items[0].label.as_str()), (old.items.len() + 1, "codice"));
        assert_eq!(new.items[new.sel].label, "conti");
        assert!(new.moved);
    }

    #[test]
    fn term_list_opens_on_a_prefix_and_leaves_keys_alone() {
        let terms = vec![("pannello del consumo".to_string(), "src/usage.rs".to_string())];
        assert_eq!(term_prefix("nel pann", &terms), Some((4, vec![0])));
        assert_eq!(term_prefix("il pannello del c", &terms), Some((3, vec![0])));
        assert_eq!(term_prefix("pa", &terms), None);
        assert_eq!(term_prefix("pannello ", &terms), None);
        assert_eq!(term_prefix("pannello del consumo", &terms), None);
        assert_eq!(term_prefix("cons", &terms), None);
        let mut e = at_end("nel pann");
        let mut p = Popup::terms(&e, &terms).expect("lista");
        assert_eq!(p.ghost.as_deref(), Some("ello del consumo"));
        // Invio senza frecce va all'editor, Tab accetta, Esc chiude.
        assert_eq!(p.key(0x0D), Key::Dismiss);
        assert_eq!(p.key(0x1B), Key::Close);
        assert_eq!(p.key(0x09), Key::Accept);
        p.accept(&mut e);
        assert_eq!(e.buf.text(), "nel pannello del consumo");
        assert!(Popup::terms(&at_end("pann"), &[]).is_none());
    }

    fn at_end(text: &str) -> Editor {
        let mut e = Editor::scratch(text, Lang::Sql, false);
        e.buf.cursor = Pos::new(0, text.len());
        e.buf.anchor = e.buf.cursor;
        e
    }

    #[test]
    fn keywords_ghost_and_functions_without_connection() {
        let cat = Catalog::default();
        let mut wanted = Wanted::default();
        let compute = |e: &Editor, w: &mut Wanted| Popup::compute(e, &cat, ('"', '"'), Script::Plain, w);
        // A inizio istruzione i comandi, nel caso dello scritto, e niente da chiedere al database.
        let mut e = at_end("sel");
        let mut p = compute(&e, &mut wanted).expect("parole chiave");
        assert_eq!((p.items[0].text.as_str(), p.ghost.as_deref()), ("select", Some("ect")));
        assert_eq!(wanted, Wanted::default());
        // Invio senza aver scelto con le frecce va all'editor; Tab accetta.
        assert_eq!(p.key(0x0D), Key::Dismiss);
        assert_eq!(p.key(0x09), Key::Accept);
        p.accept(&mut e);
        assert_eq!(e.buf.text(), "select");
        // Con altro testo dopo il cursore la lista c'è, il testo in grigio no.
        let mut e2 = Editor::scratch("sel x", Lang::Sql, false);
        e2.buf.cursor = Pos::new(0, 3);
        e2.buf.anchor = e2.buf.cursor;
        let p2 = compute(&e2, &mut wanted).expect("parole chiave");
        assert!(!p2.items.is_empty() && p2.ghost.is_none());
        // Il testo in grigio segue la scelta; Invio dopo le frecce accetta.
        let mut p3 = compute(&at_end("select a from t le"), &mut wanted).expect("join");
        assert_eq!((p3.items[0].text.as_str(), p3.ghost.as_deref()), ("left join", Some("ft join")));
        assert_eq!(p3.key(0x28), Key::Moved);
        assert_eq!(p3.ghost.as_deref(), Some(&p3.items[1].text[2..]));
        assert_eq!(p3.key(0x0D), Key::Accept);
        // Funzione: parentesi e cursore fra le due.
        let mut e4 = at_end("select coal");
        let p4 = compute(&e4, &mut wanted).expect("funzione");
        assert_eq!(p4.items[0].text, "coalesce()");
        p4.accept(&mut e4);
        assert_eq!((e4.buf.text().as_str(), e4.buf.cursor), ("select coalesce()", Pos::new(0, 16)));
        // Nei commenti niente.
        assert!(compute(&at_end("-- sel"), &mut wanted).is_none());
    }
}
