//! Stato VT di un pane: un `Terminal` libghostty-vt alimentato dall'output della ConPTY,
//! e una cache di righe già pronte per il disegno (span di stile uniforme).
//!
//! I tipi libghostty-vt sono `!Send`: tutti i pane vivono sul thread UI.

use libghostty_vt::error::Error as VtError;
use libghostty_vt::render::{CellIterator, CursorVisualStyle, Dirty, RowIterator};
use libghostty_vt::screen::{CellSemanticContent, CellWide, GridRef, TrackedGridRef};
use super::copy::{self, Motion};
use super::osc::{OscScanner, PromptMarker, Report};
use super::wrap::{self, SelectionEnds};
use libghostty_vt::fmt::Format;
use libghostty_vt::selection::gesture::{Autoscroll, AutoscrollTickEvent, DragEvent, Gesture, Geometry, PressEvent, ReleaseEvent};
use libghostty_vt::selection::{FormatOptions, Selection};
use libghostty_vt::terminal::{Point, PointCoordinate, PointSpace};
use std::time::Duration;
use libghostty_vt::style::{RgbColor, Underline};
use libghostty_vt::terminal::{ColorScheme, SizeReportSize};
use libghostty_vt::{RenderState, Terminal, TerminalOptions};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

pub const FLAG_BOLD: u8 = 1;
pub const FLAG_ITALIC: u8 = 2;
pub const FLAG_UNDERLINE: u8 = 4;
pub const FLAG_STRIKE: u8 = 8;
pub const FLAG_FAINT: u8 = 16;

/// Sequenza di celle contigue con lo stesso stile.
#[derive(Clone, Debug, PartialEq)]
pub struct Span {
    pub col: u16,
    /// Larghezza in celle (2 per caratteri larghi).
    pub cols: u16,
    pub text: String,
    pub fg: RgbColor,
    /// `None` = sfondo predefinito del terminale (non serve disegnarlo).
    pub bg: Option<RgbColor>,
    pub flags: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CursorShape {
    Block,
    BlockHollow,
    Bar,
    Underline,
}

/// Tipo di link: URL (o hyperlink OSC 8) oppure percorso di file nel testo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkKind {
    Url,
    /// Percorso di file, con riga e colonna se il testo aveva il suffisso `:riga[:colonna]`.
    Path { line: Option<u32>, col: Option<u32> },
}

/// Link trovato in una riga del viewport (URL nel testo, hyperlink OSC 8 o percorso).
#[derive(Clone, Debug, PartialEq)]
pub struct LinkHit {
    pub row: u16,
    /// Prima e ultima cella del link (estremi inclusi).
    pub start: u16,
    pub end: u16,
    /// L'URL, oppure il testo del percorso (senza virgolette né `:riga:colonna`).
    pub url: String,
    pub kind: LinkKind,
}

/// Comando eseguito in un pane, con le righe del suo output e il codice di uscita (OSC 133).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PaneCommand {
    pub command: String,
    pub output: Vec<String>,
    /// Codice di uscita dalla marcatura D; `None` senza marcature o senza codice.
    pub exit_code: Option<i32>,
}

/// Il comando più recente che contiene il testo `selection` nel suo output (o la cui riga e il
/// cui output stanno nella selezione). Spazi e a capo non contano: la selezione riunisce le righe
/// andate a capo da sole.
pub fn command_of_selection<'a>(commands: &'a [PaneCommand], selection: &str) -> Option<&'a PaneCommand> {
    let squeeze = |s: &str| s.chars().filter(|c| !c.is_whitespace()).collect::<String>();
    let selection = squeeze(selection);
    if selection.is_empty() {
        return None;
    }
    commands.iter().rev().find(|c| {
        let output = squeeze(&c.output.concat());
        !output.is_empty() && (output.contains(&selection) || (selection.contains(&output) && selection.contains(&squeeze(&c.command))))
    })
}

/// Oltre questo numero di comandi registrati si scartano i più vecchi.
const MAX_COMMANDS: usize = 500;

/// Testo di una riga del terminale diviso per tipo di cella (OSC 133).
#[derive(Default)]
struct RowSem {
    input: String,
    output: String,
    prompt: bool,
    /// La riga continua sulla successiva solo per la larghezza del pane (soft wrap).
    wrapped: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CursorInfo {
    pub x: u16,
    pub y: u16,
    pub shape: CursorShape,
    pub color: Option<RgbColor>,
    pub wide: bool,
}

pub struct VtPane {
    term: Terminal<'static, 'static>,
    render: RenderState<'static>,
    rows_it: RowIterator<'static>,
    cells_it: CellIterator<'static>,
    replies: Rc<RefCell<Vec<u8>>>,
    title_changed: Rc<Cell<bool>>,
    /// Griglia e dimensione della cella in pixel, per le risposte a `CSI 14/16/18 t`.
    size_report: Rc<Cell<SizeReportSize>>,
    /// Tema scuro, per la risposta a `CSI ? 996 n`.
    dark: Rc<Cell<bool>>,
    osc: OscScanner,
    /// Righe pronte per il disegno, aggiornate solo dove sporche.
    pub lines: Vec<Vec<Span>>,
    pub cursor: Option<CursorInfo>,
    pub fg: RgbColor,
    pub bg: RgbColor,
    /// Colore predefinito del cursore del tema del terminale (ripiego per il cursore).
    pub cursor_color: RgbColor,
    pub title: String,
    cols: u16,
    rows: u16,
    /// Coda di `\x1b[?9001` spezzata a cavallo di due chunk.
    pending_tail: Vec<u8>,
    scratch: String,
    force_full: bool,
    /// Selezione col mouse: macchina a stati di libghostty (click, doppio, triplo, trascinamento).
    gesture: Gesture<'static>,
    press_ev: PressEvent<'static>,
    drag_ev: DragEvent<'static>,
    release_ev: ReleaseEvent<'static>,
    tick_ev: AutoscrollTickEvent<'static>,
    /// C'è (probabilmente) una selezione installata nel terminale: evita di azzerarla a
    /// ogni tasto. Il terminale può toglierla da solo (es. cambio di schermo).
    selected: bool,
    /// Estremi tracciati della selezione attiva: servono ad allineare le righe piene di input
    /// mandate a capo per larghezza senza marcatura di wrap (PSReadLine e simili).
    sel_span: Option<wrap::SelSpan>,
    /// Per ogni riga del viewport, colonne selezionate (estremi inclusi).
    pub sel_rows: Vec<Option<(u16, u16)>>,
    /// Colore di evidenziazione della selezione (dal tema).
    pub sel_color: RgbColor,
    /// Copy mode (Ctrl+B [): cursore da tastiera e inizio della selezione.
    copy: Option<CopyState>,
    /// Cursore del copy mode nel viewport, se visibile.
    pub copy_cursor: Option<(u16, u16)>,
    /// Comandi terminati con OSC 133, dal più vecchio.
    commands: Vec<PaneCommand>,
    /// È arrivata la marcatura C e il comando non è ancora terminato (D).
    command_running: bool,
    /// L'ultimo comando annunciato con la marcatura C è terminato (D): la shell è di nuovo al prompt.
    command_ended: bool,
    /// Il pane ha ricevuto almeno una marcatura OSC 133: niente ripiego sulla riga del prompt.
    saw_osc133: bool,
}

/// Stato del copy mode. I riferimenti sono "tracciati": seguono il contenuto quando
/// lo scrollback scorre o viene potato.
struct CopyState {
    cursor: TrackedGridRef,
    anchor: Option<TrackedGridRef>,
    /// Schermo (normale/alternativo) all'ingresso: se cambia, si esce.
    alt: bool,
}

/// Esito di un `feed`.
#[derive(Default, Debug)]
pub struct FeedResult {
    /// Risposte del terminale (DA, DSR, colori, dimensioni...) da scrivere nell'input del pane.
    pub replies: Vec<u8>,
    pub title_changed: bool,
    /// Cartella corrente (OSC 7 / 9;9) e stato agente (OSC 7501) trovati nell'output.
    pub reports: Vec<Report>,
    /// Comandi terminati in questo `feed` (OSC 133 D dopo C), da pubblicare all'app (#163).
    pub finished_commands: Vec<PaneCommand>,
}

impl VtPane {
    pub fn new(cols: u16, rows: u16, scrollback: usize) -> libghostty_vt::error::Result<Self> {
        let cols = cols.max(1);
        let rows = rows.max(1);
        let mut term = Terminal::new(TerminalOptions { cols, rows, max_scrollback: scrollback })?;
        let replies: Rc<RefCell<Vec<u8>>> = Rc::default();
        let title_changed: Rc<Cell<bool>> = Rc::default();
        let size_report = Rc::new(Cell::new(SizeReportSize { rows, columns: cols, cell_width: 8, cell_height: 16 }));
        let dark = Rc::new(Cell::new(true));
        {
            let r = replies.clone();
            term.on_pty_write(move |_, data: &[u8]| r.borrow_mut().extend_from_slice(data))?;
            let t = title_changed.clone();
            term.on_title_changed(move |_| t.set(true))?;
            term.on_xtversion(|_| Some(concat!("spritzer ", env!("CARGO_PKG_VERSION"))))?;
            let s = size_report.clone();
            term.on_size(move |_| Some(s.get()))?;
            let d = dark.clone();
            term.on_color_scheme(move |_| Some(if d.get() { ColorScheme::Dark } else { ColorScheme::Light }))?;
        }
        Ok(Self {
            term,
            render: RenderState::new()?,
            rows_it: RowIterator::new()?,
            cells_it: CellIterator::new()?,
            replies,
            title_changed,
            size_report,
            dark,
            osc: OscScanner::default(),
            lines: vec![Vec::new(); rows as usize],
            cursor: None,
            fg: RgbColor { r: 0xdd, g: 0xdd, b: 0xdd },
            bg: RgbColor { r: 0x1e, g: 0x1e, b: 0x2e },
            cursor_color: RgbColor { r: 0xf5, g: 0xe0, b: 0xdc },
            title: String::new(),
            cols,
            rows,
            pending_tail: Vec::new(),
            scratch: String::new(),
            force_full: false,
            gesture: Gesture::new()?,
            press_ev: PressEvent::new()?,
            drag_ev: DragEvent::new()?,
            release_ev: ReleaseEvent::new()?,
            tick_ev: AutoscrollTickEvent::new()?,
            selected: false,
            sel_span: None,
            sel_rows: vec![None; rows as usize],
            sel_color: RgbColor { r: 0x45, g: 0x47, b: 0x5a },
            copy: None,
            copy_cursor: None,
            commands: Vec::new(),
            command_running: false,
            command_ended: false,
            saw_osc133: false,
        })
    }

    pub fn size(&self) -> (u16, u16) {
        (self.cols, self.rows)
    }

    pub fn set_default_colors(&mut self, fg: RgbColor, bg: RgbColor) {
        let _ = self.term.set_default_fg_color(Some(fg));
        let _ = self.term.set_default_bg_color(Some(bg));
    }

    /// Applica i colori del tema del terminale: sfondo, testo, cursore, selezione e i 16
    /// colori ANSI (gli altri 240 restano standard). Aggiorna subito anche i campi letti dal
    /// disegno (`fg`, `bg`, `cursor_color`, `sel_color`), così il tema nuovo vale anche prima
    /// del prossimo `refresh`.
    pub fn apply_theme(&mut self, fg: RgbColor, bg: RgbColor, cursor: RgbColor, selection: RgbColor, ansi: &[RgbColor; 16]) {
        self.fg = fg;
        self.bg = bg;
        self.cursor_color = cursor;
        self.set_selection_color(selection);
        self.set_default_colors(fg, bg);
        self.dark.set((fg.r as u32 * 299 + fg.g as u32 * 587 + fg.b as u32 * 114) > (bg.r as u32 * 299 + bg.g as u32 * 587 + bg.b as u32 * 114));
        let _ = self.term.set_default_cursor_color(Some(cursor));
        if let Ok(mut palette) = self.term.default_color_palette() {
            palette.0[..16].copy_from_slice(ansi);
            let _ = self.term.set_default_color_palette(Some(palette));
        }
        // Forza il ridisegno completo con i nuovi colori.
        self.lines.iter_mut().for_each(Vec::clear);
        self.force_full = true;
    }

    /// Palette ANSI (i primi 16 colori) attualmente applicata al terminale.
    #[cfg(test)]
    pub fn ansi_palette(&self) -> Option<[RgbColor; 16]> {
        let palette = self.term.default_color_palette().ok()?;
        Some(std::array::from_fn(|i| palette.0[i]))
    }

    /// Alimenta il terminale con byte dello stream (output del programma).
    pub fn feed(&mut self, data: &[u8]) -> FeedResult {
        let mut reports = Vec::new();
        self.osc.feed(data, &mut reports);
        let mut finished_commands = Vec::new();
        let mut buf = std::mem::take(&mut self.pending_tail);
        buf.extend_from_slice(data);
        let keep = strip_win32_input_mode(&mut buf);
        let split = buf.len() - keep;
        self.term.vt_write(&buf[..split]);
        self.pending_tail = buf[split..].to_vec();
        for r in &reports {
            if let Report::PromptMarker(m) = r {
                self.saw_osc133 = true;
                match m {
                    PromptMarker::CommandExecuted => {
                        self.command_running = true;
                        self.command_ended = false;
                    }
                    PromptMarker::CommandFinished(code) => {
                        if self.command_running
                            && let Some((command, output)) = self.last_semantic_command()
                        {
                            let cmd = PaneCommand { command, output, exit_code: *code };
                            self.commands.push(cmd.clone());
                            finished_commands.push(cmd);
                            if self.commands.len() > MAX_COMMANDS {
                                self.commands.remove(0);
                            }
                        }
                        self.command_ended |= self.command_running;
                        self.command_running = false;
                    }
                    PromptMarker::PromptStart | PromptMarker::CommandStart => {}
                }
            }
        }

        let res = FeedResult {
            replies: std::mem::take(&mut *self.replies.borrow_mut()),
            title_changed: self.title_changed.replace(false),
            reports,
            finished_commands,
        };
        if res.title_changed {
            self.title = self.term.title().unwrap_or_default().to_string();
        }
        res
    }

    pub fn resize(&mut self, cols: u16, rows: u16, cell_w: u32, cell_h: u32) -> FeedResult {
        let cols = cols.max(1);
        let rows = rows.max(1);
        self.size_report.set(SizeReportSize { rows, columns: cols, cell_width: cell_w, cell_height: cell_h });
        if (cols, rows) != (self.cols, self.rows) {
            let _ = self.term.resize(cols, rows, cell_w, cell_h);
            self.cols = cols;
            self.rows = rows;
            self.lines.resize(rows as usize, Vec::new());
            self.sel_rows.resize(rows as usize, None);
        }
        FeedResult { replies: std::mem::take(&mut *self.replies.borrow_mut()), ..Default::default() }
    }

    /// Scorre lo scrollback. Lo spostamento del viewport non marca le righe come sporche
    /// nel render state, quindi forziamo un ridisegno completo.
    pub fn scroll(&mut self, delta_rows: isize) {
        self.term.scroll_viewport(libghostty_vt::terminal::ScrollViewport::Delta(delta_rows));
        self.force_full = true;
    }

    pub fn scroll_to_bottom(&mut self) {
        if self.is_scrolled() {
            self.term.scroll_viewport(libghostty_vt::terminal::ScrollViewport::Bottom);
            self.force_full = true;
        }
    }

    /// True se il viewport non è in fondo (si sta guardando lo scrollback).
    pub fn is_scrolled(&self) -> bool {
        self.term.scrollbar().is_ok_and(|s| s.offset + s.len < s.total)
    }

    pub fn is_alt_screen(&self) -> bool {
        matches!(self.term.active_screen(), Ok(libghostty_vt::screen::Screen::Alternate))
    }

    pub fn mode(&self, m: libghostty_vt::terminal::Mode) -> bool {
        self.term.mode(m).unwrap_or(false)
    }

    pub fn terminal(&self) -> &Terminal<'static, 'static> {
        &self.term
    }

    /// Testo delle ultime `n` righe dell'area attiva (non del viewport: vale anche se si sta
    /// guardando lo scrollback o se il pane non è visibile), spazi finali tolti. Una chiamata
    /// FFI per cella: da usare con parsimonia (vedi `term::prompt`).
    pub fn bottom_text(&self, n: u16) -> Vec<String> {
        use libghostty_vt::terminal::{Point, PointCoordinate};
        let n = n.min(self.rows);
        let mut out = Vec::with_capacity(n as usize);
        for y in self.rows - n..self.rows {
            let mut line = String::with_capacity(self.cols as usize);
            for x in 0..self.cols {
                let cell = self.term.grid_ref(Point::Active(PointCoordinate { x, y: y as u32 })).and_then(|g| g.cell());
                let Ok(cell) = cell else { break };
                if matches!(cell.wide(), Ok(CellWide::SpacerTail | CellWide::SpacerHead)) {
                    continue;
                }
                line.push(cell.codepoint().ok().and_then(char::from_u32).filter(|c| *c != '\0').unwrap_or(' '));
            }
            line.truncate(line.trim_end().len());
            out.push(line);
        }
        out
    }

    /// La shell del pane ha terminato l'ultimo comando (OSC 133: C e poi D). Falso senza la
    /// marcatura C: alcune shell mandano solo le altre.
    pub fn command_ended(&self) -> bool {
        self.command_ended
    }

    /// Elenco dei comandi eseguiti nel pane, dal più vecchio. Con le marcature OSC 133
    /// comprende testo, righe di output e codice di uscita; senza marcature (integrazione spenta
    /// o shell non riconosciuta) ricava i comandi dalle righe del prompt `PS …>`, senza codice.
    pub fn commands(&self) -> Vec<PaneCommand> {
        if self.saw_osc133 {
            self.commands.clone()
        } else {
            self.fallback_commands()
        }
    }

    /// Ultimo comando con OSC 133: cerca l'ultima riga con celle di input (marcate B..C) e
    /// l'output nelle righe successive (celle Output, fermandosi al prompt nuovo). Si parte dal
    /// fondo dello schermo, così le righe lette sono solo quelle dell'ultimo comando e non tutto
    /// lo scrollback. Si ragiona per righe logiche: quelle andate a capo solo per la larghezza
    /// del pane valgono come una sola, nel comando come nell'output.
    fn last_semantic_command(&self) -> Option<(String, Vec<String>)> {
        let total = self.term.total_rows().unwrap_or(self.rows as usize) as u32;
        let mut first = total;
        let (row, after) = loop {
            if first == 0 {
                return None;
            }
            first = self.logical_start(first - 1);
            let (row, next) = self.logical_row(first, total);
            if !row.input.trim().is_empty() {
                break (row, next);
            }
        };
        // Si risale fino alla riga del prompt, compresa: fra due comandi senza output non c'è
        // nessuna riga senza input a separarli.
        let mut prompted = row.prompt;
        let mut lines = vec![row.input];
        while !prompted && first > 0 {
            let start = self.logical_start(first - 1);
            let (row, _) = self.logical_row(start, total);
            if row.input.trim().is_empty() {
                break;
            }
            prompted = row.prompt;
            lines.insert(0, row.input);
            first = start;
        }
        strip_repainted_prompt(&mut lines);
        let command = lines.iter().map(|l| l.trim()).filter(|s| !s.is_empty()).collect::<Vec<_>>().join("\n");
        if command.is_empty() {
            return None;
        }
        let mut output = Vec::new();
        let mut y = after;
        while y < total {
            let (row, next) = self.logical_row(y, total);
            // Il prompt della riga dopo (già arrivato nello stesso blocco della D) chiude l'output.
            if row.prompt && (!row.input.trim().is_empty() || row.output.trim().is_empty()) {
                break;
            }
            if !row.input.trim().is_empty() {
                break;
            }
            output.push(row.output.trim_end().to_string());
            y = next;
        }
        while output.last().is_some_and(|l| l.is_empty()) {
            output.pop();
        }
        Some((command, output))
    }

    /// Prima riga fisica della riga logica che contiene la riga `y` dello schermo.
    fn logical_start(&self, mut y: u32) -> u32 {
        while y > 0 && self.row_continues(y - 1) {
            y -= 1;
        }
        y
    }

    /// La riga logica che comincia in `y` e la prima riga fisica dopo di essa. Le righe andate a
    /// capo per la larghezza si uniscono così come sono: gli spazi al bordo sono del testo.
    fn logical_row(&self, mut y: u32, total: u32) -> (RowSem, u32) {
        let mut row = self.semantic_row(y);
        y += 1;
        while row.wrapped && y < total {
            let next = self.semantic_row(y);
            row.input.push_str(&next.input);
            row.output.push_str(&next.output);
            row.prompt |= next.prompt;
            row.wrapped = next.wrapped;
            y += 1;
        }
        (row, y)
    }

    /// La riga `y` dello schermo continua sulla successiva (soft wrap).
    fn row_wrapped(&self, y: u32) -> bool {
        wrap::row_wrapped(&self.term, y)
    }

    #[cfg(test)]
    fn row_fake_wrapped(&self, y: u32) -> bool {
        wrap::row_fake_wrapped(&self.term, self.cols, y)
    }

    /// La riga `y` continua sulla successiva: soft wrap dell'emulatore oppure riga piena di
    /// input continuata dalla successiva senza marcatura di wrap.
    fn row_continues(&self, y: u32) -> bool {
        self.row_wrapped(y) || wrap::row_fake_wrapped(&self.term, self.cols, y)
    }

    /// Testo di una riga dello schermo diviso per tipo di cella (OSC 133).
    fn semantic_row(&self, y: u32) -> RowSem {
        let mut row = RowSem { wrapped: self.row_continues(y), ..Default::default() };
        for x in 0..self.cols {
            let Ok(gref) = self.term.grid_ref(Point::Screen(PointCoordinate { x, y })) else { break };
            let Ok(cell) = gref.cell() else { break };
            if matches!(cell.wide(), Ok(CellWide::SpacerTail | CellWide::SpacerHead)) {
                continue;
            }
            let c = cell.codepoint().ok().and_then(char::from_u32).filter(|c| *c != '\0').unwrap_or(' ');
            match cell.semantic_content().unwrap_or(CellSemanticContent::Output) {
                CellSemanticContent::Input => row.input.push(c),
                CellSemanticContent::Prompt => row.prompt = true,
                CellSemanticContent::Output => row.output.push(c),
            }
        }
        row
    }

    /// Ripiego senza marcature: comandi dalla riga del prompt PowerShell (`PS C:\…> comando`) e
    /// output nelle righe fino al prompt successivo, senza codice di uscita.
    fn fallback_commands(&self) -> Vec<PaneCommand> {
        let mut out = Vec::new();
        let mut current: Option<PaneCommand> = None;
        let flush = |c: Option<PaneCommand>, out: &mut Vec<PaneCommand>| {
            if let Some(mut c) = c {
                while c.output.last().is_some_and(|l| l.is_empty()) {
                    c.output.pop();
                }
                if !c.command.is_empty() {
                    out.push(c);
                }
            }
        };
        for line in self.logical_screen_rows() {
            if let Some(cmd) = ps_prompt_command(&line) {
                flush(current.take(), &mut out);
                if !cmd.is_empty() {
                    current = Some(PaneCommand { command: cmd.to_string(), output: Vec::new(), exit_code: None });
                }
            } else if let Some(c) = current.as_mut() {
                c.output.push(line);
            }
        }
        flush(current, &mut out);
        out
    }

    /// Aggiorna `lines`/`cursor` dalle righe sporche. Restituisce le righe ridisegnate
    /// (vuoto se niente è cambiato).
    pub fn refresh(&mut self) -> Vec<u16> {
        let mut changed = Vec::new();
        let Ok(snap) = self.render.update(&self.term) else { return changed };
        let forced = std::mem::take(&mut self.force_full);
        let dirty = if forced { Dirty::Full } else { snap.dirty().unwrap_or(Dirty::Full) };
        // Cursore e cursore del copy mode si leggono a ogni frame, anche a schermo "pulito":
        // ConPTY sposta il cursore senza riscrivere celle (es. spazio a fine riga, frecce) e
        // libghostty non segna lo stato come sporco per un semplice movimento.
        self.cursor = None;
        if snap.cursor_visible().unwrap_or(false) && let Ok(Some(v)) = snap.cursor_viewport() {
            let shape = match snap.cursor_visual_style() {
                Ok(CursorVisualStyle::Bar) => CursorShape::Bar,
                Ok(CursorVisualStyle::Underline) => CursorShape::Underline,
                Ok(CursorVisualStyle::BlockHollow) => CursorShape::BlockHollow,
                _ => CursorShape::Block,
            };
            let color = snap.cursor_color().ok().flatten();
            self.cursor = Some(CursorInfo { x: v.x, y: v.y, shape, color, wide: v.at_wide_tail });
        }

        // Cursore del copy mode, in coordinate del viewport.
        self.copy_cursor = self.copy.as_ref().and_then(|c| c.cursor.point(PointSpace::Viewport).ok().flatten()).map(|p| (p.x, p.y as u16));

        if dirty == Dirty::Clean {
            return changed;
        }
        if let Ok(c) = snap.colors() {
            self.fg = c.foreground;
            self.bg = c.background;
        }
        let (fg_def, bg_def) = (self.fg, self.bg);

        let full = dirty == Dirty::Full;
        let Ok(mut rows) = self.rows_it.update(&snap) else { return changed };
        let mut y: u16 = 0;
        while let Some(row) = rows.next() {
            // Selezione: per tutte le righe, anche quelle non sporche (può cambiare da sola).
            if let Some(s) = self.sel_rows.get_mut(y as usize) {
                *s = row.selection().ok().flatten().map(|r| (r.start_x, r.end_x));
            }
            if full || row.dirty().unwrap_or(true) {
                let mut spans = Vec::new();
                if let Ok(mut cells) = self.cells_it.update(row) {
                    let mut x: u16 = 0;
                    let mut builder = SpanBuilder::default();
                    while let Some(cell) = cells.next() {
                        let col = x;
                        x += 1;
                        let wide = cell.raw_cell().and_then(|c| c.wide()).unwrap_or(CellWide::Narrow);
                        if matches!(wide, CellWide::SpacerTail | CellWide::SpacerHead) {
                            continue;
                        }
                        self.scratch.clear();
                        let _ = cell.graphemes_utf8(&mut self.scratch);
                        let style = if cell.has_styling().unwrap_or(false) { cell.style().ok() } else { None };
                        let mut fg = cell.fg_color().ok().flatten().unwrap_or(fg_def);
                        let mut bg = cell.bg_color().ok().flatten();
                        let mut flags = 0u8;
                        let mut invisible = false;
                        if let Some(s) = style {
                            if s.inverse {
                                let old_bg = bg.unwrap_or(bg_def);
                                bg = Some(fg);
                                fg = old_bg;
                            }
                            if s.bold {
                                flags |= FLAG_BOLD;
                            }
                            if s.italic {
                                flags |= FLAG_ITALIC;
                            }
                            if s.faint {
                                flags |= FLAG_FAINT;
                            }
                            if s.strikethrough {
                                flags |= FLAG_STRIKE;
                            }
                            if s.underline != Underline::None {
                                flags |= FLAG_UNDERLINE;
                            }
                            invisible = s.invisible;
                        }
                        if bg == Some(bg_def) {
                            bg = None;
                        }
                        let text: &str = if self.scratch.is_empty() || invisible { " " } else { &self.scratch };
                        let width = if wide == CellWide::Wide { 2 } else { 1 };
                        builder.push(&mut spans, col, width, text, fg, bg, flags);
                    }
                    builder.finish(&mut spans);
                }
                if let Some(line) = self.lines.get_mut(y as usize) {
                    *line = spans;
                }
                let _ = row.set_dirty(false);
                changed.push(y);
            }
            y += 1;
        }
        let _ = snap.set_dirty(Dirty::Clean);
        changed
    }
}

/// Link cliccabili: hyperlink OSC 8 esposti da libghostty e URL trovati nel testo.
impl VtPane {
    /// Link sotto la cella del viewport `(x, y)`: prima l'hyperlink OSC 8 (se la cella ne
    /// ha uno), altrimenti un URL riconosciuto nella riga. `None` se non c'è niente.
    pub fn link_at(&self, cell: (u16, u16)) -> Option<LinkHit> {
        let (x, y) = cell;
        if let Some(uri) = self.hyperlink_uri_at(x, y) {
            let (start, end) = self.hyperlink_range(x, y, &uri);
            return Some(LinkHit { row: y, start, end, url: uri, kind: LinkKind::Url });
        }
        let row = self.viewport_row(y);
        let text: String = row.iter().map(|(c, _, _)| *c).collect();
        let chars: Vec<char> = text.chars().collect();
        let ci = row.iter().position(|&(_, col, w)| x >= col && x < col + w)?;
        let (cs, ce, kind) = match url_span_at(&chars, ci) {
            Some((s, e)) => (s, e, LinkKind::Url),
            None => {
                let p = path_span_at(&chars, ci)?;
                (p.start, p.end, LinkKind::Path { line: p.line, col: p.col })
            }
        };
        let start = row[cs].1;
        let end = row[ce - 1].1 + row[ce - 1].2 - 1;
        let url: String = chars[cs..ce].iter().collect();
        Some(LinkHit { row: y, start, end, url, kind })
    }

    /// URI dell'hyperlink OSC 8 della cella `(x, y)`, se presente.
    fn hyperlink_uri_at(&self, x: u16, y: u16) -> Option<String> {
        let gref = self.term.grid_ref(Point::Viewport(PointCoordinate { x, y: y as u32 })).ok()?;
        read_hyperlink(&gref)
    }

    /// Estende l'hyperlink dalla cella `(x, y)` a tutte le celle contigue con la stessa URI.
    fn hyperlink_range(&self, x: u16, y: u16, uri: &str) -> (u16, u16) {
        let mut start = x;
        let mut end = x;
        while start > 0 && self.hyperlink_uri_at(start - 1, y).as_deref() == Some(uri) {
            start -= 1;
        }
        while end < self.cols.saturating_sub(1) && self.hyperlink_uri_at(end + 1, y).as_deref() == Some(uri) {
            end += 1;
        }
        (start, end)
    }

    /// Contenuto della riga del viewport `y` come `(carattere, colonna, larghezza)`.
    fn viewport_row(&self, y: u16) -> Vec<(char, u16, u16)> {
        let mut out = Vec::new();
        let mut col: u16 = 0;
        for x in 0..self.cols {
            let Ok(gref) = self.term.grid_ref(Point::Viewport(PointCoordinate { x, y: y as u32 })) else { break };
            let Ok(cell) = gref.cell() else { break };
            let width = match cell.wide() {
                Ok(CellWide::Wide) => 2,
                Ok(CellWide::SpacerTail | CellWide::SpacerHead) => continue,
                _ => 1,
            };
            let c = cell.codepoint().ok().and_then(char::from_u32).filter(|c| *c != '\0').unwrap_or(' ');
            out.push((c, col, width));
            col += width;
        }
        out
    }
}

/// URI di un hyperlink da un `GridRef` (ritenta con un buffer più grande se serve).
fn read_hyperlink(gref: &GridRef) -> Option<String> {
    let mut buf = [0u8; 1024];
    match gref.hyperlink_uri(&mut buf) {
        Ok(n) if n > 0 => Some(String::from_utf8_lossy(&buf[..n]).into_owned()),
        Err(VtError::OutOfSpace { required }) => {
            let mut big = vec![0u8; required];
            let n = gref.hyperlink_uri(&mut big).ok()?;
            (n > 0).then(|| String::from_utf8_lossy(&big[..n]).into_owned())
        }
        _ => None,
    }
}

/// Caratteri ammessi in uno schema URL (`http`, `https`, ...).
fn is_url_scheme_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.')
}

/// Fine di un URL che inizia a `i`: avanza finché non incontra spazi o delimitatori, poi
/// toglie la punteggiatura finale (`.`, `,`, parentesi di chiusura...).
fn url_end(chars: &[char], i: usize) -> usize {
    let n = chars.len();
    let mut end = i;
    while end < n && !chars[end].is_whitespace() && !matches!(chars[end], '<' | '>' | '"' | '\'' | '`') {
        end += 1;
    }
    while end > i {
        let c = chars[end - 1];
        if matches!(c, '.' | ',' | ';' | ':' | '!' | '?' | ')' | ']' | '}') {
            end -= 1;
        } else {
            break;
        }
    }
    end
}

/// Intervallo `(inizio, fine)` in caratteri dell'URL che copre il carattere `i`, se c'è.
/// Riconosce `scheme://`, `www.` e `mailto:`.
fn url_span_at(chars: &[char], i: usize) -> Option<(usize, usize)> {
    let n = chars.len();
    if i >= n {
        return None;
    }
    let mut p = 0;
    while p < n {
        if p + 2 < n && chars[p] == ':' && chars[p + 1] == '/' && chars[p + 2] == '/' {
            let mut start = p;
            while start > 0 && is_url_scheme_char(chars[start - 1]) {
                start -= 1;
            }
            if start < p && (start..p).any(|k| chars[k].is_ascii_alphabetic()) {
                let end = url_end(chars, p + 3);
                if i >= start && i < end {
                    return Some((start, end));
                }
                p = end.max(p + 1);
                continue;
            }
        }
        if p + 3 < n && chars[p] == 'w' && chars[p + 1] == 'w' && chars[p + 2] == 'w' && chars[p + 3] == '.' {
            let end = url_end(chars, p + 4);
            if i >= p && i < end {
                return Some((p, end));
            }
            p = end.max(p + 1);
            continue;
        }
        if p + 6 < n
            && chars[p] == 'm'
            && chars[p + 1] == 'a'
            && chars[p + 2] == 'i'
            && chars[p + 3] == 'l'
            && chars[p + 4] == 't'
            && chars[p + 5] == 'o'
            && chars[p + 6] == ':'
        {
            let end = url_end(chars, p + 7);
            if i >= p && i < end {
                return Some((p, end));
            }
            p = end.max(p + 1);
            continue;
        }
        p += 1;
    }
    None
}

/// Percorso di file riconosciuto in una riga: `start..end` (in caratteri) è il percorso, senza
/// virgolette né suffisso `:riga:colonna`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PathSpan {
    start: usize,
    end: usize,
    line: Option<u32>,
    col: Option<u32>,
}

fn is_path_sep(c: char) -> bool {
    c == '/' || c == '\\'
}

/// Caratteri che separano i token quando si cerca un percorso senza virgolette.
fn is_path_delim(c: char) -> bool {
    c.is_whitespace() || matches!(c, '"' | '\'' | '`' | '<' | '>' | '|' | '(' | ')' | '[' | ']' | '{' | '}' | '=' | ',' | ';')
}

/// Estensioni che in un token senza separatori sono quasi sempre un dominio, non un file.
const DOMAIN_EXTS: &[&str] = &["com", "org", "net", "io", "edu", "gov", "it", "de", "uk", "eu"];

/// Se `s` termina con `:cifre` (al massimo due volte) le toglie: `(fine, riga, colonna)`.
fn strip_location(s: &[char]) -> (usize, Option<u32>, Option<u32>) {
    let mut end = s.len();
    let mut nums: Vec<u32> = Vec::new();
    for _ in 0..2 {
        let mut k = end;
        while k > 0 && s[k - 1].is_ascii_digit() {
            k -= 1;
        }
        if k < end && k > 1 && s[k - 1] == ':' {
            let Ok(n) = s[k..end].iter().collect::<String>().parse::<u32>() else { break };
            nums.push(n);
            end = k - 1;
        } else {
            break;
        }
    }
    match nums.as_slice() {
        [] => (end, None, None),
        [l] => (end, Some(*l), None),
        [c, l] => (end, Some(*l), Some(*c)),
        _ => unreachable!(),
    }
}

/// Nome ed estensione dell'ultimo componente di `s`, se l'estensione è plausibile (almeno una
/// lettera: niente numeri di versione tipo `1.2.3`).
fn file_ext(s: &[char]) -> Option<(String, String)> {
    let last = s.iter().rposition(|&c| is_path_sep(c)).map_or(0, |p| p + 1);
    let comp: String = s[last..].iter().collect();
    let dot = comp.rfind('.')?;
    let (name, ext) = (&comp[..dot], &comp[dot + 1..]);
    if ext.is_empty() || ext.chars().count() > 10 || !ext.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '-') {
        return None;
    }
    if !ext.chars().any(|c| c.is_alphabetic()) {
        return None;
    }
    Some((name.to_string(), ext.to_string()))
}

/// Se `s` (senza suffisso di posizione) ha la forma di un percorso di file.
fn looks_like_path(s: &[char]) -> bool {
    let n = s.len();
    if n < 2 || s.iter().collect::<String>().contains("://") {
        return false;
    }
    // C:\... o C:/...
    if n > 3 && s[0].is_ascii_alphabetic() && s[1] == ':' && is_path_sep(s[2]) {
        return true;
    }
    // \\server\share
    if n > 4 && s[0] == '\\' && s[1] == '\\' && !is_path_sep(s[2]) && s[3..].iter().any(|&c| is_path_sep(c)) {
        return true;
    }
    // ./x ../x .\x ..\x
    let dots = if s[0] == '.' && is_path_sep(s[1]) {
        Some(2)
    } else if n > 2 && s[0] == '.' && s[1] == '.' && is_path_sep(s[2]) {
        Some(3)
    } else {
        None
    };
    if let Some(r) = dots {
        return n > r;
    }
    // /x (non `//`, non opzioni tipo `/c`)
    if s[0] == '/' {
        return n >= 3 && s[1] != '/' && s[1] != '*';
    }
    let has_sep = s.iter().any(|&c| is_path_sep(c));
    // Cartella relativa con barra finale (`src/entity/`).
    if has_sep && is_path_sep(s[n - 1]) {
        return n > 2 && s[..n - 1].iter().any(|&c| c.is_alphanumeric());
    }
    let Some((name, ext)) = file_ext(s) else { return false };
    if has_sep {
        return true;
    }
    if name.is_empty() {
        // `.gitignore`, `.env`: ammessi solo se abbastanza lunghi.
        return ext.chars().count() >= 3;
    }
    // Token semplice: scarta `e.g`, `i.e`, domini.
    if name.chars().count() < 2 && ext.chars().count() < 2 {
        return false;
    }
    !DOMAIN_EXTS.contains(&ext.to_lowercase().as_str())
}

/// Fine del token dopo aver tolto la punteggiatura finale che non fa parte di un percorso.
fn trim_path_tail(chars: &[char], start: usize, mut end: usize) -> usize {
    while end > start && matches!(chars[end - 1], '.' | ':' | '!' | '?') {
        end -= 1;
    }
    end
}

/// Percorso fra virgolette (con spazi) che copre il carattere `i`.
fn quoted_path_at(chars: &[char], i: usize) -> Option<PathSpan> {
    for q in 0..i.min(chars.len()) {
        let qc = chars[q];
        if qc != '"' && qc != '\'' {
            continue;
        }
        let Some(rel) = chars[q + 1..].iter().position(|&c| c == qc) else { continue };
        let close = q + 1 + rel;
        if i >= close {
            continue;
        }
        let (s, inner) = (q + 1, &chars[q + 1..close]);
        if !inner.contains(&' ') {
            continue;
        }
        let (len, line, col) = strip_location(inner);
        if len > 0 && looks_like_path(&inner[..len]) {
            return (i < s + len).then_some(PathSpan { start: s, end: s + len, line, col });
        }
    }
    None
}

/// Percorso di file che copre il carattere `i`, se c'è: assoluto Windows (`C:\...`, UNC),
/// `./x`, `../x`, `/x`, relativo con estensione (`src/app.rs`, `Cargo.toml`), anche fra
/// virgolette se contiene spazi. Il suffisso `:riga:colonna` non fa parte del percorso.
fn path_span_at(chars: &[char], i: usize) -> Option<PathSpan> {
    let n = chars.len();
    if i >= n {
        return None;
    }
    if let Some(p) = quoted_path_at(chars, i) {
        return Some(p);
    }
    if is_path_delim(chars[i]) {
        return None;
    }
    let mut s = i;
    while s > 0 && !is_path_delim(chars[s - 1]) {
        s -= 1;
    }
    let mut e = i + 1;
    while e < n && !is_path_delim(chars[e]) {
        e += 1;
    }
    let e = trim_path_tail(chars, s, e);
    let (len, line, col) = strip_location(&chars[s..e]);
    let end = s + len;
    if i >= end || !looks_like_path(&chars[s..end]) {
        return None;
    }
    Some(PathSpan { start: s, end, line, col })
}

/// Selezione e copy mode. Le coordinate `cell` sono nel viewport; `pos` è la posizione
/// del puntatore in pixel relativa all'angolo in alto a sinistra della griglia.
impl VtPane {
    pub fn set_selection_color(&mut self, c: RgbColor) {
        self.sel_color = c;
    }

    #[cfg(test)]
    pub fn has_selection(&self) -> bool {
        self.selected
    }

    pub fn clear_selection(&mut self) {
        self.sel_span = None;
        if self.selected {
            let _ = self.term.set_selection(None);
            self.selected = false;
            self.force_full = true;
        }
    }

    fn remember_selection(&mut self, ends: Option<SelectionEnds>) {
        self.sel_span = ends.and_then(|e| {
            let a = self.term.track_grid_ref(Point::Screen(PointCoordinate { x: e.a.0, y: e.a.1 })).ok()?;
            let b = self.term.track_grid_ref(Point::Screen(PointCoordinate { x: e.b.0, y: e.b.1 })).ok()?;
            Some(wrap::SelSpan { a, b, rectangle: e.rectangle })
        });
    }

    fn viewport_point(&self, (x, y): (u16, u16)) -> PointCoordinate {
        PointCoordinate { x: x.min(self.cols.saturating_sub(1)), y: y.min(self.rows.saturating_sub(1)) as u32 }
    }

    /// Tasto sinistro premuto: il conteggio dei click (parola, riga) lo tiene la gesture.
    pub fn mouse_press(&mut self, cell: (u16, u16), pos: (f64, f64), time: Duration, interval: Duration, distance: f64) {
        let point = Point::Viewport(self.viewport_point(cell));
        let Ok(gref) = self.term.grid_ref(point) else { return };
        let ev = &mut self.press_ev;
        let _ = ev
            .set_position(pos.0, pos.1)
            .and_then(|e| e.set_time(gesture_time(time)))
            .and_then(|e| e.set_repeat_interval(interval))
            .and_then(|e| e.set_repeat_distance(distance));
        let sel = ev.apply(&mut self.gesture, &self.term, gref).ok().flatten();
        // Triplo click: estende la riga alle righe piene dello stesso comando non marcate
        // come wrap da libghostty.
        let expanded = if self.gesture.click_count(&self.term).unwrap_or(0) == 3 {
            sel.as_ref()
                .and_then(|s| wrap::expanded_line_ends(&self.term, self.cols, s))
                .and_then(|ends| wrap::selection_from_ends(&self.term, ends))
        } else {
            None
        };
        // Click singolo: nessuna selezione (toglie quella precedente).
        let chosen = expanded.as_ref().or(sel.as_ref());
        let ends = chosen.and_then(|s| wrap::selection_ends(&self.term, s));
        let _ = self.term.set_selection(chosen);
        let selected = chosen.is_some();
        drop(expanded);
        drop(sel);
        self.selected = selected;
        self.remember_selection(ends);
        self.force_full = true;
    }

    /// Trascinamento col tasto premuto. `rectangle` = selezione a blocco (Alt+trascinamento).
    /// Restituisce la direzione di autoscroll richiesta.
    pub fn mouse_drag(&mut self, cell: (u16, u16), pos: (f64, f64), geom: Geometry, rectangle: bool) -> Autoscroll {
        let point = Point::Viewport(self.viewport_point(cell));
        let Ok(gref) = self.term.grid_ref(point) else { return Autoscroll::None };
        let _ = self.drag_ev.set_position(pos.0, pos.1);
        let _ = self.drag_ev.set_rectangle(rectangle);
        if let Ok(sel) = self.drag_ev.apply(&mut self.gesture, &self.term, gref, geom) && self.gesture.click_count(&self.term).unwrap_or(0) > 0 {
            let ends = sel.as_ref().and_then(|s| wrap::selection_ends(&self.term, s));
            let _ = self.term.set_selection(sel.as_ref());
            let selected = sel.is_some();
            drop(sel);
            self.selected = selected;
            self.remember_selection(ends);
            self.force_full = true;
        }
        self.gesture.autoscroll(&self.term).unwrap_or(Autoscroll::None)
    }

    /// Passo di autoscroll (timer) durante un trascinamento oltre il bordo: scorre di una
    /// riga e prolunga la selezione.
    pub fn mouse_autoscroll(&mut self, cell: (u16, u16), pos: (f64, f64), geom: Geometry, rectangle: bool) -> Autoscroll {
        let vp = self.viewport_point(cell);
        let _ = self.tick_ev.set_position(pos.0, pos.1);
        let _ = self.tick_ev.set_rectangle(rectangle);
        if let Ok(Some(sel)) = self.tick_ev.apply(&mut self.gesture, &self.term, vp, geom) {
            let ends = wrap::selection_ends(&self.term, &sel);
            let _ = self.term.set_selection(Some(&sel));
            drop(sel);
            self.selected = true;
            self.remember_selection(ends);
        }
        self.force_full = true;
        self.gesture.autoscroll(&self.term).unwrap_or(Autoscroll::None)
    }

    /// Estende la selezione esistente fino a `cell`, restando ancorata al punto in cui è
    /// iniziata l'ultima selezione (Shift+click). False se non c'è un'ancora valida (in tal
    /// caso chi chiama fa un press normale).
    pub fn extend_selection(&mut self, cell: (u16, u16)) -> bool {
        let point = Point::Viewport(self.viewport_point(cell));
        let Ok(end) = self.term.grid_ref(point) else { return false };
        let Ok(Some(anchor)) = self.gesture.anchor(&self.term) else { return false };
        let sel = Selection::new(anchor, end, false);
        let ends = wrap::selection_ends(&self.term, &sel);
        let _ = self.term.set_selection(Some(&sel));
        drop(sel);
        self.selected = true;
        self.remember_selection(ends);
        self.force_full = true;
        true
    }

    /// Seleziona tutto il contenuto (scrollback compreso).
    pub fn select_all(&mut self) {
        if let Ok(Some(sel)) = self.term.select_all() {
            let ends = wrap::selection_ends(&self.term, &sel);
            let _ = self.term.set_selection(Some(&sel));
            drop(sel);
            self.selected = true;
            self.remember_selection(ends);
            self.force_full = true;
        }
    }

    /// Azzera la gesture di selezione: il prossimo click è un singolo click nuovo
    /// (usato da Alt+trascinamento per forzare la selezione a blocco).
    pub fn reset_selection_gesture(&mut self) {
        self.gesture.reset(&self.term);
    }

    /// Porta il viewport in modo che la riga `row` (coordinate di schermo, scrollback compreso)
    /// sia visibile in cima.
    pub fn scroll_to_row(&mut self, row: usize) {
        self.term.scroll_viewport(libghostty_vt::terminal::ScrollViewport::Row(row));
        self.force_full = true;
    }

    /// Tutte le righe dell'area attiva (scrollback compreso), spazi finali tolti.
    pub fn screen_rows(&self) -> Vec<String> {
        let total = self.term.total_rows().unwrap_or(self.rows as usize) as u32;
        (0..total)
            .map(|y| {
                let mut s: String = self.row_chars(y).into_iter().collect();
                s.truncate(s.trim_end().len());
                s
            })
            .collect()
    }

    /// Come [`Self::screen_rows`], ma con le righe andate a capo per la larghezza riunite.
    fn logical_screen_rows(&self) -> Vec<String> {
        let total = self.term.total_rows().unwrap_or(self.rows as usize) as u32;
        let mut rows = Vec::new();
        let mut line = String::new();
        for y in 0..total {
            line.extend(self.row_chars(y));
            if !self.row_continues(y) || y + 1 == total {
                line.truncate(line.trim_end().len());
                rows.push(std::mem::take(&mut line));
            }
        }
        rows
    }

    pub fn mouse_release(&mut self, cell: (u16, u16)) {
        let point = Point::Viewport(self.viewport_point(cell));
        let gref = self.term.grid_ref(point).ok();
        let _ = self.release_ev.apply(&mut self.gesture, &self.term, gref);
    }

    /// Testo selezionato pronto per gli appunti (righe a capo automatico riunite, spazi
    /// finali tolti, CRLF). `None` se non c'è selezione o è vuota.
    pub fn selection_text(&self) -> Option<String> {
        if !self.selected {
            return None;
        }
        // Con `unwrap` l'emulatore riunisce le righe che ha marcato come soft wrap; se la
        // selezione attraversa anche righe piene di input mandate a capo senza marcatura
        // (PSReadLine), togliamo i loro fine riga dall'output del formatter senza trim.
        if let Some((expected, remove)) = self.fake_wrap_newlines()
            && !remove.is_empty()
            && let Some(bytes) = self.format_selection(false)
        {
            let raw = String::from_utf8_lossy(&bytes);
            if let Some(joined) = wrap::drop_newlines(&raw, expected, &remove) {
                let text = copy::clipboard_text(&joined);
                return (!text.is_empty()).then_some(text);
            }
        }
        let bytes = self.format_selection(true)?;
        let text = copy::clipboard_text(&String::from_utf8_lossy(&bytes));
        (!text.is_empty()).then_some(text)
    }

    fn format_selection(&self, trim: bool) -> Option<libghostty_vt::alloc::Bytes<'_>> {
        let opts = FormatOptions::new().with_emit_format(Format::Plain).with_unwrap(true).with_trim(trim);
        self.term.format_selection_alloc(None, opts).ok().flatten()
    }

    /// Fine riga da togliere al testo del formatter per unire le righe piene di input non
    /// marcate come wrap dall'emulatore (vedi `super::wrap`). `None` se non ce ne sono o se
    /// la selezione è a blocco / non tracciata.
    fn fake_wrap_newlines(&self) -> Option<(usize, Vec<usize>)> {
        let span = self.sel_span.as_ref()?;
        wrap::fake_wrap_newlines(&self.term, self.cols, &span.a, &span.b, span.rectangle)
    }

    // ---------- copy mode ----------

    pub fn in_copy_mode(&self) -> bool {
        self.copy.is_some()
    }

    /// True se in copy mode è iniziata una selezione (`v`/Spazio).
    pub fn copy_selecting(&self) -> bool {
        self.copy.as_ref().is_some_and(|c| c.anchor.is_some())
    }

    /// Entra in copy mode: cursore sul cursore del terminale, o in fondo al viewport se
    /// si sta guardando lo scrollback.
    pub fn enter_copy_mode(&mut self) -> bool {
        let point = if self.is_scrolled() {
            Point::Viewport(PointCoordinate { x: 0, y: self.rows.saturating_sub(1) as u32 })
        } else {
            let x = self.term.cursor_x().unwrap_or(0);
            let y = self.term.cursor_y().unwrap_or(0);
            Point::Active(PointCoordinate { x, y: y as u32 })
        };
        let Ok(cursor) = self.term.track_grid_ref(point) else { return false };
        self.clear_selection();
        self.copy = Some(CopyState { cursor, anchor: None, alt: self.is_alt_screen() });
        self.force_full = true;
        true
    }

    pub fn exit_copy_mode(&mut self) {
        if self.copy.take().is_some() {
            self.copy_cursor = None;
            self.clear_selection();
            self.scroll_to_bottom();
            self.force_full = true;
        }
    }

    /// Posizione del cursore del copy mode in coordinate di schermo (scrollback compreso).
    fn copy_pos(&self) -> Option<(u16, u32)> {
        let c = self.copy.as_ref()?;
        if self.is_alt_screen() != c.alt {
            return None;
        }
        c.cursor.point(PointSpace::Screen).ok().flatten().map(|p| (p.x, p.y))
    }

    /// Contenuto della riga `y` (coordinate di schermo), un carattere per cella.
    fn row_chars(&self, y: u32) -> Vec<char> {
        let mut out: Vec<char> = Vec::with_capacity(self.cols as usize);
        for x in 0..self.cols {
            let cell = self.term.grid_ref(Point::Screen(PointCoordinate { x, y })).and_then(|g| g.cell());
            let c = match cell {
                // Metà destra di un carattere largo: stessa classe del carattere.
                Ok(cell) if matches!(cell.wide(), Ok(CellWide::SpacerTail)) => out.last().copied().unwrap_or(' '),
                Ok(cell) => char::from_u32(cell.codepoint().unwrap_or(0)).filter(|c| *c != '\0').unwrap_or(' '),
                Err(_) => ' ',
            };
            out.push(c);
        }
        out
    }

    /// Muove il cursore del copy mode; il viewport lo segue e la selezione si estende.
    /// Esce dal copy mode se il cursore non è più valido (es. cambio di schermo).
    pub fn copy_move(&mut self, m: Motion) {
        let Some(pos) = self.copy_pos() else {
            self.exit_copy_mode();
            return;
        };
        let total = self.term.total_rows().unwrap_or(self.rows as usize) as u32;
        let (x, y) = {
            let row = |y: u32| self.row_chars(y);
            let grid = copy::Grid { cols: self.cols, rows: total, page: self.rows as u32, row: &row };
            copy::apply(m, pos, &grid)
        };
        if let Some(c) = self.copy.as_mut() {
            let _ = c.cursor.set(&mut self.term, Point::Screen(PointCoordinate { x, y }));
        }
        self.copy_sync();
    }

    /// `v`/Spazio: inizia la selezione dal cursore, o la annulla se già iniziata.
    pub fn copy_toggle_selection(&mut self) {
        let Some((x, y)) = self.copy_pos() else { return };
        let anchor = match self.copy.as_ref().and_then(|c| c.anchor.as_ref()) {
            Some(_) => None,
            None => self.term.track_grid_ref(Point::Screen(PointCoordinate { x, y })).ok(),
        };
        if anchor.is_none() {
            self.clear_selection();
        }
        if let Some(c) = self.copy.as_mut() {
            c.anchor = anchor;
        }
        self.copy_sync();
    }

    /// Porta il cursore nel viewport e aggiorna la selezione fra inizio e cursore.
    fn copy_sync(&mut self) {
        let Some((_, y)) = self.copy_pos() else { return };
        let top = self
            .term
            .grid_ref(Point::Viewport(PointCoordinate { x: 0, y: 0 }))
            .ok()
            .and_then(|g| self.term.point_from_grid_ref(&g, PointSpace::Screen).ok().flatten())
            .map_or(0, |p| p.y);
        let new_top = copy::follow(top, self.rows as u32, y);
        if new_top != top {
            self.term.scroll_viewport(libghostty_vt::terminal::ScrollViewport::Delta(new_top as isize - top as isize));
        }
        let mut ends = None;
        if let Some(c) = self.copy.as_ref() && let Some(a) = c.anchor.as_ref() && let (Ok(Some(ga)), Ok(Some(gc))) = (a.snapshot(&self.term), c.cursor.snapshot(&self.term)) {
            let sel = Selection::new(ga, gc, false);
            ends = wrap::selection_ends(&self.term, &sel);
            let _ = self.term.set_selection(Some(&sel));
            self.selected = true;
        }
        if ends.is_some() {
            self.remember_selection(ends);
        }
        self.force_full = true;
    }
}

/// Tempo per la gesture di selezione. Su Windows libghostty tratta il valore come un
/// `std.time.Instant` di Zig, cioè tick di QueryPerformanceCounter, non nanosecondi:
/// convertiamo il tempo trascorso in tick perché il doppio/triplo click funzioni.
#[cfg(windows)]
fn gesture_time(elapsed: Duration) -> Duration {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn QueryPerformanceFrequency(freq: *mut i64) -> i32;
    }
    static FREQ: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    let freq = *FREQ.get_or_init(|| {
        let mut f = 0i64;
        let ok = unsafe { QueryPerformanceFrequency(&mut f) } != 0;
        if ok && f > 0 { f as u64 } else { 1_000_000_000 }
    });
    Duration::from_nanos((elapsed.as_nanos() * freq as u128 / 1_000_000_000) as u64)
}

/// Altrove l'`Instant` di Zig conta nanosecondi.
#[cfg(not(windows))]
fn gesture_time(elapsed: Duration) -> Duration {
    elapsed
}

impl Drop for VtPane {
    fn drop(&mut self) {
        // Libera i riferimenti tracciati finché il terminale è ancora vivo.
        self.sel_span = None;
        self.copy = None;
        self.gesture.reset(&self.term);
    }
}

/// Accorpa celle contigue con lo stesso stile che contengono un solo carattere ciascuna (il
/// renderer mette ogni carattere sulla sua cella); celle larghe e grafemi composti restano
/// isolati così il renderer le posiziona esattamente sulla griglia (font fallback, emoji).
#[derive(Default)]
struct SpanBuilder {
    cur: Option<Span>,
    /// `cur` ha un carattere per cella (nessuna cella larga o grafema composto).
    cur_simple: bool,
}

impl SpanBuilder {
    #[allow(clippy::too_many_arguments)]
    fn push(
        &mut self,
        out: &mut Vec<Span>,
        col: u16,
        width: u16,
        text: &str,
        fg: RgbColor,
        bg: Option<RgbColor>,
        flags: u8,
    ) {
        let mut chars = text.chars();
        let simple = width == 1 && chars.next().is_some() && chars.next().is_none();
        if let Some(cur) = &mut self.cur {
            let contiguous = cur.col + cur.cols == col;
            if simple && self.cur_simple && contiguous && cur.fg == fg && cur.bg == bg && cur.flags == flags {
                cur.text.push_str(text);
                cur.cols += 1;
                return;
            }
        }
        self.finish(out);
        self.cur = Some(Span { col, cols: width, text: text.to_string(), fg, bg, flags });
        self.cur_simple = simple;
    }

    fn finish(&mut self, out: &mut Vec<Span>) {
        if let Some(mut s) = self.cur.take() {
            // Spazi su sfondo predefinito senza decorazioni: niente da disegnare.
            let decorated = s.flags & (FLAG_UNDERLINE | FLAG_STRIKE) != 0;
            if s.bg.is_none() && !decorated {
                let trimmed = s.text.trim_end_matches(' ');
                if trimmed.is_empty() {
                    return;
                }
                if self.cur_simple && trimmed.len() < s.text.len() {
                    // Un carattere per cella: ogni spazio tolto è una cella in meno.
                    s.cols -= (s.text.len() - trimmed.len()) as u16;
                    s.text.truncate(trimmed.len());
                }
            }
            out.push(s);
        }
    }
}

/// Riga del prompt PowerShell predefinito (`PS C:\percorso> comando`): restituisce il testo
/// dopo `>` (vuoto se il prompt non ha ancora un comando). `None` se la riga non è un prompt.
fn ps_prompt_command(line: &str) -> Option<&str> {
    let s = line.trim_start();
    if !s.starts_with("PS ") {
        return None;
    }
    let gt = s.find('>')?;
    Some(s[gt + 1..].trim())
}

/// Ridimensionando il pane, ConPTY può ridisegnare il prompt mentre la penna è già sull'input
/// (dopo la marcatura B): le sue celle risultano digitate dall'utente. Se fra le righe di input
/// ce n'è una che comincia con un prompt PowerShell, il comando è quello che lo segue: il prompt
/// e ciò che lo precede (banner, output ridisegnati) si scartano.
fn strip_repainted_prompt(lines: &mut Vec<String>) {
    let Some(i) = lines.iter().rposition(|l| after_path_prompt(l).is_some()) else { return };
    lines.drain(..i);
    while let Some(rest) = after_path_prompt(&lines[0]) {
        lines[0] = rest.to_string();
    }
}

/// Come [`ps_prompt_command`], ma solo se fra `PS ` e `>` c'è un percorso: `ps nome > file` è un
/// comando, non un prompt.
fn after_path_prompt(line: &str) -> Option<&str> {
    let rest = ps_prompt_command(line)?;
    let path = line.trim_start().strip_prefix("PS ")?.split('>').next()?;
    let is_path = path.contains(":\\") || path.contains(":/") || path.starts_with('/') || path.starts_with("\\\\") || path.ends_with(':');
    // `>>`: prompt di un livello annidato.
    is_path.then(|| rest.trim_start_matches('>').trim_start())
}

/// ConPTY chiede `CSI ?9001 h/l` (win32-input-mode). Li rimuoviamo e inviamo VT standard,
/// che ConPTY accetta comunque. Restituisce quanti byte finali vanno trattenuti
/// perché potrebbero essere l'inizio di una sequenza spezzata.
fn strip_win32_input_mode(buf: &mut Vec<u8>) -> usize {
    const SEQ: &[u8] = b"\x1b[?9001";
    let mut out = Vec::with_capacity(buf.len());
    let mut i = 0;
    while i < buf.len() {
        if buf[i] == 0x1b {
            let rest = &buf[i..];
            if rest.len() > SEQ.len() && rest.starts_with(SEQ) && matches!(rest[SEQ.len()], b'h' | b'l') {
                i += SEQ.len() + 1;
                continue;
            }
            if rest.len() < SEQ.len() + 1 && SEQ.starts_with(&rest[..rest.len().min(SEQ.len())]) {
                // Possibile sequenza incompleta in coda.
                let keep = rest.len();
                out.extend_from_slice(rest);
                *buf = out;
                return keep;
            }
        }
        out.push(buf[i]);
        i += 1;
    }
    *buf = out;
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text_of(p: &VtPane, y: usize) -> String {
        let mut s = String::new();
        for sp in &p.lines[y] {
            while s.chars().count() < sp.col as usize {
                s.push(' ');
            }
            s.push_str(&sp.text);
        }
        s
    }

    #[test]
    fn strips_9001_even_across_chunks() {
        let mut b = b"a\x1b[?9001hb\x1b[?9001lc".to_vec();
        assert_eq!(strip_win32_input_mode(&mut b), 0);
        assert_eq!(b, b"abc");
        let mut b = b"x\x1b[?90".to_vec();
        assert_eq!(strip_win32_input_mode(&mut b), 5);
        let mut b = b"\x1b[1mok".to_vec();
        assert_eq!(strip_win32_input_mode(&mut b), 0);
        assert_eq!(b, b"\x1b[1mok");
    }

    #[test]
    fn renders_styled_spans() {
        let mut p = VtPane::new(20, 3, 100).unwrap();
        p.feed(b"\x1b[?9001hHi \x1b[1;31mred\x1b[0m!\r\n\x1b[?90");
        p.feed(b"01lnext");
        let changed = p.refresh();
        assert!(changed.contains(&0));
        assert_eq!(text_of(&p, 0), "Hi red!");
        assert_eq!(text_of(&p, 1), "next");
        let red = p.lines[0].iter().find(|s| s.text == "red").expect("span red");
        assert!(red.flags & FLAG_BOLD != 0);
        assert!(red.fg.r > red.fg.g);
        let c = p.cursor.unwrap();
        assert_eq!((c.x, c.y), (4, 1));
        // Nessun cambiamento -> nessuna riga da ridisegnare.
        assert!(p.refresh().is_empty());
    }

    #[test]
    fn wide_chars_are_isolated() {
        let mut p = VtPane::new(10, 1, 0).unwrap();
        p.feed("a中b".as_bytes());
        p.refresh();
        let spans = &p.lines[0];
        let wide = spans.iter().find(|s| s.text == "中").unwrap();
        assert_eq!((wide.col, wide.cols), (1, 2));
        assert!(spans.iter().any(|s| s.text == "b" && s.col == 3));
    }

    #[test]
    fn narrow_non_ascii_joins_spans() {
        let mut p = VtPane::new(20, 1, 0).unwrap();
        p.feed("a─è❯ b   ".as_bytes());
        p.refresh();
        let spans = &p.lines[0];
        assert_eq!(spans.len(), 1, "{spans:?}");
        assert_eq!((spans[0].col, spans[0].cols, spans[0].text.as_str()), (0, 6, "a─è❯ b"));
    }

    #[test]
    fn answers_device_attributes() {
        let mut p = VtPane::new(10, 2, 0).unwrap();
        let r = p.feed(b"\x1b[c");
        assert!(r.replies.starts_with(b"\x1b[?"), "{:?}", r.replies);
    }

    #[test]
    fn tracks_title_and_cwd() {
        let mut p = VtPane::new(10, 2, 0).unwrap();
        let r = p.feed(b"\x1b]2;hello\x07\x1b]7;file://host/C:/work\x07");
        assert!(r.title_changed);
        assert_eq!(p.title, "hello");
        assert_eq!(r.reports, [Report::Cwd("C:\\work".into())]);
    }

    #[test]
    fn command_ended_needs_start_and_end_markers() {
        let mut p = VtPane::new(80, 10, 100).unwrap();
        // Shell che manda solo prompt e fine: non si sa se un programma è in esecuzione.
        p.feed(b"\x1b]133;D;0\x07\x1b]133;A\x07$ \x1b]133;B\x07");
        assert!(!p.command_ended());
        p.feed(b"claude\r\n\x1b]133;C\x07");
        assert!(!p.command_ended(), "agente in esecuzione");
        p.feed(b"\x1b]133;D;0\x07\x1b]133;A\x07$ \x1b]133;B\x07");
        assert!(p.command_ended());
        p.feed(b"\x1b]133;C\x07");
        assert!(!p.command_ended());
    }

    #[test]
    fn records_commands_with_output_and_exit_code() {
        let mut p = VtPane::new(40, 8, 100).unwrap();
        p.feed(b"\x1b]133;A\x07PS C:\\x> \x1b]133;B\x07cargo test sql::\r\n\x1b]133;C\x07running 0 tests\r\nerror: test failed\r\n\x1b]133;D;101\x07");
        p.feed(b"\x1b]133;A\x07PS C:\\x> \x1b]133;B\x07git status\r\n\x1b]133;C\x07clean\r\n\x1b]133;D;0\x07");
        let cmds = p.commands();
        assert_eq!(cmds.len(), 2, "{cmds:?}");
        assert_eq!(cmds[0].command, "cargo test sql::");
        assert_eq!(cmds[0].output, ["running 0 tests", "error: test failed"]);
        assert_eq!(cmds[0].exit_code, Some(101));
        assert_eq!(cmds[1].command, "git status");
        assert_eq!(cmds[1].output, ["clean"]);
        assert_eq!(cmds[1].exit_code, Some(0));
    }

    #[test]
    fn selection_finds_the_command_that_printed_it() {
        let cmd = |command: &str, output: &[&str], exit: i32| PaneCommand {
            command: command.into(),
            output: output.iter().map(|s| s.to_string()).collect(),
            exit_code: Some(exit),
        };
        let commands = [cmd("cargo test sql::", &["running 0 tests", "error: test failed"], 101), cmd("git status", &["clean"], 0)];
        let found = |s: &str| command_of_selection(&commands, s).map(|c| c.command.as_str());
        assert_eq!(found("running 0 tests\r\nerror: test"), Some("cargo test sql::"));
        assert_eq!(found("PS C:\\x> git status\r\nclean"), Some("git status"));
        assert_eq!(found("non stampato"), None);
        assert_eq!(found("  \r\n"), None);
        assert_eq!(command_of_selection(&[cmd("cd ..", &[], 0)], "cd .."), None);
    }

    #[test]
    fn finished_command_is_reported_in_feed_result_for_the_app() {
        let mut p = VtPane::new(40, 8, 100).unwrap();
        let r = p.feed(
            b"\x1b]133;A\x07PS C:\\x> \x1b]133;B\x07cargo test sql::\r\n\x1b]133;C\x07running 0 tests\r\nerror: test failed\r\n\x1b]133;D;101\x07",
        );
        assert_eq!(r.finished_commands.len(), 1);
        assert_eq!(r.finished_commands[0].command, "cargo test sql::");
        assert_eq!(r.finished_commands[0].exit_code, Some(101));
        assert_eq!(r.finished_commands[0].output, ["running 0 tests", "error: test failed"]);
        // Una D senza C non annuncia un comando nuovo.
        let again = p.feed(b"\x1b]133;D;0\x07");
        assert!(again.finished_commands.is_empty());
    }

    #[test]
    fn command_without_c_marker_is_not_recorded() {
        let mut p = VtPane::new(40, 4, 0).unwrap();
        let r = p.feed(b"\x1b]133;A\x07PS C:\\x> \x1b]133;B\x07echo hi\r\n\x1b]133;D;0\x07");
        assert!(p.commands().is_empty());
        assert!(r.finished_commands.is_empty());
    }

    #[test]
    fn without_markers_commands_fall_back_to_prompt_rows() {
        let mut p = VtPane::new(40, 8, 100).unwrap();
        p.feed(b"PS C:\\work> git status\r\nclean\r\nPS C:\\work> Get-Item nonesiste\r\nboom\r\nPS C:\\work> ");
        let cmds = p.commands();
        assert_eq!(cmds.len(), 2, "{cmds:?}");
        assert_eq!(cmds[0].command, "git status");
        assert_eq!(cmds[0].output, ["clean"]);
        assert_eq!(cmds[0].exit_code, None);
        assert_eq!(cmds[1].command, "Get-Item nonesiste");
        assert_eq!(cmds[1].output, ["boom"]);
        assert_eq!(cmds[1].exit_code, None);
        assert_eq!(ps_prompt_command("PS C:\\work> echo hi"), Some("echo hi"));
        assert_eq!(ps_prompt_command("PS C:\\work>"), Some(""));
        assert_eq!(ps_prompt_command("output random> x"), None);
    }

    /// Un pane di `cols` colonne con un comando marcato; `typed` e `printed` come li manda la shell.
    fn run_marked(cols: u16, typed: &str, printed: &str) -> PaneCommand {
        let mut p = VtPane::new(cols, 10, 100).unwrap();
        let r = p.feed(
            format!("\x1b]133;A\x07PS C:\\Users\\x\\acme-shop> \x1b]133;B\x07{typed}\r\n\x1b]133;C\x07{printed}\r\n\x1b]133;D;3\x07").as_bytes(),
        );
        assert_eq!(r.finished_commands.len(), 1);
        r.finished_commands[0].clone()
    }

    #[test]
    fn soft_wrapped_command_and_output_are_single_lines() {
        let typed = "cmd /c \"echo uno& echo due& echo boom& exit 3\"";
        let long = "una riga di output molto lunga, ben oltre la larghezza del pane stretto di prova";
        for cols in [31, 32, 33, 34, 35, 36, 37, 80] {
            let cmd = run_marked(cols, typed, &format!("{long}\r\nfine"));
            assert_eq!(cmd.command, typed, "{cols} colonne");
            assert_eq!(cmd.output, [long, "fine"], "{cols} colonne");
        }
    }

    #[test]
    fn soft_wrap_keeps_spaces_at_the_border_and_wide_chars() {
        // Il prompt occupa 25 colonne: con 31 il bordo cade dentro la serie di spazi.
        let typed = "echo          spazi      e 中文 中文中文中文中文 fine";
        for cols in 28..40 {
            let cmd = run_marked(cols, typed, "a         b");
            assert_eq!(cmd.command, typed, "{cols} colonne");
            assert_eq!(cmd.output, ["a         b"], "{cols} colonne");
        }
    }

    #[test]
    fn output_exactly_as_wide_as_the_pane_does_not_join_the_next_line() {
        let cmd = run_marked(31, "x", &format!("{}\r\nsecondo", "a".repeat(31)));
        assert_eq!(cmd.output, ["a".repeat(31), "secondo".to_string()]);
    }

    #[test]
    fn silent_commands_do_not_leak_into_the_next_one() {
        // Ciò che manda lo script PowerShell: D e A col prompt, poi B; C all'Invio.
        let prompt = "\x1b]133;D;0\x07\x1b]133;A;redraw=0\x07PS C:\\Users\\x\\acme-shop> \x1b]133;B\x07";
        let silent = "\"$env:SPRITZER_PANE $env:SPRITZER_HWND\" | Set-Content ..\\pane.txt";
        let noisy = "cmd /c \"echo uno& echo due& echo boom& exit 3\"";
        for cols in [31, 200] {
            let mut p = VtPane::new(cols, 10, 100).unwrap();
            // Il prompt arriva (con la D del comando precedente) prima che l'utente scriva.
            let mut run = |typed: &str, printed: &str| {
                let finished = p.feed(prompt.as_bytes()).finished_commands;
                p.feed(format!("{typed}\r\n\x1b]133;C\x07{printed}").as_bytes());
                finished
            };
            assert!(run(silent, "").is_empty());
            let first = run("cd ..", "");
            assert_eq!(first[0].command, silent, "{cols} colonne");
            assert!(first[0].output.is_empty());
            let second = run(noisy, "uno\r\ndue\r\nboom\r\n");
            assert_eq!(second[0].command, "cd ..", "{cols} colonne");
            let third = p.feed(prompt.as_bytes()).finished_commands;
            assert_eq!(third[0].command, noisy, "{cols} colonne");
            assert_eq!(third[0].output, ["uno", "due", "boom"]);
            // Due Invii a vuoto: nessuna C, nessun comando.
            for _ in 0..2 {
                assert!(p.feed(format!("\r\n{prompt}").as_bytes()).finished_commands.is_empty(), "{cols} colonne");
            }
            p.feed(b"cls2\r\n\x1b]133;C\x07");
            let fourth = p.feed(prompt.as_bytes()).finished_commands;
            assert_eq!(fourth[0].command, "cls2", "{cols} colonne, dopo un Invio a vuoto");
        }
    }

    #[test]
    fn multiline_command_after_a_silent_one_is_whole() {
        for cols in [31, 200] {
            let mut p = VtPane::new(cols, 10, 100).unwrap();
            let prompt = "\x1b]133;A;redraw=0\x07PS C:\\Users\\x\\acme-shop> \x1b]133;B\x07";
            p.feed(format!("{prompt}cd ..\r\n\x1b]133;C\x07\x1b]133;D;0\x07").as_bytes());
            // La riga di continuazione di PSReadLine è scritta con la penna sull'input.
            let r = p.feed(format!("{prompt}echo a |\r\n>> sort\r\n\x1b]133;C\x07a\r\n\x1b]133;D;0\x07").as_bytes());
            assert_eq!(r.finished_commands[0].command, "echo a |\n>> sort", "{cols} colonne");
            assert_eq!(r.finished_commands[0].output, ["a"]);
        }
    }

    #[test]
    fn multiline_command_keeps_its_line_breaks() {
        let cmd = run_marked(31, "echo primo\r\necho secondo che va a capo per la larghezza", "ok");
        assert_eq!(cmd.command, "echo primo\necho secondo che va a capo per la larghezza");
        assert_eq!(cmd.output, ["ok"]);
    }

    #[test]
    fn without_markers_wrapped_rows_are_joined() {
        let mut p = VtPane::new(20, 8, 100).unwrap();
        p.feed(b"PS C:\\work> echo un comando piuttosto lungo\r\nun output piuttosto lungo davvero\r\nPS C:\\work> ");
        let cmds = p.commands();
        assert_eq!(cmds.len(), 1, "{cmds:?}");
        assert_eq!(cmds[0].command, "echo un comando piuttosto lungo");
        assert_eq!(cmds[0].output, ["un output piuttosto lungo davvero"]);
    }

    #[test]
    fn resize_then_repainted_prompt_does_not_enter_the_first_command() {
        let prompt = "PS C:\\Users\\x\\Desktop\\acme-shop>";
        for marker in ["A", "A;redraw=0"] {
            let mut p = VtPane::new(100, 10, 100).unwrap();
            p.feed(format!("PowerShell 7.5\r\n\x1b]133;{marker}\x07{prompt} \x1b]133;B\x07").as_bytes());
            p.resize(31, 10, 8, 16);
            // ConPTY ridisegna lo schermo con la penna rimasta sull'input; lo spazio dopo `>` è
            // uno spostamento del cursore, non un carattere.
            p.feed(format!("\x1b[H\x1b[2JPowerShell 7.5\r\n{prompt}\x1b[C").as_bytes());
            let r = p.feed(b"echo ciao\r\n\x1b]133;C\x07ciao\r\n\x1b]133;D;0\x07");
            assert_eq!(r.finished_commands.len(), 1, "{marker}");
            assert_eq!(r.finished_commands[0].command, "echo ciao", "{marker}");
            assert_eq!(r.finished_commands[0].output, ["ciao"], "{marker}");
        }
    }

    #[test]
    fn prompt_marked_without_redraw_survives_a_resize() {
        let mut p = VtPane::new(60, 10, 100).unwrap();
        p.feed(b"\x1b]133;A;redraw=0\x07PS C:\\Users\\x\\acme-shop> \x1b]133;B\x07");
        p.resize(20, 10, 8, 16);
        assert!(p.screen_rows().concat().contains("acme-shop>"), "{:?}", p.screen_rows());
        let r = p.feed(b"echo ciao\r\n\x1b]133;C\x07ciao\r\n\x1b]133;D;0\x07");
        assert_eq!(r.finished_commands[0].command, "echo ciao");
    }

    #[test]
    fn only_path_prompts_are_stripped_from_commands() {
        assert_eq!(after_path_prompt("PS C:\\x> echo hi"), Some("echo hi"));
        assert_eq!(after_path_prompt("PS C:\\x>\"$env:A\""), Some("\"$env:A\""));
        assert_eq!(after_path_prompt("PS HKLM:\\> dir"), Some("dir"));
        assert_eq!(after_path_prompt("PS /home/x>> ls"), Some("ls"));
        assert_eq!(after_path_prompt("PS -Name pwsh > out.txt"), None);
        assert_eq!(after_path_prompt("echo PS C:\\x> a"), None);
        let mut lines = vec!["banner".to_string(), "PS C:\\x> PS C:\\x> git status".to_string()];
        strip_repainted_prompt(&mut lines);
        assert_eq!(lines, ["git status"]);
        let cmd = run_marked(80, "ps -Name pwsh > out.txt", "ok");
        assert_eq!(cmd.command, "ps -Name pwsh > out.txt");
    }

    #[test]
    fn answers_color_and_size_queries() {
        let mut p = VtPane::new(10, 2, 0).unwrap();
        p.apply_theme(
            RgbColor { r: 0xcd, g: 0xd6, b: 0xf4 },
            RgbColor { r: 0x1e, g: 0x1e, b: 0x2e },
            RgbColor { r: 0xf5, g: 0xe0, b: 0xdc },
            RgbColor { r: 0x31, g: 0x32, b: 0x44 },
            &[RgbColor { r: 0, g: 0, b: 0 }; 16],
        );
        let r = p.feed(b"\x1b]11;?\x07");
        let s = String::from_utf8_lossy(&r.replies);
        assert!(s.starts_with("\x1b]11;rgb:1e1e/1e1e/2e2e"), "{s:?}");
        let r = p.feed(b"\x1b]10;?\x1b\\");
        assert!(String::from_utf8_lossy(&r.replies).contains("cdcd/d6d6/f4f4"), "{:?}", r.replies);
        p.resize(30, 5, 9, 18);
        let r = p.feed(b"\x1b[16t\x1b[18t");
        let s = String::from_utf8_lossy(&r.replies);
        assert!(s.contains("\x1b[6;18;9t") && s.contains("\x1b[8;5;30t"), "{s:?}");
        let r = p.feed(b"\x1b[?996n");
        assert_eq!(r.replies, b"\x1b[?997;1n");
    }

    /// `apply_theme` applica subito sfondo, testo, cursore, selezione e 16 ANSI (compresi i
    /// campi letti dal disegno e dalle risposte OSC) e segnala il cambio chiaro/scuro.
    #[test]
    fn apply_theme_sets_all_terminal_colors() {
        let mut p = VtPane::new(10, 2, 0).unwrap();
        let rgb = |r, g, b| RgbColor { r, g, b };
        let (fg, bg, cursor, selection) = (rgb(0x11, 0x22, 0x33), rgb(0xaa, 0xbb, 0xcc), rgb(0x44, 0x55, 0x66), rgb(0x77, 0x88, 0x99));
        let ansi: [RgbColor; 16] = std::array::from_fn(|i| rgb(i as u8, (i as u8) * 2, (i as u8) * 3));
        p.apply_theme(fg, bg, cursor, selection, &ansi);
        assert_eq!((p.fg, p.bg, p.cursor_color, p.sel_color), (fg, bg, cursor, selection));
        assert_eq!(p.ansi_palette(), Some(ansi));
        let r = p.feed(b"\x1b]10;?\x1b\\\x1b]11;?\x07");
        let s = String::from_utf8_lossy(&r.replies);
        assert!(s.contains("1111/2222/3333"), "{s:?}");
        assert!(s.contains("aaaa/bbbb/cccc"), "{s:?}");
        // Sfondo chiaro: la risposta alla query dello schema colore è "chiaro" (?997;2).
        let r = p.feed(b"\x1b[?996n");
        assert_eq!(r.replies, b"\x1b[?997;2n");
    }

    fn press(p: &mut VtPane, cell: (u16, u16), ms: u64) {
        let pos = (cell.0 as f64 * 8.0 + 2.0, cell.1 as f64 * 16.0 + 2.0);
        p.mouse_press(cell, pos, Duration::from_millis(ms), Duration::from_millis(500), 4.0);
        p.mouse_release(cell);
    }

    #[test]
    fn mouse_word_and_line_selection() {
        let mut p = VtPane::new(20, 3, 100).unwrap();
        p.feed(b"hello world\r\nnext");
        press(&mut p, (7, 0), 1000);
        assert!(!p.has_selection());
        assert_eq!(p.selection_text(), None);
        press(&mut p, (7, 0), 1100);
        assert_eq!(p.selection_text().as_deref(), Some("world"));
        p.refresh();
        assert_eq!(p.sel_rows[0], Some((6, 10)));
        assert_eq!(p.sel_rows[1], None);
        press(&mut p, (7, 0), 1200);
        assert_eq!(p.selection_text().as_deref(), Some("hello world"));
        p.clear_selection();
        assert_eq!(p.selection_text(), None);
    }

    #[test]
    fn mouse_drag_selects_cells() {
        let mut p = VtPane::new(20, 3, 100).unwrap();
        p.feed(b"hello world");
        p.mouse_press((1, 0), (1.0 * 8.0 + 1.0, 2.0), Duration::from_millis(1000), Duration::from_millis(500), 4.0);
        let geom = Geometry { columns: 20, cell_width: 8, padding_left: 0, screen_height: 48 };
        let auto = p.mouse_drag((7, 0), (7.0 * 8.0 + 6.0, 8.0), geom, false);
        assert_eq!(auto, Autoscroll::None);
        p.mouse_release((7, 0));
        assert_eq!(p.selection_text().as_deref(), Some("ello wo"));
    }

    #[test]
    fn block_selection_selects_columns() {
        let mut p = VtPane::new(20, 3, 100).unwrap();
        p.feed(b"aaa bbb\r\nccc ddd");
        p.mouse_press((1, 0), (1.0 * 8.0 + 1.0, 2.0), Duration::from_millis(1000), Duration::from_millis(500), 4.0);
        let geom = Geometry { columns: 20, cell_width: 8, padding_left: 0, screen_height: 48 };
        p.mouse_drag((5, 1), (5.0 * 8.0 + 6.0, 16.0), geom, true);
        p.mouse_release((5, 1));
        p.refresh();
        // Rettangolo: entrambe le righe hanno colonne 1..=5 selezionate.
        assert_eq!(p.sel_rows[0], Some((1, 5)));
        assert_eq!(p.sel_rows[1], Some((1, 5)));
    }

    #[test]
    fn extend_selection_keeps_anchor() {
        let mut p = VtPane::new(20, 3, 100).unwrap();
        p.feed(b"hello world");
        p.mouse_press((1, 0), (1.0 * 8.0 + 1.0, 2.0), Duration::from_millis(1000), Duration::from_millis(500), 4.0);
        let geom = Geometry { columns: 20, cell_width: 8, padding_left: 0, screen_height: 48 };
        p.mouse_drag((3, 0), (3.0 * 8.0 + 6.0, 8.0), geom, false);
        p.mouse_release((3, 0));
        assert_eq!(p.selection_text().as_deref(), Some("ell"));
        // Shift+click su (7,0): l'ancora resta (1,0), la fine si sposta.
        assert!(p.extend_selection((7, 0)));
        assert_eq!(p.selection_text().as_deref(), Some("ello wo"));
    }

    #[test]
    fn select_all_covers_scrollback() {
        let mut p = VtPane::new(10, 3, 100).unwrap();
        for i in 0..6 {
            p.feed(format!("line{i}\r\n").as_bytes());
        }
        p.select_all();
        let text = p.selection_text().unwrap();
        assert!(text.contains("line0") && text.contains("line5"), "{text:?}");
    }

    #[test]
    fn screen_rows_reads_scrollback() {
        let mut p = VtPane::new(10, 3, 100).unwrap();
        for i in 0..5 {
            if i > 0 {
                p.feed(b"\r\n");
            }
            p.feed(format!("row{i}   ").as_bytes());
        }
        let rows = p.screen_rows();
        assert_eq!(rows.len(), 5);
        assert_eq!(rows[0], "row0");
        assert_eq!(rows[4], "row4");
    }

    #[test]
    fn copy_mode_selects_and_trims() {
        let mut p = VtPane::new(20, 3, 100).unwrap();
        p.feed(b"hello world   \r\nsecond line");
        assert!(p.enter_copy_mode());
        p.copy_move(Motion::Top);
        p.copy_toggle_selection();
        assert!(p.copy_selecting());
        p.copy_move(Motion::LineEnd);
        assert_eq!(p.selection_text().as_deref(), Some("hello world"));
        p.copy_move(Motion::Down);
        assert_eq!(p.selection_text().as_deref(), Some("hello world\r\nsecond line"));
        p.refresh();
        assert_eq!(p.copy_cursor, Some((10, 1)));
        p.exit_copy_mode();
        assert!(!p.in_copy_mode());
        assert_eq!(p.selection_text(), None);
    }

    #[test]
    fn copy_joins_soft_wrapped_lines() {
        let mut p = VtPane::new(10, 3, 100).unwrap();
        p.feed(b"abcdefghijklmno\r\nxy");
        assert!(p.enter_copy_mode());
        p.copy_move(Motion::Top);
        p.copy_toggle_selection();
        p.copy_move(Motion::Down);
        p.copy_move(Motion::Down);
        p.copy_move(Motion::LineEnd);
        assert_eq!(p.selection_text().as_deref(), Some("abcdefghijklmno\r\nxy"));
    }

    #[test]
    fn copy_mode_follows_scrollback() {
        let mut p = VtPane::new(10, 3, 100).unwrap();
        for i in 0..10 {
            p.feed(format!("line{i}\r\n").as_bytes());
        }
        assert!(p.enter_copy_mode());
        p.copy_move(Motion::Top);
        p.refresh();
        assert!(p.is_scrolled());
        assert_eq!(p.copy_cursor, Some((0, 0)));
        assert_eq!(text_of(&p, 0), "line0");
        p.copy_move(Motion::WordNext);
        p.copy_move(Motion::Bottom);
        p.refresh();
        assert!(!p.is_scrolled());
        p.exit_copy_mode();
    }

    #[test]
    fn bottom_text_reads_active_area() {
        let mut p = VtPane::new(12, 3, 100).unwrap();
        p.feed("uno\r\ndue  \r\n❯ 1. Sì".as_bytes());
        assert_eq!(p.bottom_text(2), ["due", "❯ 1. Sì"]);
        // Anche guardando lo scrollback si leggono le righe in fondo.
        p.feed(b"\r\nquattro");
        p.scroll(-1);
        assert_eq!(p.bottom_text(9), ["due", "❯ 1. Sì", "quattro"]);
    }

    #[test]
    fn url_detection_finds_span() {
        let chars: Vec<char> = "vedi https://example.com/a-b e www.foo.org fine".chars().collect();
        let i = chars.iter().position(|&c| c == 'h').unwrap();
        let (s, e) = url_span_at(&chars, i).unwrap();
        assert_eq!(chars[s..e].iter().collect::<String>(), "https://example.com/a-b");
    }

    #[test]
    fn url_span_trims_trailing_punct() {
        let chars: Vec<char> = "(https://a.b/c).".chars().collect();
        let i = chars.iter().position(|&c| c == 'h').unwrap();
        let (s, e) = url_span_at(&chars, i).unwrap();
        assert_eq!(chars[s..e].iter().collect::<String>(), "https://a.b/c");
    }

    #[test]
    fn link_at_finds_plain_url() {
        let mut p = VtPane::new(40, 2, 0).unwrap();
        p.feed(b"vai su https://example.com/path ora");
        p.refresh();
        let hit = p.link_at((10, 0)).unwrap();
        assert_eq!(hit.url, "https://example.com/path");
        assert_eq!((hit.start, hit.end), (7, 30));
        assert!(p.link_at((2, 0)).is_none());
    }

    /// Percorso trovato sul carattere che inizia con `at` (prima occorrenza), come testo.
    fn path_at(text: &str, at: &str) -> Option<(String, Option<u32>, Option<u32>)> {
        let chars: Vec<char> = text.chars().collect();
        let byte = text.find(at).unwrap();
        let i = text[..byte].chars().count();
        path_span_at(&chars, i).map(|p| (chars[p.start..p.end].iter().collect(), p.line, p.col))
    }

    fn path_text(text: &str, at: &str) -> Option<String> {
        path_at(text, at).map(|p| p.0)
    }

    #[test]
    fn path_windows_absolute_and_unc() {
        assert_eq!(path_text(r"apri C:\Users\me\a.txt ora", "Users").unwrap(), r"C:\Users\me\a.txt");
        assert_eq!(path_text(r"in C:\Users\me\dir fine", "dir").unwrap(), r"C:\Users\me\dir");
        assert_eq!(path_text("C:/proj/src/main.rs", "proj").unwrap(), "C:/proj/src/main.rs");
        assert_eq!(path_text(r"\\server\share\f.txt", "share").unwrap(), r"\\server\share\f.txt");
        assert!(path_text(r"\\ server", "server").is_none());
    }

    #[test]
    fn path_relative_forms() {
        assert_eq!(path_text("errore in src/app.rs riga", "app").unwrap(), "src/app.rs");
        assert_eq!(path_text(r"vedi src\entity\x.rs", "entity").unwrap(), r"src\entity\x.rs");
        assert_eq!(path_text("apri Cargo.toml", "Cargo").unwrap(), "Cargo.toml");
        assert_eq!(path_text("cat ./run", "run").unwrap(), "./run");
        assert_eq!(path_text("cd ../up/dir", "up").unwrap(), "../up/dir");
        assert_eq!(path_text("ls /etc/hosts", "etc").unwrap(), "/etc/hosts");
        assert_eq!(path_text("ls /tmp", "tmp").unwrap(), "/tmp");
        assert_eq!(path_text("ls src/entity/", "entity").unwrap(), "src/entity/");
        assert_eq!(path_text("a .gitignore b", "gitignore").unwrap(), ".gitignore");
    }

    #[test]
    fn path_quoted_with_spaces() {
        let t = r#"apri "C:\Program Files\App\x.exe" ora"#;
        assert_eq!(path_text(t, "Files").unwrap(), r"C:\Program Files\App\x.exe");
        assert!(path_text(t, "apri").is_none());
        let t = "cat 'docs/my notes/a b.md' ok";
        assert_eq!(path_text(t, "notes").unwrap(), "docs/my notes/a b.md");
        // Le virgolette restano fuori.
        assert!(path_text(t, "'docs").is_none());
        // Frase fra virgolette non e' un percorso.
        assert!(path_text(r#"disse "ciao a tutti" e"#, "tutti").is_none());
    }

    #[test]
    fn path_location_suffix() {
        assert_eq!(path_at("src/app.rs:12:5: error", "app").unwrap(), ("src/app.rs".into(), Some(12), Some(5)));
        assert_eq!(path_at("src/app.rs:12", "app").unwrap(), ("src/app.rs".into(), Some(12), None));
        assert_eq!(path_at(r"C:\x\a.rs:7:1", "x").unwrap(), (r"C:\x\a.rs".into(), Some(7), Some(1)));
        assert_eq!(path_at("src/app.rs: errore", "app").unwrap(), ("src/app.rs".into(), None, None));
        // Il suffisso non e' parte del link.
        assert!(path_text("src/app.rs:12:5", "12").is_none());
    }

    #[test]
    fn path_trailing_punctuation_and_brackets() {
        assert_eq!(path_text("vedi src/app.rs.", "app").unwrap(), "src/app.rs");
        assert_eq!(path_text("(src/app.rs)", "app").unwrap(), "src/app.rs");
        assert_eq!(path_text("src/a.rs, src/b.rs", "b.rs").unwrap(), "src/b.rs");
        assert_eq!(path_text("hai aperto src/app.rs?", "app").unwrap(), "src/app.rs");
        assert_eq!(path_text("--file=src/app.rs", "app").unwrap(), "src/app.rs");
        assert_eq!(path_text("[src/app.rs]", "app").unwrap(), "src/app.rs");
        assert_eq!(path_text("<src/app.rs>", "app").unwrap(), "src/app.rs");
    }

    #[test]
    fn path_false_positives() {
        assert!(path_text("versione 1.2.3 uscita", "1.2").is_none());
        assert!(path_text("v1.2", "v1").is_none());
        assert!(path_text("e.g. questo", "e.g").is_none());
        assert!(path_text("i.e. quello", "i.e").is_none());
        assert!(path_text("vai su example.com ora", "example").is_none());
        assert!(path_text("fine.", "fine").is_none());
        assert!(path_text("cmd /c dir", "/c").is_none());
        assert!(path_text("// commento", "//").is_none());
        assert!(path_text("e/o and/or", "and").is_none());
        assert!(path_text("3.14", "3.14").is_none());
        assert!(path_text("2024/01/05", "2024").is_none());
        assert!(path_text("https://example.com/a/b.html", "example").is_none());
        assert!(path_text("a b", "a").is_none());
        assert!(path_text("ore 10:30:45", "10").is_none());
    }

    #[test]
    fn path_does_not_cover_neighbours() {
        let chars: Vec<char> = "x src/app.rs y".chars().collect();
        assert!(path_span_at(&chars, 1).is_none());
        assert!(path_span_at(&chars, 12).is_none());
        assert!(path_span_at(&chars, 99).is_none());
        assert!(path_span_at(&chars, 2).is_some());
    }

    #[test]
    fn link_at_finds_path_and_precedence() {
        let mut p = VtPane::new(60, 3, 0).unwrap();
        p.feed(b"err src/app.rs:3:9 e https://ex.com/a/b.rs ok\r\n");
        p.feed(b"x \x1b]8;;file:///c/doc.txt\x1b\\src/lib.rs\x1b]8;;\x1b\\ y");
        p.refresh();
        let hit = p.link_at((6, 0)).unwrap();
        assert_eq!(hit.url, "src/app.rs");
        assert_eq!(hit.kind, LinkKind::Path { line: Some(3), col: Some(9) });
        assert_eq!((hit.start, hit.end), (4, 13));
        // Il suffisso :riga:colonna e' fuori dal link.
        assert!(p.link_at((15, 0)).is_none());
        // L'URL vince sul percorso al suo interno.
        let hit = p.link_at((30, 0)).unwrap();
        assert_eq!(hit.url, "https://ex.com/a/b.rs");
        assert_eq!(hit.kind, LinkKind::Url);
        // L'hyperlink OSC 8 vince sul percorso scritto nel testo.
        let hit = p.link_at((5, 1)).unwrap();
        assert_eq!(hit.url, "file:///c/doc.txt");
        assert_eq!(hit.kind, LinkKind::Url);
    }

    #[test]
    fn link_at_path_after_wide_chars() {
        let mut p = VtPane::new(40, 2, 0).unwrap();
        p.feed("日本 src/app.rs".as_bytes());
        p.refresh();
        let hit = p.link_at((8, 0)).unwrap();
        assert_eq!(hit.url, "src/app.rs");
        assert_eq!((hit.start, hit.end), (5, 14));
    }

    #[test]
    fn link_at_finds_osc8_hyperlink() {
        let mut p = VtPane::new(40, 2, 0).unwrap();
        p.feed(b"a \x1b]8;;https://ex.com\x1b\\link\x1b]8;;\x1b\\ b");
        p.refresh();
        let hit = p.link_at((3, 0)).unwrap();
        assert_eq!(hit.url, "https://ex.com");
        assert_eq!((hit.start, hit.end), (2, 5));
        assert!(p.link_at((0, 0)).is_none());
    }

    /// Un movimento del solo cursore (come lo spazio a fine riga via ConPTY, che non
    /// riscrive celle) deve comunque aggiornare la posizione del cursore disegnato.
    #[test]
    fn cursor_moves_without_dirty_cells() {
        let mut p = VtPane::new(20, 3, 0).unwrap();
        p.feed(b"ab");
        p.refresh();
        assert_eq!(p.cursor.map(|c| (c.x, c.y)), Some((2, 0)));
        p.feed(b"[C");
        p.refresh();
        assert_eq!(p.cursor.map(|c| (c.x, c.y)), Some((3, 0)));
    }

    #[test]
    fn inverse_and_resize() {
        let mut p = VtPane::new(10, 2, 0).unwrap();
        p.feed(b"\x1b[7mX\x1b[0m");
        p.refresh();
        let x = &p.lines[0][0];
        assert_eq!(x.text, "X");
        assert!(x.bg.is_some());
        p.resize(30, 5, 8, 16);
        assert_eq!(p.size(), (30, 5));
        assert_eq!(p.lines.len(), 5);
    }

    /// Prompt `$ ` (2 colonne) e comando input scritto in parti che riempiono righe intere,
    /// come fa PSReadLine quando manda a capo un comando lungo senza marcatura di soft wrap:
    /// la prima riga è piena fino all'ultima colonna e la successiva continua l'input.
    fn feed_psreadline_wrapped(p: &mut VtPane, parts: &[&str]) {
        let mut s = String::from("\x1b]133;A\x07$ \x1b]133;B\x07");
        for (i, part) in parts.iter().enumerate() {
            if i > 0 {
                s.push_str("\r\n");
            }
            s.push_str(part);
        }
        s.push_str("\x1b]133;C\x07\x1b]133;D;0\x07");
        p.feed(s.as_bytes());
    }

    #[test]
    fn selection_joins_psreadline_wrapped_command_rows() {
        let mut p = VtPane::new(10, 5, 100).unwrap();
        feed_psreadline_wrapped(&mut p, &["abcdefgh", "ij"]);
        // Le righe del comando non sono marcate come wrap dall'emulatore.
        assert!(!p.row_wrapped(0));
        assert!(p.row_fake_wrapped(0));
        p.select_all();
        assert_eq!(p.selection_text().as_deref(), Some("$ abcdefghij"));
    }

    #[test]
    fn drag_selection_joins_input_wrapped_rows_across_prompt() {
        let mut p = VtPane::new(10, 5, 100).unwrap();
        feed_psreadline_wrapped(&mut p, &["abcdefgh", "ij"]);
        let geom = Geometry { columns: 10, cell_width: 8, padding_left: 0, screen_height: 80 };
        p.mouse_press((2, 0), (2.0 * 8.0 + 1.0, 2.0), Duration::from_millis(1000), Duration::from_millis(500), 4.0);
        p.mouse_drag((1, 1), (1.0 * 8.0 + 6.0, 16.0), geom, false);
        p.mouse_release((1, 1));
        assert_eq!(p.selection_text().as_deref(), Some("abcdefghij"));
        // Shift+click dall'ancora estende la selezione e unisce ancora le due righe.
        assert!(p.extend_selection((1, 1)));
        assert_eq!(p.selection_text().as_deref(), Some("abcdefghij"));
    }

    #[test]
    fn selection_keeps_space_at_the_wrap_boundary() {
        let mut p = VtPane::new(10, 5, 100).unwrap();
        feed_psreadline_wrapped(&mut p, &["abcdefg ", "hij"]);
        p.select_all();
        assert_eq!(p.selection_text().as_deref(), Some("$ abcdefg hij"));
    }

    #[test]
    fn selection_joins_multiple_psreadline_wrapped_rows() {
        let mut p = VtPane::new(10, 6, 100).unwrap();
        feed_psreadline_wrapped(&mut p, &["abcdefgh", "0123456789", "xy"]);
        assert!(p.row_fake_wrapped(0) && p.row_fake_wrapped(1));
        p.select_all();
        assert_eq!(p.selection_text().as_deref(), Some("$ abcdefgh0123456789xy"));
    }

    #[test]
    fn triple_click_selects_all_psreadline_wrapped_rows() {
        for (col, row) in [(4, 0), (0, 1)] {
            let mut p = VtPane::new(10, 5, 100).unwrap();
            feed_psreadline_wrapped(&mut p, &["abcdefgh", "ij"]);
            press(&mut p, (col, row), 1000);
            press(&mut p, (col, row), 1100);
            press(&mut p, (col, row), 1200);
            assert_eq!(p.selection_text().as_deref(), Some("abcdefghij"), "cell ({col}, {row})");
        }
    }

    #[test]
    fn triple_click_does_not_cross_a_real_newline() {
        let mut p = VtPane::new(10, 5, 100).unwrap();
        feed_psreadline_wrapped(&mut p, &["echo", "x"]);
        press(&mut p, (3, 0), 1000);
        press(&mut p, (3, 0), 1100);
        press(&mut p, (3, 0), 1200);
        assert_eq!(p.selection_text().as_deref(), Some("echo"));
    }

    #[test]
    fn copy_mode_joins_psreadline_wrapped_rows() {
        let mut p = VtPane::new(10, 5, 100).unwrap();
        feed_psreadline_wrapped(&mut p, &["abcdefgh", "ij"]);
        assert!(p.enter_copy_mode());
        p.copy_move(Motion::Top);
        p.copy_toggle_selection();
        p.copy_move(Motion::Down);
        p.copy_move(Motion::LineEnd);
        assert_eq!(p.selection_text().as_deref(), Some("$ abcdefghij"));
        p.exit_copy_mode();
    }

    #[test]
    fn block_selection_keeps_rows_separate() {
        let mut p = VtPane::new(10, 5, 100).unwrap();
        feed_psreadline_wrapped(&mut p, &["abcdefgh", "klmnopqr"]);
        let geom = Geometry { columns: 10, cell_width: 8, padding_left: 0, screen_height: 80 };
        p.mouse_press((2, 0), (2.0 * 8.0 + 1.0, 2.0), Duration::from_millis(1000), Duration::from_millis(500), 4.0);
        p.mouse_drag((5, 1), (5.0 * 8.0 + 6.0, 16.0), geom, true);
        p.mouse_release((5, 1));
        // Colonne 2..=5: "abcd" sulla prima riga, "mnop" sulla seconda ("klmnopqr").
        assert_eq!(p.selection_text().as_deref(), Some("abcd\r\nmnop"));
    }

    #[test]
    fn selection_keeps_real_newlines_and_full_width_output_lines() {
        let mut p = VtPane::new(10, 5, 100).unwrap();
        p.feed(b"\x1b]133;A\x07$ \x1b]133;B\x07cmd\r\n\x1b]133;C\x070123456789\r\nnext\r\n\x1b]133;D;0\x07");
        p.select_all();
        assert_eq!(p.selection_text().as_deref(), Some("$ cmd\r\n0123456789\r\nnext"));
        // Anche un comando su due righe vere (non piene) resta su più righe.
        let mut r = VtPane::new(10, 5, 100).unwrap();
        feed_psreadline_wrapped(&mut r, &["echo", "x"]);
        assert!(!r.row_fake_wrapped(0));
        assert_eq!(r.selection_text(), None);
        r.select_all();
        assert_eq!(r.selection_text().as_deref(), Some("$ echo\r\nx"));
    }

    #[test]
    fn wrapped_command_recorded_from_osc133_is_one_line() {
        let mut p = VtPane::new(20, 6, 100).unwrap();
        // Il prompt `PS C:\x> ` occupa 9 colonne: le prime 11 di input riempiono la riga.
        let r = p.feed(b"\x1b]133;A\x07PS C:\\x> \x1b]133;B\x07echo uno du\r\ne\r\n\x1b]133;C\x07uno due\r\n\x1b]133;D;0\x07");
        assert_eq!(r.finished_commands.len(), 1);
        assert_eq!(r.finished_commands[0].command, "echo uno due");
        assert_eq!(r.finished_commands[0].output, ["uno due"]);
        let cmds = p.commands();
        assert_eq!(cmds.len(), 1);
        assert_eq!(cmds[0].command, "echo uno due");
        assert_eq!(cmds[0].output, ["uno due"]);
    }

    #[test]
    fn multiline_real_command_stays_multiline_when_not_full_width() {
        let mut p = VtPane::new(20, 6, 100).unwrap();
        let r = p.feed(b"\x1b]133;A\x07PS C:\\x> \x1b]133;B\x07echo a |\r\n>> sort\r\n\x1b]133;C\x07a\r\n\x1b]133;D;0\x07");
        assert_eq!(r.finished_commands[0].command, "echo a |\n>> sort");
        assert_eq!(r.finished_commands[0].output, ["a"]);
    }
}
