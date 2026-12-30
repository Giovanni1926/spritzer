//! Letture dell'albero dei file fuori dal thread UI.
//!
//! Aprire una cartella, rileggere l'albero (anche a ogni notifica del file system), espandere
//! tutto o mostrare un file chiedono una lettura al [`TreeLoader`]: un thread esegue
//! [`file_tree::read`] e sveglia la UI con `Wake::Files`; [`Explorer::on_tree_loads`] applica il
//! risultato. Fino ad allora l'albero resta com'è, e la freccia di una cartella appena aperta è
//! già girata.
//!
//! Una lettura alla volta: le richieste che arrivano intanto si fondono in una sola, che parte
//! alla fine. Cambiando radice la lettura in corso si abbandona e il suo esito si scarta (id).

use super::Explorer;
use crate::control::input::{Wake, Waker};
use crate::entity::file_tree::{self, Listing, Press, Request, Tree};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

/// Attesa massima della prima lettura di una radice nuova: su un disco locale basta, e l'albero
/// passa da una cartella all'altra senza un fotogramma vuoto in mezzo.
const FIRST_WAIT: Duration = Duration::from_millis(20);

/// Cosa fare quando le righe lette sono nell'albero.
#[derive(Debug, PartialEq)]
pub(super) enum After {
    /// Seleziona la voce e la porta in vista.
    Reveal(PathBuf),
    /// Aggiunge la voce alla selezione (`active` = diventa quella attiva).
    Select { path: PathBuf, active: bool },
}

/// Lettura chiesta dalla UI.
#[derive(Default)]
pub(super) struct Job {
    id: u64,
    /// Rilegge la radice e le cartelle espanse.
    pub refresh: bool,
    /// Espande tutto.
    all: bool,
    /// Altre cartelle da leggere.
    dirs: Vec<PathBuf>,
    /// Cartelle da aprire se, a lettura fatta, sono righe dell'albero.
    open: HashSet<PathBuf>,
    /// Cartelle chiuse dall'utente dopo la richiesta: restano chiuse.
    closed: HashSet<PathBuf>,
    pub after: Vec<After>,
}

impl Job {
    /// Legge `dir` e la apre quando compare nell'albero.
    pub fn open(&mut self, dir: &Path) {
        self.dirs.push(dir.to_path_buf());
        self.closed.remove(dir);
        self.open.insert(dir.to_path_buf());
    }
}

struct Shared {
    done: Mutex<Vec<(u64, Listing)>>,
    cv: Condvar,
}

/// Lettore dell'albero di un `Explorer`.
pub(super) struct TreeLoader {
    shared: Arc<Shared>,
    /// Le letture con un id più basso sono abbandonate.
    first: Arc<AtomicU64>,
    next: u64,
    running: Option<Job>,
    pending: Option<Job>,
    /// Nei test le letture si aspettano subito, tranne quando si prova proprio l'attesa.
    #[cfg(test)]
    pub hold: bool,
}

impl Default for TreeLoader {
    fn default() -> Self {
        Self {
            shared: Arc::new(Shared { done: Mutex::new(Vec::new()), cv: Condvar::new() }),
            first: Arc::default(),
            next: 1,
            running: None,
            pending: None,
            #[cfg(test)]
            hold: false,
        }
    }
}

impl TreeLoader {
    /// Richiesta in attesa, a cui aggiungere quello che serve.
    fn want(&mut self) -> &mut Job {
        self.pending.get_or_insert_default()
    }

    /// Dimentica tutto (radice cambiata): la lettura in corso si ferma appena può.
    fn abandon(&mut self) {
        self.first.store(self.next, Ordering::Relaxed);
        self.running = None;
        self.pending = None;
    }

    fn jobs(&mut self) -> impl Iterator<Item = &mut Job> {
        self.running.iter_mut().chain(self.pending.iter_mut())
    }

    /// L'utente ha chiuso `dir`: le letture già chieste non la riaprono.
    fn close(&mut self, dir: &Path) {
        for j in self.jobs() {
            j.open.remove(dir);
            j.closed.insert(dir.to_path_buf());
        }
    }

    /// L'utente ha riaperto `dir`.
    fn reopen(&mut self, dir: &Path) {
        for j in self.jobs() {
            j.closed.remove(dir);
        }
    }

    /// L'utente ha compresso tutto: le letture già chieste non aprono più niente.
    fn close_all(&mut self) {
        for j in self.jobs() {
            j.all = false;
            j.open.clear();
            j.after.clear();
        }
    }

    /// L'utente ha scelto un'altra riga: selezioni e spostamenti in attesa non valgono più.
    pub fn forget_after(&mut self) {
        for j in self.jobs() {
            j.after.clear();
        }
    }

    pub fn is_loading(&self) -> bool {
        self.running.is_some()
    }

    /// Avvia la richiesta in attesa, se non c'è già una lettura in corso.
    fn start(&mut self, tree: &Tree, waker: Waker) {
        if self.running.is_some() {
            return;
        }
        let Some(mut job) = self.pending.take() else { return };
        job.id = self.next;
        self.next += 1;
        let mut dirs = Vec::new();
        if job.refresh {
            dirs.push(tree.root.clone());
            dirs.extend(tree.expanded_dirs());
        }
        dirs.append(&mut job.dirs);
        let req = Arc::new(Request { root: tree.root.clone(), dirs, all: job.all });
        let (id, shared, first) = (job.id, self.shared.clone(), self.first.clone());
        self.running = Some(job);
        let r = req.clone();
        let w = waker.clone();
        let spawned = std::thread::Builder::new().name("tree-read".into()).spawn(move || {
            let listing = file_tree::read(&r, &|| first.load(Ordering::Relaxed) <= id);
            if first.load(Ordering::Relaxed) <= id {
                finish(&shared, id, listing, &w);
            }
        });
        if spawned.is_err() {
            // Thread non disponibile: si legge qui, senza perdere la richiesta.
            finish(&self.shared, id, file_tree::read(&req, &|| true), &waker);
        }
    }

    /// Lettura finita, con la sua richiesta. Gli esiti di letture abbandonate si buttano.
    fn take(&mut self) -> Option<(Job, Listing)> {
        let id = self.running.as_ref()?.id;
        let done = std::mem::take(&mut *self.shared.done.lock().unwrap_or_else(|e| e.into_inner()));
        let (_, listing) = done.into_iter().find(|(i, _)| *i == id)?;
        Some((self.running.take()?, listing))
    }

    /// Aspetta al massimo `limit` la fine della lettura in corso. Vero se è finita.
    fn wait(&self, limit: Duration) -> bool {
        let Some(id) = self.running.as_ref().map(|j| j.id) else { return false };
        let done = self.shared.done.lock().unwrap_or_else(|e| e.into_inner());
        let (done, _) = self
            .shared
            .cv
            .wait_timeout_while(done, limit, |d| !d.iter().any(|(i, _)| *i == id))
            .unwrap_or_else(|e| e.into_inner());
        done.iter().any(|(i, _)| *i == id)
    }
}

fn finish(shared: &Shared, id: u64, listing: Listing, waker: &Waker) {
    shared.done.lock().unwrap_or_else(|e| e.into_inner()).push((id, listing));
    shared.cv.notify_all();
    waker.wake(Wake::Files);
}

impl Explorer {
    /// Chiede una lettura dell'albero: `fill` dice cosa.
    pub(super) fn tree_want(&mut self, fill: impl FnOnce(&mut Job)) {
        fill(self.tree_loads.want());
        self.start_tree_load();
        #[cfg(test)]
        if !self.tree_loads.hold {
            self.wait_tree();
        }
    }

    fn start_tree_load(&mut self) {
        let waker = self.wake_handle();
        self.tree_loads.start(&self.tree, waker);
    }

    /// Letture dell'albero finite (`Wake::Files`). Vero se le righe vanno ridisegnate.
    pub fn on_tree_loads(&mut self) -> bool {
        let Some((job, listing)) = self.tree_loads.take() else { return false };
        self.apply_tree(job, listing);
        self.start_tree_load();
        true
    }

    /// Nei test: aspetta tutte le letture chieste e le applica.
    #[cfg(test)]
    pub(super) fn wait_tree(&mut self) {
        while self.tree_loads.is_loading() {
            assert!(self.tree_loads.wait(Duration::from_secs(30)), "lettura dell'albero mai finita");
            self.on_tree_loads();
        }
    }

    fn apply_tree(&mut self, job: Job, listing: Listing) {
        // La riga di creazione in linea sta sotto una riga: la segue se cambia posto.
        let anchor = self.creating.as_ref().and_then(|c| c.after).and_then(|i| self.tree.entries.get(i)).map(|e| e.path.clone());
        self.tree.apply(listing, |p| !job.closed.contains(p) && (job.all || job.open.contains(p)));
        if let Some(c) = self.creating.as_mut()
            && let Some(p) = anchor
        {
            c.after = self.tree.row_of(&p).or_else(|| self.tree.row_of(&c.dir));
        }
        for a in job.after {
            match a {
                After::Reveal(p) => self.show_row(&p),
                After::Select { path, active } => self.tree.add_selected(&path, active),
            }
        }
    }

    /// Cambia la radice dell'albero (niente se è già quella).
    pub(super) fn set_tree_root(&mut self, root: &Path) {
        if !self.tree.begin_root(root) {
            return;
        }
        self.tree_loads.abandon();
        self.tree_want(|j| j.refresh = true);
        if self.tree_loads.wait(FIRST_WAIT) {
            self.on_tree_loads();
        }
    }

    /// Svuota l'albero (nessun workspace aperto).
    pub(super) fn clear_tree(&mut self) {
        self.tree_loads.abandon();
        self.tree.clear();
    }

    /// Rilegge l'albero mantenendo espanse le cartelle che lo sono.
    pub(super) fn refresh_tree(&mut self) {
        if self.tree.root.as_os_str().is_empty() {
            self.tree.clear();
            self.tree.error = Some("nessuna cartella".into());
            return;
        }
        self.tree_want(|j| j.refresh = true);
    }

    /// Rilegge l'albero e poi apre le cartelle `dirs`, se ci sono.
    pub(super) fn refresh_tree_opening<'a>(&mut self, dirs: impl IntoIterator<Item = &'a Path>) {
        self.tree_want(|j| {
            j.refresh = true;
            dirs.into_iter().for_each(|d| j.open(d));
        });
    }

    /// Espande la cartella `path` se è una riga chiusa dell'albero.
    pub(super) fn expand_in_tree(&mut self, path: &Path) {
        if self.tree.mark_expanded(path) {
            self.tree_loads.reopen(path);
            self.tree_want(|j| j.dirs.push(path.to_path_buf()));
        }
    }

    /// Click su una riga: apre o chiude una cartella. Restituisce il file se la riga è un file.
    pub(super) fn activate_row(&mut self, i: usize) -> Option<PathBuf> {
        match self.tree.press(i)? {
            Press::File(p) => return Some(p),
            Press::Opened(p) => {
                self.tree_loads.reopen(&p);
                self.tree_want(|j| j.dirs.push(p));
            }
            Press::Closed(p) => self.tree_loads.close(&p),
        }
        None
    }

    pub(super) fn expand_all_tree(&mut self) {
        if !self.tree.root.as_os_str().is_empty() {
            self.tree_want(|j| j.all = true);
        }
    }

    pub(super) fn collapse_all_tree(&mut self) {
        self.tree_loads.close_all();
        self.tree.collapse_all();
    }

    /// Rende visibile `p` nell'albero (espande le cartelle antenate), lo seleziona e lo porta
    /// in vista.
    pub(super) fn reveal_in_tree(&mut self, p: &Path) {
        let Some(dirs) = self.tree.ancestors_of(p) else { return };
        self.tree_loads.forget_after();
        if self.tree.row_of(p).is_some() {
            self.show_row(p);
            return;
        }
        self.tree_want(|j| {
            dirs.iter().for_each(|d| j.open(d));
            j.after.push(After::Reveal(p.to_path_buf()));
        });
    }

    /// Seleziona la riga di `p`, se c'è, e la porta in vista.
    fn show_row(&mut self, p: &Path) {
        let Some(row) = self.tree.row_of(p) else { return };
        self.tree.select_only(row);
        let rows = self.visible_rows();
        if row < self.tree.scroll || row >= self.tree.scroll + rows {
            self.tree.scroll = row.saturating_sub(rows / 2);
        }
        self.tree.scroll_by(0, rows);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup(tag: &str) -> (PathBuf, Explorer) {
        let dir = std::env::temp_dir().join(format!("spritzer-tree-load-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("d").join("e")).unwrap();
        std::fs::write(dir.join("d").join("e").join("f.txt"), "x").unwrap();
        std::fs::write(dir.join("a.txt"), "x").unwrap();
        let mut ex = Explorer::new(true, 0.45, crate::entity::theme::by_name("Dracula"));
        ex.cols.tree_w = 300.0;
        ex.cols.tree_top = 100.0;
        ex.cols.bottom = 600.0;
        ex.sync(&dir.to_string_lossy());
        ex.tree_loads.hold = true;
        (dir, ex)
    }

    fn names(ex: &Explorer) -> Vec<&str> {
        ex.tree.entries.iter().map(|e| e.name.as_str()).collect()
    }

    #[test]
    fn click_opens_at_once_and_children_come_later() {
        let (dir, mut ex) = setup("click");
        assert_eq!(names(&ex), ["d", "a.txt"]);
        assert_eq!(ex.activate_row(0), None);
        assert!(ex.tree.entries[0].expanded && ex.tree.entries.len() == 2);
        ex.wait_tree();
        assert_eq!(names(&ex), ["d", "e", "a.txt"]);
        // Aperta e richiusa prima che la lettura arrivi: resta chiusa.
        ex.activate_row(1);
        ex.activate_row(1);
        ex.wait_tree();
        assert_eq!(names(&ex), ["d", "e", "a.txt"]);
        assert!(!ex.tree.entries[1].expanded);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn requests_during_a_read_merge_into_one() {
        let (dir, mut ex) = setup("merge");
        let before = ex.tree_loads.next;
        for _ in 0..50 {
            ex.refresh_tree();
        }
        ex.activate_row(0);
        ex.wait_tree();
        assert_eq!(ex.tree_loads.next - before, 2, "quella in corso e una sola per tutte le altre");
        assert_eq!(names(&ex), ["d", "e", "a.txt"]);
        assert!(!ex.on_tree_loads(), "nessun esito rimasto");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn root_change_discards_the_read_in_progress() {
        let (dir, mut ex) = setup("root");
        ex.expand_all_tree();
        let old = ex.tree_loads.running.as_ref().unwrap().id;
        ex.set_tree_root(&dir.join("d"));
        // L'esito della radice di prima arriva comunque: si scarta.
        let late = Listing { root: dir.clone(), ..Default::default() };
        finish(&ex.tree_loads.shared, old, late, &Waker::default());
        ex.wait_tree();
        assert_eq!(names(&ex), ["e"]);
        // Nessun workspace: albero vuoto anche se una lettura era partita.
        ex.refresh_tree();
        ex.sync("");
        ex.wait_tree();
        assert!(ex.tree.entries.is_empty() && !ex.on_tree_loads());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn collapse_all_wins_over_a_running_expand_all() {
        let (dir, mut ex) = setup("collapse");
        ex.expand_all_tree();
        ex.collapse_all_tree();
        ex.wait_tree();
        assert_eq!(names(&ex), ["d", "a.txt"]);
        ex.expand_all_tree();
        ex.wait_tree();
        assert_eq!(names(&ex), ["d", "e", "f.txt", "a.txt"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn reveal_selects_when_rows_arrive_unless_the_user_picked_another() {
        let (dir, mut ex) = setup("reveal");
        let f = dir.join("d").join("e").join("f.txt");
        ex.reveal_in_tree(&f);
        assert!(ex.tree.selection().is_empty());
        ex.wait_tree();
        assert_eq!(ex.tree.selection(), vec![f.clone()]);
        ex.collapse_all_tree();
        ex.reveal_in_tree(&f);
        let l = ex.list_rect();
        assert!(ex.click(l.x + 20.0, l.y + super::super::row_h() * 1.5));
        ex.wait_tree();
        assert_eq!(names(&ex), ["d", "e", "f.txt", "a.txt"]);
        assert_eq!(ex.tree.selection(), vec![dir.join("a.txt")], "vale la scelta fatta nel frattempo");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn inline_create_row_follows_its_folder() {
        let (dir, mut ex) = setup("create");
        ex.begin_create(&super::super::ContextTarget::Row { path: dir.join("a.txt"), dir: false }, false);
        assert_eq!(ex.creating.as_ref().unwrap().after, Some(1));
        std::fs::create_dir(dir.join("b")).unwrap();
        ex.refresh_tree();
        ex.wait_tree();
        assert_eq!(names(&ex), ["b", "d", "a.txt"]);
        assert_eq!(ex.creating.as_ref().unwrap().after, Some(2));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
