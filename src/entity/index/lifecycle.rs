//! Politica pura del ciclo di vita degli indici, uno per workspace (piano §4-ter e §4-quater):
//! conteggio dei riferimenti per cartella, coda dei lavori pesanti (uno solo alla volta in tutta
//! l'app, precedenza al workspace attivo, un lavoro iniziato non si butta), scarico dalla RAM
//! dopo [`UNLOAD_AFTER_SECS`] di inattività, pulizia dei `.spx` non usati da [`STALE_DAYS`].
//!
//! Il motore (`boundary::system::index`) gli passa eventi e istanti e ne esegue le decisioni.
//!
//! Ondata 1, agente 1e.

/// Indice non attivo da così tanto: si scaricano TOC e `FileTable` (resta il `.spx`).
pub const UNLOAD_AFTER_SECS: u64 = 10 * 60;
/// `.spx` non aperti da così tanto (o di cartelle sparite) si cancellano.
pub const STALE_DAYS: u64 = 30;

/// Chiave di un indice: percorso canonico della cartella del workspace, confrontato senza
/// distinguere maiuscole su Windows.
pub type Root = String;

/// Eventi dal resto dell'app.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Input {
    /// Un workspace su questa cartella si è aperto (anche al ripristino all'avvio).
    Open(Root),
    /// Un workspace su questa cartella si è chiuso.
    Close(Root),
    /// Workspace attivo cambiato (`None` = nessuno).
    Active(Option<Root>),
    /// Il `.spx` della cartella c'è ed è valido / manca o è da rifare.
    Loaded { root: Root, ok: bool },
    /// Lavoro pesante finito (costruzione o compattazione).
    JobDone(Root),
    /// Tempo che passa (secondi monotoni).
    Tick(u64),
    /// L'overlay di questa cartella è da fondere con la base (richiesta dell'overlay o alla
    /// chiusura): si accoda un `Compact`. Ignorato se l'indice non è pronto o ha già un lavoro.
    WantsCompact(Root),
}

/// Decisioni per il motore.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    /// Leggi in background TOC e `FileTable` e riconcilia `(mtime, size)`.
    Load(Root),
    /// Avvia la prima indicizzazione (o la ricostruzione).
    Build(Root),
    /// Fondi overlay e base.
    Compact(Root),
    /// Libera la RAM dell'indice (il file resta).
    Unload(Root),
    /// Annulla i lavori e dimentica la cartella (nessun workspace la usa più).
    Release(Root),
}

/// Fase di un indice nella politica.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    /// `Load` in corso.
    Loading,
    /// Lavoro pesante in coda.
    Queued,
    /// Lavoro pesante in esecuzione.
    Working,
    /// In RAM e senza lavori.
    Ready,
    /// Scaricato dalla RAM (resta il `.spx`).
    Unloaded,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Job {
    Build,
    Compact,
}

#[derive(Clone, Debug)]
struct Entry {
    root: Root,
    refs: u32,
    phase: Phase,
    /// Ultimo istante in cui era attivo o usato.
    last_used: u64,
}

/// Posto di un indice nella coda dei lavori pesanti (per mostrarla).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Turn {
    /// Il suo lavoro (costruzione o compattazione) è quello in corso.
    Running,
    /// In coda per un lavoro pesante.
    Queued,
    /// Caricamento o scoperta dei file in corso: entrerà in coda se il `.spx` manca.
    Loading,
}

/// Stato della politica.
#[derive(Clone, Debug, Default)]
pub struct Policy {
    entries: Vec<Entry>,
    queue: Vec<(Root, Job)>,
    running: Option<Root>,
    active: Option<Root>,
    now: u64,
}

impl Policy {
    /// Applica un evento e restituisce le azioni da eseguire, in ordine.
    pub fn feed(&mut self, input: Input) -> Vec<Action> {
        let mut out = Vec::new();
        match input {
            Input::Open(root) => match self.find(&root) {
                Some(i) => self.entries[i].refs += 1,
                None => {
                    self.entries.push(Entry { root: root.clone(), refs: 1, phase: Phase::Loading, last_used: self.now });
                    out.push(Action::Load(root));
                }
            },
            Input::Close(root) => {
                if let Some(i) = self.find(&root) {
                    if self.entries[i].refs > 1 {
                        self.entries[i].refs -= 1;
                    } else {
                        let e = self.entries.remove(i);
                        self.queue.retain(|(r, _)| !same_root(r, &e.root));
                        if self.running.as_deref().is_some_and(|r| same_root(r, &e.root)) {
                            self.running = None;
                        }
                        out.push(Action::Release(e.root));
                    }
                }
            }
            Input::Active(new) => {
                if let Some(old) = self.active.take()
                    && let Some(i) = self.find(&old)
                {
                    self.entries[i].last_used = self.now;
                }
                if let Some(r) = &new
                    && let Some(i) = self.find(r)
                {
                    let e = &mut self.entries[i];
                    e.last_used = self.now;
                    if e.phase == Phase::Unloaded {
                        e.phase = Phase::Loading;
                        out.push(Action::Load(e.root.clone()));
                    }
                }
                self.active = new;
            }
            Input::Loaded { root, ok } => {
                if let Some(i) = self.find(&root)
                    && self.entries[i].phase == Phase::Loading
                {
                    if ok {
                        self.entries[i].phase = Phase::Ready;
                    } else {
                        self.entries[i].phase = Phase::Queued;
                        self.queue.push((self.entries[i].root.clone(), Job::Build));
                    }
                }
            }
            Input::JobDone(root) => {
                if self.running.as_deref().is_some_and(|r| same_root(r, &root)) {
                    self.running = None;
                }
                if let Some(i) = self.find(&root)
                    && self.entries[i].phase == Phase::Working
                {
                    self.entries[i].phase = Phase::Ready;
                    self.entries[i].last_used = self.now;
                }
            }
            Input::Tick(t) => {
                self.now = self.now.max(t);
                let now = self.now;
                let active = self.active.clone();
                for e in &mut self.entries {
                    if active.as_deref().is_some_and(|a| same_root(a, &e.root)) {
                        e.last_used = now;
                    } else if e.phase == Phase::Ready && now.saturating_sub(e.last_used) >= UNLOAD_AFTER_SECS {
                        e.phase = Phase::Unloaded;
                        out.push(Action::Unload(e.root.clone()));
                    }
                }
            }
            Input::WantsCompact(root) => {
                if let Some(i) = self.find(&root)
                    && self.entries[i].phase == Phase::Ready
                {
                    self.entries[i].phase = Phase::Queued;
                    self.queue.push((self.entries[i].root.clone(), Job::Compact));
                }
            }
        }
        self.pump(&mut out);
        out
    }

    /// Coda come la vedrà l'utente: il lavoro in corso, poi quelli in coda nell'ordine in cui
    /// partiranno (prima quello del workspace attivo, come in `pump`), poi i caricamenti in corso.
    /// Pura e senza effetti: il motore la pubblica dopo ogni `feed`.
    pub fn order(&self) -> Vec<(Root, Turn)> {
        let mut out: Vec<(Root, Turn)> = Vec::with_capacity(self.queue.len() + 1);
        if let Some(r) = &self.running {
            out.push((r.clone(), Turn::Running));
        }
        let first = self.active.as_deref().and_then(|a| self.queue.iter().position(|(r, _)| same_root(r, a)));
        if let Some(i) = first {
            out.push((self.queue[i].0.clone(), Turn::Queued));
        }
        for (i, (r, _)) in self.queue.iter().enumerate() {
            if Some(i) != first {
                out.push((r.clone(), Turn::Queued));
            }
        }
        for e in &self.entries {
            if e.phase == Phase::Loading {
                out.push((e.root.clone(), Turn::Loading));
            }
        }
        out
    }

    fn find(&self, root: &str) -> Option<usize> {
        self.entries.iter().position(|e| same_root(&e.root, root))
    }

    /// Avvia il prossimo lavoro se nessuno è in corso: precede quello del workspace attivo.
    fn pump(&mut self, out: &mut Vec<Action>) {
        if self.running.is_some() || self.queue.is_empty() {
            return;
        }
        let pos = self
            .active
            .as_deref()
            .and_then(|a| self.queue.iter().position(|(r, _)| same_root(r, a)))
            .unwrap_or(0);
        let (root, job) = self.queue.remove(pos);
        if let Some(i) = self.find(&root) {
            self.entries[i].phase = Phase::Working;
        }
        self.running = Some(root.clone());
        out.push(match job {
            Job::Build => Action::Build(root),
            Job::Compact => Action::Compact(root),
        });
    }
}

/// Stessa cartella? (Windows: senza distinguere maiuscole, separatori `\` e `/` uguali, senza
/// separatore finale.)
pub fn same_root(a: &str, b: &str) -> bool {
    let norm = |s: &str| s.trim_end_matches(['\\', '/']).replace('/', "\\").to_lowercase();
    norm(a) == norm(b)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(s: &str) -> Root {
        s.to_string()
    }
    fn open_ready(p: &mut Policy, root: &str, ok: bool) -> Vec<Action> {
        let mut v = p.feed(Input::Open(r(root)));
        v.extend(p.feed(Input::Loaded { root: r(root), ok }));
        v
    }

    #[test]
    fn apertura_carica_poi_costruisce() {
        let mut p = Policy::default();
        assert_eq!(p.feed(Input::Open(r("C:\\a"))), vec![Action::Load(r("C:\\a"))]);
        assert_eq!(p.feed(Input::Loaded { root: r("C:\\a"), ok: false }), vec![Action::Build(r("C:\\a"))]);
        assert!(p.feed(Input::JobDone(r("C:\\a"))).is_empty());
    }

    #[test]
    fn indice_valido_non_costruisce() {
        let mut p = Policy::default();
        assert_eq!(open_ready(&mut p, "C:\\a", true), vec![Action::Load(r("C:\\a"))]);
    }

    #[test]
    fn stessa_cartella_due_volte() {
        let mut p = Policy::default();
        p.feed(Input::Open(r("C:\\a")));
        assert!(p.feed(Input::Open(r("c:/A/"))).is_empty());
        assert!(p.feed(Input::Close(r("C:\\a"))).is_empty());
        assert_eq!(p.feed(Input::Close(r("C:\\a"))), vec![Action::Release(r("C:\\a"))]);
    }

    #[test]
    fn un_solo_lavoro_con_precedenza_all_attivo() {
        let mut p = Policy::default();
        p.feed(Input::Active(Some(r("A"))));
        p.feed(Input::Open(r("A")));
        p.feed(Input::Open(r("B")));
        p.feed(Input::Open(r("C")));
        // B finisce il caricamento per primo: parte subito.
        assert_eq!(p.feed(Input::Loaded { root: r("B"), ok: false }), vec![Action::Build(r("B"))]);
        assert!(p.feed(Input::Loaded { root: r("C"), ok: false }).is_empty());
        // A (attivo) è in coda dietro C ma passa avanti.
        assert!(p.feed(Input::Loaded { root: r("A"), ok: false }).is_empty());
        assert_eq!(p.feed(Input::JobDone(r("B"))), vec![Action::Build(r("A"))]);
        assert_eq!(p.feed(Input::JobDone(r("A"))), vec![Action::Build(r("C"))]);
    }

    #[test]
    fn cambio_attivo_non_interrompe() {
        let mut p = Policy::default();
        p.feed(Input::Open(r("A")));
        p.feed(Input::Open(r("B")));
        assert_eq!(p.feed(Input::Loaded { root: r("A"), ok: false }), vec![Action::Build(r("A"))]);
        p.feed(Input::Loaded { root: r("B"), ok: false });
        assert!(p.feed(Input::Active(Some(r("B")))).is_empty());
        assert_eq!(p.feed(Input::JobDone(r("A"))), vec![Action::Build(r("B"))]);
    }

    #[test]
    fn chiusura_durante_la_costruzione() {
        let mut p = Policy::default();
        p.feed(Input::Open(r("A")));
        p.feed(Input::Open(r("B")));
        p.feed(Input::Loaded { root: r("A"), ok: false });
        p.feed(Input::Loaded { root: r("B"), ok: false });
        // Chiude A mentre costruisce: rilascio e parte B.
        assert_eq!(p.feed(Input::Close(r("A"))), vec![Action::Release(r("A")), Action::Build(r("B"))]);
        // Un JobDone tardivo di A è ignorato.
        assert!(p.feed(Input::JobDone(r("A"))).is_empty());
    }

    #[test]
    fn chiusura_in_coda_la_toglie() {
        let mut p = Policy::default();
        p.feed(Input::Open(r("A")));
        p.feed(Input::Open(r("B")));
        p.feed(Input::Loaded { root: r("A"), ok: false });
        p.feed(Input::Loaded { root: r("B"), ok: false });
        p.feed(Input::Close(r("B")));
        assert!(p.feed(Input::JobDone(r("A"))).is_empty());
    }

    #[test]
    fn scarico_e_ricarico() {
        let mut p = Policy::default();
        open_ready(&mut p, "A", true);
        open_ready(&mut p, "B", true);
        p.feed(Input::Active(Some(r("A"))));
        assert!(p.feed(Input::Tick(UNLOAD_AFTER_SECS - 1)).is_empty());
        // B non attivo e non usato: scaricato una volta sola; A resta (attivo).
        assert_eq!(p.feed(Input::Tick(UNLOAD_AFTER_SECS)), vec![Action::Unload(r("B"))]);
        assert!(p.feed(Input::Tick(UNLOAD_AFTER_SECS + 5)).is_empty());
        assert_eq!(p.feed(Input::Active(Some(r("B")))), vec![Action::Load(r("B"))]);
        assert!(p.feed(Input::Loaded { root: r("B"), ok: true }).is_empty());
        // A, ora inattivo, si scarica dopo la soglia dal cambio.
        assert!(p.feed(Input::Tick(UNLOAD_AFTER_SECS + 10)).is_empty());
        assert_eq!(p.feed(Input::Tick(2 * UNLOAD_AFTER_SECS + 10)), vec![Action::Unload(r("A"))]);
    }

    #[test]
    fn non_scarica_durante_i_lavori() {
        let mut p = Policy::default();
        open_ready(&mut p, "A", false);
        assert!(p.feed(Input::Tick(UNLOAD_AFTER_SECS * 3)).is_empty());
    }

    #[test]
    fn ordine_della_coda() {
        let mut p = Policy::default();
        assert!(p.order().is_empty());
        p.feed(Input::Open(r("A")));
        p.feed(Input::Open(r("B")));
        p.feed(Input::Open(r("C")));
        p.feed(Input::Open(r("D")));
        // Tutti in caricamento.
        assert_eq!(p.order().len(), 4);
        assert!(p.order().iter().all(|(_, t)| *t == Turn::Loading));
        p.feed(Input::Loaded { root: r("A"), ok: false });
        p.feed(Input::Loaded { root: r("B"), ok: false });
        p.feed(Input::Loaded { root: r("C"), ok: false });
        // A in corso, B e C in coda, D ancora in caricamento.
        let want = vec![(r("A"), Turn::Running), (r("B"), Turn::Queued), (r("C"), Turn::Queued), (r("D"), Turn::Loading)];
        assert_eq!(p.order(), want);
        // C diventa attivo: passa davanti a B (ma A non si interrompe).
        p.feed(Input::Active(Some(r("c"))));
        let want = vec![(r("A"), Turn::Running), (r("C"), Turn::Queued), (r("B"), Turn::Queued), (r("D"), Turn::Loading)];
        assert_eq!(p.order(), want);
        // L'ordine mostrato è quello in cui partono davvero.
        assert_eq!(p.feed(Input::JobDone(r("A"))), vec![Action::Build(r("C"))]);
        assert_eq!(p.order()[..2], [(r("C"), Turn::Running), (r("B"), Turn::Queued)]);
        p.feed(Input::Loaded { root: r("D"), ok: true });
        assert_eq!(p.order(), vec![(r("C"), Turn::Running), (r("B"), Turn::Queued)]);
    }

    #[test]
    fn compattazione_richiesta() {
        let mut p = Policy::default();
        open_ready(&mut p, "A", true);
        assert_eq!(p.feed(Input::WantsCompact(r("A"))), vec![Action::Compact(r("A"))]);
        assert!(p.feed(Input::WantsCompact(r("A"))).is_empty());
        assert!(p.feed(Input::JobDone(r("A"))).is_empty());
        assert_eq!(p.feed(Input::WantsCompact(r("A"))), vec![Action::Compact(r("A"))]);
        // Cartella sconosciuta: ignorata.
        assert!(p.feed(Input::WantsCompact(r("Z"))).is_empty());
    }
}
