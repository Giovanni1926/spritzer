//! Innesti git in `App` (logica in `src/boundary/system/git.rs`, UI dell'explorer in
//! `src/boundary/ui/explorer/git_section.rs`): thread di aggiornamento, branch nella sidebar, voci
//! worktree del menu `▾`, rimozione del worktree alla chiusura del workspace.

use super::{App, MenuCtx};
use crate::boundary::system::git::{self, WorktreeTag};
use crate::boundary::ui::menu::MenuItem;
use crate::boundary::platform::window::{Answer, MessageKind, PromptColors};
use crate::control::workspace::{self, Tab};
use std::path::{Path, PathBuf};
use crate::control::input::{Wake, Waker};
use crate::entity::i18n::tr;

/// Stato git dell'app (un solo campo in `App`).
pub(super) struct GitState {
    monitor: git::Monitor,
    /// Ultima `git worktree list` mostrata nel menu `▾` (per tradurre l'indice scelto).
    worktrees: Vec<git::Worktree>,
    /// Worktree scelto o creato, in attesa del programma da avviare.
    pending: Option<(String, WorktreeTag)>,
    /// Workspace chiusi che erano worktree creati da spritzer: (cartella, tag).
    removals: Vec<(String, WorktreeTag)>,
    /// Comandi git lenti in corso su thread.
    jobs: git::Jobs,
    /// Worktree in creazione: punto (DIP) in cui aprire poi la scelta del programma.
    creating: Option<(f32, f32)>,
    /// Cartelle dei worktree di cui è in corso il controllo, la domanda o la rimozione.
    removing: Vec<String>,
    /// Una domanda modale sugli esiti è aperta: i successivi aspettano che si chiuda.
    asking: bool,
}

impl GitState {
    pub(super) fn new(waker: Waker) -> Self {
        Self {
            monitor: git::Monitor::new(waker.clone()),
            worktrees: Vec::new(),
            pending: None,
            removals: Vec::new(),
            jobs: git::Jobs::new(waker),
            creating: None,
            removing: Vec::new(),
            asking: false,
        }
    }

    fn is_removing(&self, dir: &str) -> bool {
        self.removing.iter().any(|d| same_dir(d, dir))
    }

    fn removal_over(&mut self, dir: &str) {
        self.removing.retain(|d| !same_dir(d, dir));
    }
}

fn same_dir(a: &str, b: &str) -> bool {
    git::path_key(Path::new(a)) == git::path_key(Path::new(b))
}

/// Colori del tema per i dialoghi modali.
fn prompt_colors(t: &'static crate::entity::theme::Theme) -> PromptColors {
    PromptColors { bg: t.mantle, fg: t.fg, muted: t.muted, field: t.surface, accent: t.accent, warn: t.warn, err: t.err }
}

impl App {
    /// Risultati nuovi dal thread git, oppure (`removals`) rimozioni di worktree in attesa; in
    /// entrambi i casi si raccolgono gli esiti dei lavori finiti.
    pub(super) fn on_git(&mut self, removals: bool) {
        if removals {
            for (dir, tag) in std::mem::take(&mut self.git.removals) {
                if !self.git.is_removing(&dir) {
                    self.git.removing.push(dir.clone());
                    self.git.jobs.check(dir, tag);
                }
            }
        }
        // Un solo esito alla volta: la domanda modale fa girare il ciclo dei messaggi e
        // questa funzione può rientrare.
        while !self.git.asking
            && let Some(done) = self.git.jobs.take()
        {
            match done {
                git::Done::Added { branch, result } => self.worktree_added(branch, result),
                git::Done::Checked { dir, tag, clean } => self.offer_worktree_removal(&dir, &tag, clean),
                git::Done::Removed { dir, result } => self.worktree_removed(&dir, result),
            }
        }
        self.explorer.set_git(self.git.monitor.status());
        self.invalidate();
    }

    /// A ogni disegno: cartella del pane attivo (stato completo solo con l'explorer visibile) e
    /// cartelle dei workspace (branch nella sidebar espansa).
    pub(super) fn sync_git(&mut self, focus_cwd: &str) {
        let dirs = if self.sidebar.hidden || self.sidebar.collapsed {
            Vec::new()
        } else {
            self.tabs.iter().map(|t| t.cwd.clone()).filter(|c| !c.is_empty()).collect()
        };
        let workspace = self.tabs.get(self.active).map_or("", |t| t.cwd.as_str());
        self.git.monitor.sync(focus_cwd, self.explorer.visible, workspace, dirs);
    }

    /// Branch del workspace per la scelta workspace: `main`, `feat/x · worktree`; vuoto se la
    /// cartella non è un repository.
    pub(super) fn ws_branch(&self, tab: &Tab) -> String {
        match self.git.monitor.branch(&tab.cwd) {
            Some(b) if b.linked => format!("{} · worktree", b.label),
            Some(b) => b.label,
            None => String::new(),
        }
    }

    /// Voci worktree da aggiungere al menu `▾` (vuote se la cartella del workspace non è un repository).
    pub(super) fn worktree_menu_items(&mut self) -> Vec<MenuItem> {
        // Copia tenuta dal thread git: il menu si apre senza lanciare processi.
        self.git.worktrees = self.git.monitor.worktrees(&self.tabs[self.active].cwd);
        workspace::worktree_items(&self.git.worktrees)
    }

    /// "Nuovo workspace in un worktree…": nome del branch, poi `git worktree add` su un thread
    /// nella cartella `<repo>.worktrees\<branch>` accanto al repository (vedi `worktree_added`).
    pub(super) fn new_worktree(&mut self, at: (f32, f32)) {
        if self.git.creating.is_some() {
            self.status_msg = tr("sto già creando un worktree: attendi che finisca").into();
            return;
        }
        let cwd = self.tabs[self.active].cwd.clone();
        // Il primo della lista è il worktree principale.
        let Some(main) = self.git.worktrees.first().map(|w| w.path.clone()) else {
            self.status_msg = "la cartella del workspace non è un repository git".into();
            return;
        };
        let colors = prompt_colors(self.theme);
        let label = crate::entity::i18n::fill(
            "Branch del nuovo worktree di {}",
            &[&main.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()],
        );
        let Some(branch) = self.win.prompt("Nuovo worktree", &label, "", colors) else { return };
        self.git.creating = Some(at);
        self.status_msg = tr("creo il worktree…").into();
        self.git.jobs.add(PathBuf::from(cwd), branch);
    }

    /// Il worktree chiesto è pronto (o non si è potuto creare): scelta del programma o errore.
    fn worktree_added(&mut self, branch: String, result: Option<Result<(PathBuf, PathBuf), String>>) {
        let Some(at) = self.git.creating.take() else { return };
        self.clear_status(tr("creo il worktree…"));
        let (main, path) = match result {
            Some(Ok(v)) => v,
            Some(Err(e)) => {
                let text = crate::entity::i18n::fill("Impossibile creare il worktree:\n\n{}", &[&e]);
                self.git.asking = true;
                self.win.message(&text, MessageKind::Warning, prompt_colors(self.theme));
                self.git.asking = false;
                return;
            }
            None => {
                self.status_msg = "la cartella del workspace non è un repository git".into();
                return;
            }
        };
        self.git.monitor.kick();
        let folder = path.to_string_lossy().into_owned();
        let tag = WorktreeTag { repo: main.to_string_lossy().into_owned(), branch, created: true };
        self.git.pending = Some((folder.clone(), tag));
        self.open_menu(workspace::program_menu(&folder, &self.remote_launchables()), MenuCtx::Program { folder }, at.0, at.1);
    }

    /// Toglie dalla barra di stato il messaggio «in corso» se è ancora quello.
    fn clear_status(&mut self, busy: &str) {
        if self.status_msg == busy {
            self.status_msg.clear();
        }
    }

    /// "Apri worktree esistente" → indice nella lista del menu, poi scelta del programma.
    pub(super) fn open_worktree(&mut self, i: usize, at: (f32, f32)) {
        let Some(w) = self.git.worktrees.get(i).cloned() else { return };
        let folder = w.path.to_string_lossy().into_owned();
        if self.git.is_removing(&folder) {
            self.status_msg = tr("sto rimuovendo quel worktree…").into();
            return;
        }
        let main = self.git.worktrees.first().map(|m| m.path.to_string_lossy().into_owned()).unwrap_or_default();
        // Il worktree principale non è un worktree secondario: nessun tag.
        if i > 0 {
            let tag = WorktreeTag { repo: main, branch: w.branch.clone().unwrap_or_default(), created: false };
            self.git.pending = Some((folder.clone(), tag));
        }
        self.open_menu(workspace::program_menu(&folder, &self.remote_launchables()), MenuCtx::Program { folder }, at.0, at.1);
    }

    /// Dopo `new_workspace`: segna il workspace appena creato come worktree, se lo è.
    pub(super) fn tag_new_workspace(&mut self) {
        let Some((folder, tag)) = self.git.pending.take() else { return };
        if let Some(tab) = self.tabs.last_mut().filter(|t| same_dir(&t.cwd, &folder)) {
            tab.worktree = Some(tag);
            self.save();
        }
    }

    /// Un workspace è stato chiuso: se era un worktree creato da spritzer (e nessun altro
    /// workspace usa quella cartella) se ne propone la rimozione, dopo che i processi sono usciti.
    pub(super) fn workspace_closed(&mut self, tab: &Tab) {
        let Some(tag) = tab.worktree.clone().filter(|t| t.created) else { return };
        if self.tabs.iter().any(|t| same_dir(&t.cwd, &tab.cwd)) {
            return;
        }
        self.git.removals.push((tab.cwd.clone(), tag));
        self.win.waker().wake(Wake::GitRemovals);
    }

    /// Esito del controllo di un worktree chiuso: se è pulito si chiede se rimuoverlo.
    fn offer_worktree_removal(&mut self, dir: &str, tag: &WorktreeTag, clean: Result<bool, String>) {
        // Nel frattempo la cartella può essere stata riaperta in un workspace.
        if clean.is_err() || !Path::new(dir).is_dir() || self.tabs.iter().any(|t| same_dir(&t.cwd, dir)) {
            self.git.removal_over(dir);
            return;
        }
        let colors = prompt_colors(self.theme);
        if clean != Ok(true) {
            let text = crate::entity::i18n::fill(
                "Il worktree «{}» (branch {}) ha modifiche non committate o file non tracciati: non viene rimosso.\n\n{}",
                &[workspace::basename(dir), &tag.branch, dir],
            );
            self.git.asking = true;
            self.win.message(&text, MessageKind::Info, colors);
            self.git.asking = false;
            self.git.removal_over(dir);
            return;
        }
        let q = crate::entity::i18n::fill(
            "Il workspace era il worktree «{}» (branch {}), senza modifiche.\n\nRimuovere la cartella del worktree?\n{}\n\nIl branch resta nel repository.",
            &[workspace::basename(dir), &tag.branch, dir],
        );
        self.git.asking = true;
        let answer = self.win.message(&q, MessageKind::YesNo, colors);
        self.git.asking = false;
        if answer != Answer::Yes || self.tabs.iter().any(|t| same_dir(&t.cwd, dir)) {
            self.git.removal_over(dir);
            return;
        }
        let repo = if tag.repo.is_empty() { PathBuf::from(dir) } else { PathBuf::from(&tag.repo) };
        self.status_msg = tr("rimuovo il worktree…").into();
        self.git.jobs.remove(repo, dir.to_string());
    }

    fn worktree_removed(&mut self, dir: &str, result: Result<(), String>) {
        self.git.removal_over(dir);
        self.clear_status(tr("rimuovo il worktree…"));
        match result {
            Ok(()) => self.status_msg = crate::entity::i18n::fill("worktree rimosso: {}", &[dir]),
            Err(e) => {
                let text = crate::entity::i18n::fill("Impossibile rimuovere il worktree:\n\n{}", &[&e]);
                self.git.asking = true;
                self.win.message(&text, MessageKind::Warning, prompt_colors(self.theme));
                self.git.asking = false;
            }
        }
        self.git.monitor.kick();
    }
}
