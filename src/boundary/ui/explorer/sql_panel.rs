//! Barra SQL e pannello «Risultati» dei file `.sql` dentro l'editor.
//!
//! ```text
//! ┌ query.sql ─────────────────────────────── Salva ✕ ┐  intestazione dell'editor
//! │ ● prod ▾   ▶ Esegui   ▶ Tutto   ■ Annulla   stato │  barra SQL
//! │ SELECT …                                          │  testo (errore sottolineato)
//! ├─ Risultati 1 │ Risultati 2 │ Messaggi  [filtro] ⋯ ┤  divisore trascinabile, schede, strumenti
//! │   # │ id ▲ │ nome      │ importo │ ┊ Valore       │  griglia virtualizzata (+ visualizzatore)
//! │ 1000 righe · 0,42 s · 3 celle · Σ …   carica altre│  stato dei risultati
//! └───────────────────────────────────────────────────┘
//! ```
//!
//! La griglia disegna solo le righe e le colonne visibili (altezza di riga fissa: posizione e
//! hit-test in O(1)). Ordinamento e filtro sono una permutazione delle righe caricate
//! (`entity::sql_view::View`); vista record, modalità testo e visualizzatore di valore sono in
//! `sql_viewer.rs`. Il modello dei risultati è in src/entity/sql.rs, la vista (ordinamento,
//! statistiche, esportazioni, posizione degli errori) in src/entity/sql_view.rs, l'esecuzione in
//! src/boundary/system/sql.rs.

#[path = "sql_viewer.rs"]
mod viewer;

use super::editor::Geo as EditorGeo;
use crate::boundary::platform::clipboard;
use crate::boundary::platform::gfx::{Draw, Font, hex};
use crate::boundary::system::sql::{self as runner, Ev};
use crate::boundary::ui::form::{EditKey, LineEdit};
use crate::boundary::ui::icons::Icon;
use crate::boundary::ui::menu::{Menu, MenuItem};
use crate::boundary::ui::scrollbar::{Bar, Hit};
use crate::entity::i18n::{fill, tr};
use crate::entity::layout::Rect;
use crate::entity::sql::{ColClass, ResultSet, SqlConfig, cell_display, elapsed_label};
use crate::entity::sql_view::{self as sv, Format, View};
use crate::entity::text::buffer::{Buffer, Pos, vcol};
use crate::entity::theme::Theme;
use std::path::{Path, PathBuf};
use std::time::Instant;

/// Altezza della barra SQL sotto l'intestazione dell'editor.
pub const BAR_H: f32 = 30.0;
/// Lato dell'icona del motore nel pulsante della connessione.
const CONN_ICON: f32 = 16.0;
/// Schede del pannello risultati.
const TABS_H: f32 = 26.0;
/// Intestazione della griglia: nome e tipo.
const HEAD_H: f32 = 36.0;
const ROW_H: f32 = 22.0;
const STATUS_H: f32 = 22.0;
/// Righe della scheda Messaggi.
const MSG_H: f32 = 19.0;
/// Barra di scorrimento (zona sensibile).
const BAR: f32 = 10.0;
/// Altezza minima di testo e risultati.
const MIN_H: f32 = 80.0;
/// Righe usate per stimare le larghezze delle colonne.
const SAMPLE: usize = 200;
/// Id del menu delle connessioni: `CONN_ID` + indice in `[[sql.connections]]`.
const CONN_ID: u32 = 1;
const CLOSE_ID: u32 = 9000;
/// Id del menu dei risultati (pulsante ⋯ e tasto destro).
const M_COPY: u32 = 20_001;
const M_COPY_HEAD: u32 = 20_002;
const M_COPY_VALUE: u32 = 20_003;
/// `M_COPY_AS` + indice in [`FORMATS`].
const M_COPY_AS: u32 = 20_010;
/// `M_SAVE_AS` + indice in [`FORMATS`].
const M_SAVE_AS: u32 = 20_030;
const M_VIEWER: u32 = 20_050;
const M_RECORD: u32 = 20_051;
const M_TEXT: u32 = 20_052;
const M_CLEAR_VIEW: u32 = 20_053;
const M_MORE: u32 = 20_054;
const M_COPY_MSGS: u32 = 20_060;

const M_COPY_TRACE: u32 = 20_061;
const M_OPEN_LOG: u32 = 20_062;
/// Indice della scheda «Traccia» in [`SqlPanel::tab_rects`].
const TRACE_TAB: usize = usize::MAX;

/// Formati delle voci «Copia come» e «Salva come».
const FORMATS: [Format; 6] = [Format::Csv, Format::Tsv, Format::Markdown, Format::Json, Format::Insert, Format::Text];

/// Pulsanti della barra.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BarBtn {
    Connection,
    Run,
    RunAll,
    Cancel,
    Commit,
    Rollback,
}

/// Esito di un evento del pannello per l'explorer.
#[derive(Clone, Debug)]
pub enum Out {
    None,
    /// Eseguire: istruzione sotto il cursore o selezione (`all` = tutto il file).
    Run { all: bool },
    /// Menu da aprire con l'angolo in (x, y).
    Menu(Menu, f32, f32),
    /// Inizia un trascinamento (divisore o selezione): catturare il mouse.
    Capture,
    /// Selezionare nell'editor il testo da `.0` a `.1` (posizione di un errore) e dargli il focus.
    Goto(Pos, Pos),
    /// Salvare `text` in un file scelto dall'utente (nome proposto `name`).
    Save { name: String, text: String },
    /// Confermare la transazione aperta (modalità Commit).
    Commit,
    /// Annullare la transazione aperta (modalità Commit).
    Rollback,
}

/// Dove inizia un'istruzione nel buffer dell'editor (per portare lì gli errori).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Origin {
    pub line: usize,
    /// Byte nella riga.
    pub col: usize,
    /// Caratteri nella riga (per la colonna mostrata).
    pub chars: usize,
}

/// Posizione nel buffer del byte `off` di `text`, sapendo che `text` inizia in `base`.
pub fn origin_in(text: &str, off: usize, base: Origin) -> Origin {
    let mut off = off.min(text.len());
    while !text.is_char_boundary(off) {
        off -= 1;
    }
    let before = &text[..off];
    let nl = before.matches('\n').count();
    let start = before.rfind('\n').map_or(0, |k| k + 1);
    let seg = &before[start..];
    if nl == 0 {
        Origin { line: base.line, col: base.col + seg.len(), chars: base.chars + seg.chars().count() }
    } else {
        Origin { line: base.line + nl, col: seg.len(), chars: seg.chars().count() }
    }
}

/// Come si mostra un risultato.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum TabMode {
    #[default]
    Grid,
    /// La riga corrente in verticale «colonna → valore».
    Record,
    /// Tabella di testo a passo fisso.
    Text,
}

/// Un risultato tabellare con la sua vista.
#[derive(Default)]
struct Tab {
    /// Indice dell'istruzione che l'ha prodotto.
    stmt: usize,
    rs: ResultSet,
    elapsed_ms: u128,
    done: bool,
    /// Il cursore è rimasto aperto oltre il limite: «carica altre righe» possibile.
    more: bool,
    /// Ordinamento e filtro sulle righe caricate; `view_gen` cambia a ogni ricostruzione.
    view: View,
    /// Campo del filtro (testo, cursore, selezione); il testo va tenuto uguale a `view.filter`.
    filter_edit: LineEdit,
    view_gen: u64,
    mode: TabMode,
    /// Larghezze delle colonne (DIP) e righe già misurate.
    widths: Vec<f32>,
    measured: usize,
    scroll_x: f32,
    scroll_y: f32,
    /// Selezione in righe *mostrate* (dopo ordinamento e filtro).
    sel: Option<Sel>,
    /// Modalità testo: righe della tabella e per quale (righe, generazione della vista).
    text: Option<((usize, u64), Vec<String>)>,
    text_x: f32,
    text_y: f32,
    /// Vista record: scorrimento dei campi.
    rec_y: f32,
    /// Statistiche della selezione già calcolate: chiave e testo.
    stats: Option<((Sel, usize, u64), String)>,
}

impl Tab {
    fn new(stmt: usize, rs: ResultSet) -> Tab {
        Tab { stmt, rs, ..Default::default() }
    }

    /// Righe mostrate.
    fn n(&self) -> usize {
        self.view.len(&self.rs)
    }

    /// Riga del risultato mostrata in posizione `r`.
    fn data_row(&self, r: usize) -> Option<&[Option<Box<str>>]> {
        (r < self.n()).then(|| &*self.rs.rows[self.view.row(r)])
    }

    /// Vista cambiata (ordinamento, filtro): la selezione non vale più.
    fn view_changed(&mut self) {
        self.view_gen += 1;
        self.sel = None;
        self.scroll_y = 0.0;
        self.text = None;
        self.stats = None;
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum SelKind {
    #[default]
    Cells,
    /// Righe intere (click sul numero di riga).
    Rows,
    /// Colonne intere (Ctrl+click o trascinamento sulle intestazioni).
    Cols,
}

/// Selezione rettangolare: cella di partenza e cella corrente (riga mostrata, colonna).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Sel {
    kind: SelKind,
    anchor: (usize, usize),
    cur: (usize, usize),
}

impl Sel {
    /// Righe e colonne coperte (intervalli esclusivi), con `n` righe e `m` colonne.
    fn ranges(&self, n: usize, m: usize) -> (std::ops::Range<usize>, std::ops::Range<usize>) {
        let (r0, r1) = (self.anchor.0.min(self.cur.0), self.anchor.0.max(self.cur.0));
        let (c0, c1) = (self.anchor.1.min(self.cur.1), self.anchor.1.max(self.cur.1));
        match self.kind {
            SelKind::Cells => (r0..r1 + 1, c0..c1 + 1),
            SelKind::Rows => (r0..r1 + 1, 0..m),
            SelKind::Cols => (0..n, c0..c1 + 1),
        }
    }
}

/// Un messaggio della scheda Messaggi.
struct Msg {
    text: String,
    error: bool,
    /// Posizione dell'errore nell'editor (inizio, fine) ed etichetta «riga N, colonna M».
    at: Option<(Pos, Pos, String)>,
}

impl Msg {
    fn info(text: String) -> Msg {
        Msg { text, error: false, at: None }
    }

    fn error(text: String) -> Msg {
        Msg { text, error: true, at: None }
    }
}

/// Pulsanti di un messaggio d'errore.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MsgBtn {
    Copy,
    Goto,
}

/// Strumenti a destra delle schede.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tool {
    Filter,
    FilterClear,
    Mode,
    Menu,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Drag {
    None,
    /// Divisore fra testo e risultati: y del click e altezza in quel momento.
    Divider { y0: f32, h0: f32 },
    /// Selezione col mouse nella griglia.
    Select,
    /// Click sull'intestazione della colonna: al rilascio ordina; trascinato su un'altra
    /// colonna diventa una selezione di colonne.
    Header { col: usize },
    /// Selezione di righe nella scheda Messaggi.
    Msgs,
    /// Selezione col mouse nel campo del filtro.
    Filter,
    /// Pollice di una scrollbar: `off` = scarto del mouse dall'inizio del pollice al click.
    Bar { which: Scroll, vertical: bool, off: f32 },
}

/// Aree del pannello che hanno scrollbar trascinabili.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Scroll {
    Grid,
    Text,
    Msgs,
    Trace,
    Record,
    Viewer,
}

/// Geometria dell'ultimo disegno (per mouse e tastiera).
#[derive(Clone, Copy, Debug)]
struct Geo {
    bar: Rect,
    results: Rect,
    tabs: Rect,
    /// Corpo sotto le schede (griglia, record, testo o messaggi; senza il visualizzatore).
    grid: Rect,
    /// Visualizzatore di valore (larghezza 0 se chiuso).
    viewer: Rect,
    status: Rect,
    /// Larghezza della colonna dei numeri di riga.
    num_w: f32,
}

impl Default for Geo {
    fn default() -> Self {
        let z = Rect::new(0.0, 0.0, 0.0, 0.0);
        Self { bar: z, results: z, tabs: z, grid: z, viewer: z, status: z, num_w: 0.0 }
    }
}

/// Errore da evidenziare nell'editor: posizione e versione del buffer quando è stato segnato
/// (`None` = non ancora visto; se il testo cambia il segno sparisce).
struct Mark {
    from: Pos,
    to: Pos,
    version: Option<u64>,
}

pub struct SqlPanel {
    path: PathBuf,
    /// La connessione scelta si ricorda per il file (`sql-files.json`); false per le console
    /// momentanee, che la tengono solo in memoria.
    persist: bool,
    /// Connessione scelta (nome in `[[sql.connections]]`).
    pub conn: Option<String>,
    /// Lavoro in corso e quando è partito.
    job: Option<u64>,
    started: Option<Instant>,
    /// Ultimo lavoro e connessione su cui è girato (per «carica altre righe»).
    last_job: Option<(u64, String)>,
    /// Testo delle istruzioni del lavoro (per i messaggi) e dove iniziano nell'editor.
    stmts: Vec<String>,
    origins: Vec<Origin>,
    tabs: Vec<Tab>,
    msgs: Vec<Msg>,
    msg_scroll: f32,
    /// Righe selezionate nei Messaggi (ancora, corrente), contando le righe di tutti i messaggi.
    msg_sel: Option<(usize, usize)>,
    msg_btns: Vec<(Rect, usize, MsgBtn)>,
    /// Scheda mostrata: indice in `tabs`, `tabs.len()` = Messaggi.
    tab: usize,
    /// Scheda «Traccia» mostrata (al posto di `tab`).
    trace_tab: bool,
    /// Righe della traccia (testo, errore) e generazione da cui vengono.
    trace: Vec<(String, bool)>,
    trace_gen: u64,
    trace_scroll: f32,
    /// Righe selezionate nella traccia (ancora, corrente).
    trace_sel: Option<(usize, usize)>,
    /// La traccia segue le voci nuove (scorsa in fondo).
    trace_follow: bool,
    /// Collegamento «Apri il file di log» nella barra di stato della traccia.
    log_rect: Option<Rect>,
    /// Altezza del pannello risultati (DIP); 0 = ancora mai mostrato.
    height: f32,
    /// Modalità di conferma corrente (dall'ultimo disegno): false = pulsanti Commit/Rollback.
    autocommit: bool,
    /// Blocco in corso (`indice`, `totale`) quando lo script è diviso in blocchi.
    batch: Option<(usize, usize)>,
    /// La tastiera va alla griglia (frecce, Ctrl+C) invece che al testo.
    pub grid_focus: bool,
    /// La tastiera va al campo del filtro.
    filter_focus: bool,
    /// Posizioni (byte, ascissa relativa) del testo del filtro misurate all'ultimo disegno.
    filter_carets: Vec<(usize, f32)>,
    /// Prima metà di una coppia surrogata in arrivo nel campo del filtro.
    pending_surrogate: Option<u16>,
    tools: Vec<(Rect, Tool)>,
    /// Visualizzatore di valore aperto.
    viewer_open: bool,
    viewer: viewer::Viewer,
    /// Collegamento «carica altre righe» nella barra di stato.
    more_rect: Option<Rect>,
    mark: Option<Mark>,
    drag: Drag,
    geo: Geo,
    /// Scrollbar mostrate nell'ultimo disegno (visibili solo se il contenuto eccede).
    bars: Vec<(Scroll, bool, Bar)>,
}

/// Dimensione di un carattere medio e di una cifra nel font dell'interfaccia.
fn char_w(d: &Draw) -> f32 {
    (d.r.ui_text_width("0000000000") / 10.0).max(4.0)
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

fn comma() -> bool {
    crate::entity::i18n::lang() == crate::entity::i18n::Lang::It
}

/// Apre il file di log della traccia SQL con il programma predefinito (di solito il Blocco note).
fn open_log() {
    if let Some(p) = runner::trace::log_path().filter(|p| p.is_file()) {
        crate::boundary::platform::browser::open_external(&p.to_string_lossy());
    }
}

impl SqlPanel {
    pub fn new(path: &Path) -> SqlPanel {
        SqlPanel {
            path: path.to_path_buf(),
            persist: true,
            conn: runner::remembered(path),
            job: None,
            started: None,
            last_job: None,
            stmts: Vec::new(),
            origins: Vec::new(),
            tabs: Vec::new(),
            msgs: Vec::new(),
            msg_scroll: 0.0,
            msg_sel: None,
            msg_btns: Vec::new(),
            tab: 0,
            trace_tab: false,
            trace: Vec::new(),
            trace_gen: u64::MAX,
            trace_scroll: 0.0,
            trace_sel: None,
            trace_follow: true,
            log_rect: None,
            height: 0.0,
            autocommit: true,
            batch: None,
            grid_focus: false,
            filter_focus: false,
            filter_carets: Vec::new(),
            pending_surrogate: None,
            tools: Vec::new(),
            viewer_open: false,
            viewer: viewer::Viewer::default(),
            more_rect: None,
            mark: None,
            drag: Drag::None,
            geo: Geo::default(),
            bars: Vec::new(),
        }
    }

    /// Pannello di una console momentanea: nessuna connessione ricordata, la scelta resta in
    /// memoria.
    pub fn console(path: &Path) -> SqlPanel {
        let mut p = SqlPanel::new(path);
        p.persist = false;
        p.conn = None;
        p
    }

    /// La console è stata salvata come file `path`: la connessione scelta si ricorda per il file.
    pub fn saved_as(&mut self, path: &Path) {
        self.path = path.to_path_buf();
        self.persist = true;
        if let Some(name) = &self.conn {
            runner::remember(path, name);
        }
    }

    /// Il pannello risultati è aperto (dopo la prima esecuzione).
    fn shown(&self) -> bool {
        !self.tabs.is_empty() || !self.msgs.is_empty() || self.job.is_some()
    }

    /// Altezza del pannello risultati dentro un corpo alto `avail` (0 finché non c'è nulla).
    pub fn results_height(&self, avail: f32) -> f32 {
        if !self.shown() || avail < MIN_H * 2.0 {
            return 0.0;
        }
        let h = if self.height > 0.0 { self.height } else { avail * 0.45 };
        h.clamp(MIN_H, avail - MIN_H)
    }

    pub fn running(&self) -> bool {
        self.job.is_some()
    }

    /// I caratteri scritti vanno al pannello (campo del filtro).
    pub fn wants_chars(&self) -> bool {
        self.grid_focus && self.filter_focus
    }

    // ---------- esecuzione ----------

    /// Un lavoro è partito con queste istruzioni (e dove iniziano nell'editor): si svuotano i
    /// risultati precedenti.
    pub fn start(&mut self, job: u64, stmts: Vec<String>, origins: Vec<Origin>, conn: &str) {
        self.job = Some(job);
        self.last_job = Some((job, conn.to_string()));
        self.started = Some(Instant::now());
        self.batch = None;
        self.tabs.clear();
        self.msgs.clear();
        self.msg_scroll = 0.0;
        self.msg_sel = None;
        self.mark = None;
        self.tab = 0;
        self.viewer_open = false;
        self.viewer = viewer::Viewer::default();
        self.filter_focus = false;
        let n = stmts.len();
        self.stmts = stmts;
        self.origins = origins;
        let text = if n == 1 { fill("Esecuzione su «{}»…", &[conn]) } else { fill("Esecuzione di {} istruzioni su «{}»…", &[&n.to_string(), conn]) };
        self.msgs.push(Msg::info(text));
    }

    /// Errore prima dell'esecuzione (connessione, password): solo un messaggio.
    pub fn fail(&mut self, text: &str) {
        self.tabs.clear();
        self.msgs.clear();
        self.msg_sel = None;
        self.mark = None;
        self.batch = None;
        self.msgs.push(Msg::error(text.to_string()));
        self.tab = 0;
    }

    /// Inizia un'azione di transazione (Commit o Rollback) senza toccare i risultati.
    pub fn tx_start(&mut self, job: u64, commit: bool) {
        self.job = Some(job);
        self.started = Some(Instant::now());
        self.batch = None;
        let text = if commit { tr("Invio di COMMIT…") } else { tr("Invio di ROLLBACK…") };
        self.msgs.push(Msg::info(text.to_string()));
    }

    /// Errore nell'avvio di Commit o Rollback.
    pub fn tx_fail(&mut self, text: &str) {
        self.msgs.push(Msg::error(text.to_string()));
        self.tab = self.tabs.len();
    }

    /// Annulla il lavoro in corso (`SQLCancel`; se il driver non risponde, la connessione si
    /// abbandona).
    pub fn cancel(&mut self) {
        if let Some(job) = self.job {
            runner::cancel(job);
        }
    }

    /// «Carica altre righe» del risultato lasciato aperto dall'ultimo lavoro.
    fn load_more(&mut self, cfg: &SqlConfig) {
        if self.running() {
            return;
        }
        let Some((job, conn)) = self.last_job.clone() else { return };
        let Some(t) = self.tabs.iter_mut().rev().find(|t| t.more) else { return };
        t.more = false;
        t.done = false;
        match runner::more(&conn, job, runner::Limits::from_config(cfg)) {
            Ok(()) => {
                self.job = Some(job);
                self.started = Some(Instant::now());
            }
            Err(e) => {
                t.done = true;
                self.msgs.push(Msg::error(e));
            }
        }
    }

    fn stmt_label(&self, i: usize) -> String {
        let s: String = self.stmts.get(i).map(|s| s.split_whitespace().collect::<Vec<_>>().join(" ")).unwrap_or_default();
        let short = cell_display(&s, 60);
        fill("Istruzione {}: {}", &[&(i + 1).to_string(), &short])
    }

    /// Messaggio d'errore dell'istruzione `stmt`, con la posizione nell'editor se il driver la dà.
    fn error_msg(&mut self, stmt: usize, message: String) -> Msg {
        let head = if self.stmts.is_empty() { String::new() } else { format!("{}\n", self.stmt_label(stmt)) };
        let mut m = Msg::error(format!("{head}{message}"));
        if let (Some(text), Some(&base)) = (self.stmts.get(stmt), self.origins.get(stmt))
            && let Some(r) = sv::error_location(&message, text)
        {
            let a = origin_in(text, r.start, base);
            let b = origin_in(text, r.end, base);
            let (from, to) = (Pos::new(a.line, a.col), Pos::new(b.line, b.col));
            let label = fill("riga {}, colonna {}", &[&(a.line + 1).to_string(), &(a.chars + 1).to_string()]);
            m.at = Some((from, to, label));
            if self.mark.is_none() {
                self.mark = Some(Mark { from, to, version: None });
            }
        }
        m
    }

    /// Prende i risultati arrivati (`Wake::Sql`). True se è cambiato qualcosa.
    pub fn poll(&mut self) -> bool {
        let Some(job) = self.job else { return false };
        let evs = runner::take(job);
        if evs.is_empty() {
            return false;
        }
        for ev in evs {
            match ev {
                Ev::Connected(dbms) => {
                    let text = if dbms.is_empty() { tr("Connesso").to_string() } else { fill("Connesso a {}", &[&dbms]) };
                    self.msgs.push(Msg::info(text));
                }
                Ev::Columns { stmt, columns } => self.tabs.push(Tab::new(stmt, ResultSet { columns, rows: Vec::new(), truncated: false })),
                Ev::Rows { stmt, rows } => {
                    if let Some(t) = self.tabs.iter_mut().rev().find(|t| t.stmt == stmt) {
                        t.rs.rows.extend(rows);
                        if t.view.active() {
                            t.view.sync(&t.rs);
                            t.view_gen += 1;
                        }
                        t.text = None;
                        t.stats = None;
                    }
                }
                Ev::SetEnd { stmt, truncated, more, .. } => {
                    if let Some(t) = self.tabs.iter_mut().rev().find(|t| t.stmt == stmt) {
                        t.rs.truncated = truncated;
                        t.more = more;
                        t.done = true;
                    }
                }
                Ev::Info { text, .. } => self.msgs.push(Msg::info(text)),
                Ev::Batch { index, total } => self.batch = Some((index, total)),
                Ev::Tx { commit, error } => match error {
                    Some(e) => self.msgs.push(Msg::error(fill("{} non riuscito: {}", &[if commit { "Commit" } else { "Rollback" }, &e]))),
                    None => self.msgs.push(Msg::info(if commit { tr("Transazione confermata.").to_string() } else { tr("Transazione annullata.").to_string() })),
                },
                Ev::Done { stmt, rows, affected, truncated, elapsed_ms } => {
                    let time = elapsed_label(elapsed_ms, comma());
                    let what = match (rows, affected) {
                        (Some(n), _) if truncated => fill("{} righe lette (limite raggiunto, altre non lette)", &[&n.to_string()]),
                        (Some(1), _) => tr("1 riga").to_string(),
                        (Some(n), _) => fill("{} righe", &[&n.to_string()]),
                        (None, Some(1)) => tr("1 riga toccata").to_string(),
                        (None, Some(n)) => fill("{} righe toccate", &[&n.to_string()]),
                        (None, None) => tr("eseguita").to_string(),
                    };
                    for t in self.tabs.iter_mut().filter(|t| t.stmt == stmt) {
                        t.elapsed_ms = elapsed_ms;
                        t.done = true;
                    }
                    let text = format!("{} — {what} · {time}", self.stmt_label(stmt));
                    self.msgs.push(Msg::info(text));
                }
                Ev::Error { stmt, message } => {
                    let m = self.error_msg(stmt, message);
                    self.msgs.push(m);
                }
                Ev::Abandoned { secs } => {
                    let secs = secs.to_string();
                    self.msgs.push(Msg::error(fill("Il driver non ha interrotto la query entro {} s: la connessione è stata abbandonata e alla prossima esecuzione se ne apre una nuova.", &[&secs])));
                }
                Ev::Finished { cancelled } => {
                    self.job = None;
                    self.batch = None;
                    for t in &mut self.tabs {
                        t.done = true;
                    }
                    if cancelled {
                        self.msgs.push(Msg::error(tr("Interrotta: le istruzioni rimanenti non sono state eseguite.").into()));
                    }
                    let failed = self.msgs.iter().any(|m| m.error);
                    // Senza risultati, o con un errore, si mostrano i messaggi.
                    if self.tabs.is_empty() || failed {
                        self.tab = self.tabs.len();
                    }
                }
            }
        }
        if self.tab > self.tabs.len() {
            self.tab = self.tabs.len();
        }
        true
    }

    // ---------- menu ----------

    /// Menu delle connessioni salvate, per gruppo.
    pub fn connection_menu(&self, cfg: &SqlConfig) -> Menu {
        let mut items = Vec::new();
        if cfg.connections.is_empty() {
            items.push(MenuItem::new(0, "Nessuna connessione: aggiungila in Impostazioni → SQL o in config.toml").disabled());
        }
        for (group, idx) in cfg.groups() {
            let list: Vec<MenuItem> = idx
                .iter()
                .map(|&i| {
                    let c = &cfg.connections[i];
                    let mut label = c.name.trim().to_string();
                    if self.conn.as_deref() == Some(c.name.trim()) {
                        label = format!("● {label}");
                    }
                    // Il «● » segna la connessione scelta nella barra; l'icona è il motore.
                    MenuItem::new(CONN_ID + i as u32, &label).shortcut(&c.summary()).icon(Icon::Sql(c.engine()))
                })
                .collect();
            if group.is_empty() {
                items.extend(list);
            } else {
                items.push(MenuItem::sub(&group, list));
            }
        }
        if let Some(name) = self.conn.as_deref().filter(|n| runner::is_open(n)) {
            items.push(MenuItem::separator());
            items.push(MenuItem::new(CLOSE_ID, &fill("Chiudi la connessione «{}»", &[name])));
        }
        Menu { items }
    }

    /// Menu del risultato corrente (pulsante ⋯ o tasto destro): copia, esportazioni, viste.
    fn results_menu(&self) -> Menu {
        if self.trace_tab {
            let sel = if self.trace_sel.is_some() { "Copia le righe selezionate" } else { "Copia la traccia" };
            return Menu { items: vec![MenuItem::new(M_COPY_TRACE, sel).shortcut("Ctrl+C"), MenuItem::new(M_OPEN_LOG, "Apri il file di log")] };
        }
        let Some(t) = self.current() else {
            return Menu { items: vec![MenuItem::new(M_COPY_MSGS, "Copia i messaggi").shortcut("Ctrl+C")] };
        };
        let sel = if t.sel.is_some() { "la selezione" } else { "tutto" };
        let copy_as: Vec<MenuItem> = FORMATS.iter().enumerate().map(|(k, f)| MenuItem::new(M_COPY_AS + k as u32, f.label())).collect();
        let save_as: Vec<MenuItem> = FORMATS.iter().enumerate().map(|(k, f)| MenuItem::new(M_SAVE_AS + k as u32, &format!("{}…", tr(f.label())))).collect();
        let mut items = vec![
            MenuItem::new(M_COPY, &fill("Copia {} (TSV)", &[tr(sel)])).shortcut("Ctrl+C"),
            MenuItem::new(M_COPY_HEAD, "Copia con le intestazioni").shortcut("Ctrl+Shift+C"),
            MenuItem::sub(&fill("Copia {} come", &[tr(sel)]), copy_as),
            MenuItem::new(M_COPY_VALUE, "Copia il valore intero della cella"),
            MenuItem::separator(),
            MenuItem::sub("Salva le righe caricate come", save_as),
            MenuItem::separator(),
            MenuItem::new(M_VIEWER, if self.viewer_open { "Chiudi il visualizzatore di valore" } else { "Visualizza il valore" }).shortcut(tr("Invio")),
            MenuItem::new(M_RECORD, if t.mode == TabMode::Record { "Torna alla griglia" } else { "Vista record" }).shortcut("Ctrl+Shift+R"),
            MenuItem::new(M_TEXT, if t.mode == TabMode::Text { "Torna alla griglia" } else { "Modalità testo" }),
        ];
        if t.view.active() {
            items.push(MenuItem::new(M_CLEAR_VIEW, "Togli ordinamento e filtro"));
        }
        if t.more && !self.running() {
            items.push(MenuItem::separator());
            items.push(MenuItem::new(M_MORE, "Carica altre righe"));
        }
        Menu { items }
    }

    /// Voce scelta in un menu del pannello (connessioni o risultati).
    pub fn menu_chosen(&mut self, id: u32, cfg: &SqlConfig) -> Out {
        if id >= M_COPY {
            return self.results_action(id, cfg);
        }
        if id == CLOSE_ID {
            if let Some(name) = &self.conn {
                runner::close(name);
                self.msgs.push(Msg::info(fill("Connessione «{}» chiusa.", &[name])));
            }
            return Out::None;
        }
        let Some(c) = id.checked_sub(CONN_ID).and_then(|i| cfg.connections.get(i as usize)) else { return Out::None };
        let name = c.name.trim().to_string();
        if self.persist {
            runner::remember(&self.path, &name);
        }
        self.conn = Some(name);
        Out::None
    }

    fn results_action(&mut self, id: u32, cfg: &SqlConfig) -> Out {
        match id {
            M_COPY => self.copy(false),
            M_COPY_HEAD => self.copy(true),
            M_COPY_MSGS | M_COPY_TRACE => self.copy(false),
            M_OPEN_LOG => open_log(),
            M_COPY_VALUE => {
                if let Some(v) = self.cur_value() {
                    clipboard::set_text(v.as_deref().unwrap_or(""));
                }
            }
            M_VIEWER => self.toggle_viewer(),
            M_RECORD => self.toggle_mode(TabMode::Record),
            M_TEXT => self.toggle_mode(TabMode::Text),
            M_CLEAR_VIEW => {
                if let Some(t) = self.tabs.get_mut(self.tab) {
                    t.view = View::default();
                    t.view.rebuild(&t.rs);
                    t.view_changed();
                }
            }
            M_MORE => self.load_more(cfg),
            _ if (M_COPY_AS..M_COPY_AS + FORMATS.len() as u32).contains(&id) => {
                let f = FORMATS[(id - M_COPY_AS) as usize];
                if let Some(text) = self.export_text(f, true) {
                    clipboard::set_text(&text);
                }
            }
            _ if (M_SAVE_AS..M_SAVE_AS + FORMATS.len() as u32).contains(&id) => {
                let f = FORMATS[(id - M_SAVE_AS) as usize];
                if let Some(text) = self.export_text(f, false) {
                    // Le console hanno un percorso virtuale con «?» (vietato nei nomi di file): si toglie.
                    let stem = self.path.file_stem().map(|s| s.to_string_lossy().replace('?', "")).unwrap_or_else(|| "risultati".into());
                    let n = if self.tabs.len() > 1 { format!("-{}", self.tab + 1) } else { String::new() };
                    // CSV e TSV con il BOM: Excel li apre in UTF-8.
                    let text = if matches!(f, Format::Csv | Format::Tsv) { format!("\u{FEFF}{text}") } else { text };
                    return Out::Save { name: format!("{stem}{n}.{}", f.ext()), text };
                }
            }
            _ => {}
        }
        Out::None
    }

    /// Testo del risultato corrente nel formato `f`: la selezione (se `selection` e c'è) o tutte
    /// le righe caricate, nell'ordine mostrato.
    fn export_text(&self, f: Format, selection: bool) -> Option<String> {
        let t = self.current()?;
        let (n, m) = (t.n(), t.rs.columns.len());
        let (rows, cols) = match t.sel.filter(|_| selection) {
            Some(s) => s.ranges(n, m),
            None => (0..n, 0..m),
        };
        let table = self.stmts.get(t.stmt).and_then(|s| sv::guess_table(s)).unwrap_or_else(|| "tabella".into());
        Some(sv::export(f, &t.rs, &t.view.rows(rows), cols, true, &table))
    }

    // ---------- geometria ----------

    fn bar_buttons(&self, bar: Rect, d: Option<&Draw>, label: &str) -> Vec<(BarBtn, Rect, String)> {
        let y = bar.y + 4.0;
        let h = bar.h - 8.0;
        let conn_label = format!("● {label}  ▾");
        // Con una connessione scelta, tra il pallino e il nome c'è l'icona del motore.
        let icon_w = if self.conn.is_some() { CONN_ICON + 4.0 } else { 0.0 };
        let w = d.map_or(conn_label.chars().count() as f32 * 7.5, |d| d.r.ui_text_width(&conn_label)) + 20.0 + icon_w;
        let mut x = bar.x + 8.0;
        let mut out = Vec::new();
        let mut add = |b: BarBtn, w: f32, s: String| {
            out.push((b, Rect::new(x, y, w, h), s));
            x += w + 6.0;
        };
        add(BarBtn::Connection, w.min(bar.w * 0.4), conn_label);
        add(BarBtn::Run, 76.0, "▶ Esegui".into());
        add(BarBtn::RunAll, 70.0, "▶ Tutto".into());
        add(BarBtn::Cancel, 82.0, "■ Annulla".into());
        if !self.autocommit {
            add(BarBtn::Commit, 82.0, "✓ Commit".into());
            add(BarBtn::Rollback, 92.0, "↶ Rollback".into());
        }
        // Mai oltre la barra (a destra stanno i pulsanti risorse/sessioni): quelli che non ci
        // stanno si tolgono, gli ultimi per primi.
        let limit = bar.x + bar.w - 4.0;
        out.retain(|(_, r, _)| fits(r, limit));
        out
    }

    fn conn_label(&self) -> String {
        self.conn.clone().unwrap_or_else(|| tr("Scegli connessione").into())
    }

    /// Pulsante della barra sotto il punto.
    pub fn bar_button_at(&self, x: f32, y: f32) -> Option<(BarBtn, Rect)> {
        if !self.geo.bar.contains(x, y) {
            return None;
        }
        self.bar_buttons(self.geo.bar, None, &self.conn_label()).into_iter().find(|(_, r, _)| r.contains(x, y)).map(|(b, r, _)| (b, r))
    }

    /// Il punto è sulla barra o sul pannello risultati.
    pub fn contains(&self, x: f32, y: f32) -> bool {
        self.geo.bar.contains(x, y) || self.geo.results.contains(x, y)
    }

    /// Il punto è sul divisore trascinabile.
    pub fn over_divider(&self, x: f32, y: f32) -> bool {
        let r = self.geo.results;
        r.h > 0.0 && x >= r.x && x < r.x + r.w && (y - r.y).abs() <= 4.0
    }

    /// Schede: risultati, Messaggi (`tabs.len()`) e Traccia ([`TRACE_TAB`]).
    fn tab_rects(&self, d: Option<&Draw>) -> Vec<(usize, Rect, String)> {
        let r = self.geo.tabs;
        let mut x = r.x + 6.0;
        let mut out = Vec::new();
        let many = self.tabs.len() > 1;
        for k in 0..=self.tabs.len() + 1 {
            let i = if k == self.tabs.len() + 1 { TRACE_TAB } else { k };
            let label = if i == TRACE_TAB {
                tr("Traccia").to_string()
            } else if i == self.tabs.len() {
                tr("Messaggi").to_string()
            } else if many {
                fill("Risultati {}", &[&(i + 1).to_string()])
            } else {
                tr("Risultati").to_string()
            };
            let w = d.map_or(label.chars().count() as f32 * 7.0, |d| d.r.ui_text_width(&label)) + 20.0;
            out.push((i, Rect::new(x, r.y + 2.0, w, r.h - 4.0), label));
            x += w + 2.0;
        }
        out
    }

    fn current(&self) -> Option<&Tab> {
        if self.trace_tab {
            return None;
        }
        self.tabs.get(self.tab)
    }

    /// Scheda di righe di testo mostrata (Messaggi o Traccia): niente griglia.
    fn on_list(&self) -> bool {
        self.trace_tab || self.tab >= self.tabs.len()
    }

    /// Scorrimento e selezione della lista mostrata (Messaggi o Traccia).
    fn list_state(&mut self) -> (&mut f32, &mut Option<(usize, usize)>) {
        if self.trace_tab { (&mut self.trace_scroll, &mut self.trace_sel) } else { (&mut self.msg_scroll, &mut self.msg_sel) }
    }

    /// Righe della traccia aggiornate se ci sono voci nuove; con `follow` si resta in fondo.
    fn refresh_trace(&mut self) {
        if runner::trace::generation() == self.trace_gen {
            return;
        }
        let (generation, lines) = runner::trace::lines(comma());
        self.trace_gen = generation;
        // Voci tolte in cima dall'anello: la selezione non vale più.
        if lines.len() < self.trace.len() || lines.first() != self.trace.first() {
            self.trace_sel = None;
        }
        self.trace = lines;
        if self.trace_follow {
            self.trace_scroll = f32::MAX;
        }
    }

    /// Valore originale della cella corrente (`Some(None)` = `NULL`).
    fn cur_value(&self) -> Option<Option<String>> {
        let t = self.current()?;
        let s = t.sel?;
        let row = t.data_row(s.cur.0)?;
        Some(row.get(s.cur.1)?.as_deref().map(str::to_string))
    }

    /// Cella (riga, colonna) sotto il punto; `None` per la riga = intestazione, per la colonna =
    /// numero di riga. Fuori dalla griglia: `None`.
    fn cell_at(&self, x: f32, y: f32) -> Option<(Option<usize>, Option<usize>)> {
        let g = self.geo.grid;
        let t = self.current()?;
        if !g.contains(x, y) || t.mode != TabMode::Grid {
            return None;
        }
        let row = if y < g.y + HEAD_H { None } else { Some(((y - g.y - HEAD_H + t.scroll_y) / ROW_H).floor().max(0.0) as usize) };
        let col = if x < g.x + self.geo.num_w {
            None
        } else {
            let mut cx = g.x + self.geo.num_w - t.scroll_x;
            let mut found = None;
            for (k, w) in t.widths.iter().enumerate() {
                if x >= cx && x < cx + w {
                    found = Some(k);
                    break;
                }
                cx += w;
            }
            Some(found.unwrap_or(t.widths.len().saturating_sub(1)))
        };
        // Sotto l'ultima riga vale l'ultima.
        let n = t.n();
        Some((row.map(|r| r.min(n.saturating_sub(1))), col))
    }

    /// Riga della lista mostrata (Messaggi, contando le righe di tutti i messaggi, o Traccia)
    /// sotto il punto.
    fn msg_line_at(&self, y: f32) -> Option<usize> {
        let g = self.geo.grid;
        let scroll = if self.trace_tab { self.trace_scroll } else { self.msg_scroll };
        let k = ((y - g.y - 6.0 + scroll) / MSG_H).floor();
        let total: usize = self.msg_lines().len();
        (k >= 0.0 && total > 0).then(|| (k as usize).min(total - 1))
    }

    /// Righe della lista mostrata: (messaggio, testo della riga, prima riga del messaggio). Nella
    /// Traccia ogni voce è una riga.
    fn msg_lines(&self) -> Vec<(usize, &str, bool)> {
        if self.trace_tab {
            return self.trace.iter().enumerate().map(|(k, (l, _))| (k, l.as_str(), true)).collect();
        }
        let mut out = Vec::new();
        for (k, m) in self.msgs.iter().enumerate() {
            let mut first = true;
            for line in m.text.lines() {
                out.push((k, line, first));
                first = false;
            }
            if first {
                out.push((k, "", true));
            }
        }
        out
    }

    // ---------- mouse ----------

    /// Click sinistro sulla barra o sui risultati.
    pub fn mouse_down(&mut self, x: f32, y: f32, shift: bool, ctrl: bool, cfg: &SqlConfig) -> Out {
        if let Some((b, r)) = self.bar_button_at(x, y) {
            self.grid_focus = false;
            return match b {
                BarBtn::Connection => Out::Menu(self.connection_menu(cfg), r.x, r.y + r.h + 2.0),
                BarBtn::Run => Out::Run { all: false },
                BarBtn::RunAll => Out::Run { all: true },
                BarBtn::Cancel => {
                    self.cancel();
                    Out::None
                }
                BarBtn::Commit => Out::Commit,
                BarBtn::Rollback => Out::Rollback,
            };
        }
        if self.over_divider(x, y) {
            self.drag = Drag::Divider { y0: y, h0: self.geo.results.h };
            return Out::Capture;
        }
        if !self.geo.results.contains(x, y) {
            return Out::None;
        }
        self.grid_focus = true;
        self.filter_focus = false;
        if let Some(out) = self.bar_down(x, y) {
            return out;
        }
        if let Some((tool, r)) = self.tools.iter().find(|(r, _)| r.contains(x, y)).map(|(r, t)| (*t, *r)) {
            if tool == Tool::Filter {
                self.filter_focus = true;
                if let Some(p) = self.filter_caret_at(x)
                    && let Some(t) = self.tabs.get_mut(self.tab)
                {
                    t.filter_edit.move_to(p, shift);
                }
                self.drag = Drag::Filter;
                return Out::Capture;
            }
            return self.tool(tool, r);
        }
        if let Some((i, _, _)) = self.tab_rects(None).into_iter().find(|(_, r, _)| r.contains(x, y)) {
            self.trace_tab = i == TRACE_TAB;
            if !self.trace_tab {
                self.tab = i;
            }
            return Out::None;
        }
        if let Some(r) = self.more_rect
            && r.contains(x, y)
        {
            self.load_more(cfg);
            return Out::None;
        }
        if self.log_rect.is_some_and(|r| r.contains(x, y)) {
            open_log();
            return Out::None;
        }
        if self.geo.viewer.w > 0.0 && self.geo.viewer.contains(x, y) {
            return self.viewer_click(x, y);
        }
        if self.on_list() {
            return self.msgs_mouse_down(x, y, shift);
        }
        let mode = self.tabs[self.tab].mode;
        if mode == TabMode::Record {
            self.record_click(x, y);
            return Out::None;
        }
        let Some((row, col)) = self.cell_at(x, y) else { return Out::None };
        let tab = self.tab;
        let t = &mut self.tabs[tab];
        let n = t.n();
        if n == 0 && row.is_some() {
            return Out::None;
        }
        let (kind, cell) = match (row, col) {
            (None, Some(c)) if !ctrl && !shift => {
                // Click sull'intestazione: ordina al rilascio (o seleziona colonne trascinando).
                self.drag = Drag::Header { col: c };
                return Out::Capture;
            }
            (None, Some(c)) => (SelKind::Cols, (0, c)),
            (Some(r), None) => (SelKind::Rows, (r, 0)),
            (Some(r), Some(c)) => (SelKind::Cells, (r, c)),
            (None, None) => {
                // Angolo in alto a sinistra: tutto.
                t.sel = Some(Sel { kind: SelKind::Rows, anchor: (0, 0), cur: (n.saturating_sub(1), 0) });
                return Out::None;
            }
        };
        match &mut t.sel {
            Some(s) if shift && s.kind == kind => s.cur = cell,
            _ => t.sel = Some(Sel { kind, anchor: cell, cur: cell }),
        }
        self.drag = Drag::Select;
        Out::Capture
    }

    /// Click su una scrollbar: sul pollice si trascina, sulla traccia si scorre di una pagina.
    fn bar_down(&mut self, x: f32, y: f32) -> Option<Out> {
        let (which, vertical, bar, hit) = self.bars.iter().find_map(|&(w, v, b)| b.press(x, y).map(|h| (w, v, b, h)))?;
        match hit {
            Hit::Thumb { off } => {
                self.drag = Drag::Bar { which, vertical, off };
                Some(Out::Capture)
            }
            Hit::Track { forward } => {
                self.set_scroll(which, vertical, bar.page(forward));
                Some(Out::None)
            }
        }
    }

    /// Imposta lo scorrimento di un'area (il disegno successivo lo riporta nei limiti).
    fn set_scroll(&mut self, which: Scroll, vertical: bool, v: f32) {
        match which {
            Scroll::Msgs => {
                self.msg_scroll = v;
                return;
            }
            Scroll::Viewer => {
                self.viewer.set_scroll(v);
                return;
            }
            Scroll::Trace => {
                // Trascinando via dal fondo si smette di seguire le voci nuove; tornati in fondo si riprende.
                self.trace_scroll = v;
                let max = self.bars.iter().find(|(w, _, _)| *w == Scroll::Trace).map_or(0.0, |(_, _, b)| b.max);
                self.trace_follow = v >= max - 0.5;
                return;
            }
            _ => {}
        }
        let tab = self.tab;
        let Some(t) = self.tabs.get_mut(tab) else { return };
        match (which, vertical) {
            (Scroll::Grid, true) => t.scroll_y = v,
            (Scroll::Grid, false) => t.scroll_x = v,
            (Scroll::Text, true) => t.text_y = v,
            (Scroll::Text, false) => t.text_x = v,
            (Scroll::Record, _) => t.rec_y = v,
            _ => {}
        }
    }

    /// Click su uno strumento a destra delle schede.
    fn tool(&mut self, tool: Tool, r: Rect) -> Out {
        match tool {
            Tool::Filter => self.filter_focus = true,
            Tool::FilterClear => self.set_filter(""),
            Tool::Mode => {
                let target = if self.current().is_some_and(|t| t.mode == TabMode::Grid) { TabMode::Text } else { TabMode::Grid };
                self.set_mode(target);
            }
            Tool::Menu => return Out::Menu(self.results_menu(), (r.x + r.w - 240.0).max(self.geo.results.x), r.y + r.h + 2.0),
        }
        Out::None
    }

    /// Click nella scheda Messaggi: pulsanti dell'errore o selezione di righe.
    fn msgs_mouse_down(&mut self, x: f32, y: f32, shift: bool) -> Out {
        if let Some(&(_, k, b)) = self.msg_btns.iter().find(|(r, _, _)| r.contains(x, y)) {
            match b {
                MsgBtn::Copy => {
                    clipboard::set_text(&self.msgs[k].text.replace('\n', "\r\n"));
                }
                MsgBtn::Goto => {
                    if let Some((a, z, _)) = &self.msgs[k].at {
                        self.grid_focus = false;
                        return Out::Goto(*a, *z);
                    }
                }
            }
            return Out::None;
        }
        let Some(line) = self.msg_line_at(y) else { return Out::None };
        let (_, sel) = self.list_state();
        *sel = match *sel {
            Some((a, _)) if shift => Some((a, line)),
            _ => Some((line, line)),
        };
        self.drag = Drag::Msgs;
        Out::Capture
    }

    /// Doppio click: apre il visualizzatore sulla cella, o porta all'errore nell'editor.
    pub fn double_click(&mut self, x: f32, y: f32) -> Out {
        if !self.geo.results.contains(x, y) || self.over_divider(x, y) {
            return Out::None;
        }
        if self.tools.iter().any(|(r, t)| *t == Tool::Filter && r.contains(x, y)) {
            self.grid_focus = true;
            self.filter_focus = true;
            if let Some(p) = self.filter_caret_at(x) {
                if let Some(t) = self.tabs.get_mut(self.tab) {
                    t.filter_edit.select_word(p);
                }
            }
            return Out::None;
        }
        if self.trace_tab {
            return Out::None;
        }
        if self.tab >= self.tabs.len() {
            if let Some(line) = self.msg_line_at(y)
                && let Some(&(k, _, _)) = self.msg_lines().get(line)
                && let Some((a, z, _)) = &self.msgs[k].at
            {
                self.grid_focus = false;
                return Out::Goto(*a, *z);
            }
            return Out::None;
        }
        if let Some((Some(_), Some(_))) = self.cell_at(x, y) {
            self.viewer_open = true;
        } else if self.tabs[self.tab].mode == TabMode::Record && self.geo.grid.contains(x, y) {
            self.viewer_open = true;
        }
        Out::None
    }

    /// Tasto destro sui risultati: seleziona la cella sotto il punto (se fuori dalla selezione) e
    /// restituisce il menu dei risultati.
    pub fn context_menu(&mut self, x: f32, y: f32) -> Option<Menu> {
        if !self.geo.results.contains(x, y) || self.geo.tabs.contains(x, y) {
            return None;
        }
        self.grid_focus = true;
        if let Some((Some(r), Some(c))) = self.cell_at(x, y)
            && let Some(t) = self.tabs.get_mut(self.tab)
        {
            let n = t.n();
            let inside = t.sel.is_some_and(|s| {
                let (rr, cc) = s.ranges(n, t.rs.columns.len());
                rr.contains(&r) && cc.contains(&c)
            });
            if !inside {
                t.sel = Some(Sel { kind: SelKind::Cells, anchor: (r, c), cur: (r, c) });
            }
        }
        Some(self.results_menu())
    }

    /// Mouse trascinato dopo [`SqlPanel::mouse_down`]; `avail` = altezza di testo + risultati.
    pub fn mouse_drag(&mut self, x: f32, y: f32, avail: f32) {
        match self.drag {
            Drag::Divider { y0, h0 } => {
                self.height = (h0 - (y - y0)).clamp(MIN_H, (avail - MIN_H).max(MIN_H));
            }
            Drag::Header { col } => {
                if let Some((_, Some(c))) = self.cell_at(x, y.clamp(self.geo.grid.y + 1.0, self.geo.grid.y + HEAD_H - 1.0))
                    && c != col
                    && let Some(t) = self.tabs.get_mut(self.tab)
                {
                    t.sel = Some(Sel { kind: SelKind::Cols, anchor: (0, col), cur: (0, c) });
                    self.drag = Drag::Select;
                }
            }
            Drag::Select => {
                let g = self.geo.grid;
                // Fuori dalla griglia si resta sul bordo.
                let cx = x.clamp(g.x + self.geo.num_w + 1.0, g.x + g.w - 1.0);
                let cy = y.clamp(g.y + HEAD_H + 1.0, g.y + g.h - 1.0);
                if let Some((Some(r), c)) = self.cell_at(cx, cy)
                    && let Some(t) = self.tabs.get_mut(self.tab)
                    && let Some(s) = &mut t.sel
                {
                    match s.kind {
                        SelKind::Cells => s.cur = (r, c.unwrap_or(s.cur.1)),
                        SelKind::Rows => s.cur = (r, 0),
                        SelKind::Cols => s.cur = (0, c.unwrap_or(s.cur.1)),
                    }
                    self.ensure_visible();
                }
            }
            Drag::Msgs => {
                let g = self.geo.grid;
                if let Some(line) = self.msg_line_at(y.clamp(g.y + 1.0, g.y + g.h - 1.0))
                    && let (_, Some(s)) = self.list_state()
                {
                    s.1 = line;
                }
            }
            Drag::Filter => {
                if let Some(p) = self.filter_caret_at(x)
                    && let Some(t) = self.tabs.get_mut(self.tab)
                {
                    t.filter_edit.move_to(p, true);
                }
            }
            Drag::Bar { which, vertical, off } => {
                if let Some(v) = self.bars.iter().find(|(w, vt, _)| *w == which && *vt == vertical).map(|(_, _, b)| b.drag(off, x, y)) {
                    self.set_scroll(which, vertical, v);
                }
            }
            Drag::None => {}
        }
    }

    pub fn mouse_up(&mut self) {
        if let Drag::Header { col } = self.drag
            && let Some(t) = self.tabs.get_mut(self.tab)
        {
            t.view.toggle_sort(col, &t.rs);
            t.view_changed();
        }
        self.drag = Drag::None;
    }

    /// Si sta trascinando il divisore (cursore di ridimensionamento anche fuori dalla riga).
    pub fn dragging_divider(&self) -> bool {
        matches!(self.drag, Drag::Divider { .. })
    }

    /// Dove aprire il menu delle connessioni (sotto il suo pulsante).
    pub fn menu_anchor(&self) -> (f32, f32) {
        self.bar_buttons(self.geo.bar, None, &self.conn_label())
            .into_iter()
            .find(|(b, _, _)| *b == BarBtn::Connection)
            .map_or((self.geo.bar.x + 8.0, self.geo.bar.y + self.geo.bar.h), |(_, r, _)| (r.x, r.y + r.h + 2.0))
    }

    /// Rotella sui risultati (`horizontal` con Shift).
    pub fn wheel(&mut self, x: f32, y: f32, delta: i32, horizontal: bool) -> bool {
        if !self.geo.results.contains(x, y) {
            return false;
        }
        let dy = -(delta as f32) / 120.0 * ROW_H * 3.0;
        if self.geo.viewer.w > 0.0 && self.geo.viewer.contains(x, y) {
            self.viewer.scroll(dy);
            return true;
        }
        if self.trace_tab {
            self.trace_scroll = (self.trace_scroll + dy).max(0.0);
            // Verso l'alto si smette di seguire le voci nuove; tornati in fondo si riprende.
            let view_h = (self.geo.grid.h - 12.0).max(MSG_H);
            self.trace_follow = self.trace_scroll + view_h >= self.trace.len() as f32 * MSG_H;
            return true;
        }
        let tab = self.tab;
        match self.tabs.get_mut(tab) {
            Some(t) if t.mode == TabMode::Text && horizontal => t.text_x = (t.text_x + dy * 2.0).max(0.0),
            Some(t) if t.mode == TabMode::Text => t.text_y = (t.text_y + dy).max(0.0),
            Some(t) if t.mode == TabMode::Record => t.rec_y = (t.rec_y + dy).max(0.0),
            Some(t) if horizontal => t.scroll_x += dy * 2.0,
            Some(t) => t.scroll_y += dy,
            None => self.msg_scroll = (self.msg_scroll + dy).max(0.0),
        }
        self.clamp_scroll();
        true
    }

    /// Chiave per l'effetto hover (cambia → ridisegno).
    pub fn hover_key(&self, x: f32, y: f32) -> u32 {
        if let Some((b, _)) = self.bar_button_at(x, y) {
            return 1 + b as u32;
        }
        if let Some((i, _, _)) = self.tab_rects(None).into_iter().find(|(_, r, _)| r.contains(x, y)) {
            return if i == TRACE_TAB { 199 } else { 10 + (i as u32).min(180) };
        }
        if self.over_divider(x, y) {
            return 9;
        }
        if let Some(k) = self.tools.iter().position(|(r, _)| r.contains(x, y)) {
            return 200 + k as u32;
        }
        if let Some(k) = self.msg_btns.iter().position(|(r, _, _)| r.contains(x, y)) {
            return 300 + k as u32;
        }
        if self.more_rect.is_some_and(|r| r.contains(x, y)) {
            return 7;
        }
        if self.log_rect.is_some_and(|r| r.contains(x, y)) {
            return 8;
        }
        let k = self.viewer.hover_key(x, y);
        if k != 0 {
            return 400 + k;
        }
        0
    }

    /// Il punto è su qualcosa di cliccabile (cursore a mano).
    pub fn clickable(&self, x: f32, y: f32) -> bool {
        self.bar_button_at(x, y).is_some()
            || self.tools.iter().any(|(r, t)| *t != Tool::Filter && r.contains(x, y))
            || self.msg_btns.iter().any(|(r, _, _)| r.contains(x, y))
            || self.more_rect.is_some_and(|r| r.contains(x, y))
            || self.log_rect.is_some_and(|r| r.contains(x, y))
            || self.viewer.hover_key(x, y) != 0
    }

    /// Testo del tooltip del pulsante sotto il punto.
    pub fn tooltip_at(&self, x: f32, y: f32) -> Option<(Rect, &'static str)> {
        if let Some((r, t)) = self.tools.iter().find(|(r, _)| r.contains(x, y)) {
            let text = match t {
                Tool::Filter => "Filtra le righe già caricate (non la tabella): testo cercato in tutte le colonne (Ctrl+F)",
                Tool::FilterClear => "Togli il filtro",
                Tool::Mode => "Griglia o tabella di testo a passo fisso (copiabile)",
                Tool::Menu => "Copia, esporta, vista record, visualizzatore di valore",
            };
            return Some((*r, text));
        }
        if let Some(r) = self.log_rect.filter(|r| r.contains(x, y)) {
            return Some((r, "Apri %LOCALAPPDATA%\\spritzer\\sql-trace.log (stesse voci, con la data; senza password)"));
        }
        let (b, r) = self.bar_button_at(x, y)?;
        let text = match b {
            BarBtn::Connection => "Connessione del file (ricordata per file)",
            BarBtn::Run => "Esegui l'istruzione sotto il cursore o la selezione (Ctrl+Invio)",
            BarBtn::RunAll => "Esegui tutto il file (Ctrl+Shift+Invio)",
            BarBtn::Cancel => "Annulla la query in corso (SQLCancel) e le istruzioni rimanenti",
            BarBtn::Commit => "Conferma la transazione aperta (modalità Commit)",
            BarBtn::Rollback => "Annulla la transazione aperta (modalità Commit)",
        };
        Some((r, text))
    }

    // ---------- tastiera ----------

    fn page_rows(&self) -> usize {
        (((self.geo.grid.h - HEAD_H) / ROW_H).floor() as usize).saturating_sub(1).max(1)
    }

    /// Posizione nel testo del filtro sotto l'ascissa `x` (secondo le misure dell'ultimo disegno).
    fn filter_caret_at(&self, x: f32) -> Option<usize> {
        let (field, _) = self.tools.iter().find(|(_, t)| *t == Tool::Filter).copied()?;
        let scroll = self.tabs.get(self.tab).map_or(0.0, |t| t.filter_edit.scroll);
        let rel = x - (field.x + 7.0 - scroll);
        Some(caret_at_measure(&self.filter_carets, rel))
    }

    /// Allinea la vista del risultato al testo del campo del filtro, se è cambiato.
    fn apply_filter_edit(&mut self) {
        let Some(t) = self.tabs.get_mut(self.tab) else { return };
        if t.view.filter == t.filter_edit.text {
            return;
        }
        let text = t.filter_edit.text.clone();
        t.view.set_filter(&text, &t.rs);
        t.view_changed();
    }

    /// Carattere scritto con il filtro attivo (sostituisce la selezione, cursore compreso).
    pub fn char_unit(&mut self, unit: u16) {
        if !self.filter_focus {
            return;
        }
        let code = match unit {
            0xD800..=0xDBFF => {
                self.pending_surrogate = Some(unit);
                return;
            }
            0xDC00..=0xDFFF => match self.pending_surrogate.take() {
                Some(hi) => 0x10000 + (((hi as u32) - 0xD800) << 10) + (unit as u32 - 0xDC00),
                None => return,
            },
            _ => {
                self.pending_surrogate = None;
                unit as u32
            }
        };
        let Some(ch) = char::from_u32(code).filter(|c| !c.is_control()) else { return };
        if let Some(t) = self.tabs.get_mut(self.tab) {
            t.filter_edit.char(ch);
        }
        self.apply_filter_edit();
    }

    fn set_filter(&mut self, text: &str) {
        if let Some(t) = self.tabs.get_mut(self.tab) {
            t.filter_edit = LineEdit::new(text, false);
            t.view.set_filter(text, &t.rs);
            t.view_changed();
        }
    }

    fn set_mode(&mut self, mode: TabMode) {
        if let Some(t) = self.tabs.get_mut(self.tab) {
            t.mode = mode;
            if mode == TabMode::Text {
                self.viewer_open = false;
            }
            if mode == TabMode::Record && t.sel.is_none() && t.n() > 0 {
                t.sel = Some(Sel::default());
            }
        }
    }

    fn toggle_mode(&mut self, mode: TabMode) {
        let cur = self.current().map(|t| t.mode);
        self.set_mode(if cur == Some(mode) { TabMode::Grid } else { mode });
    }

    fn toggle_viewer(&mut self) {
        if self.current().is_some_and(|t| t.mode != TabMode::Text) {
            self.viewer_open = !self.viewer_open;
        }
    }

    /// Tasto con la griglia (o i messaggi) attiva. `None` = non gestito.
    pub fn key(&mut self, vk: u16, ctrl: bool, shift: bool) -> Option<Out> {
        if self.filter_focus {
            if vk == 0x1B {
                let empty = self.current().is_none_or(|t| t.filter_edit.text.is_empty());
                if empty {
                    self.filter_focus = false;
                } else {
                    self.set_filter("");
                }
                return Some(Out::None);
            }
            if vk == 0x0D || vk == 0x28 {
                self.filter_focus = false;
                return Some(Out::None);
            }
            let before = self.current().map(|t| t.filter_edit.text.clone()).unwrap_or_default();
            let mut edit_key = EditKey::Done;
            if ctrl && vk == 0x43 {
                // Ctrl+C: la selezione, oppure tutto il filtro (mai le celle della griglia).
                if let Some(t) = self.current() {
                    let (a, b) = t.filter_edit.sel();
                    let text = if a < b { &t.filter_edit.text[a..b] } else { &t.filter_edit.text[..] };
                    clipboard::set_text(text);
                }
            } else if ctrl && vk == 0x56 {
                // Ctrl+V: su una riga sola, gli a capo diventano spazi.
                if let Some(raw) = clipboard::get_text() {
                    let text = sv::normalize_filter_paste(&raw);
                    if let Some(t) = self.tabs.get_mut(self.tab) {
                        t.filter_edit.insert(&text);
                    }
                }
            } else if let Some(t) = self.tabs.get_mut(self.tab) {
                edit_key = t.filter_edit.key(vk, ctrl, shift);
            }
            if self.current().is_some_and(|t| t.filter_edit.text != before) {
                self.apply_filter_edit();
            }
            return match edit_key {
                EditKey::Char | EditKey::Ignored => None,
                EditKey::Done => Some(Out::None),
            };
        }
        if vk == 0x1B {
            if self.viewer_open {
                self.viewer_open = false;
            } else if self.current().is_some_and(|t| t.mode != TabMode::Grid) {
                self.set_mode(TabMode::Grid);
            } else {
                self.grid_focus = false;
            }
            return Some(Out::None);
        }
        if ctrl && vk == 0x43 {
            self.copy(shift);
            return Some(Out::None);
        }
        // Shift+F10 o tasto Menu: menu dei risultati.
        if vk == 0x5D || (shift && vk == 0x79) {
            let g = self.geo.grid;
            return Some(Out::Menu(self.results_menu(), g.x + 40.0, g.y + HEAD_H));
        }
        if self.on_list() {
            return self.msgs_key(vk, ctrl, shift);
        }
        if ctrl && vk == 0x46 {
            if self.current().is_some() {
                self.filter_focus = true;
                if let Some(t) = self.tabs.get_mut(self.tab) {
                    t.filter_edit.select_all();
                }
            }
            return Some(Out::None);
        }
        if ctrl && shift && vk == 0x52 {
            self.toggle_mode(TabMode::Record);
            return Some(Out::None);
        }
        if vk == 0x0D && !ctrl {
            self.toggle_viewer();
            return Some(Out::None);
        }
        let mode = self.tabs[self.tab].mode;
        match mode {
            TabMode::Record => return self.record_key(vk).then_some(Out::None),
            TabMode::Text => {
                let t = &mut self.tabs[self.tab];
                let page = (self.geo.grid.h - 20.0).max(ROW_H);
                match vk {
                    0x26 => t.text_y -= ROW_H,
                    0x28 => t.text_y += ROW_H,
                    0x21 => t.text_y -= page,
                    0x22 => t.text_y += page,
                    0x25 => t.text_x -= 40.0,
                    0x27 => t.text_x += 40.0,
                    0x24 => (t.text_x, t.text_y) = (0.0, 0.0),
                    _ => return None,
                }
                t.text_x = t.text_x.max(0.0);
                t.text_y = t.text_y.max(0.0);
                return Some(Out::None);
            }
            TabMode::Grid => {}
        }
        let page = self.page_rows();
        let tab = self.tab;
        let t = &mut self.tabs[tab];
        let (n, m) = (t.n(), t.rs.columns.len());
        if n == 0 || m == 0 {
            return Some(Out::None);
        }
        if ctrl && vk == 0x41 {
            t.sel = Some(Sel { kind: SelKind::Rows, anchor: (0, 0), cur: (n - 1, 0) });
            return Some(Out::None);
        }
        let s = t.sel.unwrap_or_default();
        let (r, c) = s.cur;
        let to = match vk {
            0x25 => (r, c.saturating_sub(1)),
            0x27 => (r, (c + 1).min(m - 1)),
            0x26 => (r.saturating_sub(1), c),
            0x28 => ((r + 1).min(n - 1), c),
            0x21 => (r.saturating_sub(page), c),
            0x22 => ((r + page).min(n - 1), c),
            0x24 if ctrl => (0, 0),
            0x23 if ctrl => (n - 1, m - 1),
            0x24 => (r, 0),
            0x23 => (r, m - 1),
            _ => return None,
        };
        t.sel = Some(if shift && s.kind == SelKind::Cells { Sel { cur: to, ..s } } else { Sel { kind: SelKind::Cells, anchor: to, cur: to } });
        self.ensure_visible();
        Some(Out::None)
    }

    /// Tasti nella scheda Messaggi: frecce per la selezione di righe, Ctrl+A, Invio sull'errore.
    fn msgs_key(&mut self, vk: u16, ctrl: bool, shift: bool) -> Option<Out> {
        let total = self.msg_lines().len();
        if total == 0 {
            return None;
        }
        if ctrl && vk == 0x41 {
            *self.list_state().1 = Some((0, total - 1));
            return Some(Out::None);
        }
        let (a, cur) = self.list_state().1.unwrap_or((0, 0));
        let to = match vk {
            0x26 => cur.saturating_sub(1),
            0x28 => (cur + 1).min(total - 1),
            0x24 => 0,
            0x23 => total - 1,
            0x0D if self.trace_tab => return Some(Out::None),
            0x0D => {
                let k = self.msg_lines()[cur].0;
                if let Some((p, z, _)) = &self.msgs[k].at {
                    self.grid_focus = false;
                    return Some(Out::Goto(*p, *z));
                }
                return Some(Out::None);
            }
            _ => return None,
        };
        let view_h = (self.geo.grid.h - 12.0).max(MSG_H);
        let (scroll, sel) = self.list_state();
        *sel = Some(if shift { (a, to) } else { (to, to) });
        // Riga visibile.
        let top = to as f32 * MSG_H;
        if top < *scroll {
            *scroll = top;
        } else if top + MSG_H > *scroll + view_h {
            *scroll = top + MSG_H - view_h;
        }
        if self.trace_tab {
            self.trace_follow = to + 1 == total;
        }
        Some(Out::None)
    }

    /// Copia la selezione (o, senza selezione, il risultato intero) in TSV — in modalità testo la
    /// tabella di testo; nei Messaggi le righe selezionate (o tutte). L'intestazione con `header`
    /// o se sono selezionate colonne intere.
    pub fn copy(&self, header: bool) {
        let Some(t) = self.current() else {
            let lines = self.msg_lines();
            let sel = if self.trace_tab { self.trace_sel } else { self.msg_sel };
            let text: Vec<&str> = match sel {
                Some((a, b)) => lines[a.min(b)..=a.max(b).min(lines.len().saturating_sub(1))].iter().map(|l| l.1).collect(),
                None => lines.iter().map(|l| l.1).collect(),
            };
            clipboard::set_text(&text.join("\r\n"));
            return;
        };
        if t.mode == TabMode::Text {
            if let Some(text) = self.export_text(Format::Text, false) {
                clipboard::set_text(&text);
            }
            return;
        }
        let (n, m) = (t.n(), t.rs.columns.len());
        let (rows, cols, head) = match t.sel {
            Some(s) => {
                let (rr, cc) = s.ranges(n, m);
                (rr, cc, header || s.kind == SelKind::Cols)
            }
            None => (0..n, 0..m, true),
        };
        clipboard::set_text(&sv::export(Format::Tsv, &t.rs, &t.view.rows(rows), cols, head, ""));
    }

    fn clamp_scroll(&mut self) {
        let g = self.geo.grid;
        let num_w = self.geo.num_w;
        if let Some(t) = self.tabs.get_mut(self.tab) {
            let content_h = t.n() as f32 * ROW_H;
            let view_h = (g.h - HEAD_H - BAR).max(ROW_H);
            t.scroll_y = t.scroll_y.clamp(0.0, (content_h - view_h).max(0.0));
            let content_w: f32 = t.widths.iter().sum();
            let view_w = (g.w - num_w - BAR).max(10.0);
            t.scroll_x = t.scroll_x.clamp(0.0, (content_w - view_w).max(0.0));
        }
    }

    /// Scorre perché la cella corrente della selezione sia visibile.
    fn ensure_visible(&mut self) {
        let g = self.geo.grid;
        let num_w = self.geo.num_w;
        let Some(t) = self.tabs.get_mut(self.tab) else { return };
        let Some(s) = t.sel else { return };
        let (r, c) = s.cur;
        let view_h = (g.h - HEAD_H - BAR).max(ROW_H);
        let top = r as f32 * ROW_H;
        if top < t.scroll_y {
            t.scroll_y = top;
        } else if top + ROW_H > t.scroll_y + view_h {
            t.scroll_y = top + ROW_H - view_h;
        }
        if s.kind != SelKind::Rows && c < t.widths.len() {
            let left: f32 = t.widths[..c].iter().sum();
            let w = t.widths[c];
            let view_w = (g.w - num_w - BAR).max(10.0);
            if left < t.scroll_x {
                t.scroll_x = left;
            } else if left + w > t.scroll_x + view_w {
                t.scroll_x = left + w - view_w;
            }
        }
        self.clamp_scroll();
    }

    // ---------- disegno ----------

    /// Disegna la barra SQL nel rettangolo `bar`.
    pub fn draw_bar(&mut self, d: &mut Draw, bar: Rect, t: &Theme, hover: Option<(f32, f32)>, cfg: &SqlConfig) {
        self.geo.bar = bar;
        self.autocommit = cfg.autocommit;
        d.fill(bar.x, bar.y, bar.w, bar.h, hex(t.mantle));
        d.fill(bar.x, bar.y + bar.h - 1.0, bar.w, 1.0, hex(t.surface));
        let label = self.conn_label();
        let conn = self.conn.as_deref().and_then(|n| cfg.find(n));
        let dot = conn.and_then(|c| parse_color(&c.color)).unwrap_or(if conn.is_some() { t.ok } else { t.muted });
        let hovered = |r: &Rect| hover.is_some_and(|(x, y)| r.contains(x, y));
        let mut right = bar.x;
        for (b, r, text) in self.bar_buttons(bar, Some(d), &label) {
            let enabled = match b {
                BarBtn::Cancel => self.running(),
                BarBtn::Run | BarBtn::RunAll => !self.running(),
                BarBtn::Commit | BarBtn::Rollback => !self.running() && self.conn.as_deref().is_some_and(runner::is_open),
                BarBtn::Connection => true,
            };
            if hovered(&r) && enabled {
                d.fill(r.x, r.y, r.w, r.h, hex(t.surface));
            }
            d.outline(r.x, r.y, r.w, r.h, hex(t.surface), 1.0);
            let fg = if !enabled {
                hex(t.muted).with_alpha(0.5)
            } else if matches!(b, BarBtn::Run | BarBtn::RunAll | BarBtn::Commit) {
                hex(t.ok)
            } else if matches!(b, BarBtn::Rollback) {
                hex(t.warn)
            } else {
                hex(t.fg)
            };
            if b == BarBtn::Connection {
                // Pallino nel colore della connessione, poi il nome (dato dell'utente: non tradotto).
                d.ui_text("●", r.x + 10.0, r.y + (r.h - 17.0) / 2.0, 14.0, r.h, hex(dot));
                let mut tx = r.x + 24.0;
                // Icona del motore (stessa larghezza riservata in `bar_buttons`).
                if self.conn.is_some() {
                    if let Some(c) = conn {
                        Icon::Sql(c.engine()).draw(d, t, tx, r.y + (r.h - CONN_ICON) / 2.0, CONN_ICON, 1.0);
                    }
                    tx += CONN_ICON + 4.0;
                }
                let rest = text.trim_start_matches('●').trim_start();
                d.text(rest, tx, r.y + (r.h - 17.0) / 2.0, (r.x + r.w - tx - 4.0).max(0.0), r.h, fg, Font::Ui);
            } else {
                let lw = d.r.ui_text_width(&text);
                d.ui_text(&text, r.x + (r.w - lw) / 2.0, r.y + (r.h - 17.0) / 2.0, r.w, r.h, fg);
            }
            right = r.x + r.w;
        }
        // Stato a destra: in esecuzione, sola lettura, colore (conferma per le modifiche).
        let mut status = String::new();
        if self.running() {
            status = match self.batch {
                Some((i, n)) => fill("in esecuzione (blocco {} di {})…", &[&i.to_string(), &n.to_string()]),
                None => tr("in esecuzione…").into(),
            };
        } else if conn.is_some_and(|c| c.read_only) {
            status = tr("sola lettura").into();
        } else if !cfg.autocommit {
            status = tr("commit manuale").into();
        } else if conn.is_some_and(|c| parse_color(&c.color).is_some()) && cfg.confirm_writes {
            status = tr("modifiche con conferma").into();
        }
        if !status.is_empty() {
            let w = d.r.ui_text_width(&status);
            let x = (bar.x + bar.w - w - 12.0).max(right + 10.0);
            // Se non ci sta tutto accanto ai pulsanti non si disegna (non deve sovrapporsi).
            if x + w <= bar.x + bar.w - 4.0 {
                d.ui_text(&status, x, bar.y + 6.0, bar.x + bar.w - x, 18.0, hex(if self.running() { t.warn } else { t.muted }));
            }
        }
    }

    /// Sottolinea nell'editor il testo indicato dall'ultimo errore (finché il testo non cambia).
    pub fn draw_mark(&mut self, d: &mut Draw, buf: &Buffer, geo: &EditorGeo, scroll: (f32, f32), t: &Theme) {
        let Some(m) = &mut self.mark else { return };
        match m.version {
            None => m.version = Some(buf.version),
            Some(v) if v != buf.version => {
                self.mark = None;
                return;
            }
            _ => {}
        }
        let (area, lh, cw) = (geo.text, geo.line_h, geo.cw);
        if area.w <= 0.0 || lh <= 0.0 {
            return;
        }
        let x_text = area.x + geo.gutter;
        d.push_clip(x_text, area.y, (area.w - geo.gutter).max(0.0), area.h);
        for line in m.from.line..=m.to.line.min(buf.lines.len().saturating_sub(1)) {
            let Some(l) = buf.lines.get(line) else { break };
            let y = area.y + line as f32 * lh - scroll.1;
            if y + lh < area.y || y > area.y + area.h {
                continue;
            }
            let c0 = if line == m.from.line { vcol(l, m.from.col.min(l.len())) } else { 0 };
            let c1 = if line == m.to.line { vcol(l, m.to.col.min(l.len())) } else { vcol(l, l.len()) };
            let x0 = x_text - scroll.0 + c0 as f32 * cw;
            let w = (c1.saturating_sub(c0)).max(1) as f32 * cw;
            d.fill(x0, y, w, lh, hex(t.err).with_alpha(0.16));
            d.fill(x0, y + lh - 2.0, w, 2.0, hex(t.err));
        }
        d.pop_clip();
    }

    /// Disegna il pannello risultati in `r` (vuoto se 0 di altezza).
    pub fn draw_results(&mut self, d: &mut Draw, r: Rect, t: &Theme, hover: Option<(f32, f32)>, focused: bool) {
        self.geo.results = r;
        self.tools.clear();
        self.msg_btns.clear();
        self.more_rect = None;
        self.log_rect = None;
        self.bars.clear();
        if self.trace_tab {
            self.refresh_trace();
        }
        if r.h <= 0.0 {
            self.geo.tabs = Rect::new(r.x, r.y, 0.0, 0.0);
            self.geo.grid = self.geo.tabs;
            self.geo.viewer = self.geo.tabs;
            self.geo.status = self.geo.tabs;
            return;
        }
        d.push_clip(r.x, r.y, r.w, r.h);
        d.fill(r.x, r.y, r.w, r.h, hex(t.bg));
        let divider_hot = matches!(self.drag, Drag::Divider { .. }) || hover.is_some_and(|(x, y)| self.over_divider(x, y));
        d.fill(r.x, r.y, r.w, if divider_hot { 3.0 } else { 1.0 }, hex(if divider_hot { t.accent } else { t.surface }));
        // Schede.
        self.geo.tabs = Rect::new(r.x, r.y + 1.0, r.w, TABS_H);
        let tabs = self.geo.tabs;
        d.fill(tabs.x, tabs.y, tabs.w, tabs.h, hex(t.mantle));
        let mut tabs_end = tabs.x;
        for (i, rr, label) in self.tab_rects(Some(d)) {
            let active = if self.trace_tab { i == TRACE_TAB } else { i == self.tab };
            if active {
                d.fill(rr.x, rr.y, rr.w, rr.h, hex(t.bg));
                d.fill(rr.x, rr.y + rr.h - 2.0, rr.w, 2.0, hex(if focused && self.grid_focus { t.accent } else { t.surface }));
            } else if hover.is_some_and(|(x, y)| rr.contains(x, y)) {
                d.fill(rr.x, rr.y, rr.w, rr.h, hex(t.surface).with_alpha(0.5));
            }
            let err = i == self.tabs.len() && self.msgs.iter().any(|m| m.error);
            let color = if err { t.err } else if active { t.fg } else { t.muted };
            d.text(&label, rr.x + 10.0, rr.y + (rr.h - 17.0) / 2.0, rr.w - 12.0, rr.h, hex(color), Font::Ui);
            tabs_end = rr.x + rr.w;
        }
        self.draw_tools(d, tabs, tabs_end, t, hover, focused);
        let body = Rect::new(r.x, tabs.y + tabs.h, r.w, (r.h - TABS_H - 1.0 - STATUS_H).max(0.0));
        let status = Rect::new(r.x, r.y + r.h - STATUS_H, r.w, STATUS_H);
        self.geo.status = status;
        // Visualizzatore di valore a destra.
        let show_viewer = self.viewer_open && self.current().is_some_and(|t| t.mode != TabMode::Text);
        let vw = if show_viewer { (body.w * 0.4).clamp(220.0, 640.0).min(body.w - 160.0).max(0.0) } else { 0.0 };
        self.geo.grid = Rect::new(body.x, body.y, body.w - vw, body.h);
        self.geo.viewer = Rect::new(body.x + body.w - vw, body.y, vw, body.h);
        let g = self.geo.grid;
        if self.trace_tab {
            self.geo.num_w = 0.0;
            self.draw_trace(d, g, t, focused);
        } else if self.tab < self.tabs.len() {
            match self.tabs[self.tab].mode {
                TabMode::Grid => self.draw_grid(d, g, t, focused),
                TabMode::Record => self.draw_record(d, g, t, focused),
                TabMode::Text => self.draw_text_mode(d, g, t),
            }
        } else {
            self.geo.num_w = 0.0;
            self.draw_messages(d, g, t, hover, focused);
        }
        if vw > 0.0 {
            // Il visualizzatore è un campo a parte: si prende la cella senza copiarla.
            let mut viewer = std::mem::take(&mut self.viewer);
            let (key, col, value) = self.viewer_cell();
            let bar = viewer.draw(d, self.geo.viewer, t, hover, key, col, value);
            self.viewer = viewer;
            self.bars.extend(bar.map(|b| (Scroll::Viewer, true, b)));
        }
        for (_, _, b) in &self.bars {
            b.draw(d, t, hover);
        }
        self.draw_status(d, status, t, hover);
        d.pop_clip();
    }

    /// Strumenti a destra delle schede: filtro, griglia/testo, menu ⋯.
    fn draw_tools(&mut self, d: &mut Draw, tabs: Rect, tabs_end: f32, t: &Theme, hover: Option<(f32, f32)>, focused: bool) {
        let hovered = |r: &Rect| hover.is_some_and(|(x, y)| r.contains(x, y));
        let y = tabs.y + 3.0;
        let h = tabs.h - 6.0;
        let mut x = tabs.x + tabs.w - 8.0;
        let menu = Rect::new(x - 28.0, y, 28.0, h);
        x = menu.x - 6.0;
        if hovered(&menu) {
            d.fill(menu.x, menu.y, menu.w, menu.h, hex(t.surface));
        }
        d.ui_text("⋯", menu.x + 8.0, menu.y + (h - 17.0) / 2.0, 20.0, h, hex(t.fg));
        self.tools.push((menu, Tool::Menu));
        let Some(tab_mode) = self.current().map(|tb| tb.mode) else { return };
        let mode_label = if tab_mode == TabMode::Text { "Griglia" } else { "Testo" };
        let mw = d.r.ui_text_width(mode_label) + 18.0;
        let mode = Rect::new(x - mw, y, mw, h);
        x = mode.x - 8.0;
        if hovered(&mode) {
            d.fill(mode.x, mode.y, mode.w, mode.h, hex(t.surface));
        }
        d.outline(mode.x, mode.y, mode.w, mode.h, hex(t.surface), 1.0);
        d.ui_text(mode_label, mode.x + 9.0, mode.y + (h - 17.0) / 2.0, mw, h, hex(t.fg));
        self.tools.push((mode, Tool::Mode));
        // Campo del filtro (solo se c'è posto dopo le schede).
        let fw = 200.0f32.min(x - tabs_end - 12.0);
        if fw < 80.0 {
            return;
        }
        let field = Rect::new(x - fw, y, fw, h);
        let active = focused && self.grid_focus && self.filter_focus;
        let (text, scroll, caret, sel, has_sel) = {
            let Some(tb) = self.tabs.get_mut(self.tab) else { return };
            let measure = |s: &str| d.r.ui_text_width(s);
            tb.filter_edit.keep_visible((fw - 7.0 - 26.0).max(10.0), &measure);
            let e = &tb.filter_edit;
            (e.text.clone(), e.scroll, e.caret, e.sel(), e.has_sel())
        };
        let mut carets = vec![(0usize, 0.0f32)];
        for (i, ch) in text.char_indices() {
            let end = i + ch.len_utf8();
            carets.push((end, d.r.ui_text_width(&text[..end])));
        }
        self.filter_carets = carets;
        d.fill(field.x, field.y, field.w, field.h, hex(t.bg));
        d.outline(field.x, field.y, field.w, field.h, hex(if active { t.accent } else { t.surface }), 1.0);
        let tx = field.x + 7.0 - scroll;
        let clip_w = if text.is_empty() { fw - 4.0 } else { fw - 26.0 };
        d.push_clip(field.x + 2.0, field.y, clip_w, field.h);
        if text.is_empty() {
            d.ui_text(tr("Filtra le righe caricate."), field.x + 7.0, field.y + (h - 17.0) / 2.0, fw - 12.0, h, hex(t.muted).with_alpha(0.8));
        } else {
            if active && has_sel {
                let (a, b) = sel;
                let (xa, xb) = (d.r.ui_text_width(&text[..a]), d.r.ui_text_width(&text[..b]));
                d.fill(tx + xa, field.y + 3.0, xb - xa, h - 6.0, hex(t.accent).with_alpha(0.3));
            }
            d.text(&text, tx, field.y + (h - 17.0) / 2.0, 4000.0, h, hex(t.fg), Font::Ui);
            if active {
                let cx = tx + d.r.ui_text_width(&text[..caret]);
                if crate::boundary::ui::blink::show(true) { d.fill(cx - 0.5, field.y + 4.0, 1.5, h - 8.0, hex(t.cursor)); }
            }
        }
        d.pop_clip();
        if !text.is_empty() {
            let clear = Rect::new(field.x + fw - 22.0, y, 22.0, h);
            d.ui_text("✕", clear.x + 6.0, clear.y + (h - 17.0) / 2.0, 16.0, h, hex(if hovered(&clear) { t.fg } else { t.muted }));
            self.tools.push((clear, Tool::FilterClear));
        }
        self.tools.push((field, Tool::Filter));
    }

    fn draw_messages(&mut self, d: &mut Draw, r: Rect, t: &Theme, hover: Option<(f32, f32)>, focused: bool) {
        let lines = self.msg_lines().len();
        let max = (lines as f32 * MSG_H + 12.0 - r.h).max(0.0);
        self.msg_scroll = self.msg_scroll.clamp(0.0, max);
        self.bars.extend(Bar::new(true, Rect::new(r.x + r.w - BAR, r.y, BAR, r.h), r.h, max, self.msg_scroll).map(|b| (Scroll::Msgs, true, b)));
        let mut y = r.y + 6.0 - self.msg_scroll;
        let sel = self.msg_sel.map(|(a, b)| (a.min(b), a.max(b)));
        let sel_color = hex(t.accent).with_alpha(if focused && self.grid_focus { 0.28 } else { 0.16 });
        let hovered = |r: &Rect| hover.is_some_and(|(x, y)| r.contains(x, y));
        let mut btns = Vec::new();
        d.push_clip(r.x, r.y, r.w, r.h);
        let mut k = 0usize;
        for (mi, m) in self.msgs.iter().enumerate() {
            let text_lines: Vec<&str> = if m.text.is_empty() { vec![""] } else { m.text.lines().collect() };
            for (li, line) in text_lines.iter().enumerate() {
                let visible = y + MSG_H >= r.y && y <= r.y + r.h;
                if visible {
                    if sel.is_some_and(|(a, b)| k >= a && k <= b) {
                        d.fill(r.x, y - 1.0, r.w, MSG_H, sel_color);
                    }
                    let mut right = r.x + r.w - 10.0;
                    // Pulsanti sulla prima riga di un errore: Copia, e la posizione nell'editor.
                    if m.error && li == 0 {
                        let cw = d.r.ui_text_width("Copia") + 14.0;
                        let copy = Rect::new(right - cw, y, cw, MSG_H - 2.0);
                        right = copy.x - 6.0;
                        btns.push((copy, mi, MsgBtn::Copy));
                        if let Some((_, _, label)) = &m.at {
                            let lw = d.r.ui_text_width(label) + 24.0;
                            let go = Rect::new(right - lw, y, lw, MSG_H - 2.0);
                            right = go.x - 6.0;
                            btns.push((go, mi, MsgBtn::Goto));
                        }
                        for &(br, _, b) in btns.iter().rev().take(if m.at.is_some() { 2 } else { 1 }) {
                            if hovered(&br) {
                                d.fill(br.x, br.y, br.w, br.h, hex(t.surface));
                            }
                            d.outline(br.x, br.y, br.w, br.h, hex(t.surface), 1.0);
                            match b {
                                MsgBtn::Copy => d.ui_text("Copia", br.x + 7.0, br.y + 1.0, br.w, br.h, hex(t.fg)),
                                MsgBtn::Goto => {
                                    let label = m.at.as_ref().map_or(String::new(), |a| format!("→ {}", a.2));
                                    d.text(&label, br.x + 7.0, br.y + 1.0, br.w, br.h, hex(t.accent), Font::Ui);
                                }
                            }
                        }
                    }
                    d.text(line, r.x + 12.0, y, (right - r.x - 16.0).max(10.0), MSG_H, hex(if m.error { t.err } else { t.fg }), Font::Ui);
                }
                y += MSG_H;
                k += 1;
            }
        }
        d.pop_clip();
        self.msg_btns = btns;
    }

    /// Scheda «Traccia»: una voce per riga, la più recente in fondo (seguita finché non si scorre
    /// verso l'alto), errori in rosso, righe selezionabili e copiabili come i Messaggi.
    fn draw_trace(&mut self, d: &mut Draw, r: Rect, t: &Theme, focused: bool) {
        let n = self.trace.len();
        let max = (n as f32 * MSG_H + 12.0 - r.h).max(0.0);
        self.trace_scroll = self.trace_scroll.clamp(0.0, max);
        self.bars.extend(Bar::new(true, Rect::new(r.x + r.w - BAR, r.y, BAR, r.h), r.h, max, self.trace_scroll).map(|b| (Scroll::Trace, true, b)));
        let sel = self.trace_sel.map(|(a, b)| (a.min(b), a.max(b)));
        let sel_color = hex(t.accent).with_alpha(if focused && self.grid_focus { 0.28 } else { 0.16 });
        d.push_clip(r.x, r.y, r.w, r.h);
        if n == 0 {
            d.ui_text(tr("Nessuna attività SQL finora."), r.x + 12.0, r.y + 6.0, r.w - 20.0, MSG_H, hex(t.muted));
        }
        let first = (self.trace_scroll / MSG_H).floor() as usize;
        let rows = (r.h / MSG_H).ceil() as usize + 1;
        for (k, (line, err)) in self.trace.iter().enumerate().skip(first).take(rows) {
            let y = r.y + 6.0 + k as f32 * MSG_H - self.trace_scroll;
            if sel.is_some_and(|(a, b)| k >= a && k <= b) {
                d.fill(r.x, y - 1.0, r.w, MSG_H, sel_color);
            }
            d.text(line, r.x + 12.0, y, (r.w - 24.0).max(10.0), MSG_H, hex(if *err { t.err } else { t.fg }), Font::Ui);
        }
        d.pop_clip();
    }

    fn draw_status(&mut self, d: &mut Draw, s: Rect, t: &Theme, hover: Option<(f32, f32)>) {
        d.fill(s.x, s.y, s.w, s.h, hex(t.mantle));
        d.fill(s.x, s.y, s.w, 1.0, hex(t.surface));
        if self.trace_tab {
            // Traccia: numero di voci, collegamento al file di log, suggerimento di copia.
            let hint = tr("Ctrl+C copia la traccia");
            let mut right = s.x + s.w - 12.0;
            let w = d.r.ui_text_width(hint);
            right -= w;
            d.ui_text(hint, right, s.y + 3.0, w + 4.0, s.h, hex(t.muted));
            right -= 16.0;
            if runner::trace::log_path().is_some_and(|p| p.is_file()) {
                let label = tr("Apri il file di log");
                let lw = d.r.ui_text_width(label) + 16.0;
                let lr = Rect::new(right - lw, s.y + 2.0, lw, s.h - 4.0);
                right = lr.x - 10.0;
                if hover.is_some_and(|(x, y)| lr.contains(x, y)) {
                    d.fill(lr.x, lr.y, lr.w, lr.h, hex(t.surface));
                }
                d.ui_text(label, lr.x + 8.0, s.y + 3.0, lw, s.h, hex(t.accent));
                self.log_rect = Some(lr);
            }
            let n = self.trace.len();
            let text = if n == 1 { tr("1 voce (tutte le connessioni)").to_string() } else { fill("{} voci (tutte le connessioni)", &[&n.to_string()]) };
            d.text(&text, s.x + 12.0, s.y + 3.0, (right - s.x - 16.0).max(10.0), s.h, hex(t.muted), Font::Ui);
            return;
        }
        let running = self.running();
        let mut more_label = None;
        let text = match self.tabs.get_mut(self.tab) {
            Some(tab) => {
                let n = tab.n();
                let loaded = tab.rs.rows.len();
                let mut parts = vec![if tab.view.filter.trim().is_empty() {
                    if loaded == 1 { tr("1 riga").to_string() } else { fill("{} righe", &[&loaded.to_string()]) }
                } else {
                    fill("{} di {} righe caricate (filtro)", &[&n.to_string(), &loaded.to_string()])
                }];
                if let Some((c, asc)) = tab.view.sort {
                    let name = tab.rs.columns.get(c).map_or("", |c| c.name.as_str());
                    parts.push(fill("ordinate per {} {} (solo le righe caricate)", &[name, if asc { "▲" } else { "▼" }]));
                }
                if tab.rs.truncated && tab.more && !running {
                    more_label = Some(tr("Carica altre righe"));
                } else if tab.rs.truncated {
                    parts.push(tr("limite raggiunto: altre righe non lette").into());
                }
                if tab.done {
                    parts.push(elapsed_label(tab.elapsed_ms, comma()));
                } else {
                    parts.push(tr("lettura…").into());
                }
                if let Some(sel) = tab.sel {
                    let key = (sel, loaded, tab.view_gen);
                    if tab.stats.as_ref().is_none_or(|(k, _)| *k != key) {
                        let (rr, cc) = sel.ranges(n, tab.rs.columns.len());
                        let st = sv::stats(&tab.rs, &tab.view.rows(rr), cc);
                        let mut text = if st.cells == 1 { tr("1 cella").to_string() } else { fill("{} celle", &[&st.cells.to_string()]) };
                        if let Some(l) = sv::stats_label(&st, comma()) {
                            text = format!("{text}  ·  {l}");
                        }
                        tab.stats = Some((key, text));
                    }
                    if let Some((_, text)) = &tab.stats {
                        parts.push(text.clone());
                    }
                }
                parts.join("  ·  ")
            }
            None => {
                let errors = self.msgs.iter().filter(|m| m.error).count();
                if errors > 0 { fill("{} errori", &[&errors.to_string()]) } else { String::new() }
            }
        };
        let hint = if self.current().is_some() { "Ctrl+C copia (TSV)" } else if !self.msgs.is_empty() { "Ctrl+C copia i messaggi" } else { "" };
        let mut right = s.x + s.w - 12.0;
        if !hint.is_empty() {
            let w = d.r.ui_text_width(hint);
            right -= w;
            d.ui_text(hint, right, s.y + 3.0, w + 4.0, s.h, hex(t.muted));
            right -= 16.0;
        }
        if let Some(label) = more_label {
            let w = d.r.ui_text_width(label) + 16.0;
            let r = Rect::new(right - w, s.y + 2.0, w, s.h - 4.0);
            right = r.x - 10.0;
            if hover.is_some_and(|(x, y)| r.contains(x, y)) {
                d.fill(r.x, r.y, r.w, r.h, hex(t.surface));
            }
            d.ui_text(label, r.x + 8.0, s.y + 3.0, w, s.h, hex(t.accent));
            self.more_rect = Some(r);
        }
        d.text(&text, s.x + 12.0, s.y + 3.0, (right - s.x - 16.0).max(10.0), s.h, hex(t.muted), Font::Ui);
    }

    /// Griglia virtualizzata del risultato corrente in `g`.
    fn draw_grid(&mut self, d: &mut Draw, g: Rect, t: &Theme, focused: bool) {
        let cw = char_w(d);
        let tab = self.tab;
        let Some(tb) = self.tabs.get_mut(tab) else { return };
        measure(tb, cw);
        let n = tb.n();
        let num_w = (tb.rs.rows.len().max(1).to_string().len().max(2) as f32 * cw + 18.0).round();
        self.geo.num_w = num_w;
        self.clamp_scroll();
        let tb = &self.tabs[tab];
        let data_x = g.x + num_w;
        let rows_y = g.y + HEAD_H;
        let view_h = (g.h - HEAD_H).max(0.0);
        let first = (tb.scroll_y / ROW_H).floor() as usize;
        let last = (first + (view_h / ROW_H).ceil() as usize + 1).min(n);
        let (sel_rows, sel_cols) = tb.sel.map_or((0..0, 0..0), |s| s.ranges(n, tb.rs.columns.len()));
        let sel_color = hex(t.accent).with_alpha(if focused && self.grid_focus { 0.28 } else { 0.16 });
        // Colonne visibili: x di partenza di ognuna.
        let mut xs = Vec::with_capacity(tb.widths.len());
        let mut x = data_x - tb.scroll_x;
        for w in &tb.widths {
            xs.push(x);
            x += w;
        }
        let visible: Vec<usize> = (0..tb.widths.len()).filter(|&k| xs[k] + tb.widths[k] > data_x && xs[k] < g.x + g.w).collect();

        // Righe (sfondo alternato, selezione, celle).
        d.push_clip(data_x, rows_y, (g.w - num_w).max(0.0), view_h);
        for r in first..last {
            let y = rows_y + r as f32 * ROW_H - tb.scroll_y;
            if r % 2 == 1 {
                d.fill(data_x, y, g.w, ROW_H, hex(t.surface).with_alpha(0.25));
            }
            let row = &tb.rs.rows[tb.view.row(r)];
            for &k in &visible {
                let (cx, w) = (xs[k], tb.widths[k]);
                if sel_rows.contains(&r) && sel_cols.contains(&k) {
                    d.fill(cx, y, w, ROW_H, sel_color);
                }
                let class = tb.rs.columns[k].class;
                let max_chars = ((w - 12.0) / cw).floor().max(1.0) as usize;
                match row.get(k).and_then(|v| v.as_deref()) {
                    None => d.text("NULL", cx + 6.0, y + 2.0, w - 10.0, ROW_H, hex(t.muted).with_alpha(0.8), Font::Ui),
                    Some(v) => {
                        let s = cell_display(v, max_chars);
                        if class.right() {
                            // Cifre tabulari del font dell'interfaccia: larghezza = caratteri × cifra.
                            let tw = s.chars().count() as f32 * cw;
                            d.text(&s, (cx + w - 6.0 - tw).max(cx + 4.0), y + 2.0, tw + 6.0, ROW_H, hex(t.fg), Font::Ui);
                        } else if class == ColClass::Bool {
                            let tw = s.chars().count() as f32 * cw;
                            d.text(&s, cx + (w - tw) / 2.0, y + 2.0, tw + 6.0, ROW_H, hex(t.fg), Font::Ui);
                        } else {
                            let color = if class == ColClass::Binary { t.muted } else { t.fg };
                            d.text(&s, cx + 6.0, y + 2.0, w - 10.0, ROW_H, hex(color), Font::Ui);
                        }
                    }
                }
            }
            // Linea sotto la riga.
            d.fill(data_x, y + ROW_H - 1.0, g.w, 1.0, hex(t.surface).with_alpha(0.5));
        }
        // Linee verticali fra le colonne.
        for &k in &visible {
            d.fill(xs[k] + tb.widths[k] - 1.0, rows_y, 1.0, view_h, hex(t.surface).with_alpha(0.6));
        }
        d.pop_clip();

        // Intestazione fissa: nome, tipo e verso dell'ordinamento.
        d.fill(g.x, g.y, g.w, HEAD_H, hex(t.mantle));
        d.push_clip(data_x, g.y, (g.w - num_w).max(0.0), HEAD_H);
        for &k in &visible {
            let (cx, w) = (xs[k], tb.widths[k]);
            let c = &tb.rs.columns[k];
            if sel_cols.contains(&k) && tb.sel.is_some_and(|s| s.kind == SelKind::Cols) {
                d.fill(cx, g.y, w, HEAD_H, sel_color);
            }
            let sorted = tb.view.sort.filter(|(sc, _)| *sc == k).map(|(_, asc)| if asc { "▲" } else { "▼" });
            let arrow_w = if sorted.is_some() { 14.0 } else { 0.0 };
            let max_chars = ((w - 12.0 - arrow_w) / cw).floor().max(1.0) as usize;
            d.text(&cell_display(&c.name, max_chars), cx + 6.0, g.y + 2.0, w - 10.0 - arrow_w, 18.0, hex(t.fg), Font::Ui);
            d.text(&cell_display(&c.type_name, max_chars), cx + 6.0, g.y + 18.0, w - 10.0, 16.0, hex(t.muted), Font::Ui);
            if let Some(a) = sorted {
                d.text(a, cx + w - 16.0, g.y + 3.0, 14.0, 16.0, hex(t.accent), Font::Ui);
            }
            d.fill(cx + w - 1.0, g.y + 4.0, 1.0, HEAD_H - 8.0, hex(t.surface));
        }
        d.pop_clip();
        d.fill(g.x, g.y + HEAD_H - 1.0, g.w, 1.0, hex(t.surface));

        // Numeri di riga (della riga nel risultato), fissi a sinistra.
        d.fill(g.x, rows_y, num_w, view_h, hex(t.mantle));
        d.push_clip(g.x, rows_y, num_w, view_h);
        for r in first..last {
            let y = rows_y + r as f32 * ROW_H - tb.scroll_y;
            if sel_rows.contains(&r) && tb.sel.is_some() {
                d.fill(g.x, y, num_w, ROW_H, sel_color);
            }
            let s = (tb.view.row(r) + 1).to_string();
            let tw = s.len() as f32 * cw;
            d.text(&s, g.x + num_w - 8.0 - tw, y + 2.0, tw + 6.0, ROW_H, hex(t.muted), Font::Ui);
        }
        d.pop_clip();
        d.fill(g.x + num_w - 1.0, g.y, 1.0, g.h, hex(t.surface));
        if tb.rs.columns.is_empty() {
            d.ui_text("Nessuna colonna", data_x + 12.0, rows_y + 8.0, 300.0, 18.0, hex(t.muted));
        } else if n == 0 && tb.done {
            let msg = if tb.view.active() && !tb.rs.rows.is_empty() { "Nessuna riga caricata corrisponde al filtro" } else { "Nessuna riga" };
            d.ui_text(msg, data_x + 12.0, rows_y + 8.0, 400.0, 18.0, hex(t.muted));
        }

        // Barre di scorrimento (stessi limiti di `clamp_scroll`).
        let content_h = n as f32 * ROW_H;
        let view_h = (g.h - HEAD_H - BAR).max(ROW_H);
        let content_w: f32 = tb.widths.iter().sum();
        let view_w = (g.w - num_w - BAR).max(10.0);
        let vbar = Bar::new(true, Rect::new(g.x + g.w - BAR, rows_y, BAR, view_h), view_h, content_h - view_h, tb.scroll_y);
        let hbar = Bar::new(false, Rect::new(data_x, g.y + g.h - BAR, view_w, BAR), view_w, content_w - view_w, tb.scroll_x);
        self.bars.extend(vbar.map(|b| (Scroll::Grid, true, b)));
        self.bars.extend(hbar.map(|b| (Scroll::Grid, false, b)));
    }
}

/// Larghezze delle colonne da intestazione, tipo e un campione delle prime righe (caratteri ×
/// larghezza media), fra un minimo e un massimo. Si rimisura finché arrivano righe del campione.
/// Il rettangolo finisce entro `limit` (ascissa).
fn fits(r: &Rect, limit: f32) -> bool {
    r.x + r.w <= limit
}

fn measure(tb: &mut Tab, cw: f32) {
    let m = tb.rs.columns.len();
    let sample = tb.rs.rows.len().min(SAMPLE);
    if tb.widths.len() == m && tb.measured >= sample {
        return;
    }
    let mut chars: Vec<usize> = tb.rs.columns.iter().map(|c| c.name.chars().count().max(c.type_name.chars().count())).collect();
    for row in &tb.rs.rows[..sample] {
        for (k, v) in row.iter().enumerate().take(m) {
            let n = v.as_deref().map_or(4, |s| s.chars().take(60).count());
            chars[k] = chars[k].max(n);
        }
    }
    tb.widths = chars.iter().map(|&n| (n as f32 * cw + 18.0).clamp(48.0, 360.0).round()).collect();
    tb.measured = sample;
}

/// `#rrggbb` (o `rrggbb`) → colore.
pub fn parse_color(s: &str) -> Option<u32> {
    let h = s.trim().trim_start_matches('#');
    (h.len() == 6).then(|| u32::from_str_radix(h, 16).ok()).flatten()
}

impl Drop for SqlPanel {
    fn drop(&mut self) {
        // File chiuso con una query in corso: i risultati non servono più.
        if let Some(job) = self.job {
            runner::forget(job);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::sql::Column;

    fn tab(n: usize) -> Tab {
        Tab::new(
            0,
            ResultSet {
                columns: vec![Column { name: "id".into(), type_name: "int".into(), class: ColClass::Int }, Column { name: "descrizione".into(), type_name: "nvarchar(200)".into(), class: ColClass::Text }],
                rows: (0..n).map(|i| vec![Some(i.to_string().into()), if i % 2 == 0 { None } else { Some("x".repeat(i).into()) }].into_boxed_slice()).collect(),
                truncated: false,
            },
        )
    }

    #[test]
    fn bar_buttons_never_overflow_the_bar() {
        let p = SqlPanel::new(Path::new("C:\\nessuno\\q.sql"));
        for w in [120.0_f32, 200.0, 300.0, 420.0, 700.0] {
            let bar = Rect::new(10.0, 0.0, w, 30.0);
            let v = p.bar_buttons(bar, None, "conn");
            for (_, r, _) in &v {
                assert!(r.x + r.w <= bar.x + bar.w, "w={w}: {r:?} esce dalla barra");
            }
            let mut last = f32::MIN;
            for (_, r, _) in &v {
                assert!(r.x >= last);
                last = r.x + r.w;
            }
        }
        // Barra larga: ci sono tutti.
        assert_eq!(p.bar_buttons(Rect::new(0.0, 0.0, 700.0, 30.0), None, "conn").len(), 4);
    }

    #[test]
    fn selection_ranges() {
        let s = Sel { kind: SelKind::Cells, anchor: (5, 2), cur: (3, 1) };
        assert_eq!(s.ranges(10, 4), (3..6, 1..3));
        assert_eq!(Sel { kind: SelKind::Rows, ..s }.ranges(10, 4), (3..6, 0..4));
        assert_eq!(Sel { kind: SelKind::Cols, ..s }.ranges(10, 4), (0..10, 1..3));
    }

    #[test]
    fn widths_from_header_and_sample() {
        let mut t = tab(3);
        measure(&mut t, 7.0);
        // «descrizione»/«nvarchar(200)»: 13 caratteri; «id»/«int»: minimo 48.
        assert_eq!(t.widths, [48.0, (13.0f32 * 7.0 + 18.0).round()]);
        assert_eq!(t.measured, 3);
        t.rs.rows.push(vec![Some("1".into()), Some("y".repeat(500).into())].into_boxed_slice());
        measure(&mut t, 7.0);
        assert_eq!(t.widths[1], 360.0);
    }

    #[test]
    fn colors_and_panel_basics() {
        assert_eq!(parse_color("#FF0000"), Some(0xFF0000));
        assert_eq!(parse_color("00ff00"), Some(0x00FF00));
        assert_eq!(parse_color("rosso"), None);
        let mut p = SqlPanel::new(Path::new("C:\\nessuno\\q.sql"));
        assert!(!p.shown());
        assert_eq!(p.results_height(500.0), 0.0);
        p.fail("errore");
        assert!(p.shown());
        assert_eq!(p.results_height(500.0), 225.0);
        assert_eq!(p.tab, 0);
        assert!(p.current().is_none());
    }

    #[test]
    fn origins_follow_lines_and_columns() {
        let base = Origin { line: 4, col: 6, chars: 5 };
        let text = "SELECT é,\n  FORM x";
        assert_eq!(origin_in(text, 7, base), Origin { line: 4, col: 13, chars: 12 });
        let at = text.find("FORM").unwrap();
        assert_eq!(origin_in(text, at, base), Origin { line: 5, col: 2, chars: 2 });
    }

    #[test]
    fn errors_get_a_position_in_the_editor() {
        let mut p = SqlPanel::new(Path::new("C:\\nessuno\\q.sql"));
        p.start(0, vec!["SELECT 1".into(), "SELECT a\nFORM t".into()], vec![Origin::default(), Origin { line: 3, col: 0, chars: 0 }], "x");
        let m = p.error_msg(1, "Incorrect syntax near 'FORM'.".into());
        let (a, b, label) = m.at.unwrap();
        assert_eq!((a, b), (Pos::new(4, 0), Pos::new(4, 4)));
        assert_eq!(label, "riga 5, colonna 1");
        assert!(p.mark.is_some());
        assert!(p.error_msg(0, "Login failed".into()).at.is_none());
    }

    #[test]
    fn sort_and_filter_drive_the_grid_rows() {
        let mut p = SqlPanel::new(Path::new("C:\\nessuno\\q.sql"));
        p.tabs.push(tab(12));
        p.tab = 0;
        // Ordinamento dal click sull'intestazione (rilascio senza trascinare).
        p.drag = Drag::Header { col: 0 };
        p.mouse_up();
        p.drag = Drag::Header { col: 0 };
        p.mouse_up();
        let t = &p.tabs[0];
        assert_eq!(t.view.sort, Some((0, false)));
        assert_eq!(t.view.row(0), 11);
        // Filtro: solo le righe caricate che contengono «xxxxxxxxx».
        p.set_filter("xxxxxxxxx");
        assert_eq!(p.tabs[0].n(), 2);
        p.tabs[0].sel = Some(Sel::default());
        assert_eq!(p.cur_value(), Some(Some("11".into())));
        assert_eq!(p.export_text(Format::Csv, true).unwrap(), "id\r\n11");
        p.set_filter("");
        assert_eq!(p.tabs[0].n(), 12);
    }

    #[test]
    fn filter_field_supports_selection_and_word_delete() {
        let mut p = SqlPanel::new(Path::new("C:\\nessuno\\q.sql"));
        p.tabs.push(tab(12));
        p.tab = 0;
        p.grid_focus = true;
        p.filter_focus = true;
        // Ctrl+A seleziona tutto; il carattere scritto sostituisce la selezione e rifiltra.
        p.set_filter("x");
        assert!(matches!(p.key(0x41, true, false), Some(Out::None)));
        p.char_unit('1' as u16);
        assert_eq!(p.tabs[0].view.filter, "1");
        assert_eq!(p.tabs[0].n(), 3);
        // Ctrl+Backspace cancella la parola prima del cursore.
        p.set_filter("uno due");
        assert!(matches!(p.key(0x08, true, false), Some(Out::None)));
        assert_eq!(p.tabs[0].view.filter, "uno ");
        // Home con Shift seleziona dall'inizio; Esc svuota e poi toglie il fuoco.
        p.set_filter("abc");
        assert!(matches!(p.key(0x24, false, true), Some(Out::None)));
        assert_eq!(p.tabs[0].filter_edit.sel(), (0, 3));
        assert!(matches!(p.key(0x1B, false, false), Some(Out::None)));
        assert_eq!(p.tabs[0].view.filter, "");
        assert!(p.filter_focus);
        assert!(matches!(p.key(0x1B, false, false), Some(Out::None)));
        assert!(!p.filter_focus);
        // Misure: caret sotto il punto.
        assert_eq!(caret_at_measure(&[(0, 0.0), (1, 7.0), (2, 14.0)], 10.0), 1);
        assert_eq!(caret_at_measure(&[(0, 0.0), (1, 7.0), (2, 14.0)], 12.0), 2);
        assert_eq!(caret_at_measure(&[(0, 0.0), (1, 7.0)], -5.0), 0);
        assert_eq!(caret_at_measure(&[(0, 0.0), (1, 7.0)], 50.0), 1);
    }

    #[test]
    fn scrollbar_drag_scrolls_without_selecting() {
        let mut p = SqlPanel::new(Path::new("C:\\nessuno\\q.sql"));
        p.tabs.push(tab(100));
        p.tab = 0;
        let track = Rect::new(190.0, 40.0, BAR, 200.0);
        p.bars.push((Scroll::Grid, true, Bar::new(true, track, 200.0, 400.0, 0.0).unwrap()));
        // Premuto sul pollice: si cattura il mouse e non nasce una selezione.
        assert!(matches!(p.bar_down(195.0, 45.0), Some(Out::Capture)));
        assert!(matches!(p.drag, Drag::Bar { which: Scroll::Grid, vertical: true, .. }));
        assert!(p.tabs[0].sel.is_none());
        // Trascinato fuori dal pannello (a destra e oltre il fondo): scorre fino al massimo.
        p.mouse_drag(900.0, 5000.0, 600.0);
        assert_eq!(p.tabs[0].scroll_y, 400.0);
        // Click sulla traccia sopra il pollice: una pagina indietro.
        p.mouse_up();
        // (il disegno successivo rifà la barra con lo scorrimento nuovo)
        p.bars[0].2 = Bar::new(true, track, 200.0, 400.0, 400.0).unwrap();
        assert!(matches!(p.bar_down(195.0, 41.0), Some(Out::None)));
        assert_eq!(p.tabs[0].scroll_y, 400.0 - 180.0);
    }

    #[test]
    fn trace_follow_stops_when_dragged_up_and_resumes_at_bottom() {
        let mut p = SqlPanel::new(Path::new("C:\\nessuno\\q.sql"));
        p.trace_follow = true;
        p.bars.push((Scroll::Trace, true, Bar::new(true, Rect::new(0.0, 0.0, BAR, 200.0), 200.0, 300.0, 300.0).unwrap()));
        p.set_scroll(Scroll::Trace, true, 120.0);
        assert!(!p.trace_follow);
        p.set_scroll(Scroll::Trace, true, 300.0);
        assert!(p.trace_follow);
    }
}
