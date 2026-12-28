//! Editor di file disegnato con Direct2D/DirectWrite nella finestra principale (nessun
//! controllo figlio): numeri di riga, riga corrente, evidenziazione sintattica dai colori del
//! tema, selezione, appunti, annulla/ripeti, ricerca, scrollbar sottili e anteprima Markdown.
//! Il testo è in `Buffer` (src/entity/text/buffer.rs), i colori in `syntax.rs`.
//! I file `.http`/`.rest` hanno anche la vista «Modulo» dell'API explorer (`api_form.rs`): il
//! `Buffer` resta l'unica fonte di verità, il Modulo lo rilegge e lo riscrive.
//! Lo stesso `Editor`, creato con [`Editor::scratch`], fa da area di testo del corpo e (in sola
//! lettura) della risposta dentro il Modulo.
//! I file `.sql` hanno la barra SQL e il pannello «Risultati» sotto il testo (`sql_panel.rs`):
//! l'editor riserva loro lo spazio ([`Editor::sql_rects`]), l'explorer li disegna e li comanda.

use crate::entity::text::buffer::{Buffer, Kind as EditKind, Pos, TAB, char_cols, col_at, vcol};
use crate::entity::text::file_load::{self, LoadedText};
use crate::entity::text::wrap::{Segment, Wrap};
use super::api_form::ApiForm;
use super::sql_panel::{self, SqlPanel};
use super::preview::{Follow, Parsed, Preview};
use super::prompt_view::PromptView;
use crate::entity::text::search::{MAX_MATCHES, Opts, Searcher};
use crate::entity::text::syntax::{self, Lang, State};
use crate::entity::text::encoding::{self, Encoding};
use crate::entity::index::symbols;
use crate::entity::layout::Rect;
use crate::boundary::platform::clipboard;
use crate::control::app::copy_provenance::{self as provenance, Origin};
use crate::boundary::ui::scrollbar::Bar;
use crate::boundary::platform::gfx::{Draw, hex};
use crate::entity::style::glyph::Size as GlyphSize;
use crate::entity::theme::{Theme, mix};
use crate::entity::workdoc::ViewState;
use std::path::{Path, PathBuf};

/// Altezza dell'intestazione dell'editor (DIP).
pub const HEADER_H: f32 = 36.0;
/// Barra di stato in fondo all'editor.
pub const STATUS_H: f32 = 24.0;
/// Barra di ricerca (`Ctrl+F`).
pub const FIND_H: f32 = 36.0;
/// Larghezza sensibile delle scrollbar.
pub(in crate::boundary::ui::explorer) const BAR: f32 = 10.0;
/// Larghezza minima dell'editor per la modalità affiancata.
pub const SPLIT_MIN_W: f32 = 620.0;
/// Oltre questa lunghezza una riga si disegna senza evidenziazione sintattica: evita di
/// bloccare il thread UI su file enormi con righe lunghissime (minificati, log su una riga).
const MAX_HIGHLIGHT_LINE: usize = 256 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Edit,
    Split,
    Preview,
    /// Modulo dell'API explorer (file `.http`).
    Form,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Btn {
    Mode(Mode),
    Save,
    Close,
    FindPrev,
    FindNext,
    FindClose,
    /// Opzioni della ricerca: maiuscole/minuscole, parola intera, espressione regolare.
    FindCase,
    FindWord,
    FindRegex,
}

/// Esito di un tasto premuto con l'editor attivo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyOut {
    /// Non è dell'editor (prefix `Ctrl+B`, scorciatoie dell'app).
    Pass,
    /// Gestito: il `WM_CHAR` generato va scartato.
    Done,
    /// Il carattere arriverà con `WM_CHAR`.
    Char,
    Save,
    Close,
    /// Esc senza nulla da annullare: la tastiera torna ai terminali.
    Blur,
    /// `Ctrl+Invio` nel Sorgente di un file `.http`: inviare la richiesta sotto il cursore.
    Send,
    /// `Ctrl+Invio` (istruzione o selezione) / `Ctrl+Shift+Invio` (`all`) in un file `.sql`.
    RunSql { all: bool },
}

/// Trascinamento del mouse iniziato sul testo.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TextDrag {
    Select,
    /// Pollice di una scrollbar: verticale?, scarto dal bordo del pollice.
    Thumb { v: bool, off: f32 },
}

pub struct Find {
    pub query: String,
    /// La tastiera scrive nel campo di ricerca.
    pub active: bool,
    /// Cerca nell'anteprima Markdown invece che nel testo.
    pub preview: bool,
    /// (versione del testo, generazione della ricerca, occorrenze) per il contatore.
    count: Option<(u64, u64, usize)>,
    /// Ricerca compilata (None con query vuota o regex non valida) e il suo errore.
    pub searcher: Option<Searcher>,
    pub error: Option<String>,
    /// Cambia a ogni ricompilazione (query o opzioni diverse).
    pub generation: u64,
    built: Option<(String, Opts)>,
}

/// Opzioni della ricerca, ricordate fra un file e l'altro per tutta la sessione (bit: 1 = maiuscole,
/// 2 = parola intera, 4 = regex).
static FIND_OPTS: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);
static FIND_GEN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

fn find_opts() -> Opts {
    let b = FIND_OPTS.load(std::sync::atomic::Ordering::Relaxed);
    Opts { case_sensitive: b & 1 != 0, whole_word: b & 2 != 0, regex: b & 4 != 0 }
}

fn toggle_find_opt(bit: u8) {
    FIND_OPTS.fetch_xor(bit, std::sync::atomic::Ordering::Relaxed);
}

impl Find {
    /// Ricompila la ricerca se la query o le opzioni sono cambiate (una sola volta per cambio).
    fn sync(&mut self) {
        let o = find_opts();
        if self.built.as_ref().is_some_and(|(q, b)| *q == self.query && *b == o) {
            return;
        }
        match Searcher::new(&self.query, o) {
            Ok(s) => {
                self.searcher = s;
                self.error = None;
            }
            Err(e) => {
                self.searcher = None;
                self.error = Some(e);
            }
        }
        self.generation = FIND_GEN.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        self.built = Some((self.query.clone(), o));
    }
}

/// Geometria dell'ultimo disegno (per mouse e scorrimento).
#[derive(Clone, Copy, Debug)]
pub struct Geo {
    /// Area del testo, numeri di riga compresi.
    pub text: Rect,
    pub gutter: f32,
    pub line_h: f32,
    pub cw: f32,
    /// Corpo del font del testo (zoom compreso) e altezza dei caratteri: per scrivere sopra il
    /// testo allo stesso modo (suggerimento in linea del completamento SQL).
    pub pt: f32,
    pub ch: f32,
    pub preview: Rect,
    pub find: Rect,
    pub max_x: f32,
    pub max_y: f32,
    /// Scrollbar verticale e orizzontale (se il contenuto eccede).
    pub vbar: Option<Bar>,
    pub hbar: Option<Bar>,
    /// Etichetta della codifica nella barra di stato (click = menu delle codifiche).
    pub enc: Rect,
}

/// Simbolo della nota più importante di una riga nel margine sinistro (#205).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MarginMark {
    /// Riga di testo (0-based).
    pub line: usize,
    pub glyph: char,
    pub color: u32,
}

/// Fondo sotto il testo di una riga (segni del Prompt Cleaner, #205).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Underlay {
    /// Riga di testo (0-based).
    pub line: usize,
    /// Intervallo di byte dentro la riga.
    pub start: usize,
    pub end: usize,
    pub fill: FillStyle,
}

/// Aspetto di un [`Underlay`]: colore, opacità, sporgenza ai lati e rientro sopra e sotto.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FillStyle {
    pub color: u32,
    pub alpha: f32,
    pub pad_x: f32,
    pub inset_y: f32,
}

impl Underlay {
    /// Colonne di schermo coperte nel segmento (riga andata a capo) che parte dalla colonna
    /// `base`; `None` se il segmento non è toccato.
    fn cells(&self, line: &str, seg: Segment, base: usize) -> Option<(usize, usize)> {
        let a = self.start.max(seg.start);
        let b = self.end.min(seg.end);
        (b > a).then(|| (vcol(line, a).saturating_sub(base), vcol(line, b).saturating_sub(base)))
    }
}

/// Rettangolo vuoto.
pub fn zero() -> Rect {
    Rect::new(0.0, 0.0, 0.0, 0.0)
}

impl Default for Geo {
    fn default() -> Self {
        let z = zero();
        Self { text: z, gutter: 0.0, line_h: 0.0, cw: 0.0, pt: 0.0, ch: 0.0, preview: z, find: z, max_x: 0.0, max_y: 0.0, vbar: None, hbar: None, enc: z }
    }
}

/// Pezzo di riga pronto per DirectWrite: colonna visiva relativa al segmento, testo e categoria
/// di sintassi (colore e stile si ricavano da `tok`).
#[derive(Clone, Debug, PartialEq, Eq)]
struct DrawPiece {
    col: usize,
    text: String,
    tok: syntax::Tok,
}

/// Caratteri che DirectWrite interpreterebbe come a capo o controllo di layout (per esempio il
/// `\r` che resta in fondo alle righe incollando testo Windows con CRLF, e finisce in mezzo a una
/// riga quando se ne uniscono due): nel disegno diventano spazi, così il layout resta su una
/// riga sola e il clipping non taglia il resto della riga.
fn breaks_layout(c: char) -> bool {
    c.is_control() || matches!(c, '\u{2028}' | '\u{2029}')
}

/// Pezzi del segmento `seg` della riga `line` visibili fra le colonne `vis0` e `vis1` (relative
/// al segmento, che parte dalla colonna visiva `base`). Ogni tratto di sintassi è spezzato al
/// più ogni 240 byte; `col` è la colonna relativa al segmento e i caratteri prima della finestra
/// visibile non entrano nei pezzi.
fn line_draw_pieces(line: &str, runs: &[syntax::Span], seg: Segment, base: usize, vis0: usize, vis1: usize) -> Vec<DrawPiece> {
    let mut pieces = Vec::new();
    'runs: for &(s, e, tok) in runs {
        let a = s.max(seg.start);
        let b = e.min(seg.end);
        if b <= a {
            continue;
        }
        let mut chunk = String::new();
        let mut col = vcol(line, a);
        let mut chunk_col = col;
        let flush = |chunk: &mut String, at: usize, pieces: &mut Vec<DrawPiece>| {
            if !chunk.is_empty() {
                pieces.push(DrawPiece { col: at.saturating_sub(base), text: std::mem::take(chunk), tok });
            }
        };
        for c in line[a..b].chars() {
            let w = if c == '\t' { TAB - col % TAB } else { char_cols(c) };
            let screen_col = col.saturating_sub(base);
            if screen_col + w <= vis0 {
                col += w;
                chunk_col = col;
                continue;
            }
            if screen_col > vis1 {
                flush(&mut chunk, chunk_col, &mut pieces);
                break 'runs;
            }
            if c == '\t' {
                chunk.extend(std::iter::repeat_n(' ', w));
            } else if breaks_layout(c) {
                chunk.push(' ');
            } else {
                chunk.push(c);
            }
            col += w;
            if chunk.len() >= 240 {
                flush(&mut chunk, chunk_col, &mut pieces);
                chunk_col = col;
            }
        }
        flush(&mut chunk, chunk_col, &mut pieces);
    }
    pieces
}

pub struct Editor {
    pub path: PathBuf,
    crlf: bool,
    encoding: Encoding,
    pub lang: Lang,
    pub buf: Buffer,
    pub mode: Mode,
    /// Impronta dei byte del file all'ultima lettura o scrittura ([`Editor::changed_on_disk`]).
    disk: Option<u64>,
    preview: Option<Preview>,
    preview_version: u64,
    /// In modalità affiancata la tastiera va all'anteprima (ultimo click lì).
    pub preview_focus: bool,
    /// Scorrimenti (testo, anteprima) e generazione dell'impaginazione all'ultima
    /// sincronizzazione della modalità affiancata: una differenza = l'ha scorso l'utente.
    synced: Option<(f32, f32, u64)>,
    /// `states[i]` = stato dell'evidenziatore a inizio riga `i` (righe già calcolate).
    states: Vec<State>,
    /// (versione, colonne della riga più lunga).
    max_cols: (u64, usize),
    pub scroll_y: f32,
    pub scroll_x: f32,
    pub find: Option<Find>,
    pub geo: Geo,
    /// Rientro inserito da Tab: `\t` o quattro spazi, secondo il file.
    unit: String,
    /// Metà alta di una coppia surrogata arrivata con `WM_CHAR`.
    high: Option<u16>,
    /// Solo lettura (risposta dell'API explorer): si seleziona, si copia e si cerca.
    readonly: bool,
    /// Vista Modulo dei file `.http` (creata al primo disegno).
    pub form: Option<Box<ApiForm>>,
    /// Vista finestra del prompt (#137).
    pub prompt: Option<Box<PromptView>>,
    /// Cartella radice dell'albero (fin dove cercare `http-client.env.json`).
    pub root: Option<PathBuf>,
    /// Barra SQL e risultati dei file `.sql`.
    pub sql: Option<Box<SqlPanel>>,
    /// Messaggio breve nella barra di stato (esito di `Ctrl+Shift+L`): testo ed errore sì/no; sparisce al prossimo tasto.
    pub note: Option<(String, bool)>,
    /// Scorrimento dell'anteprima da applicare appena esiste (si crea al primo disegno).
    pending_preview_y: Option<f32>,
    /// Console momentanea (menu «Strumenti»): `path` è virtuale e non esiste sul disco finché
    /// non si salva con nome ([`Editor::save_as`]).
    pub console: Option<crate::entity::console::Console>,
    /// Al prossimo disegno il cursore va portato in vista a un terzo dell'altezza
    /// ([`Editor::reveal_block`]: Cerca nei file, `Ctrl+Click` sui simboli).
    reveal_pending: bool,
    /// Ancora (`file.md#ancora`) a cui scorrere l'anteprima appena è impaginata.
    pending_anchor: Option<String>,
    /// A capo automatico alla larghezza del testo: acceso solo per «Prima» e «Dopo» del
    /// Prompt Cleaner; spento la mappa è l'identità.
    wrap: bool,
    /// Mappa posizioni ↔ righe di schermo quando `wrap` è acceso.
    wrap_map: Wrap,
    /// Larghezza in colonne dell'ultimo calcolo della mappa (0 = mai calcolata).
    wrap_cols: usize,
    /// Simboli delle note nel margine sinistro (solo finestra del prompt, #205).
    gutter_marks: Vec<MarginMark>,
    /// Posto che serve ai fili dei contrasti a sinistra dei simboli (#240); 0 se non ce ne sono e
    /// negli altri editor.
    thread_room: f32,
    /// Numeri di riga nel margine: spenti nel «Prima» senza file collegato, accesi altrove.
    show_numbers: bool,
    /// Righe di testo dentro un blocco incollato: fondo lievemente diverso e riga verticale.
    pasted_lines: Vec<usize>,
    /// Didascalie di provenienza dei blocchi incollati, sulla prima riga di ognuno.
    pasted_captions: Vec<(usize, String)>,
    /// Fondi da disegnare sotto il testo, ordinati per riga (#205).
    underlays: Vec<Underlay>,
    /// Testo grigio in linea nel «Prima»: riga di testo e suffisso (#222).
    prompt_ghosts: Vec<(usize, String)>,
    /// Spazio sotto l'ultima riga del «Prima» per sezioni e tasti del template (#222).
    prompt_extra_h: f32,
    /// Disposizione dei testi grigi in linea, una voce per riga di testo.
    ghost_layouts: Vec<GhostLayout>,
    /// Righe di schermo aggiunte dai testi grigi prima di ogni riga di testo.
    ghost_before: Vec<usize>,
    /// Righe di schermo totali aggiunte dai testi grigi in linea.
    ghost_total_extra: usize,
    /// Caricamento in background in corso (apertura o riapertura con codifica).
    loading: Option<Loading>,
    /// Vista da rimettere quando il caricamento iniziale finisce (`set_view_state` in attesa).
    pending_view: Option<ViewState>,
    /// Selezione da rivelare quando il caricamento iniziale finisce (`reveal_block` in attesa).
    pending_reveal: Option<(usize, usize, usize, usize)>,
}

/// La didascalia che sta in `room`: intera, poi con il solo nome del file al posto del percorso, poi
/// accorciata in fondo; niente se non resta spazio per capirla.
fn fit_caption(caption: &str, room: f32, measure: &dyn Fn(&str) -> f32) -> Option<String> {
    const MIN: f32 = 60.0;
    if measure(caption) <= room {
        return Some(caption.to_string());
    }
    if room < MIN {
        return None;
    }
    let short = match caption.rfind(['/', '\\']) {
        Some(cut) => {
            // Il percorso comincia dal disco («C:\\») o dopo l'ultimo spazio prima della prima barra.
            let first = caption.find(['/', '\\']).unwrap_or(cut);
            let start = caption[..first].rfind(' ').map_or(0, |i| i + 1);
            format!("{}…{}", &caption[..start], &caption[cut..])
        }
        None => caption.to_string(),
    };
    if measure(&short) <= room {
        return Some(short);
    }
    let ends: Vec<usize> = short.char_indices().map(|(i, _)| i).collect();
    ends.iter().rev().map(|&i| format!("{}…", short[..i].trim_end())).find(|s| measure(s) <= room)
}

/// Lavoro di caricamento legato a questa tab.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Loading {
    id: u64,
    /// Riapertura con una codifica scelta: il contenuto attuale resta finché non arriva il nuovo.
    reopen: bool,
}

#[derive(Clone, Debug, Default)]
struct GhostChunk {
    /// 0 = sulla stessa riga di schermo dell'ultimo segmento del testo; 1.. = righe dopo.
    extra_row: usize,
    col: usize,
    text: String,
}

#[derive(Clone, Debug, Default)]
struct GhostLayout {
    chunks: Vec<GhostChunk>,
}

/// Byte del file (nessun limite di dimensione: conta solo la memoria).
#[cfg(test)]
fn read_bytes(path: &Path) -> Result<Vec<u8>, String> {
    std::fs::read(path).map_err(|e| crate::entity::i18n::fill("Impossibile leggere il file:\n{}", &[&e.to_string()]))
}

/// Legge il file e ne riconosce la codifica (`default` se non ha BOM e non è UTF-8 valido;
/// `forced`, la codifica ricordata per il file, vince sul rilevamento): (testo, aveva CRLF, codifica).
#[cfg(test)]
pub fn load_text(path: &Path, default: Encoding, forced: Option<Encoding>) -> Result<(String, bool, Encoding), String> {
    let bytes = read_bytes(path)?;
    let (text, enc) = encoding::decode_with(&bytes, default, forced)
        .map_err(|_| crate::entity::i18n::tr("Il file sembra binario: non può essere aperto nell'editor.").to_string())?;
    let crlf = text.contains("\r\n");
    Ok((text, crlf, enc))
}

/// Impronta del contenuto di `path`; `None` se non si legge.
fn disk_hash(path: &Path) -> Option<u64> {
    std::fs::read(path).ok().map(|b| file_load::bytes_hash(&b))
}

/// Testo dell'editor (fine riga qualsiasi) → testo da salvare con le fine riga originali.
pub fn normalize_eol(text: &str, crlf: bool) -> String {
    let lf = text.replace("\r\n", "\n").replace('\r', "\n");
    if crlf { lf.replace('\n', "\r\n") } else { lf }
}

/// Scrittura atomica: file temporaneo nella stessa cartella + rename.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let tmp = path.with_file_name(format!(".{name}.spritzer-tmp"));
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path).inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })
}

pub fn clipboard_get() -> Option<String> {
    clipboard::get_text()
}

pub fn clipboard_set(text: &str) {
    clipboard::set_text(&text.replace('\n', "\r\n"));
}

/// Intervallo di righe 1-based compreso coperto dalla selezione del buffer.
pub(super) fn selection_lines(buf: &Buffer) -> (usize, usize) {
    let (a, b) = buf.sel();
    let start = a.line + 1;
    let end = if b.col == 0 && b.line > a.line { b.line } else { b.line + 1 };
    (start, end.max(start))
}

/// Copia dall'editor con l'origine `file:riga-riga` nel registro delle copie (solo per i file
/// veri, non per i buffer di servizio del Modulo).
fn editor_clipboard_set(text: &str, path: &Path, start_line: usize, end_line: usize) {
    if !path.as_os_str().is_empty() {
        provenance::record(text, Origin::Editor { path: path.to_string_lossy().into_owned(), start_line, end_line });
    }
    clipboard_set(text);
}

/// Vista iniziale di un file secondo il tipo (i `.prompt.md` si aprono in modifica).
fn default_mode(path: &Path, lang: Lang) -> Mode {
    match lang {
        _ if crate::entity::prompt::file::is_prompt_path(path) => Mode::Edit,
        Lang::Markdown => Mode::Preview,
        Lang::Http => Mode::Form,
        _ => Mode::Edit,
    }
}

impl Editor {
    /// Apre `path`; `default` è la codifica dei file senza BOM che non sono UTF-8 valido.
    #[cfg(test)]
    pub fn open(path: &Path, default: Encoding) -> Result<Editor, String> {
        Editor::open_as(path, default, None)
    }

    /// Come [`Editor::open`], con la codifica ricordata per il file (`forced`) che vince sul
    /// rilevamento.
    #[cfg(test)]
    pub fn open_as(path: &Path, default: Encoding, forced: Option<Encoding>) -> Result<Editor, String> {
        let bytes = read_bytes(path)?;
        let decoded = file_load::decode(&bytes, default, forced)
            .map_err(|_| crate::entity::i18n::tr("Il file sembra binario: non può essere aperto nell'editor.").to_string())?;
        let lang = Lang::from_path(path);
        let parsed = (lang == Lang::Markdown).then(|| super::preview::parse_source(&decoded.text));
        let loaded = LoadedText::from_decoded(decoded, &bytes);
        Ok(Editor::from_loaded(path, lang, default_mode(path, lang), loaded, parsed))
    }

    /// Editor di `path` in attesa del caricamento in background: testo e stato arrivano con
    /// [`Editor::complete_load`].
    pub fn loading(path: &Path, default: Encoding, id: u64) -> Editor {
        let lang = Lang::from_path(path);
        let mut e = Editor::scratch("", lang, false);
        e.path = path.to_path_buf();
        e.encoding = default;
        e.unit = " ".repeat(TAB);
        e.sql = (lang == Lang::Sql).then(|| Box::new(SqlPanel::new(path)));
        e.mode = default_mode(path, lang);
        e.loading = Some(Loading { id, reopen: false });
        e
    }

    /// Costruisce l'editor dal testo caricato e dall'eventuale anteprima già analizzata.
    #[cfg(test)]
    fn from_loaded(path: &Path, lang: Lang, mode: Mode, loaded: LoadedText, parsed: Option<Parsed>) -> Editor {
        let base = path.parent().map(Path::to_path_buf).unwrap_or_default();
        let preview = parsed.map(|p| Preview::from_parsed(p, base));
        let preview_version = if preview.is_some() { 0 } else { u64::MAX };
        let max_cols = (0, loaded.max_cols);
        Editor {
            disk: Some(loaded.disk),
            path: path.to_path_buf(),
            crlf: loaded.crlf,
            encoding: loaded.encoding,
            lang,
            unit: loaded.unit,
            buf: loaded.buf,
            mode,
            preview,
            preview_version,
            preview_focus: false,
            synced: None,
            states: Vec::new(),
            max_cols,
            scroll_y: 0.0,
            scroll_x: 0.0,
            find: None,
            geo: Geo::default(),
            high: None,
            readonly: false,
            form: None,
            prompt: None,
            root: None,
            sql: (lang == Lang::Sql).then(|| Box::new(SqlPanel::new(path))),
            note: None,
            pending_preview_y: None,
            console: None,
            reveal_pending: false,
            pending_anchor: None,
            wrap: false,
            wrap_map: Wrap::new(),
            wrap_cols: 0,
            gutter_marks: Vec::new(),
            thread_room: 0.0,
            show_numbers: true,
            pasted_lines: Vec::new(),
            pasted_captions: Vec::new(),
            underlays: Vec::new(),
            prompt_ghosts: Vec::new(),
            prompt_extra_h: 0.0,
            ghost_layouts: Vec::new(),
            ghost_before: Vec::new(),
            ghost_total_extra: 0,
            loading: None,
            pending_view: None,
            pending_reveal: None,
        }
    }

    /// Console momentanea in memoria, con il testo iniziale `text`, nella cartella `dir` (quella
    /// del workspace: ambienti e file relativi si cercano lì). Il testo iniziale non conta come
    /// modifica.
    pub fn console(c: crate::entity::console::Console, dir: &Path, text: &str) -> Editor {
        let path = c.virtual_path(dir);
        let lang = Lang::from_path(&path);
        let mut e = Editor::scratch(text, lang, false);
        e.unit = file_load::indent_unit(text);
        e.mode = if lang == Lang::Http { Mode::Form } else { Mode::Edit };
        e.sql = (lang == Lang::Sql).then(|| Box::new(SqlPanel::console(&path)));
        e.path = path;
        e.console = Some(c);
        if c.kind == crate::entity::console::ConsoleKind::Prompt {
            e.prompt = Some(Box::new(PromptView::new()));
            e.enable_wrap();
        }
        e
    }

    /// Salva una console come file `path` (fine riga LF, niente BOM): da lì è un documento
    /// normale (percorso vero, connessione SQL ricordata per il file). In caso di errore resta
    /// console.
    pub fn save_as(&mut self, path: &Path) -> Result<(), String> {
        let old = std::mem::replace(&mut self.path, path.to_path_buf());
        if let Err(e) = self.save() {
            self.path = old;
            return Err(e);
        }
        self.console = None;
        if let Some(f) = self.form.as_deref_mut() {
            f.set_file(path);
        }
        if let Some(p) = self.sql.as_deref_mut() {
            p.saved_as(path);
        }
        Ok(())
    }

    /// File sul disco mostrato (`None` per le console momentanee).
    pub fn file(&self) -> Option<&Path> {
        self.console.is_none().then_some(self.path.as_path())
    }

    /// Seleziona da `start` della riga `line` a `end` della riga `end_line` (0-based; la stessa
    /// riga per un'occorrenza normale, righe diverse per uno snippet su più righe) e porta la
    /// selezione in vista al prossimo disegno: salto da Cerca, Cerca nei file e dal `Ctrl+Click`
    /// sui simboli. Valori fuori dal testo si limitano al testo, su confini di carattere.
    pub fn reveal_block(&mut self, line: usize, start: usize, end_line: usize, end: usize) {
        if self.is_loading() {
            self.pending_reveal = Some((line, start, end_line, end));
            return;
        }
        let last = self.buf.lines.len().saturating_sub(1);
        let lines = &self.buf.lines;
        let fix = |line: usize, mut c: usize| {
            let text = &lines[line];
            c = c.min(text.len());
            while !text.is_char_boundary(c) {
                c -= 1;
            }
            c
        };
        let l0 = line.min(last);
        let l1 = end_line.min(last).max(l0);
        let a = fix(l0, start);
        let b = if l1 == l0 { fix(l1, end).max(a) } else { fix(l1, end) };
        self.buf.anchor = Pos::new(l0, a);
        self.buf.cursor = Pos::new(l1, b);
        self.buf.goal = None;
        self.reveal_pending = true;
    }

    /// Dove si sta leggendo: scorrimenti, caret e selezione (per riaprire il file allo stesso punto).
    pub fn view_state(&self) -> ViewState {
        if self.is_initial_loading()
            && let Some(v) = self.pending_view
        {
            return v;
        }
        let preview_y = self.preview.as_ref().map(|p| p.scroll).or(self.pending_preview_y).unwrap_or(0.0);
        ViewState {
            scroll_y: self.scroll_y,
            scroll_x: self.scroll_x,
            preview_y,
            cursor: (self.buf.cursor.line, self.buf.cursor.col),
            anchor: (self.buf.anchor.line, self.buf.anchor.col),
            page: 0,
        }
    }

    /// Rimette la posizione ricordata. Gli scorrimenti si limitano al contenuto al primo disegno
    /// (l'anteprima si impagina dopo: l'offset aspetta che esista). Il caret si porta dentro il
    /// testo, su un confine di carattere.
    pub fn set_view_state(&mut self, v: &ViewState) {
        if self.is_initial_loading() {
            self.pending_view = Some(*v);
            return;
        }
        let last = self.buf.lines.len().saturating_sub(1);
        let fix = |p: (usize, usize), lines: &[String]| {
            let (l, mut c) = (p.0.min(last), p.1);
            let line = &lines[l];
            c = c.min(line.len());
            while c > 0 && !line.is_char_boundary(c) {
                c -= 1;
            }
            Pos::new(l, c)
        };
        self.buf.cursor = fix(v.cursor, &self.buf.lines);
        self.buf.anchor = fix(v.anchor, &self.buf.lines);
        self.buf.goal = None;
        self.scroll_y = v.scroll_y.max(0.0);
        self.scroll_x = v.scroll_x.max(0.0);
        match &mut self.preview {
            Some(p) => p.scroll = v.preview_y.max(0.0),
            None => self.pending_preview_y = Some(v.preview_y.max(0.0)),
        }
    }

    /// Caricamento in background in corso (apertura o riapertura con codifica).
    pub fn is_loading(&self) -> bool {
        self.loading.is_some()
    }

    /// Caricamento iniziale: il buffer è ancora vuoto, il file non è mai stato mostrato.
    pub fn is_initial_loading(&self) -> bool {
        self.loading.is_some_and(|l| !l.reopen)
    }

    /// Riapertura con una codifica scelta in corso: il contenuto vecchio resta a vista.
    pub fn is_reopen_loading(&self) -> bool {
        self.loading.is_some_and(|l| l.reopen)
    }

    /// Id del lavoro di caricamento in corso, se c'è.
    pub fn load_id(&self) -> Option<u64> {
        self.loading.map(|l| l.id)
    }

    /// Segna una riapertura con codifica in corso; false se c'è già un caricamento.
    pub fn start_reopen(&mut self, id: u64) -> bool {
        if self.loading.is_some() {
            return false;
        }
        self.loading = Some(Loading { id, reopen: true });
        true
    }

    /// Annulla il caricamento in corso (errore di una riapertura): resta il contenuto di prima.
    pub fn cancel_load(&mut self) {
        self.loading = None;
    }

    /// Applica il testo caricato in background. Per l'apertura ripristina anche la vista e il
    /// blocco in attesa; per la riapertura conserva il punto di lettura e scarta Modulo/ricerca.
    pub fn complete_load(&mut self, loaded: LoadedText, parsed: Option<Parsed>) {
        let reopen = self.is_reopen_loading();
        let view = if reopen { Some(self.view_state()) } else { self.pending_view.take() };
        let reveal = self.pending_reveal.take();
        let base = self.path.parent().map(Path::to_path_buf).unwrap_or_default();
        let preview = parsed.map(|p| Preview::from_parsed(p, base));
        self.encoding = loaded.encoding;
        self.disk = Some(loaded.disk);
        self.crlf = loaded.crlf;
        self.unit = loaded.unit;
        self.buf = loaded.buf;
        self.states.clear();
        self.synced = None;
        self.max_cols = (self.buf.version, loaded.max_cols);
        self.wrap_map.reset();
        self.preview = preview;
        self.preview_version = if self.preview.is_some() { self.buf.version } else { u64::MAX };
        self.loading = None;
        if reopen {
            self.form = None;
            self.find = None;
            self.note = None;
        }
        if let Some(v) = view {
            self.set_view_state(&v);
        }
        if let Some(y) = self.pending_preview_y.take()
            && let Some(p) = &mut self.preview
        {
            p.scroll = y;
        }
        if let Some((line, start, end_line, end)) = reveal {
            self.reveal_block(line, start, end_line, end);
        }
    }

    /// La tab del documento lascia la vista: si liberano le cache che si ricostruiscono al
    /// prossimo disegno (impaginazione dell'anteprima, stati dell'evidenziatore, riga più lunga).
    /// Testo, annulla, caret e scorrimenti restano.
    pub fn park(&mut self) {
        if let Some(p) = self.preview.take() {
            self.pending_preview_y = Some(p.scroll);
        }
        self.preview_version = u64::MAX;
        self.states = Vec::new();
        self.max_cols = (u64::MAX, 0);
        if let Some(p) = self.prompt.as_deref_mut() {
            p.card.leave();
        }
    }

    /// Area di testo senza file (corpo e risposta del Modulo dell'API explorer).
    pub fn scratch(text: &str, lang: Lang, readonly: bool) -> Editor {
        Editor {
            disk: None,
            path: PathBuf::new(),
            crlf: false,
            encoding: Encoding::Utf8,
            lang,
            unit: "  ".into(),
            buf: Buffer::new(text),
            mode: Mode::Edit,
            preview: None,
            preview_version: u64::MAX,
            preview_focus: false,
            synced: None,
            states: Vec::new(),
            max_cols: (u64::MAX, 0),
            scroll_y: 0.0,
            scroll_x: 0.0,
            find: None,
            geo: Geo::default(),
            high: None,
            readonly,
            form: None,
            prompt: None,
            root: None,
            sql: None,
            note: None,
            pending_preview_y: None,
            console: None,
            reveal_pending: false,
            pending_anchor: None,
            wrap: false,
            wrap_map: Wrap::new(),
            wrap_cols: 0,
            gutter_marks: Vec::new(),
            thread_room: 0.0,
            show_numbers: true,
            pasted_lines: Vec::new(),
            pasted_captions: Vec::new(),
            underlays: Vec::new(),
            prompt_ghosts: Vec::new(),
            prompt_extra_h: 0.0,
            ghost_layouts: Vec::new(),
            ghost_before: Vec::new(),
            ghost_total_extra: 0,
            loading: None,
            pending_view: None,
            pending_reveal: None,
        }
    }

    /// Imposta i simboli del margine, se mostrare i numeri di riga e i blocchi incollati del
    /// «Prima» (#205). Gli altri editor non la chiamano e restano con numeri e niente decorazioni.
    pub(super) fn set_prompt_decor(
        &mut self,
        mut marks: Vec<MarginMark>,
        show_numbers: bool,
        mut pasted_lines: Vec<usize>,
        captions: Vec<(usize, String)>,
    ) {
        marks.sort_by_key(|m| m.line);
        pasted_lines.sort_unstable();
        pasted_lines.dedup();
        self.gutter_marks = marks;
        self.show_numbers = show_numbers;
        self.pasted_lines = pasted_lines;
        self.pasted_captions = captions;
    }

    /// Posto per i fili dei contrasti a sinistra dei simboli del margine (#240).
    pub(super) fn set_thread_room(&mut self, room: f32) {
        self.thread_room = room;
    }

    /// Margine senza fili: cifre del numero di riga (almeno tre) e posto del simbolo.
    fn base_gutter(&self, cw: f32) -> f32 {
        let digits = self.buf.lines.len().to_string().len().max(3);
        digits as f32 * cw + 30.0
    }

    /// Posto del simbolo nel margine senza fili, dal bordo sinistro.
    fn base_mark_x(&self, cw: f32) -> f32 {
        if self.show_numbers { 1.0 } else { ((self.base_gutter(cw) - 20.0) / 2.0).max(0.0) }
    }

    /// Quanto simbolo e testo si spostano perché i fili stiano a sinistra del simbolo.
    fn thread_extra(&self, cw: f32) -> f32 {
        (self.thread_room - self.base_mark_x(cw)).max(0.0)
    }

    /// Larghezza del margine per celle larghe `cw`: la usano disegno, a capo, mouse e sezioni
    /// dei template.
    pub(super) fn gutter_width(&self, cw: f32) -> f32 {
        self.base_gutter(cw) + self.thread_extra(cw)
    }

    /// Posto del simbolo dal bordo sinistro dell'area di testo.
    pub(super) fn mark_x(&self, cw: f32) -> f32 {
        self.base_mark_x(cw) + self.thread_extra(cw)
    }

    /// Fondi sotto il testo; a parità di riga resta l'ordine dato (il primo sta più in basso).
    pub(super) fn set_underlays(&mut self, mut underlays: Vec<Underlay>) {
        underlays.sort_by_key(|u| u.line);
        self.underlays = underlays;
    }

    #[cfg(test)]
    pub(super) fn shows_line_numbers(&self) -> bool {
        self.show_numbers
    }

    #[cfg(test)]
    pub(super) fn margin_marks(&self) -> &[MarginMark] {
        &self.gutter_marks
    }

    #[cfg(test)]
    pub(super) fn pasted_decor(&self) -> (&[usize], &[(usize, String)]) {
        (&self.pasted_lines, &self.pasted_captions)
    }

    /// Accende il a capo automatico (solo «Prima» e «Dopo» del Prompt Cleaner).
    pub(super) fn enable_wrap(&mut self) {
        self.wrap = true;
        self.wrap_map.reset();
        self.wrap_cols = 0;
        self.sync_wrap(80);
    }

    /// Vero se l'editor va a capo automaticamente.
    #[cfg(test)]
    pub(super) fn wraps(&self) -> bool {
        self.wrap
    }

    /// Ricalcola la mappa alla larghezza in colonne indicata (solo con `wrap`).
    fn sync_wrap(&mut self, cols: usize) {
        if !self.wrap {
            return;
        }
        let cols = cols.max(1);
        self.wrap_cols = cols;
        self.wrap_map.update(&self.buf.lines, &self.buf.line_stamps, cols);
        self.update_ghost_layout();
    }

    /// Testi grigi in linea e spazio sotto l'ultima riga del «Prima» (#222).
    pub(super) fn set_prompt_extras(&mut self, ghosts: Vec<(usize, String)>, extra_h: f32) {
        if self.prompt_ghosts == ghosts && self.prompt_extra_h == extra_h {
            return;
        }
        self.prompt_ghosts = ghosts;
        self.prompt_extra_h = extra_h.max(0.0);
        self.update_ghost_layout();
    }

    /// Ricalcola la disposizione dei testi grigi in linea con l'ultimo a capo.
    fn update_ghost_layout(&mut self) {
        let n = self.buf.lines.len();
        let mut layouts = Vec::with_capacity(n);
        let mut before = Vec::with_capacity(n);
        let mut total = 0usize;
        if self.wrap && !self.prompt_ghosts.is_empty() && self.wrap_map.width() > 0 {
            let width = self.wrap_map.width().max(1);
            let mut ghosts: Vec<Option<&str>> = vec![None; n];
            for (line, s) in &self.prompt_ghosts {
                if *line < n && !s.is_empty() {
                    ghosts[*line] = Some(s.as_str());
                }
            }
            let wrap = super::prompt_view::template_sections::wrap_mono;
            for line in 0..n {
                before.push(total);
                let Some(ghost) = ghosts[line] else {
                    layouts.push(GhostLayout::default());
                    continue;
                };
                let segs = self.wrap_map.segments(line);
                let start_col = segs.last().map_or(0, |s| s.cols);
                let full_row = start_col >= width;
                let chunks = if full_row { wrap(ghost, width, width) } else { wrap(ghost, width - start_col, width) };
                let mut out = Vec::with_capacity(chunks.len());
                let mut extra_rows = 0usize;
                for (k, chunk) in chunks.into_iter().enumerate() {
                    let extra_row = if full_row { k + 1 } else { k };
                    let col = if extra_row == 0 { start_col } else { 0 };
                    extra_rows = extra_rows.max(extra_row);
                    out.push(GhostChunk { extra_row, col, text: chunk });
                }
                total += extra_rows;
                layouts.push(GhostLayout { chunks: out });
            }
        } else {
            for _ in 0..n {
                layouts.push(GhostLayout::default());
                before.push(0);
            }
        }
        self.ghost_layouts = layouts;
        self.ghost_before = before;
        self.ghost_total_extra = total;
    }

    /// Riga di schermo iniziale della riga di testo `line`, testi grigi in linea compresi.
    fn line_display_start(&self, line: usize) -> usize {
        self.wrap_map.line_start_row(line) + self.ghost_before.get(line).copied().unwrap_or(0)
    }

    /// Riga di testo e segmento di una riga di schermo; `None` per le continuazioni dei testi
    /// grigi in linea o oltre il testo.
    fn display_line_of_row(&self, drow: usize) -> Option<(usize, usize)> {
        if self.buf.lines.is_empty() {
            return None;
        }
        if !self.wrap {
            return (drow < self.buf.lines.len()).then_some((drow, 0));
        }
        let mut lo = 0usize;
        let mut hi = self.buf.lines.len();
        while lo + 1 < hi {
            let mid = (lo + hi) / 2;
            if self.line_display_start(mid) <= drow {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        if self.line_display_start(lo) > drow {
            return None;
        }
        let segs = self.wrap_map.segments(lo).len().max(1);
        let rel = drow - self.line_display_start(lo);
        (rel < segs).then_some((lo, rel))
    }

    /// Righe di schermo occupate dal testo (righe andate a capo e continuazioni grigie).
    pub(in crate::boundary::ui::explorer) fn prompt_text_rows(&self) -> usize {
        if self.wrap { self.wrap_map.rows() + self.ghost_total_extra } else { self.buf.lines.len() }
    }

    /// Ricalcola la mappa con la geometria dell'ultimo disegno.
    fn sync_wrap_from_geo(&mut self) {
        if !self.wrap {
            return;
        }
        let g = &self.geo;
        let cols = if g.cw > 0.0 && g.text.w > 0.0 {
            let text_w = (g.text.w - g.gutter - BAR).max(g.cw);
            ((text_w / g.cw).floor() as usize).max(1)
        } else if self.wrap_cols > 0 {
            self.wrap_cols
        } else {
            80
        };
        self.sync_wrap(cols);
    }

    /// Posizione (riga di schermo, colonna in celle) di `pos`; senza `wrap` è la riga di testo.
    pub(super) fn screen_pos(&self, pos: Pos) -> (usize, usize) {
        if self.wrap {
            let (row, col) = self.wrap_map.screen_of(&self.buf.lines, pos);
            (row + self.ghost_before.get(pos.line).copied().unwrap_or(0), col)
        } else {
            let line = self.buf.lines.get(pos.line).map_or("", String::as_str);
            (pos.line, vcol(line, pos.col))
        }
    }

    /// Segmenti di schermo della riga di testo `line`: (riga di schermo, intervallo di byte).
    /// Senza `wrap` è un solo segmento con l'intera riga, sulla stessa riga di schermo.
    pub(super) fn screen_segments(&self, line: usize) -> Vec<(usize, Segment)> {
        let Some(text) = self.buf.lines.get(line) else { return Vec::new() };
        if self.wrap {
            let start_row = self.line_display_start(line);
            self.wrap_map
                .segments(line)
                .iter()
                .enumerate()
                .map(|(k, seg)| (start_row + k, *seg))
                .collect()
        } else {
            vec![(line, Segment { start: 0, end: text.len(), cols: 0 })]
        }
    }

    /// Riga di schermo e colonna in celle del cursore.
    fn cursor_cells(&self) -> (usize, usize) {
        self.screen_pos(self.buf.cursor)
    }

    /// Sostituisce tutto il testo (nuovo buffer, niente annulla) e torna in cima.
    pub fn replace_text(&mut self, text: &str, lang: Lang) {
        self.buf = Buffer::new(text);
        self.lang = lang;
        self.states.clear();
        self.max_cols = (u64::MAX, 0);
        self.scroll_x = 0.0;
        self.scroll_y = 0.0;
        self.wrap_map.reset();
        self.ghost_layouts.clear();
        self.ghost_before.clear();
        self.ghost_total_extra = 0;
    }

    pub fn is_http(&self) -> bool {
        self.lang == Lang::Http
    }

    /// Console momentanea della finestra del prompt (#137).
    pub fn is_prompt_console(&self) -> bool {
        self.console.is_some_and(|c| c.kind == crate::entity::console::ConsoleKind::Prompt)
    }

    /// Rotella nel «Dopo» o nell'elenco della finestra del prompt; false se va all'editor.
    pub fn prompt_wheel(&mut self, x: f32, y: f32, delta: i32, horizontal: bool) -> bool {
        let Some(mut pv) = self.prompt.take() else { return false };
        let handled = pv.wheel(x, y, delta, horizontal);
        self.prompt = Some(pv);
        handled
    }

    /// Incolla nella finestra del prompt registrando l'intervallo incollato (per #134).
    fn paste_prompt_text(&mut self, text: &str) {
        let old = self.buf.text();
        if let Some(p) = self.prompt.as_deref_mut() {
            p.sync_text(&old);
        }
        let (a, b) = self.buf.sel();
        let start = super::prompt_view::pos_to_byte(&old, a);
        let old_end = super::prompt_view::pos_to_byte(&old, b);
        self.buf.insert(text, EditKind::Other);
        let new_text = self.buf.text();
        let suffix = old.len().saturating_sub(old_end);
        let inserted = new_text.len().saturating_sub(start + suffix);
        if let Some(p) = self.prompt.as_deref_mut() {
            p.sync_text(&new_text);
            p.add_pasted(start..start + inserted);
        }
        self.ensure_visible();
    }

    /// Modulo e buffer insieme (il Modulo legge e riscrive il buffer).
    pub fn form_parts(&mut self) -> Option<(&mut ApiForm, &mut Buffer)> {
        if self.mode != Mode::Form {
            return None;
        }
        let form = self.form.as_deref_mut()?;
        Some((form, &mut self.buf))
    }

    /// Porta nel buffer le modifiche del Modulo ancora in un campo (prima di salvare, chiudere,
    /// cambiare vista).
    pub fn commit_form(&mut self) {
        if let Some(f) = self.form.as_deref_mut() {
            f.commit(&mut self.buf);
        }
    }

    pub fn modified(&self) -> bool {
        self.loading.is_none() && self.buf.modified()
    }

    pub fn is_markdown(&self) -> bool {
        self.lang == Lang::Markdown
    }

    /// File `.prompt.md` del workspace: si apre in modifica (il testo è il «Prima» del prompt) e
    /// ha il segno dedicato sulla tab.
    pub fn is_prompt(&self) -> bool {
        self.console.is_none() && crate::entity::prompt::file::is_prompt_path(&self.path)
    }

    fn encode_and_write(&mut self) -> Result<Vec<u8>, String> {
        if self.is_loading() {
            return Ok(Vec::new());
        }
        self.commit_form();
        let text = normalize_eol(&self.buf.text(), self.crlf);
        let bytes = match encoding::encode(&text, self.encoding) {
            Ok(b) => b,
            Err(u) => {
                // Il messaggio è nella barra di stato: l'errore vuoto dice a chi chiama di non ripeterlo.
                self.note = Some((
                    crate::entity::i18n::fill(
                        "Il carattere «{}» (riga {}) non esiste in {}: usa «Salva con codifica…» e scegli UTF-8",
                        &[&u.ch.to_string(), &u.line.to_string(), self.encoding.label()],
                    ),
                    true,
                ));
                return Err(String::new());
            }
        };
        write_atomic(&self.path, &bytes).map_err(|e| crate::entity::i18n::fill("Salvataggio non riuscito:\n{}", &[&e.to_string()]))?;
        self.buf.mark_saved();
        self.disk = Some(file_load::bytes_hash(&bytes));
        Ok(bytes)
    }

    pub fn save(&mut self) -> Result<(), String> {
        self.encode_and_write().map(|_| ())
    }

    /// Il file sul disco non è più quello letto o scritto da questo editor (cambiato o sparito).
    pub fn changed_on_disk(&self) -> bool {
        self.console.is_none() && !self.is_loading() && self.disk.is_some() && disk_hash(&self.path) != self.disk
    }

    /// Il buffer è stato allineato al file da fuori: il disco di adesso è quello di riferimento.
    pub fn refresh_disk(&mut self) {
        if !self.is_loading() {
            self.disk = disk_hash(&self.path);
        }
    }

    /// Il menu delle codifiche ha senso: file vero sul disco, modificabile, non in caricamento.
    pub fn encoding_menu_enabled(&self) -> bool {
        !self.readonly && self.console.is_none() && !self.path.as_os_str().is_empty() && !self.is_loading()
    }

    /// Il punto è sull'etichetta della codifica nella barra di stato.
    pub fn over_encoding(&self, x: f32, y: f32) -> bool {
        self.geo.enc.w > 0.0 && self.geo.enc.contains(x, y)
    }

    /// Codifica con cui il file è stato letto e sarà salvato.
    pub fn encoding(&self) -> Encoding {
        self.encoding
    }

    /// «Salva con codifica»: cambia la codifica e salva subito; se non riesce la codifica resta
    /// quella di prima (errore vuoto = messaggio già nella barra di stato).
    #[cfg(test)]
    pub fn save_with(&mut self, enc: Encoding) -> Result<(), String> {
        let old = std::mem::replace(&mut self.encoding, enc);
        self.save().inspect_err(|_| self.encoding = old)
    }

    /// Come [`Editor::save_with`], ma restituisce anche la codifica che il rilevamento avrebbe
    /// scelto per i byte appena scritti (`None` se binari): la usa il menu delle codifiche per
    /// ricordare solo le scelte che il rilevamento non rifarebbe, senza rileggere il file.
    pub fn save_with_auto(&mut self, enc: Encoding, default: Encoding) -> Result<Option<Encoding>, String> {
        let old = std::mem::replace(&mut self.encoding, enc);
        match self.encode_and_write() {
            Ok(bytes) => Ok(encoding::detect_encoding(&bytes, default).ok()),
            Err(e) => {
                self.encoding = old;
                Err(e)
            }
        }
    }

    /// «Riapri con codifica»: rilegge i byte dal disco decodificandoli con `enc` (le modifiche
    /// non salvate si perdono; chi chiama chiede conferma). Il caret resta dov'era, se c'è.
    #[cfg(test)]
    pub fn reopen_with(&mut self, enc: Encoding) -> Result<(), String> {
        let bytes = read_bytes(&self.path)?;
        let decoded = file_load::decode_as(&bytes, enc);
        let parsed = (self.lang == Lang::Markdown).then(|| super::preview::parse_source(&decoded.text));
        let loaded = LoadedText::from_decoded(decoded, &bytes);
        self.loading = Some(Loading { id: u64::MAX, reopen: true });
        self.complete_load(loaded, parsed);
        Ok(())
    }

    /// C'è un'area di testo modificabile (non solo anteprima o Modulo)?
    pub fn editing(&self) -> bool {
        matches!(self.mode, Mode::Edit | Mode::Split)
    }

    /// La barra di ricerca si vede: sul testo quando lo si modifica, sull'anteprima quando c'è.
    fn find_shown(&self, f: &Find) -> bool {
        if self.is_prompt_console() {
            return false;
        }
        if f.preview { matches!(self.mode, Mode::Preview | Mode::Split) } else { self.editing() }
    }

    /// La tastiera va all'anteprima Markdown (solo anteprima, o affiancata dopo un click lì).
    pub fn preview_active(&self) -> bool {
        self.is_markdown() && (self.mode == Mode::Preview || (self.mode == Mode::Split && self.preview_focus))
    }

    /// Testo selezionato, nell'anteprima se è lì la tastiera; vuoto senza selezione.
    pub(super) fn selection_text(&self) -> String {
        if self.preview_active() {
            return self.preview.as_ref().map(Preview::selected_text).unwrap_or_default();
        }
        self.buf.selected_text()
    }

    // ---------- geometria ----------

    /// Rettangoli di intestazione, ricerca, corpo e barra di stato dentro `r`.
    pub fn areas(&self, r: Rect) -> (Rect, Option<Rect>, Rect, Rect) {
        let header = Rect::new(r.x, r.y, r.w, HEADER_H);
        let mut y = r.y + HEADER_H;
        if self.sql.is_some() {
            y += sql_panel::BAR_H;
        }
        let find = self.find.as_ref().filter(|f| self.find_shown(f)).map(|_| {
            let f = Rect::new(r.x, y, r.w, FIND_H);
            y += FIND_H;
            f
        });
        let status = Rect::new(r.x, r.y + r.h - STATUS_H, r.w, STATUS_H);
        let results = self.sql.as_ref().map_or(0.0, |p| p.results_height((status.y - y).max(0.0)));
        let body = Rect::new(r.x, y, r.w, (status.y - results - y).max(0.0));
        (header, find, body, status)
    }

    /// Barra SQL e pannello risultati dentro `r` (file `.sql`), più l'altezza disponibile per
    /// testo e risultati insieme (per il divisore).
    pub fn sql_rects(&self, r: Rect) -> Option<(Rect, Rect, f32)> {
        self.sql.as_ref()?;
        let (_, _, body, status) = self.areas(r);
        let bar = Rect::new(r.x, r.y + HEADER_H, r.w, sql_panel::BAR_H);
        let top = body.y + body.h;
        Some((bar, Rect::new(r.x, top, r.w, (status.y - top).max(0.0)), (status.y - body.y).max(0.0)))
    }

    /// Pulsanti dell'intestazione, da destra a sinistra.
    pub fn buttons(&self, header: Rect) -> Vec<(Btn, Rect, &'static str)> {
        let mut out = Vec::new();
        let mut right = header.x + header.w - 6.0;
        let mut add = |b: Btn, w: f32, label: &'static str, gap: f32| {
            right -= w;
            out.push((b, Rect::new(right, header.y + 6.0, w, header.h - 12.0), label));
            right -= gap;
        };
        add(Btn::Close, 26.0, "✕", 4.0);
        if self.is_loading() {
            return out;
        }
        if !self.is_prompt_console() {
            add(Btn::Save, 52.0, "Salva", 10.0);
        }
        if self.is_markdown() {
            add(Btn::Mode(Mode::Preview), 74.0, "Anteprima", 0.0);
            if header.w >= SPLIT_MIN_W {
                add(Btn::Mode(Mode::Split), 76.0, "Affiancata", 0.0);
            }
            add(Btn::Mode(Mode::Edit), 66.0, "Modifica", 0.0);
        }
        if self.is_http() {
            add(Btn::Mode(Mode::Edit), 74.0, "Sorgente", 0.0);
            add(Btn::Mode(Mode::Form), 68.0, "Modulo", 0.0);
        }
        out
    }

    fn find_buttons(&self, f: Rect) -> Vec<(Btn, Rect, &'static str)> {
        let y = f.y + 5.0;
        let h = f.h - 10.0;
        let r = f.x + f.w - 8.0;
        vec![
            (Btn::FindClose, Rect::new(r - 24.0, y, 24.0, h), "✕"),
            (Btn::FindNext, Rect::new(r - 52.0, y, 24.0, h), "↓"),
            (Btn::FindPrev, Rect::new(r - 78.0, y, 24.0, h), "↑"),
            (Btn::FindRegex, Rect::new(r - 106.0, y, 24.0, h), ".*"),
            (Btn::FindWord, Rect::new(r - 132.0, y, 24.0, h), "ab"),
            (Btn::FindCase, Rect::new(r - 158.0, y, 24.0, h), "Aa"),
        ]
    }

    /// Pulsante sotto il punto (intestazione o barra di ricerca).
    pub fn button_at(&self, r: Rect, x: f32, y: f32) -> Option<Btn> {
        self.button_rect_at(r, x, y).map(|(b, _)| b)
    }

    /// Come [`Editor::button_at`], con il rettangolo del pulsante (per il tooltip).
    pub fn button_rect_at(&self, r: Rect, x: f32, y: f32) -> Option<(Btn, Rect)> {
        let (header, find, _, _) = self.areas(r);
        let mut all = self.buttons(header);
        if let Some(f) = find {
            all.extend(self.find_buttons(f));
        }
        all.into_iter().find(|(_, b, _)| b.contains(x, y)).map(|(b, r, _)| (b, r))
    }

    /// Il punto è sul testo modificabile (per il cursore a I)?
    pub fn over_text(&self, x: f32, y: f32) -> bool {
        let g = &self.geo;
        self.editing() && !self.is_loading() && g.text.contains(x, y) && x < g.text.x + g.text.w - BAR && y < g.text.y + g.text.h - BAR
    }

    /// Riga e byte del carattere sotto il punto (per difetto, non arrotondato come [`Self::pos_at`]):
    /// `None` fuori dal testo, sui numeri di riga o oltre la fine della riga.
    pub fn char_at(&self, x: f32, y: f32) -> Option<(usize, usize)> {
        let g = &self.geo;
        if !self.over_text(x, y) || x < g.text.x + g.gutter || g.line_h <= 0.0 || g.cw <= 0.0 {
            return None;
        }
        let row = ((y - g.text.y + self.scroll_y) / g.line_h).floor();
        if row < 0.0 {
            return None;
        }
        let v = ((x - g.text.x - g.gutter + self.scroll_x) / g.cw).floor().max(0.0) as usize;
        if self.wrap {
            let (line, seg) = self.display_line_of_row(row as usize)?;
            let buffer_row = self.wrap_map.line_start_row(line) + seg;
            return self.wrap_map.char_at(&self.buf.lines, buffer_row, v);
        }
        let line = row as usize;
        let text = self.buf.lines.get(line)?;
        // `col_at` arrotonda al bordo più vicino: si toglie mezza colonna per avere quella sotto.
        let mut col = col_at(text, v);
        if col > 0 && vcol(text, col) > v {
            col = text[..col].char_indices().next_back().map_or(0, |(i, _)| i);
        }
        (col < text.len()).then_some((line, col))
    }

    /// Identificatore di codice (`Ctrl+Click` sui simboli) che contiene il byte `col` della riga
    /// `line`: `(inizio, fine)` in byte. Si analizza solo quella riga, partendo dallo stato
    /// dell'evidenziatore a inizio riga (già calcolato per il disegno).
    pub fn symbol_at(&mut self, line: usize, col: usize) -> Option<(usize, usize)> {
        if !symbols::has_symbols(self.lang) || line >= self.buf.lines.len() {
            return None;
        }
        self.ensure_states(line + 1);
        let state = *self.states.get(line)?;
        symbols::ident_at(self.lang, &self.buf.lines[line], state, col)
    }

    /// Il punto è nel campo di ricerca?
    pub fn over_find_field(&self, x: f32, y: f32) -> bool {
        !self.is_loading() && self.find.is_some() && self.geo.find.contains(x, y) && x < self.geo.find.x + self.geo.find.w - 170.0
    }

    /// Posizione nel testo sotto il punto (anche fuori dall'area: si limita ai bordi).
    pub fn pos_at(&self, x: f32, y: f32) -> Pos {
        let g = &self.geo;
        let lh = g.line_h.max(1.0);
        let row = ((y - g.text.y + self.scroll_y) / lh).floor().max(0.0) as usize;
        let v = ((x - g.text.x - g.gutter + self.scroll_x) / g.cw.max(1.0)).round().max(0.0) as usize;
        if self.wrap {
            if self.buf.lines.is_empty() {
                return Pos::default();
            }
            if let Some((line, seg)) = self.display_line_of_row(row) {
                let buffer_row = self.wrap_map.line_start_row(line) + seg;
                return self.wrap_map.pos_at(&self.buf.lines, buffer_row, v);
            }
            // Continuazione di un testo grigio o piè di pagina: fine della riga di testo a cui
            // appartiene (o dell'ultima riga).
            let line = (0..self.buf.lines.len())
                .rev()
                .find(|&l| self.line_display_start(l) <= row)
                .unwrap_or(0);
            return Pos::new(line, self.buf.lines[line].len());
        }
        let line = row.min(self.buf.lines.len() - 1);
        Pos::new(line, col_at(&self.buf.lines[line], v))
    }

    /// Scorre perché il cursore sia visibile.
    pub fn ensure_visible(&mut self) {
        let g = self.geo;
        if g.line_h <= 0.0 {
            return;
        }
        self.sync_wrap_from_geo();
        let (row, xcol) = self.cursor_cells();
        let top = row as f32 * g.line_h;
        let view_h = (g.text.h - BAR).max(g.line_h);
        if top < self.scroll_y {
            self.scroll_y = top;
        } else if top + g.line_h > self.scroll_y + view_h {
            self.scroll_y = top + g.line_h - view_h;
        }
        if self.wrap {
            self.scroll_x = 0.0;
            return;
        }
        let x = xcol as f32 * g.cw;
        let view_w = (g.text.w - g.gutter - BAR).max(g.cw * 4.0);
        if x < self.scroll_x {
            self.scroll_x = (x - g.cw * 8.0).max(0.0);
        } else if x + g.cw * 2.0 > self.scroll_x + view_w {
            self.scroll_x = x + g.cw * 8.0 - view_w;
        }
    }

    /// Porta la riga `line` (0-based) in vista nel testo, a un terzo dall'alto (click su una
    /// modifica della scheda «Dopo», #207). Con `wrap` usa la prima riga di schermo del blocco.
    pub(super) fn scroll_to_line(&mut self, line: usize) {
        let g = self.geo;
        if g.line_h <= 0.0 || self.buf.lines.is_empty() {
            return;
        }
        self.sync_wrap_from_geo();
        let line = line.min(self.buf.lines.len() - 1);
        let row = if self.wrap { self.line_display_start(line) } else { line };
        let view_h = (g.text.h - BAR).max(g.line_h);
        let target = row as f32 * g.line_h - view_h / 3.0;
        self.scroll_y = target.clamp(0.0, g.max_y.max(0.0));
        if self.wrap {
            self.scroll_x = 0.0;
        }
    }

    /// Rotella sull'area del testo (o dell'anteprima se il punto è lì).
    pub fn wheel(&mut self, x: f32, y: f32, delta: i32, horizontal: bool) {
        if self.mode == Mode::Form {
            if let Some(f) = &mut self.form {
                f.wheel(x, y, delta, horizontal);
            }
            return;
        }
        if self.mode != Mode::Edit && self.geo.preview.contains(x, y) {
            if let Some(p) = &mut self.preview {
                p.wheel(x, y, delta, horizontal);
            }
            return;
        }
        let lines = -(delta as f32) / 120.0 * 3.0;
        if horizontal {
            self.scroll_x = (self.scroll_x + lines * self.geo.cw * 3.0).clamp(0.0, self.geo.max_x);
        } else {
            self.scroll_y = (self.scroll_y + lines * self.geo.line_h).clamp(0.0, self.geo.max_y);
        }
    }

    /// Limiti di scorrimento del testo in `area`: larghezza del margine dei numeri, larghezza
    /// utile del testo, scorrimento massimo orizzontale e verticale. Con `wrap` le righe di
    /// schermo sono quelle della mappa e non c'è scorrimento orizzontale.
    fn scroll_limits(&mut self, area: Rect, cw: f32, lh: f32) -> (f32, f32, f32, f32) {
        let n = self.buf.lines.len();
        let gutter = self.gutter_width(cw);
        let text_w = (area.w - gutter - BAR).max(cw);
        if self.wrap {
            let cols = ((text_w / cw).floor() as usize).max(1);
            self.sync_wrap(cols);
            let rows = self.wrap_map.rows().max(1);
            let content_h = rows as f32 * lh + self.ghost_total_extra as f32 * lh + self.prompt_extra_h;
            let max_y = (content_h - area.h + lh * 3.0).max(0.0);
            return (gutter, text_w, 0.0, max_y);
        }
        let max_y = (n as f32 * lh + self.prompt_extra_h - area.h + lh * 3.0).max(0.0);
        let max_x = (self.longest() as f32 * cw - text_w + cw * 6.0).max(0.0);
        (gutter, text_w, max_x, max_y)
    }

    /// Riporta lo scorrimento nei limiti del testo corrente con le misure dell'ultimo disegno
    /// (dopo un cambio di testo, prima del disegno successivo). Mai disegnato: non fa nulla.
    pub fn clamp_scroll(&mut self) {
        let g = self.geo;
        if g.line_h <= 0.0 {
            return;
        }
        let (_, _, max_x, max_y) = self.scroll_limits(g.text, g.cw, g.line_h);
        self.geo.max_x = max_x;
        self.geo.max_y = max_y;
        self.scroll_x = self.scroll_x.clamp(0.0, max_x);
        self.scroll_y = self.scroll_y.clamp(0.0, max_y);
    }

    /// Il punto è sulla zona di una barra di scorrimento del testo (la stessa di
    /// [`Editor::text_mouse_down`]).
    pub fn on_scrollbar(&self, x: f32, y: f32) -> bool {
        let g = self.geo;
        g.text.contains(x, y)
            && ((x >= g.text.x + g.text.w - 12.0 && g.max_y > 0.0)
                || (y >= g.text.y + g.text.h - 12.0 && g.max_x > 0.0 && x > g.text.x + g.gutter))
    }

    /// Trascinamento del pollice: `v` = barra verticale; `along` = coordinata del mouse meno
    /// lo scarto preso al click.
    pub fn drag_thumb(&mut self, v: bool, along: f32) {
        let g = self.geo;
        if v {
            if let Some(b) = g.vbar {
                self.scroll_y = b.scroll_for(along);
            }
        } else if let Some(b) = g.hbar {
            self.scroll_x = b.scroll_for(along);
        }
    }

    // ---------- tastiera ----------

    fn copy(&self) {
        if self.buf.has_sel() {
            let text = self.buf.selected_text();
            let (start, end) = selection_lines(&self.buf);
            editor_clipboard_set(&text, &self.path, start, end);
        } else {
            // Senza selezione copia la riga intera.
            let line = self.buf.cursor.line;
            editor_clipboard_set(&format!("{}\n", self.buf.lines[line]), &self.path, line + 1, line + 1);
        }
    }

    fn find_step(&mut self, forward: bool) {
        let Some(f) = &mut self.find else { return };
        f.sync();
        if f.preview {
            if let Some(p) = &mut self.preview {
                p.set_query(&f.query, f.searcher.as_ref(), f.generation);
                p.find_step(forward);
            }
            return;
        }
        let Some(s) = &f.searcher else { return };
        let (a, b) = self.buf.sel();
        let from = if forward { b } else { a };
        if let Some((s, e)) = self.buf.find(s, from, forward) {
            self.buf.anchor = s;
            self.buf.cursor = e;
            self.buf.goal = None;
            self.ensure_visible();
        }
    }

    /// Ricerca incrementale mentre si scrive la query.
    fn find_incremental(&mut self) {
        let Some(f) = &mut self.find else { return };
        f.sync();
        if f.preview {
            if let Some(p) = &mut self.preview {
                p.set_query(&f.query, f.searcher.as_ref(), f.generation);
            }
            return;
        }
        let Some(s) = &f.searcher else { return };
        let (a, _) = self.buf.sel();
        if let Some((s, e)) = self.buf.find(s, a, true) {
            self.buf.anchor = s;
            self.buf.cursor = e;
            self.ensure_visible();
        }
    }

    /// `Ctrl+Shift+L`: formatta il documento, o la selezione (`entity::text::format`), con un solo
    /// passo di annulla. Non salva. Senza effetto in sola lettura e fuori dalla modifica.
    pub fn format_doc(&mut self) {
        use crate::entity::i18n::tr;
        use crate::entity::text::format as fmt;
        if self.readonly || !self.editing() || self.is_loading() {
            return;
        }
        let b = &mut self.buf;
        let sel = b.has_sel();
        let last = b.lines.len() - 1;
        let (mut a, z) = if sel { b.sel() } else { (Pos::default(), Pos::new(last, b.lines[last].len())) };
        // Un frammento che parte nel rientro comincia dall'inizio della riga e ne conserva il rientro.
        let line = &b.lines[a.line];
        let lead: String = line.chars().take_while(|c| c.is_whitespace()).collect();
        let prefix_ws = line[..a.col].trim().is_empty();
        if sel && prefix_ws {
            a.col = 0;
        }
        let old = b.text_range(a, z);
        let opts = fmt::Options { tabs: self.unit == "\t" };
        match fmt::format(&old, self.lang, &opts) {
            Ok(new) => {
                let new = if sel { fmt::indent_lines(&new, &lead, prefix_ws) } else { new };
                let msg = if !b.replace_mapped(a, z, &new, sel) {
                    "Già formattato"
                } else if sel {
                    "Selezione formattata"
                } else {
                    "Documento formattato"
                };
                self.note = Some((tr(msg).to_string(), false));
                self.ensure_visible();
            }
            Err(e) => {
                let e = if sel { e.shifted(a.line) } else { e };
                self.note = Some((e.message(), true));
            }
        }
    }

    pub fn open_find(&mut self) {
        // Anteprima con la tastiera (o file non Markdown in sola anteprima, che non esiste):
        // si cerca nel testo impaginato.
        let preview = self.preview_active();
        if self.mode == Mode::Preview && !preview {
            self.mode = Mode::Edit;
        }
        let sel = if preview { self.preview.as_ref().map(Preview::selected_text).unwrap_or_default() } else { self.buf.selected_text() };
        let f = self.find.get_or_insert(Find { query: String::new(), active: true, preview, count: None, searcher: None, error: None, generation: 0, built: None });
        f.active = true;
        if f.preview != preview {
            f.preview = preview;
            f.count = None;
        }
        if !sel.is_empty() && !sel.contains('\n') {
            f.query = sel;
        }
        self.find_incremental_if(preview);
    }

    fn find_incremental_if(&mut self, preview: bool) {
        if preview {
            self.find_incremental();
        } else if let Some(f) = &mut self.find {
            f.sync();
        }
    }

    /// Attiva/disattiva un'opzione della ricerca e la rilancia.
    fn toggle_find(&mut self, bit: u8) {
        toggle_find_opt(bit);
        self.find_incremental();
    }

    /// L'opzione è attiva (per il pulsante nella barra e per il tooltip).
    pub fn find_opt_on(b: Btn) -> bool {
        let o = find_opts();
        match b {
            Btn::FindCase => o.case_sensitive,
            Btn::FindWord => o.whole_word,
            Btn::FindRegex => o.regex,
            _ => false,
        }
    }

    pub fn button(&mut self, b: Btn) {
        if self.is_loading() {
            return;
        }
        match b {
            Btn::Mode(m) => {
                if self.mode == Mode::Form && m != Mode::Form {
                    self.commit_form();
                }
                self.mode = m;
            }
            Btn::FindPrev => self.find_step(false),
            Btn::FindNext => self.find_step(true),
            Btn::FindClose => self.find = None,
            Btn::FindCase => self.toggle_find(1),
            Btn::FindWord => self.toggle_find(2),
            Btn::FindRegex => self.toggle_find(4),
            Btn::Save | Btn::Close => {}
        }
    }

    /// Tasto premuto (codice virtuale) con l'editor attivo.
    pub fn key(&mut self, vk: u16, ctrl: bool, shift: bool, alt: bool) -> KeyOut {
        self.note = None;
        if self.is_loading() {
            if ctrl {
                return match vk {
                    0x57 => KeyOut::Close,
                    0x42 | 0xBC | 0xBB | 0xBD | 0x30 => KeyOut::Pass,
                    _ => KeyOut::Done,
                };
            }
            return if vk == 0x1B { KeyOut::Blur } else { KeyOut::Done };
        }
        // Opzioni della ricerca con la barra in scrittura: Alt+C maiuscole, Alt+W parola, Alt+R regex.
        if alt && !ctrl && self.find.as_ref().is_some_and(|f| f.active) {
            let bit = match vk {
                0x43 => 1,
                0x57 => 2,
                0x52 => 4,
                _ => 0,
            };
            if bit != 0 {
                self.toggle_find(bit);
                return KeyOut::Done;
            }
        }
        // AltGr (= Ctrl+Alt) produce caratteri: [ ] { } @ # sulla tastiera italiana.
        if ctrl && alt {
            return KeyOut::Char;
        }
        if alt {
            return KeyOut::Pass;
        }
        if ctrl {
            match vk {
                0x42 | 0xBC | 0xBB | 0xBD | 0x30 => return KeyOut::Pass, // B , = - 0
                0x53 => return KeyOut::Save,
                0x57 => return KeyOut::Close,
                0x46 => {
                    self.open_find();
                    return KeyOut::Done;
                }
                _ => {}
            }
        }
        if vk == 0x72 {
            // F3 / Shift+F3
            if self.find.is_some() {
                self.find_step(!shift);
            } else {
                self.open_find();
            }
            return KeyOut::Done;
        }
        // Campo di ricerca.
        if let Some(f) = &mut self.find && f.active {
            match vk {
                0x1B => self.find = None,
                0x0D => self.find_step(!shift),
                0x08 => {
                    f.query.pop();
                    self.find_incremental();
                }
                0x56 if ctrl => {
                    if let Some(t) = clipboard_get() {
                        f.query.push_str(t.lines().next().unwrap_or(""));
                        self.find_incremental();
                    }
                }
                0x41 if ctrl => {
                    f.query.clear();
                    self.find_incremental();
                }
                0x09 => f.active = false,
                _ if ctrl => {}
                0x20 | 0x30..=0x5A | 0x60..=0x6F | 0xBA..=0xE2 => return KeyOut::Char,
                _ => {}
            }
            return KeyOut::Done;
        }
        if self.readonly {
            let edits = matches!(vk, 0x08 | 0x2E | 0x0D | 0x09) || (ctrl && matches!(vk, 0x56 | 0x58 | 0x5A | 0x59)) || (shift && vk == 0x2D);
            if edits {
                return KeyOut::Done;
            }
        }
        if ctrl && vk == 0x0D && self.is_http() && self.editing() {
            return KeyOut::Send;
        }
        if ctrl && vk == 0x0D && self.sql.is_some() {
            return KeyOut::RunSql { all: shift };
        }
        if self.preview_active() || self.mode == Mode::Preview {
            let Some(p) = &mut self.preview else {
                return if vk == 0x1B { KeyOut::Blur } else { KeyOut::Done };
            };
            let page = p.view_h * 0.9;
            let dy = match vk {
                // Ctrl+C / Ctrl+Ins: copia la selezione dell'anteprima.
                0x43 | 0x2D if ctrl => {
                    if p.has_sel() {
                        clipboard_set(&p.selected_text());
                    }
                    return KeyOut::Done;
                }
                0x41 if ctrl => {
                    p.select_all();
                    return KeyOut::Done;
                }
                0x21 => -page,
                0x22 => page,
                0x26 => -40.0,
                0x28 => 40.0,
                0x24 => -1e9,
                0x23 => 1e9,
                0x1B => {
                    if self.find.is_some() {
                        self.find = None;
                        return KeyOut::Done;
                    }
                    if p.has_sel() {
                        p.clear_sel();
                        return KeyOut::Done;
                    }
                    return KeyOut::Blur;
                }
                _ => return KeyOut::Done,
            };
            p.scroll_by(dy);
            return KeyOut::Done;
        }
        if self.prompt.is_some() && ((ctrl && !shift && vk == 0x56) || (shift && !ctrl && vk == 0x2D)) {
            if let Some(t) = clipboard_get() {
                self.paste_prompt_text(&t);
            }
            return KeyOut::Done;
        }
        let history = (ctrl && matches!(vk, 0x5A | 0x59)).then(|| self.buf.text());
        self.sync_wrap_from_geo();
        let b = &mut self.buf;
        let cur = b.cursor;
        let page = ((self.geo.text.h - BAR) / self.geo.line_h.max(1.0)).floor().max(1.0) as isize;
        let wrap = self.wrap.then_some(&self.wrap_map);
        let mut moved = true;
        match vk {
            0x25 => {
                let p = if ctrl {
                    b.word_left(cur)
                } else if b.has_sel() && !shift {
                    b.sel().0
                } else {
                    b.left(cur)
                };
                b.goal = None;
                b.move_to(p, shift);
            }
            0x27 => {
                let p = if ctrl {
                    b.word_right(cur)
                } else if b.has_sel() && !shift {
                    b.sel().1
                } else {
                    b.right(cur)
                };
                b.goal = None;
                b.move_to(p, shift);
            }
            0x26 | 0x28 if ctrl => {
                let dy = if vk == 0x26 { -self.geo.line_h } else { self.geo.line_h };
                self.scroll_y = (self.scroll_y + dy).clamp(0.0, self.geo.max_y);
                return KeyOut::Done;
            }
            0x26 => {
                let p = b.vertical(cur, -1, wrap);
                b.move_to(p, shift);
            }
            0x28 => {
                let p = b.vertical(cur, 1, wrap);
                b.move_to(p, shift);
            }
            0x21 | 0x22 => {
                let d = if vk == 0x21 { -page } else { page };
                let p = b.vertical(cur, d, wrap);
                b.move_to(p, shift);
                self.scroll_y = (self.scroll_y + d as f32 * self.geo.line_h).clamp(0.0, self.geo.max_y);
            }
            0x24 => {
                let p = if ctrl { Pos::default() } else { b.home(cur, wrap) };
                b.goal = None;
                b.move_to(p, shift);
            }
            0x23 => {
                let p = if ctrl { Pos::new(b.lines.len() - 1, b.lines.last().map_or(0, String::len)) } else { b.end(cur, wrap) };
                b.goal = None;
                b.move_to(p, shift);
            }
            0x08 => b.backspace(ctrl),
            0x2E => {
                if shift && !b.has_sel() {
                    return KeyOut::Done;
                }
                if shift {
                    let text = b.selected_text();
                    let (start, end) = selection_lines(b);
                    editor_clipboard_set(&text, &self.path, start, end);
                }
                b.delete(ctrl);
            }
            0x0D => b.newline(),
            0x09 => {
                if shift {
                    b.outdent();
                } else {
                    let unit = self.unit.clone();
                    self.buf.indent(&unit);
                }
            }
            0x1B => {
                if self.find.is_some() {
                    self.find = None;
                } else if b.has_sel() {
                    b.anchor = b.cursor;
                } else {
                    return KeyOut::Blur;
                }
                moved = false;
            }
            0x2D if shift => {
                if let Some(t) = clipboard_get() {
                    b.insert(&t, EditKind::Other);
                }
            }
            0x2D if ctrl => {
                self.copy();
                moved = false;
            }
            0x41 if ctrl => {
                b.select_all();
                moved = false;
            }
            0x43 if ctrl => {
                self.copy();
                moved = false;
            }
            0x58 if ctrl => {
                if b.has_sel() {
                    let text = b.selected_text();
                    let (start, end) = selection_lines(b);
                    editor_clipboard_set(&text, &self.path, start, end);
                    b.insert("", EditKind::Other);
                } else {
                    // Taglia la riga intera.
                    let line = cur.line;
                    editor_clipboard_set(&format!("{}\n", b.lines[line]), &self.path, line + 1, line + 1);
                    let (s, e) = if line + 1 < b.lines.len() {
                        (Pos::new(line, 0), Pos::new(line + 1, 0))
                    } else if line > 0 {
                        (Pos::new(line - 1, b.lines[line - 1].len()), Pos::new(line, b.lines[line].len()))
                    } else {
                        (Pos::new(0, 0), Pos::new(0, b.lines[0].len()))
                    };
                    b.edit(s, e, "", EditKind::Other);
                }
            }
            0x56 if ctrl => {
                if let Some(t) = clipboard_get() {
                    b.insert(&t, EditKind::Other);
                }
            }
            0x5A if ctrl && shift => {
                b.redo();
            }
            0x5A if ctrl => {
                b.undo();
            }
            0x59 if ctrl => {
                b.redo();
            }
            _ if ctrl => return KeyOut::Done,
            0x20 | 0x30..=0x5A | 0x60..=0x6F | 0xBA..=0xE2 => return KeyOut::Char,
            _ => return KeyOut::Done,
        }
        if moved {
            self.ensure_visible();
        }
        if let Some(before) = history {
            self.prompt_history_changed(&before);
        }
        KeyOut::Done
    }

    /// Unità UTF-16 da `WM_CHAR`.
    pub fn char_unit(&mut self, unit: u16) {
        if self.is_loading() {
            return;
        }
        let c = match unit {
            0xD800..=0xDBFF => {
                self.high = Some(unit);
                return;
            }
            0xDC00..=0xDFFF => {
                let Some(h) = self.high.take() else { return };
                char::decode_utf16([h, unit]).next().and_then(Result::ok)
            }
            _ => char::from_u32(unit as u32),
        };
        let Some(c) = c else { return };
        if (c as u32) < 0x20 || c == '\u{7f}' {
            return;
        }
        if let Some(f) = self.find.as_mut().filter(|f| f.active) {
            f.query.push(c);
            self.find_incremental();
            return;
        }
        if !self.editing() || self.readonly {
            return;
        }
        self.buf.insert(c.encode_utf8(&mut [0; 4]), EditKind::Type);
        self.ensure_visible();
    }

    // ---------- disegno ----------

    /// Ricalcola gli stati dell'evidenziatore fino alla riga `upto` (esclusa).
    fn ensure_states(&mut self, upto: usize) {
        if self.buf.dirty_from != usize::MAX {
            self.states.truncate(self.buf.dirty_from + 1);
            self.buf.dirty_from = usize::MAX;
        }
        if self.states.is_empty() {
            self.states.push(State::Normal);
        }
        let upto = upto.min(self.buf.lines.len());
        while self.states.len() < upto {
            let i = self.states.len() - 1;
            let line = &self.buf.lines[i];
            let next = if line.len() > MAX_HIGHLIGHT_LINE {
                State::Normal
            } else {
                syntax::highlight(self.lang, line, self.states[i]).1
            };
            self.states.push(next);
        }
    }

    fn longest(&mut self) -> usize {
        if self.max_cols.0 != self.buf.version {
            let m = self.buf.lines.iter().map(|l| if l.is_ascii() && !l.contains('\t') { l.len() } else { vcol(l, l.len()) }).max().unwrap_or(0);
            self.max_cols = (self.buf.version, m);
        }
        self.max_cols.1
    }

    /// Disegna l'editor nel rettangolo `r` (intestazione compresa). `t` è il tema dell'app
    /// (sfondo, testo, bordi) ed `et` il tema dell'editor (palette di sintassi). `zoom` cambia
    /// solo la dimensione del font del testo (`Ctrl+=` col pannello attivo), non il resto.
    #[allow(clippy::too_many_arguments)]
    pub fn draw(&mut self, d: &mut Draw, r: Rect, t: &Theme, et: &Theme, focused: bool, hover: Option<(f32, f32)>, zoom: f32) {
        let (header, find, body, status) = self.areas(r);
        if self.mode == Mode::Split && r.w < SPLIT_MIN_W {
            self.mode = Mode::Edit;
        }
        d.push_clip(r.x, r.y, r.w, r.h);
        d.fill(r.x, r.y, r.w, r.h, hex(t.bg));
        if self.is_initial_loading() {
            self.geo.text = zero();
            self.geo.preview = zero();
            self.geo.find = zero();
            self.geo.vbar = None;
            self.geo.hbar = None;
            self.geo.enc = zero();
            let label = crate::entity::i18n::tr("Caricamento…");
            let lw = d.r.ui_text_width(label);
            d.ui_text(label, body.x + (body.w - lw) / 2.0, body.y + (body.h - 20.0) / 2.0, lw + 4.0, 20.0, hex(crate::entity::style::secondary(t)));
            self.draw_header(d, header, t, hover);
            self.draw_status(d, status, t);
            d.pop_clip();
            return;
        }
        if self.mode == Mode::Form {
            let form = self.form.get_or_insert_with(|| Box::new(ApiForm::new(&self.path, self.root.as_deref()).for_console(self.console)));
            form.draw(d, body, t, et, focused, hover, zoom, &mut self.buf);
            self.geo.text = zero();
            self.geo.preview = zero();
            self.geo.find = zero();
            self.draw_header(d, header, t, hover);
            self.draw_status(d, status, t);
            d.pop_clip();
            return;
        }
        if self.is_prompt_console() {
            let mut pv = self.prompt.take().unwrap_or_else(|| Box::new(PromptView::new()));
            pv.draw(d, body, t, et, self, focused, hover, zoom);
            self.prompt = Some(pv);
            self.draw_header(d, header, t, hover);
            self.draw_status(d, status, t);
            d.pop_clip();
            return;
        }
        let (text, preview) = match self.mode {
            Mode::Edit | Mode::Form => (body, zero()),
            Mode::Preview => (zero(), body),
            Mode::Split => {
                let half = (body.w / 2.0).floor();
                (Rect::new(body.x, body.y, half, body.h), Rect::new(body.x + half + 1.0, body.y, body.w - half - 1.0, body.h))
            }
        };
        if matches!(self.mode, Mode::Preview | Mode::Split) {
            if self.preview_version != self.buf.version {
                let text = self.buf.text();
                match &mut self.preview {
                    Some(p) => p.update(&text),
                    None => {
                        let mut p = Preview::new(&text, self.path.parent().map(std::path::Path::to_path_buf).unwrap_or_default());
                        p.scroll = self.pending_preview_y.take().unwrap_or(0.0);
                        self.preview = Some(p);
                    }
                }
                self.preview_version = self.buf.version;
            }
            self.sync_scroll();
            let searching = self.find.as_ref().is_some_and(|f| f.preview);
            let pfocus = focused && (self.mode == Mode::Preview || self.preview_focus);
            if let Some(p) = &mut self.preview {
                if !searching {
                    p.clear_find();
                }
                p.draw(d, preview, t, et, zoom, pfocus);
                if let Some(a) = self.pending_anchor.take()
                    && p.laid()
                {
                    // Primo disegno dopo l'apertura da un link `file.md#ancora`: scorre e ridisegna.
                    p.scroll_to_anchor(&a);
                    p.draw(d, preview, t, et, zoom, pfocus);
                }
            }
            if self.mode == Mode::Split {
                d.fill(preview.x - 1.0, preview.y, 1.0, preview.h, hex(t.surface));
            }
        }
        self.geo.preview = preview;
        if self.editing() {
            self.draw_text(d, text, t, et, focused, hover, zoom);
        } else {
            self.geo.text = text;
        }
        if let Some(f) = find {
            self.draw_find(d, f, t, hover);
        }
        self.geo.find = find.unwrap_or(zero());
        self.draw_header(d, header, t, hover);
        self.draw_status(d, status, t);
        d.pop_clip();
        // Scorrimenti dopo il disegno (già limitati): il prossimo cambiamento è dell'utente.
        self.synced = match &self.preview {
            Some(p) if self.mode == Mode::Split && p.laid() && self.geo.line_h > 0.0 => Some((self.scroll_y, p.scroll, p.generation())),
            _ => None,
        };
    }

    /// Modalità affiancata: chi è stato scorso dall'ultimo disegno trascina l'altro alla stessa
    /// parte del documento (righe del sorgente ↔ blocchi impaginati). Il confronto con gli
    /// scorrimenti registrati dopo il disegno evita che i due si inseguano.
    fn sync_scroll(&mut self) {
        if self.mode != Mode::Split {
            self.synced = None;
            return;
        }
        let lh = self.geo.line_h;
        let max_y = self.geo.max_y;
        let Some(p) = self.preview.as_mut() else { return };
        if lh <= 0.0 || !p.laid() {
            return;
        }
        let stamp = p.generation();
        match self.synced {
            Some((ts, ps, g)) => {
                let text_moved = (self.scroll_y - ts).abs() > 0.5;
                let preview_moved = (p.scroll - ps).abs() > 0.5;
                if text_moved || (g != stamp && !preview_moved) {
                    p.scroll = p.y_for_line(self.scroll_y / lh);
                } else if preview_moved {
                    self.scroll_y = (p.line_for_y(p.scroll) * lh).clamp(0.0, max_y);
                }
            }
            None => p.scroll = p.y_for_line(self.scroll_y / lh),
        }
    }

    // ---------- anteprima: mouse ----------

    /// Chiede di scorrere l'anteprima all'ancora appena sarà pronta (se non c'è resta in cima).
    pub fn goto_anchor(&mut self, anchor: String) {
        if self.is_markdown() && self.mode == Mode::Edit {
            if self.is_loading() {
                self.mode = Mode::Preview;
            } else {
                self.button(Btn::Mode(Mode::Preview));
            }
        }
        self.pending_anchor = Some(anchor);
    }

    /// Il punto è sull'anteprima?
    pub fn over_preview(&self, x: f32, y: f32) -> bool {
        self.mode != Mode::Edit && self.mode != Mode::Form && self.preview.is_some() && self.geo.preview.contains(x, y)
    }

    /// Puntatore sull'anteprima: `Some(true)` = mano, `Some(false)` = testo.
    pub fn preview_pointer(&self, x: f32, y: f32) -> Option<bool> {
        if !self.over_preview(x, y) {
            return None;
        }
        self.preview.as_ref()?.pointer(x, y)
    }

    /// Pressione sull'anteprima: la tastiera passa all'anteprima, comincia la selezione.
    pub fn preview_mouse_down(&mut self, x: f32, y: f32, shift: bool) {
        self.preview_focus = true;
        if let Some(f) = &mut self.find {
            f.active = false;
        }
        if let Some(p) = &mut self.preview {
            p.mouse_down(x, y, shift);
        }
    }

    pub fn preview_mouse_drag(&mut self, x: f32, y: f32) {
        if let Some(p) = &mut self.preview {
            p.mouse_drag(x, y);
        }
    }

    /// Fine della pressione: un click su un link esterno lo apre nel browser predefinito; file
    /// locali e immagini li apre l'explorer.
    pub fn preview_mouse_up(&mut self) -> Option<Follow> {
        match self.preview.as_mut().and_then(Preview::mouse_up)? {
            Follow::Url(url) => {
                crate::boundary::platform::browser::open_external(&url);
                None
            }
            other => Some(other),
        }
    }

    pub fn preview_double_click(&mut self, x: f32, y: f32) {
        self.preview_focus = true;
        if let Some(p) = &mut self.preview {
            p.double_click(x, y);
        }
    }

    fn draw_header(&self, d: &mut Draw, h: Rect, t: &Theme, hover: Option<(f32, f32)>) {
        // Barra dell'editor: livello `chrome` (src/entity/style.rs).
        let o = crate::entity::style::tones(t);
        d.fill(h.x, h.y, h.w, h.h, hex(o.chrome));
        let buttons = self.buttons(h);
        let text_right = buttons.last().map_or(h.x + h.w, |(_, r, _)| r.x) - 10.0;
        let name = match self.console {
            Some(c) => c.title(),
            None => self.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
        };
        let modified = self.modified();
        let x = h.x + 14.0;
        let tw = d.r.ui_text_width(&name);
        d.ui_text(&name, x, h.y + 9.0, (text_right - x).max(0.0), 18.0, hex(t.fg));
        let mut dx = x + tw + 8.0;
        if self.is_loading() {
            let label = crate::entity::i18n::tr("Caricamento…");
            if dx < text_right {
                d.ui_text(label, dx, h.y + 9.0, text_right - dx, 18.0, hex(t.accent));
            }
        } else {
            if modified && dx + 8.0 < text_right {
                // Pallino "modificato".
                d.fill(dx, h.y + h.h / 2.0 - 3.0, 6.0, 6.0, hex(t.warn));
                dx += 14.0;
            }
            // Console: al posto della cartella il segno che non è un file.
            let dir = match self.console {
                Some(_) => crate::entity::i18n::tr("momentanea · nessun file").to_string(),
                None => self.path.parent().map(|p| p.display().to_string()).unwrap_or_default(),
            };
            if dx < text_right {
                let color = if self.console.is_some() { t.accent } else { t.muted };
                d.ui_text(&dir, dx, h.y + 9.0, text_right - dx, 18.0, hex(color));
            }
        }
        let hovered = |r: &Rect| hover.is_some_and(|(x, y)| r.contains(x, y));
        // Selettore Modifica | Affiancata | Anteprima.
        let modes: Vec<&(Btn, Rect, &str)> = buttons.iter().filter(|(b, _, _)| matches!(b, Btn::Mode(_))).collect();
        if let (Some(first), Some(last)) = (modes.last(), modes.first()) {
            let (x0, x1) = (first.1.x, last.1.x + last.1.w);
            d.fill(x0, first.1.y, x1 - x0, first.1.h, hex(t.bg));
            d.outline(x0, first.1.y, x1 - x0, first.1.h, hex(t.surface), 1.0);
        }
        for (b, r, label) in &buttons {
            if *b == Btn::Close {
                let c = hex(if hovered(r) { t.fg } else { t.muted });
                crate::boundary::ui::widgets::icon_button(d, t, *r, crate::entity::style::glyph::CANCEL, crate::entity::style::glyph::Size::Header, crate::entity::style::glyph::Zone::Chrome, hovered(r), c);
                continue;
            }
            let lw = d.r.ui_text_width(label);
            let (bg, fg) = match b {
                Btn::Mode(m) if *m == self.mode => (Some(hex(t.surface)), hex(t.fg)),
                Btn::Mode(_) => (hovered(r).then(|| hex(t.surface).with_alpha(0.5)), hex(t.muted)),
                Btn::Save if modified => (Some(hex(t.surface)), hex(t.accent)),
                _ => (hovered(r).then(|| hex(t.surface)), hex(if hovered(r) { t.fg } else { t.muted })),
            };
            if let Some(bg) = bg {
                d.fill(r.x + 1.0, r.y + 1.0, r.w - 2.0, r.h - 2.0, bg);
            }
            let ly = r.y + (r.h - 17.0) / 2.0;
            use crate::entity::style::glyph::{self as g, Size};
            let icon = match b {
                Btn::Mode(Mode::Form) => Some(g::MODULE),
                Btn::Mode(Mode::Edit) if self.is_http() => Some(g::SOURCE),
                _ => None,
            };
            if let Some(code) = icon {
                let total = crate::boundary::ui::widgets::BUTTON_ICON + crate::boundary::ui::widgets::BUTTON_ICON_GAP + lw;
                let x0 = r.x + ((r.w - total) / 2.0).max(4.0);
                crate::boundary::ui::widgets::icon(d, code, Rect::new(x0, r.y, crate::boundary::ui::widgets::BUTTON_ICON, r.h), Size::Column, fg);
                d.ui_text(label, x0 + crate::boundary::ui::widgets::BUTTON_ICON + crate::boundary::ui::widgets::BUTTON_ICON_GAP, ly, lw + 4.0, r.h, fg);
            } else {
                let (lx, _) = (r.x + (r.w - lw) / 2.0, ly);
                d.ui_text(label, lx, ly, r.w, r.h, fg);
            }
        }
    }

    fn draw_find(&mut self, d: &mut Draw, f: Rect, t: &Theme, hover: Option<(f32, f32)>) {
        let o = crate::entity::style::tones(t);
        d.fill(f.x, f.y, f.w, f.h, hex(o.chrome));
        let version = self.buf.version;
        let Some(find) = &mut self.find else { return };
        // Nell'anteprima: occorrenza corrente e totale.
        let in_preview = find.preview.then(|| self.preview.as_ref().map_or((0, 0), Preview::find_count));
        if in_preview.is_none() {
            find.sync();
            let fresh = find.count.as_ref().is_some_and(|(v, g, _)| *v == version && *g == find.generation);
            if !fresh {
                let n: usize = find.searcher.as_ref().map_or(0, |s| (0..self.buf.lines.len()).map(|i| self.buf.line_hits(i, s).len()).sum());
                find.count = Some((version, find.generation, n.min(MAX_MATCHES)));
            }
        }
        let count = in_preview.map_or_else(|| find.count.as_ref().map_or(0, |c| c.2), |(_, n)| n);
        let field = Rect::new(f.x + 12.0, f.y + 4.0, (f.w - 312.0).max(60.0), f.h - 8.0);
        crate::boundary::ui::widgets::field_box(d, t, field, crate::boundary::ui::widgets::FieldLook { focused: find.active, ..Default::default() });
        let placeholder = if find.preview { "Cerca nell'anteprima" } else { "Cerca nel file" };
        let shown = if find.query.is_empty() { placeholder } else { find.query.as_str() };
        let color = if find.query.is_empty() { crate::entity::style::secondary(t) } else { t.fg };
        d.ui_text(shown, field.x + 8.0, crate::entity::style::center_y(field.y, field.h, 18.0), field.w - 12.0, field.h, hex(color));
        if find.active {
            let w = if find.query.is_empty() { 0.0 } else { d.r.ui_text_width(&find.query) };
            if crate::boundary::ui::blink::show(true) { d.fill((field.x + 8.0 + w).min(field.x + field.w - 4.0), field.y + 5.0, 1.5, field.h - 10.0, hex(t.fg)); }
        }
        let label = if find.error.is_some() {
            crate::entity::i18n::tr("regex non valida").to_string()
        } else if find.query.is_empty() {
            String::new()
        } else if count == 0 {
            "nessun risultato".into()
        } else if let Some((cur, n)) = in_preview {
            crate::entity::i18n::fill("{} di {}", &[&(cur + 1).to_string(), &n.to_string()])
        } else if count == 1 {
            crate::entity::i18n::tr("1 risultato").into()
        } else {
            crate::entity::i18n::fill("{} risultati", &[&count.to_string()])
        };
        let lc = if find.error.is_some() || (count == 0 && !find.query.is_empty()) { t.err } else { crate::entity::style::secondary(t) };
        d.ui_text(&label, field.x + field.w + 10.0, crate::entity::style::center_y(f.y, f.h, 18.0), 110.0, 18.0, hex(lc));
        use crate::entity::style::glyph::{self as g, Size, Zone};
        for (b, r, label) in self.find_buttons(f) {
            let hov = hover.is_some_and(|(x, y)| r.contains(x, y));
            let on = Self::find_opt_on(b);
            let color = hex(if on || hov { t.fg } else { t.muted });
            if matches!(b, Btn::FindCase | Btn::FindWord | Btn::FindRegex) {
                if on {
                    d.fill_round(r.x, r.y, r.w, r.h, crate::entity::style::RADIUS_CONTROL, hex(t.accent).with_alpha(0.25));
                    d.outline_round(r.x, r.y, r.w, r.h, crate::entity::style::RADIUS_CONTROL, hex(t.accent), 1.0);
                } else if hov {
                    d.fill_round(r.x, r.y, r.w, r.h, crate::entity::style::RADIUS_CONTROL, hex(t.surface));
                }
                let lw = d.r.ui_text_width(label);
                d.ui_text(label, r.x + (r.w - lw) / 2.0, r.y + 2.0, r.w, r.h, color);
                if b == Btn::FindWord {
                    // Sottolineatura a parentesi: la parola è delimitata.
                    let (x0, x1, y) = (r.x + (r.w - lw) / 2.0, r.x + (r.w + lw) / 2.0, r.y + r.h - 5.0);
                    d.fill(x0, y, x1 - x0, 1.0, color);
                    d.fill(x0, y - 2.0, 1.0, 3.0, color);
                    d.fill(x1 - 1.0, y - 2.0, 1.0, 3.0, color);
                }
            } else {
                match b {
                    Btn::FindClose => crate::boundary::ui::widgets::close_glyph(d, t, r, Zone::Chrome, hov),
                    Btn::FindNext => crate::boundary::ui::widgets::icon_button(d, t, r, g::DOWN, Size::Header, Zone::Chrome, hov, color),
                    Btn::FindPrev => crate::boundary::ui::widgets::icon_button(d, t, r, g::UP, Size::Header, Zone::Chrome, hov, color),
                    _ => {}
                }
            }
        }
    }

    fn draw_status(&mut self, d: &mut Draw, s: Rect, t: &Theme) {
        self.geo.enc = zero();
        let o = crate::entity::style::tones(t);
        d.fill(s.x, s.y, s.w, s.h, hex(o.chrome));
        if self.is_loading() {
            let label = crate::entity::i18n::tr("Caricamento…");
            d.ui_text(label, s.x + 12.0, s.y + 3.0, s.w * 0.7, s.h, hex(crate::entity::style::secondary(t)));
            return;
        }
        if self.mode == Mode::Form {
            let left = self.form.as_ref().map(|f| f.status_text()).unwrap_or_default();
            d.ui_text(&left, s.x + 12.0, s.y + 3.0, s.w * 0.7, s.h, hex(crate::entity::style::secondary(t)));
            let right = "Ctrl+Invio";
            let w = d.r.ui_text_width(right);
            d.ui_text(right, s.x + s.w - w - 12.0, s.y + 3.0, w + 4.0, s.h, hex(crate::entity::style::secondary(t)));
            return;
        }
        let c = self.buf.cursor;
        let mut left = crate::entity::i18n::fill("Rg {}, Col {}", &[&(c.line + 1).to_string(), &(vcol(&self.buf.lines[c.line], c.col) + 1).to_string()]);
        if self.buf.has_sel() {
            let (a, b) = self.buf.sel();
            if b.line - a.line > 2000 {
                let n = (b.line - a.line + 1).to_string();
                left.push_str("  ·  ");
                left.push_str(&crate::entity::i18n::fill("{} righe selezionate", &[&n]));
            } else {
                let n = self.buf.selected_text().chars().count();
                left.push_str("  ·  ");
                left.push_str(&crate::entity::i18n::fill("{} selezionati", &[&n.to_string()]));
            }
        }
        if let Some((msg, err)) = &self.note {
            d.ui_text(msg, s.x + 12.0, s.y + 3.0, s.w * 0.6, s.h, hex(if *err { t.terminal.ansi[1] } else { t.accent }));
        } else if self.editing() {
            d.ui_text(&left, s.x + 12.0, s.y + 3.0, s.w / 2.0, s.h, hex(crate::entity::style::secondary(t)));
        }
        let tail = format!(
            "  ·  {}  ·  {}",
            if self.crlf { "CRLF" } else { "LF" },
            if self.unit == "\t" { "Tab" } else { crate::entity::i18n::tr("Spazi: 4") }
        );
        let head = format!("{}  ·  ", self.lang.label());
        let enc = self.encoding.label();
        let (hw, ew, tw) = (d.r.ui_text_width(&head), d.r.ui_text_width(enc), d.r.ui_text_width(&tail));
        let x0 = s.x + s.w - (hw + ew + tw) - 12.0;
        d.ui_text(&head, x0, s.y + 3.0, hw + 4.0, s.h, hex(crate::entity::style::secondary(t)));
        let ex = x0 + hw;
        let menu = self.encoding_menu_enabled();
        d.ui_text(enc, ex, s.y + 3.0, ew + 4.0, s.h, hex(if menu { t.fg } else { crate::entity::style::secondary(t) }));
        if menu {
            self.geo.enc = Rect::new(ex - 3.0, s.y, ew + 6.0, s.h);
        }
        d.ui_text(&tail, ex + ew, s.y + 3.0, tw + 4.0, s.h, hex(crate::entity::style::secondary(t)));
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_text(&mut self, d: &mut Draw, area: Rect, t: &Theme, et: &Theme, focused: bool, hover: Option<(f32, f32)>, zoom: f32) {
        // Metriche del font del testo alla dimensione scalata dallo zoom (solo il testo).
        // `cw` è l'avanzamento naturale esatto del font: arrotondarlo ai pixel farebbe
        // scivolare le lettere dentro i token lunghi, facendole sovrapporre al token dopo.
        let pt = d.r.font_size() * zoom;
        let (adv, ch) = d.r.mono_metrics_pt(pt);
        let px = d.r.dpi / 96.0;
        let cw = adv.max(1.0);
        let lh = ((ch * 1.3) * px).round() / px;
        let n = self.buf.lines.len();
        let (gutter, text_w, max_x, max_y) = self.scroll_limits(area, cw, lh);
        self.scroll_y = self.scroll_y.clamp(0.0, max_y);
        self.scroll_x = self.scroll_x.clamp(0.0, max_x);
        self.geo.text = area;
        self.geo.gutter = gutter;
        self.geo.line_h = lh;
        self.geo.cw = cw;
        self.geo.pt = pt;
        self.geo.ch = ch;
        self.geo.max_x = max_x;
        self.geo.max_y = max_y;
        let total_rows = if self.wrap { self.wrap_map.rows() + self.ghost_total_extra } else { n };
        // Salto chiesto da `reveal_block`: riga del cursore a un terzo dell'altezza, colonna in vista.
        if self.reveal_pending {
            self.reveal_pending = false;
            let (row, xcol) = self.cursor_cells();
            self.scroll_y = (row as f32 * lh - area.h / 3.0).clamp(0.0, max_y);
            if !self.wrap {
                let x = xcol as f32 * cw;
                if x < self.scroll_x || x > self.scroll_x + text_w - cw {
                    self.scroll_x = (x - text_w / 2.0).clamp(0.0, max_x);
                }
            }
        }

        d.push_clip(area.x, area.y, area.w, area.h);
        d.fill(area.x, area.y, area.w, area.h, hex(t.bg));
        let first = (self.scroll_y / lh).floor() as usize;
        let last = (first + (area.h / lh).ceil() as usize + 1).min(total_rows);
        let last_line = if self.wrap {
            if last > 0 {
                match self.display_line_of_row(last - 1) {
                    Some((line, _)) => line + 1,
                    None => n,
                }
            } else {
                0
            }
        } else {
            last
        };
        self.ensure_states(last_line);
        let (sa, sb) = self.buf.sel();
        let has_sel = self.buf.has_sel();
        let cur = self.buf.cursor;
        let x_text = area.x + gutter;
        let tx0 = x_text - self.scroll_x;
        let ty = (lh - ch) / 2.0;
        let vis0 = (self.scroll_x / cw) as usize;
        let vis1 = vis0 + (text_w / cw) as usize + 2;
        let query = self.find.as_ref().filter(|f| !f.preview).and_then(|f| f.searcher.as_ref());
        let mut runs_line = usize::MAX;
        let mut runs: Vec<syntax::Span> = Vec::new();
        let decor = crate::entity::style::tones(t);

        for row in first..last {
            let y = area.y + row as f32 * lh - self.scroll_y;
            let (i, seg_idx) = if self.wrap {
                match self.display_line_of_row(row) {
                    Some(v) => v,
                    None => continue,
                }
            } else {
                (row, 0)
            };
            let line = &self.buf.lines[i];
            let seg = if self.wrap {
                self.wrap_map.segments(i).get(seg_idx).copied().unwrap_or(Segment { start: 0, end: line.len(), cols: 0 })
            } else {
                Segment { start: 0, end: line.len(), cols: 0 }
            };
            let base = if self.wrap { vcol(line, seg.start) } else { 0 };
            // Blocco incollato: fondo appena diverso e riga verticale nel margine.
            let is_pasted = self.pasted_lines.binary_search(&i).is_ok();
            if is_pasted {
                d.fill(area.x, y, area.w, lh, hex(mix(t.bg, t.fg, 0.04)));
                d.fill(x_text - 2.0, y, 2.0, lh, hex(decor.border_strong));
            }
            if i == cur.line && !has_sel {
                d.fill(area.x, y, area.w, lh, hex(t.surface).with_alpha(if focused { 0.55 } else { 0.3 }));
            }
            d.push_clip(x_text, area.y, (area.w - gutter).max(0.0), area.h);
            // Fondi delle note: sopra gli sfondi di riga, sotto ricerca, selezione e testo.
            let first_under = self.underlays.partition_point(|u| u.line < i);
            for u in self.underlays[first_under..].iter().take_while(|u| u.line == i) {
                if let Some((c0, c1)) = u.cells(line, seg, base) {
                    let f = u.fill;
                    let w = (c1.saturating_sub(c0) as f32 * cw).max(2.0);
                    let h = (lh - 2.0 * f.inset_y).max(2.0);
                    d.fill_round(tx0 + c0 as f32 * cw - f.pad_x, y + f.inset_y, w + 2.0 * f.pad_x, h, 3.0, hex(f.color).with_alpha(f.alpha));
                }
            }
            if let Some(q) = query {
                for (h0, h1) in self.buf.line_hits(i, q) {
                    let a = h0.max(seg.start);
                    let b = h1.min(seg.end);
                    if b <= a {
                        continue;
                    }
                    let c0 = vcol(line, a).saturating_sub(base);
                    let c1 = vcol(line, b).saturating_sub(base);
                    d.fill(tx0 + c0 as f32 * cw, y + 1.0, c1.saturating_sub(c0) as f32 * cw, lh - 2.0, hex(t.warn).with_alpha(0.28));
                }
            }
            if has_sel && i >= sa.line && i <= sb.line {
                let sel_start = if i == sa.line { sa.col } else { 0 };
                let sel_end = if i == sb.line { sb.col } else { line.len() };
                let a = sel_start.max(seg.start);
                let b = sel_end.min(seg.end);
                let continues = i < sb.line && seg.end == line.len();
                if b > a || (a == b && continues) {
                    let c0 = vcol(line, a).saturating_sub(base);
                    let mut c1 = vcol(line, b).saturating_sub(base);
                    if continues && b == line.len() {
                        c1 += 1;
                    }
                    if c1 > c0 {
                        d.fill(tx0 + c0 as f32 * cw, y, (c1 - c0) as f32 * cw, lh, hex(t.accent).with_alpha(if focused { 0.3 } else { 0.18 }));
                    }
                }
            }
            // Testo, a pezzi dello stesso colore, solo le colonne visibili.
            if runs_line != i {
                if line.len() > MAX_HIGHLIGHT_LINE {
                    runs = vec![(0, line.len(), syntax::Tok::Text)];
                } else {
                    let (spans, _) = syntax::highlight(self.lang, line, self.states[i]);
                    runs = syntax::runs(line, &spans);
                }
                runs_line = i;
            }
            for piece in line_draw_pieces(line, &runs, seg, base, vis0, vis1) {
                let color = hex(syntax::palette_color(&et.syntax, t.fg, piece.tok));
                let (bold, italic) = syntax::style(piece.tok);
                let w = (piece.text.chars().count() + 2) as f32 * cw * 2.0;
                d.text_pt(&piece.text, tx0 + piece.col as f32 * cw, y + ty, w, ch, color, pt, bold, italic);
            }
            d.pop_clip();
            // Didascalia della provenienza del blocco incollato, sulla sua prima riga.
            if is_pasted && seg_idx == 0
                && let Some((_, caption)) = self.pasted_captions.iter().find(|(line, _)| *line == i)
            {
                // Solo nello spazio libero dopo il testo: non lo copre mai.
                let text_end = tx0 + vcol(line, seg.end).saturating_sub(base) as f32 * cw;
                let room = area.x + area.w - BAR - 2.0 - text_end.max(x_text) - 12.0;
                let fitted = fit_caption(caption, room - 12.0, &|s| d.r.ui_text_width_sized(s, crate::entity::style::FONT_SMALL, false));
                let cw_cap = fitted.as_ref().map_or(0.0, |c| d.r.ui_text_width_sized(c, crate::entity::style::FONT_SMALL, false).ceil() + 12.0);
                let cx = area.x + area.w - BAR - cw_cap - 2.0;
                let cy = y + 2.0;
                let ch_h = (lh - 4.0).max(14.0);
                if let Some(caption) = &fitted {
                    d.fill_round(cx, cy, cw_cap, ch_h, 3.0, hex(mix(t.bg, t.fg, 0.10)));
                    d.push_clip(cx, cy, cw_cap, ch_h);
                    d.ui_text_sized(caption, cx + 6.0, cy, cw_cap - 8.0, ch_h, hex(crate::entity::style::secondary(t)), crate::entity::style::FONT_SMALL, false);
                    d.pop_clip();
                }
            }
            // Margine: simbolo della nota più importante della riga e, se c'è un file
            // collegato (o in un editor normale), il numero di riga. Solo sulla prima riga di
            // schermo della riga di testo.
            if seg_idx == 0 {
                if let Ok(k) = self.gutter_marks.binary_search_by_key(&i, |m| m.line) {
                    let m = self.gutter_marks[k];
                    let size = GlyphSize::Column.dip();
                    let gx = area.x + self.mark_x(cw);
                    d.glyph(m.glyph, gx, y, 20.0, lh, size, hex(m.color));
                }
                if self.show_numbers {
                    let num = (i + 1).to_string();
                    let nx = area.x + gutter - 16.0 - num.len() as f32 * cw;
                    let nc = if i == cur.line { hex(t.fg) } else { hex(t.muted).with_alpha(0.75) };
                    d.text_pt(&num, nx, y + ty, num.len() as f32 * cw + cw, ch, nc, pt, false, false);
                }
            }
        }
        // Testi grigi in linea del «Prima» (segnaposto, domande dei template): fuori dal buffer,
        // così non si selezionano né si copiano; seguono lo scorrimento e vanno a capo (#222).
        self.draw_prompt_ghosts(d, area, t, x_text, tx0, ty, lh, ch, pt, cw, first, last);
        // Cursore.
        let (cur_row, cur_col) = self.cursor_cells();
        if cur_row >= first && cur_row < last {
            let x = tx0 + cur_col as f32 * cw;
            let y = area.y + cur_row as f32 * lh - self.scroll_y;
            if x >= x_text - 1.0 {
                // Con il focus lampeggia (src/boundary/ui/blink.rs); senza resta attenuato e fisso.
                if crate::boundary::ui::blink::show(focused) {
                    let c = if focused { hex(t.terminal.cursor) } else { hex(t.muted).with_alpha(0.6) };
                    d.fill(x - 0.5, y + 2.0, 2.0, lh - 4.0, c);
                }
            }
        }
        // Scrollbar sottili a tema.
        self.geo.vbar = Bar::new(true, Rect::new(area.x + area.w - BAR, area.y, BAR, area.h), area.h, max_y, self.scroll_y);
        self.geo.hbar = Bar::new(false, Rect::new(x_text, area.y + area.h - BAR, text_w, BAR), text_w, max_x, self.scroll_x);
        for b in [self.geo.vbar, self.geo.hbar].into_iter().flatten() {
            b.draw(d, t, hover);
        }
        d.pop_clip();
    }

    /// Testo grigio in linea del «Prima»: frammenti già andati a capo con l'ultimo a capo.
    #[allow(clippy::too_many_arguments)]
    fn draw_prompt_ghosts(
        &self,
        d: &mut Draw,
        area: Rect,
        t: &Theme,
        x_text: f32,
        tx0: f32,
        ty: f32,
        lh: f32,
        ch: f32,
        pt: f32,
        cw: f32,
        first: usize,
        last: usize,
    ) {
        if self.ghost_layouts.is_empty() {
            return;
        }
        let color = crate::entity::style::hint_color(t.fg, t.muted, t.bg);
        let text_w = (area.w - self.geo.gutter - BAR).max(cw);
        d.push_clip(x_text, area.y, (area.w - self.geo.gutter).max(0.0), area.h);
        for (line, layout) in self.ghost_layouts.iter().enumerate() {
            if layout.chunks.is_empty() || line >= self.buf.lines.len() {
                continue;
            }
            let segs = self.wrap_map.segments(line).len().max(1);
            let start = self.line_display_start(line);
            for chunk in &layout.chunks {
                let drow = start + segs - 1 + chunk.extra_row;
                if drow < first || drow >= last {
                    continue;
                }
                let y = area.y + drow as f32 * lh - self.scroll_y;
                let x = tx0 + chunk.col as f32 * cw;
                let w = (text_w - chunk.col as f32 * cw).max(cw) + cw * 2.0;
                d.text_pt(&chunk.text, x, y + ty, w, ch, hex(color), pt, false, false);
            }
        }
        d.pop_clip();
    }

    /// Disegna solo l'area di testo (con la barra di ricerca se aperta) in `r`: corpo e
    /// risposta dentro il Modulo dell'API explorer.
    #[allow(clippy::too_many_arguments)]
    pub fn draw_area(&mut self, d: &mut Draw, r: Rect, t: &Theme, et: &Theme, focused: bool, hover: Option<(f32, f32)>, zoom: f32) {
        let (find, text) = if self.find.is_some() {
            (Some(Rect::new(r.x, r.y, r.w, FIND_H)), Rect::new(r.x, r.y + FIND_H, r.w, (r.h - FIND_H).max(0.0)))
        } else {
            (None, r)
        };
        d.push_clip(r.x, r.y, r.w, r.h);
        self.draw_text(d, text, t, et, focused, hover, zoom);
        if let Some(f) = find {
            self.draw_find(d, f, t, hover);
        }
        self.geo.find = find.unwrap_or(zero());
        d.pop_clip();
    }

    /// Pulsante della barra di ricerca sotto il punto (aree di testo del Modulo).
    pub fn find_button_at(&self, x: f32, y: f32) -> Option<Btn> {
        if self.find.is_none() || !self.geo.find.contains(x, y) {
            return None;
        }
        self.find_buttons(self.geo.find).into_iter().find(|(_, b, _)| b.contains(x, y)).map(|(b, _, _)| b)
    }

    /// Pressione del tasto sinistro sull'area di testo: cursore, selezione con Shift, scrollbar.
    /// `None` se il punto non è sul testo.
    pub fn text_mouse_down(&mut self, x: f32, y: f32, shift: bool) -> Option<TextDrag> {
        if let Some(b) = self.find_button_at(x, y) {
            self.button(b);
            return None;
        }
        if let Some(f) = &mut self.find {
            f.active = self.geo.find.contains(x, y);
            if f.active {
                return None;
            }
        }
        let g = self.geo;
        if !g.text.contains(x, y) {
            return None;
        }
        if x >= g.text.x + g.text.w - 12.0 && g.max_y > 0.0 {
            let t = g.vbar.map_or(zero(), |b| b.thumb());
            let off = if y >= t.y && y <= t.y + t.h { y - t.y } else { t.h / 2.0 };
            self.drag_thumb(true, y - off);
            return Some(TextDrag::Thumb { v: true, off });
        }
        if y >= g.text.y + g.text.h - 12.0 && g.max_x > 0.0 && x > g.text.x + g.gutter {
            let t = g.hbar.map_or(zero(), |b| b.thumb());
            let off = if x >= t.x && x <= t.x + t.w { x - t.x } else { t.w / 2.0 };
            self.drag_thumb(false, x - off);
            return Some(TextDrag::Thumb { v: false, off });
        }
        let p = self.pos_at(x, y);
        self.buf.goal = None;
        self.buf.move_to(p, shift);
        Some(TextDrag::Select)
    }

    /// Mouse trascinato dopo [`Editor::text_mouse_down`].
    pub fn text_mouse_drag(&mut self, drag: TextDrag, x: f32, y: f32) {
        match drag {
            TextDrag::Select => {
                let p = self.pos_at(x, y);
                self.buf.move_to(p, true);
                self.ensure_visible();
            }
            TextDrag::Thumb { v, off } => self.drag_thumb(v, if v { y - off } else { x - off }),
        }
    }

    /// Caret dell'area di testo (anche fuori da `editing`, per le aree del Modulo).
    pub fn text_caret(&self) -> Option<(f32, f32, f32)> {
        let g = &self.geo;
        if g.line_h <= 0.0 || self.readonly || self.is_loading() {
            return None;
        }
        let (row, col) = self.cursor_cells();
        let x = g.text.x + g.gutter - self.scroll_x + col as f32 * g.cw;
        let y = g.text.y + row as f32 * g.line_h - self.scroll_y;
        g.text.contains(x, y).then_some((x, y, g.line_h))
    }

    /// Posizione (DIP, client) del cursore di testo, per la finestra dell'IME.
    pub fn caret_point(&self) -> Option<(f32, f32, f32)> {
        if self.mode == Mode::Form {
            return self.form.as_ref().and_then(|f| f.caret_point());
        }
        if let Some(p) = self.prompt.as_deref().filter(|p| p.microplan.has_focus()) {
            return p.microplan.caret_point();
        }
        if let Some(p) = self.prompt.as_deref().filter(|p| p.library.has_focus()) {
            return p.library.caret_point();
        }
        if !self.editing() || self.geo.line_h <= 0.0 || self.is_loading() {
            return None;
        }
        let g = &self.geo;
        let (row, col) = self.cursor_cells();
        let x = g.text.x + g.gutter - self.scroll_x + col as f32 * g.cw;
        let y = g.text.y + row as f32 * g.line_h - self.scroll_y;
        g.text.contains(x, y).then_some((x, y, g.line_h))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prompt_paste_records_pasted_range() {
        let c = crate::entity::console::Console { kind: crate::entity::console::ConsoleKind::Prompt, n: 1 };
        let mut e = Editor::console(c, std::path::Path::new(r"C:\ws"), "");
        assert!(e.is_prompt_console());
        e.paste_prompt_text("riga uno\nriga due");
        assert_eq!(e.buf.text(), "riga uno\nriga due");
        assert_eq!(e.prompt.as_ref().unwrap().pasted(), &[0..17]);
        e.buf.cursor = Pos::new(0, 0);
        e.buf.anchor = Pos::new(0, 0);
        e.paste_prompt_text("pre ");
        assert_eq!(e.buf.text(), "pre riga uno\nriga due");
        assert_eq!(e.prompt.as_ref().unwrap().pasted(), &[0..21]);
    }

    #[test]
    fn reveal_block_selects_across_lines() {
        let mut e = Editor::scratch("uno\n  fn a() {\n    b();\n  }\nfine", Lang::Rust, false);
        // Blocco dalla riga 1 (dopo l'indentazione) alla fine della riga 3.
        e.reveal_block(1, 2, 3, 3);
        assert_eq!(e.buf.selected_text(), "fn a() {\n    b();\n  }");
        assert_eq!((e.buf.anchor, e.buf.cursor), (Pos::new(1, 2), Pos::new(3, 3)));
        // Fuori dal testo: limitato all'ultima riga.
        e.reveal_block(3, 0, 99, 99);
        assert_eq!(e.buf.selected_text(), "  }\nfine");
        // Su una riga sola: i byte della riga (fine mai prima dell'inizio).
        e.reveal_block(0, 1, 0, 3);
        assert_eq!(e.buf.selected_text(), "no");
        e.reveal_block(0, 2, 0, 1);
        assert!(!e.buf.has_sel());
    }

    #[test]
    fn format_is_one_undo_step_and_keeps_cursor() {
        let mut e = Editor::scratch("{\"a\":[1,2],\"b\":3}", Lang::Json, false);
        e.buf.mark_saved();
        // Cursore davanti alla `b`.
        e.buf.cursor = Pos::new(0, 11);
        e.buf.anchor = e.buf.cursor;
        e.format_doc();
        assert_eq!(e.buf.text(), "{\n  \"a\": [\n    1,\n    2\n  ],\n  \"b\": 3\n}");
        assert!(e.buf.modified());
        assert_eq!(e.note.as_ref().map(|n| n.1), Some(false));
        let c = e.buf.cursor;
        assert_eq!(e.buf.lines[c.line][c.col..].chars().next(), Some('"'), "il cursore resta davanti alle virgolette di b");
        assert!(e.buf.lines[c.line][c.col..].starts_with("\"b\""));
        // Un solo Ctrl+Z riporta tutto com'era, e il documento non risulta più modificato.
        e.key(0x5A, true, false, false);
        assert_eq!(e.buf.text(), "{\"a\":[1,2],\"b\":3}");
        assert!(!e.buf.modified());
        // Già formattato: nessun passo di annullamento, nessuna modifica.
        e.format_doc();
        e.buf.mark_saved();
        e.format_doc();
        assert!(!e.buf.modified());
        assert_eq!(e.note.as_ref().map(|n| n.0.as_str()), Some("Già formattato"));
        e.key(0x5A, true, false, false);
        assert_eq!(e.buf.text(), "{\"a\":[1,2],\"b\":3}", "l'unico passo è il primo formato");
    }

    #[test]
    fn format_selection_only_and_errors_keep_text() {
        let mut e = Editor::scratch("x\n  select a,b from t\ny", Lang::Sql, false);
        e.buf.anchor = Pos::new(1, 2);
        e.buf.cursor = Pos::new(1, 19);
        e.format_doc();
        assert_eq!(e.buf.text(), "x\n  SELECT\n      a,\n      b\n  FROM t\ny");
        assert!(e.buf.has_sel());
        assert_eq!(e.buf.selected_text(), "  SELECT\n      a,\n      b\n  FROM t");
        // Errore: il testo non cambia e il messaggio ha la riga del documento.
        let mut j = Editor::scratch("{\n  \"a\": 1,\n  \"b\" 2\n}", Lang::Json, false);
        j.buf.select_all();
        let before = j.buf.text();
        j.format_doc();
        assert_eq!(j.buf.text(), before);
        assert!(!j.buf.modified());
        let (msg, err) = j.note.clone().unwrap();
        assert!(err && msg.contains("riga 3"), "{msg}");
        // Selezione che parte dalla seconda riga: la riga dell'errore è quella del documento.
        let mut k = Editor::scratch("a\n{\"a\" 1}", Lang::Json, false);
        k.buf.anchor = Pos::new(1, 0);
        k.buf.cursor = Pos::new(1, 7);
        k.format_doc();
        assert!(k.note.clone().unwrap().0.contains("riga 2"));
        // Formato non supportato e sola lettura: niente.
        let mut r = Editor::scratch("fn main(){}", Lang::Rust, false);
        r.format_doc();
        assert!(r.note.clone().unwrap().1);
        let mut ro = Editor::scratch("{\"a\":1}", Lang::Json, true);
        ro.format_doc();
        assert_eq!(ro.buf.text(), "{\"a\":1}");
        assert!(ro.note.is_none());
    }

    #[test]
    fn eol_roundtrip() {
        assert_eq!(normalize_eol("a\rb\r", false), "a\nb\n");
        assert_eq!(normalize_eol("a\r\nb\rc\n", true), "a\r\nb\r\nc\r\n");
    }

    #[test]
    fn prompt_file_opens_in_edit_and_roundtrips() {
        let dir = std::env::temp_dir().join(format!("spritzer-ed-prompt-{}", std::process::id()));
        let sub = dir.join("spazi e à");
        std::fs::create_dir_all(&sub).unwrap();
        let p = sub.join("mio prompt.prompt.md");
        let raw = "\u{feff}# Tìtolo\r\n\r\nTesto con accénti e 😀\r\n";
        std::fs::write(&p, raw.as_bytes()).unwrap();
        let mut e = Editor::open(&p, Encoding::fallback_default()).unwrap();
        assert!(e.is_prompt());
        assert!(e.is_markdown());
        assert_eq!(e.mode, Mode::Edit);
        assert_eq!(e.buf.text(), "# Tìtolo\n\nTesto con accénti e 😀\n");
        e.buf.move_to(Pos::new(3, 0), false);
        e.buf.insert("nuova riga ", EditKind::Type);
        e.save().unwrap();
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "\u{feff}# Tìtolo\r\n\r\nTesto con accénti e 😀\r\nnuova riga ");
        // Un file `.md` normale resta in anteprima.
        let md = sub.join("note.md");
        std::fs::write(&md, "# note\n").unwrap();
        let e = Editor::open(&md, Encoding::fallback_default()).unwrap();
        assert!(!e.is_prompt());
        assert_eq!(e.mode, Mode::Preview);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn load_rejects_binary_and_keeps_bom() {
        let d = Encoding::fallback_default();
        let dir = std::env::temp_dir().join(format!("spritzer-ed-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let bin = dir.join("x.bin");
        std::fs::write(&bin, b"ab\0cd").unwrap();
        assert!(load_text(&bin, d, None).is_err());
        let latin = dir.join("l.txt");
        std::fs::write(&latin, b"caf\xe8").unwrap();
        let (text, _, enc) = load_text(&latin, d, None).unwrap();
        assert_eq!((text.as_str(), enc), ("caf\u{e8}", d));
        let txt = dir.join("t.txt");
        std::fs::write(&txt, b"\xEF\xBB\xBFciao\r\nmondo").unwrap();
        let (text, crlf, enc) = load_text(&txt, d, None).unwrap();
        assert_eq!(text, "ciao\r\nmondo");
        assert!(crlf && enc == Encoding::Utf8Bom);
        write_atomic(&txt, b"nuovo").unwrap();
        assert_eq!(std::fs::read(&txt).unwrap(), b"nuovo");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn save_keeps_bom_and_crlf() {
        let dir = std::env::temp_dir().join(format!("spritzer-ed-save-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("a.rs");
        std::fs::write(&p, b"\xEF\xBB\xBFfn a() {}\r\n").unwrap();
        let mut e = Editor::open(&p, Encoding::fallback_default()).unwrap();
        assert_eq!(e.lang, Lang::Rust);
        e.buf.move_to(Pos::new(1, 0), false);
        e.buf.insert("// x", EditKind::Type);
        assert!(e.modified());
        e.save().unwrap();
        assert!(!e.modified());
        assert_eq!(std::fs::read(&p).unwrap(), b"\xEF\xBB\xBFfn a() {}\r\n// x");
        // Un file Windows-1252 si riapre e si salva nella stessa codifica.
        let l = dir.join("l.txt");
        std::fs::write(&l, b"caf\xe8").unwrap();
        let mut e = Editor::open(&l, Encoding::fallback_default()).unwrap();
        assert_eq!(e.encoding().label(), "Windows-1252");
        assert_eq!(e.buf.text(), "caf\u{e8}");
        e.buf.move_to(Pos::new(0, e.buf.lines[0].len()), false);
        e.buf.insert(" \u{e0}", EditKind::Type);
        e.save().unwrap();
        assert_eq!(std::fs::read(&l).unwrap(), b"caf\xe8 \xe0");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn utf16_roundtrip_and_unmappable() {
        let dir = std::env::temp_dir().join(format!("spritzer-ed-enc-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("u.txt");
        std::fs::write(&p, b"\xFF\xFEa\0\xe8\0").unwrap();
        let mut e = Editor::open(&p, Encoding::fallback_default()).unwrap();
        assert_eq!(e.encoding(), Encoding::Utf16Le);
        assert_eq!(e.buf.text(), "a\u{e8}");
        e.buf.move_to(Pos::new(0, e.buf.lines[0].len()), false);
        e.buf.insert("\u{142}", EditKind::Type);
        e.save().unwrap();
        assert_eq!(std::fs::read(&p).unwrap(), b"\xFF\xFEa\0\xe8\0\x42\x01");
        // In Windows-1252 «ł» non esiste: niente salvataggio, file intatto, codifica di prima.
        e.buf.insert("x", EditKind::Type);
        let err = e.save_with(Encoding::fallback_default()).unwrap_err();
        assert!(err.is_empty());
        assert_eq!(e.encoding(), Encoding::Utf16Le);
        let (msg, is_err) = e.note.clone().unwrap();
        assert!(is_err && msg.contains('\u{142}') && msg.contains("riga 1") && msg.contains("Windows-1252"), "{msg}");
        assert!(e.modified());
        assert_eq!(std::fs::read(&p).unwrap(), b"\xFF\xFEa\0\xe8\0\x42\x01");
        // «Salva con codifica» UTF-8.
        e.save_with(Encoding::Utf8).unwrap();
        assert_eq!(e.encoding(), Encoding::Utf8);
        assert_eq!(std::fs::read(&p).unwrap(), "a\u{e8}\u{142}x".as_bytes());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn reopen_with_other_encoding() {
        let dir = std::env::temp_dir().join(format!("spritzer-ed-reopen-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("r.txt");
        // «é» in UTF-8 letto come Windows-1252 diventa «Ã©».
        std::fs::write(&p, "caf\u{e9}\r\n".as_bytes()).unwrap();
        let mut e = Editor::open(&p, Encoding::fallback_default()).unwrap();
        assert_eq!(e.encoding(), Encoding::Utf8);
        e.buf.insert("zzz", EditKind::Type);
        e.reopen_with(Encoding::fallback_default()).unwrap();
        assert_eq!(e.encoding(), Encoding::fallback_default());
        assert_eq!(e.buf.text(), "caf\u{c3}\u{a9}\n");
        assert!(e.crlf);
        assert!(!e.modified());
        e.reopen_with(Encoding::Utf8).unwrap();
        assert_eq!(e.buf.text(), "caf\u{e9}\n");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn open_with_remembered_encoding() {
        let dir = std::env::temp_dir().join(format!("spritzer-ed-forced-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("f.txt");
        std::fs::write(&p, "caf\u{e9}".as_bytes()).unwrap();
        let w = Encoding::fallback_default();
        let e = Editor::open_as(&p, Encoding::Utf8, Some(w)).unwrap();
        assert_eq!((e.encoding(), e.buf.text()), (w, "caf\u{c3}\u{a9}".to_string()));
        let e = Editor::open_as(&p, w, None).unwrap();
        assert_eq!(e.encoding(), Encoding::Utf8);
        std::fs::write(&p, b"a\0b").unwrap();
        assert!(Editor::open_as(&p, w, Some(w)).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn typing_keys_and_chars() {
        let dir = std::env::temp_dir().join(format!("spritzer-ed-keys-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("k.txt");
        std::fs::write(&p, "\tuno").unwrap();
        let mut e = Editor::open(&p, Encoding::fallback_default()).unwrap();
        assert_eq!(e.unit, "\t");
        assert_eq!(e.key(0x41, false, false, false), KeyOut::Char);
        assert_eq!(e.key(0x42, true, false, false), KeyOut::Pass, "Ctrl+B resta al prefix");
        assert_eq!(e.key(0x53, true, false, false), KeyOut::Save);
        assert_eq!(e.key(0xDB, true, false, true), KeyOut::Char, "AltGr");
        e.key(0x23, false, false, false); // Fine
        e.char_unit('!' as u16);
        for u in "😀".encode_utf16() {
            e.char_unit(u);
        }
        assert_eq!(e.buf.text(), "\tuno!😀");
        e.key(0x5A, true, false, false); // Ctrl+Z
        assert_eq!(e.buf.text(), "\tuno");
        e.open_find();
        for c in "UN".chars() {
            e.char_unit(c as u16);
        }
        assert_eq!(e.buf.selected_text(), "un");
        assert_eq!(e.key(0x1B, false, false, false), KeyOut::Done);
        assert!(e.find.is_none());
        assert_eq!(e.key(0x1B, false, false, false), KeyOut::Done, "toglie la selezione");
        assert_eq!(e.key(0x1B, false, false, false), KeyOut::Blur);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Editor con a capo automatico e geometria fissa (senza disegnare): `cols` colonne di testo.
    fn wrapped_editor(text: &str, cols: usize) -> Editor {
        let mut e = Editor::scratch(text, Lang::Plain, false);
        e.enable_wrap();
        e.geo.text = Rect::new(0.0, 0.0, 20.0 + BAR + cols as f32 * 10.0, 400.0);
        e.geo.gutter = 20.0;
        e.geo.line_h = 20.0;
        e.geo.cw = 10.0;
        e.geo.pt = 10.0;
        e.geo.ch = 10.0;
        e.sync_wrap_from_geo();
        e
    }

    #[test]
    fn wrap_is_only_for_prompt_editors() {
        let plain = Editor::scratch("abcdef", Lang::Plain, false);
        assert!(!plain.wraps());
        let c = crate::entity::console::Console { kind: crate::entity::console::ConsoleKind::Prompt, n: 1 };
        let e = Editor::console(c, std::path::Path::new(r"C:\ws"), "");
        assert!(e.wraps());
    }

    #[test]
    fn wrapped_click_char_and_selection_follow_screen_rows() {
        // 6 colonne: "abcdefghij" diventa "abcdef" + "ghij"; "xyz" resta sulla terza riga.
        let mut e = wrapped_editor("abcdefghij\nxyz", 6);
        assert_eq!(e.pos_at(30.0, 25.0), Pos::new(0, 7));
        assert_eq!(e.char_at(30.0, 25.0), Some((0, 7)));
        assert_eq!(e.char_at(10.0, 25.0), None, "sui numeri di riga non c'è carattere");
        // Click sulla seconda riga di schermo e trascinamento sulla riga dopo.
        let drag = e.text_mouse_down(30.0, 25.0, false).expect("selezione");
        assert_eq!(e.buf.cursor, Pos::new(0, 7));
        e.text_mouse_drag(drag, 40.0, 45.0);
        assert_eq!(e.buf.cursor, Pos::new(1, 2));
        assert_eq!(e.buf.selected_text(), "hij\nxy");
        // Selezione dentro la stessa riga andata a capo.
        let drag = e.text_mouse_down(60.0, 5.0, false).expect("selezione");
        e.text_mouse_drag(drag, 40.0, 25.0);
        assert_eq!(e.buf.selected_text(), "efgh");
        // Il testo del buffer non contiene mai gli a capo aggiunti.
        assert_eq!(e.buf.text(), "abcdefghij\nxyz");
    }

    #[test]
    fn wrapped_vertical_home_and_end_follow_screen_rows() {
        let mut e = wrapped_editor("abcdefghij\nxyz", 4);
        e.buf.move_to(Pos::new(0, 1), false);
        assert_eq!(e.key(0x28, false, false, false), KeyOut::Done);
        assert_eq!(e.buf.cursor, Pos::new(0, 5));
        e.key(0x28, false, false, false);
        assert_eq!(e.buf.cursor, Pos::new(0, 9));
        e.key(0x28, false, false, false);
        assert_eq!(e.buf.cursor, Pos::new(1, 1));
        e.key(0x26, false, false, false);
        assert_eq!(e.buf.cursor, Pos::new(0, 9), "la colonna ricordata resta");
        // Fine e Inizio del segmento corrente.
        e.buf.move_to(Pos::new(0, 5), false);
        e.key(0x23, false, false, false);
        assert_eq!(e.buf.cursor, Pos::new(0, 8));
        e.buf.move_to(Pos::new(0, 6), false);
        e.key(0x24, false, false, false);
        assert_eq!(e.buf.cursor, Pos::new(0, 4));
        // Una riga più corta riceve la colonna ricordata limitata alla sua larghezza.
        let mut e = wrapped_editor("abcdefghij\nab", 4);
        e.buf.move_to(Pos::new(0, 3), false);
        e.key(0x28, false, false, false);
        assert_eq!(e.buf.cursor, Pos::new(0, 7));
        e.key(0x28, false, false, false);
        assert_eq!(e.buf.cursor, Pos::new(0, 10));
        e.key(0x28, false, false, false);
        assert_eq!(e.buf.cursor, Pos::new(1, 2));
        e.key(0x26, false, false, false);
        e.key(0x26, false, false, false);
        assert_eq!(e.buf.cursor, Pos::new(0, 7));
    }

    #[test]
    fn wrapped_scroll_limits_caret_and_ensure_visible() {
        let mut e = wrapped_editor("abcdefghij\nxyz", 4);
        let area = Rect::new(0.0, 0.0, 110.0, 60.0);
        let (gutter, _, max_x, max_y) = e.scroll_limits(area, 10.0, 20.0);
        assert_eq!(gutter, 60.0);
        assert_eq!(max_x, 0.0, "niente scorrimento orizzontale");
        assert_eq!(max_y, 80.0, "quattro righe di schermo in un'area di 60");
        e.geo.text = area;
        e.geo.gutter = gutter;
        e.geo.max_x = max_x;
        e.geo.max_y = max_y;
        e.buf.move_to(Pos::new(1, 0), false);
        e.ensure_visible();
        assert_eq!(e.scroll_y, 30.0);
        assert_eq!(e.scroll_x, 0.0);
        let (x, y, h) = e.text_caret().expect("cursore visibile");
        assert_eq!((x, h), (60.0, 20.0));
        assert_eq!(y, 3.0 * 20.0 - 30.0);
        // Senza a capo automatico i limiti sono quelli di sempre: riga di testo e scorrimento
        // orizzontale per una riga lunga.
        let mut plain = Editor::scratch("abcdefghij", Lang::Plain, false);
        let (_, _, max_x, max_y) = plain.scroll_limits(Rect::new(0.0, 0.0, 90.0, 60.0), 10.0, 20.0);
        assert!(max_x > 0.0);
        assert_eq!(max_y, 20.0);
    }

    /// Gli editor normali tengono numeri e niente decorazioni; il «Prima» riceve i simboli del
    /// margine, i numeri solo con il file collegato e i blocchi incollati (#205).
    #[test]
    fn underlay_cells_follow_wrapped_segments_and_tabs() {
        let fill = FillStyle { color: 0, alpha: 1.0, pad_x: 0.0, inset_y: 1.0 };
        let u = Underlay { line: 0, start: 2, end: 6, fill };
        let line = "abcdefgh";
        let first = Segment { start: 0, end: 4, cols: 4 };
        let second = Segment { start: 4, end: 8, cols: 4 };
        assert_eq!(u.cells(line, first, 0), Some((2, 4)));
        assert_eq!(u.cells(line, second, 4), Some((0, 2)));
        assert_eq!(u.cells(line, Segment { start: 6, end: 8, cols: 2 }, 6), None);
        // Il tab conta per le sue colonne.
        let tabbed = Underlay { start: 1, end: 2, ..u };
        let seg = Segment { start: 0, end: 3, cols: 0 };
        assert_eq!(tabbed.cells("\tab", seg, 0), Some((TAB, TAB + 1)));
    }

    #[test]
    fn underlays_are_grouped_by_line_keeping_their_order() {
        let mut e = Editor::scratch("uno\ndue", crate::entity::text::syntax::Lang::Plain, false);
        let u = |line, color| Underlay { line, start: 0, end: 3, fill: FillStyle { color, alpha: 1.0, pad_x: 0.0, inset_y: 0.0 } };
        e.set_underlays(vec![u(1, 1), u(0, 2), u(1, 3)]);
        assert_eq!(e.underlays.iter().map(|u| (u.line, u.fill.color)).collect::<Vec<_>>(), vec![(0, 2), (1, 1), (1, 3)]);
    }

    /// Dopo aver unito due righe incollate da testo Windows (CRLF), il `\r` in fondo alla prima
    /// riga finisce in mezzo alla riga unita: nel disegno non deve diventare un a capo di
    /// DirectWrite che, con il clipping a una riga di altezza, farebbe sparire il resto del testo.
    #[test]
    fn joined_lines_keep_whole_line_visible() {
        let mut b = Buffer::new("");
        b.insert("Get-Thing -Filter uno\r\ne -Secondo due", EditKind::Other);
        assert_eq!(b.lines, ["Get-Thing -Filter uno\r", "e -Secondo due"]);
        b.cursor = Pos::new(1, 0);
        b.anchor = Pos::new(1, 0);
        b.backspace(false);
        let line = &b.lines[0];
        assert_eq!(line, "Get-Thing -Filter uno\re -Secondo due");
        let seg = Segment { start: 0, end: line.len(), cols: 0 };
        for lang in [Lang::Plain, Lang::PowerShell] {
            let (spans, _) = syntax::highlight(lang, line, State::Normal);
            let runs = syntax::runs(line, &spans);
            let pieces = line_draw_pieces(line, &runs, seg, 0, 0, 200);
            assert!(!pieces.is_empty(), "{lang:?}");
            assert!(pieces.iter().all(|p| !p.text.chars().any(breaks_layout)), "{lang:?}: {pieces:?}");
            let rebuilt: String = pieces.iter().map(|p| p.text.as_str()).collect();
            let expected: String = line.chars().map(|c| if breaks_layout(c) { ' ' } else { c }).collect();
            assert_eq!(rebuilt, expected, "{lang:?}");
            assert!(rebuilt.ends_with("e -Secondo due"), "{lang:?}: {rebuilt}");
        }
        // Stessa cosa con i separatori di riga Unicode.
        let unicode = "prima\u{2028}seconda";
        let seg = Segment { start: 0, end: unicode.len(), cols: 0 };
        let pieces = line_draw_pieces(unicode, &syntax::runs(unicode, &[]), seg, 0, 0, 200);
        assert_eq!(pieces.iter().map(|p| p.text.as_str()).collect::<String>(), "prima seconda");
    }

    /// Riga unita lunga oltre il limite dei pezzi (240 byte) e scorrimento orizzontale: i pezzi
    /// restano sulle colonne giuste e coprono tutta la parte visibile, senza buchi.
    #[test]
    fn joined_long_line_pieces_cover_visible_columns_after_join() {
        let first = "Get-LongCommand -Param ".repeat(8) + "\r";
        let second = "-Altro valore ".repeat(10);
        let mut b = Buffer::new("");
        b.insert(&format!("{first}\n{second}"), EditKind::Other);
        b.cursor = Pos::new(1, 0);
        b.anchor = Pos::new(1, 0);
        b.backspace(false);
        let line = &b.lines[0];
        assert_eq!(line, &format!("{first}{second}"));
        assert!(line.len() > 240);
        let (spans, _) = syntax::highlight(Lang::PowerShell, line, State::Normal);
        let runs = syntax::runs(line, &spans);
        let seg = Segment { start: 0, end: line.len(), cols: 0 };
        let pieces = line_draw_pieces(line, &runs, seg, 0, 0, 400);
        assert!(pieces.len() > 1, "la riga lunga è divisa in più pezzi");
        let mut col = 0usize;
        for p in &pieces {
            assert_eq!(p.col, col, "pezzo fuori colonna: {p:?}");
            assert!(!p.text.chars().any(breaks_layout));
            col += p.text.chars().map(char_cols).sum::<usize>();
        }
        let rebuilt: String = pieces.iter().map(|p| p.text.as_str()).collect();
        let expected: String = line.chars().map(|c| if breaks_layout(c) { ' ' } else { c }).collect();
        assert_eq!(rebuilt, expected);
        // Finestra visibile a metà riga: i pezzi cominciano dalla colonna visibile e non
        // contengono nulla di quanto sta fuori a sinistra o a destra.
        let (vis0, vis1) = (60usize, 120usize);
        let visible = line_draw_pieces(line, &runs, seg, 0, vis0, vis1);
        assert!(!visible.is_empty());
        for p in &visible {
            assert!(p.col + p.text.chars().map(char_cols).sum::<usize>() > vis0, "pezzo prima della finestra: {p:?}");
            assert!(p.col <= vis1 + 1, "pezzo dopo la finestra: {p:?}");
        }
        let visible_text: String = visible.iter().map(|p| p.text.as_str()).collect();
        assert!(visible_text.contains("Param"), "{visible_text}");
    }

    #[test]
    fn prompt_decor_sets_margin_pasted_and_numbers() {
        let mut e = Editor::scratch("uno\ndue", Lang::Plain, false);
        assert!(e.shows_line_numbers());
        assert!(e.margin_marks().is_empty());
        assert!(e.pasted_decor().0.is_empty());
        let marks = vec![
            MarginMark { line: 1, glyph: '\u{E82F}', color: 0x112233 },
            MarginMark { line: 0, glyph: '\u{E7BA}', color: 0x445566 },
        ];
        e.set_prompt_decor(marks, false, vec![1, 1], vec![(1, "Incollato da “pwsh”".into())]);
        assert!(!e.shows_line_numbers());
        assert_eq!(e.margin_marks().iter().map(|m| m.line).collect::<Vec<_>>(), vec![0, 1]);
        assert_eq!(e.pasted_decor().0, &[1]);
        assert_eq!(e.pasted_decor().1.len(), 1);
        // Con un file collegato i numeri tornano.
        e.set_prompt_decor(Vec::new(), true, Vec::new(), Vec::new());
        assert!(e.shows_line_numbers());
        assert!(e.margin_marks().is_empty());
        // Un editor normale non cambia: numeri accesi, nessun segno né blocco.
        let normal = Editor::scratch("ciao", Lang::Plain, false);
        assert!(normal.shows_line_numbers());
        assert!(normal.margin_marks().is_empty());
        assert!(normal.pasted_decor().1.is_empty());
    }
}

#[cfg(test)]
mod provenance_tests {
    use super::*;

    #[test]
    fn selection_lines_cover_selected_rows() {
        let mut b = Buffer::new("uno\ndue\ntre\nquattro\n");
        b.anchor = Pos::new(1, 0);
        b.cursor = Pos::new(3, 2);
        assert_eq!(selection_lines(&b), (2, 4));
        b.cursor = Pos::new(2, 0);
        assert_eq!(selection_lines(&b), (2, 2));
        b.anchor = Pos::new(0, 1);
        b.cursor = Pos::new(1, 3);
        assert_eq!(selection_lines(&b), (1, 2));
    }
}

#[cfg(test)]
mod load_tests {
    use super::*;
    use crate::entity::text::buffer::Kind as EditKind;

    fn temp(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("spritzer-ed-load-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn loading_editor_ignores_edits_and_applies_deferred_view_and_reveal() {
        let dir = temp("placeholder");
        let p = dir.join("a.rs");
        std::fs::write(&p, "uno\ndue\ntre").unwrap();
        let mut e = Editor::loading(&p, Encoding::fallback_default(), 7);
        assert!(e.is_loading() && e.is_initial_loading() && !e.is_reopen_loading());
        assert_eq!(e.load_id(), Some(7));
        assert!(!e.modified());
        assert_eq!(e.key(0x53, true, false, false), KeyOut::Done, "Ctrl+S ignorato durante il caricamento");
        assert_eq!(e.key(0x57, true, false, false), KeyOut::Close);
        e.char_unit('x' as u16);
        e.format_doc();
        assert_eq!(e.buf.text(), "", "niente modifiche al segnaposto");
        let view = ViewState { scroll_y: 40.0, scroll_x: 12.0, preview_y: 0.0, cursor: (2, 1), anchor: (2, 1), page: 0 };
        e.set_view_state(&view);
        e.reveal_block(1, 0, 1, 2);
        assert_eq!(e.view_state().cursor, (2, 1));
        let bytes = std::fs::read(&p).unwrap();
        let loaded = LoadedText::load(&bytes, Encoding::fallback_default(), None).unwrap();
        e.complete_load(loaded, None);
        assert!(!e.is_loading());
        assert_eq!(e.load_id(), None);
        assert_eq!(e.buf.text(), "uno\ndue\ntre");
        assert_eq!(e.buf.cursor, Pos::new(1, 2));
        assert_eq!(e.buf.anchor, Pos::new(1, 0));
        assert_eq!(e.buf.selected_text(), "du");
        assert_eq!((e.scroll_y, e.scroll_x), (40.0, 12.0));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn reopen_loading_keeps_content_until_result_or_error() {
        let dir = temp("reopen");
        let p = dir.join("r.txt");
        std::fs::write(&p, "uno\n").unwrap();
        let mut e = Editor::open(&p, Encoding::fallback_default()).unwrap();
        e.buf.insert("x", EditKind::Type);
        e.buf.cursor = Pos::new(0, 1);
        e.buf.anchor = Pos::new(0, 1);
        assert!(e.modified());
        assert!(e.start_reopen(9));
        assert!(e.is_reopen_loading());
        assert!(!e.modified(), "mentre si riapre la tab non chiede di salvare");
        assert!(!e.start_reopen(10), "un solo caricamento per tab");
        e.cancel_load();
        assert!(!e.is_loading());
        assert!(e.modified(), "l'errore lascia intatte le modifiche");
        assert_eq!(e.buf.text(), "xuno\n");
        // Riapertura riuscita: il caret resta dov'era e la codifica cambia.
        assert!(e.start_reopen(11));
        let bytes = b"caf\xe8";
        let loaded = LoadedText::load_as(bytes, Encoding::fallback_default());
        e.complete_load(loaded, None);
        assert!(!e.is_loading());
        assert_eq!(e.encoding(), Encoding::fallback_default());
        assert_eq!(e.buf.text(), "caf\u{e8}");
        assert_eq!(e.buf.cursor, Pos::new(0, 1));
        assert!(!e.modified());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn save_with_auto_reports_detected_encoding() {
        let dir = temp("auto");
        let p = dir.join("a.txt");
        std::fs::write(&p, "caf\u{e9}".as_bytes()).unwrap();
        let mut e = Editor::open(&p, Encoding::fallback_default()).unwrap();
        assert!(e.save_with_auto(Encoding::Utf8, Encoding::fallback_default()).unwrap() == Some(Encoding::Utf8));
        assert_eq!(std::fs::read(&p).unwrap(), "caf\u{e9}".as_bytes());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn opens_file_beyond_five_mb_without_limit() {
        let dir = temp("big");
        let p = dir.join("grande.txt");
        let payload = "z".repeat(5 * 1024 * 1024 + 64);
        std::fs::write(&p, format!("{payload}\nfine")).unwrap();
        let e = Editor::open(&p, Encoding::fallback_default()).unwrap();
        assert_eq!(e.buf.lines.len(), 2);
        assert_eq!(e.buf.lines[0].len(), payload.len());
        assert_eq!(e.max_cols.1, payload.len());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn captions_never_need_more_than_the_free_room() {
        let measure = |s: &str| s.chars().count() as f32 * 6.0;
        let full = r"Codice da C:\lavoro\acme shop\prompts\ordini.md:1-3";
        assert_eq!(fit_caption(full, 900.0, &measure).as_deref(), Some(full));
        assert_eq!(fit_caption(full, 200.0, &measure).as_deref(), Some(r"Codice da …\ordini.md:1-3"));
        for room in 0..320 {
            if let Some(c) = fit_caption(full, room as f32, &measure) {
                assert!(measure(&c) <= room as f32, "{room}: {c}");
            }
        }
        assert_eq!(fit_caption(full, 40.0, &measure), None);
        assert_eq!(fit_caption("log raggruppato −87%", 90.0, &measure).as_deref(), Some("log raggruppat…"));
    }
}
