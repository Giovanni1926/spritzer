//! Micro-animazioni leggere (#104, docs/studi/STUDIO-ESTETICA.md sezione 8).
//!
//! Qui c'è solo la logica pura e testabile: la curva (ease-out cubica), le tracce di un valore
//! che va da `from` a `to` in circa 120 ms, lo scorrimento di un rettangolo (indicatore della
//! tab attiva), l'apertura di una superficie (opacità 0→1 e scostamento di 4 DIP), il colore
//! dello stato di un agente e l'insieme degli sfondi sotto il mouse in dissolvenza. Chi decide
//! *quando* partire, il timer dei fotogrammi e il disegno stanno in `control::app` e
//! `boundary::platform`.
//!
//! Niente ridisegni continui: il timer va acceso solo mentre una di queste tracce è in corso
//! (`running`), e con «Effetti di animazione» di Windows spento si salta subito all'ultimo
//! fotogramma.

use crate::entity::geom::Rect;
use crate::entity::style;
use crate::entity::theme::mix;
use std::collections::HashMap;
use std::hash::Hash;

/// Durata di ogni animazione, in millisecondi.
pub const DURATION_MS: f32 = style::ANIM_MS as f32;
/// Periodo del timer dei fotogrammi (attivo solo durante un'animazione).
pub const FRAME_MS: u32 = style::FRAME_MS;
/// Scostamento verticale dei popup e delle modali che si aprono, in DIP.
pub const OFFSET: f32 = style::ANIM_OFFSET;

/// Curva ease-out cubica: `p = 1 − (1 − t)³`.
pub fn ease_out(t: f32) -> f32 {
    style::ease_out(t)
}

/// Avanzamento della curva dopo `elapsed_ms` millisecondi su una durata `duration_ms`.
pub fn progress(elapsed_ms: f32, duration_ms: f32) -> f32 {
    if duration_ms <= 0.0 {
        return 1.0;
    }
    ease_out((elapsed_ms / duration_ms).clamp(0.0, 1.0))
}

/// Valore che si muove da `from` a `to` seguendo la curva, in un intervallo di durata
/// `duration_ms`. Puro: il tempo glielo passa l'esterno con [`Track::advance`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Track {
    from: f32,
    to: f32,
    elapsed: f32,
    duration: f32,
}

impl Track {
    /// Traccia ferma sul valore `v`.
    pub fn snap(v: f32) -> Self {
        Self { from: v, to: v, elapsed: DURATION_MS, duration: DURATION_MS }
    }

    /// Traccia già arrivata a `to` (nessuna animazione in corso).
    pub fn settled(to: f32) -> Self {
        Self { from: to, to, elapsed: DURATION_MS, duration: DURATION_MS }
    }

    /// Traccia che parte da `from` verso `to` in `duration_ms` millisecondi.
    pub fn start(from: f32, to: f32, duration_ms: f32) -> Self {
        let duration = duration_ms.max(1.0);
        let done = (to - from).abs() < 1e-6;
        Self { from, to, elapsed: if done { duration } else { 0.0 }, duration }
    }

    /// Traccia standard da `from` a `to` con la durata delle micro-animazioni.
    pub fn new(from: f32, to: f32) -> Self {
        Self::start(from, to, DURATION_MS)
    }

    /// Cambia destinazione. Se è diversa dall'attuale riparte dal valore corrente (anche a metà
    /// animazione); `false` se era già lì e non c'era niente da animare.
    pub fn to(&mut self, target: f32, duration_ms: f32) -> bool {
        if (target - self.to).abs() < 1e-6 {
            return false;
        }
        let current = self.value();
        self.from = current;
        self.to = target;
        self.elapsed = 0.0;
        self.duration = duration_ms.max(1.0);
        true
    }

    /// Porta la traccia subito al valore `v` (nessuna animazione).
    pub fn set(&mut self, v: f32) {
        *self = Self::snap(v);
    }

    /// Fa passare `dt_ms` millisecondi. Restituisce `true` se l'animazione è ancora in corso.
    pub fn advance(&mut self, dt_ms: f32) -> bool {
        if self.done() {
            return false;
        }
        self.elapsed = (self.elapsed + dt_ms.max(0.0)).min(self.duration);
        !self.done()
    }

    /// Valore attuale secondo la curva.
    pub fn value(&self) -> f32 {
        self.from + (self.to - self.from) * self.progress()
    }

    /// Avanzamento della curva in 0..=1 (già con ease-out).
    pub fn progress(&self) -> f32 {
        if self.done() {
            1.0
        } else {
            ease_out((self.elapsed / self.duration).clamp(0.0, 1.0))
        }
    }

    /// Fine dell'animazione: il valore è arrivato a destinazione.
    pub fn done(&self) -> bool {
        (self.to - self.from).abs() < 1e-6 || self.elapsed >= self.duration - 1e-4
    }

    /// Vero se la traccia sta ancora cambiando (serve per accendere il timer).
    pub fn running(&self) -> bool {
        !self.done()
    }

    pub fn target(&self) -> f32 {
        self.to
    }

    /// Salta all'ultimo fotogramma.
    pub fn finish(&mut self) {
        self.elapsed = self.duration;
    }
}

/// Scorrimento di un rettangolo (indicatore della tab attiva) da `from` a `to`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Slide {
    from: Rect,
    to: Rect,
    track: Track,
}

impl Slide {
    /// Scorrimento da `from` a `to` con la durata standard.
    pub fn new(from: Rect, to: Rect) -> Self {
        Self { from, to, track: Track::new(0.0, 1.0) }
    }

    /// Posizione ferma su `r`.
    pub fn snap(r: Rect) -> Self {
        Self { from: r, to: r, track: Track::settled(1.0) }
    }

    /// Rettangolo interpolato fra partenza e arrivo; ogni coordinata segue la stessa curva.
    pub fn rect(&self) -> Rect {
        let p = self.track.value();
        let l = |a: f32, b: f32| a + (b - a) * p;
        Rect::new(l(self.from.x, self.to.x), l(self.from.y, self.to.y), l(self.from.w, self.to.w), l(self.from.h, self.to.h))
    }

    pub fn target(&self) -> Rect {
        self.to
    }

    pub fn advance(&mut self, dt_ms: f32) -> bool {
        self.track.advance(dt_ms)
    }

    pub fn done(&self) -> bool {
        self.track.done()
    }

    pub fn running(&self) -> bool {
        self.track.running()
    }

    /// Salta all'ultimo fotogramma.
    pub fn finish(&mut self) {
        self.track.finish();
        self.from = self.to;
    }
}

/// Effetto di apertura di una superficie: opacità e scostamento verticale da applicare al
/// disegno. `alpha` va da 0 a 1; `dy` parte da +4 DIP (superficie che sale verso la posizione
/// finale) o da -4 DIP per i menu che si aprono in su, e arriva a 0.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OpenFx {
    pub alpha: f32,
    pub dy: f32,
}

impl OpenFx {
    /// Superficie ferma al fotogramma finale.
    pub const NONE: Self = Self { alpha: 1.0, dy: 0.0 };

    /// Effetto dal progresso `p` in 0..=1; `opens_up` rovescia lo scostamento per i menu che si
    /// aprono sopra il punto di apertura.
    pub fn from_progress(p: f32, opens_up: bool) -> Self {
        let p = p.clamp(0.0, 1.0);
        let rest = 1.0 - p;
        Self { alpha: p, dy: if opens_up { -OFFSET * rest } else { OFFSET * rest } }
    }
}

/// Insiemi di superfici aperte con la loro animazione di comparsa (#104): menu, popup, tooltip,
/// modali. La chiusura è istantanea (la voce esce dall'insieme e sparisce); l'apertura parte da
/// zero e arriva a uno in [`DURATION_MS`]. Con le animazioni spente le voci non entrano
/// nell'insieme e l'effetto è subito [`OpenFx::NONE`].
pub struct OpenSet<K> {
    tracks: HashMap<K, Track>,
}

impl<K> Default for OpenSet<K> {
    fn default() -> Self {
        Self { tracks: HashMap::new() }
    }
}

impl<K: Clone + Eq + Hash> OpenSet<K> {
    /// Allinea le superfici aperte: `open` sono coppie (chiave, aperta). Le voci chiuse
    /// spariscono subito; quelle appena aperte partono da zero se `enabled`.
    pub fn sync(&mut self, open: &[(K, bool)], enabled: bool) {
        if !enabled {
            self.tracks.clear();
            return;
        }
        self.tracks.retain(|k, _| open.iter().any(|(o, on)| *on && o == k));
        for (k, on) in open {
            if *on && !self.tracks.contains_key(k) {
                let mut t = Track::new(0.0, 1.0);
                t.advance(0.0);
                self.tracks.insert(k.clone(), t);
            }
        }
    }

    /// Fa avanzare le tracce; restano nell'insieme anche finite, finché la superficie è aperta
    /// (le toglie [`OpenSet::sync`] quando si chiude): così l'apertura stabile non riparte a
    /// ogni ridisegno. Restituisce `true` se almeno una traccia sta ancora animando.
    pub fn advance(&mut self, dt_ms: f32) -> bool {
        for t in self.tracks.values_mut() {
            t.advance(dt_ms);
        }
        self.running()
    }

    /// Effetto della superficie `k`: dal progresso della sua traccia, o [`OpenFx::NONE`] se è
    /// ferma all'ultimo fotogramma (o se le animazioni sono spente).
    pub fn fx(&self, k: &K, enabled: bool) -> OpenFx {
        if !enabled {
            return OpenFx::NONE;
        }
        self.fx_dir(k, false)
    }

    /// [`OpenSet::fx`] con la direzione dello scostamento (`opens_up`: menu che si apre in su).
    pub fn fx_dir(&self, k: &K, opens_up: bool) -> OpenFx {
        match self.tracks.get(k) {
            Some(t) => OpenFx::from_progress(t.value(), opens_up),
            None => OpenFx::NONE,
        }
    }

    pub fn running(&self) -> bool {
        self.tracks.values().any(Track::running)
    }

    /// Salta tutte le aperture all'ultimo fotogramma, senza toglierle dall'insieme: un
    /// ridisegno con la superficie ancora aperta non le fa ripartire.
    pub fn finish_all(&mut self) {
        for t in self.tracks.values_mut() {
            t.finish();
        }
    }
}

/// Chiave quantizzata di un riquadro (in quarti di DIP) per le animazioni degli hover.
pub type ItemKey = (i32, i32, i32, i32);

/// Chiave stabile di un riquadro: due frame con lo stesso rettangolo danno la stessa chiave.
pub fn item_key(r: Rect) -> ItemKey {
    let q = |v: f32| (v * 4.0).round() as i32;
    (q(r.x), q(r.y), q(r.w), q(r.h))
}

fn key_rect(k: ItemKey) -> Rect {
    Rect::new(k.0 as f32 / 4.0, k.1 as f32 / 4.0, k.2 as f32 / 4.0, k.3 as f32 / 4.0)
}

/// Sfondo sotto il mouse in dissolvenza: per ogni riquadro visto sotto il mouse l'alfa va da 0 a
/// 1 in entrata e da 1 a 0 in uscita; i riquadri usciti e già a zero spariscono. Chiave: il
/// riquadro stesso ([`item_key`]), così ogni controllo che disegna il proprio hover lo ritrova
/// senza uno stato per elemento sparso nell'app.
pub struct HoverSet {
    tracks: HashMap<ItemKey, Track>,
}

impl Default for HoverSet {
    fn default() -> Self {
        Self { tracks: HashMap::new() }
    }
}

impl HoverSet {
    /// Allinea gli hover visti nell'ultimo frame: `seen` sono i riquadri disegnati sotto il
    /// mouse. Chi non compare più inizia la dissolvenza in uscita.
    pub fn sync_seen(&mut self, seen: &[ItemKey], enabled: bool, duration_ms: f32) {
        if !enabled {
            self.tracks.clear();
            return;
        }
        for (key, t) in &mut self.tracks {
            let on = seen.contains(key);
            t.to(if on { 1.0 } else { 0.0 }, duration_ms);
        }
        for key in seen {
            if let std::collections::hash_map::Entry::Vacant(slot) = self.tracks.entry(*key) {
                slot.insert(Track::start(0.0, 1.0, duration_ms));
            }
        }
    }

    /// Alfa attuale dell'hover del riquadro `key` (0 se non è mai stato sotto il mouse).
    pub fn alpha(&self, key: ItemKey) -> f32 {
        self.tracks.get(&key).map_or(0.0, Track::value)
    }

    /// Avanzamento di tutte le tracce; toglie quelle uscite e arrivate a zero.
    pub fn advance(&mut self, dt_ms: f32) -> bool {
        for t in self.tracks.values_mut() {
            t.advance(dt_ms);
        }
        self.tracks.retain(|_, t| t.target() > 0.5 || !t.done());
        self.running()
    }

    pub fn running(&self) -> bool {
        self.tracks.values().any(Track::running)
    }

    /// Riquadri con la loro alfa attuale (per il disegno del frame).
    pub fn iter(&self) -> impl Iterator<Item = (ItemKey, f32)> + '_ {
        self.tracks.iter().map(|(k, t)| (*k, t.value()))
    }

    /// Riquadro (per i test e per riconoscere le chiavi).
    pub fn rect(key: ItemKey) -> Rect {
        key_rect(key)
    }

    /// Con l'animazione spenta: gli hover accesi restano a uno, gli altri spariscono subito.
    pub fn finish_all(&mut self) {
        self.tracks.retain(|_, t| t.target() > 0.5);
        for t in self.tracks.values_mut() {
            t.finish();
        }
    }

    pub fn clear(&mut self) {
        self.tracks.clear();
    }
}

/// Colore di pallino e barretta dello stato di un agente in transizione: si mescola da `from` a
/// `to` con [`mix`]. Se uno dei due manca (agente senza stato) il cambio è istantaneo, perché
/// non c'è un colore da mescolare.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ColorTrack {
    from: Option<u32>,
    to: Option<u32>,
    track: Track,
}

impl ColorTrack {
    /// Fermo sul colore `c`.
    pub fn snap(c: Option<u32>) -> Self {
        Self { from: c, to: c, track: Track::settled(1.0) }
    }

    /// Colore attuale.
    pub fn color(&self) -> Option<u32> {
        match (self.from, self.to) {
            (Some(a), Some(b)) => Some(mix(a, b, self.track.value())),
            (_, Some(b)) => Some(b),
            _ => None,
        }
    }

    pub fn target(&self) -> Option<u32> {
        self.to
    }

    /// Porta la traccia verso il colore `target`: `false` se era già lì.
    pub fn to(&mut self, target: Option<u32>, enabled: bool, duration_ms: f32) -> bool {
        if target == self.to {
            return false;
        }
        if !enabled || self.from.is_none() || target.is_none() {
            *self = Self::snap(target);
            return false;
        }
        let current = self.color();
        self.from = current;
        self.to = target;
        self.track = Track::start(0.0, 1.0, duration_ms);
        true
    }

    pub fn advance(&mut self, dt_ms: f32) -> bool {
        self.track.advance(dt_ms)
    }

    pub fn running(&self) -> bool {
        self.track.running()
    }

    pub fn finish(&mut self) {
        *self = Self::snap(self.to);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn curve_and_progress() {
        assert_eq!(ease_out(0.0), 0.0);
        assert_eq!(ease_out(1.0), 1.0);
        assert!((progress(0.0, DURATION_MS) - 0.0).abs() < 1e-6);
        assert!((progress(DURATION_MS / 2.0, DURATION_MS) - 0.875).abs() < 1e-6);
        assert_eq!(progress(DURATION_MS, DURATION_MS), 1.0);
        assert_eq!(progress(10_000.0, DURATION_MS), 1.0);
        assert_eq!(progress(10.0, 0.0), 1.0);
    }

    #[test]
    fn track_moves_eases_and_finishes() {
        let mut t = Track::new(0.0, 1.0);
        assert_eq!(t.value(), 0.0);
        assert!(t.running());
        assert!(t.advance(60.0));
        assert!((t.value() - 0.875).abs() < 1e-6);
        assert!(!t.advance(60.0));
        assert_eq!(t.value(), 1.0);
        assert!(t.done());
        assert!(!t.running());
        // Avanzare oltre la fine non cambia nulla.
        assert!(!t.advance(100.0));
        assert_eq!(t.value(), 1.0);
    }

    #[test]
    fn track_retargets_from_current_value_and_finishes_instantly() {
        let mut t = Track::new(0.0, 1.0);
        t.advance(60.0);
        let cur = t.value();
        assert!(t.to(0.0, DURATION_MS));
        assert!((t.value() - cur).abs() < 1e-6, "riparte dal valore corrente");
        t.advance(DURATION_MS);
        assert_eq!(t.value(), 0.0);
        // Stessa destinazione: niente da ripartire.
        assert!(!t.to(0.0, DURATION_MS));
        // Finire subito porta all'ultimo fotogramma.
        let mut f = Track::new(0.0, 1.0);
        f.finish();
        assert_eq!(f.value(), 1.0);
        assert!(!f.running());
        // Stesso valore: già finita, nessun timer.
        let same = Track::new(0.5, 0.5);
        assert!(same.done());
        assert!(!same.running());
        assert_eq!(same.value(), 0.5);
    }

    #[test]
    fn slide_interpolates_rect_and_ends_on_target() {
        let a = Rect::new(10.0, 4.0, 80.0, 24.0);
        let b = Rect::new(110.0, 4.0, 120.0, 24.0);
        let mut s = Slide::new(a, b);
        assert_eq!(s.rect(), a);
        assert!(s.running());
        s.advance(60.0);
        let mid = s.rect();
        assert!((mid.x - (10.0 + 100.0 * 0.875)).abs() < 1e-4);
        assert!((mid.w - (80.0 + 40.0 * 0.875)).abs() < 1e-4);
        assert_eq!(mid.y, 4.0);
        assert!(!s.advance(60.0));
        assert_eq!(s.rect(), b);
        assert!(s.done());
        let mut snap = Slide::snap(a);
        assert_eq!(snap.rect(), a);
        assert!(!snap.running());
        snap.finish();
        assert_eq!(snap.rect(), a);
    }

    #[test]
    fn open_fx_fades_and_offsets_both_directions() {
        let start = OpenFx::from_progress(0.0, false);
        assert_eq!(start, OpenFx { alpha: 0.0, dy: OFFSET });
        let end = OpenFx::from_progress(1.0, false);
        assert_eq!(end, OpenFx::NONE);
        let up = OpenFx::from_progress(0.0, true);
        assert_eq!(up, OpenFx { alpha: 0.0, dy: -OFFSET });
        let mid = OpenFx::from_progress(0.5, false);
        assert!((mid.alpha - 0.5).abs() < 1e-6);
        assert!((mid.dy - OFFSET / 2.0).abs() < 1e-6);
        // Oltre i limiti resta nel fotogramma finale.
        assert_eq!(OpenFx::from_progress(2.0, true), OpenFx::NONE);
    }

    #[test]
    fn open_set_starts_once_closes_instantly_and_drives_the_timer() {
        #[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
        enum K {
            Menu,
            Modal,
        }
        let mut set: OpenSet<K> = OpenSet::default();
        assert!(!set.running());
        assert_eq!(set.fx(&K::Menu, true), OpenFx::NONE);
        set.sync(&[(K::Menu, true), (K::Modal, false)], true);
        assert!(set.running(), "apertura: il timer deve girare");
        assert_eq!(set.fx(&K::Menu, true), OpenFx::from_progress(0.0, false));
        assert_eq!(set.fx(&K::Modal, true), OpenFx::NONE);
        // A metà strada.
        assert!(set.advance(60.0));
        assert_eq!(set.fx(&K::Menu, true).alpha, 0.875);
        // Un secondo sync della stessa superficie non la fa ripartire.
        set.sync(&[(K::Menu, true)], true);
        assert_eq!(set.fx(&K::Menu, true).alpha, 0.875);
        // Arrivata in fondo: il timer si spegne e un nuovo sync con la superficie ancora
        // aperta non la fa ripartire (regressione: gli overlay lampeggiavano a ogni frame).
        assert!(!set.advance(60.0));
        assert!(!set.running());
        assert_eq!(set.fx(&K::Menu, true), OpenFx::NONE);
        for _ in 0..5 {
            set.sync(&[(K::Menu, true)], true);
            assert!(!set.running(), "superficie stabile: nessuna nuova animazione");
            assert_eq!(set.fx(&K::Menu, true), OpenFx::NONE);
        }
        assert!(!set.advance(16.0));
        // Chiusura istantanea: sparisce senza dissolvenza; riaprendola riparte da zero.
        set.sync(&[(K::Menu, false)], true);
        assert!(!set.running());
        assert_eq!(set.fx(&K::Menu, true), OpenFx::NONE);
        set.sync(&[(K::Menu, true)], true);
        assert!(set.running(), "riapertura: il timer riparte");
        set.sync(&[(K::Menu, false)], true);
        assert!(!set.running());
        assert_eq!(set.fx(&K::Menu, true), OpenFx::NONE);
        // Con le animazioni spente: nessun effetto e nessun timer.
        set.sync(&[(K::Menu, true)], false);
        assert!(!set.running());
        assert_eq!(set.fx(&K::Menu, true), OpenFx::NONE);
        // 「apri in su」 rovescia lo scostamento.
        set.sync(&[(K::Menu, true)], true);
        assert_eq!(set.fx_dir(&K::Menu, true), OpenFx::from_progress(0.0, true));
        set.finish_all();
        assert!(!set.running());
        assert_eq!(set.fx(&K::Menu, true), OpenFx::NONE);
        // Dopo finish_all una superficie ancora aperta non riparte.
        set.sync(&[(K::Menu, true)], true);
        assert!(!set.running());
        assert_eq!(set.fx(&K::Menu, true), OpenFx::NONE);
    }

    #[test]
    fn hover_set_fades_in_and_out_and_cleans_up() {
        let r = Rect::new(10.0, 20.0, 100.0, 22.0);
        let key = item_key(r);
        assert_eq!(HoverSet::rect(key), r);
        assert_eq!(item_key(Rect::new(10.0 + 0.1, 20.0, 100.0, 22.0)), key);
        let mut set = HoverSet::default();
        assert!(!set.running());
        set.sync_seen(&[key], true, DURATION_MS);
        assert!(set.running(), "entrata: timer acceso");
        assert_eq!(set.alpha(key), 0.0);
        assert!(set.advance(60.0));
        assert!((set.alpha(key) - 0.875).abs() < 1e-6);
        assert!(!set.advance(60.0));
        assert_eq!(set.alpha(key), 1.0);
        assert!(!set.running(), "fermo sull'hover: timer spento");
        // Uscita: da 1 a 0 e poi sparisce dall'insieme.
        set.sync_seen(&[], true, DURATION_MS);
        assert_eq!(set.alpha(key), 1.0);
        assert!(set.running(), "uscita: timer acceso");
        set.advance(60.0);
        assert!((set.alpha(key) - 0.125).abs() < 1e-6);
        assert!(!set.advance(60.0));
        assert_eq!(set.alpha(key), 0.0);
        assert!(!set.running());
        assert_eq!(set.iter().count(), 0);
        // Di nuovo dentro mentre è in uscita: riparte dal valore attuale.
        set.sync_seen(&[key], true, DURATION_MS);
        set.sync_seen(&[], true, DURATION_MS);
        set.advance(60.0);
        let cur = set.alpha(key);
        set.sync_seen(&[key], true, DURATION_MS);
        assert!((set.alpha(key) - cur).abs() < 1e-6);
        // Con le animazioni spente l'insieme si svuota subito.
        set.sync_seen(&[key], false, DURATION_MS);
        assert!(!set.running());
        assert_eq!(set.alpha(key), 0.0);
        // finish_all: gli accesi vanno a uno, gli spenti spariscono.
        set.sync_seen(&[key], true, DURATION_MS);
        set.finish_all();
        assert_eq!(set.alpha(key), 1.0);
        assert!(!set.running());
    }

    #[test]
    fn color_track_mixes_and_snaps_when_missing() {
        let mut c = ColorTrack::snap(Some(0x112233));
        assert_eq!(c.color(), Some(0x112233));
        assert!(!c.running());
        // Cambio di stato: mescola colore vecchio e nuovo.
        assert!(c.to(Some(0x445566), true, DURATION_MS));
        assert!(c.running());
        assert_eq!(c.color(), Some(0x112233));
        c.advance(60.0);
        assert_eq!(c.color(), Some(mix(0x112233, 0x445566, 0.875)));
        assert!(!c.advance(60.0));
        assert_eq!(c.color(), Some(0x445566));
        // Cambio a metà: riparte dal colore mescolato corrente.
        c.to(Some(0x000000), true, DURATION_MS);
        c.advance(60.0);
        let cur = c.color().unwrap();
        assert!(c.to(Some(0xffffff), true, DURATION_MS));
        assert_eq!(c.color(), Some(cur));
        // Da/verso nessun colore: istantaneo, nessun timer.
        let mut n = ColorTrack::snap(Some(0x112233));
        assert!(!n.to(None, true, DURATION_MS));
        assert_eq!(n.color(), None);
        assert!(!n.running());
        assert!(!n.to(Some(0x445566), true, DURATION_MS));
        assert_eq!(n.color(), Some(0x445566));
        assert!(!n.running());
        // Con le animazioni spente: cambio immediato.
        let mut off = ColorTrack::snap(Some(0x112233));
        assert!(!off.to(Some(0x445566), false, DURATION_MS));
        assert_eq!(off.color(), Some(0x445566));
        assert!(!off.running());
    }
}
