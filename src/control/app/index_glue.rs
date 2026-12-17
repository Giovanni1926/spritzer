//! Collegamento fra i workspace e gli indici di ricerca (docs/PIANO-RICERCA-E-INDICE.md §4-ter,
//! §4-quater): a ogni disegno `index_sync` passa al registro le cartelle dei workspace aperti e
//! quella del workspace attivo (il registro non fa niente se non è cambiato nulla); i file
//! cambiati sul disco arrivano all'indice del workspace attivo; la barra di stato mostra
//! «Indicizzazione *workspace*… N/M» finché c'è lavoro in background.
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

/// Testo dell'indicatore per lo stato dato; `None` se non c'è niente da mostrare.
fn badge_text(state: &IndexState, name: &str) -> Option<String> {
    match state {
        IndexState::Building { done, total } => Some(fill("Indicizzazione {}… {} / {}", &[name, &group(*done), &group(*total)])),
        IndexState::Discovering { found } => Some(fill("Indicizzazione {}: {} file trovati", &[name, &group(*found)])),
        IndexState::Updating { .. } => Some(tr("Aggiornamento indice…").to_string()),
        IndexState::Error(_) => Some(tr("Indice non disponibile").to_string()),
        IndexState::Absent | IndexState::Ready => None,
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

    /// `Wake::Index`: stato o avanzamento cambiato.
    pub(super) fn index_wake(&mut self) {
        // Il disegno ricalcola l'indicatore: qui basta sapere se lo stato visibile è cambiato
        // (`finders_wake` invalida comunque; niente lavoro in più).
        if let Some(root) = self.idx.active.as_deref() {
            self.idx.seen = self.idx.registry.state(Path::new(root));
        }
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

    /// Indicatore nella barra di stato; `None` se non c'è lavoro in corso.
    pub(super) fn index_badge(&self) -> Option<(Rect, String)> {
        let (state, name) = self.index_active()?;
        let label = badge_text(&state, name)?;
        let (w, h) = self.client_dip();
        let right = [self.upload_rect().map(|(r, _)| r.x), self.update_badge().map(|(r, _)| r.x)]
            .into_iter()
            .flatten()
            .fold(w - 4.0, f32::min)
            - 6.0;
        let bw = (self.renderer.ui_text_width(&label) + 24.0).min(right.max(0.0));
        Some((Rect::new((right - bw).max(0.0), h - STATUS_H, bw, STATUS_H), label))
    }

    /// Tooltip dell'indicatore.
    pub(super) fn index_tip(&self) -> String {
        match self.index_active() {
            Some((state, name)) => tip_text(&state, name),
            None => String::new(),
        }
    }
}

/// Disegna l'indicatore: pallino e testo attenuati (più spento se l'indice non è disponibile).
pub(super) fn draw(d: &mut Draw, t: &Theme, badge: &Option<(Rect, String)>) {
    if let Some((r, label)) = badge {
        let failed = label == tr("Indice non disponibile");
        let color = if failed { t.muted } else { t.accent };
        d.fill(r.x + 6.0, r.y + r.h / 2.0 - 3.0, 6.0, 6.0, hex(color));
        d.ui_text(label, r.x + 18.0, r.y + 3.0, r.w - 18.0, r.h, hex(t.muted));
    }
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
        assert_eq!(badge_text(&IndexState::Ready, "w"), None);
        assert_eq!(badge_text(&IndexState::Absent, "w"), None);
        assert!(badge_text(&IndexState::Building { done: 1234, total: 5678 }, "app").unwrap().contains("1 234"));
        assert!(badge_text(&IndexState::Discovering { found: 2345 }, "app").unwrap().contains("2 345"));
        assert!(badge_text(&IndexState::Updating { pending: 3 }, "app").is_some());
        assert!(badge_text(&IndexState::Error("x".into()), "app").is_some());
    }

    #[test]
    fn tooltip_ha_la_frase_sulle_ricerche() {
        let t = tip_text(&IndexState::Error("disco pieno".into()), "app");
        assert!(t.contains("disco pieno") && t.contains("più lente"));
    }
}
