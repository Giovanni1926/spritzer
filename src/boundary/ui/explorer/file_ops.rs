//! Copia, taglia, incolla e trascinamento di file nell'albero dell'explorer, più i file
//! rilasciati da Windows. Le regole sui nomi e sulle destinazioni sono in `entity::file_ops`;
//! tutto quello che tocca il disco (copia, spostamento, eliminazione, annulla e ripeti, e anche
//! guardare cosa c'è nella destinazione) gira su un thread (`boundary::system::file_ops`) e a fine
//! lavoro `App` chiama [`Explorer::on_files_done`].

use super::tree_load::After;
use super::*;
use crate::boundary::platform::clipboard;
use crate::boundary::system::file_ops as job;
use crate::entity::file_ops::{self as rules, Item, Verdict};
use std::collections::VecDeque;

/// Pixel di movimento oltre i quali una pressione su una riga diventa un trascinamento.
const DRAG_THRESHOLD: f32 = 5.0;

/// Cambio di selezione rimandato al rilascio di una pressione su una voce selezionata (se non è
/// diventata un trascinamento).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Pending {
    /// Click semplice: resta selezionata solo la voce, che si apre come con un click normale.
    SelectOnly,
    /// Ctrl+click: la voce esce dalla selezione.
    Toggle,
}

/// Trascinamento di una riga dell'albero.
pub(super) struct RowDrag {
    /// Riga premuta.
    pub path: PathBuf,
    /// Voci trascinate, fissate all'inizio del trascinamento: tutta la selezione se la riga
    /// premuta ne fa parte, altrimenti la sola riga (che diventa la selezione).
    pub paths: Vec<PathBuf>,
    pub pending: Option<Pending>,
    /// Era una cartella chiusa/aperta dal click (da ripristinare se si trascina).
    pub toggled: bool,
    pub x0: f32,
    pub y0: f32,
    pub active: bool,
    /// File da aprire al rilascio, se non è diventato un trascinamento.
    pub open: Option<PathBuf>,
    /// Cartella di destinazione sotto il mouse (se il rilascio vi sposterebbe qualcosa).
    pub target: Option<PathBuf>,
}

/// Operazioni al lavoro su un thread di cui l'albero deve tenere conto.
#[derive(Default)]
pub(super) struct Ops {
    /// Eliminazioni e annullamenti in corso: finché ce ne sono, `Ctrl+Z` e `Ctrl+Y` aspettano,
    /// perché le pile di annulla e ripeti si aggiornano a lavoro finito.
    busy: usize,
    /// Annulla (`false`) e ripeti (`true`) chiesti e non ancora partiti.
    wanted: VecDeque<bool>,
    deletes: Vec<Deleting>,
    next_id: u64,
    /// Operazioni registrate finora, e quante erano all'avvio dell'annulla in corso: se nel
    /// frattempo ne è finita un'altra, quello che si annulla non si può più rifare.
    recorded: u64,
    recorded_at_start: u64,
    /// Nei test: i lavori si mettono qui invece di eseguirli subito.
    #[cfg(test)]
    held: Option<Vec<job::Job>>,
}

/// Eliminazione in corso.
struct Deleting {
    id: u64,
    paths: Vec<PathBuf>,
    /// Testi aperti di quei file alla conferma: percorso e passo di modifica.
    edits: Vec<(PathBuf, u64)>,
}

impl Explorer {
    /// File trascinati da Windows e rilasciati sull'explorer nel punto (x, y), nelle stesse
    /// coordinate di [`Explorer::click`]. Restituisce true se il punto è sull'albero dei file
    /// (il drop è stato preso in carico), false altrimenti.
    pub fn drop_files(&mut self, paths: &[PathBuf], x: f32, y: f32) -> bool {
        // Voci uscite da quest'albero e tornate: nella loro stessa cartella non si duplicano.
        let own = self.dragged_out.take().filter(|p| paths == p.as_slice());
        if !self.visible || !self.list_rect().contains(x, y) {
            return false;
        }
        let dest = self.dir_at(x, y);
        if own.is_some_and(|ps| ps.iter().all(|p| p.parent().is_some_and(|d| rules::same_path(d, &dest)))) {
            return true;
        }
        self.transfer(paths, &dest, false);
        true
    }

    /// Cartella che riceve un rilascio nel punto: la cartella della riga (o la cartella che
    /// contiene il file), la radice nel vuoto.
    fn dir_at(&self, x: f32, y: f32) -> PathBuf {
        match self.row_at(x, y) {
            Some(i) => self.dir_of_entry(i),
            None => self.tree.root.clone(),
        }
    }

    fn dir_of_entry(&self, i: usize) -> PathBuf {
        let e = &self.tree.entries[i];
        if e.dir {
            e.path.clone()
        } else {
            e.path.parent().map_or_else(|| self.tree.root.clone(), Path::to_path_buf)
        }
    }

    /// Cartella di destinazione di un incolla per il target del menu o per la riga selezionata.
    fn paste_dir(&self, target: Option<(&Path, bool)>) -> PathBuf {
        match target {
            Some((p, true)) => p.to_path_buf(),
            Some((p, false)) => p.parent().map_or_else(|| self.tree.root.clone(), Path::to_path_buf),
            None => self.tree.root.clone(),
        }
    }

    // ---------- appunti ----------

    /// Mette negli appunti `paths` (copiati o tagliati), in formato file di Windows.
    pub(super) fn copy_to_clipboard(&mut self, paths: &[PathBuf], cut: bool) {
        if paths.is_empty() {
            return;
        }
        if !clipboard::set_files(paths, cut) {
            message(self.win, self.theme, "Appunti non disponibili.", MessageKind::Warning);
        }
    }

    /// Incolla i file degli appunti in `dir`.
    pub(super) fn paste_into(&mut self, dir: &Path) {
        let Some((paths, cut)) = clipboard::get_files() else { return };
        self.launch(job::Job::Plan { srcs: paths, dest: dir.to_path_buf(), mv: cut, cut });
    }

    /// Tasti dell'albero con la tastiera sull'albero: Ctrl+C / Ctrl+X (tutta la selezione),
    /// Ctrl+V, Ctrl+A (seleziona tutto), Esc (svuota la selezione), Canc (elimina la selezione).
    /// `None` = non è per l'albero.
    pub(super) fn tree_shortcut(&mut self, vk: u16) -> Option<bool> {
        if !self.tree_focus || !self.visible || self.creating.is_some() || self.renaming.is_some() || mods().alt {
            return None;
        }
        if !mods().ctrl {
            // Esc svuota la selezione; senza selezione il tasto prosegue come prima.
            if vk == 0x1B && !mods().shift && (self.tree.selection_len() > 0 || self.tree.active().is_some()) {
                self.tree_loads.forget_after();
                self.tree.clear_selection();
                return Some(true);
            }
            if vk == 0x2E && self.tree.selection_len() > 0 {
                let paths = rules::top_level(&self.tree.selection());
                self.delete_entries(&paths);
                return Some(true);
            }
            return None;
        }
        match vk {
            0x41 if !mods().shift => {
                self.tree_loads.forget_after();
                self.tree.select_all();
                Some(true)
            }
            0x5A if mods().shift => {
                self.redo_file_op();
                Some(true)
            }
            0x5A => {
                self.undo_file_op();
                Some(true)
            }
            0x59 if !mods().shift => {
                self.redo_file_op();
                Some(true)
            }
            0x43 | 0x58 => {
                let paths = rules::top_level(&self.tree.selection());
                if paths.is_empty() {
                    return None;
                }
                self.copy_to_clipboard(&paths, vk == 0x58);
                Some(true)
            }
            0x56 => {
                if !clipboard::has_files() {
                    return None;
                }
                let sel = self.tree.active().map(Path::to_path_buf).map(|p| {
                    let d = self.tree.entries.iter().find(|e| e.path == p).map_or_else(|| p.is_dir(), |e| e.dir);
                    (p, d)
                });
                let dir = self.paste_dir(sel.as_ref().map(|(p, d)| (p.as_path(), *d)));
                self.paste_into(&dir);
                Some(true)
            }
            _ => None,
        }
    }

    /// Voci «Copia», «Taglia», «Incolla» e «Copia come percorso» del menu contestuale.
    pub(super) fn clipboard_menu_action(&mut self, target: &ContextTarget, id: u32) {
        match (id, target) {
            (7 | 8, ContextTarget::Row { path, .. }) => {
                // Su una riga selezionata: tutta la selezione; altrimenti la riga, che si seleziona.
                let paths = rules::acting_on(&self.tree.selection(), path);
                if !self.tree.is_selected(path) {
                    self.tree.select_path(path);
                }
                self.copy_to_clipboard(&paths, id == 8);
            }
            (10, ContextTarget::Row { path, .. }) => {
                let paths = rules::acting_on(&self.tree.selection(), path);
                if !self.tree.is_selected(path) {
                    self.tree.select_path(path);
                }
                if !clipboard::set_text(&rules::paths_text(&paths)) {
                    message(self.win, self.theme, "Appunti non disponibili.", MessageKind::Warning);
                }
            }
            (9, t) => {
                let dir = match t {
                    ContextTarget::Root => self.paste_dir(None),
                    ContextTarget::Row { path, dir } => self.paste_dir(Some((path, *dir))),
                };
                self.paste_into(&dir);
            }
            _ => {}
        }
    }

    // ---------- trascinamento interno ----------

    /// Pressione su una riga: da qui un movimento oltre la soglia avvia il trascinamento.
    pub(super) fn begin_row_drag(&mut self, row: usize, toggled: bool, open: Option<PathBuf>, x: f32, y: f32) {
        let e = &self.tree.entries[row];
        self.row_drag = Some(RowDrag { path: e.path.clone(), paths: Vec::new(), pending: None, toggled, x0: x, y0: y, active: false, open, target: None });
        self.drag = Drag::Row;
        self.capture();
    }

    pub(super) fn set_row_drag_pending(&mut self, p: Pending) {
        if let Some(d) = &mut self.row_drag {
            d.pending = Some(p);
        }
    }

    /// Movimento col tasto premuto su una riga. `Some(false)` = ridisegnare.
    pub(super) fn row_drag_move(&mut self, x: f32, y: f32) -> Option<bool> {
        let (x0, y0, active) = self.row_drag.as_ref().map(|d| (d.x0, d.y0, d.active))?;
        if !active {
            if (x - x0).abs().max((y - y0).abs()) < DRAG_THRESHOLD {
                return None;
            }
            // Il click che ha aperto/chiuso la cartella non vale: era l'inizio del trascinamento.
            // La riga si cerca per percorso: una lettura arrivata intanto può averla spostata.
            let toggled = self.row_drag.as_ref().filter(|d| d.toggled).map(|d| d.path.clone());
            if let Some(row) = toggled.and_then(|p| self.tree.row_of(&p)) {
                self.activate_row(row);
            }
            // Si trascina tutta la selezione se la riga ne fa parte, altrimenti la sola riga.
            let path = self.row_drag.as_ref().map(|d| d.path.clone())?;
            let paths = if self.tree.is_selected(&path) {
                rules::top_level(&self.tree.selection())
            } else {
                self.tree.select_path(&path);
                vec![path]
            };
            if let Some(d) = &mut self.row_drag {
                d.active = true;
                d.pending = None;
                d.paths = paths;
            }
        }
        let l = self.list_rect();
        let target = l.contains(x, y).then(|| self.dir_at(x, y));
        let mv = !mods().ctrl;
        let srcs = self.row_drag.as_ref()?.paths.clone();
        let target = target.filter(|t| rules::drop_verdict(&srcs, t, mv) == Verdict::Ok);
        if let Some(d) = &mut self.row_drag {
            d.target = target;
        }
        // Scorrimento automatico ai bordi dell'albero (non mentre si va verso un terminale).
        let rows = self.visible_rows();
        if x < l.x || x > l.x + l.w {
        } else if y < l.y + row_h() * 0.5 {
            self.tree.scroll_by(-1, rows);
        } else if y > l.y + l.h - row_h() * 0.5 {
            self.tree.scroll_by(1, rows);
        }
        Some(false)
    }

    /// Voci dell'albero che si stanno trascinando, con la posizione del mouse.
    pub fn dragging(&self) -> Option<(&[PathBuf], f32, f32)> {
        let (x, y) = self.hover?;
        self.row_drag.as_ref().filter(|d| d.active).map(|d| (d.paths.as_slice(), x, y))
    }

    /// Interrompe il trascinamento delle voci (Esc, rilascio su un terminale, uscita dalla
    /// finestra) e ne restituisce i percorsi.
    pub fn take_dragged(&mut self) -> Option<Vec<PathBuf>> {
        let d = self.row_drag.take()?;
        // Prima lo stato, poi il rilascio: `ReleaseCapture` fa arrivare subito `CaptureLost`.
        self.drag = Drag::None;
        if let Some(w) = self.win {
            w.release_mouse();
        }
        d.active.then_some(d.paths)
    }

    /// Le voci `paths` continuano il trascinamento fuori dalla finestra ([`Explorer::drop_files`]).
    pub fn set_dragged_out(&mut self, paths: Vec<PathBuf>) {
        self.dragged_out = Some(paths);
    }

    /// Rilascio: sposta (con Ctrl: copia) le voci nella cartella evidenziata; se il mouse non si è
    /// mosso apre il file (o applica il cambio di selezione rimandato). Vero se ha aperto un file.
    pub(super) fn finish_row_drag(&mut self) -> bool {
        let Some(mut d) = self.row_drag.take() else { return false };
        if !d.active && let Some(p) = d.pending {
            let Some(i) = self.tree.entries.iter().position(|e| e.path == d.path) else { return false };
            match p {
                Pending::Toggle => self.tree.toggle_selected(i),
                Pending::SelectOnly => {
                    // Come un click semplice: solo questa voce, la cartella si apre/chiude.
                    self.tree.select_only(i);
                    d.open = self.activate_row(i);
                    let rows = self.visible_rows();
                    self.tree.scroll_by(0, rows);
                }
            }
        }
        if !d.active {
            if let Some(p) = &d.open {
                self.open(p);
            }
            return d.open.is_some();
        }
        if let Some(t) = d.target {
            let mv = !mods().ctrl;
            self.transfer(&d.paths, &t, mv);
        }
        false
    }

    // ---------- esecuzione ----------

    /// Copia (`mv` = false) o sposta `srcs` in `dest`: prima un thread guarda cosa c'è sul disco,
    /// poi si chiede dei nomi in conflitto ([`Explorer::apply_plan`]), poi si esegue.
    pub(super) fn transfer(&mut self, srcs: &[PathBuf], dest: &Path, mv: bool) {
        self.launch(job::Job::Plan { srcs: srcs.to_vec(), dest: dest.to_path_buf(), mv, cut: false });
    }

    /// Esegue un lavoro su un thread; l'esito torna a [`Explorer::on_files_done`].
    fn launch(&mut self, j: job::Job) {
        #[cfg(test)]
        if let Some(held) = &mut self.ops.held {
            held.push(j);
            return;
        }
        match self.win {
            Some(w) => job::spawn(j, w.waker()),
            // Senza finestra (test) non c'è chi svegliare: esecuzione immediata.
            None => self.apply_outcome(job::execute(j)),
        }
    }

    /// Lavori finiti sul thread: aggiorna albero, documenti aperti ed eventuali errori. Vero se
    /// ce n'erano.
    pub fn on_files_done(&mut self) -> bool {
        let done = job::take_done();
        let any = !done.is_empty();
        for o in done {
            self.apply_outcome(o);
        }
        any
    }

    fn apply_outcome(&mut self, o: job::Outcome) {
        match o {
            job::Outcome::Planned(p) => self.apply_plan(p),
            job::Outcome::Transferred { done, cut } => self.apply_done(done, cut),
            job::Outcome::Deleted(d) => self.apply_deleted(d),
            job::Outcome::History { redo, entry, done } => self.apply_history(redo, entry, done),
            job::Outcome::Missing(paths) => self.apply_missing(&paths),
        }
    }

    /// Copia o spostamento pianificato: nomi in conflitto risolti con la conferma dell'utente,
    /// poi parte il lavoro.
    fn apply_plan(&mut self, plan: job::Plan) {
        let mut items = Vec::new();
        for e in plan.entries {
            let mut target = e.target;
            let mut overwrite = false;
            if let Some(both) = e.both {
                let q = crate::entity::i18n::fill(
                    "In questa cartella esiste già «{}».\n\nSì = sovrascrivi\nNo = mantieni entrambi\nAnnulla = salta",
                    &[&e.name],
                );
                match message(self.win, self.theme, &q, MessageKind::YesNoCancel) {
                    Answer::Yes => overwrite = true,
                    Answer::No => target = both,
                    _ => continue,
                }
            }
            // I file aperti (in qualunque tab) che stanno per cambiare percorso salvano (o
            // scartano) prima.
            if plan.mv {
                let keys = self.keys_inside(&e.src);
                if !keys.is_empty() && !self.confirm_keys(&keys) {
                    continue;
                }
            }
            items.push(Item { src: e.src, target, mv: plan.mv, overwrite });
        }
        if !items.is_empty() {
            self.launch(job::Job::Transfer { items, cut: plan.cut });
        } else if plan.forbidden {
            message(self.win, self.theme, "Non si può spostare o copiare una cartella dentro sé stessa.", MessageKind::Warning);
        }
    }

    fn apply_done(&mut self, d: job::Done, cut: bool) {
        if !d.steps.is_empty() {
            let count = d.moved.len() + d.copied.len();
            let kind = if d.moved.is_empty() { rules::OpKind::Copy } else { rules::OpKind::Move };
            let name = d
                .moved
                .first()
                .or_else(|| d.copied.first())
                .and_then(|(from, _)| from.file_name())
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            self.record_history(rules::UndoEntry::new(kind, name, count, d.steps));
        }
        // Le voci selezionate spostate restano selezionate (dopo aver espanso la destinazione).
        let mut follow = Vec::new();
        for (from, to) in &d.moved {
            self.rebase_docs(from, to);
            let active = self.tree.active() == Some(from.as_path());
            if active || self.tree.is_selected(from) {
                follow.push(After::Select { path: to.clone(), active });
            }
        }
        self.tree_want(|j| {
            j.refresh = true;
            d.dests.iter().for_each(|dir| j.open(dir));
            j.after.extend(follow);
        });
        // Solo se negli appunti c'è ancora un «Taglia»: intanto si può aver copiato altro.
        if d.any_move && cut && clipboard::get_files().is_some_and(|(_, cut)| cut) {
            clipboard::clear();
        }
        self.op_errors(&d.errors);
    }

    fn op_errors(&mut self, errors: &[String]) {
        if !errors.is_empty() {
            let text = crate::entity::i18n::fill("Operazione non riuscita:\n{}", &[&errors.join("\n")]);
            message(self.win, self.theme, &text, MessageKind::Warning);
        }
    }

    // ---------- eliminazione ----------

    /// La voce `path` (o una cartella che la contiene) si sta eliminando.
    pub(super) fn is_deleting(&self, path: &Path) -> bool {
        self.ops.deletes.iter().any(|d| d.paths.iter().any(|p| rules::is_inside(path, p)))
    }

    /// Elimina dal disco `paths`, già confermati, su un thread: fino ad allora le righe restano,
    /// spente. Le voci vanno nei backup temporanei della sessione, così Ctrl+Z può rimetterle a
    /// posto.
    pub(super) fn remove_entries(&mut self, paths: &[PathBuf]) {
        let mut edits = Vec::new();
        self.each_disk_editor_mut(|e| {
            if paths.iter().any(|p| rules::is_inside(&e.path, p)) {
                edits.push((e.path.clone(), e.buf.edit_id()));
            }
        });
        self.ops.next_id += 1;
        let id = self.ops.next_id;
        self.ops.deletes.push(Deleting { id, paths: paths.to_vec(), edits });
        self.ops.busy += 1;
        self.launch(job::Job::Delete { id, paths: paths.to_vec() });
    }

    /// Eliminazione finita: chiude le tab dei file eliminati; gli errori arrivano in un solo
    /// avviso, le voci riuscite restano eliminate.
    fn apply_deleted(&mut self, d: job::Deleted) {
        let Some(i) = self.ops.deletes.iter().position(|x| x.id == d.id) else { return };
        let edits = self.ops.deletes.remove(i).edits;
        self.ops.busy -= 1;
        let paths: Vec<PathBuf> = d.done.iter().map(|(p, _)| p.clone()).collect();
        if let Some(first) = paths.first() {
            let name = first.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let steps = d.done.into_iter().map(|(from, to)| rules::Step::Move { from, to }).collect();
            self.record_history(rules::UndoEntry::new(rules::OpKind::Delete, name, paths.len(), steps));
            self.tree.remove_rows(&paths);
            self.refresh_tree();
        }
        // Un testo modificato dopo la conferma resta aperto: è l'unica copia di quelle modifiche.
        let mut fresh = Vec::new();
        self.each_disk_editor_mut(|e| {
            if e.modified() && !edits.contains(&(e.path.clone(), e.buf.edit_id())) {
                fresh.push(TabKey::file(&e.path));
            }
        });
        let mut gone: Vec<TabKey> = paths.iter().flat_map(|p| self.keys_inside(p)).collect();
        gone.retain(|k| !fresh.contains(k));
        self.close_gone(&gone);
        if !d.errors.is_empty() {
            message(self.win, self.theme, &d.errors.join("\n"), MessageKind::Warning);
        }
        self.next_history();
    }

    /// Chiude le tab `keys` di file spariti.
    fn close_gone(&mut self, keys: &[TabKey]) {
        if keys.is_empty() {
            return;
        }
        self.remove_keys(keys);
        if !self.editor_open() {
            self.blur();
        }
        // Un trascinamento iniziato intanto nell'albero non c'entra con i documenti.
        if self.drag != Drag::Row {
            self.drag = Drag::None;
        }
    }

    /// Fra le tab ricordate appena riaperte, chiude quelle dei file che non esistono più (lo
    /// controlla un thread).
    pub(super) fn close_missing(&mut self, paths: Vec<PathBuf>) {
        if !paths.is_empty() {
            self.launch(job::Job::Missing { paths });
        }
    }

    fn apply_missing(&mut self, paths: &[PathBuf]) {
        // Un testo aperto non si tocca: può avere modifiche non salvate.
        let mut texts = Vec::new();
        self.each_disk_editor_mut(|e| texts.push(TabKey::file(&e.path)));
        let gone: Vec<TabKey> = self.all_keys().into_iter().filter(|k| paths.contains(&k.path) && !texts.contains(k)).collect();
        self.close_gone(&gone);
    }

    // ---------- annulla / rifai ----------

    /// Registra un'operazione completata da poter annullare (e azzera quelle rifacibili).
    pub(super) fn record_history(&mut self, entry: rules::UndoEntry) {
        self.undo_stack.push(entry);
        self.redo_stack.clear();
        self.ops.recorded += 1;
    }

    /// Messaggio per la barra di stato dell'App, da leggere dopo il tasto.
    pub fn take_status(&mut self) -> Option<String> {
        self.status.take()
    }

    /// Annulla l'ultima operazione sui file dell'albero (Ctrl+Z).
    fn undo_file_op(&mut self) {
        self.ops.wanted.push_back(false);
        self.next_history();
    }

    /// Rifà l'ultima operazione annullata (Ctrl+Y o Ctrl+Maiusc+Z).
    fn redo_file_op(&mut self) {
        self.ops.wanted.push_back(true);
        self.next_history();
    }

    /// Avvia il prossimo annulla o ripeti chiesto, quando non c'è altro in corso: così premuti in
    /// fretta agiscono in ordine, ognuno su quello che ha lasciato il precedente.
    fn next_history(&mut self) {
        while self.ops.busy == 0 {
            let Some(redo) = self.ops.wanted.pop_front() else { return };
            let stack = if redo { &mut self.redo_stack } else { &mut self.undo_stack };
            let Some(entry) = stack.pop() else { continue };
            self.ops.busy += 1;
            self.ops.recorded_at_start = self.ops.recorded;
            self.launch(job::Job::History { redo, entry });
        }
    }

    /// Annullamento o rifacimento finito: aggiorna pile, albero e documenti.
    fn apply_history(&mut self, redo: bool, entry: rules::UndoEntry, d: job::Replayed) {
        self.ops.busy -= 1;
        for (from, to) in &d.moved {
            self.rebase_docs(from, to);
        }
        let keys: Vec<TabKey> = d.removed.iter().flat_map(|p| self.keys_inside(p)).collect();
        if !keys.is_empty() {
            self.remove_keys(&keys);
        }
        self.tree.remove_rows(&d.removed);
        let shown = d.moved.iter().map(|(_, to)| to).chain(&d.added).filter_map(|p| p.parent());
        self.refresh_tree_opening(shown.chain(d.added.iter().map(PathBuf::as_path)));
        if d.errors.is_empty() {
            self.status = Some(history_message(redo, &entry));
            if redo {
                self.undo_stack.push(entry);
            } else if self.ops.recorded == self.ops.recorded_at_start {
                self.redo_stack.push(entry);
            }
        }
        self.op_errors(&d.errors);
        self.next_history();
    }
}

/// Messaggio in barra di stato per un'operazione annullata o rifatta.
fn history_message(redo: bool, e: &rules::UndoEntry) -> String {
    use crate::entity::i18n::{fill, tr};
    let verb = match e.kind {
        rules::OpKind::Copy => tr("copia"),
        rules::OpKind::Move => tr("spostamento"),
        rules::OpKind::Delete => tr("eliminazione"),
    };
    let what = if e.count == 1 {
        fill("{} di «{}»", &[verb, &e.name])
    } else {
        fill("{} di {} elementi", &[verb, &e.count.to_string()])
    };
    if redo { fill("Rifatto: {}", &[&what]) } else { fill("Annullato: {}", &[&what]) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup(tag: &str) -> (PathBuf, Explorer) {
        let dir = std::env::temp_dir().join(format!("spritzer-fo-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("d")).unwrap();
        std::fs::write(dir.join("a.txt"), "a").unwrap();
        let mut ex = Explorer::new(true, 0.45, crate::entity::theme::by_name("Dracula"));
        ex.tree.set_root(&dir);
        ex.visible = true;
        ex.cols.tree_w = 300.0;
        ex.cols.top = 0.0;
        ex.cols.tree_top = 100.0;
        ex.cols.bottom = 600.0;
        (dir, ex)
    }

    #[test]
    fn drop_copies_into_row_folder_and_root() {
        let (dir, mut ex) = setup("drop");
        let ext = std::env::temp_dir().join(format!("spritzer-fo-ext-{}.txt", std::process::id()));
        std::fs::write(&ext, "x").unwrap();
        // Prima riga: la cartella «d» (le cartelle vengono prima dei file).
        let l = ex.list_rect();
        assert!(ex.drop_files(&[ext.clone()], l.x + 20.0, l.y + 5.0));
        assert!(dir.join("d").join(ext.file_name().unwrap()).is_file());
        // Fuori dall'albero: non preso in carico.
        assert!(!ex.drop_files(&[ext.clone()], 5000.0, 5.0));
        // Nel vuoto: radice.
        assert!(ex.drop_files(&[ext.clone()], l.x + 20.0, l.y + l.h - 5.0));
        assert!(dir.join(ext.file_name().unwrap()).is_file());
        let _ = std::fs::remove_file(&ext);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn same_folder_copy_gets_copia_name_and_forbidden_is_skipped() {
        let (dir, mut ex) = setup("copia");
        ex.transfer(&[dir.join("a.txt")], &dir, false);
        ex.transfer(&[dir.join("a.txt")], &dir, false);
        assert!(dir.join("a - copia.txt").is_file());
        assert!(dir.join("a - copia (2).txt").is_file());
        // Spostare nella cartella in cui già si trova: nessuna operazione.
        ex.transfer(&[dir.join("a.txt")], &dir, true);
        assert!(dir.join("a.txt").is_file());
        // Cartella dentro sé stessa: vietato (senza finestra il messaggio è un no-op).
        std::fs::create_dir_all(dir.join("d/sub")).unwrap();
        ex.transfer(&[dir.join("d")], &dir.join("d/sub"), true);
        assert!(dir.join("d/sub").is_dir() && !dir.join("d/sub/d").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn move_follows_open_paths_and_drag_threshold() {
        let (dir, mut ex) = setup("move");
        ex.transfer(&[dir.join("a.txt")], &dir.join("d"), true);
        assert!(!dir.join("a.txt").exists() && dir.join("d/a.txt").is_file());
        // Trascinamento: sotto la soglia non parte.
        let l = ex.list_rect();
        ex.begin_row_drag(0, false, None, l.x + 10.0, l.y + 5.0);
        assert_eq!(ex.row_drag_move(l.x + 11.0, l.y + 6.0), None);
        assert!(!ex.row_drag.as_ref().unwrap().active);
        ex.row_drag = None;
        ex.drag = Drag::None;
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn file_opens_on_release_unless_dragged() {
        let (dir, mut ex) = setup("apri");
        let l = ex.list_rect();
        // Seconda riga: «a.txt» (la prima è la cartella «d»).
        let (x, y) = (l.x + 20.0, l.y + row_h() * 1.5);
        assert!(ex.click(x, y));
        ex.mouse_move(x + 40.0, y);
        assert_eq!(ex.dragging().map(|(p, ..)| p.to_vec()), Some(vec![dir.join("a.txt")]));
        // Preso da un terminale: l'editor non si apre e l'albero non sposta nulla.
        assert_eq!(ex.take_dragged(), Some(vec![dir.join("a.txt")]));
        assert_eq!(ex.mouse_up(), None);
        assert!(ex.document_path().is_none() && dir.join("a.txt").is_file());
        // Uscito dalla finestra e tornato nella sua cartella: nessun doppione.
        ex.set_dragged_out(vec![dir.join("a.txt")]);
        assert!(ex.drop_files(&[dir.join("a.txt")], l.x + 20.0, l.y + l.h - 5.0));
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 2);
        // Click senza muovere il mouse: si apre al rilascio.
        assert!(ex.click(x, y));
        assert!(ex.document_path().is_none());
        assert_eq!(ex.mouse_up(), Some(true));
        assert!(ex.document_path().is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Click semplice: la selezione diventa la sola voce cliccata; Esc la svuota (poi il tasto
    /// non è più dell'albero); click nel vuoto la svuota.
    #[test]
    fn plain_click_selects_one_and_esc_clears() {
        let (dir, mut ex) = setup("sel");
        let l = ex.list_rect();
        ex.tree.select_all();
        assert_eq!(ex.tree.selection_len(), 2);
        let (x, y) = (l.x + 20.0, l.y + row_h() * 1.5);
        assert!(ex.click(x, y));
        ex.mouse_up();
        assert_eq!(ex.tree.selection(), vec![dir.join("a.txt")]);
        assert_eq!(ex.tree_shortcut(0x1B), Some(true));
        assert!(ex.tree.selection().is_empty());
        assert_eq!(ex.tree_shortcut(0x1B), None);
        // Riga in linea aperta: la selezione è sospesa, Esc non è dell'albero.
        ex.tree.select_all();
        ex.begin_create(&ContextTarget::Root, false);
        assert_eq!(ex.tree_shortcut(0x1B), None);
        ex.creating = None;
        // Click nel vuoto dell'albero: nessuna selezione.
        assert!(ex.click(l.x + 20.0, l.y + l.h - 5.0));
        assert!(ex.tree.selection().is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Eliminazione di più voci (dopo la conferma): cartella con il contenuto e file; la tab del
    /// file eliminato si chiude, le voci eliminate escono dalla selezione.
    #[test]
    fn remove_entries_deletes_selection_and_closes_tabs() {
        let (dir, mut ex) = setup("del");
        std::fs::write(dir.join("d").join("in.txt"), "x").unwrap();
        std::fs::write(dir.join("b.txt"), "b").unwrap();
        ex.tree.refresh();
        ex.open(&dir.join("b.txt"));
        assert!(ex.document_path().is_some());
        ex.tree.expand_path(&dir.join("d"));
        // Righe: d, in.txt, a.txt, b.txt; tutte selezionate tranne a.txt.
        ex.tree.select_all();
        ex.tree.toggle_selected(2);
        let paths = rules::top_level(&ex.tree.selection());
        assert_eq!(paths, vec![dir.join("d"), dir.join("b.txt")], "in.txt va con la sua cartella");
        assert_eq!(rules::delete_question(&paths, Path::is_dir).unwrap(), "Eliminare definitivamente 2 elementi?\nLe cartelle si eliminano con tutto quello che contengono.");
        ex.remove_entries(&paths);
        assert!(!dir.join("d").exists() && !dir.join("b.txt").exists() && dir.join("a.txt").is_file());
        assert!(ex.document_path().is_none(), "l'editor del file eliminato si chiude");
        assert!(ex.tree.selection().is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Trascinamento di una voce selezionata: si spostano tutti i selezionati; un click senza
    /// trascinare su una voce della selezione lascia selezionata solo quella.
    #[test]
    fn dragging_selected_row_moves_whole_selection() {
        let (dir, mut ex) = setup("multidrag");
        std::fs::write(dir.join("b.txt"), "b").unwrap();
        std::fs::write(dir.join("c.txt"), "c").unwrap();
        ex.tree.refresh();
        ex.open(&dir.join("b.txt"));
        // Righe: d, a.txt, b.txt, c.txt.
        let l = ex.list_rect();
        let row_y = |r: usize| l.y + row_h() * (r as f32 + 0.5);
        ex.tree.select_only(1);
        ex.tree.toggle_selected(2);
        // Click senza trascinare su a.txt: al rilascio resta solo a.txt (e si apre).
        assert!(ex.click(l.x + 20.0, row_y(1)));
        assert_eq!(ex.tree.selection_len(), 2, "fino al rilascio la selezione non cambia");
        assert_eq!(ex.mouse_up(), Some(true));
        assert_eq!(ex.tree.selection(), vec![dir.join("a.txt")]);
        // Trascinamento di b.txt (selezionata con a.txt) sulla cartella d: si spostano entrambe.
        ex.tree.toggle_selected(2);
        assert!(ex.click(l.x + 20.0, row_y(2)));
        ex.mouse_move(l.x + 20.0, row_y(0));
        assert_eq!(ex.dragging().map(|(p, ..)| p.to_vec()), Some(vec![dir.join("a.txt"), dir.join("b.txt")]));
        ex.mouse_up();
        assert!(dir.join("d/a.txt").is_file() && dir.join("d/b.txt").is_file() && dir.join("c.txt").is_file());
        assert!(!dir.join("a.txt").exists() && !dir.join("b.txt").exists());
        assert_eq!(ex.document_path(), Some(dir.join("d").join("a.txt")), "l'editor segue il file spostato");
        let mut sel = ex.tree.selection();
        sel.sort();
        assert_eq!(sel, vec![dir.join("d").join("a.txt"), dir.join("d").join("b.txt")], "restano selezionate dove sono finite");
        // Voce non selezionata: si seleziona e si trascina da sola (in d, dentro la cartella d: nulla).
        let c = ex.tree.entries.iter().position(|e| e.path == dir.join("c.txt")).unwrap();
        let d = ex.tree.entries.iter().position(|e| e.path == dir.join("d")).unwrap();
        assert!(ex.click(l.x + 20.0, row_y(c)));
        ex.mouse_move(l.x + 20.0, row_y(d));
        assert_eq!(ex.dragging().map(|(p, ..)| p.to_vec()), Some(vec![dir.join("c.txt")]));
        assert_eq!(ex.tree.selection(), vec![dir.join("c.txt")]);
        ex.mouse_up();
        assert!(dir.join("d/c.txt").is_file());
        // Una cartella col suo contenuto non va dentro sé stessa: niente destinazione.
        let d = ex.tree.entries.iter().position(|e| e.path == dir.join("d")).unwrap();
        let inner = ex.tree.entries.iter().position(|e| e.path == dir.join("d").join("a.txt")).unwrap();
        ex.tree.select_only(d);
        ex.tree.toggle_selected(inner);
        assert!(ex.click(l.x + 20.0, row_y(d)));
        ex.mouse_move(l.x + 20.0, row_y(inner));
        assert_eq!(ex.dragging().map(|(p, ..)| p.to_vec()), Some(vec![dir.join("d")]), "il figlio va con la cartella");
        assert!(ex.row_drag.as_ref().unwrap().target.is_none());
        ex.mouse_up();
        assert!(dir.join("d").is_dir() && !dir.join("d").join("d").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Il fuoco passa a un terminale da tastiera: l'albero non intercetta piu Ctrl+X.
    #[test]
    fn release_keyboard_stops_tree_shortcuts() {
        let (dir, mut ex) = setup("release");
        ex.tree_focus = true;
        ex.focus = true;
        ex.release_keyboard();
        assert!(!ex.tree_focus && !ex.focus);
        assert_eq!(ex.tree_shortcut(0x58), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Ctrl+Z rimette una cartella eliminata (col contenuto); Ctrl+Y la elimina di nuovo.
    #[test]
    fn undo_and_redo_delete_restore_the_item() {
        let (dir, mut ex) = setup("undo-del");
        std::fs::write(dir.join("d").join("in.txt"), "x").unwrap();
        ex.tree.refresh();
        ex.tree.expand_path(&dir.join("d"));
        ex.remove_entries(&[dir.join("d")]);
        assert!(!dir.join("d").exists());
        ex.undo_file_op();
        assert_eq!(std::fs::read_to_string(dir.join("d").join("in.txt")).unwrap(), "x");
        assert!(ex.tree.entries.iter().any(|e| e.path == dir.join("d")));
        assert!(ex.take_status().unwrap_or_default().starts_with("Annullato: eliminazione"));
        ex.redo_file_op();
        assert!(!dir.join("d").exists());
        assert!(ex.take_status().unwrap_or_default().starts_with("Rifatto: eliminazione"));
        ex.undo_file_op();
        assert!(dir.join("d").join("in.txt").is_file());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Spostamento: annullarlo lo riporta indietro, rifarlo lo sposta di nuovo; la copia si
    /// annulla togliendo la copia e la si rifà ricopiando.
    #[test]
    fn undo_and_redo_move_and_copy() {
        let (dir, mut ex) = setup("undo-move");
        ex.transfer(&[dir.join("a.txt")], &dir.join("d"), true);
        assert!(dir.join("d/a.txt").is_file() && !dir.join("a.txt").exists());
        ex.undo_file_op();
        assert!(dir.join("a.txt").is_file() && !dir.join("d/a.txt").exists());
        ex.redo_file_op();
        assert!(dir.join("d/a.txt").is_file() && !dir.join("a.txt").exists());
        let _ = std::fs::remove_dir_all(&dir);

        let (dir, mut ex) = setup("undo-copy");
        ex.transfer(&[dir.join("a.txt")], &dir.join("d"), false);
        assert!(dir.join("d/a.txt").is_file() && dir.join("a.txt").is_file());
        ex.undo_file_op();
        assert!(!dir.join("d/a.txt").exists() && dir.join("a.txt").is_file());
        assert!(ex.take_status().unwrap_or_default().starts_with("Annullato: copia"));
        ex.redo_file_op();
        assert!(dir.join("d/a.txt").is_file());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Sovrascrittura: l'annulla rimette a posto il file che c'era prima e fa tornare la sorgente
    /// dov'era; il rifà risovrascrive.
    #[test]
    fn undo_and_redo_overwrite() {
        let (dir, mut ex) = setup("undo-over");
        std::fs::write(dir.join("d").join("a.txt"), "vecchio").unwrap();
        let items = [Item { src: dir.join("a.txt"), target: dir.join("d").join("a.txt"), mv: true, overwrite: true }];
        ex.launch(job::Job::Transfer { items: items.to_vec(), cut: false });
        assert_eq!(std::fs::read_to_string(dir.join("d").join("a.txt")).unwrap(), "a");
        ex.undo_file_op();
        assert_eq!(std::fs::read_to_string(dir.join("d").join("a.txt")).unwrap(), "vecchio");
        assert_eq!(std::fs::read_to_string(dir.join("a.txt")).unwrap(), "a");
        ex.redo_file_op();
        assert_eq!(std::fs::read_to_string(dir.join("d").join("a.txt")).unwrap(), "a");
        assert!(!dir.join("a.txt").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Cronologia vuota: annulla e rifai non fanno nulla.
    #[test]
    fn undo_and_redo_with_empty_history_do_nothing() {
        let (dir, mut ex) = setup("undo-empty");
        ex.undo_file_op();
        ex.redo_file_op();
        assert!(dir.join("a.txt").is_file());
        assert!(ex.take_status().is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Esegue i lavori messi da parte, in ordine, e ne applica gli esiti.
    fn run_held(ex: &mut Explorer) {
        for j in ex.ops.held.replace(Vec::new()).unwrap() {
            ex.apply_outcome(job::execute(j));
        }
    }

    /// Eliminazione su un thread: la riga resta spenta, non si elimina due volte, e Ctrl+Z premuto
    /// subito annulla proprio quella (non l'operazione di prima).
    #[test]
    fn delete_in_progress_dims_the_row_and_undo_waits_for_it() {
        let (dir, mut ex) = setup("del-attesa");
        std::fs::write(dir.join("d").join("in.txt"), "x").unwrap();
        ex.transfer(&[dir.join("a.txt")], &dir, false); // operazione di prima: una copia
        assert!(dir.join("a - copia.txt").is_file());
        ex.ops.held = Some(Vec::new());
        ex.remove_entries(&[dir.join("d")]);
        assert!(ex.is_deleting(&dir.join("d")) && ex.is_deleting(&dir.join("d").join("in.txt")));
        assert!(!ex.is_deleting(&dir.join("a.txt")));
        assert!(ex.tree.row_of(&dir.join("d")).is_some());
        ex.delete_entries(&[dir.join("d")]);
        ex.undo_file_op();
        assert_eq!(ex.ops.held.as_ref().unwrap().len(), 1, "una sola eliminazione, l'annulla aspetta");
        run_held(&mut ex); // finisce l'eliminazione e parte l'annulla
        assert!(!dir.join("d").exists() && !ex.is_deleting(&dir.join("d")));
        assert!(ex.tree.row_of(&dir.join("d")).is_none());
        run_held(&mut ex);
        assert!(dir.join("d").join("in.txt").is_file() && dir.join("a - copia.txt").is_file());
        assert!(ex.tree.row_of(&dir.join("d")).is_some());
        assert_eq!((ex.undo_stack.len(), ex.redo_stack.len()), (1, 1));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Testo modificato mentre il file si elimina: la tab resta, le altre si chiudono.
    #[test]
    fn text_edited_during_a_delete_stays_open() {
        let (dir, mut ex) = setup("del-testo");
        std::fs::write(dir.join("b.txt"), "b").unwrap();
        ex.open(&dir.join("b.txt"));
        ex.open(&dir.join("a.txt"));
        // Modificata prima della conferma (l'utente ha scelto di scartarla): si chiude.
        let insert = |ex: &mut Explorer| ex.editor.as_mut().unwrap().buf.insert("x", crate::entity::text::buffer::Kind::Other);
        insert(&mut ex);
        ex.ops.held = Some(Vec::new());
        ex.remove_entries(&[dir.join("a.txt"), dir.join("b.txt")]);
        ex.open(&dir.join("b.txt"));
        insert(&mut ex);
        run_held(&mut ex);
        assert_eq!(ex.tabs.len(), 1);
        assert_eq!(ex.editor.as_ref().unwrap().buf.text(), "xb");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Un'operazione nuova finita durante l'annulla toglie il ripeti, come quando era immediato.
    #[test]
    fn operation_finished_during_undo_drops_the_redo() {
        let (dir, mut ex) = setup("undo-gara");
        ex.transfer(&[dir.join("a.txt")], &dir.join("d"), false);
        ex.ops.held = Some(Vec::new());
        ex.undo_file_op();
        ex.undo_file_op(); // non c'è altro da annullare
        ex.record_history(rules::UndoEntry::new(rules::OpKind::Copy, "altro", 1, Vec::new()));
        run_held(&mut ex);
        assert!(!dir.join("d").join("a.txt").exists());
        assert!(ex.redo_stack.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Tab ricordate: quelle dei file spariti si chiudono da sole, le altre restano.
    #[test]
    fn restored_tabs_of_missing_files_close() {
        let (dir, mut ex) = setup("ricordate");
        std::fs::write(dir.join("x.png"), "x").unwrap();
        for f in ["a.txt", "x.png"] {
            ex.open(&dir.join(f));
        }
        let mut set = ex.doc_set();
        for (i, f) in [(0, "manca.txt"), (1, "manca.png")] {
            let mut d = set.docs[i].clone();
            d.path = dir.join(f);
            set.docs.push(d);
        }
        assert!(ex.put_away_outside(&dir.join("d")));
        ex.restore_docs(&set, &dir);
        let mut open: Vec<PathBuf> = ex.all_keys().into_iter().map(|k| k.path).collect();
        open.sort();
        assert_eq!(open, vec![dir.join("a.txt"), dir.join("x.png")]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
