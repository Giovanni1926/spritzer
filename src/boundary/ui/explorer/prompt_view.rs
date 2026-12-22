//! Vista della finestra del prompt (#137): due sezioni affiancate, «Prima» (l'editor, con le
//! note sottolineate) e «Dopo» (in sola lettura), i pesi in token, l'elenco di note e
//! trasformazioni con i loro pulsanti e la barra delle azioni (destinazione, invio, copia).
//! I dati dell'analisi arrivano dal control (`src/control/app/prompt_glue.rs`): qui si disegna,
//! si registrano i rettangoli dei click e si tiene lo stato di presentazione (intervalli
//! incollati, scorrimento dell'elenco, testo del «Dopo»). La logica pura è in fondo al file con
//! i suoi test.

use super::Explorer;
use super::editor::{Editor, TextDrag, clipboard_set};
use super::prompt_attach::AttachView;
use super::prompt_card::Card;
use super::prompt_compare::{CompareAction, ComparePanel};
use super::prompt_destination::DestinationPanel;
use super::prompt_microplan::{MicroAction, MicroPlanView};
use super::prompt_multi::{MultiAction, MultiPanel};
use super::prompt_queue::{QueueAction, QueuePanel};
use super::prompt_library::{LibHit, LibraryOp, LibraryView};
use super::prompt_stats::{StatsAction, StatsHit, StatsPanel};
use super::prompt_settings::{PromptSettingsView, SettingsOp};
use crate::control::app::copy_provenance::{self as provenance, Origin};
use crate::boundary::platform::gfx::{Draw, hex};
use crate::boundary::ui::widgets::{self, Style};
use crate::entity::i18n::{Lang, fill, lang, tr};
use crate::entity::layout::{PaneId, Rect};
use crate::entity::prompt::lint::RuleId;
use crate::entity::prompt::preview::CodeSpot;
use crate::entity::prompt::reply::{ReplyAction, ReplyPreview};
use crate::entity::style::glyph::{self, Size, Zone};
use crate::entity::style::{self, tones};
use crate::entity::text::buffer::{Pos, vcol};
use crate::entity::text::syntax::Lang as SyntaxLang;
use crate::entity::theme::Theme;
use std::ops::Range;

mod keys;

const PAD: f32 = 12.0;
const TOP_H: f32 = 28.0;
const FOOTER_H: f32 = 38.0;
const ROW_H: f32 = 28.0;
const BTN_H: f32 = 26.0;
const LIST_TOOLBAR_H: f32 = 30.0;
const DIVIDER_W: f32 = 1.0;
/// Spaziatura fra i pulsanti dell'intestazione del «Prima» e fra un pulsante e il menu «⋯».
const HEADER_GAP: f32 = 6.0;
/// Larghezza del pulsante «⋯» che raccoglie le azioni dell'intestazione senza posto.
const HEADER_MENU_W: f32 = 28.0;
/// Anteprima dell'ultima risposta dell'agente (#185): altezza, soglia e righe del testo.
const REPLY_H: f32 = 132.0;
const REPLY_KEEP: f32 = 170.0;
const REPLY_HEAD_H: f32 = 28.0;
const REPLY_LINE_H: f32 = 18.0;
/// Id di una trasformazione che non si annulla (segreti noti): la riga non ha pulsante.
pub const FIXED_TRANSFORM: usize = usize::MAX;

/// Gravità di una nota (colore del segno e della sottolineatura).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoteSeverity {
    Info,
    Suggestion,
    Warning,
}

impl NoteSeverity {
    pub(super) fn color(self, t: &Theme) -> u32 {
        match self {
            NoteSeverity::Info => t.accent,
            NoteSeverity::Suggestion => t.warn,
            NoteSeverity::Warning => t.err,
        }
    }
}

/// Stato della casella «fatto/ignorato» di una nota del lint (#190).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NoteCheck {
    /// La nota non è del lint e non ha la casella.
    #[default]
    None,
    /// Nota del lint ancora da rivedere.
    Unchecked,
    /// Nota del lint segnata come fatta o ignorata: resta in grigio fuori dal conteggio.
    Checked,
}

impl NoteCheck {
    /// La nota ha la casella «fatto/ignorato».
    pub fn is_checkable(self) -> bool {
        !matches!(self, NoteCheck::None)
    }

    /// La casella è spuntata.
    pub fn is_checked(self) -> bool {
        matches!(self, NoteCheck::Checked)
    }
}

/// Una nota mostrata nella finestra: intervallo nel «Prima», testo e pulsante opzionale.
#[derive(Clone, Debug, PartialEq)]
pub struct PromptNote {
    pub range: Range<usize>,
    pub title: String,
    pub message: String,
    pub severity: NoteSeverity,
    /// Etichetta del pulsante nella riga dell'elenco (es. «Applica», «Scegli…»).
    pub action: Option<String>,
    /// Secondo pulsante accanto al primo nella riga dell'elenco e nella scheda (es. «Aggiungi
    /// al dizionario» accanto a «Ignora» per una parola sconosciuta).
    pub secondary_action: Option<String>,
    /// Candidati fra cui scegliere: nella scheda sul testo ognuno ha il suo «Usa».
    pub choices: Vec<String>,
    /// Collegamenti al file per la scheda (#197): uno per candidato di `choices` (`None` per le
    /// tabelle), altrimenti al più uno.
    pub files: Vec<Option<FileLink>>,
}

/// Collegamento a un file citato: l'etichetta si mostra (e si oscura), il punto serve ad aprirlo.
#[derive(Clone, Debug, PartialEq)]
pub struct FileLink {
    pub label: String,
    pub spot: CodeSpot,
}

/// Una trasformazione applicata al «Dopo»: si può annullare e l'elenco la ricorda.
#[derive(Clone, Debug, PartialEq)]
pub struct PromptTransform {
    /// Identificativo stabile per il control (annullamento e rianalisi).
    pub id: usize,
    pub label: String,
    /// Risparmio indicato a destra (es. -87 per «log -87%»).
    pub saving_pct: Option<i32>,
    /// Annullata dall'utente: la riga resta con il segno spento, senza pulsante.
    pub undone: bool,
}

/// Esito dell'analisi del testo mostrata dalla finestra.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PromptAnalysis {
    pub tokens_before: u64,
    pub tokens_after: u64,
    /// Testo della sezione «Dopo».
    pub after: String,
    pub notes: Vec<PromptNote>,
    /// Menzioni già risolte verso un file (#197): sottolineatura tenue e scheda, fuori dall'elenco.
    /// Nella scheda e in `note_words` hanno gli indici dopo quelli di `notes`.
    pub mentions: Vec<PromptNote>,
    pub transforms: Vec<PromptTransform>,
    /// Costo stimato dell'invio, a destra nella barra delle azioni; `None` senza stima.
    pub cost: Option<String>,
    /// Note di `notes` che vengono dal lint: la loro scheda offre «Spegni regola».
    pub rules: Vec<LintRef>,
    /// Stato della casella «fatto/ignorato» di ogni nota di `notes`, nello stesso ordine;
    /// `NoteCheck::None` per le note che non vengono dal lint (#190).
    pub checks: Vec<NoteCheck>,
}

impl PromptAnalysis {
    /// Stato della casella della nota `i`; `None` se la nota non ha una casella.
    pub fn note_check(&self, i: usize) -> NoteCheck {
        self.checks.get(i).copied().unwrap_or_default()
    }

    /// La nota `i` è del lint e ha la casella «fatto/ignorato».
    pub fn has_checks(&self) -> bool {
        self.checks.iter().any(|c| c.is_checkable())
    }

    /// Note del lint non ancora spuntate: le spuntate restano visibili ma fuori dal conteggio.
    pub fn remaining_checks(&self) -> usize {
        self.checks.iter().filter(|c| **c == NoteCheck::Unchecked).count()
    }

    /// Note del lint segnate come fatte o ignorate.
    pub fn checked_checks(&self) -> usize {
        self.checks.iter().filter(|c| c.is_checked()).count()
    }
}

/// Regola del lint di una nota, riconosciuta da intervallo e titolo: gli indici cambiano quando
/// altre note si aggiungono davanti.
#[derive(Clone, Debug, PartialEq)]
pub struct LintRef {
    pub range: Range<usize>,
    pub title: &'static str,
    pub rule: RuleId,
}

/// Azione dell'intestazione del «Prima» (pulsanti diretti e menu «⋯» quando lo spazio manca).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeaderAction {
    /// «Dividi in passi»: apre il piano a micro-prompt (#187).
    SplitSteps,
    /// «Libreria»: apre o chiude il pannello dei prompt salvati.
    Library,
    /// «Statistiche»: apre o chiude la scheda dello storico.
    Stats,
}

impl HeaderAction {
    /// Ordine del menu «⋯» (e delle voci quando un'azione non sta come pulsante).
    pub const ALL: [HeaderAction; 3] = [HeaderAction::SplitSteps, HeaderAction::Library, HeaderAction::Stats];
    /// Ordine di priorità con cui restano come pulsanti quando lo spazio manca: prima
    /// «Dividi in passi», che deve essere sempre raggiungibile.
    const PRIORITY: [HeaderAction; 3] = [HeaderAction::SplitSteps, HeaderAction::Library, HeaderAction::Stats];
    /// Ordine visivo sinistra → destra quando ci stanno tutti.
    const VISUAL: [HeaderAction; 3] = [HeaderAction::SplitSteps, HeaderAction::Stats, HeaderAction::Library];

    /// Chiave di traduzione dell'etichetta del pulsante e della voce di menu.
    pub fn label(self) -> &'static str {
        match self {
            HeaderAction::SplitSteps => "Dividi in passi",
            HeaderAction::Library => "Libreria",
            HeaderAction::Stats => "Statistiche",
        }
    }

    /// Id della voce nel menu «⋯».
    pub fn menu_id(self) -> u32 {
        match self {
            HeaderAction::SplitSteps => 1,
            HeaderAction::Library => 2,
            HeaderAction::Stats => 3,
        }
    }

    /// Azione corrispondente a un id del menu «⋯».
    pub fn from_menu_id(id: u32) -> Option<Self> {
        Self::ALL.into_iter().find(|a| a.menu_id() == id)
    }
}

/// Risultato del calcolo dell'intestazione del «Prima», senza dipendere dal disegno.
#[derive(Clone, Debug, Default, PartialEq)]
struct HeaderActionLayout {
    /// Pulsanti visibili con il loro rettangolo, in ordine visivo.
    buttons: Vec<(HeaderAction, Rect)>,
    /// Pulsante «⋯» quando qualche azione non sta come pulsante.
    menu: Option<Rect>,
    /// Azioni da mostrare nel menu «⋯» (quelle non visibili come pulsanti).
    hidden: Vec<HeaderAction>,
    /// Posizione del peso in token, se l'intestazione ha spazio per mostrarlo.
    weight_x: Option<f32>,
}

/// Azione chiesta dalla vista al control.
#[derive(Clone, Debug, PartialEq)]
pub enum PromptOut {
    /// «Invia a …»: incolla il «Dopo» nel pane di destinazione e preme Invio.
    Send,
    /// «Incolla senza inviare»: incolla il «Dopo» senza premere Invio.
    PasteWithoutSend,
    /// Apre il menu della destinazione, ancorato in (x, y) DIP.
    ChooseDestination(f32, f32),
    /// «Annulla» sulla trasformazione `id`: rianalizzare senza di essa.
    UndoTransform(usize),
    /// Pulsante di una nota (indice in [`PromptAnalysis::notes`]) e angolo per un menu, in DIP.
    NoteAction(usize, f32, f32),
    /// Secondo pulsante di una nota, con la parola da aggiungere al dizionario.
    SpellAdd(String),
    /// «Usa» sul candidato `.1` ([`PromptNote::choices`]) della nota `.0`, dalla scheda sul testo.
    NoteChoice(usize, usize),
    /// «Scarta bozza».
    DiscardDraft,
    /// Click sul nome di un file nella scheda.
    OpenFile(CodeSpot),
    /// Un `.prompt.md` aperto dall'albero o da Cerca file (#176).
    OpenPromptFile(std::path::PathBuf),
    /// «Salva» (`Ctrl+S`): il «Prima» va nel file collegato.
    SaveFile,
    /// «Chiudi file»: la finestra torna senza file.
    CloseFile,
    /// «Spegni regola» sulla scheda di una nota del lint.
    MuteRule(RuleId),
    /// Casella «fatto/ignorato» della nota `i` (indice in [`PromptAnalysis::notes`]).
    ToggleNoteCheck(usize),
    /// «Inserisci come checklist nel testo»: aggiunge al «Prima» i punti non spuntati.
    InsertChecklist,
    /// «×» su un allegato (#182).
    RemoveAttachment(usize),
    /// «×» sulle note degli allegati.
    DismissAttachNotes,
    /// Pannello della coda di un pane (`prompt_queue.rs`).
    Queue(PaneId, QueueAction),
    /// Libreria dei prompt riutilizzabili (#178).
    Library(LibraryOp),
    /// Pannello delle più destinazioni (`prompt_multi.rs`).
    Multi(MultiAction),
    /// Azione sull'anteprima dell'ultima risposta dell'agente (#185).
    Reply(ReplyAction),
    /// Pannello del confronto fra destinazioni (`prompt_compare.rs`).
    Compare(CompareAction),
    /// Piano a micro-prompt (`prompt_microplan.rs`, #187).
    Microplan(MicroAction),
    /// Menu «⋯» dell'intestazione del «Prima»: azioni che non stanno come pulsanti e
    /// angolo di apertura in DIP.
    HeaderMenu(Vec<HeaderAction>, f32, f32),
    /// Scheda «Statistiche» (#193).
    Stats(StatsAction),
    /// Pannello impostazioni della finestra (#191).
    Settings(SettingsOp),
}

/// File `.prompt.md` collegato alla finestra, mostrato nell'intestazione del «Prima».
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileTag {
    pub name: String,
    /// La finestra ha testo non ancora nel file.
    pub dirty: bool,
    /// Il file è cambiato mentre la finestra aveva modifiche.
    pub conflict: bool,
}

impl FileTag {
    fn header(&self) -> String {
        let mark = if self.dirty { " ●" } else { "" };
        let label = fill("Prima · {}", &[&format!("{}{mark}", self.name)]);
        if self.conflict { format!("{label} · {}", tr("cambiato anche nel file")) } else { label }
    }
}

/// Esito del click sulla vista.
#[derive(Clone, Debug, PartialEq)]
pub enum PromptClick {
    /// Il punto è nel testo del «Prima»: il click va all'editor.
    Left,
    /// Il click è stato consumato dalla vista (pulsanti, elenco, «Dopo», sfondo).
    Handled(Vec<PromptOut>),
    /// Premuta una barra di scorrimento del «Dopo»: il trascinamento segue con [`PromptView::drag`].
    After(TextDrag),
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Hit {
    Send,
    Paste,
    Copy,
    Discard,
    SaveFile,
    CloseFile,
    Destination,
    Bar,
    Transform(usize),
    Note(usize),
    NoteSecondary(usize),
    NoteCheck(usize),
    InsertChecklist,
    Attachment(usize),
    AttachNotes,
    Library(LibHit),
    Reply(ReplyAction),
    SplitSteps,
    /// Menu «⋯» con le azioni dell'intestazione che non stanno come pulsanti.
    HeaderMenu,
    Stats(StatsHit),
    Settings,
}

#[derive(Clone, Copy, Debug, Default)]
struct Layout {
    left_body: Rect,
    right_body: Rect,
    list: Option<Rect>,
    /// Colonna del «Prima», dove si rilasciano i file da allegare.
    drop: Rect,
}

/// Stato di presentazione della finestra del prompt dentro l'editor della console.
pub struct PromptView {
    pub analysis: PromptAnalysis,
    /// Intervalli in byte del testo del «Prima» incollati dall'utente (per la segmentazione #134).
    pasted: Vec<Range<usize>>,
    /// Incollati che coincidono con una copia fatta dentro Spritzer: testo e origine (I-17).
    copies: Vec<(String, Origin)>,
    /// Ultimo testo visto: serve ad aggiornare gli intervalli incollati dopo le modifiche.
    last_text: String,
    /// Editor in sola lettura del «Dopo» (scorrimento, testo e peso).
    after: Editor,
    /// Versione del buffer su cui è stata calcolata `analysis` (`u64::MAX` = nessuna).
    analyzed_version: u64,
    /// Etichetta della destinazione scelta (per la barra delle azioni).
    destination: Option<String>,
    /// Il pulsante «Invia» è attivo (destinazione esistente).
    can_send: bool,
    /// File `.prompt.md` collegato (#176).
    file: Option<FileTag>,
    /// Scadenza della cache della destinazione (testo, scaduta), accanto a «Dopo».
    cache: Option<(String, bool)>,
    list_scroll: f32,
    max_list_scroll: f32,
    layout: Layout,
    hits: Vec<(Hit, Rect)>,
    /// Righe dell'elenco che spiegano una nota (indice in [`PromptAnalysis::notes`]) con un
    /// tooltip, dell'ultimo disegno.
    note_tips: Vec<(usize, Rect)>,
    /// Parole sottolineate dell'ultimo disegno, con la loro nota: aprono la scheda.
    pub(super) note_words: Vec<(usize, Rect)>,
    pub(super) card: Card,
    /// Elenco degli allegati sotto il «Prima» (#182).
    pub(super) attach: AttachView,
    /// Prompt in coda, sopra la barra delle azioni (#180).
    pub(super) queue: QueuePanel,
    /// Più destinazioni: scelta ed esito (#181).
    pub(super) multi: MultiPanel,
    /// Confronto del «Dopo» fra destinazioni (#194).
    pub(super) compare: ComparePanel,
    /// Barra della destinazione sopra «Prima» e «Dopo» (#184).
    pub(super) bar: DestinationPanel,
    /// Nota scelta con la tastiera (indice in [`PromptAnalysis::notes`]), evidenziata nell'elenco.
    note_cursor: Option<usize>,
    /// Pannello «Libreria» al posto del «Dopo» (#178).
    pub(super) library: LibraryView,
    /// Pannello «Piano a passi» al posto del «Dopo» (#187).
    pub(super) microplan: MicroPlanView,
    /// Azioni dell'intestazione finite nel menu «⋯» nell'ultimo disegno.
    header_hidden: Vec<HeaderAction>,
    /// Scheda «Statistiche» al posto del «Dopo» (#193).
    pub(super) stats: StatsPanel,
    /// Pannello impostazioni della finestra (#191).
    pub(super) settings: PromptSettingsView,
    /// Corpo dell'ultimo disegno (dove si apre il pannello impostazioni).
    body: Rect,
    /// Termini della sessione di destinazione da completare nel «Prima»: termine e destinazione.
    terms: Vec<(String, String)>,
    /// Anteprima dell'ultima risposta dell'agente (#185), mostrata dopo un invio.
    reply: Option<ReplyPreview>,
    reply_rect: Rect,
    reply_scroll: f32,
    reply_max_scroll: f32,
}

impl PromptView {
    pub fn new() -> Self {
        Self {
            analysis: PromptAnalysis::default(),
            pasted: Vec::new(),
            copies: Vec::new(),
            last_text: String::new(),
            after: Editor::scratch("", SyntaxLang::Plain, true),
            analyzed_version: u64::MAX,
            destination: None,
            can_send: false,
            file: None,
            cache: None,
            list_scroll: 0.0,
            max_list_scroll: 0.0,
            layout: Layout::default(),
            hits: Vec::new(),
            note_tips: Vec::new(),
            note_words: Vec::new(),
            card: Card::default(),
            attach: AttachView::default(),
            queue: QueuePanel::default(),
            multi: MultiPanel::default(),
            compare: ComparePanel::default(),
            bar: DestinationPanel::default(),
            note_cursor: None,
            library: LibraryView::default(),
            microplan: MicroPlanView::default(),
            header_hidden: Vec::new(),
            stats: StatsPanel::default(),
            settings: PromptSettingsView::default(),
            body: Rect::default(),
            terms: Vec::new(),
            reply: None,
            reply_rect: Rect::default(),
            reply_scroll: 0.0,
            reply_max_scroll: 0.0,
        }
    }

    /// Testo della nota `i` nel «Prima» (la parola da aggiungere al dizionario).
    pub(super) fn note_word(&self, i: usize) -> Option<String> {
        let n = self.analysis.notes.get(i)?;
        self.last_text.get(n.range.clone()).map(str::to_string)
    }

    /// Testo nuovo (finestra appena aperta o riaperta con un incollato lungo): azzera l'analisi
    /// mostrata e, se `all_pasted`, segna tutto il testo come incollato.
    pub fn reset_with_text(&mut self, text: &str, all_pasted: bool) {
        self.last_text = text.to_string();
        self.pasted = if all_pasted && !text.is_empty() { vec![0..text.len()] } else { Vec::new() };
        self.copies.clear();
        self.analysis = PromptAnalysis::default();
        self.after.replace_text("", SyntaxLang::Plain);
        self.analyzed_version = u64::MAX;
        self.list_scroll = 0.0;
        self.hits.clear();
        self.note_words.clear();
        self.note_cursor = None;
        self.card.leave();
        self.sync_text(text);
    }

    /// Allinea gli intervalli incollati al testo corrente (modifiche, annulla/ripeti).
    pub fn sync_text(&mut self, text: &str) {
        if self.last_text != text {
            self.pasted = adjust_pasted(&self.pasted, &self.last_text, text);
            self.last_text = text.to_string();
            self.card.close();
        }
    }

    /// Registra un incollato `range` (in byte) sul testo corrente.
    pub fn add_pasted(&mut self, range: Range<usize>) {
        let len = self.last_text.len();
        let start = range.start.min(len);
        let end = range.end.min(len);
        if start < end {
            // La provenienza si cerca adesso: il registro tiene solo le ultime copie.
            if let Some(slice) = self.last_text.get(start..end)
                && let Some(entry) = provenance::lookup(slice)
            {
                let text = slice.trim_matches(['\n', '\r']).to_string();
                self.add_copy(text, entry.origin);
            }
            self.pasted.push(start..end);
            self.pasted = merge_ranges(std::mem::take(&mut self.pasted));
        }
    }

    /// Ricorda l'origine di un testo incollato; lo stesso testo tiene l'ultima.
    fn add_copy(&mut self, text: String, origin: Origin) {
        self.copies.retain(|(t, _)| *t != text);
        self.copies.push((text, origin));
        if self.copies.len() > provenance::MAX_ENTRIES {
            self.copies.remove(0);
        }
    }

    /// Termini proposti dal completamento; true se l'elenco è cambiato.
    pub fn set_terms(&mut self, terms: Vec<(String, String)>) -> bool {
        let changed = self.terms != terms;
        self.terms = terms;
        changed
    }

    pub fn terms(&self) -> &[(String, String)] {
        &self.terms
    }

    /// Testi incollati di provenienza nota.
    pub fn copies(&self) -> &[(String, Origin)] {
        &self.copies
    }

    /// Intervalli incollati (in byte) per la segmentazione quando arriverà #134.
    pub fn pasted(&self) -> &[Range<usize>] {
        &self.pasted
    }

    pub fn analyzed_version(&self) -> u64 {
        self.analyzed_version
    }

    /// Applica il risultato dell'analisi e aggiorna la sezione «Dopo».
    pub fn apply_analysis(&mut self, analysis: PromptAnalysis, version: u64) {
        let after = analysis.after.clone();
        let scroll = (self.after.scroll_x, self.after.scroll_y);
        if self.after.buf.text() != after {
            self.after.replace_text(&after, SyntaxLang::Plain);
            (self.after.scroll_x, self.after.scroll_y) = scroll;
            self.after.clamp_scroll();
        }
        self.card_rebind(&analysis);
        self.keep_note_cursor(&analysis);
        self.analysis = analysis;
        self.analyzed_version = version;
        self.max_list_scroll = self.max_list_scroll();
    }

    /// Destinazione mostrata nella barra delle azioni: etichetta e se l'invio è possibile.
    /// True se qualcosa è cambiato (serve ridisegnare).
    pub fn set_destination(&mut self, label: Option<String>, can_send: bool) -> bool {
        let changed = self.destination != label || self.can_send != can_send;
        self.destination = label;
        self.can_send = can_send;
        changed
    }

    /// File collegato; true se è cambiato qualcosa (serve ridisegnare).
    pub fn set_file(&mut self, tag: Option<FileTag>) -> bool {
        let changed = self.file != tag;
        self.file = tag;
        changed
    }

    /// Scadenza della cache; true se è cambiata (serve ridisegnare).
    pub fn set_cache(&mut self, cache: Option<(String, bool)>) -> bool {
        let changed = self.cache != cache;
        self.cache = cache;
        changed
    }

    /// Anteprima dell'ultima risposta dell'agente; true se è cambiata (serve ridisegnare).
    pub fn set_reply(&mut self, preview: Option<ReplyPreview>) -> bool {
        if self.reply == preview {
            return false;
        }
        if self.reply.as_ref().map(|p| p.text.as_str()) != preview.as_ref().map(|p| p.text.as_str()) {
            self.reply_scroll = 0.0;
        }
        self.reply = preview;
        true
    }

    /// Altezza dell'anteprima con `avail` disponibili; sotto [`REPLY_KEEP`] si toglie.
    fn reply_height(&self, avail: f32) -> f32 {
        if self.reply.is_some() && avail >= REPLY_KEEP { REPLY_H } else { 0.0 }
    }

    /// Rotella sull'anteprima: scorre il testo della risposta.
    fn reply_wheel(&mut self, x: f32, y: f32, delta: i32) -> bool {
        if !self.reply_rect.contains(x, y) || self.reply.is_none() {
            return false;
        }
        self.reply_scroll = (self.reply_scroll - delta as f32 / 120.0 * 3.0 * REPLY_LINE_H).clamp(0.0, self.reply_max_scroll);
        true
    }

    /// «Invia» attivo: con più destinazioni basta averne scelta una.
    fn sendable(&self) -> bool {
        self.multi.chosen().map_or(self.can_send, |n| n > 0)
    }

    /// Altezza della barra della lista di controllo sopra le note (#190).
    fn list_toolbar_h(&self) -> f32 {
        if self.analysis.has_checks() { LIST_TOOLBAR_H } else { 0.0 }
    }

    fn max_list_scroll(&self) -> f32 {
        let rows = self.analysis.notes.len() + self.analysis.transforms.len();
        let toolbar = self.list_toolbar_h();
        let h = self.layout.list.map_or(0.0, |r| (r.h - toolbar).max(0.0));
        (rows as f32 * ROW_H - (h - 8.0)).max(0.0)
    }

    /// Esegue l'azione di un pulsante dell'intestazione del «Prima» (anche scelta dal menu «⋯»).
    pub(super) fn header_action(&mut self, action: HeaderAction) -> Vec<PromptOut> {
        let mut outs = Vec::new();
        match action {
            HeaderAction::SplitSteps => outs.push(PromptOut::Microplan(MicroAction::Split)),
            HeaderAction::Library => {
                if !self.library.is_open() && self.stats.is_open() {
                    self.stats.set(None);
                    outs.push(PromptOut::Stats(StatsAction::Close));
                }
                outs.extend(self.library.hit(LibHit::Toggle));
            }
            HeaderAction::Stats => {
                if !self.stats.is_open() && self.library.is_open() {
                    self.library.close();
                }
                outs.extend(self.stats.hit(StatsHit::Toggle));
            }
        }
        outs
    }

    /// Rettangolo del click `x`, `y` (DIP): pulsanti e superfici della vista.
    pub fn click(&mut self, x: f32, y: f32) -> PromptClick {
        if self.settings.is_open() {
            return PromptClick::Handled(self.settings.click(x, y));
        }
        if let Some(outs) = self.queue.click(x, y).or_else(|| self.multi.click(x, y)).or_else(|| self.compare.click(x, y)) {
            return PromptClick::Handled(outs);
        }
        if let Some(outs) = self.microplan.click(x, y) {
            return PromptClick::Handled(outs);
        }
        let hit = self.hits.iter().rev().find(|(_, r)| r.contains(x, y)).map(|(h, r)| (*h, *r));
        // Un click fuori dal pannello riporta la tastiera al «Prima».
        self.library.click_at(x, y);
        self.microplan.click_at(x, y);
        if let Some((h, r)) = hit {
            let mut outs = Vec::new();
            match h {
                Hit::Send => {
                    if self.sendable() {
                        outs.push(PromptOut::Send);
                    }
                }
                Hit::Paste => {
                    if self.can_send && self.multi.chosen().is_none() {
                        outs.push(PromptOut::PasteWithoutSend);
                    }
                }
                Hit::Copy => {
                    if !self.analysis.after.is_empty() {
                        clipboard_set(&self.analysis.after);
                    }
                }
                Hit::Destination | Hit::Bar => outs.push(PromptOut::ChooseDestination(r.x, r.y + r.h)),
                Hit::Transform(id) => {
                    let undone = self.analysis.transforms.iter().find(|t| t.id == id).is_some_and(|t| t.undone);
                    if !undone {
                        outs.push(PromptOut::UndoTransform(id));
                    }
                }
                Hit::Note(i) => outs.push(PromptOut::NoteAction(i, r.x, r.y + r.h)),
                Hit::NoteSecondary(i) => {
                    if let Some(word) = self.note_word(i) {
                        outs.push(PromptOut::SpellAdd(word));
                    }
                }
                Hit::NoteCheck(i) => outs.push(PromptOut::ToggleNoteCheck(i)),
                Hit::InsertChecklist => outs.push(PromptOut::InsertChecklist),
                Hit::Discard => outs.push(PromptOut::DiscardDraft),
                Hit::SaveFile => outs.push(PromptOut::SaveFile),
                Hit::CloseFile => outs.push(PromptOut::CloseFile),
                Hit::Attachment(i) => outs.push(PromptOut::RemoveAttachment(i)),
                Hit::AttachNotes => outs.push(PromptOut::DismissAttachNotes),
                Hit::Library(h) => {
                    if h == LibHit::Toggle {
                        outs.extend(self.header_action(HeaderAction::Library));
                    } else {
                        outs.extend(self.library.hit(h));
                    }
                }
                Hit::Stats(h) => {
                    if matches!(h, StatsHit::Toggle) {
                        outs.extend(self.header_action(HeaderAction::Stats));
                    } else {
                        outs.extend(self.stats.hit(h));
                    }
                }
                Hit::Reply(action) => outs.push(PromptOut::Reply(action)),
                Hit::SplitSteps => outs.extend(self.header_action(HeaderAction::SplitSteps)),
                Hit::HeaderMenu => outs.push(PromptOut::HeaderMenu(self.header_hidden.clone(), r.x, r.y + r.h)),
                Hit::Settings => {
                    self.open_settings(self.body);
                    outs.push(PromptOut::Settings(SettingsOp::Open));
                }
            }
            return PromptClick::Handled(outs);
        }
        if self.reply_rect.contains(x, y) {
            return PromptClick::Handled(Vec::new());
        }
        if self.stats.contains(x, y) {
            return PromptClick::Handled(Vec::new());
        }
        if self.layout.left_body.contains(x, y) {
            return PromptClick::Left;
        }
        if self.microplan.is_open() && self.microplan.contains(x, y) {
            return self.microplan.text_press(x, y).map_or_else(|| PromptClick::Handled(Vec::new()), PromptClick::After);
        }
        if self.library.contains(x, y) {
            return self.library.text_press(x, y).map_or_else(|| PromptClick::Handled(Vec::new()), PromptClick::After);
        }
        // Del «Dopo» (sola lettura) rispondono solo le barre di scorrimento.
        if self.layout.right_body.contains(x, y)
            && self.after.on_scrollbar(x, y)
            && let Some(drag) = self.after.text_mouse_down(x, y, false)
        {
            return PromptClick::After(drag);
        }
        PromptClick::Handled(Vec::new())
    }

    /// Trascinamento di una barra del «Dopo» iniziato con [`PromptClick::After`].
    pub fn drag(&mut self, drag: TextDrag, x: f32, y: f32) {
        if !self.microplan.drag(drag, x, y) && !self.library.drag(drag, x, y) {
            self.after.text_mouse_drag(drag, x, y);
        }
    }

    /// Pollice del «Dopo» sotto il mouse (per ridisegnare l'evidenziazione).
    pub fn bar_hover_key(&self, x: f32, y: f32) -> Option<u32> {
        let g = self.after.geo;
        [g.vbar, g.hbar].iter().position(|b| b.is_some_and(|b| b.near_thumb(x, y))).map(|i| i as u32)
    }

    /// Indice/chiave dell'elemento interattivo sotto il punto (per l'hover e il cursore).
    pub fn interactive_at(&self, x: f32, y: f32) -> Option<u32> {
        if self.settings.is_open() {
            return self.settings.clickable_at(x, y).then_some(1);
        }
        self.queue
            .hover_key(x, y)
            .or_else(|| self.multi.hover_key(x, y))
            .or_else(|| self.compare.hover_key(x, y))
            .or_else(|| self.microplan.hover_key(x, y))
            .or_else(|| self.hits.iter().position(|(_, r)| r.contains(x, y)).map(|i| i as u32))
    }

    /// Tooltip (tradotto) sotto il punto: descrizione di un pulsante, oppure titolo e motivo della
    /// nota sulla riga dell'elenco. Le parole sottolineate aprono la scheda (`prompt_card.rs`).
    pub fn tooltip_at(&self, x: f32, y: f32) -> Option<(Rect, String)> {
        if self.settings.is_open() {
            return None;
        }
        if self.queue.contains(x, y) {
            return self.queue.tooltip_at(x, y);
        }
        if self.multi.contains(x, y) {
            return self.multi.tooltip_at(x, y);
        }
        if self.compare.contains(x, y) {
            return self.compare.tooltip_at(x, y);
        }
        if let Some(tip) = self.microplan.tooltip_at(x, y) {
            return Some(tip);
        }
        let Some((hit, r)) = self.hits.iter().rev().find(|(_, r)| r.contains(x, y)) else { return self.note_tip_at(x, y) };
        if *hit == Hit::Bar {
            return Some((*r, self.bar.tooltip()));
        }
        let text = match hit {
            Hit::Bar => "Scegli la destinazione dell'invio",
            Hit::Send if self.multi.chosen().is_some() => "Invia a ogni destinazione scelta il suo «Dopo»",
            Hit::Send if self.can_send => "Invia il testo «Dopo» al pane di destinazione",
            Hit::Send => "Nessuna destinazione",
            Hit::Paste => "Incolla il «Dopo» nel pane di destinazione senza inviare",
            Hit::Copy => "Copia il testo «Dopo»",
            Hit::Discard => "Svuota il «Prima» e cancella la bozza salvata",
            Hit::Destination => "Scegli la destinazione dell'invio",
            Hit::SaveFile => "Scrivi il «Prima» nel file (Ctrl+S)",
            Hit::CloseFile => "Torna alla finestra senza file",
            Hit::Transform(_) => "Annulla",
            Hit::Attachment(_) => "Rimuovi l'allegato",
            Hit::AttachNotes => "Chiudi le note",
            Hit::NoteCheck(_) => "Segna come fatto o ignorato",
            Hit::InsertChecklist => "Aggiunge al testo i punti non spuntati",
            Hit::Library(LibHit::Toggle) => "Salva e riusa i prompt di questo workspace",
            Hit::Reply(ReplyAction::Copy) => "Copia l'ultima risposta dell'agente",
            Hit::Reply(ReplyAction::UseAsNewDraft) => "Porta l'ultima risposta nel «Prima» come nuovo prompt",
            Hit::SplitSteps => "Trasforma l'elenco numerato del «Dopo» in una sequenza di micro-prompt",
            Hit::HeaderMenu => "Altre azioni del prompt",
            Hit::Stats(StatsHit::Toggle) => "Statistiche dei prompt scritti a mano",
            Hit::Settings => "Impostazioni della finestra del prompt",
            Hit::Note(_) | Hit::NoteSecondary(_) | Hit::Library(_) | Hit::Stats(_) => return None,
        };
        Some((*r, tr(text).to_string()))
    }

    /// Titolo e motivo delle note sotto il punto (più d'una se si sovrappongono).
    fn note_tip_at(&self, x: f32, y: f32) -> Option<(Rect, String)> {
        let mut found = self.note_tips.iter().filter(|(_, r)| r.contains(x, y)).peekable();
        let rect = found.peek()?.1;
        let mut texts: Vec<String> = Vec::new();
        for n in found.filter_map(|(i, _)| self.analysis.notes.get(*i)) {
            let text = [n.title.as_str(), n.message.as_str()].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join("\n");
            if !texts.contains(&text) {
                texts.push(text);
            }
        }
        (!texts.is_empty()).then(|| (rect, texts.join("\n\n")))
    }

    /// Il punto è nella colonna del «Prima» (testo o allegati) dell'ultimo disegno.
    pub(super) fn takes_drop(&self, x: f32, y: f32) -> bool {
        !self.settings.is_open() && self.layout.drop.contains(x, y)
    }

    /// Rotella: scorre il «Dopo» o l'elenco se il punto è lì; false se è il testo del «Prima».
    /// `horizontal` (`Shift+rotella`, touchpad) vale per il «Dopo».
    pub fn wheel(&mut self, x: f32, y: f32, delta: i32, horizontal: bool) -> bool {
        if self.settings.is_open() {
            return self.settings.wheel(x, y, delta);
        }
        if self.attach.wheel(x, y, delta)
            || self.queue.wheel(x, y, delta)
            || self.multi.wheel(x, y, delta)
            || self.compare.wheel(x, y, delta)
            || self.microplan.wheel(x, y, delta, horizontal)
            || self.library.wheel(x, y, delta, horizontal)
            || self.stats.wheel(x, y, delta)
            || self.reply_wheel(x, y, delta)
        {
            return true;
        }
        if self.layout.right_body.contains(x, y) {
            self.after.wheel(x, y, delta, horizontal);
            return true;
        }
        if self.layout.list.is_some_and(|r| r.contains(x, y)) {
            let step = -(delta as f32) / 120.0 * 3.0 * ROW_H;
            self.list_scroll = (self.list_scroll + step).clamp(0.0, self.max_list_scroll.max(0.0));
            return true;
        }
        false
    }

    /// Disegna la vista dentro `r` (corpo dell'editor, sotto l'intestazione della console).
    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &mut self,
        d: &mut Draw,
        r: Rect,
        t: &Theme,
        et: &Theme,
        editor: &mut Editor,
        focused: bool,
        hover: Option<(f32, f32)>,
        zoom: f32,
    ) {
        let text = editor.buf.text();
        self.sync_text(&text);
        self.hits.clear();
        self.note_tips.clear();
        self.note_words.clear();
        let o = tones(t);
        let body = r;
        self.body = body;
        self.settings.set_body(body);
        d.push_clip(body.x, body.y, body.w, body.h);
        d.fill(body.x, body.y, body.w, body.h, hex(t.bg));

        let footer_h = FOOTER_H.min(body.h);
        let footer = Rect::new(body.x, body.y + body.h - footer_h, body.w, footer_h);
        let mut content = Rect::new(body.x, body.y, body.w, (body.h - footer_h).max(0.0));

        // Coda del pane, attaccata alla barra delle azioni.
        let queue_h = self.queue.height(content.h);
        content.h -= queue_h;
        self.queue.draw(d, t, Rect::new(content.x, content.y + content.h, content.w, queue_h), hover);

        let multi_h = self.multi.height(content.h);
        content.h -= multi_h;
        self.multi.draw(d, t, Rect::new(content.x, content.y + content.h, content.w, multi_h), hover);

        // Anteprima dell'ultima risposta dell'agente, sopra i pannelli in basso.
        let reply_h = self.reply_height(content.h);
        content.h -= reply_h;
        let reply_rect = Rect::new(content.x, content.y + content.h, content.w, reply_h);
        self.draw_reply(d, t, reply_rect, hover);

        // Barra della destinazione, in cima.
        let bar_h = self.bar.height(content.h);
        if let Some(r) = self.bar.draw(d, t, Rect::new(content.x, content.y, content.w, bar_h), hover) {
            self.hits.push((Hit::Bar, r));
        }
        content.y += bar_h;
        content.h -= bar_h;

        // Elenco di note e trasformazioni: compare solo se c'è qualcosa da mostrare.
        let rows = row_count(self.analysis.notes.len(), self.analysis.transforms.len());
        let toolbar_h = self.list_toolbar_h();
        let mut list = None;
        if rows > 0 && content.h > 140.0 {
            let need = toolbar_h + rows as f32 * ROW_H + 10.0;
            let max_h = (content.h * 0.42).max(70.0).min(content.h - 90.0);
            let h = need.min(max_h).max(40.0);
            let lr = Rect::new(content.x, content.y + content.h - h, content.w, h);
            list = Some(lr);
            content.h = (content.h - h).max(0.0);
        }
        self.max_list_scroll = (rows as f32 * ROW_H - list.map_or(0.0, |lr| (lr.h - toolbar_h - 8.0).max(0.0))).max(0.0);
        self.list_scroll = self.list_scroll.clamp(0.0, self.max_list_scroll);

        let left_w = ((content.w - DIVIDER_W) / 2.0).floor().max(0.0);
        let left = Rect::new(content.x, content.y, left_w, content.h);
        let right = Rect::new(content.x + left_w + DIVIDER_W, content.y, (content.w - left_w - DIVIDER_W).max(0.0), content.h);
        if content.w > DIVIDER_W {
            d.fill(content.x + left_w, content.y, DIVIDER_W, content.h, hex(o.border));
        }

        let top_h = TOP_H.min(content.h);
        let mut left_body = Rect::new(left.x, content.y + top_h, left.w, (left.h - top_h).max(0.0));
        let attach_h = self.attach.height(left_body.h);
        left_body.h -= attach_h;
        let attach_rect = Rect::new(left.x, left_body.y + left_body.h, left.w, attach_h);
        let right_body = Rect::new(right.x, content.y + top_h, right.w, (right.h - top_h).max(0.0));
        let before = self.file.as_ref().map_or_else(|| tr("Prima").to_string(), FileTag::header);
        // Con il piano a passi, il confronto, la libreria o le statistiche aperti il loro pannello prende il posto del «Dopo».
        let microplan_open = self.microplan.is_open();
        let compare_open = self.compare.is_open();
        let stats_open = self.stats.is_open();
        let library_open = self.library.is_open() && !microplan_open && !compare_open && !stats_open;
        let right_body = if library_open || compare_open || microplan_open || stats_open { Rect::default() } else { right_body };
        let gear_w = 28.0;
        let gear_reserve = if top_h >= TOP_H && left.w > 140.0 { gear_w } else { 0.0 };
        let used = d.r.ui_text_width(&before) + PAD + 16.0;
        let weight = fill("{} token", &[&format_count(self.analysis.tokens_before, lang())]);
        let weight_w = d.r.ui_text_width(&weight);
        let header_rect = Rect::new(left.x, content.y, left.w, top_h);
        let header = if microplan_open {
            HeaderActionLayout {
                weight_x: (weight_w + 16.0 + gear_reserve < left.w)
                    .then_some(left.x + left.w - PAD - gear_reserve - weight_w),
                ..Default::default()
            }
        } else {
            header_actions_layout(header_rect, d.r.ui_text_width(&before), weight_w, gear_reserve, |a| {
                d.r.ui_text_width(tr(a.label())) + 20.0
            })
        };
        let title_w = (header_rect.x + used.min(left.w) - left.x - PAD)
            .max(0.0)
            .min((left.w - 2.0 * PAD - gear_reserve).max(0.0));
        draw_section_header(d, t, left.x, content.y, left.w, top_h, &before, title_w);
        if let Some(wx) = header.weight_x {
            draw_section_weight(d, t, wx, content.y, top_h, &weight);
        }
        if !microplan_open {
            for (action, br) in &header.buttons {
                let label = tr(action.label());
                let hov = hover.is_some_and(|(x, y)| br.contains(x, y));
                let active = match action {
                    HeaderAction::Library => library_open,
                    HeaderAction::Stats => stats_open,
                    HeaderAction::SplitSteps => false,
                };
                widgets::draw_button(d, t, *br, label, Style::Normal, true, hov, active);
                self.hits.push((
                    match action {
                        HeaderAction::SplitSteps => Hit::SplitSteps,
                        HeaderAction::Library => Hit::Library(LibHit::Toggle),
                        HeaderAction::Stats => Hit::Stats(StatsHit::Toggle),
                    },
                    *br,
                ));
            }
            if let Some(mr) = header.menu {
                let hov = hover.is_some_and(|(x, y)| mr.contains(x, y));
                widgets::icon_button(d, t, mr, glyph::MORE, Size::Header, Zone::Chrome, hov, hex(if hov { t.fg } else { t.muted }));
                self.hits.push((Hit::HeaderMenu, mr));
            }
        }
        self.header_hidden = header.hidden;
        if gear_reserve > 0.0 {
            let gr = Rect::new(left.x + left.w - PAD - 24.0, content.y + 2.0, 24.0, top_h - 5.0);
            let hov = hover.is_some_and(|(x, y)| gr.contains(x, y));
            widgets::icon_button(d, t, gr, glyph::SETTINGS, Size::Header, Zone::Chrome, hov, hex(if hov { t.fg } else { t.muted }));
            self.hits.push((Hit::Settings, gr));
        }
        if !library_open && !compare_open && !microplan_open && !stats_open {
            draw_section_header(d, t, right.x, content.y, right.w, top_h, tr("Dopo"), (right.w - 2.0 * PAD).max(0.0));
            let after_weight = fill("{} token", &[&format_count(self.analysis.tokens_after, lang())]);
            let ww = d.r.ui_text_width(&after_weight);
            if ww + 16.0 < right.w {
                draw_section_weight(d, t, right.x + right.w - PAD - ww, content.y, top_h, &after_weight);
            }
        }
        if let Some((text, expired)) = self.cache.as_ref().filter(|_| !library_open && !compare_open && !microplan_open && !stats_open) {
            // Fra il titolo e il peso, tagliata se non c'è posto.
            let x = right.x + PAD + d.r.ui_text_width(tr("Dopo")) + 16.0;
            let weight = fill("{} token", &[&format_count(self.analysis.tokens_after, lang())]);
            let room = right.x + right.w - PAD - d.r.ui_text_width(&weight) - 12.0 - x;
            if room >= 40.0 {
                let color = hex(if *expired { t.warn } else { t.muted });
                d.push_clip(x, content.y, room, top_h);
                let ty = style::center_y(content.y, top_h, 18.0);
                d.ui_text_sized(text, x, ty, room + 8.0, 20.0, color, style::FONT_SMALL, false);
                d.pop_clip();
            }
        }

        if left_body.w > 0.0 && left_body.h > 0.0 {
            editor.draw_area(d, left_body, t, et, focused && !self.library.has_focus() && !self.microplan.has_focus(), hover, zoom);
            super::prompt_library::draw_unfilled(d, t, editor, &self.pasted);
            self.draw_note_underlines(d, t, editor);
        }
        if right_body.w > 0.0 && right_body.h > 0.0 {
            self.after.draw_area(d, right_body, t, et, false, hover, zoom);
        }
        for (item, r) in self.attach.draw(d, t, attach_rect, hover) {
            self.hits.push((item.map_or(Hit::AttachNotes, Hit::Attachment), r));
        }
        let panel = Rect::new(right.x, content.y, right.w, right.h);
        if microplan_open {
            self.microplan.draw(d, t, et, panel, hover, zoom);
        } else if library_open {
            for (hit, r) in self.library.draw(d, t, et, panel, focused, hover, zoom) {
                self.hits.push((Hit::Library(hit), r));
            }
        }
        if compare_open {
            self.compare.draw(d, t, panel, hover);
        }
        if stats_open {
            for (hit, r) in self.stats.draw(d, t, panel, hover) {
                self.hits.push((Hit::Stats(hit), r));
            }
        }
        if let Some(lr) = list {
            self.draw_list(d, t, lr, hover);
        }
        self.draw_footer(d, t, footer, hover);
        self.layout = Layout { left_body, right_body, list, drop: left };
        if self.settings.is_open() {
            self.note_words.clear();
            self.note_tips.clear();
            self.settings.draw(d, t, body, hover);
        } else {
            self.card.open_requested(&self.note_words);
            self.card.follow(&self.note_words);
        }
        d.pop_clip();
    }

    fn draw_note_underlines(&mut self, d: &mut Draw, t: &Theme, editor: &Editor) {
        if self.analysis.notes.is_empty() && self.analysis.mentions.is_empty() {
            return;
        }
        let g = editor.geo;
        if g.line_h <= 0.0 || g.cw <= 0.0 || editor.buf.lines.is_empty() {
            return;
        }
        let text = editor.buf.text();
        let starts = line_starts(&text);
        let area = g.text;
        if area.w <= 0.0 || area.h <= 0.0 {
            return;
        }
        d.push_clip(area.x + g.gutter, area.y, (area.w - g.gutter).max(0.0), area.h);
        let notes = self.analysis.notes.iter().enumerate().map(|(i, n)| {
            let color = if self.analysis.note_check(i).is_checked() { t.muted } else { n.severity.color(t) };
            (n, Some(color))
        });
        let mentions = self.analysis.mentions.iter().map(|n| (n, None));
        // Le menzioni per prime: le note si disegnano sopra.
        let count = self.analysis.notes.len();
        let marks = mentions.enumerate().map(|(k, m)| (count + k, m)).chain(notes.enumerate());
        for (i, (note, color)) in marks {
            let (mut rs, mut re) = (note.range.start.min(text.len()), note.range.end.min(text.len()));
            while rs < text.len() && !text.is_char_boundary(rs) {
                rs += 1;
            }
            while re > rs && !text.is_char_boundary(re) {
                re -= 1;
            }
            if rs >= re {
                continue;
            }
            let (l0, c0) = byte_line_col(&starts, &text, rs);
            let (l1, c1) = byte_line_col(&starts, &text, re);
            for line in l0..=l1.min(editor.buf.lines.len().saturating_sub(1)) {
                let line_text = editor.buf.lines.get(line).map(String::as_str).unwrap_or("");
                let s = if line == l0 { c0.min(line_text.len()) } else { 0 };
                let e = if line == l1 { c1.min(line_text.len()) } else { line_text.len() };
                if e <= s {
                    continue;
                }
                let x = area.x + g.gutter - editor.scroll_x + vcol(line_text, s) as f32 * g.cw;
                let w = ((vcol(line_text, e) as f32 - vcol(line_text, s) as f32) * g.cw).max(2.0);
                let y = area.y + line as f32 * g.line_h - editor.scroll_y;
                if y + g.line_h < area.y || y > area.y + area.h {
                    continue;
                }
                let uy = (y + g.line_h - 3.0).max(area.y).min((area.y + area.h - 2.0).max(area.y));
                match color {
                    Some(c) => d.fill(x, uy, w, 2.0, hex(c)),
                    None => d.fill(x, uy + 1.0, w, 1.0, hex(t.muted).with_alpha(0.6)),
                }
                // Solo la parte a vista risponde al mouse.
                let (x0, x1) = (x.max(area.x + g.gutter), (x + w).min(area.x + area.w));
                let (y0, y1) = (y.max(area.y), (y + g.line_h).min(area.y + area.h));
                if x1 > x0 && y1 > y0 {
                    self.note_words.push((i, Rect::new(x0, y0, x1 - x0, y1 - y0)));
                }
            }
        }
        d.pop_clip();
    }

    fn draw_list(&mut self, d: &mut Draw, t: &Theme, r: Rect, hover: Option<(f32, f32)>) {
        let o = tones(t);
        d.fill(r.x, r.y, r.w, r.h, hex(o.chrome));
        d.fill(r.x, r.y, r.w, 1.0, hex(o.border));
        let toolbar_h = self.list_toolbar_h();
        if toolbar_h > 0.0 && r.h > toolbar_h + 1.0 {
            let tr_rect = Rect::new(r.x + PAD, r.y + 3.0, (r.w - 2.0 * PAD).max(0.0), toolbar_h - 5.0);
            let remaining = self.analysis.remaining_checks();
            let label = fill("Note da rivedere: {}", &[&remaining.to_string()]);
            let button = tr("Inserisci come checklist nel testo");
            let bw = (d.r.ui_text_width(button) + 24.0).max(48.0).min(tr_rect.w.max(0.0));
            let bh = BTN_H.min(tr_rect.h.max(0.0));
            let br = Rect::new(tr_rect.x + tr_rect.w - bw, tr_rect.y + ((tr_rect.h - bh) / 2.0).max(0.0), bw, bh);
            let enabled = remaining > 0;
            let hov = hover.is_some_and(|(x, y)| br.contains(x, y));
            widgets::draw_button(d, t, br, button, Style::Normal, enabled, hov, false);
            if enabled {
                self.hits.push((Hit::InsertChecklist, br));
            }
            let cw = (br.x - tr_rect.x - 8.0).max(0.0);
            if cw > 10.0 {
                d.push_clip(tr_rect.x, tr_rect.y, cw, tr_rect.h);
                d.ui_text(&label, tr_rect.x, style::center_y(tr_rect.y, tr_rect.h, 18.0), cw + 4.0, 20.0, hex(t.muted));
                d.pop_clip();
            }
        }
        let body = Rect::new(r.x, r.y + toolbar_h, r.w, (r.h - toolbar_h).max(0.0));
        d.push_clip(body.x, body.y, body.w, body.h);
        let mut y = body.y + 4.0 - self.list_scroll;
        let row_in = |ry: f32, lr: Rect| ry >= lr.y && ry + ROW_H <= lr.y + lr.h;
        for (i, note) in self.analysis.notes.iter().enumerate() {
            if row_in(y, body) {
                let rr = Rect::new(r.x + PAD, y, (r.w - 2.0 * PAD).max(0.0), ROW_H);
                if self.note_cursor == Some(i) {
                    d.fill_round(rr.x - 4.0, y + 1.0, rr.w + 8.0, ROW_H - 2.0, 4.0, hex(t.accent).with_alpha(0.16));
                }
                let check = self.analysis.note_check(i);
                let checked = check.is_checked();
                let text_x = if check.is_checkable() {
                    let box_r = Rect::new(rr.x, y + (ROW_H - 14.0) / 2.0, 14.0, 14.0);
                    let hit_r = Rect::new(rr.x - 3.0, y + 2.0, 20.0, ROW_H - 4.0);
                    let hov = hover.is_some_and(|(x, y2)| hit_r.contains(x, y2));
                    draw_check_box(d, t, box_r, checked, hov);
                    self.hits.push((Hit::NoteCheck(i), hit_r));
                    rr.x + 22.0
                } else {
                    d.ellipse(rr.x + 5.0, y + ROW_H / 2.0, 4.0, 4.0, hex(note.severity.color(t)), None);
                    rr.x + 16.0
                };
                let label = if note.title.is_empty() {
                    note.message.clone()
                } else if note.message.is_empty() {
                    note.title.clone()
                } else {
                    format!("{}: {}", note.title, note.message)
                };
                let mut right = rr.x + rr.w;
                if let Some(action) = &note.secondary_action {
                    let bw = (d.r.ui_text_width(action) + 20.0).max(48.0);
                    let br = Rect::new(right - bw, y + 2.0, bw, BTN_H);
                    let hov = hover.is_some_and(|(x, y2)| br.contains(x, y2));
                    widgets::draw_button(d, t, br, action, Style::Normal, true, hov, false);
                    self.hits.push((Hit::NoteSecondary(i), br));
                    right = br.x - 6.0;
                }
                if let Some(action) = &note.action {
                    let bw = (d.r.ui_text_width(action) + 20.0).max(48.0);
                    let br = Rect::new(right - bw, y + 2.0, bw, BTN_H);
                    let hov = hover.is_some_and(|(x, y2)| br.contains(x, y2));
                    widgets::draw_button(d, t, br, action, Style::Normal, true, hov, false);
                    self.hits.push((Hit::Note(i), br));
                    right = br.x - 6.0;
                }
                let text_w = (right - text_x - 6.0).max(0.0);
                let fg = if checked { t.muted } else { t.fg };
                d.push_clip(text_x, y, text_w, ROW_H);
                d.ui_text(&label, text_x, style::center_y(y, ROW_H, 18.0), text_w + 4.0, 20.0, hex(fg));
                d.pop_clip();
                self.note_tips.push((i, Rect::new(rr.x, y, (text_x - rr.x) + text_w, ROW_H)));
            }
            y += ROW_H;
        }
        for trn in &self.analysis.transforms {
            if row_in(y, body) {
                let rr = Rect::new(r.x + PAD, y, (r.w - 2.0 * PAD).max(0.0), ROW_H);
                let col = hex(if trn.undone { t.muted } else { t.accent });
                if trn.undone {
                    d.outline(rr.x + 5.0, y + ROW_H / 2.0 - 4.0, 8.0, 8.0, col, 1.0);
                } else {
                    d.ellipse(rr.x + 5.0, y + ROW_H / 2.0, 4.0, 4.0, col, None);
                }
                let mut label = trn.label.clone();
                if let Some(p) = trn.saving_pct {
                    label.push_str(&format!("  ({}%)", p));
                }
                let text_w = if trn.undone {
                    let s = tr("Annullata");
                    let sw = d.r.ui_text_width(s);
                    d.ui_text(s, rr.x + rr.w - sw - 4.0, style::center_y(y, ROW_H, 18.0), sw + 4.0, 20.0, hex(t.muted));
                    (rr.w - sw - 24.0).max(0.0)
                } else if trn.id == FIXED_TRANSFORM {
                    (rr.w - 20.0).max(0.0)
                } else {
                    let action = tr("Annulla");
                    let bw = (d.r.ui_text_width(action) + 20.0).max(48.0);
                    let br = Rect::new(rr.x + rr.w - bw, y + 2.0, bw, BTN_H);
                    let hov = hover.is_some_and(|(x, y2)| br.contains(x, y2));
                    widgets::draw_button(d, t, br, action, Style::Normal, true, hov, false);
                    self.hits.push((Hit::Transform(trn.id), br));
                    (br.x - rr.x - 14.0).max(0.0)
                };
                let fg = if trn.undone { t.muted } else { t.fg };
                d.push_clip(rr.x + 16.0, y, text_w, ROW_H);
                d.ui_text(&label, rr.x + 16.0, style::center_y(y, ROW_H, 18.0), text_w + 8.0, 20.0, hex(fg));
                d.pop_clip();
            }
            y += ROW_H;
        }
        d.pop_clip();
    }

    /// Anteprima dell'ultima risposta: intestazione con stato e pulsanti, testo scorrevole.
    fn draw_reply(&mut self, d: &mut Draw, t: &Theme, r: Rect, hover: Option<(f32, f32)>) {
        self.reply_rect = r;
        if r.h <= 0.0 || r.w <= 0.0 {
            return;
        }
        let Some(preview) = self.reply.as_ref() else { return };
        let o = tones(t);
        d.fill(r.x, r.y, r.w, r.h, hex(o.chrome));
        d.fill(r.x, r.y, r.w, 1.0, hex(o.border));
        d.push_clip(r.x, r.y + 1.0, r.w, (r.h - 1.0).max(0.0));
        let head_h = REPLY_HEAD_H.min(r.h);
        let btn_h = BTN_H.min((r.h - 4.0).max(0.0));
        let mut bx_right = r.x + r.w - PAD;
        let mut buttons = Vec::new();
        for action in ReplyAction::ALL.iter().rev() {
            let label = action.label();
            let w = (d.r.ui_text_width(label) + 24.0).max(48.0);
            let br = Rect::new(bx_right - w, r.y + ((head_h - btn_h) / 2.0).max(0.0), w, btn_h);
            buttons.push((*action, br));
            bx_right -= w + 6.0;
        }
        let room = (bx_right - r.x - PAD - 8.0).max(0.0);
        let ty = style::center_y(r.y, head_h, 18.0);
        let title = tr("Ultima risposta");
        let title_w = d.r.ui_text_width_sized(title, style::FONT_SMALL, true);
        d.push_clip(r.x + PAD, r.y, room, head_h);
        d.ui_text_sized(title, r.x + PAD, ty, (title_w + 4.0).min(room), 20.0, hex(t.fg), style::FONT_SMALL, true);
        let status = preview.state.label();
        let sx = r.x + PAD + title_w + 10.0;
        if room > title_w + 10.0 {
            let color = if preview.is_ready() { t.accent } else { t.warn };
            d.ui_text_sized(status, sx, ty, (r.x + PAD + room - sx).max(0.0), 20.0, hex(color), style::FONT_SMALL, false);
        }
        d.pop_clip();
        let body = Rect::new(r.x + PAD, r.y + head_h, (r.w - 2.0 * PAD).max(0.0), (r.h - head_h).max(0.0));
        let lines = reply_lines(&preview.text);
        self.reply_max_scroll = (lines.len() as f32 * REPLY_LINE_H - body.h).max(0.0);
        self.reply_scroll = self.reply_scroll.clamp(0.0, self.reply_max_scroll);
        if body.w > 0.0 && body.h > 0.0 {
            d.push_clip(body.x, body.y, body.w, body.h);
            for (i, line) in lines.iter().enumerate() {
                let y = body.y + i as f32 * REPLY_LINE_H - self.reply_scroll;
                if y + REPLY_LINE_H < body.y || y > body.y + body.h {
                    continue;
                }
                d.ui_text_sized(line, body.x, y, body.w, REPLY_LINE_H, hex(t.fg), style::FONT_SMALL, false);
            }
            d.pop_clip();
        }
        for (action, br) in buttons {
            let enabled = action.enabled(preview);
            let hov = hover.is_some_and(|(x, y)| br.contains(x, y));
            widgets::draw_button(d, t, br, action.label(), Style::Normal, enabled, hov, false);
            if enabled {
                self.hits.push((Hit::Reply(action), br));
            }
        }
        d.pop_clip();
    }

    fn draw_footer(&mut self, d: &mut Draw, t: &Theme, r: Rect, hover: Option<(f32, f32)>) {
        let o = tones(t);
        d.fill(r.x, r.y, r.w, r.h, hex(o.chrome));
        d.fill(r.x, r.y, r.w, 1.0, hex(o.border));
        if r.w <= 0.0 || r.h <= 0.0 {
            return;
        }
        let mut x = r.x + PAD;
        let y = r.y + ((r.h - 28.0) / 2.0).max(2.0);
        let h: f32 = 28.0_f32.min((r.h - 4.0).max(0.0));
        let multi = self.multi.chosen();
        let send_label = match (multi, &self.destination) {
            (Some(n), _) => fill("Invia alle destinazioni scelte ({})", &[&n.to_string()]),
            (None, Some(name)) => fill("Invia a «{}»", &[name]),
            (None, None) => tr("Invia").to_string(),
        };
        let w = (d.r.ui_text_width(&send_label) + 24.0).max(48.0);
        let br = Rect::new(x, y, w, h);
        let hov = hover.is_some_and(|(px, py)| br.contains(px, py));
        widgets::draw_button(d, t, br, &send_label, Style::Primary, self.sendable(), hov, false);
        if self.sendable() {
            self.hits.push((Hit::Send, br));
        }
        x += w + 4.0;
        // Selettore della destinazione (menu ?).
        let dr = Rect::new(x, y, 28.0, h);
        let hov = hover.is_some_and(|(px, py)| dr.contains(px, py));
        widgets::icon_button(d, t, dr, glyph::CHEVRON_DOWN, Size::Header, Zone::Chrome, hov, hex(if hov { t.fg } else { t.muted }));
        self.hits.push((Hit::Destination, dr));
        x += 28.0 + 12.0;
        // Con un file collegato «Salva» e «Chiudi file» prendono il posto di «Scarta bozza».
        let mut buttons = Vec::new();
        if let Some(f) = &self.file {
            buttons.push((Hit::SaveFile, tr("Salva").to_string(), f.dirty));
            buttons.push((Hit::CloseFile, tr("Chiudi file").to_string(), true));
        }
        buttons.push((Hit::Paste, tr("Incolla senza inviare").to_string(), self.can_send && multi.is_none()));
        buttons.push((Hit::Copy, tr("Copia").to_string(), !self.analysis.after.is_empty()));
        if self.file.is_none() {
            buttons.push((Hit::Discard, tr("Scarta bozza").to_string(), !self.last_text.trim().is_empty()));
        }
        for (hit, label, enabled) in buttons {
            let w = (d.r.ui_text_width(&label) + 24.0).max(48.0);
            if x + w > r.x + r.w - PAD {
                break;
            }
            let br = Rect::new(x, y, w, h);
            let hov = hover.is_some_and(|(px, py)| br.contains(px, py));
            widgets::draw_button(d, t, br, &label, Style::Normal, enabled, hov, false);
            if enabled {
                self.hits.push((hit, br));
            }
            x += w + 8.0;
        }
        if let Some(cost) = &self.analysis.cost {
            let w = d.r.ui_text_width(cost);
            // In una finestra stretta il testo si taglia invece di sparire.
            let left = (r.x + r.w - PAD - w).max(x);
            let room = r.x + r.w - PAD - left;
            if room >= 40.0 {
                d.push_clip(left, r.y, room, r.h);
                d.ui_text(cost, left, style::center_y(r.y, r.h, 18.0), w + 4.0, 20.0, hex(t.muted));
                d.pop_clip();
            }
        }
    }
}

#[cfg(test)]
impl PromptView {
    /// Pulsante di una riduzione disegnato sotto `r`.
    pub(super) fn cover_for_test(&mut self, r: Rect) {
        self.hits.push((Hit::Transform(1), r));
    }
}

impl Default for PromptView {
    fn default() -> Self {
        Self::new()
    }
}

impl Explorer {
    /// Anteprima dell'ultima risposta nella finestra del prompt; true se qualche vista è cambiata.
    pub fn set_prompt_reply(&mut self, preview: Option<ReplyPreview>) -> bool {
        let mut changed = false;
        self.each_prompt_editor_mut(|e| {
            if let Some(p) = e.prompt.as_deref_mut() {
                changed |= p.set_reply(preview.clone());
            }
        });
        changed
    }
}

/// Righe dell'anteprima della risposta: il testo vuoto non mostra righe.
fn reply_lines(text: &str) -> Vec<&str> {
    text.lines().collect()
}

/// Casella «fatto/ignorato» alta 14 DIP: vuota con il filo, spuntata piena d'accento (#190).
fn draw_check_box(d: &mut Draw, t: &Theme, r: Rect, checked: bool, hover: bool) {
    let o = tones(t);
    if checked {
        d.fill_round(r.x, r.y, r.w, r.h, 3.0, hex(t.accent));
        widgets::icon(d, glyph::CHECK_MARK, r, Size::Header, hex(o.on_accent));
    } else {
        if hover {
            d.fill_round(r.x, r.y, r.w, r.h, 3.0, hex(o.hover_chrome));
        }
        d.outline_round(r.x, r.y, r.w, r.h, 3.0, hex(if hover { t.fg } else { o.border_strong }), 1.0);
    }
}

fn draw_section_header(d: &mut Draw, t: &Theme, x: f32, y: f32, w: f32, h: f32, label: &str, title_w: f32) {
    let o = tones(t);
    if w <= 0.0 || h <= 0.0 {
        return;
    }
    d.fill(x, y, w, h, hex(o.chrome));
    d.fill(x, y + h - 1.0, w, 1.0, hex(o.border));
    let ty = style::center_y(y, h, 18.0);
    d.ui_text_sized(label, x + PAD, ty, title_w.max(0.0), 20.0, hex(t.fg), style::FONT_SMALL, true);
}

fn draw_section_weight(d: &mut Draw, t: &Theme, x: f32, y: f32, h: f32, text: &str) {
    let w = d.r.ui_text_width(text) + 4.0;
    let ty = style::center_y(y, h, 18.0);
    d.ui_text_sized(text, x, ty, w, 20.0, hex(t.muted), style::FONT_SMALL, false);
}

// ---------- logica pura (con test) ----------

/// Disposizione dei pulsanti dell'intestazione del «Prima» in `r`: tutte le azioni come pulsanti
/// se ci stanno; altrimenti un menu «⋯» con le azioni che non stanno, dando priorità a «Dividi in
/// passi». Se il peso in token impedisce anche il solo menu, l'intestazione cede il peso.
fn header_actions_layout(
    r: Rect,
    title_w: f32,
    weight_w: f32,
    gear_reserve: f32,
    width_of: impl Fn(HeaderAction) -> f32,
) -> HeaderActionLayout {
    let used = title_w + PAD + 16.0;
    let min_x = r.x + used.min(r.w);
    let edge = r.x + r.w - PAD - gear_reserve;
    let weight_x = (weight_w + 16.0 + gear_reserve < r.w).then_some(edge - weight_w);
    let mut out = HeaderActionLayout { weight_x, ..Default::default() };
    if r.h < TOP_H || edge <= min_x {
        return out;
    }
    let widths: Vec<(HeaderAction, f32)> = HeaderAction::VISUAL.into_iter().map(|a| (a, width_of(a))).collect();
    let width = |a: HeaderAction| widths.iter().find(|(x, _)| *x == a).map_or(0.0, |(_, w)| *w);
    let btn_h = (r.h - 5.0).max(0.0);
    let on = |x: f32, w: f32| Rect::new(x, r.y + 2.0, w, btn_h);
    let total_all: f32 = widths.iter().map(|(_, w)| *w).sum::<f32>() + HEADER_GAP * (widths.len().saturating_sub(1) as f32);
    for keep_weight in [true, false] {
        if keep_weight && weight_x.is_none() {
            continue;
        }
        let buttons_end = if keep_weight { edge - weight_w - 12.0 } else { edge };
        if total_all <= buttons_end - min_x {
            let mut x = buttons_end - total_all;
            for &(a, w) in &widths {
                out.buttons.push((a, on(x, w)));
                x += w + HEADER_GAP;
            }
            out.menu = None;
            out.hidden.clear();
            out.weight_x = if keep_weight { weight_x } else { None };
            return out;
        }
        let menu_x = buttons_end - HEADER_MENU_W;
        if menu_x < min_x {
            continue;
        }
        let direct_end = menu_x - HEADER_GAP;
        let avail = direct_end - min_x;
        let mut chosen: Vec<HeaderAction> = Vec::new();
        let mut total = 0.0;
        for a in HeaderAction::PRIORITY {
            let w = width(a);
            let extra = if chosen.is_empty() { w } else { HEADER_GAP + w };
            if total + extra <= avail {
                chosen.push(a);
                total += extra;
            }
        }
        let mut x = direct_end - total;
        for &(a, w) in &widths {
            if chosen.contains(&a) {
                out.buttons.push((a, on(x, w)));
                x += w + HEADER_GAP;
            }
        }
        out.menu = Some(on(menu_x, HEADER_MENU_W));
        out.hidden = HeaderAction::ALL.into_iter().filter(|a| !chosen.contains(a)).collect();
        out.weight_x = if keep_weight { weight_x } else { None };
        return out;
    }
    out
}

/// Righe che compongono l'elenco completo delle note e delle trasformazioni.
pub(crate) fn row_count(notes: usize, transforms: usize) -> usize {
    notes + transforms
}

/// Numero con separatore delle migliaia nella lingua dell'interfaccia (2.100 / 2,100).
pub(crate) fn format_count(n: u64, l: Lang) -> String {
    let s = n.to_string();
    let sep = if l == Lang::En { ',' } else { '.' };
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    let first = s.len() % 3;
    if first > 0 {
        out.push_str(&s[..first]);
    }
    let mut i = first;
    while i < s.len() {
        if !out.is_empty() {
            out.push(sep);
        }
        out.push_str(&s[i..i + 3]);
        i += 3;
    }
    out
}

/// Inizio in byte di ogni riga del testo (l'ultima voce può essere `text.len()` se finisce con
/// un ritorno a capo).
pub(crate) fn line_starts(text: &str) -> Vec<usize> {
    let mut v = vec![0];
    v.extend(text.match_indices('\n').map(|(i, _)| i + 1));
    v
}

fn byte_line_col(starts: &[usize], text: &str, at: usize) -> (usize, usize) {
    let at = at.min(text.len());
    let line = match starts.binary_search(&at) {
        Ok(i) => i,
        Err(i) => i.saturating_sub(1),
    };
    let start = starts.get(line).copied().unwrap_or(0).min(at);
    (line, at - start)
}

fn common_prefix(a: &str, b: &str) -> usize {
    let mut p = a.bytes().zip(b.bytes()).take_while(|(x, y)| x == y).count();
    while p > 0 && (!a.is_char_boundary(p) || !b.is_char_boundary(p)) {
        p -= 1;
    }
    p
}

fn common_suffix(a: &str, b: &str, prefix: usize) -> usize {
    let max = (a.len() - prefix).min(b.len() - prefix);
    let mut s = a.as_bytes()[a.len() - max..]
        .iter()
        .rev()
        .zip(b.as_bytes()[b.len() - max..].iter().rev())
        .take_while(|(x, y)| x == y)
        .count();
    while s > 0 && (!a.is_char_boundary(a.len() - s) || !b.is_char_boundary(b.len() - s)) {
        s -= 1;
    }
    s
}

/// Sposta gli intervalli incollati attraverso una modifica del testo (prefisso e suffisso comuni
/// restano, il tratto diverso si sostituisce). Un incollato che finisce dentro il tratto
/// sostituito si stringe sul nuovo tratto o sparisce se il tratto è stato cancellato.
pub(crate) fn adjust_pasted(ranges: &[Range<usize>], old: &str, new: &str) -> Vec<Range<usize>> {
    if old == new {
        return ranges.to_vec();
    }
    let pre = common_prefix(old, new);
    let suf = common_suffix(old, new, pre);
    let old_start = pre;
    let old_end = old.len() - suf;
    let new_end = new.len() - suf;
    let delta = new.len() as isize - old.len() as isize;
    let map_start = |p: usize| -> usize {
        if p < old_start {
            p
        } else if p >= old_end {
            (p as isize + delta).max(0) as usize
        } else {
            pre
        }
    };
    let map_end = |p: usize| -> usize {
        if p <= old_start {
            p
        } else if p >= old_end {
            (p as isize + delta).max(0) as usize
        } else {
            new_end
        }
    };
    let mut out = Vec::new();
    for r in ranges {
        let mut s = map_start(r.start).min(new.len());
        let mut e = map_end(r.end).min(new.len());
        if s > e {
            std::mem::swap(&mut s, &mut e);
        }
        while s < new.len() && !new.is_char_boundary(s) {
            s += 1;
        }
        while e > s && !new.is_char_boundary(e) {
            e -= 1;
        }
        if s < e {
            out.push(s..e);
        }
    }
    merge_ranges(out)
}

/// Unisce intervalli sovrapposti o adiacenti e scarta quelli vuoti.
pub(crate) fn merge_ranges(mut ranges: Vec<Range<usize>>) -> Vec<Range<usize>> {
    ranges.retain(|r| r.start < r.end);
    ranges.sort_by_key(|r| r.start);
    let mut out: Vec<Range<usize>> = Vec::new();
    for r in ranges {
        if let Some(last) = out.last_mut()
            && r.start <= last.end
        {
            last.end = last.end.max(r.end);
            continue;
        }
        out.push(r);
    }
    out
}

/// Converte una posizione del buffer in byte nel testo (per registrare l'incollato).
pub(crate) fn pos_to_byte(text: &str, pos: Pos) -> usize {
    let starts = line_starts(text);
    let start = starts.get(pos.line).copied().unwrap_or(text.len()).min(text.len());
    let next = starts.get(pos.line + 1).copied().unwrap_or(text.len() + 1);
    let line_end = next.saturating_sub(1).max(start).min(text.len());
    (start + pos.col).min(line_end)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::boundary::ui::scrollbar::Bar;
    use crate::entity::prompt::reply::ReplyState;

    #[test]
    fn count_format_uses_language_separator() {
        assert_eq!(format_count(0, Lang::It), "0");
        assert_eq!(format_count(999, Lang::It), "999");
        assert_eq!(format_count(1_000, Lang::It), "1.000");
        assert_eq!(format_count(2_100, Lang::It), "2.100");
        assert_eq!(format_count(12_345, Lang::It), "12.345");
        assert_eq!(format_count(2_100, Lang::En), "2,100");
        assert_eq!(format_count(1_000_000, Lang::En), "1,000,000");
    }

    #[test]
    fn line_col_and_pos_to_byte() {
        let t = "abc\ndèf\n";
        assert_eq!(line_starts(t), vec![0, 4, 9]);
        assert_eq!(pos_to_byte(t, Pos::new(0, 2)), 2);
        assert_eq!(pos_to_byte(t, Pos::new(1, 1)), 5);
        assert_eq!(pos_to_byte(t, Pos::new(1, 99)), 8);
        assert_eq!(pos_to_byte(t, Pos::new(2, 0)), 9);
    }

    #[test]
    fn pasted_ranges_follow_insertions_and_deletions() {
        let old = "scrivi\nlog lungo\n";
        let range = vec![7..16];
        // Inserimento prima dell'incollato: l'incollato slitta.
        let new = format!("pre {old}");
        assert_eq!(adjust_pasted(&range, old, &new), vec![11..20]);
        // Battitura dopo l'incollato: resta lo stesso.
        let new = format!("{old}fine");
        assert_eq!(adjust_pasted(&range, old, &new), vec![7..16]);
        // Cancellazione di un carattere prima dell'incollato.
        let new = old.replacen("scrivi", "scriv", 1);
        assert_eq!(adjust_pasted(&range, old, &new), vec![6..15]);
        // Cancellazione di parte dell'incollato: si stringe al tratto rimasto.
        let new = old.replacen("log lungo", "log", 1);
        assert!(adjust_pasted(&range, old, &new).iter().all(|r| r.end <= new.len()));
    }

    #[test]
    fn copies_keep_the_last_origin_and_reset_clears_them() {
        let mut pv = PromptView::new();
        let origin = |page: &str| Origin::BrowserError { page: page.into() };
        pv.add_copy("x".into(), origin("a"));
        pv.add_copy("x".into(), origin("b"));
        assert_eq!(pv.copies(), [("x".to_string(), origin("b"))]);
        pv.reset_with_text("", false);
        assert!(pv.copies().is_empty());
    }

    #[test]
    fn merge_and_add_pasted() {
        let mut pv = PromptView::new();
        pv.sync_text("abcdef");
        pv.add_pasted(2..4);
        pv.add_pasted(3..6);
        pv.add_pasted(0..1);
        assert_eq!(pv.pasted(), &[0..1, 2..6]);
        pv.sync_text("xxabcdef");
        assert_eq!(pv.pasted(), &[2..3, 4..8]);
        pv.reset_with_text("tutto incollato", true);
        assert_eq!(pv.pasted(), &[0..15]);
        pv.reset_with_text("", true);
        assert!(pv.pasted().is_empty());
    }

    #[test]
    fn analysis_updates_after_and_version() {
        let mut pv = PromptView::new();
        assert_eq!(pv.analyzed_version(), u64::MAX);
        let a = PromptAnalysis {
            mentions: Vec::new(),
            tokens_before: 2_100,
            tokens_after: 380,
            after: "il test".into(),
            notes: vec![PromptNote {
                files: Vec::new(),
                range: 0..3,
                title: "nota".into(),
                message: "messaggio".into(),
                severity: NoteSeverity::Suggestion,
                action: Some("Applica".into()),
                secondary_action: None,
                choices: Vec::new(),
            }],
            transforms: vec![PromptTransform { id: 7, label: "log ridotto".into(), saving_pct: Some(-87), undone: false }],
            cost: None,
            rules: Vec::new(),
            checks: Vec::new(),
        };
        pv.apply_analysis(a.clone(), 5);
        assert_eq!(pv.analyzed_version(), 5);
        assert_eq!(pv.analysis, a);
        assert_eq!(pv.after.buf.text(), "il test");
    }

    /// Vista con il «Dopo» «disegnato»: testo più alto e più largo della sezione, barre comprese.
    fn scrollable_after() -> PromptView {
        let mut pv = PromptView::new();
        pv.layout = Layout {
            left_body: Rect::new(0.0, 28.0, 399.0, 200.0),
            right_body: Rect::new(400.0, 28.0, 400.0, 200.0),
            list: None,
            drop: Rect::new(0.0, 0.0, 399.0, 228.0),
        };
        pv.after.geo.text = pv.layout.right_body;
        pv.after.geo.gutter = 60.0;
        pv.after.geo.line_h = 20.0;
        pv.after.geo.cw = 10.0;
        pv.apply_analysis(PromptAnalysis { after: long_text(100, 200), ..Default::default() }, 1);
        let g = pv.after.geo;
        pv.after.geo.vbar = Bar::new(true, Rect::new(790.0, 28.0, 10.0, 200.0), 200.0, g.max_y, 0.0);
        pv.after.geo.hbar = Bar::new(false, Rect::new(460.0, 218.0, 330.0, 10.0), 330.0, g.max_x, 0.0);
        pv
    }

    fn long_text(lines: usize, cols: usize) -> String {
        vec!["x".repeat(cols); lines].join("\n")
    }

    #[test]
    fn shift_wheel_on_after_scrolls_only_horizontally() {
        let mut pv = scrollable_after();
        assert!(pv.wheel(500.0, 100.0, -120, true));
        assert!(pv.after.scroll_x > 0.0);
        assert_eq!(pv.after.scroll_y, 0.0);
        for _ in 0..200 {
            pv.wheel(500.0, 100.0, -120, true);
        }
        assert_eq!(pv.after.scroll_x, pv.after.geo.max_x);
    }

    #[test]
    fn plain_wheel_on_after_scrolls_only_vertically() {
        let mut pv = scrollable_after();
        assert!(pv.wheel(500.0, 100.0, -120, false));
        assert!(pv.after.scroll_y > 0.0);
        assert_eq!(pv.after.scroll_x, 0.0);
    }

    #[test]
    fn wheel_and_click_on_before_leave_after_still() {
        let mut pv = scrollable_after();
        assert!(!pv.wheel(100.0, 100.0, -120, false));
        assert!(!pv.wheel(100.0, 100.0, -120, true));
        assert_eq!(pv.click(100.0, 100.0), PromptClick::Left);
        assert_eq!((pv.after.scroll_x, pv.after.scroll_y), (0.0, 0.0));
    }

    #[test]
    fn after_scrollbars_drag_and_jump() {
        let mut pv = scrollable_after();
        // Barra orizzontale: pressione sul pollice e trascinamento fino in fondo e ritorno.
        let PromptClick::After(h) = pv.click(465.0, 222.0) else { panic!("barra orizzontale") };
        pv.drag(h, 2000.0, 222.0);
        assert_eq!((pv.after.scroll_x, pv.after.scroll_y), (pv.after.geo.max_x, 0.0));
        pv.drag(h, 0.0, 222.0);
        assert_eq!(pv.after.scroll_x, 0.0);
        // Barra verticale.
        let PromptClick::After(v) = pv.click(795.0, 30.0) else { panic!("barra verticale") };
        pv.drag(v, 795.0, 2000.0);
        assert_eq!((pv.after.scroll_x, pv.after.scroll_y), (0.0, pv.after.geo.max_y));
        // Click sulla guida, lontano dal pollice: salta lì.
        pv.after.scroll_y = 0.0;
        assert!(matches!(pv.click(795.0, 150.0), PromptClick::After(_)));
        assert!(pv.after.scroll_y > 0.0);
        // Il testo del «Dopo» (sola lettura) non risponde al click.
        assert_eq!(pv.click(500.0, 100.0), PromptClick::Handled(Vec::new()));
    }

    #[test]
    fn new_analysis_keeps_after_scroll_within_limits() {
        let mut pv = scrollable_after();
        (pv.after.scroll_x, pv.after.scroll_y) = (500.0, 300.0);
        let analysis = |after: String| PromptAnalysis { after, ..Default::default() };
        pv.apply_analysis(analysis(long_text(101, 200)), 2);
        assert_eq!((pv.after.scroll_x, pv.after.scroll_y), (500.0, 300.0));
        pv.apply_analysis(analysis(long_text(20, 60)), 3);
        assert_eq!((pv.after.scroll_x, pv.after.scroll_y), (pv.after.geo.max_x, pv.after.geo.max_y));
        assert!(pv.after.scroll_x < 500.0 && pv.after.scroll_y < 300.0);
        pv.apply_analysis(analysis("corto".into()), 4);
        assert_eq!((pv.after.scroll_x, pv.after.scroll_y), (0.0, 0.0));
    }

    #[test]
    fn click_on_buttons_returns_actions_and_left_falls_to_editor() {
        let mut pv = PromptView::new();
        pv.reset_with_text("ciao", false);
        pv.set_destination(Some("Claude".into()), true);
        pv.layout = Layout {
            left_body: Rect::new(0.0, 28.0, 399.0, 334.0),
            right_body: Rect::new(400.0, 28.0, 400.0, 334.0),
            list: None,
            drop: Rect::new(0.0, 0.0, 399.0, 362.0),
        };
        let send = Rect::new(12.0, 367.0, 120.0, 28.0);
        pv.hits.push((Hit::Send, send));
        assert_eq!(pv.click(20.0, 380.0), PromptClick::Handled(vec![PromptOut::Send]));
        assert_eq!(pv.click(50.0, 100.0), PromptClick::Left);
        assert_eq!(pv.click(500.0, 100.0), PromptClick::Handled(Vec::new()));
        pv.set_destination(None, false);
        assert_eq!(pv.click(20.0, 380.0), PromptClick::Handled(Vec::new()));
    }

    #[test]
    fn reply_preview_has_height_scroll_and_actions() {
        let mut pv = PromptView::new();
        let progress = ReplyPreview { text: String::new(), state: ReplyState::InProgress };
        assert!(pv.set_reply(Some(progress.clone())));
        assert!(!pv.set_reply(Some(progress)));
        assert_eq!(pv.reply_height(REPLY_KEEP - 1.0), 0.0);
        assert_eq!(pv.reply_height(REPLY_KEEP), REPLY_H);
        let ready = ReplyPreview { text: "Fatto\nsu due righe".into(), state: ReplyState::Ready };
        assert!(pv.set_reply(Some(ready)));
        assert_eq!(reply_lines(""), Vec::<&str>::new());
        assert_eq!(reply_lines("a\r\nb"), ["a", "b"]);
        pv.reply_rect = Rect::new(0.0, 300.0, 400.0, REPLY_H);
        pv.reply_max_scroll = 3.0 * REPLY_LINE_H;
        assert!(pv.reply_wheel(10.0, 310.0, -120));
        assert!(pv.reply_scroll > 0.0);
        assert!(!pv.reply_wheel(500.0, 310.0, -120));
        pv.hits.push((Hit::Reply(ReplyAction::Copy), Rect::new(10.0, 302.0, 60.0, 24.0)));
        assert_eq!(pv.click(20.0, 310.0), PromptClick::Handled(vec![PromptOut::Reply(ReplyAction::Copy)]));
        assert_eq!(pv.click(200.0, 350.0), PromptClick::Handled(Vec::new()));
        assert!(pv.set_reply(None));
        assert!(!pv.set_reply(None));
    }

    #[test]
    fn hovering_a_list_row_explains_its_notes() {
        let mut v = PromptView::new();
        let note = |title: &str, message: &str| PromptNote {
            files: Vec::new(),
            range: 0..3,
            title: title.into(),
            message: message.into(),
            severity: NoteSeverity::Warning,
            action: None,
            secondary_action: None,
            choices: Vec::new(),
        };
        v.analysis.notes = vec![note("Verbo vago", "Nomina il file."), note("Enfasi", "Scrivi piano.")];
        let r = Rect::new(10.0, 10.0, 40.0, 18.0);
        v.note_tips = vec![(0, r), (1, r)];
        let (at, text) = v.tooltip_at(20.0, 15.0).expect("motivo della nota");
        assert_eq!((at.x, text.as_str()), (10.0, "Verbo vago\nNomina il file.\n\nEnfasi\nScrivi piano."));
        assert!(v.tooltip_at(200.0, 15.0).is_none());
        // La parola sottolineata non ha tooltip: apre la scheda.
        v.note_words = std::mem::take(&mut v.note_tips);
        assert!(v.tooltip_at(20.0, 15.0).is_none());
    }

    #[test]
    fn file_header_marks_unsaved_and_conflict() {
        let mut tag = FileTag { name: "a.prompt.md".into(), dirty: false, conflict: false };
        assert!(tag.header().ends_with("a.prompt.md"));
        tag.dirty = true;
        assert!(tag.header().ends_with("a.prompt.md ●"));
        tag.conflict = true;
        assert!(tag.header().contains("a.prompt.md ● · "));
    }

    #[test]
    fn set_file_reports_changes() {
        let mut v = PromptView::new();
        let tag = FileTag { name: "a.prompt.md".into(), dirty: true, conflict: false };
        assert!(v.set_file(Some(tag.clone())));
        assert!(!v.set_file(Some(tag)));
        assert!(v.set_file(None));
    }

    #[test]
    fn transform_row_count_and_undo() {
        assert_eq!(row_count(2, 1), 3);
    }

    #[test]
    fn checklist_counts_only_unchecked_lint_notes() {
        let a = PromptAnalysis {
            checks: vec![NoteCheck::Unchecked, NoteCheck::Checked, NoteCheck::None, NoteCheck::Unchecked],
            ..Default::default()
        };
        assert!(a.has_checks());
        assert_eq!(a.remaining_checks(), 2);
        assert_eq!(a.checked_checks(), 1);
        assert_eq!(a.note_check(1), NoteCheck::Checked);
        assert!(a.note_check(1).is_checked());
        assert_eq!(a.note_check(2), NoteCheck::None);
        assert_eq!(a.note_check(99), NoteCheck::None);
        let empty = PromptAnalysis::default();
        assert!(!empty.has_checks());
        assert_eq!(empty.remaining_checks(), 0);
        assert_eq!(empty.checked_checks(), 0);
    }

    #[test]
    fn checklist_checkbox_and_insert_return_actions() {
        let mut pv = PromptView::new();
        pv.hits.push((Hit::NoteCheck(2), Rect::new(0.0, 0.0, 20.0, 20.0)));
        pv.hits.push((Hit::InsertChecklist, Rect::new(30.0, 0.0, 100.0, 20.0)));
        assert_eq!(pv.click(5.0, 5.0), PromptClick::Handled(vec![PromptOut::ToggleNoteCheck(2)]));
        assert_eq!(pv.click(35.0, 5.0), PromptClick::Handled(vec![PromptOut::InsertChecklist]));
        assert!(pv.tooltip_at(5.0, 5.0).is_some());
    }

    /// Larghezze finte dei pulsanti dell'intestazione: «Dividi in passi» è il più largo.
    fn header_action_width(a: HeaderAction) -> f32 {
        match a {
            HeaderAction::SplitSteps => 110.0,
            HeaderAction::Stats => 90.0,
            HeaderAction::Library => 70.0,
        }
    }

    fn header_layout_at(width: f32) -> HeaderActionLayout {
        header_actions_layout(Rect::new(0.0, 0.0, width, TOP_H), 31.0, 60.0, 28.0, header_action_width)
    }

    /// Rettangoli che il disegno registrerebbe per l'intestazione, senza un `Draw`.
    fn install_header_hits(v: &mut PromptView, layout: &HeaderActionLayout) {
        for (action, r) in &layout.buttons {
            let hit = match action {
                HeaderAction::SplitSteps => Hit::SplitSteps,
                HeaderAction::Library => Hit::Library(LibHit::Toggle),
                HeaderAction::Stats => Hit::Stats(StatsHit::Toggle),
            };
            v.hits.push((hit, *r));
        }
        if let Some(r) = layout.menu {
            v.hits.push((Hit::HeaderMenu, r));
        }
        v.header_hidden = layout.hidden.clone();
    }

    fn center(r: Rect) -> (f32, f32) {
        (r.x + r.w / 2.0, r.y + r.h / 2.0)
    }

    #[test]
    fn wide_header_shows_all_actions_without_menu() {
        let layout = header_layout_at(460.0);
        assert!(layout.menu.is_none());
        assert!(layout.hidden.is_empty());
        let order: Vec<HeaderAction> = layout.buttons.iter().map(|(a, _)| *a).collect();
        assert_eq!(order, HeaderAction::VISUAL.to_vec());
        // I pulsanti non si sovrappongono e stanno prima del peso.
        let xs: Vec<Rect> = layout.buttons.iter().map(|(_, r)| *r).collect();
        assert!(xs.windows(2).all(|w| w[0].x + w[0].w <= w[1].x));
        let weight_x = layout.weight_x.expect("peso visibile");
        assert!(xs.last().unwrap().x + xs.last().unwrap().w < weight_x);
        let mut v = PromptView::new();
        install_header_hits(&mut v, &layout);
        let split = xs[0];
        assert_eq!(v.click(center(split).0, center(split).1), PromptClick::Handled(vec![PromptOut::Microplan(MicroAction::Split)]));
    }

    #[test]
    fn normal_header_keeps_split_steps_and_puts_overflow_in_menu() {
        // Larghezza normale del pannello (es. finestra 1456 px): non ci stanno tutte le azioni.
        let layout = header_layout_at(410.0);
        let split = layout.buttons.iter().find(|(a, _)| *a == HeaderAction::SplitSteps).map(|(_, r)| *r).expect("Dividi in passi visibile");
        assert!(layout.menu.is_some());
        assert!(layout.hidden.contains(&HeaderAction::Stats));
        assert!(!layout.hidden.contains(&HeaderAction::SplitSteps));
        let mut v = PromptView::new();
        install_header_hits(&mut v, &layout);
        let (x, y) = center(split);
        assert_eq!(v.click(x, y), PromptClick::Handled(vec![PromptOut::Microplan(MicroAction::Split)]));
        let menu = layout.menu.unwrap();
        let (mx, my) = center(menu);
        let PromptClick::Handled(outs) = v.click(mx, my) else { panic!("click sul menu") };
        assert_eq!(outs, vec![PromptOut::HeaderMenu(layout.hidden.clone(), menu.x, menu.y + menu.h)]);
    }

    #[test]
    fn narrow_header_keeps_split_steps_reachable_from_menu() {
        let layout = header_layout_at(250.0);
        assert!(layout.buttons.is_empty());
        let menu = layout.menu.expect("menu «⋯» visibile");
        assert!(layout.hidden.contains(&HeaderAction::SplitSteps));
        let mut v = PromptView::new();
        install_header_hits(&mut v, &layout);
        let (x, y) = center(menu);
        let PromptClick::Handled(outs) = v.click(x, y) else { panic!("click sul menu") };
        assert_eq!(outs, vec![PromptOut::HeaderMenu(layout.hidden.clone(), menu.x, menu.y + menu.h)]);
        assert!(matches!(outs.first(), Some(PromptOut::HeaderMenu(actions, ..)) if actions.contains(&HeaderAction::SplitSteps)));
    }

    #[test]
    fn very_narrow_header_gives_up_the_weight_to_keep_the_menu() {
        // Senza cedere il peso in token il solo menu non starebbe fra titolo, peso e ingranaggio.
        let layout = header_layout_at(180.0);
        assert!(layout.weight_x.is_none());
        let menu = layout.menu.expect("menu «⋯» visibile");
        assert!(layout.hidden.contains(&HeaderAction::SplitSteps));
        let mut v = PromptView::new();
        install_header_hits(&mut v, &layout);
        let (x, y) = center(menu);
        let PromptClick::Handled(outs) = v.click(x, y) else { panic!("click sul menu") };
        assert!(matches!(outs.first(), Some(PromptOut::HeaderMenu(actions, ..)) if actions.contains(&HeaderAction::SplitSteps)));
    }

    #[test]
    fn header_actions_keep_menu_ids_and_map_to_panel_actions() {
        for a in HeaderAction::ALL {
            assert_eq!(HeaderAction::from_menu_id(a.menu_id()), Some(a));
        }
        assert_eq!(HeaderAction::from_menu_id(999), None);
        let mut v = PromptView::new();
        assert_eq!(v.header_action(HeaderAction::SplitSteps), vec![PromptOut::Microplan(MicroAction::Split)]);
        assert_eq!(v.header_action(HeaderAction::Library), vec![PromptOut::Library(LibraryOp::Open)]);
        assert_eq!(v.header_action(HeaderAction::Stats), vec![PromptOut::Stats(StatsAction::Open)]);
    }

    #[test]
    fn destination_bar_click_and_tooltip() {
        let mut pv = PromptView::new();
        pv.bar.set(Some(super::super::BarShown::Destination(vec![
            (crate::entity::prompt::destination::Field::Agent, "Claude Code".into()),
            (crate::entity::prompt::destination::Field::Model, "claude-opus-5-5".into()),
        ])));
        let bar_rect = Rect::new(0.0, 0.0, 600.0, 24.0);
        pv.hits.push((Hit::Bar, bar_rect));
        assert_eq!(pv.click(20.0, 12.0), PromptClick::Handled(vec![PromptOut::ChooseDestination(0.0, 24.0)]));
        let (tip_rect, tip) = pv.tooltip_at(20.0, 12.0).expect("tooltip della barra");
        assert_eq!(tip_rect, bar_rect);
        assert!(tip.contains("Claude Code") && tip.contains("claude-opus-5-5"), "{tip}");
    }
}
