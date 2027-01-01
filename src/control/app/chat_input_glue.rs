//! Campo per scrivere di una conversazione: tasti, mouse, messaggi in coda e bozze.
//!
//! Testo e disegno sono in `src/boundary/ui/chat/composer.rs`, la coda in
//! `src/entity/chat/queue.rs`. I tasti arrivano dopo il prefix e le scorciatoie dell'app
//! (`keys.rs`), che quindi valgono anche con il cursore nel campo; il mouse da `selection.rs`,
//! come per la selezione nei terminali.
//!
//! Menu `/` e `@`, allegati e loro mouse sono in `chat_menu_glue.rs` (#248). Il monaco di
//! SmallMonk e i tasti del suo riquadro sono in `chat_monk_glue.rs` (#270).
//!
//! Punti di innesto: le azioni degli strumenti del campo (#249, #270) e delle schede (#250, in
//! `chat_cards_glue.rs`) sono voci in più in [`App::chat_press`] e [`App::chat_tooltip`].

use super::chat_clean_glue::{Cleaning, Picking};
use super::chat_glue::{ChatPane, now_ms};
use super::chat_menu_glue::ChatMenu;
use super::panes::PaneState;
use super::{App, GAP};
use crate::boundary::platform::clipboard;
use crate::boundary::ui::chat::agents::AgentsPart;
use crate::boundary::ui::chat::new_chat::{ProjectTarget, Target};
use crate::boundary::system::chat_drafts;
use crate::boundary::ui::blink;
use crate::boundary::ui::chat::composer::{Button, Move};
use crate::boundary::ui::chat::input::Part;
use crate::boundary::ui::chat::queue::RowPart;
use crate::control::input::CursorKind;
use crate::entity::chat::agents::{self, AgentKind};
use crate::entity::chat::monk::{ChoiceAct, MonkAction, NoteAct};
use crate::entity::chat::options::Setting;
use crate::entity::chat::{Attachment, Conversation, Draft, Drafts, Outcome, UserMessage};
use crate::entity::i18n::{fill, tr};
use crate::entity::keymap::Chord;
use crate::entity::keys::{VK_DELETE, VK_DOWN, VK_END, VK_ESCAPE, VK_HOME, VK_INSERT, VK_LEFT, VK_NEXT, VK_PRIOR, VK_RETURN, VK_RIGHT, VK_UP};
use crate::entity::layout::{PaneId, Rect};
use std::collections::HashMap;
use std::time::Instant;

const VK_BACK: u16 = 0x08;
/// «Invia ora» rimandato a fine turno perché un subagente del motore sta lavorando.
const SEND_WAITS_SUBAGENTS: &str = "Il messaggio parte a fine turno, per non fermare i subagenti: Esc li ferma";
/// Scrittura delle bozze dopo una modifica.
pub(super) const DRAFT_TIMER: usize = 0x4344;
const DRAFT_DELAY_MS: u32 = 500;
/// Tempo trascorso nella riga di stato: gira solo con un agente al lavoro a vista.
pub(super) const CLOCK_TIMER: usize = 0x4343;
const CLOCK_MS: u32 = 1000;

/// Ultimo click, per riconoscere quelli doppi e tripli.
#[derive(Clone, Copy)]
struct Click {
    at: Instant,
    pos: (f32, f32),
    count: u32,
}

/// Stato comune ai campi di tutte le conversazioni.
#[derive(Default)]
pub(super) struct ChatInput {
    click: Option<Click>,
    /// Bozze lette all'avvio e non ancora riprese dal loro pane.
    restored: Drafts,
    /// Bozze sul disco, per non riscrivere ciò che non è cambiato.
    saved: Drafts,
    draft_armed: bool,
    clock_on: bool,
    /// Menu `/` e `@` (#248).
    pub(super) menu: ChatMenu,
    /// Pulizie di SmallMonk che cercano ancora i riferimenti (#272).
    pub(super) cleaning: HashMap<PaneId, Cleaning>,
    /// Candidati scelti di cui si legge ancora il file.
    pub(super) picking: Vec<Picking>,
}

impl ChatInput {
    /// Con le bozze lasciate dalla volta scorsa.
    pub(super) fn load() -> Self {
        let restored = chat_drafts::path().map(|p| chat_drafts::load_from(&p)).unwrap_or_default();
        Self { saved: restored.clone(), restored, ..Self::default() }
    }
}

/// Cosa fa un tasto nel campo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Key {
    /// `now` = senza aspettare la fine del turno.
    Send { now: bool },
    NewLine,
    Backspace { word: bool },
    Delete { word: bool },
    Go(Move, bool),
    Page { up: bool },
    Esc,
    SelectAll,
    Copy,
    Cut,
    Paste,
    Undo,
    Redo,
}

/// Tasti del campo; gli altri arrivano come caratteri. AltGr (`Ctrl+Alt`) scrive.
fn key(c: Chord) -> Option<Key> {
    if c.alt || c.win {
        return None;
    }
    let (ctrl, shift) = (c.ctrl, c.shift);
    let letter = |l: char| ctrl && c.vk == l as u16;
    Some(match c.vk {
        VK_RETURN if ctrl => Key::Send { now: true },
        VK_RETURN if shift => Key::NewLine,
        VK_RETURN => Key::Send { now: false },
        VK_ESCAPE if !ctrl && !shift => Key::Esc,
        VK_BACK => Key::Backspace { word: ctrl },
        VK_DELETE if shift => Key::Cut,
        VK_DELETE => Key::Delete { word: ctrl },
        VK_INSERT if ctrl => Key::Copy,
        VK_INSERT if shift => Key::Paste,
        VK_LEFT => Key::Go(if ctrl { Move::WordLeft } else { Move::Left }, shift),
        VK_RIGHT => Key::Go(if ctrl { Move::WordRight } else { Move::Right }, shift),
        VK_UP if !ctrl => Key::Go(Move::Up, shift),
        VK_DOWN if !ctrl => Key::Go(Move::Down, shift),
        VK_HOME => Key::Go(if ctrl { Move::Start } else { Move::LineStart }, shift),
        VK_END => Key::Go(if ctrl { Move::End } else { Move::LineEnd }, shift),
        VK_PRIOR => Key::Page { up: true },
        VK_NEXT => Key::Page { up: false },
        _ if letter('A') => Key::SelectAll,
        _ if letter('C') => Key::Copy,
        _ if letter('X') => Key::Cut,
        _ if letter('V') => Key::Paste,
        _ if letter('Z') && shift => Key::Redo,
        _ if letter('Z') => Key::Undo,
        _ if letter('Y') => Key::Redo,
        _ => return None,
    })
}

/// Messaggio da mandare con ciò che è scritto nel campo.
fn message(text: String, attachments: Vec<Attachment>) -> UserMessage {
    UserMessage { attachments, ..UserMessage::text(text) }
}

/// C'è un subagente del motore al lavoro: interrompere il turno lo ucciderebbe.
fn engine_subagent_working(conv: &Conversation) -> bool {
    agents::list(conv).iter().any(|a| a.kind == AgentKind::Subagent && a.state.busy())
}

/// «Invia ora» non interrompe il turno se un subagente del motore è al lavoro.
fn send_now_waits(conv: &Conversation) -> bool {
    conv.turn_started().is_some() && engine_subagent_working(conv)
}

/// «Invia ora» sulla conversazione: `None` se il messaggio resta in coda perché un subagente del
/// motore è al lavoro; altrimenti l'esito da mandare al motore.
fn send_now(conv: &mut Conversation, id: &str, now: u64) -> Option<Outcome> {
    if send_now_waits(conv) {
        return None;
    }
    Some(conv.send_queued_now(id, now))
}

/// Bozza di una conversazione: ciò che l'utente ha scritto e non è ancora partito.
pub(super) fn draft(chat: &ChatPane) -> Draft {
    let c = &chat.view.composer;
    Draft::of(c.own_text(), c.editing().map(|id| (id, c.text())))
}

/// Rimette la bozza nella conversazione che si riapre. Il messaggio che si stava riscrivendo resta
/// in coda, fermo, con il testo a cui si era arrivati.
fn put_draft(chat: &mut ChatPane, d: Draft, now: u64) {
    chat.view.composer.insert(&d.text);
    if let Some(m) = d.edit {
        let out = chat.conversation.edit_queued(&m.id, &m.text, now);
        chat.file.append(out.events);
    }
}

/// Click di fila nello stesso punto, compreso quello di adesso.
fn click_count(last: Option<Click>, at: Instant, pos: (f32, f32), interval: std::time::Duration, slop: f32) -> u32 {
    let near = |c: &Click| at.duration_since(c.at) <= interval && (c.pos.0 - pos.0).abs() <= slop && (c.pos.1 - pos.1).abs() <= slop;
    last.filter(near).map_or(1, |c| c.count + 1)
}

impl App {
    // ---------- tastiera ----------

    /// Tasto per la conversazione con il focus, dopo prefix e scorciatoie. `None` se il pane è un
    /// terminale; `Some(consumato)` altrimenti (i tasti non consumati arrivano come caratteri).
    pub(super) fn chat_key(&mut self, chord: Chord) -> Option<bool> {
        self.focused_chat()?;
        let id = self.tabs[self.active].layout.focus;
        if let Some(eaten) = self.agent_form_key(id, chord) {
            return Some(eaten);
        }
        if self.chat_menu_key(id, chord) {
            self.note_input();
            blink::input();
            self.eat_char();
            self.chat_draft_later();
            self.invalidate();
            return Some(true);
        }
        if self.chat_start_key(id, chord) {
            self.eat_char();
            self.invalidate();
            return Some(true);
        }
        let Some(k) = key(chord) else { return Some(false) };
        self.note_input();
        blink::input();
        match k {
            Key::Send { now } => self.chat_submit(id, now),
            Key::Esc => self.chat_escape(id),
            Key::Page { up } => {
                if !self.chat_card_page(id, up) {
                    self.chat_scroll_page(up);
                }
            }
            Key::Copy => {
                self.copy_selection();
            }
            Key::Paste => self.paste(),
            Key::Cut => {
                if let Some(text) = self.chat_mut(id).and_then(|c| c.view.composer.cut())
                    && !clipboard::set_text(&text)
                {
                    // Senza copia il testo non deve sparire.
                    if let Some(chat) = self.chat_mut(id) {
                        chat.view.composer.undo();
                    }
                    self.status_msg = tr("appunti occupati da un'altra applicazione: copia non riuscita").to_string();
                }
            }
            _ => self.chat_edit_text(id, k),
        }
        self.chat_menu_sync(id);
        self.eat_char();
        self.chat_draft_later();
        self.invalidate();
        Some(true)
    }

    /// Tasti che toccano solo testo e cursore.
    fn chat_edit_text(&mut self, id: PaneId, k: Key) {
        let Some(chat) = self.panes.get_mut(&id).and_then(PaneState::chat_mut).filter(|c| !c.view.read_only) else { return };
        let c = &mut chat.view.composer;
        match k {
            Key::NewLine => c.newline(),
            Key::Backspace { word } => c.backspace(word),
            Key::Delete { word } => c.delete(word),
            Key::Undo => super::chat_clean_glue::undo_in_field(c, &mut chat.view.monk),
            Key::Redo => c.redo(),
            Key::SelectAll => {
                chat.view.log.clear_selection();
                c.select_all();
            }
            Key::Go(m, select) => {
                // Su, giù, inizio e fine riga vanno a righe di schermo: serve il testo di adesso.
                c.sync(&self.renderer);
                let sent = if matches!(m, Move::Up | Move::Down) { chat.conversation.sent_texts() } else { Vec::new() };
                c.go(m, select, &sent);
            }
            Key::Send { .. } | Key::Esc | Key::Page { .. } | Key::Copy | Key::Cut | Key::Paste => {}
        }
    }

    /// Testo scritto (tastiera o IME) per il pane con il focus: al campo della conversazione o al
    /// programma del terminale.
    pub(super) fn input_text(&mut self, text: &str) {
        if self.focused_chat().is_none() {
            self.send_input(text.as_bytes());
            return;
        }
        self.note_input();
        self.chat_insert(self.tabs[self.active].layout.focus, text);
    }

    /// Inserisce testo al cursore nel campo della conversazione `id` (scritto, incollato, percorsi
    /// trascinati, note del browser).
    pub(super) fn chat_insert(&mut self, id: PaneId, text: &str) {
        if self.agent_form_insert(id, text) {
            return;
        }
        let Some(chat) = self.chat_mut(id) else { return };
        if chat.view.read_only {
            self.status_msg = tr("Il pane di un subagente si legge soltanto").to_string();
            self.invalidate();
            return;
        }
        chat.view.composer.insert(text);
        self.chat_menu_sync(id);
        blink::input();
        self.chat_draft_later();
        self.invalidate();
    }

    /// Incolla testo dagli appunti nel campo della conversazione `id` (`Ctrl+V`, `Maiusc+Ins`,
    /// tasto destro): il tratto si segna come incollato con la sua provenienza se è una copia
    /// fatta dentro Spritzer (#271).
    pub(super) fn chat_insert_pasted(&mut self, id: PaneId, text: &str) {
        if self.agent_form_insert(id, text) {
            return;
        }
        let Some(chat) = self.chat_mut(id) else { return };
        if chat.view.read_only {
            self.status_msg = tr("Il pane di un subagente si legge soltanto").to_string();
            self.invalidate();
            return;
        }
        chat.view.composer.insert_pasted(text);
        self.chat_menu_sync(id);
        blink::input();
        self.chat_draft_later();
        self.invalidate();
    }

    /// Riga di stato per «Invia ora» rimandato dai subagenti del motore.
    fn chat_send_now_note(&mut self) {
        self.status_msg = tr(SEND_WAITS_SUBAGENTS).to_string();
        self.invalidate();
    }

    /// «Invia ora»: se un subagente del motore è al lavoro il messaggio resta in coda e la riga
    /// di stato lo spiega; altrimenti interrompe il turno e manda subito. `true` se è partito.
    fn chat_send_now(&mut self, id: PaneId, msg: &str) -> bool {
        let mut waiting = false;
        self.chat_act(id, |c, at| match send_now(c, msg, at) {
            Some(out) => out,
            None => {
                waiting = true;
                Outcome::default()
            }
        });
        if waiting {
            self.chat_send_now_note();
            false
        } else {
            true
        }
    }

    // ---------- invio, coda e interruzione ----------

    /// Manda ciò che è scritto nel campo, o salva il messaggio in coda che si sta riscrivendo. Con
    /// `now` non aspetta la fine del turno. A campo vuoto e agente fermo fa ripartire la coda
    /// rimasta da un'interruzione, che non parte da sola.
    fn chat_submit(&mut self, id: PaneId, now: bool) {
        if self.is_delegate_pane(id) {
            if self.delegate_pane_link(id).is_some() {
                self.delegate_submit_pane(id);
            }
            return;
        }
        if self.chat_mut(id).is_some_and(|c| c.view.composer.editing().is_some()) {
            // Rinunciando al limite di costo il testo resta nel campo, ancora in modifica.
            let Some(edited) = self.chat_save_edit(id) else { return };
            if now && self.chat_may_send(id) {
                self.chat_send_now(id, &edited);
            }
            return;
        }
        // I comandi di Spritzer non hanno bisogno dell'agente, quindi nemmeno della fiducia.
        if self.chat_run_local(id) {
            return;
        }
        // Senza fiducia nella cartella il testo resta nel campo (#253). Con niente da mandare
        // `Invio` fa il suo (le cose da fare).
        let something = self.chat_mut(id).is_some_and(|c| c.view.composer.has_content() || !c.conversation.queue().is_empty());
        if something && !self.chat_may_send(id) {
            return;
        }
        if self.chat_send_blocked(id) || self.chat_card_enter(id, now) {
            return;
        }
        self.chat_apply_pending(id);
        // Limiti di costo del workspace (#278): valgono per ogni invio dalla chat, anche a
        // riquadro chiuso; senza stima non si blocca nulla.
        let typed = self.chat_mut(id).map(|c| c.view.composer.text().trim_end().to_string()).unwrap_or_default();
        let Some(cost) = self.chat_budget_gate(id, &typed, None) else { return };
        let Some(chat) = self.chat_mut(id) else { return };
        let busy = chat.conversation.turn_started().is_some();
        let text = chat.view.composer.take();
        let attachments = chat.view.composer.attached.take();
        if text.is_some() || !attachments.is_empty() {
            // Inviare richiude il riquadro di SmallMonk e ne toglie riepilogo e note (#270).
            chat.view.monk.close();
            let text = text.unwrap_or_default();
            self.chat_send(id, message(text.clone(), attachments));
            self.chat_budget_record(id, cost.as_ref(), None, &text);
            self.chat_remember(id);
            if busy && now {
                let last = self
                    .chat_mut(id)
                    .and_then(|c| c.conversation.queue().last().map(|q| q.message.id.clone()));
                if let Some(last) = last {
                    self.chat_send_now(id, &last);
                }
            }
        } else if (!busy || now)
            && let Some(first) = chat.conversation.queue().first().map(|q| q.message.id.clone())
        {
            self.chat_queue_now(id, &first);
        } else if !now {
            // Niente da mandare: Invio apre o chiude le cose da fare.
            chat.view.toggle_todos(&chat.conversation);
        }
    }

    /// `Esc`: lascia com'era il messaggio in coda che si sta riscrivendo, altrimenti risponde alla
    /// scheda aperta, altrimenti chiude l'elenco degli agenti, altrimenti interrompe il turno, altrimenti chiude le cose da
    /// fare o toglie la selezione.
    fn chat_escape(&mut self, id: PaneId) {
        let Some(chat) = self.chat_mut(id) else { return };
        if chat.view.composer.end_edit().is_some() {
            self.chat_act(id, |c, at| c.cancel_edit(at));
        } else if chat.view.spell_card.is_open() {
            chat.view.spell_card.close();
        } else if self.chat_card_escape(id) {
            // La scheda ha già risposto, o non accetta ancora tasti.
        } else if self.chat_agents_close(id) {
            // Un elenco aperto si chiude prima che `Esc` fermi l'agente.
        } else if !self.chat_interrupt(id)
            && let Some(chat) = self.chat_mut(id)
            && !chat.view.close_todos()
        {
            chat.view.composer.deselect();
            chat.view.log.clear_selection();
        }
    }

    /// Salva il messaggio in coda che si sta riscrivendo e ne restituisce l'id. `None` se non
    /// ce n'è uno o se l'utente rinuncia davanti al limite di costo: allora la modifica resta.
    fn chat_save_edit(&mut self, id: PaneId) -> Option<String> {
        let chat = self.panes.get(&id).and_then(PaneState::chat)?;
        let msg = chat.view.composer.editing()?.to_string();
        let text = chat.view.composer.text().trim_end().to_string();
        let changed = chat.conversation.queue().iter().any(|q| q.message.id == msg && q.message.text != text);
        let cost = if changed && !text.is_empty() { self.chat_budget_gate(id, &text, Some(&msg))? } else { None };
        let chat = self.chat_mut(id)?;
        chat.view.composer.end_edit()?;
        chat.view.monk.close();
        if text.is_empty() {
            self.chat_budget_removed(id, &msg);
        }
        self.chat_act(id, |c, at| c.edit_queued(&msg, &text, at));
        if changed && !text.is_empty() {
            self.chat_budget_record(id, cost.as_ref(), Some(&msg), &text);
        }
        self.delegate_resume();
        Some(msg)
    }

    /// Porta nel campo il messaggio in coda `msg`. Se se ne stava riscrivendo un altro, lo salva.
    fn chat_queue_edit(&mut self, id: PaneId, msg: &str) {
        let same = self.chat_mut(id).is_some_and(|c| c.view.composer.editing() == Some(msg));
        if same {
            return;
        }
        self.chat_save_edit(id);
        let Some(chat) = self.chat_mut(id) else { return };
        // La modifica di prima è ancora lì (limite di costo): non si passa a un altro messaggio.
        if chat.view.composer.editing().is_some() {
            return;
        }
        let text = chat.conversation.queue().iter().find(|q| q.message.id == msg).map(|q| q.message.text.clone());
        if let Some(text) = text
            && chat.conversation.start_edit(msg)
        {
            chat.view.composer.start_edit(msg, &text);
            // Mentre si modifica un messaggio in coda il monaco è spento: il riquadro si chiude.
            chat.view.monk.close();
        }
    }

    fn chat_queue_remove(&mut self, id: PaneId, msg: &str) {
        if let Some(chat) = self.chat_mut(id)
            && chat.view.composer.editing() == Some(msg)
        {
            chat.view.composer.end_edit();
        }
        self.chat_budget_removed(id, msg);
        self.chat_act(id, |c, at| c.remove_queued(msg, at));
        self.delegate_resume();
    }

    /// «Invia ora»: interrompe il turno dell'agente, se lavora, e manda subito il messaggio. Le
    /// deleghe in corso continuano; con un subagente del motore al lavoro il messaggio resta in
    /// coda e parte a fine turno.
    fn chat_queue_now(&mut self, id: PaneId, msg: &str) {
        if !self.chat_may_send(id) {
            return;
        }
        if self.chat_mut(id).is_some_and(|c| c.view.composer.editing() == Some(msg)) && self.chat_save_edit(id).is_none() {
            return;
        }
        if self.panes.get(&id).and_then(PaneState::chat).is_some_and(|c| send_now_waits(&c.conversation)) {
            self.chat_send_now_note();
            return;
        }
        let queued = self.chat_mut(id).and_then(|c| c.conversation.queue().iter().find(|q| q.message.id == msg).map(|q| q.message.text.clone()));
        if let Some(text) = queued {
            let Some(cost) = self.chat_budget_gate(id, &text, Some(msg)) else { return };
            // Prima di mandarlo: finché è in coda si ricorda che è approvato.
            self.chat_budget_record(id, cost.as_ref(), Some(msg), &text);
        }
        if self.chat_send_now(id, msg) {
            if let Some(chat) = self.chat_mut(id) {
                chat.view.log.scroll_to_end();
            }
        }
    }

    // ---------- mouse ----------

    /// Conversazione e parte del campo o della coda sotto il punto, con la sua zona.
    pub(super) fn chat_part_at(&self, x: f32, y: f32) -> Option<(PaneId, Part, Rect)> {
        let id = self.shown().pane_at(self.pane_area(), GAP, x, y)?;
        let chat = self.panes.get(&id)?.chat()?;
        chat.view.part_at(x, y, &chat.conversation).map(|(p, r)| (id, p, r))
    }

    /// Tasto sinistro sul campo o sulla coda. `None` se il punto è altrove; `Some(Some(pane))` se
    /// comincia una selezione da seguire con il mouse.
    pub(super) fn chat_press(&mut self, x: f32, y: f32) -> Option<Option<PaneId>> {
        let (id, part, _) = self.chat_part_at(x, y)?;
        let (interval, slop) = self.win.double_click();
        let at = Instant::now();
        let count = click_count(self.chat_input.click, at, (x, y), interval, slop as f32);
        self.chat_input.click = Some(Click { at, pos: (x, y), count });
        self.note_input();
        blink::input();
        self.invalidate();
        if !matches!(part, Part::SpellCard(_)) {
            if let Some(chat) = self.chat_mut(id) {
                chat.view.spell_card.close();
            }
        }
        if part == Part::Text {
            let extend = self.mods.shift;
            let chat = self.panes.get_mut(&id).and_then(PaneState::chat_mut)?;
            if let Some(form) = chat.view.start.form.as_mut() {
                form.active = false;
            }
            chat.view.composer.sync(&self.renderer);
            chat.view.log.clear_selection();
            if count == 1 && !extend && self.chat_spell_click(id, x, y) {
                self.chat_menu_sync(id);
                return Some(None);
            }
            let chat = self.panes.get_mut(&id).and_then(PaneState::chat_mut)?;
            chat.view.press_text(x, y, count, extend);
            self.chat_menu_sync(id);
            return Some(Some(id));
        }
        // Il secondo click di un doppio cadrebbe sul pulsante che ha preso il posto del primo.
        if count > 1 {
            return Some(None);
        }
        match part {
            Part::Button(Button::Stop) => {
                self.chat_interrupt(id);
            }
            Part::Button(Button::Send | Button::Save) => self.chat_submit(id, false),
            Part::Monk => self.chat_monk_toggle(id),
            Part::MonkAction(action) => self.chat_monk_action(id, action),
            Part::MonkResults => {}
            Part::MonkNote(note, act) => self.chat_prose_press(id, note, act),
            Part::MonkChoice(choice, act) => self.chat_clean_press(id, choice, act),
            Part::SpellCard(hit) => self.chat_spell_card_hit(id, hit),
            Part::Option(setting) => {
                if let Some(chat) = self.chat_mut(id) {
                    chat.view.start.set_anchor(None);
                }
                self.chat_open_options(id, setting)
            }
            Part::Start(Target::Project(ProjectTarget::Form)) => self.agent_form_press(id, x, y),
            Part::Start(target) => self.chat_start_press(id, target),
            Part::Queue(i, row) => {
                let msg = self.panes.get(&id)?.chat()?.conversation.queue().get(i)?.message.id.clone();
                match row {
                    RowPart::Text | RowPart::Edit => self.chat_queue_edit(id, &msg),
                    RowPart::Remove => self.chat_queue_remove(id, &msg),
                    RowPart::SendNow => self.chat_queue_now(id, &msg),
                }
            }
            Part::Card(act) => self.chat_card_click(id, act),
            Part::Attach => self.chat_pick_attachment(id),
            Part::Unattach(i) => {
                self.chat_mut(id)?.view.composer.attached.remove(i);
            }
            // I click sul menu li prende prima `chat_popup_click`.
            Part::Text | Part::Menu(_) => {}
            Part::Agents(part) => self.chat_agents_press(id, part),
            Part::Todos => {
                if let Some(chat) = self.chat_mut(id) {
                    chat.view.toggle_todos(&chat.conversation);
                }
            }
        }
        self.chat_draft_later();
        Some(None)
    }

    /// Movimento con il tasto premuto: `None` se non si sta selezionando nel campo, altrimenti se
    /// il testo deve continuare a scorrere.
    pub(super) fn chat_drag(&mut self, id: PaneId, x: f32, y: f32) -> Option<bool> {
        let auto = self.chat_mut(id)?.view.drag_text(x, y)?;
        self.invalidate();
        Some(auto)
    }

    pub(super) fn chat_drag_end(&mut self, id: PaneId) {
        if let Some(chat) = self.chat_mut(id) {
            chat.view.end_drag();
        }
    }

    /// Tasto destro sul campo, come sui terminali: copia la selezione, altrimenti incolla.
    pub(super) fn chat_right(&mut self, x: f32, y: f32) -> bool {
        let Some((id, Part::Text, _)) = self.chat_part_at(x, y) else { return false };
        self.set_focus(id);
        if self.copy_selection() {
            if let Some(chat) = self.chat_mut(id) {
                chat.view.composer.deselect();
            }
        } else {
            self.paste();
        }
        self.invalidate();
        true
    }

    /// Rotella sul campo o sulla coda di una conversazione, se hanno qualcosa da scorrere.
    pub(super) fn chat_input_wheel(&mut self, id: PaneId, x: f32, y: f32, delta: i32) -> bool {
        if self.mods.shift && self.chat_card_side_wheel(x, y, -(delta as f32) / 2.0) {
            return true;
        }
        let Some(chat) = self.chat_mut(id) else { return false };
        let used = chat.view.wheel_input(x, y, delta, &chat.conversation);
        if used {
            self.invalidate();
        }
        used
    }

    /// Evidenzia il pulsante sotto il mouse; fuori dalla finestra il punto è `None`.
    pub(super) fn chat_hover(&mut self, at: Option<(f32, f32)>) {
        let over = at.filter(|_| self.settings.is_none()).and_then(|(x, y)| self.chat_part_at(x, y));
        let mut changed = false;
        for (id, p) in &mut self.panes {
            if let Some(chat) = p.chat_mut() {
                changed |= chat.view.set_hover(over.filter(|(o, _, _)| o == id).map(|(_, part, _)| part));
            }
        }
        if changed {
            self.invalidate();
        }
    }

    pub(super) fn chat_cursor(&self, x: f32, y: f32) -> Option<CursorKind> {
        let (_, part, _) = self.chat_part_at(x, y).filter(|_| self.settings.is_none())?;
        Some(match part {
            Part::Text => CursorKind::IBeam,
            Part::MonkResults => CursorKind::Arrow,
            _ => CursorKind::Hand,
        })
    }

    pub(super) fn chat_tooltip(&self, x: f32, y: f32) -> Option<(Rect, String)> {
        let (id, part, r) = self.chat_part_at(x, y)?;
        let text = match part {
            Part::Button(Button::Send) => "Invia (Invio)",
            Part::Button(Button::Stop) => "Interrompi l'agente (Esc)",
            Part::Button(Button::Save) => "Salva il messaggio in coda (Invio)",
            Part::Monk => "SmallMonk",
            Part::MonkAction(MonkAction::Clean) => "Pulisci",
            Part::MonkAction(MonkAction::Analyze) => "Analizza la prosa",
            Part::MonkNote(_, NoteAct::Go(_)) => "Vai alla frase",
            // Il percorso per intero: nella riga può essere accorciato.
            Part::MonkChoice(choice, ChoiceAct::Pick(i)) => {
                let monk = &self.panes.get(&id)?.chat()?.view.monk;
                return monk.choices().iter().find(|c| c.id == choice)?.places.get(i).map(|p| (r, p.clone()));
            }
            Part::MonkResults | Part::MonkNote(..) | Part::MonkChoice(..) => return None,
            Part::Queue(_, RowPart::SendNow) => "Interrompi l'agente e invia ora",
            Part::Queue(_, RowPart::Edit) => "Modifica il messaggio in coda",
            Part::Queue(_, RowPart::Remove) => "Togli dalla coda",
            Part::Card(act) => return self.panes.get(&id)?.chat()?.view.cards.tip(act).map(|t| (r, t)),
            Part::Option(Setting::Mode) => "Permessi",
            Part::Option(Setting::Model) => "Modello",
            Part::Option(Setting::Effort) => "Livello di ragionamento",
            Part::Attach => "Allega un file",
            Part::Unattach(_) => "Togli l'allegato",
            Part::Text | Part::Menu(_) | Part::Queue(_, RowPart::Text) | Part::Start(_) | Part::SpellCard(_) => return None,
            Part::Todos => "Elenco delle cose da fare (Invio a campo vuoto)",
            Part::Agents(AgentsPart::Header) => "Agenti richiamati in questa conversazione",
            Part::Agents(AgentsPart::Row(_)) => "Vai alla sua scheda",
            Part::Agents(AgentsPart::Open(_)) => "Apri in un pane",
            Part::Agents(AgentsPart::Stop(_)) => "Ferma la delega",
        };
        Some((r, tr(text).to_string()))
    }

    // ---------- appunti ----------

    /// Copia la selezione del campo o del registro; `None` se il pane con il focus è un terminale.
    pub(super) fn chat_copy(&mut self) -> Option<bool> {
        self.focused_chat()?;
        let Some(text) = self.chat_selected_text() else { return Some(false) };
        if !clipboard::set_text(&text) {
            self.status_msg = tr("appunti occupati da un'altra applicazione: copia non riuscita").to_string();
            self.invalidate();
        }
        Some(true)
    }

    /// `Ctrl+Shift+A`: seleziona tutta la conversazione (`Ctrl+A` nel campo seleziona il suo testo);
    /// `false` se il pane con il focus è un terminale.
    pub(super) fn chat_select_all(&mut self) -> bool {
        let id = self.tabs[self.active].layout.focus;
        let Some(chat) = self.panes.get_mut(&id).and_then(PaneState::chat_mut) else { return false };
        chat.view.composer.deselect();
        chat.view.log.select_all(&self.renderer, &chat.conversation);
        true
    }

    // ---------- bozze ----------

    /// Mette nella conversazione del pane `id`, che si apre, la bozza lasciata lì.
    pub(super) fn chat_restore_draft(&mut self, id: PaneId, chat: &mut ChatPane) {
        if let Some(d) = self.chat_input.restored.remove(&id.0) {
            put_draft(chat, d, now_ms());
        }
    }

    /// Bozza del pane `id` che torna alla conversazione: la prende [`App::chat_restore_draft`].
    pub(super) fn chat_keep_restored(&mut self, id: PaneId, d: Draft) {
        if !d.is_empty() {
            self.chat_input.restored.insert(id.0, d);
        }
    }

    /// Bozza lasciata in un pane che si riapre come terminale.
    pub(super) fn chat_take_restored(&mut self, id: PaneId) -> Draft {
        self.chat_input.restored.remove(&id.0).unwrap_or_default()
    }

    /// Qualcosa può essere cambiato nei campi o nelle code: si scrive fra poco, una volta sola.
    pub(super) fn chat_draft_later(&mut self) {
        if !self.chat_input.draft_armed {
            self.chat_input.draft_armed = true;
            self.win.set_timer(DRAFT_TIMER, DRAFT_DELAY_MS);
        }
        self.chat_monk_cost_later();
    }

    /// Scrive i messaggi in attesa e le bozze di tutte le conversazioni aperte, se sono cambiate.
    /// Lo chiama anche il salvataggio del layout: chiuso un pane la sua bozza sparisce, e a ripristino finito quelle
    /// non riprese non servono più.
    pub(super) fn chat_draft_flush(&mut self) {
        if std::mem::take(&mut self.chat_input.draft_armed) {
            self.win.kill_timer(DRAFT_TIMER);
        }
        self.chat_save_all();
        self.chat_input.restored.clear();
        // Un terminale nato da una conversazione tiene la bozza per il ritorno. I pane dei delegati
        // non si salvano nel layout: la loro bozza non serve.
        let draft = |p: &PaneState, c: &ChatPane| p.job.as_ref().map_or_else(|| draft(c), |j| Draft { edit: j.edit.clone(), ..draft(c) });
        let of = |p: &PaneState| p.chat().filter(|c| !c.is_delegate()).map(|c| draft(p, c)).or_else(|| p.back.as_ref().map(|b| b.draft.clone()));
        let now: Drafts = self.panes.iter().filter_map(|(id, p)| Some((id.0, of(p)?))).filter(|(_, d)| !d.is_empty()).collect();
        if now == self.chat_input.saved {
            return;
        }
        let Some(path) = chat_drafts::path() else { return };
        match chat_drafts::save_to(&path, &now) {
            Ok(()) => self.chat_input.saved = now,
            Err(e) => {
                self.status_msg = fill("testo delle conversazioni non salvato: {}", &[&e.to_string()]);
                self.invalidate();
            }
        }
    }

    // ---------- tempo nella riga di stato ----------

    /// Da chiamare a ogni frame: i secondi avanzano solo se un agente a vista sta lavorando.
    pub(super) fn chat_sync_clock(&mut self) {
        let busy = |id: &PaneId| {
            self.panes.get(id).and_then(PaneState::chat).is_some_and(|c| {
                c.conversation.turn_started().is_some()
                    || c.conversation.has_timers()
            })
        };
        let want = self.shown().rects(self.pane_area(), GAP).iter().any(|(id, _)| busy(id));
        if want != self.chat_input.clock_on {
            self.chat_input.clock_on = want;
            if want {
                self.win.set_timer(CLOCK_TIMER, CLOCK_MS);
            } else {
                self.win.kill_timer(CLOCK_TIMER);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::boundary::system::chat_store::ChatFile;
    use crate::entity::chat::Engine;
    use std::time::Duration;

    #[test]
    fn tasti_del_campo() {
        let c = |ctrl, alt, shift, vk| key(Chord { ctrl, alt, shift, win: false, vk });
        assert_eq!(c(false, false, false, VK_RETURN), Some(Key::Send { now: false }));
        assert_eq!(c(true, false, false, VK_RETURN), Some(Key::Send { now: true }));
        assert_eq!(c(false, false, true, VK_RETURN), Some(Key::NewLine));
        assert_eq!(c(false, false, false, VK_ESCAPE), Some(Key::Esc));
        assert_eq!(c(true, false, false, VK_BACK), Some(Key::Backspace { word: true }));
        assert_eq!(c(false, false, true, VK_LEFT), Some(Key::Go(Move::Left, true)));
        assert_eq!(c(true, false, false, VK_HOME), Some(Key::Go(Move::Start, false)));
        assert_eq!(c(true, false, true, b'Z' as u16), Some(Key::Redo));
        assert_eq!(c(false, false, false, b'A' as u16), None, "le lettere arrivano come caratteri");
        assert_eq!(c(true, true, false, b'V' as u16), None, "AltGr scrive");
        assert_eq!(c(false, false, false, 0x09), None, "Tab resta libero");
    }

    #[test]
    fn click_di_fila() {
        let t = Instant::now();
        let ms = Duration::from_millis;
        let last = Some(Click { at: t, pos: (10.0, 10.0), count: 1 });
        assert_eq!(click_count(None, t, (10.0, 10.0), ms(500), 4.0), 1);
        assert_eq!(click_count(last, t + ms(200), (12.0, 9.0), ms(500), 4.0), 2);
        assert_eq!(click_count(last, t + ms(600), (10.0, 10.0), ms(500), 4.0), 1);
        assert_eq!(click_count(last, t + ms(200), (30.0, 10.0), ms(500), 4.0), 1);
    }

    /// Con un subagente del motore al lavoro «Invia ora» non interrompe il turno: il messaggio
    /// resta in coda e parte a fine turno.
    #[test]
    fn invia_ora_con_un_subagente_lascia_il_messaggio_in_coda() {
        use crate::entity::chat::{ChatCommand, ChatEvent, PermissionMode, Step, StepKind, TurnEnd};
        let mut c = Conversation::new(PermissionMode::Ask);
        c.send(UserMessage::text("uno"), 1);
        c.send(UserMessage::text("due"), 2);
        let queued = c.queue()[0].message.id.clone();
        let subagent = ChatEvent::Step {
            step: Step { id: "s1".into(), kind: StepKind::Task, title: "esplora".into(), ..Default::default() },
        };
        c.apply(subagent, 3);
        assert!(send_now_waits(&c));
        assert!(send_now(&mut c, &queued, 4).is_none(), "resta in coda");
        assert!(!c.is_interrupting(), "nessuna interruzione al motore");
        assert_eq!(c.turn_started(), Some(1), "il turno continua");
        assert_eq!(c.queue().iter().map(|q| q.message.text.as_str()).collect::<Vec<_>>(), ["due"]);
        let out = c.apply(ChatEvent::TurnEnded { end: TurnEnd::Completed }, 5);
        assert!(out.commands.iter().any(|cmd| matches!(cmd, ChatCommand::Send { message } if message.text == "due")));
    }

    #[test]
    fn invia_ora_senza_subagenti_interrompe_il_turno() {
        use crate::entity::chat::{ChatCommand, PermissionMode};
        let mut c = Conversation::new(PermissionMode::Ask);
        c.send(UserMessage::text("uno"), 1);
        c.send(UserMessage::text("due"), 2);
        let queued = c.queue()[0].message.id.clone();
        assert!(!send_now_waits(&c));
        let out = send_now(&mut c, &queued, 3).expect("parte subito");
        assert_eq!(out.commands, [ChatCommand::Interrupt]);
        assert!(c.is_interrupting());
    }

    /// Chiudere e riaprire Spritzer: testo, coda e messaggio in modifica ci sono ancora.
    #[test]
    fn la_bozza_torna_nel_pane() {
        let mut c = ChatPane::new(Engine::Claude);
        assert!(draft(&c).is_empty());
        let mut events = c.conversation.send(UserMessage::text("uno"), 1).events;
        events.extend(c.conversation.send(UserMessage::text("due"), 2).events);
        c.view.composer.insert("a metà\nfrase");
        let id = c.conversation.queue()[0].message.id.clone();
        assert!(c.conversation.start_edit(&id));
        c.view.composer.start_edit(&id, "due");
        c.view.composer.insert(" bis");
        let mut back = ChatPane::open(Engine::Claude, ChatFile::default(), events);
        put_draft(&mut back, draft(&c), 3);
        assert_eq!(back.view.composer.text(), "a metà\nfrase");
        let queue: Vec<_> = back.conversation.queue().iter().map(|q| (q.message.text.as_str(), q.held)).collect();
        assert_eq!(queue, [("due bis", true)]);
        assert_eq!(back.conversation.turn_started(), None);
    }
}
