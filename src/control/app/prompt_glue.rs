//! Finestra del prompt (#137): apertura dal menu «Strumenti», dal menu dell'intestazione di un
//! pane agente e dall'incollato lungo (#139), destinazione, analisi con debounce, invio al pane
//! e copia.
//!
//! La vista e il testo del «Prima» stanno in `crate::boundary::ui::explorer::prompt_view`; qui
//! sta l'orchestrazione. Il «Dopo» e le riduzioni vengono da `entity::prompt::pipeline`, le note
//! dal lint (#148) con «Applica» per le correzioni meccaniche (#189). Riferimenti risolti in
//! `prompt_refs_glue.rs`, tabelle SQL citate in `prompt_sql_glue.rs`, bozza in `prompt_draft_glue.rs`, costo e limiti in `prompt_cost_glue.rs`,
//! suggerimento di una sessione nuova in `prompt_session_glue.rs`, note dallo storico dei prompt in
//! `prompt_history_glue.rs`, variabili `{{…}}` in `prompt_vars_glue.rs`, file citati non salvati in
//! `prompt_unsaved_glue.rs`, libreria dei prompt in `prompt_library_glue.rs`, invio a più destinazioni in
//! `prompt_multi_glue.rs`, barra della destinazione in `prompt_destination_glue.rs`, confronto
//! fra destinazioni in `prompt_compare_glue.rs`.

use super::copy_provenance;
use super::prompt_applied_glue::{
    AppliedKind, AppliedNote, NoteMenuAction, applied_change, applied_matches_note, common_prefix_len,
};
use super::prompt_attach_glue::{self, PromptAttachState};
use super::prompt_claims_glue::{ClaimNote, CorrectionRef};
use super::prompt_compare_glue::{COMPARE_MENU_ID, CompareState};
use super::prompt_cost_glue::CostState;
use super::prompt_destination_glue::DestinationState;
use super::prompt_draft_glue::DraftState;
use super::prompt_history_glue::HistoryState;
use super::prompt_lint_glue::SessionContext;
use super::prompt_multi_glue::{MULTI_MENU_ID, MultiState};
use super::prompt_preview_glue::PreviewCache;
use super::prompt_prose_notes;
use super::prompt_risk_glue;
use super::prompt_verify_glue;
use super::prompt_refs_glue::{Found, RefAction, RefsState};
use crate::entity::prompt::resolve::Candidate;
use super::prompt_secrets_glue::mask_notes;
use super::prompt_sql_glue::PromptSqlState;
use super::prompt_session_glue::SessionNoteState;
use super::prompt_terms_glue::PromptTermsState;
use super::prompt_unsaved_glue::UnsavedState;
use super::prompt_vars_glue::{self, PromptValues, PromptVarsState};
use super::{App, MenuCtx};
use crate::boundary::platform::{capture, window};
use crate::boundary::system::{index, usage};
use crate::boundary::ui::explorer::{
    clipboard_set, FIXED_TRANSFORM, HeaderAction, LintRef, NoteCheck, NoteSeverity, PromptAnalysis, PromptNote, PromptOut,
    PromptTransform, StatsAction, StatsShown,
};
use crate::boundary::ui::menu::{Menu, MenuItem};
use crate::entity::console::{Console, ConsoleKind};
use crate::entity::i18n::{fill, lang, tr};
use crate::entity::layout::PaneId;
use crate::entity::prompt::attachments::{self, Screenshot};
use crate::entity::prompt::known::Known;
use crate::entity::prompt::notes_checklist::{Note as ChecklistNote, NotesChecklist};
use crate::entity::prompt::review::{self, Family};
use crate::entity::prompt::{emit, fix, lint, pipeline};
use crate::entity::prompt::secret::KnownSecrets;
use crate::entity::prompt::send::{SendCheck, Target, check_send};
use crate::entity::prompt::stats::{StatsFilter, aggregate};
use crate::entity::term::prompt as term_prompt;
use libghostty_vt::terminal::Mode;

/// Timer del ricalcolo del «Dopo» dopo una pausa nella scrittura.
pub(super) const ANALYSIS_TIMER: usize = 0x5054;
/// Pausa prima di rifare l'analisi (ms): più lunga del tempo fra due tasti, così mentre si scrive il
/// thread dell'interfaccia fa solo il disegno.
pub(super) const DEBOUNCE_MS: u32 = 300;
/// Timer dell'attesa delle note nuove sulla frase in corso (#210).
pub(super) const HOLD_TIMER: usize = 0x5057;
/// Timer delle ricerche pesanti rimandate finché si scrive (indice del progetto, modello).
pub(super) const SETTLE_TIMER: usize = 0x5058;

/// Da dove si è aperta la finestra del prompt.
#[allow(dead_code)]
pub(super) enum PromptOpen {
    /// Menu «Strumenti»: destinazione l'ultimo pane agente con il focus nella tab corrente.
    Tools,
    /// Menu dell'intestazione di un pane agente: destinazione quel pane.
    Pane(PaneId),
    /// Incollato lungo (#139): testo già nel «Prima» e pane di partenza.
    Text { text: String, pane: Option<PaneId> },
    /// Un `.prompt.md` aperto dall'albero o da Cerca file (#176).
    File(std::path::PathBuf),
    /// La matita di una conversazione: destinazione quel pane, senza collegare file (#252).
    Chat(PaneId),
}

/// Stato della finestra del prompt tenuto dal control.
#[derive(Default)]
pub(super) struct PromptState {
    /// Conversazioni come destinazione e campo da cui è partita la finestra (#252).
    pub(super) chat: super::prompt_chat_glue::ChatPromptState,
    /// Pane di destinazione scelto (agente).
    pub(super) destination: Option<PaneId>,
    /// Ultimo pane agente che ha avuto il focus in ogni workspace/tab (indice di `App::tabs`).
    last_agent: Vec<Option<PaneId>>,
    /// Versione del testo per cui è armato il timer di analisi.
    pub(super) pending_version: Option<u64>,
    /// Note a vista e note trattenute sulla frase in corso (#210).
    pub(super) hold: review::HoldState,
    /// Si sta scrivendo: le ricerche pesanti aspettano [`SETTLE_TIMER`].
    pub(super) writing: bool,
    /// Una ricerca pesante è stata rimandata in quest'analisi.
    pub(super) postponed: bool,
    /// Lunghezza totale degli intervalli incollati all'ultima analisi (#210).
    pasted_len: usize,
    /// Trasformazioni annullate dall'utente (id), passate alla prossima rianalisi.
    pub(super) undone: Vec<usize>,
    /// Pulsanti delle note mostrate, nello stesso ordine.
    pub(super) actions: Vec<NoteDo>,
    /// Note ignorate del prompt corrente e ricordo del workspace per quelle del lint (#190, #208).
    pub(super) checklist: NotesChecklist,
    /// Nota della checklist per ogni nota di `analysis.notes` (`None` per le note applicate).
    checklist_notes: Vec<Option<ChecklistNote>>,
    /// Per ogni nota della checklist: se il suo ignoramento si ricorda nel workspace (solo lint).
    checklist_remember: Vec<bool>,
    /// Note applicate (correzioni, scelte, correzioni aggiunte) da mostrare in «Fatte e ignorate».
    applied: Vec<AppliedNote>,
    /// Token del «Dopo» mostrato e testo del costo: se il costo cambia si ridisegna.
    pub(super) tokens_after: u64,
    pub(super) cost_label: Option<String>,
    pub(super) refs: RefsState,
    pub(super) draft: DraftState,
    pub(super) cost: CostState,
    /// File `.prompt.md` collegato (#176).
    pub(super) file: Option<super::prompt_file_glue::FileLink>,
    /// Testo che c'era quando si è collegato il file, tenuto in memoria per «Chiudi file».
    pub(super) before_file: Option<String>,
    pub(super) session: SessionNoteState,
    pub(super) unsaved: UnsavedState,
    pub(super) previews: PreviewCache,
    pub(super) past: HistoryState,
    /// Scheda «Statistiche» (#193): filtro corrente e se è aperta.
    pub(super) stats: StatsState,
    pub(super) vars: PromptVarsState,
    /// Tabelle SQL citate (#156).
    pub(super) sql: PromptSqlState,
    /// Indice dei termini per sessione (#171).
    pub(super) terms: PromptTermsState,
    pub(super) risk: super::prompt_risk_glue::PromptRiskState,
    /// Proposta di verifica dal terminale o dal progetto (#150).
    pub(super) verify: super::prompt_verify_glue::PromptVerifyState,
    /// Tipo di compito e perimetro dichiarato (#164).
    pub(super) task: super::prompt_task_glue::PromptTaskState,
    /// Controlli dell'hook scritti per la sessione di destinazione (#161).
    pub(super) controls: super::prompt_controls_glue::PromptControlsState,
    /// Conflitti fra prompt e file di istruzioni (#173).
    pub(super) conflicts: super::prompt_conflicts_glue::PromptConflictsState,
    /// Allegati (#182).
    pub(super) attach: PromptAttachState,
    /// Libreria dei prompt (#178).
    pub(super) library: super::prompt_library_glue::PromptLibraryState,
    /// Punto della sessione usato per la gravità delle note mostrate (#148).
    pub(super) lint_context: Option<SessionContext>,
    /// Più destinazioni (#181).
    pub(super) multi: MultiState,
    /// Confronto del «Dopo» fra destinazioni (#194).
    pub(super) compare: CompareState,
    /// Controllo del file di istruzioni collegato (#158).
    pub(super) instructions: super::prompt_instructions_glue::PromptInstructionsState,
    /// Destinazione scelta a mano, ricordata fra una finestra e l'altra (#184).
    pub(super) bar: DestinationState,
    /// Risoluzione dalla descrizione a parole ai file probabili (#147).
    pub(super) describe: super::prompt_describe_glue::DescribeState,
    /// Vincoli del progetto in `.spritzer/constraints.json` (#167).
    pub(super) constraints: super::prompt_constraints_glue::ConstraintsState,
    /// Controllo del materiale incollato e sonde sulle porte locali (#169).
    pub(super) material: super::prompt_material_glue::PromptMaterialState,
    /// Piano a micro-prompt con conferma (#187).
    pub(super) microplan: super::prompt_microplan_glue::MicroPlanState,
    /// Affermazioni sul progetto verificate (#165).
    pub(super) claims: super::prompt_claims_glue::ClaimsState,
    /// Raggio d'azione e divisione del lavoro (#168).
    pub(super) impact: super::prompt_impact_glue::ImpactState,
    /// Dizionari del controllo ortografico (#188).
    pub(super) spelling: super::prompt_spell_glue::SpellingState,
}

/// Stato della scheda «Statistiche» della finestra del prompt.
#[derive(Default)]
pub(super) struct StatsState {
    open: bool,
    filter: StatsFilter,
}

/// Esito di [`App::prompt_send_to`].
pub(super) enum SendStep {
    /// Fermato prima dell'invio (dato ancora in lettura, testo vuoto, pane sparito, costo rifiutato).
    Stopped,
    /// I controlli sono passati o l'invio è stato rifiutato; `before` è il testo «Prima».
    Done { sent: bool, before: String },
}

/// Cosa fa il pulsante di una nota.
#[derive(Clone)]
pub(super) enum NoteDo {
    Nothing,
    /// Correzione meccanica del lint.
    Fix(fix::Suggestion),
    /// Sostituzione proposta dall'analisi della prosa: un'eccezione da scrivere, una frase da togliere.
    Edit { range: std::ops::Range<usize>, replacement: String },
    /// Aggiunge la frase di verifica proposta («Verifica assente», #150).
    Verify(String),
    Reference(RefAction),
    /// «Salva e invia» sui file citati non salvati (#153).
    SaveAndSend,
    /// «Copia» della nota di passaggio (testo già oscurato).
    Copy(String),
    /// «Ignora» su una parola sconosciuta, solo in questo workspace (#188).
    SpellIgnore(String),
    /// Nota ortografica con le forme proposte: senza `choice` esegue «Ignora», con `choice`
    /// applica la forma scelta.
    Spell {
        range: std::ops::Range<usize>,
        suggestions: Vec<String>,
        word: String,
    },
    /// Applica una correzione ortografica singola.
    SpellReplace {
        range: std::ops::Range<usize>,
        replacement: String,
    },
    /// «Aggiungi la correzione» di un'affermazione smentita.
    ClaimCorrection(CorrectionRef),
    /// «Dividi in workspace…»: apre il menu della proposta di divisione del lavoro (#168).
    Split(crate::entity::prompt::impact::SplitPlan),
}

impl App {
    /// Apre la finestra del prompt o riporta davanti quella già esistente, impostandone la
    /// destinazione (I-05, #137).
    pub(super) fn open_prompt_window(&mut self, how: PromptOpen) {
        // Il file da collegare: quello aperto, o il `.prompt.md` a vista quando la finestra non ne
        // ha già uno.
        let file = match &how {
            PromptOpen::File(path) => Some(path.clone()),
            PromptOpen::Tools | PromptOpen::Pane(_) => self.prompt_file_shown(),
            PromptOpen::Text { .. } | PromptOpen::Chat(_) => None,
        };
        let how_pane = matches!(how, PromptOpen::Pane(_) | PromptOpen::Chat(_));
        // Riaperta da altrove: un invio non deve più svuotare il campo di una conversazione.
        self.prompt.chat.forget_origin();
        let (dest, initial) = match how {
            PromptOpen::Tools | PromptOpen::File(_) => (self.prompt_opening_destination(), None),
            PromptOpen::Pane(pane) | PromptOpen::Chat(pane) => (Some(pane), None),
            PromptOpen::Text { text, pane } => (pane.or_else(|| self.current_agent_focus()), Some(text)),
        };
        // «Invia a» di un pane sceglie quella destinazione.
        if how_pane {
            self.prompt_multi_cancel();
        }
        self.prompt.destination = dest;
        self.prompt.pending_version = None;
        self.prompt.hold.clear();
        self.win.kill_timer(HOLD_TIMER);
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
        // Finestra vuota: torna la bozza di questa destinazione (non quando si apre un file).
        if file.is_none()
            && self.prompt.file.is_none()
            && self.explorer.prompt_snapshot().is_some_and(|s| s.text.trim().is_empty())
            && let Some((draft, templates)) = self.prompt_draft_restore()
        {
            self.explorer.set_prompt_text(c, &draft, false);
            if let Some(templates) = templates {
                self.explorer.set_prompt_templates(c, &templates);
            }
        }
        // Punto di partenza della bozza: ciò che si aggiunge da qui in poi è una modifica.
        if let Some(snap) = self.explorer.prompt_snapshot() {
            self.prompt_draft_track(&snap.text);
        }
        if let Some(path) = file {
            self.prompt_file_bind(&path);
        }
        if let Some(text) = initial {
            self.explorer.append_prompt_pasted(c, &text);
        }
        self.prompt_compare_cancel();
        self.prompt.refs.forget_results();
        self.prompt.describe.forget();
        self.prompt.claims.forget_results();
        self.prompt_impact_forget();
        self.prompt_analyze_now();
        self.prompt_sync_view_inner(true);
        if self.prompt.stats.open {
            self.prompt_stats_sync();
        }
        self.relayout();
        self.invalidate();
        self.dock_invalidate();
    }

    /// Aggancio per l'incollato lungo (#139): apre la finestra con `text` nel «Prima», segnato
    /// come incollato, e destinazione `pane` (o il pane agente con il focus).
    pub(super) fn open_prompt_window_with_text(&mut self, text: &str, pane: Option<PaneId>) {
        self.open_prompt_window(PromptOpen::Text { text: text.to_string(), pane });
    }

    /// Terminale in cui gira un agente: un posto dove si può incollare un prompt. Le conversazioni
    /// sono destinazioni a parte ([`App::is_prompt_target`]).
    pub(super) fn is_agent_pane(&self, id: PaneId) -> bool {
        self.panes.get(&id).is_some_and(|p| p.term().is_some() && (p.app().is_some() || p.state.is_some()))
    }

    fn current_agent_focus(&self) -> Option<PaneId> {
        let focus = self.tabs.get(self.active)?.layout.focus;
        self.is_prompt_target(focus).then_some(focus)
    }

    /// Destinazione dell'apertura dal menu «Strumenti»: l'ultimo pane agente con il focus nella
    /// tab corrente, altrimenti nessuna (I-05.8).
    pub(super) fn tools_prompt_destination(&self) -> Option<PaneId> {
        let current = self.current_agent_focus();
        let last = self
            .prompt
            .last_agent
            .get(self.active)
            .copied()
            .flatten()
            .filter(|id| self.tabs.get(self.active).is_some_and(|t| t.contains(*id)) && self.is_prompt_target(*id));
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
            && self.is_prompt_target(focus)
        {
            self.prompt.last_agent[self.active] = Some(focus);
        }
    }

    /// Etichetta della destinazione scelta, se il pane esiste ancora.
    pub(super) fn prompt_destination_label(&self) -> Option<String> {
        let id = self.prompt.destination?;
        if !self.panes.contains_key(&id) {
            return None;
        }
        Some(self.pane_name(id))
    }

    /// Allinea la barra delle azioni della vista alla destinazione corrente.
    pub(super) fn prompt_sync_view_inner(&mut self, invalidate: bool) -> bool {
        let label = self.prompt_destination_label();
        let can_send = label.is_some();
        let look = self.prompt_target_look();
        let changed = self.explorer.set_prompt_destination(label, can_send)
            | self.explorer.set_prompt_look(&look)
            | self.explorer.set_prompt_after_pinned(self.config.prompt_after_pinned)
            | self.prompt_queue_sync()
            | self.prompt_multi_sync()
            | self.prompt_microplan_sync();
        // Dopo la scelta a più destinazioni, che la barra riassume.
        let changed = changed | self.prompt_destination_bar_sync() | self.prompt_compare_sync() | self.prompt_settings_sync();
        if changed && invalidate {
            self.invalidate();
            self.dock_invalidate();
        }
        self.prompt_cache_refresh(invalidate);
        changed
    }

    /// Sincronizzazione della vista prima del disegno (la destinazione può cambiare con lo
    /// stato dei pane).
    pub(super) fn prompt_sync_view(&mut self) {
        self.prompt_sync_view_inner(false);
    }

    /// Scelta della destinazione dal menu della barra o della freccia accanto a «Invia».
    pub(super) fn choose_prompt_destination(&mut self, id: PaneId) {
        if !self.is_prompt_target(id) {
            return;
        }
        let was_multi = self.prompt.multi.selecting();
        let had_compare = self.prompt.compare.open.is_some();
        self.prompt_multi_cancel();
        self.prompt_compare_cancel();
        let changed = self.prompt_apply_destination(id);
        if !changed && !was_multi && !had_compare {
            return;
        }
        self.prompt_sync_view_inner(true);
        self.invalidate();
        self.dock_invalidate();
    }

    /// Porta la finestra sul pane `id` (che deve essere un pane agente): ricorda la scelta, sposta
    /// la bozza e rifà l'analisi se la destinazione è cambiata. True se è cambiata.
    pub(super) fn prompt_apply_destination(&mut self, id: PaneId) -> bool {
        if !self.is_prompt_target(id) {
            return false;
        }
        let changed = self.prompt.destination != Some(id);
        self.prompt_destination_remember(id);
        if !changed {
            return false;
        }
        let old = self.prompt.destination.map_or(0, |d| d.0);
        self.prompt.destination = Some(id);
        // Con un file collegato la bozza è la copia del file e non segue la destinazione.
        if self.prompt.file.is_none()
            && let Some(snap) = self.explorer.prompt_snapshot()
        {
            self.prompt_draft_move(old, &snap.text);
        }
        // Il contesto delle note, «Dopo», cache e costo dipendono dalla destinazione.
        self.prompt_analyze_now();
        true
    }

    /// Apre il menu «⋯» della barra delle azioni con i pulsanti che non ci sono stati e le voci
    /// fisse (Incolla senza inviare, Inserisci i consigli come checklist, Confronta
    /// destinazioni, Statistiche).
    fn open_prompt_header_menu(&mut self, actions: Vec<HeaderAction>, x: f32, y: f32) {
        let mut overflow: Vec<HeaderAction> = Vec::new();
        let mut fixed: Vec<HeaderAction> = Vec::new();
        for a in actions {
            if a.is_fixed_menu() {
                if !fixed.contains(&a) {
                    fixed.push(a);
                }
            } else if !overflow.contains(&a) {
                overflow.push(a);
            }
        }
        let mut items: Vec<MenuItem> = Vec::new();
        for a in overflow {
            items.push(self.prompt_menu_item(a));
        }
        if !items.is_empty() && !fixed.is_empty() {
            items.push(MenuItem::separator());
        }
        for a in fixed {
            if a == HeaderAction::CompareDestinations && !items.is_empty() && !items.last().is_some_and(|it| it.separator) {
                items.push(MenuItem::separator());
            }
            items.push(self.prompt_menu_item(a));
        }
        if items.is_empty() {
            return;
        }
        self.open_prompt_menu(Menu { items }, MenuCtx::PromptActions, x, y);
    }

    /// Voce del menu «⋯» per l'azione `a`, spenta quando in questo momento non ha effetto.
    fn prompt_menu_item(&mut self, a: HeaderAction) -> MenuItem {
        let mut item = MenuItem::new(a.menu_id(), a.label());
        if a == HeaderAction::Copy
            && let Some(key) = self.keymap.shortcut(crate::entity::keymap::Action::PromptCopy)
        {
            item = item.shortcut(&key);
        }
        if a == HeaderAction::Capture
            && let Some(key) = self.keymap.shortcut(crate::entity::keymap::Action::PromptCapture)
        {
            item = item.shortcut(&key);
        }
        if a == HeaderAction::SaveFile {
            item = item.shortcut("Ctrl+S");
        }
        let enabled = match a {
            HeaderAction::PasteWithoutSend => self.prompt.destination.is_some() && !self.prompt.multi.selecting(),
            HeaderAction::CompareDestinations => self.prompt_compare_available(),
            HeaderAction::Copy => self.explorer.prompt_snapshot().is_some_and(|s| !s.after.is_empty()),
            HeaderAction::Capture => true,
            HeaderAction::DiscardDraft => self.explorer.prompt_snapshot().is_some_and(|s| !s.text.trim().is_empty()),
            HeaderAction::SaveFile | HeaderAction::CloseFile => self.prompt.file.is_some(),
            HeaderAction::InsertChecklist => self.explorer.prompt_has_open_notes(),
            HeaderAction::SplitSteps | HeaderAction::Library | HeaderAction::Stats => true,
        };
        if !enabled {
            item = item.disabled();
        }
        item
    }

    /// Apre il menu delle destinazioni (pane agente della tab con il loro stato), dalla barra e
    /// dalla freccia accanto a «Invia».
    fn open_prompt_destination_menu(&mut self, x: f32, y: f32) {
        let mut panes = Vec::new();
        let mut items: Vec<MenuItem> = Vec::new();
        for d in self.prompt_destinations() {
            let name = self.prompt_destination_name(&d);
            let label = super::prompt_destination_glue::destination_menu_label(&name, &d);
            panes.push(d.pane);
            items.push(MenuItem::new(panes.len() as u32, &label));
        }
        if items.is_empty() {
            items.push(MenuItem::new(1, tr("Nessun agente in questa tab")).disabled());
        }
        if self.prompt_multi_available() {
            items.push(MenuItem::new(MULTI_MENU_ID, tr("Più destinazioni…")));
        }
        if self.prompt_compare_available() {
            items.push(MenuItem::new(COMPARE_MENU_ID, tr("Confronta destinazioni")));
        }
        self.open_prompt_menu(Menu { items }, MenuCtx::PromptDest(panes), x, y);
    }

    /// Dopo ogni evento: aggiorna la destinazione, esegue le azioni chieste dalla vista e arma
    /// il timer del ricalcolo se il testo è cambiato.
    pub(super) fn prompt_after_event(&mut self) {
        self.prompt_note_focus();
        self.prompt_note_file();
        if let Some(id) = self.prompt.destination
            && (!self.panes.contains_key(&id)
                || !self.tabs.get(self.active).is_some_and(|t| t.contains(id))
                || !self.is_prompt_target(id))
        {
            self.prompt.destination = None;
            if self.explorer.prompt_snapshot().is_some() {
                self.prompt_analyze_data();
            }
        }
        self.prompt_sync_view_inner(true);
        for out in self.explorer.take_prompt_out() {
            match out {
                PromptOut::Send => {
                    if self.prompt_has_destination() {
                        self.prompt_send(true);
                    }
                }
                PromptOut::PasteWithoutSend => {
                    if self.prompt.destination.is_some() {
                        self.prompt_send(false);
                    }
                }
                PromptOut::CaptureScreenshot => self.prompt_capture_screenshot(),
                PromptOut::ChooseDestination(x, y) => self.open_prompt_destination_menu(x, y),
                PromptOut::UndoTransform(id) => {
                    apply_undo(&mut self.prompt.undone, id);
                    self.prompt_analyze_now();
                }
                PromptOut::RedoTransform(id) => {
                    apply_redo(&mut self.prompt.undone, id);
                    self.prompt_analyze_now();
                }
                PromptOut::AfterPinned(pinned) => {
                    if self.config.set_prompt_after_pinned(pinned)
                        && let Err(e) = self.config.save()
                    {
                        self.status_msg = fill("salvataggio impostazioni: {}", &[&e.to_string()]);
                    }
                    // La scelta locale resta anche se il salvataggio non riesce.
                    self.explorer.set_prompt_after_pinned(self.config.prompt_after_pinned);
                    self.invalidate();
                    self.dock_invalidate();
                }
                PromptOut::NoteAction(i, x, y) => self.prompt_note_action(i, None, x, y),
                PromptOut::SpellAdd(word) => {
                    let fresh = self.explorer.prompt_snapshot().is_some_and(|s| s.version == s.analyzed_version);
                    if fresh {
                        self.prompt_spell_add(&word);
                    } else {
                        self.prompt_analyze_now();
                    }
                }
                PromptOut::SpellFix { notes, choice } => self.prompt_spell_fix(&notes, choice),
                PromptOut::SpellFixAll => self.prompt_spell_fix_all(),
                PromptOut::NoteChoice(i, k) => self.prompt_note_action(i, Some(k), 0.0, 0.0),
                PromptOut::NoteMenu(i, x, y) => self.prompt_note_menu(i, x, y),
                PromptOut::ToggleNoteCheck(i) => self.prompt_checklist_toggle(i),
                PromptOut::RestoreApplied(i, x, y) => self.prompt_restore_applied(i, x, y),
                PromptOut::InsertChecklist => self.prompt_checklist_insert(),
                PromptOut::DiscardDraft => self.prompt_draft_discard(),
                PromptOut::OpenFile(spot) => self.prompt_open_spot(&spot),
                PromptOut::OpenPromptFile(path) => self.open_prompt_window(PromptOpen::File(path)),
                PromptOut::SaveFile => {
                    self.prompt_file_save();
                }
                PromptOut::CloseFile => self.prompt_file_close(),
                PromptOut::RemoveAttachment(i) => self.prompt_attach_remove(i),
                PromptOut::DismissAttachNotes => self.prompt_attach_dismiss(),
                PromptOut::Queue(pane, action) => self.prompt_queue_action(pane, action),
                PromptOut::Library(op) => self.prompt_library(op),
                PromptOut::MuteRule(rule) => self.prompt_lint_mute(rule),
                PromptOut::Multi(action) => self.prompt_multi_action(action),
                PromptOut::Compare(action) => self.prompt_compare_action(action),
                PromptOut::OpenCompare => self.prompt_compare_open(),
                PromptOut::Microplan(action) => self.prompt_microplan_action(action),
                PromptOut::HeaderMenu(actions, x, y) => self.open_prompt_header_menu(actions, x, y),
                PromptOut::Stats(action) => self.prompt_stats_action(action),
                PromptOut::Settings(op) => self.prompt_settings_op(op),
            }
        }
        self.prompt_library_sync();
        self.prompt_card_wait();
        self.prompt_card_previews();
        self.prompt_file_sync();
        self.prompt_unsaved_changed();
        let snap = self.explorer.prompt_snapshot();
        if snap.is_none() {
            // Finestra chiusa durante la pausa: la bozza non deve perdere le ultime parole.
            self.prompt_compare_cancel();
            self.prompt_draft_flush();
            self.prompt.chat.forget_origin();
            self.prompt.hold.clear();
            self.win.kill_timer(HOLD_TIMER);
            self.win.kill_timer(SETTLE_TIMER);
        }
        if let Some(snap) = snap {
            self.prompt_draft_track(&snap.text);
            self.prompt_file_after_track(snap.console, &snap.text);
            if snap.version != snap.analyzed_version {
                if self.prompt.pending_version != Some(snap.version) {
                    self.win.set_timer(ANALYSIS_TIMER, DEBOUNCE_MS);
                    self.prompt.pending_version = Some(snap.version);
                    // La pausa di due secondi delle note trattenute riparte dall'ultima modifica.
                    self.prompt.hold.edited(snap.version, std::time::Instant::now());
                    self.win.kill_timer(HOLD_TIMER);
                    // Le ricerche sul testo di prima non servono più: si fermano subito.
                    self.win.kill_timer(SETTLE_TIMER);
                    self.prompt.describe.interrupt();
                    self.prompt_prose_pause();
                }
            } else {
                self.prompt.pending_version = None;
                // Il cursore è uscito dalla frase in attesa: le note compaiono subito.
                if self.prompt.hold.left(&snap.text, snap.cursor) || self.prose.left(&snap.text, snap.cursor) {
                    self.prompt_analyze_now();
                } else {
                    // Il focus può essere cambiato: la barra scrive la stima o il motivo per cui manca.
                    self.prompt_refresh();
                }
            }
        }
    }

    /// Timer scaduto: ricalcola il «Dopo» una volta dopo la pausa nella scrittura.
    pub(super) fn prompt_timer(&mut self) {
        self.win.kill_timer(ANALYSIS_TIMER);
        self.prompt.pending_version = None;
        self.prompt_analyze_inner(false);
    }

    /// Timer delle note trattenute scaduto: la pausa senza scrivere è finita, le note compaiono.
    pub(super) fn prompt_hold_timer(&mut self) {
        self.win.kill_timer(HOLD_TIMER);
        self.prompt_analyze_now();
    }

    /// Chi scriveva si è fermato: partono le ricerche rimandate.
    pub(super) fn prompt_settle_timer(&mut self) {
        self.win.kill_timer(SETTLE_TIMER);
        self.prompt_analyze_data();
    }

    /// Calcola subito l'analisi della finestra del prompt e la scrive nella vista, mostrando
    /// tutte le note. Solo per i gesti espliciti (apertura, invio, pesi, azione su una nota,
    /// cambio destinazione): per i dati arrivati c'è [`Self::prompt_analyze_data`].
    pub(super) fn prompt_analyze_now(&mut self) {
        self.prompt_analyze_inner(true);
    }

    /// Analisi rifatta per un dato arrivato in sottofondo (indice, sessione, claims, git,
    /// dizionari…): «Dopo», pesi, conteggi e note a vista si aggiornano, le note trattenute sulla
    /// frase in corso continuano ad aspettare la loro pausa (#210).
    pub(super) fn prompt_analyze_data(&mut self) {
        // Il testo è cambiato e la sua analisi è già in arrivo: userà anche questi dati.
        if self.prompt.pending_version.is_some() {
            return;
        }
        self.prompt_analyze_inner(false);
    }

    /// Analisi della finestra: con `force_release` falso (dopo una modifica o per un dato arrivato)
    /// le note nuove sulla frase in corso restano in attesa; «Dopo», pesi e invio sono sempre
    /// immediati (#210).
    pub(super) fn prompt_analyze_inner(&mut self, force_release: bool) {
        self.win.kill_timer(HOLD_TIMER);
        let Some(snap) = self.explorer.prompt_snapshot() else {
            self.prompt.pending_version = None;
            self.prompt.hold.clear();
            return;
        };
        let (forced, pasted_len) = review::release_for_analysis(force_release, self.prompt.pasted_len, &snap.pasted);
        self.prompt.pasted_len = pasted_len;
        let now = std::time::Instant::now();
        let settle = self.prompt.hold.settle_left(now).filter(|_| !forced);
        self.prompt.writing = settle.is_some();
        self.prompt.postponed = false;
        let release = self.prompt.hold.release_for(snap.version, forced, now);
        self.prompt_attach_check();
        self.prompt_terms_begin();
        // Un file di istruzioni collegato ha le sue note, non quelle di un prompt (#158).
        if let Some(mut analysis) = self.prompt_instructions_analysis(&snap.text) {
            self.prompt_task_clear();
            self.prompt_verify_clear();
            self.prompt.claims.disarm();
            analysis.cost = self.prompt_cost_label(analysis.tokens_after);
            let mut actions = vec![NoteDo::Nothing; analysis.notes.len()];
            self.prompt_hold_notes(&mut analysis, &mut actions, &snap.text, snap.cursor, release);
            reorder_notes(&mut analysis.notes, &mut actions);
            self.prompt.actions = actions;
            self.prompt_checklist_apply(&mut analysis, &snap.text, &KnownSecrets::new());
            self.prompt.tokens_after = analysis.tokens_after;
            self.prompt.cost_label = analysis.cost.clone();
            self.explorer.set_prompt_analysis(snap.console, analysis, snap.version);
            self.prompt.pending_version = None;
            self.prompt_compare_refresh();
            self.invalidate();
            self.dock_invalidate();
            return;
        }
        let files = self.prompt_workspace_files();
        let root_str = self.tabs.get(self.active).map(|t| t.cwd.clone()).unwrap_or_default();
        let root = std::path::PathBuf::from(&root_str);
        let known_raw = copy_provenance::known_blocks(&snap.text, &snap.pasted, &snap.copies, &root);
        // Le sezioni vuote dei template si tolgono prima di ogni analisi: titoli e domande non
        // contano come testo scritto e non arrivano a «Dopo», pesi, note o controlli.
        let stripped = strip_sections(&snap.text, &snap.pasted, &known_raw);
        let clean = stripped.text.as_str();
        let pasted = stripped.pasted.as_slice();
        let known = stripped.known.as_slice();
        let removed = stripped.removed.as_slice();
        let material = pipeline::material_known(clean, pasted, known);
        let mut found = self.prompt_references(clean, &material, &files);
        let session_note = self.prompt_session_analyzed(clean, &material, &files, &found);
        let unsaved_note = self.prompt_unsaved_analyzed(&found);
        // I valori dei segreti vivono solo per la durata di questa analisi.
        let empty = clean.is_empty() && self.prompt.attach.list.is_empty();
        let secrets = if empty { KnownSecrets::new() } else { self.prompt_known_secrets() };
        self.prompt_sql_references(clean, &material, &secrets, &mut found);
        let claim_notes = self.prompt_claims_analyzed(&root_str, clean, &material, &mut found, &secrets);
        let values = self.prompt_vars_values(clean);
        found.risk = self.prompt_risk_facts(clean);
        let impact_items = self.prompt_impact_notes(&root_str, clean, &material, &found);
        let session = self.prompt_session_context();
        let mut lint_ctx = session.lint(lang(), self.prompt_lint_disabled());
        lint_ctx.template_used = snap.template_used;
        found.verify = self.prompt_verify_propose(clean, &material, &lint_ctx);
        let (mut analysis, mut actions) = analyze_prompt(
            clean,
            pasted,
            known,
            &self.prompt.undone,
            &files,
            &lint_ctx,
            found,
            &secrets,
            &values,
            self.config.prompt_reduce_min_tokens,
        );
        // Controllo ortografico e grammaticale del «Prima» (#188).
        let mut spell_notes = self.prompt_spell_notes(clean, &material);
        mask_notes(&mut spell_notes, &secrets);
        for note in spell_notes {
            let word = clean.get(note.range.clone()).unwrap_or_default().to_string();
            let action = if !note.choices.is_empty() {
                NoteDo::Spell { range: note.range.clone(), suggestions: note.choices.clone(), word }
            } else if note.action.is_some() {
                NoteDo::SpellIgnore(word)
            } else {
                NoteDo::Nothing
            };
            analysis.notes.push(note);
            actions.push(action);
        }
        let material_lang = lint_ctx.lang;
        self.prompt.lint_context = None;
        let has_verify_note = analysis.rules.iter().any(|r| r.rule == lint::RuleId::VerificaAssente);
        let mut task_notes = self.prompt_task_notes(clean, &lint_ctx, has_verify_note);
        let conflict_notes = self.prompt_conflicts_notes(clean, &material, &lint_ctx, &secrets);
        let prose = self.prompt_prose_found(clean, &prompt_prose_notes::unread(clean, pasted, known, &material), &files, &lint_ctx, &secrets, release);
        match settle {
            Some(ms) if self.prompt.postponed => self.win.set_timer(SETTLE_TIMER, ms),
            _ => self.win.kill_timer(SETTLE_TIMER),
        }
        self.prompt.lint_context = Some(session);
        mask_notes(&mut task_notes, &secrets);
        for note in task_notes {
            analysis.notes.push(note);
            actions.push(NoteDo::Nothing);
        }
        let mut constraint_notes = self.prompt_constraints_notes(clean, &material, &files);
        mask_notes(&mut constraint_notes, &secrets);
        for note in constraint_notes {
            analysis.notes.push(note);
            actions.push(NoteDo::Nothing);
        }
        let mut material_notes = self.prompt_material_notes(clean, pasted, known, material_lang);
        mask_notes(&mut material_notes, &secrets);
        for note in material_notes {
            analysis.notes.push(note);
            actions.push(NoteDo::Nothing);
        }
        let limit_title = tr("File oltre il limite");
        for ClaimNote { note, correction, confirmed, .. } in claim_notes {
            let duplicate = confirmed
                && analysis.notes.iter().any(|n| {
                    n.title == limit_title && n.range.start < note.range.end && note.range.start < n.range.end
                });
            if duplicate {
                continue;
            }
            analysis.notes.push(note);
            actions.push(correction.map_or(NoteDo::Nothing, NoteDo::ClaimCorrection));
        }
        let mut impact_notes: Vec<PromptNote> = impact_items.iter().map(|item| item.note.clone()).collect();
        mask_notes(&mut impact_notes, &secrets);
        for (item, note) in impact_items.into_iter().zip(impact_notes) {
            analysis.notes.push(note);
            actions.push(item.split.map_or(NoteDo::Nothing, NoteDo::Split));
        }
        let min_tokens = self.config.prompt_reduce_min_tokens;
        prompt_attach_glue::append(&mut analysis, &self.prompt.attach.list, &self.prompt.undone, &files, &secrets, min_tokens);
        if let Some((note, text)) = self.prompt_passage_analyzed() {
            analysis.notes.insert(0, note);
            actions.insert(0, NoteDo::Copy(text));
        }
        if let Some(note) = unsaved_note {
            analysis.notes.insert(0, note);
            actions.insert(0, NoteDo::SaveAndSend);
        }
        if let Some(note) = session_note {
            // In cima: decide dove mandare tutto il resto.
            analysis.notes.insert(0, note);
            actions.insert(0, NoteDo::Nothing);
        }
        // In fondo: riguarda le abitudini più che questo prompt.
        self.prompt_past_scan();
        for note in self.prompt_past_notes(clean) {
            analysis.notes.push(note);
            actions.push(NoteDo::Nothing);
        }
        // Conflitti informativi con i file di istruzioni (#173): per ultima.
        for note in conflict_notes {
            analysis.notes.push(note);
            actions.push(NoteDo::Nothing);
        }
        self.prompt_prose_add(&mut analysis, &mut actions, prose, &secrets);
        // Le note erano calcolate sul testo senza sezioni vuote: tornano sulle posizioni del «Prima».
        to_original(&mut analysis, &mut actions, removed);
        // Note nuove sulla frase in corso: restano in attesa finché il cursore non esce o passano
        // due secondi senza scrivere (#210).
        self.prompt_hold_notes(&mut analysis, &mut actions, &snap.text, snap.cursor, release);
        // Elenco di oggi: nuovo ordine di gruppo, famiglia e posizione nel testo (#202).
        reorder_notes(&mut analysis.notes, &mut actions);
        self.prompt_checklist_apply(&mut analysis, &snap.text, &secrets);
        analysis.cost = self.prompt_cost_label(analysis.tokens_after);
        self.prompt.actions = actions;
        self.prompt.tokens_after = analysis.tokens_after;
        self.prompt.cost_label = analysis.cost.clone();
        self.explorer.set_prompt_analysis(snap.console, analysis, snap.version);
        self.prompt_terms_show(snap.console);
        self.prompt_attach_sync();
        self.prompt.pending_version = None;
        self.prompt_compare_refresh();
        self.invalidate();
        self.dock_invalidate();
    }

    /// Toglie dalle note mostrate quelle nuove sulla frase in corso (se `release` falso),
    /// insieme alle loro azioni: segno, riga del pannello e «N da decidere» aspettano insieme.
    /// Aggiorna lo stato e arma il timer di attesa solo se c'è almeno una nota trattenuta (#210).
    fn prompt_hold_notes(
        &mut self,
        analysis: &mut PromptAnalysis,
        actions: &mut Vec<NoteDo>,
        text: &str,
        cursor: usize,
        release: bool,
    ) {
        if analysis.notes.len() != actions.len() {
            return;
        }
        let candidates = prompt_prose_notes::hold_candidates(analysis, text);
        let notes = &mut analysis.notes;
        let hold = self.prompt.hold.apply(&candidates, text, cursor, release);
        let now = std::time::Instant::now();
        // Un'analisi della prosa rimandata si rifà alla fine della stessa pausa.
        let postponed = self.prose.wait(text, cursor).then(|| self.prompt.hold.pause_left(now));
        match self.prompt.hold.timer_delay(now).or(postponed) {
            Some(ms) => self.win.set_timer(HOLD_TIMER, ms),
            None => self.win.kill_timer(HOLD_TIMER),
        }
        let mut keep = vec![false; notes.len()];
        for &i in &hold.shown {
            if let Some(slot) = keep.get_mut(i) {
                *slot = true;
            }
        }
        let old_notes = std::mem::take(notes);
        let old_actions = std::mem::take(actions);
        for (i, (note, action)) in old_notes.into_iter().zip(old_actions).enumerate() {
            if keep.get(i).copied().unwrap_or(false) {
                notes.push(note);
                actions.push(action);
            }
        }
    }

    /// Dati arrivati dai thread (consumo, commit di ieri, rinomine, storico dei prompt): il «Dopo» si rifà se può cambiare.
    pub(super) fn prompt_refresh(&mut self) {
        let past_changed = self.prompt_past_arrived();
        if past_changed {
            self.prompt_stats_sync();
        }
        let waiting = self.prompt.refs.take_yesterday_news()
            | self.prompt.refs.take_history_news()
            | self.prompt.refs.take_texts_news()
            | past_changed
            | self.prompt_attach_arrived()
            | self.prompt_risk_arrived()
            | self.prompt_verify_arrived()
            | self.prompt_task_arrived()
            | self.prompt_constraints_arrived()
            | self.prompt_material_arrived()
            | self.prompt_conflicts_arrived()
            | self.prompt_claims_arrived()
            | self.prompt_impact_poll()
            | self.prompt_instructions_news();
        self.prompt_vars_watch();
        if waiting || self.prompt_cost_label(self.prompt.tokens_after) != self.prompt.cost_label {
            self.prompt_analyze_data();
        }
    }

    /// Azione della scheda «Statistiche»: apertura, chiusura o cambio di filtro.
    pub(super) fn prompt_stats_action(&mut self, action: StatsAction) {
        match action {
            StatsAction::Open => {
                self.prompt.stats.open = true;
                self.prompt_past_scan();
                self.prompt_stats_sync();
            }
            StatsAction::Close => {
                self.prompt.stats.open = false;
                self.explorer.set_prompt_stats(None);
            }
            StatsAction::SetPeriod(period) => {
                self.prompt.stats.filter.period = period;
                self.prompt_stats_sync();
            }
            StatsAction::SetAgent(agent) => {
                self.prompt.stats.filter.agent = agent;
                self.prompt_stats_sync();
            }
        }
        self.invalidate();
        self.dock_invalidate();
    }

    /// Ricalcola le statistiche dello storico corrente con il filtro scelto e le passa alla vista.
    /// Senza storico la scheda resta vuota; a schermo vanno solo dati aggregati.
    pub(super) fn prompt_stats_sync(&mut self) {
        if !self.prompt.stats.open {
            self.explorer.set_prompt_stats(None);
            return;
        }
        let cwd = self.tabs.get(self.active).map(|t| t.cwd.clone());
        let data = match (&cwd, &self.prompt.past.current) {
            (Some(c), Some((cur, d))) if cur == c => Some(d.clone()),
            _ => None,
        };
        let entries = data.as_ref().map(|d| d.entries.as_slice()).unwrap_or(&[]);
        let now = usage::unix_now().max(0) as u64;
        let filter = self.prompt.stats.filter.clone();
        let stats = aggregate(entries, &filter, now);
        let all = aggregate(entries, &StatsFilter::default(), now);
        let agents = all.agents.into_iter().map(|a| a.agent).filter(|a| !a.is_empty()).collect();
        let shown = StatsShown {
            stats,
            period: filter.period,
            agent: filter.agent,
            agents,
            has_history: !entries.is_empty(),
        };
        self.explorer.set_prompt_stats(Some(shown));
    }

    /// File del workspace attivo (relativi alla radice), per riconoscere i frame del progetto
    /// negli stack trace; vuoto finché l'indice non è pronto.
    fn prompt_workspace_files(&mut self) -> Vec<String> {
        let snap = self.tabs.get(self.active).and_then(|tab| self.idx.registry.snapshot(std::path::Path::new(&tab.cwd)));
        self.prompt.claims.note_files(snap.as_deref());
        snap.map(|s| index::workspace_files(&s)).unwrap_or_default()
    }

    /// Pulsante di una nota, nell'elenco o nella scheda sul testo: correzione nel «Prima» (si annulla
    /// con Ctrl+Z) o riferimento; `choice` è il candidato scelto nella scheda.
    pub(super) fn prompt_note_action(&mut self, i: usize, choice: Option<usize>, x: f32, y: f32) {
        // Le note valgono per il testo analizzato: dopo una modifica si ricalcolano prima.
        let Some(snap) = self.explorer.prompt_snapshot() else { return };
        let fresh = snap.version == snap.analyzed_version;
        if !fresh {
            self.prompt_analyze_now();
        }
        match pick_action(&self.prompt.actions, i, choice, fresh) {
            Some(NoteDo::Fix(fix::Suggestion { range: old, replacement, .. }) | NoteDo::Edit { range: old, replacement }) => {
                let (range, before, after) = applied_change(&snap.text, old.clone(), &replacement);
                let note = self.explorer.prompt_note(i);
                let mut text = snap.text;
                text.replace_range(old, &replacement);
                if self.explorer.edit_prompt_text(snap.console, &text) {
                    if let Some(mut n) = note {
                        n.range = range.clone();
                        self.prompt_record_applied_text(n, range, before, after);
                    }
                    self.explorer.prompt_review_mark_advance(snap.console, i);
                    self.prompt_analyze_now();
                }
            }
            Some(NoteDo::Verify(command)) => {
                let next = apply_verify_proposal(&snap.text, &command, lang());
                let prefix = common_prefix_len(&snap.text, &next);
                let range = prefix..next.len();
                let before = snap.text[prefix..].to_string();
                let after = next[prefix..].to_string();
                let note = self.explorer.prompt_note(i);
                if self.explorer.edit_prompt_text(snap.console, &next) {
                    if let Some(mut n) = note {
                        n.range = range.clone();
                        self.prompt_record_applied_text(n, range, before, after);
                    }
                    self.explorer.prompt_review_mark_advance(snap.console, i);
                    self.prompt_analyze_now();
                }
            }
            Some(NoteDo::Reference(a)) => {
                if let RefAction::Use(mention, c) = &a {
                    let candidates = match self.prompt.actions.get(i) {
                        Some(NoteDo::Reference(RefAction::Choose(_, all))) => all.clone(),
                        _ => vec![c.clone()],
                    };
                    if let Some(note) = self.explorer.prompt_note(i) {
                        self.prompt_record_applied_choice(note, mention.clone(), candidates);
                    }
                    self.explorer.prompt_review_mark_advance(snap.console, i);
                }
                self.prompt_ref_action(a, x, y, Some(i));
            }
            Some(NoteDo::SaveAndSend) => self.prompt_save_and_send(),
            Some(NoteDo::Copy(text)) => {
                clipboard_set(&text);
                self.status_msg = tr("nota di passaggio copiata").to_string();
                self.invalidate();
            }
            Some(NoteDo::SpellIgnore(word)) => self.prompt_spell_ignore(&word),
            Some(NoteDo::SpellReplace { range, replacement }) => {
                self.prompt_spell_replace(snap.console, i, range, replacement);
            }
            Some(NoteDo::Spell { .. }) => {}
            Some(NoteDo::ClaimCorrection(c)) => {
                if let Some(note) = self.explorer.prompt_note(i) {
                    self.prompt_record_applied_correction(note, c.clone());
                }
                self.prompt.claims.add_correction(c);
                self.prompt_analyze_now();
            }
            Some(NoteDo::Split(plan)) => self.prompt_split_menu(plan, x, y),
            Some(NoteDo::Nothing) | None => {}
        }
    }

    /// Aggiunge (o sostituisce) una nota applicata che ha modificato il testo intervallo
    /// `range` (che ora contiene `after`, prima conteneva `before`).
    fn prompt_record_applied_text(
        &mut self,
        note: PromptNote,
        range: std::ops::Range<usize>,
        before: String,
        after: String,
    ) {
        self.prompt.applied.retain(|a| !matches!(&a.kind, AppliedKind::Text { range: r, .. } if *r == range));
        self.prompt.applied.push(AppliedNote { note, kind: AppliedKind::Text { range, before, after } });
    }

    /// Aggiunge una nota applicata per una scelta fra candidati.
    pub(super) fn prompt_record_applied_choice(&mut self, note: PromptNote, mention: String, candidates: Vec<Candidate>) {
        self.prompt.applied.retain(|a| {
            !matches!(&a.kind, AppliedKind::Choice { mention: m, .. } if *m == mention && a.note.range == note.range)
        });
        self.prompt.applied.push(AppliedNote { note, kind: AppliedKind::Choice { mention, candidates } });
    }

    /// Aggiunge una nota applicata per «Aggiungi la correzione».
    fn prompt_record_applied_correction(&mut self, note: PromptNote, correction: CorrectionRef) {
        self.prompt
            .applied
            .retain(|a| !matches!(&a.kind, AppliedKind::Correction(c) if c.range == correction.range && c.text == correction.text));
        self.prompt.applied.push(AppliedNote { note, kind: AppliedKind::Correction(correction) });
    }

    /// Apre il menu «⋯» della nota aperta `i` («Spegni regola», «Aggiungi al dizionario»).
    pub(super) fn prompt_note_menu(&mut self, i: usize, x: f32, y: f32) {
        let Some(note) = self.explorer.prompt_note(i) else { return };
        let mut actions = Vec::new();
        if let Some(rule) = self.explorer.prompt_note_rule(i) {
            actions.push(NoteMenuAction::MuteRule(rule));
        }
        if note.family == Family::ParolaSconosciuta
            && note.secondary_action.is_some()
            && let Some(snap) = self.explorer.prompt_snapshot()
        {
            let word = snap.text.get(note.range.clone()).unwrap_or_default().to_string();
            if !word.is_empty() {
                actions.push(NoteMenuAction::SpellAdd(word));
            }
        }
        if actions.is_empty() {
            return;
        }
        let items: Vec<MenuItem> = actions
            .iter()
            .enumerate()
            .map(|(k, a)| {
                let label = match a {
                    NoteMenuAction::MuteRule(_) => tr("Spegni regola"),
                    NoteMenuAction::SpellAdd(_) => tr("Aggiungi al dizionario"),
                };
                MenuItem::new(k as u32 + 1, label)
            })
            .collect();
        self.open_prompt_menu(Menu { items }, MenuCtx::PromptNote(actions), x, y);
    }

    /// «Ripristina» di una nota applicata: toglie la correzione dal testo, dimentica la scelta (e
    /// riapre il menu dei candidati) o toglie la correzione aggiunta.
    pub(super) fn prompt_restore_applied(&mut self, i: usize, x: f32, y: f32) {
        if let Some(snap) = self.explorer.prompt_snapshot()
            && snap.version != snap.analyzed_version
        {
            self.prompt_analyze_now();
        }
        let Some(note) = self.explorer.prompt_note(i) else { return };
        let Some(pos) = self.prompt.applied.iter().position(|a| applied_matches_note(a, &note)) else { return };
        let AppliedNote { note: original, kind } = self.prompt.applied.remove(pos);
        match kind {
            AppliedKind::Text { range, before, .. } => {
                let Some(snap) = self.explorer.prompt_snapshot() else { return };
                let mut text = snap.text;
                if text.get(range.clone()).is_none() {
                    return;
                }
                text.replace_range(range, &before);
                if self.explorer.edit_prompt_text(snap.console, &text) {
                    self.prompt_analyze_now();
                }
            }
            AppliedKind::Choice { mention, candidates } => {
                self.prompt_ref_forget_choice(&mention);
                self.prompt_analyze_now();
                if candidates.len() > 1 {
                    let idx = self
                        .explorer
                        .prompt_notes()
                        .iter()
                        .position(|n| n.range == original.range && n.title == original.title);
                    if let Some(idx) = idx {
                        self.prompt_ref_action(RefAction::Choose(mention, candidates), x, y, Some(idx));
                    }
                }
            }
            AppliedKind::Correction(c) => {
                self.prompt.claims.remove_correction(&c);
                self.prompt_analyze_now();
            }
        }
        self.invalidate();
        self.dock_invalidate();
    }

    /// Mette nella vista e nello stato «Ignora»/«Ripristina» di ogni nota: applica i ricordi del
    /// workspace alle note del lint, lascia solo per il prompt corrente le altre note e aggiunge
    /// in coda le note applicate ancora valide.
    fn prompt_checklist_apply(&mut self, analysis: &mut PromptAnalysis, text: &str, secrets: &KnownSecrets) {
        let remembered = self.tabs.get(self.active).map(|t| t.settings.prompt_notes_ignored.clone()).unwrap_or_default();
        self.prompt.checklist.set_remembered(remembered);
        // Una correzione nel testo resta ripristinabile solo finché il testo scritto è identico.
        self.prompt.applied.retain(|a| match &a.kind {
            AppliedKind::Text { range, after, .. } => text.get(range.clone()) == Some(after.as_str()),
            _ => true,
        });
        let entries = checklist_entries(analysis, text, secrets);
        let lint_notes: Vec<ChecklistNote> =
            entries.iter().filter(|(_, _, remember)| *remember).map(|(_, n, _)| n.clone()).collect();
        self.prompt.checklist.sync(&lint_notes);
        let len = analysis.notes.len();
        let mut checks = vec![NoteCheck::Unchecked; len];
        let mut notes = vec![None; len];
        let mut remember = vec![false; len];
        for (i, note, rem) in entries {
            if let Some(slot) = notes.get_mut(i) {
                *slot = Some(note.clone());
            }
            if let Some(slot) = remember.get_mut(i) {
                *slot = rem;
            }
            if let Some(slot) = checks.get_mut(i) {
                *slot = if self.prompt.checklist.is_ignored(&note) { NoteCheck::Checked } else { NoteCheck::Unchecked };
            }
        }
        let mut used = vec![false; len];
        for applied in self.prompt.applied.clone() {
            if let Some(pos) =
                (0..analysis.notes.len()).find(|&j| !used[j] && applied_matches_note(&applied, &analysis.notes[j]))
            {
                used[pos] = true;
                checks[pos] = NoteCheck::Applied;
                notes[pos] = None;
                remember[pos] = false;
                if let Some(n) = analysis.notes.get_mut(pos) {
                    n.action = None;
                    n.secondary_action = None;
                    n.choices.clear();
                }
            } else {
                let mut n = applied.note.clone();
                if let AppliedKind::Text { range, .. } = &applied.kind {
                    n.range = range.clone();
                }
                n.action = None;
                n.secondary_action = None;
                n.choices.clear();
                analysis.notes.push(n);
                checks.push(NoteCheck::Applied);
                notes.push(None);
                remember.push(false);
            }
        }
        analysis.checks = checks;
        self.prompt.checklist_notes = notes;
        self.prompt.checklist_remember = remember;
    }

    /// «Ignora»/«Ripristina» della nota `i`: aggiorna lo stato, ricorda (o dimentica) la nota del
    /// lint nelle impostazioni del workspace e ridisegna le note.
    pub(super) fn prompt_checklist_toggle(&mut self, i: usize) {
        if let Some(snap) = self.explorer.prompt_snapshot()
            && snap.version != snap.analyzed_version
        {
            self.prompt_analyze_now();
        }
        let Some(note) = self.prompt.checklist_notes.get(i).and_then(|n| n.clone()) else { return };
        let remember = self.prompt.checklist_remember.get(i).copied().unwrap_or(false);
        let ignoring = !self.prompt.checklist.is_ignored(&note);
        let mut changed = false;
        if ignoring {
            self.prompt.checklist.ignore(&note, remember);
            if remember {
                changed = self.tabs.get_mut(self.active).is_some_and(|t| t.settings.set_prompt_note_ignored(note.key(), true));
            }
        } else {
            self.prompt.checklist.restore(&note, remember);
            if remember {
                changed = self.tabs.get_mut(self.active).is_some_and(|t| t.settings.set_prompt_note_ignored(note.key(), false));
            }
        }
        if changed {
            self.save();
        }
        if ignoring
            && let Some(snap) = self.explorer.prompt_snapshot()
        {
            self.explorer.prompt_review_mark_advance(snap.console, i);
        }
        self.prompt_analyze_now();
        self.invalidate();
        self.dock_invalidate();
    }

    /// «Inserisci come checklist nel testo»: aggiunge al «Prima» le note ancora aperte come elenco
    /// Markdown `- [ ]`, in un solo passo di annulla, e rifà l'analisi.
    pub(super) fn prompt_checklist_insert(&mut self) {
        if let Some(snap) = self.explorer.prompt_snapshot()
            && snap.version != snap.analyzed_version
        {
            self.prompt_analyze_now();
        }
        let Some(snap) = self.explorer.prompt_snapshot() else { return };
        let notes: Vec<ChecklistNote> = self.prompt.checklist_notes.iter().flatten().cloned().collect();
        let console = snap.console;
        let mut text = snap.text;
        if !self.prompt.checklist.insert_checklist(&mut text, &notes) {
            return;
        }
        if self.explorer.edit_prompt_text(console, &text) {
            self.prompt_analyze_now();
            self.invalidate();
            self.dock_invalidate();
        }
    }

    /// Stato del pane di destinazione per il controllo d'invio (#138). Lo schermo si rilegge qui:
    /// un dialogo appena comparso può non essere ancora nello stato del pane.
    pub(super) fn prompt_target(&self, id: PaneId) -> Option<Target> {
        let p = self.panes.get(&id)?;
        // Una conversazione non ha dialoghi a schermo: lavorando mette in coda da sé.
        if let Some(chat) = p.chat() {
            return Some(Target { agent: true, bracketed_paste: true, dialog: false, working: chat.turn_open() });
        }
        let vt = &p.term()?.vt;
        Some(Target {
            agent: self.is_agent_pane(id) && !p.back_to_shell(),
            bracketed_paste: vt.terminal().mode(Mode::BRACKETED_PASTE).unwrap_or(false),
            dialog: p.state.as_deref() == Some("blocked")
                || term_prompt::awaiting_input_for(p.app(), &vt.bottom_text(term_prompt::SCAN_ROWS)),
            working: p.state.as_deref() == Some("working"),
        })
    }

    /// Controllo d'invio adesso. Se il turno è appena finito e una voce della coda sta per partire,
    /// il prompt nuovo va dopo di lei.
    pub(super) fn prompt_send_check(&self, id: PaneId) -> Option<SendCheck> {
        let check = check_send(self.prompt_target(id)?);
        let after = check == SendCheck::Ready && self.prompt_queue_leaving(id);
        Some(if after { SendCheck::ConfirmQueued } else { check })
    }

    /// «Cattura» (#183): nasconde la finestra, fa scegliere una regione dello schermo con
    /// `platform::capture`, salva il PNG in `%LOCALAPPDATA%\spritzer\captures\` e lo aggiunge
    /// come allegato immagine nel «Prima» (il percorso finisce nel «Dopo»). `Esc` annulla senza
    /// aggiungere nulla; gli errori di cattura, codifica o salvataggio compaiono fra le note.
    pub(super) fn prompt_capture_screenshot(&mut self) {
        if self.explorer.prompt_snapshot().is_none() {
            return;
        }
        let max = self.config.effective_prompt_max_attachments();
        self.prompt.attach.list.set_limit(max);
        if let Err(err) = self.prompt.attach.list.can_add_screenshot() {
            let msg = if matches!(err, attachments::ScreenshotError::TooManyAttachments) {
                fill("massimo {} allegati: togli qualcosa prima di catturare", &[&max.to_string()])
            } else {
                err.message()
            };
            self.prompt.attach.push_error(msg);
            self.prompt_attach_sync();
            self.invalidate();
            self.dock_invalidate();
            return;
        }
        // La finestra con la tastiera (principale o staccata) si nasconde durante la cattura.
        let target = window::event_window().unwrap_or(self.win);
        target.set_visible(false);
        let selected = capture::select_region();
        target.set_visible(true);
        target.bring_to_front();
        target.take_focus();
        target.invalidate();
        match selected {
            Ok(None) => {}
            Ok(Some(image)) => {
                let path = attachments::capture_path(&attachments::captures_dir(), attachments::now_ms());
                let saved = capture::save_png(&path, &image).and_then(|bytes| {
                    Screenshot::new(path.clone(), &image, bytes).map_err(|e| e.message())
                });
                match saved {
                    Ok(shot) => {
                        if let Err(err) = self.prompt.attach.add_screenshot(shot) {
                            let _ = std::fs::remove_file(&path);
                            let msg = if matches!(err, attachments::ScreenshotError::TooManyAttachments) {
                                fill("massimo {} allegati: togli qualcosa prima di catturare", &[&max.to_string()])
                            } else {
                                err.message()
                            };
                            self.prompt.attach.push_error(msg);
                        } else {
                            self.prompt_analyze_now();
                        }
                    }
                    Err(err) => {
                        let _ = std::fs::remove_file(&path);
                        let msg = fill("Cattura non riuscita: {}", &[&err]);
                        self.prompt.attach.push_error(msg);
                    }
                }
            }
            Err(err) => {
                let msg = fill("Cattura non riuscita: {}", &[&err]);
                self.prompt.attach.push_error(msg);
            }
        }
        self.prompt_attach_sync();
        self.invalidate();
        self.dock_invalidate();
    }

    /// Incolla il «Dopo» nel pane di destinazione, con Invio se `enter`, dopo i controlli di
    /// #138. Con l'agente al lavoro l'invio mette il prompt nella coda del pane (#180); se la
    /// destinazione non può riceverlo il motivo va nella barra di stato.
    pub(super) fn prompt_send(&mut self, enter: bool) {
        if self.prompt.multi.selecting() {
            // Con più destinazioni (#181) si invia soltanto.
            if enter {
                self.prompt_multi_send();
            }
            return;
        }
        let Some(dest) = self.prompt.destination else { return };
        if !self.panes.contains_key(&dest) {
            self.prompt.destination = None;
            self.prompt_sync_view_inner(true);
            return;
        }
        // Un esito di più destinazioni ancora mostrato non riguarda questo invio.
        self.prompt_multi_cancel();
        let SendStep::Done { sent, before } = self.prompt_send_to(dest, enter, true) else { return };
        if sent {
            // Con un file collegato le modifiche non salvate restano da recuperare.
            if self.prompt.file.is_none() {
                self.prompt_draft_sent(&before);
            }
            // Prompt nuovo: anche i template usati e le sezioni ripartono da zero (#222/#223).
            if let Some(snap) = self.explorer.prompt_snapshot() {
                self.explorer.clear_prompt_templates(snap.console);
            }
            // Nuovo invio: cadono le note ignorate del prompt corrente, il ricordo del workspace resta.
            self.prompt.checklist.reset_for_new_send();
            self.prompt.applied.clear();
            self.prompt_analyze_now();
            // L'agente sta per cambiare i file: al prossimo prompt le righe si ricercano.
            self.prompt.refs.forget_results();
            self.prompt.describe.forget();
            self.prompt.claims.forget_results();
            self.prompt_impact_forget();
        }
        self.prompt_sync_view_inner(true);
        self.invalidate();
    }

    /// I controlli e la scrittura per una destinazione, che deve essere quella della finestra: il
    /// «Dopo» si calcola con il suo contesto. `ask_budget` falso se il costo è già stato approvato.
    pub(super) fn prompt_send_to(&mut self, dest: PaneId, enter: bool, ask_budget: bool) -> SendStep {
        // Il ricalcolo aspetta una pausa nella scrittura: qui serve il «Dopo» del testo di adesso.
        self.prompt_analyze_now();
        if self.prompt_vars_block_send() || self.prompt_attach_block_send() {
            return SendStep::Stopped;
        }
        let Some(snap) = self.explorer.prompt_snapshot() else { return SendStep::Stopped };
        let (before, text) = (snap.text, snap.after);
        if text.is_empty() {
            return SendStep::Stopped;
        }
        let Some(mut check) = self.prompt_send_check(dest) else { return SendStep::Stopped };
        let cost = self.prompt_cost(self.prompt.tokens_after);
        if enter && ask_budget && !matches!(check, SendCheck::Refused(_)) && !self.prompt_budget_allows(dest, cost.as_ref()) {
            return SendStep::Stopped;
        }
        // Durante la domanda sul costo il turno può essere finito o un dialogo comparso.
        if enter {
            let Some(now) = self.prompt_send_check(dest) else { return SendStep::Stopped };
            check = now;
        }
        let notice = check.notice(lang(), &self.pane_name(dest));
        let verify = super::prompt_controls_glue::declared_verification(&before);
        let mut sent = false;
        let chat = self.panes.get(&dest).is_some_and(|p| p.chat().is_some());
        match check {
            _ if chat => sent = self.prompt_chat_deliver(dest, &text, enter),
            SendCheck::Refused(_) => self.status_msg = notice.unwrap_or_default(),
            SendCheck::ConfirmQueued if enter => sent = self.prompt_queue_accept(dest, &text, verify.as_deref()),
            SendCheck::Ready | SendCheck::ConfirmQueued => {
                if enter {
                    let scope = self.prompt_task_scope().to_vec();
                    self.prompt_controls_on_send(dest, &before, &scope, verify.as_deref());
                }
                self.paste_to_pane(dest, &text, enter);
                sent = enter;
            }
        }
        if sent {
            self.prompt_budget_record(dest, cost.as_ref());
            // Per ogni destinazione: i termini sono della sua sessione (#171).
            self.prompt_terms_sent(&before);
            self.prompt_chat_sent();
        }
        SendStep::Done { sent, before }
    }

    /// C'è qualcosa a cui inviare: la destinazione singola o la scelta a più destinazioni.
    pub(super) fn prompt_has_destination(&self) -> bool {
        self.prompt.destination.is_some() || self.prompt.multi.selecting()
    }

    /// Scrive `text` nel pane `id` (bracketed paste se attivo, escape colori rimossi) e preme
    /// Invio se richiesto.
    pub(super) fn paste_to_pane(&mut self, id: PaneId, text: &str, enter: bool) {
        let Some(p) = self.term(id) else { return };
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
            if let Some(term) = p.term_mut() {
                term.vt.scroll_to_bottom();
                term.vt.clear_selection();
                term.write(&bytes);
            }
            if p.state.as_deref() == Some("blocked") {
                p.infer.on_user_input();
            }
        }
    }
}

/// Riporta note, segni e correzioni dal testo senza le sezioni vuote `removed` a quello del «Prima».
pub(super) fn to_original(analysis: &mut PromptAnalysis, actions: &mut [NoteDo], removed: &[std::ops::Range<usize>]) {
    let back = |r: &mut std::ops::Range<usize>| *r = crate::entity::prompt::templates::map_cleaned_range(r.clone(), removed);
    analysis.notes.iter_mut().chain(&mut analysis.mentions).for_each(|n| back(&mut n.range));
    analysis.rules.iter_mut().for_each(|r| back(&mut r.range));
    for pair in &mut analysis.contrasts {
        back(&mut pair.range);
        back(&mut pair.other);
    }
    for action in actions {
        match action {
            NoteDo::Fix(s) => back(&mut s.range),
            NoteDo::Spell { range, .. } | NoteDo::Edit { range, .. } => back(range),
            _ => {}
        }
    }
}

/// Riordina note e azioni nello stesso ordine (`entity::prompt::review`), così un click su una
/// nota dell'elenco colpisce la sua azione anche dopo il riordino (#202).
pub(super) fn reorder_notes(notes: &mut Vec<PromptNote>, actions: &mut Vec<NoteDo>) {
    if notes.len() != actions.len() {
        return;
    }
    let metas: Vec<review::Meta> = notes.iter().map(PromptNote::review_meta).collect();
    let order = review::order_indices(&metas);
    let mut old_notes: Vec<Option<PromptNote>> = notes.drain(..).map(Some).collect();
    let mut old_actions: Vec<Option<NoteDo>> = actions.drain(..).map(Some).collect();
    for i in order {
        if let Some(note) = old_notes.get_mut(i).and_then(Option::take) {
            notes.push(note);
            if let Some(action) = old_actions.get_mut(i).and_then(Option::take) {
                actions.push(action);
            }
        }
    }
}

/// Famiglia stabile di una nota del lint (#202).
fn lint_family(rule: lint::RuleId) -> Family {
    match rule {
        lint::RuleId::VerificaAssente => Family::VerificaAssente,
        lint::RuleId::FormaRispostaAssente => Family::FormaRisposta,
        lint::RuleId::OperazioneRischiosa => Family::OperazioneRischiosa,
        lint::RuleId::VerbiVaghi => Family::VerbiVaghi,
        lint::RuleId::RiferimentiNonRisolti => Family::FileRiferimento,
        lint::RuleId::Enfasi => Family::Enfasi,
        lint::RuleId::RequisitiAttenuati => Family::RequisitiAttenuati,
        lint::RuleId::Negazioni => Family::Negazioni,
        lint::RuleId::RichiesteSparse => Family::RichiesteSparse,
        lint::RuleId::MaterialeNonDelimitato => Family::MaterialeNonDelimitato,
        lint::RuleId::ContraddizioniRipetizioni => Family::Contraddizioni,
        lint::RuleId::FormuleAVuoto => Family::FormuleAVuoto,
        lint::RuleId::ContrastoRichieste => Family::ContrastoRichieste,
        lint::RuleId::RiferimentoOrfano => Family::RiferimentoOrfano,
        lint::RuleId::RipetizioneRichieste => Family::RipetizioneRichieste,
        lint::RuleId::FraseEstranea => Family::FraseEstranea,
    }
}

/// Azione del pulsante della nota `i`, o del suo candidato `choice`; nessuna se il testo è cambiato
/// dopo l'analisi (`fresh` falso): indici e intervalli sarebbero di un altro testo.
fn pick_action(actions: &[NoteDo], i: usize, choice: Option<usize>, fresh: bool) -> Option<NoteDo> {
    let action = actions.get(i).filter(|_| fresh)?;
    match (action, choice) {
        (NoteDo::Reference(r), Some(k)) => r.choice(k).map(NoteDo::Reference),
        (NoteDo::Spell { range, suggestions, .. }, Some(k)) => suggestions
            .get(k)
            .map(|rep| NoteDo::SpellReplace { range: range.clone(), replacement: rep.clone() }),
        (NoteDo::Spell { word, .. }, None) => Some(NoteDo::SpellIgnore(word.clone())),
        (a, None) => Some(a.clone()),
        (_, Some(_)) => None,
    }
}

/// Annulla la trasformazione `id` (idempotente: una sola voce in `undone`).
pub(super) fn apply_undo(undone: &mut Vec<usize>, id: usize) {
    if id != FIXED_TRANSFORM && !undone.contains(&id) {
        undone.push(id);
    }
}

/// Rifà la trasformazione annullata `id`: la toglie da `undone`; true se c'era.
pub(super) fn apply_redo(undone: &mut Vec<usize>, id: usize) -> bool {
    let before = undone.len();
    undone.retain(|other| *other != id);
    undone.len() != before
}

/// Regola pura della destinazione da «Strumenti»: il pane agente con il focus vince; senza,
/// l'ultimo pane agente che l'ha avuto nella tab, se esiste ancora.
pub(super) fn pick_tools_destination(current_agent: Option<PaneId>, last_agent: Option<PaneId>) -> Option<PaneId> {
    current_agent.or(last_agent)
}

/// Note del lint sul testo scritto a mano: maiuscole e verbi dentro un log incollato non sono
/// parole dell'utente.
fn prompt_lint(text: &str, pasted: &[std::ops::Range<usize>], ctx: &lint::Context) -> Vec<lint::Note> {
    let mut notes = lint::lint(text, ctx);
    notes.retain(|n| !pasted.iter().any(|p| p.start < n.range.end.max(n.range.start + 1) && n.range.start < p.end));
    notes
}

pub(super) fn apply_verify_proposal(text: &str, command: &str, lang: crate::entity::i18n::Lang) -> String {
    crate::entity::prompt::verify::with_apply(text, command, lang)
}

/// Dati della lista di controllo per ogni nota di `analysis.notes`: la regola stabile (del lint,
/// se c'è), l'estratto segnalato nel testo e se il ricordo nel workspace vale (solo lint, #208).
pub(super) fn checklist_entries(analysis: &PromptAnalysis, text: &str, secrets: &KnownSecrets) -> Vec<(usize, ChecklistNote, bool)> {
    (0..analysis.notes.len())
        .filter_map(|i| {
            let note = analysis.notes.get(i)?;
            if analysis.note_check(i).is_applied() {
                return None;
            }
            let lint = analysis.rules.iter().find(|r| r.range == note.range && r.title == note.title);
            let (rule, remember) = match lint {
                Some(r) => (r.rule.id().to_string(), true),
                None => (format!("{:?}", note.family), false),
            };
            let excerpt = prompt_prose_notes::ignored_excerpt(analysis, i, text, &|s| secrets.obscure(s).text);
            Some((i, ChecklistNote::new(rule, note.title.clone(), excerpt), remember))
        })
        .collect()
}

struct StrippedSections {
    text: String,
    pasted: Vec<std::ops::Range<usize>>,
    known: Vec<Known>,
    removed: Vec<std::ops::Range<usize>>,
}

/// Toglie dal testo le sezioni vuote dei template, spostando anche gli intervalli incollati e
/// quelli dei segreti noti (come fa `prompt_vars_glue::apply` con le variabili).
fn strip_sections(text: &str, pasted: &[std::ops::Range<usize>], known: &[Known]) -> StrippedSections {
    let mut ranges: Vec<std::ops::Range<usize>> = pasted.to_vec();
    ranges.extend(known.iter().map(|k| k.range.clone()));
    let mut cleaned = crate::entity::prompt::templates::strip_empty_sections(text, &ranges);
    let mut removed = cleaned.removed;
    // Togliendo sezioni in coda restano a volte righe vuote di separazione: non sono testo scritto.
    if !removed.is_empty() {
        let trimmed = cleaned.text.trim_end_matches(['\n', '\r']).len();
        if trimmed < cleaned.text.len() {
            let orig = crate::entity::prompt::templates::map_cleaned_pos(trimmed, &removed);
            removed.push(orig..text.len());
            removed.sort_by_key(|r| r.start);
            let mut merged: Vec<std::ops::Range<usize>> = Vec::new();
            for r in removed {
                if r.start >= r.end {
                    continue;
                }
                if let Some(last) = merged.last_mut()
                    && r.start <= last.end
                {
                    last.end = last.end.max(r.end);
                    continue;
                }
                merged.push(r);
            }
            removed = merged;
            cleaned.text.truncate(trimmed);
            for r in &mut cleaned.ranges {
                r.start = r.start.min(cleaned.text.len());
                r.end = r.end.min(cleaned.text.len()).max(r.start);
            }
        }
    }
    let new_pasted = cleaned.ranges[..pasted.len()].to_vec();
    let new_known = known
        .iter()
        .zip(cleaned.ranges[pasted.len()..].iter())
        .map(|(k, range)| Known { range: range.clone(), ..k.clone() })
        .collect();
    StrippedSections { text: cleaned.text, pasted: new_pasted, known: new_known, removed }
}

/// Analisi del testo della finestra del prompt: «Dopo», pesi e riduzioni dalla pipeline, note dal
/// lint e dai riferimenti, con l'azione di ogni nota nello stesso ordine.
pub(super) fn analyze_prompt(
    text: &str,
    pasted: &[std::ops::Range<usize>],
    known: &[Known],
    undone: &[usize],
    files: &[String],
    ctx: &lint::Context,
    found: Found,
    secrets: &KnownSecrets,
    values: &PromptValues,
    min_tokens: u64,
) -> (PromptAnalysis, Vec<NoteDo>) {
    let stripped = strip_sections(text, pasted, known);
    let clean = stripped.text.as_str();
    let pasted = stripped.pasted.as_slice();
    let known = stripped.known.as_slice();
    let removed = stripped.removed;
    let refs: &[emit::Reference] = &found.references;
    let material = pipeline::material_known(clean, pasted, known);
    let applied = prompt_vars_glue::apply(clean, pasted, known, &material, values, ctx.lang, secrets);
    let out = pipeline::run_known(&applied.text, &applied.pasted, &applied.known, undone, files, refs, secrets, min_tokens);
    // Il «Prima» pesa quanto il testo scritto, con le variabili ancora da espandere.
    let tokens_before = pipeline::tokens_before(clean, pasted, known, undone);
    let mut actions: Vec<NoteDo> = applied.notes.iter().map(|_| NoteDo::Nothing).collect();
    let mut notes = applied.notes;
    let map_back = |range: std::ops::Range<usize>| {
        crate::entity::prompt::templates::map_cleaned_range(range, &removed)
    };
    for note in &mut notes {
        note.range = map_back(note.range.clone());
    }
    let mut lint_notes = if clean.trim().is_empty() { Vec::new() } else { prompt_lint(clean, &material, ctx) };
    prompt_risk_glue::refine(&mut lint_notes, clean, &material, &found.risk, ctx);
    let mut rules = Vec::new();
    for n in lint_notes {
        let range = map_back(n.range.clone());
        let resolved = found.resolved.iter().any(|r| r.start < range.end && range.start < r.end);
        if n.rule == lint::RuleId::RiferimentiNonRisolti && resolved {
            continue;
        }
        let suggestion = fix::suggest(n.rule.id(), clean, n.range.clone(), ctx.lang);
        rules.push(LintRef { range: range.clone(), title: n.title, rule: n.rule });
        notes.push(PromptNote {
            action: suggestion.as_ref().map(|_| fix::apply_label(ctx.lang).to_string()),
            secondary_action: None,
            choices: Vec::new(),
            files: Vec::new(),
            range,
            title: n.title.to_string(),
            message: n.message,
            severity: match n.severity {
                lint::Severity::Low => NoteSeverity::Info,
                lint::Severity::Medium => NoteSeverity::Suggestion,
                lint::Severity::High => NoteSeverity::Warning,
            },
            family: lint_family(n.rule),
        });
        actions.push(suggestion.map_or(NoteDo::Nothing, NoteDo::Fix));
    }
    prompt_verify_glue::refine(&mut notes, &mut actions, &mut rules, clean, &material, found.verify.as_ref(), ctx);
    for (n, a) in found.notes {
        notes.push(n);
        actions.push(NoteDo::Reference(a));
    }
    mask_notes(&mut notes, secrets);
    let mut mentions = found.mentions;
    mask_notes(&mut mentions, secrets);
    let mut transforms: Vec<PromptTransform> = Vec::new();
    if !out.obscured.is_empty() {
        let label = fill("segreti noti oscurati: {}", &[&out.obscured.join(", ")]);
        transforms.push(PromptTransform { id: FIXED_TRANSFORM, label, saving_pct: None, undone: false, block: None });
    }
    transforms.extend(
        out.reductions
            .into_iter()
            .map(|r| PromptTransform {
                id: r.id,
                label: tr(r.step.label()).to_string(),
                saving_pct: r.saving_pct,
                undone: r.undone,
                block: r.range,
            }),
    );
    reorder_notes(&mut notes, &mut actions);
    let analysis = PromptAnalysis {
        tokens_before,
        tokens_after: out.tokens_after,
        after: out.after,
        notes,
        mentions,
        transforms,
        cost: None,
        rules,
        contrasts: Vec::new(),
        checks: Vec::new(),
    };
    (analysis, actions)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::prompt::resolve::Candidate;
    use crate::entity::prompt::spell;
    use crate::entity::index::SymbolKind;

    #[test]
    fn undo_and_redo_toggle_a_reduction_and_ignore_fixed_secrets() {
        let mut undone = Vec::new();
        apply_undo(&mut undone, FIXED_TRANSFORM);
        assert!(undone.is_empty(), "i segreti non si annullano");
        apply_undo(&mut undone, 7);
        apply_undo(&mut undone, 7);
        assert_eq!(undone, vec![7], "una sola voce per riduzione");
        assert!(apply_redo(&mut undone, 7));
        assert!(undone.is_empty());
        assert!(!apply_redo(&mut undone, 7));
        // La stessa riduzione annullata e rifatta non resta annullata in una rianalisi.
        apply_undo(&mut undone, 9);
        assert!(undone.contains(&9));
        apply_redo(&mut undone, 9);
        assert!(!undone.contains(&9));
    }

    #[test]
    fn tools_destination_prefers_focused_agent_then_last() {
        assert_eq!(pick_tools_destination(Some(PaneId(2)), Some(PaneId(1))), Some(PaneId(2)));
        assert_eq!(pick_tools_destination(None, Some(PaneId(1))), Some(PaneId(1)));
        assert_eq!(pick_tools_destination(None, None), None);
    }

    #[test]
    fn empty_prompt_has_no_tokens_or_notes() {
        let a = analyze_prompt("", &[], &[], &[], &[], &lint::Context::new(), Found::default(), &KnownSecrets::new(), &PromptValues::default(), 0).0;
        assert_eq!(a.tokens_before, 0);
        assert_eq!(a.tokens_after, 0);
        assert!(a.after.is_empty());
        assert!(a.notes.is_empty());
        assert!(a.transforms.is_empty());
    }

    #[test]
    fn empty_template_sections_stay_out_of_after_tokens_and_notes() {
        let ctx = lint::Context { first_prompt: true, ..lint::Context::new() };
        let dirty = "Richiesta\n\nCosa succede: \nVerifica: ";
        let clean = "Richiesta";
        let (a, _) = analyze_prompt(dirty, &[], &[], &[], &[], &ctx, Found::default(), &KnownSecrets::new(), &PromptValues::default(), 0);
        let (b, _) = analyze_prompt(clean, &[], &[], &[], &[], &ctx, Found::default(), &KnownSecrets::new(), &PromptValues::default(), 0);
        assert_eq!(a.after, clean);
        assert_eq!(a.tokens_before, b.tokens_before);
        assert_eq!(a.tokens_after, b.tokens_after);
        assert!(a.notes.iter().all(|n| !n.title.contains("Verifica")));
    }

    #[test]
    fn empty_verification_title_does_not_count_as_verification() {
        let ctx = lint::Context { first_prompt: true, ..lint::Context::new() };
        let dirty = "correggi il bug di login\n\nVerifica: ";
        let (a, _) = analyze_prompt(dirty, &[], &[], &[], &[], &ctx, Found::default(), &KnownSecrets::new(), &PromptValues::default(), 0);
        assert!(a.rules.iter().any(|r| r.rule == lint::RuleId::VerificaAssente), "{:?}", a.rules);
    }

    #[test]
    fn strip_sections_moves_pasted_and_known_ranges_before_and_after() {
        let text = "<prima>\n\nVerifica: \nCosa succede: \nFonti: \n<dopo>\n\nFine";
        let p1 = text.find("<prima>").unwrap();
        let p2 = text.find("<dopo>").unwrap();
        let pasted = vec![p1..p1 + "<prima>".len(), p2..p2 + "<dopo>".len()];
        let known = vec![Known {
            range: p2..p2 + "<dopo>".len(),
            kind: crate::entity::prompt::known::KnownKind::Code,
            reference: None,
            provenance: emit::Provenance::default(),
        }];
        let s = strip_sections(text, &pasted, &known);
        assert!(!s.text.contains("Verifica:"));
        assert!(!s.text.contains("Cosa succede:"));
        assert!(s.text.contains("Fonti:"), "la sezione con contenuto sotto resta");
        assert_eq!(s.pasted.len(), 2);
        assert_eq!(&s.text[s.pasted[0].clone()], "<prima>");
        assert_eq!(&s.text[s.pasted[1].clone()], "<dopo>");
        assert_eq!(&s.text[s.known[0].range.clone()], "<dopo>");
        assert!(!s.removed.is_empty());
    }

    #[test]
    fn notes_come_from_written_text_only() {
        let text = "sistema tutto SUBITO\nERROR: ASSOLUTAMENTE FALLITO";
        let ctx = lint::Context::new();
        let all = analyze_prompt(text, &[], &[], &[], &[], &ctx, Found::default(), &KnownSecrets::new(), &PromptValues::default(), 0).0;
        let written = analyze_prompt(text, &[21..text.len()], &[], &[], &[], &ctx, Found::default(), &KnownSecrets::new(), &PromptValues::default(), 0).0;
        assert!(!written.notes.is_empty());
        assert!(written.notes.iter().all(|n| n.range.end <= 21), "{:?}", written.notes);
        assert!(all.notes.len() >= written.notes.len());
        assert!(written.tokens_before > 0);
    }

    #[test]
    fn mechanical_rules_offer_apply() {
        let ctx = lint::Context::new();
        let (a, actions) = analyze_prompt("Se possibile aggiungi un test in src/a.rs", &[], &[], &[], &[], &ctx, Found::default(), &KnownSecrets::new(), &PromptValues::default(), 0);
        let i = a.notes.iter().position(|n| n.action.as_deref() == Some("Applica")).expect("una nota con Applica");
        assert_eq!(a.notes.len(), actions.len());
        assert!(matches!(actions[i], NoteDo::Fix(_)));
    }

    #[test]
    fn a_candidate_button_uses_that_candidate() {
        let file = |f: &str| Candidate::symbol("draw", f, 1, 0, SymbolKind::Fn);
        let choose = RefAction::Choose("draw".into(), vec![file("a.rs"), file("b.rs"), file("c.rs")]);
        let actions = [NoteDo::Nothing, NoteDo::Reference(choose)];
        let used = |i, k, fresh| match pick_action(&actions, i, Some(k), fresh) {
            Some(NoteDo::Reference(RefAction::Use(mention, c))) => Some((mention, c)),
            _ => None,
        };
        assert_eq!(used(1, 1, true), Some(("draw".to_string(), file("b.rs"))));
        assert_eq!(used(1, 2, true), Some(("draw".to_string(), file("c.rs"))));
        assert_eq!(used(1, 3, true), None);
        assert_eq!(used(0, 0, true), None);
        // Testo cambiato dopo l'analisi: non si applica niente.
        assert_eq!(used(1, 1, false), None);
        assert!(pick_action(&actions, 1, None, false).is_none());
        assert!(matches!(pick_action(&actions, 1, None, true), Some(NoteDo::Reference(RefAction::Choose(..)))));
    }

    #[test]
    fn spelling_actions_pick_the_chosen_form_or_ignore() {
        let actions = [NoteDo::Spell {
            range: 0..5,
            suggestions: vec!["questa".into(), "gesta".into()],
            word: "qesta".into(),
        }];
        assert!(matches!(
            pick_action(&actions, 0, Some(1), true),
            Some(NoteDo::SpellReplace { range, replacement }) if range == (0..5) && replacement == "gesta"
        ));
        assert!(matches!(
            pick_action(&actions, 0, Some(0), true),
            Some(NoteDo::SpellReplace { replacement, .. }) if replacement == "questa"
        ));
        assert!(matches!(
            pick_action(&actions, 0, None, true),
            Some(NoteDo::SpellIgnore(word)) if word == "qesta"
        ));
        assert!(pick_action(&actions, 0, Some(2), true).is_none());
        // Testo cambiato dopo l'analisi: non si applica niente.
        assert!(pick_action(&actions, 0, Some(0), false).is_none());
        // Una parola senza forme proposte resta con il solo «Ignora».
        let lone = [NoteDo::SpellIgnore("qqqqqq".into())];
        assert!(matches!(pick_action(&lone, 0, None, true), Some(NoteDo::SpellIgnore(w)) if w == "qqqqqq"));
    }

    #[test]
    fn multiple_spelling_fixes_are_one_undo_step() {
        // Un solo testo sostituito in un colpo (quello che fa `edit_prompt_text` con «Correggi
        // tutte») resta un solo passo di annulla nel buffer.
        let before = "è caza e perche' PARola l' acqua ,";
        let lexicon = spell::fake::Words::new(&[], &[]);
        let notes = spell::Spell::new(crate::entity::i18n::Lang::It, true, Vec::new(), Vec::new()).check(before, &[], &lexicon);
        let after = spell::apply_first_suggestions(before, &notes).expect("correzioni");
        assert_eq!(after, "è casa e perché Parola l'acqua,");
        let mut buf = crate::entity::text::buffer::Buffer::new(before);
        buf.set_text(&after);
        assert_eq!(buf.text(), after);
        assert!(buf.undo());
        assert_eq!(buf.text(), before, "un solo Ctrl+Z annulla tutte le correzioni");
    }

    #[test]
    fn resolved_references_reach_after_and_silence_the_note() {
        let ctx = lint::Context { first_prompt: true, ..lint::Context::new() };
        let text = "sistemalo";
        let has = |a: &PromptAnalysis| a.notes.iter().any(|n| n.title == lint::RuleId::RiferimentiNonRisolti.title(ctx.lang));
        assert!(has(&analyze_prompt(text, &[], &[], &[], &[], &ctx, Found::default(), &KnownSecrets::new(), &PromptValues::default(), 0).0));
        let found = Found {
            mentions: Vec::new(),
            references: vec![emit::Reference::quote("sistemalo", "src/a.rs")],
            notes: Vec::new(),
            resolved: vec![0..9],
            files: Vec::new(),
            risk: Default::default(),
            verify: None,
        };
        let (a, _) = analyze_prompt(text, &[], &[], &[], &[], &ctx, found, &KnownSecrets::new(), &PromptValues::default(), 0);
        assert!(!has(&a));
        assert!(a.after.contains("src/a.rs"), "{}", a.after);
    }

    #[test]
    fn checklist_entries_use_lint_rule_and_excerpt() {
        let text = "sistema SUBITO";
        let lint_note = PromptNote {
            files: Vec::new(),
            range: 0..7,
            title: "Verbi vaghi".into(),
            message: "motivo".into(),
            severity: NoteSeverity::Suggestion,
            family: Family::VerbiVaghi,
            action: None,
            secondary_action: None,
            choices: Vec::new(),
        };
        let other = PromptNote { title: "Altra nota".into(), range: 8..14, ..lint_note.clone() };
        let analysis = PromptAnalysis {
            notes: vec![lint_note, other],
            rules: vec![LintRef { range: 0..7, title: "Verbi vaghi", rule: lint::RuleId::Enfasi }],
            ..Default::default()
        };
        let entries = checklist_entries(&analysis, text, &KnownSecrets::new());
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].0, 0);
        assert_eq!(entries[0].1.key(), crate::entity::prompt::notes_checklist::NoteKey::new("enfasi", "sistema"));
        assert_eq!(entries[0].1.checklist_item(), "Verbi vaghi: «sistema»");
        assert!(entries[0].2, "la nota del lint si ricorda nel workspace");
        // La nota non del lint entra nella checklist ma si ignora solo per il prompt corrente.
        assert_eq!(entries[1].0, 1);
        assert_eq!(entries[1].1.checklist_item(), "Altra nota: «SUBITO»");
        assert!(!entries[1].2);
    }

    #[test]
    fn applied_text_matches_only_while_the_written_text_is_identical() {
        let note = PromptNote {
            files: Vec::new(),
            range: 0..6,
            title: "Enfasi".into(),
            message: "motivo".into(),
            severity: NoteSeverity::Suggestion,
            family: Family::Enfasi,
            action: None,
            secondary_action: None,
            choices: Vec::new(),
        };
        let applied = AppliedNote {
            note: note.clone(),
            kind: AppliedKind::Text { range: 0..6, before: "SUBITO".into(), after: "subito".into() },
        };
        let mut shown = note.clone();
        shown.range = 0..6;
        assert!(applied_matches_note(&applied, &shown));
        shown.range = 1..7;
        assert!(!applied_matches_note(&applied, &shown));
    }

    #[test]
    fn common_prefix_stays_on_char_boundaries() {
        assert_eq!(common_prefix_len("caffè", "caffè\nverifica"), "caffè".len());
        assert_eq!(common_prefix_len("ciao", "ciao mondo"), 4);
        assert_eq!(common_prefix_len("abc", "xbc"), 0);
    }

    #[test]
    fn reorder_keeps_notes_and_actions_aligned() {
        let make = |title: &str, family: Family, severity: NoteSeverity, range: std::ops::Range<usize>| PromptNote {
            range,
            title: title.into(),
            message: "motivo".into(),
            severity,
            family,
            action: None,
            secondary_action: None,
            choices: Vec::new(),
            files: Vec::new(),
        };
        let mut notes = vec![
            make("Enfasi", Family::Enfasi, NoteSeverity::Suggestion, 10..12),
            make("Nome non trovato", Family::FileRiferimento, NoteSeverity::Suggestion, 0..3),
            make("Verbi vaghi", Family::VerbiVaghi, NoteSeverity::Suggestion, 5..8),
            make("Ortografia", Family::Apostrofo, NoteSeverity::Suggestion, 1..2),
            make("Informazione", Family::Variabile, NoteSeverity::Info, 2..4),
        ];
        let mut actions = vec![
            NoteDo::Copy("enfasi".into()),
            NoteDo::Copy("riferimento".into()),
            NoteDo::Copy("verbi".into()),
            NoteDo::Copy("ortografia".into()),
            NoteDo::Copy("variabile".into()),
        ];
        reorder_notes(&mut notes, &mut actions);
        let titles: Vec<&str> = notes.iter().map(|n| n.title.as_str()).collect();
        assert_eq!(
            titles,
            ["Nome non trovato", "Verbi vaghi", "Enfasi", "Ortografia", "Informazione"]
        );
        for (i, expected) in ["riferimento", "verbi", "enfasi", "ortografia", "variabile"].into_iter().enumerate() {
            assert!(
                matches!(pick_action(&actions, i, None, true), Some(NoteDo::Copy(ref s)) if s == expected),
                "azione sbagliata per la nota {i}"
            );
        }
    }

    #[test]
    fn known_secrets_are_listed_by_name_without_undo() {
        let mut secrets = KnownSecrets::new();
        secrets.push("DB_PASSWORD", "estate2024");
        let text = "password=estate2024";
        let a = analyze_prompt(text, &[0..text.len()], &[], &[], &[], &lint::Context::new(), Found::default(), &secrets, &PromptValues::default(), 0).0;
        assert!(a.after.contains("password=‹DB_PASSWORD›"), "{}", a.after);
        assert_eq!(a.transforms[0].id, FIXED_TRANSFORM);
        assert!(a.transforms[0].label.ends_with("DB_PASSWORD"));
        assert!(!format!("{a:?}").contains("estate2024"));
    }

    #[test]
    fn weights_and_send_are_immediate_even_with_held_notes() {
        let text = "Se possibile aggiungi un test in src/a.rs";
        let ctx = lint::Context::new();
        let run = || {
            analyze_prompt(
                text,
                &[],
                &[],
                &[],
                &[],
                &ctx,
                Found::default(),
                &KnownSecrets::new(),
                &PromptValues::default(),
                0,
            )
        };
        let (analysis, actions) = run();
        assert_eq!(analysis.notes.len(), actions.len());
        assert!(analysis.tokens_before > 0);
        let note = analysis.notes.iter().find(|n| n.range.start < n.range.end).expect("una nota con intervallo");
        let meta = note.review_meta();
        let excerpt = text[meta.range.clone()].to_string();
        let candidate = review::Candidate::new(
            meta.range,
            review::NoteKey::new(meta.family, meta.severity, note.title.clone(), excerpt),
        );
        let mut hold = review::HoldState::default();
        // Dopo una modifica la nota nuova sulla frase in corso aspetta.
        let held = hold.apply(std::slice::from_ref(&candidate), text, 5, false);
        assert_eq!(held.held, vec![0]);
        assert_eq!(hold.timer_delay(std::time::Instant::now()), Some(review::HOLD_MS));
        // Invio e pesi forzano la visualizzazione immediata: la nota c'è e i pesi sono gli stessi.
        let released = hold.apply(std::slice::from_ref(&candidate), text, 5, true);
        assert_eq!(released.shown, vec![0]);
        assert_eq!(hold.timer_delay(std::time::Instant::now()), None);
        let (after, _) = run();
        assert_eq!(after.tokens_before, analysis.tokens_before);
        assert_eq!(after.tokens_after, analysis.tokens_after);
    }
}
