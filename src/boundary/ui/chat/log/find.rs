//! Ricerca nel registro (#246, `Ctrl+Shift+F`): si cerca nel testo di tutta la conversazione
//! ([`plain`]), senza impaginarla, e le righe richiuse con un'occorrenza nel dettaglio si aprono
//! finché la barra resta aperta. Il conto di ogni riga si tiene: a ogni frammento che arriva si
//! rifà solo quella cambiata.

use super::super::block::{self, Block, Ctx, Media, Open};
use super::super::plain::{self, Measure, Part};
use super::super::track::Track;
use super::Log;
use crate::boundary::platform::gfx::{Draw, Renderer, hex};
use crate::boundary::ui::rich::Paper;
use crate::entity::chat::Entry;
use crate::entity::text::search::{MAX_MATCHES, Opts, Searcher};
use crate::entity::theme::Theme;
use std::collections::{HashMap, HashSet};

/// Occorrenza in una riga: (pezzo, inizio in UTF-16).
type Hit = (usize, u32);

/// Occorrenze di una riga com'è adesso e aperta per intero.
struct Row {
    sig: u64,
    shown: Vec<Hit>,
    /// `None` se non ha niente da aprire.
    whole: Option<Vec<Hit>>,
}

pub struct Find {
    query: String,
    searcher: Searcher,
    rows: HashMap<usize, Row>,
    /// Misure con cui sono stati contati (`width`, `zoom`).
    key: (f32, f32),
    /// Tutte le occorrenze: (riga, pezzo, inizio).
    hits: Vec<(usize, usize, u32)>,
    cur: usize,
    /// Scelte dell'utente più le righe aperte dalla ricerca.
    pub(super) open: Open,
    pub(super) forced: HashSet<usize>,
    /// Righe aperte dalla ricerca che l'utente ha richiuso.
    pub(super) dismissed: HashSet<usize>,
    /// L'occorrenza corrente va portata in vista.
    pub(super) reveal: bool,
}

impl Find {
    fn current(&self) -> Option<(usize, usize, u32)> {
        self.hits.get(self.cur).copied()
    }
}

fn hits_of(searcher: &Searcher, parts: &[Part]) -> Vec<Hit> {
    let mut out = Vec::new();
    for (i, p) in parts.iter().enumerate() {
        let room = MAX_MATCHES.saturating_sub(out.len());
        out.extend(searcher.find_in_utf16(&p.text, room).into_iter().map(|(s, _)| (i, s)));
    }
    out
}

/// Porta in vista l'occorrenza, impaginando la sua riga se serve.
pub(super) fn reveal(track: &mut Track<Block>, cx: &Ctx, (first, piece, off): (usize, usize, u32)) {
    let Some(i) = track.index(first) else { return };
    track.ensure(i, |item, old| block::build(cx, item, old));
    let top = track.slots()[i].y;
    let view = track.scroll.view;
    let Some(b) = track.block_mut(first) else { return };
    let rect = b.doc.pieces.get(piece).and_then(|p| b.doc.piece_rects(p, off, off + 1).first().copied().map(|r| (r, p.region)));
    let mut y = top;
    if let Some(((x, ry, _, h), region)) = rect {
        // Scorrimento di lato di un blocco di codice o di un diff.
        if let Some(g) = region.and_then(|g| b.doc.regions.get_mut(g))
            && (x < g.x || x > g.x + g.w - 20.0)
        {
            g.scroll = (g.scroll + x - g.x - g.w / 3.0).clamp(0.0, g.max_scroll());
        }
        y += ry + h / 2.0;
    }
    let pos = track.scroll.pos;
    if y < pos + view * 0.1 || y > pos + view * 0.85 {
        track.scroll.to(y - view / 3.0);
    } else {
        track.scroll.follow = false;
    }
}

impl Log {
    /// Una riga ha cambiato aspetto senza che cambiasse la conversazione: va ricontata.
    pub(super) fn recount(&mut self, first: usize) {
        if let Some(f) = &mut self.marks.find {
            f.rows.remove(&first);
        }
    }

    /// Righe aperte o chiuse da mostrare: con la ricerca, anche quelle che ha aperto lei.
    pub(super) fn open_rows(&self) -> &Open {
        self.marks.find.as_ref().map_or(&self.open, |f| &f.open)
    }

    /// Cerca `query` (vuota = nessuna occorrenza). Il conto c'è dalla disposizione successiva.
    pub fn find(&mut self, query: &str) {
        if self.marks.find.as_ref().is_some_and(|f| f.query == query) {
            return;
        }
        self.find_close();
        let Ok(Some(searcher)) = Searcher::new(query, Opts::default()) else { return };
        self.marks.find = Some(Find {
            query: query.to_string(),
            searcher,
            rows: HashMap::new(),
            key: (0.0, 0.0),
            hits: Vec::new(),
            cur: 0,
            open: self.open.clone(),
            forced: HashSet::new(),
            dismissed: HashSet::new(),
            reveal: true,
        });
        self.moved = true;
    }

    /// Passa all'occorrenza numero `cur` e la porta in vista.
    pub fn find_goto(&mut self, cur: usize) {
        if let Some(f) = &mut self.marks.find {
            f.cur = cur;
            f.reveal = true;
            self.moved = true;
        }
    }

    /// Chiude la ricerca: le righe aperte da lei tornano com'erano.
    pub fn find_close(&mut self) {
        let Some(f) = self.marks.find.take() else { return };
        for first in f.forced {
            self.track.stale(first);
        }
        self.moved = true;
    }

    /// (occorrenze, numero di quella corrente); `None` senza ricerca.
    pub fn find_status(&self) -> Option<(usize, usize)> {
        self.marks.find.as_ref().map(|f| (f.hits.len(), f.cur))
    }

    /// Riconta le occorrenze delle righe cambiate e decide quali aprire.
    pub(super) fn refresh_find(&mut self, r: &Renderer, entries: &[Entry], width: f32, zoom: f32, media: Media) {
        let Some(f) = &mut self.marks.find else { return };
        if f.key != (width, zoom) {
            f.rows.clear();
            f.key = (width, zoom);
        }
        let m = Measure { r, width, zoom, media: Some(media) };
        f.hits.clear();
        let mut forced = HashSet::new();
        for item in self.items.list() {
            let row = f.rows.entry(item.first).or_insert_with(|| Row { sig: !item.sig, shown: Vec::new(), whole: None });
            if row.sig != item.sig {
                let count = |open: &Open| hits_of(&f.searcher, &plain::parts(&m, entries, item, open));
                let whole = plain::folds(entries, item).then(|| count(&Open::default().with_whole(HashSet::from([item.first]))));
                *row = Row { sig: item.sig, shown: count(&self.open), whole };
            }
            let whole = row.whole.as_ref().filter(|w| w.len() > row.shown.len() && !f.dismissed.contains(&item.first));
            if whole.is_some() {
                forced.insert(item.first);
            }
            let room = MAX_MATCHES.saturating_sub(f.hits.len());
            f.hits.extend(whole.unwrap_or(&row.shown).iter().take(room).map(|&(p, o)| (item.first, p, o)));
        }
        for &first in forced.symmetric_difference(&f.forced) {
            self.track.stale(first);
        }
        f.open = self.open.with_whole(forced.clone());
        f.forced = forced;
        f.cur = f.cur.min(f.hits.len().saturating_sub(1));
    }

    /// L'occorrenza da portare in vista, una volta sola.
    pub(super) fn take_reveal(&mut self) -> Option<(usize, usize, u32)> {
        let f = self.marks.find.as_mut()?;
        // Se non c'è ancora niente, ciò che arriverà dopo non deve spostare la vista.
        std::mem::take(&mut f.reveal).then(|| f.current())?
    }

    pub(super) fn draw_found(&self, paper: &mut Paper, d: &mut Draw, t: &Theme, first: usize, b: &Block) {
        let Some(f) = &self.marks.find else { return };
        let current = f.current();
        for (i, p) in b.doc.pieces.iter().enumerate() {
            for (s, n) in f.searcher.find_in_utf16(&p.text, MAX_MATCHES) {
                let now = current == Some((first, i, s));
                paper.mark(d, i, s, s + n, |d, r| {
                    d.fill(r.x, r.y, r.w, r.h, hex(t.warn).with_alpha(if now { 0.55 } else { 0.25 }));
                    if now {
                        d.outline(r.x, r.y, r.w, r.h, hex(t.warn), 1.0);
                    }
                });
            }
        }
    }
}
