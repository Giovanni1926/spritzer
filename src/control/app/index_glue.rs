//! Collegamento fra i workspace e gli indici di ricerca (docs/studi/PIANO-RICERCA-E-INDICE.md §4-ter,
//! §4-quater): a ogni disegno `index_sync` passa al registro le cartelle dei workspace aperti e
//! quella del workspace attivo (il registro non fa niente se non è cambiato nulla); i file
//! cambiati sul disco arrivano all'indice del workspace attivo; la barra di stato mostra, per
//! tutti i workspace, «Indicizzazione *workspace*» (quello in corso) con una barra di
//! avanzamento, la percentuale, il pulsante pausa/ripresa e «+N in coda ▾» finché c'è lavoro in
//! background; un click apre la coda (src/control/app/index_queue_glue.rs).
//!
//! `self.fswatch` osserva la radice dell'**albero** (cartella del pane attivo, che può essere una
//! sottocartella del workspace): l'indice ha quindi un `fswatch::Monitor` proprio sulla cartella
//! del workspace attivo, che sveglia con `Wake::Fs` e si legge in `index_fs_tick`.
//!
//! Ondata 3, agente 3a.

use super::index_queue_glue::{Kind, QueueUi, kind};
use super::{App, STATUS_H};
use crate::boundary::platform::gfx::{Draw, hex};
use crate::boundary::system::fswatch::Monitor;
use crate::boundary::system::index::{IndexRegistry, IndexRow};
use crate::control::input::Waker;
use crate::control::workspace::basename;
use crate::entity::config::IndexSpeed;
use crate::entity::i18n::{fill, tr};
use crate::entity::index::IndexState;
use crate::entity::layout::Rect;
use crate::entity::theme::Theme;
use std::path::Path;
use std::time::{Duration, Instant};

pub(super) struct IndexUi {
    pub registry: IndexRegistry,
    /// Osserva la cartella del workspace attivo (i cambiamenti vanno all'indice).
    monitor: Monitor,
    /// Ultimo elenco di cartelle passato al registro.
    roots: Vec<String>,
    /// Ultimo workspace attivo passato (`None` = nessuno).
    pub(super) active: Option<String>,
    /// Ultimo aspetto mostrato (per invalidare solo se cambia): parte che ridisegna subito
    /// e contatori che ridisegnano al più ogni [`FINE_GAP`].
    seen: (String, Vec<u32>),
    fine_at: Option<Instant>,
    /// Pannello della coda e stima del tempo (src/control/app/index_queue_glue.rs).
    pub(super) queue: QueueUi,
}

impl IndexUi {
    pub fn new(waker: Waker, speed: IndexSpeed) -> Self {
        Self {
            registry: IndexRegistry::new(waker.clone(), speed),
            monitor: Monitor::new(waker),
            roots: Vec::new(),
            active: None,
            seen: (String::new(), Vec::new()),
            fine_at: None,
            queue: QueueUi::default(),
        }
    }
}

/// Contatori che cambiano di continuo (file trovati, fatti): ridisegno al più ogni tanto.
const FINE_GAP: Duration = Duration::from_millis(500);

/// Numero con gli spazi fra le migliaia: `1 234 567`.
pub(super) fn group(n: u32) -> String {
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

/// Indicatore delle indicizzazioni nella barra di stato (tutti i workspace).
pub(super) struct IndexBadge {
    pub rect: Rect,
    label: String,
    /// Avanzamento della costruzione (0..=1); `None` se non si conosce il totale.
    frac: Option<f32>,
    /// Pulsante pausa/ripresa (durante scoperta e costruzione).
    pub pause: Option<Rect>,
    /// Zona «+N in coda ▾» (se c'è altro in coda) e il suo testo.
    pub queue: Option<Rect>,
    queue_label: String,
    paused: bool,
    failed: bool,
    /// Il pannello della coda è aperto (la zona «in coda» si evidenzia).
    open: bool,
}

/// Cosa dice l'indicatore: testo, avanzamento, pausa possibile, errore, quanti altri in coda;
/// `head` è la riga di cui parla. `None` se non c'è niente da fare.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Summary {
    pub label: String,
    pub frac: Option<f32>,
    pub can_pause: bool,
    pub failed: bool,
    pub queued: u32,
    pub head: usize,
}

/// Indicatore globale: parla del lavoro in corso (o del primo in coda) e conta gli altri in coda;
/// senza lavori, di un indice non disponibile o in aggiornamento.
pub(super) fn summary(rows: &[IndexRow], paused: bool) -> Option<Summary> {
    let kinds: Vec<Kind> = rows.iter().map(kind).collect();
    let head = kinds.iter().position(|k| *k == Kind::Running).or_else(|| kinds.iter().position(|k| *k == Kind::Queued));
    if let Some(i) = head {
        let r = &rows[i];
        let name = basename(&r.root.to_string_lossy()).to_string();
        let queued = kinds.iter().enumerate().filter(|(j, k)| *j != i && **k == Kind::Queued).count() as u32;
        let frac = progress(&r.state);
        let (label, frac) = match &r.state {
            IndexState::Building { .. } if paused => (fill("Indicizzazione in pausa · {} {}", &[&name, &percent(frac.unwrap_or(0.0))]), None),
            IndexState::Building { .. } => (fill("Indicizzazione {}", &[&name]), frac),
            IndexState::Discovering { .. } if paused => (fill("Indicizzazione in pausa · {}", &[&name]), None),
            IndexState::Discovering { found } => (fill("Indicizzazione {}: {} file trovati", &[&name, &group(*found)]), None),
            _ => (fill("Aggiornamento indice {}…", &[&name]), None),
        };
        let can_pause = matches!(r.state, IndexState::Building { .. } | IndexState::Discovering { .. });
        return Some(Summary { label, frac, can_pause, failed: false, queued, head: i });
    }
    if let Some(i) = kinds.iter().position(|k| *k == Kind::Failed) {
        let name = basename(&rows[i].root.to_string_lossy()).to_string();
        return Some(Summary { label: fill("Indice {} non disponibile", &[&name]), frac: None, can_pause: false, failed: true, queued: 0, head: i });
    }
    let i = rows.iter().position(|r| matches!(r.state, IndexState::Updating { pending } if pending > 0))?;
    let name = basename(&rows[i].root.to_string_lossy()).to_string();
    Some(Summary { label: fill("Aggiornamento indice {}…", &[&name]), frac: None, can_pause: false, failed: false, queued: 0, head: i })
}

/// Avanzamento della costruzione (file fatti / totali), se c'è.
pub(super) fn progress(state: &IndexState) -> Option<f32> {
    match state {
        IndexState::Building { done, total } if *total > 0 => Some((*done as f32 / *total as f32).clamp(0.0, 1.0)),
        IndexState::Building { .. } => Some(0.0),
        _ => None,
    }
}

/// Percentuale mostrata: per difetto, così il 100% compare solo a lavoro finito.
pub(super) fn percent(frac: f32) -> String {
    format!("{}%", (frac * 100.0).floor() as u32)
}

/// Aspetto di indicatore e pannello: la prima parte cambia di rado e ridisegna subito, la
/// seconda sono i contatori (file trovati, fatti) che ridisegnano al più ogni [`FINE_GAP`]. A
/// pannello chiuso conta solo quello che mostra l'indicatore.
pub(super) fn looks(rows: &[IndexRow], paused: bool, open: bool, eta: &str) -> (String, Vec<u32>) {
    let mut coarse = format!("{paused}|");
    let mut fine = Vec::new();
    if open {
        coarse.push_str(eta);
        for r in rows {
            let pct = progress(&r.state).map_or(0, |f| (f * 100.0).floor() as u32);
            let tag = match &r.state {
                IndexState::Absent => "a".to_string(),
                IndexState::Discovering { .. } => "d".to_string(),
                IndexState::Building { .. } => format!("b{pct}"),
                IndexState::Updating { .. } => "u".to_string(),
                IndexState::Ready => "r".to_string(),
                IndexState::Error(e) => format!("e{e}"),
            };
            coarse.push_str(&format!("|{}{:?}{}{}", r.root.display(), kind(r), tag, r.resumed));
            let (a, b) = match r.state {
                IndexState::Discovering { found } => (found, 0),
                IndexState::Building { done, total } => (done, total),
                IndexState::Updating { pending } => (pending, 0),
                _ => (0, 0),
            };
            fine.extend([a, b, r.files]);
        }
    } else if let Some(s) = summary(rows, paused) {
        // L'indicatore: la percentuale è nella barra (`frac`), i file trovati nel testo.
        let pct = s.frac.map_or(0, |f| (f * 100.0).floor() as u32);
        let found = match rows[s.head].state {
            IndexState::Discovering { found } if !paused => found,
            _ => 0,
        };
        let label = if found > 0 { String::new() } else { s.label };
        coarse.push_str(&format!("{label}|{pct}|{}|{}|{}", s.queued, s.can_pause, s.failed));
        fine.push(found);
    }
    (coarse, fine)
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

    /// `Wake::Index`: stato, avanzamento o coda cambiati. Vero se indicatore o pannello cambiano a
    /// schermo: durante la costruzione i risvegli arrivano ogni 100 ms, ma la percentuale cambia
    /// ogni qualche secondo, e ridisegnare tutta la finestra a ogni risveglio rallenta
    /// l'interfaccia. Prende anche il campione per la stima del tempo.
    pub(super) fn index_wake(&mut self) -> bool {
        let rows = self.idx.registry.overview();
        let paused = self.idx.registry.paused();
        let now = Instant::now();
        self.idx.queue.sample(&rows, paused, now);
        let eta = if self.idx.queue.open { self.idx.queue.eta_text(paused) } else { String::new() };
        let (coarse, fine) = looks(&rows, paused, self.idx.queue.open, &eta);
        if coarse != self.idx.seen.0 {
            self.idx.seen = (coarse, fine);
            self.idx.fine_at = Some(now);
            return true;
        }
        if fine != self.idx.seen.1 && self.idx.fine_at.is_none_or(|t| now.duration_since(t) >= FINE_GAP) {
            self.idx.seen.1 = fine;
            self.idx.fine_at = Some(now);
            return true;
        }
        false
    }

    /// Timer dei cambiamenti sul disco (`FS_TIMER`): cambiamenti all'indice del workspace attivo.
    pub(super) fn index_fs_tick(&mut self) {
        let Some(root) = self.idx.active.as_deref() else { return };
        let changes = self.idx.monitor.take();
        if changes.overflow || !changes.paths.is_empty() {
            self.idx.registry.on_fs_changes(Path::new(root), &changes);
        }
    }

    /// Indicatore nella barra di stato; `None` se non c'è niente da fare. Da destra: «+N in coda
    /// ▾», pulsante pausa/ripresa, percentuale, barra di avanzamento, testo.
    pub(super) fn index_badge(&self) -> Option<IndexBadge> {
        let rows = self.idx.registry.overview();
        let paused = self.idx.registry.paused();
        let s = summary(&rows, paused)?;
        let (w, h) = self.client_dip();
        let right = [self.upload_rect().map(|(r, _)| r.x), self.update_badge().map(|(r, _)| r.x)]
            .into_iter()
            .flatten()
            .fold(w - 4.0, f32::min)
            - 6.0;
        let queue_label = if s.queued > 0 { fill("+{} in coda ▾", &[&s.queued.to_string()]) } else { String::new() };
        let queue_w = if s.queued > 0 { self.renderer.ui_text_width(&queue_label) + 20.0 } else { 0.0 };
        let extra = if s.frac.is_some() { BAR_W + 8.0 + PCT_W } else { 0.0 } + if s.can_pause { PAUSE_W } else { 0.0 } + queue_w;
        let bw = (self.renderer.ui_text_width(&s.label) + 24.0 + extra).min(right.max(0.0));
        let rect = Rect::new((right - bw).max(0.0), h - STATUS_H, bw, STATUS_H);
        let queue = (s.queued > 0).then(|| Rect::new(rect.x + rect.w - queue_w, rect.y, queue_w, rect.h));
        let pause_end = rect.x + rect.w - queue_w;
        let pause = s.can_pause.then(|| Rect::new(pause_end - PAUSE_W, rect.y, PAUSE_W, rect.h));
        Some(IndexBadge { rect, label: s.label, frac: s.frac, pause, queue, queue_label, paused, failed: s.failed, open: self.idx.queue.open })
    }

    /// Tooltip dell'indicatore nel punto (`x`, `y`): sui pulsanti dice cosa fanno.
    pub(super) fn index_tip(&self, x: f32, y: f32) -> String {
        if let Some(b) = self.index_badge() {
            if b.pause.is_some_and(|r| r.contains(x, y)) {
                return tr(if b.paused { "Riprendi l'indicizzazione" } else { "Metti in pausa l'indicizzazione" }).to_string();
            }
            if b.queue.is_some_and(|r| r.contains(x, y)) {
                return tr("Mostra la coda delle indicizzazioni").to_string();
            }
        }
        let rows = self.idx.registry.overview();
        match summary(&rows, self.idx.registry.paused()) {
            Some(s) => {
                let r = &rows[s.head];
                tip_text(&r.state, basename(&r.root.to_string_lossy()))
            }
            None => String::new(),
        }
    }

    /// Il punto è sull'indicatore (tutto cliccabile: pausa o pannello della coda)?
    pub(super) fn index_badge_hit(&self, x: f32, y: f32) -> bool {
        self.index_badge().is_some_and(|b| b.rect.contains(x, y))
    }

    /// Click sull'indicatore: il pulsante inverte la pausa, il resto apre o chiude il pannello
    /// della coda. Vero se il click era suo.
    pub(super) fn index_badge_click(&mut self, x: f32, y: f32) -> bool {
        let Some(b) = self.index_badge().filter(|b| b.rect.contains(x, y)) else { return false };
        if b.pause.is_some_and(|r| r.contains(x, y)) {
            let on = !self.idx.registry.paused();
            self.idx.registry.set_paused(on);
        } else {
            self.idx.queue.open = !self.idx.queue.open;
            self.idx.queue.hover = None;
        }
        self.invalidate();
        true
    }
}

/// Disegna l'indicatore: pallino, testo, barra di avanzamento con percentuale, pulsante pausa
/// (due barrette) o ripresa (▶) e «+N in coda ▾». Pallino vuoto se in pausa, spento se l'indice
/// non è disponibile.
pub(super) fn draw(d: &mut Draw, t: &Theme, badge: &Option<IndexBadge>) {
    let Some(b) = badge else { return };
    let r = b.rect;
    let (dx, dy) = (r.x + 9.0, r.y + r.h / 2.0);
    if b.paused && !b.failed {
        d.ellipse(dx, dy, 3.0, 3.0, hex(t.muted), Some(1.0));
    } else {
        d.ellipse(dx, dy, 3.0, 3.0, hex(if b.failed { t.muted } else { t.accent }), None);
    }
    let mut end = r.x + r.w;
    if let Some(q) = b.queue {
        if b.open {
            d.fill(q.x, q.y, q.w, q.h, hex(t.surface));
        }
        d.fill(q.x, q.y + 4.0, 1.0, q.h - 8.0, hex(t.surface));
        d.ui_text(&b.queue_label, q.x + 10.0, crate::entity::style::text_top(r.y, r.h), q.w - 10.0, r.h, hex(if b.open { t.accent } else { crate::entity::style::secondary(t) }));
        end = q.x;
    }
    if let Some(p) = b.pause {
        let code = if b.paused { crate::entity::style::glyph::PLAY } else { crate::entity::style::glyph::PAUSE };
        crate::boundary::ui::widgets::icon(d, code, p, crate::entity::style::glyph::Size::Header, hex(t.fg));
        end = p.x;
    }
    if let Some(frac) = b.frac {
        let pct_x = end - PCT_W;
        d.ui_text(&percent(frac), pct_x + 4.0, crate::entity::style::text_top(r.y, r.h), PCT_W - 4.0, r.h, hex(crate::entity::style::secondary(t)));
        let (bx, by) = (pct_x - BAR_W, r.y + r.h / 2.0 - 3.0);
        d.fill(bx, by, BAR_W, 6.0, hex(t.surface));
        let fill = if b.paused { t.muted } else { t.accent };
        d.fill(bx, by, BAR_W * frac, 6.0, hex(fill));
        end = bx - 8.0;
    }
    d.ui_text(&b.label, r.x + 18.0, crate::entity::style::text_top(r.y, r.h), (end - r.x - 18.0).max(0.0), r.h, hex(crate::entity::style::secondary(t)));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::index::lifecycle::Turn;
    use std::path::PathBuf;

    fn row(root: &str, state: IndexState, turn: Option<Turn>) -> IndexRow {
        IndexRow { root: PathBuf::from(root), state, turn, resumed: false, files: 0 }
    }

    #[test]
    fn numeri_raggruppati() {
        assert_eq!(group(0), "0");
        assert_eq!(group(999), "999");
        assert_eq!(group(1234), "1 234");
        assert_eq!(group(1234567), "1 234 567");
    }

    #[test]
    fn indicatore_globale_con_la_coda() {
        // Niente da fare: nessun indicatore.
        assert_eq!(summary(&[], false), None);
        assert_eq!(summary(&[row("C:\\w", IndexState::Ready, None), row("C:\\v", IndexState::Absent, None)], false), None);
        // In corso un workspace non attivo, altri due in coda.
        let rows = vec![
            row("C:\\src\\sisar", IndexState::Building { done: 37, total: 100 }, Some(Turn::Running)),
            row("C:\\src\\sidi2", IndexState::Building { done: 0, total: 12 }, Some(Turn::Queued)),
            row("C:\\src\\x", IndexState::Discovering { found: 3200 }, Some(Turn::Loading)),
            row("C:\\src\\pronto", IndexState::Ready, None),
        ];
        let s = summary(&rows, false).unwrap();
        assert_eq!(s.label, "Indicizzazione sisar");
        assert_eq!((s.frac, s.queued, s.can_pause, s.head), (Some(0.37), 2, true, 0));
        // In pausa: niente barra, la percentuale nel testo.
        let s = summary(&rows, true).unwrap();
        assert!(s.label.contains("pausa") && s.label.contains("sisar") && s.label.contains("37%"));
        assert_eq!(s.frac, None);
        // Solo scoperta (nessun lavoro pesante in corso): parla del primo in coda.
        let s = summary(&rows[2..], false).unwrap();
        assert!(s.label.contains("3 200") && s.queued == 0 && s.can_pause);
        // Errore e aggiornamento, senza lavori.
        let s = summary(&[row("C:\\a", IndexState::Ready, None), row("C:\\e", IndexState::Error("disco pieno".into()), None)], false).unwrap();
        assert!(s.failed && s.label.contains("non disponibile") && s.head == 1);
        let s = summary(&[row("C:\\a", IndexState::Updating { pending: 3 }, None)], false).unwrap();
        assert!(s.label.contains("Aggiornamento") && !s.can_pause);
        // Compattazione in corso: aggiornamento, senza pausa.
        let s = summary(&[row("C:\\a", IndexState::Ready, Some(Turn::Running))], false).unwrap();
        assert!(s.label.contains("Aggiornamento") && !s.can_pause);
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
    fn ridisegno_solo_se_cambia_quello_che_si_vede() {
        let b = |done| vec![row("C:\\a", IndexState::Building { done, total: 1000 }, Some(Turn::Running))];
        // Pannello chiuso: stessa percentuale, stesso aspetto.
        assert_eq!(looks(&b(370), false, false, ""), looks(&b(371), false, false, ""));
        assert_ne!(looks(&b(370), false, false, "").0, looks(&b(380), false, false, "").0);
        // Pannello aperto: i file fatti sono contatori (ridisegno rallentato), la percentuale no.
        let (c1, f1) = looks(&b(370), false, true, "");
        let (c2, f2) = looks(&b(371), false, true, "");
        assert_eq!(c1, c2);
        assert_ne!(f1, f2);
        // File trovati durante la scoperta: contatore anche a pannello chiuso.
        let d = |found| vec![row("C:\\a", IndexState::Discovering { found }, Some(Turn::Loading))];
        let (c1, f1) = looks(&d(10), false, false, "");
        let (c2, f2) = looks(&d(20), false, false, "");
        assert_eq!(c1, c2);
        assert_ne!(f1, f2);
        // Pausa e stima del tempo cambiano l'aspetto.
        assert_ne!(looks(&b(370), true, false, "").0, looks(&b(370), false, false, "").0);
        assert_ne!(looks(&b(370), false, true, "~3 min").0, looks(&b(370), false, true, "~2 min").0);
        // Workspace pronti, pannello chiuso: niente da mostrare.
        assert_eq!(looks(&[row("C:\\a", IndexState::Ready, None)], false, false, ""), ("false|".to_string(), vec![]));
    }

    #[test]
    fn tooltip_ha_la_frase_sulle_ricerche() {
        let t = tip_text(&IndexState::Error("disco pieno".into()), "app");
        assert!(t.contains("disco pieno") && t.contains("più lente"));
    }
}
