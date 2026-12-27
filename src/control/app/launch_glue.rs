//! Avvio da riga di comando (`spritzer -w <cartella> -t <programma> ...`, analisi in
//! `src/entity/cli_launch.rs`): apre o riusa i workspace e vi avvia i terminali richiesti.
//! Il comando arriva dalla riga di comando di questo stesso processo (dopo il ripristino della
//! sessione) o, se l'app è già aperta, da un altro processo come `Event::Launch`.

use super::App;
use crate::boundary::system::git::path_key;
use crate::control::workspace::Program;
use crate::entity::cli_launch::{Kind, Launch, Term};
use crate::entity::i18n::fill;
use crate::entity::layout::PaneId;
use std::path::Path;

fn program_of(term: &Term) -> Program {
    match term.kind() {
        Kind::Shell => Program::Shell,
        Kind::GitBash => Program::GitBash,
        Kind::Claude => Program::Claude,
        Kind::Codex => Program::Codex,
        Kind::OpenCode => Program::OpenCode,
        Kind::Copilot => Program::Copilot,
        Kind::Antigravity => Program::Antigravity,
        Kind::Wsl(distro) => Program::Wsl(distro),
        Kind::Ssh(name) => Program::Ssh(name),
        Kind::Command(command) => Program::Template { name: command.clone(), command },
    }
}

impl App {
    /// Comando di avvio inviato da un altro processo: lo esegue e porta la finestra in primo piano.
    pub(super) fn on_launch(&mut self, json: &str) {
        match Launch::from_json(json.as_bytes()) {
            Some(l) => self.apply_launch(&l),
            None => self.status_msg = crate::entity::i18n::tr("comando di avvio non valido").to_string(),
        }
        self.win.bring_to_front();
        self.invalidate();
    }

    /// Per ogni gruppo: attiva il workspace della cartella (lo crea se manca) e aggiunge i
    /// terminali. L'ultimo gruppo resta attivo.
    pub(super) fn apply_launch(&mut self, launch: &Launch) {
        self.relayout();
        for g in &launch.groups {
            let folder = g.folder.clone().unwrap_or_default();
            if !Path::new(&folder).is_dir() {
                self.status_msg = fill("cartella inesistente: {}", &[&folder]);
                continue;
            }
            let key = path_key(Path::new(&folder));
            match self.tabs.iter().position(|t| t.is_real() && path_key(Path::new(&t.cwd)) == key) {
                Some(i) => {
                    if !self.switch_tab(i) {
                        continue;
                    }
                }
                None => self.new_workspace(folder, None),
            }
            for term in &g.terminals {
                self.launch_terminal(term);
            }
        }
        self.save();
        self.relayout();
    }

    fn launch_terminal(&mut self, term: &Term) {
        let first = self.next_id;
        self.new_shell_at(program_of(term), term.dir.clone().filter(|d| !d.trim().is_empty()));
        let id = PaneId(first);
        if !self.panes.contains_key(&id) {
            return; // avvio fallito: new_shell_at ha già scritto l'errore nella barra di stato
        }
        if let Some(title) = term.title.as_ref().map(|t| t.trim()).filter(|t| !t.is_empty()) {
            self.names.insert(id, title.to_string());
        }
        if term.background {
            self.background_pane(id);
        }
    }
}
