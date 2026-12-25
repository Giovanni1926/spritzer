//! Vista della finestra del prompt (#137, #204): testo largo a sinistra (58%) e pannello a
//! schede a destra (Revisione, Dopo, Libreria) fra 330 e 520 DIP; sotto 720 DIP una colonna
//! sola con la scheda «Scrivi»; da 1200 DIP il «Dopo» si affianca come terza colonna. In cima
//! una barra da 34 DIP (destinazione, cache, file collegato, ingranaggio), in fondo la barra
//! delle azioni da 44 DIP. I dati dell'analisi arrivano dal control: qui si disegna, si
//! registrano i rettangoli dei click e si tiene lo stato di presentazione (schede, intervalli
//! incollati, scorrimento, testo del «Dopo»). La logica pura è nei moduli figli `layout`,
//! `actions`, `tabs`, `review_panel`, `keys` e `marks`, con i loro test.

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
use crate::entity::i18n::{Lang, tr};
use crate::entity::layout::{PaneId, Rect};
use crate::entity::prompt::lint::RuleId;
use crate::entity::prompt::preview::CodeSpot;
use crate::entity::prompt::review::{self, Family, Group};
use crate::entity::style::tones;
use crate::entity::text::buffer::Pos;
use crate::entity::text::syntax::Lang as SyntaxLang;
use crate::entity::theme::Theme;
use std::ops::Range;

pub(super) mod layout;
pub(super) mod template_sections;
pub(super) mod template_tip;
mod actions;
mod after_panel;
mod contrast;
mod keys;
mod links;
mod tabs;
mod marks;
mod threads;
mod review_panel;

pub use actions::{HeaderAction, TargetLook};
#[cfg(test)]
pub use marks::marked_texts;
use layout::Tab;
use review_panel::{PanelGroup, ReviewPanel};

const PAD: f32 = 12.0;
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

/// Stato di una nota rispetto a «Ignora» / «Ripristina» (#190, #208).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NoteCheck {
    /// Nota aperta (anche note senza stato esplicito, trattate come aperte).
    #[default]
    None,
    /// Nota ancora da rivedere.
    Unchecked,
    /// Nota ignorata: perde il segno, esce dal conteggio e sta in «Fatte e ignorate».
    Checked,
    /// Nota applicata (correzione o scelta): sta in «Fatte e ignorate» con «Ripristina».
    Applied,
}

impl NoteCheck {
    /// La nota è ignorata dall'utente.
    pub fn is_ignored(self) -> bool {
        matches!(self, NoteCheck::Checked)
    }

    /// La nota è stata applicata (correzione o scelta).
    pub fn is_applied(self) -> bool {
        matches!(self, NoteCheck::Applied)
    }

    /// La nota è chiusa in «Fatte e ignorate» (ignorata o applicata).
    pub fn is_done(self) -> bool {
        matches!(self, NoteCheck::Checked | NoteCheck::Applied)
    }

    /// La nota è ancora aperta.
    pub fn is_open(self) -> bool {
        !self.is_done()
    }

    /// Ogni nota ha «Ignora» (o «Ripristina»).
    pub fn is_checkable(self) -> bool {
        true
    }

    /// Alias storico di [`is_done`](Self::is_done).
    pub fn is_checked(self) -> bool {
        self.is_done()
    }
}

/// Una nota mostrata nella finestra: intervallo nel «Prima», testo e pulsante opzionale.
#[derive(Clone, Debug, PartialEq)]
pub struct PromptNote {
    pub range: Range<usize>,
    pub title: String,
    pub message: String,
    pub severity: NoteSeverity,
    /// Famiglia stabile scelta da chi produce la nota (#202): da qui gruppo e priorità.
    pub family: Family,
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

impl PromptNote {
    /// Metadati per il riordino e la presentazione delle note (`entity::prompt::review`).
    pub fn review_meta(&self) -> review::Meta {
        let severity = match self.severity {
            NoteSeverity::Info => review::Severity::Info,
            NoteSeverity::Suggestion => review::Severity::Suggestion,
            NoteSeverity::Warning => review::Severity::Warning,
        };
        review::Meta::new(self.family, severity, self.range.clone())
    }
}

/// Collegamento a un file citato: l'etichetta si mostra (e si oscura), il punto serve ad aprirlo.
#[derive(Clone, Debug, PartialEq)]
pub struct FileLink {
    pub label: String,
    pub spot: CodeSpot,
}

/// Una trasformazione applicata al «Dopo»: si può annullare e rifare, e la scheda la ricorda.
#[derive(Clone, Debug, PartialEq)]
pub struct PromptTransform {
    /// Identificativo stabile per il control (annullamento e rianalisi).
    pub id: usize,
    pub label: String,
    /// Risparmio indicato a destra (es. -87 per «log -87%»).
    pub saving_pct: Option<i32>,
    /// Annullata dall'utente: la riga resta in grigio con «Rifai».
    pub undone: bool,
    /// Posizione del blocco ridotto nel testo «Dopo» (byte): il click sulla modifica porta lì,
    /// e il blocco prende riga verticale e nome. `None` se non individuabile.
    pub block: Option<Range<usize>>,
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
    /// Coppie di frasi di `notes`: l'altro intervallo da segnare insieme a quello della nota.
    pub contrasts: Vec<ContrastRef>,
    /// Stato di «Ignora» / «Ripristina» di ogni nota di `notes`, nello stesso ordine (#190, #208).
    pub checks: Vec<NoteCheck>,
}

impl PromptAnalysis {
    /// Stato della nota `i`; una nota senza stato esplicito è aperta.
    pub fn note_check(&self, i: usize) -> NoteCheck {
        self.checks.get(i).copied().unwrap_or_default()
    }

    /// L'altra frase della nota `i`, se la nota riguarda due frasi.
    pub fn other_range(&self, i: usize) -> Option<Range<usize>> {
        let note = self.notes.get(i)?;
        self.contrasts.iter().find(|c| c.range == note.range && c.message == note.message).map(|c| c.other.clone())
    }

    /// Ogni nota ha «Ignora» (o «Ripristina»).
    pub fn has_checks(&self) -> bool {
        !self.notes.is_empty()
    }

    /// Note ancora aperte (non ignorate e non applicate).
    pub fn remaining_checks(&self) -> usize {
        (0..self.notes.len()).filter(|&i| self.note_check(i).is_open()).count()
    }

    /// Note chiuse in «Fatte e ignorate» (ignorate o applicate).
    pub fn checked_checks(&self) -> usize {
        (0..self.notes.len()).filter(|&i| self.note_check(i).is_done()).count()
    }

    /// Cose da decidere ancora aperte (gruppo «Da decidere» escluso ciò che è già chiuso).
    pub fn decide_count(&self) -> usize {
        self.notes
            .iter()
            .enumerate()
            .filter(|(i, n)| n.review_meta().group() == Group::Decide && !self.note_check(*i).is_done())
            .count()
    }

    /// Indice della prima cosa da decidere ancora aperta, nell'ordine del pannello.
    pub fn first_decide(&self) -> Option<usize> {
        self.notes
            .iter()
            .enumerate()
            .find(|(i, n)| n.review_meta().group() == Group::Decide && !self.note_check(*i).is_done())
            .map(|(i, _)| i)
    }

    /// Risparmio in percentuale dei token del «Dopo» rispetto al «Prima», arrotondato.
    pub fn saving_pct(&self) -> Option<i32> {
        let (before, after) = (self.tokens_before, self.tokens_after);
        if before == 0 || after >= before {
            return None;
        }
        let pct = (((before - after) as u128 * 100 + before as u128 / 2) / before as u128) as i32;
        (pct > 0).then_some(pct)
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

/// L'altra frase di una nota che riguarda due frasi (contrasto o ripetizione), riconosciuta da
/// intervallo e motivo: gli indici cambiano quando altre note si aggiungono davanti, e la stessa
/// frase può contrastare con più di una.
#[derive(Clone, Debug, PartialEq)]
pub struct ContrastRef {
    pub range: Range<usize>,
    pub message: String,
    /// Intervallo dell'altra frase nel «Prima».
    pub other: Range<usize>,
}

/// Azione chiesta dalla vista al control.
#[derive(Clone, Debug, PartialEq)]
pub enum PromptOut {
    /// «Invia a …»: incolla il «Dopo» nel pane di destinazione e preme Invio.
    Send,
    /// «Incolla senza inviare»: incolla il «Dopo» senza premere Invio.
    PasteWithoutSend,
    /// «Cattura»: fa scegliere una regione dello schermo e la allega come screenshot (#183).
    CaptureScreenshot,
    /// Apre il menu della destinazione, ancorato in (x, y) DIP.
    ChooseDestination(f32, f32),
    /// «Annulla» sulla trasformazione `id`: rianalizzare senza di essa.
    UndoTransform(usize),
    /// «Rifai» sulla trasformazione annullata `id`: rianalizzare con essa di nuovo.
    RedoTransform(usize),
    /// «Affianca»/«Sgancia»: ricordare in `config.toml` il «Dopo» come terza colonna.
    AfterPinned(bool),
    /// Pulsante di una nota (indice in [`PromptAnalysis::notes`]) e angolo per un menu, in DIP.
    NoteAction(usize, f32, f32),
    /// Secondo pulsante di una nota, con la parola da aggiungere al dizionario.
    SpellAdd(String),
    /// Forma proposta `.1` ([`PromptNote::choices`]) per le note ortografiche `.0` della riga:
    /// applica la scelta a tutte le occorrenze ripetute della stessa parola.
    SpellFix { notes: Vec<usize>, choice: usize },
    /// «Correggi tutte» nel titolo del gruppo «Ortografia»: prima forma a ogni parola che ne ha.
    SpellFixAll,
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
    /// Menu «⋯» della nota aperta `i`, ancorato in (x, y) DIP: «Spegni regola» e, per
    /// l'ortografia, «Aggiungi al dizionario».
    NoteMenu(usize, f32, f32),
    /// «Ignora»/«Ripristina» della nota `i` (indice in [`PromptAnalysis::notes`]).
    ToggleNoteCheck(usize),
    /// «Ripristina» di una nota applicata `i`, con l'angolo per riaprire un'eventuale scelta.
    RestoreApplied(usize, f32, f32),
    /// «Inserisci come checklist nel testo»: aggiunge al «Prima» i punti ancora aperti.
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
    /// Pannello del confronto fra destinazioni (`prompt_compare.rs`).
    Compare(CompareAction),
    /// Apre il confronto fra destinazioni (voce del menu «⋯»).
    OpenCompare,
    /// Piano a micro-prompt (`prompt_microplan.rs`, #187).
    Microplan(MicroAction),
    /// Menu «⋯» della barra delle azioni (pulsanti che non ci stanno e voci fisse) e angolo di
    /// apertura in DIP.
    HeaderMenu(Vec<HeaderAction>, f32, f32),
    /// Scheda «Statistiche» (#193).
    Stats(StatsAction),
    /// Pannello impostazioni della finestra (#191).
    Settings(SettingsOp),
}

/// File `.prompt.md` collegato alla finestra, mostrato nella barra in cima.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileTag {
    pub name: String,
    /// La finestra ha testo non ancora nel file.
    pub dirty: bool,
    /// Il file è cambiato mentre la finestra aveva modifiche.
    pub conflict: bool,
    /// È un file di istruzioni (niente template del Prompt Cleaner).
    pub instructions: bool,
}

impl FileTag {
    /// Nome del file con ● se ci sono modifiche non salvate e l'avviso di conflitto.
    pub fn bar_label(&self) -> String {
        let mark = if self.dirty { " ●" } else { "" };
        let label = format!("{}{mark}", self.name);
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
    /// Click su una sezione mancante del template (indice fra le mancanti): va compilata.
    Section(usize),
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Hit {
    Send,
    Copy,
    Capture,
    Discard,
    SaveFile,
    CloseFile,
    Destination,
    Bar,
    Status,
    AfterPin,
    Tab(Tab),
    Transform(usize),
    /// Click sulla riga (o sul nome) di una modifica: porta al suo blocco nel «Dopo».
    TransformBlock(usize),
    Note(usize),
    NoteMenu(usize),
    /// «Aggiungi al dizionario» sulla riga ortografica della nota `.0`.
    SpellAdd(usize),
    NoteCheck(usize),
    Attachment(usize),
    AttachNotes,
    Library(LibHit),
    SplitSteps,
    /// Menu «⋯» della barra delle azioni.
    ActionMenu,
    Stats(StatsHit),
    Settings,
    /// Gruppo della scheda «Revisione» (apre o chiude).
    ReviewGroup(PanelGroup),
    /// Riga di una nota chiusa: apre (o chiude) la nota.
    ReviewOpen(usize),
    /// Frase citata nella nota aperta `.0` (`.1`: quella dell'altro capo): la porta in vista.
    ContrastPhrase(usize, bool),
    /// «Mostra altri N» dei consigli.
    ReviewMore,
    /// «Usa» sul candidato `.1` della nota `.0` nella nota aperta.
    NoteChoice(usize, usize),
    /// Nome del file `.1` ([`PromptNote::files`]) della nota aperta `.0`.
    NoteFile(usize, usize),
    /// Forma proposta `.1` della nota ortografica `.0` (tutte le occorrenze della riga).
    SpellFix(usize, usize),
    /// «Correggi tutte» nel titolo del gruppo «Ortografia».
    ReviewFixAll,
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
    /// Aspetto della destinazione nel selettore accanto a «Invia».
    look: TargetLook,
    /// «Invia» con il mouse sopra nell'ultimo disegno: da lì parte la freccia.
    pub(super) send_aim: Option<Rect>,
    /// Il pulsante «Invia» è attivo (destinazione esistente).
    can_send: bool,
    /// File `.prompt.md` collegato (#176).
    file: Option<FileTag>,
    /// Scadenza della cache della destinazione (testo, scaduta), nella barra in cima.
    cache: Option<(String, bool)>,
    /// Scheda «Revisione»: nota aperta, gruppi, «Mostra altri» e scorrimento.
    pub(super) review: ReviewPanel,
    /// La scheda Revisione e a vista nell'ultimo disegno (parola e nota collegate).
    pub(super) review_visible: bool,
    /// Nota di cui portare il cursore sulla parola dopo un click sulla riga del pannello.
    text_jump: Option<(usize, bool)>,
    layout: Layout,
    hits: Vec<(Hit, Rect)>,
    /// Righe dell'elenco che spiegano una nota (indice in [`PromptAnalysis::notes`]) con un
    /// tooltip, dell'ultimo disegno.
    note_tips: Vec<(usize, Rect)>,
    /// Parole sottolineate dell'ultimo disegno, con la loro nota: aprono la scheda.
    pub(super) note_words: Vec<(usize, Rect)>,
    /// Fra le `note_words`, quelle sulla frase dell'altro capo di una nota su due frasi.
    pub(super) other_words: Vec<(usize, Rect)>,
    pub(super) card: Card,
    /// Elenco degli allegati sotto il «Prima» (#182).
    pub(super) attach: AttachView,
    /// Prompt in coda, sopra la barra delle azioni (#180).
    pub(super) queue: QueuePanel,
    /// Più destinazioni: scelta ed esito (#181).
    pub(super) multi: MultiPanel,
    /// Confronto del «Dopo» fra destinazioni (#194).
    pub(super) compare: ComparePanel,
    /// Barra della destinazione in cima (#184).
    pub(super) bar: DestinationPanel,
    /// Nota scelta con la tastiera (indice in [`PromptAnalysis::notes`]), evidenziata nell'elenco.
    note_cursor: Option<usize>,
    /// Pannello «Libreria» nella scheda omonima (#178).
    pub(super) library: LibraryView,
    /// Pannello «Piano a passi» come vista temporanea (#187).
    pub(super) microplan: MicroPlanView,
    /// Scheda «Statistiche» come vista temporanea (#193).
    pub(super) stats: StatsPanel,
    /// Pannello impostazioni della finestra (#191).
    pub(super) settings: PromptSettingsView,
    /// Corpo dell'ultimo disegno (dove si apre il pannello impostazioni).
    body: Rect,
    /// Termini della sessione di destinazione da completare nel «Prima»: termine e destinazione.
    terms: Vec<(String, String)>,
    /// Template richiamati per nome nel «Prima» (#221): aperti e apertura annullabile.
    pub(super) templates: template_tip::TemplateTip,
    /// Sezioni mancanti, domande in grigio e riga dei tasti sotto il testo (#222).
    pub(super) sections: template_sections::SectionsView,
    /// L'elenco di completamento è aperto: ha la precedenza sulle sezioni sotto il testo.
    pub(super) completion_open: bool,
    /// Scheda attiva del pannello a schede (#204). Si parte da «Scrivi»: in una colonna mostra il
    /// testo, in largo (dove il testo si vede sempre) vale «Revisione».
    tab: Tab,
    /// L'ultimo gesto è stato scrivere (o cliccare) nel «Prima» e non scegliere una scheda: se la
    /// finestra si stringe si resta sul testo.
    writing: bool,
    /// L'ultimo disegno era in una colonna sola.
    narrow: bool,
    /// Scheda lasciata per «Scrivi» quando la finestra si è stretta: torna quando si allarga.
    wide_tab: Option<Tab>,
    /// Il «Dopo» affiancato come terza colonna (scelta ricordata; vale da 1200 DIP).
    after_pinned: bool,
    /// Scheda a cui tornare chiudendo una vista temporanea.
    temp_return: Option<Tab>,
    /// Pulsanti della barra finiti nel menu «⋯» nell'ultimo disegno.
    menu_overflow: Vec<HeaderAction>,
}

impl PromptView {
    pub fn new() -> Self {
        let mut after = Editor::scratch("", SyntaxLang::Plain, true);
        after.enable_wrap();
        Self {
            analysis: PromptAnalysis::default(),
            pasted: Vec::new(),
            copies: Vec::new(),
            last_text: String::new(),
            after,
            analyzed_version: u64::MAX,
            destination: None,
            look: TargetLook::default(),
            send_aim: None,
            can_send: false,
            file: None,
            cache: None,
            review: ReviewPanel::default(),
            review_visible: false,
            text_jump: None,
            layout: Layout::default(),
            hits: Vec::new(),
            note_tips: Vec::new(),
            note_words: Vec::new(),
            other_words: Vec::new(),
            card: Card::default(),
            attach: AttachView::default(),
            queue: QueuePanel::default(),
            multi: MultiPanel::default(),
            compare: ComparePanel::default(),
            bar: DestinationPanel::default(),
            note_cursor: None,
            library: LibraryView::default(),
            microplan: MicroPlanView::default(),
            stats: StatsPanel::default(),
            settings: PromptSettingsView::default(),
            body: Rect::default(),
            terms: Vec::new(),
            templates: template_tip::TemplateTip::default(),
            sections: template_sections::SectionsView::default(),
            completion_open: false,
            tab: Tab::Scrivi,
            writing: false,
            narrow: false,
            wide_tab: None,
            after_pinned: false,
            temp_return: None,
            menu_overflow: Vec::new(),
        }
    }

    /// Testo della nota `i` nel «Prima» (la parola da aggiungere al dizionario).
    pub(super) fn note_word(&self, i: usize) -> Option<String> {
        let n = self.analysis.notes.get(i)?;
        self.last_text.get(n.range.clone()).map(str::to_string)
    }

    /// L'elenco di completamento aperto nasconde sezioni e riga dei tasti.
    pub(super) fn set_completion_open(&mut self, open: bool) {
        self.completion_open = open;
    }

    /// Template del Prompt Cleaner usati nel «Prima», per la bozza (#224).
    pub fn template_draft(&self) -> crate::entity::prompt::draft::DraftTemplates {
        self.templates.draft()
    }

    /// Ripristina i template dalla bozza letta da disco (#224).
    pub fn restore_templates(&mut self, templates: &crate::entity::prompt::draft::DraftTemplates) {
        self.templates.restore(&templates.used, templates.open);
        self.sections.clear();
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
        self.review.reset();
        self.review_visible = false;
        self.text_jump = None;
        self.hits.clear();
        self.note_words.clear();
        self.other_words.clear();
        self.note_cursor = None;
        self.card.leave();
        self.clear_templates();
        self.sync_text(text);
    }

    /// Allinea gli intervalli incollati al testo corrente (modifiche, annulla/ripeti). Se il
    /// testo viene svuotato, il prompt è nuovo e lo stato dei template si azzera.
    pub fn sync_text(&mut self, text: &str) {
        self.sync_text_inner(text, true);
    }

    fn sync_text_inner(&mut self, text: &str, clear_templates_if_emptied: bool) {
        if self.last_text != text {
            self.pasted = adjust_pasted(&self.pasted, &self.last_text, text);
            // Testo svuotato a mano: il prompt è nuovo, template aperti/usati e sezioni cadono.
            // L'apertura di un template che toglie il nome usa `sync_after_template_open`.
            if clear_templates_if_emptied && !self.last_text.is_empty() && text.is_empty() {
                self.templates.clear();
                self.sections.clear();
            }
            self.last_text = text.to_string();
            self.card.close();
        }
    }

    /// Allinea il testo appena prodotto dall'apertura di un template senza interpretarlo come
    /// testo svuotato a mano (aprire `bug` da solo nel «Prima» lascia il testo vuoto).
    pub(super) fn sync_after_template_open(&mut self, text: &str) {
        self.sync_text_inner(text, false);
    }

    /// Il prompt corrente ha usato un template (aperto o chiuso con `Esc`).
    pub fn has_used_template(&self) -> bool {
        self.templates.is_used()
    }

    /// Azzera template aperti/usati e sezioni del «Prima» (invio, «Scarta bozza», testo svuotato).
    pub fn clear_templates(&mut self) {
        self.templates.clear();
        self.sections.clear();
    }

    /// Registra un incollato `range` (in byte) sul testo corrente.
    pub fn add_pasted(&mut self, range: Range<usize>) {
        let len = self.last_text.len();
        let start = range.start.min(len);
        let end = range.end.min(len);
        if start < end {
            // La provenienza si cerca adesso: il registro tiene solo le ultime copie.
            // Un pezzo copiato da un prompt resta un prompt, non codice da citare per riga.
            let from_prompt = |o: &Origin| matches!(o, Origin::Editor { path, .. } if crate::entity::prompt::file::is_prompt_path(std::path::Path::new(path)));
            if let Some(slice) = self.last_text.get(start..end)
                && let Some(entry) = provenance::lookup(slice)
                && !from_prompt(&entry.origin)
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
    }

    /// Destinazione mostrata nella barra delle azioni: etichetta e se l'invio è possibile.
    /// True se qualcosa è cambiato (serve ridisegnare).
    pub fn set_destination(&mut self, label: Option<String>, can_send: bool) -> bool {
        let changed = self.destination != label || self.can_send != can_send;
        self.destination = label;
        self.can_send = can_send;
        changed
    }

    /// Logo, stato e piantina della destinazione; true se qualcosa è cambiato.
    pub fn set_look(&mut self, look: TargetLook) -> bool {
        let changed = self.look != look;
        self.look = look;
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

    /// «Invia» attivo: con più destinazioni basta averne scelta una.
    fn sendable(&self) -> bool {
        self.multi.chosen().map_or(self.can_send, |n| n > 0)
    }

    /// Una vista temporanea (Statistiche, Confronto, Piano a passi) è aperta.
    fn temp_open(&self) -> bool {
        self.stats.is_open() || self.compare.is_open() || self.microplan.is_open()
    }

    /// Registra la scheda da cui è partita una vista temporanea: chiudendola si torna lì.
    fn sync_temporary(&mut self) {
        if self.temp_open() {
            if self.temp_return.is_none() {
                self.temp_return = Some(self.tab);
                if self.library.has_focus() {
                    self.library.blur();
                }
            }
        } else if self.temp_return.is_some() {
            self.temp_return = None;
        }
    }

    /// Scelta dell'utente: porta alla scheda `tab`, che resta anche se la finestra si stringe.
    fn select_tab(&mut self, tab: Tab, outs: &mut Vec<PromptOut>) {
        self.writing = false;
        self.wide_tab = None;
        self.show_tab(tab, outs);
    }

    /// Il testo del «Prima» ha appena preso un tasto o un click.
    pub(super) fn mark_writing(&mut self) {
        self.writing = true;
    }

    /// La libreria è a vista: nella sua scheda, senza una vista temporanea sopra.
    fn library_visible(&self) -> bool {
        self.tab == Tab::Libreria && self.library.is_open() && !self.temp_open()
    }

    /// Passaggio fra una colonna e testo più pannello. Stringendosi mentre si scrive si va su
    /// «Scrivi», perché il testo non sparisca; riallargandosi torna la scheda di prima. Una scheda
    /// scelta dall'utente resta.
    fn fit_width(&mut self, narrow: bool) {
        if narrow == self.narrow {
            return;
        }
        self.narrow = narrow;
        if narrow {
            if self.writing && self.tab != Tab::Scrivi {
                self.wide_tab = Some(self.tab);
                self.tab = Tab::Scrivi;
            }
        } else if let Some(tab) = self.wide_tab.take() {
            self.tab = tab;
        }
        // Chiudendo una vista temporanea si torna alla scheda giusta per la larghezza di adesso.
        if self.temp_return.is_some() {
            self.temp_return = Some(self.tab);
        }
    }

    /// Porta alla scheda `tab`, chiudendo o aprendo la libreria secondo il caso.
    fn show_tab(&mut self, tab: Tab, outs: &mut Vec<PromptOut>) {
        if tab != Tab::Libreria && self.library.is_open() {
            self.library.close();
        }
        self.tab = tab;
        if tab == Tab::Libreria && !self.library.is_open()
            && let Some(out) = self.library.activate()
        {
            outs.push(out);
        }
    }

    /// Chiude le viste temporanee scoperte (es. cliccando una scheda o l'etichetta di stato).
    fn close_temporary_views(&mut self, outs: &mut Vec<PromptOut>) {
        if self.stats.is_open() {
            outs.extend(self.stats.hit(StatsHit::Close));
        }
        if self.compare.is_open() {
            outs.push(PromptOut::Compare(CompareAction::Close));
            self.compare.set(None);
        }
        if self.microplan.is_open() {
            outs.push(PromptOut::Microplan(MicroAction::Close));
            self.microplan.set(None);
        }
    }

    /// Chiude la vista temporanea e torna alla scheda di prima.
    fn leave_temporary(&mut self, outs: &mut Vec<PromptOut>) {
        let tab = self.temp_return.take().unwrap_or(self.tab);
        self.show_tab(tab, outs);
    }

    /// Scelta ricordata di affiancare il «Dopo» (da `config.toml`); true se cambiata.
    pub fn set_after_pinned(&mut self, pinned: bool) -> bool {
        let changed = self.after_pinned != pinned;
        self.after_pinned = pinned;
        changed
    }

    /// «Affianca» fissa il «Dopo» come terza colonna (la scheda sparisce); «Sgancia» lo
    /// riporta a scheda. La scelta va salvata in `config.toml` dal control.
    fn toggle_after_pinned(&mut self, outs: &mut Vec<PromptOut>) {
        if self.after_pinned {
            self.after_pinned = false;
            self.select_tab(Tab::Dopo, outs);
        } else {
            self.after_pinned = true;
            if self.tab == Tab::Dopo {
                self.select_tab(Tab::Revisione, outs);
            }
        }
        outs.push(PromptOut::AfterPinned(self.after_pinned));
    }

    /// Esegue l'azione di un pulsante della barra o del menu «⋯».
    pub(super) fn header_action(&mut self, action: HeaderAction) -> Vec<PromptOut> {
        let mut outs = Vec::new();
        match action {
            HeaderAction::SplitSteps => outs.push(PromptOut::Microplan(MicroAction::Split)),
            HeaderAction::Library => {
                self.sync_temporary();
                if self.temp_open() {
                    self.close_temporary_views(&mut outs);
                    self.temp_return = None;
                }
                self.select_tab(Tab::Libreria, &mut outs);
            }
            HeaderAction::Stats => {
                self.sync_temporary();
                outs.extend(self.stats.hit(StatsHit::Toggle));
            }
            HeaderAction::PasteWithoutSend => {
                if self.can_send && self.multi.chosen().is_none() {
                    outs.push(PromptOut::PasteWithoutSend);
                }
            }
            HeaderAction::InsertChecklist => {
                if self.analysis.remaining_checks() > 0 {
                    outs.push(PromptOut::InsertChecklist);
                }
            }
            HeaderAction::CompareDestinations => outs.push(PromptOut::OpenCompare),
            HeaderAction::Copy => {
                if !self.analysis.after.is_empty() {
                    clipboard_set(&self.analysis.after);
                }
            }
            HeaderAction::Capture => outs.push(PromptOut::CaptureScreenshot),
            HeaderAction::DiscardDraft => {
                if !self.last_text.trim().is_empty() {
                    outs.push(PromptOut::DiscardDraft);
                }
            }
            HeaderAction::SaveFile => {
                if self.file.is_some() {
                    outs.push(PromptOut::SaveFile);
                }
            }
            HeaderAction::CloseFile => {
                if self.file.is_some() {
                    outs.push(PromptOut::CloseFile);
                }
            }
        }
        outs
    }

    /// Rettangolo del click `x`, `y` (DIP): pulsanti e superfici della vista.
    pub fn click(&mut self, x: f32, y: f32) -> PromptClick {
        if self.settings.is_open() {
            return PromptClick::Handled(self.settings.click(x, y));
        }
        self.sync_temporary();
        if let Some(outs) = self.queue.click(x, y).or_else(|| self.multi.click(x, y)) {
            return PromptClick::Handled(outs);
        }
        if let Some(mut outs) = self.compare.click(x, y) {
            if outs.iter().any(|o| matches!(o, PromptOut::Compare(CompareAction::Close))) {
                self.leave_temporary(&mut outs);
            }
            return PromptClick::Handled(outs);
        }
        if let Some(mut outs) = self.microplan.click(x, y) {
            if outs.iter().any(|o| matches!(o, PromptOut::Microplan(MicroAction::Close))) {
                self.leave_temporary(&mut outs);
            }
            return PromptClick::Handled(outs);
        }
        let hit = self.hits.iter().rev().find(|(_, r)| r.contains(x, y)).map(|(h, r)| (*h, *r));
        // Un click fuori dalla libreria le toglie il fuoco; la tastiera torna al «Prima».
        let lib_visible = self.library_visible();
        if lib_visible {
            self.library.click_at(x, y);
        } else {
            self.library.blur();
        }
        self.microplan.click_at(x, y);
        if let Some((h, r)) = hit {
            let mut outs = Vec::new();
            match h {
                Hit::Send => {
                    if self.sendable() {
                        outs.push(PromptOut::Send);
                    }
                }
                Hit::Copy => {
                    if !self.analysis.after.is_empty() {
                        clipboard_set(&self.analysis.after);
                    }
                }
                Hit::Capture => outs.push(PromptOut::CaptureScreenshot),
                Hit::Destination | Hit::Bar => outs.push(PromptOut::ChooseDestination(r.x, r.y + r.h)),
                Hit::Status => self.go_first_decide(&mut outs),
                Hit::AfterPin => self.toggle_after_pinned(&mut outs),
                Hit::Tab(tab) => {
                    if self.temp_open() {
                        self.close_temporary_views(&mut outs);
                        self.temp_return = None;
                    }
                    self.select_tab(tab, &mut outs);
                }
                Hit::Transform(id) => {
                    if let Some(trn) = self.analysis.transforms.iter().find(|t| t.id == id)
                        && trn.id != FIXED_TRANSFORM
                    {
                        if trn.undone {
                            outs.push(PromptOut::RedoTransform(id));
                        } else {
                            outs.push(PromptOut::UndoTransform(id));
                        }
                    }
                }
                Hit::TransformBlock(id) => {
                    let range = self.analysis.transforms.iter().find(|t| t.id == id).and_then(|t| t.block.clone());
                    if let Some(range) = range {
                        after_panel::reveal_block(self, &range);
                    }
                }
                Hit::Note(i) => outs.push(PromptOut::NoteAction(i, r.x, r.y + r.h)),
                Hit::NoteMenu(i) => outs.push(PromptOut::NoteMenu(i, r.x, r.y + r.h)),
                Hit::SpellAdd(i) => {
                    if let Some(word) = self.note_word(i)
                        && !word.is_empty()
                    {
                        outs.push(PromptOut::SpellAdd(word));
                    }
                }
                Hit::NoteCheck(i) => {
                    if self.analysis.note_check(i).is_applied() {
                        outs.push(PromptOut::RestoreApplied(i, r.x, r.y + r.h));
                    } else {
                        outs.push(PromptOut::ToggleNoteCheck(i));
                    }
                }
                Hit::Discard => outs.push(PromptOut::DiscardDraft),
                Hit::SaveFile => outs.push(PromptOut::SaveFile),
                Hit::CloseFile => outs.push(PromptOut::CloseFile),
                Hit::Attachment(i) => outs.push(PromptOut::RemoveAttachment(i)),
                Hit::AttachNotes => outs.push(PromptOut::DismissAttachNotes),
                Hit::Library(h) => {
                    if h == LibHit::Toggle {
                        outs.extend(self.header_action(HeaderAction::Library));
                    } else {
                        if let Some(out) = self.library.hit(h) {
                            outs.push(out);
                        }
                        if !self.library.is_open() {
                            self.show_tab(Tab::Scrivi, &mut outs);
                        }
                    }
                }
                Hit::Stats(h) => {
                    if matches!(h, StatsHit::Toggle) {
                        outs.extend(self.header_action(HeaderAction::Stats));
                    } else {
                        let is_close = matches!(h, StatsHit::Close);
                        outs.extend(self.stats.hit(h));
                        if is_close {
                            self.leave_temporary(&mut outs);
                        }
                    }
                }
                Hit::SplitSteps => outs.extend(self.header_action(HeaderAction::SplitSteps)),
                Hit::ActionMenu => {
                    let entries = self.menu_entries();
                    outs.push(PromptOut::HeaderMenu(entries, r.x, r.y));
                }
                Hit::Settings => {
                    self.open_settings(self.body);
                    outs.push(PromptOut::Settings(SettingsOp::Open));
                }
                Hit::ReviewGroup(group) => self.toggle_review_group(group),
                Hit::ReviewOpen(i) => {
                    self.open_review_row(i);
                    self.text_jump = Some((self.review.open().unwrap_or(i), false));
                }
                Hit::ContrastPhrase(i, other) => self.text_jump = Some((i, other)),
                Hit::ReviewMore => self.review.show_all_advice(),
                Hit::SpellFix(i, k) => {
                    let notes = review_panel::spelling_members(&self.analysis, i, &self.last_text);
                    if !notes.is_empty() {
                        outs.push(PromptOut::SpellFix { notes, choice: k });
                    }
                }
                Hit::ReviewFixAll => outs.push(PromptOut::SpellFixAll),
                Hit::NoteChoice(i, k) => outs.push(PromptOut::NoteChoice(i, k)),
                Hit::NoteFile(i, k) => {
                    if let Some(spot) = self
                        .analysis
                        .notes
                        .get(i)
                        .and_then(|n| n.files.get(k))
                        .and_then(|f| f.as_ref())
                        .map(|l| l.spot.clone())
                    {
                        outs.push(PromptOut::OpenFile(spot));
                    }
                }
            }
            return PromptClick::Handled(outs);
        }
        if self.stats.contains(x, y) {
            return PromptClick::Handled(Vec::new());
        }
        if let Some(click) = template_sections::prompt_click(self, x, y) {
            if matches!(click, PromptClick::Section(_)) {
                self.mark_writing();
            }
            return click;
        }
        if self.layout.left_body.contains(x, y) {
            self.mark_writing();
            return PromptClick::Left;
        }
        if self.microplan.is_open() && self.microplan.contains(x, y) {
            return self.microplan.text_press(x, y).map_or_else(|| PromptClick::Handled(Vec::new()), PromptClick::After);
        }
        if lib_visible && self.library.contains(x, y) {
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
        if self.layout.right_body.w <= 0.0 || !self.layout.right_body.contains(x, y) {
            return None;
        }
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
            .or_else(|| self.sections.hover_key(x, y))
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
            let mut lines = self.bar.tooltip();
            if let Some((cache, _)) = &self.cache {
                lines.push_str(&format!("\n{cache}"));
            }
            if let Some(file) = &self.file {
                lines.push_str(&format!("\n{}", file.bar_label()));
            }
            return Some((*r, lines));
        }
        let text = match hit {
            Hit::Bar => "Scegli la destinazione dell'invio",
            Hit::Send if self.multi.chosen().is_some() => "Invia a ogni destinazione scelta il suo «Dopo»",
            Hit::Send if self.can_send && self.look.working() => "L'agente sta lavorando: il prompt parte a fine turno",
            Hit::Send if self.can_send => "Invia il testo «Dopo» al pane di destinazione",
            Hit::Send => "Nessuna destinazione",
            Hit::Copy => "Copia il testo «Dopo»",
            Hit::Capture => "Cattura una regione dello schermo",
            Hit::Discard => "Svuota il «Prima» e cancella la bozza salvata",
            Hit::Destination => "Scegli la destinazione dell'invio",
            Hit::Status if self.analysis.decide_count() > 0 => "Porta alla prima cosa da decidere",
            Hit::Status => "Tutto pronto da inviare",
            Hit::AfterPin if self.after_pinned => "Riporta il «Dopo» a scheda",
            Hit::AfterPin => "Fissa il «Dopo» come terza colonna",
            Hit::SaveFile => "Scrivi il «Prima» nel file (Ctrl+S)",
            Hit::CloseFile => "Torna alla finestra senza file",
            Hit::Transform(id) if *id == FIXED_TRANSFORM => return None,
            Hit::Transform(id)
                if self.analysis.transforms.iter().find(|t| t.id == *id).is_some_and(|t| t.undone) =>
            {
                "Rifai"
            }
            Hit::Transform(_) => "Annulla",
            Hit::TransformBlock(_) => "Porta al blocco",
            Hit::ContrastPhrase(..) => "Porta alla frase",
            Hit::Attachment(_) => "Rimuovi l'allegato",
            Hit::AttachNotes => "Chiudi le note",
            Hit::NoteCheck(i) if self.analysis.note_check(*i).is_done() => "Ripristina la nota",
            Hit::NoteCheck(_) => "Ignora la nota",
            Hit::SpellAdd(_) => "Aggiungi al dizionario",
            Hit::Library(LibHit::Toggle) => "Salva e riusa i prompt di questo workspace",
            Hit::SplitSteps => "Trasforma l'elenco numerato del «Dopo» in una sequenza di micro-prompt",
            Hit::ActionMenu => "Altre azioni del prompt",
            Hit::Stats(StatsHit::Toggle) => "Statistiche dei prompt scritti a mano",
            Hit::Settings => "Impostazioni della finestra del prompt",
            Hit::Note(_)
            | Hit::NoteMenu(_)
            | Hit::Library(_)
            | Hit::Stats(_)
            | Hit::Tab(_)
            | Hit::ReviewGroup(_)
            | Hit::ReviewOpen(_)
            | Hit::ReviewMore
            | Hit::ReviewFixAll
            | Hit::SpellFix(_, _)
            | Hit::NoteChoice(_, _)
            | Hit::NoteFile(_, _) => return None,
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
            || (self.library_visible() && self.library.wheel(x, y, delta, horizontal))
            || self.stats.wheel(x, y, delta)
        {
            return true;
        }
        if self.layout.right_body.contains(x, y) {
            self.after.wheel(x, y, delta, horizontal);
            return true;
        }
        if self.layout.list.is_some_and(|r| r.contains(x, y)) {
            let step = -(delta as f32) / 120.0 * 3.0 * review_panel::NOTE_ROW_H;
            self.review_scroll_by(step);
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
        self.sync_temporary();
        self.hits.clear();
        self.send_aim = None;
        self.note_tips.clear();
        self.note_words.clear();
        self.other_words.clear();
        self.sections.clear();
        let o = tones(t);
        let body = r;
        self.body = body;
        self.settings.set_body(body);
        d.push_clip(body.x, body.y, body.w, body.h);
        d.fill(body.x, body.y, body.w, body.h, hex(t.bg));

        let frame = layout::frame(body);
        let actions_rect = frame.actions;
        let mut content = Rect::new(body.x, body.y, body.w, frame.main.h.max(0.0));

        // Coda del pane e più destinazioni, sopra la barra delle azioni.
        let queue_h = self.queue.height(content.h);
        content.h -= queue_h;
        self.queue.draw(d, t, Rect::new(content.x, content.y + content.h, content.w, queue_h), hover);
        let multi_h = self.multi.height(content.h);
        content.h -= multi_h;
        self.multi.draw(d, t, Rect::new(content.x, content.y + content.h, content.w, multi_h), hover);

        // Barra in cima: destinazione, cache, file collegato e ingranaggio.
        let top_h = self.bar.height(content.h);
        if top_h > 0.0 {
            let bar_rect = Rect::new(content.x, content.y, content.w, top_h);
            let bar_hits = self.bar.draw(d, t, bar_rect, hover, self.cache.as_ref(), self.file.as_ref());
            if let Some(r) = bar_hits.pick {
                self.hits.push((Hit::Bar, r));
            }
            if let Some(r) = bar_hits.gear {
                self.hits.push((Hit::Settings, r));
            }
        }
        content.y += top_h;
        content.h = (content.h - top_h).max(0.0);

        let temp = self.temp_open();
        if !temp && self.tab == Tab::Libreria && !self.library.is_open() {
            self.tab = Tab::Scrivi;
        }
        self.fit_width(layout::is_narrow(content.w));
        let plan = layout::plan(content, self.tab, temp, self.after_pinned);
        self.review_visible = layout::review_visible(&plan);
        if !self.review_visible {
            self.review.set_hover_note(None);
        }
        self.hide_panel_card();

        // Fondo del pannello (chrome) e fili verticali.
        let panel_needed = plan.panel.w > 0.0 && plan.panel.h > 0.0 && !(plan.narrow && plan.active == Tab::Scrivi && !temp);
        if panel_needed {
            d.fill(plan.panel.x, plan.panel.y, plan.panel.w, plan.panel.h, hex(o.chrome));
        }
        if plan.pinned {
            if let Some(after) = plan.after {
                d.fill((after.x - 1.0).max(body.x), after.y, after.w + 1.0, after.h, hex(o.chrome));
            }
        }
        if let Some(bx) = plan.panel_border {
            d.fill(bx, plan.panel.y, 1.0, plan.panel.h, hex(o.border));
        }
        if let Some(bx) = plan.after_border
            && let Some(after) = plan.after
        {
            d.fill(bx, after.y, 1.0, after.h, hex(o.border));
        }
        if let Some(tabs_rect) = plan.tabs {
            let tab_hits = tabs::draw_tabs(self, d, t, &plan, tabs_rect, hover);
            self.hits.extend(tab_hits);
        }

        let mut left_body = Rect::default();
        let mut right_body = Rect::default();
        let mut list_rect = None;
        if let Some(col) = plan.text {
            let attach_h = self.attach.height(col.h);
            left_body = Rect::new(col.x, col.y, col.w, (col.h - attach_h).max(0.0));
            let attach_rect = Rect::new(col.x, left_body.y + left_body.h, col.w, attach_h);
            if left_body.w > 0.0 && left_body.h > 0.0 {
                let (gutter_marks, show_numbers, pasted) = marks::decor_for_editor(self, t, editor.buf.text().as_str());
                editor.set_prompt_decor(gutter_marks, show_numbers, pasted.lines, pasted.captions);
                editor.set_thread_room(threads::room(self));
                // Prima passata: i fondi stanno sotto il testo, li disegna l'editor.
                editor.set_underlays(marks::underlays(self, t, editor.buf.text().as_str()));
                let metrics = template_sections::Metrics::for_editor(d, left_body, editor, zoom);
                let ghosts = template_sections::inline_ghosts(&text, self, crate::entity::i18n::lang());
                let footer = template_sections::layout_footer(self, &text, &metrics, &|s| {
                    d.r.ui_text_width_sized(s, crate::entity::style::FONT_SMALL, false)
                });
                editor.set_prompt_extras(ghosts, footer.extra_height());
                editor.draw_area(
                    d,
                    left_body,
                    t,
                    et,
                    focused && !self.library.has_focus() && !self.microplan.has_focus(),
                    hover,
                    zoom,
                );
                template_sections::draw_footer(self, d, t, editor, &footer);
                marks::draw_marks(self, d, t, editor);
            }
            for (item, ar) in self.attach.draw(d, t, attach_rect, hover) {
                self.hits.push((item.map_or(Hit::AttachNotes, Hit::Attachment), ar));
            }
        }

        if temp {
            let panel_body = plan.body;
            if self.microplan.is_open() {
                self.microplan.draw(d, t, et, panel_body, hover, zoom);
            } else if self.stats.is_open() {
                for (hit, hr) in self.stats.draw(d, t, panel_body, hover) {
                    self.hits.push((Hit::Stats(hit), hr));
                }
            } else if self.compare.is_open() {
                self.compare.draw(d, t, panel_body, hover);
            }
        } else {
            match plan.active {
                Tab::Scrivi => {}
                Tab::Revisione => {
                    list_rect = Some(plan.body);
                    review_panel::draw(self, d, t, et, plan.body, hover);
                }
                Tab::Dopo => {
                    if !plan.pinned
                        && let Some(after_rect) = plan.after
                    {
                        right_body = after_panel::draw(
                            self,
                            d,
                            t,
                            et,
                            after_rect,
                            plan.can_pin,
                            plan.pinned,
                            hover,
                            zoom,
                        );
                    }
                }
                Tab::Libreria => {
                    for (hit, hr) in self.library.draw(d, t, et, plan.body, focused, hover, zoom) {
                        self.hits.push((Hit::Library(hit), hr));
                    }
                }
            }
        }
        // Terza colonna del «Dopo» affiancato (resta anche con una vista temporanea).
        if plan.pinned
            && let Some(after_rect) = plan.after
        {
            right_body = after_panel::draw(
                self,
                d,
                t,
                et,
                after_rect,
                plan.can_pin,
                plan.pinned,
                hover,
                zoom,
            );
        }
        self.draw_actions(d, t, actions_rect, hover);
        self.layout = Layout { left_body, right_body, list: list_rect, drop: plan.drop };
        if self.settings.is_open() {
            self.note_words.clear();
            self.other_words.clear();
            self.note_tips.clear();
            self.settings.draw(d, t, body, hover);
        } else {
            let words = self.card_words();
            self.card.open_requested(&words);
            self.card.follow(&words);
        }
        d.pop_clip();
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

// ---------- logica pura (con test) ----------

/// Righe che compongono l'elenco della scheda «Revisione»: le trasformazioni stanno nella
/// scheda «Dopo» (#207).
pub(crate) fn row_count(notes: usize) -> usize {
    notes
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

pub(crate) fn byte_line_col(starts: &[usize], text: &str, at: usize) -> (usize, usize) {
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
    use crate::entity::prompt::stats::{StatsFilter, aggregate, Period};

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
                family: Family::VerbiVaghi,
                action: Some("Applica".into()),
                secondary_action: None,
                choices: Vec::new(),
            }],
            transforms: vec![PromptTransform {
                id: 7,
                label: "log ridotto".into(),
                saving_pct: Some(-87),
                undone: false,
                block: None,
            }],
            cost: None,
            rules: Vec::new(),
            contrasts: Vec::new(),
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
            left_body: Rect::new(0.0, 34.0, 399.0, 200.0),
            right_body: Rect::new(400.0, 34.0, 400.0, 200.0),
            list: None,
            drop: Rect::new(0.0, 34.0, 399.0, 200.0),
        };
        pv.after.geo.text = pv.layout.right_body;
        pv.after.geo.gutter = 60.0;
        pv.after.geo.line_h = 20.0;
        pv.after.geo.cw = 10.0;
        pv.apply_analysis(PromptAnalysis { after: long_text(100, 200), ..Default::default() }, 1);
        let g = pv.after.geo;
        pv.after.geo.vbar = Bar::new(true, Rect::new(790.0, 34.0, 10.0, 200.0), 200.0, g.max_y, 0.0);
        pv.after.geo.hbar = Bar::new(false, Rect::new(460.0, 224.0, 330.0, 10.0), 330.0, g.max_x, 0.0);
        pv
    }

    fn long_text(lines: usize, cols: usize) -> String {
        vec!["x".repeat(cols); lines].join("\n")
    }

    #[test]
    fn after_wraps_long_lines_without_horizontal_scroll() {
        let pv = scrollable_after();
        assert!(pv.after.wraps());
        assert_eq!(pv.after.geo.max_x, 0.0);
        assert!(pv.after.geo.hbar.is_none());
        // 200 colonne su 33 per riga = 7 righe di schermo per ognuna delle 100 righe.
        assert_eq!(pv.after.geo.max_y, 700.0 * 20.0 - 200.0 + 60.0);
    }

    #[test]
    fn shift_wheel_on_after_does_not_scroll_horizontally() {
        let mut pv = scrollable_after();
        assert!(pv.wheel(500.0, 100.0, -120, true));
        assert_eq!((pv.after.scroll_x, pv.after.scroll_y), (0.0, 0.0));
        for _ in 0..20 {
            pv.wheel(500.0, 100.0, -120, true);
        }
        assert_eq!((pv.after.scroll_x, pv.after.scroll_y), (0.0, 0.0));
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
        // Nessuna barra orizzontale: il «Dopo» va a capo.
        assert!(pv.after.geo.hbar.is_none());
        assert_eq!(pv.after.geo.max_x, 0.0);
        // Barra verticale: pressione sul pollice e trascinamento fino in fondo e ritorno.
        let PromptClick::After(v) = pv.click(795.0, 36.0) else { panic!("barra verticale") };
        pv.drag(v, 795.0, 2000.0);
        assert_eq!((pv.after.scroll_x, pv.after.scroll_y), (0.0, pv.after.geo.max_y));
        pv.drag(v, 795.0, 0.0);
        assert_eq!((pv.after.scroll_x, pv.after.scroll_y), (0.0, 0.0));
        // Click sulla guida, lontano dal pollice: salta lì.
        assert!(matches!(pv.click(795.0, 150.0), PromptClick::After(_)));
        assert!(pv.after.scroll_y > 0.0);
        // Né la barra in basso né il testo del «Dopo» (sola lettura) rispondono al click.
        assert_eq!(pv.click(500.0, 222.0), PromptClick::Handled(Vec::new()));
        assert_eq!(pv.click(500.0, 100.0), PromptClick::Handled(Vec::new()));
    }

    #[test]
    fn new_analysis_keeps_after_scroll_within_limits() {
        let mut pv = scrollable_after();
        (pv.after.scroll_x, pv.after.scroll_y) = (500.0, 300.0);
        let analysis = |after: String| PromptAnalysis { after, ..Default::default() };
        pv.apply_analysis(analysis(long_text(101, 200)), 2);
        assert_eq!((pv.after.scroll_x, pv.after.scroll_y), (0.0, 300.0), "il verticale resta, l'orizzontale no");
        pv.apply_analysis(analysis(long_text(8, 40)), 3);
        assert_eq!((pv.after.scroll_x, pv.after.scroll_y), (0.0, pv.after.geo.max_y));
        assert!(pv.after.scroll_y < 300.0);
        pv.apply_analysis(analysis("corto".into()), 4);
        assert_eq!((pv.after.scroll_x, pv.after.scroll_y), (0.0, 0.0));
    }

    #[test]
    fn after_scroll_survives_new_analysis_and_affianca_toggle() {
        let mut pv = scrollable_after();
        pv.after.scroll_y = 120.0;
        pv.after.clamp_scroll();
        let before = pv.after.scroll_y;
        assert!(pv.set_after_pinned(true));
        assert_eq!(pv.after.scroll_y, before, "cambiare disposizione non perde lo scorrimento");
        let analysis = PromptAnalysis {
            after: long_text(100, 200),
            transforms: vec![PromptTransform {
                id: 1,
                label: "log".into(),
                saving_pct: Some(-87),
                undone: false,
                block: Some(0..600),
            }],
            ..Default::default()
        };
        pv.apply_analysis(analysis, 2);
        assert_eq!((pv.after.scroll_x, pv.after.scroll_y), (0.0, before), "la rianalisi conserva lo scorrimento");
    }

    #[test]
    fn click_on_buttons_returns_actions_and_left_falls_to_editor() {
        let mut pv = PromptView::new();
        pv.reset_with_text("ciao", false);
        pv.set_destination(Some("Claude".into()), true);
        pv.layout = Layout {
            left_body: Rect::new(0.0, 34.0, 399.0, 334.0),
            right_body: Rect::new(400.0, 34.0, 400.0, 334.0),
            list: None,
            drop: Rect::new(0.0, 34.0, 399.0, 334.0),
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
    fn hovering_a_list_row_explains_its_notes() {
        let mut v = PromptView::new();
        let note = |title: &str, message: &str| PromptNote {
            files: Vec::new(),
            range: 0..3,
            title: title.into(),
            message: message.into(),
            severity: NoteSeverity::Warning,
            family: Family::VerbiVaghi,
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
    fn file_tag_marks_unsaved_and_conflict_in_the_top_bar() {
        let mut tag = FileTag { name: "a.prompt.md".into(), dirty: false, conflict: false, instructions: false };
        assert!(tag.bar_label().ends_with("a.prompt.md"));
        tag.dirty = true;
        assert!(tag.bar_label().ends_with("a.prompt.md ●"));
        tag.conflict = true;
        assert!(tag.bar_label().contains("a.prompt.md ● · "));
    }

    #[test]
    fn set_file_reports_changes() {
        let mut v = PromptView::new();
        let tag = FileTag { name: "a.prompt.md".into(), dirty: true, conflict: false, instructions: false };
        assert!(v.set_file(Some(tag.clone())));
        assert!(!v.set_file(Some(tag)));
        assert!(v.set_file(None));
    }

    #[test]
    fn review_list_counts_only_notes() {
        assert_eq!(row_count(2), 2);
    }

    #[test]
    fn checklist_counts_open_and_done_notes_and_applied_are_done() {
        let a = PromptAnalysis {
            notes: vec![
                decide_note("a", 0),
                decide_note("b", 4),
                decide_note("c", 8),
                decide_note("d", 12),
            ],
            checks: vec![NoteCheck::Unchecked, NoteCheck::Checked, NoteCheck::Applied, NoteCheck::None],
            ..Default::default()
        };
        assert!(a.has_checks());
        assert_eq!(a.remaining_checks(), 2, "Unchecked e None sono aperte");
        assert_eq!(a.checked_checks(), 2, "ignorata e applicata sono chiuse");
        assert_eq!(a.note_check(1), NoteCheck::Checked);
        assert!(a.note_check(1).is_done() && a.note_check(1).is_ignored());
        assert_eq!(a.note_check(2), NoteCheck::Applied);
        assert!(a.note_check(2).is_applied() && a.note_check(2).is_done());
        assert_eq!(a.note_check(99), NoteCheck::None);
        assert!(a.note_check(99).is_open());
        let empty = PromptAnalysis::default();
        assert!(!empty.has_checks());
        assert_eq!(empty.remaining_checks(), 0);
        assert_eq!(empty.checked_checks(), 0);
    }

    #[test]
    fn checklist_checkbox_and_insert_return_actions() {
        let mut pv = PromptView::new();
        pv.analysis.notes = vec![decide_note("a", 0), decide_note("b", 4), decide_note("c", 8)];
        pv.analysis.checks = vec![NoteCheck::Unchecked, NoteCheck::Unchecked, NoteCheck::Applied];
        pv.hits.push((Hit::NoteCheck(0), Rect::new(0.0, 0.0, 20.0, 20.0)));
        assert_eq!(pv.click(5.0, 5.0), PromptClick::Handled(vec![PromptOut::ToggleNoteCheck(0)]));
        pv.hits.push((Hit::NoteCheck(2), Rect::new(0.0, 40.0, 20.0, 20.0)));
        assert_eq!(pv.click(5.0, 45.0), PromptClick::Handled(vec![PromptOut::RestoreApplied(2, 0.0, 60.0)]));
        assert_eq!(pv.header_action(HeaderAction::InsertChecklist), vec![PromptOut::InsertChecklist]);
        assert!(pv.tooltip_at(5.0, 5.0).is_some());
    }

    #[test]
    fn note_menu_hit_returns_note_menu_action() {
        let mut pv = PromptView::new();
        pv.hits.push((Hit::NoteMenu(1), Rect::new(0.0, 0.0, 28.0, 24.0)));
        assert_eq!(
            pv.click(10.0, 10.0),
            PromptClick::Handled(vec![PromptOut::NoteMenu(1, 0.0, 24.0)])
        );
    }

    fn decide_note(title: &str, start: usize) -> PromptNote {
        PromptNote {
            range: start..start + 2,
            title: title.into(),
            message: "motivo".into(),
            severity: NoteSeverity::Warning,
            family: Family::FileRiferimento,
            action: None,
            secondary_action: None,
            choices: Vec::new(),
            files: Vec::new(),
        }
    }

    #[test]
    fn decide_count_and_first_skip_checked_notes_and_saving_is_rounded() {
        let a = PromptAnalysis {
            tokens_before: 2_140,
            tokens_after: 410,
            notes: vec![
                decide_note("Scegli", 0),
                PromptNote {
                    family: Family::VerbiVaghi,
                    severity: NoteSeverity::Suggestion,
                    ..decide_note("Verbo vago", 4)
                },
                decide_note("File non salvato", 9),
            ],
            checks: vec![NoteCheck::Checked, NoteCheck::None, NoteCheck::None],
            ..Default::default()
        };
        assert_eq!(a.decide_count(), 1);
        assert_eq!(a.first_decide(), Some(2));
        assert_eq!(a.saving_pct(), Some(81));
        assert_eq!(PromptAnalysis::default().saving_pct(), None);
        assert_eq!(PromptAnalysis { tokens_before: 100, tokens_after: 100, ..Default::default() }.saving_pct(), None);
    }

    #[test]
    fn clicking_tabs_switches_view_and_opens_or_closes_the_library() {
        let mut v = PromptView::new();
        assert_eq!(v.tab, Tab::Scrivi);
        v.hits.push((Hit::Tab(Tab::Dopo), Rect::new(0.0, 0.0, 60.0, 26.0)));
        assert_eq!(v.click(10.0, 10.0), PromptClick::Handled(Vec::new()));
        assert_eq!(v.tab, Tab::Dopo);
        v.hits.push((Hit::Tab(Tab::Libreria), Rect::new(70.0, 0.0, 70.0, 26.0)));
        assert_eq!(v.click(80.0, 10.0), PromptClick::Handled(vec![PromptOut::Library(LibraryOp::Open)]));
        assert_eq!(v.tab, Tab::Libreria);
        assert!(v.library.is_open());
        v.hits.push((Hit::Tab(Tab::Revisione), Rect::new(0.0, 0.0, 60.0, 26.0)));
        assert_eq!(v.click(10.0, 10.0), PromptClick::Handled(Vec::new()));
        assert_eq!(v.tab, Tab::Revisione);
        assert!(!v.library.is_open());
    }

    /// Scheda a vista a larghezza `w`, dopo il passaggio di larghezza che fa il disegno.
    fn shown_tab(v: &mut PromptView, w: f32) -> Tab {
        v.fit_width(layout::is_narrow(w));
        layout::plan(Rect::new(0.0, 0.0, w, 600.0), v.tab, v.temp_open(), v.after_pinned).active
    }

    fn pick(v: &mut PromptView, tab: Tab) {
        v.hits = vec![(Hit::Tab(tab), Rect::new(0.0, 0.0, 60.0, 26.0))];
        assert!(matches!(v.click(10.0, 10.0), PromptClick::Handled(_)));
    }

    #[test]
    fn a_narrow_window_starts_from_write_and_a_wide_one_from_review() {
        assert_eq!(shown_tab(&mut PromptView::new(), 719.0), Tab::Scrivi);
        let mut v = PromptView::new();
        assert_eq!(shown_tab(&mut v, 720.0), Tab::Revisione);
        assert_eq!(shown_tab(&mut v, 719.0), Tab::Scrivi, "senza una scelta si vede il testo");
        assert_eq!(shown_tab(&mut v, 720.0), Tab::Revisione);
    }

    #[test]
    fn narrowing_while_writing_shows_the_text_and_widening_restores_the_tab() {
        for tab in [Tab::Revisione, Tab::Dopo, Tab::Libreria] {
            let mut v = PromptView::new();
            shown_tab(&mut v, 900.0);
            pick(&mut v, tab);
            v.mark_writing();
            assert_eq!(shown_tab(&mut v, 600.0), Tab::Scrivi, "{tab:?}");
            assert!(!v.library_visible());
            // Altri disegni alla stessa larghezza non cambiano niente.
            assert_eq!(shown_tab(&mut v, 610.0), Tab::Scrivi);
            assert_eq!(shown_tab(&mut v, 900.0), tab);
            assert_eq!(v.library_visible(), tab == Tab::Libreria);
        }
    }

    #[test]
    fn a_tab_chosen_by_the_user_stays_when_the_window_narrows() {
        let mut v = PromptView::new();
        shown_tab(&mut v, 900.0);
        v.mark_writing();
        pick(&mut v, Tab::Revisione);
        assert_eq!(shown_tab(&mut v, 600.0), Tab::Revisione);
        // In stretto la scelta vale anche dopo aver scritto, e allargando non torna quella vecchia.
        pick(&mut v, Tab::Scrivi);
        v.mark_writing();
        pick(&mut v, Tab::Dopo);
        assert_eq!(shown_tab(&mut v, 650.0), Tab::Dopo);
        assert_eq!(shown_tab(&mut v, 900.0), Tab::Dopo);
        v.mark_writing();
        assert_eq!(shown_tab(&mut v, 600.0), Tab::Scrivi);
        pick(&mut v, Tab::Revisione);
        assert_eq!(shown_tab(&mut v, 900.0), Tab::Revisione, "la scelta in stretto vince su «Dopo»");
    }

    #[test]
    fn a_click_in_the_text_counts_as_writing_and_a_temporary_view_returns_to_it() {
        let mut v = PromptView::new();
        shown_tab(&mut v, 900.0);
        pick(&mut v, Tab::Dopo);
        v.layout.left_body = Rect::new(0.0, 100.0, 300.0, 300.0);
        assert_eq!(v.click(50.0, 200.0), PromptClick::Left);
        v.temp_return = Some(Tab::Dopo);
        assert_eq!(shown_tab(&mut v, 600.0), Tab::Scrivi);
        v.leave_temporary(&mut Vec::new());
        assert_eq!(v.tab, Tab::Scrivi);
        assert_eq!(shown_tab(&mut v, 900.0), Tab::Dopo);
    }

    #[test]
    fn closing_the_library_goes_back_to_the_text_when_narrow() {
        let mut v = PromptView::new();
        shown_tab(&mut v, 600.0);
        pick(&mut v, Tab::Libreria);
        assert_eq!(shown_tab(&mut v, 600.0), Tab::Libreria);
        v.hits = vec![(Hit::Library(LibHit::Close), Rect::new(0.0, 0.0, 20.0, 20.0))];
        v.click(5.0, 5.0);
        assert_eq!(shown_tab(&mut v, 600.0), Tab::Scrivi);
        assert_eq!(shown_tab(&mut v, 900.0), Tab::Revisione);
    }

    #[test]
    fn temporary_views_return_to_the_previous_tab() {
        let mut v = PromptView::new();
        v.tab = Tab::Dopo;
        let shown = crate::boundary::ui::explorer::prompt_stats::StatsShown {
            stats: aggregate(&[], &StatsFilter::default(), 0),
            period: Period::All,
            agent: None,
            agents: Vec::new(),
            has_history: false,
        };
        assert!(v.stats.set(Some(shown)));
        v.sync_temporary();
        assert_eq!(v.temp_return, Some(Tab::Dopo));
        v.hits.push((Hit::Stats(StatsHit::Close), Rect::new(0.0, 0.0, 20.0, 20.0)));
        assert_eq!(v.click(5.0, 5.0), PromptClick::Handled(vec![PromptOut::Stats(StatsAction::Close)]));
        assert_eq!(v.tab, Tab::Dopo);
        assert!(v.temp_return.is_none());
        // Anche chiudendo da una scheda diversa (es. Libreria) si torna lì.
        v.tab = Tab::Libreria;
        v.select_tab(Tab::Dopo, &mut Vec::new());
        v.temp_return = Some(Tab::Libreria);
        let mut outs = Vec::new();
        v.leave_temporary(&mut outs);
        assert_eq!(v.tab, Tab::Libreria);
        assert_eq!(outs, vec![PromptOut::Library(LibraryOp::Open)]);
    }

    #[test]
    fn clicking_a_tab_while_a_temporary_view_is_open_closes_it() {
        let mut v = PromptView::new();
        v.tab = Tab::Dopo;
        let shown = crate::boundary::ui::explorer::prompt_stats::StatsShown {
            stats: aggregate(&[], &StatsFilter::default(), 0),
            period: Period::All,
            agent: None,
            agents: Vec::new(),
            has_history: false,
        };
        v.stats.set(Some(shown));
        v.sync_temporary();
        v.hits.push((Hit::Tab(Tab::Revisione), Rect::new(0.0, 0.0, 60.0, 26.0)));
        let PromptClick::Handled(outs) = v.click(10.0, 10.0) else { panic!("click") };
        assert!(outs.iter().any(|o| matches!(o, PromptOut::Stats(StatsAction::Close))));
        assert_eq!(v.tab, Tab::Revisione);
        assert!(!v.stats.is_open());
    }

    #[test]
    fn affianca_pins_after_and_sgancia_returns_it_to_a_tab() {
        let mut v = PromptView::new();
        v.tab = Tab::Dopo;
        v.hits.push((Hit::AfterPin, Rect::new(0.0, 0.0, 60.0, 24.0)));
        assert_eq!(v.click(10.0, 10.0), PromptClick::Handled(vec![PromptOut::AfterPinned(true)]));
        assert!(v.after_pinned);
        assert_eq!(v.tab, Tab::Revisione);
        v.hits.push((Hit::AfterPin, Rect::new(0.0, 0.0, 60.0, 24.0)));
        assert_eq!(v.click(10.0, 10.0), PromptClick::Handled(vec![PromptOut::AfterPinned(false)]));
        assert!(!v.after_pinned);
        assert_eq!(v.tab, Tab::Dopo);
        // La scelta ricordata arriva da config.toml e non sposta la scheda a vista.
        assert!(v.set_after_pinned(true));
        assert!(v.after_pinned);
        assert!(!v.set_after_pinned(true));
    }

    #[test]
    fn clicking_a_transform_undoes_redoes_and_secrets_do_nothing() {
        let mut v = PromptView::new();
        let trn = |id: usize, undone: bool| PromptTransform {
            id,
            label: "log".into(),
            saving_pct: Some(-87),
            undone,
            block: None,
        };
        v.analysis.transforms = vec![trn(1, false), trn(2, true), trn(FIXED_TRANSFORM, false)];
        v.hits.push((Hit::Transform(1), Rect::new(0.0, 0.0, 60.0, 24.0)));
        assert_eq!(v.click(10.0, 10.0), PromptClick::Handled(vec![PromptOut::UndoTransform(1)]));
        v.hits.push((Hit::Transform(2), Rect::new(0.0, 0.0, 60.0, 24.0)));
        assert_eq!(v.click(10.0, 10.0), PromptClick::Handled(vec![PromptOut::RedoTransform(2)]));
        v.hits.push((Hit::Transform(FIXED_TRANSFORM), Rect::new(0.0, 0.0, 60.0, 24.0)));
        assert_eq!(v.click(10.0, 10.0), PromptClick::Handled(Vec::new()));
        assert!(v.tooltip_at(10.0, 10.0).is_none(), "i segreti non hanno pulsante né suggerimento");
    }

    #[test]
    fn clicking_a_transform_block_follows_the_block_after_a_new_analysis() {
        let mut v = PromptView::new();
        let long = long_text(100, 20);
        let line_20 = long.match_indices('\n').nth(19).map_or(long.len(), |(i, _)| i + 1);
        let line_70 = long.match_indices('\n').nth(69).map_or(long.len(), |(i, _)| i + 1);
        v.layout = Layout {
            left_body: Rect::new(0.0, 34.0, 399.0, 200.0),
            right_body: Rect::new(400.0, 34.0, 400.0, 200.0),
            list: None,
            drop: Rect::new(0.0, 34.0, 399.0, 200.0),
        };
        v.after.geo.text = v.layout.right_body;
        v.after.geo.gutter = 60.0;
        v.after.geo.line_h = 20.0;
        v.after.geo.cw = 10.0;
        let analysis = |start: usize| PromptAnalysis {
            after: long.clone(),
            transforms: vec![PromptTransform {
                id: 7,
                label: "log".into(),
                saving_pct: Some(-87),
                undone: false,
                block: Some(start..long.len()),
            }],
            ..Default::default()
        };
        v.apply_analysis(analysis(line_20), 1);
        v.hits.push((Hit::TransformBlock(7), Rect::new(400.0, 40.0, 200.0, 24.0)));
        assert_eq!(v.click(420.0, 50.0), PromptClick::Handled(Vec::new()));
        let first = v.after.scroll_y;
        assert!(first > 0.0, "prima posizione del blocco");
        v.apply_analysis(analysis(line_70), 2);
        v.hits.push((Hit::TransformBlock(7), Rect::new(400.0, 40.0, 200.0, 24.0)));
        assert_eq!(v.click(420.0, 50.0), PromptClick::Handled(Vec::new()));
        assert!(v.after.scroll_y > first, "la nuova analisi sposta il blocco e il click lo segue");
    }

    #[test]
    fn status_pill_takes_to_the_first_thing_to_decide() {
        let mut v = PromptView::new();
        v.tab = Tab::Dopo;
        v.analysis.notes = vec![decide_note("Scegli", 0), decide_note("File non salvato", 8)];
        assert_eq!(v.analysis.decide_count(), 2);
        assert_eq!(v.status_label(), "2 da decidere");
        v.hits.push((Hit::Status, Rect::new(0.0, 0.0, 80.0, 24.0)));
        assert_eq!(v.click(10.0, 10.0), PromptClick::Handled(Vec::new()));
        assert_eq!(v.tab, Tab::Revisione);
        assert_eq!(v.note_cursor, Some(0));
        let tooltip = v.tooltip_at(10.0, 10.0).expect("tooltip").1;
        assert!(tooltip.contains("prima cosa da decidere"), "{tooltip}");
        v.analysis.notes.clear();
        assert_eq!(v.status_label(), "Pronto");
    }

    #[test]
    fn more_menu_offers_overflow_buttons_and_the_fixed_actions() {
        let mut v = PromptView::new();
        v.menu_overflow = vec![HeaderAction::SplitSteps, HeaderAction::DiscardDraft];
        v.hits.push((Hit::ActionMenu, Rect::new(100.0, 500.0, 28.0, 28.0)));
        let PromptClick::Handled(outs) = v.click(110.0, 510.0) else { panic!("click") };
        let PromptOut::HeaderMenu(entries, x, y) = &outs[0] else { panic!("menu") };
        assert_eq!((*x, *y), (100.0, 500.0));
        assert_eq!(entries[0], HeaderAction::SplitSteps);
        assert!(entries.contains(&HeaderAction::DiscardDraft));
        for fixed in HeaderAction::FIXED_MENU {
            assert!(entries.contains(&fixed), "manca {fixed:?}");
        }
        assert_eq!(v.menu_entries(), entries.to_vec());
    }

    #[test]
    fn menu_ids_and_actions_map_to_the_expected_outputs() {
        for a in HeaderAction::ALL {
            assert_eq!(HeaderAction::from_menu_id(a.menu_id()), Some(a));
        }
        assert_eq!(HeaderAction::from_menu_id(999), None);
        let mut v = PromptView::new();
        assert_eq!(v.header_action(HeaderAction::SplitSteps), vec![PromptOut::Microplan(MicroAction::Split)]);
        assert_eq!(v.header_action(HeaderAction::Library), vec![PromptOut::Library(LibraryOp::Open)]);
        assert_eq!(v.tab, Tab::Libreria);
        assert_eq!(v.header_action(HeaderAction::Stats), vec![PromptOut::Stats(StatsAction::Open)]);
        v.set_destination(Some("Claude".into()), true);
        assert_eq!(v.header_action(HeaderAction::PasteWithoutSend), vec![PromptOut::PasteWithoutSend]);
        assert_eq!(v.header_action(HeaderAction::CompareDestinations), vec![PromptOut::OpenCompare]);
        v.reset_with_text("ciao", false);
        assert_eq!(v.header_action(HeaderAction::DiscardDraft), vec![PromptOut::DiscardDraft]);
        v.set_file(Some(FileTag { name: "a.prompt.md".into(), dirty: true, conflict: false, instructions: false }));
        assert_eq!(v.header_action(HeaderAction::SaveFile), vec![PromptOut::SaveFile]);
        assert_eq!(v.header_action(HeaderAction::CloseFile), vec![PromptOut::CloseFile]);
        v.analysis.notes = vec![decide_note("a", 0)];
        v.analysis.checks = vec![NoteCheck::Unchecked];
        assert_eq!(v.header_action(HeaderAction::InsertChecklist), vec![PromptOut::InsertChecklist]);
        // Tutte ignorate: la voce non fa niente.
        v.analysis.checks = vec![NoteCheck::Checked];
        assert_eq!(v.header_action(HeaderAction::InsertChecklist), Vec::<PromptOut>::new());
    }

    #[test]
    fn header_actions_without_state_do_nothing() {
        let mut v = PromptView::new();
        assert_eq!(v.header_action(HeaderAction::PasteWithoutSend), Vec::<PromptOut>::new());
        assert_eq!(v.header_action(HeaderAction::DiscardDraft), Vec::<PromptOut>::new());
        assert_eq!(v.header_action(HeaderAction::InsertChecklist), Vec::<PromptOut>::new());
        assert_eq!(v.header_action(HeaderAction::Copy), Vec::<PromptOut>::new());
    }

    #[test]
    fn capture_button_asks_for_a_screen_region() {
        let mut v = PromptView::new();
        assert_eq!(v.header_action(HeaderAction::Capture), vec![PromptOut::CaptureScreenshot]);
        v.hits = vec![(Hit::Capture, Rect::new(0.0, 0.0, 20.0, 20.0))];
        assert_eq!(v.click(5.0, 5.0), PromptClick::Handled(vec![PromptOut::CaptureScreenshot]));
    }

    #[test]
    fn destination_bar_click_and_tooltip() {
        let mut pv = PromptView::new();
        pv.bar.set(Some(super::super::BarShown::Destination(vec![
            (crate::entity::prompt::destination::Field::Agent, "Claude Code".into()),
            (crate::entity::prompt::destination::Field::Model, "claude-opus-5-5".into()),
        ])));
        pv.set_cache(Some(("cache: scade fra 20 min".into(), false)));
        pv.set_file(Some(FileTag { name: "a.prompt.md".into(), dirty: true, conflict: false, instructions: false }));
        let bar_rect = Rect::new(0.0, 0.0, 600.0, 34.0);
        pv.hits.push((Hit::Bar, bar_rect));
        assert_eq!(pv.click(20.0, 12.0), PromptClick::Handled(vec![PromptOut::ChooseDestination(0.0, 34.0)]));
        let (tip_rect, tip) = pv.tooltip_at(20.0, 12.0).expect("tooltip della barra");
        assert_eq!(tip_rect, bar_rect);
        assert!(tip.contains("Claude Code") && tip.contains("claude-opus-5-5"), "{tip}");
        assert!(tip.contains("cache: scade fra 20 min") && tip.contains("a.prompt.md ●"), "{tip}");
    }
}
