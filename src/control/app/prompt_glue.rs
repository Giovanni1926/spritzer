//! Finestra del prompt (#137): apertura dal menu «Strumenti», dal menu dell'intestazione di un
//! pane agente e dall'incollato lungo (#139), destinazione, analisi con debounce, invio al pane
//! e copia.
//!
//! La vista e il testo del «Prima» stanno in `crate::boundary::ui::explorer::prompt_view`; qui
//! sta l'orchestrazione. La pipeline di analisi (segmentazione #134, riduzioni #135, emissione
//! #136, risoluzione #146, lint #148) non è ancora su `main`: questo modulo lascia il punto di
//! innesto in [`analyze_prompt`] e nel percorso di rianalisi, mentre pesi, editor, «Dopo» in
//! sola lettura, note con pulsanti, trasformazioni con «Annulla» e destinazione funzionano già.

use super::{App, MenuCtx};
use crate::boundary::ui::explorer::{PromptAnalysis, PromptOut};
use crate::boundary::platform::window::PromptColors;
use crate::boundary::ui::menu::{Menu, MenuItem};
use crate::entity::console::{Console, ConsoleKind};
use crate::entity::i18n::{lang, tr};
use crate::entity::layout::PaneId;
use crate::entity::prompt::queue::Reject;
use crate::entity::prompt::send::{SendCheck, Target, check_send};
use crate::entity::term::prompt as term_prompt;
use libghostty_vt::terminal::Mode;

/// Timer del ricalcolo del «Dopo» dopo una pausa nella scrittura.
pub(super) const ANALYSIS_TIMER: usize = 0x5054;
/// Pausa prima di rifare l'analisi (ms).
pub(super) const DEBOUNCE_MS: u32 = 120;

/// Da dove si è aperta la finestra del prompt.
#[allow(dead_code)]
pub(super) enum PromptOpen {
    /// Menu «Strumenti»: destinazione l'ultimo pane agente con il focus nella tab corrente.
    Tools,
    /// Menu dell'intestazione di un pane agente: destinazione quel pane.
    Pane(PaneId),
    /// Incollato lungo (#139): testo già nel «Prima» e pane di partenza.
    Text { text: String, pane: Option<PaneId> },
}

/// Stato della finestra del prompt tenuto dal control.
#[derive(Default)]
pub(super) struct PromptState {
    /// Pane di destinazione scelto (agente).
    pub(super) destination: Option<PaneId>,
    /// Ultimo pane agente che ha avuto il focus in ogni workspace/tab (indice di `App::tabs`).
    last_agent: Vec<Option<PaneId>>,
    /// Versione del testo per cui è armato il timer di analisi.
    pending_version: Option<u64>,
    /// Trasformazioni annullate dall'utente (id), passate alla prossima rianalisi.
    undone: Vec<usize>,
}

impl App {
    /// Apre la finestra del prompt o riporta davanti quella già esistente, impostandone la
    /// destinazione (I-05, #137).
    pub(super) fn open_prompt_window(&mut self, how: PromptOpen) {
        let (dest, initial) = match how {
            PromptOpen::Tools => (self.tools_prompt_destination(), None),
            PromptOpen::Pane(pane) => (Some(pane), None),
            PromptOpen::Text { text, pane } => (pane.or_else(|| self.current_agent_focus()), Some(text)),
        };
        self.prompt.destination = dest;
        self.prompt.pending_version = None;
        if !self.explorer.visible {
            self.toggle_explorer();
        }
        let c = match self.explorer.find_console_kind(ConsoleKind::Prompt) {
            Some(c) => {
                self.explorer.show_console(c);
                c
            }
            None => {
                self.explorer.open_console(ConsoleKind::Prompt);
                self.explorer.find_console_kind(ConsoleKind::Prompt).unwrap_or(Console { kind: ConsoleKind::Prompt, n: 1 })
            }
        };
        if let Some(text) = initial {
            self.explorer.set_prompt_text(c, &text, true);
        }
        self.prompt_analyze_now();
        self.prompt_sync_view_inner(true);
        self.relayout();
        self.invalidate();
        self.dock_invalidate();
    }

    /// Aggancio per l'incollato lungo (#139): apre la finestra con `text` nel «Prima», segnato
    /// come incollato, e destinazione `pane` (o il pane agente con il focus).
    #[allow(dead_code)]
    pub(super) fn open_prompt_window_with_text(&mut self, text: &str, pane: Option<PaneId>) {
        self.open_prompt_window(PromptOpen::Text { text: text.to_string(), pane });
    }

    fn is_agent_pane(&self, id: PaneId) -> bool {
        self.panes.get(&id).is_some_and(|p| p.app().is_some() || p.state.is_some())
    }

    fn current_agent_focus(&self) -> Option<PaneId> {
        let focus = self.tabs.get(self.active)?.layout.focus;
        self.is_agent_pane(focus).then_some(focus)
    }

    /// Destinazione dell'apertura dal menu «Strumenti»: l'ultimo pane agente con il focus nella
    /// tab corrente, altrimenti nessuna (I-05.8).
    fn tools_prompt_destination(&self) -> Option<PaneId> {
        let current = self.current_agent_focus();
        let last = self
            .prompt
            .last_agent
            .get(self.active)
            .copied()
            .flatten()
            .filter(|id| self.tabs.get(self.active).is_some_and(|t| t.contains(*id)) && self.is_agent_pane(*id));
        pick_tools_destination(current, last)
    }

    /// Aggiorna l'ultimo pane agente con il focus nella tab corrente.
    fn prompt_note_focus(&mut self) {
        let len = self.tabs.len();
        if self.prompt.last_agent.len() < len {
            self.prompt.last_agent.resize(len, None);
        } else if self.prompt.last_agent.len() > len {
            self.prompt.last_agent.truncate(len);
        }
        let focus = self.tabs.get(self.active).map(|t| t.layout.focus);
        if let Some(focus) = focus
            && self.is_agent_pane(focus)
        {
            self.prompt.last_agent[self.active] = Some(focus);
        }
    }

    /// Etichetta della destinazione scelta, se il pane esiste ancora.
    fn prompt_destination_label(&self) -> Option<String> {
        let id = self.prompt.destination?;
        if !self.panes.contains_key(&id) {
            return None;
        }
        Some(self.pane_name(id))
    }

    /// Allinea la barra delle azioni della vista alla destinazione corrente.
    fn prompt_sync_view_inner(&mut self, invalidate: bool) -> bool {
        let label = self.prompt_destination_label();
        let can_send = label.is_some();
        let changed = self.explorer.set_prompt_destination(label, can_send);
        if changed && invalidate {
            self.invalidate();
            self.dock_invalidate();
        }
        changed
    }

    /// Sincronizzazione della vista prima del disegno (la destinazione può cambiare con lo
    /// stato dei pane).
    pub(super) fn prompt_sync_view(&mut self) {
        self.prompt_sync_view_inner(false);
    }

    /// Scelta della destinazione dal menu del pulsante `?`.
    pub(super) fn choose_prompt_destination(&mut self, id: PaneId) {
        if !self.is_agent_pane(id) {
            return;
        }
        self.prompt.destination = Some(id);
        self.prompt_sync_view_inner(true);
        self.invalidate();
        self.dock_invalidate();
    }

    /// Apre il menu delle destinazioni (agenti della colonna AGENTI con il loro stato).
    fn open_prompt_destination_menu(&mut self, x: f32, y: f32) {
        let entries = self.sidebar_entries();
        let mut panes = Vec::new();
        let mut items: Vec<MenuItem> = Vec::new();
        for (_, id) in entries {
            let Some(p) = self.panes.get(&id) else { continue };
            if p.app().is_none() && p.state.is_none() {
                continue;
            }
            let name = self.pane_name(id);
            let label = match p.state.as_deref() {
                Some(s) if !s.is_empty() => format!("{name} - {s}"),
                _ => name,
            };
            panes.push(id);
            items.push(MenuItem::new(panes.len() as u32, &label));
        }
        if items.is_empty() {
            items.push(MenuItem::new(1, "Nessun agente in questa tab").disabled());
        }
        self.open_menu(Menu { items }, MenuCtx::PromptDest(panes), x, y);
    }

    /// Dopo ogni evento: aggiorna la destinazione, esegue le azioni chieste dalla vista e arma
    /// il timer del ricalcolo se il testo è cambiato.
    pub(super) fn prompt_after_event(&mut self) {
        self.prompt_note_focus();
        if let Some(id) = self.prompt.destination
            && !self.panes.contains_key(&id)
        {
            self.prompt.destination = None;
        }
        self.prompt_sync_view_inner(true);
        for out in self.explorer.take_prompt_out() {
            match out {
                PromptOut::Send => {
                    if self.prompt.destination.is_some() {
                        self.prompt_send(true);
                    }
                }
                PromptOut::PasteWithoutSend => {
                    if self.prompt.destination.is_some() {
                        self.prompt_send(false);
                    }
                }
                PromptOut::ChooseDestination(x, y) => self.open_prompt_destination_menu(x, y),
                PromptOut::UndoTransform(id) => {
                    if !self.prompt.undone.contains(&id) {
                        self.prompt.undone.push(id);
                    }
                    self.prompt_analyze_now();
                }
                PromptOut::NoteAction(_i) => {
                    // Innesto per le azioni delle note (Applica verifica, Scegli, Salva e invia…):
                    // arriveranno con #146, #148, #150 quando i moduli saranno su develop.
                }
            }
        }
        if let Some(snap) = self.explorer.prompt_snapshot() {
            if snap.version != snap.analyzed_version {
                if self.prompt.pending_version != Some(snap.version) {
                    self.win.set_timer(ANALYSIS_TIMER, DEBOUNCE_MS);
                    self.prompt.pending_version = Some(snap.version);
                }
            } else {
                self.prompt.pending_version = None;
            }
        }
    }

    /// Timer scaduto: ricalcola il «Dopo» una volta dopo la pausa nella scrittura.
    pub(super) fn prompt_timer(&mut self) {
        self.win.kill_timer(ANALYSIS_TIMER);
        self.prompt.pending_version = None;
        self.prompt_analyze_now();
    }

    /// Calcola subito l'analisi della finestra del prompt e la scrive nella vista.
    pub(super) fn prompt_analyze_now(&mut self) {
        let Some(snap) = self.explorer.prompt_snapshot() else {
            self.prompt.pending_version = None;
            return;
        };
        let analysis = analyze_prompt(&snap.text, &snap.pasted, &self.prompt.undone);
        self.explorer.set_prompt_analysis(snap.console, analysis, snap.version);
        self.prompt.pending_version = None;
        self.invalidate();
        self.dock_invalidate();
    }

    /// Stato del pane di destinazione per il controllo d'invio (#138). Lo schermo si rilegge qui:
    /// un dialogo appena comparso può non essere ancora nello stato del pane.
    fn prompt_target(&self, id: PaneId) -> Option<Target> {
        let p = self.panes.get(&id)?;
        Some(Target {
            agent: self.is_agent_pane(id),
            bracketed_paste: p.vt.terminal().mode(Mode::BRACKETED_PASTE).unwrap_or(false),
            dialog: p.state.as_deref() == Some("blocked")
                || term_prompt::awaiting_input(&p.vt.bottom_text(term_prompt::SCAN_ROWS)),
            working: p.state.as_deref() == Some("working"),
        })
    }

    /// Incolla il «Dopo» nel pane di destinazione, con Invio se `enter`, dopo i controlli di
    /// #138. Con l'agente al lavoro l'invio chiede conferma e mette il prompt nella coda del
    /// pane (#180); se la destinazione non può riceverlo il motivo va nella barra di stato.
    fn prompt_send(&mut self, enter: bool) {
        let Some(dest) = self.prompt.destination else { return };
        if !self.panes.contains_key(&dest) {
            self.prompt.destination = None;
            self.prompt_sync_view_inner(true);
            return;
        }
        let Some(snap) = self.explorer.prompt_snapshot() else { return };
        let text = snap.after;
        if text.is_empty() {
            return;
        }
        let Some(target) = self.prompt_target(dest) else { return };
        let check = check_send(target);
        let notice = check.notice(lang(), &self.pane_name(dest));
        match check {
            SendCheck::Refused(_) => self.status_msg = notice.unwrap_or_default(),
            SendCheck::ConfirmQueued if enter => {
                let t = self.theme;
                let colors = PromptColors { bg: t.mantle, fg: t.fg, muted: t.muted, field: t.surface, accent: t.accent, warn: t.warn, err: t.err };
                if !self.win.confirm(tr("Mettere il prompt in coda?"), &notice.unwrap_or_default(), tr("Metti in coda"), colors) {
                    return;
                }
                // Durante la domanda il turno può essere finito: la coda parte solo alla fine di
                // un turno, quindi si ricontrolla e in quel caso si manda subito.
                match self.prompt_target(dest).map(check_send) {
                    Some(SendCheck::Ready) => self.paste_to_pane(dest, &text, true),
                    Some(SendCheck::ConfirmQueued) => {
                        // La coda può essere ferma da quando l'agente precedente è uscito.
                        self.prompt_queue_resume(dest);
                        self.status_msg = match self.enqueue_prompt(dest, &text) {
                            Ok(_) => tr("prompt in coda: parte alla fine del turno").to_string(),
                            Err(Reject::Empty) => return,
                            Err(Reject::Full | Reject::Stopped) => tr("coda del prompt piena: il messaggio non è partito").to_string(),
                        };
                    }
                    Some(refused) => self.status_msg = refused.notice(lang(), &self.pane_name(dest)).unwrap_or_default(),
                    None => return,
                }
            }
            SendCheck::Ready | SendCheck::ConfirmQueued => self.paste_to_pane(dest, &text, enter),
        }
        self.prompt_sync_view_inner(true);
        self.invalidate();
    }

    /// Scrive `text` nel pane `id` (bracketed paste se attivo, escape colori rimossi) e preme
    /// Invio se richiesto.
    fn paste_to_pane(&mut self, id: PaneId, text: &str, enter: bool) {
        let Some(p) = self.panes.get(&id) else { return };
        let bracketed = p.vt.terminal().mode(Mode::BRACKETED_PASTE).unwrap_or(false);
        let text = text.replace("\r\n", "\r").replace('\n', "\r");
        let mut bytes = Vec::with_capacity(text.len() + 12);
        if bracketed {
            bytes.extend_from_slice(b"\x1b[200~");
        }
        bytes.extend_from_slice(text.replace('\x1b', "").as_bytes());
        if bracketed {
            bytes.extend_from_slice(b"\x1b[201~");
        }
        if enter {
            bytes.extend_from_slice(b"\r");
        }
        if let Some(p) = self.panes.get_mut(&id) {
            p.vt.scroll_to_bottom();
            p.vt.clear_selection();
            p.write(&bytes);
            if p.state.as_deref() == Some("blocked") {
                p.infer.on_user_input();
            }
        }
    }
}

/// Regola pura della destinazione da «Strumenti»: il pane agente con il focus vince; senza,
/// l'ultimo pane agente che l'ha avuto nella tab, se esiste ancora.
pub(super) fn pick_tools_destination(current_agent: Option<PaneId>, last_agent: Option<PaneId>) -> Option<PaneId> {
    current_agent.or(last_agent)
}

/// Analisi del testo della finestra del prompt.
///
/// Punto di innesto della pipeline quando i moduli prerequisito arriveranno su develop:
/// 1. segmentazione `#134` (`entity::prompt::segment::segment(text, pasted)`) in blocchi con
///    origine e tipo;
/// 2. riduzioni `#135` per tipo di blocco, con l'elenco delle trasformazioni reversibili
///    (`undo` escluse da `undone`) e il testo ridotto;
/// 3. emissione `#136` del «Dopo» (tag, domanda dopo il materiale, riferimenti in coda);
/// 4. risoluzione `#146` e lint `#148` per le note con intervallo, gravità e pulsante;
/// 5. pesi in token con la stima di `usage::estimate_tokens` (già calibrata da #133, che la
///    sostituisce con `entity::tokens::estimate`).
///
/// Finché i moduli non sono su questo branch, il «Dopo» coincide con il «Prima», senza note né
/// trasformazioni: la finestra mostra comunque le due sezioni, i pesi, l'editor e i pulsanti.
pub(super) fn analyze_prompt(text: &str, _pasted: &[std::ops::Range<usize>], _undone: &[usize]) -> PromptAnalysis {
    let after = text.to_string();
    PromptAnalysis {
        tokens_before: estimate_prompt_tokens(text),
        tokens_after: estimate_prompt_tokens(&after),
        after,
        notes: Vec::new(),
        transforms: Vec::new(),
    }
}

/// Peso in token del testo (via `usage::estimate_tokens`, che con #133 diventa calibrato).
pub(super) fn estimate_prompt_tokens(text: &str) -> u64 {
    crate::boundary::system::usage::estimate_tokens(text.chars().count() as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tools_destination_prefers_focused_agent_then_last() {
        assert_eq!(pick_tools_destination(Some(PaneId(2)), Some(PaneId(1))), Some(PaneId(2)));
        assert_eq!(pick_tools_destination(None, Some(PaneId(1))), Some(PaneId(1)));
        assert_eq!(pick_tools_destination(None, None), None);
    }

    #[test]
    fn empty_prompt_has_no_tokens_or_notes() {
        let a = analyze_prompt("", &[], &[]);
        assert_eq!(a.tokens_before, 0);
        assert_eq!(a.tokens_after, 0);
        assert!(a.after.is_empty());
        assert!(a.notes.is_empty());
        assert!(a.transforms.is_empty());
    }

    #[test]
    fn placeholder_analysis_keeps_text_and_weights() {
        let text = "il test di split non passa più";
        let a = analyze_prompt(text, &[0..text.len()], &[]);
        assert_eq!(a.after, text);
        assert_eq!(a.tokens_before, estimate_prompt_tokens(text));
        assert_eq!(a.tokens_after, a.tokens_before);
        assert!(a.tokens_before > 0);
    }
}
