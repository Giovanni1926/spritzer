//! Registro dei messaggi di una conversazione: cosa si vede, scorrimento, mouse, tastiera e disegno.
//!
//! Le righe le raggruppa [`Items`] (`src/entity/chat/items.rs`), il loro aspetto è in `block.rs`,
//! quali impaginare e dove stanno in [`Track`]. Qui si tiene insieme il tutto:
//! - a ogni evento si reimpagina solo la riga cambiata, e solo se è in vista; se non è cambiato
//!   niente la disposizione non fa nulla;
//! - i punti da premere ([`Hot`](super::block::Hot)) si raggiungono col mouse o con la tastiera; ciò
//!   che riguarda solo il registro (aprire una riga, andare in fondo) si fa qui, il resto torna a
//!   chi possiede la vista come [`Action`];
//! - dopo l'ultimo blocco c'è posto per la coda ([`Log::tail_rect`]): ciò che si muove mentre
//!   l'agente ragiona sta lì, fuori dai blocchi, e si può ridisegnare da solo.

mod find;
mod marks;

use super::block::{self, Action, Block, Ctx, Fold, Look, Media, Open};
use super::track::{PAD_TOP, Track};
use super::{column, spritz};
use crate::boundary::platform::gfx::{Draw, Renderer, hex};
use crate::boundary::ui::scrollbar::{Bar, Hit};
use crate::entity::chat::agents::AgentId;
use crate::entity::chat::items::Items;
use crate::entity::chat::{Conversation, Engine, Entry, EntryKind};
use crate::entity::geom::Rect;
use crate::entity::i18n::{Lang, fill, lang, tr};
use crate::entity::style::{FONT_BODY, RADIUS_CONTROL, RADIUS_POPUP, glyph, tones};
use crate::entity::theme::Theme;
use std::path::PathBuf;

const FONT: f32 = 13.0;
/// Dimensione predefinita del font dei terminali (punti): lì i messaggi hanno la grandezza normale.
const BASE_PT: f32 = 11.0;
/// Larghezza della barra di scorrimento.
const BAR_W: f32 = 10.0;
/// Pulsante «Vai in fondo».
const END_H: f32 = 28.0;
const END_GAP: f32 = 8.0;
/// Quanti blocchi si guardano al massimo cercando il prossimo punto con la tastiera.
const FOCUS_REACH: usize = 200;
/// Spostamento oltre il quale una pressione non è più un click.
const SLOP: f32 = 4.0;

/// Punto del registro.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Spot {
    /// Numero `index` della riga che comincia dal blocco `first`.
    Hot { first: usize, index: usize },
    End,
}

/// Pressione del mouse in corso.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Press {
    Spot { spot: Spot, x: f32, y: f32 },
    /// Si sta selezionando del testo.
    Select { anchor: marks::Point },
    /// Pulsante «Copia»: (riga, riquadro).
    Copy((usize, usize)),
    /// Barra verticale: scarto dal bordo del pollice.
    Bar { off: f32 },
    /// Barra orizzontale di un riquadro.
    HBar { first: usize, region: usize, off: f32 },
}

/// Blocchi da mostrare: domande e piano che aspettano in fondo sono nella scheda sopra il campo e
/// arrivano qui con la risposta.
fn settled(conv: &Conversation) -> &[Entry] {
    let waits = |id: &str| conv.pending().iter().any(|p| p.id() == id);
    let in_card = |e: &Entry| match &e.kind {
        EntryKind::Plan { request, reply: None } => waits(&request.id),
        EntryKind::Question { request, reply: None } => waits(&request.id),
        _ => false,
    };
    let entries = conv.entries();
    &entries[..entries.iter().rposition(|e| !in_card(e)).map_or(0, |i| i + 1)]
}

/// Da cosa dipende l'impaginazione, oltre che dai messaggi.
#[derive(Clone, Debug, PartialEq)]
struct Key {
    width: f32,
    zoom: f32,
    family: String,
    lang: Lang,
    scene: Scene,
    /// Secondo corrente, solo mentre una scheda di delega lavora: la durata avanza.
    tick: u64,
}

impl Key {
    fn media(&self) -> Media<'_> {
        Media { base: &self.scene.base, dark: self.scene.dark }
    }
}

/// Ciò che del registro decide chi possiede la vista.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Scene {
    /// Cartella di lavoro dell'agente, per le immagini.
    pub base: PathBuf,
    /// Il tema è scuro, per i diagrammi.
    pub dark: bool,
    /// Grandezza del testo in punti; `None` = quella dei terminali.
    pub text: Option<f32>,
}

impl Scene {
    /// Ingrandimento rispetto alla grandezza normale.
    pub fn zoom(&self, r: &Renderer) -> f32 {
        (self.text.unwrap_or(r.font_size()) / BASE_PT).clamp(0.7, 3.0)
    }
}

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

#[derive(Default)]
pub struct Log {
    items: Items,
    track: Track<Block>,
    pub scene: Scene,
    /// Righe, passi e sezioni aperti o chiusi dall'utente.
    open: Open,
    key: Option<Key>,
    /// Conversazione e area dell'ultima disposizione.
    seen: Option<(u64, Rect)>,
    /// Scorrimento o righe aperte sono cambiati dopo l'ultima disposizione.
    moved: bool,
    area: Rect,
    zoom: f32,
    /// Altezza della coda (0 = niente).
    tail: f32,
    /// Il ragionamento in corso, mostrato nella coda.
    reasoning: Option<spritz::Reasoning>,
    /// L'ultimo blocco è una risposta che sta arrivando.
    live: bool,
    end_button: Option<Rect>,
    hover: Option<Spot>,
    focus: Option<Spot>,
    press: Option<Press>,
    /// Ultima posizione del mouse, per la barra di scorrimento.
    mouse: Option<(f32, f32)>,
    /// Selezione, ricerca e pulsante «Copia».
    marks: marks::Marks,
    /// Blocco da portare in vista alla prossima disposizione (riga che comincia da `first`).
    reveal: Option<usize>,
    /// Blocchi impaginati finora.
    #[cfg(test)]
    built: usize,
}

impl Log {
    pub fn layout(&mut self, r: &Renderer, area: Rect, conv: &Conversation) {
        let width = column(area).w;
        let zoom = self.scene.zoom(r);
        // Le schede di deleghe e subagenti al lavoro mostrano da quanto.
        let tick = if conv.has_timers() { now_ms() / 1000 } else { 0 };
        let key = Key { width, zoom, family: r.font_family().to_string(), lang: lang(), scene: self.scene.clone(), tick };
        self.take_assets();
        let same = self.key.as_ref() == Some(&key);
        let seen = Some((conv.changes(), area));
        if same && !self.moved && self.seen == seen {
            return;
        }
        if !same {
            self.track.stale_all();
            self.key = Some(key.clone());
        }
        (self.seen, self.moved, self.area, self.zoom) = (seen, false, area, zoom);
        let entries = settled(conv);
        self.reasoning = conv.thinking_since().map(|since| spritz::Reasoning::follow(self.reasoning, since));
        self.tail = self.reasoning.map_or(0.0, |_| spritz::height(zoom, r.dpi / 96.0));
        self.live = matches!(entries.last().map(|e| &e.kind), Some(EntryKind::Text { done: false, .. }));
        let kept = self.items.update(entries);
        self.refresh_find(r, entries, width, zoom, key.media());
        let reveal = self.take_reveal();
        let open = self.marks.find.as_ref().map_or(&self.open, |f| &f.open);
        let cx = Ctx { r, entries, width, zoom, open, media: Some(key.media()) };
        #[cfg(test)]
        let built = &mut self.built;
        let (items, tail) = (self.items.list(), self.tail);
        // Cambia il contatore dei test.
        #[allow(unused_mut)]
        let mut update = |track: &mut Track<Block>, kept: usize| {
            track.update(
                items,
                kept,
                area.h,
                tail,
                |i| block::guess(entries, i, width, zoom),
                |i, old| {
                    #[cfg(test)]
                    {
                        *built += 1;
                    }
                    block::build(&cx, i, old)
                },
            );
        };
        // Una scheda al lavoro aggiunge passi prima dei suoi pulsanti: il fuoco segue il suo.
        let hot = |track: &Track<Block>, first: usize| track.index(first).and_then(|i| track.slots()[i].block.as_ref()).map(|b| b.hots.iter().map(|h| h.action.clone()).collect::<Vec<_>>());
        let focused = match self.focus {
            Some(Spot::Hot { first, index }) => hot(&self.track, first).and_then(|mut h| (index < h.len()).then(|| (first, index, h.swap_remove(index)))),
            _ => None,
        };
        update(&mut self.track, kept);
        if let Some((first, index, action)) = focused
            && let Some(now) = hot(&self.track, first)
            && now.get(index) != Some(&action)
        {
            self.focus = now.iter().position(|a| *a == action).map(|index| Spot::Hot { first, index });
        }
        if let Some(at) = reveal {
            find::reveal(&mut self.track, &cx, at);
            update(&mut self.track, items.len());
        }
        if let Some(first) = self.reveal.take()
            && let Some(i) = self.track.index(first)
        {
            self.track.ensure(i, |item, old| block::build(&cx, item, old));
            let y = self.track.slots()[i].y;
            let max = self.track.scroll.max;
            self.track.scroll.pos = (y - PAD_TOP).clamp(0.0, max);
            self.track.scroll.follow = false;
        }
        let away = !self.track.scroll.follow && area.h > 3.0 * END_H;
        self.end_button = away.then(|| {
            let w = (r.ui_text_width_sized(tr("Vai in fondo"), FONT_BODY, false) + 42.0).min(area.w);
            Rect::new(area.x + (area.w - w) / 2.0, area.y + area.h - END_H - END_GAP, w, END_H)
        });
        // Sotto il mouse fermo può essere arrivato altro.
        self.hover = self.mouse.and_then(|(x, y)| self.spot_at(x, y));
        self.marks.over = self.mouse.and_then(|(x, y)| self.copy_at(x, y));
    }

    /// Immagini e diagrammi arrivati dall'ultima volta: le loro righe si reimpaginano.
    fn take_assets(&mut self) {
        let ready = |b: &Block| b.doc.assets_changed();
        let rows: Vec<usize> = self.track.slots().iter().filter(|s| s.block.as_ref().is_some_and(ready)).map(|s| s.item.first).collect();
        for first in rows {
            self.track.redo(first);
            self.recount(first);
            self.moved = true;
        }
    }

    // ---------- scorrimento ----------

    fn scroll_to(&mut self, y: f32) -> bool {
        let moved = self.track.scroll.to(y);
        self.moved |= moved;
        moved
    }

    /// Sposta il registro di `dy` DIP (positivo verso il fondo); `true` se si è mosso.
    pub fn scroll_by(&mut self, dy: f32) -> bool {
        self.scroll_to(self.track.scroll.pos + dy)
    }

    /// Una pagina in su o in giù.
    pub fn scroll_page(&mut self, up: bool) -> bool {
        let step = (self.track.scroll.view * 0.9).max(1.0);
        self.scroll_by(if up { -step } else { step })
    }

    /// Torna in fondo e ricomincia a seguire la risposta.
    pub fn scroll_to_end(&mut self) {
        self.track.scroll.follow = true;
        self.moved = true;
    }

    /// Apre la scheda della delega `id` e la porta in vista. `false` se non c'è nella conversazione.
    pub fn reveal_delegate(&mut self, conv: &Conversation, id: &str) -> bool {
        self.reveal_agent(conv, &AgentId::Delegate(id.to_string()))
    }

    /// Come [`Self::reveal_delegate`], anche per la scheda di un subagente (#290).
    pub fn reveal_agent(&mut self, conv: &Conversation, agent: &AgentId) -> bool {
        let found = conv.entries().iter().position(|e| match (&e.kind, agent) {
            (EntryKind::Delegate(c), AgentId::Delegate(id)) => &c.id == id,
            (EntryKind::Step(s), AgentId::Step(id)) => &s.step.id == id,
            _ => false,
        });
        let Some(index) = found else { return false };
        self.open.set(Fold::Row(index), true);
        self.recount(index);
        self.reveal = Some(index);
        self.track.stale(index);
        self.moved = true;
        true
    }

    /// Scorre di lato la tabella, il codice o il diff sotto il punto; `true` se si è mosso.
    pub fn scroll_side(&mut self, x: f32, y: f32, dx: f32) -> bool {
        let Some((first, bx, by)) = self.block_at(x, y) else { return false };
        let Some(b) = self.track.block_mut(first) else { return false };
        let Some(g) = b.doc.region_at(bx, by).and_then(|i| b.doc.regions.get_mut(i)) else { return false };
        let before = g.scroll;
        g.scroll = (g.scroll + dx).clamp(0.0, g.max_scroll());
        g.scroll != before
    }

    fn bar(&self) -> Option<Bar> {
        let a = self.area;
        Bar::new(true, Rect::new(a.x + a.w - BAR_W, a.y, BAR_W, a.h), a.h, self.track.scroll.max, self.track.scroll.pos)
    }

    // ---------- posizioni ----------

    /// Angolo in alto a sinistra di un blocco nella finestra.
    fn origin(&self, slot_y: f32) -> (f32, f32) {
        (column(self.area).x, self.area.y + slot_y - self.track.scroll.pos)
    }

    /// Riga sotto il punto della finestra, con il punto nelle coordinate del suo blocco.
    fn block_at(&self, x: f32, y: f32) -> Option<(usize, f32, f32)> {
        if !self.area.contains(x, y) {
            return None;
        }
        let cy = y - self.area.y + self.track.scroll.pos;
        let s = self.track.slots()[self.track.range(cy, cy)].first()?;
        let (ox, oy) = self.origin(s.y);
        Some((s.item.first, x - ox, y - oy))
    }

    fn spot_at(&self, x: f32, y: f32) -> Option<Spot> {
        if self.end_button.is_some_and(|r| r.contains(x, y)) {
            return Some(Spot::End);
        }
        if self.bar().is_some_and(|b| b.on_track(x, y)) {
            return None;
        }
        let (first, bx, by) = self.block_at(x, y)?;
        let index = self.block(first)?.hot_at(bx, by)?;
        Some(Spot::Hot { first, index })
    }

    fn block(&self, first: usize) -> Option<&Block> {
        self.track.slots()[self.track.index(first)?].block.as_ref()
    }

    fn action(&self, spot: Spot) -> Option<Action> {
        match spot {
            Spot::End => Some(Action::End),
            Spot::Hot { first, index } => Some(self.block(first)?.hots.get(index)?.action.clone()),
        }
    }

    /// Spazio della coda nella finestra, sotto l'ultimo blocco: c'è mentre l'agente ragiona. Può
    /// stare in parte o del tutto fuori vista.
    pub fn tail_rect(&self) -> Option<Rect> {
        let (x, y) = self.origin(self.track.end());
        (self.tail > 0.0).then(|| Rect::new(x, y, column(self.area).w, self.tail))
    }

    /// La coda si vede, almeno in parte.
    pub fn tail_visible(&self) -> bool {
        let a = self.area;
        a.w > 0.0 && a.h > 0.0 && self.tail_rect().is_some_and(|r| r.y < a.y + a.h && r.y + r.h > a.y)
    }

    // ---------- mouse ----------

    /// Il punto è su qualcosa che si preme (cursore a manina).
    pub fn hand_at(&self, x: f32, y: f32) -> bool {
        self.copy_hit(x, y).is_some() || self.spot_at(x, y).is_some()
    }

    /// Movimento del mouse; `true` se c'è da ridisegnare.
    pub fn mouse_move(&mut self, x: f32, y: f32) -> bool {
        match self.press {
            Some(Press::Bar { off }) => {
                let Some(to) = self.bar().map(|b| b.drag(off, x, y)) else { return false };
                return self.scroll_to(to);
            }
            Some(Press::HBar { first, region, off }) => {
                let ox = column(self.area).x;
                let Some(g) = self.track.block_mut(first).and_then(|b| b.doc.regions.get_mut(region)) else { return false };
                let before = g.scroll;
                g.scroll = g.scroll_for_thumb(x - ox - g.x - off);
                return g.scroll != before;
            }
            Some(Press::Select { anchor }) => {
                self.mouse = Some((x, y));
                self.select_from(anchor, x, y);
                return true;
            }
            // Trascinare da un punto da premere seleziona il testo.
            Some(Press::Spot { spot: Spot::Hot { .. }, x: x0, y: y0 }) if (x - x0).abs() + (y - y0).abs() > SLOP => {
                if let Some(anchor) = self.point_at(x0, y0) {
                    self.press = Some(Press::Select { anchor });
                    self.mouse = Some((x, y));
                    self.select_from(anchor, x, y);
                    return true;
                }
            }
            _ => {}
        }
        let near = |m: Option<(f32, f32)>| self.bar().is_some_and(|b| m.is_some_and(|(x, y)| b.near_thumb(x, y)));
        let bar = near(self.mouse) != near(Some((x, y)));
        let before = self.mouse;
        self.mouse = Some((x, y));
        let hover = self.spot_at(x, y);
        let over = self.copy_at(x, y);
        let on_copy = |o: Option<(usize, usize)>, m: Option<(f32, f32)>| o.and_then(|(f, i)| self.copy_rect(f, i)).zip(m).is_some_and(|(r, (x, y))| r.contains(x, y));
        let changed = hover != self.hover || over != self.marks.over || on_copy(over, before) != on_copy(over, Some((x, y)));
        self.marks.over = over;
        self.hover = hover;
        changed || bar
    }

    /// Il mouse è uscito; `true` se c'è da ridisegnare.
    pub fn mouse_leave(&mut self) -> bool {
        let bar = self.mouse.take().is_some_and(|(x, y)| self.bar().is_some_and(|b| b.near_thumb(x, y)));
        let copy = self.marks.over.take().is_some();
        self.hover.take().is_some() || copy || bar
    }

    /// Tasto sinistro premuto; `true` se il registro aspetta il rilascio.
    pub fn mouse_down(&mut self, x: f32, y: f32) -> bool {
        self.focus = None;
        self.press = None;
        if let Some(at) = self.copy_hit(x, y) {
            self.press = Some(Press::Copy(at));
            return true;
        }
        let spot = self.spot_at(x, y);
        if spot != Some(Spot::End)
            && let Some(bar) = self.bar()
            && let Some(hit) = bar.press(x, y)
        {
            match hit {
                Hit::Thumb { off } => self.press = Some(Press::Bar { off }),
                Hit::Track { forward } => {
                    self.scroll_to(bar.page(forward));
                }
            }
            return self.press.is_some();
        }
        if let Some(spot) = spot {
            self.marks.sel = None;
            self.press = Some(Press::Spot { spot, x, y });
            return true;
        }
        if let Some((first, bx, by)) = self.block_at(x, y)
            && let Some(b) = self.track.block_mut(first)
            && let Some(region) = b.doc.hbar_at(bx, by)
        {
            let g = &mut b.doc.regions[region];
            let (rel, thumb) = (bx - g.x, g.thumb_x());
            let off = if rel >= thumb && rel <= thumb + g.thumb_w() { rel - thumb } else { g.thumb_w() / 2.0 };
            g.scroll = g.scroll_for_thumb(rel - off);
            self.press = Some(Press::HBar { first, region, off });
        } else if self.area.contains(x, y)
            && let Some(anchor) = self.point_at(x, y)
        {
            self.marks.sel = None;
            self.press = Some(Press::Select { anchor });
        }
        self.press.is_some()
    }

    /// Tasto rilasciato: un click su un punto lo attiva. Restituisce ciò che il registro non sa
    /// fare da solo.
    pub fn mouse_up(&mut self, x: f32, y: f32) -> Option<Action> {
        let (spot, x0, y0) = match self.press.take() {
            Some(Press::Spot { spot, x, y }) => (spot, x, y),
            Some(Press::Copy(at)) => return self.copy_action(at).filter(|_| self.copy_hit(x, y) == Some(at)),
            _ => return None,
        };
        if (x - x0).abs() + (y - y0).abs() > SLOP {
            return None;
        }
        self.activate(spot)
    }

    pub fn mouse_cancel(&mut self) {
        self.press = None;
    }

    fn activate(&mut self, spot: Spot) -> Option<Action> {
        match self.action(spot)? {
            Action::Toggle(fold, open) => {
                self.toggle(fold, open);
                None
            }
            Action::End => {
                self.scroll_to_end();
                (self.focus, self.hover) = (None, None);
                None
            }
            other => Some(other),
        }
    }

    pub(crate) fn toggle(&mut self, fold: Fold, open: bool) {
        let first = fold.row();
        if let Some(f) = &mut self.marks.find {
            f.dismissed.insert(first);
            // La ricerca aveva aperto la riga: chiudendo un passo il resto della riga resta in vista.
            if f.forced.contains(&first) && fold != Fold::Row(first) {
                self.open.set(Fold::Row(first), true);
            }
        }
        self.open.set(fold, open);
        self.recount(first);
        self.track.stale(first);
        self.moved = true;
    }

    // ---------- tastiera ----------

    pub fn has_focus(&self) -> bool {
        self.focus.is_some()
    }

    /// Lascia il punto scelto con la tastiera; `true` se ce n'era uno.
    pub fn blur(&mut self) -> bool {
        self.focus.take().is_some()
    }

    /// Attiva il punto scelto con la tastiera.
    pub fn press_focus(&mut self) -> Option<Action> {
        self.activate(self.focus?)
    }

    /// Passa al punto precedente (`back`) o successivo e lo porta in vista. Andando avanti oltre
    /// l'ultimo si torna al campo.
    pub fn focus_step(&mut self, r: &Renderer, conv: &Conversation, back: bool) {
        let Some(key) = &self.key else { return };
        let (width, zoom, entries) = (key.width, key.zoom, conv.entries());
        // Arrivano eventi fra un frame e l'altro: le righe sono quelle dell'ultima disposizione.
        if self.track.slots().last().is_none_or(|s| s.item.end > entries.len()) {
            return;
        }
        let open = self.marks.find.as_ref().map_or(&self.open, |f| &f.open);
        let cx = Ctx { r, entries, width, zoom, open, media: Some(key.media()) };
        let current = match self.focus {
            Some(Spot::Hot { first, index }) => self.track.index(first).map(|i| (i, index)),
            _ => None,
        };
        let seen = self.track.visible();
        // Blocco da cui cominciare e punto da cui ripartire al suo interno.
        let (mut i, mut from) = match current {
            Some((i, k)) => (i as isize, Some(k)),
            None if back => (seen.end as isize - 1, None),
            None => (seen.start as isize, None),
        };
        for _ in 0..FOCUS_REACH {
            if i < 0 {
                return;
            }
            if i as usize >= self.track.slots().len() {
                self.focus = None;
                return;
            }
            let at = i as usize;
            self.track.ensure(at, |item, old| block::build(&cx, item, old));
            let count = self.track.slots()[at].block.as_ref().map_or(0, |b| b.hots.len());
            let next = match (from.take(), back) {
                (Some(k), true) => k.checked_sub(1),
                (Some(k), false) => Some(k + 1).filter(|k| *k < count),
                (None, true) => count.checked_sub(1),
                (None, false) => (count > 0).then_some(0),
            };
            if let Some(index) = next {
                self.focus = Some(Spot::Hot { first: self.track.slots()[at].item.first, index });
                self.reveal(at, index);
                return;
            }
            i += if back { -1 } else { 1 };
        }
    }

    fn reveal(&mut self, slot: usize, index: usize) {
        self.moved = true;
        let s = &self.track.slots()[slot];
        let Some(r) = s.block.as_ref().and_then(|b| b.hots.get(index)?.rects.first().copied()) else { return };
        let (top, bottom) = (s.y + r.y, s.y + r.y + r.h);
        let (pos, view) = (self.track.scroll.pos, self.track.scroll.view);
        // In basso c'è il pulsante «Vai in fondo».
        let below = END_H + 2.0 * END_GAP;
        if top < pos + PAD_TOP {
            self.scroll_to(top - PAD_TOP);
        } else if bottom > pos + view - below {
            self.scroll_to(bottom - view + below);
        }
    }

    // ---------- disegno ----------

    /// `focused`: la tastiera è in questa conversazione.
    pub fn draw(&self, d: &mut Draw, t: &Theme, area: Rect, engine: Engine, focused: bool) {
        if area.h <= 0.0 {
            return;
        }
        let col = column(area);
        d.push_clip(area.x, area.y, area.w, area.h);
        if self.track.slots().is_empty() && self.tail == 0.0 {
            let text = fill("Scrivi il primo messaggio a {}.", &[engine.name()]);
            let w = d.r.ui_text_width_sized(&text, FONT, false).min(col.w);
            d.ui_text_sized(&text, col.x + (col.w - w) / 2.0, area.y + area.h / 2.0 - 10.0, w + 2.0, 20.0, hex(crate::entity::style::secondary(t)), FONT, false);
        }
        let seen = self.track.visible();
        for s in &self.track.slots()[seen] {
            if let Some(b) = &s.block {
                self.draw_block(d, t, s.item.first, b, self.origin(s.y), focused);
            }
        }
        if self.live
            && let Some(s) = self.track.slots().last()
            && let Some(c) = s.block.as_ref().and_then(Block::caret)
        {
            let (ox, oy) = self.origin(s.y);
            let h = (14.0 * self.zoom).min(c.h);
            d.fill(ox + c.x + 2.0, oy + c.y + (c.h - h) / 2.0, c.w * self.zoom, h, hex(t.terminal.cursor));
        }
        if let Some(r) = self.tail_rect() {
            self.draw_tail(d, t, r);
        }
        d.pop_clip();
        if let Some(bar) = self.bar() {
            bar.draw(d, t, self.mouse);
        }
        self.draw_copy(d, t);
        if let Some(r) = self.end_button {
            self.draw_end(d, t, r);
        }
    }

    fn draw_block(&self, d: &mut Draw, t: &Theme, first: usize, b: &Block, (ox, oy): (f32, f32), focused: bool) {
        let of = |spot: Option<Spot>| match spot {
            Some(Spot::Hot { first: f, index }) if f == first => b.hots.get(index),
            _ => None,
        };
        let hover = of(self.hover);
        if let Some(h) = hover.filter(|h| h.look == Look::Fill) {
            for r in b.hot_rects(h) {
                d.fill_round(ox + r.x, oy + r.y, r.w, r.h, RADIUS_CONTROL, hex(tones(t).hover_pane));
            }
        }
        let top = self.area.y - oy;
        let mut paper = b.doc.paper(ox, oy, top, top + self.area.h);
        paper.under(d, t);
        self.draw_marks(&mut paper, d, t, first, b, focused);
        paper.text(d, t, t);
        let hot = match self.press {
            Some(Press::HBar { first: f, region, .. }) if f == first => Some(region),
            _ => None,
        };
        paper.bars(d, t, hot);
        if let Some(h) = hover.filter(|h| h.look == Look::Underline) {
            for r in b.hot_rects(h) {
                d.fill(ox + r.x, oy + r.y + r.h - 2.0, r.w, 1.0, hex(t.fg));
            }
        }
        if let Some(h) = of(self.focus).filter(|_| focused) {
            for r in b.hot_rects(h) {
                d.outline_round(ox + r.x - 1.5, oy + r.y - 0.5, r.w + 3.0, r.h + 1.0, RADIUS_CONTROL, hex(t.accent), 1.0);
            }
        }
    }

    /// Coda del registro mentre l'agente ragiona.
    fn draw_tail(&self, d: &mut Draw, t: &Theme, r: Rect) {
        let Some(what) = self.reasoning else { return };
        spritz::draw(d, t, r, self.zoom, what, super::now_ms(), d.r.animations_enabled());
    }

    fn draw_end(&self, d: &mut Draw, t: &Theme, r: Rect) {
        let o = tones(t);
        let hover = self.hover == Some(Spot::End);
        d.fill_round(r.x, r.y, r.w, r.h, RADIUS_POPUP, hex(if hover { o.hover_raised } else { o.raised }));
        d.outline_round(r.x + 0.5, r.y + 0.5, r.w - 1.0, r.h - 1.0, RADIUS_POPUP, hex(o.border_strong), 1.0);
        d.glyph(glyph::DOWN, r.x + 10.0, r.y, 12.0, r.h, 10.0, hex(t.fg));
        d.ui_text_sized(tr("Vai in fondo"), r.x + 28.0, r.y, (r.w - 30.0).max(0.0), r.h, hex(t.fg), FONT_BODY, false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::chat::{ChatEvent, Recorded, Step, StepKind, StepStatus, TurnEnd, UserMessage};
    use std::time::{Duration, Instant};

    const AREA: Rect = Rect { x: 0.0, y: 0.0, w: 760.0, h: 700.0 };

    fn renderer() -> Renderer {
        Renderer::new(96.0, "Consolas", BASE_PT).unwrap()
    }

    fn fixture() -> Conversation {
        let file = include_str!("../../../../tests/fixtures/chat/turno.jsonl");
        let mut c = Conversation::default();
        for l in file.lines().filter(|l| !l.trim().is_empty()) {
            let r: Recorded = serde_json::from_str(l).unwrap();
            c.apply(r.event, r.at);
        }
        c
    }

    /// Testo di ogni riga, pezzi separati da `|`.
    fn texts(log: &Log) -> Vec<String> {
        let text = |b: &Block| b.doc.pieces.iter().map(|p| p.text.as_str()).collect::<Vec<_>>().join("|");
        log.track.slots().iter().map(|s| s.block.as_ref().map_or(String::new(), text)).collect()
    }

    fn spot(log: &Log, action: &Action) -> Rect {
        let col = column(log.area);
        for s in log.track.slots() {
            let Some(b) = &s.block else { continue };
            if let Some(h) = b.hots.iter().find(|h| h.action == *action) {
                let r = b.hot_rects(h).next().unwrap();
                return Rect::new(col.x + r.x, log.area.y + s.y - log.track.scroll.pos + r.y, r.w, r.h);
            }
        }
        panic!("manca {action:?}");
    }

    fn click(log: &mut Log, action: &Action) -> Option<Action> {
        let r = spot(log, action);
        // Vicino all'inizio: più in là ci può essere sopra un altro punto.
        let (x, y) = (r.x + 2.0, r.cy());
        assert!(log.mouse_down(x, y));
        log.mouse_up(x, y)
    }

    /// Domande e piano in attesa stanno nella scheda: nel registro compaiono con la risposta.
    #[test]
    fn what_waits_in_a_card_is_not_repeated() {
        use crate::entity::chat::{PlanRequest, Reply};
        let r = renderer();
        let mut c = Conversation::default();
        c.send(UserMessage::text("pianifica"), 0);
        let mut log = Log::default();
        c.apply(ChatEvent::Plan { request: PlanRequest { id: "p".into(), text: "Un **piano**".into() } }, 1);
        log.layout(&r, AREA, &c);
        assert_eq!(texts(&log), ["pianifica"]);
        c.answer("p", Reply::Deny { message: Some("più corto".into()) }, None, 2);
        log.layout(&r, AREA, &c);
        let t = texts(&log);
        assert!(t.len() == 2 && t[1].contains("Un piano") && t[1].contains("più corto"), "{t:?}");
    }

    #[test]
    fn a_lost_session_offers_a_new_conversation() {
        use crate::entity::chat::{ChatError, ErrorKind};
        let r = renderer();
        let mut c = Conversation::default();
        c.send(UserMessage::text("ciao"), 1);
        c.apply(ChatEvent::Error { error: ChatError::new(ErrorKind::SessionLost, "Persa") }, 2);
        let mut log = Log::default();
        log.layout(&r, AREA, &c);
        assert_eq!(click(&mut log, &Action::NewChat), Some(Action::NewChat));
    }

    /// Il file di un allegato può sparire: il messaggio resta e lo dice.
    #[test]
    fn a_missing_attachment_leaves_the_message_readable() {
        use crate::entity::chat::Attachment;
        let image = |path: &str| Attachment { path: path.into(), mime: "image/png".into() };
        let r = renderer();
        let mut c = Conversation::default();
        let attachments = vec![image("C:\\manca-davvero\\schermo.png"), image("image.png")];
        c.send(UserMessage { attachments, ..UserMessage::text("guarda qui") }, 1);
        let mut log = Log::default();
        log.layout(&r, AREA, &c);
        let t = &texts(&log)[0];
        assert!(t.starts_with("guarda qui") && t.contains("schermo.png (") && t.ends_with("), image.png"), "{t}");
    }

    #[test]
    fn a_recorded_turn_becomes_rows_and_cards() {
        let r = renderer();
        let c = fixture();
        let mut log = Log::default();
        log.layout(&r, Rect { h: 5000.0, ..AREA }, &c);
        let t = texts(&log);
        assert!(t[0].starts_with("Collega i codici sconto"), "{t:#?}");
        assert_eq!(t[1], "Ragionamento|2,1 s");
        assert_eq!(t[3], "2 letture · 1 ricerca");
        assert_eq!(t[5], "src/cart.ts|Apri diff|+4|−1");
        assert_eq!(t[6], "tests/cart.test.ts|Apri diff|+6");
        assert_eq!(t[7], "Eseguito|npm test -- --reporter=dot|27 test passati · 5,7 s");
        assert!(t[8].contains("Codice|Carrello|Sconto|Totale|WELCOME10|48,00 €"), "{}", t[8]);
        assert_eq!(t.len(), 9);
        assert!(!log.live && log.tail == 0.0 && log.end_button.is_none());
    }

    #[test]
    fn rows_open_with_a_click_and_files_are_handed_over() {
        let r = renderer();
        let c = fixture();
        let mut log = Log::default();
        let area = Rect { h: 5000.0, ..AREA };
        log.layout(&r, area, &c);
        let steps = log.track.slots()[3].item.first;
        assert_eq!(click(&mut log, &Action::Toggle(Fold::Row(steps), true)), None);
        log.layout(&r, area, &c);
        let t = &texts(&log)[3];
        assert!(t.contains("src/discounts.ts") && t.contains("Cercato|applyDiscount|1 risultato"), "{t}");
        click(&mut log, &Action::Toggle(Fold::Row(steps), false));
        log.layout(&r, area, &c);
        assert_eq!(texts(&log)[3], "2 letture · 1 ricerca");
        let file = Action::File { path: "src/cart.ts".into(), line: Some(2) };
        assert_eq!(click(&mut log, &file), Some(file.clone()), "alla riga modificata");
        let diff = Action::Diff("src/cart.ts".into());
        assert_eq!(click(&mut log, &diff), Some(diff.clone()));
        // Trascinare non è un click.
        let at = spot(&log, &diff);
        log.mouse_down(at.cx(), at.cy());
        assert_eq!(log.mouse_up(at.cx() + 30.0, at.cy()), None);
        // Un riquadro di file nasce chiuso: si apre con un click e con un altro si richiude.
        let card = log.track.slots()[5].item.first;
        click(&mut log, &Action::Toggle(Fold::Row(card), true));
        log.layout(&r, area, &c);
        let t = &texts(&log)[5];
        assert!(t.starts_with("src/cart.ts|Apri diff|+4|−1|import type"), "{t}");
        click(&mut log, &Action::Toggle(Fold::Row(card), false));
        log.layout(&r, area, &c);
        assert_eq!(texts(&log)[5], "src/cart.ts|Apri diff|+4|−1");
    }

    #[test]
    fn file_cards_start_closed_whatever_their_size() {
        use crate::entity::chat::{FileChange, FileDiff};
        let r = renderer();
        let mut c = Conversation::default();
        for n in [1, 31, 500] {
            let diff = FileDiff::from_texts("", &"x\n".repeat(n));
            let change = FileChange { id: format!("f{n}"), path: format!("a{n}.rs"), diff, ..Default::default() };
            c.apply(ChatEvent::File { change }, 1);
        }
        let mut log = Log::default();
        log.layout(&r, AREA, &c);
        let closed = ["a1.rs|Apri diff|+1", "a31.rs|Apri diff|+31", "a500.rs|Apri diff|+500"];
        assert_eq!(texts(&log), closed);
        // Anche l'altezza presunta di una riga mai impaginata è quella da chiusa.
        for s in log.track.slots() {
            assert_eq!(block::guess(c.entries(), &s.item, AREA.w, 1.0), super::super::file_card::HEAD_H);
        }
        // La scelta dell'utente resta anche quando il registro si reimpagina.
        let first = log.track.slots()[0].item.first;
        click(&mut log, &Action::Toggle(Fold::Row(first), true));
        log.layout(&r, Rect { w: 500.0, ..AREA }, &c);
        assert_eq!(texts(&log), ["a1.rs|Apri diff|+1|x", closed[1], closed[2]]);
    }

    /// Dentro una riga di passi ognuno si apre da solo, e una sezione `<details>` pure.
    #[test]
    fn steps_and_sections_open_one_by_one() {
        let r = renderer();
        let mut c = Conversation::default();
        c.send(UserMessage::text("vai"), 1);
        for (id, kind, out) in [("a", StepKind::Read, "contenuto"), ("b", StepKind::Execute, "uscita")] {
            c.apply(ChatEvent::Step { step: Step { id: id.into(), kind, title: id.into(), ..Default::default() } }, 2);
            c.apply(ChatEvent::StepDone { id: id.into(), status: StepStatus::Done, summary: None, output: Some(out.into()), exit_code: None }, 3);
        }
        c.apply(ChatEvent::Text { item: "m".into(), text: "<details><summary>Altro</summary>\n\nnascosto\n</details>\n\nfine".into() }, 4);
        let mut log = Log::default();
        log.layout(&r, AREA, &c);
        assert_eq!(texts(&log)[1..], ["1 lettura · 1 comando", "Altro|fine"]);
        click(&mut log, &Action::Toggle(Fold::Row(1), true));
        log.layout(&r, AREA, &c);
        assert_eq!(texts(&log)[1], "1 lettura · 1 comando|Letto|a|righe: 1|Eseguito|b|righe: 1");
        click(&mut log, &Action::Toggle(Fold::Step(1, 2), true));
        click(&mut log, &Action::Toggle(Fold::Section(3, 0), true));
        log.layout(&r, AREA, &c);
        assert_eq!(texts(&log)[1..], ["1 lettura · 1 comando|Letto|a|righe: 1|Eseguito|b|righe: 1|uscita", "Altro|nascosto|fine"]);
        // Con la ricerca si apre ciò che contiene la parola; richiuso un passo il resto rimane.
        log.find("contenuto");
        log.layout(&r, AREA, &c);
        assert_eq!(log.find_status(), Some((1, 0)));
        assert!(texts(&log)[1].contains("|contenuto|"));
        click(&mut log, &Action::Toggle(Fold::Step(1, 1), false));
        log.layout(&r, AREA, &c);
        assert_eq!(texts(&log)[1], "1 lettura · 1 comando|Letto|a|righe: 1|Eseguito|b|righe: 1|uscita");
        assert_eq!(log.find_status(), Some((0, 0)));
    }

    #[test]
    fn the_keyboard_reaches_every_point_and_goes_back() {
        let r = renderer();
        let c = fixture();
        let mut log = Log::default();
        log.layout(&r, AREA, &c);
        let mut seen = Vec::new();
        loop {
            let before = log.focus;
            log.focus_step(&r, &c, true);
            log.layout(&r, AREA, &c);
            if log.focus == before {
                break;
            }
            let Some(Spot::Hot { first, .. }) = log.focus else { panic!() };
            seen.push(log.action(log.focus.unwrap()).unwrap());
            let s = &log.track.slots()[log.track.index(first).unwrap()];
            assert!(s.y + s.h >= log.track.scroll.pos && s.y <= log.track.scroll.pos + AREA.h, "in vista");
        }
        assert!(seen.contains(&Action::Diff("src/cart.ts".into())), "{seen:?}");
        assert!(matches!(seen.last(), Some(Action::Toggle(..))), "il primo punto è il ragionamento");
        for _ in 0..seen.len() {
            log.focus_step(&r, &c, false);
        }
        assert!(!log.has_focus(), "oltre l'ultimo si torna al campo");
    }

    #[test]
    fn while_it_thinks_there_is_room_after_the_messages() {
        let r = renderer();
        let mut c = Conversation::default();
        c.send(UserMessage::text("ciao"), 1);
        c.apply(ChatEvent::Thinking { item: "t".into(), text: "uhm".into() }, 2);
        let mut log = Log::default();
        log.layout(&r, AREA, &c);
        let tail = log.tail_rect().unwrap();
        assert!(tail.y > 40.0 && tail.h == 48.0 && tail.x == column(AREA).x);
        assert!(log.tail_visible());
        c.apply(ChatEvent::Text { item: "m".into(), text: "Eccomi".into() }, 3);
        log.layout(&r, AREA, &c);
        assert!(log.tail_rect().is_none() && log.live);
        let caret = log.track.slots().last().unwrap().block.as_ref().unwrap().caret().unwrap();
        assert!(caret.x > 20.0);
        c.apply(ChatEvent::TurnEnded { end: TurnEnd::Interrupted }, 4);
        log.layout(&r, AREA, &c);
        assert!(!log.live && texts(&log).last().unwrap() == "Interrotto");
    }

    /// Conversazione di `turns` turni con testo, passi e codice.
    fn long(turns: usize) -> Conversation {
        let mut c = Conversation::default();
        for n in 0..turns {
            let at = n as u64 * 1000;
            c.send(UserMessage::text(format!("Domanda {n}: come si fa a sistemare questo pezzo di codice?")), at);
            for k in 0..2 {
                let id = format!("s{n}-{k}");
                c.apply(ChatEvent::Step { step: Step { id: id.clone(), kind: StepKind::Read, title: format!("src/file{k}.rs"), ..Default::default() } }, at);
                c.apply(ChatEvent::StepDone { id, status: StepStatus::Done, summary: Some("40 righe".into()), output: None, exit_code: None }, at);
            }
            let text = format!("Risposta **{n}** con `codice`, [un link](https://example.com) e un elenco:\n\n- uno\n- due\n\n```rust\nfn f{n}() {{}}\n```\n");
            c.apply(ChatEvent::Text { item: "m".into(), text }, at);
            c.apply(ChatEvent::TurnEnded { end: TurnEnd::Completed }, at);
        }
        c
    }

    /// 6000 messaggi: aprire, ricevere un frammento e stare fermi costano come in una chat corta.
    /// I tempi si leggono con `--nocapture`; i limiti sono larghi perché la suite gira in debug.
    #[test]
    fn thousands_of_messages_cost_like_a_few() {
        let r = renderer();
        let mut c = long(3000);
        let mut log = Log::default();
        let open = Instant::now();
        log.layout(&r, AREA, &c);
        let open = open.elapsed();
        assert!(log.built < 40, "aprendo: {}", log.built);

        c.send(UserMessage::text("ancora"), 9_000_000);
        log.layout(&r, AREA, &c);
        let from = log.built;
        let mut slowest = Duration::ZERO;
        let stream = Instant::now();
        for i in 0..300 {
            c.apply(ChatEvent::Text { item: "m".into(), text: format!("parola{i} ") }, 9_000_001);
            let one = Instant::now();
            log.layout(&r, AREA, &c);
            slowest = slowest.max(one.elapsed());
        }
        let stream = stream.elapsed();
        assert_eq!(log.built - from, 300, "un blocco per frammento");

        let still = log.built;
        let idle = Instant::now();
        for _ in 0..1000 {
            log.layout(&r, AREA, &c);
        }
        let idle = idle.elapsed();
        assert_eq!(log.built, still, "a riposo niente");
        assert!(!log.mouse_move(5.0, 5.0) && !log.mouse_move(6.0, 6.0), "il mouse sul vuoto non ridisegna");

        let wheel = Instant::now();
        for _ in 0..300 {
            log.scroll_by(-60.0);
            log.layout(&r, AREA, &c);
        }
        let wheel = wheel.elapsed();
        assert!(log.end_button.is_some());
        println!("apertura {open:?} · frammento {:?} (peggiore {slowest:?}) · a riposo {:?} · scatto di rotella {:?}", stream / 300, idle / 1000, wheel / 300);
        assert!(stream / 300 < Duration::from_millis(16), "{stream:?}");
    }

    #[test]
    fn a_wider_pane_and_a_bigger_font_lay_out_again() {
        let mut r = renderer();
        let c = fixture();
        let mut log = Log::default();
        log.layout(&r, AREA, &c);
        // Con le schede dei file chiuse il turno sta quasi tutto in vista: aperte, c'è da scorrere.
        for row in [5, 6] {
            let first = log.track.slots()[row].item.first;
            log.toggle(Fold::Row(first), true);
        }
        log.layout(&r, AREA, &c);
        let (h, built) = (log.track.scroll.max, log.built);
        assert!(h > 0.0, "il turno non entra in vista");
        log.layout(&r, Rect { w: 320.0, ..AREA }, &c);
        assert!(log.built > built && log.track.scroll.max > h, "più stretto, più lungo");
        let narrow = texts(&log);
        assert!(narrow.iter().any(|t| t.starts_with("src/cart.ts|+4|−1")), "nel pane stretto resta il nome: {narrow:#?}");
        r.set_font_size(16.5).unwrap();
        let built = log.built;
        log.layout(&r, AREA, &c);
        assert!(log.built > built && log.zoom == 1.5);
        for (w, h) in [(0.0, 0.0), (12.0, 9.0), (60.0, 40.0), (120.0, 90.0)] {
            log.layout(&r, Rect { w, h, ..AREA }, &c);
        }
    }
}
