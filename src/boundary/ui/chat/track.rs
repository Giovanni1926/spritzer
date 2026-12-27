//! Colonna di blocchi che scorre: quali sono impaginati, dove stanno e cosa si vede.
//!
//! Si impagina solo ciò che è in vista (e poco intorno); per il resto basta un'altezza, vera se il
//! blocco è già stato impaginato, stimata altrimenti. Quando una stima si corregge, ciò che si sta
//! guardando resta fermo: la posizione è legata al blocco in cima alla vista, non al contenuto
//! totale. Chi è in fondo ci resta mentre il testo arriva.
//!
//! Non conosce né il disegno né la conversazione: come si costruisce un blocco lo dice chi chiama.

use crate::entity::chat::items::Item;

/// Spazio fra un blocco e il successivo; le righe basse vicine stanno attaccate.
pub const GAP: f32 = 12.0;
pub const PAD_TOP: f32 = 16.0;
const PAD_BOTTOM: f32 = 20.0;
/// Distanza dal fondo entro cui lo scorrimento segue ancora la risposta.
const STICK: f32 = 4.0;
/// Blocchi impaginati tenuti in memoria: oltre si buttano quelli lontani dalla vista.
const KEEP: usize = 300;

/// Blocco della colonna.
pub struct Slot<B> {
    pub item: Item,
    /// Inizio e altezza nel contenuto (che comincia da 0).
    pub y: f32,
    pub h: f32,
    pub block: Option<B>,
    /// Il blocco c'è ma non corrisponde più a ciò che deve mostrare.
    stale: bool,
}

/// Posizione di scorrimento.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Scroll {
    pub pos: f32,
    /// Segue il fondo finché l'utente non si sposta in su.
    pub follow: bool,
    /// Scorrimento massimo e altezza visibile dell'ultima disposizione.
    pub max: f32,
    pub view: f32,
}

impl Default for Scroll {
    fn default() -> Self {
        Self { pos: 0.0, follow: true, max: 0.0, view: 0.0 }
    }
}

impl Scroll {
    /// Porta la posizione a `y`; `true` se è cambiata.
    pub fn to(&mut self, y: f32) -> bool {
        let before = self.pos;
        self.pos = y.clamp(0.0, self.max);
        self.follow = self.max - self.pos <= STICK;
        self.pos != before
    }
}

pub struct Track<B> {
    slots: Vec<Slot<B>>,
    pub scroll: Scroll,
    /// Inizio dello spazio dopo l'ultimo blocco.
    end: f32,
}

impl<B> Default for Track<B> {
    fn default() -> Self {
        Self { slots: Vec::new(), scroll: Scroll::default(), end: PAD_TOP }
    }
}

impl<B> Track<B> {
    pub fn slots(&self) -> &[Slot<B>] {
        &self.slots
    }

    /// Dove comincia la coda, dopo l'ultimo blocco.
    pub fn end(&self) -> f32 {
        self.end
    }

    /// Indice del blocco della riga che comincia da `first`.
    pub fn index(&self, first: usize) -> Option<usize> {
        self.slots.binary_search_by_key(&first, |s| s.item.first).ok()
    }

    pub fn block_mut(&mut self, first: usize) -> Option<&mut B> {
        let i = self.index(first)?;
        self.slots[i].block.as_mut()
    }

    /// Blocchi che toccano il tratto `[y0, y1]` del contenuto.
    pub fn range(&self, y0: f32, y1: f32) -> std::ops::Range<usize> {
        let from = self.slots.partition_point(|s| s.y + s.h < y0);
        from..from + self.slots[from..].partition_point(|s| s.y <= y1)
    }

    /// Blocchi in vista.
    pub fn visible(&self) -> std::ops::Range<usize> {
        self.range(self.scroll.pos, self.scroll.pos + self.scroll.view)
    }

    /// Tutti i blocchi vanno rifatti (larghezza, font o lingua cambiati). Le altezze di prima
    /// restano come stima.
    pub fn stale_all(&mut self) {
        self.slots.iter_mut().for_each(|s| s.stale = true);
    }

    /// Il blocco `first` va rifatto perché l'utente l'ha aperto o chiuso: resta fermo dov'è, anche
    /// se si stava seguendo il fondo.
    pub fn stale(&mut self, first: usize) {
        if let Some(i) = self.index(first) {
            self.slots[i].stale = true;
            self.scroll.follow = false;
        }
    }

    /// Il blocco `first` va rifatto perché è arrivata un'immagine: chi segue il fondo ci resta.
    pub fn redo(&mut self, first: usize) {
        if let Some(i) = self.index(first) {
            self.slots[i].stale = true;
        }
    }

    /// Allinea i blocchi alle righe `items`, le cui prime `kept` sono rimaste com'erano; `tail` è
    /// l'altezza di ciò che segue l'ultimo blocco (0 = niente). `build` impagina una riga (riceve il
    /// blocco di prima, se c'è) e ne dà l'altezza.
    pub fn update(&mut self, items: &[Item], kept: usize, view: f32, tail: f32, guess: impl Fn(&Item) -> f32, mut build: impl FnMut(&Item, Option<B>) -> (B, f32)) {
        let anchor = self.anchor();
        self.merge(items, kept.min(self.slots.len()), guess);
        self.scroll.view = view;
        let mut built = false;
        loop {
            self.place(tail);
            self.hold(anchor);
            let margin = view * 0.5;
            let mut any = false;
            for i in self.range(self.scroll.pos - margin, self.scroll.pos + view + margin) {
                let s = &mut self.slots[i];
                if s.stale || s.block.is_none() {
                    let (block, h) = build(&s.item, s.block.take());
                    (s.block, s.h, s.stale) = (Some(block), h, false);
                    any = true;
                }
            }
            if !any {
                break;
            }
            built = true;
        }
        self.scroll.follow |= self.scroll.max - self.scroll.pos <= STICK;
        if built {
            self.forget();
        }
    }

    /// Impagina il blocco `i`, se manca, per raggiungerlo con la tastiera.
    pub fn ensure(&mut self, i: usize, build: impl FnOnce(&Item, Option<B>) -> (B, f32)) {
        let s = &mut self.slots[i];
        if s.block.is_some() && !s.stale {
            return;
        }
        let anchor = self.anchor();
        let s = &mut self.slots[i];
        let before = s.h;
        let (block, h) = build(&s.item, s.block.take());
        (s.block, s.h, s.stale) = (Some(block), h, false);
        for s in &mut self.slots[i + 1..] {
            s.y += h - before;
        }
        self.end += h - before;
        self.scroll.max = (self.scroll.max + h - before).max(0.0);
        self.hold(anchor);
    }

    /// Blocco da tenere fermo: il primo già impaginato in vista, o il primo se non ce n'è.
    /// (riga, distanza dalla cima della vista).
    fn anchor(&self) -> Option<(usize, f32)> {
        let seen = &self.slots[self.visible()];
        let s = seen.iter().find(|s| s.block.is_some()).or(seen.first())?;
        Some((s.item.first, s.y - self.scroll.pos))
    }

    fn hold(&mut self, anchor: Option<(usize, f32)>) {
        let s = &mut self.scroll;
        if s.follow {
            s.pos = s.max;
            return;
        }
        if let Some((first, dy)) = anchor {
            let i = self.slots.partition_point(|s| s.item.first <= first).saturating_sub(1);
            if let Some(slot) = self.slots.get(i) {
                s.pos = slot.y - dy;
            }
        }
        s.pos = s.pos.clamp(0.0, s.max);
    }

    fn merge(&mut self, items: &[Item], kept: usize, guess: impl Fn(&Item) -> f32) {
        if kept == items.len() && kept == self.slots.len() {
            return;
        }
        let mut old = self.slots.split_off(kept).into_iter().peekable();
        for item in &items[kept..] {
            while old.next_if(|s| s.item.first < item.first).is_some() {}
            self.slots.push(match old.next_if(|s| s.item.first == item.first) {
                Some(s) => Slot { item: *item, stale: s.stale || s.item.sig != item.sig, ..s },
                None => Slot { item: *item, y: 0.0, h: guess(item), block: None, stale: false },
            });
        }
    }

    fn place(&mut self, tail: f32) {
        let mut y = PAD_TOP;
        let mut slim = false;
        for (i, s) in self.slots.iter_mut().enumerate() {
            if i > 0 && !(slim && s.item.slim) {
                y += GAP;
            }
            s.y = y;
            y += s.h;
            slim = s.item.slim;
        }
        if tail > 0.0 && !self.slots.is_empty() {
            y += GAP;
        }
        self.end = y;
        self.scroll.max = (y + tail + PAD_BOTTOM - self.scroll.view).max(0.0);
    }

    fn forget(&mut self) {
        if self.slots.iter().filter(|s| s.block.is_some()).count() <= KEEP {
            return;
        }
        let near = self.visible();
        let near = near.start.saturating_sub(KEEP / 3)..near.end + KEEP / 3;
        for (i, s) in self.slots.iter_mut().enumerate() {
            if !near.contains(&i) {
                s.block = None;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn items(n: usize) -> Vec<Item> {
        (0..n).map(|i| Item { first: i, end: i + 1, sig: 0, slim: false }).collect()
    }

    /// Aggiorna con blocchi alti `h` (stimati 40) in una vista di 500 e dice quali ha impaginato.
    fn run(t: &mut Track<usize>, items: &[Item], kept: usize, h: impl Fn(usize) -> f32) -> Vec<usize> {
        let mut built = Vec::new();
        t.update(items, kept, 500.0, 0.0, |_| 40.0, |i, _| {
            built.push(i.first);
            (i.first, h(i.first))
        });
        built
    }

    /// Riga in cima alla vista e quanto ne è nascosto.
    fn top(t: &Track<usize>) -> (usize, f32) {
        let s = &t.slots()[t.visible().start];
        (s.item.first, t.scroll.pos - s.y)
    }

    #[test]
    fn a_long_chat_lays_out_only_what_is_seen() {
        let mut t = Track::default();
        let mut all = items(5000);
        let built = run(&mut t, &all, 0, |_| 100.0);
        assert!(built.len() < 40 && built.contains(&4999), "{}", built.len());
        assert_eq!(t.scroll.pos, t.scroll.max, "si apre in fondo");
        // Un frammento alla volta nell'ultimo messaggio: si rifà solo quello.
        for n in 1..=100u64 {
            all[4999].sig = n;
            assert_eq!(run(&mut t, &all, 4999, |i| if i == 4999 { 100.0 + n as f32 } else { 100.0 }), [4999]);
            assert_eq!(t.scroll.pos, t.scroll.max);
        }
        assert!(run(&mut t, &all, 5000, |_| 100.0).is_empty(), "a riposo non si impagina niente");
    }

    #[test]
    fn a_change_out_of_sight_waits() {
        let mut t = Track::default();
        let mut all = items(200);
        run(&mut t, &all, 0, |_| 100.0);
        all[0].sig = 9;
        assert!(run(&mut t, &all, 0, |_| 100.0).is_empty());
        t.scroll.to(0.0);
        assert!(run(&mut t, &all, 200, |_| 100.0).contains(&0));
    }

    #[test]
    fn whoever_scrolled_up_stays_put() {
        let mut t = Track::default();
        let mut all = items(50);
        run(&mut t, &all, 0, |_| 100.0);
        t.scroll.to(t.scroll.max - 1000.0);
        run(&mut t, &all, 50, |_| 100.0);
        assert!(!t.scroll.follow);
        let before = top(&t);
        all.extend(items(60).split_off(50));
        run(&mut t, &all, 50, |_| 100.0);
        assert_eq!(top(&t), before);
        // Tornato in fondo riprende a seguire.
        t.scroll.to(f32::MAX);
        assert!(t.scroll.follow);
        all.extend(items(61).split_off(60));
        run(&mut t, &all, 60, |_| 100.0);
        assert_eq!(t.scroll.pos, t.scroll.max);
    }

    #[test]
    fn wrong_guesses_above_do_not_move_the_view() {
        let mut t = Track::default();
        let all = items(500);
        run(&mut t, &all, 0, |_| 300.0);
        // Si sale a piccoli passi dentro blocchi mai impaginati (stimati 40, veri 300).
        for _ in 0..200 {
            let y = t.scroll.pos - 60.0;
            let seen: Vec<(usize, f32)> = t.slots()[t.range(y, y + 500.0)].iter().filter(|s| s.block.is_some()).map(|s| (s.item.first, s.y - y)).collect();
            t.scroll.to(y);
            run(&mut t, &all, 500, |_| 300.0);
            for (first, dy) in seen {
                let s = &t.slots()[t.index(first).unwrap()];
                assert!((s.y - t.scroll.pos - dy).abs() < 0.5, "la riga {first} si è spostata");
            }
        }
    }

    #[test]
    fn opening_a_block_keeps_it_where_it_is() {
        let mut t = Track::default();
        let all = items(20);
        run(&mut t, &all, 0, |_| 100.0);
        let y = t.slots()[18].y - t.scroll.pos;
        t.stale(18);
        run(&mut t, &all, 20, |i| if i == 18 { 900.0 } else { 100.0 });
        assert_eq!(t.slots()[18].y - t.scroll.pos, y);
        assert!(!t.scroll.follow, "non si segue più il fondo");
        t.stale(18);
        run(&mut t, &all, 20, |_| 100.0);
        assert!(t.scroll.follow, "richiuso si è di nuovo in fondo");
    }

    #[test]
    fn a_new_width_rebuilds_only_the_view() {
        let mut t = Track::default();
        let all = items(3000);
        run(&mut t, &all, 0, |_| 100.0);
        t.scroll.to(t.scroll.max / 2.0);
        run(&mut t, &all, 3000, |_| 100.0);
        let first = top(&t).0;
        t.stale_all();
        assert!(run(&mut t, &all, 3000, |_| 150.0).len() < 40);
        assert_eq!(top(&t).0, first);
    }

    #[test]
    fn far_blocks_are_forgotten() {
        let mut t = Track::default();
        let all = items(3000);
        run(&mut t, &all, 0, |_| 100.0);
        while t.scroll.pos > 0.0 {
            t.scroll.to(t.scroll.pos - 400.0);
            run(&mut t, &all, 3000, |_| 100.0);
            assert!(t.slots().iter().filter(|s| s.block.is_some()).count() <= KEEP + 40);
        }
        assert_eq!(top(&t).0, 0);
        assert!(t.slots().iter().all(|s| s.h == 100.0), "l'altezza vera resta");
    }

    #[test]
    fn rows_merge_and_vanish_without_rebuilding_the_rest() {
        let mut t = Track::default();
        run(&mut t, &items(6), 0, |_| 30.0);
        // La riga 3 sparisce (il suo passo ha lasciato il posto alla scheda del file).
        let mut all = items(6);
        all.remove(3);
        assert!(run(&mut t, &all, 2, |_| 30.0).is_empty());
        assert_eq!(t.slots().iter().map(|s| s.item.first).collect::<Vec<_>>(), [0, 1, 2, 4, 5]);
        run(&mut t, &[], 0, |_| 30.0);
        assert!(t.slots().is_empty() && t.scroll.max == 0.0);
    }

    #[test]
    fn slim_rows_touch_and_the_tail_has_room() {
        let mut t: Track<()> = Track::default();
        let mut all = items(4);
        (all[1].slim, all[2].slim) = (true, true);
        t.update(&all, 0, 100.0, 24.0, |_| 10.0, |_, _| ((), 10.0));
        let y: Vec<f32> = t.slots().iter().map(|s| s.y).collect();
        assert_eq!(y, [16.0, 38.0, 48.0, 70.0]);
        assert_eq!((t.end(), t.scroll.max), (92.0, 92.0 + 24.0 + PAD_BOTTOM - 100.0));
    }

    #[test]
    fn a_block_reached_by_keyboard_pushes_the_rest() {
        let mut t = Track::default();
        let all = items(100);
        run(&mut t, &all, 0, |_| 100.0);
        let (max, last) = (t.scroll.max, t.slots()[99].y);
        t.scroll.follow = false;
        let before = top(&t);
        t.ensure(10, |i, _| (i.first, 140.0));
        assert_eq!((t.slots()[99].y, t.scroll.max), (last + 100.0, max + 100.0));
        assert_eq!(top(&t), before);
        t.ensure(10, |_, _| panic!("già impaginato"));
    }
}
