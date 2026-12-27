//! Agenti del progetto nella schermata «Nuova conversazione» (#260): lettura di
//! `.spritzer/agents.json`, interruttori, accettazione, modulo e salvataggio.
//!
//! Le viste sono `boundary/ui/chat/new_chat/project_agents.rs` e `boundary/ui/chat/agent_form.rs`,
//! il disco `boundary/system/project_agents.rs`.

use super::App;
use super::menus::MenuCtx;
use super::panes::PaneState;
use crate::boundary::platform::clipboard;
use crate::boundary::platform::window::PromptColors;
use crate::boundary::system::project_agents::{self as disk, Change, Loaded};
use crate::boundary::system::trust;
use crate::boundary::ui::chat::agent_form::{self, AgentForm, Outcome};
use crate::boundary::ui::chat::new_chat::{Panel, ProjectTarget, Row};
use crate::boundary::ui::chat::picker::{self, Entry};
use crate::entity::chat::project_agents::{Book, ProjectAgent, engine_id, visible};
use crate::entity::chat::{AgentOptions, Engine};
use crate::entity::chat::options::Catalog;
use crate::entity::i18n::{fill, tr};
use crate::entity::keymap::Chord;
use crate::entity::layout::PaneId;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

/// Ogni quanto si guarda se il file è cambiato fuori da Spritzer.
const CHECK_EVERY: Duration = Duration::from_secs(1);
const VK_V: u16 = 0x56;

/// Agenti del progetto visti da una conversazione.
#[derive(Default)]
pub(super) struct Project {
    /// Il file e le accettazioni come sono mostrati.
    loaded: Loaded,
    book: Book,
    key: Option<String>,
    /// Nomi spenti in questa conversazione.
    pub(super) off: BTreeSet<String>,
    checked: Option<Instant>,
    stamp: Option<(Option<SystemTime>, u64)>,
    /// Il file com'era quando si è aperto il modulo, e il posto dell'agente modificato.
    editing: Option<(Loaded, Option<usize>)>,
}

/// Inverte l'interruttore `name`: un agente nuovo parte acceso, quindi si ricorda solo lo spento.
fn flipped(off: &mut BTreeSet<String>, name: &str) {
    if !off.remove(name) {
        off.insert(name.to_string());
    }
}

impl Project {
    /// Rilegge se non lo ha ancora fatto o se il file è cambiato.
    pub(super) fn refresh(&mut self, root: &Path) {
        if self.checked.is_some_and(|c| c.elapsed() < CHECK_EVERY) {
            return;
        }
        let stamp = disk::stamp(root);
        if self.checked.is_none() || stamp != self.stamp {
            self.loaded = disk::load(root);
            self.book = disk::load_book(disk::book_path().as_deref());
            self.key = trust::folder_key(root);
            self.stamp = stamp;
        }
        self.checked = Some(Instant::now());
    }

    fn agent(&self, i: usize) -> Option<&ProjectAgent> {
        self.loaded.parsed.agents.get(i).map(|l| &l.agent)
    }
}

pub(super) fn panel(project: &Project) -> Panel {
    let rows = project.loaded.parsed.agents.iter().map(|l| {
        let a = &l.agent;
        Row {
            name: a.name.clone(),
            engine: a.engine.name().to_string(),
            model: a.model.clone().unwrap_or_default(),
            effort: a.effort.clone().unwrap_or_default(),
            // Il contenuto esatto: ciò che non si vedrebbe è scritto per codice.
            goal: visible(&a.goal),
            accepted: project.key.as_deref().is_some_and(|k| project.book.accepted(k, a)),
            on: !project.off.contains(&a.name),
        }
    });
    Panel {
        rows: rows.collect(),
        problems: project.loaded.parsed.problems.iter().map(|p| fill("riga {}: {}", &[&p.line.to_string(), &p.reason])).collect(),
        broken: project.loaded.parsed.broken,
    }
}

/// Elenco aperto da un campo del modulo.
pub(super) struct Picked {
    pane: PaneId,
    field: u32,
    values: Vec<String>,
}

/// Voci di un campo del modulo: `(valore, nome, dettaglio)`.
fn choices(field: u32, model: &str, declared: Option<&AgentOptions>) -> Vec<(String, String, String)> {
    let default = || (String::new(), tr("Predefinito").to_string(), String::new());
    let models = declared.map(|o| o.models.as_slice()).unwrap_or_default();
    match field {
        agent_form::ENGINE => [Engine::Claude, Engine::Codex, Engine::Copilot, Engine::Opencode, Engine::Antigravity]
            .into_iter()
            .map(|e| (engine_id(e).to_string(), e.name().to_string(), String::new()))
            .collect(),
        agent_form::MODEL => std::iter::once(default())
            .chain(models.iter().map(|m| {
                let name = if m.name.is_empty() { m.id.clone() } else { m.name.clone() };
                (m.id.clone(), name, m.provider.clone().unwrap_or_default())
            }))
            .collect(),
        agent_form::EFFORT => {
            // I livelli del modello scelto; senza modello noto, quelli di tutti.
            let chosen: Vec<_> = models.iter().filter(|m| m.id == model).collect();
            let from = if chosen.is_empty() { models.iter().collect() } else { chosen };
            let mut out = vec![default()];
            for e in from.iter().flat_map(|m| &m.efforts) {
                if !out.iter().any(|(id, ..)| *id == e.id) {
                    out.push((e.id.clone(), e.name.clone(), String::new()));
                }
            }
            out
        }
        _ => Vec::new(),
    }
}

impl App {
    /// La conversazione, il modulo aperto e la cartella.
    fn agent_form_mut(&mut self, id: PaneId) -> Option<&mut AgentForm> {
        self.chat_mut(id)?.view.start.form.as_deref_mut()
    }

    fn project_root(&self, id: PaneId) -> Option<PathBuf> {
        self.panes.get(&id).map(|p| PathBuf::from(&p.cwd))
    }

    /// Tutte le conversazioni rileggono al prossimo disegno.
    fn project_stale(&mut self) {
        for p in self.panes.values_mut() {
            if let Some(chat) = p.chat_mut() {
                chat.start.project.checked = None;
            }
        }
        self.invalidate();
    }

    pub(super) fn project_press(&mut self, id: PaneId, target: ProjectTarget) {
        match target {
            ProjectTarget::Toggle(i) => self.project_toggle(id, i),
            ProjectTarget::Accept(i) => self.project_accept(id, i),
            ProjectTarget::Delete(i) => self.project_delete(id, i),
            ProjectTarget::Edit(i) => self.project_open_form(id, Some(i)),
            ProjectTarget::Add => self.project_open_form(id, None),
            ProjectTarget::Form => {}
        }
    }

    /// L'interruttore vale per questa conversazione e per quelle nuove del suo workspace.
    fn project_toggle(&mut self, id: PaneId, i: usize) {
        let Some(chat) = self.chat_mut(id) else { return };
        let Some(name) = chat.start.project.agent(i).map(|a| a.name.clone()) else { return };
        let off = &mut chat.start.project.off;
        flipped(off, &name);
        let off = off.clone();
        self.project_remember(id, off);
        self.delegate_refresh_slot(id);
    }

    fn project_remember(&mut self, id: PaneId, off: BTreeSet<String>) {
        if let Some(i) = self.tabs.iter().position(|t| t.layout.contains(id) || t.parked.contains(&id)) {
            self.tabs[i].settings.agents_off = off;
            self.save();
        }
    }

    /// Accetta ciò che è mostrato, non ciò che il file dice adesso.
    fn project_accept(&mut self, id: PaneId, i: usize) {
        let Some(chat) = self.chat_mut(id) else { return };
        let project = &chat.start.project;
        let (Some(agent), Some(key)) = (project.agent(i).cloned(), project.key.clone()) else { return };
        if let Err(e) = disk::change_book(disk::book_path().as_deref(), |b| b.accept(&key, &agent)) {
            self.status_msg = fill("Non riesco a salvare l'accettazione: {}", &[&e.to_string()]);
        }
        self.project_stale();
    }

    fn project_delete(&mut self, id: PaneId, i: usize) {
        let Some(root) = self.project_root(id) else { return };
        let Some(chat) = self.chat_mut(id) else { return };
        let project = &chat.start.project;
        let Some(listed) = project.loaded.parsed.agents.get(i) else { return };
        let (index, name) = (listed.index, listed.agent.name.clone());
        let (loaded, key, mut off) = (project.loaded.clone(), project.key.clone(), project.off.clone());
        let t = self.theme;
        let colors = PromptColors { bg: t.mantle, fg: t.fg, muted: t.muted, field: t.surface, accent: t.accent, warn: t.warn, err: t.err };
        let text = fill("«{}» viene tolto da .spritzer/agents.json.", &[&name]);
        if !self.win.confirm(tr("Eliminare l'agente?"), &text, tr("Elimina"), colors) {
            return;
        }
        match disk::save(&root, &loaded, &Change::Delete { index }) {
            Ok(()) => {
                if let Some(key) = key {
                    let _ = disk::change_book(disk::book_path().as_deref(), |b| b.forget(&key, &name));
                }
                // Un agente con lo stesso nome aggiunto poi è nuovo e parte acceso.
                off.remove(&name);
                if let Some(chat) = self.chat_mut(id) {
                    chat.start.project.off.remove(&name);
                }
                self.project_remember(id, off);
                self.delegate_refresh_slot(id);
            }
            Err(e) => self.status_msg = e,
        }
        self.project_stale();
    }

    fn project_open_form(&mut self, id: PaneId, i: Option<usize>) {
        let Some(chat) = self.chat_mut(id) else { return };
        let project = &mut chat.start.project;
        let listed = i.and_then(|i| project.loaded.parsed.agents.get(i));
        if i.is_some() && listed.is_none() {
            return;
        }
        let was = listed.map(|l| l.agent.clone());
        project.editing = Some((project.loaded.clone(), listed.map(|l| l.index)));
        chat.view.start.form = Some(Box::new(AgentForm::new(was)));
    }

    fn project_close_form(&mut self, id: PaneId) {
        if let Some(chat) = self.chat_mut(id) {
            chat.view.start.form = None;
            chat.start.project.editing = None;
        }
    }

    fn project_save_form(&mut self, id: PaneId) {
        let Some(root) = self.project_root(id) else { return };
        let Some(chat) = self.chat_mut(id) else { return };
        let Some(form) = chat.view.start.form.as_mut() else { return };
        form.commit();
        let agent = form.values.agent();
        let Some((loaded, index)) = chat.start.project.editing.clone() else { return };
        let change = match index {
            Some(index) => Change::Update { index, agent: agent.clone() },
            None => Change::Add(agent.clone()),
        };
        if let Err(e) = disk::save(&root, &loaded, &change) {
            form.error = Some(e);
            return;
        }
        let old = index.and_then(|i| loaded.parsed.agents.iter().find(|l| l.index == i)).map(|l| l.agent.name.clone());
        // Ciò che si scrive da qui è accettato; il nome di prima non lo è più.
        let accepted = trust::folder_key(&root).map(|key| {
            disk::change_book(disk::book_path().as_deref(), |b| {
                if let Some(old) = &old {
                    b.forget(&key, old);
                }
                b.accept(&key, &agent);
            })
        });
        // Un agente nuovo parte acceso; uno rinominato resta com'era.
        let off = &mut chat.start.project.off;
        let was_off = old.as_ref().is_some_and(|o| off.remove(o));
        off.remove(&agent.name);
        if was_off {
            off.insert(agent.name.clone());
        }
        let off = off.clone();
        if let Some(Err(e)) = accepted {
            self.status_msg = fill("Non riesco a salvare l'accettazione: {}", &[&e.to_string()]);
        }
        self.project_remember(id, off);
        self.delegate_refresh_slot(id);
        self.project_close_form(id);
        self.project_stale();
    }

    fn agent_form_outcome(&mut self, id: PaneId, outcome: Outcome) {
        match outcome {
            Outcome::None | Outcome::Char => {}
            Outcome::Drop(field) => self.agent_form_list(id, field),
            Outcome::Save => self.project_save_form(id),
            Outcome::Close => self.project_close_form(id),
        }
        self.invalidate();
    }

    /// Tasto con la tastiera nel modulo: `None` se non è lì, altrimenti se è consumato (i
    /// caratteri arrivano con `WM_CHAR`).
    pub(super) fn agent_form_key(&mut self, id: PaneId, chord: Chord) -> Option<bool> {
        let form = self.agent_form_mut(id).filter(|f| f.active)?;
        if chord.win || (0x10..=0x12).contains(&chord.vk) {
            return Some(false);
        }
        let outcome = if chord.ctrl && !chord.alt && chord.vk == VK_V {
            if let Some(text) = clipboard::get_text() {
                form.insert(&text);
            }
            Outcome::None
        } else {
            form.key(chord.vk, chord.ctrl, chord.shift, chord.alt)
        };
        if outcome == Outcome::Char {
            self.invalidate();
            return Some(false);
        }
        self.eat_char();
        self.agent_form_outcome(id, outcome);
        Some(true)
    }

    /// Testo scritto mentre la tastiera è nel modulo.
    pub(super) fn agent_form_insert(&mut self, id: PaneId, text: &str) -> bool {
        let Some(form) = self.agent_form_mut(id).filter(|f| f.active) else { return false };
        form.insert(text);
        self.invalidate();
        true
    }

    pub(super) fn agent_form_press(&mut self, id: PaneId, x: f32, y: f32) {
        let shift = self.mods.shift;
        let Some(p) = self.panes.get_mut(&id) else { return };
        let Some(form) = p.chat_mut().and_then(|c| c.view.start.form.as_mut()) else { return };
        let outcome = form.click(&self.renderer, x, y, shift);
        self.agent_form_outcome(id, outcome);
    }

    fn agent_form_list(&mut self, id: PaneId, field: u32) {
        let catalog: &Catalog = &self.chat_catalog;
        let Some(chat) = self.panes.get(&id).and_then(PaneState::chat) else { return };
        let Some(form) = &chat.view.start.form else { return };
        let (Some(rect), v) = (form.field_rect(field), &form.values) else { return };
        let current = match field {
            agent_form::ENGINE => engine_id(v.engine),
            agent_form::MODEL => &v.model,
            _ => &v.effort,
        };
        let list = choices(field, &v.model, catalog.get(&v.engine));
        let entries: Vec<Entry> = list.iter().map(|(value, label, detail)| Entry { label: label.clone(), detail: detail.clone(), current: value == current }).collect();
        let values = list.into_iter().map(|(value, ..)| value).collect();
        let menu = picker::menu(&entries, "Cerca un modello", "Elenco non ancora disponibile");
        self.open_menu(menu, MenuCtx::AgentField(Picked { pane: id, field, values }), rect.x, rect.y + rect.h);
    }

    /// Voce scelta nell'elenco (`id` = posizione più uno).
    pub(super) fn agent_form_chosen(&mut self, picked: Picked, id: u32) {
        let Some(value) = (id as usize).checked_sub(1).and_then(|i| picked.values.get(i)) else { return };
        if let Some(form) = self.agent_form_mut(picked.pane) {
            form.choose(picked.field, value);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::chat::{EffortOption, ModelOption};
    use crate::entity::chat::project_agents::{Listed, Parsed};

    #[test]
    fn righe_da_accettare_spente_e_con_errori() {
        let agent = ProjectAgent { name: "a".into(), engine: Engine::Codex, model: None, effort: None, goal: "x\u{200b}".into() };
        let mut project = Project { key: Some("f".into()), ..Default::default() };
        project.loaded.parsed = Parsed { agents: vec![Listed { index: 0, agent: agent.clone() }], ..Parsed::default() };
        let row = panel(&project).rows.remove(0);
        assert_eq!((row.accepted, row.on, row.goal.as_str()), (false, true, "x⟨U+200B⟩"));
        project.book.accept("f", &agent);
        project.off.insert("a".into());
        let row = panel(&project).rows.remove(0);
        assert_eq!((row.accepted, row.on), (true, false));
    }

    #[test]
    fn interruttore_nuovo_acceso_e_spento_ricordato() {
        let mut off = BTreeSet::new();
        assert!(!off.contains("nuovo"), "un agente nuovo parte acceso");
        flipped(&mut off, "doc");
        assert!(off.contains("doc"));
        flipped(&mut off, "doc");
        assert!(!off.contains("doc"));
        off.insert("vecchio".into());
        off.remove("vecchio");
        assert!(!off.contains("nuovo"));
    }

    #[test]
    fn voci_delle_liste() {
        let effort = |i: &str| EffortOption { id: i.into(), name: i.into() };
        let options = AgentOptions {
            models: vec![
                ModelOption { id: "g".into(), efforts: vec![effort("low"), effort("high")], ..Default::default() },
                ModelOption { id: "p".into(), efforts: vec![effort("low")], ..Default::default() },
            ],
            ..Default::default()
        };
        let ids = |f, m: &str, o| choices(f, m, o).into_iter().map(|c| c.0).collect::<Vec<_>>();
        assert_eq!(ids(agent_form::MODEL, "", Some(&options)), ["", "g", "p"]);
        assert_eq!(ids(agent_form::EFFORT, "p", Some(&options)), ["", "low"]);
        assert_eq!(ids(agent_form::EFFORT, "", Some(&options)), ["", "low", "high"]);
        assert_eq!(ids(agent_form::MODEL, "", None), [""]);
        assert_eq!(ids(agent_form::ENGINE, "", None).len(), 5);
    }
}
