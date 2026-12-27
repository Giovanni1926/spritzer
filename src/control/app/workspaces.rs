//! Workspace: selettore e rettangoli dell'intestazione della colonna di sinistra, nuovo, chiusura,
//! cambio e rimozione di un workspace, ripristino e salvataggio della sessione.

use super::{App, STATUS_H, TAB_H, WS_BTN_W, WS_SEL_H, state_color};
use crate::boundary::system::persist::{self, Saved, SavedPane};
use crate::control::workspace::{self, Program, Tab};
use crate::entity::layout::{Layout, PaneId, Rect};
use crate::entity::onboarding::HintEvent;

impl App {
    /// Apre/chiude il popup di scelta del workspace (`Ctrl+B w` o pulsante nella barra):
    /// le righe sono quelle della vecchia sidebar (pallino, nome, cartella, shell e branch).
    pub(super) fn toggle_ws_picker(&mut self) {
        if self.ws_picker.is_some() {
            self.ws_picker = None;
            self.invalidate();
            return;
        }
        let (rows, map) = self.ws_rows();
        self.ws_picker_map = map;
        let active = self.ws_picker_map.iter().position(|i| *i == self.active).unwrap_or(0);
        let mut p = workspace::WsPicker::new(rows, active);
        let (w, h) = self.client_dip();
        p.open_at(6.0, TAB_H + WS_SEL_H + 2.0, (w, h - STATUS_H));
        self.ws_picker = Some(p);
        self.invalidate();
    }

    /// Rettangolo del selettore del workspace (in cima alla colonna sinistra; vuoto se la
    /// colonna non c'è).
    pub(super) fn ws_selector_rect(&self) -> Rect {
        let w = self.sidebar_w();
        if w > 0.0 && !self.sidebar.collapsed { Rect::new(0.0, TAB_H, w, WS_SEL_H) } else { Rect::new(0.0, 0.0, 0.0, 0.0) }
    }

    /// Riga «WORKSPACE» con il pulsante «/» (in cima alla finestra, accanto alle tab; in compressa resta
    /// la sola striscia col pulsante »).
    pub(super) fn ws_label_rect(&self) -> Rect {
        let w = self.sidebar_w();
        if w > 0.0 { Rect::new(0.0, 0.0, w, TAB_H) } else { Rect::new(0.0, 0.0, 0.0, 0.0) }
    }

    /// Larghezza della riga «WORKSPACE» che trascina la finestra: fino a «+» (niente in compressa,
    /// dove tutta la striscia è il pulsante »).
    pub(super) fn ws_label_drag_w(&self) -> f32 {
        if self.sidebar.collapsed { 0.0 } else { (self.ws_label_rect().w - 30.0 - WS_BTN_W).max(0.0) }
    }

    /// Riquadro con la lettera del workspace attivo nella striscia compressa (vuoto se la
    /// colonna non è compressa).
    pub(super) fn ws_letter_rect(&self) -> Rect {
        let w = self.sidebar_w();
        if w > 0.0 && self.sidebar.collapsed && !self.empty_state() {
            Rect::new((w - 28.0) / 2.0, TAB_H + 8.0, 28.0, 28.0)
        } else {
            Rect::new(0.0, 0.0, 0.0, 0.0)
        }
    }

    /// Zona del pulsante «/» nella riga WORKSPACE (a destra) o dell'intera striscia compressa.
    pub(super) fn ws_toggle_at(&self, x: f32, y: f32) -> bool {
        let r = self.ws_label_rect();
        if r.w <= 0.0 || !r.contains(x, y) {
            return false;
        }
        self.sidebar.collapsed || x >= r.x + r.w - 30.0
    }

    /// Pulsante «+» nella riga WORKSPACE, a sinistra del «/»: nuovo workspace.
    pub(super) fn ws_add_at(&self, x: f32, y: f32) -> bool {
        let r = self.ws_label_rect();
        r.w > 0.0 && !self.sidebar.collapsed && r.contains(x, y) && x >= r.x + r.w - 30.0 - WS_BTN_W && x < r.x + r.w - 30.0
    }

    /// «×» a destra del selettore: chiude il workspace attivo (non c'è con la schermata vuota).
    pub(super) fn ws_close_at(&self, x: f32, y: f32) -> bool {
        let r = self.ws_selector_rect();
        r.w > 0.0 && r.contains(x, y) && x >= r.x + r.w - WS_BTN_W - 4.0 && self.tabs[self.active].keep(|id| self.panes.contains_key(&id))
    }

    /// Ingranaggio del selettore, a sinistra della «×»: impostazioni del workspace attivo (vuoto
    /// con la schermata vuota).
    pub(super) fn ws_gear_rect(&self) -> Rect {
        let r = self.ws_selector_rect();
        if r.w <= 0.0 || self.empty_state() {
            return Rect::new(0.0, 0.0, 0.0, 0.0);
        }
        Rect::new(r.x + r.w - 2.0 * WS_BTN_W - 4.0, r.y, WS_BTN_W, r.h)
    }

    pub(super) fn ws_gear_at(&self, x: f32, y: f32) -> bool {
        let g = self.ws_gear_rect();
        g.w > 0.0 && g.contains(x, y)
    }

    /// Righe della scelta workspace, come nella vecchia sidebar: (righe, mappa riga → tab).
    pub(super) fn ws_rows(&self) -> (Vec<workspace::WsRow>, Vec<usize>) {
        let t = self.theme;
        let home = workspace::home();
        let mut map = Vec::new();
        let rows = self
            .tabs
            .iter()
            .enumerate()
            .filter(|(_, tab)| tab.keep(|id| self.panes.contains_key(&id)))
            .map(|(i, tab)| {
                map.push(i);
                let ids: Vec<PaneId> = tab.all_panes().into_iter().filter(|id| self.panes.contains_key(id)).collect();
                let urgent = workspace::urgent(ids.iter().filter_map(|id| self.panes.get(id).and_then(|p| p.state.as_deref())));
                workspace::WsRow {
                    name: tab.name.clone(),
                    folder: workspace::short_path(&tab.cwd, &home),
                    shells: ids.len(),
                    dot: state_color(t, urgent),
                    active: i == self.active,
                    branch: self.ws_branch(tab),
                }
            })
            .collect();
        (rows, map)
    }

    /// Esito di un evento sul popup workspace.
    pub(super) fn picker_event(&mut self, ev: workspace::PickerEvent) {
        match ev {
            workspace::PickerEvent::None => self.invalidate(),
            workspace::PickerEvent::Close => {
                self.ws_picker = None;
                self.invalidate();
            }
            workspace::PickerEvent::Choose(i) => {
                self.ws_picker = None;
                if let Some(t) = self.ws_picker_map.get(i).copied() {
                    self.switch_tab(t);
                    self.reveal_workspace_tree();
                    self.save();
                }
            }
            workspace::PickerEvent::Settings(i) => {
                self.ws_picker = None;
                if let Some(t) = self.ws_picker_map.get(i).copied() {
                    self.open_ws_settings(t);
                }
            }
            workspace::PickerEvent::CloseWs(i) => {
                self.ws_picker = None;
                if let Some(t) = self.ws_picker_map.get(i).copied() {
                    self.close_workspace(t);
                }
                self.invalidate();
            }
        }
    }

    /// Alla scelta di un workspace l'albero dei suoi file deve vedersi subito: explorer acceso e
    /// colonna di sinistra visibile e non compressa (la radice segue il workspace nel `paint`).
    pub(super) fn reveal_workspace_tree(&mut self) {
        if !self.explorer.visible {
            self.toggle_explorer();
        }
        self.sidebar.hidden = false;
        self.sidebar.collapsed = false;
        self.relayout();
    }

    /// Mostra/nasconde l'explorer (Ctrl+B e, pulsante ☰ nella barra delle tab).
    pub(super) fn toggle_explorer(&mut self) {
        self.explorer.toggle();
        self.config.explorer = self.explorer.visible;
        let _ = self.config.save();
        self.relayout();
    }

    /// Alla chiusura: se qualche agente sta ancora lavorando chiede conferma con un popup nel
    /// tema dell'app. true = si può chiudere.
    pub(super) fn confirm_close(&self) -> bool {
        let ids: Vec<PaneId> = self.panes.keys().copied().collect();
        self.confirm_busy(&ids, "Chiudere spritzer?", "Chiudi", |what| {
            crate::entity::i18n::fill("{}\n\nChiudere spritzer comunque? Le shell e gli agenti verranno chiusi.", &[what])
        })
    }

    /// Nessun workspace (né terminali): la finestra resta aperta vuota (schermata vuota). Un
    /// workspace senza terminali non è la schermata vuota.
    pub(super) fn empty_state(&self) -> bool {
        !self.tabs.iter().any(|t| t.keep(|id| self.panes.contains_key(&id)))
    }

    /// Il workspace attivo esiste ma non ha terminali vivi.
    pub(super) fn active_without_terminals(&self) -> bool {
        let tab = &self.tabs[self.active];
        tab.is_real() && !tab.has_live(|id| self.panes.contains_key(&id))
    }

    /// Tab segnaposto per la schermata vuota: nessun processo, layout con un id senza pane.
    pub(super) fn new_placeholder(&mut self) {
        self.tabs.clear();
        self.active = 0;
        let id = self.alloc_id();
        self.tabs.push(Tab::new(String::new(), Layout::new(id), String::new()));
    }

    /// Ricrea workspace e layout da `layout.json`, con un processo nuovo in ogni pane.
    pub(super) fn restore(&mut self) -> bool {
        let Some(saved) = persist::path().and_then(|p| persist::load_from(&p)) else { return false };
        let home = workspace::home();
        let usable = |c: &str| !c.is_empty() && std::path::Path::new(c).is_dir();
        // Prima tutti gli id, così i pane nuovi non collidono con quelli salvati.
        for tab in &saved.tabs {
            for id in tab.all_panes() {
                self.next_id = self.next_id.max(id.0 + 1);
            }
        }
        self.chat_purge(saved.panes.values().filter_map(|p| p.chat.clone()).collect());
        let mut restored = Vec::new();
        for mut tab in saved.tabs {
            let ws_key = tab.key.clone();
            for id in tab.all_panes() {
                // Foglia senza terminale salvato: workspace vuoto (o segnaposto), nessun processo.
                let Some(pane) = saved.panes.get(&id.0.to_string()).cloned() else { continue };
                let cwd = [pane.cwd.as_str(), tab.cwd.as_str()].into_iter().find(|c| usable(c)).unwrap_or(&home).to_string();
                let started = match (pane.program, pane.chat) {
                    (Program::Chat(engine), Some(file)) => {
                        self.chat_open_pane(id, cwd, engine, Some(&file));
                        Ok(())
                    }
                    (program, None) => self.spawn_pane(id, &cwd, program),
                    // Terminale aperto da una conversazione (#255).
                    (program, Some(file)) => self.spawn_pane(id, &cwd, program.clone()).map(|()| self.chat_keep_back(id, &program, file)),
                };
                match started {
                    Ok(()) => crate::boundary::cli::mcp::terminal_bind_pane(id.0, &ws_key),
                    Err(e) => self.status_msg = crate::entity::i18n::fill("riapertura: {}", &[&e]),
                }
            }
            // Via i terminali non ripartiti; il workspace resta se è vero, anche senza terminali.
            let placeholder = self.alloc_id();
            if tab.settle_restored(|id| self.panes.contains_key(&id), placeholder) {
                let first = self.panes.get(&tab.layout.panes()[0]).map(|p| p.cwd.clone());
                workspace::fill_cwd(&mut tab, first.as_deref(), &home);
                restored.push(tab);
            }
        }
        if restored.is_empty() {
            return false;
        }
        self.active = saved.active.min(restored.len() - 1);
        self.sidebar = workspace::SidebarState { hidden: !saved.sidebar, ..saved.sidebar_ui };
        self.tabs = restored;
        self.names = saved
            .names
            .into_iter()
            .filter_map(|(k, n)| k.parse::<u32>().ok().map(|i| (PaneId(i), n)))
            .filter(|(id, _)| self.panes.contains_key(id))
            .collect();
        self.save();
        true
    }

    pub(super) fn save(&mut self) {
        self.chat_draft_flush();
        let Some(path) = persist::path() else { return };
        let keep: Vec<usize> = self
            .tabs
            .iter()
            .enumerate()
            .filter(|(_, t)| t.keep(|id| self.panes.contains_key(&id)))
            .map(|(i, _)| i)
            .collect();
        let tabs: Vec<Tab> = keep.iter().map(|i| self.tabs[*i].clone()).collect();
        let active = keep.iter().position(|i| *i == self.active).unwrap_or(0);
        let saved = Saved {
            v: persist::VERSION,
            tabs,
            active,
            sidebar: !self.sidebar.hidden,
            sidebar_ui: self.sidebar,
            panes: self
                .panes
                .iter()
                .filter(|(_, p)| !p.chat().is_some_and(|c| c.is_delegate()))
                .map(|(id, p)| (id.0.to_string(), SavedPane { cwd: p.cwd.clone(), program: p.program.persisted(), chat: p.chat().and_then(|c| c.file.id()).or_else(|| p.back.as_ref().and_then(|b| b.file.as_deref())).map(str::to_string) }))
                .collect(),
            names: self.names.iter().map(|(id, n)| (id.0.to_string(), n.clone())).collect(),
        };
        if let Err(e) = persist::save_to(&path, &saved) {
            self.status_msg = crate::entity::i18n::fill("salvataggio layout: {}", &[&e.to_string()]);
        }
    }

    /// Toglie la tab `t` (i suoi terminali devono essere già chiusi): chiude i file se era
    /// l'attiva, propone la rimozione del worktree, sistema l'indice attivo; se non resta nessun
    /// workspace la finestra resta aperta, vuota (segnaposto senza pane).
    pub(super) fn drop_workspace(&mut self, t: usize) {
        let was_active = t == self.active;
        let closed = self.tabs.remove(t);
        if was_active {
            self.explorer.close_documents();
        }
        self.workspace_closed(&closed);
        if !self.tabs.iter().any(|tab| tab.keep(|id| self.panes.contains_key(&id))) {
            self.new_placeholder();
        } else if self.active >= self.tabs.len() || self.active > t {
            self.active = self.active.saturating_sub(1).min(self.tabs.len() - 1);
        }
        if was_active {
            self.restore_workspace_doc();
            if let Some(p) = self.focused() {
                p.focus_event(true);
            }
            for id in self.tabs[self.active].layout.panes() {
                if let Some(p) = self.panes.get_mut(&id) {
                    p.refresh();
                }
            }
        }
    }

    /// Chiude il workspace `t` con tutti i suoi terminali (× nella scelta workspace o nel
    /// selettore, Ctrl+B &). Se un agente al suo interno sta lavorando chiede conferma; se è il
    /// workspace attivo prima salva o scarta i file modificati.
    pub(super) fn close_workspace(&mut self, t: usize) {
        let Some(tab) = self.tabs.get(t) else { return };
        if !tab.keep(|id| self.panes.contains_key(&id)) {
            return;
        }
        let ids = tab.all_panes();
        let name = tab.name.clone();
        let ok = self.confirm_busy(&ids, "Chiudere il workspace?", "Chiudi", |what| {
            crate::entity::i18n::fill("{}\n\nChiudere il workspace «{}» comunque? I suoi terminali verranno chiusi.", &[what, &name])
        });
        if !ok || (t == self.active && !self.explorer.confirm_all()) {
            return;
        }
        // Un avviso solo per le code dei prompt di tutti i terminali.
        self.prompt_queue_on_panes_closed(&ids);
        self.prompt_microplan_on_panes_closed(&ids);
        for id in ids {
            self.prompt_controls_forget(id);
            crate::boundary::cli::mcp::terminal_unbind_pane(id.0);
            self.chat_closed(id);
            self.chat_back_closed(id);
            self.names.remove(&id);
            if self.rename.as_ref().is_some_and(|r| r.id == id) {
                self.rename = None;
            }
            // Il drop di PaneState termina il processo e chiude la pseudo console.
            self.panes.remove(&id);
        }
        self.drop_workspace(t);
        self.relayout();
        self.update_title();
        self.save();
    }

    /// Nuovo workspace: finestra di scelta della cartella, poi il workspace nasce subito, vuoto
    /// (il terminale si apre con il `+` della barra delle tab).
    pub(super) fn ask_new_workspace(&mut self) {
        let start = Some(self.tabs[self.active].cwd.clone()).filter(|c| !c.is_empty()).unwrap_or_else(workspace::home);
        if let Some(folder) = self.win.pick_folder(crate::entity::i18n::tr("Nuovo workspace: scegli la cartella"), &start) {
            self.new_workspace(folder, None);
            self.tag_new_workspace();
            self.invalidate();
        }
    }

    /// Nuovo workspace nella cartella del pane attivo (Ctrl+B c).
    pub(super) fn new_tab(&mut self) {
        let cwd = self.focused().map(|p| p.cwd.clone()).filter(|c| !c.is_empty()).unwrap_or_else(workspace::home);
        self.new_workspace(cwd, Some(Program::Shell));
    }

    /// Nuovo workspace in `cwd` con un terminale che avvia `program`, o senza terminali (`None`).
    pub(super) fn new_workspace(&mut self, cwd: String, program: Option<Program>) {
        let id = self.alloc_id();
        let is_agent = program.as_ref().is_some_and(|p| p.app().is_some());
        let started = match program {
            Some(p) => self.spawn_pane(id, &cwd, p),
            None => Ok(()),
        };
        match started {
            Ok(()) => {
                self.tabs.retain(|t| t.keep(|id| self.panes.contains_key(&id)));
                let names: Vec<&str> = self.tabs.iter().map(|t| t.name.as_str()).collect();
                let name = workspace::default_name(&cwd, &names);
                self.tabs.push(Tab::new(name, Layout::new(id), cwd));
                if self.panes.contains_key(&id) {
                    let key = self.tabs.last().map(|t| t.key.clone()).unwrap_or_default();
                    crate::boundary::cli::mcp::terminal_bind_pane(id.0, &key);
                }
                self.switch_tab(self.tabs.len() - 1);
                self.reveal_workspace_tree();
                self.save();
                if is_agent {
                    self.fire_hint(HintEvent::FirstAgent);
                }
                self.fire_hint(HintEvent::SecondWorkspace);
            }
            Err(e) => self.status_msg = crate::entity::i18n::fill("nuovo workspace: {}", &[&e]),
        }
    }

    /// Rende attivo il workspace `idx` (unico punto in cui cambia il workspace attivo da azione
    /// dell'utente). Le tab dei documenti aperte nell'explorer che non stanno nella cartella del
    /// nuovo workspace si chiudono (prima si chiede se salvare quelle modificate: annullando il
    /// cambio non avviene); il workspace che si lascia ricorda tutte le sue tab (con la vista e
    /// quella a vista) e quelle ricordate dal nuovo si riaprono. False se il cambio è annullato.
    pub(super) fn switch_tab(&mut self, idx: usize) -> bool {
        if idx >= self.tabs.len() {
            return false;
        }
        self.explorer.release_keyboard();
        if idx != self.active {
            let docs = self.explorer.doc_set();
            let root = self.tabs[idx].cwd.clone();
            if !self.explorer.put_away_outside(std::path::Path::new(&root)) {
                return false;
            }
            if let Some(old) = self.tabs.get_mut(self.active) {
                old.remember_docs(docs);
            }
        }
        if let Some(p) = self.focused() {
            p.focus_event(false);
        }
        self.active = idx;
        if let Some(p) = self.focused() {
            p.focus_event(true);
        }
        for id in self.tabs[idx].layout.panes() {
            if let Some(p) = self.panes.get_mut(&id) {
                p.refresh();
            }
        }
        self.restore_workspace_doc();
        self.relayout();
        self.update_title();
        true
    }

    /// Riapre nell'explorer le tab ricordate dal workspace attivo (quelle non già aperte e i cui
    /// file esistono ancora) e rimette a vista quella che lo era.
    pub(super) fn restore_workspace_doc(&mut self) {
        // Codifica predefinita del workspace prima di riaprire i suoi documenti.
        self.apply_ws_encoding();
        let root = self.tabs[self.active].cwd.clone();
        let docs = self.tabs[self.active].take_docs();
        if !docs.is_empty() {
            self.explorer.restore_docs(&docs, std::path::Path::new(&root));
        }
    }

    pub(super) fn close_tab(&mut self) {
        self.close_workspace(self.active);
    }
}
