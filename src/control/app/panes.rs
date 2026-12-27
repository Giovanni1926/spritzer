//! Pane: I/O (`PaneIo`) e stato (`PaneState`), avvio, split, chiusura, background, riquadro e deck,
//! posto di un nuovo pane, output dei terminali (`drain_inbox`), stato del prompt e titolo.

use super::{App, FRAME_TIMER, GAP, INITIAL_SIZE, MAX_FRAME_GAP, MIN_FRAME, MIN_NEW_COLS, MIN_NEW_ROWS, START_FAIL, TIMER_PROMPT, host_threads, sandbox_mount, start_failure};
use crate::boundary::platform::{clipboard, sound};
use crate::boundary::platform::pty::{Pty, Spawn};
use crate::boundary::platform::sandbox::{self, Sandbox};
use crate::boundary::platform::window::PromptColors;
use crate::boundary::system::usage;
use super::chat_glue::ChatPane;
use super::chat_terminal_glue::Back;
use crate::boundary::ui::header::{self, Rename};
use crate::control::pty::Event as PtyEvent;
use crate::control::workspace::{self, Program};
use crate::entity::i18n::tr;
use crate::entity::layout::{self, Axis, Layout, PaneId};
use crate::entity::onboarding::HintEvent;
use crate::entity::prompt::queue as prompt_queue;
use crate::entity::term::osc::{PromptMarker, Report};
use crate::entity::term::pane::VtPane;
use crate::entity::term::prompt::{self, Infer};
use crate::entity::theme::Theme;
use libghostty_vt::style::RgbColor;
use libghostty_vt::terminal::Mode;
use std::time::Instant;

impl App {
    /// Sposta la finestra di composizione/candidati dell'IME sul cursore del pane in primo
    /// piano (pixel fisici). Con editor, rinomina o impostazioni non fa nulla: l'editor ha il
    /// proprio caret di sistema.
    pub(super) fn update_ime_pos(&self) {
        if self.rename.is_some() || self.settings.is_some() || self.explorer.focus_editor() {
            return;
        }
        let Some(p) = self.focused() else { return };
        let focus = self.tabs[self.active].layout.focus;
        let Some(p) = p.term() else {
            self.chat_update_ime_pos(focus);
            return;
        };
        let Some(c) = p.vt.cursor else { return };
        let Some(rect) = self.shown().rects(self.pane_area(), GAP).into_iter().find(|(i, _)| *i == focus).map(|(_, r)| r) else {
            return;
        };
        let b = header::body_rect(rect);
        let (cw, ch) = (self.renderer.cell_w, self.renderer.cell_h);
        let s = self.renderer.dpi / 96.0;
        let x = ((b.x + 2.0 + c.x as f32 * cw) * s) as i32;
        let y = ((b.y + 1.0 + c.y as f32 * ch) * s) as i32;
        // La composizione si disegna in linea (src/control/app/ime.rs); resta solo da posizionare
        // la finestra dei candidati subito sotto la cella del cursore.
        self.win.set_ime_candidate_pos(x, y + (ch * s) as i32);
    }

    /// Se fra i terminali `ids` qualche agente sta ancora lavorando chiede conferma con il popup
    /// nel tema dell'app: `text` compone la domanda dall'elenco degli agenti al lavoro. Una
    /// conversazione conta finché il turno è aperto, anche se l'agente aspetta una risposta.
    /// true = si può procedere (nessun agente al lavoro o confermato).
    pub(super) fn confirm_busy(&self, ids: &[PaneId], title: &str, ok: &str, text: impl Fn(&str) -> String) -> bool {
        let waiting = |id: &PaneId| self.panes.get(id).is_some_and(|p| p.chat().is_some() && p.state.as_deref() == Some("blocked"));
        let working = |id: &PaneId| self.panes.get(id).is_some_and(|p| p.state.as_deref() == Some("working"));
        let only_waiting = ids.iter().any(waiting) && !ids.iter().any(working);
        let mut names: Vec<String> = ids
            .iter()
            .filter(|id| self.panes.get(id).is_some_and(|p| p.chat().map_or(p.state.as_deref() == Some("working"), ChatPane::turn_open)))
            .map(|id| self.pane_name(*id))
            .collect();
        if names.is_empty() {
            return true;
        }
        names.sort();
        names.dedup();
        let what = if names.len() == 1 && only_waiting {
            crate::entity::i18n::fill("«{}» aspetta una tua risposta.", &[&names[0]])
        } else if names.len() == 1 {
            crate::entity::i18n::fill("«{}» sta ancora lavorando.", &[&names[0]])
        } else {
            crate::entity::i18n::fill("{} agenti stanno ancora lavorando:\n\n{}", &[&names.len().to_string(), &names.join("\n")])
        };
        let t = self.theme;
        let colors = PromptColors { bg: t.mantle, fg: t.fg, muted: t.muted, field: t.surface, accent: t.accent, warn: t.warn, err: t.err };
        self.win.confirm(title, &text(&what), ok, colors)
    }

    /// Nome mostrato nell'intestazione del pane.
    pub(super) fn pane_name(&self, id: PaneId) -> String {
        let Some(p) = self.panes.get(&id) else { return "shell".into() };
        let custom = self.names.get(&id).map(String::as_str);
        if let Some(chat) = p.chat() {
            return chat.name(custom);
        }
        header::display_name(custom.or(p.program.label()), p.app(), p.title(), &p.cwd)
    }

    /// Avvia la rinomina in linea del pane con focus.
    pub(super) fn begin_rename(&mut self) {
        let id = self.tabs[self.active].layout.focus;
        if self.panes.contains_key(&id) {
            self.rename = Some(Rename::new(id, &self.pane_name(id)));
            self.invalidate();
        }
    }

    pub(super) fn commit_rename(&mut self) {
        if let Some(r) = self.rename.take() {
            match r.result() {
                Some(n) => self.names.insert(r.id, n),
                None => self.names.remove(&r.id),
            };
            self.save();
            self.invalidate();
        }
    }

    pub(super) fn alloc_id(&mut self) -> PaneId {
        let id = PaneId(self.next_id);
        self.next_id += 1;
        id
    }

    /// Avvia `program` in una ConPTY nella cartella `cwd` (o nella home se non esiste più).
    pub(super) fn spawn_pane(&mut self, id: PaneId, cwd: &str, program: Program) -> std::result::Result<(), String> {
        let cwd = if std::path::Path::new(cwd).is_dir() { cwd.to_string() } else { workspace::home() };
        // Conversazione: nessun processo finché non si manda il primo messaggio.
        if let Program::Chat(engine) = program {
            self.chat_open_pane(id, cwd, engine, None);
            return Ok(());
        }
        // Lo script bash dell'integrazione OSC 133 va su disco prima di avviare la shell.
        if program == Program::GitBash && self.config.shell_integration {
            let _ = crate::boundary::system::programs::ensure_bash_integration();
        }
        let command_line = program.command_line(&self.config, &cwd);
        let (cols, rows) = INITIAL_SIZE;
        // Per il bridge degli hook di Claude Code (src/boundary/cli/hook.rs): finestra e pane di destinazione.
        let mut env = vec![(crate::boundary::cli::hook::ENV_HWND, self.win.id().to_string()), (crate::boundary::cli::hook::ENV_PANE, id.0.to_string())];
        // Il /etc/profile di Git Bash con --login fa `cd ~` se manca CHERE_INVOKING: così resta nella cartella del pane.
        if program == Program::GitBash {
            env.push(("CHERE_INVOKING", "1".to_string()));
        }
        // Connessione SSH con password salvata: usa Spritzer stesso come SSH_ASKPASS.
        if let Program::Ssh(name) = &program
            && crate::boundary::platform::secrets::get(&crate::boundary::system::ssh::secret_key(name)).is_some()
            && let Ok(exe) = std::env::current_exe()
        {
            env.push((crate::boundary::cli::ssh_askpass::ENV_CONN, name.clone()));
            env.push(("SSH_ASKPASS", exe.to_string_lossy().into_owned()));
            env.push(("SSH_ASKPASS_REQUIRE", "force".to_string()));
            env.push(("DISPLAY", "spritzer".to_string()));
        }
        // Antigravity manda lo stato via OSC 7501 solo se il terminale risponde alla sua richiesta di
        // supporto, che qui non ha risposta: lo si forza.
        if let Some((k, v)) = forced_status_env(&program) {
            env.push((k, v.to_string()));
        }
        // Variabili «$env» solo per gli agenti (non per shell, WSL e sandbox): le proprie dell'app vincono.
        let (agent_vars, env_fp) = self.env_for_spawn(&program);
        for (k, v) in &agent_vars {
            if !env.iter().any(|(n, _)| n.eq_ignore_ascii_case(k)) {
                env.push((k.as_str(), v.clone()));
            }
        }
        let spec = Spawn { command_line: &command_line, cwd: &cwd, cols, rows, env: &env };
        let pty = if program == Program::Sandbox {
            let sb = &self.config.sandbox;
            let (mount, notice) = sandbox_mount(sb, &cwd);
            let spec = sandbox::Spec {
                mount: &mount,
                writable: sb.writable,
                memory_mib: sb.memory(),
                cpus: sb.cpu_count(host_threads()),
                cols,
                rows,
                wisp: if sb.network { crate::boundary::system::wisp::url() } else { None },
                notice,
            };
            PaneIo::Sandbox(Sandbox::spawn(&spec, self.inbox.clone(), id.0).map_err(|e| format!("Linux sandbox: {e}"))?)
        } else {
            PaneIo::Pty(Pty::spawn(&spec, self.job.as_ref(), self.inbox.clone(), id.0).map_err(|e| format!("{command_line}: {e}"))?)
        };
        let mut vt = VtPane::new(cols, rows, self.config.scrollback).map_err(|e| format!("{e:?}"))?;
        apply_theme_to(&mut vt, self.terminal_theme);
        self.panes.insert(id, PaneState::new(PaneBody::Term(Box::new(TermPane { vt, pty })), program, cwd, env_fp));
        Ok(())
    }

    pub(super) fn split(&mut self, axis: Axis) {
        let cwd = self.focused().map(|p| p.cwd.clone()).unwrap_or_else(|| self.tabs[self.active].cwd.clone());
        let id = self.alloc_id();
        let target = self.tabs[self.active].layout.focus;
        match self.spawn_pane(id, &cwd, Program::Shell) {
            Ok(()) => {
                let key = self.tabs[self.active].key.clone();
                crate::boundary::cli::mcp::terminal_bind_pane(id.0, &key);
                self.place_new_pane(target, axis, id);
                self.relayout();
                self.save();
            }
            Err(e) => self.status_msg = crate::entity::i18n::fill("split: {}", &[&e.to_string()]),
        }
    }

    pub(super) fn close_focused(&mut self) {
        let id = self.tabs[self.active].layout.focus;
        if !self.panes.contains_key(&id) {
            return;
        }
        self.close_pane(id);
    }

    /// Chiude il terminale `id` («×» nell'intestazione o nella tab, menu, Ctrl+B x): se l'agente
    /// sta lavorando chiede conferma. Anche chiudendo l'ultimo terminale il workspace resta
    /// (vuoto), con i suoi file aperti.
    pub(super) fn close_pane(&mut self, id: PaneId) {
        if !self.panes.contains_key(&id) {
            return;
        }
        // Chiudere il pane di un delegato non ferma il lavoro: sparisce solo la vista.
        if self.is_delegate_pane(id) {
            self.remove_pane(id);
            return;
        }
        let (title, text) = self.close_texts(id);
        let ok = self.confirm_busy(&[id], title, "Chiudi", |what| crate::entity::i18n::fill(text, &[what]));
        if ok {
            self.remove_pane(id);
        }
    }

    /// Invia in background il terminale `id` della pagina («–» nell'intestazione, menu): resta
    /// come tab nella barra in alto. Se era l'ultimo della pagina resta la foglia vuota.
    pub(super) fn background_pane(&mut self, id: PaneId) {
        let Some(t) = self.tabs.iter().position(|t| t.layout.contains(id)) else { return };
        if !self.panes.contains_key(&id) {
            return;
        }
        if self.rename.as_ref().is_some_and(|r| r.id == id) {
            self.commit_rename();
        }
        let was_focus = self.tabs[t].layout.focus == id;
        let placeholder = self.alloc_id();
        if !self.tabs[t].send_to_background(id, placeholder) {
            return;
        }
        if let Some(p) = self.panes.get(&id) {
            p.focus_event(false);
        }
        if was_focus && t == self.active {
            if let Some(p) = self.focused() {
                p.focus_event(true);
            }
            // Con il browser aperto (o lo zoom) si vede solo il pane con il focus: va ridisegnato.
            let f = self.tabs[t].layout.focus;
            if let Some(p) = self.panes.get_mut(&f) {
                p.refresh();
            }
        }
        self.status_msg = crate::entity::i18n::fill("«{}» è in background", &[&self.pane_name(id)]);
        self.relayout();
        self.update_title();
        self.save();
    }

    /// Riporta nella pagina, come terminale intero, il terminale in background `id` (click sulla
    /// sua tab, «Mostra»): affiancato a quello con il focus se c'è posto, altrimenti al suo posto
    /// (quello esce in background). Il terminale nel riquadro dei terminali in background diventa
    /// un terminale come gli altri.
    pub(super) fn show_pane(&mut self, id: PaneId) {
        let tab = &mut self.tabs[self.active];
        if tab.deck == Some(id) {
            tab.deck = None;
            self.set_focus(id);
            self.save();
            self.invalidate();
            return;
        }
        if !tab.unpark(id) {
            return;
        }
        if let Some(p) = self.focused() {
            p.focus_event(false);
        }
        self.explorer.release_keyboard();
        let target = self.tabs[self.active].layout.focus;
        let axis = self.split_axis(target);
        self.place_new_pane(target, axis, id);
        self.tabs[self.active].layout.focus = id;
        if let Some(p) = self.panes.get_mut(&id) {
            p.refresh();
        }
        if let Some(p) = self.focused() {
            p.focus_event(true);
        }
        self.relayout();
        self.update_title();
        self.save();
    }

    /// Click sulla tab di un terminale in background, «Sostituisci al terminale attivo»: prende la
    /// foglia di quello con il focus (che passa in background al suo posto fra le tab) e il
    /// focus. Se la pagina non ha terminali visibili entra come con «Mostra».
    pub(super) fn swap_pane(&mut self, id: PaneId) {
        let tab = &self.tabs[self.active];
        if !tab.parked.contains(&id) {
            return;
        }
        if !self.panes.contains_key(&tab.layout.focus) {
            self.show_pane(id);
            return;
        }
        if let Some(p) = self.focused() {
            p.focus_event(false);
        }
        let Some(out) = self.tabs[self.active].swap_focused(id) else {
            if let Some(p) = self.focused() {
                p.focus_event(true);
            }
            return;
        };
        if let Some(p) = self.panes.get_mut(&id) {
            p.refresh();
        }
        if let Some(p) = self.panes.get_mut(&out) {
            p.refresh();
        }
        if let Some(p) = self.focused() {
            p.focus_event(true);
        }
        self.status_msg = crate::entity::i18n::fill("«{}» è in background", &[&self.pane_name(out)]);
        self.relayout();
        self.update_title();
        self.save();
    }

    /// Trascinando l'intestazione del terminale `out` sulla tab in background `id`: `id` prende il
    /// riquadro di `out` (stessa foglia) e il focus, `out` va in background al posto di quella tab.
    /// Come [`Self::swap_pane`], ma parte dal terminale trascinato `out` invece che dal focus.
    pub(super) fn swap_pane_with(&mut self, out: PaneId, id: PaneId) {
        let tab = &self.tabs[self.active];
        if !tab.parked.contains(&id) || !tab.layout.contains(out) || !self.panes.contains_key(&out) {
            return;
        }
        let prev_focus = self.tabs[self.active].layout.focus;
        if let Some(p) = self.panes.get_mut(&prev_focus) {
            p.focus_event(false);
        }
        if self.tabs[self.active].swap_paged(out, id).is_none() {
            if let Some(p) = self.panes.get_mut(&prev_focus) {
                p.focus_event(true);
            }
            return;
        }
        if let Some(p) = self.panes.get_mut(&id) {
            p.refresh();
        }
        if let Some(p) = self.panes.get_mut(&out) {
            p.refresh();
        }
        if let Some(p) = self.focused() {
            p.focus_event(true);
        }
        self.status_msg = crate::entity::i18n::fill("«{}» è in background", &[&self.pane_name(out)]);
        self.relayout();
        self.update_title();
        self.save();
        self.invalidate();
    }

    /// Scambia di posto i terminali `a` e `b` della pagina attiva: i riquadri (split e
    /// dimensioni) restano come sono, il focus va ad `a` nella sua nuova posizione. Non fa nulla
    /// con un solo pane, con un pane in zoom o se `a == b`. Salva il layout.
    pub(super) fn swap_panes(&mut self, a: PaneId, b: PaneId) {
        if !self.tabs[self.active].layout.swap_panes(a, b) {
            return;
        }
        self.set_focus(a);
        self.relayout();
        self.save();
    }

    /// Verso dello split per affiancare un terminale a `target`: accanto se il riquadro è più
    /// largo che alto, sotto altrimenti.
    pub(super) fn split_axis(&self, target: PaneId) -> Axis {
        let rect = self.tabs[self.active].layout.rects(self.pane_area(), GAP).into_iter().find(|(p, _)| *p == target).map(|(_, r)| r);
        rect.map_or(Axis::Vertical, layout::split_axis)
    }

    /// «Mostra i terminali in background»: porta nella pagina il riquadro con il primo terminale
    /// in background (piccole tab nell'intestazione per gli altri). Se c'è già, gli dà il focus.
    pub(super) fn open_deck(&mut self) {
        let tab = &self.tabs[self.active];
        if let Some(d) = tab.deck {
            self.set_focus(d);
            return;
        }
        let Some(first) = tab.parked.iter().copied().find(|p| self.panes.contains_key(p)) else { return };
        self.show_pane(first);
        let tab = &mut self.tabs[self.active];
        if tab.layout.contains(first) {
            tab.deck = Some(first);
        }
        self.save();
        self.invalidate();
    }

    /// Piccola tab del riquadro: il riquadro passa al terminale in background `id`.
    pub(super) fn deck_switch(&mut self, id: PaneId) {
        let tab = &mut self.tabs[self.active];
        if tab.deck == Some(id) {
            self.set_focus(id);
            return;
        }
        if !tab.parked.contains(&id) || tab.deck.is_none() {
            return;
        }
        if let Some(p) = self.focused() {
            p.focus_event(false);
        }
        self.explorer.release_keyboard();
        let tab = &mut self.tabs[self.active];
        if !tab.deck_switch(id) {
            return;
        }
        tab.layout.focus = id;
        if let Some(p) = self.panes.get_mut(&id) {
            p.refresh();
        }
        if let Some(p) = self.focused() {
            p.focus_event(true);
        }
        self.relayout();
        self.update_title();
        self.save();
    }

    /// Mette un terminale nuovo nella pagina del workspace attivo: affiancato a `target` se c'è
    /// posto, cioè se nella pagina ci sono meno di `max_panes` terminali e lo split lascia a
    /// entrambi almeno `MIN_NEW_COLS` × `MIN_NEW_ROWS`. Altrimenti entra al posto di quello con il
    /// focus, che passa in una tab della barra in alto.
    pub(super) fn place_new_pane(&mut self, target: PaneId, axis: Axis, id: PaneId) {
        if !self.panes.contains_key(&target) {
            // Schermata vuota o pagina senza terminali: il terminale prende il posto della foglia
            // segnaposto; quelli in background restano tali.
            let panes = &self.panes;
            let tab = &mut self.tabs[self.active];
            tab.layout = Layout::new(id);
            tab.parked.retain(|p| *p != id && panes.contains_key(p));
            tab.deck = None;
            return;
        }
        let max = self.config.max_panes.max(1);
        let count = self.tabs[self.active].layout.panes().len();
        let room = self.split_fits(target, axis);
        let tab = &mut self.tabs[self.active];
        if count < max && room {
            tab.layout.split(target, axis, id);
            self.fire_hint(HintEvent::FirstSplit);
            return;
        }
        let out = tab.layout.focus;
        if tab.layout.replace_pane(out, id) {
            tab.parked.push(out);
            // Se usciva il terminale del riquadro, il riquadro non c'è più.
            tab.fix_deck();
            let name = self.pane_name(out);
            self.status_msg = if count >= max {
                crate::entity::i18n::fill("limite di {} terminali nella pagina: «{}» è passato in una tab", &[&max.to_string(), &name])
            } else {
                crate::entity::i18n::fill(
                    "spazio insufficiente per un altro terminale ({}×{}): «{}» è passato in una tab",
                    &[&format!("{MIN_NEW_COLS:.0}"), &format!("{MIN_NEW_ROWS:.0}"), &name],
                )
            };
        } else {
            tab.layout.split(target, axis, id);
        }
    }

    /// Lo split di `target` lungo `axis` lascia a entrambe le metà almeno la dimensione minima?
    pub(super) fn split_fits(&self, target: PaneId, axis: Axis) -> bool {
        let layout = &self.tabs[self.active].layout;
        let Some((_, r)) = layout.rects(self.pane_area(), GAP).into_iter().find(|(p, _)| *p == target) else { return true };
        let min_w = MIN_NEW_COLS * self.renderer.cell_w + 4.0;
        let min_h = header::FRAME_H + MIN_NEW_ROWS * self.renderer.cell_h;
        layout::split_fits(r, axis, GAP, min_w, min_h)
    }

    pub(super) fn remove_pane(&mut self, id: PaneId) {
        // Chiusura del pane: la coda dei prompt si svuota avvisando se aveva voci, e l'indice
        // dei termini della sessione sparisce anche dal file dell'hook (#172).
        self.prompt_queue_on_panes_closed(&[id]);
        self.prompt_microplan_on_panes_closed(&[id]);
        self.prompt_terms_forget(id);
        self.prompt_controls_forget(id);
        self.prompt_verify_forget_pane(id);
        crate::boundary::cli::mcp::terminal_unbind_pane(id.0);
        self.chat_closed(id);
        self.chat_back_closed(id);
        self.names.remove(&id);
        if self.rename.as_ref().is_some_and(|r| r.id == id) {
            self.rename = None;
        }
        // Il drop di PaneState termina il processo e chiude la pseudo console.
        self.panes.remove(&id);
        let Some(t) = self.tabs.iter().position(|t| t.contains(id)) else { return };
        // Terminale in tab: sparisce solo dalla barra. Nella pagina: il fratello prende il suo
        // posto; se era l'ultimo della pagina entra il primo di quelli in tab; se era l'ultimo
        // del workspace il workspace resta, vuoto (foglia senza terminale).
        let placeholder = self.alloc_id();
        if let Some(next) = self.tabs[t].drop_pane(id, placeholder)
            && let Some(p) = self.panes.get_mut(&next)
        {
            p.refresh();
        }
        if !self.tabs[t].keep(|id| self.panes.contains_key(&id)) {
            // Segnaposto rimasto senza terminali (non dovrebbe capitare): via la tab.
            self.drop_workspace(t);
        }
        self.relayout();
        self.update_title();
        self.save();
    }

    /// `+`: nuova shell nella cartella del workspace attivo, split del pane attivo secondo la sua forma.
    pub(super) fn new_shell(&mut self, program: Program) {
        self.new_shell_at(program, None);
    }

    /// Come `new_shell`, con una cartella di avvio diversa da quella del workspace (template).
    pub(super) fn new_shell_at(&mut self, program: Program, cwd: Option<String>) {
        let is_agent = program.app().is_some();
        self.new_pane_at(cwd, is_agent, |app, id, cwd| app.spawn_pane(id, cwd, program));
    }

    /// Pane nuovo nella pagina, riempito da `start` (che riceve id e cartella). Restituisce l'id se
    /// è nato.
    pub(super) fn new_pane_at(
        &mut self,
        cwd: Option<String>,
        is_agent: bool,
        start: impl FnOnce(&mut Self, PaneId, &str) -> std::result::Result<(), String>,
    ) -> Option<PaneId> {
        let layout = &self.tabs[self.active].layout;
        let target = layout.focus;
        let axis = layout
            .rects(self.pane_area(), GAP)
            .into_iter()
            .find(|(p, _)| *p == target)
            .map_or(Axis::Vertical, |(_, r)| workspace::split_axis(r.w, r.h));
        let ws_cwd = Some(self.tabs[self.active].cwd.clone())
            .filter(|c| !c.is_empty())
            .or_else(|| self.focused().map(|p| p.cwd.clone()))
            .unwrap_or_else(workspace::home);
        let cwd = match cwd {
            Some(c) => crate::boundary::system::programs::template_cwd(&c, &ws_cwd, &workspace::home()),
            None => ws_cwd,
        };
        let id = self.alloc_id();
        match start(self, id, &cwd) {
            Ok(()) => {
                let key = self.tabs[self.active].key.clone();
                crate::boundary::cli::mcp::terminal_bind_pane(id.0, &key);
                self.place_new_pane(target, axis, id);
                self.chat_opened(id);
                if self.tabs[self.active].name.is_empty() {
                    let names: Vec<String> = self.tabs.iter().map(|t| t.name.clone()).collect();
                    let refs: Vec<&str> = names.iter().map(String::as_str).collect();
                    self.tabs[self.active].name = workspace::default_name(&cwd, &refs);
                    self.tabs[self.active].cwd = cwd.clone();
                }
                self.set_focus(id);
                self.relayout();
                self.save();
                if is_agent {
                    self.fire_hint(HintEvent::FirstAgent);
                }
                Some(id)
            }
            Err(e) => {
                self.status_msg = crate::entity::i18n::fill("nuova shell: {}", &[&e]);
                None
            }
        }
    }

    /// Porta in primo piano il pane indicato, cambiando tab se serve.
    pub(super) fn reveal(&mut self, id: PaneId) {
        if let Some(t) = self.tabs.iter().position(|t| t.contains(id)) {
            if t != self.active {
                self.switch_tab(t);
            }
            self.set_focus(id);
        }
    }

    pub(super) fn set_focus(&mut self, id: PaneId) {
        self.explorer.release_keyboard();
        if self.tabs[self.active].layout.focus == id {
            return;
        }
        // Terminale in background: torna nella pagina (affiancato se c'è posto).
        if self.tabs[self.active].parked.contains(&id) {
            self.show_pane(id);
            return;
        }
        if let Some(p) = self.focused() {
            p.focus_event(false);
        }
        self.tabs[self.active].layout.focus = id;
        if let Some(p) = self.focused() {
            p.focus_event(true);
        }
        // Con il browser aperto (o lo zoom) si vede solo il pane con il focus: cambia quello mostrato.
        if self.browser_shown || self.tabs[self.active].layout.zoomed {
            if let Some(p) = self.panes.get_mut(&id) {
                p.refresh();
            }
            self.relayout();
            self.update_title();
        } else {
            self.invalidate();
        }
    }

    pub(super) fn drain_inbox(&mut self) {
        let focus = self.tabs[self.active].layout.focus;
        let mut title_dirty = false;
        let mut save = false;
        let mut prompt_due = false;
        let mut command_finished = false;
        let mut start_error = None;
        let mut back_to_chat = Vec::new();
        for (key, ev) in self.inbox.drain() {
            let id = PaneId(key);
            match ev {
                PtyEvent::Output(data) => {
                    // Caricamento SSH in corso su questo pane: l'output non va al VT.
                    let Some(data) = self.upload_filter(id, data) else { continue };
                    let Some(p) = self.panes.get_mut(&id) else { continue };
                    let Some(term) = p.term_mut() else { continue };
                    let res = term.vt.feed(&data);
                    // Risposte alle interrogazioni del programma (DA, colori, dimensioni...).
                    term.write(&res.replies);
                    // Comandi terminati (OSC 133): alimentano il contesto dei prompt e terminal_tail (#163).
                    for cmd in &res.finished_commands {
                        crate::boundary::cli::mcp::terminal_command_finished(
                            id.0,
                            &cmd.command,
                            cmd.exit_code,
                            cmd.output.clone(),
                        );
                    }
                    let mut new_state = None;
                    let now = std::time::Instant::now();
                    for r in res.reports {
                        match r {
                            Report::Cwd(cwd) if cwd != p.cwd => {
                                p.cwd = cwd;
                                save = true;
                            }
                            // Le marcature OSC 133 le registra il VtPane (commands()).
                            Report::Cwd(_) | Report::Upload(_) => {}
                            Report::PromptMarker(m) => {
                                if matches!(m, PromptMarker::CommandFinished(_)) {
                                    self.prompt.verify.seq = self.prompt.verify.seq.saturating_add(1);
                                    let seq = self.prompt.verify.seq;
                                    self.prompt.verify.pane_seq.insert(id, seq);
                                    command_finished = true;
                                }
                            }
                            Report::Status { state, app } => {
                                p.reported = true;
                                p.reported_app = app;
                                new_state = Some(state);
                            }
                            // Il programma (es. Claude Code con la sua selezione) copia: OSC 52.
                            Report::Clipboard(text) => {
                                if !clipboard::set_text(&text) {
                                    self.status_msg = crate::entity::i18n::tr("appunti occupati da un'altra applicazione: copia non riuscita").to_string();
                                }
                            }
                        }
                    }
                    if res.title_changed {
                        title_dirty |= id == focus;
                    }
                    if p.infers() {
                        // Schermo da rileggere (richiesta di permesso, domanda...) a breve.
                        p.infer.watch.touch(now);
                        if res.title_changed
                            && p.app() == Some("claude-code")
                            && let PaneBody::Term(term) = &p.body
                            && let Some(st) = p.infer.on_title(&term.vt.title, p.state.as_deref(), now)
                        {
                            new_state = Some(st.map(str::to_string));
                        }
                        prompt_due = true;
                    }
                    if let Some(st) = new_state {
                        self.set_state(id, st);
                    }
                }
                // Il programma è uscito (es. `exit` nella shell): chiudi il pane.
                PtyEvent::Exited(code) => {
                    let Some(p) = self.panes.get(&id) else { continue };
                    // Uscito subito con un errore (es. `claude` non installato bene): il pane si
                    // chiude, quindi ciò che ha scritto si mostra in un messaggio.
                    if p.program != Program::Shell && p.started.elapsed() < START_FAIL {
                        let (command, key) = p.program.missing_command(&self.config).unwrap_or_default();
                        let rows = p.term().map(|t| t.vt.screen_rows()).unwrap_or_default();
                        start_error = start_failure(code, &rows, &command, key).or(start_error);
                    }
                    // Nato da una conversazione: uscito l'agente, si torna lì.
                    if p.back.is_some() {
                        back_to_chat.push(id);
                    } else {
                        self.remove_pane(id);
                    }
                }
            }
        }
        // Solo i pane visibili preparano le righe da disegnare; gli altri al cambio tab.
        for id in self.tabs[self.active].layout.panes() {
            if let Some(p) = self.panes.get_mut(&id) {
                p.refresh();
            }
        }
        if title_dirty {
            self.update_title();
        }
        if save {
            self.save();
        }
        if prompt_due {
            self.arm_prompt_timer();
        }
        if command_finished && self.explorer.prompt_snapshot().is_some() {
            self.prompt_analyze_data();
        }
        for id in back_to_chat {
            self.terminal_to_chat(id, false);
        }
        self.upload_tick();
        self.update_ime_pos();
        // Eco di un tasto dopo una pausa: subito. Output continuo: al più un frame ogni
        // MIN_FRAME, il resto si accorpa nel frame successivo.
        let age = self.renderer.since_last_frame();
        if age >= MAX_FRAME_GAP && !self.win.is_minimized() {
            // Disegna adesso (paint convalida la finestra): niente attesa dietro altri messaggi.
            self.paint();
        } else if age >= MIN_FRAME {
            self.invalidate();
        } else {
            let ms = (MIN_FRAME - age).as_millis().max(1) as u32;
            self.win.set_timer(FRAME_TIMER, ms);
        }
        // Per ultimo: il messaggio è modale.
        if let Some(failure) = start_error {
            self.show_start_failure(failure);
        }
    }

    /// (Ri)programma il timer per la prossima lettura dello schermo, o lo ferma se non serve.
    pub(super) fn arm_prompt_timer(&self) {
        let now = std::time::Instant::now();
        let next = self.panes.values().filter_map(|p| p.infer.watch.due).chain(self.integration_silence_due(now)).min();
        match next {
            Some(due) => {
                let ms = due.saturating_duration_since(now).as_millis().clamp(10, 5000) as u32;
                self.win.set_timer(TIMER_PROMPT, ms);
            }
            None => self.win.kill_timer(TIMER_PROMPT),
        }
    }

    /// Legge le ultime righe dei pane con una lettura in scadenza e aggiorna il loro stato.
    pub(super) fn on_prompt_timer(&mut self) {
        let now = std::time::Instant::now();
        let mut changes = Vec::new();
        for (id, p) in self.panes.iter_mut() {
            if !p.infer.watch.is_due(now) {
                continue;
            }
            if !p.infers() {
                p.infer.watch.due = None;
                continue;
            }
            let PaneBody::Term(term) = &p.body else { continue };
            let seen = prompt::awaiting_input_for(p.app(), &term.vt.bottom_text(prompt::SCAN_ROWS));
            if let Some(st) = p.infer.on_scan(seen, p.state.as_deref(), now) {
                changes.push((*id, st.map(str::to_string)));
            }
        }
        let any = !changes.is_empty();
        for (id, st) in changes {
            self.set_state(id, st);
        }
        self.integration_silence_tick();
        self.arm_prompt_timer();
        if any {
            self.invalidate();
        }
    }

    /// Segnale da `spritzer.exe hook` (WM_COPYDATA) per il pane `pane`.
    pub(super) fn on_hook(&mut self, pane: u32, sig: prompt::Signal) {
        let id = PaneId(pane);
        let Some(p) = self.panes.get_mut(&id).filter(|p| p.term().is_some()) else { return };
        p.hooked = true;
        let before = p.state.clone();
        let reported = p.reported;
        let agent = p.app().is_some();
        let mut turn_end_via_state = false;
        if !reported {
            // Il programma invia già OSC 7501.
            let next = self
                .panes
                .get_mut(&id)
                .and_then(|p| p.infer.on_hook(sig, p.state.as_deref()))
                .map(|st| st.map(str::to_string));
            if let Some(st) = next {
                if sig == prompt::Signal::Done {
                    turn_end_via_state =
                        prompt_queue::passage(before.as_deref(), st.as_deref(), agent) == prompt_queue::Passage::TurnEnd;
                }
                self.set_state(id, st);
                self.invalidate();
            }
        }
        if sig == prompt::Signal::Done && !turn_end_via_state {
            // Il passaggio di stato non ha chiuso il turno (agente che non invia OSC 7501 o
            // stato già a riposo): lo dice l'hook, con la guardia contro il segnale doppio.
            let already_idle = matches!(before.as_deref(), Some("done" | "idle"));
            self.prompt_microplan_hook_done(id, already_idle);
        }
        if sig == prompt::Signal::Clear {
            // Sessione finita: la coda dei prompt del pane si ferma.
            self.prompt_queue_stop(id);
            self.prompt_terms_forget(id);
            self.prompt_controls_forget(id);
            self.prompt_microplan_pane_gone(id);
        }
    }

    /// Avviso da un hook che non cambia lo stato dell'agente (#160): per ora solo la verifica
    /// non riuscita dopo otto blocchi dello `Stop`, segnalata nella barra di stato.
    pub(super) fn on_hook_notice_for_pane(&mut self, pane: u32, notice: crate::boundary::cli::hook::Notice) {
        match notice {
            crate::boundary::cli::hook::Notice::VerifyFailed => {
                let name = self.pane_name(PaneId(pane));
                self.status_msg = crate::entity::i18n::fill(
                    "verifica non riuscita in «{}»: l'agente si è fermato dopo otto blocchi",
                    &[&name],
                );
                self.invalidate();
            }
        }
    }

    /// Nuovo stato agente di un pane: suoni e flash della taskbar quando cambia.
    pub(super) fn set_state(&mut self, id: PaneId, new_state: Option<String>) {
        let focus = self.tabs[self.active].layout.focus;
        let Some(pane) = self.panes.get_mut(&id) else { return };
        if pane.state == new_state {
            return;
        }
        let previous = pane.state.clone();
        pane.state = new_state;
        let working = pane.state.as_deref() == Some("working");
        // Coda dei prompt e micropiano seguono solo gli agenti nei terminali.
        let passage = match pane.term() {
            Some(_) => prompt_queue::passage(previous.as_deref(), pane.state.as_deref(), pane.app().is_some()),
            None => prompt_queue::Passage::None,
        };
        let watching = id == focus && self.win.is_foreground();
        let audible = !(self.config.sound_only_unfocused && watching);
        match pane.state.as_deref() {
            Some("blocked") => {
                self.win.flash_if_background();
                if audible {
                    sound::play(&self.config.sound_blocked);
                }
                self.fire_hint(HintEvent::FirstBlocked);
            }
            Some("done") if audible => sound::play(&self.config.sound_done),
            _ => {}
        }
        if working {
            self.prompt_microplan_saw_working(id);
        }
        match passage {
            prompt_queue::Passage::TurnEnd => {
                self.prompt_queue_turn_end(id);
                self.prompt_microplan_turn_end(id);
            }
            prompt_queue::Passage::Gone => {
                self.prompt_queue_stop(id);
                self.prompt_microplan_pane_gone(id);
            }
            prompt_queue::Passage::None => {}
        }
    }

    pub(super) fn update_title(&self) {
        let title = self
            .focused()
            .map(|p| match p.chat() {
                Some(chat) => chat.name(None),
                None => p.program.label().unwrap_or(p.title()).to_string(),
            })
            .filter(|t| !t.is_empty());
        let text = match title {
            Some(t) => format!("{t} — Spritzer"),
            None => "Spritzer".to_string(),
        };
        self.win.set_title(&text);
    }
}

/// Da dove arriva il terminale di un pane: un processo in una ConPTY o una sandbox Linux
/// (unkernel in WebView2). L'output di entrambi arriva nell'`Inbox` con la chiave del pane.
pub(super) enum PaneIo {
    Pty(Pty),
    Sandbox(Sandbox),
}

impl PaneIo {
    pub(super) fn write(&self, bytes: &[u8]) -> std::io::Result<()> {
        match self {
            PaneIo::Pty(p) => p.write(bytes),
            PaneIo::Sandbox(s) => s.write(bytes),
        }
    }

    pub(super) fn resize(&self, cols: u16, rows: u16) {
        match self {
            PaneIo::Pty(p) => p.resize(cols, rows),
            PaneIo::Sandbox(s) => s.resize(cols, rows),
        }
    }

    /// «pid N» per un processo, «sandbox» per una sandbox.
    pub(super) fn label(&self) -> String {
        match self {
            PaneIo::Pty(p) => format!("pid {}", p.pid),
            PaneIo::Sandbox(_) => "sandbox".into(),
        }
    }
}

/// Variabile che fa mandare lo stato via OSC 7501 agli agenti che aspettano una risposta del
/// terminale prima di farlo: `AGY_CLI_OSC7501=on` per i pane di Antigravity.
fn forced_status_env(program: &Program) -> Option<(&'static str, &'static str)> {
    (program.app() == Some("antigravity")).then_some(("AGY_CLI_OSC7501", "on"))
}

/// Terminale di un pane: griglia e programma che ci scrive.
pub(super) struct TermPane {
    pub(super) vt: VtPane,
    pub(super) pty: PaneIo,
}

impl TermPane {
    pub(super) fn write(&self, bytes: &[u8]) {
        let _ = self.pty.write(bytes);
    }
}

/// Contenuto di un pane: un terminale o una conversazione con un agente (#243). Un pane non
/// implica un PTY: chi ha bisogno del terminale passa da [`PaneState::term`].
pub(super) enum PaneBody {
    Term(Box<TermPane>),
    Chat(Box<ChatPane>),
}

pub(super) struct PaneState {
    pub(super) body: PaneBody,
    /// Programma con cui il pane è stato avviato (si riavvia uguale alla riapertura).
    pub(super) program: Program,
    /// Stato agente: idle/working/done/blocked/error. Da OSC 7501 o, per Claude Code e Codex
    /// che non lo inviano, da titolo, schermo e hook (vedi `infer`).
    pub(super) state: Option<String>,
    /// `app` dell'ultimo OSC 7501; `reported` = il programma ha inviato almeno un OSC 7501.
    pub(super) reported_app: Option<String>,
    pub(super) reported: bool,
    /// Ha ricevuto almeno un hook di Claude Code (`spritzer.exe hook`).
    pub(super) hooked: bool,
    /// Stato ricavato senza OSC 7501 (titolo, schermo, hook): src/entity/term/prompt.rs.
    pub(super) infer: Infer,
    /// Cartella corrente: quella di avvio, poi aggiornata da OSC 7 / OSC 9;9.
    pub(super) cwd: String,
    /// Avvio del programma: un'uscita con errore entro [`START_FAIL`] è un avvio non riuscito.
    pub(super) started: Instant,
    /// Agente e impronta delle variabili «$env» con cui è partito (None per shell e sandbox):
    /// se l'impronta attuale è diversa il pane va riavviato (src/control/app/env_glue.rs).
    pub(super) env_fp: Option<(crate::entity::agent_env::Target, u64)>,
    /// Terminale aperto da una conversazione: ci si torna (src/control/app/chat_terminal_glue.rs).
    pub(super) back: Option<Box<Back>>,
}

impl PaneState {
    pub(super) fn new(body: PaneBody, program: Program, cwd: String, env_fp: Option<(crate::entity::agent_env::Target, u64)>) -> Self {
        Self { body, program, state: None, reported_app: None, reported: false, hooked: false, infer: Infer::default(), cwd, started: Instant::now(), env_fp, back: None }
    }

    pub(super) fn term(&self) -> Option<&TermPane> {
        match &self.body {
            PaneBody::Term(t) => Some(t),
            PaneBody::Chat(_) => None,
        }
    }

    pub(super) fn term_mut(&mut self) -> Option<&mut TermPane> {
        match &mut self.body {
            PaneBody::Term(t) => Some(t),
            PaneBody::Chat(_) => None,
        }
    }

    pub(super) fn chat(&self) -> Option<&ChatPane> {
        match &self.body {
            PaneBody::Chat(c) => Some(c),
            PaneBody::Term(_) => None,
        }
    }

    pub(super) fn chat_mut(&mut self) -> Option<&mut ChatPane> {
        match &mut self.body {
            PaneBody::Chat(c) => Some(c),
            PaneBody::Term(_) => None,
        }
    }

    /// Titolo del terminale (OSC 0/2); vuoto in una conversazione, che ha il suo
    /// ([`ChatPane::name`]).
    pub(super) fn title(&self) -> &str {
        self.term().map_or("", |t| &t.vt.title)
    }

    /// Prepara le righe da disegnare del terminale; una conversazione si disegna dal suo modello.
    pub(super) fn refresh(&mut self) {
        if let Some(t) = self.term_mut() {
            t.vt.refresh();
        }
    }

    /// Che cosa c'è nel pane, per colonna Agenti e barra di stato: «pid N», «sandbox»,
    /// «conversazione».
    pub(super) fn label(&self) -> String {
        match &self.body {
            PaneBody::Term(t) => t.pty.label(),
            PaneBody::Chat(_) => tr("conversazione").to_string(),
        }
    }

    /// Processo radice del terminale (la ConPTY); `None` in una sandbox e in una conversazione.
    pub(super) fn pid(&self) -> Option<u32> {
        match &self.term()?.pty {
            PaneIo::Pty(pty) => Some(pty.pid),
            PaneIo::Sandbox(_) => None,
        }
    }

    /// App in esecuzione: dichiarata via OSC 7501, altrimenti dal programma avviato, dal titolo
    /// o dai processi discendenti del pane (agente avviato dentro una shell).
    pub(super) fn app(&self) -> Option<&str> {
        // Un pane di Antigravity resta tale qualunque nome dichiari via OSC 7501.
        if self.program.app() == Some("antigravity") {
            return self.program.app();
        }
        self.reported_app
            .as_deref()
            .or(self.program.app())
            .or_else(|| usage::detect_pane(None, self.title(), self.pid()).map(usage::app_name))
    }

    /// Una shell in cui l'agente è uscito, anche se il suo ultimo stato è rimasto: il comando è
    /// terminato (OSC 133) e il titolo non è più di un agente.
    pub(super) fn back_to_shell(&self) -> bool {
        self.program.app().is_none() && self.term().is_some_and(|t| t.vt.command_ended()) && usage::detect(None, self.title()).is_none()
    }

    /// Scrive al programma del terminale; in una conversazione non fa nulla.
    pub(super) fn write(&self, bytes: &[u8]) {
        if let Some(t) = self.term() {
            t.write(bytes);
        }
    }

    /// Stato da ricavare senza OSC 7501: Claude Code, Codex o Antigravity che non l'hanno mai
    /// inviato.
    pub(super) fn infers(&self) -> bool {
        !self.reported && self.term().is_some() && matches!(self.app(), Some("claude-code" | "codex" | "antigravity"))
    }

    /// Focus in/out al programma, solo se ha attivato la modalità 1004.
    pub(super) fn focus_event(&self, gained: bool) {
        if self.term().is_some_and(|t| t.vt.mode(Mode::FOCUS_EVENT)) {
            self.write(if gained { b"\x1b[I" } else { b"\x1b[O" });
        }
    }
}

/// Applica al terminale la sua parte terminale del tema (`t` è il tema del terminale,
/// che quando `terminal_theme` è vuoto coincide con quello dell'app): solo sfondo, testo,
/// cursore, selezione e 16 ANSI; intestazioni, bordi e stato restano alla UI del tema app.
pub(super) fn apply_theme_to(vt: &mut VtPane, t: &Theme) {
    let term = &t.terminal;
    let ansi: [RgbColor; 16] = std::array::from_fn(|i| to_rgb(term.ansi[i]));
    vt.apply_theme(to_rgb(term.fg), to_rgb(term.bg), to_rgb(term.cursor), to_rgb(term.selection()), &ansi);
}

pub(super) fn to_rgb(v: u32) -> RgbColor {
    RgbColor { r: (v >> 16) as u8, g: (v >> 8) as u8, b: v as u8 }
}

#[cfg(test)]
mod theme_tests {
    use super::*;
    use crate::entity::config::Config;
    use crate::entity::theme::{self, state_color};

    /// Con `terminal_theme` diversa dall'app il pane prende sfondo, testo, cursore, selezione
    /// e 16 ANSI del tema del terminale, non di quello dell'app.
    #[test]
    fn terminal_uses_terminal_theme_colors() {
        let config = Config {
            theme: "Dracula".into(),
            terminal_theme: "Nord".into(),
            ..Default::default()
        };
        let resolved = theme::resolve_themes(&config);
        let app = resolved.app;
        let term = resolved.terminal;
        assert_ne!(app.name, term.name);
        let mut vt = VtPane::new(10, 2, 0).unwrap();
        apply_theme_to(&mut vt, term);
        let expected_ansi: [RgbColor; 16] = std::array::from_fn(|i| to_rgb(term.terminal.ansi[i]));
        assert_eq!(vt.fg, to_rgb(term.terminal.fg));
        assert_eq!(vt.bg, to_rgb(term.terminal.bg));
        assert_eq!(vt.cursor_color, to_rgb(term.terminal.cursor));
        assert_eq!(vt.sel_color, to_rgb(term.terminal.selection()));
        assert_eq!(vt.ansi_palette(), Some(expected_ansi));
        // I colori del tema dell'app non sono quelli applicati al terminale.
        assert_ne!(vt.bg, to_rgb(app.terminal.bg));
        assert_ne!(vt.sel_color, to_rgb(app.terminal.selection()));
    }

    /// Applicare la parte terminale di un tema con UI diversa lascia la UI (stato agenti,
    /// colori delle barre) sul tema dell'app: il tema terminale non la tocca.
    #[test]
    fn ui_colors_stay_from_app_theme() {
        let app = theme::find("Dracula").unwrap();
        let term = theme::find("Nord").unwrap();
        // Tema con la UI di Dracula e il terminale di Nord (come `theme` + `terminal_theme`).
        let mut split = app.clone();
        split.terminal = term.terminal;
        let mut vt = VtPane::new(10, 2, 0).unwrap();
        apply_theme_to(&mut vt, &split);
        assert_eq!(vt.fg, to_rgb(term.terminal.fg));
        assert_eq!(vt.bg, to_rgb(term.terminal.bg));
        assert_eq!(split.selection(), term.terminal.selection());
        assert_eq!(state_color(&split, Some("done")), state_color(app, Some("done")));
        // Cambiare il tema dell'app (UI) non cambia la selezione del terminale.
        let mut other_ui = theme::find("GitHub Light").unwrap().clone();
        other_ui.terminal = term.terminal;
        assert_eq!(other_ui.selection(), split.selection());
    }

    /// Tema del terminale vuoto o sconosciuto: eredita dall'app e i colori sono gli stessi
    /// di sempre (tema app usato anche per il terminale).
    #[test]
    fn inherited_terminal_theme_matches_app() {
        for terminal_name in ["", "Tema Rimosso"] {
            let config = Config {
                theme: "Dracula".into(),
                terminal_theme: terminal_name.into(),
                ..Default::default()
            };
            let resolved = theme::resolve_themes(&config);
            assert!(std::ptr::eq(resolved.terminal, resolved.app));
            let mut vt = VtPane::new(10, 2, 0).unwrap();
            apply_theme_to(&mut vt, resolved.terminal);
            assert_eq!(vt.fg, to_rgb(resolved.app.terminal.fg));
            assert_eq!(vt.bg, to_rgb(resolved.app.terminal.bg));
            assert_eq!(vt.cursor_color, to_rgb(resolved.app.terminal.cursor));
            assert_eq!(vt.sel_color, to_rgb(resolved.app.terminal.selection()));
            let expected_ansi: [RgbColor; 16] = std::array::from_fn(|i| to_rgb(resolved.app.terminal.ansi[i]));
            assert_eq!(vt.ansi_palette(), Some(expected_ansi));
        }
    }
}

#[cfg(test)]
mod env_tests {
    use super::*;

    #[test]
    fn status_env_only_for_antigravity_panes() {
        let on = Some(("AGY_CLI_OSC7501", "on"));
        assert_eq!(forced_status_env(&Program::Antigravity), on);
        assert_eq!(forced_status_env(&Program::Resume { agent: "antigravity".into(), id: String::new(), fork: false }), on);
        assert_eq!(forced_status_env(&Program::Template { name: "t".into(), command: "agy --mode plan".into() }), on);
        for p in [Program::Shell, Program::Claude, Program::Codex, Program::Copilot, Program::GitBash] {
            assert_eq!(forced_status_env(&p), None, "{p:?}");
        }
    }
}
