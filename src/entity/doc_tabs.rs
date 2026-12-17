//! Tab dei documenti aperti nel pannello dell'editor (accanto all'albero dei file): più documenti
//! aperti insieme, uno solo a vista. Qui solo la logica pura: ordine delle tab, tab attiva,
//! apertura/attivazione/chiusura/ciclo, tab che stanno in una barra larga così (con il menu «» N»
//! per le altre) e insieme delle tab ricordato da ogni workspace con il piano per riaprirlo.

use crate::entity::geom::Rect;
use crate::entity::workdoc::{DocKind, OpenDoc, path_within};
use std::path::{Path, PathBuf};

/// Identità di una tab: il percorso del documento (virtuale per le console) e se è il diff del
/// file (lo stesso file può essere aperto sia nell'editor sia nel diff).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct TabKey {
    pub path: PathBuf,
    pub diff: bool,
}

impl TabKey {
    /// Documento su file (editor, anteprima, modulo, immagine) o console.
    pub fn file(path: &Path) -> TabKey {
        TabKey { path: path.to_path_buf(), diff: false }
    }

    /// Diff di un file toccato.
    pub fn diff(path: &Path) -> TabKey {
        TabKey { path: path.to_path_buf(), diff: true }
    }

    /// Chiave del documento ricordato.
    pub fn of(doc: &OpenDoc) -> TabKey {
        TabKey { path: doc.path.clone(), diff: doc.kind == DocKind::Diff }
    }
}

/// Tab aperte, in ordine, e quella a vista. Vuota = nessun documento.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tabs {
    items: Vec<TabKey>,
    active: Option<usize>,
}

impl Tabs {
    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn items(&self) -> &[TabKey] {
        &self.items
    }

    /// Indice della tab a vista.
    pub fn active(&self) -> Option<usize> {
        self.active
    }

    pub fn active_key(&self) -> Option<&TabKey> {
        self.active.and_then(|i| self.items.get(i))
    }

    pub fn position(&self, k: &TabKey) -> Option<usize> {
        self.items.iter().position(|x| x == k)
    }

    /// Apre la tab `k`: se c'è già diventa attiva, altrimenti si aggiunge subito dopo quella
    /// attiva (in fondo se non ce n'è) e diventa attiva. True se è nuova.
    pub fn open(&mut self, k: TabKey) -> bool {
        if let Some(i) = self.position(&k) {
            self.active = Some(i);
            return false;
        }
        let at = self.active.map_or(self.items.len(), |a| a + 1);
        self.items.insert(at, k);
        self.active = Some(at);
        true
    }

    /// Rende attiva la tab `i`. False se non esiste.
    pub fn activate(&mut self, i: usize) -> bool {
        if i >= self.items.len() {
            return false;
        }
        self.active = Some(i);
        true
    }

    /// Toglie la tab `i`. Se era l'attiva lo diventa quella che ne prende il posto (la successiva),
    /// o la precedente se era l'ultima; nessuna se non ne restano.
    pub fn close(&mut self, i: usize) -> Option<TabKey> {
        if i >= self.items.len() {
            return None;
        }
        let k = self.items.remove(i);
        self.active = match self.active {
            _ if self.items.is_empty() => None,
            Some(a) if a > i => Some(a - 1),
            Some(a) if a == i => Some(i.min(self.items.len() - 1)),
            a => a,
        };
        Some(k)
    }

    /// Tab che diventa attiva con `Ctrl+Tab` (avanti) o `Ctrl+Shift+Tab`, in giro. `None` con
    /// meno di due tab.
    pub fn cycle(&self, forward: bool) -> Option<usize> {
        let n = self.items.len();
        if n < 2 {
            return None;
        }
        let a = self.active.unwrap_or(0);
        Some(if forward { (a + 1) % n } else { (a + n - 1) % n })
    }

    /// Cambia la chiave della tab `i` (documento rinominato o console salvata come file).
    pub fn replace(&mut self, i: usize, k: TabKey) {
        if let Some(x) = self.items.get_mut(i) {
            *x = k;
        }
    }

    /// Cambia la chiave `old` in `new`. False se `old` non c'è.
    pub fn rename(&mut self, old: &TabKey, new: TabKey) -> bool {
        match self.position(old) {
            Some(i) => {
                self.items[i] = new;
                true
            }
            None => false,
        }
    }

    /// Tiene solo le tab per cui `keep(indice, chiave)` è vero; l'attiva tolta passa come in
    /// [`Tabs::close`].
    pub fn retain(&mut self, mut keep: impl FnMut(usize, &TabKey) -> bool) {
        let drop: Vec<usize> = self.items.iter().enumerate().filter(|(i, k)| !keep(*i, k)).map(|(i, _)| i).collect();
        for i in drop.into_iter().rev() {
            self.close(i);
        }
    }

    pub fn clear(&mut self) {
        self.items.clear();
        self.active = None;
    }

    /// Aggiunge `k` in fondo senza cambiare la tab attiva (attiva solo se non ce n'era una).
    /// False se c'era già.
    pub fn append(&mut self, k: TabKey) -> bool {
        if self.position(&k).is_some() {
            return false;
        }
        self.items.push(k);
        if self.active.is_none() {
            self.active = Some(self.items.len() - 1);
        }
        true
    }

    /// Sposta la tab `k` alla posizione `to` (in fondo se oltre), senza cambiare quale è attiva.
    /// False se `k` non c'è.
    pub fn move_to(&mut self, k: &TabKey, to: usize) -> bool {
        let Some(from) = self.position(k) else { return false };
        let active = self.active_key().cloned();
        let key = self.items.remove(from);
        let to = to.min(self.items.len());
        self.items.insert(to, key);
        self.active = active.and_then(|a| self.position(&a));
        true
    }
}

/// Sposta la tab attiva di `from` nell'altro gruppo `to` («Apri a lato»): in `from` diventa
/// attiva la vicina (come chiudendola), in `to` la tab si apre dopo l'attiva e diventa attiva.
/// Restituisce la chiave spostata (`None` se `from` è vuoto).
pub fn move_active(from: &mut Tabs, to: &mut Tabs) -> Option<TabKey> {
    let k = from.close(from.active()?)?;
    to.open(k.clone());
    Some(k)
}

/// Pannello dell'editor diviso in due gruppi affiancati: larghezza del divisore trascinabile e
/// larghezza minima di ogni colonna (DIP).
pub const SPLIT_DIVIDER_W: f32 = 6.0;
pub const SPLIT_MIN_W: f32 = 260.0;

/// Colonna sinistra, divisore e colonna destra del pannello `full` diviso: la sinistra prende
/// la frazione `frac` dello spazio, con almeno [`SPLIT_MIN_W`] per colonna se ci stanno (in un
/// pannello più stretto metà e metà).
pub fn split_columns(full: Rect, frac: f32) -> (Rect, Rect, Rect) {
    let avail = (full.w - SPLIT_DIVIDER_W).max(0.0);
    let lw = if avail >= 2.0 * SPLIT_MIN_W { (avail * frac).clamp(SPLIT_MIN_W, avail - SPLIT_MIN_W) } else { avail * 0.5 };
    let left = Rect::new(full.x, full.y, lw, full.h);
    let div = Rect::new(full.x + lw, full.y, SPLIT_DIVIDER_W.min(full.w), full.h);
    let right = Rect::new(full.x + lw + SPLIT_DIVIDER_W, full.y, avail - lw, full.h);
    (left, div, right)
}

/// Frazione della colonna sinistra con il divisore trascinato al punto `x` del pannello `full`
/// (fra 0.05 e 0.95; il minimo per colonna lo applica [`split_columns`]).
pub fn split_frac_at(full: Rect, x: f32) -> f32 {
    let avail = (full.w - SPLIT_DIVIDER_W).max(1.0);
    ((x - full.x - SPLIT_DIVIDER_W / 2.0) / avail).clamp(0.05, 0.95)
}

/// Zona del pannello dell'editor su cui si rilascia una finestra staccata trascinata (docking
/// col mouse): colonna sinistra o destra del pannello diviso, o tab nel gruppo attivo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DropZone {
    Left,
    Center,
    Right,
}

/// Parte della larghezza del pannello presa da ciascuna delle zone laterali.
pub const DROP_SIDE_FRAC: f32 = 0.3;

/// Le tre zone di rilascio del pannello `panel`, da sinistra: alte come il pannello, le laterali
/// larghe [`DROP_SIDE_FRAC`] del pannello, la centrale il resto.
pub fn drop_zones(panel: Rect) -> [(DropZone, Rect); 3] {
    let side = panel.w * DROP_SIDE_FRAC;
    [
        (DropZone::Left, Rect::new(panel.x, panel.y, side, panel.h)),
        (DropZone::Center, Rect::new(panel.x + side, panel.y, (panel.w - 2.0 * side).max(0.0), panel.h)),
        (DropZone::Right, Rect::new(panel.x + panel.w - side, panel.y, side, panel.h)),
    ]
}

/// Zona di rilascio del pannello `panel` sotto il punto (`None` fuori dal pannello).
pub fn zone_at(panel: Rect, x: f32, y: f32) -> Option<DropZone> {
    drop_zones(panel).into_iter().find(|(_, r)| r.contains(x, y)).map(|(z, _)| z)
}

/// Area che il documento occuperà rilasciandolo nella zona `z` del pannello `panel`: la metà
/// sinistra o destra, o tutto il pannello (come tab).
pub fn drop_preview(panel: Rect, z: DropZone) -> Rect {
    let half = panel.w / 2.0;
    match z {
        DropZone::Left => Rect::new(panel.x, panel.y, half, panel.h),
        DropZone::Right => Rect::new(panel.x + half, panel.y, panel.w - half, panel.h),
        DropZone::Center => panel,
    }
}

/// Distanza verticale (DIP) dalla barra delle tab oltre la quale una tab trascinata si stacca.
pub const TEAR_OFF_DIST: f32 = 40.0;

/// Una tab premuta nella barra `strip` e trascinata fino al punto (x, y) va staccata in una
/// finestra: il punto è uscito dall'area client `client` della finestra, oppure si è allontanato
/// in verticale dalla barra di più di [`TEAR_OFF_DIST`]. Muovendosi lungo la barra (anche sopra
/// l'albero o i terminali, alla stessa altezza) la tab non si stacca: la regola non dipende dalla
/// larghezza del pannello, che col documento staccato può cambiare o sparire.
pub fn tears_off(strip: Rect, client: Rect, x: f32, y: f32) -> bool {
    !client.contains(x, y) || y < strip.y - TEAR_OFF_DIST || y > strip.y + strip.h + TEAR_OFF_DIST
}

/// Tab di una barra che stanno in `avail` DIP (larghezze `widths`, `gap` fra una e l'altra):
/// restituisce gli indici da mostrare, in ordine, e se qualcuna resta fuori. In quel caso si
/// riserva `more_w` per il pulsante del menu con tutte le tab, e la tab `active` resta sempre
/// visibile (al posto delle ultime, se serve). Vale per i terminali e per i documenti.
pub fn fit_tabs(widths: &[f32], active: usize, avail: f32, gap: f32, more_w: f32) -> (Vec<usize>, bool) {
    let total: f32 = widths.iter().map(|w| w + gap).sum();
    if total <= avail {
        return ((0..widths.len()).collect(), false);
    }
    let room = avail - more_w;
    let mut shown = Vec::new();
    let mut used = 0.0;
    for (i, w) in widths.iter().enumerate() {
        if used + w + gap > room {
            break;
        }
        used += w + gap;
        shown.push(i);
    }
    if active < widths.len() && !shown.contains(&active) {
        while let Some(&last) = shown.last() {
            if used + widths[active] + gap <= room {
                break;
            }
            used -= widths[last] + gap;
            shown.pop();
        }
        shown.push(active);
    }
    (shown, true)
}

/// Insieme delle tab che un workspace aveva aperte quando lo si è lasciato (solo in memoria):
/// documenti in ordine, con la loro vista, e quale era a vista.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DocSet {
    pub docs: Vec<OpenDoc>,
    pub active: Option<usize>,
}

impl DocSet {
    pub fn is_empty(&self) -> bool {
        self.docs.is_empty()
    }

    /// Documento che era a vista.
    pub fn active_doc(&self) -> Option<&OpenDoc> {
        self.active.and_then(|i| self.docs.get(i))
    }
}

/// Tab che non stanno nella cartella `root` del workspace in cui si entra: vanno messe via (con
/// salva/scarta/annulla se modificate). Senza cartella nessuna tab è «dentro».
pub fn outside(keys: &[TabKey], root: &Path) -> Vec<TabKey> {
    keys.iter().filter(|k| !path_within(root, &k.path)).cloned().collect()
}

/// Piano per riaprire l'insieme ricordato `set` quando sono già aperte le tab `open`: i documenti
/// da riaprire (quelli non già aperti, nell'ordine ricordato) e la tab da mettere a vista (quella
/// che era a vista, se c'era).
pub fn restore_plan<'a>(open: &[TabKey], set: &'a DocSet) -> (Vec<&'a OpenDoc>, Option<TabKey>) {
    let mut seen: Vec<TabKey> = open.to_vec();
    let mut todo = Vec::new();
    for d in &set.docs {
        let k = TabKey::of(d);
        if !seen.contains(&k) {
            seen.push(k);
            todo.push(d);
        }
    }
    (todo, set.active_doc().map(TabKey::of))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn k(s: &str) -> TabKey {
        TabKey::file(Path::new(s))
    }

    fn names(t: &Tabs) -> Vec<String> {
        t.items().iter().map(|k| k.path.display().to_string()).collect()
    }

    #[test]
    fn apertura_dopo_la_attiva_e_riattivazione() {
        let mut t = Tabs::default();
        assert!(t.is_empty() && t.active().is_none());
        assert!(t.open(k("a")));
        assert!(t.open(k("b")));
        assert_eq!(names(&t), ["a", "b"]);
        assert!(t.activate(0));
        // La nuova va subito dopo quella attiva.
        assert!(t.open(k("c")));
        assert_eq!(names(&t), ["a", "c", "b"]);
        assert_eq!(t.active(), Some(1));
        // Già aperta: diventa attiva, nessun doppione.
        assert!(!t.open(k("b")));
        assert_eq!(t.len(), 3);
        assert_eq!(t.active_key(), Some(&k("b")));
        assert!(!t.activate(9));
        // Lo stesso file nel diff è un'altra tab.
        assert!(t.open(TabKey::diff(Path::new("b"))));
        assert_eq!(t.len(), 4);
    }

    #[test]
    fn chiusura_sceglie_la_vicina() {
        let mut t = Tabs::default();
        for s in ["a", "b", "c", "d"] {
            t.open(k(s));
        }
        t.activate(1);
        // Chiusa l'attiva: prende il posto la successiva.
        assert_eq!(t.close(1), Some(k("b")));
        assert_eq!(t.active_key(), Some(&k("c")));
        // Chiusa una prima dell'attiva: l'attiva resta la stessa.
        t.close(0);
        assert_eq!(t.active_key(), Some(&k("c")));
        // Chiusa l'ultima attiva: la precedente.
        t.activate(1);
        t.close(1);
        assert_eq!(t.active_key(), Some(&k("c")));
        // Chiusa una dopo l'attiva: nulla cambia.
        t.open(k("e"));
        t.activate(0);
        t.close(1);
        assert_eq!(t.active_key(), Some(&k("c")));
        t.close(0);
        assert!(t.is_empty() && t.active().is_none());
        assert_eq!(t.close(0), None);
    }

    #[test]
    fn ciclo_e_rinomina() {
        let mut t = Tabs::default();
        assert_eq!(t.cycle(true), None);
        t.open(k("a"));
        assert_eq!(t.cycle(true), None);
        t.open(k("b"));
        t.open(k("c"));
        assert_eq!(t.cycle(true), Some(0));
        assert_eq!(t.cycle(false), Some(1));
        t.activate(0);
        assert_eq!(t.cycle(false), Some(2));
        assert!(t.rename(&k("b"), k("B")));
        assert!(!t.rename(&k("zz"), k("y")));
        t.replace(2, k("C"));
        assert_eq!(names(&t), ["a", "B", "C"]);
    }

    #[test]
    fn retain_tiene_l_attiva_se_resta() {
        let mut t = Tabs::default();
        for s in ["a", "b", "c", "d"] {
            t.open(k(s));
        }
        t.activate(2);
        t.retain(|_, x| x != &k("a") && x != &k("d"));
        assert_eq!(names(&t), ["b", "c"]);
        assert_eq!(t.active_key(), Some(&k("c")));
        // Tolta anche l'attiva: la vicina.
        t.retain(|i, _| i == 0);
        assert_eq!(t.active_key(), Some(&k("b")));
        t.clear();
        assert!(t.is_empty() && t.active().is_none());
    }

    #[test]
    fn tab_nella_barra() {
        assert_eq!(fit_tabs(&[50.0, 50.0], 1, 200.0, 4.0, 30.0), (vec![0, 1], false));
        assert_eq!(fit_tabs(&[50.0; 5], 0, 200.0, 4.0, 30.0), (vec![0, 1, 2], true));
        assert_eq!(fit_tabs(&[50.0; 5], 4, 200.0, 4.0, 30.0), (vec![0, 1, 4], true));
        assert_eq!(fit_tabs(&[50.0, 300.0], 1, 100.0, 4.0, 30.0), (vec![1], true));
    }

    fn doc(p: &str, kind: DocKind) -> OpenDoc {
        OpenDoc { path: p.into(), kind, view: Default::default() }
    }

    #[test]
    fn fuori_dal_workspace() {
        let keys = [k(r"C:\Work\App\a.rs"), k(r"C:\Other\b.rs"), TabKey::diff(Path::new(r"c:\work\app\c.rs"))];
        assert_eq!(outside(&keys, Path::new(r"C:\Work\App")), vec![k(r"C:\Other\b.rs")]);
        assert_eq!(outside(&keys, Path::new("")).len(), 3);
    }

    #[test]
    fn piano_di_ripristino() {
        let set = DocSet {
            docs: vec![doc(r"C:\w\a.rs", DocKind::Edit), doc(r"C:\w\b.md", DocKind::Preview), doc(r"C:\w\a.rs", DocKind::Diff)],
            active: Some(1),
        };
        assert_eq!(set.active_doc().map(|d| d.kind), Some(DocKind::Preview));
        // a.rs già aperto: si riaprono solo b.md e il diff di a.rs.
        let (todo, act) = restore_plan(&[k(r"C:\w\a.rs")], &set);
        assert_eq!(todo.len(), 2);
        assert_eq!(todo[0].path, PathBuf::from(r"C:\w\b.md"));
        assert_eq!(todo[1].kind, DocKind::Diff);
        assert_eq!(act, Some(k(r"C:\w\b.md")));
        let empty = DocSet::default();
        let (todo, act) = restore_plan(&[], &empty);
        assert!(todo.is_empty() && act.is_none());
        assert!(DocSet::default().is_empty());
    }

    #[test]
    fn sposta_la_attiva_nell_altro_gruppo() {
        let mut a = Tabs::default();
        let mut b = Tabs::default();
        for s in ["x", "y", "z"] {
            a.open(k(s));
        }
        a.activate(1);
        b.open(k("w"));
        assert_eq!(move_active(&mut a, &mut b), Some(k("y")));
        assert_eq!(names(&a), ["x", "z"]);
        assert_eq!(a.active_key(), Some(&k("z")));
        assert_eq!(names(&b), ["w", "y"]);
        assert_eq!(b.active_key(), Some(&k("y")));
        // Svuotato il gruppo, non resta nessuna attiva (il pannello torna a una colonna).
        let mut c = Tabs::default();
        c.open(k("solo"));
        assert_eq!(move_active(&mut c, &mut b), Some(k("solo")));
        assert!(c.is_empty() && c.active().is_none());
        assert_eq!(move_active(&mut c, &mut b), None);
        // Unione dei gruppi: in fondo, l'attiva resta.
        let mut d = Tabs::default();
        d.open(k("p"));
        for key in b.items().to_vec() {
            d.append(key);
        }
        assert!(!d.append(k("p")));
        assert_eq!(names(&d), ["p", "w", "y", "solo"]);
        assert_eq!(d.active_key(), Some(&k("p")));
        let mut e = Tabs::default();
        e.append(k("q"));
        assert_eq!(e.active_key(), Some(&k("q")));
    }

    #[test]
    fn colonne_della_vista_divisa() {
        let full = Rect::new(100.0, 30.0, 806.0, 500.0);
        let (l, d, r) = split_columns(full, 0.5);
        assert_eq!((l.x, l.w), (100.0, 400.0));
        assert_eq!((d.x, d.w), (500.0, SPLIT_DIVIDER_W));
        assert_eq!((r.x, r.w), (506.0, 400.0));
        assert_eq!((l.y, l.h, r.h), (30.0, 500.0, 500.0));
        // Ogni colonna tiene almeno SPLIT_MIN_W.
        let (l, _, r) = split_columns(full, 0.05);
        assert_eq!(l.w, SPLIT_MIN_W);
        assert_eq!(r.w, 800.0 - SPLIT_MIN_W);
        let (l, _, r) = split_columns(full, 0.99);
        assert_eq!(r.w, SPLIT_MIN_W);
        assert_eq!(l.w + r.w + SPLIT_DIVIDER_W, full.w);
        // Pannello troppo stretto per due minimi: metà e metà.
        let (l, _, r) = split_columns(Rect::new(0.0, 0.0, 406.0, 10.0), 0.9);
        assert_eq!((l.w, r.w), (200.0, 200.0));
        // Trascinamento del divisore.
        assert!((split_frac_at(full, 503.0) - 0.5).abs() < 1e-6);
        assert_eq!(split_frac_at(full, 0.0), 0.05);
        assert_eq!(split_frac_at(full, 5000.0), 0.95);
    }

    #[test]
    fn zone_di_rilascio_del_pannello() {
        let p = Rect::new(100.0, 50.0, 1000.0, 600.0);
        let z = drop_zones(p);
        assert_eq!(z[0], (DropZone::Left, Rect::new(100.0, 50.0, 300.0, 600.0)));
        assert_eq!(z[1], (DropZone::Center, Rect::new(400.0, 50.0, 400.0, 600.0)));
        assert_eq!(z[2], (DropZone::Right, Rect::new(800.0, 50.0, 300.0, 600.0)));
        assert_eq!(zone_at(p, 120.0, 60.0), Some(DropZone::Left));
        assert_eq!(zone_at(p, 399.0, 300.0), Some(DropZone::Left));
        assert_eq!(zone_at(p, 400.0, 300.0), Some(DropZone::Center));
        assert_eq!(zone_at(p, 1099.0, 649.0), Some(DropZone::Right));
        assert_eq!(zone_at(p, 99.0, 300.0), None);
        assert_eq!(zone_at(p, 500.0, 650.0), None);
        assert_eq!(drop_preview(p, DropZone::Left), Rect::new(100.0, 50.0, 500.0, 600.0));
        assert_eq!(drop_preview(p, DropZone::Right), Rect::new(600.0, 50.0, 500.0, 600.0));
        assert_eq!(drop_preview(p, DropZone::Center), p);
    }

    #[test]
    fn la_tab_si_stacca_lontano_dalla_barra_o_fuori_dalla_finestra() {
        let strip = Rect::new(200.0, 28.0, 800.0, 30.0);
        let client = Rect::new(0.0, 0.0, 1200.0, 800.0);
        // Lungo la barra, anche oltre il pannello: no.
        assert!(!tears_off(strip, client, 600.0, 40.0));
        assert!(!tears_off(strip, client, 50.0, 40.0));
        assert!(!tears_off(strip, client, 600.0, 58.0 + TEAR_OFF_DIST));
        assert!(!tears_off(strip, client, 600.0, 1.0));
        // Giù nel documento o sopra la finestra, oppure fuori ai lati: sì.
        assert!(tears_off(strip, client, 600.0, 58.0 + TEAR_OFF_DIST + 1.0));
        assert!(tears_off(strip, client, 600.0, -1.0));
        assert!(tears_off(strip, client, -5.0, 40.0));
        assert!(tears_off(strip, client, 1200.0, 40.0));
    }

    #[test]
    fn sposta_una_tab_tenendo_l_attiva() {
        let mut t = Tabs::default();
        for n in ["a", "b", "c"] {
            t.append(k(n));
        }
        t.activate(2);
        assert!(t.move_to(&k("c"), 0));
        assert_eq!(names(&t), ["c", "a", "b"]);
        assert_eq!(t.active_key(), Some(&k("c")));
        assert!(t.move_to(&k("c"), 99));
        assert_eq!(names(&t), ["a", "b", "c"]);
        assert_eq!(t.active(), Some(2));
        assert!(!t.move_to(&k("x"), 0));
    }
}
