//! Menu `/` e `@` del campo di una conversazione e allegati (#248).
//!
//! La parte pura è in `src/entity/chat/commands.rs`, elenco e proposta del terminale in
//! `src/boundary/ui/chat/popup.rs`, le miniature in `attach.rs`. I comandi sono quelli dichiarati
//! dall'agente; i file quelli dell'indice del workspace, lo stesso di «Cerca file».
//!
//! L'agente parte con il primo messaggio: chi scrive `/` o allega un'immagine prima di allora lo
//! avvia, una volta sola per pane, per sapere comandi e capacità.

use super::file_finder_glue::{ListReq, ListWorker, Origin, build_list, disk_path, rel_label};
use super::App;
use crate::boundary::platform::{capture, clipboard, gfx};
use crate::boundary::ui::blink;
use crate::boundary::ui::chat::input::Part;
use crate::boundary::ui::chat::popup::{Hit, Popup, Row};
use crate::entity::chat::commands::{self, CommandMenu, Trigger};
use crate::entity::chat::{Attachment, SlashCommand};
use crate::entity::i18n::{fill, tr};
use crate::entity::keymap::Chord;
use crate::entity::keys::{VK_DOWN, VK_ESCAPE, VK_RETURN, VK_UP};
use crate::entity::layout::PaneId;
use crate::entity::prompt::attachments;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

const VK_TAB: u16 = 0x09;
/// Oltre questi file l'elenco si calcola su un thread a parte, come in «Cerca file».
const SYNC_FILES: usize = 5_000;

#[derive(Default)]
pub(super) struct ChatMenu {
    worker: Option<ListWorker>,
    /// Ultimo elenco di file chiesto al thread: per quale pane e con quale numero.
    asked: Option<(PaneId, u64)>,
    round: u64,
    /// Pane il cui agente è già stato avviato da qui.
    woken: HashSet<PaneId>,
    /// Pane il cui agente non è partito: i comandi non si aspettano.
    failed: HashSet<PaneId>,
}

/// Cosa fa un tasto con l'elenco aperto.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MenuKey {
    Up,
    Down,
    Accept { enter: bool },
    Close,
}

fn menu_key(c: Chord) -> Option<MenuKey> {
    if c.ctrl || c.alt || c.win || c.shift {
        return None;
    }
    Some(match c.vk {
        VK_UP => MenuKey::Up,
        VK_DOWN => MenuKey::Down,
        VK_RETURN => MenuKey::Accept { enter: true },
        VK_TAB => MenuKey::Accept { enter: false },
        VK_ESCAPE => MenuKey::Close,
        _ => return None,
    })
}

/// Riga del menu `/` finché i comandi non si conoscono: senza fiducia l'agente non parte e non c'è
/// niente da aspettare.
fn waiting_hint(trusted: bool) -> &'static str {
    if trusted { tr("In attesa dei comandi dell'agente…") } else { tr("Per i comandi serve la tua fiducia in questa cartella") }
}

fn command_rows(commands: Vec<&SlashCommand>) -> Vec<Row> {
    commands
        .into_iter()
        .map(|c| {
            let name = match &c.hint {
                Some(hint) => format!("/{} {hint}", c.name),
                None => format!("/{}", c.name),
            };
            Row { name, detail: c.description.clone(), tag: if c.skill { "skill" } else { "" }, insert: format!("/{} ", c.name) }
        })
        .collect()
}

/// Percorso da scrivere dopo `@`: relativo alla cartella dell'agente se il file ci sta dentro.
fn mentioned(path: &Path, cwd: &Path) -> String {
    commands::mention(&rel_label(cwd, path).unwrap_or_else(|| path.to_string_lossy().into_owned()))
}

fn file_rows(origins: &[Origin], root: &Path, cwd: &Path) -> Vec<Row> {
    origins
        .iter()
        .filter_map(|o| {
            let Origin::Disk(rel) = o else { return None };
            let path = disk_path(root, rel);
            let rel = rel.replace('\\', "/");
            let (dir, name) = rel.rsplit_once('/').unwrap_or(("", &rel));
            Some(Row { name: name.to_string(), detail: dir.to_string(), tag: "", insert: format!("{} ", mentioned(&path, cwd)) })
        })
        .collect()
}

impl App {
    /// Rilegge ciò che si sta scrivendo e aggiorna elenco e proposta del terminale.
    pub(super) fn chat_menu_sync(&mut self, id: PaneId) {
        let known = self.chat_commands(id);
        let Some(chat) = self.chat_mut(id).filter(|c| !c.view.read_only) else { return };
        // L'elenco del comando si misura sul testo, anche con più tasti fra due disegni.
        let composer = &chat.view.composer;
        let notice = commands::terminal_command(&composer.text(), &known).map(str::to_string);
        let before = composer.before_cursor().to_string();
        let trigger = commands::trigger(&before, composer.on_first_line()).filter(|_| composer.selected().is_none());
        let menu = &mut chat.view.menu;
        if trigger.is_none() && notice.is_none() {
            menu.dismissed = false;
        }
        menu.notice = notice;
        let Some(trigger) = trigger.filter(|_| !menu.dismissed) else {
            menu.popup = None;
            return;
        };
        match trigger {
            Trigger::Command(query) => self.chat_command_menu(id, query, trigger.len(), false),
            Trigger::Skill(query) => self.chat_command_menu(id, query, trigger.len(), true),
            Trigger::File(query) => self.chat_file_menu(id, query, trigger.len()),
        }
    }

    fn chat_command_menu(&mut self, id: PaneId, query: &str, replace: usize, inline: bool) {
        // Senza fiducia nella cartella l'agente non parte: il menu lo dice invece di aspettare.
        let awaiting = self.chat_mut(id).is_some_and(|c| c.conversation.awaiting_commands());
        let trusted = !awaiting || self.chat_may_send(id);
        if awaiting && trusted {
            self.chat_learn_agent(id);
        }
        let failed = self.chat_input.menu.failed.contains(&id);
        let known = self.chat_commands(id);
        let Some(chat) = self.chat_mut(id) else { return };
        let known = if inline { commands::inline(&known, chat.engine) } else { known };
        let conv = &chat.conversation;
        let popup = match commands::command_menu(&known, query, conv.awaiting_commands() && (!trusted || !failed)) {
            CommandMenu::Rows(rows) => Popup::new(command_rows(rows), "", replace),
            CommandMenu::Waiting => Popup::new(Vec::new(), waiting_hint(trusted), replace),
            // Nome sconosciuto: è testo.
            CommandMenu::Closed => {
                chat.view.menu.popup = None;
                return;
            }
        };
        chat.view.menu.show(popup);
    }

    /// Avvia l'agente per sapere che cosa sa fare, una volta per pane.
    fn chat_learn_agent(&mut self, id: PaneId) {
        let unknown = self.panes.get(&id).and_then(|p| p.chat()).is_some_and(|c| commands::accepts_images(c.conversation.options(), None).is_none());
        // Se la sessione è aperta altrove si riprova al prossimo gesto, senza restare in attesa.
        if unknown && !self.chat_input.menu.woken.contains(&id) {
            let ours = self.chat_warm(id);
            let running = self.panes.get(&id).and_then(|p| p.chat()).is_some_and(|c| c.session.is_some());
            let menu = &mut self.chat_input.menu;
            if ours {
                menu.woken.insert(id);
            }
            if ours && running {
                menu.failed.remove(&id);
            } else {
                menu.failed.insert(id);
            }
        }
    }

    /// Radice dell'indice (il workspace attivo) e cartella dell'agente.
    pub(super) fn chat_dirs(&self, id: PaneId) -> (PathBuf, PathBuf) {
        let root = PathBuf::from(&self.tabs[self.active].cwd);
        let cwd = self.panes.get(&id).map(|p| p.cwd.as_str()).filter(|c| !c.is_empty()).map_or_else(|| root.clone(), PathBuf::from);
        (root, cwd)
    }

    fn chat_file_menu(&mut self, id: PaneId, query: &str, replace: usize) {
        let (root, _) = self.chat_dirs(id);
        let snap = self.idx.registry.snapshot(&root);
        let n = snap.as_ref().map_or(0, |s| s.files.len());
        if n > SYNC_FILES && !query.is_empty() {
            let menu = &mut self.chat_input.menu;
            if menu.worker.is_none() {
                menu.worker = ListWorker::new(self.win.waker());
            }
            menu.round += 1;
            menu.asked = Some((id, menu.round));
            let req = ListReq { round: menu.round, query: query.to_string(), snap: snap.clone(), docs: Vec::new() };
            if menu.worker.as_ref().is_some_and(|w| w.ask(req)) {
                // L'elenco arriva con `Wake::Search`; intanto resta quello vecchio, se c'è.
                if let Some(chat) = self.chat_mut(id)
                    && let Some(p) = &mut chat.view.menu.popup
                {
                    p.replace = replace;
                }
                return;
            }
        }
        self.chat_input.menu.asked = None;
        let disk: Vec<&str> = snap.as_ref().map(|s| s.files.iter().map(|f| f.path).collect()).unwrap_or_default();
        let list = build_list(query, &disk, &[]);
        let loading = snap.as_ref().is_none_or(|s| s.loading);
        self.chat_show_files(id, &list.origins, replace, loading);
    }

    fn chat_show_files(&mut self, id: PaneId, origins: &[Origin], replace: usize, loading: bool) {
        let (root, cwd) = self.chat_dirs(id);
        let rows = file_rows(origins, &root, &cwd);
        let Some(chat) = self.chat_mut(id) else { return };
        if rows.is_empty() && !loading {
            chat.view.menu.popup = None;
        } else {
            let hint = if rows.is_empty() { tr("Sto leggendo i file del workspace…") } else { "" };
            chat.view.menu.show(Popup::new(rows, hint, replace));
        }
    }

    /// `Wake::Search`: elenco dei file pronto sul thread.
    pub(super) fn chat_menu_wake(&mut self) {
        let Some((round, list)) = self.chat_input.menu.worker.as_ref().and_then(ListWorker::take) else { return };
        let Some((id, _)) = self.chat_input.menu.asked.filter(|a| a.1 == round) else { return };
        let Some(chat) = self.chat_mut(id) else { return };
        let composer = &chat.view.composer;
        let trigger = commands::trigger(composer.before_cursor(), composer.on_first_line());
        let Some(Trigger::File(q)) = trigger.filter(|_| !chat.view.menu.dismissed) else { return };
        let replace = q.len() + 1;
        self.chat_show_files(id, &list.origins, replace, false);
        self.invalidate();
    }

    /// Tasti con l'elenco o la proposta aperti, prima di quelli del campo. `true` se consumato.
    pub(super) fn chat_menu_key(&mut self, id: PaneId, chord: Chord) -> bool {
        let Some(key) = menu_key(chord) else { return false };
        let Some(chat) = self.chat_mut(id) else { return false };
        let menu = &mut chat.view.menu;
        let Some(popup) = &mut menu.popup else {
            if key == MenuKey::Close && menu.notice.is_some() && !menu.dismissed {
                menu.dismissed = true;
                return true;
            }
            return false;
        };
        match key {
            MenuKey::Close => {
                menu.dismissed = true;
                menu.popup = None;
                true
            }
            _ if popup.rows.is_empty() => false,
            MenuKey::Up | MenuKey::Down => {
                popup.step(key == MenuKey::Up);
                true
            }
            MenuKey::Accept { enter } => {
                // Comando già scritto per intero: `Invio` lo manda.
                let typed = chat.view.composer.before_cursor();
                let typed = typed.get(typed.len().saturating_sub(popup.replace)..).unwrap_or(typed);
                if enter && popup.selected().is_some_and(|r| r.insert.starts_with('/') && r.insert.trim_end() == typed) {
                    menu.popup = None;
                    return false;
                }
                // I comandi di Spritzer partono appena scelti; `Tab` li lascia completare.
                if self.chat_menu_choose(id) && enter {
                    self.chat_run_local(id);
                }
                true
            }
        }
    }

    /// Mette nel campo la voce scelta. `true` se è a inizio messaggio: più avanti (una skill, un
    /// file) il comando con cui comincia il testo non deve partire.
    fn chat_menu_choose(&mut self, id: PaneId) -> bool {
        let Some(chat) = self.chat_mut(id) else { return false };
        let Some(popup) = chat.view.menu.popup.take() else { return false };
        let first = chat.view.composer.on_first_line() && chat.view.composer.before_cursor().len() == popup.replace;
        if let Some(row) = popup.selected() {
            chat.view.composer.replace_before(popup.replace, &row.insert);
        }
        blink::input();
        self.chat_menu_sync(id);
        self.chat_draft_later();
        first
    }

    /// Click con un elenco aperto: lo prende se ci cade dentro, altrimenti lo chiude e lascia
    /// passare il click.
    pub(super) fn chat_popup_click(&mut self, x: f32, y: f32) -> bool {
        // Solo l'elenco del pane con il focus è disegnato.
        let focus = self.tabs[self.active].layout.focus;
        let under = self.chat_part_at(x, y).filter(|(id, ..)| *id == focus);
        let Some((id, Part::Menu(hit), _)) = under else {
            let mut closed = false;
            for p in self.panes.values_mut() {
                if let Some(chat) = p.chat_mut() {
                    closed |= chat.view.menu.popup.take().is_some();
                }
            }
            if closed {
                self.invalidate();
            }
            return false;
        };
        match hit {
            Hit::Row(i) => {
                if let Some(p) = self.chat_mut(id).and_then(|c| c.view.menu.popup.as_mut()) {
                    p.select(i);
                    if self.chat_menu_choose(id) {
                        self.chat_run_local(id);
                    }
                }
            }
            Hit::OpenTerminal => {
                if let Some(name) = self.chat_mut(id).and_then(|c| c.view.menu.notice.clone()) {
                    self.chat_open_in_terminal(id, &name);
                }
            }
            Hit::Panel => {}
        }
        self.invalidate();
        true
    }

    /// «Apri nel terminale» per il comando `name`, che la chat non sa fare. Il comando non si
    /// scrive né si esegue da sé.
    fn chat_open_in_terminal(&mut self, id: PaneId, name: &str) {
        if self.chat_to_terminal(id) {
            self.status_msg = fill("Scrivi «/{}» nel terminale", &[name]);
        }
    }

    /// La conversazione del pane è stata rifatta: l'agente si può riavviare per i suoi elenchi.
    pub(super) fn chat_menu_forget(&mut self, id: PaneId) {
        self.chat_input.menu.woken.remove(&id);
    }

    /// Ciò che è scritto non può partire: comando da terminale o immagini che il modello non
    /// accetta.
    pub(super) fn chat_send_blocked(&mut self, id: PaneId) -> bool {
        let known = self.chat_commands(id);
        let Some(chat) = self.chat_mut(id) else { return false };
        let conv = &chat.conversation;
        if commands::terminal_command(&chat.view.composer.text(), &known).is_some() {
            chat.view.menu.dismissed = false;
            chat.view.menu.popup = None;
            self.chat_menu_sync(id);
            return true;
        }
        if !chat.view.composer.attached.is_empty() && commands::accepts_images(conv.options(), conv.model()) == Some(false) {
            self.status_msg = tr("Il modello non accetta immagini: toglile o cambia modello").to_string();
            return true;
        }
        false
    }

    /// Allega l'immagine `path` al messaggio che si sta scrivendo.
    fn chat_attach(&mut self, id: PaneId, path: &Path, mime: &str) {
        let Some(chat) = self.chat_mut(id).filter(|c| !c.view.read_only) else { return };
        chat.view.composer.attached.add(Attachment { path: path.to_string_lossy().into_owned(), mime: mime.to_string() });
        self.chat_learn_agent(id);
        self.invalidate();
    }

    /// File trascinati, incollati o scelti: le immagini si allegano, il resto si menziona con `@`.
    pub(super) fn chat_add_paths(&mut self, id: PaneId, paths: &[PathBuf]) {
        if self.chat_mut(id).is_some_and(|c| c.view.read_only) {
            self.status_msg = tr("Il pane di un subagente si legge soltanto").to_string();
            self.invalidate();
            return;
        }
        let (_, cwd) = self.chat_dirs(id);
        let mut mentions = Vec::new();
        for path in paths {
            match commands::image_mime(&path.to_string_lossy()).filter(|_| path.is_file()) {
                Some(mime) => self.chat_attach(id, path, mime),
                None => mentions.push(mentioned(path, &cwd)),
            }
        }
        if !mentions.is_empty() {
            let glued = self.chat_mut(id).is_some_and(|c| c.view.composer.before_cursor().chars().next_back().is_some_and(|c| !c.is_whitespace()));
            let space = if glued { " " } else { "" };
            self.chat_insert(id, &format!("{space}{} ", mentions.join(" ")));
        }
    }

    /// Incolla in una conversazione ciò che non è testo. `false` se il pane è un terminale o negli
    /// appunti c'è del testo.
    pub(super) fn chat_paste(&mut self) -> bool {
        if self.focused_chat().is_none() {
            return false;
        }
        let id = self.tabs[self.active].layout.focus;
        if let Some((files, _)) = clipboard::get_files() {
            self.chat_add_paths(id, &files);
            return true;
        }
        if clipboard::get_text().is_some() {
            return false;
        }
        let Some(bytes) = clipboard::get_image() else { return false };
        let path = attachments::capture_path(&attachments::captures_dir(), attachments::now_ms());
        match gfx::decode_image(&bytes).and_then(|image| capture::save_png(&path, &image)) {
            Ok(_) => self.chat_attach(id, &path, "image/png"),
            Err(e) => {
                self.status_msg = fill("immagine non incollata: {}", &[&e]);
                self.invalidate();
            }
        }
        true
    }

    /// Graffetta: sceglie un file.
    pub(super) fn chat_pick_attachment(&mut self, id: PaneId) {
        let (_, cwd) = self.chat_dirs(id);
        if let Some(path) = self.win.pick_file("Allega un file", &cwd.to_string_lossy()) {
            self.chat_add_paths(id, &[PathBuf::from(path)]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tasti_del_menu() {
        let c = |shift, ctrl, vk| menu_key(Chord { ctrl, alt: false, shift, win: false, vk });
        assert_eq!(c(false, false, VK_UP), Some(MenuKey::Up));
        assert_eq!(c(false, false, VK_TAB), Some(MenuKey::Accept { enter: false }));
        assert_eq!(c(false, false, VK_RETURN), Some(MenuKey::Accept { enter: true }));
        assert_eq!(c(false, false, VK_ESCAPE), Some(MenuKey::Close));
        assert_eq!(c(true, false, VK_RETURN), None, "Shift+Invio va a capo");
        assert_eq!(c(false, true, VK_RETURN), None);
    }

    #[test]
    fn senza_fiducia_il_menu_non_resta_in_attesa() {
        assert!(waiting_hint(true).contains('…'));
        assert!(!waiting_hint(false).contains('…'));
    }

    #[test]
    fn voci_di_comandi_e_file() {
        let commands = [
            SlashCommand { name: "review".into(), description: "Rilegge".into(), hint: Some("[branch]".into()), ..Default::default() },
            SlashCommand { name: "note".into(), skill: true, ..Default::default() },
            SlashCommand { name: "login".into(), terminal: true, ..Default::default() },
        ];
        let rows = command_rows(commands::menu(&commands, ""));
        assert_eq!(rows.iter().map(|r| (r.name.as_str(), r.tag, r.insert.as_str())).collect::<Vec<_>>(), [
            ("/review [branch]", "", "/review "),
            ("/note", "skill", "/note "),
        ]);
        let root = Path::new("C:\\p");
        let files = [Origin::Disk("src/a b.rs".into()), Origin::Disk("main.rs".into())];
        let rows = file_rows(&files, root, root);
        assert_eq!((rows[0].name.as_str(), rows[0].detail.as_str(), rows[0].insert.as_str()), ("a b.rs", "src", "@\"src/a b.rs\" "));
        assert_eq!(rows[1].insert, "@main.rs ");
        // Agente in una sottocartella: dentro è relativo, fuori resta intero.
        let rows = file_rows(&files, root, Path::new("C:\\p\\src"));
        assert_eq!((rows[0].insert.as_str(), rows[1].insert.as_str()), ("@\"a b.rs\" ", "@C:/p/main.rs "));
    }
}
