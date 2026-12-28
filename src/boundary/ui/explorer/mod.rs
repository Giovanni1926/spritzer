//! Colonne laterali: a **sinistra** i workspace (in alto, `control::workspace`) e sotto l'albero
//! dei file; a **destra** gli agenti (in alto) e la sezione git (in fondo); in mezzo i terminali.
//! L'editor di file o l'anteprima Markdown si apre subito a destra dell'albero (a sinistra dei
//! terminali), trascinabile.
//!
//! ```text
//! | WORKSPACE | editor / anteprima | pane… | AGENTI |
//! | albero    | (trascinabile)     |       | git    |
//! ```
//! Con il browser di debug aperto il browser sta a destra dei terminali, prima della colonna
//! agenti; l'editor resta nella sua colonna a sinistra (non si sovrappone al browser).
//! L'editor è disegnato da spritzer
//! (`editor.rs`, nessun controllo figlio): quando ha il "focus" i tasti arrivano qui da `app.rs`.
//! La sezione git (`git_section.rs`, agente G) si aggancia in fondo alla colonna destra:
//! rettangolo in [`Explorer::git_rect`], dati con [`Explorer::set_git`].
//! La sezione SESSIONI (`sessions_section.rs`) sta in fondo alla colonna dell'albero: dati con
//! [`Explorer::set_sessions`], azioni lette da `App` con [`Explorer::take_session_event`].

mod api_form;
mod diff;
mod dock;
mod editor;
mod file_load;
mod file_ops;
pub mod git_section;
mod image;
mod pdf;
mod preview;
mod prompt_attach;
mod prompt_card;
mod prompt_compare;
mod prompt_file;
mod prompt_destination;
mod prompt_multi;
mod prompt_queue;
mod prompt_library;
mod prompt_microplan;
mod prompt_stats;
mod prompt_settings;
mod prompt_view;
pub mod sessions_section;
mod sql_panel;
mod sql_complete;
mod sql_hooks;
mod sql_schema;
mod sql_sessions_view;
mod sql_table_popup;
pub mod symbol_popup;
mod search_hooks;
mod symbol_link;
mod unsaved;
pub use symbol_link::SymbolClick;
pub use prompt_attach::AttachRow;
pub use prompt_view::{ContrastRef, FileLink, FIXED_TRANSFORM, HeaderAction, LintRef, NoteCheck, NoteSeverity, PromptAnalysis, PromptNote, PromptOut, PromptTransform, TargetLook};
pub use prompt_view::FileTag as PromptFileTag;
#[cfg(test)]
pub use prompt_view::marked_texts;
pub use prompt_destination::BarShown;
pub use prompt_compare::{CompareAction, CompareColumn, CompareShown};
pub use prompt_multi::{MultiAction, MultiLine, MultiRow, MultiShown};
pub use prompt_queue::{QueueAction, QueueShown};
pub use prompt_library::LibraryOp;
pub use prompt_microplan::{MicroAction, MicroPhase, MicroShown};
pub use prompt_stats::{StatsAction, StatsShown};
pub use prompt_settings::{ProseAction, PromptSetting, SettingsOp};

use crate::entity::doc_tabs::{DocSet, TabKey, Tabs};
use crate::entity::file_tree as tree;
use crate::entity::workdoc::{DocKind, OpenDoc, ViewState};

use crate::entity::layout::Rect;
use crate::entity::style::glyph;
use crate::boundary::platform::gfx::{Draw, hex};
use crate::entity::theme::Theme;
use crate::boundary::ui::form::{EditKey, LineEdit};
use crate::boundary::ui::header::CursorKind;
use crate::boundary::ui::menu::{Menu, MenuItem};
use diff::DiffView;
use api_form::{Out as FormOut, Ui};
use editor::{Btn, Editor, KeyOut, Mode};
pub use editor::clipboard_set;
use git_section::GitView;
use sessions_section::{Hit as SessionHit, SessionsView};
use crate::boundary::system::sessions::SessionInfo;
use image::ImageViewer;
use pdf::PdfViewer;
pub use dock::FloatOp;
use std::path::{Path, PathBuf};
use crate::boundary::platform::window::{Answer, MessageKind, PromptColors, Window, mods};

use crate::boundary::ui::{es, structure};
use crate::entity::style;
use crate::entity::config::DEFAULT_EDITOR_FRAC;
const PANEL_HEADER_H: f32 = style::SECTION_H;
const ROW_H: f32 = style::ROW_H;

/// Stesso percorso, secondo le regole di Windows.
fn rules_same(a: &Path, b: &Path) -> bool {
    crate::entity::file_ops::same_path(a, b)
}

/// Altezza di una riga dell'albero alla scala corrente del testo degli explorer.
fn row_h() -> f32 {
    crate::boundary::ui::es(ROW_H)
}

/// Rientro di una riga dell'albero alla profondità `depth`.
fn tree_indent(depth: usize) -> f32 {
    depth as f32 * es(style::TREE_INDENT)
}

/// Distanza dal bordo sinistro della colonna all'inizio del nome di una riga dell'albero
/// (margine, indentazione e ▸/▾), come in `draw_tree`.
fn name_offset(depth: usize) -> f32 {
    structure::column_text_x(0.0) + tree_indent(depth)
}

/// Larghezza della colonna che mostra per intero un nome largo `text_w` alla profondità
/// `depth`: indentazione + icona + testo + margine destro (+ marcatore git).
fn row_fit_width(depth: usize, text_w: f32, git: bool) -> f32 {
    name_offset(depth) + text_w + style::COLUMN_PAD_X + if git { es(16.0) } else { 0.0 } + 2.0
}

/// Altezza dell'intestazione del pannello alla scala corrente.
fn panel_header_h() -> f32 {
    crate::boundary::ui::es(PANEL_HEADER_H)
}
const MIN_EDITOR_W: f32 = 320.0;
/// Spazio minimo lasciato ai terminali quando l'editor è aperto.
const MIN_PANES_W: f32 = 240.0;
/// Barra delle tab dei documenti in cima al pannello dell'editor: altezza, spazio fra le tab e
/// pulsante «» N» con quelle che non ci stanno.
const STRIP_H: f32 = 32.0;
const STRIP_GAP: f32 = 2.0;
const STRIP_MORE_W: f32 = 48.0;
/// Id delle voci del menu «» N» (più l'indice della tab), lontani da quelli di Modulo e SQL.
const TAB_MENU_ID: u32 = 0x7AB0_0000;
/// Id del menu delle codifiche (barra di stato dell'editor): «Riapri con codifica» + indice in
/// [`Encoding::all`](crate::entity::text::encoding::Encoding::all), «Salva con codifica» + `ENC_SAVE` + indice.
const ENC_MENU_ID: u32 = 0x7AC0_0000;
const ENC_SAVE: u32 = 0x100;
/// Id delle voci del menu della tab (tasto destro): «Apri a lato» e «Chiudi», più l'indice.
const TAB_SIDE_ID: u32 = 0x7AB1_0000;
const TAB_CLOSE_ID: u32 = 0x7AB2_0000;
/// «Stacca in una finestra» nel menu della tab, più l'indice.
const TAB_DETACH_ID: u32 = 0x7AB3_0000;
/// «Controlla in Prompt Cleaner» nel menu della tab di un file di istruzioni, più l'indice.
const TAB_CHECK_ID: u32 = 0x7AB4_0000;

/// Documento di una tab non a vista: lo stato resta intero (testo, annulla, vista, Modulo,
/// pannello SQL e risultati); dell'editor si liberano solo le cache ([`Editor::park`]).
enum Doc {
    Editor(Box<Editor>),
    Image(ImageViewer),
    Pdf(PdfViewer),
    Diff(DiffView),
}

impl Doc {
    fn key(&self) -> TabKey {
        match self {
            Doc::Editor(e) => TabKey::file(&e.path),
            Doc::Image(v) => TabKey::file(&v.path),
            Doc::Pdf(v) => TabKey::file(&v.path),
            Doc::Diff(v) => TabKey::diff(&v.path),
        }
    }

    /// File sul disco del documento (`None` per le console).
    fn file(&self) -> Option<&Path> {
        match self {
            Doc::Editor(e) => e.file(),
            Doc::Image(v) => v.file(),
            Doc::Pdf(v) => Some(&v.path),
            Doc::Diff(v) => Some(&v.path),
        }
    }

    /// Documento da ricordare per il workspace (file, vista e posizione).
    fn open_doc(&self) -> Option<OpenDoc> {
        match self {
            Doc::Editor(e) => editor_doc(e),
            Doc::Image(v) => image_doc(v),
            Doc::Pdf(v) => Some(pdf_doc(v)),
            Doc::Diff(v) => Some(diff_doc(v)),
        }
    }

    fn info(&self) -> TabInfo {
        match self {
            Doc::Editor(e) => editor_info(e),
            Doc::Image(v) => path_info(&v.path, TabIcon::Image),
            Doc::Pdf(v) => pdf_info(v),
            Doc::Diff(v) => diff_info(v),
        }
    }
}

/// Tab non a vista con il suo documento.
struct Parked {
    key: TabKey,
    doc: Doc,
}

/// Gruppo di documenti del pannello diviso (due colonne affiancate, ognuna con la sua barra di
/// tab): gli stessi campi che l'explorer ha per il gruppo attivo. Il gruppo non attivo sta in
/// [`Explorer::other`]; per agire su di esso lo si scambia con l'attivo
/// ([`Explorer::swap_groups`]) e poi si scambia di nuovo.
#[derive(Default)]
struct Group {
    editor: Option<Editor>,
    image: Option<ImageViewer>,
    pdf: Option<PdfViewer>,
    diff: Option<DiffView>,
    tabs: Tabs,
    parked: Vec<Parked>,
}

impl Group {
    /// C'è un documento a vista.
    fn shown(&self) -> bool {
        self.editor.is_some() || self.image.is_some() || self.pdf.is_some() || self.diff.is_some()
    }

    fn is_empty(&self) -> bool {
        !self.shown() && self.tabs.is_empty()
    }
}

/// Segno del tipo di documento sulla tab (`crate::boundary::ui::icons::DocGlyph`).
type TabIcon = crate::boundary::ui::icons::DocGlyph;

/// Cosa mostra una tab: titolo, modificato sì/no, caricamento in corso, segno del tipo.
struct TabInfo {
    title: String,
    modified: bool,
    loading: bool,
    icon: TabIcon,
}

fn file_name(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| p.display().to_string())
}

fn path_info(p: &Path, icon: TabIcon) -> TabInfo {
    TabInfo { title: file_name(p), modified: false, loading: false, icon }
}

fn diff_info(v: &DiffView) -> TabInfo {
    TabInfo { title: file_name(&v.path), modified: false, loading: v.is_loading(), icon: TabIcon::Diff }
}

fn pdf_info(v: &PdfViewer) -> TabInfo {
    TabInfo { title: file_name(&v.path), modified: false, loading: v.is_loading(), icon: TabIcon::Pdf }
}

fn editor_info(e: &Editor) -> TabInfo {
    let (title, icon) = match e.console {
        Some(c) if c.kind == crate::entity::console::ConsoleKind::Prompt => (c.title(), TabIcon::Cleaner),
        Some(c) => (c.title(), TabIcon::Console),
        None => {
            let icon = if e.is_prompt() {
                TabIcon::Prompt
            } else if e.is_markdown() {
                TabIcon::Markdown
            } else if e.is_http() {
                TabIcon::Http
            } else if e.sql.is_some() {
                TabIcon::Sql
            } else {
                TabIcon::Text
            };
            (file_name(&e.path), icon)
        }
    };
    TabInfo { title, modified: e.modified(), loading: e.is_loading(), icon }
}

/// Documento di un editor da ricordare (console comprese; `None` senza percorso).
fn editor_doc(e: &Editor) -> Option<OpenDoc> {
    if e.console.is_some() {
        return Some(OpenDoc { path: e.path.clone(), kind: DocKind::Console, view: e.view_state() });
    }
    if e.path.as_os_str().is_empty() {
        return None;
    }
    let kind = match e.mode {
        Mode::Edit => DocKind::Edit,
        Mode::Split => DocKind::Split,
        Mode::Preview => DocKind::Preview,
        Mode::Form => DocKind::Form,
    };
    Some(OpenDoc { path: e.path.clone(), kind, view: e.view_state() })
}

/// `None` per ciò che non è un file: non si ritrova alla riapertura.
fn image_doc(v: &ImageViewer) -> Option<OpenDoc> {
    v.file()?;
    let (scroll_x, scroll_y) = v.scroll();
    let view = ViewState { scroll_x, scroll_y, ..ViewState::default() };
    Some(OpenDoc { path: v.path.clone(), kind: DocKind::Image, view })
}

fn pdf_doc(v: &PdfViewer) -> OpenDoc {
    OpenDoc { path: v.path.clone(), kind: DocKind::Pdf, view: v.view_state() }
}

/// Chiave della memoria di lettura dei PDF per file (percorso confrontabile).
fn pdf_key(path: &Path) -> String {
    crate::entity::workspace_settings::norm_path(&path.to_string_lossy())
}

fn diff_doc(d: &DiffView) -> OpenDoc {
    OpenDoc { path: d.path.clone(), kind: DocKind::Diff, view: ViewState { scroll_y: d.scroll(), ..ViewState::default() } }
}

/// Larghezza di una tab dei documenti per il titolo (stima a passo medio, uguale per disegno e
/// click): segno del tipo, titolo e «✕».
fn tab_w(title: &str) -> f32 {
    (56.0 + title.chars().count() as f32 * 7.0).clamp(90.0, 220.0)
}

/// «✕» (o pallino «modificato») a destra della tab.
fn tab_close_rect(r: Rect) -> Rect {
    Rect::new(r.x + r.w - 24.0, r.y + 3.0, 20.0, (r.h - 6.0).max(0.0))
}

/// Punto della barra delle tab dei documenti.
#[derive(Clone, Copy, Debug, PartialEq)]
enum StripHit {
    Tab(usize),
    Close(usize),
    More(Rect),
    /// Pulsante «Stacca in una finestra» / «Riattacca» (src/boundary/ui/explorer/dock.rs).
    Dock(Rect),
    Empty,
}

/// Tab visibili nella barra (indice e rettangolo) e pulsante «» N» con il numero di quelle fuori.
struct StripLayout {
    tabs: Vec<(usize, Rect)>,
    more: Option<(Rect, usize)>,
}

/// Chiede di salvare l'editor modificato (Sì salva, No scarta). false = annullato. Le console non
/// chiedono: chi le toglie dalla vista le mette da parte.
fn confirm_editor(win: Option<Window>, theme: &'static Theme, e: &mut Editor) -> bool {
    e.commit_form();
    if !e.modified() || e.console.is_some() {
        return true;
    }
    let name = e.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let text = crate::entity::i18n::fill("«{}» è stato modificato.\n\nSalvare le modifiche?", &[&name]);
    let r = message(win, theme, &text, MessageKind::YesNoCancel);
    if r == Answer::Cancel {
        return false;
    }
    if r == Answer::Yes && let Err(err) = e.save() {
        // Errore vuoto: il motivo è già nella barra di stato dell'editor.
        if !err.is_empty() {
            message(win, theme, &err, MessageKind::Error);
        }
        return false;
    }
    true
}

/// Geometria delle colonne laterali, calcolata da `App` a ogni layout.
#[derive(Clone, Copy, Debug, Default)]
pub struct Columns {
    /// Larghezza della colonna di sinistra (workspace in alto, albero sotto): l'editor si apre
    /// subito a destra.
    pub left: f32,
    /// Larghezza dell'albero dentro la colonna sinistra (0 se la sidebar è compressa o nascosta).
    pub tree_w: f32,
    /// Larghezza della colonna di destra (agenti in alto, git in fondo); 0 se la sidebar è nascosta.
    pub right: f32,
    /// Cima e fondo delle colonne (DIP): `TAB_H` e il fondo dell'area dei terminali.
    pub top: f32,
    pub bottom: f32,
    /// Inizio verticale dell'albero (sotto la sezione workspace).
    pub tree_top: f32,
    /// Nella pagina non c'è nessun terminale: larghezza che un foglio `.sql` può prendere tutta
    /// (fino al browser di debug, se è aperto).
    pub free_w: Option<f32>,
}

/// Fotografia della finestra del prompt per l'analisi del control (#137).
pub struct PromptSnapshot {
    pub console: crate::entity::console::Console,
    pub version: u64,
    pub text: String,
    /// Posizione del cursore nel testo (byte), per la frase in corso (#210).
    pub cursor: usize,
    pub pasted: Vec<std::ops::Range<usize>>,
    /// Testi incollati copiati dentro Spritzer, con la loro origine.
    pub copies: Vec<(String, crate::control::app::copy_provenance::Origin)>,
    pub analyzed_version: u64,
    pub after: String,
    /// Il prompt corrente ha usato un template (#223).
    pub template_used: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Drag {
    None,
    /// Selezione col mouse nell'editor.
    Select,
    /// Bordo sinistro del pannello: x del click e larghezza dell'editor in quel momento.
    Resize { x0: f32, w0: f32 },
    /// Pollice di una scrollbar dell'editor: verticale?, scarto dal bordo del pollice.
    Thumb { v: bool, off: f32 },
    /// Barra di scorrimento del «Dopo» nella finestra del prompt.
    PromptAfter(editor::TextDrag),
    /// Trascinamento dentro il Modulo dell'API explorer (lo gestisce `api_form`).
    Form,
    /// Divisore o selezione nel pannello risultati SQL (lo gestisce `sql_panel`).
    Sql,
    /// Bordo sinistro dell'explorer del database (lo gestisce `sql_schema`).
    Schema,
    /// Bordo sinistro o divisore dell'analisi delle sessioni SQL (`sql_sessions_view`).
    SqlSessions,
    /// Pressione su una riga dell'albero: può diventare un trascinamento (`row_drag`).
    Row,
    /// Trascinamento del mouse nel campo della rinomina in linea (selezione).
    Rename,
    /// Selezione o pollice nell'anteprima Markdown (lo gestisce `preview`).
    Preview,
    /// Selezione nel popup della struttura di una tabella (`sql_table_popup`).
    TablePopup,
    /// Divisore fra i due gruppi del pannello diviso.
    Split,
    /// Pressione su una tab dei documenti della finestra principale: portata lontano dalla barra
    /// si stacca in una finestra (`dock.rs`, [`crate::entity::doc_tabs::tears_off`]).
    Tab,
    /// Trascinamento del cursore dello zoom dell'immagine: scarto dal centro del pollice.
    ImageZoom { off: f32 },
    /// Trascinamento della vista dell'immagine: ultimo punto del mouse.
    ImagePan { last_x: f32, last_y: f32 },
    /// Pollice di una scrollbar dell'immagine: verticale?, scarto dal bordo del pollice.
    ImageBar { vertical: bool, off: f32 },
    /// Trascinamento sulla minimappa dell'immagine: la vista segue il puntatore.
    ImageMinimap,
    /// Trascinamento del cursore dello zoom del PDF: scarto dal centro del pollice.
    PdfZoom { off: f32 },
    /// Trascinamento della vista del PDF: ultimo punto del mouse.
    PdfPan { last_x: f32, last_y: f32 },
    /// Pollice di una scrollbar del PDF: verticale?, scarto dal bordo del pollice.
    PdfBar { vertical: bool, off: f32 },
}

/// Azione della sezione SESSIONI da eseguire in `App` (aprire terminali è compito suo).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SessionEvent {
    /// Click su una sessione: riprenderla, o andare al terminale in cui gira già.
    Open(SessionInfo),
    /// Pulsante ⟳: nuova scansione.
    Refresh,
}

/// Elemento dell'albero sotto il tasto destro, per il menu contestuale.
#[derive(Clone, Debug, PartialEq)]
pub enum ContextTarget {
    /// Riga dell'albero (file o cartella).
    Row { path: PathBuf, dir: bool },
    /// Spazio vuoto dell'albero: le operazioni valgono per la radice.
    Root,
}

/// Rinomina in linea nell'albero (nome da modificare, niente popup): un campo di testo a una
/// riga completo, come quelli dei moduli ([`LineEdit`]).
struct Renaming {
    path: PathBuf,
    edit: LineEdit,
    /// Posizioni (byte, ascissa relativa) del testo misurate all'ultimo disegno.
    carets: Vec<(usize, f32)>,
    /// Ascissa della zona di testo del campo e sua larghezza visibile all'ultimo disegno.
    text_x: f32,
    view_w: f32,
    /// Click consecutivi nel campo: 1 = click, 2 = doppio click (parola), 3+ = triplo (tutto).
    click_count: u8,
}

impl Renaming {
    fn new(path: PathBuf, name: &str) -> Self {
        Renaming {
            path,
            edit: LineEdit::new(name, true),
            carets: vec![(0, 0.0)],
            text_x: 0.0,
            view_w: 0.0,
            click_count: 0,
        }
    }

    /// Posizione nel testo sotto l'ascissa `x` secondo le misure dell'ultimo disegno.
    fn caret_at(&self, x: f32) -> usize {
        caret_at_measure(&self.carets, x - (self.text_x - self.edit.scroll))
    }
}

/// Caret più vicino all'ascissa `x` (relativa all'inizio del testo) fra le posizioni misurate.
fn caret_at_measure(carets: &[(usize, f32)], x: f32) -> usize {
    if x <= 0.0 {
        return carets.first().map_or(0, |c| c.0);
    }
    let mut prev = (0usize, 0.0f32);
    for &(i, w) in carets.iter().skip(1) {
        if w >= x {
            return if x - prev.1 < w - x { prev.0 } else { i };
        }
        prev = (i, w);
    }
    carets.last().map_or(0, |c| c.0)
}

/// Creazione in linea nell'albero (riga da compilare, niente popup).
struct Create {
    /// Cartella in cui creare.
    dir: PathBuf,
    name: String,
    folder: bool,
    /// Rientro della riga (come le voci della stessa cartella).
    depth: usize,
    /// Riga dell'albero dopo la quale disegnare la riga di creazione (`None` = in cima).
    after: Option<usize>,
    /// Contenuto del file nuovo (richiesta API: estensione `.http` aggiunta se manca).
    template: Option<&'static str>,
}

/// Menu contestuale dell'albero (id: 1 nuovo file, 2 nuova cartella, 3 rinomina, 4 elimina,
/// 5/6 nuova richiesta API REST/SOAP, 7 copia, 8 taglia, 9 incolla, 10 copia come percorso).
pub fn context_menu(target: &ContextTarget) -> Menu {
    let mut items = vec![
        MenuItem::new(1, "Nuovo file…"),
        MenuItem::new(2, "Nuova cartella…"),
        MenuItem::sub("Nuova richiesta API…", vec![MenuItem::new(5, "REST"), MenuItem::new(6, "SOAP")]),
    ];
    items.push(MenuItem::separator());
    if matches!(target, ContextTarget::Row { .. }) {
        items.push(MenuItem::new(7, "Copia").shortcut("Ctrl+C"));
        items.push(MenuItem::new(8, "Taglia").shortcut("Ctrl+X"));
    }
    let paste = MenuItem::new(9, "Incolla").shortcut("Ctrl+V");
    items.push(if crate::boundary::platform::clipboard::has_files() { paste } else { paste.disabled() });
    if matches!(target, ContextTarget::Row { .. }) {
        items.push(MenuItem::new(10, "Copia come percorso"));
        if let ContextTarget::Row { path, dir: false } = target
            && crate::entity::prompt::instructions::is_instruction_path(path)
        {
            items.push(MenuItem::new(11, "Controlla in Prompt Cleaner"));
        }
        items.push(MenuItem::separator());
        items.push(MenuItem::new(3, "Rinomina…"));
        items.push(MenuItem::new(4, "Elimina"));
    }
    Menu { items }
}

pub struct Explorer {
    pub visible: bool,
    tree: tree::Tree,
    editor: Option<Editor>,
    /// Visualizzatore di un'immagine aperta dall'albero (al posto dell'editor).
    image: Option<ImageViewer>,
    /// Visualizzatore PDF a pagine, in sola lettura (al posto dell'editor).
    pdf: Option<PdfViewer>,
    /// Scorrimento e pagina ricordati per file dei PDF aperti nell'explorer (riaprendo la tab
    /// nella stessa sessione si riprende dallo stesso punto).
    pdf_memory: std::collections::HashMap<String, ViewState>,
    /// Diff di un file toccato (click sulla sezione MODIFICHE git), in sola lettura.
    diff: Option<DiffView>,
    /// Zoom del render dei file (`Ctrl+=`/`Ctrl+-`/`Ctrl+0` col pannello attivo): scala
    /// editor e anteprima; il visualizzatore lo applica alla dimensione dell'immagine.
    zoom: f32,
    /// Codifica dei file senza BOM che non sono UTF-8 valido (impostazioni dell'editor).
    default_encoding: crate::entity::text::encoding::Encoding,
    /// Codifiche ricordate per file nel workspace attivo (percorso assoluto normalizzato con
    /// `workspace_settings::norm_path` → codifica); vincono sul rilevamento all'apertura.
    file_encodings: std::collections::HashMap<String, crate::entity::text::encoding::Encoding>,
    /// Codifica scelta dall'utente per un file (`None` = coincide con quella rilevata, da
    /// dimenticare): `control` la salva nel workspace con [`Explorer::take_encoding_choice`].
    encoding_choice: Option<(PathBuf, Option<crate::entity::text::encoding::Encoding>)>,
    /// Tema corrente (per i dialoghi modali dell'explorer nei colori dell'app).
    theme: &'static Theme,
    /// Frazione dello spazio orizzontale (editor + pane) occupata dall'editor; in config.
    pub editor_frac: f32,
    /// Colonne laterali all'ultimo layout (vedi [`Columns`]).
    cols: Columns,
    client_w: f32,
    /// Finestra principale (cattura del mouse, dialoghi, caret), nota dal primo layout.
    win: Option<Window>,
    dpi: f32,
    /// La tastiera va all'editor.
    focus: bool,
    drag: Drag,
    /// Elemento sotto il mouse (per ridisegnare solo quando cambia).
    hover: Option<(f32, f32)>,
    hover_key: u32,
    git: Option<GitView>,
    /// Sezione SESSIONI in fondo alla colonna dell'albero.
    sessions: SessionsView,
    /// Azione della sezione SESSIONI in attesa che `App` la legga.
    session_event: Option<SessionEvent>,
    /// Riga di creazione in linea nell'albero (file o cartella), al posto del popup.
    creating: Option<Create>,
    /// Rinomina in linea della voce dell'albero, al posto del popup.
    renaming: Option<Renaming>,
    /// L'ultimo click è stato sull'albero: Ctrl+C/X/V, Ctrl+A ed Esc agiscono sulla selezione
    /// dell'albero (tenuta in `tree`).
    tree_focus: bool,
    /// Trascinamento di una riga dell'albero in corso.
    row_drag: Option<file_ops::RowDrag>,
    /// Voci dell'albero trascinate fuori dalla finestra (`file_ops::drop_files`).
    dragged_out: Option<Vec<PathBuf>>,
    /// L'incolla in corso viene da «Taglia»: a fine spostamento gli appunti si svuotano.
    clear_clip: bool,
    /// Cronologia delle operazioni sui file dell'albero annullabili con Ctrl+Z.
    undo_stack: Vec<crate::entity::file_ops::UndoEntry>,
    /// Operazioni annullate, rifacibili con Ctrl+Y o Ctrl+Maiusc+Z.
    redo_stack: Vec<crate::entity::file_ops::UndoEntry>,
    /// Messaggio per la barra di stato dell'App ([`Explorer::take_status`]).
    status: Option<String>,
    /// Caret di sistema creato (posiziona la finestra dell'IME e segue gli strumenti di accessibilità).
    caret: bool,
    /// Un popup o pannello dell'app copre l'editor o ha la tastiera: il caret di sistema si
    /// distrugge, così l'IME non lo usa e non compare sopra.
    caret_covered: bool,
    /// La finestra ha il focus del sistema (Alt+Tab): senza focus il caret non si crea.
    window_focus: bool,
    /// Menu chiesto dal Modulo dell'API explorer o dalla barra SQL, da aprire da `App`
    /// ([`Explorer::take_menu`]).
    menu: Option<(Menu, f32, f32)>,
    /// Sezione `[sql]` di `config.toml` (connessioni dei file `.sql`), aggiornata da `App`.
    sql_cfg: crate::entity::sql::SqlConfig,
    /// Explorer del database a destra dei file `.sql`, analisi delle sessioni e completamento dei
    /// nomi (`sql_schema.rs`, `sql_sessions_view.rs`, `sql_complete.rs`, agganci in `sql_hooks.rs`).
    schema: sql_schema::SchemaView,
    sql_sessions: sql_sessions_view::SqlSessionsView,
    complete: Option<sql_complete::Popup>,
    /// Il completamento aspetta rami del catalogo in lettura: posizione del cursore e catalogo da
    /// cui è stato calcolato (si rifà quando cambia, se il cursore è ancora lì).
    complete_wait: Option<(crate::entity::text::buffer::Pos, std::sync::Arc<crate::entity::sql_catalog::Catalog>)>,
    /// Definizione chiesta dal menu dell'explorer del database: connessione e file in cui
    /// inserirla quando arriva.
    def_wait: Option<(String, PathBuf)>,
    /// Popup della struttura di una tabella (`Ctrl+click` nell'editor SQL, `sql_table_popup.rs`)
    /// e parola sotto il mouse con `Ctrl` premuto.
    table_popup: Option<sql_table_popup::TablePopup>,
    ctrl_link: Option<sql_table_popup::CtrlLink>,
    /// Identificatore di codice sotto il mouse con `Ctrl` premuto (`symbol_link.rs`).
    sym_link: Option<symbol_link::SymbolLink>,
    /// Console momentanee messe via (non in una tab: cambio di workspace): restano in memoria
    /// finché l'app è aperta, si riprendono dal menu «Strumenti» o tornando al workspace in cui
    /// erano aperte.
    consoles: Vec<Editor>,
    /// Azioni chieste dalla vista della finestra del prompt (#137), da far eseguire ad `App`.
    prompt_out: Vec<prompt_view::PromptOut>,
    /// Il mouse si è mosso su una parola sottolineata del prompt (`prompt_card.rs`).
    prompt_card_arm: bool,
    /// Tab dei documenti del pannello: ordine e quella a vista. Il documento a vista sta in
    /// `editor`/`image`/`diff`, gli altri in `parked`.
    tabs: Tabs,
    parked: Vec<Parked>,
    /// Pannello diviso in due colonne: il gruppo non attivo (l'attivo è nei campi `editor`,
    /// `image`, `diff`, `tabs`, `parked`). `None` = una colonna sola.
    other: Option<Box<Group>>,
    /// Il gruppo attivo è la colonna destra.
    active_right: bool,
    /// Frazione della colonna sinistra nel pannello diviso.
    split_frac: f32,
    /// Si sta disegnando il gruppo non attivo (niente explorer del database accanto).
    drawing_other: bool,
    /// Numeri progressivi delle console (per tipo).
    console_numbers: crate::entity::console::Numbering,
    /// Documenti staccati in finestre a sé (`dock.rs`).
    floats: Vec<dock::Floating>,
    /// I campi del gruppo attivo sono quelli di una finestra staccata (dentro `with_floating`).
    in_float: bool,
    /// Chieste: «Stacca in una finestra» (lo esegue `App`), «Riattacca» (finita la gestione
    /// dell'evento della finestra staccata).
    detach_req: bool,
    reattach_req: bool,
    /// Tab trascinata fuori dalla barra: l'`App` la stacca in una finestra che segue il mouse.
    tear_req: bool,
    /// Finestra staccata trascinata sul pannello: zona di rilascio sotto il mouse (si disegna).
    dock_target: Option<crate::entity::doc_tabs::DropZone>,
    /// Operazioni sulle finestre staccate da far eseguire all'`App`.
    float_ops: Vec<FloatOp>,
    /// Maniglia per svegliare la UI dai caricamenti in background (prima che ci sia `win`).
    waker: crate::control::input::Waker,
    /// Caricamenti in background della finestra di testo, dei diff e delle riaperture.
    loads: file_load::Loader,
}

/// Porta il cursore dell'editor all'inizio del tratto `range` (testo in byte) e lo rende
/// visibile: il click sulla nota del pannello porta il «Prima» alla parola.
fn move_editor_to_range(e: &mut Editor, range: std::ops::Range<usize>) {
    let text = e.buf.text();
    let mut at = range.start.min(text.len());
    while at > 0 && !text.is_char_boundary(at) {
        at -= 1;
    }
    let (line, col) = prompt_view::byte_line_col(&prompt_view::line_starts(&text), &text, at);
    e.buf.move_to(crate::entity::text::buffer::Pos::new(line, col), false);
    e.ensure_visible();
}

/// Messaggio modale sulla finestra principale, nei colori del tema (`Cancel` se non c'è ancora
/// una finestra).
fn message(win: Option<Window>, t: &'static Theme, text: &str, kind: MessageKind) -> Answer {
    let Some(win) = win else { return Answer::Cancel };
    let colors = PromptColors { bg: t.mantle, fg: t.fg, muted: t.muted, field: t.surface, accent: t.accent, warn: t.warn, err: t.err };
    win.message(text, kind, colors)
}

/// Sposta l'offset in byte `at` di `old` nella versione `new` cambiata solo in un tratto fra il
/// prefisso e il suffisso comuni (per tenere fermo il cursore di una correzione meccanica).
pub(super) fn remap_offset(old: &str, new: &str, at: usize) -> usize {
    if old == new {
        return at.min(new.len());
    }
    let mut pre = old.bytes().zip(new.bytes()).take_while(|(a, b)| a == b).count();
    while pre > 0 && (!old.is_char_boundary(pre) || !new.is_char_boundary(pre)) {
        pre -= 1;
    }
    if at <= pre {
        return at.min(new.len());
    }
    let max_suf = (old.len() - pre).min(new.len() - pre);
    let mut suf = old.as_bytes()[old.len() - max_suf..]
        .iter()
        .rev()
        .zip(new.as_bytes()[new.len() - max_suf..].iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    while suf > 0 && (!old.is_char_boundary(old.len() - suf) || !new.is_char_boundary(new.len() - suf)) {
        suf -= 1;
    }
    let old_end = old.len() - suf;
    let mut out = if at >= old_end {
        (new.len() - (old.len() - at)).min(new.len())
    } else {
        pre
    };
    while out > 0 && !new.is_char_boundary(out) {
        out -= 1;
    }
    out
}

impl Explorer {
    pub fn new(visible: bool, editor_frac: f32, theme: &'static Theme) -> Self {
        Self {
            visible,
            tree: tree::Tree::default(),
            editor: None,
            image: None,
            pdf: None,
            pdf_memory: std::collections::HashMap::new(),
            diff: None,
            zoom: 1.0,
            default_encoding: crate::entity::text::encoding::Encoding::fallback_default(),
            file_encodings: std::collections::HashMap::new(),
            encoding_choice: None,
            theme,
            editor_frac: if editor_frac > 0.05 && editor_frac < 0.95 { editor_frac } else { DEFAULT_EDITOR_FRAC },
            cols: Columns::default(),
            client_w: 0.0,
            win: None,
            dpi: 96.0,
            focus: false,
            drag: Drag::None,
            hover: None,
            hover_key: 0,
            git: None,
            sessions: SessionsView::default(),
            session_event: None,
            creating: None,
            renaming: None,
            tree_focus: false,
            row_drag: None,
            dragged_out: None,
            clear_clip: false,
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            status: None,
            caret: false,
            caret_covered: false,
            window_focus: true,
            menu: None,
            sql_cfg: Default::default(),
            schema: Default::default(),
            sql_sessions: Default::default(),
            complete: None,
            complete_wait: None,
            def_wait: None,
            table_popup: None,
            ctrl_link: None,
            sym_link: None,
            consoles: Vec::new(),
            prompt_out: Vec::new(),
            prompt_card_arm: false,
            console_numbers: Default::default(),
            tabs: Tabs::default(),
            parked: Vec::new(),
            other: None,
            active_right: false,
            split_frac: 0.5,
            drawing_other: false,
            floats: Vec::new(),
            in_float: false,
            detach_req: false,
            reattach_req: false,
            tear_req: false,
            dock_target: None,
            float_ops: Vec::new(),
            waker: Default::default(),
            loads: file_load::Loader::default(),
        }
    }

    /// Maniglia di risveglio della finestra principale (impostata all'avvio, prima del ripristino
    /// dei documenti).
    pub fn set_waker(&mut self, waker: crate::control::input::Waker) {
        self.waker = waker;
    }

    /// Connessioni SQL e limiti correnti (all'avvio e dopo ogni modifica delle impostazioni).
    pub fn set_sql_config(&mut self, cfg: &crate::entity::sql::SqlConfig) {
        self.sql_cfg = cfg.clone();
    }

    /// Larghezza (DIP) del pannello dell'editor dato lo spazio libero `avail` (fra colonne);
    /// 0 se nessun file è aperto. `free_w` come in [`Columns`].
    pub fn editor_panel_w(&self, avail: f32, free_w: Option<f32>) -> f32 {
        self.editor_w(avail, free_w)
    }

    /// Senza terminali accanto, ogni documento del pannello (testo, anteprima, immagine, diff,
    /// richieste `.http`, console, fogli SQL) prende tutto lo spazio; `editor_frac` non si tocca,
    /// così col ritorno di un terminale riprende la larghezza di prima.
    fn fills(&self, free_w: Option<f32>) -> Option<f32> {
        free_w.filter(|_| self.has_docs())
    }

    fn editor_w(&self, avail: f32, free_w: Option<f32>) -> f32 {
        if !self.visible || !self.has_docs() || avail <= 0.0 {
            return 0.0;
        }
        if let Some(w) = self.fills(free_w) {
            return w.clamp(0.0, avail);
        }
        let max = (avail - MIN_PANES_W).max(MIN_EDITOR_W);
        (avail * self.editor_frac).clamp(MIN_EDITOR_W.min(avail), max)
    }

    pub fn toggle(&mut self) {
        self.visible = !self.visible;
        if self.visible {
            self.tree.refresh();
        } else {
            self.blur();
        }
    }

    /// Apre `path` nell'editor (o nel visualizzatore): per file chiesti da fuori dall'albero,
    /// come il transcript di un subagent. Il pannello va reso visibile da chi chiama.
    pub fn open_file(&mut self, path: &Path) {
        self.open(path);
        self.request_prompt_window(path);
    }

    /// Espande l'albero fino a `path` (una cartella o un file) e lo seleziona. Il pannello va
    /// reso visibile da chi chiama. Niente se `path` è fuori dalla radice dell'albero.
    pub fn select_path(&mut self, path: &Path) {
        if path.is_dir() {
            self.tree.expand_path(path);
        }
        self.reveal_in_tree(path);
    }

    pub fn editor_open(&self) -> bool {
        self.visible && self.has_docs()
    }

    /// C'è un documento a vista nel gruppo attivo o nell'altro (pannello diviso).
    fn has_docs(&self) -> bool {
        self.editor.is_some()
            || self.image.is_some()
            || self.pdf.is_some()
            || self.diff.is_some()
            || self.other.as_ref().is_some_and(|g| g.shown())
    }

    /// Zoom del render dei file (1 = 100%).
    pub fn zoom(&self) -> f32 {
        self.zoom
    }

    pub fn set_zoom(&mut self, z: f32) {
        self.zoom = z.clamp(0.5, 3.0);
    }

    /// True se il documento attivo del pannello (con la tastiera) è un'immagine: `Ctrl+=`/
    /// `Ctrl+-`/`Ctrl+0` agiscono sul suo zoom, non su editor e anteprima.
    pub fn image_active(&self) -> bool {
        self.visible && self.focus_editor() && self.image.is_some()
    }

    /// Uno scatto di zoom dell'immagine attiva (`Ctrl+=` se `bigger`, `Ctrl+-` altrimenti).
    pub fn zoom_image(&mut self, bigger: bool) -> Option<f32> {
        let v = self.image.as_mut()?;
        Some(if bigger { v.zoom_in() } else { v.zoom_out() })
    }

    /// Riadatta l'immagine attiva all'area (`Ctrl+0`).
    pub fn reset_image_zoom(&mut self) -> Option<f32> {
        self.image.as_mut().map(|v| v.zoom_reset())
    }

    /// True se il documento attivo del pannello (con la tastiera) è un PDF: `Ctrl+=`/
    /// `Ctrl+-`/`Ctrl+0` agiscono sul suo zoom, non su editor e anteprima.
    pub fn pdf_active(&self) -> bool {
        self.visible && self.focus_editor() && self.pdf.is_some()
    }

    /// Uno scatto di zoom del PDF attivo (`Ctrl+=` se `bigger`, `Ctrl+-` altrimenti).
    pub fn zoom_pdf(&mut self, bigger: bool) -> Option<f32> {
        let v = self.pdf.as_mut()?;
        Some(if bigger { v.zoom_in() } else { v.zoom_out() })
    }

    /// Riadatta il PDF attivo all'area (`Ctrl+0`).
    pub fn reset_pdf_zoom(&mut self) -> Option<f32> {
        self.pdf.as_mut().map(|v| v.zoom_reset())
    }

    fn remember_pdf_state(&mut self, path: &Path, state: ViewState) {
        self.pdf_memory.insert(pdf_key(path), state);
    }

    fn remember_current_pdf(&mut self) {
        if let Some((path, state)) = self.pdf.as_ref().map(|v| (v.path.clone(), v.view_state())) {
            self.remember_pdf_state(&path, state);
        }
    }

    pub fn default_encoding(&self) -> crate::entity::text::encoding::Encoding {
        self.default_encoding
    }

    pub fn set_default_encoding(&mut self, enc: crate::entity::text::encoding::Encoding) {
        self.default_encoding = enc;
    }

    /// Codifiche ricordate per file nel workspace attivo (chiave: `workspace_settings::norm_path`
    /// del percorso assoluto).
    pub fn set_file_encodings(&mut self, map: std::collections::HashMap<String, crate::entity::text::encoding::Encoding>) {
        self.file_encodings = map;
    }

    /// Codifica ricordata per `path`, se c'è.
    fn file_encoding(&self, path: &Path) -> Option<crate::entity::text::encoding::Encoding> {
        let key = crate::entity::workspace_settings::norm_path(&path.to_string_lossy());
        self.file_encodings.get(&key).copied()
    }

    /// Codifica scelta dall'ultimo «Riapri/Salva con codifica» riuscito: (file, codifica da
    /// ricordare; `None` = è quella rilevata in automatico, da dimenticare).
    pub fn take_encoding_choice(&mut self) -> Option<(PathBuf, Option<crate::entity::text::encoding::Encoding>)> {
        self.encoding_choice.take()
    }

    /// L'editor ha la tastiera?
    pub fn focus_editor(&self) -> bool {
        self.focus && self.editor_open()
    }

    /// Percorso del documento mostrato nel pannello (editor, anteprima, immagine, PDF o diff).
    fn document_path(&self) -> Option<PathBuf> {
        self.editor
            .as_ref()
            .and_then(|e| e.file().map(Path::to_path_buf))
            .or_else(|| self.image.as_ref().map(|v| v.path.clone()))
            .or_else(|| self.pdf.as_ref().map(|v| v.path.clone()))
            .or_else(|| self.diff.as_ref().map(|v| v.path.clone()))
    }

    /// Click fuori dal pannello (terminali, colonne, barre): la tastiera torna ai terminali.
    /// Va chiamato a ogni pressione del tasto sinistro, prima di smistarla: i click sui programmi
    /// con mouse reporting (Claude Code, Codex) non passano da [`Explorer::click`]. True se l'editor
    /// aveva la tastiera.
    pub fn release_if_outside(&mut self, x: f32, y: f32) -> bool {
        if self.visible && !self.own(x, y) && !self.grip().is_some_and(|g| g.contains(x, y)) {
            self.tree_focus = false;
        }
        if !self.focus || !self.visible || self.own(x, y) || self.grip().is_some_and(|g| g.contains(x, y)) {
            return false;
        }
        self.blur();
        true
    }

    /// Il fuoco passa a un terminale per altra via (tastiera, tab, workspace): editor e albero
    /// rilasciano la tastiera, cosi Ctrl+S / Ctrl+X vanno al terminale e non al file.
    pub fn release_keyboard(&mut self) {
        self.tree_focus = false;
        if self.focus {
            self.blur();
        }
    }

    fn blur(&mut self) {
        self.focus = false;
        self.creating = None;
        self.renaming = None;
        self.close_completion();
        if let Some(e) = self.editor.as_mut() {
            e.commit_form();
            if let Some(f) = e.find.as_mut() {
                f.active = false;
            }
        }
        if let Some(v) = self.image.as_mut() {
            v.blur();
        }
        if let Some(v) = self.pdf.as_mut() {
            v.blur();
        }
        // L'editor perde la tastiera: il caret di sistema si distrugge subito.
        self.update_caret();
    }

    /// Un menu o pannello dell'app copre l'editor o ha la tastiera: il caret di sistema
    /// dell'editor va distrutto (vedi [`Explorer::update_caret`]).
    pub fn set_caret_covered(&mut self, covered: bool) {
        self.caret_covered = covered;
    }

    // ---------- API explorer ----------

    fn ui(&self) -> Ui {
        Ui { win: self.win, theme: self.theme }
    }

    /// Esito di un evento del Modulo.
    fn form_out(&mut self, out: FormOut) {
        match out {
            FormOut::None => {}
            FormOut::Menu(m, x, y) => self.menu = Some((m, x, y)),
            FormOut::Capture => {
                self.drag = Drag::Form;
                self.capture();
            }
            FormOut::Refresh => self.tree.refresh(),
            FormOut::Open(p) => {
                self.tree.refresh();
                self.open(&p);
            }
        }
    }

    /// Menu chiesto dal Modulo (metodo, richiesta, ambiente), con l'angolo in (x, y) DIP.
    pub fn take_menu(&mut self) -> Option<(Menu, f32, f32)> {
        self.menu.take()
    }

    /// Voce scelta nel menu aperto dal Modulo (o dalla barra SQL).
    pub fn form_menu(&mut self, id: u32) {
        // Menu della tab (tasto destro): Apri a lato / Sposta nell'altro gruppo, Chiudi.
        if let Some(i) = id.checked_sub(TAB_SIDE_ID).map(|i| i as usize).filter(|i| *i < self.tabs.len()) {
            self.activate_tab(i);
            self.open_to_side();
            return;
        }
        if let Some(i) = id.checked_sub(TAB_CLOSE_ID).map(|i| i as usize).filter(|i| *i < self.tabs.len()) {
            self.close_tab_at(i);
            return;
        }
        if let Some(i) = id.checked_sub(TAB_DETACH_ID).map(|i| i as usize).filter(|i| *i < self.tabs.len()) {
            self.activate_tab(i);
            self.detach_req = true;
            return;
        }
        if let Some(i) = id.checked_sub(TAB_CHECK_ID).map(|i| i as usize).filter(|i| *i < self.tabs.len()) {
            self.activate_tab(i);
            if let Some(p) = self.shown_file().map(Path::to_path_buf) {
                self.check_instructions(p);
            }
            return;
        }
        // Menu «» N» della barra delle tab.
        if let Some(i) = id.checked_sub(TAB_MENU_ID).map(|i| i as usize).filter(|i| *i < self.tabs.len()) {
            self.activate_tab(i);
            return;
        }
        if self.schema_menu(id) || self.encoding_menu_chosen(id) {
            return;
        }
        let Some(e) = self.editor.as_mut() else { return };
        if let Some(p) = e.sql.as_deref_mut() {
            let out = p.menu_chosen(id, &self.sql_cfg);
            self.sql_out(out);
            return;
        }
        let Some((form, buf)) = e.form_parts() else { return };
        let out = form.menu_chosen(id, buf);
        self.form_out(out);
    }

    /// Risultati SQL arrivati (`Wake::Sql`).
    pub fn on_sql_results(&mut self) {
        if let Some(p) = self.editor.as_mut().and_then(|e| e.sql.as_deref_mut()) {
            p.poll();
        }
        // Anche le query lanciate da tab non a vista, dall'altro gruppo del pannello diviso (o da
        // console messe via) finiscono.
        for e in self.background_editors() {
            if let Some(p) = e.sql.as_deref_mut() {
                p.poll();
            }
        }
        self.completion_arrived();
        self.definition_arrived();
        self.table_popup_arrived();
        self.sql_sessions_arrived();
        // Completamento e struttura delle tabelle chiesti da una finestra staccata.
        self.each_floating(|s| {
            s.completion_arrived();
            s.table_popup_arrived();
        });
    }

    /// Esegue l'istruzione sotto il cursore, la selezione o (`all`) tutto il file `.sql` sulla
    /// connessione scelta. Senza connessione apre il menu per sceglierla; la password viene dalla
    /// Gestione credenziali o si chiede (e resta solo nel thread della connessione).
    fn sql_run(&mut self, all: bool) {
        use crate::boundary::system::sql as runner;
        use crate::entity::sql::{modifies_data, split, statement_at};
        let (win, theme) = (self.win, self.theme);
        let cfg = &self.sql_cfg;
        let Some(e) = self.editor.as_mut() else { return };
        let Some(p) = e.sql.as_deref_mut() else { return };
        if p.running() {
            return;
        }
        let Some(conn) = p.conn.as_deref().and_then(|n| cfg.find(n)).cloned() else {
            let (x, y) = p.menu_anchor();
            self.menu = Some((p.connection_menu(cfg), x, y));
            return;
        };
        let script = conn.engine().script();
        // Istruzioni e dove iniziano nell'editor (per portare lì gli errori).
        let (stmts, origins): (Vec<String>, Vec<sql_panel::Origin>) = if e.buf.has_sel() && !all {
            let sel = e.buf.selected_text();
            let (a, _) = e.buf.sel();
            let base = sql_panel::Origin { line: a.line, col: a.col, chars: e.buf.lines[a.line][..a.col].chars().count() };
            split(&sel, script).iter().map(|s| (s.sql(&sel).into_owned(), sql_panel::origin_in(&sel, s.range.start, base))).unzip()
        } else {
            let text = e.buf.text();
            let list = split(&text, script);
            let base = sql_panel::Origin::default();
            if all {
                list.iter().map(|s| (s.sql(&text).into_owned(), sql_panel::origin_in(&text, s.range.start, base))).unzip()
            } else {
                let c = e.buf.cursor;
                let pos: usize = e.buf.lines[..c.line].iter().map(|l| l.len() + 1).sum::<usize>() + c.col;
                statement_at(&list, pos).map(|s| (vec![s.sql(&text).into_owned()], vec![sql_panel::origin_in(&text, s.range.start, base)])).unwrap_or_default()
            }
        };
        if stmts.is_empty() {
            p.fail(crate::entity::i18n::tr("Nessuna istruzione da eseguire."));
            return;
        }
        let name = conn.name.trim().to_string();
        // Conferma per le istruzioni che modificano: connessioni in sola lettura o con un colore
        // (la «produzione»).
        let colored = sql_panel::parse_color(&conn.color).is_some();
        if (conn.read_only || colored) && cfg.confirm_writes && stmts.iter().any(|s| modifies_data(s)) {
            let text = if conn.read_only {
                crate::entity::i18n::fill("La connessione «{}» è in sola lettura.\n\nEseguire comunque istruzioni che modificano dati o schema?", &[&name])
            } else {
                crate::entity::i18n::fill("La connessione «{}» è segnata con un colore (es. produzione).\n\nEseguire istruzioni che modificano dati o schema?", &[&name])
            };
            if message(win, theme, &text, MessageKind::YesNo) != Answer::Yes {
                return;
            }
        }
        let connect = if runner::is_open(&name) {
            None
        } else {
            let ask = || {
                let w = win?;
                let colors = PromptColors { bg: theme.mantle, fg: theme.fg, muted: theme.muted, field: theme.surface, accent: theme.accent, warn: theme.warn, err: theme.err };
                let label = crate::entity::i18n::fill("Password di «{}» per la connessione «{}»", &[conn.user.trim(), &name]);
                w.prompt_secret("SQL", &label, colors)
            };
            match runner::connect_string(&conn, ask) {
                Ok(cs) => Some(cs),
                Err(runner::NoConnect::NoPassword) => return,
                Err(e) => {
                    p.fail(e.message());
                    return;
                }
            }
        };
        match runner::run(&name, connect, stmts.clone(), runner::Limits::from_config(cfg)) {
            Ok(job) => p.start(job, stmts, origins, &name),
            Err(err) => p.fail(&err),
        }
    }

    /// Commit o Rollback della transazione aperta sulla connessione del foglio SQL.
    fn sql_tx(&mut self, commit: bool) {
        use crate::boundary::system::sql as runner;
        let Some(p) = self.editor.as_mut().and_then(|e| e.sql.as_deref_mut()) else { return };
        if p.running() {
            return;
        }
        let Some(name) = p.conn.clone() else { return };
        if !runner::is_open(&name) {
            return;
        }
        let r = if commit { runner::commit(&name) } else { runner::rollback(&name) };
        match r {
            Ok(job) => p.tx_start(job, commit),
            Err(err) => p.tx_fail(&err),
        }
    }

    /// Esegue l'esito di un evento del pannello SQL (src/boundary/ui/explorer/sql_panel.rs).
    fn sql_out(&mut self, out: sql_panel::Out) {
        match out {
            sql_panel::Out::None => {}
            sql_panel::Out::Run { all } => self.sql_run(all),
            sql_panel::Out::Menu(m, mx, my) => self.menu = Some((m, mx, my)),
            sql_panel::Out::Capture => {
                self.drag = Drag::Sql;
                self.capture();
            }
            sql_panel::Out::Goto(a, b) => {
                // Errore con posizione: il testo indicato selezionato nell'editor, con il focus.
                if let Some(e) = self.editor.as_mut() {
                    e.buf.goal = None;
                    e.buf.move_to(a, false);
                    e.buf.move_to(b, true);
                    e.ensure_visible();
                    self.focus = true;
                }
            }
            sql_panel::Out::Commit => self.sql_tx(true),
            sql_panel::Out::Rollback => self.sql_tx(false),
            sql_panel::Out::Save { name, text } => {
                let Some(w) = self.win else { return };
                let dir = self.editor.as_ref().and_then(|e| e.path.parent()).map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
                if let Some(path) = w.save_file("Salva i risultati", &dir, &name)
                    && let Err(err) = std::fs::write(&path, text)
                {
                    let text = crate::entity::i18n::fill("Salvataggio di «{}» non riuscito: {}", &[&path, &err.to_string()]);
                    message(self.win, self.theme, &text, MessageKind::Error);
                }
            }
        }
    }

    /// Tasto destro sui risultati SQL: il menu dei risultati (copia, esportazioni, viste).
    pub fn sql_context_menu(&mut self, x: f32, y: f32) -> Option<(Menu, f32, f32)> {
        if !self.visible {
            return None;
        }
        let p = self.editor.as_mut()?.sql.as_deref_mut()?;
        let m = p.context_menu(x, y)?;
        self.focus = true;
        Some((m, x, y))
    }

    /// Editor che non sono quello a vista nel gruppo attivo: tab non a vista, tutto l'altro gruppo
    /// del pannello diviso e console messe via.
    fn background_editors(&mut self) -> impl Iterator<Item = &mut Editor> {
        fn ed(p: &mut Parked) -> Option<&mut Editor> {
            match &mut p.doc {
                Doc::Editor(e) => Some(&mut **e),
                _ => None,
            }
        }
        let other = self.other.as_deref_mut().into_iter().flat_map(|g| g.editor.iter_mut().chain(g.parked.iter_mut().filter_map(ed)));
        let floats = self.floats.iter_mut().flat_map(|f| f.group.editor.iter_mut().chain(f.group.parked.iter_mut().filter_map(ed)));
        self.parked.iter_mut().filter_map(ed).chain(other).chain(self.consoles.iter_mut()).chain(floats)
    }

    /// Una risposta dell'API explorer è arrivata (`Wake::Api`).
    pub fn on_api_reply(&mut self) {
        if let Some(f) = self.editor.as_mut().and_then(|e| e.form.as_deref_mut()) {
            f.on_reply();
        }
        for e in self.background_editors() {
            if let Some(f) = e.form.as_deref_mut() {
                f.on_reply();
            }
        }
    }

    // ---------- geometria ----------

    /// Il punto è in una delle aree dell'explorer (albero, editor, git)?
    fn own(&self, x: f32, y: f32) -> bool {
        self.full_panel_rect().is_some_and(|r| r.contains(x, y)) || self.tree_col().contains(x, y) || self.git_rect().contains(x, y)
    }

    /// Colonna dell'albero: in basso nella colonna di sinistra, sotto la sezione workspace.
    fn tree_col(&self) -> Rect {
        let c = self.cols;
        if c.tree_w <= 0.0 {
            return Rect::new(0.0, c.top, 0.0, 0.0);
        }
        Rect::new(0.0, c.tree_top, c.tree_w, (c.bottom - c.tree_top).max(0.0))
    }

    /// Area dell'editor: il pannello sotto la barra delle tab, senza l'explorer del database dei
    /// file `.sql` (a destra).
    fn editor_rect(&self) -> Option<Rect> {
        let p = self.doc_rect()?;
        Some(match self.schema_rect() {
            Some(s) => Rect::new(p.x, p.y, (s.x - p.x).max(0.0), p.h),
            None => p,
        })
    }

    /// Colonna del gruppo attivo: col pannello diviso la sua metà (sinistra o destra), altrimenti
    /// tutto il pannello. Barra delle tab, documento ed explorer del database stanno qui dentro.
    fn panel_rect(&self) -> Option<Rect> {
        let full = self.full_panel_rect()?;
        if self.other.is_none() {
            return Some(full);
        }
        let (l, _, r) = crate::entity::doc_tabs::split_columns(full, self.split_frac);
        Some(if self.active_right { r } else { l })
    }

    /// Colonna del gruppo non attivo del pannello diviso.
    fn other_rect(&self) -> Option<Rect> {
        self.other.as_ref()?;
        let (l, _, r) = crate::entity::doc_tabs::split_columns(self.full_panel_rect()?, self.split_frac);
        Some(if self.active_right { l } else { r })
    }

    /// Divisore trascinabile fra le due colonne del pannello diviso.
    fn divider_rect(&self) -> Option<Rect> {
        self.other.as_ref()?;
        let (_, d, _) = crate::entity::doc_tabs::split_columns(self.full_panel_rect()?, self.split_frac);
        Some(d)
    }

    /// Il punto è nella colonna del gruppo non attivo.
    fn in_other(&self, x: f32, y: f32) -> bool {
        self.other_rect().is_some_and(|r| r.contains(x, y))
    }

    /// Il pannello apre a destra della colonna di sinistra (l'albero resta a vista accanto): tutte
    /// e due le colonne, se diviso.
    fn full_panel_rect(&self) -> Option<Rect> {
        if !self.has_docs() {
            return None;
        }
        let c = self.cols;
        let avail = (self.client_w - c.left - c.right).max(0.0);
        let w = self.editor_w(avail, c.free_w);
        (self.visible && w > 0.0).then(|| Rect::new(c.left, c.top, w, (c.bottom - c.top).max(0.0)))
    }

    /// Rettangolo della sezione git in fondo alla colonna di destra (altezza 0 senza repository).
    pub fn git_rect(&self) -> Rect {
        let c = self.cols;
        if c.right <= 0.0 {
            return Rect::new(self.client_w, c.top, 0.0, 0.0);
        }
        let h = self.git.as_ref().map_or(0.0, |g| g.height((c.bottom - c.top).max(0.0) - panel_header_h()));
        Rect::new((self.client_w - c.right).max(0.0), c.bottom - h, c.right.min(self.client_w), h)
    }

    /// Area delle righe dell'albero (sotto l'intestazione FILE e sopra la sezione SESSIONI; la
    /// sezione git è nell'altra colonna).
    fn list_rect(&self) -> Rect {
        let c = self.tree_col();
        let top = c.y + panel_header_h();
        Rect::new(c.x, top, c.w, (self.sessions_rect().y - top).max(0.0))
    }

    /// Sezione SESSIONI in fondo alla colonna dell'albero (altezza 0 senza albero).
    fn sessions_rect(&self) -> Rect {
        let c = self.tree_col();
        if c.w <= 0.0 || c.h <= panel_header_h() {
            return Rect::new(c.x, c.y + c.h, c.w, 0.0);
        }
        let h = self.sessions.height(c.h - panel_header_h());
        Rect::new(c.x, c.y + c.h - h, c.w, h)
    }

    /// Le sessioni vanno lette? (explorer visibile, albero a vista e sezione aperta)
    pub fn sessions_wanted(&self) -> bool {
        self.visible && self.sessions.open && self.tree_col().w > 0.0
    }

    /// Nuovo elenco delle sessioni (`None` = non ancora pronto per la cartella).
    pub fn set_sessions(&mut self, list: Option<std::sync::Arc<Vec<SessionInfo>>>) -> bool {
        self.sessions.set(list)
    }

    /// Azione della sezione SESSIONI prodotta dall'ultimo click.
    pub fn take_session_event(&mut self) -> Option<SessionEvent> {
        self.session_event.take()
    }

    /// Sessione sotto il punto (per il menu contestuale).
    pub fn session_at(&self, x: f32, y: f32) -> Option<SessionInfo> {
        if !self.visible {
            return None;
        }
        match self.sessions.hit(self.sessions_rect(), x, y)? {
            SessionHit::Session(s) => Some(s),
            _ => None,
        }
    }

    /// Gruppi dell'utente della cartella per la sezione SESSIONI. True se sono cambiati.
    pub fn set_session_groups(&mut self, groups: &crate::entity::session_groups::FolderGroups) -> bool {
        self.sessions.set_groups(groups)
    }

    /// Nome del gruppo dell'utente la cui intestazione è sotto il punto (per il menu contestuale).
    pub fn session_group_at(&self, x: f32, y: f32) -> Option<String> {
        if !self.visible {
            return None;
        }
        match self.sessions.hit(self.sessions_rect(), x, y)? {
            SessionHit::UserGroup(name) => Some(name),
            _ => None,
        }
    }

    /// Bordo trascinabile a destra dell'editor (solo con l'editor aperto e qualcosa accanto).
    fn grip(&self) -> Option<Rect> {
        if self.fills(self.cols.free_w).is_some() {
            return None;
        }
        let e = self.full_panel_rect()?;
        Some(Rect::new(e.x + e.w - 3.0, e.y, 7.0, e.h))
    }

    fn visible_rows(&self) -> usize {
        (self.list_rect().h / row_h()).floor().max(1.0) as usize
    }

    /// Da chiamare a ogni relayout, con la geometria delle colonne laterali (vedi [`Columns`]).
    pub fn layout(&mut self, win: Window, dpi: f32, cols: Columns) {
        self.cols = cols;
        self.win = Some(win);
        self.dpi = dpi;
        self.client_w = win.client_size().0 as f32 * 96.0 / dpi;
    }

    /// Allinea l'albero alla cartella del pane attivo (non rilegge se non è cambiata). Con
    /// nessun workspace aperto l'albero si svuota.
    pub fn sync(&mut self, cwd: &str) {
        if cwd.is_empty() {
            if !self.tree.root.as_os_str().is_empty() {
                self.tree.clear();
            }
        } else if self.visible {
            self.tree.set_root(Path::new(cwd));
        }
    }

    /// Cartella da osservare per l'aggiornamento automatico dell'albero (`None` se nascosto).
    pub fn watched_root(&self) -> Option<&Path> {
        (self.visible && !self.tree.root.as_os_str().is_empty()).then_some(self.tree.root.as_path())
    }

    /// Una riga di creazione o rinomina è aperta: l'albero non va riletto adesso.
    pub fn inline_busy(&self) -> bool {
        self.creating.is_some() || self.renaming.is_some()
    }

    /// File o cartelle cambiati sul disco (`crate::boundary::system::fswatch`): rilegge
    /// l'albero se toccano una cartella visibile. Vero se va ridisegnato.
    pub fn on_fs_change(&mut self, changes: &crate::boundary::system::fswatch::Changes) -> bool {
        if !self.visible || !(changes.overflow || self.tree.affected(&changes.paths)) {
            return false;
        }
        self.tree.refresh();
        true
    }

    /// Chiude tutte le tab (chi chiama ha già chiesto se salvare: `confirm_all`) e le righe in
    /// linea; le console vanno fra quelle messe via (l'albero e la sezione git si aggiornano col
    /// prossimo workspace).
    pub fn close_documents(&mut self) {
        self.reattach_all();
        self.creating = None;
        self.renaming = None;
        self.blur();
        self.unsplit();
        self.rekey();
        let keys = self.tabs.items().to_vec();
        self.remove_keys(&keys);
        self.tabs.clear();
        self.drag = Drag::None;
    }

    /// Il documento a vista (file e vista), se c'è: editor, anteprima, modulo, immagine o diff.
    fn current_doc(&self) -> Option<OpenDoc> {
        if let Some(e) = &self.editor {
            return editor_doc(e);
        }
        if let Some(v) = &self.image {
            return image_doc(v);
        }
        if let Some(v) = &self.pdf {
            return Some(pdf_doc(v));
        }
        self.diff.as_ref().map(diff_doc)
    }

    /// Tutte le tab aperte (documenti con la loro vista, nell'ordine della barra) e quella a
    /// vista: le ricorda il workspace che si lascia.
    pub fn doc_set(&mut self) -> DocSet {
        // I documenti staccati tornano nel pannello: il workspace li ricorda come tab.
        self.reattach_all();
        let mine = self.group_doc_set();
        let Some(theirs) = self.with_other(Self::group_doc_set) else { return mine };
        // Pannello diviso: prima le tab della colonna sinistra, a vista quella del gruppo attivo.
        let (first, second) = if self.active_right { (theirs, mine) } else { (mine, theirs) };
        let n = first.docs.len();
        let active = if self.active_right { second.active.map(|i| i + n) } else { first.active };
        let mut docs = first.docs;
        docs.extend(second.docs);
        DocSet { docs, active }
    }

    /// Tab del gruppo attivo come in [`Explorer::doc_set`].
    fn group_doc_set(&mut self) -> DocSet {
        self.rekey();
        let act = self.tabs.active();
        let mut set = DocSet::default();
        for (i, k) in self.tabs.items().iter().enumerate() {
            let doc = if Some(i) == act { self.current_doc() } else { self.parked.iter().find(|p| &p.key == k).and_then(|p| p.doc.open_doc()) };
            if let Some(d) = doc {
                if Some(i) == act {
                    set.active = Some(set.docs.len());
                }
                set.docs.push(d);
            }
        }
        set
    }

    /// Riapre le tab ricordate da un workspace (quelle non già aperte e i cui file esistono
    /// ancora; le console fra quelle messe via) e rimette a vista quella che lo era, senza
    /// prendere la tastiera. `root` è la cartella del workspace.
    pub fn restore_docs(&mut self, set: &DocSet, root: &Path) {
        self.reattach_all();
        self.rekey_all();
        let (todo, active) = crate::entity::doc_tabs::restore_plan(&self.all_keys(), set);
        for d in todo {
            self.restore_doc(d, root);
        }
        if let Some(k) = active {
            self.reveal_tab(&k);
        }
        self.blur();
    }

    /// Entrando nel workspace con cartella `root`: le tab che non vi stanno si chiudono (le
    /// console si mettono via), dopo aver chiesto se salvare quelle modificate. false =
    /// annullato (nessuna tab toccata).
    pub fn put_away_outside(&mut self, root: &Path) -> bool {
        self.reattach_all();
        self.rekey_all();
        let keys = crate::entity::doc_tabs::outside(&self.all_keys(), root);
        if keys.is_empty() {
            return true;
        }
        if !self.confirm_keys(&keys) {
            return false;
        }
        self.remove_keys(&keys);
        if !self.editor_open() {
            self.creating = None;
            self.renaming = None;
            self.blur();
            self.drag = Drag::None;
        }
        true
    }

    /// Chiede se salvare ogni tab modificata (prima di chiudere il workspace o l'app). false =
    /// annullato.
    pub fn confirm_all(&mut self) -> bool {
        // Prima di chiudere workspace o app i documenti staccati tornano nel pannello principale.
        self.reattach_all();
        self.rekey_all();
        let keys = self.all_keys();
        self.confirm_keys(&keys)
    }

    // ---------- tab dei documenti ----------

    /// Chiave della tab a vista, dal documento mostrato.
    fn active_slot_key(&self) -> Option<TabKey> {
        if let Some(e) = &self.editor {
            return Some(TabKey::file(&e.path));
        }
        if let Some(v) = &self.image {
            return Some(TabKey::file(&v.path));
        }
        if let Some(v) = &self.pdf {
            return Some(TabKey::file(&v.path));
        }
        self.diff.as_ref().map(|v| TabKey::diff(&v.path))
    }

    /// Toglie dalla vista il documento mostrato.
    fn take_active(&mut self) -> Option<Doc> {
        if let Some(e) = self.editor.take() {
            return Some(Doc::Editor(Box::new(e)));
        }
        if let Some(v) = self.image.take() {
            return Some(Doc::Image(v));
        }
        if let Some(v) = self.pdf.as_ref() {
            let (path, state) = (v.path.clone(), v.view_state());
            self.remember_pdf_state(&path, state);
        }
        if let Some(v) = self.pdf.take() {
            return Some(Doc::Pdf(v));
        }
        self.diff.take().map(Doc::Diff)
    }

    fn show_doc(&mut self, d: Doc) {
        match d {
            Doc::Editor(e) => self.editor = Some(*e),
            Doc::Image(v) => self.image = Some(v),
            Doc::Pdf(v) => self.pdf = Some(v),
            Doc::Diff(v) => self.diff = Some(v),
        }
    }

    // ---------- vista divisa (due gruppi affiancati) ----------

    /// Scambia il gruppo attivo con l'altro del pannello diviso (senza l'altro non fa nulla).
    fn swap_groups(&mut self) {
        let Some(g) = self.other.as_deref_mut() else { return };
        std::mem::swap(&mut self.editor, &mut g.editor);
        std::mem::swap(&mut self.image, &mut g.image);
        std::mem::swap(&mut self.pdf, &mut g.pdf);
        std::mem::swap(&mut self.diff, &mut g.diff);
        std::mem::swap(&mut self.tabs, &mut g.tabs);
        std::mem::swap(&mut self.parked, &mut g.parked);
        self.active_right = !self.active_right;
    }

    /// Esegue `f` sul gruppo non attivo (lo scambia con l'attivo e poi lo rimette); `None` se il
    /// pannello non è diviso.
    fn with_other<R>(&mut self, f: impl FnOnce(&mut Self) -> R) -> Option<R> {
        self.other.as_ref()?;
        self.swap_groups();
        let r = f(self);
        self.swap_groups();
        Some(r)
    }

    /// Rende attivo il gruppo non attivo (click nella sua colonna, file già aperto lì): popup e
    /// righe in linea del gruppo lasciato si chiudono.
    fn focus_other(&mut self) {
        if self.other.is_none() {
            return;
        }
        self.close_completion();
        self.table_popup = None;
        self.ctrl_link = None;
        self.creating = None;
        self.renaming = None;
        if let Some(e) = self.editor.as_mut() {
            e.commit_form();
        }
        self.swap_groups();
        self.rekey();
    }

    /// Un gruppo del pannello diviso è rimasto senza tab: il pannello torna a una colonna sola,
    /// con il gruppo che resta.
    fn normalize_split(&mut self) {
        let Some(other_empty) = self.other.as_ref().map(|g| g.is_empty()) else { return };
        let here_empty = self.active_slot_key().is_none() && self.tabs.is_empty();
        if here_empty {
            self.swap_groups();
        } else if !other_empty {
            return;
        }
        self.other = None;
        self.active_right = false;
    }

    /// Riunisce i due gruppi in uno: le tab dell'altro in fondo, tutti i documenti restano aperti.
    fn unsplit(&mut self) {
        self.rekey();
        self.with_other(|s| {
            s.rekey();
            s.park_active();
        });
        let Some(g) = self.other.take() else { return };
        let Group { tabs, parked, .. } = *g;
        for k in tabs.items() {
            self.tabs.append(k.clone());
        }
        self.parked.extend(parked);
        self.active_right = false;
        if self.active_slot_key().is_none() {
            self.show_tab_active();
        }
    }

    /// Chiavi delle tab dei due gruppi (prima l'attivo).
    fn all_keys(&self) -> Vec<TabKey> {
        let mut keys = self.tabs.items().to_vec();
        if let Some(g) = &self.other {
            keys.extend(g.tabs.items().iter().cloned());
        }
        keys
    }

    /// Allinea le tab di tutti e due i gruppi ([`Explorer::rekey`]).
    fn rekey_all(&mut self) {
        self.rekey();
        self.with_other(Self::rekey);
    }

    /// «Apri a lato» (`open-to-side`, Ctrl+\, menu della tab): sposta il documento a vista
    /// nell'altro gruppo del pannello diviso, creandolo sul lato opposto se non c'è; il documento
    /// non si chiude né si salva. Il gruppo rimasto vuoto si toglie (il pannello torna a una
    /// colonna). Con un solo documento e nessuna divisione non fa nulla.
    pub fn open_to_side(&mut self) {
        self.rekey();
        if self.other.is_none() && self.tabs.len() < 2 {
            return;
        }
        let Some(mut d) = self.take_active() else { return };
        if let Doc::Editor(e) = &mut d {
            e.commit_form();
        }
        self.close_completion();
        self.table_popup = None;
        self.ctrl_link = None;
        self.creating = None;
        self.renaming = None;
        let g = self.other.get_or_insert_with(Box::default);
        crate::entity::doc_tabs::move_active(&mut self.tabs, &mut g.tabs);
        self.show_tab_active();
        self.swap_groups();
        // Nel gruppo di arrivo la tab nuova è già l'attiva: il documento che era a vista va fra
        // quelli non a vista (senza `rekey`, che lo rimetterebbe nella tab attiva).
        self.park_active();
        self.show_doc(d);
        self.normalize_split();
        self.focus = true;
        self.drag = Drag::None;
    }

    /// Allinea le tab ai documenti: chiavi dei documenti rinominati, spostati o salvati come
    /// file (console), tab senza documento tolte, e a vista il documento della tab attiva.
    fn rekey(&mut self) {
        for p in &mut self.parked {
            let k = p.doc.key();
            if k != p.key {
                self.tabs.rename(&p.key, k.clone());
                p.key = k;
            }
        }
        let slot = self.active_slot_key();
        if let Some(k) = &slot
            && self.tabs.active_key() != Some(k)
        {
            match self.tabs.active() {
                Some(i) => self.tabs.replace(i, k.clone()),
                None => {
                    self.tabs.open(k.clone());
                }
            }
        }
        let act = self.tabs.active().filter(|_| slot.is_some());
        let parked = &self.parked;
        self.tabs.retain(|i, k| Some(i) == act || parked.iter().any(|p| &p.key == k));
        if slot.is_none() && !self.tabs.is_empty() {
            self.show_tab_active();
        }
    }

    /// Mette da parte il documento a vista (resta nella sua tab), liberando le cache dell'editor.
    fn park_active(&mut self) {
        let Some(mut d) = self.take_active() else { return };
        if let Doc::Editor(e) = &mut d {
            e.commit_form();
            e.park();
        }
        self.parked.push(Parked { key: d.key(), doc: d });
    }

    fn take_parked(&mut self, k: &TabKey) -> Option<Doc> {
        let i = self.parked.iter().position(|p| &p.key == k)?;
        Some(self.parked.remove(i).doc)
    }

    /// Mostra il documento della tab attiva (con la vista vuota); le tab senza documento si
    /// tolgono.
    fn show_tab_active(&mut self) {
        while let Some(k) = self.tabs.active_key().cloned() {
            if let Some(d) = self.take_parked(&k) {
                self.show_doc(d);
                return;
            }
            if let Some(i) = self.tabs.active() {
                self.tabs.close(i);
            }
        }
    }

    /// Porta a vista la tab `i`, con la tastiera.
    fn activate_tab(&mut self, i: usize) {
        self.rekey();
        if i >= self.tabs.len() {
            return;
        }
        if self.tabs.active() != Some(i) {
            self.close_completion();
            self.creating = None;
            self.renaming = None;
            self.park_active();
            self.tabs.activate(i);
            self.show_tab_active();
        }
        self.focus = true;
        self.drag = Drag::None;
    }

    /// Nuova tab con il documento `d`, subito dopo quella attiva, a vista e con la tastiera.
    fn push_tab(&mut self, d: Doc) {
        self.rekey();
        self.close_completion();
        self.park_active();
        self.tabs.open(d.key());
        self.show_doc(d);
        self.focus = true;
        self.drag = Drag::None;
    }

    /// Se la tab `k` è aperta la porta a vista. true se c'era.
    fn reveal_tab(&mut self, k: &TabKey) -> bool {
        self.rekey();
        // Aperto nell'altro gruppo del pannello diviso: si va lì (nessun doppione).
        if self.tabs.position(k).is_none() && self.other.as_ref().is_some_and(|g| g.tabs.position(k).is_some()) {
            self.focus_other();
        }
        // Aperto in una finestra staccata: si porta davanti quella.
        if self.tabs.position(k).is_none() && self.raise_floating_with(k) {
            return true;
        }
        let Some(i) = self.tabs.position(k) else { return false };
        self.activate_tab(i);
        true
    }

    /// Toglie la tab a vista senza chiedere (il documento si perde) e mostra la vicina.
    fn drop_active_tab(&mut self) {
        self.rekey();
        self.take_active();
        if let Some(i) = self.tabs.active() {
            self.tabs.close(i);
        }
        self.show_tab_active();
    }

    /// Chiude la tab `i` (con salva/scarta/annulla se modificata); la tab a vista resta quella
    /// di prima, se non è quella chiusa.
    fn close_tab_at(&mut self, i: usize) {
        self.rekey();
        if self.tabs.active() == Some(i) {
            self.close();
            return;
        }
        let back = self.tabs.active_key().cloned();
        self.activate_tab(i);
        self.close();
        if let Some(j) = back.and_then(|k| self.tabs.position(&k)) {
            self.activate_tab(j);
        }
    }

    /// Chiude la tab a vista (`close-file-tab`, Ctrl+W).
    pub fn close_active_tab(&mut self) {
        if self.editor_open() {
            self.close();
        }
    }

    /// Tab successiva o precedente, in giro (`next-file-tab`/`prev-file-tab`, Ctrl+Tab).
    pub fn cycle_tab(&mut self, forward: bool) {
        self.rekey();
        if let Some(i) = self.tabs.cycle(forward) {
            self.activate_tab(i);
        }
    }

    /// Chiede se salvare i documenti modificati delle tab `keys` (le console no). false = annullato.
    fn confirm_keys(&mut self, keys: &[TabKey]) -> bool {
        self.confirm_keys_here(keys) && self.with_other(|s| s.confirm_keys_here(keys)).unwrap_or(true) && self.all_floating(|s| s.confirm_keys_here(keys))
    }

    /// [`Explorer::confirm_keys`] nel solo gruppo attivo.
    fn confirm_keys_here(&mut self, keys: &[TabKey]) -> bool {
        let (win, theme) = (self.win, self.theme);
        let shown = self.active_slot_key();
        for k in keys {
            if shown.as_ref() == Some(k) {
                if !self.confirm_discard() {
                    return false;
                }
            } else if let Some(Parked { doc: Doc::Editor(e), .. }) = self.parked.iter_mut().find(|p| &p.key == k)
                && !confirm_editor(win, theme, e)
            {
                return false;
            }
        }
        true
    }

    /// Chiude le tab `keys` senza chiedere; le console vanno fra quelle messe via.
    fn remove_keys(&mut self, keys: &[TabKey]) {
        self.remove_keys_here(keys);
        self.with_other(|s| s.remove_keys_here(keys));
        self.normalize_split();
        self.each_floating(|s| s.remove_keys_here(keys));
    }

    /// [`Explorer::remove_keys`] nel solo gruppo attivo.
    fn remove_keys_here(&mut self, keys: &[TabKey]) {
        let mut gone = Vec::new();
        let mut i = 0;
        while i < self.parked.len() {
            if keys.contains(&self.parked[i].key) {
                let parked = self.parked.remove(i);
                if let Doc::Pdf(v) = &parked.doc {
                    let (path, state) = (v.path.clone(), v.view_state());
                    self.remember_pdf_state(&path, state);
                }
                gone.push(parked.doc);
            } else {
                i += 1;
            }
        }
        if self.active_slot_key().is_some_and(|k| keys.contains(&k))
            && let Some(d) = self.take_active()
        {
            gone.push(d);
        }
        for d in gone {
            if let Doc::Editor(mut e) = d
                && e.console.is_some()
            {
                e.commit_form();
                e.park();
                self.consoles.push(*e);
            }
        }
        self.tabs.retain(|_, k| !keys.contains(k));
        if self.active_slot_key().is_none() {
            self.show_tab_active();
        }
    }

    /// Tab dei documenti su file (non le console) che stanno dentro `path` o lo sono.
    fn keys_inside(&mut self, path: &Path) -> Vec<TabKey> {
        let mut keys = self.keys_inside_here(path);
        keys.extend(self.with_other(|s| s.keys_inside_here(path)).unwrap_or_default());
        let mut more = Vec::new();
        self.each_floating(|s| more.extend(s.keys_inside_here(path)));
        keys.extend(more);
        keys
    }

    /// [`Explorer::keys_inside`] nel solo gruppo attivo.
    fn keys_inside_here(&self, path: &Path) -> Vec<TabKey> {
        let inside = |f: Option<&Path>| f.is_some_and(|f| crate::entity::file_ops::is_inside(f, path));
        let mut out: Vec<TabKey> = self.parked.iter().filter(|p| inside(p.doc.file())).map(|p| p.key.clone()).collect();
        let shown = self
            .editor
            .as_ref()
            .and_then(|e| e.file())
            .or(self.image.as_ref().map(|v| v.path.as_path()))
            .or(self.pdf.as_ref().map(|v| v.path.as_path()))
            .or(self.diff.as_ref().map(|v| v.path.as_path()));
        if inside(shown)
            && let Some(k) = self.active_slot_key()
        {
            out.push(k);
        }
        out
    }

    /// Un file o una cartella è passato da `from` a `to` (rinomina, spostamento): i documenti
    /// aperti che vi stanno seguono il nuovo percorso.
    fn rebase_docs(&mut self, from: &Path, to: &Path) {
        self.rebase_docs_here(from, to);
        self.with_other(|s| s.rebase_docs_here(from, to));
        self.each_floating(|s| s.rebase_docs_here(from, to));
    }

    /// [`Explorer::rebase_docs`] nel solo gruppo attivo.
    fn rebase_docs_here(&mut self, from: &Path, to: &Path) {
        use crate::entity::file_ops::rebase;
        let fix = |p: &mut PathBuf| {
            if let Some(n) = rebase(p, from, to) {
                *p = n;
            }
        };
        if let Some(e) = self.editor.as_mut().filter(|e| e.console.is_none()) {
            fix(&mut e.path);
        }
        if let Some(v) = self.image.as_mut() {
            fix(&mut v.path);
        }
        if let Some(v) = self.pdf.as_mut() {
            let old = pdf_key(&v.path);
            fix(&mut v.path);
            let new = pdf_key(&v.path);
            if old != new
                && let Some(memory) = self.pdf_memory.remove(&old)
            {
                self.pdf_memory.insert(new, memory);
            }
        }
        if let Some(v) = self.diff.as_mut() {
            fix(&mut v.path);
        }
        for p in &mut self.parked {
            match &mut p.doc {
                Doc::Editor(e) if e.console.is_none() => fix(&mut e.path),
                Doc::Editor(_) => {}
                Doc::Image(v) => fix(&mut v.path),
                Doc::Pdf(v) => fix(&mut v.path),
                Doc::Diff(v) => fix(&mut v.path),
            }
        }
        self.rekey();
    }

    /// Titolo, modificato e tipo di ogni tab, nell'ordine della barra.
    fn tab_infos(&self) -> Vec<TabInfo> {
        let act = self.tabs.active();
        self.tabs
            .items()
            .iter()
            .enumerate()
            .map(|(i, k)| {
                if Some(i) == act {
                    if let Some(e) = &self.editor {
                        return editor_info(e);
                    }
                    if let Some(v) = &self.image {
                        return path_info(&v.path, TabIcon::Image);
                    }
                    if let Some(v) = &self.pdf {
                        return pdf_info(v);
                    }
                    if let Some(v) = &self.diff {
                        return diff_info(v);
                    }
                }
                match self.parked.iter().find(|p| &p.key == k) {
                    Some(p) => p.doc.info(),
                    None => path_info(&k.path, if k.diff { TabIcon::Diff } else { TabIcon::Text }),
                }
            })
            .collect()
    }

    /// Barra delle tab in cima al pannello (c'è con il pannello aperto).
    fn strip_rect(&self) -> Option<Rect> {
        let p = self.panel_rect()?;
        Some(Rect::new(p.x, p.y, p.w, STRIP_H.min(p.h)))
    }

    /// Area del documento a vista: il pannello sotto la barra delle tab.
    fn doc_rect(&self) -> Option<Rect> {
        let p = self.panel_rect()?;
        let h = STRIP_H.min(p.h);
        Some(Rect::new(p.x, p.y + h, p.w, p.h - h))
    }

    /// Tab che stanno nella barra (la attiva sempre) e pulsante «» N» per le altre.
    fn strip_layout(&self, infos: &[TabInfo]) -> Option<(Rect, StripLayout)> {
        let s = self.strip_rect()?;
        let widths: Vec<f32> = infos.iter().map(|i| tab_w(&i.title)).collect();
        // Il bordo destro del pannello ha il grip del ridimensionamento, poi il pulsante
        // «Stacca» / «Riattacca».
        let dock = self.dock_button().map_or(0.0, |r| r.w + 4.0);
        let avail = (s.w - 10.0 - dock).max(0.0);
        let active = self.tabs.active().unwrap_or(0);
        let (shown, overflow) = crate::entity::doc_tabs::fit_tabs(&widths, active, avail, STRIP_GAP, STRIP_MORE_W);
        let x0 = s.x + 4.0;
        let mut x = x0;
        let mut tabs = Vec::new();
        for i in shown.iter().copied() {
            let room = avail - (x - x0) - if overflow { STRIP_MORE_W } else { 0.0 };
            let w = widths[i].min(room.max(40.0));
            tabs.push((i, Rect::new(x, s.y + 4.0, w, s.h - 4.0)));
            x += w + STRIP_GAP;
        }
        let more = overflow.then(|| (Rect::new(x, s.y + 4.0, STRIP_MORE_W - STRIP_GAP, s.h - 4.0), infos.len().saturating_sub(shown.len())));
        Some((s, StripLayout { tabs, more }))
    }

    /// Punto della barra delle tab (`None` fuori dalla barra).
    fn strip_hit(&self, x: f32, y: f32) -> Option<StripHit> {
        if !self.visible {
            return None;
        }
        let infos = self.tab_infos();
        let (s, l) = self.strip_layout(&infos)?;
        if !s.contains(x, y) {
            return None;
        }
        for (i, r) in &l.tabs {
            if r.contains(x, y) {
                return Some(if tab_close_rect(*r).contains(x, y) { StripHit::Close(*i) } else { StripHit::Tab(*i) });
            }
        }
        if let Some((r, _)) = l.more.filter(|(r, _)| r.contains(x, y)) {
            return Some(StripHit::More(r));
        }
        if let Some(r) = self.dock_button().filter(|r| r.contains(x, y)) {
            return Some(StripHit::Dock(r));
        }
        Some(StripHit::Empty)
    }

    /// Click sulla barra delle tab: passa alla tab, la chiude o apre il menu con tutte.
    fn click_strip(&mut self, hit: StripHit) {
        match hit {
            StripHit::Tab(i) => {
                self.activate_tab(i);
                // Nella finestra principale la tab si può trascinare fuori (docking col mouse).
                if !self.in_float {
                    self.drag = Drag::Tab;
                    self.capture();
                }
            }
            StripHit::Close(i) => self.close_tab_at(i),
            StripHit::More(r) => {
                let act = self.tabs.active();
                let items = self
                    .tab_infos()
                    .iter()
                    .enumerate()
                    .map(|(i, info)| {
                        let label = if info.loading {
                            format!("{} …", info.title)
                        } else if info.modified {
                            format!("{} ●", info.title)
                        } else {
                            info.title.clone()
                        };
                        let it = MenuItem::new(TAB_MENU_ID + i as u32, &label);
                        if Some(i) == act { it.shortcut("attivo") } else { it }
                    })
                    .collect();
                self.menu = Some((Menu { items }, r.x, r.y + r.h));
            }
            StripHit::Dock(_) => self.dock_click(),
            StripHit::Empty => self.focus = true,
        }
    }

    /// Click centrale: sopra una tab dei documenti la chiude. true se il punto è della barra.
    pub fn middle_click(&mut self, x: f32, y: f32) -> bool {
        self.strip_of_other(x, y);
        match self.strip_hit(x, y) {
            Some(StripHit::Tab(i) | StripHit::Close(i)) => {
                self.close_tab_at(i);
                true
            }
            Some(_) => true,
            None => false,
        }
    }

    /// Tasto destro su una tab dei documenti: il suo menu («Apri a lato», o «Sposta nell'altro
    /// gruppo» col pannello diviso, e «Chiudi»); le voci tornano a [`Explorer::form_menu`].
    /// `None` fuori dalle tab.
    pub fn tab_context_menu(&mut self, x: f32, y: f32) -> Option<(Menu, f32, f32)> {
        if !self.visible {
            return None;
        }
        self.strip_of_other(x, y);
        let i = match self.strip_hit(x, y)? {
            StripHit::Tab(i) | StripHit::Close(i) => i,
            _ => return None,
        };
        self.close_completion();
        self.focus = true;
        let label = if self.other.is_some() { "Sposta nell'altro gruppo" } else { "Apri a lato" };
        let side = MenuItem::new(TAB_SIDE_ID + i as u32, label).shortcut("Ctrl+\\");
        let side = if self.other.is_none() && self.tabs.len() < 2 { side.disabled() } else { side };
        let detach = MenuItem::new(TAB_DETACH_ID + i as u32, "Stacca in una finestra");
        let detach = if self.tab_detachable(i) { detach } else { detach.disabled() };
        let mut items = vec![side, detach, MenuItem::separator(), MenuItem::new(TAB_CLOSE_ID + i as u32, "Chiudi").shortcut("Ctrl+W")];
        if self.tab_is_instructions(i) {
            items.insert(2, MenuItem::new(TAB_CHECK_ID + i as u32, "Controlla in Prompt Cleaner"));
        }
        Some((Menu { items }, x, y))
    }

    /// Disegna la barra delle tab dei documenti: segno del tipo (diverso da quello dei
    /// terminali), nome, pallino «modificato» o «✕»; la tab a vista ha l'indicatore d'accento in
    /// basso, come quelle dei terminali.
    fn draw_strip(&self, d: &mut Draw, t: &Theme) {
        let infos = self.tab_infos();
        let Some((s, l)) = self.strip_layout(&infos) else { return };
        let hover = self.hover.filter(|&(x, y)| s.contains(x, y) && self.drag == Drag::None);
        d.push_clip(s.x, s.y, s.w, s.h);
        // Barra delle tab dei documenti: livello `chrome`.
        let o = crate::entity::style::tones(t);
        d.fill(s.x, s.y, s.w, s.h, hex(o.chrome));
        let act = self.tabs.active();
        for (i, r) in &l.tabs {
            let info = &infos[*i];
            let sel = Some(*i) == act;
            let hov = hover.is_some_and(|(x, y)| r.contains(x, y));
            // Stesso disegno delle tab dei terminali: pillola e indicatore d'accento in basso;
            // nel gruppo non attivo del pannello diviso l'indicatore è spento.
            let look = crate::entity::style::TabLook::of(sel, hov, false);
            let fg = crate::boundary::ui::structure::tab_face(d, t, &o, *r, look, !self.drawing_other, None);
            let glyph = crate::boundary::ui::icons::doc_glyph_color(info.icon, t);
            crate::boundary::ui::icons::doc_glyph(d, info.icon, r.x + 8.0, r.y + (r.h - 14.0) / 2.0, 14.0, hex(glyph).with_alpha(if sel { 1.0 } else { 0.75 }));
            let cr = tab_close_rect(*r);
            let tx = r.x + 28.0;
            d.push_clip(tx, r.y, (cr.x - tx).max(0.0), r.h);
            d.ui_text(&info.title, tx, r.y + (r.h - 18.0) / 2.0, (cr.x - tx).max(0.0), r.h, fg);
            d.pop_clip();
            let over = hover.is_some_and(|(x, y)| cr.contains(x, y));
            if info.loading && !hov {
                d.ellipse(cr.x + cr.w / 2.0, r.y + r.h / 2.0, 4.0, 4.0, hex(t.accent), Some(1.5));
            } else if info.modified && !hov {
                d.fill(cr.x + cr.w / 2.0 - 3.0, r.y + r.h / 2.0 - 3.0, 6.0, 6.0, hex(t.warn));
            } else if sel || hov {
                if over {
                    crate::boundary::ui::structure::tab_close_hover(d, &o, cr);
                }
                crate::boundary::ui::widgets::icon(d, glyph::CANCEL, cr, glyph::Size::Header, hex(if over { t.err } else { t.muted }));
            }
        }
        if let Some((r, hidden)) = l.more {
            let hov = hover.is_some_and(|(x, y)| r.contains(x, y));
            d.fill_round(r.x, r.y, r.w, r.h, crate::entity::style::RADIUS_CONTROL, hex(if hov { o.selected } else { o.hover_chrome }));
            d.ui_text(&format!("» {hidden}"), r.x + 8.0, r.y + (r.h - 18.0) / 2.0, r.w - 8.0, r.h, hex(t.fg));
        }
        self.draw_dock_button(d, t);
        d.pop_clip();
    }

    /// Riapre un documento ricordato (se il file esiste ancora) in una tab, con la sua vista.
    /// `root` è la cartella del workspace.
    fn restore_doc(&mut self, doc: &OpenDoc, root: &Path) {
        if doc.kind == DocKind::Console {
            // La console si riprende fra quelle messe via (se non è stata chiusa o salvata).
            if let Some(i) = self.consoles.iter().position(|e| e.path == doc.path) {
                let mut e = self.consoles.remove(i);
                e.set_view_state(&doc.view);
                self.push_tab(Doc::Editor(Box::new(e)));
            }
            return;
        }
        if !doc.path.is_file() {
            return;
        }
        match doc.kind {
            DocKind::Image => {
                self.open(&doc.path);
                if let Some(v) = self.image.as_mut() {
                    v.set_scroll(doc.view.scroll_x, doc.view.scroll_y);
                }
            }
            DocKind::Pdf => {
                self.open(&doc.path);
                if let Some(v) = self.pdf.as_mut() {
                    v.set_restore(doc.view.scroll_x, doc.view.scroll_y, doc.view.page);
                }
            }
            DocKind::Diff => {
                self.open_diff(&doc.path);
                if let Some(d) = self.diff.as_mut() {
                    d.set_scroll(doc.view.scroll_y);
                }
            }
            kind => {
                self.open(&doc.path);
                if let Some(e) = self.editor.as_mut() {
                    e.root = Some(root.to_path_buf()).filter(|r| !r.as_os_str().is_empty());
                    let wanted = match kind {
                        DocKind::Console => None,
                        DocKind::Split if e.is_markdown() => Some(Mode::Split),
                        DocKind::Preview if e.is_markdown() => Some(Mode::Preview),
                        DocKind::Form if e.is_http() => Some(Mode::Form),
                        DocKind::Edit => Some(Mode::Edit),
                        _ => None,
                    };
                    if let Some(m) = wanted {
                        e.mode = m;
                    }
                    e.set_view_state(&doc.view);
                }
            }
        }
        self.remember_current_pdf();
        self.blur();
    }

    /// Stato git della cartella mostrata (dal monitor di `crate::boundary::system::git`); `None` = nessuna sezione.
    pub fn set_git(&mut self, repo: Option<std::sync::Arc<crate::boundary::system::git::RepoStatus>>) {
        // Solo se riguarda la cartella dell'albero; se i file toccati cambiano si rilegge l'albero
        // (i file nuovi compaiono senza premere ⟳).
        if git_section::update(&mut self.git, repo, &self.tree.root) && self.visible {
            self.tree.refresh();
        }
    }

    // ---------- operazioni su file ----------

    /// Elemento dell'albero sotto il punto, per il menu contestuale; `None` fuori dall'albero.
    pub fn context_target(&self, x: f32, y: f32) -> Option<ContextTarget> {
        if !self.visible || !self.list_rect().contains(x, y) {
            return None;
        }
        Some(match self.row_at(x, y) {
            Some(i) => {
                let e = &self.tree.entries[i];
                ContextTarget::Row { path: e.path.clone(), dir: e.dir }
            }
            None => ContextTarget::Root,
        })
    }

    /// Esegue la voce `id` scelta nel menu contestuale (vedi [`context_menu`]).
    pub fn menu_action(&mut self, target: &ContextTarget, id: u32, _t: &Theme) {
        let path = match target {
            ContextTarget::Root => None,
            ContextTarget::Row { path, .. } => Some(path.clone()),
        };
        match id {
            1 => self.begin_create(target, false),
            2 => self.begin_create(target, true),
            5 | 6 => {
                self.begin_create(target, false);
                if let Some(c) = &mut self.creating {
                    c.template = Some(api_form::template(id == 6));
                }
            }
            3 => {
                if let Some(p) = path {
                    self.begin_rename_entry(&p);
                }
            }
            4 => {
                // Su una riga selezionata vale per tutta la selezione, altrimenti per la riga.
                if let Some(p) = path {
                    let paths = crate::entity::file_ops::acting_on(&self.tree.selection(), &p);
                    self.delete_entries(&paths);
                }
            }
            7..=10 => self.clipboard_menu_action(target, id),
            11 => {
                if let Some(p) = path {
                    self.check_instructions(p);
                }
            }
            _ => {}
        }
    }

    /// Inizia la creazione in linea (riga da compilare nell'albero) di un file o di una cartella
    /// nella cartella del target. Invio conferma, Esc annulla.
    fn begin_create(&mut self, target: &ContextTarget, folder: bool) {
        let (dir, depth, after) = match target {
            ContextTarget::Root => (self.tree.root.clone(), 0, None),
            ContextTarget::Row { path, dir } => {
                let i = self.tree.entries.iter().position(|e| &e.path == path);
                if *dir {
                    let d = i.and_then(|i| self.tree.entries.get(i)).map_or(1, |e| e.depth + 1);
                    (path.clone(), d, i)
                } else {
                    let parent = path.parent().map_or_else(|| self.tree.root.clone(), Path::to_path_buf);
                    let d = i.and_then(|i| self.tree.entries.get(i)).map_or(0, |e| e.depth);
                    (parent, d, i)
                }
            }
        };
        self.creating = Some(Create { dir, name: String::new(), folder, depth, after, template: None });
        self.focus = true;
        // Porta la riga di creazione nella parte visibile dell'albero.
        let rows = self.visible_rows();
        let pos = after.map_or(0, |a| a + 1);
        if pos < self.tree.scroll {
            self.tree.scroll = pos;
        } else if pos >= self.tree.scroll + rows {
            self.tree.scroll = pos + 1 - rows;
        }
    }

    /// Crea file o cartella con il nome scritto nella riga in linea.
    fn commit_create(&mut self) {
        let Some(c) = self.creating.take() else { return };
        let mut name = c.name.trim().to_string();
        if name.is_empty() {
            return;
        }
        if c.template.is_some() {
            let lower = name.to_lowercase();
            if !lower.ends_with(".http") && !lower.ends_with(".rest") {
                name.push_str(".http");
            }
        }
        let res = if c.folder { self.tree.create_dir(&c.dir, &name) } else { self.tree.create_file(&c.dir, &name) };
        match res {
            Ok(path) => {
                if let Some(text) = c.template
                    && let Err(e) = std::fs::write(&path, text)
                {
                    message(self.win, self.theme, &e.to_string(), MessageKind::Warning);
                }
                if !c.folder {
                    self.open(&path);
                    self.request_prompt_window(&path);
                }
            }
            Err(err) => {
                message(self.win, self.theme, &err, MessageKind::Warning);
            }
        }
    }

    /// Inizia la rinomina in linea: la riga dell'albero diventa un campo con il nome attuale
    /// selezionato. Invio conferma, Esc o click fuori annullano.
    fn begin_rename_entry(&mut self, path: &Path) {
        let Some(name) = path.file_name().map(|n| n.to_string_lossy().into_owned()) else { return };
        self.creating = None;
        self.renaming = Some(Renaming::new(path.to_path_buf(), &name));
        self.focus = true;
        if let Some(i) = self.tree.entries.iter().position(|e| e.path == path) {
            let rows = self.visible_rows();
            if i < self.tree.scroll {
                self.tree.scroll = i;
            } else if i >= self.tree.scroll + rows {
                self.tree.scroll = i + 1 - rows;
            }
        }
    }

    /// Applica la rinomina scritta nella riga in linea.
    fn commit_rename_entry(&mut self) {
        let Some(r) = self.renaming.take() else { return };
        let name = r.edit.text.trim().to_string();
        let old = r.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        if name.is_empty() || name == old {
            return;
        }
        // Gli editor sui file toccati salvano (o scartano) prima del cambio di nome.
        let keys = self.keys_inside(&r.path);
        if !keys.is_empty() && !self.confirm_keys(&keys) {
            return;
        }
        match self.tree.rename(&r.path, &name) {
            Ok(target) => self.rebase_docs(&r.path, &target),
            Err(err) => {
                message(self.win, self.theme, &err, MessageKind::Warning);
            }
        }
    }

    /// Elimina `paths` (voci dell'albero, già senza i figli di cartelle dell'elenco) dopo una sola
    /// conferma: per una voce col suo nome, per più voci col loro numero.
    pub(super) fn delete_entries(&mut self, paths: &[PathBuf]) {
        let Some(q) = crate::entity::file_ops::delete_question(paths, Path::is_dir) else { return };
        if message(self.win, self.theme, &q, MessageKind::YesNo) != Answer::Yes {
            return;
        }
        // Le tab dei file che stanno per sparire salvano (o scartano) prima, poi si chiudono.
        let keys: Vec<Vec<TabKey>> = paths.iter().map(|p| self.keys_inside(p)).collect();
        let all: Vec<TabKey> = keys.iter().flatten().cloned().collect();
        if !all.is_empty() && !self.confirm_keys(&all) {
            return;
        }
        self.remove_entries(paths, keys);
    }

    /// Elimina dal disco `paths` e chiude le tab (`keys[i]` per `paths[i]`) dei file eliminati;
    /// gli errori arrivano in un solo avviso, le voci riuscite restano eliminate. Le voci vanno
    /// nei backup temporanei della sessione, così Ctrl+Z può rimetterle a posto.
    fn remove_entries(&mut self, paths: &[PathBuf], keys: Vec<Vec<TabKey>>) {
        let mut errors = Vec::new();
        let mut gone = Vec::new();
        let mut forward = Vec::new();
        let mut name = String::new();
        for (p, k) in paths.iter().zip(keys) {
            match crate::boundary::system::file_ops::backup_move(p) {
                Ok(backup) => {
                    if name.is_empty() {
                        name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    }
                    forward.push(crate::entity::file_ops::Step::Move { from: p.clone(), to: backup });
                    gone.extend(k);
                }
                Err(err) => errors.push(crate::entity::i18n::fill("Impossibile eliminare:\n{}", &[&err.to_string()])),
            }
        }
        if !forward.is_empty() {
            let count = forward.len();
            self.record_history(crate::entity::file_ops::UndoEntry::new(crate::entity::file_ops::OpKind::Delete, name, count, forward));
            self.tree.refresh();
        }
        if !gone.is_empty() {
            self.remove_keys(&gone);
            if !self.editor_open() {
                self.blur();
            }
            self.drag = Drag::None;
        }
        if !errors.is_empty() {
            message(self.win, self.theme, &errors.join("\n"), MessageKind::Warning);
        }
    }

    /// Riga dell'albero sotto il punto.
    fn row_at(&self, x: f32, y: f32) -> Option<usize> {
        let l = self.list_rect();
        if !self.visible || !l.contains(x, y) {
            return None;
        }
        let i = self.tree.scroll + ((y - l.y) / row_h()).floor() as usize;
        (i < self.tree.entries.len()).then_some(i)
    }

    /// Spazio del nome nella riga `row` dell'albero, come in `draw_tree`: inizio del testo e
    /// larghezza disponibile (meno il marcatore git, se c'è).
    fn tree_name_span(&self, row: usize) -> Option<(f32, f32)> {
        let e = self.tree.entries.get(row)?;
        let c = self.tree_col();
        let git = self.git.as_ref().and_then(|g| g.mark(&e.path, e.dir)).is_some();
        let x = c.x + name_offset(e.depth);
        let right = c.x + c.w - style::COLUMN_PAD_X - if git { es(16.0) } else { 0.0 };
        Some((x, (right - x).max(0.0)))
    }

    /// Larghezza della colonna che serve per vedere per intero il nome più lungo fra le righe
    /// visibili dell'albero (`measure`: larghezza del testo nel font degli explorer). 0 senza righe.
    pub fn tree_fit_width(&self, measure: &dyn Fn(&str) -> f32) -> f32 {
        let rows = self.visible_rows();
        self.tree
            .entries
            .iter()
            .skip(self.tree.scroll)
            .take(rows + 1)
            .map(|e| {
                let git = self.git.as_ref().and_then(|g| g.mark(&e.path, e.dir)).is_some();
                row_fit_width(e.depth, measure(&e.name), git)
            })
            .fold(0.0, f32::max)
    }

    /// Tooltip con il nome intero sulle righe dell'albero il cui nome è tagliato dalla larghezza
    /// della colonna: riga e nome (non il percorso). `None` sui nomi interi.
    pub fn tree_tooltip_at(&self, x: f32, y: f32, measure: &dyn Fn(&str) -> f32) -> Option<(Rect, String)> {
        if let Some(hit) = self.git.as_ref().and_then(|g| g.tooltip_at(self.git_rect(), x, y)) {
            return Some(hit);
        }
        if self.drag != Drag::None || self.in_other(x, y) || self.creating.is_some()|| self.renaming.is_some() || self.row_drag.as_ref().is_some_and(|r| r.active) {
            return None;
        }
        let row = self.row_at(x, y)?;
        let (_, avail) = self.tree_name_span(row)?;
        let e = &self.tree.entries[row];
        if measure(&e.name) <= avail + 0.5 {
            return None;
        }
        let c = self.tree_col();
        let l = self.list_rect();
        let ry = l.y + (row - self.tree.scroll) as f32 * row_h();
        Some((Rect::new(c.x, ry, c.w, row_h()), e.name.clone()))
    }

    /// Ascissa del bordo sinistro del campo di rinomina e larghezza del campo (come in `draw`).
    fn rename_field_metrics(&self) -> Option<(f32, f32)> {
        let r = self.renaming.as_ref()?;
        let row = self.tree.entries.iter().position(|e| e.path == r.path)?;
        let c = self.tree_col();
        let fx = c.x + name_offset(self.tree.entries[row].depth);
        let fw = (c.x + c.w - 8.0 - fx).max(20.0);
        Some((fx, fw))
    }

    /// Aggiorna le misure del testo della rinomina (scorrimento, posizioni dei caret) con lo
    /// stesso metro del disegno; serve anche ai test con un metro finto.
    fn layout_rename(&mut self, measure: &dyn Fn(&str) -> f32) {
        let Some((fx, fw)) = self.rename_field_metrics() else { return };
        let Some(r) = self.renaming.as_mut() else { return };
        r.text_x = fx;
        r.view_w = (fw - 4.0).max(1.0);
        r.edit.keep_visible(r.view_w, measure);
        let mut carets = Vec::with_capacity(r.edit.text.len() + 1);
        carets.push((0, 0.0));
        for (i, ch) in r.edit.text.char_indices() {
            let end = i + ch.len_utf8();
            carets.push((end, measure(&r.edit.text[..end])));
        }
        r.carets = carets;
    }

    /// Rettangolo della riga in linea (creazione o rinomina), calcolato come in `draw`.
    fn inline_row_rect(&self) -> Option<Rect> {
        let c = self.tree_col();
        let l = self.list_rect();
        let idx = if let Some(cr) = &self.creating {
            cr.after.map_or(0, |a| a + 1)
        } else {
            let r = self.renaming.as_ref()?;
            self.tree.entries.iter().position(|e| e.path == r.path)?
        };
        let y = l.y + (idx as f32 - self.tree.scroll as f32) * row_h();
        (y + row_h() > l.y && y < l.y + l.h).then(|| Rect::new(c.x, y, c.w, row_h()))
    }

    fn refresh_button(&self) -> Rect {
        let c = self.tree_col();
        // Centrato nell'intestazione, che cresce con «Testo degli explorer» (a scala 1: y + 4).
        Rect::new(c.x + c.w - 30.0, c.y + (panel_header_h() - 24.0) / 2.0, 24.0, 24.0)
    }

    /// Pulsanti dell'intestazione dell'albero a sinistra di «Aggiorna»: espandi tutto,
    /// comprimi tutto, mostra il file aperto.
    fn tree_buttons(&self) -> [Rect; 3] {
        let r = self.refresh_button();
        [0, 1, 2].map(|i| Rect::new(r.x - 72.0 + 24.0 * i as f32, r.y, 24.0, r.h))
    }

    fn tree_button_at(&self, x: f32, y: f32) -> Option<usize> {
        (self.tree_col().w > 0.0).then(|| self.tree_buttons().iter().position(|b| b.contains(x, y))).flatten()
    }

    fn tree_button_click(&mut self, i: usize) {
        match i {
            0 => self.tree.expand_all(),
            1 => self.tree.collapse_all(),
            _ => {
                let Some(p) = self.document_path() else { return };
                self.reveal_in_tree(&p);
            }
        }
    }

    /// Rende visibile `p` nell'albero (espande le cartelle antenate), lo seleziona e lo porta
    /// in vista.
    fn reveal_in_tree(&mut self, p: &Path) {
        if let Some(row) = self.tree.reveal(p) {
            self.tree.select_path(p);
            let rows = self.visible_rows();
            if row < self.tree.scroll || row >= self.tree.scroll + rows {
                self.tree.scroll = row.saturating_sub(rows / 2);
            }
            self.tree.scroll_by(0, rows);
        }
    }

    /// Click su un link locale dell'anteprima Markdown: il file si apre come dall'albero, la
    /// cartella si espande e si seleziona nell'albero.
    /// Immagine o diagramma di un testo Markdown nel visore delle immagini, in una scheda sua.
    pub fn open_picture(&mut self, req: &crate::boundary::system::md_assets::Request, name: &str) {
        let v = ImageViewer::of(req, name);
        if !self.reveal_tab(&TabKey::file(&v.path)) {
            self.push_tab(Doc::Image(v));
        }
    }

    fn open_local_target(&mut self, t: &crate::entity::text::md_link::LocalTarget) {
        if t.is_dir {
            self.tree.expand_path(&t.path);
            self.reveal_in_tree(&t.path);
        } else {
            self.open(&t.path);
            if let Some(a) = &t.anchor
                && let Some(e) = self.editor.as_mut().filter(|e| rules_same(&e.path, &t.path))
            {
                e.goto_anchor(a.clone());
            }
        }
    }

    /// Identificativo dell'elemento sotto il punto (cambia → ridisegno per l'effetto hover).
    fn hover_key_at(&self, x: f32, y: f32) -> u32 {
        if !self.visible || !self.own(x, y) {
            return 0;
        }
        if let Some(k) = self.table_popup_hover_key(x, y).or_else(|| self.prompt_card_hover_key(x, y)) {
            return k;
        }
        if let Some(i) = self.row_at(x, y) {
            return 10_000 + i as u32;
        }
        if self.refresh_button().contains(x, y) {
            return 2;
        }
        if let Some(i) = self.tree_button_at(x, y) {
            return 40 + i as u32;
        }
        let k = self.sessions.hover_key(self.sessions_rect(), x, y);
        if k != 0 {
            return 30_000 + k;
        }
        if let Some(g) = &self.git
            && let Some(i) = g.row_at(self.git_rect(), x, y)
        {
            return 20_000 + i as u32;
        }
        if self.divider_rect().is_some_and(|r| r.contains(x, y)) {
            return 4_000_000;
        }
        if self.in_other(x, y) {
            return 4_000_001;
        }
        if let Some(h) = self.strip_hit(x, y) {
            return 3_000_000
                + match h {
                    StripHit::Tab(i) => 2 * i as u32 + 2,
                    StripHit::Close(i) => 2 * i as u32 + 3,
                    StripHit::More(_) => 1,
                    StripHit::Dock(_) => 1_000,
                    StripHit::Empty => 0,
                };
        }
        if let Some(k) = self.schema_hover_key(x, y) {
            return k;
        }
        if let (Some(e), Some(r)) = (&self.editor, self.editor_rect()) {
            if r.contains(x, y)
                && let Some(k) = e.prompt.as_deref().and_then(|p| p.interactive_at(x, y))
            {
                return 900_000 + k;
            }
            if let Some(k) = e.prompt.as_deref().and_then(|p| p.bar_hover_key(x, y)) {
                return 910_000 + k;
            }
            if let Some(p) = e.sql.as_deref()
                && (p.contains(x, y) || p.over_divider(x, y))
            {
                return 2_000_000 + p.hover_key(x, y);
            }
            if let Some(b) = e.button_at(r, x, y) {
                return 100
                    + match b {
                        Btn::Mode(m) => m as u32,
                        Btn::Save => 10,
                        Btn::Close => 11,
                        Btn::FindPrev => 12,
                        Btn::FindNext => 13,
                        Btn::FindClose => 14,
                        Btn::FindCase => 15,
                        Btn::FindWord => 16,
                        Btn::FindRegex => 17,
                    };
            }
            let near = |t: Option<Rect>| t.is_some_and(|t| Rect::new(t.x - 4.0, t.y - 4.0, t.w + 8.0, t.h + 8.0).contains(x, y));
            if near(e.geo.vbar.map(|b| b.thumb())) {
                return 3;
            }
            if near(e.geo.hbar.map(|b| b.thumb())) {
                return 4;
            }
            if e.mode == Mode::Form
                && r.contains(x, y)
                && let Some(f) = e.form.as_deref()
            {
                return 1_000_000 + f.hover_key(x, y);
            }
        }
        if let (Some(v), Some(r)) = (&self.image, self.editor_rect()) {
            if v.button_at(r, x, y).is_some() {
                return 100 + 11;
            }
            if let Some(k) = v.bar_hover_key(r, x, y) {
                return k;
            }
            if v.minimap_contains(r, x, y) {
                return 7;
            }
        }
        if let (Some(v), Some(r)) = (&self.pdf, self.editor_rect()) {
            if v.button_at(r, x, y).is_some() {
                return 100 + 11;
            }
            if let Some(k) = v.bar_hover_key(r, x, y) {
                return k;
            }
            if v.slider_contains(r, x, y) {
                return 8;
            }
        }
        if let (Some(v), Some(r)) = (&self.diff, self.editor_rect()) && v.button_at(r, x, y).is_some() {
            return 100 + 11;
        }
        1
    }

    /// Cursore del mouse sul punto; `None` fuori dal pannello.
    pub fn cursor_at(&self, x: f32, y: f32) -> Option<CursorKind> {
        if !self.visible {
            return None;
        }
        if matches!(self.drag, Drag::Resize { .. } | Drag::Split)
            || self.grip().is_some_and(|g| g.contains(x, y))
            || self.divider_rect().is_some_and(|r| r.contains(x, y))
        {
            return Some(CursorKind::SizeWE);
        }
        if matches!(
            self.drag,
            Drag::ImageZoom { .. }
                | Drag::ImagePan { .. }
                | Drag::ImageBar { .. }
                | Drag::ImageMinimap
                | Drag::PdfZoom { .. }
                | Drag::PdfPan { .. }
                | Drag::PdfBar { .. }
        ) {
            return Some(CursorKind::Hand);
        }
        if self.in_other(x, y) && self.drag == Drag::None {
            return Some(CursorKind::Arrow);
        }
        if !self.own(x, y) && !matches!(self.drag, Drag::Schema | Drag::SqlSessions) {
            return None;
        }
        if let Some(c) = self.table_popup_cursor(x, y).or_else(|| self.prompt_card_cursor(x, y)) {
            return Some(c);
        }
        if let Some(h) = self.strip_hit(x, y) {
            return Some(if h == StripHit::Empty { CursorKind::Arrow } else { CursorKind::Hand });
        }
        if let Some(c) = self.schema_cursor(x, y) {
            return Some(c);
        }
        if let Some(p) = self.editor.as_ref().and_then(|e| e.sql.as_deref())
            && ((self.drag == Drag::Sql && p.dragging_divider()) || p.over_divider(x, y))
        {
            return Some(CursorKind::SizeNS);
        }
        if let (Some(e), Some(r)) = (&self.editor, self.editor_rect()) && r.contains(x, y) {
            if e.prompt.as_deref().is_some_and(|p| p.interactive_at(x, y).is_some()) {
                return Some(CursorKind::Hand);
            }
            if let Some(p) = e.sql.as_deref()
                && p.contains(x, y)
            {
                return Some(if p.clickable(x, y) { CursorKind::Hand } else { CursorKind::Arrow });
            }
            if e.button_at(r, x, y).is_some() || e.over_encoding(x, y) {
                return Some(CursorKind::Hand);
            }
            if e.prompt.as_deref().is_some_and(|p| p.pointer_is_linked_word(x, y)) {
                return Some(CursorKind::Hand);
            }
            if self.ctrl_link_cursor(x, y) {
                return Some(CursorKind::Hand);
            }
            if e.over_text(x, y) || e.over_find_field(x, y) {
                return Some(CursorKind::IBeam);
            }
            match e.preview_pointer(x, y) {
                Some(true) => return Some(CursorKind::Hand),
                Some(false) => return Some(CursorKind::IBeam),
                None => {}
            }
            if e.mode == Mode::Form
                && let Some(f) = e.form.as_deref()
            {
                return Some(f.cursor_at(x, y));
            }
            return Some(CursorKind::Arrow);
        }
        if let (Some(v), Some(r)) = (&self.image, self.editor_rect()) && r.contains(x, y) {
            let hand = v.button_at(r, x, y).is_some()
                || v.slider_contains(r, x, y)
                || v.bar_contains(r, x, y)
                || v.minimap_contains(r, x, y)
                || v.pan_start(r, x, y);
            return Some(if hand { CursorKind::Hand } else { CursorKind::Arrow });
        }
        if let (Some(v), Some(r)) = (&self.pdf, self.editor_rect()) && r.contains(x, y) {
            let hand = v.button_at(r, x, y).is_some()
                || v.slider_contains(r, x, y)
                || v.bar_contains(r, x, y)
                || v.pan_start(r, x, y);
            return Some(if hand { CursorKind::Hand } else { CursorKind::Arrow });
        }
        if let (Some(v), Some(r)) = (&self.diff, self.editor_rect()) && r.contains(x, y) {
            return Some(if v.button_at(r, x, y).is_some() { CursorKind::Hand } else { CursorKind::Arrow });
        }
        let git_hit = self.git.as_ref().is_some_and(|g| g.hit(self.git_rect(), x, y).is_some());
        let session_hit = self.sessions.hit(self.sessions_rect(), x, y).is_some();
        if self.row_at(x, y).is_some() || self.refresh_button().contains(x, y) || self.tree_button_at(x, y).is_some() || git_hit || session_hit {
            return Some(CursorKind::Hand);
        }
        Some(CursorKind::Arrow)
    }

    /// Pulsante sotto il punto e testo (tradotto) del suo tooltip: aggiorna dell'albero e
    /// pulsanti dell'intestazione di editor, anteprima, immagine e diff. Stessi rettangoli dei click.
    pub fn tooltip_at(&self, x: f32, y: f32) -> Option<(Rect, std::borrow::Cow<'static, str>)> {
        if !self.visible || self.drag != Drag::None {
            return None;
        }
        let tr = crate::entity::i18n::tr;
        // La scheda delle note copre i pulsanti che ha sotto.
        if self.in_other(x, y) || self.prompt_card_over(x, y) {
            return None;
        }
        if let Some(h) = self.strip_hit(x, y) {
            let infos = self.tab_infos();
            let (_, l) = self.strip_layout(&infos)?;
            let rect_of = |i: usize| l.tabs.iter().find(|(j, _)| *j == i).map(|(_, r)| *r);
            return match h {
                StripHit::Tab(i) => {
                    let k = self.tabs.items().get(i)?;
                    let text = if matches!(infos[i].icon, TabIcon::Console | TabIcon::Cleaner) {
                        crate::entity::i18n::fill("{} · momentanea, nessun file", &[&infos[i].title])
                    } else if k.diff {
                        crate::entity::i18n::fill("Diff di {}", &[&k.path.display().to_string()])
                    } else {
                        k.path.display().to_string()
                    };
                    Some((rect_of(i)?, text.into()))
                }
                StripHit::Close(i) => Some((tab_close_rect(rect_of(i)?), tr("Chiudi (Ctrl+W, click centrale sulla tab)").into())),
                StripHit::More(r) => Some((r, tr("Altri documenti aperti").into())),
                StripHit::Dock(r) if self.in_float => Some((r, tr("Riattacca alla finestra principale").into())),
                StripHit::Dock(r) => Some((r, tr("Stacca in una finestra").into())),
                StripHit::Empty => None,
            };
        }
        if let Some(tip) = self.schema_tooltip(x, y) {
            return Some(tip);
        }
        if let Some(r) = self.editor_rect().filter(|r| r.contains(x, y)) {
            if let Some(e) = &self.editor {
                if let Some((rect, text)) = e.prompt.as_deref().and_then(|p| p.tooltip_at(x, y)) {
                    return Some((rect, text.into()));
                }
                if let Some((rect, text)) = e.sql.as_deref().and_then(|p| p.tooltip_at(x, y)) {
                    return Some((rect, tr(text).into()));
                }
                if e.over_encoding(x, y) {
                    return Some((e.geo.enc, tr("Codifica del file: riapri o salva con un'altra codifica").into()));
                }
                let Some((b, rect)) = e.button_rect_at(r, x, y) else {
                    // Modulo dell'API explorer: i suoi pulsanti.
                    return e.form.as_deref().filter(|_| e.mode == Mode::Form).and_then(|f| f.tooltip_at(x, y)).map(|(r, t)| (r, t.into()));
                };
                let text = match b {
                    Btn::Close if e.console.is_some() => "Chiudi la console (Ctrl+W)",
                    Btn::Close => "Chiudi il file (Ctrl+W)",
                    Btn::Save => "Salva (Ctrl+S)",
                    Btn::Mode(Mode::Edit) if e.is_http() => "Testo del file .http",
                    Btn::Mode(Mode::Edit) => "Solo il testo",
                    Btn::Mode(Mode::Split) => "Testo e anteprima affiancati",
                    Btn::Mode(Mode::Preview) => "Solo l'anteprima",
                    Btn::Mode(Mode::Form) => "Modulo per comporre e inviare le richieste",
                    Btn::FindPrev => "Occorrenza precedente (Shift+F3)",
                    Btn::FindNext => "Occorrenza successiva (F3)",
                    Btn::FindClose => "Chiudi la ricerca (Esc)",
                    Btn::FindCase => "Maiuscole/minuscole (Alt+C)",
                    Btn::FindWord => "Parola intera (Alt+W)",
                    Btn::FindRegex => "Espressione regolare (Alt+R)",
                };
                return Some((rect, tr(text).into()));
            }
            if let Some((_, rect)) = self.image.as_ref().and_then(|v| v.button_rect_at(r, x, y)) {
                return Some((rect, tr("Chiudi l'immagine").into()));
            }
            if let Some(rect) = self.image.as_ref().and_then(|v| v.slider_tooltip_rect(r, x, y)) {
                return Some((rect, tr("Zoom dell'immagine").into()));
            }
            if let Some((_, rect)) = self.pdf.as_ref().and_then(|v| v.button_rect_at(r, x, y)) {
                return Some((rect, tr("Chiudi il PDF").into()));
            }
            if let Some(rect) = self.pdf.as_ref().and_then(|v| v.slider_tooltip_rect(r, x, y)) {
                return Some((rect, tr("Zoom del PDF").into()));
            }
            if let Some((_, rect)) = self.diff.as_ref().and_then(|v| v.button_rect_at(r, x, y)) {
                return Some((rect, tr("Chiudi il diff").into()));
            }
            return None;
        }
        if let Some(tip) = self.sessions.tooltip_at(self.sessions_rect(), x, y) {
            return Some(tip);
        }
        if let Some(i) = self.tree_button_at(x, y) {
            let tip = ["Espandi tutte le cartelle", "Comprimi tutte le cartelle", "Mostra il file aperto nell'albero"][i];
            return Some((self.tree_buttons()[i], tr(tip).into()));
        }
        let rb = self.refresh_button();
        (self.tree_col().w > 0.0 && rb.contains(x, y)).then(|| (rb, tr("Aggiorna l'albero dei file").into()))
    }

    // ---------- mouse ----------

    fn capture(&self) {
        if let Some(w) = self.win {
            w.capture_mouse();
        }
    }


    /// Click sinistro. Restituisce true se il punto è del pannello (va poi fatto un relayout).
    pub fn click(&mut self, x: f32, y: f32) -> bool {
        if !self.visible {
            return false;
        }
        // Popup della struttura di una tabella: dentro è suo, fuori si chiude.
        if self.table_popup_click(x, y) {
            return true;
        }
        // Scheda delle note del prompt: come sopra.
        if self.prompt_card_click(x, y) {
            return true;
        }
        // Un click sulla riga in linea la mantiene; fuori dalla riga la annulla (Invio conferma).
        // Nella rinomina il click nel campo posiziona il cursore (Shift estende la selezione) e
        // comincia il trascinamento.
        if self.inline_row_rect().is_some_and(|r| r.contains(x, y)) {
            if let Some(r) = self.renaming.as_mut() {
                let p = r.caret_at(x);
                let shift = mods().shift;
                r.edit.move_to(p, shift);
                r.click_count = 1;
                self.drag = Drag::Rename;
                self.capture();
            }
            return true;
        }
        self.creating = None;
        self.renaming = None;
        if self.drag == Drag::Rename {
            self.drag = Drag::None;
        }
        self.tree_focus = false;
        if let (Some(g), Some(er)) = (self.grip(), self.full_panel_rect()) && g.contains(x, y) {
            self.drag = Drag::Resize { x0: x, w0: er.w };
            self.capture();
            return true;
        }
        if self.divider_rect().is_some_and(|r| r.contains(x, y)) {
            self.drag = Drag::Split;
            self.capture();
            return true;
        }
        // Click nella colonna dell'altro gruppo del pannello diviso: diventa il gruppo attivo, poi
        // il click vale come sempre.
        if self.in_other(x, y) {
            self.focus_other();
            self.focus = true;
        }
        if !self.own(x, y) {
            // Click sui terminali o sulle colonne laterali: la tastiera torna ai terminali.
            self.blur();
            return false;
        }
        if let Some(h) = self.strip_hit(x, y) {
            self.close_completion();
            self.click_strip(h);
            return true;
        }
        if self.sql_hooks_click(x, y) {
            return true;
        }
        if let Some(er) = self.editor_rect().filter(|r| r.contains(x, y)) {
            // Ctrl+click sul nome di una tabella nell'editor SQL: popup con la sua struttura.
            if self.ctrl_click(x, y) {
                return true;
            }
            return self.click_editor(er, x, y);
        }
        if self.refresh_button().contains(x, y) {
            self.tree.refresh();
            return true;
        }
        if let Some(i) = self.tree_button_at(x, y) {
            self.tree_button_click(i);
            return true;
        }
        let sr = self.sessions_rect();
        if sr.contains(x, y) {
            match self.sessions.hit(sr, x, y) {
                Some(SessionHit::Session(s)) => self.session_event = Some(SessionEvent::Open(s)),
                Some(SessionHit::Refresh) => self.session_event = Some(SessionEvent::Refresh),
                Some(h) => {
                    self.sessions.toggle(&h);
                }
                None => {}
            }
            return true;
        }
        if let Some(i) = self.row_at(x, y) {
            self.tree_focus = true;
            // Ctrl+click aggiunge o toglie la voce, Shift+click estende dalla voce attiva (con Ctrl
            // in aggiunta): le cartelle non si aprono e i file non si aprono.
            // Su una voce già selezionata il cambio di selezione aspetta il rilascio: se la
            // pressione diventa un trascinamento, si trascinano tutti i selezionati.
            let m = mods();
            let selected = self.tree.is_selected(&self.tree.entries[i].path);
            if m.ctrl || m.shift {
                if m.shift {
                    self.tree.extend_selection(i, m.ctrl);
                } else if !selected {
                    self.tree.toggle_selected(i);
                }
                self.begin_row_drag(i, false, None, x, y);
                if m.ctrl && !m.shift && selected {
                    self.set_row_drag_pending(file_ops::Pending::Toggle);
                }
                return true;
            }
            if selected && self.tree.selection_len() > 1 {
                self.begin_row_drag(i, false, None, x, y);
                self.set_row_drag_pending(file_ops::Pending::SelectOnly);
                return true;
            }
            self.tree.select_only(i);
            let was_dir = self.tree.entries[i].dir;
            let open = self.tree.activate(i);
            let rows = self.visible_rows();
            self.tree.scroll_by(0, rows);
            // Da qui un movimento oltre la soglia trascina la voce; un file si apre al rilascio.
            self.begin_row_drag(i, was_dir, open, x, y);
            return true;
        }
        if self.list_rect().contains(x, y) {
            self.tree_focus = true;
            self.tree.clear_selection();
        }
        let gr = self.git_rect();
        if let Some(path) = self.git.as_ref().and_then(|g| g.hit(gr, x, y)) {
            // Dalla sezione MODIFICHE si apre il diff, non l'editor.
            self.open_diff(&path);
        }
        true
    }

    fn click_editor(&mut self, er: Rect, x: f32, y: f32) -> bool {
        if let Some(v) = &self.diff {
            if v.button_at(er, x, y) == Some(Btn::Close) {
                self.close();
            } else {
                self.focus = true;
            }
            return true;
        }
        if let Some(v) = &mut self.image {
            if v.button_at(er, x, y) == Some(Btn::Close) {
                self.close();
            } else {
                self.focus = true;
                if let Some(off) = v.slider_press(er, x, y) {
                    self.drag = Drag::ImageZoom { off };
                    self.capture();
                } else if v.minimap_press(er, x, y) {
                    v.blur();
                    self.drag = Drag::ImageMinimap;
                    self.capture();
                } else if let Some((vertical, off)) = v.bar_press(er, x, y) {
                    v.blur();
                    self.drag = Drag::ImageBar { vertical, off };
                    self.capture();
                } else if v.pan_start(er, x, y) {
                    v.blur();
                    self.drag = Drag::ImagePan { last_x: x, last_y: y };
                    self.capture();
                } else {
                    v.blur();
                }
            }
            return true;
        }
        if let Some(v) = &mut self.pdf {
            if v.button_at(er, x, y) == Some(Btn::Close) {
                self.close();
            } else {
                self.focus = true;
                if let Some(off) = v.slider_press(er, x, y) {
                    self.drag = Drag::PdfZoom { off };
                    self.capture();
                } else if let Some((vertical, off)) = v.bar_press(er, x, y) {
                    v.blur();
                    self.drag = Drag::PdfBar { vertical, off };
                    self.capture();
                } else if v.pan_start(er, x, y) {
                    v.blur();
                    self.drag = Drag::PdfPan { last_x: x, last_y: y };
                    self.capture();
                } else {
                    v.blur();
                }
            }
            return true;
        }
        let ui = self.ui();
        let Some(e) = self.editor.as_mut() else { return true };
        if e.is_loading() {
            if e.button_at(er, x, y) == Some(Btn::Close) {
                self.close();
            } else {
                self.focus = true;
            }
            return true;
        }
        if let Some(p) = e.sql.as_deref_mut() {
            if p.contains(x, y) || p.over_divider(x, y) {
                self.focus = true;
                let m = mods();
                let out = p.mouse_down(x, y, m.shift, m.ctrl, &self.sql_cfg);
                self.sql_out(out);
                return true;
            }
            // Click sul testo: la tastiera torna all'editor.
            p.grid_focus = false;
        }
        if e.over_encoding(x, y) {
            let r = e.geo.enc;
            self.focus = true;
            self.menu = Some((self.encoding_menu(), r.x, r.y));
            return true;
        }
        if let Some(b) = e.button_at(er, x, y) {
            match b {
                Btn::Save => self.save(),
                Btn::Close => self.close(),
                b => {
                    e.button(b);
                    self.focus = true;
                }
            }
            return true;
        }
        self.focus = true;
        if e.prompt.is_some() {
            let mut pv = e.prompt.take().unwrap();
            let click = pv.click(x, y);
            let word_jump = if matches!(click, prompt_view::PromptClick::Left) { pv.click_link_word(x, y) } else { None };
            let panel_jump = pv.take_text_jump_range();
            e.prompt = Some(pv);
            if let Some(range) = panel_jump {
                move_editor_to_range(e, range);
            }
            if let Some(range) = word_jump {
                move_editor_to_range(e, range);
                if let Some(p) = e.prompt.as_deref_mut() {
                    p.card_press_at(x, y);
                }
                return true;
            }
            match click {
                prompt_view::PromptClick::Left => {}
                prompt_view::PromptClick::Handled(outs) => {
                    self.prompt_out.extend(outs);
                    return true;
                }
                prompt_view::PromptClick::After(drag) => {
                    self.drag = Drag::PromptAfter(drag);
                    self.capture();
                    return true;
                }
                prompt_view::PromptClick::Section(i) => {
                    e.prompt_typing(|e| prompt_view::template_sections::compile_section_index(e, i));
                    return true;
                }
            }
        }
        if let Some((form, buf)) = e.form_parts() {
            let out = form.mouse_down(x, y, mods().shift, buf, ui);
            self.form_out(out);
            return true;
        }
        if e.over_find_field(x, y) {
            if let Some(f) = &mut e.find {
                f.active = true;
            }
            return true;
        }
        if let Some(f) = &mut e.find {
            f.active = false;
        }
        if e.over_preview(x, y) {
            e.preview_mouse_down(x, y, mods().shift);
            self.drag = Drag::Preview;
            self.capture();
            return true;
        }
        if !e.editing() || !e.geo.text.contains(x, y) {
            return true;
        }
        e.preview_focus = false;
        let g = e.geo;
        let right = g.text.x + g.text.w;
        let bottom = g.text.y + g.text.h;
        if x >= right - 12.0 && g.max_y > 0.0 {
            // Scrollbar verticale: sul pollice si trascina, sulla guida salta lì.
            let t = g.vbar.map_or(editor::zero(), |b| b.thumb());
            let off = if y >= t.y && y <= t.y + t.h { y - t.y } else { t.h / 2.0 };
            e.drag_thumb(true, y - off);
            self.drag = Drag::Thumb { v: true, off };
            self.capture();
            return true;
        }
        if y >= bottom - 12.0 && g.max_x > 0.0 && x > g.text.x + g.gutter {
            let t = g.hbar.map_or(editor::zero(), |b| b.thumb());
            let off = if x >= t.x && x <= t.x + t.w { x - t.x } else { t.w / 2.0 };
            e.drag_thumb(false, x - off);
            self.drag = Drag::Thumb { v: false, off };
            self.capture();
            return true;
        }
        let p = e.pos_at(x, y);
        e.buf.goal = None;
        e.buf.move_to(p, mods().shift);
        self.prompt_card_press(x, y);
        self.drag = Drag::Select;
        self.capture();
        true
    }

    /// Doppio click: seleziona la parola nell'editor. Restituisce true se il punto è del pannello.
    pub fn double_click(&mut self, x: f32, y: f32) -> bool {
        if !self.visible || !self.own(x, y) {
            return false;
        }
        if self.table_popup_over(x, y) {
            return true;
        }
        // Due click rapidi sulla scheda delle note: il secondo vale come il primo.
        if self.prompt_card_over(x, y) {
            return self.prompt_card_click(x, y);
        }
        // Doppio click (parola) e triplo click (tutto il nome) nel campo della rinomina.
        if self.renaming.is_some() && self.inline_row_rect().is_some_and(|r| r.contains(x, y)) {
            if let Some(r) = self.renaming.as_mut() {
                let p = r.caret_at(x);
                r.click_count = r.click_count.saturating_add(1);
                if r.click_count >= 3 {
                    r.edit.select_all();
                } else {
                    r.edit.select_word(p);
                }
            }
            return true;
        }
        if self.in_other(x, y) {
            self.focus_other();
        }
        // Secondo click rapido sulla barra delle tab: ignorato (non chiude la tab che ha preso il
        // posto di quella chiusa col primo).
        if self.strip_hit(x, y).is_some() {
            return true;
        }
        if self.editor.as_ref().is_some_and(Editor::is_loading) {
            self.focus = true;
            return true;
        }
        if self.schema_double_click(x, y) {
            return true;
        }
        if let Some(p) = self.editor.as_mut().and_then(|e| e.sql.as_deref_mut())
            && p.contains(x, y)
        {
            // Pannello SQL: visualizzatore di valore sulla cella, o l'errore nell'editor.
            let out = p.double_click(x, y);
            self.sql_out(out);
        } else if let Some((form, _)) = self.editor.as_mut().and_then(|e| e.form_parts()) {
            form.double_click(x, y);
            self.focus = true;
        } else if let Some(e) = self.editor.as_mut().filter(|e| e.over_preview(x, y)) {
            e.preview_double_click(x, y);
            self.focus = true;
        } else if let Some(e) = self.editor.as_mut().filter(|e| e.over_text(x, y)) {
            let p = e.pos_at(x, y);
            e.buf.select_word(p);
            self.focus = true;
        }
        // Il primo click ha già agito (cartella espansa, file aperto).
        true
    }

    /// Movimento del mouse. `Some(true)` = serve un relayout (larghezza cambiata),
    /// `Some(false)` = basta ridisegnare, `None` = niente da fare.
    pub fn mouse_move(&mut self, x: f32, y: f32) -> Option<bool> {
        self.hover = Some((x, y));
        match self.drag {
            Drag::Select => {
                let e = self.editor.as_mut()?;
                let p = e.pos_at(x, y);
                e.buf.move_to(p, true);
                e.ensure_visible();
                // Selezionando, la scheda aperta dalla pressione coprirebbe il testo.
                if e.buf.has_sel()
                    && let Some(p) = e.prompt.as_deref_mut()
                {
                    p.card.close();
                }
                Some(false)
            }
            Drag::Thumb { v, off } => {
                let e = self.editor.as_mut()?;
                e.drag_thumb(v, if v { y - off } else { x - off });
                Some(false)
            }
            Drag::PromptAfter(drag) => {
                self.editor.as_mut()?.prompt.as_deref_mut()?.drag(drag, x, y);
                Some(false)
            }
            Drag::Form => {
                let (form, _) = self.editor.as_mut()?.form_parts()?;
                form.mouse_drag(x, y);
                Some(false)
            }
            Drag::Sql => {
                let er = self.editor_rect()?;
                let e = self.editor.as_mut()?;
                let (_, _, avail) = e.sql_rects(er)?;
                e.sql.as_deref_mut()?.mouse_drag(x, y, avail);
                Some(false)
            }
            Drag::Schema => {
                self.schema.drag_to(x);
                Some(false)
            }
            Drag::SqlSessions => {
                self.sql_sessions.drag_to(x, y);
                Some(false)
            }
            Drag::Resize { x0, w0 } => {
                // Bordo destro dell'editor: trascinandolo verso destra l'editor si allarga.
                let c = self.cols;
                let avail = (self.client_w - c.left - c.right).max(0.0);
                if avail <= 0.0 {
                    return None;
                }
                let w = (w0 + x - x0).max(MIN_EDITOR_W);
                let frac = (w / avail).clamp(0.15, 0.85);
                if (frac - self.editor_frac).abs() < 0.0005 {
                    return None;
                }
                self.editor_frac = frac;
                Some(true)
            }
            Drag::Split => {
                // Divisore del pannello diviso: la frazione si tiene già nei limiti delle colonne.
                use crate::entity::doc_tabs::{SPLIT_DIVIDER_W, split_columns, split_frac_at};
                let full = self.full_panel_rect()?;
                let (l, _, _) = split_columns(full, split_frac_at(full, x));
                let f = l.w / (full.w - SPLIT_DIVIDER_W).max(1.0);
                if (f - self.split_frac).abs() < 0.0005 {
                    return None;
                }
                self.split_frac = f;
                Some(false)
            }
            Drag::Row => self.row_drag_move(x, y),
            Drag::Rename => {
                if let Some(r) = self.renaming.as_mut() {
                    let p = r.caret_at(x);
                    r.edit.move_to(p, true);
                }
                Some(false)
            }
            Drag::Tab => {
                self.tab_drag_move(x, y);
                None
            }
            Drag::Preview => {
                self.editor.as_mut()?.preview_mouse_drag(x, y);
                Some(false)
            }
            Drag::TablePopup => {
                self.table_popup_drag(x, y);
                Some(false)
            }
            Drag::ImageZoom { off } => {
                let er = self.editor_rect()?;
                self.image.as_mut()?.slider_drag(er, x, off);
                Some(false)
            }
            Drag::ImagePan { last_x, last_y } => {
                self.image.as_mut()?.pan(x - last_x, y - last_y);
                self.drag = Drag::ImagePan { last_x: x, last_y: y };
                Some(false)
            }
            Drag::ImageBar { vertical, off } => {
                let er = self.editor_rect()?;
                self.image.as_mut()?.bar_drag(er, vertical, off, x, y);
                Some(false)
            }
            Drag::ImageMinimap => {
                let er = self.editor_rect()?;
                self.image.as_mut()?.minimap_drag(er, x, y);
                Some(false)
            }
            Drag::PdfZoom { off } => {
                let er = self.editor_rect()?;
                self.pdf.as_mut()?.slider_drag(er, x, off);
                Some(false)
            }
            Drag::PdfPan { last_x, last_y } => {
                self.pdf.as_mut()?.pan(x - last_x, y - last_y);
                self.drag = Drag::PdfPan { last_x: x, last_y: y };
                Some(false)
            }
            Drag::PdfBar { vertical, off } => {
                let er = self.editor_rect()?;
                self.pdf.as_mut()?.bar_drag(er, vertical, off, x, y);
                Some(false)
            }
            Drag::None => {
                // Con Ctrl premuto la parola sotto il mouse può diventare un link.
                let link = self.ctrl_link_update();
                let card = self.prompt_card_move(x, y);
                let k = self.hover_key_at(x, y);
                if k == self.hover_key && !link && !card {
                    return None;
                }
                self.hover_key = k;
                Some(false)
            }
        }
    }

    /// Il mouse è uscito dalla finestra: toglie gli effetti hover. true = ridisegnare.
    pub fn mouse_leave(&mut self) -> bool {
        self.hover = None;
        let link = self.ctrl_link.take().is_some_and(|l| l.target.is_some());
        (std::mem::replace(&mut self.hover_key, 0) != 0) | link | self.prompt_card_leave()
    }

    /// Fine trascinamento. `Some(true)` = larghezza cambiata o file aperto (salvare la config e
    /// relayout).
    pub fn mouse_up(&mut self) -> Option<bool> {
        let d = std::mem::replace(&mut self.drag, Drag::None);
        if d == Drag::None {
            return None;
        }
        let mut opened = d == Drag::Row && self.finish_row_drag();
        if d == Drag::Preview
            && let Some(e) = self.editor.as_mut()
            && let Some(f) = e.preview_mouse_up()
        {
            match f {
                preview::Follow::Local(t) => self.open_local_target(&t),
                preview::Follow::Picture(req, name) => self.open_picture(&req, &name),
                preview::Follow::Url(_) => {}
            }
            opened = true;
        }
        if let Some(f) = self.editor.as_mut().and_then(|e| e.form.as_deref_mut()) {
            f.mouse_up();
        }
        if let Some(p) = self.editor.as_mut().and_then(|e| e.sql.as_deref_mut()) {
            p.mouse_up();
        }
        self.schema.end_drag();
        self.sql_sessions.end_drag();
        if let Some(w) = self.win {
            w.release_mouse();
        }
        Some(opened || matches!(d, Drag::Resize { .. }))
    }

    /// Rotella orizzontale (touchpad, inclinazione): `delta` come Maiusc+rotella.
    pub fn hwheel(&mut self, x: f32, y: f32, delta: i32) -> bool {
        if !self.visible || !self.own(x, y) || self.strip_hit(x, y).is_some() {
            return false;
        }
        if self.wheel_other(x, y, delta, true) {
            return true;
        }
        if self.table_popup_wheel(x, y, delta, true) || self.prompt_card_wheel(x, y, 0) {
            return true;
        }
        if self.editor_rect().is_some_and(|r| r.contains(x, y)) {
            self.wheel_in_editor(x, y, delta, true, false);
            return true;
        }
        false
    }

    /// Rotella (coordinate client in DIP). Restituisce true se l'ha gestita.
    pub fn wheel(&mut self, x: f32, y: f32, delta: i32) -> bool {
        if !self.visible || !self.own(x, y) {
            return false;
        }
        if self.table_popup_wheel(x, y, delta, mods().shift) || self.prompt_card_wheel(x, y, delta) {
            return true;
        }
        if self.wheel_other(x, y, delta, mods().shift) {
            return true;
        }
        if self.strip_hit(x, y).is_some() {
            return true;
        }
        if self.schema_wheel(x, y, delta) {
            return true;
        }
        if self.editor_rect().is_some_and(|r| r.contains(x, y)) {
            let m = mods();
            self.wheel_in_editor(x, y, delta, m.shift, m.ctrl && !m.shift);
            return true;
        }
        self.wheel_side(x, y, delta)
    }

    /// Rotella sulla colonna dell'altro gruppo del pannello diviso: scorre il suo documento senza
    /// renderlo attivo. true se il punto è di quella colonna.
    fn wheel_other(&mut self, x: f32, y: f32, delta: i32, shift: bool) -> bool {
        if !self.in_other(x, y) {
            return false;
        }
        self.drawing_other = true;
        self.with_other(|s| {
            if s.editor_rect().is_some_and(|r| r.contains(x, y)) {
                s.wheel_in_editor(x, y, delta, shift, mods().ctrl && !shift);
            }
        });
        self.drawing_other = false;
        true
    }

    /// Se il punto è sulla barra delle tab dell'altro gruppo del pannello diviso, lo rende attivo
    /// (click centrale, menu della tab).
    fn strip_of_other(&mut self, x: f32, y: f32) {
        if self.with_other(|s| s.strip_hit(x, y)).flatten().is_some() {
            self.focus_other();
        }
    }

    /// Rotella sull'area dell'editor (immagine, diff, SQL, testo, anteprima). `zoom_ctrl`:
    /// `Ctrl+rotella` sull'immagine zooma attorno al puntatore invece di scorrere.
    fn wheel_in_editor(&mut self, x: f32, y: f32, delta: i32, shift: bool, zoom_ctrl: bool) {
        {
            if let Some(v) = &mut self.image {
                if zoom_ctrl {
                    v.zoom_wheel(x, y, delta);
                } else {
                    v.wheel(delta, shift);
                }
                return;
            }
            if let Some(v) = &mut self.pdf {
                if zoom_ctrl {
                    v.zoom_wheel(x, y, delta);
                } else {
                    v.wheel(delta, shift);
                }
                return;
            }
            if let Some(v) = &mut self.diff {
                v.wheel(delta, shift);
                return;
            }
            if let Some(e) = &mut self.editor {
                if e.is_prompt_console() && e.prompt_wheel(x, y, delta, shift) {
                    return;
                }
                if e.sql.as_deref_mut().is_some_and(|p| p.wheel(x, y, delta, shift)) {
                    return;
                }
                e.wheel(x, y, delta, shift);
            }
        }
    }

    /// Rotella su git, sessioni o albero.
    fn wheel_side(&mut self, x: f32, y: f32, delta: i32) -> bool {
        let gr = self.git_rect();
        if gr.contains(x, y) {
            if let Some(g) = &mut self.git {
                g.wheel(gr, delta);
            }
            return true;
        }
        let sr = self.sessions_rect();
        if sr.contains(x, y) {
            self.sessions.wheel(sr, delta);
            return true;
        }
        let rows = self.visible_rows();
        self.tree.scroll_by(-(delta as isize) / 40, rows);
        true
    }

    // ---------- tastiera ----------

    /// Formatta il documento o la selezione nell'editor aperto (`format-document`).
    pub fn format_doc(&mut self) {
        if let Some(e) = self.editor.as_mut() {
            e.format_doc();
        }
    }

    /// Tasto (`WM_KEYDOWN`) con l'editor attivo. `None` = non è dell'editor;
    /// `Some(true)` = gestito (scartare il `WM_CHAR`); `Some(false)` = il carattere arriverà
    /// con `WM_CHAR` e va passato a [`Explorer::char_unit`].
    pub fn key(&mut self, vk: u16) -> Option<bool> {
        // Rinomina in linea: un campo di testo completo. Invio conferma, Esc o click fuori
        // annullano; gli altri tasti vanno al campo (selezione, frecce, appunti, cancellazione).
        if self.renaming.is_some() {
            let m = mods();
            return self.rename_key(vk, m.ctrl && !m.alt, m.shift);
        }
        // Filtro di una cartella dell'explorer del database in scrittura.
        if let Some(r) = self.schema_filter_key(vk) {
            return Some(r);
        }
        // Riga di creazione nell'albero: Invio conferma, Esc annulla, Backspace cancella.
        if self.creating.is_some() {
            match vk {
                0x0D => self.commit_create(),
                0x1B => self.creating = None,
                0x08 => {
                    if let Some(c) = &mut self.creating {
                        c.name.pop();
                    }
                }
                0x23..=0x28 | 0x2E => {}
                _ => return Some(false),
            }
            return Some(true);
        }
        if let Some(r) = self.tree_shortcut(vk) {
            return Some(r);
        }
        if !self.focus_editor() {
            return None;
        }
        // Popup della struttura di una tabella: Esc, Ctrl+C, scorrimento, Indietro.
        if let Some(r) = self.table_popup_key(vk) {
            return Some(r);
        }
        if let Some(r) = self.prompt_card_key(vk) {
            return Some(r);
        }
        let m = mods();
        // Editor in caricamento (apertura o riapertura con codifica): solo chiusura e uscita.
        if self.image.is_none() && self.pdf.is_none() && self.diff.is_none() && self.editor.as_ref().is_some_and(Editor::is_loading) {
            let e = self.editor.as_mut()?;
            return match e.key(vk, m.ctrl, m.shift, m.alt) {
                KeyOut::Pass => None,
                KeyOut::Char => Some(false),
                KeyOut::Close => {
                    self.close();
                    Some(true)
                }
                KeyOut::Blur => {
                    self.blur();
                    Some(true)
                }
                _ => {
                    self.completion_after_key(vk);
                    Some(true)
                }
            };
        }
        // Lista del completamento SQL aperta: frecce, Tab/Invio, Esc.
        if let Some(r) = self.completion_key(vk, m.ctrl || m.alt) {
            return r;
        }
        let out = if let Some(v) = &mut self.image {
            v.key(vk, m.ctrl, m.shift, m.alt)
        } else if let Some(v) = &mut self.pdf {
            v.key(vk, m.ctrl, m.shift, m.alt)
        } else if let Some(v) = &mut self.diff {
            v.key(vk, m.ctrl, m.shift, m.alt)
        } else {
            let e = self.editor.as_mut()?;
            // Griglia dei risultati SQL attiva: frecce, Ctrl+C, Esc; Ctrl+Invio esegue ancora, le
            // altre scorciatoie con Ctrl (salva, chiudi, prefix) vanno all'editor, il resto si ignora.
            if let Some(p) = e.sql.as_deref_mut()
                && p.grid_focus
                && !(m.ctrl && vk == 0x0D)
            {
                if let Some(out) = p.key(vk, m.ctrl, m.shift) {
                    self.sql_out(out);
                    return Some(true);
                }
                // Filtro rapido attivo: il carattere arriva con `WM_CHAR`.
                if p.wants_chars() && !m.ctrl && !m.alt {
                    return Some(false);
                }
                if !m.ctrl || m.alt {
                    return Some(true);
                }
            }
            // Pannello impostazioni della finestra del prompt: cattura i tasti.
            if let Some((out, ops)) = e.prompt_settings_key(vk, m.ctrl, m.shift, m.alt) {
                self.prompt_out.extend(ops);
                out
            // Piano a passi o libreria dei prompt con il fuoco: i tasti vanno ai loro campi.
            } else if let Some((out, ops)) = e.prompt_microplan_key(vk, m.ctrl, m.shift, m.alt) {
                self.prompt_out.extend(ops);
                out
            } else if let Some((out, ops)) = e.prompt_library_key(vk, m.ctrl, m.shift, m.alt) {
                self.prompt_out.extend(ops);
                out
            } else {
                let prompt_done = if e.prompt.is_some() && e.editing() {
                    e.prompt_typing(|e| prompt_view::template_sections::prompt_key(e, vk, m.ctrl, m.shift, m.alt))
                } else {
                    false
                };
                if prompt_done {
                    KeyOut::Done
                } else {
                    match e.form_parts() {
                        Some((form, buf)) => form.key(vk, m.ctrl, m.shift, m.alt, buf),
                        None => e.prompt_typing(|e| e.key(vk, m.ctrl, m.shift, m.alt)),
                    }
                }
            }
        };
        match out {
            KeyOut::Pass => None,
            KeyOut::Done => {
                self.completion_after_key(vk);
                Some(true)
            }
            KeyOut::Char => Some(false),
            KeyOut::Save => {
                self.save();
                Some(true)
            }
            KeyOut::Close => {
                self.close();
                Some(true)
            }
            KeyOut::Blur => {
                self.blur();
                Some(true)
            }
            KeyOut::RunSql { all } => {
                self.sql_run(all);
                Some(true)
            }
            KeyOut::Send => {
                // Ctrl+Invio nel Sorgente: Modulo sulla richiesta sotto il cursore, poi invio.
                let e = self.editor.as_mut()?;
                let i = crate::entity::http_file::request_at_line(&e.buf.text(), e.buf.cursor.line);
                e.button(Btn::Mode(Mode::Form));
                let (path, root) = (e.path.clone(), e.root.clone());
                let console = e.console;
                let form = e.form.get_or_insert_with(|| Box::new(api_form::ApiForm::new(&path, root.as_deref()).for_console(console)));
                form.select(&e.buf, i);
                form.send(&mut e.buf);
                Some(true)
            }
        }
    }

    /// Tasto nel campo della rinomina in linea, con i modificatori espliciti (per i test e per
    /// [`Explorer::key`]).
    fn rename_key(&mut self, vk: u16, ctrl: bool, shift: bool) -> Option<bool> {
        if self.renaming.is_none() {
            return None;
        }
        if vk == 0x0D {
            self.commit_rename_entry();
            return Some(true);
        }
        if vk == 0x1B {
            self.renaming = None;
            return Some(true);
        }
        let r = self.renaming.as_mut()?;
        let out = r.edit.key(vk, ctrl, shift);
        Some(out != EditKey::Char)
    }

    /// Unità UTF-16 di `WM_CHAR`. Restituisce true se l'ha presa l'editor.
    pub fn char_unit(&mut self, unit: u16) -> bool {
        // Rinomina in linea: scrivere sostituisce la selezione.
        if let Some(r) = &mut self.renaming {
            if let Some(ch) = char::from_u32(unit as u32)
                && !ch.is_control()
            {
                r.edit.char(ch);
            }
            return true;
        }
        if self.sql_sessions.filtering() {
            if let Some(ch) = char::from_u32(unit as u32) {
                self.sql_sessions.filter_char(ch);
            }
            return true;
        }
        if self.schema.filtering() {
            if let Some(ch) = char::from_u32(unit as u32) {
                self.schema.filter_char(ch);
            }
            return true;
        }
        // Riga di creazione: il carattere va nel nome.
        if let Some(c) = &mut self.creating {
            if let Some(ch) = char::from_u32(unit as u32)
                && !ch.is_control()
            {
                c.name.push(ch);
            }
            return true;
        }
        if !self.focus_editor() {
            return false;
        }
        // Nel visualizzatore di immagini, nel PDF e nel diff i caratteri non hanno destinazione.
        if self.image.is_some() || self.pdf.is_some() || self.diff.is_some() {
            return true;
        }
        if let Some(e) = &mut self.editor {
            if e.prompt_settings_char(unit) {
                return true;
            }
            if e.prompt_microplan_char(unit) {
                return true;
            }
            if e.prompt_library_char(unit) {
                return true;
            }
            if let Some(p) = e.sql.as_deref_mut()
                && p.grid_focus
            {
                p.char_unit(unit);
                return true;
            }
            match e.form_parts() {
                Some((form, _)) => form.char_unit(unit),
                None => e.prompt_typing(|e| e.char_unit(unit)),
            }
        }
        self.completion_after_char(unit);
        true
    }

    // ---------- file ----------

    /// Chiede se salvare le modifiche del documento a vista. false = l'utente ha annullato.
    pub fn confirm_discard(&mut self) -> bool {
        let (win, theme) = (self.win, self.theme);
        self.editor.as_mut().is_none_or(|e| confirm_editor(win, theme, e))
    }

    /// Apre `path` in una tab (visualizzatore per le immagini): se è già aperto passa alla sua
    /// tab, altrimenti ne aggiunge una dopo quella a vista (le altre restano aperte).
    fn open(&mut self, path: &Path) {
        self.open_start(path);
        #[cfg(test)]
        self.wait_loads();
    }

    /// Prima metà di [`Explorer::open`]: aggiunge la tab e avvia il caricamento in background.
    pub(super) fn open_start(&mut self, path: &Path) {
        if self.reveal_tab(&TabKey::file(path)) {
            return;
        }
        if pdf::is_pdf(path) {
            let waker = self.wake_handle();
            let mut v = PdfViewer::open(path, waker);
            if let Some(memory) = self.pdf_memory.get(&pdf_key(path)) {
                v.set_restore(memory.scroll_x, memory.scroll_y, memory.page);
            }
            self.push_tab(Doc::Pdf(v));
            return;
        }
        if image::is_image(path) {
            self.push_tab(Doc::Image(ImageViewer::open(path)));
            return;
        }
        let id = self.loads.next_id();
        let mut e = Editor::loading(path, self.default_encoding, id);
        e.root = Some(self.tree.root.clone()).filter(|r| !r.as_os_str().is_empty());
        let lang = e.lang;
        let job = file_load::EditorJob {
            id,
            path: path.to_path_buf(),
            default: self.default_encoding,
            forced: self.file_encoding(path),
            reopen: None,
            lang,
        };
        self.push_tab(Doc::Editor(Box::new(e)));
        self.spawn_editor_load(job);
    }

    /// Vista diff di un file toccato (click sulla sezione MODIFICHE): sola lettura, in una tab
    /// sua (se è già aperta si rilegge, alla stessa altezza). Un click sull'albero apre invece il
    /// file normale.
    fn open_diff(&mut self, path: &Path) {
        self.open_diff_start(path);
        #[cfg(test)]
        self.wait_loads();
    }

    /// Prima metà di [`Explorer::open_diff`]: la tab compare in caricamento, il diff si prepara
    /// in background.
    pub(super) fn open_diff_start(&mut self, path: &Path) {
        let (enc, forced) = (self.default_encoding(), self.file_encoding(path));
        if self.reveal_tab(&TabKey::diff(path)) {
            let mut job = None;
            if let Some(d) = self.diff.as_mut().filter(|d| rules_same(&d.path, path)) {
                let y = d.scroll();
                if !d.is_loading() {
                    let id = self.loads.next_id();
                    d.start_loading(id);
                    job = Some(file_load::DiffJob { id, path: path.to_path_buf(), default: enc, forced });
                }
                d.set_scroll(y);
            }
            if let Some(job) = job {
                self.spawn_diff_load(job);
            }
            return;
        }
        let id = self.loads.next_id();
        self.push_tab(Doc::Diff(DiffView::loading(path, id)));
        self.spawn_diff_load(file_load::DiffJob { id, path: path.to_path_buf(), default: enc, forced });
    }

    /// Chiude la tab a vista (salva/scarta/annulla se modificata; per le console Salva come
    /// file/Scarta/Annulla) e mostra la vicina.
    fn close(&mut self) {
        if self.editor.as_ref().is_some_and(|e| e.is_prompt_console()) {
            self.park_prompt_console();
            return;
        }
        if self.editor.as_ref().is_some_and(|e| e.console.is_some()) {
            if !self.close_console() {
                return;
            }
        } else if !self.confirm_discard() {
            return;
        }
        self.drop_active_tab();
        self.normalize_split();
        self.blur();
        if self.editor_open() {
            self.focus = true;
        }
        self.drag = Drag::None;
    }

    fn save(&mut self) {
        let Some(e) = &mut self.editor else { return };
        if e.is_prompt_console() {
            // Con un `.prompt.md` collegato il control scrive il «Prima» nel file (#176).
            self.prompt_out.push(prompt_view::PromptOut::SaveFile);
            return;
        }
        if e.console.is_some() {
            self.save_console();
            return;
        }
        if e.is_loading() {
            return;
        }
        if let Err(err) = e.save()
            && !err.is_empty()
        {
            message(self.win, self.theme, &err, MessageKind::Error);
        }
    }

    /// Menu delle codifiche (click sull'etichetta nella barra di stato dell'editor).
    fn encoding_menu(&self) -> Menu {
        use crate::entity::text::encoding::Encoding;
        let cur = self.editor.as_ref().map(|e| e.encoding());
        let list = |base: u32| -> Vec<MenuItem> {
            Encoding::all()
                .iter()
                .enumerate()
                .map(|(i, e)| {
                    let label = if Some(*e) == cur { format!("{}  ✓", e.label()) } else { e.label().to_string() };
                    MenuItem::new(base + i as u32, &label)
                })
                .collect()
        };
        Menu {
            items: vec![
                MenuItem::sub("Riapri con codifica", list(ENC_MENU_ID)),
                MenuItem::sub("Salva con codifica", list(ENC_MENU_ID + ENC_SAVE)),
            ],
        }
    }

    /// Voce scelta nel menu delle codifiche. false = l'id non è di quel menu.
    fn encoding_menu_chosen(&mut self, id: u32) -> bool {
        use crate::entity::text::encoding::Encoding;
        let Some(off) = id.checked_sub(ENC_MENU_ID).filter(|o| *o < 2 * ENC_SAVE) else { return false };
        let (save, i) = (off >= ENC_SAVE, (off % ENC_SAVE) as usize);
        let Some(&enc) = Encoding::all().get(i) else { return true };
        let (win, theme) = (self.win, self.theme);
        let default = self.default_encoding;
        if save {
            let saved = {
                let Some(e) = self.editor.as_mut() else { return true };
                if !e.encoding_menu_enabled() {
                    return true;
                }
                let res = e.save_with_auto(enc, default);
                (res, e.path.clone())
            };
            match saved {
                (Ok(auto), path) => {
                    let keep = (auto != Some(enc)).then_some(enc);
                    let key = crate::entity::workspace_settings::norm_path(&path.to_string_lossy());
                    match keep {
                        Some(k) => self.file_encodings.insert(key, k),
                        None => self.file_encodings.remove(&key),
                    };
                    self.encoding_choice = Some((path, keep));
                }
                (Err(err), _) if !err.is_empty() => {
                    message(win, theme, &err, MessageKind::Error);
                }
                (Err(_), _) => {}
            }
            self.focus = true;
            return true;
        }
        let (path, lang) = {
            let Some(e) = self.editor.as_mut() else { return true };
            if !e.encoding_menu_enabled() {
                return true;
            }
            e.commit_form();
            if e.modified() {
                let name = e.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                let q = crate::entity::i18n::fill("«{}» è stato modificato: riaprendolo con {} le modifiche si perdono.\n\nContinuare?", &[&name, enc.label()]);
                if message(win, theme, &q, MessageKind::YesNo) != Answer::Yes {
                    return true;
                }
            }
            (e.path.clone(), e.lang)
        };
        let id = self.loads.next_id();
        let job = file_load::EditorJob { id, path, default, forced: None, reopen: Some(enc), lang };
        if self.editor.as_mut().is_some_and(|e| e.start_reopen(id)) {
            self.spawn_editor_load(job);
            #[cfg(test)]
            self.wait_loads();
        }
        self.focus = true;
        true
    }

    // ---------- console momentanee ----------

    /// Apre una console nuova (REST, SOAP o SQL) in memoria, senza file, in una tab nuova. Le
    /// variabili e gli ambienti si cercano nella cartella del workspace; senza workspace nella
    /// cartella utente. Il pannello va reso visibile da chi chiama.
    pub fn open_console(&mut self, kind: crate::entity::console::ConsoleKind) {
        use crate::entity::console::ConsoleKind;
        let c = self.console_numbers.next(kind);
        let dir = if self.tree.root.as_os_str().is_empty() {
            std::env::var_os("USERPROFILE").map(PathBuf::from).unwrap_or_default()
        } else {
            self.tree.root.clone()
        };
        let text = match kind {
            ConsoleKind::Rest => api_form::template(false),
            ConsoleKind::Soap => api_form::template(true),
            ConsoleKind::Sql => "",
            ConsoleKind::Prompt => "",
        };
        let mut e = Editor::console(c, &dir, text);
        e.root = Some(dir).filter(|r| !r.as_os_str().is_empty());
        self.push_tab(Doc::Editor(Box::new(e)));
    }

    /// Console aperte (in una tab, a vista o no, e quelle messe via), con titolo, modificata
    /// sì/no e a vista sì/no, nell'ordine di apertura.
    pub fn console_list(&self) -> Vec<(crate::entity::console::Console, bool, bool)> {
        let mut out: Vec<_> = self.consoles.iter().filter_map(|e| Some((e.console?, e.modified(), false))).collect();
        for p in &self.parked {
            if let Doc::Editor(e) = &p.doc
                && let Some(c) = e.console
            {
                out.push((c, e.modified(), false));
            }
        }
        if let Some(c) = self.editor.as_ref().and_then(|e| e.console) {
            out.push((c, self.editor.as_ref().is_some_and(Editor::modified), true));
        }
        // Altro gruppo del pannello diviso: la sua console a vista è a vista anche lei.
        if let Some(g) = &self.other {
            let shown = g.editor.iter().map(|e| (e, true));
            let parked = g.parked.iter().filter_map(|p| match &p.doc {
                Doc::Editor(e) => Some((&**e, false)),
                _ => None,
            });
            for (e, vis) in shown.chain(parked) {
                if let Some(c) = e.console {
                    out.push((c, e.modified(), vis));
                }
            }
        }
        out.extend(self.floating_consoles());
        out.sort_by_key(|(c, _, _)| (c.kind as u8, c.n));
        out
    }

    /// Riporta a vista la console `c` (dal menu «Strumenti»): la sua tab, o una tab nuova se era
    /// stata messa via. Il pannello va reso visibile da chi chiama.
    pub fn show_console(&mut self, c: crate::entity::console::Console) {
        let is_c = |e: &Editor| e.console == Some(c);
        if self.raise_floating_console(c) {
            return;
        }
        if self.other.as_ref().is_some_and(|g| g.editor.as_ref().is_some_and(is_c) || g.parked.iter().any(|p| matches!(&p.doc, Doc::Editor(e) if is_c(e)))) {
            self.focus_other();
        }
        if self.editor.as_ref().is_some_and(|e| e.console == Some(c)) {
            self.focus = true;
            return;
        }
        let parked = self.parked.iter().find(|p| matches!(&p.doc, Doc::Editor(e) if e.console == Some(c))).map(|p| p.key.clone());
        if let Some(k) = parked {
            self.reveal_tab(&k);
            return;
        }
        let Some(i) = self.consoles.iter().position(|e| e.console == Some(c)) else { return };
        let e = self.consoles.remove(i);
        self.push_tab(Doc::Editor(Box::new(e)));
    }

    // ---------- finestra del prompt (#137) ----------

    /// Console del tipo `kind` già aperta o messa via (la finestra del prompt è unica).
    pub fn find_console_kind(&self, kind: crate::entity::console::ConsoleKind) -> Option<crate::entity::console::Console> {
        let is = |e: &Editor| e.console.is_some_and(|c| c.kind == kind);
        if let Some(e) = self.editor.as_ref().filter(|e| is(e)) {
            return e.console;
        }
        if let Some(c) = self.parked.iter().find_map(|p| match &p.doc {
            Doc::Editor(e) if is(e) => e.console,
            _ => None,
        }) {
            return Some(c);
        }
        if let Some(c) = self.consoles.iter().find(|e| is(e)).and_then(|e| e.console) {
            return Some(c);
        }
        if let Some(g) = &self.other {
            if let Some(e) = g.editor.as_ref().filter(|e| is(e)) {
                return e.console;
            }
            if let Some(c) = g.parked.iter().find_map(|p| match &p.doc {
                Doc::Editor(e) if is(e) => e.console,
                _ => None,
            }) {
                return Some(c);
            }
        }
        for f in &self.floats {
            if let Some(e) = f.group.editor.as_ref().filter(|e| is(e)) {
                return e.console;
            }
            if let Some(c) = f.group.parked.iter().find_map(|p| match &p.doc {
                Doc::Editor(e) if is(e) => e.console,
                _ => None,
            }) {
                return Some(c);
            }
        }
        None
    }

    /// Esegue `f` sull'editor della console `c` (anche in una tab messa via o in una finestra
    /// staccata). `None` se la console non esiste.
    fn with_console_mut<R>(&mut self, c: crate::entity::console::Console, f: impl FnOnce(&mut Editor) -> R) -> Option<R> {
        if let Some(e) = self.editor.as_mut().filter(|e| e.console == Some(c)) {
            return Some(f(e));
        }
        for p in &mut self.parked {
            if let Doc::Editor(e) = &mut p.doc
                && e.console == Some(c)
            {
                return Some(f(e));
            }
        }
        for e in &mut self.consoles {
            if e.console == Some(c) {
                return Some(f(e));
            }
        }
        if let Some(g) = self.other.as_deref_mut() {
            if let Some(e) = g.editor.as_mut().filter(|e| e.console == Some(c)) {
                return Some(f(e));
            }
            for p in &mut g.parked {
                if let Doc::Editor(e) = &mut p.doc
                    && e.console == Some(c)
                {
                    return Some(f(e));
                }
            }
        }
        for fl in &mut self.floats {
            if let Some(e) = fl.group.editor.as_mut().filter(|e| e.console == Some(c)) {
                return Some(f(e));
            }
            for p in &mut fl.group.parked {
                if let Doc::Editor(e) = &mut p.doc
                    && e.console == Some(c)
                {
                    return Some(f(e));
                }
            }
        }
        None
    }

    /// Applica `f` a ogni editor della finestra del prompt (normalmente uno solo) in tutte le
    /// collocazioni: tab attiva, parcheggiata, altro gruppo, console messe via e finestre staccate.
    fn each_prompt_editor_mut(&mut self, mut f: impl FnMut(&mut Editor)) {
        let mut run = |e: &mut Editor| {
            if e.prompt.is_some() {
                f(e);
            }
        };
        if let Some(e) = self.editor.as_mut() {
            run(e);
        }
        for p in &mut self.parked {
            if let Doc::Editor(e) = &mut p.doc {
                run(e);
            }
        }
        for e in &mut self.consoles {
            run(e);
        }
        if let Some(g) = self.other.as_deref_mut() {
            if let Some(e) = g.editor.as_mut() {
                run(e);
            }
            for p in &mut g.parked {
                if let Doc::Editor(e) = &mut p.doc {
                    run(e);
                }
            }
        }
        for fl in &mut self.floats {
            if let Some(e) = fl.group.editor.as_mut() {
                run(e);
            }
            for p in &mut fl.group.parked {
                if let Doc::Editor(e) = &mut p.doc {
                    run(e);
                }
            }
        }
    }

    /// Vero se la finestra del prompt è aperta in una tab (a vista o messa via, anche in una
    /// finestra staccata), non se è stata chiusa fra le console messe via.
    pub fn prompt_window_open(&self) -> bool {
        let is = |e: &Editor| e.console.is_some_and(|c| c.kind == crate::entity::console::ConsoleKind::Prompt);
        let group_has = |g: &Group| {
            g.editor.as_ref().is_some_and(is)
                || g.parked.iter().any(|p| matches!(&p.doc, Doc::Editor(e) if is(e)))
        };
        self.editor.as_ref().is_some_and(is)
            || self.parked.iter().any(|p| matches!(&p.doc, Doc::Editor(e) if is(e)))
            || self.other.as_ref().is_some_and(|g| group_has(g))
            || self.floats.iter().any(|f| group_has(&f.group))
    }

    /// Fotografia del testo della finestra del prompt e degli intervalli incollati, per
    /// l'analisi del control (debounce in `control/app/prompt_glue.rs`).
    pub fn prompt_snapshot(&mut self) -> Option<PromptSnapshot> {
        let c = self.find_console_kind(crate::entity::console::ConsoleKind::Prompt)?;
        self.with_console_mut(c, |e| {
            let text = e.buf.text();
            let version = e.buf.version;
            let cursor = prompt_view::pos_to_byte(&text, e.buf.cursor);
            let p = e.prompt.as_deref_mut()?;
            p.sync_text(&text);
            Some(PromptSnapshot {
                console: c,
                version,
                text,
                cursor,
                pasted: p.pasted().to_vec(),
                copies: p.copies().to_vec(),
                analyzed_version: p.analyzed_version(),
                after: p.analysis.after.clone(),
                template_used: p.has_used_template(),
            })
        })
        .flatten()
    }

    /// Azzera lo stato dei template del «Prima» della finestra `c` (invio, «Scarta bozza»).
    pub fn clear_prompt_templates(&mut self, c: crate::entity::console::Console) {
        let _ = self.with_console_mut(c, |e| {
            if let Some(p) = e.prompt.as_deref_mut() {
                p.clear_templates();
            }
        });
        if self.editor.as_ref().is_some_and(|e| e.prompt.is_some()) {
            self.close_completion();
        }
    }

    /// Termini da completare nel «Prima» della finestra `c`. Con un elenco diverso la lista
    /// aperta si ricalcola subito (le voci potrebbero essere di un'altra sessione, o essere
    /// arrivate mentre si scriveva il prefisso).
    pub fn set_prompt_terms(&mut self, c: crate::entity::console::Console, terms: Vec<(String, String)>) {
        let changed = self.with_console_mut(c, |e| e.prompt.as_deref_mut().is_some_and(|p| p.set_terms(terms)));
        if changed == Some(true) {
            if self.editor.as_ref().is_some_and(|e| e.prompt.is_some()) {
                self.refresh_completion();
            } else {
                self.close_completion();
            }
        }
    }

    /// Applica l'analisi alla finestra del prompt `c` (solo se esiste ancora).
    pub fn set_prompt_analysis(&mut self, c: crate::entity::console::Console, analysis: PromptAnalysis, version: u64) -> bool {
        self.with_console_mut(c, |e| {
            if let Some(p) = e.prompt.as_deref_mut() {
                p.apply_analysis(analysis, version);
                true
            } else {
                false
            }
        })
        .unwrap_or(false)
    }

    /// Esegue un'azione dell'intestazione del «Prima» (pulsante o menu «⋯»): gli effetti tornano
    /// in [`PromptOut`] come per un click sulla vista.
    pub fn prompt_header_action(&mut self, action: HeaderAction) {
        let Some(c) = self.find_console_kind(crate::entity::console::ConsoleKind::Prompt) else { return };
        let outs = self
            .with_console_mut(c, |e| e.prompt.as_deref_mut().map(|p| p.header_action(action)))
            .flatten()
            .unwrap_or_default();
        self.prompt_out.extend(outs);
    }

    /// File a vista nell'editor (non una console): «questo file» nel prompt.
    pub fn shown_file(&self) -> Option<&Path> {
        let e = self.editor.as_ref()?;
        (e.console.is_none() && !e.path.as_os_str().is_empty()).then_some(e.path.as_path())
    }

    /// Selezione del documento aperto su `path` (vuota senza selezione), a vista o in una tab
    /// messa via; `None` se il file non è aperto. Per `{{file}}` e `{{selection}}` del prompt.
    pub fn document_selection(&self, path: &Path) -> Option<String> {
        self.open_document(path).map(Editor::selection_text)
    }

    /// Documento aperto su `path`, a vista, in una tab messa via o in una finestra staccata.
    fn open_document(&self, path: &Path) -> Option<&Editor> {
        fn parked(list: &[Parked]) -> impl Iterator<Item = &Editor> {
            list.iter().filter_map(|p| match &p.doc {
                Doc::Editor(e) => Some(&**e),
                _ => None,
            })
        }
        let other = self.other.iter().flat_map(|g| g.editor.iter().chain(parked(&g.parked)));
        let floats = self.floats.iter().flat_map(|f| f.group.editor.iter().chain(parked(&f.group.parked)));
        self.editor
            .iter()
            .chain(parked(&self.parked))
            .chain(other)
            .chain(floats)
            .find(|e| e.console.is_none() && e.path.as_path() == path)
    }

    /// Aggiunge `text` in fondo al «Prima» della finestra `c`, segnato come incollato, senza
    /// toccare ciò che c'è già (incolla lungo #139).
    pub fn append_prompt_pasted(&mut self, c: crate::entity::console::Console, text: &str) -> bool {
        let text = text.replace("\r\n", "\n").replace('\r', "\n");
        self.with_console_mut(c, |e| {
            if e.prompt.is_none() {
                return false;
            }
            let mut all = e.buf.text();
            all.truncate(all.trim_end().len());
            if !all.is_empty() {
                all.push_str("\n\n");
            }
            let start = all.len();
            all.push_str(&text);
            e.buf.set_text(&all);
            if let Some(p) = e.prompt.as_deref_mut() {
                p.sync_text(&all);
                p.add_pasted(start..all.len());
            }
            true
        })
        .unwrap_or(false)
    }

    /// Cambia il «Prima» della finestra del prompt `c` in un solo passo di annulla (`Ctrl+Z`),
    /// tenendo gli intervalli incollati e il cursore dov'era (spostato solo se la modifica lo
    /// precede): correzione meccanica di una nota (#189, #206).
    pub fn edit_prompt_text(&mut self, c: crate::entity::console::Console, text: &str) -> bool {
        self.with_console_mut(c, |e| {
            if e.prompt.is_none() {
                return false;
            }
            let new = text.replace("\r\n", "\n").replace('\r', "\n");
            let old = e.buf.text();
            if old != new {
                let cursor = e.buf.cursor;
                let lines = e.buf.lines.len();
                let last_line = cursor.line.min(lines.saturating_sub(1));
                let old_offset = old
                    .split('\n')
                    .take(last_line)
                    .map(|l| l.len() + 1)
                    .sum::<usize>()
                    .saturating_add(cursor.col.min(e.buf.lines.get(last_line).map_or(0, String::len)));
                let new_offset = remap_offset(&old, &new, old_offset);
                e.buf.set_text(&new);
                let head = &new[..new_offset.min(new.len())];
                let line = head.matches('\n').count();
                let col = new_offset.min(new.len()) - head.rfind('\n').map_or(0, |i| i + 1);
                e.buf.move_to(crate::entity::text::buffer::Pos::new(line, col), false);
            }
            let text = e.buf.text();
            if let Some(p) = e.prompt.as_deref_mut() {
                p.sync_text(&text);
            }
            true
        })
        .unwrap_or(false)
    }

    /// Template del Prompt Cleaner usati nel «Prima» della finestra del prompt (#224).
    pub fn prompt_templates(&mut self) -> crate::entity::prompt::draft::DraftTemplates {
        let Some(c) = self.find_console_kind(crate::entity::console::ConsoleKind::Prompt) else {
            return Default::default();
        };
        self.with_console_mut(c, |e| e.prompt.as_ref().map(|p| p.template_draft()))
            .flatten()
            .unwrap_or_default()
    }

    /// Ripristina i template del Prompt Cleaner della finestra del prompt `c` dalla bozza (#224).
    pub fn set_prompt_templates(
        &mut self,
        c: crate::entity::console::Console,
        templates: &crate::entity::prompt::draft::DraftTemplates,
    ) {
        self.with_console_mut(c, |e| {
            if let Some(p) = e.prompt.as_deref_mut() {
                p.restore_templates(templates);
            }
        });
    }

    /// Sostituisce il testo della finestra del prompt `c` (es. incollato lungo #139) e azzera
    /// l'analisi; `all_pasted` segna l'intero testo come incollato per la segmentazione.
    pub fn set_prompt_text(&mut self, c: crate::entity::console::Console, text: &str, all_pasted: bool) -> bool {
        self.with_console_mut(c, |e| {
            if e.prompt.is_none() {
                return false;
            }
            e.replace_text(text, crate::entity::text::syntax::Lang::Plain);
            e.find = None;
            e.note = None;
            if let Some(p) = e.prompt.as_deref_mut() {
                p.reset_with_text(text, all_pasted);
            }
            true
        })
        .unwrap_or(false)
    }

    /// Etichetta della destinazione e possibilità di inviare nella vista del prompt.
    /// True se qualche vista è cambiata.
    /// Barra della destinazione (#184); true se è cambiata.
    pub fn set_prompt_bar(&mut self, shown: Option<BarShown>) -> bool {
        let mut changed = false;
        self.each_prompt_editor_mut(|e| {
            if let Some(p) = e.prompt.as_deref_mut() {
                changed |= p.bar.set(shown.clone());
            }
        });
        changed
    }

    /// Logo, stato e piantina della destinazione nel selettore; true se è cambiato qualcosa.
    pub fn set_prompt_look(&mut self, look: &TargetLook) -> bool {
        let mut changed = false;
        self.each_prompt_editor_mut(|e| {
            if let Some(p) = e.prompt.as_deref_mut() {
                changed |= p.set_look(look.clone());
            }
        });
        changed
    }

    /// Viste del prompt a vista in questa finestra (i documenti attivi dei due gruppi).
    fn shown_prompts(&self) -> impl Iterator<Item = &prompt_view::PromptView> {
        let other = self.other.as_deref().and_then(|g| g.editor.as_ref());
        self.editor.as_ref().into_iter().chain(other).filter_map(|e| e.prompt.as_deref()).filter(|_| self.visible)
    }

    /// La finestra del prompt si vede in questa finestra (non staccata né dietro un'altra tab).
    pub fn prompt_shown(&self) -> bool {
        self.shown_prompts().next().is_some()
    }

    /// Il pulsante «Invia» con il mouse sopra, nell'ultimo disegno.
    pub fn prompt_send_aim(&self) -> Option<Rect> {
        self.shown_prompts().find_map(|p| p.send_aim)
    }

    pub fn set_prompt_destination(&mut self, label: Option<String>, can_send: bool) -> bool {
        let mut changed = false;
        self.each_prompt_editor_mut(|e| {
            if let Some(p) = e.prompt.as_deref_mut() {
                changed |= p.set_destination(label.clone(), can_send);
            }
        });
        changed
    }

    /// Scelta ricordata di affiancare il «Dopo» come terza colonna (`config.toml`, #207); true
    /// se qualche vista è cambiata.
    pub fn set_prompt_after_pinned(&mut self, pinned: bool) -> bool {
        let mut changed = false;
        self.each_prompt_editor_mut(|e| {
            if let Some(p) = e.prompt.as_deref_mut() {
                changed |= p.set_after_pinned(pinned);
            }
        });
        changed
    }

    /// Scadenza della cache nella vista del prompt (testo, scaduta). True se è cambiata.
    pub fn set_prompt_cache(&mut self, label: Option<(String, bool)>) -> bool {
        let mut changed = false;
        self.each_prompt_editor_mut(|e| {
            if let Some(p) = e.prompt.as_deref_mut() {
                changed |= p.set_cache(label.clone());
            }
        });
        changed
    }

    /// Azioni chieste della finestra del prompt dall'ultimo evento.
    pub fn take_prompt_out(&mut self) -> Vec<prompt_view::PromptOut> {
        std::mem::take(&mut self.prompt_out)
    }

    /// Dati della scheda «Statistiche» nella finestra del prompt (#193).
    pub fn set_prompt_stats(&mut self, shown: Option<StatsShown>) -> bool {
        let mut changed = false;
        self.each_prompt_editor_mut(|e| {
            if let Some(p) = e.prompt.as_deref_mut() {
                changed |= p.stats.set(shown.clone());
            }
        });
        changed
    }

    /// Chiude la console della finestra del prompt mettendola via: il testo resta in memoria
    /// fino alla chiusura dell'app e si ritrova riaprendo la finestra (I-05.9).
    fn park_prompt_console(&mut self) {
        self.rekey();
        let Some(Doc::Editor(mut e)) = self.take_active() else { return };
        e.park();
        self.consoles.push(*e);
        if let Some(i) = self.tabs.active() {
            self.tabs.close(i);
        }
        self.show_tab_active();
        self.normalize_split();
        self.blur();
        if self.editor_open() {
            self.focus = true;
        }
        self.drag = Drag::None;
    }

    /// Prima di uscire dall'app: salva o scarta i file modificati delle tab e, se ci sono console
    /// modificate, chiede conferma (non si salvano fra un avvio e l'altro). false = annullato.
    pub fn confirm_quit(&mut self) -> bool {
        if !self.confirm_all() {
            return false;
        }
        let dirty: Vec<String> = self.console_list().into_iter().filter(|(_, modified, _)| *modified).map(|(c, _, _)| c.title()).collect();
        if dirty.is_empty() {
            return true;
        }
        let text = crate::entity::i18n::fill("Le console momentanee modificate andranno perse: {}.\n\nChiudere comunque?", &[&dirty.join(", ")]);
        message(self.win, self.theme, &text, MessageKind::YesNo) == Answer::Yes
    }

    /// «Salva» su una console: chiede se crearne un file o lasciarla momentanea.
    fn save_console(&mut self) {
        let Some(w) = self.win else { return };
        let t = self.theme;
        let colors = PromptColors { bg: t.mantle, fg: t.fg, muted: t.muted, field: t.surface, accent: t.accent, warn: t.warn, err: t.err };
        let text = crate::entity::i18n::tr("Questa console non è un file: il testo resta solo in memoria finché l'app è aperta.\n\nCrearne un file?");
        let pick = w.choose(text, &["Salva come file…", "Lascia momentanea"], colors);
        if crate::entity::console::save_wanted(pick) {
            self.console_save_as();
        }
    }

    /// Chiusura di una console: se è modificata chiede Salva come file / Scarta / Annulla.
    /// true = si può chiudere (salvata come file o scartata).
    fn close_console(&mut self) -> bool {
        use crate::entity::console::{CloseChoice, close_choice};
        let Some(e) = self.editor.as_mut() else { return true };
        e.commit_form();
        let (win, t) = (self.win, self.theme);
        let title = e.console.map(|c| c.title()).unwrap_or_default();
        let choice = close_choice(e.modified(), || {
            let Some(w) = win else { return CloseChoice::Cancel };
            let colors = PromptColors { bg: t.mantle, fg: t.fg, muted: t.muted, field: t.surface, accent: t.accent, warn: t.warn, err: t.err };
            let text = crate::entity::i18n::fill("«{}» è stata modificata e non è un file.\n\nSalvarla come file prima di chiuderla?", &[&title]);
            CloseChoice::from_button(w.choose(&text, &["Salva come file…", "Scarta", "Annulla"], colors))
        });
        match choice {
            CloseChoice::Discard => true,
            CloseChoice::Cancel => false,
            CloseChoice::SaveAsFile => self.console_save_as(),
        }
    }

    /// «Salva con nome» della console a vista, proposto nella sua cartella (quella del
    /// workspace): dopo il salvataggio è un file normale. true = salvata.
    fn console_save_as(&mut self) -> bool {
        let Some(w) = self.win else { return false };
        let Some(e) = self.editor.as_mut() else { return false };
        let Some(c) = e.console else { return false };
        let dir = e.path.parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
        let Some(chosen) = w.save_file("Salva la console come file", &dir, &c.suggested_name()) else { return false };
        let path = c.save_target(Path::new(&chosen));
        if let Err(err) = e.save_as(&path) {
            if !err.is_empty() {
                message(self.win, self.theme, &err, MessageKind::Error);
            }
            return false;
        }
        self.tree.refresh();
        true
    }

    // ---------- disegno ----------

    /// Disegna le aree dell'explorer: editor/anteprima (lo zoom cambia solo il font del
    /// contenuto), albero dei file in basso nella colonna sinistra e sezione git in fondo alla
    /// colonna destra.
    pub fn draw(&mut self, d: &mut Draw, t: &'static Theme, et: &'static Theme) {
        if !self.visible {
            self.update_caret();
            return;
        }
        self.theme = t;
        self.normalize_split();
        self.rekey();
        let hover = self.hover;
        if let Some(panel) = self.full_panel_rect() {
            self.draw_group(d, t, et, true);
            // Pannello diviso: l'altro gruppo senza tastiera né hover, poi il divisore.
            if self.other.is_some() {
                self.hover = None;
                self.drawing_other = true;
                self.swap_groups();
                self.rekey();
                self.draw_group(d, t, et, false);
                self.swap_groups();
                self.drawing_other = false;
                self.hover = hover;
            }
            if let Some(r) = self.divider_rect() {
                let on = self.drag == Drag::Split || hover.is_some_and(|(x, y)| r.contains(x, y));
                // Divisore fra i due gruppi: fondo `canvas` come lo spazio fra i pane, filo `border`.
                let o = crate::entity::style::tones(t);
                d.fill(r.x, r.y, r.w, r.h, hex(o.canvas));
                d.fill(r.x + r.w / 2.0 - 0.5, r.y, 1.0, r.h, hex(o.border));
                if on {
                    d.fill(r.x + r.w / 2.0 - 1.5, r.y, 3.0, r.h, hex(t.accent));
                }
            }
            // Bordo destro, con il grip per il trascinamento (si evidenzia durante il resize); la
            // finestra staccata non lo ha.
            let er = panel;
            if self.in_float {
                self.draw_completion(d, t);
                self.draw_table_popup(d, t);
                self.draw_prompt_card(d, t, et);
                self.update_caret();
                return;
            }
            let resizing = matches!(self.drag, Drag::Resize { .. }) || self.grip().is_some_and(|g| hover.is_some_and(|(x, y)| g.contains(x, y)));
            if resizing {
                d.fill(er.x + er.w - 1.0, er.y, 3.0, er.h, hex(t.accent));
            }
        }
        if self.in_float {
            self.update_caret();
            return;
        }
        self.draw_drop_zones(d, t);
        self.draw_tree(d, t);
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
        self.sessions.draw(d, t, self.sessions_rect(), self.hover, now);
        if let Some(g) = &self.git {
            let sel = self.document_path();
            git_section::draw_git_section(d, t, self.git_rect(), g, sel.as_deref(), self.hover);
        }
        self.draw_completion(d, t);
        self.draw_table_popup(d, t);
        self.draw_prompt_card(d, t, et);
        self.update_caret();
    }

    /// Documento a vista e barra delle tab del gruppo attivo (`active`, con tastiera, hover e
    /// explorer del database) o di quello scambiato al suo posto per disegnarlo (senza).
    fn draw_group(&mut self, d: &mut Draw, t: &'static Theme, et: &'static Theme, active: bool) {
        let (Some(er), Some(panel)) = (self.editor_rect(), self.panel_rect()) else { return };
        // Sotto la scheda delle note del prompt i pulsanti non si evidenziano.
        let hover = self.hover.filter(|(x, y)| !self.prompt_card_over(*x, *y));
        let focused = active && self.focus;
        if !active {
            self.prompt_card_leave();
        }
        let completion_open = self.complete.is_some();
        if let Some(e) = &mut self.editor {
            if let Some(p) = e.prompt.as_deref_mut() {
                p.set_completion_open(completion_open);
            }
            e.draw(d, er, t, et, focused, hover, self.zoom);
            if let Some((bar, results, _)) = e.sql_rects(er)
                && let Some(p) = e.sql.as_deref_mut()
            {
                p.draw_mark(d, &e.buf, &e.geo, (e.scroll_x, e.scroll_y), t);
                // A destra della barra il pulsante dell'explorer del database.
                p.draw_bar(d, sql_schema::SchemaView::bar_rest(bar), t, hover, &self.sql_cfg);
                p.draw_results(d, results, t, et, hover, focused);
            }
        }
        if active {
            self.draw_ctrl_link(d, t);
            self.draw_symbol_link(d, t);
            // La finestra staccata non ha l'explorer del database accanto.
            if !self.in_float {
                self.draw_schema(d, t, et);
            }
        }
        self.draw_strip(d, t);
        let er = self.doc_rect().unwrap_or(panel);
        if let Some(v) = &mut self.image {
            v.draw(d, er, t, hover);
        }
        if let Some(v) = &mut self.pdf {
            v.draw(d, er, t, hover);
        }
        if let Some(v) = &mut self.diff {
            v.draw(d, er, t, self.zoom, hover);
        }
    }

    fn draw_tree(&mut self, d: &mut Draw, t: &Theme) {
        let c = self.tree_col();
        if c.w <= 0.0 || c.h <= 0.0 {
            return;
        }
        let rows = self.visible_rows();
        self.tree.scroll_by(0, rows);
        let hover = self.hover.filter(|&(x, y)| c.contains(x, y) && self.drag == Drag::None);
        d.push_clip(c.x, c.y, c.w, c.h);
        let o = crate::entity::style::tones(t);
        d.fill(c.x, c.y, c.w, c.h, hex(o.chrome));
        let root = self.tree.root.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| self.tree.root.display().to_string());
        // Etichetta di sezione Semibold 11 col nome della cartella com'è (niente maiuscolo).
        crate::boundary::ui::structure::section_label(d, t, &format!("{} · {root}", crate::entity::i18n::tr("File")), c.x + style::COLUMN_PAD_X, c.y, c.w - 118.0, panel_header_h(), crate::boundary::ui::explorer_scale());
        let has_doc = self.document_path().is_some_and(|p| p.starts_with(&self.tree.root));
        for (i, b) in self.tree_buttons().iter().enumerate() {
            let enabled = i != 2 || has_doc;
            let col = if enabled { hex(t.muted) } else { hex(t.surface) };
            if enabled && hover.is_some_and(|(x, y)| b.contains(x, y)) {
                let bg = glyph::button_fill(&crate::entity::style::tones(t), t.fg, glyph::Zone::Chrome, true, d.primary_down()).unwrap_or(t.surface);
                d.fill_round(b.x, b.y, b.w, b.h, crate::entity::style::RADIUS_CONTROL, hex(bg));
            }
            // Glifo vettoriale 10x10 al centro: quadrato con + / − / mirino.
            let (gx, gy) = (b.x + (b.w - 10.0) / 2.0, b.y + (b.h - 10.0) / 2.0);
            if i == 2 {
                d.outline(gx, gy, 10.0, 10.0, col, 1.0);
                d.fill(gx + 4.0, gy + 4.0, 2.0, 2.0, col);
            } else {
                d.outline(gx, gy, 10.0, 10.0, col, 1.0);
                d.fill(gx + 2.0, gy + 4.5, 6.0, 1.0, col);
                if i == 0 {
                    d.fill(gx + 4.5, gy + 2.0, 1.0, 6.0, col);
                }
            }
        }
        let rb = self.refresh_button();
        let over = hover.is_some_and(|(x, y)| rb.contains(x, y));
        crate::boundary::ui::widgets::icon_button(d, t, rb, glyph::SYNC, glyph::Size::Column, glyph::Zone::Chrome, over, hex(if over { t.fg } else { t.muted }));
        let l = self.list_rect();
        d.push_clip(l.x, l.y, l.w, l.h);
        // Campo della rinomina: tiene il caret in vista e aggiorna le posizioni per i click.
        let measure = |s: &str| d.r.etext_width(s);
        self.layout_rename(&measure);
        if let Some(err) = &self.tree.error {
            d.etext(err, c.x + 12.0, l.y + es(4.0), c.w - 24.0, es(20.0), hex(crate::entity::style::secondary(t)));
        } else if self.tree.entries.is_empty() {
            d.etext("(cartella vuota)", c.x + 12.0, l.y + es(4.0), c.w - 24.0, es(20.0), hex(crate::entity::style::secondary(t)));
        }
        let open = self.document_path();
        let hovered_row = hover.and_then(|(x, y)| self.row_at(x, y));
        // Trascinamento di una voce: cartella di destinazione evidenziata (la radice: contorno dell'elenco).
        let drop_target = self.row_drag.as_ref().filter(|r| r.active).and_then(|r| r.target.as_deref());
        if drop_target.is_some_and(|dt| rules_same(dt, &self.tree.root)) {
            d.outline_round(l.x + style::ROW_INSET, l.y, l.w - 2.0 * style::ROW_INSET, l.h - 2.0, style::RADIUS_CONTROL, hex(t.accent), 1.0);
        }
        // Riga di creazione in linea: le righe sotto il punto di inserimento slittano di una riga.
        let cre = self.creating.as_ref();
        let ins = cre.map(|c| c.after.map_or(0, |a| a + 1));
        let ren = self.renaming.as_ref();
        for (row, e) in self.tree.entries.iter().enumerate().skip(self.tree.scroll).take(rows + 1) {
            let mut y = l.y + (row - self.tree.scroll) as f32 * row_h();
            if let Some(i) = ins && row >= i {
                y += row_h();
            }
            // Riga in rinomina: campo di testo completo con selezione e caret.
            if let Some(r) = ren && r.path == e.path {
                d.fill(c.x + 1.0, y, c.w - 1.0, row_h(), hex(t.bg));
                if e.dir {
                    structure::column_arrow(d, t, c.x, tree_indent(e.depth), y, row_h(), e.expanded);
                }
                let fx = c.x + name_offset(e.depth);
                let fw = (c.x + c.w - 8.0 - fx).max(20.0);
                let field = Rect::new(fx - 4.0, y + 1.0, fw + 4.0, row_h() - 2.0);
                d.fill_round(field.x, field.y, field.w, field.h, style::RADIUS_CONTROL, hex(t.surface));
                d.outline_round(field.x, field.y, field.w, field.h, style::RADIUS_CONTROL, hex(t.accent), 1.0);
                d.push_clip(fx - 1.0, y, fw - 1.0, row_h());
                let x_of = |p: usize| r.carets.iter().find(|(i, _)| *i == p).map_or(0.0, |(_, w)| *w);
                let tx = r.text_x - r.edit.scroll;
                let (a, b) = r.edit.sel();
                if a < b {
                    let (xa, xb) = (x_of(a), x_of(b));
                    d.fill(tx + xa, y + es(3.0), (xb - xa).max(1.0), row_h() - es(6.0), hex(t.accent).with_alpha(0.35));
                }
                d.etext(&r.edit.text, tx, structure::row_text_y(y, row_h()), (r.view_w + r.edit.scroll).max(4.0), row_h(), hex(t.fg));
                if crate::boundary::ui::blink::show(true) {
                    let cx = tx + x_of(r.edit.caret);
                    d.fill(cx - 0.5, y + es(4.0), 1.5, row_h() - es(8.0), hex(t.accent));
                }
                d.pop_clip();
                continue;
            }
            let drop_hi = drop_target.is_some_and(|dt| dt == e.path.as_path());
            let selected = open.as_ref() == Some(&e.path) || (self.tree_focus && self.tree.is_selected(&e.path));
            // Hover in dissolvenza: va chiamato a ogni frame per questa riga (#104).
            crate::boundary::ui::structure::row_hover(d, t, c.x, c.w, y, row_h(), hovered_row == Some(row) && !drop_hi && !selected);
            if drop_hi {
                let rr = style::row_rect(c.x, c.w, y, row_h());
                d.fill_round(rr.x, rr.y, rr.w, rr.h, style::RADIUS_CONTROL, hex(t.accent).with_alpha(0.25));
                d.outline_round(rr.x, rr.y, rr.w, rr.h, style::RADIUS_CONTROL, hex(t.accent), 1.0);
            } else if open.as_ref() == Some(&e.path) {
                // Righe arrotondate rientrate di 4 (src/boundary/ui/structure.rs).
                crate::boundary::ui::structure::row_selected(d, t, c.x, c.w, y, row_h(), true);
            } else if self.tree_focus && self.tree.is_selected(&e.path) {
                crate::boundary::ui::structure::row_selected(d, t, c.x, c.w, y, row_h(), false);
            }
            let tx = c.x + name_offset(e.depth);
            if e.dir {
                structure::column_arrow(d, t, c.x, tree_indent(e.depth), y, row_h(), e.expanded);
            }
            // I prompt `.prompt.md` hanno il loro segno al posto della freccia delle cartelle (#176).
            if !e.dir && crate::entity::prompt::file::is_prompt_path(&e.path) {
                use crate::boundary::ui::icons::{DocGlyph, doc_glyph, doc_glyph_color};
                let s = es(12.0);
                doc_glyph(d, DocGlyph::Prompt, structure::column_mark_x(c.x) + tree_indent(e.depth) - s / 2.0, y + (row_h() - s) / 2.0, s, hex(doc_glyph_color(DocGlyph::Prompt, t)));
            }
            let mut name_color = if e.dir { hex(t.fg) } else { hex(t.fg).with_alpha(0.85) };
            // Marcatori git (lettera o pallino a destra) e colore del nome.
            let mut right = c.x + c.w - style::COLUMN_PAD_X;
            if let Some(m) = self.git.as_ref().and_then(|g| g.mark(&e.path, e.dir)) {
                if let Some(col) = git_section::draw_mark(d, t, m, c.x + c.w - 8.0, y, row_h()) {
                    name_color = col;
                }
                right -= es(16.0);
            }
            d.etext(&e.name, tx, structure::row_text_y(y, row_h()), (right - tx).max(0.0), row_h(), name_color);
        }
        // Riga di creazione (campo da compilare al posto del popup).
        if let (Some(cr), Some(i)) = (cre, ins) {
            let y = l.y + (i as f32 - self.tree.scroll as f32) * row_h();
            if y + row_h() > l.y && y < l.y + l.h {
                d.fill(c.x + 1.0, y, c.w - 1.0, row_h(), hex(t.bg));
                if cr.folder {
                    structure::column_arrow(d, t, c.x, tree_indent(cr.depth), y, row_h(), false);
                }
                let fx = c.x + name_offset(cr.depth);
                let fw = (c.x + c.w - 8.0 - fx).max(20.0);
                let field = Rect::new(fx - 4.0, y + 1.0, fw + 4.0, row_h() - 2.0);
                d.fill_round(field.x, field.y, field.w, field.h, style::RADIUS_CONTROL, hex(t.surface));
                d.outline_round(field.x, field.y, field.w, field.h, style::RADIUS_CONTROL, hex(t.accent), 1.0);
                d.push_clip(fx - 1.0, y, fw - 1.0, row_h());
                d.etext(&cr.name, fx, structure::row_text_y(y, row_h()), fw - 4.0, row_h(), hex(t.fg));
                let tw = d.r.etext_width(&cr.name);
                if crate::boundary::ui::blink::show(true) { d.fill((fx + tw).min(fx + fw - 3.0), y + es(4.0), 1.5, row_h() - es(8.0), hex(t.accent)); }
                d.pop_clip();
            }
        }
        // Barra di scorrimento sottile.
        let n = self.tree.entries.len();
        if n > rows {
            let track = l.h;
            let h = (track * rows as f32 / n as f32).max(16.0);
            let y = l.y + (track - h) * self.tree.scroll as f32 / (n - rows) as f32;
            structure::column_thumb(d, t, c.x, c.w, y, h);
        }
        d.pop_clip();
        d.pop_clip();
    }

    /// Caret di sistema invisibile alla posizione del cursore dell'editor: l'IME apre lì la
    /// finestra di composizione. Si distrugge quando l'editor non ha la tastiera o è coperto da
    /// un popup o pannello.
    fn update_caret(&mut self) {
        let keyboard_elsewhere = self.tree_focus || self.creating.is_some() || self.renaming.is_some() || self.caret_covered;
        let want = if self.window_focus && self.focus_editor() && !keyboard_elsewhere {
            self.editor.as_ref().and_then(|e| e.caret_point())
        } else {
            None
        };
        let s = self.dpi / 96.0;
        let Some(win) = self.win else { return };
        if want.is_none() && !self.caret {
            return;
        }
        self.caret = win.set_caret(want.map(|(x, y, h)| ((x * s) as i32, (y * s) as i32, (h * s) as i32)), self.caret);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copy_as_path_menu_item_on_rows_only() {
        let row = ContextTarget::Row { path: PathBuf::from("C:\\r\\a.txt"), dir: false };
        let m = context_menu(&row);
        let item = m.items.iter().find(|i| i.id == 10).expect("Copia come percorso nel menu della riga");
        assert_eq!(item.label, "Copia come percorso");
        assert!(item.enabled && !item.separator);
        for id in [7, 8, 9] {
            assert!(m.items.iter().any(|i| i.id == id), "voce {id} presente");
        }
        let root = context_menu(&ContextTarget::Root);
        assert!(root.items.iter().all(|i| i.id != 10), "niente Copia come percorso sul vuoto");
        assert!(root.items.iter().any(|i| i.id == 9), "Incolla resta sul vuoto");
    }

    #[test]
    fn inline_row_keeps_typing_and_clicks() {
        let dir = std::env::temp_dir().join(format!("spritzer-expl-in-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut ex = Explorer::new(true, 0.45, crate::entity::theme::by_name("Dracula"));
        ex.tree.set_root(&dir);
        ex.visible = true;
        ex.cols.tree_w = 300.0;
        ex.cols.top = 0.0;
        ex.cols.tree_top = 100.0;
        ex.cols.bottom = 600.0;
        ex.begin_create(&ContextTarget::Root, false);
        // Le lettere non vanno scartate: il WM_CHAR arriva a char_unit.
        assert_eq!(ex.key(0x41), Some(false));
        assert!(ex.char_unit('a' as u16));
        assert_eq!(ex.creating.as_ref().unwrap().name, "a");
        // Un click dentro la riga non la chiude.
        let r = ex.inline_row_rect().expect("riga in linea");
        assert!(ex.click(r.x + 20.0, r.y + 5.0));
        assert!(ex.creating.is_some());
        assert_eq!(ex.key(0x0D), Some(true));
        assert!(ex.creating.is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn rinomina_campo_di_testo_completo() {
        let dir = std::env::temp_dir().join(format!("spritzer-expl-ren-key-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("ciao.txt"), "").unwrap();
        let mut ex = Explorer::new(true, 0.45, crate::entity::theme::by_name("Dracula"));
        ex.tree.set_root(&dir);
        ex.cols = Columns { left: 200.0, tree_w: 200.0, right: 0.0, top: 0.0, bottom: 600.0, tree_top: 100.0, free_w: None };
        ex.begin_rename_entry(&dir.join("ciao.txt"));
        // All'apertura il nome è tutto selezionato.
        {
            let r = ex.renaming.as_ref().unwrap();
            assert_eq!((r.edit.sel(), r.edit.text.as_str()), ((0, 8), "ciao.txt"));
        }
        // Il primo carattere sostituisce la selezione.
        assert!(ex.char_unit('x' as u16));
        assert_eq!(ex.renaming.as_ref().unwrap().edit.text, "x");
        assert_eq!(ex.key(0x24), Some(true), "Home");
        assert_eq!(ex.renaming.as_ref().unwrap().edit.caret, 0);
        ex.char_unit('a' as u16); // "ax"
        assert_eq!(ex.key(0x27), Some(true), "Freccia destra");
        assert_eq!(ex.renaming.as_ref().unwrap().edit.caret, 2);
        assert_eq!(ex.rename_key(0x25, false, true), Some(true), "Shift+sinistra");
        assert_eq!(ex.renaming.as_ref().unwrap().edit.sel(), (1, 2));
        // Cancella la selezione e poi il carattere dopo il cursore.
        assert_eq!(ex.rename_key(0x2E, false, false), Some(true), "Canc");
        assert_eq!(ex.renaming.as_ref().unwrap().edit.text, "a");
        assert_eq!(ex.rename_key(0x23, false, false), Some(true), "Fine");
        ex.char_unit('b' as u16);
        assert_eq!(ex.rename_key(0x08, false, false), Some(true), "Backspace");
        assert_eq!(ex.renaming.as_ref().unwrap().edit.text, "a");
        assert_eq!(ex.rename_key(0x41, true, false), Some(true), "Ctrl+A");
        assert_eq!(ex.renaming.as_ref().unwrap().edit.sel(), (0, 1));
        // Freccia destra toglie la selezione (cursore in fondo), poi Shift+Home seleziona fino
        // all'inizio; i tasti senza carattere scartano il WM_CHAR.
        assert_eq!(ex.rename_key(0x27, false, false), Some(true));
        assert_eq!(ex.renaming.as_ref().unwrap().edit.sel(), (1, 1));
        assert_eq!(ex.rename_key(0x24, false, true), Some(true), "Shift+Home");
        assert_eq!(ex.renaming.as_ref().unwrap().edit.sel(), (0, 1));
        assert_eq!(ex.key(0x09), Some(true), "Tab non scrive");
        // Esc annulla.
        assert_eq!(ex.key(0x1B), Some(true));
        assert!(ex.renaming.is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn rinomina_click_doppio_triplo_e_trascinamento() {
        let dir = std::env::temp_dir().join(format!("spritzer-expl-ren-mouse-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("foo bar.txt"), "").unwrap();
        let mut ex = Explorer::new(true, 0.45, crate::entity::theme::by_name("Dracula"));
        ex.tree.set_root(&dir);
        ex.cols = Columns { left: 200.0, tree_w: 200.0, right: 0.0, top: 0.0, bottom: 600.0, tree_top: 100.0, free_w: None };
        ex.begin_rename_entry(&dir.join("foo bar.txt"));
        let measure = |s: &str| s.chars().count() as f32 * 7.0;
        ex.layout_rename(&measure);
        let row = ex.inline_row_rect().unwrap();
        let (fx, _) = ex.rename_field_metrics().unwrap();
        // Il testo del campo comincia dove cominciava il nome.
        let text_x = fx;
        let y = row.y + 5.0;
        // Click fra la seconda e la terza lettera: cursore lì, poi trascinamento.
        assert!(ex.click(text_x + 15.0, y));
        assert_eq!(ex.renaming.as_ref().unwrap().edit.caret, 2);
        assert_eq!(ex.drag, Drag::Rename);
        assert_eq!(ex.mouse_move(text_x + 36.0, y), Some(false));
        ex.mouse_up();
        assert_eq!(ex.renaming.as_ref().unwrap().edit.sel(), (2, 5));
        // Oltre la fine: in fondo; prima dell'inizio: all'inizio (restando dentro la riga).
        assert!(ex.click(row.x + row.w - 4.0, y));
        assert_eq!(ex.renaming.as_ref().unwrap().edit.caret, 11);
        assert!(ex.click(row.x + 2.0, y));
        assert_eq!(ex.renaming.as_ref().unwrap().edit.caret, 0);
        // Doppio click: la parola; triplo: tutto il nome.
        let bar_x = text_x + 7.0 * 4.0 + 2.0; // dentro «bar»
        assert!(ex.click(bar_x, y));
        assert!(ex.double_click(bar_x, y));
        assert_eq!(&ex.renaming.as_ref().unwrap().edit.text[ex.renaming.as_ref().unwrap().edit.sel().0..ex.renaming.as_ref().unwrap().edit.sel().1], "bar.txt");
        assert!(ex.double_click(bar_x, y));
        assert_eq!(ex.renaming.as_ref().unwrap().edit.sel(), (0, 11));
        // Click fuori dalla riga annulla la rinomina.
        assert!(ex.click(1.0, row.y + row.h + 100.0));
        assert!(ex.renaming.is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn rinomina_lunga_scorre_per_tenere_visibile_il_cursore() {
        let dir = std::env::temp_dir().join(format!("spritzer-expl-ren-scroll-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let long = format!("{}.txt", "x".repeat(80));
        std::fs::write(dir.join(&long), "").unwrap();
        let mut ex = Explorer::new(true, 0.45, crate::entity::theme::by_name("Dracula"));
        ex.tree.set_root(&dir);
        ex.cols = Columns { left: 200.0, tree_w: 120.0, right: 0.0, top: 0.0, bottom: 600.0, tree_top: 100.0, free_w: None };
        ex.begin_rename_entry(&dir.join(&long));
        let measure = |s: &str| s.chars().count() as f32 * 7.0;
        ex.layout_rename(&measure);
        assert!(ex.renaming.as_ref().unwrap().edit.scroll > 0.0, "il cursore in fondo resta visibile");
        assert_eq!(ex.rename_key(0x24, false, false), Some(true));
        ex.layout_rename(&measure);
        assert_eq!(ex.renaming.as_ref().unwrap().edit.scroll, 0.0, "a inizio nome niente scorrimento");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn nome_troncato_tooltip_e_adattamento() {
        // Più in profondità o con il marcatore git serve più spazio.
        assert!(row_fit_width(1, 100.0, false) > row_fit_width(0, 100.0, false));
        assert!(row_fit_width(0, 100.0, true) > row_fit_width(0, 100.0, false));
        assert!(row_fit_width(0, 100.0, false) > 100.0 + name_offset(0));
        let dir = std::env::temp_dir().join(format!("spritzer-expl-tip-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let long = "un_nome_di_file_molto_molto_lungo_che_non_ci_sta.txt";
        std::fs::write(dir.join("a.txt"), "").unwrap();
        std::fs::write(dir.join(long), "").unwrap();
        let mut ex = Explorer::new(true, 0.45, crate::entity::theme::by_name("Dracula"));
        ex.tree.set_root(&dir);
        ex.visible = true;
        ex.cols = Columns { left: 200.0, tree_w: 200.0, right: 0.0, top: 0.0, bottom: 600.0, tree_top: 100.0, free_w: None };
        let measure = |s: &str| s.chars().count() as f32 * 7.0;
        let l = ex.list_rect();
        let row_of = |name: &str| ex.tree.entries.iter().position(|e| e.name == name).unwrap();
        let y = |i: usize| l.y + i as f32 * row_h() + 2.0;
        // Nome intero: nessun tooltip; nome tagliato: il nome, non il percorso.
        assert_eq!(ex.tree_tooltip_at(20.0, y(row_of("a.txt")), &measure), None);
        let (r, text) = ex.tree_tooltip_at(20.0, y(row_of(long)), &measure).expect("tooltip");
        assert_eq!(text, long);
        assert_eq!((r.x, r.w), (0.0, 200.0));
        // Adattamento: il nome più lungo ci sta per intero.
        let fit = ex.tree_fit_width(&measure);
        assert_eq!(fit, row_fit_width(0, measure(long), false));
        ex.cols.tree_w = fit;
        assert_eq!(ex.tree_tooltip_at(20.0, y(row_of(long)), &measure), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn console_resta_in_memoria_e_si_riprende() {
        use crate::entity::console::ConsoleKind;
        let dir = std::env::temp_dir().join(format!("spritzer-expl-con-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.txt"), "ciao").unwrap();
        let mut ex = Explorer::new(true, 0.45, crate::entity::theme::by_name("Dracula"));
        ex.tree.set_root(&dir);
        ex.open_console(ConsoleKind::Sql);
        let doc = ex.current_doc().expect("console a vista");
        assert_eq!(doc.kind, DocKind::Console);
        assert!(!doc.path.exists(), "nessun file creato");
        assert_eq!(doc.path.parent(), Some(dir.as_path()));
        assert!(ex.editor.as_ref().unwrap().sql.is_some());
        // Testo scritto: aprendo un file la console resta nella sua tab, senza chiedere.
        ex.editor.as_mut().unwrap().buf.insert("select 1", crate::entity::text::buffer::Kind::Other);
        ex.open(&dir.join("a.txt"));
        assert_eq!(ex.current_doc().unwrap().kind, DocKind::Edit);
        assert_eq!(ex.tabs.len(), 2);
        let list = ex.console_list();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].0.title(), "Console SQL 1");
        assert!(list[0].1 && !list[0].2);
        // Cambio di workspace: chiusura dei documenti (la console va messa via) e ripresa dal
        // documento ricordato.
        ex.close_documents();
        assert!(ex.tabs.is_empty() && ex.editor.is_none() && ex.consoles.len() == 1);
        ex.restore_doc(&doc, &dir);
        assert_eq!(ex.current_doc().unwrap().kind, DocKind::Console);
        assert_eq!(ex.editor.as_ref().unwrap().buf.text(), "select 1");
        // Una seconda console REST: Modulo, numerata per tipo, in un'altra tab.
        ex.open_console(ConsoleKind::Rest);
        assert_eq!(ex.editor.as_ref().unwrap().mode, Mode::Form);
        assert!(!ex.editor.as_ref().unwrap().modified());
        assert_eq!(ex.console_list().len(), 2);
        assert_eq!(ex.tabs.len(), 2);
        // Chiusa senza modifiche: sparisce senza chiedere; a vista torna l'altra.
        ex.close();
        assert_eq!(ex.console_list().len(), 1);
        assert_eq!(ex.editor.as_ref().unwrap().buf.text(), "select 1");
        // Messa via e ripresa dal menu «Strumenti».
        ex.close_documents();
        assert!(ex.editor.is_none());
        ex.show_console(ex.console_list()[0].0);
        assert!(ex.editor.as_ref().is_some_and(|e| e.console.is_some()));
        assert!(ex.consoles.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn finestra_del_prompt_si_chiude_e_si_riprende() {
        use crate::entity::console::ConsoleKind;
        let dir = std::env::temp_dir().join(format!("spritzer-expl-prompt-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut ex = Explorer::new(true, 0.45, crate::entity::theme::by_name("Dracula"));
        ex.tree.set_root(&dir);
        ex.open_console(ConsoleKind::Prompt);
        let c = ex.find_console_kind(ConsoleKind::Prompt).expect("console del prompt");
        assert_eq!(c.title(), crate::entity::console::PROMPT_CLEANER);
        assert!(ex.can_detach());
        let e = ex.editor.as_mut().unwrap();
        assert!(e.is_prompt_console() && e.prompt.is_some());
        e.buf.insert("ciao prompt", crate::entity::text::buffer::Kind::Other);
        let version = e.buf.version;
        assert!(ex.set_prompt_destination(Some("Claude".into()), true));
        assert!(!ex.set_prompt_destination(Some("Claude".into()), true));
        let analysis = PromptAnalysis { tokens_before: 3, tokens_after: 3, after: "ciao prompt".into(), ..Default::default() };
        assert!(ex.set_prompt_analysis(c, analysis, version));
        // Chiusura senza inviare: la console resta in memoria e riaprendola c'è ancora il testo.
        ex.close();
        assert!(ex.editor.is_none());
        let list = ex.console_list();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].0.kind, ConsoleKind::Prompt);
        ex.show_console(list[0].0);
        let e = ex.editor.as_ref().unwrap();
        assert_eq!(e.buf.text(), "ciao prompt");
        assert_eq!(e.prompt.as_ref().unwrap().analysis.after, "ciao prompt");
        // Sostituzione del testo (incollato lungo) segna tutto come incollato.
        assert!(ex.set_prompt_text(c, "blocco", true));
        let p = ex.editor.as_ref().unwrap().prompt.as_ref().unwrap();
        assert_eq!(p.pasted(), &[0..6]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn prompt_terms_open_completion_in_prima_and_refresh_when_they_change() {
        use crate::entity::console::ConsoleKind;
        let dir = std::env::temp_dir().join(format!("spritzer-expl-termini-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut ex = Explorer::new(true, 0.45, crate::entity::theme::by_name("Dracula"));
        ex.tree.set_root(&dir);
        ex.visible = true;
        ex.open_console(ConsoleKind::Prompt);
        let c = ex.find_console_kind(ConsoleKind::Prompt).expect("console del prompt");
        ex.focus = true;
        let terms = vec![("pannello del consumo".to_string(), "src/usage.rs".to_string())];

        // Senza termini, scrivere il prefisso non apre niente.
        for ch in "pann".chars() {
            assert!(ex.char_unit(ch as u16));
        }
        assert!(ex.complete.is_none());

        // I termini arrivano mentre il prefisso è già nel «Prima»: la lista compare subito.
        ex.set_prompt_terms(c, terms.clone());
        assert_eq!(ex.editor.as_ref().unwrap().prompt.as_ref().unwrap().terms(), terms.as_slice());
        assert!(ex.complete.is_some(), "completamento dei termini nel «Prima»");

        // Sessione svuotata (`/clear`): la lista si chiude e non si riapre col vecchio elenco.
        ex.set_prompt_terms(c, Vec::new());
        assert!(ex.complete.is_none());

        // Con i termini già presenti, la lista si apre digitando le prime tre lettere.
        assert!(ex.set_prompt_text(c, "", false));
        ex.set_prompt_terms(c, terms);
        for ch in "pan".chars() {
            assert!(ex.char_unit(ch as u16));
        }
        assert!(ex.complete.is_some(), "completamento dopo tre lettere");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn prompt_templates_used_clears_on_send_discard_and_emptied_text() {
        use crate::entity::console::ConsoleKind;
        let dir = std::env::temp_dir().join(format!("spritzer-expl-template-note-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut ex = Explorer::new(true, 0.45, crate::entity::theme::by_name("Dracula"));
        ex.tree.set_root(&dir);
        ex.visible = true;
        ex.open_console(ConsoleKind::Prompt);
        let c = ex.find_console_kind(ConsoleKind::Prompt).expect("console del prompt");
        ex.focus = true;
        for ch in "bug".chars() {
            assert!(ex.char_unit(ch as u16));
        }
        assert_eq!(ex.key(0x09), Some(true));
        assert_eq!(ex.editor.as_ref().unwrap().buf.text(), "");
        assert!(ex.prompt_snapshot().unwrap().template_used, "template aperto");
        assert!(ex.editor.as_ref().unwrap().prompt.as_ref().unwrap().has_used_template());

        // Chiuso con Esc: resta usato per il prompt corrente.
        ex.editor.as_mut().unwrap().prompt.as_deref_mut().unwrap().templates.close_all();
        assert!(ex.prompt_snapshot().unwrap().template_used, "template chiuso");

        // Invio: la console cleared dal control riparte senza template.
        ex.clear_prompt_templates(c);
        assert!(!ex.prompt_snapshot().unwrap().template_used, "prompt successivo");

        // Testo svuotato: nuovamente niente template.
        assert!(ex.set_prompt_text(c, "bug", false));
        let e = ex.editor.as_mut().unwrap();
        e.buf.move_to(crate::entity::text::buffer::Pos::new(0, 3), false);
        ex.refresh_completion();
        assert_eq!(ex.key(0x09), Some(true));
        assert!(ex.prompt_snapshot().unwrap().template_used);
        assert!(ex.edit_prompt_text(c, "richiesta"));
        assert!(ex.prompt_snapshot().unwrap().template_used);
        assert!(ex.edit_prompt_text(c, ""));
        assert!(!ex.prompt_snapshot().unwrap().template_used, "testo svuotato");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn console_salvata_diventa_file() {
        use crate::entity::console::ConsoleKind;
        let dir = std::env::temp_dir().join(format!("spritzer-expl-sav-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut ex = Explorer::new(true, 0.45, crate::entity::theme::by_name("Dracula"));
        ex.tree.set_root(&dir);
        ex.open_console(ConsoleKind::Rest);
        let e = ex.editor.as_mut().unwrap();
        let c = e.console.unwrap();
        let target = c.save_target(&dir.join("prova"));
        e.save_as(&target).unwrap();
        assert!(e.console.is_none());
        assert_eq!(e.file(), Some(target.as_path()));
        assert!(!e.modified());
        assert_eq!(std::fs::read_to_string(&target).unwrap(), api_form::template(false));
        assert_eq!(ex.current_doc().unwrap().kind, DocKind::Form);
        assert!(ex.console_list().is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn tab_explorer(tag: &str) -> (Explorer, PathBuf) {
        let dir = std::env::temp_dir().join(format!("spritzer-expl-tab-{tag}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for f in ["a.txt", "b.md", "c.rs"] {
            std::fs::write(dir.join(f), "riga 1\nriga 2\n").unwrap();
        }
        let mut ex = Explorer::new(true, 0.45, crate::entity::theme::by_name("Dracula"));
        ex.tree.set_root(&dir);
        (ex, dir)
    }

    #[test]
    fn piu_file_in_tab_uno_a_vista() {
        let (mut ex, dir) = tab_explorer("open");
        ex.open(&dir.join("a.txt"));
        ex.editor.as_mut().unwrap().buf.insert("x", crate::entity::text::buffer::Kind::Other);
        ex.open(&dir.join("b.md"));
        ex.open(&dir.join("c.rs"));
        assert_eq!(ex.tabs.len(), 3);
        assert_eq!(ex.document_path(), Some(dir.join("c.rs")));
        // Riaprire un file già aperto passa alla sua tab, con le modifiche intatte.
        ex.open(&dir.join("a.txt"));
        assert_eq!(ex.tabs.len(), 3);
        assert_eq!(ex.tabs.active(), Some(0));
        assert!(ex.editor.as_ref().unwrap().modified());
        assert_eq!(ex.editor.as_ref().unwrap().buf.text(), "xriga 1\nriga 2\n");
        let infos = ex.tab_infos();
        assert_eq!(infos.iter().map(|i| i.title.as_str()).collect::<Vec<_>>(), ["a.txt", "b.md", "c.rs"]);
        assert!(infos[0].modified && !infos[1].modified);
        assert_eq!(infos[1].icon, TabIcon::Markdown);
        // Ciclo con Ctrl+Tab.
        ex.cycle_tab(true);
        assert_eq!(ex.document_path(), Some(dir.join("b.md")));
        ex.cycle_tab(false);
        ex.cycle_tab(false);
        assert_eq!(ex.document_path(), Some(dir.join("c.rs")));
        // Chiusa la tab a vista (non modificata): a vista la precedente (era l'ultima).
        ex.close_active_tab();
        assert_eq!(ex.tabs.len(), 2);
        assert_eq!(ex.document_path(), Some(dir.join("b.md")));
        // Chiusa una tab non a vista: quella a vista resta.
        ex.open(&dir.join("c.rs"));
        ex.activate_tab(1);
        ex.close_tab_at(2);
        assert_eq!(ex.document_path(), Some(dir.join("b.md")));
        assert_eq!(ex.tabs.len(), 2);
        // Il diff dello stesso file è un'altra tab.
        ex.open_diff(&dir.join("b.md"));
        assert_eq!(ex.tabs.len(), 3);
        assert!(ex.diff.is_some() && ex.editor.is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn tab_ricordate_per_workspace() {
        let (mut ex, dir) = tab_explorer("ws");
        ex.open(&dir.join("a.txt"));
        ex.open(&dir.join("b.md"));
        ex.editor.as_mut().unwrap().scroll_y = 40.0;
        ex.open_console(crate::entity::console::ConsoleKind::Sql);
        ex.activate_tab(1);
        let set = ex.doc_set();
        assert_eq!(set.docs.len(), 3);
        assert_eq!(set.active, Some(1));
        assert_eq!(set.docs[1].view.scroll_y, 40.0);
        assert_eq!(set.docs[2].kind, DocKind::Console);
        // Entrando in un workspace che contiene i file non si chiude nulla.
        assert!(ex.put_away_outside(&dir));
        assert_eq!(ex.tabs.len(), 3);
        // In un'altra cartella: tutto via (nessuna modifica, nessuna domanda); la console è
        // messa via, non persa.
        let other = std::env::temp_dir().join("spritzer-altrove");
        assert!(ex.put_away_outside(&other));
        assert!(ex.tabs.is_empty() && ex.editor.is_none());
        assert_eq!(ex.consoles.len(), 1);
        // Ritorno: le tab si riaprono nell'ordine, con la vista e quella che era a vista.
        ex.restore_docs(&set, &dir);
        assert_eq!(ex.tabs.len(), 3);
        assert_eq!(ex.document_path(), Some(dir.join("b.md")));
        assert_eq!(ex.editor.as_ref().unwrap().scroll_y, 40.0);
        assert!(ex.consoles.is_empty());
        assert!(!ex.focus, "il ripristino non prende la tastiera");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn rinomina_ed_eliminazione_seguono_le_tab() {
        let (mut ex, dir) = tab_explorer("ren");
        ex.open(&dir.join("a.txt"));
        ex.open(&dir.join("b.md"));
        // Rinomina di un file in una tab non a vista.
        ex.renaming = Some(Renaming::new(dir.join("a.txt"), "z.txt"));
        ex.commit_rename_entry();
        assert_eq!(ex.tabs.items()[0].path, dir.join("z.txt"));
        assert_eq!(ex.tab_infos()[0].title, "z.txt");
        // Eliminazione (senza finestra il popup risponde «Annulla»: si chiama direttamente).
        std::fs::remove_file(dir.join("z.txt")).unwrap();
        let keys = ex.keys_inside(&dir.join("z.txt"));
        assert_eq!(keys.len(), 1);
        ex.remove_keys(&keys);
        assert_eq!(ex.tabs.len(), 1);
        assert_eq!(ex.document_path(), Some(dir.join("b.md")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn vista_divisa_apri_a_lato() {
        let (mut ex, dir) = tab_explorer("split");
        ex.client_w = 1600.0;
        ex.cols = Columns { left: 200.0, tree_w: 200.0, right: 0.0, top: 28.0, bottom: 700.0, tree_top: 100.0, free_w: None };
        ex.open(&dir.join("a.txt"));
        // Un solo documento: niente da affiancare.
        ex.open_to_side();
        assert!(ex.other.is_none());
        ex.open(&dir.join("b.md"));
        ex.open(&dir.join("c.rs"));
        ex.editor.as_mut().unwrap().buf.insert("x", crate::entity::text::buffer::Kind::Other);
        let full = ex.full_panel_rect().unwrap();
        // c.rs (modificato) va a destra, senza chiedere di salvare né perdere le modifiche.
        ex.open_to_side();
        assert!(ex.other.is_some() && ex.active_right);
        assert_eq!(ex.document_path(), Some(dir.join("c.rs")));
        assert!(ex.editor.as_ref().unwrap().modified());
        assert_eq!(ex.tabs.len(), 1);
        assert_eq!(ex.other.as_ref().unwrap().tabs.len(), 2);
        let (l, d, r) = crate::entity::doc_tabs::split_columns(full, 0.5);
        assert_eq!(ex.panel_rect(), Some(r));
        assert_eq!(ex.other_rect(), Some(l));
        assert_eq!(ex.divider_rect(), Some(d));
        assert_eq!(ex.full_panel_rect(), Some(full));
        // Riaprire un file aperto nell'altro gruppo passa lì (nessun doppione).
        ex.open(&dir.join("a.txt"));
        assert!(!ex.active_right);
        assert_eq!(ex.document_path(), Some(dir.join("a.txt")));
        assert_eq!(ex.all_keys().len(), 3);
        // Click nella colonna destra: il gruppo destro diventa attivo.
        let er = ex.other_rect().unwrap();
        ex.click(er.x + er.w / 2.0, er.y + er.h / 2.0);
        assert!(ex.active_right);
        assert_eq!(ex.document_path(), Some(dir.join("c.rs")));
        // Trascinamento del divisore.
        ex.click(d.x + 2.0, d.y + 50.0);
        assert_eq!(ex.drag, Drag::Split);
        ex.mouse_move(full.x + 300.0, d.y + 50.0);
        ex.mouse_up();
        assert!((ex.divider_rect().unwrap().x - (full.x + 300.0 - crate::entity::doc_tabs::SPLIT_DIVIDER_W / 2.0)).abs() < 1.0);
        // Insieme delle tab del workspace: prima la colonna sinistra, a vista l'attiva.
        let set = ex.doc_set();
        assert_eq!(set.docs.len(), 3);
        assert_eq!(set.active_doc().map(|d| d.path.clone()), Some(dir.join("c.rs")));
        // Spostata indietro l'unica tab del gruppo destro: si torna a una colonna.
        ex.open_to_side();
        assert!(ex.other.is_none() && !ex.active_right);
        assert_eq!(ex.tabs.len(), 3);
        assert_eq!(ex.document_path(), Some(dir.join("c.rs")));
        assert!(ex.editor.as_ref().unwrap().modified());
        // Di nuovo divisa; chiusa l'ultima tab di un gruppo, il pannello torna a una colonna.
        ex.open_to_side();
        assert!(ex.other.is_some());
        ex.activate_tab(0);
        if ex.editor.as_ref().unwrap().modified() {
            ex.editor.as_mut().unwrap().save().unwrap();
        }
        ex.close_active_tab();
        assert!(ex.other.is_none());
        assert_eq!(ex.tabs.len(), 2);
        // Tab di tutti e due i gruppi nelle operazioni globali: fuori dal workspace si chiudono.
        ex.open_to_side();
        assert!(ex.other.is_some());
        assert!(ex.put_away_outside(&std::env::temp_dir().join("spritzer-altrove-split")));
        assert!(ex.other.is_none() && ex.tabs.is_empty() && !ex.editor_open());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn barra_delle_tab_e_click() {
        let (mut ex, dir) = tab_explorer("strip");
        ex.client_w = 1200.0;
        ex.cols = Columns { left: 200.0, tree_w: 200.0, right: 0.0, top: 28.0, bottom: 700.0, tree_top: 100.0, free_w: None };
        ex.open(&dir.join("a.txt"));
        ex.open(&dir.join("b.md"));
        let s = ex.strip_rect().expect("barra");
        let er = ex.editor_rect().unwrap();
        assert_eq!(er.y, s.y + s.h);
        let infos = ex.tab_infos();
        let (_, l) = ex.strip_layout(&infos).unwrap();
        assert_eq!(l.tabs.len(), 2);
        assert!(l.more.is_none());
        let first = l.tabs[0].1;
        assert!(ex.click(first.x + 30.0, first.y + 8.0));
        assert_eq!(ex.document_path(), Some(dir.join("a.txt")));
        // Click centrale sulla seconda: chiusa.
        let second = l.tabs[1].1;
        assert!(ex.middle_click(second.x + 30.0, second.y + 8.0));
        assert_eq!(ex.tabs.len(), 1);
        // Molte tab in un pannello stretto: «» N» e l'attiva sempre visibile.
        for i in 0..12 {
            let p = dir.join(format!("file-con-nome-lungo-{i}.txt"));
            std::fs::write(&p, "x").unwrap();
            ex.open(&p);
        }
        let infos = ex.tab_infos();
        let (_, l) = ex.strip_layout(&infos).unwrap();
        let (_, hidden) = l.more.expect("menu «» N»");
        assert_eq!(hidden + l.tabs.len(), 13);
        assert!(l.tabs.iter().any(|(i, _)| Some(*i) == ex.tabs.active()));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn immagine_mouse_cursore_e_trascinamenti() {
        let (mut ex, dir) = tab_explorer("img");
        ex.client_w = 1600.0;
        ex.cols = Columns { left: 200.0, tree_w: 200.0, right: 0.0, top: 28.0, bottom: 700.0, tree_top: 100.0, free_w: None };
        ex.image = Some(ImageViewer::open(&dir.join("foto.png")));
        let er = ex.editor_rect().expect("area del documento");
        let (_, body, status) = {
            // Stesse aree del visualizzatore (intestazione, corpo, barra di stato).
            (Rect::new(er.x, er.y, er.w, editor::HEADER_H), Rect::new(er.x, er.y + editor::HEADER_H, er.w, er.h - editor::HEADER_H - editor::STATUS_H), Rect::new(er.x, er.y + er.h - editor::STATUS_H, er.w, editor::STATUS_H))
        };
        ex.image.as_mut().unwrap().prepare_test(er, 800, 600, 1.0, (0.0, 0.0));
        // Manina sul corpo dell'immagine e sul cursore dello zoom, freccia sull'intestazione.
        let (cx, cy) = (body.x + body.w / 2.0, body.y + body.h / 2.0);
        assert_eq!(ex.cursor_at(cx, cy), Some(CursorKind::Hand));
        let rail = ex.image.as_ref().unwrap().slider_rail_test(er);
        let sy = status.y + status.h / 2.0;
        assert_eq!(ex.cursor_at(rail.x + rail.w / 2.0, sy), Some(CursorKind::Hand));
        // Trascinamento del corpo: parte come ImagePan e sposta lo scorrimento della vista.
        assert!(ex.click(cx, cy));
        assert!(matches!(ex.drag, Drag::ImagePan { .. }));
        assert_eq!(ex.cursor_at(cx, cy), Some(CursorKind::Hand));
        ex.mouse_move(cx - 20.0, cy - 10.0);
        let (sx, sy_scroll) = ex.image.as_ref().unwrap().scroll();
        assert!(sx > 0.0 && sy_scroll > 0.0, "lo scorrimento segue il trascinamento: {sx}, {sy_scroll}");
        ex.mouse_up();
        assert_eq!(ex.drag, Drag::None);
        // Click sul cursore dello zoom: parte ImageZoom, dà il fuoco al cursore e cambia lo zoom.
        let x_track = rail.x + rail.w * 0.75;
        assert!(ex.click(x_track, sy));
        assert!(matches!(ex.drag, Drag::ImageZoom { .. }));
        assert!(ex.image.as_ref().unwrap().slider_focused());
        let z = ex.image.as_ref().unwrap().zoom();
        assert!(z > 1.0, "zoom cambiato dal click sulla traccia: {z}");
        ex.mouse_move(rail.x + rail.w, sy);
        ex.mouse_up();
        assert_eq!(ex.drag, Drag::None);
        assert!(ex.image.as_ref().unwrap().zoom() > z);
        // La barra di stato non avvia il trascinamento della vista.
        ex.image.as_mut().unwrap().prepare_test(er, 800, 600, 1.0, (0.0, 0.0));
        assert!(ex.click(body.x + 20.0, status.y + status.h / 2.0));
        assert_eq!(ex.drag, Drag::None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn immagine_scrollbar_trascinabili_click_e_hover() {
        let (mut ex, dir) = tab_explorer("imgbar");
        ex.client_w = 1600.0;
        ex.cols = Columns { left: 200.0, tree_w: 200.0, right: 0.0, top: 28.0, bottom: 700.0, tree_top: 100.0, free_w: None };
        ex.image = Some(ImageViewer::open(&dir.join("foto.png")));
        let er = ex.editor_rect().expect("area del documento");
        let body = Rect::new(er.x, er.y + editor::HEADER_H, er.w, er.h - editor::HEADER_H - editor::STATUS_H);
        ex.image.as_mut().unwrap().prepare_test(er, 800, 3000, 1.0, (0.0, 0.0));
        let vx = body.x + body.w - 4.0;
        let max_y = 3000.0 - body.h;
        // Cursore a manina sulla scrollbar; hover sul pollice con chiave dedicata.
        assert_eq!(ex.cursor_at(vx, body.y + 100.0), Some(CursorKind::Hand));
        assert_eq!(ex.hover_key_at(vx, body.y + 5.0), 5);
        assert_eq!(ex.hover_key_at(vx, body.y + 200.0), 1);
        // Trascinamento del pollice con cattura: parte dal pollice, lo scorrimento segue il mouse
        // anche fuori dall'area e si limita agli estremi.
        assert!(ex.click(vx, body.y + 5.0));
        assert!(matches!(ex.drag, Drag::ImageBar { vertical: true, .. }));
        assert_eq!(ex.cursor_at(vx, body.y - 300.0), Some(CursorKind::Hand));
        ex.mouse_move(vx, body.y - 300.0);
        assert_eq!(ex.image.as_ref().unwrap().scroll().1, 0.0);
        ex.mouse_move(vx, body.y + body.h + 5000.0);
        assert!((ex.image.as_ref().unwrap().scroll().1 - max_y).abs() < 1e-3);
        ex.mouse_up();
        assert_eq!(ex.drag, Drag::None);
        // Click sulla traccia orizzontale: una pagina avanti, poi indietro.
        ex.image.as_mut().unwrap().prepare_test(er, 3000, 600, 1.0, (0.0, 0.0));
        let hy = body.y + body.h - 4.0;
        assert_eq!(ex.cursor_at(body.x + 400.0, hy), Some(CursorKind::Hand));
        assert!(ex.click(body.x + 400.0, hy));
        assert_eq!(ex.drag, Drag::None);
        assert!((ex.image.as_ref().unwrap().scroll().0 - body.w * 0.9).abs() < 1e-3);
        assert!(ex.click(body.x + 5.0, hy));
        assert_eq!(ex.drag, Drag::None);
        assert_eq!(ex.image.as_ref().unwrap().scroll().0, 0.0);
        // Immagine che sta tutta: nessuna barra, il corpo si trascina fino al bordo.
        ex.image.as_mut().unwrap().prepare_test(er, 800, 600, 0.5, (0.0, 0.0));
        assert!(ex.click(body.x + body.w - 4.0, body.y + 100.0));
        assert!(matches!(ex.drag, Drag::ImagePan { .. }));
        ex.mouse_up();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn immagine_minimappa_click_trascinamento_e_pan_escluso() {
        let (mut ex, dir) = tab_explorer("imgmap");
        ex.client_w = 1600.0;
        ex.cols = Columns { left: 200.0, tree_w: 200.0, right: 0.0, top: 28.0, bottom: 700.0, tree_top: 100.0, free_w: None };
        ex.image = Some(ImageViewer::open(&dir.join("foto.png")));
        let er = ex.editor_rect().expect("area del documento");
        let body = Rect::new(er.x, er.y + editor::HEADER_H, er.w, er.h - editor::HEADER_H - editor::STATUS_H);
        ex.image.as_mut().unwrap().prepare_test(er, 3000, 2000, 1.0, (0.0, 0.0));
        let map = ex.image.as_ref().unwrap().minimap_rect(er).expect("minimappa con immagine che eccede");
        let (mx, my) = (map.cx(), map.cy());
        // Manina e chiave di hover sulla minimappa.
        assert_eq!(ex.cursor_at(mx, my), Some(CursorKind::Hand));
        assert_eq!(ex.hover_key_at(mx, my), 7);
        // Click sulla minimappa: parte il trascinamento dedicato e sposta la vista al centro.
        assert!(ex.click(mx, my));
        assert_eq!(ex.drag, Drag::ImageMinimap);
        assert_eq!(ex.cursor_at(mx, my), Some(CursorKind::Hand));
        let mid = ex.image.as_ref().unwrap().scroll();
        assert!(mid.0 > 0.0 && mid.1 > 0.0, "click sulla minimappa: {mid:?}");
        // Trascinando in alto a sinistra la vista va all'inizio, oltre il fondo a destra al fondo.
        ex.mouse_move(map.x, map.y);
        assert_eq!(ex.image.as_ref().unwrap().scroll(), (0.0, 0.0));
        ex.mouse_move(map.x + map.w + 500.0, map.y + map.h + 500.0);
        let end = ex.image.as_ref().unwrap().scroll();
        assert!(end.0 > mid.0 && end.1 > mid.1, "trascinamento sulla minimappa: {end:?}");
        ex.mouse_up();
        assert_eq!(ex.drag, Drag::None);
        // Il pan dell'immagine esclude la minimappa ma resta sul resto del corpo.
        ex.image.as_mut().unwrap().prepare_test(er, 3000, 2000, 1.0, (0.0, 0.0));
        assert!(ex.click(body.x + 20.0, map.cy()));
        assert!(matches!(ex.drag, Drag::ImagePan { .. }));
        ex.mouse_up();
        // Immagine che sta tutta nell'area: nessuna minimappa, il click lì è un pan del corpo.
        ex.image.as_mut().unwrap().prepare_test(er, 300, 200, 1.0, (0.0, 0.0));
        assert!(ex.image.as_ref().unwrap().minimap_rect(er).is_none());
        assert_eq!(ex.hover_key_at(mx, my), 1);
        assert!(ex.click(mx, my));
        assert!(matches!(ex.drag, Drag::ImagePan { .. }));
        ex.mouse_up();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn pdf_si_apre_in_tab_sola_lettura_e_ricorda_la_posizione() {
        use crate::entity::pdf_view::{Document, PageSize};
        let dir = std::env::temp_dir().join(format!("spritzer-expl-pdf-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("doc.pdf");
        std::fs::write(&path, b"%PDF-1.4\n").unwrap();
        let mut ex = Explorer::new(true, 0.45, crate::entity::theme::by_name("Dracula"));
        ex.tree.set_root(&dir);
        ex.client_w = 1600.0;
        ex.cols = Columns { left: 200.0, tree_w: 200.0, right: 0.0, top: 28.0, bottom: 700.0, tree_top: 100.0, free_w: None };
        ex.open(&path);
        assert!(ex.pdf.is_some());
        assert_eq!(ex.tabs.len(), 1);
        assert_eq!(ex.current_doc().unwrap().kind, DocKind::Pdf);
        assert_eq!(ex.tab_infos()[0].icon, TabIcon::Pdf);
        assert_eq!(ex.document_path(), Some(path.clone()));
        // Riaprendolo si passa alla sua tab, senza doppioni.
        ex.open(&path);
        assert_eq!(ex.tabs.len(), 1);
        let er = ex.editor_rect().expect("area del documento");
        let pages = vec![PageSize::new(600.0, 800.0); 4];
        {
            let v = ex.pdf.as_mut().unwrap();
            v.detach_assets_for_test();
            v.prepare_test(er, pages.clone(), 1.0, (0.0, 836.0));
            assert_eq!(v.view_state().page, 1);
        }
        // Chiusa e riaperta la tab: si riprende da pagina e scorrimento salvati per file.
        ex.close_active_tab();
        assert!(ex.pdf.is_none() && ex.tabs.is_empty());
        ex.open(&path);
        {
            let v = ex.pdf.as_mut().unwrap();
            v.detach_assets_for_test();
            v.set_test_document(Document::uniform(4, 600.0, 800.0));
            v.set_test_area(er);
            let restored = v.view_state();
            assert_eq!(restored.page, 1);
            assert!((restored.scroll_y - 836.0).abs() < 1e-3);
        }
        // Il workspace ricorda documento PDF, pagina e scorrimento.
        let set = ex.doc_set();
        assert_eq!(set.docs.len(), 1);
        assert_eq!(set.docs[0].kind, DocKind::Pdf);
        assert_eq!(set.docs[0].view.page, 1);
        assert!((set.docs[0].view.scroll_y - 836.0).abs() < 1e-3);
        assert!(ex.put_away_outside(&std::env::temp_dir().join("spritzer-altrove")));
        assert!(ex.tabs.is_empty() && ex.pdf.is_none());
        ex.restore_docs(&set, &dir);
        assert_eq!(ex.current_doc().unwrap().kind, DocKind::Pdf);
        {
            let v = ex.pdf.as_mut().unwrap();
            v.detach_assets_for_test();
            v.set_test_document(Document::uniform(4, 600.0, 800.0));
            v.set_test_area(er);
            assert_eq!(v.view_state().page, 1);
            assert!((v.view_state().scroll_y - 836.0).abs() < 1e-3);
        }
        // Stacco e riattacco della tab PDF come gli altri documenti.
        let detached = ex.detach_active().expect("stacca il PDF");
        assert!(detached.title().contains("doc.pdf"));
        assert!(ex.pdf.is_none());
        ex.attach(detached);
        assert_eq!(ex.current_doc().unwrap().kind, DocKind::Pdf);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn inline_create_makes_file_and_folder() {
        let dir = std::env::temp_dir().join(format!("spritzer-expl-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut ex = Explorer::new(true, 0.45, crate::entity::theme::by_name("Dracula"));
        ex.tree.set_root(&dir);
        ex.begin_create(&ContextTarget::Root, false);
        if let Some(c) = &mut ex.creating {
            c.name = "a.txt".into();
        }
        ex.commit_create();
        assert!(dir.join("a.txt").is_file());
        ex.editor = None;
        ex.begin_create(&ContextTarget::Root, true);
        if let Some(c) = &mut ex.creating {
            c.name = "sub".into();
        }
        ex.commit_create();
        assert!(dir.join("sub").is_dir());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
