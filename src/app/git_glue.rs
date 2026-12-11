//! Innesti git in `App` (logica in `src/git.rs`, UI dell'explorer in
//! `src/explorer/git_section.rs`): thread di aggiornamento, branch nella sidebar, voci
//! worktree del menu `▾`, rimozione del worktree alla chiusura del workspace.

use super::{App, MenuCtx};
use crate::git::{self, WorktreeTag};
use crate::ui::menu::MenuItem;
use crate::ui::prompt;
use crate::workspace::{self, Tab};
use std::path::{Path, PathBuf};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    IDYES, MB_ICONINFORMATION, MB_ICONQUESTION, MB_ICONWARNING, MB_OK, MB_YESNO, MESSAGEBOX_RESULT, MESSAGEBOX_STYLE, MessageBoxW,
    PostMessageW,
};
use windows::core::{HSTRING, w};

/// `wParam` di `WM_GIT` per elaborare le rimozioni di worktree in attesa.
const GIT_REMOVALS: usize = 1;

/// Stato git dell'app (un solo campo in `App`).
pub(super) struct GitState {
    monitor: git::Monitor,
    /// Ultima `git worktree list` mostrata nel menu `▾` (per tradurre l'indice scelto).
    worktrees: Vec<git::Worktree>,
    /// Worktree scelto o creato, in attesa del programma da avviare.
    pending: Option<(String, WorktreeTag)>,
    /// Workspace chiusi che erano worktree creati da spritzer: (cartella, tag).
    removals: Vec<(String, WorktreeTag)>,
}

impl GitState {
    pub(super) fn new(hwnd: HWND) -> Self {
        Self { monitor: git::Monitor::new(hwnd), worktrees: Vec::new(), pending: None, removals: Vec::new() }
    }
}

fn message(hwnd: HWND, text: &str, style: MESSAGEBOX_STYLE) -> MESSAGEBOX_RESULT {
    unsafe { MessageBoxW(Some(hwnd), &HSTRING::from(text), w!("spritzer"), style) }
}

fn same_dir(a: &str, b: &str) -> bool {
    git::path_key(Path::new(a)) == git::path_key(Path::new(b))
}

impl App {
    /// `WM_GIT`: risultati nuovi dal thread git, oppure rimozioni di worktree in attesa.
    pub(super) fn on_git(&mut self, wp: WPARAM) {
        if wp.0 == GIT_REMOVALS {
            let todo = std::mem::take(&mut self.git.removals);
            for (dir, tag) in todo {
                self.offer_worktree_removal(&dir, &tag);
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
        self.git.monitor.sync(focus_cwd, self.explorer.visible, dirs);
    }

    /// Branch del workspace per la sidebar: `main`, `feat/x · worktree`; vuoto se non è un repository.
    pub(super) fn ws_branch(&self, tab: &Tab) -> String {
        match self.git.monitor.branch(&tab.cwd) {
            Some(b) if b.linked => format!("{} · worktree", b.label),
            Some(b) => b.label,
            None => String::new(),
        }
    }

    /// Voci worktree da aggiungere al menu `▾` (vuote se la cartella del workspace non è un repository).
    pub(super) fn worktree_menu_items(&mut self) -> Vec<MenuItem> {
        let cwd = self.tabs[self.active].cwd.clone();
        self.git.worktrees = if cwd.is_empty() { Vec::new() } else { git::worktrees(Path::new(&cwd)).unwrap_or_default() };
        workspace::worktree_items(&self.git.worktrees)
    }

    /// "Nuovo workspace in un worktree…": nome del branch, `git worktree add` nella cartella
    /// `<repo>.worktrees\<branch>` accanto al repository, poi scelta del programma.
    pub(super) fn new_worktree(&mut self, at: (f32, f32)) {
        let cwd = self.tabs[self.active].cwd.clone();
        let Some(repo) = git::repo(Path::new(&cwd)) else {
            self.status_msg = "la cartella del workspace non è un repository git".into();
            return;
        };
        let main = repo.main_root();
        let t = self.theme;
        let colors = prompt::Colors { bg: t.mantle, fg: t.fg, muted: t.muted, field: t.surface, accent: t.accent };
        let label = format!("Branch del nuovo worktree di {}", main.file_name().map(|n| n.to_string_lossy()).unwrap_or_default());
        let Some(branch) = prompt::prompt(self.hwnd, "Nuovo worktree", &label, "", colors) else { return };
        let path = git::default_worktree_path(&main, &branch);
        if let Err(e) = git::worktree_add(&main, &path, &branch) {
            message(self.hwnd, &format!("Impossibile creare il worktree:\n\n{e}"), MB_OK | MB_ICONWARNING);
            return;
        }
        self.git.monitor.kick();
        let folder = path.to_string_lossy().into_owned();
        let tag = WorktreeTag { repo: main.to_string_lossy().into_owned(), branch, created: true };
        self.git.pending = Some((folder.clone(), tag));
        self.open_menu(workspace::program_menu(&folder), MenuCtx::Program { folder, at }, at.0, at.1);
    }

    /// "Apri worktree esistente" → indice nella lista del menu, poi scelta del programma.
    pub(super) fn open_worktree(&mut self, i: usize, at: (f32, f32)) {
        let Some(w) = self.git.worktrees.get(i).cloned() else { return };
        let folder = w.path.to_string_lossy().into_owned();
        let main = self.git.worktrees.first().map(|m| m.path.to_string_lossy().into_owned()).unwrap_or_default();
        // Il worktree principale non è un worktree secondario: nessun tag.
        if i > 0 {
            let tag = WorktreeTag { repo: main, branch: w.branch.clone().unwrap_or_default(), created: false };
            self.git.pending = Some((folder.clone(), tag));
        }
        self.open_menu(workspace::program_menu(&folder), MenuCtx::Program { folder, at }, at.0, at.1);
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
        let _ = unsafe { PostMessageW(Some(self.hwnd), git::WM_GIT, WPARAM(GIT_REMOVALS), LPARAM(0)) };
    }

    fn offer_worktree_removal(&mut self, dir: &str, tag: &WorktreeTag) {
        let path = PathBuf::from(dir);
        if !path.is_dir() {
            return;
        }
        match git::is_clean(&path) {
            Ok(true) => {}
            Ok(false) => {
                message(
                    self.hwnd,
                    &format!(
                        "Il worktree «{}» (branch {}) ha modifiche non committate o file non tracciati: non viene rimosso.\n\n{}",
                        workspace::basename(dir),
                        tag.branch,
                        dir
                    ),
                    MB_OK | MB_ICONINFORMATION,
                );
                return;
            }
            Err(_) => return,
        }
        let q = format!(
            "Il workspace era il worktree «{}» (branch {}), senza modifiche.\n\nRimuovere la cartella del worktree?\n{}\n\nIl branch resta nel repository.",
            workspace::basename(dir),
            tag.branch,
            dir
        );
        if message(self.hwnd, &q, MB_YESNO | MB_ICONQUESTION) != IDYES {
            return;
        }
        let repo = if tag.repo.is_empty() { path.clone() } else { PathBuf::from(&tag.repo) };
        // I processi del workspace possono impiegare un attimo a liberare la cartella.
        let mut result = Err(String::new());
        for attempt in 0..4 {
            if attempt > 0 {
                std::thread::sleep(std::time::Duration::from_millis(300));
            }
            result = git::worktree_remove(&repo, &path);
            if result.is_ok() {
                break;
            }
        }
        match result {
            Ok(()) => self.status_msg = format!("worktree rimosso: {dir}"),
            Err(e) => {
                message(self.hwnd, &format!("Impossibile rimuovere il worktree:\n\n{e}"), MB_OK | MB_ICONWARNING);
            }
        }
        self.git.monitor.kick();
    }
}
