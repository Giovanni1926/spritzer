//! Collegamento fra i workspace e gli indici di ricerca (docs/PIANO-RICERCA-E-INDICE.md §4-ter,
//! §4-quater): a ogni disegno `index_sync` passa al registro le cartelle dei workspace aperti e
//! quella del workspace attivo (il registro non fa niente se non è cambiato nulla); i file
//! cambiati sul disco arrivano all'indice del workspace attivo; la barra di stato mostra
//! «Indicizzazione *workspace*…» con una barra di avanzamento, la percentuale e il pulsante
//! pausa/ripresa finché c'è lavoro in background.
//!
//! `self.fswatch` osserva la radice dell'**albero** (cartella del pane attivo, che può essere una
//! sottocartella del workspace): l'indice ha quindi un `fswatch::Monitor` proprio sulla cartella
//! del workspace attivo, che sveglia con `Wake::Fs` e si legge in `index_fs_tick`.
//!
//! Ondata 3, agente 3a.

use super::{App, STATUS_H};
use crate::boundary::platform::gfx::{Draw, hex};
use crate::boundary::system::fswatch::Monitor;
use crate::boundary::system::index::IndexRegistry;
use crate::control::input::Waker;
use crate::control::workspace::basename;
use crate::entity::i18n::{fill, tr};
use crate::entity::index::IndexState;
use crate::entity::layout::Rect;
use crate::entity::theme::Theme;
use std::path::Path;

pub(super) struct IndexUi {
    pub registry: IndexRegistry,
    /// Osserva la cartella del workspace attivo (i cambiamenti vanno all'indice).
    monitor: Monitor,
    /// Ultimo elenco di cartelle passato al registro.
    roots: Vec<String>,
    /// Ultimo workspace attivo passato (`None` = nessuno).
    active: Option<String>,
    /// Ultimo stato mostrato (per invalidare solo se cambia).
    seen: IndexState,
}

impl IndexUi {
    pub fn new(waker: Waker) -> Self {
        Self { registry: IndexRegistry::new(waker.clone()), monitor: Monitor::new(waker), roots: Vec::new(), active: None, seen: IndexState::Absent }
    }
}

/// Numero con gli spazi fra le migliaia: `1 234 567`.
fn group(n: u32) -> String {
    let s = n.to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(' ');
        }
        out.push(c);
    }
    out
}

/// Larghezza della barra di avanzamento, della percentuale e del pulsante pausa/ripresa.
const BAR_W: f32 = 90.0;
const PCT_W: f32 = 38.0;
const PAUSE_W: f32 = 22.0;

/// Indicatore dell'indice nella barra di stato.
pub(super) struct IndexBadge {
    pub rect: Rect,
    label: String,
    /// Avanzamento della costruzione (0..=1); `None` se non si conosce il totale.
    frac: Option<f32>,
    /// Pulsante pausa/ripresa (durante scoperta e costruzione).
    pub pause: Option<Rect>,
    paused: bool,
    failed: bool,
}

/// Testo dell'indicatore per lo stato dato; `None` se non c'è niente da mostrare.
fn badge_text(state: &IndexState, name: &str, paused: bool) -> Option<String> {
    match state {
        IndexState::Building { .. } | IndexState::Discovering { .. } if paused => Some(fill("Indicizzazione {} in pausa", &[name])),
        IndexState::Building { .. } => Some(fill("Indicizzazione {}…", &[name])),
        IndexState::Discovering { found } => Some(fill("Indicizzazione {}: {} file trovati", &[name, &group(*found)])),
        IndexState::Updating { .. } => Some(tr("Aggiornamento indice…").to_string()),
        IndexState::Error(_) => Some(tr("Indice non disponibile").to_string()),
        IndexState::Absent | IndexState::Ready => None,
    }
}

/// Avanzamento della costruzione (file fatti / totali), se c'è.
fn progress(state: &IndexState) -> Option<f32> {
    match state {
        IndexState::Building { done, total } if *total > 0 => Some((*done as f32 / *total as f32).clamp(0.0, 1.0)),
        IndexState::Building { .. } => Some(0.0),
        _ => None,
    }
}

/// Percentuale mostrata: per difetto, così il 100% compare solo a lavoro finito.
fn percent(frac: f32) -> String {
    format!("{}%", (frac * 100.0).floor() as u32)
}

/// Quello che dell'indicatore si vede: tipo di stato e percentuale (o file trovati). Due stati
/// con lo stesso valore si disegnano uguali.
fn visible(state: &IndexState) -> (u8, u32) {
    match state {
        IndexState::Absent => (0, 0),
        IndexState::Discovering { found } => (1, *found),
        IndexState::Building { .. } => (2, progress(state).map_or(0, |f| (f * 100.0).floor() as u32)),
        IndexState::Updating { .. } => (3, 0),
        IndexState::Ready => (4, 0),
        IndexState::Error(_) => (5, 0),
    }
}

/// Testo del tooltip per lo stato dato.
fn tip_text(state: &IndexState, name: &str) -> String {
    let head = match state {
        IndexState::Building { done, total } => fill("Indice di «{}»: costruzione, {} file su {}", &[name, &group(*done), &group(*total)]),
        IndexState::Discovering { found } => fill("Indice di «{}»: ricerca dei file, {} trovati finora", &[name, &group(*found)]),
        IndexState::Updating { pending } => fill("Indice di «{}»: aggiornamento di {} file modificati", &[name, &group(*pending)]),
        IndexState::Error(msg) => fill("Indice di «{}» non disponibile: {}", &[name, msg]),
        IndexState::Absent | IndexState::Ready => fill("Indice di «{}» pronto", &[name]),
    };
    format!("{head}. {}", tr("Le ricerche funzionano già: finché l'indice non è pronto sono complete ma più lente"))
}

impl App {
    /// Workspace aperti e attivo → registro (chiamato a ogni disegno: deve costare pochissimo).
    pub(super) fn index_sync(&mut self) {
        let active = self.tabs.get(self.active).map(|t| t.cwd.as_str()).filter(|c| !c.is_empty());
        let same_active = self.idx.active.as_deref() == active;
        let same_roots = {
            let mut it = self.tabs.iter().map(|t| t.cwd.as_str()).filter(|c| !c.is_empty());
            let mut old = self.idx.roots.iter();
            loop {
                match (it.next(), old.next()) {
                    (None, None) => break true,
                    (Some(a), Some(b)) if a == b => {}
                    _ => break false,
                }
            }
        };
        if same_active && same_roots {
            return;
        }
        let roots: Vec<String> = self.tabs.iter().map(|t| t.cwd.clone()).filter(|c| !c.is_empty()).collect();
        let active = active.map(str::to_string);
        {
            let paths: Vec<&Path> = roots.iter().map(|r| Path::new(r.as_str())).collect();
            self.idx.registry.sync(&paths, active.as_deref().map(Path::new));
        }
        if !same_active {
            self.idx.monitor.set_root(active.as_deref().map(Path::new));
        }
        self.idx.roots = roots;
        self.idx.active = active;
    }

    /// `Wake::Index`: stato o avanzamento cambiato. Vero se l'indicatore cambia a schermo: durante
    /// la costruzione i risvegli arrivano ogni 100 ms, ma la percentuale cambia ogni qualche
    /// secondo, e ridisegnare tutta la finestra a ogni risveglio rallenta l'interfaccia.
    pub(super) fn index_wake(&mut self) -> bool {
        let Some(root) = self.idx.active.as_deref() else { return false };
        let now = self.idx.registry.state(Path::new(root));
        let changed = visible(&now) != visible(&self.idx.seen);
        self.idx.seen = now;
        changed
    }

    /// Timer dei cambiamenti sul disco (`FS_TIMER`): cambiamenti all'indice del workspace attivo.
    pub(super) fn index_fs_tick(&mut self) {
        let Some(root) = self.idx.active.as_deref() else { return };
        let changes = self.idx.monitor.take();
        if changes.overflow || !changes.paths.is_empty() {
            self.idx.registry.on_fs_changes(Path::new(root), &changes);
        }
    }

    /// Stato e nome del workspace attivo (`None` se non c'è una cartella).
    fn index_active(&self) -> Option<(IndexState, &str)> {
        let root = self.idx.active.as_deref()?;
        Some((self.idx.registry.state(Path::new(root)), basename(root)))
    }

    /// Indicatore nella barra di stato; `None` se non c'è lavoro in corso. Da destra: pulsante
    /// pausa/ripresa, percentuale, barra di avanzamento, testo.
    pub(super) fn index_badge(&self) -> Option<IndexBadge> {
        let (state, name) = self.index_active()?;
        let paused = self.idx.registry.paused();
        let label = badge_text(&state, name, paused)?;
        let frac = progress(&state);
        let can_pause = matches!(state, IndexState::Building { .. } | IndexState::Discovering { .. });
        let (w, h) = self.client_dip();
        let right = [self.upload_rect().map(|(r, _)| r.x), self.update_badge().map(|(r, _)| r.x)]
            .into_iter()
            .flatten()
            .fold(w - 4.0, f32::min)
            - 6.0;
        let extra = if frac.is_some() { BAR_W + 8.0 + PCT_W } else { 0.0 } + if can_pause { PAUSE_W } else { 0.0 };
        let bw = (self.renderer.ui_text_width(&label) + 24.0 + extra).min(right.max(0.0));
        let rect = Rect::new((right - bw).max(0.0), h - STATUS_H, bw, STATUS_H);
        let pause = can_pause.then(|| Rect::new(rect.x + rect.w - PAUSE_W, rect.y, PAUSE_W, rect.h));
        let failed = matches!(state, IndexState::Error(_));
        Some(IndexBadge { rect, label, frac, pause, paused, failed })
    }

    /// Tooltip dell'indicatore nel punto (`x`, `y`): sul pulsante dice cosa fa.
    pub(super) fn index_tip(&self, x: f32, y: f32) -> String {
        if let Some(b) = self.index_badge()
            && b.pause.is_some_and(|r| r.contains(x, y))
        {
            return tr(if b.paused { "Riprendi l'indicizzazione" } else { "Metti in pausa l'indicizzazione" }).to_string();
        }
        match self.index_active() {
            Some((state, name)) => tip_text(&state, name),
            None => String::new(),
        }
    }

    /// Il punto è sul pulsante pausa/ripresa?
    pub(super) fn index_pause_hit(&self, x: f32, y: f32) -> bool {
        self.index_badge().and_then(|b| b.pause).is_some_and(|r| r.contains(x, y))
    }

    /// Click sul pulsante pausa/ripresa: inverte la pausa. Vero se il click era suo.
    pub(super) fn index_pause_click(&mut self, x: f32, y: f32) -> bool {
        if !self.index_pause_hit(x, y) {
            return false;
        }
        let on = !self.idx.registry.paused();
        self.idx.registry.set_paused(on);
        self.invalidate();
        true
    }
}

/// Disegna l'indicatore: pallino, testo, barra di avanzamento con percentuale e pulsante
/// pausa (due barrette) o ripresa (▶). Pallino spento se l'indice non è disponibile o in pausa.
pub(super) fn draw(d: &mut Draw, t: &Theme, badge: &Option<IndexBadge>) {
    let Some(b) = badge else { return };
    let r = b.rect;
    let dot = if b.failed || b.paused { t.muted } else { t.accent };
    d.fill(r.x + 6.0, r.y + r.h / 2.0 - 3.0, 6.0, 6.0, hex(dot));
    let mut end = r.x + r.w;
    if let Some(p) = b.pause {
        let (cx, cy) = (p.x + p.w / 2.0, p.y + p.h / 2.0);
        if b.paused {
            d.ui_text("▶", cx - 5.0, r.y + 3.0, 14.0, r.h, hex(t.fg));
        } else {
            d.fill(cx - 4.0, cy - 5.0, 3.0, 10.0, hex(t.fg));
            d.fill(cx + 1.0, cy - 5.0, 3.0, 10.0, hex(t.fg));
        }
        end = p.x;
    }
    if let Some(frac) = b.frac {
        let pct_x = end - PCT_W;
        d.ui_text(&percent(frac), pct_x + 4.0, r.y + 3.0, PCT_W - 4.0, r.h, hex(t.muted));
        let (bx, by) = (pct_x - BAR_W, r.y + r.h / 2.0 - 3.0);
        d.fill(bx, by, BAR_W, 6.0, hex(t.surface));
        let fill = if b.paused { t.muted } else { t.accent };
        d.fill(bx, by, BAR_W * frac, 6.0, hex(fill));
        end = bx - 8.0;
    }
    d.ui_text(&b.label, r.x + 18.0, r.y + 3.0, (end - r.x - 18.0).max(0.0), r.h, hex(t.muted));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numeri_raggruppati() {
        assert_eq!(group(0), "0");
        assert_eq!(group(999), "999");
        assert_eq!(group(1234), "1 234");
        assert_eq!(group(1234567), "1 234 567");
    }

    #[test]
    fn indicatore_per_stato() {
        assert_eq!(badge_text(&IndexState::Ready, "w", false), None);
        assert_eq!(badge_text(&IndexState::Absent, "w", true), None);
        assert!(badge_text(&IndexState::Building { done: 1234, total: 5678 }, "app", false).unwrap().contains("app"));
        assert!(badge_text(&IndexState::Building { done: 1, total: 2 }, "app", true).unwrap().contains("pausa"));
        assert!(badge_text(&IndexState::Discovering { found: 2345 }, "app", false).unwrap().contains("2 345"));
        assert!(badge_text(&IndexState::Updating { pending: 3 }, "app", true).is_some_and(|t| !t.contains("pausa")));
        assert!(badge_text(&IndexState::Error("x".into()), "app", false).is_some());
    }

    #[test]
    fn avanzamento_e_percentuale() {
        assert_eq!(progress(&IndexState::Building { done: 1, total: 4 }), Some(0.25));
        assert_eq!(progress(&IndexState::Building { done: 0, total: 0 }), Some(0.0));
        assert_eq!(progress(&IndexState::Discovering { found: 9 }), None);
        assert_eq!(percent(0.999), "99%");
        assert_eq!(percent(1.0), "100%");
        assert_eq!(percent(0.0), "0%");
    }

    #[test]
    fn tooltip_ha_la_frase_sulle_ricerche() {
        let t = tip_text(&IndexState::Error("disco pieno".into()), "app");
        assert!(t.contains("disco pieno") && t.contains("più lente"));
    }
}
