//! Tastiera: tasti e caratteri smistati a chi ha il focus (popup, impostazioni, editor, prefisso
//! `Ctrl+B`, terminale), azioni della keymap, input e incolla verso il pane con il focus.

use super::paste_glue::{Choice, PendingPaste};
use super::{App, MenuCtx, PaneIo, search};
use super::copy_provenance::{self, Origin};
use crate::boundary::platform::{browser, clipboard};
use crate::boundary::ui::header::RenameKey;
use crate::control::input::{Mods, Reply};
use crate::entity::keymap::{Action, Chord};
use crate::entity::keys;
use crate::entity::layout::{Axis, Dir, PaneId};
use libghostty_vt::key;
use libghostty_vt::terminal::Mode;

impl App {
    /// Tasto premuto (evento della finestra): via il tooltip; con Ctrl le tabelle dell'editor SQL
    /// e i simboli sotto il mouse diventano link. Poi `on_key_down`.
    pub(super) fn on_key_event(&mut self, key: u16) -> Reply {
        self.tooltip_hide(true);
        // Ctrl premuto: il nome di tabella sotto il mouse nell'editor SQL diventa un link.
        if key == crate::entity::keys::VK_CONTROL && self.explorer.ctrl_changed() {
            self.invalidate();
        }
        // Ctrl premuto: anche i simboli sotto il mouse diventano link (src/control/app/symbol_glue.rs).
        if key == crate::entity::keys::VK_CONTROL && self.finders_ctrl_down() {
            self.invalidate();
        }
        self.on_key_down(key);
        Reply::Handled
    }

    /// Tasto rilasciato: solo Ctrl interessa; il resto va al sistema (Alt per il menu, F10).
    pub(super) fn on_key_up(&mut self, key: u16) -> Reply {
        if key == crate::entity::keys::VK_CONTROL && self.explorer.ctrl_changed() {
            self.invalidate();
        }
        // Doppio Shift (Cerca file) e Ctrl rilasciato sui simboli (src/control/app/finder_hooks.rs).
        if self.finders_key_up(key) {
            self.invalidate();
        }
        Reply::Default
    }

    pub(super) fn on_char_event(&mut self, unit: u16, sys: bool) -> Reply {
        self.on_char(unit, sys);
        Reply::Handled
    }

    pub(super) fn send_input(&mut self, bytes: &[u8]) {
        if bytes.is_empty() {
            return;
        }
        self.note_input();
        if let Some(p) = self.focused_mut() {
            // Una conversazione non ha un programma a cui scrivere.
            let Some(term) = p.term_mut() else { return };
            term.vt.scroll_to_bottom();
            // Scrivere toglie la selezione (come negli altri terminali).
            term.vt.clear_selection();
            term.write(bytes);
            if p.state.as_deref() == Some("blocked") {
                p.infer.on_user_input();
            }
        }
    }

    /// Tasto premuto: lo prende il primo gestore che lo consuma, in quest'ordine di precedenza:
    /// trascinamenti in corso, popup (menu, «$env», scelta del workspace, launcher, Cerca),
    /// ricerca nel terminale, rinomina, pannelli (impostazioni, consumo, subagent, errori del
    /// browser), editor, prefisso `Ctrl+B`, scorciatoie dirette e infine il terminale.
    /// Restituisce se il tasto è stato consumato.
    pub(super) fn on_key_down(&mut self, vk: u16) -> bool {
        if self.hint_key(vk) {
            return true;
        }
        if self.key_drags(vk) {
            return true;
        }
        if self.key_paste_proposal(vk) {
            return true;
        }
        let Mods { ctrl, alt, shift, meta } = self.mods;
        let chord = Chord { ctrl, alt, shift, win: meta, vk };
        if self.key_popups(vk) || self.key_search(vk) || self.key_rename(vk) {
            return true;
        }
        if let Some(eaten) = self.key_panels(vk) {
            return eaten;
        }
        if self.key_editor(vk, chord) {
            return true;
        }
        if self.welcome_key(vk) {
            return true;
        }
        if let Some(eaten) = self.key_prefix(chord) {
            return eaten;
        }
        if let Some(eaten) = self.key_shortcuts(vk, chord) {
            return eaten;
        }
        self.key_terminal(vk, chord)
    }

    /// Caricamento SSH in corso (src/control/app/ssh_upload.rs); Esc annulla il trascinamento
    /// dell'intestazione di un terminale, di una voce dell'albero o di una tab dei documenti.
    fn key_drags(&mut self, vk: u16) -> bool {
        if self.upload_key(vk) {
            return true;
        }
        // Esc annulla il trascinamento dell'intestazione di un terminale (scambio).
        if vk == 0x1B && self.pane_drag_cancel() {
            self.eat_char();
            return true;
        }
        // Esc annulla il trascinamento di una voce dell'albero.
        if vk == 0x1B && self.explorer.dragging().is_some() {
            self.explorer.take_dragged();
            self.eat_char();
            self.invalidate();
            return true;
        }
        // Esc annulla il trascinamento di una tab dei documenti (prima che si stacchi).
        if vk == 0x1B && self.explorer.cancel_tab_drag() {
            self.eat_char();
            self.invalidate();
            return true;
        }
        false
    }

    /// Popup aperti: menu a comparsa, popover «$env», scelta del workspace, launcher e popup
    /// Cerca (anche il doppio Shift e le scorciatoie di ricerca), foglio delle scorciatoie.
    fn key_popups(&mut self, vk: u16) -> bool {
        // Modale di scelta dell'app da cui importare connessioni SQL/SSH.
        if self.import_picker.is_some() {
            self.import_picker_key(vk);
            self.eat_char();
            return true;
        }
        // Foglio delle scorciatoie aperto: Esc chiude, PgSu/PgGi e frecce scorrono; il testo del
        // filtro arriva dai caratteri in `on_char`.
        if self.shortcuts.is_some() {
            use crate::entity::keys::{VK_DOWN, VK_END, VK_ESCAPE, VK_HOME, VK_NEXT, VK_PRIOR, VK_UP};
            if matches!(vk, VK_ESCAPE | VK_PRIOR | VK_NEXT | VK_UP | VK_DOWN | VK_HOME | VK_END) {
                self.shortcuts_key(vk);
                self.eat_char();
            }
            return true;
        }
        // Menu a comparsa aperto: la tastiera è sua (i caratteri non arrivano al terminale).
        if let Some((m, _)) = self.menu.as_mut() {
            use crate::entity::keys::{VK_DOWN, VK_END, VK_ESCAPE, VK_HOME, VK_RETURN, VK_UP};
            // Elenco con ricerca: gli altri tasti arrivano come caratteri, per la ricerca.
            if m.has_search() && !matches!(vk, VK_ESCAPE | VK_RETURN | VK_UP | VK_DOWN | VK_HOME | VK_END) {
                return true;
            }
            let ev = m.key(vk);
            self.menu_event(ev);
            self.eat_char();
            return true;
        }
        // Popover «$env»: la tastiera va alle sue celle; i caratteri arrivano in on_char.
        if self.env.open {
            if !self.env_key(vk) {
                self.eat_char();
            }
            return true;
        }
        // Popup di scelta workspace: cattura la tastiera (frecce, Invio, Esc).
        if let Some(p) = self.ws_picker.as_mut() {
            let ev = p.key(vk);
            self.picker_event(ev);
            self.eat_char();
            return true;
        }
        // Launcher aperto: navigazione qui, il filtro arriva come carattere in on_char.
        if let Some(l) = self.launcher.as_mut() {
            use crate::entity::keys::{VK_DOWN, VK_END, VK_ESCAPE, VK_HOME, VK_NEXT, VK_PRIOR, VK_RETURN, VK_UP};
            if matches!(vk, VK_ESCAPE | VK_RETURN | VK_UP | VK_DOWN | VK_HOME | VK_END | VK_PRIOR | VK_NEXT) {
                let ev = l.key(vk);
                self.launcher_event(ev);
                self.eat_char();
            }
            return true;
        }
        // Ricerca nel workspace (src/control/app/finder_hooks.rs): popup aperti, doppio Shift,
        // find-file e find-in-files (anche con l'editor attivo).
        self.finders_key_down(vk)
    }

    /// Ricerca aperta (src/control/app/search.rs): navigazione qui, il testo arriva in on_char.
    fn key_search(&mut self, vk: u16) -> bool {
        if self.search.is_none() {
            return false;
        }
        match vk {
            0x1B => self.close_search(),
            0x0D => {
                if let Some(s) = self.search.as_mut() {
                    s.next();
                }
                self.scroll_to_match();
            }
            0x26 => {
                if let Some(s) = self.search.as_mut() {
                    s.prev();
                }
                self.scroll_to_match();
            }
            0x28 => {
                if let Some(s) = self.search.as_mut() {
                    s.next();
                }
                self.scroll_to_match();
            }
            0x08 => {
                if let Some(s) = self.search.as_mut() {
                    s.pop_char();
                }
                self.scroll_to_match();
            }
            _ => return true,
        }
        self.eat_char();
        self.invalidate();
        true
    }

    /// Rinomina in linea di un pane: la tastiera va all'intestazione; i caratteri arrivano in on_char.
    fn key_rename(&mut self, vk: u16) -> bool {
        if self.rename.is_none() {
            return false;
        }
        match vk {
            0x0D => self.commit_rename(),
            0x1B => self.rename = None,
            // Frecce, Home, Fine: tolgono la selezione (il cursore resta in fondo).
            0x23 | 0x24 | 0x25 | 0x27 => {
                if let Some(r) = self.rename.as_mut() {
                    r.deselect();
                }
                self.invalidate();
                return true;
            }
            _ => return true,
        }
        self.eat_char();
        self.invalidate();
        true
    }

    /// Pannelli che catturano la tastiera: impostazioni, consumo, dettaglio di un subagent,
    /// errori del browser. `Some(consumato)` se uno è aperto.
    fn key_panels(&mut self, vk: u16) -> Option<bool> {
        if self.settings.is_some() {
            return Some(self.settings_key(vk));
        }
        // Pannello consumo aperto: cattura la tastiera (Esc chiude, frecce scorrono).
        if self.usage_panel.is_open() {
            self.usage_panel.key(vk);
            self.eat_char();
            self.invalidate();
            return Some(true);
        }
        // Dettaglio di un subagent: Esc chiude, Invio apre il transcript.
        if self.subs.panel.is_open() {
            self.sub_panel_key(vk);
            self.eat_char();
            self.invalidate();
            return Some(true);
        }
        // Pannello errori browser: Esc chiude, Invio inoltra, Ctrl+C copia, frecce scorrono.
        if self.browser_errors.is_open() {
            match vk {
                0x1B => self.browser_errors.close(),
                0x0D => self.forward_errors(),
                0x43 if self.mods.ctrl => self.copy_browser_errors(),
                _ => self.browser_errors.key(vk),
            }
            self.eat_char();
            self.invalidate();
            return Some(true);
        }
        None
    }

    /// Editor attivo (src/boundary/ui/explorer): formattazione, tab dei documenti e tasti del
    /// file, tranne il prefix e le scorciatoie dell'app.
    fn key_editor(&mut self, vk: u16, chord: Chord) -> bool {
        // Tasti della finestra del prompt (src/control/app/prompt_keys_glue.rs), solo con la
        // tastiera lì: prima dell'editor e delle scorciatoie con gli stessi tasti.
        if !self.prefix && !self.keymap.is_prefix(chord) && self.explorer.prompt_focused() && self.prompt_window_key(chord) {
            self.eat_char();
            self.invalidate();
            return true;
        }
        // Formattazione del documento nell'editor (`format-document`, Ctrl+Shift+L di default):
        // prima dell'editor, che altrimenti scarterebbe la scorciatoia tra i Ctrl sconosciuti.
        if !self.prefix
            && self.keymap.direct(chord) == Some(Action::FormatDocument)
            && self.explorer.focus_editor()
        {
            self.run_action(Action::FormatDocument);
            self.eat_char();
            self.invalidate();
            return true;
        }
        // Foglio delle scorciatoie (F1 o la scorciatoia diretta configurata) e finestra del
        // prompt (scorciatoia globale configurabile): anche con l'editor attivo, che altrimenti
        // scarterebbe i tasti non suoi (l'F1 tra questi).
        if !self.prefix
            && let Some(a @ (Action::ShowShortcuts | Action::PromptWindow)) = self.keymap.direct(chord)
        {
            self.run_action(a);
            self.eat_char();
            self.invalidate();
            return true;
        }
        // Tab dei documenti del pannello dell'editor (`close-file-tab`, `next-file-tab`,
        // `prev-file-tab`, `open-to-side`: Ctrl+W, Ctrl+Tab, Ctrl+Shift+Tab, Ctrl+\ di default):
        // solo con il pannello attivo; altrimenti gli stessi tasti vanno al terminale.
        if !self.prefix
            && self.explorer.focus_editor()
            && let Some(a @ (Action::CloseFileTab | Action::NextFileTab | Action::PrevFileTab | Action::OpenToSide)) = self.keymap.direct(chord)
        {
            self.run_action(a);
            self.eat_char();
            return true;
        }
        // Editor attivo (src/boundary/ui/explorer): i tasti vanno al file, tranne il prefix e le scorciatoie dell'app.
        if !self.prefix
            && !self.keymap.is_prefix(chord)
            && let Some(eat) = self.explorer.key(vk)
        {
            if eat {
                self.eat_char();
            }
            // Menu aperto dalla tastiera (Shift+F10 sui risultati SQL).
            if let Some((menu, mx, my)) = self.explorer.take_menu() {
                self.open_menu(menu, MenuCtx::ApiForm, mx, my);
            }
            if let Some(msg) = self.explorer.take_status() {
                self.status_msg = msg;
            }
            self.relayout();
            return true;
        }
        false
    }

    /// Impostazioni (valide anche col prefix attivo), inizio del prefix (`Ctrl+B` di default) e
    /// accordi dopo il prefix. `Some(consumato)` se il tasto è del prefix.
    fn key_prefix(&mut self, chord: Chord) -> Option<bool> {
        // Impostazioni (Ctrl+, di default): scorciatoia diretta valida anche col prefix attivo.
        if self.keymap.direct(chord) == Some(Action::Settings) {
            self.run_action(Action::Settings);
            self.eat_char();
            return Some(true);
        }

        // Prefix (default Ctrl+B).
        if self.keymap.is_prefix(chord) && !self.prefix {
            self.prefix = true;
            self.eat_char();
            self.status_msg = self.keymap.hint();
            self.invalidate();
            return Some(true);
        }
        if self.prefix {
            // Accordi dopo il prefix (frecce, Alt+frecce, Ctrl+B...); i caratteri arrivano
            // come WM_CHAR (dipendono dal layout di tastiera).
            if let Some(a) = self.keymap.prefix_chord(chord) {
                self.prefix = false;
                self.status_msg.clear();
                self.run_action(a);
                self.eat_char();
                self.explorer.focus_editor();
                self.invalidate();
                return Some(true);
            }
            return Some(false);
        }
        None
    }

    /// Copy mode e scorciatoie dirette. `Some(consumato)` se il tasto è loro.
    fn key_shortcuts(&mut self, vk: u16, chord: Chord) -> Option<bool> {
        // Copy mode (src/control/app/selection.rs): i suoi tasti hanno la precedenza sulle scorciatoie.
        let sel = self.selection_key(vk);
        if sel == Some(true) {
            return Some(true);
        }
        // Scorciatoie dirette (copia/incolla, font, scrollback...). Quelle delle tab dei documenti
        // valgono solo con il pannello dell'editor attivo (sopra): qui il tasto va al terminale.
        if let Some(a) = self.keymap.direct(chord).filter(|a| !matches!(a, Action::CloseFileTab | Action::NextFileTab | Action::PrevFileTab | Action::OpenToSide)) {
            self.run_action(a);
            self.eat_char();
            return Some(true);
        }
        sel
    }

    /// Tasti per il terminale con il focus: `Shift+Invio`, Ctrl+S/Ctrl+X in win32-input-mode e
    /// tasti speciali codificati da libghostty-vt.
    fn key_terminal(&mut self, vk: u16, chord: Chord) -> bool {
        // Conversazione: i tasti sono del suo campo (src/control/app/chat_input_glue.rs).
        if let Some(eaten) = self.chat_key(chord) {
            return eaten;
        }
        let Chord { ctrl, alt, shift, .. } = chord;
        // `Shift+Invio`: a capo senza inviare (opzione `shift_enter`). Con il protocollo kitty attivo
        // lo codifica l'encoder (`CSI 13;2u`), altrimenti si mandano i byte scelti (`ESC CR`).
        let shift_enter = vk == crate::entity::keys::VK_RETURN && shift && !ctrl && !alt;
        if shift_enter {
            use crate::entity::config::ShiftEnterSeq;
            let Some(p) = self.focused_term() else { return false };
            let kitty = p.vt.terminal().kitty_keyboard_flags().is_ok_and(|f| !f.is_empty());
            if let ShiftEnterSeq::Bytes(b) = self.config.shift_enter.sequence(kitty) {
                self.send_input(b);
                self.eat_char();
                return true;
            }
        }
        // Ctrl+S e Ctrl+X in una ConPTY: da 0x13/0x18 nudi conhost non ricostruisce il tasto
        // (Claude Code li ignora), quindi si manda l'evento completo in win32-input-mode
        // (pressione e rilascio), come Windows Terminal. La sandbox Linux non è ConPTY.
        if ctrl && !alt && let Some(seq) = keys::win32_ctrl_seq(vk, shift) {
            if self.focused_term().is_some_and(|p| matches!(p.pty, PaneIo::Pty(_))) {
                self.send_input(&seq);
                self.eat_char();
                return true;
            }
        }
        // Tasti speciali codificati da libghostty-vt (rispetta app-cursor, kitty, ecc.).
        let Some(k) = (if shift_enter { Some(key::Key::Enter) } else { keys::special_key(vk, shift) }) else { return false };
        let mut mods = key::Mods::empty();
        if ctrl {
            mods |= key::Mods::CTRL;
        }
        if shift {
            mods |= key::Mods::SHIFT;
        }
        if alt {
            mods |= key::Mods::ALT;
        }
        let Some(p) = self.panes.get(&self.tabs[self.active].layout.focus).and_then(|p| p.term()) else { return false };
        let Ok(mut ev) = key::Event::new() else { return false };
        ev.set_action(key::Action::Press).set_key(k).set_mods(mods);
        self.encoder.set_options_from_terminal(p.vt.terminal());
        let mut out = Vec::new();
        if self.encoder.encode_to_vec(&ev, &mut out).is_ok() && !out.is_empty() {
            self.send_input(&out);
            // Il WM_CHAR generato (es. Tab, Esc, Enter) non va inviato due volte.
            self.eat_char();
            return true;
        }
        false
    }

    /// Esegue un comando della keymap (dopo il prefix o da scorciatoia diretta), smistato per
    /// gruppo. Il `match` elenca tutte le azioni: una nuova va assegnata a un gruppo.
    pub(super) fn run_action(&mut self, a: Action) {
        use Action as A;
        match a {
            A::SplitVertical
            | A::SplitHorizontal
            | A::FocusLeft
            | A::FocusRight
            | A::FocusUp
            | A::FocusDown
            | A::ResizeLeft
            | A::ResizeRight
            | A::ResizeUp
            | A::ResizeDown
            | A::Zoom
            | A::ClosePane
            | A::SwapPane
            | A::CopyMode
            | A::SendPrefix
            | A::CopySelection
            | A::CopyOrInterrupt
            | A::SelectAll
            | A::Search
            | A::Paste
            | A::FontBigger
            | A::FontSmaller
            | A::FontReset
            | A::ScrollPageUp
            | A::ScrollPageDown => self.pane_action(a),
            A::NewTab | A::NextTab | A::PrevTab | A::GotoTab(_) | A::CloseTab | A::Workspaces | A::Launcher | A::NewChat => self.workspace_action(a),
            A::Explorer
            | A::Settings
            | A::Usage
            | A::SidebarCollapse
            | A::SidebarHide
            | A::BrowserForwardNotes
            | A::BrowserErrors
            | A::BrowserOpenClipboard
            | A::BrowserAnnotate
            | A::FormatDocument
            | A::CloseFileTab
            | A::NextFileTab
            | A::PrevFileTab
            | A::FindFile
            | A::FindInFiles
            | A::OpenToSide
            | A::ShowShortcuts
            | A::PromptWindow
            | A::PromptSend
            | A::PromptPasteAndSend
            | A::PromptCopy
            | A::PromptCapture
            | A::PromptUndo
            | A::PromptPrevNote
            | A::PromptNextNote
            | A::PromptApplyNote => self.window_action(a),
        }
    }

    /// Azioni sui pane: split, focus, ridimensionamento, zoom, chiusura, scambio, copia e
    /// incolla, ricerca, grandezza del font, scrollback.
    fn pane_action(&mut self, a: Action) {
        let focus = |d: Dir, app: &mut App| {
            let before = app.tabs[app.active].layout.focus;
            if app.tabs[app.active].layout.focus_dir(d) {
                let after = app.tabs[app.active].layout.focus;
                app.tabs[app.active].layout.focus = before;
                app.set_focus(after);
            }
        };
        let resize = |d: Dir, app: &mut App| {
            app.tabs[app.active].layout.resize_focused(d, 0.05);
            app.relayout();
            app.save();
        };
        match a {
            Action::SplitVertical => self.split(Axis::Vertical),
            Action::SplitHorizontal => self.split(Axis::Horizontal),
            Action::FocusLeft => focus(Dir::Left, self),
            Action::FocusRight => focus(Dir::Right, self),
            Action::FocusUp => focus(Dir::Up, self),
            Action::FocusDown => focus(Dir::Down, self),
            Action::ResizeLeft => resize(Dir::Left, self),
            Action::ResizeRight => resize(Dir::Right, self),
            Action::ResizeUp => resize(Dir::Up, self),
            Action::ResizeDown => resize(Dir::Down, self),
            Action::Zoom => {
                self.tabs[self.active].layout.toggle_zoom();
                self.relayout();
            }
            Action::ClosePane => self.close_focused(),
            Action::SwapPane => {
                self.tabs[self.active].layout.swap_focused(true);
                self.relayout();
                self.save();
            }
            Action::CopyMode => self.enter_copy_mode(),
            Action::SendPrefix => {
                if let Some(b) = self.keymap.prefix_byte() {
                    self.send_input(&[b]);
                }
            }
            Action::CopySelection => {
                self.copy_selection();
            }
            Action::CopyOrInterrupt => {
                if !self.copy_selection() {
                    self.send_input(&[0x03]);
                }
            }
            Action::SelectAll => self.select_all(),
            Action::Search => self.open_search(),
            Action::Paste => self.paste(),
            Action::FontBigger | Action::FontSmaller | Action::FontReset => self.font_action(a),
            Action::ScrollPageUp | Action::ScrollPageDown => {
                let up = a == Action::ScrollPageUp;
                if self.chat_scroll_page(up) {
                    return;
                }
                if let Some(p) = self.focused_term_mut() {
                    let rows = p.vt.size().1 as isize;
                    p.vt.scroll(if up { -rows } else { rows });
                    p.vt.refresh();
                }
                self.invalidate();
            }
            _ => {}
        }
    }

    /// Font più grande, più piccolo o predefinito.
    fn font_action(&mut self, a: Action) {
        // Con un PDF attivo lo zoom è quello proprio del visualizzatore (10–800%,
        // Ctrl+0 adatta all'area) e non tocca editor, anteprima né configurazione.
        if self.explorer.pdf_active() {
            let z = match a {
                Action::FontBigger => self.explorer.zoom_pdf(true),
                Action::FontSmaller => self.explorer.zoom_pdf(false),
                _ => self.explorer.reset_pdf_zoom(),
            };
            if let Some(z) = z {
                let pct = format!("{:.0}", z * 100.0);
                self.status_msg = crate::entity::i18n::fill("zoom PDF: {}%", &[&pct]);
            }
            self.invalidate();
            return;
        }
        // Con un'immagine attiva lo zoom è quello proprio del visualizzatore (10–800%,
        // Ctrl+0 riadatta all'area) e non tocca editor, anteprima né configurazione.
        if self.explorer.image_active() {
            let z = match a {
                Action::FontBigger => self.explorer.zoom_image(true),
                Action::FontSmaller => self.explorer.zoom_image(false),
                _ => self.explorer.reset_image_zoom(),
            };
            if let Some(z) = z {
                self.status_msg = format!("zoom immagine: {:.0}%", z * 100.0);
            }
            self.invalidate();
            return;
        }
        // Col pannello dei file attivo lo zoom tocca solo il render del file (editor,
        // anteprima); il font dei terminali non cambia.
        if self.explorer.focus_editor() {
            let z = match a {
                Action::FontBigger => self.explorer.zoom() * 1.1,
                Action::FontSmaller => self.explorer.zoom() / 1.1,
                _ => 1.0,
            };
            self.explorer.set_zoom(z);
            self.status_msg = format!("zoom del file: {:.0}%", self.explorer.zoom() * 100.0);
            // È la stessa grandezza della riga «Testo dell'editor» delle impostazioni.
            self.config.editor_zoom = self.explorer.zoom();
            let _ = self.config.save();
            self.invalidate();
            return;
        }
        // Con una conversazione a fuoco cambia solo il suo testo; Ctrl+0 lo riporta a quello dei
        // terminali.
        if self.focused_chat().is_some() {
            self.set_chat_text(match a {
                Action::FontBigger => self.chat_text() + 1.0,
                Action::FontSmaller => (self.chat_text() - 1.0).max(1.0),
                _ => 0.0,
            });
            self.status_msg = crate::entity::i18n::fill("testo delle conversazioni: {} pt", &[&format!("{:.0}", self.chat_text())]);
            let _ = self.config.save();
            self.invalidate();
            return;
        }
        let size = match a {
            Action::FontBigger => self.renderer.font_size() + 1.0,
            Action::FontSmaller => self.renderer.font_size() - 1.0,
            _ => 11.0,
        };
        let _ = self.renderer.set_font_size(size);
        self.config.font_size = self.renderer.font_size();
        let _ = self.config.save();
        self.relayout();
    }

    /// Azioni sui workspace: nuovo, successivo, precedente, per numero, chiusura, scelta, launcher,
    /// nuova conversazione.
    fn workspace_action(&mut self, a: Action) {
        match a {
            Action::NewTab => self.new_tab(),
            Action::NextTab => {
                self.switch_tab((self.active + 1) % self.tabs.len());
                self.save();
            }
            Action::PrevTab => {
                self.switch_tab((self.active + self.tabs.len() - 1) % self.tabs.len());
                self.save();
            }
            Action::GotoTab(i) => {
                self.switch_tab(i as usize);
                self.save();
            }
            Action::CloseTab => self.close_tab(),
            Action::Workspaces => self.toggle_ws_picker(),
            Action::Launcher => self.open_launcher(),
            Action::NewChat => self.new_chat(),
            _ => {}
        }
    }

    /// Azioni su finestre e pannelli: explorer, impostazioni, consumo, colonna di sinistra,
    /// browser di debug, editor e tab dei documenti, Cerca.
    fn window_action(&mut self, a: Action) {
        match a {
            Action::Explorer => self.toggle_explorer(),
            Action::Settings => self.open_settings(),
            Action::Usage => self.usage_panel.toggle(),
            // Comprime/espande la sidebar, oppure la nasconde/mostra.
            Action::SidebarCollapse | Action::SidebarHide => {
                if a == Action::SidebarCollapse {
                    self.sidebar.toggle_collapse();
                } else {
                    self.sidebar.toggle_hidden();
                }
                let hint = self.keymap.sidebar_hint();
                self.status_msg = crate::entity::i18n::fill(
                    "sidebar {}  ·  {}",
                    &[crate::entity::i18n::tr(self.sidebar.label()), &hint],
                );
                self.relayout();
                self.save();
            }
            Action::BrowserForwardNotes => self.forward_notes(),
            Action::BrowserErrors => {
                self.browser_errors.toggle();
                self.invalidate();
            }
            Action::BrowserOpenClipboard => self.browser_open_clipboard(),
            Action::BrowserAnnotate => browser::toggle_annotation(),
            Action::FormatDocument => {
                self.explorer.format_doc();
                self.invalidate();
            }
            Action::CloseFileTab => {
                self.explorer.close_active_tab();
                self.relayout();
            }
            Action::NextFileTab | Action::PrevFileTab => {
                self.explorer.cycle_tab(a == Action::NextFileTab);
                self.relayout();
            }
            Action::FindFile => self.open_file_finder(),
            Action::FindInFiles => self.open_text_finder(),
            Action::OpenToSide => {
                self.explorer.open_to_side();
                self.relayout();
            }
            Action::ShowShortcuts => self.open_shortcuts(),
            Action::PromptWindow
            | Action::PromptSend
            | Action::PromptPasteAndSend
            | Action::PromptCopy
            | Action::PromptCapture
            | Action::PromptUndo
            | Action::PromptPrevNote
            | Action::PromptNextNote
            | Action::PromptApplyNote => self.prompt_action(a),
            _ => {}
        }
    }

    pub(super) fn on_char(&mut self, unit: u16, sys: bool) {
        if self.upload_blocks_input() {
            return;
        }
        // Modale di scelta dell'app di importazione: ignora i caratteri.
        if self.import_picker.is_some() {
            return;
        }
        // Foglio delle scorciatoie aperto: i caratteri vanno al filtro.
        if self.shortcuts.is_some() {
            if !sys && let Some(c) = char::from_u32(unit as u32) {
                self.shortcuts_char(c);
            }
            return;
        }
        // Popup di scelta workspace aperto: i caratteri non vanno da nessuna parte.
        if self.ws_picker.is_some() {
            return;
        }
        // Popover «$env»: i caratteri vanno alla cella con il fuoco.
        if self.env.open {
            if !sys && self.menu.is_none() && let Some(c) = char::from_u32(unit as u32) {
                self.env_char(c);
            }
            return;
        }
        // Editor delle connessioni SSH/SQL: i caratteri vanno al campo o alla ricerca.
        if let Some(p) = self.conn_page() {
            if !sys && let Some(c) = char::from_u32(unit as u32) {
                self.conn_char(p, c);
            }
            return;
        }
        // Editor attivo (src/boundary/ui/explorer): i caratteri vanno al file (anche le coppie surrogate).
        if self.rename.is_none() && self.settings.is_none() && self.menu.is_none() && self.launcher.is_none() && !self.finders_open() && !self.prefix && !sys && self.explorer.char_unit(unit) {
            self.invalidate();
            return;
        }
        // Il terminale riceve UTF-8: ricompone le coppie surrogate (emoji, caratteri CJK rari).
        let unit32 = match unit {
            0xD800..=0xDBFF => {
                self.high_surrogate = Some(unit);
                return;
            }
            0xDC00..=0xDFFF => match self.high_surrogate.take() {
                Some(hi) => 0x10000 + (((hi as u32) - 0xD800) << 10) + (unit as u32 - 0xDC00),
                None => return,
            },
            _ => {
                self.high_surrogate = None;
                unit as u32
            }
        };
        let Some(c) = char::from_u32(unit32) else { return };
        if let Some((m, _)) = self.menu.as_mut()
            && m.has_search()
        {
            if !sys && m.char(c) {
                self.invalidate();
            }
            return;
        }
        if !sys && self.finders_char(c) {
            return;
        }
        if let Some(l) = self.launcher.as_mut() {
            if !sys && l.char(c) {
                self.invalidate();
            }
            return;
        }
        // Ricerca aperta: il testo va al filtro (non al terminale).
        if self.search.is_some() {
            if !sys && !c.is_control() {
                if let Some(s) = self.search.as_mut() {
                    s.push_char(c);
                }
                self.scroll_to_match();
            }
            self.invalidate();
            return;
        }
        if let Some(r) = self.rename.as_mut() {
            if let RenameKey::None = r.on_char(c) {
                self.invalidate();
            }
            return;
        }
        if self.prefix {
            self.prefix = false;
            self.status_msg.clear();
            if let Some(a) = self.keymap.prefix_char(c) {
                self.run_action(a);
            }
            self.explorer.focus_editor();
            self.invalidate();
            return;
        }
        if self.copy_mode_char(c) {
            return;
        }
        if self.focused_chat().is_some() {
            // Alt+tasto e i caratteri di controllo (Ctrl+lettera) non sono testo.
            if !sys && !c.is_control() && !self.chat_card_char(c) {
                self.input_text(c.encode_utf8(&mut [0u8; 4]));
            }
            return;
        }
        let mut bytes = Vec::with_capacity(4);
        if sys {
            bytes.push(0x1b); // Alt+tasto
        }
        match c {
            '\u{8}' => bytes.push(0x7f), // Backspace
            _ => {
                let mut buf = [0u8; 4];
                bytes.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
            }
        }
        self.send_input(&bytes);
    }

    pub(super) fn paste(&mut self) {
        // In una conversazione file e immagini diventano allegati o menzioni (#248).
        if self.chat_paste() {
            return;
        }
        let Some(text) = clipboard::get_text() else { return };
        self.paste_text(&text);
    }

    /// Incolla `text` nel pane con focus, con bracketed paste se il programma lo richiede.
    /// In un pane agente e con un numero di righe sufficiente, prima propone in un
    /// popup sul pane di aprire il blocco in Prompt Cleaner (I-07, #139).
    pub(super) fn paste_text(&mut self, text: &str) {
        if self.config.proposes_paste(self.focused().is_some_and(|p| p.term().is_some() && p.app().is_some()), text) {
            let pane = self.tabs[self.active].layout.focus;
            self.paste_proposal = Some(PendingPaste { pane, text: text.to_string() });
            self.invalidate();
            return;
        }
        let pane = self.tabs[self.active].layout.focus;
        self.paste_to(pane, text, false);
    }

    /// Incolla `text` nel pane `pane`, anche se non ha il focus, con bracketed paste se il suo
    /// terminale lo richiede. Con `send` il testo parte come un solo messaggio: il blocco resta
    /// unito e un CR dopo la chiusura del bracketed paste lo invia, anche se ha molte righe.
    pub(super) fn paste_to(&mut self, pane: PaneId, text: &str, send: bool) {
        self.note_input();
        let Some(p) = self.panes.get_mut(&pane) else { return };
        let Some(term) = p.term_mut() else {
            self.chat_insert_pasted(pane, text);
            return;
        };
        let bracketed = term.vt.terminal().mode(Mode::BRACKETED_PASTE).unwrap_or(false);
        let bytes = paste_bytes(text, bracketed, send);
        term.vt.scroll_to_bottom();
        // Scrivere toglie la selezione (come negli altri terminali).
        term.vt.clear_selection();
        term.write(&bytes);
        if p.state.as_deref() == Some("blocked") {
            p.infer.on_user_input();
        }
    }

    /// Proposta all'incolla lungo: tasti modifica da soli (Ctrl, Shift, Alt, Win, Bloc Maiusc) non
    /// decidono; Esc incolla com'è e consuma il tasto; qualunque altro tasto incolla com'è e poi
    /// prosegue normalmente.
    fn key_paste_proposal(&mut self, vk: u16) -> bool {
        if self.paste_proposal.is_none() || is_modifier(vk) {
            return false;
        }
        // Il pane non è più a vista (altra tab, zoom, chiuso): la proposta decade senza incollare.
        if self.paste_proposal_view().is_none() {
            self.paste_proposal = None;
            return false;
        }
        self.resolve_paste_proposal(Choice::PasteAsIs);
        if vk == crate::entity::keys::VK_ESCAPE {
            self.eat_char();
            return true;
        }
        false
    }

    /// Esegue la scelta della proposta all'incolla lungo.
    pub(super) fn resolve_paste_proposal(&mut self, choice: Choice) {
        let Some(pending) = self.paste_proposal.take() else { return };
        match choice {
            Choice::PasteAsIs => self.paste_to(pending.pane, &pending.text, false),
            Choice::OpenInWindow => self.open_prompt_window_with_text(&pending.text, Some(pending.pane)),
        }
        self.invalidate();
    }

    /// Inoltra le note del browser di debug all'agente della shell attiva.
    pub(super) fn forward_notes(&mut self) {
        let notes = browser::notes_markdown();
        if notes.is_empty() {
            self.status_msg = "nessuna nota".to_string();
            self.invalidate();
            return;
        }
        self.paste_text(&notes);
    }

    /// Inoltra gli errori di console e rete del browser all'agente della shell attiva.
    pub(super) fn forward_errors(&mut self) {
        let errors = browser::console_errors();
        if errors.is_empty() {
            self.status_msg = "nessun errore".to_string();
            self.invalidate();
            return;
        }
        let text = errors.join("\r\n");
        self.paste_text(&text);
    }

    /// Copia gli errori di console e rete del browser negli appunti, con l'indirizzo della
    /// pagina come origine nel registro delle copie.
    pub(super) fn copy_browser_errors(&mut self) {
        let errors = browser::console_errors();
        if errors.is_empty() {
            self.status_msg = "nessun errore".to_string();
            self.invalidate();
            return;
        }
        let text = errors.join("\r\n");
        copy_provenance::record(&text, Origin::BrowserError { page: browser::current_url() });
        clipboard::set_text(&text);
        self.status_msg = "errori copiati".to_string();
        self.invalidate();
    }

    /// Apre il browser interno sull'URL negli appunti.
    pub(super) fn browser_open_clipboard(&mut self) {
        let Some(url) = clipboard::get_text() else { return };
        let url = url.trim();
        if url.is_empty() {
            return;
        }
        let cwd = self.focused().map(|p| p.cwd.clone()).unwrap_or_default();
        browser::open(url, &cwd);
    }

    /// `Ctrl+Shift+F`: apre la barra di ricerca sul pane con focus.
    pub(super) fn open_search(&mut self) {
        if self.chat_search_open() {
            return;
        }
        let rows = self.focused_term().map(|p| p.vt.screen_rows()).unwrap_or_default();
        self.search = Some(search::Search::new(rows));
        self.invalidate();
    }

    pub(super) fn close_search(&mut self) {
        self.chat_search_close();
        self.search = None;
        self.invalidate();
    }

    /// Porta il viewport sull'occorrenza corrente della ricerca.
    pub(super) fn scroll_to_match(&mut self) {
        if self.chat_search_apply() {
            return;
        }
        let Some((row, _)) = self.search.as_ref().and_then(|s| s.current()) else { return };
        if let Some(p) = self.focused_term_mut() {
            p.vt.scroll_to_row(row as usize);
            p.vt.refresh();
        }
    }
}

fn is_modifier(vk: u16) -> bool {
    matches!(vk, 0x10 | 0x11 | 0x12 | 0x14 | 0x5B | 0x5C | 0xA0 | 0xA1 | 0xA2 | 0xA3 | 0xA4 | 0xA5)
}

/// Byte di un incolla per il terminale: righe normalizzate a CR, ESC tolti e, con bracketed
/// paste, testo racchiuso fra i marcatori; con `send` un CR dopo il blocco lo invia come un
/// solo messaggio (per un testo su più righe serve il bracketed paste: altrimenti ogni riga è
/// un invio).
fn paste_bytes(text: &str, bracketed: bool, send: bool) -> Vec<u8> {
    let text = text.replace("\r\n", "\r").replace('\n', "\r");
    let mut bytes = Vec::with_capacity(text.len() + 13);
    if bracketed {
        bytes.extend_from_slice(b"\x1b[200~");
    }
    bytes.extend_from_slice(text.replace('\x1b', "").as_bytes());
    if bracketed {
        bytes.extend_from_slice(b"\x1b[201~");
    }
    if send {
        bytes.push(b'\r');
    }
    bytes
}

#[cfg(test)]
mod tests {
    use super::paste_bytes;

    #[test]
    fn plain_paste_keeps_old_encoding() {
        // Senza bracketed paste le righe diventano CR e non si aggiunge nulla.
        assert_eq!(paste_bytes("a\nb", false, false), b"a\rb");
        assert_eq!(paste_bytes("a\r\nb", false, false), b"a\rb");
        assert_eq!(paste_bytes("a\nb", false, false), b"a\rb");
        assert_eq!(paste_bytes("x", false, false), b"x");
    }

    #[test]
    fn strips_esc_and_keeps_content() {
        assert_eq!(paste_bytes("a\x1b[31mb", false, false), b"a[31mb");
        assert_eq!(paste_bytes("prima\r\nseconda\nterza", false, false), b"prima\rseconda\rterza");
    }

    #[test]
    fn bracketed_paste_wraps_multiline_as_one_block() {
        assert_eq!(paste_bytes("a\nb", true, false), b"\x1b[200~a\rb\x1b[201~");
    }

    #[test]
    fn send_adds_a_cr_after_the_block() {
        // Un testo su più righe con bracketed paste: un solo blocco e un solo invio dopo.
        assert_eq!(paste_bytes("riga 1\nriga 2\nriga 3", true, true), b"\x1b[200~riga 1\rriga 2\rriga 3\x1b[201~\r");
        // Una sola riga: il CR è dopo la chiusura, non dentro il blocco.
        assert_eq!(paste_bytes("ciao", true, true), b"\x1b[200~ciao\x1b[201~\r");
        // Senza bracketed paste l'invio è in coda al testo.
        assert_eq!(paste_bytes("ciao", false, true), b"ciao\r");
    }
}
