//! Coda delle indicizzazioni: pannello aperto dall'indicatore della barra di stato
//! (`index_glue.rs`) con il lavoro in corso, quelli in coda nell'ordine della `Policy` (prima il
//! workspace attivo), gli indici pronti e quelli non disponibili. ⏸/▶ è la pausa globale, ✕, Esc
//! o un click fuori chiudono, un click su una riga attiva quel workspace.
//!
//! Qui la scelta di cosa mostrare (pura, con i test) e la stima del tempo che manca, dalla
//! velocità dell'ultimo minuto: i campioni (istante, file fatti) si prendono a ogni
//! `Wake::Index`. Layout, hit-test e disegno in `boundary/ui/index_queue.rs`.

use super::App;
use super::index_glue::{group, percent, progress};
use crate::boundary::platform::gfx::Draw;
use crate::boundary::system::index::IndexRow;
use crate::boundary::ui::index_queue::{self as ui, Click, Layout, Row, Section, View};
use crate::control::input::CursorKind;
use crate::control::workspace::basename;
use crate::entity::i18n::{fill, tr};
use crate::entity::index::IndexState;
use crate::entity::index::lifecycle::{Turn, same_root};
use crate::entity::layout::Rect;
use crate::entity::theme::Theme;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::time::Instant;

/// Finestra della velocità per la stima del tempo.
const ETA_WINDOW: f32 = 60.0;
/// Nei primi secondi di una costruzione la stima non si mostra (troppo ballerina).
const ETA_MIN: f32 = 10.0;

/// Dove sta un indice nel pannello.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Kind {
    Running,
    Queued,
    Ready,
    Failed,
}

/// Sezione di una riga: in corso (il lavoro pesante della `Policy`), in coda (in coda o in
/// scoperta dei file), pronto, non disponibile. Un caricamento di un `.spx` valido è «pronto».
pub(super) fn kind(r: &IndexRow) -> Kind {
    if matches!(r.state, IndexState::Error(_)) {
        return Kind::Failed;
    }
    match r.turn {
        Some(Turn::Running) => Kind::Running,
        Some(Turn::Queued) => Kind::Queued,
        _ if matches!(r.state, IndexState::Discovering { .. } | IndexState::Building { .. }) => Kind::Queued,
        _ => Kind::Ready,
    }
}

/// Campioni della costruzione in corso per la stima del tempo.
#[derive(Default)]
struct Eta {
    root: Option<PathBuf>,
    total: u32,
    start: Option<Instant>,
    /// (secondi dall'inizio, file fatti), al più l'ultimo minuto (più uno prima).
    samples: VecDeque<(f32, u32)>,
    /// Secondi dall'inizio all'ultimo campione preso.
    now: f32,
}

impl Eta {
    /// Campione dalla costruzione in corso (`None` = nessuna, o in pausa: si riparte da zero).
    fn feed(&mut self, running: Option<(&Path, u32, u32)>, now: Instant) {
        let Some((root, done, total)) = running else {
            *self = Eta::default();
            return;
        };
        let restart = self.root.as_deref() != Some(root) || self.total != total || self.samples.back().is_some_and(|s| done < s.1);
        if restart || self.start.is_none() {
            *self = Eta { root: Some(root.to_path_buf()), total, start: Some(now), ..Eta::default() };
        }
        let t = self.start.map_or(0.0, |s| now.duration_since(s).as_secs_f32());
        self.now = t;
        // Lo zero iniziale non conta: una ripresa dal checkpoint salta subito a metà.
        if done > 0 && self.samples.back().is_none_or(|s| s.1 != done) {
            self.samples.push_back((t, done));
        }
        while self.samples.len() > 2 && self.samples[1].0 < t - ETA_WINDOW {
            self.samples.pop_front();
        }
    }

    fn secs(&self) -> Option<u32> {
        let v: Vec<(f32, u32)> = self.samples.iter().copied().collect();
        eta_secs(&v, self.now, self.total)
    }
}

/// Secondi che mancano dalla velocità fra il primo e l'ultimo campione (secondi dall'inizio,
/// file fatti); `None` nei primi [`ETA_MIN`] secondi o se non si va avanti.
pub(super) fn eta_secs(samples: &[(f32, u32)], now: f32, total: u32) -> Option<u32> {
    if now < ETA_MIN {
        return None;
    }
    let (&(t0, d0), &(t1, d1)) = (samples.first()?, samples.last()?);
    if t1 - t0 < 3.0 || d1 <= d0 {
        return None;
    }
    let rate = (d1 - d0) as f32 / (t1 - t0);
    Some((total.saturating_sub(d1) as f32 / rate).ceil() as u32)
}

/// Tempo che manca, a grana grossa: «meno di un minuto», «~14 min», «~2 h 05 min».
pub(super) fn fmt_eta(secs: u32) -> String {
    if secs < 60 {
        return tr("meno di un minuto").to_string();
    }
    let min = secs.div_ceil(60);
    if min < 60 {
        fill("~{} min", &[&min.to_string()])
    } else {
        fill("~{} h {} min", &[&(min / 60).to_string(), &format!("{:02}", min % 60)])
    }
}

/// Pannello della coda: aperto o no, riga sotto il mouse, stima del tempo.
#[derive(Default)]
pub(super) struct QueueUi {
    pub open: bool,
    pub hover: Option<usize>,
    eta: Eta,
}

impl QueueUi {
    /// Campione per la stima del tempo (a ogni `Wake::Index`).
    pub fn sample(&mut self, rows: &[IndexRow], paused: bool, now: Instant) {
        let running = rows.iter().find(|r| kind(r) == Kind::Running).and_then(|r| match r.state {
            IndexState::Building { done, total } if !paused => Some((r.root.as_path(), done, total)),
            _ => None,
        });
        self.eta.feed(running, now);
    }

    /// Stima del tempo da mostrare (vuota se non c'è).
    pub fn eta_text(&self, paused: bool) -> String {
        if paused { String::new() } else { self.eta.secs().map(fmt_eta).unwrap_or_default() }
    }
}

/// Righe del pannello (ordinate per sezione, nell'ordine della coda) e cartella di ciascuna.
pub(super) fn rows(list: &[IndexRow], active: Option<&str>, paused: bool, eta: &str) -> Vec<(Row, PathBuf)> {
    let mut sorted: Vec<(Kind, &IndexRow)> = list.iter().map(|r| (kind(r), r)).collect();
    sorted.sort_by_key(|(k, _)| *k);
    let running = sorted.iter().find(|(k, _)| *k == Kind::Running).map(|(_, r)| name_of(r));
    let mut n = 0;
    sorted
        .into_iter()
        .map(|(k, r)| {
            let name = name_of(r);
            let is_active = active.is_some_and(|a| same_root(a, &r.root.to_string_lossy()));
            let found = |f: u32| fill("ricerca dei file… {} trovati", &[&group(f)]);
            let after = |s: String| match &running {
                Some(run) => format!("{s} · {}", fill("parte dopo {}", &[run])),
                None => s,
            };
            let mut row = Row { section: Section::Ready, mark: String::new(), name, active: is_active, frac: None, right: String::new(), detail: String::new() };
            match k {
                Kind::Running => {
                    row.section = Section::Running;
                    row.mark = "▶".into();
                    match r.state {
                        IndexState::Building { done, total } => {
                            let frac = progress(&r.state).unwrap_or(0.0);
                            row.frac = Some(frac);
                            row.right = percent(frac);
                            let mut parts = vec![fill("{} / {} file", &[&group(done), &group(total)])];
                            if !eta.is_empty() {
                                parts.push(eta.to_string());
                            }
                            if r.resumed {
                                parts.push(tr("ripreso dal checkpoint").to_string());
                            }
                            if paused {
                                parts.push(tr("in pausa").to_string());
                            }
                            row.detail = parts.join(" · ");
                        }
                        IndexState::Discovering { found: f } => row.detail = found(f),
                        _ => row.detail = tr("aggiornamento dell'indice…").to_string(),
                    }
                }
                Kind::Queued => {
                    n += 1;
                    row.section = Section::Queued;
                    row.mark = n.to_string();
                    row.detail = match r.state {
                        IndexState::Discovering { found: f } => found(f),
                        IndexState::Building { total, .. } => after(fill("{} file trovati", &[&group(total)])),
                        _ => after(tr("aggiornamento in attesa").to_string()),
                    };
                }
                Kind::Ready => {
                    row.mark = "✓".into();
                    let mut right = if r.files > 0 { fill("{} file", &[&group(r.files)]) } else { String::new() };
                    if let IndexState::Updating { pending } = r.state
                        && pending > 0
                    {
                        let p = fill("{} da aggiornare", &[&group(pending)]);
                        right = if right.is_empty() { p } else { format!("{right} · {p}") };
                    }
                    row.right = right;
                }
                Kind::Failed => {
                    row.section = Section::Failed;
                    row.mark = "✗".into();
                    if let IndexState::Error(msg) = &r.state {
                        row.right = msg.clone();
                    }
                }
            }
            (row, r.root.clone())
        })
        .collect()
}

fn name_of(r: &IndexRow) -> String {
    basename(&r.root.to_string_lossy()).to_string()
}

impl App {
    /// Righe, vista e geometria del pannello, se aperto.
    fn iq_build(&self) -> Option<(View, Layout, Vec<PathBuf>)> {
        if !self.idx.queue.open {
            return None;
        }
        let paused = self.idx.registry.paused();
        let list = self.idx.registry.overview();
        let eta = self.idx.queue.eta_text(paused);
        let (rows, roots): (Vec<Row>, Vec<PathBuf>) = rows(&list, self.idx.active.as_deref(), paused, &eta).into_iter().unzip();
        let (w, h) = self.client_dip();
        let right = self.index_badge().map_or(w - 4.0, |b| b.rect.x + b.rect.w);
        let view = View { rows, paused, right, hover: self.idx.queue.hover };
        let layout = ui::layout(&view, w, h, super::STATUS_H);
        Some((view, layout, roots))
    }

    /// Vista per il disegno (calcolata prima del frame).
    pub(super) fn iq_view(&self) -> Option<(View, Layout)> {
        self.iq_build().map(|(v, l, _)| (v, l))
    }

    /// Riquadro del pannello aperto (per i tagli sopra il browser e i tooltip).
    pub(super) fn iq_rect(&self) -> Option<Rect> {
        self.iq_build().map(|(_, l, _)| l.rect)
    }

    fn iq_close(&mut self) {
        self.idx.queue.open = false;
        self.idx.queue.hover = None;
        self.invalidate();
    }

    /// Click a pannello aperto. Fuori chiude (e il click si ferma lì), tranne sull'indicatore,
    /// che fa da sé (pausa, o chiude il pannello). `true` = gestito.
    pub(super) fn iq_mouse_down(&mut self, x: f32, y: f32) -> bool {
        let Some((_, l, roots)) = self.iq_build() else { return false };
        match ui::click(&l, x, y) {
            Click::Close if !l.rect.contains(x, y) && self.index_badge_hit(x, y) => return false,
            Click::Close => self.iq_close(),
            Click::Pause => {
                let on = !self.idx.registry.paused();
                self.idx.registry.set_paused(on);
                self.invalidate();
            }
            Click::Row(i) => {
                let root = roots[i].to_string_lossy().to_string();
                if let Some(tab) = self.tabs.iter().position(|t| !t.cwd.is_empty() && same_root(&t.cwd, &root)) {
                    self.iq_close();
                    if tab != self.active {
                        self.switch_tab(tab);
                    }
                }
            }
            Click::None => {}
        }
        true
    }

    /// Movimento del mouse: evidenzia la riga sotto il puntatore. `true` = sul pannello.
    pub(super) fn iq_mouse_move(&mut self, x: f32, y: f32) -> bool {
        let Some((_, l, _)) = self.iq_build() else { return false };
        let hover = ui::row_at(&l, x, y);
        if hover != self.idx.queue.hover {
            self.idx.queue.hover = hover;
            self.invalidate();
        }
        l.rect.contains(x, y)
    }

    /// Esc chiude il pannello. `true` = gestito.
    pub(super) fn iq_key_down(&mut self, vk: u16) -> bool {
        if !self.idx.queue.open || vk != crate::entity::keys::VK_ESCAPE {
            return false;
        }
        self.iq_close();
        self.eat_char();
        true
    }

    pub(super) fn iq_cursor(&self, x: f32, y: f32) -> Option<CursorKind> {
        let (_, l, _) = self.iq_build()?;
        if !l.rect.contains(x, y) {
            return None;
        }
        Some(if ui::clickable(&l, x, y) { CursorKind::Hand } else { CursorKind::Arrow })
    }
}

/// Disegna il pannello aperto sopra il velo della finestra `client`.
pub(super) fn draw(d: &mut Draw, t: &Theme, v: &Option<(View, Layout)>, client: (f32, f32)) {
    if let Some((v, l)) = v {
        ui::draw(d, t, v, l, client);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(root: &str, state: IndexState, turn: Option<Turn>) -> IndexRow {
        IndexRow { root: PathBuf::from(root), state, turn, resumed: false, files: 0 }
    }

    #[test]
    fn ordine_e_testi_della_coda() {
        let mut running = row("C:\\src\\sisar", IndexState::Building { done: 28900, total: 78000 }, Some(Turn::Running));
        running.resumed = true;
        let mut ready = row("C:\\src\\spritzer", IndexState::Updating { pending: 3 }, None);
        ready.files = 251;
        // Ordine del registro: in corso, in coda (attivo in testa), in caricamento, poi gli altri.
        let list = vec![
            running,
            row("C:\\src\\sidi2", IndexState::Building { done: 0, total: 12400 }, Some(Turn::Queued)),
            row("C:\\src\\x", IndexState::Discovering { found: 3200 }, Some(Turn::Loading)),
            row("C:\\src\\rotto", IndexState::Error("disco pieno".into()), None),
            ready,
            // `.spx` valido in caricamento: già pronto.
            row("C:\\src\\y", IndexState::Ready, Some(Turn::Loading)),
        ];
        let out = rows(&list, Some("c:/src/sidi2"), false, "~14 min");
        let names: Vec<&str> = out.iter().map(|(r, _)| r.name.as_str()).collect();
        assert_eq!(names, ["sisar", "sidi2", "x", "spritzer", "y", "rotto"]);
        let secs: Vec<Section> = out.iter().map(|(r, _)| r.section).collect();
        assert_eq!(secs, [Section::Running, Section::Queued, Section::Queued, Section::Ready, Section::Ready, Section::Failed]);
        let (r0, r1, r2) = (&out[0].0, &out[1].0, &out[2].0);
        assert_eq!(r0.detail, "28 900 / 78 000 file · ~14 min · ripreso dal checkpoint");
        assert_eq!((r0.right.as_str(), r0.mark.as_str()), ("37%", "▶"));
        assert!(r0.frac.is_some_and(|f| (f - 0.3705).abs() < 0.001));
        assert_eq!((r1.mark.as_str(), r1.active), ("1", true));
        assert_eq!(r1.detail, "12 400 file trovati · parte dopo sisar");
        assert_eq!((r2.mark.as_str(), r2.active, r2.detail.as_str()), ("2", false, "ricerca dei file… 3 200 trovati"));
        assert_eq!(out[3].0.right, "251 file · 3 da aggiornare");
        assert_eq!((out[5].0.mark.as_str(), out[5].0.right.as_str()), ("✗", "disco pieno"));
        assert_eq!(out[1].1, PathBuf::from("C:\\src\\sidi2"));
        // In pausa: lo dice la riga in corso.
        assert!(rows(&list, None, true, "")[0].0.detail.ends_with("in pausa"));
    }

    #[test]
    fn stima_del_tempo() {
        // Primi secondi: niente stima.
        assert_eq!(eta_secs(&[(0.0, 10), (5.0, 60)], 5.0, 1000), None);
        // 10 file/s, ne mancano 900: 90 s.
        assert_eq!(eta_secs(&[(0.0, 10), (10.0, 110)], 12.0, 1000), Some(89));
        // Fermo: niente stima.
        assert_eq!(eta_secs(&[(0.0, 10), (30.0, 10)], 30.0, 1000), None);
        assert_eq!(eta_secs(&[], 30.0, 1000), None);
        assert_eq!(fmt_eta(30), "meno di un minuto");
        assert_eq!(fmt_eta(14 * 60), "~14 min");
        assert_eq!(fmt_eta(14 * 60 + 1), "~15 min");
        assert_eq!(fmt_eta(2 * 3600 + 5 * 60), "~2 h 05 min");
    }

    #[test]
    fn campioni_della_stima() {
        let t0 = Instant::now();
        let at = |s: u64| t0 + std::time::Duration::from_secs(s);
        let a = Path::new("C:\\a");
        let mut e = Eta::default();
        // Ripresa dal checkpoint: lo zero iniziale non conta, il salto a 500 sì.
        e.feed(Some((a, 0, 1000)), at(0));
        e.feed(Some((a, 500, 1000)), at(1));
        e.feed(Some((a, 600, 1000)), at(11));
        assert_eq!(e.secs(), Some(40));
        // Finestra di un minuto: i campioni vecchi si scartano.
        for s in 12..=100u64 {
            e.feed(Some((a, 600 + (s as u32 - 11), 1000)), at(s));
        }
        assert!(e.samples.front().unwrap().0 >= 100.0 - ETA_WINDOW - 1.0);
        assert_eq!(e.secs(), Some(311));
        // Altra cartella o pausa: si riparte.
        e.feed(Some((Path::new("C:\\b"), 10, 50)), at(101));
        assert_eq!((e.samples.len(), e.secs()), (1, None));
        e.feed(None, at(102));
        assert!(e.samples.is_empty() && e.root.is_none());
    }
}
